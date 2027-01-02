//! `import excel` / `export excel` (pure-Rust `.xlsx`/`.xls` I/O via `calamine` and
//! `rust_xlsxwriter`).
//!
//! Import infers numeric, string, boolean, and native Excel date/time columns. Date-formatted
//! cells become `%td` (days since `01jan1960`) or `%tc` (milliseconds) values, honoring both the
//! 1900 date system (including its phantom `29feb1900`, serial 60) and the 1904 date system; the
//! Stata display format is derived from the cell's Excel number format.
//!
//! Export writes typed cells: numbers (date/time display formats become Excel date serials with
//! a date number format), strings (empty strings as explicit empty-text cells), value labels as
//! text unless `nolabel`, and missing values as blank cells (or `missing("text")`).
//!
//! Exporting into an existing workbook (`sheet(..., modify|replace)`, `modify`) edits the
//! `.xlsx` package surgically: only the target worksheet's cells change (plus appended shared
//! strings and cell styles, and the registration of a new sheet), so untouched sheets, formulas,
//! error cells, styles, and the workbook's 1900/1904 date epoch are preserved; date cells use the
//! workbook's own epoch. Packages that cannot be edited safely fail before the file is changed.

use std::borrow::Cow;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use calamine::{
    Cell, Data, DataRef, NumberFormat, Range, Reader, Style, StyleRange, Xls, Xlsx, XlsxError,
    open_workbook_from_rs,
};
use rust_xlsxwriter::{Format, Formula, Workbook};

use crate::commands::{
    InRange, eval_row_mask, extract_if_in, is_valid_stata_varname, parse_options,
    resolve_exported_vars, split_options, split_quoted_tokens, starts_quote, unquote_stata_string,
};
use crate::dataset::{
    ColumnData, FixedStrColumn, MAX_FIXED_STR_WIDTH, MAX_STATA_BYTE, MAX_STATA_INT, MAX_STATA_LONG,
    MIN_STATA_BYTE, MIN_STATA_INT, MIN_STATA_LONG, PackedByte, PackedCol, PackedDouble, PackedInt,
    PackedLong, PackedNum, StataDataset, StataNum, StataValue, StataVariable, StrLValue,
};
use crate::runtime::expr_ext::{
    DisplayFormat, MS_PER_DAY, NumericKind, TimeUnit, format_display, format_display_padded,
    format_parsed_padded, parse_display_format, time_value_to_day_ms,
};
use crate::session::{SessionError, StataMissing, StataScalar, StataSession};

mod new_workbook;

/// Stata day number of Excel 1900-system serial 0 (`31dec1899`) plus one: serials at or above 60
/// are shifted by the phantom `29feb1900`.
const EXCEL_1900_OFFSET: f64 = 21_916.0;
/// Stata day number of `01jan1904` (Excel 1904-system serial 0), negated.
const EXCEL_1904_OFFSET: f64 = 20_454.0;
/// Stata day of `01mar1900` (Excel serial 61), the first day after the phantom leap day.
const FIRST_DAY_AFTER_PHANTOM_LEAP: f64 = -21_855.0;

/// Names that a header cell can't give.
const RESERVED_NAMES: [&str; 17] = [
    "_b", "byte", "_coef", "double", "float", "if", "in", "int", "long", "_n", "_N", "_pi",
    "_pred", "_rc", "strL", "using", "with",
];

// ===========================================================================
// Shared helpers
// ===========================================================================

fn io_error(rc: i32, message: impl Into<String>) -> SessionError {
    SessionError::IoError {
        message: message.into(),
        rc,
    }
}

/// `true` when `name` is a Stata-style abbreviation of `full` at least `min` characters long.
fn is_abbrev(name: &str, full: &str, min: usize) -> bool {
    name.len() >= min && full.starts_with(name)
}

/// Excel column letters for a zero-based column index (`0 → A`, `26 → AA`).
fn column_letters(col: u32) -> String {
    let mut n = u64::from(col) + 1;
    let mut out = Vec::new();
    while n > 0 {
        n -= 1;
        out.push(b'A' + (n % 26) as u8);
        n /= 26;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Parse Excel column letters (`A`..`XFD`, case-insensitive) into a zero-based column index.
fn parse_col_letters(letters: &str) -> Option<u32> {
    if letters.is_empty() || letters.len() > 3 || !letters.chars().all(|c| c.is_ascii_alphabetic())
    {
        return None;
    }
    let mut col: u32 = 0;
    for c in letters.chars() {
        col = col * 26 + u32::from(c.to_ascii_uppercase() as u8 - b'A' + 1);
    }
    if col == 0 || col > 16_384 {
        return None;
    }
    Some(col - 1)
}

/// Parse an Excel cell reference (`B3`, case-insensitive) into zero-based `(row, col)`.
fn parse_cell_ref(text: &str) -> Option<(u32, u32)> {
    let text = text.trim();
    let split = text.find(|c: char| c.is_ascii_digit())?;
    let (letters, digits) = text.split_at(split);
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let col = parse_col_letters(letters)?;
    let row: u32 = digits.parse().ok()?;
    if row == 0 || row > 1_048_576 {
        return None;
    }
    Some((row - 1, col))
}

fn unquote_arg(raw: &str) -> Result<String, SessionError> {
    unquote_stata_string(raw.trim())
}

/// Convert an Excel date serial to Stata days since `01jan1960`.
fn excel_serial_to_stata_days(serial: f64, is_1904: bool) -> f64 {
    if is_1904 {
        serial - EXCEL_1904_OFFSET
    } else if serial.floor() >= 60.0 {
        serial - EXCEL_1900_OFFSET
    } else {
        serial - (EXCEL_1900_OFFSET - 1.0)
    }
}

/// Convert Stata days since `01jan1960` to an Excel date serial in the 1900 or 1904 system.
fn stata_days_to_excel_serial(days: f64, is_1904: bool) -> f64 {
    if is_1904 {
        days + EXCEL_1904_OFFSET
    } else if days >= FIRST_DAY_AFTER_PHANTOM_LEAP {
        days + EXCEL_1900_OFFSET
    } else {
        days + EXCEL_1900_OFFSET - 1.0
    }
}

// ===========================================================================
// import excel
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum NameCase {
    #[default]
    Preserve,
    Lower,
    Upper,
}

#[derive(Debug, Clone)]
struct ExtVarSpec {
    name: String,
    /// Optional explicit zero-based Excel column (`newvar=COL`); `None` uses the next positional
    /// column starting at the imported range's leftmost column.
    col: Option<u32>,
}

#[derive(Debug, Default)]
struct ImportOptions {
    clear: bool,
    describe: bool,
    firstrow: bool,
    allstring: bool,
    sheet: Option<String>,
    cellrange: Option<String>,
    case: NameCase,
    case_specified: bool,
}

fn parse_import_options(opts_raw: &str) -> Result<ImportOptions, SessionError> {
    let mut out = ImportOptions::default();
    for opt in parse_options(opts_raw)? {
        let name = opt.name.as_str();
        match (name, opt.arg) {
            ("clear", None) => {
                if out.clear {
                    return Err(SessionError::syntax(
                        "option clear specified more than once",
                    ));
                }
                out.clear = true;
            }
            (n, None) if is_abbrev(n, "describe", 4) => {
                if out.describe {
                    return Err(SessionError::syntax(
                        "option describe specified more than once",
                    ));
                }
                out.describe = true;
            }
            (n, None) if is_abbrev(n, "firstrow", 5) => {
                if out.firstrow {
                    return Err(SessionError::syntax(
                        "option firstrow specified more than once",
                    ));
                }
                out.firstrow = true;
            }
            (n, None) if is_abbrev(n, "allstring", 6) => {
                if out.allstring {
                    return Err(SessionError::syntax(
                        "option allstring specified more than once",
                    ));
                }
                out.allstring = true;
            }
            (n, Some(arg)) if is_abbrev(n, "sheet", 2) => {
                if out.sheet.is_some() {
                    return Err(SessionError::syntax(
                        "option sheet() specified more than once",
                    ));
                }
                out.sheet = Some(unquote_arg(&arg)?);
            }
            (n, Some(arg)) if is_abbrev(n, "cellrange", 4) => {
                if out.cellrange.is_some() {
                    return Err(SessionError::syntax(
                        "option cellrange() specified more than once",
                    ));
                }
                out.cellrange = Some(unquote_arg(&arg)?);
            }
            ("case", Some(arg)) => {
                if out.case_specified {
                    return Err(SessionError::syntax(
                        "option case() specified more than once",
                    ));
                }
                let raw_case = unquote_arg(&arg)?;
                // Black-box Stata 19.5: `case()` keywords are case-sensitive lowercase
                // (`preserve` min 3, `lower` min 1, `upper` min 1); uppercase `L`/`U`/`PRE` fail
                // with `r(198)`.
                out.case = if raw_case.len() >= 3 && "preserve".starts_with(&raw_case) {
                    NameCase::Preserve
                } else if !raw_case.is_empty() && "lower".starts_with(&raw_case) {
                    NameCase::Lower
                } else if !raw_case.is_empty() && "upper".starts_with(&raw_case) {
                    NameCase::Upper
                } else {
                    return Err(SessionError::syntax(format!("case({raw_case}) invalid")));
                };
                out.case_specified = true;
            }
            (other, _) => {
                return Err(SessionError::option_not_allowed(other));
            }
        }
    }
    if out.describe
        && (out.clear
            || out.firstrow
            || out.allstring
            || out.sheet.is_some()
            || out.cellrange.is_some()
            || out.case_specified)
    {
        return Err(SessionError::syntax(
            "option describe may not be combined with other options",
        ));
    }
    Ok(out)
}

/// An opened `.xls` or `.xlsx` workbook container with every worksheet pre-validated before
/// modifying dataset memory (matching live Stata 19.5's pre-clear validation order).
struct OpenedWorkbook {
    sheet_names: Vec<String>,
    /// Bounds of the non-empty cells of each worksheet ([`SheetsRead::Extents`] only).
    extents: Vec<Option<CellRect>>,
    /// Cells of the worksheet asked for ([`SheetsRead::One`]); `None` when there is no such one.
    range: Option<Range<Data>>,
    /// Styles of that worksheet's cells.
    styles: Option<SheetStyles>,
    /// Used range of that worksheet, with its cells without a value (`.xls` only).
    blank_bounds: Option<CellRect>,
    is_1904: bool,
    is_xlsx: bool,
}

/// What a caller wants from the worksheets, besides knowing that all of them can be read.
#[derive(Clone, Copy)]
enum SheetsRead<'a> {
    /// The cells of the named worksheet, or of the first one.
    One(Option<&'a str>),
    /// Only where the cells of every worksheet lie.
    Extents,
}

/// The contents of a workbook file, and whether they are read as `.xls`. Whether its worksheets
/// can be read depends on nothing else, so a loop over the sheets of one file, or a series of
/// `putexcel` statements, checks them once. A changed file has other contents.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkbookContents {
    as_xls: bool,
    sha256: String,
}

/// Styles of a worksheet's cells by position, as [`StyleRange::get`] gives them.
enum SheetStyles {
    /// Cells with a style other than the default one, in row-major order without duplicates, with
    /// their index into the palette, and the bounds of these cells.
    Cells {
        styled: Vec<((u32, u32), usize)>,
        bounds: Option<CellRect>,
        palette: Vec<Style>,
    },
    /// Read in a pass of its own, for cells in any other order.
    Range(StyleRange),
}

impl SheetStyles {
    fn get(&self, pos: (u32, u32)) -> Option<&Style> {
        match self {
            Self::Cells {
                styled,
                bounds,
                palette,
            } => {
                let (r0, c0, r1, c1) = (*bounds)?;
                if !(r0..=r1).contains(&pos.0) || !(c0..=c1).contains(&pos.1) {
                    return None;
                }
                let found = styled.binary_search_by_key(&pos, |&(at, _)| at);
                palette.get(found.map_or(0, |i| styled[i].1))
            }
            Self::Range(styles) => styles.get(pos),
        }
    }
}

/// One worksheet loaded for import.
struct LoadedSheet {
    range: Range<Data>,
    styles: Option<SheetStyles>,
    is_1904: bool,
    /// Strict bounding rectangle `(first_row, first_col, last_row, last_col)` of `.xlsx`
    /// `<sheetData>` when at least one `<c>` element is present (used by plain `import excel` and
    /// `cellrange()` validation).
    xml_bounds: Option<CellRect>,
    /// Row-inclusive bounding rectangle falling back to column `A` (`0`) when `<sheetData>` has
    /// `<row>` elements with zero `<c>` cells (matching Stata 19.5 `import excel, describe` and
    /// unbounded `import excel <extvarlist>`).
    xml_bounds_with_empty_rows: Option<CellRect>,
    /// What the cells of `.xlsx` formulas without a stored value count as.
    unstored: BTreeMap<(u32, u32), Data>,
}

impl LoadedSheet {
    fn cell(&self, pos: (u32, u32)) -> &Data {
        let unstored = (!self.unstored.is_empty()).then(|| self.unstored.get(&pos));
        let cell = unstored.flatten().or_else(|| self.range.get_value(pos));
        cell.unwrap_or(&Data::Empty)
    }
}

/// What the cell of an `.xlsx` formula without a stored value holds (black-box Stata 19.5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unstored {
    /// No `<v>`: a missing value.
    Missing,
    /// An empty `<v>`, as some programs write it.
    Zero,
    /// A formula of type `b`.
    False,
}

impl Unstored {
    /// The value, as the reader gives a stored one. A missing value is NaN.
    fn value(self, number_format: Option<&calamine::NumberFormat>) -> Data {
        let number = match self {
            Self::False => return Data::Bool(false),
            Self::Zero => 0.0,
            Self::Missing => f64::NAN,
        };
        let is_date = number_format.is_some_and(|format| {
            matches!(format.format_id, Some(14..=22 | 45..=47))
                || classify_custom_date_format(&format.format_code).is_some()
        });
        match is_date {
            true => {
                let kind = calamine::ExcelDateTimeType::DateTime;
                Data::DateTime(calamine::ExcelDateTime::new(number, kind, false))
            }
            false => Data::Float(number),
        }
    }
}

/// What one pass over the `<sheetData>` of a worksheet finds.
#[derive(Default)]
struct SheetExtent {
    strict: Option<CellRect>,
    with_empty_rows: Option<CellRect>,
    unstored: UnstoredCells,
}

fn is_ole2_bytes(bytes: &[u8]) -> bool {
    bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1])
}

fn is_zip_bytes(bytes: &[u8]) -> bool {
    bytes.starts_with(b"PK\x03\x04")
}

/// The [`SheetExtent`] of an `.xlsx` worksheet, empty if it cannot be read.
fn xlsx_sheet_data_extent(pkg: &XlsxPackage, wb: &WorkbookInfo, sheet_name: &str) -> SheetExtent {
    let found = || {
        let sheet = wb.sheets.iter().find(|s| s.name == sheet_name)?;
        let mut rels = wb.rels.iter();
        let rel = rels.find(|r| r.id == sheet.rel_id && !r.external)?;
        let target = resolve_part(&wb.part, &rel.target);
        let xml = pkg.require_text(&target).ok()?;
        let (rows, unstored) = sheet_data_columns(pkg, &target, &xml)?;
        let (&min_r, &max_r) = (rows.keys().next()?, rows.keys().next_back()?);
        let min_c = rows.values().flatten().map(|&(first, _)| first).min();
        let max_c = rows.values().flatten().map(|&(_, last)| last).max();
        Some(SheetExtent {
            strict: min_c.zip(max_c).map(|(c0, c1)| (min_r, c0, max_r, c1)),
            with_empty_rows: Some((min_r, min_c.unwrap_or(0), max_r, max_c.unwrap_or(0))),
            unstored,
        })
    };
    found().unwrap_or_default()
}

fn union_cell_rect(a: Option<CellRect>, b: Option<CellRect>) -> Option<CellRect> {
    match (a, b) {
        (Some((r0, c0, r1, c1)), Some((xr0, xc0, xr1, xc1))) => {
            Some((r0.min(xr0), c0.min(xc0), r1.max(xr1), c1.max(xc1)))
        }
        (Some(x), None) | (None, Some(x)) => Some(x),
        (None, None) => None,
    }
}

fn select_sheet(
    names: &[String],
    wanted: Option<&str>,
    path: &Path,
) -> Result<String, SessionError> {
    match wanted {
        Some(name) => names
            .iter()
            .find(|candidate| candidate.as_str() == name)
            .cloned()
            .ok_or_else(|| io_error(601, format!("worksheet {name} not found"))),
        None => names
            .first()
            .cloned()
            .ok_or_else(|| io_error(603, format!("{} contains no worksheets", path.display()))),
    }
}

fn unreadable_workbook(path: &Path, why: &dyn std::fmt::Display) -> SessionError {
    io_error(
        603,
        format!("file {} could not be read: {why}", path.display()),
    )
}

/// The bytes of the workbook at `path`, with the key under which they are remembered as readable.
fn read_workbook_file(
    session: &StataSession,
    path: &Path,
) -> Result<(Vec<u8>, WorkbookContents), SessionError> {
    let bytes = session
        .fs_read_bytes(path)
        .map_err(|e| unreadable_workbook(path, &e))?;
    // Sniff OLE2 vs OOXML ZIP magic bytes in both directions before falling back to extension.
    let open_as_xls = if is_ole2_bytes(&bytes) {
        true
    } else if is_zip_bytes(&bytes) {
        false
    } else {
        is_xls_path(path)
    };
    let contents = WorkbookContents {
        as_xls: open_as_xls,
        sha256: crate::runtime::ado_loader::source_sha256_hex(&bytes),
    };
    Ok((bytes, contents))
}

/// Check that every worksheet of the workbook at `path` can be read.
fn check_excel_workbook(session: &mut StataSession, path: &Path) -> Result<(), SessionError> {
    let (bytes, contents) = read_workbook_file(session, path)?;
    if session.readable_workbook.as_ref() != Some(&contents) {
        open_workbook_bytes(session, path, bytes, contents, SheetsRead::Extents)?;
    }
    Ok(())
}

fn open_excel_workbook(
    session: &mut StataSession,
    path: &Path,
    read: SheetsRead,
) -> Result<OpenedWorkbook, SessionError> {
    let (bytes, contents) = read_workbook_file(session, path)?;
    open_workbook_bytes(session, path, bytes, contents, read)
}

fn open_workbook_bytes(
    session: &mut StataSession,
    path: &Path,
    mut bytes: Vec<u8>,
    contents: WorkbookContents,
    read: SheetsRead,
) -> Result<OpenedWorkbook, SessionError> {
    let unreadable = |e: &dyn std::fmt::Display| unreadable_workbook(path, e);
    let known_readable = session.readable_workbook.as_ref() == Some(&contents);
    let opened = if contents.as_xls {
        pad_ole2_short_last_sector(&mut bytes);
        let layout = XlsLayout::read(&bytes);
        let mut workbook: Xls<_> =
            open_workbook_from_rs(std::io::Cursor::new(bytes)).map_err(|e| unreadable(&e))?;
        let sheet_names = workbook.sheet_names();
        let (mut range, mut styles, mut blank_bounds) = (None, None, None);
        let extents = read_sheets(&sheet_names, read, known_readable, |name, keep| {
            let cells = workbook.worksheet_range(name).map_err(|e| unreadable(&e))?;
            let values = range_rect(&cells);
            let sheet = layout.as_ref().and_then(|layout| layout.sheet(name));
            let (extent, cell_styles) = match sheet {
                Some(sheet) => (sheet.used_range(values), Some(sheet.styles)),
                None => (values, None),
            };
            if keep {
                range = Some(cells);
                styles = cell_styles;
                blank_bounds = extent;
            }
            Ok(extent)
        })?;
        OpenedWorkbook {
            sheet_names,
            extents,
            range,
            styles,
            blank_bounds,
            is_1904: workbook.has_1904_epoch(),
            is_xlsx: false,
        }
    } else {
        let mut workbook: Xlsx<_> =
            open_workbook_from_rs(std::io::Cursor::new(bytes)).map_err(|e| unreadable(&e))?;
        let sheet_names = workbook.sheet_names();
        let (mut range, mut styles) = (None, None);
        let extents = read_sheets(&sheet_names, read, known_readable, |name, keep| {
            if !keep {
                return xlsx_sheet_extent(&mut workbook, name).map_err(|e| unreadable(&e));
            }
            let cells;
            (cells, styles) = xlsx_sheet_cells(&mut workbook, name).map_err(|e| unreadable(&e))?;
            let extent = range_rect(&cells);
            range = Some(cells);
            Ok(extent)
        })?;
        OpenedWorkbook {
            sheet_names,
            extents,
            range,
            styles,
            blank_bounds: None,
            is_1904: workbook.has_1904_epoch(),
            is_xlsx: true,
        }
    };
    if !known_readable {
        *session.readable_workbook = Some(contents);
    }
    Ok(opened)
}

/// Read the worksheets in order with `load(name, keep its cells)`, so that the first one that
/// cannot be read is the one reported, and return their bounds. Those of a workbook known to be
/// readable are skipped unless `read` asks for them.
fn read_sheets(
    names: &[String],
    read: SheetsRead,
    known_readable: bool,
    mut load: impl FnMut(&str, bool) -> Result<Option<CellRect>, SessionError>,
) -> Result<Vec<Option<CellRect>>, SessionError> {
    let (chosen, all) = match read {
        SheetsRead::One(None) => (Some(0), !known_readable),
        SheetsRead::One(Some(wanted)) => {
            let chosen = names.iter().position(|name| name == wanted);
            (chosen, !known_readable)
        }
        SheetsRead::Extents => (None, true),
    };
    let mut extents = Vec::with_capacity(names.len());
    for (idx, name) in names.iter().enumerate() {
        let keep = chosen == Some(idx);
        if keep || all {
            extents.push(load(name, keep)?);
        }
    }
    Ok(extents)
}

fn range_rect(range: &Range<Data>) -> Option<CellRect> {
    range
        .start()
        .zip(range.end())
        .map(|((r0, c0), (r1, c1))| (r0, c0, r1, c1))
}

/// The `worksheet_range` of an `.xlsx` worksheet, with the same errors, and in the same pass what
/// `worksheet_style` says about its cells.
fn xlsx_sheet_cells(
    workbook: &mut Xlsx<std::io::Cursor<Vec<u8>>>,
    name: &str,
) -> Result<(Range<Data>, Option<SheetStyles>), XlsxError> {
    let mut reader = match workbook.worksheet_cells_reader(name) {
        Ok(reader) => reader,
        Err(XlsxError::NotAWorksheet(_)) => return Ok((Range::default(), None)),
        Err(e) => return Err(e),
    };
    let palette = reader.styles().to_vec();
    let mut cells = Vec::new();
    let mut styled: Vec<((u32, u32), usize)> = Vec::new();
    let mut bounds = None;
    let mut in_order = true;
    while let Some((cell, style)) = reader.next_cell_with_style_id()? {
        let (r, c) = cell.get_position();
        if style > 0 && style < palette.len() {
            in_order &= styled.last().is_none_or(|&(last, _)| last < (r, c));
            styled.push(((r, c), style));
            bounds = union_cell_rect(bounds, Some((r, c, r, c)));
        }
        if !matches!(cell.get_value(), DataRef::Empty) {
            cells.push(Cell::new((r, c), Data::from(cell.get_value().clone())));
        }
    }
    drop(reader);
    let range = Range::from_sparse(cells)?;
    let styles = if in_order {
        Some(SheetStyles::Cells {
            styled,
            bounds,
            palette,
        })
    } else {
        workbook.worksheet_style(name).ok().map(SheetStyles::Range)
    };
    Ok((range, styles))
}

/// Bounds of the non-empty cells of an `.xlsx` worksheet: those of its `worksheet_range`, with the
/// same errors, without keeping a cell.
fn xlsx_sheet_extent(
    workbook: &mut Xlsx<std::io::Cursor<Vec<u8>>>,
    name: &str,
) -> Result<Option<CellRect>, XlsxError> {
    let mut extent: Option<CellRect> = None;
    let mut cells = match workbook.worksheet_cells_reader(name) {
        Ok(cells) => cells,
        Err(XlsxError::NotAWorksheet(_)) => return Ok(None),
        Err(e) => return Err(e),
    };
    while let Some(cell) = cells.next_cell()? {
        if !matches!(cell.get_value(), DataRef::Empty) {
            let (r, c) = cell.get_position();
            extent = union_cell_rect(extent, Some((r, c, r, c)));
        }
    }
    drop(cells);
    // `worksheet_range` refuses cells that lie too far apart; it must say so here too.
    let area = extent.map_or(0, |(r0, c0, r1, c1)| {
        (u64::from(r1 - r0) + 1) * (u64::from(c1 - c0) + 1)
    });
    if area > calamine::MAX_CELLS as u64 {
        return Ok(range_rect(&workbook.worksheet_range(name)?));
    }
    Ok(extent)
}

fn load_sheet_from_opened(
    session: &StataSession,
    path: &Path,
    wb: OpenedWorkbook,
    wanted: Option<&str>,
) -> Result<LoadedSheet, SessionError> {
    let name = select_sheet(&wb.sheet_names, wanted, path)?;
    let range = wb
        .range
        .ok_or_else(|| io_error(601, format!("worksheet {name} not found")))?;
    if wb.is_xlsx {
        let extent = XlsxPackage::open(session, path)
            .and_then(|pkg| {
                Ok(xlsx_sheet_data_extent(
                    &pkg,
                    &read_workbook_info(&pkg)?,
                    &name,
                ))
            })
            .unwrap_or_default();
        let style = |pos| wb.styles.as_ref().and_then(|styles| styles.get(pos));
        let number_format = |pos| style(pos).and_then(|style| style.number_format.as_ref());
        let unstored = extent.unstored.iter();
        let unstored = unstored
            .map(|&(pos, kind)| (pos, kind.value(number_format(pos))))
            .collect();
        Ok(LoadedSheet {
            range,
            styles: wb.styles,
            is_1904: wb.is_1904,
            xml_bounds: extent.strict,
            xml_bounds_with_empty_rows: extent.with_empty_rows,
            unstored,
        })
    } else {
        Ok(LoadedSheet {
            range,
            styles: wb.styles,
            is_1904: wb.is_1904,
            xml_bounds: wb.blank_bounds,
            xml_bounds_with_empty_rows: wb.blank_bounds,
            unstored: BTreeMap::new(),
        })
    }
}

fn import_excel_describe_opened(
    session: &mut StataSession,
    path: &Path,
    wb: OpenedWorkbook,
) -> Result<(), SessionError> {
    let pkg_wb = if wb.is_xlsx {
        XlsxPackage::open(session, path)
            .ok()
            .and_then(|pkg| read_workbook_info(&pkg).ok().map(|info| (pkg, info)))
    } else {
        None
    };
    let mut sheets: Vec<(String, Option<CellRect>)> = Vec::with_capacity(wb.sheet_names.len());
    for (name, calamine_used) in wb.sheet_names.into_iter().zip(wb.extents) {
        let xml_bounds = pkg_wb
            .as_ref()
            .and_then(|(pkg, info)| xlsx_sheet_data_extent(pkg, info, &name).with_empty_rows);
        sheets.push((name, union_cell_rect(calamine_used, xml_bounds)));
    }

    session.r_returns_mut().clear();
    session
        .r_returns_mut()
        .set_scalar("N_worksheet", StataScalar::from_f64(sheets.len() as f64));
    for (idx, (name, bounds)) in sheets.iter().enumerate() {
        let n = idx + 1;
        session
            .r_returns_mut()
            .set_macro(format!("worksheet_{n}"), name.clone());
        let range_text = if let Some((r0, c0, r1, c1)) = bounds {
            let text = format!(
                "{}{}:{}{}",
                column_letters(*c0),
                r0 + 1,
                column_letters(*c1),
                r1 + 1
            );
            session
                .r_returns_mut()
                .set_macro(format!("range_{n}"), text.clone());
            text
        } else {
            String::new()
        };
        session.write_output_line(&format!("{name:>32} | {range_text}"));
    }
    Ok(())
}

/// Inclusive zero-based cell rectangle `(first_row, first_col, last_row, last_col)`.
type CellRect = (u32, u32, u32, u32);

/// Syntactically parsed `cellrange()`: `(start, end)`, `None` meaning the used-range corner.
type CellSpec = (Option<(u32, u32)>, Option<(u32, u32)>);

fn invalid_cellrange(spec: &str) -> SessionError {
    SessionError::syntax(format!("invalid cellrange({spec})"))
}

/// Parse `cellrange([start][:end])` syntax (`B3:D6`, `C5`, `:C4`).
fn parse_cellrange(spec: &str) -> Result<CellSpec, SessionError> {
    match spec.split_once(':') {
        Some((start, end)) => {
            let end = parse_cell_ref(end).ok_or_else(|| invalid_cellrange(spec))?;
            let start = if start.trim().is_empty() {
                None
            } else {
                let s = parse_cell_ref(start).ok_or_else(|| invalid_cellrange(spec))?;
                if s.0 > end.0 || s.1 > end.1 {
                    return Err(invalid_cellrange(spec));
                }
                Some(s)
            };
            Ok((start, Some(end)))
        }
        None => Ok((
            Some(parse_cell_ref(spec).ok_or_else(|| invalid_cellrange(spec))?),
            None,
        )),
    }
}

/// Resolve a parsed `cellrange()` against the sheet's used range; it must lie inside it.
fn resolve_cellrange(
    spec_text: &str,
    spec: CellSpec,
    used: Option<CellRect>,
) -> Result<CellRect, SessionError> {
    let used = used.ok_or_else(|| invalid_cellrange(spec_text))?;
    let start = spec.0.unwrap_or((used.0, used.1));
    let end = spec.1.unwrap_or((used.2, used.3));
    let rect = (start.0, start.1, end.0, end.1);
    let within = rect.0 >= used.0
        && rect.1 >= used.1
        && rect.2 <= used.2
        && rect.3 <= used.3
        && rect.0 <= rect.2
        && rect.1 <= rect.3;
    if within {
        Ok(rect)
    } else {
        Err(invalid_cellrange(spec_text))
    }
}

/// What a cell with a date or time format shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DateKind {
    Date,
    Time,
    DateTime,
}

/// What an Excel date/time cell shows and its Stata display format, both from its number format.
/// `None` for the built-in formats of East Asian dates: Stata 19.5 reads such a cell as a number.
fn date_cell_format(
    sheet: &LoadedSheet,
    pos: (u32, u32),
    cell: &Data,
) -> Option<(DateKind, &'static str)> {
    use DateKind::{Date, DateTime, Time};
    let Data::DateTime(value) = cell else {
        return None;
    };
    let fallback = if value.is_duration() {
        (Time, "%tc")
    } else if value.as_f64().fract() == 0.0 {
        (Date, "%td")
    } else {
        (DateTime, "%tc")
    };
    let Some(number_format) = sheet
        .styles
        .as_ref()
        .and_then(|styles| styles.get(pos))
        .and_then(|style| style.number_format.as_ref())
    else {
        return Some(fallback);
    };
    Some(match number_format.format_id {
        Some(14) => (Date, "%tdnn/dd/CCYY"),
        Some(15) => (Date, "%tddd-Mon-YY"),
        Some(16) => (Date, "%tddd-Mon"),
        Some(17) => (Date, "%tdMon-YY"),
        Some(18) => (Time, "%tchh:MM_AM"),
        Some(19) => (Time, "%tchh:MM:SS_AM"),
        Some(20) => (Time, "%tchH:MM"),
        Some(21 | 46) => (Time, "%tcHH:MM:SS"),
        Some(22) => (DateTime, "%tcnn/dd/ccYY_hh:MM"),
        Some(45 | 47) => (Time, "%tcMM:SS"),
        id => match classify_custom_date_format(&number_format.format_code) {
            Some(custom) => custom,
            None if matches!(id, Some(27..=36 | 50..=58)) => return None,
            // The `e` of other codes is no year of an era.
            None if number_format.format_code.contains(['e', 'E']) => return None,
            None => fallback,
        },
    })
}

/// Display format of a numeric column with at least one date or time cell. Cells that all show the
/// same format keep it. Otherwise only the kinds of the date and time cells count (black-box Stata
/// 19.5): all dates, all times of day, or anything else.
fn date_column_format(sheet: &LoadedSheet, cells: &[((u32, u32), &Data)]) -> Option<&'static str> {
    let formats: Vec<_> = cells
        .iter()
        .filter(|(_, cell)| cell_number(cell).is_some())
        .map(|&(pos, cell)| date_cell_format(sheet, pos, cell))
        .collect();
    let (first_kind, first) = formats.iter().copied().flatten().next()?;
    if formats.iter().all(|f| f.is_some_and(|(_, f)| f == first)) {
        return Some(first);
    }
    let one_kind = formats.iter().flatten().all(|&(k, _)| k == first_kind);
    Some(match first_kind {
        DateKind::Date if one_kind => "%td",
        DateKind::Time if one_kind => "%tcHH:MM:SS",
        _ => "%tc",
    })
}

/// The number in a cell, for a date its serial number.
fn cell_number(cell: &Data) -> Option<f64> {
    match cell {
        Data::DateTime(dt) => Some(dt.as_f64()),
        Data::Float(f) => Some(*f),
        Data::Int(i) => Some(*i as f64),
        _ => None,
    }
}

/// Classify a custom Excel number format as date-only, time-only, or date-time.
fn classify_custom_date_format(code: &str) -> Option<(DateKind, &'static str)> {
    let lower = code.to_ascii_lowercase();
    let mut chars = lower.chars();
    let (mut has_date, mut has_time, mut has_month, mut duration) = (false, false, false, false);
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                for n in chars.by_ref() {
                    if n == '"' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            '[' => {
                let mut inner = String::new();
                for n in chars.by_ref() {
                    if n == ']' {
                        break;
                    }
                    inner.push(n);
                }
                if !inner.is_empty() && inner.chars().all(|ch| matches!(ch, 'h' | 'm' | 's')) {
                    duration = true;
                }
            }
            'y' | 'd' => has_date = true,
            'h' | 's' => has_time = true,
            'm' => has_month = true,
            ';' => break,
            _ => {}
        }
    }
    if has_date && (has_time || duration) {
        Some((DateKind::DateTime, "%tc"))
    } else if duration {
        Some((DateKind::Time, "%tc"))
    } else if has_time {
        Some((DateKind::Time, "%tcHH:MM:SS"))
    } else if has_date || has_month {
        Some((DateKind::Date, "%td"))
    } else {
        None
    }
}

/// Stata value (days for `%td`, milliseconds for `%tc`) of a numeric cell in a date column.
fn date_cell_value(cell: &Data, fmt: &str, is_1904: bool) -> Option<f64> {
    let serial = cell_number(cell)?;
    if serial.is_nan() || StataNum::from_f64(serial).is_missing() {
        return None;
    }
    let days = excel_serial_to_stata_days(serial, is_1904);
    Some(if fmt.starts_with("%tc") {
        days * MS_PER_DAY
    } else {
        days
    })
}

/// Text of a cell inside a string column (numbers use `%18.0g`, dates their display format).
fn cell_text(sheet: &LoadedSheet, pos: (u32, u32), cell: &Data) -> String {
    match cell {
        Data::String(s) | Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Float(f) if f.is_nan() => String::new(),
        Data::DateTime(dt) if dt.as_f64().is_nan() => String::new(),
        Data::Float(f) => format_display(StataNum::from_f64(*f), "%18.0g").unwrap_or_default(),
        Data::Int(i) => format_display(StataNum::from_f64(*i as f64), "%18.0g").unwrap_or_default(),
        Data::Bool(b) => if *b { "1" } else { "0" }.to_string(),
        Data::DateTime(dt) => match date_cell_format(sheet, pos, cell) {
            Some((_, fmt)) => date_cell_value(cell, fmt, sheet.is_1904)
                .and_then(|v| format_display_padded(StataNum::from_f64(v), fmt))
                .unwrap_or_else(|| ".".to_string()),
            None => cell_text(sheet, pos, &Data::Float(dt.as_f64())),
        },
        Data::Error(_) | Data::Empty => String::new(),
    }
}

fn is_text_cell(cell: &Data) -> bool {
    match cell {
        Data::String(s) => !s.is_empty(),
        Data::DateTimeIso(_) | Data::DurationIso(_) => true,
        _ => false,
    }
}

fn string_column(values: Vec<String>) -> ColumnData {
    let width = values.iter().map(String::len).max().unwrap_or(0).max(1);
    if width > usize::from(MAX_FIXED_STR_WIDTH) {
        ColumnData::StrL(values.into_iter().map(StrLValue::Text).collect())
    } else {
        ColumnData::Str(FixedStrColumn::from_bytes_iter(
            width as u16,
            values.iter().map(String::as_bytes),
        ))
    }
}

/// Smallest Stata numeric storage type holding every value (integers → byte/int/long).
fn numeric_column(values: &[Option<f64>]) -> ColumnData {
    let finite: Vec<f64> = values.iter().flatten().copied().collect();
    let all_int = finite.iter().all(|v| v.fract() == 0.0);
    let min = finite.iter().copied().fold(f64::INFINITY, f64::min);
    let max = finite.iter().copied().fold(f64::NEG_INFINITY, f64::max);
    let fits = |lo: f64, hi: f64| finite.is_empty() || (min >= lo && max <= hi);
    if all_int && fits(f64::from(MIN_STATA_BYTE), f64::from(MAX_STATA_BYTE)) {
        ColumnData::Byte(packed_cells(values, |x| PackedByte::finite(x as i8)))
    } else if all_int && fits(f64::from(MIN_STATA_INT), f64::from(MAX_STATA_INT)) {
        ColumnData::Int(packed_cells(values, |x| PackedInt::finite(x as i16)))
    } else if all_int && fits(f64::from(MIN_STATA_LONG), f64::from(MAX_STATA_LONG)) {
        ColumnData::Long(packed_cells(values, |x| PackedLong::finite(x as i32)))
    } else {
        numeric_column_double(values)
    }
}

fn packed_cells<P: PackedNum>(values: &[Option<f64>], convert: impl Fn(f64) -> P) -> PackedCol<P> {
    values
        .iter()
        .map(|v| match v {
            Some(x) => convert(*x),
            None => P::MISSING_DOT,
        })
        .collect()
}

/// Build one imported column: `(data, display format)`; an empty format means the default.
fn build_column(
    sheet: &LoadedSheet,
    col: u32,
    rows: std::ops::RangeInclusive<u32>,
    allstring: bool,
) -> (ColumnData, String) {
    let cells: Vec<((u32, u32), &Data)> = rows
        .map(|row| {
            let pos = (row, col);
            (pos, sheet.cell(pos))
        })
        .collect();
    if allstring || cells.iter().any(|(_, cell)| is_text_cell(cell)) {
        let values = cells
            .iter()
            .map(|(pos, cell)| cell_text(sheet, *pos, cell))
            .collect();
        return (string_column(values), String::new());
    }
    if let Some(fmt) = date_column_format(sheet, &cells) {
        let values: Vec<Option<f64>> = cells
            .iter()
            .map(|(_, cell)| date_cell_value(cell, fmt, sheet.is_1904))
            .collect();
        let has_values = values.iter().any(Option::is_some);
        let data = if fmt.starts_with("%tc") && has_values {
            numeric_column_double(&values)
        } else {
            numeric_column(&values)
        };
        return (data, fmt.to_string());
    }
    let non_empty: Vec<&Data> = cells
        .iter()
        .map(|(_, cell)| *cell)
        .filter(|cell| {
            !matches!(cell, Data::Empty | Data::Error(_))
                && !matches!(cell, Data::String(s) if s.is_empty())
        })
        .collect();
    let all_bool =
        !non_empty.is_empty() && non_empty.iter().all(|cell| matches!(cell, Data::Bool(_)));
    let values: Vec<Option<f64>> = cells
        .iter()
        .map(|(_, cell)| match cell {
            Data::Bool(b) => Some(f64::from(u8::from(*b))),
            _ => cell_number(cell).filter(|number| !number.is_nan()),
        })
        .collect();
    let fmt = if all_bool {
        "%1.0f"
    } else {
        let mut formats = cells
            .iter()
            .filter(|(_, cell)| cell_number(cell).is_some())
            .map(|(pos, _)| builtin_numeric_format(sheet, *pos));
        let first = formats.next().flatten();
        first
            .filter(|_| formats.all(|format| format == first))
            .unwrap_or("%10.0g")
    };
    (numeric_column(&values), fmt.to_string())
}

/// Display format implied by a numeric cell's *built-in* Excel number format; custom
/// format codes (and `General`) keep the default `%10.0g`.
fn builtin_numeric_format(sheet: &LoadedSheet, pos: (u32, u32)) -> Option<&'static str> {
    let format_id = sheet
        .styles
        .as_ref()
        .and_then(|styles| styles.get(pos))
        .and_then(|style| style.number_format.as_ref())
        .and_then(|number_format| number_format.format_id)?;
    match format_id {
        2 | 7 | 8 => Some("%14.2f"),
        3 | 37 | 38 => Some("%10.0gc"),
        4 | 39 | 40 => Some("%14.2fc"),
        9 => Some("%4.2f"),
        10 => Some("%6.4f"),
        11 => Some("%10.2e"),
        48 => Some("%10.1e"),
        _ => None,
    }
}

fn numeric_column_double(values: &[Option<f64>]) -> ColumnData {
    ColumnData::Double(
        values
            .iter()
            .map(|v| v.map_or(PackedDouble::MISSING_DOT, PackedDouble::from_f64_lossy))
            .collect(),
    )
}

/// Sanitize a `firstrow` header into a candidate variable name: truncate to 32 characters, keep
/// letters, digits, and underscores, then drop leading digits.
fn sanitize_header(raw: &str) -> String {
    let truncated: String = raw.chars().take(32).collect();
    let kept: String = truncated
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    kept.trim_start_matches(|c: char| c.is_ascii_digit())
        .to_string()
}

/// Names that Stata refuses for a variable, even after `case()`.
fn is_refused_name(name: &str) -> bool {
    RESERVED_NAMES.contains(&name)
        || name == "_cons"
        || name.strip_prefix("str").is_some_and(|width| {
            !width.is_empty()
                && !width.starts_with('0')
                && width.chars().all(|c| c.is_ascii_digit())
        })
}

/// The names and labels that `firstrow` takes from a row. Black-box Stata 19.5: a cell without a
/// usable text and a repeated name give the letter of the column. If a repeated name's letter is
/// the name of another column, all columns get their letters. `case()` comes last, for letters too,
/// and can leave names that Stata refuses.
fn header_names(
    sheet: &LoadedSheet,
    row: u32,
    cols: std::ops::RangeInclusive<u32>,
    case: NameCase,
) -> Result<Vec<(String, Option<String>)>, SessionError> {
    let letters: Vec<String> = cols.clone().map(column_letters).collect();
    let mut names = Vec::with_capacity(letters.len());
    let mut labels = Vec::with_capacity(letters.len());
    for (col, letter) in cols.zip(&letters) {
        let cell = sheet.cell((row, col));
        let text = cell_text(sheet, (row, col), cell);
        // Numbers and dates only give a label.
        let name = match is_text_cell(cell) {
            true => sanitize_header(&text),
            false => String::new(),
        };
        let usable = !name.is_empty() && !RESERVED_NAMES.contains(&name.as_str());
        names.push(if usable { name } else { letter.clone() });
        labels.push((!text.is_empty()).then(|| text.chars().take(80).collect()));
    }
    let given: HashSet<String> = names.iter().cloned().collect();
    let mut taken = HashSet::new();
    let mut clash = false;
    for (name, letter) in names.iter_mut().zip(&letters) {
        if !taken.insert(name.clone()) {
            clash |= given.contains(letter);
            name.clone_from(letter);
        }
    }
    if clash {
        names = letters;
    }
    let mut taken = HashSet::new();
    for name in &mut names {
        *name = match case {
            NameCase::Preserve => std::mem::take(name),
            NameCase::Lower => name.to_lowercase(),
            NameCase::Upper => name.to_uppercase(),
        };
        if is_refused_name(name) {
            return Err(SessionError::syntax(format!("{name} invalid name")));
        }
        if !taken.insert(name.clone()) {
            let message = format!("variable {name} already defined");
            return Err(SessionError::runtime(110, message));
        }
    }
    Ok(names.into_iter().zip(labels).collect())
}

/// Parse `import excel` main arguments: `<filename>`, `using <filename>`, or
/// `<extvarlist> using <filename>` where each `extvarlist` item is `newvar` or `newvar=COL`
/// (verified black-box against Stata 19.5).
fn parse_import_excel_main(main: &str) -> Result<(Vec<ExtVarSpec>, String), SessionError> {
    let tokens = split_quoted_tokens(main)?;
    match tokens.as_slice() {
        [] => Err(SessionError::runtime(
            100,
            "import excel requires a filename",
        )),
        [single] => {
            let raw = unquote_stata_string(single)?;
            if raw.is_empty() {
                return Err(SessionError::runtime(
                    100,
                    "import excel requires a filename",
                ));
            }
            Ok((Vec::new(), raw))
        }
        _ => {
            let check_if_in = |slice: &[String]| -> Result<(), SessionError> {
                for tok in slice {
                    if tok == "if" || tok.starts_with("if(") {
                        return Err(SessionError::runtime(101, "if not allowed"));
                    }
                    if tok == "in" || tok.starts_with("in(") {
                        return Err(SessionError::runtime(101, "in not allowed"));
                    }
                }
                Ok(())
            };
            // Black-box Stata 19.5: `using` is matched case-sensitively and only when unquoted.
            let Some(using_pos) = tokens.iter().position(|t| t == "using") else {
                check_if_in(&tokens)?;
                return Err(SessionError::runtime(100, "using required"));
            };
            let after = &tokens[using_pos + 1..];
            if after.is_empty() {
                return Err(SessionError::syntax("invalid file specification"));
            }
            if after.len() > 1 {
                check_if_in(&after[1..])?;
                return Err(SessionError::syntax("invalid file specification"));
            }
            check_if_in(&tokens[..using_pos])?;
            let raw_path = unquote_stata_string(&after[0])?;
            if raw_path.is_empty() {
                return Err(SessionError::syntax("invalid file specification"));
            }
            if using_pos == 0 {
                return Ok((Vec::new(), raw_path));
            }

            let mut sub_tokens: Vec<&str> = Vec::new();
            for tok in &tokens[..using_pos] {
                if tok.starts_with('"') || tok.starts_with("`\"") {
                    return Err(SessionError::syntax(format!("{tok} invalid name")));
                }
                let mut rest_tok = tok.as_str();
                while let Some(eq_idx) = rest_tok.find('=') {
                    if eq_idx > 0 {
                        sub_tokens.push(&rest_tok[..eq_idx]);
                    }
                    sub_tokens.push("=");
                    rest_tok = &rest_tok[eq_idx + 1..];
                }
                if !rest_tok.is_empty() {
                    sub_tokens.push(rest_tok);
                }
            }

            let mut specs: Vec<ExtVarSpec> = Vec::new();
            let mut seen: HashSet<String> = HashSet::new();
            let mut idx = 0;
            while idx < sub_tokens.len() {
                let name = sub_tokens[idx];
                if name == "=" || !is_valid_stata_varname(name) {
                    return Err(SessionError::syntax(format!("{name} invalid name")));
                }
                if !seen.insert(name.to_string()) {
                    return Err(SessionError::syntax(format!(
                        "variable {name} already specified"
                    )));
                }
                idx += 1;
                let col = if sub_tokens.get(idx) == Some(&"=") {
                    idx += 1;
                    let col_tok = *sub_tokens
                        .get(idx)
                        .ok_or_else(|| SessionError::syntax("invalid column specification"))?;
                    let col_idx = parse_col_letters(col_tok).ok_or_else(|| {
                        SessionError::syntax(format!("invalid column specification {col_tok}"))
                    })?;
                    idx += 1;
                    Some(col_idx)
                } else {
                    None
                };
                specs.push(ExtVarSpec {
                    name: name.to_string(),
                    col,
                });
            }
            Ok((specs, raw_path))
        }
    }
}

/// Resolve Stata 19.5's `import excel` path rules with fail-closed workspace confinement (every
/// candidate path is authorized via `resolve_read_path` before any `fs_exists` check):
/// - Normalizes `\` to `/` (Stata 19.5 on Unix resolves `a.b\c[.xlsx]` to `a.b/c.xlsx`).
/// - Rejects trailing `/` with `r(198)`.
/// - Bare or path-final `..` is authorized directly so confinement escapes return `r(603)` and
///   in-workspace directories return `r(601)`.
/// - Two or more trailing dots on a non-`..` basename authorize `norm - 1 dot` and `norm - 2 dots`
///   first; if `norm - 2 dots` is missing/dir -> `r(601)`, else if `norm - 1 dot` is missing/dir
///   -> `r(603)`.
/// - A single trailing dot on a non-`.` basename strips the trailing dot with no literal fallback.
/// - Otherwise, if the basename has no extension (including dotfiles like `.hidden`), checks
///   `<norm>.xls`, then `<norm>.xlsx`, then literal `<norm>`.
/// - Otherwise opens `<norm>` verbatim.
fn resolve_import_excel_path(session: &StataSession, raw: &str) -> Result<PathBuf, SessionError> {
    let norm = raw.replace('\\', "/");
    if norm.ends_with('/') {
        return Err(SessionError::syntax(format!(
            "invalid file specification {raw}"
        )));
    }
    let fname = norm.rsplit('/').next().unwrap_or("");
    if fname == ".." {
        let path = session.resolve_read_path(&norm)?;
        return Err(io_error(601, format!("file {} not found", path.display())));
    }
    if fname.ends_with("..") {
        let target_path = session.resolve_read_path(&norm[..norm.len() - 1])?;
        let check_path = session.resolve_read_path(&norm[..norm.len() - 2])?;
        if !session.fs_exists(&check_path) || session.fs_is_dir(&check_path) {
            return Err(io_error(
                601,
                format!("file {} not found", check_path.display()),
            ));
        }
        if !session.fs_exists(&target_path) || session.fs_is_dir(&target_path) {
            return Err(io_error(
                603,
                format!("file {} could not be opened", target_path.display()),
            ));
        }
        return Ok(target_path);
    }
    if fname.ends_with('.') && fname != "." {
        let path = session.resolve_read_path(&norm[..norm.len() - 1])?;
        if !session.fs_exists(&path) || session.fs_is_dir(&path) {
            return Err(io_error(601, format!("file {} not found", path.display())));
        }
        return Ok(path);
    }
    if !fname.is_empty() && fname != "." && Path::new(fname).extension().is_none() {
        let xls = session.resolve_read_path(format!("{norm}.xls"))?;
        let xlsx = session.resolve_read_path(format!("{norm}.xlsx"))?;
        let literal = session.resolve_read_path(&norm)?;
        if session.fs_exists(&xls) && !session.fs_is_dir(&xls) {
            return Ok(xls);
        }
        if session.fs_exists(&xlsx) && !session.fs_is_dir(&xlsx) {
            return Ok(xlsx);
        }
        if session.fs_exists(&literal) && !session.fs_is_dir(&literal) {
            return Ok(literal);
        }
        return Err(io_error(601, format!("file {} not found", xls.display())));
    }
    let path = session.resolve_read_path(&norm)?;
    if !session.fs_exists(&path) || session.fs_is_dir(&path) {
        return Err(io_error(601, format!("file {} not found", path.display())));
    }
    Ok(path)
}

/// Apply Stata 19.5's `export excel` extension and trailing-dot rule:
/// - Rejects trailing `/` with `r(198)`.
/// - Bare `"."` resolves to `"..xlsx"`.
/// - Splits basename on `/` and `\`; preserves `"."` / `".."` basenames verbatim for confinement
///   and directory checks (`r(603)`).
/// - Strips exactly one trailing `.` on any other basename ending in `.` (`a.` -> `a`,
///   `a..` -> `a.`, `a.b.` -> `a.b`, `.h.` -> `.h`, `dir.v1/sub.` -> `dir.v1/sub`).
/// - Otherwise appends `.xlsx` when the basename has no extension (`Path::extension().is_none()`).
fn apply_export_excel_extension(raw: &str) -> Result<String, SessionError> {
    if raw.ends_with(['/', '\\']) {
        return Err(SessionError::syntax(format!(
            "invalid file specification {raw}"
        )));
    }
    if raw == "." {
        return Ok("..xlsx".to_string());
    }
    let fname = raw.rsplit(['/', '\\']).next().unwrap_or("");
    if fname == "." || fname == ".." {
        return Ok(raw.to_string());
    }
    if fname.ends_with('.') {
        return Ok(raw[..raw.len() - 1].to_string());
    }
    if !fname.is_empty() && Path::new(fname).extension().is_none() {
        return Ok(format!("{raw}.xlsx"));
    }
    Ok(raw.to_string())
}

/// Apply Stata 19.5's `putexcel` extension and trailing-dot rule:
/// - Rejects trailing `/` or `\` with `r(198)`.
/// - Bare `"."` resolves to `"..xlsx"`.
/// - Splits basename on `/` and `\`; preserves `"."`, `".."`, and any trailing-dot basename
///   verbatim (`pe_dot.` -> `pe_dot.`, `pe_two..` -> `pe_two..`, `.pe_hid.` -> `.pe_hid.`).
/// - Otherwise appends `.xlsx` when the basename has no extension (`Path::extension().is_none()`).
fn apply_putexcel_extension(raw: &str) -> Result<String, SessionError> {
    if raw.ends_with(['/', '\\']) {
        return Err(SessionError::syntax(format!(
            "invalid file specification {raw}"
        )));
    }
    if raw == "." {
        return Ok("..xlsx".to_string());
    }
    let fname = raw.rsplit(['/', '\\']).next().unwrap_or("");
    if fname == "." || fname == ".." || fname.ends_with('.') {
        return Ok(raw.to_string());
    }
    if !fname.is_empty() && Path::new(fname).extension().is_none() {
        return Ok(format!("{raw}.xlsx"));
    }
    Ok(raw.to_string())
}

/// Execute `import excel [extvarlist using] <file> [, describe sheet() cellrange() firstrow allstring case() clear]`.
pub fn exec_import_excel(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let opts = parse_import_options(opts_raw)?;
    let (extvarlist, raw_path) = parse_import_excel_main(main)?;
    if !extvarlist.is_empty() && (opts.describe || opts.firstrow || opts.case_specified) {
        return Err(SessionError::syntax(
            "extvarlist may not be combined with firstrow, case(), or describe",
        ));
    }
    // Validate `cellrange()` syntax before checking the file or mutating memory.
    let cellrange = opts
        .cellrange
        .as_deref()
        .map(|spec| parse_cellrange(spec).map(|parsed| (spec, parsed)))
        .transpose()?;

    let path = resolve_import_excel_path(session, &raw_path)?;
    // Open and validate the workbook container (`r(603)` if corrupt/unreadable) before checking
    // `r(4)` or clearing memory, matching live Stata 19.5.
    let read = if opts.describe {
        SheetsRead::Extents
    } else {
        SheetsRead::One(opts.sheet.as_deref())
    };
    let wb = open_excel_workbook(session, &path, read)?;
    if opts.describe {
        return import_excel_describe_opened(session, &path, wb);
    }
    // Black-box Stata 19.5: after the workbook container is validated, reject any non-empty
    // dataset in memory (clean or dirty, variables or observations) unless `clear` is specified.
    if !opts.clear && (session.dataset().n_vars() > 0 || session.dataset().n_obs() > 0) {
        return Err(SessionError::runtime(4, "no; data in memory would be lost"));
    }
    import_excel_resolved(session, &path, wb, &opts, &extvarlist, cellrange)
}

/// Import an Excel file from a literal, already-resolved path (bypassing command-line quoting
/// and `cd`-relative lookup; still enforces workspace confinement).
pub(crate) fn import_excel_path(
    session: &mut StataSession,
    path: &Path,
    firstrow: bool,
    clear: bool,
) -> Result<(), SessionError> {
    let path = session.authorize_path(path, crate::session::PathAccess::Read)?;
    if !session.fs_exists(&path) || session.fs_is_dir(&path) {
        return Err(io_error(601, format!("file {} not found", path.display())));
    }
    let wb = open_excel_workbook(session, &path, SheetsRead::One(None))?;
    if !clear && (session.dataset().n_vars() > 0 || session.dataset().n_obs() > 0) {
        return Err(SessionError::runtime(4, "no; data in memory would be lost"));
    }
    let opts = ImportOptions {
        clear,
        firstrow,
        ..ImportOptions::default()
    };
    import_excel_resolved(session, &path, wb, &opts, &[], None)
}

fn import_excel_resolved(
    session: &mut StataSession,
    path: &Path,
    wb: OpenedWorkbook,
    opts: &ImportOptions,
    extvarlist: &[ExtVarSpec],
    cellrange: Option<(&str, CellSpec)>,
) -> Result<(), SessionError> {
    // Once the workbook container is opened and syntax is valid, the data in memory is replaced
    // even if the worksheet, cell range, or extvarlist bounds then turn out to be unusable.
    session.set_dataset(StataDataset::new());
    let sheet = load_sheet_from_opened(session, path, wb, opts.sheet.as_deref())?;
    let calamine_used = range_rect(&sheet.range);
    let used_strict = union_cell_rect(calamine_used, sheet.xml_bounds);
    let used_with_empty_rows = union_cell_rect(calamine_used, sheet.xml_bounds_with_empty_rows);
    let has_explicit_end_col = cellrange
        .as_ref()
        .is_some_and(|(_, (_, end))| end.is_some());
    let rect = match cellrange {
        Some((text, parsed)) => Some(resolve_cellrange(text, parsed, used_strict)?),
        None if !extvarlist.is_empty() => used_with_empty_rows,
        None => used_strict,
    };

    let mut dataset;
    if !extvarlist.is_empty() {
        let Some((r0, c0, r1, c1)) = rect else {
            return Err(SessionError::runtime(3001, "worksheet is empty"));
        };
        // Black-box Stata 19.5: `max_col` is `c1` when `cellrange` gives an explicit end column
        // and `c1 + 1` otherwise (no cap at `XFD` = `16_383`); total `extvarlist` length is capped
        // at `max_col + 1`, explicit `=COL` must lie in `c0..=max_col`, and positional variables
        // read `c0 + k` (producing missing values past the sheet's populated columns, including
        // past `XFD`).
        let max_col = if has_explicit_end_col {
            c1
        } else {
            c1.saturating_add(1)
        };
        if extvarlist.len() > (max_col as usize) + 1 {
            return Err(SessionError::syntax("too many variables specified"));
        }
        let mut pos_offset: u32 = 0;
        let mut cols_to_read: Vec<(&str, u32)> = Vec::with_capacity(extvarlist.len());
        for spec in extvarlist {
            let col_idx = match spec.col {
                Some(explicit_col) => {
                    if explicit_col < c0 || explicit_col > max_col {
                        return Err(SessionError::syntax(format!(
                            "column {} out of range",
                            column_letters(explicit_col)
                        )));
                    }
                    explicit_col
                }
                None => {
                    let target = c0
                        .checked_add(pos_offset)
                        .ok_or_else(|| SessionError::syntax("column out of range"))?;
                    pos_offset = pos_offset.saturating_add(1);
                    target
                }
            };
            cols_to_read.push((spec.name.as_str(), col_idx));
        }
        let n_obs = (r1 - r0 + 1) as usize;
        dataset = StataDataset::with_obs(n_obs);
        for (name, col_idx) in cols_to_read {
            let (data, fmt) = build_column(&sheet, col_idx, r0..=r1, opts.allstring);
            dataset.add_variable(StataVariable::with_metadata(
                name.to_string(),
                None,
                fmt,
                None,
                data,
            ))?;
        }
    } else if let Some((r0, c0, r1, c1)) = rect {
        let data_start = if opts.firstrow { r0 + 1 } else { r0 };
        let n_obs = if data_start > r1 {
            0
        } else {
            (r1 - data_start + 1) as usize
        };
        dataset = StataDataset::with_obs(n_obs);
        let names = match opts.firstrow {
            true => header_names(&sheet, r0, c0..=c1, opts.case)?,
            false => (c0..=c1).map(|col| (column_letters(col), None)).collect(),
        };
        for (col, (name, label)) in (c0..=c1).zip(names) {
            let (data, fmt) = if n_obs == 0 {
                (ColumnData::Byte(PackedCol::new()), String::new())
            } else {
                build_column(&sheet, col, data_start..=r1, opts.allstring)
            };
            dataset.add_variable(StataVariable::with_metadata(name, label, fmt, None, data))?;
        }
    } else {
        dataset = StataDataset::with_obs(0);
    }

    session.write_output_line(&format!(
        "({} {}, {} obs)",
        dataset.n_vars(),
        if dataset.n_vars() == 1 { "var" } else { "vars" },
        dataset.n_obs()
    ));
    session.set_dataset(dataset);
    Ok(())
}

// ===========================================================================
// export excel
// ===========================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SheetMode {
    /// Write into the sheet without clearing it first.
    Modify,
    /// Clear the sheet before writing.
    Replace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum HeaderMode {
    Names,
    Labels,
}

#[derive(Debug, Default)]
struct ExportOptions {
    replace: bool,
    sheet: Option<String>,
    sheet_mode: Option<SheetMode>,
    header: Option<HeaderMode>,
    nolabel: bool,
    missing: Option<String>,
    cell: Option<(u32, u32)>,
    /// `keepcellfmt`: an overwritten cell keeps its existing style for non-date numbers.
    keepcellfmt: bool,
    /// `datestring()`: dates become texts in this format.
    datestring: Option<DisplayFormat>,
}

/// Split `"name", modify` at the first comma outside double quotes.
fn split_sheet_arg(arg: &str) -> (&str, Option<&str>) {
    let mut in_quotes = false;
    for (idx, c) in arg.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ',' if !in_quotes => return (&arg[..idx], Some(&arg[idx + 1..])),
            _ => {}
        }
    }
    (arg, None)
}

fn parse_export_options(opts_raw: &str) -> Result<ExportOptions, SessionError> {
    let mut out = ExportOptions::default();
    for opt in parse_options(opts_raw)? {
        let name = opt.name.as_str();
        match (name, opt.arg) {
            ("replace", None) => out.replace = true,
            ("sheetmodify", None) => out.sheet_mode = Some(SheetMode::Modify),
            ("sheetreplace", None) => out.sheet_mode = Some(SheetMode::Replace),
            ("nolabel", None) => out.nolabel = true,
            ("keepcellfmt", None) => out.keepcellfmt = true,
            (n, Some(arg)) if is_abbrev(n, "sheet", 2) => {
                if out.sheet.is_some() {
                    return Err(SessionError::syntax(
                        "option sheet() specified more than once",
                    ));
                }
                let (sheet_name, modifier) = split_sheet_arg(&arg);
                out.sheet = Some(unquote_arg(sheet_name)?);
                match modifier.map(|m| m.trim().to_ascii_lowercase()) {
                    None => {}
                    Some(m) if m == "modify" => out.sheet_mode = Some(SheetMode::Modify),
                    Some(m) if m == "replace" => out.sheet_mode = Some(SheetMode::Replace),
                    Some(m) => {
                        return Err(SessionError::syntax(format!("sheet(): {m} not allowed")));
                    }
                }
            }
            (n, Some(arg)) if is_abbrev(n, "firstrow", 5) => {
                let mode = arg.trim().to_ascii_lowercase();
                out.header = Some(if is_abbrev(&mode, "varlabels", 4) {
                    HeaderMode::Labels
                } else if is_abbrev(&mode, "variables", 3) {
                    HeaderMode::Names
                } else {
                    return Err(SessionError::syntax(format!(
                        "firstrow({mode}) invalid; specify variables or varlabels"
                    )));
                });
            }
            (n, Some(arg)) if is_abbrev(n, "missing", 4) => {
                out.missing = Some(unquote_arg(&arg)?);
            }
            (n, Some(arg)) if is_abbrev(n, "datestring", 4) => {
                let text = unquote_arg(&arg)?;
                let format = parse_display_format(&text);
                let format = format.filter(|f| matches!(f, DisplayFormat::Time { .. }));
                if out.datestring.is_some() || (format.is_none() && !text.is_empty()) {
                    return Err(SessionError::syntax(format!("invalid datestring({text})")));
                }
                out.datestring = format;
            }
            ("cell", Some(arg)) => {
                let spec = unquote_arg(&arg)?;
                out.cell = Some(
                    parse_cell_ref(&spec)
                        .ok_or_else(|| SessionError::syntax(format!("invalid cell({spec})")))?,
                );
            }
            (other, _) => {
                return Err(SessionError::option_not_allowed(other));
            }
        }
    }
    Ok(out)
}

type ExportMain = (String, String, Option<String>, Option<InRange>, bool);

fn parse_export_main(main: &str) -> Result<ExportMain, SessionError> {
    let tokens = split_quoted_tokens(main)?;
    if tokens.is_empty() {
        return Err(SessionError::runtime(
            100,
            "export excel requires a filename",
        ));
    }
    if let [single] = tokens.as_slice() {
        return Ok((
            String::new(),
            unquote_stata_string(single)?,
            None,
            None,
            true,
        ));
    }
    if let Some(using_idx) = tokens.iter().position(|t| t == "using") {
        let path_token = tokens
            .get(using_idx + 1)
            .ok_or_else(|| SessionError::syntax("export excel ... using requires a filename"))?;
        let raw_path = unquote_stata_string(path_token)?;
        let before = tokens[..using_idx].join(" ");
        let after = tokens[using_idx + 2..].join(" ");
        let (varlist, if_before, in_before) = extract_if_in(&before)?;
        let (extra_after, if_after, in_after) = extract_if_in(&after)?;
        if !extra_after.trim().is_empty() {
            return Err(SessionError::syntax(format!(
                "invalid syntax `{}`",
                extra_after.trim()
            )));
        }
        if (if_before.is_some() && if_after.is_some())
            || (in_before.is_some() && in_after.is_some())
        {
            return Err(SessionError::syntax("duplicate if or in qualifier"));
        }
        Ok((
            varlist,
            raw_path,
            if_before.or(if_after),
            in_before.or(in_after),
            true,
        ))
    } else {
        let (prefix, if_expr, in_range) = extract_if_in(main)?;
        let ptoks = split_quoted_tokens(&prefix)?;
        match ptoks.as_slice() {
            [path] => Ok((
                String::new(),
                unquote_stata_string(path)?,
                if_expr,
                in_range,
                true,
            )),
            [var_tokens @ .., path] if !var_tokens.is_empty() => Ok((
                var_tokens.join(" "),
                unquote_stata_string(path)?,
                if_expr,
                in_range,
                false,
            )),
            _ => Err(SessionError::syntax(
                "export excel expects `[varlist] using <filename> [if] [in]`",
            )),
        }
    }
}

/// One cell written by `export excel` or `putexcel`.
#[derive(Debug, Clone)]
enum OutCell {
    Number {
        value: f64,
        num_fmt: Option<NumFmt>,
    },
    Text(String),
    Formula(String),
    /// Removes the cell.
    Blank,
    /// A cell without a value, which still counts for the size of a new sheet.
    Empty,
    /// Only the number format of a cell (`putexcel A1, nformat()`); a new cell stays without a value.
    Style(Option<NumFmt>),
    /// A text, a formula or an empty cell with a number format.
    Styled(Box<OutCell>, NumFmt),
}

/// Which cells keep the style that they have in the workbook when a number is written over them.
/// Texts and formulas always do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeepStyles {
    No,
    /// `export excel, keepcellfmt`: all but dates.
    KeepCellFmt,
    /// `putexcel`: those written without `nformat()`.
    Unformatted,
}

/// Excel number format attached to a written number.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum NumFmt {
    Builtin(u8),
    Custom(String),
}

type SheetCells = BTreeMap<(u32, u16), OutCell>;

impl OutCell {
    /// The cell without the number format of a [`Self::Styled`].
    fn bare(&self) -> &OutCell {
        match self {
            OutCell::Styled(cell, _) => cell,
            cell => cell,
        }
    }

    /// What the cell holds, unless it is only a format, and its number format.
    fn into_parts(self) -> (Option<OutCell>, Option<NumFmt>) {
        match self {
            OutCell::Style(num_fmt) => (None, num_fmt),
            OutCell::Styled(cell, num_fmt) => (Some(*cell), Some(num_fmt)),
            OutCell::Number { value, num_fmt } => {
                let bare = OutCell::Number {
                    value,
                    num_fmt: None,
                };
                (Some(bare), num_fmt)
            }
            cell => (Some(cell), None),
        }
    }

    fn num_fmt(&self) -> Option<&NumFmt> {
        match self {
            OutCell::Styled(_, num_fmt) => Some(num_fmt),
            OutCell::Number { num_fmt, .. } | OutCell::Style(num_fmt) => num_fmt.as_ref(),
            _ => None,
        }
    }

    fn from_parts(cell: Option<OutCell>, num_fmt: Option<NumFmt>) -> OutCell {
        match (cell, num_fmt) {
            (None, num_fmt) => OutCell::Style(num_fmt),
            (Some(OutCell::Number { value, .. }), num_fmt) => OutCell::Number { value, num_fmt },
            (Some(cell), None) => cell,
            (Some(cell), Some(num_fmt)) => OutCell::Styled(Box::new(cell), num_fmt),
        }
    }

    /// Writes `new` over this cell, which waits for `putexcel save`. Black-box Stata 19.5: the
    /// format that is there stays if `new` has none. With [`KeepStyles::No`], a number or a missing
    /// value takes all formats away, its own too.
    fn write(&mut self, new: OutCell, keep_styles: KeepStyles) {
        let (old, there) = std::mem::replace(self, OutCell::Empty).into_parts();
        let (new, given) = new.into_parts();
        let is_plain = matches!(new, Some(OutCell::Number { .. } | OutCell::Empty));
        let num_fmt = match is_plain && keep_styles == KeepStyles::No {
            true => Some(NumFmt::Builtin(0)),
            false => given.or(there),
        };
        *self = OutCell::from_parts(new.or(old), num_fmt);
    }
}

// ===========================================================================
// export excel into an existing workbook: surgical OOXML package modification
// ===========================================================================
//
// `sheet(..., modify)` / `sheet(..., replace)` / `modify` on an existing `.xlsx` edit the ZIP
// package in place instead of rebuilding the workbook from cached cell values. Every part other
// than the target worksheet is raw-copied byte for byte (formulas, error cells, styles, defined
// names, drawings, untouched sheets, `workbookPr date1904`, document properties); the edit only
// rewrites the target worksheet's `<sheetData>` (and `<dimension>`), appends to
// `xl/sharedStrings.xml` and `xl/styles.xml`, and registers a new worksheet in `workbook.xml`,
// its relationships, and `[Content_Types].xml` when the sheet does not exist yet.
// `xl/calcChain.xml` (a recalculation cache) is dropped only when a formula cell on the target
// sheet is overwritten or cleared. Date cells use the workbook's own 1900 or 1904 epoch.
//
// Packages or targets that cannot be edited without risking corruption (not a ZIP package,
// encrypted, strict OOXML, chart sheets, prefixed worksheet XML, external non-hyperlink
// relationships on the target sheet, writes into table or pivot-table ranges, partial
// overwrites of array formulas, or orphaning shared formulas) fail with `_rc = 603` before the
// file is touched; the final write is atomic (temporary file + rename).

const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const REL_TYPE_WORKSHEET: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet";
const REL_TYPE_SHARED_STRINGS: &str =
    "http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings";
const CT_WORKSHEET: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml";
const CT_SHARED_STRINGS: &str =
    "application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml";
const XML_DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

fn unsafe_to_modify(path: &Path, why: impl std::fmt::Display) -> SessionError {
    io_error(
        603,
        format!(
            "file {} cannot be modified safely: {why}; the file was not changed",
            path.display()
        ),
    )
}

// ---------------------------------------------------------------------------
// Minimal XML scanning (machine-written OOXML parts)
// ---------------------------------------------------------------------------

fn xml_escape(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' if attribute => out.push_str("&quot;"),
            '\t' | '\n' | '\r' if attribute => out.push_str(&format!("&#{};", u32::from(ch))),
            _ => out.push(ch),
        }
    }
    out
}

fn xml_unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        let Some(semi) = tail.find(';') else {
            out.push_str(tail);
            return out;
        };
        let entity = &tail[1..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => entity
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match decoded {
            Some(c) => out.push(c),
            None => out.push_str(&tail[..=semi]),
        }
        rest = &tail[semi + 1..];
    }
    out.push_str(rest);
    out
}

/// Spreadsheet text for a shared-string `<t>`: XML-escaped, with characters XML 1.0 cannot carry
/// (and literal `_xHHHH_` sequences) written as OOXML `_xHHHH_` escapes.
fn sst_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    for (i, &ch) in chars.iter().enumerate() {
        let looks_escaped = ch == '_'
            && chars.get(i + 1) == Some(&'x')
            && chars.get(i + 6) == Some(&'_')
            && chars[i + 2..i + 6].iter().all(char::is_ascii_hexdigit);
        if looks_escaped {
            out.push_str("_x005F_");
        } else if (ch < ' ' && !matches!(ch, '\t' | '\n' | '\r'))
            || ch == '\u{FFFE}'
            || ch == '\u{FFFF}'
        {
            out.push_str(&format!("_x{:04X}_", u32::from(ch)));
        } else {
            out.push_str(&xml_escape(&ch.to_string(), false));
        }
    }
    out
}

/// Index just past the `>` that closes the tag whose attributes start at `from` (quote-aware).
fn tag_end(xml: &str, from: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    for (i, &b) in xml.as_bytes().iter().enumerate().skip(from) {
        match quote {
            Some(q) if b == q => quote = None,
            Some(_) => {}
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i + 1),
            None => {}
        }
    }
    None
}

/// Byte range of the first start (or empty-element) tag `<name ...>` at or after the markup
/// boundary `from`, at ANY depth. Markup-aware ([`next_markup`]): text inside comments,
/// processing instructions and CDATA sections is never matched. Production code locates
/// elements structurally ([`root_element`], [`find_child`], [`child_tags`], [`find_at_depth`]);
/// this is kept for tests.
#[cfg(test)]
fn find_tag(xml: &str, name: &str, from: usize) -> Option<(usize, usize)> {
    let mut pos = from;
    while let Some((kind, s, e)) = next_markup(xml, pos, xml.len()).ok()? {
        if matches!(kind, Markup::Start { .. }) && tag_name(&xml[s..e]) == name {
            return Some((s, e));
        }
        pos = e;
    }
    None
}

/// The direct child start tags named `name` of the element whose start tag spans `parent`, in
/// document order, found depth-aware from the parent's start tag ([`next_markup`]: comments,
/// processing instructions and CDATA sections are skipped whole; deeper descendants, such as
/// an `extLst` payload, are never matched). Empty for an empty-element parent; `None` when the
/// parent's content is mis-nested, malformed or unterminated.
fn child_tags(xml: &str, parent: (usize, usize), name: &str) -> Option<Vec<(usize, usize)>> {
    let mut out = Vec::new();
    scan_children(xml, parent, |s, e| {
        if tag_name(&xml[s..e]) == name {
            out.push((s, e));
        }
        false
    })?;
    Some(out)
}

/// The first direct child start tag named `name` of the element whose start tag spans
/// `parent` ([`child_tags`]; stops at the first match).
fn find_child(xml: &str, parent: (usize, usize), name: &str) -> Option<(usize, usize)> {
    let mut found = None;
    scan_children(xml, parent, |s, e| {
        if tag_name(&xml[s..e]) == name {
            found = Some((s, e));
            return true;
        }
        false
    })?;
    found
}

/// Visit the direct child start tags of the element whose start tag spans `parent` until
/// `visit` returns `true` or the parent's own end tag is reached. End tags are matched by name
/// against a stack of open elements. `None` for mis-nested, malformed or unterminated content
/// (before the scan stopped).
fn scan_children(
    xml: &str,
    parent: (usize, usize),
    mut visit: impl FnMut(usize, usize) -> bool,
) -> Option<()> {
    let (start, tag_end) = parent;
    if is_empty_element(&xml[start..tag_end]) {
        return Some(());
    }
    let mut open: Vec<&str> = Vec::new();
    let mut pos = tag_end;
    while let Some((kind, s, e)) = next_markup(xml, pos, xml.len()).ok()? {
        match kind {
            Markup::Start { empty } => {
                if open.is_empty() && visit(s, e) {
                    return Some(());
                }
                if !empty {
                    open.push(tag_name(&xml[s..e]));
                }
            }
            Markup::End => {
                let name = end_tag_name(&xml[s..e]);
                match open.pop() {
                    Some(top) if top == name => {}
                    Some(_) => return None,
                    None => {
                        return (name == tag_name(&xml[start..tag_end])).then_some(());
                    }
                }
            }
            Markup::Opaque => {}
        }
        pos = e;
    }
    None
}

/// The first start tag named `name` at nesting `depth` (0 = the document element) of `xml`,
/// scanned depth-aware FROM BYTE 0 ([`next_markup`]): for a document prefix such as the
/// worksheet head kept before `<sheetData>`. `None` on malformed or mis-nested markup.
fn find_at_depth(xml: &str, name: &str, depth: usize) -> Option<(usize, usize)> {
    let mut open: Vec<&str> = Vec::new();
    let mut pos = 0;
    while let Some((kind, s, e)) = next_markup(xml, pos, xml.len()).ok()? {
        match kind {
            Markup::Start { empty } => {
                let tag = tag_name(&xml[s..e]);
                if open.len() == depth && tag == name {
                    return Some((s, e));
                }
                if !empty {
                    open.push(tag);
                }
            }
            Markup::End => {
                if open.pop()? != end_tag_name(&xml[s..e]) {
                    return None;
                }
            }
            Markup::Opaque => {}
        }
        pos = e;
    }
    None
}

fn is_empty_element(tag: &str) -> bool {
    tag.trim_end_matches('>').trim_end().ends_with('/')
}

/// Kind of one markup construct found by [`next_markup`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Markup {
    /// A start tag `<name ...>`, or an empty-element tag `<name .../>` when `empty`.
    Start { empty: bool },
    /// An end tag `</name>`.
    End,
    /// A comment `<!--...-->`, processing instruction `<?...?>` or CDATA section
    /// `<![CDATA[...]]>`: it never nests, and its text (which may hold `<`, `>`, quotes or
    /// tag-like text such as `</row>`) is not markup.
    Opaque,
}

/// The next markup construct starting at or after `from` and ending by `limit`, as
/// `(kind, start, end)` with `xml[start] == '<'`; `Ok(None)` when no `<` remains before `limit`.
/// Tags end at the first `>` outside a single- or double-quoted attribute value; comments,
/// processing instructions and CDATA sections end at their own terminator (`-->`, `?>`, `]]>`),
/// whatever they contain. `Err(())` for an unterminated construct, a document type declaration,
/// or a `<` that starts no construct.
fn next_markup(xml: &str, from: usize, limit: usize) -> Result<Option<(Markup, usize, usize)>, ()> {
    let Some(rel) = xml.get(from..limit).ok_or(())?.find('<') else {
        return Ok(None);
    };
    let start = from + rel;
    let rest = &xml[start..limit];
    for (open, close) in [("<!--", "-->"), ("<![CDATA[", "]]>"), ("<?", "?>")] {
        if let Some(inner) = rest.strip_prefix(open) {
            let body = inner.find(close).ok_or(())?;
            return Ok(Some((
                Markup::Opaque,
                start,
                start + open.len() + body + close.len(),
            )));
        }
    }
    let (end_tag, name_at) = match rest.as_bytes().get(1) {
        Some(b'/') => (true, start + 2),
        Some(b'!') | None => return Err(()),
        Some(_) => (false, start + 1),
    };
    let end = tag_end(xml, name_at).filter(|&e| e <= limit).ok_or(())?;
    let tag = &xml[start..end];
    if end_tag {
        return if end_tag_name(tag).is_empty() {
            Err(())
        } else {
            Ok(Some((Markup::End, start, end)))
        };
    }
    if tag_name(tag).is_empty() {
        return Err(());
    }
    let empty = is_empty_element(tag);
    Ok(Some((Markup::Start { empty }, start, end)))
}

/// Element name of an end tag `</name>`.
fn end_tag_name(tag: &str) -> &str {
    tag.strip_prefix("</")
        .unwrap_or(tag)
        .trim_end_matches('>')
        .trim_end()
}

/// Byte range `(close_start, close_end)` of the end tag that closes the element whose start tag
/// spans `start..tag_end` (`(tag_end, tag_end)` for an empty-element tag). Depth-aware: nested
/// elements of any name (the element's own name included, as in an `<extLst>` nested within an
/// `<extLst>`) are matched start-to-end by name, and comments, processing instructions and CDATA
/// sections are skipped whole ([`next_markup`]). `None` when the element is unterminated or its
/// content is mis-nested or malformed.
fn element_close(xml: &str, start: usize, tag_end: usize) -> Option<(usize, usize)> {
    if is_empty_element(&xml[start..tag_end]) {
        return Some((tag_end, tag_end));
    }
    let mut open = vec![tag_name(&xml[start..tag_end])];
    let mut pos = tag_end;
    while let Some((kind, s, e)) = next_markup(xml, pos, xml.len()).ok()? {
        match kind {
            Markup::Start { empty: false } => open.push(tag_name(&xml[s..e])),
            Markup::End => {
                if open.pop()? != end_tag_name(&xml[s..e]) {
                    return None;
                }
                if open.is_empty() {
                    return Some((s, e));
                }
            }
            Markup::Start { empty: true } | Markup::Opaque => {}
        }
        pos = e;
    }
    None
}

/// Byte range of the whole `<name>` element whose start tag spans `start..tag_end`
/// ([`element_close`]; `None` when the start tag names another element).
fn element_span(xml: &str, name: &str, start: usize, tag_end: usize) -> Option<(usize, usize)> {
    if tag_name(&xml[start..tag_end]) != name {
        return None;
    }
    element_close(xml, start, tag_end).map(|(_, end)| (start, end))
}

/// Keep character data found between child elements: whitespace-only runs are layout and are
/// dropped (rewritten parts carry no indentation); anything else is kept verbatim.
fn push_text(text: &str, nodes: &mut Vec<String>) {
    if !text.trim().is_empty() {
        nodes.push(text.to_string());
    }
}

/// Attributes of a start tag (`name`, value as written) in document order.
fn raw_tag_attrs(tag: &str) -> impl Iterator<Item = (&str, &str)> {
    let inner = tag.strip_prefix('<').unwrap_or(tag);
    let name_end = inner
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(inner.len());
    let mut rest = &inner[name_end..];
    std::iter::from_fn(move || {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let name = rest[..eq].trim();
        if name.is_empty() || name.contains(['>', '/', '<']) {
            return None;
        }
        let after = rest[eq + 1..].trim_start();
        let q = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let close = after[1..].find(q)?;
        rest = &after[close + 2..];
        Some((name, &after[1..=close]))
    })
}

/// Attributes of a start tag (`name`, decoded value) in document order.
fn tag_attrs(tag: &str) -> Vec<(String, String)> {
    raw_tag_attrs(tag)
        .map(|(n, v)| (n.to_string(), xml_unescape(v)))
        .collect()
}

fn tag_attr(tag: &str, name: &str) -> Option<String> {
    raw_tag_attrs(tag)
        .find(|(n, _)| *n == name)
        .map(|(_, v)| xml_unescape(v))
}

fn tag_name(tag: &str) -> &str {
    let inner = tag.strip_prefix('<').unwrap_or(tag);
    let end = inner
        .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
        .unwrap_or(inner.len());
    &inner[..end]
}

/// Rebuild a start tag with `name` set to `value` (replacing or appending the attribute).
fn with_attr(tag: &str, name: &str, value: &str) -> String {
    let element = tag_name(tag);
    let empty = is_empty_element(tag);
    let mut attrs = tag_attrs(tag);
    match attrs.iter_mut().find(|(n, _)| n == name) {
        Some(slot) => slot.1 = value.to_string(),
        None => attrs.push((name.to_string(), value.to_string())),
    }
    render_tag(element, &attrs, empty)
}

fn render_tag(element: &str, attrs: &[(String, String)], empty: bool) -> String {
    let mut out = format!("<{element}");
    for (n, v) in attrs {
        out.push_str(&format!(" {n}=\"{}\"", xml_escape(v, true)));
    }
    out.push_str(if empty { "/>" } else { ">" });
    out
}

/// Every start tag `<name ...>` in `xml[from..to]` at any depth (markup-aware, see
/// [`find_tag`]), as byte ranges. Kept for tests.
#[cfg(test)]
fn all_tags(xml: &str, name: &str, from: usize, to: usize) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut pos = from;
    while let Some((s, e)) = find_tag(xml, name, pos) {
        if e > to {
            break;
        }
        out.push((s, e));
        pos = e;
    }
    out
}

/// Start tag of the document element: the first start tag after the prolog, scanned from byte
/// 0 by [`next_markup`] (the XML declaration, comments and processing instructions are skipped
/// whole, so tag-like text inside them is never taken for the root). `None` for a document type
/// declaration (OOXML parts may not carry one), a stray end tag or malformed markup.
fn root_element(xml: &str) -> Option<(usize, usize)> {
    let mut pos = 0;
    loop {
        let (kind, s, e) = next_markup(xml, pos, xml.len()).ok()??;
        match kind {
            Markup::Start { .. } => return Some((s, e)),
            Markup::Opaque => pos = e,
            Markup::End => return None,
        }
    }
}

/// The document element's start tag when it is named `name` ([`root_element`]).
fn root_named(xml: &str, name: &str) -> Option<(usize, usize)> {
    root_element(xml).filter(|&(s, e)| tag_name(&xml[s..e]) == name)
}

/// The direct child `child` of the document element named `root` ([`root_named`],
/// [`find_child`]).
fn root_child(xml: &str, root: &str, child: &str) -> Option<(usize, usize)> {
    find_child(xml, root_named(xml, root)?, child)
}

// ---------------------------------------------------------------------------
// Package paths and relationships
// ---------------------------------------------------------------------------

/// Resolve a relationship `target` relative to the directory of `source_part`.
fn resolve_part(source_part: &str, target: &str) -> String {
    let mut segments: Vec<&str> = if let Some(abs) = target.strip_prefix('/') {
        return normalize_part(abs);
    } else {
        source_part
            .rsplit_once('/')
            .map_or(Vec::new(), |(dir, _)| dir.split('/').collect())
    };
    for seg in target.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
    }
    segments.join("/")
}

fn normalize_part(path: &str) -> String {
    resolve_part("", path.trim_start_matches('/'))
}

/// The `.rels` part holding relationships of `part` (`xl/workbook.xml` ->
/// `xl/_rels/workbook.xml.rels`).
fn rels_part_of(part: &str) -> String {
    match part.rsplit_once('/') {
        Some((dir, file)) => format!("{dir}/_rels/{file}.rels"),
        None => format!("_rels/{part}.rels"),
    }
}

#[derive(Debug, Clone)]
struct Relationship {
    id: String,
    rel_type: String,
    target: String,
    external: bool,
}

/// The `<Relationship>` children of the `<Relationships>` document element (depth-aware); `None`
/// when the part is not a well-formed relationships part (callers fail closed).
fn parse_relationships(xml: &str) -> Option<Vec<Relationship>> {
    let root = root_named(xml, "Relationships")?;
    let tags = child_tags(xml, root, "Relationship")?;
    Some(
        tags.into_iter()
            .map(|(s, e)| {
                let tag = &xml[s..e];
                Relationship {
                    id: tag_attr(tag, "Id").unwrap_or_default(),
                    rel_type: tag_attr(tag, "Type").unwrap_or_default(),
                    target: tag_attr(tag, "Target").unwrap_or_default(),
                    external: tag_attr(tag, "TargetMode")
                        .is_some_and(|m| m.eq_ignore_ascii_case("External")),
                }
            })
            .collect(),
    )
}

fn rel_type_is(rel: &Relationship, suffix: &str) -> bool {
    rel.rel_type.rsplit('/').next() == Some(suffix)
}

/// Unused `rIdN` relationship id.
fn next_rel_id(rels: &[Relationship]) -> String {
    let max = rels
        .iter()
        .filter_map(|r| r.id.strip_prefix("rId").and_then(|n| n.parse::<u64>().ok()))
        .max()
        .unwrap_or(0);
    let mut n = max + 1;
    while rels.iter().any(|r| r.id == format!("rId{n}")) {
        n += 1;
    }
    format!("rId{n}")
}

/// Insert `addition` as the last content of the element whose start tag begins at `start`:
/// just before ITS OWN end tag, found depth-aware by [`element_close`] (never a textual search,
/// which a trailing comment holding `</name>` would hijack). An empty-element tag
/// `<name .../>` is expanded to `<name ...>addition</name>`. `None` when malformed.
fn insert_before_close(xml: &str, start: usize, addition: &str) -> Option<String> {
    let end = tag_end(xml, start + 1)?;
    let tag = &xml[start..end];
    if is_empty_element(tag) {
        let open = tag
            .trim_end_matches('>')
            .trim_end()
            .trim_end_matches('/')
            .trim_end();
        return Some(format!(
            "{}{open}>{addition}</{}>{}",
            &xml[..start],
            tag_name(tag),
            &xml[end..]
        ));
    }
    let (close_start, _) = element_close(xml, start, end)?;
    Some(format!(
        "{}{addition}{}",
        &xml[..close_start],
        &xml[close_start..]
    ))
}

// ---------------------------------------------------------------------------
// The package
// ---------------------------------------------------------------------------

/// An existing `.xlsx` package opened for a surgical sheet edit.
struct XlsxPackage {
    path: PathBuf,
    bytes: Vec<u8>,
    names: Vec<String>,
    /// Edited part contents (`None` removes the part); parts absent here are raw-copied.
    edits: BTreeMap<String, Option<Vec<u8>>>,
    /// New parts, in creation order.
    added: Vec<(String, Vec<u8>)>,
}

impl XlsxPackage {
    fn open(session: &StataSession, path: &Path) -> Result<Self, SessionError> {
        let bytes = session.fs_read_bytes(path).map_err(|e| {
            io_error(
                603,
                format!("file {} could not be read: {e}", path.display()),
            )
        })?;
        Self::from_bytes(path, bytes)
    }

    /// The package in `bytes`; `path` is only for messages.
    fn from_bytes(path: &Path, bytes: Vec<u8>) -> Result<Self, SessionError> {
        let mut archive =
            zip::ZipArchive::new(std::io::Cursor::new(bytes.as_slice())).map_err(|e| {
                unsafe_to_modify(
                    path,
                    format!("it is not an .xlsx (OOXML ZIP) package, or it is encrypted ({e})"),
                )
            })?;
        let mut names = Vec::with_capacity(archive.len());
        for i in 0..archive.len() {
            let file = archive
                .by_index_raw(i)
                .map_err(|e| unsafe_to_modify(path, format!("unreadable package entry ({e})")))?;
            if file.encrypted() {
                return Err(unsafe_to_modify(path, "the package is encrypted"));
            }
            let name = file
                .name()
                .map_err(|e| unsafe_to_modify(path, format!("invalid package entry name ({e})")))?
                .into_owned();
            names.push(name);
        }
        Ok(Self {
            path: path.to_path_buf(),
            bytes,
            names,
            edits: BTreeMap::new(),
            added: Vec::new(),
        })
    }

    fn fail(&self, why: impl std::fmt::Display) -> SessionError {
        unsafe_to_modify(&self.path, why)
    }

    fn has_part(&self, name: &str) -> bool {
        match self.edits.get(name) {
            Some(content) => content.is_some(),
            None => {
                self.names.iter().any(|n| n == name) || self.added.iter().any(|(n, _)| n == name)
            }
        }
    }

    /// Current text of `name` (edited, added, or original), `None` when absent.
    fn part_text(&self, name: &str) -> Result<Option<String>, SessionError> {
        if let Some(edit) = self.edits.get(name) {
            return Ok(edit
                .as_ref()
                .map(|b| String::from_utf8_lossy(b).into_owned()));
        }
        if let Some((_, b)) = self.added.iter().find(|(n, _)| n == name) {
            return Ok(Some(String::from_utf8_lossy(b).into_owned()));
        }
        let Some(index) = self.names.iter().position(|n| n == name) else {
            return Ok(None);
        };
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(self.bytes.as_slice()))
            .map_err(|e| self.fail(e))?;
        let mut file = archive
            .by_index(index)
            .map_err(|e| self.fail(format!("part {name} could not be read ({e})")))?;
        let mut raw = Vec::new();
        std::io::Read::read_to_end(&mut file, &mut raw)
            .map_err(|e| self.fail(format!("part {name} could not be read ({e})")))?;
        String::from_utf8(raw)
            .map(Some)
            .map_err(|_| self.fail(format!("part {name} is not UTF-8 XML")))
    }

    fn require_text(&self, name: &str) -> Result<String, SessionError> {
        self.part_text(name)?
            .ok_or_else(|| self.fail(format!("required part {name} is missing")))
    }

    fn set_text(&mut self, name: &str, text: String) {
        if let Some(slot) = self.added.iter_mut().find(|(n, _)| n == name) {
            slot.1 = text.into_bytes();
        } else if self.names.iter().any(|n| n == name) {
            self.edits.insert(name.to_string(), Some(text.into_bytes()));
        } else {
            self.added.push((name.to_string(), text.into_bytes()));
        }
    }

    fn remove(&mut self, name: &str) {
        self.added.retain(|(n, _)| n != name);
        if self.names.iter().any(|n| n == name) {
            self.edits.insert(name.to_string(), None);
        }
    }

    /// Serialize: untouched entries raw-copied (compressed bytes and metadata kept), edited
    /// entries re-deflated in place, new entries appended.
    fn finish(&self) -> Result<Vec<u8>, SessionError> {
        use std::io::Write as _;
        let zip_err = |e: &dyn std::fmt::Display| self.fail(format!("package write failed ({e})"));
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(self.bytes.as_slice()))
            .map_err(|e| zip_err(&e))?;
        let mut out = std::io::Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut out);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (index, name) in self.names.iter().enumerate() {
                match self.edits.get(name) {
                    Some(None) => {}
                    Some(Some(content)) => {
                        writer
                            .start_file(name.as_str(), options)
                            .map_err(|e| zip_err(&e))?;
                        writer.write_all(content).map_err(|e| zip_err(&e))?;
                    }
                    None => {
                        let file = archive.by_index_raw(index).map_err(|e| zip_err(&e))?;
                        writer.raw_copy_file(file).map_err(|e| zip_err(&e))?;
                    }
                }
            }
            for (name, content) in &self.added {
                writer
                    .start_file(name.as_str(), options)
                    .map_err(|e| zip_err(&e))?;
                writer.write_all(content).map_err(|e| zip_err(&e))?;
            }
            writer.finish().map_err(|e| zip_err(&e))?;
        }
        Ok(out.into_inner())
    }
}

// ---------------------------------------------------------------------------
// Workbook structure
// ---------------------------------------------------------------------------

struct WorkbookSheet {
    name: String,
    rel_id: String,
}

struct WorkbookInfo {
    part: String,
    rels_part: String,
    rels: Vec<Relationship>,
    sheets: Vec<WorkbookSheet>,
    /// Namespace prefix bound to the relationships namespace on the workbook root.
    rel_prefix: Option<String>,
    date1904: bool,
}

fn read_workbook_info(pkg: &XlsxPackage) -> Result<WorkbookInfo, SessionError> {
    let root_rels = pkg.require_text("_rels/.rels")?;
    let part = parse_relationships(&root_rels)
        .ok_or_else(|| pkg.fail("_rels/.rels is malformed"))?
        .into_iter()
        .find(|r| rel_type_is(r, "officeDocument") && !r.external)
        .map(|r| normalize_part(&r.target))
        .ok_or_else(|| pkg.fail("the package has no workbook part"))?;
    let xml = pkg.require_text(&part)?;
    let (rs, re) = root_element(&xml).ok_or_else(|| pkg.fail("workbook.xml is malformed"))?;
    let root = &xml[rs..re];
    if tag_name(root) != "workbook" || tag_attr(root, "xmlns").as_deref() != Some(NS_MAIN) {
        return Err(pkg.fail(
            "the workbook is not transitional SpreadsheetML with a default namespace \
             (strict OOXML and prefixed workbook XML are not supported)",
        ));
    }
    let rel_prefix = tag_attrs(root).into_iter().find_map(|(n, v)| {
        (v == NS_REL)
            .then(|| n.strip_prefix("xmlns:").map(str::to_string))
            .flatten()
    });
    // `workbookPr` and `sheets` are DIRECT children of `<workbook>` (depth-aware: a copy in a
    // comment or an `extLst` payload is never taken).
    let date1904 = find_child(&xml, (rs, re), "workbookPr").is_some_and(|(s, e)| {
        tag_attr(&xml[s..e], "date1904").is_some_and(|v| matches!(v.trim(), "1" | "true" | "on"))
    });
    let id_attr = rel_prefix.as_ref().map(|p| format!("{p}:id"));
    let sheets = match find_child(&xml, (rs, re), "sheets") {
        Some((s, e)) => {
            element_span(&xml, "sheets", s, e)
                .ok_or_else(|| pkg.fail("workbook.xml has an unterminated <sheets>"))?;
            child_tags(&xml, (s, e), "sheet")
                .ok_or_else(|| pkg.fail("workbook.xml has a malformed <sheets>"))?
                .into_iter()
                .map(|(ts, te)| {
                    let tag = &xml[ts..te];
                    WorkbookSheet {
                        name: tag_attr(tag, "name").unwrap_or_default(),
                        rel_id: id_attr
                            .as_ref()
                            .and_then(|a| tag_attr(tag, a))
                            .unwrap_or_default(),
                    }
                })
                .collect()
        }
        None => Vec::new(),
    };
    let rels_part = rels_part_of(&part);
    let rels = parse_relationships(&pkg.require_text(&rels_part)?)
        .ok_or_else(|| pkg.fail(format!("{rels_part} is malformed")))?;
    Ok(WorkbookInfo {
        part,
        rels_part,
        rels,
        sheets,
        rel_prefix,
        date1904,
    })
}

/// Excel's worksheet-name rules (1..=31 characters, none of `[]:*?/\`, no leading or trailing
/// apostrophe).
fn validate_sheet_name(name: &str) -> Result<(), SessionError> {
    let len = name.chars().count();
    if len == 0
        || len > 31
        || name.contains(['[', ']', ':', '*', '?', '/', '\\'])
        || name.starts_with('\'')
        || name.ends_with('\'')
    {
        return Err(SessionError::syntax(format!(
            "invalid worksheet name \"{name}\""
        )));
    }
    Ok(())
}

/// Read the workbook's date epoch (`true` for the 1904 date system) of an existing package.
fn is_xls_path(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("xls"))
}

fn pad_ole2_short_last_sector(bytes: &mut Vec<u8>) {
    if bytes.len() >= 512 && bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) {
        let sec_shift = u16::from_le_bytes([bytes[30], bytes[31]]);
        if matches!(sec_shift, 9 | 12) {
            let sec_size = 1usize << sec_shift;
            let rem = bytes.len() % sec_size;
            if rem != 0 {
                bytes.resize(bytes.len() + (sec_size - rem), 0);
            }
        }
    }
}

fn workbook_uses_1904(session: &StataSession, path: &Path) -> Result<bool, SessionError> {
    if is_xls_path(path) {
        let bytes = session.fs_read_bytes(path).map_err(|e| {
            io_error(
                603,
                format!("file {} could not be read: {e}", path.display()),
            )
        })?;
        let container = read_ole2_cfb_container(&bytes).map_err(|e| {
            io_error(
                603,
                format!("file {} could not be read: {e}", path.display()),
            )
        })?;
        let wb = container.entries[container.workbook_dir_id]
            .stream_data
            .as_deref()
            .unwrap_or(&[]);
        let recs = parse_biff8_records(wb).map_err(|e| {
            io_error(
                603,
                format!("file {} could not be read: {e}", path.display()),
            )
        })?;
        for rec in &recs {
            if rec.opcode == 0x000A {
                break;
            }
            if rec.opcode == 0x0022 && rec.data.len() >= 2 {
                return Ok(u16::from_le_bytes([rec.data[0], rec.data[1]]) == 1);
            }
        }
        return Ok(false);
    }
    let pkg = XlsxPackage::open(session, path)?;
    Ok(read_workbook_info(&pkg)?.date1904)
}

fn workbook_has_sheet(
    session: &StataSession,
    path: &Path,
    sheet_name: &str,
) -> Result<bool, SessionError> {
    if is_xls_path(path) {
        let bytes = session.fs_read_bytes(path).map_err(|e| {
            io_error(
                603,
                format!("file {} could not be read: {e}", path.display()),
            )
        })?;
        let container = read_ole2_cfb_container(&bytes).map_err(|e| {
            io_error(
                603,
                format!("file {} could not be read: {e}", path.display()),
            )
        })?;
        let wb = container.entries[container.workbook_dir_id]
            .stream_data
            .as_deref()
            .unwrap_or(&[]);
        let recs = parse_biff8_records(wb).map_err(|e| {
            io_error(
                603,
                format!("file {} could not be read: {e}", path.display()),
            )
        })?;
        let wanted_lower = sheet_name.to_lowercase();
        for rec in &recs {
            if rec.opcode == 0x000A {
                break;
            }
            if rec.opcode == 0x0085
                && rec.data.len() >= 8
                && let Ok(name) = decode_biff8_short_str(&rec.data[6..])
                && name.to_lowercase() == wanted_lower
            {
                return Ok(true);
            }
        }
        return Ok(false);
    }
    let pkg = XlsxPackage::open(session, path)?;
    let wb = read_workbook_info(&pkg)?;
    let wanted_lower = sheet_name.to_lowercase();
    Ok(wb
        .sheets
        .iter()
        .any(|s| s.name.to_lowercase() == wanted_lower))
}

// ---------------------------------------------------------------------------
// Shared strings and styles
// ---------------------------------------------------------------------------

struct SharedStrings {
    part: String,
    /// The part as it is in the package.
    xml: Option<String>,
    existing: usize,
    added: Vec<String>,
    index: BTreeMap<String, usize>,
    /// Shared-string cell references written by this export.
    references: usize,
    /// Shared-string cell references removed by this export (overwritten or cleared cells).
    released: usize,
}

/// The number of texts from `pos` up to the end tag of `<sst>`, and where that starts, if each of
/// them is one text without formats.
fn plain_items(xml: &str, mut pos: usize) -> Option<(usize, usize)> {
    let mut count = 0;
    while !xml[pos..].starts_with("</sst>") {
        let item = xml[pos..].strip_prefix("<si><t")?;
        let text = item
            .strip_prefix('>')
            .or_else(|| item.strip_prefix(" xml:space=\"preserve\">"))?;
        let rest = text[text.find('<')?..].strip_prefix("</t></si>")?;
        pos = xml.len() - rest.len();
        count += 1;
    }
    Some((count, pos))
}

impl SharedStrings {
    fn load(pkg: &XlsxPackage, wb: &WorkbookInfo) -> Result<Self, SessionError> {
        let part = wb
            .rels
            .iter()
            .find(|r| rel_type_is(r, "sharedStrings") && !r.external)
            .map(|r| resolve_part(&wb.part, &r.target));
        let (part, xml, existing) = match part {
            Some(part) => {
                let xml = pkg.require_text(&part)?;
                // The `<si>` items are the direct children of the `<sst>` document element.
                let sst = root_named(&xml, "sst")
                    .ok_or_else(|| pkg.fail(format!("{part} has no <sst> element")))?;
                let count = match plain_items(&xml, sst.1) {
                    Some((count, _)) if !is_empty_element(&xml[sst.0..sst.1]) => count,
                    _ => child_tags(&xml, sst, "si")
                        .ok_or_else(|| pkg.fail(format!("{part} has a malformed <sst>")))?
                        .len(),
                };
                (part, Some(xml), count)
            }
            None => (resolve_part(&wb.part, "sharedStrings.xml"), None, 0),
        };
        Ok(Self {
            part,
            xml,
            existing,
            added: Vec::new(),
            index: BTreeMap::new(),
            references: 0,
            released: 0,
        })
    }

    /// Record `n` shared-string cell references removed from the workbook.
    fn release(&mut self, n: usize) {
        self.released += n;
    }

    fn intern(&mut self, text: &str) -> usize {
        self.references += 1;
        if let Some(&i) = self.index.get(text) {
            return i;
        }
        let i = self.existing + self.added.len();
        self.added.push(text.to_string());
        self.index.insert(text.to_string(), i);
        i
    }

    fn items(&self) -> String {
        self.added
            .iter()
            .map(|t| {
                let preserve =
                    t.starts_with(char::is_whitespace) || t.ends_with(char::is_whitespace);
                let space = if preserve {
                    " xml:space=\"preserve\""
                } else {
                    ""
                };
                format!("<si><t{space}>{}</t></si>", sst_text(t))
            })
            .collect()
    }

    /// Write the added items and the updated `count` / `uniqueCount`. `count` (total cell
    /// references) moves by the references written minus those removed, so replacing the sole
    /// string cell of a workbook keeps `count="1"`; `uniqueCount` is the number of items.
    fn apply(self, pkg: &mut XlsxPackage, wb: &mut WorkbookInfo) -> Result<(), SessionError> {
        if self.added.is_empty() && self.released == 0 {
            return Ok(());
        }
        let unique = self.existing + self.added.len();
        let xml = match &self.xml {
            Some(xml) => Some(Cow::Borrowed(xml.as_str())),
            None => pkg.part_text(&self.part)?.map(Cow::Owned),
        };
        match xml {
            Some(xml) => {
                let (s, e) = root_named(&xml, "sst")
                    .ok_or_else(|| pkg.fail(format!("{} has no <sst> element", self.part)))?;
                let tag = &xml[s..e];
                let mut new_tag = if self.added.is_empty() {
                    tag.to_string()
                } else {
                    with_attr(tag, "uniqueCount", &unique.to_string())
                };
                if let Some(count) =
                    tag_attr(tag, "count").and_then(|c| c.trim().parse::<usize>().ok())
                {
                    let updated = (count + self.references).saturating_sub(self.released);
                    new_tag = with_attr(&new_tag, "count", &updated.to_string());
                }
                let text = if self.added.is_empty() {
                    format!("{}{new_tag}{}", &xml[..s], &xml[e..])
                } else if is_empty_element(tag) {
                    let open = new_tag.trim_end_matches("/>").to_string() + ">";
                    format!("{}{open}{}</sst>{}", &xml[..s], self.items(), &xml[e..])
                } else {
                    let mut replaced = format!("{}{new_tag}{}", &xml[..s], &xml[e..]);
                    if let Some((_, end)) = plain_items(&replaced, s + new_tag.len()) {
                        replaced.insert_str(end, &self.items());
                        replaced
                    } else {
                        insert_before_close(&replaced, s, &self.items())
                            .ok_or_else(|| pkg.fail(format!("{} has no </sst>", self.part)))?
                    }
                };
                pkg.set_text(&self.part, text);
            }
            None if self.added.is_empty() => {}
            None => {
                let text = format!(
                    "{XML_DECL}<sst xmlns=\"{NS_MAIN}\" count=\"{}\" uniqueCount=\"{unique}\">{}</sst>",
                    self.references,
                    self.items()
                );
                pkg.set_text(&self.part, text);
                let target = relative_target(&wb.part, &self.part);
                add_relationship(pkg, wb, REL_TYPE_SHARED_STRINGS, &target)?;
                add_content_type_override(pkg, &self.part, CT_SHARED_STRINGS)?;
            }
        }
        Ok(())
    }
}

/// Target of `part` relative to the directory of `source_part` (both under the same root).
fn relative_target(source_part: &str, part: &str) -> String {
    match source_part.rsplit_once('/') {
        Some((dir, _)) => part
            .strip_prefix(&format!("{dir}/"))
            .map_or_else(|| format!("/{part}"), str::to_string),
        None => part.to_string(),
    }
}

fn add_relationship(
    pkg: &mut XlsxPackage,
    wb: &mut WorkbookInfo,
    rel_type: &str,
    target: &str,
) -> Result<String, SessionError> {
    let id = next_rel_id(&wb.rels);
    let xml = pkg.require_text(&wb.rels_part)?;
    let element = format!(
        "<Relationship Id=\"{id}\" Type=\"{rel_type}\" Target=\"{}\"/>",
        xml_escape(target, true)
    );
    let text = root_named(&xml, "Relationships")
        .and_then(|(s, _)| insert_before_close(&xml, s, &element))
        .ok_or_else(|| pkg.fail(format!("{} has no </Relationships>", wb.rels_part)))?;
    pkg.set_text(&wb.rels_part.clone(), text);
    wb.rels.push(Relationship {
        id: id.clone(),
        rel_type: rel_type.to_string(),
        target: target.to_string(),
        external: false,
    });
    Ok(id)
}

fn add_content_type_override(
    pkg: &mut XlsxPackage,
    part: &str,
    content_type: &str,
) -> Result<(), SessionError> {
    let xml = pkg.require_text("[Content_Types].xml")?;
    let part_name = format!("/{part}");
    let types = root_named(&xml, "Types")
        .ok_or_else(|| pkg.fail("[Content_Types].xml has no <Types> root"))?;
    let exists = child_tags(&xml, types, "Override")
        .ok_or_else(|| pkg.fail("[Content_Types].xml is malformed"))?
        .into_iter()
        .any(|(s, e)| {
            tag_attr(&xml[s..e], "PartName").is_some_and(|p| p.eq_ignore_ascii_case(&part_name))
        });
    if exists {
        return Ok(());
    }
    let element = format!(
        "<Override PartName=\"{}\" ContentType=\"{content_type}\"/>",
        xml_escape(&part_name, true)
    );
    let text = insert_before_close(&xml, types.0, &element)
        .ok_or_else(|| pkg.fail("[Content_Types].xml has no </Types>"))?;
    pkg.set_text("[Content_Types].xml", text);
    Ok(())
}

/// Drop the `calcChain` part (a recalculation cache Excel rebuilds) with its relationship and
/// content-type override.
fn drop_calc_chain(pkg: &mut XlsxPackage, wb: &mut WorkbookInfo) -> Result<(), SessionError> {
    let Some(rel) = wb
        .rels
        .iter()
        .find(|r| rel_type_is(r, "calcChain") && !r.external)
        .cloned()
    else {
        return Ok(());
    };
    let part = resolve_part(&wb.part, &rel.target);
    pkg.remove(&part);
    let rels_xml = pkg.require_text(&wb.rels_part)?;
    let rel_tags = root_named(&rels_xml, "Relationships")
        .and_then(|root| child_tags(&rels_xml, root, "Relationship"))
        .ok_or_else(|| pkg.fail(format!("{} is malformed", wb.rels_part)))?;
    if let Some((s, e)) = rel_tags
        .into_iter()
        .find(|&(s, e)| tag_attr(&rels_xml[s..e], "Id").as_deref() == Some(rel.id.as_str()))
    {
        let (s, e) = element_span(&rels_xml, "Relationship", s, e).unwrap_or((s, e));
        pkg.set_text(
            &wb.rels_part.clone(),
            format!("{}{}", &rels_xml[..s], &rels_xml[e..]),
        );
    }
    wb.rels.retain(|r| r.id != rel.id);
    let ct = pkg.require_text("[Content_Types].xml")?;
    let part_name = format!("/{part}");
    let overrides = root_named(&ct, "Types")
        .and_then(|root| child_tags(&ct, root, "Override"))
        .ok_or_else(|| pkg.fail("[Content_Types].xml is malformed"))?;
    if let Some((s, e)) = overrides.into_iter().find(|&(s, e)| {
        tag_attr(&ct[s..e], "PartName").is_some_and(|p| p.eq_ignore_ascii_case(&part_name))
    }) {
        let (s, e) = element_span(&ct, "Override", s, e).unwrap_or((s, e));
        pkg.set_text("[Content_Types].xml", format!("{}{}", &ct[..s], &ct[e..]));
    }
    Ok(())
}

struct Styles {
    part: Option<String>,
    xml: Option<String>,
    xf_count: usize,
    max_custom_id: u32,
    custom_by_code: BTreeMap<String, u32>,
    new_numfmts: Vec<(u32, String)>,
    new_xfs: Vec<String>,
    xf_by_fmt: BTreeMap<String, u32>,
}

impl Styles {
    fn load(pkg: &XlsxPackage, wb: &WorkbookInfo) -> Result<Self, SessionError> {
        let part = wb
            .rels
            .iter()
            .find(|r| rel_type_is(r, "styles") && !r.external)
            .map(|r| resolve_part(&wb.part, &r.target));
        let xml = match &part {
            Some(p) => pkg.part_text(p)?,
            None => None,
        };
        let mut styles = Self {
            part,
            xml: None,
            xf_count: 0,
            max_custom_id: 163,
            custom_by_code: BTreeMap::new(),
            new_numfmts: Vec::new(),
            new_xfs: Vec::new(),
            xf_by_fmt: BTreeMap::new(),
        };
        if let Some(xml) = xml {
            // Depth-aware: `cellXfs` / `numFmts` are direct children of `<styleSheet>`, and
            // their `<xf>` / `<numFmt>` items are THEIR direct children (a `cellStyleXfs`
            // `<xf>`, an `extLst` payload or commented-out markup is never counted).
            let sheet_root = root_named(&xml, "styleSheet")
                .ok_or_else(|| pkg.fail("styles.xml has no <styleSheet> root"))?;
            let malformed = || pkg.fail("styles.xml is malformed");
            if let Some((s, e)) = find_child(&xml, sheet_root, "cellXfs") {
                element_span(&xml, "cellXfs", s, e)
                    .ok_or_else(|| pkg.fail("styles.xml has an unterminated <cellXfs>"))?;
                styles.xf_count = child_tags(&xml, (s, e), "xf").ok_or_else(malformed)?.len();
            } else {
                return Err(pkg.fail("styles.xml has no <cellXfs>"));
            }
            let num_fmts = match find_child(&xml, sheet_root, "numFmts") {
                Some(parent) => child_tags(&xml, parent, "numFmt").ok_or_else(malformed)?,
                None => Vec::new(),
            };
            for (s, e) in num_fmts {
                let tag = &xml[s..e];
                if let Some(id) =
                    tag_attr(tag, "numFmtId").and_then(|v| v.trim().parse::<u32>().ok())
                {
                    styles.max_custom_id = styles.max_custom_id.max(id);
                    if let Some(code) = tag_attr(tag, "formatCode") {
                        styles.custom_by_code.entry(code).or_insert(id);
                    }
                }
            }
            styles.xml = Some(xml);
        }
        Ok(styles)
    }

    /// Cell style (`s`) index for a written number format.
    /// With `base`, all but the number format is as in that style of the workbook.
    fn xf_for(
        &mut self,
        pkg: &XlsxPackage,
        fmt: &NumFmt,
        base: Option<&str>,
    ) -> Result<u32, SessionError> {
        let key = format!("{fmt:?} {base:?}");
        if let Some(&xf) = self.xf_by_fmt.get(&key) {
            return Ok(xf);
        }
        if self.xml.is_none() {
            return Err(pkg.fail("the workbook has no styles part for formatted cells"));
        }
        let num_fmt_id = match fmt {
            NumFmt::Builtin(id) => u32::from(*id),
            NumFmt::Custom(code) => match self.custom_by_code.get(code) {
                Some(&id) => id,
                None => {
                    self.max_custom_id += 1;
                    let id = self.max_custom_id;
                    self.custom_by_code.insert(code.clone(), id);
                    self.new_numfmts.push((id, code.clone()));
                    id
                }
            },
        };
        let xf = u32::try_from(self.xf_count + self.new_xfs.len())
            .map_err(|_| pkg.fail("too many cell styles"))?;
        let plain = "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>";
        let base = match (base, &self.xml) {
            (Some(base), Some(xml)) => nth_cell_xf(xml, base).unwrap_or(plain),
            _ => plain,
        };
        let tag_end = base.find('>').map_or(base.len(), |at| at + 1);
        let tag = with_attr(&base[..tag_end], "numFmtId", &num_fmt_id.to_string());
        let tag = with_attr(&tag, "applyNumberFormat", "1");
        self.new_xfs.push(tag + &base[tag_end..]);
        self.xf_by_fmt.insert(key, xf);
        Ok(xf)
    }

    fn apply(self, pkg: &mut XlsxPackage) -> Result<(), SessionError> {
        let (Some(part), Some(mut xml)) = (self.part, self.xml) else {
            return Ok(());
        };
        if self.new_xfs.is_empty() {
            return Ok(());
        }
        if !self.new_numfmts.is_empty() {
            let items: String = self
                .new_numfmts
                .iter()
                .map(|(id, code)| {
                    format!(
                        "<numFmt numFmtId=\"{id}\" formatCode=\"{}\"/>",
                        xml_escape(code, true)
                    )
                })
                .collect();
            let sheet_root = root_named(&xml, "styleSheet")
                .ok_or_else(|| pkg.fail("styles.xml has no <styleSheet> root"))?;
            xml = match find_child(&xml, sheet_root, "numFmts") {
                Some((s, e)) => {
                    let tag = &xml[s..e];
                    let existing = if is_empty_element(tag) {
                        0
                    } else {
                        element_span(&xml, "numFmts", s, e)
                            .ok_or_else(|| pkg.fail("styles.xml has an unterminated <numFmts>"))?;
                        child_tags(&xml, (s, e), "numFmt")
                            .ok_or_else(|| pkg.fail("styles.xml is malformed"))?
                            .len()
                    };
                    let count = (existing + self.new_numfmts.len()).to_string();
                    let new_tag = with_attr(tag, "count", &count);
                    if is_empty_element(tag) {
                        let open = new_tag.trim_end_matches("/>").to_string() + ">";
                        format!("{}{open}{items}</numFmts>{}", &xml[..s], &xml[e..])
                    } else {
                        let replaced = format!("{}{new_tag}{}", &xml[..s], &xml[e..]);
                        insert_before_close(&replaced, s, &items)
                            .ok_or_else(|| pkg.fail("styles.xml has no </numFmts>"))?
                    }
                }
                None => {
                    // `numFmts` is the first child of `styleSheet`.
                    let (_, re) = sheet_root;
                    format!(
                        "{}<numFmts count=\"{}\">{items}</numFmts>{}",
                        &xml[..re],
                        self.new_numfmts.len(),
                        &xml[re..]
                    )
                }
            };
        }
        let items: String = self.new_xfs.concat();
        let (s, e) = root_child(&xml, "styleSheet", "cellXfs")
            .ok_or_else(|| pkg.fail("styles.xml has no <cellXfs>"))?;
        let tag = xml[s..e].to_string();
        let count = (self.xf_count + self.new_xfs.len()).to_string();
        let new_tag = with_attr(&tag, "count", &count);
        xml = if is_empty_element(&tag) {
            let open = new_tag.trim_end_matches("/>").to_string() + ">";
            format!("{}{open}{items}</cellXfs>{}", &xml[..s], &xml[e..])
        } else {
            let replaced = format!("{}{new_tag}{}", &xml[..s], &xml[e..]);
            insert_before_close(&replaced, s, &items)
                .ok_or_else(|| pkg.fail("styles.xml has no </cellXfs>"))?
        };
        pkg.set_text(&part, xml);
        Ok(())
    }
}

// ---------------------------------------------------------------------------
// Worksheet sheetData editing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
enum FormulaKind {
    Normal,
    /// Shared formula: `master_ref` is set on the anchor cell that carries the formula text.
    Shared {
        si: String,
        master_ref: Option<String>,
    },
    Array {
        range: Option<(u32, u32, u32, u32)>,
    },
}

#[derive(Debug, Clone)]
struct SheetCell {
    xml: String,
    explicit_ref: bool,
    formula: Option<FormulaKind>,
}

#[derive(Debug, Clone)]
struct SheetRow {
    /// `<sheetData>` content just before this row that is not a row (comments, processing
    /// instructions, any other element), verbatim and in document order; always re-emitted
    /// before the row (even when a rewrite leaves the row itself empty and drops it).
    lead: Vec<String>,
    /// Verbatim element text (used while the row is untouched).
    raw: String,
    explicit_ref: bool,
    attrs: Vec<(String, String)>,
    cells: BTreeMap<u32, SheetCell>,
    /// Every child that is not a `<c>` cell (`<extLst>` with whatever it nests, including
    /// same-name descendants; markup-compatibility wrappers; comments; processing instructions;
    /// CDATA sections), verbatim and in document order; re-emitted after the cells when the row
    /// is rewritten (the schema places elements after the cells).
    extras: Vec<String>,
    /// The first and last column of a row that [`rows_to_change`] left unread: `cells` is empty.
    unread: Option<(u32, u32)>,
    touched: bool,
}

impl SheetCell {
    fn start_tag(&self) -> &str {
        tag_end(&self.xml, 1).map_or(self.xml.as_str(), |e| &self.xml[..e])
    }

    /// The cell's `s="..."` style index, if any.
    fn style(&self) -> Option<String> {
        tag_attr(self.start_tag(), "s")
    }

    /// Whether the cell holds a shared-string reference (`t="s"`).
    fn is_shared_string(&self) -> bool {
        tag_attr(self.start_tag(), "t").as_deref() == Some("s")
    }
}

/// The element of cell style `index` in `styles.xml`.
fn nth_cell_xf<'a>(xml: &'a str, index: &str) -> Option<&'a str> {
    let parent = find_child(xml, root_named(xml, "styleSheet")?, "cellXfs")?;
    let xfs = child_tags(xml, parent, "xf")?;
    let &(start, tag_end) = xfs.get(index.trim().parse::<usize>().ok()?)?;
    let (start, end) = element_span(xml, "xf", start, tag_end)?;
    Some(&xml[start..end])
}

fn cell_ref(row: u32, col: u32) -> String {
    format!("{}{}", column_letters(col), row + 1)
}

/// Parse an `A1:C3` (or single-cell) range into 0-based inclusive bounds.
fn parse_range(spec: &str) -> Option<(u32, u32, u32, u32)> {
    let (a, b) = spec.split_once(':').unwrap_or((spec, spec));
    let (r1, c1) = parse_cell_ref(a.trim().replace('$', "").as_str())?;
    let (r2, c2) = parse_cell_ref(b.trim().replace('$', "").as_str())?;
    Some((r1.min(r2), c1.min(c2), r1.max(r2), c1.max(c2)))
}

fn in_range(range: (u32, u32, u32, u32), row: u32, col: u32) -> bool {
    row >= range.0 && row <= range.2 && col >= range.1 && col <= range.3
}

fn formula_kind(cell_xml: &str) -> Option<FormulaKind> {
    // `<f>` is a direct child of the `<c>` element (depth-aware; never commented-out text).
    let cell_tag = (0, tag_end(cell_xml, 1)?);
    let (s, e) = find_child(cell_xml, cell_tag, "f")?;
    let tag = &cell_xml[s..e];
    Some(match tag_attr(tag, "t").as_deref() {
        Some("shared") => FormulaKind::Shared {
            si: tag_attr(tag, "si").unwrap_or_default(),
            master_ref: tag_attr(tag, "ref"),
        },
        Some("array") => FormulaKind::Array {
            range: tag_attr(tag, "ref").and_then(|r| parse_range(&r)),
        },
        _ => FormulaKind::Normal,
    })
}

struct SheetData {
    /// XML before `<sheetData>` content, the `<sheetData ...>` start tag, and the XML after
    /// `</sheetData>`.
    head: String,
    tail: String,
    rows: BTreeMap<u32, SheetRow>,
}

/// Start tag of a worksheet's `<sheetData>`.
fn sheet_data_tag(
    pkg: &XlsxPackage,
    part: &str,
    xml: &str,
) -> Result<(usize, usize), SessionError> {
    let (rs, re) = root_element(xml).ok_or_else(|| pkg.fail(format!("{part} is malformed")))?;
    let root = &xml[rs..re];
    if tag_name(root) != "worksheet" || tag_attr(root, "xmlns").as_deref() != Some(NS_MAIN) {
        return Err(pkg.fail(format!(
            "{part} is not a default-namespace SpreadsheetML worksheet"
        )));
    }
    // `<sheetData>` is the direct child of `<worksheet>` found by a depth-aware scan from the
    // root start tag (itself located from byte 0): a `<sheetData/>` inside a comment, a
    // processing instruction or CDATA, or nested in another element, is never taken.
    find_child(xml, (rs, re), "sheetData")
        .ok_or_else(|| pkg.fail(format!("{part} has no <sheetData>")))
}

/// 0-based index of the row that `tag` starts, and whether the tag gives it.
fn row_index(tag: &str, prev_row: Option<u32>) -> (u32, bool) {
    let explicit = tag_attr(tag, "r").and_then(|r| r.trim().parse::<u32>().ok());
    let row = match explicit {
        Some(r) if r >= 1 => r - 1,
        _ => prev_row.map_or(0, |p| p + 1),
    };
    (row, explicit.is_some())
}

/// 0-based column of the cell that `tag` starts, and whether the tag gives it.
fn cell_column(tag: &str, prev_col: Option<u32>) -> (u32, bool) {
    let explicit = tag_attr(tag, "r")
        .and_then(|r| parse_cell_ref(r.trim()))
        .map(|(_, c)| c);
    let col = explicit.unwrap_or_else(|| prev_col.map_or(0, |p| p + 1));
    (col, explicit.is_some())
}

/// The formulas without a stored value, with their places.
type UnstoredCells = Vec<((u32, u32), Unstored)>;

/// The first and the last column of each row.
type RowColumns = BTreeMap<u32, Option<(u32, u32)>>;

/// The rows [`parse_sheet_data`] finds, and the formulas without a stored value, read in one pass
/// that keeps no text. `None` where [`parse_sheet_data`] fails.
fn sheet_data_columns(
    pkg: &XlsxPackage,
    part: &str,
    xml: &str,
) -> Option<(RowColumns, UnstoredCells)> {
    let (s, e) = sheet_data_tag(pkg, part, xml).ok()?;
    let mut rows = BTreeMap::new();
    let mut unstored = Vec::new();
    if is_empty_element(&xml[s..e]) {
        return Some((rows, unstored));
    }
    // The start tag of the cell read last, whether it has a formula, and the text of its value.
    let mut cell: (&str, bool, Option<&str>) = ("", false, None);
    let note = |(tag, is_formula, value): (&str, bool, Option<&str>)| {
        if !is_formula || value.is_some_and(|value| !value.trim().is_empty()) {
            return None;
        }
        match (tag_attr(tag, "t").as_deref(), value) {
            (Some("b"), _) => Some(Unstored::False),
            (None | Some("n"), Some(_)) => Some(Unstored::Zero),
            (None | Some("n"), None) => Some(Unstored::Missing),
            _ => None,
        }
    };
    // Elements open below `<sheetData>`, and the row read last with its columns so far.
    let mut open: Vec<&str> = Vec::new();
    let mut row: Option<(u32, Option<(u32, u32)>)> = None;
    let mut prev_col: Option<u32> = None;
    let mut pos = e;
    loop {
        let (kind, ts, te) = next_markup(xml, pos, xml.len()).ok()??;
        let tag = &xml[ts..te];
        pos = te;
        match kind {
            Markup::Opaque => {}
            Markup::Start { empty } => {
                let name = tag_name(tag);
                if open.is_empty() && name == "row" {
                    let (index, _) = row_index(tag, row.map(|(index, _)| index));
                    rows.extend(row.replace((index, None)));
                    prev_col = None;
                } else if open == ["row"]
                    && name == "c"
                    && let Some((_, columns)) = &mut row
                {
                    let (col, _) = cell_column(tag, prev_col);
                    prev_col = Some(col);
                    *columns = Some(columns.map_or((col, col), |(a, b)| (a.min(col), b.max(col))));
                    cell = (tag, false, None);
                } else if open == ["row", "c"] && name == "f" {
                    cell.1 = true;
                } else if open == ["row", "c"] && name == "v" {
                    let text = xml[te..].split('<').next();
                    cell.2 = if empty { Some("") } else { text };
                }
                if !empty {
                    open.push(name);
                }
            }
            Markup::End => match open.pop() {
                Some(name) if name == end_tag_name(tag) => {
                    if name == "c"
                        && open == ["row"]
                        && let (Some((row, _)), Some(col)) = (row, prev_col)
                        && let Some(kind) = note(cell)
                    {
                        unstored.push(((row, col), kind));
                    }
                }
                Some(_) => return None,
                None => {
                    rows.extend(row);
                    let is_whole = end_tag_name(tag) == "sheetData";
                    return is_whole.then_some((rows, unstored));
                }
            },
        }
    }
}

/// Column of the cell whose reference (`B3`) stands at the start of `text`, in the usual spelling.
fn plain_column(text: &str) -> Option<u32> {
    let reference = &text[..text.as_bytes().iter().take(12).position(|&b| b == b'"')?];
    let is_plain = |b: u8| b.is_ascii_uppercase() || b.is_ascii_digit();
    let (_, col) = parse_cell_ref(reference).filter(|_| reference.bytes().all(is_plain))?;
    Some(col)
}

/// The first and last column of the row whose start tag ends at `pos`, and where the row ends, if
/// all it has are cells with a reference and at most a value.
fn plain_row(xml: &str, mut pos: usize) -> Option<(Option<(u32, u32)>, usize)> {
    let mut columns: Option<(u32, u32)> = None;
    loop {
        if xml[pos..].starts_with("</row>") {
            return Some((columns, pos + "</row>".len()));
        }
        let col = plain_column(xml[pos..].strip_prefix("<c r=\"")?)?;
        columns = Some(columns.map_or((col, col), |(a, b)| (a.min(col), b.max(col))));
        let start = pos;
        pos = tag_end(xml, start + 1)?;
        if is_empty_element(&xml[start..pos]) {
            continue;
        }
        if let Some(value) = xml[pos..].strip_prefix("<v>") {
            pos += "<v>".len() + value.find('<')?;
            xml[pos..].strip_prefix("</v>")?;
            pos += "</v>".len();
        }
        xml[pos..].strip_prefix("</c>")?;
        pos += "</c>".len();
    }
}

/// What [`parse_sheet_data`] gives, but plain rows that are not to be `changed` keep only their text
/// and columns. A loop of `putexcel` changes one row at a time, and the sheet grows with it.
///
/// `None` if there is anything but rows, or something is wrong: [`parse_sheet_data`] then decides.
fn rows_to_change(
    pkg: &XlsxPackage,
    part: &str,
    xml: &str,
    changed: impl Fn(u32) -> bool,
) -> Option<SheetData> {
    let (s, mut pos) = sheet_data_tag(pkg, part, xml).ok()?;
    if is_empty_element(&xml[s..pos]) {
        return None;
    }
    let head = xml[..pos].to_string();
    let mut rows = BTreeMap::new();
    let mut prev_row: Option<u32> = None;
    while !xml[pos..].starts_with("</sheetData>") {
        if !xml[pos..].starts_with("<row") {
            return None;
        }
        let start = pos;
        let start_end = tag_end(xml, start + 1)?;
        let tag = &xml[start..start_end];
        if tag_name(tag) != "row" {
            return None;
        }
        let (row, explicit_ref) = row_index(tag, prev_row);
        let plain = if changed(row) {
            None
        } else if is_empty_element(tag) {
            Some((None, start_end))
        } else {
            plain_row(xml, start_end)
        };
        let parsed = if let Some((unread, end)) = plain {
            pos = end;
            SheetRow {
                lead: Vec::new(),
                raw: xml[start..end].to_string(),
                explicit_ref,
                attrs: Vec::new(),
                cells: BTreeMap::new(),
                extras: Vec::new(),
                unread,
                touched: false,
            }
        } else {
            let (content_end, end) = element_close(xml, start, start_end)?;
            pos = end;
            let span = (start, start_end, content_end, end);
            parse_row(pkg, part, xml, span, prev_row).ok()?.1
        };
        prev_row = Some(row);
        rows.insert(row, parsed);
    }
    let tail = xml[pos..].to_string();
    Some(SheetData { head, tail, rows })
}

fn parse_sheet_data(pkg: &XlsxPackage, part: &str, xml: &str) -> Result<SheetData, SessionError> {
    let (s, e) = sheet_data_tag(pkg, part, xml)?;
    let (inner_start, inner_end, tail_start, head) = if is_empty_element(&xml[s..e]) {
        (e, e, e, format!("{}<sheetData>", &xml[..s]))
    } else {
        let (close_start, close_end) = element_close(xml, s, e)
            .ok_or_else(|| pkg.fail(format!("{part} has an unterminated <sheetData>")))?;
        (e, close_start, close_end, xml[..e].to_string())
    };
    // Walk `<sheetData>`'s children depth-aware: `<row>`s are parsed; anything else is kept
    // verbatim in place, ahead of the next row (or of `</sheetData>`).
    let mut rows = BTreeMap::new();
    let mut lead = Vec::new();
    let mut pos = inner_start;
    let mut prev_row: Option<u32> = None;
    loop {
        let next = next_markup(xml, pos, inner_end)
            .map_err(|()| pkg.fail(format!("{part} has a malformed <sheetData> child")))?;
        push_text(&xml[pos..next.map_or(inner_end, |(_, s, _)| s)], &mut lead);
        let Some((kind, ts, te)) = next else {
            break;
        };
        match kind {
            Markup::Opaque => {
                lead.push(xml[ts..te].to_string());
                pos = te;
                continue;
            }
            Markup::End => {
                return Err(pkg.fail(format!("{part} has a stray end tag in <sheetData>")));
            }
            Markup::Start { .. } => {}
        }
        let name = tag_name(&xml[ts..te]);
        let (content_end, end) = element_close(xml, ts, te)
            .filter(|&(_, e)| e <= inner_end)
            .ok_or_else(|| pkg.fail(format!("{part} has an unterminated <{name}>")))?;
        pos = end;
        if name != "row" {
            lead.push(xml[ts..end].to_string());
            continue;
        }
        let (row, mut parsed) = parse_row(pkg, part, xml, (ts, te, content_end, end), prev_row)?;
        prev_row = Some(row);
        parsed.lead = std::mem::take(&mut lead);
        rows.insert(row, parsed);
    }
    let tail = format!("{}</sheetData>{}", lead.concat(), &xml[tail_start..]);
    Ok(SheetData { head, tail, rows })
}

/// Parse the `<row>` element spanning `xml[start..end]` (start tag ending at `tag_end`, content
/// ending at `content_end`, where its end tag starts) into its 0-based index and contents.
fn parse_row(
    pkg: &XlsxPackage,
    part: &str,
    xml: &str,
    (start, tag_end, content_end, end): (usize, usize, usize, usize),
    prev_row: Option<u32>,
) -> Result<(u32, SheetRow), SessionError> {
    let tag = &xml[start..tag_end];
    let (row, explicit_row) = row_index(tag, prev_row);
    let mut cells = BTreeMap::new();
    let mut extras = Vec::new();
    let mut prev_col: Option<u32> = None;
    // Walk the row's children depth-aware ([`next_markup`], [`element_close`]): `<c>` cells are
    // parsed; every other child is kept verbatim, whatever it nests or contains.
    let mut pos = tag_end;
    loop {
        let next = next_markup(xml, pos, content_end)
            .map_err(|()| pkg.fail(format!("{part} has a malformed <row> child")))?;
        push_text(
            &xml[pos..next.map_or(content_end, |(_, s, _)| s)],
            &mut extras,
        );
        let Some((kind, cs, ce)) = next else {
            break;
        };
        match kind {
            Markup::Opaque => {
                extras.push(xml[cs..ce].to_string());
                pos = ce;
                continue;
            }
            Markup::End => return Err(pkg.fail(format!("{part} has a stray end tag in <row>"))),
            Markup::Start { .. } => {}
        }
        let name = tag_name(&xml[cs..ce]);
        let (_, cend) = element_close(xml, cs, ce)
            .filter(|&(_, e)| e <= content_end)
            .ok_or_else(|| pkg.fail(format!("{part} has an unterminated <{name}>")))?;
        pos = cend;
        if name != "c" {
            extras.push(xml[cs..cend].to_string());
            continue;
        }
        let cell_xml = &xml[cs..cend];
        let (col, explicit_col) = cell_column(&xml[cs..ce], prev_col);
        prev_col = Some(col);
        cells.insert(
            col,
            SheetCell {
                xml: cell_xml.to_string(),
                explicit_ref: explicit_col,
                formula: formula_kind(cell_xml),
            },
        );
    }
    Ok((
        row,
        SheetRow {
            lead: Vec::new(),
            raw: xml[start..end].to_string(),
            explicit_ref: explicit_row,
            attrs: tag_attrs(tag),
            cells,
            extras,
            unread: None,
            touched: false,
        },
    ))
}

fn new_sheet_data() -> SheetData {
    SheetData {
        head: format!(
            "{XML_DECL}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"><dimension ref=\"A1\"/>\
             <sheetViews><sheetView workbookViewId=\"0\"/></sheetViews>\
             <sheetFormatPr defaultRowHeight=\"15\"/><sheetData>"
        ),
        tail: "</sheetData><pageMargins left=\"0.7\" right=\"0.7\" top=\"0.75\" bottom=\"0.75\" \
               header=\"0.3\" footer=\"0.3\"/></worksheet>"
            .to_string(),
        rows: BTreeMap::new(),
    }
}

/// Insert `r="..."` right after the element name of a start tag that lacks it.
fn inject_ref(element_xml: &str, name: &str, reference: &str) -> String {
    let prefix = format!("<{name}");
    match element_xml.strip_prefix(&prefix) {
        Some(rest) => format!("{prefix} r=\"{reference}\"{rest}"),
        None => element_xml.to_string(),
    }
}

impl SheetData {
    fn render(&self) -> String {
        let mut out =
            String::with_capacity(self.head.len() + self.tail.len() + 64 * self.rows.len());
        let mut bounds: Option<(u32, u32, u32, u32)> = None;
        for (&r, row) in &self.rows {
            let unread = row
                .unread
                .into_iter()
                .flat_map(|(first, last)| [first, last]);
            for c in row.cells.keys().copied().chain(unread) {
                bounds = Some(match bounds {
                    None => (r, c, r, c),
                    Some((r1, c1, r2, c2)) => (r1.min(r), c1.min(c), r2.max(r), c2.max(c)),
                });
            }
        }
        // `<dimension>` is a direct child of `<worksheet>` (depth 1) in the head.
        let head = match (find_at_depth(&self.head, "dimension", 1), bounds) {
            (Some((s, e)), Some((r1, c1, r2, c2))) => {
                let reference = if (r1, c1) == (r2, c2) {
                    cell_ref(r1, c1)
                } else {
                    format!("{}:{}", cell_ref(r1, c1), cell_ref(r2, c2))
                };
                let tag = with_attr(&self.head[s..e], "ref", &reference);
                format!("{}{tag}{}", &self.head[..s], &self.head[e..])
            }
            _ => self.head.clone(),
        };
        out.push_str(&head);
        for (&r, row) in &self.rows {
            for node in &row.lead {
                out.push_str(node);
            }
            if !row.touched {
                if row.explicit_ref {
                    out.push_str(&row.raw);
                } else {
                    out.push_str(&inject_ref(&row.raw, "row", &(r + 1).to_string()));
                }
                continue;
            }
            if row.cells.is_empty()
                && row.extras.is_empty()
                && row.attrs.iter().all(|(n, _)| n == "r" || n == "spans")
            {
                continue;
            }
            let mut attrs = vec![("r".to_string(), (r + 1).to_string())];
            attrs.extend(
                row.attrs
                    .iter()
                    .filter(|(n, _)| n != "r" && n != "spans")
                    .cloned(),
            );
            out.push_str(&render_tag("row", &attrs, false));
            for (&c, cell) in &row.cells {
                if cell.explicit_ref {
                    out.push_str(&cell.xml);
                } else {
                    out.push_str(&inject_ref(&cell.xml, "c", &cell_ref(r, c)));
                }
            }
            for extra in &row.extras {
                out.push_str(extra);
            }
            out.push_str("</row>");
        }
        out.push_str(&self.tail);
        out
    }
}

/// Spreadsheet text of a written number (shortest round-trip form; exponent for extremes).
fn number_text(v: f64) -> String {
    let a = v.abs();
    if v == 0.0 {
        "0".to_string()
    } else if (1e-5..1e16).contains(&a) {
        format!("{v}")
    } else {
        format!("{v:e}")
    }
}

/// Write `cells` into `sheet_name` of the existing workbook package at `path` (clearing the
/// sheet first when `replace`), preserving every other part of the package.
fn modify_existing_workbook(
    session: &StataSession,
    path: &Path,
    sheet_name: &str,
    cells: &SheetCells,
    replace: bool,
    keep_styles: KeepStyles,
) -> Result<Vec<u8>, SessionError> {
    validate_sheet_name(sheet_name)?;
    let mut pkg = XlsxPackage::open(session, path)?;
    let mut wb = read_workbook_info(&pkg)?;
    let target = wb
        .sheets
        .iter()
        .find(|s| s.name.to_lowercase() == sheet_name.to_lowercase())
        .map(|s| s.rel_id.clone());

    // Locate (or plan) the worksheet part.
    let (sheet_part, mut data) = match target {
        Some(rel_id) => {
            let rel = wb
                .rels
                .iter()
                .find(|r| r.id == rel_id)
                .cloned()
                .ok_or_else(|| pkg.fail(format!("sheet {sheet_name} has no relationship")))?;
            if rel.external || !rel_type_is(&rel, "worksheet") {
                return Err(pkg.fail(format!(
                    "sheet {sheet_name} is not a worksheet (chart and dialog sheets cannot be written)"
                )));
            }
            let part = resolve_part(&wb.part, &rel.target);
            check_sheet_relationships(&pkg, &part, cells, replace)?;
            let xml = pkg.require_text(&part)?;
            let changed = |row| {
                let mut cells = cells.range((row, 0)..=(row, u16::MAX));
                replace || cells.next().is_some()
            };
            let data = match rows_to_change(&pkg, &part, &xml, changed) {
                Some(data) => data,
                None => parse_sheet_data(&pkg, &part, &xml)?,
            };
            (part.clone(), data)
        }
        None => {
            let dir = resolve_part(&wb.part, "worksheets");
            let mut k = wb.sheets.len() + 1;
            while pkg.has_part(&format!("{dir}/sheet{k}.xml")) {
                k += 1;
            }
            (format!("{dir}/sheet{k}.xml"), new_sheet_data())
        }
    };
    let is_new_sheet = !pkg.has_part(&sheet_part);

    // Shared-string references removed from the sheet (cleared or overwritten `t="s"` cells),
    // so `<sst count>` keeps counting the workbook's actual references.
    let mut released_strings = 0usize;
    // Guard formulas that cannot be partially overwritten, then clear/overwrite cells.
    let formula_removed = if replace {
        let had_formula = data
            .rows
            .values()
            .any(|row| row.cells.values().any(|c| c.formula.is_some()));
        for row in data.rows.values_mut() {
            released_strings += row.cells.values().filter(|c| c.is_shared_string()).count();
            row.cells.clear();
            row.touched = true;
        }
        had_formula
    } else {
        check_formula_overwrites(&pkg, &data, cells)?;
        cells.iter().any(|(&(r, c), cell)| {
            !matches!(cell, OutCell::Style(_))
                && data
                    .rows
                    .get(&r)
                    .and_then(|row| row.cells.get(&u32::from(c)))
                    .is_some_and(|cell| cell.formula.is_some())
        })
    };

    let mut strings = SharedStrings::load(&pkg, &wb)?;
    let mut styles = Styles::load(&pkg, &wb)?;
    for (&(r, c), cell) in cells {
        let col = u32::from(c);
        let reference = cell_ref(r, col);
        if let OutCell::Style(num_fmt) = cell
            && let Some(row) = data.rows.get_mut(&r)
            && let Some(old) = row.cells.get_mut(&col)
        {
            if let Some(num_fmt) = num_fmt {
                let base = old.style().filter(|_| keep_styles != KeepStyles::No);
                let xf = styles.xf_for(&pkg, num_fmt, base.as_deref())?;
                let tag = old.start_tag();
                let styled = with_attr(tag, "s", &xf.to_string());
                old.xml.replace_range(..tag.len(), &styled);
                row.touched = true;
            }
            continue;
        }
        let existing = data.rows.get(&r).and_then(|row| row.cells.get(&col));
        if existing.is_some_and(SheetCell::is_shared_string) {
            released_strings += 1;
        }
        // `Some(None)`: an existing cell with the default style (no `s` attribute).
        let mut kept_style: Option<Option<String>> = existing.map(SheetCell::style);
        // Under `putexcel`, a new number format leaves fonts, colors and borders as they are.
        let base = kept_style.clone().flatten();
        let base = base.filter(|_| keep_styles == KeepStyles::Unformatted);
        let mut is_styled = false;
        if let OutCell::Styled(_, num_fmt) = cell {
            let xf = styles.xf_for(&pkg, num_fmt, base.as_deref())?;
            kept_style = Some(Some(xf.to_string()));
            is_styled = true;
        }
        let cell = cell.bare();
        let style_attr = |s: Option<&String>| {
            s.map(|s| format!(" s=\"{}\"", xml_escape(s, true)))
                .unwrap_or_default()
        };
        if matches!(cell, OutCell::Blank) {
            if let Some(row) = data.rows.get_mut(&r) {
                row.touched = true;
                row.cells.remove(&col);
            }
            continue;
        }
        let xml = match cell {
            OutCell::Number { value, num_fmt } => {
                // Stata 19.5 (black-box): a date/datetime value always takes its date style;
                // any other number keeps the overwritten cell's style under `keepcellfmt`, or takes
                // its own number format. Without one, `putexcel` keeps the style too.
                let is_date = matches!(num_fmt, Some(NumFmt::Builtin(14 | 22)));
                let style = match (num_fmt, &kept_style) {
                    (_, Some(s)) if keep_styles == KeepStyles::KeepCellFmt && !is_date => {
                        style_attr(s.as_ref())
                    }
                    (Some(nf), _) => {
                        let xf = styles.xf_for(&pkg, nf, base.as_deref())?;
                        format!(" s=\"{xf}\"")
                    }
                    (None, Some(s)) if keep_styles != KeepStyles::No => style_attr(s.as_ref()),
                    (None, _) => String::new(),
                };
                format!(
                    "<c r=\"{reference}\"{style}><v>{}</v></c>",
                    number_text(*value)
                )
            }
            // Strings keep the overwritten cell's style, with or without `keepcellfmt`.
            OutCell::Text(text) if text.is_empty() => {
                let style = style_attr(kept_style.as_ref().and_then(Option::as_ref));
                format!("<c r=\"{reference}\"{style} t=\"str\"><f>\"\"</f><v></v></c>")
            }
            OutCell::Text(text) => {
                let clipped: String = text.chars().take(32_767).collect();
                let index = strings.intern(&clipped);
                let style = style_attr(kept_style.as_ref().and_then(Option::as_ref));
                format!("<c r=\"{reference}\"{style} t=\"s\"><v>{index}</v></c>")
            }
            OutCell::Formula(expr) => {
                let f = expr.trim().strip_prefix('=').unwrap_or(expr.trim());
                let style = style_attr(kept_style.as_ref().and_then(Option::as_ref));
                format!(
                    "<c r=\"{reference}\"{style}><f>{}</f></c>",
                    xml_escape(f, false)
                )
            }
            // A missing value of `export excel` is an empty cell, so its row still counts.
            OutCell::Empty => {
                let kept = kept_style.as_ref().and_then(Option::as_ref);
                let style = style_attr(kept.filter(|_| is_styled || keep_styles != KeepStyles::No));
                format!("<c r=\"{reference}\"{style}/>")
            }
            OutCell::Style(num_fmt) => {
                let xf = num_fmt.as_ref().map(|nf| styles.xf_for(&pkg, nf, None));
                let style = style_attr(xf.transpose()?.map(|xf| xf.to_string()).as_ref());
                format!("<c r=\"{reference}\"{style}/>")
            }
            OutCell::Blank | OutCell::Styled(..) => unreachable!(),
        };
        let row = data.rows.entry(r).or_insert_with(|| SheetRow {
            lead: Vec::new(),
            raw: String::new(),
            explicit_ref: true,
            attrs: Vec::new(),
            cells: BTreeMap::new(),
            extras: Vec::new(),
            unread: None,
            touched: true,
        });
        row.touched = true;
        row.cells.insert(
            col,
            SheetCell {
                xml,
                explicit_ref: true,
                formula: (matches!(cell, OutCell::Formula(_))
                    || matches!(cell, OutCell::Text(t) if t.is_empty()))
                .then_some(FormulaKind::Normal),
            },
        );
    }

    // Apply the edits.
    pkg.set_text(&sheet_part, data.render());
    strings.release(released_strings);
    strings.apply(&mut pkg, &mut wb)?;
    styles.apply(&mut pkg)?;
    if formula_removed {
        drop_calc_chain(&mut pkg, &mut wb)?;
    }
    if is_new_sheet {
        let target = relative_target(&wb.part, &sheet_part);
        let rel_id = add_relationship(&mut pkg, &mut wb, REL_TYPE_WORKSHEET, &target)?;
        add_content_type_override(&mut pkg, &sheet_part, CT_WORKSHEET)?;
        register_sheet(&mut pkg, &wb, sheet_name, &rel_id)?;
    }
    pkg.finish()
}

/// Add `<sheet name=".." sheetId=".." r:id=".."/>` to `workbook.xml`.
fn register_sheet(
    pkg: &mut XlsxPackage,
    wb: &WorkbookInfo,
    sheet_name: &str,
    rel_id: &str,
) -> Result<(), SessionError> {
    let mut xml = pkg.require_text(&wb.part)?;
    let prefix = match &wb.rel_prefix {
        Some(p) => p.clone(),
        None => {
            // Bind a relationships prefix on the workbook root.
            let (rs, re) =
                root_element(&xml).ok_or_else(|| pkg.fail("workbook.xml is malformed"))?;
            let mut prefix = "r".to_string();
            while xml[rs..re].contains(&format!("xmlns:{prefix}=")) {
                prefix.push('r');
            }
            let tag = with_attr(&xml[rs..re], &format!("xmlns:{prefix}"), NS_REL);
            xml = format!("{}{tag}{}", &xml[..rs], &xml[re..]);
            prefix
        }
    };
    // `<sheets>` is a direct child of `<workbook>` and its `<sheet>`s are ITS direct children
    // (depth-aware: commented-out or nested copies are never counted or appended to).
    let sheets = root_child(&xml, "workbook", "sheets")
        .ok_or_else(|| pkg.fail("workbook.xml has no <sheets>"))?;
    let max_id = child_tags(&xml, sheets, "sheet")
        .ok_or_else(|| pkg.fail("workbook.xml has a malformed <sheets>"))?
        .into_iter()
        .filter_map(|(s, e)| {
            tag_attr(&xml[s..e], "sheetId").and_then(|v| v.trim().parse::<u32>().ok())
        })
        .max()
        .unwrap_or(0);
    let element = format!(
        "<sheet name=\"{}\" sheetId=\"{}\" {prefix}:id=\"{rel_id}\"/>",
        xml_escape(sheet_name, true),
        max_id + 1
    );
    let text = insert_before_close(&xml, sheets.0, &element)
        .ok_or_else(|| pkg.fail("workbook.xml has no </sheets>"))?;
    pkg.set_text(&wb.part.clone(), text);
    Ok(())
}

/// Reject relationships on the target worksheet that a cell write could corrupt: external
/// relationships other than hyperlinks, and tables / pivot tables whose ranges the written
/// cells (or a `replace`) would clobber.
fn check_sheet_relationships(
    pkg: &XlsxPackage,
    sheet_part: &str,
    cells: &SheetCells,
    replace: bool,
) -> Result<(), SessionError> {
    let Some(rels_xml) = pkg.part_text(&rels_part_of(sheet_part))? else {
        return Ok(());
    };
    let rels = parse_relationships(&rels_xml).ok_or_else(|| {
        pkg.fail(format!(
            "{} is malformed; the target sheet's tables cannot be checked",
            rels_part_of(sheet_part)
        ))
    })?;
    for rel in rels {
        if rel.external && !rel_type_is(&rel, "hyperlink") {
            return Err(pkg.fail(format!(
                "the target sheet has an external relationship ({}) to {}",
                rel.rel_type.rsplit('/').next().unwrap_or("unknown"),
                rel.target
            )));
        }
        let kind = if rel_type_is(&rel, "table") {
            "table"
        } else if rel_type_is(&rel, "pivotTable") {
            "pivot table"
        } else {
            continue;
        };
        let part = resolve_part(sheet_part, &rel.target);
        let xml = pkg.require_text(&part)?;
        // Depth-aware: a table's range is on its `<table>` document element; a pivot table's
        // on the `<location>` child of `<pivotTableDefinition>`. Commented-out or nested
        // copies are never read; an unlocatable range counts as a hit (fail closed).
        let tag = if kind == "table" {
            root_named(&xml, "table")
        } else {
            root_child(&xml, "pivotTableDefinition", "location")
        };
        let range = tag
            .and_then(|(s, e)| tag_attr(&xml[s..e], "ref"))
            .and_then(|r| parse_range(&r));
        let hit = match range {
            Some(range) => replace || cells.keys().any(|&(r, c)| in_range(range, r, u32::from(c))),
            None => true,
        };
        if hit {
            return Err(pkg.fail(format!(
                "the written cells overlap a {kind} on the target sheet"
            )));
        }
    }
    Ok(())
}

/// Reject overwrites that would break formulas spanning several cells: part of an array
/// formula's range, or the anchor of a shared formula whose other cells are not overwritten.
fn check_formula_overwrites(
    pkg: &XlsxPackage,
    data: &SheetData,
    cells: &SheetCells,
) -> Result<(), SessionError> {
    let writes = |cell: &OutCell| !matches!(cell, OutCell::Style(_));
    let written =
        |r: u32, c: u32| u16::try_from(c).is_ok_and(|c| cells.get(&(r, c)).is_some_and(writes));
    let mut orphaned_shared: HashSet<String> = HashSet::new();
    for (&r, row) in &data.rows {
        for (&c, cell) in &row.cells {
            match &cell.formula {
                Some(FormulaKind::Array { range: Some(range) }) => {
                    let (r1, c1, r2, c2) = *range;
                    let size = u64::from(r2 - r1 + 1) * u64::from(c2 - c1 + 1);
                    let covered = cells
                        .iter()
                        .filter(|&(&(wr, wc), cell)| {
                            writes(cell) && in_range(*range, wr, u32::from(wc))
                        })
                        .count() as u64;
                    if covered > 0 && covered < size {
                        return Err(pkg.fail(format!(
                            "the written cells overwrite part of the array formula at {}",
                            cell_ref(r, c)
                        )));
                    }
                }
                Some(FormulaKind::Shared {
                    si,
                    master_ref: Some(_),
                }) if written(r, c) => {
                    orphaned_shared.insert(si.clone());
                }
                _ => {}
            }
        }
    }
    for (&r, row) in &data.rows {
        for (&c, cell) in &row.cells {
            if let Some(FormulaKind::Shared {
                si,
                master_ref: None,
            }) = &cell.formula
                && orphaned_shared.contains(si)
                && !written(r, c)
            {
                return Err(pkg.fail(format!(
                    "the written cells overwrite the anchor of the shared formula used by {}",
                    cell_ref(r, c)
                )));
            }
        }
    }
    Ok(())
}

/// Excel number format for a Stata display format (`None` = General).
fn excel_number_format(fmt: Option<&DisplayFormat>) -> Option<NumFmt> {
    match fmt? {
        // Black-box Stata 19.5: `%8.0fc` and a decimal comma count as `%8.0f`, and commas show only
        // with two decimals or a `g`. For formats with other decimals and for `%9.0g`, Stata writes
        // `0`, which hides the decimals in Excel; here they stay. Stata imports both alike.
        DisplayFormat::Numeric {
            euro_comma: true, ..
        } => Some(NumFmt::Builtin(1)),
        DisplayFormat::Numeric {
            kind: NumericKind::Fixed,
            decimals,
            comma,
            ..
        } => match (decimals, comma) {
            (0, _) => Some(NumFmt::Builtin(1)),
            (2, false) => Some(NumFmt::Builtin(2)),
            (2, true) => Some(NumFmt::Builtin(4)),
            (d, c) => {
                let int_part = if *c { "#,##0" } else { "0" };
                Some(NumFmt::Custom(format!("{int_part}.{}", "0".repeat(*d))))
            }
        },
        DisplayFormat::Numeric {
            kind: NumericKind::General,
            comma: true,
            ..
        } => Some(NumFmt::Builtin(3)),
        DisplayFormat::Numeric {
            kind: NumericKind::Exponential,
            decimals: 2,
            ..
        } => Some(NumFmt::Builtin(11)),
        _ => None,
    }
}

/// One variable of `export excel`: how its values become cells.
struct ExportColumn<'a> {
    col: u16,
    var: &'a StataVariable,
    /// The texts of its value label, and those that are not UTF-8.
    labels: Option<ValueLabel<'a>>,
    format: Option<DisplayFormat>,
    /// The Excel format of its numbers. A period that is no date has none.
    num_fmt: Option<NumFmt>,
    /// What `missing()` writes: a text that is a number counts as one.
    missing: Option<(&'a str, Option<f64>)>,
    /// The format of `datestring()`, for a date.
    date_text: Option<&'a DisplayFormat>,
    is_1904: bool,
}

type ValueLabel<'a> = (
    Option<&'a BTreeMap<i32, String>>,
    Option<&'a BTreeMap<i32, Vec<u8>>>,
);

enum ExportCell<'a> {
    /// `formatted`: with the `num_fmt` of the column.
    Number {
        value: f64,
        formatted: bool,
    },
    Text(Cow<'a, str>),
    Blank,
}

impl<'a> ExportColumn<'a> {
    /// Whether every cell is a text.
    fn is_text(&self) -> bool {
        self.labels.is_some() || matches!(self.var.data(), ColumnData::Str(_) | ColumnData::StrL(_))
    }

    fn cell(&self, obs: usize) -> Result<ExportCell<'a>, SessionError> {
        let invalid = || SessionError::runtime(9901, "invalid UTF-8 string bytes in Excel export");
        let utf8 = |bytes: &'a [u8]| std::str::from_utf8(bytes).map_err(|_| invalid());
        let text = |bytes: &'a [u8]| {
            let text = utf8(bytes)?;
            match crate::byte_text::text_to_bytes(text) {
                Cow::Borrowed(_) => Ok(Cow::Borrowed(text)),
                Cow::Owned(bytes) => String::from_utf8(bytes)
                    .map(Cow::Owned)
                    .map_err(|_| invalid()),
            }
        };
        let num = match self.var.data() {
            ColumnData::Str(col) => return Ok(ExportCell::Text(text(col.bytes_at(obs))?)),
            ColumnData::StrL(col) => {
                return Ok(ExportCell::Text(match &col[obs] {
                    StrLValue::Text(s) => text(s.as_bytes())?,
                    StrLValue::Binary(bytes) => Cow::Borrowed(utf8(bytes)?),
                }));
            }
            data => data
                .get_num(obs)
                .unwrap_or(StataNum::Missing(StataMissing::Dot)),
        };
        if let Some(labels) = self.labels {
            return self.labelled_cell(num, labels);
        }
        let (x, is_missing) = match (num, self.missing) {
            (StataNum::Finite(x), _) => (x, false),
            (_, Some((_, Some(x)))) => (x, true),
            (_, Some((text, None))) => return Ok(ExportCell::Text(Cow::Borrowed(text))),
            (_, None) => return Ok(ExportCell::Blank),
        };
        // Black-box Stata 19.5: this ignores the unit of the variable, and the text has the full
        // width of the format, unless that is left-justified.
        if let Some(format) = self.date_text {
            let text = format_parsed_padded(StataNum::from_f64(x), format).unwrap_or_default();
            let text = match format {
                DisplayFormat::Time { left: true, .. } => text.trim().to_string(),
                _ => text,
            };
            return Ok(ExportCell::Text(text.into()));
        }
        let number = |value, formatted| Ok(ExportCell::Number { value, formatted });
        let serial = |days| stata_days_to_excel_serial(days, self.is_1904);
        if is_generic_time(&self.var.display_format) {
            // Black-box Stata 19.5 writes `%tg` as milliseconds, without a date format.
            return number(serial(x / MS_PER_DAY), false);
        }
        let Some(DisplayFormat::Time { unit, .. }) = &self.format else {
            return number(x, self.num_fmt.is_some() && !is_missing);
        };
        let days = match unit {
            // `export excel` does not take the leap seconds out.
            TimeUnit::Clock | TimeUnit::LeapClock => Some(x / MS_PER_DAY),
            // The number of `missing()` is a day also for weeks, months and so on.
            _ if is_missing => Some(x),
            TimeUnit::Day => Some(x),
            other => time_value_to_day_ms(x, *other).map(|(d, _)| d as f64),
        };
        // A period outside the calendar becomes the number behind Stata's `.`.
        number(days.map_or(f64::powi(2.0, 1023), serial), true)
    }

    /// The text of a value label, or the number or the code of the missing value.
    fn labelled_cell(
        &self,
        num: StataNum,
        (texts, raw_texts): ValueLabel<'a>,
    ) -> Result<ExportCell<'a>, SessionError> {
        if num == StataNum::Missing(StataMissing::Dot) {
            return Ok(ExportCell::Text("".into()));
        }
        let code = crate::commands::vars_egen::label_key(num);
        let raw = code
            .and_then(|code| raw_texts?.get(&code))
            .map(Vec::as_slice);
        let text = code
            .and_then(|code| texts?.get(&code))
            .map(|text| text.as_bytes());
        Ok(ExportCell::Text(
            match raw.or(text).filter(|text| !text.is_empty()) {
                Some(raw) => Cow::Borrowed(std::str::from_utf8(raw).map_err(|_| {
                    SessionError::runtime(9901, "invalid UTF-8 value label in Excel export")
                })?),
                // The format of the variable does not count.
                None => Cow::Owned(format_display(num, "%9.0g").unwrap_or_default()),
            },
        ))
    }
}

fn is_generic_time(format: &str) -> bool {
    format.starts_with("%tg")
}

fn value_text_strict_utf8(value: &StataValue, rc: i32) -> Result<String, SessionError> {
    match value {
        StataValue::Str(s) | StataValue::StrL(StrLValue::Text(s)) => {
            let bytes = crate::byte_text::text_to_bytes(s);
            std::str::from_utf8(&bytes)
                .map(str::to_string)
                .map_err(|_| {
                    SessionError::runtime(rc, "invalid UTF-8 string bytes in Excel export")
                })
        }
        StataValue::StrBytes(b) | StataValue::StrL(StrLValue::Binary(b)) => std::str::from_utf8(b)
            .map(str::to_string)
            .map_err(|_| SessionError::runtime(rc, "invalid UTF-8 string bytes in Excel export")),
        StataValue::Numeric(n) => Ok(format_display(*n, "%9.0g").unwrap_or_default()),
    }
}

/// The worksheet column of the exported variable number `index`.
fn export_col_index(opts: &ExportOptions, index: usize) -> Result<u16, SessionError> {
    let origin_col = opts.cell.map_or(0, |(_, col)| col);
    u16::try_from(origin_col as usize + index)
        .ok()
        .filter(|c| *c < 16_384)
        .ok_or_else(|| SessionError::runtime(198, "too many variables for an Excel worksheet"))
}

/// The texts of the first row (`firstrow()`), one for each variable.
fn export_header(
    dataset: &StataDataset,
    var_names: &[String],
    opts: &ExportOptions,
) -> Result<Option<Vec<String>>, SessionError> {
    let Some(mode) = opts.header else {
        return Ok(None);
    };
    let mut header = Vec::with_capacity(var_names.len());
    for (index, name) in var_names.iter().enumerate() {
        let var = dataset
            .variable(name)
            .ok_or_else(|| SessionError::runtime(111, format!("variable {name} not found")))?;
        let label = match mode {
            HeaderMode::Names => None,
            HeaderMode::Labels => var.label_raw_bytes().filter(|raw| !raw.is_empty()),
        };
        let (bytes, message) = match label {
            Some(raw) => (
                Cow::Borrowed(raw),
                "invalid UTF-8 variable label in Excel export",
            ),
            None => (
                crate::byte_text::text_to_bytes(name),
                "invalid UTF-8 variable name in Excel export",
            ),
        };
        let text = std::str::from_utf8(&bytes).map_err(|_| SessionError::runtime(9901, message))?;
        header.push(text.to_string());
        export_col_index(opts, index)?;
    }
    Ok(Some(header))
}

/// The exported variable number `index`, with date serials in the 1904 system when `is_1904`,
/// i.e. when writing into an existing 1904-epoch workbook.
fn export_column<'a>(
    dataset: &'a StataDataset,
    var_names: &[String],
    index: usize,
    opts: &'a ExportOptions,
    is_1904: bool,
) -> Result<ExportColumn<'a>, SessionError> {
    let name = &var_names[index];
    let var = dataset
        .variable(name)
        .ok_or_else(|| SessionError::runtime(111, format!("variable {name} not found")))?;
    // Black-box Stata 19.5: dates stay dates, but left-justified ones such as `%-td` are numbers.
    let format = parse_display_format(&var.display_format).filter(|format| {
        let is_left = var.display_format.starts_with("%-");
        !(is_left && matches!(format, DisplayFormat::Time { .. }))
    });
    let is_date =
        matches!(format, Some(DisplayFormat::Time { .. })) || is_generic_time(&var.display_format);
    let label = (var.value_label_name.as_deref()).filter(|_| !opts.nolabel && !is_date);
    Ok(ExportColumn {
        col: export_col_index(opts, index)?,
        var,
        // A label that is not defined counts as one without texts.
        labels: label.map(|name| {
            let texts = dataset.value_labels().get(name);
            (texts, dataset.value_label_raw_bytes_map(name))
        }),
        num_fmt: match &format {
            Some(DisplayFormat::Time { unit, .. }) => Some(NumFmt::Builtin(match unit {
                TimeUnit::Clock | TimeUnit::LeapClock => 22,
                _ => 14,
            })),
            // With `keepcellfmt`, the format of other numbers is up to the cell, also in a new file.
            other => excel_number_format(other.as_ref().filter(|_| !opts.keepcellfmt)),
        },
        format,
        missing: opts.missing.as_deref().map(|text| {
            match crate::runtime::expr_ext::stata_number(text.trim().as_bytes()) {
                Some(StataNum::Finite(x)) => (text, Some(x)),
                _ => (text, None),
            }
        }),
        date_text: opts.datestring.as_ref().filter(|_| is_date),
        is_1904,
    })
}

/// The observations that `if` and `in` keep.
fn kept_rows(mask: &[bool]) -> impl Iterator<Item = usize> {
    (mask.iter().enumerate()).filter_map(|(obs, keep)| keep.then_some(obs))
}

/// Build the exported cells for the in-memory dataset.
fn export_cells(
    session: &StataSession,
    var_names: &[String],
    mask: &[bool],
    opts: &ExportOptions,
    is_1904: bool,
) -> Result<SheetCells, SessionError> {
    let dataset = session.dataset();
    let mut row = opts.cell.map_or(0, |(row, _)| row);
    let mut cells = SheetCells::new();
    if let Some(header) = export_header(dataset, var_names, opts)? {
        for (index, text) in header.into_iter().enumerate() {
            cells.insert((row, export_col_index(opts, index)?), OutCell::Text(text));
        }
        row += 1;
    }
    for index in 0..var_names.len() {
        let column = export_column(dataset, var_names, index, opts, is_1904)?;
        for (out_row, obs) in (row..).zip(kept_rows(mask)) {
            let cell = match column.cell(obs)? {
                ExportCell::Number { value, formatted } => OutCell::Number {
                    value,
                    num_fmt: column.num_fmt.clone().filter(|_| formatted),
                },
                ExportCell::Text(text) => OutCell::Text(text.into_owned()),
                ExportCell::Blank => OutCell::Empty,
            };
            cells.insert((out_row, column.col), cell);
        }
    }
    Ok(cells)
}

fn xlsx_error(err: impl std::fmt::Display) -> SessionError {
    io_error(603, format!("Excel write error: {err}"))
}

fn write_workbook(sheets: &[(String, SheetCells)]) -> Result<Vec<u8>, SessionError> {
    let mut workbook = Workbook::new();
    let mut formats: BTreeMap<String, Format> = BTreeMap::new();
    for (name, cells) in sheets {
        let worksheet = workbook.add_worksheet();
        worksheet
            .set_name(name)
            .map_err(|e| SessionError::syntax(format!("invalid worksheet name \"{name}\": {e}")))?;
        // The library writes an empty result of a formula as this text.
        worksheet.set_formula_result_default("");
        let mut format_of = |nf: &NumFmt| {
            let format = formats.entry(format!("{nf:?}"));
            let format = format.or_insert_with(|| match nf {
                NumFmt::Builtin(id) => Format::new().set_num_format_index(*id),
                NumFmt::Custom(code) => Format::new().set_num_format(code),
            });
            format.clone()
        };
        for (&(row, col), cell) in cells {
            let format = match (cell.bare(), cell.num_fmt()) {
                // An empty cell is only written with a format.
                (OutCell::Style(_) | OutCell::Empty, None | Some(NumFmt::Builtin(0))) => {
                    format_of(&NumFmt::Custom("General".into()))
                }
                (_, Some(num_fmt)) => format_of(num_fmt),
                (_, None) => Format::default(),
            };
            match cell.bare() {
                OutCell::Number { value, num_fmt } => match num_fmt {
                    None => {
                        worksheet
                            .write_number(row, col, *value)
                            .map_err(xlsx_error)?;
                    }
                    Some(nf) => {
                        worksheet
                            .write_number_with_format(row, col, *value, &format_of(nf))
                            .map_err(xlsx_error)?;
                    }
                },
                // Empty strings are written as `=""` formula cells whose cached result is the empty
                // text, so readers decode them as empty strings rather than blanks or zeros.
                OutCell::Text(text) if text.is_empty() => {
                    worksheet
                        .write_formula_with_format(
                            row,
                            col,
                            Formula::new("=\"\"").set_result(""),
                            &format,
                        )
                        .map_err(xlsx_error)?;
                }
                OutCell::Text(text) => {
                    let clipped: String = text.chars().take(32_767).collect();
                    worksheet
                        .write_string_with_format(row, col, clipped, &format)
                        .map_err(xlsx_error)?;
                }
                OutCell::Formula(expr) => {
                    let f = expr.trim().strip_prefix('=').unwrap_or(expr.trim());
                    worksheet
                        .write_formula_with_format(
                            row,
                            col,
                            Formula::new(f).set_result("0"),
                            &format,
                        )
                        .map_err(xlsx_error)?;
                }
                OutCell::Style(_) | OutCell::Empty => {
                    worksheet
                        .write_blank(row, col, &format)
                        .map_err(xlsx_error)?;
                }
                OutCell::Blank | OutCell::Styled(..) => {}
            }
        }
    }
    let bytes = workbook.save_to_buffer().map_err(xlsx_error)?;
    let has_formula = |cell: &OutCell| matches!(cell.bare(), OutCell::Formula(_));
    if !sheets
        .iter()
        .any(|(_, cells)| cells.values().any(has_formula))
    {
        return Ok(bytes);
    }
    // Formulas have no result yet: with one, Stata imports it instead of a missing value.
    let mut pkg = XlsxPackage::from_bytes(Path::new("workbook"), bytes)?;
    for index in 1..=sheets.len() {
        let part = format!("xl/worksheets/sheet{index}.xml");
        let xml = pkg.require_text(&part)?;
        pkg.set_text(&part, xml.replace("</f><v>0</v></c>", "</f></c>"));
    }
    pkg.finish()
}

// ---------------------------------------------------------------------------
// Pure-Rust OLE2 / MS-CFB + BIFF8 (.xls) writer and modifier
// ---------------------------------------------------------------------------

/// Append one BIFF8 record (`[rec_id: u16 LE, len: u16 LE, payload]`).
fn push_biff_record(out: &mut Vec<u8>, rec_id: u16, payload: &[u8]) {
    debug_assert!(payload.len() <= 8224);
    out.extend_from_slice(&rec_id.to_le_bytes());
    out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
    out.extend_from_slice(payload);
}

/// Encode a BIFF8 ShortXLUnicodeString (`[cch: u8, flags: u8, chars]`), used in `BOUNDSHEET` and
/// `FONT`.
fn encode_biff8_short_str(s: &str) -> Vec<u8> {
    let all_latin1 = s.chars().all(|c| (c as u32) <= 0xFF);
    if all_latin1 {
        let chars: Vec<u8> = s.chars().take(255).map(|c| c as u8).collect();
        let mut buf = Vec::with_capacity(2 + chars.len());
        buf.push(chars.len() as u8);
        buf.push(0x00);
        buf.extend_from_slice(&chars);
        buf
    } else {
        let units: Vec<u16> = s.encode_utf16().take(255).collect();
        let mut buf = Vec::with_capacity(2 + units.len() * 2);
        buf.push(units.len() as u8);
        buf.push(0x01);
        for u in units {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        buf
    }
}

/// Encode a BIFF8 XLUnicodeString (`[cch: u16 LE, flags: u8, chars]`), used in `FORMAT`.
fn encode_biff8_long_str(s: &str) -> Vec<u8> {
    let all_latin1 = s.chars().all(|c| (c as u32) <= 0xFF);
    if all_latin1 {
        let chars: Vec<u8> = s.chars().take(32_767).map(|c| c as u8).collect();
        let mut buf = Vec::with_capacity(3 + chars.len());
        buf.extend_from_slice(&(chars.len() as u16).to_le_bytes());
        buf.push(0x00);
        buf.extend_from_slice(&chars);
        buf
    } else {
        let units: Vec<u16> = s.encode_utf16().take(32_767).collect();
        let mut buf = Vec::with_capacity(3 + units.len() * 2);
        buf.extend_from_slice(&(units.len() as u16).to_le_bytes());
        buf.push(0x01);
        for u in units {
            buf.extend_from_slice(&u.to_le_bytes());
        }
        buf
    }
}

/// One Shared String Table (`SST`) entry preserving rich-text runs and Asian phonetic bytes
/// verbatim so surgical `.xls` edits never lose formatting on existing strings.
#[derive(Debug, Clone)]
struct BiffSstEntry {
    units: Vec<u16>,
    all_latin1: bool,
    rich_runs: Vec<u8>,
    ext_bytes: Vec<u8>,
    plain_text: Option<String>,
}

impl BiffSstEntry {
    fn from_plain(s: &str) -> Self {
        let all_latin1 = s.chars().all(|c| (c as u32) <= 0xFF);
        let units: Vec<u16> = if all_latin1 {
            s.chars().take(32_767).map(|c| c as u16).collect()
        } else {
            let mut u: Vec<u16> = s.encode_utf16().take(32_767).collect();
            // Never end on an unpaired high surrogate if truncated at 32_767 UTF-16 code units.
            if u.last().is_some_and(|&c| (0xD800..=0xDBFF).contains(&c)) {
                u.pop();
            }
            u
        };
        Self {
            units,
            all_latin1,
            rich_runs: Vec::new(),
            ext_bytes: Vec::new(),
            plain_text: Some(s.to_string()),
        }
    }
}

/// Write a slice of BIFF8 `SST` (`0x00FC`) entries with automatic `CONTINUE` (`0x003C`) record
/// splitting at the 8224-byte BIFF8 limit, preserving rich-text runs, phonetic bytes, and never
/// splitting a UTF-16 surrogate pair across a `CONTINUE` boundary.
fn write_biff8_sst_entries(out: &mut Vec<u8>, entries: &[BiffSstEntry], total_refs: u32) {
    const MAX_REC: usize = 8224;
    let mut rec_id: u16 = 0x00FC; // SST
    let mut buf = Vec::with_capacity(MAX_REC);
    buf.extend_from_slice(&total_refs.to_le_bytes());
    buf.extend_from_slice(&(entries.len() as u32).to_le_bytes());

    let flush = |out: &mut Vec<u8>, rec_id: &mut u16, buf: &mut Vec<u8>| {
        push_biff_record(out, *rec_id, buf);
        *rec_id = 0x003C; // CONTINUE
        buf.clear();
    };

    for entry in entries {
        let is_utf16 = !entry.all_latin1;
        let has_rich = !entry.rich_runs.is_empty();
        let has_ext = !entry.ext_bytes.is_empty();
        let mut flags: u8 = u8::from(is_utf16);
        if has_ext {
            flags |= 0x04;
        }
        if has_rich {
            flags |= 0x08;
        }
        let hdr_len = 3 + if has_rich { 2 } else { 0 } + if has_ext { 4 } else { 0 };
        let first_char_min = if entry.units.is_empty() {
            0
        } else if is_utf16 {
            // Reserve 4 bytes so a leading surrogate pair never splits immediately after header.
            if entry
                .units
                .first()
                .is_some_and(|&c| (0xD800..=0xDBFF).contains(&c))
                && entry.units.len() >= 2
            {
                4
            } else {
                2
            }
        } else {
            1
        };
        if buf.len() + hdr_len + first_char_min > MAX_REC {
            flush(out, &mut rec_id, &mut buf);
        }
        buf.extend_from_slice(&(entry.units.len() as u16).to_le_bytes());
        buf.push(flags);
        if has_rich {
            buf.extend_from_slice(&((entry.rich_runs.len() / 4) as u16).to_le_bytes());
        }
        if has_ext {
            buf.extend_from_slice(&(entry.ext_bytes.len() as u32).to_le_bytes());
        }

        let char_stride = if is_utf16 { 2 } else { 1 };
        let mut pos = 0usize; // index in `entry.units`
        while pos < entry.units.len() {
            let avail = MAX_REC - buf.len();
            let mut take_units = (avail / char_stride).min(entry.units.len() - pos);
            // Never split a UTF-16 surrogate pair (`0xD800..=0xDBFF` + `0xDC00..=0xDFFF`) across
            // a CONTINUE record boundary.
            if is_utf16
                && take_units > 0
                && pos + take_units < entry.units.len()
                && (0xD800..=0xDBFF).contains(&entry.units[pos + take_units - 1])
            {
                take_units -= 1;
            }
            if take_units == 0 {
                flush(out, &mut rec_id, &mut buf);
                buf.push(u8::from(is_utf16));
                continue;
            }
            if is_utf16 {
                for &u in &entry.units[pos..pos + take_units] {
                    buf.extend_from_slice(&u.to_le_bytes());
                }
            } else {
                for &u in &entry.units[pos..pos + take_units] {
                    buf.push(u as u8);
                }
            }
            pos += take_units;
            if pos < entry.units.len() {
                flush(out, &mut rec_id, &mut buf);
                buf.push(u8::from(is_utf16));
            }
        }

        // Rich-text formatting runs (`4 * cRun` bytes) and phonetic ext bytes continue across
        // CONTINUE boundaries WITHOUT a 1-byte character encoding flag.
        let write_raw_tail =
            |raw: &[u8], out: &mut Vec<u8>, rec_id: &mut u16, buf: &mut Vec<u8>| {
                let mut off = 0usize;
                while off < raw.len() {
                    let avail = MAX_REC - buf.len();
                    if avail == 0 {
                        flush(out, rec_id, buf);
                        continue;
                    }
                    let take = (raw.len() - off).min(avail);
                    buf.extend_from_slice(&raw[off..off + take]);
                    off += take;
                }
            };
        if has_rich {
            write_raw_tail(&entry.rich_runs, out, &mut rec_id, &mut buf);
        }
        if has_ext {
            write_raw_tail(&entry.ext_bytes, out, &mut rec_id, &mut buf);
        }
    }
    push_biff_record(out, rec_id, &buf);
}

fn write_biff8_sst(out: &mut Vec<u8>, sst_strings: &[String], total_refs: u32) {
    let entries: Vec<BiffSstEntry> = sst_strings
        .iter()
        .map(|s| BiffSstEntry::from_plain(s))
        .collect();
    write_biff8_sst_entries(out, &entries, total_refs);
}

/// Wrap a raw BIFF8 `Workbook` stream in a valid MS-CFB v3 (OLE2, 512-byte sector) container.
fn wrap_ole2_cfb(workbook_stream: &[u8]) -> Result<Vec<u8>, SessionError> {
    const SEC: usize = 512;
    const ENTRIES_PER_FAT: usize = SEC / 4; // 128
    const HEADER_DIFAT_SLOTS: usize = 109;
    const DIFAT_IDS_PER_SEC: usize = 127;
    const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
    const FREESECT: u32 = 0xFFFF_FFFF;
    const FATSECT: u32 = 0xFFFF_FFFD;
    const DIFSECT: u32 = 0xFFFF_FFFC;
    const NOSTREAM: u32 = 0xFFFF_FFFF;

    // Pad the Workbook stream to at least 4096 bytes (8 sectors) AND report stream size >= 4096
    // so it always lives in main FAT sectors rather than the Mini-Stream
    // (`miniStreamCutoffSize == 4096`).
    let padded_len = workbook_stream.len().max(4096);
    let wb_len = u32::try_from(padded_len)
        .map_err(|_| io_error(603, "BIFF8 .xls stream exceeds 4 GiB OLE2 limit"))?;
    let wb_sectors = padded_len.div_ceil(SEC);
    // Sector layout:
    //   0                              : Directory sector (1 sector: Root Entry + Workbook)
    //   1 .. 1 + wb_sectors            : Workbook stream data
    //   1 + wb_sectors .. + n_fat      : FAT sectors
    //   1 + wb_sectors + n_fat .. +n_d : DIFAT sectors (only if n_fat > 109)
    let mut n_fat = 1usize;
    let mut n_difat = 0usize;
    loop {
        let total = 1 + wb_sectors + n_fat + n_difat;
        let need_fat = total.div_ceil(ENTRIES_PER_FAT);
        let need_difat = if need_fat > HEADER_DIFAT_SLOTS {
            (need_fat - HEADER_DIFAT_SLOTS).div_ceil(DIFAT_IDS_PER_SEC)
        } else {
            0
        };
        if need_fat == n_fat && need_difat == n_difat {
            break;
        }
        n_fat = need_fat;
        n_difat = need_difat;
    }

    let dir_sec = 0u32;
    let wb_start = 1u32;
    let fat_start = (1 + wb_sectors) as u32;
    let difat_start = (1 + wb_sectors + n_fat) as u32;
    let total_sectors = 1 + wb_sectors + n_fat + n_difat;

    let mut out = vec![0u8; SEC * (1 + total_sectors)];

    // --- 512-byte MS-CFB Header ---
    let hdr = &mut out[0..SEC];
    hdr[0..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    hdr[24..26].copy_from_slice(&0x003Eu16.to_le_bytes()); // minor version
    hdr[26..28].copy_from_slice(&0x0003u16.to_le_bytes()); // major version (v3)
    hdr[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes()); // little-endian
    hdr[30..32].copy_from_slice(&9u16.to_le_bytes()); // sector shift = 512
    hdr[32..34].copy_from_slice(&6u16.to_le_bytes()); // mini sector shift = 64
    hdr[44..48].copy_from_slice(&(n_fat as u32).to_le_bytes());
    hdr[48..52].copy_from_slice(&dir_sec.to_le_bytes());
    hdr[56..60].copy_from_slice(&4096u32.to_le_bytes()); // mini stream cutoff
    hdr[60..64].copy_from_slice(&ENDOFCHAIN.to_le_bytes()); // first mini FAT sector
    hdr[64..68].copy_from_slice(&0u32.to_le_bytes()); // mini FAT sector count
    let first_difat = if n_difat > 0 { difat_start } else { ENDOFCHAIN };
    hdr[68..72].copy_from_slice(&first_difat.to_le_bytes());
    hdr[72..76].copy_from_slice(&(n_difat as u32).to_le_bytes());
    for slot in 0..HEADER_DIFAT_SLOTS {
        let val = if slot < n_fat {
            fat_start + slot as u32
        } else {
            FREESECT
        };
        let off = 76 + slot * 4;
        hdr[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    // --- Sector 0: Directory Sector (Root Entry + Workbook) ---
    let write_dir_entry =
        |dst: &mut [u8], name: &str, obj_type: u8, child_id: u32, start_sec: u32, size: u32| {
            let units: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
            for (i, u) in units.iter().enumerate() {
                dst[i * 2..i * 2 + 2].copy_from_slice(&u.to_le_bytes());
            }
            dst[64..66].copy_from_slice(&((units.len() * 2) as u16).to_le_bytes());
            dst[66] = obj_type;
            dst[67] = 1; // black node
            dst[68..72].copy_from_slice(&NOSTREAM.to_le_bytes()); // left sibling
            dst[72..76].copy_from_slice(&NOSTREAM.to_le_bytes()); // right sibling
            dst[76..80].copy_from_slice(&child_id.to_le_bytes());
            dst[116..120].copy_from_slice(&start_sec.to_le_bytes());
            dst[120..124].copy_from_slice(&size.to_le_bytes());
        };
    let dir_off = SEC; // sector 0 starts at file offset 512
    write_dir_entry(
        &mut out[dir_off..dir_off + 128],
        "Root Entry",
        5,
        1,
        ENDOFCHAIN,
        0,
    );
    write_dir_entry(
        &mut out[dir_off + 128..dir_off + 256],
        "Workbook",
        2,
        NOSTREAM,
        wb_start,
        wb_len,
    );

    // --- Sectors 1..1+wb_sectors: Workbook Stream ---
    let wb_off = SEC * (1 + wb_start as usize);
    out[wb_off..wb_off + workbook_stream.len()].copy_from_slice(workbook_stream);

    // --- FAT sectors ---
    let mut fat = vec![FREESECT; n_fat * ENTRIES_PER_FAT];
    fat[dir_sec as usize] = ENDOFCHAIN;
    for i in 0..wb_sectors {
        let s = wb_start as usize + i;
        fat[s] = if i + 1 < wb_sectors {
            (s + 1) as u32
        } else {
            ENDOFCHAIN
        };
    }
    for i in 0..n_fat {
        fat[fat_start as usize + i] = FATSECT;
    }
    for i in 0..n_difat {
        fat[difat_start as usize + i] = DIFSECT;
    }
    let fat_off = SEC * (1 + fat_start as usize);
    for (i, &val) in fat.iter().enumerate() {
        let pos = fat_off + i * 4;
        out[pos..pos + 4].copy_from_slice(&val.to_le_bytes());
    }

    // --- Optional DIFAT sectors ---
    for d in 0..n_difat {
        let sec_off = SEC * (1 + difat_start as usize + d);
        for slot in 0..DIFAT_IDS_PER_SEC {
            let fat_idx = HEADER_DIFAT_SLOTS + d * DIFAT_IDS_PER_SEC + slot;
            let val = if fat_idx < n_fat {
                fat_start + fat_idx as u32
            } else {
                FREESECT
            };
            let pos = sec_off + slot * 4;
            out[pos..pos + 4].copy_from_slice(&val.to_le_bytes());
        }
        let next_d = if d + 1 < n_difat {
            difat_start + (d + 1) as u32
        } else {
            ENDOFCHAIN
        };
        out[sec_off + DIFAT_IDS_PER_SEC * 4..sec_off + SEC].copy_from_slice(&next_d.to_le_bytes());
    }

    Ok(out)
}

/// Encode sheets into a standards-compliant OLE2 BIFF8 `.xls` workbook readable by Stata
/// `import excel`, Excel, LibreOffice, and `calamine`.
fn write_biff8_xls(
    sheets: &[(String, SheetCells)],
    is_1904: bool,
) -> Result<Vec<u8>, SessionError> {
    const MAX_XLS_ROWS: u32 = 65_536;
    const MAX_XLS_COLS: u16 = 256;

    for (name, cells) in sheets {
        validate_sheet_name(name)?;
        for (&(row, col), cell) in cells {
            if row >= MAX_XLS_ROWS || col >= MAX_XLS_COLS {
                return Err(io_error(
                    603,
                    format!(
                        "Excel .xls format supports at most {MAX_XLS_ROWS} rows and {MAX_XLS_COLS} columns"
                    ),
                ));
            }
            if matches!(cell.bare(), OutCell::Formula(_)) {
                return Err(SessionError::not_implemented(
                    "putexcel formula() to legacy .xls is not implemented",
                ));
            }
        }
    }

    // Collect shared strings and unique number formats across all sheets.
    let mut sst_strings: Vec<String> = Vec::new();
    let mut sst_map: BTreeMap<String, u32> = BTreeMap::new();
    let mut sst_total_refs: u32 = 0;

    let mut custom_fmts: Vec<(u16, String)> = Vec::new();
    let mut custom_fmt_ids: BTreeMap<String, u16> = BTreeMap::new();
    let mut xf_ifmts: Vec<u16> = Vec::new();
    let mut xf_map: BTreeMap<u16, u16> = BTreeMap::from([(0, 15)]);

    for (_, cells) in sheets {
        for cell in cells.values() {
            if let OutCell::Text(s) = cell.bare() {
                sst_total_refs = sst_total_refs.saturating_add(1);
                if !sst_map.contains_key(s) {
                    let idx = sst_strings.len() as u32;
                    sst_map.insert(s.clone(), idx);
                    sst_strings.push(s.clone());
                }
            }
            if let Some(nf) = cell.num_fmt() {
                let ifmt = match nf {
                    NumFmt::Builtin(id) => u16::from(*id),
                    NumFmt::Custom(code) => {
                        if let Some(&id) = custom_fmt_ids.get(code) {
                            id
                        } else {
                            let id = 164u16.saturating_add(custom_fmts.len() as u16);
                            custom_fmt_ids.insert(code.clone(), id);
                            custom_fmts.push((id, code.clone()));
                            id
                        }
                    }
                };
                if let Entry::Vacant(free) = xf_map.entry(ifmt) {
                    let xf_idx = 16u16.saturating_add(xf_ifmts.len() as u16);
                    free.insert(xf_idx);
                    xf_ifmts.push(ifmt);
                }
            }
        }
    }

    let mut wb = Vec::with_capacity(4096);

    // 1. Workbook Globals BOF (dt = 0x0005)
    let mut bof = [0u8; 16];
    bof[0..2].copy_from_slice(&0x0600u16.to_le_bytes()); // BIFF8
    bof[2..4].copy_from_slice(&0x0005u16.to_le_bytes()); // Workbook globals
    bof[4..6].copy_from_slice(&0x0DBBu16.to_le_bytes());
    bof[6..8].copy_from_slice(&0x07CCu16.to_le_bytes());
    bof[12..16].copy_from_slice(&0x0000_0006u32.to_le_bytes());
    push_biff_record(&mut wb, 0x0809, &bof);

    // CODEPAGE = UTF-16LE (1200)
    push_biff_record(&mut wb, 0x0042, &1200u16.to_le_bytes());
    // DATEMODE (0 = 1900, 1 = 1904)
    push_biff_record(&mut wb, 0x0022, &u16::from(is_1904).to_le_bytes());
    // WINDOW1
    let mut win1 = [0u8; 18];
    win1[4..6].copy_from_slice(&0x3A98u16.to_le_bytes());
    win1[6..8].copy_from_slice(&0x2710u16.to_le_bytes());
    win1[8..10].copy_from_slice(&0x0038u16.to_le_bytes());
    win1[14..16].copy_from_slice(&1u16.to_le_bytes());
    win1[16..18].copy_from_slice(&0x0258u16.to_le_bytes());
    push_biff_record(&mut wb, 0x003D, &win1);

    // 4 default FONT records (Excel reserves index 4)
    let mut font_rec = Vec::with_capacity(24);
    font_rec.extend_from_slice(&200u16.to_le_bytes()); // 10pt
    font_rec.extend_from_slice(&0u16.to_le_bytes());
    font_rec.extend_from_slice(&0x7FFFu16.to_le_bytes());
    font_rec.extend_from_slice(&400u16.to_le_bytes());
    font_rec.extend_from_slice(&[0u8; 6]);
    font_rec.extend_from_slice(&encode_biff8_short_str("Arial"));
    for _ in 0..4 {
        push_biff_record(&mut wb, 0x0031, &font_rec);
    }

    // Custom FORMAT records (`0x041E`)
    for (id, code) in &custom_fmts {
        let mut rec = Vec::with_capacity(8 + code.len() * 2);
        rec.extend_from_slice(&id.to_le_bytes());
        rec.extend_from_slice(&encode_biff8_long_str(code));
        push_biff_record(&mut wb, 0x041E, &rec);
    }

    // XF records (`0x00E0`): 15 style XFs (0..14), 1 default cell XF (15), plus custom cell XFs
    let push_xf = |wb: &mut Vec<u8>, ifmt: u16, is_style: bool| {
        let mut xf = [0u8; 20];
        xf[2..4].copy_from_slice(&ifmt.to_le_bytes());
        let type_prot: u16 = if is_style { 0xFFF5 } else { 0x0001 };
        xf[4..6].copy_from_slice(&type_prot.to_le_bytes());
        xf[6] = 0x20; // general alignment
        if !is_style && ifmt != 0 {
            xf[9] = 0x04; // fAtrNum = 1
        }
        xf[18..20].copy_from_slice(&0x20C0u16.to_le_bytes()); // default fill colors
        push_biff_record(wb, 0x00E0, &xf);
    };
    for _ in 0..15 {
        push_xf(&mut wb, 0, true);
    }
    push_xf(&mut wb, 0, false); // XF 15: default cell XF
    for &ifmt in &xf_ifmts {
        push_xf(&mut wb, ifmt, false);
    }

    // STYLE (`0x0293`): built-in Normal referencing XF 0
    push_biff_record(&mut wb, 0x0293, &[0x00, 0x80, 0x00, 0xFF]);

    // BOUNDSHEET (`0x0085`): remember the offset of each `lbPlyPos` field to patch later
    let mut bs_pos_offsets = Vec::with_capacity(sheets.len());
    for (name, _) in sheets {
        let name_enc = encode_biff8_short_str(name);
        let mut rec = Vec::with_capacity(6 + name_enc.len());
        rec.extend_from_slice(&0u32.to_le_bytes()); // placeholder lbPlyPos
        rec.extend_from_slice(&0u16.to_le_bytes()); // visible worksheet
        rec.extend_from_slice(&name_enc);
        let pos_off = wb.len() + 4; // 4-byte BIFF record header
        push_biff_record(&mut wb, 0x0085, &rec);
        bs_pos_offsets.push(pos_off);
    }

    // SST (`0x00FC`) if any text cells exist
    if !sst_strings.is_empty() {
        write_biff8_sst(&mut wb, &sst_strings, sst_total_refs);
    }

    // Globals EOF (`0x000A`)
    push_biff_record(&mut wb, 0x000A, &[]);

    // 2. Per-Worksheet substreams
    for (sheet_idx, (_, cells)) in sheets.iter().enumerate() {
        let sheet_start = wb.len() as u32;
        let off = bs_pos_offsets[sheet_idx];
        wb[off..off + 4].copy_from_slice(&sheet_start.to_le_bytes());

        let ids = (&custom_fmt_ids, &xf_map);
        wb.extend(build_fresh_biff8_worksheet(
            cells, 15, ids.0, ids.1, &sst_map,
        ));
    }

    wrap_ole2_cfb(&wb)
}

/// One 128-byte MS-CFB directory entry plus its raw payload bytes (if `otype == 2` stream).
struct Ole2DirEntry {
    raw_dir: [u8; 128],
    otype: u8,
    stream_data: Option<Vec<u8>>,
}

/// Parsed MS-CFB v3/v4 OLE2 container preserving the entire directory tree (arbitrary streams such
/// as `\x01CompObj`, summary properties, and embedded storages such as `_VBA_PROJECT_CUR` macros)
/// verbatim so modifying `Workbook` never strips unrelated streams or storages.
struct Ole2Container {
    entries: Vec<Ole2DirEntry>,
    workbook_dir_id: usize,
}

/// Re-pack an [`Ole2Container`] into a valid MS-CFB v3 OLE2 file after replacing its top-level
/// `Workbook` stream, preserving every other directory entry (name, red-black tree links, CLSID,
/// timestamps, state bits, nested storages, and arbitrary stream payloads) verbatim.
fn write_ole2_cfb_container(
    container: &Ole2Container,
    new_workbook: &[u8],
) -> Result<Vec<u8>, SessionError> {
    const SEC: usize = 512;
    const MINI_SEC: usize = 64;
    const MINI_CUTOFF: usize = 4096;
    const ENTRIES_PER_FAT: usize = SEC / 4; // 128
    const HEADER_DIFAT_SLOTS: usize = 109;
    const DIFAT_IDS_PER_SEC: usize = 127;
    const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
    const FREESECT: u32 = 0xFFFF_FFFF;
    const FATSECT: u32 = 0xFFFF_FFFD;
    const DIFSECT: u32 = 0xFFFF_FFFC;

    // Split streams into MiniStream (< 4096 bytes, excluding `Workbook` which always lives in
    // regular FAT sectors padded to >= 4096 bytes) vs regular FAT sectors.
    let mut mini_data: Vec<u8> = Vec::new();
    let mut mini_fat: Vec<u32> = Vec::new();
    // Per directory entry: None (unchanged), Some((start_sec_or_reg_idx, byte_len, is_mini))
    let mut entry_locs: Vec<Option<(u32, u32, bool)>> = vec![None; container.entries.len()];
    let mut reg_streams: Vec<&[u8]> = Vec::new();
    let mut reg_padded_lens: Vec<usize> = Vec::new();

    for (dir_id, entry) in container.entries.iter().enumerate() {
        if entry.otype != 2 {
            continue;
        }
        let data: &[u8] = if dir_id == container.workbook_dir_id {
            new_workbook
        } else {
            entry.stream_data.as_deref().unwrap_or(&[])
        };
        if dir_id == container.workbook_dir_id {
            let padded_len = data.len().max(MINI_CUTOFF);
            let sz = u32::try_from(padded_len)
                .map_err(|_| io_error(603, "BIFF8 .xls stream exceeds 4 GiB OLE2 limit"))?;
            let reg_idx = reg_streams.len() as u32;
            reg_streams.push(data);
            reg_padded_lens.push(padded_len);
            entry_locs[dir_id] = Some((reg_idx, sz, false));
        } else {
            let sz = u32::try_from(data.len())
                .map_err(|_| io_error(603, "OLE2 stream exceeds 4 GiB limit"))?;
            if data.is_empty() {
                entry_locs[dir_id] = Some((ENDOFCHAIN, 0, true));
            } else if data.len() < MINI_CUTOFF {
                let start_mini = mini_fat.len() as u32;
                let n_mini = data.len().div_ceil(MINI_SEC);
                for i in 0..n_mini {
                    mini_fat.push(if i + 1 < n_mini {
                        start_mini + i as u32 + 1
                    } else {
                        ENDOFCHAIN
                    });
                }
                mini_data.extend_from_slice(data);
                mini_data.resize(mini_fat.len() * MINI_SEC, 0);
                entry_locs[dir_id] = Some((start_mini, sz, true));
            } else {
                let reg_idx = reg_streams.len() as u32;
                reg_streams.push(data);
                reg_padded_lens.push(data.len());
                entry_locs[dir_id] = Some((reg_idx, sz, false));
            }
        }
    }

    let dir_sectors = container.entries.len().max(1).div_ceil(4);
    let reg_sectors: Vec<usize> = reg_padded_lens
        .iter()
        .map(|len| len.div_ceil(SEC))
        .collect();
    let total_reg_sectors: usize = reg_sectors.iter().sum();
    let mini_stream_sectors = mini_data.len().div_ceil(SEC);
    let minifat_sectors = if mini_fat.is_empty() {
        0
    } else {
        mini_fat.len().div_ceil(ENTRIES_PER_FAT)
    };

    let data_sectors = dir_sectors + total_reg_sectors + mini_stream_sectors + minifat_sectors;
    let mut n_fat = 1usize;
    let mut n_difat = 0usize;
    loop {
        let total = data_sectors + n_fat + n_difat;
        let need_fat = total.div_ceil(ENTRIES_PER_FAT);
        let need_difat = if need_fat > HEADER_DIFAT_SLOTS {
            (need_fat - HEADER_DIFAT_SLOTS).div_ceil(DIFAT_IDS_PER_SEC)
        } else {
            0
        };
        if need_fat == n_fat && need_difat == n_difat {
            break;
        }
        n_fat = need_fat;
        n_difat = need_difat;
    }

    let dir_start = 0u32;
    let mut next_sec = dir_sectors as u32;
    let mut reg_starts = Vec::with_capacity(reg_streams.len());
    for &cnt in &reg_sectors {
        reg_starts.push(next_sec);
        next_sec += cnt as u32;
    }
    let mini_stream_start = if mini_stream_sectors > 0 {
        let s = next_sec;
        next_sec += mini_stream_sectors as u32;
        s
    } else {
        ENDOFCHAIN
    };
    let minifat_start = if minifat_sectors > 0 {
        let s = next_sec;
        next_sec += minifat_sectors as u32;
        s
    } else {
        ENDOFCHAIN
    };
    let fat_start = next_sec;
    let difat_start = fat_start + n_fat as u32;
    let total_sectors = data_sectors + n_fat + n_difat;

    let mut out = vec![0u8; SEC * (1 + total_sectors)];
    let hdr = &mut out[0..SEC];
    hdr[0..8].copy_from_slice(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]);
    hdr[24..26].copy_from_slice(&0x003Eu16.to_le_bytes());
    hdr[26..28].copy_from_slice(&0x0003u16.to_le_bytes());
    hdr[28..30].copy_from_slice(&0xFFFEu16.to_le_bytes());
    hdr[30..32].copy_from_slice(&9u16.to_le_bytes());
    hdr[32..34].copy_from_slice(&6u16.to_le_bytes());
    hdr[44..48].copy_from_slice(&(n_fat as u32).to_le_bytes());
    hdr[48..52].copy_from_slice(&dir_start.to_le_bytes());
    hdr[56..60].copy_from_slice(&(MINI_CUTOFF as u32).to_le_bytes());
    hdr[60..64].copy_from_slice(&minifat_start.to_le_bytes());
    hdr[64..68].copy_from_slice(&(minifat_sectors as u32).to_le_bytes());
    let first_difat = if n_difat > 0 { difat_start } else { ENDOFCHAIN };
    hdr[68..72].copy_from_slice(&first_difat.to_le_bytes());
    hdr[72..76].copy_from_slice(&(n_difat as u32).to_le_bytes());
    for slot in 0..HEADER_DIFAT_SLOTS {
        let val = if slot < n_fat {
            fat_start + slot as u32
        } else {
            FREESECT
        };
        let off = 76 + slot * 4;
        hdr[off..off + 4].copy_from_slice(&val.to_le_bytes());
    }

    // Write every directory entry verbatim, updating only start_sec & 32-bit size for v3.
    let dir_off = SEC * (1 + dir_start as usize);
    let mini_data_len = u32::try_from(mini_data.len())
        .map_err(|_| io_error(603, "OLE2 mini stream exceeds 4 GiB limit"))?;
    for (dir_id, entry) in container.entries.iter().enumerate() {
        let mut raw = entry.raw_dir;
        if dir_id == 0 {
            raw[116..120].copy_from_slice(&mini_stream_start.to_le_bytes());
            raw[120..124].copy_from_slice(&mini_data_len.to_le_bytes());
            raw[124..128].fill(0);
        } else if let Some((loc, sz, is_mini)) = entry_locs[dir_id] {
            let start_sec = if is_mini {
                loc
            } else {
                reg_starts[loc as usize]
            };
            raw[116..120].copy_from_slice(&start_sec.to_le_bytes());
            raw[120..124].copy_from_slice(&sz.to_le_bytes());
            raw[124..128].fill(0);
        } else if entry.otype != 0 {
            raw[124..128].fill(0);
        }
        let dst_off = dir_off + dir_id * 128;
        out[dst_off..dst_off + 128].copy_from_slice(&raw);
    }

    // Write stream sectors
    for (idx, data) in reg_streams.iter().enumerate() {
        let off = SEC * (1 + reg_starts[idx] as usize);
        out[off..off + data.len()].copy_from_slice(data);
    }
    if mini_stream_sectors > 0 {
        let off = SEC * (1 + mini_stream_start as usize);
        out[off..off + mini_data.len()].copy_from_slice(&mini_data);
    }
    if minifat_sectors > 0 {
        let mut padded_mf = vec![FREESECT; minifat_sectors * ENTRIES_PER_FAT];
        padded_mf[..mini_fat.len()].copy_from_slice(&mini_fat);
        let off = SEC * (1 + minifat_start as usize);
        for (i, &v) in padded_mf.iter().enumerate() {
            out[off + i * 4..off + i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
    }

    // Write FAT
    let mut fat = vec![FREESECT; n_fat * ENTRIES_PER_FAT];
    let write_chain = |fat: &mut [u32], start: u32, count: usize| {
        for i in 0..count {
            let s = start as usize + i;
            fat[s] = if i + 1 < count {
                (s + 1) as u32
            } else {
                ENDOFCHAIN
            };
        }
    };
    write_chain(&mut fat, dir_start, dir_sectors);
    for (idx, &cnt) in reg_sectors.iter().enumerate() {
        write_chain(&mut fat, reg_starts[idx], cnt);
    }
    if mini_stream_sectors > 0 {
        write_chain(&mut fat, mini_stream_start, mini_stream_sectors);
    }
    if minifat_sectors > 0 {
        write_chain(&mut fat, minifat_start, minifat_sectors);
    }
    for i in 0..n_fat {
        fat[fat_start as usize + i] = FATSECT;
    }
    for i in 0..n_difat {
        fat[difat_start as usize + i] = DIFSECT;
    }
    let fat_off = SEC * (1 + fat_start as usize);
    for (i, &val) in fat.iter().enumerate() {
        out[fat_off + i * 4..fat_off + i * 4 + 4].copy_from_slice(&val.to_le_bytes());
    }
    for d in 0..n_difat {
        let sec_off = SEC * (1 + difat_start as usize + d);
        for slot in 0..DIFAT_IDS_PER_SEC {
            let fat_idx = HEADER_DIFAT_SLOTS + d * DIFAT_IDS_PER_SEC + slot;
            let val = if fat_idx < n_fat {
                fat_start + fat_idx as u32
            } else {
                FREESECT
            };
            out[sec_off + slot * 4..sec_off + slot * 4 + 4].copy_from_slice(&val.to_le_bytes());
        }
        let next_d = if d + 1 < n_difat {
            difat_start + (d + 1) as u32
        } else {
            ENDOFCHAIN
        };
        out[sec_off + DIFAT_IDS_PER_SEC * 4..sec_off + SEC].copy_from_slice(&next_d.to_le_bytes());
    }
    Ok(out)
}

/// Read an existing MS-CFB v3/v4 `.xls` container, loading every stream payload and preserving
/// the full directory tree (including `\x01CompObj`, document properties, and embedded storages
/// such as `_VBA_PROJECT_CUR`). Handles short last sectors cleanly by zero-padding to `sec_size`.
fn read_ole2_cfb_container(raw: &[u8]) -> Result<Ole2Container, String> {
    const OLE2_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    const ENDOFCHAIN: u32 = 0xFFFF_FFFE;
    const FREESECT: u32 = 0xFFFF_FFFF;
    const MAXREGSECT: u32 = 0xFFFF_FFFA;
    const NOSTREAM: u32 = 0xFFFF_FFFF;

    if raw.len() < 512 || !raw.starts_with(&OLE2_MAGIC) {
        return Err("not an OLE2 compound file".to_string());
    }
    let major = u16::from_le_bytes([raw[26], raw[27]]);
    let byte_order = u16::from_le_bytes([raw[28], raw[29]]);
    if byte_order != 0xFFFE || !matches!(major, 3 | 4) {
        return Err(format!("unsupported OLE2 CFB version {major}"));
    }
    let sec_shift = u16::from_le_bytes([raw[30], raw[31]]);
    let mini_shift = u16::from_le_bytes([raw[32], raw[33]]);
    if (major == 3 && sec_shift != 9) || (major == 4 && sec_shift != 12) || mini_shift != 6 {
        return Err("unexpected OLE2 sector shift".to_string());
    }
    let sec_size = 1usize << sec_shift;
    let mini_size = 1usize << mini_shift;
    if raw.len() < sec_size {
        return Err("truncated OLE2 header".to_string());
    }
    let read_u32 =
        |off: usize| -> u32 { u32::from_le_bytes(raw[off..off + 4].try_into().expect("4 bytes")) };
    let n_fat = read_u32(44) as usize;
    let first_dir = read_u32(48);
    let mini_cutoff = read_u32(56) as usize;
    let first_minifat = read_u32(60);
    let n_minifat = read_u32(64) as usize;
    let first_difat = read_u32(68);
    let n_difat = read_u32(72) as usize;

    let total_file_sectors = (raw.len() - sec_size).div_ceil(sec_size);
    let read_sec = |sec_id: u32| -> Result<std::borrow::Cow<'_, [u8]>, String> {
        let idx = sec_id as usize;
        let off = sec_size
            .checked_mul(idx.checked_add(1).ok_or("sector overflow")?)
            .ok_or("sector offset overflow")?;
        if let Some(full) = raw.get(off..off + sec_size) {
            Ok(std::borrow::Cow::Borrowed(full))
        } else if off < raw.len() {
            // Tolerate a short trailing sector (common in Excel-authored .xls files) by zero-padding.
            let mut padded = vec![0u8; sec_size];
            let avail = raw.len() - off;
            padded[..avail].copy_from_slice(&raw[off..]);
            Ok(std::borrow::Cow::Owned(padded))
        } else {
            Err(format!("sector {sec_id} out of bounds"))
        }
    };

    // Collect FAT sector IDs from header DIFAT (109 slots) + DIFAT chain.
    let mut fat_sec_ids = Vec::with_capacity(n_fat.min(total_file_sectors + 1));
    for slot in 0..109 {
        let id = read_u32(76 + slot * 4);
        if id != FREESECT && id != ENDOFCHAIN {
            fat_sec_ids.push(id);
        }
    }
    let mut cur_difat = first_difat;
    let mut difat_seen = 0usize;
    let difat_ids_per_sec = sec_size / 4 - 1;
    while cur_difat <= MAXREGSECT && difat_seen < n_difat {
        difat_seen += 1;
        if difat_seen > total_file_sectors + 1 {
            return Err("DIFAT chain cycle".to_string());
        }
        let s = read_sec(cur_difat)?;
        for slot in 0..difat_ids_per_sec {
            let id = u32::from_le_bytes(s[slot * 4..slot * 4 + 4].try_into().expect("4 bytes"));
            if id != FREESECT && id != ENDOFCHAIN {
                fat_sec_ids.push(id);
            }
        }
        cur_difat = u32::from_le_bytes(
            s[difat_ids_per_sec * 4..sec_size]
                .try_into()
                .expect("4 bytes"),
        );
    }
    fat_sec_ids.truncate(n_fat);
    if fat_sec_ids.len() != n_fat {
        return Err("missing OLE2 FAT sectors".to_string());
    }

    let entries_per_fat = sec_size / 4;
    let mut fat = Vec::with_capacity(n_fat * entries_per_fat);
    for &fid in &fat_sec_ids {
        let s = read_sec(fid)?;
        for chunk in s.chunks_exact(4) {
            fat.push(u32::from_le_bytes(chunk.try_into().expect("4 bytes")));
        }
    }

    let read_fat_chain = |start: u32, max_bytes: Option<usize>| -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut cur = start;
        let mut steps = 0usize;
        while cur <= MAXREGSECT {
            steps += 1;
            if steps > total_file_sectors + 1 {
                return Err("OLE2 FAT chain cycle".to_string());
            }
            out.extend_from_slice(&read_sec(cur)?);
            if let Some(limit) = max_bytes
                && out.len() >= limit
            {
                out.truncate(limit);
                return Ok(out);
            }
            cur = *fat
                .get(cur as usize)
                .ok_or_else(|| format!("FAT entry {cur} out of bounds"))?;
        }
        if let Some(limit) = max_bytes {
            if out.len() < limit {
                return Err("truncated OLE2 FAT stream".to_string());
            }
            out.truncate(limit);
        }
        Ok(out)
    };

    let dir_bytes = read_fat_chain(first_dir, None)?;
    if dir_bytes.len() < 128 {
        return Err("empty OLE2 directory".to_string());
    }

    let parse_dir_entry = |chunk: &[u8]| -> Result<(String, u8, u32, u64), String> {
        let nlen = u16::from_le_bytes([chunk[64], chunk[65]]) as usize;
        let otype = chunk[66];
        let start_sec = u32::from_le_bytes(chunk[116..120].try_into().expect("4 bytes"));
        let size = if major == 3 {
            u64::from(u32::from_le_bytes(
                chunk[120..124].try_into().expect("4 bytes"),
            ))
        } else {
            u64::from_le_bytes(chunk[120..128].try_into().expect("8 bytes"))
        };
        if otype == 0 {
            return Ok((String::new(), 0, start_sec, size));
        }
        let unit_bytes = nlen.min(64);
        let units: Vec<u16> = chunk[..unit_bytes]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let name = String::from_utf16(&units).map_err(|_| "invalid UTF-16 OLE2 directory name")?;
        Ok((name, otype, start_sec, size))
    };

    let (_, root_type, mini_stream_start, mini_stream_size) = parse_dir_entry(&dir_bytes[..128])?;
    if root_type != 5 {
        return Err("missing OLE2 Root Entry".to_string());
    }
    let root_child = u32::from_le_bytes(dir_bytes[76..80].try_into().expect("4 bytes"));

    // Lazily load MiniStream + MiniFAT only if a stream uses it.
    let mut mini_cache: Option<(Vec<u8>, Vec<u32>)> = None;
    let mut load_stream = |start: u32, size: u64| -> Result<Vec<u8>, String> {
        let sz = usize::try_from(size).map_err(|_| "OLE2 stream size overflow")?;
        if sz == 0 {
            return Ok(Vec::new());
        }
        if sz < mini_cutoff {
            let (mstream, mfat) = match &mini_cache {
                Some(c) => c,
                None => {
                    let ms_len =
                        usize::try_from(mini_stream_size).map_err(|_| "mini stream overflow")?;
                    let ms = read_fat_chain(mini_stream_start, Some(ms_len))?;
                    let mf_bytes = if n_minifat > 0 && first_minifat <= MAXREGSECT {
                        read_fat_chain(first_minifat, Some(n_minifat * sec_size))?
                    } else {
                        Vec::new()
                    };
                    let mf: Vec<u32> = mf_bytes
                        .chunks_exact(4)
                        .map(|c| u32::from_le_bytes(c.try_into().expect("4 bytes")))
                        .collect();
                    mini_cache = Some((ms, mf));
                    mini_cache.as_ref().expect("just populated")
                }
            };
            let mut out = Vec::with_capacity(sz);
            let mut cur = start;
            let max_mini = mstream.len() / mini_size;
            let mut steps = 0usize;
            while cur <= MAXREGSECT && out.len() < sz {
                steps += 1;
                if steps > max_mini + 1 {
                    return Err("OLE2 MiniFAT chain cycle".to_string());
                }
                let off = (cur as usize)
                    .checked_mul(mini_size)
                    .ok_or("mini sector overflow")?;
                let slice = mstream
                    .get(off..off + mini_size)
                    .ok_or_else(|| format!("mini sector {cur} out of bounds"))?;
                let take = (sz - out.len()).min(mini_size);
                out.extend_from_slice(&slice[..take]);
                cur = *mfat
                    .get(cur as usize)
                    .ok_or_else(|| format!("MiniFAT entry {cur} out of bounds"))?;
            }
            if out.len() < sz {
                return Err("truncated OLE2 mini stream".to_string());
            }
            Ok(out)
        } else {
            read_fat_chain(start, Some(sz))
        }
    };

    let n_entries = dir_bytes.len() / 128;
    // First walk the full MS-CFB directory tree from `Root Entry` so stale/deleted unreachable
    // directory slots never trigger spurious FAT/MiniFAT errors on Excel-authored workbooks.
    let mut reachable = vec![false; n_entries];
    if n_entries > 0 {
        reachable[0] = true;
        let mut walk = Vec::new();
        if root_child != NOSTREAM && (root_child as usize) < n_entries {
            walk.push(root_child as usize);
        }
        while let Some(id) = walk.pop() {
            if reachable[id] {
                continue;
            }
            reachable[id] = true;
            let chunk = &dir_bytes[id * 128..(id + 1) * 128];
            let otype = chunk[66];
            let left = u32::from_le_bytes(chunk[68..72].try_into().expect("4 bytes"));
            let right = u32::from_le_bytes(chunk[72..76].try_into().expect("4 bytes"));
            let child = u32::from_le_bytes(chunk[76..80].try_into().expect("4 bytes"));
            if left != NOSTREAM && (left as usize) < n_entries {
                walk.push(left as usize);
            }
            if right != NOSTREAM && (right as usize) < n_entries {
                walk.push(right as usize);
            }
            if otype == 1 && child != NOSTREAM && (child as usize) < n_entries {
                walk.push(child as usize);
            }
        }
    }

    let mut entries = Vec::with_capacity(n_entries);
    let mut names = Vec::with_capacity(n_entries);
    for (idx, chunk) in dir_bytes.chunks_exact(128).enumerate() {
        if !reachable[idx] {
            entries.push(Ole2DirEntry {
                raw_dir: [0u8; 128],
                otype: 0,
                stream_data: None,
            });
            names.push(String::new());
            continue;
        }
        let (name, otype, start_sec, size) = parse_dir_entry(chunk)?;
        if !matches!(otype, 0 | 1 | 2 | 5) {
            return Err(format!(
                "unsupported OLE2 directory object type {otype} at entry {idx}"
            ));
        }
        let stream_data = if otype == 2 {
            Some(load_stream(start_sec, size)?)
        } else {
            None
        };
        let mut raw_dir = [0u8; 128];
        raw_dir.copy_from_slice(chunk);
        entries.push(Ole2DirEntry {
            raw_dir,
            otype,
            stream_data,
        });
        names.push(name);
    }

    // Locate the top-level `Workbook` stream strictly among direct children of `Root Entry`
    // (avoiding any stream named `Workbook` inside an embedded OLE storage).
    let mut workbook_dir_id: Option<usize> = None;
    let mut stack = Vec::new();
    let mut visited = vec![false; n_entries];
    if root_child != NOSTREAM && (root_child as usize) < n_entries {
        stack.push(root_child as usize);
    }
    while let Some(id) = stack.pop() {
        if visited[id] {
            continue;
        }
        visited[id] = true;
        let raw_dir = &entries[id].raw_dir;
        let left = u32::from_le_bytes(raw_dir[68..72].try_into().expect("4 bytes"));
        let right = u32::from_le_bytes(raw_dir[72..76].try_into().expect("4 bytes"));
        if left != NOSTREAM && (left as usize) < n_entries {
            stack.push(left as usize);
        }
        if right != NOSTREAM && (right as usize) < n_entries {
            stack.push(right as usize);
        }
        if entries[id].otype == 2 && names[id].eq_ignore_ascii_case("Workbook") {
            if workbook_dir_id.is_some() {
                return Err("duplicate top-level Workbook stream in .xls".to_string());
            }
            workbook_dir_id = Some(id);
        }
    }
    let workbook_dir_id =
        workbook_dir_id.ok_or_else(|| "OLE2 .xls missing BIFF8 Workbook stream".to_string())?;
    Ok(Ole2Container {
        entries,
        workbook_dir_id,
    })
}

#[derive(Debug, Clone)]
struct BiffRec {
    offset: usize,
    opcode: u16,
    data: Vec<u8>,
}

fn parse_biff8_records(stream: &[u8]) -> Result<Vec<BiffRec>, String> {
    let mut recs = Vec::new();
    let mut pos = 0usize;
    while pos + 4 <= stream.len() {
        let opcode = u16::from_le_bytes([stream[pos], stream[pos + 1]]);
        let len = u16::from_le_bytes([stream[pos + 2], stream[pos + 3]]) as usize;
        if opcode == 0 && len == 0 && stream[pos..].iter().all(|&b| b == 0) {
            break; // zero-padded tail up to 4096 bytes
        }
        let end = pos + 4 + len;
        if end > stream.len() {
            return Err(format!(
                "truncated BIFF8 record 0x{opcode:04X} at offset {pos}"
            ));
        }
        recs.push(BiffRec {
            offset: pos,
            opcode,
            data: stream[pos + 4..end].to_vec(),
        });
        pos = end;
    }
    Ok(recs)
}

/// What the worksheets of a BIFF8 `.xls` workbook say about cells besides their values.
struct XlsLayout {
    stream: Vec<u8>,
    /// Name and position in the stream of each sheet.
    sheets: Vec<(String, usize)>,
    /// The default style, then one per XF record. Only the number formats are filled in.
    palette: Vec<Style>,
}

struct XlsSheetLayout {
    styles: SheetStyles,
    /// Bounds of the cells that hold a format but no value.
    blanks: Option<CellRect>,
    /// The last row with a ROW record.
    last_row: Option<u32>,
}

impl XlsSheetLayout {
    /// The used range of `import excel`, given the bounds of the values. Black-box Stata 19.5: blank
    /// cells count, and a ROW record moves the last row but never the first.
    fn used_range(&self, values: Option<CellRect>) -> Option<CellRect> {
        let (r0, c0, r1, c1) = union_cell_rect(values, self.blanks)?;
        Some((r0, c0, self.last_row.map_or(r1, |last| last.max(r1)), c1))
    }
}

/// Opcode and data of the records of a BIFF stream, up to one that is cut off.
fn biff_records(stream: &[u8]) -> impl Iterator<Item = (u16, &[u8])> {
    let mut rest = stream;
    std::iter::from_fn(move || {
        let (head, tail) = rest.split_first_chunk::<4>()?;
        let len = usize::from(le_u16(head, 2)?);
        let data = tail.get(..len)?;
        rest = &tail[len..];
        Some((le_u16(head, 0)?, data))
    })
}

fn le_u16(data: &[u8], at: usize) -> Option<u16> {
    let bytes = data.get(at..)?.first_chunk::<2>()?;
    Some(u16::from_le_bytes(*bytes))
}

impl XlsLayout {
    /// `None` for a workbook older than BIFF8 or one that this reader cannot follow.
    fn read(bytes: &[u8]) -> Option<Self> {
        let mut container = read_ole2_cfb_container(bytes).ok()?;
        let stream = container.entries[container.workbook_dir_id]
            .stream_data
            .take()?;
        let mut sheets = Vec::new();
        let mut xf_formats = Vec::new();
        let mut codes: HashMap<u16, String> = HashMap::new();
        for (idx, (opcode, data)) in biff_records(&stream).enumerate() {
            match opcode {
                0x0809 if idx == 0 && le_u16(data, 0)? == 0x0600 => {}
                _ if idx == 0 => return None,
                0x000A => break,
                0x0085 => {
                    let at = u32::from_le_bytes(*data.first_chunk()?) as usize;
                    sheets.push((decode_biff8_short_str(data.get(6..)?).ok()?, at));
                }
                0x00E0 => xf_formats.push(le_u16(data, 2)?),
                0x041E => {
                    let chars = usize::from(le_u16(data, 2)?);
                    let text = data.get(5..)?;
                    let code = if data[4] & 1 == 0 {
                        text.iter().take(chars).map(|&b| char::from(b)).collect()
                    } else {
                        let units = text.chunks_exact(2).take(chars);
                        let units: Vec<u16> = units.filter_map(|unit| le_u16(unit, 0)).collect();
                        String::from_utf16_lossy(&units)
                    };
                    codes.insert(le_u16(data, 0)?, code);
                }
                _ => {}
            }
        }
        let styles = xf_formats.iter().map(|id| {
            let mut format = NumberFormat::default();
            format.format_id = Some(u32::from(*id));
            if let Some(code) = codes.get(id) {
                format.format_code.clone_from(code);
            }
            let mut style = Style::default();
            style.number_format = Some(format);
            style
        });
        let palette = std::iter::once(Style::default()).chain(styles).collect();
        Some(Self {
            stream,
            sheets,
            palette,
        })
    }

    fn sheet(&self, name: &str) -> Option<XlsSheetLayout> {
        let (_, start) = self.sheets.iter().find(|(sheet, _)| sheet == name)?;
        let mut styled: Vec<((u32, u32), usize)> = Vec::new();
        let (mut bounds, mut blanks, mut last_row) = (None, None, None);
        let mut depth = 0usize;
        for (opcode, data) in biff_records(self.stream.get(*start..)?) {
            match opcode {
                0x0809 => depth += 1,
                0x000A if depth <= 1 => break,
                0x000A => depth -= 1,
                _ => {}
            }
            // Records inside an embedded chart are not the worksheet's.
            if depth != 1 {
                continue;
            }
            // The row, the first column, where the XF numbers start, how far apart they are, and
            // how many there are: MULRK and MULBLANK hold a row of cells.
            let (step, count) = match opcode {
                0x0208 => {
                    last_row = last_row.max(Some(u32::from(le_u16(data, 0)?)));
                    continue;
                }
                0x0006 | 0x0201 | 0x0203 | 0x027E => (0, 1),
                0x00BD => (6, data.len().saturating_sub(6) / 6),
                0x00BE => (2, data.len().saturating_sub(6) / 2),
                _ => continue,
            };
            let (row, first) = (u32::from(le_u16(data, 0)?), u32::from(le_u16(data, 2)?));
            for (col, k) in (first..).zip(0..count) {
                let at = Some((row, col, row, col));
                if matches!(opcode, 0x0201 | 0x00BE) {
                    blanks = union_cell_rect(blanks, at);
                    continue;
                }
                let style = usize::from(le_u16(data, 4 + k * step)?) + 1;
                if style < self.palette.len() {
                    styled.push(((row, col), style));
                    bounds = union_cell_rect(bounds, at);
                }
            }
        }
        // Of two records for one cell the last one counts.
        styled.reverse();
        styled.sort_by_key(|&(at, _)| at);
        styled.dedup_by_key(|&mut (at, _)| at);
        Some(XlsSheetLayout {
            styles: SheetStyles::Cells {
                styled,
                bounds,
                palette: self.palette.clone(),
            },
            blanks,
            last_row,
        })
    }
}

fn decode_biff8_short_str(data: &[u8]) -> Result<String, String> {
    if data.len() < 2 {
        return Err("truncated BIFF8 short string".to_string());
    }
    let cch = usize::from(data[0]);
    let is_utf16 = (data[1] & 1) != 0;
    let body = &data[2..];
    if is_utf16 {
        if body.len() < cch * 2 {
            return Err("truncated UTF-16 BIFF8 short string".to_string());
        }
        let units: Vec<u16> = body[..cch * 2]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        String::from_utf16(&units).map_err(|_| "invalid UTF-16 in BIFF8 short string".to_string())
    } else {
        if body.len() < cch {
            return Err("truncated Latin-1 BIFF8 short string".to_string());
        }
        Ok(body[..cch].iter().map(|&b| char::from(b)).collect())
    }
}

/// Parse an existing BIFF8 `SST` (`0x00FC`) plus any immediately following `CONTINUE` (`0x003C`)
/// records into exact [`BiffSstEntry`] values preserving rich-text runs and phonetic bytes.
fn parse_biff8_sst_records(chunks: &[&[u8]]) -> Result<(u32, Vec<BiffSstEntry>), String> {
    if chunks.is_empty() || chunks[0].len() < 8 {
        return Err("truncated BIFF8 SST header".to_string());
    }
    let total_refs = u32::from_le_bytes(chunks[0][0..4].try_into().expect("4 bytes"));
    let unique_count = u32::from_le_bytes(chunks[0][4..8].try_into().expect("4 bytes")) as usize;
    let mut rec_idx = 0usize;
    let mut off = 8usize;

    let read_exact_raw =
        |rec_idx: &mut usize, off: &mut usize, n: usize| -> Result<Vec<u8>, String> {
            let mut out = Vec::with_capacity(n);
            while out.len() < n {
                while *rec_idx < chunks.len() && *off >= chunks[*rec_idx].len() {
                    *rec_idx += 1;
                    *off = 0;
                }
                if *rec_idx >= chunks.len() {
                    return Err("truncated BIFF8 SST payload".to_string());
                }
                let avail = chunks[*rec_idx].len() - *off;
                let take = (n - out.len()).min(avail);
                out.extend_from_slice(&chunks[*rec_idx][*off..*off + take]);
                *off += take;
            }
            Ok(out)
        };

    let mut entries = Vec::with_capacity(unique_count.min(65_536));
    for _ in 0..unique_count {
        while rec_idx < chunks.len() && off >= chunks[rec_idx].len() {
            rec_idx += 1;
            off = 0;
        }
        let hdr = read_exact_raw(&mut rec_idx, &mut off, 3)?;
        let cch = usize::from(u16::from_le_bytes([hdr[0], hdr[1]]));
        let flags = hdr[2];
        let mut is_utf16 = (flags & 0x01) != 0;
        let has_ext = (flags & 0x04) != 0;
        let has_rich = (flags & 0x08) != 0;
        let c_run = if has_rich {
            let b = read_exact_raw(&mut rec_idx, &mut off, 2)?;
            usize::from(u16::from_le_bytes([b[0], b[1]]))
        } else {
            0
        };
        let cb_ext = if has_ext {
            let b = read_exact_raw(&mut rec_idx, &mut off, 4)?;
            u32::from_le_bytes(b.try_into().expect("4 bytes")) as usize
        } else {
            0
        };

        let mut units = Vec::with_capacity(cch);
        let mut all_latin1 = true;
        while units.len() < cch {
            if rec_idx >= chunks.len() {
                return Err("truncated BIFF8 SST string chars".to_string());
            }
            if off >= chunks[rec_idx].len() {
                rec_idx += 1;
                if rec_idx >= chunks.len() || chunks[rec_idx].is_empty() {
                    return Err("truncated BIFF8 SST CONTINUE encoding byte".to_string());
                }
                is_utf16 = (chunks[rec_idx][0] & 0x01) != 0;
                off = 1;
                continue;
            }
            let stride = if is_utf16 { 2 } else { 1 };
            let avail_chars = (chunks[rec_idx].len() - off) / stride;
            if avail_chars == 0 {
                return Err("misaligned UTF-16 char in BIFF8 SST".to_string());
            }
            let take = (cch - units.len()).min(avail_chars);
            if is_utf16 {
                for _ in 0..take {
                    let u = u16::from_le_bytes([chunks[rec_idx][off], chunks[rec_idx][off + 1]]);
                    if u > 0xFF {
                        all_latin1 = false;
                    }
                    units.push(u);
                    off += 2;
                }
            } else {
                for &b in &chunks[rec_idx][off..off + take] {
                    units.push(u16::from(b));
                }
                off += take;
            }
        }
        let rich_runs = if c_run > 0 {
            read_exact_raw(&mut rec_idx, &mut off, c_run * 4)?
        } else {
            Vec::new()
        };
        let ext_bytes = if cb_ext > 0 {
            read_exact_raw(&mut rec_idx, &mut off, cb_ext)?
        } else {
            Vec::new()
        };
        let plain_text = if rich_runs.is_empty() && ext_bytes.is_empty() {
            String::from_utf16(&units).ok()
        } else {
            None
        };
        entries.push(BiffSstEntry {
            units,
            all_latin1,
            rich_runs,
            ext_bytes,
            plain_text,
        });
    }
    Ok((total_refs, entries))
}

fn build_biff8_cell_xf(ifmt: u16) -> Vec<u8> {
    let mut xf = vec![0u8; 20];
    xf[2..4].copy_from_slice(&ifmt.to_le_bytes());
    xf[4..6].copy_from_slice(&0x0001u16.to_le_bytes()); // cell XF, parent style XF 0
    xf[6] = 0x20; // general alignment
    if ifmt != 0 {
        xf[9] = 0x04; // fAtrNum = 1
    }
    xf[18..20].copy_from_slice(&0x20C0u16.to_le_bytes());
    xf
}

#[allow(clippy::too_many_arguments)]
fn build_fresh_biff8_worksheet(
    cells: &SheetCells,
    default_xf: u16,
    custom_fmt_ids: &BTreeMap<String, u16>,
    xf_map: &BTreeMap<u16, u16>,
    sst_map: &BTreeMap<String, u32>,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(256 + cells.len() * 18);
    let mut sbof = [0u8; 16];
    sbof[0..2].copy_from_slice(&0x0600u16.to_le_bytes());
    sbof[2..4].copy_from_slice(&0x0010u16.to_le_bytes()); // Worksheet
    sbof[4..6].copy_from_slice(&0x0DBBu16.to_le_bytes());
    sbof[6..8].copy_from_slice(&0x07CCu16.to_le_bytes());
    sbof[12..16].copy_from_slice(&0x0000_0006u32.to_le_bytes());
    push_biff_record(&mut out, 0x0809, &sbof);

    let mut min_r = u32::MAX;
    let mut max_r = 0u32;
    let mut min_c = u16::MAX;
    let mut max_c = 0u16;
    let mut has_cells = false;
    for (&(r, c), cell) in cells {
        if matches!(cell, OutCell::Blank) {
            continue;
        }
        has_cells = true;
        min_r = min_r.min(r);
        max_r = max_r.max(r);
        min_c = min_c.min(c);
        max_c = max_c.max(c);
    }
    let mut dim = [0u8; 14];
    if has_cells {
        dim[0..4].copy_from_slice(&min_r.to_le_bytes());
        dim[4..8].copy_from_slice(&(max_r + 1).to_le_bytes());
        dim[8..10].copy_from_slice(&min_c.to_le_bytes());
        dim[10..12].copy_from_slice(&(max_c + 1).to_le_bytes());
    }
    push_biff_record(&mut out, 0x0200, &dim);

    for (&(row, col), cell) in cells {
        emit_biff8_outcell(
            &mut out,
            row as u16,
            col,
            cell,
            default_xf,
            None,
            custom_fmt_ids,
            xf_map,
            sst_map,
        );
    }
    push_biff_record(&mut out, 0x000A, &[]); // EOF
    out
}

/// The cell style for a number format.
fn biff8_xf(
    num_fmt: &NumFmt,
    custom_fmt_ids: &BTreeMap<String, u16>,
    xf_map: &BTreeMap<u16, u16>,
) -> Option<u16> {
    let ifmt = match num_fmt {
        NumFmt::Builtin(id) => u16::from(*id),
        NumFmt::Custom(code) => *custom_fmt_ids.get(code)?,
    };
    xf_map.get(&ifmt).copied()
}

#[allow(clippy::too_many_arguments)]
fn emit_biff8_outcell(
    out: &mut Vec<u8>,
    r16: u16,
    col: u16,
    cell: &OutCell,
    default_xf: u16,
    kept_xf: Option<u16>,
    custom_fmt_ids: &BTreeMap<String, u16>,
    xf_map: &BTreeMap<u16, u16>,
    sst_map: &BTreeMap<String, u32>,
) {
    // As in `.xlsx`: under `keepcellfmt`, only a date takes its own style over an old cell.
    let keeps = kept_xf.filter(|_| !matches!(cell.num_fmt(), Some(NumFmt::Builtin(14 | 22))));
    let own = cell.num_fmt().filter(|_| keeps.is_none());
    let own = own.and_then(|nf| biff8_xf(nf, custom_fmt_ids, xf_map));
    let default_xf = keeps.unwrap_or(default_xf);
    let xf_idx = own.unwrap_or(default_xf);
    match cell.bare() {
        OutCell::Number { value, .. } => {
            let mut rec = [0u8; 14];
            rec[0..2].copy_from_slice(&r16.to_le_bytes());
            rec[2..4].copy_from_slice(&col.to_le_bytes());
            rec[4..6].copy_from_slice(&xf_idx.to_le_bytes());
            rec[6..14].copy_from_slice(&value.to_le_bytes());
            push_biff_record(out, 0x0203, &rec); // NUMBER
        }
        OutCell::Text(s) => {
            let isst = sst_map[s];
            let mut rec = [0u8; 10];
            rec[0..2].copy_from_slice(&r16.to_le_bytes());
            rec[2..4].copy_from_slice(&col.to_le_bytes());
            rec[4..6].copy_from_slice(&xf_idx.to_le_bytes());
            rec[6..10].copy_from_slice(&isst.to_le_bytes());
            push_biff_record(out, 0x00FD, &rec); // LABELSST
        }
        OutCell::Empty | OutCell::Style(_) => {
            let mut rec = [0u8; 6];
            rec[0..2].copy_from_slice(&r16.to_le_bytes());
            rec[2..4].copy_from_slice(&col.to_le_bytes());
            rec[4..6].copy_from_slice(&xf_idx.to_le_bytes());
            push_biff_record(out, 0x0201, &rec); // BLANK
        }
        OutCell::Blank | OutCell::Formula(_) | OutCell::Styled(..) => {}
    }
}

/// Surgically patch an existing BIFF8 worksheet substream for either `modify` (`!clear_all_cells`)
/// or `sheetreplace` (`clear_all_cells`):
/// - Tracks BIFF8 `BOF`..`EOF` nesting depth so records inside embedded charts or nested substreams
///   (`depth > 1`) are NEVER inspected, stripped, or used as cell insertion anchors.
/// - Preserves sheet layout (`COLINFO`, `WINDOW2`, `PANE`, `MERGECELLS`, `HLINK`, `DVAL`/`DV`,
///   `MSODRAWING`/charts, print setup) verbatim for both `sheetmodify` and `sheetreplace`.
/// - In `modify` mode, expands `MULRK`/`MULBLANK` around overwritten cells and fails closed
///   (`r(603)`) if an overwrite targets a cell inside a depth-1 `SHRFMLA`/`ARRAY`/`TABLE` range.
#[allow(clippy::too_many_arguments)]
fn patch_biff8_worksheet_substream(
    sheet_recs: &[BiffRec],
    new_cells: &SheetCells,
    default_xf: u16,
    custom_fmt_ids: &BTreeMap<String, u16>,
    xf_map: &BTreeMap<u16, u16>,
    sst_map: &BTreeMap<String, u32>,
    clear_all_cells: bool,
    keep_styles: KeepStyles,
    path: &Path,
) -> Result<Vec<u8>, SessionError> {
    // 1. In modify mode, refuse overwrites overlapping depth-1 SHRFMLA (0x04BC), ARRAY (0x0221),
    // or TABLE (0x0236). In sheetreplace mode, all depth-1 cells & formulas are cleared cleanly.
    if !clear_all_cells {
        let mut depth = 0usize;
        for rec in sheet_recs {
            let rec_depth = if rec.opcode == 0x0809 {
                depth += 1;
                depth
            } else if rec.opcode == 0x000A {
                let d = depth;
                depth = depth.saturating_sub(1);
                d
            } else {
                depth
            };
            if rec_depth == 1
                && matches!(rec.opcode, 0x04BC | 0x0221 | 0x0236)
                && rec.data.len() >= 6
            {
                let r0 = u32::from(u16::from_le_bytes([rec.data[0], rec.data[1]]));
                let r1 = u32::from(u16::from_le_bytes([rec.data[2], rec.data[3]]));
                let c0 = u16::from(rec.data[4]);
                let c1 = u16::from(rec.data[5]);
                for &(r, c) in new_cells.keys() {
                    if (r0..=r1).contains(&r) && (c0..=c1).contains(&c) {
                        return Err(unsafe_to_modify(
                            path,
                            "write overlaps a shared, array, or data-table formula in .xls",
                        ));
                    }
                }
            }
        }
    }

    let mut min_r = u32::MAX;
    let mut max_r = 0u32;
    let mut min_c = u16::MAX;
    let mut max_c = 0u16;
    let mut has_cells = false;
    let mut record_coord = |r: u32, c: u16| {
        has_cells = true;
        min_r = min_r.min(r);
        max_r = max_r.max(r);
        min_c = min_c.min(c);
        max_c = max_c.max(c);
    };

    let mut existing_xfs: BTreeMap<(u32, u16), u16> = BTreeMap::new();
    // A cell that only gets a format keeps its record, with another style.
    let mut styled = BTreeSet::new();
    let mut restyle = |place: (u32, u16), record: &mut [u8]| {
        if let Some(OutCell::Style(num_fmt)) = new_cells.get(&place) {
            styled.insert(place);
            let xf = num_fmt
                .as_ref()
                .and_then(|nf| biff8_xf(nf, custom_fmt_ids, xf_map));
            if let Some(xf) = xf {
                record[4..6].copy_from_slice(&xf.to_le_bytes());
            }
        }
    };
    let is_written =
        |place| matches!(new_cells.get(&place), Some(cell) if !matches!(cell, OutCell::Style(_)));
    // Each kept record carries its BIFF8 nesting depth (`1` = worksheet, `>= 2` = embedded chart).
    let mut kept: Vec<(usize, u16, Vec<u8>)> =
        Vec::with_capacity(sheet_recs.len() + new_cells.len());
    let mut skip_next_string = false;
    let mut depth = 0usize;

    for rec in sheet_recs {
        let rec_depth = if rec.opcode == 0x0809 {
            depth += 1;
            depth
        } else if rec.opcode == 0x000A {
            let d = depth;
            depth = depth.saturating_sub(1);
            d
        } else {
            depth
        };

        // Nested substreams (e.g. embedded charts) are ALWAYS preserved verbatim without touching
        // any of their records (they reuse opcodes like NUMBER, DIMENSIONS, WINDOW2, EOF).
        if rec_depth != 1 {
            kept.push((rec_depth, rec.opcode, rec.data.clone()));
            continue;
        }

        // Drop optional depth-1 INDEX (0x020B) and DBCELL (0x00D7) whose stream offsets change.
        if matches!(rec.opcode, 0x020B | 0x00D7) {
            continue;
        }
        if skip_next_string {
            skip_next_string = false;
            if rec.opcode == 0x0207 {
                continue; // drop cached STRING of overwritten FORMULA
            }
        }

        if clear_all_cells {
            // `sheetreplace`: drop all depth-1 cell, formula, `ROW` (0x0208), and `MERGECELLS`
            // (0x00E5) records so Stata's `import excel` reads the exact new row count and headers
            // (never stale empty rows or old merged title spans), while keeping `COLINFO`,
            // `HLINK`, `DVAL`/`DV`, `WINDOW2`, `PANE`, `MSODRAWING`, and embedded charts intact.
            if matches!(
                rec.opcode,
                0x0203
                    | 0x027E
                    | 0x00FD
                    | 0x0204
                    | 0x0205
                    | 0x0201
                    | 0x00D6
                    | 0x0006
                    | 0x0207
                    | 0x00BD
                    | 0x00BE
                    | 0x04BC
                    | 0x0221
                    | 0x0236
                    | 0x0208
                    | 0x00E5
            ) {
                continue;
            }
            kept.push((1, rec.opcode, rec.data.clone()));
            continue;
        }

        match rec.opcode {
            0x0203 | 0x027E | 0x00FD | 0x0204 | 0x0205 | 0x0201 | 0x00D6 | 0x0006
                if rec.data.len() >= 6 =>
            {
                let r = u32::from(u16::from_le_bytes([rec.data[0], rec.data[1]]));
                let c = u16::from_le_bytes([rec.data[2], rec.data[3]]);
                let ixfe = u16::from_le_bytes([rec.data[4], rec.data[5]]);
                if is_written((r, c)) {
                    existing_xfs.insert((r, c), ixfe);
                    if rec.opcode == 0x0006 {
                        skip_next_string = true;
                    }
                    continue;
                }
                record_coord(r, c);
                let mut data = rec.data.clone();
                restyle((r, c), &mut data);
                kept.push((1, rec.opcode, data));
            }
            0x00BD if rec.data.len() >= 12 => {
                // MULRK: rw(2), colFirst(2), rgrkrec(6*nc), colLast(2)
                let r = u32::from(u16::from_le_bytes([rec.data[0], rec.data[1]]));
                let c0 = u16::from_le_bytes([rec.data[2], rec.data[3]]);
                let c1 = u16::from_le_bytes([
                    rec.data[rec.data.len() - 2],
                    rec.data[rec.data.len() - 1],
                ]);
                let nc = usize::from(c1.saturating_sub(c0)) + 1;
                if c1 >= c0 && rec.data.len() == 6 + nc * 6 {
                    let any_hit = (c0..=c1).any(|c| new_cells.contains_key(&(r, c)));
                    if !any_hit {
                        record_coord(r, c0);
                        record_coord(r, c1);
                        kept.push((1, rec.opcode, rec.data.clone()));
                    } else {
                        for (k, c) in (c0..=c1).enumerate() {
                            let off = 4 + k * 6;
                            let ixfe = u16::from_le_bytes([rec.data[off], rec.data[off + 1]]);
                            if is_written((r, c)) {
                                existing_xfs.insert((r, c), ixfe);
                            } else {
                                record_coord(r, c);
                                let mut rk = vec![0u8; 10];
                                rk[0..2].copy_from_slice(&(r as u16).to_le_bytes());
                                rk[2..4].copy_from_slice(&c.to_le_bytes());
                                rk[4..10].copy_from_slice(&rec.data[off..off + 6]);
                                restyle((r, c), &mut rk);
                                kept.push((1, 0x027E, rk));
                            }
                        }
                    }
                } else {
                    kept.push((1, rec.opcode, rec.data.clone()));
                }
            }
            0x00BE if rec.data.len() >= 8 => {
                // MULBLANK: rw(2), colFirst(2), rgixfe(2*nc), colLast(2)
                let r = u32::from(u16::from_le_bytes([rec.data[0], rec.data[1]]));
                let c0 = u16::from_le_bytes([rec.data[2], rec.data[3]]);
                let c1 = u16::from_le_bytes([
                    rec.data[rec.data.len() - 2],
                    rec.data[rec.data.len() - 1],
                ]);
                let nc = usize::from(c1.saturating_sub(c0)) + 1;
                if c1 >= c0 && rec.data.len() == 6 + nc * 2 {
                    let any_hit = (c0..=c1).any(|c| new_cells.contains_key(&(r, c)));
                    if !any_hit {
                        record_coord(r, c0);
                        record_coord(r, c1);
                        kept.push((1, rec.opcode, rec.data.clone()));
                    } else {
                        for (k, c) in (c0..=c1).enumerate() {
                            let off = 4 + k * 2;
                            let ixfe = u16::from_le_bytes([rec.data[off], rec.data[off + 1]]);
                            if is_written((r, c)) {
                                existing_xfs.insert((r, c), ixfe);
                            } else {
                                record_coord(r, c);
                                let mut blk = vec![0u8; 6];
                                blk[0..2].copy_from_slice(&(r as u16).to_le_bytes());
                                blk[2..4].copy_from_slice(&c.to_le_bytes());
                                blk[4..6].copy_from_slice(&rec.data[off..off + 2]);
                                restyle((r, c), &mut blk);
                                kept.push((1, 0x0201, blk));
                            }
                        }
                    }
                } else {
                    kept.push((1, rec.opcode, rec.data.clone()));
                }
            }
            _ => {
                kept.push((1, rec.opcode, rec.data.clone()));
            }
        }
    }

    for (&(r, c), cell) in new_cells {
        if !matches!(cell, OutCell::Blank) {
            record_coord(r, c);
        }
    }

    // Update the worksheet's own depth-1 DIMENSIONS (0x0200) record (never a chart's DIMENSIONS).
    let mut dims_idx: Option<usize> = None;
    for (idx, (d, op, data)) in kept.iter_mut().enumerate() {
        if *d == 1 && *op == 0x0200 && data.len() >= 14 {
            if has_cells {
                data[0..4].copy_from_slice(&min_r.to_le_bytes());
                data[4..8].copy_from_slice(&(max_r + 1).to_le_bytes());
                data[8..10].copy_from_slice(&min_c.to_le_bytes());
                data[10..12].copy_from_slice(&(max_c + 1).to_le_bytes());
            } else {
                data[0..12].fill(0);
            }
            dims_idx = Some(idx);
            break;
        }
    }

    // Insert new cell records strictly inside the depth-1 worksheet cell table (after DIMENSIONS,
    // before MSODRAWING / nested chart BOF / WINDOW2 / MERGECELLS / SELECTION / HLINK / DVAL /
    // worksheet EOF), never inside a nested chart's BOF..EOF block!
    let search_from = dims_idx.map_or(1, |i| i + 1).min(kept.len());
    let insert_at = kept[search_from..]
        .iter()
        .position(|(d, op, _)| {
            *d > 1
                || (*d == 1
                    && matches!(
                        op,
                        0x00EC | 0x023E | 0x00E5 | 0x001D | 0x01B8 | 0x01B2 | 0x000A
                    ))
        })
        .map_or(kept.len(), |rel| search_from + rel);

    let mut out = Vec::with_capacity(sheet_recs.len() * 16 + new_cells.len() * 18);
    for (_, op, data) in &kept[..insert_at] {
        push_biff_record(&mut out, *op, data);
    }
    for (&(row, col), cell) in new_cells {
        if styled.contains(&(row, col)) {
            continue;
        }
        let kept_xf = existing_xfs.get(&(row, col)).copied();
        let keeps = keep_styles != KeepStyles::No || matches!(cell.bare(), OutCell::Text(_));
        let cell_default_xf = kept_xf.filter(|_| keeps).unwrap_or(default_xf);
        emit_biff8_outcell(
            &mut out,
            row as u16,
            col,
            cell,
            cell_default_xf,
            kept_xf.filter(|_| keep_styles == KeepStyles::KeepCellFmt),
            custom_fmt_ids,
            xf_map,
            sst_map,
        );
    }
    for (_, op, data) in &kept[insert_at..] {
        push_biff_record(&mut out, *op, data);
    }
    Ok(out)
}

/// Surgically modify, replace, or append `sheet_name` inside an existing BIFF8 `.xls` workbook:
/// - Preserves the full OLE2 MS-CFB directory tree (all streams such as `\x01CompObj` and
///   document properties, and all embedded storages such as `_VBA_PROJECT_CUR` macros).
/// - Matches sheet names case-insensitively (preserving existing sheet name casing and visibility).
/// - Copies untouched worksheets' BIFF8 substreams verbatim (preserving formulas, merged cells,
///   number formats, bold/font styling, column widths, hidden sheet flags, and embedded charts).
/// - Preserves target sheet layout (`COLINFO`, charts, `MERGECELLS`, `HLINK`, `DVAL`, `WINDOW2`)
///   on both `sheetmodify` and `sheetreplace`.
/// - Fails closed (`r(603)`) on encrypted (`FILEPASS`), non-BIFF8, chart-sheet target, or
///   shared/array-formula-overlapping workbooks before modifying the file.
fn modify_existing_biff8_xls(
    session: &StataSession,
    path: &Path,
    sheet_name: &str,
    new_cells: &SheetCells,
    replace_sheet: bool,
    keep_styles: KeepStyles,
) -> Result<Vec<u8>, SessionError> {
    const MAX_XLS_ROWS: u32 = 65_536;
    const MAX_XLS_COLS: u16 = 256;
    validate_sheet_name(sheet_name)?;
    for (&(row, col), cell) in new_cells {
        if row >= MAX_XLS_ROWS || col >= MAX_XLS_COLS {
            return Err(io_error(
                603,
                format!(
                    "Excel .xls format supports at most {MAX_XLS_ROWS} rows and {MAX_XLS_COLS} columns"
                ),
            ));
        }
        if matches!(cell.bare(), OutCell::Formula(_)) {
            return Err(SessionError::not_implemented(
                "putexcel formula() to legacy .xls is not implemented",
            ));
        }
    }

    let raw = session.fs_read_bytes(path).map_err(|e| {
        io_error(
            603,
            format!("file {} could not be read: {e}", path.display()),
        )
    })?;
    let container = read_ole2_cfb_container(&raw).map_err(|why| unsafe_to_modify(path, why))?;
    let wb_stream = container.entries[container.workbook_dir_id]
        .stream_data
        .as_deref()
        .ok_or_else(|| unsafe_to_modify(path, "empty OLE2 Workbook stream"))?;
    let recs = parse_biff8_records(wb_stream).map_err(|why| unsafe_to_modify(path, why))?;

    // Validate Workbook Globals BOF (BIFF8, dt = 0x0005) and find its EOF.
    let first = recs
        .first()
        .ok_or_else(|| unsafe_to_modify(path, "empty BIFF8 Workbook stream"))?;
    if first.opcode != 0x0809
        || first.data.len() < 4
        || u16::from_le_bytes([first.data[0], first.data[1]]) != 0x0600
        || u16::from_le_bytes([first.data[2], first.data[3]]) != 0x0005
    {
        return Err(unsafe_to_modify(
            path,
            "file is not a BIFF8 Workbook globals stream",
        ));
    }
    let globals_eof_idx = recs
        .iter()
        .position(|r| r.opcode == 0x000A)
        .ok_or_else(|| unsafe_to_modify(path, "BIFF8 Workbook globals missing EOF"))?;
    let globals = &recs[..=globals_eof_idx];

    if globals.iter().any(|r| r.opcode == 0x002F) {
        return Err(unsafe_to_modify(path, "encrypted .xls workbook (FILEPASS)"));
    }

    // Parse BOUNDSHEET (0x0085) records and map each to its exact worksheet substream.
    struct BoundSheetInfo {
        global_idx: usize,
        lb_ply_pos: usize,
        grbit: u16,
        name: String,
    }
    let mut boundsheets: Vec<BoundSheetInfo> = Vec::new();
    for (gi, rec) in globals.iter().enumerate() {
        if rec.opcode == 0x0085 {
            if rec.data.len() < 8 {
                return Err(unsafe_to_modify(path, "truncated BOUNDSHEET record"));
            }
            let lb_ply_pos =
                u32::from_le_bytes(rec.data[0..4].try_into().expect("4 bytes")) as usize;
            let grbit = u16::from_le_bytes([rec.data[4], rec.data[5]]);
            let name = decode_biff8_short_str(&rec.data[6..])
                .map_err(|why| unsafe_to_modify(path, why))?;
            boundsheets.push(BoundSheetInfo {
                global_idx: gi,
                lb_ply_pos,
                grbit,
                name,
            });
        }
    }
    if boundsheets.is_empty() {
        return Err(unsafe_to_modify(path, "BIFF8 workbook has no sheets"));
    }

    // Extract each sheet's exact substream (respecting nested BOF..EOF e.g. embedded charts).
    let offset_to_idx: BTreeMap<usize, usize> = recs
        .iter()
        .enumerate()
        .map(|(idx, r)| (r.offset, idx))
        .collect();
    let mut sheet_substreams: Vec<&[BiffRec]> = Vec::with_capacity(boundsheets.len());
    for bs in &boundsheets {
        let Some(&start_idx) = offset_to_idx.get(&bs.lb_ply_pos) else {
            return Err(unsafe_to_modify(
                path,
                format!("BOUNDSHEET {:?} offset out of range", bs.name),
            ));
        };
        if recs[start_idx].opcode != 0x0809 {
            return Err(unsafe_to_modify(
                path,
                format!("sheet {:?} does not start with BOF", bs.name),
            ));
        }
        let mut depth = 0usize;
        let mut end_idx = None;
        for (k, rec) in recs.iter().enumerate().skip(start_idx) {
            if rec.opcode == 0x0809 {
                depth += 1;
            } else if rec.opcode == 0x000A {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    end_idx = Some(k);
                    break;
                }
            }
        }
        let Some(end) = end_idx else {
            return Err(unsafe_to_modify(
                path,
                format!("sheet {:?} missing matching EOF", bs.name),
            ));
        };
        sheet_substreams.push(&recs[start_idx..=end]);
    }

    // Match target sheet case-insensitively (matching Excel and Stata 19.5).
    let wanted_lower = sheet_name.to_lowercase();
    let target_bs_idx = boundsheets
        .iter()
        .position(|bs| bs.name.to_lowercase() == wanted_lower);
    if let Some(ti) = target_bs_idx {
        let sheet_type = (boundsheets[ti].grbit >> 8) & 0xFF;
        if sheet_type != 0x00 {
            return Err(unsafe_to_modify(
                path,
                format!("sheet {sheet_name:?} is not a worksheet"),
            ));
        }
    }

    // Parse existing SST + CONTINUE records (keeping existing indices 0..N untouched).
    let mut sst_span: Option<(usize, usize)> = None;
    let mut sst_total_refs: u32 = 0;
    let mut sst_entries: Vec<BiffSstEntry> = Vec::new();
    let mut sst_plain_map: BTreeMap<String, u32> = BTreeMap::new();
    if let Some(sst_start) = globals.iter().position(|r| r.opcode == 0x00FC) {
        let mut sst_end = sst_start + 1;
        while sst_end < globals.len() && globals[sst_end].opcode == 0x003C {
            sst_end += 1;
        }
        let chunks: Vec<&[u8]> = globals[sst_start..sst_end]
            .iter()
            .map(|r| r.data.as_slice())
            .collect();
        let (tot, entries) =
            parse_biff8_sst_records(&chunks).map_err(|why| unsafe_to_modify(path, why))?;
        sst_total_refs = tot;
        for (idx, e) in entries.iter().enumerate() {
            if let Some(ref text) = e.plain_text {
                sst_plain_map.entry(text.clone()).or_insert(idx as u32);
            }
        }
        sst_entries = entries;
        sst_span = Some((sst_start, sst_end));
    }

    // Append new strings needed by `new_cells` without shifting any existing SST index.
    for cell in new_cells.values() {
        if let OutCell::Text(s) = cell.bare() {
            sst_total_refs = sst_total_refs.saturating_add(1);
            if !sst_plain_map.contains_key(s) {
                let idx = sst_entries.len() as u32;
                sst_plain_map.insert(s.clone(), idx);
                sst_entries.push(BiffSstEntry::from_plain(s));
            }
        }
    }

    // Inspect existing FORMAT & XF tables so we ONLY append new entries without shifting any
    // existing XF index referenced by untouched sheets or untouched cells!
    let mut max_custom_ifmt: u16 = 163;
    let mut existing_xf_count: u16 = 0;
    let mut last_format_idx: Option<usize> = None;
    let mut first_xf_idx: Option<usize> = None;
    let mut last_xf_idx: Option<usize> = None;
    for (gi, rec) in globals.iter().enumerate() {
        if rec.opcode == 0x041E && rec.data.len() >= 2 {
            let id = u16::from_le_bytes([rec.data[0], rec.data[1]]);
            max_custom_ifmt = max_custom_ifmt.max(id);
            last_format_idx = Some(gi);
        } else if rec.opcode == 0x00E0 {
            if first_xf_idx.is_none() {
                first_xf_idx = Some(gi);
            }
            last_xf_idx = Some(gi);
            existing_xf_count = existing_xf_count
                .checked_add(1)
                .ok_or_else(|| unsafe_to_modify(path, "too many XF records in .xls"))?;
        }
    }

    // Append a fresh default General cell XF at `existing_xf_count` (never assuming XF 15 is
    // unstyled in an arbitrary template), followed by any new custom FORMAT + cell XF records.
    let default_xf = existing_xf_count;
    let mut new_custom_fmts: Vec<(u16, String)> = Vec::new();
    let mut custom_fmt_ids: BTreeMap<String, u16> = BTreeMap::new();
    let mut new_xf_ifmts: Vec<u16> = vec![0]; // `default_xf` itself
    let mut xf_map: BTreeMap<u16, u16> = BTreeMap::from([(0, default_xf)]);
    for cell in new_cells.values() {
        if let Some(nf) = cell.num_fmt() {
            let ifmt = match nf {
                NumFmt::Builtin(id) => u16::from(*id),
                NumFmt::Custom(code) => {
                    if let Some(&id) = custom_fmt_ids.get(code) {
                        id
                    } else {
                        let id = max_custom_ifmt
                            .checked_add(1 + new_custom_fmts.len() as u16)
                            .ok_or_else(|| unsafe_to_modify(path, "FORMAT table overflow"))?;
                        custom_fmt_ids.insert(code.clone(), id);
                        new_custom_fmts.push((id, code.clone()));
                        id
                    }
                }
            };
            if let Entry::Vacant(free) = xf_map.entry(ifmt) {
                let xf_idx = existing_xf_count
                    .checked_add(new_xf_ifmts.len() as u16)
                    .ok_or_else(|| unsafe_to_modify(path, "XF table overflow"))?;
                free.insert(xf_idx);
                new_xf_ifmts.push(ifmt);
            }
        }
    }

    // Build final sheet substreams in exact BOUNDSHEET order.
    let mut final_sheets: Vec<Vec<u8>> = Vec::with_capacity(boundsheets.len() + 1);
    for (si, sub) in sheet_substreams.iter().enumerate() {
        if target_bs_idx == Some(si) {
            // Both `sheetreplace` and `sheetmodify` patch the target worksheet in place so column
            // widths (`COLINFO`), embedded charts, `MERGECELLS`, `HLINK`, `DVAL`/`DV`, and
            // `WINDOW2`/`PANE` survive cleanly (matching Stata 19.5).
            final_sheets.push(patch_biff8_worksheet_substream(
                sub,
                new_cells,
                default_xf,
                &custom_fmt_ids,
                &xf_map,
                &sst_plain_map,
                replace_sheet,
                keep_styles,
                path,
            )?);
        } else {
            // Untouched worksheet: copy EVERY record verbatim except optional depth-1 INDEX/DBCELL.
            let mut copy = Vec::new();
            let mut depth = 0usize;
            for rec in *sub {
                let rec_depth = if rec.opcode == 0x0809 {
                    depth += 1;
                    depth
                } else if rec.opcode == 0x000A {
                    let d = depth;
                    depth = depth.saturating_sub(1);
                    d
                } else {
                    depth
                };
                if rec_depth == 1 && matches!(rec.opcode, 0x020B | 0x00D7) {
                    continue;
                }
                push_biff_record(&mut copy, rec.opcode, &rec.data);
            }
            final_sheets.push(copy);
        }
    }
    let appending_new_sheet = target_bs_idx.is_none();
    if appending_new_sheet {
        final_sheets.push(build_fresh_biff8_worksheet(
            new_cells,
            default_xf,
            &custom_fmt_ids,
            &xf_map,
            &sst_plain_map,
        ));
    }

    // Re-emit Workbook Globals preserving all existing records verbatim while inserting new
    // FORMATs, new XFs, optional new BOUNDSHEET, and updated SST (dropping stale EXTSST).
    let last_bs_global_idx = boundsheets.last().map(|b| b.global_idx);
    let mut wb_out = Vec::with_capacity(wb_stream.len() + 4096);
    let mut bs_pos_offsets: Vec<usize> = Vec::with_capacity(final_sheets.len());
    let mut emitted_fmts = new_custom_fmts.is_empty();
    let mut emitted_xfs = false;
    let mut emitted_sst = sst_entries.is_empty();

    let emit_new_fmts = |out: &mut Vec<u8>| {
        for (id, code) in &new_custom_fmts {
            let mut rec = Vec::with_capacity(8 + code.len() * 2);
            rec.extend_from_slice(&id.to_le_bytes());
            rec.extend_from_slice(&encode_biff8_long_str(code));
            push_biff_record(out, 0x041E, &rec);
        }
    };
    let emit_new_xfs = |out: &mut Vec<u8>| {
        for &ifmt in &new_xf_ifmts {
            push_biff_record(out, 0x00E0, &build_biff8_cell_xf(ifmt));
        }
    };

    for (gi, rec) in globals.iter().enumerate() {
        // Drop stale EXTSST (0x00FF) and old SST+CONTINUE span (re-emitted below).
        if rec.opcode == 0x00FF {
            continue;
        }
        if let Some((s, e)) = sst_span
            && (s..e).contains(&gi)
        {
            if gi == s && !emitted_sst {
                write_biff8_sst_entries(&mut wb_out, &sst_entries, sst_total_refs);
                emitted_sst = true;
            }
            continue;
        }
        // If there were no existing FORMAT records, insert new custom FORMATs right before XF.
        if !emitted_fmts && first_xf_idx == Some(gi) {
            emit_new_fmts(&mut wb_out);
            emitted_fmts = true;
        }
        if rec.opcode == 0x000A {
            // Ensure new FORMATs / XFs / SST are emitted before Globals EOF even if absent before.
            if !emitted_fmts {
                emit_new_fmts(&mut wb_out);
                emitted_fmts = true;
            }
            if !emitted_xfs {
                emit_new_xfs(&mut wb_out);
                emitted_xfs = true;
            }
            if !emitted_sst {
                write_biff8_sst_entries(&mut wb_out, &sst_entries, sst_total_refs);
                emitted_sst = true;
            }
            push_biff_record(&mut wb_out, 0x000A, &[]);
            continue;
        }
        if rec.opcode == 0x0085 {
            bs_pos_offsets.push(wb_out.len() + 4);
            push_biff_record(&mut wb_out, rec.opcode, &rec.data);
            if appending_new_sheet && last_bs_global_idx == Some(gi) {
                let name_enc = encode_biff8_short_str(sheet_name);
                let mut bs = Vec::with_capacity(6 + name_enc.len());
                bs.extend_from_slice(&0u32.to_le_bytes());
                bs.extend_from_slice(&0u16.to_le_bytes()); // visible worksheet
                bs.extend_from_slice(&name_enc);
                bs_pos_offsets.push(wb_out.len() + 4);
                push_biff_record(&mut wb_out, 0x0085, &bs);
            }
            continue;
        }
        push_biff_record(&mut wb_out, rec.opcode, &rec.data);
        if !emitted_fmts && last_format_idx == Some(gi) {
            emit_new_fmts(&mut wb_out);
            emitted_fmts = true;
        }
        if !emitted_xfs && last_xf_idx == Some(gi) {
            emit_new_xfs(&mut wb_out);
            emitted_xfs = true;
        }
    }

    debug_assert_eq!(bs_pos_offsets.len(), final_sheets.len());
    for (si, sub_bytes) in final_sheets.into_iter().enumerate() {
        let sheet_start = u32::try_from(wb_out.len())
            .map_err(|_| unsafe_to_modify(path, "BIFF8 workbook exceeds 4 GiB"))?;
        let off = bs_pos_offsets[si];
        wb_out[off..off + 4].copy_from_slice(&sheet_start.to_le_bytes());
        wb_out.extend_from_slice(&sub_bytes);
    }

    write_ole2_cfb_container(&container, &wb_out)
}

fn write_workbook_for_path(
    path: &Path,
    sheets: &[(String, SheetCells)],
) -> Result<Vec<u8>, SessionError> {
    if is_xls_path(path) {
        write_biff8_xls(sheets, false)
    } else {
        write_workbook(sheets)
    }
}

fn modify_existing_workbook_for_path(
    session: &StataSession,
    path: &Path,
    sheet_name: &str,
    cells: &SheetCells,
    replace_sheet: bool,
    keep_styles: KeepStyles,
) -> Result<Vec<u8>, SessionError> {
    if is_xls_path(path) {
        modify_existing_biff8_xls(session, path, sheet_name, cells, replace_sheet, keep_styles)
    } else {
        modify_existing_workbook(session, path, sheet_name, cells, replace_sheet, keep_styles)
    }
}

static EXCEL_TMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn write_file(session: &StataSession, path: &Path, bytes: &[u8]) -> Result<(), SessionError> {
    session
        .fs_may_change_file(path)
        .map_err(|e| io_error(603, format!("failed to write {}: {e}", path.display())))?;
    if session.fs_is_dir(path) {
        return Err(io_error(
            603,
            format!("file {} could not be opened", path.display()),
        ));
    }
    if let Some(mem_fs) = session.memory_fs() {
        return mem_fs
            .write_bytes(path, bytes, true, false)
            .map_err(|e| io_error(603, format!("failed to write {}: {e}", path.display())));
    }
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    if !parent.is_dir() {
        return Err(io_error(
            603,
            format!("file {} could not be opened", path.display()),
        ));
    }
    let seq = EXCEL_TMP_COUNTER.fetch_add(1, Ordering::Relaxed);
    let file_name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("export.xlsx");
    let tmp: PathBuf = parent.join(format!(
        ".{file_name}.rustata-tmp-{}-{seq}",
        std::process::id()
    ));
    // `O_EXCL` temporary file: an entry already at the temporary name (a planted symbolic link
    // included) is never followed or overwritten.
    crate::dataset::dta_io::write_new_file(&tmp, bytes)
        .and_then(|()| {
            fs::rename(&tmp, path).inspect_err(|_| {
                let _ = fs::remove_file(&tmp);
            })
        })
        .map_err(|e| io_error(603, format!("failed to write {}: {e}", path.display())))
}

/// Execute `export excel [varlist] using <file> [if] [in] [, sheet("name"[, modify|replace])
/// firstrow(variables|varlabels) replace modify nolabel missing("text") cell(A1)]`.
pub fn exec_export_excel(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    // Validate main syntax (`r(100)` on bare `export excel [, ...]`) before option validation,
    // matching live Stata 19.5 (`export excel , badopt` -> `r(100)`).
    let (varlist_raw, raw_path, if_expr, in_range, has_using) = parse_export_main(main)?;
    let opts = parse_export_options(opts_raw)?;
    if raw_path.is_empty() {
        return Err(SessionError::syntax("export excel requires a filename"));
    }

    let var_names = resolve_exported_vars(session.dataset(), &varlist_raw)?;
    if !has_using {
        return Err(SessionError::runtime(
            101,
            "using required when varlist is specified",
        ));
    }
    // Validate `if`/`in` expressions (including undefined variables `r(111)`, string type
    // mismatches `r(109)`, and out-of-range `in` `r(198)`) before checking empty variables
    // (`r(102)`) or zero observations (`r(2000)`), matching live Stata 19.5.
    let mask = if session.dataset().n_obs() == 0 {
        if let Some(cond) = if_expr.as_deref() {
            let ast = crate::runtime::expr::parse_expr(cond)?;
            let val = crate::runtime::expr::eval_expr(&ast, session, None)?;
            let _ = val.as_num()?;
        }
        if let Some(range) = in_range.as_ref() {
            let _ = range.resolve(0)?;
        }
        Vec::new()
    } else {
        eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?
    };
    if var_names.is_empty() {
        return Err(SessionError::runtime(102, "no variables defined"));
    }
    if session.dataset().n_obs() == 0 {
        return Err(SessionError::runtime(2000, "no observations"));
    }

    let resolved_path = apply_export_excel_extension(&raw_path)?;
    let path = session.authorize_path(
        &session.lexical_path(&resolved_path),
        crate::session::PathAccess::Write,
    )?;

    let exists = session.fs_exists(&path);
    let is_dir = session.fs_is_dir(&path);
    let sheet_name = opts.sheet.clone().unwrap_or_else(|| "Sheet1".to_string());
    let mut modifies_existing = opts.sheet_mode.is_some();
    // Pure new-file overwrite (`!replace && !sheet_mode && sheet().is_none()`) fails with `r(602)`
    // before checking whether `if`/`in` selected zero rows; all other modes (`replace`, `sheet()`,
    // `sheetmodify`, `sheetreplace`) reject 0 selected rows with `r(198)` before opening the file
    // or directory.
    if exists && !opts.replace && !modifies_existing && opts.sheet.is_none() {
        return Err(SessionError::runtime(
            602,
            format!("file {} already exists", path.display()),
        ));
    }
    if !mask.iter().any(|&keep| keep) {
        return Err(SessionError::syntax("no observations selected"));
    }
    if exists && !opts.replace && !modifies_existing {
        // `opts.sheet.is_some()` here: reading a directory or invalid workbook fails with `r(603)`,
        // adding a missing sheet switches to `modifies_existing`, and an existing sheet returns
        // `r(602)`.
        if !workbook_has_sheet(session, &path, &sheet_name)? {
            modifies_existing = true;
        } else {
            return Err(SessionError::runtime(
                602,
                format!("file {} already exists", path.display()),
            ));
        }
    }
    if is_dir {
        return Err(io_error(
            603,
            format!("file {} could not be opened", path.display()),
        ));
    }

    // Writing into an existing workbook edits its package in place (see
    // `modify_existing_workbook`); every check runs before the atomic write, so a workbook that
    // cannot be edited safely is left untouched.
    let bytes = if exists && modifies_existing {
        let is_1904 = workbook_uses_1904(session, &path)?;
        let new_cells = export_cells(session, &var_names, &mask, &opts, is_1904)?;
        let replace_sheet = opts.sheet_mode == Some(SheetMode::Replace);
        modify_existing_workbook_for_path(
            session,
            &path,
            &sheet_name,
            &new_cells,
            replace_sheet,
            if opts.keepcellfmt {
                KeepStyles::KeepCellFmt
            } else {
                KeepStyles::No
            },
        )?
    } else if is_xls_path(&path) {
        let new_cells = export_cells(session, &var_names, &mask, &opts, false)?;
        write_biff8_xls(&[(sheet_name, new_cells)], false)?
    } else {
        new_workbook::export_new_workbook(session, sheet_name, &var_names, &mask, &opts)?
    };
    write_file(session, &path, &bytes)?;
    session.write_output_line(&format!("file {} saved", path.display()));
    Ok(())
}

/// Write a `collect export` table to an `.xlsx` workbook, supporting `sheet(...)`, `cell(...)`,
/// and non-destructive `modify` on existing workbooks (failing closed with `r(603)` if the target
/// is not a valid `.xlsx` package, leaving the existing file untouched).
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_collect_table_to_xlsx(
    session: &StataSession,
    path: &Path,
    sheet_name: &str,
    sheet_replace: bool,
    cell_ref: Option<&str>,
    headers: &[String],
    rows: &[(String, Vec<Option<f64>>)],
    fmt_cell: impl Fn(Option<f64>) -> String,
    replace: bool,
    modify: bool,
) -> Result<(), SessionError> {
    let (start_row, start_col) = match cell_ref {
        Some(raw) => {
            let (r, c) = parse_cell_ref(raw).ok_or_else(|| {
                SessionError::runtime(198, format!("invalid cell reference {raw}"))
            })?;
            let c16 = u16::try_from(c)
                .map_err(|_| SessionError::runtime(198, format!("invalid cell reference {raw}")))?;
            (r, c16)
        }
        None => (0, 0),
    };
    let mut cells: SheetCells = BTreeMap::new();
    for (j, h) in headers.iter().enumerate() {
        let col = start_col
            .checked_add(u16::try_from(j + 1).unwrap_or(u16::MAX))
            .ok_or_else(|| SessionError::runtime(198, "Excel column overflow"))?;
        cells.insert((start_row, col), OutCell::Text(h.clone()));
    }
    for (i, (label, vals)) in rows.iter().enumerate() {
        let r = start_row + 1 + u32::try_from(i).unwrap_or(0);
        if !label.is_empty() {
            cells.insert((r, start_col), OutCell::Text(label.clone()));
        }
        for (j, &v) in vals.iter().enumerate() {
            let col = start_col
                .checked_add(u16::try_from(j + 1).unwrap_or(u16::MAX))
                .ok_or_else(|| SessionError::runtime(198, "Excel column overflow"))?;
            match v {
                Some(x) if x.is_finite() => {
                    cells.insert(
                        (r, col),
                        OutCell::Number {
                            value: x,
                            num_fmt: None,
                        },
                    );
                }
                _ => {
                    let text = fmt_cell(v);
                    if !text.is_empty() {
                        cells.insert((r, col), OutCell::Text(text));
                    }
                }
            }
        }
    }

    let bytes = if modify && !replace && session.fs_exists(path) {
        modify_existing_workbook_for_path(
            session,
            path,
            sheet_name,
            &cells,
            sheet_replace,
            KeepStyles::No,
        )?
    } else {
        write_workbook_for_path(path, &[(sheet_name.to_string(), cells)])?
    };
    write_file(session, path, &bytes)
}

/// Write a pre-rendered `etable`/`collect` grid (supporting both raw numeric cells and formatted
/// string cells like `(0.110)`, `<0.001`, `**`) to an `.xlsx` workbook.
#[allow(clippy::too_many_arguments)]
pub(crate) fn write_collect_grid_to_xlsx(
    session: &StataSession,
    path: &Path,
    sheet_name: &str,
    sheet_replace: bool,
    cell_ref: Option<&str>,
    rows: &[Vec<(String, Option<f64>)>],
    replace: bool,
    modify: bool,
) -> Result<(), SessionError> {
    let (start_row, start_col) = match cell_ref {
        Some(raw) => {
            let (r, c) = parse_cell_ref(raw).ok_or_else(|| {
                SessionError::runtime(198, format!("invalid cell reference {raw}"))
            })?;
            let c16 = u16::try_from(c)
                .map_err(|_| SessionError::runtime(198, format!("invalid cell reference {raw}")))?;
            (r, c16)
        }
        None => (0, 0),
    };
    let mut cells: SheetCells = BTreeMap::new();
    for (i, row) in rows.iter().enumerate() {
        let r = start_row + u32::try_from(i).unwrap_or(0);
        for (j, (text, num_opt)) in row.iter().enumerate() {
            let col = start_col
                .checked_add(u16::try_from(j).unwrap_or(u16::MAX))
                .ok_or_else(|| SessionError::runtime(198, "Excel column overflow"))?;
            if let Some(x) = num_opt
                && x.is_finite()
            {
                cells.insert(
                    (r, col),
                    OutCell::Number {
                        value: *x,
                        num_fmt: None,
                    },
                );
            } else if !text.is_empty() {
                cells.insert((r, col), OutCell::Text(text.clone()));
            }
        }
    }
    let bytes = if modify && !replace && session.fs_exists(path) {
        modify_existing_workbook_for_path(
            session,
            path,
            sheet_name,
            &cells,
            sheet_replace,
            KeepStyles::No,
        )?
    } else {
        write_workbook_for_path(path, &[(sheet_name.to_string(), cells)])?
    };
    write_file(session, path, &bytes)
}

// ===========================================================================
// putexcel
// ===========================================================================

/// Persistent target state set by `putexcel set filename [, sheet(...) modify replace open]`.
#[derive(Debug, Clone)]
pub struct PutExcelTarget {
    pub path: PathBuf,
    pub sheet: String,
    pub replace_file_pending: bool,
    pub replace_sheet_pending: bool,
    pub open_mode: bool,
    /// Under `open`, the first statement decides this, until one resets a cell.
    open_styles: Option<KeepStyles>,
    /// `putexcel set, keepcellformat` before version 14.1.
    keepcellformat: bool,
    buffered_cells: BTreeMap<(u32, u16), OutCell>,
}

/// The number format that `putexcel, nformat()` means: one of the names of Stata, which are in lower
/// case only, or else a format code (black-box Stata 19.5).
fn resolve_putexcel_nformat(raw: &str) -> NumFmt {
    const NAMES: [(&str, u8); 36] = [
        ("general", 0),
        ("General", 0),
        ("number", 1),
        ("number_d2", 2),
        ("number_sep", 3),
        ("number_sep_d2", 4),
        ("currency_negbra", 5),
        ("currency_negbrared", 6),
        ("currency_d2_negbra", 7),
        ("currency_d2_negbrared", 8),
        ("percent", 9),
        ("percent_d2", 10),
        ("scientific_d2", 11),
        ("fraction_onedig", 12),
        ("fraction_twodig", 13),
        ("date", 14),
        ("date_d_mon_yy", 15),
        ("date_d_mon", 16),
        ("date_mon_yy", 17),
        ("time_hmm_am", 18),
        ("time_hmmss_am", 19),
        ("time_hmm", 20),
        ("time_hmmss", 21),
        ("date_time", 22),
        ("number_sep_negbra", 37),
        ("number_sep_negbrared", 38),
        ("number_d2_sep_negbra", 39),
        ("number_d2_sep_negbrared", 40),
        ("account", 41),
        ("accountcur", 42),
        ("account_d2", 43),
        ("account_d2_cur", 44),
        ("time_mmss", 45),
        ("time_h0mmss", 46),
        ("time_mmss0", 47),
        ("text", 49),
    ];
    let code = raw.trim();
    match NAMES.iter().find(|(name, _)| *name == code) {
        Some((_, id)) => NumFmt::Builtin(*id),
        None => NumFmt::Custom(code.to_string()),
    }
}

/// The row and column of a cell.
type CellPosition = (u32, u32);

/// A target of `putexcel`, a cell or a range, as its first and last cell.
///
/// Black-box Stata 19.5: one pair of parentheses may enclose it, inside which blanks may stand around
/// the row numbers (`(A1 :C3)`). A range goes from its upper left to its lower right cell.
fn parse_putexcel_target(text: &str) -> Option<(CellPosition, Option<CellPosition>)> {
    let inner = text.strip_prefix('(').and_then(|t| t.strip_suffix(')'));
    let cell = |part: &str| {
        let row_at = part.find(|c: char| !c.is_ascii_alphabetic())?;
        let (letters, row) = part.split_at_checked(row_at).filter(|_| row_at > 0)?;
        parse_cell_ref(&format!("{letters}{}", row.trim()))
    };
    let (first, last) = match inner.unwrap_or(text).split_once(':') {
        Some((first, last)) => (cell(first)?, Some(cell(last)?)),
        None => (cell(inner.unwrap_or(text))?, None),
    };
    let is_ordered = last.is_none_or(|(row, col)| first.0 <= row && first.1 <= col);
    is_ordered.then_some((first, last))
}

/// The end of the `putexcel` target that starts at `start`: that of its parentheses if they hold
/// one, else the next blank or `=`.
fn putexcel_target_end(raw: &str, start: usize) -> usize {
    let rest = &raw[start..];
    if rest.starts_with('(')
        && let Some(close) = rest.find(')')
        && parse_putexcel_target(&rest[..=close]).is_some()
    {
        return start + close + 1;
    }
    let is_end = |c: char| c.is_ascii_whitespace() || c == '=';
    start + rest.find(is_end).unwrap_or(rest.len())
}

/// Split `putexcel` assignment tokens `A1 = "title" B1 = (1+2) C1 = matrix(M, names)` outside
/// quotes and parentheses.
fn parse_putexcel_assignments(raw: &str) -> Result<Vec<(String, String)>, SessionError> {
    let bytes = raw.as_bytes();
    let mut pairs = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let lhs_start = i;
        i = putexcel_target_end(raw, i);
        let lhs = raw[lhs_start..i].trim().to_string();
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            if !pairs.is_empty() {
                return Err(SessionError::syntax(format!(
                    "malformed putexcel assignment near `{lhs}`"
                )));
            }
            // Range-only formatting statement (e.g. `putexcel A1:C5, bold`) — no cell assignments.
            break;
        }
        i += 1; // skip '='
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let rhs_start = i;
        let mut depth = 0usize;
        let mut in_quotes = false;
        let mut compound = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'`' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
                compound += 1;
                i += 2;
                continue;
            }
            if compound > 0 && bytes[i] == b'"' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                compound -= 1;
                i += 2;
                continue;
            }
            if compound == 0 && bytes[i] == b'"' {
                in_quotes = !in_quotes;
                i += 1;
                continue;
            }
            if !in_quotes && compound == 0 {
                // Black-box: no blank is needed after a value in parentheses or quotes.
                if depth == 0 && i > rhs_start && matches!(bytes[i - 1], b')' | b'"' | b'\'') {
                    let end = putexcel_target_end(raw, i);
                    if raw[end..].trim_start().starts_with('=')
                        && parse_putexcel_target(&raw[i..end]).is_some()
                    {
                        break;
                    }
                }
                match bytes[i] {
                    b'(' => depth += 1,
                    b')' => depth = depth.saturating_sub(1),
                    _ if bytes[i].is_ascii_whitespace() && depth == 0 => {
                        // Look ahead: if next non-whitespace token is followed by `=`, stop here!
                        let mut k = i;
                        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        if k >= bytes.len() {
                            break;
                        }
                        let tok_start = k;
                        k = putexcel_target_end(raw, k);
                        let mut m = k;
                        while m < bytes.len() && bytes[m].is_ascii_whitespace() {
                            m += 1;
                        }
                        if m < bytes.len() && bytes[m] == b'=' && k > tok_start {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            i += 1;
        }
        let rhs = raw[rhs_start..i].trim().to_string();
        if lhs.is_empty() || rhs.is_empty() {
            return Err(SessionError::syntax(format!(
                "putexcel assignment `{lhs} =` missing expression"
            )));
        }
        pairs.push((lhs, rhs));
    }
    Ok(pairs)
}

fn eval_putexcel_rhs(
    session: &StataSession,
    start_row: u32,
    start_col: u16,
    rhs: &str,
    opt_rownames: bool,
    opt_colnames: bool,
    cells: &mut SheetCells,
) -> Result<(), SessionError> {
    let trimmed = rhs.trim();
    let lower = trimmed.to_ascii_lowercase();

    // `matrix(matname [, names|rownames|colnames])`
    if let Some(inner) = lower
        .strip_prefix("matrix(")
        .and_then(|_| trimmed.get(7..trimmed.len().saturating_sub(1)))
        && trimmed.ends_with(')')
    {
        let (m_raw, m_opts_raw) = split_options(inner);
        let raw_trimmed = m_raw.trim();
        let transpose = raw_trimmed.ends_with('\'');
        let mat_name = raw_trimmed.trim_end_matches('\'').trim();
        let mat_ref = if let Some(rest) = mat_name
            .strip_prefix("e(")
            .and_then(|s| s.strip_suffix(')'))
        {
            session.e_returns().get_matrix(rest.trim())
        } else if let Some(rest) = mat_name
            .strip_prefix("r(")
            .and_then(|s| s.strip_suffix(')'))
        {
            session.r_returns().get_matrix(rest.trim())
        } else {
            session.matrix(mat_name)
        }
        .ok_or_else(|| SessionError::runtime(111, format!("matrix {mat_name} not found")))?;
        let mat = if transpose {
            let mut values = Vec::with_capacity(mat_ref.rows * mat_ref.cols);
            for cj in 0..mat_ref.cols {
                for ri in 0..mat_ref.rows {
                    values.push(mat_ref.values[ri * mat_ref.cols + cj]);
                }
            }
            crate::session::StataMatrix {
                rows: mat_ref.cols,
                cols: mat_ref.rows,
                values,
                row_stripes: mat_ref.col_stripes.clone(),
                col_stripes: mat_ref.row_stripes.clone(),
                notes: Default::default(),
            }
        } else {
            mat_ref.clone()
        };

        let mut write_rows = opt_rownames;
        let mut write_cols = opt_colnames;
        for opt in parse_options(m_opts_raw)? {
            match opt.name.to_ascii_lowercase().as_str() {
                "names" if opt.arg.is_none() => {
                    write_rows = true;
                    write_cols = true;
                }
                "rownames" if opt.arg.is_none() => write_rows = true,
                "colnames" if opt.arg.is_none() => write_cols = true,
                _ => {
                    return Err(SessionError::runtime(
                        111,
                        format!("option {} not allowed in matrix()", opt.name),
                    ));
                }
            }
        }
        let r_off = u32::from(write_cols);
        let c_off = u16::from(write_rows);
        if write_cols {
            for (cj, (eq, name)) in mat.col_stripes.iter().enumerate() {
                let lbl = if eq.is_empty() {
                    name.clone()
                } else {
                    format!("{eq}:{name}")
                };
                cells.insert(
                    (start_row, start_col + c_off + cj as u16),
                    OutCell::Text(lbl),
                );
            }
        }
        if write_rows {
            for (ri, (eq, name)) in mat.row_stripes.iter().enumerate() {
                let lbl = if eq.is_empty() {
                    name.clone()
                } else {
                    format!("{eq}:{name}")
                };
                cells.insert(
                    (start_row + r_off + ri as u32, start_col),
                    OutCell::Text(lbl),
                );
            }
        }
        for ri in 0..mat.rows {
            for cj in 0..mat.cols {
                let coord = (start_row + r_off + ri as u32, start_col + c_off + cj as u16);
                if let Some(crate::session::MatrixCell::Finite(v)) =
                    mat.values.get(ri * mat.cols + cj)
                    && v.is_finite()
                {
                    cells.insert(
                        coord,
                        OutCell::Number {
                            value: *v,
                            num_fmt: None,
                        },
                    );
                } else {
                    cells.insert(coord, OutCell::Blank);
                }
            }
        }
        return Ok(());
    }

    // `formula("=SUM(...)")` or `picture(...)`
    if let Some(inner) = lower
        .strip_prefix("formula(")
        .and_then(|_| trimmed.get(8..trimmed.len().saturating_sub(1)))
        && trimmed.ends_with(')')
    {
        let inner = inner.trim();
        if inner.is_empty() {
            return Err(SessionError::syntax("formula() needs a formula"));
        }
        // `formula(="a")` ends with a quote that none opens.
        let text = match starts_quote(inner) {
            true => unquote_stata_string(inner)?,
            false => inner.to_string(),
        };
        cells.insert((start_row, start_col), OutCell::Formula(text));
        return Ok(());
    }
    if lower.starts_with("picture(") || lower.starts_with("image(") {
        return Err(SessionError::not_implemented(
            "putexcel picture()/image() is not implemented",
        ));
    }

    // Unwrap a single balanced outer `(...)` only if it wraps compound quotes `` (`"..."') ``;
    // otherwise let `parse_expr` handle parentheses (e.g. `("a"+"b") + ("c"+"d")`) directly.
    if let Some(inner) = trimmed
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .map(str::trim)
        && inner.starts_with("`\"")
        && inner.ends_with("\"'")
    {
        cells.insert(
            (start_row, start_col),
            OutCell::Text(unquote_stata_string(inner)?),
        );
        return Ok(());
    }
    if trimmed.starts_with("`\"") && trimmed.ends_with("\"'") {
        cells.insert(
            (start_row, start_col),
            OutCell::Text(unquote_stata_string(trimmed)?),
        );
        return Ok(());
    }

    // Evaluate general Stata scalar/string expression (handles both plain `"literal"` and
    // compound expressions like `"abc" + "def"` or `("a"+"b") + ("c"+"d")`).
    let ast = crate::runtime::expr::parse_expr(trimmed)?;
    let val = crate::runtime::expr::eval_expr(&ast, session, None)?;
    match val {
        StataValue::Numeric(StataNum::Finite(v)) => {
            cells.insert(
                (start_row, start_col),
                OutCell::Number {
                    value: v,
                    num_fmt: None,
                },
            );
        }
        StataValue::Numeric(StataNum::Missing(_)) => {
            cells.insert((start_row, start_col), OutCell::Blank);
        }
        other @ (StataValue::Str(_) | StataValue::StrBytes(_) | StataValue::StrL(_)) => {
            let text = value_text_strict_utf8(&other, 691)?;
            cells.insert((start_row, start_col), OutCell::Text(text));
        }
    }
    Ok(())
}

/// Execute `putexcel set|clear|describe|save` or `putexcel cell = rhs [...] [, options]`.
pub fn exec_putexcel(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return Err(SessionError::syntax("putexcel requires arguments"));
    }
    let first_tok = trimmed.split_whitespace().next().unwrap_or("");
    let rest_after_first = trimmed[first_tok.len()..].trim();
    // Black-box Stata 19.5: before version 14.1, only `keepcellformat` keeps the formats of cells.
    let is_old = session.version_num() < 14.1;
    let mut keepcellformat = false;

    if first_tok == "clear" {
        if !rest_after_first.is_empty() {
            return Err(SessionError::syntax(format!(
                "invalid putexcel syntax `{trimmed}`"
            )));
        }
        *session.putexcel_target_mut() = None;
        return Ok(());
    }
    if first_tok == "save" || first_tok == "close" {
        if !rest_after_first.is_empty() {
            return Err(SessionError::syntax(format!(
                "invalid putexcel syntax `{trimmed}`"
            )));
        }
        let Some(target) = session.putexcel_target().cloned() else {
            return Err(SessionError::runtime(
                198,
                "putexcel file not set; run `putexcel set` first",
            ));
        };
        if target.open_mode {
            if session.fs_is_dir(&target.path) {
                return Err(io_error(
                    603,
                    format!("file {} could not be opened", target.path.display()),
                ));
            }
            let exists = session.fs_exists(&target.path);
            let bytes = if exists && !target.replace_file_pending {
                modify_existing_workbook_for_path(
                    session,
                    &target.path,
                    &target.sheet,
                    &target.buffered_cells,
                    target.replace_sheet_pending,
                    target.open_styles.unwrap_or(KeepStyles::Unformatted),
                )?
            } else {
                write_workbook_for_path(
                    &target.path,
                    &[(target.sheet.clone(), target.buffered_cells.clone())],
                )?
            };
            write_file(session, &target.path, &bytes)?;
            session.write_output_line(&format!("file {} saved", target.path.display()));
            if let Some(t) = session.putexcel_target_mut() {
                t.open_mode = false;
                t.replace_file_pending = false;
                t.replace_sheet_pending = false;
                t.open_styles = None;
                t.buffered_cells.clear();
            }
        }
        return Ok(());
    }
    if first_tok == "describe" {
        if !rest_after_first.is_empty() {
            return Err(SessionError::syntax(format!(
                "invalid putexcel syntax `{trimmed}`"
            )));
        }
        if let Some(t) = session.putexcel_target() {
            let msg = format!("putexcel file: {} (sheet: {})", t.path.display(), t.sheet);
            session.write_output_line(&msg);
            return Ok(());
        }
        return Err(SessionError::runtime(
            198,
            "putexcel file not set; run `putexcel set` first",
        ));
    }
    if first_tok == "set" {
        if session.putexcel_target().is_some_and(|t| t.open_mode) {
            return Err(SessionError::runtime(
                198,
                "an Excel file is already open; use putexcel save or putexcel close first",
            ));
        }
        let (main, opts_raw) = split_options(rest_after_first);
        let main_tokens = split_quoted_tokens(main)?;
        let raw_path = match main_tokens.as_slice() {
            [single] => unquote_stata_string(single)?,
            _ => {
                return Err(SessionError::syntax("putexcel set requires a filename"));
            }
        };
        if raw_path.is_empty() {
            return Err(SessionError::syntax("putexcel set requires a filename"));
        }
        let mut sheet = "Sheet1".to_string();
        let mut replace = false;
        let mut modify = false;
        let mut open_mode = false;
        let mut replace_sheet = false;
        for opt in parse_options(opts_raw)? {
            let l = opt.name.to_ascii_lowercase();
            match l.as_str() {
                "replace" => replace = true,
                "modify" | "mod" => modify = true,
                "open" => open_mode = true,
                "keepcellformat" if is_old && opt.arg.is_none() => keepcellformat = true,
                "sh" | "she" | "shee" | "sheet" => {
                    let arg = opt.arg.as_deref().unwrap_or("");
                    let (sname, smode) = split_sheet_arg(arg);
                    let unq = unquote_stata_string(sname.trim())?;
                    if !unq.is_empty() {
                        sheet = unq;
                    }
                    if let Some(m) = smode
                        && m.trim().eq_ignore_ascii_case("replace")
                    {
                        replace_sheet = true;
                    }
                }
                _ => {
                    return Err(SessionError::syntax(format!(
                        "option {} not allowed on putexcel set",
                        opt.name
                    )));
                }
            }
        }
        if replace && modify {
            return Err(SessionError::syntax(
                "options modify and replace may not be combined",
            ));
        }
        let resolved_path = apply_putexcel_extension(&raw_path)?;
        let path = session.authorize_path(
            &session.lexical_path(&resolved_path),
            crate::session::PathAccess::Write,
        )?;
        if session.fs_exists(&path) && !replace && !modify {
            return Err(SessionError::runtime(
                602,
                format!("file {} already exists", path.display()),
            ));
        }
        // Defer replacing/creating the workbook on disk until the first valid `putexcel` write
        // (or `putexcel save` in `open` mode) succeeds, so a failed assignment or `putexcel clear`
        // never destroys an existing file.
        let replace_file_pending = replace || !session.fs_exists(&path);
        *session.putexcel_target_mut() = Some(PutExcelTarget {
            path,
            sheet,
            replace_file_pending,
            replace_sheet_pending: !replace_file_pending && replace_sheet,
            open_mode,
            open_styles: None,
            keepcellformat,
            buffered_cells: BTreeMap::new(),
        });
        return Ok(());
    }

    // Cell assignment statement: supports both modern (`putexcel set` active) and Stata 13 legacy
    // (`putexcel A1 = "x" using "file.xlsx", replace sheet("S1")`).
    let (main_raw, opts_raw) = split_options(trimmed);
    let mut legacy_using: Option<String> = None;
    let main_clean = if let Some(idx) = main_raw.to_ascii_lowercase().find(" using ") {
        let after_u = main_raw[idx + 7..].trim();
        legacy_using = Some(unquote_stata_string(after_u)?);
        main_raw[..idx].trim()
    } else {
        main_raw.trim()
    };

    let mut legacy_sheet: Option<String> = None;
    let mut legacy_replace = false;
    let mut legacy_modify = false;
    let mut legacy_replace_sheet = false;
    let mut opt_rownames = false;
    let mut opt_colnames = false;
    let mut opt_nformat: Option<String> = None;
    let mut has_fmt_opt = false;
    let mut keep_styles = KeepStyles::Unformatted;
    for opt in parse_options(opts_raw)? {
        let l = opt.name.to_ascii_lowercase();
        match l.as_str() {
            "replace" => legacy_replace = true,
            "modify" | "mod" => legacy_modify = true,
            "names" => {
                opt_rownames = true;
                opt_colnames = true;
            }
            "rownames" => opt_rownames = true,
            "colnames" => opt_colnames = true,
            "sh" | "she" | "shee" | "sheet" => {
                let (sname, smode) = split_sheet_arg(opt.arg.as_deref().unwrap_or(""));
                let unq = unquote_stata_string(sname.trim())?;
                if !unq.is_empty() {
                    legacy_sheet = Some(unq);
                }
                if let Some(m) = smode
                    && m.trim().eq_ignore_ascii_case("replace")
                {
                    legacy_replace_sheet = true;
                }
            }
            "nformat" => {
                has_fmt_opt = true;
                if let Some(a) = opt.arg.as_deref() {
                    let nf = unquote_stata_string(a.trim())?;
                    if !nf.is_empty() {
                        opt_nformat = Some(nf);
                    }
                }
            }
            // Visual cell-formatting options accepted without failing.
            "bold" | "italic" | "underline" | "strikeout" | "font" | "fpattern" | "border"
            | "hcenter" | "vcenter" | "left" | "right" | "top" | "bottom" | "txtwrap"
            | "txtindent" | "txtrotate" | "shrinkfit" | "merge" => {
                has_fmt_opt = true;
            }
            "overwritefmt" => keep_styles = KeepStyles::No,
            "keepcellformat" if is_old && opt.arg.is_none() => keepcellformat = true,
            _ => {
                return Err(SessionError::syntax(format!(
                    "option {} not allowed on putexcel",
                    opt.name
                )));
            }
        }
    }

    let resets = has_fmt_opt && keep_styles == KeepStyles::No;
    let target = session.putexcel_target();
    let set_keeps = legacy_using.is_none() && target.is_some_and(|target| target.keepcellformat);
    if is_old && !keepcellformat && !set_keeps {
        keep_styles = KeepStyles::No;
    }
    if legacy_replace && legacy_modify {
        return Err(SessionError::syntax(
            "options modify and replace may not be combined",
        ));
    }

    let (path, sheet, replace_file, replace_sheet, is_open_target) =
        if let Some(raw_p) = legacy_using {
            let resolved_p = apply_putexcel_extension(&raw_p)?;
            let p = session.authorize_path(
                &session.lexical_path(&resolved_p),
                crate::session::PathAccess::Write,
            )?;
            let s = legacy_sheet.unwrap_or_else(|| "Sheet1".to_string());
            if session.fs_exists(&p) && !legacy_replace && !legacy_modify {
                return Err(SessionError::runtime(
                    602,
                    format!("file {} already exists", p.display()),
                ));
            }
            (p, s, legacy_replace, legacy_replace_sheet, false)
        } else if let Some(t) = session.putexcel_target() {
            (
                t.path.clone(),
                t.sheet.clone(),
                t.replace_file_pending,
                t.replace_sheet_pending,
                t.open_mode,
            )
        } else {
            return Err(SessionError::runtime(
                198,
                "putexcel file not set; run `putexcel set` first",
            ));
        };

    let mut num_fmt = opt_nformat.as_deref().map(resolve_putexcel_nformat);
    // Black-box Stata 19.5: `overwritefmt` beside a formatting option resets the cell, also in the
    // middle of an `open` session, where formats count from then on.
    if resets {
        num_fmt.get_or_insert(NumFmt::Builtin(0));
    }
    let assignments = parse_putexcel_assignments(main_clean)?;
    let mut new_cells = SheetCells::new();
    if assignments.is_empty() {
        // Range-only formatting (`putexcel A1:C5, bold`) is only valid when formatting options
        // are provided and every target token is a valid cell or cell-range reference.
        let mut rest = main_clean;
        let mut all_valid_refs = !rest.is_empty();
        while all_valid_refs && !rest.is_empty() {
            let end = putexcel_target_end(rest, 0);
            let target = parse_putexcel_target(&rest[..end]);
            all_valid_refs = target.is_some();
            if let Some(((r1, c1), last_cell)) = target {
                let (r2, c2) = last_cell.unwrap_or((r1, c1));
                let places = (r1..=r2).flat_map(|r| (c1..=c2).map(move |c| (r, c as u16)));
                new_cells.extend(places.map(|place| (place, OutCell::Style(num_fmt.clone()))));
            }
            rest = rest[end..].trim_start();
        }
        if !has_fmt_opt || !all_valid_refs {
            return Err(SessionError::syntax(format!(
                "invalid putexcel syntax `{trimmed}`"
            )));
        }
    }
    for (cell_ref, rhs) in &assignments {
        let Some(((r1, c1), last_cell)) = parse_putexcel_target(cell_ref) else {
            return Err(SessionError::runtime(
                198,
                format!("invalid Excel cell reference `{cell_ref}`"),
            ));
        };
        if last_cell.is_some() && rhs.to_ascii_lowercase().starts_with("matrix(") {
            return Err(SessionError::syntax("matrix() needs a single cell"));
        }
        let mut single_cells = SheetCells::new();
        eval_putexcel_rhs(
            session,
            r1,
            c1 as u16,
            rhs,
            opt_rownames,
            opt_colnames,
            &mut single_cells,
        )?;
        if let Some((r2, c2)) = last_cell
            && single_cells.len() == 1
            && let Some(val) = single_cells.get(&(r1, c1 as u16)).cloned()
        {
            for rr in r1..=r2 {
                for cc in c1 as u16..=c2 as u16 {
                    single_cells.insert((rr, cc), val.clone());
                }
            }
        }
        for cell in single_cells.values_mut() {
            // A missing value empties the cell.
            let content = match std::mem::replace(cell, OutCell::Empty) {
                OutCell::Blank => OutCell::Empty,
                content => content,
            };
            *cell = OutCell::from_parts(Some(content), num_fmt.clone());
        }
        // The corner beside the names of a matrix only gets the format.
        if has_fmt_opt && opt_rownames && opt_colnames {
            let corner = single_cells.entry((r1, c1 as u16));
            corner.or_insert(OutCell::Style(num_fmt.clone()));
        }
        new_cells.extend(single_cells);
    }

    if is_open_target {
        if !replace_file && session.fs_exists(&path) {
            if session.fs_is_dir(&path) {
                return Err(io_error(
                    603,
                    format!("file {} could not be opened", path.display()),
                ));
            }
            // Live Stata 19.5 validates an existing workbook opened with `open modify` on the
            // first cell assignment, returning `r(603)` if the file is corrupt/unreadable.
            check_excel_workbook(session, &path)?;
        }
        if let Some(t) = session.putexcel_target_mut() {
            if has_fmt_opt && (resets || t.open_styles.is_none()) {
                t.open_styles = Some(KeepStyles::Unformatted);
            }
            let keep_styles = *t.open_styles.get_or_insert(keep_styles);
            for (place, cell) in new_cells {
                let buffered = t.buffered_cells.entry(place);
                buffered
                    .or_insert(OutCell::Style(None))
                    .write(cell, keep_styles);
            }
        }
        return Ok(());
    }

    if session.fs_is_dir(&path) {
        return Err(io_error(
            603,
            format!("file {} could not be opened", path.display()),
        ));
    }
    let exists = session.fs_exists(&path);
    let bytes = if exists && !replace_file {
        modify_existing_workbook_for_path(
            session,
            &path,
            &sheet,
            &new_cells,
            replace_sheet,
            keep_styles,
        )?
    } else {
        write_workbook_for_path(&path, &[(sheet.clone(), new_cells)])?
    };
    write_file(session, &path, &bytes)?;

    if let Some(t) = session.putexcel_target_mut() {
        t.replace_file_pending = false;
        t.replace_sheet_pending = false;
    }
    session.write_output_line(&format!("file {} saved", path.display()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cell_refs_and_letters_roundtrip() {
        assert_eq!(parse_cell_ref("A1"), Some((0, 0)));
        assert_eq!(parse_cell_ref("b3"), Some((2, 1)));
        assert_eq!(parse_cell_ref("AA10"), Some((9, 26)));
        assert_eq!(parse_cell_ref("3B"), None);
        assert_eq!(parse_cell_ref("B"), None);
        assert_eq!(column_letters(0), "A");
        assert_eq!(column_letters(25), "Z");
        assert_eq!(column_letters(26), "AA");
        assert_eq!(column_letters(701), "ZZ");
        assert_eq!(column_letters(702), "AAA");
    }

    #[test]
    fn excel_serials_follow_both_date_systems() {
        assert_eq!(excel_serial_to_stata_days(0.0, false), -21_915.0);
        assert_eq!(excel_serial_to_stata_days(1.0, false), -21_914.0);
        assert_eq!(excel_serial_to_stata_days(59.0, false), -21_856.0);
        assert_eq!(excel_serial_to_stata_days(60.0, false), -21_856.0);
        assert_eq!(excel_serial_to_stata_days(61.0, false), -21_855.0);
        assert_eq!(excel_serial_to_stata_days(43_845.0, false), 21_929.0);
        assert_eq!(excel_serial_to_stata_days(42_383.0, true), 21_929.0);
        assert_eq!(stata_days_to_excel_serial(21_929.0, false), 43_845.0);
        assert_eq!(stata_days_to_excel_serial(-21_855.0, false), 61.0);
        assert_eq!(stata_days_to_excel_serial(-21_856.0, false), 59.0);
        assert_eq!(stata_days_to_excel_serial(21_929.0, true), 42_383.0);
        for days in [-21_856.0, 0.0, 21_929.0] {
            assert_eq!(
                excel_serial_to_stata_days(stata_days_to_excel_serial(days, true), true),
                days
            );
        }
    }

    #[test]
    fn headers_are_sanitized_like_stata() {
        assert_eq!(sanitize_header("Big Value"), "BigValue");
        assert_eq!(sanitize_header("2nd col"), "ndcol");
        assert_eq!(sanitize_header("a-b"), "ab");
        assert_eq!(sanitize_header("  spaced  "), "spaced");
        assert_eq!(sanitize_header("Été"), "Été");
        assert_eq!(sanitize_header("123abc"), "abc");
        assert!(is_refused_name("in"));
        assert!(is_refused_name("str10"));
        assert!(!is_refused_name("strong"));
    }

    #[test]
    fn custom_number_formats_are_classified() {
        assert_eq!(
            classify_custom_date_format("yyyy-mm-dd"),
            Some((DateKind::Date, "%td"))
        );
        assert_eq!(
            classify_custom_date_format("hh:mm"),
            Some((DateKind::Time, "%tcHH:MM:SS"))
        );
        assert_eq!(
            classify_custom_date_format("yyyy-mm-dd hh:mm:ss"),
            Some((DateKind::DateTime, "%tc"))
        );
        assert_eq!(
            classify_custom_date_format("[h]:mm:ss"),
            Some((DateKind::Time, "%tc"))
        );
        assert_eq!(classify_custom_date_format("0.00"), None);
        assert_eq!(classify_custom_date_format("\"day\" 0"), None);
    }

    #[test]
    fn cellrange_must_stay_inside_used_range() {
        let used = Some((2, 1, 5, 3)); // B3:D6
        let resolve =
            |spec: &str| parse_cellrange(spec).and_then(|p| resolve_cellrange(spec, p, used));
        assert_eq!(resolve("B3:D6").unwrap(), (2, 1, 5, 3));
        assert_eq!(resolve("c5").unwrap(), (4, 2, 5, 3));
        assert_eq!(resolve(":C4").unwrap(), (2, 1, 3, 2));
        for bad in [
            "A1:D6", "B3:F6", "B3:D20", "A1", "E3", "D6:B3", "B3:", "junk",
        ] {
            assert_eq!(resolve(bad).unwrap_err().rc(), 198, "{bad}");
        }
        assert!(parse_cellrange("zz").is_err());
        assert!(parse_cellrange("A1:F9").is_ok());
    }
}

#[cfg(test)]
mod modify_tests {
    use std::io::{Cursor, Read, Write};

    use calamine::{CellErrorType, Data, Reader, Xlsx};

    use super::*;

    const CT_NS: &str = "http://schemas.openxmlformats.org/package/2006/content-types";
    const PKG_REL_NS: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
    const OFFICE_DOC: &str =
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument";

    fn zip_parts(parts: &[(&str, String)]) -> Vec<u8> {
        let mut out = Cursor::new(Vec::new());
        {
            let mut writer = zip::ZipWriter::new(&mut out);
            let options = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            for (name, body) in parts {
                writer.start_file(*name, options).unwrap();
                writer.write_all(body.as_bytes()).unwrap();
            }
            writer.finish().unwrap();
        }
        out.into_inner()
    }

    fn part(bytes: &[u8], name: &str) -> Option<String> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut file = archive.by_name(name).ok()?;
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        Some(text)
    }

    fn part_names(bytes: &[u8]) -> Vec<String> {
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        (0..archive.len())
            .map(|i| {
                archive
                    .by_index_raw(i)
                    .unwrap()
                    .name()
                    .unwrap()
                    .into_owned()
            })
            .collect()
    }

    fn rel(id: &str, kind: &str, target: &str) -> String {
        format!("<Relationship Id=\"{id}\" Type=\"{NS_REL}/{kind}\" Target=\"{target}\"/>")
    }

    fn worksheet(rows: &str, extra: &str) -> String {
        format!(
            "{XML_DECL}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\">\
             <dimension ref=\"A1:C4\"/><sheetData>{rows}</sheetData>{extra}</worksheet>"
        )
    }

    /// 1904-epoch workbook: `Sheet1` holds a header, 1904 date cells (style 1 = `numFmtId` 14),
    /// an error formula `=1/0` (`#DIV/0!`), and `=SUM(A2:A3)`; `Sheet2` holds an old header and
    /// a stray cell; a calcChain lists both formulas.
    fn fixture(sheet1_extra: &str, sheet1_rels: Option<String>) -> Vec<(&'static str, String)> {
        let sheet1 = worksheet(
            "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\" t=\"s\"><v>1</v></c>\
             <c r=\"C1\" t=\"s\"><v>2</v></c></row>\
             <row r=\"2\"><c r=\"A2\"><v>1</v></c><c r=\"B2\" s=\"1\"><v>42383</v></c>\
             <c r=\"C2\" t=\"e\"><f>1/0</f><v>#DIV/0!</v></c></row>\
             <row r=\"3\"><c r=\"A3\"><v>2</v></c><c r=\"B3\" s=\"1\"><v>42384</v></c>\
             <c r=\"C3\"><v>5</v></c></row>\
             <row r=\"4\"><c r=\"A4\"><f>SUM(A2:A3)</f><v>3</v></c></row>",
            sheet1_extra,
        );
        let sheet2 = worksheet(
            "<row r=\"1\" spans=\"1:1\"><c r=\"A1\" t=\"s\"><v>3</v></c></row>\
             <row r=\"5\"><c r=\"E5\"><v>99</v></c></row>",
            "",
        );
        let mut parts = vec![
            (
                "[Content_Types].xml",
                format!(
                    "{XML_DECL}<Types xmlns=\"{CT_NS}\">\
                     <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                     <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
                     <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
                     <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"{CT_WORKSHEET}\"/>\
                     <Override PartName=\"/xl/worksheets/sheet2.xml\" ContentType=\"{CT_WORKSHEET}\"/>\
                     <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>\
                     <Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"{CT_SHARED_STRINGS}\"/>\
                     <Override PartName=\"/xl/calcChain.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.calcChain+xml\"/>\
                     </Types>"
                ),
            ),
            (
                "_rels/.rels",
                format!(
                    "{XML_DECL}<Relationships xmlns=\"{PKG_REL_NS}\"><Relationship Id=\"rId1\" \
                     Type=\"{OFFICE_DOC}\" Target=\"xl/workbook.xml\"/></Relationships>"
                ),
            ),
            (
                "xl/workbook.xml",
                format!(
                    "{XML_DECL}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\">\
                     <workbookPr date1904=\"1\"/><sheets>\
                     <sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/>\
                     <sheet name=\"Sheet2\" sheetId=\"2\" r:id=\"rId2\"/></sheets>\
                     <calcPr calcId=\"191029\"/></workbook>"
                ),
            ),
            (
                "xl/_rels/workbook.xml.rels",
                format!(
                    "{XML_DECL}<Relationships xmlns=\"{PKG_REL_NS}\">{}{}{}{}{}</Relationships>",
                    rel("rId1", "worksheet", "worksheets/sheet1.xml"),
                    rel("rId2", "worksheet", "worksheets/sheet2.xml"),
                    rel("rId3", "styles", "styles.xml"),
                    rel("rId4", "sharedStrings", "sharedStrings.xml"),
                    rel("rId5", "calcChain", "calcChain.xml"),
                ),
            ),
            (
                "xl/styles.xml",
                format!(
                    "{XML_DECL}<styleSheet xmlns=\"{NS_MAIN}\"><fonts count=\"1\"><font><sz val=\"11\"/>\
                     <name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill \
                     patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill>\
                     </fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/>\
                     </border></borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" \
                     fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"2\"><xf numFmtId=\"0\" \
                     fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"14\" fontId=\"0\" \
                     fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/></cellXfs>\
                     <cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/>\
                     </cellStyles></styleSheet>"
                ),
            ),
            (
                "xl/sharedStrings.xml",
                format!(
                    "{XML_DECL}<sst xmlns=\"{NS_MAIN}\" count=\"4\" uniqueCount=\"4\"><si><t>val</t></si>\
                     <si><t>when</t></si><si><t>err</t></si><si><t>old</t></si></sst>"
                ),
            ),
            (
                "xl/calcChain.xml",
                format!(
                    "{XML_DECL}<calcChain xmlns=\"{NS_MAIN}\"><c r=\"C2\" i=\"1\"/><c r=\"A4\"/></calcChain>"
                ),
            ),
            ("xl/worksheets/sheet1.xml", sheet1),
            ("xl/worksheets/sheet2.xml", sheet2),
        ];
        if let Some(rels) = sheet1_rels {
            parts.push(("xl/worksheets/_rels/sheet1.xml.rels", rels));
        }
        parts
    }

    struct Fixture {
        _dir: tempfile::TempDir,
        session: StataSession,
        path: PathBuf,
    }

    fn setup(bytes: &[u8]) -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("wb.xlsx");
        fs::write(&path, bytes).unwrap();
        let mut session = StataSession::new(dir.path());
        session
            .run_script(
                "clear\nset obs 2\ngen double d = mdy(1, 15, 2020) + _n - 1\nformat d %td\n\
                 gen x = _n * 1.5\ngen str5 s = \"new\" + string(_n)\n",
            )
            .unwrap();
        Fixture {
            _dir: dir,
            session,
            path,
        }
    }

    fn open(bytes: &[u8]) -> Xlsx<Cursor<Vec<u8>>> {
        Xlsx::new(Cursor::new(bytes.to_vec())).unwrap()
    }

    /// A workbook whose second worksheet breaks off in the middle of a cell.
    fn broken_sheet2() -> Vec<u8> {
        with_part(
            fixture("", None),
            "xl/worksheets/sheet2.xml",
            format!(
                "{XML_DECL}<worksheet xmlns=\"{NS_MAIN}\"><sheetData><row r=\"1\"><c r=\"A1\"><v>1"
            ),
        )
    }

    #[test]
    fn a_workbook_is_checked_once_until_its_contents_change() {
        let good = zip_parts(&fixture("", None));
        let mut fx = setup(&good);
        let assign = |fx: &mut Fixture, cell: &str| {
            fx.session
                .run_script(&format!("putexcel {cell} = 1\n"))
                .map_err(|e| e.to_string())
        };
        fx.session
            .run_script("putexcel set wb.xlsx, modify open sheet(\"Out\")\n")
            .unwrap();
        assert!(fx.session.readable_workbook.is_none());
        assign(&mut fx, "A1").unwrap();
        let checked = (*fx.session.readable_workbook).clone();
        assert!(checked.is_some());

        // Another program breaks the file: the next statement says so, and so does every later one.
        fs::write(&fx.path, broken_sheet2()).unwrap();
        for cell in ["A2", "A3"] {
            let err = assign(&mut fx, cell).unwrap_err();
            assert!(err.contains("could not be read"), "{err}");
        }
        assert_eq!(*fx.session.readable_workbook, checked);
        // What is known to be readable is not read again: nothing else hides the broken worksheet.
        let (_, contents) = read_workbook_file(&fx.session, &fx.path).unwrap();
        *fx.session.readable_workbook = Some(contents);
        assign(&mut fx, "A4").unwrap();

        fs::write(&fx.path, &good).unwrap();
        assign(&mut fx, "A5").unwrap();
        assert_eq!(*fx.session.readable_workbook, checked);
        fs::remove_file(&fx.path).unwrap();
        assign(&mut fx, "A6").unwrap();
        fs::write(&fx.path, &good).unwrap();
        fx.session.run_script("putexcel save\n").unwrap();
        let mut book = open(&fs::read(&fx.path).unwrap());
        let out = book.worksheet_range("Out").unwrap();
        // The refused statements stored nothing.
        assert_eq!(out.start(), Some((0, 0)));
        assert_eq!(out.end(), Some((5, 0)));
        assert_eq!(out.used_cells().count(), 4);
    }

    #[test]
    fn an_import_refuses_a_workbook_with_another_broken_sheet() {
        let mut fx = setup(&broken_sheet2());
        let path = fx.path.clone();
        for wanted in [Some("Sheet1"), Some("Sheet2"), Some("nope"), None] {
            let err = open_excel_workbook(&mut fx.session, &path, SheetsRead::One(wanted));
            let err = err.err().expect("the second worksheet is broken");
            assert!(err.to_string().contains("could not be read"), "{err}");
        }
        assert!(fx.session.readable_workbook.is_none());

        fs::write(&path, zip_parts(&fixture("", None))).unwrap();
        for (run, read) in [2, 1, 1].into_iter().enumerate() {
            let wb = open_excel_workbook(&mut fx.session, &path, SheetsRead::One(Some("Sheet2")))
                .unwrap();
            assert_eq!(wb.extents.len(), read, "worksheets read by import {run}");
            let mut whole = open(&fs::read(&path).unwrap());
            assert_eq!(wb.range, Some(whole.worksheet_range("Sheet2").unwrap()));
        }
    }

    #[test]
    fn open_mode_does_not_copy_the_stored_cells_for_each_statement() {
        let mut fx = setup(&zip_parts(&fixture("", None)));
        fx.session
            .run_script("putexcel set new.xlsx, open\n")
            .unwrap();
        let target = fx.session.putexcel_target_mut().as_mut().unwrap();
        for row in 0..200_000 {
            target.buffered_cells.insert((row, 1), OutCell::Blank);
        }
        // Minutes, not a second, when each statement copies the 200,000 cells.
        fx.session
            .run_script("forvalues i = 1/3000 {\nputexcel A`i' = `i'\n}\n")
            .unwrap();
        let target = fx.session.putexcel_target().unwrap();
        assert_eq!(target.buffered_cells.len(), 203_000);
    }

    /// Sheets with plain and other rows, changed once with the plain rows unread and once with all
    /// rows taken apart.
    #[test]
    fn unread_rows_do_not_change_what_is_written() {
        let rows = [
            "<row r=\"1\"><c r=\"A1\"><v>1</v></c><c r=\"C1\" s=\"0\" t=\"s\"><v>0</v></c></row>",
            "<row r=\"2\" spans=\"1:3\" ht=\"20\"><c r=\"B2\"/><c r=\"AB2\"></c></row>",
            "<row r=\"3\"></row>",
            "<row r=\"4\"/>",
            "<row><c r=\"D5\"><v>5</v></c></row>",
            "<row r=\"6\"><c r=\"B6\"><f>B2*2</f><v>5</v></c></row>",
            "<row r=\"6\"><c r=\"C6\"><v>7</v></c></row>",
            "<row r=\"9\"><c r=\"E9\"><v>7</v></c><c r=\"A9\"><v>7</v></c></row>",
            "<row r=\"8\"><c r=\"B8\"><v>7</v></c><c><v>8</v></c></row>",
            "<row r=\"10\"><c r=\"b10\"><v>7</v></c><c r=\"A0\"><v>8</v></c></row>",
            "<row r=\"11\"><c r=\"XFD11\" x=\"a>b\"><v>&lt;</v></c><c r=\"XFE11\"><v>1</v></c></row>",
            "<row r=\"12\"><c r=\"A12\" t=\"inlineStr\"><is><t>x</t></is></c><extLst/></row>",
            "<row r=\"13\"><!-- <c r=\"Z13\"/> --><c r=\"A13\"><v>1</v></c></row>",
            "<row r=\"14\"> <c r=\"A14\"><v>1</v></c>text</row>",
            "<rows r=\"15\"><c r=\"A15\"><v>1</v></c></rows>",
            "<!-- a comment --><row r=\"16\"><c r=\"B16\"><v>1</v></c></row>",
            "<row r=\"17\"><c r=\"A17\"><v>1</v></c>",
            "<row r=\"18\"><c r=\"A18\"><v>1</c></row>",
            "</row>",
            " ",
        ];
        let pkg = XlsxPackage {
            path: PathBuf::from("wb.xlsx"),
            bytes: Vec::new(),
            names: Vec::new(),
            edits: BTreeMap::new(),
            added: Vec::new(),
        };
        let part = "xl/worksheets/sheet1.xml";
        let (mut unread, mut left, mut refused) = (0, 0, 0);
        for first in 0..rows.len() {
            for second in 0..rows.len() {
                for third in [first, 0, 5] {
                    let xml = worksheet(&[rows[first], rows[second], rows[third]].concat(), "<x/>");
                    let whole = parse_sheet_data(&pkg, part, &xml);
                    for change in 0..20 {
                        let quick = rows_to_change(&pkg, part, &xml, |row| row == change);
                        let Some(mut quick) = quick else {
                            left += 1;
                            continue;
                        };
                        let Ok(whole) = &whole else {
                            panic!("{xml} is refused");
                        };
                        let mut whole = SheetData {
                            head: whole.head.clone(),
                            tail: whole.tail.clone(),
                            rows: whole.rows.clone(),
                        };
                        unread += quick
                            .rows
                            .values()
                            .filter(|row| row.unread.is_some())
                            .count();
                        assert_eq!(quick.render(), whole.render(), "{xml}");
                        for data in [&mut quick, &mut whole] {
                            if let Some(row) = data.rows.get_mut(&change) {
                                row.touched = true;
                                row.cells.remove(&0);
                            }
                        }
                        assert_eq!(quick.render(), whole.render(), "{xml}");
                        let formulas = |data: &SheetData| {
                            let cells = data.rows.values().flat_map(|row| row.cells.values());
                            cells.filter(|cell| cell.formula.is_some()).count()
                        };
                        assert_eq!(formulas(&quick), formulas(&whole), "{xml}");
                    }
                    refused += usize::from(whole.is_err());
                }
            }
        }
        assert!(unread > 10_000 && left > 1_000 && refused > 100);
    }

    #[test]
    fn plain_texts_are_counted_as_all_others() {
        let items = [
            "<si><t>a &amp; b</t></si>",
            "<si><t></t></si>",
            "<si><t xml:space=\"preserve\"> a</t></si>",
            "<si><r><t>a</t></r></si>",
            "<si><t>a</t><t>b</t></si>",
            "<si/>",
            "<!-- <si/> -->",
            "<extLst><si/></extLst>",
            "<si><t>open",
        ];
        for a in items {
            for b in items {
                let xml = format!("<sst count=\"1\">{}{b}{a}</sst><!-- end -->", items[2]);
                let start = root_named(&xml, "sst").unwrap();
                let Some((count, end)) = plain_items(&xml, start.1) else {
                    continue;
                };
                assert_eq!(count, child_tags(&xml, start, "si").unwrap().len(), "{xml}");
                assert_eq!(
                    element_close(&xml, start.0, start.1).unwrap().0,
                    end,
                    "{xml}"
                );
            }
            let xml = format!("<sst>{a}</sst>");
            let is_plain = plain_items(&xml, "<sst>".len()).is_some();
            assert_eq!(is_plain, items[..3].contains(&a), "{a}");
        }
        assert_eq!(plain_items("<sst>", 5), None);
    }

    /// The one-pass readers against the ones that keep every cell, on sheets as they should not be.
    #[test]
    fn sheet_bounds_do_not_depend_on_keeping_the_cells() {
        let rows = [
            "",
            "<row r=\"3\"/>",
            "<row r=\"3\"></row><row r=\"9\"><c r=\"D9\"/></row>",
            "<row><c><v>1</v></c><c r=\"F1\"><v>2</v></c><c><v>3</v></c></row><row><c/></row>",
            "<row r=\"2\"><c r=\"H2\"><v>1</v></c></row><row r=\"2\"><c r=\"B2\"><v>1</v></c></row>",
            "<row r=\"7\"><c r=\"C7\"><v>1</v></c><c r=\"A7\"><v>1</v></c></row><row r=\"4\"/><row/>",
            "<row r=\"0\"><c r=\"nope\"><v>1</v></c></row><row r='5'><c r='B5'><v>1</v></c></row>",
            "<!-- <row r=\"90\"/> --><row r=\"1\"><?c r=\"Z1\"?><c r=\"B1\" x=\"a>b\"><v>1</v></c></row>",
            "<x><row r=\"80\"><c r=\"Z80\"/></row></x><row r=\"2\"><e><c r=\"Y2\"/></e>t<c r=\"C2\"/></row>",
            "<row r=\"1\"><c r=\"A1\"><row r=\"70\"/><c r=\"X1\"/></c></row>",
            "<row r=\"1\"><c r=\"A1\"></row></c>",
            "<row r=\"1\"><c r=\"A1\"><v>1</v></c>",
            "</row>",
            "<row r=\"1\"><c r=\"A1\"/></row><",
            "<row r=\"1\"><c r=\"A1\"/></row><!-- open",
            "<row r=\"1\"><![CDATA[</row>]]><c r=\"&#66;1\"/></row>",
            "<row r=\"2\"><c r=\"B2\" s=\"1\"><v>1</v></c><c r=\"C2\"><v>1</v></c><c r=\"D2\" s=\"9\"><v>1</v></c></row><row r=\"4\"><c r=\"D4\" s=\"1\"/><c r=\"F4\"><v>1</v></c></row>",
            "<row r=\"3\"><c r=\"C3\" s=\"1\"><v>1</v></c><c r=\"A3\" s=\"1\"><v>1</v></c></row><row r=\"3\"><c r=\"C3\" s=\"1\"><v>1</v></c></row>",
        ];
        let part = "xl/worksheets/sheet1.xml";
        let mut sheets: Vec<String> = rows.iter().map(|rows| worksheet(rows, "")).collect();
        sheets.push(worksheet("", "<extLst><sheetData/>").replace("<sheetData></sheetData>", ""));
        sheets.push(worksheet("", "").replace("<sheetData></sheetData>", "<sheetData />"));
        sheets.push(worksheet(rows[2], "").replace("<worksheet ", "<sheet "));
        sheets.push(worksheet(rows[2], "").replace(NS_MAIN, "urn:other"));
        sheets.push(worksheet(rows[2], "<broken"));
        let (mut agreed, mut refused) = (0, 0);
        for xml in &sheets {
            let pkg = XlsxPackage {
                path: PathBuf::from("wb.xlsx"),
                bytes: Vec::new(),
                names: Vec::new(),
                edits: BTreeMap::new(),
                added: Vec::new(),
            };
            let kept = parse_sheet_data(&pkg, part, xml).ok().map(|data| {
                let columns = |row: &SheetRow| {
                    let mut cells = row.cells.keys();
                    let first = *cells.next()?;
                    Some((first, cells.next_back().copied().unwrap_or(first)))
                };
                let rows = data.rows.iter().map(|(&r, row)| (r, columns(row)));
                rows.collect::<BTreeMap<_, _>>()
            });
            let found = sheet_data_columns(&pkg, part, xml).map(|(rows, _)| rows);
            assert_eq!(found, kept, "{xml}");
            *(if kept.is_some() {
                &mut agreed
            } else {
                &mut refused
            }) += 1;

            let bytes = with_part(fixture("", None), part, xml.clone());
            let extent = xlsx_sheet_extent(&mut open(&bytes), "Sheet1");
            let range = open(&bytes).worksheet_range("Sheet1");
            match (xlsx_sheet_cells(&mut open(&bytes), "Sheet1"), &range) {
                (Ok((cells, styles)), Ok(range)) => {
                    assert_eq!(&cells, range, "{xml}");
                    let same = open(&bytes).worksheet_style("Sheet1").unwrap();
                    for pos in (0..12).flat_map(|r| (0..10).map(move |c| (r, c))) {
                        let style = styles.as_ref().and_then(|styles| styles.get(pos));
                        assert_eq!(style, same.get(pos), "{pos:?} in {xml}");
                    }
                }
                (cells, range) => assert_eq!(
                    cells.err().map(|e| e.to_string()),
                    range.as_ref().err().map(|e| e.to_string()),
                    "{xml}"
                ),
            }
            assert_eq!(
                extent.map_err(|e| e.to_string()),
                range.map(|r| range_rect(&r)).map_err(|e| e.to_string()),
                "{xml}"
            );
        }
        assert_eq!((agreed, refused), (15, 8));

        let far = worksheet(
            "<row r=\"1\"><c r=\"A1\"><v>1</v></c></row>\
             <row r=\"1048576\"><c r=\"XFD1048576\"><v>1</v></c></row>",
            "",
        );
        let bytes = with_part(fixture("", None), part, far);
        let err = xlsx_sheet_extent(&mut open(&bytes), "Sheet1").unwrap_err();
        let same = open(&bytes).worksheet_range("Sheet1").unwrap_err();
        assert_eq!(err.to_string(), same.to_string());
    }

    #[test]
    fn modify_sheet2_of_1904_workbook_preserves_sheet1_formulas_errors_and_epoch() {
        let original = zip_parts(&fixture("", None));
        let mut fx = setup(&original);
        fx.session
            .run_script(
                "export excel using \"wb.xlsx\", sheet(\"Sheet2\", modify) firstrow(variables)\n",
            )
            .unwrap();
        let out = fs::read(&fx.path).unwrap();

        // Untouched parts are byte-identical, in the original order.
        for name in [
            "xl/worksheets/sheet1.xml",
            "xl/workbook.xml",
            "xl/_rels/workbook.xml.rels",
            "[Content_Types].xml",
            "xl/calcChain.xml",
            "_rels/.rels",
        ] {
            assert_eq!(part(&out, name), part(&original, name), "{name}");
        }
        assert_eq!(part_names(&out), part_names(&original));
        assert!(
            part(&out, "xl/workbook.xml")
                .unwrap()
                .contains("date1904=\"1\"")
        );

        let mut wb = open(&out);
        assert!(wb.sheet_names() == ["Sheet1", "Sheet2"]);
        let formulas = wb.worksheet_formula("Sheet1").unwrap();
        assert_eq!(
            formulas.get_value((3, 0)).map(String::as_str),
            Some("SUM(A2:A3)")
        );
        assert_eq!(formulas.get_value((1, 2)).map(String::as_str), Some("1/0"));
        let sheet1 = wb.worksheet_range("Sheet1").unwrap();
        assert_eq!(
            sheet1.get_value((1, 2)),
            Some(&Data::Error(CellErrorType::Div0))
        );
        match sheet1.get_value((1, 1)) {
            Some(Data::DateTime(dt)) => assert_eq!(dt.as_f64(), 42_383.0),
            other => panic!("Sheet1!B2 must stay a 1904 date cell: {other:?}"),
        }

        // Sheet2: new header and values; the date uses the 1904 epoch; E5 survives `modify`.
        let sheet2 = wb.worksheet_range("Sheet2").unwrap();
        assert_eq!(
            sheet2.get_value((0, 0)),
            Some(&Data::String("d".to_string()))
        );
        assert_eq!(
            sheet2.get_value((0, 2)),
            Some(&Data::String("s".to_string()))
        );
        match sheet2.get_value((1, 0)) {
            Some(Data::DateTime(dt)) => assert_eq!(dt.as_f64(), 21_929.0 + 20_454.0),
            other => panic!("Sheet2!A2 must be a 1904 date serial: {other:?}"),
        }
        assert_eq!(sheet2.get_value((2, 1)), Some(&Data::Float(3.0)));
        assert_eq!(
            sheet2.get_value((2, 2)),
            Some(&Data::String("new2".to_string()))
        );
        assert_eq!(sheet2.get_value((4, 4)), Some(&Data::Float(99.0)));
        let sst = part(&out, "xl/sharedStrings.xml").unwrap();
        assert!(sst.contains("uniqueCount=\"9\""), "{sst}");
        // 4 references + 5 written - 1 overwritten (`Sheet2!A1`, a shared string).
        assert!(sst.contains(" count=\"8\""), "{sst}");
        let styles = part(&out, "xl/styles.xml").unwrap();
        assert!(styles.contains("<cellXfs count=\"3\">"), "{styles}");
        assert!(
            !part(&out, "xl/worksheets/sheet2.xml")
                .unwrap()
                .contains("spans=")
        );

        // Both engines decode the dates back through the workbook's epoch.
        fx.session
            .run_script("import excel \"wb.xlsx\", sheet(\"Sheet2\") firstrow clear\n")
            .unwrap();
        let d = fx.session.dataset().variable("d").unwrap();
        assert_eq!(d.data().get_num(0), Some(StataNum::Finite(21_929.0)));
        assert_eq!(d.data().get_num(1), Some(StataNum::Finite(21_930.0)));
    }

    #[test]
    fn replace_sheet_with_formulas_drops_only_the_stale_calc_chain() {
        let original = zip_parts(&fixture("", None));
        let mut fx = setup(&original);
        fx.session
            .run_script("export excel x using \"wb.xlsx\", sheet(\"Sheet1\", replace)\n")
            .unwrap();
        let out = fs::read(&fx.path).unwrap();
        assert!(part(&out, "xl/calcChain.xml").is_none());
        assert!(
            !part(&out, "xl/_rels/workbook.xml.rels")
                .unwrap()
                .contains("calcChain")
        );
        assert!(
            !part(&out, "[Content_Types].xml")
                .unwrap()
                .contains("calcChain")
        );
        assert_eq!(
            part(&out, "xl/worksheets/sheet2.xml"),
            part(&original, "xl/worksheets/sheet2.xml")
        );
        let mut wb = open(&out);
        let sheet1 = wb.worksheet_range("Sheet1").unwrap();
        assert_eq!(sheet1.get_value((0, 0)), Some(&Data::Float(1.5)));
        assert_eq!(sheet1.get_value((1, 0)), Some(&Data::Float(3.0)));
        assert_eq!(sheet1.get_size(), (2, 1));
        assert!(wb.worksheet_formula("Sheet1").unwrap().is_empty());
    }

    #[test]
    fn new_sheet_is_registered_without_touching_existing_parts() {
        let original = zip_parts(&fixture("", None));
        let mut fx = setup(&original);
        fx.session
            .run_script(
                "export excel s d using \"wb.xlsx\", sheet(\"Fresh & New\", modify) cell(B2)\n",
            )
            .unwrap();
        let out = fs::read(&fx.path).unwrap();
        for name in [
            "xl/worksheets/sheet1.xml",
            "xl/worksheets/sheet2.xml",
            "xl/calcChain.xml",
        ] {
            assert_eq!(part(&out, name), part(&original, name), "{name}");
        }
        let workbook = part(&out, "xl/workbook.xml").unwrap();
        assert!(workbook.contains("date1904=\"1\""));
        assert!(
            workbook.contains("<sheet name=\"Fresh &amp; New\" sheetId=\"3\" r:id=\"rId6\"/>"),
            "{workbook}"
        );
        assert!(
            part(&out, "[Content_Types].xml")
                .unwrap()
                .contains("/xl/worksheets/sheet3.xml")
        );
        let mut wb = open(&out);
        assert_eq!(wb.sheet_names(), ["Sheet1", "Sheet2", "Fresh & New"]);
        let fresh = wb.worksheet_range("Fresh & New").unwrap();
        assert_eq!(fresh.start(), Some((1, 1)));
        assert_eq!(
            fresh.get_value((1, 1)),
            Some(&Data::String("new1".to_string()))
        );
        match fresh.get_value((2, 2)) {
            Some(Data::DateTime(dt)) => assert_eq!(dt.as_f64(), 21_930.0 + 20_454.0),
            other => panic!("date cell expected: {other:?}"),
        }
    }

    #[test]
    fn unsafe_workbooks_fail_before_the_file_is_changed() {
        let cases: Vec<(&str, Vec<u8>, &str)> = vec![
            (
                "not a package",
                b"\xD0\xCF\x11\xE0 encrypted CFB container".to_vec(),
                "Sheet1",
            ),
            (
                "external OLE link on the target sheet",
                zip_parts(&fixture(
                    "",
                    Some(format!(
                        "{XML_DECL}<Relationships xmlns=\"{PKG_REL_NS}\"><Relationship Id=\"rId1\" \
                         Type=\"{NS_REL}/oleObject\" Target=\"file:///C:/x.xls\" TargetMode=\"External\"/>\
                         </Relationships>"
                    )),
                )),
                "Sheet1",
            ),
        ];
        for (what, bytes, sheet) in cases {
            let mut fx = setup(&bytes);
            let err = fx
                .session
                .run_script(&format!(
                    "export excel x using \"wb.xlsx\", sheet(\"{sheet}\", modify)\n"
                ))
                .expect_err(what);
            assert_eq!(err.rc(), 603, "{what}: {err}");
            assert_eq!(
                fs::read(&fx.path).unwrap(),
                bytes,
                "{what}: file must be unchanged"
            );
        }

        // Overwriting part of an array formula, or a shared formula's anchor, is refused.
        let mut parts = fixture("", None);
        let sheet = worksheet(
            "<row r=\"1\"><c r=\"A1\"><f t=\"array\" ref=\"A1:A3\">ROW(1:3)</f><v>1</v></c></row>\
             <row r=\"2\"><c r=\"A2\"><v>2</v></c></row><row r=\"3\"><c r=\"A3\"><v>3</v></c></row>\
             <row r=\"4\"><c r=\"B4\"><f t=\"shared\" ref=\"B4:B5\" si=\"0\">A1*2</f><v>2</v></c></row>\
             <row r=\"5\"><c r=\"B5\"><f t=\"shared\" si=\"0\"/><v>4</v></c></row>",
            "",
        );
        parts.retain(|(n, _)| *n != "xl/worksheets/sheet1.xml");
        parts.push(("xl/worksheets/sheet1.xml", sheet));
        let bytes = zip_parts(&parts);
        for (cell, what) in [("A2", "array formula"), ("B4", "shared formula anchor")] {
            let mut fx = setup(&bytes);
            let err = fx
                .session
                .run_script(&format!(
                    "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell({cell})\n"
                ))
                .expect_err(what);
            assert_eq!(err.rc(), 603, "{what}: {err}");
            assert_eq!(fs::read(&fx.path).unwrap(), bytes, "{what}");
        }
        // Covering the whole array range (and both shared cells) is fine.
        let mut fx = setup(&bytes);
        fx.session
            .run_script(
                "set obs 3\nreplace x = 7 in 3\nexport excel x using \"wb.xlsx\", sheet(\"Sheet1\", modify)\n\
                 export excel x using \"wb.xlsx\" in 1/2, sheet(\"Sheet1\", modify) cell(B4)\n",
            )
            .unwrap();
        let mut wb = open(&fs::read(&fx.path).unwrap());
        assert!(wb.worksheet_formula("Sheet1").unwrap().is_empty());
    }

    #[test]
    fn rows_and_cells_without_references_keep_their_positions() {
        let mut parts = fixture("", None);
        let sheet = worksheet(
            "<row><c t=\"s\"><v>0</v></c><c><v>7</v></c></row><row><c><v>8</v></c></row>",
            "",
        );
        parts.retain(|(n, _)| *n != "xl/worksheets/sheet1.xml");
        parts.push(("xl/worksheets/sheet1.xml", sheet));
        let mut fx = setup(&zip_parts(&parts));
        fx.session
            .run_script(
                "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(C1)\n",
            )
            .unwrap();
        let mut wb = open(&fs::read(&fx.path).unwrap());
        let sheet1 = wb.worksheet_range("Sheet1").unwrap();
        assert_eq!(
            sheet1.get_value((0, 0)),
            Some(&Data::String("val".to_string()))
        );
        assert_eq!(sheet1.get_value((0, 1)), Some(&Data::Float(7.0)));
        assert_eq!(sheet1.get_value((0, 2)), Some(&Data::Float(1.5)));
        assert_eq!(sheet1.get_value((1, 0)), Some(&Data::Float(8.0)));
    }

    /// `(count, uniqueCount)` of the workbook's `<sst>` and the number of `t="s"` cells on its
    /// two sheets.
    fn sst_counts(bytes: &[u8]) -> (usize, usize, usize) {
        let sst = part(bytes, "xl/sharedStrings.xml").unwrap();
        let (s, e) = find_tag(&sst, "sst", 0).unwrap();
        let attr = |n| tag_attr(&sst[s..e], n).unwrap().parse::<usize>().unwrap();
        let refs = ["xl/worksheets/sheet1.xml", "xl/worksheets/sheet2.xml"]
            .iter()
            .map(|p| part(bytes, p).unwrap().matches("t=\"s\"").count())
            .sum();
        (attr("count"), attr("uniqueCount"), refs)
    }

    fn with_part(
        mut parts: Vec<(&'static str, String)>,
        name: &'static str,
        body: String,
    ) -> Vec<u8> {
        parts.retain(|(n, _)| *n != name);
        parts.push((name, body));
        zip_parts(&parts)
    }

    #[test]
    fn sst_count_tracks_overwritten_shared_string_cells() {
        // Replacing the sole string cell must leave count = 1 (it was 2).
        let mut parts = fixture("", None);
        parts.retain(|(n, _)| *n != "xl/worksheets/sheet2.xml");
        parts.push((
            "xl/worksheets/sheet2.xml",
            worksheet("<row r=\"5\"><c r=\"E5\"><v>99</v></c></row>", ""),
        ));
        parts.retain(|(n, _)| *n != "xl/worksheets/sheet1.xml");
        parts.push((
            "xl/worksheets/sheet1.xml",
            worksheet(
                "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\"><v>1</v></c></row>",
                "",
            ),
        ));
        let sole = with_part(
            parts,
            "xl/sharedStrings.xml",
            format!(
                "{XML_DECL}<sst xmlns=\"{NS_MAIN}\" count=\"1\" uniqueCount=\"1\"><si><t>only</t></si></sst>"
            ),
        );
        assert_eq!(sst_counts(&sole), (1, 1, 1));
        let mut fx = setup(&sole);
        fx.session
            .run_script(
                "export excel s using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(A1)\n",
            )
            .unwrap();
        assert_eq!(sst_counts(&fs::read(&fx.path).unwrap()), (1, 2, 1));
        // A number over the (new) sole string: no reference left; no item is added.
        fx.session
            .run_script(
                "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(A1)\n",
            )
            .unwrap();
        assert_eq!(sst_counts(&fs::read(&fx.path).unwrap()), (0, 2, 0));

        // Two string cells replaced by numbers, then one by a new string; `replace` clears all.
        let mut fx = setup(&zip_parts(&fixture("", None)));
        assert_eq!(sst_counts(&fs::read(&fx.path).unwrap()), (4, 4, 4));
        fx.session
            .run_script(
                "export excel x d using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(A1)\n",
            )
            .unwrap();
        assert_eq!(sst_counts(&fs::read(&fx.path).unwrap()), (2, 4, 2));
        fx.session
            .run_script(
                "export excel s using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(C1)\n",
            )
            .unwrap();
        assert_eq!(sst_counts(&fs::read(&fx.path).unwrap()), (2, 5, 2));
        fx.session
            .run_script("export excel x using \"wb.xlsx\", sheet(\"Sheet1\", replace)\n")
            .unwrap();
        assert_eq!(sst_counts(&fs::read(&fx.path).unwrap()), (1, 5, 1));
    }

    /// `Sheet1` row 1: a date-styled number (`s="1"`), a `0.000` number and a `0.000` string
    /// (`s="2"`), an unstyled number, and a row-level `<extLst>`.
    fn styled_fixture() -> Vec<u8> {
        let parts = fixture("", None);
        let parts = {
            let mut p = parts;
            p.retain(|(n, _)| *n != "xl/styles.xml");
            p.push((
                "xl/styles.xml",
                format!(
                    "{XML_DECL}<styleSheet xmlns=\"{NS_MAIN}\"><numFmts count=\"1\"><numFmt numFmtId=\"164\" \
                     formatCode=\"0.000\"/></numFmts><fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/>\
                     </font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts><fills count=\"2\">\
                     <fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/>\
                     </fill></fills><borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border>\
                     </borders><cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/>\
                     </cellStyleXfs><cellXfs count=\"3\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" \
                     xfId=\"0\"/><xf numFmtId=\"14\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" \
                     applyNumberFormat=\"1\"/><xf numFmtId=\"164\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" \
                     applyNumberFormat=\"1\" applyFont=\"1\"/></cellXfs><cellStyles count=\"1\"><cellStyle \
                     name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>"
                ),
            ));
            p
        };
        with_part(
            parts,
            "xl/worksheets/sheet1.xml",
            worksheet(
                "<row r=\"1\" ht=\"18\" customHeight=\"1\"><c r=\"A1\" s=\"1\"><v>1</v></c>\
                 <c r=\"B1\" s=\"2\"><v>2.5</v></c><c r=\"C1\" s=\"2\" t=\"s\"><v>0</v></c>\
                 <c r=\"D1\"><v>3</v></c><extLst><ext uri=\"{rustata-row-ext}\"><foo bar=\"1\"/></ext>\
                 </extLst></row><row r=\"2\"><c r=\"A2\"><v>4</v></c></row>",
                "",
            ),
        )
    }

    const ROW_EXT: &str =
        "<extLst><ext uri=\"{rustata-row-ext}\"><foo bar=\"1\"/></ext></extLst></row>";

    #[test]
    fn keepcellfmt_keeps_overwritten_cell_styles_like_stata() {
        // Under `keepcellfmt` a non-date number
        // keeps the overwritten cell's style (`s`, including the default of an unstyled cell);
        // a date always takes its date style; a string keeps the cell's style with or without
        // `keepcellfmt`. Without it a number takes its own format (none for %9.0g).
        let mut fx = setup(&styled_fixture());
        fx.session
            .run_script(
                "export excel x d s using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(A1) keepcellfmt\n\
                 export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(D1) keepcellfmt\n",
            )
            .unwrap();
        let out = fs::read(&fx.path).unwrap();
        let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains("<c r=\"A1\" s=\"1\"><v>1.5</v></c>"),
            "{sheet}"
        );
        let b1 = &sheet[sheet.find("<c r=\"B1\"").unwrap()..];
        let b1_style: usize = tag_attr(&b1[..b1.find('>').unwrap() + 1], "s")
            .unwrap()
            .parse()
            .unwrap();
        let styles = part(&out, "xl/styles.xml").unwrap();
        let (xs, xe) = find_tag(&styles, "cellXfs", 0).unwrap();
        let xfs = all_tags(&styles, "xf", xe, styles.len());
        let b1_xf = &styles[xfs[b1_style].0..xfs[b1_style].1];
        assert_eq!(
            tag_attr(b1_xf, "numFmtId").as_deref(),
            Some("14"),
            "{}",
            &styles[xs..]
        );
        assert!(sheet.contains("<c r=\"C1\" s=\"2\" t=\"s\">"), "{sheet}");
        assert!(sheet.contains("<c r=\"D1\"><v>1.5</v></c>"), "{sheet}");

        // Without `keepcellfmt`: the number drops the date style; a string still keeps `s="2"`.
        let mut fx = setup(&styled_fixture());
        fx.session
            .run_script(
                "export excel x s using \"wb.xlsx\" in 2, sheet(\"Sheet1\", modify) cell(B1)\n",
            )
            .unwrap();
        let sheet = part(&fs::read(&fx.path).unwrap(), "xl/worksheets/sheet1.xml").unwrap();
        assert!(sheet.contains("<c r=\"B1\"><v>3</v></c>"), "{sheet}");
        assert!(sheet.contains("<c r=\"C1\" s=\"2\" t=\"s\">"), "{sheet}");
    }

    #[test]
    fn rewritten_rows_keep_unknown_children_verbatim() {
        // `<row><extLst>...</extLst></row>` (and any other non-cell child)
        // survives a rewrite of that row's cells, after the cells and with the row attributes.
        let mut fx = setup(&styled_fixture());
        fx.session
            .run_script(
                "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(B1)\n\
                 export excel s using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(F1)\n",
            )
            .unwrap();
        let sheet = part(&fs::read(&fx.path).unwrap(), "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains(&format!(
                "<c r=\"D1\"><v>3</v></c><c r=\"F1\" t=\"s\"><v>4</v></c>{ROW_EXT}"
            )),
            "{sheet}"
        );
        assert!(
            sheet.contains("<row r=\"1\" ht=\"18\" customHeight=\"1\">"),
            "{sheet}"
        );
        assert_eq!(sheet.matches("<extLst>").count(), 1);
        // A comment child is kept too, and an untouched row stays verbatim.
        let parts = fixture("", None);
        let commented = with_part(
            parts,
            "xl/worksheets/sheet1.xml",
            worksheet(
                "<row r=\"1\"><c r=\"A1\"><v>1</v></c><!-- note --></row><row r=\"3\"><extLst/></row>",
                "",
            ),
        );
        let mut fx = setup(&commented);
        fx.session
            .run_script(
                "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(B1)\n",
            )
            .unwrap();
        let sheet = part(&fs::read(&fx.path).unwrap(), "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet.contains("<row r=\"1\"><c r=\"A1\"><v>1</v></c><c r=\"B1\"><v>1.5</v></c><!-- note --></row><row r=\"3\"><extLst/></row>"),
            "{sheet}"
        );
    }

    /// Modify `Sheet1` (rows `rows`) with `script`, returning the rewritten sheet XML and the
    /// workbook.
    fn modify_rows(rows: &str, script: &str) -> (String, Xlsx<Cursor<Vec<u8>>>) {
        let bytes = with_part(
            fixture("", None),
            "xl/worksheets/sheet1.xml",
            worksheet(rows, ""),
        );
        let mut fx = setup(&bytes);
        fx.session.run_script(script).unwrap();
        let out = fs::read(&fx.path).unwrap();
        (part(&out, "xl/worksheets/sheet1.xml").unwrap(), open(&out))
    }

    #[test]
    fn nested_same_name_row_extensions_survive_cell_updates_verbatim() {
        // P1 (a): an `<extLst>` nested within the row's `<extLst>` used to end
        // the outer element at the inner `</extLst>`, so `export excel, modify` failed r(603).
        const EXT: &str = "<extLst><ext uri=\"urn:test\"><extLst><item val=\"1\"/></extLst>\
                           </ext></extLst>";
        let (sheet, mut wb) = modify_rows(
            &format!(
                "<row r=\"1\"><c r=\"A1\"><v>1</v></c>{EXT}</row><row r=\"2\"><c r=\"A2\"><v>2</v></c></row>"
            ),
            "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(B1)\n\
             export excel s using \"wb.xlsx\" in 2, sheet(\"Sheet1\", modify) cell(C1)\n",
        );
        assert!(
            sheet.contains(&format!(
                "<row r=\"1\"><c r=\"A1\"><v>1</v></c><c r=\"B1\"><v>1.5</v></c>\
                 <c r=\"C1\" t=\"s\"><v>4</v></c>{EXT}</row><row r=\"2\"><c r=\"A2\"><v>2</v></c></row>"
            )),
            "{sheet}"
        );
        assert_eq!(sheet.matches(EXT).count(), 1, "{sheet}");
        let range = wb.worksheet_range("Sheet1").unwrap();
        assert_eq!(range.get_value((0, 1)), Some(&Data::Float(1.5)));
        assert_eq!(
            range.get_value((0, 2)),
            Some(&Data::String("new2".to_string()))
        );
        assert_eq!(range.get_value((1, 0)), Some(&Data::Float(2.0)));
    }

    #[test]
    fn row_level_processing_instructions_comments_and_cdata_survive_cell_updates_verbatim() {
        // P1 (b): a processing instruction inside `<row>` (whose quoted `>` and
        // `?>` terminator are not a tag end), a comment holding `</extLst>` or `</row>`, and a
        // CDATA section holding tag-like text used to make `export excel, modify` fail r(603).
        const NODES: &str = "<?custom-pi attr=\">\"?><!-- </extLst> --><!-- </row> -->\
                             <![CDATA[</row><c r=\"Z9\"><v>9</v></c>]]>\
                             <extLst><ext uri=\"urn:x\" note='a > b &quot;q&quot;'/></extLst>";
        let rows = format!(
            "<!-- lead </sheetData> --><row r=\"1\"><c r=\"A1\"><v>1</v></c>{NODES}</row>\
             <?between rows?><row r=\"2\"><c r=\"A2\"><v>2</v></c></row><!-- trailing <row> -->"
        );
        let (sheet, mut wb) = modify_rows(
            &rows,
            "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(B1)\n\
             export excel x using \"wb.xlsx\" in 2, sheet(\"Sheet1\", modify) cell(B2)\n",
        );
        assert!(
            sheet.contains(&format!(
                "<sheetData><!-- lead </sheetData> --><row r=\"1\"><c r=\"A1\"><v>1</v></c>\
                 <c r=\"B1\"><v>1.5</v></c>{NODES}</row><?between rows?><row r=\"2\">\
                 <c r=\"A2\"><v>2</v></c><c r=\"B2\"><v>3</v></c></row><!-- trailing <row> -->\
                 </sheetData>"
            )),
            "{sheet}"
        );
        assert_eq!(sheet.matches(NODES).count(), 1, "{sheet}");
        let range = wb.worksheet_range("Sheet1").unwrap();
        assert_eq!(range.get_value((0, 1)), Some(&Data::Float(1.5)));
        assert_eq!(range.get_value((1, 1)), Some(&Data::Float(3.0)));

        // `replace` clears the cells but keeps every non-cell node, in place.
        let (sheet, _) = modify_rows(
            &rows,
            "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", replace)\n",
        );
        assert!(
            sheet.contains(&format!(
                "<sheetData><!-- lead </sheetData> --><row r=\"1\"><c r=\"A1\"><v>1.5</v></c>\
                 {NODES}</row><?between rows?><!-- trailing <row> --></sheetData>"
            )),
            "{sheet}"
        );
    }

    /// Every structural lookup is a depth-aware markup scan from byte 0
    /// (comments, processing instructions and CDATA skipped whole; nested copies ignored), so a
    /// decoy `<!-- <sheetData/> -->` before the real `<sheetData>` (or a commented `<dimension>`,
    /// or one nested in an `extLst`) is never taken: `export excel, modify` writes A1 = 2 and
    /// leaves every decoy byte-identical.
    #[test]
    fn decoy_sheet_markup_never_hijacks_sheet_data_or_dimension() {
        // (comment / PI decoys, checked through an independent reader too; nested decoys,
        // which that third-party reader itself mistakes for the real element, checked on XML).
        for (decoys, independent_read) in [
            (
                "<!-- <sheetData/> --><?pi <sheetData/>?><!-- <dimension ref=\"Z9\"/> -->",
                true,
            ),
            (
                "<!-- <sheetData/> --><sheetPr><extLst><ext uri=\"urn:x\"><sheetData/>\
                 <dimension ref=\"Z1\"/></ext></extLst></sheetPr><!-- <dimension ref=\"Z9\"/> -->",
                false,
            ),
        ] {
            let sheet1 = format!(
                "{XML_DECL}<!-- <worksheet> --><worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\">\
                 {decoys}<dimension ref=\"A1\"/><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row>\
                 </sheetData></worksheet>"
            );
            let bytes = with_part(fixture("", None), "xl/worksheets/sheet1.xml", sheet1);
            let mut fx = setup(&bytes);
            fx.session
                .run_script(
                    "replace x = 2 in 1\n\
                     export excel x using \"wb.xlsx\", sheet(\"Sheet1\", modify) cell(A1)\n",
                )
                .unwrap();
            let out = fs::read(&fx.path).unwrap();
            let sheet = part(&out, "xl/worksheets/sheet1.xml").unwrap();
            assert!(
                sheet.contains(&format!(
                    "{decoys}<dimension ref=\"A1:A2\"/><sheetData><row r=\"1\"><c r=\"A1\"><v>2</v></c></row>"
                )),
                "{sheet}"
            );
            assert_eq!(sheet.matches(decoys).count(), 1, "{sheet}");
            if independent_read {
                let range = open(&out).worksheet_range("Sheet1").unwrap();
                assert_eq!(range.get_value((0, 0)), Some(&Data::Float(2.0)));
                assert_eq!(range.get_value((1, 0)), Some(&Data::Float(3.0)));
            }
        }
    }

    /// P1 (audit of every raw `.find("<...")`): `<workbook>`'s `<workbookPr>` /
    /// `<sheets>` / `<sheet>`, `<sst>`'s `<si>`, `<Relationships>`, `<Types>`' `<Override>` and the
    /// `</...>` insertion points are all located structurally. Decoys: a commented ghost
    /// `<sheets>` (sheetId 99), a `<workbookPr date1904="1"/>` nested in an `extLst` (the
    /// workbook is 1900-based: no direct `<workbookPr>`), a commented `<si>`, a commented
    /// `<Override>` for the very part being added, and trailing `<!-- </sheets> -->`,
    /// `<!-- </Relationships> -->`, `<!-- </Types> -->` and `<!-- </sst> -->` comments after
    /// the document element (which a textual `rfind` would have written into).
    #[test]
    fn decoy_package_markup_never_hijacks_workbook_rels_types_or_sst() {
        let mut parts = fixture("", None);
        let replace =
            |parts: &mut Vec<(&'static str, String)>, name: &'static str, body: String| {
                parts.retain(|(n, _)| *n != name);
                parts.push((name, body));
            };
        replace(
            &mut parts,
            "xl/workbook.xml",
            format!(
                "{XML_DECL}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\">\
                 <!-- <workbookPr date1904=\"1\"/> --><!-- <sheets><sheet name=\"Ghost\" \
                 sheetId=\"99\" r:id=\"rId9\"/></sheets> --><sheets>\
                 <sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/>\
                 <sheet name=\"Sheet2\" sheetId=\"2\" r:id=\"rId2\"/></sheets>\
                 <calcPr calcId=\"191029\"/><extLst><ext uri=\"urn:x\">\
                 <workbookPr date1904=\"1\"/></ext></extLst></workbook><!-- </sheets> -->"
            ),
        );
        let rels = part_text_of(&parts, "xl/_rels/workbook.xml.rels") + "<!-- </Relationships> -->";
        replace(&mut parts, "xl/_rels/workbook.xml.rels", rels);
        let types = part_text_of(&parts, "[Content_Types].xml").replace(
            "</Types>",
            &format!(
                "<!-- <Override PartName=\"/xl/worksheets/sheet3.xml\" ContentType=\"{CT_WORKSHEET}\"/> --></Types><!-- </Types> -->"
            ),
        );
        replace(&mut parts, "[Content_Types].xml", types);
        let sst = part_text_of(&parts, "xl/sharedStrings.xml").replace(
            "<si><t>val</t></si>",
            "<!-- <si><t>ghost</t></si> --><si><t>val</t></si>",
        ) + "<!-- </sst> -->";
        replace(&mut parts, "xl/sharedStrings.xml", sst);
        let original = zip_parts(&parts);
        let mut fx = setup(&original);
        fx.session
            .run_script(
                "export excel s d using \"wb.xlsx\" in 1, sheet(\"Fresh\", modify) cell(A1)\n\
                 export excel s using \"wb.xlsx\" in 2, sheet(\"Sheet1\", modify) cell(D1)\n",
            )
            .unwrap();
        let out = fs::read(&fx.path).unwrap();
        let workbook = part(&out, "xl/workbook.xml").unwrap();
        assert!(
            workbook.contains(
                "<sheet name=\"Sheet2\" sheetId=\"2\" r:id=\"rId2\"/><sheet name=\"Fresh\" sheetId=\"3\" r:id=\"rId6\"/></sheets>"
            ),
            "{workbook}"
        );
        assert!(
            workbook.ends_with("</workbook><!-- </sheets> -->"),
            "{workbook}"
        );
        let rels = part(&out, "xl/_rels/workbook.xml.rels").unwrap();
        assert!(
            rels.contains("rId6") && rels.ends_with("</Relationships><!-- </Relationships> -->"),
            "{rels}"
        );
        let types = part(&out, "[Content_Types].xml").unwrap();
        assert!(
            types.contains(&format!(
                "--><Override PartName=\"/xl/worksheets/sheet3.xml\" ContentType=\"{CT_WORKSHEET}\"/></Types><!-- </Types> -->"
            )),
            "{types}"
        );
        let sst = part(&out, "xl/sharedStrings.xml").unwrap();
        assert!(
            sst.contains(
                "<si><t>old</t></si><si><t>new1</t></si><si><t>new2</t></si></sst><!-- </sst> -->"
            ),
            "{sst}"
        );
        let mut wb = open(&out);
        assert_eq!(wb.sheet_names(), ["Sheet1", "Sheet2", "Fresh"]);
        // The ghost `<si>` is not an item: `new2` is shared string 5 (val, when, err, old, new1).
        let sheet1 = part(&out, "xl/worksheets/sheet1.xml").unwrap();
        assert!(
            sheet1.contains("<c r=\"D1\" t=\"s\"><v>5</v></c>"),
            "{sheet1}"
        );
        // No direct `<workbookPr date1904>`: dates are 1900-based (2020-01-15 = 43845).
        let fresh = wb.worksheet_range("Fresh").unwrap();
        match fresh.get_value((0, 1)) {
            Some(Data::DateTime(dt)) => assert_eq!(dt.as_f64(), 43_845.0),
            other => panic!("date cell expected: {other:?}"),
        }
    }

    /// a table's range is read from its `<table>` document element and a
    /// pivot table's from `<pivotTableDefinition>`'s `<location>` child, never from a commented
    /// or nested decoy: a write into the REAL range is refused (before, a decoy range far away
    /// let it through and clobber the table).
    #[test]
    fn decoy_table_ranges_never_hide_a_real_table_overlap() {
        let sheet_rels = format!(
            "{XML_DECL}<Relationships xmlns=\"{PKG_REL_NS}\">{}{}</Relationships>",
            rel("rId1", "table", "../tables/table1.xml"),
            rel("rId2", "pivotTable", "../pivotTables/pivotTable1.xml"),
        );
        let table = format!(
            "{XML_DECL}<!-- <table ref=\"Z1:Z2\"/> --><table xmlns=\"{NS_MAIN}\" id=\"1\" \
             name=\"T\" displayName=\"T\" ref=\"F1:G2\"><autoFilter ref=\"F1:G2\"/></table>"
        );
        let pivot = format!(
            "{XML_DECL}<pivotTableDefinition xmlns=\"{NS_MAIN}\" name=\"P\" cacheId=\"1\">\
             <!-- <location ref=\"Z5:Z6\"/> --><extLst><ext uri=\"urn:x\"><location ref=\"Z7:Z8\"/>\
             </ext></extLst><location ref=\"H1:H2\" firstHeaderRow=\"1\" firstDataRow=\"1\" \
             firstDataCol=\"1\"/></pivotTableDefinition>"
        );
        let mut parts = fixture("", Some(sheet_rels));
        parts.push(("xl/tables/table1.xml", table));
        parts.push(("xl/pivotTables/pivotTable1.xml", pivot));
        let bytes = zip_parts(&parts);
        for (cell, what) in [("G2", "table"), ("H1", "pivot table")] {
            let mut fx = setup(&bytes);
            let err = fx
                .session
                .run_script(&format!(
                    "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell({cell})\n"
                ))
                .expect_err(what);
            assert_eq!(err.rc(), 603, "{what}: {err}");
            assert!(
                err.to_string().contains(&format!("overlap a {what}")),
                "{err}"
            );
            assert_eq!(fs::read(&fx.path).unwrap(), bytes, "{what}: unchanged");
        }
        // Control: a write away from both real ranges is admitted.
        let mut fx = setup(&bytes);
        fx.session
            .run_script(
                "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(J1)\n",
            )
            .unwrap();
    }

    fn part_text_of(parts: &[(&'static str, String)], name: &str) -> String {
        parts
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, body)| body.clone())
            .unwrap()
    }

    #[test]
    fn malformed_row_content_is_refused_before_the_file_is_changed() {
        for rows in [
            // Mis-nested, unterminated nested element, unterminated PI/comment/CDATA, a stray end
            // tag, a `<` that starts no construct, a document type declaration.
            "<row r=\"1\"><extLst><ext></extLst></ext></row>",
            "<row r=\"1\"><extLst><extLst></extLst></row>",
            "<row r=\"1\"><?pi never closed></row>",
            "<row r=\"1\"><!-- never closed </row>",
            "<row r=\"1\"><![CDATA[ never closed </row>",
            "<row r=\"1\"><c r=\"A1\"><v>1</v></c></c></row>",
            "<row r=\"1\">< c/></row>",
            "<row r=\"1\"><!DOCTYPE x></row>",
            "<row r=\"1\"><c r=\"A1\"><v>1</v></c>",
        ] {
            let bytes = with_part(
                fixture("", None),
                "xl/worksheets/sheet1.xml",
                worksheet(rows, ""),
            );
            let mut fx = setup(&bytes);
            let err = fx
                .session
                .run_script(
                    "export excel x using \"wb.xlsx\" in 1, sheet(\"Sheet1\", modify) cell(B1)\n",
                )
                .expect_err(rows);
            assert_eq!(err.rc(), 603, "{rows}: {err}");
            assert_eq!(fs::read(&fx.path).unwrap(), bytes, "{rows}");
        }
    }

    #[test]
    fn depth_aware_scanner_skips_quotes_comments_instructions_and_cdata() {
        let xml = "<a x=\">\" y='</a>'><a><b/></a><!-- </a> --><?pi </a> ?>\
                   <![CDATA[</a>]]><b z=\"/>\"></b></a ><tail/>";
        let (s, e) = find_tag(xml, "a", 0).unwrap();
        assert_eq!(&xml[s..e], "<a x=\">\" y='</a>'>");
        let (cs, ce) = element_close(xml, s, e).unwrap();
        assert_eq!(&xml[cs..ce], "</a >");
        assert_eq!(&xml[ce..], "<tail/>");
        assert_eq!(element_span(xml, "a", s, e), Some((s, ce)));
        assert_eq!(element_span(xml, "b", s, e), None);
        // Every construct, in order.
        let mut kinds = Vec::new();
        let mut pos = e;
        while let Some((kind, ks, ke)) = next_markup(xml, pos, xml.len()).unwrap() {
            kinds.push((kind, &xml[ks..ke]));
            pos = ke;
        }
        assert_eq!(
            kinds,
            vec![
                (Markup::Start { empty: false }, "<a>"),
                (Markup::Start { empty: true }, "<b/>"),
                (Markup::End, "</a>"),
                (Markup::Opaque, "<!-- </a> -->"),
                (Markup::Opaque, "<?pi </a> ?>"),
                (Markup::Opaque, "<![CDATA[</a>]]>"),
                (Markup::Start { empty: false }, "<b z=\"/>\">"),
                (Markup::End, "</b>"),
                (Markup::End, "</a >"),
                (Markup::Start { empty: true }, "<tail/>"),
            ]
        );
        // Unterminated or mis-nested content has no end.
        for bad in [
            "<a><!-- </a>",
            "<a><b></a></b>",
            "<a><?pi </a>",
            "<a><![CDATA[</a>",
            "<a x='>",
        ] {
            let (s, e) = (0, tag_end(bad, 1).unwrap_or(bad.len()));
            assert_eq!(element_close(bad, s, e), None, "{bad}");
        }
        // A construct must end by the limit.
        assert_eq!(next_markup("<a><!-- x -->", 3, 8), Err(()));
    }

    #[test]
    fn xml_helpers_handle_quotes_entities_and_relative_targets() {
        let tag = "<sheet name=\"a &amp; b\" sheetId='3' r:id=\"rId2\"/>";
        assert_eq!(tag_attr(tag, "name").as_deref(), Some("a & b"));
        assert_eq!(tag_attr(tag, "sheetId").as_deref(), Some("3"));
        assert_eq!(tag_attr(tag, "r:id").as_deref(), Some("rId2"));
        assert!(is_empty_element(tag));
        assert_eq!(
            with_attr("<sst count=\"1\">", "uniqueCount", "2"),
            "<sst count=\"1\" uniqueCount=\"2\">"
        );
        assert_eq!(
            resolve_part("xl/workbook.xml", "worksheets/sheet1.xml"),
            "xl/worksheets/sheet1.xml"
        );
        assert_eq!(
            resolve_part("xl/workbook.xml", "/xl/styles.xml"),
            "xl/styles.xml"
        );
        assert_eq!(
            resolve_part("xl/worksheets/sheet1.xml", "../tables/table1.xml"),
            "xl/tables/table1.xml"
        );
        assert_eq!(
            rels_part_of("xl/workbook.xml"),
            "xl/_rels/workbook.xml.rels"
        );
        assert_eq!(
            sst_text("a<b>&\u{1}_x0041_"),
            "a&lt;b&gt;&amp;_x0001__x005F_x0041_"
        );
        assert_eq!(number_text(1.5), "1.5");
        assert_eq!(number_text(1e20), "1e20");
        assert_eq!(parse_range("$A$1:B3"), Some((0, 0, 2, 1)));
    }
}
