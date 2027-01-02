//! `testnl`: Wald tests of nonlinear equations in the coefficients, by the delta method, and the
//! table of `mtest()` that it shares with `test`.

use super::nlcom::{posted, values_and_gradients};
use super::postest::{
    chi2tail, fmt_cell, ftail, mat_from, normalized_wald, restriction_covariance,
    select_wald_restrictions, split_parenthesized_constraints,
};
use crate::commands::{parse_options, split_options};
use crate::session::{ReturnStore, SessionError, StataMatrix, StataScalar, StataSession};

/// How `mtest()` adjusts the p-values of the single tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Mtest {
    Unadjusted,
    Bonferroni,
    Holm,
    Sidak,
}

/// One test: the chi-squared or F statistic, its degrees of freedom and its p-value.
#[derive(Debug, Clone, Copy)]
pub(super) struct MtestRow {
    pub statistic: f64,
    pub df: f64,
    pub p: f64,
}

impl Mtest {
    /// The method of `mtest`, or `None` for `mtest()`.
    pub(super) fn parse(arg: Option<&str>) -> Result<Option<Self>, SessionError> {
        let Some(arg) = arg.map(str::trim) else {
            return Ok(Some(Self::Unadjusted));
        };
        let all = [
            (Self::Unadjusted, 3),
            (Self::Bonferroni, 1),
            (Self::Holm, 1),
            (Self::Sidak, 1),
        ];
        let is_named = |(method, shortest): &&(Self, usize)| {
            arg.len() >= *shortest && method.name().starts_with(arg)
        };
        match all.iter().find(is_named) {
            _ if arg.is_empty() => Ok(None),
            Some((method, _)) => Ok(Some(*method)),
            None => Err(SessionError::syntax(format!("invalid mtest(): {arg}"))),
        }
    }

    /// `r(mtmethod)`.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Unadjusted => "noadjust",
            Self::Bonferroni => "bonferroni",
            Self::Holm => "holm",
            Self::Sidak => "sidak",
        }
    }

    /// Only tests with a p-value count. Holm's values never fall as the p-values rise.
    fn adjust(self, tests: &[MtestRow]) -> Vec<f64> {
        let n = tests.iter().filter(|test| !test.p.is_nan()).count() as f64;
        let step = |p: f64| {
            let before = tests.iter().filter(|other| other.p < p).count();
            (n - before as f64) * p
        };
        let adjusted = tests.iter().map(|test| {
            let value = match self {
                _ if test.p.is_nan() => return f64::NAN,
                Self::Unadjusted => test.p,
                Self::Bonferroni => n * test.p,
                Self::Sidak => 1.0 - (1.0 - test.p).powf(n),
                Self::Holm => {
                    let smaller = tests.iter().filter(|other| other.p <= test.p);
                    smaller.map(|other| step(other.p)).fold(0.0, f64::max)
                }
            };
            value.min(1.0)
        });
        adjusted.collect()
    }

    /// `r(mtest)` and the printed table. `df_r` is that of an F test. Black-box Stata 19.5: a
    /// test without a p-value takes the name from the adjusted ones, and with `nonlinear` its row
    /// is an empty one at the end, not printed.
    pub(super) fn table(
        self,
        tests: &[MtestRow],
        all: &MtestRow,
        df_r: Option<f64>,
        nonlinear: bool,
    ) -> Result<(StataMatrix, Vec<String>), SessionError> {
        let adjusted = self.adjust(tests);
        let valid = tests.iter().filter(|test| !test.p.is_nan()).count();
        if valid == 0 && self != Self::Unadjusted {
            return Err(SessionError::syntax("0 valid tests"));
        }
        let statistic = if df_r.is_some() { "F" } else { "chi2" };
        let mut names = vec![statistic, "df", "p"];
        if self != Self::Unadjusted {
            names.push(["c1", "adjustp"][usize::from(valid == tests.len())]);
        }
        let shown = |test: &MtestRow| !nonlinear || !test.p.is_nan();
        let rows = tests.iter().zip(&adjusted).filter(|(test, _)| shown(test));
        let cells = rows.flat_map(|(test, adjusted)| {
            let cells = [test.statistic, test.df, test.p, *adjusted];
            cells.into_iter().take(names.len())
        });
        let mut cells: Vec<f64> = cells.collect();
        cells.resize(tests.len() * names.len(), f64::NAN);
        let rows = (1..=tests.len()).map(|i| (String::new(), format!("r{i}")));
        let columns = names
            .iter()
            .map(|name| (String::new(), (*name).to_string()));
        let (rows, columns): (Vec<_>, Vec<_>) = (rows.collect(), columns.collect());
        let matrix = mat_from(rows.len(), columns.len(), rows, columns, &cells);

        let rule = "-".repeat(38);
        let inner = format!("-------+{}", "-".repeat(30));
        let (head, p) = match df_r {
            Some(df_r) => (format!("F(df,{})", fmt_cell(df_r)), "p > F"),
            None => ("chi2".to_string(), "p > chi2"),
        };
        let line = |name: String, test: &MtestRow, p: f64, mark: &str| {
            let name = match nonlinear {
                true => format!("{name:>5}  "),
                // `   (10) ` is one wider than the others, as in Stata.
                false => format!("   {name} "),
            };
            let statistic = number(test.statistic, 2);
            let (df, p) = (fmt_cell(test.df), number(p, 4));
            let width = 19 - name.len();
            format!("{name}|{statistic:>width$}{df:>7}{p:>11}{mark}")
        };
        let mut lines = vec![
            rule.clone(),
            format!("       |{head:>12}{:>7}{p:>11}", "df"),
            inner.clone(),
        ];
        let rows = tests.iter().zip(adjusted).enumerate();
        for (i, (test, adjusted)) in rows.filter(|(_, (test, _))| shown(test)) {
            lines.push(line(format!("({})", i + 1), test, adjusted, "*"));
        }
        lines.extend([inner, line("All".to_string(), all, all.p, ""), rule]);
        lines.push(match self {
            Self::Unadjusted => "* Unadjusted p-values".to_string(),
            _ => {
                let (first, rest) = self.name().split_at(1);
                format!("* {}{rest}-adjusted p-values", first.to_uppercase())
            }
        });
        Ok((matrix, lines))
    }
}

fn number(value: f64, decimals: usize) -> String {
    match value.is_finite() {
        true => format!("{value:.decimals$}"),
        false => ".".to_string(),
    }
}

/// The test with the Wald statistic `wald` on `df` equations.
pub(super) fn mtest_row(wald: f64, df: f64, df_r: Option<f64>) -> MtestRow {
    let (statistic, p) = match df_r {
        Some(df_r) => (wald / df, ftail(df, df_r, wald / df)),
        None => (wald, chi2tail(df, wald)),
    };
    MtestRow { statistic, df, p }
}

/// The sides of each equation, `a = b = c` is `a = b` and `a = c`, and how Stata shows it.
fn equations(main: &str) -> Result<Vec<([String; 2], String)>, SessionError> {
    let count = |c| main.matches(c).count();
    if count('(') != count(')') {
        return Err(SessionError::runtime(132, "parentheses unbalanced"));
    }
    let groups = split_parenthesized_constraints(main)?;
    // `(_b[x]) = 2` is one equation.
    let groups = groups.unwrap_or_else(|| vec![main]);
    let mut out = Vec::new();
    for group in groups {
        let mut sides = group.split('=').filter(|side| !side.is_empty());
        let first = sides.next().unwrap_or_default().trim();
        let mut alone = true;
        for side in sides {
            alone = false;
            let shown = format!("{first} = {}", side.trim_start());
            out.push(([first.to_string(), side.trim().to_string()], shown));
        }
        if alone {
            let text = format!("equation ({}) has no = sign", out.len() + 1);
            return Err(SessionError::syntax(text));
        }
    }
    Ok(out)
}

/// Whether `text` names a variable outside of `_b[]` and the arguments of `e()`, `r()` and the like.
fn names_variable(session: &StataSession, text: &str) -> bool {
    let is_word = |c: char| c.is_alphanumeric() || c == '_';
    // `[eq]x` and `[eq]c.x#c.z` are coefficients.
    let (mut rest, mut brackets, mut named) = (text, 0, false);
    while let Some(c) = rest.chars().next() {
        let len = rest.find(|c| !is_word(c)).unwrap_or(rest.len());
        if len == 0 {
            brackets += i32::from(c == '[') - i32::from(c == ']');
            named = c == ']' || (named && matches!(c, '.' | '#'));
            rest = &rest[c.len_utf8()..];
            continue;
        }
        let (word, behind) = rest.split_at(len);
        rest = behind;
        if matches!(word, "e" | "r" | "c" | "s" | "scalar") && behind.starts_with('(') {
            rest = behind.split_once(')').map_or("", |(_, behind)| behind);
            continue;
        }
        if word == "_n" {
            return true;
        }
        // A variable goes before a scalar.
        let is_name = !c.is_ascii_digit() && !behind.starts_with(['(', '[']);
        if is_name && !named && brackets == 0 {
            let found = crate::runtime::ado_loader::resolve_var_abbrev(session, word);
            if found.is_ok() {
                return true;
            }
        }
    }
    false
}

/// Execute `testnl exp = exp [= exp ...]` or `testnl (exp = exp) (exp = exp) ...`.
pub fn exec_testnl(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    session.r_returns_mut().clear();
    let (main, options) = split_options(rest);
    let fit = posted(session)?;
    let (mut mtest, mut df_r, mut nosvyadjust) = (None, None, false);
    for option in parse_options(options)? {
        match (option.raw_name.as_str(), option.arg.as_deref()) {
            ("mt" | "mte" | "mtes" | "mtest", arg) => mtest = Mtest::parse(arg)?,
            ("df", Some(".")) => df_r = None,
            ("df", Some(arg)) => df_r = crate::runtime::ado_loader::positive_number_option(arg)?,
            (name, Some(_)) if name.len() >= 4 && "iterate".starts_with(name) => {}
            (name, None) if name.len() >= 5 && "nosvyadjust".starts_with(name) => {
                nosvyadjust = true;
            }
            (name, _) => return Err(SessionError::option_not_allowed(name)),
        }
    }
    let is_svy = session.e_returns().get_macro("prefix") == Some("svy");
    if nosvyadjust && !is_svy {
        let text = "nosvyadjust is allowed only with svy models";
        return Err(SessionError::syntax(text));
    }
    let main = main.trim();
    if main.is_empty() {
        return Err(SessionError::syntax("invalid syntax"));
    }
    let equations = equations(main)?;
    let q = equations.len();
    let shows = session.output_enabled();
    if mtest.is_some() && q == 1 {
        mtest = None;
        if shows {
            session.write_output_line("(option mtest ignored with a single condition)");
        }
    }
    if shows {
        session.write_output_line("");
        for (i, (_, shown)) in equations.iter().enumerate() {
            session.write_output_line(&format!("{:>5}  {shown}", format!("({})", i + 1)));
        }
    }
    let texts: Vec<String> = equations.into_iter().flat_map(|(sides, _)| sides).collect();
    if let Some(at) = texts.iter().position(|text| names_variable(session, text)) {
        let text = "contains reference to X rather than _b[X]";
        return Err(SessionError::syntax(format!(
            "equation ({}) {text}",
            at / 2 + 1
        )));
    }
    let missing = |at: usize| {
        let text = format!("equation ({}) evaluates to missing", at / 2 + 1);
        SessionError::runtime(498, text)
    };
    // Stata has put `e()` away at this point.
    let reads_results = |text: &String| {
        let mut places = text.match_indices("e(");
        places.any(|(at, _)| !text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_'))
    };
    if let Some(at) = texts.iter().position(reads_results) {
        return Err(missing(at));
    }
    let (values, grads) = values_and_gradients(session, &fit, &texts, &missing)?;
    let values: Vec<f64> = values.chunks(2).map(|side| side[0] - side[1]).collect();
    let minus = |sides: &[Vec<f64>]| sides[0].iter().zip(&sides[1]).map(|(a, b)| a - b).collect();
    let grads: Vec<Vec<f64>> = grads.chunks(2).map(minus).collect();

    let k = fit.b.len();
    let gradients: Vec<f64> = grads.iter().flatten().copied().collect();
    let rows: Vec<(Vec<f64>, f64)> = grads.into_iter().map(|row| (row, 0.0)).collect();
    let m = restriction_covariance(&rows, &fit.v, k);
    let (kept, dropped) = select_wald_restrictions(&m, q);
    let df = kept.len() as f64;
    let wald = match kept.is_empty() {
        true => 0.0,
        false => normalized_wald(&m, q, &kept, &values),
    };
    // After `svy`, `df()` is that of the design.
    let adjusted = df_r.map(|df_r| match is_svy && !nosvyadjust && df > 0.0 {
        true => (df_r - df + 1.0, (df_r - df + 1.0) / df_r),
        false => (df_r, 1.0),
    });
    let all = match adjusted {
        Some((left, _)) if left <= 0.0 => MtestRow {
            statistic: 0.0,
            df,
            p: f64::NAN,
        },
        Some((left, share)) => mtest_row(share * wald, df, Some(left)),
        None => mtest_row(wald, df, None),
    };

    let mut lines = Vec::new();
    for at in &dropped {
        let simultaneous = if mtest.is_some() {
            " in simultaneous test"
        } else {
            ""
        };
        lines.push(format!(
            "       Constraint ({}) dropped{simultaneous}",
            at + 1
        ));
    }
    // Without a second equation left there is no table.
    let mtest = mtest.filter(|_| kept.len() > 1);
    let mut store = ReturnStore::default();
    lines.push(String::new());
    let left = adjusted.map(|(left, _)| left.max(0.0));
    if let Some(mtest) = mtest {
        let wald = |i: usize| normalized_wald(&m, q, &[i], &values);
        let tests: Vec<MtestRow> = (0..q).map(|i| mtest_row(wald(i), 1.0, df_r)).collect();
        let (matrix, table) = mtest.table(&tests, &all, left, true)?;
        store.set_matrix("mtest", matrix);
        store.set_macro("mtmethod", mtest.name());
        lines.extend(table);
    } else {
        let (head, p) = match left {
            Some(left) => (format!("F({df}, {})", fmt_cell(left)), "Prob > F"),
            None => (format!("chi2({df})"), "Prob > chi2"),
        };
        lines.push(format!("{head:>22} ={:>12}", number(all.statistic, 2)));
        lines.push(format!("{p:>22} ={:>14}", number(all.p, 4)));
    }
    let names = |axis: char, n: usize| (1..=n).map(move |i| (String::new(), format!("{axis}{i}")));
    let rows: Vec<(String, String)> = names('r', q).collect();
    store.set_matrix("G", mat_from(q, k, rows.clone(), fit.stripes, &gradients));
    store.set_matrix("R", mat_from(q, 1, rows, names('c', 1).collect(), &values));
    store.set_scalar("df", StataScalar::from_f64(df));
    if let Some(left) = left {
        store.set_scalar("df_r", StataScalar::from_f64(left));
    }
    let statistic = if left.is_some() { "F" } else { "chi2" };
    store.set_scalar(statistic, StataScalar::from_f64(all.statistic));
    store.set_scalar("p", StataScalar::from_f64(all.p));
    *session.r_returns_mut() = store;
    if shows {
        lines
            .iter()
            .for_each(|line| session.write_output_line(line));
    }
    Ok(())
}
