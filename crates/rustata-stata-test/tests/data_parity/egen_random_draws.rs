//! `egen` with random numbers in its argument and in `if`.
//!
//! Stata sorts the data by the groups before it draws, and most functions read the argument and the
//! condition several times, with new random numbers each time. The goldens hold a sum over all rows
//! of each new variable, in which every row has a weight of its own, and the next random number
//! after each call, which shows how many were used.

use std::fmt::Write as _;

use crate::data_glue_fn_parity::{data_case, run};

/// 26 rows: groups `g`, `s` and `g h` that are not in order, groups of one row, missing groups.
const DATA: &str = "clear
quietly set obs 26
gen byte id = _n
gen byte g = mod(_n * 7, 5)
replace g = 9 in 11
replace g = . if inlist(_n, 4, 20)
gen byte h = mod(_n, 3) == 1
gen str2 s = char(65 + mod(_n * 5, 7))
gen byte y = mod(_n * 13, 17)
replace y = . if mod(_n, 6) == 2
gen byte k = mod(_n * 3, 5) < 3
";

/// Runs `calls`, such as `total(y) if k, by(g)`, each from a seed of its own, on the data after
/// `order`, and compares the rows of the new variable, the next random number and the order of the
/// rows afterwards.
#[track_caller]
fn compare(case_id: &str, order: &str, calls: &[&str]) {
    let mut script = format!("{DATA}{order}\n");
    for (i, call) in calls.iter().enumerate() {
        let (prefix, call) = call
            .split_once(": ")
            .map_or(("", *call), |(by, call)| (by, call));
        let colon = if prefix.is_empty() { "" } else { ": " };
        let storage = if i % 5 == 4 { "float" } else { "double" };
        let _ = write!(
            script,
            "set seed {seed}\nset sortseed 77\n\
             {prefix}{colon}egen {storage} t = {call}\nscalar next{i} = runiform()\n\
             generate double w = sum(cond(missing(t), -id^2, t * sqrt(id)))\n\
             scalar rows{i} = w[_N]\ndrop t w\n",
            seed = 500 + i
        );
    }
    script.push_str("keep id\n* @OBSERVE\n");
    run(&data_case(case_id, 2 * calls.len(), &script));
}

/// An argument that is missing in a random third of the rows.
const ARGUMENT: [&str; 2] = ["rnormal()", "runiform() / (runiform() > .3)"];

#[test]
fn a_drawn_argument_follows_the_sorted_groups() {
    let mut calls = Vec::new();
    for function in ["total", "count", "mean", "sd", "min", "max", "std", "pc"] {
        calls.push(format!("{function}({}), by(g)", ARGUMENT[0]));
        calls.push(format!("{function}({}) if k, by(g)", ARGUMENT[1]));
    }
    calls.extend(
        [
            "mean(runiform()) in 4/21, by(g)",
            "max(runiform()) if k in 4/21, by(s)",
            "total(runiformint(1, 6)), by(g h)",
            "total(y / (runiform() > .7)), by(s) missing",
            "min(runiform() / (runiform() > .8)) if k, by(s) missing",
            "std(runiform()), by(h) mean(5) std(2)",
            "pc(runiform()) if k, by(h) prop",
            "total(runiform() * (_n == 1)), by(g)",
            "mean(sum(runiform())), by(h)",
        ]
        .map(String::from),
    );
    let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
    compare("egen_drawn_argument_by_groups", "", &calls);
}

#[test]
fn a_drawn_condition_is_read_again_for_each_part_of_a_statistic() {
    let mut calls = Vec::new();
    for function in ["total", "count", "mean", "sd", "min", "max", "std", "pc"] {
        calls.push(format!("{function}(y) if runiform() > .3, by(g)"));
        calls.push(format!(
            "{function}({}) if runiform() > .2, by(h)",
            ARGUMENT[1]
        ));
        calls.push(format!("{function}(runiform()) if runiform() > .4"));
    }
    let calls: Vec<&str> = calls.iter().map(String::as_str).collect();
    compare("egen_drawn_condition", "", &calls);
}

#[test]
fn a_drawn_condition_with_in_options_and_ranks() {
    let calls = [
        "total(y) if runiform() > .3 in 3/22, by(g)",
        "sd(runiform()) if runiform() > .3 in 3/22, by(h)",
        "mean(y) if runiform() > .5 in 3/22",
        "total(y) if runiform() > .5, by(s) missing",
        "max(runiform()) if runiform() > .5, by(s) missing",
        "median(runiform()), by(g)",
        "median(runiform()) if k, by(g)",
        "median(runiform()) if k in 3/22, by(g)",
        "pctile(y) if runiform() > .3, by(g) p(30)",
        "rank(runiform()) if runiform() > .2, by(g)",
        "rank(y) if runiform() > .2, by(h) field",
        "rank(_n + 9 * runiform()) if k, by(g) unique",
        "mode(y) if runiform() > .2, by(h) minmode",
        "seq() if runiform() > .3",
        "count(y) if runiform() > .9 in 3/7",
        "total(y) if runiform() > .9 in 3/7",
        "total(runiform()) if runiform() > 2, missing",
        "total(y / 0) if runiform() > .5, missing",
        "median(sum(y)) if runiform() > .2, by(g)",
        "rank(_n * y) if runiform() > .2, by(h)",
        "total(y) if runiform() > _n / 5, by(g)",
    ];
    compare("egen_drawn_condition_in_and_ranks", "", &calls);
}

#[test]
fn sorted_data_are_drawn_from_row_by_row() {
    let calls = [
        "by g: mean(runiform())",
        "by g: sd(runiform()) if runiform() > .2",
        "by g: max(rnormal()) if k",
        "by g: count(y) if runiform() > .2",
        "by g: median(y) if runiform() > .2",
        "by g: total(y * (_n == 1)) if runiform() > _n / 9",
        "mean(rnormal()), by(g)",
        "total(rnormal()), by(h)",
    ];
    compare("egen_drawn_from_sorted_groups", "sort g id", &calls);
}

#[test]
fn running_sums_make_a_formula_too_long() {
    let calls = [
        "sd(sum(runiform())), by(g)",
        "std(y) if sum(runiform()) > 1, by(g)",
        "sd(sum(runiform()))",
        "mean(sum(runiform())), by(g)",
        "mean(sum(y)) if sum(runiform()) > 1, by(g)",
        "sd(sum(runiform())) if sum(k) > 1, by(g)",
        "total(sum(runiform())) if sum(runiform()) > 1, by(g)",
        "total(sum(y)) if sum(runiform()) > 1, by(g) missing",
        "total(sum(y) - sum(k)) if runiform() > .3 in 2/20, by(g) missing",
        "count(sum(y) + sum(k) + sum(id) + sum(h)) if runiform() > .3, by(g)",
        "count(sum(y) + sum(k) + sum(id) + sum(h)) if sum(runiform()) > 1, by(g)",
        "min(s) if runiform() > 2, by(g)",
    ];
    let mut script = DATA.to_string();
    for (i, call) in calls.iter().enumerate() {
        let _ = write!(
            script,
            "set seed 5\nset sortseed 77\ncapture egen double t{i} = {call}\n\
             scalar code{i} = _rc\nscalar next{i} = runiform()\n"
        );
    }
    script.push_str("keep id t*\n* @OBSERVE\n");
    run(&data_case(
        "egen_drawn_running_sum",
        2 * calls.len(),
        &script,
    ));
}

/// Stata runs these, but it is not known which row gets which number, or how often it draws.
#[test]
fn unknown_orders_of_random_numbers_are_refused() {
    for (call, rc) in [
        ("egen t = seq() if runiform() > .3, by(g)", 199),
        (
            "version 16: egen t = mean(y) if runiform() > .3, by(g)",
            199,
        ),
        (
            "version 16: egen t = mean(runiform()) if runiform() > .3 in 2/20, by(g)",
            199,
        ),
        (
            "version 16: egen t = mean(y) if runiform() > .3 in 2/20, by(g)",
            0,
        ),
        ("version 17: egen t = mean(y) if runiform() > .3, by(g)", 0),
        ("version 16: egen t = mean(y) if runiform() > .3", 0),
        ("egen t = rowtotal(y k) if runiform() > .3", 199),
        ("egen t = concat(y k) if runiform() > .3", 199),
    ] {
        let mut session = rustata_kernel::StataSession::new(".");
        let script = format!("{DATA}set seed 5\ncapture {call}\nscalar code = _rc\n");
        session.run_script(&script).expect("the script runs");
        session
            .eval(&format!("assert code == {rc}"))
            .unwrap_or_else(|e| panic!("`{call}`: {e}"));
    }
}
