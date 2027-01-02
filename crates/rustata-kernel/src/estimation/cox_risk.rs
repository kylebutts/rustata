//! Weighted sums over the risk sets of a Cox model, in one backward pass over the failure times.
//!
//! A record is at risk at the failure times in `(t0, t]`. Going backward in time, records that
//! entered before the first failure of their stratum only ever join the risk set, so one running sum
//! serves all failure times. Records with delayed entry leave it again. They are never subtracted,
//! because that would cancel digits: the failure times are halved recursively, and a record is added
//! to the largest halves in which it is at risk throughout (`O(log m)` additions per record).

use faer::traits::pulp::{Arch, Scalar, Simd, WithSimd};

use crate::estimation::tiled_sums::{Change, FEW_COLUMNS, OuterSums, Sum, TOTAL};

/// An unevaluated sum of two `f64` (about 32 digits), so that `x - mean` keeps its relative precision
/// when the mean of a risk set approaches the covariate of the failing record (monotone likelihood).
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Twofold(f64, f64);

impl Twofold {
    #[inline(always)]
    fn normalized(hi: f64, lo: f64) -> Self {
        let s = hi + lo;
        Self(s, lo - (s - hi))
    }

    pub(crate) fn of(v: f64) -> Self {
        Self(v, 0.0)
    }

    /// `a * b` without rounding (Dekker).
    #[inline(always)]
    pub(crate) fn product(a: f64, b: f64) -> Self {
        const SPLIT: f64 = 134_217_729.0; // 2^27 + 1
        let (ca, cb) = (SPLIT * a, SPLIT * b);
        let (ah, bh) = (ca - (ca - a), cb - (cb - b));
        let (al, bl) = (a - ah, b - bh);
        let p = a * b;
        Self(p, ((ah * bh - p) + ah * bl + al * bh) + al * bl)
    }

    #[inline(always)]
    pub(crate) fn plus(self, o: Self) -> Self {
        let s = self.0 + o.0;
        let v = s - self.0;
        let e = (self.0 - (s - v)) + (o.0 - v);
        Self::normalized(s, e + (self.1 + o.1))
    }

    #[inline(always)]
    pub(crate) fn minus(self, o: Self) -> Self {
        self.plus(Self(-o.0, -o.1))
    }

    #[inline(always)]
    pub(crate) fn times(self, f: f64) -> Self {
        let p = Self::product(self.0, f);
        Self::normalized(p.0, p.1 + self.1 * f)
    }

    #[inline(always)]
    fn over(self, d: Self) -> Self {
        let q = self.0 / d.0;
        Self::normalized(q, self.minus(d.times(q)).0 / d.0)
    }

    #[inline(always)]
    pub(crate) fn value(self) -> f64 {
        self.0 + self.1
    }

    /// `x - self`
    #[inline(always)]
    pub(crate) fn gap(self, x: f64) -> f64 {
        (x - self.0) - self.1
    }
}

/// One [`Twofold`] per covariate.
#[derive(Clone)]
pub(crate) struct Twofolds {
    hi: Vec<f64>,
    lo: Vec<f64>,
}

impl Twofolds {
    pub(crate) fn zero(p: usize) -> Self {
        Self {
            hi: vec![0.0; p],
            lo: vec![0.0; p],
        }
    }

    #[inline(always)]
    pub(crate) fn at(&self, a: usize) -> Twofold {
        Twofold(self.hi[a], self.lo[a])
    }

    #[inline(always)]
    fn iter(&self) -> impl Iterator<Item = Twofold> {
        self.hi
            .iter()
            .zip(&self.lo)
            .map(|(&hi, &lo)| Twofold(hi, lo))
    }

    #[inline(always)]
    fn cells(&mut self) -> impl Iterator<Item = (&mut f64, &mut f64)> {
        self.hi.iter_mut().zip(&mut self.lo)
    }
}

#[inline(always)]
fn set((hi, lo): (&mut f64, &mut f64), v: Twofold) {
    (*hi, *lo) = (v.0, v.1);
}

/// Runs a loop over `p` covariates, compiled for the vector instructions of this processor if there
/// are many.
fn for_covariates(p: usize, covariates: impl WithSimd<Output = ()>) {
    if p < FEW_COLUMNS {
        covariates.with_simd(Scalar::new());
    } else {
        Arch::new().dispatch(covariates);
    }
}

/// Covariates (`n x p`, row-major), linear predictor and weight of every record.
#[derive(Clone, Copy)]
pub(crate) struct RiskRecords<'a> {
    pub x: &'a [f64],
    pub p: usize,
    pub eta: &'a [f64],
    pub w: &'a [f64],
}

/// The sums of outer products that belong to the [`RiskSum`]s of a sweep.
const JOINED: Sum = TOTAL + 1;
pub(crate) const FAILING: Sum = TOTAL + 2;
const BOTH: Sum = TOTAL + 3;

/// Sums over a set of records with the weights `w exp(eta - top)`.
///
/// Where a function takes [`OuterSums`], these also get the weighted cross products around the mean.
/// Only products of deviations are added, so their diagonal never cancels or turns negative.
#[derive(Clone)]
pub(crate) struct RiskSum {
    /// Largest `eta` in the set (negative infinity for an empty set).
    pub top: f64,
    pub s0: Twofold,
    s1: Twofolds,
    products: Sum,
    /// Whether `products` was used since the last [`Self::clear`]. Otherwise it stands for zero.
    has_products: bool,
}

/// `dev = x - mean` before, `s1 += v x` after a record joins.
struct Join<'a> {
    x: &'a [f64],
    v: f64,
    s0: Twofold,
    s1: &'a mut Twofolds,
    dev: Option<&'a mut [f64]>,
}

/// `WithSimd` only selects the instruction set that everything inlined here is compiled for.
impl WithSimd for Join<'_> {
    type Output = ();

    #[inline(always)]
    fn with_simd<S: Simd>(self, _simd: S) {
        let (s0, v) = (self.s0, self.v);
        if let Some(dev) = self.dev {
            for ((d, &x), s1) in dev.iter_mut().zip(self.x).zip(self.s1.iter()) {
                *d = s0.times(x).minus(s1).0 / s0.0;
            }
        }
        for (cell, &x) in self.s1.cells().zip(self.x) {
            let s1 = Twofold(*cell.0, *cell.1);
            set(cell, s1.plus(Twofold::product(v, x)));
        }
    }
}

/// `s1 = a.s1 + f b.s1`, `dev = a.mean - b.mean`
struct Unite<'a> {
    a: &'a RiskSum,
    b: &'a RiskSum,
    f: f64,
    s1: &'a mut Twofolds,
    dev: Option<&'a mut [f64]>,
}

impl WithSimd for Unite<'_> {
    type Output = ();

    #[inline(always)]
    fn with_simd<S: Simd>(self, _simd: S) {
        let (a, b, f) = (self.a, self.b, self.f);
        for ((cell, a), b) in self.s1.cells().zip(a.s1.iter()).zip(b.s1.iter()) {
            set(cell, a.plus(b.times(f)));
        }
        if let Some(dev) = self.dev {
            for ((d, a), b) in dev.iter_mut().zip(a.means()).zip(b.means()) {
                *d = a.minus(b).0;
            }
        }
    }
}

/// See [`RiskSum::compare`].
struct Means<'a> {
    others: &'a RiskSum,
    failing: &'a RiskSum,
    base: &'a mut Twofolds,
    gap: &'a mut [f64],
}

impl WithSimd for Means<'_> {
    type Output = ();

    #[inline(always)]
    fn with_simd<S: Simd>(self, _simd: S) {
        if self.failing.is_empty() || self.others.is_empty() {
            let all = if self.failing.is_empty() {
                self.others
            } else {
                self.failing
            };
            for (cell, mean) in self.base.cells().zip(all.means()) {
                set(cell, mean);
            }
            self.gap.fill(0.0);
            return;
        }
        for (cell, mean) in self.base.cells().zip(self.failing.means()) {
            set(cell, mean);
        }
        for ((gap, base), others) in (self.gap.iter_mut())
            .zip(self.base.iter())
            .zip(self.others.means())
        {
            *gap = base.minus(others).value();
        }
    }
}

impl RiskSum {
    pub(crate) fn new(p: usize, products: Sum) -> Self {
        Self {
            top: f64::NEG_INFINITY,
            s0: Twofold::default(),
            s1: Twofolds::zero(p),
            products,
            has_products: false,
        }
    }

    pub(crate) fn clear(&mut self) {
        self.top = f64::NEG_INFINITY;
        self.s0 = Twofold::default();
        self.s1.hi.fill(0.0);
        self.s1.lo.fill(0.0);
        self.has_products = false;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.top == f64::NEG_INFINITY
    }

    #[inline(always)]
    fn means(&self) -> impl Iterator<Item = Twofold> {
        self.s1.iter().map(|s| s.over(self.s0))
    }

    /// The means `base` over the failing records, and how far each lies above the mean of the
    /// others (`gap`). The mean of a whole factor is `base - gap * weight of the others / phi`.
    pub(crate) fn compare(others: &Self, failing: &Self, base: &mut Twofolds, gap: &mut [f64]) {
        for_covariates(
            gap.len(),
            Means {
                others,
                failing,
                base,
                gap,
            },
        );
    }

    /// The sums of `w` and `w x`, for records whose `eta` are all zero.
    ///
    /// Two sums that differ by less than their last digit become the same number. A level that holds
    /// all weight but 1e-20 of it has the mean 1, and its residual is 0, whichever way its sum rounds.
    pub(crate) fn totals(&self) -> (f64, Vec<f64>) {
        let s0 = self.s0.value();
        let sum = |s1: Twofold| {
            let same = self.s0.minus(s1).value().abs() < s0 * (f64::EPSILON / 4.0);
            if same { s0 } else { s1.value() }
        };
        (s0, self.s1.iter().map(sum).collect())
    }

    /// The cross products, unless they are all zero.
    pub(crate) fn products(&self) -> Option<Sum> {
        self.has_products.then_some(self.products)
    }

    fn rescale(&mut self, top: f64, outer: &mut Option<OuterSums>) {
        let f = (self.top - top).exp();
        self.top = top;
        self.s0 = self.s0.times(f);
        for cell in self.s1.cells() {
            let s1 = Twofold(*cell.0, *cell.1);
            set(cell, s1.times(f));
        }
        if let (Some(outer), Some(products)) = (outer, self.products()) {
            outer.change(Change::Scale(products, f));
        }
    }

    /// Adds `scale d d'` for the next row `d` of `outer`.
    fn add_products(&mut self, scale: f64, outer: &mut OuterSums) {
        if !self.has_products {
            outer.change(Change::Clear(self.products));
            self.has_products = true;
        }
        outer.change(Change::Add(self.products, scale));
    }

    pub(crate) fn add(&mut self, r: &RiskRecords, i: usize, outer: &mut Option<OuterSums>) {
        let eta = r.eta[i];
        if eta > self.top {
            if self.is_empty() {
                self.top = eta;
            } else {
                self.rescale(eta, outer);
            }
        }
        let v = r.w[i] * (eta - self.top).exp();
        if v == 0.0 {
            return;
        }
        let s0 = self.s0;
        let mut outer = outer.as_mut().filter(|_| s0.0 > 0.0);
        let join = Join {
            x: &r.x[i * r.p..(i + 1) * r.p],
            v,
            s0,
            s1: &mut self.s1,
            dev: outer.as_mut().map(|outer| outer.next_row()),
        };
        for_covariates(r.p, join);
        if let Some(outer) = outer {
            self.add_products(v * (s0.0 / (s0.0 + v)), outer);
        }
        self.s0 = s0.plus(Twofold(v, 0.0));
    }

    /// `self = a + b`, both non-empty.
    fn set_union(&mut self, a: &Self, b: &Self, outer: &mut Option<OuterSums>) {
        let (a, b) = if a.top >= b.top { (a, b) } else { (b, a) };
        let f = (b.top - a.top).exp();
        let (sa, sb) = (a.s0, b.s0.times(f));
        self.top = a.top;
        self.s0 = sa.plus(sb);
        let to = self.products;
        self.has_products = a.has_products || b.has_products;
        if let Some(outer) = outer {
            match (a.products(), b.products()) {
                (Some(a), Some(b)) => outer.change(Change::Combine { to, a, b, f }),
                (Some(from), None) => outer.change(Change::Copy { to, from }),
                (None, Some(from)) => {
                    outer.change(Change::Copy { to, from });
                    outer.change(Change::Scale(to, f));
                }
                (None, None) => {}
            }
        }
        let mut outer = outer.as_mut().filter(|_| sb.0 > 0.0);
        let unite = Unite {
            a,
            b,
            f,
            s1: &mut self.s1,
            dev: outer.as_mut().map(|outer| outer.next_row()),
        };
        for_covariates(a.s1.hi.len(), unite);
        if let Some(outer) = outer {
            self.add_products(sa.0 * (sb.0 / (sa.0 + sb.0)), outer);
        }
    }
}

/// The failure times (by index) `from..to` at which a record is at risk without failing.
#[derive(Clone, Copy)]
struct Span {
    from: usize,
    to: usize,
    row: usize,
}

/// One stratum: its records by the failure times at which they are at risk without failing.
pub(crate) struct RiskPlan {
    times: usize,
    /// At risk from the first failure time on, last time descending.
    early: Vec<Span>,
    /// Delayed entry: first at risk after an earlier failure time.
    late: Vec<Span>,
}

impl RiskPlan {
    /// `times`: the distinct failure times, ascending. `rows`: `(row, t0, t, failed)`.
    pub(crate) fn new(times: &[f64], rows: impl Iterator<Item = (usize, f64, f64, bool)>) -> Self {
        let (mut early, mut late) = (Vec::new(), Vec::new());
        for (row, t0, t, failed) in rows {
            let from = times.partition_point(|&tk| tk <= t0);
            let to = times.partition_point(|&tk| tk <= t) - usize::from(failed);
            if from < to {
                let span = Span { from, to, row };
                if from == 0 {
                    early.push(span);
                } else {
                    late.push(span);
                }
            }
        }
        early.sort_by(|a, b| b.to.cmp(&a.to));
        Self {
            times: times.len(),
            early,
            late,
        }
    }

    /// `(from, to, row)`: the record is at risk without failing at the times `from..to`.
    pub(crate) fn spans(&self) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
        let all = self.early.iter().chain(&self.late);
        all.map(|s| (s.from, s.to, s.row))
    }

    /// How many [`Sum`]s of outer products a sweep needs.
    pub(crate) fn sums(&self) -> usize {
        // A late record is added at most once on every level of the recursion.
        let levels = self.times.next_power_of_two().ilog2() as usize + 1;
        BOTH + 1 + if self.late.is_empty() { 0 } else { levels }
    }

    /// Calls `visit(k, others, outer)` for each failure time, last one first, where `others` sums
    /// the records that are at risk at time `k` and do not fail there.
    pub(crate) fn sweep(
        &self,
        records: RiskRecords,
        outer: &mut Option<OuterSums>,
        visit: impl FnMut(usize, &RiskSum, &mut Option<OuterSums>),
    ) {
        let mut sweep = Sweep {
            records,
            waiting: &self.early,
            joined: RiskSum::new(records.p, JOINED),
            both: RiskSum::new(records.p, BOTH),
            outer,
            visit,
        };
        let nobody = RiskSum::new(records.p, BOTH);
        sweep.descend(0, self.times, &self.late, &nobody);
    }
}

struct Sweep<'a, F> {
    records: RiskRecords<'a>,
    waiting: &'a [Span],
    joined: RiskSum,
    both: RiskSum,
    outer: &'a mut Option<OuterSums>,
    visit: F,
}

impl<F: FnMut(usize, &RiskSum, &mut Option<OuterSums>)> Sweep<'_, F> {
    /// `late`: the records at risk at some but not known to be at risk at all of `from..to`;
    /// `whole`: the sum of the late records known to be at risk throughout.
    fn descend(&mut self, from: usize, to: usize, late: &[Span], whole: &RiskSum) {
        let (cover, rest): (Vec<Span>, Vec<Span>) =
            late.iter().partition(|s| s.from <= from && to <= s.to);
        let mut sum = None;
        if !cover.is_empty() {
            let mut s = whole.clone();
            s.products += 1;
            if let (Some(outer), Some(from)) = (&mut *self.outer, whole.products()) {
                let to = s.products;
                outer.change(Change::Copy { to, from });
            }
            for c in &cover {
                s.add(&self.records, c.row, self.outer);
            }
            sum = Some(s);
        }
        let whole = sum.as_ref().unwrap_or(whole);
        if rest.is_empty() {
            for k in (from..to).rev() {
                self.arrive(k, whole);
            }
            return;
        }
        let mid = from + (to - from) / 2;
        let part = |keep: fn(&Span, usize) -> bool| -> Vec<Span> {
            rest.iter().copied().filter(|s| keep(s, mid)).collect()
        };
        self.descend(mid, to, &part(|s, mid| s.to > mid), whole);
        self.descend(from, mid, &part(|s, mid| s.from < mid), whole);
    }

    fn arrive(&mut self, k: usize, late: &RiskSum) {
        while let Some((s, rest)) = self.waiting.split_first()
            && s.to > k
        {
            self.joined.add(&self.records, s.row, self.outer);
            self.waiting = rest;
        }
        let others = if late.is_empty() {
            &self.joined
        } else if self.joined.is_empty() {
            late
        } else {
            self.both.set_union(&self.joined, late, self.outer);
            &self.both
        };
        (self.visit)(k, others, self.outer);
    }
}
