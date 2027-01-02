//! `gmm` with `xtinstruments()` and `winitial(xt)`: instruments of each period of a panel.
//!
//! Black-box Stata 19.5: a variable gives one instrument for each period and each of the lags that
//! the data can have then, from the earliest one on. It is zero in the other periods, and where the
//! lag is missing. Lags come from the whole data, also from rows outside of the sample. These
//! instruments go before those of `instruments()`, and the moments are means over panels.

use std::collections::{BTreeMap, HashMap};
use std::ops::RangeInclusive;

use super::{Model, VceSpec, error, read_list};
use crate::commands::split_options;
use crate::dataset::ts_ops::ts_delta;
use crate::estimation::factor::{FactorAtom, InteractionTerm};
use crate::estimation::ml_common::{abbrev, cluster_groups, sym_invsym_pivoted};
use crate::estimation::sample::SampleIndexMap;
use crate::estimation::timeseries::{numbers, tsset_names};
use crate::runtime::ado_loader::{OptionToken, expand_numlist, split_option_tokens};
use crate::session::{SessionError, StataSession};

/// More instruments than this, or more cells in them, would need gigabytes.
const MOST_INSTRUMENTS: usize = 11_000;
const MOST_CELLS: usize = 250_000_000;

/// `xtinstruments([equation:] varlist, lags(numlist))`.
pub(super) struct PanelList {
    equations: Option<Vec<usize>>,
    pub(super) list: String,
    lags: Vec<usize>,
    /// Whether all longer lags count, too: `lags(2/.)`.
    open: bool,
}

impl PanelList {
    /// Read the option. `position` finds an equation by its name.
    pub(super) fn read(
        raw: &str,
        position: impl Fn(&str) -> Option<usize>,
    ) -> Result<Self, SessionError> {
        let (list, options) = split_options(raw);
        let (equations, list) = match list.split_once(':') {
            Some((own, list)) => {
                let own: Option<Vec<usize>> = own.split_whitespace().map(position).collect();
                let own = own.ok_or_else(|| error(198, "no such equation"))?;
                (Some(own), list)
            }
            None => (None, list),
        };
        let wrong = || error(198, format!("xtinstruments({raw}) invalid"));
        let given = match &split_option_tokens(options)[..] {
            [
                OptionToken {
                    name,
                    arg: Some(arg),
                    ..
                },
            ] if abbrev(name, "lags", 1) => {
                let words: Vec<&str> = arg.split('/').map(str::trim).collect();
                words.join("/")
            }
            _ => return Err(wrong()),
        };
        if list.trim().is_empty() {
            return Err(wrong());
        }
        let (closed, open) = match given.strip_suffix("/.") {
            Some(closed) => (closed, true),
            None => (&given[..], false),
        };
        let mut lags = Vec::new();
        for lag in expand_numlist(closed)? {
            if lag < 0.0 || lag.fract() != 0.0 || lag.is_nan() {
                return Err(wrong());
            }
            lags.push(lag as usize);
        }
        lags.sort_unstable();
        lags.dedup();
        Ok(Self {
            equations,
            list: list.trim().to_string(),
            lags,
            open,
        })
    }

    pub(super) fn is_of(&self, equation: usize) -> bool {
        let own = self.equations.as_ref();
        own.is_none_or(|own| own.contains(&equation))
    }

    /// The lags up to the longest one that there can be. Black-box: `lags(1 3)` has the lag 2, too.
    fn lags_up_to(&self, longest: usize) -> RangeInclusive<usize> {
        let (first, last) = (self.lags.first(), self.lags.last());
        let last = last.copied().filter(|_| !self.open).unwrap_or(longest);
        first.copied().unwrap_or(0)..=last.min(longest)
    }

    /// The text of `e(xtlags1_1)`.
    pub(super) fn lags_text(&self) -> String {
        let mut words: Vec<String> = self.lags.iter().map(usize::to_string).collect();
        words.extend(self.open.then(|| ".".to_string()));
        words.join(" ")
    }

    /// The variables.
    pub(super) fn names(&self, session: &mut StataSession) -> Result<Vec<String>, SessionError> {
        let list = read_list(session, &self.list)?;
        let name = |term: &InteractionTerm| match &term.atoms[..] {
            [
                FactorAtom::Continuous {
                    var,
                    omitted: false,
                    ..
                },
            ] => Some(var.clone()),
            _ => None,
        };
        let names: Option<Vec<String>> = list.terms.iter().map(name).collect();
        names.ok_or_else(|| error(198, format!("xtinstruments({}) invalid", self.list)))
    }
}

/// The panels of the sample.
pub(super) struct Panels {
    /// The name of the panel variable.
    pub(super) name: String,
    /// The panel of each row, and how many there are.
    pub(super) ids: (Vec<usize>, usize),
    /// The first period of the panel with the lowest number.
    lowest_from: i64,
    /// The panel and the time of each row, and the place of each of these in the whole data.
    places: Vec<(u64, i64)>,
    data: HashMap<(u64, i64), usize>,
    /// Whether the errors are first differences, `winitial(xt D)`.
    differenced: bool,
}

impl Panels {
    /// Black-box: the panels of the rows `scope` count, which may have no residual. All of these rows
    /// have a panel and a time.
    pub(super) fn new(
        session: &StataSession,
        sample: &SampleIndexMap,
        scope: &[usize],
        differenced: bool,
    ) -> Result<Self, SessionError> {
        let [time, panel] = tsset_names(session);
        if time.is_empty() || panel.is_empty() {
            return Err(error(459, "gmm, xtinstruments() needs panel data: xtset"));
        }
        if ts_delta(session.dataset()) != 1.0 {
            let text = "gmm, xtinstruments() with delta() of xtset";
            return Err(SessionError::not_implemented(text));
        }
        let (ids, times) = (numbers(session, &panel)?, numbers(session, &time)?);
        let place = |row: usize| (ids[row].to_bits(), times[row] as i64);
        let known = |row: &usize| !ids[*row].is_nan() && !times[*row].is_nan();
        let data = (0..ids.len()).filter(known).map(|row| (place(row), row));
        let data: HashMap<(u64, i64), usize> = data.collect();
        if data.len() < (0..ids.len()).filter(known).count() {
            return Err(error(459, "repeated time values within panel"));
        }
        let kept = sample.kept_rows();
        if !kept.iter().all(known) {
            return Err(error(459, "gmm, xtinstruments(): missing panels or times"));
        }
        let lowest = scope.iter().map(|&row| ids[row]).min_by(f64::total_cmp);
        let of_lowest = data
            .keys()
            .filter(|(id, _)| Some(*id) == lowest.map(f64::to_bits));
        let lowest_from = of_lowest.map(|(_, time)| *time).min().unwrap_or(0);
        let (groups, _) = groups_in(session, &panel, kept)?;
        let (_, count) = groups_in(session, &panel, scope)?;
        Ok(Self {
            name: panel,
            ids: (groups, count),
            lowest_from,
            places: kept.iter().map(|&row| place(row)).collect(),
            data,
            differenced,
        })
    }

    /// The instruments of a list, for an equation with these rows of the sample.
    pub(super) fn columns(
        &self,
        session: &StataSession,
        names: &[String],
        list: &PanelList,
        rows: &[usize],
    ) -> Result<Vec<Vec<f64>>, SessionError> {
        let periods = || self.data.keys().map(|(_, time)| *time);
        let (first, last) = (periods().min().unwrap_or(0), periods().max().unwrap_or(0));
        // Black-box: the periods before the rows have no instruments, those after them have.
        let mut by_period: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
        for &i in rows {
            by_period.entry(self.places[i].1).or_default().push(i);
        }
        let start = by_period.keys().next().copied().unwrap_or(first);
        let n = self.places.len();
        let mut columns = Vec::new();
        for name in names {
            let values = numbers(session, name)?;
            for period in start..=last {
                let longest = usize::try_from(period - first).unwrap_or(0);
                for lag in list.lags_up_to(longest).rev() {
                    if columns.len() >= MOST_INSTRUMENTS || (columns.len() + 1) * n > MOST_CELLS {
                        return Err(error(498, "xtinstruments(): too many instruments"));
                    }
                    let mut column = vec![0.0; n];
                    for &i in by_period.get(&period).into_iter().flatten() {
                        let at = (self.places[i].0, period - lag as i64);
                        let value = self.data.get(&at).map_or(0.0, |&row| values[row]);
                        column[i] = if value.is_nan() { 0.0 } else { value };
                    }
                    columns.push(column);
                }
            }
        }
        Ok(columns)
    }

    /// Black-box: Stata mixes up the moments of the periods, and its results change with the numbers
    /// of the panels, in exactly two cases. The panel with the lowest number starts after the rows of
    /// the equation do. Or a panel has fewer rows before its first one in the equation than there are
    /// periods before the equation starts. An equation without `xtinstruments()` is no exception.
    pub(super) fn check_periods(&self, rows: &[usize]) -> Result<(), SessionError> {
        let first = self.data.keys().map(|(_, time)| *time).min().unwrap_or(0);
        let start = rows.iter().map(|&i| self.places[i].1).min();
        let start = start.unwrap_or(first);
        // By panel the first period in the equation, and the rows of the data before it.
        let mut own: HashMap<u64, (i64, i64)> = HashMap::new();
        for (panel, time) in rows.iter().map(|&i| self.places[i]) {
            let from = &mut own.entry(panel).or_insert((time, 0)).0;
            *from = time.min(*from);
        }
        for (panel, time) in self.data.keys() {
            if let Some((from, before)) = own.get_mut(panel) {
                *before += i64::from(time < from);
            }
        }
        if self.lowest_from > start || own.values().any(|(_, before)| *before < start - first) {
            let text =
                "gmm, xtinstruments() where panels start late or have gaps before the sample";
            return Err(SessionError::not_implemented(text));
        }
        Ok(())
    }

    /// The matrix of the first step: the inverse of half of the sum of `Z'HZ` over panels. `H` is the
    /// identity, or has 2 on the diagonal and -1 next to it for first differences.
    pub(super) fn weight(&self, model: &Model) -> Vec<f64> {
        let used: Vec<&Vec<f64>> = model.used().map(|(_, z)| z).collect();
        let (n, q) = (self.places.len(), used.len());
        // Most instruments of a row are zero.
        let row = |i: usize| -> Vec<(usize, f64)> {
            let all = used.iter().enumerate().map(|(a, z)| (a, z[i]));
            all.filter(|(_, z)| *z != 0.0).collect()
        };
        let rows: Vec<Vec<(usize, f64)>> = (0..n).map(row).collect();
        let places = self.places.iter().enumerate();
        let places: HashMap<(u64, i64), usize> = places.map(|(i, place)| (*place, i)).collect();
        let mut sum = vec![0.0; q * q];
        let mut add = |left: usize, right: usize, share: f64| {
            for (a, x) in &rows[left] {
                for (b, z) in &rows[right] {
                    sum[a * q + b] += share * x * z;
                }
            }
        };
        for i in 0..n {
            add(i, i, if self.differenced { 1.0 } else { 0.5 });
            let (panel, time) = self.places[i];
            let before = places.get(&(panel, time - 1));
            if let Some(&before) = before.filter(|_| self.differenced) {
                add(i, before, -0.5);
                add(before, i, -0.5);
            }
        }
        sym_invsym_pivoted(&sum, q).0
    }

    /// The matrix that `e(J)` of one step has: `weight` over the variance of the residuals.
    /// Black-box: the omitted parameters count, too.
    pub(super) fn reported(&self, weight: &[f64], u: &[f64], parameters: usize) -> Vec<f64> {
        let squares: f64 = u.iter().map(|u| u * u).sum();
        let scale = self.ids.1 as f64 * (u.len() as f64 - parameters as f64) / squares;
        weight.iter().map(|cell| cell * scale).collect()
    }
}

/// The clusters may not divide a panel of these rows, not even in other rows of the data. Black-box:
/// Stata mixes up the clusters whose numbers don't rise with those of the panels, and texts.
pub(super) fn check_clusters(
    session: &StataSession,
    (panel, cluster): (&str, &str),
    rows: &[usize],
) -> Result<(), SessionError> {
    let mixed = || {
        let text = "gmm, xtinstruments() with clusters that are not in the order of the panels";
        Err(SessionError::not_implemented(text))
    };
    let column = session.dataset().variable(cluster);
    if column.is_some_and(|column| !column.data().is_numeric()) {
        return mixed();
    }
    let (ids, clusters) = (numbers(session, panel)?, numbers(session, cluster)?);
    let pair = |row: usize| (ids[row].to_bits(), clusters[row].to_bits());
    // A panel without any cluster in these rows leaves.
    let known = rows.iter().filter(|&&row| !clusters[row].is_nan());
    let own: HashMap<u64, u64> = known.map(|&row| pair(row)).collect();
    let is_own = |(id, cluster): (u64, u64)| own.get(&id).is_none_or(|own| *own == cluster);
    if !(0..ids.len()).map(pair).all(is_own) {
        return Err(error(498, "panels are not nested within clusters"));
    }
    let pairs = (own.iter()).map(|(id, own)| (f64::from_bits(*id), f64::from_bits(*own)));
    let mut pairs: Vec<(f64, f64)> = pairs.collect();
    pairs.sort_by(|left, right| left.0.total_cmp(&right.0));
    if !pairs.is_sorted_by(|left, right| left.1 <= right.1) {
        return mixed();
    }
    Ok(())
}

/// The group of each of the rows by a variable, and how many there are.
pub(super) fn groups_in(
    session: &StataSession,
    name: &str,
    rows: &[usize],
) -> Result<(Vec<usize>, usize), SessionError> {
    let sample = SampleIndexMap::from_kept_rows(session.dataset().n_obs(), rows.to_vec());
    let all: Vec<usize> = (0..rows.len()).collect();
    cluster_groups(session, name, &sample, &all)
}

/// Whether a matrix of this kind is clustered by panel.
pub(super) fn is_by_panel(kind: &VceSpec) -> bool {
    matches!(kind, VceSpec::Robust | VceSpec::Cluster(_))
}
