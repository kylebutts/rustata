//! Differential coverage for `import excel` / `export excel` (including native Excel date-cell
//! inference under both the 1900 and 1904 date systems) and the extended string, date, and
//! bounded-regex expression functions.
//!
//! Every `.xlsx` / `.dta` input is generated synthetically at test time (`rust_xlsxwriter`, the
//! `zip` crate for the 1904-epoch flag, and Rustata's own `.dta` writer); no spreadsheet binaries
//! are committed. Exported workbooks are compared through the decoded `.xlsx` comparator.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Read, Write};

use rust_xlsxwriter::{ExcelDateTime, Format, Formula, Workbook};
use rustata_kernel::dataset::{
    ColumnData, PackedDouble, PackedInt, PackedLong, StataDataset, StataVariable, write_dta,
};
use rustata_kernel::{StataMissing, StataSession};
use rustata_stata_test::{
    DiffCase, DifferentialEngine, GoldenStore, RustataEngine, run_case_from_env, scalar_key,
};

// ===========================================================================
// Synthetic fixtures
// ===========================================================================

/// Workbook with typed columns, awkward headers, native date/datetime cells, and an offset sheet.
fn basic_xlsx() -> Vec<u8> {
    let mut wb = Workbook::new();
    let date_fmt = Format::new().set_num_format("yyyy-mm-dd");
    let dt_fmt = Format::new().set_num_format("yyyy-mm-dd hh:mm:ss");
    {
        let ws = wb.add_worksheet();
        ws.set_name("Data").unwrap();
        let headers = [
            "id",
            "Name",
            "score",
            "When",
            "mixed",
            "Big Value",
            "2nd col",
            "",
            "dup",
            "dup",
            "stamp",
        ];
        for (c, h) in headers.iter().enumerate() {
            if !h.is_empty() {
                ws.write_string(0, c as u16, *h).unwrap();
            }
        }
        let names = ["alpha", "Beta", "", "delta é", "epsilon long text"];
        let scores = [Some(1.5), None, Some(3.25), Some(-4.0), Some(1e10)];
        let dates = [
            Some((2020, 1, 15)),
            Some((1960, 1, 1)),
            Some((1900, 3, 1)),
            Some((2000, 2, 29)),
            None,
        ];
        for r in 0..5u32 {
            let row = r + 1;
            let i = r as usize;
            ws.write_number(row, 0, f64::from(r + 1)).unwrap();
            if !names[i].is_empty() {
                ws.write_string(row, 1, names[i]).unwrap();
            }
            if let Some(s) = scores[i] {
                ws.write_number(row, 2, s).unwrap();
            }
            if let Some((y, m, d)) = dates[i] {
                let dt = ExcelDateTime::from_ymd(y, m, d).unwrap();
                ws.write_datetime_with_format(row, 3, &dt, &date_fmt)
                    .unwrap();
            }
            match r {
                0 => {
                    ws.write_number(row, 4, 1.0).unwrap();
                }
                1 => {
                    ws.write_string(row, 4, "two").unwrap();
                }
                2 => {
                    ws.write_number(row, 4, 3.5).unwrap();
                }
                3 => {}
                _ => {
                    ws.write_string(row, 4, "five").unwrap();
                }
            }
            ws.write_number(row, 5, [100.0, 200.0, 300.0, 400.0, 70000.0][i])
                .unwrap();
            ws.write_number(row, 6, f64::from(r + 1) / 10.0).unwrap();
            ws.write_number(row, 7, f64::from(r + 1)).unwrap();
            ws.write_string(row, 8, ["a", "b", "c", "d", "e"][i])
                .unwrap();
            ws.write_number(row, 9, f64::from(9 - r)).unwrap();
            let dt = ExcelDateTime::from_ymd(2020, 1, 15 + r as u8)
                .unwrap()
                .and_hms(13, 45, 30)
                .unwrap();
            ws.write_datetime_with_format(row, 10, &dt, &dt_fmt)
                .unwrap();
        }
    }
    {
        let ws = wb.add_worksheet();
        ws.set_name("Other").unwrap();
        ws.write_string(2, 1, "x").unwrap();
        ws.write_string(2, 2, "Y Var").unwrap();
        ws.write_string(2, 3, "z").unwrap();
        for r in 0..4u32 {
            ws.write_number(3 + r, 1, f64::from(r + 1)).unwrap();
            ws.write_number(3 + r, 2, f64::from(r) * 2.5).unwrap();
            ws.write_string(3 + r, 3, ["p", "q", "r", "s"][r as usize])
                .unwrap();
        }
    }
    wb.save_to_buffer().unwrap()
}

/// Header-sanitization edge cases, integer/double/boolean inference, an empty row, an offset
/// sheet with a gap column, and a sheet of numbers stored under a text header.
fn edge_xlsx() -> Vec<u8> {
    let mut wb = Workbook::new();
    {
        let ws = wb.add_worksheet();
        ws.set_name("Edge").unwrap();
        let headers = [
            "2020",
            "a-b",
            "x.y",
            "Été",
            "this is a very long header name exceeding thirty two chars",
            "in",
            "_n",
            "  spaced  ",
            "UPPER",
            "MiXeD",
            "123abc",
            "byte",
            "nums",
            "big",
            "flag",
        ];
        for (c, h) in headers.iter().enumerate() {
            ws.write_string(0, c as u16, *h).unwrap();
        }
        let nums = [
            1.0 / 3.0,
            123_456_789.123,
            1e20,
            1e-5,
            -0.5,
            1_234_567_890_123_456_789.0,
            0.0,
            2.5e-10,
            100_000.0,
            123_456.7,
        ];
        let big = [1.0, 2.0, 3e9, 4.0, 5.0, 6.0, 7.0, 8.0, 9.0, 10.0];
        for (i, v) in nums.iter().enumerate() {
            if i == 3 {
                continue; // fully empty row inside the used range
            }
            let row = i as u32 + 1;
            for c in 0..12u16 {
                ws.write_number(row, c, f64::from(c) + f64::from(row))
                    .unwrap();
            }
            ws.write_number(row, 12, *v).unwrap();
            ws.write_number(row, 13, big[i]).unwrap();
            ws.write_boolean(row, 14, i % 2 == 0).unwrap();
        }
    }
    {
        let ws = wb.add_worksheet();
        ws.set_name("Offset").unwrap();
        ws.write_string(2, 2, "first").unwrap();
        ws.write_string(2, 3, "second").unwrap();
        ws.write_string(2, 5, "fourth").unwrap();
        for r in 0..3u32 {
            ws.write_number(3 + r, 2, f64::from(r) + 0.5).unwrap();
            ws.write_string(3 + r, 3, ["u", "v", "w"][r as usize])
                .unwrap();
            ws.write_number(3 + r, 5, f64::from(r) * 100.0).unwrap();
        }
    }
    {
        let ws = wb.add_worksheet();
        ws.set_name("Strnum").unwrap();
        ws.write_string(0, 0, "s").unwrap();
        let nums = [
            1.0 / 3.0,
            123_456_789.123,
            1e20,
            1e-5,
            -0.5,
            1_234_567_890_123_456_789.0,
            0.0,
            2.5e-10,
            100_000.0,
            123_456.7,
            2.0 / 3.0,
            1e15,
            1e16,
            12_345_678_901.5,
        ];
        for (i, v) in nums.iter().enumerate() {
            ws.write_number(i as u32 + 1, 0, *v).unwrap();
        }
    }
    wb.save_to_buffer().unwrap()
}

/// Date serials around the 1900 leap-year bug (0, 59, 60, 61) and the far end of the calendar,
/// stored as plain numbers, date cells, and date-time cells.
fn dates_xlsx(epoch_1904: bool) -> Vec<u8> {
    let mut wb = Workbook::new();
    let date_fmt = Format::new().set_num_format("yyyy-mm-dd");
    let dt_fmt = Format::new().set_num_format("yyyy-mm-dd hh:mm");
    {
        let ws = wb.add_worksheet();
        ws.write_string(0, 0, "serial").unwrap();
        ws.write_string(0, 1, "d").unwrap();
        ws.write_string(0, 2, "dt").unwrap();
        let serials = [
            0.0,
            1.0,
            59.0,
            60.0,
            61.0,
            366.0,
            21_916.0,
            43_845.0,
            2_958_465.0,
        ];
        for (i, s) in serials.iter().enumerate() {
            let row = i as u32 + 1;
            ws.write_number(row, 0, *s).unwrap();
            ws.write_number_with_format(row, 1, *s, &date_fmt).unwrap();
            ws.write_number_with_format(row, 2, *s + 0.75, &dt_fmt)
                .unwrap();
        }
    }
    let bytes = wb.save_to_buffer().unwrap();
    if epoch_1904 {
        with_1904_epoch(&bytes)
    } else {
        bytes
    }
}

/// Re-zip an `.xlsx`, flagging the workbook as using the 1904 date system.
fn with_1904_epoch(bytes: &[u8]) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
    let mut out = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        for i in 0..archive.len() {
            let mut file = archive.by_index(i).unwrap();
            let name = file.name().unwrap().to_string();
            let mut content = Vec::new();
            file.read_to_end(&mut content).unwrap();
            if name == "xl/workbook.xml" {
                let text = String::from_utf8(content).unwrap();
                let patched = if text.contains("<workbookPr") {
                    text.replacen("<workbookPr", "<workbookPr date1904=\"1\"", 1)
                } else {
                    text.replacen("<sheets>", "<workbookPr date1904=\"1\"/><sheets>", 1)
                };
                content = patched.into_bytes();
            }
            let opts = zip::write::SimpleFileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file(name, opts).unwrap();
            writer.write_all(&content).unwrap();
        }
        writer.finish().unwrap();
    }
    out.into_inner()
}

/// Every built-in Excel date/time number format, assorted custom formats (date, time,
/// date-time, duration, and non-date), and boolean/date cells mixed into text columns.
fn number_formats_xlsx() -> Vec<u8> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    let builtins: [u8; 11] = [14, 15, 16, 17, 18, 19, 20, 21, 22, 45, 46];
    let customs = [
        "dd/mm/yyyy",
        "mmm d, yyyy",
        "d-mmm-yy",
        "h:mm",
        "mm/dd/yyyy hh:mm",
        "[h]:mm:ss",
        "dddd, mmmm dd, yyyy",
        "yyyy",
        "mmmm yyyy",
        "hh:mm AM/PM",
        "0.00",
        "#,##0",
        "0%",
    ];
    let mut col = 0u16;
    for id in builtins {
        ws.write_string(0, col, format!("b{id}")).unwrap();
        let f = Format::new().set_num_format_index(id);
        ws.write_number_with_format(1, col, 43_845.5, &f).unwrap();
        ws.write_number_with_format(2, col, 43_846.0, &f).unwrap();
        col += 1;
    }
    for (i, code) in customs.iter().enumerate() {
        ws.write_string(0, col, format!("c{i}")).unwrap();
        let f = Format::new().set_num_format(*code);
        ws.write_number_with_format(1, col, 43_845.5, &f).unwrap();
        ws.write_number_with_format(2, col, 43_846.0, &f).unwrap();
        col += 1;
    }
    ws.write_string(0, col, "boolstr").unwrap();
    ws.write_boolean(1, col, true).unwrap();
    ws.write_string(2, col, "x").unwrap();
    col += 1;
    ws.write_string(0, col, "boolnum").unwrap();
    ws.write_boolean(1, col, true).unwrap();
    ws.write_number(2, col, 2.5).unwrap();
    col += 1;
    ws.write_string(0, col, "boolonly").unwrap();
    ws.write_boolean(1, col, true).unwrap();
    ws.write_boolean(2, col, false).unwrap();
    col += 1;
    ws.write_string(0, col, "timestr").unwrap();
    ws.write_number_with_format(1, col, 0.5, &Format::new().set_num_format("hh:mm:ss"))
        .unwrap();
    ws.write_string(2, col, "y").unwrap();
    col += 1;
    ws.write_string(0, col, "b14str").unwrap();
    ws.write_number_with_format(1, col, 43_845.0, &Format::new().set_num_format_index(14))
        .unwrap();
    ws.write_string(2, col, "z").unwrap();
    col += 1;
    // Built-in *numeric* number formats map to fixed display formats; custom codes do not.
    let numeric_builtins: [u8; 20] = [
        1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 37, 38, 39, 40, 41, 48, 49,
    ];
    for id in numeric_builtins {
        ws.write_string(0, col, format!("n{id}")).unwrap();
        let f = Format::new().set_num_format_index(id);
        ws.write_number_with_format(1, col, 1_234.5, &f).unwrap();
        ws.write_number_with_format(2, col, -3.0, &f).unwrap();
        col += 1;
    }
    ws.write_string(0, col, "n2second").unwrap();
    ws.write_number(1, col, 7.25).unwrap();
    ws.write_number_with_format(2, col, 8.0, &Format::new().set_num_format_index(2))
        .unwrap();
    col += 1;
    ws.write_string(0, col, "n2str").unwrap();
    ws.write_number_with_format(1, col, 7.25, &Format::new().set_num_format_index(2))
        .unwrap();
    ws.write_string(2, col, "w").unwrap();
    wb.save_to_buffer().unwrap()
}

/// Date-column classification: fractional `%td`, date-time with integral values, plain numbers
/// mixed with dates, times, and millisecond date-times.
fn date_classes_xlsx() -> Vec<u8> {
    let mut wb = Workbook::new();
    let date_fmt = Format::new().set_num_format("yyyy-mm-dd");
    let dt_fmt = Format::new().set_num_format("yyyy-mm-dd hh:mm");
    let time_fmt = Format::new().set_num_format("hh:mm:ss");
    let ms_fmt = Format::new().set_num_format("yyyy-mm-dd hh:mm:ss.000");
    let builtin_date = Format::new().set_num_format_index(14);
    let ws = wb.add_worksheet();
    let headers = [
        "d_frac", "dt_int", "mix_dn", "mix_ds", "time", "dt_ms", "bi14", "mix_nd",
    ];
    for (c, h) in headers.iter().enumerate() {
        ws.write_string(0, c as u16, *h).unwrap();
    }
    ws.write_number_with_format(1, 0, 43_845.75, &date_fmt)
        .unwrap();
    ws.write_number_with_format(2, 0, 43_846.0, &date_fmt)
        .unwrap();
    ws.write_number_with_format(1, 1, 43_845.0, &dt_fmt)
        .unwrap();
    ws.write_number_with_format(2, 1, 43_846.0, &dt_fmt)
        .unwrap();
    ws.write_number_with_format(1, 2, 43_845.0, &date_fmt)
        .unwrap();
    ws.write_number(2, 2, 5.0).unwrap();
    ws.write_number_with_format(1, 3, 43_845.0, &date_fmt)
        .unwrap();
    ws.write_string(2, 3, "x").unwrap();
    ws.write_number_with_format(1, 4, 0.5, &time_fmt).unwrap();
    ws.write_number_with_format(2, 4, 0.25, &time_fmt).unwrap();
    ws.write_number_with_format(1, 5, 43_845.123_456_789, &ms_fmt)
        .unwrap();
    ws.write_number_with_format(2, 5, 43_845.500_000_4, &ms_fmt)
        .unwrap();
    ws.write_number_with_format(1, 6, 43_845.0, &builtin_date)
        .unwrap();
    ws.write_number_with_format(2, 6, 43_846.0, &builtin_date)
        .unwrap();
    ws.write_number(1, 7, 7.0).unwrap();
    ws.write_number_with_format(2, 7, 43_845.0, &date_fmt)
        .unwrap();
    wb.save_to_buffer().unwrap()
}

fn dta_bytes(ds: &StataDataset) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture.dta");
    write_dta(ds, &path).unwrap();
    fs::read(&path).unwrap()
}

/// Dataset with a value-labeled variable, `%td`/`%tc`/`%tm` dates around the 1900 leap-year
/// bug, an extended missing value, variable labels, and an empty string.
fn labeled_dta() -> Vec<u8> {
    let long = |v: Option<i32>| match v {
        Some(x) => PackedLong::finite(x),
        None => PackedLong::MISSING_DOT,
    };
    let mut ds = StataDataset::with_obs(5);
    ds.add_variable(StataVariable::with_metadata(
        "grp",
        Some("Group label".to_string()),
        "%8.0g",
        Some("grplbl".to_string()),
        ColumnData::Long(
            vec![
                long(Some(1)),
                long(Some(2)),
                long(Some(3)),
                long(None),
                long(Some(1)),
            ]
            .into(),
        ),
    ))
    .unwrap();
    ds.add_variable(StataVariable::with_metadata(
        "d",
        Some("A date".to_string()),
        "%td",
        None,
        ColumnData::Long(
            vec![
                long(Some(21_929)),
                long(Some(-21_915)),
                long(Some(-21_856)),
                long(Some(-21_855)),
                long(None),
            ]
            .into(),
        ),
    ))
    .unwrap();
    ds.add_variable(StataVariable::with_metadata(
        "d2",
        None,
        "%tdDD/NN/CCYY",
        None,
        ColumnData::Long((0..5).map(|v| long(Some(v))).collect()),
    ))
    .unwrap();
    ds.add_variable(StataVariable::with_metadata(
        "tc",
        None,
        "%tc",
        None,
        ColumnData::Double(
            vec![
                PackedDouble::finite(1_894_715_130_000.0),
                PackedDouble::finite(0.0),
                PackedDouble::finite(86_400_000.0 * 365.0),
                PackedDouble::finite(64_800_000.0),
                PackedDouble::MISSING_DOT,
            ]
            .into(),
        ),
    ))
    .unwrap();
    ds.add_variable(StataVariable::with_metadata(
        "mo",
        None,
        "%tm",
        None,
        ColumnData::Int(
            vec![
                PackedInt::finite(720),
                PackedInt::finite(721),
                PackedInt::finite(0),
                PackedInt::finite(-1),
                PackedInt::finite(5),
            ]
            .into(),
        ),
    ))
    .unwrap();
    ds.add_variable(StataVariable::with_metadata(
        "x",
        Some("Value of x".to_string()),
        "%9.2f",
        None,
        ColumnData::Double(
            vec![
                PackedDouble::finite(1.234),
                PackedDouble::missing(StataMissing::parse_tag(".b").unwrap()),
                PackedDouble::finite(-5.5),
                PackedDouble::finite(1e10),
                PackedDouble::finite(0.0),
            ]
            .into(),
        ),
    ))
    .unwrap();
    ds.add_variable(StataVariable::with_metadata(
        "s",
        Some("Some text".to_string()),
        "%9s",
        None,
        ColumnData::fixed_strings(5, ["a", "", "ccc", "dd", "e e"]),
    ))
    .unwrap();
    let mut labels = BTreeMap::new();
    labels.insert(1, "One".to_string());
    labels.insert(2, "Two".to_string());
    ds.define_value_label("grplbl", labels);
    dta_bytes(&ds)
}

/// Strings for the regex tests plus ICU replacement templates (`$n` references live in data so
/// no do-file macro expansion can touch them).
fn regex_dta() -> Vec<u8> {
    let subjects = [
        "abc123",
        "xyz",
        "ABC9def",
        "héllo42",
        "2020-01-15",
        "",
        "a1b2c3",
        "Straße 12",
        "9xy8z7",
        "no digits here",
    ];
    let reps = [
        "$2$1", "$2$1", "[$1]", "$2$1", "<$0>", "$2$1", "$2$1", "$1", "$2-$1", "$2$1",
    ];
    let width = |items: &[&str]| items.iter().map(|s| s.len()).max().unwrap_or(1) as u16;
    let mut ds = StataDataset::with_obs(subjects.len());
    ds.add_variable(StataVariable::new(
        "s",
        ColumnData::fixed_strings(width(&subjects), subjects),
    ))
    .unwrap();
    ds.add_variable(StataVariable::new(
        "rep",
        ColumnData::fixed_strings(width(&reps), reps),
    ))
    .unwrap();
    dta_bytes(&ds)
}

fn store() -> GoldenStore {
    GoldenStore::workspace_default()
}

fn scalars(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| scalar_key::scalar(n)).collect()
}

fn run(case: &DiffCase) {
    run_case_from_env(case, &store()).unwrap_or_else(|err| {
        panic!(
            "{}: Stata/SE 19.5 and Rustata must agree: {err}",
            case.case_id
        )
    });
}

// ===========================================================================
// import excel
// ===========================================================================

#[test]
fn import_excel_firstrow_type_inference_and_header_sanitization() {
    run(&DiffCase::new(
        "excel_import_firstrow_type_inference",
        "clear all\nimport excel \"basic.xlsx\", sheet(\"Data\") firstrow clear\n* @OBSERVE\n",
    )
    .with_input_file("basic.xlsx", basic_xlsx())
    .compare_dataset(true));

    run(&DiffCase::new(
        "excel_import_header_sanitization",
        "clear all\nimport excel using \"edge.xlsx\", sheet(\"Edge\") firstrow clear\n* @OBSERVE\n",
    )
    .with_input_file("edge.xlsx", edge_xlsx())
    .compare_dataset(true));

    run(&DiffCase::new(
        "excel_import_offset_sheet_column_letters",
        "clear all\nimport excel \"edge.xlsx\", sheet(\"Offset\") clear\n* @OBSERVE\n",
    )
    .with_input_file("edge.xlsx", edge_xlsx())
    .compare_dataset(true));
}

#[test]
fn import_excel_cellrange_case_dirty_guard_and_errors() {
    let script = r#"
clear all
import excel "basic.xlsx", clear
scalar k_letters = c(k)
scalar n_letters = _N
scalar a1 = A[1]
scalar c2 = C[2]
import excel "basic.xlsx", sheet("Other") cellrange(B3:D6) firstrow clear
scalar n_range = _N
scalar k_range = c(k)
scalar yvar2 = YVar[2]
scalar z4 = z[4]
capture import excel "basic.xlsx", sheet("Other")
scalar rc_dirty = _rc
capture import excel "basic.xlsx", sheet("Other") clear
scalar rc_dirty_clear = _rc
import excel "basic.xlsx", sheet("Other") cellrange(c5) clear
scalar n_c5 = _N
scalar k_c5 = c(k)
scalar v_c5 = C[1]
import excel "basic.xlsx", sheet("Other") cellrange(:C4) clear
scalar n_to_c4 = _N
scalar k_to_c4 = c(k)
import excel "basic.xlsx", sheet("Other") cellrange(B3:D3) firstrow clear
scalar n_header_only = _N
scalar k_header_only = c(k)
clear
set obs 3
gen a = _n
capture import excel "nosuch.xlsx", clear
scalar rc_nofile = _rc
scalar n_after_nofile = _N
capture import excel "basic.xlsx", sheet("Other") cellrange(zz) clear
scalar rc_badrange = _rc
scalar n_after_badrange = _N
capture import excel "basic.xlsx", sheet("Other") cellrange(A1:F9) clear
scalar rc_outside = _rc
scalar n_after_outside = _N
set obs 2
capture import excel "basic.xlsx", sheet("Nope") clear
scalar rc_nosheet = _rc
scalar n_after_nosheet = _N
capture import excel "basic.xlsx", sheet("Other") case(sideways) clear
scalar rc_badcase = _rc
import excel "basic.xlsx", sheet("Data") firstrow case(lower) clear
scalar k_lower = c(k)
capture scalar big_lower = bigvalue[5]
scalar rc_lower_name = _rc
import excel using "basic.xlsx", sheet("Data") firstrow case(upper) clear
* @OBSERVE
"#;
    run(&DiffCase::new("excel_import_cellrange_case_errors", script)
        .with_input_file("basic.xlsx", basic_xlsx())
        .compare_dataset(true)
        .require_scalars(scalars(&[
            "k_letters",
            "n_letters",
            "a1",
            "c2",
            "n_range",
            "k_range",
            "yvar2",
            "z4",
            "rc_dirty",
            "rc_dirty_clear",
            "n_c5",
            "k_c5",
            "v_c5",
            "n_to_c4",
            "k_to_c4",
            "n_header_only",
            "k_header_only",
            "rc_nofile",
            "n_after_nofile",
            "rc_badrange",
            "n_after_badrange",
            "rc_outside",
            "n_after_outside",
            "rc_nosheet",
            "n_after_nosheet",
            "rc_badcase",
            "k_lower",
            "rc_lower_name",
        ])));
}

#[test]
fn import_excel_numbers_as_text_and_allstring() {
    run(&DiffCase::new(
        "excel_import_numbers_in_text_column",
        "clear all\nimport excel \"edge.xlsx\", sheet(\"Strnum\") clear\n* @OBSERVE\n",
    )
    .with_input_file("edge.xlsx", edge_xlsx())
    .compare_dataset(true));

    run(&DiffCase::new(
        "excel_import_allstring_dates_and_numbers",
        "clear all\nimport excel \"basic.xlsx\", sheet(\"Data\") firstrow allstring clear\n* @OBSERVE\n",
    )
    .with_input_file("basic.xlsx", basic_xlsx())
    .compare_dataset(true));
}

#[test]
fn import_excel_native_date_cells_1900_and_1904_systems() {
    // Serials 0, 59, 60 (the phantom 29feb1900), and 61 exercise the 1900 leap-year bug.
    run(&DiffCase::new(
        "excel_import_native_dates_1900",
        "clear all\nimport excel \"dates.xlsx\", firstrow clear\n* @OBSERVE\n",
    )
    .with_input_file("dates.xlsx", dates_xlsx(false))
    .compare_dataset(true));

    run(&DiffCase::new(
        "excel_import_native_dates_1904",
        "clear all\nimport excel \"dates1904.xlsx\", firstrow clear\n* @OBSERVE\n",
    )
    .with_input_file("dates1904.xlsx", dates_xlsx(true))
    .compare_dataset(true));

    run(&DiffCase::new(
        "excel_import_dates_as_text_allstring",
        "clear all\nimport excel \"dates.xlsx\", allstring clear\n* @OBSERVE\n",
    )
    .with_input_file("dates.xlsx", dates_xlsx(false))
    .compare_dataset(true));
}

#[test]
fn import_excel_date_number_formats_and_column_classes() {
    run(&DiffCase::new(
        "excel_import_date_number_formats",
        "clear all\nimport excel \"formats.xlsx\", firstrow clear\n* @OBSERVE\n",
    )
    .with_input_file("formats.xlsx", number_formats_xlsx())
    .compare_dataset(true));

    run(&DiffCase::new(
        "excel_import_date_column_classes",
        "clear all\nimport excel \"classes.xlsx\", firstrow clear\n* @OBSERVE\n",
    )
    .with_input_file("classes.xlsx", date_classes_xlsx())
    .compare_dataset(true));
}

// ===========================================================================
// export excel (+ bidirectional roundtrip)
// ===========================================================================

const TYPED_EXPORT_SCRIPT: &str = r#"
clear all
set obs 5
gen int id = _n
gen double x = _n / 3
replace x = . in 2
replace x = .a in 3
gen str20 name = "n" + string(_n)
replace name = "" in 4
replace name = "héllo wörld" in 5
gen float f = _n + 0.1
gen long big = 100000 * _n
gen byte flag = mod(_n, 2)
export excel using "typed.xlsx", firstrow(variables) replace
export excel id name using "subset.xlsx" if id >= 2, sheet("S1") firstrow(variables) replace
export excel id x using "subset.xlsx", sheet("Added", modify) firstrow(variables)
export excel flag using "subset.xlsx", sheet("S1", modify)
export excel big using "subset.xlsx", sheet("Added", replace)
export excel id f using "nohead" in 2/3, replace
capture export excel using "typed.xlsx"
scalar rc_exists = _rc
capture export excel using "subset.xlsx", sheet("S1")
scalar rc_sheet_exists = _rc
capture export excel using "nosuchdir/out.xlsx", replace
scalar rc_baddir = _rc
capture export excel nosuchvar using "bad.xlsx", replace
scalar rc_novar = _rc
capture export excel using "bad.xlsx", firstrow(bogus) replace
scalar rc_badfirst = _rc
import excel "typed.xlsx", firstrow clear
* @OBSERVE
"#;

const LABELED_EXPORT_SCRIPT: &str = r#"
use "labeled.dta", clear
export excel using "lab_default.xlsx", firstrow(variables) replace
export excel using "lab_varlabels.xlsx", firstrow(varlabels) nolabel replace
export excel using "lab_missing.xlsx", missing("NA") replace
import excel "lab_default.xlsx", firstrow clear
* @OBSERVE
"#;

fn typed_export_case() -> DiffCase {
    DiffCase::new("excel_export_typed_cells_roundtrip", TYPED_EXPORT_SCRIPT)
        .capture_output_files(["typed.xlsx", "subset.xlsx", "nohead.xlsx"])
        .decode_outputs_by_extension()
        .compare_dataset(true)
        .require_scalars(scalars(&[
            "rc_exists",
            "rc_sheet_exists",
            "rc_baddir",
            "rc_novar",
            "rc_badfirst",
        ]))
}

fn labeled_export_case() -> DiffCase {
    DiffCase::new(
        "excel_export_labels_dates_missing_roundtrip",
        LABELED_EXPORT_SCRIPT,
    )
    .with_input_file("labeled.dta", labeled_dta())
    .capture_output_files(["lab_default.xlsx", "lab_varlabels.xlsx", "lab_missing.xlsx"])
    .decode_outputs_by_extension()
    .compare_dataset(true)
}

/// The Stata-written workbook recorded in an export case's golden snapshot.
fn stata_written(case_id: &str, file: &str) -> Vec<u8> {
    store()
        .load(case_id)
        .unwrap_or_else(|err| panic!("golden {case_id} must exist: {err}"))
        .observation
        .output_files
        .get(file)
        .unwrap_or_else(|| panic!("golden {case_id} must capture {file}"))
        .clone()
}

/// The Rustata-written workbook produced by running an export case on the Rustata engine.
fn rustata_written(case: &DiffCase, file: &str) -> Vec<u8> {
    let obs = RustataEngine::new()
        .execute(case)
        .unwrap_or_else(|err| panic!("Rustata must run {}: {err}", case.case_id));
    assert_eq!(obs.observed_rc, 0, "{}", case.case_id);
    obs.output_files
        .get(file)
        .unwrap_or_else(|| panic!("Rustata must write {file}"))
        .clone()
}

#[test]
fn export_excel_bidirectional_roundtrip() {
    let typed = typed_export_case();
    let labeled = labeled_export_case();
    // Each engine exports and re-imports its own workbooks; the decoded workbooks must match.
    run(&typed);
    run(&labeled);

    // Stata-written workbooks read by both engines.
    run(&DiffCase::new(
        "excel_stata_writes_rustata_reads",
        r#"
clear all
import excel "typed.xlsx", firstrow clear
scalar t_n = _N
scalar t_k = c(k)
scalar t_x2 = x[2]
scalar t_name4 = name[4]
scalar t_name5 = name[5]
scalar t_f3 = f[3]
import excel "lab_varlabels.xlsx", firstrow clear
* @OBSERVE
"#,
    )
    .require_scalars(scalars(&[
        "t_n", "t_k", "t_x2", "t_name4", "t_name5", "t_f3",
    ]))
    .with_input_file(
        "typed.xlsx",
        stata_written("excel_export_typed_cells_roundtrip", "typed.xlsx"),
    )
    .with_input_file(
        "lab_varlabels.xlsx",
        stata_written(
            "excel_export_labels_dates_missing_roundtrip",
            "lab_varlabels.xlsx",
        ),
    )
    .compare_dataset(true));

    // Rustata-written workbooks read by both engines.
    let mut script = String::from("clear all\n");
    let mut case_files = Vec::new();
    for (case, file) in [
        (&typed, "subset.xlsx"),
        (&labeled, "lab_missing.xlsx"),
        (&labeled, "lab_default.xlsx"),
    ] {
        case_files.push((file, rustata_written(case, file)));
    }
    script.push_str("import excel \"subset.xlsx\", sheet(\"Added\") firstrow clear\n");
    script.push_str("scalar added_n = _N\nscalar added_k = c(k)\n");
    script.push_str("import excel \"subset.xlsx\", sheet(\"S1\") clear\n");
    script.push_str("scalar s1_n = _N\nscalar s1_a1 = A[1]\nscalar s1_b2 = B[2]\n");
    script.push_str("import excel \"lab_missing.xlsx\", clear\n");
    script.push_str("scalar miss_f2 = F[2]\nscalar miss_a4 = A[4]\n");
    script.push_str("import excel \"lab_default.xlsx\", firstrow clear\n* @OBSERVE\n");
    let mut case = DiffCase::new("excel_rustata_writes_stata_reads", script)
        .compare_dataset(true)
        .require_scalars(scalars(&[
            "added_n", "added_k", "s1_n", "s1_a1", "s1_b2", "miss_f2", "miss_a4",
        ]));
    for (file, bytes) in case_files {
        case = case.with_input_file(file, bytes);
    }
    run(&case);
}

// ===========================================================================
// export excel into existing workbooks (sheet modify / replace preservation)
// ===========================================================================

const NS_MAIN: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_REL: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const XML_DECL: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

fn zip_parts(parts: &[(&str, String)]) -> Vec<u8> {
    let mut out = Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut out);
        let opts = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in parts {
            writer.start_file(*name, opts).unwrap();
            writer.write_all(body.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
    }
    out.into_inner()
}

fn zip_part(bytes: &[u8], name: &str) -> Option<String> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
    let mut file = archive.by_name(name).ok()?;
    let mut text = String::new();
    file.read_to_string(&mut text).unwrap();
    Some(text)
}

/// Hand-built 1904-epoch workbook: `Sheet1` has a header row, 1904 date cells, an error formula
/// `=1/0` (`#DIV/0!`), and `=SUM(A2:A3)`; `Sheet2` has an old header and a stray cell; a
/// calcChain lists both formulas.
fn workbook_1904_xlsx() -> Vec<u8> {
    let ws = |rows: &str| {
        format!(
            "{XML_DECL}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"><dimension ref=\"A1:C4\"/>\
             <sheetData>{rows}</sheetData></worksheet>"
        )
    };
    let rel = |id: &str, kind: &str, target: &str| {
        format!("<Relationship Id=\"{id}\" Type=\"{NS_REL}/{kind}\" Target=\"{target}\"/>")
    };
    let ct = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    zip_parts(&[
        (
            "[Content_Types].xml",
            format!(
                "{XML_DECL}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                 <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
                 <Override PartName=\"/xl/workbook.xml\" ContentType=\"{ct}.sheet.main+xml\"/>\
                 <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"{ct}.worksheet+xml\"/>\
                 <Override PartName=\"/xl/worksheets/sheet2.xml\" ContentType=\"{ct}.worksheet+xml\"/>\
                 <Override PartName=\"/xl/styles.xml\" ContentType=\"{ct}.styles+xml\"/>\
                 <Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"{ct}.sharedStrings+xml\"/>\
                 <Override PartName=\"/xl/calcChain.xml\" ContentType=\"{ct}.calcChain+xml\"/></Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "{XML_DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",
                rel("rId1", "officeDocument", "xl/workbook.xml")
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                "{XML_DECL}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"><workbookPr date1904=\"1\"/>\
                 <sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/>\
                 <sheet name=\"Sheet2\" sheetId=\"2\" r:id=\"rId2\"/></sheets><calcPr calcId=\"191029\"/></workbook>"
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                "{XML_DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}{}{}{}{}</Relationships>",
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
                 <name val=\"Calibri\"/></font></fonts><fills count=\"2\"><fill><patternFill patternType=\"none\"/>\
                 </fill><fill><patternFill patternType=\"gray125\"/></fill></fills><borders count=\"1\"><border>\
                 <left/><right/><top/><bottom/><diagonal/></border></borders><cellStyleXfs count=\"1\">\
                 <xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs><cellXfs count=\"2\">\
                 <xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/><xf numFmtId=\"14\" \
                 fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/></cellXfs>\
                 <cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles></styleSheet>"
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
        (
            "xl/worksheets/sheet1.xml",
            ws(
                "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\" t=\"s\"><v>1</v></c>\
                <c r=\"C1\" t=\"s\"><v>2</v></c></row>\
                <row r=\"2\"><c r=\"A2\"><v>1</v></c><c r=\"B2\" s=\"1\"><v>42383</v></c>\
                <c r=\"C2\" t=\"e\"><f>1/0</f><v>#DIV/0!</v></c></row>\
                <row r=\"3\"><c r=\"A3\"><v>2</v></c><c r=\"B3\" s=\"1\"><v>42384</v></c>\
                <c r=\"C3\"><v>5</v></c></row>\
                <row r=\"4\"><c r=\"A4\"><f>SUM(A2:A3)</f><v>3</v></c></row>",
            ),
        ),
        (
            "xl/worksheets/sheet2.xml",
            ws(
                "<row r=\"1\"><c r=\"A1\" t=\"s\"><v>3</v></c></row><row r=\"5\"><c r=\"E5\"><v>99</v></c></row>",
            ),
        ),
    ])
}

/// Standard 1900-epoch workbook (rust_xlsxwriter) with styled, formula, and date cells on three
/// sheets.
fn workbook_1900_xlsx() -> Vec<u8> {
    let mut wb = Workbook::new();
    let date_fmt = Format::new().set_num_format("yyyy-mm-dd");
    let bold = Format::new().set_bold();
    {
        let ws = wb.add_worksheet();
        ws.set_name("Data").unwrap();
        for (c, h) in ["id", "amount", "when", "note"].iter().enumerate() {
            ws.write_string_with_format(0, c as u16, *h, &bold).unwrap();
        }
        for r in 1..=4u32 {
            ws.write_number(r, 0, f64::from(r)).unwrap();
            ws.write_number(r, 1, f64::from(r) * 2.5).unwrap();
            let dt = ExcelDateTime::from_ymd(2021, 3, r as u8).unwrap();
            ws.write_datetime_with_format(r, 2, &dt, &date_fmt).unwrap();
            ws.write_string(r, 3, format!("row {r}")).unwrap();
        }
        ws.write_formula(5, 1, Formula::new("=SUM(B2:B5)").set_result("25"))
            .unwrap();
        ws.write_string(7, 5, "keep me").unwrap();
    }
    {
        let ws = wb.add_worksheet();
        ws.set_name("Notes").unwrap();
        ws.write_string(0, 0, "old note").unwrap();
        ws.write_formula(1, 0, Formula::new("=Data!B2*2").set_result("5"))
            .unwrap();
        ws.write_number(9, 3, 42.0).unwrap();
    }
    {
        let ws = wb.add_worksheet();
        ws.set_name("Untouched").unwrap();
        ws.write_string(0, 0, "x").unwrap();
        ws.write_formula(1, 0, Formula::new("=1+1").set_result("2"))
            .unwrap();
    }
    wb.save_to_buffer().unwrap()
}

const MODIFY_EXPORT_DATA: &str = r#"
clear all
set obs 3
gen double d = mdy(1, 15, 2020) + _n - 1
format d %td
gen x = _n * 1.5
gen str8 s = "new" + string(_n)
replace s = "" in 2
"#;

fn modify_1904_case() -> DiffCase {
    let script = format!(
        r#"{MODIFY_EXPORT_DATA}
export excel using "wb1904.xlsx", sheet("Sheet2", modify) firstrow(variables)
import excel "wb1904.xlsx", sheet("Sheet2") firstrow clear
scalar s2_n = _N
scalar s2_d1 = d[1]
scalar s2_d3 = d[3]
scalar s2_x2 = x[2]
scalar s2_e5 = E[4]
import excel "wb1904.xlsx", sheet("Sheet1") firstrow clear
* @OBSERVE
"#
    );
    DiffCase::new("excel_export_modify_1904_preserves_sheets", script)
        .with_input_file("wb1904.xlsx", workbook_1904_xlsx())
        .capture_output_files(["wb1904.xlsx"])
        .decode_outputs_by_extension()
        .compare_dataset(true)
        .require_scalars(scalars(&["s2_n", "s2_d1", "s2_d3", "s2_x2", "s2_e5"]))
}

fn modify_1900_case() -> DiffCase {
    let script = format!(
        r#"{MODIFY_EXPORT_DATA}
export excel x s using "wb1900.xlsx", sheet("Data", modify) cell(B3)
export excel using "wb1900.xlsx", sheet("Added", modify) firstrow(variables)
export excel d using "wb1900.xlsx", sheet("Notes", replace)
import excel "wb1900.xlsx", sheet("Notes") clear
scalar notes_n = _N
scalar notes_k = c(k)
scalar notes_a1 = A[1]
import excel "wb1900.xlsx", sheet("Added") firstrow clear
scalar added_d2 = d[2]
import excel "wb1900.xlsx", sheet("Data") firstrow clear
* @OBSERVE
"#
    );
    DiffCase::new("excel_export_modify_1900_matches_stata", script)
        .with_input_file("wb1900.xlsx", workbook_1900_xlsx())
        .capture_output_files(["wb1900.xlsx"])
        .decode_outputs_by_extension()
        .compare_dataset(true)
        .require_scalars(scalars(&["notes_n", "notes_k", "notes_a1", "added_d2"]))
}

/// `sheet("Sheet2", modify)` on a 1904-epoch workbook updates `Sheet2` (dates written as 1904
/// serials) while `Sheet1`'s formula, error cell, date cells, and the epoch flag survive; the
/// decoded workbooks of both engines agree, and Rustata's package keeps `Sheet1` verbatim.
#[test]
fn export_excel_modify_preserves_formulas_errors_and_1904_epoch() {
    let case = modify_1904_case();
    run(&case);

    let original = workbook_1904_xlsx();
    let written = rustata_written(&case, "wb1904.xlsx");
    for part in [
        "xl/worksheets/sheet1.xml",
        "xl/workbook.xml",
        "xl/calcChain.xml",
        "[Content_Types].xml",
    ] {
        assert_eq!(
            zip_part(&written, part),
            zip_part(&original, part),
            "{part} must be preserved verbatim"
        );
    }
    let mut wb: calamine::Xlsx<_> = calamine::Xlsx::new(Cursor::new(written)).unwrap();
    use calamine::Reader as _;
    let formulas = wb.worksheet_formula("Sheet1").unwrap();
    assert_eq!(
        formulas.get_value((3, 0)).map(String::as_str),
        Some("SUM(A2:A3)")
    );
    assert_eq!(formulas.get_value((1, 2)).map(String::as_str), Some("1/0"));
    let sheet1 = wb.worksheet_range("Sheet1").unwrap();
    assert!(matches!(
        sheet1.get_value((1, 2)),
        Some(calamine::Data::Error(calamine::CellErrorType::Div0))
    ));
    let sheet2 = wb.worksheet_range("Sheet2").unwrap();
    match sheet2.get_value((1, 0)) {
        Some(calamine::Data::DateTime(dt)) => assert_eq!(dt.as_f64(), 21_929.0 + 20_454.0),
        other => panic!("Sheet2!A2 must be a 1904-system date serial: {other:?}"),
    }
}

/// Modifying, adding, and replacing sheets of a standard 1900-epoch workbook matches Stata cell
/// for cell, and untouched sheets keep their formulas.
#[test]
fn export_excel_modify_add_and_replace_sheets_in_1900_workbook() {
    let case = modify_1900_case();
    run(&case);

    let original = workbook_1900_xlsx();
    let written = rustata_written(&case, "wb1900.xlsx");
    assert_eq!(
        zip_part(&written, "xl/worksheets/sheet3.xml"),
        zip_part(&original, "xl/worksheets/sheet3.xml"),
        "the untouched sheet must be preserved verbatim"
    );
    let mut wb: calamine::Xlsx<_> = calamine::Xlsx::new(Cursor::new(written)).unwrap();
    use calamine::Reader as _;
    assert_eq!(wb.sheet_names(), ["Data", "Notes", "Untouched", "Added"]);
    let data_formulas = wb.worksheet_formula("Data").unwrap();
    assert_eq!(
        data_formulas.get_value((5, 1)).map(String::as_str),
        Some("SUM(B2:B5)")
    );
    assert!(wb.worksheet_formula("Notes").unwrap().is_empty());
}

/// Hand-built 1900-epoch workbook for `keepcellfmt`: `Sheet1!A1` is a date-styled number
/// (`s="1"`, `numFmtId` 14), `B1` a bold `0.000` number and `C1` the workbook's sole shared
/// string in the same style (`s="2"`), `D1` an unstyled number; `row_ext` is appended to row 1
/// (Stata 19.5 itself cannot open a workbook with a row-level `<extLst>`: r(603)).
fn keepcellfmt_xlsx(row_ext: &str) -> Vec<u8> {
    let rel = |id: &str, kind: &str, target: &str| {
        format!("<Relationship Id=\"{id}\" Type=\"{NS_REL}/{kind}\" Target=\"{target}\"/>")
    };
    let ct = "application/vnd.openxmlformats-officedocument.spreadsheetml";
    zip_parts(&[
        (
            "[Content_Types].xml",
            format!(
                "{XML_DECL}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
                 <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
                 <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
                 <Override PartName=\"/xl/workbook.xml\" ContentType=\"{ct}.sheet.main+xml\"/>\
                 <Override PartName=\"/xl/worksheets/sheet1.xml\" ContentType=\"{ct}.worksheet+xml\"/>\
                 <Override PartName=\"/xl/styles.xml\" ContentType=\"{ct}.styles+xml\"/>\
                 <Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"{ct}.sharedStrings+xml\"/></Types>"
            ),
        ),
        (
            "_rels/.rels",
            format!(
                "{XML_DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}</Relationships>",
                rel("rId1", "officeDocument", "xl/workbook.xml")
            ),
        ),
        (
            "xl/workbook.xml",
            format!(
                "{XML_DECL}<workbook xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\">\
                 <sheets><sheet name=\"Sheet1\" sheetId=\"1\" r:id=\"rId1\"/></sheets></workbook>"
            ),
        ),
        (
            "xl/_rels/workbook.xml.rels",
            format!(
                "{XML_DECL}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\">{}{}{}</Relationships>",
                rel("rId1", "worksheet", "worksheets/sheet1.xml"),
                rel("rId2", "styles", "styles.xml"),
                rel("rId3", "sharedStrings", "sharedStrings.xml"),
            ),
        ),
        (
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
        ),
        (
            "xl/sharedStrings.xml",
            format!(
                "{XML_DECL}<sst xmlns=\"{NS_MAIN}\" count=\"1\" uniqueCount=\"1\"><si><t>only</t></si></sst>"
            ),
        ),
        (
            "xl/worksheets/sheet1.xml",
            format!(
                "{XML_DECL}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\"><dimension ref=\"A1:D1\"/>\
                 <sheetData><row r=\"1\"><c r=\"A1\" s=\"1\"><v>1</v></c><c r=\"B1\" s=\"2\"><v>2.5</v></c>\
                 <c r=\"C1\" s=\"2\" t=\"s\"><v>0</v></c><c r=\"D1\"><v>3</v></c>{row_ext}</row>\
                 </sheetData></worksheet>"
            ),
        ),
    ])
}

const KEEP_ROW_EXT: &str = "<extLst><ext uri=\"{6F2A1C4E-0000-4000-8000-525553544154}\"/></extLst>";

fn keepcellfmt_case(row_ext: &str) -> DiffCase {
    let script = r#"
clear all
set obs 1
gen double x = 10
gen double f = 3.25
format f %9.2f
gen double d = mdy(1, 15, 2020)
format d %td
gen str8 s = "new"
export excel x f s using "keep.xlsx", sheet("Sheet1", modify) cell(A1) keepcellfmt
export excel d using "keep.xlsx", sheet("Sheet1", modify) cell(D1) keepcellfmt
export excel x f s using "plain.xlsx", sheet("Sheet1", modify) cell(A1)
import excel "keep.xlsx", sheet("Sheet1") clear
* @OBSERVE
"#;
    DiffCase::new("excel_export_keepcellfmt_keeps_target_styles", script)
        .with_input_file("keep.xlsx", keepcellfmt_xlsx(row_ext))
        .with_input_file("plain.xlsx", keepcellfmt_xlsx(row_ext))
        .capture_output_files(["keep.xlsx", "plain.xlsx"])
        .decode_outputs_by_extension()
        .compare_dataset(true)
}

/// Under `keepcellfmt` a non-date number keeps the overwritten
/// cell's style (so `A1` still decodes as a date in both engines' workbooks, while without the
/// option it is a plain number); a date takes its date style; strings keep the cell's style
/// either way. Rustata's surgical writer keeps the exact `s` indices and `<sst count>` still
/// counts the actual references after the sole string is replaced; on a workbook whose row 1
/// carries an `<extLst>` (which Stata cannot open) the extension survives the row rewrite.
#[test]
fn export_excel_keepcellfmt_keeps_target_styles_and_row_extensions() {
    run(&keepcellfmt_case(""));

    let case = keepcellfmt_case(KEEP_ROW_EXT);
    let keep = rustata_written(&case, "keep.xlsx");
    let sheet = zip_part(&keep, "xl/worksheets/sheet1.xml").unwrap();
    for cell in [
        "<c r=\"A1\" s=\"1\"><v>10</v></c>",
        "<c r=\"B1\" s=\"2\"><v>3.25</v></c>",
        "<c r=\"C1\" s=\"2\" t=\"s\"><v>1</v></c>",
    ] {
        assert!(sheet.contains(cell), "{cell} missing from {sheet}");
    }
    assert!(sheet.contains(&format!("{KEEP_ROW_EXT}</row>")), "{sheet}");
    let sst = zip_part(&keep, "xl/sharedStrings.xml").unwrap();
    assert!(sst.contains(" count=\"1\" uniqueCount=\"2\""), "{sst}");

    let plain = rustata_written(&case, "plain.xlsx");
    let sheet = zip_part(&plain, "xl/worksheets/sheet1.xml").unwrap();
    assert!(sheet.contains("<c r=\"A1\"><v>10</v></c>"), "{sheet}");
    assert!(
        sheet.contains("<c r=\"C1\" s=\"2\" t=\"s\"><v>1</v></c>"),
        "{sheet}"
    );
    assert!(sheet.contains(&format!("{KEEP_ROW_EXT}</row>")), "{sheet}");
    let mut wb: calamine::Xlsx<_> = calamine::Xlsx::new(Cursor::new(plain)).unwrap();
    use calamine::Reader as _;
    assert_eq!(
        wb.worksheet_range("Sheet1").unwrap().get_value((0, 0)),
        Some(&calamine::Data::Float(10.0))
    );
}

/// Row-level markup that is not an element: a processing instruction whose quoted `>` is not
/// its end, and comments holding end-tag text.
const ROW_MARKUP: &str = "<?custom-pi attr=\">\"?><!-- </extLst> --><!-- </row> -->";

/// A row-level `<extLst>` nesting another `<extLst>`.
const NESTED_ROW_EXT: &str =
    "<extLst><ext uri=\"urn:test\"><extLst><item val=\"1\"/></extLst></ext></extLst>";

/// A row carrying a processing instruction and comments is modified as
/// Stata 19.5 modifies it (both engines open and rewrite the workbook; cells and styles match),
/// and Rustata keeps that markup verbatim in the rewritten row. A row-level `<extLst>` nesting
/// another `<extLst>` (which Stata cannot open at all) survives the rewrite verbatim too.
#[test]
fn export_excel_modify_keeps_row_level_markup_and_nested_extensions() {
    let mut case = keepcellfmt_case(ROW_MARKUP);
    case.case_id = "excel_export_modify_row_level_markup".to_string();
    run(&case);

    let nested = format!("{ROW_MARKUP}{NESTED_ROW_EXT}");
    for row_ext in [ROW_MARKUP, nested.as_str()] {
        let case = keepcellfmt_case(row_ext);
        for (file, a1) in [
            ("keep.xlsx", "<c r=\"A1\" s=\"1\"><v>10</v></c>"),
            ("plain.xlsx", "<c r=\"A1\"><v>10</v></c>"),
        ] {
            let written = rustata_written(&case, file);
            let sheet = zip_part(&written, "xl/worksheets/sheet1.xml").unwrap();
            assert!(sheet.contains(&format!("{row_ext}</row>")), "{sheet}");
            assert_eq!(sheet.matches(row_ext).count(), 1, "{sheet}");
            for cell in [a1, "<c r=\"C1\" s=\"2\" t=\"s\"><v>1</v></c>"] {
                assert!(sheet.contains(cell), "{cell} missing from {sheet}");
            }
            let mut wb: calamine::Xlsx<_> = calamine::Xlsx::new(Cursor::new(written)).unwrap();
            use calamine::Reader as _;
            let range = wb.worksheet_range("Sheet1").unwrap();
            assert_eq!(
                range.get_value((0, 2)),
                Some(&calamine::Data::String("new".to_string())),
                "{file}"
            );
        }
    }
}

// ===========================================================================
// Extended expression functions
// ===========================================================================

#[test]
fn string_and_conversion_functions() {
    let script = r#"
clear all
set obs 14
gen str40 s = ""
replace s = "12" in 1
replace s = " 12 " in 2
replace s = "1e3" in 3
replace s = "1d3" in 4
replace s = "-.5" in 5
replace s = "5." in 6
replace s = ".a" in 7
replace s = "abc" in 8
replace s = "1,000" in 9
replace s = "  the  quick   brown  fox  " in 10
replace s = "héllo wörld" in 11
replace s = "aaa" in 12
replace s = "0x10" in 13
gen double r = real(s)
gen str40 sub_all = subinstr(s, " ", "_", .)
gen str40 sub_one = subinstr(s, " ", "_", 1)
gen str40 sub_aa = subinstr(s, "aa", "b", .)
gen str40 sub_zero = subinstr(s, "a", "X", 0)
gen str40 sub_empty = subinstr(s, "", "X", .)
gen str40 w1 = word(s, 1)
gen str40 w2 = word(s, 2)
gen str40 wlast = word(s, -1)
gen str40 w0 = word(s, 0)
gen str40 w9 = word(s, 9)
gen byte wc = wordcount(s)
gen str40 lt = strltrim(s)
gen str40 rt = strrtrim(s)
gen str40 it = stritrim(s)
gen str40 us1 = usubstr(s, 2, 3)
gen str40 us2 = usubstr(s, -3, .)
gen str40 us3 = usubstr(s, 0, 2)
gen str40 us4 = usubstr(s, 2, 0)
gen int ul = ustrlen(s)
gen int bl = strlen(s)
gen double x = .
replace x = 1/3 in 1
replace x = 123456789 in 2
replace x = 12345.6789 in 3
replace x = 1.2345e-5 in 4
replace x = -2.5 in 5
replace x = 1e300 in 6
replace x = 0 in 7
replace x = .a in 8
replace x = 21929 in 9
replace x = 1894715130000 in 10
replace x = 1234567.5 in 11
replace x = 0.125 in 12
replace x = 99999.95 in 13
replace x = -0.1 in 14
gen str40 sx = string(x)
gen str40 sor = strofreal(x)
gen str40 s_2f = string(x, "%9.2f")
gen str40 s_0f = string(x, "%9.0f")
gen str40 s_3e = string(x, "%10.3e")
gen str40 s_fc = string(x, "%12.2fc")
gen str40 s_5g = string(x, "%5.0g")
gen str40 s_17g = string(x, "%17.0g")
gen str40 s_lj = string(x, "%-12.0g")
gen str40 s_td = string(x, "%td")
gen str40 s_tdf = string(x, "%tdnn/dd/CCYY")
gen str40 s_tdm = string(x, "%tdMonth_dd,_CCYY")
gen str40 s_tc = string(x, "%tc")
gen str40 s_tcf = string(x, "%tcHH:MM:SS.sss")
gen str40 s_tca = string(x, "%tchh:MM_AM")
gen double r_back = real(sx)
scalar s_real_tag = real(".z")
scalar s_real_ws = real("  -3.25e-2 ")
scalar s_word_neg = word("a b c", -2)
scalar s_sor_fmt = strofreal(2/3, "%6.3f")
* @OBSERVE
"#;
    run(&DiffCase::new("expr_string_conversion_functions", script)
        .compare_dataset(true)
        .require_scalars(scalars(&[
            "s_real_tag",
            "s_real_ws",
            "s_word_neg",
            "s_sor_fmt",
        ])));
}

/// Position 0 gives an empty text, in a variable, a constant, a condition and a macro.
#[test]
fn substr_positions() {
    let script = r#"
clear all
set obs 13
gen byte from = _n - 7
gen str6 s = "abcdef"
gen strL big = s
gen str6 some = substr(s, from, 2)
gen str6 rest = substr(s, from, .)
gen str6 half = substr(s, from / 2, 3)
gen str6 cut = substr(s, 2, from + 0.7)
gen str6 of_strl = substr(big, from, 2)
gen str6 joined = substr(s + "gh", from, 3)
gen byte empty = substr(s, 0, 1) == ""
count if substr(s, from, 1) == "a"
scalar n_a = r(N)
scalar at_0 = "[" + substr("abcdef", 0, 3) + "]"
scalar at_half = "[" + substr("abcdef", -0.5, 3) + "]"
scalar at_missing = "[" + substr("abcdef", ., 3) + "]"
local m : display substr("abcdef", 0, 2)
scalar in_macro = "[`m'`=substr("abcdef", 0, 2)']"
* @OBSERVE
"#;
    run(&DiffCase::new("expr_substr_positions", script)
        .compare_dataset(true)
        .require_scalars(scalars(&[
            "n_a",
            "at_0",
            "at_half",
            "at_missing",
            "in_macro",
        ])));
}

#[test]
fn date_functions() {
    let script = r#"
clear all
set obs 20
gen str30 s = ""
gen str8 m = "DMY"
replace s = "15jan2020" in 1
replace s = "15 January 2020" in 2
replace s = "15/01/2020" in 3
replace s = "2020-01-15" in 4
replace m = "YMD" in 4
replace s = "20200115" in 5
replace m = "YMD" in 5
replace s = "Jan 15, 2020" in 6
replace m = "MDY" in 6
replace s = "15/01/99" in 7
replace m = "DM19Y" in 7
replace s = "15/01/20" in 8
replace s = "29feb2019" in 9
replace s = "29feb2020" in 10
replace s = "15sept2020" in 11
replace s = "15ja2020" in 12
replace s = "15012020" in 13
replace s = "2020-01-15 10:30" in 14
replace m = "YMD" in 14
replace s = "1/1/1" in 16
replace m = "MDY" in 16
replace s = "01mar1900" in 17
replace s = "31dec9999" in 18
replace s = "1 jan 0100" in 19
replace s = "6 jan 2020 extra" in 20
gen double d = date(s, m)
gen double d_top = date(s, m, 2050)
gen double d_daily = daily(s, m)
gen double dd = .
replace dd = 21929 in 1
replace dd = 0 in 2
replace dd = -1 in 3
replace dd = 21929.7 in 4
replace dd = -0.5 in 5
replace dd = 2936549 in 6
replace dd = 2936550 in 7
replace dd = -679350 in 8
replace dd = -679351 in 9
replace dd = .a in 10
replace dd = -21915 in 11
replace dd = 14669 in 12
replace dd = 15400 in 13
replace dd = 23071 in 14
gen double y = year(dd)
gen double mo = month(dd)
gen double dy = day(dd)
gen double dw = dow(dd)
gen double q = qofd(dd)
gen double back = mdy(mo, dy, y)
gen double yq1 = yq(y, mod(_n, 4) + 1)
gen double ym1 = ym(y, mo)
gen fl = mdy(1, 15, 2020)
scalar s_mdy_trunc = mdy(1.9, 15.2, 2020.7)
scalar s_mdy_bad = mdy(2, 29, 2019)
scalar s_mdy_year = mdy(1, 1, 99)
scalar s_yq_frac = yq(2020.5, 1)
scalar s_yq_qfrac = yq(2020, 1.5)
scalar s_yq_bad = yq(2020, 5)
scalar s_ym_frac = ym(2020, 2.7)
scalar s_ym_bad = ym(2020, 13)
scalar s_yq_lo = yq(1000, 1)
scalar s_yq_below = yq(999, 4)
scalar s_ym_hi = ym(9999, 12)
scalar s_ym_above = ym(10000, 1)
* @OBSERVE
"#;
    run(&DiffCase::new("expr_date_functions", script)
        .compare_dataset(true)
        .require_scalars(scalars(&[
            "s_mdy_trunc",
            "s_mdy_bad",
            "s_mdy_year",
            "s_yq_frac",
            "s_yq_qfrac",
            "s_yq_bad",
            "s_ym_frac",
            "s_ym_bad",
            "s_yq_lo",
            "s_yq_below",
            "s_ym_hi",
            "s_ym_above",
        ])));
}

#[test]
fn bounded_regex_functions_and_capture_state() {
    let script = r##"
use "regex.dta", clear
gen byte m1 = regexm(s, "([a-z]+)([0-9]+)")
gen str20 c0 = regexs(0) if regexm(s, "([a-z]+)([0-9]+)")
gen str20 c1 = regexs(1) if regexm(s, "([a-z]+)([0-9]+)")
gen str20 c2 = regexs(2) if regexm(s, "([a-z]+)([0-9]+)")
gen str20 c9 = regexs(9) if regexm(s, "([a-z]+)([0-9]+)")
gen str20 iso_m = ""
replace iso_m = regexs(2) if regexm(s, "^([0-9]+)-([0-9]+)-([0-9]+)$")
gen byte m_digit = regexm(s, "[[:digit:]]+$")
gen byte m_empty = regexm(s, "")
gen str40 r1 = regexr(s, "[0-9]+", "#")
gen str40 r2 = regexr(s, "^", ">")
gen str40 r3 = regexr(s, "q+", "Q")
gen byte um = ustrregexm(s, "^[a-zé]+[0-9]*$")
gen byte um_noc = ustrregexm(s, "^ABC", 1)
gen byte um_case = ustrregexm(s, "^ABC")
gen str20 uc1 = ustrregexs(1) if ustrregexm(s, "(\p{L}+)(\d+)")
gen str20 uc2 = ustrregexs(2) if ustrregexm(s, "(\p{L}+)(\d+)")
gen str40 ur1 = ustrregexrf(s, "([a-z])([0-9])", rep)
gen str40 ur2 = ustrregexrf(s, "b", "*", 1)
gen str40 ur3 = ustrregexrf(s, "[0-9]", "")
gen str40 ur4 = ustrregexrf(s, "(\w+) (\d+)", rep)
scalar sm1 = regexm("abc123", "([a-z]+)([0-9]+)")
scalar ss0 = regexs(0)
scalar ss1 = regexs(1)
scalar ss2 = regexs(2)
scalar ss_out = regexs(5)
scalar ss_neg = regexs(-1)
scalar sm2 = regexm("xyz", "([0-9]+)")
scalar ss_after_fail = regexs(0)
scalar sm3 = regexm("ab", "a(x)?b")
scalar ss_unmatched = regexs(1)
scalar um1 = ustrregexm("Straße 12", "(\w+) (\d+)")
scalar us1 = ustrregexs(1)
scalar us2 = ustrregexs(2)
capture scalar bad = regexm(5, "5")
scalar rc_numeric = _rc
* @OBSERVE
"##;
    run(&DiffCase::new("expr_bounded_regex_functions", script)
        .with_input_file("regex.dta", regex_dta())
        .compare_dataset(true)
        .require_scalars(scalars(&[
            "sm1",
            "ss0",
            "ss1",
            "ss2",
            "ss_out",
            "ss_neg",
            "sm2",
            "ss_after_fail",
            "sm3",
            "ss_unmatched",
            "um1",
            "us1",
            "us2",
            "rc_numeric",
        ])));
}

/// Lookaround/backreference look-alikes inside character classes or behind escapes are ordinary
/// patterns: `[(?=]` is a class, `\(?\=` an optional literal `(` then `=`, `[\\1]` a class of
/// `\` and `1`. Both engines run them identically.
#[test]
fn regex_class_and_escape_lookalikes_are_ordinary_patterns() {
    let script = r#"
clear all
scalar u1 = ustrregexm("?", "[(?=]")
scalar u2 = ustrregexm("=", "[(?=]")
scalar u3 = ustrregexm("x", "[(?=]")
scalar u4 = ustrregexm("(=", "^\(?\=$")
scalar u5 = ustrregexm("=", "^\(?\=$")
scalar u6 = ustrregexm("1", "^[\\1]$")
scalar u7 = ustrregexm("2", "^[\\1]$")
scalar u8 = ustrregexm("a(?!b", "a[(][?][!]b")
scalar u9 = ustrregexm("(?<=", "^[(][?]<=$")
scalar r1 = regexm("?", "[(?=]")
scalar r2 = regexm("x", "[(?=]")
scalar r3 = regexm("(?!", "[(][?][!]")
scalar f1 = ustrregexrf("a?=b", "[?=]+", "-")
* @OBSERVE
"#;
    run(
        &DiffCase::new("expr_regex_class_escape_lookalikes", script).require_scalars(scalars(&[
            "u1", "u2", "u3", "u4", "u5", "u6", "u7", "u8", "u9", "r1", "r2", "r3", "f1",
        ])),
    );
}

/// Rustata-only: the bounded regex engine rejects lookaround and backreferences with an
/// explicit `_rc = 199` (Stata's engines accept them; this is a documented non-goal).
#[test]
fn bounded_regex_rejects_lookaround_and_backreferences_with_rc_199() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = StataSession::new(dir.path());
    session
        .run_script("set obs 2\ngen str10 s = \"abab\"\n")
        .unwrap();
    for expr in [
        r#"regexm("abc", "a(?=b)")"#,
        r#"regexm("abc", "a(?!x)")"#,
        r#"ustrregexm("abc", "(?<=a)b")"#,
        r#"ustrregexm("abc", "(?<!x)b")"#,
        r#"regexm("abab", "(ab)\1")"#,
        r#"ustrregexm("aa", "(a)\1")"#,
        r#"regexr("abc", "(?=b)", "x")"#,
        r#"ustrregexrf("aa", "(a)\1", "x")"#,
        r#"ustrregexm("ab", "(?=a)ab")"#,
        r#"ustrregexm("ab", "[a](?=b)")"#,
        r#"ustrregexm("a]b", "[]](?<=])b")"#,
        r#"ustrregexm("aa", "(?<n>a)\k<n>")"#,
    ] {
        let err = session
            .eval(&format!("scalar z = {expr}"))
            .expect_err("unsupported regex feature must fail");
        assert_eq!(err.rc(), 199, "{expr}: {err}");
    }
    let err = session
        .eval(r#"gen byte hit = regexm(s, "(ab)\1")"#)
        .expect_err("row-wise backreference must fail");
    assert_eq!(err.rc(), 199, "{err}");
    // Escaped backslashes and ordinary groups remain supported.
    session
        .eval(r#"scalar ok = regexm("a\1", "a\\1")"#)
        .expect("escaped backslash is not a backreference");
    session
        .eval(r#"scalar ok2 = regexm("abab", "(ab)(ab)")"#)
        .expect("plain groups are supported");
    // Class members and escaped characters that merely look like lookaround are accepted.
    for (expr, want) in [
        (r#"ustrregexm("?", "[(?=]")"#, 1.0),
        (r#"ustrregexm("=", "^\(?\=$")"#, 1.0),
        (r#"ustrregexm("1", "^[\\1]$")"#, 1.0),
        (r#"regexm("x", "[(?!]")"#, 0.0),
    ] {
        session
            .eval(&format!("scalar z = {expr}"))
            .unwrap_or_else(|err| panic!("{expr} must be accepted: {err}"));
        match session.scalar("z") {
            Some(rustata_kernel::StataScalar::Float(v)) => assert_eq!(*v, want, "{expr}"),
            other => panic!("{expr}: unexpected {other:?}"),
        }
    }
}

/// Replace one part of an xlsx package (all parts are UTF-8 XML in these fixtures).
fn replace_zip_part(bytes: &[u8], name: &str, body: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes.to_vec())).unwrap();
    let mut parts: Vec<(String, String)> = Vec::new();
    for i in 0..archive.len() {
        let mut file = archive.by_index(i).unwrap();
        let part = file.name().unwrap().into_owned();
        let mut text = String::new();
        file.read_to_string(&mut text).unwrap();
        let text = if part == name { body.to_string() } else { text };
        parts.push((part, text));
    }
    let refs: Vec<(&str, String)> = parts.iter().map(|(n, b)| (n.as_str(), b.clone())).collect();
    zip_parts(&refs)
}

/// P1 (live): a worksheet whose `<sheetData>` is preceded by a commented-out
/// `<!-- <sheetData/> -->` (and a processing instruction holding one) is modified at the REAL
/// `<sheetData>`: both engines change A1 from 1 to 2, and Rustata keeps the decoys verbatim.
#[test]
fn export_excel_modify_ignores_commented_sheet_data_decoys() {
    const DECOYS: &str = "<!-- <sheetData/> --><?decoy <sheetData/>?>";
    let sheet = format!(
        "{XML_DECL}<worksheet xmlns=\"{NS_MAIN}\" xmlns:r=\"{NS_REL}\">{DECOYS}\
         <dimension ref=\"A1\"/><sheetData><row r=\"1\"><c r=\"A1\"><v>1</v></c></row></sheetData>\
         </worksheet>"
    );
    let workbook = replace_zip_part(&workbook_1904_xlsx(), "xl/worksheets/sheet2.xml", &sheet);
    let script = r#"
clear all
set obs 2
gen x = _n + 1
export excel x using "decoy.xlsx" in 1, sheet("Sheet2", modify) cell(A1)
import excel "decoy.xlsx", sheet("Sheet2") clear
scalar a1 = A[1]
scalar n2 = _N
* @OBSERVE
"#;
    let case = DiffCase::new("excel_export_modify_ignores_sheetdata_decoys", script)
        .with_input_file("decoy.xlsx", workbook)
        .capture_output_files(["decoy.xlsx"])
        .decode_outputs_by_extension()
        .compare_dataset(true)
        .require_scalars(scalars(&["a1", "n2"]));
    run(&case);
    let written = rustata_written(&case, "decoy.xlsx");
    let sheet2 = zip_part(&written, "xl/worksheets/sheet2.xml").unwrap();
    assert!(
        sheet2.contains(&format!(
            "{DECOYS}<dimension ref=\"A1\"/><sheetData><row r=\"1\"><c r=\"A1\"><v>2</v></c></row></sheetData>"
        )),
        "{sheet2}"
    );
}

#[test]
fn aie169_bound_math_functions_and_promotion_live_parity() {
    let script = r#"
clear all
set obs 10
gen double x = (_n - 5.5) * 0.4
replace x = .a in 9
replace x = . in 10
gen double p = cond(_n <= 8, _n / 9.0, cond(_n == 9, 0, 1))
gen long g = cond(_n <= 5, 1, 2)

gen double y_log10 = log10(abs(x) + 1)
gen double y_logit = logit(p)
gen double y_invlogit = invlogit(x)
gen double y_sign = sign(x)
gen double y_norm = normal(x)
gen double y_invnorm = invnormal(p)
gen double y_nden = normalden(x)
gen double y_lnn = lnnormal(x)
gen double y_trunc = trunc(x)
gen double y_clip = clip(x, -0.5, 0.5)
gen double y_trig = asin(clip(x, -1, 1)) + acos(clip(x, -1, 1)) + atan(x)
gen double y_hyp = sinh(x) + cosh(x) + tanh(x) + asinh(x) + acosh(abs(x) + 1) + atanh(clip(x, -0.8, 0.8))

gen byte pf = 1
replace pf = cond(_n == 2, 1.5, cond(_n == 8, 100000, 2))
gen byte pl = 1
replace pl = cond(_n == 2, 100000, cond(_n == 8, 1.5, 2))

egen double em_g = mean(ln(abs(x) + 1)), by(g)
egen double em_all = mean(invlogit(x))
quietly count if x > 0 & !missing(x)
scalar cnt_pos = r(N)
* @OBSERVE
"#;
    let case = DiffCase::new("aie169_bound_math_functions_and_promotion", script)
        .compare_dataset(true)
        .require_scalars(scalars(&["cnt_pos"]));
    run(&case);
}

/// `missing()` with a number, periods outside the calendar, `%tg`, and rows without a value.
#[test]
fn export_excel_writes_numbers_for_missing_and_keeps_empty_rows() {
    let script = r#"
clear all
program readback
    args what how
    preserve
    import excel using t.xlsx, clear `how'
    display `"`what' `how' "' _N _continue
    foreach v of varlist _all {
        display " | `v' `: type `v'' `: format `v''" _continue
        forvalues i = 1/`=_N' {
            display " <" `v'[`i'] ">" _continue
        }
    }
    display
    restore
end
program both
    args what options
    quietly export excel using t.xlsx, replace `options'
    display `"`options'"'
    readback "`what'" allstring
    readback "`what'"
end
set obs 6
generate double v = .
label define L 1 "Yes" 5 "Five"
foreach format in %9.0g %9.2f %td %-td %tc %tC %tw %tq %tg {
    replace v = 1500 in 1
    replace v = 1234567 in 2
    replace v = -1e6 in 3
    replace v = . in 4
    replace v = .a in 5
    replace v = 1.5 in 6
    label values v
    if inlist("`format'", "%tg", "%tw") label values v L
    format v `format'
    foreach missing in "" "-99" `"" 1e3""' "5a" {
        local option
        if `"`missing'"' != "" local option missing(`missing')
        both "`format'" `"`option'"'
    }
}
drop _all
set obs 5
generate double u = .
generate double w = .
both "all empty"
both "all empty" "firstrow(variables)"
both "all empty" "cell(B3)"
replace u = 2 in 3
both "middle"
format u %td
both "date"
keep in 1/2
both "two"
drop _all
set obs 12
generate u = _n if inlist(_n, 5, 10)
generate w = .
both "long" "missing(-1)"
quietly export excel using t.xlsx, replace
import excel using t.xlsx, clear
display _N " " c(k)
* @OBSERVE
"#;
    let name = "excel_export_missing_numbers_and_empty_rows";
    run(&DiffCase::new(name, script)
        .compare_dataset(true)
        .compare_stdout(true));
}

/// Shows the worksheet `file`, as text and with inferred types.
const SHOW_SHEET: &str = r#"
program show_sheet
    args file how
    preserve
    capture import excel using `file', clear `how'
    display `"`file' `how' "' _rc " " _N _continue
    quietly ds
    foreach v in `r(varlist)' {
        display _newline "  `v' `: type `v'' `: format `v''" _continue
        forvalues i = 1/`=_N' {
            display " <" `v'[`i'] ">" _continue
        }
    }
    display
    restore
end
"#;

/// A missing number that `export excel` writes into an existing workbook is an empty cell: its row
/// and column still count.
#[test]
fn export_excel_into_a_workbook_writes_empty_cells() {
    let script = r#"
program old
    args file
    preserve
    clear
    quietly set obs 4
    generate double p = td(3feb2001) + _n
    generate q = "text " + string(_n)
    generate r = _n / 4
    format p %td
    quietly export excel using `file', replace sheet("Old")
    restore
end
program try
    args options
    foreach file in t.xlsx t.xls {
        old `file'
        capture export excel using `file', `options'
        display `"`options' "' _rc
        foreach sheet in Old New {
            capture import excel using `file', describe
            show_sheet `file' `"sheet("`sheet'") allstring"'
            show_sheet `file' `"sheet("`sheet'")"'
        }
        capture import excel using `file', describe
        display `"  `r(range_1)' `r(range_2)'"'
    }
end
program all
    foreach options in "replace" `"sheet("New")"' `"sheet("New") cell(C3)"' `"sheet("Old", modify)"' `"sheet("Old", modify) cell(B2)"' `"sheet("Old", modify) keepcellfmt"' `"sheet("Old", replace)"' `"sheet("New", replace) firstrow(variables)"' `"sheet("Old", modify) missing("-")"' {
        try `"`options'"'
    }
end
quietly set obs 7
generate a = .
generate b = _n if inlist(_n, 3, 5)
generate c = _n if _n == 4
generate e = .
all
foreach list in "b b" "b c b" "b-c c" "_all b" {
    foreach ext in xls xlsx csv {
        preserve
        if "`ext'" == "csv" {
            quietly export delimited `list' using t.csv, replace
            quietly import delimited using t.csv, clear
        }
        else {
            quietly export excel `list' using t.`ext', replace firstrow(variables)
            quietly import excel using t.`ext', clear firstrow
        }
        quietly ds
        display "`list' `ext' `r(varlist)'"
        restore
    }
}
generate s = "x" if _n == 2
all
quietly keep in 1/2
drop s
all
clear
"#;
    let name = "export_excel_into_a_workbook_writes_empty_cells";
    run(
        &DiffCase::new(name, format!("clear all\n{SHOW_SHEET}{script}* @OBSERVE\n"))
            .compare_dataset(true)
            .compare_stdout(true),
    );
}

/// The number formats of the columns in [`mixed_formats_xlsx`], for its three numbers.
fn mixed_formats() -> Vec<[u8; 3]> {
    let all = [
        0, 2, 9, 14, 15, 16, 17, 18, 19, 20, 21, 22, 27, 45, 46, 47, 50,
    ];
    let pairs = [0, 14, 20, 22, 46]
        .into_iter()
        .flat_map(|with| all.map(|id| [[id, id, with], [with, id, id]]));
    let same = all.map(|id| [id; 3]);
    same.into_iter().chain(pairs.flatten()).collect()
}

fn mixed_formats_xlsx() -> Vec<u8> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    for (col, ids) in (0..).zip(mixed_formats()) {
        for ((row, value), id) in [(0, 45000.0), (1, 45010.25), (3, 45020.0)]
            .into_iter()
            .zip(ids)
        {
            let format = Format::new().set_num_format_index(id);
            ws.write_number_with_format(row, col, value, &format)
                .unwrap();
        }
    }
    wb.save_to_buffer().unwrap()
}

/// Columns whose cells have different number formats.
#[test]
fn import_excel_columns_with_mixed_number_formats() {
    let script = r#"
show_sheet mixed.xlsx
show_sheet mixed.xlsx allstring
foreach ext in xls xlsx {
    quietly putexcel set made.`ext', replace
    local col 0
    foreach first in "" number_d2 percent date_d_mon_yy "m/d/yyyy" "m/d/yyyy h:mm" "h:mm:ss" "yyyy-mm-dd" {
        foreach second in "" number_d2 date_d_mon_yy "m/d/yyyy h:mm" "h:mm:ss" "yyyy-mm-dd" {
            local ++col
            local name = cond(`col' <= 26, char(64 + `col'), "A" + char(38 + `col'))
            local row 0
            foreach value in 45000 . 45010.25 45020 {
                local ++row
                local format = cond(`row' == 1, "`first'", "`second'")
                if "`format'" != "" local format nformat("`format'")
                if "`value'" != "." quietly putexcel `name'`row' = `value', `format'
            }
        }
    }
    show_sheet made.`ext'
    quietly putexcel A3 = "text" B3 = "text" C3 = "text" D1 = "text" E1 = "text" F1 = "text"
    show_sheet made.`ext'
}
clear
"#;
    let name = "import_excel_columns_with_mixed_number_formats";
    run(
        &DiffCase::new(name, format!("clear all\n{SHOW_SHEET}{script}* @OBSERVE\n"))
            .with_input_file("mixed.xlsx", mixed_formats_xlsx())
            .compare_dataset(true)
            .compare_stdout(true),
    );
}

/// The names that `putexcel, nformat()` knows stand for built-in formats; any other text is a code.
#[test]
fn putexcel_names_of_number_formats() {
    let script = r#"
foreach ext in xls xlsx {
    local row 0
    quietly putexcel set names.`ext', replace
    foreach name in number_sep_negbra number_sep_negbrared number_d2_sep_negbra number_d2_sep_negbrared currency_d2_negbra accountcur account_d2_cur percent_d2 scientific_d2 date date_d_mon_yy date_d_mon date_mon_yy time_hmm_am time_hmmss_am time_hmm time_hmmss date_time text time_mmss time_h0mmss time_mmss0 DATE "m/d/yyyy" {
        local col = char(65 + mod(`row', 24))
        local ++row
        quietly putexcel `col'1 = 45000.25, nformat("`name'")
    }
    show_sheet names.`ext'
}
clear
"#;
    let name = "putexcel_names_of_number_formats";
    run(
        &DiffCase::new(name, format!("clear all\n{SHOW_SHEET}{script}* @OBSERVE\n"))
            .compare_dataset(true)
            .compare_stdout(true),
    );
}

/// A cell keeps its format when `putexcel` writes another value without one; a call without a value
/// sets formats only, also of cells that are still empty.
#[test]
fn putexcel_keeps_and_sets_formats_of_cells() {
    let script = r#"
matrix M = (7, 8)
program made
    capture putexcel clear
    capture erase f.xlsx
    quietly putexcel set f.xlsx, replace
    quietly putexcel A1 = 21000, nformat(date)
    quietly putexcel B1 = 21000, nformat(number_d2)
    quietly putexcel C1 = "x"
    quietly putexcel D1 = 21000, nformat(date_time)
    quietly putexcel clear
    quietly putexcel set f.xlsx, modify
end
program tried
    capture putexcel `0'
    display `"`0' | "' _rc
    quietly putexcel clear
    show_sheet f.xlsx
end
program changes
    foreach c in "A1 = 5" "A1 = ." "A1 = .a" "A1 = matrix(M)" "A1 = 5, nformat(number_d2)" "A1 = 5, nformat(general)" "A1 = 5, bold" "A1 = 5, overwritefmt" "A1 = 5, keepcellformat" "A1 B1 C1 E1, nformat(number_d2)" "A1 E2, bold" "A1, overwritefmt" "E1 = ." "D9 = ., nformat(date)" "E1:F2 = 3, nformat(date)" "E3, nformat(date)" {
        made
        tried `c'
    }
end
changes
foreach how in "" ", open modify" {
    made
    if "`how'" != "" {
        quietly putexcel clear
        quietly putexcel set f.xlsx`how'
    }
    quietly putexcel A1, nformat(number_d2)
    quietly putexcel A1 = 9
    quietly putexcel E1, nformat(date)
    quietly putexcel E1 = 10
    quietly putexcel F1 = 10
    if "`how'" != "" quietly putexcel save
    quietly putexcel clear
    show_sheet f.xlsx
}
foreach c in "D2 = ." "E3, nformat(date)" "A1, bold" {
    capture erase g.xlsx
    quietly putexcel set g.xlsx, replace
    capture putexcel `c'
    display "`c' | " _rc
    quietly putexcel clear
    show_sheet g.xlsx
}
program session
    args how first second third
    made
    quietly putexcel B1 = 21000, nformat(date)
    quietly putexcel clear
    if "`how'" == "xls" {
        quietly putexcel set g.xls, replace
        quietly putexcel A1 = 21000, nformat(date)
        quietly putexcel B1 = 21000, nformat(number_d2)
        quietly putexcel C1 = "x"
        quietly putexcel clear
        quietly putexcel set g.xls, modify
    }
    else quietly putexcel set f.xlsx, open modify
    foreach c in "`first'" "`second'" "`third'" {
        capture putexcel `c'
        display `"`how' `c' | "' _rc
    }
    capture putexcel save
    quietly putexcel clear
    show_sheet `=cond("`how'" == "xls", "g.xls", "f.xlsx")'
end
foreach how in xls open {
    session `how' "A1 = 5, overwritefmt" "B1 = 6, nformat(date)" "D1, nformat(number_d2)"
    session `how' "A1 = 5, nformat(number_d2)" "A1 = 6, overwritefmt" "B1 = 7"
    session `how' "C1 = 5, nformat(date)" "C1 = 6" "B1 = ., nformat(date)"
    session `how' "A1, nformat(number_d2)" "A1 = 6" "B1 = 7, overwritefmt"
    session `how' "A1 = 5, bold overwritefmt" "B1 = 6" "E1 = 7"
    session `how' "A1 = 5, overwritefmt" "B1 = 6, nformat(date) overwritefmt" "C1 = 7"
    session `how' "A1, bold overwritefmt" "B1 = ., nformat(date)" "B1 = 6"
    session `how' "A1 = matrix(M), names nformat(date)" "B1, nformat(date)" "C1 = 6, bold"
}
foreach c in "A1 = ., nformat(number_d2)" "E1 = ., nformat(date)" "E1 = 5, nformat(date) overwritefmt" {
    made
    tried `c'
}
foreach version in 13 14 14.1 {
    foreach set in "modify" "modify keepcellformat" {
        foreach c in "A1=(5)" "B1=(.)" {
            made
            quietly putexcel clear
            capture version `version': putexcel set f.xlsx, `set'
            display "version `version' `set' | " _rc
            capture version `version': putexcel `c'
            display "`c' | " _rc
            quietly putexcel clear
            show_sheet f.xlsx
        }
    }
}
"#;
    let name = "putexcel_keeps_and_sets_formats_of_cells";
    run(
        &DiffCase::new(name, format!("clear all\n{SHOW_SHEET}{script}* @OBSERVE\n"))
            .compare_dataset(true)
            .compare_stdout(true),
    );
}

/// A workbook whose first row has formulas in several number formats, and a number below some. What
/// the file stores for them is `value`.
fn formulas_xlsx(value: &str) -> Vec<u8> {
    let mut wb = Workbook::new();
    let ws = wb.add_worksheet();
    let formats = [0, 2, 3, 11, 15, 20, 22, 46];
    for (i, id) in (0..).zip(formats) {
        let format = Format::new().set_num_format_index(id);
        for col in [3 * i, 3 * i + 1, 3 * i + 2] {
            ws.write_formula_with_format(0, col, "1+1", &format)
                .unwrap();
        }
        ws.write_number_with_format(1, 3 * i + 1, 7.0, &format)
            .unwrap();
        let two = Format::new().set_num_format_index(2);
        ws.write_number_with_format(1, 3 * i + 2, 7.0, &two)
            .unwrap();
    }
    let custom = Format::new().set_num_format("yyyy-mm");
    ws.write_formula_with_format(0, 24, "1+1", &custom).unwrap();
    ws.write_formula(0, 25, "TRUE").unwrap();
    let bytes = wb.save_to_buffer().unwrap();
    let sheet = "xl/worksheets/sheet1.xml";
    let xml = zip_part(&bytes, sheet).unwrap();
    let boolean = ("\"><f>TRUE</f><v>0</v>", "\" t=\"b\"><f>TRUE</f>");
    assert!(xml.contains(boolean.0) && xml.contains("</f><v>0</v>"));
    let xml = xml.replace(boolean.0, boolean.1);
    with_part(
        &bytes,
        sheet,
        &xml.replace("</f><v>0</v>", &format!("</f>{value}")),
    )
}

/// The workbook with another text of one part.
fn with_part(bytes: &[u8], part: &str, text: &str) -> Vec<u8> {
    let archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let names: Vec<String> = archive
        .file_names()
        .map(|n| n.unwrap().to_string())
        .collect();
    let content = |name: &String| match name == part {
        true => text.to_string(),
        false => zip_part(bytes, name).unwrap(),
    };
    let parts: Vec<_> = names.iter().map(|n| (n.as_str(), content(n))).collect();
    zip_parts(&parts)
}

/// A formula without a stored value counts as a number for the format of its column. An empty
/// stored value, as some programs write it, is 0.
#[test]
fn import_excel_reads_formulas_without_stored_values() {
    let script = r#"
foreach file in none empty closed {
    foreach how in "" firstrow allstring "cellrange(B1:C2)" {
        show_sheet `file'.xlsx "`how'"
    }
}
quietly putexcel set own.xlsx, replace
quietly putexcel A1 = formula(=3*7), nformat(number_d2)
quietly putexcel B1 = formula(="a") C1 = formula(=IF(A1 > 2, "yes", "no")) D1 = formula("=3*7")
quietly putexcel B1, nformat(date)
quietly putexcel A2 = 21000, nformat(number_d2)
capture putexcel D1 = formula()
display _rc
quietly putexcel clear
show_sheet own.xlsx
"#;
    let name = "import_excel_reads_formulas_without_stored_values";
    run(
        &DiffCase::new(name, format!("clear all\n{SHOW_SHEET}{script}* @OBSERVE\n"))
            .with_input_file("none.xlsx", formulas_xlsx(""))
            .with_input_file("empty.xlsx", formulas_xlsx("<v></v>"))
            .with_input_file("closed.xlsx", formulas_xlsx("<v/>"))
            .compare_dataset(true)
            .compare_stdout(true),
    );
}

/// Which display formats come back from a workbook, and what `keepcellfmt` leaves, in both kinds
/// of files.
#[test]
fn export_excel_number_formats_and_keepcellfmt() {
    let script = r#"
foreach kind in xlsx xls {
    clear
    quietly set obs 2
    local k 0
    foreach format in %9.0f %8.0fc %9.1fc %9.2f %9.2fc %9.0g %9.0gc %9.2e %9.3e %9,2f %9,0fc %td %tc {
        generate double v`++k' = 20000 + _n
        format v`k' `format'
    }
    foreach how in "" keepcellfmt {
        quietly export excel using out.`kind', replace `how'
        show_sheet out.`kind'
    }
    foreach style in date number_d2 "0.000" {
        foreach how in "" keepcellfmt {
            quietly putexcel set new.`kind', replace
            quietly putexcel A1:C1 = 21000, nformat("`style'")
            quietly putexcel D2 = 21000, nformat("`style'")
            quietly putexcel E1 = "x", nformat("`style'")
            quietly putexcel clear
            quietly export excel v2 v4 v6 v12 v13 using new.`kind', sheet(Sheet1, modify) `how'
            show_sheet new.`kind'
        }
    }
}
"#;
    let name = "export_excel_number_formats_and_keepcellfmt";
    run(
        &DiffCase::new(name, format!("clear all\n{SHOW_SHEET}{script}* @OBSERVE\n"))
            .compare_dataset(true)
            .compare_stdout(true),
    );
}

/// The names that `firstrow` gives when header cells are empty, repeated, no texts or reserved
/// words, or equal the letter of another column.
#[test]
fn import_excel_names_columns_without_a_usable_header() {
    let script = r#"
quietly putexcel set numbers.xlsx, replace
quietly putexcel A1 = 5, nformat(date_d_mon_yy)
quietly putexcel B1 = 2020
quietly putexcel C1 = "5-Jan"
quietly putexcel D1 = 40000.25, nformat("hh:mm")
quietly putexcel E1 = formula(=3*7)
quietly putexcel A2:E2 = 1
import excel using numbers.xlsx, firstrow clear
quietly describe, varlist
display "`r(varlist)' | `: variable label A' | `: variable label B' | `: variable label D'"
program headers
    local header `0'
    local column 0
    clear
    quietly set obs 2
    foreach cell of local header {
        quietly generate v`++column' = "`cell'"
        quietly replace v`column' = "" if v`column' == "."
        quietly replace v`column' = "z" in 2
    }
    quietly export excel using names.xlsx, replace
    foreach how in "" lower upper {
        local option = cond("`how'" == "", "", "case(`how')")
        capture import excel using names.xlsx, firstrow clear `option'
        local result = _rc
        local names ""
        if !`result' {
            quietly describe, varlist
            local names `r(varlist)'
        }
        display "`header' `how' | `result' `names'"
    }
end
foreach header in "x x . X" "x x y" "b . c" "B . c" "C A B . b a" "c b b B C" "x1 . B" "x y x C" {
    headers `header'
}
foreach header in "y D x x ." "x . . B C" "byte x if" "str5 x" "str05 _all" "x _cons" "INT x" "x . y" {
    headers `header'
}
"#;
    let name = "import_excel_names_columns_without_a_usable_header";
    run(
        &DiffCase::new(name, format!("clear all\n{script}* @OBSERVE\n"))
            .compare_dataset(true)
            .compare_stdout(true),
    );
}

/// `datestring()` writes every date as text, whatever its unit, and leaves other variables alone.
#[test]
fn export_excel_writes_dates_as_texts() {
    let script = r#"
quietly set obs 4
quietly generate day = 23377 + _n in 1/2
quietly replace day = .a in 4
format day %td
quietly generate month = 769 + _n in 1/3
format month %tm
generate double clock = clock("2024-01-02 10:11:12", "YMDhms") + 1000 * _n
format clock %tc
generate labelled = 23377 + _n
format labelled %tdD_m_Y
label define days 23378 "one" 23379 "two"
label values labelled days
generate number = _n + 0.5
format number %9.2f
generate left = 23377 + _n
format left %-td
generate str2 text = "s" + string(_n)
foreach option in "%tdCCYY-NN-DD" "%td" "%tcCCYY-NN-DD_HH:MM" "%tm" "%-tdDD/NN/YY" "%d" "%tdMonth_DD,_CCYY" "" "bad" "%9.2f" "%tdA" {
    capture export excel using dates.xlsx, datestring("`option'") replace
    display "`option' " _rc
    if !_rc show_sheet dates.xlsx
}
foreach kind in xlsx xls {
    quietly export excel using sheet.`kind', replace
    quietly export excel using sheet.`kind', sheet(Sheet1, modify) date(%tdDD.NN.CCYY) missing("none")
    show_sheet sheet.`kind'
    quietly export excel day number using sheet.`kind' in 1/2, sheet(Sheet1, modify) cell(B2) datestring("%tdCY") firstrow(variables) missing(5)
    show_sheet sheet.`kind'
}
"#;
    let name = "export_excel_writes_dates_as_texts";
    run(
        &DiffCase::new(name, format!("clear all\n{SHOW_SHEET}{script}* @OBSERVE\n"))
            .compare_dataset(true)
            .compare_stdout(true),
    );
}
