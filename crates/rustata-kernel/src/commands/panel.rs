use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap};

use rustata_mata::projections::residuals;

use crate::commands::data_glue::detail_percentile;
use crate::commands::{parse_options, split_options};
use crate::dataset::ts_ops::{resolve_layout, rewrite_ts_varlist, set_ts_delta, ts_delta};
use crate::dataset::types::stata_f64_sort_key;
use crate::dataset::{
    CHAR_TARGET_DTA, ColumnData, ColumnLevels, FxBuildHasher, StataNum, StataVariable,
};
use crate::estimation::lagged::{Periods, pair_sums, solve_each, values_at};
use crate::estimation::ml_common::in_key_order;
use crate::estimation::timeseries::{DeclaredSeries, rows_with_numbers};
use crate::runtime::expr::{eval_scalar_expr, expr_has_ts_term, order_matters, parse_expr};
use crate::runtime::expr_ext::format_display;
use crate::runtime::run_with_ts_varlist;
use crate::session::{SessionError, StataMissing, StataScalar, StataSession};

/// Canonical 64-bit bit pattern for a finite Stata number (`-0.0` normalized to `+0.0`).
#[inline]
fn canonical_f64_bits(v: f64) -> u64 {
    if v == 0.0 {
        0.0f64.to_bits()
    } else {
        v.to_bits()
    }
}

/// Exact panel-identifier key supporting finite non-integer/large numeric values and Stata's 27
/// distinct missing codes (`.`, `.a`..`.z`), ordered identically to Stata numeric sort order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum PanelKey {
    Finite(u64),
    Missing(StataMissing),
}

impl PanelKey {
    #[inline]
    fn from_num(n: StataNum) -> Self {
        match n {
            StataNum::Finite(v) => Self::Finite(canonical_f64_bits(v)),
            StataNum::Missing(m) => Self::Missing(m),
        }
    }
}

impl Ord for PanelKey {
    fn cmp(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Finite(a), Self::Finite(b)) => f64::from_bits(*a).total_cmp(&f64::from_bits(*b)),
            (Self::Finite(_), Self::Missing(_)) => Ordering::Less,
            (Self::Missing(_), Self::Finite(_)) => Ordering::Greater,
            (Self::Missing(a), Self::Missing(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PanelKey {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Execute `tsset` (`tsset`, `tsset clear`, `tsset timevar`, `tsset panelvar timevar`), with
/// optional `delta(#)`, frequency (`yearly`/`quarterly`/`monthly`/`weekly`/`daily`/`halfyearly`/
/// `generic`/`clocktime`), `format(%fmt)`, and `noquery`.
pub fn exec_tsset(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    clearing_results_on_error(session, true, |session| tsset(session, rest))
}

/// Runs `tsset` or `xtset`. If `clears`, an error leaves `r()` empty, also one in the options.
fn clearing_results_on_error(
    session: &mut StataSession,
    clears: bool,
    command: impl FnOnce(&mut StataSession) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    let done = command(session);
    if clears && done.is_err() {
        session.r_returns_mut().clear();
    }
    done
}

fn tsset(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let opts = parse_panel_options(opts_raw, "tsset")?;

    let tokens: Vec<&str> = main.split_whitespace().collect();
    if opts.clear {
        if !tokens.is_empty() {
            let message = "tsset, clear takes no variables";
            return Err(SessionError::runtime(101, message));
        }
        if opts.clear_and_noquery {
            return Err(SessionError::syntax("clear goes without noquery"));
        }
        session.dataset_mut().set_ts_panel(None);
        session.dataset_mut().set_ts_var(None);
        session.r_returns_mut().clear();
        return Ok(());
    }

    if tokens.is_empty() {
        let Some(time_var) = session.dataset().ts_var().map(str::to_string) else {
            return Err(SessionError::runtime(111, "time variable not set"));
        };
        let panel_var = session.dataset().ts_panel().map(str::to_string);
        if opts.delta.is_some() || opts.time_format.is_some() {
            // Black-box Stata 19.5: this declares the same variables again, with a delta of 1 unless
            // `delta()` says otherwise.
            let panel_var = panel_var.as_deref();
            return apply_panel_time_declaration(session, panel_var, Some(&time_var), &opts);
        }
        let delta = ts_delta(session.dataset());
        validate_and_sort_panel_time(session, panel_var.as_deref(), Some(&time_var), delta)?;
        let was_dirty = session.dataset().is_dirty();
        set_ts_delta(session.dataset_mut(), delta);
        session
            .dataset_mut()
            .set_characteristic(CHAR_TARGET_DTA, "_TSitrvl", "1");
        session.dataset_mut().sync_legacy_iis_tis_from_ts();
        if !was_dirty {
            session.dataset_mut().mark_clean();
        }
        return populate_panel_time_returns(session, panel_var.as_deref(), Some(&time_var), &opts);
    }

    let (panel_var, time_var) = match tokens.as_slice() {
        [tvar] => (None, (*tvar).to_string()),
        [pvar, tvar] => (Some((*pvar).to_string()), (*tvar).to_string()),
        _ => {
            let message = "tsset expects `[panelvar] timevar` or `tsset clear`";
            return Err(SessionError::runtime(103, message));
        }
    };

    apply_panel_time_declaration(session, panel_var.as_deref(), Some(&time_var), &opts)
}

/// Execute `xtset` (`xtset`, `xtset clear`, `xtset panelvar [timevar]`), with optional
/// `delta(#)`, frequency (`yearly`/`quarterly`/`monthly`/`weekly`/`daily`/`halfyearly`/
/// `generic`/`clocktime`), `format(%fmt)`, and `noquery`.
pub fn exec_xtset(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    // Black-box Stata 19.5: `r()` stays as it is after an error in the list of variables, and after
    // options without variables.
    let (main, options) = split_options(rest);
    let ds = session.dataset();
    let numeric = |name: &String| {
        ds.variable(name)
            .is_some_and(|v| !v.storage_type().is_string())
    };
    let clears = if main.trim().is_empty() {
        options.trim().is_empty()
    } else {
        crate::commands::resolve_varlist(ds, main, false)
            .is_ok_and(|names| names.len() < 3 && names.iter().all(numeric))
    };
    clearing_results_on_error(session, clears, |session| xtset(session, rest))
}

fn xtset(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let opts = parse_panel_options(opts_raw, "xtset")?;

    let tokens: Vec<&str> = main.split_whitespace().collect();
    if opts.clear {
        if !tokens.is_empty() {
            let message = "xtset, clear takes no variables";
            return Err(SessionError::runtime(101, message));
        }
        if opts.clear_and_noquery {
            return Err(SessionError::syntax("clear goes without noquery"));
        }
        session.dataset_mut().set_ts_panel(None);
        session.dataset_mut().set_ts_var(None);
        session.r_returns_mut().clear();
        return Ok(());
    }

    if tokens.is_empty() {
        let is_silent = opts.noquery || opts.short_noquery;
        if is_silent || opts.delta.is_some() || opts.time_format.is_some() {
            return Err(SessionError::syntax(
                "options not allowed without variables",
            ));
        }
        let ts_panel = session.dataset().ts_panel().map(str::to_string);
        let ts_var = session.dataset().ts_var().map(str::to_string);
        if ts_panel.is_none() && ts_var.is_none() {
            // Legacy `iis`-only (or `iis`+`tis` without `_TS*`): validate panel var without
            // sorting, modifying `sort_keys`, or writing `_TS*` characteristics.
            let Some(iis_panel) = session.dataset().iis_panel().map(str::to_string) else {
                return Err(SessionError::runtime(459, "panel variable not set"));
            };
            match session.dataset().variable(&iis_panel) {
                Some(v) => validate_numeric_var(v, "panel variable"),
                None => Err(SessionError::runtime(
                    111,
                    format!("variable {iis_panel} not found"),
                )),
            }?;
            return populate_panel_time_returns(session, Some(&iis_panel), None, &opts);
        }

        let delta = ts_delta(session.dataset());
        validate_and_sort_panel_time(session, ts_panel.as_deref(), ts_var.as_deref(), delta)?;
        if ts_var.is_some() {
            let was_dirty = session.dataset().is_dirty();
            set_ts_delta(session.dataset_mut(), delta);
            session
                .dataset_mut()
                .set_characteristic(CHAR_TARGET_DTA, "_TSitrvl", "1");
            session.dataset_mut().sync_legacy_iis_tis_from_ts();
            if !was_dirty {
                session.dataset_mut().mark_clean();
            }
        }
        return populate_panel_time_returns(session, ts_panel.as_deref(), ts_var.as_deref(), &opts);
    }

    let (panel_var, time_var) = match tokens.as_slice() {
        [pvar] => ((*pvar).to_string(), None),
        [pvar, tvar] => ((*pvar).to_string(), Some((*tvar).to_string())),
        _ => {
            return Err(SessionError::syntax(
                "xtset expects `panelvar [timevar]` or `xtset clear`",
            ));
        }
    };

    apply_panel_time_declaration(session, Some(&panel_var), time_var.as_deref(), &opts)
}

/// Legacy `iis [varname] [, clear]`: declare, query, or clear the panel ID variable (`_dta[iis]`)
/// without re-sorting the dataset or touching `_dta[_TSpanel]`.
pub fn exec_iis(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let mut clear_flag = false;
    for opt in parse_options(opts_raw)? {
        if opt.name.eq_ignore_ascii_case("clear") && opt.arg.is_none() {
            clear_flag = true;
        } else {
            return Err(SessionError::syntax(format!(
                "option {} not allowed on iis",
                opt.name
            )));
        }
    }
    let main = main.trim();
    if clear_flag {
        if !main.is_empty() {
            return Err(SessionError::syntax("iis, clear takes no variables"));
        }
        session.dataset_mut().set_iis_only(None);
        return Ok(());
    }
    if main.is_empty() {
        if let Some(p) = session
            .dataset()
            .iis_panel()
            .or_else(|| session.dataset().ts_panel())
        {
            session.write_output_line(&format!("currently set to {p}"));
        }
        return Ok(());
    }
    let vars = crate::commands::resolve_varlist(session.dataset(), main, false)?;
    let [var] = vars.as_slice() else {
        return Err(SessionError::runtime(103, "too many variables specified"));
    };
    let v = session.dataset().variable(var).expect("resolved");
    validate_numeric_var(v, "panel variable")?;
    session.dataset_mut().set_iis_only(Some(var.clone()));
    Ok(())
}

/// Legacy `tis [varname] [, clear]`: declare, query, or clear the panel time variable (`_dta[tis]`)
/// without re-sorting the dataset or touching `_dta[_TStvar]`/`_TSdelta`/`_TSitrvl`.
pub fn exec_tis(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let mut clear_flag = false;
    for opt in parse_options(opts_raw)? {
        if opt.name.eq_ignore_ascii_case("clear") && opt.arg.is_none() {
            clear_flag = true;
        } else {
            return Err(SessionError::syntax(format!(
                "option {} not allowed on tis",
                opt.name
            )));
        }
    }
    let main = main.trim();
    if clear_flag {
        if !main.is_empty() {
            return Err(SessionError::syntax("tis, clear takes no variables"));
        }
        session.dataset_mut().set_tis_only(None);
        return Ok(());
    }
    if main.is_empty() {
        if let Some(t) = session
            .dataset()
            .tis_var()
            .or_else(|| session.dataset().ts_var())
        {
            session.write_output_line(&format!("currently set to {t}"));
        }
        return Ok(());
    }
    let vars = crate::commands::resolve_varlist(session.dataset(), main, false)?;
    let [var] = vars.as_slice() else {
        return Err(SessionError::runtime(103, "too many variables specified"));
    };
    let v = session.dataset().variable(var).expect("resolved");
    validate_numeric_var(v, "time variable")?;
    session.dataset_mut().set_tis_only(Some(var.clone()));
    Ok(())
}

struct PanelOptions {
    clear: bool,
    /// `delta()` as it is written: what it means depends on the format of the time variable.
    delta: Option<String>,
    time_format: Option<String>,
    /// The word `clocktime`, after which the results show milliseconds.
    clocktime: bool,
    /// The word `generic`, which leaves a format that is not one for dates as it is.
    generic: bool,
    noquery: bool,
    /// `noq` or `noqu`, which Stata takes for something else than `noquery`.
    short_noquery: bool,
    quarterly: bool,
    clear_and_noquery: bool,
}

/// The letter of a format for dates and times, `d` also for `%d` and its details.
fn time_letter(format: &str) -> Option<char> {
    match format.strip_prefix('%')? {
        rest if rest.starts_with('d') => Some('d'),
        rest => rest.strip_prefix('t')?.chars().next(),
    }
}

/// The units that `delta()` knows for times with this letter, and what each counts.
fn delta_units(letter: Option<char>) -> &'static [(&'static str, f64)] {
    match letter {
        Some('c' | 'C') => &[
            ("week", 604_800_000.0),
            ("day", 86_400_000.0),
            ("hour", 3_600_000.0),
            ("minute", 60_000.0),
            ("min", 60_000.0),
            ("second", 1_000.0),
            ("sec", 1_000.0),
        ],
        Some('d' | 'b') => &[("day", 1.0)],
        Some('w') => &[("week", 1.0)],
        Some('m') => &[("month", 1.0)],
        Some('q') => &[("quarter", 1.0)],
        Some('h') => &[("halfyear", 1.0)],
        Some('y') => &[("year", 1.0)],
        _ => &[],
    }
}

/// The value of `delta()` for a time variable with this format (black-box Stata 19.5): numbers, or
/// expressions in parentheses, each with a unit, of which the last may have none. They are added up.
fn read_delta(session: &StataSession, raw: &str, format: &str) -> Result<f64, SessionError> {
    let invalid = || SessionError::syntax(format!("delta({raw}) invalid"));
    // Business dates count days in `r(tdeltas)`, but `delta()` knows no unit for them.
    let units = delta_units(time_letter(format).filter(|&letter| letter != 'b'));
    let mut total = 0.0;
    let mut rest = raw.trim();
    if rest.is_empty() {
        return Ok(1.0);
    }
    while !rest.is_empty() {
        let (number, after) = if rest.starts_with('(') {
            let (number, after) = rest.split_at(rest.find(')').ok_or_else(invalid)? + 1);
            match eval_scalar_expr(session, number)? {
                StataScalar::Float(value) => (value, after),
                _ => return Err(invalid()),
            }
        } else {
            let (number, after) = rest.split_at(rest.find([' ', '\t']).unwrap_or(rest.len()));
            (number.parse::<f64>().map_err(|_| invalid())?, after)
        };
        let after = after.trim_start();
        let (word, after) = after.split_at(after.find([' ', '\t', '(']).unwrap_or(after.len()));
        let named =
            |(unit, _): &&(&str, f64)| word == *unit || word.strip_suffix('s') == Some(unit);
        total += match units.iter().find(named) {
            Some((_, size)) => number * size,
            None if word.is_empty() && after.trim().is_empty() => number,
            None => return Err(invalid()),
        };
        rest = after.trim_start();
    }
    if total.is_finite() && total > 0.0 && total.fract() == 0.0 {
        Ok(total)
    } else {
        Err(invalid())
    }
}

/// `r(tdeltas)`: the delta in words (black-box Stata 19.5).
fn delta_in_words(delta: f64, format: &str) -> String {
    let count = |n: f64, unit: &str| {
        let number = format_display(StataNum::Finite(n), "%9.0g").unwrap_or_default();
        let plural = if n == 1.0 { "" } else { "s" };
        format!("{} {unit}{plural}", number.trim())
    };
    let units = delta_units(time_letter(format));
    if let [] | [_] = units {
        return count(delta, units.first().map_or("unit", |(unit, _)| unit));
    }
    let mut left = delta;
    let mut words = Vec::new();
    for (unit, size) in units
        .iter()
        .filter(|(unit, _)| !matches!(*unit, "min" | "sec"))
    {
        let n = if *unit == "second" {
            left / size
        } else {
            (left / size).floor()
        };
        left -= n * size;
        if n > 0.0 {
            words.push(count(n, unit));
        }
    }
    words.join(" ")
}

/// `r(unit)` for a time variable with this format, if it has a name.
fn time_unit(format: &str) -> Option<&'static str> {
    if format == "%d" {
        return Some("generic");
    }
    // Whatever the details of a `%d` format are, Stata takes its third character.
    let letter = match format.strip_prefix("%d").or(format.strip_prefix("%-d")) {
        Some("") => Some('d'),
        Some(_) => format.chars().nth(2),
        None => time_letter(format),
    };
    Some(match letter? {
        'y' => "yearly",
        'q' => "quarterly",
        'm' => "monthly",
        'w' => "weekly",
        'd' => "daily",
        'h' => "halfyearly",
        'c' => "clocktime",
        'g' => "generic",
        _ => return None,
    })
}

/// The options for units of time, which may be cut to one letter, and their formats.
const TIME_UNITS: [(&str, &str); 8] = [
    ("yearly", "%ty"),
    ("quarterly", "%tq"),
    ("monthly", "%tm"),
    ("weekly", "%tw"),
    ("daily", "%td"),
    ("halfyearly", "%th"),
    ("generic", "%tg"),
    ("clocktime", "%tc"),
];

/// Parse `clear`, `delta(#)`, frequency keywords (`yearly`/`quarterly`/`monthly`/`weekly`/`daily`/
/// `halfyearly`/`generic`/`clocktime`), `format(%fmt)`, and `noquery`.
fn parse_panel_options(opts_raw: &str, command: &str) -> Result<PanelOptions, SessionError> {
    use crate::runtime::expr_ext::{DisplayFormat, parse_display_format};
    let opts = parse_options(opts_raw)?;
    let mut clear_flag = false;
    let mut delta: Option<String> = None;
    let mut time_format: Option<String> = None;
    let (mut clocktime, mut generic) = (false, false);
    let (mut noquery, mut short_noquery, mut quarterly) = (false, false, false);
    let of_format = |opt: &&crate::commands::ParsedOption| {
        "format".starts_with(&opt.raw_name) && opt.arg.is_some()
    };
    if opts.iter().filter(of_format).count() > 1 {
        return Err(SessionError::syntax("only one format() allowed"));
    }
    for opt in opts {
        let lower = opt.raw_name;
        if lower == "clear" && opt.arg.is_none() {
            if clear_flag {
                return Err(SessionError::syntax("option clear allowed only once"));
            }
            clear_flag = true;
        } else if lower.len() >= 3
            && "delta".starts_with(lower.as_str())
            && let Some(raw) = opt.arg.as_deref().map(str::trim)
        {
            if delta.replace(raw.to_string()).is_some() {
                return Err(SessionError::syntax("only one delta() allowed"));
            }
        } else if "format".starts_with(&lower)
            && let Some(fmt) = opt.arg.as_deref().map(str::trim)
        {
            if fmt.is_empty() {
                continue;
            }
            if !fmt.starts_with('%') {
                return Err(SessionError::syntax(format!("invalid format {fmt}")));
            }
            let format = parse_display_format(fmt);
            if format.is_none_or(|format| matches!(format, DisplayFormat::Str { .. })) {
                return Err(SessionError::runtime(120, format!("invalid %format {fmt}")));
            }
            if time_format.replace(fmt.to_string()).is_some() {
                return Err(SessionError::syntax(
                    "only one format or unit of time allowed",
                ));
            }
        } else if lower == "noquery" && opt.arg.is_none() {
            noquery = true;
        } else if matches!(&*lower, "noq" | "noqu") && opt.arg.is_none() {
            // Black-box Stata 19.5: accepted without an effect, but not beside `quarterly`.
            short_noquery = true;
        } else if opt.arg.is_none()
            && let Some((_, fmt)) = TIME_UNITS.iter().find(|(unit, _)| unit.starts_with(&lower))
        {
            clocktime |= *fmt == "%tc";
            generic |= *fmt == "%tg";
            quarterly |= *fmt == "%tq";
            if time_format.replace(fmt.to_string()).is_some() {
                return Err(SessionError::syntax(
                    "only one format or unit of time allowed",
                ));
            }
        } else {
            return Err(SessionError::syntax(format!(
                "option {} not allowed on {command}",
                opt.name
            )));
        }
    }
    if clear_flag && (delta.is_some() || time_format.is_some()) {
        return Err(SessionError::syntax("clear goes without noquery"));
    }
    Ok(PanelOptions {
        clear: clear_flag,
        delta,
        time_format,
        clocktime,
        generic,
        noquery,
        short_noquery,
        quarterly,
        clear_and_noquery: clear_flag && (noquery || short_noquery),
    })
}

/// What `xtset` and `tsset` found in the data the last time. Programs ask again and again for the
/// settings, and the answer reads every row. It stays true while the cells of the panel and the time
/// variable do.
#[derive(Debug, Clone, Default)]
pub(crate) struct PanelMemory {
    /// The data whose times were accepted, and whether Stata's sort by time alone has work there.
    accepted: Option<(PanelCells, bool)>,
    described: Option<(PanelCells, PanelDescription)>,
}

/// What the answers of `xtset` depend on: the tokens of the cells of the panel and the time variable,
/// which are renewed by each change of a value, of the rows or of their order, and `delta()`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PanelCells {
    panel: Option<u64>,
    time: Option<u64>,
    delta: u64,
}

impl PanelCells {
    fn of(session: &StataSession, panel: Option<&str>, time: Option<&str>, delta: f64) -> Self {
        let token = |name: Option<&str>| {
            let variable = session.dataset().variable(name?)?;
            Some(variable.cells_epoch())
        };
        Self {
            panel: token(panel),
            time: token(time),
            delta: delta.to_bits(),
        }
    }
}

/// What `xtset` and `tsset` report about the rows.
#[derive(Debug, Clone, Copy)]
struct PanelDescription {
    imin_max: Option<(f64, f64)>,
    tmin_max: Option<(StataNum, StataNum)>,
    balanced: Option<&'static str>,
    gaps: bool,
}

/// Validate existing panel/time variable types (numeric panel var; numeric integer time var) and,
/// when a time variable is declared, sort by `[panelvar?, timevar]`, update `sort_keys` (preserving
/// `c(changed)`), and verify uniqueness and `delta` spacing.
///
/// Black-box Stata 19.5:
/// - Panel-only declarations (`time_var.is_none()`) do NOT sort or touch `sort_keys`.
/// - Type/non-integer time errors (`r(109)`/`r(451)`) happen before sorting (`sort_keys` intact).
/// - Repeated time values / `< delta` errors (`r(451)`) happen AFTER sorting (`sort_keys` kept).
fn validate_and_sort_panel_time(
    session: &mut StataSession,
    panel_var: Option<&str>,
    time_var: Option<&str>,
    delta: f64,
) -> Result<(), SessionError> {
    let cells = PanelCells::of(session, panel_var, time_var, delta);
    let known = session.panel_memory.accepted;
    let known = known.filter(|(accepted, _)| *accepted == cells);
    if let Some(pvar) = panel_var {
        let v = session
            .dataset()
            .variable(pvar)
            .ok_or_else(|| SessionError::runtime(111, format!("variable {pvar} not found")))?;
        validate_numeric_var(v, "panel variable")?;
    }
    if let Some(tvar) = time_var {
        let v = session
            .dataset()
            .variable(tvar)
            .ok_or_else(|| SessionError::runtime(111, format!("variable {tvar} not found")))?;
        if known.is_none() {
            validate_numeric_integer_var(v, "time variable")?;
        }
    }

    let Some(tvar) = time_var else {
        if let Some(panel) = panel_var.and_then(|name| session.dataset().variable_index(name)) {
            // Stata sorts to count the panels, and puts the data back.
            session.inner_sort(&[panel]);
        }
        return Ok(());
    };

    // Sort dataset by `[panelvar?, timevar]` via canonical `permute_rows`, matching Stata
    // `tsset`/`xtset` (which retains the sort even if the subsequent uniqueness/delta check fails).
    let mut sort_keys = Vec::with_capacity(2);
    if let Some(pvar) = panel_var {
        sort_keys.push(pvar.to_string());
    }
    sort_keys.push(tvar.to_string());
    let key_indices: Vec<usize> = sort_keys
        .iter()
        .map(|name| session.dataset().variable_index(name).expect("validated"))
        .collect();
    let n_obs = session.dataset().n_obs();
    let threads = session.processors();
    let order = session.sort_order(&key_indices, 0, n_obs, false);
    let known = known.filter(|_| order.is_none());
    if let Some(perm) = order {
        session
            .dataset_mut()
            .permute_rows_unchecked_with_threads(&perm, threads);
    } else {
        session.dataset_mut().mark_identity_sort();
    }
    session.dataset_mut().set_sort_keys(sort_keys);
    if let Some((_, sorts_by_time)) = known {
        if sorts_by_time {
            session.skip_sort(n_obs);
        }
        return Ok(());
    }

    let ds = session.dataset();
    let t_col = ds.variable(tvar).expect("validated").data();
    let p_col = panel_var.map(|pvar| ds.variable(pvar).expect("validated").data());
    check_times(t_col, p_col, delta, None)?;
    let has_time = |row| matches!(t_col.get_num(row), Some(StataNum::Finite(_)));
    let sorts_by_time = p_col
        .filter(|_| (0..n_obs).all(has_time))
        .is_some_and(|panel| sorts_balanced_panels(session, panel, &key_indices));
    if sorts_by_time {
        session.skip_sort(n_obs);
    }
    // The sort above may have moved the rows.
    let cells = PanelCells::of(session, panel_var, time_var, delta);
    session.panel_memory.accepted = Some((cells, sorts_by_time));

    Ok(())
}

/// Finite time values must be unique (globally for `tsset tvar`, or within each distinct panel value,
/// missing codes included) and at least `delta` apart. In `order`, or as they stand, the rows are sorted
/// by panel and time, so comparing neighbours finds both; a repeat anywhere is reported first.
fn check_times(
    t_col: &ColumnData,
    p_col: Option<&ColumnData>,
    delta: f64,
    order: Option<&[usize]>,
) -> Result<(), SessionError> {
    let at = |place: usize| order.map_or(place, |order| order[place]);
    let mut too_close = false;
    for place in 1..t_col.len() {
        let (before, row) = (at(place - 1), at(place));
        let (Some(StataNum::Finite(a)), Some(StataNum::Finite(b))) =
            (t_col.get_num(before), t_col.get_num(row))
        else {
            continue;
        };
        if b - a >= delta || p_col.is_some_and(|p| p.cmp_rows(before, row) != Ordering::Equal) {
            continue;
        }
        if a == b {
            return Err(SessionError::runtime(
                451,
                if p_col.is_some() {
                    "repeated time values within panel"
                } else {
                    "repeated time values in sample"
                },
            ));
        }
        too_close = true;
    }
    if too_close {
        return Err(SessionError::runtime(
            451,
            "time values with period less than delta() found",
        ));
    }
    Ok(())
}

/// The variable in `i()` or `t()` of a command that describes panels; `None` for an empty argument,
/// which counts as if the option were not there.
pub(super) fn panel_option(
    session: &StataSession,
    opt: &crate::commands::ParsedOption,
    before: &Option<Option<String>>,
) -> Result<Option<String>, SessionError> {
    let Some(raw) = opt.arg.as_deref().filter(|_| before.is_none()) else {
        return Err(SessionError::option_not_allowed(&opt.raw_name));
    };
    if raw.trim().is_empty() {
        return Ok(None);
    }
    match crate::commands::resolve_varlist(session.dataset(), raw, false)?.as_slice() {
        [name] => Ok(Some(name.clone())),
        _ => Err(SessionError::runtime(103, "too many variables specified")),
    }
}

/// Makes the time of the old `tis` that of the data, if they have none. This stays after an error, too.
fn adopt_old_time(data: &mut crate::dataset::StataDataset) {
    if let (None, Some(time)) = (data.ts_var(), data.tis_var().map(str::to_string)) {
        let was_dirty = data.is_dirty();
        data.set_characteristic(CHAR_TARGET_DTA, crate::dataset::CHAR_TS_VAR, time);
        if !was_dirty {
            data.mark_clean();
        }
    }
}

/// Declares the panels, and the time if there is one, as `i()` and `t()` do (black-box Stata 19.5): the
/// data must pass the checks of `xtset`, but the rows stay where they are. After an error the old
/// settings stay. `order` gets the order of the rows by panel and time as soon as it is known, also
/// when a time repeats; it stays empty where the rows are in that order already.
fn declare_in_place(
    session: &mut StataSession,
    panel: &str,
    time: Option<&str>,
    delta: f64,
    order: &mut Option<Vec<usize>>,
) -> Result<(), SessionError> {
    let place = |name: &str| {
        let missing = || SessionError::runtime(111, format!("variable {name} not found"));
        session.dataset().variable_index(name).ok_or_else(missing)
    };
    let (panel_at, time_at) = (place(panel)?, time.map(place).transpose()?);
    let variables = session.dataset().variables();
    validate_numeric_var(&variables[panel_at], "panel variable")?;
    if let Some(time_at) = time_at {
        if !variables[time_at].storage_type().is_numeric() {
            return Err(SessionError::runtime(7, "time variable must be numeric"));
        }
        validate_numeric_integer_var(&variables[time_at], "time variable")?;
        let rows = session.dataset().n_obs();
        // What both commands take of the random numbers of `sort` is counted when they are done.
        let keys = [panel_at, time_at];
        *order = session.without_sort_numbers(|s| s.sort_order(&keys, 0, rows, false));
        let variables = session.dataset().variables();
        let (times, panels) = (variables[time_at].data(), variables[panel_at].data());
        check_times(times, Some(panels), delta, order.as_deref())?;
    }
    let was_dirty = session.dataset().is_dirty();
    let data = session.dataset_mut();
    data.set_ts_panel(Some(panel.to_string()));
    data.set_ts_var(time.map(str::to_string));
    if time.is_some() {
        set_ts_delta(data, delta);
    }
    if !was_dirty {
        data.mark_clean();
    }
    Ok(())
}

/// Runs `work` with the rows in this `order`, or as they stand where it is `None`, and marked as sorted by
/// panel and time. The data stay as they were: what `work` changes in them is lost.
fn in_order<T>(
    session: &mut StataSession,
    order: Option<&[usize]>,
    work: impl FnOnce(&mut StataSession) -> T,
) -> T {
    let mut sorted = session.dataset().clone();
    if let Some(order) = order {
        sorted.permute_rows_unchecked_with_threads(order, session.processors());
    }
    let keys = [sorted.ts_panel(), sorted.ts_var()].into_iter().flatten();
    let keys = keys.map(str::to_string).collect();
    sorted.set_sort_keys(keys);
    let unsorted = std::mem::replace(session.dataset_mut(), sorted);
    let done = work(session);
    *session.dataset_mut() = unsorted;
    done
}

/// Whether the varlist, as `varlist` says, or an `if` has lags or the like. They need data that are sorted
/// by the old panel and time before `i()` and `t()` count (black-box Stata 19.5).
fn check_operators(
    data: &crate::dataset::StataDataset,
    varlist: bool,
    if_expr: Option<&str>,
) -> Result<bool, SessionError> {
    let in_if = |e| parse_expr(e).is_ok_and(|e| expr_has_ts_term(&e));
    let used = varlist || if_expr.is_some_and(in_if);
    if used {
        resolve_layout(data)?;
    }
    Ok(used)
}

/// Whether the order of the rows matters to `if` and `in`.
fn needs_order(if_expr: Option<&str>, in_range: Option<&crate::commands::InRange>) -> bool {
    in_range.is_some() || if_expr.is_some_and(|e| parse_expr(e).is_ok_and(|e| order_matters(&e)))
}

/// Whether Stata sorts the rows by time as well and has work to do there: it does so with panels that
/// all have the same number of rows, to see whether they have the same times, and puts them back. It
/// does not when a time is missing. `keys` are the panel and the time, which sort the data.
fn sorts_balanced_panels(session: &StataSession, panel: &ColumnData, keys: &[usize]) -> bool {
    let rows = session.dataset().n_obs();
    let starts = |row: usize| row == rows || panel.cmp_rows(row - 1, row) != Ordering::Equal;
    let Some(size) = (1..=rows).find(|&row| starts(row)) else {
        return false;
    };
    size < rows
        && (size + 1..=rows).all(|row| starts(row) == (row % size == 0))
        && !session
            .dataset()
            .rows_in_order(&keys[1..], session.processors())
}

fn apply_panel_time_declaration(
    session: &mut StataSession,
    panel_var: Option<&str>,
    time_var: Option<&str>,
    opts: &PanelOptions,
) -> Result<(), SessionError> {
    let is_silent = opts.noquery || opts.short_noquery;
    if time_var.is_none() && (is_silent || opts.delta.is_some() || opts.time_format.is_some()) {
        let message = "options need a time variable";
        return Err(SessionError::runtime(101, message));
    }
    if opts.short_noquery && opts.quarterly {
        return Err(SessionError::syntax("noquery and quarterly are ambiguous"));
    }
    let panel_var_owned = match panel_var {
        Some(pvar) => {
            let vars = crate::commands::resolve_varlist(session.dataset(), pvar, false)?;
            let [vname] = vars.as_slice() else {
                return Err(SessionError::runtime(103, "too many variables specified"));
            };
            Some(vname.clone())
        }
        None => None,
    };
    let time_var_owned = match time_var {
        Some(tvar) => {
            let vars = crate::commands::resolve_varlist(session.dataset(), tvar, false)?;
            let [vname] = vars.as_slice() else {
                return Err(SessionError::runtime(103, "too many variables specified"));
            };
            Some(vname.clone())
        }
        None => None,
    };
    let panel_var = panel_var_owned.as_deref();
    let time_var = time_var_owned.as_deref();
    let old_format = time_var.and_then(|name| session.dataset().variable(name));
    let old_format = old_format.map_or("", |v| v.display_format.as_str());
    let new_format = opts.time_format.as_deref();
    let new_format = new_format.filter(|_| !opts.generic || time_letter(old_format).is_some());
    let delta = match &opts.delta {
        Some(raw) => read_delta(session, raw, new_format.unwrap_or(old_format))?,
        None => 1.0,
    };
    validate_and_sort_panel_time(session, panel_var, time_var, delta)?;
    // Black-box Stata 19.5: `xtset`/`tsset` declarations (including `delta()`, `yearly`/frequency,
    // and `format(%fmt)`) preserve `c(changed)` so a clean dataset stays clean (`c(changed) == 0`).
    let was_dirty = session.dataset().is_dirty();
    if session.dataset().n_obs() == 0
        && panel_var.is_some()
        && let Some(time_var) = time_var
    {
        // Black-box Stata 19.5: without rows, panels are not declared; only a format is set.
        if let Some(format) = new_format {
            let _ = session.dataset_mut().set_variable_format(time_var, format);
        }
        if !was_dirty {
            session.dataset_mut().mark_clean();
        }
        session.write_output_line("no observations");
        session.r_returns_mut().clear();
        return Ok(());
    }

    session
        .dataset_mut()
        .set_ts_panel(panel_var.map(str::to_string));
    session
        .dataset_mut()
        .set_ts_var(time_var.map(str::to_string));
    if let Some(tvar) = time_var {
        set_ts_delta(session.dataset_mut(), delta);
        if let Some(fmt) = new_format {
            let _ = session.dataset_mut().set_variable_format(tvar, fmt);
        }
    }
    if !was_dirty {
        session.dataset_mut().mark_clean();
    }
    populate_panel_time_returns(session, panel_var, time_var, opts)
}

fn populate_panel_time_returns(
    session: &mut StataSession,
    panel_var: Option<&str>,
    time_var: Option<&str>,
    opts: &PanelOptions,
) -> Result<(), SessionError> {
    let delta = ts_delta(session.dataset());
    for name in [panel_var, time_var].into_iter().flatten() {
        if session.dataset().variable_index(name).is_none() {
            return Err(SessionError::runtime(
                111,
                format!("variable {name} not found"),
            ));
        }
    }
    if panel_var.is_some() && time_var.is_some() && session.dataset().n_obs() == 0 {
        session.r_returns_mut().clear();
        return Ok(());
    }
    let description = (!opts.noquery).then(|| describe_panels(session, panel_var, time_var, delta));

    let mut time_lines = None;
    session.r_returns_mut().clear();
    if let Some(pvar) = panel_var {
        session.r_returns_mut().set_macro("panelvar", pvar);
        if let Some(found) = &description {
            if time_var.is_none()
                && let Some(balanced) = found.balanced
            {
                session.r_returns_mut().set_macro("balanced", balanced);
            }
            if let Some((imin, imax)) = found.imin_max {
                session
                    .r_returns_mut()
                    .set_scalar("imin", StataScalar::from_f64(imin));
                session
                    .r_returns_mut()
                    .set_scalar("imax", StataScalar::from_f64(imax));
            }
        }
    }
    if let Some(tvar) = time_var {
        if let Some(found) = &description {
            if let Some(balanced) = found.balanced {
                session.r_returns_mut().set_macro("balanced", balanced);
            }
            let gaps = f64::from(u8::from(found.gaps));
            session
                .r_returns_mut()
                .set_scalar("gaps", StataScalar::from_f64(gaps));
        }
        let format = session.dataset().variable(tvar);
        let format = format.map_or_else(String::new, |v| v.display_format.clone());
        let returns = session.r_returns_mut();
        returns.set_macro("timevar", tvar);
        if let Some(unit) = time_unit(&format).or(opts.generic.then_some("generic")) {
            returns.set_macro("unit", unit);
        }
        // Whatever the format is, Stata takes its third character.
        if let Some(unit1) = format.chars().nth(2) {
            returns.set_macro("unit1", unit1);
        }
        returns.set_macro("tsfmt", format.as_str());
        returns.set_scalar("tdelta", StataScalar::from_f64(delta));
        if let Some(found) = &description {
            let dot = StataNum::Missing(StataMissing::Dot);
            let (tmin, tmax) = found.tmin_max.unwrap_or((dot, dot));
            let shown = if opts.clocktime {
                "%tcDDmonCCYY_HH:MM:SS.sss"
            } else {
                format.as_str()
            };
            let scalar = |time: StataNum| match time {
                StataNum::Finite(time) => StataScalar::from_f64(time),
                StataNum::Missing(code) => StataScalar::Missing(code),
            };
            let text = |time: StataNum| {
                let text = format_display(time, shown).unwrap_or_default();
                text.trim().to_string()
            };
            returns.set_scalar("tmin", scalar(tmin));
            returns.set_scalar("tmax", scalar(tmax));
            returns.set_macro("tmins", text(tmin));
            returns.set_macro("tmaxs", text(tmax));
            let words = delta_in_words(delta, &format);
            let indent = if panel_var.is_some() { " " } else { "" };
            let range = format!("{} to {}", text(tmin), text(tmax));
            time_lines = Some((
                format!("{indent}Time variable: {tvar}, {range}"),
                format!("{indent}        Delta: {words}"),
            ));
            returns.set_macro("tdeltas", words);
        }
    }

    let Some(found) = description else {
        return Ok(());
    };
    session.write_output_line("");
    if let Some(pvar) = panel_var {
        let balance = found.balanced.map(|balanced| format!(" ({balanced})"));
        let balance = balance.unwrap_or_default();
        session.write_output_line(&format!("Panel variable: {pvar}{balance}"));
    }
    if let Some((time, delta)) = time_lines {
        session.write_output_line(&time);
        session.write_output_line(&delta);
    }

    Ok(())
}

/// Describe the rows by the panel and the time variable, which exist, or take the description from
/// memory while their cells are the same.
fn describe_panels(
    session: &mut StataSession,
    panel_var: Option<&str>,
    time_var: Option<&str>,
    delta: f64,
) -> PanelDescription {
    let cells = PanelCells::of(session, panel_var, time_var, delta);
    if let Some((described, description)) = session.panel_memory.described
        && described == cells
    {
        return description;
    }
    let variable = |name: Option<&str>| session.dataset().variable(name?);
    let panel = variable(panel_var);
    let (balanced, gaps) = match time_var {
        Some(time) => panel_balance(session, panel_var, time, delta),
        None => {
            let balanced = panel_var.map(|panel| panel_only_balance(session, panel));
            (balanced, false)
        }
    };
    let description = PanelDescription {
        imin_max: panel.and_then(finite_min_max),
        // Black-box Stata 19.5: `r(tmin)`/`r(tmax)` skip rows whose panel value is `.` (while
        // keeping finite panels and extended missing `.a`..`.z`). Without panels, they are
        // those of the first row and of as many rows as have a time other than `.`.
        tmin_max: variable(time_var).and_then(|time| match panel {
            Some(_) => finite_min_max_excluding_dot_panel(time, panel)
                .map(|(min, max)| (StataNum::Finite(min), StataNum::Finite(max))),
            None => {
                let at = |row: usize| time.data().get_num(row);
                let dot = Some(StataNum::Missing(StataMissing::Dot));
                let count = (0..time.len()).filter(|&row| at(row) != dot).count();
                Some((at(0)?, at(count.max(1) - 1)?))
            }
        }),
        balanced,
        gaps,
    };
    session.panel_memory.described = Some((cells, description));
    description
}

/// `r(balanced)` for panel-only `xtset panelvar` (black-box Stata 19.5): `"balanced"` when
/// `_N > 0` and every distinct `PanelKey` (including distinct missing codes) has the same
/// observation count; otherwise `"unbalanced"`.
fn panel_only_balance(session: &StataSession, panel_var: &str) -> &'static str {
    let dataset = session.dataset();
    let column = dataset.variable_index(panel_var);
    let is_numeric = |&column: &usize| dataset.variables()[column].storage_type().is_numeric();
    let Some(column) = column.filter(is_numeric) else {
        return "unbalanced";
    };
    let rows = vec![true; dataset.n_obs()];
    let panels = dataset.column_levels(column, &rows, session.processors());
    let mut counts = vec![0_usize; panels.first_rows.len()];
    for &panel in &panels.codes {
        counts[panel as usize] += 1;
    }
    if !counts.is_empty() && counts.iter().all(|&count| count == counts[0]) {
        "balanced"
    } else {
        "unbalanced"
    }
}

/// `r(balanced)` / `r(gaps)` of `tsset` / `xtset` with a time variable (black-box Stata 19.5), for
/// data that [`validate_and_sort_panel_time`] has sorted and accepted: each panel (missing codes and
/// panels whose time values are all missing included) is one run of rows with ascending, distinct
/// times. Sets `r(gaps) = 1` if any panel has consecutive finite times more than `delta` apart, returns
/// `None` for `r(balanced)` when `_N == 0` or no panel variable is set, `"unbalanced"` if panels
/// differ in finite-time count, `"strongly balanced"` if all panels share the same positive count
/// and every finite time appears across all non-`.` panels, else `"weakly balanced"`.
fn panel_balance(
    session: &StataSession,
    panel_var: Option<&str>,
    time_var: &str,
    delta: f64,
) -> (Option<&'static str>, bool) {
    let dataset = session.dataset();
    let n_obs = dataset.n_obs();
    let Some(t_var) = dataset.variable(time_var) else {
        return (None, false);
    };
    let p_var = panel_var.and_then(|p| dataset.variable(p));
    if n_obs == 0 {
        return (None, false);
    }

    let time = |row: usize| t_var.data().get_num(row).and_then(StataNum::finite);
    let mut starts = vec![0usize];
    let mut any_missing_t = false;
    let mut any_finite_t = false;
    let mut gaps = false;
    let mut previous = None;
    for row in 0..n_obs {
        let t = time(row);
        if row > 0 && p_var.is_some_and(|p| p.data().cmp_rows(row - 1, row) != Ordering::Equal) {
            starts.push(row);
        } else if let (Some(a), Some(b)) = (previous, t) {
            gaps |= b - a > delta;
        } else if row > 0 && p_var.is_none() && t.is_none() {
            // Without panels, `.a`..`.z` always make a gap.
            let dot = Some(StataNum::Missing(StataMissing::Dot));
            gaps |= t_var.data().get_num(row) != dot;
        }
        any_finite_t |= t.is_some();
        any_missing_t |= t.is_none();
        previous = t;
    }
    if p_var.is_none() {
        return (None, gaps);
    }

    // Black-box Stata 19.5: if any observation has missing time, the panel is `"weakly balanced"`
    // when *every* time value is missing (even with unequal panel sizes) and `"unbalanced"`
    // whenever both finite and missing times coexist (even with equal counts per panel).
    if any_missing_t {
        return (
            Some(if any_finite_t {
                "unbalanced"
            } else {
                "weakly balanced"
            }),
            gaps,
        );
    }

    let len = n_obs / starts.len();
    if starts
        .iter()
        .enumerate()
        .any(|(i, &start)| start != i * len)
        || starts.len() * len != n_obs
    {
        return (Some("unbalanced"), gaps);
    }
    let is_dot = |row: usize| {
        p_var.and_then(|p| p.data().get_num(row)) == Some(StataNum::Missing(StataMissing::Dot))
    };
    let strongly = if starts.iter().any(|&start| is_dot(start)) {
        // The times of the `.` panel count, but the panel itself does not.
        let mut time_freq: HashMap<u64, usize> = HashMap::new();
        for t in (0..n_obs).filter_map(time) {
            *time_freq.entry(canonical_f64_bits(t)).or_insert(0) += 1;
        }
        time_freq.values().all(|&count| count == starts.len() - 1)
    } else {
        (len..n_obs).all(|row| time(row) == time(row - len))
    };
    let balanced = if strongly {
        "strongly balanced"
    } else {
        "weakly balanced"
    };
    (Some(balanced), gaps)
}

fn validate_numeric_var(var: &StataVariable, role: &str) -> Result<(), SessionError> {
    if !var.storage_type().is_numeric() {
        return Err(SessionError::type_mismatch(format!(
            "{role} {} must be numeric",
            var.name
        )));
    }
    Ok(())
}

fn validate_numeric_integer_var(var: &StataVariable, role: &str) -> Result<(), SessionError> {
    validate_numeric_var(var, role)?;
    if !var.data().has_whole_numbers() {
        return Err(SessionError::runtime(
            451,
            format!("{role} {} may not contain noninteger values", var.name),
        ));
    }
    Ok(())
}

fn finite_min_max(var: &StataVariable) -> Option<(f64, f64)> {
    finite_min_max_excluding_dot_panel(var, None)
}

fn finite_min_max_excluding_dot_panel(
    var: &StataVariable,
    panel_var: Option<&StataVariable>,
) -> Option<(f64, f64)> {
    let mut min_v = f64::INFINITY;
    let mut max_v = f64::NEG_INFINITY;
    let mut found = false;
    for row in 0..var.len() {
        if let Some(pv) = panel_var
            && matches!(
                pv.data().get_num(row),
                Some(StataNum::Missing(StataMissing::Dot))
            )
        {
            continue;
        }
        if let Some(StataNum::Finite(v)) = var.data().get_num(row) {
            min_v = min_v.min(v);
            max_v = max_v.max(v);
            found = true;
        }
    }
    if found { Some((min_v, max_v)) } else { None }
}

// =============================================================================================
// xtsum — Summarize panel data (overall, between, and within)
// =============================================================================================

/// Execute `xtsum [varlist] [if] [in]`.
///
/// Black-box Stata 19.5: `i(varname)` declares the panels and stays. The time is kept if it fits them,
/// and taken away otherwise. An error leaves no `r()`.
pub fn exec_xtsum(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let done = declare_and_summarize(session, rest);
    if done.is_err() {
        session.r_returns_mut().clear();
    }
    done
}

fn declare_and_summarize(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let mut panel = None;
    for opt in parse_options(opts_raw)? {
        if opt.raw_name != "i" {
            return Err(SessionError::option_not_allowed(&opt.raw_name));
        }
        panel = Some(panel_option(session, &opt, &panel)?);
    }
    let summarize =
        |s: &mut StataSession| run_with_ts_varlist(s, main, true, true, summarize_panels);
    let Some(panel) = panel.flatten() else {
        return summarize(session);
    };
    let (names, if_expr, in_range) = crate::commands::extract_if_in(main)?;
    let lags = rewrite_ts_varlist(session.dataset(), main, true)?.is_some();
    if !lags {
        crate::commands::resolve_varlist(session.dataset(), &names, true)?;
    }
    let operators = check_operators(session.dataset(), lags, if_expr.as_deref())?;
    let before = session.dataset().clone();
    let order = declare_for_summary(session, &panel)?;
    let done = if operators || needs_order(if_expr.as_deref(), in_range.as_ref()) {
        in_order(session, order.as_deref(), summarize)
    } else {
        summarize(session)
    };
    // Stata finds a wrong name before it declares anything, but lags without a time only after it.
    let timeless = operators && session.dataset().ts_var().is_none();
    if matches!(&done, Err(err) if !(timeless && err.rc() == 111)) {
        *session.dataset_mut() = before;
    }
    done
}

/// Declares the panels of `xtsum, i()` and returns the order of the rows, `None` as they stand. The rows
/// count in the order of the old time, even if that does not fit and is taken away then.
fn declare_for_summary(
    session: &mut StataSession,
    panel: &str,
) -> Result<Option<Vec<usize>>, SessionError> {
    session.dataset_mut().sync_legacy_iis_tis_for_xt(false);
    adopt_old_time(session.dataset_mut());
    let data = session.dataset();
    let delta = ts_delta(data);
    let mut order = None;
    let time = data
        .ts_var()
        .map(|time| declared_name(data, time))
        .transpose();
    let kept = matches!(&time, Ok(Some(time))
        if declare_in_place(session, panel, Some(time), delta, &mut order).is_ok());
    if !kept {
        declare_in_place(session, panel, None, delta, &mut None)?;
    }
    time.map(|_| order)
}

/// The variable that a declared name stands for: its own, or one that it is short for.
fn declared_name(data: &crate::dataset::StataDataset, name: &str) -> Result<String, SessionError> {
    let found = crate::commands::resolve_varlist(data, name, false)?;
    Ok(found.into_iter().next().unwrap_or_default())
}

fn summarize_panels(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (var_raw, if_expr, in_range) = crate::commands::extract_if_in(rest)?;
    let vars = if var_raw.trim().is_empty() {
        session
            .dataset()
            .variables()
            .iter()
            .filter(|v| v.storage_type().is_numeric())
            .map(|v| v.name.clone())
            .collect::<Vec<_>>()
    } else {
        crate::commands::stats::resolve_varlist_as_listed(session.dataset(), var_raw.trim(), false)?
    };
    let mask = crate::commands::eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    session.dataset_mut().sync_legacy_iis_tis_for_xt(false);
    let panel_var = session
        .dataset()
        .ts_panel()
        .map(str::to_string)
        .ok_or_else(|| SessionError::runtime(459, "panel variable not set"))?;
    let ds = session.dataset();
    // Black-box Stata 19.5: a declared time that is lost stops it as well, unless its name is short
    // for that of another variable.
    if let Some(time) = ds.ts_var() {
        crate::commands::resolve_varlist(ds, time, false)?;
    }
    let n_obs = ds.n_obs();
    let p_var = ds
        .variable(&panel_var)
        .ok_or_else(|| SessionError::runtime(111, format!("variable {panel_var} not found")))?;
    validate_numeric_var(p_var, "panel variable")?;

    let mut panel_keys: Vec<Option<PanelKey>> = Vec::with_capacity(n_obs);
    for row in 0..n_obs {
        panel_keys.push(p_var.data().get_num(row).map(PanelKey::from_num));
    }

    let mut last_stats: Option<[(&'static str, f64); 13]> = None;
    let mut output_lines = Vec::new();
    for vname in &vars {
        let Some(var) = session.dataset().variable(vname) else {
            return Err(SessionError::runtime(
                111,
                format!("variable {vname} not found"),
            ));
        };
        let mut by_panel: BTreeMap<PanelKey, Vec<f64>> = BTreeMap::new();
        let mut all_vals: Vec<f64> = Vec::new();
        for row in 0..n_obs {
            if !mask[row] {
                continue;
            }
            let Some(pk) = panel_keys[row] else {
                continue;
            };
            if let Some(StataNum::Finite(x)) = var.data().get_num(row) {
                all_vals.push(x);
                by_panel.entry(pk).or_default().push(x);
            }
        }
        let n_total = all_vals.len() as f64;
        let n_panels = by_panel.len() as f64;
        if all_vals.is_empty() {
            last_stats = Some([
                ("N", 0.0),
                ("n", 0.0),
                ("Tbar", f64::NAN),
                ("mean", f64::NAN),
                ("sd", f64::NAN),
                ("min", f64::NAN),
                ("max", f64::NAN),
                ("sd_b", f64::NAN),
                ("min_b", f64::NAN),
                ("max_b", f64::NAN),
                ("sd_w", f64::NAN),
                ("min_w", f64::NAN),
                ("max_w", f64::NAN),
            ]);
            continue;
        }
        let mean = all_vals.iter().sum::<f64>() / n_total;
        let sd = if n_total > 1.0 {
            (all_vals.iter().map(|&x| (x - mean).powi(2)).sum::<f64>() / (n_total - 1.0)).sqrt()
        } else {
            f64::NAN
        };
        let min_all = all_vals.iter().copied().fold(f64::INFINITY, f64::min);
        let max_all = all_vals.iter().copied().fold(f64::NEG_INFINITY, f64::max);

        let panel_means: Vec<f64> = by_panel
            .values()
            .map(|vs| vs.iter().sum::<f64>() / (vs.len() as f64))
            .collect();
        let mean_b = panel_means.iter().sum::<f64>() / n_panels;
        let sd_b = if n_panels > 1.0 {
            (panel_means
                .iter()
                .map(|&m| (m - mean_b).powi(2))
                .sum::<f64>()
                / (n_panels - 1.0))
                .sqrt()
        } else {
            f64::NAN
        };
        let min_b = panel_means.iter().copied().fold(f64::INFINITY, f64::min);
        let max_b = panel_means
            .iter()
            .copied()
            .fold(f64::NEG_INFINITY, f64::max);

        let mut ss_w = 0.0;
        let mut min_w = f64::INFINITY;
        let mut max_w = f64::NEG_INFINITY;
        for (vs, &pm) in by_panel.values().zip(&panel_means) {
            for &x in vs {
                let d = x - pm;
                ss_w += d * d;
                let centered = d + mean;
                min_w = min_w.min(centered);
                max_w = max_w.max(centered);
            }
        }
        let sd_w = if n_total > 1.0 {
            (ss_w / (n_total - 1.0)).sqrt()
        } else {
            f64::NAN
        };
        let tbar = n_total / n_panels;

        output_lines.push(format!(
            "{vname:<12} overall | Mean={mean:10.4} SD={sd:10.4} Min={min_all:10.4} Max={max_all:10.4} N={n_total:.0}"
        ));
        output_lines.push(format!(
            "{:<12} between |              SD={sd_b:10.4} Min={min_b:10.4} Max={max_b:10.4} n={n_panels:.0}",
            ""
        ));
        output_lines.push(format!(
            "{:<12} within  |              SD={sd_w:10.4} Min={min_w:10.4} Max={max_w:10.4} T-bar={tbar:.4}",
            ""
        ));

        last_stats = Some([
            ("N", n_total),
            ("n", n_panels),
            ("Tbar", tbar),
            ("mean", mean),
            ("sd", sd),
            ("min", min_all),
            ("max", max_all),
            ("sd_b", sd_b),
            ("min_b", min_b),
            ("max_b", max_b),
            ("sd_w", sd_w),
            ("min_w", min_w),
            ("max_w", max_w),
        ]);
    }

    session.r_returns_mut().clear();
    if let Some(stats) = last_stats {
        for (k, v) in stats {
            session
                .r_returns_mut()
                .set_scalar(k, StataScalar::from_f64(v));
        }
    }
    for line in output_lines {
        session.write_output_line(&line);
    }
    Ok(())
}

// =============================================================================================
// xtdescribe — Describe pattern of panel data
// =============================================================================================

/// The panel and the time variable of `xtdescribe`. Black-box Stata 19.5: `i()` and `t()` declare them
/// and stay. What only one of them gives, the settings must have; `t()` sets `delta()` back to 1. The
/// settings are checked in any case: the data may have changed. Last comes the order of the rows by both,
/// `None` where they are in order.
fn described_panels(
    session: &mut StataSession,
    panel: Option<String>,
    time: Option<String>,
) -> Result<(String, String, Option<Vec<usize>>), SessionError> {
    adopt_old_time(session.dataset_mut());
    let data = session.dataset();
    let delta = if time.is_some() { 1.0 } else { ts_delta(data) };
    let own = |name: Option<&str>| name.map(str::to_string);
    let panel = panel
        .or_else(|| own(data.ts_panel().or_else(|| data.iis_panel())))
        .ok_or_else(|| SessionError::runtime(459, "panel variable not set"))?;
    let time = match (time, data.ts_var()) {
        (Some(time), _) => time,
        (None, Some(time)) => declared_name(data, time)?,
        (None, None) => return Err(SessionError::runtime(459, "time variable not set")),
    };
    let mut order = None;
    declare_in_place(session, &panel, Some(&time), delta, &mut order)?;
    Ok((panel, time, order))
}

/// Execute `xtdescribe [if] [in] [, patterns(#) width(#)]`.
pub fn exec_xtdescribe(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let mut max_patterns = 9usize;
    let (mut panel, mut time) = (None, None);
    for opt in parse_options(opts_raw)? {
        let l = opt.name.to_ascii_lowercase();
        match l.as_str() {
            _ if opt.raw_name == "i" => panel = Some(panel_option(session, &opt, &panel)?),
            _ if opt.raw_name == "t" => time = Some(panel_option(session, &opt, &time)?),
            "p" | "pa" | "pat" | "patt" | "patte" | "patter" | "pattern" | "patterns" => {
                if let Some(a) = opt.arg.as_deref() {
                    max_patterns = a.trim().parse().unwrap_or(9);
                }
            }
            "w" | "wi" | "wid" | "widt" | "width" => {}
            _ => {
                return Err(SessionError::syntax(format!(
                    "option {} not allowed on xtdescribe",
                    opt.name
                )));
            }
        }
    }
    let (extra, if_expr, in_range) = crate::commands::extract_if_in(main)?;
    if !extra.trim().is_empty() {
        return Err(SessionError::syntax("xtdescribe takes no varlist"));
    }
    check_operators(session.dataset(), false, if_expr.as_deref())?;
    let before = session.dataset().clone();
    session.dataset_mut().sync_legacy_iis_tis_for_xt(false);
    let described = described_panels(session, panel.flatten(), time.flatten());
    let (panel_var, time_var, order) =
        described.inspect_err(|_| session.r_returns_mut().clear())?;
    let choose = |s: &mut StataSession| {
        crate::commands::eval_row_mask(s, if_expr.as_deref(), in_range.as_ref())
    };
    let chosen = if needs_order(if_expr.as_deref(), in_range.as_ref()) {
        in_order(session, order.as_deref(), choose).map(|chosen| {
            let Some(order) = order else {
                return chosen;
            };
            let mut mask = vec![false; chosen.len()];
            for (on, row) in chosen.into_iter().zip(order) {
                mask[row] = on;
            }
            mask
        })
    } else {
        choose(session)
    };
    // Stata finds a wrong name before it declares anything.
    let mask = chosen.inspect_err(|_| *session.dataset_mut() = before)?;
    // Black-box Stata 19.5: `xtdescribe` normalizes `_TSdelta` (preserving its numeric value, e.g.
    // decimal `"2"` -> `%21x` `"+1.0000000000000X+001"`) and ensures `_TSitrvl = "1"` while
    // preserving `c(changed)`.
    let was_dirty = session.dataset().is_dirty();
    let delta = ts_delta(session.dataset());
    set_ts_delta(session.dataset_mut(), delta);
    session
        .dataset_mut()
        .set_characteristic(CHAR_TARGET_DTA, "_TSitrvl", "1");
    if !was_dirty {
        session.dataset_mut().mark_clean();
    }
    let ds = session.dataset();
    let n_obs = ds.n_obs();
    let p_var = ds
        .variable(&panel_var)
        .ok_or_else(|| SessionError::runtime(111, format!("variable {panel_var} not found")))?;
    validate_numeric_var(p_var, "panel variable")?;
    let t_var = ds
        .variable(&time_var)
        .ok_or_else(|| SessionError::runtime(111, format!("variable {time_var} not found")))?;
    validate_numeric_integer_var(t_var, "time variable")?;

    // Black-box Stata 19.5: `xtdescribe` skips `p == .` (while keeping extended missing `.a`..`.z`)
    // and counts every in-sample observation per panel (including rows with missing `t`), while
    // building the pattern columns from finite `t` values.
    let mut used = mask;
    if p_var.data().any_missing(&used) {
        let dot = Some(StataNum::Missing(StataMissing::Dot));
        for (row, on) in used.iter_mut().enumerate() {
            *on = *on && p_var.data().get_num(row) != dot;
        }
    }
    let levels = |name: &str, used: &[bool]| {
        let column = ds.variable_index(name).expect("validated");
        ds.column_levels(column, used, session.processors())
    };
    let panels = levels(&panel_var, &used);
    t_var.data().unselect_missing(&mut used);
    let times = levels(&time_var, &used);
    let n_times = times.first_rows.len();

    let mut counts = vec![0.0; panels.first_rows.len()];
    // Where the times of each panel end up in `panel_times`.
    let mut ends = vec![0_usize; panels.first_rows.len() + 1];
    for (&panel, &time) in panels.codes.iter().zip(&times.codes) {
        if panel != ColumnLevels::NONE {
            counts[panel as usize] += 1.0;
            ends[panel as usize + 1] += usize::from(time != ColumnLevels::NONE);
        }
    }
    counts.sort_unstable_by(f64::total_cmp);
    let n = counts.len() as f64;
    let total: f64 = counts.iter().sum();

    session.r_returns_mut().clear();
    if counts.is_empty() {
        if n_obs > 0 {
            for name in ["N", "r"] {
                let returns = session.r_returns_mut();
                returns.set_scalar(name, StataScalar::Float(0.0));
            }
        }
        return Err(SessionError::runtime(
            459,
            "something that should be true of your data is not",
        ));
    }
    // Black-box Stata 19.5: `xtdescribe` requires at least 2 distinct finite time values; with
    // `<= 1` distinct time it records `r(N)` (`0` when all times are missing, else the number of
    // non-`.` panels) and returns `r(459)`.
    if n_times < 2 {
        let r_n = if n_times == 0 { 0.0 } else { n };
        session
            .r_returns_mut()
            .set_scalar("N", StataScalar::from_f64(r_n));
        return Err(SessionError::runtime(
            459,
            "something that should be true of your data is not",
        ));
    }
    let mean = total / n;
    let m2: f64 = counts.iter().map(|&c| (c - mean).powi(2)).sum();
    let var = if n > 1.0 { m2 / (n - 1.0) } else { f64::NAN };
    let sd = var.sqrt();
    let s2_pop = m2 / n;
    let skew = if s2_pop > 0.0 {
        (counts.iter().map(|&c| (c - mean).powi(3)).sum::<f64>() / n) / s2_pop.powf(1.5)
    } else {
        f64::NAN
    };
    let kurt = if s2_pop > 0.0 {
        (counts.iter().map(|&c| (c - mean).powi(4)).sum::<f64>() / n) / (s2_pop * s2_pop)
    } else {
        f64::NAN
    };

    for (k, v) in [
        ("N", n),
        ("sum_w", n),
        ("mean", mean),
        ("Var", var),
        ("sd", sd),
        ("skewness", skew),
        ("kurtosis", kurt),
        ("sum", total),
        ("min", counts[0]),
        ("max", *counts.last().unwrap()),
        ("p1", detail_percentile(&counts, 1.0)),
        ("p5", detail_percentile(&counts, 5.0)),
        ("p10", detail_percentile(&counts, 10.0)),
        ("p25", detail_percentile(&counts, 25.0)),
        ("p50", detail_percentile(&counts, 50.0)),
        ("p75", detail_percentile(&counts, 75.0)),
        ("p90", detail_percentile(&counts, 90.0)),
        ("p95", detail_percentile(&counts, 95.0)),
        ("p99", detail_percentile(&counts, 99.0)),
    ] {
        session
            .r_returns_mut()
            .set_scalar(k, StataScalar::from_f64(v));
    }

    // The times of the first panel, those of the second, and so on.
    for panel in 1..ends.len() {
        ends[panel] += ends[panel - 1];
    }
    let mut panel_times = vec![0_u32; ends[ends.len() - 1]];
    let mut next = ends.clone();
    for (&panel, &time) in panels.codes.iter().zip(&times.codes) {
        if time != ColumnLevels::NONE {
            panel_times[next[panel as usize]] = time;
            next[panel as usize] += 1;
        }
    }
    // A pattern is the list of its times in ascending order.
    let mut patterns: HashMap<Vec<u32>, usize, FxBuildHasher> = HashMap::default();
    let mut pattern: Vec<u32> = Vec::new();
    for bounds in ends.windows(2) {
        pattern.clear();
        pattern.extend(&panel_times[bounds[0]..bounds[1]]);
        if !pattern.is_sorted() {
            pattern.sort_unstable();
        }
        pattern.dedup();
        if let Some(count) = patterns.get_mut(&pattern) {
            *count += 1;
        } else {
            patterns.insert(pattern.clone(), 1);
        }
    }
    let mut sorted_pats: Vec<(Vec<u32>, usize)> = patterns.into_iter().collect();
    // The most frequent ones first, then those that lack the first time in which two differ.
    let by_first_gap = |a: &[u32], b: &[u32]| match a.iter().zip(b).find(|(a, b)| a != b) {
        Some((a, b)) => b.cmp(a),
        None => a.len().cmp(&b.len()),
    };
    sorted_pats.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| by_first_gap(&a.0, &b.0)));

    session.write_output_line(&format!("{panel_var}: n = {}", counts.len()));
    session.write_output_line(&format!("{time_var}: T = {n_times}"));
    for (times, cnt) in sorted_pats.into_iter().take(max_patterns) {
        let mut pat = vec![b'.'; n_times];
        times.iter().for_each(|&time| pat[time as usize] = b'1');
        let pat = String::from_utf8_lossy(&pat);
        let pct = 100.0 * (cnt as f64) / n;
        session.write_output_line(&format!("{cnt:>8}  {pct:6.2}%  {pat}"));
    }
    Ok(())
}

// =============================================================================================
// dfuller — Augmented Dickey-Fuller unit-root test
// =============================================================================================

/// Fuller (1976, Table 8.5.2) finite-sample critical values linearly interpolated over
/// `N in {25, 50, 100, 250, 500, inf}`.
fn dfuller_critical_values(n: f64, noconstant: bool, trend: bool) -> (f64, f64, f64) {
    const GRID: [f64; 5] = [25.0, 50.0, 100.0, 250.0, 500.0];
    let (c1, c5, c10): ([f64; 6], [f64; 6], [f64; 6]) = if noconstant {
        (
            [-2.66, -2.62, -2.60, -2.58, -2.58, -2.58],
            [-1.95, -1.95, -1.95, -1.95, -1.95, -1.95],
            [-1.60, -1.61, -1.61, -1.62, -1.62, -1.62],
        )
    } else if trend {
        (
            [-4.38, -4.15, -4.04, -3.99, -3.98, -3.96],
            [-3.60, -3.50, -3.45, -3.43, -3.42, -3.41],
            [-3.24, -3.18, -3.15, -3.13, -3.13, -3.12],
        )
    } else {
        (
            [-3.75, -3.58, -3.51, -3.46, -3.44, -3.43],
            [-3.00, -2.93, -2.89, -2.88, -2.87, -2.86],
            [-2.63, -2.60, -2.58, -2.57, -2.57, -2.57],
        )
    };
    let interp = |vals: [f64; 6]| -> f64 {
        if n <= GRID[0] {
            return vals[0];
        }
        for i in 0..4 {
            if n <= GRID[i + 1] {
                let w = (n - GRID[i]) / (GRID[i + 1] - GRID[i]);
                return vals[i] + w * (vals[i + 1] - vals[i]);
            }
        }
        vals[5]
    };
    (interp(c1), interp(c5), interp(c10))
}

/// MacKinnon (1994, JBES 12(2):167-176, Tables 3 & 4) approximate p-value for Dickey-Fuller `Zt`.
pub(crate) fn mackinnon_p(z: f64, trend: bool) -> f64 {
    use statrs::distribution::{ContinuousCDF, Normal};
    if !z.is_finite() {
        return f64::NAN;
    }
    // Clamp outside the monotone polynomial domain so extreme negative `z` never bends back up
    // past the quadratic vertex (`-b1/(2*b2)`) and extreme positive `z` never bends back down
    // past the cubic peak.
    let arg = if trend {
        let z_left_vertex = -1.6047 / (2.0 * 0.049_588);
        if z <= z_left_vertex {
            return 0.0;
        }
        // Cubic derivative `0.61654 - 2*0.37956*z - 3*0.060285*z^2 = 0` positive root ~ 0.696.
        if z >= 0.695 {
            return 1.0;
        }
        if z <= -2.89 {
            3.2512 + 1.6047 * z + 0.049_588 * z * z
        } else {
            2.5261 + 0.61654 * z - 0.37956 * z * z - 0.060_285 * z * z * z
        }
    } else {
        let z_left_vertex = -1.4412 / (2.0 * 0.038_269);
        if z <= z_left_vertex {
            return 0.0;
        }
        // Cubic derivative `0.93202 - 2*0.12745*z - 3*0.010368*z^2 = 0` positive root ~ 2.74.
        if z >= 2.74 {
            return 1.0;
        }
        if z <= -1.61 {
            2.1659 + 1.4412 * z + 0.038_269 * z * z
        } else {
            1.7339 + 0.93202 * z - 0.12745 * z * z - 0.010_368 * z * z * z
        }
    };
    Normal::new(0.0, 1.0).map_or(f64::NAN, |d| d.cdf(arg))
}

/// The series of one panel in the order of time, for `dfuller` and `pperron`.
struct SingleTsSeries {
    declared: DeclaredSeries,
    /// The rows with a number in the panels of the sample.
    periods: Periods,
    values: Vec<f64>,
    /// The places of the sample in `periods`, ascending.
    sample: Vec<usize>,
}

impl SingleTsSeries {
    /// The time at `places`, counted from 1 at the start of the sample.
    fn trend(&self, places: &[usize]) -> Cow<'_, [f64]> {
        let step = |&place: &usize| self.declared.step(self.periods.at(place));
        let first = self.sample.iter().map(step).reduce(f64::min);
        let first = first.unwrap_or(0.0);
        places
            .iter()
            .map(|place| step(place) - first + 1.0)
            .collect()
    }
}
fn extract_single_ts_series(
    ds: &crate::dataset::StataDataset,
    mask: &[bool],
    var_name: &str,
) -> Result<SingleTsSeries, SessionError> {
    let y_var = ds
        .variable(var_name)
        .ok_or_else(|| SessionError::runtime(111, format!("variable {var_name} not found")))?;
    if !y_var.storage_type().is_numeric() {
        return Err(SessionError::type_mismatch(format!(
            "variable {var_name} must be numeric"
        )));
    }
    // Black-box Stata 19.5: a panel without a number counts for r(459) too.
    let declared = DeclaredSeries::of_one_panel(ds, mask)?;
    let mask = rows_with_numbers(ds, mask, var_name);
    if declared.sample(&mask).next().is_none() {
        return Err(SessionError::runtime(2000, "no observations"));
    }
    let number = |(row, key)| match y_var.data().get_num(row) {
        Some(StataNum::Finite(_)) => Some((key, row)),
        _ => None,
    };
    let known = declared.around(&mask).filter_map(number);
    let (periods, known): (_, Vec<_>) = Periods::new(known.collect());
    let values = known
        .iter()
        .filter_map(|&row| y_var.data().get_num(row)?.finite());
    let sample = (0..known.len()).filter(|&place| mask[known[place]]);
    Ok(SingleTsSeries {
        values: values.collect(),
        sample: sample.collect(),
        declared,
        periods,
    })
}

/// Execute `dfuller varname [if] [in] [, noconstant trend drift regress lags(#)]`.
pub fn exec_dfuller(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let mut noconstant = false;
    let mut trend = false;
    let mut drift = false;
    let mut lags = 0usize;
    for opt in parse_options(opts_raw)? {
        let l = opt.name.to_ascii_lowercase();
        match l.as_str() {
            "noc" | "noco" | "nocon" | "nocons" | "noconst" | "noconsta" | "noconstan"
            | "noconstant" => noconstant = true,
            "tr" | "tre" | "tren" | "trend" => trend = true,
            "dr" | "dri" | "drif" | "drift" => drift = true,
            "reg" | "regr" | "regre" | "regres" | "regress" => {}
            "l" | "la" | "lag" | "lags" => {
                let raw = opt.arg.as_deref().unwrap_or("").trim();
                lags = raw
                    .parse::<usize>()
                    .map_err(|_| SessionError::syntax(format!("lags({raw}) invalid")))?;
            }
            _ => {
                return Err(SessionError::syntax(format!(
                    "option {} not allowed on dfuller",
                    opt.name
                )));
            }
        }
    }
    if noconstant && (trend || drift) {
        return Err(SessionError::syntax(
            "noconstant may not be combined with trend or drift",
        ));
    }
    if trend && drift {
        return Err(SessionError::syntax("trend and drift may not be combined"));
    }
    let (var_raw, if_expr, in_range) = crate::commands::extract_if_in(main)?;
    let vars = crate::commands::resolve_varlist(session.dataset(), var_raw.trim(), false)?;
    let [var_name] = vars.as_slice() else {
        return Err(SessionError::runtime(103, "too many variables specified"));
    };
    let mask = crate::commands::eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    let series = extract_single_ts_series(session.dataset(), &mask, var_name)?;
    let (periods, step) = (&series.periods, series.declared.period);

    // Build ADF regression: `D.y_t = rho * L.y_t + sum_{j=1..=lags} g_j * D.L^j.y_t [+ c] [+ b*t]`.
    let n_cols = 1 + lags + usize::from(!noconstant) + usize::from(trend);
    let kept = periods.with_lags(&series.sample, 1..=lags.saturating_add(1), step);
    let n = kept.len();
    if n <= n_cols {
        return Err(SessionError::runtime(2001, "insufficient observations"));
    }
    let nf = n as f64;
    let df_r = (n - n_cols) as f64;
    let places: Vec<usize> = kept.iter().map(|&i| series.sample[i]).collect();
    // From the period before; not read where there is none.
    let change = |place: usize| {
        let before = periods.earlier(place, 1, step);
        before.map_or(f64::NAN, |before| {
            series.values[place] - series.values[before]
        })
    };
    let changes: Vec<f64> = (0..series.values.len()).map(change).collect();
    let before = periods.lagged(&places, 1, step);
    let mut columns = vec![values_at(&series.values, &before)];
    for lag in 1..=lags {
        columns.push(values_at(&changes, &periods.lagged(&places, lag, step)));
    }
    if trend {
        columns.push(series.trend(&places));
    }
    if !noconstant {
        columns.push(Cow::Owned(vec![1.0; n]));
    }
    columns.push(values_at(&changes, &places));

    // Form X'X and X'y and solve via Gauss-Jordan inversion.
    let regressors: Vec<usize> = (0..n_cols).collect();
    let solution = solve_each(&pair_sums(&columns, n, 0.0), &regressors, &[n_cols]);
    let zt = if let Some((b, inv)) = solution {
        let x: Vec<&[f64]> = columns[..n_cols].iter().map(|x| &**x).collect();
        let (_, rss) = residuals(&x, &b[0], &columns[n_cols]);
        let s2 = rss / df_r;
        let se0 = (s2 * inv[0]).max(0.0).sqrt();
        if se0 > 0.0 { b[0][0] / se0 } else { f64::NAN }
    } else {
        f64::NAN
    };

    let (cv1, cv5, cv10, p_val) = if drift {
        let c1 = -crate::runtime::expr_ext::eval_inv_t_tail_pub(df_r, 0.01).unwrap_or(f64::NAN);
        let c5 = -crate::runtime::expr_ext::eval_inv_t_tail_pub(df_r, 0.05).unwrap_or(f64::NAN);
        let c10 = -crate::runtime::expr_ext::eval_inv_t_tail_pub(df_r, 0.10).unwrap_or(f64::NAN);
        let p = if zt.is_finite() {
            let two = crate::estimation::result::two_sided_tail(zt, Some(df_r));
            if zt <= 0.0 {
                0.5 * two
            } else {
                1.0 - 0.5 * two
            }
        } else {
            f64::NAN
        };
        (c1, c5, c10, p)
    } else {
        let (c1, c5, c10) = dfuller_critical_values(nf, noconstant, trend);
        let p = if noconstant {
            f64::NAN
        } else if !zt.is_finite() {
            1.0
        } else {
            mackinnon_p(zt, trend)
        };
        (c1, c5, c10, p)
    };

    session.r_returns_mut().clear();
    session
        .r_returns_mut()
        .set_scalar("N", StataScalar::Float(nf));
    session
        .r_returns_mut()
        .set_scalar("lags", StataScalar::Float(lags as f64));
    session
        .r_returns_mut()
        .set_scalar("Zt", StataScalar::from_f64(zt));
    session
        .r_returns_mut()
        .set_scalar("p", StataScalar::from_f64(p_val));
    for (k, v) in [
        ("cv_1", cv1),
        ("cv_5", cv5),
        ("cv_10", cv10),
        ("cv1", cv1),
        ("cv5", cv5),
        ("cv10", cv10),
    ] {
        session
            .r_returns_mut()
            .set_scalar(k, StataScalar::from_f64(v));
    }

    session.write_output_line(&format!(
        "Dickey-Fuller test for unit root ({var_name}): N={n}, lags={lags}, Z(t)={zt:.3}, p={p_val:.4}"
    ));
    Ok(())
}

/// Execute `pperron varname [if] [in] [, lags(#) trend noconstant regress]`.
///
/// Phillips-Perron (1988) unit-root test with Bartlett/Newey-West long-run variance
/// (`lags` defaults to `floor(4 * (T / 100)^(2/9))`) and MacKinnon (1994) p-values.
pub fn exec_pperron(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let mut lags_opt: Option<usize> = None;
    let mut trend = false;
    let mut noconstant = false;
    for opt in parse_options(opts_raw)? {
        let l = opt.name.to_ascii_lowercase();
        match l.as_str() {
            "l" | "la" | "lag" | "lags" => {
                let raw = opt.arg.as_deref().unwrap_or("").trim();
                lags_opt = Some(
                    raw.parse::<usize>()
                        .map_err(|_| SessionError::syntax(format!("lags({raw}) invalid")))?,
                );
            }
            "tr" | "tre" | "tren" | "trend" => trend = true,
            "noc" | "noco" | "nocon" | "nocons" | "noconst" | "noconsta" | "noconstan"
            | "noconstant" => noconstant = true,
            "reg" | "regr" | "regre" | "regres" | "regress" => {}
            _ => {
                return Err(SessionError::syntax(format!(
                    "option {} not allowed on pperron",
                    opt.name
                )));
            }
        }
    }
    if noconstant && trend {
        return Err(SessionError::syntax(
            "options noconstant and trend may not be combined",
        ));
    }
    let (var_raw, if_expr, in_range) = crate::commands::extract_if_in(main)?;
    let vars = crate::commands::resolve_varlist(session.dataset(), var_raw.trim(), false)?;
    let [var_name] = vars.as_slice() else {
        return Err(SessionError::syntax("pperron requires one variable"));
    };
    let mask = crate::commands::eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    let series = extract_single_ts_series(session.dataset(), &mask, var_name)?;
    let (periods, step) = (&series.periods, series.declared.period);
    if series.sample.len() < 3 {
        return Err(SessionError::runtime(2001, "insufficient observations"));
    }

    // Build OLS regression `y_t = rho * y_{t-1} [+ alpha] [+ delta * t] + u_t` using pre-sample
    // lags from `series` and the declared `delta` step.
    let kept = periods.with_lags(&series.sample, 1..=1, step);
    let places: Vec<usize> = kept.iter().map(|&i| series.sample[i]).collect();
    let t_n = places.len();
    let before = periods.lagged(&places, 1, step);
    let mut columns = vec![values_at(&series.values, &before)];
    if !noconstant {
        columns.push(Cow::Owned(vec![1.0; t_n]));
    }
    if trend {
        columns.push(series.trend(&places));
    }
    let k = if t_n > 0 { columns.len() } else { 0 };
    if t_n <= k + 1 {
        return Err(SessionError::runtime(2001, "insufficient observations"));
    }
    columns.push(values_at(&series.values, &places));
    let regressors: Vec<usize> = (0..k).collect();
    let (b, inv) = solve_each(&pair_sums(&columns, t_n, 0.0), &regressors, &[k])
        .ok_or_else(|| SessionError::runtime(498, "collinear regressors in pperron"))?;
    let x: Vec<&[f64]> = columns[..k].iter().map(|x| &**x).collect();
    let (errors, rss) = residuals(&x, &b[0], &columns[k]);
    let tf = t_n as f64;
    let df_r = (t_n - k) as f64;
    let s2 = rss / df_r;
    let se_rho = (s2 * inv[0]).sqrt();
    let rho = b[0][0];
    let t_stat = (rho - 1.0) / se_rho;

    let q = lags_opt.unwrap_or_else(|| (4.0 * (tf / 100.0).powf(2.0 / 9.0)).floor() as usize);
    let gamma0 = rss / tf;
    let mut lam = gamma0;
    let of_places = places.iter().enumerate();
    let (regression, _) = Periods::new(of_places.map(|(i, &p)| (periods.at(p), i)).collect());
    for j in 1..=q {
        let product = |i: usize| {
            let before = regression.earlier(i, j, step)?;
            Some(errors[i] * errors[before])
        };
        let gj = (0..t_n).filter_map(product).sum::<f64>() / tf;
        lam += 2.0 * (1.0 - (j as f64) / ((q + 1) as f64)) * gj;
    }
    let lam = lam.max(1e-30);
    let z_rho = tf * (rho - 1.0) - 0.5 * (tf * tf * se_rho * se_rho / s2) * (lam - gamma0);
    let z_t = (gamma0 / lam).sqrt() * t_stat
        - 0.5 * ((lam - gamma0) / lam.sqrt()) * (tf * se_rho / s2.sqrt());
    let p_val = if noconstant {
        f64::NAN
    } else if !z_t.is_finite() {
        1.0
    } else {
        mackinnon_p(z_t, trend)
    };

    session.r_returns_mut().clear();
    session
        .r_returns_mut()
        .set_scalar("N", StataScalar::Float(tf));
    session
        .r_returns_mut()
        .set_scalar("lags", StataScalar::Float(q as f64));
    session
        .r_returns_mut()
        .set_scalar("Zrho", StataScalar::from_f64(z_rho));
    session
        .r_returns_mut()
        .set_scalar("Zt", StataScalar::from_f64(z_t));
    session
        .r_returns_mut()
        .set_scalar("p", StataScalar::from_f64(p_val));
    session
        .r_returns_mut()
        .set_scalar("pval", StataScalar::from_f64(p_val));
    session.write_output_line(&format!(
        "Phillips-Perron test for unit root ({var_name}): N={t_n}, lags={q}, Z(rho)={z_rho:.3}, Z(t)={z_t:.3}, p={p_val:.4}"
    ));
    Ok(())
}

/// `xttest0`: Breusch & Pagan (1980) / Baltagi & Li (1990) Lagrangian multiplier test for
/// random effects after `xtreg ..., re`.
///
/// Computes pooled OLS residuals `e_it` on `e(sample)` and evaluates:
/// `LM = (N^2 / (2 * sum_i T_i (T_i - 1))) * (sum_i (sum_t e_it)^2 / sum_{i,t} e_it^2 - 1)^2`
/// clamped to `0` (with `r(p) = 1`) whenever `sum_i (sum_t e_it)^2 <= sum e_it^2`; otherwise
/// `r(p) = 0.5 * chi2tail(1, LM)` (one-sided boundary mixture of chi2(0) and chi2(1)).
pub fn exec_xttest0(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    if !rest.trim().is_empty() {
        return Err(SessionError::runtime(
            198,
            format!("invalid '{}'", rest.trim()),
        ));
    }
    let is_xtreg_re = session.e_returns().get_macro("cmd") == Some("xtreg")
        && session.e_returns().get_macro("model") == Some("re");
    let Some(est) = session.active_estimation().cloned() else {
        return Err(SessionError::runtime(301, "last estimates not found"));
    };
    if !is_xtreg_re || est.cmd != "xtreg" {
        return Err(SessionError::runtime(301, "last estimates not found"));
    }
    let ivar = est
        .macros
        .get("ivar")
        .cloned()
        .or_else(|| session.e_returns().get_macro("ivar").map(str::to_string))
        .ok_or_else(|| SessionError::runtime(301, "last estimates not found"))?;
    let depvar = est.depvar.clone();

    // Black-box Stata 19.5: when `e(sigma_u) == 0`, `xttest0` immediately reports LM = 0, p = 1.
    let sigma_u_zero = matches!(
        session.e_returns().get_scalar("sigma_u"),
        Some(StataScalar::Float(v)) if v.is_finite() && *v <= 0.0
    );

    // Collect any time-series-operated variables referenced by `est.design` or `depvar`
    // so `xtreg y L.x, re` followed by `xttest0` resolves them cleanly.
    let mut ts_terms: Vec<String> = Vec::new();
    if crate::dataset::ts_ops::is_ts_column_name(&depvar) {
        ts_terms.push(depvar.clone());
    }
    for col in &est.design.columns {
        if col.is_omitted {
            continue;
        }
        for comp in &col.components {
            let vn_opt = match comp {
                crate::estimation::factor::FittedComponent::Continuous { var, .. }
                | crate::estimation::factor::FittedComponent::FactorLevel { var, .. } => {
                    Some(var.as_str())
                }
                crate::estimation::factor::FittedComponent::Constant => None,
            };
            if let Some(vn) = vn_opt
                && crate::dataset::ts_ops::is_ts_column_name(vn)
                && !ts_terms.iter().any(|t| t == vn)
            {
                ts_terms.push(vn.to_string());
            }
        }
    }

    session.materialize_deferred_esample();

    crate::dataset::ts_ops::with_ts_columns(session, true, |session| {
        if !ts_terms.is_empty() {
            crate::dataset::ts_ops::materialize_ts_columns(session, &ts_terms)?;
        }
        let ds = session.dataset();
        let n_obs = ds.n_obs();
        let esample: Vec<bool> = match session.e_sample() {
            Some(s) if s.len() == n_obs => s.to_vec(),
            _ if est.esample.len() == n_obs => est.esample.clone(),
            _ => return Err(SessionError::runtime(301, "last estimates not found")),
        };
        let Some(pvar) = ds.variable(&ivar) else {
            return Err(SessionError::runtime(
                111,
                format!("variable {ivar} not found"),
            ));
        };
        let Some(yvar) = ds.variable(&depvar) else {
            return Err(SessionError::runtime(
                111,
                format!("variable {depvar} not found"),
            ));
        };

        // Keep only non-omitted design columns from the fitted model.
        let active_cols: Vec<usize> = est
            .design
            .columns
            .iter()
            .enumerate()
            .filter_map(|(j, col)| (!col.is_omitted).then_some(j))
            .collect();
        let k = active_cols.len();
        let mut y_vals: Vec<f64> = Vec::new();
        let mut x_cols: Vec<Vec<f64>> = vec![Vec::new(); k];
        let mut panel_keys: Vec<u64> = Vec::new();
        let mut design_rows = est.design.rows(ds);
        for (row, &in_sample) in esample.iter().enumerate() {
            if !in_sample {
                continue;
            }
            let Some(StataNum::Finite(yv)) = yvar.data().get_num(row) else {
                continue;
            };
            let Some(StataNum::Finite(pv)) = pvar.data().get_num(row) else {
                continue;
            };
            let Some(full_x) = design_rows.get(row)? else {
                continue;
            };
            y_vals.push(yv);
            for (pos, &j) in active_cols.iter().enumerate() {
                x_cols[pos].push(full_x[j]);
            }
            panel_keys.push(stata_f64_sort_key(pv));
        }
        drop(design_rows);

        let n = y_vals.len();
        if n == 0 {
            return Err(SessionError::runtime(2000, "no observations"));
        }

        let (lm, p) = if sigma_u_zero {
            (0.0, 1.0)
        } else {
            // Compute pooled OLS residuals via twice-iterated Modified Gram-Schmidt (MGS2),
            // placing any constant column first so all non-constant regressors are centered before
            // orthogonalization (backward-stable even for ~1e10 scales or polynomial terms).
            let mut col_order: Vec<usize> = Vec::with_capacity(k);
            let mut const_first: Vec<usize> = Vec::new();
            let mut nonconst: Vec<usize> = Vec::new();
            for (pos, &j) in active_cols.iter().enumerate() {
                let is_const = est.design.columns[j].components.len() == 1
                    && matches!(
                        est.design.columns[j].components[0],
                        crate::estimation::factor::FittedComponent::Constant
                    );
                if is_const {
                    const_first.push(pos);
                } else {
                    nonconst.push(pos);
                }
            }
            col_order.extend(const_first);
            col_order.extend(nonconst);

            let mut basis: Vec<Vec<f64>> = Vec::with_capacity(k);
            for pos in col_order {
                let mut u = x_cols[pos].clone();
                let orig_norm = u.iter().map(|v| v * v).sum::<f64>().sqrt();
                if orig_norm == 0.0 || !orig_norm.is_finite() {
                    continue;
                }
                // Normalize before orthogonalization so extreme scales (~1e10) never overflow.
                for v in &mut u {
                    *v /= orig_norm;
                }
                // Twice-iterated MGS orthogonalization against existing orthonormal basis.
                let mut post_const_norm: Option<f64> = None;
                for pass in 0..2 {
                    for (b_idx, q) in basis.iter().enumerate() {
                        let dot: f64 = q.iter().zip(&u).map(|(a, b)| a * b).sum();
                        for (uv, &qv) in u.iter_mut().zip(q) {
                            *uv -= dot * qv;
                        }
                        if pass == 0 && b_idx == 0 {
                            post_const_norm = Some(u.iter().map(|v| v * v).sum::<f64>().sqrt());
                        }
                    }
                }
                let norm = u.iter().map(|v| v * v).sum::<f64>().sqrt();
                let ref_norm = post_const_norm.unwrap_or(1.0).max(1e-12);
                if norm > 1e-10 * ref_norm {
                    for v in &mut u {
                        *v /= norm;
                    }
                    basis.push(u);
                }
            }

            // Project out column space of X from y (twice for numerical orthogonality).
            let mut resid = y_vals;
            for _ in 0..2 {
                for q in &basis {
                    let dot: f64 = q.iter().zip(&resid).map(|(a, b)| a * b).sum();
                    for (ev, &qv) in resid.iter_mut().zip(q) {
                        *ev -= dot * qv;
                    }
                }
            }

            let mut grp_sum: std::collections::HashMap<u64, (f64, usize)> =
                std::collections::HashMap::new();
            let mut sum_e2 = 0.0_f64;
            for (i, &e) in resid.iter().enumerate() {
                sum_e2 += e * e;
                let entry = grp_sum.entry(panel_keys[i]).or_insert((0.0, 0));
                entry.0 += e;
                entry.1 += 1;
            }
            let mut sum_si2 = 0.0_f64;
            let mut sum_t2 = 0.0_f64;
            for (s_i, t_i) in in_key_order(grp_sum) {
                sum_si2 += s_i * s_i;
                let tf = t_i as f64;
                sum_t2 += tf * tf;
            }
            let nf = match session.e_returns().get_scalar("N") {
                Some(StataScalar::Float(v)) if v.is_finite() && *v > 0.0 => *v,
                _ => n as f64,
            };
            let denom = sum_t2 - nf;
            if denom > 0.0 && sum_e2 > 0.0 {
                // Only `e(sigma_u)` above decides that there is nothing to test: a ratio of zero
                // or less is squared like any other.
                let ratio = sum_si2 / sum_e2 - 1.0;
                let stat = (nf * nf / (2.0 * denom)) * ratio * ratio;
                (
                    stat,
                    0.5 * crate::estimation::ml_common::chi2_tail(1.0, stat),
                )
            } else {
                (0.0, 1.0)
            }
        };

        let r = session.r_returns_mut();
        r.clear();
        r.set_scalar("lm", StataScalar::from_f64(lm));
        r.set_scalar("df", StataScalar::Float(1.0));
        r.set_scalar("p", StataScalar::from_f64(p));
        session.write_output_line(&format!(
            "Breusch and Pagan Lagrangian multiplier test for random effects: chibar2(01) = {lm:.2}, Prob > chibar2 = {p:.4}"
        ));
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANELS: &str = "set obs 12
generate id = ceil(_n / 4)
generate t = _n - 4 * (id - 1)
generate x = mod(_n * 7, 5)
xtset id t
";
    const QUERIES: [&str; 8] = [
        "xtset",
        "tsset",
        "xtset",
        "tsset, noquery",
        "xtset id t",
        "xtset id t, delta(2)",
        "xtset id",
        "tsset t",
    ];

    fn run(session: &mut StataSession, code: &str) -> i32 {
        crate::runtime::execute_source(session, "panel.do", code, None)
            .map_or_else(|error| error.rc(), |_| 0)
    }

    /// Panels are equal numbers, whatever their sign, or equal missing codes.
    #[test]
    fn panels_without_times_are_balanced_if_they_have_as_many_rows() {
        let cases = [
            ("0 -0 0 0 7.5 7.5 7.5 7.5", "balanced"),
            ("0 -0 0 7 7 7 7", "unbalanced"),
            (". .a . .a 3 3", "balanced"),
            (". .a . .b 3 3", "unbalanced"),
            ("1e300 2 -5", "balanced"),
            ("4", "balanced"),
            (".", "balanced"),
        ];
        for (ids, expected) in cases {
            let mut session = StataSession::new(std::env::temp_dir());
            let n = ids.split(' ').count();
            let mut code = format!("set obs {n}\ngenerate double id = .\n");
            for (row, id) in ids.split(' ').enumerate() {
                code += &format!("replace id = {id} in {}\n", row + 1);
            }
            assert_eq!(run(&mut session, &code), 0);
            assert_eq!(panel_only_balance(&session, "id"), expected, "{ids}");
        }
        let mut session = StataSession::new(std::env::temp_dir());
        assert_eq!(run(&mut session, "generate double id = ."), 0);
        assert_eq!(panel_only_balance(&session, "id"), "unbalanced");
    }

    /// After every kind of change `xtset` says what it says in a session that remembers nothing, and
    /// it leaves the same data and the same numbers for the next `sort`.
    #[test]
    fn a_remembered_answer_never_outlives_the_data() {
        for change in [
            "",
            "generate byte touse = 1",
            "replace x = 100",
            "replace t = 9 in 12",
            "replace t = 3 in 4",
            "replace t = t + 0.5 in 4",
            "replace t = .a in 3",
            "replace t = .",
            "replace t = 2 * t",
            "replace id = . in 1/4",
            "replace id = .b in 9/12",
            "replace id = 7 in 1",
            "replace id = 1",
            "mata: st_store(5, \"t\", 77)",
            "mata: st_view(v = ., ., \"id\"); v[12] = 30",
            "set obs 14",
            "drop in 2",
            "drop in 1/12",
            "drop if id == 2",
            "sort x",
            "gsort -t",
            "expand 2",
            "expand 2 in 1",
            "recast double t",
            "tostring t, replace",
            "drop t",
            "drop id",
            "rename t when",
            "rename (id t) (t id)",
            "drop t\ngenerate t = _n",
            "format t %ty",
            "sort id t x",
            "xtset, clear",
            "xtset id t, delta(3)",
            "char _dta[_TSdelta] +1.0000000000000X+001",
            "preserve\nreplace t = 50 in 1\nxtset\nrestore",
            "frame create other\nframe change other\nset obs 3\ngenerate t = _n\ntsset t\nframe change default",
            "append using nosuch",
            "clear\nset obs 5\ngenerate id = 1\ngenerate t = _n\nxtset id t",
        ] {
            let mut session = StataSession::new(std::env::temp_dir());
            assert_eq!(run(&mut session, PANELS), 0);
            run(&mut session, change);
            for query in QUERIES {
                let mut forgetful = session.clone();
                forgetful.panel_memory = PanelMemory::default();
                let answers = [&mut session, &mut forgetful].map(|session| {
                    session.take_output();
                    let rc = run(session, query);
                    let returned = format!("{:?}", session.r_returns());
                    let next_sort = session.sort_stream().code();
                    (rc, session.take_output(), returned, next_sort)
                });
                assert_eq!(answers[0], answers[1], "{change}: {query}");
                assert!(
                    session.dataset() == forgetful.dataset(),
                    "{change}: {query}"
                );
            }
        }
    }

    /// A change of other variables does not cost a new look at the panels.
    #[test]
    fn other_variables_leave_the_answer_in_memory() {
        let mut session = StataSession::new(std::env::temp_dir());
        assert_eq!(run(&mut session, PANELS), 0);
        run(
            &mut session,
            "generate z = x\nreplace x = 3\nregress z t\ndrop z",
        );
        let cells = PanelCells::of(&session, Some("id"), Some("t"), 1.0);
        let memory = &session.panel_memory;
        assert!(memory.accepted.is_some_and(|(known, _)| known == cells));
        assert!(memory.described.is_some_and(|(known, _)| known == cells));
        run(&mut session, "replace t = 5 in 12");
        assert_ne!(cells, PanelCells::of(&session, Some("id"), Some("t"), 1.0));
    }
}
