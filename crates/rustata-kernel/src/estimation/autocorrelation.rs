//! Autocorrelations of one series and the regressions on its lags, for `corrgram`, `ac` and `pac`.
//!
//! The regression of `y` on its first `k` lags needs the sums of `y[t-i] * y[t-j]` over all
//! observations with `k` lags. For one distance `j - i`, all of these sums, also those of the other
//! regressions, run over the same products, and only begin and end at different places. So one pass
//! over the series for each distance gives all of them, each added up in the order of time as if it
//! were alone.

use std::ops::Range;

/// The most numbers that are kept for the regressions of one pass.
const MOST_KEPT: usize = 4 << 20;

/// The rows whose fitted values are computed together.
const BLOCK: usize = 512;

/// The observations of a series in the order of time.
pub(crate) struct Series {
    values: Vec<f64>,
    steps: Vec<i64>,
    /// The places of observations without a gap between them.
    runs: Vec<Range<usize>>,
}

/// The sums for the regression of a series on its first lags and a constant.
pub(crate) struct LagSums<'a> {
    series: &'a Series,
    /// The number of lags.
    pub(crate) lags: usize,
    /// The number of observations that have all lags.
    pub(crate) n: usize,
    /// `products[i * (lags + 1) + j]` belongs to the lags `i <= j`, and lag 0 is the series.
    products: &'a [f64],
    /// The sum of each lag.
    sums: &'a [f64],
}

impl Series {
    /// `observations` are pairs of step and value; the steps ascend.
    pub(crate) fn new(observations: impl Iterator<Item = (i64, f64)>) -> Self {
        let (steps, values): (Vec<i64>, Vec<f64>) = observations.unzip();
        let mut runs = Vec::new();
        let mut start = 0;
        for end in 1..=steps.len() {
            if end == steps.len() || steps[end] != steps[end - 1] + 1 {
                runs.push(start..end);
                start = end;
            }
        }
        Self {
            values,
            steps,
            runs,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether all observations are the same number, so that no correlation exists. The sums below
    /// don't show it: the mean of a number like 0.1 has a rounding error, and then the variance is
    /// tiny instead of zero.
    pub(crate) fn is_constant(&self) -> bool {
        self.values.windows(2).all(|pair| pair[0] == pair[1])
    }

    /// The autocorrelations of the lags 1 to `lags`, which is less than the number of observations.
    /// NaN for a constant, and for a lag without any pair.
    pub(crate) fn autocorrelations(&self, lags: usize) -> Vec<f64> {
        if self.is_constant() {
            return vec![f64::NAN; lags];
        }
        let mean = self.values.iter().sum::<f64>() / self.len() as f64;
        let total: f64 = self.values.iter().map(|&y| (y - mean).powi(2)).sum();
        let centered: Vec<f64> = self.values.iter().map(|&y| y - mean).collect();
        let share = |covariance: Option<f64>| match covariance {
            Some(covariance) if total > 0.0 => covariance / total,
            _ => f64::NAN,
        };
        if self.runs.len() > 1 {
            return (1..=lags)
                .map(|lag| share(self.covariance_across_gaps(&centered, lag)))
                .collect();
        }
        // The sum of lag `lags - i` is at place `i`, so that the partners of an observation are in the
        // order of memory.
        let mut sums = vec![0.0; lags];
        for (t, &y) in centered.iter().enumerate().skip(1) {
            let first = lags.saturating_sub(t);
            let partners = &centered[t + first - lags..t];
            for (sum, partner) in sums[first..].iter_mut().zip(partners) {
                *sum += y * partner;
            }
        }
        sums.into_iter().rev().map(|sum| share(Some(sum))).collect()
    }

    /// None if no two observations are `lag` steps apart.
    fn covariance_across_gaps(&self, centered: &[f64], lag: usize) -> Option<f64> {
        let mut sum = None;
        let mut partner = 0;
        for (&step, &y) in self.steps.iter().zip(centered) {
            let wanted = step - lag as i64;
            while self.steps[partner] < wanted {
                partner += 1;
            }
            if self.steps[partner] == wanted {
                *sum.get_or_insert(0.0) += y * centered[partner];
            }
        }
        sum
    }

    /// The last coefficient of the regression on the first `k` lags and a constant, for `k` from 1 to
    /// `lags`, as `solve` finds it. NaN if it finds none, if there are too few observations, and for
    /// a constant.
    pub(crate) fn partial_autocorrelations(
        &self,
        lags: usize,
        solve: impl Fn(&LagSums) -> Option<f64>,
    ) -> Vec<f64> {
        if self.is_constant() {
            return vec![f64::NAN; lags];
        }
        let mut found = Vec::with_capacity(lags);
        while found.len() < lags {
            let first = found.len() + 1;
            let mut kept = (first + 1) * (first + 1);
            let mut last = first;
            while last < lags && kept + (last + 2) * (last + 2) <= MOST_KEPT {
                last += 1;
                kept += (last + 1) * (last + 1);
            }
            self.solve_each(first..last + 1, &solve, &mut found);
        }
        found
    }

    fn solve_each(
        &self,
        models: Range<usize>,
        solve: &impl Fn(&LagSums) -> Option<f64>,
        found: &mut Vec<f64>,
    ) {
        let size = |k: usize| k + 1;
        let mut products: Vec<Vec<f64>> = models
            .clone()
            .map(|k| vec![0.0; size(k) * size(k)])
            .collect();
        let mut sums: Vec<Vec<f64>> = models.clone().map(|k| vec![0.0; size(k)]).collect();
        let values = &self.values[..];
        self.window_sums(
            0,
            &models,
            |t| values[t],
            |k, lag, sum| {
                sums[k - models.start][lag] = sum;
            },
        );
        for distance in 0..models.end {
            let term = |t: usize| values[t] * values[t - distance];
            self.window_sums(distance, &models, term, |k, lag, sum| {
                products[k - models.start][lag * size(k) + lag + distance] = sum;
            });
        }
        for k in models.clone() {
            let rows = |run: &Range<usize>| run.len().saturating_sub(k);
            let n = self.runs.iter().map(rows).sum();
            let sums = LagSums {
                series: self,
                lags: k,
                n,
                products: &products[k - models.start],
                sums: &sums[k - models.start],
            };
            let last = (n > size(k)).then(|| solve(&sums)).flatten();
            found.push(last.unwrap_or(f64::NAN));
        }
    }

    /// For each number of lags `k` in `models` and each lag from 0 to `k - distance`: the sum of
    /// `term(t - lag)` over the observations `t` that have `k` lags, in the order of time. `term` may
    /// look back by `distance`.
    fn window_sums(
        &self,
        distance: usize,
        models: &Range<usize>,
        term: impl Fn(usize) -> f64,
        mut give: impl FnMut(usize, usize, f64),
    ) {
        let most = models.end - 1;
        if let [run] = &self.runs[..] {
            // The sums of all models that begin at the same place are the same up to their end: `sums`
            // has one for each distance `k - lag` of that place from the start of the series.
            let mut sums = vec![0.0; most + 1];
            for t in run.start + distance..run.end {
                let term = term(t);
                let begun = most.min(t - run.start);
                for sum in &mut sums[distance..=begun] {
                    *sum += term;
                }
                // The windows of this lag end here.
                let lag = run.end - 1 - t;
                if lag + distance <= most {
                    for k in models.start.max(lag + distance)..=most {
                        give(k, lag, sums[k - lag]);
                    }
                }
            }
            return;
        }
        let windows: Vec<(usize, usize)> = models
            .clone()
            .flat_map(|k| (0..(k + 1).saturating_sub(distance)).map(move |lag| (k, lag)))
            .collect();
        let mut sums = vec![0.0; windows.len()];
        for run in &self.runs {
            // The places that belong to every window, if there are any.
            let common = run.start + most..(run.end - run.start).saturating_sub(most) + run.start;
            let add = |sums: &mut [f64], from: Option<usize>, to: Option<usize>| {
                for (sum, &(k, lag)) in sums.iter_mut().zip(&windows) {
                    if run.len() > k {
                        let start = from.unwrap_or(run.start + k - lag);
                        let end = to.unwrap_or(run.end - lag);
                        (start..end).for_each(|t| *sum += term(t));
                    }
                }
            };
            if common.is_empty() {
                add(&mut sums, None, None);
                continue;
            }
            add(&mut sums, None, Some(common.start));
            for t in common.clone() {
                let term = term(t);
                sums.iter_mut().for_each(|sum| *sum += term);
            }
            add(&mut sums, Some(common.end), None);
        }
        for (&(k, lag), sum) in windows.iter().zip(sums) {
            give(k, lag, sum);
        }
    }
}

impl LagSums<'_> {
    /// `X'X` by rows and `X'y`: the lags from the first to the last, then the constant.
    pub(crate) fn normal_equations(&self) -> (Vec<f64>, Vec<f64>) {
        let size = self.lags + 1;
        let mut xx = vec![0.0; size * size];
        let mut xy = vec![0.0; size];
        for a in 0..self.lags {
            xy[a] = self.products[a + 1];
            for b in a..self.lags {
                let sum = self.products[(a + 1) * size + b + 1];
                xx[a * size + b] = sum;
                xx[b * size + a] = sum;
            }
            xx[a * size + self.lags] = self.sums[a + 1];
            xx[self.lags * size + a] = self.sums[a + 1];
        }
        xx[size * size - 1] = self.n as f64;
        xy[self.lags] = self.sums[0];
        (xx, xy)
    }

    /// The sum of squared residuals of `coefficients` and that of the distances from the mean.
    pub(crate) fn residual_and_total(&self, coefficients: &[f64]) -> (f64, f64) {
        let values = &self.series.values[..];
        let mean = self.sums[0] / self.n as f64;
        let (mut residual, mut total) = (0.0, 0.0);
        let mut fitted = [0.0; BLOCK];
        for run in &self.series.runs {
            let rows = run.start + self.lags.min(run.len())..run.end;
            for start in rows.clone().step_by(BLOCK) {
                let y = &values[start..rows.end.min(start + BLOCK)];
                let fitted = &mut fitted[..y.len()];
                fitted.fill(0.0);
                for (lag, coefficient) in (1..=self.lags).zip(coefficients) {
                    let lagged = &values[start - lag..][..y.len()];
                    for (fitted, x) in fitted.iter_mut().zip(lagged) {
                        *fitted += x * coefficient;
                    }
                }
                for (y, fitted) in y.iter().zip(fitted) {
                    let e = y - (*fitted + coefficients[self.lags]);
                    residual += e * e;
                    let d = y - mean;
                    total += d * d;
                }
            }
        }
        (residual, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// The sums of one regression, one observation after the other.
    fn one_by_one(series: &BTreeMap<i64, f64>, k: usize) -> (usize, Vec<f64>, Vec<f64>) {
        let size = k + 1;
        let (mut n, mut xx, mut xy) = (0, vec![0.0; size * size], vec![0.0; size]);
        for (&t, &y) in series {
            let lags = (1..=k as i64).map(|lag| series.get(&(t - lag)).copied());
            let Some(mut row) = lags.collect::<Option<Vec<f64>>>() else {
                continue;
            };
            row.push(1.0);
            n += 1;
            for a in 0..size {
                xy[a] += row[a] * y;
                for b in 0..size {
                    xx[a * size + b] += row[a] * row[b];
                }
            }
        }
        (n, xx, xy)
    }

    fn series_with(gaps: &[i64], n: i64) -> BTreeMap<i64, f64> {
        let mut state = 7_u64;
        let mut uniform = || {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 11) as f64 / (1_u64 << 53) as f64
        };
        let value = |t: i64| (t, (uniform() - 0.3) * 10_f64.powi((t % 5) as i32));
        (1..=n).filter(|t| !gaps.contains(t)).map(value).collect()
    }

    fn bits(values: &[f64]) -> Vec<u64> {
        values.iter().map(|v| v.to_bits()).collect()
    }

    #[test]
    fn one_pass_gives_the_sums_of_every_regression() {
        let weekends: Vec<i64> = (1..200).filter(|t| t % 7 >= 5).collect();
        let few = [1, 40, 41, 90, 96];
        for (gaps, n, lags) in [
            (&[][..], 300, 40),
            (&[][..], 12, 11),
            (&[][..], 600, 3),
            (&few[..], 150, 25),
            (&few[..], 100, 95),
            (&weekends[..], 200, 9),
        ] {
            let map = series_with(gaps, n);
            let series = Series::new(map.iter().map(|(&t, &y)| (t, y)));
            let solved = std::cell::Cell::new(0);
            let last = series.partial_autocorrelations(lags, |sums| {
                let (n, xx, xy) = one_by_one(&map, sums.lags);
                let (ours, right) = sums.normal_equations();
                assert_eq!(n, sums.n);
                assert_eq!(bits(&ours), bits(&xx), "{lags} {}", sums.lags);
                assert_eq!(bits(&right), bits(&xy), "{lags} {}", sums.lags);
                solved.set(solved.get() + 1);
                Some(sums.lags as f64)
            });
            assert_eq!(last.len(), lags);
            assert!(solved.get() > 0);
            for (k, last) in (1..).zip(last) {
                let has_enough = one_by_one(&map, k).0 > k + 1;
                assert_eq!(has_enough, last == k as f64, "{k}");
            }
        }
    }

    /// Stata shows `(n - 1) / n` and the like for some constants and lengths, such as 0.1 three times,
    /// where its mean is not the constant. There is no correlation in these either.
    #[test]
    fn a_constant_of_any_length_has_no_correlations() {
        for constant in [0.1, 1.0 / 3.0, f64::from(0.1_f32), 1e10 + 0.1, -2.7, 0.0] {
            for n in 2..60 {
                let series = Series::new((0..n).map(|t| (t + t / 7, constant)));
                let lags = n as usize - 1;
                let all = series.autocorrelations(lags);
                let partial = series.partial_autocorrelations(lags, |_| Some(0.0));
                assert_eq!((all.len(), partial.len()), (lags, lags));
                assert!(
                    all.iter().chain(&partial).all(|r| r.is_nan()),
                    "{constant} {n}"
                );
            }
        }
        // One other number, however close, is a variance.
        let other = |t: i64| if t == 4 { 0.1_f64.next_up() } else { 0.1 };
        let series = Series::new((0..9).map(|t| (t, other(t))));
        assert!(series.autocorrelations(3).iter().all(|r| r.is_finite()));
    }

    #[test]
    fn residuals_are_those_of_each_row() {
        for gaps in [&[][..], &[700, 1400][..]] {
            let map = series_with(gaps, 2_000);
            let series = Series::new(map.iter().map(|(&t, &y)| (t, y)));
            series.partial_autocorrelations(6, |sums| {
                let k = sums.lags;
                let b: Vec<f64> = (0..=k).map(|i| 0.7 / (i + 1) as f64).collect();
                let has_lags = |t: &i64| (1..=k as i64).all(|lag| map.contains_key(&(t - lag)));
                let rows: Vec<i64> = map.keys().copied().filter(has_lags).collect();
                let mean = rows.iter().map(|t| map[t]).sum::<f64>() / rows.len() as f64;
                let (mut rss, mut tss) = (0.0, 0.0);
                for t in rows {
                    let mut fitted = 0.0;
                    for (lag, b) in (1..=k as i64).zip(&b) {
                        fitted += map[&(t - lag)] * b;
                    }
                    fitted += b[k];
                    let (e, d) = (map[&t] - fitted, map[&t] - mean);
                    rss += e * e;
                    tss += d * d;
                }
                let (ours_rss, ours_tss) = sums.residual_and_total(&b);
                assert_eq!(bits(&[ours_rss, ours_tss]), bits(&[rss, tss]));
                None
            });
        }
    }

    #[test]
    fn autocorrelations_are_those_of_each_pair() {
        for (gaps, n, lags) in [
            (&[][..], 300, 40),
            (&[][..], 9, 8),
            (&[3, 50, 51][..], 80, 79),
        ] {
            let map = series_with(gaps, n);
            let series = Series::new(map.iter().map(|(&t, &y)| (t, y)));
            let mean = map.values().sum::<f64>() / map.len() as f64;
            let total: f64 = map.values().map(|&y| (y - mean).powi(2)).sum();
            for (lag, ours) in (1..).zip(series.autocorrelations(lags.min(map.len() - 1))) {
                let mut sum = None;
                for (t, y) in &map {
                    if let Some(partner) = map.get(&(t - lag)) {
                        *sum.get_or_insert(0.0) += (y - mean) * (partner - mean);
                    }
                }
                let theirs = sum.map_or(f64::NAN, |sum: f64| sum / total);
                assert_eq!(ours.to_bits(), theirs.to_bits(), "{lag}");
            }
        }
    }
}
