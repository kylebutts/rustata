//! Clean-room `putdocx` implementation.
//!
//! All observable behaviors — subcommand lifecycle, error codes, `r()` returns,
//! numeric/string formatting, table spanning/mutation semantics, `etable` and
//! `collect` layouts, multi-section/header/footer serialization, and OOXML
//! document merging — were established via black-box differential execution
//! against StataNow/SE 19.5.

use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};
use std::path::Path;

use crate::commands::{
    eval_row_mask, extract_if_in, parse_options, resolve_varlist, split_options,
    split_quoted_tokens, unquote_stata_string,
};
use crate::dataset::{StataNum, StataValue};
use crate::estimation::EstimationResult;
use crate::runtime::expr::{eval_expr, parse_expr};
use crate::runtime::expr_ext::{format_display, format_display_padded};
use crate::session::{
    MatrixCell, SessionError, StataMatrix, StataMissing, StataScalar, StataSession,
};

/// Header level display mode for `collect style header [dim], level(label|value|hide)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderLevelMode {
    Label,
    Value,
    Hide,
}

/// Header title display mode for `collect style header [dim], title(hide|label|name)`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderTitleMode {
    Hide,
    Label,
    Name,
}

/// One dimension (variable, `result`, or `var`) in a `table`/`collect` layout for `putdocx collect`.
#[derive(Debug, Clone, Default)]
pub(crate) struct CollectDimInfo {
    pub(crate) name: String,
    pub(crate) label: String,
    pub(crate) levels: Vec<(String, String)>,
    pub(crate) level_override: Option<HeaderLevelMode>,
    pub(crate) title_override: Option<HeaderTitleMode>,
}

/// `(or_clauses, format_string)` where each OR-clause is a `#`-intersected AND-list of
/// `(dim_name, matching_levels)` tag conditions.
pub(crate) type CollectCellFormatRule = (Vec<Vec<(String, Vec<String>)>>, String);

/// `(or_clauses, threshold, optional_label)` for `collect style cell ..., minimum(...)` / `maximum(...)`.
pub(crate) type CollectCellBoundRule = (Vec<Vec<(String, Vec<String>)>>, f64, Option<String>);

/// Coefficient statistic specification for `etable, cstat(...)`.
#[derive(Debug, Clone)]
pub(crate) struct EtableCstatSpec {
    pub(crate) name: String,
    pub(crate) nformat: Option<String>,
    pub(crate) sformat: Option<String>,
    pub(crate) minimum: Option<(f64, Option<String>)>,
    pub(crate) maximum: Option<(f64, Option<String>)>,
    pub(crate) cidelimiter: Option<String>,
}

/// Model statistic specification for `etable, mstat(...)`.
#[derive(Debug, Clone)]
pub(crate) struct EtableMstatSpec {
    pub(crate) name: String,
    pub(crate) expr: Option<String>,
    pub(crate) nformat: Option<String>,
    pub(crate) sformat: Option<String>,
    pub(crate) minimum: Option<(f64, Option<String>)>,
    pub(crate) maximum: Option<(f64, Option<String>)>,
    pub(crate) label: Option<String>,
}

/// One displayed coefficient row entry inside an `etable` model column.
#[derive(Debug, Clone)]
pub(crate) struct EtableCoefEntry {
    pub(crate) eq: String,
    pub(crate) eq_label: String,
    pub(crate) raw_name: String,
    pub(crate) group_key: Option<String>,
    pub(crate) group_label: Option<String>,
    pub(crate) display_label: String,
    pub(crate) stats: BTreeMap<String, f64>,
}

/// One estimation model column inside an `etable` collection.
#[derive(Debug, Clone)]
pub(crate) struct EtableModelCol {
    pub(crate) cmdset: usize,
    pub(crate) est_name: String,
    pub(crate) depvar: String,
    pub(crate) dvlabel: String,
    pub(crate) cmd: String,
    pub(crate) title: String,
    pub(crate) coefs: Vec<EtableCoefEntry>,
    pub(crate) mstats: BTreeMap<String, f64>,
    pub(crate) mstat_strings: BTreeMap<String, String>,
    pub(crate) mstat_missing: std::collections::BTreeSet<String>,
}

/// Rich structured `etable` layout stored inside [`CollectDocxLayout`] so subsequent
/// `collect style cell`, `collect style putdocx`, `collect export`, and `putdocx collect`
/// operate on live numeric values and style rules.
#[derive(Debug, Clone)]
pub(crate) struct EtableLayout {
    pub(crate) models: Vec<EtableModelCol>,
    pub(crate) cstats: Vec<EtableCstatSpec>,
    pub(crate) mstats: Vec<EtableMstatSpec>,
    pub(crate) column_mode: String,
    pub(crate) showstars: bool,
    pub(crate) showstarsnote: bool,
    /// `(threshold, symbol)` sorted ascending by threshold.
    pub(crate) star_levels: Vec<(f64, String)>,
    pub(crate) star_attach: Vec<String>,
    pub(crate) star_delimiter: String,
    pub(crate) showeq: bool,
    pub(crate) has_explicit_keep: bool,
}

/// `(formatted_text, optional_halign, optional_raw_numeric_for_xlsx)` cell in an `etable` grid.
pub(crate) type EtableGridCell = (String, Option<String>, Option<f64>);

/// Rendered grid produced by [`render_etable_grid`] for `.docx`, `.txt`, `.tex`, `.md`, `.html`,
/// `.xlsx`, `.pdf`, and console output.
#[derive(Debug, Clone)]
pub(crate) struct EtableRenderedGrid {
    pub(crate) title: Option<String>,
    /// `(header_text, colspan)` entries after the blank leading stub column.
    pub(crate) header_cols: Vec<(String, usize)>,
    /// Body rows: each cell is `(formatted_text, optional_halign, optional_raw_numeric_for_xlsx)`.
    pub(crate) rows: Vec<Vec<EtableGridCell>>,
    pub(crate) notes: Vec<String>,
    pub(crate) ncols: usize,
}

/// Multidimensional Stata-style `table`/`collect` store for `putdocx collect`.
#[derive(Debug, Clone, Default)]
pub(crate) struct CollectDocxLayout {
    pub(crate) dims: BTreeMap<String, CollectDimInfo>,
    pub(crate) row_dims: Vec<String>,
    pub(crate) col_dims: Vec<String>,
    pub(crate) tab_dims: Vec<String>,
    pub(crate) dim_level_filters: BTreeMap<String, Vec<String>>,
    pub(crate) cells: BTreeMap<Vec<(String, String)>, f64>,
    pub(crate) cell_statcmds: BTreeMap<Vec<(String, String)>, usize>,
    pub(crate) default_nformat: Option<String>,
    pub(crate) stat_nformats: BTreeMap<String, String>,
    pub(crate) cell_nformats: Vec<CollectCellFormatRule>,
    pub(crate) default_sformat: Option<String>,
    pub(crate) stat_sformats: BTreeMap<String, String>,
    pub(crate) cell_sformats: Vec<CollectCellFormatRule>,
    pub(crate) cell_minimums: Vec<CollectCellBoundRule>,
    pub(crate) cell_maximums: Vec<CollectCellBoundRule>,
    pub(crate) cell_haligns: Vec<CollectCellFormatRule>,
    pub(crate) putdocx_autofit_contents: bool,
    pub(crate) putdocx_halign: Option<String>,
    pub(crate) default_header_level: Option<HeaderLevelMode>,
    pub(crate) default_header_title: Option<HeaderTitleMode>,
    pub(crate) title: Option<String>,
    pub(crate) notes: Vec<String>,
    pub(crate) etable: Option<EtableLayout>,
}

impl CollectDocxLayout {
    pub(crate) fn effective_header_level(&self, dinfo: &CollectDimInfo) -> HeaderLevelMode {
        dinfo
            .level_override
            .or(self.default_header_level)
            .unwrap_or(HeaderLevelMode::Label)
    }

    pub(crate) fn effective_header_title(&self, dinfo: &CollectDimInfo) -> HeaderTitleMode {
        dinfo
            .title_override
            .or(self.default_header_title)
            .unwrap_or(HeaderTitleMode::Label)
    }

    pub(crate) fn title_text<'a>(&self, dinfo: &'a CollectDimInfo) -> Option<&'a str> {
        match self.effective_header_title(dinfo) {
            HeaderTitleMode::Hide => None,
            HeaderTitleMode::Label => Some(dinfo.label.as_str()),
            HeaderTitleMode::Name => Some(dinfo.name.as_str()),
        }
    }
}

/// In-memory `putdocx` document builder stored in [`super::GlueState`].
#[derive(Debug, Clone)]
pub(crate) struct PutDocxDocument {
    sections: Vec<SectionProps>,
    blocks: Vec<DocxBlockItem>,
    current_para: Option<ParaTarget>,
    headers: BTreeMap<String, Vec<HeaderFooterBlock>>,
    footers: BTreeMap<String, Vec<HeaderFooterBlock>>,
    table_store: Vec<DocxTable>,
    table_names: BTreeMap<String, usize>,
    media: Vec<DocxMedia>,
}

#[derive(Debug, Clone)]
struct SectionProps {
    pagesize: String,
    landscape: bool,
    header: Option<String>,
    footer: Option<String>,
    extra_headers: Vec<String>,
    extra_footers: Vec<String>,
    margin_top_twips: u32,
    margin_right_twips: u32,
    margin_bottom_twips: u32,
    margin_left_twips: u32,
    pagenum_fmt: Option<String>,
    pagenum_start: Option<u32>,
}

impl Default for SectionProps {
    fn default() -> Self {
        Self {
            pagesize: String::from("letter"),
            landscape: false,
            header: None,
            footer: None,
            extra_headers: Vec::new(),
            extra_footers: Vec::new(),
            margin_top_twips: 1440,
            margin_right_twips: 1440,
            margin_bottom_twips: 1440,
            margin_left_twips: 1440,
            pagenum_fmt: None,
            pagenum_start: None,
        }
    }
}

impl SectionProps {
    fn usable_width_twips(&self) -> u32 {
        let (page_w, _) = page_dimensions_twips(&self.pagesize, self.landscape);
        page_w
            .saturating_sub(self.margin_left_twips)
            .saturating_sub(self.margin_right_twips)
            .max(1440)
    }

    fn body_width_emu(&self) -> u64 {
        u64::from(self.usable_width_twips()) * 635
    }
}

#[derive(Debug, Clone)]
enum HeaderFooterBlock {
    Paragraph(DocxParagraph),
    Table(usize),
}

#[derive(Debug, Clone)]
enum ParaTarget {
    Body(usize),
    Header(String, usize),
    Footer(String, usize),
}

#[derive(Debug, Clone)]
enum DocxBlockItem {
    Paragraph(DocxParagraph),
    Table(usize),
    PageBreak,
    SectionBreak(usize), // index into `sections` whose <w:sectPr> closes here
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ShadingSpec {
    fill_hex: Option<String>,
    fg_hex: Option<String>,
    /// `Some(val)` emits `w:val="{val}"`; `None` omits `w:val` (Stata cell-level stripe/cross).
    val: Option<String>,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum ShadingContext {
    Text,
    Paragraph,
    TableCellContent,
    TableCellFormat,
}

#[derive(Debug, Clone, Default)]
struct DocxParagraph {
    style: Option<String>,
    halign: Option<String>,
    default_font_name: Option<String>,
    default_font_size_half_pt: Option<u32>,
    default_color_hex: Option<String>,
    shading: Option<ShadingSpec>,
    runs: Vec<DocxRun>,
}

#[derive(Debug, Clone)]
enum DocxRun {
    Text {
        text: String,
        bold: bool,
        italic: bool,
        underline: Option<String>,
        strikeout: bool,
        allcaps: bool,
        smallcaps: bool,
        superscript: bool,
        subscript: bool,
        font_name: Option<String>,
        font_size_half_pt: Option<u32>,
        color_hex: Option<String>,
        shading: Option<ShadingSpec>,
        linebreaks_after: usize,
        hyperlink: Option<String>,
    },
    Image {
        media_id: Option<usize>,
        link_target: Option<String>,
        width_emu: u64,
        height_emu: u64,
        linebreaks_after: usize,
    },
    PageNumber {
        total_pages: bool,
    },
}

#[derive(Debug, Clone)]
struct DocxMedia {
    ext: String,
    bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct BorderSpec {
    style: String,
    color_hex: Option<String>,
    sz_eighths: Option<u32>,
}

#[derive(Debug, Clone)]
struct DocxTable {
    ncols: usize,
    rows: Vec<DocxRow>,
    halign: Option<String>,
    section_usable_twips: u32,
    autofit_contents: bool,
    borders: BTreeMap<String, BorderSpec>,
}

#[derive(Debug, Clone)]
struct DocxRow {
    cells: Vec<DocxCell>,
}

#[derive(Debug, Clone)]
struct DocxCell {
    runs: Vec<DocxRun>,
    nested_tables: Vec<DocxTable>,
    colspan: usize,
    rowspan: usize,
    v_covered: bool,
    bold: bool,
    italic: bool,
    halign: Option<String>,
    valign: Option<String>,
    shading: Option<ShadingSpec>,
    borders: BTreeMap<String, BorderSpec>,
}

impl Default for DocxCell {
    fn default() -> Self {
        Self {
            runs: Vec::new(),
            nested_tables: Vec::new(),
            colspan: 1,
            rowspan: 1,
            v_covered: false,
            bold: false,
            italic: false,
            halign: None,
            valign: None,
            shading: None,
            borders: BTreeMap::new(),
        }
    }
}

impl DocxCell {
    fn from_text(text: String) -> Self {
        let mut cell = Self::default();
        if !text.is_empty() {
            cell.runs.push(DocxRun::plain_text(text));
        }
        cell
    }
}

impl DocxRun {
    fn plain_text(text: String) -> Self {
        Self::Text {
            text,
            bold: false,
            italic: false,
            underline: None,
            strikeout: false,
            allcaps: false,
            smallcaps: false,
            superscript: false,
            subscript: false,
            font_name: None,
            font_size_half_pt: None,
            color_hex: None,
            shading: None,
            linebreaks_after: 0,
            hyperlink: None,
        }
    }
}

impl PutDocxDocument {
    fn new(first_section: SectionProps) -> Self {
        Self {
            sections: vec![first_section],
            blocks: Vec::new(),
            current_para: None,
            headers: BTreeMap::new(),
            footers: BTreeMap::new(),
            table_store: Vec::new(),
            table_names: BTreeMap::new(),
            media: Vec::new(),
        }
    }

    fn current_paragraph_mut(&mut self) -> Option<&mut DocxParagraph> {
        match self.current_para.clone()? {
            ParaTarget::Body(idx) => match self.blocks.get_mut(idx)? {
                DocxBlockItem::Paragraph(p) => Some(p),
                _ => None,
            },
            ParaTarget::Header(name, idx) => match self.headers.get_mut(&name)?.get_mut(idx)? {
                HeaderFooterBlock::Paragraph(p) => Some(p),
                _ => None,
            },
            ParaTarget::Footer(name, idx) => match self.footers.get_mut(&name)?.get_mut(idx)? {
                HeaderFooterBlock::Paragraph(p) => Some(p),
                _ => None,
            },
        }
    }
}

/// Dispatch `putdocx <subcmd> ...`.
pub(super) fn exec_putdocx(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let trimmed = rest.trim();
    if trimmed.is_empty() {
        return Err(SessionError::syntax("putdocx requires a subcommand"));
    }
    let (subcmd, tail) = split_first_word(trimmed);
    let res = match subcmd {
        "begin" => exec_begin(session, tail),
        "clear" => {
            let (main, opts) = split_options(tail);
            if !opts.trim().is_empty() || tail.contains(',') {
                return Err(SessionError::runtime(101, "options not allowed"));
            }
            if !main.trim().is_empty() {
                return Err(SessionError::syntax("putdocx clear takes no arguments"));
            }
            session.data_glue_state_mut().putdocx = None;
            Ok(())
        }
        "describe" => exec_describe(session, tail),
        "paragraph" => exec_paragraph(session, tail),
        "text" => exec_text(session, tail),
        "textfile" => exec_textfile(session, tail),
        "pagenumber" => exec_pagenumber(session, tail),
        "image" => exec_image(session, tail),
        "pagebreak" => exec_pagebreak(session, tail),
        "sectionbreak" => exec_sectionbreak(session, tail),
        "table" => exec_table(session, tail),
        "collect" => exec_collect(session, tail),
        "save" => exec_save(session, tail),
        "append" => exec_append(session, tail),
        "textblock" => Err(SessionError::not_implemented("putdocx textblock")),
        other => Err(SessionError::syntax(format!(
            "putdocx: invalid subcommand {other}"
        ))),
    };
    if res.is_ok() {
        session.set_last_rc(0);
    }
    res
}

fn split_first_word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.find(|c: char| c.is_ascii_whitespace() || c == ',') {
        Some(idx) => (&s[..idx], s[idx..].trim_start()),
        None => (s, ""),
    }
}

fn opt_abbrev(name: &str, full: &str, min_len: usize) -> bool {
    name.len() >= min_len && full.starts_with(name)
}

fn require_active_doc_mut(
    session: &mut StataSession,
) -> Result<&mut PutDocxDocument, SessionError> {
    session
        .data_glue_state_mut()
        .putdocx
        .as_mut()
        .ok_or_else(|| SessionError::runtime(198, "document not created; use putdocx begin first"))
}

fn require_active_doc(session: &StataSession) -> Result<&PutDocxDocument, SessionError> {
    session
        .data_glue_state()
        .putdocx
        .as_ref()
        .ok_or_else(|| SessionError::runtime(198, "document not created; use putdocx begin first"))
}

// =============================================================================================
// Subcommands: begin, describe, paragraph, text, textfile, pagenumber, image, pagebreak,
// sectionbreak
// =============================================================================================

enum SectionOptError {
    Syntax(SessionError),
    Value(SessionError),
}

fn parse_section_opts(
    opts_raw: &str,
    allow_font: bool,
) -> Result<(SectionProps, bool), SectionOptError> {
    let mut sec = SectionProps::default();
    let mut saw_landscape = false;
    let mut saw_pagesize = false;
    let mut saw_pagenum = false;
    let mut saw_font = false;
    let parsed = parse_options(opts_raw).map_err(SectionOptError::Syntax)?;
    // Validate option names and duplicates first (syntax errors preserve the active doc in
    // `putdocx sectionbreak`), then validate option values (`pagesize`/`pagenum` value errors
    // clear the active doc in Stata 19.5). Stata defines all repeated `header()`/`footer()` names.
    for opt in &parsed {
        let nm = opt.name.as_str();
        match (nm, opt.arg.as_deref()) {
            (n, None) if opt_abbrev(n, "landscape", 4) => {
                if saw_landscape {
                    return Err(SectionOptError::Syntax(SessionError::syntax(
                        "option landscape specified more than once",
                    )));
                }
                saw_landscape = true;
            }
            ("pagesize", Some(_)) => {
                if saw_pagesize {
                    return Err(SectionOptError::Syntax(SessionError::syntax(
                        "option pagesize() specified more than once",
                    )));
                }
                saw_pagesize = true;
            }
            ("margin", Some(_)) => {}
            ("font", Some(_)) if allow_font => {
                if saw_font {
                    return Err(SectionOptError::Syntax(SessionError::syntax(
                        "option font() specified more than once",
                    )));
                }
                saw_font = true;
            }
            ("pagenum", Some(_)) => {
                if saw_pagenum {
                    return Err(SectionOptError::Syntax(SessionError::syntax(
                        "option pagenum() specified more than once",
                    )));
                }
                saw_pagenum = true;
            }
            ("header", Some(_)) | ("footer", Some(_)) => {}
            _ => {
                return Err(SectionOptError::Syntax(SessionError::option_not_allowed(
                    &opt.name,
                )));
            }
        }
    }
    let mut applied_pagenum = false;
    for opt in parsed {
        let nm = opt.name.as_str();
        match (nm, opt.arg.as_deref()) {
            (n, None) if opt_abbrev(n, "landscape", 4) => sec.landscape = true,
            ("pagesize", Some(arg)) => {
                let ps = unquote_or_trim(arg)
                    .map_err(SectionOptError::Value)?
                    .to_ascii_lowercase();
                if !matches!(ps.as_str(), "letter" | "legal" | "a3" | "a4" | "b4jis") {
                    return Err(SectionOptError::Value(SessionError::syntax(format!(
                        "invalid pagesize '{ps}'"
                    ))));
                }
                sec.pagesize = ps;
            }
            ("margin", Some(arg)) => {
                apply_margin_opt(&mut sec, arg).map_err(SectionOptError::Value)?
            }
            ("font", Some(arg)) if allow_font => {
                let _ = parse_font_spec(arg).map_err(SectionOptError::Value)?;
            }
            ("pagenum", Some(arg)) => {
                let (fmt_opt, start) = parse_pagenum_opt(arg).map_err(SectionOptError::Value)?;
                sec.pagenum_fmt = fmt_opt;
                sec.pagenum_start = start;
                applied_pagenum = true;
            }
            ("header", Some(arg)) => {
                let name = unquote_or_trim(arg).map_err(SectionOptError::Value)?;
                if name.is_empty() {
                    return Err(SectionOptError::Value(SessionError::syntax(
                        "header() requires a name",
                    )));
                }
                if let Some(prev) = sec.header.replace(name) {
                    sec.extra_headers.push(prev);
                }
            }
            ("footer", Some(arg)) => {
                let name = unquote_or_trim(arg).map_err(SectionOptError::Value)?;
                if name.is_empty() {
                    return Err(SectionOptError::Value(SessionError::syntax(
                        "footer() requires a name",
                    )));
                }
                if let Some(prev) = sec.footer.replace(name) {
                    sec.extra_footers.push(prev);
                }
            }
            _ => unreachable!("option syntax pre-validated"),
        }
    }
    Ok((sec, applied_pagenum))
}

fn parse_pagenum_opt(arg: &str) -> Result<(Option<String>, Option<u32>), SessionError> {
    if arg.trim().is_empty() {
        return Ok((None, None));
    }
    let parts = split_comma_args(arg);
    if parts.is_empty() || parts.len() > 2 {
        return Err(SessionError::syntax(format!("invalid pagenum({arg})")));
    }
    // Strict lowercase Stata numfmt names (Stata rejects uppercase/camelCase like DECIMAL/upperRoman).
    let style_raw = unquote_or_trim(&parts[0])?;
    let ooxml_fmt: Option<&'static str> = match style_raw.as_str() {
        "" => Some("decimal"),
        "none" => None,
        "decimal" => Some("decimal"),
        "upper_roman" => Some("upperRoman"),
        "lower_roman" => Some("lowerRoman"),
        "upper_letter" => Some("upperLetter"),
        "lower_letter" => Some("lowerLetter"),
        "cardinal_text" => Some("cardinalText"),
        "ordinal_text" => Some("ordinalText"),
        "decimal_zero" => Some("decimalZero"),
        "decimal_enclosed_circle" => Some("decimalEnclosedCircle"),
        "decimal_enclosed_paren" => Some("decimalEnclosedParen"),
        "decimal_enclosed_fullstop" => Some("decimalEnclosedFullstop"),
        _ => {
            return Err(SessionError::syntax(format!(
                "invalid pagenum({style_raw})"
            )));
        }
    };
    let start = if let Some(s_raw) = parts.get(1) {
        let s = unquote_or_trim(s_raw)?;
        let st = s.trim();
        if st.is_empty() {
            None
        } else {
            let v: f64 = st
                .parse()
                .map_err(|_| SessionError::syntax(format!("invalid pagenum start '{st}'")))?;
            if !v.is_finite() || v < 0.0 || v > f64::from(u32::MAX) {
                return Err(SessionError::syntax(format!(
                    "invalid pagenum start '{st}'"
                )));
            }
            Some(v.trunc() as u32)
        }
    } else {
        None
    };
    Ok((ooxml_fmt.map(str::to_string), ooxml_fmt.and(start)))
}

fn apply_margin_opt(sec: &mut SectionProps, arg: &str) -> Result<(), SessionError> {
    let parts = split_comma_args(arg);
    if parts.len() != 2 {
        return Err(SessionError::syntax(format!("invalid margin({arg})")));
    }
    let side = unquote_or_trim(&parts[0])?.to_ascii_lowercase();
    let emu = parse_nonneg_length_emu(&parts[1])?;
    let twips = ((emu as f64) / 635.0).round().max(0.0) as u32;
    match side.as_str() {
        "top" => sec.margin_top_twips = twips,
        "bottom" => sec.margin_bottom_twips = twips,
        "left" => sec.margin_left_twips = twips,
        "right" => sec.margin_right_twips = twips,
        "all" => {
            sec.margin_top_twips = twips;
            sec.margin_bottom_twips = twips;
            sec.margin_left_twips = twips;
            sec.margin_right_twips = twips;
        }
        _ => {
            return Err(SessionError::syntax(format!(
                "invalid margin side '{side}'"
            )));
        }
    }
    Ok(())
}

fn exec_begin(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    if session.data_glue_state().putdocx.is_some() {
        return Err(SessionError::runtime(
            110,
            "document already exists in memory",
        ));
    }
    let (main, opts_raw) = split_options(tail);
    if !main.trim().is_empty() {
        return Err(SessionError::syntax(format!(
            "putdocx begin: invalid '{}'",
            main.trim()
        )));
    }
    let (sec, _) = parse_section_opts(opts_raw, true).map_err(|e| match e {
        SectionOptError::Syntax(err) | SectionOptError::Value(err) => err,
    })?;
    let hdr = sec.header.clone();
    let ftr = sec.footer.clone();
    let extra_hdrs = sec.extra_headers.clone();
    let extra_ftrs = sec.extra_footers.clone();
    let mut doc = PutDocxDocument::new(sec);
    for h in extra_hdrs.into_iter().chain(hdr) {
        doc.headers.entry(h).or_default();
    }
    for f in extra_ftrs.into_iter().chain(ftr) {
        doc.footers.entry(f).or_default();
    }
    session.data_glue_state_mut().putdocx = Some(doc);
    Ok(())
}

fn exec_describe(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let res = exec_describe_inner(session, tail);
    if res.is_err() {
        session.clear_displayed_etable();
    }
    res
}

fn exec_describe_inner(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let doc = require_active_doc(session)?.clone();
    let (main, opts_raw) = split_options(tail);
    if !opts_raw.trim().is_empty() || tail.contains(',') {
        return Err(SessionError::runtime(101, "options not allowed"));
    }
    let tokens = split_quoted_tokens(main.trim())?;
    if tokens.len() > 1 {
        return Err(SessionError::syntax("putdocx describe: too many arguments"));
    }
    if let Some(tok) = tokens.first() {
        let name = unquote_stata_string(tok)?;
        let Some(&tid) = doc.table_names.get(&name) else {
            return Err(SessionError::runtime(
                198,
                format!("table {name} not found"),
            ));
        };
        let tbl = &doc.table_store[tid];
        let nrows = tbl.rows.len() as f64;
        let ncols = tbl.ncols as f64;
        let r = session.r_returns_mut();
        r.clear();
        r.set_scalar("ncols", StataScalar::from_f64(ncols));
        r.set_scalar("nrows", StataScalar::from_f64(nrows));
    }
    Ok(())
}

fn validate_paragraph_style(raw: &str) -> Result<String, SessionError> {
    let s = unquote_or_trim(raw)?;
    let canonical = match s.as_str() {
        "Title" | "Subtitle" | "Normal" | "Heading1" | "Heading2" | "Heading3" | "Heading4"
        | "Heading5" | "Heading6" | "Heading7" | "Heading8" | "Heading9" => s,
        "Heading 1" => "Heading1".to_string(),
        "Heading 2" => "Heading2".to_string(),
        "Heading 3" => "Heading3".to_string(),
        "Heading 4" => "Heading4".to_string(),
        "Heading 5" => "Heading5".to_string(),
        "Heading 6" => "Heading6".to_string(),
        "Heading 7" => "Heading7".to_string(),
        "Heading 8" => "Heading8".to_string(),
        "Heading 9" => "Heading9".to_string(),
        _ => return Err(SessionError::syntax(format!("invalid style({s})"))),
    };
    Ok(canonical)
}

fn exec_paragraph(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let _ = require_active_doc(session)?;
    let (main, opts_raw) = split_options(tail);
    if !main.trim().is_empty() {
        return Err(SessionError::syntax(format!(
            "putdocx paragraph: invalid '{}'",
            main.trim()
        )));
    }
    let mut style = None;
    let mut halign = None;
    let mut toheader: Option<String> = None;
    let mut tofooter: Option<String> = None;
    let mut font_name = None;
    let mut font_size = None;
    let mut color_hex = None;
    let mut shading_raw: Option<String> = None;

    if has_whitespace_only_paren_opt(opts_raw, "indent") {
        return Err(SessionError::syntax("invalid indent()"));
    }
    if has_whitespace_only_paren_opt(opts_raw, "spacing") {
        return Err(SessionError::syntax("invalid spacing()"));
    }
    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("style", Some(arg)) => style = Some(validate_paragraph_style(arg)?),
            ("halign", Some(arg)) => halign = Some(normalize_halign(arg)?),
            ("toheader", Some(arg)) => toheader = Some(unquote_or_trim(arg)?),
            ("tofooter", Some(arg)) => tofooter = Some(unquote_or_trim(arg)?),
            ("font", Some(arg)) => {
                let f = parse_font_spec(arg)?;
                if f.name.is_some() {
                    font_name = f.name;
                }
                if f.size_half_pt.is_some() {
                    font_size = f.size_half_pt;
                }
                if f.color_hex.is_some() {
                    color_hex = f.color_hex;
                }
            }
            ("spacing", Some(arg)) => validate_para_spacing_opt(arg)?,
            ("indent", Some(arg)) => validate_para_indent_opt(arg)?,
            ("shading", Some(arg)) => {
                if shading_raw.is_some() {
                    return Err(SessionError::syntax(
                        "option shading() specified more than once",
                    ));
                }
                shading_raw = Some(arg.to_string());
            }
            ("valign", Some(arg)) => {
                let v = unquote_or_trim(arg)?.to_ascii_lowercase();
                if !matches!(v.as_str(), "top" | "center" | "bottom" | "baseline") {
                    return Err(SessionError::syntax(format!("invalid valign({v})")));
                }
            }
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }
    if toheader.is_some() && tofooter.is_some() {
        return Err(SessionError::syntax(
            "options toheader() and tofooter() may not be combined",
        ));
    }

    // Black-box Stata 19.5: `putdocx paragraph, shading(...)` rejects color/syntax/argument-count
    // errors before allocating the paragraph (leaving the prior paragraph active), while valid
    // non-paragraph OOXML fill patterns (e.g. `diagStripe`, `horzStripe`, `thinDiagCross`, `nil`)
    // fail after the empty paragraph has already been allocated.
    let (shading, shading_err) = match shading_raw {
        Some(ref raw) => match parse_shading_opt(raw, ShadingContext::Paragraph) {
            Ok(sh) => (sh, None),
            Err(e) if shading_err_allocates_paragraph(raw) => (None, Some(e)),
            Err(e) => return Err(e),
        },
        None => (None, None),
    };

    let para = DocxParagraph {
        style,
        halign,
        default_font_name: font_name,
        default_font_size_half_pt: font_size,
        default_color_hex: color_hex,
        shading,
        runs: Vec::new(),
    };
    let doc = require_active_doc_mut(session)?;
    if let Some(hname) = toheader {
        let Some(list) = doc.headers.get_mut(&hname) else {
            return Err(SessionError::runtime(
                198,
                format!("header {hname} not defined"),
            ));
        };
        let idx = list.len();
        list.push(HeaderFooterBlock::Paragraph(para));
        doc.current_para = Some(ParaTarget::Header(hname, idx));
    } else if let Some(fname) = tofooter {
        let Some(list) = doc.footers.get_mut(&fname) else {
            return Err(SessionError::runtime(
                198,
                format!("footer {fname} not defined"),
            ));
        };
        let idx = list.len();
        list.push(HeaderFooterBlock::Paragraph(para));
        doc.current_para = Some(ParaTarget::Footer(fname, idx));
    } else {
        let idx = doc.blocks.len();
        doc.blocks.push(DocxBlockItem::Paragraph(para));
        doc.current_para = Some(ParaTarget::Body(idx));
    }
    if let Some(err) = shading_err {
        return Err(err);
    }
    Ok(())
}

#[derive(Default)]
struct TextFormatOpts {
    bold: bool,
    italic: bool,
    underline: Option<String>,
    strikeout: bool,
    allcaps: bool,
    smallcaps: bool,
    superscript: bool,
    subscript: bool,
    font_name: Option<String>,
    font_size_half_pt: Option<u32>,
    color_hex: Option<String>,
    shading: Option<ShadingSpec>,
    nformat: Option<String>,
    linebreaks_after: usize,
    trim: bool,
    hyperlink: Option<String>,
}

struct ParsedFontSpec {
    name: Option<String>,
    size_half_pt: Option<u32>,
    color_hex: Option<String>,
}

fn parse_font_spec(arg: &str) -> Result<ParsedFontSpec, SessionError> {
    let parts = split_comma_args(arg);
    let mut name = None;
    let mut size_half_pt = None;
    let mut color_hex = None;
    if let Some(first) = parts.first() {
        let s = unquote_or_trim(first)?;
        if !s.is_empty() {
            name = Some(s);
        }
    }
    if let Some(second) = parts.get(1) {
        let sz_s = unquote_or_trim(second)?;
        if !sz_s.is_empty()
            && let Ok(pt) = sz_s.parse::<f64>()
            && pt > 0.0
        {
            size_half_pt = Some((pt * 2.0).round() as u32);
        }
    }
    if let Some(third) = parts.get(2) {
        let raw_c = third.trim();
        if !raw_c.is_empty() {
            let hex = parse_color_hex(raw_c)
                .ok_or_else(|| SessionError::syntax(format!("invalid font color '{raw_c}'")))?;
            color_hex = Some(hex);
        }
    }
    Ok(ParsedFontSpec {
        name,
        size_half_pt,
        color_hex,
    })
}

fn parse_text_format_opt(
    fmt: &mut TextFormatOpts,
    name: &str,
    arg: Option<&str>,
) -> Result<bool, SessionError> {
    match (name, arg) {
        ("bold", None) => fmt.bold = true,
        ("italic", None) => fmt.italic = true,
        (n, None) if opt_abbrev(n, "underline", 6) => fmt.underline = Some("single".to_string()),
        (n, Some(s)) if opt_abbrev(n, "underline", 6) => {
            let pat = unquote_or_trim(s)?;
            let norm = if pat.is_empty() {
                "single".to_string()
            } else {
                let lower = pat.to_ascii_lowercase();
                match lower.as_str() {
                    "single" | "words" | "double" | "thick" | "dotted" | "dottedheavy" | "dash"
                    | "dashedheavy" | "dashlong" | "dashlongheavy" | "dotdash" | "dashdotheavy"
                    | "dotdotdash" | "dashdotdotheavy" | "wave" | "wavyheavy" | "wavydouble"
                    | "none" => lower,
                    _ => {
                        return Err(SessionError::syntax(format!("invalid underline({pat})")));
                    }
                }
            };
            fmt.underline = Some(norm);
        }
        (n, None) if opt_abbrev(n, "strikeout", 6) => fmt.strikeout = true,
        (n, None) if opt_abbrev(n, "allcaps", 4) => fmt.allcaps = true,
        (n, None) if opt_abbrev(n, "smallcaps", 6) => fmt.smallcaps = true,
        ("trim", None) => fmt.trim = true,
        ("script", Some(s)) => match unquote_or_trim(s)?.to_ascii_lowercase().as_str() {
            "super" | "superscript" => {
                fmt.superscript = true;
                fmt.subscript = false;
            }
            "sub" | "subscript" => {
                fmt.subscript = true;
                fmt.superscript = false;
            }
            other => {
                return Err(SessionError::syntax(format!("invalid script({other})")));
            }
        },
        ("font", Some(s)) => {
            let f = parse_font_spec(s)?;
            if f.name.is_some() {
                fmt.font_name = f.name;
            }
            if f.size_half_pt.is_some() {
                fmt.font_size_half_pt = f.size_half_pt;
            }
            if f.color_hex.is_some() {
                fmt.color_hex = f.color_hex;
            }
        }
        ("nformat", Some(s)) => {
            let nf = unquote_or_trim(s)?;
            if format_display(StataNum::Finite(0.0), &nf).is_none() {
                return Err(SessionError::runtime(198, format!("invalid %fmt '{nf}'")));
            }
            fmt.nformat = Some(nf);
        }
        ("linebreak", None) => fmt.linebreaks_after += 1,
        ("linebreak", Some(s)) => {
            let n: usize = s
                .trim()
                .parse()
                .map_err(|_| SessionError::syntax(format!("invalid linebreak({s})")))?;
            if n == 0 {
                return Err(SessionError::syntax("linebreak() must be positive"));
            }
            fmt.linebreaks_after += n;
        }
        (n, Some(s)) if opt_abbrev(n, "hyperlink", 6) => {
            let url = unquote_or_trim(s)?;
            if !url.is_empty() {
                fmt.hyperlink = Some(url);
            }
        }
        ("shading", Some(s)) => {
            fmt.shading = parse_shading_opt(s, ShadingContext::Text)?;
        }
        ("nosplit", None) => {}
        _ => return Ok(false),
    }
    if fmt.allcaps && fmt.smallcaps {
        return Err(SessionError::syntax(
            "options allcaps and smallcaps may not be combined",
        ));
    }
    Ok(true)
}

fn exec_text(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let has_para = require_active_doc(session)?.current_para.is_some();
    let (main, opts_raw) = split_options(tail);
    if main.trim().is_empty() {
        return Err(SessionError::runtime(100, "expression required"));
    }
    if !has_para {
        return Err(SessionError::runtime(
            198,
            "no active paragraph; use putdocx paragraph first",
        ));
    }
    let expr_src = extract_single_paren_expr(main.trim())
        .ok_or_else(|| SessionError::syntax("putdocx text requires (exp)"))?;
    let mut fmt = TextFormatOpts::default();
    let mut shading_raw: Option<String> = None;
    for opt in parse_options(opts_raw)? {
        if opt.name == "shading"
            && let Some(s) = opt.arg.as_deref()
        {
            if shading_raw.is_some() {
                return Err(SessionError::syntax(
                    "option shading() specified more than once",
                ));
            }
            shading_raw = Some(s.to_string());
            continue;
        }
        if !parse_text_format_opt(&mut fmt, &opt.name, opt.arg.as_deref())? {
            return Err(SessionError::option_not_allowed(&opt.name));
        }
    }
    let shading_err = match shading_raw {
        Some(ref raw) => match parse_shading_opt(raw, ShadingContext::Text) {
            Ok(sh) => {
                fmt.shading = sh;
                None
            }
            Err(e) if shading_err_allocates_paragraph(raw) => Some(e),
            Err(e) => return Err(e),
        },
        None => None,
    };
    let val = eval_scalar_or_row0(session, expr_src)?;
    let mut text = format_putdocx_value(&val, fmt.nformat.as_deref(), "%11.0g", true, false)?;
    if fmt.trim {
        text = text.trim().to_string();
    }
    let doc = require_active_doc_mut(session)?;
    let para = doc
        .current_paragraph_mut()
        .ok_or_else(|| SessionError::runtime(198, "no active paragraph"))?;
    let run = DocxRun::Text {
        text,
        bold: fmt.bold,
        italic: fmt.italic,
        underline: fmt.underline,
        strikeout: fmt.strikeout,
        allcaps: fmt.allcaps,
        smallcaps: fmt.smallcaps,
        superscript: fmt.superscript,
        subscript: fmt.subscript,
        font_name: fmt.font_name.or_else(|| para.default_font_name.clone()),
        font_size_half_pt: fmt.font_size_half_pt.or(para.default_font_size_half_pt),
        color_hex: fmt.color_hex.or_else(|| para.default_color_hex.clone()),
        shading: fmt.shading,
        linebreaks_after: fmt.linebreaks_after,
        hyperlink: fmt.hyperlink,
    };
    para.runs.push(run);
    if let Some(err) = shading_err {
        return Err(err);
    }
    Ok(())
}

fn exec_textfile(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let _ = require_active_doc(session)?;
    let (main, opts_raw) = split_options(tail);
    let tokens = split_quoted_tokens(main.trim())?;
    if tokens.is_empty() {
        return Err(SessionError::runtime(100, "filename required"));
    }
    if tokens.len() != 1 {
        return Err(SessionError::syntax("putdocx textfile requires a filename"));
    }
    let raw_path = unquote_stata_string(&tokens[0])?;
    if raw_path.trim().is_empty() {
        return Err(SessionError::runtime(100, "filename required"));
    }
    #[derive(Clone, Copy)]
    enum StopAtMode {
        Begin,
        End,
        Contain,
        Match,
    }
    let mut fmt = TextFormatOpts::default();
    let mut append = false;
    let mut stopat: Option<(String, StopAtMode)> = None;
    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("append", None) => append = true,
            ("stopat", Some(s)) => {
                let parts = split_comma_args(s);
                if parts.is_empty() || parts.len() > 2 {
                    return Err(SessionError::syntax(format!("invalid stopat({s})")));
                }
                let pat_raw = parts[0].trim();
                let pat =
                    if (pat_raw.starts_with('"') && pat_raw.ends_with('"') && pat_raw.len() >= 2)
                        || (pat_raw.starts_with("`\"")
                            && pat_raw.ends_with("\"'")
                            && pat_raw.len() >= 4)
                    {
                        unquote_stata_string(pat_raw)?
                    } else {
                        pat_raw.split_whitespace().next().unwrap_or("").to_string()
                    };
                let mode = if let Some(m_raw) = parts.get(1) {
                    match unquote_or_trim(m_raw)?.as_str() {
                        "begin" => StopAtMode::Begin,
                        "end" => StopAtMode::End,
                        "contain" => StopAtMode::Contain,
                        "match" => StopAtMode::Match,
                        other => {
                            return Err(SessionError::syntax(format!(
                                "invalid stopat() mode '{other}'"
                            )));
                        }
                    }
                } else {
                    StopAtMode::Contain
                };
                stopat = Some((pat, mode));
            }
            _ => {
                if !parse_text_format_opt(&mut fmt, &opt.name, opt.arg.as_deref())? {
                    return Err(SessionError::option_not_allowed(&opt.name));
                }
            }
        }
    }
    let path = session.resolve_read_path(&raw_path)?;
    if !session.fs_is_file(&path) {
        return Err(SessionError::runtime(
            601,
            format!("file {} not found", path.display()),
        ));
    }
    let bytes = session.fs_read_bytes(&path).map_err(|e| {
        SessionError::runtime(601, format!("file {} not found: {e}", path.display()))
    })?;
    let content = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    let raw_lines: Vec<&str> = if content.is_empty() {
        Vec::new()
    } else {
        content
            .strip_suffix('\n')
            .unwrap_or(&content)
            .split('\n')
            .collect()
    };
    let mut emitted_lines: Vec<String> = Vec::new();
    for &line in &raw_lines {
        if let Some((ref stop, mode)) = stopat {
            let matched = match mode {
                StopAtMode::Begin => line.starts_with(stop.as_str()),
                StopAtMode::End => line.ends_with(stop.as_str()),
                StopAtMode::Contain => line.contains(stop.as_str()),
                StopAtMode::Match => line == stop.as_str(),
            };
            if matched {
                break;
            }
        }
        let t = if fmt.trim {
            line.trim().to_string()
        } else {
            line.to_string()
        };
        emitted_lines.push(t);
    }
    let doc = require_active_doc_mut(session)?;
    if !append || doc.current_para.is_none() {
        let idx = doc.blocks.len();
        doc.blocks
            .push(DocxBlockItem::Paragraph(DocxParagraph::default()));
        doc.current_para = Some(ParaTarget::Body(idx));
    }
    if emitted_lines.is_empty() {
        return Ok(());
    }
    let para = doc
        .current_paragraph_mut()
        .ok_or_else(|| SessionError::runtime(198, "no active paragraph"))?;
    let total = emitted_lines.len();
    for (idx, t) in emitted_lines.into_iter().enumerate() {
        // Stata emits a `<w:br/>` after every emitted line (including the final line,
        // even when the source text file lacks a trailing newline).
        let lb = if idx + 1 < total {
            1
        } else {
            1 + fmt.linebreaks_after
        };
        para.runs.push(DocxRun::Text {
            text: t,
            bold: fmt.bold,
            italic: fmt.italic,
            underline: fmt.underline.clone(),
            strikeout: fmt.strikeout,
            allcaps: fmt.allcaps,
            smallcaps: fmt.smallcaps,
            superscript: fmt.superscript,
            subscript: fmt.subscript,
            font_name: fmt
                .font_name
                .clone()
                .or_else(|| para.default_font_name.clone()),
            font_size_half_pt: fmt.font_size_half_pt.or(para.default_font_size_half_pt),
            color_hex: fmt
                .color_hex
                .clone()
                .or_else(|| para.default_color_hex.clone()),
            shading: fmt.shading.clone(),
            linebreaks_after: lb,
            hyperlink: fmt.hyperlink.clone(),
        });
    }
    Ok(())
}

fn exec_pagenumber(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    if require_active_doc(session)?.current_para.is_none() {
        return Err(SessionError::runtime(
            198,
            "no active paragraph; use putdocx paragraph first",
        ));
    }
    let (_main, opts_raw) = split_options(tail);
    let mut total_pages = false;
    let mut fmt = TextFormatOpts::default();
    for opt in parse_options(opts_raw)? {
        if opt.name == "totalpages" && opt.arg.is_none() {
            total_pages = true;
        } else if !parse_text_format_opt(&mut fmt, &opt.name, opt.arg.as_deref())? {
            return Err(SessionError::option_not_allowed(&opt.name));
        }
    }
    let doc = require_active_doc_mut(session)?;
    let para = doc
        .current_paragraph_mut()
        .ok_or_else(|| SessionError::runtime(198, "no active paragraph"))?;
    para.runs.push(DocxRun::PageNumber { total_pages });
    Ok(())
}

const BODY_IMAGE_MAX_WIDTH_EMU: u64 = 5_943_600; // 6.5 in (Stata 19.5 default page body width)

fn exec_image(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let has_para = require_active_doc(session)?.current_para.is_some();
    let (main, opts_raw) = split_options(tail);
    let tokens = split_quoted_tokens(main.trim())?;
    if tokens.is_empty() {
        return Err(SessionError::runtime(100, "filename required"));
    }
    if !has_para {
        return Err(SessionError::runtime(
            198,
            "no active paragraph; use putdocx paragraph first",
        ));
    }
    if tokens.len() != 1 {
        return Err(SessionError::syntax("putdocx image requires a filename"));
    }
    let raw_path = unquote_stata_string(&tokens[0])?;
    if raw_path.trim().is_empty() {
        return Err(SessionError::runtime(100, "filename required"));
    }
    let mut width_emu: Option<u64> = None;
    let mut height_emu: Option<u64> = None;
    let mut linebreaks_after = 0usize;
    let mut link = false;
    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("width", Some(s)) => width_emu = parse_image_length_emu(s)?,
            ("height", Some(s)) => height_emu = parse_image_length_emu(s)?,
            ("linebreak", None) => linebreaks_after += 1,
            ("linebreak", Some(s)) => {
                let n: usize = s
                    .trim()
                    .parse()
                    .map_err(|_| SessionError::syntax(format!("invalid linebreak({s})")))?;
                if n == 0 {
                    return Err(SessionError::syntax("linebreak() must be positive"));
                }
                linebreaks_after += n;
            }
            ("link", None) => link = true,
            ("halign", Some(_)) => {}
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }
    // Black-box Stata 19.5: body images without explicit `width()` cap at the `begin` section's
    // usable body width across all subsequent sections; explicit `width()` caps at the current section.
    let cap_width_emu = {
        let doc = require_active_doc(session)?;
        let sec = if width_emu.is_some() {
            doc.sections.last()
        } else {
            doc.sections.first()
        };
        sec.map_or(BODY_IMAGE_MAX_WIDTH_EMU, SectionProps::body_width_emu)
    };
    let resolved_path = session.resolve_read_path(&raw_path)?;
    let (ext, bytes, default_w, default_h) = read_image_file(session, &raw_path)?;
    let (w, h) = resolve_image_emu(
        width_emu,
        height_emu,
        default_w,
        default_h,
        cap_width_emu,
        false,
        true,
    );
    let doc = require_active_doc_mut(session)?;
    let (media_id, link_target) = if link {
        (None, Some(format!("file:{}", resolved_path.display())))
    } else {
        let mid = doc.media.len();
        doc.media.push(DocxMedia { ext, bytes });
        (Some(mid), None)
    };
    let para = doc
        .current_paragraph_mut()
        .ok_or_else(|| SessionError::runtime(198, "no active paragraph"))?;
    para.runs.push(DocxRun::Image {
        media_id,
        link_target,
        width_emu: w,
        height_emu: h,
        linebreaks_after,
    });
    Ok(())
}

fn exec_pagebreak(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let _ = require_active_doc(session)?;
    let (main, opts) = split_options(tail);
    if !opts.trim().is_empty() || tail.contains(',') {
        return Err(SessionError::runtime(101, "options not allowed"));
    }
    if !main.trim().is_empty() {
        return Err(SessionError::syntax("putdocx pagebreak takes no arguments"));
    }
    let doc = require_active_doc_mut(session)?;
    doc.blocks.push(DocxBlockItem::PageBreak);
    doc.current_para = None;
    Ok(())
}

fn exec_sectionbreak(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let _ = require_active_doc(session)?;
    let (main, opts_raw) = split_options(tail);
    if !main.trim().is_empty() {
        return Err(SessionError::syntax(
            "putdocx sectionbreak takes no arguments",
        ));
    }
    let (mut next_sec, saw_pagenum) = match parse_section_opts(opts_raw, false) {
        Ok(res) => res,
        Err(SectionOptError::Syntax(e)) => return Err(e),
        Err(SectionOptError::Value(e)) => {
            // Black-box Stata 19.5: invalid option values in `putdocx sectionbreak`
            // (e.g. `pagesize(bogus)`, `pagenum(DECIMAL)`) clear the active document,
            // while option-syntax errors (unknown or duplicate options) leave it intact.
            session.data_glue_state_mut().putdocx = None;
            return Err(e);
        }
    };
    let doc = require_active_doc_mut(session)?;
    // Stata's `putdocx sectionbreak` inherits header, footer, and pgNumType when not overridden.
    if next_sec.header.is_none() {
        next_sec.header = doc.sections.last().and_then(|s| s.header.clone());
    }
    if next_sec.footer.is_none() {
        next_sec.footer = doc.sections.last().and_then(|s| s.footer.clone());
    }
    if !saw_pagenum && let Some(prev) = doc.sections.last() {
        next_sec.pagenum_fmt = prev.pagenum_fmt.clone();
        next_sec.pagenum_start = prev.pagenum_start;
    }
    for h in next_sec.extra_headers.iter().chain(next_sec.header.iter()) {
        doc.headers.entry(h.clone()).or_default();
    }
    for f in next_sec.extra_footers.iter().chain(next_sec.footer.iter()) {
        doc.footers.entry(f.clone()).or_default();
    }
    // Close the current section here; the new section's props apply to subsequent blocks.
    let finished_sec_idx = doc.sections.len() - 1;
    doc.blocks
        .push(DocxBlockItem::SectionBreak(finished_sec_idx));
    doc.sections.push(next_sec);
    doc.current_para = None;
    Ok(())
}

// =============================================================================================
// Subcommand: table
// =============================================================================================

fn exec_table(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let _ = require_active_doc(session)?;
    let (main, opts_raw) = split_options(tail);
    let main = main.trim();
    if main.is_empty() {
        return Err(SessionError::syntax("putdocx table requires a table name"));
    }
    let (tbl_name, after_name) = split_ident_prefix(main)
        .ok_or_else(|| SessionError::syntax("putdocx table: invalid table name"))?;
    let after_name = after_name.trim_start();
    if after_name.starts_with('(') {
        exec_table_cell_or_range(session, tbl_name, after_name, opts_raw)
    } else if let Some(rhs) = after_name.strip_prefix('=') {
        exec_table_create(session, tbl_name, rhs.trim(), opts_raw)
    } else {
        Err(SessionError::syntax(format!(
            "putdocx table: invalid syntax near '{after_name}'"
        )))
    }
}

fn split_ident_prefix(s: &str) -> Option<(&str, &str)> {
    let bytes = s.as_bytes();
    if bytes.is_empty() || !(bytes[0].is_ascii_alphabetic() || bytes[0] == b'_') {
        return None;
    }
    let mut i = 1;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
        i += 1;
    }
    Some((&s[..i], &s[i..]))
}

fn exec_table_create(
    session: &mut StataSession,
    tbl_name: &str,
    rhs: &str,
    opts_raw: &str,
) -> Result<(), SessionError> {
    let mut title: Option<String> = None;
    let mut notes: Vec<String> = Vec::new();
    let mut memtable = false;
    let mut varnames = false;
    let mut obsno = false;
    let mut rownames = false;
    let mut colnames = false;
    let mut nformat: Option<String> = None;
    let mut halign: Option<String> = None;
    let mut toheader: Option<String> = None;
    let mut tofooter: Option<String> = None;
    let mut autofit_contents = false;
    let mut tbl_borders: BTreeMap<String, BorderSpec> = BTreeMap::new();
    let mut saw_empty_border = false;
    let mut saw_nonempty_border = false;
    let mut saw_empty_width = false;
    if has_whitespace_only_paren_opt(opts_raw, "border") {
        return Err(SessionError::syntax("invalid border()"));
    }
    if has_whitespace_only_paren_opt(opts_raw, "width") {
        return Err(SessionError::syntax("invalid width()"));
    }
    if has_whitespace_only_paren_opt(opts_raw, "cellmargin") {
        return Err(SessionError::syntax("invalid cellmargin()"));
    }

    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("title", Some(arg)) => {
                let t = unquote_or_trim(arg)?;
                if !t.is_empty() {
                    title = Some(t);
                }
            }
            ("note", Some(arg)) => {
                let n = unquote_or_trim(arg)?;
                notes.push(n);
            }
            ("memtable", None) => memtable = true,
            ("varnames", None) => varnames = true,
            ("obsno", None) => obsno = true,
            ("rownames", None) => rownames = true,
            ("colnames", None) => colnames = true,
            ("toheader", Some(arg)) => toheader = Some(unquote_or_trim(arg)?),
            ("tofooter", Some(arg)) => tofooter = Some(unquote_or_trim(arg)?),
            ("nosubtitles", None)
            | ("multipage", None)
            | ("keepwithnext", None)
            | ("nokeepwithnext", None)
            | ("bold", None)
            | ("italic", None) => {}
            ("nformat", Some(s)) => {
                let nf = unquote_or_trim(s)?;
                if format_display(StataNum::Finite(0.0), &nf).is_none() {
                    return Err(SessionError::runtime(198, format!("invalid %fmt '{nf}'")));
                }
                nformat = Some(nf);
            }
            ("halign", Some(s)) => halign = Some(normalize_halign(s)?),
            ("layout", Some(s)) => {
                let lv = unquote_or_trim(s)?.to_ascii_lowercase();
                if lv == "autofitcontents" {
                    autofit_contents = true;
                }
            }
            ("border", None) => {
                return Err(SessionError::syntax(
                    "option border() incorrectly specified",
                ));
            }
            ("border", Some("")) => {
                if saw_empty_border {
                    return Err(SessionError::syntax(
                        "option border() specified more than once",
                    ));
                }
                saw_empty_border = true;
            }
            ("border", Some(s)) => {
                saw_nonempty_border = true;
                for (side, spec) in parse_border_opt(s, true)? {
                    tbl_borders.insert(side, spec);
                }
            }
            ("width", None) => {
                return Err(SessionError::syntax("option width() incorrectly specified"));
            }
            ("width", Some("")) => {
                if saw_empty_width {
                    return Err(SessionError::syntax(
                        "option width() specified more than once",
                    ));
                }
                saw_empty_width = true;
            }
            ("width", Some(s)) => {
                if saw_empty_width {
                    return Err(SessionError::syntax(
                        "option width() may not be combined with width(...)",
                    ));
                }
                validate_table_width_opt(session, s)?;
            }
            ("cellmargin", Some(s)) => validate_cellmargin_opt(s)?,
            ("cellspacing", Some(s)) => {
                if !s.is_empty() {
                    parse_length_emu(s)?;
                }
            }
            ("indent", Some(s)) => {
                if !s.is_empty() {
                    parse_length_emu(s)?;
                }
            }
            ("headerrow", Some(_)) | ("valign", Some(_)) | ("margin", Some(_)) => {}
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }
    if saw_empty_border && saw_nonempty_border {
        return Err(SessionError::syntax(
            "option border() may not be combined with border(...)",
        ));
    }
    if toheader.is_some() && tofooter.is_some() {
        return Err(SessionError::syntax(
            "options toheader() and tofooter() may not be combined",
        ));
    }

    let sec_usable_twips = require_active_doc(session)?
        .sections
        .last()
        .map_or(9360, SectionProps::usable_width_twips);

    let mut tables: Vec<DocxTable> = if rhs.starts_with('(') {
        if varnames || obsno || rownames || colnames || nformat.is_some() {
            return Err(SessionError::syntax(
                "data/matrix options not allowed for manual table",
            ));
        }
        vec![build_manual_table(rhs)?]
    } else if let Some(after) = strip_keyword_call(rhs, "data") {
        if nformat.is_some() || rownames || colnames {
            return Err(SessionError::syntax(
                "option not allowed with putdocx table = data()",
            ));
        }
        let (tbl, had_if_in) = build_data_table(session, after, varnames, obsno)?;
        if had_if_in {
            session.clear_displayed_etable();
        }
        vec![tbl]
    } else if let Some(after) = strip_keyword_call(rhs, "matrix") {
        if varnames || obsno {
            return Err(SessionError::syntax(
                "option not allowed with putdocx table = matrix()",
            ));
        }
        vec![build_matrix_table(
            session,
            after,
            rownames,
            colnames,
            nformat.as_deref(),
        )?]
    } else if rhs == "etable" || rhs.starts_with("etable(") || rhs.starts_with("etable ") {
        if varnames || obsno || rownames || colnames || nformat.is_some() {
            return Err(SessionError::syntax(
                "option not allowed with putdocx table = etable",
            ));
        }
        let mut etables = build_etable(session, rhs)?;
        for tbl in &mut etables {
            apply_etable_default_borders(tbl);
        }
        etables
    } else {
        return Err(SessionError::syntax(format!(
            "putdocx table: invalid table specification '{rhs}'"
        )));
    };

    let ntables = tables.len();
    for (tidx, table) in tables.iter_mut().enumerate() {
        table.halign = halign.clone();
        table.section_usable_twips = sec_usable_twips;
        table.autofit_contents = autofit_contents;
        for (side, spec) in &tbl_borders {
            merge_border_spec(&mut table.borders, side.clone(), spec.clone());
        }
        if tidx == 0
            && let Some(ref t) = title
        {
            let mut title_cell = DocxCell::from_text(t.clone());
            title_cell.colspan = table.ncols;
            table.rows.insert(
                0,
                DocxRow {
                    cells: vec![title_cell],
                },
            );
        }
        if tidx + 1 == ntables && !notes.is_empty() {
            let mut note_cell = DocxCell {
                colspan: table.ncols,
                ..Default::default()
            };
            for (idx, n) in notes.iter().enumerate() {
                let mut run = DocxRun::plain_text(n.clone());
                if idx + 1 < notes.len()
                    && let DocxRun::Text {
                        linebreaks_after, ..
                    } = &mut run
                {
                    *linebreaks_after = 1;
                }
                note_cell.runs.push(run);
            }
            table.rows.push(DocxRow {
                cells: vec![note_cell],
            });
        }
    }

    let doc = require_active_doc_mut(session)?;
    // Validate toheader/tofooter target before mutating table_store.
    if let Some(ref hname) = toheader
        && !doc.headers.contains_key(hname)
    {
        return Err(SessionError::runtime(
            198,
            format!("header {hname} not defined"),
        ));
    }
    if let Some(ref fname) = tofooter
        && !doc.footers.contains_key(fname)
    {
        return Err(SessionError::runtime(
            198,
            format!("footer {fname} not defined"),
        ));
    }

    for (tidx, table) in tables.into_iter().enumerate() {
        let tid = doc.table_store.len();
        doc.table_store.push(table);
        if tidx == 0 {
            doc.table_names.insert(tbl_name.to_string(), tid);
        } else {
            doc.table_names
                .insert(format!("{tbl_name}_{}", tidx + 1), tid);
        }
        if !memtable {
            if let Some(ref hname) = toheader {
                if let Some(list) = doc.headers.get_mut(hname) {
                    list.push(HeaderFooterBlock::Table(tid));
                }
            } else if let Some(ref fname) = tofooter {
                if let Some(list) = doc.footers.get_mut(fname) {
                    list.push(HeaderFooterBlock::Table(tid));
                }
            } else {
                doc.blocks.push(DocxBlockItem::Table(tid));
            }
        }
    }
    doc.current_para = None;
    Ok(())
}

fn parse_positive_literal_dim(raw: &str) -> Result<usize, SessionError> {
    let s = raw.trim();
    let v: f64 = s
        .parse()
        .map_err(|_| SessionError::runtime(198, format!("invalid table dimension '{s}'")))?;
    if !(v >= 1.0 && v.is_finite() && v <= 1_000_000.0) {
        return Err(SessionError::runtime(
            198,
            format!("invalid positive table dimension '{s}'"),
        ));
    }
    Ok(v.trunc() as usize)
}

fn build_manual_table(rhs: &str) -> Result<DocxTable, SessionError> {
    let inner = extract_single_paren_expr(rhs)
        .ok_or_else(|| SessionError::syntax("putdocx table: expected (#rows, #cols)"))?;
    let parts = split_comma_args(inner);
    if parts.len() != 2 {
        return Err(SessionError::syntax(
            "putdocx table: expected (#rows, #cols)",
        ));
    }
    let nrows = parse_positive_literal_dim(&parts[0])?;
    let ncols = parse_positive_literal_dim(&parts[1])?;
    let rows = (0..nrows)
        .map(|_| DocxRow {
            cells: vec![DocxCell::default(); ncols],
        })
        .collect();
    Ok(DocxTable {
        ncols,
        rows,
        halign: None,
        section_usable_twips: 9360,
        autofit_contents: false,
        borders: BTreeMap::new(),
    })
}

fn has_ts_operator(tok: &str) -> bool {
    let Some((prefix, _)) = tok.split_once('.') else {
        return false;
    };
    let p = prefix.trim();
    if p.is_empty() {
        return false;
    }
    let first = p.as_bytes()[0].to_ascii_uppercase();
    matches!(first, b'L' | b'F' | b'D' | b'S')
        && p[1..].bytes().all(|b| {
            b.is_ascii_digit() || matches!(b.to_ascii_uppercase(), b'L' | b'F' | b'D' | b'S')
        })
}

fn resolve_varlist_allowing_duplicates(
    ds: &crate::dataset::StataDataset,
    raw: &str,
) -> Result<Vec<String>, SessionError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SessionError::runtime(102, "varlist required"));
    }
    let raw_toks: Vec<&str> = trimmed.split_whitespace().collect();
    let mut coalesced: Vec<String> = Vec::with_capacity(raw_toks.len());
    let mut ti = 0usize;
    while ti < raw_toks.len() {
        let tok = raw_toks[ti];
        if tok == "-" && !coalesced.is_empty() && ti + 1 < raw_toks.len() {
            if let Some(last) = coalesced.last_mut() {
                last.push('-');
                last.push_str(raw_toks[ti + 1]);
            }
            ti += 2;
        } else if tok.ends_with('-') && tok.len() > 1 && ti + 1 < raw_toks.len() {
            coalesced.push(format!("{tok}{}", raw_toks[ti + 1]));
            ti += 2;
        } else if tok.starts_with('-') && tok.len() > 1 && !coalesced.is_empty() {
            if let Some(last) = coalesced.last_mut() {
                last.push_str(tok);
            }
            ti += 1;
        } else {
            coalesced.push(tok.to_string());
            ti += 1;
        }
    }
    let mut vars = Vec::new();
    for tok in &coalesced {
        if has_ts_operator(tok) {
            return Err(SessionError::runtime(
                101,
                "time-series operators not allowed",
            ));
        }
        if let Some((lhs, rhs)) = tok.split_once('-')
            && !lhs.is_empty()
            && !rhs.is_empty()
            && !rhs.contains('-')
            && !lhs.contains(['*', '?'])
            && !rhs.contains(['*', '?'])
        {
            let l_res = resolve_varlist(ds, lhs, false)?;
            let r_res = resolve_varlist(ds, rhs, false)?;
            if l_res.len() == 1
                && r_res.len() == 1
                && let (Some(i_a), Some(i_b)) = (
                    ds.variables().iter().position(|v| v.name == l_res[0]),
                    ds.variables().iter().position(|v| v.name == r_res[0]),
                )
                && i_a > i_b
            {
                return Err(SessionError::runtime(111, "variables out of order"));
            }
        }
        let expanded = resolve_varlist(ds, tok, false)?;
        vars.extend(expanded);
    }
    if vars.is_empty() {
        return Err(SessionError::runtime(102, "varlist required"));
    }
    Ok(vars)
}

fn build_data_table(
    session: &StataSession,
    after_data: &str,
    varnames: bool,
    obsno: bool,
) -> Result<(DocxTable, bool), SessionError> {
    let (inner, trailing) = extract_leading_paren(after_data)
        .ok_or_else(|| SessionError::syntax("putdocx table: invalid data(varlist)"))?;
    let inner_trim = inner.trim();
    if inner_trim.is_empty() {
        return Err(SessionError::syntax("putdocx table: varlist required"));
    }
    let inner_unq = unquote_or_trim(inner_trim)?;
    if session.dataset().variables().is_empty() && inner_unq.trim().is_empty() {
        return Err(SessionError::runtime(102, "varlist required"));
    }
    let vars = resolve_varlist_allowing_duplicates(session.dataset(), &inner_unq)?;
    let (rem, if_cond, in_range) = extract_if_in(trailing.trim())?;
    let had_if_in = if_cond.is_some() || in_range.is_some();
    if !rem.trim().is_empty() {
        return Err(SessionError::syntax(format!(
            "putdocx table data(): unexpected '{}'",
            rem.trim()
        )));
    }
    let mask = eval_row_mask(session, if_cond.as_deref(), in_range.as_ref())?;
    let selected: Vec<usize> = mask
        .iter()
        .enumerate()
        .filter_map(|(i, &keep)| keep.then_some(i))
        .collect();
    if selected.is_empty() {
        return Err(SessionError::runtime(2000, "no observations"));
    }

    let ncols = vars.len() + usize::from(obsno);
    let mut rows = Vec::with_capacity(selected.len() + usize::from(varnames));
    if varnames {
        let mut cells = Vec::with_capacity(ncols);
        if obsno {
            cells.push(DocxCell::default());
        }
        for v in &vars {
            cells.push(DocxCell::from_text(v.clone()));
        }
        rows.push(DocxRow { cells });
    }
    let ds = session.dataset();
    for row_idx in selected {
        let mut cells = Vec::with_capacity(ncols);
        if obsno {
            cells.push(DocxCell::from_text((row_idx + 1).to_string()));
        }
        for vname in &vars {
            let var = ds
                .variable(vname)
                .ok_or_else(|| SessionError::runtime(111, format!("variable {vname} not found")))?;
            let val = var
                .data()
                .get(row_idx)
                .unwrap_or(StataValue::Numeric(StataNum::Missing(StataMissing::Dot)));
            let text = format_dataset_cell(ds, var, &val);
            cells.push(DocxCell::from_text(text));
        }
        rows.push(DocxRow { cells });
    }
    Ok((
        DocxTable {
            ncols,
            rows,
            halign: None,
            section_usable_twips: 9360,
            autofit_contents: false,
            borders: BTreeMap::new(),
        },
        had_if_in,
    ))
}

fn format_dataset_cell(
    ds: &crate::dataset::StataDataset,
    var: &crate::dataset::StataVariable,
    val: &StataValue,
) -> String {
    match val {
        StataValue::Str(s) => s.clone(),
        StataValue::StrBytes(b) => String::from_utf8_lossy(b).into_owned(),
        StataValue::StrL(v) => String::from_utf8_lossy(v.as_bytes()).into_owned(),
        StataValue::Numeric(StataNum::Missing(m)) => m.to_string(),
        StataValue::Numeric(StataNum::Finite(x)) => {
            if let Some(lbl_name) = var.value_label_name.as_deref()
                && x.fract() == 0.0
                && *x >= f64::from(i32::MIN)
                && *x <= f64::from(i32::MAX)
                && let Some(lbl_map) = ds.value_labels().get(lbl_name)
                && let Some(lbl_text) = lbl_map.get(&(*x as i32))
            {
                return lbl_text.clone();
            }
            if !var.display_format.is_empty()
                && let Some(s) = format_display(StataNum::Finite(*x), &var.display_format)
            {
                return s.trim().to_string();
            }
            format_display(StataNum::Finite(*x), "%10.0g")
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| x.to_string())
        }
    }
}

fn resolve_matrix_or_expr(
    session: &StataSession,
    raw_expr: &str,
) -> Result<StataMatrix, SessionError> {
    let trimmed = raw_expr.trim();
    if let Some(inner) = trimmed.strip_prefix("e(").and_then(|s| s.strip_suffix(')')) {
        let key = inner.trim();
        if let Some(m) = session.e_returns().get_matrix(key) {
            return Ok(m.clone());
        }
        // Black-box Stata 19.5: `matrix(e(nosuch))` evaluates to 1x1 missing matrix `[.]`.
        return Ok(StataMatrix::new(
            1,
            1,
            vec![(String::new(), "r1".to_string())],
            vec![(String::new(), "c1".to_string())],
            vec![MatrixCell::Missing(StataMissing::Dot)],
        ));
    }
    if let Some(inner) = trimmed.strip_prefix("r(").and_then(|s| s.strip_suffix(')')) {
        let key = inner.trim();
        if let Some(m) = session.r_returns().get_matrix(key) {
            return Ok(m.clone());
        }
        return Ok(StataMatrix::new(
            1,
            1,
            vec![(String::new(), "r1".to_string())],
            vec![(String::new(), "c1".to_string())],
            vec![MatrixCell::Missing(StataMissing::Dot)],
        ));
    }
    if let Some(m) = session.matrix(trimmed) {
        return Ok(m.clone());
    }
    if let Ok(m) = crate::estimation::postest::eval_matrix_expr(session, trimmed) {
        return Ok(m);
    }
    if let Some(sc) = session.scalar(trimmed) {
        let cell = match sc {
            StataScalar::Float(v) => MatrixCell::Finite(*v),
            StataScalar::Missing(m) => MatrixCell::Missing(*m),
            StataScalar::String(_) => MatrixCell::Missing(StataMissing::Dot),
        };
        return Ok(StataMatrix::new(
            1,
            1,
            vec![(String::new(), "r1".to_string())],
            vec![(String::new(), "c1".to_string())],
            vec![cell],
        ));
    }
    Err(SessionError::runtime(
        111,
        format!("matrix {trimmed} not found"),
    ))
}

fn build_matrix_table(
    session: &StataSession,
    after_mat: &str,
    rownames: bool,
    colnames: bool,
    nformat: Option<&str>,
) -> Result<DocxTable, SessionError> {
    let (inner, trailing) = extract_leading_paren(after_mat)
        .ok_or_else(|| SessionError::syntax("putdocx table: invalid matrix(name)"))?;
    if !trailing.trim().is_empty() {
        return Err(SessionError::syntax(format!(
            "putdocx table matrix(): unexpected '{}'",
            trailing.trim()
        )));
    }
    let mat_expr = unquote_or_trim(inner)?;
    let mat = resolve_matrix_or_expr(session, &mat_expr)?;
    let ncols = mat.cols + usize::from(rownames);
    if ncols == 0 || mat.rows == 0 {
        return Err(SessionError::runtime(198, "matrix is empty"));
    }
    let mut rows = Vec::with_capacity(mat.rows + usize::from(colnames));
    if colnames {
        let mut cells = Vec::with_capacity(ncols);
        if rownames {
            cells.push(DocxCell::default());
        }
        for c in 0..mat.cols {
            let lbl = mat
                .col_stripes
                .get(c)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| format!("c{}", c + 1));
            cells.push(DocxCell::from_text(lbl));
        }
        rows.push(DocxRow { cells });
    }
    for r in 0..mat.rows {
        let mut cells = Vec::with_capacity(ncols);
        if rownames {
            let lbl = mat
                .row_stripes
                .get(r)
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| format!("r{}", r + 1));
            cells.push(DocxCell::from_text(lbl));
        }
        for c in 0..mat.cols {
            let cell = mat
                .values
                .get(r * mat.cols + c)
                .copied()
                .unwrap_or(MatrixCell::Missing(StataMissing::Dot));
            let text = match cell {
                MatrixCell::Missing(m) => m.to_string(),
                MatrixCell::Finite(v) => {
                    let fmt = nformat.unwrap_or("%12.0g");
                    format_display(StataNum::Finite(v), fmt)
                        .map(|s| s.trim().to_string())
                        .unwrap_or_else(|| v.to_string())
                }
            };
            cells.push(DocxCell::from_text(text));
        }
        rows.push(DocxRow { cells });
    }
    Ok(DocxTable {
        ncols,
        rows,
        halign: None,
        section_usable_twips: 9360,
        autofit_contents: false,
        borders: BTreeMap::new(),
    })
}

fn r_table_matches_estimation(rt: &StataMatrix, est: &EstimationResult) -> bool {
    let p = est.b.len();
    if rt.rows < 6 || rt.cols < p || rt.col_stripes.len() != rt.cols || est.stripes.len() != p {
        return false;
    }
    // Allow the trailing `_diparm*` transformed auxiliary columns of `streg` (Weibull `p`, `1/p`).
    // The rows of every other command's derived parameters are built from `e(b)` below.
    if rt.cols > p
        && !(est.cmd == "streg"
            && (rt.col_stripes[p..].iter()).all(|(eq, _)| eq.starts_with("_diparm")))
    {
        return false;
    }
    for c in 0..p {
        if rt.col_stripes[c] != est.stripes[c] {
            return false;
        }
        let est_b = est.b[c];
        let eform = rt.rows > 8
            && matches!(
                rt.values.get(8 * rt.cols + c),
                Some(MatrixCell::Finite(v)) if *v != 0.0
            );
        let apply_eform = eform && est.stripes[c].0 != "/";
        let prop_scale = if est.cmd == "proportion" && est.macros.contains_key("percent") {
            100.0
        } else {
            1.0
        };
        match rt.values.get(c) {
            Some(MatrixCell::Finite(v)) => {
                let expected = if apply_eform {
                    est_b.exp()
                } else {
                    est_b * prop_scale
                };
                if (*v - expected).abs() > 1e-6 * (1.0 + expected.abs()) {
                    return false;
                }
            }
            Some(MatrixCell::Missing(_)) => {
                if est_b.is_finite() && est_b != 0.0 {
                    return false;
                }
            }
            None => return false,
        }
        // Also verify SEs match `est.v` so a re-fit with identical point estimates but
        // different VCE (e.g. `logit, vce(cluster id)` -> `glm, family(binomial)`) never
        // reuses stale standard errors.
        let est_var = est.v.get(c * p + c).copied().unwrap_or(f64::NAN);
        let est_se = if est_var.is_finite() && est_var > 0.0 {
            Some(est_var.sqrt() * prop_scale)
        } else {
            None
        };
        match (rt.values.get(rt.cols + c), est_se) {
            (Some(MatrixCell::Finite(rt_se)), Some(raw_se)) => {
                let expected_se = if apply_eform {
                    est_b.exp() * raw_se
                } else {
                    raw_se
                };
                if (*rt_se - expected_se).abs() > 1e-5 * (1.0 + expected_se.abs()) {
                    return false;
                }
            }
            (Some(MatrixCell::Finite(_)), None) | (Some(MatrixCell::Missing(_)), Some(_)) => {
                return false;
            }
            _ => {}
        }
    }
    true
}

fn infer_margins_deriv_from_cmdline(cmdline: &str) -> Option<String> {
    let (_, opts) = split_options(cmdline);
    if let Ok(parsed) = parse_options(opts) {
        for opt in parsed {
            match opt.name.to_ascii_lowercase().as_str() {
                "dydx" => return Some("dy/dx".to_string()),
                "eyex" => return Some("ey/ex".to_string()),
                "eydx" => return Some("ey/dx".to_string()),
                "dyex" => return Some("dy/ex".to_string()),
                _ => {}
            }
        }
    }
    None
}

fn stub_abbrev_var(name: &str, max_len: usize) -> String {
    let chars: Vec<char> = name.chars().collect();
    if chars.len() <= max_len || max_len < 3 {
        return name.to_string();
    }
    let prefix: String = chars[..max_len - 2].iter().collect();
    let last = chars[chars.len() - 1];
    format!("{prefix}~{last}")
}

fn stub_abbrev_label(label: &str, max_len: usize) -> String {
    let chars: Vec<char> = label.chars().collect();
    if chars.len() <= max_len || max_len < 3 {
        return label.to_string();
    }
    let prefix: String = chars[..max_len - 2].iter().collect();
    format!("{prefix}..")
}

/// Parse a `margins` contrast stripe such as `r2vs1.g`, `a3vs2.g`, `ar2vs1.g`.
/// Returns `(var_name, lhs_code, rhs_code)`.
fn parse_contrast_stripe(term: &str) -> Option<(&str, &str, &str)> {
    let (prefix, var) = term.split_once('.')?;
    if var.is_empty() || prefix.is_empty() {
        return None;
    }
    let (lhs_raw, rhs_raw) = prefix.split_once("vs")?;
    let lhs = lhs_raw.trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let rhs = rhs_raw.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    if !lhs.is_empty()
        && !rhs.is_empty()
        && lhs.bytes().all(|b| b.is_ascii_digit() || b == b'-')
        && rhs.bytes().all(|b| b.is_ascii_digit() || b == b'-')
    {
        Some((var, lhs, rhs))
    } else {
        None
    }
}

fn invert_small_matrix(a: &[f64], n: usize) -> Option<Vec<f64>> {
    if n == 0 || a.len() != n * n {
        return None;
    }
    let mut aug = vec![0.0_f64; n * (2 * n)];
    for r in 0..n {
        for c in 0..n {
            aug[r * (2 * n) + c] = a[r * n + c];
        }
        aug[r * (2 * n) + n + r] = 1.0;
    }
    for col in 0..n {
        let mut pivot_row = col;
        let mut best = aug[col * (2 * n) + col].abs();
        for r in (col + 1)..n {
            let v = aug[r * (2 * n) + col].abs();
            if v > best {
                best = v;
                pivot_row = r;
            }
        }
        if best < 1e-15 {
            return None;
        }
        if pivot_row != col {
            for c in 0..(2 * n) {
                aug.swap(col * (2 * n) + c, pivot_row * (2 * n) + c);
            }
        }
        let piv = aug[col * (2 * n) + col];
        for c in 0..(2 * n) {
            aug[col * (2 * n) + c] /= piv;
        }
        for r in 0..n {
            if r == col {
                continue;
            }
            let factor = aug[r * (2 * n) + col];
            if factor != 0.0 {
                for c in 0..(2 * n) {
                    aug[r * (2 * n) + c] -= factor * aug[col * (2 * n) + c];
                }
            }
        }
    }
    let mut inv = vec![0.0_f64; n * n];
    for r in 0..n {
        for c in 0..n {
            inv[r * n + c] = aug[r * (2 * n) + n + c];
        }
    }
    Some(inv)
}

fn build_etable_margins_contrast(
    session: &StataSession,
    table_mat: &StataMatrix,
    level_str: &str,
    vce_banner: Option<&str>,
    requested_idx: Option<usize>,
) -> Result<Vec<DocxTable>, SessionError> {
    let r = session.r_returns();
    let df_r = r.scalars.get("df_r").and_then(|s| match s {
        StataScalar::Float(v) if v.is_finite() && *v > 0.0 => Some(*v),
        _ => None,
    });
    let cell_f64 = |row: usize, col: usize| -> Option<f64> {
        match table_mat.values.get(row * table_mat.cols + col)? {
            MatrixCell::Finite(v) => Some(*v),
            MatrixCell::Missing(_) => None,
        }
    };
    let fmt_opt = |v: Option<f64>, fmt: &str| -> String {
        v.filter(|x| x.is_finite())
            .and_then(|x| {
                if matches!(fmt, "%21x" | "%-21x") {
                    Some(crate::session::format_stata_hex21(x))
                } else {
                    format_display(StataNum::Finite(x), fmt)
                }
            })
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };

    // Group contrast columns by variable name (preserving order).
    let mut items: Vec<(String, String, usize)> = Vec::with_capacity(table_mat.cols);
    for c in 0..table_mat.cols {
        let (_, term) = table_mat.col_stripes.get(c).cloned().unwrap_or_default();
        if let Some((var, lhs, rhs)) = parse_contrast_stripe(&term) {
            let (l_lbl, _) = lookup_var_value_label(session, var, lhs);
            let (r_lbl, _) = lookup_var_value_label(session, var, rhs);
            items.push((var.to_string(), format!("({l_lbl} vs {r_lbl})"), c));
        }
    }

    // Table 1: Joint F / chi2 test table (4 columns).
    let mut t1_rows = Vec::new();
    let (stat_name, p_name) = if df_r.is_some() {
        ("F", "P>F")
    } else {
        ("chi2", "P>chi2")
    };
    t1_rows.push(DocxRow {
        cells: vec![
            DocxCell::default(),
            DocxCell::from_text("df".to_string()),
            DocxCell::from_text(stat_name.to_string()),
            DocxCell::from_text(p_name.to_string()),
        ],
    });
    let mut last_var = String::new();
    for (var, disp, c) in &items {
        if *var != last_var {
            last_var = var.clone();
            t1_rows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text(stub_abbrev_var(var, 12)),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                ],
            });
        }
        let t_val = cell_f64(2, *c);
        let f_val = t_val.map(|t| t * t);
        let p_val = cell_f64(3, *c);
        t1_rows.push(DocxRow {
            cells: vec![
                DocxCell::from_text(disp.clone()),
                DocxCell::from_text("1".to_string()),
                DocxCell::from_text(fmt_opt(f_val, "%8.2f")),
                DocxCell::from_text(fmt_opt(p_val, "%6.4f")),
            ],
        });
    }
    // Joint row when >= 2 contrasts using `r(b)` and `r(V)`.
    if items.len() >= 2
        && let (Some(b_mat), Some(v_mat)) = (r.get_matrix("b"), r.get_matrix("V"))
        && b_mat.cols == items.len()
        && v_mat.rows == items.len()
        && v_mat.cols == items.len()
    {
        let k = items.len();
        let b_vec: Option<Vec<f64>> = (0..k)
            .map(|i| match b_mat.values.get(i)? {
                MatrixCell::Finite(v) => Some(*v),
                _ => None,
            })
            .collect();
        let v_vec: Option<Vec<f64>> = (0..k * k)
            .map(|i| match v_mat.values.get(i)? {
                MatrixCell::Finite(v) => Some(*v),
                _ => None,
            })
            .collect();
        if let (Some(bv), Some(vv)) = (b_vec, v_vec)
            && let Some(vinv) = invert_small_matrix(&vv, k)
        {
            let mut quad = 0.0_f64;
            for i in 0..k {
                for j in 0..k {
                    quad += bv[i] * vinv[i * k + j] * bv[j];
                }
            }
            let (joint_stat, p_expr) = if let Some(dfr) = df_r {
                let f_j = quad / (k as f64);
                (f_j, format!("Ftail({k}, {dfr}, {f_j:.17e})"))
            } else {
                (quad, format!("chi2tail({k}, {quad:.17e})"))
            };
            let joint_p = eval_scalar_or_row0(session, &p_expr)
                .ok()
                .and_then(|v| match v {
                    StataValue::Numeric(StataNum::Finite(x)) => Some(x),
                    _ => None,
                });
            t1_rows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text("Joint ".to_string()),
                    DocxCell::from_text(k.to_string()),
                    DocxCell::from_text(fmt_opt(Some(joint_stat), "%8.2f")),
                    DocxCell::from_text(fmt_opt(joint_p, "%6.4f")),
                ],
            });
        }
    }
    if let Some(dfr) = df_r {
        t1_rows.push(DocxRow {
            cells: vec![DocxCell::default(); 4],
        });
        t1_rows.push(DocxRow {
            cells: vec![
                DocxCell::from_text("Denominator".to_string()),
                DocxCell::from_text(format!("{}", dfr.round() as i64)),
                DocxCell::default(),
                DocxCell::default(),
            ],
        });
    }
    let t1 = DocxTable {
        ncols: 4,
        rows: t1_rows,
        halign: None,
        section_usable_twips: 9360,
        autofit_contents: false,
        borders: BTreeMap::new(),
    };

    // Table 2: 5-column Contrast estimates table.
    let mut t2_rows = Vec::new();
    let se_hdr = if let Some(vb) = vce_banner {
        t2_rows.push(DocxRow {
            cells: vec![
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::from_text(vb.to_string()),
                DocxCell::default(),
                DocxCell::default(),
            ],
        });
        "std. err."
    } else {
        "Std. err."
    };
    let mut ci_hdr = DocxCell::from_text(format!("[{level_str}% conf. interval]"));
    ci_hdr.colspan = 2;
    t2_rows.push(DocxRow {
        cells: vec![
            DocxCell::default(),
            DocxCell::from_text("Contrast".to_string()),
            DocxCell::from_text(se_hdr.to_string()),
            ci_hdr,
        ],
    });
    let mut last_var2 = String::new();
    for (var, disp, c) in &items {
        if *var != last_var2 {
            last_var2 = var.clone();
            t2_rows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text(stub_abbrev_var(var, 12)),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                ],
            });
        }
        t2_rows.push(DocxRow {
            cells: vec![
                DocxCell::from_text(disp.clone()),
                DocxCell::from_text(fmt_opt(cell_f64(0, *c), "%9.0g")),
                DocxCell::from_text(fmt_opt(cell_f64(1, *c), "%9.0g")),
                DocxCell::from_text(fmt_opt(cell_f64(4, *c), "%9.0g")),
                DocxCell::from_text(fmt_opt(cell_f64(5, *c), "%9.0g")),
            ],
        });
    }
    let t2 = DocxTable {
        ncols: 5,
        rows: t2_rows,
        halign: None,
        section_usable_twips: 9360,
        autofit_contents: false,
        borders: BTreeMap::new(),
    };

    match requested_idx {
        None => Ok(vec![t1, t2]),
        Some(1) => Ok(vec![t1]),
        Some(2) => Ok(vec![t2]),
        Some(n) => Err(SessionError::runtime(
            125,
            format!("estimation table {n} out of range"),
        )),
    }
}

fn build_etable(session: &StataSession, rhs: &str) -> Result<Vec<DocxTable>, SessionError> {
    let rest = rhs.strip_prefix("etable").unwrap_or("").trim();
    let requested_idx: Option<usize> = if !rest.is_empty() {
        let inner = extract_single_paren_expr(rest)
            .ok_or_else(|| SessionError::syntax(format!("invalid etable specification '{rhs}'")))?;
        Some(eval_positive_int(session, inner)?)
    } else {
        None
    };

    let r = session.r_returns();
    let est_opt = session.active_estimation();

    let Some(displayed) = session.displayed_etable().cloned() else {
        if est_opt.is_none() {
            return Err(SessionError::runtime(301, "last estimates not found"));
        }
        return Err(SessionError::runtime(111, "estimation table not found"));
    };

    struct EtableResolved<'a> {
        table_mat: StataMatrix,
        is_margins: bool,
        est_cmd: String,
        depvar: String,
        vce_banner: Option<String>,
        beta_mat: Option<StataMatrix>,
        level: f64,
        custom_eform_title: Option<String>,
        active_est_ref: Option<&'a EstimationResult>,
        margins_deriv_lbl: Option<String>,
        has_vsquish: bool,
        is_bootstrap: bool,
    }

    let resolved = match &displayed {
        crate::session::DisplayedEtable::Estimation { shown: false, .. } => {
            if est_opt.is_none() {
                return Err(SessionError::runtime(301, "last estimates not found"));
            }
            return Err(SessionError::runtime(111, "estimation table not found"));
        }
        crate::session::DisplayedEtable::Margins { shown: false, .. }
        | crate::session::DisplayedEtable::EstimatesTable { shown: false, .. } => {
            return Err(SessionError::runtime(111, "estimation table not found"));
        }
        crate::session::DisplayedEtable::EstimatesTable { rows, shown: true } => {
            if rows.is_empty() {
                return Err(SessionError::runtime(3254, "invalid numeric format"));
            }
            if let Some(req) = requested_idx
                && req != 1
            {
                return Err(SessionError::runtime(
                    198,
                    format!("etable({req}) out of range; 1 table(s) available"),
                ));
            }
            let ncols = rows.first().map_or(1, Vec::len);
            let docx_rows: Vec<DocxRow> = rows
                .iter()
                .map(|row| DocxRow {
                    cells: row.iter().cloned().map(DocxCell::from_text).collect(),
                })
                .collect();
            return Ok(vec![DocxTable {
                ncols,
                rows: docx_rows,
                halign: None,
                section_usable_twips: 9360,
                autofit_contents: false,
                borders: BTreeMap::new(),
            }]);
        }
        crate::session::DisplayedEtable::Margins {
            level,
            shown: true,
            pwcompare,
        } => {
            let level = *level;
            let pwcompare = *pwcompare;
            let active_margins = est_opt.filter(|e| e.cmd == "margins");
            let vce_raw = active_margins
                .and_then(|e| e.macros.get("vce"))
                .or_else(|| r.macros.get("vce"))
                .map(String::as_str);
            let vce = if vce_raw == Some("unconditional") {
                Some("Unconditional".to_string())
            } else {
                active_margins
                    .and_then(|e| e.macros.get("vcetype"))
                    .or_else(|| r.macros.get("vcetype"))
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
                    .or_else(|| Some("Delta-method".to_string()))
            };
            if pwcompare && let Some(tvs) = r.get_matrix("table_vs") {
                if requested_idx.is_some_and(|idx| idx != 1) {
                    return Err(SessionError::runtime(
                        125,
                        format!("estimation table {} out of range", requested_idx.unwrap()),
                    ));
                }
                let level_str = if (level - level.round()).abs() < 1e-9 {
                    format!("{}", level.round() as i64)
                } else {
                    format!("{level}")
                };
                let mctitle = r
                    .macros
                    .get("mctitle")
                    .filter(|s| !s.trim().is_empty())
                    .cloned()
                    .unwrap_or_else(|| "Unadjusted".to_string());
                return Ok(vec![build_etable_margins_pwcompare(
                    session,
                    tvs,
                    &level_str,
                    vce.as_deref(),
                    &mctitle,
                )?]);
            }
            let rt = if let Some(cand) = r.get_matrix("table") {
                cand.clone()
            } else if let Some(est) = active_margins {
                est.coefficient_table(level)
            } else {
                return Err(SessionError::runtime(111, "estimation table not found"));
            };
            let deriv = active_margins
                .and_then(|e| e.macros.get("derivatives"))
                .or_else(|| r.macros.get("derivatives"))
                .filter(|d| !d.trim().is_empty())
                .cloned()
                .or_else(|| {
                    active_margins
                        .and_then(|e| e.macros.get("cmdline"))
                        .or_else(|| r.macros.get("cmdline"))
                        .and_then(|cl| infer_margins_deriv_from_cmdline(cl))
                });
            EtableResolved {
                table_mat: rt,
                is_margins: true,
                est_cmd: "margins".to_string(),
                depvar: String::new(),
                vce_banner: vce,
                beta_mat: None,
                level,
                custom_eform_title: None,
                active_est_ref: active_margins,
                margins_deriv_lbl: deriv,
                has_vsquish: false,
                is_bootstrap: false,
            }
        }
        crate::session::DisplayedEtable::Estimation {
            cmd,
            level,
            eform,
            eform_title,
            vsquish,
            beta: beta_flag,
            shown: true,
            replayed_est,
        } => {
            let level = *level;
            let eform = *eform;
            let vsquish = *vsquish;
            let beta_flag = *beta_flag;
            let Some(est) = replayed_est.as_deref().or(est_opt) else {
                return Err(SessionError::runtime(301, "last estimates not found"));
            };
            if let name @ ("xttobit" | "xtologit") = est.cmd.as_str() {
                return Err(SessionError::not_implemented(format!("etable of {name}")));
            }
            if cmd == "anova" {
                return Err(SessionError::runtime(111, "estimation table not found"));
            }
            let is_bootstrap = est.macros.get("prefix").map(String::as_str) == Some("bootstrap");
            let rt: StataMatrix = if let Some(cand) = r.get_matrix("table")
                && r_table_matches_estimation(cand, est)
            {
                let r_lvl = r.scalars.get("level").and_then(|s| match s {
                    StataScalar::Float(v) => Some(*v),
                    _ => None,
                });
                let cand_eform = cand.rows > 8
                    && (0..cand.cols).any(|c| {
                        cand.values
                            .get(8 * cand.cols + c)
                            .is_some_and(|cell| matches!(cell, MatrixCell::Finite(v) if *v != 0.0))
                    });
                let level_ok = r_lvl.is_none_or(|rl| (rl - level).abs() <= 1e-9);
                if cmd == "proportion" || (level_ok && cand_eform == eform) {
                    cand.clone()
                } else {
                    est.coefficient_table_with_eform(level, eform)
                }
            } else {
                est.coefficient_table_with_eform(level, eform)
            };
            let vce = est
                .macros
                .get("vcetype")
                .filter(|s| !s.trim().is_empty())
                .cloned()
                .or_else(|| {
                    if cmd == "glm" {
                        Some("OIM".to_string())
                    } else {
                        None
                    }
                });
            let beta_requested = beta_flag
                || (cmd == "regress"
                    && est.macros.get("cmdline").is_some_and(|cl| {
                        let (_, opts) = split_options(cl);
                        parse_options(opts).ok().is_some_and(|os| {
                            os.iter().any(|o| o.name == "beta" && o.arg.is_none())
                        })
                    }));
            let beta = if beta_requested {
                est.extra_matrices
                    .get("beta")
                    .or_else(|| session.e_returns().get_matrix("beta"))
                    .cloned()
            } else {
                None
            };
            EtableResolved {
                table_mat: rt,
                is_margins: false,
                est_cmd: cmd.clone(),
                depvar: est.depvar.clone(),
                vce_banner: vce,
                beta_mat: beta,
                level,
                custom_eform_title: eform_title.clone(),
                active_est_ref: Some(est),
                margins_deriv_lbl: None,
                has_vsquish: vsquish,
                is_bootstrap,
            }
        }
    };
    let EtableResolved {
        table_mat,
        is_margins,
        est_cmd,
        depvar,
        vce_banner,
        beta_mat,
        level,
        custom_eform_title,
        active_est_ref,
        margins_deriv_lbl,
        has_vsquish,
        is_bootstrap,
    } = resolved;

    let is_margins_nose = is_margins && table_mat.rows == 1 && table_mat.cols > 0;
    if (!is_margins_nose && table_mat.rows < 6) || table_mat.cols == 0 {
        return Err(SessionError::runtime(111, "estimation table not found"));
    }

    let level_str = if (level - level.round()).abs() < 1e-9 {
        format!("{}", level.round() as i64)
    } else {
        format!("{level}")
    };

    // Detect `margins` contrast tables (e.g. `margins r.g`) which produce 2 tables (F/chi2 + Contrast).
    if is_margins
        && !is_margins_nose
        && table_mat
            .col_stripes
            .iter()
            .all(|(_, term)| parse_contrast_stripe(term).is_some())
    {
        return build_etable_margins_contrast(
            session,
            &table_mat,
            &level_str,
            vce_banner.as_deref(),
            requested_idx,
        );
    }

    if requested_idx.is_some_and(|idx| idx != 1) {
        return Err(SessionError::runtime(
            125,
            format!("estimation table {} out of range", requested_idx.unwrap()),
        ));
    }

    if matches!(est_cmd.as_str(), "mean" | "proportion" | "ratio" | "total") {
        return Ok(vec![build_etable_5col(
            session,
            &table_mat,
            &est_cmd,
            &level_str,
            vce_banner.as_deref(),
            active_est_ref,
            has_vsquish,
        )?]);
    }
    if est_cmd == "ivprobit" {
        return Ok(vec![build_etable_ivprobit(
            &table_mat,
            &depvar,
            &level_str,
            vce_banner.as_deref(),
        )?]);
    }

    let use_t = table_mat
        .row_stripes
        .get(2)
        .is_some_and(|(_, nm)| nm == "t")
        || (0..table_mat.cols).any(|c| {
            table_mat.rows > 6
                && table_mat
                    .values
                    .get(6 * table_mat.cols + c)
                    .is_some_and(|cell| matches!(cell, MatrixCell::Finite(_)))
        });
    let (stat_lbl, p_lbl) = if use_t {
        ("t", "P>|t|")
    } else {
        ("z", "P>|z|")
    };
    let eform_on = table_mat.rows > 8
        && (0..table_mat.cols).any(|c| {
            table_mat
                .values
                .get(8 * table_mat.cols + c)
                .is_some_and(|cell| matches!(cell, MatrixCell::Finite(v) if *v != 0.0))
        });
    let coef_lbl: String = if is_margins {
        margins_deriv_lbl.unwrap_or_else(|| "Margin".to_string())
    } else if eform_on {
        if let Some(custom) = custom_eform_title {
            custom
        } else {
            let cmd_for_eform = active_est_ref
                .and_then(|e| e.macros.get("cmd2"))
                .filter(|s| !s.trim().is_empty())
                .map(String::as_str)
                .unwrap_or(est_cmd.as_str());
            match cmd_for_eform {
                "logit" | "logistic" | "ologit" | "xtlogit" | "clogit" | "melogit" | "meologit" => {
                    "Odds ratio".to_string()
                }
                "poisson" | "nbreg" | "gnbreg" | "ztp" | "tnbreg" | "xtpoisson" | "ppmlhdfe"
                | "mepoisson" | "menbreg" => "IRR".to_string(),
                "mlogit" => "RRR".to_string(),
                "stcox" => "Haz. ratio".to_string(),
                "streg" => {
                    if active_est_ref
                        .and_then(|e| e.macros.get("frm2"))
                        .map(String::as_str)
                        == Some("time")
                    {
                        "Time ratio".to_string()
                    } else {
                        "Haz. ratio".to_string()
                    }
                }
                "glm" => {
                    let link = active_est_ref
                        .and_then(|e| e.macros.get("linkt").or_else(|| e.macros.get("link")))
                        .map(|s| s.to_ascii_lowercase());
                    let varf = active_est_ref
                        .and_then(|e| e.macros.get("varfunct"))
                        .map(|s| s.to_ascii_lowercase());
                    if link.as_deref() == Some("logit") {
                        "Odds ratio".to_string()
                    } else if link.as_deref() == Some("log") && varf.as_deref() == Some("poisson") {
                        "IRR".to_string()
                    } else {
                        "exp(b)".to_string()
                    }
                }
                _ => "Exp(b)".to_string(),
            }
        }
    } else if is_bootstrap {
        "coefficient".to_string()
    } else {
        "Coefficient".to_string()
    };

    // Multi-depvar estimators (sureg, reg3, heckman, biprobit, intreg) leave the top-left corner blank.
    let corner_depvar = if depvar.contains(' ') {
        String::new()
    } else {
        stub_abbrev_var(&depvar, 12)
    };

    let ncols = 7usize;
    let mut rows = Vec::new();
    if is_margins_nose {
        rows.push(DocxRow {
            cells: vec![
                DocxCell::default(),
                DocxCell::from_text(coef_lbl),
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::default(),
            ],
        });
    } else if is_bootstrap {
        let mut nb_hdr = DocxCell::from_text("Normal-based".to_string());
        nb_hdr.colspan = 2;
        rows.push(DocxRow {
            cells: vec![
                DocxCell::default(),
                DocxCell::from_text("Observed".to_string()),
                DocxCell::from_text(vce_banner.unwrap_or_else(|| "Bootstrap".to_string())),
                DocxCell::default(),
                DocxCell::default(),
                nb_hdr,
            ],
        });
        let mut ci_hdr = DocxCell::from_text(format!("[{level_str}% conf. interval]"));
        ci_hdr.colspan = 2;
        rows.push(DocxRow {
            cells: vec![
                DocxCell::from_text(corner_depvar),
                DocxCell::from_text(coef_lbl),
                DocxCell::from_text("std. err.".to_string()),
                DocxCell::from_text(stat_lbl.to_string()),
                DocxCell::from_text(p_lbl.to_string()),
                ci_hdr,
            ],
        });
    } else {
        let se_hdr = if let Some(ref vb) = vce_banner {
            rows.push(DocxRow {
                cells: vec![
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::from_text(vb.clone()),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                ],
            });
            "std. err."
        } else {
            "Std. err."
        };

        if beta_mat.is_some() {
            rows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text(corner_depvar),
                    DocxCell::from_text(coef_lbl),
                    DocxCell::from_text(se_hdr.to_string()),
                    DocxCell::from_text(stat_lbl.to_string()),
                    DocxCell::from_text(p_lbl.to_string()),
                    DocxCell::default(),
                    DocxCell::from_text("Beta".to_string()),
                ],
            });
        } else {
            let mut ci_hdr = DocxCell::from_text(format!("[{level_str}% conf. interval]"));
            ci_hdr.colspan = 2;
            rows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text(corner_depvar),
                    DocxCell::from_text(coef_lbl),
                    DocxCell::from_text(se_hdr.to_string()),
                    DocxCell::from_text(stat_lbl.to_string()),
                    DocxCell::from_text(p_lbl.to_string()),
                    ci_hdr,
                ],
            });
        }
    }
    let header_row_count = rows.len();

    append_etable_body_rows(
        session,
        &est_cmd,
        &table_mat,
        beta_mat.as_ref(),
        active_est_ref,
        &mut rows,
        header_row_count,
        false,
        eform_on,
        is_margins_nose,
        has_vsquish,
    );

    Ok(vec![DocxTable {
        ncols,
        rows,
        halign: None,
        section_usable_twips: 9360,
        autofit_contents: false,
        borders: BTreeMap::new(),
    }])
}

fn build_etable_margins_pwcompare(
    session: &StataSession,
    table_vs: &StataMatrix,
    level_str: &str,
    vce_banner: Option<&str>,
    mctitle: &str,
) -> Result<DocxTable, SessionError> {
    let ncols = 5usize;
    let mut rows: Vec<DocxRow> = Vec::new();
    let mut mc_hdr = DocxCell::from_text(mctitle.to_string());
    mc_hdr.colspan = 2;
    rows.push(DocxRow {
        cells: vec![
            DocxCell::default(),
            DocxCell::default(),
            DocxCell::from_text(vce_banner.unwrap_or("Delta-method").to_string()),
            mc_hdr,
        ],
    });
    let mut ci_hdr = DocxCell::from_text(format!("[{level_str}% conf. interval]"));
    ci_hdr.colspan = 2;
    rows.push(DocxRow {
        cells: vec![
            DocxCell::default(),
            DocxCell::from_text("Contrast".to_string()),
            DocxCell::from_text("std. err.".to_string()),
            ci_hdr,
        ],
    });
    let cell_f64 = |row: usize, col: usize| -> Option<f64> {
        match table_vs.values.get(row * table_vs.cols + col)? {
            MatrixCell::Finite(v) if v.is_finite() => Some(*v),
            _ => None,
        }
    };
    let fmt_opt = |v: Option<f64>| -> String {
        v.filter(|x| x.is_finite())
            .and_then(|x| format_display(StataNum::Finite(x), "%9.0g"))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let mut last_var: Option<String> = None;
    for (c, (_, term)) in table_vs.col_stripes.iter().enumerate() {
        let row_lbl = if let Some((vname, lhs, rhs)) = parse_contrast_stripe(term) {
            if last_var.as_deref() != Some(vname) {
                let mut hcells = vec![DocxCell::default(); ncols];
                hcells[0] = DocxCell::from_text(vname.to_string());
                rows.push(DocxRow { cells: hcells });
                last_var = Some(vname.to_string());
            }
            let (l_lbl, _) = lookup_var_value_label(session, vname, lhs);
            let (r_lbl, _) = lookup_var_value_label(session, vname, rhs);
            format!("{l_lbl} vs {r_lbl}")
        } else {
            term.clone()
        };
        rows.push(DocxRow {
            cells: vec![
                DocxCell::from_text(row_lbl),
                DocxCell::from_text(fmt_opt(cell_f64(0, c))),
                DocxCell::from_text(fmt_opt(cell_f64(1, c))),
                DocxCell::from_text(fmt_opt(cell_f64(4, c))),
                DocxCell::from_text(fmt_opt(cell_f64(5, c))),
            ],
        });
    }
    Ok(DocxTable {
        ncols,
        rows,
        halign: None,
        section_usable_twips: 9360,
        autofit_contents: false,
        borders: BTreeMap::new(),
    })
}

fn build_etable_5col(
    session: &StataSession,
    table_mat: &StataMatrix,
    est_cmd: &str,
    level_str: &str,
    vce_banner: Option<&str>,
    active_est: Option<&EstimationResult>,
    has_vsquish: bool,
) -> Result<DocxTable, SessionError> {
    let ncols = 5usize;
    let mut rows = Vec::new();
    let is_prop = est_cmd == "proportion";
    let is_percent = is_prop
        && active_est
            .and_then(|e| e.macros.get("percent"))
            .is_some_and(|s| !s.is_empty());
    let prop_ci_hdr = if is_prop {
        match active_est
            .and_then(|e| e.macros.get("citype"))
            .map(String::as_str)
        {
            Some("wald" | "normal") => "Normal",
            _ => "Logit",
        }
    } else {
        "Logit"
    };
    let se_hdr = if is_prop {
        let mut logit_hdr = DocxCell::from_text(prop_ci_hdr.to_string());
        logit_hdr.colspan = 2;
        rows.push(DocxRow {
            cells: vec![
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::from_text(vce_banner.unwrap_or("").to_string()),
                logit_hdr,
            ],
        });
        if vce_banner.is_some() {
            "std. err."
        } else {
            "Std. err."
        }
    } else if let Some(vb) = vce_banner {
        rows.push(DocxRow {
            cells: vec![
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::from_text(vb.to_string()),
                DocxCell::default(),
                DocxCell::default(),
            ],
        });
        "std. err."
    } else {
        "Std. err."
    };
    let stat_col_title = match est_cmd {
        "proportion" if is_percent => "Percent",
        "proportion" => "Proportion",
        "ratio" => "Ratio",
        "total" => "Total",
        _ => "Mean",
    };
    if active_est
        .and_then(|e| e.macros.get("_putdocx_coeflegend"))
        .is_some()
    {
        let num_fmt = active_est
            .and_then(|e| e.macros.get("_putdocx_cformat"))
            .map_or("%9.0g", String::as_str);
        let mut lrows = Vec::with_capacity(table_mat.cols + 1);
        lrows.push(DocxRow {
            cells: vec![
                DocxCell::default(),
                DocxCell::from_text(stat_col_title.to_string()),
                DocxCell::from_text("Legend".to_string()),
            ],
        });
        for (c, (eq, term)) in table_mat.col_stripes.iter().enumerate() {
            let b_txt = match table_mat.values.get(c) {
                Some(MatrixCell::Finite(x)) if x.is_finite() => {
                    if matches!(num_fmt, "%21x" | "%-21x") {
                        crate::session::format_stata_hex21(*x)
                    } else {
                        format_display(StataNum::Finite(*x), num_fmt)
                            .map(|s| s.trim().to_string())
                            .unwrap_or_default()
                    }
                }
                _ => ".".to_string(),
            };
            let legend = if eq.is_empty() {
                format!("_b[{term}]")
            } else {
                format!("_b[{eq}:{term}]")
            };
            lrows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text(term.clone()),
                    DocxCell::from_text(b_txt),
                    DocxCell::from_text(legend),
                ],
            });
        }
        return Ok(DocxTable {
            ncols: 3,
            rows: lrows,
            halign: None,
            section_usable_twips: 9360,
            autofit_contents: false,
            borders: BTreeMap::new(),
        });
    }
    let mut ci_hdr = DocxCell::from_text(format!("[{level_str}% conf. interval]"));
    ci_hdr.colspan = 2;
    rows.push(DocxRow {
        cells: vec![
            DocxCell::default(),
            DocxCell::from_text(stat_col_title.to_string()),
            DocxCell::from_text(se_hdr.to_string()),
            ci_hdr,
        ],
    });
    let header_row_count = rows.len();
    append_etable_body_rows(
        session,
        est_cmd,
        table_mat,
        None,
        active_est,
        &mut rows,
        header_row_count,
        true,
        false,
        false,
        has_vsquish,
    );
    if is_percent
        && active_est
            .and_then(|e| e.macros.get("_putdocx_cformat"))
            .is_none()
    {
        for row in rows.iter_mut().skip(header_row_count) {
            for cell in row.cells.iter_mut().skip(1) {
                if let Some(DocxRun::Text { text, .. }) = cell.runs.first_mut()
                    && let Ok(v) = text.trim().parse::<f64>()
                    && v.is_finite()
                {
                    *text = format!("{v:.2}");
                }
            }
        }
    }
    Ok(DocxTable {
        ncols,
        rows,
        halign: None,
        section_usable_twips: 9360,
        autofit_contents: false,
        borders: BTreeMap::new(),
    })
}

fn build_etable_ivprobit(
    table_mat: &StataMatrix,
    depvar: &str,
    level_str: &str,
    vce_banner: Option<&str>,
) -> Result<DocxTable, SessionError> {
    let ncols = 7usize;
    let mut rows = Vec::new();
    let se_hdr = if let Some(vb) = vce_banner {
        rows.push(DocxRow {
            cells: vec![
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::from_text(vb.to_string()),
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::default(),
                DocxCell::default(),
            ],
        });
        "std. err."
    } else {
        "Std. err."
    };
    let mut ci_hdr = DocxCell::from_text(format!("[{level_str}% conf. interval]"));
    ci_hdr.colspan = 2;
    rows.push(DocxRow {
        cells: vec![
            DocxCell::default(),
            DocxCell::from_text("Coefficient".to_string()),
            DocxCell::from_text(se_hdr.to_string()),
            DocxCell::from_text("z".to_string()),
            DocxCell::from_text("P>|z|".to_string()),
            ci_hdr,
        ],
    });

    let cell_f64 = |row: usize, col: usize| -> Option<f64> {
        match table_mat.values.get(row * table_mat.cols + col)? {
            MatrixCell::Finite(v) => Some(*v),
            MatrixCell::Missing(_) => None,
        }
    };
    let fmt_opt = |v: Option<f64>, fmt: &str| -> String {
        v.and_then(|x| format_display(StataNum::Finite(x), fmt))
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };

    // Parse 1-based depvar list (`e(depvar)` is e.g. `"d x q"` for 2 endogenous vars).
    let mut dep_vars: Vec<String> = depvar.split_whitespace().map(ToString::to_string).collect();
    if dep_vars.is_empty() {
        dep_vars.push("y".to_string());
    }
    let main_dep = dep_vars[0].clone();
    if dep_vars.len() == 1 {
        for (eq, _) in &table_mat.col_stripes {
            if !eq.is_empty() && eq != &main_dep && eq != "/" && !dep_vars.contains(eq) {
                dep_vars.push(eq.clone());
            }
        }
        if dep_vars.len() == 1 {
            dep_vars.push("x".to_string());
        }
    }

    for c in 0..table_mat.cols {
        let (eq, term) = table_mat
            .col_stripes
            .get(c)
            .cloned()
            .unwrap_or_else(|| (String::new(), format!("c{}", c + 1)));
        if eq == main_dep || eq.is_empty() {
            let b = cell_f64(0, c);
            let se = cell_f64(1, c);
            let stat = cell_f64(2, c);
            let pval = cell_f64(3, c);
            let ll = cell_f64(4, c);
            let ul = cell_f64(5, c);
            let raw_term = term.strip_prefix("o.").unwrap_or(&term);
            let display_term = stub_abbrev_var(raw_term, 13);
            rows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text(display_term),
                    DocxCell::from_text(fmt_opt(b, "%9.0g")),
                    DocxCell::from_text(fmt_opt(se, "%9.0g")),
                    DocxCell::from_text(fmt_opt(stat, "%8.2f")),
                    DocxCell::from_text(fmt_opt(pval, "%5.3f")),
                    DocxCell::from_text(fmt_opt(ll, "%9.0g")),
                    DocxCell::from_text(fmt_opt(ul, "%9.0g")),
                ],
            });
        } else if eq == "/" && term.starts_with("athrho") {
            let b = cell_f64(0, c);
            let se = cell_f64(1, c);
            let ll = cell_f64(4, c);
            let ul = cell_f64(5, c);
            let rho = b.map(f64::tanh);
            let rho_se = match (b, se) {
                (Some(a), Some(s)) => {
                    let ch = a.cosh();
                    Some(s / (ch * ch))
                }
                _ => None,
            };
            let suffix = term.strip_prefix("athrho").unwrap_or("");
            let (v1, v2) = if let Some((i_s, j_s)) = suffix.split_once('_')
                && let (Ok(i), Ok(j)) = (i_s.parse::<usize>(), j_s.parse::<usize>())
                && i >= 1
                && j >= 1
            {
                (
                    dep_vars.get(i - 1).map(String::as_str).unwrap_or("x"),
                    dep_vars.get(j - 1).map(String::as_str).unwrap_or(&main_dep),
                )
            } else {
                (
                    dep_vars.get(1).map(String::as_str).unwrap_or("x"),
                    main_dep.as_str(),
                )
            };
            let v1_corr = stub_abbrev_var(v1, 6);
            let v2_corr = stub_abbrev_var(v2, 11);
            let full_corr_lbl = format!("corr(e.{v1_corr},e.{v2_corr})");
            if full_corr_lbl.len() > 14 {
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text(format!("corr(e.{v1_corr},")),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::default(),
                    ],
                });
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text(format!("e.{v2_corr})")),
                        DocxCell::from_text(fmt_opt(rho, "%9.0g")),
                        DocxCell::from_text(fmt_opt(rho_se, "%9.0g")),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_opt(ll.map(f64::tanh), "%9.0g")),
                        DocxCell::from_text(fmt_opt(ul.map(f64::tanh), "%9.0g")),
                    ],
                });
            } else {
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text(full_corr_lbl),
                        DocxCell::from_text(fmt_opt(rho, "%9.0g")),
                        DocxCell::from_text(fmt_opt(rho_se, "%9.0g")),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_opt(ll.map(f64::tanh), "%9.0g")),
                        DocxCell::from_text(fmt_opt(ul.map(f64::tanh), "%9.0g")),
                    ],
                });
            }
        } else if eq == "/" && term.starts_with("lnsigma") {
            let b = cell_f64(0, c);
            let se = cell_f64(1, c);
            let ll = cell_f64(4, c);
            let ul = cell_f64(5, c);
            let sig = b.map(f64::exp);
            let sig_se = match (sig, se) {
                (Some(sv), Some(s)) => Some(sv * s),
                _ => None,
            };
            let suffix = term.strip_prefix("lnsigma").unwrap_or("");
            let v_name = suffix
                .parse::<usize>()
                .ok()
                .and_then(|i| i.checked_sub(1))
                .and_then(|idx| dep_vars.get(idx))
                .or_else(|| dep_vars.get(1))
                .map(String::as_str)
                .unwrap_or("x");
            let endog_sd = stub_abbrev_var(v_name, 8);
            rows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text(format!("sd(e.{endog_sd})")),
                    DocxCell::from_text(fmt_opt(sig, "%9.0g")),
                    DocxCell::from_text(fmt_opt(sig_se, "%9.0g")),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::from_text(fmt_opt(ll.map(f64::exp), "%9.0g")),
                    DocxCell::from_text(fmt_opt(ul.map(f64::exp), "%9.0g")),
                ],
            });
        }
    }
    Ok(DocxTable {
        ncols,
        rows,
        halign: None,
        section_usable_twips: 9360,
        autofit_contents: false,
        borders: BTreeMap::new(),
    })
}

enum TermKind {
    Plain(String),
    ContInteraction(String),
    FactorItem {
        group_key: String,
        level_parts: Vec<String>,
        join_sep: &'static str,
        inline_label: String,
        has_value_label: bool,
        is_interaction: bool,
        is_base: bool,
    },
}

fn lookup_var_value_label(
    session: &StataSession,
    varname: &str,
    level_str: &str,
) -> (String, bool) {
    if let Ok(code) = level_str.parse::<i32>()
        && let Some(var) = session.dataset().variable(varname)
        && let Some(lbl_name) = var.value_label_name.as_deref()
        && let Some(map) = session.dataset().value_labels().get(lbl_name)
        && let Some(lbl) = map.get(&code)
    {
        return (lbl.clone(), true);
    }
    (level_str.to_string(), false)
}

/// Returns `(digits, varname, is_base_only)` for a factor atom like `1.g`, `0b.h`, `1bn.g`,
/// `2o.k`.
fn parse_factor_atom(atom: &str) -> Option<(&str, &str, bool)> {
    let (prefix, var) = atom.split_once('.')?;
    if var.is_empty() || prefix.is_empty() {
        return None;
    }
    if prefix.eq_ignore_ascii_case("c") || prefix.eq_ignore_ascii_case("co") {
        return None;
    }
    let is_bn = prefix.ends_with("bn");
    let is_base = !is_bn && prefix.ends_with('b');
    let digits = prefix
        .trim_end_matches("bn")
        .trim_end_matches('b')
        .trim_end_matches('o');
    if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit() || b == b'-') {
        Some((digits, var, is_base))
    } else {
        None
    }
}

fn normalize_non_factor_atom(part: &str) -> String {
    if let Some(rest) = part.strip_prefix("co.") {
        format!("c.{rest}")
    } else if let Some(rest) = part.strip_prefix("CO.") {
        format!("c.{rest}")
    } else if let Some(rest) = part.strip_prefix("o.") {
        rest.to_string()
    } else {
        part.to_string()
    }
}

fn classify_etable_term(session: &StataSession, term: &str, max_lbl_len: usize) -> TermKind {
    // Handle `mean, over()` / `proportion, over()` `@` terms (e.g. `c.y@1bn.g`, `0.h@1bn.g`).
    if term.contains('@') {
        let parts: Vec<&str> = term.split('@').collect();
        let mut group_parts = Vec::with_capacity(parts.len());
        let mut lvl_parts = Vec::new();
        let mut any_factor = false;
        let mut any_vlabel = false;
        for part in &parts {
            if let Some((digits, var, _)) = parse_factor_atom(part) {
                any_factor = true;
                group_parts.push(var.to_string());
                let (lbl, has_vl) = lookup_var_value_label(session, var, digits);
                any_vlabel |= has_vl;
                lvl_parts.push(stub_abbrev_label(&lbl, max_lbl_len));
            } else {
                group_parts.push(normalize_non_factor_atom(part));
            }
        }
        if any_factor {
            let group_key = group_parts.join("@");
            return TermKind::FactorItem {
                inline_label: format!("{}.{group_key}", lvl_parts.join(" ")),
                group_key,
                level_parts: lvl_parts,
                join_sep: " ",
                has_value_label: any_vlabel,
                is_interaction: true,
                is_base: false,
            };
        }
    }
    if term.contains('#') {
        let parts: Vec<&str> = term.split('#').collect();
        let mut group_parts = Vec::with_capacity(parts.len());
        let mut lvl_parts = Vec::new();
        let mut any_factor = false;
        let mut any_base = false;
        let mut any_vlabel = false;
        for part in &parts {
            if let Some((digits, var, is_base)) = parse_factor_atom(part) {
                any_factor = true;
                any_base |= is_base;
                group_parts.push(var.to_string());
                let (lbl, has_vl) = lookup_var_value_label(session, var, digits);
                any_vlabel |= has_vl;
                lvl_parts.push(stub_abbrev_label(&lbl, max_lbl_len));
            } else {
                group_parts.push(normalize_non_factor_atom(part));
            }
        }
        if !any_factor {
            return TermKind::ContInteraction(term.to_string());
        }
        let group_key = group_parts.join("#");
        return TermKind::FactorItem {
            inline_label: format!("{}.{group_key}", lvl_parts.join("#")),
            group_key,
            level_parts: lvl_parts,
            join_sep: "#",
            has_value_label: any_vlabel,
            is_interaction: true,
            // Any interaction with a base factor atom (`b.`) is a base cell unless `design.columns[c]`
            // marks it as `(empty)`.
            is_base: any_base,
        };
    }
    if let Some((digits, var, is_base)) = parse_factor_atom(term) {
        let (lbl, has_vl) = lookup_var_value_label(session, var, digits);
        return TermKind::FactorItem {
            group_key: var.to_string(),
            level_parts: vec![stub_abbrev_label(&lbl, max_lbl_len)],
            join_sep: "#",
            inline_label: format!("{digits}.{var}"),
            has_value_label: has_vl,
            is_interaction: false,
            is_base,
        };
    }
    let raw = term.strip_prefix("o.").unwrap_or(term);
    TermKind::Plain(raw.to_string())
}

fn split_ts_plain_term(term: &str) -> (Option<String>, &str) {
    if let Some((prefix, base)) = term.split_once('.')
        && !base.is_empty()
        && !prefix.is_empty()
        && has_ts_operator(term)
    {
        let up = prefix.to_ascii_uppercase();
        let norm_op = if up.len() == 1 {
            format!("{up}1.")
        } else {
            format!("{up}.")
        };
        return (Some(norm_op), base);
    }
    (None, term)
}

#[allow(clippy::too_many_arguments)]
fn append_etable_body_rows(
    session: &StataSession,
    est_cmd: &str,
    table_mat: &StataMatrix,
    beta_mat: Option<&StataMatrix>,
    active_est: Option<&EstimationResult>,
    rows: &mut Vec<DocxRow>,
    header_row_count: usize,
    five_col: bool,
    eform_on: bool,
    margins_nose: bool,
    has_vsquish: bool,
) {
    let ncols = if five_col { 5 } else { 7 };
    let max_lbl_len = if five_col { 27 } else { 11 };
    // Black-box Stata 19.5: `e(error)` of `mean` and `total` says which `over()` groups have no
    // estimate, and why.
    let group_errors = active_est
        .filter(|_| matches!(est_cmd, "mean" | "ratio" | "total"))
        .and_then(|est| est.extra_matrices.get("error"))
        .filter(|errors| (errors.rows, errors.cols) == (1, table_mat.cols));
    let group_note = |col: usize| match group_errors?.values.get(col)? {
        MatrixCell::Finite(1.0) => Some(("0", "(no observations)")),
        MatrixCell::Finite(3.0) => Some((".", "(sum of weights equals zero)")),
        MatrixCell::Finite(4.0) => Some((".", "(denominator estimate equals zero)")),
        MatrixCell::Finite(5.0) if est_cmd == "ratio" => Some(("0", "(omitted)")),
        _ => None,
    };
    let mut unmarked = table_mat.clone();
    if group_errors.is_some() {
        for (_, term) in unmarked
            .col_stripes
            .iter_mut()
            .filter(|(_, t)| t.contains('@'))
        {
            *term = crate::estimation::estimates::over_union_name(term);
        }
    }
    let table_mat = &unmarked;
    let is_mixed = matches!(est_cmd, "mixed" | "xtmixed" | "xtmelogit");
    // With `het()` the log of sigma is an equation like any other.
    let is_intreg =
        est_cmd == "intreg" && !active_est.is_some_and(|e| e.macros.contains_key("het"));
    let is_xtreg_mle = est_cmd == "xtreg"
        && active_est
            .and_then(|e| e.macros.get("model"))
            .is_some_and(|m| m.eq_ignore_ascii_case("ml"));
    let is_aux_eq = |eq: &str| -> bool {
        eq == "/"
            || eq.starts_with("_diparm")
            || (is_intreg && eq == "lnsigma")
            || (is_xtreg_mle && matches!(eq, "sigma_u" | "sigma_e"))
    };
    let skip_eq =
        |eq: &str| -> bool { is_mixed && (eq.starts_with("lns") || eq.starts_with("atr")) };

    let mut distinct_eqs = Vec::new();
    for (eq, _) in &table_mat.col_stripes {
        if !eq.is_empty() && !is_aux_eq(eq) && !skip_eq(eq) && !distinct_eqs.contains(eq) {
            distinct_eqs.push(eq.clone());
        }
    }
    let multi_eq = distinct_eqs.len() > 1 || (est_cmd == "margins" && !distinct_eqs.is_empty());
    let mut last_eq = String::new();

    // Exposure / offset row (e.g. `poisson ..., exposure(pos)` -> `ln(pos) | 1 | (exposure)`).
    let offset_info: Option<(String, &'static str)> = active_est.and_then(|est| {
        let raw = est
            .macros
            .get("offset")
            .or_else(|| est.macros.get("offset1"))
            .filter(|s| !s.trim().is_empty())?;
        let tag = if raw.starts_with("ln(") {
            "(exposure)"
        } else {
            "(offset)"
        };
        Some((raw.clone(), tag))
    });
    let mut offset_emitted = false;
    let push_offset_row = |rows: &mut Vec<DocxRow>, info: &(String, &'static str)| {
        let mut ocells = vec![DocxCell::default(); ncols];
        ocells[0] = DocxCell::from_text(stub_abbrev_var(&info.0, 12));
        ocells[1] = DocxCell::from_text("1".to_string());
        ocells[2] = DocxCell::from_text(info.1.to_string());
        rows.push(DocxRow { cells: ocells });
    };

    let cell_f64 = |row: usize, col: usize| -> Option<f64> {
        match table_mat.values.get(row * table_mat.cols + col)? {
            MatrixCell::Finite(v) => Some(*v),
            MatrixCell::Missing(_) => None,
        }
    };
    let num_fmt = active_est
        .and_then(|e| e.macros.get("_putdocx_cformat"))
        .map_or("%9.0g", String::as_str);
    let fmt_opt = |v: Option<f64>, fmt: &str| -> String {
        v.filter(|x| x.is_finite())
            .and_then(|x| {
                if matches!(fmt, "%21x" | "%-21x") {
                    Some(crate::session::format_stata_hex21(x))
                } else {
                    format_display(StataNum::Finite(x), fmt)
                }
            })
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let fmt_aux_val = |v: Option<f64>, has_b: bool| -> String {
        match v.filter(|x| x.is_finite()) {
            Some(x) => fmt_opt(Some(x), "%9.0g"),
            None if has_b => ".".to_string(),
            None => String::new(),
        }
    };

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum OmittedTag {
        None,
        Omitted,
        Empty,
    }

    let make_data_row = |label: String, c: usize, otag: OmittedTag| -> DocxRow {
        let zero_str = if eform_on { "1" } else { "0" };
        if margins_nose {
            return DocxRow {
                cells: vec![
                    DocxCell::from_text(label),
                    DocxCell::from_text(fmt_opt(cell_f64(0, c), "%9.0g")),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                ],
            };
        }
        if five_col {
            if let Some((estimate, note)) = group_note(c) {
                DocxRow {
                    cells: vec![
                        DocxCell::from_text(label),
                        DocxCell::from_text(estimate.to_string()),
                        DocxCell::from_text(note.to_string()),
                        DocxCell::default(),
                        DocxCell::default(),
                    ],
                }
            } else if otag != OmittedTag::None {
                let tag = if otag == OmittedTag::Empty {
                    "(empty)"
                } else {
                    "(omitted)"
                };
                DocxRow {
                    cells: vec![
                        DocxCell::from_text(label),
                        DocxCell::from_text(zero_str.to_string()),
                        DocxCell::from_text(tag.to_string()),
                        DocxCell::default(),
                        DocxCell::default(),
                    ],
                }
            } else {
                DocxRow {
                    cells: vec![
                        DocxCell::from_text(label),
                        DocxCell::from_text(fmt_opt(cell_f64(0, c), num_fmt)),
                        DocxCell::from_text(fmt_opt(cell_f64(1, c), num_fmt)),
                        DocxCell::from_text(fmt_opt(cell_f64(4, c), num_fmt)),
                        DocxCell::from_text(fmt_opt(cell_f64(5, c), num_fmt)),
                    ],
                }
            }
        } else if otag != OmittedTag::None {
            let tag = if otag == OmittedTag::Empty {
                "(empty)"
            } else {
                "(omitted)"
            };
            DocxRow {
                cells: vec![
                    DocxCell::from_text(label),
                    DocxCell::from_text(zero_str.to_string()),
                    DocxCell::from_text(tag.to_string()),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                    DocxCell::default(),
                ],
            }
        } else if let Some(bm) = beta_mat {
            let beta_str = match bm.values.get(c) {
                Some(MatrixCell::Finite(v)) => format_display(StataNum::Finite(*v), "%9.0g")
                    .map(|s| s.trim().to_string())
                    .unwrap_or_default(),
                Some(MatrixCell::Missing(m)) => m.to_string(),
                None => ".".to_string(),
            };
            DocxRow {
                cells: vec![
                    DocxCell::from_text(label),
                    DocxCell::from_text(fmt_opt(cell_f64(0, c), "%9.0g")),
                    DocxCell::from_text(fmt_opt(cell_f64(1, c), "%9.0g")),
                    DocxCell::from_text(fmt_opt(cell_f64(2, c), "%8.2f")),
                    DocxCell::from_text(fmt_opt(cell_f64(3, c), "%5.3f")),
                    DocxCell::default(),
                    DocxCell::from_text(beta_str),
                ],
            }
        } else {
            DocxRow {
                cells: vec![
                    DocxCell::from_text(label),
                    DocxCell::from_text(fmt_opt(cell_f64(0, c), "%9.0g")),
                    DocxCell::from_text(fmt_opt(cell_f64(1, c), "%9.0g")),
                    DocxCell::from_text(fmt_opt(cell_f64(2, c), "%8.2f")),
                    DocxCell::from_text(fmt_opt(cell_f64(3, c), "%5.3f")),
                    DocxCell::from_text(fmt_opt(cell_f64(4, c), "%9.0g")),
                    DocxCell::from_text(fmt_opt(cell_f64(5, c), "%9.0g")),
                ],
            }
        }
    };

    let push_blank_if_needed = |rows: &mut Vec<DocxRow>, min_len: usize| {
        if has_vsquish {
            return;
        }
        if rows.len() > min_len
            && rows
                .last()
                .is_some_and(|r| !r.cells.iter().all(|c| c.runs.is_empty()))
        {
            rows.push(DocxRow {
                cells: vec![DocxCell::default(); ncols],
            });
        }
    };

    let base_zero_val = if eform_on { 1.0 } else { 0.0 };
    let is_zero_omitted = |col: usize| -> bool {
        if margins_nose {
            return false;
        }
        cell_f64(0, col).is_some_and(|v| (v - base_zero_val).abs() < 1e-12)
            && cell_f64(1, col).is_none()
    };

    let mut c = 0usize;
    let mut section_start_row = header_row_count;
    let mut prev_was_grouped = false;
    let mut heckman_athrho_col: Option<usize> = None;
    let mut xtreg_sigma_u_col: Option<usize> = None;

    while c < table_mat.cols {
        let (eq, term) = table_mat
            .col_stripes
            .get(c)
            .cloned()
            .unwrap_or_else(|| (String::new(), format!("c{}", c + 1)));

        if skip_eq(&eq) {
            c += 1;
            continue;
        }

        if is_aux_eq(&eq) {
            if !offset_emitted && let Some(ref oi) = offset_info {
                push_offset_row(rows, oi);
                offset_emitted = true;
            }
            // Stata does NOT insert a blank row before auxiliary `/` parameters (e.g. /cut1, /lnalpha).
            prev_was_grouped = false;
            let aux_name = if is_intreg && eq == "lnsigma" {
                "lnsigma".to_string()
            } else if is_xtreg_mle && matches!(eq.as_str(), "sigma_u" | "sigma_e") {
                eq.clone()
            } else {
                term.clone()
            };
            let b = cell_f64(0, c);
            let se = cell_f64(1, c);
            let stat = cell_f64(2, c);
            let pval = cell_f64(3, c);
            let ll = cell_f64(4, c);
            let ul = cell_f64(5, c);
            let crit = cell_f64(7, c).unwrap_or(1.959_963_984_540_054);

            // `tobit` var(e.y): no leading `/` and log-transformed CI `[b*exp(-crit*se/b), b*exp(+crit*se/b)]`.
            if est_cmd == "tobit" && aux_name.starts_with("var(") {
                let (t_ll, t_ul) = match (b, se) {
                    (Some(bv), Some(sv)) if bv > 0.0 => {
                        let d = crit * sv / bv;
                        (Some(bv * (-d).exp()), Some(bv * d.exp()))
                    }
                    _ => (ll, ul),
                };
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text(aux_name),
                        DocxCell::from_text(fmt_opt(b, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(se, b.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(t_ll, b.is_some())),
                        DocxCell::from_text(fmt_aux_val(t_ul, b.is_some())),
                    ],
                });
                c += 1;
                continue;
            }

            // `xtreg, mle`: `/sigma_u`, `/sigma_e` (log-CI when b > 0, `.` when b <= 0) + derived `rho`.
            if is_xtreg_mle && matches!(aux_name.as_str(), "sigma_u" | "sigma_e") {
                let (t_ll, t_ul) = match (b, se) {
                    (Some(bv), Some(sv)) if bv > 0.0 && sv > 0.0 => {
                        let d = crit * sv / bv;
                        (Some(bv * (-d).exp()), Some(bv * d.exp()))
                    }
                    _ => (None, None),
                };
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text(format!("/{aux_name}")),
                        DocxCell::from_text(fmt_opt(b, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(se, b.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(t_ll, b.is_some())),
                        DocxCell::from_text(fmt_aux_val(t_ul, b.is_some())),
                    ],
                });
                if aux_name == "sigma_u" {
                    xtreg_sigma_u_col = Some(c);
                } else if aux_name == "sigma_e"
                    && let Some(uc) = xtreg_sigma_u_col
                {
                    let su = cell_f64(0, uc);
                    let se_e = b;
                    match (su, se_e) {
                        (Some(u), Some(_)) if u <= 0.0 => {
                            rows.push(DocxRow {
                                cells: vec![
                                    DocxCell::from_text("rho".to_string()),
                                    DocxCell::from_text("0".to_string()),
                                    DocxCell::from_text("(omitted)".to_string()),
                                    DocxCell::default(),
                                    DocxCell::default(),
                                    DocxCell::default(),
                                    DocxCell::default(),
                                ],
                            });
                        }
                        (Some(u), Some(e)) if u > 0.0 && e > 0.0 => {
                            let denom = u * u + e * e;
                            let rho = (u * u) / denom;
                            let rho_se = active_est.and_then(|est| {
                                let p = est.b.len();
                                let v_uu = est.v.get(uc * p + uc).copied().unwrap_or(f64::NAN);
                                let v_ee = est.v.get(c * p + c).copied().unwrap_or(f64::NAN);
                                let v_ue = est.v.get(uc * p + c).copied().unwrap_or(0.0);
                                let du = 2.0 * u * e * e / (denom * denom);
                                let de = -2.0 * u * u * e / (denom * denom);
                                let var_r = du * du * v_uu + 2.0 * du * de * v_ue + de * de * v_ee;
                                (var_r.is_finite() && var_r >= 0.0).then(|| var_r.sqrt())
                            });
                            let (r_ll, r_ul) = match rho_se {
                                Some(rs) if rho > 0.0 && rho < 1.0 && rs > 0.0 => {
                                    // Black-box Stata 19.5: `xtreg, mle` reports a probit-transformed
                                    // delta-method CI for `rho`: Phi(Phi^-1(rho) +/- z * se / phi(Phi^-1(rho))).
                                    let q_opt = eval_scalar_or_row0(
                                        session,
                                        &format!("invnormal({rho:.17e})"),
                                    )
                                    .ok()
                                    .and_then(|v| match v {
                                        StataValue::Numeric(StataNum::Finite(x)) => Some(x),
                                        _ => None,
                                    });
                                    let phi_opt = q_opt.and_then(|q| {
                                        eval_scalar_or_row0(
                                            session,
                                            &format!("normalden({q:.17e})"),
                                        )
                                        .ok()
                                        .and_then(|v| {
                                            match v {
                                                StataValue::Numeric(StataNum::Finite(x))
                                                    if x > 0.0 =>
                                                {
                                                    Some(x)
                                                }
                                                _ => None,
                                            }
                                        })
                                    });
                                    match (q_opt, phi_opt) {
                                        (Some(q), Some(phi)) => {
                                            let half = crit * rs / phi;
                                            let lo = eval_scalar_or_row0(
                                                session,
                                                &format!("normal({:.17e})", q - half),
                                            )
                                            .ok()
                                            .and_then(|v| match v {
                                                StataValue::Numeric(StataNum::Finite(x)) => Some(x),
                                                _ => None,
                                            });
                                            let hi = eval_scalar_or_row0(
                                                session,
                                                &format!("normal({:.17e})", q + half),
                                            )
                                            .ok()
                                            .and_then(|v| match v {
                                                StataValue::Numeric(StataNum::Finite(x)) => Some(x),
                                                _ => None,
                                            });
                                            (lo, hi)
                                        }
                                        _ => (None, None),
                                    }
                                }
                                _ => (None, None),
                            };
                            rows.push(DocxRow {
                                cells: vec![
                                    DocxCell::from_text("rho".to_string()),
                                    DocxCell::from_text(fmt_opt(Some(rho), "%9.0g")),
                                    DocxCell::from_text(fmt_aux_val(rho_se, true)),
                                    DocxCell::default(),
                                    DocxCell::default(),
                                    DocxCell::from_text(fmt_aux_val(r_ll, true)),
                                    DocxCell::from_text(fmt_aux_val(r_ul, true)),
                                ],
                            });
                        }
                        _ => {}
                    }
                }
                c += 1;
                continue;
            }

            // `_diparm*` transformed auxiliary columns (e.g. `streg` Weibull `p`, `1/p`): emit
            // bare parameter name without leading `/`, blank z and P>|z|.
            if eq.starts_with("_diparm") {
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text(aux_name),
                        DocxCell::from_text(fmt_opt(b, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(se, b.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(ll, b.is_some())),
                        DocxCell::from_text(fmt_aux_val(ul, b.is_some())),
                    ],
                });
                c += 1;
                continue;
            }

            // `meglm`/`melogit`/`mepoisson`/`meologit`/`meoprobit` random-effect variance rows
            // (`/var(_cons[id])` -> `id` header row + `var(_cons)` row, blank z and P>|z|).
            if matches!(
                est_cmd,
                "meglm"
                    | "melogit"
                    | "mepoisson"
                    | "menbreg"
                    | "meologit"
                    | "meoprobit"
                    | "metobit"
            ) && aux_name.starts_with("var(")
                && aux_name.ends_with(')')
                && let Some(lb) = aux_name.find('[')
                && let Some(rb) = aux_name.rfind(']')
                && lb < rb
            {
                let grp = aux_name[lb + 1..rb].trim().to_string();
                let inner_lbl = format!("{}{}", &aux_name[..lb], &aux_name[rb + 1..]);
                let mut grp_cells = vec![DocxCell::default(); ncols];
                grp_cells[0] = DocxCell::from_text(grp);
                rows.push(DocxRow { cells: grp_cells });
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text(inner_lbl),
                        DocxCell::from_text(fmt_opt(b, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(se, b.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(ll, b.is_some())),
                        DocxCell::from_text(fmt_aux_val(ul, b.is_some())),
                    ],
                });
                c += 1;
                continue;
            }

            let show_zp = matches!(
                (est_cmd, aux_name.as_str()),
                ("truncreg", "sigma")
                    | ("heckman", "athrho" | "lnsigma")
                    | ("biprobit" | "heckprobit", "athrho")
                    | ("intreg", "lnsigma")
                    | (
                        "streg",
                        "ln_p" | "ln_sig" | "ln_gam" | "lnsigma" | "lngamma" | "gamma"
                    )
            );
            rows.push(DocxRow {
                cells: vec![
                    DocxCell::from_text(format!("/{aux_name}")),
                    DocxCell::from_text(fmt_opt(b, "%9.0g")),
                    DocxCell::from_text(fmt_aux_val(se, b.is_some())),
                    DocxCell::from_text(if show_zp {
                        fmt_opt(stat, "%8.2f")
                    } else {
                        String::new()
                    }),
                    DocxCell::from_text(if show_zp {
                        fmt_opt(pval, "%5.3f")
                    } else {
                        String::new()
                    }),
                    DocxCell::from_text(fmt_aux_val(ll, b.is_some())),
                    DocxCell::from_text(fmt_aux_val(ul, b.is_some())),
                ],
            });

            if matches!(est_cmd, "nbreg" | "xtpoisson")
                && (aux_name == "lnalpha" || aux_name == "lndelta")
            {
                let trans_lbl = if aux_name == "lnalpha" {
                    "alpha"
                } else {
                    "delta"
                };
                let b_tr = b.map(f64::exp).filter(|v| v.is_finite());
                let se_tr = match (b_tr, se) {
                    (Some(v), Some(s)) => Some(v * s).filter(|x| x.is_finite()),
                    _ => None,
                };
                let ll_tr = ll.map(f64::exp).filter(|v| v.is_finite());
                let ul_tr = ul.map(f64::exp).filter(|v| v.is_finite());
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text(trans_lbl.to_string()),
                        DocxCell::from_text(fmt_opt(b_tr, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(se_tr, b_tr.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(ll_tr, b_tr.is_some())),
                        DocxCell::from_text(fmt_aux_val(ul_tr, b_tr.is_some())),
                    ],
                });
            } else if is_intreg && aux_name == "lnsigma" {
                let sig = b.map(f64::exp).filter(|v| v.is_finite());
                let sig_se = match (sig, se) {
                    (Some(sv), Some(s)) => Some(sv * s),
                    _ => None,
                };
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text("sigma".to_string()),
                        DocxCell::from_text(fmt_opt(sig, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(sig_se, sig.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(ll.map(f64::exp), sig.is_some())),
                        DocxCell::from_text(fmt_aux_val(ul.map(f64::exp), sig.is_some())),
                    ],
                });
            } else if matches!(est_cmd, "biprobit" | "heckprobit") && aux_name == "athrho" {
                let rho = b.map(f64::tanh);
                let rho_se = match (b, se) {
                    (Some(a), Some(s)) => {
                        let ch = a.cosh();
                        Some(s / (ch * ch))
                    }
                    _ => None,
                };
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text("rho".to_string()),
                        DocxCell::from_text(fmt_opt(rho, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(rho_se, rho.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(ll.map(f64::tanh), rho.is_some())),
                        DocxCell::from_text(fmt_aux_val(ul.map(f64::tanh), rho.is_some())),
                    ],
                });
            } else if est_cmd == "heckman" && aux_name == "athrho" {
                heckman_athrho_col = Some(c);
            } else if est_cmd == "heckman" && aux_name == "lnsigma" {
                let sig = b.map(f64::exp).filter(|v| v.is_finite());
                let sig_se = match (sig, se) {
                    (Some(sv), Some(s)) => Some(sv * s),
                    _ => None,
                };
                if let Some(ac) = heckman_athrho_col {
                    let a_b = cell_f64(0, ac);
                    let a_se = cell_f64(1, ac);
                    let a_ll = cell_f64(4, ac);
                    let a_ul = cell_f64(5, ac);
                    let rho = a_b.map(f64::tanh);
                    let rho_se = match (a_b, a_se) {
                        (Some(a), Some(s)) => {
                            let ch = a.cosh();
                            Some(s / (ch * ch))
                        }
                        _ => None,
                    };
                    rows.push(DocxRow {
                        cells: vec![
                            DocxCell::from_text("rho".to_string()),
                            DocxCell::from_text(fmt_opt(rho, "%9.0g")),
                            DocxCell::from_text(fmt_aux_val(rho_se, rho.is_some())),
                            DocxCell::default(),
                            DocxCell::default(),
                            DocxCell::from_text(fmt_aux_val(a_ll.map(f64::tanh), rho.is_some())),
                            DocxCell::from_text(fmt_aux_val(a_ul.map(f64::tanh), rho.is_some())),
                        ],
                    });
                    rows.push(DocxRow {
                        cells: vec![
                            DocxCell::from_text("sigma".to_string()),
                            DocxCell::from_text(fmt_opt(sig, "%9.0g")),
                            DocxCell::from_text(fmt_aux_val(sig_se, sig.is_some())),
                            DocxCell::default(),
                            DocxCell::default(),
                            DocxCell::from_text(fmt_aux_val(ll.map(f64::exp), sig.is_some())),
                            DocxCell::from_text(fmt_aux_val(ul.map(f64::exp), sig.is_some())),
                        ],
                    });
                    let lambda = match (rho, sig) {
                        (Some(r), Some(s)) => Some(r * s),
                        _ => None,
                    };
                    let lam_se = match (a_b, sig, lambda, active_est) {
                        (Some(a), Some(sv), Some(lam), Some(est)) => {
                            let p = est.b.len();
                            let v_aa = est.v.get(ac * p + ac).copied().unwrap_or(f64::NAN);
                            let v_ss = est.v.get(c * p + c).copied().unwrap_or(f64::NAN);
                            let v_as = est.v.get(ac * p + c).copied().unwrap_or(0.0);
                            let ch = a.cosh();
                            let dg_da = sv / (ch * ch);
                            let dg_ds = lam;
                            let var_l = dg_da * dg_da * v_aa
                                + 2.0 * dg_da * dg_ds * v_as
                                + dg_ds * dg_ds * v_ss;
                            (var_l.is_finite() && var_l >= 0.0).then(|| var_l.sqrt())
                        }
                        _ => None,
                    };
                    let lam_ll = match (lambda, lam_se) {
                        (Some(l), Some(s)) => Some(l - crit * s),
                        _ => None,
                    };
                    let lam_ul = match (lambda, lam_se) {
                        (Some(l), Some(s)) => Some(l + crit * s),
                        _ => None,
                    };
                    rows.push(DocxRow {
                        cells: vec![
                            DocxCell::from_text("lambda".to_string()),
                            DocxCell::from_text(fmt_opt(lambda, "%9.0g")),
                            DocxCell::from_text(fmt_aux_val(lam_se, lambda.is_some())),
                            DocxCell::default(),
                            DocxCell::default(),
                            DocxCell::from_text(fmt_aux_val(lam_ll, lambda.is_some())),
                            DocxCell::from_text(fmt_aux_val(lam_ul, lambda.is_some())),
                        ],
                    });
                } else {
                    rows.push(DocxRow {
                        cells: vec![
                            DocxCell::from_text("sigma".to_string()),
                            DocxCell::from_text(fmt_opt(sig, "%9.0g")),
                            DocxCell::from_text(fmt_aux_val(sig_se, sig.is_some())),
                            DocxCell::default(),
                            DocxCell::default(),
                            DocxCell::from_text(fmt_aux_val(ll.map(f64::exp), sig.is_some())),
                            DocxCell::from_text(fmt_aux_val(ul.map(f64::exp), sig.is_some())),
                        ],
                    });
                }
            } else if matches!(est_cmd, "xtlogit" | "xtprobit") && aux_name == "lnsig2u" {
                let sig_u = b.map(|v| (0.5 * v).exp()).filter(|v| v.is_finite());
                let sig_u_se = match (sig_u, se) {
                    (Some(su), Some(s)) => Some(0.5 * su * s),
                    _ => None,
                };
                let sig_u_ll = ll.map(|v| (0.5 * v).exp()).filter(|v| v.is_finite());
                let sig_u_ul = ul.map(|v| (0.5 * v).exp()).filter(|v| v.is_finite());
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text("sigma_u".to_string()),
                        DocxCell::from_text(fmt_opt(sig_u, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(sig_u_se, sig_u.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(sig_u_ll, sig_u.is_some())),
                        DocxCell::from_text(fmt_aux_val(sig_u_ul, sig_u.is_some())),
                    ],
                });
                let denom_var = if est_cmd == "xtlogit" {
                    std::f64::consts::PI * std::f64::consts::PI / 3.0
                } else {
                    1.0
                };
                let rho_fn = |x: f64| 1.0 / (1.0 + denom_var * (-x).exp());
                let rho = b.map(rho_fn).filter(|v| v.is_finite());
                let rho_se = match (rho, se) {
                    (Some(r), Some(s)) => Some(r * (1.0 - r) * s),
                    _ => None,
                };
                let rho_ll = ll.map(rho_fn).filter(|v| v.is_finite());
                let rho_ul = ul.map(rho_fn).filter(|v| v.is_finite());
                rows.push(DocxRow {
                    cells: vec![
                        DocxCell::from_text("rho".to_string()),
                        DocxCell::from_text(fmt_opt(rho, "%9.0g")),
                        DocxCell::from_text(fmt_aux_val(rho_se, rho.is_some())),
                        DocxCell::default(),
                        DocxCell::default(),
                        DocxCell::from_text(fmt_aux_val(rho_ll, rho.is_some())),
                        DocxCell::from_text(fmt_aux_val(rho_ul, rho.is_some())),
                    ],
                });
            }
            c += 1;
            continue;
        }

        if multi_eq && eq != last_eq {
            if !last_eq.is_empty()
                && !offset_emitted
                && let Some(ref oi) = offset_info
            {
                push_offset_row(rows, oi);
                offset_emitted = true;
            }
            last_eq = eq.clone();
            prev_was_grouped = false;
            let eq_display = if matches!(est_cmd, "mprobit" | "mlogit")
                && let Some(est) = active_est
            {
                let (lbl, has_vl) = lookup_var_value_label(session, &est.depvar, &eq);
                if has_vl { lbl } else { eq.clone() }
            } else {
                eq.clone()
            };
            let mut eq_end = c;
            while eq_end < table_mat.cols
                && table_mat.col_stripes.get(eq_end).map(|(e, _)| e.as_str()) == Some(eq.as_str())
            {
                eq_end += 1;
            }
            let all_base_omitted = eq_end > c && (c..eq_end).all(&is_zero_omitted);
            if all_base_omitted {
                let mut base_cells = vec![DocxCell::default(); ncols];
                base_cells[0] = DocxCell::from_text(eq_display);
                base_cells[1] = DocxCell::from_text("(base outcome)".to_string());
                rows.push(DocxRow { cells: base_cells });
                section_start_row = rows.len();
                c = eq_end;
                continue;
            }
            let mut eq_cells = vec![DocxCell::default(); ncols];
            eq_cells[0] = DocxCell::from_text(eq_display);
            rows.push(DocxRow { cells: eq_cells });
            section_start_row = rows.len();
        }

        let kind = classify_etable_term(session, &term, max_lbl_len);
        match kind {
            TermKind::Plain(display_term) => {
                // Check for consecutive time-series operator group sharing one base var (e.g. `x`, `L.x`).
                let (op0, base0) = split_ts_plain_term(&display_term);
                let mut ts_end = c + 1;
                let mut any_ts_op = op0.is_some();
                while !five_col && ts_end < table_mat.cols {
                    let (neq, nterm) = table_mat
                        .col_stripes
                        .get(ts_end)
                        .cloned()
                        .unwrap_or_default();
                    if (multi_eq && neq != last_eq) || is_aux_eq(&neq) || skip_eq(&neq) {
                        break;
                    }
                    if let TermKind::Plain(ndisp) =
                        classify_etable_term(session, &nterm, max_lbl_len)
                    {
                        let (nop, nbase) = split_ts_plain_term(&ndisp);
                        if nbase == base0 {
                            any_ts_op |= nop.is_some();
                            ts_end += 1;
                            continue;
                        }
                    }
                    break;
                }
                if any_ts_op && ts_end > c + 1 {
                    push_blank_if_needed(rows, section_start_row);
                    let mut hdr_cells = vec![DocxCell::default(); ncols];
                    hdr_cells[0] = DocxCell::from_text(stub_abbrev_var(base0, 12));
                    rows.push(DocxRow { cells: hdr_cells });
                    for ci in c..ts_end {
                        let (_, cterm) = table_mat.col_stripes.get(ci).cloned().unwrap_or_default();
                        let raw_t = cterm.strip_prefix("o.").unwrap_or(&cterm);
                        let (op_opt, _) = split_ts_plain_term(raw_t);
                        let op_lbl = op_opt.unwrap_or_else(|| "--.".to_string());
                        let col_spec = active_est.and_then(|e| e.design.columns.get(ci));
                        let omitted = is_zero_omitted(ci);
                        let otag = if col_spec.is_some_and(|cs| cs.is_empty) {
                            OmittedTag::Empty
                        } else if omitted {
                            OmittedTag::Omitted
                        } else {
                            OmittedTag::None
                        };
                        rows.push(make_data_row(op_lbl, ci, otag));
                    }
                    prev_was_grouped = true;
                    c = ts_end;
                    continue;
                }
                if prev_was_grouped {
                    push_blank_if_needed(rows, section_start_row);
                    prev_was_grouped = false;
                }
                let col_spec = active_est.and_then(|e| e.design.columns.get(c));
                let omitted = is_zero_omitted(c);
                let otag = if col_spec.is_some_and(|cs| cs.is_empty) {
                    OmittedTag::Empty
                } else if omitted {
                    OmittedTag::Omitted
                } else {
                    OmittedTag::None
                };
                let stub = if five_col {
                    stub_abbrev_var(&display_term, 27)
                } else {
                    stub_abbrev_var(&display_term, 12)
                };
                rows.push(make_data_row(stub, c, otag));
                c += 1;
            }
            TermKind::ContInteraction(display_term) => {
                push_blank_if_needed(rows, section_start_row);
                let omitted = is_zero_omitted(c);
                let otag = if omitted {
                    OmittedTag::Omitted
                } else {
                    OmittedTag::None
                };
                rows.push(make_data_row(display_term, c, otag));
                prev_was_grouped = true;
                c += 1;
            }
            TermKind::FactorItem {
                group_key,
                join_sep,
                is_interaction,
                ..
            } => {
                // Collect the entire contiguous run for `group_key` in this equation.
                struct GroupItem {
                    col_i: usize,
                    level_parts: Vec<String>,
                    inline_lbl: String,
                    has_vlabel: bool,
                    otag: OmittedTag,
                }
                let mut group_items: Vec<GroupItem> = Vec::new();
                while c < table_mat.cols {
                    let (ceq, cterm) = table_mat
                        .col_stripes
                        .get(c)
                        .cloned()
                        .unwrap_or_else(|| (String::new(), format!("c{}", c + 1)));
                    if (multi_eq && ceq != last_eq) || is_aux_eq(&ceq) || skip_eq(&ceq) {
                        break;
                    }
                    match classify_etable_term(session, &cterm, max_lbl_len) {
                        TermKind::FactorItem {
                            group_key: gk,
                            level_parts,
                            inline_label,
                            has_value_label,
                            is_base,
                            ..
                        } if gk == group_key => {
                            let col_spec = active_est.and_then(|e| e.design.columns.get(c));
                            let omitted = is_zero_omitted(c);
                            let is_col_empty = col_spec.is_some_and(|cs| cs.is_empty);
                            let is_col_base = !is_col_empty
                                && (col_spec.is_some_and(|cs| cs.is_base) || (is_base && omitted));
                            if !is_col_base {
                                let otag = if is_col_empty {
                                    OmittedTag::Empty
                                } else if omitted {
                                    OmittedTag::Omitted
                                } else {
                                    OmittedTag::None
                                };
                                group_items.push(GroupItem {
                                    col_i: c,
                                    level_parts,
                                    inline_lbl: inline_label,
                                    has_vlabel: has_value_label,
                                    otag,
                                });
                            }
                            c += 1;
                        }
                        _ => break,
                    }
                }
                if group_items.is_empty() {
                    continue;
                }
                push_blank_if_needed(rows, section_start_row);
                let single_unlabelled =
                    !is_interaction && group_items.len() == 1 && !group_items[0].has_vlabel;
                if single_unlabelled {
                    let item = &group_items[0];
                    rows.push(make_data_row(
                        item.inline_lbl.clone(),
                        item.col_i,
                        item.otag,
                    ));
                    prev_was_grouped = false;
                } else {
                    // Format factor/interaction header: abbreviate single long names to 12 chars,
                    // and wrap long `#` interaction headers across lines (e.g. `g#` / `c.` / `a_very_lon~e`).
                    let hdr_lines: Vec<String> =
                        if !five_col && group_key.contains('#') && group_key.len() > 12 {
                            let parts: Vec<&str> = group_key.split('#').collect();
                            let mut lines = Vec::new();
                            for (idx, part) in parts.iter().enumerate() {
                                let trail = if idx + 1 < parts.len() { "#" } else { "" };
                                if let Some(cvar) = part.strip_prefix("c.")
                                    && part.len() + trail.len() > 12
                                {
                                    lines.push("c.".to_string());
                                    lines.push(format!("{}{trail}", stub_abbrev_var(cvar, 12)));
                                } else {
                                    lines.push(format!("{}{trail}", stub_abbrev_var(part, 12)));
                                }
                            }
                            lines
                        } else if !five_col && !group_key.contains('#') && !group_key.contains('@')
                        {
                            vec![stub_abbrev_var(&group_key, 12)]
                        } else {
                            vec![group_key]
                        };
                    for hl in hdr_lines {
                        let mut hdr_cells = vec![DocxCell::default(); ncols];
                        hdr_cells[0] = DocxCell::from_text(hl);
                        rows.push(DocxRow { cells: hdr_cells });
                    }
                    for item in &group_items {
                        let joined = item.level_parts.join(join_sep);
                        // Wrap 2+-part `#` interaction labels onto separate lines when > 11 chars
                        // (matches Stata `low#` / `no#` / `a twelve ..`, `one & two#` / `no`).
                        if join_sep == "#" && item.level_parts.len() >= 2 && joined.len() > 11 {
                            for part in &item.level_parts[..item.level_parts.len() - 1] {
                                let mut wrap_cells = vec![DocxCell::default(); ncols];
                                wrap_cells[0] = DocxCell::from_text(format!("{part}#"));
                                rows.push(DocxRow { cells: wrap_cells });
                            }
                            let last_lbl = item.level_parts.last().cloned().unwrap_or_default();
                            rows.push(make_data_row(last_lbl, item.col_i, item.otag));
                        } else {
                            rows.push(make_data_row(joined, item.col_i, item.otag));
                        }
                    }
                    // Single-item non-interaction factor groups (e.g. labelled binary `h` -> `yes`)
                    // do NOT insert a trailing blank before plain variables (`_cons`, `w`),
                    // while multi-item groups and interactions do.
                    prev_was_grouped = is_interaction || group_items.len() > 1;
                }
            }
        }
    }
    if !offset_emitted && let Some(ref oi) = offset_info {
        push_offset_row(rows, oi);
    }
}

fn exec_table_cell_or_range(
    session: &mut StataSession,
    tbl_name: &str,
    after_name: &str,
    opts_raw: &str,
) -> Result<(), SessionError> {
    let (coords_raw, trailing) = extract_leading_paren(after_name)
        .ok_or_else(|| SessionError::syntax("putdocx table: invalid (row, col) specification"))?;
    let coord_parts = split_comma_args(coords_raw);
    if coord_parts.len() != 2 {
        return Err(SessionError::syntax(
            "putdocx table: expected (row, col) specification",
        ));
    }
    let trailing = trailing.trim();
    if let Some(rhs) = trailing.strip_prefix('=') {
        exec_table_cell_assign(
            session,
            tbl_name,
            coord_parts[0].trim(),
            coord_parts[1].trim(),
            rhs.trim(),
            opts_raw,
        )
    } else if trailing.is_empty() {
        exec_table_range_edit(
            session,
            tbl_name,
            coord_parts[0].trim(),
            coord_parts[1].trim(),
            opts_raw,
        )
    } else {
        Err(SessionError::syntax(format!(
            "putdocx table: unexpected '{trailing}'"
        )))
    }
}

fn exec_table_cell_assign(
    session: &mut StataSession,
    tbl_name: &str,
    row_expr: &str,
    col_expr: &str,
    rhs: &str,
    opts_raw: &str,
) -> Result<(), SessionError> {
    let tid = {
        let doc = require_active_doc(session)?;
        *doc.table_names
            .get(tbl_name)
            .ok_or_else(|| SessionError::runtime(198, format!("table {tbl_name} not found")))?
    };
    let r_1 = eval_cell_index(session, row_expr)?;
    let c_1 = eval_cell_index(session, col_expr)?;
    let (
        nrows,
        row_cells_len,
        tbl_ncols,
        tbl_usable_twips,
        tbl_autofit_contents,
        existing_colspan,
        begin_body_width_emu,
    ) = {
        let doc = require_active_doc(session)?;
        let tbl = &doc.table_store[tid];
        if r_1 > tbl.rows.len() || c_1 > tbl.rows[r_1 - 1].cells.len() {
            return Err(SessionError::runtime(
                198,
                format!("cell ({r_1}, {c_1}) out of range"),
            ));
        }
        let begin_bw = doc
            .sections
            .first()
            .map_or(BODY_IMAGE_MAX_WIDTH_EMU, SectionProps::body_width_emu);
        (
            tbl.rows.len(),
            tbl.rows[r_1 - 1].cells.len(),
            tbl.ncols.max(1),
            tbl.section_usable_twips,
            tbl.autofit_contents,
            tbl.rows[r_1 - 1].cells[c_1 - 1].colspan.max(1),
            begin_bw,
        )
    };

    let mut fmt = TextFormatOpts::default();
    let mut append = false;
    let mut colspan: Option<usize> = None;
    let mut rowspan: Option<usize> = None;
    let mut halign: Option<String> = None;
    let mut valign: Option<String> = None;
    let mut img_w: Option<u64> = None;
    let mut img_h: Option<u64> = None;
    let mut img_link = false;
    let mut saw_shading = false;
    let mut cell_borders: BTreeMap<String, BorderSpec> = BTreeMap::new();
    let mut saw_empty_border = false;
    let mut saw_nonempty_border = false;
    if has_whitespace_only_paren_opt(opts_raw, "border") {
        return Err(SessionError::syntax("invalid border()"));
    }

    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("append", None) => append = true,
            ("colspan", Some(s)) => {
                let n = eval_positive_int(session, s)?;
                colspan = Some(n);
            }
            ("rowspan", Some(s)) => {
                let n = eval_positive_int(session, s)?;
                rowspan = Some(n);
            }
            ("halign", Some(s)) => halign = Some(normalize_halign(s)?),
            ("valign", Some(s)) => valign = Some(unquote_or_trim(s)?),
            ("shading", Some(s)) => {
                if saw_shading {
                    return Err(SessionError::syntax(
                        "option shading() specified more than once",
                    ));
                }
                saw_shading = true;
                // Black-box Stata 19.5: `putdocx table t(i,j) = ("x"), shading(...)` places
                // `<w:shd>` on the text run (`<w:rPr>`), leaving cell `<w:tcPr>` untouched.
                fmt.shading = parse_shading_opt(s, ShadingContext::TableCellContent)?;
            }
            ("width", Some(s)) => img_w = parse_image_length_emu(s)?,
            ("height", Some(s)) => img_h = parse_image_length_emu(s)?,
            ("link", None) => img_link = true,
            ("border", None) => {
                return Err(SessionError::syntax(
                    "option border() incorrectly specified",
                ));
            }
            ("border", Some("")) => {
                if saw_empty_border {
                    return Err(SessionError::syntax(
                        "option border() specified more than once",
                    ));
                }
                saw_empty_border = true;
            }
            ("border", Some(s)) => {
                saw_nonempty_border = true;
                for (side, spec) in parse_border_opt(s, false)? {
                    cell_borders.insert(side, spec);
                }
            }
            ("margin", Some(_)) => {}
            _ => {
                if !parse_text_format_opt(&mut fmt, &opt.name, opt.arg.as_deref())? {
                    return Err(SessionError::option_not_allowed(&opt.name));
                }
            }
        }
    }
    if saw_empty_border && saw_nonempty_border {
        return Err(SessionError::syntax(
            "option border() may not be combined with border(...)",
        ));
    }

    if let Some(cs) = colspan
        && cs >= 2
        && row_cells_len - (c_1 - 1) <= 1
    {
        return Err(SessionError::runtime(
            198,
            "colspan() requires at least one cell to the right",
        ));
    }

    enum AssignedContent {
        Run(DocxRun),
        Image {
            ext: String,
            bytes: Vec<u8>,
            link_target: Option<String>,
            w: u64,
            h: u64,
            linebreaks: usize,
        },
        NestedTable(DocxTable),
    }

    let content = if rhs.starts_with('(') {
        let expr_src = extract_single_paren_expr(rhs)
            .ok_or_else(|| SessionError::syntax("putdocx table: invalid (exp)"))?;
        let val = eval_scalar_or_row0(session, expr_src)?;
        let mut text = format_putdocx_value(&val, fmt.nformat.as_deref(), "%11.0g", true, true)?;
        if fmt.trim {
            text = text.trim().to_string();
        }
        AssignedContent::Run(DocxRun::Text {
            text,
            bold: fmt.bold,
            italic: fmt.italic,
            underline: fmt.underline,
            strikeout: fmt.strikeout,
            allcaps: fmt.allcaps,
            smallcaps: fmt.smallcaps,
            superscript: fmt.superscript,
            subscript: fmt.subscript,
            font_name: fmt.font_name,
            font_size_half_pt: fmt.font_size_half_pt,
            color_hex: fmt.color_hex,
            shading: fmt.shading,
            linebreaks_after: fmt.linebreaks_after,
            hyperlink: fmt.hyperlink,
        })
    } else if let Some(after) = strip_keyword_call(rhs, "image") {
        let (inner, rest) = extract_leading_paren(after)
            .ok_or_else(|| SessionError::syntax("putdocx table: invalid image(filename)"))?;
        if !rest.trim().is_empty() {
            return Err(SessionError::syntax(
                "putdocx table: invalid image(filename)",
            ));
        }
        let raw_path = unquote_or_trim(inner)?;
        if raw_path.trim().is_empty() {
            return Err(SessionError::syntax("image() requires a filename"));
        }
        let resolved_path = session.resolve_read_path(&raw_path)?;
        let (ext, bytes, def_w, def_h) = read_image_file(session, &raw_path)?;
        let eff_colspan = colspan.unwrap_or(existing_colspan).max(1);
        let (cell_max_emu, fill_cell) = if tbl_autofit_contents {
            (begin_body_width_emu, false)
        } else {
            let col_twips = u64::from(tbl_usable_twips / (tbl_ncols as u32));
            ((col_twips * 635 * (eff_colspan as u64)).max(9525), true)
        };
        let (w, h) = resolve_image_emu(img_w, img_h, def_w, def_h, cell_max_emu, fill_cell, false);
        AssignedContent::Image {
            ext,
            bytes,
            link_target: img_link.then(|| format!("file:{}", resolved_path.display())),
            w,
            h,
            linebreaks: fmt.linebreaks_after,
        }
    } else if let Some(after) = strip_keyword_call(rhs, "table") {
        let (inner, rest) = extract_leading_paren(after)
            .ok_or_else(|| SessionError::syntax("putdocx table: invalid table(name)"))?;
        if !rest.trim().is_empty() {
            return Err(SessionError::syntax("putdocx table: invalid table(name)"));
        }
        let sub_name = unquote_or_trim(inner)?;
        let doc = require_active_doc(session)?;
        let &sub_tid = doc
            .table_names
            .get(&sub_name)
            .ok_or_else(|| SessionError::runtime(198, format!("table {sub_name} not found")))?;
        if sub_tid == tid {
            return Err(SessionError::runtime(
                198,
                "cannot embed a table inside itself",
            ));
        }
        // Snapshot by value (matches Stata 19.5: later edits to `inner` do not change `outer`).
        AssignedContent::NestedTable(doc.table_store[sub_tid].clone())
    } else {
        return Err(SessionError::syntax(format!(
            "putdocx table: invalid cell assignment '{rhs}'"
        )));
    };

    let doc = require_active_doc_mut(session)?;
    let run_to_push = match content {
        AssignedContent::Run(run) => Some(run),
        AssignedContent::Image {
            ext,
            bytes,
            link_target,
            w,
            h,
            linebreaks,
        } => {
            let media_id = if link_target.is_some() {
                None
            } else {
                let mid = doc.media.len();
                doc.media.push(DocxMedia { ext, bytes });
                Some(mid)
            };
            Some(DocxRun::Image {
                media_id,
                link_target,
                width_emu: w,
                height_emu: h,
                linebreaks_after: linebreaks,
            })
        }
        AssignedContent::NestedTable(sub_tbl) => {
            let cell = &mut doc.table_store[tid].rows[r_1 - 1].cells[c_1 - 1];
            if !append {
                cell.runs.clear();
                cell.nested_tables.clear();
                cell.bold = false;
                cell.italic = false;
                cell.halign = None;
            }
            cell.nested_tables.push(sub_tbl);
            None
        }
    };

    let tbl = &mut doc.table_store[tid];
    {
        let cell = &mut tbl.rows[r_1 - 1].cells[c_1 - 1];
        if let Some(run) = run_to_push {
            if !append {
                cell.runs.clear();
                cell.nested_tables.clear();
                cell.bold = false;
                cell.italic = false;
                cell.halign = None;
            }
            cell.runs.push(run);
        }
        if !append {
            if fmt.bold {
                cell.bold = true;
            }
            if fmt.italic {
                cell.italic = true;
            }
        }
        if halign.is_some() {
            cell.halign = halign;
        }
        if valign.is_some() {
            cell.valign = valign;
        }
        for (side, spec) in &cell_borders {
            merge_border_spec(&mut cell.borders, side.clone(), spec.clone());
        }
    }
    apply_adjacent_cell_borders(tbl, r_1 - 1, c_1 - 1, &cell_borders);

    if let Some(cs) = colspan
        && cs >= 2
    {
        let row = &mut tbl.rows[r_1 - 1];
        let remaining = row.cells.len() - (c_1 - 1);
        let merge_n = cs.min(remaining);
        row.cells[c_1 - 1].colspan = merge_n;
        row.cells.drain(c_1..(c_1 - 1 + merge_n));
    }
    if let Some(rs) = rowspan {
        let clamped = rs.min(nrows - (r_1 - 1));
        tbl.rows[r_1 - 1].cells[c_1 - 1].rowspan = clamped;
        for row_i in r_1..(r_1 - 1 + clamped) {
            if c_1 - 1 < tbl.rows[row_i].cells.len() {
                let covered = &mut tbl.rows[row_i].cells[c_1 - 1];
                covered.v_covered = true;
                covered.rowspan = 1;
            }
        }
    }

    Ok(())
}

fn exec_table_range_edit(
    session: &mut StataSession,
    tbl_name: &str,
    row_spec: &str,
    col_spec: &str,
    opts_raw: &str,
) -> Result<(), SessionError> {
    let (tid, nrows, ncols) = {
        let doc = require_active_doc(session)?;
        let &tid = doc
            .table_names
            .get(tbl_name)
            .ok_or_else(|| SessionError::runtime(198, format!("table {tbl_name} not found")))?;
        let tbl = &doc.table_store[tid];
        (tid, tbl.rows.len(), tbl.ncols)
    };
    let row_is_all = row_spec == ".";
    let col_is_all = col_spec == ".";
    let rows_sel = parse_index_spec(session, row_spec, nrows)?;
    let cols_sel = parse_index_spec(session, col_spec, ncols)?;

    let mut addrows: Option<(usize, bool)> = None;
    let mut addcols: Option<(usize, bool)> = None;
    let mut drop_flag = false;
    let mut colspan: Option<usize> = None;
    let mut rowspan: Option<usize> = None;
    let mut fmt = TextFormatOpts::default();
    let mut halign: Option<String> = None;
    let mut valign: Option<String> = None;
    let mut shading: Option<ShadingSpec> = None;
    let mut saw_shading = false;
    let mut cell_borders: BTreeMap<String, BorderSpec> = BTreeMap::new();
    let mut saw_empty_border = false;
    let mut saw_nonempty_border = false;
    let mut saw_height = false;
    if has_whitespace_only_paren_opt(opts_raw, "border") {
        return Err(SessionError::syntax("invalid border()"));
    }

    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("addrows", Some(s)) => addrows = Some(parse_add_count_pos(session, s)?),
            ("addcols", Some(s)) => addcols = Some(parse_add_count_pos(session, s)?),
            ("drop", None) => drop_flag = true,
            ("colspan", Some(s)) => colspan = Some(eval_positive_int(session, s)?),
            ("rowspan", Some(s)) => rowspan = Some(eval_positive_int(session, s)?),
            ("halign", Some(s)) => halign = Some(normalize_halign(s)?),
            ("valign", Some(s)) => valign = Some(unquote_or_trim(s)?),
            ("shading", Some(s)) => {
                if saw_shading {
                    return Err(SessionError::syntax(
                        "option shading() specified more than once",
                    ));
                }
                saw_shading = true;
                shading = parse_shading_opt(s, ShadingContext::TableCellFormat)?
            }
            ("border", None) => {
                return Err(SessionError::syntax(
                    "option border() incorrectly specified",
                ));
            }
            ("border", Some("")) => {
                if saw_empty_border {
                    return Err(SessionError::syntax(
                        "option border() specified more than once",
                    ));
                }
                saw_empty_border = true;
            }
            ("border", Some(s)) => {
                saw_nonempty_border = true;
                for (side, spec) in parse_border_opt(s, false)? {
                    cell_borders.insert(side, spec);
                }
            }
            ("height", Some(s)) => {
                saw_height = true;
                validate_row_height_opt(s)?;
            }
            ("margin", Some(_))
            | ("width", Some(_))
            | ("nosplit", None)
            | ("split", None)
            | ("nobold", None)
            | ("noitalic", None) => {}
            _ => {
                if !parse_text_format_opt(&mut fmt, &opt.name, opt.arg.as_deref())? {
                    return Err(SessionError::option_not_allowed(&opt.name));
                }
            }
        }
    }
    if saw_empty_border && saw_nonempty_border {
        return Err(SessionError::syntax(
            "option border() may not be combined with border(...)",
        ));
    }

    if addrows.is_some() && (!col_is_all || rows_sel.len() != 1) {
        return Err(SessionError::runtime(
            198,
            "addrows() requires a single row with column wildcard (i, .)",
        ));
    }
    if saw_height && (!col_is_all || rows_sel.len() != 1) {
        return Err(SessionError::runtime(
            198,
            "height() requires a single row with column wildcard (i, .)",
        ));
    }
    if addcols.is_some() && (!row_is_all || cols_sel.len() != 1) {
        return Err(SessionError::runtime(
            198,
            "addcols() requires a single column with row wildcard (., j)",
        ));
    }
    if drop_flag {
        let single_row_drop = !row_is_all && col_is_all && rows_sel.len() == 1;
        let single_col_drop = row_is_all && !col_is_all && cols_sel.len() == 1;
        if !single_row_drop && !single_col_drop {
            return Err(SessionError::runtime(
                198,
                "drop requires a single row (i, .) or single column (., j)",
            ));
        }
    }
    if (colspan.is_some() || rowspan.is_some()) && (rows_sel.len() != 1 || cols_sel.len() != 1) {
        return Err(SessionError::runtime(
            198,
            "colspan()/rowspan() require a single cell (i, j)",
        ));
    }
    if let Some(cs) = colspan {
        let r_idx = rows_sel[0];
        let c_idx = cols_sel[0];
        let tbl = &require_active_doc(session)?.table_store[tid];
        if c_idx >= tbl.rows[r_idx].cells.len() {
            return Err(SessionError::runtime(
                198,
                format!("cell ({}, {}) out of range", r_idx + 1, c_idx + 1),
            ));
        }
        if cs >= 2 && tbl.rows[r_idx].cells.len() - c_idx <= 1 {
            return Err(SessionError::runtime(
                198,
                "colspan() requires at least one cell to the right",
            ));
        }
    }
    if rowspan.is_some() {
        let r_idx = rows_sel[0];
        let c_idx = cols_sel[0];
        let tbl = &require_active_doc(session)?.table_store[tid];
        if c_idx >= tbl.rows[r_idx].cells.len() {
            return Err(SessionError::runtime(
                198,
                format!("cell ({}, {}) out of range", r_idx + 1, c_idx + 1),
            ));
        }
    }

    let doc = require_active_doc_mut(session)?;
    let tbl = &mut doc.table_store[tid];

    if let Some(cs) = colspan
        && cs >= 2
    {
        let r_idx = rows_sel[0];
        let c_idx = cols_sel[0];
        let row = &mut tbl.rows[r_idx];
        let remaining = row.cells.len() - c_idx;
        let merge_n = cs.min(remaining);
        row.cells[c_idx].colspan = merge_n;
        row.cells.drain((c_idx + 1)..(c_idx + merge_n));
    }
    if let Some(rs) = rowspan {
        let r_idx = rows_sel[0];
        let c_idx = cols_sel[0];
        let clamped = rs.min(tbl.rows.len() - r_idx);
        tbl.rows[r_idx].cells[c_idx].rowspan = clamped;
        for row_i in (r_idx + 1)..(r_idx + clamped) {
            if c_idx < tbl.rows[row_i].cells.len() {
                let covered = &mut tbl.rows[row_i].cells[c_idx];
                covered.v_covered = true;
                covered.rowspan = 1;
            }
        }
    }

    for &r in &rows_sel {
        let row_len = tbl.rows[r].cells.len();
        let active_cols: Vec<usize> = if col_is_all {
            (0..row_len).collect()
        } else {
            cols_sel.iter().copied().filter(|&c| c < row_len).collect()
        };
        for c in active_cols {
            let cell = &mut tbl.rows[r].cells[c];
            if fmt.bold {
                cell.bold = true;
            }
            if fmt.italic {
                cell.italic = true;
            }
            if let Some(ref ha) = halign {
                cell.halign = Some(ha.clone());
            }
            if let Some(ref va) = valign {
                cell.valign = Some(va.clone());
            }
            if let Some(ref sh) = shading {
                cell.shading = Some(sh.clone());
            }
            for (side, spec) in &cell_borders {
                merge_border_spec(&mut cell.borders, side.clone(), spec.clone());
            }
            if let Some(ref nf) = fmt.nformat
                && !cell.runs.is_empty()
                && cell.runs.iter().all(|r| {
                    matches!(
                        r,
                        DocxRun::Text { text, .. }
                            if text.trim().parse::<f64>().is_ok_and(f64::is_finite)
                    )
                })
            {
                for run in &mut cell.runs {
                    if let DocxRun::Text { text, .. } = run
                        && let Ok(v) = text.trim().parse::<f64>()
                        && let Some(formatted) = format_putdocx_num(StataNum::Finite(v), nf, true)
                    {
                        *text = if fmt.trim {
                            formatted.trim().to_string()
                        } else {
                            formatted
                        };
                    }
                }
            }
            if fmt.bold
                || fmt.italic
                || fmt.underline.is_some()
                || fmt.strikeout
                || fmt.font_name.is_some()
                || fmt.font_size_half_pt.is_some()
                || fmt.color_hex.is_some()
            {
                for run in &mut cell.runs {
                    if let DocxRun::Text {
                        bold,
                        italic,
                        underline,
                        strikeout,
                        font_name,
                        font_size_half_pt,
                        color_hex,
                        ..
                    } = run
                    {
                        if fmt.bold {
                            *bold = true;
                        }
                        if fmt.italic {
                            *italic = true;
                        }
                        if fmt.underline.is_some() {
                            *underline = fmt.underline.clone();
                        }
                        if fmt.strikeout {
                            *strikeout = true;
                        }
                        if fmt.font_name.is_some() {
                            *font_name = fmt.font_name.clone();
                        }
                        if fmt.font_size_half_pt.is_some() {
                            *font_size_half_pt = fmt.font_size_half_pt;
                        }
                        if fmt.color_hex.is_some() {
                            *color_hex = fmt.color_hex.clone();
                        }
                    }
                }
            }
        }
    }
    if !cell_borders.is_empty() {
        for &r in &rows_sel {
            let row_len = tbl.rows[r].cells.len();
            let active_cols: Vec<usize> = if col_is_all {
                (0..row_len).collect()
            } else {
                cols_sel.iter().copied().filter(|&c| c < row_len).collect()
            };
            for c in active_cols {
                apply_adjacent_cell_borders(tbl, r, c, &cell_borders);
            }
        }
    }

    if let Some((count, before)) = addrows {
        let anchor = if before { rows_sel[0] } else { rows_sel[0] + 1 };
        let mut v_owners: Vec<Option<usize>> = vec![None; tbl.ncols];
        if anchor < tbl.rows.len() {
            for (c, owner_slot) in v_owners.iter_mut().enumerate().take(tbl.ncols) {
                if c < tbl.rows[anchor].cells.len() && tbl.rows[anchor].cells[c].v_covered {
                    for prev in (0..anchor).rev() {
                        if c < tbl.rows[prev].cells.len() && !tbl.rows[prev].cells[c].v_covered {
                            *owner_slot = Some(prev);
                            break;
                        }
                    }
                }
            }
        }
        for offset in 0..count {
            let mut cells = vec![DocxCell::default(); tbl.ncols];
            for (c, owner) in v_owners.iter().enumerate() {
                if owner.is_some() {
                    cells[c].v_covered = true;
                }
            }
            tbl.rows.insert(anchor + offset, DocxRow { cells });
        }
        for (c, owner) in v_owners.iter().enumerate() {
            if let Some(prev) = owner
                && c < tbl.rows[*prev].cells.len()
            {
                tbl.rows[*prev].cells[c].rowspan += count;
            }
        }
    }

    if let Some((count, before)) = addcols {
        let anchor = if before { cols_sel[0] } else { cols_sel[0] + 1 };
        for row in &mut tbl.rows {
            if row.cells.len() == 1 && row.cells[0].colspan == tbl.ncols {
                row.cells[0].colspan += count;
            } else {
                let ins_at = anchor.min(row.cells.len());
                for offset in 0..count {
                    row.cells.insert(ins_at + offset, DocxCell::default());
                }
            }
        }
        tbl.ncols += count;
    }

    if !cell_borders.is_empty() {
        for &r in &rows_sel {
            let row_len = tbl.rows[r].cells.len();
            let active_cols: Vec<usize> = if col_is_all {
                (0..row_len).collect()
            } else {
                cols_sel.iter().copied().filter(|&c| c < row_len).collect()
            };
            for c in active_cols {
                apply_adjacent_cell_borders(tbl, r, c, &cell_borders);
            }
        }
    }
    if drop_flag {
        if !row_is_all && col_is_all {
            if tbl.rows.len() <= 1 {
                return Err(SessionError::runtime(
                    198,
                    "cannot drop all rows from table",
                ));
            }
            let r = rows_sel[0];
            for c in 0..tbl.rows[r].cells.len() {
                if tbl.rows[r].cells[c].v_covered {
                    for prev in (0..r).rev() {
                        if c < tbl.rows[prev].cells.len() && !tbl.rows[prev].cells[c].v_covered {
                            tbl.rows[prev].cells[c].rowspan =
                                tbl.rows[prev].cells[c].rowspan.saturating_sub(1).max(1);
                            break;
                        }
                    }
                } else if tbl.rows[r].cells[c].rowspan > 1
                    && r + 1 < tbl.rows.len()
                    && c < tbl.rows[r + 1].cells.len()
                {
                    let span = tbl.rows[r].cells[c].rowspan;
                    tbl.rows[r + 1].cells[c].v_covered = false;
                    tbl.rows[r + 1].cells[c].rowspan = span - 1;
                }
            }
            tbl.rows.remove(r);
        } else {
            if tbl.ncols <= 1 {
                return Err(SessionError::runtime(
                    198,
                    "cannot drop all columns from table",
                ));
            }
            let c = cols_sel[0];
            for row in &mut tbl.rows {
                if row.cells.len() == 1 && row.cells[0].colspan == tbl.ncols {
                    row.cells[0].colspan = (tbl.ncols - 1).max(1);
                } else if c < row.cells.len() {
                    row.cells.remove(c);
                }
            }
            tbl.ncols -= 1;
        }
    }

    Ok(())
}

fn parse_add_count_pos(session: &StataSession, arg: &str) -> Result<(usize, bool), SessionError> {
    let parts = split_comma_args(arg);
    if parts.is_empty() || parts.len() > 2 {
        return Err(SessionError::syntax(format!(
            "invalid addrows/addcols({arg})"
        )));
    }
    let count = eval_positive_int(session, &parts[0])?;
    let before = if let Some(pos) = parts.get(1) {
        match pos.trim().to_ascii_lowercase().as_str() {
            "before" => true,
            "after" => false,
            other => {
                return Err(SessionError::syntax(format!(
                    "invalid position '{other}'; expected before or after"
                )));
            }
        }
    } else {
        false
    };
    Ok((count, before))
}

fn parse_index_spec(
    session: &StataSession,
    spec: &str,
    limit: usize,
) -> Result<Vec<usize>, SessionError> {
    let trimmed = spec.trim();
    if trimmed == "." {
        return Ok((0..limit).collect());
    }
    let mut indices = Vec::new();
    for tok in trimmed.split_whitespace() {
        if let Some((a_s, b_s)) = tok.split_once('/') {
            let a = eval_positive_int(session, a_s)?;
            let b = eval_positive_int(session, b_s)?;
            if a > limit || b > limit {
                return Err(SessionError::runtime(
                    125,
                    format!("elements of numlist '{tok}' out of range (1..{limit})"),
                ));
            }
            if a <= b {
                for v in a..=b {
                    indices.push(v - 1);
                }
            } else {
                for v in (b..=a).rev() {
                    indices.push(v - 1);
                }
            }
        } else {
            let v = eval_positive_int(session, tok)?;
            if v > limit {
                return Err(SessionError::runtime(
                    198,
                    format!("index {v} out of range (1..{limit})"),
                ));
            }
            indices.push(v - 1);
        }
    }
    if indices.is_empty() {
        return Err(SessionError::syntax("empty index specification"));
    }
    Ok(indices)
}

// =============================================================================================
// Subcommand: collect
// =============================================================================================

fn exec_collect(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let _ = require_active_doc(session)?;
    let (main, opts_raw) = split_options(tail);
    if !main.trim().is_empty() {
        return Err(SessionError::runtime(
            101,
            format!("varlist not allowed: {}", main.trim()),
        ));
    }
    let mut name_opt: Option<String> = None;
    let mut halign: Option<String> = None;
    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("name", Some(s)) => name_opt = Some(unquote_or_trim(s)?),
            ("halign", Some(s)) => halign = Some(normalize_halign(s)?),
            ("width", Some(_)) | ("layout", Some(_)) | ("indent", Some(_)) => {}
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }

    let tbl_opt = if let Some(ref req_name) = name_opt {
        Some(
            session
                .collected_table_by_name(req_name)
                .cloned()
                .ok_or_else(|| {
                    SessionError::runtime(111, format!("collection {req_name} not found"))
                })?,
        )
    } else {
        session.collected_table().cloned()
    };

    let Some(ctbl) = tbl_opt.filter(|t| {
        !t.col_headers.is_empty()
            || !t.rows.is_empty()
            || session
                .data_glue_state()
                .collect_layouts
                .get(&t.name)
                .is_some_and(|l| l.etable.is_some())
    }) else {
        let doc = require_active_doc_mut(session)?;
        let idx = doc.blocks.len();
        doc.blocks.push(DocxBlockItem::Paragraph(DocxParagraph {
            runs: vec![DocxRun::plain_text(
                "Your layout specification does not identify any items.".to_string(),
            )],
            ..Default::default()
        }));
        doc.current_para = Some(ParaTarget::Body(idx));
        return Ok(());
    };

    let fmt_val = |v: Option<f64>, nf: Option<&str>| -> String {
        match v {
            None => String::new(),
            Some(x) => {
                let f = nf.unwrap_or("%9.0g");
                if matches!(f, "%21x" | "%-21x") {
                    crate::session::format_stata_hex21(x)
                } else {
                    format_display(StataNum::Finite(x), f)
                        .map(|s| s.trim().to_string())
                        .unwrap_or_else(|| crate::session::format_macro_number(x))
                }
            }
        }
    };

    let rich_opt = session
        .data_glue_state()
        .collect_layouts
        .get(&ctbl.name)
        .cloned();

    let autofit_contents = rich_opt
        .as_ref()
        .is_some_and(|l| l.putdocx_autofit_contents);
    let table_halign = halign.or_else(|| rich_opt.as_ref().and_then(|l| l.putdocx_halign.clone()));
    let rendered_tables: Vec<(usize, Vec<DocxRow>)> = if let Some(layout) = rich_opt {
        match render_collect_layout(&layout, ctbl.nformat.as_deref()) {
            Ok(tbls) => tbls,
            Err(msg) => {
                let doc = require_active_doc_mut(session)?;
                let idx = doc.blocks.len();
                doc.blocks.push(DocxBlockItem::Paragraph(DocxParagraph {
                    runs: vec![DocxRun::plain_text(msg)],
                    ..Default::default()
                }));
                doc.current_para = Some(ParaTarget::Body(idx));
                return Ok(());
            }
        }
    } else {
        let ncols = ctbl.col_headers.len() + 1;
        let mut out_rows = Vec::with_capacity(ctbl.rows.len() + 1);
        let mut hdr = Vec::with_capacity(ncols);
        hdr.push(DocxCell::default());
        for h in &ctbl.col_headers {
            hdr.push(DocxCell::from_text(h.clone()));
        }
        out_rows.push(DocxRow { cells: hdr });
        for (lbl, vals) in &ctbl.rows {
            let mut rcells = Vec::with_capacity(ncols);
            rcells.push(DocxCell::from_text(lbl.clone()));
            for &v in vals {
                rcells.push(DocxCell::from_text(fmt_val(v, ctbl.nformat.as_deref())));
            }
            while rcells.len() < ncols {
                rcells.push(DocxCell::default());
            }
            out_rows.push(DocxRow { cells: rcells });
        }
        vec![(ncols, out_rows)]
    };

    let doc = require_active_doc_mut(session)?;
    let sec_usable_twips = doc
        .sections
        .last()
        .map_or(9360, SectionProps::usable_width_twips);
    for (ncols, rows) in rendered_tables {
        let tid = doc.table_store.len();
        doc.table_store.push(DocxTable {
            ncols,
            rows,
            halign: table_halign.clone(),
            section_usable_twips: sec_usable_twips,
            autofit_contents,
            borders: BTreeMap::new(),
        });
        doc.blocks.push(DocxBlockItem::Table(tid));
    }
    doc.current_para = None;
    Ok(())
}

fn effective_collect_levels(layout: &CollectDocxLayout, dname: &str) -> Vec<(String, String)> {
    let Some(dinfo) = layout.dims.get(dname) else {
        return Vec::new();
    };
    if let Some(filter) = layout.dim_level_filters.get(dname) {
        let mut out = Vec::new();
        for req in filter {
            if let Some(found) = dinfo
                .levels
                .iter()
                .find(|(k, l)| k.eq_ignore_ascii_case(req) || l.eq_ignore_ascii_case(req))
            {
                out.push(found.clone());
            }
        }
        out
    } else {
        dinfo.levels.clone()
    }
}

pub(super) fn collect_rule_matches(
    clauses: &[Vec<(String, Vec<String>)>],
    cell_tags: &BTreeMap<String, String>,
) -> bool {
    clauses.iter().any(|and_factors| {
        and_factors.iter().all(|(dim, vals)| {
            let actual = if dim == "cell_type" {
                cell_tags
                    .get("cell_type")
                    .map(String::as_str)
                    .or(Some("item"))
            } else {
                cell_tags.get(dim).map(String::as_str)
            };
            let Some(actual) = actual else {
                return false;
            };
            if vals.is_empty() {
                true
            } else {
                vals.iter().any(|v| v == actual)
            }
        })
    })
}

fn format_collect_num(v: f64, nf: &str) -> String {
    if matches!(nf, "%21x" | "%-21x") {
        crate::session::format_stata_hex21(v)
    } else {
        format_display(StataNum::Finite(v), nf)
            .map(|s| s.trim().to_string())
            .unwrap_or_else(|| crate::session::format_macro_number(v))
    }
}

fn apply_collect_sformat(base: &str, sfmt: &str) -> String {
    let mut out = String::with_capacity(sfmt.len() + base.len());
    let bytes = sfmt.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 1 < bytes.len() {
            if bytes[i + 1] == b's' {
                out.push_str(base);
                i += 2;
                continue;
            } else if bytes[i + 1] == b'%' {
                out.push('%');
                i += 2;
                continue;
            }
        }
        let ch = sfmt[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn format_collect_bounded(
    v: f64,
    nf: &str,
    min_rule: Option<(f64, Option<&str>)>,
    max_rule: Option<(f64, Option<&str>)>,
) -> String {
    if let Some((min_v, lbl)) = min_rule
        && v < min_v
    {
        return lbl
            .map(str::to_string)
            .unwrap_or_else(|| format!("<{}", format_collect_num(min_v, nf)));
    }
    if let Some((max_v, lbl)) = max_rule
        && v > max_v
    {
        return lbl
            .map(str::to_string)
            .unwrap_or_else(|| format!(">{}", format_collect_num(max_v, nf)));
    }
    format_collect_num(v, nf)
}

fn resolve_collect_cell_halign(
    layout: &CollectDocxLayout,
    cell_tags: &BTreeMap<String, String>,
) -> Option<String> {
    layout
        .cell_haligns
        .iter()
        .rev()
        .find(|(clauses, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, ha)| ha.clone())
}

pub(super) fn format_collect_layout_value(
    layout: &CollectDocxLayout,
    cell_tags: &BTreeMap<String, String>,
    fallback_nformat: Option<&str>,
    v: f64,
) -> String {
    let res_key = cell_tags.get("result").map(String::as_str);
    let nf = layout
        .cell_nformats
        .iter()
        .rev()
        .find(|(clauses, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, f)| f.as_str())
        .or_else(|| res_key.and_then(|rk| layout.stat_nformats.get(rk).map(String::as_str)))
        .or(layout.default_nformat.as_deref())
        .or(fallback_nformat)
        .unwrap_or("%9.0g");
    let min_rule = layout
        .cell_minimums
        .iter()
        .rev()
        .find(|(clauses, _, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, thr, lbl)| (*thr, lbl.as_deref()));
    let max_rule = layout
        .cell_maximums
        .iter()
        .rev()
        .find(|(clauses, _, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, thr, lbl)| (*thr, lbl.as_deref()));
    let base = format_collect_bounded(v, nf, min_rule, max_rule);
    let sf = layout
        .cell_sformats
        .iter()
        .rev()
        .find(|(clauses, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, f)| f.as_str())
        .or_else(|| res_key.and_then(|rk| layout.stat_sformats.get(rk).map(String::as_str)))
        .or(layout.default_sformat.as_deref());
    if let Some(sfmt) = sf {
        apply_collect_sformat(&base, sfmt)
    } else {
        base
    }
}

pub(super) fn default_etable_mstat_meta(name: &str) -> (&'static str, &'static str) {
    match name {
        "N" => ("Number of observations", "%12.0f"),
        "df_m" => ("Model DF", "%12.0f"),
        "df_r" => ("Residual DF", "%12.0f"),
        "N_g" => ("Number of groups", "%9.2f"),
        "N_clust" => ("Number of clusters", "%9.2f"),
        "N_sub" => ("Subpopulation observations", "%12.0f"),
        "r2" => ("R-squared", "%6.2f"),
        "r2_a" => ("Adjusted R-squared", "%6.2f"),
        "r2_p" => ("Pseudo R-squared", "%6.2f"),
        "r2_w" => ("R-squared for within model", "%6.2f"),
        "r2_b" => ("R-squared for between model", "%6.2f"),
        "r2_o" => ("R-squared for overall model", "%6.2f"),
        "rmse" => ("RMSE", "%6.2f"),
        "rank" => ("Rank of VCE", "%6.2f"),
        "ll" => ("Log likelihood", "%9.2f"),
        "ll_0" => ("Log likelihood, constant-only model", "%9.2f"),
        "aic" => ("AIC", "%9.2f"),
        "bic" => ("BIC", "%9.2f"),
        "F" => ("F statistic", "%9.2f"),
        "chi2" => ("\u{03c7}\u{00b2}", "%9.2f"),
        "p" => ("Model test p-value", "%6.2f"),
        "mss" => ("Model sum of squares", "%9.2f"),
        "rss" => ("Residual sum of squares", "%9.2f"),
        "depvar" => ("Dependent variable", ""),
        "cmd" => ("Command", ""),
        "vce" => ("VCE", ""),
        "vcetype" => ("VCE type", ""),
        _ => ("", "%9.2f"),
    }
}

fn default_etable_cstat_meta(name: &str) -> (&'static str, Option<&'static str>) {
    match name {
        "_r_b" => ("%9.3f", None),
        "_r_se" => ("%9.3f", Some("(%s)")),
        "_r_z" | "_r_z_abs" => ("%9.2f", None),
        "_r_p" => ("%9.2f", None),
        "_r_lb" | "_r_ub" => ("%9.3f", None),
        "_r_ci" => ("%9.3f", Some("[%s]")),
        "_r_df" => ("%9.2f", None),
        _ => ("%9.3f", None),
    }
}

fn format_star_threshold(t: f64) -> String {
    let s = format!("{t}");
    if t > 0.0
        && t < 1.0
        && let Some(stripped) = s.strip_prefix("0.")
    {
        format!(".{stripped}")
    } else {
        s
    }
}

fn etable_star_symbol(p: f64, levels: &[(f64, String)]) -> String {
    if !p.is_finite() {
        return String::new();
    }
    for (thr, sym) in levels {
        if p < *thr {
            return sym.clone();
        }
    }
    String::new()
}

#[allow(clippy::too_many_arguments)]
fn format_etable_numeric_cell(
    layout: &CollectDocxLayout,
    cell_tags: &BTreeMap<String, String>,
    v: f64,
    default_nf: &str,
    default_sf: Option<&str>,
    inline_nf: Option<&str>,
    inline_sf: Option<&str>,
    inline_min: Option<&(f64, Option<String>)>,
    inline_max: Option<&(f64, Option<String>)>,
) -> (String, Option<f64>) {
    let nf = layout
        .cell_nformats
        .iter()
        .rev()
        .find(|(clauses, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, f)| f.as_str())
        .or(inline_nf)
        .or(layout.default_nformat.as_deref())
        .unwrap_or(default_nf);
    let min_rule = layout
        .cell_minimums
        .iter()
        .rev()
        .find(|(clauses, _, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, thr, lbl)| (*thr, lbl.as_deref()))
        .or_else(|| inline_min.map(|(thr, lbl)| (*thr, lbl.as_deref())));
    let max_rule = layout
        .cell_maximums
        .iter()
        .rev()
        .find(|(clauses, _, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, thr, lbl)| (*thr, lbl.as_deref()))
        .or_else(|| inline_max.map(|(thr, lbl)| (*thr, lbl.as_deref())));
    let bounded = min_rule.is_some_and(|(m, _)| v < m) || max_rule.is_some_and(|(m, _)| v > m);
    let base = format_collect_bounded(v, nf, min_rule, max_rule);
    let sf = layout
        .cell_sformats
        .iter()
        .rev()
        .find(|(clauses, _)| collect_rule_matches(clauses, cell_tags))
        .map(|(_, f)| f.as_str())
        .or(inline_sf)
        .or(layout.default_sformat.as_deref())
        .or(default_sf);
    if let Some(sfmt) = sf {
        let rendered = apply_collect_sformat(&base, sfmt);
        // Any explicit or default `sformat()` (including `"%s"`) produces a string cell in Excel.
        (rendered, None)
    } else {
        (base, if bounded { None } else { Some(v) })
    }
}

/// Render an [`EtableLayout`] (plus any post-`etable` `collect style` rules on `layout`) into a
/// normalized table grid shared across `.docx`, `.txt`, `.tex`, `.md`, `.html`, `.xlsx`, `.pdf`,
/// and console display.
#[allow(clippy::too_many_lines)]
pub(super) fn render_etable_grid(
    layout: &CollectDocxLayout,
    et: &EtableLayout,
) -> Result<EtableRenderedGrid, String> {
    if et.models.is_empty() {
        return Err("Your layout specification does not identify any items.".to_string());
    }

    // Build unified ordered equations and global coefficient row order (matching Stata's
    // `coleq#colname` collection layout), keeping levels of any factor/interaction group
    // contiguous under a single group header.
    type EqRowSpec = (String, Option<String>, Option<String>, String);
    let mut eq_order: Vec<String> = Vec::new();
    let mut eq_labels: BTreeMap<String, String> = BTreeMap::new();
    let mut global_order: Vec<(String, Option<String>)> = Vec::new();
    let mut eq_rows: BTreeMap<String, Vec<EqRowSpec>> = BTreeMap::new();
    for m in &et.models {
        for c in &m.coefs {
            if !eq_order.contains(&c.eq) {
                eq_order.push(c.eq.clone());
                eq_labels.insert(c.eq.clone(), c.eq_label.clone());
            }
            if !global_order.iter().any(|(rn, _)| rn == &c.raw_name) {
                let g_item = (c.raw_name.clone(), c.group_key.clone());
                if let Some(ref gk) = c.group_key
                    && let Some(last_pos) = global_order
                        .iter()
                        .rposition(|(_, existing_gk)| existing_gk.as_deref() == Some(gk.as_str()))
                {
                    global_order.insert(last_pos + 1, g_item);
                } else {
                    global_order.push(g_item);
                }
            }
            let list = eq_rows.entry(c.eq.clone()).or_default();
            if list.iter().any(|(rn, _, _, _)| rn == &c.raw_name) {
                continue;
            }
            list.push((
                c.raw_name.clone(),
                c.group_key.clone(),
                c.group_label.clone(),
                c.display_label.clone(),
            ));
        }
    }
    // Stata's `etable` places `_cons` at the end of the `colname` dimension across merged models
    // unless `keep(...)` explicitly specified an earlier position.
    if !et.has_explicit_keep
        && let Some(pos) = global_order.iter().position(|(rn, _)| rn == "_cons")
    {
        let cons_item = global_order.remove(pos);
        global_order.push(cons_item);
    }
    let rank_of: BTreeMap<String, usize> = global_order
        .into_iter()
        .enumerate()
        .map(|(i, (rn, _))| (rn, i))
        .collect();
    for list in eq_rows.values_mut() {
        list.sort_by_key(|(rn, _, _, _)| rank_of.get(rn).copied().unwrap_or(usize::MAX));
    }

    // Per-model star sub-column: Stata adds the adjacent star column only for models that have at
    // least one displayed non-empty star cell when `showstars` is enabled.
    let attach_present = et
        .cstats
        .iter()
        .any(|cs| et.star_attach.iter().any(|a| a == &cs.name));
    let has_star_col: Vec<bool> = et
        .models
        .iter()
        .map(|m| {
            if !et.showstars || !attach_present || et.star_levels.is_empty() {
                return false;
            }
            m.coefs.iter().any(|c| {
                c.stats
                    .get("_r_p")
                    .is_some_and(|&p| !etable_star_symbol(p, &et.star_levels).is_empty())
            })
        })
        .collect();

    let ncols: usize = 1 + has_star_col
        .iter()
        .map(|&s| if s { 2 } else { 1 })
        .sum::<usize>();

    let lookup_dim_label = |dim: &str, key: &str| -> Option<String> {
        layout.dims.get(dim).and_then(|di| {
            di.levels
                .iter()
                .find(|(k, _)| k == key)
                .map(|(_, l)| l.clone())
        })
    };

    let header_cols: Vec<(String, usize)> = et
        .models
        .iter()
        .enumerate()
        .map(|(mi, m)| {
            let cmdset_key = m.cmdset.to_string();
            let default_lbl = match et.column_mode.as_str() {
                "index" => cmdset_key.clone(),
                "estimates" => {
                    if m.est_name == "." {
                        cmdset_key.clone()
                    } else {
                        m.est_name.clone()
                    }
                }
                "command" => m.cmd.clone(),
                "title" => {
                    if !m.title.is_empty() {
                        m.title.clone()
                    } else {
                        m.cmd.clone()
                    }
                }
                "dvlabel" => {
                    if !m.dvlabel.is_empty() {
                        m.dvlabel.clone()
                    } else if !m.depvar.is_empty() {
                        m.depvar.clone()
                    } else {
                        cmdset_key.clone()
                    }
                }
                _ => {
                    if !m.depvar.is_empty() {
                        m.depvar.clone()
                    } else {
                        cmdset_key.clone()
                    }
                }
            };
            let lbl = lookup_dim_label("etable_depvar", &cmdset_key).unwrap_or(default_lbl);
            let span = if has_star_col[mi] { 2 } else { 1 };
            (lbl, span)
        })
        .collect();

    let mut rows: Vec<Vec<EtableGridCell>> = Vec::new();
    let base_indent = usize::from(et.showeq);

    for eq in &eq_order {
        let Some(coef_specs) = eq_rows.get(eq) else {
            continue;
        };
        if coef_specs.is_empty() {
            continue;
        }
        if et.showeq {
            let mut erow = vec![(String::new(), None, None); ncols];
            let eq_txt = lookup_dim_label("coleq", eq)
                .or_else(|| eq_labels.get(eq).cloned())
                .unwrap_or_else(|| eq.clone());
            erow[0] = (eq_txt, None, None);
            rows.push(erow);
        }
        let mut cur_group: Option<&str> = None;
        for (raw_name, gkey, glbl, disp_lbl) in coef_specs {
            if gkey.as_deref() != cur_group {
                cur_group = gkey.as_deref();
                if let Some(gl) = glbl {
                    let mut grow = vec![(String::new(), None, None); ncols];
                    grow[0] = (format!("{}{gl}", "  ".repeat(base_indent)), None, None);
                    rows.push(grow);
                }
            }
            let row_indent = base_indent + usize::from(gkey.is_some());
            let eff_disp_lbl =
                lookup_dim_label("colname", raw_name).unwrap_or_else(|| disp_lbl.clone());
            for (ci, cs) in et.cstats.iter().enumerate() {
                let mut rcells = Vec::with_capacity(ncols);
                let stub = if ci == 0 {
                    format!("{}{eff_disp_lbl}", "  ".repeat(row_indent))
                } else if cs.name == "_r_df" {
                    format!("{}df", "  ".repeat(row_indent + 1))
                } else {
                    String::new()
                };
                rcells.push((stub, None, None));

                let mut any_val_cell = false;
                for (mi, m) in et.models.iter().enumerate() {
                    let coef_opt = m
                        .coefs
                        .iter()
                        .find(|c| c.eq == *eq && c.raw_name == *raw_name);
                    let mut ctags = BTreeMap::new();
                    ctags.insert("cell_type".to_string(), "item".to_string());
                    ctags.insert("result".to_string(), cs.name.clone());
                    ctags.insert("cmdset".to_string(), m.cmdset.to_string());
                    ctags.insert("etable_depvar".to_string(), m.cmdset.to_string());
                    ctags.insert("coleq".to_string(), eq.clone());
                    ctags.insert("colname".to_string(), raw_name.clone());
                    let halign = resolve_collect_cell_halign(layout, &ctags);

                    let (cell_txt, raw_num) = if let Some(coef) = coef_opt {
                        if cs.name == "_r_ci" {
                            let lb_opt = coef.stats.get("_r_lb").copied().filter(|x| x.is_finite());
                            let ub_opt = coef.stats.get("_r_ub").copied().filter(|x| x.is_finite());
                            if let Some(lb) = lb_opt {
                                let (def_nf, def_sf) = default_etable_cstat_meta("_r_ci");
                                let nf = layout
                                    .cell_nformats
                                    .iter()
                                    .rev()
                                    .find(|(cl, _)| collect_rule_matches(cl, &ctags))
                                    .map(|(_, f)| f.as_str())
                                    .or(cs.nformat.as_deref())
                                    .unwrap_or(def_nf);
                                let lb_s = format_collect_num(lb, nf);
                                let inner = if let Some(ub) = ub_opt {
                                    let ub_pad = format_display_padded(StataNum::Finite(ub), nf)
                                        .unwrap_or_else(|| format_collect_num(ub, nf));
                                    let delim = cs.cidelimiter.as_deref().unwrap_or(" ");
                                    format!("{lb_s}{delim}{ub_pad}")
                                } else {
                                    lb_s
                                };
                                let sf = layout
                                    .cell_sformats
                                    .iter()
                                    .rev()
                                    .find(|(cl, _)| collect_rule_matches(cl, &ctags))
                                    .map(|(_, f)| f.as_str())
                                    .or(cs.sformat.as_deref())
                                    .or(def_sf);
                                let rendered = if let Some(sfmt) = sf {
                                    apply_collect_sformat(&inner, sfmt)
                                } else {
                                    inner
                                };
                                (rendered, None)
                            } else {
                                (String::new(), None)
                            }
                        } else if let Some(&val) = coef.stats.get(&cs.name)
                            && val.is_finite()
                        {
                            let (def_nf, def_sf) = default_etable_cstat_meta(&cs.name);
                            format_etable_numeric_cell(
                                layout,
                                &ctags,
                                val,
                                def_nf,
                                def_sf,
                                cs.nformat.as_deref(),
                                cs.sformat.as_deref(),
                                cs.minimum.as_ref(),
                                cs.maximum.as_ref(),
                            )
                        } else {
                            (String::new(), None)
                        }
                    } else {
                        (String::new(), None)
                    };
                    if !cell_txt.is_empty() {
                        any_val_cell = true;
                    }
                    rcells.push((cell_txt, halign, raw_num));

                    if has_star_col[mi] {
                        let star_txt = if et.star_attach.iter().any(|a| a == &cs.name)
                            && let Some(coef) = coef_opt
                            && let Some(&p) = coef.stats.get("_r_p")
                        {
                            etable_star_symbol(p, &et.star_levels)
                        } else {
                            String::new()
                        };
                        if !star_txt.is_empty() {
                            any_val_cell = true;
                        }
                        rcells.push((star_txt, None, None));
                    }
                }
                if ci == 0 || any_val_cell {
                    rows.push(rcells);
                }
            }
        }
    }

    // Model statistics rows (`mstat(...)`).
    for ms in &et.mstats {
        let any_present = et.models.iter().any(|m| {
            m.mstats.get(&ms.name).is_some_and(|v| v.is_finite())
                || m.mstat_strings.contains_key(&ms.name)
                || m.mstat_missing.contains(&ms.name)
        });
        if !any_present {
            continue;
        }
        let (def_lbl, def_nf) = if ms.expr.is_some() {
            ("", "%9.2f")
        } else {
            default_etable_mstat_meta(&ms.name)
        };
        let row_lbl = lookup_dim_label("result", &ms.name)
            .or_else(|| ms.label.clone())
            .unwrap_or_else(|| {
                if def_lbl.is_empty() {
                    ms.name.clone()
                } else {
                    def_lbl.to_string()
                }
            });
        let mut rcells = Vec::with_capacity(ncols);
        rcells.push((row_lbl, None, None));
        for (mi, m) in et.models.iter().enumerate() {
            let mut ctags = BTreeMap::new();
            ctags.insert("cell_type".to_string(), "item".to_string());
            ctags.insert("result".to_string(), ms.name.clone());
            ctags.insert("cmdset".to_string(), m.cmdset.to_string());
            ctags.insert("etable_depvar".to_string(), m.cmdset.to_string());
            let halign = resolve_collect_cell_halign(layout, &ctags);
            let (txt, raw_num) = if let Some(&val) = m.mstats.get(&ms.name)
                && val.is_finite()
            {
                let eff_def_nf = if matches!(ms.name.as_str(), "N" | "df_m" | "df_r" | "N_sub")
                    && val.fract() != 0.0
                {
                    "%9.2f"
                } else {
                    def_nf
                };
                format_etable_numeric_cell(
                    layout,
                    &ctags,
                    val,
                    eff_def_nf,
                    None,
                    ms.nformat.as_deref(),
                    ms.sformat.as_deref(),
                    ms.minimum.as_ref(),
                    ms.maximum.as_ref(),
                )
            } else if let Some(sv) = m.mstat_strings.get(&ms.name) {
                let sf = layout
                    .cell_sformats
                    .iter()
                    .rev()
                    .find(|(cl, _)| collect_rule_matches(cl, &ctags))
                    .map(|(_, f)| f.as_str())
                    .or(ms.sformat.as_deref())
                    .or(layout.default_sformat.as_deref());
                let rendered = if let Some(sfmt) = sf {
                    apply_collect_sformat(sv, sfmt)
                } else {
                    sv.clone()
                };
                (rendered, None)
            } else if m.mstat_missing.contains(&ms.name) {
                (".".to_string(), None)
            } else {
                (String::new(), None)
            };
            rcells.push((txt, halign, raw_num));
            if has_star_col[mi] {
                rcells.push((String::new(), None, None));
            }
        }
        rows.push(rcells);
    }

    let mut notes = Vec::new();
    if et.showstars && et.showstarsnote && !et.star_levels.is_empty() {
        let sep = format!("{} ", et.star_delimiter);
        let legend = et
            .star_levels
            .iter()
            .map(|(thr, sym)| format!("{sym} p<{}", format_star_threshold(*thr)))
            .collect::<Vec<_>>()
            .join(&sep);
        notes.push(legend);
    }
    notes.extend(layout.notes.iter().cloned());

    Ok(EtableRenderedGrid {
        title: layout.title.clone(),
        header_cols,
        rows,
        notes,
        ncols,
    })
}

fn render_etable_docx(
    layout: &CollectDocxLayout,
    et: &EtableLayout,
) -> Result<Vec<(usize, Vec<DocxRow>)>, String> {
    let grid = render_etable_grid(layout, et)?;
    let mut out_rows: Vec<DocxRow> = Vec::with_capacity(grid.rows.len() + 3);
    if let Some(ref title) = grid.title {
        let mut tcell = DocxCell::from_text(title.clone());
        tcell.colspan = grid.ncols;
        out_rows.push(DocxRow { cells: vec![tcell] });
    }
    let mut hcells = Vec::with_capacity(grid.header_cols.len() + 1);
    hcells.push(DocxCell::default());
    for (lbl, span) in &grid.header_cols {
        let mut c = DocxCell::from_text(lbl.clone());
        c.colspan = *span;
        hcells.push(c);
    }
    out_rows.push(DocxRow { cells: hcells });
    for r in &grid.rows {
        let cells = r
            .iter()
            .map(|(txt, ha, _)| {
                let mut c = if txt.is_empty() {
                    DocxCell::default()
                } else {
                    DocxCell::from_text(txt.clone())
                };
                if let Some(h) = ha {
                    c.halign = Some(h.clone());
                }
                c
            })
            .collect();
        out_rows.push(DocxRow { cells });
    }
    if !grid.notes.is_empty() {
        let mut ncell = DocxCell {
            colspan: grid.ncols,
            ..Default::default()
        };
        for (idx, note) in grid.notes.iter().enumerate() {
            let mut run = DocxRun::plain_text(note.clone());
            if idx + 1 < grid.notes.len()
                && let DocxRun::Text {
                    linebreaks_after, ..
                } = &mut run
            {
                *linebreaks_after = 1;
            }
            ncell.runs.push(run);
        }
        out_rows.push(DocxRow { cells: vec![ncell] });
    }
    Ok(vec![(grid.ncols, out_rows)])
}

/// Render a collected table directly to standalone OOXML `.docx` bytes for `collect export *.docx`,
/// reusing the exact same `CollectDocxLayout` rendering as `putdocx collect`. Matches Stata 19.5:
/// if a `putdocx` document is already open in memory, removes any existing target when `replace`
/// was specified, clears the open document, and returns `r(110)`.
pub(super) fn render_collect_table_to_docx(
    session: &mut StataSession,
    ctbl: &crate::session::CollectedTable,
    resolved: &std::path::Path,
    replace: bool,
) -> Result<Vec<u8>, SessionError> {
    if session.data_glue_state().putdocx.is_some() {
        if replace && session.fs_exists(resolved) {
            let _ = session.fs_remove_file(resolved);
        }
        session.data_glue_state_mut().putdocx = None;
        return Err(SessionError::runtime(
            110,
            "document already open in memory",
        ));
    }
    let mut doc = PutDocxDocument::new(SectionProps::default());
    let rich_opt = session
        .data_glue_state()
        .collect_layouts
        .get(&ctbl.name)
        .cloned();
    let autofit_contents = rich_opt
        .as_ref()
        .is_some_and(|l| l.putdocx_autofit_contents);
    let table_halign = rich_opt.as_ref().and_then(|l| l.putdocx_halign.clone());
    let rendered_tables: Result<Vec<(usize, Vec<DocxRow>)>, String> = if let Some(layout) = rich_opt
    {
        render_collect_layout(&layout, ctbl.nformat.as_deref())
    } else if ctbl.rows.is_empty() && ctbl.col_headers.is_empty() {
        Err("Your layout specification does not identify any items.".to_string())
    } else {
        let ncols = ctbl.col_headers.len() + 1;
        let mut out_rows = Vec::with_capacity(ctbl.rows.len() + 1);
        let mut hdr = Vec::with_capacity(ncols);
        hdr.push(DocxCell::default());
        for h in &ctbl.col_headers {
            hdr.push(DocxCell::from_text(h.clone()));
        }
        out_rows.push(DocxRow { cells: hdr });
        for (lbl, vals) in &ctbl.rows {
            let mut rcells = Vec::with_capacity(ncols);
            rcells.push(DocxCell::from_text(lbl.clone()));
            for &v in vals {
                let txt = match v {
                    None => String::new(),
                    Some(x) => {
                        let f = ctbl.nformat.as_deref().unwrap_or("%9.0g");
                        if matches!(f, "%21x" | "%-21x") {
                            crate::session::format_stata_hex21(x)
                        } else {
                            format_display(StataNum::Finite(x), f)
                                .map(|s| s.trim().to_string())
                                .unwrap_or_else(|| crate::session::format_macro_number(x))
                        }
                    }
                };
                rcells.push(DocxCell::from_text(txt));
            }
            while rcells.len() < ncols {
                rcells.push(DocxCell::default());
            }
            out_rows.push(DocxRow { cells: rcells });
        }
        Ok(vec![(ncols, out_rows)])
    };

    match rendered_tables {
        Ok(tables) => {
            let sec_usable_twips = doc
                .sections
                .last()
                .map_or(9360, SectionProps::usable_width_twips);
            for (ncols, rows) in tables {
                let tid = doc.table_store.len();
                doc.table_store.push(DocxTable {
                    ncols,
                    rows,
                    halign: table_halign.clone(),
                    section_usable_twips: sec_usable_twips,
                    autofit_contents,
                    borders: BTreeMap::new(),
                });
                doc.blocks.push(DocxBlockItem::Table(tid));
            }
        }
        Err(msg) => {
            doc.blocks.push(DocxBlockItem::Paragraph(DocxParagraph {
                runs: vec![DocxRun::plain_text(msg)],
                ..Default::default()
            }));
        }
    }
    doc.to_docx_bytes()
}

fn render_collect_layout(
    layout: &CollectDocxLayout,
    fallback_nformat: Option<&str>,
) -> Result<Vec<(usize, Vec<DocxRow>)>, String> {
    if let Some(ref et) = layout.etable {
        return render_etable_docx(layout, et);
    }
    let no_items = || "Your layout specification does not identify any items.".to_string();
    if layout.cells.is_empty() {
        return Err(no_items());
    }

    // Any referenced dimension not present in the collection identifies zero items.
    for d in layout
        .row_dims
        .iter()
        .chain(layout.col_dims.iter())
        .chain(layout.tab_dims.iter())
    {
        if !layout.dims.contains_key(d) {
            return Err(no_items());
        }
    }

    // Verify that the layout uniquely matches items (no two distinct cells project onto the
    // same tuple of mentioned dimensions after applying `dim_level_filters`).
    let mut mentioned_dims: Vec<String> = Vec::new();
    for d in layout
        .tab_dims
        .iter()
        .chain(layout.row_dims.iter())
        .chain(layout.col_dims.iter())
    {
        if !mentioned_dims.contains(d) {
            mentioned_dims.push(d.clone());
        }
    }
    let allowed_per_dim: BTreeMap<String, Vec<String>> = mentioned_dims
        .iter()
        .map(|d| {
            let ks = effective_collect_levels(layout, d)
                .into_iter()
                .map(|(k, _)| k)
                .collect();
            (d.clone(), ks)
        })
        .collect();
    let mut matching_cells: Vec<&Vec<(String, String)>> = Vec::new();
    for ck in layout.cells.keys() {
        let mut ok = true;
        for d in &mentioned_dims {
            let cell_val = ck.iter().find(|(cd, _)| cd == d).map(|(_, v)| v.as_str());
            match cell_val {
                Some(v) => {
                    if !allowed_per_dim
                        .get(d)
                        .is_some_and(|ks| ks.iter().any(|k| k == v))
                    {
                        ok = false;
                        break;
                    }
                }
                None => {
                    if d != "var" {
                        ok = false;
                        break;
                    }
                }
            }
        }
        if ok {
            matching_cells.push(ck);
        }
    }
    if matching_cells.is_empty() {
        return Err(no_items());
    }
    let mut seen_projections: std::collections::BTreeSet<Vec<(String, String)>> =
        std::collections::BTreeSet::new();
    let mut has_collision = false;
    for ck in &matching_cells {
        let proj: Vec<(String, String)> = mentioned_dims
            .iter()
            .map(|d| {
                let v = ck
                    .iter()
                    .find(|(cd, _)| cd == d)
                    .map(|(_, v)| v.clone())
                    .unwrap_or_default();
                (d.clone(), v)
            })
            .collect();
        if !seen_projections.insert(proj) {
            has_collision = true;
            break;
        }
    }
    if has_collision {
        let mut hints: Vec<String> = Vec::new();
        for d in layout.dims.keys() {
            if mentioned_dims.contains(d) {
                continue;
            }
            let vals: std::collections::BTreeSet<Option<&str>> = matching_cells
                .iter()
                .map(|ck| ck.iter().find(|(cd, _)| cd == d).map(|(_, v)| v.as_str()))
                .collect();
            if vals.len() > 1 {
                hints.push(d.clone());
            }
        }
        let statcmd_vals: std::collections::BTreeSet<usize> = matching_cells
            .iter()
            .filter_map(|ck| layout.cell_statcmds.get(*ck).copied())
            .collect();
        if statcmd_vals.len() > 1 {
            hints.push("statcmd".to_string());
        }
        let msg = match hints.len() {
            0 => "Your layout specification does not uniquely match any items.".to_string(),
            1 => format!(
                "Your layout specification does not uniquely match any items. Dimension {} might help uniquely match items.",
                hints[0]
            ),
            2 => format!(
                "Your layout specification does not uniquely match any items. One or both of the dimensions {} and {} might help uniquely match items.",
                hints[0], hints[1]
            ),
            n => format!(
                "Your layout specification does not uniquely match any items. One or more of the dimensions {}, and {} might help uniquely match items.",
                hints[..n - 1].join(", "),
                hints[n - 1]
            ),
        };
        return Err(msg);
    }

    let cell_matches_prefix = |tags: &[(String, String)]| -> bool {
        layout.cells.keys().any(|ck| {
            tags.iter().all(|(d, v)| {
                if d == "var" && v.is_empty() {
                    !ck.iter().any(|(cd, _)| cd == "var")
                } else {
                    ck.iter().any(|(cd, cv)| cd == d && cv == v)
                }
            })
        })
    };

    let active_row_dims: Vec<String> = layout
        .row_dims
        .iter()
        .filter(|d| layout.dims.contains_key(*d))
        .cloned()
        .collect();
    let active_col_dims: Vec<String> = layout
        .col_dims
        .iter()
        .filter(|d| layout.dims.contains_key(*d))
        .cloned()
        .collect();
    let active_tab_dims: Vec<String> = layout
        .tab_dims
        .iter()
        .filter(|d| layout.dims.contains_key(*d))
        .cloned()
        .collect();

    type PrefixMatcher<'a> = &'a dyn Fn(&[(String, String)]) -> bool;

    fn collect_leaves(
        layout: &CollectDocxLayout,
        dims: &[String],
        depth: usize,
        prefix: &mut Vec<(String, String)>,
        out: &mut Vec<Vec<(String, String)>>,
        cell_matches_prefix: PrefixMatcher<'_>,
    ) {
        if depth >= dims.len() {
            if cell_matches_prefix(prefix) {
                out.push(prefix.clone());
            }
            return;
        }
        let dname = &dims[depth];
        if dname == "var" {
            let has_var_free = layout.cells.keys().any(|ck| {
                !ck.iter().any(|(cd, _)| cd == "var")
                    && prefix
                        .iter()
                        .all(|(d, v)| ck.iter().any(|(cd, cv)| cd == d && cv == v))
            });
            if has_var_free {
                prefix.push(("var".to_string(), String::new()));
                collect_leaves(layout, dims, depth + 1, prefix, out, cell_matches_prefix);
                prefix.pop();
            }
        }
        for (raw_k, _) in effective_collect_levels(layout, dname) {
            prefix.push((dname.clone(), raw_k));
            if cell_matches_prefix(prefix) {
                collect_leaves(layout, dims, depth + 1, prefix, out, cell_matches_prefix);
            }
            prefix.pop();
        }
    }

    let mut tab_leaves: Vec<Vec<(String, String)>> = Vec::new();
    if active_tab_dims.is_empty() {
        tab_leaves.push(Vec::new());
    } else {
        let mut pfx = Vec::new();
        collect_leaves(
            layout,
            &active_tab_dims,
            0,
            &mut pfx,
            &mut tab_leaves,
            &cell_matches_prefix,
        );
    }
    if tab_leaves.is_empty() {
        return Err(no_items());
    }

    let mut all_tables: Vec<(usize, Vec<DocxRow>)> = Vec::new();

    for tab_tags in &tab_leaves {
        let lookup_cell = |row_tags: &[(String, String)],
                           col_tags: &[(String, String)]|
         -> Option<(f64, BTreeMap<String, String>)> {
            let mut combined: BTreeMap<String, String> = BTreeMap::new();
            let mut require_var_free = false;
            for (d, k) in tab_tags
                .iter()
                .chain(row_tags.iter())
                .chain(col_tags.iter())
            {
                if d == "var" && k.is_empty() {
                    require_var_free = true;
                    continue;
                }
                combined.insert(d.clone(), k.clone());
            }
            // Fill any unmentioned dimensions that have a single level.
            for (dname, dinfo) in &layout.dims {
                if dname == "var" {
                    continue;
                }
                if !combined.contains_key(dname) && dinfo.levels.len() == 1 {
                    combined.insert(dname.clone(), dinfo.levels[0].0.clone());
                }
            }
            let key: Vec<(String, String)> = combined
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            if let Some(&v) = layout.cells.get(&key) {
                return Some((v, combined));
            }
            // If `"var"` was not set yet (and not explicitly constrained to var-free) and has a
            // single level, try with it.
            if !require_var_free
                && !combined.contains_key("var")
                && let Some(vinfo) = layout.dims.get("var")
                && vinfo.levels.len() == 1
            {
                let mut with_var = combined.clone();
                with_var.insert("var".to_string(), vinfo.levels[0].0.clone());
                let key2: Vec<(String, String)> = with_var
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect();
                if let Some(&v) = layout.cells.get(&key2) {
                    return Some((v, with_var));
                }
            }
            None
        };

        let cell_matches_in_tab = |tags: &[(String, String)]| -> bool {
            layout.cells.keys().any(|ck| {
                tab_tags.iter().chain(tags.iter()).all(|(d, v)| {
                    if d == "var" && v.is_empty() {
                        !ck.iter().any(|(cd, _)| cd == "var")
                    } else {
                        ck.iter().any(|(cd, cv)| cd == d && cv == v)
                    }
                })
            })
        };

        let mut col_leaves: Vec<Vec<(String, String)>> = Vec::new();
        if active_col_dims.is_empty() {
            col_leaves.push(Vec::new());
        } else {
            let mut pfx = Vec::new();
            collect_leaves(
                layout,
                &active_col_dims,
                0,
                &mut pfx,
                &mut col_leaves,
                &cell_matches_in_tab,
            );
        }
        if col_leaves.is_empty() {
            continue;
        }

        let tab_has_var_cells = layout.cells.keys().any(|ck| {
            ck.iter().any(|(cd, _)| cd == "var")
                && tab_tags
                    .iter()
                    .all(|(d, v)| ck.iter().any(|(cd, cv)| cd == d && cv == v))
        });
        let has_row_stub = !(!active_row_dims.is_empty()
            && active_row_dims.iter().all(|d| d == "var")
            && !tab_has_var_cells);
        let ncols = col_leaves.len() + usize::from(has_row_stub);
        let mut out_rows: Vec<DocxRow> = Vec::new();

        // Emit tab banner row when rendering per-tab sub-tables (`k = k zero`, `Frequency`, etc.).
        if !tab_tags.is_empty() {
            let banner_parts: Vec<String> = tab_tags
                .iter()
                .map(|(dname, raw_k)| {
                    let dinfo = layout.dims.get(dname);
                    let llbl = if dinfo.is_some_and(|di| {
                        layout.effective_header_level(di) == HeaderLevelMode::Value
                    }) {
                        raw_k.as_str()
                    } else {
                        dinfo
                            .and_then(|di| di.levels.iter().find(|(k, _)| k == raw_k))
                            .map(|(_, l)| l.as_str())
                            .unwrap_or(raw_k.as_str())
                    };
                    if let Some(dlbl) = dinfo.and_then(|di| layout.title_text(di)) {
                        format!("{dlbl} = {llbl}")
                    } else {
                        llbl.to_string()
                    }
                })
                .collect();
            let mut tab_cell = DocxCell::from_text(banner_parts.join(", "));
            tab_cell.colspan = ncols;
            out_rows.push(DocxRow {
                cells: vec![tab_cell],
            });
        }

        // Emit column header rows for each depth in `active_col_dims`.
        for (depth, dname) in active_col_dims.iter().enumerate() {
            let Some(dinfo) = layout.dims.get(dname) else {
                continue;
            };
            let lvl_mode = layout.effective_header_level(dinfo);
            if let Some(title_txt) = layout.title_text(dinfo) {
                let mut title_cells = if has_row_stub {
                    vec![DocxCell::default()]
                } else {
                    Vec::new()
                };
                let mut i = 0usize;
                while i < col_leaves.len() {
                    let mut j = i + 1;
                    while j < col_leaves.len() && col_leaves[j][..depth] == col_leaves[i][..depth] {
                        j += 1;
                    }
                    let mut cell = DocxCell::from_text(title_txt.to_string());
                    cell.colspan = j - i;
                    title_cells.push(cell);
                    i = j;
                }
                out_rows.push(DocxRow { cells: title_cells });
            }
            if lvl_mode == HeaderLevelMode::Hide {
                continue;
            }
            let mut lvl_cells = if has_row_stub {
                vec![DocxCell::default()]
            } else {
                Vec::new()
            };
            let mut i = 0usize;
            while i < col_leaves.len() {
                let mut j = i + 1;
                while j < col_leaves.len() && col_leaves[j][..=depth] == col_leaves[i][..=depth] {
                    j += 1;
                }
                let raw_k = &col_leaves[i][depth].1;
                let disp = if lvl_mode == HeaderLevelMode::Value {
                    raw_k.clone()
                } else {
                    dinfo
                        .levels
                        .iter()
                        .find(|(k, _)| k == raw_k)
                        .map(|(_, l)| l.clone())
                        .unwrap_or_else(|| raw_k.clone())
                };
                let mut cell = DocxCell::from_text(disp);
                cell.colspan = j - i;
                lvl_cells.push(cell);
                i = j;
            }
            out_rows.push(DocxRow { cells: lvl_cells });
        }

        let format_cell_val = |v: f64, cell_tags: &BTreeMap<String, String>| -> String {
            format_collect_layout_value(layout, cell_tags, fallback_nformat, v)
        };

        type CellLookup<'a> = &'a dyn Fn(
            &[(String, String)],
            &[(String, String)],
        ) -> Option<(f64, BTreeMap<String, String>)>;

        // Emit body rows recursively over `active_row_dims`.
        #[allow(clippy::too_many_arguments)]
        fn emit_row_tree(
            layout: &CollectDocxLayout,
            row_dims: &[String],
            depth: usize,
            prefix: &mut Vec<(String, String)>,
            indent: usize,
            has_row_stub: bool,
            skip_var_free: bool,
            col_leaves: &[Vec<(String, String)>],
            ncols: usize,
            out_rows: &mut Vec<DocxRow>,
            lookup_cell: CellLookup<'_>,
            cell_matches_prefix: PrefixMatcher<'_>,
            format_cell_val: &dyn Fn(f64, &BTreeMap<String, String>) -> String,
        ) {
            let dname = &row_dims[depth];
            let Some(dinfo) = layout.dims.get(dname) else {
                return;
            };
            let lvl_mode = layout.effective_header_level(dinfo);
            let hide_header = lvl_mode == HeaderLevelMode::Hide;
            let show_value = lvl_mode == HeaderLevelMode::Value;
            let title_opt = layout.title_text(dinfo);

            // When `"var"` appears in rows alongside var-free statistics (`frequency`, `percent`,
            // `proportion`, `sumw`), emit the var-free branch first unless a parent dimension row
            // already carried those var-free cells.
            if dname == "var" && !skip_var_free {
                prefix.push(("var".to_string(), String::new()));
                if cell_matches_prefix(prefix) {
                    if depth + 1 < row_dims.len() {
                        emit_row_tree(
                            layout,
                            row_dims,
                            depth + 1,
                            prefix,
                            indent,
                            has_row_stub,
                            false,
                            col_leaves,
                            ncols,
                            out_rows,
                            lookup_cell,
                            cell_matches_prefix,
                            format_cell_val,
                        );
                    } else {
                        let mut cells = Vec::with_capacity(ncols);
                        if has_row_stub {
                            cells.push(DocxCell::default());
                        }
                        let mut any_val = false;
                        for col_tags in col_leaves {
                            if let Some((v, ctags)) = lookup_cell(prefix, col_tags) {
                                any_val = true;
                                let mut cell = DocxCell::from_text(format_cell_val(v, &ctags));
                                cell.halign = resolve_collect_cell_halign(layout, &ctags);
                                cells.push(cell);
                            } else {
                                cells.push(DocxCell::default());
                            }
                        }
                        if any_val {
                            out_rows.push(DocxRow { cells });
                        }
                    }
                }
                prefix.pop();
            }

            let levels_for_dim = effective_collect_levels(layout, dname);
            let any_level_matches = levels_for_dim.iter().any(|(rk, _)| {
                prefix.push((dname.clone(), rk.clone()));
                let ok = cell_matches_prefix(prefix);
                prefix.pop();
                ok
            });
            if !any_level_matches {
                return;
            }

            let child_indent = if let Some(title_txt) = title_opt
                && !hide_header
            {
                let mut hdr_cells = vec![DocxCell::default(); ncols];
                hdr_cells[0] = DocxCell::from_text(format!("{}{}", "  ".repeat(indent), title_txt));
                out_rows.push(DocxRow { cells: hdr_cells });
                indent + 1
            } else {
                indent
            };
            let mut emitted_first_hidden_level = false;
            for (raw_k, disp_lbl) in levels_for_dim {
                let shown_lbl = if show_value { raw_k.clone() } else { disp_lbl };
                prefix.push((dname.clone(), raw_k));
                if !cell_matches_prefix(prefix) {
                    prefix.pop();
                    continue;
                }
                // Handle variable-free stats (like `frequency`) alongside multi-var stats (`mean y`,
                // `sd x`): when the remaining row dim is `"var"` and direct var-free cells exist,
                // emit the parent row carrying those var-free cells AND still recurse into `"var"`
                // whenever var-bearing cells also exist for this prefix.
                let remaining_is_var_only =
                    depth + 1 < row_dims.len() && row_dims[depth + 1..].iter().all(|d| d == "var");
                let direct_cells_exist = if remaining_is_var_only {
                    prefix.push(("var".to_string(), String::new()));
                    let found = col_leaves
                        .iter()
                        .any(|ct| lookup_cell(prefix, ct).is_some());
                    prefix.pop();
                    found
                } else {
                    false
                };
                if depth + 1 < row_dims.len() {
                    if direct_cells_exist {
                        let mut cells = Vec::with_capacity(ncols);
                        if has_row_stub {
                            let row_stub = if hide_header {
                                if !emitted_first_hidden_level && let Some(title_txt) = title_opt {
                                    emitted_first_hidden_level = true;
                                    format!("{}{}", "  ".repeat(child_indent), title_txt)
                                } else {
                                    String::new()
                                }
                            } else {
                                format!("{}{}", "  ".repeat(child_indent), shown_lbl)
                            };
                            cells.push(DocxCell::from_text(row_stub));
                        }
                        prefix.push(("var".to_string(), String::new()));
                        let mut any_val = false;
                        for col_tags in col_leaves {
                            if let Some((v, ctags)) = lookup_cell(prefix, col_tags) {
                                any_val = true;
                                let mut cell = DocxCell::from_text(format_cell_val(v, &ctags));
                                cell.halign = resolve_collect_cell_halign(layout, &ctags);
                                cells.push(cell);
                            } else {
                                cells.push(DocxCell::default());
                            }
                        }
                        prefix.pop();
                        if any_val {
                            out_rows.push(DocxRow { cells });
                        }
                        emit_row_tree(
                            layout,
                            row_dims,
                            depth + 1,
                            prefix,
                            if hide_header {
                                child_indent
                            } else {
                                child_indent + 1
                            },
                            has_row_stub,
                            true,
                            col_leaves,
                            ncols,
                            out_rows,
                            lookup_cell,
                            cell_matches_prefix,
                            format_cell_val,
                        );
                    } else {
                        if !hide_header && has_row_stub {
                            let mut sub_cells = vec![DocxCell::default(); ncols];
                            sub_cells[0] = DocxCell::from_text(format!(
                                "{}{}",
                                "  ".repeat(child_indent),
                                shown_lbl
                            ));
                            out_rows.push(DocxRow { cells: sub_cells });
                        }
                        emit_row_tree(
                            layout,
                            row_dims,
                            depth + 1,
                            prefix,
                            if hide_header {
                                child_indent
                            } else {
                                child_indent + 1
                            },
                            has_row_stub,
                            false,
                            col_leaves,
                            ncols,
                            out_rows,
                            lookup_cell,
                            cell_matches_prefix,
                            format_cell_val,
                        );
                    }
                } else {
                    let mut cells = Vec::with_capacity(ncols);
                    if has_row_stub {
                        let row_stub = if hide_header {
                            if !emitted_first_hidden_level && let Some(title_txt) = title_opt {
                                emitted_first_hidden_level = true;
                                format!("{}{}", "  ".repeat(child_indent), title_txt)
                            } else {
                                String::new()
                            }
                        } else {
                            format!("{}{}", "  ".repeat(child_indent), shown_lbl)
                        };
                        cells.push(DocxCell::from_text(row_stub));
                    }
                    let mut any_val = false;
                    for col_tags in col_leaves {
                        if let Some((v, ctags)) = lookup_cell(prefix, col_tags) {
                            any_val = true;
                            let mut cell = DocxCell::from_text(format_cell_val(v, &ctags));
                            cell.halign = resolve_collect_cell_halign(layout, &ctags);
                            cells.push(cell);
                        } else {
                            cells.push(DocxCell::default());
                        }
                    }
                    if any_val {
                        out_rows.push(DocxRow { cells });
                    }
                }
                prefix.pop();
            }
        }

        let body_start = out_rows.len();
        if active_row_dims.is_empty() {
            let mut cells = if has_row_stub {
                vec![DocxCell::default()]
            } else {
                Vec::new()
            };
            let mut any_val = false;
            for col_tags in &col_leaves {
                if let Some((v, ctags)) = lookup_cell(&[], col_tags) {
                    any_val = true;
                    let mut cell = DocxCell::from_text(format_cell_val(v, &ctags));
                    cell.halign = resolve_collect_cell_halign(layout, &ctags);
                    cells.push(cell);
                } else {
                    cells.push(DocxCell::default());
                }
            }
            if any_val {
                out_rows.push(DocxRow { cells });
            }
        } else {
            let mut pfx = Vec::new();
            emit_row_tree(
                layout,
                &active_row_dims,
                0,
                &mut pfx,
                0,
                has_row_stub,
                false,
                &col_leaves,
                ncols,
                &mut out_rows,
                &lookup_cell,
                &cell_matches_in_tab,
                &format_cell_val,
            );
        }

        if out_rows.len() == body_start {
            continue;
        }

        if let Some(ref title) = layout.title {
            let mut tcell = DocxCell::from_text(title.clone());
            tcell.colspan = ncols;
            out_rows.insert(0, DocxRow { cells: vec![tcell] });
        }
        if !layout.notes.is_empty() {
            let mut ncell = DocxCell {
                colspan: ncols,
                ..Default::default()
            };
            for (idx, note) in layout.notes.iter().enumerate() {
                let mut run = DocxRun::plain_text(note.clone());
                if idx + 1 < layout.notes.len()
                    && let DocxRun::Text {
                        linebreaks_after, ..
                    } = &mut run
                {
                    *linebreaks_after = 1;
                }
                ncell.runs.push(run);
            }
            out_rows.push(DocxRow { cells: vec![ncell] });
        }

        all_tables.push((ncols, out_rows));
    }

    if all_tables.is_empty() {
        Err(no_items())
    } else {
        Ok(all_tables)
    }
}

// =============================================================================================
// Subcommands: save, append
// =============================================================================================

fn ensure_docx_ext(raw: &str) -> Result<String, SessionError> {
    if raw.is_empty() || raw.ends_with('/') || raw.ends_with('\\') {
        return Err(SessionError::runtime(
            198,
            format!("invalid filename '{raw}'"),
        ));
    }
    if raw == "." {
        return Ok("..docx".to_string());
    }
    if raw.ends_with('.') {
        return Err(SessionError::runtime(
            198,
            format!("invalid filename '{raw}'"),
        ));
    }
    let p = Path::new(raw);
    match p.extension().and_then(|e| e.to_str()) {
        None | Some("") => Ok(format!("{raw}.docx")),
        Some(ext) if ext.eq_ignore_ascii_case("docx") => Ok(raw.to_string()),
        Some(ext) => Err(SessionError::runtime(
            198,
            format!("file extension .{ext} not allowed; expected .docx"),
        )),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum MergeSourcePolicy {
    Own,
    First,
    Last,
}

fn parse_merge_policy(raw: &str, opt_name: &str) -> Result<MergeSourcePolicy, SessionError> {
    // Stata requires exact lowercase without internal padding (`headsrc(OWN)` or `headsrc( own )` -> r(198)).
    match raw {
        "own" => Ok(MergeSourcePolicy::Own),
        "first" => Ok(MergeSourcePolicy::First),
        "last" => Ok(MergeSourcePolicy::Last),
        other => Err(SessionError::syntax(format!(
            "invalid {opt_name}({other}); expected own, first, or last"
        ))),
    }
}

fn exec_save(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let doc = require_active_doc(session)?.clone();
    let (main, opts_raw) = split_options(tail);
    let tokens = split_quoted_tokens(main.trim())?;
    if tokens.is_empty() {
        return Err(SessionError::runtime(100, "filename required"));
    }
    if tokens.len() != 1 {
        return Err(SessionError::syntax("putdocx save requires a filename"));
    }
    let raw_path = unquote_stata_string(&tokens[0])?;
    if raw_path.trim().is_empty() {
        return Err(SessionError::runtime(198, "invalid filename ''"));
    }
    let mut replace = false;
    let mut append = false;
    let mut append_pagebreak = false;
    let mut append_pgnumrestart = false;
    let mut append_headsrc = MergeSourcePolicy::First;
    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("replace", None) => replace = true,
            ("append", None) => append = true,
            ("append", Some(s)) => {
                if s.contains(',')
                    || s.bytes().any(|b| b.is_ascii_uppercase())
                    || s.contains("( ")
                    || s.contains(" )")
                {
                    return Err(SessionError::syntax(format!("invalid append({s})")));
                }
                let mut pgnumrestart = false;
                let mut seen_pb = false;
                let mut seen_hs = false;
                let mut seen_ss = false;
                let mut seen_pg = false;
                let sub_opts = parse_options(s)?;
                if sub_opts.is_empty() {
                    return Err(SessionError::syntax("invalid append()"));
                }
                for sub in sub_opts {
                    match (sub.name.as_str(), sub.arg.as_deref()) {
                        ("pagebreak", None) => {
                            if seen_pb {
                                return Err(SessionError::syntax(
                                    "option pagebreak specified more than once in append()",
                                ));
                            }
                            seen_pb = true;
                            append_pagebreak = true;
                        }
                        ("headsrc", Some(h)) => {
                            if seen_hs {
                                return Err(SessionError::syntax(
                                    "option headsrc() specified more than once in append()",
                                ));
                            }
                            seen_hs = true;
                            if h == "own" {
                                append_headsrc = MergeSourcePolicy::Own;
                            } else {
                                return Err(SessionError::syntax(format!(
                                    "invalid headsrc({h}) in save, append()"
                                )));
                            }
                        }
                        ("stylesrc", Some(st)) => {
                            if seen_ss {
                                return Err(SessionError::syntax(
                                    "option stylesrc() specified more than once in append()",
                                ));
                            }
                            seen_ss = true;
                            if st != "own" {
                                return Err(SessionError::syntax(format!(
                                    "invalid stylesrc({st}) in save, append()"
                                )));
                            }
                        }
                        ("pgnumrestart", None) => {
                            if seen_pg {
                                return Err(SessionError::syntax(
                                    "option pgnumrestart specified more than once in append()",
                                ));
                            }
                            seen_pg = true;
                            pgnumrestart = true;
                        }
                        _ => {
                            return Err(SessionError::syntax(format!(
                                "option {} not allowed in append()",
                                sub.name
                            )));
                        }
                    }
                }
                if pgnumrestart && !append_pagebreak {
                    return Err(SessionError::syntax(
                        "pgnumrestart requires pagebreak in append()",
                    ));
                }
                append_pgnumrestart = pgnumrestart;
                append = true;
            }
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }
    if replace && append {
        return Err(SessionError::runtime(
            198,
            "options replace and append may not be combined",
        ));
    }

    let with_ext = ensure_docx_ext(&raw_path)?;
    let new_bytes = doc.to_docx_bytes()?;

    if append {
        let read_path = session.resolve_read_path(&with_ext)?;
        if !session.fs_is_file(&read_path) {
            return Err(SessionError::runtime(
                601,
                format!("file {} not found", read_path.display()),
            ));
        }
        let existing = session.fs_read_bytes(&read_path).map_err(|e| {
            SessionError::runtime(601, format!("could not read {}: {e}", read_path.display()))
        })?;
        let merged = merge_docx_bytes(
            &[existing, new_bytes],
            append_pagebreak,
            append_headsrc,
            append_pgnumrestart,
        )?;
        let write_path = session.resolve_write_path(&with_ext)?;
        session
            .fs_write_bytes(&write_path, &merged, true, false)
            .map_err(|e| {
                SessionError::runtime(
                    198,
                    format!("could not write {}: {e}", write_path.display()),
                )
            })?;
    } else {
        let write_path = session.resolve_write_path(&with_ext)?;
        if !replace && session.fs_exists(&write_path) {
            return Err(SessionError::runtime(
                198,
                format!("file {} already exists", write_path.display()),
            ));
        }
        session
            .fs_write_bytes(&write_path, &new_bytes, replace, false)
            .map_err(|e| {
                SessionError::runtime(
                    198,
                    format!("could not write {}: {e}", write_path.display()),
                )
            })?;
    }

    session.data_glue_state_mut().putdocx = None;
    Ok(())
}

fn exec_append(session: &mut StataSession, tail: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(tail);
    let tokens = split_quoted_tokens(main.trim())?;
    if tokens.is_empty() {
        return Err(SessionError::runtime(100, "filenames required"));
    }
    if tokens.len() < 2 {
        return Err(SessionError::syntax(
            "putdocx append requires at least two filenames",
        ));
    }
    let mut saving: Option<(String, bool)> = None;
    let mut pagebreak = false;
    let mut pgnumrestart = false;
    let mut headsrc = MergeSourcePolicy::First;
    let mut seen_pb = false;
    let mut seen_hs = false;
    let mut seen_ss = false;
    let mut seen_pg = false;
    for opt in parse_options(opts_raw)? {
        match (opt.name.as_str(), opt.arg.as_deref()) {
            ("saving", Some(s)) => {
                let (smain, sopts) = split_options(s);
                let stoks = split_quoted_tokens(smain.trim())?;
                if stoks.len() != 1 {
                    return Err(SessionError::syntax("saving() requires a filename"));
                }
                let spath = unquote_stata_string(&stoks[0])?;
                if spath.trim().is_empty() {
                    return Err(SessionError::syntax("saving() requires a filename"));
                }
                let mut sreplace = false;
                for sopt in parse_options(sopts)? {
                    if sopt.name == "replace" && sopt.arg.is_none() {
                        sreplace = true;
                    } else {
                        return Err(SessionError::syntax(format!(
                            "option {} not allowed in saving()",
                            sopt.name
                        )));
                    }
                }
                saving = Some((spath, sreplace));
            }
            ("pagebreak", None) => {
                if seen_pb {
                    return Err(SessionError::syntax(
                        "option pagebreak specified more than once",
                    ));
                }
                seen_pb = true;
                pagebreak = true;
            }
            ("headsrc", Some(s)) => {
                if seen_hs {
                    return Err(SessionError::syntax(
                        "option headsrc() specified more than once",
                    ));
                }
                seen_hs = true;
                headsrc = parse_merge_policy(s, "headsrc")?;
            }
            ("stylesrc", Some(s)) => {
                if seen_ss {
                    return Err(SessionError::syntax(
                        "option stylesrc() specified more than once",
                    ));
                }
                seen_ss = true;
                if s != "own" {
                    return Err(SessionError::syntax(format!(
                        "invalid stylesrc({s}); expected own"
                    )));
                }
            }
            ("pgnumrestart", None) => {
                if seen_pg {
                    return Err(SessionError::syntax(
                        "option pgnumrestart specified more than once",
                    ));
                }
                seen_pg = true;
                pgnumrestart = true;
            }
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }
    if pgnumrestart && (!pagebreak || headsrc == MergeSourcePolicy::Last) {
        return Err(SessionError::syntax(
            "option pgnumrestart requires pagebreak and may not be combined with headsrc(last)",
        ));
    }

    let mut inputs = Vec::with_capacity(tokens.len());
    let mut first_with_ext = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        let raw = unquote_stata_string(tok)?;
        if raw.trim().is_empty() {
            return Err(SessionError::syntax("putdocx append: empty filename"));
        }
        let with_ext = ensure_docx_ext(&raw)?;
        if idx == 0 {
            first_with_ext = with_ext.clone();
        }
        let rpath = session.resolve_read_path(&with_ext)?;
        if !session.fs_is_file(&rpath) {
            return Err(SessionError::runtime(
                601,
                format!("file {} not found", rpath.display()),
            ));
        }
        let bytes = session.fs_read_bytes(&rpath).map_err(|e| {
            SessionError::runtime(601, format!("could not read {}: {e}", rpath.display()))
        })?;
        inputs.push(bytes);
    }

    let (dest_raw, replace) = match saving {
        Some((p, r)) => (ensure_docx_ext(&p)?, r),
        None => (first_with_ext, true),
    };
    let dest_path = session.resolve_write_path(&dest_raw)?;
    if !replace && session.fs_exists(&dest_path) {
        return Err(SessionError::runtime(
            198,
            format!("file {} already exists", dest_path.display()),
        ));
    }

    let merged = merge_docx_bytes(&inputs, pagebreak, headsrc, pgnumrestart)?;
    session
        .fs_write_bytes(&dest_path, &merged, replace, false)
        .map_err(|e| {
            SessionError::runtime(198, format!("could not write {}: {e}", dest_path.display()))
        })?;
    Ok(())
}

// =============================================================================================
// Helpers: expression evaluation, formatting, image reading, parsing
// =============================================================================================

fn eval_scalar_or_row0(session: &StataSession, src: &str) -> Result<StataValue, SessionError> {
    let expr = parse_expr(src)?;
    let row = (session.dataset().n_obs() > 0).then_some(0);
    eval_expr(&expr, session, row)
}

fn eval_cell_index(_session: &StataSession, src: &str) -> Result<usize, SessionError> {
    let t = src.trim();
    if t.is_empty() {
        return Err(SessionError::runtime(198, "invalid cell index"));
    }
    if let Ok(v) = t.parse::<f64>()
        && v.is_finite()
        && (1.0..=1_000_000.0).contains(&v)
    {
        return Ok(v.trunc() as usize);
    }
    Err(SessionError::runtime(
        198,
        format!("invalid cell index '{t}'"),
    ))
}

fn eval_positive_int(session: &StataSession, src: &str) -> Result<usize, SessionError> {
    let val = eval_scalar_or_row0(session, src.trim())?;
    let StataValue::Numeric(StataNum::Finite(v)) = val else {
        return Err(SessionError::runtime(
            198,
            format!("invalid integer '{}'", src.trim()),
        ));
    };
    if v < 1.0 || (v - v.round()).abs() > 1e-9 || v > 1_000_000.0 {
        return Err(SessionError::runtime(
            198,
            format!("invalid positive integer '{}'", src.trim()),
        ));
    }
    Ok(v.round() as usize)
}

fn format_putdocx_num(num: StataNum, fmt: &str, pad: bool) -> Option<String> {
    if !pad || fmt.trim_start().starts_with("%-") {
        format_display(num, fmt)
    } else {
        format_display_padded(num, fmt)
    }
}

fn format_putdocx_value(
    val: &StataValue,
    nformat: Option<&str>,
    default_num_fmt: &str,
    pad_nformat: bool,
    coerce_str_to_missing_on_nformat: bool,
) -> Result<String, SessionError> {
    match val {
        StataValue::Str(s) => {
            format_putdocx_str(s, nformat, pad_nformat, coerce_str_to_missing_on_nformat)
        }
        StataValue::StrBytes(b) => {
            let s = String::from_utf8_lossy(b);
            format_putdocx_str(&s, nformat, pad_nformat, coerce_str_to_missing_on_nformat)
        }
        StataValue::StrL(v) => {
            let s = String::from_utf8_lossy(v.as_bytes());
            format_putdocx_str(&s, nformat, pad_nformat, coerce_str_to_missing_on_nformat)
        }
        StataValue::Numeric(n) => {
            if let Some(nf) = nformat {
                format_putdocx_num(*n, nf, pad_nformat)
                    .ok_or_else(|| SessionError::runtime(198, format!("invalid %fmt '{nf}'")))
            } else {
                match n {
                    StataNum::Missing(m) => Ok(m.to_string()),
                    StataNum::Finite(_) => Ok(format_display(*n, default_num_fmt)
                        .map(|s| s.trim().to_string())
                        .unwrap_or_default()),
                }
            }
        }
    }
}

fn format_putdocx_str(
    s: &str,
    nformat: Option<&str>,
    pad_nformat: bool,
    coerce_to_missing: bool,
) -> Result<String, SessionError> {
    let Some(nf) = nformat else {
        return Ok(s.to_string());
    };
    if let Ok(v) = s.trim().parse::<f64>()
        && v.is_finite()
    {
        return format_putdocx_num(StataNum::Finite(v), nf, pad_nformat)
            .ok_or_else(|| SessionError::runtime(198, format!("invalid %fmt '{nf}'")));
    }
    if coerce_to_missing {
        return format_putdocx_num(StataNum::Missing(StataMissing::Dot), nf, pad_nformat)
            .ok_or_else(|| SessionError::runtime(198, format!("invalid %fmt '{nf}'")));
    }
    Ok(s.to_string())
}

fn read_image_file(
    session: &StataSession,
    raw_path: &str,
) -> Result<(String, Vec<u8>, u64, u64), SessionError> {
    let path = session.resolve_read_path(raw_path)?;
    if !session.fs_is_file(&path) {
        return Err(SessionError::runtime(
            601,
            format!("file {} not found", path.display()),
        ));
    }
    let bytes = session.fs_read_bytes(&path).map_err(|e| {
        SessionError::runtime(601, format!("file {} not found: {e}", path.display()))
    })?;
    let (detected_ext, dims_opt) = probe_image_format_and_emu(&bytes).ok_or_else(|| {
        SessionError::runtime(
            198,
            format!("file {} is not a supported image", path.display()),
        )
    })?;
    let (w_emu, h_emu) = dims_opt.unwrap_or((3_657_600, 2_743_200));
    Ok((detected_ext.to_string(), bytes, w_emu, h_emu))
}

fn probe_image_format_and_emu(bytes: &[u8]) -> Option<(&'static str, Option<(u64, u64)>)> {
    // PNG
    if bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" {
        let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]) as u64;
        let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]) as u64;
        let dims = (w > 0 && h > 0).then_some((w * 9525, h * 9525));
        return Some(("png", dims));
    }
    // JPEG (normalized to `.jpeg` matching Stata 19.5)
    if bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        let dims = probe_jpeg_emu(bytes);
        return Some(("jpeg", dims));
    }
    // GIF
    if bytes.len() >= 10 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        let w = u16::from_le_bytes([bytes[6], bytes[7]]) as u64;
        let h = u16::from_le_bytes([bytes[8], bytes[9]]) as u64;
        let dims = (w > 0 && h > 0).then_some((w * 9525, h * 9525));
        return Some(("gif", dims));
    }
    // BMP
    if bytes.len() >= 26 && &bytes[..2] == b"BM" {
        let w =
            i32::from_le_bytes([bytes[18], bytes[19], bytes[20], bytes[21]]).unsigned_abs() as u64;
        let h =
            i32::from_le_bytes([bytes[22], bytes[23], bytes[24], bytes[25]]).unsigned_abs() as u64;
        let dims = (w > 0 && h > 0).then_some((w * 9525, h * 9525));
        return Some(("bmp", dims));
    }
    // TIFF
    if bytes.len() >= 4 && (&bytes[..4] == b"II\x2A\x00" || &bytes[..4] == b"MM\x00\x2A") {
        return Some(("tiff", None));
    }
    // EMF
    if bytes.len() >= 44 && &bytes[40..44] == b" EMF" {
        return Some(("emf", None));
    }
    // WMF
    if bytes.len() >= 4
        && (&bytes[..4] == b"\xD7\xCD\xC6\x9A" || &bytes[..4] == b"\x01\x00\x09\x00")
    {
        return Some(("wmf", None));
    }
    // SVG
    let head = std::str::from_utf8(&bytes[..bytes.len().min(512)]).ok()?;
    let trimmed = head.trim_start();
    if trimmed.starts_with("<svg") || (trimmed.starts_with("<?xml") && trimmed.contains("<svg")) {
        return Some(("svg", None));
    }
    None
}

fn probe_jpeg_emu(bytes: &[u8]) -> Option<(u64, u64)> {
    let mut i = 2usize;
    while i + 4 <= bytes.len() {
        if bytes[i] != 0xFF {
            i += 1;
            continue;
        }
        while i < bytes.len() && bytes[i] == 0xFF {
            i += 1;
        }
        if i >= bytes.len() {
            break;
        }
        let marker = bytes[i];
        i += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        if matches!(marker, 0x01 | 0xD0..=0xD8) {
            continue;
        }
        if i + 2 > bytes.len() {
            break;
        }
        let seg_len = u16::from_be_bytes([bytes[i], bytes[i + 1]]) as usize;
        if seg_len < 2 || i + seg_len > bytes.len() {
            break;
        }
        if matches!(
            marker,
            0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF
        ) && seg_len >= 7
        {
            let h = u16::from_be_bytes([bytes[i + 3], bytes[i + 4]]) as u64;
            let w = u16::from_be_bytes([bytes[i + 5], bytes[i + 6]]) as u64;
            if w > 0 && h > 0 {
                return Some((w * 9525, h * 9525));
            }
        }
        i += seg_len;
    }
    None
}

fn resolve_image_emu(
    w_opt: Option<u64>,
    h_opt: Option<u64>,
    def_w: u64,
    def_h: u64,
    max_width_emu: u64,
    fill_cell_when_unspecified: bool,
    cap_explicit_width: bool,
) -> (u64, u64) {
    match (w_opt, h_opt) {
        (Some(w), Some(h)) => {
            let cw = if cap_explicit_width {
                w.min(max_width_emu)
            } else {
                w
            };
            (cw, h)
        }
        (Some(w), None) => {
            let cw = if cap_explicit_width {
                w.min(max_width_emu)
            } else {
                w
            };
            let h = ((cw as f64) * (def_h as f64) / (def_w.max(1) as f64)).round() as u64;
            (cw, h.max(9525))
        }
        (None, Some(h)) => {
            let raw_w = ((h as f64) * (def_w as f64) / (def_h.max(1) as f64)).round() as u64;
            if raw_w > max_width_emu {
                let scaled_h = ((max_width_emu as f64) * (def_h as f64) / (def_w.max(1) as f64))
                    .round() as u64;
                (max_width_emu, scaled_h.max(9525))
            } else {
                (raw_w.max(9525), h)
            }
        }
        (None, None) => {
            if fill_cell_when_unspecified || def_w > max_width_emu {
                let scaled_h = ((max_width_emu as f64) * (def_h as f64) / (def_w.max(1) as f64))
                    .round() as u64;
                (max_width_emu, scaled_h.max(9525))
            } else {
                (def_w, def_h)
            }
        }
    }
}

fn parse_length_emu_with_zero(raw: &str, allow_zero: bool) -> Result<u64, SessionError> {
    let s = unquote_or_trim(raw)?;
    if let Some(n) = s.strip_suffix("cm") {
        let val: f64 = n
            .trim()
            .parse()
            .map_err(|_| SessionError::syntax(format!("invalid length '{raw}'")))?;
        let ok = if allow_zero { val >= 0.0 } else { val > 0.0 };
        if !(ok && val.is_finite()) {
            return Err(SessionError::syntax(format!("invalid length '{raw}'")));
        }
        // Black-box Stata 19.5: converts `cm` to integer twips by truncation (`floor(cm / 2.54 * 1440) * 635`),
        // matching 2.54cm -> 914400, 3cm -> 1079500, 5cm -> 1799590.
        return Ok((((val / 2.54) * 1440.0 + 1e-9).floor() as u64) * 635);
    }
    let (num_s, mult) = if let Some(n) = s.strip_suffix("in") {
        (n, 914_400.0)
    } else if let Some(n) = s.strip_suffix("pt") {
        (n, 12_700.0)
    } else if let Some(n) = s.strip_suffix("twip") {
        (n, 635.0)
    } else {
        (s.as_str(), 914_400.0)
    };
    let val: f64 = num_s
        .trim()
        .parse()
        .map_err(|_| SessionError::syntax(format!("invalid length '{raw}'")))?;
    let ok = if allow_zero { val >= 0.0 } else { val > 0.0 };
    if !(ok && val.is_finite()) {
        return Err(SessionError::syntax(format!("invalid length '{raw}'")));
    }
    Ok((val * mult).round() as u64)
}

fn parse_length_emu(raw: &str) -> Result<u64, SessionError> {
    parse_length_emu_with_zero(raw, false)
}

fn parse_nonneg_length_emu(raw: &str) -> Result<u64, SessionError> {
    parse_length_emu_with_zero(raw, true)
}

fn has_whitespace_only_paren_opt(opts_raw: &str, opt_name: &str) -> bool {
    let bytes = opts_raw.as_bytes();
    let target = opt_name.as_bytes();
    let mut i = 0usize;
    let mut in_quotes = false;
    let mut depth = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            in_quotes = !in_quotes;
            i += 1;
            continue;
        }
        if !in_quotes {
            if bytes[i] == b'(' {
                depth += 1;
                i += 1;
                continue;
            }
            if bytes[i] == b')' {
                depth = depth.saturating_sub(1);
                i += 1;
                continue;
            }
            if depth == 0 && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
                let end = i + target.len();
                if end <= bytes.len() && bytes[i..end].eq_ignore_ascii_case(target) {
                    let mut j = end;
                    while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j < bytes.len() && bytes[j] == b'(' {
                        let start_inner = j + 1;
                        let mut k = start_inner;
                        while k < bytes.len() && bytes[k].is_ascii_whitespace() {
                            k += 1;
                        }
                        if k < bytes.len() && bytes[k] == b')' && k > start_inner {
                            return true;
                        }
                    }
                }
            }
        }
        i += 1;
    }
    false
}

fn validate_para_indent_opt(arg: &str) -> Result<(), SessionError> {
    if arg.is_empty() {
        return Ok(());
    }
    let parts = split_comma_args(arg);
    if parts.len() != 2 {
        return Err(SessionError::syntax(format!("invalid indent({arg})")));
    }
    let kind = unquote_or_trim(&parts[0])?;
    if !matches!(
        kind.as_str(),
        "left" | "right" | "firstline" | "hanging" | "para"
    ) {
        return Err(SessionError::syntax(format!("invalid indent({arg})")));
    }
    parse_nonneg_length_emu(&parts[1])?;
    Ok(())
}

fn validate_para_spacing_opt(arg: &str) -> Result<(), SessionError> {
    if arg.is_empty() {
        return Ok(());
    }
    let parts = split_comma_args(arg);
    if parts.len() != 2 {
        return Err(SessionError::syntax(format!("invalid spacing({arg})")));
    }
    let kind = unquote_or_trim(&parts[0])?;
    if !matches!(kind.as_str(), "before" | "after" | "line") {
        return Err(SessionError::syntax(format!("invalid spacing({arg})")));
    }
    parse_nonneg_length_emu(&parts[1])?;
    Ok(())
}

fn validate_cellmargin_opt(arg: &str) -> Result<(), SessionError> {
    if arg.is_empty() {
        return Ok(());
    }
    let parts = split_comma_args(arg);
    if parts.len() != 2 {
        return Err(SessionError::syntax(format!("invalid cellmargin({arg})")));
    }
    let side = unquote_or_trim(&parts[0])?;
    if !matches!(side.as_str(), "top" | "bottom" | "left" | "right" | "all") {
        return Err(SessionError::syntax(format!("invalid cellmargin({arg})")));
    }
    parse_nonneg_length_emu(&parts[1])?;
    Ok(())
}

fn validate_row_height_opt(arg: &str) -> Result<(), SessionError> {
    if arg.is_empty() {
        return Ok(());
    }
    let parts = split_comma_args(arg);
    if parts.is_empty() || parts.len() > 2 {
        return Err(SessionError::syntax(format!("invalid height({arg})")));
    }
    parse_nonneg_length_emu(&parts[0])?;
    if let Some(rule) = parts.get(1) {
        let r = unquote_or_trim(rule)?;
        if !r.is_empty() && !matches!(r.as_str(), "exact" | "atleast") {
            return Err(SessionError::syntax(format!("invalid height({arg})")));
        }
    }
    Ok(())
}

fn parse_image_length_emu(raw: &str) -> Result<Option<u64>, SessionError> {
    let s = unquote_or_trim(raw)?;
    let num_s = s
        .strip_suffix("cm")
        .or_else(|| s.strip_suffix("in"))
        .or_else(|| s.strip_suffix("pt"))
        .or_else(|| s.strip_suffix("twip"))
        .unwrap_or(s.as_str());
    if let Ok(val) = num_s.trim().parse::<f64>()
        && val == 0.0
    {
        return Ok(None);
    }
    parse_length_emu(raw).map(Some)
}

fn validate_table_width_opt(session: &StataSession, raw: &str) -> Result<(), SessionError> {
    let s = unquote_or_trim(raw)?;
    let t = s.trim();
    if t.is_empty() {
        return Err(SessionError::syntax(format!("invalid width({raw})")));
    }
    if let Some(pct_s) = t.strip_suffix('%') {
        let pct: f64 = pct_s
            .trim()
            .parse()
            .map_err(|_| SessionError::syntax(format!("invalid width({raw})")))?;
        if !(pct > 0.0 && pct <= 100.0 && pct.is_finite()) {
            return Err(SessionError::syntax(format!("invalid width({raw})")));
        }
        return Ok(());
    }
    if parse_length_emu(t).is_ok() {
        return Ok(());
    }
    // Stata also allows `width(matname [, % | in | pt | cm | twip])` referencing an existing matrix.
    let parts = split_comma_args(t);
    let mat_name = parts.first().map(|p| p.trim()).unwrap_or("");
    if !mat_name.is_empty() && session.matrix(mat_name).is_some() {
        return Ok(());
    }
    Err(SessionError::syntax(format!("invalid width({raw})")))
}

fn normalize_halign(raw: &str) -> Result<String, SessionError> {
    let s = unquote_or_trim(raw)?.to_ascii_lowercase();
    match s.as_str() {
        "left" => Ok("left".to_string()),
        "center" => Ok("center".to_string()),
        "right" => Ok("right".to_string()),
        "both" | "justify" | "justified" => Ok("both".to_string()),
        "distribute" => Ok("distribute".to_string()),
        _ => Err(SessionError::syntax(format!("invalid halign({raw})"))),
    }
}

/// Parse a Stata `putdocx` color specification:
/// - Exact lowercase CSS3/X11 named colors (140 names, American spelling `gray`, no `grey`, no uppercase)
/// - 6-digit hex `RRGGBB` without `#`
/// - `"R G B"` or `R G B` with three `0..=255` integer components.
fn parse_color_hex(raw: &str) -> Option<String> {
    let s_owned = unquote_or_trim(raw).ok()?;
    let s = s_owned.trim();
    if s.is_empty() {
        return None;
    }
    let named: Option<&'static str> = match s {
        "aliceblue" => Some("F0F8FF"),
        "antiquewhite" => Some("FAEBD7"),
        "aqua" => Some("00FFFF"),
        "aquamarine" => Some("7FFFD4"),
        "azure" => Some("F0FFFF"),
        "beige" => Some("F5F5DC"),
        "bisque" => Some("FFE4C4"),
        "black" => Some("000000"),
        "blanchedalmond" => Some("FFEBCD"),
        "blue" => Some("0000FF"),
        "blueviolet" => Some("8A2BE2"),
        "brown" => Some("A52A2A"),
        "burlywood" => Some("DEB887"),
        "cadetblue" => Some("5F9EA0"),
        "chartreuse" => Some("7FFF00"),
        "chocolate" => Some("D2691E"),
        "coral" => Some("FF7F50"),
        "cornflowerblue" => Some("6495ED"),
        "cornsilk" => Some("FFF8DC"),
        "crimson" => Some("DC143C"),
        "cyan" => Some("00FFFF"),
        "darkblue" => Some("00008B"),
        "darkcyan" => Some("008B8B"),
        "darkgoldenrod" => Some("B8860B"),
        "darkgray" => Some("A9A9A9"),
        "darkgreen" => Some("006400"),
        "darkkhaki" => Some("BDB76B"),
        "darkmagenta" => Some("8B008B"),
        "darkolivegreen" => Some("556B2F"),
        "darkorange" => Some("FF8C00"),
        "darkorchid" => Some("9932CC"),
        "darkred" => Some("8B0000"),
        "darksalmon" => Some("E9967A"),
        "darkseagreen" => Some("8FBC8F"),
        "darkslateblue" => Some("483D8B"),
        "darkslategray" => Some("2F4F4F"),
        "darkturquoise" => Some("00CED1"),
        "darkviolet" => Some("9400D3"),
        "deeppink" => Some("FF1493"),
        "deepskyblue" => Some("00BFFF"),
        "dimgray" => Some("696969"),
        "dodgerblue" => Some("1E90FF"),
        "firebrick" => Some("B22222"),
        "floralwhite" => Some("FFFAF0"),
        "forestgreen" => Some("228B22"),
        "fuchsia" => Some("FF00FF"),
        "gainsboro" => Some("DCDCDC"),
        "ghostwhite" => Some("F8F8FF"),
        "gold" => Some("FFD700"),
        "goldenrod" => Some("DAA520"),
        "gray" => Some("808080"),
        "green" => Some("008000"),
        "greenyellow" => Some("ADFF2F"),
        "honeydew" => Some("F0FFF0"),
        "hotpink" => Some("FF69B4"),
        "indianred" => Some("CD5C5C"),
        "indigo" => Some("4B0082"),
        "ivory" => Some("FFFFF0"),
        "khaki" => Some("F0E68C"),
        "lavender" => Some("E6E6FA"),
        "lavenderblush" => Some("FFF0F5"),
        "lawngreen" => Some("7CFC00"),
        "lemonchiffon" => Some("FFFACD"),
        "lightblue" => Some("ADD8E6"),
        "lightcoral" => Some("F08080"),
        "lightcyan" => Some("E0FFFF"),
        "lightgoldenrodyellow" => Some("FAFAD2"),
        "lightgray" => Some("D3D3D3"),
        "lightgreen" => Some("90EE90"),
        "lightpink" => Some("FFB6C1"),
        "lightsalmon" => Some("FFA07A"),
        "lightseagreen" => Some("20B2AA"),
        "lightskyblue" => Some("87CEFA"),
        "lightslategray" => Some("778899"),
        "lightsteelblue" => Some("B0C4DE"),
        "lightyellow" => Some("FFFFE0"),
        "lime" => Some("00FF00"),
        "limegreen" => Some("32CD32"),
        "linen" => Some("FAF0E6"),
        "magenta" => Some("FF00FF"),
        "maroon" => Some("800000"),
        "mediumaquamarine" => Some("66CDAA"),
        "mediumblue" => Some("0000CD"),
        "mediumorchid" => Some("BA55D3"),
        "mediumpurple" => Some("9370DB"),
        "mediumseagreen" => Some("3CB371"),
        "mediumslateblue" => Some("7B68EE"),
        "mediumspringgreen" => Some("00FA9A"),
        "mediumturquoise" => Some("48D1CC"),
        "mediumvioletred" => Some("C71585"),
        "midnightblue" => Some("191970"),
        "mintcream" => Some("F5FFFA"),
        "mistyrose" => Some("FFE4E1"),
        "moccasin" => Some("FFE4B5"),
        "navajowhite" => Some("FFDEAD"),
        "navy" => Some("000080"),
        "oldlace" => Some("FDF5E6"),
        "olive" => Some("808000"),
        "olivedrab" => Some("6B8E23"),
        "orange" => Some("FFA500"),
        "orangered" => Some("FF4500"),
        "orchid" => Some("DA70D6"),
        "palegoldenrod" => Some("EEE8AA"),
        "palegreen" => Some("98FB98"),
        "paleturquoise" => Some("AFEEEE"),
        "palevioletred" => Some("DB7093"),
        "papayawhip" => Some("FFEFD5"),
        "peachpuff" => Some("FFDAB9"),
        "peru" => Some("CD853F"),
        "pink" => Some("FFC0CB"),
        "plum" => Some("DDA0DD"),
        "powderblue" => Some("B0E0E6"),
        "purple" => Some("800080"),
        "red" => Some("FF0000"),
        "rosybrown" => Some("BC8F8F"),
        "royalblue" => Some("4169E1"),
        "saddlebrown" => Some("8B4513"),
        "salmon" => Some("FA8072"),
        "sandybrown" => Some("F4A460"),
        "seagreen" => Some("2E8B57"),
        "seashell" => Some("FFF5EE"),
        "sienna" => Some("A0522D"),
        "silver" => Some("C0C0C0"),
        "skyblue" => Some("87CEEB"),
        "slateblue" => Some("6A5ACD"),
        "slategray" => Some("708090"),
        "snow" => Some("FFFAFA"),
        "springgreen" => Some("00FF7F"),
        "steelblue" => Some("4682B4"),
        "tan" => Some("D2B48C"),
        "teal" => Some("008080"),
        "thistle" => Some("D8BFD8"),
        "tomato" => Some("FF6347"),
        "turquoise" => Some("40E0D0"),
        "violet" => Some("EE82EE"),
        "wheat" => Some("F5DEB3"),
        "white" => Some("FFFFFF"),
        "whitesmoke" => Some("F5F5F5"),
        "yellow" => Some("FFFF00"),
        "yellowgreen" => Some("9ACD32"),
        _ => None,
    };
    if let Some(h) = named {
        return Some(h.to_string());
    }
    if s.len() == 6 && s.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Some(s.to_ascii_uppercase());
    }
    let parts: Vec<&str> = s.split_whitespace().collect();
    if parts.len() == 3
        && let (Ok(r), Ok(g), Ok(b)) = (
            parts[0].parse::<u8>(),
            parts[1].parse::<u8>(),
            parts[2].parse::<u8>(),
        )
    {
        return Some(format!("{r:02X}{g:02X}{b:02X}"));
    }
    None
}

fn is_valid_text_shading_pattern(pat: &str) -> bool {
    matches!(
        pat,
        "clear"
            | "solid"
            | "nil"
            | "pct5"
            | "pct10"
            | "pct12"
            | "pct15"
            | "pct20"
            | "pct25"
            | "pct30"
            | "pct35"
            | "pct37"
            | "pct40"
            | "pct45"
            | "pct50"
            | "pct55"
            | "pct60"
            | "pct62"
            | "pct65"
            | "pct70"
            | "pct75"
            | "pct80"
            | "pct85"
            | "pct87"
            | "pct90"
            | "pct95"
            | "horz_stripe"
            | "vert_stripe"
            | "reverse_diag_stripe"
            | "diag_stripe"
            | "horz_cross"
            | "diag_cross"
            | "thin_horz_stripe"
            | "thin_vert_stripe"
            | "thin_reverse_diag_stripe"
            | "thin_diag_stripe"
            | "thin_horz_cross"
            | "thin_diag_cross"
    )
}

fn is_camel_cell_stripe_pattern(pat: &str) -> bool {
    matches!(
        pat,
        "horzStripe"
            | "vertStripe"
            | "reverseDiagStripe"
            | "diagStripe"
            | "horzCross"
            | "diagCross"
            | "thinHorzStripe"
            | "thinVertStripe"
            | "thinReverseDiagStripe"
            | "thinDiagStripe"
            | "thinHorzCross"
            | "thinDiagCross"
    )
}

fn is_valid_border_pattern(pat: &str) -> bool {
    matches!(
        pat,
        "nil"
            | "single"
            | "thick"
            | "double"
            | "dotted"
            | "dashed"
            | "dotDash"
            | "dotDotDash"
            | "triple"
            | "thinThickSmallGap"
            | "thickThinSmallGap"
            | "thinThickThinSmallGap"
            | "thinThickMediumGap"
            | "thickThinMediumGap"
            | "thinThickThinMediumGap"
            | "thinThickLargeGap"
            | "thickThinLargeGap"
            | "thinThickThinLargeGap"
            | "wave"
            | "doubleWave"
            | "dashSmallGap"
            | "dashDotStroked"
            | "threeDEmboss"
            | "threeDEngrave"
            | "outset"
            | "inset"
    )
}

fn parse_border_opt(
    arg: &str,
    allow_inside: bool,
) -> Result<Vec<(String, BorderSpec)>, SessionError> {
    if arg.trim().is_empty() {
        return Ok(Vec::new());
    }
    let parts = split_comma_args(arg);
    if parts.is_empty() || parts.len() > 4 {
        return Err(SessionError::syntax(format!("invalid border({arg})")));
    }
    let loc_raw = unquote_or_trim(parts[0].trim())?;
    let sides: Vec<&str> = match loc_raw.as_str() {
        "all" => {
            if allow_inside {
                vec!["top", "left", "bottom", "right", "insideH", "insideV"]
            } else {
                vec!["top", "left", "bottom", "right"]
            }
        }
        "top" => vec!["top"],
        "bottom" => vec!["bottom"],
        "left" | "start" => vec!["left"],
        "right" | "end" => vec!["right"],
        "insideH" if allow_inside => vec!["insideH"],
        "insideV" if allow_inside => vec!["insideV"],
        _ => {
            return Err(SessionError::syntax(format!(
                "invalid border location '{loc_raw}'"
            )));
        }
    };
    let style = if let Some(p) = parts.get(1).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let p_clean = unquote_or_trim(p)?;
        if p_clean.is_empty() {
            "single".to_string()
        } else if is_valid_border_pattern(&p_clean) {
            p_clean
        } else {
            return Err(SessionError::syntax(format!(
                "invalid border pattern '{p_clean}'"
            )));
        }
    } else {
        "single".to_string()
    };
    let color_hex =
        if let Some(third) = parts.get(2).map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let unq = unquote_or_trim(third)?;
            if unq.trim().is_empty() {
                Some("000000".to_string())
            } else {
                Some(parse_color_hex(third).ok_or_else(|| {
                    SessionError::syntax(format!("invalid border color '{third}'"))
                })?)
            }
        } else {
            Some("000000".to_string())
        };
    let sz_eighths = if let Some(fourth) = parts.get(3).map(|s| s.trim()).filter(|s| !s.is_empty())
    {
        let unq = unquote_or_trim(fourth)?;
        if unq.trim().is_empty() {
            None
        } else {
            let emu = parse_length_emu(&unq)
                .map_err(|_| SessionError::syntax(format!("invalid border width '{fourth}'")))?;
            let pts = (emu as f64) / 12_700.0;
            let eighths = (pts * 8.0 + 1e-9).floor() as u32;
            if (2..=96).contains(&eighths) {
                Some(eighths)
            } else {
                None
            }
        }
    } else {
        None
    };
    let spec = BorderSpec {
        style,
        color_hex,
        sz_eighths,
    };
    Ok(sides
        .into_iter()
        .map(|s| (s.to_string(), spec.clone()))
        .collect())
}

fn merge_border_spec(map: &mut BTreeMap<String, BorderSpec>, side: String, mut spec: BorderSpec) {
    if spec.sz_eighths.is_none()
        && let Some(prev) = map.get(&side)
    {
        spec.sz_eighths = prev.sz_eighths;
    }
    map.insert(side, spec);
}

fn apply_adjacent_cell_borders(
    tbl: &mut DocxTable,
    r: usize,
    c: usize,
    borders: &BTreeMap<String, BorderSpec>,
) {
    if let Some(spec) = borders.get("bottom")
        && r + 1 < tbl.rows.len()
        && c < tbl.rows[r + 1].cells.len()
    {
        merge_border_spec(
            &mut tbl.rows[r + 1].cells[c].borders,
            "top".to_string(),
            spec.clone(),
        );
    }
    if let Some(spec) = borders.get("top")
        && r > 0
        && c < tbl.rows[r - 1].cells.len()
    {
        merge_border_spec(
            &mut tbl.rows[r - 1].cells[c].borders,
            "bottom".to_string(),
            spec.clone(),
        );
    }
    if let Some(spec) = borders.get("right")
        && c + 1 < tbl.rows[r].cells.len()
    {
        merge_border_spec(
            &mut tbl.rows[r].cells[c + 1].borders,
            "left".to_string(),
            spec.clone(),
        );
    }
    if let Some(spec) = borders.get("left")
        && c > 0
        && c - 1 < tbl.rows[r].cells.len()
    {
        merge_border_spec(
            &mut tbl.rows[r].cells[c - 1].borders,
            "right".to_string(),
            spec.clone(),
        );
    }
}

fn apply_etable_default_borders(tbl: &mut DocxTable) {
    let nil = BorderSpec {
        style: "nil".to_string(),
        color_hex: Some("000000".to_string()),
        sz_eighths: None,
    };
    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        tbl.borders.insert(side.to_string(), nil.clone());
    }
    let nrows = tbl.rows.len();
    if nrows == 0 {
        return;
    }
    let single = BorderSpec {
        style: "single".to_string(),
        color_hex: Some("000000".to_string()),
        sz_eighths: None,
    };
    // Determine the last header row (1 if row 0 is a VCE/CI banner whose cell 0 is empty and
    // there is a second header row beneath it, else 0).
    let hdr_end = if nrows >= 2
        && tbl.rows[0].cells.first().is_some_and(|c| {
            c.runs.is_empty()
                || c.runs
                    .iter()
                    .all(|r| !matches!(r, DocxRun::Text { text, .. } if !text.trim().is_empty()))
        })
        && tbl.rows[1].cells.iter().skip(1).any(|c| {
            c.runs.iter().any(|r| {
                let DocxRun::Text { text, .. } = r else {
                    return false;
                };
                let t = text.trim();
                t.contains("conf. interval")
                    || t == "Coefficient"
                    || t == "Margin"
                    || t == "Contrast"
                    || t == "Mean"
                    || t == "Total"
                    || t == "Proportion"
                    || t == "Percent"
                    || t == "Std. err."
                    || t == "std. err."
                    || t == "Odds ratio"
                    || t == "Haz. ratio"
                    || t == "Time ratio"
                    || t == "IRR"
                    || t == "RRR"
            })
        }) {
        1
    } else {
        0
    };
    for cell in &mut tbl.rows[0].cells {
        cell.borders.insert("top".to_string(), single.clone());
    }
    for cell in &mut tbl.rows[hdr_end].cells {
        cell.borders.insert("bottom".to_string(), single.clone());
    }
    if hdr_end + 1 < nrows {
        for cell in &mut tbl.rows[hdr_end + 1].cells {
            cell.borders.insert("top".to_string(), single.clone());
        }
    }
    for row in &mut tbl.rows {
        if row.cells.len() >= 2 && row.cells[0].colspan == 1 {
            row.cells[0]
                .borders
                .insert("right".to_string(), single.clone());
            row.cells[1]
                .borders
                .insert("left".to_string(), single.clone());
        }
    }
    for cell in &mut tbl.rows[nrows - 1].cells {
        cell.borders.insert("bottom".to_string(), single.clone());
    }
}

fn write_borders_xml(
    out: &mut String,
    tag: &str,
    borders: &BTreeMap<String, BorderSpec>,
    include_shadow_false: bool,
) {
    if borders.is_empty() {
        return;
    }
    out.push_str(&format!("<w:{tag}>"));
    for side in ["top", "left", "bottom", "right", "insideH", "insideV"] {
        if let Some(spec) = borders.get(side) {
            out.push_str(&format!(r#"<w:{side} w:val="{}""#, spec.style));
            if let Some(ref col) = spec.color_hex {
                out.push_str(&format!(r#" w:color="{col}""#));
            }
            if let Some(sz) = spec.sz_eighths {
                out.push_str(&format!(r#" w:sz="{sz}""#));
            }
            if include_shadow_false {
                out.push_str(r#" w:shadow="false""#);
            }
            out.push_str("/>");
        }
    }
    out.push_str(&format!("</w:{tag}>"));
}

fn shading_err_allocates_paragraph(raw: &str) -> bool {
    let parts = split_comma_args(raw);
    if parts.len() != 3 {
        return false;
    }
    let bg_ok = parts[0].trim().is_empty() || parse_color_hex(parts[0].trim()).is_some();
    let fg_ok = parts[1].trim().is_empty()
        || unquote_or_trim(parts[1].trim()).is_ok_and(|s| s.trim().is_empty())
        || parse_color_hex(parts[1].trim()).is_some();
    if !bg_ok || !fg_ok {
        return false;
    }
    let Ok(fp) = unquote_or_trim(parts[2].trim()) else {
        return false;
    };
    is_camel_cell_stripe_pattern(&fp) || fp == "nil"
}

/// Validate `shading([bgcolor [, fgcolor [, fpattern]]])` per context and return the
/// OOXML shading spec to emit (or `None` when no `<w:shd>` element should be written).
fn parse_shading_opt(raw: &str, ctx: ShadingContext) -> Result<Option<ShadingSpec>, SessionError> {
    if raw.trim().is_empty() {
        return Ok(None);
    }
    let parts = split_comma_args(raw);
    if parts.len() > 3 {
        return Err(SessionError::syntax(format!("invalid shading({raw})")));
    }
    // Black-box Stata 19.5: `shading("")` is accepted as a no-op across text, paragraph, cell,
    // and range contexts.
    if parts.len() == 1 && unquote_or_trim(&parts[0])?.is_empty() {
        return Ok(None);
    }
    let bg_hex = if let Some(bg) = parts.first().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let bg_unq = unquote_or_trim(bg)?;
        if bg_unq.trim().is_empty() {
            None
        } else {
            Some(
                parse_color_hex(bg)
                    .ok_or_else(|| SessionError::syntax(format!("invalid shading color '{bg}'")))?,
            )
        }
    } else {
        None
    };
    let fg_hex = if let Some(fg) = parts.get(1).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let fg_unq = unquote_or_trim(fg)?;
        if fg_unq.trim().is_empty() {
            None
        } else {
            Some(parse_color_hex(fg).ok_or_else(|| {
                SessionError::syntax(format!("invalid shading pattern color '{fg}'"))
            })?)
        }
    } else {
        None
    };
    let is_cell_ctx = matches!(
        ctx,
        ShadingContext::TableCellContent | ShadingContext::TableCellFormat
    );
    let mut omit_shd = false;
    let mut val_opt: Option<String> = Some("clear".to_string());
    let mut saw_pat = false;
    if let Some(fp) = parts.get(2).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        saw_pat = true;
        let fp_clean = unquote_or_trim(fp)?;
        let fp_lower = fp_clean.to_ascii_lowercase();
        let is_stripe_ci = matches!(
            fp_lower.as_str(),
            "horzstripe"
                | "vertstripe"
                | "reversediagstripe"
                | "diagstripe"
                | "horzcross"
                | "diagcross"
                | "thinhorzstripe"
                | "thinvertstripe"
                | "thinreversediagstripe"
                | "thindiagstripe"
                | "thinhorzcross"
                | "thindiagcross"
        );
        if fp_clean.trim().is_empty() {
            val_opt = Some("clear".to_string());
        } else if is_valid_text_shading_pattern(&fp_lower) {
            val_opt = Some(fp_lower);
        } else if is_cell_ctx && is_stripe_ci {
            // Black-box Stata 19.5: cell contexts accept the 12 stripe/cross names (case-insensitively);
            // content-assign omits `<w:shd>` on the run, while format-only/range emits `<w:shd>`
            // with `w:color` and `w:fill` and no `w:val`.
            if ctx == ShadingContext::TableCellContent {
                omit_shd = true;
            } else {
                val_opt = None;
            }
        } else {
            return Err(SessionError::syntax(format!(
                "invalid shading fill pattern '{fp_clean}'"
            )));
        }
    }
    if omit_shd || (bg_hex.is_none() && fg_hex.is_none() && !saw_pat) {
        return Ok(None);
    }
    Ok(Some(ShadingSpec {
        fill_hex: bg_hex,
        fg_hex,
        val: val_opt,
    }))
}

fn write_shd_xml(out: &mut String, sh: &ShadingSpec) {
    out.push_str("<w:shd");
    if let Some(ref val) = sh.val {
        out.push_str(&format!(r#" w:val="{val}""#));
    }
    let fg = sh.fg_hex.as_deref().unwrap_or("000000");
    out.push_str(&format!(r#" w:color="{fg}""#));
    if let Some(ref fill) = sh.fill_hex {
        out.push_str(&format!(r#" w:fill="{fill}""#));
    }
    out.push_str("/>");
}

fn unquote_or_trim(s: &str) -> Result<String, SessionError> {
    let trimmed = s.trim();
    if (trimmed.starts_with('"') && trimmed.ends_with('"') && trimmed.len() >= 2)
        || (trimmed.starts_with("`\"") && trimmed.ends_with("\"'") && trimmed.len() >= 4)
    {
        unquote_stata_string(trimmed)
    } else {
        Ok(trimmed.to_string())
    }
}

fn extract_leading_paren(s: &str) -> Option<(&str, &str)> {
    let s = s.trim_start();
    if !s.starts_with('(') {
        return None;
    }
    let bytes = s.as_bytes();
    let mut depth = 0usize;
    let mut in_quotes = false;
    let mut compound = 0usize;
    let mut i = 0usize;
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
            if bytes[i] == b'(' {
                depth += 1;
            } else if bytes[i] == b')' {
                depth -= 1;
                if depth == 0 {
                    return Some((&s[1..i], &s[i + 1..]));
                }
            }
        }
        i += 1;
    }
    None
}

fn extract_single_paren_expr(s: &str) -> Option<&str> {
    let (inner, rest) = extract_leading_paren(s)?;
    if rest.trim().is_empty() {
        Some(inner)
    } else {
        None
    }
}

fn strip_keyword_call<'a>(s: &'a str, kw: &str) -> Option<&'a str> {
    let rest = s.strip_prefix(kw)?;
    let trimmed = rest.trim_start();
    trimmed.starts_with('(').then_some(trimmed)
}

fn split_comma_args(s: &str) -> Vec<String> {
    let bytes = s.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut in_quotes = false;
    let mut compound = 0usize;
    let mut i = 0usize;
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
            match bytes[i] {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b',' if depth == 0 => {
                    out.push(s[start..i].trim().to_string());
                    start = i + 1;
                }
                _ => {}
            }
        }
        i += 1;
    }
    if start < s.len() || !out.is_empty() {
        out.push(s[start..].trim().to_string());
    }
    out
}

// =============================================================================================
// OOXML Serialization
// =============================================================================================

fn xml_escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '\0' => {}
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn xml_escape_attr(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\0' => {}
            c if c.is_control() && !matches!(c, '\t' | '\n' | '\r') => {}
            c => out.push(c),
        }
    }
    out
}

fn media_content_type(ext: &str) -> &'static str {
    match ext {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "bmp" => "image/bmp",
        "tif" | "tiff" => "image/tiff",
        "emf" => "image/x-emf",
        "wmf" => "image/x-wmf",
        "svg" => "image/svg+xml",
        _ => "application/octet-stream",
    }
}

fn page_dimensions_twips(pagesize: &str, landscape: bool) -> (u32, u32) {
    let (w, h) = match pagesize {
        "legal" => (12240, 20160),
        "a3" => (16839, 23814),
        "a4" => (11907, 16839),
        "b4jis" => (14572, 20639),
        _ => (12240, 15840),
    };
    if landscape { (h, w) } else { (w, h) }
}

struct RelRegistry {
    next_id: usize,
    entries: Vec<(String, String, String, bool)>,
    media_rids: BTreeMap<usize, String>,
    next_docpr_id: usize,
}

impl RelRegistry {
    fn new() -> Self {
        Self {
            next_id: 1,
            entries: Vec::new(),
            media_rids: BTreeMap::new(),
            next_docpr_id: 1,
        }
    }

    fn add(&mut self, rel_type: &str, target: &str, external: bool) -> String {
        let rid = format!("rId{}", self.next_id);
        self.next_id += 1;
        self.entries.push((
            rid.clone(),
            rel_type.to_string(),
            target.to_string(),
            external,
        ));
        rid
    }

    fn media_rid(&mut self, media_id: usize, ext: &str) -> String {
        if let Some(existing) = self.media_rids.get(&media_id) {
            return existing.clone();
        }
        let target = format!("media/image{}.{ext}", media_id + 1);
        let rid = self.add(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
            &target,
            false,
        );
        self.media_rids.insert(media_id, rid.clone());
        rid
    }

    fn next_docpr(&mut self) -> usize {
        let id = self.next_docpr_id;
        self.next_docpr_id += 1;
        id
    }

    fn to_xml(&self) -> String {
        let mut out = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">"#,
        );
        for (rid, rtype, target, external) in &self.entries {
            out.push_str(&format!(
                r#"<Relationship Id="{}" Type="{}" Target="{}""#,
                xml_escape_attr(rid),
                xml_escape_attr(rtype),
                xml_escape_attr(target)
            ));
            if *external {
                out.push_str(r#" TargetMode="External""#);
            }
            out.push_str("/>");
        }
        out.push_str("</Relationships>");
        out
    }
}

impl PutDocxDocument {
    fn write_sect_pr(
        &self,
        out: &mut String,
        sec: &SectionProps,
        header_rids: &BTreeMap<String, String>,
        footer_rids: &BTreeMap<String, String>,
    ) {
        let (w, h) = page_dimensions_twips(&sec.pagesize, sec.landscape);
        out.push_str("<w:sectPr>");
        if let Some(ref hname) = sec.header
            && let Some(rid) = header_rids.get(hname)
        {
            out.push_str(&format!(
                r#"<w:headerReference w:type="default" r:id="{rid}"/>"#
            ));
        }
        if let Some(ref fname) = sec.footer
            && let Some(rid) = footer_rids.get(fname)
        {
            out.push_str(&format!(
                r#"<w:footerReference w:type="default" r:id="{rid}"/>"#
            ));
        }
        if sec.landscape {
            out.push_str(&format!(
                r#"<w:pgSz w:w="{w}" w:h="{h}" w:orient="landscape"/>"#
            ));
        } else {
            out.push_str(&format!(r#"<w:pgSz w:w="{w}" w:h="{h}"/>"#));
        }
        out.push_str(&format!(
            r#"<w:pgMar w:top="{}" w:right="{}" w:bottom="{}" w:left="{}" w:header="720" w:footer="720" w:gutter="0"/>"#,
            sec.margin_top_twips,
            sec.margin_right_twips,
            sec.margin_bottom_twips,
            sec.margin_left_twips
        ));
        if let Some(ref fmt) = sec.pagenum_fmt {
            out.push_str(&format!(r#"<w:pgNumType w:fmt="{fmt}""#));
            if let Some(st) = sec.pagenum_start {
                out.push_str(&format!(r#" w:start="{st}""#));
            }
            out.push_str("/>");
        }
        out.push_str("</w:sectPr>");
    }

    fn to_docx_bytes(&self) -> Result<Vec<u8>, SessionError> {
        let mut rels = RelRegistry::new();
        rels.add(
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
            "styles.xml",
            false,
        );

        let mut used_media: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
        let mut header_rids: BTreeMap<String, String> = BTreeMap::new();
        let mut header_parts: Vec<(String, String, Option<String>)> = Vec::new();
        for (name, blocks) in &self.headers {
            let safe = sanitize_part_name(name);
            let filename = format!("header-{safe}.xml");
            let rid = rels.add(
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/header",
                &filename,
                false,
            );
            header_rids.insert(name.clone(), rid);
            let mut hrels = RelRegistry::new();
            let mut xml = String::from(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:hdr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            );
            for blk in blocks {
                match blk {
                    HeaderFooterBlock::Paragraph(p) => {
                        self.write_paragraph(&mut xml, p, &mut hrels)
                    }
                    HeaderFooterBlock::Table(tid) => {
                        if let Some(tbl) = self.table_store.get(*tid) {
                            self.write_table(&mut xml, tbl, &mut hrels, 0);
                            xml.push_str("<w:p/>");
                        }
                    }
                }
            }
            xml.push_str("</w:hdr>");
            used_media.extend(hrels.media_rids.keys().copied());
            let hrels_xml = (!hrels.entries.is_empty()).then(|| hrels.to_xml());
            header_parts.push((filename, xml, hrels_xml));
        }

        let mut footer_rids: BTreeMap<String, String> = BTreeMap::new();
        let mut footer_parts: Vec<(String, String, Option<String>)> = Vec::new();
        for (name, blocks) in &self.footers {
            let safe = sanitize_part_name(name);
            let filename = format!("footer-{safe}.xml");
            let rid = rels.add(
                "http://schemas.openxmlformats.org/officeDocument/2006/relationships/footer",
                &filename,
                false,
            );
            footer_rids.insert(name.clone(), rid);
            let mut frels = RelRegistry::new();
            let mut xml = String::from(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:ftr xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture">"#,
            );
            for blk in blocks {
                match blk {
                    HeaderFooterBlock::Paragraph(p) => {
                        self.write_paragraph(&mut xml, p, &mut frels)
                    }
                    HeaderFooterBlock::Table(tid) => {
                        if let Some(tbl) = self.table_store.get(*tid) {
                            self.write_table(&mut xml, tbl, &mut frels, 0);
                            xml.push_str("<w:p/>");
                        }
                    }
                }
            }
            xml.push_str("</w:ftr>");
            used_media.extend(frels.media_rids.keys().copied());
            let frels_xml = (!frels.entries.is_empty()).then(|| frels.to_xml());
            footer_parts.push((filename, xml, frels_xml));
        }

        let mut body = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" xmlns:wp="http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing" xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:pic="http://schemas.openxmlformats.org/drawingml/2006/picture"><w:body>"#,
        );
        for block in &self.blocks {
            match block {
                DocxBlockItem::Paragraph(p) => self.write_paragraph(&mut body, p, &mut rels),
                DocxBlockItem::Table(tid) => {
                    if let Some(tbl) = self.table_store.get(*tid) {
                        self.write_table(&mut body, tbl, &mut rels, 0);
                        body.push_str("<w:p/>");
                    }
                }
                DocxBlockItem::PageBreak => {
                    body.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
                }
                DocxBlockItem::SectionBreak(sec_idx) => {
                    body.push_str("<w:p><w:pPr>");
                    if let Some(sec) = self.sections.get(*sec_idx) {
                        self.write_sect_pr(&mut body, sec, &header_rids, &footer_rids);
                    }
                    body.push_str("</w:pPr></w:p>");
                }
            }
        }
        if let Some(last_sec) = self.sections.last() {
            self.write_sect_pr(&mut body, last_sec, &header_rids, &footer_rids);
        }
        body.push_str("</w:body></w:document>");
        used_media.extend(rels.media_rids.keys().copied());

        let mut media_exts: Vec<String> = self
            .media
            .iter()
            .enumerate()
            .filter(|(idx, _)| used_media.contains(idx))
            .map(|(_, m)| m.ext.clone())
            .collect();
        media_exts.sort();
        media_exts.dedup();
        let mut ct = String::from(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#,
        );
        for ext in &media_exts {
            ct.push_str(&format!(
                r#"<Default Extension="{}" ContentType="{}"/>"#,
                xml_escape_attr(ext),
                media_content_type(ext)
            ));
        }
        ct.push_str(
            r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
        );
        for (filename, _, _) in &header_parts {
            ct.push_str(&format!(
                r#"<Override PartName="/word/{}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"/>"#,
                xml_escape_attr(filename)
            ));
        }
        for (filename, _, _) in &footer_parts {
            ct.push_str(&format!(
                r#"<Override PartName="/word/{}" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"/>"#,
                xml_escape_attr(filename)
            ));
        }
        ct.push_str("</Types>");

        let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
        let styles_xml = minimal_styles_xml();
        let doc_rels_xml = rels.to_xml();

        let mut buf = Cursor::new(Vec::new());
        {
            let mut zw = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            let write_part = |zw: &mut zip::ZipWriter<&mut Cursor<Vec<u8>>>,
                              name: &str,
                              data: &[u8]|
             -> Result<(), SessionError> {
                zw.start_file(name, opts)
                    .map_err(|e| SessionError::runtime(603, format!("docx zip error: {e}")))?;
                zw.write_all(data)
                    .map_err(|e| SessionError::runtime(603, format!("docx zip write error: {e}")))
            };

            write_part(&mut zw, "[Content_Types].xml", ct.as_bytes())?;
            write_part(&mut zw, "_rels/.rels", root_rels.as_bytes())?;
            write_part(&mut zw, "word/document.xml", body.as_bytes())?;
            write_part(
                &mut zw,
                "word/_rels/document.xml.rels",
                doc_rels_xml.as_bytes(),
            )?;
            write_part(&mut zw, "word/styles.xml", styles_xml.as_bytes())?;

            for (filename, xml, hrels_opt) in &header_parts {
                write_part(&mut zw, &format!("word/{filename}"), xml.as_bytes())?;
                if let Some(hr) = hrels_opt {
                    write_part(
                        &mut zw,
                        &format!("word/_rels/{filename}.rels"),
                        hr.as_bytes(),
                    )?;
                }
            }
            for (filename, xml, frels_opt) in &footer_parts {
                write_part(&mut zw, &format!("word/{filename}"), xml.as_bytes())?;
                if let Some(fr) = frels_opt {
                    write_part(
                        &mut zw,
                        &format!("word/_rels/{filename}.rels"),
                        fr.as_bytes(),
                    )?;
                }
            }
            for (idx, media) in self.media.iter().enumerate() {
                if !used_media.contains(&idx) {
                    continue;
                }
                write_part(
                    &mut zw,
                    &format!("word/media/image{}.{}", idx + 1, media.ext),
                    &media.bytes,
                )?;
            }
            zw.finish()
                .map_err(|e| SessionError::runtime(603, format!("docx zip finish error: {e}")))?;
        }
        Ok(buf.into_inner())
    }

    fn write_paragraph(&self, out: &mut String, para: &DocxParagraph, rels: &mut RelRegistry) {
        out.push_str("<w:p>");
        let has_ppr = para.style.is_some()
            || para.halign.is_some()
            || para.shading.is_some()
            || para.default_font_name.is_some()
            || para.default_font_size_half_pt.is_some()
            || para.default_color_hex.is_some();
        if has_ppr {
            out.push_str("<w:pPr>");
            if let Some(ref st) = para.style {
                out.push_str(&format!(r#"<w:pStyle w:val="{}"/>"#, xml_escape_attr(st)));
            }
            if let Some(ref sh) = para.shading {
                write_shd_xml(out, sh);
            }
            if let Some(ref ha) = para.halign {
                out.push_str(&format!(r#"<w:jc w:val="{}"/>"#, xml_escape_attr(ha)));
            }
            if para.default_font_name.is_some()
                || para.default_font_size_half_pt.is_some()
                || para.default_color_hex.is_some()
            {
                out.push_str("<w:rPr>");
                if let Some(ref fnm) = para.default_font_name {
                    let e = xml_escape_attr(fnm);
                    out.push_str(&format!(
                        r#"<w:rFonts w:ascii="{e}" w:hAnsi="{e}" w:cs="{e}"/>"#
                    ));
                }
                if let Some(sz) = para.default_font_size_half_pt {
                    out.push_str(&format!(r#"<w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/>"#));
                }
                if let Some(ref hex) = para.default_color_hex {
                    out.push_str(&format!(r#"<w:color w:val="{hex}"/>"#));
                }
                out.push_str("</w:rPr>");
            }
            out.push_str("</w:pPr>");
        }
        for run in &para.runs {
            self.write_run(out, run, rels, false, false);
        }
        out.push_str("</w:p>");
    }

    fn write_run(
        &self,
        out: &mut String,
        run: &DocxRun,
        rels: &mut RelRegistry,
        inherit_bold: bool,
        inherit_italic: bool,
    ) {
        match run {
            DocxRun::Text {
                text,
                bold,
                italic,
                underline,
                strikeout,
                allcaps,
                smallcaps,
                superscript,
                subscript,
                font_name,
                font_size_half_pt,
                color_hex,
                shading,
                linebreaks_after,
                hyperlink,
            } => {
                let link_rid = hyperlink.as_deref().map(|url| {
                    rels.add(
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink",
                        url,
                        true,
                    )
                });
                if let Some(ref rid) = link_rid {
                    out.push_str(&format!(r#"<w:hyperlink r:id="{rid}">"#));
                }
                out.push_str("<w:r>");
                let b = *bold || inherit_bold;
                let it = *italic || inherit_italic;
                let has_rpr = b
                    || it
                    || underline.is_some()
                    || *strikeout
                    || *allcaps
                    || *smallcaps
                    || *superscript
                    || *subscript
                    || font_name.is_some()
                    || font_size_half_pt.is_some()
                    || color_hex.is_some()
                    || shading.is_some();
                if has_rpr {
                    out.push_str("<w:rPr>");
                    if let Some(fnm) = font_name {
                        let e = xml_escape_attr(fnm);
                        out.push_str(&format!(
                            r#"<w:rFonts w:ascii="{e}" w:hAnsi="{e}" w:cs="{e}"/>"#
                        ));
                    }
                    if b {
                        out.push_str("<w:b/>");
                    }
                    if it {
                        out.push_str("<w:i/>");
                    }
                    if *allcaps {
                        out.push_str("<w:caps/>");
                    }
                    if *smallcaps {
                        out.push_str("<w:smallCaps/>");
                    }
                    if *strikeout {
                        out.push_str("<w:strike/>");
                    }
                    if let Some(pat) = underline {
                        out.push_str(&format!(r#"<w:u w:val="{}"/>"#, xml_escape_attr(pat)));
                    }
                    if let Some(sz) = font_size_half_pt {
                        out.push_str(&format!(r#"<w:sz w:val="{sz}"/><w:szCs w:val="{sz}"/>"#));
                    }
                    if let Some(hex) = color_hex {
                        out.push_str(&format!(r#"<w:color w:val="{hex}"/>"#));
                    }
                    if let Some(sh) = shading {
                        write_shd_xml(out, sh);
                    }
                    if *superscript {
                        out.push_str(r#"<w:vertAlign w:val="superscript"/>"#);
                    } else if *subscript {
                        out.push_str(r#"<w:vertAlign w:val="subscript"/>"#);
                    }
                    out.push_str("</w:rPr>");
                }
                out.push_str(r#"<w:t xml:space="preserve">"#);
                out.push_str(&xml_escape_text(text));
                out.push_str("</w:t>");
                for _ in 0..*linebreaks_after {
                    out.push_str("<w:br/>");
                }
                out.push_str("</w:r>");
                if link_rid.is_some() {
                    out.push_str("</w:hyperlink>");
                }
            }
            DocxRun::Image {
                media_id,
                link_target,
                width_emu,
                height_emu,
                linebreaks_after,
            } => {
                let docpr = rels.next_docpr();
                let (blip_attr, pic_name) = if let Some(target) = link_target {
                    let rid = rels.add(
                        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/image",
                        target,
                        true,
                    );
                    (format!(r#"r:link="{rid}""#), format!("Picture {docpr}"))
                } else {
                    let mid = media_id.unwrap_or(0);
                    let ext = self.media.get(mid).map(|m| m.ext.as_str()).unwrap_or("png");
                    let rid = rels.media_rid(mid, ext);
                    (
                        format!(r#"r:embed="{rid}""#),
                        format!("image{}.{ext}", mid + 1),
                    )
                };
                out.push_str(&format!(
                    r#"<w:r><w:drawing><wp:inline distT="0" distB="0" distL="0" distR="0"><wp:extent cx="{width_emu}" cy="{height_emu}"/><wp:docPr id="{docpr}" name="Picture {docpr}"/><a:graphic><a:graphicData uri="http://schemas.openxmlformats.org/drawingml/2006/picture"><pic:pic><pic:nvPicPr><pic:cNvPr id="{docpr}" name="{pic_name}"/><pic:cNvPicPr/></pic:nvPicPr><pic:blipFill><a:blip {blip_attr}/><a:stretch><a:fillRect/></a:stretch></pic:blipFill><pic:spPr><a:xfrm><a:off x="0" y="0"/><a:ext cx="{width_emu}" cy="{height_emu}"/></a:xfrm><a:prstGeom prst="rect"><a:avLst/></a:prstGeom></pic:spPr></pic:pic></a:graphicData></a:graphic></wp:inline></w:drawing>"#
                ));
                for _ in 0..*linebreaks_after {
                    out.push_str("<w:br/>");
                }
                out.push_str("</w:r>");
            }
            DocxRun::PageNumber { total_pages } => {
                let fld = if *total_pages { "NUMPAGES" } else { "PAGE" };
                out.push_str(&format!(
                    r#"<w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText xml:space="preserve"> {fld} </w:instrText></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>"#
                ));
            }
        }
    }

    fn write_table(&self, out: &mut String, tbl: &DocxTable, rels: &mut RelRegistry, depth: usize) {
        if depth > 16 {
            return;
        }
        out.push_str(r#"<w:tbl><w:tblPr><w:tblStyle w:val="TableGrid"/>"#);
        if tbl.autofit_contents {
            out.push_str(r#"<w:tblW w:w="0" w:type="auto"/>"#);
        }
        if let Some(ref ha) = tbl.halign {
            out.push_str(&format!(r#"<w:jc w:val="{}"/>"#, xml_escape_attr(ha)));
        }
        write_borders_xml(out, "tblBorders", &tbl.borders, true);
        out.push_str("</w:tblPr>");
        let ncols = tbl.ncols.max(1);
        let col_w = (tbl.section_usable_twips / (ncols as u32)).max(240);
        out.push_str("<w:tblGrid>");
        for _ in 0..ncols {
            out.push_str(&format!(r#"<w:gridCol w:w="{col_w}"/>"#));
        }
        out.push_str("</w:tblGrid>");
        for row in &tbl.rows {
            out.push_str("<w:tr>");
            for cell in &row.cells {
                out.push_str("<w:tc>");
                let cell_w = col_w.saturating_mul(cell.colspan.max(1) as u32);
                out.push_str("<w:tcPr>");
                out.push_str(&format!(r#"<w:tcW w:w="{cell_w}" w:type="dxa"/>"#));
                if cell.colspan > 1 {
                    out.push_str(&format!(r#"<w:gridSpan w:val="{}"/>"#, cell.colspan));
                }
                if cell.rowspan > 1 {
                    out.push_str(r#"<w:vMerge w:val="restart"/>"#);
                } else if cell.v_covered {
                    out.push_str("<w:vMerge/>");
                }
                write_borders_xml(out, "tcBorders", &cell.borders, false);
                if let Some(ref sh) = cell.shading {
                    write_shd_xml(out, sh);
                }
                if let Some(ref va) = cell.valign {
                    out.push_str(&format!(r#"<w:vAlign w:val="{}"/>"#, xml_escape_attr(va)));
                }
                out.push_str("</w:tcPr>");
                for sub_tbl in &cell.nested_tables {
                    self.write_table(out, sub_tbl, rels, depth + 1);
                }
                out.push_str("<w:p>");
                if let Some(ref ha) = cell.halign {
                    out.push_str(&format!(
                        r#"<w:pPr><w:jc w:val="{}"/></w:pPr>"#,
                        xml_escape_attr(ha)
                    ));
                }
                for run in &cell.runs {
                    self.write_run(out, run, rels, cell.bold, cell.italic);
                }
                out.push_str("</w:p></w:tc>");
            }
            out.push_str("</w:tr>");
        }
        out.push_str("</w:tbl>");
    }
}

fn sanitize_part_name(name: &str) -> String {
    let cleaned: String = name
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
        .collect();
    if cleaned.is_empty() {
        "hdr".to_string()
    } else {
        cleaned
    }
}

fn minimal_styles_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:style w:type="paragraph" w:default="1" w:styleId="Normal"><w:name w:val="Normal"/></w:style><w:style w:type="paragraph" w:styleId="Title"><w:name w:val="Title"/><w:rPr><w:b/><w:sz w:val="56"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Subtitle"><w:name w:val="Subtitle"/><w:rPr><w:sz w:val="30"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading1"><w:name w:val="heading 1"/><w:rPr><w:b/><w:sz w:val="32"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading2"><w:name w:val="heading 2"/><w:rPr><w:b/><w:sz w:val="26"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading3"><w:name w:val="heading 3"/><w:rPr><w:b/><w:sz w:val="24"/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading4"><w:name w:val="heading 4"/><w:rPr><w:b/></w:rPr></w:style><w:style w:type="paragraph" w:styleId="Heading5"><w:name w:val="heading 5"/></w:style><w:style w:type="paragraph" w:styleId="Heading6"><w:name w:val="heading 6"/></w:style><w:style w:type="paragraph" w:styleId="Heading7"><w:name w:val="heading 7"/></w:style><w:style w:type="paragraph" w:styleId="Heading8"><w:name w:val="heading 8"/></w:style><w:style w:type="paragraph" w:styleId="Heading9"><w:name w:val="heading 9"/></w:style><w:style w:type="paragraph" w:styleId="Header"><w:name w:val="header"/></w:style><w:style w:type="paragraph" w:styleId="Footer"><w:name w:val="footer"/></w:style><w:style w:type="table" w:default="1" w:styleId="TableNormal"><w:name w:val="Normal Table"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style><w:style w:type="table" w:styleId="TableGrid"><w:name w:val="Table Grid"/><w:basedOn w:val="TableNormal"/><w:tblPr><w:tblInd w:w="0" w:type="dxa"/><w:tblBorders><w:top w:val="single" w:color="000000" w:sz="4" w:space="0"/><w:left w:val="single" w:color="000000" w:sz="4" w:space="0"/><w:bottom w:val="single" w:color="000000" w:sz="4" w:space="0"/><w:right w:val="single" w:color="000000" w:sz="4" w:space="0"/><w:insideH w:val="single" w:color="000000" w:sz="4" w:space="0"/><w:insideV w:val="single" w:color="000000" w:sz="4" w:space="0"/></w:tblBorders><w:tblCellMar><w:top w:w="0" w:type="dxa"/><w:left w:w="108" w:type="dxa"/><w:bottom w:w="0" w:type="dxa"/><w:right w:w="108" w:type="dxa"/></w:tblCellMar></w:tblPr></w:style></w:styles>"#
}

fn is_builtin_style_id(sid: &str) -> bool {
    matches!(
        sid,
        "Normal"
            | "NormalIndent"
            | "Header"
            | "HeaderChar"
            | "Footer"
            | "FooterChar"
            | "Title"
            | "TitleChar"
            | "Subtitle"
            | "SubtitleChar"
            | "Heading1"
            | "Heading1Char"
            | "Heading2"
            | "Heading2Char"
            | "Heading3"
            | "Heading3Char"
            | "Heading4"
            | "Heading4Char"
            | "Heading5"
            | "Heading5Char"
            | "Heading6"
            | "Heading6Char"
            | "Heading7"
            | "Heading7Char"
            | "Heading8"
            | "Heading8Char"
            | "Heading9"
            | "Heading9Char"
            | "DefaultParagraphFont"
            | "TableNormal"
            | "TableGrid"
            | "NoList"
            | "FootnoteText"
            | "FootnoteTextChar"
            | "FootnoteReference"
            | "EndnoteText"
            | "EndnoteTextChar"
            | "EndnoteReference"
            | "Hyperlink"
            | "FollowedHyperlink"
            | "Emphasis"
            | "Caption"
    )
}

fn replace_xml_attr_value(tag: &str, attr: &str, new_val: &str) -> String {
    let escaped = xml_escape_attr(new_val);
    let pat_dq = format!("{attr}=\"");
    if let Some(idx) = tag.find(&pat_dq) {
        let val_start = idx + pat_dq.len();
        if let Some(end_rel) = tag[val_start..].find('"') {
            return format!(
                "{}{escaped}{}",
                &tag[..val_start],
                &tag[val_start + end_rel..]
            );
        }
    }
    let pat_sq = format!("{attr}='");
    if let Some(idx) = tag.find(&pat_sq) {
        let val_start = idx + pat_sq.len();
        if let Some(end_rel) = tag[val_start..].find('\'') {
            return format!(
                "{}{escaped}{}",
                &tag[..val_start],
                &tag[val_start + end_rel..]
            );
        }
    }
    tag.to_string()
}

/// Single-pass attribute remapper for specific XML element tag names so remapped values never chain.
fn remap_tag_attr_in_xml(
    xml: &str,
    tags: &[&str],
    attr: &str,
    remap: &BTreeMap<String, String>,
) -> String {
    if remap.is_empty() {
        return xml.to_string();
    }
    let mut out = String::with_capacity(xml.len());
    let mut i = 0usize;
    let bytes = xml.as_bytes();
    while i < bytes.len() {
        let Some(rel_lt) = xml[i..].find('<') else {
            out.push_str(&xml[i..]);
            break;
        };
        let lt = i + rel_lt;
        out.push_str(&xml[i..lt]);
        let rest = &xml[lt + 1..];
        let matched_tag = tags.iter().copied().find(|t| {
            rest.starts_with(t)
                && matches!(
                    rest.as_bytes().get(t.len()).copied(),
                    Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')
                )
        });
        if matched_tag.is_some()
            && let Some(rel_gt) = xml[lt..].find('>')
        {
            let tag_end = lt + rel_gt + 1;
            let tag_str = &xml[lt..tag_end];
            if let Some(old_val) = extract_xml_attr(tag_str, attr)
                && let Some(new_val) = remap.get(&old_val)
            {
                out.push_str(&replace_xml_attr_value(tag_str, attr, new_val));
            } else {
                out.push_str(tag_str);
            }
            i = tag_end;
            continue;
        }
        out.push('<');
        i = lt + 1;
    }
    out
}

fn normalize_style_xml_for_eq(elem: &str) -> String {
    elem.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Merge `<w:style>` definitions from `other_bytes` into `base_bytes`.
/// Conflicting non-builtin styles with distinct definitions get renamed (`{id}-BR{doc_idx+1}`)
/// and returned in the remap map so caller rewrites `<w:pStyle>`/`<w:rStyle>`/`<w:tblStyle>` refs.
fn merge_styles_xml_with_remap(
    base_bytes: &[u8],
    other_bytes: &[u8],
    doc_idx: usize,
) -> (Vec<u8>, BTreeMap<String, String>) {
    let mut style_remap: BTreeMap<String, String> = BTreeMap::new();
    let (Ok(base_str), Ok(other_str)) = (
        std::str::from_utf8(base_bytes),
        std::str::from_utf8(other_bytes),
    ) else {
        return (base_bytes.to_vec(), style_remap);
    };
    let Some(close_pos) = base_str.rfind("</w:styles>") else {
        return (base_bytes.to_vec(), style_remap);
    };
    let mut existing: BTreeMap<String, String> = BTreeMap::new();
    let mut pos = 0usize;
    while let Some(i) = base_str[pos..].find("<w:style") {
        let s = pos + i;
        let after = base_str.as_bytes().get(s + 8).copied();
        if !matches!(after, Some(b' ' | b'>')) {
            pos = s + 8;
            continue;
        }
        let Some(gt) = base_str[s..].find('>') else {
            break;
        };
        let open_tag = &base_str[s..s + gt + 1];
        let elem_end = if open_tag.ends_with("/>") {
            s + gt + 1
        } else if let Some(cl) = base_str[s + gt + 1..].find("</w:style>") {
            s + gt + 1 + cl + "</w:style>".len()
        } else {
            break;
        };
        if let Some(sid) = extract_xml_attr(open_tag, "w:styleId") {
            existing.insert(sid, normalize_style_xml_for_eq(&base_str[s..elem_end]));
        }
        pos = elem_end;
    }

    let mut raw_additions: Vec<String> = Vec::new();
    let mut opos = 0usize;
    while let Some(i) = other_str[opos..].find("<w:style") {
        let s = opos + i;
        let after = other_str.as_bytes().get(s + 8).copied();
        if !matches!(after, Some(b' ' | b'>')) {
            opos = s + 8;
            continue;
        }
        let Some(gt) = other_str[s..].find('>') else {
            break;
        };
        let open_tag = &other_str[s..s + gt + 1];
        let elem_end = if open_tag.ends_with("/>") {
            s + gt + 1
        } else if let Some(cl) = other_str[s + gt + 1..].find("</w:style>") {
            s + gt + 1 + cl + "</w:style>".len()
        } else {
            break;
        };
        let elem_xml = &other_str[s..elem_end];
        if let Some(sid) = extract_xml_attr(open_tag, "w:styleId") {
            let norm = normalize_style_xml_for_eq(elem_xml);
            match existing.get(&sid) {
                None => {
                    existing.insert(sid, norm);
                    raw_additions.push(elem_xml.to_string());
                }
                Some(prev_norm) if is_builtin_style_id(&sid) || prev_norm == &norm => {}
                Some(_) => {
                    let mut suffix = doc_idx + 1;
                    let mut new_sid = format!("{sid}-BR{suffix}");
                    while existing.contains_key(&new_sid) {
                        suffix += 1;
                        new_sid = format!("{sid}-BR{suffix}");
                    }
                    let new_open = replace_xml_attr_value(open_tag, "w:styleId", &new_sid);
                    let renamed_elem = format!("{new_open}{}", &other_str[s + gt + 1..elem_end]);
                    existing.insert(new_sid.clone(), normalize_style_xml_for_eq(&renamed_elem));
                    style_remap.insert(sid, new_sid);
                    raw_additions.push(renamed_elem);
                }
            }
        }
        opos = elem_end;
    }

    if raw_additions.is_empty() {
        return (base_bytes.to_vec(), style_remap);
    }
    let mut additions = String::new();
    for elem in raw_additions {
        if style_remap.is_empty() {
            additions.push_str(&elem);
        } else {
            additions.push_str(&remap_tag_attr_in_xml(
                &elem,
                &["w:basedOn", "w:next", "w:link"],
                "w:val",
                &style_remap,
            ));
        }
    }
    let mut merged = String::with_capacity(base_str.len() + additions.len());
    merged.push_str(&base_str[..close_pos]);
    merged.push_str(&additions);
    merged.push_str(&base_str[close_pos..]);
    (merged.into_bytes(), style_remap)
}

fn normalize_single_quoted_tag_attrs(tag: &str) -> String {
    if !tag.contains('\'') {
        return tag.to_string();
    }
    let mut out = String::with_capacity(tag.len());
    let mut chars = tag.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '=' && chars.peek() == Some(&'\'') {
            out.push('=');
            out.push('"');
            chars.next();
            for inner in chars.by_ref() {
                if inner == '\'' {
                    out.push('"');
                    break;
                } else if inner == '"' {
                    out.push_str("&quot;");
                } else {
                    out.push(inner);
                }
            }
        } else {
            out.push(ch);
        }
    }
    out
}

// =============================================================================================
// OOXML Document Merge (for `putdocx save, append` and `putdocx append`)
// =============================================================================================

struct ExtractedRel {
    id: String,
    rel_type: String,
    target: String,
    external: bool,
}

fn collect_tag_namespaces(
    xml: &str,
    tag_prefix: &str,
    ns_map: &mut BTreeMap<String, String>,
    ignorable: &mut Vec<String>,
) {
    let Some(start) = xml.find(tag_prefix) else {
        return;
    };
    let Some(gt) = xml[start..].find('>') else {
        return;
    };
    let tag = &xml[start..start + gt];
    let bytes = tag.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        while i < bytes.len() && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        while i < bytes.len() && bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        let name_start = i;
        while i < bytes.len() && bytes[i] != b'=' && !bytes[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= bytes.len() || bytes[i] != b'=' {
            continue;
        }
        let attr_name = &tag[name_start..i];
        i += 1;
        if i >= bytes.len() || (bytes[i] != b'"' && bytes[i] != b'\'') {
            continue;
        }
        let q = bytes[i];
        i += 1;
        let val_start = i;
        while i < bytes.len() && bytes[i] != q {
            i += 1;
        }
        let attr_val = &tag[val_start..i];
        if i < bytes.len() {
            i += 1;
        }
        if attr_name.starts_with("xmlns:") {
            ns_map
                .entry(attr_name.to_string())
                .or_insert_with(|| attr_val.to_string());
        } else if attr_name == "mc:Ignorable" {
            for tok in attr_val.split_whitespace() {
                if !ignorable.iter().any(|x| x == tok) {
                    ignorable.push(tok.to_string());
                }
            }
        }
    }
}

fn collect_root_namespaces(
    doc_xml: &str,
    ns_map: &mut BTreeMap<String, String>,
    ignorable: &mut Vec<String>,
) {
    collect_tag_namespaces(doc_xml, "<w:document", ns_map, ignorable);
}

fn format_root_ns_attrs(ns_map: &BTreeMap<String, String>, ignorable: &[String]) -> String {
    let mut root_attrs = String::new();
    for (k, v) in ns_map {
        root_attrs.push_str(&format!(r#" {k}="{}""#, xml_escape_attr(v)));
    }
    let valid_ign: Vec<&str> = ignorable
        .iter()
        .filter(|pfx| ns_map.contains_key(&format!("xmlns:{pfx}")))
        .map(String::as_str)
        .collect();
    if !valid_ign.is_empty() && ns_map.contains_key("xmlns:mc") {
        root_attrs.push_str(&format!(
            r#" mc:Ignorable="{}""#,
            xml_escape_attr(&valid_ign.join(" "))
        ));
    }
    root_attrs
}

fn is_note_separator(open_tag: &str) -> bool {
    extract_xml_attr(open_tag, "w:type").is_some_and(|t| {
        matches!(
            t.as_str(),
            "separator" | "continuationSeparator" | "continuationNotice"
        )
    })
}

fn extract_xml_elements<'a>(xml: &'a str, tag: &str) -> Vec<(&'a str, &'a str)> {
    let open_prefix = format!("<{tag}");
    let close_tag = format!("</{tag}>");
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(i) = xml[pos..].find(&open_prefix) {
        let s = pos + i;
        let after = xml.as_bytes().get(s + open_prefix.len()).copied();
        if !matches!(after, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            pos = s + open_prefix.len();
            continue;
        }
        let Some(gt) = xml[s..].find('>') else {
            break;
        };
        let open_end = s + gt + 1;
        let open_tag = &xml[s..open_end];
        let elem_end = if open_tag.ends_with("/>") {
            open_end
        } else if let Some(cl) = xml[open_end..].find(&close_tag) {
            open_end + cl + close_tag.len()
        } else {
            break;
        };
        out.push((open_tag, &xml[s..elem_end]));
        pos = elem_end;
    }
    out
}

struct NotesMergeState {
    root_tag: &'static str,
    item_tag: &'static str,
    rel_type: String,
    content_type: String,
    ns_map: BTreeMap<String, String>,
    ignorable: Vec<String>,
    used_ids: std::collections::BTreeSet<i64>,
    max_id: i64,
    has_separators: bool,
    items_xml: String,
    sub_rels: RelRegistry,
}

impl NotesMergeState {
    fn new(
        root_tag: &'static str,
        item_tag: &'static str,
        rel_type: String,
        content_type: String,
    ) -> Self {
        let mut ns_map = BTreeMap::new();
        ns_map.insert(
            "xmlns:w".to_string(),
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main".to_string(),
        );
        ns_map.insert(
            "xmlns:r".to_string(),
            "http://schemas.openxmlformats.org/officeDocument/2006/relationships".to_string(),
        );
        Self {
            root_tag,
            item_tag,
            rel_type,
            content_type,
            ns_map,
            ignorable: Vec::new(),
            used_ids: std::collections::BTreeSet::new(),
            max_id: 0,
            has_separators: false,
            items_xml: String::new(),
            sub_rels: RelRegistry::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn absorb(
        &mut self,
        xml: &str,
        archive: &mut zip::ZipArchive<Cursor<&Vec<u8>>>,
        sub_rels_path: &str,
        style_remap: &BTreeMap<String, String>,
        num_id_remap: &BTreeMap<String, String>,
        merged_media: &mut Vec<(String, Vec<u8>)>,
        merged_media_exts: &mut Vec<String>,
    ) -> BTreeMap<String, String> {
        let root_prefix = format!("<{}", self.root_tag);
        collect_tag_namespaces(xml, &root_prefix, &mut self.ns_map, &mut self.ignorable);

        let mut sub_rid_remap: BTreeMap<String, String> = BTreeMap::new();
        if let Ok(sub_rels_xml) = read_zip_string(archive, sub_rels_path) {
            for srel in parse_rels_xml(&sub_rels_xml) {
                if srel.external {
                    let nr = self.sub_rels.add(&srel.rel_type, &srel.target, true);
                    sub_rid_remap.insert(srel.id, nr);
                } else if srel.rel_type.ends_with("/image") {
                    let snorm = srel.target.trim_start_matches('/');
                    let szip = if snorm.starts_with("word/") {
                        snorm.to_string()
                    } else {
                        format!("word/{snorm}")
                    };
                    if let Ok(mbytes) = read_zip_bytes(archive, &szip) {
                        let ext = Path::new(&szip)
                            .extension()
                            .and_then(|s| s.to_str())
                            .map(|s| s.to_ascii_lowercase())
                            .filter(|s| !s.is_empty())
                            .unwrap_or_else(|| "png".to_string());
                        let new_num = merged_media.len() + 1;
                        let new_name = format!("image{new_num}.{ext}");
                        let nr =
                            self.sub_rels
                                .add(&srel.rel_type, &format!("media/{new_name}"), false);
                        merged_media.push((new_name, mbytes));
                        if !merged_media_exts.contains(&ext) {
                            merged_media_exts.push(ext);
                        }
                        sub_rid_remap.insert(srel.id, nr);
                    }
                }
            }
        }

        let mut id_remap: BTreeMap<String, String> = BTreeMap::new();
        let keep_seps_from_this_doc = !self.has_separators;
        let mut kept_any_sep = false;

        for (open_tag, full_elem) in extract_xml_elements(xml, self.item_tag) {
            let old_id_str = extract_xml_attr(open_tag, "w:id");
            let old_id_num = old_id_str.as_deref().and_then(|s| s.parse::<i64>().ok());
            if is_note_separator(open_tag) {
                if keep_seps_from_this_doc {
                    if let Some(id) = old_id_num {
                        self.used_ids.insert(id);
                        self.max_id = self.max_id.max(id);
                    }
                    self.items_xml.push_str(full_elem);
                    kept_any_sep = true;
                }
                continue;
            }
            let assigned_id = if let Some(id) = old_id_num
                && !self.used_ids.contains(&id)
            {
                self.used_ids.insert(id);
                self.max_id = self.max_id.max(id);
                id
            } else {
                let mut cand = self.max_id + 1;
                while self.used_ids.contains(&cand) {
                    cand += 1;
                }
                self.used_ids.insert(cand);
                self.max_id = self.max_id.max(cand);
                cand
            };
            let new_id_str = assigned_id.to_string();
            let mut elem = if old_id_str.as_deref() != Some(new_id_str.as_str()) {
                if let Some(old_s) = old_id_str {
                    id_remap.insert(old_s, new_id_str.clone());
                }
                let new_open = replace_xml_attr_value(open_tag, "w:id", &new_id_str);
                format!("{new_open}{}", &full_elem[open_tag.len()..])
            } else {
                full_elem.to_string()
            };
            if !sub_rid_remap.is_empty() {
                elem = remap_rids_in_xml(&elem, &sub_rid_remap);
            }
            if !style_remap.is_empty() {
                elem = remap_tag_attr_in_xml(
                    &elem,
                    &["w:pStyle", "w:rStyle", "w:tblStyle"],
                    "w:val",
                    style_remap,
                );
            }
            if !num_id_remap.is_empty() {
                elem = remap_tag_attr_in_xml(&elem, &["w:numId"], "w:val", num_id_remap);
            }
            self.items_xml.push_str(&elem);
        }
        if kept_any_sep {
            self.has_separators = true;
        }
        id_remap
    }

    fn to_xml(&self) -> String {
        let attrs = format_root_ns_attrs(&self.ns_map, &self.ignorable);
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><{}{attrs}>{}</{}>"#,
            self.root_tag, self.items_xml, self.root_tag
        )
    }
}

struct NumberingMergeState {
    rel_type: String,
    content_type: String,
    ns_map: BTreeMap<String, String>,
    ignorable: Vec<String>,
    used_abs_ids: std::collections::BTreeSet<i64>,
    max_abs_id: i64,
    used_num_ids: std::collections::BTreeSet<i64>,
    max_num_id: i64,
    abstract_nums_xml: String,
    nums_xml: String,
}

impl NumberingMergeState {
    fn new(rel_type: String, content_type: String) -> Self {
        let mut ns_map = BTreeMap::new();
        ns_map.insert(
            "xmlns:w".to_string(),
            "http://schemas.openxmlformats.org/wordprocessingml/2006/main".to_string(),
        );
        Self {
            rel_type,
            content_type,
            ns_map,
            ignorable: Vec::new(),
            used_abs_ids: std::collections::BTreeSet::new(),
            max_abs_id: -1,
            used_num_ids: std::collections::BTreeSet::new(),
            max_num_id: 0,
            abstract_nums_xml: String::new(),
            nums_xml: String::new(),
        }
    }

    fn absorb(
        &mut self,
        xml: &str,
        style_remap: &BTreeMap<String, String>,
    ) -> BTreeMap<String, String> {
        collect_tag_namespaces(xml, "<w:numbering", &mut self.ns_map, &mut self.ignorable);

        let mut abs_remap: BTreeMap<String, String> = BTreeMap::new();
        for (open_tag, full_elem) in extract_xml_elements(xml, "w:abstractNum") {
            let old_abs_str = extract_xml_attr(open_tag, "w:abstractNumId");
            let old_abs_num = old_abs_str.as_deref().and_then(|s| s.parse::<i64>().ok());
            let assigned = if let Some(id) = old_abs_num
                && !self.used_abs_ids.contains(&id)
            {
                self.used_abs_ids.insert(id);
                self.max_abs_id = self.max_abs_id.max(id);
                id
            } else {
                let mut cand = self.max_abs_id + 1;
                while self.used_abs_ids.contains(&cand) {
                    cand += 1;
                }
                self.used_abs_ids.insert(cand);
                self.max_abs_id = self.max_abs_id.max(cand);
                cand
            };
            let new_abs_str = assigned.to_string();
            let mut elem = if old_abs_str.as_deref() != Some(new_abs_str.as_str()) {
                if let Some(old_s) = old_abs_str {
                    abs_remap.insert(old_s, new_abs_str.clone());
                }
                let new_open = replace_xml_attr_value(open_tag, "w:abstractNumId", &new_abs_str);
                format!("{new_open}{}", &full_elem[open_tag.len()..])
            } else {
                full_elem.to_string()
            };
            if !style_remap.is_empty() {
                elem =
                    remap_tag_attr_in_xml(&elem, &["w:pStyle", "w:rStyle"], "w:val", style_remap);
            }
            self.abstract_nums_xml.push_str(&elem);
        }

        let mut num_remap: BTreeMap<String, String> = BTreeMap::new();
        for (open_tag, full_elem) in extract_xml_elements(xml, "w:num") {
            let old_num_str = extract_xml_attr(open_tag, "w:numId");
            let old_num_val = old_num_str.as_deref().and_then(|s| s.parse::<i64>().ok());
            let assigned = if let Some(id) = old_num_val
                && !self.used_num_ids.contains(&id)
            {
                self.used_num_ids.insert(id);
                self.max_num_id = self.max_num_id.max(id);
                id
            } else {
                let mut cand = self.max_num_id + 1;
                while self.used_num_ids.contains(&cand) {
                    cand += 1;
                }
                self.used_num_ids.insert(cand);
                self.max_num_id = self.max_num_id.max(cand);
                cand
            };
            let new_num_str = assigned.to_string();
            let mut elem = if old_num_str.as_deref() != Some(new_num_str.as_str()) {
                if let Some(old_s) = old_num_str {
                    num_remap.insert(old_s, new_num_str.clone());
                }
                let new_open = replace_xml_attr_value(open_tag, "w:numId", &new_num_str);
                format!("{new_open}{}", &full_elem[open_tag.len()..])
            } else {
                full_elem.to_string()
            };
            if !abs_remap.is_empty() {
                elem = remap_tag_attr_in_xml(&elem, &["w:abstractNumId"], "w:val", &abs_remap);
            }
            self.nums_xml.push_str(&elem);
        }
        num_remap
    }

    fn to_xml(&self) -> String {
        let attrs = format_root_ns_attrs(&self.ns_map, &self.ignorable);
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:numbering{attrs}>{}{}</w:numbering>"#,
            self.abstract_nums_xml, self.nums_xml
        )
    }
}

fn strip_header_footer_refs(xml: &str) -> String {
    let mut cur = xml.to_string();
    for tag in ["<w:headerReference", "<w:footerReference"] {
        while let Some(idx) = cur.find(tag) {
            if let Some(gt) = cur[idx..].find('>') {
                let end = idx + gt + 1;
                if cur[idx..end].ends_with("/>") {
                    cur.replace_range(idx..end, "");
                } else {
                    let close_tag = if tag.contains("header") {
                        "</w:headerReference>"
                    } else {
                        "</w:footerReference>"
                    };
                    if let Some(cl) = cur[end..].find(close_tag) {
                        cur.replace_range(idx..end + cl + close_tag.len(), "");
                    } else {
                        break;
                    }
                }
            } else {
                break;
            }
        }
    }
    cur
}

fn strip_first_sect_pr_hf_and_apply_pg(
    body_xml: &str,
    inherit_pg: Option<(&str, &str)>,
    set_type: Option<&str>,
) -> String {
    let Some(s) = body_xml.find("<w:sectPr") else {
        return body_xml.to_string();
    };
    let Some(close_rel) = body_xml[s..].find("</w:sectPr>") else {
        return body_xml.to_string();
    };
    let end = s + close_rel + "</w:sectPr>".len();
    let mut sp = strip_header_footer_refs(&body_xml[s..end]);
    if let Some((pg_sz, pg_mar)) = inherit_pg {
        sp = replace_sect_pg_geometry(&sp, pg_sz, pg_mar);
    }
    if let Some(ty) = set_type {
        sp = set_sect_pr_type(&sp, ty);
    }
    format!("{}{sp}{}", &body_xml[..s], &body_xml[end..])
}

fn extract_xml_element(xml: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let idx = xml.find(&open)?;
    let after_name = xml.as_bytes().get(idx + open.len()).copied();
    if !matches!(after_name, Some(b' ' | b'>' | b'/')) {
        return None;
    }
    let gt = xml[idx..].find('>')?;
    let end_open = idx + gt + 1;
    if xml[idx..end_open].ends_with("/>") {
        return Some(xml[idx..end_open].to_string());
    }
    let close = format!("</{tag}>");
    let cl = xml[end_open..].find(&close)?;
    Some(xml[idx..end_open + cl + close.len()].to_string())
}

fn replace_xml_element(xml: &str, tag: &str, replacement: &str) -> String {
    if let Some(existing) = extract_xml_element(xml, tag) {
        xml.replacen(&existing, replacement, 1)
    } else if let Some(close) = xml.rfind("</w:sectPr>") {
        format!("{}{replacement}{}", &xml[..close], &xml[close..])
    } else {
        xml.to_string()
    }
}

fn replace_sect_pg_geometry(sect_pr: &str, pg_sz: &str, pg_mar: &str) -> String {
    let mut out = sect_pr.to_string();
    if !pg_sz.is_empty() {
        out = replace_xml_element(&out, "w:pgSz", pg_sz);
    }
    if !pg_mar.is_empty() {
        out = replace_xml_element(&out, "w:pgMar", pg_mar);
    }
    out
}

/// Set or replace `<w:type w:val="..."/>` in valid OOXML `CT_SectPr` child order
/// (after any `<w:headerReference>`/`<w:footerReference>` and before `<w:pgSz>`/`<w:pgMar>`).
fn set_sect_pr_type(sect_pr: &str, val: &str) -> String {
    let type_elem = format!(r#"<w:type w:val="{val}"/>"#);
    if let Some(existing) = extract_xml_element(sect_pr, "w:type") {
        return sect_pr.replacen(&existing, &type_elem, 1);
    }
    for anchor in ["<w:pgSz", "<w:pgMar", "<w:cols", "</w:sectPr>"] {
        if let Some(pos) = sect_pr.find(anchor) {
            return format!("{}{type_elem}{}", &sect_pr[..pos], &sect_pr[pos..]);
        }
    }
    sect_pr.to_string()
}

fn parse_content_type_overrides(ct_xml: &str) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    let mut pos = 0usize;
    while let Some(i) = ct_xml[pos..].find("<Override") {
        let s = pos + i;
        let Some(gt) = ct_xml[s..].find('>') else {
            break;
        };
        let tag = &ct_xml[s..s + gt + 1];
        if let (Some(part), Some(ct)) = (
            extract_xml_attr(tag, "PartName"),
            extract_xml_attr(tag, "ContentType"),
        ) {
            map.insert(part, ct);
        }
        pos = s + gt + 1;
    }
    map
}

fn default_part_content_type(rel_type: &str) -> &'static str {
    if rel_type.ends_with("/footnotes") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.footnotes+xml"
    } else if rel_type.ends_with("/endnotes") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.endnotes+xml"
    } else if rel_type.ends_with("/numbering") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.numbering+xml"
    } else if rel_type.ends_with("/settings") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.settings+xml"
    } else if rel_type.ends_with("/webSettings") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.webSettings+xml"
    } else if rel_type.ends_with("/fontTable") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.fontTable+xml"
    } else if rel_type.ends_with("/theme") {
        "application/vnd.openxmlformats-officedocument.theme+xml"
    } else if rel_type.ends_with("/comments") {
        "application/vnd.openxmlformats-officedocument.wordprocessingml.comments+xml"
    } else {
        "application/xml"
    }
}

fn xml_references_rid(xml: &str, rid: &str) -> bool {
    let pat_dq = format!(r#"="{rid}""#);
    let pat_sq = format!(r#"='{rid}'"#);
    xml.contains(&pat_dq) || xml.contains(&pat_sq)
}

fn set_sect_pr_pgnum(sect_pr: &str, fmt: &str, restart: bool) -> String {
    let existing = extract_xml_element(sect_pr, "w:pgNumType");
    let start_attr = if restart {
        Some("1".to_string())
    } else {
        existing
            .as_deref()
            .and_then(|ex| extract_xml_attr(ex, "w:start"))
    };
    let elem = if let Some(st) = start_attr {
        format!(r#"<w:pgNumType w:fmt="{fmt}" w:start="{st}"/>"#)
    } else {
        format!(r#"<w:pgNumType w:fmt="{fmt}"/>"#)
    };
    if let Some(ex) = existing {
        return sect_pr.replacen(&ex, &elem, 1);
    }
    for anchor in [
        "<w:cols",
        "<w:formProt",
        "<w:vAlign",
        "<w:noEndnote",
        "<w:titlePg",
        "<w:docGrid",
        "</w:sectPr>",
    ] {
        if let Some(pos) = sect_pr.find(anchor) {
            return format!("{}{elem}{}", &sect_pr[..pos], &sect_pr[pos..]);
        }
    }
    sect_pr.to_string()
}

fn apply_pgnum_to_body_sections(body_xml: &str, fmt: &str, restart: bool) -> String {
    let mut out = String::with_capacity(body_xml.len() + 64);
    let mut pos = 0usize;
    while let Some(rel_s) = body_xml[pos..].find("<w:sectPr") {
        let s = pos + rel_s;
        let Some(rel_cl) = body_xml[s..].find("</w:sectPr>") else {
            break;
        };
        let end = s + rel_cl + "</w:sectPr>".len();
        out.push_str(&body_xml[pos..s]);
        out.push_str(&set_sect_pr_pgnum(&body_xml[s..end], fmt, restart));
        pos = end;
    }
    out.push_str(&body_xml[pos..]);
    out
}

fn merge_docx_bytes(
    docs: &[Vec<u8>],
    pagebreak_between: bool,
    headsrc: MergeSourcePolicy,
    pgnumrestart: bool,
) -> Result<Vec<u8>, SessionError> {
    if docs.is_empty() {
        return Err(SessionError::runtime(198, "no documents to merge"));
    }

    let mut root_ns: BTreeMap<String, String> = BTreeMap::new();
    root_ns.insert(
        "xmlns:w".to_string(),
        "http://schemas.openxmlformats.org/wordprocessingml/2006/main".to_string(),
    );
    root_ns.insert(
        "xmlns:r".to_string(),
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships".to_string(),
    );
    root_ns.insert(
        "xmlns:wp".to_string(),
        "http://schemas.openxmlformats.org/drawingml/2006/wordprocessingDrawing".to_string(),
    );
    root_ns.insert(
        "xmlns:a".to_string(),
        "http://schemas.openxmlformats.org/drawingml/2006/main".to_string(),
    );
    root_ns.insert(
        "xmlns:pic".to_string(),
        "http://schemas.openxmlformats.org/drawingml/2006/picture".to_string(),
    );
    let mut ignorable_prefixes: Vec<String> = Vec::new();

    let mut merged_rels = RelRegistry::new();
    merged_rels.add(
        "http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles",
        "styles.xml",
        false,
    );
    let mut merged_media: Vec<(String, Vec<u8>)> = Vec::new();
    let mut body_media_dedup: BTreeMap<(String, Vec<u8>), String> = BTreeMap::new();
    let mut merged_media_exts: Vec<String> = Vec::new();
    let mut preserved_extra_parts: Vec<(String, Vec<u8>)> = Vec::new();
    let mut preserved_overrides: Vec<(String, String)> = Vec::new();
    let mut preserved_rel_types: BTreeMap<String, String> = BTreeMap::new(); // rel_type -> new_rid
    let mut preserved_zip_paths: std::collections::BTreeSet<String> =
        std::collections::BTreeSet::new();
    let mut first_styles_xml: Option<Vec<u8>> = None;
    let mut merged_footnotes: Option<NotesMergeState> = None;
    let mut merged_endnotes: Option<NotesMergeState> = None;
    let mut merged_numbering: Option<NumberingMergeState> = None;

    let default_sect_pr = r#"<w:sectPr><w:pgSz w:w="12240" w:h="15840"/><w:pgMar w:top="1440" w:right="1440" w:bottom="1440" w:left="1440" w:header="720" w:footer="720" w:gutter="0"/></w:sectPr>"#;
    let mut doc_fragments: Vec<(String, String, bool)> = Vec::with_capacity(docs.len());
    let mut first_doc_pg: Option<(String, String)> = None;
    let last_idx = docs.len() - 1;
    let sect_type_str = if pagebreak_between {
        "nextPage"
    } else {
        "continuous"
    };

    for (doc_idx, raw_zip) in docs.iter().enumerate() {
        let mut archive = zip::ZipArchive::new(Cursor::new(raw_zip))
            .map_err(|e| SessionError::runtime(198, format!("invalid docx archive: {e}")))?;

        let doc_xml = read_zip_string(&mut archive, "word/document.xml")?;
        collect_root_namespaces(&doc_xml, &mut root_ns, &mut ignorable_prefixes);
        let rels_xml = read_zip_string(&mut archive, "word/_rels/document.xml.rels").ok();
        let src_rels = rels_xml.as_deref().map(parse_rels_xml).unwrap_or_default();
        let src_ct_overrides = read_zip_string(&mut archive, "[Content_Types].xml")
            .ok()
            .map(|s| parse_content_type_overrides(&s))
            .unwrap_or_default();

        let mut style_remap: BTreeMap<String, String> = BTreeMap::new();
        if let Ok(st) = read_zip_bytes(&mut archive, "word/styles.xml") {
            first_styles_xml = match first_styles_xml {
                None => Some(st),
                Some(existing) => {
                    let (merged_st, remap) = merge_styles_xml_with_remap(&existing, &st, doc_idx);
                    style_remap = remap;
                    Some(merged_st)
                }
            };
        }

        let (mut body_inner, sect_pr_opt) = split_document_body(&doc_xml)?;
        let mut sect_pr = sect_pr_opt.unwrap_or_else(|| default_sect_pr.to_string());
        let has_internal_sect = body_inner.contains("<w:sectPr");

        if doc_idx == 0 {
            let pg_sz = extract_xml_element(&sect_pr, "w:pgSz")
                .map(|s| normalize_single_quoted_tag_attrs(&s))
                .unwrap_or_default();
            let pg_mar = extract_xml_element(&sect_pr, "w:pgMar")
                .map(|s| normalize_single_quoted_tag_attrs(&s))
                .unwrap_or_default();
            if !pg_sz.is_empty() || !pg_mar.is_empty() {
                sect_pr = replace_sect_pg_geometry(&sect_pr, &pg_sz, &pg_mar);
            }
            first_doc_pg = Some((pg_sz, pg_mar));
        }

        // Apply header/footer & page-setup policy BEFORE selecting which header/footer
        // parts to copy, so stripped parts are never orphaned and every kept rId is valid.
        match headsrc {
            MergeSourcePolicy::Last => {
                if doc_idx < last_idx {
                    body_inner = strip_header_footer_refs(&body_inner);
                    sect_pr = strip_header_footer_refs(&sect_pr);
                }
            }
            MergeSourcePolicy::First => {
                if doc_idx > 0 {
                    // Black-box Stata 19.5: continuous merges inherit only doc 0's `w:pgSz`,
                    // preserving each appended document's own `w:pgMar`.
                    let inherit = (!pagebreak_between)
                        .then(|| first_doc_pg.as_ref().map(|(s, _)| (s.as_str(), "")))
                        .flatten();
                    if has_internal_sect {
                        body_inner = strip_first_sect_pr_hf_and_apply_pg(
                            &body_inner,
                            inherit,
                            Some(sect_type_str),
                        );
                    } else {
                        sect_pr = strip_header_footer_refs(&sect_pr);
                        if let Some((pg_sz, pg_mar)) = inherit {
                            sect_pr = replace_sect_pg_geometry(&sect_pr, pg_sz, pg_mar);
                        }
                        sect_pr = set_sect_pr_type(&sect_pr, sect_type_str);
                    }
                } else if !has_internal_sect {
                    sect_pr = set_sect_pr_type(&sect_pr, sect_type_str);
                } else if let Some(s) = body_inner.find("<w:sectPr")
                    && let Some(cl) = body_inner[s..].find("</w:sectPr>")
                {
                    let end = s + cl + "</w:sectPr>".len();
                    let updated = set_sect_pr_type(&body_inner[s..end], sect_type_str);
                    body_inner.replace_range(s..end, &updated);
                }
            }
            MergeSourcePolicy::Own => {
                if doc_idx > 0 && !pagebreak_between {
                    if let Some((ref pg_sz, _)) = first_doc_pg {
                        if has_internal_sect {
                            if let Some(s) = body_inner.find("<w:sectPr")
                                && let Some(cl) = body_inner[s..].find("</w:sectPr>")
                            {
                                let end = s + cl + "</w:sectPr>".len();
                                let updated = set_sect_pr_type(
                                    &replace_sect_pg_geometry(&body_inner[s..end], pg_sz, ""),
                                    "continuous",
                                );
                                body_inner.replace_range(s..end, &updated);
                            }
                        } else {
                            sect_pr = replace_sect_pg_geometry(&sect_pr, pg_sz, "");
                            sect_pr = set_sect_pr_type(&sect_pr, "continuous");
                        }
                    }
                } else if !has_internal_sect {
                    sect_pr = set_sect_pr_type(&sect_pr, sect_type_str);
                } else if let Some(s) = body_inner.find("<w:sectPr")
                    && let Some(cl) = body_inner[s..].find("</w:sectPr>")
                {
                    let end = s + cl + "</w:sectPr>".len();
                    let updated = set_sect_pr_type(&body_inner[s..end], sect_type_str);
                    body_inner.replace_range(s..end, &updated);
                }
            }
        }

        // First process /numbering so any list references inside footnotes/endnotes can also be remapped.
        let mut num_id_remap: BTreeMap<String, String> = BTreeMap::new();
        for rel in &src_rels {
            if !rel.external && rel.rel_type.ends_with("/numbering") {
                let normalized = rel.target.trim_start_matches('/');
                let zip_path = if normalized.starts_with("word/") {
                    normalized.to_string()
                } else {
                    format!("word/{normalized}")
                };
                if let Ok(xml) = read_zip_string(&mut archive, &zip_path) {
                    let part_name = format!("/{zip_path}");
                    let ct = src_ct_overrides
                        .get(&part_name)
                        .cloned()
                        .unwrap_or_else(|| default_part_content_type(&rel.rel_type).to_string());
                    let state = merged_numbering
                        .get_or_insert_with(|| NumberingMergeState::new(rel.rel_type.clone(), ct));
                    num_id_remap = state.absorb(&xml, &style_remap);
                }
            }
        }

        let mut rid_remap: BTreeMap<String, String> = BTreeMap::new();
        let mut fn_id_remap: BTreeMap<String, String> = BTreeMap::new();
        let mut en_id_remap: BTreeMap<String, String> = BTreeMap::new();
        let mut hf_counter = 0usize;
        for rel in &src_rels {
            if rel.rel_type.ends_with("/styles") || rel.rel_type.ends_with("/numbering") {
                continue;
            }
            if rel.external {
                let new_rid = merged_rels.add(&rel.rel_type, &rel.target, true);
                rid_remap.insert(rel.id.clone(), new_rid);
                continue;
            }
            let normalized = rel.target.trim_start_matches('/');
            let zip_path = if normalized.starts_with("word/") {
                normalized.to_string()
            } else {
                format!("word/{normalized}")
            };
            if rel.rel_type.ends_with("/footnotes") {
                if let Ok(xml) = read_zip_string(&mut archive, &zip_path) {
                    let target_rel = zip_path.strip_prefix("word/").unwrap_or(&zip_path);
                    let sub_rels_path = format!("word/_rels/{target_rel}.rels");
                    let part_name = format!("/{zip_path}");
                    let ct = src_ct_overrides
                        .get(&part_name)
                        .cloned()
                        .unwrap_or_else(|| default_part_content_type(&rel.rel_type).to_string());
                    let state = merged_footnotes.get_or_insert_with(|| {
                        NotesMergeState::new("w:footnotes", "w:footnote", rel.rel_type.clone(), ct)
                    });
                    fn_id_remap = state.absorb(
                        &xml,
                        &mut archive,
                        &sub_rels_path,
                        &style_remap,
                        &num_id_remap,
                        &mut merged_media,
                        &mut merged_media_exts,
                    );
                }
            } else if rel.rel_type.ends_with("/endnotes") {
                if let Ok(xml) = read_zip_string(&mut archive, &zip_path) {
                    let target_rel = zip_path.strip_prefix("word/").unwrap_or(&zip_path);
                    let sub_rels_path = format!("word/_rels/{target_rel}.rels");
                    let part_name = format!("/{zip_path}");
                    let ct = src_ct_overrides
                        .get(&part_name)
                        .cloned()
                        .unwrap_or_else(|| default_part_content_type(&rel.rel_type).to_string());
                    let state = merged_endnotes.get_or_insert_with(|| {
                        NotesMergeState::new("w:endnotes", "w:endnote", rel.rel_type.clone(), ct)
                    });
                    en_id_remap = state.absorb(
                        &xml,
                        &mut archive,
                        &sub_rels_path,
                        &style_remap,
                        &num_id_remap,
                        &mut merged_media,
                        &mut merged_media_exts,
                    );
                }
            } else if rel.rel_type.ends_with("/image") {
                if let Ok(bytes) = read_zip_bytes(&mut archive, &zip_path) {
                    let ext = Path::new(&zip_path)
                        .extension()
                        .and_then(|s| s.to_str())
                        .map(|s| s.to_ascii_lowercase())
                        .filter(|s| !s.is_empty())
                        .unwrap_or_else(|| "png".to_string());
                    let key = (ext.clone(), bytes);
                    let new_rid = if let Some(existing_rid) = body_media_dedup.get(&key) {
                        existing_rid.clone()
                    } else {
                        let new_num = merged_media.len() + 1;
                        let new_name = format!("image{new_num}.{ext}");
                        let rid =
                            merged_rels.add(&rel.rel_type, &format!("media/{new_name}"), false);
                        merged_media.push((new_name, key.1.clone()));
                        if !merged_media_exts.contains(&ext) {
                            merged_media_exts.push(ext);
                        }
                        body_media_dedup.insert(key, rid.clone());
                        rid
                    };
                    rid_remap.insert(rel.id.clone(), new_rid);
                }
            } else if rel.rel_type.ends_with("/header") || rel.rel_type.ends_with("/footer") {
                let still_used = xml_references_rid(&body_inner, &rel.id)
                    || xml_references_rid(&sect_pr, &rel.id);
                if !still_used {
                    continue;
                }
                if let Ok(bytes) = read_zip_bytes(&mut archive, &zip_path) {
                    hf_counter += 1;
                    let is_hdr = rel.rel_type.ends_with("/header");
                    let prefix = if is_hdr { "header" } else { "footer" };
                    let new_filename = format!("{prefix}-m{doc_idx}-{hf_counter}.xml");
                    let new_zip_path = format!("word/{new_filename}");
                    let new_rid = merged_rels.add(&rel.rel_type, &new_filename, false);
                    rid_remap.insert(rel.id.clone(), new_rid);

                    let mut part_bytes = bytes;
                    let orig_rel_name = zip_path.strip_prefix("word/").unwrap_or(&zip_path);
                    let orig_sub_rels = format!("word/_rels/{orig_rel_name}.rels");
                    if let Ok(sub_rels_xml) = read_zip_string(&mut archive, &orig_sub_rels) {
                        let sub_rels = parse_rels_xml(&sub_rels_xml);
                        let mut new_sub_rels = RelRegistry::new();
                        let mut sub_remap: BTreeMap<String, String> = BTreeMap::new();
                        for srel in &sub_rels {
                            if srel.external {
                                let nr = new_sub_rels.add(&srel.rel_type, &srel.target, true);
                                sub_remap.insert(srel.id.clone(), nr);
                            } else if srel.rel_type.ends_with("/image") {
                                let snorm = srel.target.trim_start_matches('/');
                                let szip = if snorm.starts_with("word/") {
                                    snorm.to_string()
                                } else {
                                    format!("word/{snorm}")
                                };
                                if let Ok(mbytes) = read_zip_bytes(&mut archive, &szip) {
                                    let ext = Path::new(&szip)
                                        .extension()
                                        .and_then(|s| s.to_str())
                                        .map(|s| s.to_ascii_lowercase())
                                        .filter(|s| !s.is_empty())
                                        .unwrap_or_else(|| "png".to_string());
                                    let new_num = merged_media.len() + 1;
                                    let new_name = format!("image{new_num}.{ext}");
                                    let nr = new_sub_rels.add(
                                        &srel.rel_type,
                                        &format!("media/{new_name}"),
                                        false,
                                    );
                                    merged_media.push((new_name, mbytes));
                                    if !merged_media_exts.contains(&ext) {
                                        merged_media_exts.push(ext);
                                    }
                                    sub_remap.insert(srel.id.clone(), nr);
                                }
                            }
                        }
                        if !sub_remap.is_empty()
                            && let Ok(part_str) = std::str::from_utf8(&part_bytes)
                        {
                            part_bytes = remap_rids_in_xml(part_str, &sub_remap).into_bytes();
                        }
                        if !new_sub_rels.entries.is_empty() {
                            preserved_extra_parts.push((
                                format!("word/_rels/{new_filename}.rels"),
                                new_sub_rels.to_xml().into_bytes(),
                            ));
                        }
                    }
                    if (!style_remap.is_empty() || !num_id_remap.is_empty())
                        && let Ok(part_str) = std::str::from_utf8(&part_bytes)
                    {
                        let mut updated = part_str.to_string();
                        if !style_remap.is_empty() {
                            updated = remap_tag_attr_in_xml(
                                &updated,
                                &["w:pStyle", "w:rStyle", "w:tblStyle"],
                                "w:val",
                                &style_remap,
                            );
                        }
                        if !num_id_remap.is_empty() {
                            updated = remap_tag_attr_in_xml(
                                &updated,
                                &["w:numId"],
                                "w:val",
                                &num_id_remap,
                            );
                        }
                        part_bytes = updated.into_bytes();
                    }
                    preserved_extra_parts.push((new_zip_path.clone(), part_bytes));
                    let ct = if is_hdr {
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.header+xml"
                    } else {
                        "application/vnd.openxmlformats-officedocument.wordprocessingml.footer+xml"
                    };
                    preserved_overrides.push((format!("/{new_zip_path}"), ct.to_string()));
                }
            } else {
                // Preserve non-header/non-image document parts such as word/settings.xml,
                // word/fontTable.xml, word/theme/theme1.xml, etc.
                if let Some(existing_rid) = preserved_rel_types.get(&rel.rel_type) {
                    rid_remap.insert(rel.id.clone(), existing_rid.clone());
                } else if let Ok(bytes) = read_zip_bytes(&mut archive, &zip_path) {
                    let target_rel = zip_path
                        .strip_prefix("word/")
                        .unwrap_or(&zip_path)
                        .to_string();
                    if preserved_zip_paths.insert(zip_path.clone()) {
                        let new_rid = merged_rels.add(&rel.rel_type, &target_rel, false);
                        preserved_rel_types.insert(rel.rel_type.clone(), new_rid.clone());
                        rid_remap.insert(rel.id.clone(), new_rid);
                        preserved_extra_parts.push((zip_path.clone(), bytes));
                        let part_name = format!("/{zip_path}");
                        let ct = src_ct_overrides
                            .get(&part_name)
                            .cloned()
                            .unwrap_or_else(|| {
                                default_part_content_type(&rel.rel_type).to_string()
                            });
                        preserved_overrides.push((part_name, ct));
                        let sub_rels_path = format!("word/_rels/{target_rel}.rels");
                        if let Ok(sub_bytes) = read_zip_bytes(&mut archive, &sub_rels_path)
                            && preserved_zip_paths.insert(sub_rels_path.clone())
                        {
                            preserved_extra_parts.push((sub_rels_path, sub_bytes));
                        }
                    }
                }
            }
        }

        let mut remapped_body = remap_rids_in_xml(&body_inner, &rid_remap);
        if !style_remap.is_empty() {
            remapped_body = remap_tag_attr_in_xml(
                &remapped_body,
                &["w:pStyle", "w:rStyle", "w:tblStyle"],
                "w:val",
                &style_remap,
            );
        }
        if !fn_id_remap.is_empty() {
            remapped_body = remap_tag_attr_in_xml(
                &remapped_body,
                &["w:footnoteReference"],
                "w:id",
                &fn_id_remap,
            );
        }
        if !en_id_remap.is_empty() {
            remapped_body = remap_tag_attr_in_xml(
                &remapped_body,
                &["w:endnoteReference"],
                "w:id",
                &en_id_remap,
            );
        }
        if !num_id_remap.is_empty() {
            remapped_body =
                remap_tag_attr_in_xml(&remapped_body, &["w:numId"], "w:val", &num_id_remap);
        }
        let remapped_sect = remap_rids_in_xml(&sect_pr, &rid_remap);
        doc_fragments.push((remapped_body, remapped_sect, has_internal_sect));
    }

    if let Some(fn_state) = merged_footnotes {
        merged_rels.add(&fn_state.rel_type, "footnotes.xml", false);
        preserved_extra_parts.push((
            "word/footnotes.xml".to_string(),
            fn_state.to_xml().into_bytes(),
        ));
        preserved_overrides.push(("/word/footnotes.xml".to_string(), fn_state.content_type));
        if !fn_state.sub_rels.entries.is_empty() {
            preserved_extra_parts.push((
                "word/_rels/footnotes.xml.rels".to_string(),
                fn_state.sub_rels.to_xml().into_bytes(),
            ));
        }
    }
    if let Some(en_state) = merged_endnotes {
        merged_rels.add(&en_state.rel_type, "endnotes.xml", false);
        preserved_extra_parts.push((
            "word/endnotes.xml".to_string(),
            en_state.to_xml().into_bytes(),
        ));
        preserved_overrides.push(("/word/endnotes.xml".to_string(), en_state.content_type));
        if !en_state.sub_rels.entries.is_empty() {
            preserved_extra_parts.push((
                "word/_rels/endnotes.xml.rels".to_string(),
                en_state.sub_rels.to_xml().into_bytes(),
            ));
        }
    }
    if let Some(num_state) = merged_numbering {
        merged_rels.add(&num_state.rel_type, "numbering.xml", false);
        preserved_extra_parts.push((
            "word/numbering.xml".to_string(),
            num_state.to_xml().into_bytes(),
        ));
        preserved_overrides.push(("/word/numbering.xml".to_string(), num_state.content_type));
    }

    // Black-box Stata 19.5: under default/first/own `headsrc`, merged sections between docs and
    // the trailing section inherit doc 0's `w:pgNumType w:fmt` (default `"decimal"`) without
    // injecting `w:pgNumType` onto doc 0's pre-existing internal sections; `headsrc(last)` leaves
    // the single merged section's `w:pgNumType` untouched unless `pgnumrestart` is requested.
    let doc0_pgnum_fmt = doc_fragments
        .first()
        .and_then(|(b, s, _)| {
            extract_xml_element(b, "w:pgNumType")
                .or_else(|| extract_xml_element(s, "w:pgNumType"))
                .and_then(|el| extract_xml_attr(&el, "w:fmt"))
        })
        .unwrap_or_else(|| "decimal".to_string());
    let propagate_pgnum = headsrc == MergeSourcePolicy::First || pgnumrestart;

    let mut merged_body = String::new();
    let mut final_sect_pr = default_sect_pr.to_string();
    for (idx, (frag_body, frag_sect, _has_int)) in doc_fragments.into_iter().enumerate() {
        let body_piece = if pgnumrestart || (idx > 0 && propagate_pgnum) {
            apply_pgnum_to_body_sections(&frag_body, &doc0_pgnum_fmt, pgnumrestart)
        } else {
            frag_body
        };
        merged_body.push_str(&body_piece);
        if idx < last_idx {
            if headsrc == MergeSourcePolicy::Last {
                if pagebreak_between {
                    merged_body.push_str(r#"<w:p><w:r><w:br w:type="page"/></w:r></w:p>"#);
                }
            } else {
                let sep_sect = if propagate_pgnum {
                    set_sect_pr_pgnum(&frag_sect, &doc0_pgnum_fmt, pgnumrestart)
                } else {
                    frag_sect
                };
                merged_body.push_str(&format!("<w:p><w:pPr>{sep_sect}</w:pPr></w:p>"));
            }
        } else {
            final_sect_pr = if propagate_pgnum {
                set_sect_pr_pgnum(&frag_sect, &doc0_pgnum_fmt, pgnumrestart)
            } else {
                frag_sect
            };
        }
    }

    let root_attrs = format_root_ns_attrs(&root_ns, &ignorable_prefixes);
    let full_doc_xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><w:document{root_attrs}><w:body>{merged_body}{final_sect_pr}</w:body></w:document>"#
    );

    merged_media_exts.sort();
    merged_media_exts.dedup();
    let mut ct = String::from(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/>"#,
    );
    for ext in &merged_media_exts {
        ct.push_str(&format!(
            r#"<Default Extension="{}" ContentType="{}"/>"#,
            xml_escape_attr(ext),
            media_content_type(ext)
        ));
    }
    ct.push_str(
        r#"<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/><Override PartName="/word/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.styles+xml"/>"#,
    );
    for (part, ctype) in &preserved_overrides {
        ct.push_str(&format!(
            r#"<Override PartName="{}" ContentType="{}"/>"#,
            xml_escape_attr(part),
            xml_escape_attr(ctype)
        ));
    }
    ct.push_str("</Types>");

    let root_rels = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let doc_rels_xml = merged_rels.to_xml();
    let styles_bytes = first_styles_xml.unwrap_or_else(|| minimal_styles_xml().as_bytes().to_vec());

    let mut buf = Cursor::new(Vec::new());
    {
        let mut zw = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        let write_part = |zw: &mut zip::ZipWriter<&mut Cursor<Vec<u8>>>,
                          name: &str,
                          data: &[u8]|
         -> Result<(), SessionError> {
            zw.start_file(name, opts)
                .map_err(|e| SessionError::runtime(603, format!("docx zip error: {e}")))?;
            zw.write_all(data)
                .map_err(|e| SessionError::runtime(603, format!("docx zip write error: {e}")))
        };
        write_part(&mut zw, "[Content_Types].xml", ct.as_bytes())?;
        write_part(&mut zw, "_rels/.rels", root_rels.as_bytes())?;
        write_part(&mut zw, "word/document.xml", full_doc_xml.as_bytes())?;
        write_part(
            &mut zw,
            "word/_rels/document.xml.rels",
            doc_rels_xml.as_bytes(),
        )?;
        write_part(&mut zw, "word/styles.xml", &styles_bytes)?;
        for (part_path, data) in &preserved_extra_parts {
            write_part(&mut zw, part_path, data)?;
        }
        for (name, data) in &merged_media {
            write_part(&mut zw, &format!("word/media/{name}"), data)?;
        }
        zw.finish()
            .map_err(|e| SessionError::runtime(603, format!("docx zip finish error: {e}")))?;
    }
    Ok(buf.into_inner())
}

fn read_zip_string(
    archive: &mut zip::ZipArchive<Cursor<&Vec<u8>>>,
    name: &str,
) -> Result<String, SessionError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|e| SessionError::runtime(198, format!("docx missing {name}: {e}")))?;
    let mut s = String::new();
    entry
        .read_to_string(&mut s)
        .map_err(|e| SessionError::runtime(198, format!("docx unreadable {name}: {e}")))?;
    Ok(s)
}

fn read_zip_bytes(
    archive: &mut zip::ZipArchive<Cursor<&Vec<u8>>>,
    name: &str,
) -> Result<Vec<u8>, SessionError> {
    let mut entry = archive
        .by_name(name)
        .map_err(|e| SessionError::runtime(198, format!("docx missing {name}: {e}")))?;
    let mut b = Vec::new();
    entry
        .read_to_end(&mut b)
        .map_err(|e| SessionError::runtime(198, format!("docx unreadable {name}: {e}")))?;
    Ok(b)
}

fn split_document_body(xml: &str) -> Result<(String, Option<String>), SessionError> {
    let body_open = xml
        .find("<w:body")
        .ok_or_else(|| SessionError::runtime(198, "docx missing <w:body>"))?;
    let body_gt = xml[body_open..]
        .find('>')
        .ok_or_else(|| SessionError::runtime(198, "malformed <w:body>"))?;
    let inner_start = body_open + body_gt + 1;
    let body_close = xml
        .rfind("</w:body>")
        .ok_or_else(|| SessionError::runtime(198, "docx missing </w:body>"))?;
    if body_close < inner_start {
        return Err(SessionError::runtime(198, "malformed <w:body>"));
    }
    let inner = &xml[inner_start..body_close];
    let trimmed_end = inner.trim_end();
    if let Some(sect_end) = trimmed_end.strip_suffix("</w:sectPr>")
        && let Some(sect_start) = sect_end.rfind("<w:sectPr")
    {
        let before = &trimmed_end[..sect_start];
        let sect = &trimmed_end[sect_start..];
        return Ok((before.to_string(), Some(sect.to_string())));
    }
    Ok((inner.to_string(), None))
}

fn parse_rels_xml(xml: &str) -> Vec<ExtractedRel> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while let Some(rel_idx) = xml[pos..].find("<Relationship") {
        let start = pos + rel_idx;
        let Some(gt) = xml[start..].find('>') else {
            break;
        };
        let tag = &xml[start..start + gt + 1];
        let id = extract_xml_attr(tag, "Id");
        let rel_type = extract_xml_attr(tag, "Type");
        let target = extract_xml_attr(tag, "Target");
        let external =
            extract_xml_attr(tag, "TargetMode").is_some_and(|m| m.eq_ignore_ascii_case("External"));
        if let (Some(id), Some(rel_type), Some(target)) = (id, rel_type, target) {
            out.push(ExtractedRel {
                id,
                rel_type,
                target,
                external,
            });
        }
        pos = start + gt + 1;
    }
    out
}

fn extract_xml_attr(tag: &str, attr: &str) -> Option<String> {
    let pat_dq = format!("{attr}=\"");
    if let Some(idx) = tag.find(&pat_dq) {
        let rest = &tag[idx + pat_dq.len()..];
        if let Some(end) = rest.find('"') {
            return Some(rest[..end].to_string());
        }
    }
    let pat_sq = format!("{attr}='");
    if let Some(idx) = tag.find(&pat_sq) {
        let rest = &tag[idx + pat_sq.len()..];
        if let Some(end) = rest.find('\'') {
            return Some(rest[..end].to_string());
        }
    }
    None
}

/// Single-pass attribute replacement for `r:embed`, `r:id`, and `r:link` so remapped IDs never chain.
fn remap_rids_in_xml(xml: &str, remap: &BTreeMap<String, String>) -> String {
    if remap.is_empty() {
        return xml.to_string();
    }
    let prefixes = [
        ("r:embed=\"", '"'),
        ("r:id=\"", '"'),
        ("r:link=\"", '"'),
        ("r:embed='", '\''),
        ("r:id='", '\''),
        ("r:link='", '\''),
    ];
    let mut out = String::with_capacity(xml.len());
    let mut i = 0usize;
    while i < xml.len() {
        let mut matched = None;
        for &(pat, quote) in &prefixes {
            if xml[i..].starts_with(pat) {
                matched = Some((pat, quote));
                break;
            }
        }
        if let Some((pat, quote)) = matched {
            out.push_str(pat);
            let val_start = i + pat.len();
            if let Some(end_rel) = xml[val_start..].find(quote) {
                let old_id = &xml[val_start..val_start + end_rel];
                if let Some(new_id) = remap.get(old_id) {
                    out.push_str(new_id);
                } else {
                    out.push_str(old_id);
                }
                out.push(quote);
                i = val_start + end_rel + 1;
                continue;
            }
        }
        let ch = xml[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}
