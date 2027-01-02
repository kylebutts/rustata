//! Bounded pure-Rust `estout` and `esttab` regression table generator matching installed
//! Stata `estout 3.34` conventions across stdout and `using <file> [, replace]`
//! (fixed-width, plain, tab-delimited, and CSV; `esttab_tex` writes LaTeX, RTF, and HTML).
//!
//! Supported options:
//! - Positional model list (`estout m1 m2`, `*`/`_all`, `.` or omitted -> active estimation)
//! - `using <filename> [, replace]`
//! - `cells(...)` (vertical unquoted or horizontal quoted rows; `b`, `se`, `t`, `p` with
//!   `star`, `par` / `par(open close)`, `fmt(#|%w.df|a#)`)
//! - `b(#)` / `se` / `se(#)` / `t` / `t(#)` / `p` / `p(#)` / `not` / `nose`
//! - `starlevels(...)`, `nostar`, `star`
//! - `noconstant`, `keep(...)`, `drop(...)`, `order(...)`
//! - `stats(scalars [, fmt(...) labels(...)])`, `noobs`
//! - `plain`, `tab`, `csv`, `tex`, `fixed`, `nonumbers`, `nomtitles`, `mtitles(...)`
//!
//! Unsupported esoteric `estout`/`esttab` formatting options return explicit `_rc = 199`
//! (`not implemented`).

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::commands::{parse_options, split_options};
use crate::estimation::esttab_tex::{
    AtNames, Cell, Format, MatrixSpec, NumFmt, Opts, StarLevel, StatRow, ci_critical_value,
    current_datetime_stamp, depvar_of, exec_markup, fmt_num, grid_cols, has_stat_star,
    joined_words, lookup_model_scalar, matrix_of, model_stores, occurrence_key, read_call,
    residual_df, set_table_returns, star_legend, stars_for, stat_text, strip_flags,
    strip_leading_zero, term_label, two_sided_p, words, write_output,
};
use crate::session::{MatrixCell, ReturnStore, SessionError, StataMissing, StataSession};

#[derive(Debug, Clone)]
struct ModelSnapshot {
    name: String,
    depvar: String,
    terms: Vec<String>,
    /// Map from display term string (`x1`, `_cons`, `1.g`, `2.g`) -> `(b, se, t, p)`.
    params: HashMap<String, (f64, f64, f64, f64)>,
    /// Additional `e()` matrix rows (e.g. `estpost` `mean`, `sd`, `min`, `max`, `count`, `rho`).
    extra_matrices: HashMap<String, HashMap<String, f64>>,
    /// `(matrix_name, term_key)` pairs whose matrix cell was Stata `.z` (renders blank, not `.`).
    extra_matrix_blank: HashSet<(String, String)>,
    /// Ordered column terms for each 1 x k `e()` matrix (used to seed row order for `estpost` models).
    extra_matrix_terms: HashMap<String, Vec<String>>,
    /// Equation labels per column key for each 1 x k `e()` matrix (e.g. `estpost tabstat, by()`).
    extra_matrix_eqs: HashMap<String, HashMap<String, String>>,
    /// Active equation label per display term key when seeded from grouped `estpost` matrices.
    term_eqs: HashMap<String, String>,
    /// Equation name carried by this column after `unstack` splits a multi-equation model.
    unstack_eq: Option<String>,
    /// Whether this model came from `e(b)` (vs an `e(b)`-less `estpost` store).
    has_b: bool,
    has_v: bool,
    df_r: Option<f64>,
    scalars: BTreeMap<String, f64>,
    macros: BTreeMap<String, String>,
    /// Display terms flagged omitted (`o.`) / factor base level (`1b.g`, not `1bn.g`) in `e(b)`.
    omitted: Vec<String>,
    base: Vec<String>,
    /// Whether this model reports exponentiated coefficients (`eform` / `eform(1 0)`).
    eform: bool,
    /// True when `transform()` was specified (overrides built-in `eform` numeric transform).
    has_transform: bool,
    /// Pre-evaluated `transform()` overrides keyed by display term key.
    transformed: HashMap<String, crate::estimation::esttab_tex::TransformedCell>,
    /// Discrete dummy term labels under `margin` (`e(Xmfx_dummy)` / `e(dummy)` == 1).
    discrete_terms: HashSet<String>,
}

/// The options of a text table and what the renderers derive from them once.
struct RenderStyle {
    opts: Opts,
    var_labels: HashMap<String, String>,
    /// Value-label tables indexed by variable name (for factor terms under `label`).
    var_val_labels: HashMap<String, BTreeMap<i32, String>>,
    /// The variables of the dataset (`var=level` for factors without labels, abbreviated names).
    dataset_vars: Vec<String>,
    /// `page` timestamp header (`% DD Mon YYYY HH:MM:SS`).
    page_stamp: Option<String>,
    indicators: Vec<(String, Vec<String>)>,
    /// The equations of the rows, `""` for those without.
    eqs: Vec<String>,
    /// The labels of [`Opts::lone_constant`] and [`Opts::given_label`], by row.
    row_labels: HashMap<String, String>,
    /// The number of blocks of each model.
    spans: Vec<usize>,
    stars: Vec<StarLevel>,
    stats: Vec<StatRow>,
    /// Whether a cell or a statistic has stars.
    any_star: bool,
    has_gaps: bool,
    /// Whether a rule or a gap parts the coefficients from the statistics.
    opens_stats: bool,
    /// The lines below the table: notes and the legend of the stars.
    below: Vec<String>,
    /// Union of discrete dummy term labels across active models under `margin`.
    discrete_terms: HashSet<String>,
    layout: CellLayout,
}

impl std::ops::Deref for RenderStyle {
    type Target = Opts;

    fn deref(&self) -> &Opts {
        &self.opts
    }
}

impl std::ops::DerefMut for RenderStyle {
    fn deref_mut(&mut self) -> &mut Opts {
        &mut self.opts
    }
}

impl RenderStyle {
    fn atom_label(&self, atom: &str) -> String {
        let var_label = |var: &str| {
            let label = self.var_labels.get(var).filter(|l| !l.is_empty());
            label.map_or(var, String::as_str).to_string()
        };
        let Some((op, var)) = atom.split_once('.') else {
            return var_label(atom);
        };
        let Ok(level) = op.parse::<i64>() else {
            let op = op.strip_prefix('c').unwrap_or(op);
            let dot = if op.is_empty() { "" } else { "." };
            return format!("{op}{dot}{}", var_label(var));
        };
        // A level that the value label does not name is its number.
        if let Some(map) = self.var_val_labels.get(var) {
            let text = i32::try_from(level).ok().and_then(|k| map.get(&k));
            return text.cloned().unwrap_or_else(|| level.to_string());
        }
        if self.dataset_vars.iter().any(|own| own == var) {
            return format!("{}={level}", var_label(var));
        }
        atom.to_string()
    }

    /// The title of an equation: the one at its place in `eqlabels()`, the variable label under
    /// `label` or its name. The place is that among the headings of the table, with `unstack` among
    /// the equations.
    fn eq_title<'a>(&'a self, place: Option<usize>, eq: &'a str) -> &'a str {
        let label = || self.var_labels.get(eq).filter(|_| self.label);
        let title = place.and_then(|at| self.eqlabels.get(at)).or_else(label);
        title.map_or(if eq.is_empty() { "_" } else { eq }, String::as_str)
    }

    fn row_label(&self, term: &str) -> String {
        let base = term_label(term);
        let mut out = if let Some(label) = self.row_labels.get(term) {
            label.clone()
        } else if let Some(given) = self.given_label(base, base) {
            given
        } else if base == "_cons" {
            if self.label_defaults && self.varlabels.is_none() {
                "Constant".to_string()
            } else {
                base.to_string()
            }
        } else if !self.label {
            if base.contains('#')
                && let Some(sep) = self.interaction.as_deref()
            {
                base.replace('#', sep)
            } else {
                base.to_string()
            }
        } else if base.contains('#') {
            let sep = self.interaction.as_deref().unwrap_or(" # ");
            base.split('#')
                .map(|atom| self.atom_label(atom))
                .collect::<Vec<_>>()
                .join(sep)
        } else {
            self.atom_label(base)
        };
        if self.margin && !self.nodiscrete && self.discrete_terms.contains(base) {
            out.push_str(self.discrete_suffix());
        }
        out
    }

    /// With `fragment` the title and the note go too, unless the table `keeps_title`.
    fn new(session: &StataSession, mut opts: Opts, keeps_title: bool) -> Self {
        if opts.fragment {
            if keeps_title {
                opts.bare_title_and_note();
            }
            opts.prehead.get_or_insert_default();
            opts.postfoot.get_or_insert_default();
        }
        let mut var_labels = HashMap::new();
        let mut var_val_labels = HashMap::new();
        let dataset = session.dataset();
        for var in dataset.variables().iter().filter(|_| opts.label) {
            if let Some(raw) = var.label_raw_bytes().filter(|raw| !raw.is_empty()) {
                let label = crate::byte_text::bytes_to_text(raw).into_owned();
                var_labels.insert(var.name.clone(), label);
            }
            if let Some(name) = var.value_label_name.as_deref() {
                let codes = dataset.value_labels().get(name).into_iter().flatten();
                let label = |(&code, text): (&i32, &String)| {
                    let bytes = dataset.value_label_entry_bytes(name, code);
                    let label = bytes.map(|b| crate::byte_text::bytes_to_text(b).into_owned());
                    (code, label.unwrap_or_else(|| text.clone()))
                };
                var_val_labels.insert(var.name.clone(), codes.map(label).collect());
            }
        }
        RenderStyle {
            var_labels,
            var_val_labels,
            dataset_vars: dataset.variables().iter().map(|v| v.name.clone()).collect(),
            page_stamp: opts.page.as_ref().map(|_| current_datetime_stamp(session)),
            stars: opts.star_levels(),
            indicators: Vec::new(),
            eqs: Vec::new(),
            row_labels: HashMap::new(),
            spans: Vec::new(),
            stats: Vec::new(),
            any_star: false,
            has_gaps: false,
            opens_stats: false,
            below: Vec::new(),
            discrete_terms: HashSet::new(),
            layout: CellLayout::default(),
            opts,
        }
    }

    /// Fill in the names in the texts around a table of `counts` columns, models and equations.
    fn name_texts(&mut self, counts: [usize; 3], star_legend: &str) -> AtNames {
        let plain = str::to_string;
        let names = self.at_names(counts, star_legend, &plain);
        let is_estout = self.is_estout;
        if is_estout {
            // The title and the note give way to any text around the table.
            let texts = [&self.prehead, &self.posthead, &self.prefoot, &self.postfoot];
            let is_bare = texts.iter().all(|text| text.is_none());
            self.title = self.title.take().filter(|t| is_bare && !t.is_empty());
            let filled = |note: &Vec<String>| is_bare && !note.iter().all(String::is_empty);
            self.note = self.note.take().filter(filled);
            let lines = self.note.iter_mut().flatten();
            lines.for_each(|line| *line = names.all(line));
        }
        // `esttab` writes the title as `@title`, with the names that are replaced after that one.
        let title = self.title.as_deref();
        self.title = title.map(|title| names.all(if is_estout { title } else { "@title" }));
        let Opts {
            prehead,
            posthead,
            prefoot,
            postfoot,
            ..
        } = &mut self.opts;
        let texts = [prehead, posthead, prefoot, postfoot].into_iter();
        texts
            .flatten()
            .flatten()
            .for_each(|line| *line = names.all(line));
        names
    }

    fn page_line(&self) -> Option<String> {
        self.page_stamp.as_ref().map(|stamp| format!("% {stamp}"))
    }

    fn has_numbers(&self) -> bool {
        self.numbers.unwrap_or(!self.plain && !self.is_estout)
    }

    /// Whether `varlabels()` has taken away the gap after each coefficient.
    fn closes_gaps(&self) -> bool {
        self.varlabels.is_some() && !self.varlabels_end
    }

    /// The title of the model `at`, whose first block is `m`.
    fn title_of(&self, at: usize, m: &ModelSnapshot) -> String {
        let stored = m.macros.get("_estimates_title").map(String::as_str);
        self.model_title(at, &m.name, stored, || self.depvar_title(&m.depvar))
    }

    /// Black-box Stata 19.5 (`esttab` on `mvreg`/`sureg`/multi-depvar models): the title is the
    /// first word of `e(depvar)` or its label.
    fn depvar_title(&self, depvar: &str) -> String {
        let name = depvar.split_whitespace().next().unwrap_or("");
        let label = |var: &str| {
            self.var_labels
                .get(var)
                .filter(|l| self.label && !l.is_empty())
        };
        let labelled = match crate::estimation::esttab_tex::split_ts_prefix(name) {
            Some((op, base)) => label(base).map(|label| format!("{op}.{label}")),
            None => label(name).cloned(),
        };
        labelled.unwrap_or_else(|| name.to_string())
    }

    fn fmt_num(&self, val: f64, fmt: NumFmt) -> String {
        let text = fmt_num(val, fmt);
        self.marked(match self.nolz {
            true => strip_leading_zero(text),
            false => text,
        })
    }

    /// The room for the number and for the stars in each column of the table.
    fn widths(&self) -> Vec<(usize, usize)> {
        let numbers = self.num_widths();
        let has_room = self.any_star && numbers.iter().any(|&width| width > 0);
        let symbols = self.stars.iter().filter(|_| has_room);
        let stars = symbols.map(|level| level.symbol.len()).max();
        self.layout.widths(&numbers, stars.unwrap_or(0))
    }

    /// The lines of `mgroups()` over models with `spans` blocks each. `place(b, n)` is the first
    /// column and the number of columns of `n` blocks from `b` on.
    fn group_lines(
        &self,
        delims: &Delims,
        spans: &[usize],
        place: &dyn Fn(usize, usize) -> (usize, usize),
    ) -> Vec<String> {
        let Some(g) = &self.mgroups else {
            return Vec::new();
        };
        let cut = |text: &str, width: usize| {
            abbrev_row_label(text, width, self.abbreviates(), &self.dataset_vars)
        };
        let room = |first: usize, count: usize| {
            let (start, columns) = place(first, count);
            if !g.span {
                return delims.width(start).0;
            }
            let widths = (start..start + columns).map(|i| delims.width(i));
            let width: usize = widths.map(|(number, stars)| number + stars).sum();
            // `modelwidth(0)` cuts nothing.
            width + usize::from(width > 0) * columns.saturating_sub(1) * delims.sep.len()
        };
        let cut_label = |text: &str, first, count| cut(text, room(first, count));
        let Some((groups, rules)) = g.groups(spans, place, &cut_label) else {
            return Vec::new();
        };
        let lhs = cut(g.lhs.as_deref().unwrap_or(""), delims.label_width);
        let mut fields = vec![format!("{lhs:<0$}", delims.label_width)];
        for (first, count, text) in groups {
            if g.span {
                fields.push(format!("{text:<0$}", room(first, count)));
                continue;
            }
            let (start, columns) = place(first, count);
            fields.push(delims.field(start, &text, ""));
            fields.extend((start + 1..start + columns).map(|i| delims.field(i, "", "")));
        }
        g.lines(&fields.join(delims.sep), [delims.begin, delims.end], &rules)
    }

    /// `mgroups()` in the table of the models.
    fn model_group_lines(&self, delims: &Delims) -> Vec<String> {
        let layout = &self.layout;
        self.group_lines(delims, &self.spans, &|first, count| {
            (layout.start(first), layout.span(first, count))
        })
    }

    /// The stars for `p`, if `star` asks for them.
    fn stars_for(&self, star: bool, p: f64) -> String {
        stars_for(star.then_some(p), &self.stars)
    }
}

impl ModelSnapshot {
    /// Give each coefficient the names of the rows that show it.
    fn rename_terms(&mut self, names: impl Fn(&String) -> Vec<String>) {
        fn keys<V: Clone>(map: &mut HashMap<String, V>, names: &impl Fn(&String) -> Vec<String>) {
            for (term, value) in std::mem::take(map) {
                map.extend(names(&term).into_iter().map(|name| (name, value.clone())));
            }
        }
        for terms in [&mut self.terms, &mut self.omitted, &mut self.base] {
            *terms = terms.iter().flat_map(&names).collect();
        }
        keys(&mut self.params, &names);
        keys(&mut self.term_eqs, &names);
        keys(&mut self.transformed, &names);
        for map in self.extra_matrices.values_mut() {
            keys(map, &names);
        }
        for (m, term) in std::mem::take(&mut self.extra_matrix_blank) {
            let names = names(&term).into_iter().map(|name| (m.clone(), name));
            self.extra_matrix_blank.extend(names);
        }
    }

    /// `noomitted` / `nobaselevels`: drop this model's flagged coefficients so their cells are
    /// blank (black-box estout 3.34 under Stata 19.5: `reg y x z` with `z = x` next to
    /// `reg y z` leaves model 1's `z` cell empty and prints model 2's estimate, and a row
    /// disappears only when every model leaves it blank).
    fn suppress_flagged(&mut self, noomitted: bool, nobaselevels: bool) {
        let hidden: Vec<String> = self
            .terms
            .iter()
            .filter(|t| {
                (noomitted && self.omitted.contains(t)) || (nobaselevels && self.base.contains(t))
            })
            .cloned()
            .collect();
        for term in &hidden {
            self.params.remove(term);
            // Its key may become that of another coefficient.
            self.term_eqs.remove(term);
            self.transformed.remove(term);
            for map in self.extra_matrices.values_mut() {
                map.remove(term);
            }
        }
        self.extra_matrix_blank.retain(|(_, t)| !hidden.contains(t));
        for terms in [&mut self.terms, &mut self.omitted, &mut self.base] {
            terms.retain(|t| !hidden.contains(t));
        }
    }

    /// `unstack`: split a multi-equation model into one `ModelSnapshot` column per equation.
    fn unstacked(self) -> Vec<Self> {
        let mut eq_order: Vec<String> = Vec::new();
        for term in &self.terms {
            let eq = self.term_eqs.get(term).cloned().unwrap_or_default();
            if !eq_order.contains(&eq) {
                eq_order.push(eq);
            }
        }
        if eq_order.is_empty() || (eq_order.len() == 1 && eq_order[0].is_empty()) {
            return vec![self];
        }
        let mut out = Vec::with_capacity(eq_order.len());
        for (eq_idx, eq) in eq_order.into_iter().enumerate() {
            let mut terms = Vec::new();
            let mut params = HashMap::new();
            let mut transformed = HashMap::new();
            let mut extra_matrices: HashMap<String, HashMap<String, f64>> = HashMap::new();
            let mut extra_matrix_blank: HashSet<(String, String)> = HashSet::new();
            let mut omitted = Vec::new();
            let mut base = Vec::new();
            for term in &self.terms {
                let teq = self.term_eqs.get(term).map(String::as_str).unwrap_or("");
                if teq != eq {
                    continue;
                }
                let clean = term_label(term).to_string();
                if !terms.contains(&clean) {
                    terms.push(clean.clone());
                }
                if let Some(p) = self.params.get(term) {
                    params.insert(clean.clone(), *p);
                }
                if let Some(tc) = self.transformed.get(term) {
                    transformed.insert(clean.clone(), *tc);
                }
                for (mname, map) in &self.extra_matrices {
                    if let Some(&v) = map.get(term) {
                        extra_matrices
                            .entry(mname.clone())
                            .or_default()
                            .insert(clean.clone(), v);
                    }
                    if self
                        .extra_matrix_blank
                        .contains(&(mname.clone(), term.clone()))
                    {
                        extra_matrix_blank.insert((mname.clone(), clean.clone()));
                    }
                }
                if self.omitted.contains(term) {
                    omitted.push(clean.clone());
                }
                if self.base.contains(term) {
                    base.push(clean);
                }
            }
            out.push(Self {
                name: self.name.clone(),
                depvar: self.depvar.clone(),
                terms,
                params,
                extra_matrices,
                extra_matrix_blank,
                extra_matrix_terms: HashMap::new(),
                extra_matrix_eqs: HashMap::new(),
                term_eqs: HashMap::new(),
                unstack_eq: if eq.is_empty() { None } else { Some(eq) },
                has_b: self.has_b,
                has_v: self.has_v,
                df_r: self.df_r,
                scalars: if eq_idx == 0 {
                    self.scalars.clone()
                } else {
                    BTreeMap::new()
                },
                macros: self.macros.clone(),
                omitted,
                base,
                eform: self.eform,
                has_transform: self.has_transform,
                transformed,
                discrete_terms: self.discrete_terms.clone(),
            });
        }
        out
    }
}

/// Execute `estout [namelist] [using filename] [, options]`.
pub fn exec_estout(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    exec(session, rest, true)
}

/// Execute `esttab [namelist] [using filename] [, options]`.
pub fn exec_esttab(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    exec(session, rest, false)
}

fn exec(session: &mut StataSession, rest: &str, is_estout: bool) -> Result<(), SessionError> {
    let rest = crate::estimation::esttab_tex::normalize_esttab_using_commas(rest);
    if !is_estout {
        crate::estimation::esttab_tex::write_betas(session, &rest)?;
    }
    let call = read_call(&rest, is_estout)?;
    if matches!(call.opts.format, Format::Tex | Format::Rtf | Format::Html) {
        return exec_markup(session, call);
    }
    let table = match &call.matrix {
        Some(spec) => matrix_table(session, spec, &call.opts),
        None => model_table(session, &call.names, &call.opts),
    }?;
    write_output(session, &call.opts, call.using.clone(), &table, None)?;
    // These returns never alter the printed table.
    let _ = set_table_returns(session, call);
    Ok(())
}

/// The text table of the estimates `names`.
#[allow(clippy::too_many_lines)]
fn model_table(
    session: &StataSession,
    names: &[String],
    opts: &Opts,
) -> Result<String, SessionError> {
    let mut style = RenderStyle::new(session, opts.clone(), opts.plain);
    let own_cells = style.table_cells();
    let cells_grid = style.printed_cells(&own_cells);
    style.stats = style.stat_rows(&own_cells);
    style.has_gaps = style.has_gaps(&own_cells);
    let stores = model_stores(session, names)?;
    let mains = crate::estimation::esttab_tex::main_equations(
        &stores,
        style.unstack,
        style.noomitted,
        style.nobaselevels,
    );
    let mut models = (stores.into_iter().zip(&mains))
        .map(|((name, mut store), main)| {
            let main = main.as_deref();
            // No need to work out a number that the table does not show.
            let later = store.scalars.later().map(|(later, _)| later.to_string());
            if let Some(later) = later.filter(|name| !style.stats.iter().any(|row| row.shows(name)))
            {
                store.scalars.remove(&later);
            }
            snapshot_from_store(&name, store, &style.rename, main, style.margin)
        })
        .collect::<Result<Vec<_>, _>>()?;
    style.discrete_terms = models
        .iter()
        .flat_map(|m| m.discrete_terms.iter().cloned())
        .collect();
    let transform = style.transform.clone();
    if let Some(spec) = &transform {
        let mut leaves = own_cells.iter().flatten().flat_map(TableCell::leaves);
        let need_se = leaves.any(|c| c.stat == "se");
        crate::estimation::esttab_tex::validate_transform_spec(spec, session, need_se)?;
    }
    for (orig_idx, model) in models.iter_mut().enumerate() {
        model.eform = style.model_eform(orig_idx);
        if let Some(spec) = &transform {
            model.has_transform = true;
            let crit = ci_critical_value(model.df_r, style.ci_level());
            for term in model.terms.clone() {
                let raw_eq = model.term_eqs.get(&term).map(String::as_str).unwrap_or("");
                let own_eq = crate::estimation::esttab_tex::norm_eq(raw_eq);
                let eq_name = if mains[orig_idx].as_deref() == Some(own_eq) {
                    "main"
                } else if raw_eq.is_empty() {
                    "_"
                } else {
                    raw_eq
                };
                if let Some(rule) = spec.match_rule(orig_idx, eq_name)
                    && let Some(&(b, se, _, _)) = model.params.get(&term)
                {
                    let b_opt = b.is_finite().then_some(b);
                    let se_opt = se.is_finite().then_some(se);
                    let tc = crate::estimation::esttab_tex::eval_transformed_cell(
                        rule, b_opt, se_opt, crit, session,
                    );
                    model.transformed.insert(term, tc);
                }
            }
        }
    }
    // For `e(b)`-less `estpost` models, seed row terms from the first `e()` matrix named in
    // `cells_grid` (matching Stata `estout`/`esttab` and `esttab_tex.rs`).
    for model in &mut models {
        if !model.has_b {
            let mut seeded: Option<(String, Vec<String>)> = None;
            'outer: for row in &cells_grid {
                for cell in row.iter().flat_map(TableCell::leaves) {
                    let stat_name = cell.stat.as_str();
                    if let Some(cols) = model.extra_matrix_terms.get(stat_name) {
                        seeded = Some((stat_name.to_string(), cols.clone()));
                        break 'outer;
                    }
                }
            }
            if let Some((stat_name, cols)) = seeded {
                for term in &cols {
                    let p = model
                        .extra_matrices
                        .get("p")
                        .and_then(|m| m.get(term).copied())
                        .unwrap_or(f64::NAN);
                    model
                        .params
                        .entry(term.clone())
                        .or_insert((f64::NAN, f64::NAN, f64::NAN, p));
                }
                if let Some(eq_map) = model.extra_matrix_eqs.get(&stat_name) {
                    model.term_eqs = eq_map.clone();
                }
                model.terms = cols;
            }
        }
    }
    let equations = |m: &ModelSnapshot| -> Vec<(String, bool)> {
        let is_hidden = |t| {
            style.noomitted && m.omitted.contains(t) || style.nobaselevels && m.base.contains(t)
        };
        let equation = |t| m.term_eqs.get(t).cloned().unwrap_or_default();
        let names = m.terms.iter();
        names.map(|t| (equation(t), !is_hidden(t))).collect()
    };
    let equations: Vec<_> = models.iter().map(equations).collect();
    if style.noomitted || style.nobaselevels {
        for model in &mut models {
            model.suppress_flagged(style.noomitted, style.nobaselevels);
        }
    }
    let mut orig_model_spans: Vec<usize> = Vec::with_capacity(models.len());
    if style.unstack {
        let mut expanded_models = Vec::new();
        for model in models {
            let expanded = model.unstacked();
            orig_model_spans.push(expanded.len());
            expanded_models.extend(expanded);
        }
        models = expanded_models;
    } else {
        orig_model_spans.resize(models.len(), 1);
        let names = models.iter().map(|m| m.name.as_str());
        let mains = crate::estimation::esttab_tex::main_names(names, &equations);
        for (m, main) in models.iter_mut().zip(mains) {
            for t in &m.terms {
                let eq = m.term_eqs.get(t).cloned().unwrap_or_default();
                if main == Some(eq) {
                    m.term_eqs.insert(t.clone(), "main".to_string());
                }
            }
        }
    }
    // Black-box Stata 19.5: if an earlier model already placed an omitted TS term (`oL.x`) in an
    // equation and a later model contains the matching non-omitted `L.x` (without its own `oL.x`),
    // align `L.x` onto the existing `oL.x` row.
    if models.len() > 1 {
        let mut seen_in_eq: HashMap<String, HashSet<String>> = HashMap::new();
        for model in &mut models {
            let orig_terms = model.terms.clone();
            let mut renames: Vec<(String, String)> = Vec::new();
            for term in &orig_terms {
                let eq = model
                    .unstack_eq
                    .as_deref()
                    .or_else(|| model.term_eqs.get(term).map(String::as_str))
                    .unwrap_or("")
                    .to_string();
                let entry = seen_in_eq.entry(eq).or_default();
                if !entry.contains(term)
                    && let Some(alias) = crate::estimation::esttab_tex::omitted_ts_alias(term)
                    && entry.contains(&alias)
                    && !orig_terms.contains(&alias)
                {
                    renames.push((term.clone(), alias));
                } else {
                    entry.insert(term.clone());
                }
            }
            for (old_t, new_t) in renames {
                for t in &mut model.terms {
                    if *t == old_t {
                        *t = new_t.clone();
                    }
                }
                if let Some(v) = model.params.remove(&old_t) {
                    model.params.insert(new_t.clone(), v);
                }
                if let Some(v) = model.term_eqs.remove(&old_t) {
                    model.term_eqs.insert(new_t.clone(), v);
                }
                if let Some(v) = model.transformed.remove(&old_t) {
                    model.transformed.insert(new_t.clone(), v);
                }
                for map in model.extra_matrices.values_mut() {
                    if let Some(v) = map.remove(&old_t) {
                        map.insert(new_t.clone(), v);
                    }
                }
                let blank_keys: Vec<String> = model
                    .extra_matrix_blank
                    .iter()
                    .filter(|(_, t)| *t == old_t)
                    .map(|(m, _)| m.clone())
                    .collect();
                for mname in blank_keys {
                    model
                        .extra_matrix_blank
                        .remove(&(mname.clone(), old_t.clone()));
                    model.extra_matrix_blank.insert((mname, new_t.clone()));
                }
            }
        }
    }
    // Black-box Stata 19.5 (`estout` duplicate omitted regressor alignment): when multiple stacked
    // models have differing full-model `(eq, term_label)` row lists, repeated occurrences (`occ >= 1`)
    // in a later model receive fresh unused occurrence keys so they append in that model's order
    // rather than merging onto an earlier model's duplicate row; identical full-model row lists
    // still merge 1-to-1. First-in-equation terms also avoid cross-equation key collisions in
    // `model.params` when another equation already owns that exact string key.
    if !style.unstack && models.len() > 1 {
        let mut table_eq_order: Vec<String> = Vec::new();
        let mut table_eqs: HashMap<String, Vec<String>> = HashMap::new();
        let mut all_used: HashSet<String> = HashSet::new();
        for model in &mut models {
            let mut eq_order_m: Vec<String> = Vec::new();
            for t in &model.terms {
                let eq = model.term_eqs.get(t).cloned().unwrap_or_default();
                if !eq_order_m.contains(&eq) {
                    eq_order_m.push(eq);
                }
            }
            let per_eq: Vec<(String, Vec<String>)> = eq_order_m
                .iter()
                .map(|eq| {
                    let ts = model
                        .terms
                        .iter()
                        .filter(|t| model.term_eqs.get(*t).map(String::as_str).unwrap_or("") == eq)
                        .cloned()
                        .collect();
                    (eq.clone(), ts)
                })
                .collect();
            let whole_model_same_seq = !table_eq_order.is_empty()
                && table_eq_order == eq_order_m
                && per_eq.iter().all(|(eq, ts)| {
                    table_eqs.get(eq).is_some_and(|tex| {
                        tex.len() == ts.len()
                            && tex
                                .iter()
                                .zip(ts.iter())
                                .all(|(a, b)| term_label(a) == term_label(b))
                    })
                });
            let mut model_renames: Vec<(String, String)> = Vec::new();
            let mut assigned_in_model: HashSet<String> = HashSet::new();
            for (eq, eq_terms) in per_eq {
                if !table_eq_order.contains(&eq) {
                    table_eq_order.push(eq.clone());
                }
                let table_eq = table_eqs.entry(eq.clone()).or_default();
                let mut resolved = eq_terms.clone();
                if whole_model_same_seq {
                    for (res, ex) in resolved.iter_mut().zip(table_eq.iter()) {
                        if res != ex {
                            model_renames.push((res.clone(), ex.clone()));
                            *res = ex.clone();
                        }
                        assigned_in_model.insert(res.clone());
                    }
                } else {
                    let mut seen_in_eq: HashSet<String> = HashSet::new();
                    for res in &mut resolved {
                        let lbl = term_label(res).to_string();
                        let is_dup_in_eq = !seen_in_eq.insert(lbl.clone());
                        if is_dup_in_eq {
                            let mut next_occ = 1usize;
                            let mut cand = occurrence_key(&lbl, next_occ);
                            while all_used.contains(&cand) || assigned_in_model.contains(&cand) {
                                next_occ += 1;
                                cand = occurrence_key(&lbl, next_occ);
                            }
                            if *res != cand {
                                model_renames.push((res.clone(), cand.clone()));
                                *res = cand;
                            }
                        } else if let Some(first_ex) =
                            table_eq.iter().find(|x| term_label(x) == lbl)
                        {
                            if first_ex != res {
                                model_renames.push((res.clone(), first_ex.clone()));
                                *res = first_ex.clone();
                            }
                        } else if all_used.contains(res.as_str())
                            || assigned_in_model.contains(res.as_str())
                        {
                            let mut next_occ = 1usize;
                            let mut cand = occurrence_key(&lbl, next_occ);
                            while all_used.contains(&cand) || assigned_in_model.contains(&cand) {
                                next_occ += 1;
                                cand = occurrence_key(&lbl, next_occ);
                            }
                            model_renames.push((res.clone(), cand.clone()));
                            *res = cand;
                        }
                        assigned_in_model.insert(res.clone());
                        all_used.insert(res.clone());
                    }
                }
                let prior_len = table_eq.len();
                let mut prior_end = prior_len;
                for t in &resolved {
                    all_used.insert(t.clone());
                    if table_eq.contains(t) {
                        continue;
                    }
                    let bare = t.split_once(':').map_or(t.as_str(), |(_, r)| r);
                    if term_label(bare) == "_cons" {
                        table_eq.push(t.clone());
                    } else if prior_len > 0
                        && let Some(stem) =
                            crate::estimation::esttab_tex::incoming_insert_stem(bare)
                        && let Some(fi) = table_eq[..prior_end].iter().rposition(|x| {
                            crate::estimation::esttab_tex::prior_op_stem(x) == Some(stem)
                        })
                    {
                        table_eq.insert(fi + 1, t.clone());
                        prior_end += 1;
                    } else if table_eq.last().is_some_and(|l| {
                        term_label(l.split_once(':').map_or(l, |(_, r)| r)) == "_cons"
                    }) {
                        table_eq.insert(table_eq.len() - 1, t.clone());
                    } else {
                        table_eq.push(t.clone());
                    }
                }
            }
            if !model_renames.is_empty() {
                let rename_map: HashMap<String, String> = model_renames.into_iter().collect();
                for t in &mut model.terms {
                    if let Some(new_t) = rename_map.get(t) {
                        *t = new_t.clone();
                    }
                }
                let mut new_params = HashMap::with_capacity(model.params.len());
                for (k, v) in model.params.drain() {
                    let nk = rename_map.get(&k).cloned().unwrap_or(k);
                    new_params.insert(nk, v);
                }
                model.params = new_params;
                let mut new_eqs = HashMap::with_capacity(model.term_eqs.len());
                for (k, v) in model.term_eqs.drain() {
                    let nk = rename_map.get(&k).cloned().unwrap_or(k);
                    new_eqs.insert(nk, v);
                }
                model.term_eqs = new_eqs;
                let mut new_tr = HashMap::with_capacity(model.transformed.len());
                for (k, v) in model.transformed.drain() {
                    let nk = rename_map.get(&k).cloned().unwrap_or(k);
                    new_tr.insert(nk, v);
                }
                model.transformed = new_tr;
                for map in model.extra_matrices.values_mut() {
                    let mut nmap = HashMap::with_capacity(map.len());
                    for (k, v) in map.drain() {
                        let nk = rename_map.get(&k).cloned().unwrap_or(k);
                        nmap.insert(nk, v);
                    }
                    *map = nmap;
                }
                let old_blanks: Vec<(String, String)> = model.extra_matrix_blank.drain().collect();
                for (mname, k) in old_blanks {
                    let nk = rename_map.get(&k).cloned().unwrap_or(k);
                    model.extra_matrix_blank.insert((mname, nk));
                }
                for t in &mut model.omitted {
                    if let Some(new_t) = rename_map.get(t) {
                        *t = new_t.clone();
                    }
                }
                for t in &mut model.base {
                    if let Some(new_t) = rename_map.get(t) {
                        *t = new_t.clone();
                    }
                }
            }
        }
    }
    let mut models = models;

    // Build ordered term list across models (first-seen order with `_cons` last within its equation).
    // `e(beta)` has no constant before the option `beta` was used.
    let leaves = cells_grid.iter().flatten().flat_map(TableCell::leaves);
    let mut leaves = leaves.filter(|c| !c.scope.blank).peekable();
    let all_cells_beta = leaves.peek().is_some() && leaves.all(|c| c.stat == "beta" && !c.star);
    let mut terms = collect_union_terms(&models, style.unstack);
    if all_cells_beta {
        let betas: Vec<_> = (models.iter())
            .filter_map(|m| m.extra_matrices.get("beta"))
            .collect();
        terms.retain(|t| betas.iter().any(|beta| beta.contains_key(t)));
    }
    use crate::estimation::esttab_tex::{RowOptions, coef_key, select_rows, split_key};
    // The coefficients as `eq:name`.
    let eqs: HashMap<String, String> = (models.iter().rev())
        .flat_map(|m| m.term_eqs.clone())
        .collect();
    let key_of = |t: &String| coef_key(eqs.get(t).map_or("", |eq| eq), split_key(t).1);
    let own = |m: &ModelSnapshot| {
        let eq = m.unstack_eq.clone().unwrap_or_default();
        (eq, m.terms.iter().map(key_of).collect())
    };
    let columns: Vec<(String, Vec<String>)> = models.iter().map(own).collect();
    // `noconstant`, `margin`, `eform` and `beta` stand for `drop(_cons)`: a `drop()` replaces it.
    let changed = style.margin_esttab_defaults || style.bare_eform || style.beta_option;
    let selection = RowOptions {
        order: &opts.order,
        indicate: opts.indicate.iter().map(|g| &g.patterns[..]).collect(),
        keep: &opts.keep,
        drop: &opts.drop,
        drops_cons: style.noconstant || (!style.is_estout && !style.constant_explicit && changed),
        unstack: style.unstack,
    };
    let keys: Vec<String> = terms.iter().map(key_of).collect();
    let none = HashSet::new();
    let table = select_rows(&keys, &none, &columns, &orig_model_spans, &selection)?;
    // Here the terms have no equation: rows of the same name in two equations are apart, and those
    // of coefficients have the names first.
    let coefs = table.coef_rows();
    let is_coef = |key: &&String| coefs.contains(key.as_str());
    let (first, rest): (Vec<&String>, Vec<&String>) = table.rows.iter().partition(is_coef);
    let mut taken = HashSet::new();
    let mut term_of: HashMap<&str, String> = HashMap::new();
    for (at, key) in first.into_iter().chain(rest).enumerate() {
        let name = split_key(key).1;
        let term = match taken.insert(name) {
            true => name.to_string(),
            false => occurrence_key(term_label(name), 9000 + at),
        };
        term_of.insert(key, term);
    }
    for (model, (eq, keys)) in models.iter_mut().zip(&columns) {
        let names = table.names_of(eq, keys);
        model.rename_terms(|t| {
            let names = names.get(&key_of(t)).into_iter().flatten();
            names
                .filter_map(|name| term_of.get(name.as_str()).cloned())
                .collect()
        });
    }
    // The first column of a model has its statistics.
    let firsts = |spans: &[usize]| {
        let places = spans.iter().scan(0, |next, n| {
            *next += n;
            Some(*next - n)
        });
        places.collect::<Vec<usize>>()
    };
    let stats = firsts(&orig_model_spans).into_iter();
    let stats: Vec<_> = stats
        .map(|at| std::mem::take(&mut models[at].scalars))
        .collect();
    models = table.arrange(models);
    style.spans = table.spans.clone();
    for (at, stats) in firsts(&style.spans).into_iter().zip(stats) {
        models[at].scalars = stats;
    }
    let is_eq = table.rows.iter().any(|key| !split_key(key).0.is_empty());
    if !is_eq {
        models.iter_mut().for_each(|m| m.term_eqs.clear());
    }
    terms.clear();
    for key in &table.rows {
        let (eq, term) = (split_key(key).0, term_of[key.as_str()].clone());
        // Among equations, what has none is in the equation `_`.
        if is_eq {
            let eq = if eq.is_empty() { "_" } else { eq };
            models[0].term_eqs.insert(term.clone(), eq.to_string());
        }
        terms.push(term);
    }
    for (group, columns) in opts.indicate.iter().zip(&table.indicated) {
        let text = |is_yes: &bool| if *is_yes { &group.yes } else { &group.no };
        let texts = columns.iter().map(|is_yes| text(is_yes).clone());
        style
            .indicators
            .push((group.label.clone(), texts.collect()));
    }
    // `cells(none)` prints neither coefficients nor column labels; cells that name nothing the
    // models have print no coefficients.
    style.eqs = table.eqs;
    for key in &table.rows {
        let name = term_label(split_key(key).1);
        let alone = opts.lone_constant(&table.rows, key);
        if let Some(label) = alone.or_else(|| opts.given_label(key, name)) {
            let term = term_of[key.as_str()].clone();
            style.row_labels.insert(term, label);
        }
    }
    let known = |cell: &Cell| {
        let has = |m: &ModelSnapshot| m.extra_matrices.contains_key(&cell.stat);
        !cell.scope.blank && (is_own_stat(&cell.stat) || models.iter().any(has))
    };
    if !(cells_grid.iter().flatten())
        .flat_map(TableCell::leaves)
        .any(known)
    {
        terms.clear();
    }
    check_cell_names(&cells_grid, &table.stacked)?;
    style.layout = CellLayout::new(
        &cells_grid,
        grid_cols(&cells_grid),
        &style.spans,
        &table.stacked,
        |col| has_stat_star(&style.stats, col),
    );
    if style.stardetach {
        style.layout.detach_stars();
    }
    // Also `stats( )`, which names none, parts them.
    style.opens_stats = style.prefoot.is_none()
        && !cells_grid.is_empty()
        && (opts.stats.is_some() || !style.stats.is_empty());
    let mut leaves = cells_grid.iter().flatten().flat_map(TableCell::leaves);
    let has_star_cell = leaves.any(TableCell::star);
    style.any_star = has_star_cell || style.stats.iter().any(StatRow::has_star);
    let legend = star_legend(&style.stars, style.any_star, StarLevel::plain_text);
    let counts = [style.layout.total() + 1, style.spans.len(), models.len()];
    let names = style.name_texts(counts, &legend);
    style.below = match style.is_estout {
        true => {
            let own_legend = style.legend == Some(true) && !legend.is_empty();
            let note = style.note.iter().flatten().cloned();
            note.chain(own_legend.then_some(legend)).collect()
        }
        false => style.notes(&names, has_star_cell, style.any_star, &str::to_string),
    };
    let table = match style.format {
        Format::Tab if style.is_estout => render_estout_tab(&models, &terms, &cells_grid, &style),
        Format::Tab | Format::Csv => {
            render_delimited(&Delims::new(&style), &models, &terms, &cells_grid, &style)
        }
        _ if style.plain => render_plain_fixed(&models, &terms, &cells_grid, &style),
        _ => render_fixed(&models, &terms, &cells_grid, &style),
    };
    Ok(style.substituted(table))
}

/// Whether the statistic comes from the coefficients rather than from a matrix of its name.
fn is_own_stat(stat: &str) -> bool {
    let own = ["b", "beta", "se", "t", "z", "p", "ci", "ci_l", "ci_u"];
    own.contains(&stat)
}

/// The text table of `matrix(...)`.
fn matrix_table(
    session: &StataSession,
    spec: &MatrixSpec,
    opts: &Opts,
) -> Result<String, SessionError> {
    let keeps_title = opts.plain || matches!(opts.format, Format::Csv | Format::Tab);
    let style = &RenderStyle::new(session, opts.clone(), keeps_title);
    let mat = matrix_of(session, spec, opts)?;
    let ncols = mat.cols;
    let display_name = spec.display_name();
    let number_row = (style.numbers == Some(true)).then(|| {
        let mut row = vec![String::new(); ncols];
        row[0] = style.number_text(1);
        row
    });
    let mtitle_raw: Option<String> = (!style.nomtitles)
        .then(|| style.model_title(0, &display_name, None, || display_name.clone()));
    let collabel_row = style.matrix_labels(&mat);
    let has_eqs = !style.eqlabels_none && mat.row_stripes.iter().any(|(eq, _)| !eq.is_empty());
    let mut prev_eq: Option<&str> = None;
    // `(is_eq_header, label, cells)`
    let mut body_rows: Vec<(bool, String, Vec<String>)> = Vec::with_capacity(mat.rows);
    for r in 0..mat.rows {
        let (eq, name) = mat
            .row_stripes
            .get(r)
            .map(|(e, n)| (e.as_str(), n.as_str()))
            .unwrap_or(("", ""));
        if has_eqs && prev_eq != Some(eq) {
            body_rows.push((true, eq.to_string(), vec![String::new(); ncols]));
            prev_eq = Some(eq);
        }
        let full_key = if eq.is_empty() {
            name.to_string()
        } else {
            format!("{eq}:{name}")
        };
        let refcat_row = style.refcat.as_ref().and_then(|rc| rc.row(name));
        let push_refcat = |title: &str, text: &str, out: &mut Vec<(bool, String, Vec<String>)>| {
            let mut rvals = vec![String::new(); ncols];
            if !rvals.is_empty() {
                rvals[0] = text.to_string();
            }
            out.push((false, title.to_string(), rvals));
        };
        if let Some((title, text, false)) = refcat_row {
            push_refcat(title, text, &mut body_rows);
        }
        let label = style.given_label(&full_key, name).unwrap_or_else(|| {
            let label = style.var_labels.get(name).filter(|_| style.label);
            label.cloned().unwrap_or_else(|| name.to_string())
        });
        let vals = (0..ncols)
            .map(|c| match mat.values[r * ncols + c] {
                MatrixCell::Finite(v) => style.marked(spec.format_value(v, r, c)),
                MatrixCell::Missing(StataMissing::Y | StataMissing::Z) => String::new(),
                MatrixCell::Missing(m) => m.as_str().to_string(),
            })
            .collect();
        body_rows.push((false, label, vals));
        if let Some((title, text, true)) = refcat_row {
            push_refcat(title, text, &mut body_rows);
        }
    }

    let mut mat_notes: Vec<&str> = Vec::new();
    if let Some(custom) = &style.note {
        mat_notes.extend(custom.iter().map(String::as_str));
    }
    mat_notes.extend(style.addnotes.iter().map(String::as_str));

    let rendered = match style.format {
        Format::Csv | Format::Tab => {
            let delims = Delims::new(style);
            let mut lines = Vec::new();
            if let Some(pre) = &style.prehead {
                lines.extend(pre.iter().cloned());
            } else {
                if let Some(stamp) = &style.page_stamp {
                    lines.push(delims.text(&format!("% {stamp}")));
                }
                lines.extend(style.title.iter().map(|title| delims.text(title)));
            }
            lines.extend(style.group_lines(&delims, &[1], &|_, _| (0, ncols)));
            lines.extend(number_row.iter().map(|labels| delims.row("", labels)));
            if let Some(title) = &mtitle_raw {
                let lhs = style.mlabels_lhs.as_deref().unwrap_or("");
                let mut titles = vec![style.with_affixes(title, ncols)];
                if !style.mlabels_span {
                    titles.resize(ncols, String::new());
                }
                lines.push(delims.row(lhs, &titles));
            }
            lines.extend(collabel_row.iter().map(|labels| delims.row("", labels)));
            lines.extend(style.posthead.iter().flatten().cloned());
            let body = body_rows.iter();
            lines.extend(body.map(|(_, label, values)| delims.row(label, values)));
            lines.extend(style.prefoot.iter().flatten().cloned());
            if let Some(post) = &style.postfoot {
                lines.extend(post.iter().cloned());
            } else {
                lines.extend(mat_notes.iter().map(|note| delims.text(note)));
                if style.page_stamp.is_some() {
                    lines.push(String::new());
                }
            }
            lines.join("\n") + "\n"
        }
        _ => {
            let var_w = style.label_width();
            let num_w = style
                .modelwidth()
                .unwrap_or(if style.compress { 9 } else { 12 });
            let show_rules = style.lines.unwrap_or(!style.is_estout && !style.plain);
            let total_w = var_w + ncols * (1 + num_w);
            let rule = "-".repeat(total_w);
            let mut lines = Vec::new();
            if let Some(pre) = &style.prehead {
                lines.extend(pre.iter().cloned());
            } else {
                lines.extend(style.page_line());
                lines.extend(style.title.clone());
                if show_rules {
                    lines.push(rule.clone());
                }
            }
            let label_row = |labels: &Vec<String>| {
                let mut line = " ".repeat(var_w);
                for label in labels {
                    let label = abbrev_fixed_text(label, num_w, style.abbreviates());
                    line.push_str(&format!(" {label:>num_w$}"));
                }
                line
            };
            let groups = Delims::fixed(var_w, vec![(num_w, 0)]);
            let groups = style.group_lines(&groups, &[1], &|_, _| (0, ncols));
            let has_groups = !groups.is_empty();
            lines.extend(groups);
            lines.extend(number_row.iter().map(label_row));
            if let Some(ref raw0) = mtitle_raw {
                let lhs = abbrev_fixed_text(
                    style.mlabels_lhs.as_deref().unwrap_or(""),
                    var_w,
                    style.abbreviates(),
                );
                let mut line = format!("{lhs:<var_w$}");
                if style.mlabels_span {
                    let span_w = ncols * num_w + ncols.saturating_sub(1);
                    let abbr = abbrev_fixed_text(raw0, span_w, style.abbreviates());
                    let wrapped = style.with_affixes(&abbr, ncols);
                    line.push(' ');
                    line.push_str(&format!("{wrapped:<span_w$}"));
                } else {
                    let abbr = abbrev_fixed_text(raw0, num_w, style.abbreviates());
                    let wrapped = style.with_affixes(&abbr, ncols);
                    line.push(' ');
                    line.push_str(&format!("{wrapped:>num_w$}"));
                    for _ in 1..ncols {
                        line.push(' ');
                        line.push_str(&format!("{:>num_w$}", ""));
                    }
                }
                lines.push(line);
            }
            lines.extend(collabel_row.iter().map(label_row));
            let has_labels = number_row.is_some() || collabel_row.is_some();
            let has_head = has_groups || mtitle_raw.is_some() || has_labels;
            if let Some(post) = &style.posthead {
                lines.extend(post.iter().cloned());
            } else if show_rules && has_head {
                lines.push(rule.clone());
            }
            let mut seen_eq_hdr = false;
            for (is_eq_hdr, lbl, vals) in &body_rows {
                if *is_eq_hdr {
                    if seen_eq_hdr && show_rules && style.eqlines.unwrap_or(true) {
                        lines.push(rule.clone());
                    }
                    seen_eq_hdr = true;
                }
                let disp_lbl = abbrev_fixed_text(lbl, var_w, style.abbreviates());
                let mut line = format!("{disp_lbl:<var_w$}");
                for s in vals {
                    line.push(' ');
                    line.push_str(&format!("{s:>num_w$}"));
                }
                lines.push(line);
            }
            if let Some(pre) = &style.prefoot {
                lines.extend(pre.iter().cloned());
            }
            if let Some(post) = &style.postfoot {
                lines.extend(post.iter().cloned());
            } else {
                if show_rules {
                    lines.push(rule);
                }
                lines.extend(mat_notes.iter().map(|note| (*note).to_string()));
                lines.extend(style.page_stamp.iter().map(|_| String::new()));
            }
            let mut out = lines.join("\n");
            out.push('\n');
            out
        }
    };
    Ok(style.substituted(rendered))
}

fn snapshot_from_store(
    name: &str,
    mut store: ReturnStore,
    rename_pairs: &[(String, String)],
    main: Option<&str>,
    margin: bool,
) -> Result<ModelSnapshot, SessionError> {
    let pre_flags: Vec<(bool, bool)> = store
        .get_matrix("b")
        .map(|m| {
            m.col_stripes
                .iter()
                .map(|(_, t)| crate::estimation::esttab_tex::term_flags(t))
                .collect()
        })
        .unwrap_or_default();
    crate::estimation::esttab_tex::apply_rename_to_store(&mut store, rename_pairs, main);
    let discrete_terms = if margin {
        crate::estimation::esttab_tex::apply_margin_to_store(&mut store)
    } else {
        HashSet::new()
    };
    let store = &store;
    let depvar = depvar_of(store).to_string();
    let df_r = residual_df(store);

    // Collect every 1 x k `e()` matrix so `estpost` statistics (`mean`, `sd`, `min`, `max`,
    // `count`, `rho`, etc.) can be rendered by `cells(...)` even without `e(b)` / `e(V)`.
    let mut extra_matrices: HashMap<String, HashMap<String, f64>> = HashMap::new();
    let mut extra_matrix_blank: HashSet<(String, String)> = HashSet::new();
    let mut extra_matrix_terms: HashMap<String, Vec<String>> = HashMap::new();
    let mut extra_matrix_eqs: HashMap<String, HashMap<String, String>> = HashMap::new();
    for (mname, mat) in &store.matrices {
        if mat.rows == 1 && mat.cols > 0 {
            let mut row_map = HashMap::with_capacity(mat.cols);
            let mut col_order = Vec::with_capacity(mat.cols);
            let mut eq_map = HashMap::with_capacity(mat.cols);
            let mut seen_m: HashMap<String, usize> = HashMap::new();
            for j in 0..mat.cols {
                let (eq, raw_term) = mat
                    .col_stripes
                    .get(j)
                    .map(|(e, t)| (e.clone(), t.clone()))
                    .unwrap_or_else(|| (String::new(), format!("c{}", j + 1)));
                let stripped = strip_flags(&raw_term);
                let occ_key = crate::estimation::esttab_tex::non_omitted_ts_base(&stripped)
                    .unwrap_or_else(|| stripped.clone());
                let occ = seen_m.entry(occ_key).or_insert(0usize);
                let key = occurrence_key(&stripped, *occ);
                *occ += 1;
                let val = match mat.values.get(j) {
                    Some(MatrixCell::Finite(v)) if v.is_finite() => *v,
                    Some(MatrixCell::Missing(StataMissing::Z)) => {
                        extra_matrix_blank.insert((mname.clone(), key.clone()));
                        f64::NAN
                    }
                    _ => f64::NAN,
                };
                col_order.push(key.clone());
                row_map.insert(key.clone(), val);
                if !eq.is_empty() {
                    eq_map.insert(key, eq);
                }
            }
            extra_matrices.insert(mname.clone(), row_map);
            extra_matrix_terms.insert(mname.clone(), col_order);
            extra_matrix_eqs.insert(mname.clone(), eq_map);
        }
    }

    let mut terms = Vec::new();
    let mut params = HashMap::new();
    let mut term_eqs = HashMap::new();
    let mut omitted = Vec::new();
    let mut base = Vec::new();
    let has_b = store.get_matrix("b").is_some();
    let has_v = store.get_matrix("V").is_some();

    if let Some(b_mat) = store.get_matrix("b") {
        let v_mat = store.get_matrix("V");
        let k = b_mat.cols;
        let mut seen: HashMap<String, usize> = HashMap::new();
        for j in 0..k {
            let (eq, raw_term) = b_mat
                .col_stripes
                .get(j)
                .map(|(e, t)| (e.clone(), t.clone()))
                .unwrap_or_else(|| (String::new(), format!("c{}", j + 1)));
            let stripped = strip_flags(&raw_term);
            let occ_key = crate::estimation::esttab_tex::non_omitted_ts_base(&stripped)
                .unwrap_or_else(|| stripped.clone());
            let occurrence = seen.entry(occ_key).or_insert(0usize);
            let term = occurrence_key(&stripped, *occurrence);
            *occurrence += 1;
            if !eq.is_empty() {
                term_eqs.insert(term.clone(), eq);
            }
            let (is_omitted, is_base) = pre_flags
                .get(j)
                .copied()
                .unwrap_or_else(|| crate::estimation::esttab_tex::term_flags(&raw_term));
            if is_omitted && !omitted.contains(&term) {
                omitted.push(term.clone());
            }
            if is_base && !base.contains(&term) {
                base.push(term.clone());
            }
            let b = match b_mat.values.get(j) {
                Some(MatrixCell::Finite(v)) if v.is_finite() => *v,
                _ => f64::NAN,
            };
            // A bootstrap posts a zero in `e(se)` for a term that the model omits.
            let posted_zero = extra_matrices.get("se").and_then(|m| m.get(&term)) == Some(&0.0);
            let se = if let Some(vm) = v_mat {
                let v_jj = match vm.values.get(j * k + j) {
                    Some(MatrixCell::Finite(v)) if v.is_finite() => *v,
                    _ => f64::NAN,
                };
                if v_jj.is_finite() && (v_jj > 0.0 || posted_zero) {
                    v_jj.sqrt()
                } else {
                    f64::NAN
                }
            } else {
                extra_matrices
                    .get("se")
                    .and_then(|m| m.get(&term).copied())
                    .unwrap_or(f64::NAN)
            };
            let t = extra_matrices
                .get("t")
                .and_then(|m| m.get(&term).copied())
                .filter(|v| v.is_finite())
                .unwrap_or_else(|| {
                    if b.is_finite() && se.is_finite() && se > 0.0 {
                        b / se
                    } else {
                        f64::NAN
                    }
                });
            let p = extra_matrices
                .get("p")
                .and_then(|m| m.get(&term).copied())
                .filter(|v| v.is_finite())
                .unwrap_or_else(|| two_sided_p(t, df_r));
            params.entry(term.clone()).or_insert_with(|| {
                terms.push(term);
                (b, se, t, p)
            });
        }
    } else if extra_matrices.is_empty() {
        return Err(SessionError::runtime(301, "last estimates not found"));
    }

    let mut scalars = BTreeMap::new();
    let mut macros = store.macros.clone();
    let names = store.scalars.keys().map(String::as_str);
    for name in names.chain(["aic", "bic", "p", "rank"]) {
        if let Some(v) = lookup_model_scalar(store, name).filter(|v| v.is_finite()) {
            scalars.insert(name.to_string(), v);
        } else {
            macros.insert(name.to_string(), stat_text(store, name, |_| String::new()));
        }
    }

    Ok(ModelSnapshot {
        name: name.to_string(),
        depvar,
        terms,
        params,
        extra_matrices,
        extra_matrix_blank,
        extra_matrix_terms,
        extra_matrix_eqs,
        term_eqs,
        unstack_eq: None,
        has_b,
        has_v,
        df_r,
        scalars,
        macros,
        omitted,
        base,
        eform: false,
        has_transform: false,
        transformed: HashMap::new(),
        discrete_terms,
    })
}

fn collect_union_terms(models: &[ModelSnapshot], unstack: bool) -> Vec<String> {
    let any_named_eq = models.iter().any(|m| !m.term_eqs.is_empty());
    if !any_named_eq {
        let merge_group = |group: &[&ModelSnapshot]| -> (Vec<String>, bool) {
            let mut non_cons = Vec::new();
            let mut has_cons = false;
            for m in group {
                let prior_len = non_cons.len();
                let mut prior_end = prior_len;
                for t in &m.terms {
                    if t == "_cons" {
                        has_cons = true;
                    } else if !non_cons.contains(t) {
                        if prior_len > 0
                            && let Some(stem) =
                                crate::estimation::esttab_tex::incoming_insert_stem(t)
                            && let Some(fi) = non_cons[..prior_end].iter().rposition(|x| {
                                crate::estimation::esttab_tex::prior_op_stem(x) == Some(stem)
                            })
                        {
                            non_cons.insert(fi + 1, t.clone());
                            prior_end += 1;
                        } else {
                            non_cons.push(t.clone());
                        }
                    }
                }
            }
            (non_cons, has_cons)
        };
        if unstack {
            // Black-box Stata 19.5 (`estout, unstack`): merge equation by equation with
            // operator-stem insertion inside each equation (`""` for single-equation models),
            // then walk equations in first-seen order listing distinct row names (`_cons` last).
            let mut eq_order: Vec<&str> = Vec::new();
            for m in models {
                let eq = m.unstack_eq.as_deref().unwrap_or("");
                if !eq_order.contains(&eq) {
                    eq_order.push(eq);
                }
            }
            let mut non_cons = Vec::new();
            let mut has_cons = false;
            for eq in eq_order {
                let group: Vec<&ModelSnapshot> = models
                    .iter()
                    .filter(|m| m.unstack_eq.as_deref().unwrap_or("") == eq)
                    .collect();
                let (eq_terms, eq_has_cons) = merge_group(&group);
                has_cons |= eq_has_cons;
                for t in eq_terms {
                    if !non_cons.contains(&t) {
                        non_cons.push(t);
                    }
                }
            }
            if has_cons {
                non_cons.push("_cons".to_string());
            }
            return non_cons;
        }
        let all: Vec<&ModelSnapshot> = models.iter().collect();
        let (mut non_cons, has_cons) = merge_group(&all);
        if has_cons {
            non_cons.push("_cons".to_string());
        }
        return non_cons;
    }
    let mut eq_order: Vec<String> = Vec::new();
    for m in models {
        for t in &m.terms {
            let eq = m.term_eqs.get(t).cloned().unwrap_or_default();
            if !eq_order.contains(&eq) {
                eq_order.push(eq);
            }
        }
    }
    let mut out = Vec::new();
    for eq in &eq_order {
        let mut eq_terms = Vec::new();
        let mut eq_cons_terms: Vec<String> = Vec::new();
        for m in models {
            let prior_len = eq_terms.len();
            let mut prior_end = prior_len;
            for t in &m.terms {
                let teq = m.term_eqs.get(t).map(String::as_str).unwrap_or("");
                if teq != eq.as_str() {
                    continue;
                }
                let bare = t.split_once(':').map_or(t.as_str(), |(_, r)| r);
                if term_label(bare) == "_cons" {
                    if !eq_cons_terms.contains(t) && !out.contains(t) {
                        eq_cons_terms.push(t.clone());
                    }
                } else if !eq_terms.contains(t) && !out.contains(t) {
                    if prior_len > 0
                        && let Some(stem) =
                            crate::estimation::esttab_tex::incoming_insert_stem(bare)
                        && let Some(fi) = eq_terms[..prior_end].iter().rposition(|x| {
                            crate::estimation::esttab_tex::prior_op_stem(x) == Some(stem)
                        })
                    {
                        eq_terms.insert(fi + 1, t.clone());
                        prior_end += 1;
                    } else {
                        eq_terms.push(t.clone());
                    }
                }
            }
        }
        out.extend(eq_terms);
        out.extend(eq_cons_terms);
    }
    out
}

/// The text and the stars of a statistic of the coefficient `term`.
fn format_cell_parts(
    model: &ModelSnapshot,
    term: &str,
    cell: &Cell,
    fmt: NumFmt,
    style: &RenderStyle,
) -> (String, String) {
    let blank = || (String::new(), String::new());
    let has = |name: &str| model.extra_matrices.contains_key(name);
    let is_blank = |name: &str| {
        let key = (name.to_string(), term.to_string());
        model.extra_matrix_blank.contains(&key)
    };
    let stat = match cell.stat.as_str() {
        "z" if !has("z") => "t",
        stat => stat,
    };
    if stat == "z" || !is_own_stat(stat) {
        let own = model.extra_matrices.get(stat).and_then(|m| m.get(term));
        let Some(&value) = own.filter(|_| !is_blank(stat)) else {
            return blank();
        };
        let own_p = || model.extra_matrices.get("p").and_then(|m| m.get(term));
        let p = model.params.get(term).map(|x| &x.3).or_else(own_p);
        return with_marks(value, p.copied().unwrap_or(f64::NAN), cell, fmt, style);
    }
    let Some(&(b, se, t, p)) = model.params.get(term) else {
        return blank();
    };
    let is_starred_blank = || (String::new(), style.stars_for(cell.star, p));
    let is_ci = stat.starts_with("ci");
    let is_missing = is_blank(if is_ci { "b" } else { stat })
        || matches!(stat, "se" | "t" | "p") && !has(stat) && is_blank("b");
    if is_missing {
        return match stat {
            "beta" => is_starred_blank(),
            _ => blank(),
        };
    }
    let is_flagged = || {
        model
            .omitted
            .iter()
            .chain(&model.base)
            .any(|own| own == term)
    };
    if let Some(label) = style.dropped.as_ref().filter(|_| is_flagged()) {
        return match stat {
            "b" => (label.clone(), String::new()),
            _ => blank(),
        };
    }
    let sources: &[&str] = match stat {
        "t" => &["t", "se"],
        "p" => &["p", "t", "se"],
        _ => &["se"],
    };
    let needs_v = !matches!(stat, "b" | "beta");
    if needs_v && !model.has_v && !sources.iter().any(|name| has(name)) {
        return blank();
    }
    let transformed = model.transformed.get(term);
    let eform = model.eform && !model.has_transform;
    let value = match stat {
        "b" => match transformed.filter(|_| b.is_finite()) {
            Some(own) => own.b.unwrap_or(f64::NAN),
            None if eform => b.exp(),
            None => b,
        },
        "beta" => match model.extra_matrices.get("beta").and_then(|m| m.get(term)) {
            Some(&beta) => beta,
            None => return is_starred_blank(),
        },
        "se" => match transformed.filter(|_| b.is_finite() && se.is_finite()) {
            Some(own) => own.se.unwrap_or(f64::NAN),
            None if eform => b.exp() * se,
            None => se,
        },
        "t" => t,
        "p" => p,
        _ => {
            let crit = ci_critical_value(model.df_r, style.ci_level());
            let limits = match transformed.and_then(|own| own.ci) {
                Some((low, high)) => [low, high].map(|limit| limit.unwrap_or(f64::NAN)),
                None => {
                    // An omitted coefficient has no standard error.
                    let half = if b == 0.0 && se.is_nan() {
                        0.0
                    } else {
                        crit * se
                    };
                    let limits = [b - half, b + half];
                    if eform { limits.map(f64::exp) } else { limits }
                }
            };
            let [low, high] = limits.map(|limit| style.fmt_num(limit, fmt));
            let text = match stat {
                "ci_l" => low,
                "ci_u" => high,
                _ => format!("{low}{}{high}", cell.ci_sep.as_deref().unwrap_or(",")),
            };
            return in_par(text, p, cell, style);
        }
    };
    with_marks(value, p, cell, fmt, style)
}

fn with_marks(
    value: f64,
    p: f64,
    cell: &Cell,
    fmt: NumFmt,
    style: &RenderStyle,
) -> (String, String) {
    let value = if cell.scope.abs { value.abs() } else { value };
    in_par(style.fmt_num(value, fmt), p, cell, style)
}

fn in_par(text: String, p: f64, cell: &Cell, style: &RenderStyle) -> (String, String) {
    let text = match &cell.par {
        Some((open, close)) => format!("{open}{text}{close}"),
        None => text,
    };
    (text, style.stars_for(cell.star, p))
}

/// The name of a coefficient in each block of the table, as `keep()` and `drop()` see it.
fn coef_keys(models: &[ModelSnapshot], term: &str) -> Vec<String> {
    let own_eq = |m: &ModelSnapshot| m.term_eqs.get(term).cloned();
    let eq = models.iter().find_map(own_eq).unwrap_or_default();
    let label = term_label(term);
    let label = label.split_once(':').map_or(label, |(_, name)| name);
    models
        .iter()
        .map(|m| match m.unstack_eq.as_ref().unwrap_or(&eq) {
            // The unnamed equation, `_` among others.
            eq if matches!(eq.as_str(), "" | "_") => label.to_string(),
            eq => format!("{eq}:{label}"),
        })
        .collect()
}

/// The rows of `cells()` printed for the coefficient `terms[t_idx]`: for each block of the table
/// the text and the stars of its cells.
fn coef_rows(
    models: &[ModelSnapshot],
    terms: &[String],
    t_idx: usize,
    cells_grid: &[Vec<Cell>],
    style: &RenderStyle,
) -> PrintedRows {
    let term = &terms[t_idx];
    let leaf = |block: usize, cell: &Cell| {
        let fmt = cell.fmt_at(t_idx);
        let (text, stars) = format_cell_parts(&models[block], term, cell, fmt, style);
        if text.is_empty() {
            (cell.scope.vacant.clone(), stars)
        } else {
            (text, stars)
        }
    };
    let keys = coef_keys(models, term);
    style.layout.print(cells_grid, &keys, " ", leaf)
}

/// The text and the stars of a statistic below the coefficients in each column of the table. With
/// `layout()` a model has several, side by side in its columns.
fn stat_row(models: &[ModelSnapshot], row: &StatRow, style: &RenderStyle) -> Vec<(String, String)> {
    let mut out = Vec::with_capacity(style.layout.total());
    let mut first = 0;
    for &span in &style.spans {
        let m = &models[first];
        first += span;
        let p = m.scalars.get("p").copied().unwrap_or(f64::NAN);
        let text = |name: &str, fmt: Option<NumFmt>| match m.scalars.get(name) {
            Some(&value) if row.default_obs => fmt_num(value, fmt.unwrap_or_default()),
            Some(&value) => style.fmt_num(value, fmt.unwrap_or_default()),
            None => m.macros.get(name).cloned().unwrap_or_default(),
        };
        let mut cols = 0..;
        let mut cell = |_| {
            let (text, has_star) = row.cell(cols.next().unwrap_or(0), text);
            (text, style.stars_for(has_star, p))
        };
        out.extend((first - span..first).flat_map(|b| style.layout.cells(b, &mut cell)));
    }
    out
}

/// Black-box Stata 19.5 (`esttab`/`estout, unstack`): return the per-column equation title row
/// when `unstack` is enabled, `eqlabels(none)` is not set, and at least one column carries an
/// explicit equation name (translating through variable labels under `label` and emitting `"_"`
/// for an unnamed single-equation model alongside named equations).
fn unstack_eq_titles(models: &[ModelSnapshot], style: &RenderStyle) -> Option<Vec<String>> {
    if !style.unstack || style.eqlabels_none || style.eqs.iter().all(String::is_empty) {
        return None;
    }
    let raw: Vec<&str> = models
        .iter()
        .map(|m| {
            m.unstack_eq
                .as_deref()
                .or_else(|| {
                    m.terms
                        .iter()
                        .find_map(|t| m.term_eqs.get(t).map(String::as_str))
                        .filter(|e| !e.is_empty())
                })
                .unwrap_or("")
        })
        .collect();
    let place = |eq: &str| style.eqs.iter().position(|own| own == eq);
    let titles = raw
        .iter()
        .map(|eq| style.eq_title(place(eq), eq).to_string());
    Some(titles.collect())
}

fn render_estout_tab(
    models: &[ModelSnapshot],
    terms: &[String],
    cells_grid: &[Vec<Cell>],
    style: &RenderStyle,
) -> String {
    let delims = Delims::new(style);
    let layout = &style.layout;
    let stub = |s: &str| match style.varwidth {
        Some(w) => abbrev_row_label(s, w, style.abbreviates(), &style.dataset_vars),
        None => s.to_string(),
    };
    let mut lines = Vec::new();
    match &style.prehead {
        Some(pre) => lines.extend(pre.iter().cloned()),
        None => lines.extend(style.title.clone()),
    }
    lines.extend(style.model_group_lines(&delims));

    if style.has_numbers() {
        let mut numbers = Vec::with_capacity(layout.total());
        for i in 0..style.spans.len() {
            numbers.push(style.number_text(i + 1));
            if !style.mlabels_span {
                numbers.resize(numbers.len() + layout.model_width(i) - 1, String::new());
            }
        }
        lines.push(delims.row("", &numbers));
    }

    // Row 1: model titles (honoring `mlabels(...)` / `mlabels(none)`), padded across cols.
    if !style.nomtitles {
        let mut h1 = Vec::with_capacity(layout.total());
        let mut offset = 0usize;
        for (i, &span) in style.spans.iter().enumerate() {
            let m = &models[offset];
            let width = layout.model_width(i);
            h1.push(style.with_affixes(&style.title_of(i, m), width));
            if !style.mlabels_span {
                h1.resize(h1.len() + width - 1, String::new());
            }
            offset += span;
        }
        let lhs = style.mlabels_lhs.as_deref().unwrap_or("");
        lines.push(delims.row(&stub(lhs), &h1));
    }

    if let Some(eq_titles) = unstack_eq_titles(models, style) {
        let mut eq_row = Vec::with_capacity(layout.total());
        for (b, eq) in eq_titles.into_iter().enumerate() {
            eq_row.push(eq);
            for _ in 1..layout.width(b) {
                eq_row.push(String::new());
            }
        }
        lines.push(delims.row("", &eq_row));
    }

    // Row 2: cell stat headers (`b/se` or `b\tse`).
    if let Some(labels) = style.column_labels(cells_grid) {
        let columns = (0..models.len()).flat_map(|b| layout.cols(b));
        let labels: Vec<_> = columns.map(|&col| labels[col].clone()).collect();
        lines.push(delims.row("", &labels));
    }
    if let Some(post) = &style.posthead {
        lines.extend(post.iter().cloned());
    }

    let term_eq_for = |term: &str| -> Option<&str> {
        models
            .iter()
            .find_map(|m| m.term_eqs.get(term).map(String::as_str))
            .filter(|e| !e.is_empty())
    };
    let distinct_eqs: std::collections::BTreeSet<&str> =
        terms.iter().filter_map(|t| term_eq_for(t)).collect();
    let emit_eq_headers = !style.unstack && !style.eqlabels_none && !distinct_eqs.is_empty();
    let mut headings = 0..;
    let mut current_eq: Option<&str> = None;
    for (t_idx, term) in terms.iter().enumerate() {
        if emit_eq_headers
            && let Some(eq) = term_eq_for(term)
            && current_eq != Some(eq)
        {
            let title = stub(style.eq_title(headings.next(), eq));
            lines.push(delims.row(&title, &vec![String::new(); layout.total()]));
            current_eq = Some(eq);
        }
        let refcat_row = style
            .refcat
            .as_ref()
            .and_then(|rc| rc.row(term_label(term)));
        let emit_refcat = |title: &str, text: &str, out: &mut Vec<String>| {
            let mut vals = Vec::with_capacity(layout.total());
            for (b, m) in models.iter().enumerate() {
                vals.push(if refcat_applies_to_model(models, m, term, style.unstack) {
                    text.to_string()
                } else {
                    String::new()
                });
                for _ in 1..layout.width(b) {
                    vals.push(String::new());
                }
            }
            out.push(delims.row(&stub(title), &vals));
        };
        if let Some((title, text, false)) = refcat_row {
            emit_refcat(title, text, &mut lines);
        }
        for (r_idx, blocks) in coef_rows(models, terms, t_idx, cells_grid, style)
            .into_iter()
            .enumerate()
        {
            let label = match r_idx {
                0 => stub(&style.row_label(term)),
                _ => String::new(),
            };
            let cells = blocks.iter().flatten().map(|(n, s)| (&n[..], &s[..]));
            lines.push(delims.starred_row(&label, cells));
        }
        if let Some((title, text, true)) = refcat_row {
            emit_refcat(title, text, &mut lines);
        }
    }

    for (ind_lbl, texts) in &style.indicators {
        let mut vals = Vec::with_capacity(layout.total());
        for (b, t) in texts.iter().enumerate() {
            vals.push(t.clone());
            vals.extend(std::iter::repeat_n(String::new(), layout.width(b) - 1));
        }
        lines.push(delims.row(&stub(ind_lbl), &vals));
    }

    if let Some(pre) = &style.prefoot {
        lines.extend(pre.iter().cloned());
    }
    for row in &style.stats {
        let cells = stat_row(models, row, style);
        let cells = cells.iter().map(|(n, s)| (&n[..], &s[..]));
        lines.push(delims.starred_row(&stub(row.label()), cells));
    }
    lines.extend(style.postfoot.iter().flatten().cloned());
    lines.extend(style.below.iter().cloned());

    lines.join("\n") + "\n"
}

/// How the rows of a delimited table are written: `begin`, the fields with `sep` between them, `end`.
struct Delims<'a> {
    begin: &'static str,
    sep: &'a str,
    end: &'static str,
    /// `varwidth()`, without which the names of the rows are as long as they are.
    label_width: usize,
    /// With `modelwidth()`, the room for the number and for the stars in the columns.
    widths: Vec<(usize, usize)>,
}

impl<'a> Delims<'a> {
    /// `delimiter()` takes the place of `sep`, for `.csv` with the quotes around it.
    fn new(style: &'a RenderStyle) -> Self {
        let (begin, sep, end) = match (style.format, style.plain) {
            (Format::Csv, false) => ("=\"", "\",=\"", "\""),
            (Format::Csv, true) => ("\"", "\",\"", "\""),
            _ => ("", "\t", ""),
        };
        let sep = style.delimiter.as_deref().unwrap_or(sep);
        let widths = match style.modelwidth() {
            None => Vec::new(),
            Some(_) if style.layout.total() > 0 => style.widths(),
            Some(_) => style.num_widths().into_iter().map(|w| (w, 0)).collect(),
        };
        Delims {
            begin,
            sep,
            end,
            label_width: style.varwidth.unwrap_or(0),
            widths,
        }
    }

    /// The columns of a table of fixed width.
    fn fixed(label_width: usize, widths: Vec<(usize, usize)>) -> Self {
        Delims {
            begin: "",
            sep: " ",
            end: "",
            label_width,
            widths,
        }
    }

    /// The room for the number and for the stars in column `i`.
    fn width(&self, i: usize) -> (usize, usize) {
        match self.widths.len() {
            0 => (0, 0),
            count => self.widths[i % count],
        }
    }

    fn field(&self, i: usize, text: &str, stars: &str) -> String {
        let (number, room) = self.width(i);
        format!("{text:>number$}{stars:<room$}")
    }

    fn text(&self, text: &str) -> String {
        format!("{}{text}{}", self.begin, self.end)
    }

    fn row(&self, label: &str, fields: &[String]) -> String {
        self.starred_row(label, fields.iter().map(|text| (text.as_str(), "")))
    }

    /// A row of texts, each with its stars.
    fn starred_row<'f>(
        &self,
        label: &str,
        fields: impl Iterator<Item = (&'f str, &'f str)>,
    ) -> String {
        let fields = fields.enumerate();
        let fields: Vec<String> = fields
            .map(|(i, (t, stars))| self.field(i, t, stars))
            .collect();
        let label = format!("{label:<0$}", self.label_width);
        self.text(&format!("{label}{}{}", self.sep, fields.join(self.sep)))
    }
}

/// `esttab` with delimited fields: `csv` and `tab`.
fn render_delimited(
    delims: &Delims,
    models: &[ModelSnapshot],
    terms: &[String],
    cells_grid: &[Vec<Cell>],
    style: &RenderStyle,
) -> String {
    let show_gaps = style.has_gaps;
    let coef_gaps = show_gaps && !style.closes_gaps();
    let layout = &style.layout;
    // A text in the first of `width` fields.
    let spread =
        |text: String, width: usize| std::iter::once(text).chain((1..width).map(|_| String::new()));
    let over_blocks = |texts: Vec<String>| -> Vec<String> {
        let texts = texts.into_iter().enumerate();
        texts
            .flat_map(|(b, t)| spread(t, layout.width(b)))
            .collect()
    };
    let over_models = |texts: Vec<String>| -> Vec<String> {
        if style.mlabels_span {
            return texts;
        }
        let texts = texts.into_iter().enumerate();
        (texts.flat_map(|(i, t)| spread(t, layout.model_width(i)))).collect()
    };
    let mut lines = Vec::new();
    if let Some(pre) = &style.prehead {
        lines.extend(pre.iter().cloned());
    } else {
        lines.extend(style.page_line().map(|line| delims.text(&line)));
        lines.extend(style.title.iter().map(|title| delims.text(title)));
        if show_gaps {
            lines.push(String::new());
        }
    }

    lines.extend(style.model_group_lines(delims));
    if style.has_numbers() {
        let numbers = 1..=style.spans.len();
        let numbers = numbers.map(|n| style.number_text(n)).collect();
        lines.push(delims.row("", &over_models(numbers)));
    }
    if !style.nomtitles {
        let mut titles = Vec::with_capacity(style.spans.len());
        let mut offset = 0usize;
        for (i, &span) in style.spans.iter().enumerate() {
            let m = &models[offset];
            titles.push(style.with_affixes(&style.title_of(i, m), layout.model_width(i)));
            offset += span;
        }
        let lhs = style.mlabels_lhs.as_deref().unwrap_or("");
        lines.push(delims.row(lhs, &over_models(titles)));
    }
    if let Some(eq_titles) = unstack_eq_titles(models, style) {
        lines.push(delims.row("", &over_blocks(eq_titles)));
    }
    if let Some(labels) = style.column_labels(cells_grid) {
        let columns = (0..models.len()).flat_map(|b| layout.cols(b));
        let labels: Vec<_> = columns.map(|&col| labels[col].clone()).collect();
        lines.push(delims.row("", &labels));
    }
    if let Some(post) = &style.posthead {
        lines.extend(post.iter().cloned());
    } else if show_gaps {
        lines.push(String::new());
    }

    let term_eq_for = |term: &str| -> Option<&str> {
        models
            .iter()
            .find_map(|m| m.term_eqs.get(term).map(String::as_str))
            .filter(|e| !e.is_empty())
    };
    let emit_eq_headers =
        !style.unstack && !style.eqlabels_none && terms.iter().any(|t| term_eq_for(t).is_some());
    let mut headings = 0..;
    let mut current_eq: Option<&str> = None;
    for (t_idx, term) in terms.iter().enumerate() {
        if emit_eq_headers
            && let Some(eq) = term_eq_for(term)
            && current_eq != Some(eq)
        {
            if show_gaps && !coef_gaps && current_eq.is_some() {
                lines.push(String::new());
            }
            let title = style.eq_title(headings.next(), eq);
            lines.push(delims.row(title, &vec![String::new(); layout.total()]));
            current_eq = Some(eq);
        }
        let refcat = style.refcat.as_ref();
        let refcat = refcat.and_then(|rc| rc.row(term_label(term)));
        let refcat = refcat.map(|(title, text, below)| {
            let text_of = |m| match refcat_applies_to_model(models, m, term, style.unstack) {
                true => text.to_string(),
                false => String::new(),
            };
            let texts = models.iter().map(text_of).collect();
            (delims.row(title, &over_blocks(texts)), below)
        });
        if let Some((row, false)) = &refcat {
            lines.push(row.clone());
            if coef_gaps {
                lines.push(String::new());
            }
        }
        let rows = coef_rows(models, terms, t_idx, cells_grid, style);
        for (r_idx, blocks) in rows.into_iter().enumerate() {
            let label = match r_idx {
                0 => style.row_label(term),
                _ => String::new(),
            };
            let cells = blocks.iter().flatten().map(|(n, s)| (&n[..], &s[..]));
            lines.push(delims.starred_row(&label, cells));
        }
        if let Some((row, true)) = refcat {
            if coef_gaps {
                lines.push(String::new());
            }
            lines.push(row);
        }
        if coef_gaps && t_idx + 1 < terms.len() {
            lines.push(String::new());
        }
    }
    for (label, texts) in &style.indicators {
        if coef_gaps && !terms.is_empty() {
            lines.push(String::new());
        }
        lines.push(delims.row(label, &over_blocks(texts.clone())));
    }

    if let Some(pre) = &style.prefoot {
        lines.extend(pre.iter().cloned());
    }
    if style.opens_stats && show_gaps {
        lines.push(String::new());
    }
    for row in &style.stats {
        let cells = stat_row(models, row, style);
        let cells = cells.iter().map(|(n, s)| (&n[..], &s[..]));
        lines.push(delims.starred_row(row.label(), cells));
    }

    if let Some(post) = &style.postfoot {
        lines.extend(post.iter().cloned());
    } else {
        if show_gaps {
            lines.push(String::new());
        }
        lines.extend(style.below.iter().map(|note| delims.text(note)));
        if style.page_stamp.is_some() {
            lines.push(String::new());
        }
    }

    lines.join("\n") + "\n"
}

/// Fixed-width `esttab, plain` format (no rules, no blank lines, no notes, model names + `b/t`).
fn render_plain_fixed(
    models: &[ModelSnapshot],
    terms: &[String],
    cells_grid: &[Vec<Cell>],
    style: &RenderStyle,
) -> String {
    let var_w = style.label_width();
    let layout = &style.layout;
    let widths = style.widths();
    let cell_w = |b: usize, i: usize| widths[layout.start(b) + i];
    let model_w_at = |b: usize| -> usize {
        let widths = (0..layout.width(b)).map(|i| cell_w(b, i));
        widths.map(|(num, stars)| 1 + num + stars).sum()
    };

    let total_w = var_w + (0..models.len()).map(&model_w_at).sum::<usize>();
    let gaps = style.has_gaps;
    let rule = match style.lines {
        Some(true) => Some("-".repeat(total_w)),
        _ => gaps.then(String::new),
    };
    let mut lines = Vec::new();
    if let Some(pre) = &style.prehead {
        lines.extend(pre.iter().cloned());
    } else {
        lines.extend(style.page_line());
        lines.extend(style.title.clone());
        lines.extend(rule.clone());
    }
    lines.extend(style.model_group_lines(&Delims::fixed(var_w, widths.clone())));
    if style.has_numbers() {
        let mut row = " ".repeat(var_w);
        let mut offset = 0usize;
        for (i, &span) in style.spans.iter().enumerate() {
            let (nw0, _) = cell_w(offset, 0);
            let width: usize = (offset..offset + span).map(&model_w_at).sum();
            let number = format!(" {:>nw0$}", style.number_text(i + 1));
            row.push_str(&format!("{number:<width$}"));
            offset += span;
        }
        lines.push(row);
    }
    if !style.nomtitles {
        let lhs = abbrev_row_label(
            style.mlabels_lhs.as_deref().unwrap_or(""),
            var_w,
            style.abbreviates(),
            &style.dataset_vars,
        );
        let mut h1 = format!("{lhs:<var_w$}");
        let mut offset = 0usize;
        for (i, &span) in style.spans.iter().enumerate() {
            let m = &models[offset];
            let span_total_w: usize = (offset..offset + span).map(&model_w_at).sum();
            let (nw0, sw0) = cell_w(offset, 0);
            let base_title = style.title_of(i, m);
            if style.mlabels_span {
                let span_w = span_total_w - 1;
                let abbr = abbrev_row_label(
                    &base_title,
                    span_w,
                    style.abbreviates(),
                    &style.dataset_vars,
                );
                let title = style.with_affixes(&abbr, layout.model_width(i));
                h1.push(' ');
                h1.push_str(&format!("{title:<span_w$}"));
            } else {
                let abbr =
                    abbrev_row_label(&base_title, nw0, style.abbreviates(), &style.dataset_vars);
                let title = style.with_affixes(&abbr, layout.model_width(i));
                h1.push(' ');
                h1.push_str(&format!("{title:>nw0$}{:<sw0$}", ""));
                let rest_w = span_total_w - (1 + nw0 + sw0);
                if rest_w > 0 {
                    h1.push_str(&" ".repeat(rest_w));
                }
            }
            offset += span;
        }
        lines.push(h1);
    }
    if let Some(eq_titles) = unstack_eq_titles(models, style) {
        let mut eq_line = format!("{:<var_w$}", "");
        for (mi, eq) in eq_titles.into_iter().enumerate() {
            let (nw0, sw0) = cell_w(mi, 0);
            let mw = model_w_at(mi);
            let hdr = abbrev_row_label(&eq, nw0, style.abbreviates(), &style.dataset_vars);
            eq_line.push(' ');
            eq_line.push_str(&format!("{hdr:>nw0$}{:<sw0$}", ""));
            let rest_w = mw - (1 + nw0 + sw0);
            if rest_w > 0 {
                eq_line.push_str(&" ".repeat(rest_w));
            }
        }
        lines.push(eq_line);
    }
    if let Some(labels) = style.column_labels(cells_grid) {
        let mut h2 = format!("{:<var_w$}", "");
        for mi in 0..models.len() {
            for (i, &col_idx) in layout.cols(mi).iter().enumerate() {
                let lbl = &labels[col_idx];
                let (nw, sw) = cell_w(mi, i);
                h2.push(' ');
                h2.push_str(&format!("{lbl:>nw$}{:<sw$}", ""));
            }
        }
        lines.push(h2);
    }
    match &style.posthead {
        Some(post) => lines.extend(post.iter().cloned()),
        None => lines.extend(rule.clone()),
    }

    let term_eq_for = |term: &str| -> Option<&str> {
        models
            .iter()
            .find_map(|m| m.term_eqs.get(term).map(String::as_str))
            .filter(|e| !e.is_empty())
    };
    let distinct_eqs: std::collections::BTreeSet<&str> =
        terms.iter().filter_map(|t| term_eq_for(t)).collect();
    let emit_eq_headers = !style.unstack && !style.eqlabels_none && !distinct_eqs.is_empty();
    let mut headings = 0..;
    let mut current_eq: Option<&str> = None;
    for (t_idx, term) in terms.iter().enumerate() {
        if emit_eq_headers
            && let Some(eq) = term_eq_for(term)
            && current_eq != Some(eq)
        {
            if current_eq.is_some() && style.eqlines.unwrap_or(true) {
                lines.extend(rule.clone());
            } else if current_eq.is_some() && gaps {
                lines.push(String::new());
            }
            let disp_eq = abbrev_row_label(
                style.eq_title(headings.next(), eq),
                var_w,
                style.abbreviates(),
                &style.dataset_vars,
            );
            lines.push(format!("{disp_eq:<total_w$}"));
            current_eq = Some(eq);
        }
        let refcat_row = style
            .refcat
            .as_ref()
            .and_then(|rc| rc.row(term_label(term)));
        let emit_refcat = |title: &str, text: &str, out: &mut Vec<String>| {
            let disp_title =
                abbrev_row_label(title, var_w, style.abbreviates(), &style.dataset_vars);
            let mut line = format!("{disp_title:<var_w$}");
            for (mi, m) in models.iter().enumerate() {
                let (nw0, sw0) = cell_w(mi, 0);
                let mw = model_w_at(mi);
                let cell_txt = if refcat_applies_to_model(models, m, term, style.unstack) {
                    text
                } else {
                    ""
                };
                line.push(' ');
                line.push_str(&format!("{cell_txt:>nw0$}{:<sw0$}", ""));
                let rest_w = mw - (1 + nw0 + sw0);
                if rest_w > 0 {
                    line.push_str(&" ".repeat(rest_w));
                }
            }
            out.push(line);
        };
        if let Some((title, text, false)) = refcat_row {
            emit_refcat(title, text, &mut lines);
        }
        for (r_idx, blocks) in coef_rows(models, terms, t_idx, cells_grid, style)
            .into_iter()
            .enumerate()
        {
            let label = if r_idx == 0 {
                let raw = style.row_label(term);
                abbrev_row_label(&raw, var_w, style.abbreviates(), &style.dataset_vars)
            } else {
                String::new()
            };
            let mut line = format!("{label:<var_w$}");
            for (b, cells) in blocks.iter().enumerate() {
                for (i, (n, s)) in cells.iter().enumerate() {
                    let (nw, sw) = cell_w(b, i);
                    line.push_str(&format!(" {n:>nw$}{s:<sw$}"));
                }
            }
            lines.push(line);
        }
        if let Some((title, text, true)) = refcat_row {
            emit_refcat(title, text, &mut lines);
        }
        // Before another equation there is a rule.
        let next = terms.get(t_idx + 1);
        if gaps
            && !style.closes_gaps()
            && next.is_some_and(|next| !emit_eq_headers || term_eq_for(next) == term_eq_for(term))
        {
            lines.push(String::new());
        }
    }

    for (ind_lbl, texts) in &style.indicators {
        let disp_lbl = abbrev_row_label(ind_lbl, var_w, style.abbreviates(), &style.dataset_vars);
        let mut line = format!("{disp_lbl:<var_w$}");
        for (mi, t) in texts.iter().enumerate() {
            let (nw0, sw0) = cell_w(mi, 0);
            let mw = model_w_at(mi);
            line.push(' ');
            line.push_str(&format!("{t:>nw0$}{:<sw0$}", ""));
            let rest_w = mw - (1 + nw0 + sw0);
            if rest_w > 0 {
                line.push_str(&" ".repeat(rest_w));
            }
        }
        lines.push(line);
    }

    if let Some(pre) = &style.prefoot {
        lines.extend(pre.iter().cloned());
    }
    if style.opens_stats {
        lines.extend(rule.clone());
    }
    for row in &style.stats {
        let label = abbrev_row_label(row.label(), var_w, style.abbreviates(), &style.dataset_vars);
        let mut line = format!("{label:<var_w$}");
        let widths = (0..models.len()).flat_map(|b| (0..layout.width(b)).map(move |i| (b, i)));
        for ((b, i), (n, s)) in widths.zip(stat_row(models, row, style)) {
            let (nw, sw) = cell_w(b, i);
            line.push_str(&format!(" {n:>nw$}{s:<sw$}"));
        }
        lines.push(line);
    }

    if let Some(post) = &style.postfoot {
        lines.extend(post.iter().cloned());
    } else {
        lines.extend(rule);
        lines.extend(style.below.iter().cloned());
        lines.extend(style.page_stamp.iter().map(|_| String::new()));
    }

    lines.join("\n") + "\n"
}

fn render_fixed(
    models: &[ModelSnapshot],
    terms: &[String],
    cells_grid: &[Vec<Cell>],
    style: &RenderStyle,
) -> String {
    let var_w = style.label_width();
    let layout = &style.layout;
    let widths = style.widths();
    let show_gaps = style.has_gaps;
    let coef_gaps = show_gaps && !style.closes_gaps();
    // Where a table with gaps has no lines, it has blank ones.
    let lined = style.lines.unwrap_or(true);
    let show_rules = lined || show_gaps;
    let cell_w = |b: usize, i: usize| widths[layout.start(b) + i];
    let model_w_at = |b: usize| -> usize {
        let widths = (0..layout.width(b)).map(|i| cell_w(b, i));
        widths.map(|(num, stars)| 1 + num + stars).sum()
    };
    let total_w = var_w + (0..models.len()).map(&model_w_at).sum::<usize>();
    let rule = if lined {
        "-".repeat(total_w)
    } else {
        String::new()
    };

    let mut lines = Vec::new();
    if let Some(pre) = &style.prehead {
        lines.extend(pre.iter().cloned());
    } else {
        lines.extend(style.page_line());
        lines.extend(style.title.clone());
        if show_rules {
            lines.push(rule.clone());
        }
    }

    lines.extend(style.model_group_lines(&Delims::fixed(var_w, widths.clone())));
    if style.has_numbers() {
        let mut h1 = format!("{:<var_w$}", "");
        let mut offset = 0usize;
        for (i, &span) in style.spans.iter().enumerate() {
            let span_total_w: usize = (offset..offset + span).map(&model_w_at).sum();
            let (nw0, sw0) = cell_w(offset, 0);
            let num_s = style.number_text(i + 1);
            if style.mlabels_span {
                let span_w = span_total_w.saturating_sub(1);
                h1.push(' ');
                h1.push_str(&format!("{num_s:<span_w$}"));
            } else {
                h1.push(' ');
                h1.push_str(&format!("{num_s:>nw0$}{:<sw0$}", ""));
                let rest_w = span_total_w - (1 + nw0 + sw0);
                if rest_w > 0 {
                    h1.push_str(&" ".repeat(rest_w));
                }
            }
            offset += span;
        }
        lines.push(h1);
    }
    if !style.nomtitles {
        let lhs = abbrev_row_label(
            style.mlabels_lhs.as_deref().unwrap_or(""),
            var_w,
            style.abbreviates(),
            &style.dataset_vars,
        );
        let mut h2 = format!("{lhs:<var_w$}");
        let mut offset = 0usize;
        for (i, &span) in style.spans.iter().enumerate() {
            let m = &models[offset];
            let span_total_w: usize = (offset..offset + span).map(&model_w_at).sum();
            let (nw0, sw0) = cell_w(offset, 0);
            let base_title = style.title_of(i, m);
            if style.mlabels_span {
                let span_w = span_total_w.saturating_sub(1);
                let abbr = abbrev_row_label(
                    &base_title,
                    span_w,
                    style.abbreviates(),
                    &style.dataset_vars,
                );
                let title = style.with_affixes(&abbr, layout.model_width(i));
                h2.push(' ');
                h2.push_str(&format!("{title:<span_w$}"));
            } else {
                let abbr =
                    abbrev_row_label(&base_title, nw0, style.abbreviates(), &style.dataset_vars);
                let title = style.with_affixes(&abbr, layout.model_width(i));
                h2.push(' ');
                h2.push_str(&format!("{title:>nw0$}{:<sw0$}", ""));
                let rest_w = span_total_w - (1 + nw0 + sw0);
                if rest_w > 0 {
                    h2.push_str(&" ".repeat(rest_w));
                }
            }
            offset += span;
        }
        lines.push(h2);
    }
    if let Some(eq_titles) = unstack_eq_titles(models, style) {
        let mut eq_line = format!("{:<var_w$}", "");
        for (mi, eq) in eq_titles.into_iter().enumerate() {
            let (nw0, sw0) = cell_w(mi, 0);
            let mw = model_w_at(mi);
            let hdr = abbrev_row_label(&eq, nw0, style.abbreviates(), &style.dataset_vars);
            eq_line.push(' ');
            eq_line.push_str(&format!("{hdr:>nw0$}{:<sw0$}", ""));
            let rest_w = mw - (1 + nw0 + sw0);
            if rest_w > 0 {
                eq_line.push_str(&" ".repeat(rest_w));
            }
        }
        lines.push(eq_line);
    }
    if let Some(labels) = style.column_labels(cells_grid) {
        let mut h3 = format!("{:<var_w$}", "");
        for mi in 0..models.len() {
            for (i, &hi) in layout.cols(mi).iter().enumerate() {
                let lbl = &labels[hi];
                let (nw, sw) = cell_w(mi, i);
                h3.push(' ');
                h3.push_str(&format!("{lbl:>nw$}{:<sw$}", ""));
            }
        }
        lines.push(h3);
    }
    if let Some(post) = &style.posthead {
        lines.extend(post.iter().cloned());
    } else if show_rules {
        lines.push(rule.clone());
    }

    let term_eq_for = |term: &str| -> Option<&str> {
        models
            .iter()
            .find_map(|m| m.term_eqs.get(term).map(String::as_str))
            .filter(|e| !e.is_empty())
    };
    let distinct_eqs: std::collections::BTreeSet<&str> =
        terms.iter().filter_map(|t| term_eq_for(t)).collect();
    let emit_eq_headers = !style.unstack && !style.eqlabels_none && !distinct_eqs.is_empty();
    let mut headings = 0..;
    let mut current_eq: Option<&str> = None;
    for (t_idx, term) in terms.iter().enumerate() {
        if emit_eq_headers
            && let Some(eq) = term_eq_for(term)
            && current_eq != Some(eq)
        {
            if current_eq.is_some() && show_rules && style.eqlines.unwrap_or(true) {
                lines.push(rule.clone());
            } else if current_eq.is_some() && show_gaps {
                lines.push(String::new());
            }
            let disp_eq = abbrev_row_label(
                style.eq_title(headings.next(), eq),
                var_w,
                style.abbreviates(),
                &style.dataset_vars,
            );
            lines.push(format!("{disp_eq:<total_w$}"));
            current_eq = Some(eq);
        }
        let refcat_row = style
            .refcat
            .as_ref()
            .and_then(|rc| rc.row(term_label(term)));
        let emit_refcat = |title: &str, text: &str, out: &mut Vec<String>| {
            let disp_title =
                abbrev_row_label(title, var_w, style.abbreviates(), &style.dataset_vars);
            let mut line = format!("{disp_title:<var_w$}");
            for (mi, m) in models.iter().enumerate() {
                let (nw0, sw0) = cell_w(mi, 0);
                let mw = model_w_at(mi);
                let cell_txt = if refcat_applies_to_model(models, m, term, style.unstack) {
                    text
                } else {
                    ""
                };
                line.push(' ');
                line.push_str(&format!("{cell_txt:>nw0$}{:<sw0$}", ""));
                let rest_w = mw - (1 + nw0 + sw0);
                if rest_w > 0 {
                    line.push_str(&" ".repeat(rest_w));
                }
            }
            out.push(line);
        };
        if let Some((title, text, false)) = refcat_row {
            emit_refcat(title, text, &mut lines);
            if coef_gaps {
                lines.push(String::new());
            }
        }
        for (r_idx, blocks) in coef_rows(models, terms, t_idx, cells_grid, style)
            .into_iter()
            .enumerate()
        {
            let label = if r_idx == 0 {
                let raw = style.row_label(term);
                abbrev_row_label(&raw, var_w, style.abbreviates(), &style.dataset_vars)
            } else {
                String::new()
            };
            let mut line = format!("{label:<var_w$}");
            for (b, cells) in blocks.iter().enumerate() {
                for (i, (n, s)) in cells.iter().enumerate() {
                    let (nw, sw) = cell_w(b, i);
                    line.push_str(&format!(" {n:>nw$}{s:<sw$}"));
                }
            }
            lines.push(line);
        }
        if let Some((title, text, true)) = refcat_row {
            if coef_gaps {
                lines.push(String::new());
            }
            emit_refcat(title, text, &mut lines);
        }
        let next_same_eq = terms
            .get(t_idx + 1)
            .is_some_and(|next| term_eq_for(next) == current_eq);
        if coef_gaps && t_idx + 1 < terms.len() && (!emit_eq_headers || next_same_eq) {
            lines.push(String::new());
        }
    }
    for (ind_lbl, texts) in &style.indicators {
        if coef_gaps && !terms.is_empty() {
            lines.push(String::new());
        }
        let disp_lbl = abbrev_row_label(ind_lbl, var_w, style.abbreviates(), &style.dataset_vars);
        let mut line = format!("{disp_lbl:<var_w$}");
        for (mi, t) in texts.iter().enumerate() {
            let (nw0, sw0) = cell_w(mi, 0);
            let mw = model_w_at(mi);
            line.push(' ');
            line.push_str(&format!("{t:>nw0$}{:<sw0$}", ""));
            let rest_w = mw - (1 + nw0 + sw0);
            if rest_w > 0 {
                line.push_str(&" ".repeat(rest_w));
            }
        }
        lines.push(line);
    }

    if let Some(pre) = &style.prefoot {
        lines.extend(pre.iter().cloned());
    }
    if style.opens_stats && show_rules {
        lines.push(rule.clone());
    }
    for row in &style.stats {
        let label = abbrev_row_label(row.label(), var_w, style.abbreviates(), &style.dataset_vars);
        let mut line = format!("{label:<var_w$}");
        let widths = (0..models.len()).flat_map(|b| (0..layout.width(b)).map(move |i| (b, i)));
        for ((b, i), (n, s)) in widths.zip(stat_row(models, row, style)) {
            let (nw, sw) = cell_w(b, i);
            line.push_str(&format!(" {n:>nw$}{s:<sw$}"));
        }
        lines.push(line);
    }
    if let Some(post) = &style.postfoot {
        lines.extend(post.iter().cloned());
    } else {
        if show_rules {
            lines.push(rule);
        }
        if !style.is_estout {
            lines.extend(style.below.iter().cloned());
            lines.extend(style.page_stamp.iter().map(|_| String::new()));
        }
    }
    if style.is_estout {
        lines.extend(style.below.iter().cloned());
    }

    lines.join("\n") + "\n"
}

fn refcat_applies_to_model(
    models: &[ModelSnapshot],
    m: &ModelSnapshot,
    term: &str,
    unstack: bool,
) -> bool {
    if m.params.contains_key(term) {
        return true;
    }
    if !unstack {
        return false;
    }
    !models
        .iter()
        .any(|other| other.unstack_eq == m.unstack_eq && other.params.contains_key(term))
}

fn abbrev_nodot_clamped(chars: &[char], width: usize, dataset_vars: &[String]) -> String {
    let w = width.max(5);
    let clamped = &chars[..chars.len().min(32)];
    let n = clamped.len();
    if n <= w {
        return clamped.iter().collect();
    }
    let mut suffix_start = n - 1;
    while suffix_start > 0 && clamped[suffix_start - 1].is_ascii_digit() {
        suffix_start -= 1;
    }
    let min_tail = if 2 + (n - suffix_start) <= w {
        n - suffix_start
    } else {
        1
    };
    if !dataset_vars.is_empty() {
        let clamped_str: String = clamped.iter().collect();
        if dataset_vars.iter().any(|v| v == &clamped_str) {
            let matches_dataset = |head: &str, tail: &str| -> usize {
                dataset_vars
                    .iter()
                    .filter(|v| {
                        v.len() >= head.len() + tail.len()
                            && v.starts_with(head)
                            && v.ends_with(tail)
                    })
                    .count()
            };
            for tail_len in std::iter::once(min_tail).chain(1..=(w - 2)) {
                let head_len = w - 1 - tail_len;
                let head: String = clamped[..head_len].iter().collect();
                let tail: String = clamped[n - tail_len..].iter().collect();
                if matches_dataset(&head, &tail) <= 1 {
                    return format!("{head}~{tail}");
                }
            }
        }
    }
    let head_len = w - 1 - min_tail;
    let head: String = clamped[..head_len].iter().collect();
    let tail: String = clamped[n - min_tail..].iter().collect();
    format!("{head}~{tail}")
}

/// Unified black-box Stata 19.5 `abbrev(s, n)` / `estout` fixed-width abbreviation:
/// `width == 0` or `chars.len() <= width` preserves `text` verbatim; on overflow trims
/// leading/trailing whitespace, clamps >32 widths directly, splits on the first `.` operator
/// prefix (prefix capped at 20 chars with `..`, minimum 5-char suffix budget), and applies
/// dataset-unique `head~tail` disambiguation whenever the 32-char-clamped stem matches a
/// variable in `dataset_vars`.
fn abbrev_text_with_vars(
    text: &str,
    width: usize,
    abbreviate: bool,
    dataset_vars: &[String],
) -> String {
    let chars: Vec<char> = text.chars().collect();
    if !abbreviate || width == 0 || chars.len() <= width {
        return text.to_string();
    }
    let trimmed = text.trim();
    let chars: Vec<char> = trimmed.chars().collect();
    if chars.len() <= width {
        return trimmed.to_string();
    }
    if width > 32 {
        return chars[..width].iter().collect();
    }
    if let Some(dot) = chars.iter().position(|&c| c == '.') {
        if dot == 0 {
            return abbrev_nodot_clamped(&chars[1..], width, dataset_vars);
        }
        let mut op: Vec<char> = chars[..=dot].to_vec();
        if op.len() > 20 {
            op.truncate(18);
            op.push('.');
            op.push('.');
        }
        let rest_slice = &chars[dot + 1..];
        let rest_clamped = &rest_slice[..rest_slice.len().min(32)];
        if op.len() + rest_clamped.len() <= width {
            let mut out: String = op.into_iter().collect();
            out.extend(rest_clamped.iter());
            return out;
        }
        let eff_w = if width < 8 && op.len() + 5 > width {
            8
        } else {
            width
        };
        let op_lim = eff_w.saturating_sub(5).max(3);
        if op.len() > op_lim {
            op.truncate(op_lim - 2);
            op.push('.');
            op.push('.');
        }
        let rest_lim = eff_w.saturating_sub(op.len()).max(5);
        let rest_str = abbrev_nodot_clamped(rest_clamped, rest_lim, dataset_vars);
        let mut out: String = op.into_iter().collect();
        out.push_str(&rest_str);
        return out;
    }
    abbrev_nodot_clamped(&chars, width, dataset_vars)
}

fn abbrev_fixed_text(text: &str, width: usize, abbreviate: bool) -> String {
    abbrev_text_with_vars(text, width, abbreviate, &[])
}

pub(crate) fn abbrev_row_label(
    label: &str,
    width: usize,
    abbreviate: bool,
    dataset_vars: &[String],
) -> String {
    abbrev_text_with_vars(label, width, abbreviate, dataset_vars)
}

/// One cell of `cells()` as written, read once for the text engine here and the TeX/RTF engine.
#[derive(Debug, Clone, Default)]
pub(crate) struct CellItem {
    pub(crate) stat: String,
    pub(crate) label: Option<String>,
    pub(crate) fmt: Option<String>,
    pub(crate) star: bool,
    pub(crate) par: Option<(String, String)>,
    pub(crate) ci_sep: Option<String>,
    pub(crate) scope: CellScope,
    /// The cells glued into one by `&`, when there are several.
    pub(crate) joined: Vec<CellItem>,
}

/// The names in `keep()`, `drop()` or `order()`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CoefNames {
    names: Vec<String>,
    relax: bool,
}

impl std::ops::Deref for CoefNames {
    type Target = [String];
    fn deref(&self) -> &[String] {
        &self.names
    }
}

impl CoefNames {
    pub(crate) fn parse(typed: &str) -> Result<Self, SessionError> {
        let (list, option) = split_options(typed);
        let option = option.trim();
        if !"relax".starts_with(option) {
            return Err(SessionError::option_not_allowed(option));
        }
        Ok(Self {
            names: words(list)?,
            relax: !option.is_empty(),
        })
    }

    /// `keep( )`, `keep("")` and `keep(, relax)` keep nothing, as `keep(:)` does.
    pub(crate) fn or_none(mut self, is_given: bool) -> Self {
        if is_given && self.names.is_empty() {
            self.names.push(":".into());
        }
        self
    }

    /// Without `relax`, every name but `:` and `""` has to stand for a coefficient.
    pub(crate) fn check(&self, found: impl Fn(&str) -> bool) -> Result<(), SessionError> {
        match self
            .iter()
            .find(|name| !self.relax && !matches!(name.as_str(), "" | ":") && !found(name))
        {
            Some(name) => Err(SessionError::runtime(
                111,
                format!("coefficient {name} not found"),
            )),
            None => Ok(()),
        }
    }
}

/// Where a cell prints: `pattern()` by model, `keep()`/`drop()` by coefficient. `vacant` stands
/// in for a coefficient the model does not have.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CellScope {
    /// The cell `.`, which only takes up room.
    pub(crate) blank: bool,
    pattern: Vec<bool>,
    keep: CoefNames,
    drop: CoefNames,
    pub(crate) vacant: String,
    pub(crate) abs: bool,
}

impl CellScope {
    /// Whether `pattern()` prints the cell for a model; models past the end of the list do.
    pub(crate) fn on(&self, model: usize) -> bool {
        self.pattern.get(model).copied().unwrap_or(true)
    }

    /// Whether `keep()`/`drop()` leave out the coefficient `coef` (`eq:name` or `name`). `wild` are
    /// the rows of the table with a wildcard in their name.
    fn hides(&self, coef: &str, wild: &[String]) -> bool {
        let hit = |p: &String| crate::estimation::esttab_tex::matcher(p, wild)(coef);
        (!self.keep.is_empty() && !self.keep.iter().any(hit)) || self.drop.iter().any(hit)
    }
}

/// A cell of either engine, as `CellLayout` sees it.
pub(crate) trait TableCell: Sized {
    /// The cells `&` glued into this one, if any.
    fn joined(&self) -> &[Self];
    fn scope(&self) -> &CellScope;
    fn star(&self) -> bool;

    fn leaves(&self) -> &[Self] {
        if self.joined().is_empty() {
            std::slice::from_ref(self)
        } else {
            self.joined()
        }
    }
}

/// The columns of `cells()` that each block of the table prints. A block is a model or, under
/// `unstack`, one of its equations. A column that `pattern()` switches off for a model is not
/// left blank there: the model is that much narrower.
#[derive(Debug, Clone, Default)]
pub(crate) struct CellLayout {
    /// The model of each block.
    models: Vec<usize>,
    cols: Vec<Vec<usize>>,
    /// For each printed column, whether it has room for stars.
    starred: Vec<Vec<bool>>,
    /// The first table column of each block, and after the last block the number of columns.
    starts: Vec<usize>,
    used: Vec<bool>,
    /// The rows of the table, before `unstack` puts them side by side.
    rows: HashSet<String>,
    /// Those with a wildcard in their name.
    wild: Vec<String>,
}

impl CellLayout {
    /// `spans` counts the blocks of each model; `stat_star` tells whether a summary statistic has
    /// stars in a column.
    pub(crate) fn new<C: TableCell>(
        grid: &[Vec<C>],
        ncols: usize,
        spans: &[usize],
        rows: &[String],
        stat_star: impl Fn(usize) -> bool,
    ) -> Self {
        let is_wild = |row: &&String| row.contains(['*', '?']);
        let mut out = Self {
            used: vec![false; ncols],
            starts: vec![0],
            rows: rows.iter().map(|row| Self::plain(row)).collect(),
            wild: rows.iter().filter(is_wild).cloned().collect(),
            ..Self::default()
        };
        for (model, &span) in spans.iter().enumerate() {
            let on = |col: usize| {
                grid.iter()
                    .filter_map(move |row| row.get(col))
                    .flat_map(C::leaves)
                    .filter(move |c| c.scope().blank || c.scope().on(model))
            };
            let mut cols: Vec<usize> = (0..ncols).filter(|&c| on(c).next().is_some()).collect();
            for &c in &cols {
                out.used[c] = true;
            }
            if cols.is_empty() {
                cols.push(0);
            }
            let starred: Vec<bool> = cols
                .iter()
                .enumerate()
                .map(|(i, &c)| on(c).any(C::star) || stat_star(i))
                .collect();
            for _ in 0..span {
                out.starts.push(out.total() + cols.len());
                out.models.push(model);
                out.cols.push(cols.clone());
                out.starred.push(starred.clone());
            }
        }
        out
    }

    /// Put the stars of a column into one of their own behind it.
    pub(crate) fn detach_stars(&mut self) {
        let star_col = self.used.len();
        for (block, starred) in self.starred.iter_mut().enumerate() {
            let own = std::mem::take(&mut self.cols[block]).into_iter();
            let own = own.zip(std::mem::take(starred));
            for (col, has_stars) in own {
                self.cols[block].push(col);
                starred.push(false);
                if has_stars {
                    self.cols[block].push(star_col);
                    starred.push(true);
                }
            }
            self.starts[block + 1] = self.starts[block] + self.cols[block].len();
        }
    }

    fn is_star_col(&self, block: usize, i: usize) -> bool {
        self.cols[block][i] == self.used.len()
    }

    /// The cells of a block. `next` gives the text and the stars of its columns one by one, but
    /// not those of a column for stars, which takes them from the column before it: `next(true)`.
    pub(crate) fn cells(
        &self,
        block: usize,
        mut next: impl FnMut(bool) -> (String, String),
    ) -> Vec<(String, String)> {
        let mut cells: Vec<(String, String)> = Vec::with_capacity(self.width(block));
        for i in 0..self.width(block) {
            let before = cells.last_mut().filter(|_| self.is_star_col(block, i));
            let detached = before.map(|cell| (String::new(), std::mem::take(&mut cell.1)));
            let is_detached = i + 1 < self.width(block) && self.is_star_col(block, i + 1);
            cells.push(detached.unwrap_or_else(|| next(is_detached)));
        }
        cells
    }

    /// The room for the number and for the stars in each column of the table. `numbers` has that
    /// for the numbers, over and over from the first column on.
    pub(crate) fn widths(&self, numbers: &[usize], stars: usize) -> Vec<(usize, usize)> {
        let mut numbers = numbers.iter().copied().cycle();
        let columns = (0..self.cols.len()).flat_map(|b| (0..self.width(b)).map(move |i| (b, i)));
        let width = |(b, i)| {
            let is_star_col = self.is_star_col(b, i);
            let number = if is_star_col { None } else { numbers.next() };
            (
                number.unwrap_or(0),
                if self.starred(b, i) { stars } else { 0 },
            )
        };
        columns.map(width).collect()
    }

    pub(crate) fn cols(&self, block: usize) -> &[usize] {
        &self.cols[block]
    }

    pub(crate) fn width(&self, block: usize) -> usize {
        self.cols[block].len()
    }

    pub(crate) fn starred(&self, block: usize, i: usize) -> bool {
        self.starred[block][i]
    }

    pub(crate) fn start(&self, block: usize) -> usize {
        self.starts[block]
    }

    pub(crate) fn total(&self) -> usize {
        self.starts.last().copied().unwrap_or(0)
    }

    /// The number of columns of all blocks of a model.
    fn model_width(&self, model: usize) -> usize {
        let blocks = self.models.iter().zip(&self.cols);
        blocks
            .filter(|(m, _)| **m == model)
            .map(|(_, c)| c.len())
            .sum()
    }

    /// The number of columns of `count` blocks from `first` on.
    pub(crate) fn span(&self, first: usize, count: usize) -> usize {
        self.starts[first + count] - self.starts[first]
    }

    /// The name of a row without the number of a repeated one.
    fn plain(row: &str) -> String {
        use crate::estimation::esttab_tex::{coef_key, split_key, term_label};
        let (eq, name) = split_key(row);
        coef_key(eq, term_label(name))
    }

    fn has_row(&self, key: &str) -> bool {
        self.rows.contains(&Self::plain(key))
    }

    /// Whether `keep()`/`drop()` of a cell switch it off for the row `key` of a block. Black-box:
    /// not if the equation of the block has no such row (`order(q1)`).
    fn hides(&self, scope: &CellScope, key: &str) -> bool {
        let is_open = scope.keep.is_empty() && scope.drop.is_empty();
        !is_open && self.has_row(key) && scope.hides(key, &self.wild)
    }

    /// The rows of `cells()` printed for one coefficient, named `keys` in the blocks. A row goes
    /// when all its statistics are switched off; the last one left stays, blank.
    pub(crate) fn rows<C: TableCell>(&self, grid: &[Vec<C>], keys: &[String]) -> Vec<usize> {
        let mut rows: Vec<usize> = (0..grid.len())
            .filter(|&r| {
                let mut cells = grid[r]
                    .iter()
                    .zip(&self.used)
                    .filter(|&(_, &used)| used)
                    .flat_map(|(c, _)| c.leaves())
                    .map(TableCell::scope)
                    .filter(|scope| !scope.blank)
                    .peekable();
                cells.peek().is_none()
                    || cells.any(|scope| {
                        let mut blocks = self.models.iter().zip(keys);
                        let is_hidden = keys.iter().any(|key| self.hides(scope, key));
                        blocks.any(|(&m, key)| {
                            let is_own = !is_hidden || self.has_row(key);
                            scope.on(m) && is_own && !self.hides(scope, key)
                        })
                    })
            })
            .collect();
        if rows.is_empty() && !grid.is_empty() {
            rows.push(0);
        }
        rows
    }
}

/// The rows of a coefficient, their blocks, and the text and the stars of each cell of a block.
pub(crate) type PrintedRows = Vec<Vec<Vec<(String, String)>>>;

impl CellLayout {
    /// Print the rows of the coefficient called `keys` in the blocks. `leaf` gives the text and
    /// the stars of a single statistic, `glue` stands between those of one cell, and between its
    /// stars if they have a column of their own.
    pub(crate) fn print<C: TableCell>(
        &self,
        grid: &[Vec<C>],
        keys: &[String],
        glue: &str,
        leaf: impl Fn(usize, &C) -> (String, String),
    ) -> PrintedRows {
        let print = |block: usize, cell: &C, is_detached: bool| -> (String, String) {
            let parts = cell.leaves();
            let (mut text, mut stars) = (String::new(), String::new());
            let is_on = |scope: &CellScope| !scope.blank && scope.on(self.models[block]);
            let mut shown = parts
                .iter()
                .map(C::scope)
                .filter(|s| !self.hides(s, &keys[block]));
            if !shown.any(is_on) {
                return (text, stars);
            }
            for (i, part) in parts.iter().enumerate() {
                if self.hides(part.scope(), &keys[block]) {
                    continue;
                }
                let (part_text, part_stars) = if is_on(part.scope()) {
                    leaf(block, part)
                } else {
                    Default::default()
                };
                text.push_str(&part_text);
                if i + 1 == parts.len() {
                    stars.push_str(&part_stars);
                } else if is_detached {
                    text.push_str(glue);
                    stars.extend([&part_stars, glue]);
                } else {
                    text.extend([&part_stars, glue]);
                }
            }
            (text, stars)
        };
        let block = |row: usize, b: usize| {
            let mut cols = self.cols[b].iter().filter(|&&c| c < self.used.len());
            self.cells(b, |is_detached| {
                let cell = cols.next().and_then(|&c| grid[row].get(c));
                cell.map_or_else(Default::default, |c| print(b, c, is_detached))
            })
        };
        let rows = self.rows(grid, keys).into_iter();
        rows.map(|r| (0..self.cols.len()).map(|b| block(r, b)).collect())
            .collect()
    }
}

/// `keep()`/`drop()` inside `cells()` must name coefficients of the table, unless relaxed.
pub(crate) fn check_cell_names<C: TableCell>(
    grid: &[Vec<C>],
    keys: &[String],
) -> Result<(), SessionError> {
    let leaves = grid.iter().flatten().flat_map(C::leaves);
    let found = |name: &str| {
        let is_match = crate::estimation::esttab_tex::matcher(name, keys);
        keys.iter().any(|key| is_match(key))
    };
    for scope in leaves.map(C::scope) {
        scope.keep.check(found)?;
        scope.drop.check(found)?;
    }
    Ok(())
}

/// Parse `cells(...)`: quotes or parentheses hold the cells of one row, side by side; any other
/// cell is a row of its own; `&` glues two cells into one. An empty row (`""`, `()`) ends the list.
/// Nothing at all is `b`, and `none` has no rows. Cells without a `fmt()` take the one of the first cell.
pub(crate) fn parse_cell_rows(raw: &str) -> Result<Vec<Vec<CellItem>>, SessionError> {
    if raw.trim() == "none" {
        return Ok(Vec::new());
    }
    let mut rows: Vec<Vec<CellItem>> = Vec::new();
    let mut bare = Vec::new();
    for token in cell_tokens(raw)? {
        match token {
            CellToken::Row(_, true) if matches!(bare.last(), Some(CellToken::Glue)) => {
                return Err(cells_error("&("));
            }
            CellToken::Row(text, _) if text.is_empty() => break,
            CellToken::Row(text, _) => {
                rows.extend(
                    glue_cells(std::mem::take(&mut bare))?
                        .into_iter()
                        .map(|c| vec![c]),
                );
                rows.push(glue_cells(cell_tokens(&text)?)?);
            }
            token => bare.push(token),
        }
    }
    rows.extend(glue_cells(bare)?.into_iter().map(|c| vec![c]));
    rows.retain(|row| !row.is_empty());
    if rows.is_empty() {
        rows = vec![glue_cells(cell_tokens("b")?)?];
    }
    let is_glued = |c: &CellItem| !c.joined.is_empty();
    let first_fmt = rows
        .iter()
        .flatten()
        .flat_map(|c| {
            if is_glued(c) {
                &c.joined[..]
            } else {
                std::slice::from_ref(c)
            }
        })
        .find(|c| !c.scope.blank)
        .and_then(|c| c.fmt.clone());
    for cell in rows.iter_mut().flatten() {
        for part in &mut cell.joined {
            part.fmt = part.fmt.take().or_else(|| first_fmt.clone());
        }
        cell.fmt = cell.fmt.take().or_else(|| first_fmt.clone());
    }
    Ok(rows)
}

fn cells_error(what: &str) -> SessionError {
    SessionError::syntax(format!("cells(): {what} not allowed"))
}

enum CellToken {
    /// The text of a quoted or (`true`) parenthesized row.
    Row(String, bool),
    /// A cell and its suboptions.
    Cell(String, Option<String>),
    Glue,
}

fn cell_tokens(raw: &str) -> Result<Vec<CellToken>, SessionError> {
    // The text enclosed from `chars[start]` on, and the position after it.
    fn enclosed(chars: &[char], start: usize) -> Option<(String, usize)> {
        let (mut parens, mut compound, mut quoted) = (0usize, 0usize, false);
        let mut i = start;
        while i < chars.len() {
            let next = chars.get(i + 1);
            match chars[i] {
                '`' if next == Some(&'"') => {
                    compound += 1;
                    i += 1;
                }
                '"' if compound > 0 && next == Some(&'\'') => {
                    compound -= 1;
                    i += 1;
                }
                '"' if compound == 0 => quoted = !quoted,
                '(' if !quoted && compound == 0 => parens += 1,
                ')' if !quoted && compound == 0 => parens = parens.saturating_sub(1),
                _ => {}
            }
            i += 1;
            if parens == 0 && compound == 0 && !quoted {
                let width = if chars[start] == '`' { 2 } else { 1 };
                return Some((chars[start + width..i - width].iter().collect(), i));
            }
        }
        None
    }
    let chars: Vec<char> = raw.chars().collect();
    let skip_blanks = |mut i: usize| {
        while chars.get(i).is_some_and(|c| c.is_whitespace()) {
            i += 1;
        }
        i
    };
    let mut out = Vec::new();
    let mut i = skip_blanks(0);
    while let Some(&c) = chars.get(i) {
        if c == '&' {
            out.push(CellToken::Glue);
            i += 1;
        } else if matches!(c, '(' | '"') || (c == '`' && chars.get(i + 1) == Some(&'"')) {
            // A group needs a blank behind the suboptions of a cell.
            if c == '(' && matches!(out.last(), Some(CellToken::Cell(..))) && chars[i - 1] == ')' {
                return Err(cells_error(")("));
            }
            let (text, end) = enclosed(&chars, i).ok_or_else(|| cells_error("unclosed row"))?;
            out.push(CellToken::Row(text, c == '('));
            i = end;
        } else {
            let start = i;
            while chars
                .get(i)
                .is_some_and(|c| !c.is_whitespace() && !matches!(c, '(' | ')' | '"' | '`' | '&'))
            {
                i += 1;
            }
            let name: String = chars[start..i].iter().collect();
            let word = |c: char| c.is_alphanumeric() || "_[]".contains(c);
            let closed = name.contains(']') && !name.contains('[');
            if name.is_empty() || closed || (name != "." && !name.chars().all(word)) {
                return Err(cells_error(&chars[start..].iter().collect::<String>()));
            }
            let mut args = None;
            let open = skip_blanks(i);
            if chars.get(open) == Some(&'(') {
                let (text, end) =
                    enclosed(&chars, open).ok_or_else(|| cells_error("unclosed ("))?;
                args = Some(text);
                i = end;
            }
            out.push(CellToken::Cell(name, args));
        }
        i = skip_blanks(i);
    }
    Ok(out)
}

/// The cells of one row, those with `&` between them as one.
fn glue_cells(tokens: Vec<CellToken>) -> Result<Vec<CellItem>, SessionError> {
    let mut out: Vec<CellItem> = Vec::new();
    let mut glue = false;
    for token in tokens {
        match token {
            CellToken::Row(text, _) => return Err(cells_error(&text)),
            CellToken::Glue => glue = true,
            CellToken::Cell(name, args) => {
                let item = parse_cell_item(&name, args.as_deref())?;
                match out.last_mut() {
                    Some(last) if glue => {
                        if last.joined.is_empty() {
                            let first = std::mem::take(last);
                            last.joined.push(first);
                        }
                        last.joined.push(item);
                        if last.joined.iter().filter(|c| c.scope.blank).count() > 1 {
                            return Err(cells_error(". & ."));
                        }
                    }
                    _ => out.push(item),
                }
                glue = false;
            }
        }
    }
    Ok(out)
}

/// The suboptions of a cell with their shortest abbreviations. `Some(true)` needs an argument,
/// `Some(false)` may have one, `None` takes none.
const CELL_SUBOPTIONS: [(&str, usize, Option<bool>); 15] = [
    ("star", 1, None),
    ("nostar", 3, None),
    ("par", 3, Some(false)),
    ("nopar", 5, None),
    ("abs", 3, None),
    ("noabs", 5, None),
    ("transpose", 1, None),
    ("notranspose", 3, None),
    ("fmt", 1, Some(true)),
    ("label", 1, Some(true)),
    ("vacant", 1, Some(true)),
    ("keep", 1, Some(true)),
    ("drop", 1, Some(true)),
    ("pattern", 3, Some(true)),
    ("pvalue", 4, Some(true)),
];

fn parse_cell_item(name: &str, args: Option<&str>) -> Result<CellItem, SessionError> {
    let mut item = CellItem {
        stat: if name == "z" { "t" } else { name }.to_string(),
        label: (name == "z").then(|| name.to_string()),
        ..CellItem::default()
    };
    if name == "." {
        item.scope.blank = true;
        return match args {
            None => Ok(item),
            Some(_) => Err(cells_error(".()")),
        };
    }
    if matches!(name, "_star" | "_sign" | "_sigsign") || name.contains('[') {
        return Err(SessionError::not_implemented(format!(
            "cell statistic `{name}` is not implemented in estout/esttab"
        )));
    }
    let mut seen: Vec<&str> = Vec::new();
    for sub in parse_options(args.unwrap_or(""))? {
        let written = sub.raw_name.as_str();
        let &(option, _, takes) = CELL_SUBOPTIONS
            .iter()
            .find(|(full, min, _)| written.len() >= *min && full.starts_with(written))
            .ok_or_else(|| cells_error(&format!("suboption {written}")))?;
        let fits = match takes {
            None => sub.arg.is_none(),
            Some(needed) => !needed || sub.arg.is_some(),
        };
        if seen.contains(&option) || !fits {
            return Err(cells_error(&format!("suboption {written}")));
        }
        seen.push(option);
        let arg = sub.arg.as_deref().unwrap_or("").trim();
        match option {
            "star" => item.star = true,
            "abs" => item.scope.abs = matches!(name, "t" | "z"),
            "par" => {
                let toks = words(arg)?;
                let side = |i: usize| toks.get(i).cloned().unwrap_or_default();
                item.par = match (sub.arg.is_some(), toks.len()) {
                    (false, _) if name == "ci" => Some(("[".into(), "]".into())),
                    (false, _) if name == "ci_l" => Some(("[".into(), String::new())),
                    (false, _) if name == "ci_u" => Some((String::new(), "]".into())),
                    (false, _) => Some(("(".into(), ")".into())),
                    (true, 0) => None,
                    (true, _) if name == "ci" => {
                        item.ci_sep = Some(side(1));
                        Some((side(0), side(2)))
                    }
                    _ => Some((side(0), side(1))),
                };
            }
            "fmt" if !arg.is_empty() => item.fmt = Some(arg.to_string()),
            "label" => {
                item.label = Some(joined_words(arg)?)
                    .filter(|l| !l.is_empty())
                    .or(item.label)
            }
            "vacant" => item.scope.vacant = joined_words(arg)?,
            // Read for `ci`, but without effect there.
            "keep" | "drop" if name != "ci" => {
                let names = CoefNames::parse(arg)?;
                if option == "keep" {
                    item.scope.keep = names;
                } else {
                    item.scope.drop = names;
                }
            }
            "pattern" => {
                item.scope.pattern = words(arg)?
                    .iter()
                    .flat_map(|t| t.split_whitespace())
                    .map(|t| match t {
                        "0" => Ok(false),
                        "1" => Ok(true),
                        other => Err(cells_error(&format!("{other} in pattern()"))),
                    })
                    .collect::<Result<_, _>>()?;
            }
            "transpose" if !matches!(name, "b" | "beta" | "se" | "t" | "z" | "p" | "ci") => {
                return Err(SessionError::not_implemented("cells() suboption transpose"));
            }
            "pvalue" if !matches!(arg, "" | "p") => {
                return Err(SessionError::not_implemented("cells() suboption pvalue"));
            }
            _ => {}
        }
    }
    // `nostar`, `nopar` and `noabs` win wherever they stand.
    item.star &= !seen.contains(&"nostar");
    item.scope.abs &= !seen.contains(&"noabs");
    item.par = item.par.filter(|_| !seen.contains(&"nopar"));
    Ok(item)
}

pub(crate) fn is_valid_estout_stata_fmt(raw: &str) -> bool {
    let t = raw.trim().trim_matches('"');
    if crate::estimation::margins::is_valid_numeric_stata_fmt(t) {
        return true;
    }
    // Stata string display formats: `%[-~]?w s` with `1 <= w <= 2045` (e.g. `%9s`, `%-12s`, `%~10s`).
    if let Some(rest) = t.strip_prefix('%')
        && let Some(core) = rest.strip_suffix('s')
    {
        let digits = core
            .strip_prefix('-')
            .or_else(|| core.strip_prefix('~'))
            .unwrap_or(core);
        if !digits.is_empty()
            && digits.len() <= 4
            && digits.bytes().all(|b| b.is_ascii_digit())
            && let Ok(w) = digits.parse::<usize>()
        {
            return (1..=2045).contains(&w);
        }
    }
    false
}

/// Validate a single `estout`/`esttab` `stats()` or `star()` scalar name against Stata's
/// `confirm name` rules: 1..=32 identifier characters starting with letter or `_`, and not a
/// Stata reserved keyword (`_N`, `_n`, `_b`, `_coef`, `_pi`, `_pred`, `_rc`, storage types
/// `byte`..`double`/`strL`, or `if`/`in`/`using`/`with`), returning `r(7)` on failure.
pub(crate) fn validate_estout_stat_name(tok: &str) -> Result<(), SessionError> {
    let is_reserved = matches!(
        tok,
        "_b" | "_coef"
            | "_n"
            | "_N"
            | "_pi"
            | "_pred"
            | "_rc"
            | "byte"
            | "int"
            | "long"
            | "float"
            | "double"
            | "strL"
            | "if"
            | "in"
            | "using"
            | "with"
    );
    if !crate::commands::is_valid_stata_name_syntax(tok) || is_reserved {
        return Err(SessionError::runtime(
            7,
            format!("'{tok}' found where name expected"),
        ));
    }
    Ok(())
}

/// Parse and validate `estout`/`esttab` `stats(..., star[(statlist)])`: split any quoted groups
/// on whitespace (so `star("N r2")` yields `["N", "r2"]`) and validate each scalar name with
/// [`validate_estout_stat_name`] (rejecting reserved keywords, >32-char names, and numeric
/// literals with `r(7)` before touching any output file, matching StataNow/SE 19.5).
pub(crate) fn parse_stats_star_arg(arg: Option<&str>) -> Result<Vec<String>, SessionError> {
    let Some(raw) = arg else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for tok in words(raw)? {
        // Black-box Stata 19.5: `estout`/`esttab` parses each `star()` element through Stata's
        // `syntax [namelist]`, which stops name validation at the first `,` inside a quoted token
        // (so `star("N,r2")`, `star("N,")`, `star(",N")` succeed with rc=0 while `star("123,N")`,
        // `star("N.r2")`, `star("N _b")` fail with r(7) before touching any output file).
        let head = tok.split(',').next().unwrap_or("");
        for word in head.split_whitespace() {
            validate_estout_stat_name(word)?;
        }
        for word in tok.split_whitespace() {
            out.push(word.to_string());
        }
    }
    Ok(out)
}
