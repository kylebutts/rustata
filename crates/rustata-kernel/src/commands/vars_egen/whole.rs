//! `egen` functions of the whole sample, without groups.

use super::*;
use crate::commands::data_glue::select_percentile;

/// What a function without groups has read, for the function itself and for `r()`.
pub(super) struct Whole {
    /// The numbers among the values of the argument in the sample, in the order of the rows.
    pub(super) numbers: Vec<f64>,
    /// How many rows the sample has.
    selected: usize,
}

impl Whole {
    pub(super) fn new(numbers: Vec<f64>, selected: usize) -> Self {
        Self { numbers, selected }
    }

    /// `None` if the argument is not read here: its values are the same as those of
    /// [`EgenCall::values`], but there is no list of them with a place for every row.
    pub(super) fn read(session: &StataSession, call: &EgenCall) -> Option<Self> {
        if !call.by_vars.is_empty() || call.few_rows.is_some() || call.values.borrow().is_some() {
            return None;
        }
        let expr = parse_expr(&call.args).ok()?;
        let bound = BoundNumExpr::compile(&expr, session, None, false)?;
        if !bound.packed_is_exact() || matches!(bound, BoundNumExpr::Const(_)) {
            return None;
        }
        let ctx = BoundEvalCtx::from_session(session);
        let rows = DenseRows {
            first: 0,
            end: call.mask.len(),
            mask: (!call.all_selected).then_some(call.mask.as_slice()),
            whole_from: bound.whole_from(),
        };
        let (mut numbers, missing) = bound.packed_values(&ctx, rows, session.processors());
        let mut selected = numbers.len();
        if !call.all_selected {
            let mut mask = call.mask.iter();
            numbers.retain(|_| *mask.next().expect("one for each row"));
            selected = numbers.len();
        }
        if missing > 0 {
            numbers.retain(|x| *x <= MAX_STATA_DOUBLE);
        }
        // There is only one zero.
        numbers.iter_mut().for_each(|x| *x += 0.0);
        Some(Self { numbers, selected })
    }

    /// The statistic and the number of rows that get it. `missing` is the option of `total()`.
    pub(super) fn statistic(&self, stat: GroupStat, missing: bool) -> (StataNum, usize) {
        let numbers = &self.numbers;
        let n = numbers.len();
        let sum = || numbers.iter().fold(0.0, |sum, x| sum + x);
        let value = match stat {
            _ if self.selected == 0 => None,
            GroupStat::Count => Some(n as f64),
            GroupStat::Total => (n > 0 || !missing).then(sum),
            GroupStat::Mean => (n > 0).then(|| sum() / n as f64),
            GroupStat::Min => numbers.iter().copied().reduce(f64::min),
            GroupStat::Max => numbers.iter().copied().reduce(f64::max),
            GroupStat::Sd => (n >= 2).then(|| {
                let mean = sum() / n as f64;
                let squares = numbers.iter().map(|x| (x - mean) * (x - mean));
                (squares.fold(0.0, |sum, x| sum + x) / (n as f64 - 1.0)).sqrt()
            }),
            GroupStat::Pctile(p) => (n > 0).then(|| select_percentile(&mut numbers.clone(), p)),
        };
        (value.map_or(MISSING, StataNum::from_f64), self.selected)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The commands that read the sample at once give what they give row by row: with a term that
    /// is not computed in blocks, such as `cond(1, x, runiform())`, there is a value for each row.
    #[test]
    fn functions_of_the_whole_sample_do_not_depend_on_how_it_is_read() {
        let mut session = StataSession::new(std::env::temp_dir());
        let run = |session: &mut StataSession, text: &str| {
            session
                .run_script(text)
                .unwrap_or_else(|e| panic!("{text}: {e:?}"));
        };
        run(
            &mut session,
            "set obs 40000\nset seed 5\ngen double x = rnormal() if runiform() < .9\n\
             replace x = .a in 7\ngen byte b = int(9 * runiform())\ngen float f = -b\n\
             gen str3 s = \"a\"\ngen byte none = .",
        );
        let functions = [
            "total", "mean", "sd", "min", "max", "count", "median", "pctile", "std", "rank",
        ];
        for argument in ["x", "b", "f", "none", "x * 2 - b", "-f", "x > 0"] {
            for function in functions {
                for condition in ["", " if b > 3", " in 5/39000", " if b == 77", " if x < ."] {
                    let option = match function {
                        "pctile" => ", p(33)",
                        "total" if argument == "none" => ", missing",
                        _ => "",
                    };
                    let mut results = Vec::new();
                    for (threads, argument) in [
                        (1, argument.to_string()),
                        (4, argument.to_string()),
                        (1, format!("cond(1, {argument}, runiform())")),
                    ] {
                        session.set_processors(threads).expect("threads");
                        let call = format!("{function}({argument}){condition}{option}");
                        run(&mut session, &format!("egen double new = {call}"));
                        let column = session.dataset().variable("new").expect("made").data();
                        let cells: Vec<_> = (0..40_000).map(|row| column.get_num(row)).collect();
                        let returned = session.r_returns_mut();
                        let stored = ["N", "sum_w", "sum", "mean", "min", "max", "sd", "Var", "r1"]
                            .map(|name| returned.get_scalar(name).cloned());
                        results.push((cells, stored));
                        run(&mut session, "drop new");
                    }
                    for other in &results[1..] {
                        assert!(*other == results[0], "{function}({argument}){condition}");
                    }
                }
            }
        }
    }
}
