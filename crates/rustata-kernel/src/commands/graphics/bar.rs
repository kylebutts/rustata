//! `graph bar` and `graph hbar`: one bar per statistic of each y variable within each
//! category of the `over()` variables.
//!
//! Black-box Stata 19.5 rules: each y variable uses its own non-missing observations (no
//! casewise deletion unless `cw`); `(count)` counts the non-missing values; `(percent)` is
//! `100 * count / total` over the categories; `(median)` / `(p#)` are `summarize, detail`
//! percentiles; the default statistic is `(mean)`; an unknown statistic is `r(198)`, and so is
//! a `graph bar` without y variables. The first `over()` is the inner grouping. `asyvars`
//! draws the first `over()` groups as series (legend keys) instead of categories, `stack`
//! stacks the series, and `nofill` drops category combinations without observations.
//!
//! `graph bar` is drawn on the Cartesian layout with labelled category ticks; `graph hbar`
//! lists the categories down the left (first at the top) and is kernel-drawn.

use std::collections::HashMap;

use super::*;
use crate::commands::data_glue::{collapse_percentile, pctile_cuts};
use crate::commands::split_tokens;
use crate::commands::wrangle::cell_is_missing_at;
use crate::dataset::{StataStorageType, ts_ops};
use crate::runtime::expr_ext::reset_running_sums;
use crate::session::StataMissing::Dot;

/// A `graph bar` statistic.
#[derive(Debug, Clone, Copy, PartialEq)]
enum BarStat {
    Mean,
    Percentile(f64),
    Sum,
    RawSum,
    Count,
    Percent,
    Min,
    Max,
    Sd,
    Iqr,
    First,
    Last,
    FirstNm,
    LastNm,
}

impl BarStat {
    fn parse(word: &str) -> Option<Self> {
        let w = word.trim().to_ascii_lowercase();
        Some(match w.as_str() {
            "mean" => Self::Mean,
            "median" => Self::Percentile(50.0),
            "sum" => Self::Sum,
            "rawsum" => Self::RawSum,
            "count" => Self::Count,
            "percent" => Self::Percent,
            "min" => Self::Min,
            "max" => Self::Max,
            "sd" => Self::Sd,
            "iqr" => Self::Iqr,
            "first" => Self::First,
            "last" => Self::Last,
            "firstnm" => Self::FirstNm,
            "lastnm" => Self::LastNm,
            "asis" => Self::First,
            p if p.starts_with('p') => {
                let v: f64 = p[1..].parse().ok()?;
                if v.fract() != 0.0 || !(1.0..=99.0).contains(&v) {
                    return None;
                }
                Self::Percentile(v)
            }
            _ => return None,
        })
    }

    fn label(self) -> String {
        match self {
            Self::Mean => "mean".into(),
            Self::Percentile(50.0) => "median".into(),
            Self::Percentile(p) => format!("p{p:.0}"),
            Self::Sum => "sum".into(),
            Self::RawSum => "rawsum".into(),
            Self::Count => "count".into(),
            Self::Percent => "percent".into(),
            Self::Min => "min".into(),
            Self::Max => "max".into(),
            Self::Sd => "sd".into(),
            Self::Iqr => "iqr".into(),
            Self::First => "first".into(),
            Self::Last => "last".into(),
            Self::FirstNm => "firstnm".into(),
            Self::LastNm => "lastnm".into(),
        }
    }

    /// Statistics that read missing values too (`first`, `last`).
    const fn keeps_missing(self) -> bool {
        matches!(self, Self::First | Self::Last)
    }
}

/// One y variable with its statistic.
#[derive(Debug, Clone)]
struct BarVar {
    stat: BarStat,
    var: String,
}

/// `(stat) varlist [(stat) varlist ...]` (a plain varlist is `(mean)`).
/// Returns `(yvars, trailing_stat)` where `trailing_stat` captures no-varlist forms such as
/// `graph bar (count), over(g)` or `graph bar (percent), over(g)`.
fn parse_yvars(
    session: &StataSession,
    text: &str,
) -> Result<(Vec<BarVar>, Option<BarStat>), SessionError> {
    let mut out = Vec::new();
    let mut stat = BarStat::Mean;
    let mut saw_stat_without_var = None;
    let mut rest = text.trim();
    while !rest.is_empty() {
        if rest.starts_with('(') {
            let close = rest
                .find(')')
                .ok_or_else(|| SessionError::syntax("unmatched parenthesis"))?;
            let word = &rest[1..close];
            stat = BarStat::parse(word).ok_or_else(|| {
                SessionError::runtime(198, format!("({}) is not a valid statistic", word.trim()))
            })?;
            saw_stat_without_var = Some(stat);
            rest = rest[close + 1..].trim_start();
            continue;
        }
        let end = rest.find('(').unwrap_or(rest.len());
        let chunk = &rest[..end];
        for var in resolve_varlist(session.dataset(), chunk, false)? {
            out.push(BarVar { stat, var });
        }
        saw_stat_without_var = None;
        rest = rest[end..].trim_start();
    }
    Ok((out, saw_stat_without_var))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BarWeightKind {
    None,
    Frequency,
    Analytic,
    Probability,
}

/// `(value, weight)` pairs in the order of the values, those of equal values as they come.
fn sorted_by_value(pairs: &[(f64, f64)]) -> Vec<(f64, f64)> {
    let mut sorted = pairs.to_vec();
    let same_weight = |two: &[(f64, f64)]| two[0].1.to_bits() == two[1].1.to_bits();
    if pairs.windows(2).all(same_weight) {
        let mut values: Vec<f64> = pairs.iter().map(|p| p.0).collect();
        sort_numbers(&mut values);
        for (pair, value) in sorted.iter_mut().zip(values) {
            pair.0 = value;
        }
    } else {
        sorted.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    sorted
}

/// `stat` of `(value, weight)` pairs (data order; `None` = missing), with `total_w` the total
/// non-missing weight across all categories for `(percent)`.
fn compute_weighted(
    stat: BarStat,
    values: &[(Option<f64>, f64)],
    total_w: f64,
    wt_kind: BarWeightKind,
) -> Option<f64> {
    let present: Vec<(f64, f64)> = values
        .iter()
        .filter_map(|&(v, w)| v.map(|x| (x, w)))
        .collect();
    let sum_w: f64 = present.iter().map(|(_, w)| *w).sum();
    let count_val = match wt_kind {
        BarWeightKind::Frequency | BarWeightKind::Probability => sum_w,
        BarWeightKind::None | BarWeightKind::Analytic => present.len() as f64,
    };
    let percentile = |p: f64| collapse_percentile(&sorted_by_value(&present), sum_w, p);
    match stat {
        BarStat::First => values.first().and_then(|(v, _)| *v),
        BarStat::Last => values.last().and_then(|(v, _)| *v),
        BarStat::FirstNm => present.first().map(|(v, _)| *v),
        BarStat::LastNm => present.last().map(|(v, _)| *v),
        BarStat::Count => Some(count_val),
        BarStat::Percent => (total_w > 0.0).then(|| 100.0 * sum_w / total_w),
        _ if present.is_empty() || sum_w <= 0.0 => None,
        BarStat::Mean => Some(present.iter().map(|(x, w)| x * w).sum::<f64>() / sum_w),
        BarStat::RawSum => Some(present.iter().map(|(x, _)| *x).sum()),
        BarStat::Sum => Some(match wt_kind {
            BarWeightKind::Analytic => {
                (present.iter().map(|(x, w)| x * w).sum::<f64>() / sum_w) * present.len() as f64
            }
            _ => present.iter().map(|(x, w)| x * w).sum(),
        }),
        BarStat::Min => present.iter().map(|(x, _)| *x).reduce(f64::min),
        BarStat::Max => present.iter().map(|(x, _)| *x).reduce(f64::max),
        BarStat::Sd => {
            if present.len() < 2 {
                return None;
            }
            let m = present.iter().map(|(x, w)| x * w).sum::<f64>() / sum_w;
            let num: f64 = present.iter().map(|(x, w)| w * (x - m) * (x - m)).sum();
            let denom = if matches!(wt_kind, BarWeightKind::Frequency) {
                sum_w - 1.0
            } else {
                let n = present.len() as f64;
                sum_w * (n - 1.0) / n
            };
            if denom <= 0.0 {
                None
            } else {
                Some((num / denom).sqrt())
            }
        }
        BarStat::Percentile(p) => Some(percentile(p)),
        BarStat::Iqr => Some(percentile(75.0) - percentile(25.0)),
    }
}

/// The weight of one row: `r(402)` for a negative one, none where it is 0 or missing.
fn weight_at(
    session: &StataSession,
    weight: &Expr,
    is_whole: bool,
    row: usize,
) -> Result<Option<f64>, SessionError> {
    Ok(match eval_expr(weight, session, Some(row))? {
        StataValue::Numeric(StataNum::Finite(v)) if v < 0.0 => {
            return Err(SessionError::runtime(402, "negative weights encountered"));
        }
        StataValue::Numeric(StataNum::Finite(v)) if is_whole && v.fract() != 0.0 => {
            let text = "may not use noninteger frequency weights";
            return Err(SessionError::runtime(401, text));
        }
        StataValue::Numeric(StataNum::Finite(v)) if v > 0.0 => Some(v),
        _ => None,
    })
}

/// Whether the value of a row hangs on which other rows there are: `L.w`, and unless `only_lags`
/// `w[_n-1]`, `_N` or `sum(w)`. `L0.w` is `w`.
fn reads_other_rows(expr: &Expr, only_lags: bool) -> bool {
    let reads = |expr| reads_other_rows(expr, only_lags);
    match expr {
        Expr::Num(_) | Expr::Str(_) | Expr::Coef(_) => false,
        Expr::TsVar { chain, .. } => !chain.is_identity(),
        Expr::Subscript { index, .. } => !only_lags || reads(index),
        Expr::Ident(name) => !only_lags && (name == "_n" || name == "_N"),
        Expr::Call { name, args } => !only_lags && name == "sum" || args.iter().any(reads),
        Expr::Unary { expr, .. } => reads(expr),
        Expr::Binary { left, right, .. } => reads(left) || reads(right),
    }
}

/// The rows of `if` and `in`. Black-box Stata 19.5: `by()` sorts the rows first, so `_n` and `sum()`
/// count in its order, once among all rows and once among those with levels of `over()`; a row must
/// pass both times. `in` is `r(190)`. Pies have no `overs`.
pub(super) fn mask_of(
    session: &mut StataSession,
    by: Option<&ByOptions>,
    (if_expr, in_range): (Option<&str>, Option<&InRange>),
    overs: Option<&[Over]>,
) -> Result<Vec<bool>, SessionError> {
    by.map_or(Ok(()), |by| by.check(session))?;
    if by.is_some() && in_range.is_some() {
        return Err(SessionError::runtime(190, "in may not be combined with by"));
    }
    let ast = if_expr.map(parse_expr).transpose()?;
    let reads = |ast: &Expr| reads_other_rows(ast, false) && !reads_other_rows(ast, true);
    let Some(by) = by.filter(|_| ast.as_ref().is_some_and(reads)) else {
        return eval_row_mask(session, if_expr, in_range);
    };
    // A pie and the panel of `total` count in yet another order.
    let Some(overs) = overs.filter(|_| !by.total) else {
        return Err(not_yet("graph", "by() with a condition of this form"));
    };
    let vars = resolve_varlist(session.dataset(), &by.vars.join(" "), false)?;
    let keys = vars.iter().map(|var| key_column(session, var));
    let keys = keys.collect::<Result<Vec<_>, _>>()?;
    let mut rows: Vec<usize> = (0..session.dataset().n_obs()).collect();
    sort_rows(&mut rows, &keys.iter().map(|k| &**k).collect::<Vec<_>>());
    let mut mask = vec![true; rows.len()];
    let levels = with_levels(session, mask.clone(), overs, None)?;
    for _ in 0..2 {
        let data = session.dataset().select_rows_when_read(rows.clone())?;
        let read = |session: &mut StataSession| eval_row_mask(session, if_expr, None);
        let on = on_dataset(session, data, read)?;
        rows.iter().zip(on).for_each(|(&row, on)| mask[row] &= on);
        rows.retain(|&row| levels[row]);
    }
    Ok(mask)
}

/// The weights `[weight=exp]` of the rows in `mask`.
///
/// Black-box Stata 19.5: rows without a level of `by()` are not looked at, those without a level of
/// `over()` are. An expression that reads other rows is read twice, by each panel for its own rows:
/// first among all rows in the order of `by()`, for errors and for weights of 0, then among the
/// rows with levels. These are the rows of `if` with `by()`, and all rows without it.
///
/// `sum()` adds up the rows that are looked at, anew in each panel. Box plots (`is_box`) go on
/// adding from panel to panel, and the second time they add up all rows that are left.
fn eval_bar_weights(
    session: &mut StataSession,
    weight: Option<&(String, String)>,
    mask: &[bool],
    (overs, by): (&[Over], Option<&ByOptions>),
    is_box: bool,
) -> Result<(Vec<Option<f64>>, BarWeightKind), SessionError> {
    let n_obs = mask.len();
    let Some((kind, exp)) = weight else {
        return Ok((vec![Some(1.0); n_obs], BarWeightKind::None));
    };
    let wt_kind = match kind.as_str() {
        "fw" | "fweight" => BarWeightKind::Frequency,
        "aw" | "aweight" => BarWeightKind::Analytic,
        "pw" | "pweight" => BarWeightKind::Probability,
        "iw" | "iweight" => return Err(SessionError::runtime(101, "iweights not allowed")),
        _ => return Err(SessionError::runtime(198, format!("{kind} not allowed"))),
    };
    let is_whole = wt_kind == BarWeightKind::Frequency;
    let ast = parse_expr(exp)?;
    let is_read_twice = reads_other_rows(&ast, false);
    let has_lag = reads_other_rows(&ast, true);
    if has_lag {
        check_time_order(session, &[], by)?;
    }
    let mut keys = Vec::new();
    let mut sort_keys = session.dataset().sort_keys().to_vec();
    if let Some(by) = by.filter(|_| is_read_twice) {
        if by.total {
            return Err(not_yet("graph", "by(, total) with a weight of this form"));
        }
        sort_keys = resolve_varlist(session.dataset(), &by.vars.join(" "), false)?;
        for var in &sort_keys {
            keys.push(key_column(session, var)?);
        }
    }
    // The weights of the rows `chosen`, as they read in a dataset of `rows`. `sum()` adds up these
    // rows. In the second reading it adds up all rows for a box plot, and for bars it begins anew in
    // each panel.
    let read = |session: &mut StataSession, rows: &[usize], chosen: &[bool], is_second: bool| {
        let (all_rows, by_panel) = (is_second && is_box, is_second && !is_box);
        let mut all = None;
        if rows.len() < n_obs || !rows.is_sorted() {
            let mut data = session.dataset().select_rows_when_read(rows.to_vec())?;
            data.set_sort_keys(sort_keys.clone());
            all = Some(std::mem::replace(session.dataset_mut(), data));
        }
        let mut weights = vec![None; n_obs];
        let mut last = None;
        let mut read = (rows.iter().enumerate()).filter(|(_, row)| all_rows || chosen[**row]);
        let result: Result<(), SessionError> = read.try_for_each(|(i, &row)| {
            let is_new = |last: usize| by_panel && keys.iter().any(|k| k[last] != k[row]);
            if last.is_none_or(is_new) {
                reset_running_sums();
            }
            last = Some(row);
            match chosen[row] {
                true => weights[row] = weight_at(session, &ast, is_whole, i)?,
                false => drop(eval_expr(&ast, session, Some(i))?),
            }
            Ok(())
        });
        if let Some(all) = all {
            *session.dataset_mut() = all;
        }
        result.map(|()| weights)
    };
    let mut rows: Vec<usize> = (0..n_obs).collect();
    sort_rows(&mut rows, &keys.iter().map(|k| &**k).collect::<Vec<_>>());
    let chosen = with_levels(session, mask.to_vec(), &[], by)?;
    let mut weights = read(session, &rows, &chosen, false)?;
    if is_read_twice {
        if has_lag {
            check_time_order(session, overs, None)?;
        }
        let left = by.map_or(vec![true; n_obs], |_| chosen);
        let left = with_levels(session, left, overs, None)?;
        rows.retain(|&row| left[row]);
        let chosen: Vec<bool> = weights.iter().map(Option::is_some).collect();
        weights = read(session, &rows, &chosen, true)?;
    }
    Ok((weights, wt_kind))
}

/// Black-box Stata 19.5: `by()` sorts the rows and `over()` rewrites its variable, so that a lag in
/// a list or a weight then does not find the order of the panels and the time.
fn check_time_order(
    session: &StataSession,
    overs: &[Over],
    by: Option<&ByOptions>,
) -> Result<(), SessionError> {
    let data = session.dataset();
    ts_ops::resolve_layout(data)?;
    let order: Vec<&str> = data.ts_panel().into_iter().chain(data.ts_var()).collect();
    let by = by.map(|by| resolve_varlist(data, &by.vars.join(" "), false));
    let is_sorted = by.transpose()?.is_none_or(|by| {
        by.len() >= order.len() && by.iter().zip(&order).all(|(by, name)| by == name)
    });
    if !is_sorted || overs.iter().any(|o| order.contains(&&*o.var)) {
        return Err(SessionError::runtime(5, "not sorted"));
    }
    Ok(())
}

/// One `over()` grouping, or `yvaroptions()` without a variable.
#[derive(Debug, Clone, Default)]
pub(super) struct Over {
    pub(super) var: String,
    /// Whether there are options, apart from `nolabel`.
    is_given: bool,
    missing: bool,
    nolabel: bool,
    descending: bool,
    reverse: bool,
    total: bool,
    /// Whether the chart has `by()`, and whether it lies on its side.
    in_panels: bool,
    on_side: bool,
    sort_by: Option<String>,
    /// `relabel(1 "text" ...)`: 1 is the lowest value of the sample, whatever is drawn.
    texts: Vec<(f64, String)>,
}

impl Over {
    /// The text of group `i` with the value `raw` and the value label `label`. Black-box Stata
    /// 19.5: an empty text in `relabel()` shows the number of the group.
    fn text(&self, i: usize, raw: String, label: Option<String>) -> String {
        match self.texts.iter().rfind(|(n, _)| *n == i as f64 + 1.0) {
            Some((_, text)) if !text.is_empty() => text.clone(),
            Some((n, _)) => n.to_string(),
            None => label.filter(|_| !self.nolabel).unwrap_or(raw),
        }
    }
}

pub(super) fn parse_over(session: &StataSession, arg: &str) -> Result<Over, SessionError> {
    let (main, sub) = split_options(arg);
    let vars = resolve_varlist(session.dataset(), main, false)?;
    let [var] = vars.as_slice() else {
        return Err(SessionError::runtime(198, "over() requires one variable"));
    };
    let over = parse_over_options(sub)?;
    Ok(Over {
        var: var.clone(),
        ..over
    })
}

/// The words of `relabel()` as Stata 19.5 reads them: a quoted text, a run of letters, digits, `_`
/// and `.`, a sign before it, or one other character (`1/3 "a"` is `1`, `/`, `3` and `"a"`).
fn relabel_words(texts: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    for word in split_tokens(texts, true).0 {
        if word.starts_with(['"', '`']) {
            words.push(word);
            continue;
        }
        let mut in_run = false;
        for c in word.chars() {
            let runs = c.is_alphanumeric() || matches!(c, '_' | '.');
            match words.last_mut().filter(|_| in_run && runs) {
                Some(run) => run.push(c),
                None => words.push(c.to_string()),
            }
            in_run = runs || matches!(c, '+' | '-');
        }
    }
    words
}

/// Black-box Stata 19.5: `sort(0)` keeps the order. Every other word, a shorter one, and a second
/// `sort()` or `relabel()` is `r(198)`.
fn parse_over_options(sub: &str) -> Result<Over, SessionError> {
    let mut over = Over::default();
    for o in parse_options(sub)? {
        let n = o.name.as_str();
        over.is_given |= n != "nolabel";
        let refused = || SessionError::option_not_allowed(&format!("{n}()"));
        match (n, o.arg.as_deref().map(str::trim)) {
            (_, None) if opt_is(n, "descending", 3) => over.descending = true,
            ("sort", Some(by)) if !by.is_empty() && over.sort_by.is_none() => {
                over.sort_by = Some(by.to_string()).filter(|by| by.parse() != Ok(0_usize));
            }
            (_, Some(texts)) if opt_is(n, "relabel", 3) && over.texts.is_empty() => {
                for pair in relabel_words(texts).chunks(2) {
                    let (Ok(number), Some(text)) = (pair[0].parse::<f64>(), pair.get(1)) else {
                        return Err(refused());
                    };
                    if number.fract() != 0.0 || text.len() > 1 && text.starts_with(['+', '-']) {
                        return Err(refused());
                    }
                    let mut text = unquote_stata_string(text)?;
                    if text.contains('"') {
                        text = text_lines(Some(&text))?.join(" ");
                    }
                    over.texts.push((number, text));
                }
            }
            // These only change the look.
            (_, Some(_)) if opt_is(n, "label", 3) || opt_is(n, "axis", 2) || n == "gap" => {}
            (_, None) if opt_is(n, "total", 3) => over.total = true,
            (_, None) if opt_is(n, "reverse", 3) => over.reverse = true,
            ("nolabel", None) => over.nolabel = true,
            _ => return Err(refused()),
        }
    }
    Ok(over)
}

impl Over {
    fn sorts_by_variable(&self) -> bool {
        (self.sort_by.as_ref()).is_some_and(|s| s.parse::<usize>().is_err())
    }

    /// The order of two levels by their `sort()` values. Black-box Stata 19.5: whatever the order,
    /// missing ones are the last from the left and the first from the top.
    fn compare(&self, a: (Option<f64>, usize), b: (Option<f64>, usize)) -> Ordering {
        let [x, y] = [a.0, b.0].map(|v| v.filter(|v| v.is_finite()));
        let by_value = match (x, y) {
            (Some(x), Some(y)) => (x + 0.0).total_cmp(&(y + 0.0)),
            (None, None) => Ordering::Equal,
            (x, y) if self.on_side => return y.is_none().cmp(&x.is_none()),
            (x, y) => return x.is_none().cmp(&y.is_none()),
        };
        let ascending = by_value.then(a.1.cmp(&b.1));
        if self.descending {
            ascending.reverse()
        } else {
            ascending
        }
    }
}

/// A panel and what each series has in each category (`None` = nothing).
type PanelCells<T> = (Option<String>, Vec<Vec<Option<T>>>);

/// A `sort()` of a box plot that Stata orders by chance.
fn not_constant() -> SessionError {
    not_yet(
        "graph",
        "box, sort() by a variable that varies in a category",
    )
}

/// The order of the categories, and that of the series in each category before it is sorted.
type Order = (Vec<usize>, Vec<Vec<usize>>);

/// The rows of a panel, the weights of all rows, and their kind.
type SortRows<'a> = (&'a [usize], &'a [Option<f64>], BarWeightKind);

/// The bars as percentages of the sum of `part` of the bars in their category.
fn shares(mut table: Vec<PanelCells<f64>>, part: fn(f64) -> f64) -> Vec<PanelCells<f64>> {
    for (_, bars) in &mut table {
        for k in 0..bars.first().map_or(0, Vec::len) {
            let total: f64 = bars.iter().filter_map(|b| b[k]).map(part).sum();
            for bar in bars.iter_mut().filter_map(|b| b.get_mut(k)) {
                *bar = bar.map(|v| 100.0 * (v / total)).filter(|v| v.is_finite());
            }
        }
    }
    table
}

/// Black-box Stata 19.5: how `graph bar`, `box` and `dot` place the y variables and the first
/// `over()`.
#[derive(Debug, Default)]
struct Placement {
    horizontal: bool,
    vertical: bool,
    asyvars: bool,
    ascategory: bool,
    missing: bool,
    /// One `reverse` turns the whole axis of the categories.
    reverse: bool,
    nofill: bool,
    in_panels: bool,
    yvars: Over,
}

impl Placement {
    fn take(&mut self, opt: &ParsedOption) -> Result<bool, SessionError> {
        let n = opt.name.as_str();
        if opt_is(n, "yvaroptions", 4) {
            let yvars = parse_over_options(opt.arg.as_deref().unwrap_or(""))?;
            if yvars.nolabel || self.yvars.is_given {
                return Err(SessionError::option_not_allowed(&format!("{n}()")));
            }
            self.yvars = yvars;
        } else if opt.arg.is_some() {
            return Ok(false);
        } else if opt_is(n, "horizontal", 3) {
            self.horizontal = true;
        } else if opt_is(n, "vertical", 4) {
            self.vertical = true;
        } else if opt_is(n, "asyvars", 3) {
            self.asyvars = true;
        } else if opt_is(n, "ascategory", 3) {
            self.ascategory = true;
        } else if opt_is(n, "missing", 4) {
            self.missing = true;
        } else if n == "nofill" {
            self.nofill = true;
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// Black-box Stata 19.5: which options go to the y variables and which to the first `over()`.
    /// With one y variable that `over()` takes its place under either option (`asyvars` wins, and
    /// three `over()`s imply it), and a single `over()` loses its own order to `ascategory`. With
    /// several, `ascategory` is ignored beside two `over()`s, except that `yvaroptions()` go to the
    /// first of them; `asyvars` hands the y variables the texts of a single `over()`, and moves the
    /// order of each `over()` one place ahead, which is refused.
    fn settle(&mut self, overs: &mut [Over], n_yvars: usize) -> Result<(), SessionError> {
        let is_one = n_yvars == 1;
        if overs.len() > if is_one { 3 } else { 2 } {
            let msg = "too many over() options specified";
            return Err(SessionError::runtime(198, msg));
        }
        for (i, over) in overs.iter().enumerate() {
            if overs[..i].iter().any(|o| o.var == over.var) {
                let msg = format!("over({}): variable repeated", over.var);
                return Err(SessionError::runtime(5, msg));
            }
        }
        let is_full = is_one && overs.len() == 3;
        self.asyvars |= is_full;
        let moves = |(i, over): (usize, &Over)| {
            let has_texts = !over.texts.is_empty() && (i > 0 || self.ascategory);
            has_texts || over.descending || over.sort_by.is_some()
        };
        let both = self.ascategory && (self.yvars.is_given || is_full);
        if self.asyvars && (both || !is_one && overs.iter().enumerate().any(moves)) {
            return Err(not_yet("graph", "bar, asyvars with over() options"));
        }
        self.ascategory &= !is_one || !self.asyvars;
        let alone = is_one && self.ascategory && overs.len() < 2;
        let to_over = self.ascategory && overs.len() > 1 || is_one;
        let own = overs.first().unwrap_or(&self.yvars);
        let is_wrong = (own.sort_by.iter()).any(|s| s.parse().is_ok_and(|y: usize| y > 1));
        if alone && (is_wrong || own.reverse || !own.texts.is_empty()) {
            return Err(SessionError::option_not_allowed("over()"));
        }
        if let (Some(first), true) = (overs.first_mut(), self.asyvars || self.ascategory) {
            if to_over {
                let own = std::mem::take(&mut self.yvars);
                if alone || !first.is_given {
                    let old = std::mem::replace(first, own);
                    (first.var, first.nolabel) = (old.var, old.nolabel);
                }
            } else if self.asyvars && first.is_given {
                self.yvars = Over::default();
                self.yvars.texts = std::mem::take(&mut first.texts);
            }
        }
        for over in overs.iter_mut() {
            over.missing = self.missing;
            (over.in_panels, over.on_side) = (self.in_panels, self.horizontal);
            self.reverse |= over.reverse;
        }
        self.reverse |= self.yvars.reverse;
        self.asyvars &= !overs.is_empty() && is_one;
        self.ascategory &= !is_one && overs.len() < 2;
        if !is_one && self.yvars.sort_by.is_some() {
            return Err(not_yet("graph", "bar, yvaroptions(sort())"));
        }
        self.yvars.descending ^= self.reverse;
        Ok(())
    }

    /// Black-box Stata 19.5: each `by()` panel has categories of its own. They are sorted by the
    /// bars of this panel; one without any stays, except under `nofill`. With `ascategory` the y
    /// variables are the fastest categories of a single series.
    fn place<T: Clone>(
        &self,
        table: &mut [PanelCells<T>],
        labels: &mut Vec<String>,
        (cells, orders): (&Cells, Vec<Order>),
        occupied: &[Vec<bool>],
    ) -> Vec<Drawn> {
        let mut drawn = Vec::new();
        let panels = table.iter_mut().zip(orders).zip(occupied);
        for (((_, rows), (mut kept, mut series)), occupied) in panels {
            if self.nofill || cells.lists.len() == usize::from(cells.asyvars) {
                kept.retain(|&k| occupied[k]);
            }
            if self.reverse {
                kept.reverse();
            }
            if self.yvars.descending {
                series.iter_mut().for_each(|order| order.reverse());
            }
            let mut texts: Vec<String> = kept.iter().map(|&k| cells.category_label(k)).collect();
            if self.ascategory {
                let places = |&k: &usize| series[k].iter().map(move |&j| (j, k));
                let all = kept.iter().flat_map(places);
                *rows = vec![all.map(|(j, k)| rows[j][k].clone()).collect()];
                let text = |(&k, c): (&usize, String)| {
                    let one = |&j: &usize| format!("{} {c}", labels[j]).trim_end().to_string();
                    series[k].iter().map(one).collect::<Vec<_>>()
                };
                texts = kept.iter().zip(texts).flat_map(text).collect();
                series = vec![vec![0]; texts.len()];
            } else {
                for row in rows {
                    *row = kept.iter().map(|&k| row[k].clone()).collect();
                }
                series = kept.iter().map(|&k| series[k].clone()).collect();
            }
            drawn.push(Drawn { texts, series });
        }
        if self.ascategory {
            *labels = vec![String::new()];
        }
        drawn
    }
}

/// What a panel draws: the texts of its categories and the order of the series in each.
struct Drawn {
    texts: Vec<String>,
    series: Vec<Vec<usize>>,
}

impl Drawn {
    /// The place of series `j` in the category at `pos`.
    fn place(&self, pos: usize, j: usize) -> usize {
        self.series[pos].iter().position(|&s| s == j).unwrap_or(j)
    }
}

/// The variables of `sort()`. Black-box Stata 19.5: `cw` drops the rows without a value of them,
/// but not in box plots.
fn sort_columns(
    session: &StataSession,
    overs: &[Over],
) -> Result<Vec<Vec<Option<f64>>>, SessionError> {
    let sorts = overs.iter().filter(|o| o.sorts_by_variable());
    let sorts = sorts.filter_map(|o| o.sort_by.as_ref());
    let vars = sorts.map(|s| parse_yvars(session, s).map(|(vars, _)| vars));
    let vars: Vec<Vec<BarVar>> = vars.collect::<Result<_, _>>()?;
    let columns = vars.iter().flatten();
    columns.map(|v| numeric_column(session, &v.var)).collect()
}

/// Black-box Stata 19.5: a row without a level of `by()` or of an `over()` is not in the sample. Its
/// other levels are no categories and `relabel()` does not count them.
fn with_levels(
    session: &StataSession,
    mut sample: Vec<bool>,
    overs: &[Over],
    by: Option<&ByOptions>,
) -> Result<Vec<bool>, SessionError> {
    let overs = overs.iter().filter(|o| !o.missing).map(|o| o.var.clone());
    let mut vars: Vec<String> = overs.collect();
    if let Some(by) = by.filter(|by| !by.missing) {
        vars.extend(resolve_varlist(
            session.dataset(),
            &by.vars.join(" "),
            false,
        )?);
    }
    for var in vars {
        for (row, level) in sample.iter_mut().zip(key_column(session, &var)?) {
            *row &= !level.is_missing();
        }
    }
    Ok(sample)
}

/// The values of the y variable `name`. Black-box Stata 19.5 takes `L.x` after it has dropped rows:
/// it is missing where the row before is not one of `rows`.
fn values_among(
    session: &StataSession,
    name: &str,
    rows: &[bool],
) -> Result<Vec<Option<f64>>, SessionError> {
    let mut values = numeric_column(session, name)?;
    if let Some(lag) = ts_ops::parse_ts_varname(name).filter(|_| rows.contains(&false)) {
        let dataset = session.dataset();
        // The same lag of a column that is missing in the dropped rows.
        let mut left = ColumnData::empty_of_type(StataStorageType::Byte, rows.len());
        for (row, _) in rows.iter().enumerate().filter(|(_, is_left)| **is_left) {
            left.set_value(row, StataValue::Numeric(StataNum::Finite(0.0)))?;
        }
        let own = dataset.variable_index(name);
        let term = ts_ops::BoundTsRef::bind(dataset, &lag.chain, name)?;
        let reader = term.reader(rows.len(), |i| match Some(i) == own {
            true => &left,
            false => dataset.variables()[i].data(),
        });
        for (row, value) in values.iter_mut().enumerate() {
            *value = value.filter(|_| !reader.eval(row).is_missing());
        }
    }
    Ok(values)
}

/// Where the place `at` (from the left, 1 is the first of `n` categories) lies on the axis: a chart
/// on its side lists them from the top down.
fn on_axis(horizontal: bool, n: usize, at: f64) -> f64 {
    if horizontal {
        n.max(1) as f64 + 1.0 - at
    } else {
        at
    }
}

/// The axis of the categories, one for each `by()` panel.
fn put_categories(spec: &mut PlotSpec, horizontal: bool, has_categories: bool, drawn: &[Drawn]) {
    let ticks = |Drawn { texts, .. }: &Drawn| -> Vec<AxisTick> {
        let tick = |(i, label): (usize, &String)| AxisTick {
            value: on_axis(horizontal, texts.len(), i as f64 + 1.0),
            label: label.clone(),
        };
        texts.iter().enumerate().map(tick).collect()
    };
    let panels: Vec<Vec<AxisTick>> = drawn.iter().map(ticks).collect();
    let range = Some((0.5, drawn[0].texts.len().max(1) as f64 + 0.5));
    let ticks = match has_categories {
        true => panels[0].clone(),
        false => vec![AxisTick {
            value: 1.0,
            label: String::new(),
        }],
    };
    if horizontal {
        (spec.y_ticks, spec.y_range) = (ticks, range);
    } else {
        (spec.x_ticks, spec.x_range) = (ticks, range);
    }
    // Other renderers know one axis for all panels.
    let is_one = drawn.iter().all(|d| d.texts == drawn[0].texts);
    if horizontal || !is_one {
        spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
    }
    if has_categories && !spec.panels.is_empty() {
        let axis = if horizontal { "y" } else { "x" };
        (spec.metadata).insert(PANEL_TICKS.into(), json!([axis, panels]));
    }
}

/// The levels of the `over()` variables of a chart, lowest value first, and the cells they form:
/// the `series` (the levels of the first one under `asyvars`) times the categories of the others.
struct Cells {
    lists: Vec<Vec<(KeyAtom, String)>>,
    /// The level of each row in each `over()`; `None` for a row in no level.
    rows: Vec<Vec<Option<usize>>>,
    /// The `over()` whose last level `(total)` holds the rows of all its other levels once more.
    total: Option<usize>,
    is_box: bool,
    asyvars: bool,
    series: usize,
    /// The levels of each category, that of the slowest `over()` first.
    combos: Vec<Vec<usize>>,
}

impl Cells {
    /// Black-box Stata 19.5: `relabel()` counts the levels in `sample`, also those that `cw` leaves
    /// without an `eligible` row; for the series of `asyvars` it counts only the others.
    fn new(
        session: &StataSession,
        (overs, total): (&[Over], Option<usize>),
        (sample, eligible): (&[bool], &[bool]),
        (asyvars, is_box): (bool, bool),
    ) -> Result<Self, SessionError> {
        let (mut lists, mut rows) = (Vec::new(), Vec::new());
        for o in overs {
            let groups = group_rows(session, std::slice::from_ref(&o.var), sample, o.missing)?;
            // Stata 19.5 puts an empty string last, and `.a` to `.z` have names and labels.
            let is_dot = |key: &KeyAtom| matches!(key, KeyAtom::Num(StataNum::Missing(Dot)));
            // The panels of `by()` keep a level that `cw` leaves without a row.
            let is_drawn = |rows: &Vec<usize>| o.in_panels || rows.iter().any(|&r| eligible[r]);
            let is_odd = |(key, rows): &(Vec<KeyAtom>, Vec<usize>)| {
                key[0].is_missing() && !is_dot(&key[0]) && (is_drawn(rows) || !o.texts.is_empty())
            };
            if groups.iter().any(is_odd) {
                return Err(not_yet("graph", "bar, missing with these categories"));
            }
            let last = groups.iter().rposition(|(_, rows)| is_drawn(rows));
            let drawn = groups.into_iter().enumerate();
            let drawn = drawn.filter(|(_, (_, rows))| is_drawn(rows));
            let is_series = asyvars && lists.is_empty();
            let texts = drawn.enumerate().map(|(place, (i, (key, _)))| {
                let (raw, label) = atom_text(session, &o.var, &key[0]);
                let i = if is_series { place } else { i };
                (key[0].clone(), o.text(i, raw, label))
            });
            let mut list: Vec<(KeyAtom, String)> = texts.collect();
            let level = |key: &KeyAtom| list.binary_search_by(|l| l.0.cmp_key(key)).ok();
            rows.push(key_column(session, &o.var)?.iter().map(level).collect());
            if let Some(last) = last.filter(|_| total == Some(lists.len())) {
                let i = if is_series { list.len() } else { last + 1 };
                // Black-box Stata 19.5: `by()` panels show the number of the total.
                let raw = match o.in_panels {
                    true => (i + 1).to_string(),
                    false => "(total)".to_string(),
                };
                list.push((list[0].0.clone(), o.text(i, raw, None)));
            }
            lists.push(list);
        }
        let mut combos: Vec<Vec<usize>> = vec![Vec::new()];
        for list in lists.iter().skip(usize::from(asyvars)).rev() {
            let longer = |c: Vec<usize>| (0..list.len()).map(move |l| [&c[..], &[l]].concat());
            combos = combos.into_iter().flat_map(longer).collect();
        }
        Ok(Self {
            series: if asyvars { lists[0].len() } else { 1 },
            total,
            is_box,
            asyvars,
            lists,
            rows,
            combos,
        })
    }

    /// The members of `rows` in each cell, in the order of `rows`: category `k` of series `s` is
    /// cell `s * combos.len() + k`. A row without a level in one `over()` is in no cell.
    fn members(&self, rows: &[usize]) -> Vec<Vec<usize>> {
        let mut cells = vec![Vec::new(); self.series * self.combos.len()];
        let first = usize::from(self.asyvars);
        for total in std::iter::once(None).chain(self.total.map(Some)) {
            for &r in rows {
                let mut order = (0..first).chain((first..self.lists.len()).rev());
                let cell = order.try_fold(0, |cell, o| {
                    let (level, n) = (self.rows[o][r]?, self.lists[o].len());
                    Some(cell * n + if total == Some(o) { n - 1 } else { level })
                });
                if let Some(cell) = cell {
                    cells[cell].push(r);
                }
            }
        }
        cells
    }

    /// What `sort()` of `over` compares in each cell. Black-box Stata 19.5: `sort(#)` goes by the
    /// bars of y variable `#`, a missing one being 0; `sort([(stat)] var)` by that statistic.
    fn sort_values(
        &self,
        session: &StataSession,
        (over, of_series): (&Over, bool),
        (rows, weights, wt_kind): SortRows,
        bars: &[Vec<Option<f64>>],
    ) -> Result<Vec<Option<f64>>, SessionError> {
        let n = self.combos.len();
        let Some(sort) = &over.sort_by else {
            return Ok(vec![None; self.series * n]);
        };
        if let Ok(y) = sort.parse::<usize>() {
            if !(1..=if of_series { 1 } else { bars.len() }).contains(&y) {
                let msg = format!("sort({y}): bar index out of range");
                return Err(SessionError::runtime(198, msg));
            }
            let one = |cell: usize| {
                let j = if self.asyvars { cell / n } else { y - 1 };
                let drawn = of_series || !self.asyvars || j + 1 == y;
                Some(bars[j][cell % n].filter(|_| drawn).unwrap_or(0.0))
            };
            return Ok((0..self.series * n).map(one).collect());
        }
        let (vars, _) = parse_yvars(session, sort)?;
        let [by] = vars.as_slice() else {
            return Err(SessionError::option_not_allowed("sort()"));
        };
        if self.is_box {
            // Black-box Stata 19.5: a box goes by the first value of its rows, after a sort that
            // leaves their order to chance. Only a constant gives a clear order; a missing one is
            // infinite here, no row is `None`.
            let column = numeric_column(session, &by.var)?;
            let cells = self.members(rows).into_iter().map(|rows| {
                let mut values = rows.iter().map(|&r| column[r].unwrap_or(f64::INFINITY));
                let first = values.next();
                match values.all(|v| Some(v) == first) {
                    true => Ok(first),
                    false => Err(not_constant()),
                }
            });
            return cells.collect();
        }
        // The sum of nothing but missing values is 0.
        let zero = matches!(by.stat, BarStat::Sum | BarStat::RawSum).then_some(0.0);
        let column = numeric_column(session, &by.var)?;
        let one = |rows: &Vec<usize>| {
            let pairs = rows.iter().filter_map(|&r| Some((column[r], weights[r]?)));
            let pairs: Vec<(Option<f64>, f64)> = pairs.collect();
            let value = compute_weighted(by.stat, &pairs, 1.0, wt_kind).or(zero);
            value.filter(|_| !rows.is_empty())
        };
        Ok(self.members(rows).iter().map(one).collect())
    }

    /// The series of each category from left to right. Black-box Stata 19.5: `sort()` orders those
    /// of `asyvars` in each category by itself.
    fn series_orders(
        &self,
        session: &StataSession,
        over: Option<&Over>,
        rows: SortRows,
        bars: &[Vec<Option<f64>>],
    ) -> Result<Vec<Vec<usize>>, SessionError> {
        let n = self.combos.len();
        let mut orders = vec![(0..bars.len()).collect::<Vec<usize>>(); n];
        if let Some(over) = over.filter(|_| self.asyvars) {
            let values = self.sort_values(session, (over, true), rows, bars)?;
            for (k, order) in orders.iter_mut().enumerate() {
                let key = |j: usize| (values[j * n + k], j);
                order.sort_by(|&a, &b| over.compare(key(a), key(b)));
            }
        }
        Ok(orders)
    }

    /// The order of the categories and that of the series in each of the `panels`. The fastest
    /// categories go by the bars of the second table.
    fn orders(
        &self,
        session: &StataSession,
        overs: &[Over],
        (weights, wt_kind): (&[Option<f64>], BarWeightKind),
        panels: &[(Option<PlotPanel>, Vec<usize>)],
        [slower, fastest]: [&[PanelCells<f64>]; 2],
    ) -> Result<Vec<Order>, SessionError> {
        let of_panel = |(p, panel): (usize, &(_, Vec<usize>))| {
            let rows = (&panel.1[..], weights, wt_kind);
            let bars = [&slower[p].1[..], &fastest[p].1[..]];
            let series = self.series_orders(session, overs.first(), rows, bars[0])?;
            Ok((self.sorted(session, overs, rows, bars)?, series))
        };
        panels.iter().enumerate().map(of_panel).collect()
    }

    /// The categories in the order drawn. Black-box Stata 19.5: `sort()` goes by the sum of the
    /// bars, or by the mean of the statistic in the cells, missing ones last, within each group of
    /// the slower `over()`s.
    fn sorted(
        &self,
        session: &StataSession,
        overs: &[Over],
        rows: SortRows,
        [slower, fastest]: [&[Vec<Option<f64>>]; 2],
    ) -> Result<Vec<usize>, SessionError> {
        let by_depth: Vec<&Over> = overs.iter().skip(usize::from(self.asyvars)).rev().collect();
        let mut keys: Vec<HashMap<&[usize], Option<f64>>> = Vec::new();
        for (depth, over) in by_depth.iter().enumerate() {
            // The sum and the number of the values of each group.
            let mut groups: HashMap<&[usize], (f64, f64)> = HashMap::new();
            let bars = [slower, fastest][usize::from(depth + 1 == by_depth.len())];
            let values = self.sort_values(session, (over, false), rows, bars)?;
            for (cell, value) in values.into_iter().enumerate() {
                let path = &self.combos[cell % self.combos.len()][..=depth];
                let group = groups.entry(path).or_default();
                let Some(value) = value else { continue };
                if !(self.is_box && over.sorts_by_variable()) || group.1 == 0.0 {
                    *group = (group.0 + value, group.1 + 1.0);
                } else if group.0 != value {
                    return Err(not_constant());
                }
            }
            let mean = |(sum, n): (f64, f64)| (n > 0.0).then_some(sum / n);
            let means = groups.into_iter().map(|(path, g)| (path, mean(g)));
            keys.push(means.collect());
        }
        let mut order: Vec<usize> = (0..self.combos.len()).collect();
        order.sort_by(|&a, &b| {
            let (a, b) = (&self.combos[a], &self.combos[b]);
            let Some(depth) = (0..by_depth.len()).find(|&d| a[d] != b[d]) else {
                return Ordering::Equal;
            };
            // There is no key when the first `over()` of `asyvars` has no level.
            let value = |path: &[usize]| keys[depth].get(&path[..=depth]).copied().flatten();
            let key = |path: &[usize]| (value(path), path[depth]);
            by_depth[depth].compare(key(a), key(b))
        });
        Ok(order)
    }

    fn category_label(&self, k: usize) -> String {
        let levels = self.combos[k].iter().zip(self.lists.iter().rev());
        let parts: Vec<&str> = levels.rev().map(|(&l, list)| &*list[l].1).collect();
        parts.join(" ")
    }
}

/// Bar/dot options that only change styling.
const BAR_COSMETIC: &[(&str, usize)] = &[
    ("bargap", 4),
    ("outergap", 5),
    ("lintensity", 4),
    ("blabel", 4),
    ("yalternate", 4),
    ("xalternate", 4),
    ("exclude0", 8),
    ("allcategories", 3),
    ("nolabel", 5),
    ("showyvars", 5),
    ("legend", 3),
    ("bar", 3),
    ("marker", 4),
    ("linetype", 4),
    ("lines", 4),
    ("dots", 4),
    ("ndots", 4),
    ("linelength", 5),
];

/// `graph bar` sorts the rows of each panel by each `over()` but the first, then by all of them, the
/// last one first.
fn count_over_sorts(session: &StataSession, in_panel: &[bool], overs: &[String]) {
    let sort = |names: &[String]| session.inner_sort_of_kept(in_panel, names);
    match overs {
        [] => {}
        [over] => {
            let variable = session.dataset().variable(over);
            match variable.filter(|v| v.storage_type().is_string()) {
                Some(variable) => {
                    let column = variable.data();
                    let rows = (0..in_panel.len())
                        .filter(|&row| in_panel[row] && !cell_is_missing_at(column, row));
                    let run = Run::by(rows, |a, b| column.cmp_rows(*a, *b));
                    if !run.rises && !run.falls {
                        session.skip_sort(run.count / 2);
                    }
                }
                None => sort(overs),
            }
        }
        [_, others @ ..] => {
            for over in others {
                sort(std::slice::from_ref(over));
            }
            let all: Vec<String> = overs.iter().rev().cloned().collect();
            sort(&all);
        }
    }
}

/// `graph bar` / `graph hbar`.
#[allow(clippy::too_many_lines)]
pub(super) fn exec_graph_bar(
    session: &mut StataSession,
    rest: &str,
    kind: &str,
) -> Result<(), SessionError> {
    let (mut horizontal, is_dot) = (kind != "bar", kind == "dot");
    let command = format!(
        "graph {} {}",
        if horizontal { "hbar" } else { "bar" },
        rest.trim()
    );
    let (main, opts_raw) = split_options(rest);
    let (main, weight) = split_weight(main)?;
    let (yvars_text, if_expr, in_range) = extract_if_in(&main)?;
    let (mut yvars, trailing_stat) = parse_yvars(session, &yvars_text)?;
    let mut overs: Vec<Over> = Vec::new();
    let mut gopts = GraphOptions::default();
    let mut placement = Placement::default();
    let mut stack = false;
    let mut casewise = false;
    let mut percentages = false;
    let mut nolabel = false;
    let (mut colors, mut intensity) = (colors::NumberedColors::default(), 1.0);
    for opt in graph_options(opts_raw)? {
        let n = opt.name.as_str();
        if n == "over" {
            overs.push(parse_over(session, opt.arg.as_deref().unwrap_or(""))?);
        } else if placement.take(&opt)? {
        } else if n == "stack" {
            stack = true;
        } else if n == "cw" {
            casewise = true;
        } else if n == "percentages" || n == "percent" {
            percentages = true;
        } else if opt_is(n, "nolabel", 5) {
            nolabel = true;
        } else if (n == "bar" && !is_dot) || (is_dot && opt_is(n, "marker", 3)) {
            colors.take(&opt)?;
        } else if opt_is(n, "intensity", 3) {
            intensity = opt.arg.as_deref().map_or(1.0, colors::intensity);
        } else if [
            ("xtitle", 2),
            ("xlabels", 2),
            ("ttitle", 2),
            ("tlabels", 2),
            ("tlines", 3),
            ("xscale", 3),
            ("tscale", 3),
            ("xticks", 4),
            ("xmticks", 3),
            ("xmlabels", 3),
            ("xline", 3),
            ("xlines", 6),
        ]
        .iter()
        .any(|(full, min)| opt_is(n, full, *min))
        {
            return Err(SessionError::runtime(
                198,
                format!("option {n}() not allowed"),
            ));
        } else if gopts.take(&opt, true)? {
        } else if n == "sort"
            || opt_is(n, "marker", 3)
            || BAR_COSMETIC.iter().any(|(full, min)| opt_is(n, full, *min))
        {
            gopts.ignored.push(opt.name.clone());
        } else {
            return Err(SessionError::runtime(
                198,
                format!("option {n}() not allowed"),
            ));
        }
    }
    // Support no-varlist forms: `graph bar (count), over(g)`, `graph bar (percent), over(g)`,
    // and bare `graph bar, over(g)` (defaults to `(percent)` in Stata 19.5).
    let synthetic_count_y = yvars.is_empty();
    if synthetic_count_y {
        let stat = match trailing_stat {
            Some(s @ (BarStat::Count | BarStat::Percent)) => s,
            None if !overs.is_empty() => BarStat::Percent,
            _ => return Err(SessionError::runtime(198, "varlist required")),
        };
        yvars.push(BarVar {
            stat,
            var: String::new(),
        });
    }
    horizontal = placement.horizontal || horizontal && !placement.vertical;
    placement.horizontal = horizontal;
    let family = if horizontal { "hbar" } else { "bar" };
    if placement.ascategory && percentages {
        return Err(not_yet("graph", "bar, ascategory percentages"));
    }
    placement.in_panels = gopts.by.is_some();
    gopts.settle_labels();
    placement.settle(&mut overs, yvars.len())?;
    stack &= !placement.ascategory;
    // `reverse` does not turn a stack.
    placement.yvars.descending ^= stack && placement.reverse;
    let condition = (if_expr.as_deref(), in_range.as_ref());
    let mask = mask_of(session, gopts.by.as_ref(), condition, Some(&overs))?;
    if weight
        .as_ref()
        .is_some_and(|(k, _)| matches!(k.as_str(), "pw" | "pweight"))
        && yvars.iter().any(|v| v.stat == BarStat::Sd)
    {
        return Err(SessionError::runtime(135, "pweights not allowed with (sd)"));
    }
    let (mut weights, wt_kind) = eval_bar_weights(
        session,
        weight.as_ref(),
        &mask,
        (&overs, gopts.by.as_ref()),
        false,
    )?;
    let n_obs = session.dataset().n_obs();
    let columns: Vec<Vec<Option<f64>>> = if synthetic_count_y {
        vec![vec![Some(1.0); n_obs]]
    } else {
        if yvars.iter().any(|v| ts_ops::is_ts_column_name(&v.var)) {
            check_time_order(session, &overs, gopts.by.as_ref())?;
        }
        // Here `if` and weights do not count.
        let rows = with_levels(session, vec![true; n_obs], &overs, None)?;
        let columns = yvars.iter().map(|v| values_among(session, &v.var, &rows));
        columns.collect::<Result<_, _>>()?
    };
    let sample = (0..n_obs).map(|r| mask[r] && weights[r].is_some());
    let sample = with_levels(session, sample.collect(), &overs, gopts.by.as_ref())?;
    let sort_columns = sort_columns(session, &overs)?;
    let mut eligible = sample.clone();
    for (r, e) in eligible.iter_mut().enumerate() {
        *e &= !casewise || columns.iter().chain(&sort_columns).all(|c| c[r].is_some());
        weights[r] = weights[r].filter(|_| *e);
    }
    if gopts.by.is_none() && !eligible.contains(&true) {
        return Err(SessionError::runtime(2000, "no observations"));
    }

    // Facets (`by()`), then categories of the over() variables inside each facet.
    let panels: Vec<(Option<PlotPanel>, Vec<usize>)> = match &gopts.by {
        Some(by) => by_panels(session, by, &eligible)?
            .into_iter()
            .map(|(p, rows)| (Some(p), rows))
            .collect(),
        None => vec![(None, (0..eligible.len()).filter(|&r| eligible[r]).collect())],
    };
    let over_vars: Vec<String> = overs.iter().map(|o| o.var.clone()).collect();
    let keep_missing = overs.iter().any(|o| o.missing);
    // Only box plots draw a total.
    let cells = Cells::new(
        session,
        (&overs, None),
        (&sample, &eligible),
        (placement.asyvars, false),
    )?;
    let (series_levels, n_combos) = (cells.series, cells.combos.len());
    if let Some(by) = &gopts.by {
        session.inner_sort_by_names(&by.vars);
    }
    match &gopts.by {
        None => count_over_sorts(session, &vec![true; eligible.len()], &over_vars),
        Some(_) => {
            for (_, rows) in &panels {
                let mut in_panel = vec![false; eligible.len()];
                rows.iter().for_each(|&row| in_panel[row] = true);
                count_over_sorts(session, &in_panel, &over_vars);
            }
        }
    }
    // The bars are sorted, if they lie or stand for several variables or groups.
    let bars = yvars.len() * series_levels * n_combos;
    let is_sorted = overs.iter().any(|over| over.sort_by.is_some());
    session.skip_sort(match over_vars.len() {
        0 => 0,
        _ if series_levels * n_combos < 2 => 0,
        1 => {
            let more = horizontal || yvars.len() > 1 || overs[0].descending;
            let by_height = if is_sorted && bars > 2 {
                (bars - 1) / 2 + if horizontal { 3 * bars } else { 0 }
            } else {
                0
            };
            (if more { 5 * bars } else { 0 } + by_height) * panels.len()
        }
        overs => 2 * overs * bars * panels.len(),
    });
    let n_series = yvars.len() * series_levels;
    let text_of = |yv: &BarVar| match (yv.stat, &*yv.var) {
        (BarStat::Count, "") => "frequency".to_string(),
        (stat, "") => stat.label(),
        (_, var) if nolabel && yvars.len() > 1 => var.to_string(),
        (BarStat::Percentile(p), var) => format!("p {p:.0} of {var}"),
        (stat, var) => format!("{} of {var}", stat.label()),
    };
    let series_label = |j: usize| match (cells.asyvars, &yvars[j / series_levels]) {
        (true, _) => cells.lists[0][j % series_levels].1.clone(),
        (false, yv) if yvars.len() == 1 => text_of(yv),
        (false, yv) => placement.yvars.text(j, text_of(yv), None),
    };

    let mut spec = PlotSpec::new("", PlotKind::Graph);
    spec.command = Some(command);
    if horizontal {
        spec.orientation = Orientation::Horizontal;
    }
    let mut all_occupied = Vec::new();
    let mut table: Vec<PanelCells<f64>> = Vec::new();
    for (panel, rows) in &panels {
        // values[j][k]
        let mut values: Vec<Vec<Option<f64>>> = vec![vec![None; n_combos]; n_series];
        let mut occupied = vec![false; n_combos];
        let members_of = cells.members(rows);
        for (v, yv) in yvars.iter().enumerate() {
            let col = &columns[v];
            let total: f64 = rows
                .iter()
                .filter(|&&r| col[r].is_some())
                .filter(|&&r| keep_missing || cells.rows.iter().all(|l| l[r].is_some()))
                .filter_map(|&r| weights[r])
                .sum();
            for sl in 0..series_levels {
                for k in 0..n_combos {
                    let cell = &members_of[sl * n_combos + k];
                    let members: Vec<(Option<f64>, f64)> = cell
                        .iter()
                        .copied()
                        .filter(|&r| yv.stat.keeps_missing() || col[r].is_some())
                        .filter_map(|r| weights[r].map(|w| (col[r], w)))
                        .collect();
                    // The count, the share and the sum of missing values are 0.
                    let is_zero = matches!(
                        yv.stat,
                        BarStat::Count | BarStat::Percent | BarStat::Sum | BarStat::RawSum
                    );
                    let has_value = !members.is_empty() || is_zero;
                    occupied[k] |= has_value && !cell.is_empty();
                    // There are no shares of nothing.
                    let is_drawn = !cell.is_empty() && (yv.stat != BarStat::Percent || total > 0.0);
                    values[v * series_levels + sl][k] = match members.is_empty() {
                        true => (is_zero && is_drawn).then_some(0.0),
                        false => compute_weighted(yv.stat, &members, total, wt_kind),
                    };
                }
            }
        }
        all_occupied.push(occupied);
        table.push((panel.as_ref().map(|p| p.id.clone()), values));
        if let Some(p) = panel {
            spec.panels.push(p.clone());
        }
    }
    // Black-box Stata 19.5: `sort(#)` of the fastest categories goes by the shares of the sum, the
    // bars show those of the sum of the absolute values.
    let keys = percentages.then(|| shares(table.clone(), |v| v));
    let keys = [&table[..], keys.as_ref().unwrap_or(&table)];
    let orders = cells.orders(session, &overs, (&weights, wt_kind), &panels, keys)?;
    if percentages {
        table = shares(table, f64::abs);
    }
    let mut labels: Vec<String> = (0..n_series).map(series_label).collect();
    // The levels that `asyvars` draws as series do not name the axis.
    let value_title = match (&yvars[..], percentages) {
        ([yv], false) => Some(text_of(yv)),
        ([yv], true) => Some(format!("percent of {}", text_of(yv))),
        (_, _) => percentages.then(|| "percent".to_string()),
    };
    let drawn = placement.place(&mut table, &mut labels, (&cells, orders), &all_occupied);
    let n_series = labels.len();
    let has_categories = placement.ascategory || cells.lists.len() > usize::from(cells.asyvars);
    let bw = if stack {
        0.6
    } else {
        0.8 / n_series.max(1) as f64
    };
    let is_alone = spec.panels.is_empty();
    let mut layers: Vec<usize> = (0..n_series).collect();
    if stack {
        // The last series of a stack lies below the others. The series that a category draws must
        // follow one another there as in all layers.
        let mut orders: Vec<Vec<usize>> = Vec::new();
        for ((_, values), d) in table.iter().zip(&drawn) {
            for (pos, order) in d.series.iter().enumerate() {
                let is_drawn = |j: &usize| values[*j][pos].is_some();
                orders.push(order.iter().copied().filter(is_drawn).collect());
            }
        }
        layers.clear();
        while let Some(next) = (0..n_series).find(|j| {
            let is_next = |o: &Vec<usize>| o.first() == Some(j) || !o.contains(j);
            !layers.contains(j) && orders.iter().all(is_next)
        }) {
            layers.push(next);
            orders.iter_mut().for_each(|o| o.retain(|&j| j != next));
        }
        if layers.len() < n_series {
            return Err(not_yet(
                "graph",
                "bar, stack with the series sorted by category",
            ));
        }
        layers.reverse();
    }
    for ((panel_id, values), d) in table.iter().zip(&drawn) {
        for &j in &layers {
            let mut bars = Vec::new();
            for (pos, value) in values[j].iter().enumerate() {
                let Some(v) = *value else { continue };
                let place = d.place(pos, j);
                let height = if stack {
                    // Bars below 0 hang from 0 downwards, whatever stands above it.
                    let lower = d.series[pos][..=place].iter();
                    let lower = lower.filter_map(|&i| values[i][pos]);
                    lower.filter(|l| (*l < 0.0) == (v < 0.0)).sum::<f64>()
                } else {
                    v
                };
                let within = if stack { 0.5 } else { place as f64 + 0.5 };
                // A chart without panels lists rows.
                let x = if horizontal && is_alone {
                    pos as f64 + within / if stack { 1.0 } else { n_series as f64 }
                } else if stack {
                    on_axis(horizontal, d.texts.len(), pos as f64 + 1.0)
                } else {
                    let x = pos as f64 + 1.0 - 0.4 + bw * within;
                    on_axis(horizontal, d.texts.len(), x)
                };
                bars.push((x, height));
            }
            let mut layer = PlotLayer::Bar {
                label: Some(labels[j].clone()),
                bars,
                bar_width: (!horizontal || !is_alone).then_some(bw),
                panel: panel_id.clone(),
                style: LayerStyle::default(),
                palette_slot: Some((j % SERIES_PALETTE.len()) as u8),
            };
            if is_dot {
                let usual = color((j % SERIES_PALETTE.len()) as u8);
                let style = layer_style_mut(&mut layer);
                [style.fill, style.outline] = colors.of(j + 1).dot(usual);
            } else {
                (colors.of(j + 1)).paint(0, &mut layer, "", false, intensity);
            }
            spec.layers.push(layer);
        }
    }
    let (mut legend, mut legend_order) = resolve_legend(&gopts.legend, &labels);
    legend.labels = layers.iter().map(|&j| legend.labels[j].clone()).collect();
    for key in &mut legend_order {
        *key = layers.iter().position(|j| j == key).unwrap_or(*key);
    }
    if horizontal {
        apply_graph_options(session, &mut spec, &gopts, None, None)?;
        // The value axis of an hbar runs across: its ytitle()/yline() are the x axis'.
        spec.x_title = match &gopts.y_title {
            Some(lines) => (!lines.is_empty()).then(|| lines.join("\n")),
            None => value_title,
        };
        spec.y_title = None;
        turn_value_axis(&mut spec);
    } else {
        apply_graph_options(session, &mut spec, &gopts, None, value_title)?;
        spec.x_title = gopts
            .x_title
            .as_ref()
            .and_then(|l| (!l.is_empty()).then(|| l.join("\n")));
    }
    if horizontal && is_alone {
        let texts = &drawn[0].texts;
        let rows: Vec<serde_json::Value> = (0..texts.len().max(1))
            .map(|i| {
                json!({
                    "kind": "term",
                    "label": texts.get(i).cloned().unwrap_or_default(),
                    "term": format!("c{i}"),
                    "equation": null,
                })
            })
            .collect();
        spec.metadata.insert("rows".into(), json!(rows));
        spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
    } else {
        put_categories(&mut spec, horizontal, has_categories, &drawn);
    }
    spec.legend = legend;
    spec.metadata
        .insert("legend_order".into(), json!(legend_order));
    spec.metadata.insert("series_count".into(), json!(n_series));
    if stack {
        spec.metadata.insert("stacked".into(), json!(true));
    }
    spec.metadata.insert(
        "bars".into(),
        json!({
            "family": family,
            "statistics": yvars.iter().map(|v| json!({"stat": v.stat.label(), "var": v.var})).collect::<Vec<_>>(),
            "over": over_vars,
            "series": labels,
            "categories": drawn[0].texts,
            "values": table.iter().zip(&drawn).map(|((p, values), d)| json!({
                "panel": p,
                "categories": d.texts,
                "values": values,
            })).collect::<Vec<_>>(),
        }),
    );
    record_plot(session, spec, gopts.target())
}

// =============================================================================================
// graph box / graph hbox
// =============================================================================================

/// Box-plot cosmetic options accepted by `graph box` / `graph hbox`.
const BOX_COSMETIC: &[(&str, usize)] = &[
    ("medtype", 4),
    ("medline", 4),
    ("medmarker", 4),
    ("cwhiskers", 4),
    ("lines", 4),
    ("capsize", 4),
    ("alsize", 4),
    ("intensity", 3),
    ("lintensity", 4),
    ("bargap", 4),
    ("outergap", 5),
    ("yalternate", 4),
    ("xalternate", 4),
    ("exclude0", 8),
    ("allcategories", 3),
    ("nolabel", 5),
    ("showyvars", 5),
    ("legend", 3),
    ("alabel", 4),
    ("blabel", 4),
    ("play", 4),
    ("fxsize", 6),
    ("fysize", 6),
    ("imargin", 4),
];

#[derive(Debug, Clone)]
struct BoxSummary {
    q1: f64,
    median: f64,
    q3: f64,
    lower_adj: f64,
    upper_adj: f64,
    outsides: Vec<f64>,
}

fn compute_box_summary(pairs: &[(f64, f64)], weighted: bool) -> Option<BoxSummary> {
    if pairs.is_empty() {
        return None;
    }
    let sorted = sorted_by_value(pairs);
    let quartiles = pctile_cuts(&sorted, &[25.0, 50.0, 75.0], weighted);
    let (q1, median, q3) = (quartiles[0], quartiles[1], quartiles[2]);
    let iqr = q3 - q1;
    let lo_fence = q1 - 1.5 * iqr;
    let hi_fence = q3 + 1.5 * iqr;
    let mut lower_adj = q1;
    let mut upper_adj = q3;
    let mut outsides = Vec::new();
    for &(x, _) in pairs {
        if x < lo_fence || x > hi_fence {
            outsides.push(x);
        } else {
            if x < lower_adj {
                lower_adj = x;
            }
            if x > upper_adj {
                upper_adj = x;
            }
        }
    }
    Some(BoxSummary {
        q1,
        median,
        q3,
        lower_adj,
        upper_adj,
        outsides,
    })
}

/// `graph box varlist [if] [in] [aw|fw|pw] [, over(...) by(...) asyvars nooutsides cw ...]`
/// and `graph hbox ...`.
#[allow(clippy::too_many_lines)]
pub(super) fn exec_graph_box(
    session: &mut StataSession,
    rest: &str,
    mut horizontal: bool,
) -> Result<(), SessionError> {
    let command = format!(
        "graph {} {}",
        if horizontal { "hbox" } else { "box" },
        rest.trim()
    );
    let (main, opts_raw) = split_options(rest);
    let (main, weight) = split_weight(main)?;
    let (yvars_text, if_expr, in_range) = extract_if_in(&main)?;
    let yvars = resolve_varlist(session.dataset(), yvars_text.trim(), false)?;
    if yvars.is_empty() {
        return Err(SessionError::runtime(198, "varlist required"));
    }
    let mut overs: Vec<Over> = Vec::new();
    let mut gopts = GraphOptions::default();
    let mut placement = Placement::default();
    let mut casewise = false;
    let mut nooutsides = false;
    let mut colors = [(); 2].map(|()| colors::NumberedColors::default());
    for opt in graph_options(opts_raw)? {
        let n = opt.name.as_str();
        if n == "over" {
            overs.push(parse_over(session, opt.arg.as_deref().unwrap_or(""))?);
        } else if placement.take(&opt)? {
        } else if n == "cw" {
            casewise = true;
        } else if opt_is(n, "nooutsides", 5) {
            nooutsides = true;
        } else if n == "box" || opt_is(n, "marker", 3) {
            colors[usize::from(n != "box")].take(&opt)?;
        } else if [
            ("xtitle", 2),
            ("xlabels", 2),
            ("ttitle", 2),
            ("tlabels", 2),
            ("tlines", 3),
            ("xscale", 3),
            ("tscale", 3),
            ("xticks", 4),
            ("xmticks", 3),
            ("xmlabels", 3),
            ("xline", 3),
            ("xlines", 6),
        ]
        .iter()
        .any(|(full, min)| opt_is(n, full, *min))
        {
            return Err(SessionError::runtime(
                198,
                format!("option {n}() not allowed"),
            ));
        } else if gopts.take(&opt, true)? {
        } else if n == "sort" || BOX_COSMETIC.iter().any(|(full, min)| opt_is(n, full, *min)) {
            gopts.ignored.push(opt.name.clone());
        } else {
            return Err(SessionError::runtime(
                198,
                format!("option {n}() not allowed"),
            ));
        }
    }
    horizontal = placement.horizontal || horizontal && !placement.vertical;
    placement.horizontal = horizontal;
    let family = if horizontal { "hbox" } else { "box" };
    let total = overs.iter().position(|o| o.total);
    let is_second = placement.yvars.total || overs.iter().rposition(|o| o.total) != total;
    // `ascategory` and `asyvars` move a total to another place, but not that of the series.
    let moves = placement.ascategory && (overs.len() > 1 || placement.asyvars)
        || (placement.asyvars || overs.len() > 2) && (yvars.len() > 1 || total != Some(0));
    let by_statistic = |o: &Over| o.sort_by.as_ref().is_some_and(|s| s.contains('('));
    if by_statistic(&placement.yvars) || overs.iter().any(by_statistic) {
        return Err(SessionError::option_not_allowed("sort()"));
    }
    let is_odd = total.is_some() && overs.iter().any(Over::sorts_by_variable);
    placement.in_panels = gopts.by.is_some();
    gopts.settle_labels();
    placement.settle(&mut overs, yvars.len())?;
    if is_odd || is_second || total.is_some() && moves {
        return Err(not_yet("graph", "box, total or sort() with these options"));
    }

    let condition = (if_expr.as_deref(), in_range.as_ref());
    let mask = mask_of(session, gopts.by.as_ref(), condition, Some(&overs))?;
    let (mut weights, wt_kind) = eval_bar_weights(
        session,
        weight.as_ref(),
        &mask,
        (&overs, gopts.by.as_ref()),
        true,
    )?;
    let n_obs = session.dataset().n_obs();
    if yvars.iter().any(|v| ts_ops::is_ts_column_name(v)) {
        check_time_order(session, &overs, gopts.by.as_ref())?;
    }
    // `cw` asks for the lags among all rows with levels, before the other rows are dropped.
    let rows = with_levels(session, vec![true; n_obs], &overs, None)?;
    let columns = yvars.iter().map(|v| values_among(session, v, &rows));
    let columns: Vec<Vec<Option<f64>>> = columns.collect::<Result<_, _>>()?;
    let sample = (0..n_obs).map(|r| mask[r] && weights[r].is_some());
    let mut sample: Vec<bool> = sample.collect();
    let left = with_levels(session, sample.clone(), &overs, gopts.by.as_ref())?;
    // An empty chart has the categories of the rows without a level.
    if gopts.by.is_some() || left.contains(&true) {
        sample = left;
    }
    let mut eligible = sample.clone();
    for (r, e) in eligible.iter_mut().enumerate() {
        *e &= !casewise || columns.iter().all(|c| c[r].is_some());
        weights[r] = weights[r].filter(|_| *e);
    }
    let columns = yvars.iter().map(|v| values_among(session, v, &eligible));
    let columns: Vec<Vec<Option<f64>>> = columns.collect::<Result<_, _>>()?;

    let panels: Vec<(Option<PlotPanel>, Vec<usize>)> = match &gopts.by {
        Some(by) => by_panels(session, by, &eligible)?
            .into_iter()
            .map(|(p, rows)| (Some(p), rows))
            .collect(),
        None => vec![(None, (0..eligible.len()).filter(|&r| eligible[r]).collect())],
    };
    let over_vars: Vec<String> = overs.iter().map(|o| o.var.clone()).collect();
    let cells = Cells::new(
        session,
        (&overs, total),
        (&sample, &eligible),
        (placement.asyvars, true),
    )?;
    // Black-box Stata 19.5: the total of a panel comes after the last level of this panel.
    let is_last = |rows: &Vec<usize>, o: usize| {
        let last = rows.iter().filter_map(|&r| cells.rows[o][r]).max();
        last.is_some_and(|last| last + 2 == cells.lists[o].len())
    };
    if total.is_some_and(|o| {
        panels
            .iter()
            .any(|(p, rows)| p.is_some() && !is_last(rows, o))
    }) {
        return Err(not_yet(
            "graph",
            "box, total without the last category in a panel",
        ));
    }
    let (series_levels, n_combos) = (cells.series, cells.combos.len());
    let n_series = yvars.len() * series_levels;
    let series_label = |j: usize| -> String {
        let (v, l) = (j / series_levels, j % series_levels);
        match cells.asyvars {
            true => cells.lists[0][l].1.clone(),
            false if yvars.len() > 1 => {
                (placement.yvars).text(v, yvars[v].clone(), Some(var_label(session, &yvars[v])))
            }
            false => var_label(session, &yvars[v]),
        }
    };

    let mut spec = PlotSpec::new("", PlotKind::Graph);
    spec.command = Some(command);
    let mut all_occupied = Vec::new();
    let mut summaries: Vec<PanelCells<BoxSummary>> = Vec::new();

    for (panel, rows) in &panels {
        let mut panel_boxes: Vec<Vec<Option<BoxSummary>>> = vec![vec![None; n_combos]; n_series];
        let mut occupied = vec![false; n_combos];
        let members_of = cells.members(rows);
        for (v, col) in columns.iter().enumerate() {
            for sl in 0..series_levels {
                for k in 0..n_combos {
                    let members: Vec<(f64, f64)> = members_of[sl * n_combos + k]
                        .iter()
                        .filter_map(|&r| Some((col[r]?, weights[r]?)))
                        .collect();
                    if !members.is_empty() {
                        occupied[k] = true;
                        panel_boxes[v * series_levels + sl][k] =
                            compute_box_summary(&members, wt_kind != BarWeightKind::None);
                    }
                }
            }
        }
        all_occupied.push(occupied);
        summaries.push((panel.as_ref().map(|p| p.id.clone()), panel_boxes));
        if let Some(p) = panel {
            spec.panels.push(p.clone());
        }
    }
    let medians = summaries.iter().map(|(panel, boxes)| {
        let median = |b: &Option<BoxSummary>| b.as_ref().map(|b| b.median);
        let values = boxes.iter().map(|b| b.iter().map(median).collect());
        (panel.clone(), values.collect())
    });
    let medians: Vec<PanelCells<f64>> = medians.collect();
    let keys = [&medians[..], &medians];
    let orders = cells.orders(session, &overs, (&weights, wt_kind), &panels, keys)?;
    let mut labels: Vec<String> = (0..n_series).map(series_label).collect();
    let value_title = (yvars.len() == 1).then(|| var_label(session, &yvars[0]));
    let drawn = placement.place(&mut summaries, &mut labels, (&cells, orders), &all_occupied);
    let n_series = labels.len();
    let has_categories = placement.ascategory || cells.lists.len() > usize::from(cells.asyvars);
    let bw = 0.8 / n_series.max(1) as f64;
    let range_style = LayerStyle {
        marker: horizontal.then(|| "horizontal".to_string()),
        ..LayerStyle::default()
    };

    for ((panel_id, panel_boxes), d) in summaries.iter().zip(&drawn) {
        // The boxes come first: the keys of the legend count layers.
        let (mut boxes, mut marks) = (Vec::new(), Vec::new());
        let mut symbols = Vec::new();
        for (j, series_boxes) in panel_boxes.iter().enumerate().take(n_series) {
            let slot = (j % SERIES_PALETTE.len()) as u8;
            // A box is drawn with lines, which have the color of its outline.
            let [fill, edge] = colors[0].of(j + 1).area(0, color(slot), 1.0);
            let box_color = match edge.as_deref() {
                Some("none") => fill,
                Some(_) => edge,
                None => fill.filter(|fill| fill != "none"),
            };
            let mut range_style = range_style.clone();
            range_style.color.clone_from(&box_color);
            let mut whisker_segs = Vec::new();
            let mut box_segs = Vec::new();
            let mut med_pts = Vec::new();
            let mut out_pts = Vec::new();
            for (pos, bx) in series_boxes.iter().enumerate() {
                let Some(bx) = bx else { continue };
                let x = pos as f64 + 0.6 + bw * (d.place(pos, j) as f64 + 0.5);
                let x = on_axis(horizontal, d.texts.len(), x);
                let point = |v: f64| if horizontal { (v, x) } else { (x, v) };
                whisker_segs.push((x, bx.lower_adj, bx.upper_adj));
                box_segs.push((x, bx.q1, bx.q3));
                med_pts.push(point(bx.median));
                if !nooutsides {
                    out_pts.extend(bx.outsides.iter().map(|&v| point(v)));
                }
            }
            if !whisker_segs.is_empty() {
                marks.push(PlotLayer::Rcap {
                    label: None,
                    intervals: whisker_segs,
                    panel: panel_id.clone(),
                    style: range_style.clone(),
                    palette_slot: Some(slot),
                });
            }
            boxes.push(PlotLayer::Rcap {
                label: Some(labels[j].clone()),
                intervals: box_segs,
                panel: panel_id.clone(),
                style: range_style.clone(),
                palette_slot: Some(slot),
            });
            if !med_pts.is_empty() {
                marks.push(PlotLayer::Scatter {
                    label: None,
                    points: med_pts,
                    panel: panel_id.clone(),
                    style: LayerStyle {
                        fill: box_color.clone(),
                        color: box_color,
                        ..LayerStyle::default()
                    },
                    palette_slot: Some(slot),
                });
            }
            if !out_pts.is_empty() {
                let mut outsides = PlotLayer::Scatter {
                    label: None,
                    points: out_pts,
                    panel: panel_id.clone(),
                    style: LayerStyle::default(),
                    palette_slot: Some(slot),
                };
                let look = colors[1].of(j + 1);
                let symbol = look.symbol();
                look.paint(0, &mut outsides, &symbol, false, 1.0);
                symbols.push((marks.len(), symbol));
                marks.push(outsides);
            }
        }
        let first = spec.layers.len() + boxes.len();
        spec.layers.extend(boxes.into_iter().chain(marks));
        for (k, symbol) in symbols {
            set_symbol(&mut spec, first + k, &symbol);
        }
    }

    let (legend, legend_order) = resolve_legend(&gopts.legend, &labels);
    apply_graph_options(session, &mut spec, &gopts, None, value_title)?;
    if horizontal {
        spec.x_title = spec.y_title.take();
        turn_value_axis(&mut spec);
    }
    put_categories(&mut spec, horizontal, has_categories, &drawn);
    spec.legend = legend;
    spec.metadata
        .insert("legend_order".into(), json!(legend_order));
    spec.metadata.insert("series_count".into(), json!(n_series));
    spec.metadata.insert(
        "boxes".into(),
        json!({
            "family": family,
            "vars": yvars,
            "over": over_vars,
            "series": labels,
            "categories": drawn[0].texts,
        }),
    );
    record_plot(session, spec, gopts.target())
}
