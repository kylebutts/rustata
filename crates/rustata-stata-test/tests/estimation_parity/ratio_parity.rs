//! `ratio` and `svy: ratio`: every stored result, the names, the return codes and the printed
//! tables.

use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

/// `results <command>` runs a command and prints its return code and everything it stores, with nine
/// digits. Variances are a million times larger there, and what is rounding error is zero.
const START: &str = r#"
clear all
set linesize 255
program results
    global columns
    ereturn clear
    return clear
    capture `0'
    local rc = _rc
    display _newline `". `0'"' _newline "rc `rc'"
    if `rc' exit
    tempname T M
    matrix `T' = r(table)
    local line "level `r(level)'"
    foreach name in N N_over N_strata N_strata_omit N_psu N_pop N_sub N_subpop N_subpsu N_clust df_r rank k_eq k_eform version singleton census stages {
        if "`e(`name')'" != "" local line "`line' `name' `=string(e(`name'), "%10.0g")'"
    }
    display "`line'"
    foreach name in cmd depvar vce vcetype title wtype wexp clustvar cluster over over_nolabel over_namelist OVER_NAMELIST over_labels namelist varlist marg_dims estat_cmd predict marginsnotok properties prefix cmdname command cmdline strata1 su1 fpc1 singleunit subpop {
        if `"`e(`name')'"' != "" display `"`name': `e(`name')'"'
    }
    local matrices : e(matrices)
    local matrices : list sort matrices
    global columns : colfullnames e(b)
    display "$columns"
    foreach name in `matrices' {
        matrix `M' = e(`name')
        printmatrix `name' `M'
    }
    printmatrix table `T'
    tempvar used
    quietly generate byte `used' = e(sample)
    quietly count if `used'
    local count = r(N)
    quietly summarize id if `used'
    display "sample `count' " r(sum)
end
program printmatrix
    args name matrix
    local rows : rowfullnames `matrix'
    local columns : colfullnames `matrix'
    local is_variance = substr("`name'", 1, 1) == "V"
    foreach names in rows columns {
        if "``names''" == "$columns" local `names' "*"
    }
    display "`name' [`rows'] [`columns']"
    forvalues i = 1/`=rowsof(`matrix')' {
        local line
        forvalues j = 1/`=cond(`is_variance', `i', colsof(`matrix'))' {
            local value = `matrix'[`i', `j'] * cond(`is_variance', 1e6, 1)
            if abs(`value') < 1e-12 & !inlist("`name'`i'", "table4") local value 0
            local line "`line' `=string(`value', "%10.0g")'"
        }
        display "`line'"
    }
end
set obs 80
generate id = _n
generate psu = ceil(_n / 8)
generate st = 1 + mod(psu, 2)
generate w = 1 + mod(_n, 4)
generate g = mod(_n, 3)
generate h = 1 + mod(floor(_n / 5), 2)
generate double x = 5 + mod(_n * 7, 41) / 20
generate double y = 2 + .6 * x + mod(_n * 5, 13) / 7
generate double z = 3 + mod(_n * 11, 17) / 9
generate s = "a" + string(g)
generate zero = 0
generate double sign = cond(mod(_n, 2), 1, -1)
generate double xg = x * (g != 1)
generate double ym = cond(id == 7, ., y)
generate double zm = cond(id == 20, .a, z)
generate w0 = w * (mod(id, 7) != 0)
generate two = 2
generate fpc = 25 + 5 * st
generate lone = cond(id <= 8, 9, st)
generate few = cond(id == 1, 1, cond(id <= 3, 2, 3))
generate double xf = x * (id > 1)
generate labeled = g
label define groups 0 "zero" 1 "one" 2 "two words"
label values labeled groups
"#;

fn run(case: &DiffCase) {
    run_case_from_env(case, &GoldenStore::workspace_default())
        .unwrap_or_else(|e| panic!("parity failed for {}: {e:?}", case.case_id));
}

/// Compares what the `commands` print.
fn printed(case_id: &str, commands: &str) {
    let script = format!("quietly {{\n{START}}}\n{commands}\n* @OBSERVE\n");
    run(&DiffCase::new(case_id, script).compare_stdout(true));
}

/// Compares all results of the `commands`, which stand in lines or behind a `;`. What starts with `>`
/// runs by itself.
fn results(case_id: &str, commands: &str) {
    let lines = commands.split(['\n', ';']).map(str::trim).map(|line| {
        let own = line.strip_prefix("> ").map(str::to_string);
        own.unwrap_or_else(|| format!("results {line}"))
    });
    printed(case_id, &lines.collect::<Vec<_>>().join("\n"));
}

#[test]
fn ratio_lists_and_samples() {
    results(
        "ratio_lists_and_samples",
        "ratio y/x; ratio y / x if g == 1 in 1/60; ratio y x; ratio own: y/x
        ratio (r1: y/x) (r2:x/y) (z/x); ratio (y/x)(y/x), nolegend noheader; ratio(y/x)
        ratio (ym/x) (zm/x), over(g); ratio y/x if id == 1; ratio y/x if id <= 2, level(90)
        ratio y*/x in 1/3; ratio z-zero; ratio x/x; ratio zero/x; ratio (y/x) (y/zero)
        ratio sign/x, over(g); ratio y/sign, over(g); ratio (y/x) (xg/y) (y/xg), over(g)",
    );
}

#[test]
fn ratio_groups() {
    results(
        "ratio_groups",
        "ratio y/x, over(g); ratio (a: y/x) (b: z/x), over(h) level(80)
        ratio (y/x) (y/zero) if !(g == 1 & h == 2), over(g h); ratio y/x if g == 1, over(g)
        ratio y/x, over(labeled, nolabel) vce(cluster psu)
        version 15: ratio (y/x) (a: z/x), over(labeled); version 15: ratio y/x, over(g h)
        version 15: ratio y/x if g == 1, over(g); version 15: ratio y/x",
    );
}

#[test]
fn ratio_weights_and_clusters() {
    results(
        "ratio_weights_and_clusters",
        "ratio y/x [pw=w]; ratio (y/x) (z/x) [pw=w], over(h) vce(linearized)
        ratio y/x [fw=w], over(h); ratio y/x [iw=w/2]; ratio (ym/x) [fw=w0], over(h)
        ratio y/x [fw=g], over(g); ratio y/x [pw=g], over(g)
        ratio y/x [iw=w/3], over(g h); ratio (y/x) (x/x), over(few)
        ratio y/x [iw=w/20], over(few); ratio y/x [pw=w], over(few); ratio y/x [pw=w0]
        ratio (y/x) (z/x), vce(cluster psu); ratio y/x [pw=w], cluster(psu) over(h)
        ratio y/x [fw=w], vce(cluster s); ratio y/x, vce(cluster zero)
        ratio y/zero, vce(cluster psu); ratio (y/x) (y/sign) [pw=two]
        ratio (y/x) (y/zero), vce(cluster zero); ratio (y/x) (y/zero) [fw=two] in 1
        ratio (y/x) (y/sign) in 1/2; ratio (y/x) (y/xf), over(few)
        ratio y/sign, vce(cluster id); ratio (y/x) (y/zero) [fw=w]; ratio y/sign [fw=two]
        ratio (y/x) (y/zero) [iw=g], over(g); ratio y/zero [fw=g], over(g) vce(cluster psu)",
    );
}

#[test]
fn ratio_return_codes() {
    results(
        "ratio_return_codes",
        "ratio; ratio y; ratio y/; ratio y/x/z; ratio y/x z/x; ratio y/x z; ratio (y/x
        ratio (y/x) z; ratio (); ratio (1a: y/x); ratio (a b: y/x); ratio c.y/x; ratio y/2
        ratio (y+1)/x; ratio nosuch/x; ratio s/x; ratio y/x, over(s); ratio y/x, over(y)
        ratio y/x, over(g) over(h); ratio y/x, over(g, nosuch); ratio y/x, over(g, nol)
        ratio [pw=w] y/x; ratio y/x); ratio, over(g); ratio y/x [aw=w]; ratio y/x [fw=w/2]
        ratio y/x [pw=w-2]; ratio y/x if id < 0; ratio y/x, vce(robust)
        ratio y/x, vce(analytic); ratio y/x, vce(cluster nosuch); ratio y/x, nosuch
        ratio y/x, vce(linearized psu); ratio y/x, nolegend nole; ratio y/x, level(80) level(90)
        ratio y/x, vce(cluster psu) vce(linearized); ratio y/x, nole(1); ratio (_b: y/x)
        ratio ((a: y/x)); ratio ((y/x)); ratio (a: (y/x)); ratio (_cons: y/x); ratio, cluster()
        ratio y/x, level(9); by g, sort: ratio y/x; svy: ratio y/x
        > quietly svyset psu [pw=w], strata(st); svy: ratio y/x [pw=w]
        svy: ratio y/x, vce(cluster psu); svy: ratio y/x if id < 0; svy: ratio s/x
        svy: ratio y/x, over(s); svy: ratio y/x, over(g) over(h)
        svy, subpop(if id < 0): ratio y/x; svy, level(80): ratio y/x, level(90)
        > quietly ratio y/x; > capture svy: ratio; > display _rc
        > quietly jackknife: ratio y/x; > capture svy: ratio; > display _rc
        > quietly svy: ratio y/x; > capture svy, subpop(g): ratio; > display _rc
        > capture svy, dof(5): ratio; > display _rc",
    );
}

#[test]
fn ratio_in_surveys() {
    results(
        "ratio_in_surveys",
        "> quietly svyset psu [pw=w], strata(st); svy: ratio y/x
        svy: ratio (r1: y/x) (r2: x/y); svy: ratio (ym/x) (zm/x)
        svy: ratio (y/x) (y/xg) (xg/y), over(g); svy: ratio y/zero
        svy: ratio y/x if !(g == 1 & h == 2), over(g h)
        svy, subpop(if g == 1): ratio y/x; svy, subpop(g): ratio y/x, over(h) level(90)
        svy, dof(5): ratio y/x; version 15: svy: ratio (a: z/x), over(labeled)
        > quietly svyset psu [pw=w0], strata(st); svy: ratio ym/x, over(g)
        > quietly svyset psu [pw=g], strata(st); svy: ratio y/zero, over(g)
        svy, eform: ratio y/x",
    );
}

#[test]
fn ratio_in_survey_designs() {
    results(
        "ratio_in_survey_designs",
        "> quietly svyset psu [pw=w], strata(st) fpc(fpc); svy: ratio (y/x) (z/x), over(h)
        svy: ratio y/xg, over(g); svy: ratio y/xf, over(few)
        > quietly svyset psu [pw=w], strata(lone); svy: ratio (y/x) (y/zero)
        > quietly svyset psu [pw=w], strata(lone) singleunit(centered); svy: ratio y/x
        > quietly svyset psu [pw=w], strata(lone) singleunit(scaled); svy: ratio y/x
        > quietly svyset psu [pw=w], strata(lone) singleunit(certainty); svy: ratio y/x
        > quietly svyset _n [pw=w], strata(st); svy: ratio (y/x) (z/x); > quietly svyset _n
        svy: ratio (y/x) (z/x); > quietly svyset zero [pw=w]; svy: ratio y/x",
    );
}

#[test]
fn ratio_postestimation() {
    printed(
        "ratio_postestimation",
        "quietly ratio (r1: y/x) (r2: z/x), vce(cluster psu)
        quietly test r1 = r2
        display %10.0g r(F) %10.0g r(p) %10.0g r(df_r)
        quietly lincom r1 - r2
        display %10.0g r(estimate) %10.0g r(se)
        quietly nlcom _b[r1] / _b[r2]
        display %10.0g 1e6 * el(r(V), 1, 1)
        estimates store kept
        quietly ratio y/x
        quietly ratio, level(90)
        matrix T = r(table)
        printmatrix table T
        quietly estimates restore kept
        display %10.0g _b[r1] %10.0g _se[r2]
        quietly svyset psu [pw=w], strata(st)
        quietly svy: ratio (r1: y/x), over(g)
        display %10.0g _b[c.r1@1.g] %10.0g _se[c.r1@2.g]
        quietly test c.r1@1.g = c.r1@2.g
        display %10.0g r(F)
        quietly lincom c.r1@1.g - c.r1@2.g
        display %10.0g r(estimate) %10.0g r(se)
        quietly svy: ratio
        quietly ratio, level(80)
        matrix T = r(table)
        printmatrix table T
        quietly jackknife: ratio y/x
        display %10.0g 1e6 * el(e(V), 1, 1)
        quietly bootstrap, reps(20) seed(3): ratio y/x
        display %10.0g 1e6 * el(e(V), 1, 1)
        generate double constant = 3 * x
        quietly mi set wide
        quietly mi register imputed ym
        quietly mi set M = 2
        quietly replace _1_ym = 4 if id == 7
        quietly replace _2_ym = 6 if id == 7
        quietly mi estimate: ratio (ym/x) (constant/x)
        foreach name in b_mi df_mi fmi_mi {
            display \"`name'\" %10.0g el(e(`name'), 1, 1) %10.0g el(e(`name'), 1, 2)
        }",
    );
}

#[test]
fn ratio_printed_tables() {
    printed(
        "ratio_printed_tables",
        "set linesize 80
        ratio y/x
        ratio (r1: y/x) (long_name_of_a_ratio: z/x), over(labeled) level(90)
        ratio (y/x) (y/zero) (zero/x)
        version 15: ratio (y/x) (zero/x)
        ratio y/x [pw=w], vce(cluster psu) over(g h)
        ratio y/x [fw=g], over(g)
        ratio y/x [iw=w/3], noheader
        ratio y/x [iw=w/3], nolegend
        ratio y/x, notable
        ratio (y/x) (x/x) (z/x), over(h) coeflegend
        ratio (y/x) (xg/y) if !(g == 2 & h == 2), over(g h)
        ratio, level(80)
        ratio, nolegend noheader
        ratio, coeflegend
        ratio y/x in 1
        ratio y/x, vce(cluster psu) noheader
        ratio y/x, vce(cluster zero)
        ratio y/sign, over(g)
        quietly svyset psu [pw=w], strata(st)
        svy: ratio y/x
        svy, subpop(if g == 1): ratio (y/x) (z/x), over(h)
        svy, noheader: ratio y/xg, over(g)
        svy: ratio
        svy, nolegend: ratio y/x
        generate double heavy = 1234.567 * w
        quietly svyset psu [pw=heavy], strata(st) fpc(fpc)
        quietly expand 19
        ratio y/x
        svy: ratio (y/x) (zero/x)
        quietly svyset _n
        svy, notable: ratio y/x",
    );
}
