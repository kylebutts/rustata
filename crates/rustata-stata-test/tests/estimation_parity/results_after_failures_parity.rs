//! What a failed command leaves in `e()` and `r()`, against StataNow/SE 19.5. Each case writes
//! the return code and the results after every step to a dataset, which is then compared.

use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

/// Made-up data, and the program `see`: it runs a command and posts its return code, the active
/// results with their sample, the scalars in `r()` and the names of the stored results.
const START: &str = r#"
clear all
tempfile results
tempname all
postfile `all' str80 step str244 line using "`results'"
global all `all'
program define see
    args step
    if `"`2'"' != "" local step `"`2'"'
    capture `1'
    local rc = _rc
    local N = string(r(N))
    local mean = string(r(mean), "%9.5f")
    local r : r(scalars)
    local shown k_eform level
    local r : list r - shown
    local r : list sort r
    local b .
    capture local b = string(_b[x], "%9.5f")
    local n .
    capture quietly count if e(sample)
    if _rc == 0 local n = r(N)
    local e_all : e(macros)
    local e_all : list sizeof e_all
    quietly estimates dir
    post $all (`"`step'"') (`"`rc' e: `e(cmd)' `e(depvar)' `e(N)' `e(_estimates_name)' `=`e_all' > 0' b: `b' n: `n' r: `r' `N' `mean' all: `r(names)'"')
end
program define made_up
    drop _all
    quietly set obs 60
    generate double x = mod(_n * 7, 11) + 0.25
    generate double z = mod(_n * 5, 13)
    generate byte g = mod(_n, 4)
    generate byte d = mod(_n * 11, 7) < 3
    generate double y = 1 + 2 * x - z + mod(_n * 3, 7)
    generate str3 txt = "a" + string(mod(_n, 3))
end
program define fitted
    made_up
    capture estimates clear
    quietly regress y x z
    estimates store first
    quietly regress y x if g < 3
    quietly summarize z
end
"#;

const END: &str = r#"
postclose $all
use "`results'", clear
"#;

fn check(name: &'static str, steps: &str) {
    let script = format!("{START}{steps}{END}\n* @OBSERVE\n");
    let case = DiffCase::new(name, script).compare_dataset(true);
    run_case_from_env(&case, &GoldenStore::workspace_default())
        .unwrap_or_else(|err| panic!("{name}: {err}"));
}

const FILES: &str = r#"
made_up
quietly regress y x z
tempfile good
quietly estimates save "`good'", replace
tempname h
file open `h' using "made_up.txt", write replace text
file write `h' "made up" _n
file close `h'
"#;

/// A file that is missing or is no file of results, or a number that is not in the file, leaves no
/// active results. A mistake in the command line leaves them.
#[test]
fn failed_load_leaves_no_results() {
    check(
        "failed_load_leaves_no_results",
        &format!(
            r#"{FILES}
program define marked, sclass
    sreturn local mine "kept"
end
local k 0
foreach load in `""nosuch.ster""' `""nosuch""' `""nosuch/nosuch""' `""""' `""made_up.txt""' `""`good'", number(9)"' `""`good'", number(0)"' `""`good'", number(-1)"' `""nosuch", number(0)"' `""`good'", nosuch"' `""nosuch", nosuch"' `""`good'""' {{
    fitted
    local ++k
    marked
    see `"estimates use `load'"' "`k'"
    post $all ("`k' s()") ("`s(mine)'")
    see `"estimates use `load'"' "`k' again"
}}
foreach word in "est" "estimate" {{
    fitted
    see `"`word' use "nosuch.ster""'
}}
"#
        ),
    );
}

/// No command finds results of the model before, stored ones are still there, and the next load or
/// fit works, also of the same model.
#[test]
fn commands_after_a_failed_load() {
    check(
        "commands_after_a_failed_load",
        &format!(
            r#"{FILES}
foreach then in "estimates store second" "estimates replay" "estimates replay first" "predict double new" "regress" "test x" "lincom x" "nlcom _b[x]" "margins" "estat ic" "estat hettest" "estimates stats" "estimates restore first" "hausman first" "lrtest first" "ereturn display" "estimates stats first" {{
    fitted
    capture estimates use "nosuch.ster"
    mata: st_rclear()
    see `"`then'"'
    capture confirm variable new
    post $all ("new") ("`=_rc'")
}}
fitted
capture estimates use "nosuch.ster"
see `"estimates use "`good'""' "load"
see "predict double new" "load, predict"
quietly summarize new
post $all ("new") (string(r(N)) + " " + string(r(sd), "%9.5f"))

* The same model again
made_up
forvalues round = 1/3 {{
    quietly regress y x if g < 3
    predict double new`round' if e(sample), residuals
    see `"estimates use "nosuch.ster""' "round `round'"
    see "predict double no`round'" "round `round', predict"
    see "regress y x if g < 3" "round `round', fit"
    predict double new, residuals
    replace new = . if !e(sample)
    quietly count if new != new`round'
    post $all ("round `round', new") (string(r(N)))
    drop new
    quietly replace y = y + x * z in 1/20
}}
"#
        ),
    );
}

/// The same in programs, in other frames, with results on hold and around `preserve`.
#[test]
fn failed_load_in_programs_and_frames() {
    check(
        "failed_load_in_programs_and_frames",
        r#"
program define quiet
    quietly regress y x
    capture quietly estimates use "nosuch.ster"
end
program define loud, eclass
    quietly regress y x
    estimates use "nosuch.ster"
end
program define returns, rclass
    return scalar before = 3
    capture estimates use "nosuch.ster"
    return scalar after = 4
end
foreach name in quiet loud returns {
    fitted
    see "`name'"
}
fitted
frame copy default copied
frame create other
mata: st_rclear()
see `"frame other: estimates use "nosuch.ster""' "frame other"
frame copied: see "regress y x if g < 3" "frame copied, fit"
see "frame change copied" "frame copied"
see `"estimates use "nosuch.ster""' "frame copied, load"
see "frame change default" "frame default"
fitted
_estimates hold held
quietly regress y z
see `"estimates use "nosuch.ster""' "held"
see "_estimates unhold held" "unheld"
preserve
see `"estimates use "nosuch.ster""' "preserved"
restore
see "confirm number 1" "restored"
"#,
    );
}

/// Failures of the other subcommands keep the active results, and `r()` only where Stata does.
#[test]
fn other_failures_of_estimates() {
    check(
        "other_failures_of_estimates",
        &format!(
            r#"{FILES}
local k 0
foreach step in `"estimates save "`good'""' `"estimates save "`good'", nosuch"' `"estimates save "nosuch/nosuch""' "estimates store a b" "estimates restore nosuch" "estimates restore first, nosuch" "estimates drop nosuch" "estimates drop first nosuch" "estimates dir nosuch" "estimates stats nosuch" "estimates stats first, nosuch" "lrtest first nosuch" "lrtest nosuch" "lrtest first, nosuch" "hausman nosuch" "hausman first, nosuch" {{
    fitted
    local ++k
    see `"`step'"' "`k'"
}}

* A sample variable that was changed to text or back
foreach change in "drop _est_first" "drop _est_first | generate str1 _est_first = string(mod(_n, 2))" "replace _est_first = . in 3" "replace _est_first = 0 in 1/9" {{
    fitted
    tokenize `"`change'"', parse("|")
    quietly `1'
    if `"`3'"' != "" quietly `3'
    see "estimates restore first" "`change'"
    capture confirm variable _est_first
    post $all ("variable") ("`=_rc'")
}}
"#
        ),
    );
}

/// `estimates store _all` takes the place of all stored results, but only when it works.
#[test]
fn store_all_replaces_every_result() {
    check(
        "store_all_replaces_every_result",
        r#"
fitted
estimates store second
see "estimates store _all"
see "ds _est_*" "variables"
see "estimates store third"
see "estimates restore third"
see "estimates restore first"
fitted
see "estimates store _all, nocopy" "nocopy"
fitted
_estimates hold held
quietly regress y z
see "estimates store _all" "held"
see "_estimates unhold held" "unheld"
fitted
see "estimates store _all extra" "extra"
ereturn clear
see "estimates store _all" "nothing active"
"#,
    );
}

/// `hausman` needs first equations with the same name and two different results. Equations without
/// a coefficient to test do not count.
#[test]
fn hausman_refuses_what_has_nothing_in_common() {
    check(
        "hausman_refuses_what_has_nothing_in_common",
        r#"
program define compare
    quietly summarize z
    capture hausman `0'
    local rc = _rc
    local r : r(scalars)
    local r : list sort r
    post $all ("`0'") ("`rc' `r' `=string(r(chi2), "%9.4f")' `=string(r(df))' `=string(r(N))'")
end
made_up
quietly set obs 200
quietly replace x = mod(_n * 7, 11) + 0.25
quietly replace z = mod(_n * 5, 13)
generate double w = mod(_n * 17, 23) / 5
quietly replace y = 1 + 2 * x - z + 0.4 * w + mod(_n * 37, 19)
generate double y2 = 3 - x + z + mod(_n * 29, 17)
generate byte yb = mod(_n * 13, 7) + x > 7
generate byte m = mod(_n * 11, 3) + 1
quietly {
    sureg (y x z) (y2 x w)
    estimates store sy
    sureg (y2 x z w) (y x z)
    estimates store sy2
    sureg (y x z) (y2 x z) (w x)
    estimates store sy3
    sureg (a: y x z) (b: y2 x z)
    estimates store sa
    sureg (b: y x z) (a: y2 x z w)
    estimates store sb
    regress y x z
    estimates store ols
    regress y x
    estimates store short
    logit yb x z
    estimates store lo
    heckman y x z, select(yb = x z w) twostep
    estimates store heck
    mlogit m x z, base(1)
    estimates store m1
    mlogit m x z w, base(1)
    estimates store m1w
    mlogit m x z, base(2)
    estimates store m2
    mlogit m x z, base(3)
    estimates store m3
    mlogit m x z w, base(3)
    estimates store m3w
    mlogit m x z if m != 3, base(1)
    estimates store m12
    xtset m
    xtreg y x, fe
    estimates store fe
    xtreg y x, re
    estimates store re
}
foreach pair in "sy sy2" "sy2 sy" "sy sa" "sa sb" "sy lo" "lo sy" "ols sy" "sy ols" "heck sy" "ols lo" "ols short" "short ols" "fe re" "m1 m1w" "m1w m1" "m12 m1" "m1 m12" "m2 m1" "m1 m2" "ols fe" {
    foreach option in "" ", alleqs" ", constant" ", force" {
        compare `pair'`option'
    }
}
foreach skip in "sy sy2, skipeqs(y2)" "m12 m1, skipeqs(1 2)" "sy sy3, skipeqs(y y2)" "sy sy3, skipeqs(y y2) alleqs" "sy sy2, skipeqs(nosuch)" "sa sb, skipeqs(a)" "m1 m1w, skipeqs(2)" "m1 m2, skipeqs(3)" "ols short, skipeqs(y)" {
    compare `skip'
}
foreach call in "sy sy2, equations(1:1)" "sy sy2, equations(1:2)" "sy sy2, equations(1:1, 2:2)" "ols short, equations(1:1)" "m12 m1, equations(1:1, 2:2)" "m1 m12, equations(1:1, 2:2)" "m3 m3w, equations(1:1, 2:2)" "m3 m3w, equations(1:1, 3:3)" "m3 m3w, equations(3:3, 2:2)" {
    compare `call'
}
foreach same in "ols ols" "ols ." ". ols" ". ." "ols" "." {
    estimates restore ols
    compare `same'
}
quietly regress y x
foreach other in "ols" "ols ." "short ." ". ols" "." {
    compare `other'
}
"#,
    );
}

/// `biasadj()` needs a treatment variable with the values 0 and 1.
#[test]
fn nnmatch_bias_adjustment_of_other_levels() {
    check(
        "nnmatch_bias_adjustment_of_other_levels",
        r#"
made_up
quietly replace x = x + _n / 1000
generate byte t = mod(_n, 3) == 0
generate byte t12 = t + 1
generate byte t02 = 2 * t
generate byte t3 = mod(_n, 3)
foreach treat in t t12 t02 t3 {
    foreach option in "" "biasadj(x)" "biasadj(x z) atet" "biasadj(x) control(1)" "biasadj(x) control(7)" {
        quietly regress y x
        capture teffects nnmatch (y x z) (`treat'), `option'
        local rc = _rc
        local b .
        if `rc' == 0 local b = string(el(e(b), 1, 1), "%9.5f")
        post $all ("`treat' `option'") ("`rc' `e(cmd)' `b'")
    }
}
"#,
    );
}

/// `ci` leaves the results of its own call only, and with `by ..., total` those of all rows.
#[test]
fn ci_leaves_no_older_results() {
    check(
        "ci_leaves_no_older_results",
        r#"
program define interval
    quietly summarize z
    capture `0'
    local rc = _rc
    local r : r(scalars)
    local r : list sort r
    foreach name in N mean proportion Var lb ub level {
        local r "`r' `=string(r(`name'), "%9.5g")'"
    }
    post $all (`"`0'"') ("`rc' `r(citype)' `r'")
end
made_up
generate byte count = mod(_n, 5)
generate double time = 1 + mod(_n, 3)
generate byte gm = g if g != 3
sort g x z y
foreach command in "ci" "ci nosuch" "ci means nosuch" "ci means x, nosuch" "ci means x, level(5)" "ci means x if nosuch" "ci means x, total" "ci proportions x" "ci proportions d, total" "ci variances x, total" "ci means count, poisson total" "ci means txt" "ci proportions txt" "ci variances txt" "ci variances txt, sd" "ci variances txt x" "ci means x txt" {
    interval `command'
}
foreach command in "means x" "means x if _n <= 3" "means x [fw=_n]" "means txt" "proportions d" "variances x" "variances x, sd" "means count, poisson" "means count, exposure(time)" "means x z, level(90)" {
    local comma = cond(strpos("`command'", ","), "", ",")
    if !strpos("`command'", "_n") interval by g: ci `command'
    interval by g: ci `command'`comma' total
    interval bysort gm: ci `command'`comma' total
    sort g x z y
}
interval by g: ci means x, total total
interval by g: ci means x, total nosuch

* `r()` in `if` and in weights, which every group changes
generate byte one = 1
foreach command in "means x if y > r(mean)" "means x if y > r(sd)" "means x z if x > r(mean) / 2" "means count if x < r(mean), poisson" "means x [aw=x + r(mean)]" {
    local comma = cond(strpos("`command'", ","), "", ",")
    foreach groups in one g {
        sort `groups' x z y
        interval by `groups': ci `command'`comma' total
    }
}

* A row that stops `ci` in one group and in the total, with and without `rc0`
sort g x z y
foreach at in 1 20 60 {
    quietly generate double w`at' = cond(_n == `at', -1, 1)
    foreach command in "means x [fw=w`at']" "proportions d [fw=w`at']" "means count, exposure(w`at')" {
        local comma = cond(strpos("`command'", ","), "", ",")
        quietly summarize z
        capture by g, rc0: ci `command'`comma' total
        post $all ("by g, rc0: ci `command' total") ("`=_rc'")
        interval by g: ci `command'`comma' total
    }
}
"#,
    );
}
