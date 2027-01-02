//! `xttab` and `xttrans`: how often a variable takes its values in panel data, and how it changes
//! from one row of a panel to the next.

use std::cmp::Ordering;
use std::collections::HashMap;

use super::panel::panel_option;
use super::vars_egen::{TabMeasure, lookup_value_label, render_twoway_table};
use super::{eval_row_mask, extract_if_in, parse_options, resolve_varlist, split_options};
use crate::dataset::{CHAR_TARGET_DTA, StataNum};
use crate::estimation::sample::extract_weight_clause;
use crate::runtime::expr_ext::format_display;
use crate::session::{
    MatrixCell, SessionError, StataMatrix, StataMissing, StataScalar, StataSession,
};

/// The one variable of a command, and the rows of `if` and `in`.
fn variable_and_rows(
    session: &mut StataSession,
    main: &str,
) -> Result<(String, Vec<bool>), SessionError> {
    if extract_weight_clause(main)?.1.is_some() {
        return Err(SessionError::runtime(101, "weights not allowed"));
    }
    let (names, if_expr, in_range) = extract_if_in(main)?;
    if names.contains(['.', '#']) {
        let text = "factor-variable and time-series operators not allowed";
        return Err(SessionError::runtime(101, text));
    }
    if names.trim().is_empty() {
        return Err(SessionError::runtime(100, "varlist required"));
    }
    let name = match &resolve_varlist(session.dataset(), &names, false)?[..] {
        [name] => name.clone(),
        _ => return Err(SessionError::runtime(103, "too many variables specified")),
    };
    let rows = eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    Ok((name, rows))
}

/// The numbers of a variable, missing ones as `None`.
fn numbers(session: &StataSession, name: &str) -> Result<Vec<Option<f64>>, SessionError> {
    let data = session.dataset();
    let variable = data.variable(name).ok_or_else(|| {
        let text = format!("variable {name} not found");
        SessionError::runtime(111, text)
    })?;
    if variable.storage_type().is_string() {
        return Err(SessionError::runtime(
            109,
            format!("{name} must be numeric"),
        ));
    }
    let number = |row| match variable.data().get_num(row) {
        Some(StataNum::Finite(value)) => Some(value),
        _ => None,
    };
    Ok((0..data.n_obs()).map(number).collect())
}

fn sorted(values: impl Iterator<Item = f64>) -> Vec<f64> {
    let mut values: Vec<f64> = values.collect();
    values.sort_by(f64::total_cmp);
    values.dedup();
    values
}

/// Whether an `if` condition depends on the order of the rows (`_n`, `x[1]`).
fn counts_rows(condition: &str) -> bool {
    let mut words = condition.split(|c: char| !(c.is_alphanumeric() || c == '_'));
    condition.contains('[') || words.any(|word| matches!(word, "_n" | "sum"))
}

/// Execute `xttab varname [if] [in] [, i(varname)]`.
pub fn exec_xttab(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    session.r_returns_mut().clear();
    let (main, options) = split_options(rest);
    let mut given = None;
    for option in parse_options(options)? {
        if option.raw_name != "i" {
            return Err(SessionError::option_not_allowed(&option.raw_name));
        }
        given = Some(panel_option(session, &option, &given)?);
    }
    // Black-box Stata 19.5: if a time variable is declared, `i()` sorts by the panel and the time
    // before `if` and `in`.
    let data = session.dataset();
    if let Some(Some(panel)) = &given
        && let Some(time) = data.ts_var().or(data.tis_var())
        && !data
            .sort_keys()
            .starts_with(&[panel.clone(), time.to_string()])
        && let (_, if_expr, in_range) = extract_if_in(main)?
        && (in_range.is_some() || if_expr.is_some_and(|text| counts_rows(&text)))
    {
        let text = format!("xttab, i() with row numbers on data not sorted by {panel} {time}");
        return Err(SessionError::not_implemented(text));
    }
    let (name, rows) = variable_and_rows(session, main)?;
    let values = numbers(session, &name)?;
    let data = session.dataset();
    let declared = data.ts_panel().or(data.iis_panel()).map(str::to_string);
    let Some(panel) = given.flatten().or_else(|| declared.clone()) else {
        let text = "must specify panelvar; use xtset";
        return Err(SessionError::runtime(459, text));
    };
    let panels = numbers(session, &panel)?;
    let mut lines = Vec::new();
    if declared.as_ref() != Some(&panel) {
        if declared.is_some() {
            lines.push(format!("warning: existing panel variable is not {panel}"));
        }
        session.dataset_mut().set_ts_var(None);
        session.dataset_mut().set_ts_panel(Some(panel));
    }

    // The rows of each panel, and of each value in each panel.
    let mut sizes: HashMap<u64, f64> = HashMap::new();
    let mut counts: HashMap<(u64, u64), f64> = HashMap::new();
    let key = |value: f64| (value + 0.0).to_bits();
    for row in (0..rows.len()).filter(|&row| rows[row]) {
        if let (Some(value), Some(panel)) = (values[row], panels[row]) {
            *sizes.entry(key(panel)).or_default() += 1.0;
            *counts.entry((key(value), key(panel))).or_default() += 1.0;
        }
    }
    let total: f64 = sizes.values().sum();
    if total == 0.0 {
        if session.in_by_group {
            session.write_output_line("no observations");
        }
        return Err(SessionError::runtime(2000, "no observations"));
    }
    let n_panels = sizes.len() as f64;
    let panel_keys = sorted(panels.iter().flatten().copied());
    let mut cells = Vec::new();
    let mut shown = Vec::new();
    let data = session.dataset();
    let variable = data.variable(&name);
    for value in sorted(values.iter().flatten().copied()) {
        let (mut rows, mut ever, mut shares) = (0.0, 0.0, 0.0);
        for &panel in &panel_keys {
            if let Some(count) = counts.get(&(key(value), key(panel))) {
                rows += count;
                ever += 1.0;
                shares += count / sizes[&key(panel)];
            }
        }
        if rows > 0.0 {
            let number = StataNum::Finite(value);
            let label = variable.filter(|variable| {
                let set = variable.value_label_name.as_ref();
                set.is_some_and(|set| data.value_labels().contains_key(set))
            });
            shown.push(match label {
                Some(variable) => {
                    let label = lookup_value_label(data, variable, number).unwrap_or_default();
                    label.chars().take(8).collect()
                }
                None => format_display(number, "%9.0g").unwrap_or_default(),
            });
            let (overall, between) = (100.0 * rows / total, 100.0 * ever / n_panels);
            let within = 100.0 * shares / ever;
            cells.push([value, rows, overall, ever, between, within]);
        }
    }
    let ever: f64 = cells.iter().map(|row| row[3]).sum();
    let between = 100.0 * ever / n_panels;
    let within = 100.0 * n_panels / ever;
    cells.push([f64::NAN, total, 100.0, ever, between, within]);
    shown.push("Total".to_string());

    let rule = format!("----------+{}", "-".repeat(53));
    lines.push(String::new());
    lines.push("                  Overall             Between            Within".to_string());
    let name = super::inspect::abbreviated_name(&name, 8);
    lines.push(format!(
        "{name:>9} |    Freq.  Percent      Freq.  Percent        Percent"
    ));
    lines.push(rule.clone());
    for (row, label) in cells.iter().zip(&shown) {
        if row[0].is_nan() {
            lines.push(rule.clone());
        }
        let [_, rows, overall, ever, between, within] = row;
        lines.push(format!(
            "{:>9} |{rows:>8}{overall:>10.2}{ever:>10}{between:>10.2}{within:>15.2}",
            label.trim()
        ));
    }
    lines.push(format!("{:>40}", format!("(n = {n_panels})")));
    if session.output_enabled() {
        lines
            .iter()
            .for_each(|line| session.write_output_line(line));
    }

    let names = [
        ("", "value"),
        ("Overall", "Freq"),
        ("Overall", "Percent"),
        ("Between", "Freq"),
        ("Between", "Percent"),
        ("Within", "Percent"),
    ];
    let names = names.map(|(eq, name)| (eq.to_string(), name.to_string()));
    let rows = (1..=cells.len()).map(|i| (String::new(), format!("r{i}")));
    let cell = |value: &f64| match value.is_nan() {
        true => MatrixCell::Missing(StataMissing::Dot),
        false => MatrixCell::Finite(*value),
    };
    let values = cells.iter().flatten().map(cell).collect();
    let results = StataMatrix::new(cells.len(), 6, rows.collect(), names.to_vec(), values);
    let r = session.r_returns_mut();
    r.set_matrix("results", results);
    r.set_scalar("n_panels", StataScalar::from_f64(n_panels));
    r.set_scalar("n", StataScalar::from_f64(n_panels));
    Ok(())
}

/// Execute `xttrans varname [if] [in] [, i(varname) t(varname) freq]`: a table of the values of a row
/// by those of the row before it in its panel. Gaps in the time do not matter. Black-box Stata
/// 19.5: values are compared as floats, whatever the type of the variable.
pub fn exec_xttrans(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    session.r_returns_mut().clear();
    let (main, options) = split_options(rest);
    let (mut panel, mut time, mut freq) = (None, None, false);
    for option in parse_options(options)? {
        match option.raw_name.as_str() {
            "i" => panel = Some(panel_option(session, &option, &panel)?),
            "t" => time = Some(panel_option(session, &option, &time)?),
            name if "freq".starts_with(name) && option.arg.is_none() && !freq => freq = true,
            name => return Err(SessionError::option_not_allowed(name)),
        }
    }
    let (name, rows) = variable_and_rows(session, main)?;
    let data = session.dataset();
    let choose = |given: Option<String>, declared: Option<&str>| match (given, declared) {
        (Some(given), Some(declared)) if given != declared => Err(SessionError::syntax(
            "time and panel variables previously xtset -- may not be changed by options t() and i() \
             -- use xtset to change them",
        )),
        (given, declared) => Ok(given.or_else(|| declared.map(str::to_string))),
    };
    let panel = choose(panel.flatten(), data.ts_panel().or(data.iis_panel()))?;
    let time = choose(time.flatten(), data.ts_var().or(data.tis_var()))?;
    let panel = panel.ok_or_else(|| SessionError::syntax("must specify panelvar; use xtset"))?;
    let time = time.ok_or_else(|| SessionError::syntax("t() required"))?;
    // Stata's `float`: from -2^127 to below 2^127, and nothing below 2^-127 except 0.
    let (limit, smallest) = (2f64.powi(127), 2f64.powi(-127));
    let as_float = |value: f64| {
        let x = if value.abs() < smallest {
            0.0
        } else {
            f64::from(value as f32)
        };
        (value >= -limit && x < limit).then_some(x)
    };
    let values = numbers(session, &name)?.into_iter();
    let values: Vec<Option<f64>> = values.map(|value| as_float(value?)).collect();
    let (panels, times) = (numbers(session, &panel)?, numbers(session, &time)?);
    // They are only those of the old `iis` and `tis` then.
    let data = session.dataset_mut();
    if data.ts_panel().is_none() {
        data.set_characteristic(CHAR_TARGET_DTA, "iis", panel);
    }
    if data.ts_var().is_none() {
        data.set_characteristic(CHAR_TARGET_DTA, "tis", time);
    }

    let place = |row: usize| Some((panels[row]?, times[row]?));
    let mut order: Vec<((f64, f64), usize)> = (0..rows.len())
        .filter_map(|row| Some((place(row)?, row)))
        .collect();
    order.sort_by(|((p, t), _), ((q, s), _)| {
        let panels = p.partial_cmp(q).unwrap_or(Ordering::Equal);
        panels.then(t.partial_cmp(s).unwrap_or(Ordering::Equal))
    });
    let pairs = order.windows(2).filter_map(|pair| {
        let [((before, _), from), ((panel, _), to)] = *pair else {
            return None;
        };
        let counts = before == panel && rows[from] && rows[to];
        (counts && values[from].is_some() && values[to].is_some()).then_some((from, to))
    });
    let (from, to): (Vec<usize>, Vec<usize>) = pairs.unzip();
    // A row for each value, in their order.
    let value = |row: &usize| values[*row].unwrap_or_default();
    let levels = |rows: &[usize]| {
        let mut levels = rows.to_vec();
        levels.sort_by(|a, b| value(a).total_cmp(&value(b)));
        levels.dedup_by(|a, b| value(a) == value(b));
        levels
    };
    let (row_levels, col_levels) = (levels(&from), levels(&to));
    let place =
        |levels: &[usize], row: &usize| levels.partition_point(|level| value(level) < value(row));
    let mut counts = vec![vec![0.0; col_levels.len()]; row_levels.len()];
    for (from, to) in from.iter().zip(&to) {
        counts[place(&row_levels, from)][place(&col_levels, to)] += 1.0;
    }
    if from.is_empty() {
        session.write_output_line("no observations");
    } else if session.output_enabled() {
        let labels = |levels: &[usize]| -> Vec<String> {
            let text = |row| format_display(StataNum::Finite(value(row)), "%9.0g");
            let text = |row| text(row).unwrap_or_default().trim().to_string();
            levels.iter().map(text).collect()
        };
        let (row_labels, col_labels) = (labels(&row_levels), labels(&col_levels));
        let measures = [TabMeasure::Frequency, TabMeasure::Row];
        let measures = &measures[usize::from(!freq)..];
        let mut lines =
            render_twoway_table(&name, &name, &row_labels, &col_labels, &counts, measures);
        // Stata shows no key here.
        lines.retain(|line| !line.starts_with(['+', '|']));
        lines.dedup();
        lines
            .iter()
            .for_each(|line| session.write_output_line(line));
    }
    let (rows, cols, n) = (row_levels.len(), col_levels.len(), from.len());
    let results = [
        ("c", "n_cols", cols),
        ("r", "n_rows", rows),
        ("N", "n_trans", n),
    ];
    for (short, long, value) in results {
        let value = if n == 0 { f64::NAN } else { value as f64 };
        for name in [short, long] {
            let value = StataScalar::from_f64(value);
            session.r_returns_mut().set_scalar(name, value);
        }
    }
    Ok(())
}
