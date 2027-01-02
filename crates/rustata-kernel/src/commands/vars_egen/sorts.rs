//! The sorts inside Stata's `egen` and `duplicates`. They only move the numbers behind `sort`, see
//! [`crate::session::inner_sorts`].
//!
//! Black-box Stata 19.5: each function here takes as many numbers as Stata on all of 200 to 260
//! small data sets, many of which are in order by some of the keys.

use super::*;
use crate::commands::wrangle::cell_is_missing_at;
use crate::session::inner_sorts::{Run as Course, sort_keys};

/// What `egen` sorts to compute its new variable, which exists already.
pub(super) fn count_egen_sorts(session: &StataSession, call: &EgenCall) {
    let data = session.dataset();
    let by = indices(data, &call.by_vars);
    let sampled = call.if_expr.is_some() || call.has_in;
    match call.func.as_str() {
        "total" | "sum" | "mean" | "sd" | "min" | "max" | "count" | "std" | "pc" => {
            session.inner_sort(&by);
        }
        "group" => {
            let Ok(vars) = resolve_varlist_repeats(data, &call.args) else {
                return;
            };
            let keys = indices(data, &vars);
            let mut sample = call.mask.clone();
            if !call.flag("missing", 1) {
                let missing = rows_with_missing(data, &keys);
                sample
                    .iter_mut()
                    .zip(missing)
                    .for_each(|(on, gone)| *on &= !gone);
            }
            if sample.contains(&true) {
                session.inner_sort_of_sample(&sample, &keys);
            }
        }
        "tag" => {
            let Ok(vars) = resolve_varlist_repeats(data, &call.args) else {
                return;
            };
            let keys = indices(data, &vars);
            let missing = match call.flag("missing", 1) {
                true => vec![false; data.n_obs()],
                false => rows_with_missing(data, &keys),
            };
            // Rows with a missing value come last, also those out of the sample.
            let columns: Vec<&ColumnData> =
                keys.iter().map(|&k| data.variables()[k].data()).collect();
            let place = |row: usize| (missing[row], call.mask[row]);
            session.inner_sort_by(data.n_obs(), |a, b| {
                let by_place = match (missing[a], missing[b]) {
                    (true, true) => Ordering::Equal,
                    _ => place(a).cmp(&place(b)),
                };
                let by_key = columns.iter().map(|column| column.cmp_rows(a, b));
                by_key.fold(by_place, Ordering::then)
            });
        }
        "seq" if sampled && !by.is_empty() => {
            // First by the groups, then by the sample and the groups.
            let sample = StataVariable::new("sample", byte_column(&call.mask));
            let mut keys = keys_with(data, &by, sample);
            let (groups, sample) = (all_of(&keys), by.len());
            let threads = session.processors();
            let rows = keys.n_obs();
            if let Some(order) = session.sort_order_of(&keys, &groups[..sample], 0, rows, false) {
                keys.permute_rows_unchecked_with_threads(&order, threads);
            }
            let sample_first: Vec<usize> = std::iter::once(sample).chain(0..sample).collect();
            session.inner_sort_of(&keys, &sample_first);
        }
        "seq" if sampled => session.inner_sort_of_sample(&call.mask, &[]),
        "seq" => session.inner_sort(&by),
        "mode" if sampled => count_mode_sorts_in_sample(session, call, &by),
        "mode" => count_mode_sorts(session, call, &by),
        "median" | "pctile" if by.is_empty() => count_value_sort(session, call),
        "cut" if call.arg("group", 5).is_some() => count_value_sort(session, call),
        "rank" | "median" | "pctile" => {
            if !sampled && !by.is_empty() && !data.rows_in_order(&by, session.processors()) {
                return session.skip_sort(data.n_obs());
            }
            let negative = call.flag("field", 1);
            if by.is_empty()
                && let Some((rows, values)) = argument_in_few_rows(session, call, negative)
            {
                if !few_rows_in_order(data.n_obs(), rows, &values) {
                    session.skip_sort(data.n_obs());
                }
                return;
            }
            let Some(value) = argument(session, call, &call.mask, negative) else {
                return;
            };
            let keys = keys_with(data, &by, value);
            if call.if_expr.is_some() {
                let all = all_of(&keys);
                session.inner_sorts_in_turn(keys, &[&all[..by.len()], &all]);
            } else {
                session.inner_sort_of(&keys, &all_of(&keys));
            }
        }
        _ => {}
    }
}

fn indices(data: &StataDataset, names: &[String]) -> Vec<usize> {
    let found = names.iter().map(|name| data.variable_index(name));
    found.flatten().collect()
}

fn all_of(data: &StataDataset) -> Vec<usize> {
    (0..data.variables().len()).collect()
}

fn byte_column(flags: &[bool]) -> ColumnData {
    let cells = flags.iter().map(|&on| PackedByte::finite(on.into()));
    ColumnData::Byte(cells.collect::<Vec<_>>().into())
}

/// The variables `by` and one more key.
fn keys_with(data: &StataDataset, by: &[usize], last: StataVariable) -> StataDataset {
    let by = by.iter().map(|&k| data.variables()[k].clone());
    sort_keys(data.n_obs(), by.chain([last]))
}

/// Whether a row has a missing value in one of the variables `keys`.
fn rows_with_missing(data: &StataDataset, keys: &[usize]) -> Vec<bool> {
    let mut missing = vec![false; data.n_obs()];
    for key in keys.iter().map(|&k| data.variables()[k].data()) {
        if key.has_any_missing() {
            for (row, gone) in missing.iter_mut().enumerate() {
                *gone |= cell_is_missing_at(key, row);
            }
        }
    }
    missing
}

/// The argument of the function, missing outside `sample`, and with the other sign if `negative`.
/// `None` for texts that are computed.
fn argument(
    session: &StataSession,
    call: &EgenCall,
    sample: &[bool],
    negative: bool,
) -> Option<StataVariable> {
    let name = call.args.trim();
    let variable = session.dataset().variable(name);
    if let Some(variable) = variable.filter(|_| !negative && !sample.contains(&false)) {
        return Some(variable.clone());
    }
    if let Some(text) = variable.filter(|v| v.storage_type().is_string()) {
        let mut column = text.data().clone();
        for row in (0..sample.len()).filter(|&row| !sample[row]) {
            column.set_value(row, StataValue::Str(String::new())).ok()?;
        }
        return Some(StataVariable::new(name, column));
    }
    let drawn = call.draws.as_ref();
    let mut values = if let Some(values) = drawn.and_then(|_| call.values.borrow().clone()) {
        values
    } else {
        // The argument has been computed before; its random numbers must not be drawn again.
        let state = session.rng_state();
        let values = eval_numeric_exp(session, name, sample);
        session.set_rng_state(state);
        values.ok()?
    };
    for (value, &on) in values.iter_mut().zip(sample) {
        *value = match *value {
            _ if !on => MISSING,
            StataNum::Finite(x) if negative => StataNum::Finite(-x),
            value => value,
        };
    }
    let column = numeric_column(StataStorageType::Double, &values).ok()?;
    Some(StataVariable::new("value", column))
}

/// [`argument`] in the rows of the sample alone, if they are few and that is possible.
fn argument_in_few_rows<'a>(
    session: &StataSession,
    call: &'a EgenCall,
    negative: bool,
) -> Option<(&'a [usize], Vec<StataNum>)> {
    let rows = call.few_rows.as_deref()?;
    let mut values = numeric_exp_in_rows(session, call.args.trim(), rows)?;
    if negative {
        for value in &mut values {
            if let StataNum::Finite(x) = value {
                *x = -*x;
            }
        }
    }
    Some((rows, values))
}

/// Whether a column of `n_obs` rows is in order that has `values` in `rows` and `.` in all others.
fn few_rows_in_order(n_obs: usize, rows: &[usize], values: &[StataNum]) -> bool {
    let missing = PackedDouble::MISSING_DOT;
    // The row and the cell before.
    let mut last: Option<(usize, PackedDouble)> = None;
    for (&row, value) in rows.iter().zip(values) {
        let cell = value.to_packed_double();
        let (next, before) = last.map_or((0, cell), |(row, cell)| (row + 1, cell));
        let in_order = if row == next {
            before.cmp_stata(cell).is_le()
        } else {
            // Rows out of the sample stand between them, or before the first one.
            (last.is_none() || before.cmp_stata(missing).is_le()) && missing.cmp_stata(cell).is_le()
        };
        if !in_order {
            return false;
        }
        last = Some((row, cell));
    }
    last.is_none_or(|(row, cell)| row + 1 == n_obs || cell.cmp_stata(missing).is_le())
}

/// Percentiles sort the values of the sample.
fn count_value_sort(session: &StataSession, call: &EgenCall) {
    if let Some(whole) = call.whole.get() {
        return session.inner_value_sort(whole.numbers.iter().copied());
    }
    if let Some((_, values)) = argument_in_few_rows(session, call, false) {
        return session.inner_value_sort(values.into_iter().filter_map(StataNum::finite));
    }
    let Some(value) = argument(session, call, &call.mask, false) else {
        return;
    };
    let values = (0..call.mask.len())
        .filter(|&row| call.mask[row])
        .filter_map(|row| match value.data().get_num(row) {
            Some(StataNum::Finite(x)) => Some(x),
            _ => None,
        });
    session.inner_value_sort(values);
}

/// Rows with the same value in the same group of `mode()`, in the order after the first sort.
struct Run {
    row: usize,
    /// How often the value occurs, 0 for one that does not count.
    count: usize,
    missing: bool,
}

/// `mode()` sorts by the groups and the value, then by the groups, the count of the value and the
/// value. With `minmode` and `nummode()` it ranks the values before that and sorts by the falling
/// rank at the end; a larger number than 1 costs a sort where a group has more modes than that.
fn count_mode_sorts(session: &StataSession, call: &EgenCall, by: &[usize]) {
    let data = session.dataset();
    let rows = data.n_obs();
    let Some(value) = argument(session, call, &call.mask, false) else {
        return;
    };
    let keys = keys_with(data, by, value);
    session.inner_sort_of(&keys, &all_of(&keys));
    let with_missing = call.flag("missing", 4);
    let columns: Vec<&ColumnData> = keys.variables().iter().map(StataVariable::data).collect();
    let (value, groups) = columns.split_last().expect("the value is a key");
    let same_group = |a: usize, b: usize| groups.iter().all(|c| c.cmp_rows(a, b).is_eq());
    let by_group = |a: usize, b: usize| {
        let by_key = groups.iter().map(|column| column.cmp_rows(a, b));
        by_key.fold(Ordering::Equal, Ordering::then)
    };
    let mut runs: Vec<Run> = Vec::new();
    for row in keys
        .group_all_rows_sorted_with_threads(&all_of(&keys), session.processors())
        .iter()
    {
        let missing = cell_is_missing_at(value, row[0]);
        runs.push(Run {
            row: row[0],
            count: if missing && !with_missing {
                0
            } else {
                row.len()
            },
            missing,
        });
    }
    let sorts = |runs: &[Run], compare: &dyn Fn(&Run, &Run) -> Ordering| {
        let in_order = runs.is_sorted_by(|a, b| compare(a, b).is_le());
        if !in_order {
            session.skip_sort(rows);
        }
        !in_order
    };
    let which = call
        .arg("nummode", 1)
        .and_then(|n| n.trim().parse::<usize>().ok());
    if which != Some(1) && !call.flag("minmode", 3) {
        sorts(&runs, &|a, b| {
            by_group(a.row, b.row)
                .then(a.count.cmp(&b.count))
                .then_with(|| value.cmp_rows(a.row, b.row))
        });
        let modes = |group: &[Run]| {
            let most = group.iter().map(|run| run.count).max();
            let modes = group
                .iter()
                .filter(|run| run.count > 0 && Some(run.count) == most);
            modes.count()
        };
        let mut groups = runs.chunk_by(|a, b| same_group(a.row, b.row));
        if which.is_some_and(|which| groups.any(|group| modes(group) > which)) {
            session.skip_sort(rows);
        }
        return;
    }
    let by_value = |a: &Run, b: &Run| {
        let order = value.cmp_rows(a.row, b.row);
        order.then_with(|| by_group(a.row, b.row))
    };
    if sorts(&runs, &by_value) {
        runs.sort_by(by_value);
    }
    let falling = |a: &Run, b: &Run| match (a.missing, b.missing) {
        (false, false) => value.cmp_rows(b.row, a.row),
        (a, b) => a.cmp(&b),
    };
    sorts(&runs, &|a, b| {
        if !same_group(a.row, b.row) {
            return by_group(a.row, b.row);
        }
        let nonmissing = if with_missing {
            b.missing.cmp(&a.missing)
        } else {
            Ordering::Equal
        };
        a.count
            .cmp(&b.count)
            .then(nonmissing)
            .then_with(|| falling(a, b))
    });
}

/// The sorts of `mode()` with `if` or `in`: by the groups; by the sample, the groups and the value;
/// with `minmode` by the value; and by the count of the value in the sample.
///
/// Black-box Stata 19.5: 8 of 980 small data sets take one sort more, all with a row of the sample
/// whose value also stands outside of it.
fn count_mode_sorts_in_sample(session: &StataSession, call: &EgenCall, by: &[usize]) {
    let data = session.dataset();
    let rows = data.n_obs();
    let Some(value) = argument(session, call, &vec![true; rows], false) else {
        return;
    };
    let with_missing = call.flag("missing", 4);
    let threads = session.processors();
    let base = keys_with(data, by, value);
    let groups = by.len();
    let all: Vec<usize> = all_of(&base);
    let value = base.variables()[groups].data();
    let counts = |row: usize| call.mask[row] && (with_missing || !cell_is_missing_at(value, row));
    let mut count = vec![PackedLong::finite(0); rows];
    for members in base
        .group_all_rows_sorted_with_threads(&all, threads)
        .iter()
    {
        let number = members.iter().filter(|&&row| counts(row)).count() as i32;
        for &row in members.iter().filter(|&&row| counts(row)) {
            count[row] = PackedLong::finite(number);
        }
    }
    let mut falling = vec![PackedLong::MISSING_DOT; rows];
    let values = base.group_all_rows_sorted_with_threads(&all[groups..], threads);
    for (number, members) in values.iter().enumerate() {
        for &row in members {
            if call.mask[row] && !cell_is_missing_at(value, row) {
                falling[row] = PackedLong::finite(-(number as i32));
            }
        }
    }
    let is_empty = !(0..rows).any(counts);
    let added = [
        StataVariable::new("sample", byte_column(&call.mask)),
        StataVariable::new("count", ColumnData::Long(count.into())),
        StataVariable::new("falling", ColumnData::Long(falling.into())),
    ];
    let keys = sort_keys(rows, base.variables().iter().cloned().chain(added));
    let (value, sample, count, falling) = (groups, groups + 1, groups + 2, groups + 3);
    let by = 0..groups;
    let list = |first: &[usize], last: &[usize]| -> Vec<usize> {
        first
            .iter()
            .copied()
            .chain(by.clone())
            .chain(last.iter().copied())
            .collect()
    };
    let mut sorts = vec![list(&[], &[]), list(&[sample], &[value])];
    if !is_empty {
        if call.flag("minmode", 3) || call.arg("nummode", 1).is_some() {
            sorts.push(list(&[value, sample], &[]));
            sorts.push(list(&[sample], &[count, falling]));
        } else {
            sorts.push(list(&[sample], &[count, value]));
        }
    }
    let sorts: Vec<&[usize]> = sorts
        .iter()
        .map(Vec::as_slice)
        .filter(|s| !s.is_empty())
        .collect();
    session.inner_sorts_in_turn(keys, &sorts);
}

/// The rows of `duplicates` in the order in which its first sort leaves them: those out of the
/// sample, then the groups of equal rows.
///
/// These groups are known, and they say almost always which sorts have work: nothing is sorted
/// again to find that out.
struct SortedCopies<'a> {
    session: &'a StataSession,
    keys: Vec<usize>,
    mask: &'a [bool],
    /// The rows out of the sample, equal ones together, too.
    others: RowGroups,
    groups: &'a RowGroups,
}

/// What `duplicates` sorts before it drops rows.
pub(super) fn count_duplicates_sorts(
    session: &StataSession,
    command: &str,
    vars: &[String],
    mask: &[bool],
    groups: &RowGroups,
) {
    let data = session.dataset();
    if groups.is_empty() {
        return;
    }
    let keys = indices(data, vars);
    if command.starts_with('t') {
        return session.inner_sort_of_sample(mask, &keys);
    }
    let others: Vec<usize> = (0..mask.len()).filter(|&row| !mask[row]).collect();
    let rows = SortedCopies {
        session,
        others: match others.is_empty() {
            true => RowGroups::empty(),
            false => data.group_rows_sorted_with_threads(&keys, &others, session.processors()),
        },
        keys,
        mask,
        groups,
    };
    match command.as_bytes().first() {
        Some(b'r') => rows.count_report_sorts(),
        _ if groups.len() == groups.total_rows() => {
            // Without copies the data are sorted, also by the number of the row, and put back.
            if !rows.in_order() {
                rows.count_sorts_by_keys_and_row();
                session.skip_sort(mask.len());
            }
        }
        Some(b'd') => {
            rows.count_sorts_of_copies();
            rows.count_return_of_kept_rows();
        }
        _ => rows.count_sorts_of_copies(),
    }
}

impl SortedCopies<'_> {
    /// All groups of equal rows: those out of the sample come first.
    fn all_groups(&self) -> impl Iterator<Item = &[usize]> {
        self.others.iter().chain(self.groups)
    }

    /// Whether the first sort finds the rows in order.
    fn in_order(&self) -> bool {
        self.others.is_empty() && self.groups.is_identity()
            || (self.all_groups().flatten().enumerate()).all(|(place, &row)| place == row)
    }

    /// The first sort, of rows that are not in order, and a sort by the same variables and the
    /// number of the row: it has work where the first one left equal rows in another order.
    fn count_sorts_by_keys_and_row(&self) {
        /// So many pairs of equal rows do not all come in order by chance.
        const ENOUGH: usize = 40;
        let (session, rows) = (self.session, self.mask.len());
        let mut pairs = 0;
        let mut sizes = self.all_groups().map(<[usize]>::len);
        let many = sizes.any(|size| {
            pairs += size / 2;
            pairs >= ENOUGH
        });
        if many || pairs == 0 {
            let sorts = if many { 2 } else { 1 };
            return session.skip_sort(sorts * rows);
        }
        let data = session.dataset();
        let keys = self.keys.iter().map(|&k| data.variables()[k].clone());
        let sample = StataVariable::new("sample", byte_column(self.mask));
        let keys = sort_keys(rows, [sample].into_iter().chain(keys));
        let mut order: Vec<usize> = self.all_groups().flatten().copied().collect();
        session.place_ties(&keys, &mut order, &all_of(&keys));
        let mut start = 0;
        let as_before = self.all_groups().all(|group| {
            start += group.len();
            order[start - group.len()..start].is_sorted()
        });
        if !as_before {
            session.skip_sort(rows);
        }
    }

    /// `duplicates report` sorts by the variables, by the number of copies, and by the variables and
    /// the number of the row. The rows out of the sample come first, and also have copies.
    fn count_report_sorts(&self) {
        let sizes_rise = |groups: &RowGroups| {
            let sizes = (0..groups.len()).map(|group| groups.group_len(group));
            sizes.is_sorted()
        };
        let first_moves = !self.in_order();
        if !(sizes_rise(&self.others) && sizes_rise(self.groups)) {
            // The second sort parts groups that the third one puts in order again.
            let sorts = if first_moves { 3 } else { 2 };
            self.session.skip_sort(sorts * self.mask.len());
        } else if first_moves {
            self.count_sorts_by_keys_and_row();
        }
    }

    /// The sorts of `duplicates drop` and `list` when there are copies: by the variables, by them
    /// and the number of the row, and then all rows without a copy come first, as they were.
    fn count_sorts_of_copies(&self) {
        if !self.in_order() {
            self.count_sorts_by_keys_and_row();
        }
        let mut found_copies = false;
        let mut last = None;
        // Rows out of the sample count as rows without a copy.
        let others = self.others.iter().flatten().map(|&row| (row, false));
        let groups = (self.groups.iter()).map(|group| (group[0], group.len() > 1));
        let in_order = others.chain(groups).all(|(row, has_copies)| {
            if has_copies {
                found_copies = true;
                return true;
            }
            let rises = last.is_none_or(|last| last < row);
            last = Some(row);
            rises && !found_copies
        });
        if !in_order {
            self.session.skip_sort(self.mask.len());
        }
    }

    /// How the rows that `duplicates drop` keeps go back to their places: by swaps, until a row has
    /// no place any more. If they do not rise or fall then, they are sorted.
    fn count_return_of_kept_rows(&self) {
        let mut rows = self.others.row_order().to_vec();
        rows.extend(self.groups.iter().filter(|g| g.len() == 1).map(|g| g[0]));
        rows.sort_unstable();
        rows.extend(self.groups.iter().filter(|g| g.len() > 1).map(|g| g[0]));
        let mut place = 0;
        while place < rows.len() {
            let row = rows[place];
            if row == place {
                place += 1;
            } else if row >= rows.len() {
                break;
            } else {
                rows.swap(place, row);
            }
        }
        let run = Course::of(&rows);
        if !run.rises && !run.falls {
            self.session.skip_sort(run.count);
        }
    }
}

/// `ipolate` sorts by the groups and x, by the groups and falling x, and back.
pub(super) fn count_ipolate_sorts(
    session: &StataSession,
    mask: &[bool],
    by: &[String],
    x: &str,
    epolate: bool,
) {
    let data = session.dataset();
    let names: Vec<String> = by.iter().cloned().chain([x.to_string()]).collect();
    let has_x = |row: usize| {
        data.variable(x)
            .is_some_and(|x| !cell_is_missing_at(x.data(), row))
    };
    let kept: Vec<bool> = (0..mask.len()).map(|row| mask[row] && has_x(row)).collect();
    session.inner_sort_of_kept(&kept, &names);
    let by = indices(data, by);
    let mut keys = by.clone();
    keys.extend(data.variable_index(x));
    let same = |keys: &[usize], a: usize, b: usize| {
        let mut columns = keys.iter().map(|&k| data.variables()[k].data());
        columns.all(|column| column.cmp_rows(a, b).is_eq())
    };
    // Mostly two rows next to each other show that x varies in a group.
    let neighbours =
        |rows: usize| (1..rows).any(|row| same(&by, row - 1, row) && !same(&keys, row - 1, row));
    let x_varies = neighbours(data.n_obs()) || {
        let sorted = data.group_all_rows_sorted_with_threads(&keys, session.processors());
        // The groups differ from each other, so two of the same `by` group differ in x.
        (1..sorted.len()).any(|k| same(&by, sorted.first_row(k - 1), sorted.first_row(k)))
    };
    if x_varies {
        session.skip_sort(if epolate { 3 } else { 2 } * data.n_obs());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The numbers behind `sort` after sorts that are done for real, one after the other.
    fn after_real_sorts(session: &StataSession, mut data: StataDataset, sorts: &[Vec<usize>]) {
        for keys in sorts {
            let rows = data.n_obs();
            if let Some(order) = session.sort_order_of(&data, keys, 0, rows, false) {
                data.permute_rows_unchecked_with_threads(&order, 1);
            }
        }
    }

    #[test]
    fn duplicates_counts_the_sorts_that_have_work() {
        let mut state = 11_u64;
        let mut below = move |n: usize| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 33) as usize % n
        };
        let long = |name: &str, cells: Vec<usize>| {
            let cells = cells.into_iter().map(|x| PackedLong::finite(x as i32));
            StataVariable::new(name, ColumnData::Long(cells.collect::<Vec<_>>().into()))
        };
        let mut moved = std::collections::BTreeSet::new();
        for case in 0..3000 {
            let rows = 1 + below(if case % 4 == 0 { 300 } else { 9 });
            let levels = 1 + below(2 * rows);
            let mut a: Vec<usize> = (0..rows).map(|_| below(levels)).collect();
            if below(2) == 0 {
                a.sort_unstable();
            }
            let kept = 1 + below(4);
            let mask: Vec<bool> = (0..rows).map(|_| kept == 1 || below(kept) > 0).collect();
            let mut data = StataDataset::with_obs(rows);
            data.add_variable(long("a", a.clone())).unwrap();
            let mut session = StataSession::new(".");
            session.set_dataset(data);
            let vars = ["a".to_string()];
            let groups = duplicate_groups(session.dataset(), &vars, &mask, 1).unwrap();
            if groups.is_empty() {
                continue;
            }
            let start = session.sort_stream();

            // The sample, the variable, the number of the row, how many rows are equal, and the
            // place of a row without copies.
            let equal = |row: usize| {
                let is_equal = |&other: &usize| a[other] == a[row] && mask[other] == mask[row];
                (0..rows).filter(is_equal).count()
            };
            let place = |row: usize| match mask[row] && equal(row) > 1 {
                true => rows,
                false => row,
            };
            let keys = sort_keys(
                rows,
                [
                    long("sample", mask.iter().map(|&on| on.into()).collect()),
                    long("a", a.clone()),
                    long("row", (0..rows).collect()),
                    long("copies", (0..rows).map(equal).collect()),
                    long("place", (0..rows).map(place).collect()),
                ],
            );
            for command in ["report", "list"] {
                let sorts = match command {
                    "report" => [vec![0, 1], vec![0, 3], vec![0, 1, 2]],
                    _ if groups.len() == groups.total_rows() => {
                        [vec![0, 1], vec![0, 1, 2], vec![2]]
                    }
                    _ => [vec![0, 1], vec![0, 1, 2], vec![4]],
                };
                session.set_sort_stream(start);
                after_real_sorts(&session, keys.clone(), &sorts);
                let expected = session.sort_stream();
                session.set_sort_stream(start);
                count_duplicates_sorts(&session, command, &vars, &mask, &groups);
                let found = session.sort_stream();
                assert_eq!(found, expected, "case {case} {command}: {a:?} {mask:?}");
                let of_sorts = |sorts: usize| {
                    session.set_sort_stream(start);
                    session.skip_sort(sorts * rows);
                    session.sort_stream() == found
                };
                moved.insert((command, (0..4).find(|&sorts| of_sorts(sorts))));
            }
        }
        // Each number of sorts occurs.
        for command in ["report", "list"] {
            for sorts in 0..4 {
                assert!(moved.contains(&(command, Some(sorts))), "{command} {sorts}");
            }
        }
    }

    #[test]
    fn few_rows_are_in_order_when_the_whole_column_is() {
        use StataNum::{Finite, Missing};
        let cells = [
            Finite(1.0),
            Finite(2.0),
            Missing(StataMissing::Dot),
            Missing(StataMissing::B),
        ];
        const ROWS: usize = 4;
        // Every choice of rows, and of a value for each.
        for case in 0..5_usize.pow(ROWS as u32) {
            let choices = (0..ROWS).map(|row| case / 5_usize.pow(row as u32) % 5);
            let (rows, values): (Vec<usize>, Vec<StataNum>) = (choices.enumerate())
                .filter_map(|(row, choice)| Some((row, *cells.get(choice)?)))
                .unzip();
            let column = numeric_column_in_rows(StataStorageType::Double, ROWS, &rows, &values);
            let mut data = StataDataset::with_obs(ROWS);
            data.add_variable(StataVariable::new("x", column.unwrap()))
                .unwrap();
            let expected = data.rows_in_order(&[0], 1);
            let found = few_rows_in_order(ROWS, &rows, &values);
            assert_eq!(found, expected, "{values:?} in {rows:?}");
        }
    }

    /// Random numbers and running sums are drawn and added up in every row, but the result still
    /// belongs to the sample alone.
    #[test]
    fn an_argument_that_needs_every_row_fills_the_sample_only() {
        let mut session = StataSession::new(std::env::temp_dir());
        let setup = "set obs 60\ngen byte g = mod(_n, 3)\ngen x = _n";
        session.run_script(setup).expect("data");
        for argument in [
            "x",
            "runiform()",
            "sum(x)",
            "x + runiform()",
            "x[_n - 1] + x",
        ] {
            for function in ["mean", "total", "sd", "max", "count", "median", "rank"] {
                for by in ["", ", by(g)"] {
                    // Three rows of each group, so that there is a deviation with a lag as well.
                    let call = format!("egen new = {function}({argument}) in 4/12{by}");
                    session
                        .run_script(&call)
                        .unwrap_or_else(|e| panic!("{call}: {e:?}"));
                    let column = session.dataset().variable("new").expect("made").data();
                    let has_value = |row| column.get_num(row).is_some_and(|v| !v.is_missing());
                    let filled: Vec<usize> = (0..60).filter(|&row| has_value(row)).collect();
                    assert_eq!(filled, (3..12).collect::<Vec<_>>(), "{call}");
                    session.run_script("drop new").expect("drop");
                }
            }
        }
    }
}
