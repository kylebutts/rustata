//! `pwcompare`: pairwise comparisons of margins that are weighted sums of `e(b)`, by the rules of
//! black-box StataNow/SE 19.5. The margin of `2.g` has weight 1 for `2.g` and `_cons`, and averages the
//! levels of other factors. Columns with a continuous variable count only in a term that names it.

use super::*;
use crate::commands::extract_if_in;
use crate::dataset::ColumnData;
use crate::dataset::ts_ops::{canonical_term, parse_ts_varname};
use crate::estimation::ml_common::{matmul, transpose};
use crate::estimation::multiple_comparisons::{self, LargestDifference};
use crate::session::ReturnStore;
use MatrixCell::Finite;

const TITLE: &str = "Pairwise comparisons of marginal linear predictions";
type Stripe = (String, String);

/// A column of `e(b)`: levels of factors, and continuous variables.
#[derive(Clone, Default, PartialEq)]
struct Column {
    levels: Vec<(String, i64)>,
    continuous: Vec<String>,
}

impl Column {
    fn read(name: &str) -> Self {
        let mut out = Self::default();
        for part in name.split(['#', '|']) {
            let var = stripe_variable(part);
            let level = stripe_level(part).trim_end_matches(|c: char| !c.is_ascii_digit());
            match level.parse() {
                Ok(level) => out.levels.push((var.to_string(), level)),
                Err(_) if var == "_cons" => {}
                Err(_) => {
                    let used = var.strip_prefix("co").map(|rest| format!("c{rest}"));
                    let slope = slope(used.as_deref().unwrap_or(var));
                    out.continuous.push(slope.unwrap_or(var.to_string()));
                }
            }
        }
        out.continuous.sort();
        out
    }
}

/// `x` of `c.x`, `L.x` of `cL.x` and `c.L1.x`, and nothing for a factor.
fn slope(part: &str) -> Option<String> {
    let name = part.strip_prefix('c')?;
    let is_slope = name.starts_with('.') || parse_ts_varname(name).is_some();
    is_slope.then(|| canonical_term(name.trim_start_matches('.')))
}

/// A term of the marginlist, with the levels of each of its margins.
struct Term {
    factors: Vec<String>,
    continuous: Vec<String>,
    margins: BTreeSet<Vec<i64>>,
}

#[derive(Default)]
struct Options {
    shared: MarginsOptions,
    /// `mcompare(tukey)`; `shared` then has Sidak's method, whose tables look the same.
    tukey: bool,
    eform: Option<String>,
    equation: Option<String>,
    observed: bool,
}

/// Options of `margins` that mean the same here. The capitals are the shortest abbreviations.
const SHARED: &str = "CFORMAT PFORMAT SFORMAT FVWRAP VSQUISH NOLSTRETCH NOFVLABel POST \
                      NOESTIMCHECK DF NOCI BASElevels ALLBASElevels ASBALanced ASOBServed";

fn refuse(option: &str) -> SessionError {
    SessionError::runtime(198, format!("option {option} not allowed"))
}

fn unsupported(what: &str) -> SessionError {
    SessionError::not_implemented(format!("pwcompare{what}"))
}

/// The column title of `or`, `irr` and `rrr`, which few estimators allow.
fn ratio_title(option: &str, e: &ReturnStore) -> Option<&'static str> {
    let ratios = [
        (
            "or",
            "Odds ratio",
            "logit logistic clogit xtlogit melogit ologit",
        ),
        ("irr", "IRR", "poisson nbreg zip mepoisson"),
        ("rrr", "RRR", "mlogit"),
    ];
    let (_, title, fits) = ratios.into_iter().find(|ratio| ratio.0 == option)?;
    let is_fit = |part| fits.split(' ').any(|cmd| e.get_macro(part) == Some(cmd));
    (is_fit("cmd") || is_fit("cmd2")).then_some(title)
}

fn read_options(raw: &str, e: &ReturnStore) -> Result<Options, SessionError> {
    let mut out = Options::default();
    let (mut switches, mut shared) = (String::new(), String::new());
    for option in parse_options(raw)? {
        let name = option.raw_name.as_str();
        let blank = [' ', '\t'];
        let arg = option.arg.as_deref().map(|arg| arg.trim_matches(blank));
        let is = |full: &str, min: usize| abbreviates(name, full, min);
        let text = arg.map_or(name.to_string(), |arg| format!("{name}({arg})"));
        let refused = ["atequations", "coeflegend", "emptycells", "fvwrapon"];
        let methods = ["noadjust", "bonferroni", "sidak", "scheffe", "tukey"];
        let is_method = arg.is_none() && methods.iter().any(|full| is(full, 3));
        let inside = |open: &str, close: &str| arg?.strip_prefix(open)?.strip_suffix(close);
        let title = inside("`\"", "\"'").or_else(|| inside("\"", "\"")).or(arg);
        let title = title.map_or("exp(b)", |title| title.trim_matches(blank));
        let eform = is("eform", 2).then_some(title);
        // Tabs and no-break spaces are blank in some places of Stata and text in others
        let is_odd = title.is_empty() && raw.contains(|c: char| c.is_whitespace() && c != ' ');
        let is_unclear = eform.is_some() && (title.contains('"') || is_odd);
        if is_unclear || refused.iter().any(|full| is(full, 5)) {
            return Err(unsupported(&format!(", {text}")));
        } else if eform == Some("") {
            continue; // Black-box StataNow/SE 19.5: without a title it does nothing.
        } else if let Some(title) = eform.or(ratio_title(name, e).filter(|_| arg.is_none())) {
            if out.eform.replace(title.to_string()).is_some() {
                return Err(refuse(name));
            }
        } else if let Some(eq) = arg.filter(|_| is("equation", 2)) {
            let eq = Some(eq).filter(|eq| !eq.is_empty()).unwrap_or("#1");
            if out.equation.replace(eq.to_string()).is_some() {
                return Err(refuse(name));
            }
        } else if is_method || is("mcompare", 5) && arg.is_some() {
            let method = arg.unwrap_or(name).to_lowercase();
            let first = method.split_whitespace().next().unwrap_or_default();
            let others = ["snk", "duncan", "dunnett"];
            if others.iter().any(|full| abbreviates(first, full, 3)) {
                return Err(unsupported(&format!(", mcompare({first})")));
            }
            out.tukey = abbreviates(first, "tukey", 3);
            if out.tukey && method != first && !method.ends_with(" noadjustall") {
                return Err(refuse(&text));
            }
            let method = if out.tukey { "sidak" } else { &method };
            shared += &format!(" mcompare({method})");
        } else if let Some(full) = SHARED.split(' ').find(|full| {
            let least = full.trim_end_matches(char::is_lowercase).len();
            is(&full.to_lowercase(), least)
        }) {
            let full = full.to_lowercase();
            out.observed |= full == "asobserved";
            shared += &format!(" {full}{}", &text[name.len()..]);
        } else if crate::estimation::result::is_level_option(name) {
            shared += &format!(" {text}");
        } else if arg.is_some() {
            return Err(refuse(&text));
        } else if !is("nopvalues", 4) {
            // Stata reads `nopvalues`, but shows the same tables.
            switches += &format!(" {name}");
        }
    }
    let given = format!("pwcompare({switches}){shared}").replacen("()", "", 1);
    out.shared = parse_margins_options(&given)?;
    let shared = &out.shared;
    if shared.asbalanced && out.observed
        || shared.given.contains("noci") && shared.pwcompare_effects[1]
    {
        return Err(refuse("asobserved or cieffects"));
    }
    if out.shared.df == DfOption::ForceNormal {
        return Err(SessionError::runtime(127, "df() must be a number"));
    }
    Ok(out)
}

/// The terms of the marginlist. Those with the same variables are one term, in the order of the first.
fn read_terms(
    session: &StataSession,
    list: &str,
    levels_of: &BTreeMap<String, BTreeSet<i64>>,
    columns: &[(String, Column)],
) -> Result<Vec<Term>, SessionError> {
    let factors: Vec<String> = levels_of.keys().cloned().collect();
    let unknown = |name: &str| SessionError::runtime(111, format!("{name} is not in the model"));
    let resolve = |name: &str| -> Result<String, SessionError> {
        let name = resolve_unique_prefix(name, &factors)?;
        let known = levels_of.contains_key(name).then(|| name.to_string());
        known.ok_or_else(|| unknown(name))
    };
    let names = |pattern: &str| names_in_data(session.dataset(), pattern);
    let mut terms: Vec<Term> = Vec::new();
    for (token, _) in expand_marginlist(list, &names)? {
        let invalid = || SessionError::runtime(198, format!("{token}: invalid term"));
        let (parts, doubled) = split_interaction(&token)?;
        let mut continuous: Vec<String> = parts.iter().filter_map(|part| slope(part)).collect();
        let parts: Vec<String> = parts.into_iter().filter(|p| slope(p).is_none()).collect();
        if parts.is_empty()
            || token.contains('|')
            || parts.iter().any(|part| part.starts_with("o."))
            || !continuous.is_empty() && doubled.contains(&true)
        {
            return Err(invalid());
        }
        continuous.sort();
        let is_known = |var: &String| columns.iter().any(|(_, c)| c.continuous.contains(var));
        if let Some(var) = continuous.iter().find(|var| !is_known(var)) {
            return Err(unknown(var));
        }
        let joined = parts.join("#");
        let factors = if continuous.is_empty() {
            &token
        } else {
            &joined
        };
        for atoms in parse_marginlist_token_specs(factors, resolve)? {
            if atoms.iter().any(|a| a.contrast.is_some() || a.has_bn) {
                return Err(invalid());
            }
            let mut margins = BTreeSet::from([Vec::new()]);
            for atom in &atoms {
                let known = &levels_of[&atom.raw_var];
                let all = || known.iter().copied().collect();
                let asked: Vec<i64> = atom.explicit_levels.clone().unwrap_or_else(all);
                if let Some(level) = asked.iter().find(|level| !known.contains(level)) {
                    return Err(unknown(&format!("{level}.{}", atom.raw_var)));
                }
                let crossed = margins.iter().flat_map(|margin: &Vec<i64>| {
                    asked.iter().map(|level| [&margin[..], &[*level]].concat())
                });
                margins = crossed.collect();
            }
            let factors: Vec<String> = atoms.into_iter().map(|a| a.raw_var).collect();
            let order_in = |term: &Term| -> Option<Vec<usize>> {
                let place = |factor| factors.iter().position(|f| f == factor);
                let is_like = term.continuous == continuous && term.factors.len() == factors.len();
                is_like.then(|| term.factors.iter().map(place).collect())?
            };
            let same = terms.iter_mut().find_map(|t| Some((order_in(t)?, t)));
            match same {
                Some((order, term)) => {
                    let moved = |margin: &Vec<i64>| order.iter().map(|&at| margin[at]).collect();
                    term.margins.extend(margins.iter().map(moved));
                }
                None => terms.push(Term {
                    factors,
                    continuous: continuous.clone(),
                    margins,
                }),
            }
        }
    }
    if terms.iter().any(|term| term.margins.len() < 2) {
        return Err(SessionError::runtime(322, "one level has no comparisons"));
    }
    Ok(terms)
}

/// The number, or the weight, of the observations that have all of `levels`. Black-box StataNow/SE 19.5:
/// those of the fit count, also after the data have changed.
fn count_rows(
    session: &StataSession,
    model: &EstimationResult,
    levels: &[(String, i64)],
    weighted: bool,
) -> Option<f64> {
    let fitted = model.design.alias_snapshot.as_deref();
    let column = |(var, _): &(String, i64)| match fitted {
        Some(fitted) => {
            let mut columns = fitted.columns.iter();
            columns.find(|c| c.0 == *var).map(|c| &*c.1)
        }
        None => session.dataset().variable(var).map(|v| v.data()),
    };
    let columns: Vec<&ColumnData> = levels.iter().map(column).collect::<Option<_>>()?;
    let is_at = |row: usize| {
        let mut pairs = columns.iter().zip(levels);
        pairs.all(|(data, (_, level))| data.get_num(row) == Some(StataNum::Finite(*level as f64)))
    };
    let sample = fitted.map_or(&model.esample, |fitted| &*fitted.esample);
    let weights = fitted.and_then(|fitted| fitted.weights.as_ref().filter(|_| weighted));
    let rows = (0..sample.len()).filter(|&row| sample[row] && is_at(row));
    Some(rows.map(|row| weights.map_or(1.0, |w| w[row])).sum())
}

/// Says whether weights of `e(b)`, followed by one of an implied constant, are those of a function
/// that is not estimable.
type Check = Box<dyn Fn(&[f64]) -> bool>;

fn estimability(
    session: &StataSession,
    model: &EstimationResult,
    e: &ReturnStore,
    eq: &str,
    columns: &[(String, Column)],
) -> Result<Check, SessionError> {
    let own: Vec<usize> = (0..columns.len()).filter(|j| columns[*j].0 == eq).collect();
    let mut design = model.design.clone();
    // The base outcome of `mlogit` has nothing but omitted terms. Those of the others count.
    let mut fitted = design.columns.iter().filter(|c| !c.is_omitted);
    let fitted = match fitted.clone().any(|c| c.stripe.0 == eq) {
        true => eq.to_string(),
        false => fitted.next().map_or(String::new(), |c| c.stripe.0.clone()),
    };
    let is_own = |c: &FittedColumnSpec| c.stripe.0 == fitted;
    if design.columns.iter().any(is_own) && !design.columns.iter().all(is_own) {
        design.columns.retain(is_own);
        design.aliases = None;
    }
    let place = |c: &FittedColumnSpec| {
        let column = Column::read(&c.stripe.1);
        own.iter().copied().find(|&j| columns[j].1 == column)
    };
    let places: Option<Vec<usize>> = design.columns.iter().map(place).collect();
    let mut places = places.filter(|places| places.len() == own.len());
    // Groups or cutpoints take the place of the constant.
    let implied = matches!(e.get_macro("cmd"), Some("clogit" | "cox" | "stcox_fr"))
        || e.get_macro("model") == Some("fe")
        || (model.stripes.iter()).any(|(eq, name)| eq == "/" && name == "cut1");
    let has_constant = own.iter().any(|&j| columns[j].1 == Column::default());
    if let Some(places) = places.as_mut().filter(|_| implied && !has_constant) {
        places.push(columns.len());
        design.columns.push(FittedColumnSpec {
            stripe: (String::new(), "_cons".to_string()),
            components: vec![FittedComponent::Constant],
            is_base: false,
            is_empty: false,
            is_duplicate: false,
            is_omitted: false,
            drops_predicted_obs: false,
            perfect_pred_kept_value: 0.0,
        });
        design.include_constant = true;
        design.aliases = None;
    }
    let clusters = e.get_macro("clustvar");
    let absorbed = absorbed_variable(|name| e.get_macro(name))
        .filter(|panel| clusters.is_none_or(|c| c.is_empty() || c == *panel));
    let aliases = places.as_ref().and_then(|_| {
        let within = absorbed.and_then(|panel| absorbed_aliases(&design, panel));
        within.or_else(|| design.resolve_aliases(session.dataset(), &model.esample))
    });
    if let Some((aliases, places)) = aliases.zip(places) {
        return Ok(Box::new(move |weights| {
            let z: Vec<f64> = places.iter().map(|&j| weights[j]).collect();
            aliases.reldif(&z) > DEFAULT_ESTIMTOLERANCE
        }));
    }
    let is_lost = |&j: &usize| {
        let name = &model.stripes[j].1;
        is_marked_omitted(name) && !name.split('#').any(is_base_stripe)
    };
    if own.iter().any(is_lost) {
        return Err(unsupported(" with omitted terms after this model"));
    }
    Ok(Box::new(|_| false))
}

/// Adjust the comparisons of terms with `sizes` margins by Tukey's method.
fn adjust_tukey(table: &mut StataMatrix, sizes: &[usize], level: f64, all: &LargestDifference) {
    let pairs = multiple_comparisons::Compared::Pairs;
    let (n, mut start) = (table.cols, 0);
    for &size in sizes {
        let crit = all.critical_value(pairs(size), level / 100.0);
        let columns = start..start + size * (size - 1) / 2;
        start = columns.end;
        table.values[7 * n..][columns.clone()].fill(Finite(crit));
        let tested = columns.filter_map(|j| {
            let found = [0, 1, 2].map(|row| table.values[row * n + j]);
            let [Finite(b), Finite(se), Finite(t)] = found else {
                return None;
            };
            Some((j, b, se, t.abs()))
        });
        let tested: Vec<_> = tested.collect();
        let asked: Vec<_> = tested.iter().map(|(.., t)| (pairs(size), *t)).collect();
        for ((j, b, se, _), share) in tested.into_iter().zip(all.probabilities(&asked)) {
            for (row, value) in [(3, 1.0 - share), (4, b - crit * se), (5, b + crit * se)] {
                table.values[row * n + j] = Finite(value);
            }
        }
    }
}

fn exponentiate(table: &mut StataMatrix) {
    let n = table.cols;
    for j in 0..n {
        for row in [1, 4, 5, 0] {
            if let (Finite(b), Finite(x)) = (table.values[j], &mut table.values[row * n + j]) {
                *x = if row == 1 { *x * b.exp() } else { x.exp() };
            }
        }
        table.values[8 * n + j] = Finite(1.0);
    }
}

/// The comparisons within each term, in the order of `r(b_vs)`.
fn pairs_of(sizes: &[usize]) -> Vec<(usize, usize)> {
    let (mut out, mut start) = (Vec::new(), 0);
    for size in sizes {
        let end = start + size;
        out.extend((start..end).flat_map(|a| (a + 1..end).map(move |b| (b, a))));
        start = end;
    }
    out
}

/// Put a `bn` on the first pair of levels of each variable that has other pairs too.
fn mark_first_pairs(names: &mut [Stripe]) {
    let split = |part: &str| {
        let rest = part.trim_start_matches(|c: char| c.is_ascii_digit() || "vs".contains(c));
        let levels = part[..part.len() - rest.len()].to_string();
        (levels, rest.strip_prefix("bn").unwrap_or(rest).to_string())
    };
    let mut first: HashMap<String, (String, bool)> = HashMap::new();
    for (levels, rest) in names.iter().flat_map(|name| name.1.split('#').map(split)) {
        let known = first.entry(rest).or_insert((levels.clone(), false));
        known.1 |= known.0 != levels;
    }
    for name in names {
        let parts = name.1.split('#').map(split).map(|(levels, rest)| {
            let is_marked = first[&rest] == (levels.clone(), true);
            format!("{levels}{}{rest}", if is_marked { "bn" } else { "" })
        });
        name.1 = parts.collect::<Vec<String>>().join("#");
    }
}

/// Margins, and which of their comparisons can be estimated.
struct Compared {
    stripes: Vec<Stripe>,
    /// The number of margins of each term.
    sizes: Vec<usize>,
    /// Also of margins that are not estimable: their comparisons can be.
    b: Vec<f64>,
    v: Vec<f64>,
    failed: Vec<bool>,
    failed_pairs: BTreeSet<(usize, usize)>,
    /// Whether the margins are named by equation. Comparisons always are.
    by_equation: bool,
}

impl Compared {
    fn tables(
        &self,
        options: &Options,
        df_r: Option<f64>,
        level: f64,
        c_level: f64,
        threads: usize,
    ) -> Result<RunTables, SessionError> {
        let opts = &options.shared;
        let Self { stripes, b, v, .. } = self;
        let levels = TableLevels::new(opts, false, true, false, level, c_level);
        let term_of = self.sizes.iter().enumerate();
        let term_of = term_of.flat_map(|(term, size)| vec![term; *size]);
        let keys = stripes.iter().zip(term_of);
        let keys = keys.map(|((eq, _), term)| (eq.clone(), term, None, 0));
        let mut lone = vec![true; b.len()];
        for pair in pairs_of(&self.sizes) {
            if !self.failed_pairs.contains(&pair) {
                (lone[pair.0], lone[pair.1]) = (false, false);
            }
        }
        let is_lost = |(failed, lone): (&bool, &bool)| *failed && !lone;
        if opts.mcompare == Some(McompareMethod::Scheffe)
            && self.failed.iter().zip(&lone).any(is_lost)
        {
            return Err(unsupported(", mcompare(scheffe) of inestimable margins"));
        }
        let use_t = df_r.is_some();
        let margins = Margins {
            grid: None,
            stripes,
            est: b,
            v,
            nonestimable: &lone,
            use_t,
            df_r,
        };
        let mut tables = run_tables(&margins, keys.collect(), opts, true, &levels, false)?;
        let mut names = stripes.clone();
        if !self.by_equation {
            names.iter_mut().for_each(|name| name.0.clear());
        }
        for (table, level) in [
            (&mut tables.table, levels.table),
            (&mut tables.shown, levels.shown),
        ] {
            *table = results_table_stripes(&names, b, v, use_t, df_r, level, false);
            mark_table(table, b, v, &self.failed, false);
        }
        let pairs = tables.pairs.as_mut().expect("comparisons were asked for");
        mark_first_pairs(&mut pairs.b_vs.col_stripes);
        let names = &pairs.b_vs.col_stripes;
        pairs.v_vs.row_stripes.clone_from(names);
        pairs.v_vs.col_stripes.clone_from(names);
        pairs.table_vs.col_stripes.clone_from(names);
        let n = pairs.pairs.len();
        // Black-box StataNow/SE 19.5: with no critical value there are no p-values, and nothing differs.
        let least = if options.tukey {
            2.0
        } else {
            f64::MIN_POSITIVE
        };
        let has_none = df_r.is_some_and(|df| df < least);
        if has_none {
            pairs.table_vs.values[3 * n..4 * n].fill(Finite(1.0));
        }
        for j in (0..n).filter(|j| self.failed_pairs.contains(&pairs.pairs[*j])) {
            pairs.b_vs.values[j] = Finite(0.0);
            pairs.error_vs.values[j] = Finite(ESTIMABILITY_ERROR);
            for k in 0..n {
                pairs.v_vs.values[j * n + k] = Finite(0.0);
                pairs.v_vs.values[k * n + j] = Finite(0.0);
            }
            for row in 0..6 {
                pairs.table_vs.values[row * n + j] = MatrixCell::Missing(StataMissing::Dot);
            }
        }
        if options.tukey {
            if let Some(df) = df_r.filter(|_| !has_none) {
                let all = LargestDifference::new(df, threads);
                adjust_tukey(&mut pairs.table_vs, &self.sizes, levels.pairs, &all);
            }
            for text in tables.macros.values_mut() {
                *text = text.replace("Sidak", "Tukey").replace("sidak", "tukey");
            }
        }
        tables.groups = tables.group_letters(levels.groups);
        let table = &mut tables.pairs.as_mut().expect("comparisons").table_vs;
        for row in [3, 4, 5, 7].into_iter().filter(|_| has_none) {
            table.values[row * n..(row + 1) * n].fill(MatrixCell::Missing(StataMissing::Dot));
        }
        let shows_margins = opts.pwcompare_margins.contains(&true);
        if options.eform.is_some() && (opts.pwcompare_effects.contains(&true) || !shows_margins) {
            exponentiate(table);
        }
        Ok(tables)
    }
}

/// Leave `r` and the tables in `r()`, and print them.
fn show(
    session: &mut StataSession,
    options: &Options,
    tables: &RunTables,
    level: f64,
    mut r: ReturnStore,
) {
    r.set_scalar("level", StataScalar::from_f64(level));
    r.set_scalar("k_eform", StataScalar::from_f64(1.0));
    r.set_macro("citype", "normal");
    r.set_macro("isloco", "0");
    if options.shared.given.contains("nofvlabel") {
        r.set_macro("nofvlabel", "nofvlabel");
    }
    r.macros.extend(tables.macros.clone());
    if !options.shared.mcompare_adjustall {
        tables.store_groups(&mut r);
    }
    r.set_matrix("table", tables.table.clone());
    let pairs = tables.pairs.as_ref().expect("comparisons were asked for");
    r.set_matrix("table_vs", pairs.table_vs.clone());
    *session.r_returns_mut() = r;
    if !session.output_enabled() {
        return;
    }
    let results = session.r_returns();
    let method = results.get_macro("margin_method").unwrap_or_default();
    let mut lines = vec![String::new(), TITLE.to_string(), String::new()];
    if results.get_macro("est_cmd") == Some("qreg") {
        let warning = "warning: cannot perform check for estimable functions.";
        lines.insert(0, warning.to_string());
    }
    let df = results.get_scalar("df_r").and_then(scalar_f64);
    if let Some(df) = df.filter(|_| results.get_macro("prefix") == Some("svy")) {
        let df = format!("Design df = {df}");
        lines.extend([format!("{df:>78}"), String::new()]);
    }
    lines.push(format!("Margins: {method}"));
    let printer = MarginsPrinter {
        session,
        opts: &options.shared,
        results,
        tables,
        level,
    };
    let mut printed = printer.all_tables();
    for table in &mut printed {
        let mut names = vec![("std. err.", "Std. err.".to_string())];
        if options.tukey {
            names.extend([("Sidak", "Tukey".into()), ("sidak", "tukey".into())]);
        }
        if let Some(title) = options.eform.as_ref().filter(|_| table.name == "PT_vs") {
            names.push(("   Contrast", format!("{title:>11}")));
            table.titles[1][0].0.clone_from(title);
        }
        for (old, new) in names {
            let titles = table.titles.iter_mut().flatten().map(|title| &mut title.0);
            for text in table.lines.iter_mut().chain(titles) {
                *text = text.replace(old, &new);
            }
        }
        lines.push(String::new());
        lines.extend(table.lines.iter().cloned());
    }
    (lines.iter()).for_each(|line| session.write_output_line(line));
    (printed.iter()).for_each(|table| table.store(session.r_returns_mut()));
}

/// The margins of `list`, the weights of the coefficients in each, and whether the margins of every
/// term have the same number of observations.
fn compute(
    session: &StataSession,
    model: &EstimationResult,
    e: &ReturnStore,
    options: &Options,
    list: &str,
) -> Result<(Compared, Vec<Vec<f64>>, bool), SessionError> {
    let read = |(eq, name): &Stripe| (eq.clone(), Column::read(name));
    let columns: Vec<(String, Column)> = model.stripes.iter().map(read).collect();
    let mut equations: Vec<&str> = columns.iter().map(|(eq, _)| eq.as_str()).collect();
    equations.dedup();
    let by_equation = equations.len() > 1;
    let asked = options.equation.as_deref().unwrap_or("#1");
    let place = match asked.strip_prefix('#').map(str::parse::<usize>) {
        Some(nth) => nth.ok().and_then(|nth| nth.checked_sub(1)),
        None => equations.iter().position(|eq| *eq == asked),
    };
    let missing = || SessionError::runtime(303, format!("equation {asked} not found"));
    let eq = place.and_then(|place| equations.get(place));
    let eq = *eq.ok_or_else(missing)?;
    if eq == "/" {
        return Err(unsupported(" of an equation without a name"));
    }
    let mut levels_of: BTreeMap<String, BTreeSet<i64>> = BTreeMap::new();
    for (var, level) in columns.iter().flat_map(|(_, column)| &column.levels) {
        levels_of.entry(var.clone()).or_default().insert(*level);
    }
    let terms = read_terms(session, list, &levels_of, &columns)?;
    let none = || unsupported(", asobserved of this model");
    let is_known = model.design.alias_snapshot.as_ref().is_some_and(|fitted| {
        // Black-box StataNow/SE 19.5: `ivregress` counts observations without their weights.
        let plain = model.cmd == "ivregress";
        plain || fitted.weights.is_some() || e.get_macro("wtype").is_none_or(str::is_empty)
    });
    if options.observed && !is_known {
        return Err(none());
    }
    // The part of a margin that is at `others`, levels of factors that its term does not name.
    // Black-box StataNow/SE 19.5: these count the observations of a cell, but divide by all weights.
    let is_odd = matches!(model.cmd.as_str(), "regress" | "areg" | "xtreg");
    let used = count_rows(session, model, &[], true).unwrap_or_default();
    let share = |others: &[(String, i64)], is_cell: bool| {
        if options.observed && (is_cell || !others.is_empty()) {
            let count = count_rows(session, model, others, !is_cell).ok_or_else(none)?;
            return Ok(count / used);
        }
        let level = |(var, _): &(String, i64)| 1.0 / levels_of[var].len() as f64;
        Ok::<f64, SessionError>(others.iter().map(level).product())
    };
    let p = columns.len();
    let mut shares: HashMap<(Vec<(String, i64)>, bool), f64> = HashMap::new();
    let (mut stripes, mut sizes, mut weights) = (Vec::new(), Vec::new(), Vec::new());
    let (mut failed, mut failed_pairs) = (Vec::new(), BTreeSet::new());
    let mut is_balanced = true;
    let fails = match options.shared.noestimcheck || model.cmd == "qreg" {
        true => Box::new(|_: &[f64]| false) as Check,
        false => estimability(session, model, e, eq, &columns)?,
    };
    for term in &terms {
        let start = weights.len();
        let mut counts = BTreeSet::new();
        for levels in &term.margins {
            let at = term.factors.iter().cloned().zip(levels.iter().copied());
            let at: Vec<(String, i64)> = at.collect();
            // Black-box StataNow/SE 19.5: an implied constant counts for slopes too.
            let mut margin = vec![0.0; p + 1];
            margin[p] = 1.0;
            for (weight, (column_eq, column)) in margin.iter_mut().zip(&columns) {
                let of_term = |level: &(String, i64)| term.factors.contains(&level.0);
                let (own, others): (Vec<_>, Vec<_>) =
                    column.levels.iter().cloned().partition(of_term);
                let is_in = column_eq == eq && column.continuous == term.continuous;
                if is_in && own.iter().all(|level| at.contains(level)) {
                    let is_cell = column.levels.len() + column.continuous.len() > 1;
                    let key = (others, is_odd && is_cell);
                    let known = shares.get(&key).copied();
                    *weight = known.map_or_else(|| share(&key.0, key.1), Ok)?;
                    shares.insert(key, *weight);
                }
            }
            let count = count_rows(session, model, &at, true);
            counts.insert(count.map(|count| (count / used * 1e9).round() as i64));
            failed.push(fails(&margin));
            weights.push(margin);
            let factors = at.iter().enumerate().map(|(place, (var, level))| {
                let levels = || term.margins.iter().map(|levels| levels[place]);
                let is_first = levels().min() < levels().max() && levels().min() == Some(*level);
                let mark = if is_first { "bn" } else { "" };
                format_factor_stripe_part(&format!("{level}{mark}"), var)
            });
            let slopes = term.continuous.iter();
            let slopes = slopes.map(|x| format!("c{}{x}", if x.contains('.') { "" } else { "." }));
            let name: Vec<String> = factors.chain(slopes).collect();
            stripes.push((eq.to_string(), name.join("#")));
        }
        is_balanced &= counts.len() == 1;
        sizes.push(term.margins.len());
        for (b, a) in pairs_of(&[term.margins.len()]) {
            let (b, a) = (start + b, start + a);
            let difference = weights[b].iter().zip(&weights[a]).map(|(x, y)| x - y);
            if fails(&difference.collect::<Vec<f64>>()) {
                failed_pairs.insert((b, a));
            }
        }
    }
    weights.iter_mut().for_each(|row| row.truncate(p));
    let m = weights.len();
    let turned = transpose(&weights.concat(), m, p);
    let v = matmul(&weights.concat(), &model.v, m, p, p);
    let found = Compared {
        stripes,
        sizes,
        b: weights.iter().map(|row| dot(row, &model.b)).collect(),
        v: matmul(&v, &turned, m, p, m),
        failed,
        failed_pairs,
        by_equation,
    };
    Ok((found, weights, is_balanced))
}

pub(crate) fn exec_pwcompare(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    *session.r_returns_mut() = ReturnStore::default();
    let (typed, raw) = split_options(rest);
    let (list, weight) = extract_weight_clause_with_default(typed, WeightKind::Frequency)?;
    let (list, condition, range) = extract_if_in(&list)?;
    if weight.is_some() || condition.is_some() || range.is_some() {
        return Err(SessionError::runtime(101, "if, in and weights not allowed"));
    }
    session.materialize_deferred_esample();
    let e = session.e_returns().clone();
    let mut commands = ["cmd", "cmd2"].iter().filter_map(|name| e.get_macro(name));
    if commands.any(|cmd| matches!(cmd, "margins" | "contrast" | "pwcompare")) {
        return Err(unsupported(" of posted margins"));
    }
    let model = session.active_estimation().cloned();
    let none = || match e.get_matrix("b") {
        Some(_) => unsupported(" of posted results"),
        None => SessionError::runtime(301, "last estimates not found"),
    };
    let mut model = model.ok_or_else(none)?;
    if let Some(sample) = session.e_sample() {
        model.esample = sample.to_vec();
    }
    if list.trim().is_empty() {
        return Err(SessionError::runtime(100, "varlist required"));
    }
    let mut options = read_options(raw, &e)?;
    options.observed &= model.cmd != "qreg";
    let opts = &options.shared;
    let c_level = crate::runtime::ado_spine::confidence_level(session);
    let level = opts.level.unwrap_or(c_level);
    let df_r = match opts.df {
        DfOption::Finite(df) => Some(df),
        _ => e
            .get_scalar("df_r")
            .and_then(scalar_f64)
            .or_else(|| e.macro_number("df_r")),
    };
    let is_ols = matches!(e.get_macro("cmd"), Some("regress" | "anova"))
        && matches!(e.get_macro("vce"), None | Some("" | "ols"));
    if options.tukey && !is_ols {
        let text = "mcompare(tukey) needs a linear model with ordinary standard errors";
        return Err(SessionError::runtime(322, text));
    }
    let mut r = ReturnStore::default();
    let (mut found, mut weights, is_balanced) = compute(session, &model, &e, &options, &list)?;
    let tables = found.tables(&options, df_r, level, c_level, session.processors())?;
    let pairs = tables.pairs.as_ref().expect("comparisons were asked for");
    let mut contrasts = Vec::with_capacity(pairs.pairs.len() * model.b.len());
    for pair in &pairs.pairs {
        let used = f64::from(!found.failed_pairs.contains(pair));
        let cells = weights[pair.0].iter().zip(&weights[pair.1]);
        contrasts.extend(cells.map(|(x, y)| used * (x - y)));
    }
    let m = found.b.len();
    for j in (0..m).filter(|j| found.failed[*j]) {
        found.b[j] = 0.0;
        weights[j].fill(0.0);
        for k in 0..m {
            (found.v[j * m + k], found.v[k * m + j]) = (0.0, 0.0);
        }
    }
    let names = &tables.table.col_stripes;
    let (row, columns) = (vec![(String::new(), "r1".to_string())], &model.stripes);
    let numbers = (1..=m).map(|j| (String::new(), format!("c{j}"))).collect();
    let errors = found.failed.iter();
    let errors = errors.map(|failed| f64::from(*failed) * ESTIMABILITY_ERROR);
    let compared = pairs.b_vs.col_stripes.clone();
    let used = matrix(names.clone(), columns.clone(), weights.concat());
    for (name, matrix) in [
        ("b", matrix(row.clone(), names.clone(), found.b.clone())),
        ("V", matrix(names.clone(), names.clone(), found.v.clone())),
        ("M", used),
        ("error", matrix(row, numbers, errors.collect())),
        ("L", matrix(compared, columns.clone(), contrasts)),
        ("b_vs", pairs.b_vs.clone()),
        ("V_vs", pairs.v_vs.clone()),
        ("error_vs", pairs.error_vs.clone()),
    ] {
        r.set_matrix(name, matrix);
    }
    for (name, value) in [
        ("balanced", Some(f64::from(is_balanced))),
        ("k_terms", Some(found.sizes.len() as f64)),
        ("small", Some(0.0)),
        ("k_eform", found.by_equation.then_some(1.0)),
        ("df_r", df_r),
    ] {
        if let Some(value) = value {
            r.set_scalar(name, StataScalar::from_f64(value));
        }
    }
    let cmdline = format!("pwcompare {}", rest.trim());
    let of_model = |name: &str| e.get_macro(name).filter(|text| !text.is_empty());
    let method = ["asbalanced", "asobserved"][usize::from(options.observed)];
    for (name, text) in [
        ("cmd", Some("pwcompare")),
        ("_r_z__CL", df_r.map(|_| "t")),
        ("_r_z_abs__CL", df_r.map(|_| "|t|")),
        ("cmdline", Some(cmdline.as_str())),
        ("title", Some(TITLE)),
        ("margin_method", Some(method)),
        ("emptycells", Some("strict")),
        ("est_cmd", of_model("cmd")),
        ("est_cmdline", of_model("cmdline")),
        ("vce", of_model("vce")),
        ("prefix", of_model("prefix")),
    ] {
        if let Some(text) = text {
            r.set_macro(name, text);
        }
    }
    let mut posted = r.clone();
    let labels = margins_labels(&r);
    r.macros.extend(labels);
    show(session, &options, &tables, level, r);
    if opts.post {
        posted.matrices.retain(|name, _| name != "b" && name != "V");
        posted.set_macro("predict", "_no_predict");
        let result = EstimationResult {
            cmd: "pwcompare".to_string(),
            depvar: String::new(),
            title: TITLE.to_string(),
            stripes: names.clone(),
            b: found.b,
            v: found.v,
            scalars: posted.scalars.into(),
            macros: posted.macros,
            extra_matrices: posted.matrices,
            esample: vec![false; session.dataset().n_obs()],
            design: FittedDesignSpec {
                columns: Vec::new(),
                aliases: None,
                alias_snapshot: None,
                ..model.design
            },
            absorbed_fe: Vec::new(),
            absorbed_constant_shift: 0.0,
            prediction_link: PredictionLink::Linear,
            use_t_dist: df_r.is_some(),
            areg_sample_signature: None,
            ml_model: None,
            anova_state: None,
        };
        store_posted_margins(session, &result, level, false)?;
    }
    Ok(())
}
