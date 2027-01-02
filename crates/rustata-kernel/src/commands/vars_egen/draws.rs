//! `egen` with random numbers in its argument or in `if`.
//!
//! Most of these functions read the argument and the condition more than once, each time with new
//! random numbers. Black-box Stata 19.5, every row of the result and the number drawn afterwards:
//!
//! - With groups the data are sorted first, and the numbers are drawn in that order. One statement
//!   after the other goes through all rows. In the lists below, `v` reads the argument, `c` the
//!   condition, and `c?v` the argument only where the condition holds.
//!   - `total()`: `c v`; with `missing`: `c v v c`, where the second pair counts
//!   - `count()`: `v c`
//!   - `mean()`: `c v v c`, the sum and the number of values
//!   - `sd()`: the mean, then `c v v c v c`: squares, number of values, whether there is any
//!   - `min()`, `max()`: `c?v`
//!   - `std()`: as `sd()`, then `c?v`
//!   - `pc()`: `c v`, then `c?v`
//!   - at the end `c` picks the rows that get the result, except in `std()` and `pc()`
//!
//!   An `if` without random numbers, or next to `in`, is read once before that.
//! - Without groups `v` is read in all rows of `in`, then `c` for the statistic and `c` again for
//!   the rows that get it; `count()` reads `v c`, then `c`.
//! - `median()`, `pctile()`, `rank()`, `mode()`, `seq()` and the option `missing` of `min()` and
//!   `max()` read `c` once and then `v` in the sample.
//! - With groups, a statement has room for [`MOST_SUMS`] running sums. Each turn of a statistic that
//!   adds up takes one, and one more for every `sum()` in the argument and the condition.

use super::whole::Whole;
use super::*;
use crate::commands::data::probe_expr_side_effect_free;
use crate::runtime::expr::{RunningSumState, draws, order_matters};

/// What a statement reads in every row.
#[derive(Clone, Copy, PartialEq)]
enum Turn {
    IfValue,
    ValueIf,
    ValueWhereIf,
    If,
}
use Turn::{If, IfValue, ValueIf, ValueWhereIf};

/// Stata stops with r(130) if a statement with groups has more running sums.
const MOST_SUMS: usize = 5;

fn too_long() -> SessionError {
    SessionError::runtime(130, "expression too long")
}

/// How the argument and the condition of a function are read when one of them draws.
pub(super) struct Draws {
    value: Expr,
    /// Whether the order of the rows decides the values of the argument.
    value_in_order: bool,
    /// The condition, if it is drawn again each time.
    condition: Option<Expr>,
    /// How often a statement calls the running `sum()`, in the argument and the condition.
    running_sums: usize,
}

/// Whether the function reads the argument and the condition several times.
fn reads_again(func: &str, with_missing: bool) -> bool {
    match func {
        "total" | "sum" | "mean" | "sd" | "count" | "std" | "pc" => true,
        "min" | "max" => !with_missing,
        _ => false,
    }
}

/// Whether the function reads the condition once, before anything else.
fn reads_once(func: &str, by: bool) -> bool {
    match func {
        "median" | "pctile" | "rank" | "mode" | "seq" | "min" | "max" => true,
        "tag" | "group" | "cut" | "rowmean" | "rowmin" | "rowmax" | "rowmedian" | "rowpctile"
        | "anycount" | "anymatch" | "anyvalue" => !by,
        _ => false,
    }
}

/// Whether the text can call a function of random numbers, and does.
fn expr_that_draws(source: &str) -> Option<Expr> {
    let expr = source.contains('(').then(|| parse_expr(source).ok())??;
    draws(&expr).then_some(expr)
}

impl Draws {
    /// `None` if nothing is drawn, or if the function marks its sample once and only the condition
    /// draws. An error for functions whose rule is not known.
    pub(super) fn new(
        session: &StataSession,
        func: &str,
        args: &str,
        condition: Option<&str>,
        has_in: bool,
        by: bool,
        with_missing: bool,
    ) -> Result<Option<Self>, SessionError> {
        let source_of_condition = condition;
        let condition = condition.and_then(expr_that_draws);
        let again = reads_again(func, with_missing);
        let restricted = session.row_restriction().is_some();
        // The order of the groups decides which row gets which number. Two cases are not known:
        // how `seq()` counts then, and how `sort` left ties before version 17. With `in` the
        // condition is read in the order of the data, but not an argument that depends on it.
        let old_ties = session.user_version_num() < 17.0;
        let in_order = || parse_expr(args).is_ok_and(|value| order_matters(&value));
        let unknown_order = by
            && match has_in {
                true => old_ties && in_order(),
                false => old_ties || func == "seq",
            };
        let known = again || reads_once(func, by);
        if condition.is_some() && (restricted || unknown_order || !known) {
            let what = format!("egen, {func}() with random numbers in `if`");
            return Err(SessionError::not_implemented(what));
        }
        let reads_values = again || matches!(func, "min" | "max" | "median" | "pctile" | "rank");
        if session.dataset().n_obs() == 0 || restricted || !reads_values {
            return Ok(None);
        }
        let value = match expr_that_draws(args) {
            Some(value) => value,
            None if condition.is_none() => return Ok(None),
            None => parse_expr(args)?,
        };
        // An argument that is no number stops the function before it draws.
        probe_expr_side_effect_free(session, &value, Some(0))?.as_num()?;
        let value_in_order = order_matters(&value);
        let reads_if_first = by && has_in;
        let condition = condition.filter(|_| again && !reads_if_first);
        let in_condition = source_of_condition
            .filter(|_| !reads_if_first)
            .and_then(|source| parse_expr(source).ok());
        let sums =
            [Some(&value), in_condition.as_ref()].map(|expr| expr.map_or(0, count_running_sums));
        if by && sums.iter().any(|&sums| sums > MOST_SUMS) {
            return Err(too_long());
        }
        if condition.is_none() && !value_in_order {
            return Ok(None);
        }
        let running_sums = sums.iter().sum();
        Ok(Some(Self {
            value,
            value_in_order,
            condition,
            running_sums,
        }))
    }

    /// Whether [`Self::cells`] gives the new variable, and not [`EgenCall::values`].
    pub(super) fn reads_again(&self, call: &EgenCall) -> bool {
        reads_again(&call.func, call.flag("missing", 7))
            && (self.condition.is_some() || !call.by_vars.is_empty())
    }

    /// Whether the condition is drawn again each time: the selection must not draw it, then.
    pub(super) fn draws_condition(&self) -> bool {
        self.condition.is_some()
    }

    /// One statement: what `turns` read in the rows with `visited`, in the order of the data.
    /// `each` gets the row, the number of the turn and the value (`.` for [`Turn::If`]) where the
    /// condition holds. Without a condition of its own the statement takes that from `known`.
    fn statement(
        &self,
        session: &StataSession,
        visited: Option<&[bool]>,
        known: &[bool],
        turns: &[Turn],
        each: impl FnMut(usize, usize, StataNum),
    ) -> Result<(), SessionError> {
        let compile = |expr| BoundNumExpr::compile_with_running_sum(expr, session, None, true);
        let value = compile(&self.value);
        let condition = self.condition.as_ref().map(compile);
        if let (Some(value), Some(condition)) = (
            &value,
            condition
                .as_ref()
                .map_or(Some(None), |c| c.as_ref().map(Some)),
        ) {
            return session.with_dataset_ref_and_rng_mut(|data, rng, by_ctx| {
                let ctx = BoundEvalCtx {
                    cols: crate::runtime::expr::ColumnView::All(data.variables()),
                    n_obs: data.n_obs(),
                    by_ctx,
                    e_sample: data.live_sample(),
                };
                // Every place where Stata reads the expression has a running `sum()` of its own.
                let sums =
                    |slots: usize| vec![vec![RunningSumState::default(); slots]; turns.len()];
                let mut value_sums = sums(value.1);
                let mut condition_sums = sums(condition.map_or(0, |(_, slots)| *slots));
                let read = |of_value: bool, turn: usize, row: usize| {
                    let (expr, sums) = match condition {
                        _ if of_value => (&value.0, &mut value_sums[turn]),
                        Some((expr, _)) => (expr, &mut condition_sums[turn]),
                        None => return Ok(StataNum::Finite(f64::from(u8::from(known[row])))),
                    };
                    Ok(expr.eval_with_state(&ctx, Some(&mut *rng), Some(sums), row))
                };
                take_turns(known.len(), visited, turns, read, each)
            });
        }
        if self.running_sums > 0 {
            return Err(SessionError::not_implemented(
                "egen with random numbers and sum() in this expression",
            ));
        }
        let read = |of_value: bool, _: usize, row: usize| {
            let expr = match &self.condition {
                _ if of_value => &self.value,
                Some(condition) => condition,
                None => return Ok(StataNum::Finite(f64::from(u8::from(known[row])))),
            };
            eval_expr(expr, session, Some(row))?.as_num()
        };
        take_turns(known.len(), visited, turns, read, each)
    }

    /// The new variable of a function that reads again. `of_value` gives the result of `std()` and
    /// `pc()` from a value, the mean of its group and the standard deviation or the sum.
    pub(super) fn cells(
        &self,
        session: &mut StataSession,
        call: &EgenCall,
        of_value: impl Fn(f64, f64, f64) -> f64,
    ) -> Result<Vec<StataNum>, SessionError> {
        if call.by_vars.is_empty() {
            return self.cells_of_sample(session, call, of_value);
        }
        let exprs: Vec<&Expr> = std::iter::once(&self.value)
            .chain(&self.condition)
            .collect();
        let cells = within_groups(session, &call.by_vars, &exprs, true, |session, order| {
            let known = call.mask_in(order);
            let groups = group_of_each_row(session, known.len());
            self.cells_of_groups(session, call, &known, &groups, of_value)
        });
        if cells.as_ref().is_err_and(|error| error.rc() == 130) {
            // The data have been sorted by then.
            let data = session.dataset();
            let keys = call.by_vars.iter();
            let keys: Vec<usize> = keys.filter_map(|name| data.variable_index(name)).collect();
            session.sort_order(&keys, 0, data.n_obs(), false);
        }
        cells
    }

    fn cells_of_groups(
        &self,
        session: &StataSession,
        call: &EgenCall,
        known: &[bool],
        groups: &[usize],
        of_value: impl Fn(f64, f64, f64) -> f64,
    ) -> Result<Vec<StataNum>, SessionError> {
        // Lags need data in the order of time, which these no longer are.
        probe_expr_side_effect_free(session, &self.value, Some(0))?;
        let func = call.func.as_str();
        let n_groups = groups.last().map_or(0, |last| last + 1);
        // The sum of the first turn and the number of values of all turns.
        let mut sums = vec![0.0; n_groups];
        let mut counts = vec![[0_usize; 3]; n_groups];
        let statement = |turns: &[Turn], each: &mut dyn FnMut(usize, usize, StataNum)| {
            let adds_up = !matches!(turns, [ValueWhereIf | If]);
            if adds_up && turns.len() * (1 + self.running_sums) > MOST_SUMS {
                return Err(too_long());
            }
            self.statement(session, None, known, turns, each)
        };
        let result: Vec<Option<f64>> = match func {
            "min" | "max" => {
                let mut ends = vec![None; n_groups];
                statement(&[ValueWhereIf], &mut |row, _, value| {
                    if let StataNum::Finite(x) = value {
                        let end = &mut ends[groups[row]];
                        *end = Some(end.map_or(x, |end| match func {
                            "min" => f64::min(end, x),
                            _ => f64::max(end, x),
                        }));
                    }
                })?;
                ends
            }
            _ => {
                let turns: &[Turn] = match func {
                    "count" => &[ValueIf],
                    "pc" => &[IfValue],
                    "total" | "sum" if !call.flag("missing", 1) => &[IfValue],
                    _ => &[IfValue, ValueIf],
                };
                statement(turns, &mut |row, turn, value| {
                    if let StataNum::Finite(x) = value {
                        counts[groups[row]][turn] += 1;
                        if turn == 0 {
                            sums[groups[row]] += x;
                        }
                    }
                })?;
                let of_group = sums.iter().zip(&counts);
                let of_group = of_group.map(|(&sum, count)| match func {
                    "count" => Some(count[0] as f64),
                    "mean" | "sd" | "std" => (count[1] > 0).then(|| sum / count[1] as f64),
                    _ => (turns.len() == 1 || count[1] > 0).then_some(sum),
                });
                of_group.collect()
            }
        };
        let means = result;
        let result = if matches!(func, "sd" | "std") {
            let mut squares = vec![0.0; n_groups];
            counts.fill([0; 3]);
            statement(&[IfValue, ValueIf, ValueIf], &mut |row, turn, value| {
                let StataNum::Finite(x) = value else {
                    return;
                };
                let group = groups[row];
                counts[group][turn] += 1;
                // Without a mean there is no square, and the sum of none is 0.
                if let (0, Some(mean)) = (turn, means[group]) {
                    squares[group] += (x - mean) * (x - mean);
                }
            })?;
            let of_group = squares.iter().zip(&counts);
            let sd = of_group.map(|(square, count)| {
                let variance = square / (count[1] as f64 - 1.0);
                Some(variance.sqrt()).filter(|sd| count[2] > 0 && sd.is_finite())
            });
            sd.collect()
        } else {
            means.clone()
        };
        let mut cells = vec![MISSING; known.len()];
        if matches!(func, "std" | "pc") {
            statement(&[ValueWhereIf], &mut |row, _, value| {
                let group = groups[row];
                if let (StataNum::Finite(x), Some(mean), Some(scale)) =
                    (value, means[group], result[group])
                {
                    cells[row] = StataNum::from_f64(of_value(x, mean, scale));
                }
            })?;
        } else if self.condition.is_some() {
            statement(&[If], &mut |row, _, _| {
                cells[row] = result[groups[row]].map_or(MISSING, StataNum::from_f64);
            })?;
        } else {
            for (row, _) in known.iter().enumerate().filter(|(_, on)| **on) {
                cells[row] = result[groups[row]].map_or(MISSING, StataNum::from_f64);
            }
        }
        Ok(cells)
    }

    /// Without groups, for a condition that draws. What the statistic has read is left for `r()`.
    fn cells_of_sample(
        &self,
        session: &StataSession,
        call: &EgenCall,
        of_value: impl Fn(f64, f64, f64) -> f64,
    ) -> Result<Vec<StataNum>, SessionError> {
        let func = call.func.as_str();
        // The rows of `in`: the condition is not part of the mask.
        let rows = call.mask.as_slice();
        let visited = (!call.all_selected).then_some(rows);
        let (mut numbers, mut selected) = (Vec::new(), 0);
        let values = if func == "count" {
            self.statement(session, visited, rows, &[ValueIf], |_, _, value| {
                selected += 1;
                numbers.extend(value.finite());
            })?;
            Vec::new()
        } else {
            let values = call.values(session)?;
            self.statement(session, visited, rows, &[If], |row, _, _| {
                selected += 1;
                numbers.extend(values[row].finite());
            })?;
            values
        };
        let numbers_read = numbers.len();
        let whole = call.whole.get_or_init(|| Whole::new(numbers, selected));
        let with_missing = call.flag("missing", 1);
        let mut cells = vec![MISSING; rows.len()];
        if numbers_read == 0 && with_missing && matches!(func, "total" | "sum") {
            return Ok(cells);
        }
        let statistic = |stat| whole.statistic(stat, with_missing).0;
        let result = match func {
            // The last reading can pick rows although the first one found none.
            "total" | "sum" | "count" if selected == 0 => StataNum::Finite(0.0),
            "total" | "sum" | "pc" => statistic(GroupStat::Total),
            "count" => statistic(GroupStat::Count),
            "min" => statistic(GroupStat::Min),
            "max" => statistic(GroupStat::Max),
            "mean" => statistic(GroupStat::Mean),
            _ => statistic(GroupStat::Sd),
        };
        let mean = statistic(GroupStat::Mean);
        self.statement(session, visited, rows, &[If], |row, _, _| {
            cells[row] = match func {
                "std" | "pc" => match (values[row], mean, result) {
                    (StataNum::Finite(x), StataNum::Finite(mean), StataNum::Finite(scale)) => {
                        StataNum::from_f64(of_value(x, mean, scale))
                    }
                    _ => MISSING,
                },
                _ => result,
            };
        })?;
        Ok(cells)
    }

    /// For the functions that read the condition once: the values of the argument in the sample,
    /// for [`EgenCall::values`]. With groups and `if` alone the data are sorted by then, and `_n`
    /// counts the sorted rows.
    pub(super) fn keep_values(
        &self,
        session: &mut StataSession,
        call: &EgenCall,
    ) -> Result<(), SessionError> {
        if !self.value_in_order || reads_again(&call.func, call.flag("missing", 7)) {
            return Ok(());
        }
        let of_groups = matches!(call.func.as_str(), "min" | "max");
        let is_sorted = of_groups || (call.if_expr.is_some() && !call.has_in);
        let values = if call.by_vars.is_empty() || !is_sorted {
            eval_numeric_exp(session, &call.args, &call.mask)?
        } else {
            let exprs = [&self.value];
            within_groups(
                session,
                &call.by_vars,
                &exprs,
                of_groups,
                |session, order| eval_numeric_exp(session, &call.args, &call.mask_in(order)),
            )?
        };
        *call.values.borrow_mut() = Some(values);
        Ok(())
    }
}

/// Goes through the rows with `visited`. `read` gets whether the argument is wanted (or else the
/// condition), the number of the turn and the row.
fn take_turns(
    rows: usize,
    visited: Option<&[bool]>,
    turns: &[Turn],
    mut read: impl FnMut(bool, usize, usize) -> Result<StataNum, SessionError>,
    mut each: impl FnMut(usize, usize, StataNum),
) -> Result<(), SessionError> {
    for row in (0..rows).filter(|&row| visited.is_none_or(|visited| visited[row])) {
        for (number, turn) in turns.iter().enumerate() {
            let mut value = MISSING;
            if *turn == ValueIf {
                value = read(true, number, row)?;
            }
            let holds = read(false, number, row)?.is_truthy();
            if *turn == IfValue || (*turn == ValueWhereIf && holds) {
                value = read(true, number, row)?;
            }
            if holds {
                each(row, number, value);
            }
        }
    }
    Ok(())
}

/// The number of the group of each row of the sorted data.
fn group_of_each_row(session: &StataSession, rows: usize) -> Vec<usize> {
    let context = session.by_group_context();
    let (mut groups, mut number) = (Vec::with_capacity(rows), 0);
    while groups.len() < rows {
        let bounds = context.and_then(|context| context.group_bounds(groups.len()));
        groups.resize(bounds.map_or(rows, |(_, end)| end), number);
        number += 1;
    }
    groups
}

fn count_running_sums(expr: &Expr) -> usize {
    match expr {
        Expr::Num(_) | Expr::Str(_) | Expr::Ident(_) | Expr::TsVar { .. } | Expr::Coef(_) => 0,
        Expr::Subscript { index: e, .. } | Expr::Unary { expr: e, .. } => count_running_sums(e),
        Expr::Binary { left, right, .. } => count_running_sums(left) + count_running_sums(right),
        Expr::Call { name, args } => {
            usize::from(name.eq_ignore_ascii_case("sum"))
                + args.iter().map(count_running_sums).sum::<usize>()
        }
    }
}
