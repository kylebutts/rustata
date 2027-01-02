//! The printed table of coefficients.
//!
//! Its numbers are those of `r(table)`. Every width, break and word is that of black-box
//! StataNow/SE 19.5 at a line size of 80.

use super::mi::table::RATIOS;
use super::result::{EstimationResult, cmdline_bases, cmdline_eform_title, fmt_level};
use crate::commands::result_tables::show;
use crate::dataset::{StataDataset, StataNum};
use crate::estimation::estout::abbrev_row_label;
use crate::estimation::result::{ADJUSTED_DF, FactorNote};
use crate::estimation::survival::StregDist;
use crate::runtime::ado_support::shown_notes;
use crate::session::{MatrixCell, StataMatrix, StataMissing, StataScalar, StataSession};
use std::collections::{BTreeMap, BTreeSet};

/// The characters of the widest table.
pub(super) const LINE: usize = 78;
/// The commands whose tables have no tests.
pub(super) const MEANS: [&str; 4] = ["mean", "total", "proportion", "ratio"];

/// The commands that store `r(table)` only after they have published their results, and show the
/// table then, with [`show_stored_table`].
const SHOWN_LATER: [&str; 6] = [
    "proportion",
    "mixed",
    "xtmixed",
    "streg",
    "meglm",
    "xtmelogit",
];

pub(super) fn is_shown_later(command: &str) -> bool {
    // `e(cmd)` of `streg` is its distribution.
    SHOWN_LATER.contains(&command) || StregDist::from_e_cmd(command).is_some()
}

/// Which base levels have a row.
#[derive(Clone, Copy, Default, PartialEq)]
pub(super) enum Bases {
    #[default]
    None,
    /// `baselevels`: those of factor variables.
    Factors,
    /// `allbaselevels`: those of interactions, too.
    All,
}

/// How a table differs from that of most commands.
#[derive(Clone, Copy, Default)]
pub(super) struct Style<'a> {
    /// What stands above the limits.
    pub(super) limits: &'a str,
    /// The title of the estimates, if it is not that of the command.
    pub(super) title: &'a str,
    /// Percentages with two decimals.
    pub(super) percent: bool,
    /// How to write each estimate in an expression, in place of its error and limits.
    pub(super) legend: bool,
}

/// Show the `r(table)` that has just been stored for the results in memory.
pub(super) fn show_stored_table(session: &mut StataSession, level: f64, style: Style) {
    if !session.output_enabled() {
        return;
    }
    let table = session.r_returns().get_matrix("table");
    let Some((fit, table)) = session.active_estimation().zip(table) else {
        return;
    };
    let lines = fit_lines(session, fit, table, level, style);
    session.write_output_line("");
    (lines.iter()).for_each(|line| session.write_output_line(line));
}

/// The printed `table` of `fit`, an `r(table)`. A fit with factors must be the active one: the notes
/// of its levels come from there.
pub(super) fn fit_lines(
    session: &StataSession,
    fit: &EstimationResult,
    table: &StataMatrix,
    level: f64,
    style: Style,
) -> Vec<String> {
    let text = |name: &str| fit.macros.get(name).map_or("", |text| text.trim());
    let number = |name: &str| match fit.scalars.get(name) {
        Some(StataScalar::Float(x)) => Some(*x),
        _ => None,
    };
    let k = fit.b.len();
    let stripes = &table.col_stripes;
    let empty: Vec<bool> = match session.deferred_esample_rows() {
        // The sample is not known before the end of a `by:` loop, but the design is.
        Some(_) => {
            let columns = &fit.design.columns;
            let own = |j: usize| columns.get(j).filter(|c| c.stripe == stripes[j]);
            (0..stripes.len())
                .map(|j| own(j).is_some_and(|c| c.is_empty))
                .collect()
        }
        None => {
            let notes = shown_notes(session, stripes);
            let is_empty = |name: &str| notes.get(name) == Some(FactorNote::Empty);
            stripes.iter().map(|(_, name)| is_empty(name)).collect()
        }
    };
    let command = fit.cmd.as_str();
    let member = match text("cmd2") {
        "" => command,
        member => member,
    };
    let cmdline = match text("cmdline") {
        "" => session.typed_fit.as_str(),
        cmdline => cmdline,
    };
    let offset = [text("offset"), text("offset1")].into_iter();
    let offset = offset.clone().find(|name| !name.is_empty());
    let printed = Printed {
        data: session.dataset(),
        table,
        command,
        depvar: &fit.depvar,
        titles: match style.legend {
            true => vec![format!("{:>11}   Legend", fit.depvar)],
            false => titles(fit, member, cmdline, table, level, style),
        },
        percent: style.percent,
        legend: style.legend,
        errors: fit
            .extra_matrices
            .get("error")
            .filter(|_| command == "ratio"),
        offsets: [offset.unwrap_or(""), text("offset2")],
        base_outcome: number("ibaseout").or_else(|| number("i_base")),
        variances: (0..k)
            .filter_map(|j| fit.v.get(j * (k + 1)).copied())
            .collect(),
        empty: Some(empty),
        bases: cmdline_bases(cmdline),
    };
    let mut lines = printed.lines(Vec::new());
    if fit.extra_matrices.contains_key(ADJUSTED_DF) {
        lines.push("Note: p-values computed using adjusted degrees of freedom.".into());
    }
    lines
}

/// The titles above the numbers.
fn titles(
    fit: &EstimationResult,
    member: &str,
    cmdline: &str,
    table: &StataMatrix,
    level: f64,
    style: Style,
) -> Vec<String> {
    let text = |name: &str| fit.macros.get(name).map_or("", |text| text.trim());
    let narrow = MEANS.contains(&fit.cmd.as_str());
    let variance = text("vcetype");
    let observed = is_bootstrap(variance);
    let ratios = table.values[8 * table.cols..].contains(&MatrixCell::Finite(1.0));
    let mut name = match fit.cmd.as_str() {
        _ if !style.title.is_empty() => style.title.to_string(),
        command if narrow => command[..1].to_uppercase() + &command[1..],
        _ if !ratios => "Coefficient".to_string(),
        "glm" => match (text("varfunct"), text("linkt")) {
            ("Bernoulli" | "Binomial", "Logit") => "Odds ratio".to_string(),
            ("Poisson" | "Neg. Binomial", "Log") => "IRR".to_string(),
            _ => "exp(b)".to_string(),
        },
        // The accelerated failure-time form of `streg` and `mestreg`.
        _ if text("frm2") == "time" => "Time ratio".to_string(),
        _ => cmdline_eform_title(cmdline).unwrap_or_else(|| {
            let known = RATIOS
                .iter()
                .find(|ratio| ratio.4.split(' ').any(|c| c == member));
            known.map_or("exp(b)", |ratio| ratio.1).to_string()
        }),
    };
    if observed {
        name = name.to_lowercase();
    }
    let error = if variance.is_empty() {
        "Std. err."
    } else {
        "std. err."
    };
    let gap = if name.eq_ignore_ascii_case("coefficient") {
        ""
    } else {
        " "
    };
    let name = name.chars().take(11).collect::<String>();
    let first = format!("{name:>width$}  {gap}{error}", width = 12 - gap.len());
    let limits = format!("[{}% conf. interval]", fmt_level(level));
    let statistic = &table.row_stripes[2].1;
    let titles = if narrow {
        format!("{first}{limits:>25}")
    } else {
        format!("{first}      {statistic}    P>|{statistic}|{limits:>25}")
    };
    let line = banner(narrow, variance, style.limits);
    line.into_iter().chain([titles]).collect()
}

/// The line above the titles: the kind of the variance around the standard errors, and that of the
/// `limits`.
fn banner(narrow: bool, variance: &str, limits: &str) -> Option<String> {
    let observed = is_bootstrap(variance);
    let above = match (limits, variance) {
        ("", "Bootstrap") => "Normal-based",
        (limits, _) => limits,
    };
    let at = match (narrow, above) {
        (true, "Normal-based") => 32,
        (true, _) => 35,
        _ => 48,
    };
    let mut line = String::new();
    let centre = 18usize.saturating_sub(variance.chars().count() / 2);
    let observed = if observed { "Observed" } else { "" };
    for (start, text) in [(3, observed), (centre, variance), (at, above)] {
        if !text.is_empty() {
            line += &" ".repeat(start.saturating_sub(line.chars().count()));
            line += text;
        }
    }
    Some(line).filter(|line| !line.is_empty())
}

fn is_bootstrap(variance: &str) -> bool {
    ["Bootstrap", "Bstrap *"].contains(&variance)
}

/// A part of a coefficient's name: `2` and `o` of `2o.g`, `c` and `L` of `cL.x`.
struct Part<'a> {
    level: Option<i64>,
    marks: &'a str,
    series: &'a str,
    variable: &'a str,
}

impl<'a> Part<'a> {
    fn of(text: &'a str) -> Self {
        // `var(e.y)` and the contrast `r1vs0.g` are names of their own.
        let whole = text.contains('(') || text.starts_with('r') && text.contains("vs");
        let split = text.rsplit_once('.').filter(|_| !whole);
        let (operator, variable) = split.unwrap_or(("", text));
        let marks = operator.trim_start_matches(|c: char| c.is_ascii_digit());
        let series = marks.trim_start_matches(|c: char| c.is_ascii_lowercase());
        Self {
            level: operator[..operator.len() - marks.len()].parse().ok(),
            marks: &marks[..marks.len() - series.len()],
            series,
            variable,
        }
    }

    fn is_base(&self) -> bool {
        self.marks.contains('b') && !self.marks.contains("bn")
    }

    fn is_omitted(&self) -> bool {
        self.marks.contains('o')
    }
}

/// How the rows of a term look.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Plain,
    /// A variable with a time-series operator.
    Series,
    Factor,
    /// A product with factor levels.
    Interaction,
    /// A product of continuous variables.
    Product,
}

struct Term<'a> {
    parts: Vec<Part<'a>>,
    kind: Kind,
    /// The variables of the name in the pieces that a line can end with: `g#`, `c.x`.
    pieces: Vec<String>,
}

impl<'a> Term<'a> {
    fn of(name: &'a str) -> Self {
        let marks: &[char] = if name.contains('(') { &[] } else { &['#', '@'] };
        let texts: Vec<&str> = name.split_inclusive(marks).collect();
        let parts = texts
            .iter()
            .map(|text| Part::of(text.trim_end_matches(['#', '@'])));
        let parts: Vec<Part> = parts.collect();
        let kind = match (&parts[..], parts.iter().any(|part| part.level.is_some())) {
            ([_], true) => Kind::Factor,
            ([part], false) if part.series.is_empty() => Kind::Plain,
            ([_], false) => Kind::Series,
            (_, true) => Kind::Interaction,
            (_, false) => Kind::Product,
        };
        let pieces = parts.iter().zip(&texts).map(|(part, text)| {
            let continuous = parts.len() > 1 && part.level.is_none();
            let operator = match (continuous, kind) {
                (true, _) => format!("c{}.", part.series),
                (_, Kind::Series) => String::new(),
                _ if part.series.is_empty() => String::new(),
                _ => format!("{}.", part.series),
            };
            let mark = &text[text.trim_end_matches(['#', '@']).len()..];
            format!("{operator}{}{mark}", part.variable)
        });
        let pieces = pieces.collect();
        Self {
            parts,
            kind,
            pieces,
        }
    }

    /// The parts without their levels.
    fn shape(&self) -> Vec<(bool, &'a str, &'a str)> {
        let shape = |part: &Part<'a>| (part.level.is_some(), part.series, part.variable);
        self.parts.iter().map(shape).collect()
    }

    fn levels(&self) -> impl Iterator<Item = (i64, &'a str)> + '_ {
        let parts = self.parts.iter();
        parts.filter_map(|part| Some((part.level?, part.variable)))
    }

    /// Whether the rows of both stand below one heading.
    fn is_like(&self, other: &Self) -> bool {
        let alone = |kind| matches!(kind, Kind::Plain | Kind::Series);
        self.pieces == other.pieces
            && (self.kind == other.kind || alone(self.kind) && alone(other.kind))
    }
}

/// A line of the first column, and what separates it from the bar.
pub(super) type Name = (String, &'static str);

/// How the rows are called.
struct Names<'a> {
    data: &'a StataDataset,
    variables: Vec<String>,
    /// The characters that the first column may have.
    widest: usize,
    /// The levels of each variable in the model.
    levels: BTreeMap<&'a str, BTreeSet<i64>>,
}

impl Names<'_> {
    fn short(&self, name: &str, width: usize) -> String {
        short_name(name, width, &self.variables)
    }

    fn label(&self, level: i64, variable: &str) -> Option<String> {
        let name = self.data.variable(variable)?.value_label_name.as_ref()?;
        let labels = self.data.value_labels().get(name)?;
        labels.get(&i32::try_from(level).ok()?).cloned()
    }

    fn has_labels(&self, variable: &str) -> bool {
        let name = self.data.variable(variable);
        let name = name.and_then(|column| column.value_label_name.as_ref());
        name.is_some_and(|name| self.data.value_labels().contains_key(name))
    }

    /// The variables of a term, on several lines if they need them.
    fn heading(&self, term: &Term) -> Vec<Name> {
        let limit = self.widest - 1;
        let mut lines: Vec<String> = Vec::new();
        let mut open = false;
        for piece in &term.pieces {
            let length = piece.chars().count();
            match lines.last_mut() {
                Some(line) if open && line.chars().count() + length <= limit => {
                    line.push_str(piece)
                }
                _ if length <= limit => {
                    lines.push(piece.clone());
                    open = true;
                }
                // The operator of a long name has a line of its own.
                _ => {
                    let name = piece.trim_end_matches(['#', '@']);
                    let (operator, variable) = name.rsplit_once('.').unwrap_or(("", name));
                    lines.extend((!operator.is_empty()).then(|| format!("{operator}.")));
                    lines.push(self.short(variable, limit) + &piece[name.len()..]);
                    open = false;
                }
            }
        }
        let end = |line: &String| if line.ends_with(['#', '@']) { "" } else { " " };
        let lines = lines.into_iter().map(|line| (line.clone(), end(&line)));
        lines.collect()
    }

    /// The levels of a term, on several lines if labels or large numbers need them.
    fn levels(&self, term: &Term) -> Vec<Name> {
        let room = self.widest - 2;
        let labels = term
            .levels()
            .map(|(level, variable)| self.label(level, variable));
        let labels: Vec<Option<String>> = labels.collect();
        let labelled = labels.iter().any(Option::is_some);
        let single = labels.len() == 1;
        let texts = term.levels().zip(labels).map(|((level, variable), label)| {
            let most = self.levels[variable].last().filter(|_| !single);
            let digits = most.map_or(0, |level| level.to_string().len());
            let text = label.unwrap_or_else(|| format!("{level:>digits$}"));
            let length = text.chars().count();
            match text.contains(' ') || length > 32 {
                _ if length <= room => text,
                true => text.chars().take(room - 2).chain("..".chars()).collect(),
                false => crate::commands::inspect::abbreviated_name(&text, room),
            }
        });
        let texts: Vec<String> = texts.collect();
        // The shares of a variable by groups: `women 1#low`.
        let shares = term.parts[0].level.is_some() && term.pieces[0].ends_with('@');
        let mut whole = texts[0].clone();
        for (i, text) in texts.iter().enumerate().skip(1) {
            whole += [" ", "#"][usize::from(labelled && !(shares && i == 1))];
            whole += text;
        }
        if whole.chars().count() <= room {
            return vec![(whole, "  ")];
        }
        if labelled {
            let last = texts.len() - 1;
            let end = |i| match i {
                _ if i == last => "  ",
                0 => " #",
                _ if shares => " @",
                _ => " #",
            };
            let texts = texts.into_iter().enumerate();
            return texts.map(|(i, text)| (text, end(i))).collect();
        }
        let mut lines: Vec<Name> = Vec::new();
        for text in texts {
            match lines.last_mut() {
                Some((line, _)) if line.chars().count() + 1 + text.len() <= room => {
                    *line += &format!(" {text}");
                }
                _ => lines.push((text, "  ")),
            }
        }
        lines
    }
}

pub(super) enum Line {
    Divider,
    /// The name of an equation, and what is behind the bar.
    Equation(String, &'static str),
    Row(Name, String),
}

/// What a run of rows belongs to.
#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Section {
    Equation(String),
    /// Parameters such as `/lnalpha` and `var(e.y)`.
    Parameters,
    /// The random effects of a group variable.
    Group(String),
    /// Functions of the parameters, such as `alpha`.
    Functions,
}

/// The section and the name of each column of `r(table)`, and whether a rule comes before it.
fn sections(command: &str, stripes: &[(String, String)]) -> Vec<(Section, String, bool)> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for (equation, _) in stripes {
        *counts.entry(equation).or_default() += 1;
    }
    let alone = |equation: &String| counts[equation.as_str()] == 1;
    let is_parameter = |equation: &String| {
        let known = ["lnsigma", "sigma", "lnalpha", "lndelta", "athrho", "cut"];
        let known = known.iter().any(|name| equation.starts_with(name));
        // A program's own `lnsigma:_cons` is an equation.
        let known = known && ["intreg", "xtologit", "xtreg", "zinb"].contains(&command);
        let known = known && stripes[0].0 != *equation;
        (known || ["gmm", "nl"].contains(&command)) && alone(equation)
    };
    let of = |(equation, name): &(String, String)| match equation.as_str() {
        "/" => match (name.strip_suffix("])"), name.split_once('[')) {
            // `cov(x[id],_cons[id])` is the covariance of `x` and `_cons` in `id`.
            (Some(_), Some((_, rest))) => {
                let group = rest.split_once(']').map_or("", |(group, _)| group);
                let name = name.replace(&format!("[{group}]"), "");
                (Section::Group(group.to_string()), name)
            }
            _ => (Section::Parameters, name.clone()),
        },
        name_of if name_of.starts_with("_diparm") => (Section::Functions, name.clone()),
        _ if name == "_cons" && is_parameter(equation) => (Section::Parameters, equation.clone()),
        _ => (Section::Equation(equation.clone()), name.clone()),
    };
    // Cutpoints and covariances have a part of their own.
    let part = |name: &str| ["cut", "cov("].map(|start| name.starts_with(start));
    let mut out: Vec<(Section, String, bool)> = Vec::new();
    for stripe in stripes {
        let (section, name) = of(stripe);
        let starts = out.last().is_none_or(|(before, last, _)| {
            let joined = command == "xtreg" && section == Section::Functions;
            let split = section != Section::Functions && !matches!(section, Section::Equation(_));
            *before != section && !joined || split && part(last) != part(&name)
        });
        out.push((section, name, starts));
    }
    out
}

/// The sections of `mi estimate`: the equations, and all parameters in one.
fn pooled_sections(stripes: &[(String, String)]) -> Vec<(Section, String, bool)> {
    let starts = |j: usize| j == 0 || stripes[j - 1].0 != stripes[j].0;
    let rows = stripes.iter().enumerate().map(|(j, (equation, name))| {
        let section = match equation.as_str() {
            "/" => Section::Parameters,
            _ => Section::Equation(equation.clone()),
        };
        (section, name.clone(), starts(j))
    });
    rows.collect()
}

/// The numbers of each column of `r(table)`.
fn cells(table: &StataMatrix, narrow: bool, percent: bool) -> Vec<String> {
    let number = if percent { "%9.2f" } else { "%9.0g" };
    let mut shown = vec![
        (0, number, 11),
        (1, number, 11),
        (2, "%8.2f", 9),
        (3, "%5.3f", 8),
        (4, number, 13),
        (5, number, 12),
    ];
    if narrow {
        shown.drain(2..4);
        shown[2].2 = 14;
    }
    let cells = (0..table.cols).map(|j| {
        let cells = shown.iter().map(|(row, format, width)| {
            let text = match table.values[row * table.cols + j] {
                MatrixCell::Finite(x) => show(x, format),
                MatrixCell::Missing(StataMissing::B) => String::new(),
                MatrixCell::Missing(_) => ".".to_string(),
            };
            format!("{text:>width$}")
        });
        cells.collect()
    });
    cells.collect()
}

/// A name of at most `width` characters. `var(long_name)` becomes `var(lon~me)`.
fn short_name(name: &str, width: usize, variables: &[String]) -> String {
    let short = |name, width| abbrev_row_label(name, width, true, variables);
    let inner = name.strip_suffix(')').and_then(|name| name.split_once('('));
    match inner.filter(|_| name.chars().count() > width) {
        Some((word, inner)) if word.len() + 2 < width => {
            format!("{word}({})", short(inner, width - word.len() - 2))
        }
        _ => short(name, width),
    }
}

/// A row of the second table of `mixed`.
pub(super) struct RandomEffect {
    /// The place of its equation among those of the random effects.
    pub(super) equation: usize,
    /// The group variable and the structure of its effects.
    pub(super) heading: String,
    pub(super) name: String,
    /// Its column in `r(table)`.
    pub(super) column: usize,
}

/// The second table of `mixed`.
pub(super) fn random_effects_lines(
    table: &StataMatrix,
    rows: &[RandomEffect],
    variance: &str,
    level: f64,
) -> Vec<String> {
    let cells = cells(table, true, false);
    let limits = format!("[{}% conf. interval]", fmt_level(level));
    let (rule, inner) = (
        "-".repeat(LINE),
        format!("{}+{}", "-".repeat(29), "-".repeat(48)),
    );
    let mut lines = vec![rule.clone()];
    lines.extend(banner(true, variance, "").map(|above| format!("{:29}|{above}", "")));
    let estimate = ["Estimate", "estimate"][usize::from(is_bootstrap(variance))];
    let error = ["std. err.", "Std. err."][usize::from(variance.is_empty())];
    lines.push(format!(
        "  Random-effects parameters  |   {estimate}   {error}{limits:>25}"
    ));
    let mut equation = None;
    for row in rows {
        if equation.replace(row.equation) != Some(row.equation) {
            lines.push(inner.clone());
            lines.extend((!row.heading.is_empty()).then(|| format!("{:<29}|", row.heading)));
        }
        let name = short_name(&row.name, 28, &[]);
        lines.push(format!("{name:>28} |{}", cells[row.column]));
    }
    lines.push(rule);
    lines
}

pub(super) struct Printed<'a> {
    pub(super) data: &'a StataDataset,
    pub(super) table: &'a StataMatrix,
    pub(super) command: &'a str,
    pub(super) depvar: &'a str,
    /// The titles above the numbers.
    pub(super) titles: Vec<String>,
    pub(super) percent: bool,
    /// How to write each estimate in an expression, in place of its error and limits.
    pub(super) legend: bool,
    /// `e(error)` of `ratio`.
    pub(super) errors: Option<&'a StataMatrix>,
    /// The offsets of the first two equations.
    pub(super) offsets: [&'a str; 2],
    pub(super) base_outcome: Option<f64>,
    /// The variance of each coefficient.
    pub(super) variances: Vec<f64>,
    /// The columns whose levels no row of the fit had. `mi estimate` does not know, and has the data
    /// in memory looked up.
    pub(super) empty: Option<Vec<bool>>,
    pub(super) bases: Bases,
}

impl Printed<'_> {
    fn is(&self, commands: &[&str]) -> bool {
        commands.contains(&self.command)
    }

    /// Whether no row has the levels of the term.
    fn is_empty(&self, term: &Term) -> bool {
        let columns = term
            .parts
            .iter()
            .filter(|part| part.level.is_some())
            .map(|part| {
                let plain = part.series.is_empty();
                let column = self.data.variable(part.variable).filter(|_| plain)?;
                Some((StataNum::from_f64(part.level? as f64), column.data()))
            });
        let columns: Option<Vec<_>> = columns.collect();
        let rows = self.data.n_obs();
        columns.is_some_and(|columns| {
            let held = |row: usize| {
                let mut columns = columns.iter();
                columns.all(|(level, data)| data.get_num(row) == Some(*level))
            };
            rows > 0 && !(0..rows).any(held)
        })
    }

    /// The table, with the lines `below` its rows.
    pub(super) fn lines(&self, below: Vec<Line>) -> Vec<String> {
        let narrow = self.is(&MEANS);
        let body = if narrow && !self.legend { 48 } else { 64 };
        let cells = cells(self.table, narrow, self.percent);
        let pooled = self.empty.is_none();
        let rows = match pooled {
            true => pooled_sections(&self.table.col_stripes),
            false => sections(self.command, &self.table.col_stripes),
        };
        let terms: Vec<Term> = rows.iter().map(|(_, name, _)| Term::of(name)).collect();
        let variables = self.data.variables().iter().map(|v| v.name.clone());
        let mut names = Names {
            data: self.data,
            variables: variables.collect(),
            widest: LINE - body,
            levels: BTreeMap::new(),
        };
        for (level, variable) in terms.iter().flat_map(Term::levels) {
            names.levels.entry(variable).or_default().insert(level);
        }
        let zero = |part: &Part| part.is_omitted() || part.is_base();
        let empty = terms.iter().enumerate().map(|(j, term)| {
            let known = self.empty.as_ref().map(|empty| empty[j]);
            term.parts.iter().any(zero) && known.unwrap_or_else(|| self.is_empty(term))
        });
        let empty: Vec<bool> = empty.collect();
        let known = terms.iter().zip(&rows);
        let known: BTreeSet<_> = known.map(|(term, own)| (&own.0, term.shape())).collect();
        // A cell with base levels, if a term without some or all of them is in the model. A cell
        // of bases only, unless no row has these levels.
        let is_base = |j: usize| {
            let (term, equation) = (&terms[j], &rows[j].0);
            let own = term.shape();
            let rest = own.iter().zip(&term.parts);
            let rest = rest.filter(|(_, part)| !part.is_base());
            let rest: Vec<_> = rest.map(|(own, _)| *own).collect();
            let covers = |(of, other): &(&Section, Vec<_>)| {
                let less = *of == equation && other.len() < own.len();
                less && within(other, &own) && within(&rest, other)
            };
            let some = rest.len() < own.len() && !empty[j];
            let bases = rest.is_empty() && !(own.len() > 1 && empty[j]);
            bases || some && known.iter().any(covers)
        };
        let hidden = |j: usize| {
            let shown = match self.bases {
                Bases::None => false,
                Bases::Factors => terms[j].parts.len() == 1,
                Bases::All => true,
            };
            !shown && is_base(j)
        };
        let ratios = |j: usize| self.table.values[8 * terms.len() + j] == MatrixCell::Finite(1.0);
        let shown = |j: usize| {
            let error = self.errors.and_then(|errors| errors.values.get(j));
            let missing = match error {
                _ if self.legend => {
                    let (of, name) = &self.table.col_stripes[j];
                    let colon = if of.is_empty() { "" } else { ":" };
                    return format!("{:.11}  _b[{of}{colon}{name}]", cells[j]);
                }
                Some(MatrixCell::Finite(1.0)) => "0  (no observations)",
                Some(MatrixCell::Finite(4.0)) => ".  (denominator estimate equals zero)",
                _ => "",
            };
            if !missing.is_empty() {
                return format!("{:10}{missing}", "");
            }
            let nothing = self.table.values[j] == MatrixCell::Finite(0.0)
                && self.variances.get(j) == Some(&0.0);
            let parts = &terms[j].parts;
            let without = parts.iter().any(Part::is_omitted) || parts.iter().all(Part::is_base);
            let note = match () {
                () if self.bases != Bases::None && !empty[j] && is_base(j) => "(base)",
                () if without => match empty[j] {
                    true => "(empty)",
                    false => "(omitted)",
                },
                () if nothing && narrow && (pooled || self.is(&["proportion"])) => {
                    "(no observations)"
                }
                () if nothing && narrow => "(omitted)",
                () if narrow
                    && !pooled
                    && !matches!(self.table.values[j], MatrixCell::Finite(_)) =>
                {
                    return format!("{:>11}  (sum of weights equals zero)", ".");
                }
                () => return cells[j].clone(),
            };
            let value = if ratios(j) { 1 } else { 0 };
            format!("{value:>11}  {note}")
        };

        let own = |row: &&(Section, String, bool)| matches!(row.0, Section::Equation(_));
        let mut equations: Vec<&Section> = rows.iter().filter(own).map(|row| &row.0).collect();
        equations.dedup();
        let offset = |name: &str| {
            let note = ["(offset)", "(exposure)"][usize::from(name.starts_with("ln("))];
            let label = (names.short(name, 12), " ");
            (!name.is_empty()).then(|| Line::Row(label, format!("{:>11}  {note}", 1)))
        };
        // Those of the first two equations.
        let mut offsets = self.offsets.into_iter().map(offset);
        let outcomes = self.is(&["mlogit", "mprobit"]);
        let mut lines = Vec::new();
        let (mut start, mut place) = (0, 0.0);
        while start < terms.len() {
            let section = &rows[start].0;
            let is_equation = matches!(section, Section::Equation(_));
            place += 1.0;
            if start == 0
                && !is_equation
                && let Some(row) = offsets.next().flatten()
            {
                lines.extend([Line::Divider, row]);
            }
            let rest = rows[start + 1..].iter();
            let end = start + 1 + rest.take_while(|row| !row.2 && row.0 == *section).count();
            // `ivprobit` shows only the correlations and standard deviations themselves.
            let raw = self.is(&["ivprobit"]) && !pooled && *section == Section::Parameters;
            lines.extend((rows[start].2 && !raw).then_some(Line::Divider));
            let base = (start..end).all(|j| terms[j].parts.iter().any(zero));
            // Other outcomes without estimates only have their name.
            let base = base && outcomes && self.base_outcome.is_none_or(|base| base == place);
            match section {
                Section::Equation(name) if equations.len() > 1 => {
                    let note = if base { "  (base outcome)" } else { "" };
                    lines.push(Line::Equation(name.clone(), note));
                }
                Section::Group(name) => lines.push(Line::Equation(name.clone(), "")),
                _ => {}
            }
            if !base && !raw {
                let slash = *section == Section::Parameters;
                rows_of(
                    &names,
                    &terms,
                    start..end,
                    slash,
                    &hidden,
                    &shown,
                    &mut lines,
                );
            }
            if is_equation {
                lines.extend(offsets.next().flatten());
            }
            start = end;
        }
        lines.extend(below);
        self.draw(&names, body, lines)
    }

    /// The table with its rules. The first column grows for long names and labels.
    fn draw(&self, names: &Names, body: usize, lines: Vec<Line>) -> Vec<String> {
        let widths = lines.iter().map(|line| match line {
            Line::Row((name, end), _) => {
                let goes_on = name.ends_with(['#', '@']) || end.ends_with(['#', '@']);
                name.chars().count() + end.len() + usize::from(goes_on)
            }
            Line::Equation(name, _) => name.chars().count() + 1,
            Line::Divider => 0,
        });
        let width = widths.max().unwrap_or(0).clamp(13, names.widest);
        let rule = "-".repeat(width + 1 + body);
        let titles = &self.titles;
        let mut out = vec![rule.clone()];
        for (i, title) in titles.iter().enumerate() {
            let depvar = self.depvar;
            let one = i + 1 == titles.len() && !self.is(&MEANS) && !depvar.contains(' ');
            let depvar = if one {
                names.short(depvar, width - 1)
            } else {
                String::new()
            };
            out.push(format!("{depvar:>0$} |{title}", width - 1));
        }
        out.extend(lines.into_iter().map(|line| match line {
            Line::Divider => format!("{}+{}", "-".repeat(width), "-".repeat(body)),
            Line::Equation(name, note) => {
                format!("{:<width$}|{note}", names.short(&name, width - 1))
            }
            Line::Row((name, end), numbers) => {
                format!("{name:>0$}{end}|{numbers}", width - end.len())
            }
        }));
        out.push(rule);
        out
    }
}

/// The rows of an equation.
fn rows_of(
    names: &Names,
    terms: &[Term],
    columns: std::ops::Range<usize>,
    slash: bool,
    hidden: &dyn Fn(usize) -> bool,
    shown: &dyn Fn(usize) -> String,
    lines: &mut Vec<Line>,
) {
    let blank = || Line::Row((String::new(), ""), String::new());
    let first = lines.len();
    // Whether a blank line follows before the next plain variable.
    let mut pending = false;
    let mut start = columns.start;
    while start < columns.end {
        let like = |j: &usize| terms[start].is_like(&terms[*j]);
        let end = (start..columns.end).take_while(like).count() + start;
        let rows: Vec<usize> = (start..end).filter(|j| !hidden(*j)).collect();
        let series = (start..end).any(|j| terms[j].kind == Kind::Series);
        let group = std::mem::replace(&mut start, end)..end;
        let term = &terms[rows.first().copied().unwrap_or(group.start)];
        // The only level of a factor without value labels needs no heading.
        let labelled = term
            .levels()
            .any(|(_, variable)| names.has_labels(variable));
        let small = term.levels().all(|(level, _)| level < 1000);
        let Some(&top) = rows.first() else {
            // A base alone has no row, but it separates its neighbours like a heading.
            let many = |(_, variable)| names.levels[variable].len() > 2;
            let heads = labelled || !small || term.levels().any(many);
            pending |= term.kind == Kind::Factor && heads && lines.len() > first;
            continue;
        };
        let kind = if series { Kind::Series } else { term.kind };
        // Whether other terms have more levels of the factor.
        let more = |(_, variable)| names.levels[variable].len() > group.len();
        let more = kind == Kind::Factor && term.levels().any(more);
        let few = rows.len() == 1 && group.len() <= 2 && !more;
        let alone = few && small && !labelled;
        if kind == Kind::Plain || kind == Kind::Factor && alone {
            for &j in &rows {
                if std::mem::take(&mut pending) {
                    lines.push(blank());
                }
                let part = &terms[j].parts[0];
                let level = part.level.map(|level| format!("{level}."));
                let name = level.unwrap_or_default() + &terms[j].pieces[0];
                let slash = slash && !name.starts_with('/') && !name.contains('(');
                let name = if slash { format!("/{name}") } else { name };
                let end = if name.ends_with(')') { "" } else { " " };
                let width = names.widest - end.len();
                lines.push(Line::Row((names.short(&name, width), end), shown(j)));
            }
            continue;
        }
        let leads = lines.len() == first;
        if !leads {
            lines.push(blank());
        }
        let mut push = |mut name: Vec<Name>, numbers: String| {
            let last = name.pop();
            lines.extend(name.into_iter().map(|name| Line::Row(name, String::new())));
            lines.extend(last.map(|name| Line::Row(name, numbers)));
        };
        if kind == Kind::Product {
            for &j in &rows {
                push(names.heading(term), shown(j));
            }
            pending = true;
            continue;
        }
        push(names.heading(term), String::new());
        for &j in &rows {
            let name = match terms[j].parts[0].series {
                _ if kind != Kind::Series => names.levels(&terms[j]),
                "" => vec![("--.".to_string(), " ")],
                operator if operator.len() == 1 => vec![(format!("{operator}1."), " ")],
                operator => vec![(format!("{operator}."), " ")],
            };
            push(name, shown(j));
        }
        pending = match kind {
            Kind::Series => rows.last().is_some_and(|j| terms[*j].kind == Kind::Series),
            Kind::Factor => {
                let hides_last = group.end - 1 > top && !(leads && rows.len() == 1);
                more || hides_last || !(labelled && small)
            }
            _ => true,
        };
    }
}

/// Whether `b` has all parts of `a`, repeated ones as often.
fn within<T: PartialEq>(a: &[T], b: &[T]) -> bool {
    let count = |of: &[T], x: &T| of.iter().filter(|other| *other == x).count();
    a.iter().all(|x| count(a, x) <= count(b, x))
}
