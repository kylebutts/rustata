//! The row functions of `egen`, in blocks of rows: one variable after the other, like Stata.

use super::*;
use crate::dataset::{MAX_STATA_DOUBLE, MAX_STATA_FLOAT, PackedDouble};
use crate::runtime::expr::{FLAT_BLOCK_LEN, col_fill_packed_block};

const MISSING_DOT: f64 = PackedDouble::MISSING_DOT.raw();

/// What a row function does with the numbers of a row. All values here are packed: a number, or a
/// missing value above [`MAX_STATA_DOUBLE`].
#[derive(Clone, Copy)]
enum RowFunction {
    /// Missing values count as zero.
    Total,
    /// `rowtotal(…), missing`
    TotalOrMissing,
    Max,
    Min,
    /// `rowlast()`, and `rowfirst()` with the variables in reverse order
    Last,
    Mean,
    Sd,
    Median,
    Percentile(f64),
    CountMissing,
    CountOther,
}

impl RowFunction {
    fn new(call: &EgenCall, percent: f64) -> Self {
        match call.func.as_str() {
            "rowtotal" if call.flag("missing", 1) => Self::TotalOrMissing,
            "rowtotal" => Self::Total,
            "rowmax" => Self::Max,
            "rowmin" => Self::Min,
            "rowfirst" | "rowlast" => Self::Last,
            "rowmean" => Self::Mean,
            "rowsd" => Self::Sd,
            "rowmedian" => Self::Median,
            "rowpctile" => Self::Percentile(percent),
            "rowmiss" => Self::CountMissing,
            _ => Self::CountOther,
        }
    }
}

/// Whether a packed value is a number.
#[inline(always)]
fn is_number(value: f64) -> bool {
    value <= MAX_STATA_DOUBLE
}

/// A result, or `.` if it is too large for Stata.
#[inline(always)]
fn stored(value: f64) -> f64 {
    if value.abs() <= MAX_STATA_DOUBLE {
        value + 0.0
    } else {
        MISSING_DOT
    }
}

/// The new variable of a row function.
pub(super) struct RowValues<'a> {
    function: RowFunction,
    cols: Vec<&'a ColumnData>,
    /// `None` if all rows are selected.
    mask: Option<&'a [bool]>,
    storage: StataStorageType,
}

impl<'a> RowValues<'a> {
    /// `None` for a type of text, and if the new variable may need another type than `storage` on
    /// the way, which only the integer types do.
    pub(super) fn new(
        call: &'a EgenCall,
        cols: &[&'a ColumnData],
        percent: f64,
        storage: StataStorageType,
    ) -> Option<Self> {
        let function = RowFunction::new(call, percent);
        let floating = matches!(storage, StataStorageType::Float | StataStorageType::Double);
        let stepwise = matches!(
            function,
            RowFunction::Total
                | RowFunction::TotalOrMissing
                | RowFunction::Max
                | RowFunction::Min
                | RowFunction::Last
        );
        if storage.is_string() || (stepwise && !floating) {
            return None;
        }
        let mut cols = cols.to_vec();
        if call.func == "rowfirst" {
            cols.reverse();
        }
        Some(Self {
            function,
            cols,
            mask: (!call.all_selected).then_some(call.mask.as_slice()),
            storage,
        })
    }

    /// The column with `n_obs` rows and how many of the results are missing. One that does not fit
    /// into the type is missing in the column, but not counted here.
    pub(super) fn column(&self, n_obs: usize, threads: usize) -> (ColumnData, usize) {
        macro_rules! column {
            ($variant:ident) => {{
                let (cells, missing) = self.cells(n_obs, threads);
                let hint = match self.storage {
                    _ if missing > 0 => Some(true),
                    StataStorageType::Double => Some(false),
                    _ => None,
                };
                (
                    ColumnData::$variant(PackedCol::from_vec_with_hint(cells, hint)),
                    missing,
                )
            }};
        }
        match self.storage {
            StataStorageType::Byte => column!(Byte),
            StataStorageType::Int => column!(Int),
            StataStorageType::Long => column!(Long),
            StataStorageType::Float => column!(Float),
            _ => column!(Double),
        }
    }

    fn cells<P: PackedNum>(&self, n_obs: usize, threads: usize) -> (Vec<P>, usize) {
        let fill = |gathered: &mut Vec<f64>, start: usize, cells: &mut [P]| {
            let mut values = [MISSING_DOT; FLAT_BLOCK_LEN];
            let values = &mut values[..cells.len()];
            let on = self.mask.map(|mask| &mask[start..start + cells.len()]);
            if on.is_none_or(|on| on.contains(&true)) {
                self.block(start, values, gathered);
            }
            if let Some(on) = on {
                for (value, &on) in values.iter_mut().zip(on) {
                    *value = if on { *value } else { MISSING_DOT };
                }
            }
            let mut missing = 0;
            for (cell, &mut value) in cells.iter_mut().zip(values) {
                *cell = P::from_stata_num(PackedDouble::from_raw(value).to_stata_num());
                missing += usize::from(!is_number(value));
            }
            missing
        };
        #[cfg(not(target_arch = "wasm32"))]
        if crate::parallel::is_worth_threads(n_obs.saturating_mul(self.cols.len()), MANY_CELLS)
            && let Some(filled) = crate::parallel::collect_blocks::<_, _, FLAT_BLOCK_LEN>(
                threads,
                n_obs,
                P::MISSING_DOT,
                Vec::new,
                fill,
            )
        {
            return filled;
        }
        #[cfg(target_arch = "wasm32")]
        let _ = threads;
        let mut cells = vec![P::MISSING_DOT; n_obs];
        let mut gathered = Vec::new();
        let mut missing = 0;
        for (block, cells) in cells.chunks_mut(FLAT_BLOCK_LEN).enumerate() {
            missing += fill(&mut gathered, block * FLAT_BLOCK_LEN, cells);
        }
        (cells, missing)
    }

    /// The results of the rows from `start` on, which have the value `.` before.
    fn block(&self, start: usize, results: &mut [f64], gathered: &mut Vec<f64>) {
        match self.function {
            RowFunction::Total => self.steps(start, results, |old, new| {
                if is_number(old) {
                    stored(old + new)
                } else {
                    old
                }
            }),
            RowFunction::TotalOrMissing => self.steps(start, results, |old, new| {
                match (is_number(old), is_number(new)) {
                    (true, true) => stored(old + new),
                    (true, false) => old,
                    (false, _) => new,
                }
            }),
            RowFunction::Max => self.steps(start, results, |old, new| {
                match (is_number(old), is_number(new)) {
                    (true, true) => old.max(new),
                    (true, false) => old,
                    (false, _) => new,
                }
            }),
            RowFunction::Min => self.steps(start, results, |old, new| {
                match (is_number(old), is_number(new)) {
                    (true, true) => old.min(new),
                    (true, false) => old,
                    (false, _) => new,
                }
            }),
            RowFunction::Last => self.steps(
                start,
                results,
                |old, new| {
                    if is_number(new) { new } else { old }
                },
            ),
            RowFunction::Mean => {
                let (sums, counts) = self.sums(start, results.len());
                for ((result, sum), count) in results.iter_mut().zip(sums).zip(counts) {
                    if count > 0.0 {
                        *result = stored(sum / count);
                    }
                }
            }
            RowFunction::Sd => self.deviations(start, results),
            RowFunction::Median | RowFunction::Percentile(_) => {
                self.quantiles(start, results, gathered);
            }
            RowFunction::CountMissing => self.counts(start, results, true),
            RowFunction::CountOther => self.counts(start, results, false),
        }
    }

    /// Takes the variables one by one into the results so far, which are stored in the type of the
    /// new variable each time.
    #[inline(always)]
    fn steps(&self, start: usize, results: &mut [f64], step: impl Fn(f64, f64) -> f64) {
        let mut values = [0.0; FLAT_BLOCK_LEN];
        let values = &mut values[..results.len()];
        for (place, col) in self.cols.iter().enumerate() {
            col_fill_packed_block(col, start, values);
            match self.function {
                RowFunction::Total => replace_missing(values, 0.0),
                RowFunction::TotalOrMissing | RowFunction::Min => {
                    replace_missing(values, MISSING_DOT);
                }
                _ => {}
            }
            if place == 0 {
                results.copy_from_slice(values);
            } else {
                for (result, &value) in results.iter_mut().zip(&*values) {
                    *result = step(*result, value);
                }
            }
            if self.storage == StataStorageType::Float {
                for result in results.iter_mut() {
                    *result = rounded_to_float(*result);
                }
            }
        }
    }

    /// The sum and the number of the numbers in each row.
    fn sums(&self, start: usize, len: usize) -> ([f64; FLAT_BLOCK_LEN], [f64; FLAT_BLOCK_LEN]) {
        let mut sums = [0.0; FLAT_BLOCK_LEN];
        let mut counts = [0.0; FLAT_BLOCK_LEN];
        let mut values = [0.0; FLAT_BLOCK_LEN];
        let values = &mut values[..len];
        for col in &self.cols {
            col_fill_packed_block(col, start, values);
            for ((sum, count), &value) in sums.iter_mut().zip(&mut counts).zip(&*values) {
                // Adding zero changes no sum, because none of them is a negative zero.
                *sum += if is_number(value) { value } else { 0.0 };
                *count += if is_number(value) { 1.0 } else { 0.0 };
            }
        }
        (sums, counts)
    }

    fn deviations(&self, start: usize, results: &mut [f64]) {
        let (sums, counts) = self.sums(start, results.len());
        let mut means = sums;
        for (mean, count) in means.iter_mut().zip(counts) {
            *mean /= count;
        }
        let mut squares = [0.0; FLAT_BLOCK_LEN];
        let mut values = [0.0; FLAT_BLOCK_LEN];
        let values = &mut values[..results.len()];
        for col in &self.cols {
            col_fill_packed_block(col, start, values);
            for ((square, mean), &value) in squares.iter_mut().zip(means).zip(&*values) {
                let square_of_value = (value - mean) * (value - mean);
                *square += if is_number(value) {
                    square_of_value
                } else {
                    0.0
                };
            }
        }
        for ((result, square), count) in results.iter_mut().zip(squares).zip(counts) {
            if count >= 2.0 {
                *result = stored((square / (count - 1.0)).sqrt());
            }
        }
    }

    fn quantiles(&self, start: usize, results: &mut [f64], gathered: &mut Vec<f64>) {
        let len = results.len();
        gathered.resize(self.cols.len() * len, 0.0);
        for (col, values) in self.cols.iter().zip(gathered.chunks_mut(len)) {
            col_fill_packed_block(col, start, values);
        }
        let mut row = Vec::with_capacity(self.cols.len());
        for (place, result) in results.iter_mut().enumerate() {
            row.clear();
            let values = gathered[place..].iter().step_by(len).copied();
            row.extend(values.filter(|&value| is_number(value)));
            row.sort_unstable_by(f64::total_cmp);
            let count = row.len();
            let quantile = match self.function {
                RowFunction::Percentile(percent) => percentile(&row, percent),
                _ if count == 0 => None,
                _ if count % 2 == 1 => Some(row[count / 2]),
                _ => Some(0.5 * (row[count / 2 - 1] + row[count / 2])),
            };
            if let Some(quantile) = quantile {
                *result = stored(quantile);
            }
        }
    }

    /// How many values of a row are missing, or how many are not. An empty text is missing.
    fn counts(&self, start: usize, results: &mut [f64], missing: bool) {
        results.fill(0.0);
        let mut values = [0.0; FLAT_BLOCK_LEN];
        let values = &mut values[..results.len()];
        for col in &self.cols {
            match col {
                ColumnData::Str(texts) => {
                    for (row, result) in (start..).zip(results.iter_mut()) {
                        *result += f64::from(texts.is_row_empty(row) == missing);
                    }
                }
                ColumnData::StrL(texts) => {
                    for (text, result) in texts[start..].iter().zip(results.iter_mut()) {
                        *result += f64::from(text.is_empty() == missing);
                    }
                }
                _ => {
                    col_fill_packed_block(col, start, values);
                    for (&value, result) in values.iter().zip(results.iter_mut()) {
                        *result += f64::from(is_number(value) != missing);
                    }
                }
            }
        }
    }
}

/// So many cells are worth several threads.
#[cfg(not(target_arch = "wasm32"))]
const MANY_CELLS: usize = 200_000;

#[inline]
fn replace_missing(values: &mut [f64], by: f64) {
    for value in values {
        *value = if is_number(*value) { *value } else { by };
    }
}

#[inline(always)]
fn rounded_to_float(value: f64) -> f64 {
    let rounded = value as f32;
    if !is_number(value) {
        value
    } else if rounded.abs() <= MAX_STATA_FLOAT {
        f64::from(rounded) + 0.0
    } else {
        MISSING_DOT
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The functions that take all values of a row at once, computed row by row.
    fn row_by_row(func: &str, cols: &[&ColumnData], mask: &[bool], percent: f64) -> Vec<StataNum> {
        let mut out = vec![MISSING; mask.len()];
        for (row, slot) in out.iter_mut().enumerate() {
            if !mask[row] {
                continue;
            }
            let mut sum = 0.0f64;
            let mut nonmiss = 0usize;
            let mut miss = 0usize;
            let mut vals: Vec<f64> = Vec::new();
            let track_vals = matches!(func, "rowsd" | "rowmedian" | "rowpctile");
            for col in cols {
                match col {
                    ColumnData::Str(col) => {
                        if col.is_row_empty(row) {
                            miss += 1;
                        } else {
                            nonmiss += 1;
                        }
                    }
                    ColumnData::StrL(values) => {
                        if values[row].is_empty() {
                            miss += 1;
                        } else {
                            nonmiss += 1;
                        }
                    }
                    _ => match col.get_num(row).expect("valid numeric row") {
                        StataNum::Finite(x) => {
                            nonmiss += 1;
                            sum += x;
                            if track_vals {
                                vals.push(x);
                            }
                        }
                        StataNum::Missing(_) => {
                            miss += 1;
                        }
                    },
                }
            }
            *slot = match func {
                "rowmean" => {
                    if nonmiss == 0 {
                        MISSING
                    } else {
                        StataNum::from_f64(sum / nonmiss as f64)
                    }
                }
                "rowmedian" => {
                    if vals.is_empty() {
                        MISSING
                    } else {
                        vals.sort_by(f64::total_cmp);
                        let m = vals.len();
                        let med = if m % 2 == 1 {
                            vals[m / 2]
                        } else {
                            0.5 * (vals[m / 2 - 1] + vals[m / 2])
                        };
                        StataNum::from_f64(med)
                    }
                }
                "rowpctile" => {
                    vals.sort_by(f64::total_cmp);
                    percentile(&vals, percent).map_or(MISSING, StataNum::from_f64)
                }
                "rowsd" => {
                    if vals.len() < 2 {
                        MISSING
                    } else {
                        let mean = sum / (vals.len() as f64);
                        let ss: f64 = vals.iter().map(|&v| (v - mean) * (v - mean)).sum();
                        StataNum::from_f64((ss / ((vals.len() - 1) as f64)).sqrt())
                    }
                }
                "rowmiss" => StataNum::Finite(miss as f64),
                _ => StataNum::Finite(nonmiss as f64),
            };
        }
        out
    }

    fn call(func: &str, storage: StataStorageType, mask: &[bool], missing: bool) -> EgenCall {
        let opts = if missing { ", missing" } else { "" };
        EgenCall {
            storage: Some(storage),
            newvar: "z".to_string(),
            func: func.to_string(),
            args: String::new(),
            if_expr: None,
            in_range_raw: None,
            has_in: false,
            all_selected: mask.iter().all(|&on| on),
            mask: mask.to_vec(),
            in_mask: None,
            few_rows: None,
            draws: None,
            by_vars: Vec::new(),
            by_from_option: false,
            opts: parse_options(opts.trim_start_matches(", ")).expect("options"),
            values: std::cell::RefCell::new(None),
            few_values: std::cell::RefCell::new(None),
            whole: std::cell::OnceCell::new(),
        }
    }

    /// Numbers of all sizes, missing values with and without a letter.
    fn number(at: usize) -> StataNum {
        let mixed = (at as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15) >> 20;
        let size = [1.0, 1e-3, 7.0, 1e37, 1e307, 1e-300][(mixed % 41 % 6) as usize];
        match mixed % 11 {
            0 => MISSING,
            1 => StataNum::Missing(StataMissing::B),
            2 => StataNum::Finite(0.0),
            _ => StataNum::from_f64(((mixed >> 8) % 2001) as f64 / 7.0 * size - 100.0 * size),
        }
    }

    #[test]
    fn blocks_give_the_same_as_row_by_row() {
        let n = 9 * FLAT_BLOCK_LEN + 5;
        let mut columns: Vec<ColumnData> = [
            StataStorageType::Double,
            StataStorageType::Float,
            StataStorageType::Byte,
            StataStorageType::Double,
            StataStorageType::Long,
            StataStorageType::Int,
            StataStorageType::Float,
        ]
        .iter()
        .enumerate()
        .map(|(place, &storage)| {
            let values: Vec<StataNum> = (0..n).map(|row| number(row * 7 + place)).collect();
            numeric_column(storage, &values).expect("numeric")
        })
        .collect();
        // Large numbers do not fit into a `byte`, so give it some of its own.
        let small: Vec<StataNum> = (0..n)
            .map(|row| StataNum::Finite((row % 90) as f64))
            .collect();
        columns.push(numeric_column(StataStorageType::Byte, &small).expect("numeric"));
        let all: Vec<&ColumnData> = columns.iter().collect();
        let everywhere = vec![true; n];
        let some: Vec<bool> = (0..n)
            .map(|row| row % 5 != 2 && !(70..200).contains(&row))
            .collect();
        for func in [
            "rowtotal",
            "rowmax",
            "rowmin",
            "rowfirst",
            "rowlast",
            "rowmean",
            "rowsd",
            "rowmedian",
            "rowpctile",
            "rowmiss",
            "rownonmiss",
        ] {
            for storage in [
                StataStorageType::Double,
                StataStorageType::Float,
                StataStorageType::Byte,
            ] {
                for (cols, mask, missing) in [
                    (&all[..], &everywhere, false),
                    (&all[..], &some, true),
                    (&all[3..4], &some, false),
                    (&all[4..6], &everywhere, true),
                ] {
                    let call = call(func, storage, mask, missing);
                    let stepwise = stepwise_row_values(&call, cols, storage).expect(func);
                    let is_stepwise = stepwise.is_some();
                    let (end, want) =
                        stepwise.unwrap_or_else(|| (storage, row_by_row(func, cols, mask, 30.0)));
                    let Some(values) = RowValues::new(&call, cols, 30.0, storage) else {
                        assert!(is_stepwise && storage == StataStorageType::Byte, "{func}");
                        continue;
                    };
                    assert_eq!(end, storage, "{func}");
                    let count = want.iter().filter(|value| value.is_missing()).count();
                    let want = numeric_column(storage, &want).expect("numeric");
                    for threads in [1, 4] {
                        let (column, missing) = values.column(n, threads);
                        assert_eq!(missing, count, "{func} {storage:?}");
                        assert_eq!(column, want, "{func} {storage:?}");
                    }
                }
            }
        }
    }
}
