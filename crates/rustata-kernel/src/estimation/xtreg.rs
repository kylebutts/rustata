//! Pure-Rust `xtreg, fe` (fixed-effects / within estimator) and its `predict`.
//!
//! The panel variable comes from `xtset` (`_rc = 459` when unset). Data are within-transformed
//! (`x_it - xbar_i + xbar`), so `_cons` is the grand-mean intercept; singleton panels are kept.
//! `vce(conventional)` uses `df_r = N - N_g - K`; `vce(robust)` is clustered on the panel
//! variable and `vce(cluster var)` requires panels nested within clusters (`_rc = 498`).
//! Weights must be constant within panel (`_rc = 199`); `[iw]` is `_rc = 101`. Random-effects,
//! between, and MLE variants return an explicit `_rc = 199`.

use std::collections::BTreeMap;

use rustata_mata::linalg::{QrMatrix, QrMatrixRef, QrPinInput, QuadSum, hqrdp};
use rustata_mata::within::{Distances, Groups, LANES};
use rustata_mata::{MataReal, Matrix};
use statrs::distribution::{ChiSquared, ContinuousCDF, FisherSnedecor};

use crate::commands::{extract_if_in, split_options};
use crate::dataset::ts_ops::{materialize_ts_columns, with_ts_columns};
use crate::dataset::{ColumnData, StataDataset, StataNum, StataValue};
use crate::estimation::design_column::{ColumnRef, DesignColumn, for_each_listed};
use crate::estimation::factor::{
    DesignColumnView, FactorAtom, FittedDesignSpec, InteractionTerm, ParsedTermList,
    expand_design_matrix_borrowed, expand_plain_wildcards, parse_factor_varlist,
    strip_depvar_continuous_ops,
};
use crate::estimation::fixreg_bridge::extract_numeric_cow;
use crate::estimation::gram::{
    LargestFirst, invert_square_gauss_jordan, largest_distance, screen_collinear_sequential,
    solve_ols_pivoted, solve_wls_gram_normal_eq_or_tsqr, stream_centered_gram,
    stream_uncentered_gram, sweep_largest_first,
};
use crate::estimation::group_numbers::{number_cells, number_groups, number_rows};
use crate::estimation::ml_common::{
    cross, embed, put_macros, row_matrix, screen_class, sym_eigen, sym_invsym_pivoted, transpose,
    wald_invsym,
};
use crate::estimation::result::{
    AbsorbedFeEstimate, AbsorbedFeRows, EstimationResult, FeKeyAtom, GroupEffects, PredictionLink,
    UNSCALED_INVERSE,
};
use crate::estimation::sample::{
    SampleIndexMap, SampleRoleSpec, WeightKind, build_estimation_sample, extract_weight_clause,
};
use crate::estimation::xb_rows::{Covariance, XbRows};
use crate::parallel::for_each_task;
use crate::runtime::ado_loader::split_option_tokens;
use crate::session::inner_sorts::{Question, recall, remember};
use crate::session::{
    MatrixCell, SessionError, StataMatrix, StataMissing, StataScalar, StataSession,
};

/// Share of a column's sum of squares that must survive the projection on the slopes already kept
/// (black-box scale sweeps bracket each value). `fe` looks at within variation only, never at the
/// raw magnitude; the regressions behind `re` and `be` are stricter.
const FE_COLLINEAR_TOL: f64 = 1e-8;
pub(crate) const COLLINEAR_TOL: f64 = 1e-9;
/// Every step also drops a column with less than this left, whatever its scale: the panel means of
/// a demeaned regressor are rounding noise, not a between effect.
const SWEEP_FLOOR: f64 = 1e-19;
/// The share of the largest sum of squares at which `fe` with clusters other than the panels stops.
const SWEEP_SHARE: f64 = 1e-20;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum XtVce {
    Conventional,
    /// Clustered on `var` (`vce(robust)` clusters on the panel variable).
    Cluster {
        var: String,
        robust_kw: bool,
    },
}

fn ftail(d1: f64, d2: f64, f: f64) -> f64 {
    if !(f.is_finite() && d1 > 0.0 && d2 > 0.0) {
        return f64::NAN;
    }
    FisherSnedecor::new(d1, d2).map_or(f64::NAN, |d| d.sf(f))
}

fn chi2tail(df: f64, x: f64) -> f64 {
    if !(x.is_finite() && df > 0.0 && x >= 0.0) {
        return f64::NAN;
    }
    ChiSquared::new(df).map_or(f64::NAN, |d| d.sf(x))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum XtModel {
    Fe,
    Re,
    Be,
    Mle,
}

/// `x_i'b + cons` evaluated as Stata does on the original data: slopes accumulated in
/// coefficient order in double, then the constant added.
///
/// A sum that starts at zero stays as it is when a zero is added, so a column that is a list of rows
/// needs only those rows.
fn stata_linear_fit<'a, C: DesignColumn<'a>>(
    n: usize,
    cols: &[C],
    b: &[f64],
    cons: f64,
) -> Vec<f64> {
    // As many rows at a time as stay in the nearest cache.
    const ROWS: usize = 1024;
    let mut fit = vec![0.0; n];
    for (fit, from) in fit.chunks_mut(ROWS).zip((0..).step_by(ROWS)) {
        let to = from + fit.len();
        for (col, bj) in cols.iter().zip(b) {
            if bj.is_finite()
                && let Some((rows, values)) = col.listed(from, to)
            {
                for_each_listed(rows, values, |row, x| fit[row - from] += bj * x);
                continue;
            }
            for (f, x) in fit.iter_mut().zip(&col.whole()[from..to]) {
                *f += bj * x;
            }
        }
        for f in fit {
            *f += cons;
        }
    }
    fit
}

fn corr(a: &[f64], b: &[f64]) -> f64 {
    let n = a.len();
    if n == 0 {
        return f64::NAN;
    }
    let sw = n as f64;
    let ma = a.iter().sum::<f64>() / sw;
    let mb = b.iter().sum::<f64>() / sw;
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for i in 0..n {
        let (da, db) = (a[i] - ma, b[i] - mb);
        sab += da * db;
        saa += da * da;
        sbb += db * db;
    }
    sab / (saa * sbb).sqrt()
}

fn group_key(value: &StataValue) -> Option<FeKeyAtom> {
    FeKeyAtom::from_stata_value(value)
}

/// A finite-valued `e()` matrix with the given row and column stripes (`NaN` posts missing).
pub(crate) fn float_matrix(
    rows: Vec<(String, String)>,
    cols: Vec<(String, String)>,
    values: &[f64],
) -> StataMatrix {
    let cells = values
        .iter()
        .map(|&v| {
            if v.is_finite() {
                MatrixCell::Finite(v)
            } else {
                MatrixCell::Missing(StataMissing::Dot)
            }
        })
        .collect();
    StataMatrix::new(rows.len(), cols.len(), rows, cols, cells)
}

/// Columns (ascending) picked from their cross products by repeatedly taking the largest remaining
/// norm. Near ties go to the earlier column; where two columns tie exactly (`x1` and `x2` after
/// `x1 + x2`, or the last two dummies of a set), rounding decides in Stata.
pub(crate) fn largest_norm_basis(gram: &[f64], m: usize) -> Vec<usize> {
    let base: Vec<f64> = (0..m).map(|j| gram[j * m + j]).collect();
    // What is left of the norms. The other cells of a row are only read when it is picked, so it gets
    // the changes of all rows before it then, in the same order.
    let mut norms = base.clone();
    let mut kept = vec![false; m];
    let mut picked: Vec<(usize, Vec<f64>)> = Vec::new();
    loop {
        let mut pick: Option<usize> = None;
        for j in (0..m).filter(|&j| !kept[j]) {
            let d = norms[j];
            if d > SWEEP_FLOOR.max(COLLINEAR_TOL * base[j])
                && pick.is_none_or(|p| d > norms[p] * (1.0 + 1e-10))
            {
                pick = Some(j);
            }
        }
        let Some(p) = pick else {
            return (0..m).filter(|&j| kept[j]).collect();
        };
        kept[p] = true;
        let mut row = gram[p * m..(p + 1) * m].to_vec();
        for (q, earlier) in &picked {
            let f = earlier[p] / earlier[*q];
            for (cell, e) in row.iter_mut().zip(earlier) {
                *cell -= f * e;
            }
        }
        for (norm, r) in norms.iter_mut().zip(&row) {
            *norm -= r / row[p] * r;
        }
        picked.push((p, row));
    }
}

/// The number of eigenvalues above a `share` of the largest, and never 0. Black-box Stata 19.5: with
/// 1e-9 this is `e(rank)` if the clusters are not the groups (134 of 134 random designs).
pub(crate) fn eigenvalue_rank(v: &[f64], n: usize, share: f64) -> usize {
    if let Some(rank) = rank_of_few_eigenvalues(v, n, share) {
        return rank;
    }
    let (values, _) = sym_eigen(v, n);
    let largest = values.iter().copied().fold(0.0, f64::max);
    let above = values.iter().filter(|&&v| v > share * largest);
    above.count().max(1)
}

/// [`eigenvalue_rank`] of a `v` that has few eigenvalues besides rounding, as the variance of
/// thousands of coefficients from fifty clusters. `None` if it has more, or if one is close to the
/// limit.
///
/// Such a `v` is nearly `L L'` for a narrow `L`, whose columns a Cholesky decomposition with the
/// largest pivots finds. The eigenvalues of `L L'` are those of the small `L'L`, and zeros. No
/// eigenvalue of `v` is farther from them than the length of `v - L L'`, which is computed.
pub(crate) fn rank_of_few_eigenvalues(v: &[f64], n: usize, share: f64) -> Option<usize> {
    const MIN_WIDTH: usize = 100;
    // The largest eigenvalue is at least the trace divided by their number.
    let trace: f64 = (0..n).map(|i| v[i * n + i]).sum();
    // The squares below have to be numbers too.
    if n < MIN_WIDTH || !(trace > 1e-100 && trace.is_finite()) {
        return None;
    }
    let is_small = |left: f64, r: usize| left * n as f64 <= 0.05 * share * trace / (r + 1) as f64;
    let factor = narrow_factor(v, n, n / 8, is_small)?;

    let mut off = 0.0;
    let mut row = vec![0.0; n];
    for i in 0..n {
        let row = &mut row[i..];
        row.copy_from_slice(&v[i * n + i..(i + 1) * n]);
        for column in &factor {
            let times = column[i];
            for (r, c) in row.iter_mut().zip(&column[i..]) {
                *r -= times * c;
            }
        }
        off += 2.0 * row.iter().map(|r| r * r).sum::<f64>();
    }
    let r = factor.len();
    let products: Vec<f64> = (0..r * r)
        .map(|at| {
            (factor[at / r].iter().zip(&factor[at % r]))
                .map(|(a, b)| a * b)
                .sum()
        })
        .collect();
    let (values, _) = sym_eigen(&products, r);
    let limit = share * values.iter().copied().fold(0.0, f64::max);
    let is_clear = |&v: &f64| v < 0.5 * limit || v > 2.0 * limit;
    if !(off.sqrt() <= 0.1 * limit && values.iter().all(is_clear)) {
        return None;
    }
    Some(values.iter().filter(|&&v| v > limit).count().max(1))
}

/// The columns of a Cholesky decomposition of `v` with the largest pivots, until what is left of the
/// diagonal `is_small` for their number. `None` if that takes more than `most`.
pub(crate) fn narrow_factor(
    v: &[f64],
    n: usize,
    most: usize,
    is_small: impl Fn(f64, usize) -> bool,
) -> Option<Vec<Vec<f64>>> {
    let mut left: Vec<f64> = (0..n).map(|i| v[i * n + i]).collect();
    let mut factor: Vec<Vec<f64>> = Vec::new();
    loop {
        let largest = (0..n).max_by(|&i, &j| left[i].total_cmp(&left[j]))?;
        if is_small(left[largest], factor.len()) {
            return Some(factor);
        }
        if factor.len() == most {
            return None;
        }
        let mut column = v[largest * n..(largest + 1) * n].to_vec();
        for earlier in &factor {
            let times = earlier[largest];
            for (c, e) in column.iter_mut().zip(earlier) {
                *c -= times * e;
            }
        }
        let size = left[largest].sqrt();
        for (c, left) in column.iter_mut().zip(&mut left) {
            *c /= size;
            *left -= *c * *c;
        }
        left[largest] = 0.0;
        factor.push(column);
    }
}

/// Weighted sum of squares around the mean.
fn centered_ss(col: &[f64], w: Option<&[f64]>) -> f64 {
    let wt = |i: usize| w.map_or(1.0, |w| w[i]);
    let (sw, sd) = (0..col.len()).fold((0.0, 0.0), |(sw, sd), i| {
        (sw + wt(i), sd + wt(i) * (col[i] - col[0]))
    });
    (0..col.len())
        .map(|i| wt(i) * (col[i] - col[0] - sd / sw).powi(2))
        .sum()
}

/// The regressors that `areg` and `xtreg, fe` with clusters of another variable keep when some are
/// equal within the groups: `year` or `age`. Black-box Stata 19.5: they go into a QR decomposition
/// with pivots, the one of Mata's `hqrdp()`, as `(x - group mean) + mean` behind the constant. So
/// the last bits of these sums decide, and with them the order of the `rows`: that of the data for
/// `areg`, by panel and time for `xtreg`. `to_n` is for weights that are scaled to sum to `N`.
///
/// Returns positions in `cols`, ascending, or none if the columns are too large for it.
pub(crate) fn choose_among_ties(
    cols: &[&[f64]],
    groups: &[usize],
    n_groups: usize,
    weights: Option<&[f64]>,
    to_n: bool,
    rows: impl Iterator<Item = usize> + Clone,
) -> Vec<usize> {
    let (n, k) = (groups.len(), cols.len() + 1);
    if n * k > 50_000_000 || n * k * k > 2_000_000_000 {
        return Vec::new();
    }
    let quad_sum = |terms: &mut dyn Iterator<Item = f64>| {
        let mut sum = QuadSum::default();
        terms.for_each(|term| sum.add(term));
        sum.value()
    };
    let mean_weight = match weights.filter(|_| to_n) {
        Some(w) => quad_sum(&mut rows.clone().map(|i| w[i])) / n as f64,
        None => 1.0,
    };
    let w: Vec<f64> = (0..n)
        .map(|i| weights.map_or(1.0, |w| w[i] / mean_weight))
        .collect();
    let total = quad_sum(&mut rows.clone().map(|i| w[i]));
    let mut group_w = vec![0.0; n_groups];
    rows.clone().for_each(|i| group_w[groups[i]] += w[i]);
    let mut cells = vec![MataReal::ZERO; n * k];
    for (at, i) in rows.clone().enumerate() {
        cells[at * k] = MataReal::new(w[i].sqrt());
    }
    for (c, col) in cols.iter().enumerate() {
        let mut means = vec![0.0; n_groups];
        rows.clone().for_each(|i| means[groups[i]] += w[i] * col[i]);
        for (mean, w) in means.iter_mut().zip(&group_w) {
            *mean /= w;
        }
        let mean = quad_sum(&mut rows.clone().map(|i| w[i] * col[i])) / total;
        for (at, i) in rows.clone().enumerate() {
            let within = (col[i] - means[groups[i]]) + mean;
            cells[at * k + c + 1] = MataReal::new(within * w[i].sqrt());
        }
    }
    let mut first = vec![MataReal::ZERO; k];
    first[0] = MataReal::ONE;
    let decomposed = Matrix::from_vec(n, k, cells).and_then(|x| {
        let first = Matrix::from_vec(1, k, first)?;
        hqrdp(QrMatrixRef::Real(&x), &QrPinInput::Explicit(&first), "p")
    });
    let Ok((_, _, QrMatrix::Real(r), pivots)) = decomposed else {
        return Vec::new();
    };
    let number = |x: &MataReal| x.value().unwrap_or(0.0);
    let size = |i: usize| number(&r.as_slice()[i * k + i]).abs();
    let least = 1e-10 * (0..r.rows()).map(size).fold(0.0, f64::max);
    let rank = (0..r.rows()).filter(|&i| size(i) > least).count();
    let taken = pivots.as_slice()[..rank].iter().skip(1);
    let mut kept: Vec<usize> = taken.map(|p| number(p) as usize - 2).collect();
    kept.sort_unstable();
    kept
}

/// Whether the first collinearity check has anything of `col` to work with.
fn above_sweep_floor(col: &[f64], w: Option<&[f64]>) -> bool {
    // Two numbers are together at least half of their squared distance away from any mean. Far above
    // the limit, and far below an overflow, the sum itself is not needed.
    if w.is_none() && !col.is_empty() {
        let distance = largest_distance(col, col[0], 0.0);
        let is_plain = col.iter().fold(true, |all, x| all & (x.abs() < 1e100));
        if is_plain && distance * distance > 1e3 * SWEEP_FLOOR {
            return true;
        }
    }
    centered_ss(col, w) > SWEEP_FLOOR
}

/// Residual sum of squares with an exact fit set to zero. Black-box Stata 19.5 cuts between 6.4e-15
/// and 1.1e-14 of the variation of `y` around its mean, whatever its level.
fn exact_rss(rss: f64, y: &[f64], w: Option<&[f64]>) -> f64 {
    let tss = centered_ss(y, w);
    if tss == 0.0 || rss <= 1e-14 * tss {
        0.0
    } else {
        rss
    }
}

/// Whether `xtset panel time` would accept the pair: numeric variables, whole time values and, in
/// every panel (each missing code is one), successive times at least `delta` apart.
pub(crate) fn valid_panel_time(ds: &StataDataset, panel: &str, time: &str, delta: f64) -> bool {
    let (Some(p), Some(t)) = (ds.variable(panel), ds.variable(time)) else {
        return false;
    };
    let mut cells: Vec<(StataMissing, f64, f64)> = Vec::new();
    for row in 0..ds.n_obs() {
        let (id, tag) = match p.data().get_num(row) {
            Some(StataNum::Finite(v)) => (v + 0.0, StataMissing::Dot),
            Some(StataNum::Missing(m)) => (f64::INFINITY, m),
            None => return false,
        };
        match t.data().get_num(row) {
            Some(StataNum::Finite(v)) if v.fract() == 0.0 => cells.push((tag, id, v)),
            Some(StataNum::Missing(_)) => {}
            _ => return false,
        }
    }
    cells.sort_unstable_by(|a, b| {
        (a.0.cmp(&b.0)).then(a.1.total_cmp(&b.1).then(a.2.total_cmp(&b.2)))
    });
    let far = |w: &[(StataMissing, f64, f64)]| {
        (w[0].0, w[0].1) != (w[1].0, w[1].1) || w[1].2 - w[0].2 >= delta
    };
    cells.windows(2).all(far)
}

/// The panel variable of the command, and the time variable if it is still usable and rows may
/// have to go because of it.
///
/// Black-box Stata 19.5: `xtreg` declares the panels again, from `i()` or the current settings,
/// where a name that is gone may abbreviate another variable. A time variable that is gone or
/// ambiguous, a string, not whole, or repeated within the panels is ignored for this command, and
/// `i()` then clears it for later ones too. `be` does not declare anything without `i()`; see
/// [`check_time_variable`]. The data are not sorted.
pub(crate) fn resolve_panel_time(
    session: &mut StataSession,
    ivar: Option<&str>,
    model: XtModel,
) -> Result<(String, Option<String>), SessionError> {
    let ds = session.dataset();
    let resolve = |name: &str| -> Result<String, SessionError> {
        let idx = crate::commands::abbreviated_variable_index(ds, name)?;
        Ok(ds.variables()[idx].name.clone())
    };
    let panel = match (ivar, ds.ts_panel()) {
        (Some(raw), _) => match crate::commands::resolve_varlist(ds, raw, false)?.as_slice() {
            [var] => var.clone(),
            [] => return Err(SessionError::runtime(100, "varlist required")),
            _ => return Err(SessionError::runtime(103, "too many variables specified")),
        },
        (None, Some(name)) => resolve(name)?,
        (None, None) => {
            return Err(SessionError::runtime(
                459,
                "panel variable not set; use xtset varname ...",
            ));
        }
    };
    if (ds.variable(&panel)).is_some_and(|v| v.storage_type().is_string()) {
        return Err(SessionError::runtime(
            109,
            format!("string variables not allowed in varlist; {panel} is a string variable"),
        ));
    }
    if ivar.is_none() && model == XtModel::Be {
        return Ok((panel, None));
    }
    let time = (ds.ts_var().or_else(|| ds.tis_var())).and_then(|name| resolve(name).ok());
    let delta = crate::dataset::ts_ops::ts_delta(ds);
    let current = |t: &str| ds.ts_panel() == Some(panel.as_str()) && ds.ts_var() == Some(t);
    let complete = |t: &str| {
        ds.variable(t).is_some_and(|v| match v.data() {
            ColumnData::Byte(cells) => !cells.has_missing(),
            ColumnData::Int(cells) => !cells.has_missing(),
            ColumnData::Long(cells) => !cells.has_missing(),
            ColumnData::Float(cells) => !cells.has_missing(),
            ColumnData::Double(cells) => !cells.has_missing(),
            ColumnData::Str(_) | ColumnData::StrL(_) => ds.n_obs() == 0,
        })
    };
    // Only `fe` drops rows because of the time variable.
    let time = time.filter(|t| {
        let nothing_to_do = ivar.is_none() && current(t) && (model != XtModel::Fe || complete(t));
        !nothing_to_do && valid_panel_time(ds, &panel, t, delta)
    });
    if ivar.is_some() || time.as_deref().is_some_and(|t| !current(t)) {
        let ds = session.dataset_mut();
        let was_dirty = ds.is_dirty();
        ds.set_ts_panel(Some(panel.clone()));
        ds.set_ts_var(time.clone());
        if time.is_some() {
            crate::dataset::ts_ops::set_ts_delta(ds, delta);
        }
        if !was_dirty {
            ds.mark_clean();
        }
    }
    Ok((panel, time))
}

/// `be` only looks its time variable up, once it has a sample: r(111) when it is gone. A name kept
/// in the legacy `_dta[tis]` alone becomes the current one again.
fn check_time_variable(session: &mut StataSession) -> Result<(), SessionError> {
    let ds = session.dataset();
    let Some(name) = ds.ts_var().or_else(|| ds.tis_var()) else {
        return Ok(());
    };
    let idx = crate::commands::abbreviated_variable_index(ds, name)?;
    if ds.ts_var().is_none() {
        let name = ds.variables()[idx].name.clone();
        session.dataset_mut().set_ts_var(Some(name));
    }
    Ok(())
}

/// `depvar [indepvars]` as every model reads it.
pub(crate) struct XtVarlist<'a> {
    pub depvar: String,
    pub rhs_raw: &'a str,
    pub parsed_rhs: ParsedTermList,
    /// The panel variable, then the outcome and everything the regressors refer to.
    pub required_numeric_vars: Vec<String>,
}

/// Black-box Stata 19.5: the panel variable is r(198) as the outcome and as a regressor of its own,
/// while `i.id`, `c.id#c.x` and `c.id#c.id` are accepted.
pub(crate) fn parse_xt_varlist<'a>(
    session: &mut StataSession,
    varlist: &'a str,
    panel: &str,
) -> Result<XtVarlist<'a>, SessionError> {
    let (dep_raw, rhs_raw) = match varlist.split_once(char::is_whitespace) {
        Some((d, r)) => (d, r.trim()),
        None => (varlist, ""),
    };
    let depvar = strip_depvar_continuous_ops(session.dataset(), dep_raw)?;
    let rhs_expanded = expand_plain_wildcards(session.dataset(), rhs_raw)?;
    let parsed_rhs = parse_factor_varlist(&rhs_expanded)?;
    let is_panel = |term: &InteractionTerm| {
        matches!(term.atoms.as_slice(),
            [FactorAtom::Continuous { var, omitted: false, .. }] if var == panel)
    };
    if depvar == panel || parsed_rhs.terms.iter().any(is_panel) {
        return Err(SessionError::runtime(
            198,
            format!("the panel variable {panel} may not be included as a variable in the model"),
        ));
    }
    let mut required_numeric_vars = vec![panel.to_string(), depvar.clone()];
    required_numeric_vars.extend(parsed_rhs.referenced_variables());
    materialize_ts_columns(session, &required_numeric_vars[1..])?;
    Ok(XtVarlist {
        depvar,
        rhs_raw,
        parsed_rhs,
        required_numeric_vars,
    })
}

/// The sample of `role` without its `if`/`in` and outside any `by` group.
fn unrestricted_sample(
    session: &mut StataSession,
    role: &mut SampleRoleSpec,
) -> Result<SampleIndexMap, SessionError> {
    (role.if_expr, role.in_range) = (None, None);
    let by_rows = session.set_row_restriction(None);
    let sample = build_estimation_sample(session, role);
    session.set_row_restriction(by_rows);
    sample
}

/// The estimation sample of `role`, with Stata 19.5's own codes for the empty ones: a panel
/// variable that never varies in the data is r(2000) even when the sample is not empty, and so is
/// an empty sample, except that `fe` reports r(2001) when only `if`/`in`/`by` or missing cluster or
/// time values emptied it.
pub(crate) fn panel_sample(
    session: &mut StataSession,
    panel: &str,
    role: &mut SampleRoleSpec,
    fe: bool,
) -> Result<SampleIndexMap, SessionError> {
    let sample = build_estimation_sample(session, role)?;
    let ds = session.dataset();
    let mut values = (ds.variable(panel).into_iter())
        .flat_map(|var| (0..ds.n_obs()).filter_map(|r| group_key(var.data().get(r).as_ref()?)));
    let first = values.next();
    if ds.n_obs() > 1 && values.all(|v| Some(v) == first) {
        return Err(SessionError::runtime(2000, "no observations"));
    }
    if sample.n_kept() == 0 {
        role.required_any_type_vars.clear();
        let rc = 2000 + i32::from(fe && unrestricted_sample(session, role)?.n_kept() > 0);
        return Err(SessionError::runtime(rc, "no observations"));
    }
    Ok(sample)
}

/// The panel effects that `predict` reads back.
pub(crate) fn panel_effects(panel: &str, values: &[f64], u: &[f64]) -> AbsorbedFeEstimate {
    AbsorbedFeEstimate {
        group_vars: vec![panel.to_string()],
        slope_var: None,
        saved_var: None,
        group_values: GroupEffects::from_cells(
            ColumnData::from_finite_doubles(values.iter().copied()),
            u.to_vec(),
        ),
    }
}

/// Stata's omitted-term rule: a zero estimate with a zero variance is shown as omitted (constant
/// outcomes, for example).
fn mark_zero_terms(spec: &mut FittedDesignSpec, b: &[f64], v: &[f64]) {
    for c in spec.active_col_indices() {
        if b[c] == 0.0 && v[c * b.len() + c] == 0.0 {
            spec.mark_collinear_omitted(c);
        }
    }
}

/// The command as typed: `e(cmdline)` and the `vce()` option (`e(vceline)`: only when written, and
/// never after `be`).
struct XtCommand<'a> {
    rest: &'a str,
    vceline: Option<String>,
}

impl XtCommand<'_> {
    /// Post the `e()` macros every `xtreg` model shares.
    fn put_macros(&self, macros: &mut BTreeMap<String, String>, marginsnotok: &str) {
        put_macros(
            macros,
            &[
                ("cmdline", &format!("xtreg {}", self.rest.trim())),
                ("marginsprop", "nolinearize"),
                ("marginsnotok", marginsnotok),
            ],
        );
        if let Some(line) = &self.vceline {
            macros.insert("vceline".to_string(), line.clone());
        }
    }
}

/// Map a covariance of `(beta, cons_c)` on the centered design `[Xc, 1]` to the reported
/// `(beta, _cons)` with `_cons = cons_c - xbar'beta`: `V = M V_c M'`, `M = [[I, 0], [-xbar', 1]]`.
fn reparametrize_cons(v_centered: &[f64], x_bar: &[f64]) -> Vec<f64> {
    let p = x_bar.len() + 1;
    let cons_row: Vec<f64> = x_bar.iter().map(|m| -m).chain([1.0]).collect();
    // `(M X)'`, so that two steps give `M V_c M'`.
    let step = |x: &[f64]| -> Vec<f64> {
        let mut out = Vec::with_capacity(p * p);
        for c in 0..p {
            let line: Vec<f64> = (0..p).map(|j| x[j * p + c]).collect();
            // A row of `I` picks one cell. Its products with the other cells are zeros, which only
            // decide the sign of a zero, or NaN if one of those cells is not finite.
            let finite = line.iter().filter(|v| v.is_finite());
            let infinite = p - finite.clone().count();
            let zero: f64 = finite.map(|v| 0.0 * v).sum();
            out.extend(line[..p - 1].iter().map(|v| {
                if infinite > usize::from(!v.is_finite()) {
                    f64::NAN
                } else {
                    v + zero
                }
            }));
            out.push(line.iter().zip(&cons_row).map(|(v, m)| m * v).sum());
        }
        out
    };
    let mut out = step(&step(v_centered));
    // Exact symmetry (the two triangles accumulate in different orders).
    for r in 0..p {
        for c in 0..r {
            let avg = 0.5 * (out[r * p + c] + out[c * p + r]);
            out[r * p + c] = avg;
            out[c * p + r] = avg;
        }
    }
    out
}

/// `A' B` for row-major `A` and `B`, both `n x p`. Every cell starts at `start` and adds its
/// products row after row. `cross` does that too, but from `0.0` and without the zero factors.
fn summed_products(a: &[f64], b: &[f64], n: usize, p: usize, start: f64) -> Vec<f64> {
    let mut out = cross(a, b, &vec![1.0; n], n, p, p);
    let finite = a.iter().chain(b).all(|v| v.is_finite());
    for (at, cell) in out.iter_mut().enumerate() {
        if !finite || (*cell == 0.0 && start.is_sign_negative()) {
            *cell = (0..n).fold(start, |sum, i| sum + a[i * p + at / p] * b[i * p + at % p]);
        }
    }
    out
}

/// The cluster of each of the `rows`, counted by first appearance, and their number. A missing cluster
/// value is no cluster.
pub(crate) fn number_clusters(col: &ColumnData, rows: &[usize]) -> (Vec<Option<usize>>, usize) {
    let has_value = |row: usize| match col.get(row) {
        Some(StataValue::Numeric(StataNum::Finite(_))) => true,
        Some(StataValue::Str(text)) => !text.is_empty(),
        _ => false,
    };
    let (groups, count) = number_rows(col, rows);
    let (mut cluster_of, mut n_cl) = (Vec::with_capacity(count), 0);
    for (&row, &group) in rows.iter().zip(&groups) {
        // The first row of the next group.
        if group as usize == cluster_of.len() {
            let cluster = has_value(row).then_some(n_cl);
            n_cl += usize::from(cluster.is_some());
            cluster_of.push(cluster);
        }
    }
    let of_row = groups.iter().map(|&group| cluster_of[group as usize]);
    (of_row.collect(), n_cl)
}

/// What `transform` makes of up to [`LANES`] of the `columns` of `n` rows, one after the other. There
/// has to be a column.
fn side_by_side<T: Send>(
    n: usize,
    columns: &[&[f64]],
    threads: usize,
    transform: impl Fn(&[&[f64]]) -> Vec<T> + Sync,
) -> Vec<T> {
    let threads = match n {
        0..crate::parallel::PARALLEL_OLS_ROW_THRESHOLD => 1,
        _ => threads.max(1),
    };
    let width = columns.len().div_ceil(threads).min(LANES);
    let mut parts: Vec<_> = columns
        .chunks(width)
        .map(|columns| (columns, Vec::new()))
        .collect();
    for_each_task(threads, parts.iter_mut().collect(), |(columns, done)| {
        *done = transform(columns);
    });
    parts.into_iter().flat_map(|(_, done)| done).collect()
}

/// `factor * B M B` with the bread `B` and the meat `M`: the cross products of the scores (`cols`
/// times the weights and the residuals), summed by cluster.
fn cluster_sandwich(
    bread: &[f64],
    cols: &[&[f64]],
    w: Option<&[f64]>,
    resid: &[f64],
    (cl_of, n_cl): (&[usize], usize),
    factor: f64,
) -> Vec<f64> {
    let p = cols.len();
    let mut sums = vec![0.0; n_cl * p];
    for (a, col) in cols.iter().enumerate() {
        for (i, (x, r)) in col.iter().zip(resid).enumerate() {
            sums[cl_of[i] * p + a] += w.map_or(1.0, |w| w[i]) * x * r;
        }
    }
    let meat = summed_products(&sums, &sums, n_cl, p, 0.0);
    let half = summed_products(&transpose(bread, p, p), &meat, p, p, -0.0);
    let full = summed_products(&transpose(&half, p, p), bread, p, p, -0.0);
    full.iter().map(|v| factor * v).collect()
}

fn parse_vce(arg: &str, panel: &str, is_mle: bool) -> Result<XtVce, SessionError> {
    let tokens: Vec<&str> = arg.split_whitespace().collect();
    // Black-box Stata 19.5: no name may be capitalized, and `conventional` and `oim` may not be
    // abbreviated either.
    let kind = tokens.first().copied().unwrap_or_default();
    if tokens == [if is_mle { "oim" } else { "conventional" }] {
        return Ok(XtVce::Conventional);
    }
    if !kind.is_empty() && "robust".starts_with(kind) && tokens.len() == 1 {
        return Ok(XtVce::Cluster {
            var: panel.to_string(),
            robust_kw: true,
        });
    }
    if kind.len() >= 2 && "cluster".starts_with(kind) && tokens.len() == 2 {
        return Ok(XtVce::Cluster {
            var: tokens[1].to_string(),
            robust_kw: false,
        });
    }
    if matches!(kind, "boot" | "bootstrap" | "jack" | "jackknife") {
        return Err(SessionError::not_implemented(format!("xtreg vce({arg})")));
    }
    Err(SessionError::runtime(
        198,
        format!("vce({arg}) not allowed"),
    ))
}

/// Execute `xtreg depvar [indepvars] [if] [in] [weight], fe [vce()]`.
/// Publishes `result`, with the rows of `sample` as `e(sample)`. In a `by` loop the marks for all rows
/// of the data wait for the end of the loop.
fn publish(
    mut result: EstimationResult,
    sample: &SampleIndexMap,
    session: &mut StataSession,
    level: f64,
    display: crate::estimation::result::DisplayOptions,
) -> Result<(), SessionError> {
    let rows = session.defer_esample().then(|| sample.kept_rows());
    if rows.is_none() {
        result.esample = sample.kept_mask();
    }
    result.publish_owned_with_display_and_sample_rows(session, level, display, rows)
}

pub fn exec_xtreg(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    crate::estimation::fixreg_bridge::with_interrupt_rollback(session, |session| {
        with_ts_columns(session, true, |session| exec_xtreg_inner(session, rest))
    })
}

#[allow(clippy::too_many_lines)]
fn exec_xtreg_inner(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main_raw, opts_raw) = split_options(rest);
    let mut model: Option<XtModel> = None;
    let mut sa = false;
    let mut wls = false;
    let mut nonest = false;
    let mut theta_opt = false;
    let mut dfadj = false;
    let mut noconstant = false;
    let mut saw_ml_only_opt = false;
    let mut iterate = 300;
    let mut saw_standalone_vce = false;
    let mut vce_builder = crate::estimation::VceOptionBuilder::<String, String>::default();
    let mut ivar_raw: Option<String> = None;
    let mut vceline = None;
    let mut level = crate::estimation::result::DEFAULT_CONFIDENCE_LEVEL;
    let mut display = crate::estimation::result::DisplayOptions::default();
    let mut saw_re = false;
    let mut saw_mle = false;
    let mut set_model = |m: XtModel| -> Result<(), SessionError> {
        // Black-box Stata 19.5: `xtreg, re mle` and `xtreg, mle re` (each at most once) are
        // accepted and fit the random-effects ML model; duplicate `mle mle` or `re re` and all
        // other model combinations return r(198).
        match (model, m) {
            (None, XtModel::Re) => {
                saw_re = true;
                model = Some(XtModel::Re);
                Ok(())
            }
            (None, XtModel::Mle) => {
                saw_mle = true;
                model = Some(XtModel::Mle);
                Ok(())
            }
            (Some(XtModel::Re), XtModel::Mle) if !saw_mle => {
                saw_mle = true;
                model = Some(XtModel::Mle);
                Ok(())
            }
            (Some(XtModel::Mle), XtModel::Re) if !saw_re => {
                saw_re = true;
                Ok(())
            }
            (None, other) => {
                model = Some(other);
                Ok(())
            }
            _ => Err(SessionError::runtime(
                198,
                "only one of fe, re, be, or mle may be specified",
            )),
        }
    };
    let mut saw_pa = false;
    let mut saw_any_model = false;
    for opt in split_option_tokens(opts_raw) {
        let lower = opt.name.to_ascii_lowercase();
        match lower.as_str() {
            "fe" if opt.arg.is_none() => {
                if saw_pa {
                    return Err(SessionError::runtime(
                        198,
                        "only one of fe, re, be, mle, or pa may be specified",
                    ));
                }
                saw_any_model = true;
                set_model(XtModel::Fe)?;
            }
            "re" if opt.arg.is_none() => {
                if saw_pa {
                    return Err(SessionError::runtime(
                        198,
                        "only one of fe, re, be, mle, or pa may be specified",
                    ));
                }
                saw_any_model = true;
                set_model(XtModel::Re)?;
            }
            "be" if opt.arg.is_none() => {
                if saw_pa {
                    return Err(SessionError::runtime(
                        198,
                        "only one of fe, re, be, mle, or pa may be specified",
                    ));
                }
                saw_any_model = true;
                set_model(XtModel::Be)?;
            }
            "mle" if opt.arg.is_none() => {
                if saw_pa {
                    return Err(SessionError::runtime(
                        198,
                        "only one of fe, re, be, mle, or pa may be specified",
                    ));
                }
                saw_any_model = true;
                set_model(XtModel::Mle)?;
            }
            "sa" if opt.arg.is_none() => sa = true,
            "wls" if opt.arg.is_none() => wls = true,
            "nonest" if opt.arg.is_none() => nonest = true,
            "theta" if opt.arg.is_none() => theta_opt = true,
            "dfadj" if opt.arg.is_none() => dfadj = true,
            "noskip" if opt.arg.is_none() => saw_ml_only_opt = true,
            "nolo" | "nolog" | "lo" | "log" => {}
            other if crate::estimation::result::is_table_option(other, opt.arg.is_some()) => {}
            "i" if opt.arg.is_some() => ivar_raw = opt.arg.clone(),
            "pa" if opt.arg.is_none() => {
                if saw_any_model || saw_pa {
                    return Err(SessionError::runtime(
                        198,
                        "only one of fe, re, be, mle, or pa may be specified",
                    ));
                }
                saw_pa = true;
            }
            "vce" => {
                let a = opt
                    .arg
                    .as_deref()
                    .ok_or_else(|| SessionError::syntax("vce() requires an argument"))?;
                if !a.trim().is_empty() {
                    vceline = Some(format!("vce({a})"));
                    vce_builder.set_vce(a.to_string())?;
                }
            }
            "r" | "ro" | "rob" | "robu" | "robus" | "robust" if opt.arg.is_none() => {
                saw_standalone_vce = true;
                vce_builder.set_robust()?;
            }
            "cl" | "clu" | "clus" | "clust" | "cluste" | "cluster" => {
                saw_standalone_vce = true;
                let c = opt
                    .arg
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| SessionError::syntax("cluster() requires a cluster variable"))?;
                vce_builder.set_cluster(c.to_string())?;
            }
            other
                if crate::estimation::ml_common::abbrev(other, "noconstant", 6)
                    && opt.arg.is_none() =>
            {
                noconstant = true;
            }
            other if crate::estimation::ml_common::abbrev(other, "iterate", 4) => {
                iterate = crate::estimation::ml_common::parse_iterate(opt.arg.as_deref())?;
                saw_ml_only_opt = true;
            }
            other if crate::estimation::ml_common::abbrev(other, "constraints", 1) => {
                return Err(SessionError::not_implemented("xtreg, mle constraints()"));
            }
            other
                if crate::estimation::ml_common::abbrev(other, "noheader", 4)
                    && opt.arg.is_none() =>
            {
                display.noheader = true;
            }
            other
                if crate::estimation::ml_common::is_ignorable_ml_option(other)
                    || crate::estimation::ml_common::abbrev(other, "difficult", 4)
                    || crate::estimation::ml_common::abbrev(other, "showtolerance", 7)
                    || crate::estimation::ml_common::abbrev(other, "nonrtolerance", 7)
                    || other == "collinear"
                    || other == "from" =>
            {
                saw_ml_only_opt = true;
            }
            other if crate::estimation::result::is_level_option(other) => {
                level = crate::estimation::result::parse_level_option(opt.arg.as_deref())?;
            }
            other
                if crate::estimation::result::abbreviated_display_option(other).is_some()
                    && opt.arg.is_none() =>
            {
                if let Some(d) = crate::estimation::result::abbreviated_display_option(other) {
                    display.set(d);
                }
            }
            other => {
                return Err(SessionError::option_not_allowed(other));
            }
        }
    }
    // Replay: `xtreg [, level(#) ...]`
    if main_raw.trim().is_empty() && model.is_none() {
        let Some(est) = session.active_estimation().cloned() else {
            return Err(SessionError::runtime(301, "last estimates not found"));
        };
        if est.cmd != "xtreg" {
            return Err(SessionError::runtime(301, "last estimates not found"));
        }
        return est.publish_owned_with_display(session, level, display);
    }
    if saw_pa {
        return Err(SessionError::not_implemented(
            "xtreg, pa is not implemented",
        ));
    }
    let model = model.unwrap_or(XtModel::Re);
    if display.noheader && model != XtModel::Fe {
        return Err(SessionError::option_not_allowed("noheader"));
    }
    if sa && model != XtModel::Re {
        return Err(SessionError::runtime(198, "option sa not allowed"));
    }
    if theta_opt && model != XtModel::Re {
        return Err(SessionError::runtime(198, "option theta not allowed"));
    }
    if wls && model != XtModel::Be {
        return Err(SessionError::runtime(198, "option wls not allowed"));
    }
    if dfadj && model != XtModel::Fe {
        return Err(SessionError::runtime(198, "option dfadj not allowed"));
    }
    if nonest && matches!(model, XtModel::Be | XtModel::Mle) {
        return Err(SessionError::runtime(198, "option nonest not allowed"));
    }
    if noconstant && model != XtModel::Mle {
        return Err(SessionError::runtime(198, "option noconstant not allowed"));
    }
    if saw_ml_only_opt && model != XtModel::Mle {
        return Err(SessionError::runtime(198, "ML option only valid with mle"));
    }
    if saw_standalone_vce && model == XtModel::Mle {
        return Err(SessionError::runtime(
            198,
            "robust/cluster option not allowed with xtreg, mle; use vce()",
        ));
    }
    let (panel, timevar) = resolve_panel_time(session, ivar_raw.as_deref(), model)?;
    let raw_vce = vce_builder.finish(|| "robust".to_string(), |c| format!("cluster {c}"));
    let vce_typed = raw_vce.is_some();
    let vce = match raw_vce {
        Some(v) => match parse_vce(&v, &panel, model == XtModel::Mle)? {
            XtVce::Cluster { var, robust_kw } => XtVce::Cluster {
                var: crate::estimation::factor::resolve_term_abbrevs(session.dataset(), &var),
                robust_kw,
            },
            other => other,
        },
        None => XtVce::Conventional,
    };

    let (body_no_weight, weight) = extract_weight_clause(main_raw)?;
    if model == XtModel::Mle {
        if let Some(ref w) = weight
            && w.kind != WeightKind::Importance
        {
            return Err(SessionError::runtime(101, "weights not allowed"));
        }
    } else {
        if model != XtModel::Fe && weight.is_some() {
            return Err(SessionError::runtime(101, "weights not allowed"));
        }
        if weight
            .as_ref()
            .is_some_and(|w| w.kind == WeightKind::Importance)
        {
            return Err(SessionError::runtime(101, "iweight not allowed"));
        }
    }
    let vce = match (&weight, vce) {
        (Some(w), XtVce::Conventional) if w.kind == WeightKind::Probability && vce_typed => {
            return Err(SessionError::runtime(
                198,
                "vce(conventional) not allowed with pweights",
            ));
        }
        (Some(w), XtVce::Conventional) if w.kind == WeightKind::Probability => XtVce::Cluster {
            var: panel.clone(),
            robust_kw: true,
        },
        (_, v) => v,
    };
    let (varlist_raw, if_expr, in_range) = extract_if_in(&body_no_weight)?;
    let varlist = varlist_raw.trim();
    if varlist.is_empty() {
        return Err(SessionError::runtime(100, "varlist required"));
    }
    if model == XtModel::Mle {
        return crate::estimation::xtreg_mle::exec_xtreg_mle(
            session, rest, varlist, if_expr, in_range, weight, &panel, &vce, noconstant, iterate,
            level, display,
        );
    }
    let command = XtCommand {
        rest,
        vceline: vceline.filter(|_| model != XtModel::Be),
    };
    if model == XtModel::Re {
        return exec_xtreg_re(
            session, &command, varlist, if_expr, in_range, &panel, &vce, sa, nonest, level, display,
        );
    }
    if model == XtModel::Be {
        if !matches!(vce, XtVce::Conventional) {
            return Err(SessionError::runtime(
                198,
                "robust/cluster vce not allowed with xtreg, be",
            ));
        }
        return exec_xtreg_be(
            session, &command, varlist, if_expr, in_range, &panel, wls, level, display,
        );
    }
    let XtVarlist {
        depvar,
        rhs_raw,
        parsed_rhs,
        required_numeric_vars,
    } = parse_xt_varlist(session, varlist, &panel)?;
    let mut required_any_type_vars = Vec::new();
    if let XtVce::Cluster { var, .. } = &vce
        && *var != panel
    {
        required_any_type_vars.push(var.clone());
    }
    // Black-box Stata 19.5 has three `fe` routines, which screen the regressors and fill `e()`
    // differently: the one behind `nonest` and `dfadj`, the one for clusters other than the panels,
    // and the plain one. The last two drop rows with a missing time value, provided the time
    // variable is still usable; the first keeps them, as `re`, `be` and `mle` do.
    let legacy = nonest || dfadj;
    let own_panels = !legacy && !matches!(&vce, XtVce::Cluster { var, .. } if *var != panel);
    if !legacy {
        required_any_type_vars.extend(timevar);
    }
    let mut role = SampleRoleSpec {
        if_expr,
        in_range,
        required_numeric_vars,
        required_any_type_vars,
        weight: weight.clone(),
    };
    let sample = panel_sample(session, &panel, &mut role, true)?;
    let n = sample.n_kept();
    let threads = session.processors();
    let cancel = session.cancel_token().clone();

    let result = {
        let ds = session.dataset();
        let kept_rows = sample.kept_rows();
        let y = extract_numeric_cow(ds, &depvar, kept_rows)?;
        let panel_vals = extract_numeric_cow(ds, &panel, kept_rows)?;

        // Panel structure (groups in first-appearance order keyed by value).
        let (group_of, pivot_of) = number_groups(&panel_vals);
        let group_values: Vec<f64> = pivot_of.iter().map(|&i| panel_vals[i]).collect();
        let n_g = group_values.len();

        // Weights: constant within panel; aweights/pweights normalized to sum to N.
        let wkind = sample.weight_kind();
        let (w_owned, big_n, sw): (Option<Vec<f64>>, f64, f64) = match sample.weights() {
            Some(raw_w) => {
                let mut first: Vec<Option<f64>> = vec![None; n_g];
                for i in 0..n {
                    match first[group_of[i]] {
                        None => first[group_of[i]] = Some(raw_w[i]),
                        Some(v) if v != raw_w[i] => {
                            return Err(SessionError::runtime(
                                199,
                                format!("weight must be constant within {panel}"),
                            ));
                        }
                        _ => {}
                    }
                }
                let sum_raw: f64 = raw_w.iter().sum();
                let w_vec: Vec<f64> = match wkind {
                    Some(WeightKind::Analytic | WeightKind::Probability) => {
                        raw_w.iter().map(|v| v * n as f64 / sum_raw).collect()
                    }
                    _ => raw_w.to_vec(),
                };
                let big_n = match wkind {
                    Some(WeightKind::Frequency) => sum_raw,
                    _ => n as f64,
                };
                let sw: f64 = w_vec.iter().sum();
                (Some(w_vec), big_n, sw)
            }
            None => (None, n as f64, n as f64),
        };
        let w_opt: Option<&[f64]> = w_owned.as_deref();

        let mut expanded = expand_design_matrix_borrowed(ds, &sample, &parsed_rhs, "", true)?;
        let cons_idx = expanded.spec.n_cols() - 1;
        let mut candidate_cols: Vec<usize> = expanded
            .spec
            .active_col_indices()
            .into_iter()
            .filter(|&c| c != cons_idx)
            .collect();
        candidate_cols.sort_by_key(|&c| screen_class(&expanded.spec.columns[c]));

        // Weighted panel and grand means, computed on deviations from a pivot (each panel's first
        // observation, and the sample's first observation for the grand mean) with a correction
        // pass. Pivot deviations of nearby values are exact (Sterbenz), so the means are accurate
        // at a large common level such as `x + 1e8`, and a panel whose values are all identical
        // gets that value back *exactly* as its mean.
        let mut gw = vec![0.0; n_g];
        match w_opt {
            Some(ws) => group_of.iter().zip(ws).for_each(|(&g, w)| gw[g] += w),
            None => group_of.iter().for_each(|&g| gw[g] += 1.0),
        }
        let groups = Groups {
            of_row: &group_of,
            first_row: &pivot_of,
            weights: w_opt,
            weight_of_group: &gw,
            weight: sw,
        };

        let raw_cols: Vec<&[f64]> = std::iter::once(y.as_ref())
            .chain(candidate_cols.iter().map(|&c| {
                expanded.full_columns[c]
                    .as_slice()
                    .expect("active regressor slice")
            }))
            .collect();
        let mut transformed = side_by_side(n, &raw_cols, threads, |columns| groups.within(columns));
        let y_within = transformed.remove(0);
        let (y_gmean, y_c) = (y_within.group_means, y_within.values);
        let (y_grand, y_tmean) = (y_within.mean, y_within.centre);

        // Collinearity and rank strictly on the within-panel centered design (Stata keeps any
        // genuine within variation, however small relative to the column's level, e.g. exact
        // `1e-7`-scale steps on `x + 1e8`). Uses streaming Gram with automatic TSQR fallback.
        let cand_xc_slices: Vec<&[f64]> = transformed.iter().map(|t| t.values.as_slice()).collect();
        let screen = |cols: &[&[f64]], constant: bool, tol: f64| {
            let weights = if constant { None } else { w_opt };
            screen_collinear_sequential(
                cols, n, None, weights, constant, false, tol, threads, &cancel,
            )
        };
        // The order in which `xtset` has left the rows, whatever has been sorted since.
        let by_panel_and_time = || -> Vec<usize> {
            let time = (ds
                .ts_var()
                .filter(|_| ds.ts_panel() == Some(panel.as_str())))
            .and_then(|time| extract_numeric_cow(ds, time, kept_rows).ok());
            let key = |i: usize| (panel_vals[i], time.as_ref().map_or(0.0, |time| time[i]));
            let mut rows: Vec<usize> = (0..n).collect();
            rows.sort_by(|&a, &b| {
                let ((p, t), (q, u)) = (key(a), key(b));
                p.total_cmp(&q).then(t.total_cmp(&u))
            });
            rows
        };
        let mut model_stripes = None;
        // Set if the regressors themselves are too nearly collinear for the normal equations.
        let mut basis: Option<LargestFirst> = None;
        let mut kept_slots: Vec<usize> = if own_panels {
            let slots: Vec<usize> = (0..candidate_cols.len())
                .filter(|&slot| above_sweep_floor(cand_xc_slices[slot], w_opt))
                .collect();
            let within: Vec<&[f64]> = slots.iter().map(|&slot| cand_xc_slices[slot]).collect();
            let kept = screen(&within, false, FE_COLLINEAR_TOL)?.kept_slots;
            kept.into_iter().map(|at| slots[at]).collect()
        } else {
            // The other routines pick the within columns by largest norm. Clustering first drops, in
            // varlist order, the terms that are collinear before the within transformation. Then it
            // sweeps like `areg`, so regressors stay that hardly differ within the panels.
            let mut slots: Vec<usize> = (0..candidate_cols.len()).collect();
            if !legacy {
                slots.retain(|&slot| above_sweep_floor(raw_cols[slot + 1], w_opt));
                let raw: Vec<&[f64]> = slots.iter().map(|&slot| raw_cols[slot + 1]).collect();
                let kept = screen(&raw, true, COLLINEAR_TOL)?.kept_slots;
                slots = kept.into_iter().map(|at| slots[at]).collect();
            }
            slots.sort_by_key(|&slot| candidate_cols[slot]);
            for (slot, &c) in candidate_cols.iter().enumerate() {
                if !slots.contains(&slot) {
                    expanded.spec.mark_collinear_omitted(c);
                }
            }
            model_stripes = Some(expanded.spec.stripes());
            let within: Vec<&[f64]> = slots.iter().map(|&slot| cand_xc_slices[slot]).collect();
            if legacy {
                let gram = stream_uncentered_gram(&within, None, w_opt, threads, &cancel)?.gram;
                let kept = largest_norm_basis(&gram, within.len());
                kept.into_iter().map(|at| slots[at]).collect()
            } else {
                let mut swept =
                    sweep_largest_first(&within, w_opt, sw, SWEEP_SHARE, threads, &cancel)?;
                if swept.tied && swept.order.len() < slots.len() {
                    let raw: Vec<&[f64]> = slots.iter().map(|&slot| raw_cols[slot + 1]).collect();
                    let to_n = wkind != Some(WeightKind::Frequency);
                    let rows = by_panel_and_time();
                    let rows = rows.iter().copied();
                    let weights = sample.weights();
                    let chosen = choose_among_ties(&raw, &group_of, n_g, weights, to_n, rows);
                    if chosen.len() == swept.order.len() {
                        slots = chosen.iter().map(|&at| slots[at]).collect();
                        let within: Vec<&[f64]> =
                            slots.iter().map(|&slot| cand_xc_slices[slot]).collect();
                        swept = sweep_largest_first(&within, w_opt, sw, 0.0, threads, &cancel)?;
                    }
                }
                let kept = swept.order.iter().map(|&at| slots[at]).collect();
                for at in &mut swept.order {
                    *at = candidate_cols[slots[*at]];
                }
                basis = (swept.least_share < 1e-6).then_some(swept);
                kept
            }
        };
        kept_slots.sort_by_key(|&slot| candidate_cols[slot]);
        let mut is_kept_slot = vec![false; candidate_cols.len()];
        for &slot in &kept_slots {
            is_kept_slot[slot] = true;
        }
        for (slot, &c) in candidate_cols.iter().enumerate() {
            if !is_kept_slot[slot] {
                expanded.spec.mark_collinear_omitted(c);
            }
        }
        let slope_cols: Vec<usize> = kept_slots
            .iter()
            .map(|&slot| candidate_cols[slot])
            .collect();
        let k_slopes = slope_cols.len();
        let p = k_slopes + 1;
        let df_r_conv = big_n - n_g as f64 - k_slopes as f64;
        if df_r_conv <= 0.0 {
            return Err(SessionError::runtime(2001, "insufficient observations"));
        }

        // Normal equations on the centered slopes only (`A beta = Xc'W yc`); `_cons` is recovered
        // from the means of the transformed variables as `mean(y~) - mean(x~)'beta`.
        let centered_cols: Vec<&[f64]> = kept_slots
            .iter()
            .map(|&slot| transformed[slot].values.as_slice())
            .collect();
        let on_basis: Vec<Vec<f64>> = basis.as_ref().map_or_else(Vec::new, |basis| {
            let taken = basis.order.iter().map(|c| slope_cols.binary_search(c));
            let mut cols: Vec<Vec<f64>> = taken
                .map(|at| centered_cols[at.expect("a kept column")].to_vec())
                .collect();
            basis.to_basis(&mut cols);
            cols
        });
        let fit_cols: Vec<&[f64]> = if basis.is_some() {
            on_basis.iter().map(Vec::as_slice).collect()
        } else {
            centered_cols
        };
        let (mut beta_slopes, a_inv_mat, _, _, _) =
            solve_wls_gram_normal_eq_or_tsqr(&fit_cols, &y_c, w_opt, false, threads, &cancel)?;
        if beta_slopes.iter().any(|v| !v.is_finite())
            || (0..k_slopes).any(|a| (0..k_slopes).any(|c| !a_inv_mat[(a, c)].is_finite()))
        {
            return Err(SessionError::runtime(2001, "insufficient observations"));
        }
        let basis_resid = basis.as_ref().map(|basis| {
            let mut resid = y_c.clone();
            for (col, b) in fit_cols.iter().zip(&beta_slopes) {
                resid.iter_mut().zip(*col).for_each(|(e, x)| *e -= b * x);
            }
            basis.undo(&mut beta_slopes, 1);
            resid
        });
        let x_bar: Vec<f64> = kept_slots
            .iter()
            .map(|&slot| transformed[slot].centre)
            .collect();
        let cons = y_tmean
            - x_bar
                .iter()
                .zip(&beta_slopes)
                .map(|(m, b)| m * b)
                .sum::<f64>();
        let mut beta = beta_slopes.clone();
        beta.push(cons);

        // Residuals, fixed effects and RSS follow Stata's evaluation on the *original* data
        // (black-box derived; bit-identical to Stata 19.5 on exact fixtures): the fit is
        // `r_it = y_it - (x_it'b + _cons)` in double (slopes summed in coefficient order, then
        // `_cons` added), `u_i` is the panel mean of `r_it`, and `e_it = r_it - u_i`.
        let slope_data: Vec<ColumnRef> = slope_cols
            .iter()
            .map(|&c| expanded.full_columns[c].as_column().expect("active column"))
            .collect();
        let xb_fit = stata_linear_fit(n, &slope_data, &beta_slopes, cons);
        let fit_r: Vec<f64> = (0..n).map(|i| y[i] - xb_fit[i]).collect();
        let mut panel_n = vec![0usize; n_g];
        let mut r_sum = vec![0.0; n_g];
        for i in 0..n {
            let g = group_of[i];
            panel_n[g] += 1;
            r_sum[g] += fit_r[i];
        }
        // Weights are constant within a panel, so the panel mean is unweighted.
        let u_g: Vec<f64> = r_sum
            .iter()
            .zip(&panel_n)
            .map(|(s, &m)| s / m as f64)
            .collect();
        let resid: Vec<f64> =
            basis_resid.unwrap_or_else(|| (0..n).map(|i| fit_r[i] - u_g[group_of[i]]).collect());
        let (rss, within_tss, tss): (f64, f64, f64) = match w_opt {
            Some(ws) => {
                let mut rss_acc = 0.0;
                let mut wtss_acc = 0.0;
                let mut tss_acc = 0.0;
                for i in 0..n {
                    let wi = ws[i];
                    rss_acc += wi * resid[i] * resid[i];
                    wtss_acc += wi * y_c[i] * y_c[i];
                    let dy = y[i] - y_grand;
                    tss_acc += wi * dy * dy;
                }
                (rss_acc, wtss_acc, tss_acc)
            }
            None => {
                let mut rss_acc = 0.0;
                let mut wtss_acc = 0.0;
                let mut tss_acc = 0.0;
                for i in 0..n {
                    rss_acc += resid[i] * resid[i];
                    wtss_acc += y_c[i] * y_c[i];
                    let dy = y[i] - y_grand;
                    tss_acc += dy * dy;
                }
                (rss_acc, wtss_acc, tss_acc)
            }
        };

        let rss = exact_rss(rss, &y_c, w_opt);

        // Between fit on the panel means (centered at the grand means; correlations are
        // shift-invariant).
        let between_xb: Vec<f64> = (0..n_g)
            .map(|g| {
                kept_slots
                    .iter()
                    .enumerate()
                    .map(|(a, &slot)| {
                        (transformed[slot].group_means[g] - transformed[slot].mean) * beta[a]
                    })
                    .sum()
            })
            .collect();
        let u_obs: Vec<f64> = (0..n).map(|i| u_g[group_of[i]]).collect();
        let sigma_u = {
            let mean = u_g.iter().sum::<f64>() / n_g as f64;
            let ss: f64 = u_g.iter().map(|u| (u - mean).powi(2)).sum();
            if n_g > 1 {
                (ss / (n_g as f64 - 1.0)).sqrt()
            } else {
                f64::NAN
            }
        };
        let sigma_e = (rss / df_r_conv).sqrt();
        // corr(u_i, Xb) and the overall R-squared ignore every weight type (observed: they equal the
        // unweighted correlations).
        // With no slopes Xb is the constant `_cons`: Stata posts corr, r2_o and r2_b as missing
        // (never the rounding noise a constant column's correlation would give).
        let (corr, r2_o, r2_b) = if k_slopes == 0 {
            (f64::NAN, f64::NAN, f64::NAN)
        } else {
            (
                corr(&u_obs, &xb_fit),
                corr(&xb_fit, &y).powi(2),
                corr(&between_xb, &y_gmean).powi(2),
            )
        };
        // With every slope dropped (e.g. the only regressor is constant within panels) Stata posts
        // missing r2/r2_w/r2_a, except that the other routines post 0.
        let r2_w = if k_slopes == 0 {
            if own_panels { f64::NAN } else { 0.0 }
        } else {
            1.0 - rss / within_tss
        };

        // Group-size statistics (reuse `panel_n`).
        let g_min = *panel_n.iter().min().unwrap_or(&0) as f64;
        let g_max = *panel_n.iter().max().unwrap_or(&0) as f64;
        let g_avg = n as f64 / n_g as f64;

        // Variance estimates.
        let mut scalars: BTreeMap<String, StataScalar> = BTreeMap::new();
        let mut put = |k: &str, v: f64| {
            scalars.insert(
                k.to_string(),
                if v.is_finite() {
                    StataScalar::from_f64(v)
                } else {
                    StataScalar::Missing(StataMissing::Dot)
                },
            );
        };
        // Bread on the centered design `[Xc, 1]`: block-diagonal `diag(A^-1, 1/sum(w))`.
        let mut bread = vec![0.0; p * p];
        for a in 0..k_slopes {
            for c in 0..k_slopes {
                bread[a * p + c] = a_inv_mat[(a, c)];
            }
        }
        bread[p * p - 1] = 1.0 / sw;
        let (mut v_centered, df_r, cluster_info) = match &vce {
            XtVce::Conventional => {
                let s2 = rss / df_r_conv;
                (
                    bread.iter().map(|v| v * s2).collect::<Vec<f64>>(),
                    df_r_conv,
                    None,
                )
            }
            XtVce::Cluster { var, .. } => {
                let col = ds.variable(var).ok_or_else(|| {
                    SessionError::runtime(111, format!("variable {var} not found"))
                })?;
                let (cl_of, n_cl) = if *var == panel {
                    (group_of.clone(), n_g)
                } else {
                    number_cells(col.data(), kept_rows)
                };
                // Panels must be nested within clusters unless `nonest` is specified.
                if !nonest {
                    let mut panel_cluster: Vec<Option<usize>> = vec![None; n_g];
                    for i in 0..n {
                        match panel_cluster[group_of[i]] {
                            None => panel_cluster[group_of[i]] = Some(cl_of[i]),
                            Some(c) if c != cl_of[i] => {
                                return Err(SessionError::runtime(
                                    498,
                                    "panels are not nested within clusters",
                                ));
                            }
                            _ => {}
                        }
                    }
                }
                let g = n_cl as f64;
                // A single cluster carries no between-cluster information: the sandwich is zero
                // (Stata 19.5 posts a zero/rounding-level `e(V)`, observed black-box) instead of
                // dividing by `G - 1 = 0`.
                let v = if n_cl <= 1 {
                    vec![0.0; p * p]
                } else {
                    let dof_denom = if dfadj { df_r_conv } else { big_n - p as f64 };
                    let factor = (g / (g - 1.0)) * ((big_n - 1.0) / dof_denom);
                    let ones = vec![1.0; n];
                    let mut cols = fit_cols.clone();
                    cols.push(&ones);
                    cluster_sandwich(&bread, &cols, w_opt, &resid, (&cl_of, n_cl), factor)
                };
                (v, g - 1.0, Some((var.clone(), n_cl)))
            }
        };
        if let Some(basis) = &basis {
            basis.undo_covariance(&mut v_centered);
            basis.undo_covariance(&mut bread);
        }
        // Back to the reported parametrization `(beta, _cons)` with `_cons = ybar - xbar'beta`:
        // `V = M V_c M'` where `M = [[I, 0], [-xbar', 1]]`.
        let v_solver = reparametrize_cons(&v_centered, &x_bar);

        // Embed into full stripes.
        let k_total = expanded.spec.n_cols();
        let mut solver_to_full: Vec<usize> = slope_cols.clone();
        solver_to_full.push(cons_idx);
        let (b_full, v_full) = embed(&beta, &v_solver, &solver_to_full, k_total);
        let slope_idx: Vec<usize> = (0..k_slopes).collect();

        // Wald F on the slopes (with no slopes: 0 under the conventional VCE, missing when
        // clustered, as Stata posts). A clustered VCE whose slope block is not of full rank has no
        // F, and `e(df_b)` is that rank.
        let (f_stat, slope_rank) = if cluster_info.is_some() {
            let (wald, rank) = wald_invsym(&beta, &v_solver, p, &slope_idx);
            let full = rank == k_slopes && k_slopes > 0;
            (if full { wald / rank as f64 } else { f64::NAN }, rank)
        } else if k_slopes == 0 {
            (0.0, 0)
        } else {
            // Conventional VCE: Stata's model F, (mss / K) / (rss / df_r), equal to the Wald form
            // in exact arithmetic and to Stata's value when its rss carries rounding.
            let f = ((within_tss - rss) / k_slopes as f64) / (rss / df_r_conv);
            (f, k_slopes)
        };
        // Stata 19.5 posts `e(rank) = rank(e(V))` (observed black-box): a regressor whose grand mean
        // dwarfs its within variation (`x + 1e8`) leaves `_cons` numerically determined by the
        // slopes, so the rank drops below the parameter count while every slope is still estimated.
        // Clusters that nest the panels without being the panels count eigenvalues instead.
        let v_rank = match &cluster_info {
            Some(_) if !own_panels && !legacy => eigenvalue_rank(&v_solver, p, 1e-9),
            _ => sym_invsym_pivoted(&v_full, k_total).1,
        };
        // Analytic weights (normalized to sum to N) add 0.5 * sum(ln w_i); pweights do not.
        let ln_w_term = match (wkind, w_opt) {
            (Some(WeightKind::Analytic), Some(ws)) => 0.5 * ws.iter().map(|v| v.ln()).sum::<f64>(),
            _ => 0.0,
        };
        let ll = -0.5 * big_n * (1.0 + (2.0 * std::f64::consts::PI).ln() + (rss / big_n).ln())
            + ln_w_term;
        let ll_0 =
            -0.5 * big_n * (1.0 + (2.0 * std::f64::consts::PI).ln() + (within_tss / big_n).ln())
                + ln_w_term;
        put("N", big_n);
        put("N_g", n_g as f64);
        put("g_min", g_min);
        put("g_avg", g_avg);
        put("g_max", g_max);
        put("Tbar", g_avg);
        put("Tcon", if g_min == g_max { 1.0 } else { 0.0 });
        put("df_a", n_g as f64 - 1.0);
        put("df_b", slope_rank as f64);
        put("rss", rss);
        put("tss", tss);
        put("mss", within_tss - rss);
        put("r2", r2_w);
        put("r2_w", r2_w);
        put("r2_o", r2_o);
        put("r2_b", r2_b);
        put("sigma_u", sigma_u);
        put("ui", sigma_u);
        put("sigma_e", sigma_e);
        put("sigma", (sigma_u.powi(2) + sigma_e.powi(2)).sqrt());
        put("rho", sigma_u.powi(2) / (sigma_u.powi(2) + sigma_e.powi(2)));
        put("corr", corr);
        // An exact fit has no log likelihood (it is `.` behind `nonest` and `dfadj`).
        for (name, value) in [("ll", ll), ("ll_0", ll_0)] {
            if value.is_finite() || legacy {
                put(name, value);
            }
        }
        if own_panels {
            // `e(sum_w)` is the raw weight total, before the rescaling to N.
            put(
                "sum_w",
                sample.weights().map_or(n as f64, |ws| ws.iter().sum()),
            );
        }
        // `e()` entries that tell the three routines apart.
        let stripe = |name: &str| vec![(String::new(), name.to_string())];
        let mut extra_matrices = BTreeMap::new();
        let mut routine_macros = vec![("estmethod", "xtreg_fe_13")];
        if !legacy {
            put("k_absorb", n_g as f64);
            routine_macros = vec![
                ("estmethod", if own_panels { "xtreg_fe" } else { "MAP" }),
                ("absvar", panel.as_str()),
                ("Tbar__CL", "Mean of group sizes"),
            ];
            let mut add = |name: &str, row: &str, value: f64| {
                let matrix = float_matrix(stripe(row), stripe(&panel), &[value]);
                extra_matrices.insert(name.to_string(), matrix);
            };
            add(
                "kabsorb",
                if own_panels { "r1" } else { "absvar" },
                n_g as f64,
            );
            if !own_panels {
                let mut panel_weight = vec![0.0; n_g];
                for i in 0..n {
                    panel_weight[group_of[i]] += match (wkind, w_opt) {
                        (Some(WeightKind::Frequency), Some(ws)) => ws[i],
                        _ => 1.0,
                    };
                }
                let singletons = panel_weight.iter().filter(|&&t| t == 1.0).count();
                add("ksingle", "singletons", singletons as f64);
                add("dfabsorb", "df", n_g as f64 - 1.0);
                routine_macros.extend([("apm", "projection"), ("map_method", "projection")]);
                for (name, value) in [
                    ("df_ax", 0.0),
                    ("adjdf", 0.0),
                    ("tss_w", within_tss),
                    ("tss_xt", within_tss),
                    ("mss_w", within_tss - rss),
                ] {
                    put(name, value);
                }
            }
            if cluster_info.is_none() && rss == 0.0 {
                let (_, inverse) = embed(
                    &beta,
                    &reparametrize_cons(&bread, &x_bar),
                    &solver_to_full,
                    k_total,
                );
                let stripes = expanded.spec.stripes();
                let inverse = float_matrix(stripes.clone(), stripes, &inverse);
                extra_matrices.insert(UNSCALED_INVERSE.to_string(), inverse);
            }
            if cluster_info.is_some() {
                // The inverse cross products and their degrees of freedom. The panel routine uses
                // the raw weights; the other one names the columns as they were before the within
                // transformation.
                let raw_total = match sample.weights() {
                    Some(ws) if own_panels => ws.iter().sum(),
                    _ => sw,
                };
                let inverse: Vec<f64> = reparametrize_cons(&bread, &x_bar)
                    .iter()
                    .map(|v| v * sw / raw_total)
                    .collect();
                let stripes = model_stripes.unwrap_or_else(|| expanded.spec.stripes());
                let (_, model_based) = embed(&beta, &inverse, &solver_to_full, k_total);
                extra_matrices.insert(
                    "V_modelbased".to_string(),
                    float_matrix(stripes.clone(), stripes, &model_based),
                );
                put("rank_mb", p as f64);
                let absorbed = if own_panels { n_g - 1 } else { 0 };
                put("df_r_mb", big_n - (p + absorbed) as f64);
            }
        }
        if !legacy {
            put("rc", 0.0);
            put("p", ftail(k_slopes as f64, df_r, f_stat));
        }
        if !rhs_raw.is_empty() || cluster_info.is_none() {
            put("F", f_stat);
        } else if legacy {
            return Err(SessionError::runtime(302, "last test not found"));
        }
        put("df_r", df_r);
        match &cluster_info {
            None => {
                put("rank", v_rank as f64);
                put("df_m", (p - 1) as f64 + n_g as f64 - 1.0);
                put("rmse", sigma_e);
                put("r2_a", 1.0 - (1.0 - r2_w) * (big_n - 1.0) / df_r_conv);
                // F test that all u_i = 0: pooled OLS on the untransformed data via streaming
                // centered Gram + automatic TSQR fallback (zero `n * p` dense matrix copy). Behind
                // `nonest` and `dfadj` it takes back every regressor that varies within panels, even
                // one that is collinear there.
                let raw = |slots: &[usize]| -> Vec<&[f64]> {
                    slots.iter().map(|&slot| raw_cols[slot + 1]).collect()
                };
                let pooled_slots: Vec<usize> = if legacy {
                    let varying: Vec<usize> = (0..candidate_cols.len())
                        .filter(|&slot| above_sweep_floor(cand_xc_slices[slot], w_opt))
                        .collect();
                    let kept = screen(&raw(&varying), true, COLLINEAR_TOL)?.kept_slots;
                    kept.into_iter().map(|at| varying[at]).collect()
                } else {
                    kept_slots
                };
                let (bp_slopes, _, bp_x_means, bp_y_mean, _) = solve_wls_gram_normal_eq_or_tsqr(
                    &raw(&pooled_slots),
                    &y,
                    w_opt,
                    true,
                    threads,
                    &cancel,
                )?;
                if bp_slopes.iter().all(|v| v.is_finite()) && bp_y_mean.is_finite() {
                    // Pooled residuals evaluated like the within ones (`y - (x'b_p + a_p)` in
                    // double on the original data), so both RSS carry the same rounding.
                    let a_p = bp_y_mean
                        - bp_x_means
                            .iter()
                            .zip(&bp_slopes)
                            .map(|(&xm, &b)| b * xm)
                            .sum::<f64>();
                    let columns = pooled_slots.iter().map(|&slot| candidate_cols[slot]);
                    let columns: Vec<ColumnRef> = columns
                        .map(|c| expanded.full_columns[c].as_column().expect("active column"))
                        .collect();
                    let fit = stata_linear_fit(n, &columns, &bp_slopes, a_p);
                    let rss_pooled: f64 = (0..n)
                        .map(|i| {
                            let d = y[i] - fit[i];
                            w_opt.map_or(1.0, |ws| ws[i]) * d * d
                        })
                        .sum();
                    let df_a = n_g as f64 - 1.0;
                    let f_f = ((rss_pooled - rss) / df_a) / (rss / df_r_conv);
                    put("F_f", f_f);
                    if own_panels {
                        put("r2_c", 1.0 - rss_pooled / tss);
                        put("p_f", ftail(df_a, df_r_conv, f_f));
                    }
                }
            }
            Some((_, n_cl)) => {
                let rank = v_rank as f64;
                put("rank", rank);
                put(
                    "df_m",
                    if dfadj {
                        slope_rank as f64 + n_g as f64 - 1.0
                    } else {
                        (rank - 1.0).max(0.0)
                    },
                );
                put("rmse", (rss / (big_n - p as f64)).sqrt());
                put(
                    "r2_a",
                    1.0 - (1.0 - r2_w) * (big_n - 1.0) / (big_n - p as f64),
                );
                put("N_clust", *n_cl as f64);
            }
        }

        let mut macros = BTreeMap::new();
        for (k, v) in [
            ("cmd", "xtreg"),
            ("predict", "xtrefe_p"),
            ("model", "fe"),
            ("properties", "b V"),
            ("estat_cmd", "xtreg_estat"),
            ("_r_z_abs__CL", "|t|"),
            ("_r_z__CL", "t"),
        ]
        .into_iter()
        .chain(routine_macros)
        {
            macros.insert(k.to_string(), v.to_string());
        }
        // Black-box Stata 19.5: the plain routine came with version 14.
        if own_panels && session.version_num() < 14.0 {
            macros.remove("estmethod");
        }
        command.put_macros(
            &mut macros,
            if dfadj || nonest {
                "E U UE SCore STDP XBU"
            } else {
                "E U UE SCore STDP XBU XBD D"
            },
        );
        if legacy {
            macros.remove("marginsprop");
        }
        macros.insert("depvar".to_string(), depvar.clone());
        macros.insert("ivar".to_string(), panel.clone());
        // `xtreg, fe` posts e(ivar) but no e(tvar), even when the panel is xtset with a time var.
        match &cluster_info {
            None => {
                macros.insert("vce".to_string(), "conventional".to_string());
            }
            Some((var, _)) => {
                macros.insert("vce".to_string(), "cluster".to_string());
                macros.insert("vcetype".to_string(), "Robust".to_string());
                macros.insert("clustvar".to_string(), var.clone());
            }
        }
        if let Some(wt) = &weight {
            macros.insert("wtype".to_string(), wt.kind.stata_name().to_string());
            macros.insert("wexp".to_string(), wt.stata_wexp());
        }

        if legacy {
            mark_zero_terms(&mut expanded.spec, &b_full, &v_full);
        }
        EstimationResult {
            cmd: "xtreg".to_string(),
            depvar,
            title: "Fixed-effects (within) regression".to_string(),
            stripes: expanded.spec.stripes(),
            b: b_full,
            v: v_full,
            scalars,
            macros,
            extra_matrices,
            esample: Vec::new(),
            design: expanded.spec,
            absorbed_fe: vec![panel_effects(&panel, &group_values, &u_g)],
            absorbed_constant_shift: 0.0,
            prediction_link: PredictionLink::Linear,
            use_t_dist: true,
            areg_sample_signature: None,
            ml_model: None,
            anova_state: None,
        }
    };
    publish(result, &sample, session, level, display)
}

/// Between-effects panel estimator (`xtreg ..., be [wls]`).
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn exec_xtreg_be(
    session: &mut StataSession,
    command: &XtCommand<'_>,
    varlist: &str,
    if_expr: Option<String>,
    in_range: Option<crate::commands::InRange>,
    panel: &str,
    wls: bool,
    level: f64,
    display: crate::estimation::result::DisplayOptions,
) -> Result<(), SessionError> {
    let XtVarlist {
        depvar,
        parsed_rhs,
        required_numeric_vars,
        ..
    } = parse_xt_varlist(session, varlist, panel)?;
    let mut role = SampleRoleSpec {
        if_expr,
        in_range,
        required_numeric_vars,
        ..SampleRoleSpec::default()
    };
    let sample = panel_sample(session, panel, &mut role, false)?;
    check_time_variable(session)?;
    let n = sample.n_kept();
    let threads = session.processors();
    let cancel = session.cancel_token().clone();

    let result = {
        let ds = session.dataset();
        let kept_rows = sample.kept_rows();
        let y = extract_numeric_cow(ds, &depvar, kept_rows)?;
        let panel_vals = extract_numeric_cow(ds, panel, kept_rows)?;
        let (group_of, first_row) = number_groups(&panel_vals);
        let group_values: Vec<f64> = first_row.iter().map(|&i| panel_vals[i]).collect();
        let n_g = group_values.len();
        if n_g < 2 || n < 3 {
            return Err(SessionError::runtime(2001, "insufficient observations"));
        }
        let mut panel_n = vec![0usize; n_g];
        let mut y_sum = vec![0.0; n_g];
        for i in 0..n {
            let g = group_of[i];
            panel_n[g] += 1;
            y_sum[g] += y[i];
        }
        let t_f: Vec<f64> = panel_n.iter().map(|&c| c as f64).collect();
        let y_m: Vec<f64> = y_sum.iter().zip(&t_f).map(|(s, t)| s / t).collect();

        let mut expanded = expand_design_matrix_borrowed(ds, &sample, &parsed_rhs, "", true)?;
        let cons_idx = expanded.spec.n_cols() - 1;
        let candidate_cols: Vec<usize> = expanded
            .spec
            .active_col_indices()
            .into_iter()
            .filter(|&c| c != cons_idx)
            .collect();

        let mut x_means: Vec<Vec<f64>> = Vec::with_capacity(candidate_cols.len());
        for &c in &candidate_cols {
            let col = expanded.full_columns[c].as_column().expect("active column");
            let mut sums = vec![0.0; n_g];
            if let Some((rows, values)) = col.listed(0, n) {
                // Adding the zeros of the other rows would change nothing.
                for_each_listed(rows, values, |row, x| sums[group_of[row]] += x);
            } else {
                for (&g, x) in group_of.iter().zip(col.whole()) {
                    sums[g] += x;
                }
            }
            for g in 0..n_g {
                sums[g] /= t_f[g];
            }
            x_means.push(sums);
        }

        // Balanced panels ignore `wls`. Its panel-size weights are normalized to sum to `N_g`
        // (matching Stata `aweight=T_i` scaling of `e(rss)`, `e(mss)`, and `e(rmse)` while leaving
        // `b`, `V`, `F`, `r2` exact).
        let wls = wls && panel_n.iter().any(|&t| t != panel_n[0]);
        let w_be_norm: Option<Vec<f64>> = wls.then(|| {
            let scale = n_g as f64 / n as f64;
            t_f.iter().map(|&ti| ti * scale).collect()
        });
        let w_be_opt: Option<&[f64]> = w_be_norm.as_deref();
        let wt = |g: usize| w_be_opt.map_or(1.0, |ws| ws[g]);
        let all_means: Vec<&[f64]> = x_means.iter().map(Vec::as_slice).collect();
        let between = stream_centered_gram(&all_means, None, w_be_opt, threads, &cancel)?;
        let basis = largest_norm_basis(&between.gram, all_means.len());
        let basis_cols: Vec<usize> = basis.iter().map(|&s| candidate_cols[s]).collect();
        let xm_slices: Vec<&[f64]> = basis.iter().map(|&s| x_means[s].as_slice()).collect();
        let sol = solve_ols_pivoted(
            &basis_cols,
            &xm_slices,
            &y_m,
            w_be_opt,
            true,
            threads,
            &cancel,
        )?;
        let kept_slots: Vec<usize> = sol.kept_slots.iter().map(|&s| basis[s]).collect();
        for (slot, &c) in candidate_cols.iter().enumerate() {
            if !kept_slots.contains(&slot) {
                expanded.spec.mark_collinear_omitted(c);
            }
        }
        let slope_cols: Vec<usize> = kept_slots.iter().map(|&s| candidate_cols[s]).collect();
        let k_slopes = slope_cols.len();
        let p = k_slopes + 1;
        let df_r = n_g as f64 - p as f64;

        let kept_xm: Vec<&[f64]> = kept_slots.iter().map(|&s| x_means[s].as_slice()).collect();
        let b_slopes = sol.b;
        let a_inv_mat = sol.xtx_inv;
        let xm_bar: Vec<f64> = sol.kept_slots.iter().map(|&s| sol.x_means[s]).collect();
        let ym_bar = sol.y_mean;
        let cons = ym_bar
            - xm_bar
                .iter()
                .zip(&b_slopes)
                .map(|(m, b)| m * b)
                .sum::<f64>();
        let mut beta = b_slopes.clone();
        beta.push(cons);

        let sw_b: f64 = w_be_opt.map_or(n_g as f64, |ws| ws.iter().sum());
        let mut rss_b = 0.0;
        let mut tss_b = 0.0;
        let xb_b = stata_linear_fit(n_g, &kept_xm, &b_slopes, cons);
        for g in 0..n_g {
            let fit = xb_b[g];
            let wg = wt(g);
            let r = y_m[g] - fit;
            let dy = y_m[g] - ym_bar;
            rss_b += wg * r * r;
            tss_b += wg * dy * dy;
        }
        // An exact fit (always the case with `df_r = 0`) has `e(rss) = 0`, a zero `e(V)`, a missing
        // F test and no `e(ll)`.
        let exact = df_r == 0.0 || exact_rss(rss_b, &y_m, w_be_opt) == 0.0;
        if exact {
            rss_b = 0.0;
        }
        let s2_b = if exact { 0.0 } else { rss_b / df_r };
        let mut v_centered = vec![0.0; p * p];
        for a in 0..k_slopes {
            for c in 0..k_slopes {
                v_centered[a * p + c] = a_inv_mat[(a, c)] * s2_b;
            }
        }
        v_centered[p * p - 1] = s2_b / sw_b;
        let v_solver = reparametrize_cons(&v_centered, &xm_bar);

        let slope_data: Vec<ColumnRef> = slope_cols
            .iter()
            .map(|&c| expanded.full_columns[c].as_column().expect("active column"))
            .collect();
        let xb_o = stata_linear_fit(n, &slope_data, &b_slopes, cons);
        let y_w: Vec<f64> = (0..n).map(|i| y[i] - y_m[group_of[i]]).collect();
        let xb_w: Vec<f64> = (0..n).map(|i| xb_o[i] - xb_b[group_of[i]]).collect();
        let u_g: Vec<f64> = y_m.iter().zip(&xb_b).map(|(y, xb)| y - xb).collect();
        let r2_b = if tss_b <= 0.0 {
            f64::NAN
        } else if k_slopes == 0 {
            0.0
        } else {
            1.0 - rss_b / tss_b
        };
        // A constant prediction correlates with nothing.
        let (r2_w, r2_o) = if b_slopes.iter().all(|&b| b == 0.0) {
            (f64::NAN, f64::NAN)
        } else {
            (corr(&xb_w, &y_w).powi(2), corr(&xb_o, &y).powi(2))
        };
        let f_stat = if k_slopes == 0 {
            0.0
        } else if exact {
            f64::NAN
        } else {
            ((tss_b - rss_b) / k_slopes as f64) / s2_b
        };

        let k_total = expanded.spec.n_cols();
        let mut solver_to_full = slope_cols;
        solver_to_full.push(cons_idx);
        let (b_full, v_full) = embed(&beta, &v_solver, &solver_to_full, k_total);
        let g_min = *panel_n.iter().min().unwrap_or(&0) as f64;
        let g_max = *panel_n.iter().max().unwrap_or(&0) as f64;
        let g_avg = n as f64 / n_g as f64;
        let mut scalars = BTreeMap::new();
        let mut put = |k: &str, v: f64| {
            scalars.insert(
                k.to_string(),
                if v.is_finite() {
                    StataScalar::from_f64(v)
                } else {
                    StataScalar::Missing(StataMissing::Dot)
                },
            );
        };
        put("N", n as f64);
        put("N_g", n_g as f64);
        put("g_min", g_min);
        put("g_avg", g_avg);
        put("g_max", g_max);
        put("Tbar", g_avg);
        put("Tcon", if g_min == g_max { 1.0 } else { 0.0 });
        put("df_m", k_slopes as f64);
        put("df_r", df_r);
        put("rss", rss_b);
        put("mss", tss_b - rss_b);
        put("r2", r2_b);
        put("r2_b", r2_b);
        put("r2_w", r2_w);
        put("r2_o", r2_o);
        put("r2_a", 1.0 - (1.0 - r2_b) * (n_g as f64 - 1.0) / df_r);
        put("rmse", s2_b.sqrt());
        put("F", f_stat);
        put("p", ftail(k_slopes as f64, df_r, f_stat));
        put("rank", sym_invsym_pivoted(&v_full, k_total).1 as f64);
        put("sum_w", if wls { n as f64 } else { n_g as f64 });
        // Gaussian log likelihoods of the regression on the panel means; `wls` adds the
        // normalized analytic-weight term.
        let ln_w: f64 = w_be_opt.map_or(0.0, |ws| ws.iter().map(|w| w.ln()).sum());
        let gaussian_ll = |ss: f64| {
            let g = n_g as f64;
            0.5 * (ln_w - g * (1.0 + (2.0 * std::f64::consts::PI).ln() + (ss / g).ln()))
        };
        if !exact {
            put("ll", gaussian_ll(rss_b));
        }
        if tss_b > 0.0 {
            put("ll_0", gaussian_ll(tss_b));
        }
        // `e(beta)`: slopes in standard-deviation units of the panel means; missing for columns
        // without between variation (base levels included).
        let mut beta_std = vec![f64::NAN; k_total - 1];
        for (slot, &c) in candidate_cols.iter().enumerate() {
            let mean = between.means[slot];
            let ss = between.gram[slot * candidate_cols.len() + slot];
            if ss > 1e-26 * n_g as f64 * mean * mean {
                beta_std[c] = b_full[c] * (ss / tss_b).sqrt();
            }
        }

        let mut macros = BTreeMap::new();
        for (k, v) in [
            ("cmd", "xtreg"),
            ("predict", "xtrefe_p"),
            ("marginstok", "XB default"),
            ("_r_z_abs__CL", "|t|"),
            ("_r_z__CL", "t"),
            ("model", "be"),
            ("vce", "conventional"),
            ("properties", "b V"),
            ("title", "Between regression (regression on group means)"),
            ("estat_cmd", "xtreg_estat"),
        ] {
            macros.insert(k.to_string(), v.to_string());
        }
        macros.insert("depvar".to_string(), depvar.clone());
        macros.insert("ivar".to_string(), panel.to_string());
        command.put_macros(&mut macros, "E U UE SCore STDP XBU");
        // Black-box Stata 19.5: the trailing blank is its own, and balanced panels post no `typ`.
        if wls {
            macros.insert("typ".to_string(), "WLS ".to_string());
        }
        if b_slopes.iter().all(|&b| b == 0.0) {
            mark_zero_terms(&mut expanded.spec, &b_full, &v_full);
        }
        let stripes = expanded.spec.stripes();
        let beta_names = (stripes[..k_total - 1].iter())
            .map(|(eq, name)| (eq.clone(), name.trim_start_matches("o.").to_string()))
            .collect();
        let beta_matrix = float_matrix(
            vec![(String::new(), "r1".to_string())],
            beta_names,
            &beta_std,
        );
        let extra_matrices = if k_total > 1 {
            BTreeMap::from([("beta".to_string(), beta_matrix)])
        } else {
            BTreeMap::new()
        };

        EstimationResult {
            cmd: "xtreg".to_string(),
            depvar,
            title: "Between regression (regression on group means)".to_string(),
            stripes,
            b: b_full,
            v: v_full,
            scalars,
            macros,
            extra_matrices,
            esample: Vec::new(),
            design: expanded.spec,
            absorbed_fe: vec![panel_effects(panel, &group_values, &u_g)],
            absorbed_constant_shift: 0.0,
            prediction_link: PredictionLink::Linear,
            use_t_dist: true,
            areg_sample_signature: None,
            ml_model: None,
            anova_state: None,
        }
    };
    publish(result, &sample, session, level, display)
}

/// The columns of the outcome and the regressors, if the regressors are different variables of the data
/// without operators, and few enough for one bit each.
fn plain_columns(ds: &StataDataset, depvar: &str, rhs: &ParsedTermList) -> Option<Vec<usize>> {
    const MOST: usize = 31;
    let mut columns = vec![ds.variable_index(depvar)?];
    for term in &rhs.terms {
        let [FactorAtom::Continuous { var, omitted, .. }] = term.atoms.as_slice() else {
            return None;
        };
        let column = ds.variable_index(var)?;
        if *omitted || columns[1..].contains(&column) || columns.len() == MOST {
            return None;
        }
        columns.push(column);
    }
    Some(columns)
}

/// Random-effects GLS panel estimator (`xtreg ... [, re sa theta vce(conventional|robust|cluster)]`).
#[allow(clippy::too_many_lines, clippy::too_many_arguments)]
fn exec_xtreg_re(
    session: &mut StataSession,
    command: &XtCommand<'_>,
    varlist: &str,
    if_expr: Option<String>,
    in_range: Option<crate::commands::InRange>,
    panel: &str,
    vce: &XtVce,
    sa: bool,
    nonest: bool,
    level: f64,
    display: crate::estimation::result::DisplayOptions,
) -> Result<(), SessionError> {
    let XtVarlist {
        depvar,
        parsed_rhs,
        required_numeric_vars,
        ..
    } = parse_xt_varlist(session, varlist, panel)?;
    let mut role = SampleRoleSpec {
        if_expr,
        in_range,
        required_numeric_vars,
        ..SampleRoleSpec::default()
    };
    let sample = panel_sample(session, panel, &mut role, false)?;
    let n = sample.n_kept();
    // Black-box Stata 19.5: `xtreg, re` takes factor levels and its first collinearity check from
    // every row with nonmissing model variables, ignoring `if`/`in`, `by` and missing panel values,
    // unlike the other models: levels absent from the sample stay in `e(b)` as omitted columns.
    // (A regressor such as `i.id` still requires the panel variable.)
    role.required_numeric_vars.remove(0);
    // For plain regressors the outcome of this check is the same in every group of a loop.
    let plain = plain_columns(session.dataset(), &depvar, &parsed_rhs);
    let known = (plain.as_deref())
        .and_then(|columns| recall(session.dataset(), Question::Independent, columns));
    let wide_sample = match known {
        Some(_) => None,
        None => Some(unrestricted_sample(session, &mut role)?).filter(|w| w.n_kept() > n),
    };
    let threads = session.processors();
    let cancel = session.cancel_token().clone();

    let result = {
        let ds = session.dataset();
        let kept_rows = sample.kept_rows();
        let y = extract_numeric_cow(ds, &depvar, kept_rows)?;
        let panel_vals = extract_numeric_cow(ds, panel, kept_rows)?;
        let (group_of, pivot_of) = number_groups(&panel_vals);
        let group_values: Vec<f64> = pivot_of.iter().map(|&i| panel_vals[i]).collect();
        let n_g = group_values.len();
        if n_g < 2 {
            return Err(SessionError::runtime(2001, "insufficient observations"));
        }
        let mut panel_n = vec![0usize; n_g];
        for &g in &group_of {
            panel_n[g] += 1;
        }
        let t_f: Vec<f64> = panel_n.iter().map(|&c| c as f64).collect();

        let design_sample = wide_sample.as_ref().unwrap_or(&sample);
        let mut expanded = expand_design_matrix_borrowed(ds, design_sample, &parsed_rhs, "", true)?;
        let cons_idx = expanded.spec.n_cols() - 1;
        let mut candidate_cols: Vec<usize> = expanded
            .spec
            .active_col_indices()
            .into_iter()
            .filter(|&c| c != cons_idx)
            .collect();
        candidate_cols.sort_by_key(|&c| screen_class(&expanded.spec.columns[c]));
        // The first check sweeps the raw cross products in this order behind `_cons` and the
        // outcome: a column goes when too little of its sum of squares is left (`1e4 + runiform()`,
        // `year^2` after `year`, the outcome itself), and it goes from every later step too.
        let kept_slots: Vec<usize> = if let Some(known) = known {
            let slots = 0..=candidate_cols.len();
            slots.filter(|slot| (known >> slot) & 1 == 1).collect()
        } else {
            let wide_y = extract_numeric_cow(ds, &depvar, design_sample.kept_rows())?;
            let cols: Vec<&[f64]> = std::iter::once(wide_y.as_ref())
                .chain(
                    (candidate_cols.iter())
                        .map(|&c| expanded.full_columns[c].as_slice().expect("active slice")),
                )
                .collect();
            let screen = screen_collinear_sequential(
                &cols,
                design_sample.n_kept(),
                None,
                None,
                true,
                false,
                COLLINEAR_TOL,
                threads,
                &cancel,
            )?;
            let mut slots = screen.kept_slots;
            slots.retain(|&s| s == 0 || above_sweep_floor(cols[s], None));
            if let Some(columns) = &plain {
                let known = slots.iter().fold(0, |known, slot| known | (1 << slot));
                remember(ds, Question::Independent, columns, known);
            }
            slots
        };
        if !kept_slots.contains(&0) {
            return Err(SessionError::runtime(2000, "no observations"));
        }
        let mut kept: Vec<usize> = (kept_slots.iter())
            .filter(|&&s| s > 0)
            .map(|&s| candidate_cols[s - 1])
            .collect();
        kept.sort_unstable();
        for &c in candidate_cols.iter().filter(|c| !kept.contains(c)) {
            expanded.spec.mark_collinear_omitted(c);
        }
        candidate_cols = kept;
        if let Some(wide) = &wide_sample {
            // Keep only the estimation-sample rows (a subset of the wide rows, both ascending).
            let mut sample_rows = kept_rows.iter().peekable();
            let positions: Vec<usize> = (wide.kept_rows().iter().enumerate())
                .filter(|(_, row)| sample_rows.next_if_eq(row).is_some())
                .map(|(pos, _)| pos)
                .collect();
            for &c in &candidate_cols {
                let col = expanded.full_columns[c].as_slice().expect("active slice");
                expanded.full_columns[c] =
                    DesignColumnView::Owned(positions.iter().map(|&i| col[i]).collect());
            }
        }

        // Panel means and within deviations of the outcome and every candidate column, in two passes
        // from the first value of the panel: a column that does not vary in time has deviations of
        // exactly 0.0, even for values like 0.1.
        let groups = Groups {
            of_row: &group_of,
            first_row: &pivot_of,
            weights: None,
            weight_of_group: &t_f,
            weight: n as f64,
        };
        let raw_cols: Vec<&[f64]> = std::iter::once(y.as_ref())
            .chain(
                (candidate_cols.iter())
                    .map(|&c| expanded.full_columns[c].as_slice().expect("active slice")),
            )
            .collect();
        let mut distances =
            side_by_side(n, &raw_cols, threads, |columns| groups.distances(columns));
        let Distances {
            group_means: y_m,
            values: y_w,
        } = distances.remove(0);
        let (x_means, x_within): (Vec<Vec<f64>>, Vec<Vec<f64>>) = distances
            .into_iter()
            .map(|x| (x.group_means, x.values))
            .unzip();

        // Step 1: Within estimator for sigma_e^2.
        let xw_slices: Vec<&[f64]> = x_within.iter().map(Vec::as_slice).collect();
        let within_gram = stream_uncentered_gram(&xw_slices, None, None, threads, &cancel)?.gram;
        let w_kept = largest_norm_basis(&within_gram, xw_slices.len());
        let k_w = w_kept.len();
        let df_w = n as f64 - n_g as f64 - k_w as f64;
        if df_w <= 0.0 {
            return Err(SessionError::runtime(2001, "insufficient observations"));
        }
        let (s2_e, bf_slopes, vf_slopes) = {
            let kept_xw: Vec<&[f64]> = w_kept.iter().map(|&s| x_within[s].as_slice()).collect();
            let (bw, xw_inv, _, _, _) =
                solve_wls_gram_normal_eq_or_tsqr(&kept_xw, &y_w, None, false, threads, &cancel)?;
            let fit = stata_linear_fit(n, &kept_xw, &bw, 0.0);
            let rss_w: f64 = (y_w.iter().zip(&fit))
                .map(|(y, fit)| (y - fit) * (y - fit))
                .sum();
            let s2 = exact_rss(rss_w, &y_w, None) / df_w;
            let vw: Vec<f64> = (0..k_w * k_w)
                .map(|i| s2 * xw_inv[(i / k_w, i % k_w)])
                .collect();
            (s2, bw, vw)
        };

        // Step 2: Between estimator for sigma_u^2 (unweighted between OLS for both default
        // and Swamy-Arora `sa`, matching black-box Stata 19.5 on unbalanced panels).
        let all_means: Vec<&[f64]> = x_means.iter().map(Vec::as_slice).collect();
        let between = stream_centered_gram(&all_means, None, None, threads, &cancel)?;
        let b_kept = largest_norm_basis(&between.gram, all_means.len());
        let k_b = b_kept.len();
        let df_b = n_g as f64 - k_b as f64 - 1.0;
        let s2_u = if df_b > 0.0 {
            let kept_xm: Vec<&[f64]> = b_kept.iter().map(|&s| all_means[s]).collect();
            let (bb, _, xm_bar, ym_bar, _) =
                solve_wls_gram_normal_eq_or_tsqr(&kept_xm, &y_m, None, true, threads, &cancel)?;
            let bc = ym_bar - xm_bar.iter().zip(&bb).map(|(m, b)| m * b).sum::<f64>();
            let fit = stata_linear_fit(n_g, &kept_xm, &bb, bc);
            if sa {
                let rss_bw: f64 = (0..n_g)
                    .map(|g| {
                        let r = y_m[g] - fit[g];
                        t_f[g] * r * r
                    })
                    .sum();
                let rss_bw = exact_rss(rss_bw, &y_m, Some(&t_f));
                // Center slope columns at their observation-weighted means before forming
                // `X'TX` and `X'T^2X`: shifting `X -> X*S` preserves `tr((X'TX)^-1 X'T^2X)`
                // identically while preventing catastrophic normal-equation conditioning loss
                // on shifted regressors (`x + 1e6`).
                let w_means: Vec<f64> = (0..k_b)
                    .map(|a| (0..n_g).map(|g| t_f[g] * kept_xm[a][g]).sum::<f64>() / (n as f64))
                    .collect();
                let pb = k_b + 1;
                // `[X - w_means, 1]` with the rows scaled by `scale`.
                let rows = |scale: &dyn Fn(f64) -> f64| -> Vec<f64> {
                    (t_f.iter().enumerate())
                        .flat_map(|(g, &t)| {
                            let slopes = kept_xm.iter().zip(&w_means).map(move |(x, m)| x[g] - m);
                            let factor = scale(t);
                            slopes.chain([1.0]).map(move |v| factor * v)
                        })
                        .collect()
                };
                let plain = rows(&|_| 1.0);
                let xtx = summed_products(&rows(&|t| t), &plain, n_g, pb, 0.0);
                let xt2x = summed_products(&rows(&|t| t * t), &plain, n_g, pb, 0.0);
                let inv = invert_square_gauss_jordan(&xtx, pb)
                    .ok_or_else(|| SessionError::runtime(2001, "insufficient observations"))?;
                let mut tr_term = 0.0;
                for a in 0..pb {
                    for c in 0..pb {
                        tr_term += inv[a * pb + c] * xt2x[c * pb + a];
                    }
                }
                let denom = n as f64 - tr_term;
                if denom > 0.0 {
                    ((rss_bw - df_b * s2_e) / denom).max(0.0)
                } else {
                    0.0
                }
            } else {
                let rss_b: f64 = (0..n_g)
                    .map(|g| {
                        let r = y_m[g] - fit[g];
                        r * r
                    })
                    .sum();
                let t_h = n_g as f64 / t_f.iter().map(|&t| 1.0 / t).sum::<f64>();
                (exact_rss(rss_b, &y_m, None) / df_b - s2_e / t_h).max(0.0)
            }
        } else {
            0.0
        };

        // Two zero variance components leave the GLS weights missing on every row.
        if s2_e == 0.0 && s2_u == 0.0 {
            return Err(SessionError::runtime(2000, "no observations"));
        }

        // Step 3: Quasi-demeaning GLS transformation (y*, X*, 1 - theta_i).
        let theta: Vec<f64> = t_f
            .iter()
            .map(|&ti| {
                let denom = ti * s2_u + s2_e;
                if denom > 0.0 && s2_u > 0.0 {
                    1.0 - (s2_e / denom).sqrt()
                } else {
                    0.0
                }
            })
            .collect();
        // Rows with a missing cluster value stay in every step above but leave the GLS regression.
        let clusters: Option<(Vec<Option<usize>>, usize)> = match vce {
            XtVce::Conventional => None,
            XtVce::Cluster { var, .. } => {
                let col = ds.variable(var).ok_or_else(|| {
                    SessionError::runtime(111, format!("variable {var} not found"))
                })?;
                Some(number_clusters(col.data(), kept_rows))
            }
        };
        let gls_rows: Vec<usize> = (0..n)
            .filter(|&i| clusters.as_ref().is_none_or(|(of, _)| of[i].is_some()))
            .collect();
        let n_gls = gls_rows.len();
        if n_gls == 0 {
            return Err(SessionError::runtime(2000, "no observations"));
        }
        // The column without the share `theta` of its panel means.
        let transformed = |col: &[f64], means: &[f64]| -> Vec<f64> {
            let shift: Vec<f64> = theta.iter().zip(means).map(|(t, m)| t * m).collect();
            let rows = gls_rows.iter();
            rows.map(|&i| col[i] - shift[group_of[i]]).collect()
        };
        let y_star = transformed(&y, &y_m);
        let c_star: Vec<f64> = gls_rows.iter().map(|&i| 1.0 - theta[group_of[i]]).collect();
        let x_star: Vec<Vec<f64>> = (raw_cols[1..].iter().zip(&x_means))
            .map(|(col, means)| transformed(col, means))
            .collect();

        // The GLS regression resolves what collinearity is left by pivoting on the largest remaining
        // norm, with `_cons` as its last column. `e(bf)` keeps the names from before that.
        let within_stripes = expanded.spec.stripes();
        let mut gls_cols: Vec<&[f64]> = x_star.iter().map(Vec::as_slice).collect();
        gls_cols.push(&c_star);
        let gls_gram = stream_uncentered_gram(&gls_cols, None, None, threads, &cancel)?.gram;
        let mut kept_slope_slots = largest_norm_basis(&gls_gram, gls_cols.len());
        let kept_cons = kept_slope_slots.pop_if(|s| *s == x_star.len()).is_some();
        for (slot, &c) in candidate_cols.iter().enumerate() {
            if !kept_slope_slots.contains(&slot) {
                expanded.spec.mark_collinear_omitted(c);
            }
        }
        if !kept_cons {
            expanded.spec.mark_collinear_omitted(cons_idx);
        }
        let slope_cols: Vec<usize> = kept_slope_slots
            .iter()
            .map(|&s| candidate_cols[s])
            .collect();
        let k_slopes = slope_cols.len();
        let mut z_cols: Vec<&[f64]> = kept_slope_slots
            .iter()
            .map(|&s| x_star[s].as_slice())
            .collect();
        if kept_cons {
            z_cols.push(c_star.as_slice());
        }
        let p = z_cols.len();
        if n_gls <= p {
            return Err(SessionError::runtime(2001, "insufficient observations"));
        }

        let (beta, a_inv_mat, _, _, _) =
            solve_wls_gram_normal_eq_or_tsqr(&z_cols, &y_star, None, false, threads, &cancel)?;
        if beta.iter().any(|v| !v.is_finite()) {
            return Err(SessionError::runtime(2001, "insufficient observations"));
        }
        let beta_slopes = &beta[..k_slopes];
        let cons = if kept_cons { beta[k_slopes] } else { 0.0 };

        let fit_star = stata_linear_fit(n_gls, &z_cols, &beta, 0.0);
        let resid_star: Vec<f64> = y_star.iter().zip(&fit_star).map(|(y, f)| y - f).collect();
        let rss_star: f64 = resid_star.iter().map(|r| r * r).sum();

        let mut bread = vec![0.0; p * p];
        for a in 0..p {
            for c in 0..p {
                bread[a * p + c] = a_inv_mat[(a, c)];
            }
        }

        let (v_solver, cluster_info) = match vce {
            XtVce::Conventional => {
                let s2 = rss_star / (n_gls as f64 - p as f64);
                (bread.iter().map(|v| v * s2).collect::<Vec<f64>>(), None)
            }
            XtVce::Cluster { var, .. } => {
                let (of_row, n_cl) = clusters.unwrap_or_default();
                // A missing cluster value counts as a value of its own in the nesting check.
                if !nonest && (0..n).any(|i| of_row[i] != of_row[pivot_of[group_of[i]]]) {
                    return Err(SessionError::runtime(
                        498,
                        "panels are not nested within clusters",
                    ));
                }
                let cl_of: Vec<usize> = of_row.into_iter().flatten().collect();
                let g = n_cl as f64;
                let v = if n_cl <= 1 {
                    vec![0.0; p * p]
                } else {
                    let nf = n_gls as f64;
                    let factor = (g / (g - 1.0)) * ((nf - 1.0) / (nf - p as f64));
                    cluster_sandwich(&bread, &z_cols, None, &resid_star, (&cl_of, n_cl), factor)
                };
                (v, Some((var.clone(), n_cl)))
            }
        };

        // Embed into full stripes.
        let k_total = expanded.spec.n_cols();
        let mut solver_to_full = slope_cols.clone();
        if kept_cons {
            solver_to_full.push(cons_idx);
        }
        let (b_full, v_full) = embed(&beta, &v_solver, &solver_to_full, k_total);
        let v_rank = sym_invsym_pivoted(&v_full, k_total).1;

        // Wald chi2 on slopes. Its degrees of freedom are the rank of the tested VCE block; the
        // statistic is missing when that falls short of the slopes, or when the GLS regression
        // dropped a slope that the first collinearity check had kept.
        let slope_idx: Vec<usize> = (0..k_slopes).collect();
        let (wald, df_m) = wald_invsym(beta_slopes, &v_solver, p, &slope_idx);
        let chi2 = if df_m < k_slopes || k_slopes < candidate_cols.len() {
            f64::NAN
        } else {
            wald
        };

        // R-squared (within, between, overall) and BLUP random effects u_i.
        let slope_data: Vec<ColumnRef> = slope_cols
            .iter()
            .map(|&c| expanded.full_columns[c].as_column().expect("active column"))
            .collect();
        let xb_o = stata_linear_fit(n, &slope_data, beta_slopes, cons);
        let xb_b: Vec<f64> = (0..n_g)
            .map(|g| {
                kept_slope_slots
                    .iter()
                    .enumerate()
                    .map(|(a, &slot)| x_means[slot][g] * beta_slopes[a])
                    .sum::<f64>()
                    + cons
            })
            .collect();
        let xb_w: Vec<f64> = (0..n).map(|i| xb_o[i] - xb_b[group_of[i]]).collect();
        // Undefined correlations count as zero. Without between variation in the outcome or in the
        // prediction (rounding noise aside) Stata posts a zero `e(r2_w)` along with `e(r2_b)`.
        let r2 = |a: &[f64], b: &[f64]| match corr(a, b).powi(2) {
            r if r.is_finite() => r,
            _ => 0.0,
        };
        let flat = |means: &[f64], col: &[f64]| {
            centered_ss(means, None) <= 1e-26 * col.iter().map(|v| v * v).sum::<f64>()
        };
        let (r2_w, r2_b) = if flat(&y_m, &y) || flat(&xb_b, &xb_o) {
            (0.0, 0.0)
        } else {
            (r2(&xb_w, &y_w), r2(&xb_b, &y_m))
        };
        let r2_o = if flat(&xb_o, &xb_o) {
            0.0
        } else {
            r2(&xb_o, &y)
        };
        let u_g: Vec<f64> = (0..n_g)
            .map(|g| {
                let denom = t_f[g] * s2_u + s2_e;
                if denom > 0.0 && s2_u > 0.0 {
                    (t_f[g] * s2_u / denom) * (y_m[g] - xb_b[g])
                } else {
                    0.0
                }
            })
            .collect();

        let sigma_u = s2_u.sqrt();
        let sigma_e = s2_e.sqrt();
        let rho = if s2_u + s2_e > 0.0 {
            s2_u / (s2_u + s2_e)
        } else {
            0.0
        };
        let g_min = *panel_n.iter().min().unwrap_or(&0) as f64;
        let g_max = *panel_n.iter().max().unwrap_or(&0) as f64;
        let g_avg = n as f64 / n_g as f64;
        let t_h = n_g as f64 / t_f.iter().map(|&t| 1.0 / t).sum::<f64>();

        let mut scalars = BTreeMap::new();
        let mut put = |k: &str, v: f64| {
            scalars.insert(
                k.to_string(),
                if v.is_finite() {
                    StataScalar::from_f64(v)
                } else {
                    StataScalar::Missing(StataMissing::Dot)
                },
            );
        };
        put("N", n_gls as f64);
        put("N_g", n_g as f64);
        put("g_min", g_min);
        put("g_avg", g_avg);
        put("g_max", g_max);
        put("Tbar", t_h);
        put("Tcon", if g_min == g_max { 1.0 } else { 0.0 });
        put("df_m", df_m as f64);
        if k_total > 1 {
            put("chi2", chi2);
            put("p", chi2tail(df_m as f64, chi2));
        }
        put("r2_w", r2_w);
        put("r2_b", r2_b);
        put("r2_o", r2_o);
        put("sigma_u", sigma_u);
        put("sigma_e", sigma_e);
        put("sigma", (s2_u + s2_e).sqrt());
        put("rho", rho);
        put("rank", v_rank as f64);
        put("rmse", (rss_star / (n_gls as f64 - p as f64)).sqrt());
        let mut extra_matrices = BTreeMap::new();
        if g_min == g_max {
            put("theta", theta[0]);
        } else {
            // Unbalanced panels: the distribution of `theta_i` over panels.
            let mut sorted = theta.clone();
            sorted.sort_by(f64::total_cmp);
            let pctile = |pct: usize| {
                let (pos, rem) = (n_g * pct / 100, n_g * pct % 100);
                if rem == 0 && pos > 0 {
                    0.5 * (sorted[pos - 1] + sorted[pos])
                } else {
                    sorted[pos]
                }
            };
            let dist = [
                sorted[0],
                pctile(5),
                pctile(50),
                pctile(95),
                sorted[n_g - 1],
            ];
            for (name, v) in ["min", "5", "50", "95", "max"].iter().zip(dist) {
                put(&format!("thta_{name}"), v);
            }
            extra_matrices.insert("theta".to_string(), row_matrix(&dist));
        }
        if let Some((_, n_cl)) = &cluster_info {
            put("N_clust", *n_cl as f64);
        }

        let mut macros = BTreeMap::new();
        for (k, v) in [
            ("cmd", "xtreg"),
            ("predict", "xtrere_p"),
            ("model", "re"),
            ("chi2type", "Wald"),
            ("properties", "b V"),
            ("estat_cmd", "xtreg_estat"),
        ] {
            macros.insert(k.to_string(), v.to_string());
        }
        macros.insert("depvar".to_string(), depvar.clone());
        macros.insert("ivar".to_string(), panel.to_string());
        match &cluster_info {
            None => {
                macros.insert("vce".to_string(), "conventional".to_string());
            }
            Some((var, _)) => {
                // Stata 19.5 quirk: a string cluster variable leaves `e(vce)` "conventional".
                let string_cluster = ds
                    .variable(var)
                    .is_some_and(|v| !v.storage_type().is_numeric());
                let name = match vce {
                    XtVce::Cluster {
                        robust_kw: true, ..
                    } => "robust",
                    _ if string_cluster => "conventional",
                    _ => "cluster",
                };
                macros.insert("vce".to_string(), name.to_string());
                macros.insert("vcetype".to_string(), "Robust".to_string());
                macros.insert("clustvar".to_string(), var.clone());
            }
        }

        command.put_macros(&mut macros, "E U UE SCore STDP XBU");
        if sa {
            macros.insert("sa".to_string(), "sa".to_string());
        }

        // The within (fixed-effects) fit: `e(bf)` and `e(VCEf)`.
        mark_zero_terms(&mut expanded.spec, &b_full, &v_full);
        let x_bar: Vec<f64> = (w_kept.iter())
            .map(|&s| (0..n_g).map(|g| t_f[g] * x_means[s][g]).sum::<f64>() / n as f64)
            .collect();
        let mut bf = bf_slopes.clone();
        bf.push(
            y.iter().sum::<f64>() / n as f64
                - x_bar
                    .iter()
                    .zip(&bf_slopes)
                    .map(|(m, b)| m * b)
                    .sum::<f64>(),
        );
        let pf = k_w + 1;
        let mut vf = vec![0.0; pf * pf];
        for (i, v) in vf_slopes.iter().enumerate() {
            vf[i / k_w * pf + i % k_w] = *v;
        }
        vf[pf * pf - 1] = s2_e / n as f64;
        let mut fe_cols: Vec<usize> = (w_kept.iter()).map(|&s| candidate_cols[s]).collect();
        fe_cols.push(cons_idx);
        let (bf, vf) = embed(&bf, &reparametrize_cons(&vf, &x_bar), &fe_cols, k_total);
        let y1 = vec![(String::new(), "y1".to_string())];
        let vcef = float_matrix(within_stripes.clone(), within_stripes.clone(), &vf);
        extra_matrices.insert("VCEf".to_string(), vcef);
        extra_matrices.insert("bf".to_string(), float_matrix(y1, within_stripes, &bf));

        EstimationResult {
            cmd: "xtreg".to_string(),
            depvar,
            title: "Random-effects GLS regression".to_string(),
            stripes: expanded.spec.stripes(),
            b: b_full,
            v: v_full,
            scalars,
            macros,
            extra_matrices,
            esample: Vec::new(),
            design: expanded.spec,
            absorbed_fe: vec![panel_effects(panel, &group_values, &u_g)],
            absorbed_constant_shift: 0.0,
            prediction_link: PredictionLink::Linear,
            use_t_dist: false,
            areg_sample_signature: None,
            ml_model: None,
            anova_state: None,
        }
    };
    publish(result, &sample, session, level, display)
}

/// `predict [type] newvar [if] [in] [, xb u e ue xbu]` after `xtreg, fe`.
pub fn predict_xtreg(
    session: &mut StataSession,
    est: &EstimationResult,
    rest: &str,
) -> Result<(), SessionError> {
    with_ts_columns(session, true, |session| {
        predict_xtreg_inner(session, est, rest)
    })
}

fn predict_xtreg_inner(
    session: &mut StataSession,
    est: &EstimationResult,
    rest: &str,
) -> Result<(), SessionError> {
    use crate::dataset::{ColumnData, StataStorageType, StataVariable};
    let mut ts_terms: Vec<String> = Vec::new();
    if est.depvar.contains('.') {
        ts_terms.push(est.depvar.clone());
    }
    for col in &est.design.columns {
        for comp in &col.components {
            match comp {
                crate::estimation::factor::FittedComponent::Continuous { var, .. }
                | crate::estimation::factor::FittedComponent::FactorLevel { var, .. }
                    if var.contains('.') =>
                {
                    ts_terms.push(var.clone());
                }
                _ => {}
            }
        }
    }
    if !ts_terms.is_empty() {
        materialize_ts_columns(session, &ts_terms)?;
    }
    let (main_raw, opts_raw) = split_options(rest);
    let mut stat = "xb".to_string();
    let mut assumed = true;
    for opt in split_option_tokens(opts_raw) {
        let lower = opt.name.to_ascii_lowercase();
        if !matches!(lower.as_str(), "xb" | "stdp" | "u" | "e" | "ue" | "xbu") {
            return Err(SessionError::option_not_allowed(&lower));
        }
        stat = lower;
        assumed = false;
    }
    let (head, if_expr, in_range) = extract_if_in(main_raw)?;
    let tokens: Vec<&str> = head.split_whitespace().collect();
    let (storage, name) = match tokens.as_slice() {
        [name] => (session.default_numeric_type(), *name),
        [ty, name] => (
            match ty.to_ascii_lowercase().as_str() {
                "byte" => StataStorageType::Byte,
                "int" => StataStorageType::Int,
                "long" => StataStorageType::Long,
                "float" => StataStorageType::Float,
                "double" => StataStorageType::Double,
                other => return Err(SessionError::syntax(format!("invalid type {other}"))),
            },
            *name,
        ),
        _ => return Err(SessionError::syntax("predict expects `[type] newvar`")),
    };
    if session.dataset().variable(name).is_some() {
        return Err(SessionError::runtime(
            110,
            format!("variable {name} already defined"),
        ));
    }
    let n_obs = session.dataset().n_obs();
    let mask = if n_obs == 0 {
        Vec::new()
    } else {
        crate::commands::eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?
    };
    let esample = session.e_sample().map(<[bool]>::to_vec).unwrap_or_default();
    let p_eq1 = est.design.columns.len().min(est.b.len());
    let b_eq1 = &est.b[..p_eq1];
    let p_full = est.b.len();
    let mut col = ColumnData::empty_of_type(storage, n_obs);
    let mut missing = 0usize;
    let effects = (est.absorbed_fe.first()).map(|fe| AbsorbedFeRows::new(fe, session.dataset()));
    let depvar = session.dataset().variable(&est.depvar);
    let depvar = depvar.map(StataVariable::data);
    let mut rows = XbRows::new(&est.design, session.dataset(), b_eq1, true);
    let covariance = Covariance::new(&est.v, p_full);
    let eq1: Vec<usize> = (0..p_eq1).collect();
    let mut x = Vec::new();
    for (row, &selected) in mask.iter().enumerate().take(n_obs) {
        let value = if !selected {
            None
        } else if stat == "stdp" {
            let is_there = rows.nonzeros(row, &mut x)?;
            let quad = is_there.then(|| covariance.quad_form(&x, &eq1));
            quad.filter(|quad| quad.is_finite() && *quad >= 0.0)
                .map(f64::sqrt)
        } else {
            let xb = rows.get(row)?;
            let in_sample = esample.get(row).copied().unwrap_or(false);
            let u = if in_sample {
                (effects.as_ref())
                    .map(|fe| fe.evaluate_row(row))
                    .transpose()?
                    .flatten()
            } else {
                None
            };
            let y = match depvar.and_then(|depvar| depvar.get_num(row)) {
                Some(StataNum::Finite(v)) => Some(v),
                _ => None,
            };
            match stat.as_str() {
                "xb" => xb,
                "u" => u,
                "xbu" => xb.zip(u).map(|(a, b)| a + b),
                "ue" => y.zip(xb).map(|(a, b)| a - b),
                _ => match (y, xb, u) {
                    (Some(y), Some(xb), Some(u)) => Some(y - xb - u),
                    _ => None,
                },
            }
        };
        match value {
            Some(v) if v.is_finite() => {
                col.set_value(row, StataValue::Numeric(StataNum::from_f64(v)))?;
            }
            _ => missing += 1,
        }
    }
    drop(rows);
    let ivar = session
        .e_returns()
        .get_macro("ivar")
        .unwrap_or("id")
        .to_string();
    let mut var = StataVariable::new(name, col);
    var.label = Some(match stat.as_str() {
        "xb" => "Linear prediction".to_string(),
        "stdp" => "S.E. of the prediction".to_string(),
        "u" => format!("u[{ivar}]"),
        "e" => format!("e[{ivar},t]"),
        "ue" => format!("u[{ivar}] + e[{ivar},t]"),
        _ => format!("Xb + u[{ivar}]"),
    });
    session.dataset_mut().add_variable(var)?;
    if assumed {
        session.write_output_line("(option xb assumed; fitted values)");
    }
    if missing > 0 {
        session.write_output_line(&format!(
            "({missing} missing value{} generated)",
            if missing == 1 { "" } else { "s" }
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::estimation::design_column::{CellColumn, CellRows};

    fn some_numbers(n: usize) -> Vec<f64> {
        (0..n)
            .map(|i| ((i * 7919 + i * i * 31) as f64).sin())
            .collect()
    }

    #[test]
    fn largest_norm_basis_picks_as_a_sweep_of_the_whole_matrix() {
        let full = |mut gram: Vec<f64>, m: usize| -> Vec<usize> {
            let base: Vec<f64> = (0..m).map(|j| gram[j * m + j]).collect();
            let mut kept = vec![false; m];
            loop {
                let mut pick: Option<usize> = None;
                for j in (0..m).filter(|&j| !kept[j]) {
                    let d = gram[j * m + j];
                    if d > SWEEP_FLOOR.max(COLLINEAR_TOL * base[j])
                        && pick.is_none_or(|p| d > gram[p * m + p] * (1.0 + 1e-10))
                    {
                        pick = Some(j);
                    }
                }
                let Some(p) = pick else {
                    return (0..m).filter(|&j| kept[j]).collect();
                };
                kept[p] = true;
                let row = gram[p * m..(p + 1) * m].to_vec();
                for i in (0..m).filter(|&i| i != p) {
                    let f = row[i] / row[p];
                    for (k, r) in row.iter().enumerate() {
                        gram[i * m + k] -= f * r;
                    }
                }
            }
        };
        let mut dropped = 0;
        for (n, m) in [(9, 1), (40, 7), (12, 20), (300, 45)] {
            for kind in 0..4 {
                let mut cols: Vec<Vec<f64>> =
                    some_numbers(n * m).chunks(n).map(<[f64]>::to_vec).collect();
                // Dummies of every row, sums of other columns, columns that nearly are such sums.
                for (j, i) in (0..m).flat_map(|j| (0..n).map(move |i| (j, i))) {
                    let (first, second) = (cols[0][i], cols[m / 2][i]);
                    match (kind, j % 3) {
                        (1, 1..) => cols[j][i] = f64::from(u8::from(i % (m + 1) == j)),
                        (2, 2) => cols[j][i] = first + second,
                        (3, 2) => cols[j][i] = first * 1e-4 + cols[j][i] * 1e-8,
                        _ => {}
                    }
                }
                let cell = |a: usize, b: usize| -> f64 {
                    cols[a].iter().zip(&cols[b]).map(|(x, y)| x * y).sum()
                };
                let gram: Vec<f64> = (0..m * m).map(|at| cell(at / m, at % m)).collect();
                let kept = largest_norm_basis(&gram, m);
                dropped += m - kept.len();
                assert_eq!(kept, full(gram, m), "{n} rows, {m} columns, kind {kind}");
            }
        }
        assert!(dropped > 20, "{dropped}");
        assert_eq!(largest_norm_basis(&[], 0), Vec::<usize>::new());
    }

    #[test]
    fn a_listed_column_gives_the_fit_of_the_written_out_one() {
        let (n, k) = (2500, 7);
        let cells: Vec<u32> = (0..n as u32).map(|i| i * i % 11).collect();
        let cells: Vec<u32> = (cells.iter())
            .map(|&c| if c < k { c } else { CellRows::NO_CELL })
            .collect();
        let x = some_numbers(n);
        for value in [None, Some(&(|i: usize| x[i]) as &dyn Fn(usize) -> f64)] {
            let term = std::sync::Arc::new(CellRows::new(&cells, k as usize, value));
            for b in [
                some_numbers(7),
                vec![1.0, -0.0, f64::INFINITY, 1e300, 0.0, -1.0, 3.0],
            ] {
                let columns: Vec<CellColumn> = (0..k as usize)
                    .map(|c| CellColumn::new(term.clone(), c))
                    .collect();
                let listed: Vec<ColumnRef> = columns.iter().map(ColumnRef::from).collect();
                let bits = |fit: Vec<f64>| fit.iter().map(|v| v.to_bits()).collect::<Vec<_>>();
                let found = stata_linear_fit(n, &listed, &b, 0.3);
                assert_eq!(columns.iter().any(CellColumn::is_written_out), b[0] == 1.0);
                let whole: Vec<&[f64]> = columns.iter().map(CellColumn::whole).collect();
                let wanted: Vec<f64> = (0..n)
                    .map(|i| (0..k as usize).fold(0.0, |sum, j| sum + b[j] * whole[j][i]) + 0.3)
                    .collect();
                let is_missing = |v: &u64| f64::from_bits(*v).is_nan();
                for (a, b) in bits(found).iter().zip(&bits(wanted)) {
                    assert!(a == b || is_missing(a) && is_missing(b));
                }
            }
        }
    }

    #[test]
    fn the_quick_look_at_a_column_agrees_with_its_sum_of_squares() {
        let x = some_numbers(1003);
        for size in [
            0.0, 1e-170, 1e-12, 1e-11, 1e-10, 3e-10, 1e-8, 1.0, 1e99, 1e160,
        ] {
            for level in [0.0, 1.0, 1e8] {
                let mut col: Vec<f64> = x.iter().map(|x| level + x * size).collect();
                assert_eq!(
                    above_sweep_floor(&col, None),
                    centered_ss(&col, None) > SWEEP_FLOOR
                );
                // Only the last value differs from the others.
                col.fill(level);
                *col.last_mut().unwrap() += size;
                assert_eq!(
                    above_sweep_floor(&col, None),
                    centered_ss(&col, None) > SWEEP_FLOOR
                );
            }
        }
        assert!(!above_sweep_floor(&[1.0, f64::NAN, 2.0], None));
        assert!(!above_sweep_floor(&[], None));
    }

    /// The short count must be the one of all eigenvalues, and leave close cases to it.
    #[test]
    fn few_eigenvalues_are_counted_as_among_all() {
        let n = 160;
        let part = |k: usize, i: usize| ((k * 7919 + i * 104_729 + k * i * i) as f64).sin();
        let mut short = 0;
        for rank in [1, 4, 19, 60] {
            for (weakest, noise) in [
                (1.0, 0.0),
                (1.0, 1e-16),
                (1e-5, 1e-16),
                (1e-8, 1e-15),
                (3e-10, 1e-16),
                (1e-10, 1e-16),
                (3e-11, 1e-16),
                (1e-13, 1e-16),
                (1.0, 1e-9),
            ] {
                let size = |k: usize| if k + 1 == rank { weakest } else { 1.0 };
                let mut v = vec![0.0; n * n];
                for (i, j) in (0..n).flat_map(|i| (0..=i).map(move |j| (i, j))) {
                    let sum: f64 = (0..rank).map(|k| size(k) * part(k, i) * part(k, j)).sum();
                    let sum = sum + noise * part(i, j);
                    v[i * n + j] = sum;
                    v[j * n + i] = sum;
                }
                for share in [1e-9, 1e-10] {
                    let (values, _) = sym_eigen(&v, n);
                    let largest = values.iter().copied().fold(0.0, f64::max);
                    let above = values.iter().filter(|&&v| v > share * largest).count();
                    let found = rank_of_few_eigenvalues(&v, n, share);
                    assert!(found.is_none_or(|found| found == above), "{rank} {weakest}");
                    assert_eq!(eigenvalue_rank(&v, n, share), above);
                    // With one eigenvalue, the weakest is also the largest.
                    let size = if rank == 1 { weakest } else { 1.0 };
                    let is_easy = rank < 20 && weakest > 1e-6 && noise < 1e-12 * size;
                    assert!(found.is_some() || !is_easy, "{rank} {weakest} {noise}");
                    short += usize::from(found.is_some());
                }
            }
        }
        assert!(short > 30, "{short}");
        let mut broken = vec![0.0; n * n];
        assert_eq!(rank_of_few_eigenvalues(&broken, n, 1e-9), None);
        broken[0] = f64::NAN;
        assert_eq!(rank_of_few_eigenvalues(&broken, n, 1e-9), None);
    }

    #[test]
    fn reparametrize_cons_maps_centered_vce_to_raw_constant() {
        // Centered parametrization (b, c0) with c0 = cons + xbar'b: V(cons) = V(c0) + xbar'V(b)xbar
        // - 2 xbar'cov(b, c0); cov(b, cons) = cov(b, c0) - V(b) xbar.
        let (v1, v2, v12, vc, c1) = (0.04, 0.09, 0.01, 0.25, 0.002);
        let v_centered = [v1, v12, c1, v12, v2, 0.0, c1, 0.0, vc];
        let x_bar = [3.0, -2.0];
        let out = reparametrize_cons(&v_centered, &x_bar);
        let p = 3;
        let at = |r: usize, c: usize| out[r * p + c];
        assert!((at(0, 0) - v1).abs() < 1e-15 && (at(1, 1) - v2).abs() < 1e-15);
        let cov_b1 = c1 - (v1 * x_bar[0] + v12 * x_bar[1]);
        let cov_b2 = -(v12 * x_bar[0] + v2 * x_bar[1]);
        assert!((at(0, 2) - cov_b1).abs() < 1e-14);
        assert!((at(1, 2) - cov_b2).abs() < 1e-14);
        let quad = v1 * 9.0 + v2 * 4.0 + 2.0 * v12 * (3.0 * -2.0);
        let var_cons = vc + quad - 2.0 * (x_bar[0] * c1);
        assert!((at(2, 2) - var_cons).abs() < 1e-13);
        for r in 0..p {
            for c in 0..p {
                assert_eq!(at(r, c).to_bits(), at(c, r).to_bits());
            }
        }
    }

    /// The products add what their definitions add, in the same order: equal bits, with zeros of
    /// both signs, whole columns of zeros and values that are not finite.
    #[test]
    fn covariance_products_have_the_bits_of_the_plain_sums() {
        // `X Y` for `p x p` matrices and `S' S` for the rows of `s`, by definition.
        fn product(x: &[f64], y: &[f64], p: usize) -> Vec<f64> {
            let cell = |i: usize| (0..p).map(|k| x[i / p * p + k] * y[k * p + i % p]).sum();
            (0..p * p).map(cell).collect()
        }
        fn squares(s: &[f64], p: usize) -> Vec<f64> {
            let cell = |i: usize| (s.chunks(p)).fold(0.0, |sum, row| sum + row[i / p] * row[i % p]);
            (0..p * p).map(cell).collect()
        }
        // `NaN` has no fixed sign or payload.
        fn bits(m: &[f64]) -> Vec<u64> {
            (m.iter().map(|v| if v.is_nan() { 1 } else { v.to_bits() })).collect()
        }
        let value = |i: usize, kind: usize| match (kind, i * 31 % 17) {
            (1, 0..=8) => 0.0,
            (1, 9..=12) => -0.0,
            (2, 5) if i.is_multiple_of(5) => f64::INFINITY,
            (3, _) if i.is_multiple_of(3) => -0.0,
            (_, j) => (j as f64 - 8.0) / 7.0 * 10f64.powi((i * 7 % 9) as i32 - 4),
        };
        for p in [1, 2, 5, 9, 27, 40] {
            for kind in 0..4 {
                let matrix = |from: usize| -> Vec<f64> {
                    (0..p * p).map(|i| value(i + from, kind)).collect()
                };
                let x_bar: Vec<f64> = (0..p - 1).map(|i| value(i + 3, kind % 2)).collect();
                let v = matrix(0);
                let mut m = vec![0.0; p * p];
                for i in 0..p {
                    m[i * p + i] = 1.0;
                }
                for (cell, x) in m[(p - 1) * p..].iter_mut().zip(&x_bar) {
                    *cell = -x;
                }
                let mut want = product(&product(&m, &v, p), &transpose(&m, p, p), p);
                for r in 0..p {
                    for c in 0..r {
                        let mean = 0.5 * (want[r * p + c] + want[c * p + r]);
                        (want[r * p + c], want[c * p + r]) = (mean, mean);
                    }
                }
                let got = reparametrize_cons(&v, &x_bar);
                assert_eq!(bits(&got), bits(&want), "constant, {p} {kind}");

                let (n, n_cl) = (90, 33);
                let cl_of: Vec<usize> = (0..n).map(|i| i * 5 % n_cl).collect();
                let resid: Vec<f64> = (0..n).map(|i| value(i + 1, 0)).collect();
                let weights: Vec<f64> = (0..n).map(|i| 0.5 + (i % 4) as f64).collect();
                let cols: Vec<Vec<f64>> = (0..p)
                    .map(|a| (0..n).map(|i| value(i * p + a, kind)).collect())
                    .collect();
                let cols: Vec<&[f64]> = cols.iter().map(Vec::as_slice).collect();
                let bread = matrix(11);
                for w in [None, Some(&weights[..])] {
                    let mut sums = vec![0.0; n_cl * p];
                    for i in 0..n {
                        for a in 0..p {
                            let x = w.map_or(1.0, |w| w[i]) * cols[a][i];
                            sums[cl_of[i] * p + a] += x * resid[i];
                        }
                    }
                    let half = product(&bread, &squares(&sums, p), p);
                    let want: Vec<f64> = (product(&half, &bread, p).iter())
                        .map(|v| 1.7 * v)
                        .collect();
                    let got = cluster_sandwich(&bread, &cols, w, &resid, (&cl_of, n_cl), 1.7);
                    assert_eq!(bits(&got), bits(&want), "sandwich, {p} {kind}");
                }
            }
        }
    }

    fn fe_fit(regressor: &str) -> StataSession {
        let script = format!(
            "set obs 60\ngen int firm = ceil(_n / 6)\nbysort firm: gen int year = _n\ngen double x1 = mod(7 * _n, 11) * 0.2 - 1 + 0.05 * firm\ngen double x2 = mod(5 * _n, 9) * 0.25 - 1\ngen double y = 1 + 0.6 * x1 - 0.4 * x2 + 0.3 * firm + mod(13 * _n, 7) * 0.15\ngen double xs = x1 + 1e8\nxtset firm year\nxtreg y {regressor} x2, fe\n"
        );
        let mut session = StataSession::new(std::env::temp_dir());
        session.set_output_enabled(false);
        crate::runtime::execute_source(&mut session, "xtreg_unit", &script, None)
            .unwrap_or_else(|e| panic!("xtreg script failed: {e:?}"));
        session
    }

    fn e_num(session: &StataSession, name: &str) -> f64 {
        match session.e_returns().get_scalar(name) {
            Some(crate::session::StataScalar::Float(v)) => *v,
            _ => f64::NAN,
        }
    }

    /// `re` checks the regressors over all rows once and then knows the answer for other groups, until
    /// the data change.
    #[test]
    fn the_first_check_of_re_is_the_same_whether_its_answer_is_known_or_not() {
        let data = "set obs 2000\ngenerate g = ceil(_n / 100)\ngenerate id = mod(_n, 9)\n\
                    generate double x = sin(_n * 1.7)\ngenerate double z = cos(_n * 0.9) + id\n\
                    generate double same = 2 * x + 1\ngenerate double late = x * (g > 12)\n\
                    generate double y = x + z + sin(_n * id)\nreplace z = . if mod(_n, 13) == 0\n\
                    xtset id\n";
        let steps = [
            "xtreg y x z if g == 3, re",
            "xtreg y x z if g == 4, re",
            "xtreg y same z x if g == 4, re",
            "xtreg y same z x if g == 5, re vce(robust)",
            "xtreg y x same z if g == 5, re",
            "xtreg y x late if g == 5, re",
            "xtreg y x late if g == 15, re",
            "replace same = same + z if g == 7",
            "xtreg y x same z if g == 5, re",
            "replace x = 5",
            "xtreg y x same z if g == 5, re",
            "xtreg y x z z if g == 6, re",
            "replace y = 1",
            "capture xtreg y same z if g == 6, re",
        ];
        let mut session = run_fit(data);
        for (at, step) in steps.iter().enumerate() {
            crate::runtime::execute_source(&mut session, "xtreg_unit", step, None).unwrap();
            let changes = steps[..at]
                .iter()
                .filter(|step| step.starts_with("replace"));
            let changes: String = changes.map(|step| format!("{step}\n")).collect();
            let script = format!("{data}{changes}{step}");
            let of = |session: &StataSession| {
                let matrix = |name| session.e_returns().get_matrix(name).cloned();
                (session.last_rc(), matrix("b"), matrix("V"))
            };
            // Another thread knows none of the answers.
            let fresh = std::thread::spawn(move || of(&run_fit(&script)));
            let (rc, b, v) = fresh.join().unwrap();
            if step.starts_with("xtreg") {
                assert!(b.is_some(), "{step}");
                assert_eq!(of(&session), (rc, b, v), "{step}");
            }
            assert_eq!(session.last_rc(), rc, "{step}");
        }
    }

    /// The marks of `e(sample)` wait for the end of a `by` loop. Then they are those of the last group
    /// with a fit, whether later groups have too few rows or none, and the model can be used as after
    /// a call for that group alone.
    #[test]
    fn a_by_loop_leaves_the_sample_of_the_last_group_with_a_fit() {
        let data = "clear\nset obs 240\ngenerate g = ceil(_n / 40)\ngenerate id = mod(_n, 5)\n\
                    generate double x = sin(_n * 1.7)\ngenerate double y = x + id + cos(_n * 2.3)\n\
                    generate byte k = mod(_n, 3)\nreplace y = . if g == 5\n\
                    replace y = . if g == 6 & _n > 201\nreplace y = . if mod(_n, 11) == 0\nxtset id\nsort g\n";
        let uses = "generate byte used = e(sample)\ncapture margins, dydx(x)\nscalar rc = _rc\n\
                    matrix m = r(b)\nestat summarize\nmatrix s = r(stats)\npredict double u, xb\n";
        for (options, rhs) in [
            ("fe", "x i.k"),
            ("re", "x i.k"),
            ("be", "x"),
            ("re vce(robust)", "x"),
        ] {
            let of = |command: String| run_fit(&format!("{data}{command}\n{uses}"));
            let looped = of(format!("by g: xtreg y {rhs}, {options}"));
            let alone = of(format!("xtreg y {rhs} if g == 4, {options}"));
            assert_eq!(e_num(&looped, "N"), e_num(&alone, "N"), "{options}");
            assert_eq!(looped.scalar("rc"), alone.scalar("rc"), "{options}");
            for name in ["m", "s"] {
                assert!(alone.matrix(name).is_some(), "{options}, {name}");
                assert_eq!(looped.matrix(name), alone.matrix(name), "{options}, {name}");
            }
            for name in ["used", "u"] {
                let cells = |session: &StataSession| session.dataset().variable(name).cloned();
                assert_eq!(cells(&looped), cells(&alone), "{options}, {name}");
            }
            let marks =
                |session: &StataSession| session.active_estimation().map(|e| e.esample.clone());
            assert_eq!(marks(&looped), marks(&alone), "{options}");
            assert_eq!(looped.e_sample(), alone.e_sample(), "{options}");
        }
    }

    #[test]
    fn within_solve_is_invariant_to_a_large_regressor_offset() {
        let raw = fe_fit("x1");
        let shifted = fe_fit("xs");
        let b = |s: &StataSession| s.e_returns().get_matrix("b").expect("e(b)").values.clone();
        let (br, bs) = (b(&raw), b(&shifted));
        let val = |c: &crate::session::MatrixCell| match c {
            crate::session::MatrixCell::Finite(v) => *v,
            crate::session::MatrixCell::Missing(_) => f64::NAN,
        };
        for j in 0..2 {
            let (a, s) = (val(&br[j]), val(&bs[j]));
            assert!((a - s).abs() <= 1e-9 * a.abs(), "slope {j}: {a} vs {s}");
        }
        // _cons = ybar - xbar'b absorbs the offset exactly.
        let cons_gap = val(&br[2]) - val(&bs[2]);
        assert!((cons_gap - 1e8 * val(&br[0])).abs() <= 1e-6 * cons_gap.abs());
        for name in ["df_m", "df_r"] {
            assert_eq!(e_num(&raw, name), e_num(&shifted, name), "e({name})");
        }
        // e(rank) is rank(e(V)) on Stata's scale-invariant rule: the 1e16-scale `_cons`
        // variance makes the shifted V numerically rank 2 (Stata reports 2 as well; see the
        // `ado_and_postest_xtreg_fe_large_offset` golden), while the unshifted V has rank 3.
        assert_eq!(e_num(&raw, "rank"), 3.0);
        assert_eq!(e_num(&shifted, "rank"), 2.0);
        // Original-scale residual evaluation (`y - (x'b + _cons)`) amplifies `ulp(b)` by the
        // `1e8` shift: Stata 19.5 itself shifts `e(F)` by `1.55e-9` (`55.48154757908496` vs
        // `55.48154749293433`) and `e(rss)` by `1.08e-9`, which Rustata matches to ~16 digits.
        for name in ["F", "r2_w", "sigma_e", "rss"] {
            let (a, s) = (e_num(&raw, name), e_num(&shifted, name));
            assert!((a - s).abs() <= 5e-9 * a.abs(), "e({name}): {a} vs {s}");
        }
    }

    fn run_fit(script: &str) -> StataSession {
        let mut session = StataSession::new(std::env::temp_dir());
        session.set_output_enabled(false);
        crate::runtime::execute_source(&mut session, "xtreg_unit", script, None)
            .unwrap_or_else(|e| panic!("xtreg script failed: {e:?}"));
        session
    }

    fn coefs(session: &StataSession) -> Vec<f64> {
        session
            .e_returns()
            .get_matrix("b")
            .expect("e(b)")
            .values
            .iter()
            .map(|c| match c {
                crate::session::MatrixCell::Finite(v) => *v,
                crate::session::MatrixCell::Missing(_) => f64::NAN,
            })
            .collect()
    }

    /// 4 panels x 4 periods; within steps of `2^-22` (~2.4e-7) on a dyadic grid, so both the
    /// unshifted and the `+ 1e8` fits are exact.
    const EXACT_GRID: &str = "set obs 16\ngen int firm = ceil(_n / 4)\nbysort firm: gen int year = _n\ngen double k = mod(2 * _n + firm, 3)\ngen double d = k * 2^-22\ngen double xs = d + 1e8\ngen double y = firm + 0.5 * k + mod(5 * _n, 3) * 0.25\ngen double c = firm * 0.1 + 1e8\nxtset firm year\n";

    #[test]
    fn tiny_exact_within_steps_at_a_1e8_shift_keep_their_slope() {
        // A 2.4e-7 within step is genuine variation however large the
        // column's level; the old 16-ulp-of-magnitude floor (3.6e-7 at 1e8) dropped it.
        let raw = run_fit(&format!("{EXACT_GRID}xtreg y d, fe\n"));
        let shifted = run_fit(&format!("{EXACT_GRID}xtreg y xs, fe\n"));
        assert_eq!(e_num(&raw, "df_m"), 4.0);
        assert_eq!(e_num(&shifted, "df_m"), 4.0);
        assert_eq!(coefs(&raw)[0], coefs(&shifted)[0]);
        assert!(coefs(&shifted)[0] > 1e6);
        // The fit statistics agree up to the rounding of `x'b` at the 1e8 level that Stata's
        // rss carries (the live `ado_and_postest_xtreg_fe_shift_exact_within` case pins the
        // exact values), and the slope explains most of the within variation: the rss is far
        // below the no-slope rss the old rank collapse produced.
        for name in ["rss", "sigma_e", "r2_w", "F"] {
            let (a, s) = (e_num(&raw, name), e_num(&shifted, name));
            assert!((a - s).abs() <= 5e-3 * a.abs(), "e({name}): {a} vs {s}");
        }
        let no_slope = run_fit(&format!("{EXACT_GRID}xtreg y c, fe\n"));
        assert!(e_num(&shifted, "rss") < 0.5 * e_num(&no_slope, "rss"));
    }

    #[test]
    fn panel_constant_columns_at_a_1e8_level_are_dropped_exactly() {
        // `c = 0.1 * firm + 1e8` is constant within each panel: its panel means are exact (pivot
        // deviations are exactly zero), so it transforms to a constant and is omitted, alone or
        // beside a kept regressor.
        let alone = run_fit(&format!("{EXACT_GRID}xtreg y c, fe\n"));
        assert_eq!(coefs(&alone)[0], 0.0);
        assert_eq!(e_num(&alone, "df_m"), 3.0);
        assert_eq!(e_num(&alone, "F"), 0.0);
        for name in ["r2", "r2_w", "r2_a", "r2_o", "r2_b", "corr", "p"] {
            assert!(e_num(&alone, name).is_nan(), "e({name})");
        }
        let both = run_fit(&format!("{EXACT_GRID}xtreg y c xs, fe\n"));
        let b = coefs(&both);
        assert_eq!(b[0], 0.0);
        assert!(b[1] > 1e6);
        assert_eq!(e_num(&both, "df_m"), 4.0);
    }

    #[test]
    fn rss_and_slope_follow_stata_rounding_off_the_ulp_grid() {
        // Panels of 5 with 2^-24 steps: the panel means are off the 1e8 ulp grid. Stata's slope
        // is the OLS fit on its double transform `(x - xbar_i) + xbar` and its rss comes from
        // `y - (x'b + _cons)` evaluated in double; both observed black-box (Stata 19.5:
        // b = 16703334.681834862, rss = 0.023999999999999893), not the exact within values
        // (16734039.34..., 0.0236397...).
        let script = "set obs 15\ngen int firm = ceil(_n / 5)\nbysort firm: gen int year = _n\ngen double k = mod(3 * _n, 7)\ngen double xs = k * 2^-24 + 1e8\ngen double y = firm + k + mod(5 * _n, 3) * 0.05\nxtset firm year\nxtreg y xs, fe\n";
        let session = run_fit(script);
        let b = coefs(&session)[0];
        assert!((b - 16_703_334.681_834_862).abs() <= 1e-15 * b, "{b}");
        let rss = e_num(&session, "rss");
        assert!((rss - 0.023_999_999_999_999_893).abs() <= 1e-15, "{rss}");
        assert_eq!(e_num(&session, "df_m"), 3.0);
    }
}
