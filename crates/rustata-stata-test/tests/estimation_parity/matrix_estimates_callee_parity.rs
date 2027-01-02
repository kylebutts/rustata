//! Black-box parity: `matrix accum` / `vecaccum` / `score` / `symeigen` (plus
//! `roweq` / `coleq` regression coverage), `estimates save` / `use` / `table`, and the native
//! `reghdfe` / `ivreg2` / `esttab` callee options, each against live Stata 19.5.

use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

fn run(case: &DiffCase) {
    run_case_from_env(case, &GoldenStore::workspace_default())
        .unwrap_or_else(|e| panic!("parity failed for {}: {e:?}", case.case_id));
}

fn scalars(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| format!("scalar({n})")).collect()
}

#[test]
fn matrix_accum_and_vecaccum_match_stata() {
    let script = r#"
clear
set obs 12
gen double x1 = mod(7*_n, 11)*0.5 - 1
gen double x2 = mod(5*_n, 9)*0.25
gen double y = 1 + x1 - 0.5*x2 + mod(_n,3)
gen double w = 1 + mod(_n,4)
gen int fw = 1 + mod(_n, 3)
gen byte g = mod(_n, 3) + 1
replace x2 = . in 3
matrix accum A = x1 x2
scalar a_N = r(N)
matrix accum B = x1 x2, noconstant
scalar b_N = r(N)
matrix accum C = x1 x2, deviations noconstant
matrix accum D = x1 x2 [fw=fw]
scalar d_N = r(N)
matrix accum E = x1 x2 [aw=w]
scalar e_N = r(N)
matrix accum F = x1 x2 [iw=w]
scalar f_N = r(N)
capture matrix accum G = x1 x2 [pw=w]
scalar rc_pw = _rc
matrix accum H = x1 x2, means(mm)
matrix accum I = x1 x2 if x1 > 0, deviations means(mm2)
matrix accum J = y x1 x2 in 2/10
scalar j_N = r(N)
matrix accum K = x1 i.g
matrix accum L = x1 x2 [aw=w], deviations means(mm3)
matrix vecaccum v1 = y x1 x2
scalar v1_N = r(N)
matrix vecaccum v2 = y x1 x2, noconstant
matrix vecaccum v3 = y x1 x2 [fw=fw]
scalar v3_N = r(N)
matrix vecaccum v4 = y x1 x2 [aw=w]
scalar v4_N = r(N)
matrix vecaccum v5 = y x1 i.g
matrix accum M = x1 x2, nocons dev
capture matrix accum Z = x1 x2, bogus
scalar rc_bogus = _rc
capture matrix vecaccum Z = y
scalar rc_vec1 = _rc
capture matrix accum Z =
scalar rc_empty = _rc
"#;
    let case = DiffCase::new("matrix_estimates_callee_accum", script)
        .require_scalars(scalars(&[
            "a_N", "b_N", "d_N", "e_N", "f_N", "rc_pw", "j_N", "v1_N", "v3_N", "v4_N", "rc_bogus",
            "rc_vec1", "rc_empty",
        ]))
        .require_matrices([
            "A", "B", "C", "D", "E", "F", "H", "mm", "I", "mm2", "J", "K", "L", "mm3", "v1", "v2",
            "v3", "v4", "v5", "M",
        ])
        .tolerances(1e-10, 1e-10);
    run(&case);
}

/// Before version 19, `matrix accum` and `matrix vecaccum` need two rows with a weight, but for
/// iweights.
#[test]
fn matrix_accum_of_one_row_by_version() {
    let script = r#"
clear all
set obs 3
gen a = _n
gen b = _n^2
gen byte two = 2
gen byte only = 2 * (_n == 2)
program one_row
    args weight rows
    foreach what in "accum C = a b" "vecaccum C = a b" {
        capture matrix `what' `weight' `rows', noconstant
        if _rc display _rc
        else display "0 " r(N) " " C[1, 1]
        capture matrix drop C
    }
end
foreach version in 11 17 18.5 19 {
    display "version `version'"
    version `version'
    one_row "" "in 2"
    one_row "" "in 1/2"
    one_row "" "if a > 5"
    one_row "[fw = two]" "in 2"
    one_row "[fw = only]"
    one_row "[aw = two]" "in 2"
    one_row "[pw = two]" "in 2"
    one_row "[iw = two]" "in 2"
}
"#;
    run(&DiffCase::new("matrix_accum_of_one_row", script).compare_stdout(true));
}

#[test]
fn matrix_score_matches_stata() {
    let script = r#"
clear
set obs 10
gen double x1 = mod(7*_n, 11)*0.5 - 1
gen double x2 = mod(5*_n, 9)*0.25
gen byte g = mod(_n, 3) + 1
gen double y = 1 + x1 - 0.5*x2 + mod(_n,3)
regress y x1 x2
matrix b = e(b)
matrix score double s1 = b
summarize s1
scalar s1_sum = r(sum)
scalar s1_N = r(N)
scalar s1_t = "`:type s1'"
matrix score s2 = b if x1 > 0
summarize s2
scalar s2_sum = r(sum)
scalar s2_N = r(N)
scalar s2_t = "`:type s2'"
capture matrix score s1 = b
scalar rc_exists = _rc
replace x1 = x1 + 1
matrix score s1 = b, replace
summarize s1
scalar s1r_sum = r(sum)
scalar s1r_t = "`:type s1'"
matrix bb = (1, 2, 3)
matrix colnames bb = x1 nonexist _cons
capture matrix score s3 = bb
scalar rc_nonexist = _rc
matrix score s4 = bb, forcezero
summarize s4
scalar s4_sum = r(sum)
scalar s4_N = r(N)
replace x2 = . in 2
matrix score s5 = b
summarize s5
scalar s5_sum = r(sum)
scalar s5_N = r(N)
matrix score s6 = b, missval(0)
summarize s6
scalar s6_sum = r(sum)
scalar s6_N = r(N)
matrix score s6b = b, forcezero
summarize s6b
scalar s6b_sum = r(sum)
scalar s6b_N = r(N)
regress y x1 i.g
matrix bg = e(b)
matrix score s7 = bg
summarize s7
scalar s7_sum = r(sum)
matrix be = (1, 2, 3, 4)
matrix colnames be = eq1:x1 eq1:_cons eq2:x2 eq2:_cons
matrix score s8 = be
summarize s8
scalar s8_sum = r(sum)
matrix score s9 = be, equation(eq2)
summarize s9
scalar s9_sum = r(sum)
matrix score s10 = be, equation(#2)
summarize s10
scalar s10_sum = r(sum)
capture matrix score s11 = be, equation(eqx)
scalar rc_eqx = _rc
capture matrix score s12 = be, equation(#3)
scalar rc_eq3 = _rc
matrix score float s13 = b in 3/7
summarize s13
scalar s13_sum = r(sum)
scalar s13_N = r(N)
scalar s13_t = "`:type s13'"
matrix bt = (1, 2 \ 3, 4)
capture matrix score s14 = bt
scalar rc_2row = _rc
capture matrix score s15 = nomat
scalar rc_nomat = _rc
"#;
    let case = DiffCase::new("matrix_estimates_callee_score", script)
        .require_scalars(scalars(&[
            "s1_sum",
            "s1_N",
            "s1_t",
            "s2_sum",
            "s2_N",
            "s2_t",
            "rc_exists",
            "s1r_sum",
            "s1r_t",
            "rc_nonexist",
            "s4_sum",
            "s4_N",
            "s5_sum",
            "s5_N",
            "s6_sum",
            "s6_N",
            "s6b_sum",
            "s6b_N",
            "s7_sum",
            "s8_sum",
            "s9_sum",
            "s10_sum",
            "rc_eqx",
            "rc_eq3",
            "s13_sum",
            "s13_N",
            "s13_t",
            "rc_2row",
            "rc_nomat",
        ]))
        .tolerances(1e-6, 1e-6);
    run(&case);
}

#[test]
fn matrix_symeigen_and_roweq_coleq_match_stata() {
    // Only non-degenerate spectra whose eigenvectors are not orthogonal to the ones vector are
    // compared element-wise (Stata's sign/basis choice is unspecified otherwise); degenerate
    // cases compare eigenvalues only.
    let script = r#"
clear
matrix A = (4, 1, 2 \ 1, 3, 0 \ 2, 0, 5)
matrix rownames A = a b c
matrix colnames A = p q s
matrix symeigen X v = A
matrix B1 = (3, -1, 2, 0.5, 1 \ -1, 2, -2, 1, 0 \ 2, -2, -4, 0.3, 2 \ 0.5, 1, 0.3, 1, -1 \ 1, 0, 2, -1, 6)
matrix symeigen Y1 w1 = B1
matrix B2 = (1, -3, 0.2 \ -3, -2, 4 \ 0.2, 4, 0.5)
matrix symeigen Y2 w2 = B2
matrix B3 = (2, -0.7, -0.4, 0.1 \ -0.7, 1, -0.9, -0.3 \ -0.4, -0.9, 3, -0.8 \ 0.1, -0.3, -0.8, -1)
matrix symeigen Y3 w3 = B3
matrix B4 = (10, -6, -6 \ -6, 1, 2 \ -6, 2, 1)
matrix symeigen Y4 w4 = B4
matrix B5 = (0, 1, 1 \ 1, 0, 1 \ 1, 1, 0)
matrix symeigen Y5 w5 = B5
matrix B6 = (1, 0.5, -0.25 \ 0.5, -2, 0.75 \ -0.25, 0.75, 3)
matrix symeigen Y6 w6 = B6
matrix B8 = (5)
matrix symeigen Y8 w8 = B8
matrix B9 = (-3)
matrix symeigen Y9 w9 = B9
matrix A2 = (2, 0 \ 0, 2)
matrix symeigen X2 v2 = A2
matrix A4 = (2, -1, 0 \ -1, 2, -1 \ 0, -1, 2)
matrix symeigen X4 v4 = A4
matrix A5 = (1, 0, 0 \ 0, 3, 0 \ 0, 0, 2)
matrix symeigen X5 v5 = A5
matrix A9 = (-2, 1 \ 1, -2)
matrix symeigen X9 v9 = A9
matrix A7 = (1, 2 \ 3, 4)
capture matrix symeigen X7 v7 = A7
scalar rc_nonsym = _rc
matrix A8 = (1, 2, 3)
capture matrix symeigen X8 v8 = A8
scalar rc_nonsq = _rc
matrix B12 = (1, ., 0 \ ., 1, 0 \ 0, 0, 1)
capture matrix symeigen Y12 w12 = B12
scalar rc_miss = _rc
matrix R = (1, 2, 3 \ 4, 5, 6)
matrix rownames R = r1 r2
matrix colnames R = c1 c2 c3
matrix roweq R = eqa eqb
matrix coleq R = ceq
matrix R2 = R
matrix coleq R2 = k1 k2 k3
matrix roweq R2 = same
"#;
    let case = DiffCase::new("matrix_estimates_callee_symeigen", script)
        .require_scalars(scalars(&["rc_nonsym", "rc_nonsq", "rc_miss"]))
        .require_matrices([
            "X", "v", "Y1", "w1", "Y2", "w2", "Y3", "w3", "Y4", "w4", "w5", "Y6", "w6", "Y8", "w8",
            "Y9", "w9", "v2", "v4", "X5", "v5", "X9", "v9", "R", "R2",
        ])
        .tolerances(1e-10, 1e-10);
    run(&case);
}

/// Rows of very different sizes: the small values and the small cells of the vectors are right, too.
/// With more rows Stata has fewer digits of them: 1e-10 of a value is wrong for 8 rows and 1e-2 for
/// 16, against a computation with 60 digits. With a low rank the other values are zero. In the last
/// matrix a large row still moves the two small values by 3 %.
#[test]
fn matrix_symeigen_of_uneven_rows_matches_stata() {
    let script = r#"
clear
foreach n in 3 5 {
    matrix A = J(`n', `n', 0)
    forvalues i = 1/`n' {
        forvalues j = 1/`n' {
            matrix A[`i', `j'] = 10^(-(`i' + `j') / 2) * (1 / (1 + abs(`i' - `j')) + (`i' == `j'))
        }
    }
    matrix symeigen X`n' v = A
    matrix V`n' = v
    matrix S`n' = X`n'
    forvalues j = 1/`n' {
        matrix V`n'[1, `j'] = v[1, `j'] * 10^`j'
        forvalues i = 1/`n' {
            matrix S`n'[`i', `j'] = X`n'[`i', `j'] * 10^(abs(`i' - `j') / 2)
        }
    }
}
matrix L = J(12, 3, 0)
forvalues i = 1/12 {
    forvalues j = 1/3 {
        matrix L[`i', `j'] = mod(7 * `i' * `j' + `i', 11) - 4
    }
}
matrix L = L * L'
matrix symeigen XL vL = L
matrix VL = vL[1, 1..3]
matrix SL = XL[1..., 1..3]
scalar rest = 0
forvalues j = 4/12 {
    scalar rest = max(rest, abs(vL[1, `j']) / vL[1, 1])
}
scalar rest_is_zero = rest < 1e-14
matrix F = (0, 1, 2e153 \ 1, 0, 0 \ 2e153, 0, 6e307)
matrix symeigen XF vF = F
matrix VF = vF[1, 2..3]
"#;
    let case = DiffCase::new("matrix_symeigen_uneven_rows", script)
        .require_scalars(scalars(&["rest_is_zero"]))
        .require_matrices(["V3", "S3", "V5", "S5", "VL", "SL", "VF"])
        .tolerances(1e-12, 1e-12);
    run(&case);
}

const EST_PREAMBLE: &str = r#"
clear
set obs 30
gen int id = _n
gen double x1 = mod(7*_n, 11)*0.5 - 1
gen double x2 = mod(5*_n, 9)*0.25
gen byte g = mod(_n, 3) + 1
gen double y = 1 + x1 - 0.5*x2 + mod(_n,3) + 0.1*mod(_n*_n, 7)
"#;

#[test]
fn estimates_save_and_use_match_stata() {
    let script = format!(
        r#"{EST_PREAMBLE}
regress y x1 x2 if id <= 25
estimates save m1, replace
capture estimates save m1
scalar rc_save_exists = _rc
regress y x1
estimates save m2.ster, replace
capture estimates save m1, append
scalar rc_app = _rc
regress y x2
estimates use m1
scalar u_N = e(N)
scalar u_cmd = "`e(cmd)'"
scalar u_name = "`e(_estimates_name)'"
count if e(sample)
scalar u_esample = r(N)
matrix ub = e(b)
matrix uV = e(V)
capture predict double p_use
scalar rc_pred = _rc
capture summarize p_use
scalar p_use_N = r(N)
scalar p_use_sum = r(sum)
estimates use m1, number(2)
matrix ub2 = e(b)
scalar u2_N = e(N)
capture estimates use nofile
scalar rc_nofile = _rc
capture estimates use m1, number(3)
scalar rc_num3 = _rc
capture estimates use m1, number(0)
scalar rc_num0 = _rc
estimates use m2
scalar u3_N = e(N)
estimates store fromfile
scalar st_name = "`e(_estimates_name)'"
capture estimates save "sub dir/m4", replace
scalar rc_subdir = _rc
capture estimates save m5, replace bogus
scalar rc_bogus = _rc
estimates clear
capture estimates save m6, replace
scalar rc_noest = _rc
"#
    );
    let case = DiffCase::new("matrix_estimates_callee_estimates_save_use", script)
        .require_scalars(scalars(&[
            "rc_save_exists",
            "rc_app",
            "u_N",
            "u_cmd",
            "u_name",
            "u_esample",
            "rc_pred",
            "p_use_N",
            "p_use_sum",
            "u2_N",
            "rc_nofile",
            "rc_num3",
            "rc_num0",
            "u3_N",
            "st_name",
            "rc_subdir",
            "rc_bogus",
            "rc_noest",
        ]))
        .require_matrices(["ub", "uV", "ub2"])
        .tolerances(1e-9, 1e-9);
    run(&case);
}

#[test]
fn estimates_table_matches_stata() {
    let script = format!(
        r#"{EST_PREAMBLE}
regress y x1 x2
estimates store m1
regress y x1
estimates store m2
regress y x2 i.g
estimates store m3
estimates table m1 m2
matrix t1 = r(coef)
scalar t1_names = "`r(names)'"
estimates table m1 m2, b se t p stats(N r2 df_r)
matrix t2c = r(coef)
matrix t2s = r(stats)
estimates table m1 m2 m3, star
matrix t3 = r(coef)
estimates table m1 m2, keep(x1)
matrix t4 = r(coef)
estimates table m1 m3, drop(_cons)
matrix t5 = r(coef)
estimates table m1 m3
matrix t5b = r(coef)
estimates table m1 m2, b(%9.3f) se(%9.4f)
matrix t6 = r(coef)
estimates table
matrix t7 = r(coef)
estimates table m1 m2, se
matrix t8 = r(coef)
estimates table m1 m2, stats(N)
matrix t9s = r(stats)
capture estimates table m1 nosuch
scalar rc_nosuch = _rc
capture estimates table m1, bogus
scalar rc_bogus = _rc
capture estimates table m1, keep(zz)
scalar rc_keepzz = _rc
capture estimates table m1, stats(zz)
scalar rc_statzz = _rc
matrix t10s = r(stats)
capture estimates table m1 m2, varwidth(20) modelwidth(15) title(Hello) newpanel style(columns)
scalar rc_misc = _rc
estimates table m*
matrix t11 = r(coef)
estimates table _all, b p
matrix t12 = r(coef)
capture estimates table m1, star se
scalar rc_starse = _rc
capture estimates table m1 m2, star(.1 .05 .01)
scalar rc_star3 = _rc
capture estimates table m1 m2, equations(1)
scalar rc_eq = _rc
"#
    );
    let case = DiffCase::new("matrix_estimates_callee_estimates_table", script)
        .require_scalars(scalars(&[
            "t1_names",
            "rc_nosuch",
            "rc_bogus",
            "rc_keepzz",
            "rc_statzz",
            "rc_misc",
            "rc_starse",
            "rc_star3",
            "rc_eq",
        ]))
        .require_matrices([
            "t1", "t2c", "t2s", "t3", "t4", "t5", "t5b", "t6", "t7", "t8", "t9s", "t10s", "t11",
            "t12",
        ])
        .tolerances(1e-9, 1e-9);
    run(&case);
}

#[test]
fn reghdfe_callee_options_match_stata() {
    let mut script = String::from(
        r#"
clear
set obs 36
gen int id = _n
gen int firm = mod(_n, 7) + 1
replace firm = 100 + _n if _n > 32
gen byte year = mod(_n, 4) + 1
replace year = 9 if _n == 5
gen double x1 = mod(7*_n, 11)*0.5 - 1
gen double x2 = mod(5*_n, 9)*0.25 + 0.01*_n
gen double y = 1 + x1 - 0.5*x2 + 0.3*mod(firm, 9) + mod(_n,3) + 0.1*mod(_n*_n, 7)
reghdfe y x1 x2, absorb(firm year) keepsingletons
matrix kb = e(b)
matrix kV = e(V)
scalar k_N = e(N)
scalar k_dfa = e(df_a)
scalar k_dfr = e(df_r)
scalar k_dfm = e(df_m)
scalar k_ns = e(num_singletons)
scalar k_ds = e(drop_singletons)
scalar k_Nfull = e(N_full)
scalar k_r2 = e(r2)
scalar k_r2a = e(r2_a)
scalar k_r2w = e(r2_within)
scalar k_rss = e(rss)
scalar k_mss = e(mss)
scalar k_F = e(F)
scalar k_rmse = e(rmse)
scalar k_tss = e(tss)
count if e(sample)
scalar k_samp = r(N)
reghdfe y x1 x2, absorb(firm year)
matrix db = e(b)
scalar d_N = e(N)
scalar d_dfa = e(df_a)
scalar d_ns = e(num_singletons)
scalar d_ds = e(drop_singletons)
reghdfe y x1 x2, absorb(firm year) keepsing vce(cluster firm)
matrix kcV = e(V)
scalar kc_N = e(N)
scalar kc_dfr = e(df_r)
scalar kc_Nc = e(N_clust)
scalar kc_dfa = e(df_a)
scalar kc_F = e(F)
reghdfe y x1 x2, absorb(firm year) level(90)
scalar l_rlevel = r(level)
matrix l_tab = r(table)
reghdfe y x1 x2, absorb(firm year) verbose(1) accel(cg) noempty noomitted
matrix v_b = e(b)
scalar v_ic = e(ic)
capture reghdfe, reload
scalar rc_reload = _rc
"#,
    );
    let options = [
        "keepsingletons",
        "keepsing",
        "keepsin",
        "keeps",
        "keepsi",
        "verbose(0)",
        "verbose(-1)",
        "v(3)",
        "verbose(1.5)",
        "verbose",
        "verbose(abc)",
        "accel(cg)",
        "accel(c)",
        "accel(conjugate_gradient)",
        "accel(CG)",
        "accel()",
        "accel",
        "acce(cg)",
        "acceleration(cg)",
        "accel(bogus)",
        "accel(hybrid)",
        "accel(steep_descent)",
        "noempty",
        "noemptycells",
        "noempt",
        "noomitted",
        "noomit",
        "noomi",
        "level(90)",
        "l(95.5)",
        "level(99.99)",
        "level(10)",
        "level(5)",
        "level(9.99)",
        "level(100)",
        "level(abc)",
        "reload",
        "technique(map)",
        "tech(map)",
        "technique(gt)",
        "tolerance(1e-10)",
        "maxiterations(100)",
        "iter(5)",
        "summarize",
        "version",
        "old",
        "ivsuite(ivreg2)",
        "ffirst",
        "savecache",
        "usecache",
        "eform(x)",
        "keepvars",
        "slopes",
        "compute",
        "bogusopt",
        "noheader",
        "notable",
        "nofootnote",
        "noconstant",
    ];
    let mut rc_names = Vec::new();
    for (i, opt) in options.iter().enumerate() {
        script.push_str(&format!(
            "capture reghdfe y x1 x2, absorb(firm year) {opt}\nscalar rc_o{i} = _rc\n"
        ));
        rc_names.push(format!("scalar(rc_o{i})"));
    }
    let mut keys = scalars(&[
        "k_N",
        "k_dfa",
        "k_dfr",
        "k_dfm",
        "k_ns",
        "k_ds",
        "k_Nfull",
        "k_r2",
        "k_r2a",
        "k_r2w",
        "k_rss",
        "k_mss",
        "k_F",
        "k_rmse",
        "k_tss",
        "k_samp",
        "d_N",
        "d_dfa",
        "d_ns",
        "d_ds",
        "kc_N",
        "kc_dfr",
        "kc_Nc",
        "kc_dfa",
        "kc_F",
        "l_rlevel",
        "v_ic",
        "rc_reload",
    ]);
    keys.extend(rc_names);
    let case = DiffCase::new("matrix_estimates_callee_reghdfe_options", script)
        .require_scalars(keys)
        .require_matrices(["kb", "kV", "db", "kcV", "l_tab", "v_b"])
        .require_addons(["reghdfe", "ftools"])
        .tolerances(1e-7, 1e-7);
    run(&case);
}

const IV_PREAMBLE: &str = r#"
clear
set obs 60
gen int id = _n
gen byte g = mod(_n, 6) + 1
gen double x1 = mod(7*_n, 11)*0.5 - 1
gen double x2 = mod(5*_n, 9)*0.25 + 0.02*_n
gen double z1 = mod(3*_n, 13)*0.2 - 1
gen double z2 = mod(11*_n, 17)*0.15 - 1
gen double z3 = mod(5*_n, 7)*0.3 + 0.1*mod(_n*_n, 5)
gen double xe1 = 0.7*z1 + 0.4*z2 + 0.2*x1 + 0.1*mod(_n, 4) + 0.2*z3 + 0.15*mod(_n*_n, 7)
gen double xe2 = -0.3*z1 + 0.6*z3 + 0.1*x2 + 0.2*mod(_n*3, 5)
gen double y = 1.2 + 2.0*xe1 - 0.8*x1 + 0.3*x2 + 0.2*mod(11*_n, 7) + 0.3*mod(_n*_n, 3) + 0.2*z3
"#;

#[test]
fn ivreg2_partial_endog_orthog_match_stata() {
    let cases = [
        ("p1", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), partial(x1)"),
        ("p2", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), partial(x1 x2)"),
        ("p3", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), partial(x1) small"),
        ("p4", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), partial(x1) robust"),
        ("p5", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), partial(_cons)"),
        ("p6", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), fwl(x1 _cons)"),
        (
            "p7",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3), partial(x1) noconstant",
        ),
        ("e1", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), endog(xe1)"),
        ("e2", "ivreg2 y x1 x2 (xe1 xe2 = z1 z2 z3), endog(xe2)"),
        ("e3", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), endog(xe1) robust"),
        ("e4", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), endog(xe1) small"),
        ("e5", "ivreg2 y x1 x2 (xe1 xe2 = z1 z2 z3), endog(xe1 xe2)"),
        (
            "e6",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3), endog(xe1) cluster(g)",
        ),
        ("o1", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), orthog(z3)"),
        ("o2", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), orthog(z2 z3)"),
        ("o3", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), orthog(z3) robust"),
        ("o4", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), orthog(z3) small"),
        ("o5", "ivreg2 y x1 x2 (xe1 = z1 z2 z3), orthog(x2)"),
        (
            "o6",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3), orthog(z3) cluster(g)",
        ),
        ("o7", "ivreg2 y x1 x2 (xe1 = z1 z2), orthog(z1 z2)"),
        (
            "eo",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3), endog(xe1) orthog(z3)",
        ),
        (
            "ep",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3), endog(xe1) partial(x1)",
        ),
        (
            "ew",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3) [aw=x2+2], endog(xe1)",
        ),
        (
            "ow",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3) [aw=x2+2], orthog(z3)",
        ),
        (
            "owr",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3) [aw=x2+2], orthog(z3) robust",
        ),
        (
            "efr",
            "ivreg2 y x1 x2 (xe1 = z1 z2 z3) [fw=g], endog(xe1) robust",
        ),
    ];
    let stats = "N r2 r2_a rss mss F Fp Fdf1 Fdf2 df_m df_r rmse j jdf jp sargan sarganp \
                 idstat widstat cd partial_ct partialcons inexog_ct exexog_ct endog_ct yy yyc \
                 estat estatp estatdf cstat cstatp cstatdf rankxx rankzz cons ll";
    let names: Vec<&str> = stats.split_whitespace().collect();
    let mut script = String::from(IV_PREAMBLE);
    let mut keys = Vec::new();
    let mut mats = Vec::new();
    for (tag, cmd) in cases {
        script.push_str(&format!("capture noisily {cmd}\nscalar {tag}_rc = _rc\n"));
        keys.push(format!("scalar({tag}_rc)"));
        script.push_str(&format!("matrix {tag}_s = J(1, {}, .)\n", names.len()));
        for (j, s) in names.iter().enumerate() {
            script.push_str(&format!("capture matrix {tag}_s[1, {}] = e({s})\n", j + 1));
        }
        script.push_str(&format!("matrix colnames {tag}_s = {stats}\n"));
        for m in ["partial", "clist", "elist", "inexog"] {
            script.push_str(&format!("scalar {tag}_m_{m} = \"`e({m})'\"\n"));
            keys.push(format!("scalar({tag}_m_{m})"));
        }
        script.push_str(&format!("matrix {tag}_b = e(b)\nmatrix {tag}_V = e(V)\n"));
        mats.extend([format!("{tag}_s"), format!("{tag}_b"), format!("{tag}_V")]);
    }
    let rc_cases = [
        ("partial(z1)", "rc1"),
        ("partial(xe1)", "rc2"),
        ("endog(x1)", "rc3"),
        ("orthog(xe1)", "rc4"),
        ("orthog(nosuch)", "rc5"),
        ("endog(z1)", "rc6"),
        ("partial(nosuch)", "rc7"),
        ("part(x1)", "rc8"),
        ("end(xe1)", "rc9"),
        ("orth(z3)", "rc10"),
    ];
    for (opt, name) in rc_cases {
        script.push_str(&format!(
            "capture ivreg2 y x1 x2 (xe1 = z1 z2 z3), {opt}\nscalar {name} = _rc\n"
        ));
        keys.push(format!("scalar({name})"));
    }
    script.push_str("capture ivreg2 y x1 x2, endog(x1)\nscalar rc11 = _rc\n");
    keys.push("scalar(rc11)".to_string());
    let case = DiffCase::new("matrix_estimates_callee_ivreg2_partial_c", script)
        .require_scalars(keys)
        .require_matrices(mats)
        .require_addons(["ivreg2", "ranktest"])
        .tolerances(1e-7, 1e-7);
    run(&case);
}

#[test]
fn ivreg2_first_stage_options_match_stata() {
    let script = format!(
        r#"{IV_PREAMBLE}
ivreg2 y x1 x2 (xe1 = z1 z2 z3), savefirst
matrix sf_first = e(first)
scalar sf_arf = e(arf)
scalar sf_sstat = e(sstat)
scalar sf_feq = "`e(firsteqs)'"
capture confirm variable _est__ivreg2_xe1
scalar sf_estvar = _rc
estimates restore _ivreg2_xe1
count if e(sample)
scalar a_samp = r(N)
matrix a_b = e(b)
matrix a_V = e(V)
scalar a_N = e(N)
scalar a_rmse = e(rmse)
scalar a_dfr = e(df_r)
scalar a_dfm = e(df_m)
scalar a_keq = e(k_eq)
scalar a_model = "`e(model)'"
scalar a_cmd = "`e(cmd)'"
scalar a_depvar = "`e(depvar)'"
scalar a_hac = "`e(hacsubtitleV)'"
scalar a_et = "`e(estimates_title)'"
scalar a_name = "`e(_estimates_name)'"
ivreg2 y x1 x2 (xe1 = z1 z2 z3), savefirst cluster(g)
estimates restore _ivreg2_xe1
scalar c_vce = "`e(vce)'"
scalar c_vcetype = "`e(vcetype)'"
scalar c_clustvar = "`e(clustvar)'"
scalar c_Nclust = e(N_clust)
scalar c_dfr = e(df_r)
scalar c_hac = "`e(hacsubtitleV)'"
matrix cV = e(V)
ivreg2 y x1 x2 (xe1 = z1 z2 z3), savefirst robust
estimates restore _ivreg2_xe1
scalar r_hac = "`e(hacsubtitleV)'"
scalar r_vce = "`e(vce)'"
scalar r_dfr = e(df_r)
matrix rV = e(V)
ivreg2 y x1 x2 (xe1 = z1 z2 z3), savefirst small
estimates restore _ivreg2_xe1
matrix sV = e(V)
ivreg2 y x1 x2 (xe1 xe2 = z1 z2 z3), savefirst
scalar q2_feq = "`e(firsteqs)'"
matrix q2_first = e(first)
estimates restore _ivreg2_xe2
matrix q2_b = e(b)
ivreg2 y x1 x2 (xe1 = z1 z2 z3), first
matrix fs_first = e(first)
scalar fs_feq = "`e(firsteqs)'"
scalar fs_archi2 = e(archi2)
ivreg2 y x1 x2 (xe1 = z1 z2 z3), savefprefix(q_)
scalar sp_feq = "`e(firsteqs)'"
capture estimates restore q_xe1
scalar sp_rc_q = _rc
capture estimates restore _ivreg2_xe1
scalar sp_rc_x1 = _rc
capture estimates restore _ivreg2_xe2
scalar sp_rc_x2 = _rc
ivreg2 y x1 x2 (xe1 = z1 z2 z3), ffirst
matrix ff_first = e(first)
scalar ff_arf = e(arf)
scalar ff_arfp = e(arfp)
scalar ff_archi2p = e(archi2p)
scalar ff_ardf = e(ardf)
scalar ff_ardf_r = e(ardf_r)
scalar ff_sstat = e(sstat)
scalar ff_sstatp = e(sstatp)
scalar ff_sstatdf = e(sstatdf)
ivreg2 y x1 x2 (xe1 = z1 z2 z3), partial(x1) ffirst
matrix pf_first = e(first)
ivreg2 y x1 x2 (xe1 = z1 z2 z3), ffirst robust
matrix rf_first = e(first)
scalar rf_sstat = e(sstat)
scalar rf_arf = e(arf)
ivreg2 y x1 x2 (xe1 = z1 z2 z3), partial(x1) savefirst
estimates restore _ivreg2_xe1
matrix pq_b = e(b)
matrix pq_V = e(V)
capture ivreg2 y x1 x2 (xe1 = z1 z2 z3), first(x)
scalar rc_firstx = _rc
capture ivreg2 y x1 x2 (xe1 = z1 z2 z3), firs
scalar rc_firs = _rc
capture ivreg2 y x1 x2 (xe1 = z1 z2 z3), savefir
scalar rc_savefir = _rc
capture ivreg2 y x1 x2 (xe1 = z1 z2 z3), savefp(w_)
scalar rc_savefp = _rc
capture ivreg2 y x1 x2 (xe1 = z1 z2 z3), level(90)
scalar rc_level = _rc
capture ivreg2 y x1 x2 (xe1 = z1 z2 z3), partialsmall
scalar rc_psmall = _rc
capture ivreg2 y x1 x2 (xe1 = z1 z2 z3), coeflegend
scalar rc_coefl = _rc
"#
    );
    let case = DiffCase::new("matrix_estimates_callee_ivreg2_first", script)
        .require_scalars(scalars(&[
            "sf_arf",
            "sf_sstat",
            "sf_feq",
            "sf_estvar",
            "a_samp",
            "a_N",
            "a_rmse",
            "a_dfr",
            "a_dfm",
            "a_keq",
            "a_model",
            "a_cmd",
            "a_depvar",
            "a_hac",
            "a_et",
            "a_name",
            "c_vce",
            "c_vcetype",
            "c_clustvar",
            "c_Nclust",
            "c_dfr",
            "c_hac",
            "r_hac",
            "r_vce",
            "r_dfr",
            "q2_feq",
            "fs_feq",
            "fs_archi2",
            "sp_feq",
            "sp_rc_q",
            "sp_rc_x1",
            "sp_rc_x2",
            "ff_arf",
            "ff_arfp",
            "ff_archi2p",
            "ff_ardf",
            "ff_ardf_r",
            "ff_sstat",
            "ff_sstatp",
            "ff_sstatdf",
            "rf_sstat",
            "rf_arf",
            "rc_firstx",
            "rc_firs",
            "rc_savefir",
            "rc_savefp",
            "rc_level",
            "rc_psmall",
            "rc_coefl",
        ]))
        .require_matrices([
            "sf_first", "a_b", "a_V", "cV", "rV", "sV", "q2_first", "q2_b", "fs_first", "ff_first",
            "pf_first", "rf_first", "pq_b", "pq_V",
        ])
        .require_addons(["ivreg2", "ranktest"])
        .tolerances(1e-7, 1e-7);
    run(&case);
}

#[test]
fn esttab_callee_options_match_stata() {
    let mut script = String::from(
        r#"
clear
set obs 30
gen int id = _n
gen double x1 = mod(7*_n, 11)*0.5 - 1
gen double x2 = mod(5*_n, 9)*0.25
gen byte g = mod(_n, 3) + 1
gen double long_variable_name_x = mod(_n, 5) * 0.3
label variable x1 "First regressor"
label variable x2 "Second regressor"
gen double y = 1 + x1 - 0.5*x2 + mod(_n,3) + 0.1*mod(_n*_n, 7) + 0.2*long_variable_name_x
regress y x1 x2
estimates store m1
regress y x1 x2 i.g
estimates store m2
regress y x1 long_variable_name_x i.g
estimates store m3
regress y x1 x2 long_variable_name_x
estimates store m4
"#,
    );
    let cases = [
        (
            "t1",
            r#"esttab m1 m2 using t1.tex, replace indicate("Group FE = *.g")"#,
        ),
        ("t2", "esttab m1 m2 using t2.tex, replace booktabs"),
        ("t3", "esttab m1 m2 using t3.tex, replace booktab"),
        (
            "t4",
            "esttab m1 m2 using t4.tex, replace substitute(_cons Constant)",
        ),
        (
            "t5",
            r#"esttab m1 m2 using t5.tex, replace note("My note here")"#,
        ),
        ("t6", "esttab m1 m2 using t6.tex, replace stat(N r2)"),
        ("t7", "esttab m1 m2 using t7.tex, replace nobase"),
        ("t8", "esttab m1 m4 using t8.tex, replace noabbrev"),
        ("t9", "esttab m1 m2 using t9.tex, replace f"),
        ("t10", "esttab m1 m2 using t10.tex, replace l"),
        ("t11", "esttab m1 using t11.tex, replace"),
        ("t11b", "esttab m2 using t11.tex, append"),
        (
            "t12",
            r#"esttab m2 m3 using t12.tex, replace indicate("Group FE = *.g" "Long = long_variable_name_x") booktabs"#,
        ),
        (
            "t13",
            r#"esttab m1 m2 using t13.tex, replace addnotes("Extra 1" "Extra 2") note("Main")"#,
        ),
        (
            "t14",
            "esttab m1 m2 using t14.tex, replace indicate(Group FE = *.g, labels(Y N))",
        ),
        (
            "t15",
            r"esttab m1 m2 using t15.tex, replace substitute(\_ _ {l} {c})",
        ),
        (
            "t16",
            "esttab m1 m2 using t16.csv, replace stat(N r2) nobase",
        ),
        ("t17", "esttab m1 m3 using t17.csv, replace noabbrev"),
        ("t18", "esttab m1 using t18.csv, replace"),
        ("t18b", "esttab m2 using t18.csv, append"),
        ("t22", "esttab m1 m2 using t22.tex, append"),
        ("t23", "esttab m1 m2 using t23.tex, replace append"),
        (
            "t24",
            r#"esttab m1 m2 using t24.tex, replace indicate("FE = 2.g")"#,
        ),
        (
            "t25",
            r#"esttab m1 m2 using t25.tex, replace indicate("FE = nosuch")"#,
        ),
        ("t26", "esttab m1 m3 using t26.txt, replace"),
        ("t27", "esttab m1 m3 using t27.txt, replace noabbrev"),
        (
            "t28",
            r#"esttab m1 m2 using t28.tex, replace addnotes("Only add")"#,
        ),
        ("t29", "esttab m1 m4 using t29.tex, replace"),
        ("t30", "esttab m1 m3 using t30.csv, replace"),
        (
            "t31",
            "esttab m1 m2 using t31.txt, replace nobase stat(N r2)",
        ),
        ("t32", "esttab m1 using t32.txt, replace"),
        ("t32b", "esttab m2 using t32.txt, append"),
        (
            "t33",
            "esttab m1 m2 using t33.tex, replace l nobase booktabs f",
        ),
        (
            "t34",
            r#"esttab m1 m2 using t34.tex, replace nostar addnotes("A") note("B")"#,
        ),
    ];
    let mut keys = Vec::new();
    let mut files: Vec<String> = Vec::new();
    for (tag, cmd) in cases {
        script.push_str(&format!("capture noisily {cmd}\nscalar rc_{tag} = _rc\n"));
        keys.push(format!("scalar(rc_{tag})"));
        let file = cmd
            .split("using ")
            .nth(1)
            .and_then(|rest| rest.split(',').next())
            .expect("using file")
            .trim()
            .to_string();
        if !files.contains(&file) && tag != "t23" && tag != "t25" {
            files.push(file);
        }
    }
    let case = DiffCase::new("matrix_estimates_callee_esttab", script)
        .require_scalars(keys)
        .require_addons(["estout"])
        .capture_output_files(files);
    run(&case);
}
