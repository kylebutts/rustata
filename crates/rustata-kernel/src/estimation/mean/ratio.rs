//! What `ratio` has beside `mean`: the list of its ratios and their linearization.
//!
//! A ratio `R = Y/X` of two totals has the variance of the total of `(y - R x)/X`. All rules are
//! those of black-box StataNow/SE 19.5.

use super::OverCells;
use crate::commands::result_tables::show;
use crate::commands::{is_valid_stata_name_syntax, parse_options, resolve_varlist, split_options};
use crate::dataset::StataDataset;
use crate::estimation::coefficient_table::{Style, fit_lines};
use crate::estimation::estout::abbrev_row_label;
use crate::estimation::result::{DisplayOptions, EstimationResult};
use crate::session::{SessionError, StataSession};

/// The ratios `(name: y/x) (y/x)`.
pub(in crate::estimation) struct Ratios {
    pub(in crate::estimation) names: Vec<String>,
    /// The numerator and the denominator of each ratio.
    pub(in crate::estimation) variables: Vec<String>,
}

/// The text in the parentheses that `text` starts with, and what comes behind them.
fn in_parentheses(text: &str) -> Option<(&str, &str)> {
    let mut depth = 0;
    for (at, c) in text.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            let inside = text.get(1..at).filter(|_| c == ')')?;
            return Some((inside.trim(), text[at + 1..].trim_start()));
        }
    }
    None
}

impl Ratios {
    pub(in crate::estimation) fn parse(
        data: &StataDataset,
        text: &str,
    ) -> Result<Self, SessionError> {
        let invalid = || SessionError::syntax("ratios must be written as y/x or (name: y/x)");
        let mut ratios = Self {
            names: Vec::new(),
            variables: Vec::new(),
        };
        let mut rest = text.trim();
        if !rest.contains('(') {
            ratios.push(data, rest)?;
            return Ok(ratios);
        }
        while !rest.is_empty() {
            let (ratio, behind) = in_parentheses(rest).ok_or_else(invalid)?;
            ratios.push(data, ratio)?;
            rest = behind;
        }
        Ok(ratios)
    }

    fn push(&mut self, data: &StataDataset, ratio: &str) -> Result<(), SessionError> {
        let invalid = || SessionError::syntax(format!("{ratio} is not a ratio of two variables"));
        let (name, variables) = match ratio.split_once(':') {
            Some((name, variables)) => (name.trim().to_string(), variables),
            None => (format!("_ratio_{}", self.names.len() + 1), ratio),
        };
        let variables = match in_parentheses(variables.trim()) {
            Some((inside, "")) => inside,
            _ => variables,
        };
        if name.split_whitespace().nth(1).is_some() {
            return Err(SessionError::runtime(503, "a ratio has only one name"));
        }
        let is_free = name == "_cons" || name.starts_with("str") && name != "strL";
        let is_reserved = !is_free && crate::commands::is_reserved_stata_name(&name);
        if is_reserved || !is_valid_stata_name_syntax(&name) {
            return Err(SessionError::runtime(7, format!("{name} is no valid name")));
        }
        let (above, below) = match variables.split_once('/') {
            Some((above, _)) if above.split_whitespace().count() != 1 => return Err(invalid()),
            Some((_, below)) if below.contains('/') => return Err(invalid()),
            Some((above, below)) => (above, below),
            None => (variables, ""),
        };
        let mut found = Vec::new();
        for word in above.split_whitespace().chain(below.split_whitespace()) {
            if word.contains('.') {
                let message = "factor-variable and time-series operators not allowed";
                return Err(SessionError::runtime(101, message));
            }
            let is_name = |c: char| c.is_alphanumeric() || "_*?~-".contains(c);
            if word.starts_with(|c: char| c.is_ascii_digit() || c == '-')
                || !word.chars().all(is_name)
            {
                return Err(invalid());
            }
            found.extend(resolve_varlist(data, word, false)?);
        }
        let (rc, message) = match found.len() {
            2 => (0, ""),
            0 => (100, "varlist required"),
            1 => (102, "too few variables specified"),
            _ => (103, "too many variables specified"),
        };
        if rc != 0 {
            return Err(SessionError::runtime(rc, message));
        }
        let is_text = |name: &String| {
            let column = data.variable(name);
            column.is_some_and(|column| column.storage_type().is_string())
        };
        if found.iter().any(is_text) {
            return Err(SessionError::runtime(109, "string variables not allowed"));
        }
        self.names.push(name);
        self.variables.extend(found);
        Ok(())
    }

    /// `(a:y/x) (b:z/x)`.
    pub(in crate::estimation) fn listing(&self) -> String {
        let pairs = self.names.iter().zip(self.variables.chunks(2));
        let pairs = pairs.map(|(name, pair)| format!("({name}:{}/{})", pair[0], pair[1]));
        pairs.collect::<Vec<_>>().join(" ")
    }
}

/// Refuses an option that is there twice.
pub(in crate::estimation) fn check_once(options: &str) -> Result<(), SessionError> {
    let options = parse_options(options)?;
    for full in "level vce over nolegend coeflegend noheader notable subpop dof".split(' ') {
        let same = |name: &str| full.starts_with(&name.to_ascii_lowercase());
        if options.iter().filter(|own| same(&own.name)).count() > 1 {
            return Err(SessionError::option_not_allowed(full));
        }
    }
    Ok(())
}

/// The totals `Y` and `X` of each ratio in each group.
pub(in crate::estimation) struct Totals(Vec<(f64, f64)>);

impl Totals {
    /// Takes the totals of all variables, `groups` for each.
    pub(in crate::estimation) fn new(totals: &[f64], groups: usize) -> Self {
        let pairs = totals.chunks(2 * groups.max(1)).flat_map(|pair| {
            let (above, below) = pair.split_at(groups);
            above.iter().copied().zip(below.iter().copied())
        });
        Self(pairs.collect())
    }

    /// The ratios. One with a denominator of zero is stored as zero.
    pub(in crate::estimation) fn ratios(&self) -> Vec<f64> {
        let ratio = |&(y, x): &(f64, f64)| if x == 0.0 { 0.0 } else { y / x };
        self.0.iter().map(ratio).collect()
    }

    /// The share of a row in the error of a ratio, before the division by [`Self::scales`].
    pub(in crate::estimation) fn residual(&self, slot: usize, y: f64, x: f64) -> f64 {
        let (total_y, total_x) = self.0[slot];
        y * total_x - x * total_y
    }

    pub(in crate::estimation) fn scales(&self) -> Vec<f64> {
        self.0.iter().map(|(_, x)| x * x).collect()
    }

    /// The groups with weight whose denominator is zero.
    pub(in crate::estimation) fn without_ratio(&self, group_w: &[f64]) -> Vec<bool> {
        let groups = group_w.iter().cycle();
        let pairs = self.0.iter().zip(groups);
        pairs.map(|((_, x), w)| *x == 0.0 && *w != 0.0).collect()
    }
}

/// What is stored where a variance cannot be computed: missing beside a ratio that does not exist,
/// but zero beside a group without rows and if the later of the two groups is none that `varies`.
/// Infinity is missing if the variance `is_robust`, and zero otherwise.
pub(in crate::estimation) fn mend(
    v: &mut [f64],
    without_ratio: &[bool],
    has_rows: &[bool],
    varies: &[bool],
    is_robust: bool,
) {
    let (p, groups) = (without_ratio.len(), has_rows.len());
    for (at, x) in v.iter_mut().enumerate() {
        let (i, j) = ((at / p).min(at % p), (at / p).max(at % p));
        if *x == f64::INFINITY {
            *x = if is_robust { f64::NAN } else { 0.0 };
        } else if i != j && (without_ratio[i] || without_ratio[j]) {
            let is_missing = has_rows[i % groups] && varies[j % groups];
            *x = if is_missing { f64::NAN } else { 0.0 };
        }
    }
}

impl OverCells {
    /// [`OverCells::errors`] of ratios: 4 for a denominator of zero and, with `over()`, 1 for a
    /// ratio of zero, which has no code before version 16.
    pub(in crate::estimation) fn ratio_errors(
        &self,
        group_w: &[f64],
        b: &[f64],
        v: &[f64],
        without_ratio: &[bool],
        is_old: bool,
    ) -> Vec<f64> {
        let zero = match self.vars.is_empty() {
            _ if is_old => 0.0,
            true => 5.0,
            false => 1.0,
        };
        let codes = self.errors(group_w, b, v).into_iter().zip(without_ratio);
        let own = codes.map(|(code, without)| match code {
            _ if *without => 4.0,
            5.0 => zero,
            _ => code,
        });
        own.collect()
    }
}

/// The names and numbers of `rows`, in columns. Counts have commas.
fn counts(fit: &EstimationResult, rows: &[(&str, &str)]) -> Vec<String> {
    let text = |scalar: &str| {
        let value = fit.scalar_f64(scalar).unwrap_or(f64::NAN);
        show(value, "%20.0fc").trim().to_string()
    };
    let values: Vec<String> = rows.iter().map(|(_, scalar)| text(scalar)).collect();
    let width = values.iter().map(String::len).max().unwrap_or(0);
    let lines = rows.iter().zip(&values);
    lines
        .map(|((name, _), value)| format!("{name:16} = {value:>width$}"))
        .collect()
}

/// What `ratio` and `svy: ratio` show: the header, which ratio each name is, and the table. The
/// options are those of the running command.
pub(in crate::estimation) fn table_lines(
    fit: &EstimationResult,
    session: &StataSession,
    level: f64,
    display: DisplayOptions,
) -> Vec<String> {
    let options = parse_options(split_options(&session.typed_fit).1).unwrap_or_default();
    let has = |full: &str, shortest: usize| {
        let mut names = options.iter().map(|own| own.name.to_ascii_lowercase());
        names.any(|name| name.len() >= shortest && full.starts_with(&name))
    };
    let style = Style {
        legend: has("coeflegend", 5),
        ..Style::default()
    };
    let values = fit.displayed_table(&fit.cmd, level, false);
    let mut table = fit_lines(session, fit, &values, level, style);
    if has("vsquish", 7) {
        table.retain(|line| !line.trim_start().eq("|"));
    }
    // The header above a legend is as wide as the narrowest table.
    let width = if style.legend { 62 } else { table[0].len() };
    let mut lines = Vec::new();
    if !display.noheader {
        let is_survey = fit.scalars.contains_key("N_strata");
        lines.extend([String::new(), fit.title.clone()]);
        if is_survey {
            let mut left = vec![
                ("Number of strata", "N_strata"),
                ("Number of PSUs", "N_psu"),
            ];
            let mut right = vec![("Number of obs", "N"), ("Population size", "N_pop")];
            if fit.scalars.contains_key("N_sub") {
                left.push(("Subpop. no. PSUs", "N_subpsu"));
                right.extend([("Subpop. no. obs", "N_sub"), ("Subpop. size", "N_subpop")]);
            }
            right.push(("Design df", "df_r"));
            lines.push(String::new());
            let mut left = counts(fit, &left).into_iter();
            for right in counts(fit, &right) {
                let right = right.replacen("  =", " =", 1);
                let left = left.next().unwrap_or_default();
                let at = width.saturating_sub(right.len());
                lines.push(format!("{left:at$}{right}"));
            }
        } else if let Some(title) = lines.last_mut() {
            let rows = fit.scalar_f64("N").unwrap_or(f64::NAN);
            let rows = format!("Number of obs = {}", show(rows, "%20.0fc").trim());
            *title = format!("{title:0$}{rows}", width.saturating_sub(rows.len()));
        }
        lines.push(String::new());
        if !has("nolegend", 4) {
            let words = |name: &str| fit.macros.get(name).map_or("", String::as_str);
            let variables: Vec<&str> = words("varlist").split(' ').collect();
            for (name, pair) in words("namelist").split(' ').zip(variables.chunks(2)) {
                let name = abbrev_row_label(name, 12, true, &[]);
                lines.push(format!("{name:>13}: {}", pair.join("/")));
            }
            lines.push(String::new());
        }
    }
    if display.notable {
        return lines;
    }
    if let Some(clusters) = fit.scalar_f64("N_clust").filter(|_| !style.legend) {
        let name = fit.macros.get("clustvar").map_or("", String::as_str);
        let clusters = show(clusters, "%20.0fc");
        let note = format!(
            "(Std. err. adjusted for {} clusters in {name})",
            clusters.trim()
        );
        lines.push(format!("{note:>width$}"));
    }
    lines.extend(table);
    lines
}
