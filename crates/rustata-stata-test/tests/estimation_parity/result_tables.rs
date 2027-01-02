//! The tables that tests, intervals and postestimation commands print, against StataNow 19.5.
//!
//! Every case runs its commands in one program, so that the recorded text is only what they print.

use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

/// Sixty people with labeled, string, missing, wide and very small variables.
const PEOPLE: &str = r#"
clear all
set obs 60
gen id = ceil(_n / 6)
gen byte t = mod(_n - 1, 6) + 1
gen double x = mod(_n * 37, 61) / 10 - 3
gen double z = mod(_n * 23, 59) / 7 - 4
gen double y = 1 + x + z / 2 + mod(_n * 41, 53) / 9 - 3
gen byte sex = mod(_n, 2)
gen byte arm = mod(_n, 3)
gen byte group = mod(_n, 4)
gen byte died = mod(_n * 7, 11) > 3
gen double days = 1 + mod(_n * 29, 31) / 3
gen double cost = 5000 + 2000 * y
gen double tiny = y / 100000
gen a_really_long_variable_name = y * 3
gen partly = y if _n > 9
gen str12 city = cond(sex, "north", "a long south")
gen byte cases = mod(_n, 5) + 1
gen double w1 = mod(_n * 19, 47) / 8
gen double w2 = mod(_n * 31, 43) / 6
gen double cause = x / 2 + w1 - w2 / 3 + mod(_n * 13, 17) / 5
label variable y "Outcome of the test"
label define sexes 0 "a rather long label of men" 1 "women"
label values sex sexes
label define arms 0 "none" 1 "low dose" 2 "high dose"
label values arm arms
"#;

/// Both engines must print the same for `calls`, which run after `setup`.
#[track_caller]
fn printed(id: &str, calls: &str) {
    let show = format!("{PEOPLE}\nprogram show\nset linesize 80\n{calls}\nend\n");
    let case = DiffCase::new(
        format!("result_tables_{id}"),
        "run show.do\nshow\n* @OBSERVE\n",
    )
    .with_input_file("show.do", show.into_bytes())
    .compare_stdout(true);
    run_case_from_env(&case, &GoldenStore::workspace_default())
        .unwrap_or_else(|err| panic!("{id}: Stata and Rustata must print the same: {err}"));
}

#[test]
fn t_tests() {
    let calls = r#"
ttest y == 0
ttest cost == 6000, level(90)
ttest y == x
ttest a_really_long_variable_name == y, level(99)
ttest y, by(sex)
ttest y, by(city) unequal
ttest partly, by(sex) unequal welch
ttest tiny, by(sex)
ttest y == x, unpaired
ttest y == x, unpaired unequal welch
ttest y in 1/7 if group < 2, by(group)
ttesti 24 62.6 15.8 75
ttesti 20 20 5 32 15 4
ttesti 20 20 5 32 15 4, unequal level(90)
ttesti 200000 1234.5 50.123 1230
di r(N_1) " " %12.0g r(p) " " %12.0g r(t) " " %12.0g r(se)
"#;
    printed("t_tests", calls);
}

#[test]
fn pairwise_correlations() {
    let calls = r#"
pwcorr y x z
pwcorr y x z partly, sig
pwcorr y x partly, obs sig star(.05)
pwcorr y x z a_really_long_variable_name cost tiny partly days, obs
pwcorr y x z w1, sig bonferroni
pwcorr y x z w1, sidak star(5)
pwcorr y x z w1 w2, print(.1)
pwcorr y x z, print(-1) star(-1)
capture pwcorr y x z, sig bonferroni sidak
di _rc
pwcorr y x z partly, listwise obs
di r(N) " " %12.0g r(rho)
"#;
    printed("pairwise_correlations", calls);
}

#[test]
fn immediate_intervals() {
    let calls = r#"
cii means 100 5 2
cii means 100 5 2, level(90)
cii means 40 12, poisson
cii proportions 100 40
cii proportions 100 0
cii proportions 100 40, wald
cii proportions 100 40, wilson
cii proportions 100 40, agresti
cii proportions 100 40, jeffreys
cii variances 100 4
cii variances 100 4, sd
di r(N) " " %12.0g r(lb) " " %12.0g r(ub)
"#;
    printed("immediate_intervals", calls);
}

#[test]
fn rank_tests_and_centiles() {
    let calls = r#"
signrank cases = group
signrank y = 1
signrank partly = w1 in 1/20
ksmirnov y, by(sex)
ksmirnov y, by(city) exact
ksmirnov y = normal((y - 1) / 3)
centile y
centile y x a_really_long_variable_name, centile(10 25(25)75)
centile y, normal
centile y partly, meansd level(90)
centile cost, cci centile(5 95)
di r(n_cent) " " %12.0g r(c_1) " " %12.0g r(lb_1)
"#;
    printed("rank_tests_and_centiles", calls);
}

#[test]
fn one_way_analysis() {
    let calls = r#"
oneway y group
oneway y sex, tabulate
oneway y arm, tabulate bonferroni
oneway y arm, scheffe sidak
oneway partly group, tabulate missing
oneway cost city, tabulate nofreq
oneway y arm, noanova tabulate nolabel
oneway y arm, means
oneway tiny group, tabulate
gen str15 town = cond(_n <= 5, "", cond(arm == 0, "alpha", cond(arm == 1, "beta", "gamma")))
oneway y town, tabulate missing bonferroni
di r(N) " " %12.0g r(F) " " %12.0g r(mss) " " %12.0g r(chi2bart)
"#;
    printed("one_way_analysis", calls);
}

#[test]
fn survivor_tests() {
    let calls = r#"
quietly stset days, failure(died)
sts test sex
sts test arm
sts test city, wilcoxon
sts test arm, tware
sts test arm, peto
sts test arm, fh(1 0)
sts test arm, cox
sts test arm if arm == 1, cox
sts test sex, strata(arm)
sts test sex group
di r(df) " " %12.0g r(chi2)
"#;
    printed("survivor_tests", calls);
}

/// The table of the Cox test counts the rows of its model, without looking at the condition again,
/// which may read `r()` or draw random numbers.
#[test]
fn survivor_tests_of_a_cox_model() {
    let calls = r#"
quietly stset days, failure(died)
quietly summarize x
sts test arm if x < r(mean), cox
quietly summarize x
sts test arm if x > r(mean), cox
set seed 4242
sts test arm if runiform() < .85, cox
di %12.0g runiform()
set seed 4242
quietly sts test arm if runiform() < .85, cox
di %12.0g runiform() " " %12.0g r(chi2)
sts test arm in 1/40, cox strata(sex)
gen byte some_died = died & arm != 2
quietly stset days, failure(some_died)
sts test sex, strata(arm) detail
sts test arm, strata(sex city) detail noshow
quietly stset days [pweight=cases], failure(died)
sts test arm, cox
"#;
    printed("survivor_tests_of_a_cox_model", calls);
}

#[test]
fn stored_model_statistics() {
    let calls = r#"
quietly regress y x
estimates store small
quietly regress y x z i.arm
estimates store large
quietly logit died x z
estimates store a_rather_long_name
estimates stats
estimates stats small large a_rather_long_name
estimates stats small large, n(40)
matrix S = r(S)
di rowsof(S) " " %12.0g S[2, 5]
"#;
    printed("stored_model_statistics", calls);
}

#[test]
fn coefficient_covariances() {
    let calls = r#"
quietly regress y x z i.arm
estat vce
estat vce, correlation
estat vce, format(%9.3f)
quietly regress y c.x##i.sex cost a_really_long_variable_name w1 w2 days
estat vce
quietly logit died x z
estat vce, correlation
quietly mlogit arm x z
estat vce
estat vce, diag
estat vce, block nolines
quietly sureg (y x z) (cost w1)
estat vce, correlation
quietly regress y x z w1 w2 days i.arm
set linesize 60
estat vce
set linesize 120
estat vce
"#;
    printed("coefficient_covariances", calls);
}

/// `r(V)` of `estat vce` keeps omitted terms and empty cells, and leaves out base levels. Without the
/// base level of a factor, its first level is a `bn` level.
#[test]
fn stored_coefficient_covariances() {
    let calls = r#"
clear
set seed 3
quietly set obs 200
generate double x = rnormal()
generate double x2 = 2 * x
generate int g = mod(_n, 3) + 1
generate int h = mod(_n, 4) + 1
generate double y = x + g + rnormal()
generate byte d = y > 2
quietly regress y x x2 i.g
quietly estat vce
matrix A = r(V)
matrix A = A[1..., 1]
quietly estat vce, correlation
matrix B = r(V)
matrix B = B[1..., 1]
quietly logit d x x2 ib2.g
quietly estat vce
matrix C = r(V)
matrix C = C[1..., 1]
quietly drop if g == 3 & h == 4
quietly regress y i.g##i.h
quietly estat vce
matrix D = r(V)
matrix D = D[1..., 1]
quietly drop if (g == 1 & h == 3) | (g == 2 & h == 1)
quietly regress y x i.g#i.h
quietly estat vce
matrix E = r(V)
matrix E = E[1..., 1]
quietly regress y i.g##c.x i.g##c.x2
quietly estat vce
matrix F = r(V)
matrix F = F[1..., 1]
generate byte two = x > 0
generate byte d2 = y > 3
generate id = ceil(_n / 10)
bysort id: generate time = _n
quietly xtset id time
local n 0
foreach fit in "regress y i.two##c.x" "regress y 2.g 3.g" "regress y x iL.g" "regress y x i.g iL.g" ///
    "regress y x iL.g i.g#c.x2" "biprobit (d = i.g) (d2 = i.g#c.x)" "biprobit (d = i.g) (d2 = 2.g)" {
    quietly `fit'
    quietly vce
    matrix G`++n' = r(V)
    matrix G`n' = G`n'[1..., 1]
}
"#;
    let case = DiffCase::new("estat_vce_omitted_terms", calls)
        .require_matrices([
            "A", "B", "C", "D", "E", "F", "G1", "G2", "G3", "G4", "G5", "G6", "G7",
        ])
        .tolerances(1e-9, 1e-7);
    run_case_from_env(&case, &GoldenStore::workspace_default())
        .unwrap_or_else(|e| panic!("{} parity failed: {e:?}", case.case_id));
}

#[test]
fn estimation_samples() {
    let calls = r#"
quietly regress y x z i.arm
estat summarize
estat summarize, labels
estat summarize, noheader noweights
quietly regress partly c.x##i.sex c.x#c.z a_really_long_variable_name, vce(cluster id)
estat summarize
quietly logit died x ib2.arm#i.sex
estat summarize
quietly regress y x z [fw=cases]
estat summarize
label variable x "A quite long variable label that needs more than one line"
label define doses 0 "none" 1 "lowest_possible_dose" 2 "highest possible dose"
label values arm doses
quietly regress y x x z i.arm 2.arm
estat summarize
quietly regress y x i.arm
estat summarize, labels
gen double same = x
quietly sureg (y x z) (cost same x i.sex#c.z)
estat summarize
estat summarize, equation
quietly sureg (y x z) (cost w1)
estat summarize
estat summarize, equation
matrix S = r(stats)
di rowsof(S) " " %12.0g S[1, 1]
"#;
    printed("estimation_samples", calls);
}

#[test]
fn instrument_tests() {
    let calls = r#"
quietly ivregress 2sls y x (cause = w1 w2)
estat firststage
estat endogenous
estat overid
quietly ivregress 2sls y x (cause = w1 w2), vce(robust)
estat firststage
estat firststage, forcenonrobust
quietly ivregress 2sls y x (cause z = w1 w2 days), vce(robust)
estat endogenous
estat overid
quietly ivregress liml y x (cause = w1 w2 days)
estat firststage
estat overid
quietly ivregress gmm y x (cause = w1 w2 days)
estat endogenous
estat overid
di r(HansenJ_df) " " %12.0g r(HansenJ)
"#;
    printed("instrument_tests", calls);
}

/// `quietly` and `capture` hide every table and leave the results behind.
#[test]
fn hidden_tables() {
    let calls = r#"
quietly ttest y == 0
capture ttest y, by(sex)
di _rc " " %12.0g r(p)
quietly ttesti 24 62.6 15.8 75
capture pwcorr y x, sig
di _rc " " %12.0g r(rho)
quietly cii means 100 5 2
capture cii proportions 100 40
quietly cii variances 100 4
di _rc " " %12.0g r(ub)
quietly signrank y = x
capture ksmirnov y, by(sex)
di _rc " " %12.0g r(D)
quietly centile y
capture centile y
di _rc " " %12.0g r(c_1)
capture oneway y arm, tabulate bonferroni
quietly oneway y arm, tabulate bonferroni
di _rc " " %12.0g r(F)
quietly stset days, failure(died)
capture sts test arm
quietly sts test arm
di _rc " " %12.0g r(chi2)
quietly regress y x z i.arm
estimates store large
quietly estat vce
capture estat summarize
quietly estat summarize
capture estimates stats large
quietly estimates stats large
matrix S = r(S)
di _rc " " %12.0g S[1, 5]
quietly ivregress 2sls y x (cause = w1 w2)
capture estat firststage
quietly estat firststage
di _rc " " %12.0g r(mineig)
quietly estat endogenous
capture estat overid
di _rc " " %12.0g r(sargan)
quietly {
ttest y == x
noisily di "only this"
}
"#;
    printed("hidden_tables", calls);
}
