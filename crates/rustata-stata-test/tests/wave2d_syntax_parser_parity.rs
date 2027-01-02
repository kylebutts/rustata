//! Clean-room synthetic differential parity tests:
//! - `unopvarlist` (`unopvar`..`unopvarlist`) + `fvrevar, list` exact `(ts, var)` dedup and
//!   two-bucket ordering + `fvexpand` dotted/numeric-`i` operator forms (`L.c.x`, `L.i.g`,
//!   `i.L.g`, `i1.g`, `l2c.x`, `L0.x`) + `unabcmd unopvar`
//! - Unspaced `if` qualifiers (`if(...)`, `if!`, `if"`, ``if`"..."'``, `if-`, `if[...]`,
//!   `[aw=w]if(...)`, `[aw=w]in ...`, `(x = z)if ...`) and trailing-comma options
//!   (`reg y x, robust,`, `reg y x, vce(robust),`, `reg y x, ,`, `prog x, opt(val),`)
//! - `twoway` `|| if`/`|| in`, empty `yaxis()`/`xaxis()`, empty `name()`/`name(, replace)`
//! - `xi` parenthesized/option-nested expansion, prefix-collision `free_separator`, standalone
//!   non-`i.` tolerance & `i.a|i.b` `r(198)` rejection
//! - `inspect` (`ins`..`inspect`) full `r()` scalar parity (`N`, `N_neg`, `N_negint`, `N_0`,
//!   `N_pos`, `N_posint`, `N_unique` 99/100 cutoff, `N_undoc`, strings, 0-obs, 0-vars, `r(101)`).

use rustata_kernel::{RestrictionKind, SourceContext, StataParser};
use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env, scalar_key};

fn run_wave2d(case: &DiffCase) {
    let store = GoldenStore::workspace_default();
    // On a loaded host, starting Stata with its add-ons can take longer than the default 30 s.
    let case = case.clone().timeout_secs(120);
    run_case_from_env(&case, &store).expect("wave2d differential execution");
}

#[test]
fn wave2d_m1_unopvarlist_and_fvrevar_list_parity() {
    let script = r#"
clear all
set obs 12
gen double x = _n
gen double y = 2 * _n + 1
gen double nf = _n + 0.5
gen int g = mod(_n, 3)
gen int h = mod(_n, 2)
gen int g23 = cond(_n <= 6, 2, 3)
gen str4 s = "ab"
gen int t = _n
tsset t

* 1. Abbreviation + unabcmd
unabcmd unopvar
scalar unab_unop_ok = ("`r(cmd)'" == "unopvarlist")
capture unopvar x y
scalar rc_abbrev7 = _rc
scalar vl_abbrev7_ok = ("`r(varlist)'" == "x y")
capture unopva x y
scalar rc_abbrev6 = _rc

* 2. Core unopvarlist vs fvrevar, list exact parity across TS & FV combinations
unopvarlist c.g i.g
local u1 "`r(varlist)'"
fvrevar c.g i.g, list
scalar eq_cg_ig = ("`u1'" == "g g" & "`u1'" == "`r(varlist)'")

unopvarlist i.g c.g
local u2 "`r(varlist)'"
fvrevar i.g c.g, list
scalar eq_ig_cg = ("`u2'" == "g g" & "`u2'" == "`r(varlist)'")

unopvarlist i.g L.g
local u3 "`r(varlist)'"
fvrevar i.g L.g, list
scalar eq_ig_Lg = ("`u3'" == "g g" & "`u3'" == "`r(varlist)'")

unopvarlist L.x x L.x
local u4 "`r(varlist)'"
fvrevar L.x x L.x, list
scalar eq_Lx_x_Lx = ("`u4'" == "x x" & "`u4'" == "`r(varlist)'")

unopvarlist L.x L2.x D.x
local u5 "`r(varlist)'"
fvrevar L.x L2.x D.x, list
scalar eq_Lx_L2x_Dx = ("`u5'" == "x x x" & "`u5'" == "`r(varlist)'")

unopvarlist L(1/3).x
local u6 "`r(varlist)'"
fvrevar L(1/3).x, list
scalar eq_L13 = ("`u6'" == "x x x" & "`u6'" == "`r(varlist)'")

unopvarlist c.L.x#i.g L.x
local u7 "`r(varlist)'"
fvrevar c.L.x#i.g L.x, list
scalar eq_cLx_ig_Lx = ("`u7'" == "x g" & "`u7'" == "`r(varlist)'")

unopvarlist c.L.x#i.g x
local u8 "`r(varlist)'"
fvrevar c.L.x#i.g x, list
scalar eq_cLx_ig_x = ("`u8'" == "x x g" & "`u8'" == "`r(varlist)'")

unopvarlist i.g i.L.g
local u9 "`r(varlist)'"
fvrevar i.g i.L.g, list
scalar eq_ig_iLg = ("`u9'" == "g g" & "`u9'" == "`r(varlist)'")

unopvarlist l1.x L.x L0.x x
local u10 "`r(varlist)'"
fvrevar l1.x L.x L0.x x, list
scalar eq_norm_ts = ("`u10'" == "x x" & "`u10'" == "`r(varlist)'")

* 3. Dotted & numeric-i operator forms in unopvarlist + fvexpand
unopvarlist i1.g L.c.x l2c.x L.i.g i.L.g
scalar vl_ops_ok = ("`r(varlist)'" == "x x g g")

fvexpand i1.g23
scalar fvexp_i1_abs = ("`r(varlist)'" == "1o.g23")
fvexpand i2.g23
scalar fvexp_i2_pres = ("`r(varlist)'" == "2.g23")
fvexpand L.c.x
scalar fvexp_Lcx = ("`r(varlist)'" == "L.x")
fvexpand l2c.x
scalar fvexp_l2cx = ("`r(varlist)'" == "L2.x")
fvexpand L.i.g
scalar fvexp_Lig = ("`r(varlist)'" == "0bL.g 1L.g 2L.g")

* 4. Non-integer factor var, string vars, empty varlist, qualifiers, options, tsset unset, 0 obs
capture unopvarlist i.nf
scalar rc_nonint = _rc
scalar vl_nonint_ok = ("`r(varlist)'" == "nf")

capture fvrevar i.nf, list
scalar rc_fv_nonint = _rc
scalar vl_fv_nonint_ok = ("`r(varlist)'" == "nf")

capture unopvarlist s x c.s#c.x o.s
scalar rc_str_ok = _rc
scalar vl_str_ok = ("`r(varlist)'" == "s x")

capture unopvarlist i.s
scalar rc_i_str = _rc
capture unopvarlist L.s
scalar rc_L_str = _rc
capture fvrevar L.s, list
scalar rc_fv_L_str = _rc

summarize x
unopvarlist
local rmacs : r(macros)
local rscals : r(scalars)
scalar empty_clears_r = ("`rmacs'" == "" & "`rscals'" == "")

capture unopvarlist x in 1/5
scalar rc_in_ok = _rc
capture unopvarlist x in 100/200
scalar rc_in_oor = _rc
capture unopvarlist x if x > 2
scalar rc_if_err = _rc
capture unopvarlist x [aw=x]
scalar rc_wt_err = _rc
capture unopvarlist x, badopt
scalar rc_opt_err = _rc
capture unopvarlist x,
scalar rc_trail_comma = _rc

tsset, clear
capture unopvarlist L.x
scalar rc_ts_unset = _rc

preserve
clear
set obs 0
gen double a = .
gen int b = .
capture unopvarlist a i.b
scalar rc_zero_obs = _rc
scalar vl_zero_obs_ok = ("`r(varlist)'" == "a b")
restore
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m1_unopvarlist_and_fvrevar_list", script).require_scalars([
        scalar_key::scalar("unab_unop_ok"),
        scalar_key::scalar("rc_abbrev7"),
        scalar_key::scalar("vl_abbrev7_ok"),
        scalar_key::scalar("rc_abbrev6"),
        scalar_key::scalar("eq_cg_ig"),
        scalar_key::scalar("eq_ig_cg"),
        scalar_key::scalar("eq_ig_Lg"),
        scalar_key::scalar("eq_Lx_x_Lx"),
        scalar_key::scalar("eq_Lx_L2x_Dx"),
        scalar_key::scalar("eq_L13"),
        scalar_key::scalar("eq_cLx_ig_Lx"),
        scalar_key::scalar("eq_cLx_ig_x"),
        scalar_key::scalar("eq_ig_iLg"),
        scalar_key::scalar("eq_norm_ts"),
        scalar_key::scalar("vl_ops_ok"),
        scalar_key::scalar("fvexp_i1_abs"),
        scalar_key::scalar("fvexp_i2_pres"),
        scalar_key::scalar("fvexp_Lcx"),
        scalar_key::scalar("fvexp_l2cx"),
        scalar_key::scalar("fvexp_Lig"),
        scalar_key::scalar("rc_nonint"),
        scalar_key::scalar("vl_nonint_ok"),
        scalar_key::scalar("rc_fv_nonint"),
        scalar_key::scalar("vl_fv_nonint_ok"),
        scalar_key::scalar("rc_str_ok"),
        scalar_key::scalar("vl_str_ok"),
        scalar_key::scalar("rc_i_str"),
        scalar_key::scalar("rc_L_str"),
        scalar_key::scalar("rc_fv_L_str"),
        scalar_key::scalar("empty_clears_r"),
        scalar_key::scalar("rc_in_ok"),
        scalar_key::scalar("rc_in_oor"),
        scalar_key::scalar("rc_if_err"),
        scalar_key::scalar("rc_wt_err"),
        scalar_key::scalar("rc_opt_err"),
        scalar_key::scalar("rc_trail_comma"),
        scalar_key::scalar("rc_ts_unset"),
        scalar_key::scalar("rc_zero_obs"),
        scalar_key::scalar("vl_zero_obs_ok"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m1_if_nospace_and_trailing_commas_parity() {
    let script = r#"
clear all
set obs 20
gen double z = _n
gen double x = z + mod(_n, 3)
gen double y = 2 * x + mod(_n, 5)
gen int g = mod(_n, 3)

* 1. Unspaced `if` forms across commands
count if(z>10)
scalar n_if_paren = r(N)
count if!missing(z)
scalar n_if_bang = r(N)
count if"a"=="a"
scalar n_if_dquote = r(N)
count if`"a"'=="a"
scalar n_if_cquote = r(N)
count if-z<-15
scalar n_if_minus = r(N)
count if[z>12]
scalar n_if_bracket = r(N)
count if(z>5)&(z<16)
scalar n_if_compound = r(N)
count if(z>10) in 1/15
scalar n_if_then_in = r(N)
count in 1/15 if(z>10)
scalar n_in_then_if = r(N)

summarize x if(z>10)
scalar sum_if_paren_n = r(N)
regress y x if(z>10)
scalar reg_if_paren_n = e(N)
gen double flag = 1 if(z>10)
replace flag = 2 if(z>15)
count if flag == 2
scalar rep_if_paren_n = r(N)

* Weight bracket & closing paren boundaries before if/in
summarize y [aw=z]if(z>10)
scalar wt_if_nospace_n = r(N)
summarize y [aw=z]if z>10
scalar wt_if_space_n = r(N)
summarize y [aw=z]in 1/8
scalar wt_in_nospace_n = r(N)
ivregress 2sls y (x = z)if y>10
scalar iv_rparen_if_sp_n = e(N)

* Negative checks matching Stata 19.5
capture count if~missing(z)
scalar rc_if_tilde = _rc
capture summarize x if~missing(z)
scalar rc_sum_if_tilde = _rc
capture summarize x in1/5
scalar rc_in_nospace = _rc

* 2. Trailing commas in options (accepted) vs non-trailing extra commas (r(198))
capture regress y x, robust,
scalar rc_reg_trail = _rc
capture regress y x, vce(robust),
scalar rc_reg_vce_trail = _rc
capture regress y x, robust , ,
scalar rc_reg_dbl_trail = _rc
capture regress y x, ,
scalar rc_reg_only_commas = _rc
capture summarize x, detail,
scalar rc_sum_trail = _rc
capture tabulate g, nolabel,
scalar rc_tab_trail = _rc
capture regress y x, , robust
scalar rc_reg_lead_comma = _rc
capture regress y x, vce(robust), level(90)
scalar rc_reg_mid_comma = _rc

program define _w2d_opt_prog, rclass
    syntax varlist [, Foo Bar(str)]
    return local foo "`foo'"
    return local bar "`bar'"
end
capture _w2d_opt_prog x, foo,
scalar rc_prog_trail = _rc
scalar prog_foo_ok = ("`r(foo)'" == "foo")
capture _w2d_opt_prog x, bar(hello),
scalar rc_prog_arg_trail = _rc
scalar prog_bar_ok = ("`r(bar)'" == "hello")
capture _w2d_opt_prog x, foo, bar(hello)
scalar rc_prog_mid_comma = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m1_if_nospace_and_trailing_commas", script).require_scalars([
        scalar_key::scalar("n_if_paren"),
        scalar_key::scalar("n_if_bang"),
        scalar_key::scalar("n_if_dquote"),
        scalar_key::scalar("n_if_cquote"),
        scalar_key::scalar("n_if_minus"),
        scalar_key::scalar("n_if_bracket"),
        scalar_key::scalar("n_if_compound"),
        scalar_key::scalar("n_if_then_in"),
        scalar_key::scalar("n_in_then_if"),
        scalar_key::scalar("sum_if_paren_n"),
        scalar_key::scalar("reg_if_paren_n"),
        scalar_key::scalar("rep_if_paren_n"),
        scalar_key::scalar("wt_if_nospace_n"),
        scalar_key::scalar("wt_if_space_n"),
        scalar_key::scalar("wt_in_nospace_n"),
        scalar_key::scalar("iv_rparen_if_sp_n"),
        scalar_key::scalar("rc_if_tilde"),
        scalar_key::scalar("rc_sum_if_tilde"),
        scalar_key::scalar("rc_in_nospace"),
        scalar_key::scalar("rc_reg_trail"),
        scalar_key::scalar("rc_reg_vce_trail"),
        scalar_key::scalar("rc_reg_dbl_trail"),
        scalar_key::scalar("rc_reg_only_commas"),
        scalar_key::scalar("rc_sum_trail"),
        scalar_key::scalar("rc_tab_trail"),
        scalar_key::scalar("rc_reg_lead_comma"),
        scalar_key::scalar("rc_reg_mid_comma"),
        scalar_key::scalar("rc_prog_trail"),
        scalar_key::scalar("prog_foo_ok"),
        scalar_key::scalar("rc_prog_arg_trail"),
        scalar_key::scalar("prog_bar_ok"),
        scalar_key::scalar("rc_prog_mid_comma"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m1_graphics_xi_and_inspect_parity() {
    let script = r#"
clear all
set obs 12
gen double x = _n
gen double y = 2 * _n + mod(_n, 3)
gen int a = mod(_n, 3)
gen int b = mod(_n, 2)
gen int c1 = 1

* 1. twoway || if / || in, empty yaxis()/xaxis(), empty name()/name(, replace), trailing comma
capture twoway (scatter y x) || if x > 3, nodraw
scalar rc_tw_pipes_if = _rc
capture twoway scatter y x || line y x || if(x>3), yline(5) nodraw
scalar rc_tw_noparen_pipes_if = _rc
capture twoway (scatter y x) || in 1/6, nodraw
scalar rc_tw_pipes_in = _rc
capture twoway (scatter y x, yaxis()), nodraw
scalar rc_tw_yaxis_empty = _rc
capture twoway (scatter y x, xaxis()), nodraw
scalar rc_tw_xaxis_empty = _rc
capture twoway (scatter y x, yaxis), nodraw
scalar rc_tw_yaxis_bare = _rc
capture twoway (scatter y x, xaxis), nodraw
scalar rc_tw_xaxis_bare = _rc
capture twoway (scatter y x, yaxis(1, foo)), nodraw
scalar rc_tw_yaxis_sub = _rc
capture twoway (scatter y x, yaxis(1,2)), nodraw
scalar rc_tw_yaxis_comma = _rc
capture twoway (scatter y x, yaxis(1, 2)), nodraw
scalar rc_tw_yaxis_comma_sp = _rc
capture twoway (scatter y x, yaxis(1,)), nodraw
scalar rc_tw_yaxis_comma_tr = _rc
capture twoway (scatter y x, xaxis(1,2)), nodraw
scalar rc_tw_xaxis_comma = _rc
capture scatter y x, xaxis(1 , 2) nodraw
scalar rc_sc_xaxis_comma = _rc
capture line y x, yaxis(1,2) nodraw
scalar rc_ln_yaxis_comma = _rc
capture twoway (scatter y x, yaxis(,)), nodraw
scalar rc_tw_yaxis_only_comma = _rc
capture twoway (scatter y x, xaxis(,)), nodraw
scalar rc_tw_xaxis_only_comma = _rc
capture twoway (scatter y x, yaxis(,1)), nodraw
scalar rc_tw_yaxis_lead_comma = _rc
capture twoway (scatter y x, yaxis(1,,2)), nodraw
scalar rc_tw_yaxis_dbl_comma = _rc
capture twoway (scatter y x, xaxis(1, foo)), nodraw
scalar rc_tw_xaxis_foo = _rc
capture twoway scatter y x, name(, replace) nodraw
scalar rc_tw_name_empty_rep = _rc
capture twoway scatter y x, name() nodraw
scalar rc_tw_name_empty = _rc
capture twoway scatter y x, name(, bogus) nodraw
scalar rc_tw_name_bogus = _rc
capture twoway scatter y x, name nodraw
scalar rc_tw_name_bare = _rc
capture twoway scatter y x, title("hello",) nodraw,
scalar rc_tw_trail_comma = _rc

* 2. xi inside parens, inside options, prefix collision, 1-level, standalone tolerance
program define _w2d_echo_xi, rclass
    return local raw `"`0'"'
end

capture xi: _w2d_echo_xi y (x = i.a)
scalar rc_xi_paren = _rc
scalar xi_paren_raw_ok = (`"`r(raw)'"' == "y (x = _Ia_*)")

capture xi: _w2d_echo_xi y (x = i.a*i.b)
scalar rc_xi_paren_inter = _rc
scalar xi_paren_inter_ok = (`"`r(raw)'"' == "y (x = _Ia_* _Ib_* _IaXb_*)")

capture xi: _w2d_echo_xi y i.a, opt(i.b)
scalar rc_xi_in_opt = _rc
scalar xi_in_opt_ok = (`"`r(raw)'"' == "y _Ia_*, opt(_Ib_*)")

capture xi: _w2d_echo_xi y i.c1
scalar rc_xi_const = _rc
scalar xi_const_ok = (strtrim(`"`r(raw)'"') == "y")
capture xi: _w2d_echo_xi y i.c1 x
scalar rc_xi_const_mid = _rc
scalar xi_const_mid_ok = (stritrim(`"`r(raw)'"') == "y x")

gen int _Ia_extra = 99
capture xi: _w2d_echo_xi y i.a
scalar rc_xi_coll = _rc
scalar xi_coll_ok = (`"`r(raw)'"' == "y _Iaa*")
capture confirm variable _Iaa1 _Iaa2
scalar rc_xi_coll_vars = _rc
drop _Ia_extra

capture xi i.a * i.b
scalar rc_xi_spaced_star = _rc
capture xi i.a|i.b
scalar rc_xi_pipe_cat = _rc
capture xi: ivregress 2sls y (x = i.a)
scalar rc_xi_ivreg = _rc
scalar xi_ivreg_n = e(N)

* 3. inspect (min abbrev `ins`)
clear
set obs 10
gen double z = .
replace z = -3 in 1
replace z = -2.5 in 2
replace z = -1 in 3
replace z = 0 in 4
replace z = 0 in 5
replace z = 1.5 in 6
replace z = 2 in 7
replace z = 2 in 8
replace z = .a in 9
replace z = . in 10
ins z
scalar insp_N = r(N)
scalar insp_neg = r(N_neg)
scalar insp_negint = r(N_negint)
scalar insp_0 = r(N_0)
scalar insp_pos = r(N_pos)
scalar insp_posint = r(N_posint)
scalar insp_uniq = r(N_unique)
scalar insp_undoc_miss = missing(r(N_undoc))

gen double lv = 1.5
replace lv = 1 in 1/3
label define lvlbl 1 "one"
label values lv lvlbl
inspect lv
scalar insp_lbl_undoc = r(N_undoc)

gen str4 sv = "ab"
inspect sv
scalar insp_str_N = r(N)
scalar insp_str_uniq = r(N_unique)
scalar insp_str_undoc_miss = missing(r(N_undoc))

capture inspect z, bogus
scalar rc_insp_opt = _rc
capture inspect z,
scalar rc_insp_comma = _rc
capture in z
scalar rc_insp_abbrev2 = _rc

clear
set obs 100
gen double v99 = cond(_n <= 99, _n, 99)
gen double v100 = _n
inspect v99
scalar insp_99_uniq = r(N_unique)
inspect v100
scalar insp_100_miss = missing(r(N_unique))

clear
set obs 300
gen long ymd = 20240101 + mod(_n - 1, 31)
inspect ymd
scalar insp_ymd_uniq = r(N_unique)
scalar insp_ymd_posint = r(N_posint)

gen double big20 = 20000000 + mod(_n - 1, 150)
inspect big20
scalar insp_big20_uniq = r(N_unique)

gen double pos_edge = cond(_n <= 150, 2147483647, 2147483648)
inspect pos_edge
scalar insp_pos_edge_pos = r(N_pos)
scalar insp_pos_edge_posint = r(N_posint)
scalar insp_pos_edge_uniq = r(N_unique)

gen double neg_edge = cond(_n <= 150, -2147483647, -2147483648)
inspect neg_edge
scalar insp_neg_edge_neg = r(N_neg)
scalar insp_neg_edge_negint = r(N_negint)
scalar insp_neg_edge_uniq = r(N_unique)

gen double subn = cond(_n <= 150, 1e-50, -1e-50)
inspect subn
scalar insp_subn_uniq = r(N_unique)

gen double huge = cond(_n <= 150, 1e40, 2e40)
inspect huge
scalar insp_huge_posint = r(N_posint)
scalar insp_huge_uniq = r(N_unique)

summarize ymd
local prev_n = r(N)
preserve
clear
inspect
scalar insp_0vars_keeps_r = (r(N) == `prev_n')
restore
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m1_graphics_xi_and_inspect", script).require_scalars([
        scalar_key::scalar("rc_tw_pipes_if"),
        scalar_key::scalar("rc_tw_noparen_pipes_if"),
        scalar_key::scalar("rc_tw_pipes_in"),
        scalar_key::scalar("rc_tw_yaxis_empty"),
        scalar_key::scalar("rc_tw_xaxis_empty"),
        scalar_key::scalar("rc_tw_yaxis_bare"),
        scalar_key::scalar("rc_tw_xaxis_bare"),
        scalar_key::scalar("rc_tw_yaxis_sub"),
        scalar_key::scalar("rc_tw_yaxis_comma"),
        scalar_key::scalar("rc_tw_yaxis_comma_sp"),
        scalar_key::scalar("rc_tw_yaxis_comma_tr"),
        scalar_key::scalar("rc_tw_xaxis_comma"),
        scalar_key::scalar("rc_sc_xaxis_comma"),
        scalar_key::scalar("rc_ln_yaxis_comma"),
        scalar_key::scalar("rc_tw_yaxis_only_comma"),
        scalar_key::scalar("rc_tw_xaxis_only_comma"),
        scalar_key::scalar("rc_tw_yaxis_lead_comma"),
        scalar_key::scalar("rc_tw_yaxis_dbl_comma"),
        scalar_key::scalar("rc_tw_xaxis_foo"),
        scalar_key::scalar("rc_tw_name_empty_rep"),
        scalar_key::scalar("rc_tw_name_empty"),
        scalar_key::scalar("rc_tw_name_bogus"),
        scalar_key::scalar("rc_tw_name_bare"),
        scalar_key::scalar("rc_tw_trail_comma"),
        scalar_key::scalar("rc_xi_paren"),
        scalar_key::scalar("xi_paren_raw_ok"),
        scalar_key::scalar("rc_xi_paren_inter"),
        scalar_key::scalar("xi_paren_inter_ok"),
        scalar_key::scalar("rc_xi_in_opt"),
        scalar_key::scalar("xi_in_opt_ok"),
        scalar_key::scalar("rc_xi_const"),
        scalar_key::scalar("xi_const_ok"),
        scalar_key::scalar("rc_xi_const_mid"),
        scalar_key::scalar("xi_const_mid_ok"),
        scalar_key::scalar("rc_xi_coll"),
        scalar_key::scalar("xi_coll_ok"),
        scalar_key::scalar("rc_xi_coll_vars"),
        scalar_key::scalar("rc_xi_spaced_star"),
        scalar_key::scalar("rc_xi_pipe_cat"),
        scalar_key::scalar("rc_xi_ivreg"),
        scalar_key::scalar("xi_ivreg_n"),
        scalar_key::scalar("insp_N"),
        scalar_key::scalar("insp_neg"),
        scalar_key::scalar("insp_negint"),
        scalar_key::scalar("insp_0"),
        scalar_key::scalar("insp_pos"),
        scalar_key::scalar("insp_posint"),
        scalar_key::scalar("insp_uniq"),
        scalar_key::scalar("insp_undoc_miss"),
        scalar_key::scalar("insp_lbl_undoc"),
        scalar_key::scalar("insp_str_N"),
        scalar_key::scalar("insp_str_uniq"),
        scalar_key::scalar("insp_str_undoc_miss"),
        scalar_key::scalar("rc_insp_opt"),
        scalar_key::scalar("rc_insp_comma"),
        scalar_key::scalar("rc_insp_abbrev2"),
        scalar_key::scalar("insp_99_uniq"),
        scalar_key::scalar("insp_100_miss"),
        scalar_key::scalar("insp_ymd_uniq"),
        scalar_key::scalar("insp_ymd_posint"),
        scalar_key::scalar("insp_big20_uniq"),
        scalar_key::scalar("insp_pos_edge_pos"),
        scalar_key::scalar("insp_pos_edge_posint"),
        scalar_key::scalar("insp_pos_edge_uniq"),
        scalar_key::scalar("insp_neg_edge_neg"),
        scalar_key::scalar("insp_neg_edge_negint"),
        scalar_key::scalar("insp_neg_edge_uniq"),
        scalar_key::scalar("insp_subn_uniq"),
        scalar_key::scalar("insp_huge_posint"),
        scalar_key::scalar("insp_huge_uniq"),
        scalar_key::scalar("insp_0vars_keeps_r"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m1_xi_absorb_wildcards_parity() {
    let script = r#"
clear all
set obs 60
gen int id = ceil(_n / 6)
gen int t = mod(_n - 1, 6) + 1
gen int a = mod(_n, 3)
gen double z = sin(_n * 0.7) + 0.3 * cos(_n * 1.3)
gen double x = 0.7 * z + 0.5 * id + 0.4 * cos(_n * 0.9)
gen double y = 1.5 * x + 0.8 * id + 0.3 * t + 0.4 * a + 0.6 * sin(_n * 1.7)
gen int cnt = floor(abs(y)) + 1

* 1. xi: reghdfe with absorb(i.id) and clustered SEs (verifies _b[x], _se[x], e(df_a))
capture xi: reghdfe y x i.a, absorb(i.id) vce(cluster id)
scalar rc_xi_hdfe = _rc
scalar b_xi_hdfe = _b[x]
scalar se_xi_hdfe = _se[x]
scalar dfa_xi_hdfe = e(df_a)

* 2. quietly xi: reghdfe with two absorbed xi factors + clustered SEs
capture quietly xi: reghdfe y x, absorb(i.id i.t) vce(cluster id)
scalar rc_qxi_hdfe2 = _rc
scalar b_qxi_hdfe2 = _b[x]
scalar se_qxi_hdfe2 = _se[x]
scalar dfa_qxi_hdfe2 = e(df_a)

* 3. xi, noomit: reghdfe
capture xi, noomit: reghdfe y x i.a, absorb(i.id) vce(cluster id)
scalar rc_xi_noomit = _rc
scalar b_xi_noomit = _b[x]
scalar se_xi_noomit = _se[x]
scalar dfa_xi_noomit = e(df_a)

* 4. eststo: xi: and xi: eststo:
eststo clear
capture eststo m1: xi: reghdfe y x i.a, absorb(i.id) vce(cluster id)
scalar rc_eststo_xi = _rc
scalar se_eststo_xi = _se[x]
scalar dfa_eststo_xi = e(df_a)
capture xi: eststo m2: reghdfe y x i.a, absorb(i.id) vce(cluster id)
scalar rc_xi_eststo = _rc
scalar se_xi_eststo = _se[x]
scalar dfa_xi_eststo = e(df_a)

* 5. xi: ivreghdfe and xi: ppmlhdfe with absorb(i.id)
capture xi: ivreghdfe y (x = z) i.a, absorb(i.id)
scalar rc_xi_iv = _rc
scalar b_xi_iv = _b[x]
scalar se_xi_iv = _se[x]
scalar dfa_xi_iv = e(df_a)

capture xi: ppmlhdfe cnt x, absorb(i.id)
scalar rc_xi_ppml = _rc
scalar b_xi_ppml = _b[x]
scalar se_xi_ppml = _se[x]
scalar dfa_xi_ppml = e(df_a)

* 6. Direct wildcard / ? / range / i.wildcard in absorb()
capture reghdfe y x, absorb(_Iid_*) vce(cluster id)
scalar rc_abs_star = _rc
scalar se_abs_star = _se[x]
scalar dfa_abs_star = e(df_a)

capture reghdfe y x, absorb(i._Iid_*)
scalar rc_abs_istar = _rc
scalar dfa_abs_istar = e(df_a)

capture reghdfe y x, absorb(_Iid_?)
scalar rc_abs_qmark = _rc
scalar dfa_abs_qmark = e(df_a)

capture reghdfe y x, absorb(_Iid_2-_Iid_5)
scalar rc_abs_range = _rc
scalar dfa_abs_range = e(df_a)

* 7. Named fixed-effect targets with xi: and direct wildcards/ranges (P1-1 R2)
capture xi: reghdfe y x, absorb(fe1=i.a)
scalar rc_named_hdfe = _rc
scalar b_named_hdfe = _b[x]
scalar se_named_hdfe = _se[x]
scalar dfa_named_hdfe = e(df_a)
scalar nhdfe_named_hdfe = e(N_hdfe)
quietly summarize fe1
scalar fe1_hdfe_n = r(N)
scalar fe1_hdfe_mean = r(mean)
scalar fe1_hdfe_sd = r(sd)
drop fe1

capture xi: reghdfe y x, absorb(fe1=i.id fe2=i.t) vce(cluster id)
scalar rc_named_hdfe2 = _rc
scalar b_named_hdfe2 = _b[x]
scalar se_named_hdfe2 = _se[x]
scalar dfa_named_hdfe2 = e(df_a)
scalar nhdfe_named_hdfe2 = e(N_hdfe)
quietly summarize fe1
scalar fe1_hdfe2_sd = r(sd)
quietly summarize fe2
scalar fe2_hdfe2_sd = r(sd)
drop fe1 fe2

capture xi: ivreghdfe y (x = z), absorb(fe1=i.a)
scalar rc_named_iv = _rc
scalar b_named_iv = _b[x]
scalar se_named_iv = _se[x]
scalar dfa_named_iv = e(df_a)
scalar nhdfe_named_iv = e(N_hdfe)
quietly summarize fe1
scalar fe1_iv_sd = r(sd)
drop fe1

capture xi: ppmlhdfe cnt x, absorb(fe1=i.a)
scalar rc_named_ppml = _rc
scalar b_named_ppml = _b[x]
scalar se_named_ppml = _se[x]
scalar dfa_named_ppml = e(df_a)
scalar nhdfe_named_ppml = e(N_hdfe)
quietly summarize fe1
scalar fe1_ppml_sd = r(sd)
drop fe1

capture reghdfe y x, absorb(fe1=i._Ia_*)
scalar rc_named_istar = _rc
quietly summarize fe1
scalar fe1_istar_sd = r(sd)
drop fe1

quietly xi i.id
capture reghdfe y x, absorb(fe1=_Iid_2-_Iid_5)
scalar rc_named_range = _rc
scalar dfa_named_range = e(df_a)
quietly summarize fe1
scalar fe1_range_sd = r(sd)
drop fe1
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m1_xi_absorb_wildcards", script)
        .require_addons([
            "reghdfe",
            "ftools",
            "ivreghdfe",
            "ivreg2",
            "ranktest",
            "ppmlhdfe",
            "estout",
        ])
        .require_scalars([
            scalar_key::scalar("rc_xi_hdfe"),
            scalar_key::scalar("b_xi_hdfe"),
            scalar_key::scalar("se_xi_hdfe"),
            scalar_key::scalar("dfa_xi_hdfe"),
            scalar_key::scalar("rc_qxi_hdfe2"),
            scalar_key::scalar("b_qxi_hdfe2"),
            scalar_key::scalar("se_qxi_hdfe2"),
            scalar_key::scalar("dfa_qxi_hdfe2"),
            scalar_key::scalar("rc_xi_noomit"),
            scalar_key::scalar("b_xi_noomit"),
            scalar_key::scalar("se_xi_noomit"),
            scalar_key::scalar("dfa_xi_noomit"),
            scalar_key::scalar("rc_eststo_xi"),
            scalar_key::scalar("se_eststo_xi"),
            scalar_key::scalar("dfa_eststo_xi"),
            scalar_key::scalar("rc_xi_eststo"),
            scalar_key::scalar("se_xi_eststo"),
            scalar_key::scalar("dfa_xi_eststo"),
            scalar_key::scalar("rc_xi_iv"),
            scalar_key::scalar("b_xi_iv"),
            scalar_key::scalar("se_xi_iv"),
            scalar_key::scalar("dfa_xi_iv"),
            scalar_key::scalar("rc_xi_ppml"),
            scalar_key::scalar("b_xi_ppml"),
            scalar_key::scalar("se_xi_ppml"),
            scalar_key::scalar("dfa_xi_ppml"),
            scalar_key::scalar("rc_abs_star"),
            scalar_key::scalar("se_abs_star"),
            scalar_key::scalar("dfa_abs_star"),
            scalar_key::scalar("rc_abs_istar"),
            scalar_key::scalar("dfa_abs_istar"),
            scalar_key::scalar("rc_abs_qmark"),
            scalar_key::scalar("dfa_abs_qmark"),
            scalar_key::scalar("rc_abs_range"),
            scalar_key::scalar("dfa_abs_range"),
            scalar_key::scalar("rc_named_hdfe"),
            scalar_key::scalar("b_named_hdfe"),
            scalar_key::scalar("se_named_hdfe"),
            scalar_key::scalar("dfa_named_hdfe"),
            scalar_key::scalar("nhdfe_named_hdfe"),
            scalar_key::scalar("fe1_hdfe_n"),
            scalar_key::scalar("fe1_hdfe_mean"),
            scalar_key::scalar("fe1_hdfe_sd"),
            scalar_key::scalar("rc_named_hdfe2"),
            scalar_key::scalar("b_named_hdfe2"),
            scalar_key::scalar("se_named_hdfe2"),
            scalar_key::scalar("dfa_named_hdfe2"),
            scalar_key::scalar("nhdfe_named_hdfe2"),
            scalar_key::scalar("fe1_hdfe2_sd"),
            scalar_key::scalar("fe2_hdfe2_sd"),
            scalar_key::scalar("rc_named_iv"),
            scalar_key::scalar("b_named_iv"),
            scalar_key::scalar("se_named_iv"),
            scalar_key::scalar("dfa_named_iv"),
            scalar_key::scalar("nhdfe_named_iv"),
            scalar_key::scalar("fe1_iv_sd"),
            scalar_key::scalar("rc_named_ppml"),
            scalar_key::scalar("b_named_ppml"),
            scalar_key::scalar("se_named_ppml"),
            scalar_key::scalar("dfa_named_ppml"),
            scalar_key::scalar("nhdfe_named_ppml"),
            scalar_key::scalar("fe1_ppml_sd"),
            scalar_key::scalar("rc_named_istar"),
            scalar_key::scalar("fe1_istar_sd"),
            scalar_key::scalar("rc_named_range"),
            scalar_key::scalar("dfa_named_range"),
            scalar_key::scalar("fe1_range_sd"),
        ])
        .tolerances(1e-5, 1e-5);
    run_wave2d(&case);
}

#[test]
fn wave2d_m1_stata_parser_attached_if_and_banner_lines() {
    let parser = StataParser;
    let src = SourceContext {
        source_path: None,
        source_name: "wave2d_parser.do".to_string(),
    };
    let script = r#"
////////// banner above program
program define _w2d_p
    display 1
end
/// banner above mata
mata
x = 1
end
/// banner above input
input a
1
end
/// banner above delimit
#delimit ;
summarize x if(x>0) in 1/5, detail;
count if!missing(x);
#delimit cr
"#;
    let parsed = parser.parse(src, script);
    assert!(
        parsed.diagnostics.is_empty(),
        "unexpected parser diagnostics: {:?}",
        parsed.diagnostics
    );
    let sum_node = parsed
        .commands
        .iter()
        .find(|n| n.command_id == "summarize")
        .expect("summarize node");
    assert_eq!(sum_node.arguments.len(), 1);
    assert_eq!(sum_node.arguments[0].text, "x");
    assert_eq!(sum_node.restrictions.len(), 2);
    assert_eq!(sum_node.restrictions[0].kind, RestrictionKind::If);
    assert_eq!(sum_node.restrictions[0].expression_text, "(x>0)");
    assert_eq!(sum_node.restrictions[1].kind, RestrictionKind::In);
    assert_eq!(sum_node.restrictions[1].expression_text, "1/5");

    let count_node = parsed
        .commands
        .iter()
        .find(|n| n.command_id == "count")
        .expect("count node");
    assert!(count_node.arguments.is_empty());
    assert_eq!(count_node.restrictions.len(), 1);
    assert_eq!(count_node.restrictions[0].kind, RestrictionKind::If);
    assert_eq!(count_node.restrictions[0].expression_text, "!missing(x)");
}

#[test]
fn wave2d_m2_marksample_fv_ts_parity() {
    let script = r#"
clear all
set obs 10
gen int id = ceil(_n / 5)
gen int yr = mod(_n - 1, 5) + 2001
xtset id yr
gen double y = _n
replace y = . in 3
gen double x = _n * 2
replace x = . in 7
gen int g = mod(_n, 3)
replace g = . in 9
gen double z1 = _n
gen double z2 = _n + 1
replace z2 = . in 2
gen str4 s = "ab"
replace s = "" in 4

program define _w2d_ms, rclass
    args vl opt
    local varlist `"`vl'"'
    capture marksample touse `opt'
    return scalar rc = _rc
    if _rc == 0 {
        quietly count if `touse'
        return scalar n = r(N)
    }
    else {
        return scalar n = -1
    }
end

* 1. Canonical fvexpand numeric levels, base/omit specs, TS+FV chains
_w2d_ms "y 2001b.yr 2002.yr"
scalar ms_num_rc = r(rc)
scalar ms_num_n = r(n)

_w2d_ms "y 0b.g 1.g 2.g"
scalar ms_lvl_rc = r(rc)
scalar ms_lvl_n = r(n)

_w2d_ms "y 1o.g bn.g ibn.g"
scalar ms_lvl2_rc = r(rc)
scalar ms_lvl2_n = r(n)

_w2d_ms "y ib(first).g"
scalar ms_ibf_rc = r(rc)
scalar ms_ibf_n = r(n)

_w2d_ms "y ib(freq).g"
scalar ms_ibfr_n = r(n)

_w2d_ms "y b(last).g"
scalar ms_bl_n = r(n)

_w2d_ms "y i(0/2).g i1.g o.x co.x c.x"
scalar ms_inuml_rc = r(rc)
scalar ms_inuml_n = r(n)

_w2d_ms "y L.i.g"
scalar ms_Lig_n = r(n)

_w2d_ms "y i.L.g"
scalar ms_iLg_n = r(n)

_w2d_ms "y L.c.x"
scalar ms_Lcx_n = r(n)

_w2d_ms "y c.L.x"
scalar ms_cLx_n = r(n)

_w2d_ms "y cL.x iL.g 0bL.g 1L.g"
scalar ms_comb_rc = r(rc)
scalar ms_comb_n = r(n)

_w2d_ms "y L(1/2).c.x"
scalar ms_L12cx_n = r(n)

_w2d_ms "y c.L(1/2).x"
scalar ms_cL12x_n = r(n)

_w2d_ms "y L(1/2).i.g"
scalar ms_L12ig_n = r(n)

_w2d_ms "y i.L(1/2).g"
scalar ms_iL12g_n = r(n)

_w2d_ms "y L.1.g"
scalar ms_L1g_n = r(n)

_w2d_ms "y L0.y"
scalar ms_L0y_n = r(n)

_w2d_ms "y L2D.y"
scalar ms_L2Dy_n = r(n)

* 2. Parenthesized groups, interactions, wildcards, ranges
_w2d_ms "y L.(y x)"
scalar ms_Lgrp_n = r(n)

_w2d_ms "y L(1/2).(y x)"
scalar ms_L12grp_n = r(n)

_w2d_ms "y i.(g yr)"
scalar ms_igrp_n = r(n)

_w2d_ms "y c.(x z1)#i.(g yr)"
scalar ms_intergrp_n = r(n)

_w2d_ms "y (x z1)#(g yr)"
scalar ms_bareinter_n = r(n)

_w2d_ms "y (x z2)"
scalar ms_paren_n = r(n)

_w2d_ms "y z*"
scalar ms_wild_n = r(n)

_w2d_ms "y z1-z2"
scalar ms_range_n = r(n)

* 3. String rules and malformed operators
_w2d_ms "y s"
scalar ms_str_n = r(n)

_w2d_ms "y s" ", strok"
scalar ms_str_ok_n = r(n)

_w2d_ms "y c.s"
scalar ms_cs_n = r(n)

_w2d_ms "y c.s" ", strok"
scalar ms_cs_ok_n = r(n)

_w2d_ms "y i.s"
scalar ms_is_rc = r(rc)

_w2d_ms "y L.s"
scalar ms_Ls_rc = r(rc)

_w2d_ms "y 1.5.g"
scalar ms_dotnum_rc = r(rc)

_w2d_ms "y .g"
scalar ms_leaddot_rc = r(rc)

_w2d_ms "y L().y"
scalar ms_badts_rc = r(rc)

_w2d_ms "L2o.z2"
scalar ms_L2oz2_rc = r(rc)
scalar ms_L2oz2_n = r(n)

_w2d_ms "y L2b.g"
scalar ms_L2bg_rc = r(rc)

_w2d_ms "y i(-1).g"
scalar ms_ineg_rc = r(rc)

_w2d_ms "y ib(#2).g"
scalar ms_ibhash_rc = r(rc)
scalar ms_ibhash_n = r(n)

* 4. markout with canonical fvexpand terms & dotted TS+FV chains
mark _mo_touse
markout _mo_touse y 2001b.yr 2002.yr L.i.g c.(x z1)#i.(g yr)
quietly count if _mo_touse
scalar mo_fvts_n = r(N)

* 5. syntax varlist(fv) vs varlist(ts) enforcement and expansion
program define _w2d_syn_fv, rclass
    syntax varlist(fv)
    return local vl "`varlist'"
end
program define _w2d_syn_ts, rclass
    syntax varlist(ts)
    return local vl "`varlist'"
end

capture _w2d_syn_fv L.x
scalar synfv_Lx_rc = _rc
capture _w2d_syn_fv c.L.x
scalar synfv_cLx_rc = _rc
capture _w2d_syn_fv L.(x y)
scalar synfv_Lgrp_rc = _rc
capture _w2d_syn_fv i.(id yr)
scalar synfv_igrp_rc = _rc
scalar synfv_igrp_ok = ("`r(vl)'" == "i.id i.yr")
capture _w2d_syn_fv (x y)
scalar synfv_paren_ok = ("`r(vl)'" == "x y")

capture _w2d_syn_ts L.(x y)
scalar synts_Lgrp_ok = ("`r(vl)'" == "L.x L.y")
capture _w2d_syn_ts L(1/2).(x y)
scalar synts_L12grp_ok = ("`r(vl)'" == "L.x L2.x L.y L2.y")
capture _w2d_syn_ts L0.y
scalar synts_L0_ok = ("`r(vl)'" == "y")
capture _w2d_syn_ts i.g
scalar synts_ig_rc = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m2_marksample_fv_ts", script).require_scalars([
        scalar_key::scalar("ms_num_rc"),
        scalar_key::scalar("ms_num_n"),
        scalar_key::scalar("ms_lvl_rc"),
        scalar_key::scalar("ms_lvl_n"),
        scalar_key::scalar("ms_lvl2_rc"),
        scalar_key::scalar("ms_lvl2_n"),
        scalar_key::scalar("ms_ibf_rc"),
        scalar_key::scalar("ms_ibf_n"),
        scalar_key::scalar("ms_ibfr_n"),
        scalar_key::scalar("ms_bl_n"),
        scalar_key::scalar("ms_inuml_rc"),
        scalar_key::scalar("ms_inuml_n"),
        scalar_key::scalar("ms_Lig_n"),
        scalar_key::scalar("ms_iLg_n"),
        scalar_key::scalar("ms_Lcx_n"),
        scalar_key::scalar("ms_cLx_n"),
        scalar_key::scalar("ms_comb_rc"),
        scalar_key::scalar("ms_comb_n"),
        scalar_key::scalar("ms_L12cx_n"),
        scalar_key::scalar("ms_cL12x_n"),
        scalar_key::scalar("ms_L12ig_n"),
        scalar_key::scalar("ms_iL12g_n"),
        scalar_key::scalar("ms_L1g_n"),
        scalar_key::scalar("ms_L0y_n"),
        scalar_key::scalar("ms_L2Dy_n"),
        scalar_key::scalar("ms_Lgrp_n"),
        scalar_key::scalar("ms_L12grp_n"),
        scalar_key::scalar("ms_igrp_n"),
        scalar_key::scalar("ms_intergrp_n"),
        scalar_key::scalar("ms_bareinter_n"),
        scalar_key::scalar("ms_paren_n"),
        scalar_key::scalar("ms_wild_n"),
        scalar_key::scalar("ms_range_n"),
        scalar_key::scalar("ms_str_n"),
        scalar_key::scalar("ms_str_ok_n"),
        scalar_key::scalar("ms_cs_n"),
        scalar_key::scalar("ms_cs_ok_n"),
        scalar_key::scalar("ms_is_rc"),
        scalar_key::scalar("ms_Ls_rc"),
        scalar_key::scalar("ms_dotnum_rc"),
        scalar_key::scalar("ms_leaddot_rc"),
        scalar_key::scalar("ms_badts_rc"),
        scalar_key::scalar("ms_L2oz2_rc"),
        scalar_key::scalar("ms_L2oz2_n"),
        scalar_key::scalar("ms_L2bg_rc"),
        scalar_key::scalar("ms_ineg_rc"),
        scalar_key::scalar("ms_ibhash_rc"),
        scalar_key::scalar("ms_ibhash_n"),
        scalar_key::scalar("mo_fvts_n"),
        scalar_key::scalar("synfv_Lx_rc"),
        scalar_key::scalar("synfv_cLx_rc"),
        scalar_key::scalar("synfv_Lgrp_rc"),
        scalar_key::scalar("synfv_igrp_rc"),
        scalar_key::scalar("synfv_igrp_ok"),
        scalar_key::scalar("synfv_paren_ok"),
        scalar_key::scalar("synts_Lgrp_ok"),
        scalar_key::scalar("synts_L12grp_ok"),
        scalar_key::scalar("synts_L0_ok"),
        scalar_key::scalar("synts_ig_rc"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m2_aie248_banners_and_program_end_parity() {
    let script = r##"
clear all

* 1. AIE-248: triple-slash banners immediately above program define, mata, input, and #delimit ;
////////// banner above program define
program define _w2d_p1, rclass
    return scalar v = 11
    /// banner before end
end
_w2d_p1
scalar aie248_prog = r(v)

   /// indented banner 1
   /// indented banner 2
/* leading block comment */ program define _w2d_p2, rclass
    /* outer
    /* inner */
    end
    */
    local s `"a " /* not comment"'
    if 1 {
        * note ///
        end
        mata: ///
            st_numscalar("_w2d_mcont", 44)
    }
    return scalar v = _w2d_mcont
end * trailing comment on end
_w2d_p2
scalar aie248_prog2 = r(v)

/// banner above mata
mata
st_numscalar("aie248_mata", 22)
end

/// banner above mata:
mata:
st_numscalar("aie248_mata_colon", 23)
end

/// banner above mata {
mata {
    st_numscalar("aie248_mata_brace", 24)
}

/// banner above input
input a ///
    b
10 100
20 200
end
scalar aie248_input_n = _N
scalar aie248_input_b2 = b[2]

/// banner above #delimit ;
#delimit ;
local dx = 30 + ///
    3;
scalar aie248_delim = `dx';
/// banner before #delimit cr
#delimit cr

* 2. #delimit ; inside program define persists after end;
program define _w2d_p_semi, rclass
    #delimit ;
    return scalar s = 55; end;
_w2d_p_semi;
scalar do_semi_persist = r(s);
#delimit cr

* 3. #delimit ; variable named `end` on continuation line, `end\n;`, `end; stmt;`,
*    `end; #delimit cr`, `stmt; triple-slash note`, and multiline comment after `end`
clear
set obs 3
gen start = 1
gen end = 5

#delimit ;
program define _w2d_var_end, rclass;
    gen dur =
        end - start;
    * star comment spanning
    end;
    return scalar ran = 1;
end;
#delimit cr
_w2d_var_end
scalar semi_var_end_ran = r(ran)
scalar semi_var_end_dur1 = dur[1]

#delimit ;
program define _w2d_end_nextline, rclass;
    return scalar v = 61;
end
;
program define _w2d_stmt_end_nextline, rclass;
    return scalar v = 62; end
;
program define _w2d_end_then_stmt, rclass;
    return scalar v = 63;
end; scalar after_end_stmt = 91;
program define _w2d_stmt_cont_end, rclass;
    return scalar v = 64; /// note after semicolon
end;
program define _w2d_end_mc_semi, rclass;
    return scalar v = 65;
end /* multi-line
comment */ ;
scalar after_end_mc_semi = 92;
program define _w2d_end_semi_mc, rclass;
    return scalar v = 66;
end; /* multi-line
comment */ scalar after_end_semi_mc = 93;
program define _w2d_oneline, rclass; return scalar v = 67; end;
program define _w2d_end_delimit_cr, rclass;
    return scalar v = 68;
end; #delimit cr
scalar after_end_delimit_cr = 94
_w2d_end_nextline
scalar r_end_nextline = r(v)
_w2d_stmt_end_nextline
scalar r_stmt_end_nextline = r(v)
_w2d_end_then_stmt
scalar r_end_then_stmt = r(v)
_w2d_stmt_cont_end
scalar r_stmt_cont_end = r(v)
_w2d_end_mc_semi
scalar r_end_mc_semi = r(v)
_w2d_end_semi_mc
scalar r_end_semi_mc = r(v)
_w2d_oneline
scalar r_oneline = r(v)
_w2d_end_delimit_cr
scalar r_end_delimit_cr = r(v)

program define _w2d_end_mc_cr, rclass
    return scalar v = 69
end /* multi-line
comment */
scalar after_end_mc_cr = 95
_w2d_end_mc_cr
scalar r_end_mc_cr = r(v)

mata { ///
    st_numscalar("aie248_mata_brace_cont", 96)
}

* 4. R3 #delimit ; wrapped string right before `end;`, `end\n;`, `#delimit cr`, and
*    `program define ...; triple-slash` / `////////` / `/* ... */` headers
#delimit ;
program define _w2d_wrap_last, rclass;
    return scalar q = 71;
    twoway scatter end start, title("First
        second") note("a
        b") nodraw;
end;
program define _w2d_wrap_after, rclass;
    local s "Alpha
        beta // literal
        /* block literal */
        end;
        #delimit cr
        omega";
    return scalar lit_ok = (strpos(`"`s'"', "// literal") > 0) & (strpos(`"`s'"', "/* block literal */") > 0) & (strpos(`"`s'"', "end;") > 0) & (strpos(`"`s'"', "#delimit cr") > 0);
    local c `"compound
        wrapped
        done"';
end;
program define _w2d_wrap_split_end, rclass;
    return scalar q = 72;
    local w "line1
        line2";
end
;
program define _w2d_wrap_delimit, rclass;
    local w "line1
        line2";
    #delimit cr
    return scalar q = 73
end
#delimit ;
program define _w2d_hdr_cont, rclass; /// returns q
return scalar q = 74;
end;
program define _w2d_hdr_banner, rclass; //////// banner
return scalar q = 75;
end;
program define _w2d_hdr_block, rclass; /* block
comment */ return scalar q = 76;
end;
program define _w2d_star_unclosed_cq, rclass;
    return scalar q = 77;
    * `"unclosed compound quote in star comment before end;
end;
* `"unclosed compound quote in top-level star comment;
scalar after_top_star_cq = 78;
#delimit cr

_w2d_wrap_last
scalar r_wrap_last = r(q)
_w2d_wrap_after
scalar r_wrap_lit = r(lit_ok)
_w2d_wrap_split_end
scalar r_wrap_split_end = r(q)
_w2d_wrap_delimit
scalar r_wrap_delimit = r(q)
_w2d_hdr_cont
scalar r_hdr_cont = r(q)
_w2d_hdr_banner
scalar r_hdr_banner = r(q)
_w2d_hdr_block
scalar r_hdr_block = r(q)
_w2d_star_unclosed_cq
scalar r_star_unclosed_cq = r(q)

* 5. Ordinary triple-slash continuation still works (not treated as banner)
local csum = 10 + ///
    /// mid-continuation banner
    5
scalar cont_sum = `csum'
* @OBSERVE
"##;

    let case = DiffCase::new("wave2d_m2_aie248_banners_and_program_end", script).require_scalars([
        scalar_key::scalar("aie248_prog"),
        scalar_key::scalar("aie248_prog2"),
        scalar_key::scalar("aie248_mata"),
        scalar_key::scalar("aie248_mata_colon"),
        scalar_key::scalar("aie248_mata_brace"),
        scalar_key::scalar("aie248_input_n"),
        scalar_key::scalar("aie248_input_b2"),
        scalar_key::scalar("aie248_delim"),
        scalar_key::scalar("do_semi_persist"),
        scalar_key::scalar("semi_var_end_ran"),
        scalar_key::scalar("semi_var_end_dur1"),
        scalar_key::scalar("r_end_nextline"),
        scalar_key::scalar("r_stmt_end_nextline"),
        scalar_key::scalar("r_end_then_stmt"),
        scalar_key::scalar("after_end_stmt"),
        scalar_key::scalar("r_stmt_cont_end"),
        scalar_key::scalar("r_end_mc_semi"),
        scalar_key::scalar("after_end_mc_semi"),
        scalar_key::scalar("r_end_semi_mc"),
        scalar_key::scalar("after_end_semi_mc"),
        scalar_key::scalar("r_oneline"),
        scalar_key::scalar("r_end_delimit_cr"),
        scalar_key::scalar("after_end_delimit_cr"),
        scalar_key::scalar("r_end_mc_cr"),
        scalar_key::scalar("after_end_mc_cr"),
        scalar_key::scalar("aie248_mata_brace_cont"),
        scalar_key::scalar("r_wrap_last"),
        scalar_key::scalar("r_wrap_lit"),
        scalar_key::scalar("r_wrap_split_end"),
        scalar_key::scalar("r_wrap_delimit"),
        scalar_key::scalar("r_hdr_cont"),
        scalar_key::scalar("r_hdr_banner"),
        scalar_key::scalar("r_hdr_block"),
        scalar_key::scalar("r_star_unclosed_cq"),
        scalar_key::scalar("after_top_star_cq"),
        scalar_key::scalar("cont_sum"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m2_ado_loader_program_end_delimit_and_mata_cont() {
    use rustata_kernel::runtime::ado_loader::parse_ado_programs;
    use rustata_kernel::session::{StataScalar, StataSession};

    let ado_src = r#"*! version 1.0
if c(stata_version) < 9 {
    exit 9
}
////////// banner above ado program
program define _w2d_ado_helper ///
    , rclass
    /* outer /* inner */ end */
    local s `"a " /* not a comment"'
    if 1 {
        * note ///
        end
        mata: ///
            st_numscalar("_w2d_ado_m", 77)
    }
    #delimit ;
    local total = 10 + _w2d_ado_m;
    _w2d_ado_sub;
    return scalar sub_v = r(sub_v);
    return scalar v = `total'; end;
program define _w2d_ado_sub, rclass;
    gen dur =
        end - start;
    * comment ending with
    end;
    return scalar sub_v = dur[1];
end
;
program define _w2d_ado_inline, rclass; return scalar k = 12; end; program define _w2d_ado_tail, rclass; return scalar k = 13; end;
if c(stata_version) < 9
    exit 9;
program define _w2d_ado_wrap, rclass; /// returns q
return scalar q = 21;
local msg "First
    second // literal
    /* block */
    end;
    last";
end;
* local x `"foo"';
program define _w2d_ado_hdr_banner, rclass; //////// banner
return scalar q = 22;
local cq `"compound
    end_wrap"';
end;
program define _w2d_ado_hdr_block, rclass; /* comment
*/ return scalar q = 23;
end;
*! version 1.0 "A wrapped
 title";
* see
 exit;
* `"compound_in_star;
label define yn 0 "No answer
 given // lit" 1 "Yes";
* di `"`x'"';
program define _w2d_ado_after_top_wrap, rclass;
    return scalar q = 24;
end;
*! version 1.0 `"wrapped
 title"';
local top_stmt = 1; program define _w2d_ado_after_semi_stmt, rclass; return scalar q = 25; end;
#delimit cr
exit
program define _unclosed_after_exit
    di "never parsed"
"#;
    let programs = parse_ado_programs("_w2d_ado_helper.ado", ado_src).expect(
        "ado file with version-guard exit, wrapped strings, `; ///` headers, top-level wrapped strings/star comments, and exit must parse",
    );
    assert_eq!(programs.len(), 9);
    assert_eq!(programs[0].name, "_w2d_ado_helper");
    assert_eq!(programs[1].name, "_w2d_ado_sub");
    assert_eq!(programs[2].name, "_w2d_ado_inline");
    assert_eq!(programs[3].name, "_w2d_ado_tail");
    assert_eq!(programs[4].name, "_w2d_ado_wrap");
    assert_eq!(programs[5].name, "_w2d_ado_hdr_banner");
    assert_eq!(programs[6].name, "_w2d_ado_hdr_block");
    assert_eq!(programs[7].name, "_w2d_ado_after_top_wrap");
    assert_eq!(programs[8].name, "_w2d_ado_after_semi_stmt");

    let mut session = StataSession::new(".");
    for prog in programs {
        session.register_program(prog).expect("register program");
    }
    session
        .run_script(
            "clear\nset obs 2\ngen start = 1\ngen end = 6\n_w2d_ado_helper\nscalar ado_v = r(v)\nscalar ado_sub = r(sub_v)\n_w2d_ado_inline\nscalar ado_in = r(k)\n_w2d_ado_tail\nscalar ado_tl = r(k)\n_w2d_ado_wrap\nscalar ado_wr = r(q)\n_w2d_ado_hdr_banner\nscalar ado_hb = r(q)\n_w2d_ado_hdr_block\nscalar ado_hk = r(q)\n_w2d_ado_after_top_wrap\nscalar ado_tw = r(q)\n_w2d_ado_after_semi_stmt\nscalar ado_ss = r(q)\n",
        )
        .expect("execute ado helpers");
    assert_eq!(session.scalar("ado_v"), Some(&StataScalar::from_f64(87.0)));
    assert_eq!(session.scalar("ado_sub"), Some(&StataScalar::from_f64(5.0)));
    assert_eq!(session.scalar("ado_in"), Some(&StataScalar::from_f64(12.0)));
    assert_eq!(session.scalar("ado_tl"), Some(&StataScalar::from_f64(13.0)));
    assert_eq!(session.scalar("ado_wr"), Some(&StataScalar::from_f64(21.0)));
    assert_eq!(session.scalar("ado_hb"), Some(&StataScalar::from_f64(22.0)));
    assert_eq!(session.scalar("ado_hk"), Some(&StataScalar::from_f64(23.0)));
    assert_eq!(session.scalar("ado_tw"), Some(&StataScalar::from_f64(24.0)));
    assert_eq!(session.scalar("ado_ss"), Some(&StataScalar::from_f64(25.0)));
}

#[test]
fn wave2d_m2_syntax_if_commas_and_forvalues_parity() {
    let script = r#"
clear all
set obs 10
gen double x = _n
gen double w = _n

program define _w2d_syn_if, rclass
    syntax varlist [if] [in] [aw]
    return local ifm `"`if'"'
    capture marksample touse
    return scalar msrc = _rc
    if _rc == 0 {
        quietly count if `touse'
        return scalar n = r(N)
    }
end

program define _w2d_syn_ifslash, rclass
    syntax varlist [if/] [in]
    return local ifm `"`if'"'
end

program define _w2d_syn_if_nocap
    syntax varlist [if] [in]
    marksample touse
end

program define _w2d_opt_wild, rclass
    syntax varlist [, Foo *]
    return local foo "`foo'"
    return local opts `"`options'"'
end

* 1. syntax unspaced if qualifiers + weight boundaries + marksample
_w2d_syn_if x if(x>5)
scalar syn_if_paren_n = r(n)
scalar syn_if_paren_norm = (`"`r(ifm)'"' == "if (x>5)")

_w2d_syn_if x if!missing(x)
scalar syn_if_bang_n = r(n)

_w2d_syn_if x if-x<-5
scalar syn_if_minus_n = r(n)

_w2d_syn_if x if[x>5]
scalar syn_if_brack_n = r(n)

_w2d_syn_if x [aw=w]if(x>5)
scalar syn_wt_if_n = r(n)

_w2d_syn_if x [aw=w]in 1/5
scalar syn_wt_in_n = r(n)

_w2d_syn_if x if(x>5) in 1/8
scalar syn_if_in_n = r(n)

_w2d_syn_if x in 1/8 if(x>5)
scalar syn_in_if_n = r(n)

_w2d_syn_ifslash x if(x>5)
scalar syn_ifslash_ok = (`"`r(ifm)'"' == "(x>5)")

* 2. mark with unspaced if and [aw=w]if(...)
mark _w2d_m1 if(x>5)
quietly count if _w2d_m1
scalar mark_if_paren_n = r(N)

mark _w2d_m2 [aw=w]if(x>5)
quietly count if _w2d_m2
scalar mark_wt_if_n = r(N)

* 3. syntax [, *] comma handling: trailing commas accepted, non-trailing stray commas r(198)
capture _w2d_opt_wild x, foo,
scalar rc_wild_trail = _rc
scalar wild_trail_foo = ("`r(foo)'" == "foo")

capture _w2d_opt_wild x, ,
scalar rc_wild_only_comma = _rc

capture _w2d_opt_wild x, , foo
scalar rc_wild_lead_comma = _rc

capture _w2d_opt_wild x, foo, baz
scalar rc_wild_mid_comma = _rc

capture _w2d_opt_wild x, "a,b"
scalar rc_wild_quoted_comma = _rc

capture _w2d_opt_wild x, foo("a,b")
scalar rc_wild_opt_quoted_comma = _rc

capture _w2d_syn_if_nocap x if(x>5)in 1/8
scalar rc_rparen_in_err = (_rc != 0)

* 4. forvalues lowercase `to` accepted, uppercase `To` / `TO` rejected r(198)
local fv_sum = 0
forvalues k = 1 3 to 7 {
    local fv_sum = `fv_sum' + `k'
}
scalar fv_to_sum = `fv_sum'

capture {
    forvalues k = 1 3 To 7 {
        local fv_sum = `fv_sum' + `k'
    }
}
scalar rc_fv_upper_To = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m2_syntax_if_commas_and_forvalues", script).require_scalars([
        scalar_key::scalar("syn_if_paren_n"),
        scalar_key::scalar("syn_if_paren_norm"),
        scalar_key::scalar("syn_if_bang_n"),
        scalar_key::scalar("syn_if_minus_n"),
        scalar_key::scalar("syn_if_brack_n"),
        scalar_key::scalar("syn_wt_if_n"),
        scalar_key::scalar("syn_wt_in_n"),
        scalar_key::scalar("syn_if_in_n"),
        scalar_key::scalar("syn_in_if_n"),
        scalar_key::scalar("syn_ifslash_ok"),
        scalar_key::scalar("mark_if_paren_n"),
        scalar_key::scalar("mark_wt_if_n"),
        scalar_key::scalar("rc_wild_trail"),
        scalar_key::scalar("wild_trail_foo"),
        scalar_key::scalar("rc_wild_only_comma"),
        scalar_key::scalar("rc_wild_lead_comma"),
        scalar_key::scalar("rc_wild_mid_comma"),
        scalar_key::scalar("rc_wild_quoted_comma"),
        scalar_key::scalar("rc_wild_opt_quoted_comma"),
        scalar_key::scalar("rc_rparen_in_err"),
        scalar_key::scalar("fv_to_sum"),
        scalar_key::scalar("rc_fv_upper_To"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m2_group_interactions_regress_parity() {
    let script = r#"
clear all
set obs 40
gen int t = _n
tsset t
gen double x = sin(_n * 0.7) * 2 + 0.1 * _n
gen double z = cos(_n * 0.5) * 3 - 0.05 * _n
gen int d = mod(_n, 2)
gen int g = mod(_n, 3)
gen double y = 1 + 2 * x + 3 * z + 0.5 * x * z + 1.5 * d - 0.8 * g + sin(_n * 1.3)
replace z = . in 40

program define _w2d_regwrap, rclass
    syntax varlist(fv ts)
    marksample touse
    quietly count if `touse'
    return scalar ms_n = r(N)
    quietly regress y `varlist' if `touse'
    return scalar df_m = e(df_m)
    return scalar rss = e(rss)
end

* 1. All six Fable R1 P1-3 group/interaction terms
_w2d_regwrap L.(c.x##c.z)
scalar p1_n = r(ms_n)
scalar p1_df = r(df_m)
scalar p1_rss = r(rss)

_w2d_regwrap L.(c.x#c.z)
scalar p2_n = r(ms_n)
scalar p2_df = r(df_m)
scalar p2_rss = r(rss)

_w2d_regwrap L(1/2).(c.x##c.z)
scalar p3_n = r(ms_n)
scalar p3_df = r(df_m)
scalar p3_rss = r(rss)

_w2d_regwrap i.d##(c.x#c.z)
scalar p4_n = r(ms_n)
scalar p4_df = r(df_m)
scalar p4_rss = r(rss)

_w2d_regwrap c.x#(i.d##i.g)
scalar p5_n = r(ms_n)
scalar p5_df = r(df_m)
scalar p5_rss = r(rss)

_w2d_regwrap i.d#(c.x##c.z)
scalar p6_n = r(ms_n)
scalar p6_df = r(df_m)
scalar p6_rss = r(rss)

* 2. Left-associative mixed `#`/`##` precedence and grouped factors
_w2d_regwrap i.d##c.x#c.z
scalar p7_df = r(df_m)
scalar p7_rss = r(rss)

_w2d_regwrap i.d#c.x##c.z
scalar p8_df = r(df_m)
scalar p8_rss = r(rss)

_w2d_regwrap c.(x z)##i.d
scalar p9_df = r(df_m)
scalar p9_rss = r(rss)

_w2d_regwrap (i.d##i.g)#(c.x##c.z)
scalar p10_df = r(df_m)
scalar p10_rss = r(rss)
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m2_group_interactions_regress", script)
        .require_scalars([
            scalar_key::scalar("p1_n"),
            scalar_key::scalar("p1_df"),
            scalar_key::scalar("p1_rss"),
            scalar_key::scalar("p2_n"),
            scalar_key::scalar("p2_df"),
            scalar_key::scalar("p2_rss"),
            scalar_key::scalar("p3_n"),
            scalar_key::scalar("p3_df"),
            scalar_key::scalar("p3_rss"),
            scalar_key::scalar("p4_n"),
            scalar_key::scalar("p4_df"),
            scalar_key::scalar("p4_rss"),
            scalar_key::scalar("p5_n"),
            scalar_key::scalar("p5_df"),
            scalar_key::scalar("p5_rss"),
            scalar_key::scalar("p6_n"),
            scalar_key::scalar("p6_df"),
            scalar_key::scalar("p6_rss"),
            scalar_key::scalar("p7_df"),
            scalar_key::scalar("p7_rss"),
            scalar_key::scalar("p8_df"),
            scalar_key::scalar("p8_rss"),
            scalar_key::scalar("p9_df"),
            scalar_key::scalar("p9_rss"),
            scalar_key::scalar("p10_df"),
            scalar_key::scalar("p10_rss"),
        ])
        .tolerances(1e-6, 1e-6);
    run_wave2d(&case);
}

#[test]
fn wave2d_m3_ms_findomitted_parity() {
    let script = r#"
clear all

* 1. Syntax, arity, options, abbreviation, missing matrices, conformability
capture _ms_findomitted
scalar rc_0args = _rc

capture _ms_findomitted nosuch_only
scalar rc_1arg_missing = _rc

mat b = (1, 0, 2)
mat colnames b = x y _cons
mat V = diag((1, 0, 1))
mat rownames V = x y _cons
mat colnames V = x y _cons

capture _ms_findomitted b
scalar rc_1arg = _rc

capture _ms_findomitted b V extra
scalar rc_3args = _rc

capture _ms_findomitted b V if 1
scalar rc_if = _rc

capture _ms_findomitted b V, row
scalar rc_opt = _rc

capture _ms_findomitted b, row
scalar rc_1arg_opt = _rc

capture _ms_findomitted b V extra, row
scalar rc_3arg_opt = _rc

capture _ms_findomitted nosuch1 nosuch2, row
scalar rc_miss_opt = _rc

capture _ms_findomitted b V, ()
scalar rc_empty_paren = _rc

capture _ms_findomit b V
scalar rc_abbrev = _rc

capture _ms_findomitted nosuch_b V
scalar rc_miss_b = _rc

capture _ms_findomitted b nosuch_V
scalar rc_miss_V = _rc

mat b22 = (1, 0 \ 0, 1)
mat colnames b22 = x y
mat V22 = diag((1, 0))
mat rownames V22 = x y
mat colnames V22 = x y
capture _ms_findomitted b22 V22
scalar rc_b22 = _rc

mat bcol = (1 \ 0 \ 2)
mat rownames bcol = x y _cons
capture _ms_findomitted bcol V
scalar rc_bcol = _rc

mat Vrect = (1, 0, 0 \ 0, 0, 0)
capture _ms_findomitted b Vrect
scalar rc_vrect = _rc

mat Vsmall = diag((1, 0))
capture _ms_findomitted b Vsmall
scalar rc_vsmall = _rc

* 2. nclass r() preservation, trailing comma, basic omission, value preservation
program define _w2d_setr, rclass
    return scalar keep = 99
end
_w2d_setr
_ms_findomitted b V,
scalar r_keep_after = r(keep)
local b_cn : colnames b
local v_cn : colnames V
local v_rn : rownames V
scalar basic_ok = (`"`b_cn'"' == "x o.y _cons") & (`"`v_cn'"' == "x o.y _cons") & (`"`v_rn'"' == "x o.y _cons")

* 3. Exact detection rule: b==0 & Vjj==0 (off-diag nonzero still omitted; tiny/neg/missing/bnz/vnz not omitted)
mat bd = (0, 0, 0, 5, ., .a, 0, 0, 1e-16, 0, 0, 0, 5)
mat colnames bd = c_both0 c_offnz c_vnz c_bnz c_bmiss c_bext c_vmiss c_vext c_btiny c_vtiny c_vneg _cons _cons
mat Vd = J(13, 13, 0)
mat Vd[2, 3] = 0.5
mat Vd[3, 2] = 0.5
mat Vd[3, 3] = 1
mat Vd[7, 7] = .
mat Vd[8, 8] = .a
mat Vd[10, 10] = 1e-300
mat Vd[11, 11] = -1
mat rownames Vd = c_both0 c_offnz c_vnz c_bnz c_bmiss c_bext c_vmiss c_vext c_btiny c_vtiny c_vneg _cons _cons
mat colnames Vd = c_both0 c_offnz c_vnz c_bnz c_bmiss c_bext c_vmiss c_vext c_btiny c_vtiny c_vneg _cons _cons
_ms_findomitted bd Vd
local det_b : colnames bd
local det_v : colnames Vd
local det_vr : rownames Vd
local det_exp "o.c_both0 o.c_offnz c_vnz c_bnz c_bmiss c_bext c_vmiss c_vext c_btiny c_vtiny c_vneg o._cons _cons"
scalar det_ok = (`"`det_b'"' == `"`det_exp'"') & (`"`det_v'"' == `"`det_exp'"') & (`"`det_vr'"' == `"`det_exp'"')
scalar det_vals_ok = (bd[1,4] == 5) & (bd[1,5] == .) & (bd[1,6] == .a) & (Vd[2,3] == 0.5) & (Vd[11,11] == -1)

* 4. Same matrix passed twice (1x1) & duplicate column names & roweq:rowname preservation on b
mat a1 = (0)
mat rownames a1 = x
mat colnames a1 = x
_ms_findomitted a1 a1
local a1_rn : rownames a1
local a1_cn : colnames a1
scalar same_1x1_ok = (`"`a1_rn'"' == "o.x") & (`"`a1_cn'"' == "o.x")

mat bdup = (0, 1, 0)
mat rownames bdup = req:rname
mat colnames bdup = x x y
mat Vdup = diag((0, 1, 0))
mat rownames Vdup = x x y
mat colnames Vdup = x x y
_ms_findomitted bdup Vdup
local dup_cn : colnames bdup
local dup_rfn : rowfullnames bdup
scalar dup_ok = (`"`dup_cn'"' == "o.x x o.y") & (`"`dup_rfn'"' == "req:rname")

* 5. Canonical factor, TS, and interaction stripe transformations (all zero -> omitted)
mat bf = J(1, 20, 0)
mat Vf = J(20, 20, 0)
local fnames "c1 _Iid_2 o.x 0b.g 1.g 2.g 1o.g 2001b.yr 2002.yr L.x L2.x D.x F.x S.x L2D.x oL.x 1L.g 0bL.g 2L2.g _cons"
mat colnames bf = `fnames'
mat rownames Vf = `fnames'
mat colnames Vf = `fnames'
_ms_findomitted bf Vf
local bf_cn : colnames bf
local vf_cn : colnames Vf
local fexp "o.c1 o._Iid_2 o.x 0b.g 1o.g 2o.g 1o.g 2001b.yr 2002o.yr oL.x oL2.x oD.x oF.x oS.x oL2D.x oL.x 1oL.g 0bL.g 2oL2.g o._cons"
scalar fac_ts_ok = (`"`bf_cn'"' == `"`fexp'"') & (`"`vf_cn'"' == `"`fexp'"')

mat bbn = (0, 0)
mat Vbn = J(2, 2, 0)
mat colnames bbn = 0bn.g 1.g
mat rownames Vbn = 0bn.g 1.g
mat colnames Vbn = 0bn.g 1.g
_ms_findomitted bbn Vbn
local bbn_cn : colnames bbn
local vbn_cn : colnames Vbn
scalar bn_ok = (`"`bbn_cn'"' == "0bno.g 1o.g") & (`"`vbn_cn'"' == "0bno.g 1o.g")

mat bi = J(1, 12, 0)
mat Vi = J(12, 12, 0)
local inames "1.g#2.h 0b.g#2.h 1.g#0b.h 0b.g#0b.h 1.g#c.x 0b.g#c.x c.x#c.z 1.g#cL.x cL.x#cL2.z 1L.g#2L.h 1.g#2.h#3.k 1.g#0b.h#c.x"
mat colnames bi = `inames'
mat rownames Vi = `inames'
mat colnames Vi = `inames'
_ms_findomitted bi Vi
local bi_cn : colnames bi
local vi_rn : rownames Vi
local iexp "1o.g#2o.h 0b.g#2o.h 1o.g#0b.h 0b.g#0b.h 1o.g#co.x 0b.g#co.x co.x#co.z 1o.g#coL.x coL.x#coL2.z 1oL.g#2oL.h 1o.g#2o.h#3o.k 1o.g#0b.h#co.x"
scalar inter_ok = (`"`bi_cn'"' == `"`iexp'"') & (`"`vi_rn'"' == `"`iexp'"')

* 6. Multi-equation, free-parameter (`/`, `/eq`), opaque `/:var(e.y)`, and `_:x` vs `x`
mat bm = (1, 0, 2, 0, 0, 0, 0, 0)
mat rownames bm = myrow
mat colnames bm = eq1:x eq1:y eq2:x eq2:_cons /:cut1 /:cut2 /eq:1.g /:var(e.y)
mat Vm = diag((1, 0, 1, 0, 0, 1, 0, 0))
mat rownames Vm = eq1:x eq1:y eq2:x eq2:_cons /:cut1 /:cut2 /eq:1.g /:var(e.y)
mat colnames Vm = eq1:x eq1:y eq2:x eq2:_cons /:cut1 /:cut2 /eq:1.g /:var(e.y)
_ms_findomitted bm Vm
local bm_cn : colnames bm
local bm_eq : coleq bm
local vm_cn : colnames Vm
local vm_rn : rownames Vm
local bm_rn : rownames bm
scalar multieq_ok = (`"`bm_cn'"' == "x o.y x o._cons o.cut1 cut2 1o.g var(e.y)") ///
    & (`"`bm_eq'"' == "eq1 eq1 eq2 eq2 / / /eq /") ///
    & (`"`vm_cn'"' == `"`bm_cn'"') & (`"`vm_rn'"' == `"`bm_cn'"') & (`"`bm_rn'"' == "myrow")

mat bu = (0)
mat colnames bu = _:x
mat Vu = (0)
mat rownames Vu = x
mat colnames Vu = x
capture _ms_findomitted bu Vu
scalar rc_uscore_eq = _rc
local bu_cn : colnames bu
scalar uscore_ok = (`"`bu_cn'"' == "o.x")

* 7. r(507) subsumption lattice & atomicity (base(2) >= omitted(1) >= active(0))
* 7a. b=[x o.y], V=[x y] nonzero -> rc=0, V untouched
mat b7 = (1, 1)
mat colnames b7 = x o.y
mat V7 = diag((1, 1))
mat rownames V7 = x y
mat colnames V7 = x y
capture _ms_findomitted b7 V7
scalar rc_507_bo_vp_nz = _rc
local v7_cn : colnames V7
scalar ok_507_bo_vp_nz = (`"`v7_cn'"' == "x y")

* 7b. b=[x o.y], V=[x y] zero -> rc=0, V becomes [x o.y]
mat b7 = (1, 0)
mat colnames b7 = x o.y
mat V7 = diag((1, 0))
mat rownames V7 = x y
mat colnames V7 = x y
capture _ms_findomitted b7 V7
scalar rc_507_bo_vp_z = _rc
local v7_cn : colnames V7
scalar ok_507_bo_vp_z = (`"`v7_cn'"' == "x o.y")

* 7c. b=[x y], V=[x o.y] -> rc=507
mat b7 = (1, 0)
mat colnames b7 = x y
mat V7 = diag((1, 0))
mat rownames V7 = x o.y
mat colnames V7 = x o.y
capture _ms_findomitted b7 V7
scalar rc_507_bp_vo = _rc

* 7d. b=[x 0b.g], V=[x 0.g] zero -> rc=0, b keeps 0b.g, V becomes 0o.g
mat b7 = (1, 0)
mat colnames b7 = x 0b.g
mat V7 = diag((1, 0))
mat rownames V7 = x 0.g
mat colnames V7 = x 0.g
capture _ms_findomitted b7 V7
scalar rc_507_bb_vp = _rc
local b7_cn : colnames b7
local v7_cn : colnames V7
scalar ok_507_bb_vp = (`"`b7_cn'"' == "x 0b.g") & (`"`v7_cn'"' == "x 0o.g")

* 7e. b=[x 0.g], V=[x 0b.g] -> rc=507
mat b7 = (1, 0)
mat colnames b7 = x 0.g
mat V7 = diag((1, 0))
mat rownames V7 = x 0b.g
mat colnames V7 = x 0b.g
capture _ms_findomitted b7 V7
scalar rc_507_bp_vb = _rc

* 7f. b=[x 0o.g], V=[x 0b.g] -> rc=507
mat b7 = (1, 1)
mat colnames b7 = x 0o.g
mat V7 = diag((1, 1))
mat rownames V7 = x 0b.g
mat colnames V7 = x 0b.g
capture _ms_findomitted b7 V7
scalar rc_507_bo_vb = _rc

* 7g. b=[x 0b.g], V=[x 0o.g] -> rc=0
mat b7 = (1, 1)
mat colnames b7 = x 0b.g
mat V7 = diag((1, 1))
mat rownames V7 = x 0o.g
mat colnames V7 = x 0o.g
capture _ms_findomitted b7 V7
scalar rc_507_bb_vo = _rc

* 7h. b=[0b.g#2.h], V=[0b.g#2o.h] -> rc=507; reverse -> rc=0
mat b7 = (1)
mat colnames b7 = 0b.g#2.h
mat V7 = (1)
mat rownames V7 = 0b.g#2o.h
mat colnames V7 = 0b.g#2o.h
capture _ms_findomitted b7 V7
scalar rc_507_inter_lt = _rc

mat b7 = (1)
mat colnames b7 = 0b.g#2o.h
mat V7 = (1)
mat rownames V7 = 0b.g#2.h
mat colnames V7 = 0b.g#2.h
capture _ms_findomitted b7 V7
scalar rc_507_inter_ge = _rc

* 7i. V row vs col asymmetry + eq mismatch + atomicity on r(507)
mat b7 = (1, 1)
mat colnames b7 = x o.y
mat V7 = diag((1, 1))
mat rownames V7 = x o.y
mat colnames V7 = x y
capture _ms_findomitted b7 V7
scalar rc_507_vasym_ok = _rc
local v7r : rownames V7
local v7c : colnames V7
scalar ok_507_vasym = (`"`v7r'"' == "x o.y") & (`"`v7c'"' == "x y")

mat b7 = (0, 1)
mat colnames b7 = x y
mat V7 = diag((0, 1))
mat rownames V7 = x z
mat colnames V7 = x z
capture _ms_findomitted b7 V7
scalar rc_507_atomic = _rc
local b7_cn : colnames b7
local v7_cn : colnames V7
scalar ok_507_atomic = (`"`b7_cn'"' == "x y") & (`"`v7_cn'"' == "x z")

mat b7 = (1, 0)
mat colnames b7 = eq1:x eq1:y
mat V7 = diag((1, 0))
mat rownames V7 = eq2:x eq2:y
mat colnames V7 = eq2:x eq2:y
capture _ms_findomitted b7 V7
scalar rc_507_eq = _rc

* 7j. Order-independent interaction matching, 0b.g#c.x vs 0b.g#co.x, numeric stripe `1`, /lnsigma:_cons, tempname
mat b7 = (0)
mat colnames b7 = 1.g#2.h
mat V7 = (0)
mat rownames V7 = 2.h#1.g
mat colnames V7 = 2.h#1.g
capture _ms_findomitted b7 V7, ,
scalar rc_inter_reord = _rc
local b7_cn : colnames b7
local v7_cn : colnames V7
scalar ok_inter_reord = (`"`b7_cn'"' == "1o.g#2o.h") & (`"`v7_cn'"' == "2o.h#1o.g")

mat b7 = (0)
mat colnames b7 = 1.g#2.h
mat V7 = (0)
mat rownames V7 = 2o.h#1o.g
mat colnames V7 = 2o.h#1o.g
capture _ms_findomitted b7 V7
scalar rc_reord_act_oo = _rc

mat b7 = (0)
mat colnames b7 = 1o.g#2o.h
mat V7 = (0)
mat rownames V7 = 2.h#1.g
mat colnames V7 = 2.h#1.g
capture _ms_findomitted b7 V7
scalar rc_reord_oo_act = _rc

mat b7 = (0, 0, 0)
mat colnames b7 = LD.x F.L.x S2S.x
mat V7 = J(3, 3, 0)
mat rownames V7 = DL.x x SS2.x
mat colnames V7 = DL.x x SS2.x
capture _ms_findomitted b7 V7
scalar rc_ts_equiv = _rc
local b7_cn : colnames b7
local v7_cn : colnames V7
scalar ok_ts_equiv = (`"`b7_cn'"' == "oLD.x o.x oSS2.x") & (`"`v7_cn'"' == "oLD.x o.x oSS2.x")

mat b7 = (0)
mat colnames b7 = S2.x
mat V7 = (0)
mat rownames V7 = SS.x
mat colnames V7 = SS.x
capture _ms_findomitted b7 V7
scalar rc_ts_s2_ss = _rc

mat b7 = (0)
mat colnames b7 = 0b.g#c.x
mat V7 = (0)
mat rownames V7 = 0b.g#co.x
mat colnames V7 = 0b.g#co.x
capture _ms_findomitted b7 V7
scalar rc_507_0bcx_0bcox = _rc

mat b7 = (0, 0)
mat colnames b7 = 1 /lnsigma:_cons
mat V7 = J(2, 2, 0)
mat rownames V7 = 1 /lnsigma:_cons
mat colnames V7 = 1 /lnsigma:_cons
_ms_findomitted b7 V7
local b7_cn : colnames b7
local b7_eq : coleq b7
scalar ok_num_lnsig = (`"`b7_cn'"' == "o.1 o._cons") & (`"`b7_eq'"' == "_ /lnsigma")

tempname tb tV
mat `tb' = (1, 0)
mat colnames `tb' = x y
mat `tV' = diag((1, 0))
mat rownames `tV' = x y
mat colnames `tV' = x y
_ms_findomitted `tb' `tV'
local tb_cn : colnames `tb'
scalar ok_tempname = (`"`tb_cn'"' == "x o.y")

* 8. End-to-end regress collinear restoration & e(b)/e(V) rejection
set obs 20
gen int g = mod(_n, 3)
gen double x1 = _n
gen double x2 = 2 * _n
gen double y = 1 + x1 + g + mod(_n, 5)
quietly regress y x1 x2 i.g
capture _ms_findomitted e(b) e(V)
scalar rc_eb_eV = _rc

mat breg = e(b)
mat Vreg = e(V)
mat colnames breg = x1 x2 0b.g 1.g 2.g _cons
mat rownames Vreg = x1 x2 0b.g 1.g 2.g _cons
mat colnames Vreg = x1 x2 0b.g 1.g 2.g _cons
_ms_findomitted breg Vreg
local reg_b : colnames breg
local reg_v : colnames Vreg
scalar reg_restore_ok = (`"`reg_b'"' == "x1 o.x2 0b.g 1.g 2.g _cons") & (`"`reg_v'"' == "x1 o.x2 0b.g 1.g 2.g _cons")
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m3_ms_findomitted", script).require_scalars([
        scalar_key::scalar("rc_0args"),
        scalar_key::scalar("rc_1arg_missing"),
        scalar_key::scalar("rc_1arg"),
        scalar_key::scalar("rc_3args"),
        scalar_key::scalar("rc_if"),
        scalar_key::scalar("rc_opt"),
        scalar_key::scalar("rc_1arg_opt"),
        scalar_key::scalar("rc_3arg_opt"),
        scalar_key::scalar("rc_miss_opt"),
        scalar_key::scalar("rc_empty_paren"),
        scalar_key::scalar("rc_abbrev"),
        scalar_key::scalar("rc_miss_b"),
        scalar_key::scalar("rc_miss_V"),
        scalar_key::scalar("rc_b22"),
        scalar_key::scalar("rc_bcol"),
        scalar_key::scalar("rc_vrect"),
        scalar_key::scalar("rc_vsmall"),
        scalar_key::scalar("r_keep_after"),
        scalar_key::scalar("basic_ok"),
        scalar_key::scalar("det_ok"),
        scalar_key::scalar("det_vals_ok"),
        scalar_key::scalar("same_1x1_ok"),
        scalar_key::scalar("dup_ok"),
        scalar_key::scalar("fac_ts_ok"),
        scalar_key::scalar("bn_ok"),
        scalar_key::scalar("inter_ok"),
        scalar_key::scalar("multieq_ok"),
        scalar_key::scalar("rc_uscore_eq"),
        scalar_key::scalar("uscore_ok"),
        scalar_key::scalar("rc_507_bo_vp_nz"),
        scalar_key::scalar("ok_507_bo_vp_nz"),
        scalar_key::scalar("rc_507_bo_vp_z"),
        scalar_key::scalar("ok_507_bo_vp_z"),
        scalar_key::scalar("rc_507_bp_vo"),
        scalar_key::scalar("rc_507_bb_vp"),
        scalar_key::scalar("ok_507_bb_vp"),
        scalar_key::scalar("rc_507_bp_vb"),
        scalar_key::scalar("rc_507_bo_vb"),
        scalar_key::scalar("rc_507_bb_vo"),
        scalar_key::scalar("rc_507_inter_lt"),
        scalar_key::scalar("rc_507_inter_ge"),
        scalar_key::scalar("rc_507_vasym_ok"),
        scalar_key::scalar("ok_507_vasym"),
        scalar_key::scalar("rc_507_atomic"),
        scalar_key::scalar("ok_507_atomic"),
        scalar_key::scalar("rc_507_eq"),
        scalar_key::scalar("rc_inter_reord"),
        scalar_key::scalar("ok_inter_reord"),
        scalar_key::scalar("rc_reord_act_oo"),
        scalar_key::scalar("rc_reord_oo_act"),
        scalar_key::scalar("rc_ts_equiv"),
        scalar_key::scalar("ok_ts_equiv"),
        scalar_key::scalar("rc_ts_s2_ss"),
        scalar_key::scalar("rc_507_0bcx_0bcox"),
        scalar_key::scalar("ok_num_lnsig"),
        scalar_key::scalar("ok_tempname"),
        scalar_key::scalar("rc_eb_eV"),
        scalar_key::scalar("reg_restore_ok"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m4_post_option_qualifiers_regress_replay_and_ms_p2_parity() {
    let script = r#"
clear all
set obs 30
gen double y = 1 + 2*_n + mod(_n, 5)
gen double x = _n
gen double z = mod(_n, 7)
gen double w = _n + 1
gen int g = mod(_n, 3)

* 1. Post-option qualifiers across ado `syntax`, `pca`, and `regress`
program define _w2d_m4_all, rclass
    syntax [varlist] [if] [in] [aw/] [using/] [, OPT1(string) OPT2]
    return local vl "`varlist'"
    return local ifm `"`if'"'
    return local inm `"`in'"'
    return local us `"`using'"'
    return local wt `"`weight'|`exp'"'
    return local o "`opt1'|`opt2'"
end

_w2d_m4_all y x, opt1(a), if(g==1)
scalar ado_unsp_if = (`"`r(o)'"' == "a|") & (`"`r(ifm)'"' == "if (g==1)")

_w2d_m4_all y x, opt1(a), if g==1, opt2, in 1/10
scalar ado_4commas = (`"`r(o)'"' == "a|opt2") & (`"`r(ifm)'"' == "if g==1") & (`"`r(inm)'"' == "in 1/10")

_w2d_m4_all y x, , , opt2
scalar ado_3commas_opt = (`"`r(o)'"' == "|opt2")

_w2d_m4_all y x, opt1(a), , opt2
scalar ado_opt_empty_opt = (`"`r(o)'"' == "a|opt2")

_w2d_m4_all y x, opt1(a), [aw=w]
scalar ado_opt_wt = (`"`r(o)'"' == "a|") & (`"`r(wt)'"' == "aweight|w")

_w2d_m4_all y x, opt1(a), using foo.dta
scalar ado_opt_using = (`"`r(o)'"' == "a|") & (`"`r(us)'"' == "foo.dta")

_w2d_m4_all y x, opt1(a, if g==0), if g==1
scalar ado_paren_if = (`"`r(o)'"' == "a, if g==0|") & (`"`r(ifm)'"' == "if g==1")

_w2d_m4_all y x, opt1(a), if g==1 in 1/10, opt2,
scalar ado_trail3 = (`"`r(o)'"' == "a|opt2") & (`"`r(inm)'"' == "in 1/10")

_w2d_m4_all y x, opt1(a), ,
scalar ado_opt_2trail = (`"`r(o)'"' == "a|")

capture _w2d_m4_all y x, , ,
scalar rc_ado_3empty = _rc

capture _w2d_m4_all y x if g==1, opt1(a), if g==2
scalar rc_ado_dup_if = _rc

capture _w2d_m4_all y x in 1/10, opt1(a), in 1/5
scalar rc_ado_dup_in = _rc

capture _w2d_m4_all y x [aw=w], opt1(a), [aw=w]
scalar rc_ado_dup_wt = _rc

capture _w2d_m4_all y x, opt1(a), opt2
scalar rc_ado_opt_comma_opt2 = _rc

capture _w2d_m4_all y x, , opt2
scalar rc_ado_dbl_comma_opt = _rc

program define _w2d_m4_exp, rclass
    syntax [varlist] [=exp] [if] [, OPT1(string)]
    return local ex `"`exp'"'
    return local ifm `"`if'"'
    return local o "`opt1'"
end
_w2d_m4_exp y, opt1(a), = x + 1
scalar ado_opt_exp = (`"`r(ex)'"' == "= x + 1") & (`"`r(o)'"' == "a")
_w2d_m4_exp y, opt1(a), if g==1
scalar ado_exp_if_eq = (`"`r(ifm)'"' == "if g==1") & (`"`r(ex)'"' == "")

program define _w2d_m4_noif, rclass
    syntax varlist [, OPT1]
    return local o "`opt1'"
end
capture _w2d_m4_noif y x, opt1, if g==1
scalar rc_ado_noif = _rc
capture _w2d_m4_noif y x, opt1, using foo.dta
scalar rc_ado_nousing = _rc
capture _w2d_m4_noif y x, opt1, = x + 1
scalar rc_ado_noexp = _rc

program define _w2d_m4_noopt, rclass
    syntax varlist [if]
    return local ifm `"`if'"'
end
capture _w2d_m4_noopt y x, , if g==1
scalar rc_ado_noopt_if = _rc

program define _w2d_m4_ev, rclass
    syntax anything(everything) [, OPT1]
    return local any `"`anything'"'
end
capture _w2d_m4_ev a b, opt1, if g==1
scalar rc_ado_ev_if = _rc

program define _w2d_m4_star, rclass
    syntax [varlist] [if] [, *]
    return local ifm `"`if'"'
    return local opts `"`options'"'
end
_w2d_m4_star y x, foo, if g==1, bar
scalar ado_star_if_bar = (`"`r(ifm)'"' == "if g==1") & (`"`r(opts)'"' == "foo bar")
_w2d_m4_star y x, foo, , bar
scalar ado_star_empty_bar = (`"`r(opts)'"' == "foo bar")

* Unclosed `[` in post-option and main-part weight qualifiers (never panics; matches Stata r(101)/r(198))
program define _w2d_m4_nowt
    syntax [varlist] [if] [, OPT1(string)]
end
capture _w2d_m4_nowt y x, opt1(a), [aw=w
scalar rc_unclosed_nowt_post = _rc
capture _w2d_m4_nowt y x, opt1(a), if g==1 [aw=w
scalar rc_unclosed_nowt_if = _rc
capture _w2d_m4_nowt y x, opt1(a), [
scalar rc_unclosed_nowt_open = _rc
capture _w2d_m4_nowt y x, opt1(a), [[aw=w]
scalar rc_unclosed_nowt_dbl = _rc
capture _w2d_m4_all y x, opt1(a), [aw=w
scalar rc_unclosed_wt_post = _rc
capture _w2d_m4_all y x [aw=w
scalar rc_unclosed_wt_main = _rc
capture _w2d_m4_ev y x, opt1(a), [aw=w
scalar rc_unclosed_ev_post = _rc

* Native `pca` and `regress` multi-comma qualifiers
quietly pca y x z, components(2), if g >= 1
scalar pca_opt_if_n = e(N)

quietly pca y x z, components(2), in 1/15
scalar pca_opt_in_n = e(N)

quietly pca y x z, components(2), if g >= 1, covariance
scalar pca_opt_if_cov_n = e(N)
scalar pca_opt_if_cov_ok = (`"`e(Ctype)'"' == "covariance")

quietly pca y x z, components(2), , covariance
scalar pca_opt_empty_cov_ok = (`"`e(Ctype)'"' == "covariance")

capture pca y x z, components(2), badword
scalar rc_pca_bad = _rc

quietly regress y x, robust, if g==1, level(90), in 1/20
scalar reg_4commas_n = e(N)

quietly regress y x, , , level(90)
scalar reg_3commas_lvl = r(level)

quietly regress y x, robust, , level(90)
scalar reg_opt_empty_lvl = r(level)

capture regress y x, , ,
scalar rc_reg_3empty = _rc

capture regress y x, , robust
scalar rc_reg_dbl_comma = _rc

* 2. `regress` replay parity (options, r(table), loops, custom e(), drop/clear, prior e(cmd))
ereturn clear
capture regress
scalar rc_rep_none = _rc
capture regress, level(90)
scalar rc_rep_none_lvl = _rc
capture regress, noconstant
scalar rc_rep_none_nocons = _rc
capture regress, robust
scalar rc_rep_none_rob = _rc
capture regress if g == 1
scalar rc_rep_none_if = _rc

program define _w2d_add_e, eclass
    ereturn scalar myextra = 42
end

quietly regress y x z
_w2d_add_e
matrix t95 = r(table)
scalar ul95 = t95[6, 1]
scalar b_orig = _b[x]
scalar bc_orig = _b[_cons]

quietly regress
scalar rc_rep_bare = _rc
scalar rep_bare_ok = (abs(_b[x] - b_orig) < 1e-12) & (e(myextra) == 42)

quietly regress, level(90)
matrix t90 = r(table)
scalar rep_lvl90 = r(level)
scalar rep_ul90_lt = (t90[6, 1] < ul95)
scalar rep_extra_kept = e(myextra)

quietly regress, eform(expb)
matrix tef = r(table)
scalar rep_eform_ok = (abs(tef[1, 1] - exp(b_orig)) < 1e-6) & (abs(_b[x] - b_orig) < 1e-12)

quietly regress, beta
scalar rc_rep_beta = _rc

quietly regress, noheader
scalar rc_rep_nohdr = _rc

quietly regress, notable
scalar rc_rep_notab = _rc
capture confirm matrix r(table)
scalar rc_notab_rtable = _rc

quietly regress, noconstant
scalar rc_rep_nocons = _rc
scalar rep_nocons_ok = (abs(_b[_cons] - bc_orig) < 1e-12)

quietly regress if g == 1, level(90)
scalar rep_if_n = e(N)

quietly regress in 1/5
scalar rep_in_n = e(N)

quietly regress [aw=w]
scalar rep_wt_n = e(N)

capture regress, robust
scalar rc_rep_rob = _rc
capture regress, vce(robust)
scalar rc_rep_vce = _rc
capture regress, cluster(g)
scalar rc_rep_cl = _rc
capture regress, level(999)
scalar rc_rep_badlvl = _rc
capture regress, nosuchopt
scalar rc_rep_nosuch = _rc

* Replay inside a loop (exercises `stmt_cache` / `try_compile_regress_plan`)
scalar rep_loop_sum = 0
forvalues k = 1/2 {
    quietly regress, level(90)
    scalar rep_loop_sum = rep_loop_sum + r(level)
}

* Replay across compatible vs incompatible prior e(cmd)
quietly anova y g
quietly regress, level(90)
scalar rc_rep_anova = _rc
scalar rep_anova_ok = (`"`e(cmd)'"' == "anova") & (r(level) == 90)

quietly areg y x, absorb(g)
quietly regress, level(90)
scalar rc_rep_areg = _rc
scalar rep_areg_ok = (`"`e(cmd)'"' == "areg") & (r(level) == 90)

quietly areg y x, absorb(g) vce(robust)
capture quietly regress
scalar rc_rep_areg_rob = _rc

gen int id = ceil(_n / 10)
gen int id2 = id
bysort id: gen int t = _n
quietly areg y x, absorb(g) vce(cluster id)
capture quietly regress
scalar rc_rep_areg_cl = _rc

quietly areg y x, absorb(id) vce(cluster id)
capture quietly regress
scalar rc_rep_areg_cl_same = _rc

quietly areg y x, absorb(g) vce(cluster g)
capture quietly regress
scalar rc_rep_areg_cl_g = _rc

quietly areg y x, absorb(id) vce(cluster id2)
capture quietly regress
scalar rc_rep_areg_cl_id2 = _rc

quietly xtset id t
quietly xtreg y x, fe
quietly regress
scalar rc_rep_xtreg = _rc
scalar rep_xtreg_ok = (`"`e(cmd)'"' == "xtreg")

quietly xtreg y x, fe vce(cluster id)
capture quietly regress
scalar rc_rep_xtreg_fe_cl_same = _rc

quietly xtreg y x, fe vce(cluster id2) nonest
capture quietly regress
scalar rc_rep_xtreg_fe_cl_id2 = _rc

quietly xtreg y x, re
capture quietly regress
scalar rc_rep_xtreg_re = _rc

quietly xtreg y x, be
capture quietly regress
scalar rc_rep_xtreg_be = _rc

* Replay reflects live `ereturn repost` (V and b), tolerates rewritten `e(cmd)`, and never panics
* on non-conformable `e(b)` edits (`ereturn repost b=` / `mata: st_matrix("e(b)", ...)`)
program define _w2d_repost_v, eclass
    matrix _w2d_V2 = 4 * e(V)
    ereturn repost V = _w2d_V2
end
program define _w2d_repost_b, eclass
    matrix _w2d_b2 = e(b)
    matrix _w2d_b2[1, 1] = 7
    ereturn repost b = _w2d_b2
end
program define _w2d_repost_bad_b, eclass
    matrix _w2d_bad = (1, 2, 3, 4, 5)
    ereturn repost b = _w2d_bad
end
program define _w2d_wrap_cmd, eclass
    ereturn local cmd "wrapcmd2"
end

quietly regress y x z
matrix _t_pre = r(table)
scalar _se_pre = _t_pre[2, 1]
scalar _b_pre = _t_pre[1, 1]
capture _w2d_repost_bad_b
capture quietly regress
scalar rc_rep_dim_repost = _rc
matrix _t_dim1 = r(table)
scalar rep_dim_repost_ok = (colsof(_t_dim1) == 3) & (abs(_t_dim1[1, 1] - _b_pre) < 1e-9)

quietly regress y x z
capture mata: st_matrix("e(b)", J(1, 5, 1))
capture quietly regress
scalar rc_rep_dim_mata = _rc
matrix _t_dim2 = r(table)
scalar rep_dim_mata_ok = (colsof(_t_dim2) == 3) & (abs(_t_dim2[1, 1] - _b_pre) < 1e-9)

quietly regress y x z
_w2d_repost_v
quietly regress, level(90)
matrix _t_rv = r(table)
scalar rep_repost_v_ok = (abs(_t_rv[2, 1] / _se_pre - 2) < 1e-6) & (r(level) == 90)
_w2d_repost_b
quietly regress
matrix _t_rb = r(table)
scalar rep_repost_b_ok = (abs(_t_rb[1, 1] - 7) < 1e-9) & (abs(_t_rb[2, 1] / _se_pre - 2) < 1e-6)
_w2d_wrap_cmd
capture quietly regress, noheader
scalar rc_rep_wrap_cmd = _rc
matrix _t_wc = r(table)
scalar rep_wrap_cmd_ok = (abs(_t_wc[1, 1] - 7) < 1e-9) & (`"`e(cmd)'"' == "wrapcmd2")

gen byte yb = (g > 0)
quietly logit yb x
capture regress
scalar rc_rep_logit = _rc

quietly glm y x
capture regress
scalar rc_rep_glm = _rc

* Replay after dataset modification (`drop` and `clear`)
quietly regress y x z
preserve
drop in 1/5
quietly regress, level(90)
scalar rc_rep_drop = _rc
scalar rep_drop_lvl = r(level)
clear
quietly regress, level(90)
scalar rc_rep_clear = _rc
scalar rep_clear_lvl = r(level)
restore

* 3. `_ms_findomitted` M3 Fable R1 P2-1 (atomic TS push_raw) & P2-2 (`@`/`|`, contrasts, plain names)
matrix b = (0)
matrix V = (0)
matrix colnames b = x
matrix rownames V = x
matrix colnames V = x
capture _ms_findomitte b V
scalar rc_ms_ab14 = _rc
capture _ms_findomitt b V
scalar rc_ms_ab13 = _rc

* P2-1: trailing o/c on TS ops never double-apply the lag/diff/seasonal op
matrix bts = J(1, 9, 0)
matrix Vts = J(9, 9, 0)
local tsn "L2o.x Do.x S4o.x 1.g#Lo.x L2co.x L2c.x D2o.x Fo.x L2Do.x"
matrix colnames bts = `tsn'
matrix rownames Vts = `tsn'
matrix colnames Vts = `tsn'
_ms_findomitted bts Vts
local bts_cn : colnames bts
local vts_cn : colnames Vts
local tsexp "oL2.x oD.x oS4.x 1o.g#coL.x oL2.x oL2.x oD2.x oF.x oL2D.x"
scalar ms_p21_names_ok = (`"`bts_cn'"' == `"`tsexp'"') & (`"`vts_cn'"' == `"`tsexp'"')

matrix b = (0)
matrix V = (0)
matrix colnames b = L2o.x
matrix rownames V = L2.x
matrix colnames V = L2.x
capture _ms_findomitted b V
scalar rc_ms_l2o_l2 = _rc

matrix b = (0)
matrix V = (0)
matrix colnames b = L2o.x
matrix rownames V = L4.x
matrix colnames V = L4.x
capture _ms_findomitted b V
scalar rc_ms_l2o_l4 = _rc

* P2-2: `total, over()`, `@`/`|` separators, contrast ops, non-function plain names
quietly total y, over(g)
matrix bt = e(b)
matrix Vt = e(V)
matrix bt[1, 2] = 0
matrix Vt[2, 2] = 0
_ms_findomitted bt Vt
local bt_cn : colnames bt
local vt_cn : colnames Vt
scalar ms_total_over_ok = (`"`bt_cn'"' == "c.y@0bn.g co.y@1o.g c.y@2.g") & (`"`vt_cn'"' == `"`bt_cn'"')

matrix bp = J(1, 10, 0)
matrix Vp = J(10, 10, 0)
local pnames "c.x@0b.g 1.g@2.h 1.g|2.h c.x#1.g@2.h r2vs1.g ar2L.g p3.g r2vs1.g#c.x 25% a-b"
matrix colnames bp = `pnames'
matrix rownames Vp = `pnames'
matrix colnames Vp = `pnames'
_ms_findomitted bp Vp
local bp_cn : colnames bp
local vp_cn : colnames Vp
local pexp "co.x@0b.g 1o.g@2o.h 1o.g|2o.h co.x#1o.g@2o.h r2vs1o.g ar2oL.g p3o.g r2vs1o.g#co.x o.25% o.a-b"
scalar ms_p22_main_ok = (`"`bp_cn'"' == `"`pexp'"') & (`"`vp_cn'"' == `"`pexp'"')

matrix bq = J(1, 6, 0)
matrix Vq = J(6, 6, 0)
matrix colnames bq = 1.5 a+b x[1] var(e.y) ln(x) foo(1)
matrix rownames Vq = 1.5 a+b x[1] var(e.y) ln(x) foo(1)
matrix colnames Vq = 1.5 a+b x[1] var(e.y) ln(x) foo(1)
_ms_findomitted bq Vq
local bq_cn : colnames bq
scalar ms_p22_plain_fn_ok = (`"`bq_cn'"' == "o.1.5 o.a+b o.x[1] var(e.y) ln(x) foo(1)")

matrix b = (0)
matrix V = (0)
matrix colnames b = 1.g@2.h
matrix rownames V = 2.h@1.g
matrix colnames V = 2.h@1.g
capture _ms_findomitted b V
scalar rc_ms_at_comm = _rc

matrix b = (0)
matrix V = (0)
matrix colnames b = 1.g|2.h
matrix rownames V = 2.h|1.g
matrix colnames V = 2.h|1.g
capture _ms_findomitted b V
scalar rc_ms_pipe_comm = _rc

matrix b = (0)
matrix V = (0)
matrix colnames b = 1.g@2.h
matrix rownames V = 1.g#2.h
matrix colnames V = 1.g#2.h
capture _ms_findomitted b V
scalar rc_ms_at_sharp = _rc

matrix b = (0)
matrix V = (0)
matrix colnames b = o.25%
matrix rownames V = 25%
matrix colnames V = 25%
capture _ms_findomitted b V
scalar rc_ms_o25_25 = _rc

matrix b = (0)
matrix V = (0)
matrix colnames b = 25%
matrix rownames V = o.25%
matrix colnames V = o.25%
capture _ms_findomitted b V
scalar rc_ms_25_o25 = _rc

matrix b = (0)
matrix V = (0)
matrix colnames b = o.1.5
matrix rownames V = 1.5
matrix colnames V = 1.5
capture _ms_findomitted b V
scalar rc_ms_o15_15 = _rc

matrix b = (0)
matrix V = (0)
matrix colnames b = r2vs1o.g
matrix rownames V = r2vs1.g
matrix colnames V = r2vs1.g
capture _ms_findomitted b V
scalar rc_ms_con_sub = _rc

matrix b = (0)
matrix V = (0)
matrix colnames b = r2vs1.g
matrix rownames V = r2vs1o.g
matrix colnames V = r2vs1o.g
capture _ms_findomitted b V
scalar rc_ms_con_rev = _rc

* P2-3 & P2-4: error-term operators (`e.y`, `L2e.y`, `Fe.y`, `/e.y`, `e.y#cL2.x`, `e.25%`) & bare `x@x` / `x|x`
matrix be = J(1, 11, 0)
matrix Ve = J(11, 11, 0)
local enames "e.y L2e.y Fe.y /e.y e.y#cL2.x 1.g#e.y e.25% Fe.a+b Le.2020 x@x x|x"
matrix colnames be = `enames'
matrix rownames Ve = `enames'
matrix colnames Ve = `enames'
_ms_findomitted be Ve
local be_cn : colfullnames be
local ve_cn : colfullnames Ve
local eexp "e.y L2e.y Fe.y /e.y e.y#coL2.x 1o.g#e.y e.25% Fe.a+b Le.2020 o.x@x o.x|x"
scalar ms_p234_err_at_ok = (`"`be_cn'"' == `"`eexp'"') & (`"`ve_cn'"' == `"`eexp'"')

matrix b = (0)
matrix V = (0)
matrix colnames b = x@x
matrix rownames V = x|x
matrix colnames V = x|x
capture _ms_findomitted b V
scalar rc_ms_xatx_xpipex = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2d_m4_qualifiers_replay_and_ms_p2", script).require_scalars([
        scalar_key::scalar("ado_unsp_if"),
        scalar_key::scalar("ado_4commas"),
        scalar_key::scalar("ado_3commas_opt"),
        scalar_key::scalar("ado_opt_empty_opt"),
        scalar_key::scalar("ado_opt_wt"),
        scalar_key::scalar("ado_opt_using"),
        scalar_key::scalar("ado_paren_if"),
        scalar_key::scalar("ado_trail3"),
        scalar_key::scalar("ado_opt_2trail"),
        scalar_key::scalar("rc_ado_3empty"),
        scalar_key::scalar("rc_ado_dup_if"),
        scalar_key::scalar("rc_ado_dup_in"),
        scalar_key::scalar("rc_ado_dup_wt"),
        scalar_key::scalar("rc_ado_opt_comma_opt2"),
        scalar_key::scalar("rc_ado_dbl_comma_opt"),
        scalar_key::scalar("ado_opt_exp"),
        scalar_key::scalar("ado_exp_if_eq"),
        scalar_key::scalar("rc_ado_noif"),
        scalar_key::scalar("rc_ado_nousing"),
        scalar_key::scalar("rc_ado_noexp"),
        scalar_key::scalar("rc_ado_noopt_if"),
        scalar_key::scalar("rc_ado_ev_if"),
        scalar_key::scalar("ado_star_if_bar"),
        scalar_key::scalar("ado_star_empty_bar"),
        scalar_key::scalar("rc_unclosed_nowt_post"),
        scalar_key::scalar("rc_unclosed_nowt_if"),
        scalar_key::scalar("rc_unclosed_nowt_open"),
        scalar_key::scalar("rc_unclosed_nowt_dbl"),
        scalar_key::scalar("rc_unclosed_wt_post"),
        scalar_key::scalar("rc_unclosed_wt_main"),
        scalar_key::scalar("rc_unclosed_ev_post"),
        scalar_key::scalar("pca_opt_if_n"),
        scalar_key::scalar("pca_opt_in_n"),
        scalar_key::scalar("pca_opt_if_cov_n"),
        scalar_key::scalar("pca_opt_if_cov_ok"),
        scalar_key::scalar("pca_opt_empty_cov_ok"),
        scalar_key::scalar("rc_pca_bad"),
        scalar_key::scalar("reg_4commas_n"),
        scalar_key::scalar("reg_3commas_lvl"),
        scalar_key::scalar("reg_opt_empty_lvl"),
        scalar_key::scalar("rc_reg_3empty"),
        scalar_key::scalar("rc_reg_dbl_comma"),
        scalar_key::scalar("rc_rep_none"),
        scalar_key::scalar("rc_rep_none_lvl"),
        scalar_key::scalar("rc_rep_none_nocons"),
        scalar_key::scalar("rc_rep_none_rob"),
        scalar_key::scalar("rc_rep_none_if"),
        scalar_key::scalar("rc_rep_bare"),
        scalar_key::scalar("rep_bare_ok"),
        scalar_key::scalar("rep_lvl90"),
        scalar_key::scalar("rep_ul90_lt"),
        scalar_key::scalar("rep_extra_kept"),
        scalar_key::scalar("rep_eform_ok"),
        scalar_key::scalar("rc_rep_beta"),
        scalar_key::scalar("rc_rep_nohdr"),
        scalar_key::scalar("rc_rep_notab"),
        scalar_key::scalar("rc_notab_rtable"),
        scalar_key::scalar("rc_rep_nocons"),
        scalar_key::scalar("rep_nocons_ok"),
        scalar_key::scalar("rep_if_n"),
        scalar_key::scalar("rep_in_n"),
        scalar_key::scalar("rep_wt_n"),
        scalar_key::scalar("rc_rep_rob"),
        scalar_key::scalar("rc_rep_vce"),
        scalar_key::scalar("rc_rep_cl"),
        scalar_key::scalar("rc_rep_badlvl"),
        scalar_key::scalar("rc_rep_nosuch"),
        scalar_key::scalar("rep_loop_sum"),
        scalar_key::scalar("rc_rep_anova"),
        scalar_key::scalar("rep_anova_ok"),
        scalar_key::scalar("rc_rep_areg"),
        scalar_key::scalar("rep_areg_ok"),
        scalar_key::scalar("rc_rep_areg_rob"),
        scalar_key::scalar("rc_rep_areg_cl"),
        scalar_key::scalar("rc_rep_areg_cl_same"),
        scalar_key::scalar("rc_rep_areg_cl_g"),
        scalar_key::scalar("rc_rep_areg_cl_id2"),
        scalar_key::scalar("rc_rep_xtreg"),
        scalar_key::scalar("rep_xtreg_ok"),
        scalar_key::scalar("rc_rep_xtreg_fe_cl_same"),
        scalar_key::scalar("rc_rep_xtreg_fe_cl_id2"),
        scalar_key::scalar("rc_rep_xtreg_re"),
        scalar_key::scalar("rc_rep_xtreg_be"),
        scalar_key::scalar("rc_rep_dim_repost"),
        scalar_key::scalar("rep_dim_repost_ok"),
        scalar_key::scalar("rc_rep_dim_mata"),
        scalar_key::scalar("rep_dim_mata_ok"),
        scalar_key::scalar("rep_repost_v_ok"),
        scalar_key::scalar("rep_repost_b_ok"),
        scalar_key::scalar("rc_rep_wrap_cmd"),
        scalar_key::scalar("rep_wrap_cmd_ok"),
        scalar_key::scalar("rc_rep_logit"),
        scalar_key::scalar("rc_rep_glm"),
        scalar_key::scalar("rc_rep_drop"),
        scalar_key::scalar("rep_drop_lvl"),
        scalar_key::scalar("rc_rep_clear"),
        scalar_key::scalar("rep_clear_lvl"),
        scalar_key::scalar("rc_ms_ab14"),
        scalar_key::scalar("rc_ms_ab13"),
        scalar_key::scalar("ms_p21_names_ok"),
        scalar_key::scalar("rc_ms_l2o_l2"),
        scalar_key::scalar("rc_ms_l2o_l4"),
        scalar_key::scalar("ms_total_over_ok"),
        scalar_key::scalar("ms_p22_main_ok"),
        scalar_key::scalar("ms_p22_plain_fn_ok"),
        scalar_key::scalar("rc_ms_at_comm"),
        scalar_key::scalar("rc_ms_pipe_comm"),
        scalar_key::scalar("rc_ms_at_sharp"),
        scalar_key::scalar("rc_ms_o25_25"),
        scalar_key::scalar("rc_ms_25_o25"),
        scalar_key::scalar("rc_ms_o15_15"),
        scalar_key::scalar("rc_ms_con_sub"),
        scalar_key::scalar("rc_ms_con_rev"),
        scalar_key::scalar("ms_p234_err_at_ok"),
        scalar_key::scalar("rc_ms_xatx_xpipex"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m5_confirm_recast_spaced_ops_and_psych_parity() {
    let script = r#"
* ============================================================================
* 1. `confirm [type] variable [varlist] [, ex[act]]`
* ============================================================================
clear
capture confirm variable , exact
scalar rc_c_empty_sp_ex = _rc
capture confirm variable, exact
scalar rc_c_empty_att_ex = _rc
capture confirm variable ,
scalar rc_c_empty_sp_c = _rc
capture confirm variable,
scalar rc_c_empty_att_c = _rc
capture confirm variable
scalar rc_c_empty_noc = _rc
capture confirm new variable, exact
scalar rc_c_empty_new_ex = _rc

set obs 20
gen double xy = _n
gen double ab_only = _n
gen double x = _n
gen double y = 2 * x + mod(_n, 3)
gen double z = 3 * x + mod(_n, 5)
gen int g = mod(_n, 2)
gen byte b = 1
gen str4 s = "ab"
gen strL sl = "longstr"
replace x = . in 1/3

capture confirm variable , exact
scalar rc_c_d_sp_ex = _rc
capture confirm variable, exact
scalar rc_c_d_att_ex = _rc
capture confirm var, exact
scalar rc_c_d_var_ex = _rc
capture confirm v, exact
scalar rc_c_d_v_ex = _rc
capture confirm numeric variable, exact
scalar rc_c_d_num_ex = _rc
capture confirm string variable, exact
scalar rc_c_d_str_ex = _rc
capture confirm new variable, exact
scalar rc_c_d_new_ex = _rc
capture confirm str# variable, exact
scalar rc_c_d_strh_ex = _rc
capture confirm strL variable, exact
scalar rc_c_d_strL_ex = _rc
capture confirm str4 variable, exact
scalar rc_c_d_str4_ex = _rc
capture confirm byte variable, exact
scalar rc_c_d_byte_ex = _rc
capture confirm variable
scalar rc_c_d_noc = _rc
capture confirm numeric variable
scalar rc_c_d_num_noc = _rc
capture confirm new variable
scalar rc_c_d_new_noc = _rc

* Option validation on `confirm [type] variable`
capture confirm variable , ex
scalar rc_c_opt_ex = _rc
capture confirm variable , exa
scalar rc_c_opt_exa = _rc
capture confirm variable , exac
scalar rc_c_opt_exac = _rc
capture confirm variable , e
scalar rc_c_opt_e = _rc
capture confirm variable , EXACT
scalar rc_c_opt_upper = _rc
capture confirm variable xy, Exact
scalar rc_c_opt_mixed = _rc
capture confirm variable , exact exact
scalar rc_c_opt_dup = _rc
capture confirm variable , , exact
scalar rc_c_opt_dblc = _rc
capture confirm variable , badopt
scalar rc_c_opt_bad = _rc
capture confirm new variable znew, badopt
scalar rc_c_new_badopt = _rc
capture confirm new variable xy, badopt
scalar rc_c_new_dup = _rc
capture confirm new variable 1bad, badopt
scalar rc_c_new_inv = _rc

* Exact matching vs abbreviations/wildcards
capture confirm variable ab
scalar rc_c_abbrev_ok = _rc
capture confirm variable ab, exact
scalar rc_c_ex_abbrev = _rc
capture confirm variable ab_only, exact
scalar rc_c_ex_ab_only = _rc
capture confirm variable x, exact
scalar rc_c_ex_x = _rc
capture confirm variable xy, exact
scalar rc_c_ex_xy = _rc
capture confirm variable b, exact
scalar rc_c_ex_b = _rc
capture confirm variable xy*, exact
scalar rc_c_ex_star = _rc
capture confirm variable x?, exact
scalar rc_c_ex_q = _rc
capture confirm variable xy-s, exact
scalar rc_c_ex_dash = _rc
capture confirm variable nomatch*, exact
scalar rc_c_ex_nomatch_star = _rc
capture confirm variable 123, exact
scalar rc_c_ex_num = _rc
capture confirm variable y* nosuch, exact
scalar rc_c_ex_wild_nosuch = _rc
capture confirm variable y* 123, exact
scalar rc_c_ex_wild_num = _rc
capture confirm variable 123 nosuch, exact
scalar rc_c_ex_num_nosuch = _rc
capture confirm variable nosuch 123, exact
scalar rc_c_ex_nosuch_num = _rc
capture confirm date variable ,
scalar rc_c_date_var = _rc
capture confirm integer variable , exact
scalar rc_c_int_var = _rc

* String type qualifiers (case-sensitive strL, str#, strN, str..string)
capture confirm str variable s
scalar rc_c_str_s = _rc
capture confirm str variable sl
scalar rc_c_str_sl = _rc
capture confirm stri variable s
scalar rc_c_stri_s = _rc
capture confirm string variable sl
scalar rc_c_string_sl = _rc
capture confirm str# variable s
scalar rc_c_strh_s = _rc
capture confirm str# variable sl
scalar rc_c_strh_sl = _rc
capture confirm str# variable xy
scalar rc_c_strh_num = _rc
capture confirm strL variable sl
scalar rc_c_strL_sl = _rc
capture confirm strL variable s
scalar rc_c_strL_s = _rc
capture confirm strl variable sl
scalar rc_c_strl_lower = _rc
capture confirm str4 variable s
scalar rc_c_str4_s = _rc
capture confirm str04 variable s
scalar rc_c_str04_s = _rc
capture confirm str5 variable s
scalar rc_c_str5_s = _rc
capture confirm str0 variable s
scalar rc_c_str0 = _rc
capture confirm str2046 variable s
scalar rc_c_str2046 = _rc

* ============================================================================
* 2. `twoway scatteri` / `pci` with `recast(...)` & post-option qualifiers
* ============================================================================
capture twoway (scatteri 1 2 4 6, recast(line)), nodraw
scalar rc_tw_sci_line = _rc
capture twoway (scatteri 1 2 4 6, recast(area)), nodraw
scalar rc_tw_sci_area = _rc
capture twoway (scatteri 1 2 4 6, recast(bar) barwidth(0.5) base(0)), nodraw
scalar rc_tw_sci_bar = _rc
capture twoway (scatteri 1 2 4 6, recast(connected)), nodraw
scalar rc_tw_sci_conn = _rc
capture twoway (scatteri 1 2 4 6, recast(spike)), nodraw
scalar rc_tw_sci_spike = _rc
capture twoway (scatteri 1 2 4 6, recast(dropline)), nodraw
scalar rc_tw_sci_drop = _rc
capture twoway (scatteri 1 2 4 6, recast(scatter)), nodraw
scalar rc_tw_sci_sc = _rc
capture twoway (scatteri 1 2 4 6, recast(dot)), nodraw
scalar rc_tw_sci_dot = _rc
capture twoway (scatteri 1 2 (3) "hi" 4 6, recast(line)), nodraw
scalar rc_tw_sci_lbl = _rc
capture twoway (scatteri 1 2 4 6, recast(line), mcolor(red)), nodraw
scalar rc_tw_sci_comma = _rc
capture twoway (scatteri 1 2 4 6, recast(bar) horizontal), nodraw
scalar rc_tw_sci_barh = _rc
capture twoway (scatteri 1 2 4 6, recast(area) horizontal), nodraw
scalar rc_tw_sci_areah = _rc
capture twoway (scatteri 1 2 4 6, recast(spike) horizontal), nodraw
scalar rc_tw_sci_spikeh = _rc
capture twoway (scatteri 1 2 4 6, recast(dropline) horizontal), nodraw
scalar rc_tw_sci_droph = _rc
capture twoway (scatteri 1 2 4 6, recast(line) horizontal), nodraw
scalar rc_tw_sci_lineh = _rc
capture twoway scatteri 1 2 4 6, horizontal nodraw
scalar rc_tw_sci_h = _rc
capture twoway (pci 1 2 4 6, recast(pcarrow)), nodraw
scalar rc_tw_pci_arr = _rc
capture twoway (pci 1 2 4 6, recast(rarea)), nodraw
scalar rc_tw_pci_rarea = _rc
capture twoway pci 1 2 4 6, horizontal nodraw
scalar rc_tw_pci_h = _rc
capture twoway (scatter y x, mcolor(blue), if g == 1, msymbol(O)), nodraw
scalar rc_tw_sc_postif = _rc
capture twoway (scatter y x, mcolor(blue), , msymbol(O)), nodraw
scalar rc_tw_sc_dblc = _rc
capture twoway line y x, lcolor(red), z, nodraw
scalar rc_tw_line_varcont = _rc
capture twoway (line y x, lcolor(red), z if g == 1), nodraw
scalar rc_tw_line_varcont_if = _rc
capture twoway (line y x, lcolor(red), sort), nodraw
scalar rc_tw_line_badcont = _rc
capture twoway (scatter y x, , mcolor(red)), nodraw
scalar rc_tw_sc_empty_opt = _rc
capture twoway (scatter y x, mcolor(blue), , , msymbol(O)), nodraw
scalar rc_tw_sc_trplc = _rc
capture twoway (scatteri 1 2 4 6, , mcolor(red)), nodraw
scalar rc_tw_sci_empty_opt = _rc
capture twoway (pci 1 2 4 6, , mcolor(red)), nodraw
scalar rc_tw_pci_empty_opt = _rc
capture twoway (pci 1 2 4 6 3 5 7 8, recast(line) horizontal), nodraw
scalar rc_tw_pci_lineh = _rc
capture twoway (scatter y x, recast(dot) horizontal), nodraw
scalar rc_tw_sc_doth = _rc
capture twoway (scatteri 1 2 4 6, recast(dot) horizontal), nodraw
scalar rc_tw_sci_doth = _rc
capture twoway (dot y x, horizontal), nodraw
scalar rc_tw_dot_h = _rc
* R3 P1: spaced-comma GraphTail vs attached-comma Main alternation
capture twoway line y x, lcolor(red) , scheme(s1mono) nodraw
scalar rc_tw_sp_scheme = _rc
capture twoway scatter z x || line y x, lcolor(red) , title("T") nodraw
scalar rc_tw_pipe_sp_title = _rc
capture twoway (line y x, lcolor(red) , legend(off)), nodraw
scalar rc_tw_paren_sp_leg = _rc
capture twoway line y x if g < 3, lcolor(red) , scheme(s1mono) nodraw
scalar rc_tw_if_sp_scheme = _rc
capture twoway line y x, , if g == 1 nodraw
scalar rc_tw_empty_sp_if = _rc
capture line y x, , scheme(s1mono) nodraw
scalar rc_tw_standalone_sp = _rc
capture twoway line y x,, z, nodraw
scalar rc_tw_att_dblc_z = _rc
capture twoway (scatteri 1 2 4 6,, mcolor(red)), nodraw
scalar rc_tw_sci_att_dblc = _rc
capture twoway scatter y x, mcolor(red) , scheme(s1mono) nodraw
scalar rc_tw_sc_sp_scheme = _rc
capture twoway (line y x, lcolor(red), scheme(s1mono)), nodraw
scalar rc_tw_att_scheme_err = _rc
capture twoway (line y x, lcolor(red) , z), nodraw
scalar rc_tw_sp_var_err = _rc
capture twoway (line y x, lcolor(red) , lcolor(blue)), nodraw
scalar rc_tw_sp_plotopt_err = _rc
capture twoway (line y x, lcolor(red) , title("T") , lpattern(dash)), nodraw
scalar rc_tw_sp3_plotopt = _rc
capture twoway (line y x, lcolor(red) , title("T") , lpattern(dash) , lcolor(blue)), nodraw
scalar rc_tw_sp4_plotopt_err = _rc
capture twoway (line y x, lcolor(red) , if g == 1 scheme(s1mono)), nodraw
scalar rc_tw_sp_if_opt = _rc
capture twoway (line y x, lcolor(red) , title("T") if g == 1 legend(off)), nodraw
scalar rc_tw_sp_opt_if_opt = _rc
capture twoway (line y x if g < 3, lcolor(red) , if g == 1), nodraw
scalar rc_tw_sp_dup_if_err = _rc
capture twoway (scatter y x, mcolor(blue), title("T")), nodraw
scalar rc_tw_att_quote_err = _rc
capture twoway (scatteri 1 2 4 6, mcolor(red) , title("T")), nodraw
scalar rc_tw_sci_sp_title = _rc
capture twoway (scatteri 1 2 4 6 3 5, mcolor(red), msymbol(X), recast(line)), nodraw
scalar rc_tw_sci_4seg_rec = _rc
capture twoway (line y x, lcolor(red) , in 1/10 title("T")), nodraw
scalar rc_tw_sp_in_opt = _rc
capture twoway (line y x, lcolor(red) , if g == 1 , title("T")), nodraw
scalar rc_tw_sp_if_sp_title = _rc
capture twoway (line y x, lcolor(red) , if g == 1, title("T")), nodraw
scalar rc_tw_sp_if_att_title = _rc
* R3 P2-1 & P3: computed kinds + pci/scatteri with recast() and horizontal
capture twoway (function y = x, recast(line) horizontal), nodraw
scalar rc_tw_fn_recl_h = _rc
capture twoway (function y = x, recast(scatter) horizontal), nodraw
scalar rc_tw_fn_recs_h = _rc
capture twoway (function y = x, recast(connected) horizontal), nodraw
scalar rc_tw_fn_recc_h = _rc
capture twoway (kdensity y, recast(line) horizontal), nodraw
scalar rc_tw_kd_recl_h = _rc
capture twoway (kdensity y, recast(scatter) horizontal), nodraw
scalar rc_tw_kd_recs_h = _rc
capture twoway (kdensity y, recast(connected) horizontal), nodraw
scalar rc_tw_kd_recc_h = _rc
capture twoway (pci 1 2 4 6, recast(pcscatter) horizontal), nodraw
scalar rc_tw_pci_recsc_h = _rc
capture twoway (scatteri 1 2 4 6, recast(scatteri) horizontal), nodraw
scalar rc_tw_sci_recsi_h = _rc
capture twoway (bar y x, recast(line) horizontal), nodraw
scalar rc_tw_bar_recl_h = _rc
capture twoway (lfit y x, recast(line) horizontal), nodraw
scalar rc_tw_lfit_recl_h = _rc

* ============================================================================
* 3. Spaced two-char comparison operators (`! =`, `~ =`, `< =`, `> =`)
* ============================================================================
capture gen byte _m5_ne = 1 if x ! = .
scalar rc_op_ne = _rc
qui count if _m5_ne == 1
scalar n_op_ne = r(N)

capture gen byte _m5_te = 1 if x ~ = .
scalar rc_op_te = _rc
qui count if _m5_te == 1
scalar n_op_te = r(N)

capture gen byte _m5_le = 1 if x < = 10
scalar rc_op_le = _rc
qui count if _m5_le == 1
scalar n_op_le = r(N)

capture gen byte _m5_ge = 1 if x > = 10
scalar rc_op_ge = _rc
qui count if _m5_ge == 1
scalar n_op_ge = r(N)

capture count if x! = .
scalar rc_op_nosp1 = _rc
scalar n_op_nosp1 = r(N)

capture count if x ! =.
scalar rc_op_nosp2 = _rc
scalar n_op_nosp2 = r(N)

capture count if x< =10
scalar rc_op_lt_mix = _rc
scalar n_op_lt_mix = r(N)

capture count if x> =10
scalar rc_op_gt_mix = _rc
scalar n_op_gt_mix = r(N)

capture scalar sc_op_tab = 1 !	= 2
scalar rc_op_tab = _rc

capture scalar sc_op_str_ne = (s ! = "ab")
scalar rc_op_str_ne = _rc

capture count if (x = = 5)
scalar rc_op_paren_eq = _rc
scalar n_op_paren_eq = r(N)

capture scalar _bad = 1 = = 1
scalar rc_op_sp_eqeq = _rc
capture scalar _bad = 1 = ! 2
scalar rc_op_rev_ne = _rc
capture scalar _bad = 1 = < 2
scalar rc_op_rev_le = _rc
capture scalar _bad = 1 = > 2
scalar rc_op_rev_ge = _rc
capture scalar _bad = 1 ! == 2
scalar rc_op_bang_eqeq = _rc
capture scalar _bad = 1 ~ == 2
scalar rc_op_tilde_eqeq = _rc
capture scalar _bad = 1 < == 2
scalar rc_op_lt_eqeq = _rc
capture scalar _bad = 1 > == 2
scalar rc_op_gt_eqeq = _rc
capture scalar _bad = 1 != = 2
scalar rc_op_ne_eq = _rc

* Block `if` / `else if` and `syntax [varlist] [=exp] [if]` with spaced `! =` / `~ =`
scalar blk_ne = 0
if 3 ! = 2 {
    scalar blk_ne = 1
}
scalar blk_te = 0
if 3 ~ = 3 {
    scalar blk_te = 9
}
else if 3 ~ = 2 {
    scalar blk_te = 2
}
program define _w2d_m5_syn_exp_if, rclass
    syntax [varlist] [=exp] [if]
    qui count `if'
    return scalar n = r(N)
    return local e `"`exp'"'
end
capture _w2d_m5_syn_exp_if x if x ! = .
scalar rc_syn_exp_if_ne = _rc
scalar n_syn_exp_if_ne = r(n)
capture _w2d_m5_syn_exp_if x if x ~ = .
scalar rc_syn_exp_if_te = _rc
scalar n_syn_exp_if_te = r(n)

* ============================================================================
* 4. Psychometrics post-option comma qualifiers (`alpha`, `factor`, `predict`, `rotate`)
* ============================================================================
replace x = _n in 1/3
capture quietly alpha x y z, std item, if g == 1
scalar rc_psy_alpha_if = _rc
scalar alpha_if_val = r(alpha)
scalar alpha_if_k = r(k)

capture quietly alpha x y z, item, in 1/15, std
scalar rc_psy_alpha_in = _rc
scalar alpha_in_val = r(alpha)

capture quietly alpha x y z, if g == 1
scalar rc_psy_alpha_bad = _rc

capture quietly factor x y z, pcf, if g == 1
scalar rc_psy_fac_if = _rc
scalar fac_if_n = e(N)
scalar fac_if_f = e(f)

capture quietly predict _m5_f1, regression, if g == 1
scalar rc_psy_pred_if = _rc
qui count if !missing(_m5_f1)
scalar pred_if_n = r(N)

capture quietly rotate, varimax, if g == 1
scalar rc_psy_rot_bad = _rc

ereturn clear
capture quietly rotate, varimax, if g == 1
scalar rc_psy_rot_noest = _rc
"#;
    let case = DiffCase::new("wave2d_m5_confirm_recast_ops_psych", script).require_scalars([
        scalar_key::scalar("rc_c_empty_sp_ex"),
        scalar_key::scalar("rc_c_empty_att_ex"),
        scalar_key::scalar("rc_c_empty_sp_c"),
        scalar_key::scalar("rc_c_empty_att_c"),
        scalar_key::scalar("rc_c_empty_noc"),
        scalar_key::scalar("rc_c_empty_new_ex"),
        scalar_key::scalar("rc_c_d_sp_ex"),
        scalar_key::scalar("rc_c_d_att_ex"),
        scalar_key::scalar("rc_c_d_var_ex"),
        scalar_key::scalar("rc_c_d_v_ex"),
        scalar_key::scalar("rc_c_d_num_ex"),
        scalar_key::scalar("rc_c_d_str_ex"),
        scalar_key::scalar("rc_c_d_new_ex"),
        scalar_key::scalar("rc_c_d_strh_ex"),
        scalar_key::scalar("rc_c_d_strL_ex"),
        scalar_key::scalar("rc_c_d_str4_ex"),
        scalar_key::scalar("rc_c_d_byte_ex"),
        scalar_key::scalar("rc_c_d_noc"),
        scalar_key::scalar("rc_c_d_num_noc"),
        scalar_key::scalar("rc_c_d_new_noc"),
        scalar_key::scalar("rc_c_opt_ex"),
        scalar_key::scalar("rc_c_opt_exa"),
        scalar_key::scalar("rc_c_opt_exac"),
        scalar_key::scalar("rc_c_opt_e"),
        scalar_key::scalar("rc_c_opt_upper"),
        scalar_key::scalar("rc_c_opt_mixed"),
        scalar_key::scalar("rc_c_opt_dup"),
        scalar_key::scalar("rc_c_opt_dblc"),
        scalar_key::scalar("rc_c_opt_bad"),
        scalar_key::scalar("rc_c_new_badopt"),
        scalar_key::scalar("rc_c_new_dup"),
        scalar_key::scalar("rc_c_new_inv"),
        scalar_key::scalar("rc_c_abbrev_ok"),
        scalar_key::scalar("rc_c_ex_abbrev"),
        scalar_key::scalar("rc_c_ex_ab_only"),
        scalar_key::scalar("rc_c_ex_x"),
        scalar_key::scalar("rc_c_ex_xy"),
        scalar_key::scalar("rc_c_ex_b"),
        scalar_key::scalar("rc_c_ex_star"),
        scalar_key::scalar("rc_c_ex_q"),
        scalar_key::scalar("rc_c_ex_dash"),
        scalar_key::scalar("rc_c_ex_nomatch_star"),
        scalar_key::scalar("rc_c_ex_num"),
        scalar_key::scalar("rc_c_ex_wild_nosuch"),
        scalar_key::scalar("rc_c_ex_wild_num"),
        scalar_key::scalar("rc_c_ex_num_nosuch"),
        scalar_key::scalar("rc_c_ex_nosuch_num"),
        scalar_key::scalar("rc_c_date_var"),
        scalar_key::scalar("rc_c_int_var"),
        scalar_key::scalar("rc_c_str_s"),
        scalar_key::scalar("rc_c_str_sl"),
        scalar_key::scalar("rc_c_stri_s"),
        scalar_key::scalar("rc_c_string_sl"),
        scalar_key::scalar("rc_c_strh_s"),
        scalar_key::scalar("rc_c_strh_sl"),
        scalar_key::scalar("rc_c_strh_num"),
        scalar_key::scalar("rc_c_strL_sl"),
        scalar_key::scalar("rc_c_strL_s"),
        scalar_key::scalar("rc_c_strl_lower"),
        scalar_key::scalar("rc_c_str4_s"),
        scalar_key::scalar("rc_c_str04_s"),
        scalar_key::scalar("rc_c_str5_s"),
        scalar_key::scalar("rc_c_str0"),
        scalar_key::scalar("rc_c_str2046"),
        scalar_key::scalar("rc_tw_sci_line"),
        scalar_key::scalar("rc_tw_sci_area"),
        scalar_key::scalar("rc_tw_sci_bar"),
        scalar_key::scalar("rc_tw_sci_conn"),
        scalar_key::scalar("rc_tw_sci_spike"),
        scalar_key::scalar("rc_tw_sci_drop"),
        scalar_key::scalar("rc_tw_sci_sc"),
        scalar_key::scalar("rc_tw_sci_dot"),
        scalar_key::scalar("rc_tw_sci_lbl"),
        scalar_key::scalar("rc_tw_sci_comma"),
        scalar_key::scalar("rc_tw_sci_barh"),
        scalar_key::scalar("rc_tw_sci_areah"),
        scalar_key::scalar("rc_tw_sci_spikeh"),
        scalar_key::scalar("rc_tw_sci_droph"),
        scalar_key::scalar("rc_tw_sci_lineh"),
        scalar_key::scalar("rc_tw_sci_h"),
        scalar_key::scalar("rc_tw_pci_arr"),
        scalar_key::scalar("rc_tw_pci_rarea"),
        scalar_key::scalar("rc_tw_pci_h"),
        scalar_key::scalar("rc_tw_sc_postif"),
        scalar_key::scalar("rc_tw_sc_dblc"),
        scalar_key::scalar("rc_tw_line_varcont"),
        scalar_key::scalar("rc_tw_line_varcont_if"),
        scalar_key::scalar("rc_tw_line_badcont"),
        scalar_key::scalar("rc_tw_sc_empty_opt"),
        scalar_key::scalar("rc_tw_sc_trplc"),
        scalar_key::scalar("rc_tw_sci_empty_opt"),
        scalar_key::scalar("rc_tw_pci_empty_opt"),
        scalar_key::scalar("rc_tw_pci_lineh"),
        scalar_key::scalar("rc_tw_sc_doth"),
        scalar_key::scalar("rc_tw_sci_doth"),
        scalar_key::scalar("rc_tw_dot_h"),
        scalar_key::scalar("rc_tw_sp_scheme"),
        scalar_key::scalar("rc_tw_pipe_sp_title"),
        scalar_key::scalar("rc_tw_paren_sp_leg"),
        scalar_key::scalar("rc_tw_if_sp_scheme"),
        scalar_key::scalar("rc_tw_empty_sp_if"),
        scalar_key::scalar("rc_tw_standalone_sp"),
        scalar_key::scalar("rc_tw_att_dblc_z"),
        scalar_key::scalar("rc_tw_sci_att_dblc"),
        scalar_key::scalar("rc_tw_sc_sp_scheme"),
        scalar_key::scalar("rc_tw_att_scheme_err"),
        scalar_key::scalar("rc_tw_sp_var_err"),
        scalar_key::scalar("rc_tw_sp_plotopt_err"),
        scalar_key::scalar("rc_tw_sp3_plotopt"),
        scalar_key::scalar("rc_tw_sp4_plotopt_err"),
        scalar_key::scalar("rc_tw_sp_if_opt"),
        scalar_key::scalar("rc_tw_sp_opt_if_opt"),
        scalar_key::scalar("rc_tw_sp_dup_if_err"),
        scalar_key::scalar("rc_tw_att_quote_err"),
        scalar_key::scalar("rc_tw_sci_sp_title"),
        scalar_key::scalar("rc_tw_sci_4seg_rec"),
        scalar_key::scalar("rc_tw_sp_in_opt"),
        scalar_key::scalar("rc_tw_sp_if_sp_title"),
        scalar_key::scalar("rc_tw_sp_if_att_title"),
        scalar_key::scalar("rc_tw_fn_recl_h"),
        scalar_key::scalar("rc_tw_fn_recs_h"),
        scalar_key::scalar("rc_tw_fn_recc_h"),
        scalar_key::scalar("rc_tw_kd_recl_h"),
        scalar_key::scalar("rc_tw_kd_recs_h"),
        scalar_key::scalar("rc_tw_kd_recc_h"),
        scalar_key::scalar("rc_tw_pci_recsc_h"),
        scalar_key::scalar("rc_tw_sci_recsi_h"),
        scalar_key::scalar("rc_tw_bar_recl_h"),
        scalar_key::scalar("rc_tw_lfit_recl_h"),
        scalar_key::scalar("rc_op_ne"),
        scalar_key::scalar("n_op_ne"),
        scalar_key::scalar("rc_op_te"),
        scalar_key::scalar("n_op_te"),
        scalar_key::scalar("rc_op_le"),
        scalar_key::scalar("n_op_le"),
        scalar_key::scalar("rc_op_ge"),
        scalar_key::scalar("n_op_ge"),
        scalar_key::scalar("rc_op_nosp1"),
        scalar_key::scalar("n_op_nosp1"),
        scalar_key::scalar("rc_op_nosp2"),
        scalar_key::scalar("n_op_nosp2"),
        scalar_key::scalar("rc_op_lt_mix"),
        scalar_key::scalar("n_op_lt_mix"),
        scalar_key::scalar("rc_op_gt_mix"),
        scalar_key::scalar("n_op_gt_mix"),
        scalar_key::scalar("rc_op_tab"),
        scalar_key::scalar("sc_op_tab"),
        scalar_key::scalar("rc_op_str_ne"),
        scalar_key::scalar("sc_op_str_ne"),
        scalar_key::scalar("rc_op_paren_eq"),
        scalar_key::scalar("n_op_paren_eq"),
        scalar_key::scalar("rc_op_sp_eqeq"),
        scalar_key::scalar("rc_op_rev_ne"),
        scalar_key::scalar("rc_op_rev_le"),
        scalar_key::scalar("rc_op_rev_ge"),
        scalar_key::scalar("rc_op_bang_eqeq"),
        scalar_key::scalar("rc_op_tilde_eqeq"),
        scalar_key::scalar("rc_op_lt_eqeq"),
        scalar_key::scalar("rc_op_gt_eqeq"),
        scalar_key::scalar("rc_op_ne_eq"),
        scalar_key::scalar("blk_ne"),
        scalar_key::scalar("blk_te"),
        scalar_key::scalar("rc_syn_exp_if_ne"),
        scalar_key::scalar("n_syn_exp_if_ne"),
        scalar_key::scalar("rc_syn_exp_if_te"),
        scalar_key::scalar("n_syn_exp_if_te"),
        scalar_key::scalar("rc_psy_alpha_if"),
        scalar_key::scalar("alpha_if_val"),
        scalar_key::scalar("alpha_if_k"),
        scalar_key::scalar("rc_psy_alpha_in"),
        scalar_key::scalar("alpha_in_val"),
        scalar_key::scalar("rc_psy_alpha_bad"),
        scalar_key::scalar("rc_psy_fac_if"),
        scalar_key::scalar("fac_if_n"),
        scalar_key::scalar("fac_if_f"),
        scalar_key::scalar("rc_psy_pred_if"),
        scalar_key::scalar("pred_if_n"),
        scalar_key::scalar("rc_psy_rot_bad"),
        scalar_key::scalar("rc_psy_rot_noest"),
    ]);
    run_wave2d(&case);

    // Structural plot-layer checks:
    // 1. `scatteri ..., recast(line)` emits `PlotLayer::Line` on an empty dataset.
    let mut session = rustata_kernel::StataSession::new(std::env::temp_dir());
    session
        .run_script("twoway (scatteri 1 2 4 6, recast(line)), nodraw\n")
        .expect("scatteri recast(line) must succeed on empty dataset");
    let plot = session
        .latest_plot()
        .expect("scatteri recast(line) must record a plot");
    assert!(
        matches!(
            plot.layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Line { points, .. }] if points == &[(2.0, 1.0), (6.0, 4.0)]
        ),
        "expected PlotLayer::Line([(2,1),(6,4)]), got {:?}",
        plot.layers
    );

    // 2. `scatteri ..., mcolor(red), recast(line)` discards the 2nd comma segment (stays Scatter).
    session
        .run_script("twoway (scatteri 1 2 4 6 3 5, mcolor(red), recast(line)), nodraw\n")
        .expect("scatteri 2nd comma must succeed");
    let plot = session.latest_plot().expect("plot");
    // The kernel draws a graph with given colors and keeps its layers in the metadata.
    let kept = |plot: &rustata_kernel::plot::PlotSpec| -> Vec<rustata_kernel::plot::PlotLayer> {
        serde_json::from_value(plot.metadata["kernel_layers"].clone()).unwrap()
    };
    let layers = kept(plot);
    assert!(
        matches!(
            layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Scatter { points, .. }] if points.len() == 3
        ),
        "expected PlotLayer::Scatter (recast in 2nd comma discarded), got {layers:?}"
    );

    // 3. `pci ..., recast(pcarrow)` keeps paired line segments with `subpath_starts`.
    session
        .run_script("twoway (pci 1 2 4 6 3 5 7 8, recast(pcarrow)), nodraw\n")
        .expect("pci recast(pcarrow) must succeed");
    let plot = session.latest_plot().expect("plot");
    assert!(
        matches!(
            plot.layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Line { points, .. }] if points.len() == 4
        ) && plot.metadata.contains_key("subpath_starts"),
        "expected paired PlotLayer::Line with subpath_starts, got layers={:?} meta={:?}",
        plot.layers,
        plot.metadata
    );

    // 4. `twoway line y x, lcolor(red), z` appends `z` to main -> 2 Line series (y vs z, x vs z),
    //    matching `twoway line y x z, lcolor(red)`.
    session
        .run_script(
            "clear\nset obs 5\ngen x = _n\ngen y = 2 * _n\ngen z = 10 - _n\n\
             twoway line y x, lcolor(red), z, nodraw\n",
        )
        .expect("twoway varlist continuation after 2nd comma must succeed");
    let p_cont = session.latest_plot().expect("plot").clone();
    session
        .run_script("twoway line y x z, lcolor(red) nodraw\n")
        .expect("twoway reference line must succeed");
    let p_ref = session.latest_plot().expect("plot");
    assert_eq!(
        kept(&p_cont).len(),
        2,
        "expected 2 line layers (y vs z, x vs z)"
    );
    assert_eq!(
        kept(&p_cont),
        kept(p_ref),
        "line y x, lcolor(red), z must match line y x z, lcolor(red)"
    );

    // 5. `twoway pci ..., horizontal` transposes its paired coordinates `(x, y) -> (y, x)`.
    session
        .run_script("clear\ntwoway pci 1 10 2 20, nodraw\n")
        .expect("pci vertical must succeed");
    let p_pci_v = session.latest_plot().expect("plot").clone();
    session
        .run_script("twoway pci 1 10 2 20, horizontal nodraw\n")
        .expect("pci horizontal must succeed");
    let p_pci_h = session.latest_plot().expect("plot").clone();
    assert!(
        matches!(
            p_pci_v.layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Line { points, .. }] if points == &[(10.0, 1.0), (20.0, 2.0)]
        ),
        "expected vertical pci [(10,1),(20,2)], got {:?}",
        p_pci_v.layers
    );
    assert!(
        matches!(
            p_pci_h.layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Line { points, .. }] if points == &[(1.0, 10.0), (2.0, 20.0)]
        ),
        "expected horizontal pci [(1,10),(2,20)], got {:?}",
        p_pci_h.layers
    );

    // 6. `twoway scatteri ..., recast(dot) horizontal` and `recast(area) horizontal` transpose points.
    session
        .run_script("twoway scatteri 1 10 2 20, recast(dot) horizontal nodraw\n")
        .expect("scatteri recast(dot) horizontal must succeed");
    let p_sidot_h = session.latest_plot().expect("plot").clone();
    assert!(
        matches!(
            p_sidot_h.layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Scatter { points, .. }] if points == &[(1.0, 10.0), (2.0, 20.0)]
        ),
        "expected horizontal scatteri dot [(1,10),(2,20)], got {:?}",
        p_sidot_h.layers
    );
    session
        .run_script("twoway scatteri 1 10 2 20, recast(area) horizontal nodraw\n")
        .expect("scatteri recast(area) horizontal must succeed");
    let p_siarea_h = session.latest_plot().expect("plot").clone();
    // The kernel draws an area whose axis leaves out the 0 at which it starts.
    let siarea_layers: Vec<rustata_kernel::plot::PlotLayer> =
        serde_json::from_value(p_siarea_h.metadata["kernel_layers"].clone()).unwrap();
    assert!(
        matches!(
            siarea_layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Area { points, .. }] if points == &[(1.0, 10.0), (2.0, 20.0)]
        ) && p_siarea_h
            .metadata
            .get("area_opts")
            .and_then(|m| m.get("0"))
            .and_then(|o| o.get("horizontal"))
            .and_then(serde_json::Value::as_bool)
            == Some(true),
        "expected horizontal scatteri area [(1,10),(2,20)] with area_opts.horizontal=true, got layers={:?} meta={:?}",
        siarea_layers,
        p_siarea_h.metadata
    );

    // 7. `scatteri ..., mcolor(red) , title("T")` applies the graph-level title, and
    //    4-segment `scatteri ..., mcolor(red), msymbol(X), recast(line)` recasts to Line.
    session
        .run_script("twoway scatteri 1 2 4 6, mcolor(red) , title(\"T\") nodraw\n")
        .expect("scatteri spaced-comma title must succeed");
    assert_eq!(
        session.latest_plot().expect("plot").title.as_deref(),
        Some("T"),
        "scatteri spaced-comma title must be applied"
    );
    session
        .run_script(
            "twoway (scatteri 1 2 4 6 3 5, mcolor(red), msymbol(X), recast(line)), nodraw\n",
        )
        .expect("scatteri 4-segment recast must succeed");
    assert!(
        matches!(
            session.latest_plot().expect("plot").layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Line { points, .. }] if points.len() == 3
        ),
        "expected PlotLayer::Line with 3 points for 4-segment scatteri recast, got {:?}",
        session.latest_plot().expect("plot").layers
    );

    // 8. `GraphTail` `if` applies only to its own plot segment, and `dot y x, horizontal` transposes.
    session
        .run_script(
            "clear\nset obs 6\ngen x = _n\ngen y = 10 * _n\ngen z = 100 * _n\ngen g = mod(_n, 2)\n\
             twoway (scatter y x, mcolor(red) , if g == 1) (scatter z x, mcolor(blue)), nodraw\n",
        )
        .expect("plot-local GraphTail if must succeed");
    let p_if_scope = kept(session.latest_plot().expect("plot"));
    assert!(
        matches!(
            p_if_scope.as_slice(),
            [
                rustata_kernel::plot::PlotLayer::Scatter { points: p1, .. },
                rustata_kernel::plot::PlotLayer::Scatter { points: p2, .. }
            ] if p1.len() == 3 && p2.len() == 6
        ),
        "expected plot-local if (3 pts vs 6 pts), got {p_if_scope:?}"
    );
    session
        .run_script("twoway scatter y x in 1/2, recast(dot) horizontal nodraw\n")
        .expect("scatter recast(dot) horizontal must succeed");
    assert!(
        matches!(
            session.latest_plot().expect("plot").layers.as_slice(),
            [rustata_kernel::plot::PlotLayer::Scatter { points, .. }] if points == &[(10.0, 1.0), (20.0, 2.0)]
        ),
        "expected horizontal dot [(10,1),(20,2)], got {:?}",
        session.latest_plot().expect("plot").layers
    );
}

#[test]
fn wave2d_m6_weighted_tabstat_and_forvalues_parity() {
    let script = r#"
clear all
set more off

* ============================================================================
* 1. Weighted `tabstat` (aweight & fweight): all 22 stats + q, abbreviations,
*    options, by(), nototal, casewise, weight filtering, and numeric edges
* ============================================================================
set obs 10
gen double x = _n^2 + mod(_n, 3) * 0.5
replace x = . in 10
gen double y = _n + 1
replace y = . in 1
gen double z = 5
gen double z0 = 0
gen double zbig = 1e8
gen double w_aw = 0.5 + mod(_n, 4) * 1.25
gen int w_fw = 1 + mod(_n, 3)
gen byte grp = cond(_n <= 5, 1, 2)
replace grp = . in 9
label define grplbl 1 "Low" 2 "High"
label values grp grplbl
gen str4 sv = "ab"

* Full 22-stat + q check under aweight
tabstat x [aw=w_aw], stats(n mean sum max min range sd var cv semean skewness kurtosis p1 p5 p10 p25 p50 p75 p90 p95 p99 iqr) save
matrix M_aw = r(StatTotal)
scalar aw_n = M_aw[1,1]
scalar aw_mean = M_aw[2,1]
scalar aw_sum = M_aw[3,1]
scalar aw_max = M_aw[4,1]
scalar aw_min = M_aw[5,1]
scalar aw_range = M_aw[6,1]
scalar aw_sd = M_aw[7,1]
scalar aw_var = M_aw[8,1]
scalar aw_cv = M_aw[9,1]
scalar aw_sem = M_aw[10,1]
scalar aw_skew = M_aw[11,1]
scalar aw_kurt = M_aw[12,1]
scalar aw_p1 = M_aw[13,1]
scalar aw_p5 = M_aw[14,1]
scalar aw_p10 = M_aw[15,1]
scalar aw_p25 = M_aw[16,1]
scalar aw_p50 = M_aw[17,1]
scalar aw_p75 = M_aw[18,1]
scalar aw_p90 = M_aw[19,1]
scalar aw_p95 = M_aw[20,1]
scalar aw_p99 = M_aw[21,1]
scalar aw_iqr = M_aw[22,1]

* Full 22-stat check under fweight
tabstat x [fw=w_fw], s(count, me, su, ma, mi, r, sd, v, cv, sem, sk, k, p1, p5, p10, p25, med, p75, p90, p95, p99, iqr) save
matrix M_fw = r(StatTotal)
scalar fw_n = M_fw[1,1]
scalar fw_mean = M_fw[2,1]
scalar fw_sum = M_fw[3,1]
scalar fw_sd = M_fw[7,1]
scalar fw_var = M_fw[8,1]
scalar fw_cv = M_fw[9,1]
scalar fw_sem = M_fw[10,1]
scalar fw_skew = M_fw[11,1]
scalar fw_kurt = M_fw[12,1]
scalar fw_p25 = M_fw[16,1]
scalar fw_p50 = M_fw[17,1]
scalar fw_p75 = M_fw[18,1]
scalar fw_iqr = M_fw[22,1]

* q expansion, duplicate stats, uppercase stats, empty s()
tabstat x [aw=w_aw], s(Mean q SD Mean) save
matrix M_q = r(StatTotal)
scalar q_rows = rowsof(M_q)
scalar q_p25 = M_q[2,1]
scalar q_p50 = M_q[3,1]
scalar q_p75 = M_q[4,1]

capture tabstat x [aw=w_aw], s() save
scalar rc_empty_s = _rc
matrix M_es = r(StatTotal)
scalar es_mean = M_es[1,1]

* Weight kind & error checks
capture tabstat x [iw=w_aw], s(mean)
scalar rc_iw = _rc
capture tabstat x [pw=w_aw], s(mean)
scalar rc_pw = _rc
capture tabstat x [aw=w_aw], s(first)
scalar rc_bad_st1 = _rc
capture tabstat x [aw=w_aw], s(p2)
scalar rc_bad_st2 = _rc
capture tabstat x [aw=w_aw], s(c)
scalar rc_bad_st3 = _rc
capture tabstat x [aw=w_aw], s(se)
scalar rc_bad_st4 = _rc
capture tabstat [aw=w_aw], s(mean)
scalar rc_novar = _rc
capture tabstat sv [aw=w_aw], s(mean)
scalar rc_strvar = _rc

* Edge cases: N=0 (missing x, positive weight), N=1, N=2, constant, constant 0, shifted 1e8
tabstat x [aw=w_aw] in 10/10, s(n mean sum sd skew kurt p50) save
matrix M_n0 = r(StatTotal)
scalar n0_n = M_n0[1,1]
scalar n0_m_miss = missing(M_n0[2,1])
scalar n0_sum = M_n0[3,1]
scalar n0_sk_miss = missing(M_n0[5,1])

tabstat x [aw=w_aw] in 1/1, s(n mean sum sd sem skew kurt p50 iqr) save
matrix M_aw1 = r(StatTotal)
scalar aw1_n = M_aw1[1,1]
scalar aw1_sd_miss = missing(M_aw1[4,1])
scalar aw1_sk_miss = missing(M_aw1[6,1])
scalar aw1_iqr = M_aw1[9,1]

tabstat x [fw=w_fw] in 1/1, s(n mean sum sd sem skew kurt p50 iqr) save
matrix M_fw1 = r(StatTotal)
scalar fw1_n = M_fw1[1,1]
scalar fw1_sd = M_fw1[4,1]
scalar fw1_sem = M_fw1[5,1]
scalar fw1_sk_miss = missing(M_fw1[6,1])

tabstat x [aw=w_aw] in 1/2, s(n mean sd sem skew kurt p25 p50 p75) save
matrix M_aw2 = r(StatTotal)
scalar aw2_mean = M_aw2[2,1]
scalar aw2_sd = M_aw2[3,1]
scalar aw2_sem = M_aw2[4,1]
scalar aw2_skew = M_aw2[5,1]
scalar aw2_kurt = M_aw2[6,1]

tabstat z [aw=w_aw] in 1/5, s(sd cv sem skew kurt) save
matrix M_cz = r(StatTotal)
scalar cz_sd = M_cz[1,1]
scalar cz_cv = M_cz[2,1]
scalar cz_sem = M_cz[3,1]
scalar cz_sk_miss = missing(M_cz[4,1])
scalar cz_ku_miss = missing(M_cz[5,1])

tabstat z0 [aw=w_aw] in 1/5, s(mean sd cv) save
matrix M_cz0 = r(StatTotal)
scalar cz0_cv_miss = missing(M_cz0[3,1])

tabstat zbig [aw=w_aw] in 1/5, s(sd skew kurt) save
matrix M_zbig = r(StatTotal)
scalar zbig_sd = M_zbig[1,1]
scalar zbig_sk_miss = missing(M_zbig[2,1])
scalar zbig_ku_miss = missing(M_zbig[3,1])

* Weights excluded by `if` vs inside `if`, zero weights, expression weights
gen double w_neg1 = cond(_n == 1, -1, 1)
gen double w_frac1 = cond(_n == 1, 1.5, 2)
gen double w_zero = cond(_n <= 3, 0, 1)
gen double w_all0 = 0
capture tabstat x if _n > 1 [aw=w_neg1], s(mean skew) save
scalar rc_neg_excl_before = _rc
capture tabstat x [aw=w_neg1] if _n > 1, s(mean skew) save
scalar rc_neg_excl_after = _rc
capture tabstat x [aw=w_neg1], s(mean)
scalar rc_neg_incl = _rc
capture tabstat y [aw=w_neg1], s(mean)
scalar rc_neg_on_missy = _rc
capture tabstat x [fw=w_frac1] if _n > 1, s(mean skew) save
scalar rc_frac_excl = _rc
capture tabstat x [fw=w_frac1], s(mean)
scalar rc_frac_incl = _rc
capture tabstat x [aw=w_all0], s(mean) save
scalar rc_allzero_aw = _rc
capture tabstat x [fw=w_all0], s(mean) save
scalar rc_allzero_fw = _rc
capture tabstat x [aw=w_aw] if x > 999, s(mean) save
scalar rc_empty_if = _rc

tabstat x [aw=w_zero], s(n mean skew kurt) save
matrix M_wz = r(StatTotal)
scalar wz_n = M_wz[1,1]
scalar wz_skew = M_wz[3,1]
scalar wz_kurt = M_wz[4,1]

tabstat x [aw=w_aw*2], s(mean sum skew kurt) save
matrix M_exw = r(StatTotal)
scalar exw_mean = M_exw[1,1]
scalar exw_sum = M_exw[2,1]
scalar exw_skew = M_exw[3,1]

* Options: casewise, nototal, by(), missing, columns, format, varwidth, labelwidth, nolabel, post-opt if
tabstat x y [aw=w_aw], by(grp) casewise s(n mean skew) save
matrix M_cwg1 = r(Stat1)
matrix M_cwgt = r(StatTotal)
scalar cwg1_n = M_cwg1[1,1]
scalar cwg1_m = M_cwg1[2,1]
scalar cwg1_sk = M_cwg1[3,1]
scalar cwgt_n = M_cwgt[1,1]
scalar cwgt_m = M_cwgt[2,1]
scalar by_lbl_ok = ("`r(name1)'" == "Low") & ("`r(name2)'" == "High")

tabstat x [aw=w_aw], by(grp) missing s(n mean) save
scalar by_miss_has3 = ("`r(name3)'" == ".")

tabstat x [aw=w_aw], by(grp) nototal s(mean skew) save
capture confirm matrix r(StatTotal)
scalar nototal_has_tot = (_rc == 0)
capture confirm matrix r(Stat1)
scalar nototal_has_s1 = (_rc == 0)

tabstat x [aw=w_aw], nototal s(mean) save
capture confirm matrix r(StatTotal)
scalar noby_nototal_has_tot = (_rc == 0)

gen double wg_zero1 = cond(grp == 1, 0, w_aw)
tabstat x [aw=wg_zero1], by(grp) s(n mean) save
scalar by_zero1_name1_high = ("`r(name1)'" == "High")
capture confirm matrix r(Stat2)
scalar by_zero1_has2 = (_rc == 0)

capture tabstat x [aw=w_aw], columns(statistics) format(%9.2f) longstub noseparator varwidth(12) labelwidth(12) s(mean skew) save
scalar rc_disp_opts = _rc
capture tabstat x [aw=w_aw], columns(bogus)
scalar rc_col_bogus = _rc
capture tabstat x [aw=w_aw], format(bogus)
scalar rc_fmt_bogus = _rc
capture tabstat x [aw=w_aw], varwidth(abc)
scalar rc_vw_bogus = _rc
capture tabstat x [aw=w_aw], labelwidth(abc)
scalar rc_lw_bogus = _rc
capture tabstat x [aw=w_aw], nolabel
scalar rc_nolabel = _rc
capture tabstat x [aw=w_aw], cw
scalar rc_cw = _rc
capture tabstat x [aw=w_aw], save(foo)
scalar rc_save_arg = _rc
capture tabstat x [aw=w_aw], s(mean), if _n <= 5
scalar rc_reloc_if = _rc

* Unweighted tabstat with subscript in `if` must NOT be hijacked by weighted dispatch!
capture tabstat x if y[2] > 0, s(mean) save
scalar rc_sub_if = _rc
matrix M_sub = r(StatTotal)
scalar sub_if_mean = M_sub[1,1]

* Floating-point cumulative-weight boundary percentiles
clear
set obs 5
gen double x = _n * 10
gen double w = 0.1 in 1/3
replace w = 0.2 in 4
replace w = 0.5 in 5
tabstat x [aw=w], s(p10 p25 p50 p75 p90 iqr) save
matrix M_fp1 = r(StatTotal)
scalar fp1_p50 = M_fp1[3,1]
scalar fp1_iqr = M_fp1[6,1]

clear
set obs 10
gen double x = _n
gen double w = 0.1
tabstat x [aw=w], s(p10 p25 p50 p75 p90) save
matrix M_fp2 = r(StatTotal)
scalar fp2_p10 = M_fp2[1,1]
scalar fp2_p25 = M_fp2[2,1]
scalar fp2_p50 = M_fp2[3,1]
scalar fp2_p75 = M_fp2[4,1]
scalar fp2_p90 = M_fp2[5,1]

* P1-1: 1e-7 weighted percentile boundary tolerance (float weights, near-tie fw, tiny middle weight)
clear
set obs 4
gen double x = mod(_n*37, 4) + 1
gen float w = cond(mod(_n,3)==0, 0.1, cond(mod(_n,3)==1, 0.2, 0.3))
tabstat x [aw=w], s(p25 p50 p75) save
matrix M_flt = r(StatTotal)
scalar flt_p25 = M_flt[1,1]
scalar flt_p50 = M_flt[2,1]
scalar flt_p75 = M_flt[3,1]

clear
set obs 2
gen double x = _n
gen double w = 2500000 + (_n == 2)
tabstat x [fw=w], s(p50) save
matrix M_fwh1 = r(StatTotal)
scalar fwh_lt_p50 = M_fwh1[1,1]

replace w = 2500000 + (_n == 1)
tabstat x [fw=w], s(p50) save
matrix M_fwh2 = r(StatTotal)
scalar fwh_gt_p50 = M_fwh2[1,1]

replace w = cond(_n == 1, 2500000, 2500002)
tabstat x [fw=w], s(p50) save
matrix M_fwm = r(StatTotal)
scalar fwh_miss_p50 = M_fwm[1,1]

clear
set obs 3
gen double x = cond(_n==1, 1, cond(_n==2, 10, 100))
gen double w = cond(_n==1, 2500000, cond(_n==2, 1, 7500000))
tabstat x [fw=w], s(p25) save
matrix M_mid1 = r(StatTotal)
scalar fwh_mid1_p25 = M_mid1[1,1]

replace w = cond(_n==1, 2500000, cond(_n==2, 2, 7500000))
tabstat x [fw=w], s(p25) save
matrix M_mid2 = r(StatTotal)
scalar fwh_mid2_p25 = M_mid2[1,1]

* P1-2, P2, P3-1, P3-3, P3-4: columns(), min abbrevs, negations, widths, s(), format(), case, dups, r(), by()
clear
set obs 10
gen double x = _n
gen double w = 1 + mod(_n, 3)
gen int g = cond(_n == 1, .a, cond(_n == 2, ., mod(_n, 2) + 1))
label define g_ext_lbl 1 "One" 2 "Two" .a "MissA"
label values g g_ext_lbl
gen strL sl = cond(_n == 1, "", cond(mod(_n, 2) == 0, "even", "odd"))
gen str4 sblank = cond(_n == 1, "", "hi")

* columns() parity (P1-2)
capture tabstat x [aw=w], s(mean sd) columns(stats)
scalar rc_col_stats = _rc
capture tabstat x [aw=w], s(mean) c(v)
scalar rc_col_v = _rc
capture tabstat x [aw=w], s(mean) c()
scalar rc_col_empty = _rc
capture tabstat x [aw=w], s(mean) columns("stats")
scalar rc_col_qstats = _rc
capture tabstat x [aw=w], s(mean) c
scalar rc_col_bare_c = _rc
capture tabstat x [aw=w], s(mean) c(V)
scalar rc_col_upper_v = _rc
capture tabstat x [aw=w], s(mean) columns(vars)
scalar rc_col_vars = _rc

* Minimum abbreviations, negations, float-spelled integer widths (P2)
capture tabstat x [aw=w], s(mean) by(g) not m la(20) va(14) lo
scalar rc_p2_combo = _rc
capture tabstat x [aw=w], s(mean) t nom nocase nolo sep la(8.0) va(1e1)
scalar rc_p2_neg_flt = _rc
capture tabstat x [aw=w], s(mean) la(-1) va(2147483647)
scalar rc_p2_i32_ok = _rc
capture tabstat x [aw=w], s(mean) la(-2147483648)
scalar rc_p2_i32_min = _rc
capture tabstat x [aw=w], s(mean) la(2147483648)
scalar rc_p2_i32_over = _rc
capture tabstat x [aw=w], s(mean) la(8.5)
scalar rc_p2_lw_frac = _rc
capture tabstat x [aw=w], s(mean) la()
scalar rc_p2_lw_empty = _rc
capture tabstat x [aw=w], s(mean) l(10)
scalar rc_p2_l_short = _rc
capture tabstat x [aw=w], s(mean) v(10)
scalar rc_p2_v_short = _rc
capture tabstat x [aw=w], s(mean) cas
scalar rc_p2_cas_short = _rc
capture tabstat x [aw=w], s(mean) nose
scalar rc_p2_nose_short = _rc

* Case sensitivity, duplicate families, bare s, s() quoting/commas, format() (P3-3)
capture tabstat x [aw=w], SAVE
scalar rc_case_save = _rc
capture tabstat x [aw=w], S(mean)
scalar rc_case_s = _rc
capture tabstat x [aw=w], nototal total
scalar rc_dup_tot = _rc
capture tabstat x [aw=w], m nom
scalar rc_dup_miss = _rc
capture tabstat x [aw=w], s(mean) stats(sd)
scalar rc_dup_s = _rc
capture tabstat x [aw=w], f f
scalar rc_dup_f = _rc
capture tabstat x [aw=w], by() by(g)
scalar rc_dup_by = _rc
capture tabstat x [aw=w], s
scalar rc_bare_s = _rc
capture tabstat x [aw=w], stats
scalar rc_bare_stats = _rc
capture tabstat x [aw=w], by
scalar rc_bare_by = _rc
capture tabstat x [aw=w], s("mean") save
scalar rc_s_q1 = _rc
capture tabstat x [aw=w], s("mean sd") save
scalar rc_s_q2_ok = (_rc == 0) & (rowsof(r(StatTotal)) == 2)
capture tabstat x [aw=w], s("mean", "sd") save
scalar rc_s_qcomma_ok = (_rc == 0) & (rowsof(r(StatTotal)) == 2)
capture tabstat x [aw=w], s(mean, sd) save
scalar rc_s_comma_sp = _rc
capture tabstat x [aw=w], s(mean,sd)
scalar rc_s_comma_nosp = _rc
capture tabstat x [aw=w], s(,)
scalar rc_s_only_comma = _rc
capture tabstat x [aw=w], s("") save
scalar rc_s_qempty = _rc
capture tabstat x [aw=w], f format
scalar rc_dup_fmt_word = _rc
capture tabstat x [aw=w], f
scalar rc_fmt_bare_f = _rc
capture tabstat x [aw=w], format("%9.2f")
scalar rc_fmt_quoted = _rc
capture tabstat x [aw=w], format(%9.2g)
scalar rc_fmt_g = _rc
capture tabstat x [aw=w], format(%12.0fc)
scalar rc_fmt_fc = _rc
capture tabstat x [aw=w], format(%td)
scalar rc_fmt_td = _rc
capture tabstat x [aw=w], format(%q)
scalar rc_fmt_q = _rc
capture tabstat x [aw=w], format(%9.20f)
scalar rc_fmt_20f = _rc
capture tabstat x [aw=w], format(%9.2ec)
scalar rc_fmt_ec = _rc

* r() clearing on every failure + preserving if x > r(mean) on valid call (P3-1)
summarize x
tabstat x [aw=w] if x > r(mean), s(n mean) save
matrix M_rm = r(StatTotal)
scalar rm_if_n = M_rm[1,1]
scalar rm_if_mean = M_rm[2,1]

summarize x
capture tabstat x [aw=w], s(badstat)
scalar rclr_badstat = missing(r(mean))
summarize x
capture tabstat x [aw=w], columns(bogus)
scalar rclr_badcol = missing(r(mean))
summarize x
capture tabstat x [aw=w], format(%q)
scalar rclr_badfmt = missing(r(mean))
summarize x
capture tabstat x [aw=w], by(nosuchvar)
scalar rclr_badby = missing(r(mean))
summarize x
capture tabstat x [iw=w], s(mean)
scalar rclr_iw = missing(r(mean))
gen double w_neg_r = cond(_n == 1, -1, 1)
summarize x
capture tabstat x [aw=w_neg_r], s(mean)
scalar rclr_r402 = missing(r(mean))
summarize x
capture tabstat [aw=w], s(mean)
scalar rclr_r100 = missing(r(mean))

* by() empty, strL, empty-string r(macros), extended missing label (P3-4)
tabstat x [aw=w], by() s(mean) save
scalar by_empty_ok = ("`r(name1)'" == "")
capture confirm matrix r(StatTotal)
scalar by_empty_tot = (_rc == 0)

tabstat x [aw=w], by(sl) s(mean) save
local sl_macs : r(macros)
scalar by_strl_nomiss_ok = ("`r(name1)'" == "even") & ("`r(name2)'" == "odd")

tabstat x [aw=w], by(sl) missing s(mean) save
local slm_macs : r(macros)
scalar by_strl_miss_ok = ("`r(name1)'" == "") & ("`r(name2)'" == "even") & ("`r(name3)'" == "odd") & (strpos(" `slm_macs' ", " name1 ") == 0)

tabstat x [aw=w], by(sblank) missing s(mean) save
local sb_macs : r(macros)
scalar by_sblank_miss_ok = ("`r(name1)'" == "") & ("`r(name2)'" == "hi") & (strpos(" `sb_macs' ", " name1 ") == 0)

tabstat x [aw=w], by(g) missing s(mean) save
scalar by_extmiss_ok = ("`r(name1)'" == "One") & ("`r(name2)'" == "Two") & ("`r(name3)'" == ".") & ("`r(name4)'" == "MissA")

* ============================================================================
* 2. `forvalues` range parsing: ==, lowercase whitespace `to`, 31-char lname
* ============================================================================
scalar fv_sum_eq2 = 0
forvalues k == 1/4 {
    scalar fv_sum_eq2 = fv_sum_eq2 + `k'
}
scalar fv_sum_eq2_nosp = 0
forv k==2(2)6 {
    scalar fv_sum_eq2_nosp = fv_sum_eq2_nosp + `k'
}
scalar fv_sum_to = 0
forvalues _i = 1 3 to 7 {
    scalar fv_sum_to = fv_sum_to + `_i'
}
scalar fv_sum_to_neg = 0
forvalues _ = -1 -2 to -4 {
    scalar fv_sum_to_neg = fv_sum_to_neg + `_'
}
scalar fv_sum_colon = 0
forvalues 1a = 5 4:2 {
    scalar fv_sum_colon = fv_sum_colon + `1a'
}
scalar fv_sum_31 = 0
forvalues a123456789012345678901234567890 = 1/3 {
    scalar fv_sum_31 = fv_sum_31 + `a123456789012345678901234567890'
}
scalar fv_fp_cnt = 0
forvalues k = 0(0.1)1 {
    scalar fv_fp_cnt = fv_fp_cnt + 1
}
scalar fv_fp_down_cnt = 0
forvalues k = 10(-0.1)9.7 {
    scalar fv_fp_down_cnt = fv_fp_down_cnt + 1
}

* Invalid `forvalues` headers verified directly under `capture { ... }`
capture {
    forvalues k = 1 2 TO 4 {
        local z = 1
    }
}
scalar rc_fv_to_upper = _rc
capture {
    forvalues k = 1 2to4 {
        local z = 1
    }
}
scalar rc_fv_to_nosp = _rc
capture {
    forvalues k = 1 2to 4 {
        local z = 1
    }
}
scalar rc_fv_to_nosp_l = _rc
capture {
    forvalues k = 1 2 to4 {
        local z = 1
    }
}
scalar rc_fv_to_nosp_r = _rc
capture {
    forvalues k = = 1/2 {
        local z = 1
    }
}
scalar rc_fv_eq_sp = _rc
capture {
    forvalues k === 1/2 {
        local z = 1
    }
}
scalar rc_fv_eq3 = _rc
capture {
    forvalues a1234567890123456789012345678901 = 1/2 {
        local z = 1
    }
}
scalar rc_fv_lname32 = _rc
capture {
    forvalues k = 1/ {
        local z = 1
    }
}
scalar rc_fv_empty_hi = _rc
capture {
    forvalues k = /3 {
        local z = 1
    }
}
scalar rc_fv_empty_lo = _rc
capture {
    forvalues k = 1 1 to 3 {
        local z = 1
    }
}
scalar rc_fv_zero_to = _rc
capture {
    forvalues k = 1 2 to 3 4 {
        local z = 1
    }
}
scalar rc_fv_extra_to = _rc
"#;
    let case = DiffCase::new("wave2d_m6_weighted_tabstat_and_forvalues", script).require_scalars([
        scalar_key::scalar("aw_n"),
        scalar_key::scalar("aw_mean"),
        scalar_key::scalar("aw_sum"),
        scalar_key::scalar("aw_max"),
        scalar_key::scalar("aw_min"),
        scalar_key::scalar("aw_range"),
        scalar_key::scalar("aw_sd"),
        scalar_key::scalar("aw_var"),
        scalar_key::scalar("aw_cv"),
        scalar_key::scalar("aw_sem"),
        scalar_key::scalar("aw_skew"),
        scalar_key::scalar("aw_kurt"),
        scalar_key::scalar("aw_p1"),
        scalar_key::scalar("aw_p5"),
        scalar_key::scalar("aw_p10"),
        scalar_key::scalar("aw_p25"),
        scalar_key::scalar("aw_p50"),
        scalar_key::scalar("aw_p75"),
        scalar_key::scalar("aw_p90"),
        scalar_key::scalar("aw_p95"),
        scalar_key::scalar("aw_p99"),
        scalar_key::scalar("aw_iqr"),
        scalar_key::scalar("fw_n"),
        scalar_key::scalar("fw_mean"),
        scalar_key::scalar("fw_sum"),
        scalar_key::scalar("fw_sd"),
        scalar_key::scalar("fw_var"),
        scalar_key::scalar("fw_cv"),
        scalar_key::scalar("fw_sem"),
        scalar_key::scalar("fw_skew"),
        scalar_key::scalar("fw_kurt"),
        scalar_key::scalar("fw_p25"),
        scalar_key::scalar("fw_p50"),
        scalar_key::scalar("fw_p75"),
        scalar_key::scalar("fw_iqr"),
        scalar_key::scalar("q_rows"),
        scalar_key::scalar("q_p25"),
        scalar_key::scalar("q_p50"),
        scalar_key::scalar("q_p75"),
        scalar_key::scalar("rc_empty_s"),
        scalar_key::scalar("es_mean"),
        scalar_key::scalar("rc_iw"),
        scalar_key::scalar("rc_pw"),
        scalar_key::scalar("rc_bad_st1"),
        scalar_key::scalar("rc_bad_st2"),
        scalar_key::scalar("rc_bad_st3"),
        scalar_key::scalar("rc_bad_st4"),
        scalar_key::scalar("rc_novar"),
        scalar_key::scalar("rc_strvar"),
        scalar_key::scalar("n0_n"),
        scalar_key::scalar("n0_m_miss"),
        scalar_key::scalar("n0_sum"),
        scalar_key::scalar("n0_sk_miss"),
        scalar_key::scalar("aw1_n"),
        scalar_key::scalar("aw1_sd_miss"),
        scalar_key::scalar("aw1_sk_miss"),
        scalar_key::scalar("aw1_iqr"),
        scalar_key::scalar("fw1_n"),
        scalar_key::scalar("fw1_sd"),
        scalar_key::scalar("fw1_sem"),
        scalar_key::scalar("fw1_sk_miss"),
        scalar_key::scalar("aw2_mean"),
        scalar_key::scalar("aw2_sd"),
        scalar_key::scalar("aw2_sem"),
        scalar_key::scalar("aw2_skew"),
        scalar_key::scalar("aw2_kurt"),
        scalar_key::scalar("cz_sd"),
        scalar_key::scalar("cz_cv"),
        scalar_key::scalar("cz_sem"),
        scalar_key::scalar("cz_sk_miss"),
        scalar_key::scalar("cz_ku_miss"),
        scalar_key::scalar("cz0_cv_miss"),
        scalar_key::scalar("zbig_sd"),
        scalar_key::scalar("zbig_sk_miss"),
        scalar_key::scalar("zbig_ku_miss"),
        scalar_key::scalar("rc_neg_excl_before"),
        scalar_key::scalar("rc_neg_excl_after"),
        scalar_key::scalar("rc_neg_incl"),
        scalar_key::scalar("rc_neg_on_missy"),
        scalar_key::scalar("rc_frac_excl"),
        scalar_key::scalar("rc_frac_incl"),
        scalar_key::scalar("rc_allzero_aw"),
        scalar_key::scalar("rc_allzero_fw"),
        scalar_key::scalar("rc_empty_if"),
        scalar_key::scalar("wz_n"),
        scalar_key::scalar("wz_skew"),
        scalar_key::scalar("wz_kurt"),
        scalar_key::scalar("exw_mean"),
        scalar_key::scalar("exw_sum"),
        scalar_key::scalar("exw_skew"),
        scalar_key::scalar("cwg1_n"),
        scalar_key::scalar("cwg1_m"),
        scalar_key::scalar("cwg1_sk"),
        scalar_key::scalar("cwgt_n"),
        scalar_key::scalar("cwgt_m"),
        scalar_key::scalar("by_lbl_ok"),
        scalar_key::scalar("by_miss_has3"),
        scalar_key::scalar("nototal_has_tot"),
        scalar_key::scalar("nototal_has_s1"),
        scalar_key::scalar("noby_nototal_has_tot"),
        scalar_key::scalar("by_zero1_name1_high"),
        scalar_key::scalar("by_zero1_has2"),
        scalar_key::scalar("rc_disp_opts"),
        scalar_key::scalar("rc_col_bogus"),
        scalar_key::scalar("rc_fmt_bogus"),
        scalar_key::scalar("rc_vw_bogus"),
        scalar_key::scalar("rc_lw_bogus"),
        scalar_key::scalar("rc_nolabel"),
        scalar_key::scalar("rc_cw"),
        scalar_key::scalar("rc_save_arg"),
        scalar_key::scalar("rc_reloc_if"),
        scalar_key::scalar("rc_sub_if"),
        scalar_key::scalar("sub_if_mean"),
        scalar_key::scalar("fp1_p50"),
        scalar_key::scalar("fp1_iqr"),
        scalar_key::scalar("fp2_p10"),
        scalar_key::scalar("fp2_p25"),
        scalar_key::scalar("fp2_p50"),
        scalar_key::scalar("fp2_p75"),
        scalar_key::scalar("fp2_p90"),
        scalar_key::scalar("flt_p25"),
        scalar_key::scalar("flt_p50"),
        scalar_key::scalar("flt_p75"),
        scalar_key::scalar("fwh_lt_p50"),
        scalar_key::scalar("fwh_gt_p50"),
        scalar_key::scalar("fwh_miss_p50"),
        scalar_key::scalar("fwh_mid1_p25"),
        scalar_key::scalar("fwh_mid2_p25"),
        scalar_key::scalar("rc_col_stats"),
        scalar_key::scalar("rc_col_v"),
        scalar_key::scalar("rc_col_empty"),
        scalar_key::scalar("rc_col_qstats"),
        scalar_key::scalar("rc_col_bare_c"),
        scalar_key::scalar("rc_col_upper_v"),
        scalar_key::scalar("rc_col_vars"),
        scalar_key::scalar("rc_p2_combo"),
        scalar_key::scalar("rc_p2_neg_flt"),
        scalar_key::scalar("rc_p2_i32_ok"),
        scalar_key::scalar("rc_p2_i32_min"),
        scalar_key::scalar("rc_p2_i32_over"),
        scalar_key::scalar("rc_p2_lw_frac"),
        scalar_key::scalar("rc_p2_lw_empty"),
        scalar_key::scalar("rc_p2_l_short"),
        scalar_key::scalar("rc_p2_v_short"),
        scalar_key::scalar("rc_p2_cas_short"),
        scalar_key::scalar("rc_p2_nose_short"),
        scalar_key::scalar("rc_case_save"),
        scalar_key::scalar("rc_case_s"),
        scalar_key::scalar("rc_dup_tot"),
        scalar_key::scalar("rc_dup_miss"),
        scalar_key::scalar("rc_dup_s"),
        scalar_key::scalar("rc_dup_f"),
        scalar_key::scalar("rc_dup_by"),
        scalar_key::scalar("rc_bare_s"),
        scalar_key::scalar("rc_bare_stats"),
        scalar_key::scalar("rc_bare_by"),
        scalar_key::scalar("rc_s_q1"),
        scalar_key::scalar("rc_s_q2_ok"),
        scalar_key::scalar("rc_s_qcomma_ok"),
        scalar_key::scalar("rc_s_comma_sp"),
        scalar_key::scalar("rc_s_comma_nosp"),
        scalar_key::scalar("rc_s_only_comma"),
        scalar_key::scalar("rc_s_qempty"),
        scalar_key::scalar("rc_dup_fmt_word"),
        scalar_key::scalar("rc_fmt_bare_f"),
        scalar_key::scalar("rc_fmt_quoted"),
        scalar_key::scalar("rc_fmt_g"),
        scalar_key::scalar("rc_fmt_fc"),
        scalar_key::scalar("rc_fmt_td"),
        scalar_key::scalar("rc_fmt_q"),
        scalar_key::scalar("rc_fmt_20f"),
        scalar_key::scalar("rc_fmt_ec"),
        scalar_key::scalar("rm_if_n"),
        scalar_key::scalar("rm_if_mean"),
        scalar_key::scalar("rclr_badstat"),
        scalar_key::scalar("rclr_badcol"),
        scalar_key::scalar("rclr_badfmt"),
        scalar_key::scalar("rclr_badby"),
        scalar_key::scalar("rclr_iw"),
        scalar_key::scalar("rclr_r402"),
        scalar_key::scalar("rclr_r100"),
        scalar_key::scalar("by_empty_ok"),
        scalar_key::scalar("by_empty_tot"),
        scalar_key::scalar("by_strl_nomiss_ok"),
        scalar_key::scalar("by_strl_miss_ok"),
        scalar_key::scalar("by_sblank_miss_ok"),
        scalar_key::scalar("by_extmiss_ok"),
        scalar_key::scalar("fv_sum_eq2"),
        scalar_key::scalar("fv_sum_eq2_nosp"),
        scalar_key::scalar("fv_sum_to"),
        scalar_key::scalar("fv_sum_to_neg"),
        scalar_key::scalar("fv_sum_colon"),
        scalar_key::scalar("fv_sum_31"),
        scalar_key::scalar("fv_fp_cnt"),
        scalar_key::scalar("fv_fp_down_cnt"),
        scalar_key::scalar("rc_fv_to_upper"),
        scalar_key::scalar("rc_fv_to_nosp"),
        scalar_key::scalar("rc_fv_to_nosp_l"),
        scalar_key::scalar("rc_fv_to_nosp_r"),
        scalar_key::scalar("rc_fv_eq_sp"),
        scalar_key::scalar("rc_fv_eq3"),
        scalar_key::scalar("rc_fv_lname32"),
        scalar_key::scalar("rc_fv_empty_hi"),
        scalar_key::scalar("rc_fv_empty_lo"),
        scalar_key::scalar("rc_fv_zero_to"),
        scalar_key::scalar("rc_fv_extra_to"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m7_hex_float_and_display_format_parity() {
    let script = r#"
clear all

* ============================================================================
* 1. Stata hexadecimal floating-point literals & Fortran d/D exponents
* ============================================================================
scalar hx_one = +1.0000000000000X+000
scalar hx_neg15 = -1.8000000000000X+000
scalar hx_low_x = 1.8x+0
scalar hx_neg_exp = 1.8X-1
scalar hx_exp_a = 1.8X+00a
scalar hx_exp_A = 1.8X+00A
scalar hx_exp_10 = 1.8X+010
scalar hx_frac_a = 1.aX+0
scalar hx_frac_A = 1.AX+0
scalar hx_e_hex = 1.eX+0
scalar hx_e2_hex = 1.e2X+0
scalar hx_d_hex = 1.dX+0
scalar hx_d2_hex = 1.d2X+0
scalar hx_e_dec = 1.e+2
scalar hx_d_dec = 1.d+2
scalar hx_1d2 = 1d2
scalar hx_1D2 = 1D2
scalar hx_15dm2 = 1.5d-2
scalar hx_p5d2 = .5d2
scalar hx_zero = +0.0000000000000X-3ff
scalar hx_zero_short = 0.0X-3ff
scalar hx_1_m3ff = 1.0X-3ff
scalar hx_sub_ok = (1.8X-3ff > 0) & (1.8X-3ff < 1e-307) & (1.0000000000001X-3ff > 0)
scalar hx_arith = 1.0X+0 + 1.8X+0 * 2 - 1.0X-001
scalar hx_sp_p1 = 1.8X + 1
scalar hx_sp_m1 = 1.8X - 1
scalar hx_sp_p0 = 1.8X+ 0
scalar hx_miss_dot = (+1.0000000000000X+3ff == .)
scalar hx_miss_a = (+1.0010000000000X+3ff == .a)
scalar hx_miss_z = (+1.01a0000000000X+3ff == .z)
scalar hx_neg_dot = missing(-1.0000000000000X+3ff)
scalar hx_maxdbl_ok = (+1.fffffffffffffX+3fe == c(maxdouble))
scalar hx_mindbl_ok = (-1.fffffffffffffX+3fe == c(mindouble))
scalar hx_epsdbl_ok = (+1.0000000000000X-034 == c(epsdouble))
scalar hx_smldbl_ok = (+1.0000000000000X-3fe == c(smallestdouble))
local hx_loc = +1.8X+000 + (-1.4X+003)
scalar hx_loc_val = `hx_loc'

* Factor-variable vs hex-float precedence
set obs 2
gen double aX = 1
gen double b = 5
gen double t_ax_b = 1.aX + b
gen double t_ax_0 = 1.aX+0
gen double t_ax_only = 1.aX
scalar hx_vs_fac_b = t_ax_b[1]
scalar hx_vs_fac_0 = t_ax_0[1]
scalar hx_vs_fac_only = t_ax_only[1]

* Malformed hex-float & d-exponent rejection
capture scalar _bad = 1.8X0
scalar rc_hx_nosign = _rc
capture scalar _bad = 1X+0
scalar rc_hx_nodot = _rc
capture scalar _bad = .8X+0
scalar rc_hx_nolead = _rc
capture scalar _bad = 2.0X+0
scalar rc_hx_lead2 = _rc
capture scalar _bad = 0.8X+0
scalar rc_hx_zero_nz = _rc
capture scalar _bad = 0.0000000000001X-3ff
scalar rc_hx_zero_sub = _rc
capture scalar _bad = 0.0X+000
scalar rc_hx_zero_p0 = _rc
capture scalar _bad = 1.123456789abcdeX+0
scalar rc_hx_14frac = _rc
capture scalar _bad = 1.0X+0000
scalar rc_hx_4exp = _rc
capture scalar _bad = 1.0X+400
scalar rc_hx_exp400 = _rc
capture scalar _bad = 1.8X+000g
scalar rc_hx_trail_g = _rc
capture scalar _bad = 0x1.8p+0
scalar rc_hx_c99 = _rc
capture scalar _bad = 1d
scalar rc_sci_1d = _rc
capture scalar _bad = 1.5d
scalar rc_sci_15d = _rc

* real() hex float parity
scalar real_hx_15 = real("+1.8000000000000X+000")
scalar real_hx_n4 = real(" -1.0X+002 ")
scalar real_hx_z = real("0.0X-3ff")
scalar real_hx_dot = (real("+1.0000000000000X+3ff") == .)
scalar real_hx_a = (real("+1.0010000000000X+3ff") == .a)
scalar real_hx_neg3ff = !missing(real("-1.0000000000000X+3ff"))
scalar real_hx_sub = (real("1.8X-3ff") > 0) & (real("1.8X-3ff") < 1e-307)
scalar real_hx_bad_sp = missing(real("1.8X + 1"))
scalar real_hx_bad_0 = missing(real("0.0000000000001X-3ff"))
scalar real_hx_bad_c99 = missing(real("0x1.8p+0"))

* ============================================================================
* 2. %21x, %16H/%16L, %8H/%8L, %tg, %~#s, legacy %d, %tb, and %t escapes
* ============================================================================
local s_21x_0 : display %21x 0
local s_21x_15 : display %21x 1.5
local s_21x_m15 : display %21x -1.5
local s_21x_dot : display %21x .
local s_21x_a : display %21x .a
local s_21x_z : display %21x .z
local s_21x_sub : display %21x 1e-308
local s_m21x : display %-21x 1.5
local s_021x : display %021x 1.5
local s_16H : display %16H 1.5
local s_16L : display %16L 1.5
local s_8H : display %8H 1.5
local s_8L : display %8L 1.5
local s_16H_dot : display %16H .
local s_8H_dot : display %8H .
local s_m16H : display %-16H 1.5
local s_m8H : display %-8H 1.5
scalar ok_21x = (`"`s_21x_0'"' == "+0.0000000000000X-3ff") ///
    & (`"`s_21x_15'"' == "+1.8000000000000X+000") ///
    & (`"`s_21x_m15'"' == "-1.8000000000000X+000") ///
    & (`"`s_21x_dot'"' == "+1.0000000000000X+3ff") ///
    & (`"`s_21x_a'"' == "+1.0010000000000X+3ff") ///
    & (`"`s_21x_z'"' == "+1.01a0000000000X+3ff") ///
    & (`"`s_21x_sub'"' == "+0.730d67819e8d2X-3ff")
scalar ok_21x_alt = (`"`s_m21x'"' == "1.50000000000000e+00 ") ///
    & (`"`s_021x'"' == " 1.50000000000000e+00")
scalar ok_hex_hl = (`"`s_16H'"' == "3ff8000000000000") ///
    & (`"`s_16L'"' == "000000000000f83f") ///
    & (`"`s_8H'"' == "3fc00000") ///
    & (`"`s_8L'"' == "0000c03f") ///
    & (`"`s_16H_dot'"' == "7fe0000000000000") ///
    & (`"`s_8H_dot'"' == "7f800000") ///
    & (`"`s_m16H'"' == "1.500000000e+00 ") ///
    & (`"`s_m8H'"' == "1.5e+00 ")
scalar ok_str_21x = (string(1.5, "%21x") == "+1.8000000000000X+000") ///
    & (string(., "%21x") == "+1.0000000000000X+3ff") ///
    & (string(1.5, "%16H") == "3ff8000000000000") ///
    & (string(1.5, "%9.20f") == "") ///
    & (string(1.5, "%tdB") == "") ///
    & (string(1.5, "bogus") == "")

* %t escapes (!, +, (, ), [, ], %, ", =, #, ;, ', *, trailing comma)
local d_esc1 : display %tdCCYY!-NN!-DD 20000
local d_esc2 : display %tdCCYY+NN+DD 20000
local d_esc3 : display %td!(CCYY!) 20000
local d_esc4 : display %tdCCYY!(NN 20000
local d_esc5 : display %tdCCYY!)NN 20000
local d_esc6 : display %tdCCYY![NN 20000
local d_esc7 : display %tdCCYY!]NN 20000
local d_esc8 : display %tdCCYY!%NN 20000
local d_esc9 : display %tdCCYY!+NN 20000
local d_esc10 : display %tdCCYY!*NN 20000
local d_esc11 : display %tdCCYY!- 20000
local d_esc12 : display %tdCCYY-NN-DD, 20000
local d_esc13 : display %tcHH:MM:SS!+!0!0:!0!0 20000
local d_esc14 : display %td!B 20000
local d_esc15 = string(20000, "%tdMon! DD,! CCYY")
scalar ok_td_escapes = (`"`d_esc1'"' == "2014-10-04") ///
    & (`"`d_esc2'"' == "20141004") ///
    & (`"`d_esc3'"' == "(2014)") ///
    & (`"`d_esc4'"' == "2014(10") ///
    & (`"`d_esc5'"' == "2014)10") ///
    & (`"`d_esc6'"' == "2014[10") ///
    & (`"`d_esc7'"' == "2014]10") ///
    & (`"`d_esc8'"' == "2014%10") ///
    & (`"`d_esc9'"' == "2014+10") ///
    & (`"`d_esc10'"' == "2014*10") ///
    & (`"`d_esc11'"' == "2014-") ///
    & (`"`d_esc12'"' == "2014-10-04,") ///
    & (`"`d_esc13'"' == "00:00:20+00:00") ///
    & (`"`d_esc14'"' == "B") ///
    & (`"`d_esc15'"' == "Oct 04, 2014")

* Legacy %d, %tg, %~#s
scalar jan5 = mdy(1, 5, 2014)
local ld1 : display %dD_m_Y 20000
local ld2 : display %dN/D/Y 20000
local ld3 : display %dCY 20000
local ld4 : display %dD_M_CY jan5
local ld5 : display %-dD_M_CY jan5
local ld6 : display %dn/d/Y jan5
local ld7 : display %dJ jan5
local ld8 : display %dCY!a 20000
local tg1 : display %tg 123.45
local tg2 : display %-tg 123.45
local cs1 : display %~5s "ab"
local cs2 : display %~6s "ab"
local cs3 : display %~9s "hi"
local cs4 : display %~5s "abcdef"
local cs5 : display %~9s 1
scalar ok_legacy_d = (`"`ld1'"' == "04 Oct 14") ///
    & (`"`ld2'"' == "10/04/14") ///
    & (`"`ld3'"' == "2014") ///
    & (`"`ld4'"' == "  05 January 2014") ///
    & (`"`ld5'"' == "05 January 2014  ") ///
    & (`"`ld6'"' == "  1/5/14") ///
    & (`"`ld7'"' == "005") ///
    & (`"`ld8'"' == "2014a")
scalar ok_tg_center = (`"`tg1'"' == "   123.45") ///
    & (`"`tg2'"' == "   123.45") ///
    & (`"`cs1'"' == " ab  ") ///
    & (`"`cs2'"' == "  ab  ") ///
    & (`"`cs3'"' == "   hi    ") ///
    & (`"`cs4'"' == "abcdef") ///
    & (`"`cs5'"' == "1")

* Display token-splitting & error-code parity (r(120) vs r(198))
local ds_adj : display "a"%9.2f 1.5
local ds_csp : display %9.2f , 3.14
local ds_eq : display %9.2f = 3.14
scalar ok_disp_valid = (`"`ds_adj'"' == "a     1.50") ///
    & (`"`ds_csp'"' == "      3.14") ///
    & (`"`ds_eq'"' == "     3.14")

capture local _x : display %foo 1
scalar rc_disp_foo = _rc
capture local _x : display %foo
scalar rc_disp_foo_bare = _rc
capture local _x : display % 1
scalar rc_disp_pct = _rc
capture local _x : display 10 % 3
scalar rc_disp_mod = _rc
capture local _x : display %9.2f(3.14)
scalar rc_disp_paren = _rc
capture local _x : display %9.2f"hi"
scalar rc_disp_quote = _rc
capture local _x : display %9.2f, 3.14
scalar rc_disp_comma = _rc
capture local _x : display %9.2f=3.14
scalar rc_disp_eq_glue = _rc
capture local _x : display %9.20f 1
scalar rc_disp_9_20f = _rc
capture local _x : display %9.2ec 1
scalar rc_disp_9_2ec = _rc
capture local _x : display %tdB 20000
scalar rc_disp_tdB = _rc
capture local _x : display %tdCCYY! 20000
scalar rc_disp_trail_bang = _rc
capture local _x : display %dQ 20000
scalar rc_disp_dQ = _rc
capture local _x : display %20x 1.5
scalar rc_disp_20x = _rc
capture local _x : display %-tbsimple 1
scalar rc_disp_neg_tb = _rc
capture local _x : display (10 % 3)
scalar rc_disp_paren_mod = _rc
capture local _x : display 1%9.2f 2
scalar rc_disp_1pct = _rc
capture local _x : display = %9.2f 3.14
scalar rc_disp_eq_fmt = _rc

* format command & tabstat format() (closing M6 R2 P2) & strict < tol edge (P3-1)
clear
set obs 2
gen double d = 20000 + _n
gen double w = cond(_n == 1, 4999999, 5000001)
gen str10 st = "hi"
capture format d %dD_m_Y
scalar rc_fmt_cmd_d = _rc
capture format d %tg
scalar rc_fmt_cmd_tg = _rc
capture format d %21x
scalar rc_fmt_cmd_21x = _rc
capture format d %021x
scalar rc_fmt_cmd_021x = _rc
capture format d %16H
scalar rc_fmt_cmd_16H = _rc
capture format d %tbsimple
scalar rc_fmt_cmd_tb = _rc
capture format st %~9s
scalar rc_fmt_cmd_cs = _rc
capture format st %~9.2f
scalar rc_fmt_cmd_bad_cs = _rc
capture format d %9.20f
scalar rc_fmt_cmd_bad_num = _rc
capture format d %tdB
scalar rc_fmt_cmd_bad_td = _rc

capture tabstat d [aw=w], s(min max) f(%dD_m_Y)
scalar rc_ts_d = _rc
capture tabstat d [aw=w], s(min max) f(%tg)
scalar rc_ts_tg = _rc
capture tabstat d [aw=w], s(min max) f(%~9s)
scalar rc_ts_cs = _rc
capture tabstat d [aw=w], s(min max) f(%tbsimple)
scalar rc_ts_tb = _rc
capture tabstat d [aw=w], s(min max) f(%021x)
scalar rc_ts_021x = _rc
capture tabstat d [aw=w], s(min max) f(%tdB)
scalar rc_ts_tdB = _rc

gen double x = _n
tabstat x [fw=w], s(p50) save
matrix M_edge = r(StatTotal)
scalar ts_edge_strict = M_edge[1,1]

* ============================================================================
* 3. R2 regressions & edge cases (P1-1 factor fx/dx, P1-2/P2-2 legacy %t & modern %d, P2-1 %0#s, P3s)
* ============================================================================
* P1-1: factor-level indicators on [0-9a-f]+x variable names vs 1.fx hex float
clear
set obs 6
gen byte fx = 1 + mod(_n, 3)
gen byte dx = 1 + mod(_n, 2)
gen double y = _n
gen byte z1 = 2.fx + 1
count if 3.fx - 1
scalar p1_cnt_3fx = r(N)
quietly regress y i.fx if 2.dx + 2.fx
scalar p1_reg_n = e(N)
gen byte z2 = 2.dx+2.fx
gen double z3 = 10.fx + 1
gen double z4 = 0.fx - 1
gen double z5 = 1.fx + 1
scalar p1_z1_1 = z1[1]
scalar p1_z2_1 = z2[1]
scalar p1_z3_1 = z3[1]
scalar p1_z4_1 = z4[1]
scalar p1_z5_1 = z5[1]

* P1-2 & P2-2: legacy codes across all %t<unit> + modern codes in %d + mixed rejections
clear
set obs 1
gen double d = 20000
capture format d %tdD_m_Y
scalar rc_p1_fmt_td_leg = _rc
local td_leg1 : display %tdD_m_Y 20000
local td_leg2 = string(20000, "%tdN/D/Y")
local td_leg3 = string(., "%tdD_m_Y")
local td_leg4 = string(20000, "%tdDD_m_Y")
local td_leg5 : display %tdC 20000
local td_leg6 : display %dC 20000
local td_leg7 : display %dDDmonCCYY 20000
local td_leg8 : display %dCCYY-NN-DD 20000
local td_leg9 : display %dMonth_dd,_CCYY 20000
local td_leg10 : display %tcD_m_Y 20000
local td_leg11 : display %tmCY!mm 20000
local td_leg12 : display %tdD'm_Y 20000
local td_leg13 : display %tdCCYY'NN_DD 20000
local td_leg14 : display %tdCCYY\NN_DD 20000
scalar ok_td_legacy_all = (`"`td_leg1'"' == "04 Oct 14") ///
    & (`"`td_leg2'"' == "10/04/14") ///
    & (`"`td_leg3'"' == ".") ///
    & (`"`td_leg4'"' == "0404 Oct 14") ///
    & (`"`td_leg5'"' == "20") ///
    & (`"`td_leg6'"' == "20") ///
    & (`"`td_leg7'"' == "04oct2014") ///
    & (`"`td_leg8'"' == "2014-10-04") ///
    & (`"`td_leg9'"' == "   October 4, 2014") ///
    & (`"`td_leg10'"' == "01 Jan 60") ///
    & (`"`td_leg11'"' == "3626mSep") ///
    & (`"`td_leg12'"' == "04'Oct 14") ///
    & (`"`td_leg13'"' == "2014'10 04") ///
    & (`"`td_leg14'"' == "2014\10 04")
capture tabstat d [aw=d], s(min) format(%tdD_m_Y)
scalar rc_p1_ts_td_leg = _rc
capture mata: st_varformat("d", "%tdmCY")
scalar rc_p1_mata_td_leg = _rc
capture local _bad : display %tdMonth_D 20000
scalar rc_p1_mix_md = _rc
capture local _bad : display %tcD_m_Y_HH:MM 20000
scalar rc_p1_mix_tc = _rc
capture local _bad : display %tdD+m+Y 20000
scalar rc_p1_leg_plus = _rc
capture local _bad : display %dD+m 20000
scalar rc_p2_d_plus = _rc
capture local _bad : display %tdD\m_Y 20000
scalar rc_p2_leg_bslash = _rc

* P2-1: %0#s, %-0#s, %~0#s bounds
gen str5 s = "ab"
capture format s %09s
scalar rc_p2_s_09 = _rc
capture format s %-09s
scalar rc_p2_s_m09 = _rc
capture format s %~09s
scalar rc_p2_s_t09 = _rc
capture format s %0244s
scalar rc_p2_s_0244 = _rc
capture format s %0999s
scalar rc_p2_s_0999 = _rc
capture format s %0009s
scalar rc_p2_s_0009 = _rc
capture format s %0s
scalar rc_p2_s_0 = _rc
capture format s %00s
scalar rc_p2_s_00 = _rc
capture format s %01000s
scalar rc_p2_s_01000 = _rc
capture format s %02045s
scalar rc_p2_s_02045 = _rc
capture format s %-02045s
scalar rc_p2_s_m02045 = _rc
local s0_1 : display %09s "ab"
local s0_2 : display %-09s "ab"
local s0_3 : display %~09s "ab"
scalar ok_s0_disp = (`"`s0_1'"' == "       ab") & (`"`s0_2'"' == "ab       ") & (`"`s0_3'"' == "   ab    ")

* P3-1, P3-4, P3-5: %tb fallback display, spaced scientific exponent, %8H/%8L negative underflow
local tb_plain : display %tbxyz 5
local tb_coded : display %tbxyz:CCYY-NN-DD 5
scalar ok_tb_plain = (`"`tb_plain'"' == "        5") & (`"`tb_coded'"' == "         5")
scalar p3_sci_d_sp = 1d+ 3
scalar p3_sci_e_sp = 1e + 3
scalar p3_sci_dotd_sp = 1.d+ 3
local u8h : display %8H -1e-100
local u8l : display %8L -1e-100
scalar ok_u8_neg_under = (`"`u8h'"' == "80000000") & (`"`u8l'"' == "00000080")

* ============================================================================
* 4. R3 P1: failed numeric literal after `-` falls back to factor indicator
* ============================================================================
clear
set obs 12
gen byte d = mod(_n, 2)
gen byte D = mod(_n, 2)
gen byte e = mod(_n, 2)
gen byte dx = mod(_n, 3)
gen byte fx = mod(_n, 4)
gen double age = 20 + _n
gen double r3_a1 = 1.d - 0.5
gen double r3_a1n = 1.d-0.5
gen double r3_a2 = 1.d - 0.d
gen double r3_a2D = 1.D - 0.5
gen double r3_a2e = 2.e - 1.5
gen double r3_a2ed = 1.d - .5
gen double r3_a3 = 1.dx - 0.5
gen double r3_a3n = 1.dx-0.5
gen double r3_a4 = 1.dx - 2.dx
gen double r3_a5 = 1.fx - age
count if 1.dx - 1.fx
scalar r3_cnt_dx_fx = r(N)
gen double r3_fx_400 = 1.fx - 400
gen double r3_fx_0000 = 1.fx - 0000
gen double r3_d_1d2 = 1.d - 1d2
gen double r3_d_1ep2 = 1.d - 1.e+2
gen double r3_dx_hx = 1.dx - 1.8X+0
gen double r3_d_page = 1.d + age
* Valid literals must stay literals!
gen double r3_lit_dx1 = 1.dx - 1
gen double r3_lit_fx3ff = 1.fx - 3ff
gen double r3_lit_d0 = 1.d - 0
gen double r3_lit_2e10 = 2.e + 10
scalar r3_v_a1 = r3_a1[1]
scalar r3_v_a1n = r3_a1n[1]
scalar r3_v_a2 = r3_a2[1]
scalar r3_v_a2D = r3_a2D[1]
scalar r3_v_a2e = r3_a2e[1]
scalar r3_v_a2ed = r3_a2ed[1]
scalar r3_v_a3 = r3_a3[1]
scalar r3_v_a3n = r3_a3n[1]
scalar r3_v_a4 = r3_a4[1]
scalar r3_v_a5 = r3_a5[1]
scalar r3_v_fx_400 = r3_fx_400[1]
scalar r3_v_fx_0000 = r3_fx_0000[1]
scalar r3_v_d_1d2 = r3_d_1d2[1]
scalar r3_v_d_1ep2 = r3_d_1ep2[1]
scalar r3_v_dx_hx = r3_dx_hx[1]
scalar r3_v_d_page = r3_d_page[1]
scalar r3_v_lit_dx1 = r3_lit_dx1[1]
scalar r3_v_lit_fx3ff_ok = (r3_lit_fx3ff[1] > 0) & (r3_lit_fx3ff[1] < 1e-307)
scalar r3_v_lit_d0 = r3_lit_d0[1]
scalar r3_v_lit_2e10 = r3_lit_2e10[1]
capture gen double _r3_bad1 = 1.0X - 0.5
scalar rc_r3_10X_m05 = _rc
capture gen double _r3_bad2 = 1.8X - 400
scalar rc_r3_18X_m400 = _rc
capture gen double _r3_bad3 = 1.fx - 000g
scalar rc_r3_1fx_m000g = _rc
* R3 P3-1: legacy `hh` renders two half-years, not 12-hour clock
local r3_cyhh : display %tdCYhh 19847
scalar ok_r3_cyhh = (`"`r3_cyhh'"' == "201411")

* ============================================================================
* 5. R4 P1-1 & P1-2: `1.<hex>x - <sci literal>` & `#N.{d,e,D,E} - <int>`
* ============================================================================
clear
set obs 12
gen byte d = mod(_n, 2)
gen byte D = mod(_n, 2)
gen byte e = mod(_n, 3)
gen byte E = mod(_n, 3)
gen byte g = mod(_n, 2)
gen byte dx = mod(_n, 3)
gen byte fx = mod(_n, 4)
gen double x = _n / 4

* P1-1: `1.<hex>x - <sci literal>` (multi-row check + scalar + count if + spaces + d/D/E)
gen double r4_dx_1em3 = 1.dx - 1e-3
scalar r4_dx_1em3_1 = r4_dx_1em3[1]
scalar r4_dx_1em3_2 = r4_dx_1em3[2]
gen double r4_fx_2em5 = 1.fx - 2e-5
scalar r4_fx_2em5_1 = r4_fx_2em5[1]
scalar r4_fx_2em5_2 = r4_fx_2em5[2]
gen double r4_dx_1ep3 = 1.dx-1e+3
scalar r4_dx_1ep3_1 = r4_dx_1ep3[1]
scalar r4_dx_1ep3_2 = r4_dx_1ep3[2]
gen double r4_fx_12Em3 = 1.fx - 12E-3
scalar r4_fx_12Em3_1 = r4_fx_12Em3[1]
scalar r4_fx_12Em3_2 = r4_fx_12Em3[2]
gen double r4_dx_1dm3 = 1.dx - 1d-3
scalar r4_dx_1dm3_1 = r4_dx_1dm3[1]
scalar r4_dx_1dm3_2 = r4_dx_1dm3[2]
gen double r4_dx_sp_m3 = 1.dx - 1e - 3
scalar r4_dx_sp_m3_1 = r4_dx_sp_m3[1]
scalar r4_dx_sp_m3_2 = r4_dx_sp_m3[2]
gen double r4_dx_0em3 = 1.dx - 0e-3
scalar r4_dx_0em3_1 = r4_dx_0em3[1]
scalar r4_dx_0em3_2 = r4_dx_0em3[2]
count if 1.dx - 1e-8 > 0
scalar r4_cnt_dx_1em8 = r(N)
scalar r4_sc_dx_1em3 = 1.dx - 1e-3

* P1-1 controls that must remain literals or error cleanly
gen double r4_lit_1e = 1.dx - 1e
scalar r4_lit_1e_ok = (abs(r4_lit_1e[1] - 1.688022166490555e-9) < 1e-18) & (r4_lit_1e[1] == r4_lit_1e[2])
gen double r4_lit_1e1m3 = 1.dx - 1e1-3
scalar r4_lit_1e1m3_1 = r4_lit_1e1m3[1]
gen double r4_lit_1emx = 1.dx - 1e-x
scalar r4_lit_1emx_1 = r4_lit_1emx[1]
scalar r4_lit_1emx_2 = r4_lit_1emx[2]
gen double r4_lit_fx_p1em3 = 1.fx + 1e-3
scalar r4_lit_fx_p1em3_1 = r4_lit_fx_p1em3[1]
scalar r4_lit_fx_p1em3_eq = (r4_lit_fx_p1em3[1] == r4_lit_fx_p1em3[2])
gen double r4_fac_123em3 = 1.dx - 123e-3
scalar r4_fac_123em3_1 = r4_fac_123em3[1]
scalar r4_fac_123em3_2 = r4_fac_123em3[2]
gen double r4_fac_10em3 = 1.dx - 1.0e-3
scalar r4_fac_10em3_1 = r4_fac_10em3[1]
scalar r4_fac_10em3_2 = r4_fac_10em3[2]
capture gen double _r4_bad_0X_m = 1.0X - 1e-3
scalar rc_r4_0X_m1em3 = _rc
capture gen double _r4_bad_0X_p = 1.0X + 1e+3
scalar rc_r4_0X_p1ep3 = _rc
capture gen double _r4_bad_dx_35 = 1.dx - 1e-3.5
scalar rc_r4_dx_1em35 = _rc

* P1-2: interactions ending in N.{d,e,D,E} minus an integer (multi-row check + count if)
gen double r4_i_gd = 1.g#1.d - 1
scalar r4_i_gd_1 = r4_i_gd[1]
scalar r4_i_gd_2 = r4_i_gd[2]
gen double r4_i_gd_ns = 1.g#1.d-1
scalar r4_i_gd_ns_1 = r4_i_gd_ns[1]
scalar r4_i_gd_ns_2 = r4_i_gd_ns[2]
gen double r4_i_cxd = c.x#1.d - 2
scalar r4_i_cxd_1 = r4_i_cxd[1]
scalar r4_i_cxd_2 = r4_i_cxd[2]
scalar r4_i_cxd_3 = r4_i_cxd[3]
gen double r4_i_g2e = 1.g#2.e - 10
scalar r4_i_g2e_1 = r4_i_g2e[1]
scalar r4_i_g2e_2 = r4_i_g2e[2]
gen double r4_i_g1E = 1.g#1.E - 1
scalar r4_i_g1E_1 = r4_i_g1E[1]
scalar r4_i_g1E_2 = r4_i_g1E[2]
gen double r4_i_g1D = 1.g#1.D - 1
scalar r4_i_g1D_1 = r4_i_g1D[1]
scalar r4_i_g1D_2 = r4_i_g1D[2]
gen double r4_i_3way = 1.dx#1.g#1.d - 1
scalar r4_i_3way_1 = r4_i_3way[1]
scalar r4_i_3way_2 = r4_i_3way[2]
gen double r4_i_bare = g#1.d - 1
scalar r4_i_bare_1 = r4_i_bare[1]
scalar r4_i_bare_2 = r4_i_bare[2]
count if 1.g#1.d - 1 == 0
scalar r4_cnt_gd_m1 = r(N)
capture gen double _r4_bad_i_p1 = 1.g#1.e + 1
scalar rc_r4_i_ge_p1_nz = (_rc != 0)
capture gen double _r4_bad_idx_p1 = 1.g#1.dx + 1
scalar rc_r4_idx_p1_nz = (_rc != 0)
capture gen double _r4_bad_0dx_p1 = 0.dx + 1
scalar rc_r4_0dx_p1_nz = (_rc != 0)
capture gen double _r4_bad_fx_p1ep3 = 1.fx + 1e+3
scalar rc_r4_fx_p1ep3_nz = (_rc != 0)
gen double r4_0dx_m1em3 = 0.dx - 1e-3
scalar r4_0dx_m1em3_1 = r4_0dx_m1em3[1]
scalar r4_0dx_m1em3_3 = r4_0dx_m1em3[3]
"#;
    let case = DiffCase::new("wave2d_m7_hex_float_and_display_format", script).require_scalars([
        scalar_key::scalar("hx_one"),
        scalar_key::scalar("hx_neg15"),
        scalar_key::scalar("hx_low_x"),
        scalar_key::scalar("hx_neg_exp"),
        scalar_key::scalar("hx_exp_a"),
        scalar_key::scalar("hx_exp_A"),
        scalar_key::scalar("hx_exp_10"),
        scalar_key::scalar("hx_frac_a"),
        scalar_key::scalar("hx_frac_A"),
        scalar_key::scalar("hx_e_hex"),
        scalar_key::scalar("hx_e2_hex"),
        scalar_key::scalar("hx_d_hex"),
        scalar_key::scalar("hx_d2_hex"),
        scalar_key::scalar("hx_e_dec"),
        scalar_key::scalar("hx_d_dec"),
        scalar_key::scalar("hx_1d2"),
        scalar_key::scalar("hx_1D2"),
        scalar_key::scalar("hx_15dm2"),
        scalar_key::scalar("hx_p5d2"),
        scalar_key::scalar("hx_zero"),
        scalar_key::scalar("hx_zero_short"),
        scalar_key::scalar("hx_1_m3ff"),
        scalar_key::scalar("hx_sub_ok"),
        scalar_key::scalar("hx_arith"),
        scalar_key::scalar("hx_sp_p1"),
        scalar_key::scalar("hx_sp_m1"),
        scalar_key::scalar("hx_sp_p0"),
        scalar_key::scalar("hx_miss_dot"),
        scalar_key::scalar("hx_miss_a"),
        scalar_key::scalar("hx_miss_z"),
        scalar_key::scalar("hx_neg_dot"),
        scalar_key::scalar("hx_maxdbl_ok"),
        scalar_key::scalar("hx_mindbl_ok"),
        scalar_key::scalar("hx_epsdbl_ok"),
        scalar_key::scalar("hx_smldbl_ok"),
        scalar_key::scalar("hx_loc_val"),
        scalar_key::scalar("hx_vs_fac_b"),
        scalar_key::scalar("hx_vs_fac_0"),
        scalar_key::scalar("hx_vs_fac_only"),
        scalar_key::scalar("rc_hx_nosign"),
        scalar_key::scalar("rc_hx_nodot"),
        scalar_key::scalar("rc_hx_nolead"),
        scalar_key::scalar("rc_hx_lead2"),
        scalar_key::scalar("rc_hx_zero_nz"),
        scalar_key::scalar("rc_hx_zero_sub"),
        scalar_key::scalar("rc_hx_zero_p0"),
        scalar_key::scalar("rc_hx_14frac"),
        scalar_key::scalar("rc_hx_4exp"),
        scalar_key::scalar("rc_hx_exp400"),
        scalar_key::scalar("rc_hx_trail_g"),
        scalar_key::scalar("rc_hx_c99"),
        scalar_key::scalar("rc_sci_1d"),
        scalar_key::scalar("rc_sci_15d"),
        scalar_key::scalar("real_hx_15"),
        scalar_key::scalar("real_hx_n4"),
        scalar_key::scalar("real_hx_z"),
        scalar_key::scalar("real_hx_dot"),
        scalar_key::scalar("real_hx_a"),
        scalar_key::scalar("real_hx_neg3ff"),
        scalar_key::scalar("real_hx_sub"),
        scalar_key::scalar("real_hx_bad_sp"),
        scalar_key::scalar("real_hx_bad_0"),
        scalar_key::scalar("real_hx_bad_c99"),
        scalar_key::scalar("ok_21x"),
        scalar_key::scalar("ok_21x_alt"),
        scalar_key::scalar("ok_hex_hl"),
        scalar_key::scalar("ok_str_21x"),
        scalar_key::scalar("ok_td_escapes"),
        scalar_key::scalar("ok_legacy_d"),
        scalar_key::scalar("ok_tg_center"),
        scalar_key::scalar("ok_disp_valid"),
        scalar_key::scalar("rc_disp_foo"),
        scalar_key::scalar("rc_disp_foo_bare"),
        scalar_key::scalar("rc_disp_pct"),
        scalar_key::scalar("rc_disp_mod"),
        scalar_key::scalar("rc_disp_paren"),
        scalar_key::scalar("rc_disp_quote"),
        scalar_key::scalar("rc_disp_comma"),
        scalar_key::scalar("rc_disp_eq_glue"),
        scalar_key::scalar("rc_disp_9_20f"),
        scalar_key::scalar("rc_disp_9_2ec"),
        scalar_key::scalar("rc_disp_tdB"),
        scalar_key::scalar("rc_disp_trail_bang"),
        scalar_key::scalar("rc_disp_dQ"),
        scalar_key::scalar("rc_disp_20x"),
        scalar_key::scalar("rc_disp_neg_tb"),
        scalar_key::scalar("rc_disp_paren_mod"),
        scalar_key::scalar("rc_disp_1pct"),
        scalar_key::scalar("rc_disp_eq_fmt"),
        scalar_key::scalar("rc_fmt_cmd_d"),
        scalar_key::scalar("rc_fmt_cmd_tg"),
        scalar_key::scalar("rc_fmt_cmd_21x"),
        scalar_key::scalar("rc_fmt_cmd_021x"),
        scalar_key::scalar("rc_fmt_cmd_16H"),
        scalar_key::scalar("rc_fmt_cmd_tb"),
        scalar_key::scalar("rc_fmt_cmd_cs"),
        scalar_key::scalar("rc_fmt_cmd_bad_cs"),
        scalar_key::scalar("rc_fmt_cmd_bad_num"),
        scalar_key::scalar("rc_fmt_cmd_bad_td"),
        scalar_key::scalar("rc_ts_d"),
        scalar_key::scalar("rc_ts_tg"),
        scalar_key::scalar("rc_ts_cs"),
        scalar_key::scalar("rc_ts_tb"),
        scalar_key::scalar("rc_ts_021x"),
        scalar_key::scalar("rc_ts_tdB"),
        scalar_key::scalar("ts_edge_strict"),
        scalar_key::scalar("p1_cnt_3fx"),
        scalar_key::scalar("p1_reg_n"),
        scalar_key::scalar("p1_z1_1"),
        scalar_key::scalar("p1_z2_1"),
        scalar_key::scalar("p1_z3_1"),
        scalar_key::scalar("p1_z4_1"),
        scalar_key::scalar("p1_z5_1"),
        scalar_key::scalar("rc_p1_fmt_td_leg"),
        scalar_key::scalar("ok_td_legacy_all"),
        scalar_key::scalar("rc_p1_ts_td_leg"),
        scalar_key::scalar("rc_p1_mata_td_leg"),
        scalar_key::scalar("rc_p1_mix_md"),
        scalar_key::scalar("rc_p1_mix_tc"),
        scalar_key::scalar("rc_p1_leg_plus"),
        scalar_key::scalar("rc_p2_d_plus"),
        scalar_key::scalar("rc_p2_leg_bslash"),
        scalar_key::scalar("rc_p2_s_09"),
        scalar_key::scalar("rc_p2_s_m09"),
        scalar_key::scalar("rc_p2_s_t09"),
        scalar_key::scalar("rc_p2_s_0244"),
        scalar_key::scalar("rc_p2_s_0999"),
        scalar_key::scalar("rc_p2_s_0009"),
        scalar_key::scalar("rc_p2_s_0"),
        scalar_key::scalar("rc_p2_s_00"),
        scalar_key::scalar("rc_p2_s_01000"),
        scalar_key::scalar("rc_p2_s_02045"),
        scalar_key::scalar("rc_p2_s_m02045"),
        scalar_key::scalar("ok_s0_disp"),
        scalar_key::scalar("ok_tb_plain"),
        scalar_key::scalar("p3_sci_d_sp"),
        scalar_key::scalar("p3_sci_e_sp"),
        scalar_key::scalar("p3_sci_dotd_sp"),
        scalar_key::scalar("ok_u8_neg_under"),
        scalar_key::scalar("r3_cnt_dx_fx"),
        scalar_key::scalar("r3_v_a1"),
        scalar_key::scalar("r3_v_a1n"),
        scalar_key::scalar("r3_v_a2"),
        scalar_key::scalar("r3_v_a2D"),
        scalar_key::scalar("r3_v_a2e"),
        scalar_key::scalar("r3_v_a2ed"),
        scalar_key::scalar("r3_v_a3"),
        scalar_key::scalar("r3_v_a3n"),
        scalar_key::scalar("r3_v_a4"),
        scalar_key::scalar("r3_v_a5"),
        scalar_key::scalar("r3_v_fx_400"),
        scalar_key::scalar("r3_v_fx_0000"),
        scalar_key::scalar("r3_v_d_1d2"),
        scalar_key::scalar("r3_v_d_1ep2"),
        scalar_key::scalar("r3_v_dx_hx"),
        scalar_key::scalar("r3_v_d_page"),
        scalar_key::scalar("r3_v_lit_dx1"),
        scalar_key::scalar("r3_v_lit_fx3ff_ok"),
        scalar_key::scalar("r3_v_lit_d0"),
        scalar_key::scalar("r3_v_lit_2e10"),
        scalar_key::scalar("rc_r3_10X_m05"),
        scalar_key::scalar("rc_r3_18X_m400"),
        scalar_key::scalar("rc_r3_1fx_m000g"),
        scalar_key::scalar("ok_r3_cyhh"),
        scalar_key::scalar("r4_dx_1em3_1"),
        scalar_key::scalar("r4_dx_1em3_2"),
        scalar_key::scalar("r4_fx_2em5_1"),
        scalar_key::scalar("r4_fx_2em5_2"),
        scalar_key::scalar("r4_dx_1ep3_1"),
        scalar_key::scalar("r4_dx_1ep3_2"),
        scalar_key::scalar("r4_fx_12Em3_1"),
        scalar_key::scalar("r4_fx_12Em3_2"),
        scalar_key::scalar("r4_dx_1dm3_1"),
        scalar_key::scalar("r4_dx_1dm3_2"),
        scalar_key::scalar("r4_dx_sp_m3_1"),
        scalar_key::scalar("r4_dx_sp_m3_2"),
        scalar_key::scalar("r4_dx_0em3_1"),
        scalar_key::scalar("r4_dx_0em3_2"),
        scalar_key::scalar("r4_cnt_dx_1em8"),
        scalar_key::scalar("r4_sc_dx_1em3"),
        scalar_key::scalar("r4_lit_1e_ok"),
        scalar_key::scalar("r4_lit_1e1m3_1"),
        scalar_key::scalar("r4_lit_1emx_1"),
        scalar_key::scalar("r4_lit_1emx_2"),
        scalar_key::scalar("r4_lit_fx_p1em3_1"),
        scalar_key::scalar("r4_lit_fx_p1em3_eq"),
        scalar_key::scalar("r4_fac_123em3_1"),
        scalar_key::scalar("r4_fac_123em3_2"),
        scalar_key::scalar("r4_fac_10em3_1"),
        scalar_key::scalar("r4_fac_10em3_2"),
        scalar_key::scalar("rc_r4_0X_m1em3"),
        scalar_key::scalar("rc_r4_0X_p1ep3"),
        scalar_key::scalar("rc_r4_dx_1em35"),
        scalar_key::scalar("r4_i_gd_1"),
        scalar_key::scalar("r4_i_gd_2"),
        scalar_key::scalar("r4_i_gd_ns_1"),
        scalar_key::scalar("r4_i_gd_ns_2"),
        scalar_key::scalar("r4_i_cxd_1"),
        scalar_key::scalar("r4_i_cxd_2"),
        scalar_key::scalar("r4_i_cxd_3"),
        scalar_key::scalar("r4_i_g2e_1"),
        scalar_key::scalar("r4_i_g2e_2"),
        scalar_key::scalar("r4_i_g1E_1"),
        scalar_key::scalar("r4_i_g1E_2"),
        scalar_key::scalar("r4_i_g1D_1"),
        scalar_key::scalar("r4_i_g1D_2"),
        scalar_key::scalar("r4_i_3way_1"),
        scalar_key::scalar("r4_i_3way_2"),
        scalar_key::scalar("r4_i_bare_1"),
        scalar_key::scalar("r4_i_bare_2"),
        scalar_key::scalar("r4_cnt_gd_m1"),
        scalar_key::scalar("rc_r4_i_ge_p1_nz"),
        scalar_key::scalar("rc_r4_idx_p1_nz"),
        scalar_key::scalar("rc_r4_0dx_p1_nz"),
        scalar_key::scalar("rc_r4_fx_p1ep3_nz"),
        scalar_key::scalar("r4_0dx_m1em3_1"),
        scalar_key::scalar("r4_0dx_m1em3_3"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m8_ado_helpers_dispatch_expr_and_factor_groups_parity() {
    let script = r#"
* ============================================================================
* 1. `_xt` panel/time metadata helper (options, persistence, r(tdelta), rcs)
* ============================================================================
clear
set obs 10
gen id = ceil(_n / 2)
gen id2 = id
gen t = mod(_n - 1, 2) + 1
gen t2 = t * 2
gen t_uniq = _n
gen str3 s = "abc"
gen double id_f = id + 0.5

capture _xt
scalar rc_xt_unset = _rc
capture _xt, i(id)
scalar rc_xt_i = _rc
scalar ok_xt_i = (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "") & missing(r(tdelta))
capture _xt, i(id) trequired
scalar rc_xt_i_treq = _rc
capture _xt, i(id) t(t) trequired
scalar rc_xt_it_treq = _rc
scalar ok_xt_it_treq = (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "t") & (r(tdelta) == 1)
capture _xt, i(s)
scalar rc_xt_i_str = _rc
capture _xt, i(id) t(s)
scalar rc_xt_t_str = _rc
capture _xt, i(id) t(s) trequired
scalar rc_xt_t_str_req = _rc
capture _xt, i(id_f)
scalar ok_xt_id_f = (_rc == 0) & (`"`r(ivar)'"' == "id_f")
capture _xt, i(id t)
scalar ok_xt_i2 = (_rc == 0) & (`"`r(ivar)'"' == "id t")
capture _xt, i(nosuch)
scalar rc_xt_i_nosuch = _rc
capture _xt, i(id) t(nosuch)
scalar rc_xt_t_nosuch = _rc
capture _xt id
scalar rc_xt_vl = _rc
capture _xt if _n <= 5, i(id)
scalar rc_xt_if = _rc
capture _xt, i(id) tr
scalar rc_xt_tr = _rc
capture _xt, i(id) tre
scalar rc_xt_tre = _rc
capture _xt, i(id) t(t) treq
scalar ok_xt_treq = (_rc == 0) & (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "t") & (r(tdelta) == 1)
capture _xt, nosuch
scalar rc_xt_badopt = _rc

xtset id
capture _xt
scalar ok_xt_seti = (_rc == 0) & (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "") & missing(r(tdelta))
capture _xt, trequired
scalar rc_xt_seti_treq = _rc
capture _xt, t(t) trequired
scalar ok_xt_seti_topt = (_rc == 0) & (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "t") & (r(tdelta) == 1)

xtset id t2, delta(2)
capture _xt
scalar ok_xt_setit = (_rc == 0) & (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "t2") & missing(r(tdelta))
capture _xt, trequired
scalar ok_xt_setit_treq = (_rc == 0) & (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "t2") & (r(tdelta) == 2)
capture _xt, i(id2)
scalar ok_xt_ovi = (_rc == 0) & (`"`r(ivar)'"' == "id2") & (`"`r(tvar)'"' == "t2") & (r(tdelta) == 2)
capture _xt, t(t)
scalar ok_xt_ovt = (_rc == 0) & (`"`r(ivar)'"' == "id2") & (`"`r(tvar)'"' == "t") & (r(tdelta) == 1)

xtset, clear
tsset t_uniq
capture _xt
scalar rc_xt_tsonly = _rc
capture _xt, i(id) trequired
scalar ok_xt_tsi = (_rc == 0) & (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "t_uniq") & (r(tdelta) == 1)

tsset, clear
iis id
capture _xt
scalar ok_xt_iis = (_rc == 0) & (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "")
tis t
capture _xt, trequired
scalar ok_xt_iistis = (_rc == 0) & (`"`r(ivar)'"' == "id") & (`"`r(tvar)'"' == "t") & (r(tdelta) == 1)

* 1b. `_xt` re-declaration/sorting, `L.` after sort, `i(id t)` panel char, and fallback paths
clear
set obs 8
gen int id = ceil(_n / 2)
gen int id2 = ceil(_n / 4)
gen int t = (mod(_n - 1, 2) + 1) * 2
gen int t_dup = 1
gen double y = _n + sin(_n)
gen double x = -_n

xtset id t, delta(2)
sort x
capture _xt
local sb_bare : sortedby
scalar ok_xt_bare_nosort = (_rc == 0) & (`"`sb_bare'"' == "x") & missing(r(tdelta))
capture _xt, trequired
local sb_treq : sortedby
scalar ok_xt_treq_sort = (_rc == 0) & (`"`sb_treq'"' == "id t") & (r(tdelta) == 2)
capture gen double ly_after = L.y
scalar rc_xt_L_after = _rc
capture regress y L.y
scalar ok_xt_regL = (_rc == 0) & (e(N) == 4)

sort x
capture _xt, i(id)
local sb_i : sortedby
scalar ok_xt_i_redecl = (_rc == 0) & (`"`sb_i'"' == "id t") & (r(tdelta) == 2)
sort x
capture _xt, t(t)
local sb_t : sortedby
scalar ok_xt_t_redecl = (_rc == 0) & (`"`sb_t'"' == "id t") & (r(tdelta) == 1)
sort x
capture _xt, i(id2)
local sb_bad : sortedby
local pan_bad : char _dta[_TSpanel]
local ts_bad : char _dta[_TStvar]
scalar ok_xt_i_fallback = (_rc == 0) & (`"`sb_bad'"' == "id2 t") & (`"`pan_bad'"' == "id2") & (`"`ts_bad'"' == "") & missing(r(tdelta))

xtset, clear
sort x
capture _xt, i(id t)
local sb_i2 : sortedby
local pan_i2 : char _dta[_TSpanel]
local ts_i2 : char _dta[_TStvar]
scalar ok_xt_i2_chars = (_rc == 0) & (`"`sb_i2'"' == "id t") & (`"`pan_i2'"' == "id") & (`"`ts_i2'"' == "t") & (`"`r(ivar)'"' == "id t") & (r(tdelta) == 1)
capture gen double ly_i2 = L.y
scalar rc_xt_i2_L = _rc

xtset, clear
sort x
capture _xt, i(id) t(t_dup)
local pan_td : char _dta[_TSpanel]
local ts_td : char _dta[_TStvar]
scalar ok_xt_tdup_fallback = (_rc == 0) & (`"`pan_td'"' == "id") & (`"`ts_td'"' == "") & (`"`r(tvar)'"' == "t_dup") & missing(r(tdelta))
xtset, clear
sort x
capture _xt, i(id) t(t_dup) trequired
scalar rc_xt_tdup_treq = _rc

* ============================================================================
* 2. `_rmdcoll` depvar + indepvar collinearity helper
* ============================================================================
clear
set obs 30
gen double x1 = _n
gen double x2 = 2 * _n
gen double x3 = mod(_n, 5)
gen byte g = mod(_n, 3)
gen byte h = mod(_n, 2)
gen double y = sin(_n) + 0.1 * _n * _n
gen double y_col = 3 * x1 + 5
gen double y_const = 7
gen double y_zero = 0
gen double y_miss = .
gen str3 ys = "a"
gen double w = _n
gen int t = _n
tsset t

capture _rmdcoll y x1 x3
scalar ok_rmd_basic = (_rc == 0) & (`"`r(varlist)'"' == "x1 x3") & (r(k_omitted) == 0)
capture _rmdcoll y x1 x2 x3
scalar ok_rmd_col = (_rc == 0) & (`"`r(varlist)'"' == "x1 o.x2 x3") & (r(k_omitted) == 1)
capture _rmdcoll y_col x1 x3
scalar rc_rmd_depcol = _rc
scalar ok_rmd_depcol_r = (`"`r(varlist)'"' == "x1 x3") & (r(k_omitted) == 0)
capture _rmdcoll y_col x1 x2 x3
scalar rc_rmd_depcol2 = _rc
scalar ok_rmd_depcol2_r = (`"`r(varlist)'"' == "x1 o.x2 x3") & (r(k_omitted) == 1)
capture _rmdcoll y_col x1 x3, collinear
scalar ok_rmd_depcol_opt = (_rc == 0) & (`"`r(varlist)'"' == "x1 x3") & (r(k_omitted) == 0)
capture _rmdcoll y_col x1 x3, coll
scalar ok_rmd_depcol_abbr = (_rc == 0) & (`"`r(varlist)'"' == "x1 x3")
capture _rmdcoll y_col x1 x3, col
scalar rc_rmd_depcol_short = _rc
capture _rmdcoll y_col x1 x3, noc
scalar ok_rmd_depcol_noc = (_rc == 0) & (`"`r(varlist)'"' == "x1 x3")
capture _rmdcoll y_const x1 x3
scalar rc_rmd_const = _rc
capture _rmdcoll y_const x1 x3, noconstant
scalar ok_rmd_const_noc = (_rc == 0) & (`"`r(varlist)'"' == "x1 x3")
capture _rmdcoll y_zero x1 x3, noconstant
scalar rc_rmd_zero_noc = _rc
capture _rmdcoll y x1 x3, normcoll
scalar ok_rmd_norm_ok = (_rc == 0) & (`"`r(varlist)'"' == "") & missing(r(k_omitted))
capture _rmdcoll y x1 x2 x3, normcoll
scalar rc_rmd_norm_indep = _rc
capture _rmdcoll y_col x1 x3, normcoll
scalar rc_rmd_norm_dep = _rc
capture _rmdcoll y x1 i.g
scalar ok_rmd_fv = (_rc == 0) & (`"`r(varlist)'"' == "x1 0b.g 1.g 2.g") & (r(k_omitted) == 1)
capture _rmdcoll y x1 i.g#i.h
scalar ok_rmd_inter = (_rc == 0) & (`"`r(varlist)'"' == "x1 0b.g#0b.h 0b.g#1.h 1.g#0b.h 1.g#1.h 2.g#0b.h 2.g#1.h") & (r(k_omitted) == 1)
capture _rmdcoll y L.x1 x3
scalar ok_rmd_ts = (_rc == 0) & (`"`r(varlist)'"' == "L.x1 x3") & (r(k_omitted) == 0)
capture _rmdcoll L.y x1 x3
scalar ok_rmd_tsdep = (_rc == 0) & (`"`r(varlist)'"' == "x1 x3") & (r(k_omitted) == 0)
capture _rmdcoll i.g x1 x3
scalar rc_rmd_fvdep = _rc
capture _rmdcoll ys x1 x3
scalar rc_rmd_strdep = _rc
capture _rmdcoll y_miss x1 x3
scalar rc_rmd_missdep = _rc
capture _rmdcoll y
scalar ok_rmd_only = (_rc == 0) & (`"`r(varlist)'"' == "") & missing(r(k_omitted))
capture _rmdcoll
scalar rc_rmd_empty = _rc
capture _rmdcoll y x1 x2 [aw=w]
scalar ok_rmd_aw = (_rc == 0) & (`"`r(varlist)'"' == "x1 o.x2") & (r(k_omitted) == 1)
capture _rmdcoll y x1 x2 if _n <= 15
scalar ok_rmd_if = (_rc == 0) & (`"`r(varlist)'"' == "x1 o.x2") & (r(k_omitted) == 1)
capture _rmdcoll y x1, nosuch
scalar rc_rmd_badopt = _rc
capture version 10: _rmdcoll y x1 x2 x3
scalar ok_rmd_v10_drop = (_rc == 0) & (`"`r(varlist)'"' == "x1 x3") & missing(r(k_omitted))
capture version 10: _rmdcoll y x1 x2 x3, collinear
scalar ok_rmd_v10_col = (_rc == 0) & (`"`r(varlist)'"' == "x1 x2 x3") & missing(r(k_omitted))
capture _rmdcoll y x1 i.g, normcoll
scalar rc_rmd_norm_ig = _rc
capture _rmdcoll y 0b.g#c.x1 1.g#c.x1 2.g#c.x1, normcoll
scalar rc_rmd_norm_inter = _rc
capture _rmdcoll y i.g#(c.x1 h#c.x3)
scalar ok_rmd_nest_grp = (_rc == 0) & (`"`r(varlist)'"' == "0b.g#c.x1 1.g#c.x1 2.g#c.x1 0b.g#0b.h#c.x3 0b.g#1.h#c.x3 1.g#0b.h#c.x3 1.g#1.h#c.x3 2.g#0b.h#c.x3 2.g#1.h#c.x3")
capture fvexpand i.g#(c.x1 h#c.x3)
scalar ok_fvexp_nest_grp = (_rc == 0) & (`"`r(varlist)'"' == "0b.g#c.x1 1.g#c.x1 2.g#c.x1 0b.g#0b.h#c.x3 0b.g#1.h#c.x3 1.g#0b.h#c.x3 1.g#1.h#c.x3 2.g#0b.h#c.x3 2.g#1.h#c.x3")
capture fvunab _u_nest : i.g#(c.x1 h#c.x3)
scalar ok_fvunab_nest_grp = (_rc == 0) & (`"`_u_nest'"' == "i.g#c.x1 i.g#i.h#c.x3")
capture fvrevar i.g#(c.x1 h#c.x3)
scalar ok_fvrevar_nest_grp = (_rc == 0) & (`: word count `r(varlist)'' == 9)
capture _rmcoll i.g#(c.x1 h#c.x3)
scalar ok_rmcoll_nest_grp = (_rc == 0) & (`"`r(varlist)'"' == "0b.g#c.x1 1.g#c.x1 2.g#c.x1 0b.g#0b.h#c.x3 0b.g#1.h#c.x3 1.g#0b.h#c.x3 1.g#1.h#c.x3 2.g#0b.h#c.x3 2.g#1.h#c.x3")
capture fvexpand ()
scalar rc_fvexp_empty_grp = _rc
capture _rmcoll ()
scalar rc_rmcoll_empty_grp = _rc

* ============================================================================
* 3. `_vce_parse` option parser
* ============================================================================
clear
set obs 10
gen int cl = ceil(_n / 2)
gen int cl2 = ceil(_n / 4)
gen str3 scl = "a"
gen double w = _n

capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(robust)
scalar ok_vp_rob = (_rc == 0) & (`"`r(vce)'"' == "robust") & (`"`r(vceopt)'"' == "vce(robust)") & (`"`r(robust)'"' == "robust") & (`"`r(cluster)'"' == "") & (`"`r(vceargs)'"' == "")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(r)
scalar ok_vp_r = (_rc == 0) & (`"`r(vce)'"' == "robust") & (`"`r(vceopt)'"' == "vce(robust)") & (`"`r(robust)'"' == "robust")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(cluster cl)
scalar ok_vp_cl = (_rc == 0) & (`"`r(vce)'"' == "cluster") & (`"`r(vceopt)'"' == "vce(cluster cl)") & (`"`r(vceargs)'"' == "cl") & (`"`r(cluster)'"' == "cl") & (`"`r(robust)'"' == "robust")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(cl scl)
scalar ok_vp_clstr = (_rc == 0) & (`"`r(vce)'"' == "cluster") & (`"`r(cluster)'"' == "scl")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(cl cl cl2)
scalar ok_vp_cl2 = (_rc == 0) & (`"`r(vce)'"' == "cluster") & (`"`r(cluster)'"' == "cl cl2") & (`"`r(vceargs)'"' == "cl cl2")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(c cl)
scalar rc_vp_cshort = _rc
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(OIM)
scalar rc_vp_upper = _rc
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(o)
scalar rc_vp_ambig = _rc
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(oim)
scalar ok_vp_oim = (_rc == 0) & (`"`r(vce)'"' == "oim") & (`"`r(vceopt)'"' == "vce(oim)") & (`"`r(robust)'"' == "")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : ,
scalar ok_vp_empty = (_rc == 0) & (`"`r(vce)'"' == "") & (`"`r(vceopt)'"' == "")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : [pw=w],
scalar ok_vp_pw_empty = (_rc == 0) & (`"`r(vce)'"' == "robust") & (`"`r(vceopt)'"' == "vce(robust)") & (`"`r(robust)'"' == "robust")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : [pw=w], vce(oim)
scalar rc_vp_pw_oim = _rc
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) pwallowed(OIM Robust CLuster) : [pw=w], vce(oim)
scalar ok_vp_pw_allow = (_rc == 0) & (`"`r(vce)'"' == "oim")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , robust
scalar ok_vp_old_rob = (_rc == 0) & (`"`r(vce)'"' == "robust") & (`"`r(robust)'"' == "robust")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , cluster(cl)
scalar ok_vp_old_cl = (_rc == 0) & (`"`r(vce)'"' == "cluster") & (`"`r(cluster)'"' == "cl") & (`"`r(robust)'"' == "robust")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , robust cluster(cl)
scalar ok_vp_old_rcl = (_rc == 0) & (`"`r(vce)'"' == "cluster") & (`"`r(cluster)'"' == "cl") & (`"`r(robust)'"' == "robust")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , robust vce(oim)
scalar ok_vp_old_roim = (_rc == 0) & (`"`r(vce)'"' == "oim") & (`"`r(robust)'"' == "")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , cluster(cl) vce(oim)
scalar ok_vp_old_cloim = (_rc == 0) & (`"`r(vce)'"' == "oim") & (`"`r(cluster)'"' == "")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , cluster(cl) vce(robust)
scalar rc_vp_old_clrob = _rc
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , robust vce(opg)
scalar rc_vp_old_ropg = _rc
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , cluster(cl) vce(cluster cl)
scalar ok_vp_old_clcl1 = (_rc == 0) & (`"`r(vce)'"' == "cluster") & (`"`r(cluster)'"' == "cl")
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) old : , cluster(cl) vce(cluster cl2)
scalar rc_vp_old_clcl2 = _rc
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , robust
scalar rc_vp_noold = _rc
capture _vce_parse, opt(OIM OPG Robust) argopt(CLuster) : , vce(cluster nosuch)
scalar rc_vp_nosuch = _rc
capture _vce_parse, opt(OLS Robust) argopt(CLuster HAC) : , vce(hac nw 3)
scalar ok_vp_hac = (_rc == 0) & (`"`r(vce)'"' == "hac") & (`"`r(vceopt)'"' == "vce(hac nw 3)") & (`"`r(vceargs)'"' == "nw 3") & (`"`r(cluster)'"' == "") & (`"`r(robust)'"' == "")
capture _vce_parse, opt(OLS Robust) : if _n <= 5, vce(robust)
scalar rc_vp_if = _rc
capture _vce_parse, opt(OLS Robust) : cl, vce(robust)
scalar rc_vp_vl = _rc

* 3b. `_vce_parse` positional `touse`, additive `pwallowed`, first-match tie, & comma suboptions
replace cl = . in 1
replace cl = . in 5
replace scl = "" in 2
gen byte tu_num = 1
replace tu_num = . in 3
capture _vce_parse tu_num, opt(Robust) argopt(CLuster) : , vce(cluster cl)
local rc_vp_tu = _rc
local vce_vp_tu "`r(vce)'"
local cl_vp_tu "`r(cluster)'"
quietly count if tu_num == 1
local tu_n1 = r(N)
quietly count if tu_num == 0
local tu_n0 = r(N)
scalar ok_vp_touse_num = (`rc_vp_tu' == 0) & (`"`vce_vp_tu'"' == "cluster") & (`"`cl_vp_tu'"' == "cl") & (`tu_n1' == 7) & (`tu_n0' == 2)
gen byte tu_str = 1
capture _vce_parse tu_str, opt(Robust) argopt(CLuster) : , vce(cluster scl)
local rc_vp_tus = _rc
quietly count if tu_str == 1
scalar ok_vp_touse_str = (`rc_vp_tus' == 0) & (r(N) == 9)
capture _vce_parse scl, opt(Robust) argopt(CLuster) : , vce(cluster cl)
scalar rc_vp_touse_badtype = _rc
capture _vce_parse tu_num tu_str, opt(Robust) : , vce(robust)
scalar rc_vp_touse_2vars = _rc
capture _vce_parse nosuch, opt(Robust) : , vce(robust)
scalar rc_vp_touse_nosuch = _rc
capture _vce_parse, opt(OIM Robust) argopt(CLuster) pwallowed(OIM) : [pw=w], vce(robust)
scalar ok_vp_pw_add_rob = (_rc == 0) & (`"`r(vce)'"' == "robust")
capture _vce_parse, opt(OIM) argopt(CLuster) pwallowed(OIM) : [pw=w], vce(cluster cl)
scalar ok_vp_pw_add_cl = (_rc == 0) & (`"`r(vce)'"' == "cluster")
capture _vce_parse, opt(OIM) argopt(CLuster) pwallowed(OIM) : [pw=w]
scalar ok_vp_pw_add_def = (_rc == 0) & (`"`r(vce)'"' == "robust")
capture _vce_parse, opt(OIM) argopt(CLuster) pwallowed(OIM) : [pw=w], vce(robust)
scalar rc_vp_pw_not_in_opt = _rc
capture _vce_parse, opt(HC2 HC3) : , vce(hc)
scalar ok_vp_first_match = (_rc == 0) & (`"`r(vce)'"' == "hc2")
capture _vce_parse, opt(OIM) argopt(BOOTstrap) : , vce(bootstrap, reps(10))
scalar ok_vp_boot_comma = (_rc == 0) & (`"`r(vce)'"' == "bootstrap") & (`"`r(vceargs)'"' == ", reps(10)") & (`"`r(vceopt)'"' == "vce(bootstrap , reps(10))")
capture _vce_parse, opt(OIM) argopt(CLuster) : , vce(cluster cl, foo)
scalar rc_vp_cl_comma = _rc

* ============================================================================
* 4. `autocode()`, `hypergeometricp()`, and `hypergeometric()`
* ============================================================================
scalar ac_1 = autocode(5, 4, 0, 10)
scalar ac_2 = autocode(0, 4, 0, 10)
scalar ac_3 = autocode(2.5, 4, 0, 10)
scalar ac_4 = autocode(2.5001, 4, 0, 10)
scalar ac_5 = autocode(-1, 4, 0, 10)
scalar ac_6 = autocode(11, 4, 0, 10)
scalar ac_37_lo = autocode(2.7, 3.7, 0, 10)
scalar ac_37_mid = autocode(3.7, 3.7, 0, 10)
scalar ac_37_hi = autocode(7.4, 3.7, 0, 10)
scalar ac_n05 = autocode(2, 0.5, 0, 10)
scalar ac_n19 = autocode(2, 1.9, 0, 10)
scalar ac_n25 = autocode(2, 2.5, 0, 10)
scalar ac_fp_09 = autocode(0.9, 10, 0, 1)
scalar ac_fp_08 = autocode(0.8, 10, 0, 1)
scalar ac_fp_124 = autocode(12.4, 5, 10, 13)
scalar ac_n10k = autocode(5, 10000, 0, 10)
scalar ac_miss_a_ok = (autocode(.a, 4, 0, 10) == .a) & (autocode(.a, 0, 0, 10) == .) & (autocode(.a, .b, 0, 10) == .)
scalar ac_miss_ok = missing(autocode(., 4, 0, 10)) & missing(autocode(5, 0, 0, 10)) & missing(autocode(5, -2, 0, 10)) & missing(autocode(5, 4, 10, 0)) & missing(autocode(5, 4, 5, 5)) & missing(autocode(5, 10000.1, 0, 10)) & missing(autocode(5, 10001, 0, 10)) & missing(autocode(5, 1e17, 0, 10))

scalar hgp_1 = hypergeometricp(10, 4, 5, 2)
scalar hgp_2 = hypergeometricp(10, 4, 5, 0)
scalar hgp_3 = hypergeometricp(10, 4, 5, 4)
scalar hgp_frac = hypergeometricp(10.9, 4.9, 5.9, 2.7)
scalar hgp_min = hypergeometricp(2, 1, 1, 0)
scalar hgp_1k = hypergeometricp(1000, 300, 200, 60)
scalar hgp_100k = hypergeometricp(100000, 50000, 1000, 500)
scalar hgp_1m = hypergeometricp(1000000, 500000, 1000, 500)
scalar hgp_dom_ok = missing(hypergeometricp(10, 4, 5, 5)) & missing(hypergeometricp(10, 4, 5, -1)) & missing(hypergeometricp(10, 4, 5, -0.5)) & missing(hypergeometricp(1, 1, 1, 1)) & missing(hypergeometricp(2, 0, 1, 0)) & missing(hypergeometricp(10, 7, 6, 2)) & missing(hypergeometricp(9007199254740992, 10, 5, 2))

scalar hg_1 = hypergeometric(10, 4, 5, 2)
scalar hg_2 = hypergeometric(10, 4, 5, 0)
scalar hg_3 = hypergeometric(10, 4, 5, 4)
scalar hg_1k = hypergeometric(1000, 300, 200, 60)
scalar hg_100k = hypergeometric(100000, 50000, 1000, 500)
scalar hg_tail_lo1 = hypergeometric(100000, 99491, 1000, 971)
scalar hg_tail_lo2 = hypergeometric(958, 712, 169, 85)
scalar hg_tail_hi = hypergeometric(100000, 500, 1000, 20)
scalar hg_dom_ok = missing(hypergeometric(100001, 50000, 1000, 500)) & missing(hypergeometric(10, 4, 5, 5)) & missing(hypergeometric(10, 7, 6, 2))

* ============================================================================
* 5. Command-word quote splitting, official abbreviations, `fit`, & `unabcmd`
* ============================================================================
capture display"hi"
scalar rc_cw_disp_q = _rc
capture di"hi, world"
scalar rc_cw_di_q = _rc
capture display""
scalar rc_cw_disp_empty = _rc
capture di`"hi"'
scalar rc_cw_di_cq = _rc
capture assert"a"=="a"
scalar rc_cw_ass_q = _rc

clear
set obs 20
gen double y = 1 + 2*_n + mod(_n, 5) + 0.5*sin(_n)
gen byte yb = (_n > 10)
gen byte yo = mod(_n, 3)
gen double x = _n
gen double z = mod(_n, 5) + 0.1 * _n
gen byte g = (_n > 10)
sort g

regress y x z
capture fit
scalar rc_fit_after_reg = _rc
fit y x z
scalar ok_fit = (`"`e(cmd)'"' == "fit")
capture fit
scalar ok_fit_replay = (_rc == 0) & (`"`e(cmd)'"' == "fit")
capture vif
scalar rc_fit_vif = _rc
capture hettest
scalar rc_fit_het = _rc
capture ovtest
scalar rc_fit_ov = _rc
capture dfbeta x
scalar rc_fit_dfb = _rc
capture margins, dydx(x)
scalar rc_fit_mrg = _rc
capture estimates replay
scalar rc_fit_erep = _rc
capture estimates replay, level(90)
scalar rc_fit_erep90 = _rc
capture est r
scalar rc_fit_estr = _rc
capture est re
scalar rc_fit_estre = _rc
capture estat vif
scalar rc_fit_estat_vif = _rc
capture by g: fit y x
scalar rc_fit_by = _rc
olo yo x
scalar ok_olo = (`"`e(cmd)'"' == "ologit")
olog yo x
scalar ok_olog = (`"`e(cmd)'"' == "ologit")
capture by g: olog yo x
scalar rc_olog_by = _rc
opr yo x
scalar ok_opr = (`"`e(cmd)'"' == "oprobit")
opro yo x
scalar ok_opro = (`"`e(cmd)'"' == "oprobit")
mlog yo x
scalar ok_mlog = (`"`e(cmd)'"' == "mlogit")
capture logi yb x
scalar rc_logi = _rc

* 5b. User program precedence (standalone + by:) & case-sensitive uppercase rejection
capture program drop fit
program define fit, byable(recall)
    scalar _up_fit = _up_fit + 1
end
capture program drop olo
program define olo, byable(recall)
    scalar _up_olo = _up_olo + 1
end
capture program drop opr
program define opr, byable(recall)
    scalar _up_opr = _up_opr + 1
end
capture program drop mlog
program define mlog, byable(recall)
    scalar _up_mlog = _up_mlog + 1
end
capture program drop logi
program define logi, byable(recall)
    scalar _up_logi = _up_logi + 1
end
scalar _up_fit = 0
scalar _up_olo = 0
scalar _up_opr = 0
scalar _up_mlog = 0
scalar _up_logi = 0
fit
by g: fit
olo
by g: olo
opr
by g: opr
mlog
by g: mlog
logi
by g: logi
scalar ok_uprog_prec = (_up_fit == 3) & (_up_olo == 3) & (_up_opr == 3) & (_up_mlog == 3) & (_up_logi == 3)
program drop fit olo opr mlog logi

capture FIT y x
scalar rc_upper_fit = _rc
capture OLO yo x
scalar rc_upper_olo = _rc
capture _XT
scalar rc_upper_xt = _rc
capture _RMDCOLL y x
scalar rc_upper_rmd = _rc
capture _VCE_PARSE, opt(OIM) :
scalar rc_upper_vp = _rc

unabcmd olo
scalar ok_unab_olo = (`"`r(cmd)'"' == "ologit")
unabcmd opr
scalar ok_unab_opr = (`"`r(cmd)'"' == "oprobit")
unabcmd fit
scalar ok_unab_fit = (`"`r(cmd)'"' == "fit")
unabcmd _xt
scalar ok_unab_xt = (`"`r(cmd)'"' == "_xt")
unabcmd _rmdcoll
scalar ok_unab_rmd = (`"`r(cmd)'"' == "_rmdcoll")
unabcmd _vce_parse
scalar ok_unab_vp = (`"`r(cmd)'"' == "_vce_parse")
capture unabcmd FIT
scalar rc_unab_upper_fit = _rc

* ============================================================================
* 6. `forvalues` hex floats & Fortran d/D exponents
* ============================================================================
scalar fv_hex1 = 0
forvalues i = +1.0000000000000X+000/+1.4000000000000X+002 {
    scalar fv_hex1 = fv_hex1 + `i'
}
scalar fv_hex2 = 0
forvalues i = +1.0X+0(+1.0X+0)+1.0X+2 {
    scalar fv_hex2 = fv_hex2 + `i'
}
scalar fv_fort1 = 0
forvalues i = 1(1d0)5 {
    scalar fv_fort1 = fv_fort1 + `i'
}
scalar fv_fort2 = 0
forvalues i = 1D0 2d0 to 5D0 {
    scalar fv_fort2 = fv_fort2 + `i'
}

* ============================================================================
* 7. Parenthesized factor groups with nested `#` / `##` / `(...)`
* ============================================================================
clear
set obs 30
gen double y = _n + mod(_n, 7)
gen byte g = mod(_n, 2)
gen byte h = mod(_n, 3)
gen double x = _n / 5
gen double z = mod(_n, 5)

regress y i.g#(c.x h#c.z)
scalar fvg_1_r2 = e(r2)
matrix bmat = e(b)
local cn1 : colnames bmat
scalar ok_fvg_1 = (`"`cn1'"' == "0b.g#c.x 1.g#c.x 0b.g#0b.h#c.z 0b.g#1.h#c.z 0b.g#2.h#c.z 1.g#0b.h#c.z 1.g#1.h#c.z 1.g#2.h#c.z _cons")

regress y i.g##(c.x h#c.z)
scalar fvg_2_r2 = e(r2)
matrix bmat = e(b)
local cn2 : colnames bmat
scalar ok_fvg_2 = (`"`cn2'"' == "0b.g 1.g x 0b.h#c.z 1.h#c.z 2.h#c.z 0b.g#co.x 1.g#c.x 0b.g#0b.h#co.z 0b.g#1o.h#co.z 0b.g#2o.h#co.z 1.g#0b.h#c.z 1.g#1.h#c.z 1.g#2.h#c.z _cons")

regress y (c.x h#c.z)#i.g
scalar fvg_3_r2 = e(r2)

regress y i.g#(c.x h##c.z)
scalar fvg_4_r2 = e(r2)

regress y c.(x z)#(c.x h#c.z)
scalar fvg_5_r2 = e(r2)

regress y i.g#(i.h#(c.x c.z))
scalar fvg_6_r2 = e(r2)
matrix bmat = e(b)
local cn6 : colnames bmat
scalar ok_fvg_6 = (`"`cn6'"' == "0b.g#0b.h#c.x 0b.g#1.h#c.x 0b.g#2.h#c.x 1.g#0b.h#c.x 1.g#1.h#c.x 1.g#2.h#c.x 0b.g#0b.h#c.z 0b.g#1.h#c.z 0b.g#2.h#c.z 1.g#0b.h#c.z 1.g#1.h#c.z 1.g#2.h#c.z _cons")

regress y i.g##(i.h#c.x)
scalar fvg_7_r2 = e(r2)

* 7b. Bare names inside nested parenthesized interaction groups stay factor at every depth
gen byte k = mod(floor(_n / 2), 4)
regress y i.k#((h g))
scalar fvg_nest_bare_r2 = e(r2)
scalar fvg_nest_bare_rank = e(rank)
regress y c.x#(g (h k))
scalar fvg_nest_cx_r2 = e(r2)
scalar fvg_nest_cx_rank = e(rank)
regress y i.g#(c.x (h))
scalar fvg_nest_mix_r2 = e(r2)
scalar fvg_nest_mix_rank = e(rank)
capture regress y i.g#((x z))
scalar rc_fvg_nest_nonint = _rc
capture regress y (i.g h#c.z)
scalar rc_fvg_standalone_grp = _rc
capture regress y x (g#h)
scalar rc_fvg_standalone_inter = _rc
capture regress y (x z) h
scalar rc_fvg_standalone_plain = _rc
capture regress y ((z))
scalar rc_fvg_standalone_dbl = _rc

* 7c. Non-regress estimators keep plain top-level `(...)` groups; `svy: regress` rejects them
clear
set obs 80
gen double x = mod(_n * 7, 13) / 4
gen double z = mod(_n * 11, 17) / 5
gen double w = sin(_n) + 2
gen byte g = mod(_n, 3)
gen byte h = mod(floor(_n / 2), 2)
gen double y = 1 + 0.8*x - 0.5*z + 0.7*w + 0.4*g + 0.5*sin(_n * 1.9)
gen byte yb = (y > 2.2)
gen int cnt = round(abs(y))
capture logit yb x (z w)
scalar ok_nonreg_logit_grp = (_rc == 0) & (e(rank) == 4)
scalar nonreg_logit_ll = e(ll)
capture probit yb x (i.g z)
scalar ok_nonreg_probit_grp = (_rc == 0) & (e(rank) == 5)
capture poisson cnt x (z w)
scalar ok_nonreg_pois_grp = (_rc == 0) & (e(rank) == 4)
capture areg y x (z w), absorb(g)
scalar ok_nonreg_areg_grp = (_rc == 0) & (e(rank) == 4)
capture fit y x (z w)
scalar ok_nonreg_fit_grp = (_rc == 0) & (`"`e(cmd)'"' == "fit") & (e(rank) == 4)
capture stepwise, pr(.99): regress y ((x z)) w
scalar rc_nonreg_sw_grp = _rc
svyset [pw=w]
capture svy: regress y (i.g h#c.z)
scalar rc_svyreg_standalone_grp = _rc
capture svy: regress y (x z) w
scalar rc_svyreg_standalone_plain = _rc
gen long ord = _n
capture bysort g: regress y (x z) w
scalar ok_byreg_grp1 = (_rc == 0) & (e(rank) == 4)
scalar byreg_grp1_r2 = e(r2)
capture by g: regress y x (i.h)
scalar ok_byreg_grp_fv = (_rc == 0) & (e(rank) == 3)
scalar byreg_grp_fv_r2 = e(r2)
capture bysort g (ord): regress y x (z w)
scalar ok_byreg_grp2 = (_rc == 0) & (e(rank) == 4)
"#;

    let case = DiffCase::new(
        "wave2d_m8_ado_helpers_dispatch_expr_and_factor_groups",
        script,
    )
    .require_scalars([
        scalar_key::scalar("rc_xt_unset"),
        scalar_key::scalar("rc_xt_i"),
        scalar_key::scalar("ok_xt_i"),
        scalar_key::scalar("rc_xt_i_treq"),
        scalar_key::scalar("rc_xt_it_treq"),
        scalar_key::scalar("ok_xt_it_treq"),
        scalar_key::scalar("rc_xt_i_str"),
        scalar_key::scalar("rc_xt_t_str"),
        scalar_key::scalar("rc_xt_t_str_req"),
        scalar_key::scalar("ok_xt_id_f"),
        scalar_key::scalar("ok_xt_i2"),
        scalar_key::scalar("rc_xt_i_nosuch"),
        scalar_key::scalar("rc_xt_t_nosuch"),
        scalar_key::scalar("rc_xt_vl"),
        scalar_key::scalar("rc_xt_if"),
        scalar_key::scalar("rc_xt_tr"),
        scalar_key::scalar("rc_xt_tre"),
        scalar_key::scalar("ok_xt_treq"),
        scalar_key::scalar("rc_xt_badopt"),
        scalar_key::scalar("ok_xt_seti"),
        scalar_key::scalar("rc_xt_seti_treq"),
        scalar_key::scalar("ok_xt_seti_topt"),
        scalar_key::scalar("ok_xt_setit"),
        scalar_key::scalar("ok_xt_setit_treq"),
        scalar_key::scalar("ok_xt_ovi"),
        scalar_key::scalar("ok_xt_ovt"),
        scalar_key::scalar("rc_xt_tsonly"),
        scalar_key::scalar("ok_xt_tsi"),
        scalar_key::scalar("ok_xt_iis"),
        scalar_key::scalar("ok_xt_iistis"),
        scalar_key::scalar("ok_xt_bare_nosort"),
        scalar_key::scalar("ok_xt_treq_sort"),
        scalar_key::scalar("rc_xt_L_after"),
        scalar_key::scalar("ok_xt_regL"),
        scalar_key::scalar("ok_xt_i_redecl"),
        scalar_key::scalar("ok_xt_t_redecl"),
        scalar_key::scalar("ok_xt_i_fallback"),
        scalar_key::scalar("ok_xt_i2_chars"),
        scalar_key::scalar("rc_xt_i2_L"),
        scalar_key::scalar("ok_xt_tdup_fallback"),
        scalar_key::scalar("rc_xt_tdup_treq"),
        scalar_key::scalar("ok_rmd_basic"),
        scalar_key::scalar("ok_rmd_col"),
        scalar_key::scalar("rc_rmd_depcol"),
        scalar_key::scalar("ok_rmd_depcol_r"),
        scalar_key::scalar("rc_rmd_depcol2"),
        scalar_key::scalar("ok_rmd_depcol2_r"),
        scalar_key::scalar("ok_rmd_depcol_opt"),
        scalar_key::scalar("ok_rmd_depcol_abbr"),
        scalar_key::scalar("rc_rmd_depcol_short"),
        scalar_key::scalar("ok_rmd_depcol_noc"),
        scalar_key::scalar("rc_rmd_const"),
        scalar_key::scalar("ok_rmd_const_noc"),
        scalar_key::scalar("rc_rmd_zero_noc"),
        scalar_key::scalar("ok_rmd_norm_ok"),
        scalar_key::scalar("rc_rmd_norm_indep"),
        scalar_key::scalar("rc_rmd_norm_dep"),
        scalar_key::scalar("ok_rmd_fv"),
        scalar_key::scalar("ok_rmd_inter"),
        scalar_key::scalar("ok_rmd_ts"),
        scalar_key::scalar("ok_rmd_tsdep"),
        scalar_key::scalar("rc_rmd_fvdep"),
        scalar_key::scalar("rc_rmd_strdep"),
        scalar_key::scalar("rc_rmd_missdep"),
        scalar_key::scalar("ok_rmd_only"),
        scalar_key::scalar("rc_rmd_empty"),
        scalar_key::scalar("ok_rmd_aw"),
        scalar_key::scalar("ok_rmd_if"),
        scalar_key::scalar("rc_rmd_badopt"),
        scalar_key::scalar("ok_rmd_v10_drop"),
        scalar_key::scalar("ok_rmd_v10_col"),
        scalar_key::scalar("rc_rmd_norm_ig"),
        scalar_key::scalar("rc_rmd_norm_inter"),
        scalar_key::scalar("ok_rmd_nest_grp"),
        scalar_key::scalar("ok_fvexp_nest_grp"),
        scalar_key::scalar("ok_fvunab_nest_grp"),
        scalar_key::scalar("ok_fvrevar_nest_grp"),
        scalar_key::scalar("ok_rmcoll_nest_grp"),
        scalar_key::scalar("rc_fvexp_empty_grp"),
        scalar_key::scalar("rc_rmcoll_empty_grp"),
        scalar_key::scalar("ok_vp_rob"),
        scalar_key::scalar("ok_vp_r"),
        scalar_key::scalar("ok_vp_cl"),
        scalar_key::scalar("ok_vp_clstr"),
        scalar_key::scalar("ok_vp_cl2"),
        scalar_key::scalar("rc_vp_cshort"),
        scalar_key::scalar("rc_vp_upper"),
        scalar_key::scalar("rc_vp_ambig"),
        scalar_key::scalar("ok_vp_oim"),
        scalar_key::scalar("ok_vp_empty"),
        scalar_key::scalar("ok_vp_pw_empty"),
        scalar_key::scalar("rc_vp_pw_oim"),
        scalar_key::scalar("ok_vp_pw_allow"),
        scalar_key::scalar("ok_vp_old_rob"),
        scalar_key::scalar("ok_vp_old_cl"),
        scalar_key::scalar("ok_vp_old_rcl"),
        scalar_key::scalar("ok_vp_old_roim"),
        scalar_key::scalar("ok_vp_old_cloim"),
        scalar_key::scalar("rc_vp_old_clrob"),
        scalar_key::scalar("rc_vp_old_ropg"),
        scalar_key::scalar("ok_vp_old_clcl1"),
        scalar_key::scalar("rc_vp_old_clcl2"),
        scalar_key::scalar("rc_vp_noold"),
        scalar_key::scalar("rc_vp_nosuch"),
        scalar_key::scalar("ok_vp_hac"),
        scalar_key::scalar("rc_vp_if"),
        scalar_key::scalar("rc_vp_vl"),
        scalar_key::scalar("ok_vp_touse_num"),
        scalar_key::scalar("ok_vp_touse_str"),
        scalar_key::scalar("rc_vp_touse_badtype"),
        scalar_key::scalar("rc_vp_touse_2vars"),
        scalar_key::scalar("rc_vp_touse_nosuch"),
        scalar_key::scalar("ok_vp_pw_add_rob"),
        scalar_key::scalar("ok_vp_pw_add_cl"),
        scalar_key::scalar("ok_vp_pw_add_def"),
        scalar_key::scalar("rc_vp_pw_not_in_opt"),
        scalar_key::scalar("ok_vp_first_match"),
        scalar_key::scalar("ok_vp_boot_comma"),
        scalar_key::scalar("rc_vp_cl_comma"),
        scalar_key::scalar("ac_1"),
        scalar_key::scalar("ac_2"),
        scalar_key::scalar("ac_3"),
        scalar_key::scalar("ac_4"),
        scalar_key::scalar("ac_5"),
        scalar_key::scalar("ac_6"),
        scalar_key::scalar("ac_37_lo"),
        scalar_key::scalar("ac_37_mid"),
        scalar_key::scalar("ac_37_hi"),
        scalar_key::scalar("ac_n05"),
        scalar_key::scalar("ac_n19"),
        scalar_key::scalar("ac_n25"),
        scalar_key::scalar("ac_fp_09"),
        scalar_key::scalar("ac_fp_08"),
        scalar_key::scalar("ac_fp_124"),
        scalar_key::scalar("ac_n10k"),
        scalar_key::scalar("ac_miss_a_ok"),
        scalar_key::scalar("ac_miss_ok"),
        scalar_key::scalar("hgp_1"),
        scalar_key::scalar("hgp_2"),
        scalar_key::scalar("hgp_3"),
        scalar_key::scalar("hgp_frac"),
        scalar_key::scalar("hgp_min"),
        scalar_key::scalar("hgp_1k"),
        scalar_key::scalar("hgp_100k"),
        scalar_key::scalar("hgp_1m"),
        scalar_key::scalar("hgp_dom_ok"),
        scalar_key::scalar("hg_1"),
        scalar_key::scalar("hg_2"),
        scalar_key::scalar("hg_3"),
        scalar_key::scalar("hg_1k"),
        scalar_key::scalar("hg_100k"),
        scalar_key::scalar("hg_tail_lo1"),
        scalar_key::scalar("hg_tail_lo2"),
        scalar_key::scalar("hg_tail_hi"),
        scalar_key::scalar("hg_dom_ok"),
        scalar_key::scalar("rc_cw_disp_q"),
        scalar_key::scalar("rc_cw_di_q"),
        scalar_key::scalar("rc_cw_disp_empty"),
        scalar_key::scalar("rc_cw_di_cq"),
        scalar_key::scalar("rc_cw_ass_q"),
        scalar_key::scalar("rc_fit_after_reg"),
        scalar_key::scalar("ok_fit"),
        scalar_key::scalar("ok_fit_replay"),
        scalar_key::scalar("rc_fit_vif"),
        scalar_key::scalar("rc_fit_het"),
        scalar_key::scalar("rc_fit_ov"),
        scalar_key::scalar("rc_fit_dfb"),
        scalar_key::scalar("rc_fit_mrg"),
        scalar_key::scalar("rc_fit_erep"),
        scalar_key::scalar("rc_fit_erep90"),
        scalar_key::scalar("rc_fit_estr"),
        scalar_key::scalar("rc_fit_estre"),
        scalar_key::scalar("rc_fit_estat_vif"),
        scalar_key::scalar("rc_fit_by"),
        scalar_key::scalar("ok_olo"),
        scalar_key::scalar("ok_olog"),
        scalar_key::scalar("rc_olog_by"),
        scalar_key::scalar("ok_opr"),
        scalar_key::scalar("ok_opro"),
        scalar_key::scalar("ok_mlog"),
        scalar_key::scalar("rc_logi"),
        scalar_key::scalar("ok_uprog_prec"),
        scalar_key::scalar("rc_upper_fit"),
        scalar_key::scalar("rc_upper_olo"),
        scalar_key::scalar("rc_upper_xt"),
        scalar_key::scalar("rc_upper_rmd"),
        scalar_key::scalar("rc_upper_vp"),
        scalar_key::scalar("ok_unab_olo"),
        scalar_key::scalar("ok_unab_opr"),
        scalar_key::scalar("ok_unab_fit"),
        scalar_key::scalar("ok_unab_xt"),
        scalar_key::scalar("ok_unab_rmd"),
        scalar_key::scalar("ok_unab_vp"),
        scalar_key::scalar("rc_unab_upper_fit"),
        scalar_key::scalar("fv_hex1"),
        scalar_key::scalar("fv_hex2"),
        scalar_key::scalar("fv_fort1"),
        scalar_key::scalar("fv_fort2"),
        scalar_key::scalar("fvg_1_r2"),
        scalar_key::scalar("ok_fvg_1"),
        scalar_key::scalar("fvg_2_r2"),
        scalar_key::scalar("ok_fvg_2"),
        scalar_key::scalar("fvg_3_r2"),
        scalar_key::scalar("fvg_4_r2"),
        scalar_key::scalar("fvg_5_r2"),
        scalar_key::scalar("fvg_6_r2"),
        scalar_key::scalar("ok_fvg_6"),
        scalar_key::scalar("fvg_7_r2"),
        scalar_key::scalar("fvg_nest_bare_r2"),
        scalar_key::scalar("fvg_nest_bare_rank"),
        scalar_key::scalar("fvg_nest_cx_r2"),
        scalar_key::scalar("fvg_nest_cx_rank"),
        scalar_key::scalar("fvg_nest_mix_r2"),
        scalar_key::scalar("fvg_nest_mix_rank"),
        scalar_key::scalar("rc_fvg_nest_nonint"),
        scalar_key::scalar("rc_fvg_standalone_grp"),
        scalar_key::scalar("rc_fvg_standalone_inter"),
        scalar_key::scalar("rc_fvg_standalone_plain"),
        scalar_key::scalar("rc_fvg_standalone_dbl"),
        scalar_key::scalar("ok_nonreg_logit_grp"),
        scalar_key::scalar("nonreg_logit_ll"),
        scalar_key::scalar("ok_nonreg_probit_grp"),
        scalar_key::scalar("ok_nonreg_pois_grp"),
        scalar_key::scalar("ok_nonreg_areg_grp"),
        scalar_key::scalar("ok_nonreg_fit_grp"),
        scalar_key::scalar("rc_nonreg_sw_grp"),
        scalar_key::scalar("rc_svyreg_standalone_grp"),
        scalar_key::scalar("rc_svyreg_standalone_plain"),
        scalar_key::scalar("ok_byreg_grp1"),
        scalar_key::scalar("byreg_grp1_r2"),
        scalar_key::scalar("ok_byreg_grp_fv"),
        scalar_key::scalar("byreg_grp_fv_r2"),
        scalar_key::scalar("ok_byreg_grp2"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m9_matrix_subscripts_factor_dist_input_and_options_parity() {
    let script = r##"
* ============================================================================
* Wave 2D M9: Matrix equation/submatrix/scalar subscripting + colfullnames,
*             `<prefix>.(<terms with #/##>)` factor distribution (`regress` +
*             `fvexpand` + `_rmcoll`), `input <type>(<varlist>)`, `replace,
*             nopromote`, `oneway` options, `estpost tabstat` commas, `nolo`/
*             `lo` abbreviations, `mlopts`/`_get_diopts` commas, `#delimit`
*             same-line trailing text, `pcorr`/`lowess` TS varlists, and
*             `stmt_cache` loop guard for `regress` standalone paren groups.
* ============================================================================

* --- 1. Matrix equation & submatrix & scalar subscripting + colfullnames ---
matrix A = (1, 2, 3, 4 \ 5, 6, 7, 8 \ 9, 10, 11, 12 \ 13, 14, 15, 16)
matrix colnames A = eq1:a eq1:b eq2:a eq2:b
matrix rownames A = eq1:a eq1:b eq2:a eq2:b

matrix NC = (1, 2, 3, 4 \ 5, 6, 7, 8)
matrix colnames NC = eq1:a eq2:b eq1:c eq2:d
matrix rownames NC = r1 r2

matrix MX = (1, 2, 3, 4 \ 5, 6, 7, 8)
matrix colnames MX = a eq1:b c eq2:d
matrix rownames MX = r1 r2

matrix S1 = (10, 20, 30 \ 40, 50, 60)
matrix colnames S1 = eq1:a eq2:b eq2:c
matrix rownames S1 = eq1:r1 eq2:r2

matrix B = (10, 20, 30 \ 40, 50, 60)
matrix colnames B = x y _cons
matrix rownames B = r1 r2

matrix R1 = A["eq1:", .]
scalar m_r1_r = rowsof(R1)
scalar m_r1_c = colsof(R1)
scalar m_r1_11 = R1[1, 1]
scalar m_r1_24 = R1[2, 4]
local r1_rn : rowfullnames R1
scalar ok_m_r1_rn = ("`r1_rn'" == "eq1:a eq1:b")

matrix R2 = A["eq1:", "eq2:"]
scalar m_r2_r = rowsof(R2)
scalar m_r2_c = colsof(R2)
scalar m_r2_11 = R2[1, 1]
scalar m_r2_22 = R2[2, 2]
local r2_cn : colfullnames R2
scalar ok_m_r2_cn = ("`r2_cn'" == "eq2:a eq2:b")

matrix R3 = A["#1:", "#2:"]
scalar m_r3_11 = R3[1, 1]
scalar m_r3_22 = R3[2, 2]

matrix R4 = A[" eq1:", "eq2: "]
scalar m_r4_11 = R4[1, 1]

* Non-contiguous equations select the first contiguous block
matrix R5 = NC[., "eq1:"]
scalar m_r5_c = colsof(R5)
scalar m_r5_21 = R5[2, 1]
matrix R6 = NC[., "#3:"]
scalar m_r6_c = colsof(R6)
scalar m_r6_11 = R6[1, 1]
local r6_cn : colfullnames R6
scalar ok_m_r6_cn = ("`r6_cn'" == "eq1:c")

* Empty equation `:` and `_:` + colfullnames mixed empty/named
matrix R7 = B[., ":"]
scalar m_r7_r = rowsof(R7)
scalar m_r7_c = colsof(R7)
scalar m_r7_23 = R7[2, 3]
matrix R8 = MX[., ":"]
scalar m_r8_c = colsof(R8)
scalar m_r8_11 = R8[1, 1]
matrix R9 = MX[., "_:"]
scalar m_r9_c = colsof(R9)
scalar m_r9_21 = R9[2, 1]
matrix R10 = MX[., "a".."c"]
local r10_cn : colfullnames R10
scalar ok_m_r10_cn = ("`r10_cn'" == "a eq1:b c")
local mx_cfn_q : colfullnames MX, q
scalar ok_m_mx_cfn_q = (`"`mx_cfn_q'"' == `"`"a"' `""eq1":b"' `"c"' `""eq2":d"'"')

* Quoted string triggers submatrix mode (preserving stripes and expanding `.`)
matrix R11 = S1[., "eq1:a"]
scalar m_r11_r = rowsof(R11)
scalar m_r11_21 = R11[2, 1]
local r11_rn : rowfullnames R11
local r11_cn : colfullnames R11
scalar ok_m_r11_st = ("`r11_rn'" == "eq1:r1 eq2:r2" & "`r11_cn'" == "eq1:a")

matrix R12 = S1[1, "eq1:a"]
local r12_rn : rowfullnames R12
local r12_cn : colfullnames R12
scalar ok_m_r12_st = ("`r12_rn'" == "eq1:r1" & "`r12_cn'" == "eq1:a")

matrix R13 = S1[1, "eq1:"]
local r13_cn : colfullnames R13
scalar ok_m_r13_st = (rowsof(R13) == 1 & colsof(R13) == 1 & "`r13_cn'" == "eq1:a")

matrix R14 = MX[., "_:a"]
scalar m_r14_21 = R14[2, 1]

* Plain numeric `.` stays 1x1 scalar `.`
matrix R15 = S1[., 1]
scalar m_r15_r = rowsof(R15)
scalar m_r15_miss = missing(R15[1, 1])

* Error codes: missing eq r(303), #0: r(111), eq in range r(198), out-of-range in submatrix r(503)
capture matrix _E = A["noeq:", .]
scalar rc_m_noeq = _rc
capture matrix _E = A[., ":"]
scalar rc_m_empty_miss = _rc
capture matrix _E = A["#3:", .]
scalar rc_m_h3_miss = _rc
capture matrix _E = NC[., "#0:"]
scalar rc_m_h0 = _rc
capture matrix _E = A["eq1:".."eq2:", .]
scalar rc_m_eq_rng1 = _rc
capture matrix _E = A["eq1:"..., .]
scalar rc_m_eq_rng2 = _rc
capture matrix _E = A[1.."eq1:", .]
scalar rc_m_eq_rng3 = _rc
capture matrix _E = S1[99, "eq1:"]
scalar rc_m_oor_sub = _rc

* Scalar context: eq slice / range -> r(509); numeric `.` -> `.`; `"_:a"` -> value
capture scalar _s = S1[1, "eq1:"]
scalar rc_sc_eq = _rc
capture scalar _s = MX[1, ":"]
scalar rc_sc_colon = _rc
capture scalar _s = S1[1, "#1:"]
scalar rc_sc_hash = _rc
capture scalar _s = S1[1..2, 1]
scalar rc_sc_rng = _rc
scalar sc_dot_miss = missing(S1[., 1])
scalar sc_under_a = MX[1, "_:a"]

* --- 2. Factor `<prefix>.(<terms>)` distribution (`regress` + `fvexpand` + `_rmcoll`) ---
clear
set obs 30
gen int id = ceil(_n / 10)
gen int t = mod(_n - 1, 10) + 1
xtset id t
gen double y = _n + sin(_n) + 0.3 * mod(_n, 3) * cos(_n)
gen double x = cos(_n) + _n / 5
gen double z = mod(_n, 5) + 0.5 * x
gen int g = mod(_n, 3)
gen int h = mod(_n, 2)
gen int cnt = round(abs(y))

regress y i.(g#h)
scalar f_igh_r2 = e(r2)
scalar f_igh_k = colsof(e(b))
fvexpand i.(g#h)
scalar ok_fv_igh = ("`r(varlist)'" == "0b.g#0b.h 0b.g#1.h 1.g#0b.h 1.g#1.h 2.g#0b.h 2.g#1.h")

regress y i.(g#c.x)
scalar f_igcx_r2 = e(r2)
local cn_igcx : colnames e(b)
scalar ok_reg_igcx = ("`cn_igcx'" == "0b.g#c.x 1.g#c.x 2.g#c.x _cons")
fvexpand i.(g#c.x)
scalar ok_fv_igcx = ("`r(varlist)'" == "0b.g#c.x 1.g#c.x 2.g#c.x")

regress y i.(g##h)
scalar f_iggh_r2 = e(r2)
fvexpand i.(g##h)
scalar ok_fv_iggh = ("`r(varlist)'" == "0b.g 1.g 2.g 0b.h 1.h 0b.g#0b.h 0b.g#1o.h 1o.g#0b.h 1.g#1.h 2o.g#0b.h 2.g#1.h")

regress y ib1.(g#h)
scalar f_ib1_r2 = e(r2)
local cn_ib1 : colnames e(b)
scalar ok_reg_ib1 = ("`cn_ib1'" == "0.g#0.h 0.g#1b.h 1b.g#0.h 1b.g#1b.h 2.g#0.h 2.g#1b.h _cons")
fvexpand ib1.(g#h)
scalar ok_fv_ib1 = ("`r(varlist)'" == "0.g#0.h 0.g#1b.h 1b.g#0.h 1b.g#1b.h 2.g#0.h 2.g#1b.h")

capture regress y ib1.(ib2.g#h)
scalar rc_f_base_conflict = _rc

regress y ibn.(g#h)
scalar f_ibn_r2 = e(r2)
regress y o1.(g#h)
scalar f_o1_r2 = e(r2)
local cn_o1 : colnames e(b)
scalar ok_reg_o1 = ("`cn_o1'" == "0b.g#0b.h 0b.g#1.h 1.g#0b.h 1o.g#1o.h 2.g#0b.h 2.g#1.h _cons")

regress y 1.(g#h)
scalar f_1gh_r2 = e(r2)
fvexpand 1.(g#h)
scalar ok_fv_1gh = ("`r(varlist)'" == "1.g#1.h")

regress y o.(g#c.x)
local cn_ogcx : colnames e(b)
scalar ok_reg_ogcx = ("`cn_ogcx'" == "0b.g#c.x 1.g#c.x 2.g#c.x _cons")
fvexpand o.(g#c.x)
scalar ok_fv_ogcx = ("`r(varlist)'" == "0b.g#c.x 1.g#c.x 2.g#c.x")

fvexpand o.(c.x#c.z)
scalar ok_fv_ocxcz = ("`r(varlist)'" == "co.x#co.z")

regress y c.(x g#h)
scalar f_c_mix_r2 = e(r2)
capture regress y c.(x#z)
scalar rc_f_c_nonint = _rc

regress y L.(g#h)
scalar f_Lgh_r2 = e(r2)
fvexpand L.(g#h)
scalar ok_fv_Lgh = ("`r(varlist)'" == "0bL.g#0bL.h 0bL.g#1L.h 1L.g#0bL.h 1L.g#1L.h 2L.g#0bL.h 2L.g#1L.h")

regress y L.(L.g#h)
scalar f_LLgh_r2 = e(r2)
fvexpand L.(c.x#c.z)
scalar ok_fv_Lcxcz = ("`r(varlist)'" == "cL.x#cL.z")
fvexpand L(1/2).(c.x#c.z)
scalar ok_fv_L12cxcz = ("`r(varlist)'" == "cL.x#cL.z cL2.x#cL2.z")

capture regress y D.(g#h)
scalar rc_f_D_fac = _rc
fvexpand D.(c.x#c.z)
scalar ok_fv_Dcxcz = ("`r(varlist)'" == "cD.x#cD.z")

regress y i.(g#h)#c.x
scalar f_igh_cx_r2 = e(r2)
regress y i.(g h#c.x)
scalar f_g_hcx_r2 = e(r2)
regress y i.(c.x)
scalar f_icx_r2 = e(r2)
regress y c.(i.g)
scalar f_cig_r2 = e(r2)
_rmcoll i.(g#h)
scalar ok_rmc_igh = ("`r(varlist)'" == "0b.g#0b.h 0b.g#1.h 1.g#0b.h 1.g#1.h 2.g#0b.h 2.g#1.h")

* --- 3. `oneway` options, `estpost tabstat` commas, `nolo`/`lo`, `mlopts`, `_get_diopts` ---
foreach opt in a anova noa noanova t bon sc si nol nolab w mi me st f o {
    capture oneway y g, `opt'
    scalar rc_ow_`opt' = _rc
}
capture oneway y g, no
scalar rc_ow_bad_no = _rc
capture oneway y g, m
scalar rc_ow_bad_m = _rc

estpost tabstat y x, s(mean, sd)
scalar ep_c1_ok = ("`e(stats)'" == "mean sd")
estpost tabstat y x, s(mean , sd)
scalar ep_c2_ok = ("`e(stats)'" == "mean sd")
estpost tabstat y x, s(mean,,sd)
scalar ep_c3_ok = ("`e(stats)'" == "mean sd")
capture estpost tabstat y x, s(mean,sd)
scalar rc_ep_bad_comma = _rc

capture probit h x, nolo
scalar rc_nl_probit = _rc
capture logit h x, lo
scalar rc_nl_logit = _rc
capture ologit g x, nolo
scalar rc_nl_ologit = _rc
capture poisson cnt x, nolo
scalar rc_nl_poisson = _rc
capture glm y x, nolo
scalar rc_nl_glm = _rc
capture qreg y x, nolo
scalar rc_nl_qreg = _rc
capture rreg y x, nolo
scalar rc_nl_rreg = _rc
capture tobit y x, ll(0) nolo
scalar rc_nl_tobit = _rc
capture xtreg y x, mle nolo
scalar rc_nl_xtreg = _rc

mlopts ml1, nolo
scalar ok_ml_nolo = ("`ml1'" == "nolog")
mlopts ml2, lo
scalar ok_ml_lo = ("`ml2'" == "log")
capture mlopts ml3 rest3, cluster(id),
scalar rc_ml_trail = _rc
scalar ok_ml_trail = ("`rest3'" == "cluster(id)")
capture mlopts ml4 rest4, cluster(id), robust
scalar rc_ml_mid_comma = _rc
capture _get_diopts di1 rest5, cluster(id),
scalar rc_di_trail = _rc
capture _get_diopts di2 rest6, cluster(id), robust
scalar rc_di_mid_comma = _rc

* --- 4. `pcorr` / `lowess` TS varlists + `stmt_cache` regress loop guard ---
capture pcorr d.y L.x z
scalar rc_ts_pcorr = _rc
capture lowess d.y L.x, nodraw
scalar rc_ts_lowess = _rc

local lp_r1 = -1
local lp_r2 = -1
forvalues k = 1/2 {
    capture regress y (x z)
    if `k' == 1 local lp_r1 = _rc
    if `k' == 2 local lp_r2 = _rc
}
scalar rc_stmt_reg1 = `lp_r1'
scalar rc_stmt_reg2 = `lp_r2'
local lp_by = -1
forvalues k = 1/2 {
    capture bysort h: regress y (x z)
    local lp_by = _rc
}
scalar rc_stmt_byreg = `lp_by'

* --- 5. `replace, nopromote` ---
clear
set obs 5
gen byte bv = 1
gen int iv = 1
gen long lv = 1
gen float fv = 1
gen str3 sv = "ab"

capture replace bv = 1, no
scalar rc_rnp_no = _rc
capture replace bv = 1, nop
scalar rc_rnp_nop = _rc
capture replace bv = 1, nopromote nopromote
scalar rc_rnp_dup = _rc
capture replace bv = 1,
scalar rc_rnp_trail = _rc

replace bv = 1.9 in 1, nopromote
replace bv = -1.9 in 2, nopromote
replace bv = 100 in 3, nopromote
replace bv = 101 in 4, nopromote
replace bv = -128 in 5, nopromote
local bt : type bv
scalar ok_rnp_bt = ("`bt'" == "byte")
scalar rnp_b1 = bv[1]
scalar rnp_b2 = bv[2]
scalar rnp_b3 = bv[3]
scalar rnp_b4_miss = missing(bv[4])
scalar rnp_b5_miss = missing(bv[5])

replace iv = 32740 in 1, nopromote
replace iv = 32741 in 2, nopromote
replace iv = 1.9 in 3, nopromote
local it : type iv
scalar ok_rnp_it = ("`it'" == "int")
scalar rnp_i1 = iv[1]
scalar rnp_i2_miss = missing(iv[2])
scalar rnp_i3 = iv[3]

replace lv = 2147483620 in 1, nopromote
replace lv = 2147483621 in 2, nopromote
local lt : type lv
scalar ok_rnp_lt = ("`lt'" == "long")
scalar rnp_l1 = lv[1]
scalar rnp_l2_miss = missing(lv[2])

replace fv = 1e39 in 1, nopromote
replace fv = 1.25 in 2, nopromote
local ft : type fv
scalar ok_rnp_ft = ("`ft'" == "float")
scalar rnp_f1_miss = missing(fv[1])
scalar rnp_f2 = fv[2]

replace sv = "abcdef" in 1, nopromote
local st : type sv
scalar ok_rnp_st = ("`st'" == "str3" & sv[1] == "abc")

* --- 6. `input <type>(<varlist>)` ---
do "inp_ok1.do"
local ta : type a
local tb : type b
local tc : type c
local td : type d
local ts1 : type s1
local ts2 : type s2
local te : type e
scalar ok_inp_1 = ("`ta'" == "double" & "`tb'" == "double" & "`tc'" == "byte" & "`td'" == "byte" & "`ts1'" == "str10" & "`ts2'" == "str10" & "`te'" == "float")
scalar inp_a1 = a[1]
scalar inp_b1 = b[1]

do "inp_ok2.do"
local ta2 : type a
local tb2 : type b
local tsL : type s1
scalar ok_inp_2 = ("`ta2'" == "byte" & "`tb2'" == "double" & "`tsL'" == "strL" & s1[1] == "hello" & s2[1] == "world")

capture do "inp_bad1.do"
scalar rc_inp_empty = _rc

capture do "inp_bad2.do"
scalar rc_inp_type_in = _rc

capture do "inp_bad3.do"
scalar rc_inp_notype = _rc

capture do "inp_bad4.do"
scalar rc_inp_strl_lo = _rc

* --- 7. `#delimit` same-line trailing text ---
do "d_semi.do"
do "d_cr.do"
do "d_nospace.do"

* --- 8. R2 parity: M-1 function-call string subscripts, F-1 omit union, P2 factor/fvexpand/input/oneway/lowess/#delimit ---
clear
set obs 60
gen byte id = ceil(_n / 15)
gen byte t = mod(_n - 1, 15) + 1
xtset id t
gen byte g = mod(_n, 3)
gen byte h = mod(floor(_n / 3), 2)
gen double x = sin(_n) + 0.5
gen double z = cos(_n) + 0.5
gen double y = 1 + 0.5*x + 0.3*z + 0.2*g + 0.1*h + 0.05*sin(_n * 2)

* M-1: strings inside function calls stay scalar indices (`r1`/`c1`, `.` on missing), plus `.a` submatrix & `_` colfullnames
quietly regress y x z
mat R2B = e(b)
mat R2V = e(V)
mat R2A = (1, 2, 3 \ 4, 5, 6 \ 7, 8, 9)
mat colnames R2A = a b c
mat rownames R2A = r1 r2 r3

capture mat R2C1 = R2B[1, colnumb(R2B, "nosuch")]
scalar r2_m1_nosuch_rc = _rc
scalar r2_m1_nosuch_miss = missing(R2C1[1, 1])

capture mat R2C2 = R2A[rownumb(R2A, "zz"), colnumb(R2A, "b")]
scalar r2_m1_zz_rc = _rc
scalar r2_m1_zz_miss = missing(R2C2[1, 1])

mat R2C3 = R2V[rownumb(R2V, "x"), colnumb(R2V, "x")]
local r2_rn3 : rowfullnames R2C3
local r2_cn3 : colfullnames R2C3
scalar r2_m1_v_names_ok = ("`r2_rn3'" == "r1" & "`r2_cn3'" == "c1")

mat R2C4 = (R2B[1, colnumb(R2B, "x")], R2B[1, colnumb(R2B, "z")])
local r2_rn4 : rowfullnames R2C4
local r2_cn4 : colfullnames R2C4
scalar r2_m1_pair_ok = ("`r2_rn4'" == "r1" & "`r2_cn4'" == "c1 c2")

mat R2C5 = R2A[strlen("ab"), strlen("abc")]
local r2_rn5 : rowfullnames R2C5
local r2_cn5 : colfullnames R2C5
scalar r2_m1_strfn_ok = ("`r2_rn5'" == "r1" & "`r2_cn5'" == "c1" & R2C5[1, 1] == 6)

mat R2C6 = R2A["r2", colnumb(R2A, "b")]
local r2_rn6 : rowfullnames R2C6
local r2_cn6 : colfullnames R2C6
scalar r2_m1_mixed_ok = ("`r2_rn6'" == "r2" & "`r2_cn6'" == "b" & R2C6[1, 1] == 5)

mat R2C7 = R2A[2, colnumb(R2A, "b")..colnumb(R2A, "c")]
local r2_cn7 : colfullnames R2C7
scalar r2_m1_rng_ok = ("`r2_cn7'" == "b c" & colsof(R2C7) == 2 & R2C7[1, 2] == 6)

mat R2C8 = R2A[.a, "b"]
scalar r2_m1_extmiss_r = rowsof(R2C8)
mat R2U = (1, 2)
mat colnames R2U = a b
mat coleq R2U = _ eq2
local r2_cf_u : colfullnames R2U
scalar r2_m1_colf_under = ("`r2_cf_u'" == "a eq2:b")

* F-1 & P2-1/P2-2: outer `o#.` union + `o1.(g##h)`, `0b.(g#h)`, `ib1.(1.g)`, `o.(x g#c.x)`, `o1.(2.g)`, `fvexpand`
quietly regress y o1.(o2.g)
mat r2_b1 = e(b)
local r2_c1 : colfullnames r2_b1
scalar r2_f1_o1o2_rk = e(rank)
scalar r2_f1_o1o2_ok = ("`r2_c1'" == "0b.g 1o.g 2o.g _cons")
fvexpand o1.(o2.g)
scalar r2_fv_o1o2_ok = ("`r(varlist)'" == "0b.g 1o.g 2o.g")

quietly regress y o(1 2).(o0.g)
scalar r2_f1_o12o0_rk = e(rank)
quietly regress y o1.(o2.g h)
scalar r2_f1_o1o2h_rk = e(rank)
quietly logit h o1.(o2.g)
scalar r2_f1_logit_rk = e(rank)
quietly poisson g o1.(o2.h) x
scalar r2_f1_pois_rk = e(rank)
quietly areg y o1.(o2.g) x, absorb(id)
scalar r2_f1_areg_rk = e(rank)

quietly regress y o1.(g##h)
mat r2_b2 = e(b)
local r2_c2 : colfullnames r2_b2
scalar r2_f_o1d_ok = ("`r2_c2'" == "0b.g 1.g 2.g 0b.h 1.h 0b.g#0b.h 0b.g#1o.h 1o.g#0b.h 1o.g#1o.h 2o.g#0b.h 2.g#1.h _cons")
fvexpand o1.(g##h)
scalar r2_fv_o1d_ok = ("`r(varlist)'" == "0b.g 1.g 2.g 0b.h 1.h 0b.g#0b.h 0b.g#1o.h 1o.g#0b.h 1o.g#1o.h 2o.g#0b.h 2.g#1.h")

fvexpand o1.(g#h)
scalar r2_fv_o1h_ok = ("`r(varlist)'" == "0b.g#0b.h 0b.g#1.h 1.g#0b.h 1o.g#1o.h 2.g#0b.h 2.g#1.h")
fvexpand o1.(o2.g#h)
scalar r2_fv_o1o2h_ok = ("`r(varlist)'" == "0b.g#0b.h 0b.g#1.h 1.g#0b.h 1.g#1.h 2.g#0b.h 2o.g#1o.h")

quietly regress y 0b.(g#h)
mat r2_b3 = e(b)
local r2_c3 : colfullnames r2_b3
scalar r2_f_0bgh_rk = e(rank)
scalar r2_f_0bgh_ok = ("`r2_c3'" == "0o.g#0o.h _cons")
fvexpand 0b.(g#h)
scalar r2_fv_0bgh_ok = ("`r(varlist)'" == "0o.g#0o.h")

quietly regress y ib1.(1.g)
mat r2_b4 = e(b)
local r2_c4 : colfullnames r2_b4
scalar r2_f_ib11_rk = e(rank)
scalar r2_f_ib11_ok = ("`r2_c4'" == "1b.g _cons")

quietly regress y o.(x g#c.x)
mat r2_b5 = e(b)
local r2_c5 : colfullnames r2_b5
scalar r2_f_oxgcx_rk = e(rank)
scalar r2_f_oxgcx_ok = ("`r2_c5'" == "x 0b.g#co.x 1.g#c.x 2.g#c.x _cons")

quietly regress y o1.(2.g)
mat r2_b6 = e(b)
local r2_c6 : colfullnames r2_b6
scalar r2_f_o12g_ok = ("`r2_c6'" == "1b.g 2.g _cons")

fvexpand i.g#c.(x i.h)
scalar r2_fv_igcxih_ok = ("`r(varlist)'" == "0b.g#c.x 1.g#c.x 2.g#c.x 0b.g#0b.h 0b.g#1.h 1.g#0b.h 1.g#1.h 2.g#0b.h 2.g#1.h")
fvexpand c.(x i.g)#i.h
scalar r2_fv_cxigih_ok = ("`r(varlist)'" == "0b.h#c.x 1.h#c.x 0b.g#0b.h 0b.g#1.h 1.g#0b.h 1.g#1.h 2.g#0b.h 2.g#1.h")
fvexpand L(1/2).(g##c.x)
scalar r2_fv_L12_ord = ("`r(varlist)'" == "0bL.g 1L.g 2L.g 0bL2.g 1L2.g 2L2.g L.x L2.x 0bL.g#coL.x 1L.g#cL.x 2L.g#cL.x 0bL2.g#coL2.x 1L2.g#cL2.x 2L2.g#cL2.x")

* P2-4 & P3-9: oneway `no*` / `label` options and duplicate/conflict rejections
capture oneway y g, t nomeans nostandard nofreq noobs nowrap nomissing label
scalar r2_ow_all_ok = _rc
capture oneway y g, t t
scalar r2_ow_dup_rc = _rc
capture oneway y g, anova noanova
scalar r2_ow_conf_rc = _rc
capture oneway y g, label nolabel
scalar r2_ow_lbl_conf_rc = _rc

* P2-5: lowess with TS ops preserves `c(changed)` on `gen()` and clean state without `gen()`
save "r2_lowess.dta", replace
use "r2_lowess.dta", clear
quietly lowess y L.x, nograph
scalar r2_low_nogen_chg = c(changed)
capture use "r2_lowess.dta"
scalar r2_low_nogen_use_rc = _rc

use "r2_lowess.dta", clear
quietly lowess y L.x, nograph gen(sm)
scalar r2_low_gen_chg = c(changed)
capture use "r2_lowess.dta"
scalar r2_low_gen_use_rc = _rc

* P2-3 & P3-7: input repeated/trailing type words & r(104)
do "inp_r2_dup.do"
local t_r2a : type a
scalar r2_inp_dup_ok = ("`t_r2a'" == "byte")
do "inp_r2_trail.do"
local t_r2b : type a
scalar r2_inp_trail_ok = ("`t_r2b'" == "byte")
capture do "inp_r2_onlyty.do"
scalar r2_inp_onlyty_rc = _rc

* P2-6 & P3-12: `#delimit` inside `;` mode (.do and .ado) and `cr,`/`cr)` delimiters
global R2D 0
do "d_r2_semi_same.do"
scalar r2_dl_semi_same = $R2D
global R2D 0
do "d_r2_cr_same.do"
scalar r2_dl_cr_same = $R2D
capture do "d_r2_semi_junk.do"
scalar r2_dl_semi_junk_rc = _rc
global R2D 0
do "d_r2_cr_comma.do"
scalar r2_dl_cr_comma = $R2D

global R2A 0
global R2B 0
do "d_r2_prog_ok.do"
scalar r2_prog_dl_a = $R2A
scalar r2_prog_dl_b = $R2B
global R2A 0
do "d_r2_prog_top.do"
scalar r2_prog_dl_top = $R2A
capture do "d_r2_prog_bad.do"
scalar r2_prog_dl_bad_rc = _rc
"##;
    let case = DiffCase::new(
        "wave2d_m9_matrix_subscripts_factor_dist_input_and_options",
        script,
    )
    .require_addons(["estout"])
    .with_input_file(
        "inp_ok1.do",
        b"clear\ninput double(a b) byte (c d) str10(s1 s2) e\n1.5 2.5 3 4 hi lo 5.5\nend\n".to_vec(),
    )
    .with_input_file(
        "inp_ok2.do",
        b"clear\ninput byte(a)double(b) strL(s1 s2)\n7 8.25 hello world\nend\n".to_vec(),
    )
    .with_input_file("inp_bad1.do", b"clear\ninput double()\nend\n".to_vec())
    .with_input_file(
        "inp_bad2.do",
        b"clear\ninput double(byte a)\n1\nend\n".to_vec(),
    )
    .with_input_file("inp_bad3.do", b"clear\ninput (a b)\n1 2\nend\n".to_vec())
    .with_input_file(
        "inp_bad4.do",
        b"clear\ninput strl(s1 s2)\nhi lo\nend\n".to_vec(),
    )
    .with_input_file(
        "d_semi.do",
        b"#delimit ; trailing ignored text\nscalar del_v1 = 11;\n#delimit cr also ignored\nscalar del_v2 = 22\n".to_vec(),
    )
    .with_input_file(
        "d_cr.do",
        b"#delimit ;\nscalar del_v3 = 33; #delimit cr trailing text\nscalar del_v4 = 44\n".to_vec(),
    )
    .with_input_file(
        "d_nospace.do",
        b"#delimit;junk\nscalar del_v5 = 55;\n#delimit cr;\nscalar del_v6 = 66\n".to_vec(),
    )
    .with_input_file(
        "inp_r2_dup.do",
        b"clear\ninput double byte a\n5\nend\n".to_vec(),
    )
    .with_input_file(
        "inp_r2_trail.do",
        b"clear\ninput byte a double\n5\nend\n".to_vec(),
    )
    .with_input_file("inp_r2_onlyty.do", b"clear\ninput double\nend\n".to_vec())
    .with_input_file(
        "d_r2_semi_same.do",
        b"#delimit ;\n#delimit ; global R2D 5 ;\n#delimit cr\n".to_vec(),
    )
    .with_input_file(
        "d_r2_cr_same.do",
        b"#delimit ;\n#delimit cr; global R2D 7\n".to_vec(),
    )
    .with_input_file(
        "d_r2_semi_junk.do",
        b"#delimit ;\n#delimit ; nosuchcmd ;\n".to_vec(),
    )
    .with_input_file(
        "d_r2_cr_comma.do",
        b"#delimit ;\n#delimit cr, junk\nglobal R2D 12\n".to_vec(),
    )
    .with_input_file(
        "d_r2_prog_ok.do",
        b"#delimit ;\nprogram define r2dl_ok;\n  #delimit ; global R2A 21 ;\n  #delimit cr; global R2B 22\nend\nr2dl_ok\n".to_vec(),
    )
    .with_input_file(
        "d_r2_prog_top.do",
        b"#delimit ;\n#delimit cr; program define r2dl_top\n  global R2A 23\nend\nr2dl_top\n".to_vec(),
    )
    .with_input_file(
        "d_r2_prog_bad.do",
        b"#delimit ;\n#delimit ; nosuchcmd\nprogram define r2dl_bad;\n  global R2A 24;\nend;\n".to_vec(),
    )
    .require_scalars([
        scalar_key::scalar("m_r1_r"),
        scalar_key::scalar("m_r1_c"),
        scalar_key::scalar("m_r1_11"),
        scalar_key::scalar("m_r1_24"),
        scalar_key::scalar("ok_m_r1_rn"),
        scalar_key::scalar("m_r2_r"),
        scalar_key::scalar("m_r2_c"),
        scalar_key::scalar("m_r2_11"),
        scalar_key::scalar("m_r2_22"),
        scalar_key::scalar("ok_m_r2_cn"),
        scalar_key::scalar("m_r3_11"),
        scalar_key::scalar("m_r3_22"),
        scalar_key::scalar("m_r4_11"),
        scalar_key::scalar("m_r5_c"),
        scalar_key::scalar("m_r5_21"),
        scalar_key::scalar("m_r6_c"),
        scalar_key::scalar("m_r6_11"),
        scalar_key::scalar("ok_m_r6_cn"),
        scalar_key::scalar("m_r7_r"),
        scalar_key::scalar("m_r7_c"),
        scalar_key::scalar("m_r7_23"),
        scalar_key::scalar("m_r8_c"),
        scalar_key::scalar("m_r8_11"),
        scalar_key::scalar("m_r9_c"),
        scalar_key::scalar("m_r9_21"),
        scalar_key::scalar("ok_m_r10_cn"),
        scalar_key::scalar("ok_m_mx_cfn_q"),
        scalar_key::scalar("m_r11_r"),
        scalar_key::scalar("m_r11_21"),
        scalar_key::scalar("ok_m_r11_st"),
        scalar_key::scalar("ok_m_r12_st"),
        scalar_key::scalar("ok_m_r13_st"),
        scalar_key::scalar("m_r14_21"),
        scalar_key::scalar("m_r15_r"),
        scalar_key::scalar("m_r15_miss"),
        scalar_key::scalar("rc_m_noeq"),
        scalar_key::scalar("rc_m_empty_miss"),
        scalar_key::scalar("rc_m_h3_miss"),
        scalar_key::scalar("rc_m_h0"),
        scalar_key::scalar("rc_m_eq_rng1"),
        scalar_key::scalar("rc_m_eq_rng2"),
        scalar_key::scalar("rc_m_eq_rng3"),
        scalar_key::scalar("rc_m_oor_sub"),
        scalar_key::scalar("rc_sc_eq"),
        scalar_key::scalar("rc_sc_colon"),
        scalar_key::scalar("rc_sc_hash"),
        scalar_key::scalar("rc_sc_rng"),
        scalar_key::scalar("sc_dot_miss"),
        scalar_key::scalar("sc_under_a"),
        scalar_key::scalar("f_igh_r2"),
        scalar_key::scalar("f_igh_k"),
        scalar_key::scalar("ok_fv_igh"),
        scalar_key::scalar("f_igcx_r2"),
        scalar_key::scalar("ok_reg_igcx"),
        scalar_key::scalar("ok_fv_igcx"),
        scalar_key::scalar("f_iggh_r2"),
        scalar_key::scalar("ok_fv_iggh"),
        scalar_key::scalar("f_ib1_r2"),
        scalar_key::scalar("ok_reg_ib1"),
        scalar_key::scalar("ok_fv_ib1"),
        scalar_key::scalar("rc_f_base_conflict"),
        scalar_key::scalar("f_ibn_r2"),
        scalar_key::scalar("f_o1_r2"),
        scalar_key::scalar("ok_reg_o1"),
        scalar_key::scalar("f_1gh_r2"),
        scalar_key::scalar("ok_fv_1gh"),
        scalar_key::scalar("ok_reg_ogcx"),
        scalar_key::scalar("ok_fv_ogcx"),
        scalar_key::scalar("ok_fv_ocxcz"),
        scalar_key::scalar("f_c_mix_r2"),
        scalar_key::scalar("rc_f_c_nonint"),
        scalar_key::scalar("f_Lgh_r2"),
        scalar_key::scalar("ok_fv_Lgh"),
        scalar_key::scalar("f_LLgh_r2"),
        scalar_key::scalar("ok_fv_Lcxcz"),
        scalar_key::scalar("ok_fv_L12cxcz"),
        scalar_key::scalar("rc_f_D_fac"),
        scalar_key::scalar("ok_fv_Dcxcz"),
        scalar_key::scalar("f_igh_cx_r2"),
        scalar_key::scalar("f_g_hcx_r2"),
        scalar_key::scalar("f_icx_r2"),
        scalar_key::scalar("f_cig_r2"),
        scalar_key::scalar("ok_rmc_igh"),
        scalar_key::scalar("rc_ow_a"),
        scalar_key::scalar("rc_ow_anova"),
        scalar_key::scalar("rc_ow_noa"),
        scalar_key::scalar("rc_ow_noanova"),
        scalar_key::scalar("rc_ow_t"),
        scalar_key::scalar("rc_ow_bon"),
        scalar_key::scalar("rc_ow_sc"),
        scalar_key::scalar("rc_ow_si"),
        scalar_key::scalar("rc_ow_nol"),
        scalar_key::scalar("rc_ow_nolab"),
        scalar_key::scalar("rc_ow_w"),
        scalar_key::scalar("rc_ow_mi"),
        scalar_key::scalar("rc_ow_me"),
        scalar_key::scalar("rc_ow_st"),
        scalar_key::scalar("rc_ow_f"),
        scalar_key::scalar("rc_ow_o"),
        scalar_key::scalar("rc_ow_bad_no"),
        scalar_key::scalar("rc_ow_bad_m"),
        scalar_key::scalar("ep_c1_ok"),
        scalar_key::scalar("ep_c2_ok"),
        scalar_key::scalar("ep_c3_ok"),
        scalar_key::scalar("rc_ep_bad_comma"),
        scalar_key::scalar("rc_nl_probit"),
        scalar_key::scalar("rc_nl_logit"),
        scalar_key::scalar("rc_nl_ologit"),
        scalar_key::scalar("rc_nl_poisson"),
        scalar_key::scalar("rc_nl_glm"),
        scalar_key::scalar("rc_nl_qreg"),
        scalar_key::scalar("rc_nl_rreg"),
        scalar_key::scalar("rc_nl_tobit"),
        scalar_key::scalar("rc_nl_xtreg"),
        scalar_key::scalar("ok_ml_nolo"),
        scalar_key::scalar("ok_ml_lo"),
        scalar_key::scalar("rc_ml_trail"),
        scalar_key::scalar("ok_ml_trail"),
        scalar_key::scalar("rc_ml_mid_comma"),
        scalar_key::scalar("rc_di_trail"),
        scalar_key::scalar("rc_di_mid_comma"),
        scalar_key::scalar("rc_ts_pcorr"),
        scalar_key::scalar("rc_ts_lowess"),
        scalar_key::scalar("rc_stmt_reg1"),
        scalar_key::scalar("rc_stmt_reg2"),
        scalar_key::scalar("rc_stmt_byreg"),
        scalar_key::scalar("rc_rnp_no"),
        scalar_key::scalar("rc_rnp_nop"),
        scalar_key::scalar("rc_rnp_dup"),
        scalar_key::scalar("rc_rnp_trail"),
        scalar_key::scalar("ok_rnp_bt"),
        scalar_key::scalar("rnp_b1"),
        scalar_key::scalar("rnp_b2"),
        scalar_key::scalar("rnp_b3"),
        scalar_key::scalar("rnp_b4_miss"),
        scalar_key::scalar("rnp_b5_miss"),
        scalar_key::scalar("ok_rnp_it"),
        scalar_key::scalar("rnp_i1"),
        scalar_key::scalar("rnp_i2_miss"),
        scalar_key::scalar("rnp_i3"),
        scalar_key::scalar("ok_rnp_lt"),
        scalar_key::scalar("rnp_l1"),
        scalar_key::scalar("rnp_l2_miss"),
        scalar_key::scalar("ok_rnp_ft"),
        scalar_key::scalar("rnp_f1_miss"),
        scalar_key::scalar("rnp_f2"),
        scalar_key::scalar("ok_rnp_st"),
        scalar_key::scalar("ok_inp_1"),
        scalar_key::scalar("inp_a1"),
        scalar_key::scalar("inp_b1"),
        scalar_key::scalar("ok_inp_2"),
        scalar_key::scalar("rc_inp_empty"),
        scalar_key::scalar("rc_inp_type_in"),
        scalar_key::scalar("rc_inp_notype"),
        scalar_key::scalar("rc_inp_strl_lo"),
        scalar_key::scalar("del_v1"),
        scalar_key::scalar("del_v2"),
        scalar_key::scalar("del_v3"),
        scalar_key::scalar("del_v4"),
        scalar_key::scalar("del_v5"),
        scalar_key::scalar("del_v6"),
        scalar_key::scalar("r2_m1_nosuch_rc"),
        scalar_key::scalar("r2_m1_nosuch_miss"),
        scalar_key::scalar("r2_m1_zz_rc"),
        scalar_key::scalar("r2_m1_zz_miss"),
        scalar_key::scalar("r2_m1_v_names_ok"),
        scalar_key::scalar("r2_m1_pair_ok"),
        scalar_key::scalar("r2_m1_strfn_ok"),
        scalar_key::scalar("r2_m1_mixed_ok"),
        scalar_key::scalar("r2_m1_rng_ok"),
        scalar_key::scalar("r2_m1_extmiss_r"),
        scalar_key::scalar("r2_m1_colf_under"),
        scalar_key::scalar("r2_f1_o1o2_rk"),
        scalar_key::scalar("r2_f1_o1o2_ok"),
        scalar_key::scalar("r2_fv_o1o2_ok"),
        scalar_key::scalar("r2_f1_o12o0_rk"),
        scalar_key::scalar("r2_f1_o1o2h_rk"),
        scalar_key::scalar("r2_f1_logit_rk"),
        scalar_key::scalar("r2_f1_pois_rk"),
        scalar_key::scalar("r2_f1_areg_rk"),
        scalar_key::scalar("r2_f_o1d_ok"),
        scalar_key::scalar("r2_fv_o1d_ok"),
        scalar_key::scalar("r2_fv_o1h_ok"),
        scalar_key::scalar("r2_fv_o1o2h_ok"),
        scalar_key::scalar("r2_f_0bgh_rk"),
        scalar_key::scalar("r2_f_0bgh_ok"),
        scalar_key::scalar("r2_fv_0bgh_ok"),
        scalar_key::scalar("r2_f_ib11_rk"),
        scalar_key::scalar("r2_f_ib11_ok"),
        scalar_key::scalar("r2_f_oxgcx_rk"),
        scalar_key::scalar("r2_f_oxgcx_ok"),
        scalar_key::scalar("r2_f_o12g_ok"),
        scalar_key::scalar("r2_fv_igcxih_ok"),
        scalar_key::scalar("r2_fv_cxigih_ok"),
        scalar_key::scalar("r2_fv_L12_ord"),
        scalar_key::scalar("r2_ow_all_ok"),
        scalar_key::scalar("r2_ow_dup_rc"),
        scalar_key::scalar("r2_ow_conf_rc"),
        scalar_key::scalar("r2_ow_lbl_conf_rc"),
        scalar_key::scalar("r2_low_nogen_chg"),
        scalar_key::scalar("r2_low_nogen_use_rc"),
        scalar_key::scalar("r2_low_gen_chg"),
        scalar_key::scalar("r2_low_gen_use_rc"),
        scalar_key::scalar("r2_inp_dup_ok"),
        scalar_key::scalar("r2_inp_trail_ok"),
        scalar_key::scalar("r2_inp_onlyty_rc"),
        scalar_key::scalar("r2_dl_semi_same"),
        scalar_key::scalar("r2_dl_cr_same"),
        scalar_key::scalar("r2_dl_semi_junk_rc"),
        scalar_key::scalar("r2_dl_cr_comma"),
        scalar_key::scalar("r2_prog_dl_a"),
        scalar_key::scalar("r2_prog_dl_b"),
        scalar_key::scalar("r2_prog_dl_top"),
        scalar_key::scalar("r2_prog_dl_bad_rc"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m9_ado_delimit_semicolon_mode() {
    use rustata_kernel::runtime::ado_loader::parse_ado_programs;
    use rustata_kernel::session::{StataScalar, StataSession};

    // 1. Inside a `#delimit ;` `.ado` program body, `#delimit ; <stmt>;` and `#delimit cr; <stmt>`
    //    both execute the trailing statement on the same line.
    let progs_ok = parse_ado_programs(
        "r2dl_ok.ado",
        "#delimit ;\nprogram define r2dl_ok;\n  #delimit ; scalar R2A = 21 ;\n  #delimit cr; scalar R2B = 22\nend\n",
    )
    .expect("parse r2dl_ok.ado");
    assert_eq!(progs_ok.len(), 1);
    assert_eq!(progs_ok[0].name, "r2dl_ok");

    // 2. Top-level `#delimit cr; program define ...` in `;` mode switches to CR and defines program.
    let progs_top = parse_ado_programs(
        "r2dl_top.ado",
        "#delimit ;\n#delimit cr; program define r2dl_top\n  scalar R2A = 23\nend\n",
    )
    .expect("parse r2dl_top.ado");
    assert_eq!(progs_top.len(), 1);
    assert_eq!(progs_top[0].name, "r2dl_top");

    // 3. Top-level `#delimit ; junk` in `;` mode starts an open `;`-statement `junk`, swallowing
    //    `program define r2dl_bad;` so `r2dl_bad` is not defined (matching Stata 19.5 r(199)).
    let progs_bad = parse_ado_programs(
        "r2dl_bad.ado",
        "#delimit ;\n#delimit ; junk\nprogram define r2dl_bad;\n  scalar R2A = 24;\nend;\n",
    )
    .expect("parse r2dl_bad.ado");
    assert!(
        progs_bad.is_empty(),
        "expected no program defined after `#delimit ; junk`, got {:?}",
        progs_bad.iter().map(|p| &p.name).collect::<Vec<_>>()
    );

    // 4. Execute `r2dl_ok` and `r2dl_top` end-to-end.
    let mut session = StataSession::new(".");
    for p in progs_ok.into_iter().chain(progs_top) {
        session.register_program(p).expect("register program");
    }
    session.run_script("r2dl_ok\n").expect("run r2dl_ok");
    assert_eq!(session.scalar("R2A"), Some(&StataScalar::from_f64(21.0)));
    assert_eq!(session.scalar("R2B"), Some(&StataScalar::from_f64(22.0)));
    session.run_script("r2dl_top\n").expect("run r2dl_top");
    assert_eq!(session.scalar("R2A"), Some(&StataScalar::from_f64(23.0)));
}

#[test]
fn wave2d_m10_matrix_estpost_regress_postqual() {
    let script = r##"
clear all
set obs 36
gen byte id = mod(_n - 1, 6) + 1
gen byte t = ceil(_n / 6)
xtset id t
gen byte g = mod(_n, 3) + 1
gen byte h = mod(_n, 3)
gen byte cl6 = mod(_n, 6) + 1
gen byte d1 = (g == 1)
gen byte d2 = (g == 2)
gen byte d3 = (g == 3)
gen byte yb = (mod(_n, 2) == 0)
gen byte yc = mod(_n, 4) + 1
gen double c5 = 5
gen double one = 1
gen double x = _n * 0.4 + mod(_n, 5)
gen double z = sin(_n) * 2
gen double z2 = z * 2
gen double w = 1 + mod(_n, 4)
gen double y = 2 + 1.5*x - 0.7*z + 0.5*d1 - 0.3*d2 + mod(_n, 7)*0.1
gen double y0 = 1.5*x - 0.7*z + mod(_n, 7)*0.1
gen double yconst = 100 + mod(_n, 3)*0.01
gen double xsmall = mod(_n, 5) - 2
gen double y5 = 5
gen str6 s = cond(mod(_n, 2) == 0, "a,b", "c,d")

* ============================================================================
* 1. Matrix single-equation ":" / "_:" slicing and "_" equation normalization
* ============================================================================
quietly logit yb x z
matrix B_log = e(b)
matrix R_log_c = B_log[1, ":"]
matrix R_log_u = B_log[1, "_:"]
scalar m_log_c = colsof(R_log_c)
scalar m_log_u = colsof(R_log_u)
scalar m_log_v1 = el(R_log_c, 1, 1)
capture scalar s_log_c = B_log[1, ":"]
scalar m_log_scal_rc = _rc

quietly probit yb x z
matrix B_prb = e(b)
matrix R_prb_c = B_prb[1, ":"]
scalar m_prb_c = colsof(R_prb_c)
scalar m_prb_v1 = el(R_prb_c, 1, 1)

quietly poisson yc x z
matrix B_poi = e(b)
matrix R_poi_u = B_poi[1, "_:"]
scalar m_poi_u = colsof(R_poi_u)
scalar m_poi_v1 = el(R_poi_u, 1, 1)

quietly ologit g x z
matrix B_olo = e(b)
capture matrix R_olo_c = B_olo[1, ":"]
scalar m_olo_c_rc = _rc
capture matrix R_olo_u = B_olo[1, "_:"]
scalar m_olo_u_rc = _rc

matrix S1 = (1, 2 \ 3, 4)
matrix colnames S1 = eq1:a eq1:b
matrix rownames S1 = r1:u r1:v
matrix S1_cc = S1[1, ":"]
matrix S1_rr = S1[":", 1]
matrix S1_uu = S1["_:", "_:"]
scalar m_s1_ok = (colsof(S1_cc) == 2) & (rowsof(S1_rr) == 2) & (rowsof(S1_uu) == 2) & (colsof(S1_uu) == 2)
capture matrix S1_bad = S1[1, ":a"]
scalar m_s1_bada_rc = _rc

matrix M1 = (10, 20, 30, 40)
matrix colnames M1 = _:a eq2:b _:c eq2:d
local ce_m1 : coleq M1
matrix M1_c = M1[1, ":"]
matrix M1_u = M1[1, "_:"]
matrix M1_e = M1[1, "eq2:"]
matrix M1_a = M1[1, "_:a"]
scalar m_m1_ok = (`"`ce_m1'"' == "_ eq2 _ eq2") & (colsof(M1_c) == 1) & (el(M1_c,1,1) == 10) & (el(M1_u,1,1) == 10) & (el(M1_e,1,1) == 20) & (el(M1_a,1,1) == 10)

matrix N1 = (1, 2, 3)
matrix coleq N1 = _ eq2 _
local ce_n1 : coleq N1
matrix N1_c = N1[1, ":"]
matrix N1_h2 = N1[1, "#2:"]
scalar m_n1_ok = (`"`ce_n1'"' == "_ eq2 _") & (el(N1_c,1,1) == 1) & (el(N1_h2,1,1) == 2)

mata: st_matrix("U1", (7, 8, 9))
mata: st_matrixcolstripe("U1", ("_", "a" \ "e2", "b" \ "_", "c"))
matrix U1_c = U1[1, ":"]
matrix U1_a = U1[1, "_:a"]
scalar m_u1_ok = (el(U1_c,1,1) == 7) & (el(U1_a,1,1) == 7)

matrix P1 = (1, 2, 3)
matrix colnames P1 = eq1:a eq2:b eq1:c
capture matrix P1_c = P1[1, ":"]
scalar m_p1_c_rc = _rc

* ============================================================================
* 2. estpost tabstat statistic abbreviations & case insensitivity
* ============================================================================
estpost tabstat x, stat(me co su ma mi r sd v cv sem sk k med iqr p1 p5 p10 p25 p75 p90 p95 p99) col(var)
local ep_st1 "`e(stats)'"
matrix EP_X = e(x)
estpost tabstat x, stat(n q) col(var)
local ep_st_nq "`e(stats)'"
matrix EP_NQ = e(x)
scalar ep_all_ok = (`"`ep_st1'"' == "mean count sum max min range sd variance cv semean skewness kurtosis p50 iqr p1 p5 p10 p25 p75 p90 p95 p99") & (colsof(EP_X) == 22) & (`"`ep_st_nq'"' == "count p25 p50 p75") & (colsof(EP_NQ) == 4)
scalar ep_med_v = el(EP_X, 1, 13)

estpost tabstat x, stat(MED Mean COUNT Range Q)
local ep_st2 "`e(stats)'"
scalar ep_case_ok = (`"`ep_st2'"' == "p50 mean count range p25 p50 p75")

estpost tabstat x [aw=w], stat(me med sd sk k q) by(g) col(stat), if g > 1
scalar ep_by_n = e(N)
estpost tabstat x, stat(med sem r v),
scalar ep_trail_n = e(N)

capture estpost tabstat x, stat(c)
scalar ep_bad_c_rc = _rc
capture estpost tabstat x, stat(s)
scalar ep_bad_s_rc = _rc
capture estpost tabstat x, stat(m)
scalar ep_bad_m_rc = _rc
capture estpost tabstat x, stat(se)
scalar ep_bad_se_rc = _rc
capture estpost tabstat x, stat(iq)
scalar ep_bad_iq_rc = _rc
capture estpost tabstat x, stat(p)
scalar ep_bad_p_rc = _rc
capture estpost tabstat x, stat(p2)
scalar ep_bad_p2_rc = _rc

* ============================================================================
* 3. regress options: hc2, hc3, hascons, tsscons, constant + OPT-23 loop
* ============================================================================
regress y d1 d2 d3 x, hascons
matrix _B = e(b)
local cn_hc : colnames _B
scalar hc_cn_ok = (`"`cn_hc'"' == "d1 d2 d3 x o._cons")
scalar hc_dfm = e(df_m)
scalar hc_dfr = e(df_r)
scalar hc_rank = e(rank)
scalar hc_r2 = e(r2)
scalar hc_r2a = e(r2_a)
scalar hc_F = e(F)
scalar hc_ll0 = e(ll_0)
predict double yh_hc, xb

regress y d1 d2 d3 x
predict double yh_std, xb
gen double d_hc = abs(yh_hc - yh_std)
quietly summarize d_hc
scalar hc_pred_ok = (r(max) < 1e-10)

regress y d1 d2 d3 x, hascons robust
scalar hcr_dfm = e(df_m)
scalar hcr_F = e(F)
regress y d1 d2 d3 x, hascons hc2
scalar hc2_F = e(F)
regress y d1 d2 d3 x, hascons hc3
scalar hc3_F = e(F)
regress y d1 d2 d3 x, hascons cluster(cl6)
scalar hccl_dfm = e(df_m)
scalar hccl_F = e(F)
regress y d1 d2 d3 x, hascons cluster(g)
scalar hcclg_rank = e(rank)
scalar hcclg_fmiss = missing(e(F))
regress y d1 d2 d3 x [aw=w], hascons
scalar hcaw_r2 = e(r2)
scalar hcaw_F = e(F)
regress y d1 d2 d3 x [fw=w], hascons
scalar hcfw_F = e(F)
regress y d1 d2 d3 x [pw=w], hascons
scalar hcpw_F = e(F)
regress y x z, hascons
matrix _B = e(b)
local cn_hcn : colnames _B
scalar hcn_ok = (`"`cn_hcn'"' == "x z _cons") & (e(df_m) == 2)
regress y ibn.g x, hascons
matrix _B = e(b)
local cn_ibn : colnames _B
scalar hc_ibn_ok = (`"`cn_ibn'"' == "1bn.g 2.g 3.g x o._cons")
regress y5 d1 d2 d3 x, hascons
scalar hcy5_ok = (e(df_m) == 3) & (e(rank) == 0) & missing(e(r2)) & missing(e(F)) & missing(e(ll_0))

* noconstant tsscons (OLS + robust + hc2 + hc3 + cluster + collinear + rss > tss)
regress y x z, noconstant tsscons
scalar tc_dfm = e(df_m)
scalar tc_r2 = e(r2)
scalar tc_r2a = e(r2_a)
scalar tc_F = e(F)
scalar tc_ll0_miss = missing(e(ll_0))
regress y x z, noconstant tsscons robust
scalar tcr_dfm = e(df_m)
scalar tcr_F = e(F)
regress y x z, noconstant tsscons vce(hc3)
scalar tchc3_F = e(F)
regress y x z, noconstant tsscons cluster(cl6)
scalar tccl_F = e(F)
regress y z2 x z, noconstant tsscons robust
scalar tccoll_dfm = e(df_m)
scalar tccoll_F = e(F)
regress y x, noconstant tsscons
scalar tc1_ok = (e(df_m) == 0) & (e(F) == 0)
regress y x, noconstant tsscons robust
scalar tc1r_ok = (e(df_m) == 0) & (e(F) == 0)
regress yconst xsmall z, noconstant tsscons
scalar tcrss_ok = missing(e(r2)) & missing(e(r2_a)) & (e(F) == 0) & (e(mss) == 0)
regress yconst xsmall z, noconstant tsscons robust
scalar tcrss_r_F = e(F)

* standalone hc/hc2/hc3, constant, abbreviations, precedence & replay
regress y x z, hc
scalar shc_ok = ("`e(vce)'" == "hc2") & ("`e(vcetype)'" == "Robust HC2")
scalar shc_F = e(F)
regress y x z, hc3
scalar shc3_ok = ("`e(vce)'" == "hc3") & ("`e(vcetype)'" == "Robust HC3")
scalar shc3_F = e(F)
regress y x z, hc2 hc3
scalar shc23_ok = ("`e(vce)'" == "hc2 hc3") & ("`e(vcetype)'" == "Robust HC2")
regress y x z, hc3 vce(hc2)
scalar shc3v2_ok = ("`e(vce)'" == "hc3") & ("`e(vcetype)'" == "Robust HC2")
regress y x z, hc3 robust
scalar shc3r_ok = ("`e(vce)'" == "robust")
regress y x z, hc3 cluster(cl6)
scalar shc3c_ok = ("`e(vce)'" == "cluster")
regress y x z [pw=w], hc3
scalar shc3pw_ok = ("`e(vce)'" == "robust")
scalar shc3pw_F = e(F)
capture regress y x z, hc2 vce(hc2)
scalar rc_hc2_dup = _rc
capture regress y x z, hc3 vce(hc3)
scalar rc_hc3_dup = _rc
capture regress y x z, hc2 vce(cluster cl6)
scalar rc_hc2_vcecl = _rc
capture regress y x z, tss
scalar rc_tss_abbrev = _rc

regress y x z, noconstant constant
scalar c_over_nc = (e(rank) == 3)
regress y x z, constant noconstant
scalar c_over_nc2 = (e(rank) == 3)
regress y d1 d2 d3 x, noconstant hascons
matrix _B = e(b)
local cn_nh : colnames _B
scalar hc_over_nc = (`"`cn_nh'"' == "d1 d2 d3 x o._cons")
regress y d1 d2 d3 x, h
matrix _B = e(b)
local cn_h1 : colnames _B
scalar h_abbrev_ok = (`"`cn_h1'"' == "d1 d2 d3 x o._cons")

regress y x z
capture regress, constant
scalar rep_const_rc = _rc
capture regress, c
scalar rep_c_rc = _rc
capture regress, noconstant
scalar rep_noc_rc = _rc
capture regress, hascons
scalar rep_hc_rc = _rc
capture regress, tsscons
scalar rep_tc_rc = _rc
capture regress, hc2
scalar rep_hc2_rc = _rc
capture regress, hc3
scalar rep_hc3_rc = _rc

* Exercise OPT-23 cached plan inside forvalues loop
forvalues k = 1/2 {
    regress y d1 d2 d3 x, hascons
    scalar loop_hc_F_`k' = e(F)
    regress y x z, hc3
    scalar loop_hc3_F_`k' = e(F)
    regress y x z, noconstant tsscons robust
    scalar loop_tc_F_`k' = e(F)
}

* ============================================================================
* 4. Post-option qualifiers & trailing commas across standard commands
* ============================================================================
logit yb x, cluster(id),
scalar pq_log_trail = e(N)
logit yb x,,
scalar pq_log_dbl = e(N)
logit yb x, , if g > 1
scalar pq_log_empty_if = e(N)
logit yb x, cluster(id), if g > 1
scalar pq_log_if = e(N)
logit yb x, cluster(id), in 1/24
scalar pq_log_in = e(N)
logit yb x, cluster(id), [pw=w]
scalar pq_log_pw = e(N)
logit yb x, cluster(id), if g > 1, level(90)
scalar pq_log_if_opt = e(N)
logit yb x if g > 1, cluster(id), [pw=w]
scalar pq_log_if_then_pw = e(N)
logit yb x, robust, , level(90)
scalar pq_log_alt_opt = e(N)
logit yb x, , , robust
scalar pq_log_3c_opt = e(N)
logit yb x, robust, if(g > 1)
scalar pq_log_ifparen = e(N)
logit yb x, robust, if g > 1, , [pw=w]
scalar pq_log_if_alt_pw = e(N)
probit yb x, cluster(id), if g > 1
scalar pq_prb_if = e(N)
poisson yc x, cluster(id), if g > 1
scalar pq_poi_if = e(N)
ologit g x, cluster(id),
scalar pq_olo_trail = e(N)
areg y x, absorb(id) cluster(id), if g > 1
scalar pq_areg_if = e(N)
xtreg y x, fe cluster(id), if g > 1
scalar pq_xtreg_if = e(N)
ivregress 2sls y (x = z), cluster(id), if g > 1
scalar pq_ivreg_if = e(N)
summarize y, detail, if g > 1
scalar pq_sum_if = r(N)
tabulate g if x > 2, nolabel, [w=w]
scalar pq_tab_w = r(N)
correlate y x, covariance, if g > 1
scalar pq_corr_if = r(N)
xi: logit yb x i.g, cluster(id), if g > 1
scalar pq_xi_log = e(N)

* Invalid multi-comma / duplicate qualifiers / option-less commands
capture logit yb x, robust, level(90)
scalar pq_bad_opt2_rc = _rc
capture logit yb x, , , if g > 1
scalar pq_bad_3c_if_rc = _rc
capture logit yb x if g > 1, robust, if g < 3
scalar pq_dup_if_rc = _rc
capture logit yb x in 1/20, robust, in 5/25
scalar pq_dup_in_rc = _rc
capture logit yb x [pw=w], robust, [pw=w]
scalar pq_dup_wt_rc = _rc
capture logit yb x, robust, [pw=w] junk
scalar pq_junk_rc = _rc
capture count, , if g > 1
scalar pq_count_err = (_rc != 0)

* User program shadowing built-in still sees raw `0'
program drop _all
program define olog
    c_local seen_olog `"`0'"'
end
olog foo, bar, baz
scalar pq_user_prog_ok = (`"`seen_olog'"' == "foo, bar, baz")

* ============================================================================
* 5. M10 R2/R3 Fable fixes (glued post-qualifiers, hascons/tsscons/rank,
*    regress options, matrix coleq/spaces, estpost sdmean, nonparam relocation)
* ============================================================================

* P1-1: Glued in/if/[weight] post-option qualifiers & rejections
quietly regress y x [aw=w] in 5/30, vce(robust)
scalar _r2_ref_in_aw_n = e(N)
scalar _r2_ref_in_aw_b = _b[x]
scalar _r2_ref_in_aw_se = _se[x]
quietly regress y x, vce(robust), in 5/30[aw=w]
scalar r2_pq_in_aw_ok = (e(N) == _r2_ref_in_aw_n) & (abs(_b[x] - _r2_ref_in_aw_b) < 1e-10) & (abs(_se[x] - _r2_ref_in_aw_se) < 1e-10) & (`"`e(wtype)'"' == "aweight") & (`"`e(wexp)'"' == "= w")

quietly regress y x [fw=w] in 5/30, vce(robust)
scalar _r2_ref_in_fw_n = e(N)
scalar _r2_ref_in_fw_b = _b[x]
quietly regress y x, vce(robust), in 5/30[fw=w]
scalar r2_pq_in_fw_ok = (e(N) == _r2_ref_in_fw_n) & (abs(_b[x] - _r2_ref_in_fw_b) < 1e-10) & (`"`e(wtype)'"' == "fweight")

quietly regress y x [aw=w] in f/25, vce(robust)
scalar _r2_ref_fl1 = _b[x]
quietly regress y x, vce(robust), in f/25[aw=w]
local _fl1 = (abs(_b[x] - _r2_ref_fl1) < 1e-10) & (`"`e(wtype)'"' == "aweight")
quietly regress y x [aw=w] in 5/l, vce(robust)
scalar _r2_ref_fl2 = _b[x]
quietly regress y x, vce(robust), in 5/l[aw=w]
local _fl2 = (abs(_b[x] - _r2_ref_fl2) < 1e-10) & (`"`e(wtype)'"' == "aweight")
quietly regress y x [aw=w] in -15/l, vce(robust)
scalar _r2_ref_fl3 = _b[x]
quietly regress y x, vce(robust), in -15/l[aw=w]
local _fl3 = (abs(_b[x] - _r2_ref_fl3) < 1e-10) & (`"`e(wtype)'"' == "aweight")
scalar r2_pq_in_f_l_ok = (`_fl1' == 1) & (`_fl2' == 1) & (`_fl3' == 1)

quietly regress y x [aw=w] if g<3 in 5/30, vce(robust)
scalar _r2_ref_combo_n = e(N)
scalar _r2_ref_combo_b = _b[x]
quietly regress y x, vce(robust), in 5/30[aw=w] if g<3
local _c1 = (e(N) == _r2_ref_combo_n) & (abs(_b[x] - _r2_ref_combo_b) < 1e-10) & (`"`e(wtype)'"' == "aweight")
quietly regress y x, vce(robust), if g<3 in 5/30[aw=w]
local _c2 = (e(N) == _r2_ref_combo_n) & (abs(_b[x] - _r2_ref_combo_b) < 1e-10) & (`"`e(wtype)'"' == "aweight")
quietly regress y x, vce(robust), in 5/30[aw=w]if g<3
local _c3 = (e(N) == _r2_ref_combo_n) & (abs(_b[x] - _r2_ref_combo_b) < 1e-10) & (`"`e(wtype)'"' == "aweight")
quietly regress y x, vce(robust), [aw=w]in 5/30
local _c4 = (e(N) == _r2_ref_in_aw_n) & (abs(_b[x] - _r2_ref_in_aw_b) < 1e-10) & (`"`e(wtype)'"' == "aweight")
quietly regress y x [aw=w] if g<3, vce(robust)
scalar _r2_ref_if_aw_b = _b[x]
quietly regress y x, vce(robust), [aw=w]if g<3
local _c5 = (abs(_b[x] - _r2_ref_if_aw_b) < 1e-10) & (`"`e(wtype)'"' == "aweight")
quietly regress y x, vce(robust), [aw=w]if(g<3)
local _c6 = (abs(_b[x] - _r2_ref_if_aw_b) < 1e-10) & (`"`e(wtype)'"' == "aweight")
scalar r2_pq_in_aw_if_ok = (`_c1' == 1) & (`_c2' == 1) & (`_c3' == 1) & (`_c4' == 1) & (`_c5' == 1) & (`_c6' == 1)

quietly summarize y [aw=w] in 5/30, detail
scalar _r2_sum_m = r(mean)
scalar _r2_sum_sw = r(sum_w)
quietly summarize y, detail, in 5/30[aw=w]
scalar r2_pq_sum_in_aw_ok = (abs(r(mean) - _r2_sum_m) < 1e-10) & (abs(r(sum_w) - _r2_sum_sw) < 1e-10)

quietly regress y x in 5/30, vce(robust)
scalar _r2_ref_in_u = _b[x]
quietly regress y x, vce(robust), in 5/30[]
local _e1 = (abs(_b[x] - _r2_ref_in_u) < 1e-10) & (`"`e(wtype)'"' == "")
quietly regress y x, vce(robust), in 5/30[] [aw=w]
local _e2 = (abs(_b[x] - _r2_ref_in_aw_b) < 1e-10) & (`"`e(wtype)'"' == "aweight")
scalar r2_pq_in_empty_ok = (`_e1' == 1) & (`_e2' == 1)

quietly regress y x if y[1] > -999, vce(robust)
scalar _r2_sub1 = _b[x]
quietly regress y x, vce(robust), if y[1] > -999
local _s1 = (abs(_b[x] - _r2_sub1) < 1e-10) & (`"`e(wtype)'"' == "")
quietly regress y x [aw=w] if y[1] > -999, vce(robust)
scalar _r2_sub2 = _b[x]
quietly regress y x, vce(robust), if y[1] > -999 [aw=w]
local _s2 = (abs(_b[x] - _r2_sub2) < 1e-10) & (`"`e(wtype)'"' == "aweight")
scalar r2_pq_if_sub_ok = (`_s1' == 1) & (`_s2' == 1)

capture regress y x, vce(robust), if g<3[aw=w]
scalar r2_pq_if_glued_rc = _rc
capture regress y x, vce(robust), if (g<3)[aw=w]
scalar r2_pq_ifp_glued_rc = _rc
capture regress y x, vce(robust), if inlist(g,1,2)[aw=w]
scalar r2_pq_iffn_glued_rc = _rc
capture regress y x, vce(robust), if [aw=w] g<3
scalar r2_pq_if_wt_first_rc = _rc
capture regress y x, vce(robust), if g<3 [aw=w] & h>0
scalar r2_pq_if_mid_wt_rc = _rc
capture regress y x, vce(robust), in [aw=w] 5/30
scalar r2_pq_in_wt_first_rc = _rc

* P2-1: Intercept-only hascons non-OLS & zero-predictor/zero-col noconstant tsscons
quietly regress y one, hascons vce(robust)
scalar r2_hco_rob_ok = (e(df_m) == 0) & (e(F) == 0) & (e(rank) == 1)
quietly regress y one, hascons vce(cluster cl6)
scalar r2_hco_cl_ok = (e(df_m) == 0) & (e(F) == 0) & (e(rank) == 1)
quietly regress y one, hascons vce(hc2)
scalar r2_hco_hc2_ok = (e(df_m) == 0) & (e(F) == 0) & (e(rank) == 1)
quietly regress y one, hascons vce(hc3)
scalar r2_hco_hc3_ok = (e(df_m) == 0) & (e(F) == 0) & (e(rank) == 1)
quietly regress y c5, hascons vce(robust)
scalar r2_hcc5_rob_ok = (e(df_m) == 0) & (e(F) == 0) & (e(rank) == 1)
quietly regress y, noconstant tsscons vce(robust)
scalar r2_nct_rob_ok = (e(df_m) == 0) & missing(e(F)) & missing(e(rank))
quietly regress y, noconstant tsscons vce(cluster cl6)
scalar r2_nct_cl_ok = (e(df_m) == 0) & missing(e(F)) & missing(e(rank))
gen double zero = 0
quietly regress y zero, noconstant
local _z1 = (e(df_m) == 0) & (e(F) == 0) & (e(rank) == 0)
quietly regress y zero, noconstant tsscons vce(robust)
local _z2 = (e(df_m) == 0) & missing(e(F)) & (e(rank) == 0)
scalar r2_nc0_ols_ok = (`_z1' == 1) & (`_z2' == 1)

* P3-1: Case sensitivity, duplicates, [pw] option combos, replay constant noconstant
capture regress y x, HC2
local _rc1 = _rc
capture regress y x, HC3
local _rc2 = _rc
capture regress y x, Hascons
local _rc3 = _rc
capture regress y x, TSSCONS
local _rc4 = _rc
capture regress y x, Constant
local _rc5 = _rc
scalar r2_reg_case_ok = (`_rc1' == 198) & (`_rc2' == 198) & (`_rc3' == 198) & (`_rc4' == 198) & (`_rc5' == 198)

capture regress y x, hascons hascons
local _d1 = _rc
capture regress y x, tsscons tsscons
local _d2 = _rc
capture regress y x, hc2 hc2
local _d3 = _rc
capture regress y x, hc3 hc3
local _d4 = _rc
capture regress y x, hc hc2
local _d5 = _rc
scalar r2_reg_dup_ok = (`_d1' == 198) & (`_d2' == 198) & (`_d3' == 198) & (`_d4' == 198) & (`_d5' == 198)

capture regress y x [pw=w], hc2 vce(hc3)
local _pb1 = _rc
capture regress y x [pw=w], hc2 vce(ols)
local _pb2 = _rc
capture regress y x [pw=w], hc3 vce(ols)
local _pb3 = _rc
scalar r2_reg_pw_bad_ok = (`_pb1' == 198) & (`_pb2' == 198) & (`_pb3' == 198)

quietly regress y x [pw=w], hc3 vce(robust)
local _pg1 = (`"`e(vce)'"' == "hc3") & (`"`e(vcetype)'"' == "Robust HC3")
quietly regress y x [pw=w], hc2 vce(robust)
local _pg2 = (`"`e(vce)'"' == "hc2") & (`"`e(vcetype)'"' == "Robust HC2")
quietly regress y x [pw=w], hc3 vce(hc2)
local _pg3 = (`"`e(vce)'"' == "hc3") & (`"`e(vcetype)'"' == "Robust HC2")
quietly regress y x [pw=w], hc2
local _pg4 = (`"`e(vce)'"' == "robust") & (`"`e(vcetype)'"' == "Robust")
scalar r2_reg_pw_good_ok = (`_pg1' == 1) & (`_pg2' == 1) & (`_pg3' == 1) & (`_pg4' == 1)

quietly regress y x
capture regress, constant noconstant
scalar r2_reg_rep_cn_rc = _rc

* P3-2: Matrix trailing space before ":" & coleq _: / a:b
matrix _Msp = (1, 2, 3, 4)
matrix colnames _Msp = a b c d
matrix coleq _Msp = _ _ eq1 eq1
capture matrix _Msp1 = _Msp[1, "_ :"]
local _ms1 = _rc
capture matrix _Msp2 = _Msp[1, "eq1 :"]
local _ms2 = _rc
capture matrix _Msp3 = _Msp[1, " :"]
local _ms3 = (_rc == 0) & (colsof(_Msp3) == 2) & (el(_Msp3, 1, 1) == 1)
scalar r2_mat_sp_ok = (`_ms1' == 303) & (`_ms2' == 303) & (`_ms3' == 1)

matrix _Zeq = (1, 2)
matrix coleq _Zeq = _:
local _zeq1 : coleq _Zeq
matrix coleq _Zeq = a:b
local _zeq2 : coleq _Zeq
scalar r2_mat_coleq_ok = (`"`_zeq1'"' == "_ _") & (`"`_zeq2'"' == "a a")

* P3-4: estpost tabstat sdmean alias
quietly estpost tabstat y x, stat(sdmean)
scalar r2_ep_sdmean_ok = (`"`e(stats)'"' == "semean")

* R2 P3-2: centile, ksmirnov, signrank post-option relocation
quietly centile y in 5/30, centile(25 50)
scalar _r3_c1 = r(c_1)
scalar _r3_c2 = r(c_2)
quietly centile y, centile(25 50), in 5/30
local _n1 = (abs(r(c_1) - _r3_c1) < 1e-10) & (abs(r(c_2) - _r3_c2) < 1e-10)
quietly ksmirnov y in 5/30, by(yb)
scalar _r3_ks = r(D)
quietly ksmirnov y, by(yb), in 5/30
local _n2 = (abs(r(D) - _r3_ks) < 1e-10)
quietly signrank y = y0 in 5/30
scalar _r3_sr = r(z)
quietly signrank y = y0, , in 5/30
local _n3 = (abs(r(z) - _r3_sr) < 1e-10)
scalar r3_pq_nonparam_ok = (`_n1' == 1) & (`_n2' == 1) & (`_n3' == 1)

* @OBSERVE
"##;

    let case = DiffCase::new("wave2d_m10_matrix_estpost_regress_postqual", script)
        .require_addons(["estout"])
        .require_scalars([
            scalar_key::scalar("m_log_c"),
            scalar_key::scalar("m_log_u"),
            scalar_key::scalar("m_log_v1"),
            scalar_key::scalar("m_log_scal_rc"),
            scalar_key::scalar("m_prb_c"),
            scalar_key::scalar("m_prb_v1"),
            scalar_key::scalar("m_poi_u"),
            scalar_key::scalar("m_poi_v1"),
            scalar_key::scalar("m_olo_c_rc"),
            scalar_key::scalar("m_olo_u_rc"),
            scalar_key::scalar("m_s1_ok"),
            scalar_key::scalar("m_s1_bada_rc"),
            scalar_key::scalar("m_m1_ok"),
            scalar_key::scalar("m_n1_ok"),
            scalar_key::scalar("m_u1_ok"),
            scalar_key::scalar("m_p1_c_rc"),
            scalar_key::scalar("ep_all_ok"),
            scalar_key::scalar("ep_med_v"),
            scalar_key::scalar("ep_case_ok"),
            scalar_key::scalar("ep_by_n"),
            scalar_key::scalar("ep_trail_n"),
            scalar_key::scalar("ep_bad_c_rc"),
            scalar_key::scalar("ep_bad_s_rc"),
            scalar_key::scalar("ep_bad_m_rc"),
            scalar_key::scalar("ep_bad_se_rc"),
            scalar_key::scalar("ep_bad_iq_rc"),
            scalar_key::scalar("ep_bad_p_rc"),
            scalar_key::scalar("ep_bad_p2_rc"),
            scalar_key::scalar("hc_cn_ok"),
            scalar_key::scalar("hc_dfm"),
            scalar_key::scalar("hc_dfr"),
            scalar_key::scalar("hc_rank"),
            scalar_key::scalar("hc_r2"),
            scalar_key::scalar("hc_r2a"),
            scalar_key::scalar("hc_F"),
            scalar_key::scalar("hc_ll0"),
            scalar_key::scalar("hc_pred_ok"),
            scalar_key::scalar("hcr_dfm"),
            scalar_key::scalar("hcr_F"),
            scalar_key::scalar("hc2_F"),
            scalar_key::scalar("hc3_F"),
            scalar_key::scalar("hccl_dfm"),
            scalar_key::scalar("hccl_F"),
            scalar_key::scalar("hcclg_rank"),
            scalar_key::scalar("hcclg_fmiss"),
            scalar_key::scalar("hcaw_r2"),
            scalar_key::scalar("hcaw_F"),
            scalar_key::scalar("hcfw_F"),
            scalar_key::scalar("hcpw_F"),
            scalar_key::scalar("hcn_ok"),
            scalar_key::scalar("hc_ibn_ok"),
            scalar_key::scalar("hcy5_ok"),
            scalar_key::scalar("tc_dfm"),
            scalar_key::scalar("tc_r2"),
            scalar_key::scalar("tc_r2a"),
            scalar_key::scalar("tc_F"),
            scalar_key::scalar("tc_ll0_miss"),
            scalar_key::scalar("tcr_dfm"),
            scalar_key::scalar("tcr_F"),
            scalar_key::scalar("tchc3_F"),
            scalar_key::scalar("tccl_F"),
            scalar_key::scalar("tccoll_dfm"),
            scalar_key::scalar("tccoll_F"),
            scalar_key::scalar("tc1_ok"),
            scalar_key::scalar("tc1r_ok"),
            scalar_key::scalar("tcrss_ok"),
            scalar_key::scalar("tcrss_r_F"),
            scalar_key::scalar("shc_ok"),
            scalar_key::scalar("shc_F"),
            scalar_key::scalar("shc3_ok"),
            scalar_key::scalar("shc3_F"),
            scalar_key::scalar("shc23_ok"),
            scalar_key::scalar("shc3v2_ok"),
            scalar_key::scalar("shc3r_ok"),
            scalar_key::scalar("shc3c_ok"),
            scalar_key::scalar("shc3pw_ok"),
            scalar_key::scalar("shc3pw_F"),
            scalar_key::scalar("rc_hc2_dup"),
            scalar_key::scalar("rc_hc3_dup"),
            scalar_key::scalar("rc_hc2_vcecl"),
            scalar_key::scalar("rc_tss_abbrev"),
            scalar_key::scalar("c_over_nc"),
            scalar_key::scalar("c_over_nc2"),
            scalar_key::scalar("hc_over_nc"),
            scalar_key::scalar("h_abbrev_ok"),
            scalar_key::scalar("rep_const_rc"),
            scalar_key::scalar("rep_c_rc"),
            scalar_key::scalar("rep_noc_rc"),
            scalar_key::scalar("rep_hc_rc"),
            scalar_key::scalar("rep_tc_rc"),
            scalar_key::scalar("rep_hc2_rc"),
            scalar_key::scalar("rep_hc3_rc"),
            scalar_key::scalar("loop_hc_F_1"),
            scalar_key::scalar("loop_hc_F_2"),
            scalar_key::scalar("loop_hc3_F_1"),
            scalar_key::scalar("loop_hc3_F_2"),
            scalar_key::scalar("loop_tc_F_1"),
            scalar_key::scalar("loop_tc_F_2"),
            scalar_key::scalar("pq_log_trail"),
            scalar_key::scalar("pq_log_dbl"),
            scalar_key::scalar("pq_log_empty_if"),
            scalar_key::scalar("pq_log_if"),
            scalar_key::scalar("pq_log_in"),
            scalar_key::scalar("pq_log_pw"),
            scalar_key::scalar("pq_log_if_opt"),
            scalar_key::scalar("pq_log_if_then_pw"),
            scalar_key::scalar("pq_log_alt_opt"),
            scalar_key::scalar("pq_log_3c_opt"),
            scalar_key::scalar("pq_log_ifparen"),
            scalar_key::scalar("pq_log_if_alt_pw"),
            scalar_key::scalar("pq_prb_if"),
            scalar_key::scalar("pq_poi_if"),
            scalar_key::scalar("pq_olo_trail"),
            scalar_key::scalar("pq_areg_if"),
            scalar_key::scalar("pq_xtreg_if"),
            scalar_key::scalar("pq_ivreg_if"),
            scalar_key::scalar("pq_sum_if"),
            scalar_key::scalar("pq_tab_w"),
            scalar_key::scalar("pq_corr_if"),
            scalar_key::scalar("pq_xi_log"),
            scalar_key::scalar("pq_bad_opt2_rc"),
            scalar_key::scalar("pq_bad_3c_if_rc"),
            scalar_key::scalar("pq_dup_if_rc"),
            scalar_key::scalar("pq_dup_in_rc"),
            scalar_key::scalar("pq_dup_wt_rc"),
            scalar_key::scalar("pq_junk_rc"),
            scalar_key::scalar("pq_count_err"),
            scalar_key::scalar("pq_user_prog_ok"),
            scalar_key::scalar("r2_pq_in_aw_ok"),
            scalar_key::scalar("r2_pq_in_fw_ok"),
            scalar_key::scalar("r2_pq_in_f_l_ok"),
            scalar_key::scalar("r2_pq_in_aw_if_ok"),
            scalar_key::scalar("r2_pq_sum_in_aw_ok"),
            scalar_key::scalar("r2_pq_in_empty_ok"),
            scalar_key::scalar("r2_pq_if_sub_ok"),
            scalar_key::scalar("r2_pq_if_glued_rc"),
            scalar_key::scalar("r2_pq_ifp_glued_rc"),
            scalar_key::scalar("r2_pq_iffn_glued_rc"),
            scalar_key::scalar("r2_pq_if_wt_first_rc"),
            scalar_key::scalar("r2_pq_if_mid_wt_rc"),
            scalar_key::scalar("r2_pq_in_wt_first_rc"),
            scalar_key::scalar("r2_hco_rob_ok"),
            scalar_key::scalar("r2_hco_cl_ok"),
            scalar_key::scalar("r2_hco_hc2_ok"),
            scalar_key::scalar("r2_hco_hc3_ok"),
            scalar_key::scalar("r2_hcc5_rob_ok"),
            scalar_key::scalar("r2_nct_rob_ok"),
            scalar_key::scalar("r2_nct_cl_ok"),
            scalar_key::scalar("r2_nc0_ols_ok"),
            scalar_key::scalar("r2_reg_case_ok"),
            scalar_key::scalar("r2_reg_dup_ok"),
            scalar_key::scalar("r2_reg_pw_bad_ok"),
            scalar_key::scalar("r2_reg_pw_good_ok"),
            scalar_key::scalar("r2_reg_rep_cn_rc"),
            scalar_key::scalar("r2_mat_sp_ok"),
            scalar_key::scalar("r2_mat_coleq_ok"),
            scalar_key::scalar("r2_ep_sdmean_ok"),
            scalar_key::scalar("r3_pq_nonparam_ok"),
        ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m10_autoloaded_ado_receives_raw_args_on_first_call() {
    use rustata_kernel::session::StataSession;

    let tmp = tempfile::tempdir().expect("tempdir");
    for name in ["xtabond2", "craggit", "somersd", "pctile"] {
        let ado_path = tmp.path().join(format!("{name}.ado"));
        std::fs::write(
            &ado_path,
            format!("program define {name}\n    global R2_ADO_RAW `\"`0'\"'\nend\n"),
        )
        .expect("write synthetic ado");
    }

    let mut session = StataSession::new(tmp.path());
    let script = format!(
        "adopath ++ \"{}\"\n\
         xtabond2 y x, a, b\n\
         assert `\"$R2_ADO_RAW\"' == \"y x, a, b\"\n\
         xtabond2 y x, a, b\n\
         assert `\"$R2_ADO_RAW\"' == \"y x, a, b\"\n\
         craggit y x, a, if g<3\n\
         assert `\"$R2_ADO_RAW\"' == \"y x, a, if g<3\"\n\
         somersd y x, a, [aw=w]\n\
         assert `\"$R2_ADO_RAW\"' == \"y x, a, [aw=w]\"\n\
         pctile y x, a, if x > 1\n\
         assert `\"$R2_ADO_RAW\"' == \"y x, a, if x > 1\"\n",
        tmp.path().display()
    );
    session
        .run_script(&script)
        .expect("autoloaded disk .ado commands must receive raw `0' on first and subsequent calls");
}

#[test]
fn wave2d_m11_graphics_wrangle_parity() {
    let script = r#"
* ============================================================================
* 1. Weighted `lpoly` ([aw], [fw], [w]) & strict r(101) weight rejection
* ============================================================================
clear
set obs 20
gen double x = (_n - 1) / 2.0 + 0.1 * sin(_n)
gen double y = 2.0 + 1.5 * x - 0.1 * x^2 + 0.5 * cos(_n * 1.7)
gen double aw = 1.0 + mod(_n * 3, 5) * 0.7
gen double aw10 = aw * 10.0
gen int fw = 1 + mod(_n, 4)

* [aw] deg(0) + scale invariance
lpoly y x [aw=aw], deg(0) n(5) gen(gx0 gy0) se(gse0) nograph
scalar lp_aw0_n = r(N)
scalar lp_aw0_bw = r(bwidth)
scalar lp_aw0_pw = r(pwidth)
scalar lp_aw0_ng = r(ngrid)
scalar lp_aw0_y1 = gy0[1]
scalar lp_aw0_y3 = gy0[3]
scalar lp_aw0_se1 = gse0[1]
scalar lp_aw0_se3 = gse0[3]
scalar lp_aw0_se5_miss = missing(gse0[5])

lpoly y x [aw=aw10], deg(0) n(5) gen(gx0s gy0s) se(gse0s) nograph
scalar lp_aw_scale_ok = abs(r(bwidth) - lp_aw0_bw) < 1e-10 & abs(gy0s[3] - lp_aw0_y3) < 1e-10 & abs(gse0s[3] - lp_aw0_se3) < 1e-10

* [aw] deg(1) gaussian and deg(2) epan2
lpoly y x [aw=aw], deg(1) k(gaussian) n(4) gen(g1x g1y) se(g1se) nograph
scalar lp_aw1g_bw = r(bwidth)
scalar lp_aw1g_y2 = g1y[2]
scalar lp_aw1g_se2 = g1se[2]

lpoly y x [aw=aw], deg(2) k(epan2) n(4) gen(g2x g2y) se(g2se) nograph
scalar lp_aw2e_bw = r(bwidth)
scalar lp_aw2e_y2 = g2y[2]
scalar lp_aw2e_se2 = g2se[2]

* [fw] deg(1) matches expanded unweighted dataset to machine precision
lpoly y x [fw=fw], deg(1) k(epanechnikov) n(5) gen(fx fy) se(fse) nograph
scalar lp_fw1_n = r(N)
scalar lp_fw1_bw = r(bwidth)
scalar lp_fw1_pw = r(pwidth)
scalar lp_fw1_y2 = fy[2]
scalar lp_fw1_y4 = fy[4]
scalar lp_fw1_se2 = fse[2]
scalar lp_fw1_se4 = fse[4]

preserve
expand fw
lpoly y x, deg(1) k(epanechnikov) n(5) gen(ex ey) se(ese) nograph
scalar lp_fw_eq_exp_ok = (r(N) == lp_fw1_n) & abs(r(bwidth) - lp_fw1_bw) < 1e-10 & abs(ey[2] - lp_fw1_y2) < 1e-10 & abs(ese[2] - lp_fw1_se2) < 1e-10
restore

* Bare [w=fw] defaults to fweight; fixed bw/pw [aw=fw] vs [fw=fw]
lpoly y x [w=fw], deg(1) k(epanechnikov) n(5) nograph
scalar lp_bare_w_is_fw = (r(N) == lp_fw1_n) & abs(r(bwidth) - lp_fw1_bw) < 1e-10

lpoly y x [aw=fw], deg(1) bw(1.5) pw(2.0) n(4) gen(afx afy) se(afse) nograph
scalar lp_aw_fix_y2 = afy[2]
scalar lp_aw_fix_se2 = afse[2]
scalar lp_aw_fix_se4 = afse[4]

* Weight edge cases & error codes
capture lpoly y x [pw=aw], nograph
scalar lp_pw_rc = _rc
capture lpoly y x [iw=aw], nograph
scalar lp_iw_rc = _rc
capture lowess y x [aw=aw], nograph
scalar low_aw_rc = _rc
capture lowess y x [fw=fw], nograph
scalar low_fw_rc = _rc

preserve
replace aw = 0 in 1
lpoly y x [aw=aw], n(5) nograph
scalar lp_aw_zero_n = r(N)
replace aw = -1 in 1
capture lpoly y x [aw=aw], nograph
scalar lp_aw_neg_rc = _rc
capture lpoly y x [aw=aw] if _n > 1, nograph
scalar lp_aw_neg_excl_rc = _rc
replace x = . in 1
capture lpoly y x [aw=aw], nograph
scalar lp_aw_neg_missx_rc = _rc
restore

preserve
replace fw = 0 in 1
lpoly y x [fw=fw], n(5) nograph
scalar lp_fw_zero_n = r(N)
replace fw = -2 in 1
capture lpoly y x [fw=fw], nograph
scalar lp_fw_neg_rc = _rc
gen double nonint = 1.5
capture lpoly y x [fw=nonint], nograph
scalar lp_fw_nonint_rc = _rc
restore

* n() cap under fw stays at _N; 1-row fw=5 gives r(2001); 1-point window gives missing
lpoly y x [fw=fw], n(30) nograph
scalar lp_fw_ncap = r(ngrid)

preserve
keep in 1
replace fw = 5 in 1
capture lpoly y x [fw=fw], nograph
scalar lp_fw_1row_rc = _rc
restore

preserve
clear
set obs 2
gen double x = cond(_n == 1, 0, 10)
gen double y = cond(_n == 1, 5, 15)
gen int fw = cond(_n == 1, 3, 1)
lpoly y x [fw=fw], bw(1.0) deg(0) n(2) gen(ux uy) se(use) nograph
scalar lp_fw_1pt_win_miss = missing(uy[1]) & missing(use[1])
restore

* twoway lpoly / lpolyci / lowess weights
capture twoway lpoly y x [aw=aw], nodraw
scalar tw_lp_aw_rc = _rc
capture twoway lpolyci y x [fw=fw], nodraw
scalar tw_lpci_fw_rc = _rc
capture twoway lpoly y x [pw=aw], nodraw
scalar tw_lp_pw_rc = _rc
capture twoway lowess y x [aw=aw], nodraw
scalar tw_low_aw_rc = _rc

* ============================================================================
* 2. `gr_current`
* ============================================================================
* Reset Stata's internal current-graph state cleanly after the failed twoway calls above
twoway scatter y x, nodraw
graph drop _all
capture gr_current nm :
scalar grc_empty_rc = _rc
capture gr_current nm : , query
scalar grc_q_empty_rc = _rc
capture gr_current nm : , newgraph
scalar grc_ng_empty_ok = (_rc == 0) & ("`nm'" == "Graph")
capture gr_current nm : , newgraph query
scalar grc_ng_q_empty_rc = _rc
capture gr_current nm : g1, newgraph
scalar grc_ng_g1_ok = (_rc == 0) & ("`nm'" == "g1")

twoway scatter y x, nodraw name(g1, replace)
capture gr_current nm :
scalar grc_after_g1_ok = (_rc == 0) & ("`nm'" == "g1")
capture gr_current nm : g1, newgraph
scalar grc_ng_exists_rc = _rc
capture gr_current nm : g1, n
scalar grc_ng_abbrev_rc = _rc

twoway scatter y x, name(g2, replace)
capture gr_current nm : g1, q
scalar grc_q_g1_ok = (_rc == 0) & ("`nm'" == "g1")
capture gr_current nm2 :
scalar grc_q_noswitch_ok = (_rc == 0) & ("`nm2'" == "g2")

capture gr_current nm : g1
scalar grc_switch_g1_ok = (_rc == 0) & ("`nm'" == "g1")
capture gr_current nm2 :
scalar grc_after_switch_ok = (_rc == 0) & ("`nm2'" == "g1")

capture gr_current nm : g1, newgraph replace
scalar grc_ng_rep_ok = (_rc == 0) & ("`nm'" == "g1")
capture gr_current nm : g1
scalar grc_g1_dropped_rc = _rc

graph close g2
capture gr_current nm :
scalar grc_closed_rc = _rc
capture gr_current nm : , query
scalar grc_closed_q_rc = _rc
capture gr_current nm : g2, draw
scalar grc_draw_g2_ok = (_rc == 0) & ("`nm'" == "g2")

qui sum x
local rN_pre = r(N)
gr_current nm : g2
scalar grc_preserves_r = (r(N) == `rN_pre')

capture gr_current nm
scalar grc_nocolon_rc = _rc
capture gr_current nm : a b
scalar grc_2names_rc = _rc
capture gr_current nm : "g2"
scalar grc_quoted_rc = _rc
capture gr_current nm : g2, rep
scalar grc_rep_abbrev_rc = _rc
capture gr_current nm : g2, dr
scalar grc_dr_abbrev_rc = _rc
capture gr_current nm : g2, nodr
scalar grc_nodr_abbrev_rc = _rc
capture gr_current nm old : g2
scalar grc_2locals_rc = _rc

* Fallback to default `"Graph"` when current named graph is dropped while `"Graph"` exists
graph drop _all
twoway scatter y x, nodraw
twoway scatter y x, name(g2, replace)
graph drop g2
capture gr_current nm :
scalar grc_fb_graph_ok = (_rc == 0) & ("`nm'" == "Graph")
capture gr_current nm : , query
scalar grc_fb_graph_q_ok = (_rc == 0) & ("`nm'" == "Graph")

* ============================================================================
* 3. `plot`
* ============================================================================
clear
set obs 10
gen double x = _n
gen double y1 = _n * 2
gen double y2 = 20 - _n
gen double y3 = _n * _n
gen double y4 = _n + 1
gen str3 sv = "abc"
gen int grp = mod(_n, 2)

qui sum x
capture plot y1 x
scalar pl_1_rc = _rc
scalar pl_preserves_r = (r(N) == 10)
capture plot y1 y2 y3 x
scalar pl_3_rc = _rc
capture plot y1 y2 y3 y4 x
scalar pl_4_rc = _rc
capture plot x
scalar pl_1var_rc = _rc
capture plot
scalar pl_0var_rc = _rc
capture plot sv x
scalar pl_str_rc = _rc
capture plot y1 x [aw=x]
scalar pl_wt_rc = _rc
capture bysort grp: plot y1 x
scalar pl_by_rc = _rc
capture plot y1 x if x > 100
scalar pl_empty_rc = _rc
capture plot y1 x, c(30) l(13) hl(10) vl(30) e
scalar pl_bounds_lo_ok = (_rc == 0)
capture plot y1 x, c(133) l(83) hl(80) vl(133)
scalar pl_bounds_hi_ok = (_rc == 0)
capture plot y1 x, c(29)
scalar pl_col_lo_rc = _rc
capture plot y1 x, c(134)
scalar pl_col_hi_rc = _rc
capture plot y1 x, l(12)
scalar pl_lin_lo_rc = _rc
capture plot y1 x, l(84)
scalar pl_lin_hi_rc = _rc
capture plot y1 x, l(40) hl(38)
scalar pl_hl_hi_rc = _rc
capture plot y1 x, c(100) vl(101)
scalar pl_vl_hi_rc = _rc
capture plot y1 x, h(5)
scalar pl_h_abbrev_rc = _rc
capture plot y1 x, v(5)
scalar pl_v_abbrev_rc = _rc

* ============================================================================
* 4. `cross using`
* ============================================================================
clear
set obs 2
gen int u_id = _n
gen int shared = 100 + _n
gen str4 u_str = cond(_n == 1, "u1", "u2")
label var u_id "using id"
label var shared "using shared"
char _dta[uc] "uval"
char u_id[uc1] "u1val"
save cross_u.dta, replace

clear
set obs 0
gen int u_id = .
save cross_u_empty.dta, replace

* Basic 3 x 2 cross: outer = using, inner = master, master wins overlap
clear
set obs 3
gen int m_id = _n
gen int shared = _n
label var shared "master shared"
label data "master label"
char _dta[mc] "mval"
sort m_id
qui sum m_id
cross using cross_u
scalar cr_r_preserved = (r(N) == 3)
scalar cr_n = _N
scalar cr_order_ok = (m_id[1] == 1 & u_id[1] == 1 & m_id[3] == 3 & u_id[3] == 1 & m_id[4] == 1 & u_id[4] == 2 & m_id[6] == 3 & u_id[6] == 2)
scalar cr_overlap_master = (shared[1] == 1 & shared[4] == 1 & shared[6] == 3)
local sb : sortedby
local dl : data label
local vl_sh : variable label shared
local vl_uid : variable label u_id
local mc : char _dta[mc]
local uc : char _dta[uc]
local u1c : char u_id[uc1]
scalar cr_meta_ok = ("`sb'" == "") & ("`dl'" == "master label") & ("`vl_sh'" == "master shared") & ("`vl_uid'" == "using id") & ("`mc'" == "mval") & ("`uc'" == "uval") & ("`u1c'" == "u1val")

* Empty master (N=0) x non-empty using (N=2): N=2, compatible overlap filled from using
clear
set obs 0
gen int m_id = .
gen int shared = .
cross using cross_u.dta
scalar cr_em_ok = (_N == 2) & missing(m_id[1]) & (shared[1] == 101) & (shared[2] == 102) & (u_id[2] == 2)

* Empty master with type-mismatched overlap stays missing without error
clear
set obs 0
gen str4 shared = ""
cross using cross_u.dta
scalar cr_em_diff_ok = (_N == 2) & (shared[1] == "") & (u_id[1] == 1)

* Non-empty master with type-mismatched overlap: master wins unconditionally
clear
set obs 2
gen str4 shared = cond(_n == 1, "a", "b")
cross using cross_u.dta
scalar cr_nm_diff_ok = (_N == 4) & (shared[1] == "a") & (shared[2] == "b") & (u_id[3] == 2)

* Empty using returns r(111) and leaves master untouched
clear
set obs 3
gen int m_id = _n
capture cross using cross_u_empty.dta
local cr_eu_rc = _rc
capture confirm variable u_id
scalar cr_eu_ok = (`cr_eu_rc' == 111) & (_N == 3) & (_rc != 0)

* Cross error codes
capture cross
scalar cr_bare_rc = _rc
capture cross cross_u.dta
scalar cr_nousing_rc = _rc
capture cross using
scalar cr_emptyusing_rc = _rc
capture cross m_id using cross_u.dta
scalar cr_varlist_rc = _rc
capture cross using cross_u.dta, clear
scalar cr_opt_rc = _rc
capture cross using cross_u.dta if m_id == 1
scalar cr_if_rc = _rc
capture cross using cross_u.dta in 1
scalar cr_in_rc = _rc
capture cross using does_not_exist_m11.dta
scalar cr_missing_rc = _rc

* ============================================================================
* 5. Stepwise & legacy `reshape`
* ============================================================================
* 5a. Legacy v.1: groups / vars / cons, range 80-82, drops unlisted extra var, preserves v.1
clear
set obs 3
gen int id = _n
gen int extra = 99
gen double inc80 = _n * 10
gen double inc81 = _n * 10 + 1
gen double inc82 = _n * 10 + 2
gen double ue80 = _n
gen double ue81 = _n + 5
gen double ue82 = _n + 10
reshape groups t 80-82
reshape vars inc ue
reshape cons id
local v0 : char _dta[ReS_ver]
local jv0 : char _dta[ReS_jv]
reshape query
reshape long
local v1 : char _dta[ReS_ver]
capture confirm variable extra
scalar rs_v1_long_ok = ("`v0'" == "v.1") & ("`jv0'" == "80 81 82") & ("`v1'" == "v.1") & (_N == 9) & (_rc != 0) & (inc[1] == 10) & (t[2] == 81) & (ue[3] == 11)
reshape wide
local v2 : char _dta[ReS_ver]
scalar rs_v1_wide_ok = ("`v2'" == "v.1") & (_N == 3) & (inc82[3] == 32) & (ue81[2] == 7)

* 5b. Legacy string groups & negative/descending range errors
clear
set obs 2
gen int id = _n
gen double xa = _n
gen double xb = _n * 10
reshape gr s a b
local st_gr : char _dta[ReS_str]
reshape va x
reshape co id
reshape long
scalar rs_v1_str_ok = ("`st_gr'" == "1") & (_N == 4) & (s[1] == "a") & (x[2] == 10)

capture reshape groups t 3-1
scalar rs_gr_desc_rc = _rc
capture reshape groups t -2 -1
scalar rs_gr_neg_rc = _rc
capture reshape groups t
scalar rs_gr_noval_rc = _rc
capture reshape cons id*
scalar rs_cons_wc_rc = _rc
capture reshape cons nope
scalar rs_cons_bad_rc = _rc

* 5c. Modern stepwise i / j / xij / xi / atwl / clear / query / error & bare roundtrip
clear
set obs 2
gen int id1 = _n
gen int fixedv = _n + 100
gen double a1b = _n
gen double a2b = _n * 10
reshape i id*
local ri : char _dta[ReS_i]
reshape j yr 1-2
reshape xij a@b, atwl(_)
local atw : char _dta[ReS_atwl]
reshape xi fixedv
reshape error
reshape long
scalar rs_v2_step_ok = ("`ri'" == "id1") & ("`atw'" == "_") & (_N == 4) & (a_b[2] == 10) & (fixedv[4] == 102)
reshape wide
scalar rs_v2_wide_ok = (_N == 2) & (a2b[2] == 20) & (fixedv[2] == 102)
reshape clear
capture reshape long
scalar rs_after_clear_rc = _rc

* 5d. Bare roundtrip after one-step reshape + bare with options rejected + subcommand abbrevs
clear
set obs 2
gen int id = _n
gen double x1 = _n
gen double x2 = _n * 10
reshape long x, i(id) j(t)
reshape wide
scalar rs_rt_wide_ok = (_N == 2) & (x2[2] == 20)
reshape long
scalar rs_rt_long_ok = (_N == 4) & (x[4] == 20)
capture reshape wide, string
scalar rs_bare_opt_rc = _rc
capture reshape q
scalar rs_q_rc = _rc
capture reshape cl
scalar rs_cl_rc = _rc
capture reshape er
scalar rs_er_rc = _rc
capture reshape i
scalar rs_i_empty_rc = _rc
capture reshape j
scalar rs_j_empty_rc = _rc
capture reshape xij
scalar rs_xij_empty_rc = _rc
capture reshape xi
scalar rs_xi_empty_rc = _rc

* ============================================================================
* 6. R2 parity checks (reshape xi/atwl/err/j-range/favor, plot abbrev/unabcmd/FV,
*    gr_current query+newgraph+replace/draw-nodraw/copy, weight abbrev/subscripts,
*    twoway lpoly 0-obs/by-panel, cross var-chars/unspaced-if)
* ============================================================================
* 6a. P1-1: reshape xi persists _dta[Res_Xi], drops unlisted, fails r(111) if missing, cleared on 1-line/clear
clear
set obs 4
gen int id = ceil(_n / 2)
gen int t = mod(_n - 1, 2) + 1
gen int keep_me = id * 10
gen int keep2 = id * 20
gen int drop_me = _n * 99
gen double x = _n
reshape i id
reshape j t
reshape xij x
reshape xi keep*
local r2_xi_c1 : char _dta[Res_Xi]
preserve
capture reshape wide
local r2_xi_wrc = _rc
quietly ds
local r2_xi_wvars "`r(varlist)'"
local r2_xi_c2 : char _dta[Res_Xi]
gen int extra_w = 5
capture reshape long
local r2_xi_lrc = _rc
quietly ds
local r2_xi_lvars "`r(varlist)'"
local r2_xi_c3 : char _dta[Res_Xi]
scalar r2_xi_roundtrip_ok = ("`r2_xi_c1'" == "keep_me keep2") & (`r2_xi_wrc' == 0) & ("`r2_xi_wvars'" == "id x1 x2 keep_me keep2") & ("`r2_xi_c2'" == "keep_me keep2") & (`r2_xi_lrc' == 0) & ("`r2_xi_lvars'" == "id t x keep_me keep2") & ("`r2_xi_c3'" == "keep_me keep2")
restore
preserve
replace keep_me = _n
capture reshape wide
scalar r2_xi_listed_varies_rc = _rc
restore
preserve
drop keep2
capture reshape wide
scalar r2_xi_wide_miss_rc = _rc
restore
preserve
replace drop_me = id * 3
reshape wide x, i(id) j(t)
local r2_xi_1l : char _dta[Res_Xi]
capture confirm variable drop_me
scalar r2_xi_oneline_clears_ok = ("`r2_xi_1l'" == "") & (_rc == 0)
restore
clear
set obs 2
gen int id = _n
gen double x1 = _n
gen double x2 = _n + 1
gen int k1 = _n * 10
gen int k2 = _n * 20
reshape i id
reshape j t 1 2
reshape xij x
reshape xi k1 k2
drop k2
capture reshape long
scalar r2_xi_long_miss_rc = _rc

* 6b. P1-2: reshape xij without explicit @ respects atwl()
clear
set obs 2
gen int id = _n
gen double inc1 = _n
gen double inc2 = _n * 10
gen double a1b = _n + 1
gen double a2b = _n + 2
reshape i id
reshape j t 1 2
reshape xij inc a@b, atwl(_)
local r2_xij_raw : char _dta[ReS_Xij]
reshape long
quietly ds
local r2_atwl_lvars "`r(varlist)'"
reshape wide
quietly ds
local r2_atwl_wvars "`r(varlist)'"
reshape long
reshape clear
reshape i id
reshape j t
reshape xij inc a@b, atwl(_)
capture reshape wide
local r2_atwl_l2w_rc = _rc
quietly ds
local r2_atwl_l2w_vars "`r(varlist)'"
scalar r2_atwl_noat_ok = ("`r2_xij_raw'" == "inc a@b") & ("`r2_atwl_lvars'" == "id t inc_ a_b") & ("`r2_atwl_wvars'" == "id inc1 a1b inc2 a2b") & (`r2_atwl_l2w_rc' == 0) & ("`r2_atwl_l2w_vars'" == "id inc1 a1b inc2 a2b")

* 6c. P1-3 & P3-1: plot abbrevs pl/plo/plot, unabcmd, FV/TS rc, by: lpoly/lowess rc
clear
set obs 6
gen int id = 1
gen int t = _n
tsset id t
gen double x = _n
gen double y = _n * 2
gen byte grp = mod(_n, 2)
capture pl y x
scalar r2_pl_rc = _rc
capture plo y x
scalar r2_plo_rc = _rc
sort grp x
capture by grp: pl y x
scalar r2_by_pl_rc = _rc
capture unabcmd pl
local r2_u1_rc = _rc
local r2_u1_cmd "`r(cmd)'"
capture unabcmd plo
local r2_u2_rc = _rc
local r2_u2_cmd "`r(cmd)'"
capture unabcmd gr_current
local r2_u3_rc = _rc
local r2_u3_cmd "`r(cmd)'"
scalar r2_unab_ok = (`r2_u1_rc' == 0) & ("`r2_u1_cmd'" == "plot") & (`r2_u2_rc' == 0) & ("`r2_u2_cmd'" == "plot") & (`r2_u3_rc' == 0) & ("`r2_u3_cmd'" == "gr_current")
capture plot i.grp x
scalar r2_plot_fv_rc = _rc
sort id t
capture plot L.y x
scalar r2_plot_ts_rc = _rc
sort grp x
capture by grp: lpoly y x, nograph
scalar r2_by_lpoly_rc = _rc
capture by grp: lowess y x, nograph
scalar r2_by_lowess_rc = _rc

* 6d. P1-4 & P2-2: gr_current query+newgraph+replace read-only, draw nodraw, graph copy updates current
graph drop _all
clear
set obs 5
gen double x = _n
gen double y = _n * 2
twoway scatter y x, name(r2ga, replace) nodraw
twoway scatter y x, name(r2gb, replace) nodraw
capture gr_current r2m1 : r2ga, newgraph query
local r2_nq_rc = _rc
capture gr_current r2m2 : r2ga, newgraph query replace
local r2_nqr_rc = _rc
capture gr_current r2m3 : r2gmiss, newgraph query replace
local r2_nqrm_rc = _rc
capture gr_current r2cur :
local r2_cur_rc = _rc
capture gr_current r2chk : r2ga, query
local r2_ga_alive = _rc
scalar r2_grc_query_ok = (`r2_nq_rc' == 0) & ("`r2m1'" == "r2ga") & (`r2_nqr_rc' == 0) & ("`r2m2'" == "r2ga") & (`r2_nqrm_rc' == 111) & (`r2_cur_rc' == 0) & ("`r2cur'" == "r2gb") & (`r2_ga_alive' == 0)
capture gr_current r2dn : r2ga, draw nodraw
scalar r2_grc_dn_rc = _rc
graph copy r2ga r2gc
capture gr_current r2cp :
scalar r2_grc_copy_ok = (_rc == 0) & ("`r2cp'" == "r2gc")

* 6e. P1-5: weight abbreviations, empty [], subscripts in if, malformed/dup weights
clear
set obs 10
gen double x = _n
gen double y = _n * 2 + mod(_n, 3)
gen double aw = _n
capture lpoly y x [awei=aw], n(3) nograph
local r2_w1 = _rc
capture lpoly y x [fwei=aw], n(3) nograph
local r2_w2 = _rc
capture lpoly y x [wei=aw], n(3) nograph
local r2_w3 = _rc
capture twoway lpoly y x [awei=aw], n(3) nodraw
local r2_w4 = _rc
capture lpoly y x [], n(3) nograph
local r2_w5 = _rc
capture lpoly y x if x[_n-1] > 0, n(3) nograph
local r2_w6 = _rc
capture lpoly y x if x[1]==1 [awei=aw], n(3) nograph
local r2_w7 = _rc
capture lpoly y x[aw=aw], n(3) nograph
local r2_w8 = _rc
capture lpoly y x [aw=aw[_n]], n(3) nograph
local r2_w9 = _rc
capture lowess y x [], nograph
local r2_w10 = _rc
capture lowess y x if x[_n-1] > 0, nograph
local r2_w11 = _rc
capture plot y x []
local r2_w12 = _rc
capture plot y x if x[_n-1] > 0
local r2_w13 = _rc
scalar r2_w_valid_ok = (`r2_w1'==0) & (`r2_w2'==0) & (`r2_w3'==0) & (`r2_w4'==0) & (`r2_w5'==0) & (`r2_w6'==0) & (`r2_w7'==0) & (`r2_w8'==0) & (`r2_w9'==0) & (`r2_w10'==0) & (`r2_w11'==0) & (`r2_w12'==0) & (`r2_w13'==0)
capture lpoly y x [pwei=aw], n(3) nograph
scalar r2_w_lp_pwei_rc = _rc
capture lpoly y x [iwei=aw], n(3) nograph
scalar r2_w_lp_iwei_rc = _rc
capture lpoly y x [a=aw], n(3) nograph
scalar r2_w_lp_a_rc = _rc
capture lpoly y x [AW=aw], n(3) nograph
scalar r2_w_lp_uc_rc = _rc
capture lpoly y x [bogus=aw], n(3) nograph
scalar r2_w_lp_bogus_rc = _rc
capture lpoly y x [aw=aw] [fw=aw], n(3) nograph
scalar r2_w_lp_dup_rc = _rc
capture lowess y x [awei=aw], nograph
scalar r2_w_low_awei_rc = _rc
capture lowess y x [bogus=aw], nograph
scalar r2_w_low_bogus_rc = _rc
capture plot y x [awei=aw]
scalar r2_w_pl_awei_rc = _rc
capture plot y x [bogus=aw]
scalar r2_w_pl_bogus_rc = _rc

* 6f. P2-1: twoway lpoly/lpolyci 0-obs r(2000), 1-obs r(2001), by() 1-obs panel ok, all-1-obs r(198)
gen double aw0 = 0
gen byte grp1 = (_n > 1)
gen byte grp_all1 = _n
capture twoway lpoly y x [aw=aw] if x > 999, nodraw
scalar r2_twlp_0obs_rc = _rc
capture twoway lpoly y x [aw=aw0], nodraw
scalar r2_twlp_0wt_rc = _rc
capture twoway (scatter y x) (lpoly y x [aw=aw0]), nodraw
scalar r2_twlp_ov0_rc = _rc
capture twoway lpolyci y x [aw=aw0], nodraw
scalar r2_twlpci_0wt_rc = _rc
capture twoway lpoly y x [aw=aw] if _n == 1, nodraw
scalar r2_twlp_1obs_rc = _rc
capture twoway lpoly y x [aw=aw], by(grp1) nodraw
scalar r2_twlp_by1_rc = _rc
capture twoway lpolyci y x [aw=aw], by(grp1) nodraw
scalar r2_twlpci_by1_rc = _rc
capture twoway lpoly y x [aw=aw], by(grp_all1) nodraw
scalar r2_twlp_all1_rc = _rc

* 6g. P2-3 & P3-2: reshape err/erro, 1-line j(t 80-82), negative j, reshape favor
clear
set obs 2
gen int id = _n
gen double x80 = _n
gen double x81 = _n + 1
gen double x82 = _n + 2
reshape i id
reshape j t 80-82
reshape xij x
capture reshape err
scalar r2_rs_err_rc = _rc
capture reshape erro
scalar r2_rs_erro_rc = _rc
preserve
reshape long x, i(id) j(t 80-82)
local r2_j1_ty : type t
scalar r2_rs_1l_jnum_ok = (_N == 6) & ("`r2_j1_ty'" == "byte")
restore
preserve
reshape long x, i(id) j(t 80-82) string
local r2_j2_ty : type t
scalar r2_rs_1l_jstr_ok = (_N == 6) & ("`r2_j2_ty'" == "str2")
restore
capture reshape long x, i(id) j(t -2 -1)
scalar r2_rs_1l_jneg_rc = _rc
capture reshape j t -2 -1
scalar r2_rs_j_neg_rc = _rc
capture reshape j t -2 -1, string
scalar r2_rs_j_negs_rc = _rc
capture reshape groups t -2 -1, string
scalar r2_rs_gr_negs_rc = _rc
capture reshape favor
local r2_fv1 = _rc
capture reshape favor memory
local r2_fv2 = _rc
capture reshape favor speed
local r2_fv3 = _rc
scalar r2_rs_favor_ok = (`r2_fv1' == 0) & (`r2_fv2' == 0) & (`r2_fv3' == 0)
capture reshape favor bogus
scalar r2_rs_favor_bad_rc = _rc
capture reshape favor memory speed
scalar r2_rs_favor_2_rc = _rc

* 6h. P2-4: cross using overlapping var chars + unspaced if(...)/if!
clear
set obs 2
gen double u_dbl = _n * 10
char u_dbl[vc_both] "u"
char u_dbl[vc_uonly] "u_only"
save cross_u.dta, replace
clear
set obs 2
gen double u_dbl = _n
char u_dbl[vc_both] "m"
char u_dbl[vc_monly] "m_only"
cross using cross_u.dta
local r2_cb : char u_dbl[vc_both]
local r2_cm : char u_dbl[vc_monly]
local r2_cu : char u_dbl[vc_uonly]
scalar r2_cr_vchar_ok = ("`r2_cb'" == "m") & ("`r2_cm'" == "m_only") & ("`r2_cu'" == "u_only")
capture cross using cross_u.dta if(u_dbl==1)
scalar r2_cr_ifp_rc = _rc
capture cross using cross_u.dta if!missing(u_dbl)
scalar r2_cr_ifb_rc = _rc

* ============================================================================
* 7. R3 parity checks (Carbon R2 P1-1, P2-1..P2-3, P3-1..P3-3)
* ============================================================================
* 7a. P1-1 & P2-1: `~=` in subscripts, `[...]` grouping in `if`, glued `x[]`/`x[bogus]`, `twoway lowess`/`scatteri`
clear
set obs 12
gen double x = _n
gen double y = _n * 2 + 1
gen double wv = _n
gen byte grp = mod(_n, 2)
capture lpoly y x if x[grp~=0] > 0, n(3) nograph
local r3_t1 = _rc
capture twoway scatter y x if x[grp~=0] > 0, nodraw
local r3_t2 = _rc
capture histogram x if x[grp~=0] > 0, nodraw
local r3_t3 = _rc
capture kdensity x if x[grp~=0] > 0, nograph
local r3_t4 = _rc
capture graph bar y if x[grp~=0] > 0, nodraw
local r3_t5 = _rc
capture plot y x if x[grp~=0] > 0
local r3_t6 = _rc
capture lowess y x if x[grp~=0] > 0, nograph
local r3_t7 = _rc
scalar r3_w_tilde_sub_ok = (`r3_t1'==0) & (`r3_t2'==0) & (`r3_t3'==0) & (`r3_t4'==0) & (`r3_t5'==0) & (`r3_t6'==0) & (`r3_t7'==0)

capture lpoly y x if [x > 3], n(3) nograph
local r3_g1 = _rc
capture lpoly y x if ![x <= 3], n(3) nograph
local r3_g2 = _rc
capture lpoly y x if [x > 3] [aw=wv], n(3) nograph
local r3_g3 = _rc
capture lpoly y x [aw=wv] if [x > 3], n(3) nograph
local r3_g4 = _rc
capture twoway scatter y x if [x > 3], nodraw
local r3_g5 = _rc
capture plot y x if [x > 3]
local r3_g6 = _rc
scalar r3_w_if_group_ok = (`r3_g1'==0) & (`r3_g2'==0) & (`r3_g3'==0) & (`r3_g4'==0) & (`r3_g5'==0) & (`r3_g6'==0)

capture lpoly y x[], n(3) nograph
local r3_e1 = _rc
capture plot y x[]
local r3_e2 = _rc
capture lowess y x[], nograph
local r3_e3 = _rc
capture twoway scatter y x[], nodraw
local r3_e4 = _rc
capture lpoly y x[bogus], n(3) nograph
local r3_e5 = _rc
capture plot y x[bogus]
local r3_e6 = _rc
capture plot y x[1]
local r3_e7 = _rc
scalar r3_w_glued_ok = (`r3_e1'==0) & (`r3_e2'==0) & (`r3_e3'==0) & (`r3_e4'==0) & (`r3_e5'==198) & (`r3_e6'==101) & (`r3_e7'==101)

capture twoway lowess y x [bogus=wv], nodraw
local r3_tl1 = _rc
capture twoway lowess y x [AW=wv], nodraw
local r3_tl2 = _rc
capture twoway lowess y x [aw=], nodraw
local r3_tl3 = _rc
capture twoway lowess y x [aw=wv] [fw=wv], nodraw
local r3_tl4 = _rc
capture twoway lowess y x [awei=wv], nodraw
local r3_tl5 = _rc
capture twoway scatteri 1 2 3 4 [aw=wv], nodraw
local r3_tl6 = _rc
capture twoway pci 1 2 3 4 [aw=wv], nodraw
local r3_tl7 = _rc
capture twoway scatteri 1 2 3 4 [], nodraw
local r3_tl8 = _rc
scalar r3_tw_w_ok = (`r3_tl1'==198) & (`r3_tl2'==198) & (`r3_tl3'==198) & (`r3_tl4'==198) & (`r3_tl5'==101) & (`r3_tl6'==198) & (`r3_tl7'==198) & (`r3_tl8'==0)

* 7b. P2-2: reshape xi overlaps (i / wide stub / xij / j) & v.1/v.2 mixing guard
clear
set obs 2
gen int id = _n
gen double x1 = _n * 10
gen double x2 = _n * 20
gen int k1 = _n * 5
reshape i id
reshape j t 1 2
reshape xij x
reshape xi id k1
capture reshape long
local r3_xi_i_l = _rc
reshape xi x1 k1
reshape long
quietly ds
local r3_xi_x1_vars "`r(varlist)'"
capture reshape groups t 1 2
local r3_mix_v2_v1 = _rc
clear
set obs 4
gen int id = ceil(_n / 2)
gen int t = mod(_n - 1, 2) + 1
gen double x_const = id * 5
gen double x_vary = _n
gen int k1 = id * 10
reshape i id
reshape j t
reshape xij x_const
reshape xi id k1
capture reshape wide
local r3_xi_i_w = _rc
reshape xi x_const k1
preserve
reshape wide
quietly ds
local r3_xi_xc_vars "`r(varlist)'"
restore
reshape xij x_vary
reshape xi x_vary k1
capture reshape wide
local r3_xi_xv_rc = _rc
reshape xi t k1
capture reshape wide
local r3_xi_t_rc = _rc
reshape clear
clear
set obs 2
gen int id = _n
gen double x1 = _n
gen double x2 = _n * 2
reshape groups t 1 2
capture reshape i id
local r3_mix_v1_v2 = _rc
capture reshape long x, i(id) j(t)
local r3_mix_1line = _rc
scalar r3_xi_mix_ok = (`r3_xi_i_l'==110) & ("`r3_xi_x1_vars'"=="id t x x1 k1") & (`r3_mix_v2_v1'==198) & (`r3_xi_i_w'==110) & ("`r3_xi_xc_vars'"=="id x_const1 x_const2 x_const k1") & (`r3_xi_xv_rc'==9) & (`r3_xi_t_rc'==9) & (`r3_mix_v1_v2'==198) & (`r3_mix_1line'==0)

* 7c. P2-3: reshape j `-` range-operator tokenization
clear
set obs 2
gen int id = _n
gen double z1 = _n
capture reshape j yr a-b, string
local r3_j1 = _rc
capture reshape j yr "a-b", string
local r3_j2 = _rc
capture reshape j yr 1-
local r3_j3 = _rc
capture reshape j yr -2
local r3_j4 = _rc
local r3_jv4 : char _dta[ReS_jv]
capture reshape j yr -1 1
local r3_j5 = _rc
local r3_jv5 : char _dta[ReS_jv]
capture reshape j yr -1 -2
local r3_j6 = _rc
local r3_jv6 : char _dta[ReS_jv]
capture reshape j yr 80 - 82
local r3_j7 = _rc
local r3_jv7 : char _dta[ReS_jv]
scalar r3_j_dash_ok = (`r3_j1'==7) & (`r3_j2'==7) & (`r3_j3'==7) & (`r3_j4'==0) & ("`r3_jv4'"=="- 2") & (`r3_j5'==0) & ("`r3_jv5'"=="- 1 1") & (`r3_j6'==0) & ("`r3_jv6'"=="- 1 2") & (`r3_j7'==0) & ("`r3_jv7'"=="80 81 82")

* 7d. P3-1..P3-3: graph copy self-copy, cross in1/2 & glued [, plot 1.g / 0b.g / c.y#c.x
graph drop _all
clear
set obs 5
gen double x = _n
gen double y = _n * 2
gen byte grp = mod(_n, 2)
twoway scatter y x, name(r3ga, replace) nodraw
twoway scatter y x, name(r3gb, replace) nodraw
capture graph copy r3ga r3ga
local r3_cs_rc = _rc
capture gr_current r3cs_cur :
scalar r3_copy_self_ok = (`r3_cs_rc' == 0) & ("`r3cs_cur'" == "r3gb")
capture cross using cross_u.dta in1/2
local r3_cr1 = _rc
capture cross using cross_u.dta[aw=x]
local r3_cr2 = _rc
scalar r3_cross_p3_ok = (`r3_cr1' == 198) & (`r3_cr2' == 101)
capture plot 1.grp x
local r3_pl1 = _rc
capture plot 0b.grp x
local r3_pl2 = _rc
capture plot c.y#c.x x
local r3_pl3 = _rc
scalar r3_plot_p3_ok = (`r3_pl1' == 198) & (`r3_pl2' == 198) & (`r3_pl3' == 198)

* ============================================================================
* 8. R4 parity checks (Carbon R3 P1-1, P2-1, P2-2, P3-1)
* ============================================================================
* 8a. P1-1: glued `[...]` inside `if` never parsed as weight; `if~` is a variable wildcard
clear
set obs 12
gen double x = _n
gen double y = _n * 2 + 1 + mod(_n, 3)
gen double if_x = _n + 0.5
gen double wv = _n
gen byte grp = mod(_n, 2)
gen byte w = 1
gen byte aw = 2
capture lpoly y x if x[] > 0, n(3) nograph
local r4_g1 = (_rc != 0)
capture twoway scatter y x if x[] > 0, nodraw
local r4_g2 = (_rc != 0)
capture plot y x if x[] > 0
local r4_g3 = (_rc != 0)
capture lpoly y x if x[w=1] > 0, n(3) nograph
local r4_g4 = (_rc != 0)
capture lpoly y x if x[aw=2] > 0, n(3) nograph
local r4_g5 = (_rc != 0)
capture lpoly y x if grp[aw=wv], n(3) nograph
local r4_g6 = (_rc != 0)
capture lpoly y x if(x>3)[aw=wv], n(3) nograph
local r4_g7 = (_rc != 0)
capture lpoly y x if[x>3][aw=wv], n(3) nograph
local r4_g8 = (_rc != 0)
capture lpoly y x if x[1][aw=wv], n(3) nograph
local r4_g9 = (_rc != 0)
capture lpoly y x if x[1]>0[aw=wv], n(3) nograph
local r4_g10 = (_rc != 0)
capture lpoly y if* if [x > 3] [aw=wv], n(3) nograph
local r4_ifs = (_rc == 0)
drop if_x
capture lpoly y if~ if [x > 3] [aw=wv], n(3) nograph
local r4_ift = (_rc == 111)
scalar r4_if_glued_ok = `r4_g1' & `r4_g2' & `r4_g3' & `r4_g4' & `r4_g5' & `r4_g6' & `r4_g7' & `r4_g8' & `r4_g9' & `r4_g10' & `r4_ifs' & `r4_ift'

* 8b. P2-1: twoway scatteri / pci GraphTail weights, [iw=...], and trailing non-weight brackets
capture twoway scatteri 1 2 3 4, mcolor(red) , [aw=wv] nodraw
local r4_s1 = _rc
capture twoway (pci 1 2 3 4, lcolor(red) , [aw=wv]), nodraw
local r4_s2 = _rc
capture twoway scatteri 1 2 3 4 [iw=wv], nodraw
local r4_s3 = _rc
capture twoway scatteri 1 2 3 4 [bogus], nodraw
local r4_s4 = _rc
capture twoway scatteri 1 2 3 4 [1], nodraw
local r4_s5 = _rc
capture twoway scatteri 1 2 3 4 [AW=wv], nodraw
local r4_s6 = _rc
capture twoway scatteri 1 2 3 4 [bogus=wv], nodraw
local r4_s7 = _rc
scalar r4_imm_w_ok = (`r4_s1'==198) & (`r4_s2'==198) & (`r4_s3'==101) & (`r4_s4'==0) & (`r4_s5'==0) & (`r4_s6'==0) & (`r4_s7'==0)

* 8c. P2-2: reshape equal-bound lo==hi, leading-zero lhs, reshape error v.1 guard
clear
set obs 2
gen int id = _n
gen double z1 = _n
capture reshape j yr 5-5
local r4_r1 = _rc
capture reshape j yr 0-0
local r4_r2 = _rc
capture reshape j yr 01-03, string
local r4_r3 = _rc
local r4_jv3 : char _dta[ReS_jv]
reshape clear
reshape groups yr 1 2
capture reshape error
local r4_r4 = _rc
scalar r4_rs_p2_ok = (`r4_r1'==198) & (`r4_r2'==198) & (`r4_r3'==0) & ("`r4_jv3'"=="01 2 3") & (`r4_r4'==198)

* 8d. P3-1: plot prefix classification & cross unspaced if[...]
clear
set obs 5
gen double x = _n
gen double y = _n * 2
gen byte grp = mod(_n, 2)
capture plot c.y#i.grp x
local r4_p1 = _rc
capture plot .x y
local r4_p2 = _rc
capture plot . x
local r4_p3 = _rc
capture plot # x
local r4_p4 = _rc
capture cross using cross_u.dta if[x==1]
local r4_p5 = _rc
scalar r4_p3_ok = (`r4_p1'==198) & (`r4_p2'==198) & (`r4_p3'==198) & (`r4_p4'==101) & (`r4_p5'==101)

cap erase cross_u.dta
cap erase cross_u_empty.dta
"#;

    let case = DiffCase::new("wave2d_m11_graphics_wrangle", script).require_scalars([
        scalar_key::scalar("lp_aw0_n"),
        scalar_key::scalar("lp_aw0_bw"),
        scalar_key::scalar("lp_aw0_pw"),
        scalar_key::scalar("lp_aw0_ng"),
        scalar_key::scalar("lp_aw0_y1"),
        scalar_key::scalar("lp_aw0_y3"),
        scalar_key::scalar("lp_aw0_se1"),
        scalar_key::scalar("lp_aw0_se3"),
        scalar_key::scalar("lp_aw0_se5_miss"),
        scalar_key::scalar("lp_aw_scale_ok"),
        scalar_key::scalar("lp_aw1g_bw"),
        scalar_key::scalar("lp_aw1g_y2"),
        scalar_key::scalar("lp_aw1g_se2"),
        scalar_key::scalar("lp_aw2e_bw"),
        scalar_key::scalar("lp_aw2e_y2"),
        scalar_key::scalar("lp_aw2e_se2"),
        scalar_key::scalar("lp_fw1_n"),
        scalar_key::scalar("lp_fw1_bw"),
        scalar_key::scalar("lp_fw1_pw"),
        scalar_key::scalar("lp_fw1_y2"),
        scalar_key::scalar("lp_fw1_y4"),
        scalar_key::scalar("lp_fw1_se2"),
        scalar_key::scalar("lp_fw1_se4"),
        scalar_key::scalar("lp_fw_eq_exp_ok"),
        scalar_key::scalar("lp_bare_w_is_fw"),
        scalar_key::scalar("lp_aw_fix_y2"),
        scalar_key::scalar("lp_aw_fix_se2"),
        scalar_key::scalar("lp_aw_fix_se4"),
        scalar_key::scalar("lp_pw_rc"),
        scalar_key::scalar("lp_iw_rc"),
        scalar_key::scalar("low_aw_rc"),
        scalar_key::scalar("low_fw_rc"),
        scalar_key::scalar("lp_aw_zero_n"),
        scalar_key::scalar("lp_aw_neg_rc"),
        scalar_key::scalar("lp_aw_neg_excl_rc"),
        scalar_key::scalar("lp_aw_neg_missx_rc"),
        scalar_key::scalar("lp_fw_zero_n"),
        scalar_key::scalar("lp_fw_neg_rc"),
        scalar_key::scalar("lp_fw_nonint_rc"),
        scalar_key::scalar("lp_fw_ncap"),
        scalar_key::scalar("lp_fw_1row_rc"),
        scalar_key::scalar("lp_fw_1pt_win_miss"),
        scalar_key::scalar("tw_lp_aw_rc"),
        scalar_key::scalar("tw_lpci_fw_rc"),
        scalar_key::scalar("tw_lp_pw_rc"),
        scalar_key::scalar("tw_low_aw_rc"),
        scalar_key::scalar("grc_empty_rc"),
        scalar_key::scalar("grc_q_empty_rc"),
        scalar_key::scalar("grc_ng_empty_ok"),
        scalar_key::scalar("grc_ng_q_empty_rc"),
        scalar_key::scalar("grc_ng_g1_ok"),
        scalar_key::scalar("grc_after_g1_ok"),
        scalar_key::scalar("grc_ng_exists_rc"),
        scalar_key::scalar("grc_ng_abbrev_rc"),
        scalar_key::scalar("grc_q_g1_ok"),
        scalar_key::scalar("grc_q_noswitch_ok"),
        scalar_key::scalar("grc_switch_g1_ok"),
        scalar_key::scalar("grc_after_switch_ok"),
        scalar_key::scalar("grc_ng_rep_ok"),
        scalar_key::scalar("grc_g1_dropped_rc"),
        scalar_key::scalar("grc_closed_rc"),
        scalar_key::scalar("grc_closed_q_rc"),
        scalar_key::scalar("grc_draw_g2_ok"),
        scalar_key::scalar("grc_preserves_r"),
        scalar_key::scalar("grc_nocolon_rc"),
        scalar_key::scalar("grc_2names_rc"),
        scalar_key::scalar("grc_quoted_rc"),
        scalar_key::scalar("grc_rep_abbrev_rc"),
        scalar_key::scalar("grc_dr_abbrev_rc"),
        scalar_key::scalar("grc_nodr_abbrev_rc"),
        scalar_key::scalar("grc_2locals_rc"),
        scalar_key::scalar("grc_fb_graph_ok"),
        scalar_key::scalar("grc_fb_graph_q_ok"),
        scalar_key::scalar("pl_1_rc"),
        scalar_key::scalar("pl_preserves_r"),
        scalar_key::scalar("pl_3_rc"),
        scalar_key::scalar("pl_4_rc"),
        scalar_key::scalar("pl_1var_rc"),
        scalar_key::scalar("pl_0var_rc"),
        scalar_key::scalar("pl_str_rc"),
        scalar_key::scalar("pl_wt_rc"),
        scalar_key::scalar("pl_by_rc"),
        scalar_key::scalar("pl_empty_rc"),
        scalar_key::scalar("pl_bounds_lo_ok"),
        scalar_key::scalar("pl_bounds_hi_ok"),
        scalar_key::scalar("pl_col_lo_rc"),
        scalar_key::scalar("pl_col_hi_rc"),
        scalar_key::scalar("pl_lin_lo_rc"),
        scalar_key::scalar("pl_lin_hi_rc"),
        scalar_key::scalar("pl_hl_hi_rc"),
        scalar_key::scalar("pl_vl_hi_rc"),
        scalar_key::scalar("pl_h_abbrev_rc"),
        scalar_key::scalar("pl_v_abbrev_rc"),
        scalar_key::scalar("cr_r_preserved"),
        scalar_key::scalar("cr_n"),
        scalar_key::scalar("cr_order_ok"),
        scalar_key::scalar("cr_overlap_master"),
        scalar_key::scalar("cr_meta_ok"),
        scalar_key::scalar("cr_em_ok"),
        scalar_key::scalar("cr_em_diff_ok"),
        scalar_key::scalar("cr_nm_diff_ok"),
        scalar_key::scalar("cr_eu_ok"),
        scalar_key::scalar("cr_bare_rc"),
        scalar_key::scalar("cr_nousing_rc"),
        scalar_key::scalar("cr_emptyusing_rc"),
        scalar_key::scalar("cr_varlist_rc"),
        scalar_key::scalar("cr_opt_rc"),
        scalar_key::scalar("cr_if_rc"),
        scalar_key::scalar("cr_in_rc"),
        scalar_key::scalar("cr_missing_rc"),
        scalar_key::scalar("rs_v1_long_ok"),
        scalar_key::scalar("rs_v1_wide_ok"),
        scalar_key::scalar("rs_v1_str_ok"),
        scalar_key::scalar("rs_gr_desc_rc"),
        scalar_key::scalar("rs_gr_neg_rc"),
        scalar_key::scalar("rs_gr_noval_rc"),
        scalar_key::scalar("rs_cons_wc_rc"),
        scalar_key::scalar("rs_cons_bad_rc"),
        scalar_key::scalar("rs_v2_step_ok"),
        scalar_key::scalar("rs_v2_wide_ok"),
        scalar_key::scalar("rs_after_clear_rc"),
        scalar_key::scalar("rs_rt_wide_ok"),
        scalar_key::scalar("rs_rt_long_ok"),
        scalar_key::scalar("rs_bare_opt_rc"),
        scalar_key::scalar("rs_q_rc"),
        scalar_key::scalar("rs_cl_rc"),
        scalar_key::scalar("rs_er_rc"),
        scalar_key::scalar("rs_i_empty_rc"),
        scalar_key::scalar("rs_j_empty_rc"),
        scalar_key::scalar("rs_xij_empty_rc"),
        scalar_key::scalar("rs_xi_empty_rc"),
        scalar_key::scalar("r2_xi_roundtrip_ok"),
        scalar_key::scalar("r2_xi_listed_varies_rc"),
        scalar_key::scalar("r2_xi_wide_miss_rc"),
        scalar_key::scalar("r2_xi_oneline_clears_ok"),
        scalar_key::scalar("r2_xi_long_miss_rc"),
        scalar_key::scalar("r2_atwl_noat_ok"),
        scalar_key::scalar("r2_pl_rc"),
        scalar_key::scalar("r2_plo_rc"),
        scalar_key::scalar("r2_by_pl_rc"),
        scalar_key::scalar("r2_unab_ok"),
        scalar_key::scalar("r2_plot_fv_rc"),
        scalar_key::scalar("r2_plot_ts_rc"),
        scalar_key::scalar("r2_by_lpoly_rc"),
        scalar_key::scalar("r2_by_lowess_rc"),
        scalar_key::scalar("r2_grc_query_ok"),
        scalar_key::scalar("r2_grc_dn_rc"),
        scalar_key::scalar("r2_grc_copy_ok"),
        scalar_key::scalar("r2_w_valid_ok"),
        scalar_key::scalar("r2_w_lp_pwei_rc"),
        scalar_key::scalar("r2_w_lp_iwei_rc"),
        scalar_key::scalar("r2_w_lp_a_rc"),
        scalar_key::scalar("r2_w_lp_uc_rc"),
        scalar_key::scalar("r2_w_lp_bogus_rc"),
        scalar_key::scalar("r2_w_lp_dup_rc"),
        scalar_key::scalar("r2_w_low_awei_rc"),
        scalar_key::scalar("r2_w_low_bogus_rc"),
        scalar_key::scalar("r2_w_pl_awei_rc"),
        scalar_key::scalar("r2_w_pl_bogus_rc"),
        scalar_key::scalar("r2_twlp_0obs_rc"),
        scalar_key::scalar("r2_twlp_0wt_rc"),
        scalar_key::scalar("r2_twlp_ov0_rc"),
        scalar_key::scalar("r2_twlpci_0wt_rc"),
        scalar_key::scalar("r2_twlp_1obs_rc"),
        scalar_key::scalar("r2_twlp_by1_rc"),
        scalar_key::scalar("r2_twlpci_by1_rc"),
        scalar_key::scalar("r2_twlp_all1_rc"),
        scalar_key::scalar("r2_rs_err_rc"),
        scalar_key::scalar("r2_rs_erro_rc"),
        scalar_key::scalar("r2_rs_1l_jnum_ok"),
        scalar_key::scalar("r2_rs_1l_jstr_ok"),
        scalar_key::scalar("r2_rs_1l_jneg_rc"),
        scalar_key::scalar("r2_rs_j_neg_rc"),
        scalar_key::scalar("r2_rs_j_negs_rc"),
        scalar_key::scalar("r2_rs_gr_negs_rc"),
        scalar_key::scalar("r2_rs_favor_ok"),
        scalar_key::scalar("r2_rs_favor_bad_rc"),
        scalar_key::scalar("r2_rs_favor_2_rc"),
        scalar_key::scalar("r2_cr_vchar_ok"),
        scalar_key::scalar("r2_cr_ifp_rc"),
        scalar_key::scalar("r2_cr_ifb_rc"),
        scalar_key::scalar("r3_w_tilde_sub_ok"),
        scalar_key::scalar("r3_w_if_group_ok"),
        scalar_key::scalar("r3_w_glued_ok"),
        scalar_key::scalar("r3_tw_w_ok"),
        scalar_key::scalar("r3_xi_mix_ok"),
        scalar_key::scalar("r3_j_dash_ok"),
        scalar_key::scalar("r3_copy_self_ok"),
        scalar_key::scalar("r3_cross_p3_ok"),
        scalar_key::scalar("r3_plot_p3_ok"),
        scalar_key::scalar("r4_if_glued_ok"),
        scalar_key::scalar("r4_imm_w_ok"),
        scalar_key::scalar("r4_rs_p2_ok"),
        scalar_key::scalar("r4_p3_ok"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m11_tilde_graph_export_and_confinement() {
    use rustata_kernel::commands::graphics::{expand_tilde_path_with_home, graph_export_path};
    use rustata_kernel::session::StataSession;
    use std::ffi::OsStr;

    assert_eq!(
        expand_tilde_path_with_home("~/Coefplot.png", Some(OsStr::new("/tmp/fakehome"))),
        "/tmp/fakehome/Coefplot.png"
    );
    assert_eq!(
        expand_tilde_path_with_home("~/sub/fig.svg", Some(OsStr::new("/tmp/fakehome/"))),
        "/tmp/fakehome/sub/fig.svg"
    );
    assert_eq!(
        expand_tilde_path_with_home("~", Some(OsStr::new("/tmp/fakehome"))),
        "/tmp/fakehome"
    );
    assert_eq!(
        expand_tilde_path_with_home("~other/fig.png", Some(OsStr::new("/tmp/fakehome"))),
        "~other/fig.png"
    );
    assert_eq!(expand_tilde_path_with_home("~/fig.png", None), "~/fig.png");

    let work = tempfile::tempdir().expect("work tempdir");
    let session = StataSession::new(work.path());
    if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
        let resolved = graph_export_path(&session, "~/m11_fig.png")
            .expect("unrestricted graph_export_path must resolve ~/ against $HOME");
        assert_eq!(
            resolved,
            std::path::PathBuf::from(&home).join("m11_fig.png")
        );

        // Confined session must still deny escaping the workspace root via `~/`.
        let mut confined = StataSession::new(work.path());
        confined.set_workspace_policy(
            rustata_kernel::session::WorkspaceRootPolicy::confined(work.path())
                .expect("confined policy"),
        );
        confined
            .run_script(
                "clear\n\
                 set obs 5\n\
                 gen x = _n\n\
                 gen y = _n\n\
                 twoway scatter y x\n",
            )
            .expect("draw in confined session");
        let err = confined
            .run_script("graph export \"~/m11_escape.svg\", replace\n")
            .expect_err("confined session must block ~/ SVG outside workspace root");
        assert_eq!(err.rc(), 603);
        let err_png = confined
            .run_script("graph export \"~/m11_escape.png\", replace\n")
            .expect_err("confined session must block ~/ PNG outside workspace root");
        assert_eq!(err_png.rc(), 603);
        assert!(
            !err_png.to_string().contains("/~/"),
            "PNG tilde path must expand ~ before authorization: {err_png}"
        );
    }
}

#[test]
fn wave2d_m12_power_epi_ac_diparm_parity() {
    let script = r#"
* ============================================================================
* AIE-251 Wave 2D M12: power numlists/pss_table/saving/graph,
* epidemiologic tables (cci/csi/cc/cs), correlogram graphs (ac/pac), _diparm
* ============================================================================
clear all

* --- 1. power numlists, r(pss_table), parallel, saving(), graph() ---
power twomeans 0 0.5, n(1(10)51) notable
mat T1 = r(pss_table)
scalar p_n_rows = rowsof(T1)
scalar p_n_cols = colsof(T1)
scalar p_n_r1_n = T1[1, 3]
scalar p_n_r1_n1 = T1[1, 4]
scalar p_n_r1_n2 = T1[1, 5]
scalar p_n_r1_pwr_miss = missing(T1[1, 2])
scalar p_n_r2_pwr = T1[2, 2]
scalar p_n_r6_pwr = T1[6, 2]
scalar p_n_last_n = r(N)
scalar p_n_last_pwr = r(power)

power twomeans (0 1) (0.5 1.5), n(50) notable
mat T2 = r(pss_table)
scalar p_2pos_rows = rowsof(T2)
scalar p_2pos_r1 = T2[1, 2]
scalar p_2pos_r2 = T2[2, 2]
scalar p_2pos_r3 = T2[3, 2]
scalar p_2pos_r4 = T2[4, 2]

power twomeans 0 0.5, n(10 20) alpha(0.05 0.01) sd(1 2) notable
mat T3 = r(pss_table)
scalar p_3way_rows = rowsof(T3)
scalar p_3way_r1_a = T3[1, 1]
scalar p_3way_r1_n = T3[1, 3]
scalar p_3way_r1_sd = T3[1, 9]
scalar p_3way_r2_sd = T3[2, 9]
scalar p_3way_r5_a = T3[5, 1]
scalar p_3way_r8_pwr = T3[8, 2]

power twomeans 0 0.5, n(20 40 60) alpha(0.05 0.01) parallel notable
mat T4 = r(pss_table)
scalar p_par_rows = rowsof(T4)
scalar p_par_r1_a = T4[1, 1]
scalar p_par_r2_a = T4[2, 1]
scalar p_par_r3_a = T4[3, 1]
scalar p_par_r3_n = T4[3, 3]
scalar p_par_r3_pwr = T4[3, 2]

power onemean 0 (0.3 0.6), n(1 2 20) notable
mat T5 = r(pss_table)
scalar p_1m_rows = rowsof(T5)
scalar p_1m_r1_miss = missing(T5[1, 2])
scalar p_1m_r6_pwr = T5[6, 2]

power oneproportion 0.2 (0.3 0.4), n(30 60) notable
mat T6 = r(pss_table)
scalar p_1p_rows = rowsof(T6)
scalar p_1p_r4_pwr = T6[4, 2]

power twoproportions 0.2 0.4, n(40 80) alpha(0.05 0.01) notable
mat T7 = r(pss_table)
scalar p_2p_rows = rowsof(T7)
scalar p_2p_r4_pwr = T7[4, 2]

* Single-row still posts 1 x K r(pss_table); single-row N=1 still fails r(498)
power twomeans 0 0.5, n(50) notable
mat T1s = r(pss_table)
scalar p_1row_rows = rowsof(T1s)
scalar p_1row_pwr = T1s[1, 2]
capture power twomeans 0 0.5, n(1) notable
scalar p_1row_n1_rc = _rc
capture power twomeans 0 0.5, n(1 2) notable
scalar p_allfail_rc = _rc
capture power twomeans 0 0.5, n(1(0)5) notable
scalar p_bad_nl_rc = _rc

* saving() and graph()
power twomeans 0 0.5, n(1(10)31) saving("m12_power_save", replace) notable
capture power twomeans 0 0.5, n(1(10)31) saving("m12_power_save") notable
scalar p_sav_norepl_rc = _rc
preserve
use "m12_power_save.dta", clear
scalar p_sav_nobs = _N
scalar p_sav_obs1_miss = missing(power[1])
scalar p_sav_obs2_n = N[2]
scalar p_sav_obs4_pwr = power[4]
restore
capture erase "m12_power_save.dta"

capture power twomeans 0 0.5, n(20 40 60) graph(nodraw)
scalar p_graph_rc = _rc
capture power twomeans 0 0.5, n(20 40 60) gr(y(power) x(N) nodraw)
scalar p_gr_yx_rc = _rc

* --- 2. Epidemiologic 2x2 tables: cci, csi, cc, cs ---
cci 10 20 30 40
scalar cci_or = r(or)
scalar cci_chi2 = r(chi2)
scalar cci_p = r(p)
scalar cci_afe = r(afe)
scalar cci_afp = r(afp)

cci 10 20 30 40, exact
scalar cci_ex_pe = r(p_exact)
scalar cci_ex_p1 = r(p1_exact)

cci 10 20 30 40, woolf
scalar cci_w_lb = r(lb_or)
scalar cci_w_ub = r(ub_or)

cci 10 20 30 40, tb
scalar cci_tb_lb = r(lb_or)
scalar cci_tb_ub = r(ub_or)

cci 40 10 20 30, level(90)
scalar cci_risk_or = r(or)
scalar cci_risk_afe = r(afe)
scalar cci_risk_afp = r(afp)

cci 5 20 50 40
scalar cci_prot_or = r(or)
scalar cci_prot_afe = r(afe)
scalar cci_prot_afp = r(afp)

* Zero-cell cci
cci 0 10 20 30
scalar cci_z1_or = r(or)
scalar cci_z1_lb = r(lb_or)
scalar cci_z1_afe = r(afe)
scalar cci_z1_afp_miss = missing(r(afp))

cci 10 0 20 30
scalar cci_z2_or_miss = missing(r(or))
scalar cci_z2_ub_miss = missing(r(ub_or))

cci 10 20 0 30
scalar cci_z3_afe = r(afe)
scalar cci_z3_afp = r(afp)

cci 10 20 30 0
scalar cci_z4_or = r(or)
scalar cci_z4_afp = r(afp)

cci 0 0 10 20
scalar cci_z5_or_miss = missing(r(or))
scalar cci_z5_chi2_miss = missing(r(chi2))

* csi
csi 10 20 30 40
scalar csi_rd = r(rd)
scalar csi_lb_rd = r(lb_rd)
scalar csi_ub_rd = r(ub_rd)
scalar csi_rr = r(rr)
scalar csi_lb_rr = r(lb_rr)
scalar csi_ub_rr = r(ub_rr)
scalar csi_chi2 = r(chi2)
scalar csi_p = r(p)
scalar csi_afe = r(afe)
scalar csi_afp = r(afp)

csi 10 20 30 40, or
scalar csi_or_v = r(or)

csi 10 20 30 40, or woolf exact
scalar csi_orw_lb = r(lb_or)
scalar csi_orw_pe = r(p_exact)

csi 10 20 30 40, tb
scalar csi_tb_lb_rd = r(lb_rd)
scalar csi_tb_lb_rr = r(lb_rr)

capture csi 10 20 30 40, or cornfield
scalar csi_cf_rc = _rc

* Error codes for cci/csi
capture cci -1 10 20 30
scalar cci_neg_rc = _rc
capture cci 1.5 10 20 30
scalar cci_frac_rc = _rc
capture CCI 10 20 30 40
scalar cci_upper_rc = _rc

* Dataset cc / cs with non-binary values, fweights, string by(), missing by(), bd/tarone, or
clear
set obs 40
gen byte casev = cond(mod(_n, 3) == 0, 2, 0)
gen byte expv = cond(mod(_n, 2) == 0, 3, 0)
gen str3 sgrp = cond(_n <= 20, "A", cond(_n <= 35, "B", ""))
gen byte onegrp = 1
gen int fw = 2

cc casev expv [fw=fw]
scalar cc_fw_or = r(or)
scalar cc_fw_chi2 = r(chi2)

cc casev expv [fw=fw], by(sgrp) bd tarone
scalar cc_by_or = r(or)
scalar cc_by_lb = r(lb_or)
scalar cc_by_ub = r(ub_or)
scalar cc_by_chi2 = r(chi2)
scalar cc_by_df = r(df)
scalar cc_by_chi2p = r(chi2_p)
scalar cc_by_crude = r(crude)
scalar cc_by_afp = r(afp)
scalar cc_by_bd = r(chi2_bd)
scalar cc_by_tar = r(chi2_t)

cc casev expv, by(onegrp)
scalar cc_1g_or = r(or)
scalar cc_1g_df_miss = missing(r(df))

cs casev expv [fw=fw], by(sgrp)
scalar cs_by_rr = r(rr)
scalar cs_by_lb = r(lb_rr)
scalar cs_by_ub = r(ub_rr)
scalar cs_by_df = r(df)
scalar cs_by_chi2mh = r(chi2_mh)
scalar cs_by_crude = r(crude)
scalar cs_by_afp = r(afp)

cs casev expv, by(sgrp) or
scalar cs_byor_or = r(or)
scalar cs_byor_lb = r(lb_or)
scalar cs_byor_ub = r(ub_or)
scalar cs_byor_chi2 = r(chi2)
scalar cs_byor_chi2mh = r(chi2_mh)

* Not byable & unabcmd
sort onegrp
capture by onegrp: cci 10 20 30 40
scalar cci_by_rc = _rc
capture by onegrp: cc casev expv
scalar cc_by_pref_rc = _rc
capture by onegrp: cs casev expv
scalar cs_by_pref_rc = _rc
unabcmd cci
scalar unab_cci_ok = (r(cmd) == "cci")
unabcmd cs
scalar unab_cs_ok = (r(cmd) == "cs")

* User program must not be shadowed by built-in cci
capture program drop cci
program define cci, rclass
    return scalar custom = 77
end
cci
scalar cci_user_prog = r(custom)
program drop cci

* --- 3. Correlogram graphs: ac & pac ---
clear
set obs 30
gen int t = _n
gen double y = sin(_n/3) + 0.2*cos(_n) + 0.05*mod(_n*7, 11)
gen str4 sy = "abc"
gen double cy = 5

capture ac y, nodraw
scalar ac_notsset_rc = _rc
capture pac y, nodraw
scalar pac_notsset_rc = _rc

tsset t
ac y, lags(6) gen(ac_g) nodraw
scalar ac_g1 = ac_g[1]
scalar ac_g3 = ac_g[3]
scalar ac_g6 = ac_g[6]
scalar ac_g7_miss = missing(ac_g[7])

pac y, lags(6) gen(pac_g) nodraw
scalar pac_g1 = pac_g[1]
scalar pac_g3 = pac_g[3]
scalar pac_g6 = pac_g[6]

pac y, lags(6) yw gen(pac_yw) nodraw
scalar pac_yw1 = pac_yw[1]
scalar pac_yw3 = pac_yw[3]
scalar pac_yw6 = pac_yw[6]

* TS operator & if qualifier & gap
ac D.y, lags(4) gen(ac_dy) nodraw
scalar ac_dy1 = ac_dy[1]
scalar ac_dy4 = ac_dy[4]

pac D.y, lags(4) gen(pac_dy) nodraw
scalar pac_dy1 = pac_dy[1]
scalar pac_dy4 = pac_dy[4]

ac y if t >= 15, lags(3) gen(ac_if) nodraw
scalar ac_if1 = ac_if[1]
scalar ac_if3 = ac_if[3]
scalar ac_if15_miss = missing(ac_if[15])

gen double ygap = y
replace ygap = . in 10
pac ygap, lags(4) gen(pac_gap) nodraw
scalar pac_gap1 = pac_gap[1]
scalar pac_gap4 = pac_gap[4]
pac ygap, lags(4) yw gen(pac_gapyw) nodraw
scalar pac_gapyw1 = pac_gapyw[1]
scalar pac_gapyw4 = pac_gapyw[4]

ac cy, lags(2) gen(ac_c) nodraw
scalar ac_const_miss = missing(ac_c[1])

* ac/pac errors and multi-panel
capture ac y, nograph
scalar ac_nogr_rc = _rc
capture ac y, lags(0) nodraw
scalar ac_l0_rc = _rc
capture ac y, lags(30) nodraw
scalar ac_l30_rc = _rc
capture ac y, yw nodraw
scalar ac_yw_rc = _rc
capture pac y, fft nodraw
scalar pac_fft_rc = _rc
capture ac y, gen(ac_g) nodraw
scalar ac_dupgen_rc = _rc
capture ac sy, nodraw
scalar ac_str_rc = _rc
capture ac y in 1/1, nodraw
scalar ac_n1_rc = _rc
capture ac y in 1/2, nodraw
scalar ac_n2_rc = _rc
capture AC y, nodraw
scalar ac_upper_rc = _rc

gen byte pid = cond(_n <= 15, 1, 2)
gen int pt = cond(_n <= 15, _n, _n - 15)
xtset pid pt
capture ac y, nodraw
scalar ac_mpanel_rc = _rc
sort pid
capture by pid: ac y, nodraw
scalar ac_by_rc = _rc

* --- 4. _diparm post-estimation display helper ---
ereturn clear
capture _diparm eq1
scalar dip_noest_rc = _rc

capture program drop _m12_eret
program define _m12_eret, eclass
    matrix b = (0.5, -0.4, 0.8)
    matrix coln b = eq1:_cons eq2:_cons /:lnsig
    matrix V = (0.04, 0.01, -0.005 \ 0.01, 0.09, 0.002 \ -0.005, 0.002, 0.02)
    matrix coln V = eq1:_cons eq2:_cons /:lnsig
    matrix rown V = eq1:_cons eq2:_cons /:lnsig
    ereturn post b V, dof(30)
end
_m12_eret

capture _diparm __sep__
scalar dip_sep_rc = _rc
capture _diparm __bot__
scalar dip_bot_rc = _rc
capture _diparm nosuch
scalar dip_miss_rc = _rc

_diparm eq1
scalar dip_raw_est = r(est)
scalar dip_raw_se = r(se)
scalar dip_raw_lb = r(lb)
scalar dip_raw_ub = r(ub)
scalar dip_raw_df = r(df)
scalar dip_raw_crit = r(crit)
scalar dip_raw_z = r(z)
scalar dip_raw_p = r(p)
scalar dip_raw_cns = r(cns)

_diparm eq1, noprob
scalar dip_noprob_z_miss = missing(r(z))

_diparm /lnsig, exp notab
scalar dip_free_est = r(est)
scalar dip_free_se = r(se)
scalar dip_free_lb = r(lb)
scalar dip_free_ub = r(ub)
scalar dip_free_z_miss = missing(r(z))

_diparm eq1, tanh dof(20) level(90) prob
scalar dip_tanh_est = r(est)
scalar dip_tanh_se = r(se)
scalar dip_tanh_lb = r(lb)
scalar dip_tanh_ub = r(ub)
scalar dip_tanh_z = r(z)
scalar dip_tanh_p = r(p)
scalar dip_tanh_df = r(df)

_diparm eq1, invlogit pr
scalar dip_invl_est = r(est)
scalar dip_invl_se = r(se)
scalar dip_invl_lb = r(lb)
scalar dip_invl_ub = r(ub)
scalar dip_invl_p = r(p)

_diparm eq1, f(normal(@)) d(normalden(@)) ci(probit)
scalar dip_prob_est = r(est)
scalar dip_prob_lb = r(lb)
scalar dip_prob_ub = r(ub)

_diparm eq1 eq2, f(@1/@2) d(1/@2 -@1/(@2^2)) prob
scalar dip_2eq_est = r(est)
scalar dip_2eq_se = r(se)
scalar dip_2eq_lb = r(lb)
scalar dip_2eq_ub = r(ub)
scalar dip_2eq_z = r(z)
scalar dip_2eq_p = r(p)

_diparm eq1 eq2, f(@1^2 + @2^2) d(2*@1 2*@2) ci(log)
scalar dip_2log_est = r(est)
scalar dip_2log_lb = r(lb)
scalar dip_2log_ub = r(ub)

_diparm eq1 eq2, f(invlogit(@1+@2)) d(invlogit(@1+@2)*(1-invlogit(@1+@2)) invlogit(@1+@2)*(1-invlogit(@1+@2))) ci(logit)
scalar dip_2logit_lb = r(lb)
scalar dip_2logit_ub = r(ub)

* Zero-variance / zero-derivative & error codes
capture program drop _m12_eret0
program define _m12_eret0, eclass
    matrix b = (0.5, 0.2)
    matrix coln b = eq1:_cons eq2:_cons
    matrix V = (0, 0 \ 0, 0.04)
    matrix coln V = eq1:_cons eq2:_cons
    matrix rown V = eq1:_cons eq2:_cons
    ereturn post b V
end
_m12_eret0
_diparm eq1, exp prob
scalar dip_v0_est = r(est)
scalar dip_v0_se_miss = missing(r(se))
scalar dip_v0_lb_miss = missing(r(lb))
scalar dip_v0_z_miss = missing(r(z))

capture _diparm eq1, label("x") notab
scalar dip_lab_notab_rc = _rc
capture _diparm eq1, f(exp(@))
scalar dip_nod_rc = _rc
capture _diparm eq1, notable
scalar dip_notable_rc = _rc
capture by pid: _diparm eq1
scalar dip_by_rc = _rc
capture _DIPARM eq1
scalar dip_upper_rc = _rc
unabcmd _diparm
scalar unab_dip_ok = (r(cmd) == "_diparm")
"#;
    let case = DiffCase::new("wave2d_m12_stats_epi_ac_diparm", script).require_scalars([
        scalar_key::scalar("p_n_rows"),
        scalar_key::scalar("p_n_cols"),
        scalar_key::scalar("p_n_r1_n"),
        scalar_key::scalar("p_n_r1_n1"),
        scalar_key::scalar("p_n_r1_n2"),
        scalar_key::scalar("p_n_r1_pwr_miss"),
        scalar_key::scalar("p_n_r2_pwr"),
        scalar_key::scalar("p_n_r6_pwr"),
        scalar_key::scalar("p_n_last_n"),
        scalar_key::scalar("p_n_last_pwr"),
        scalar_key::scalar("p_2pos_rows"),
        scalar_key::scalar("p_2pos_r1"),
        scalar_key::scalar("p_2pos_r2"),
        scalar_key::scalar("p_2pos_r3"),
        scalar_key::scalar("p_2pos_r4"),
        scalar_key::scalar("p_3way_rows"),
        scalar_key::scalar("p_3way_r1_a"),
        scalar_key::scalar("p_3way_r1_n"),
        scalar_key::scalar("p_3way_r1_sd"),
        scalar_key::scalar("p_3way_r2_sd"),
        scalar_key::scalar("p_3way_r5_a"),
        scalar_key::scalar("p_3way_r8_pwr"),
        scalar_key::scalar("p_par_rows"),
        scalar_key::scalar("p_par_r1_a"),
        scalar_key::scalar("p_par_r2_a"),
        scalar_key::scalar("p_par_r3_a"),
        scalar_key::scalar("p_par_r3_n"),
        scalar_key::scalar("p_par_r3_pwr"),
        scalar_key::scalar("p_1m_rows"),
        scalar_key::scalar("p_1m_r1_miss"),
        scalar_key::scalar("p_1m_r6_pwr"),
        scalar_key::scalar("p_1p_rows"),
        scalar_key::scalar("p_1p_r4_pwr"),
        scalar_key::scalar("p_2p_rows"),
        scalar_key::scalar("p_2p_r4_pwr"),
        scalar_key::scalar("p_1row_rows"),
        scalar_key::scalar("p_1row_pwr"),
        scalar_key::scalar("p_1row_n1_rc"),
        scalar_key::scalar("p_allfail_rc"),
        scalar_key::scalar("p_bad_nl_rc"),
        scalar_key::scalar("p_sav_norepl_rc"),
        scalar_key::scalar("p_sav_nobs"),
        scalar_key::scalar("p_sav_obs1_miss"),
        scalar_key::scalar("p_sav_obs2_n"),
        scalar_key::scalar("p_sav_obs4_pwr"),
        scalar_key::scalar("p_graph_rc"),
        scalar_key::scalar("p_gr_yx_rc"),
        scalar_key::scalar("cci_or"),
        scalar_key::scalar("cci_chi2"),
        scalar_key::scalar("cci_p"),
        scalar_key::scalar("cci_afe"),
        scalar_key::scalar("cci_afp"),
        scalar_key::scalar("cci_ex_pe"),
        scalar_key::scalar("cci_ex_p1"),
        scalar_key::scalar("cci_w_lb"),
        scalar_key::scalar("cci_w_ub"),
        scalar_key::scalar("cci_tb_lb"),
        scalar_key::scalar("cci_tb_ub"),
        scalar_key::scalar("cci_risk_or"),
        scalar_key::scalar("cci_risk_afe"),
        scalar_key::scalar("cci_risk_afp"),
        scalar_key::scalar("cci_prot_or"),
        scalar_key::scalar("cci_prot_afe"),
        scalar_key::scalar("cci_prot_afp"),
        scalar_key::scalar("cci_z1_or"),
        scalar_key::scalar("cci_z1_lb"),
        scalar_key::scalar("cci_z1_afe"),
        scalar_key::scalar("cci_z1_afp_miss"),
        scalar_key::scalar("cci_z2_or_miss"),
        scalar_key::scalar("cci_z2_ub_miss"),
        scalar_key::scalar("cci_z3_afe"),
        scalar_key::scalar("cci_z3_afp"),
        scalar_key::scalar("cci_z4_or"),
        scalar_key::scalar("cci_z4_afp"),
        scalar_key::scalar("cci_z5_or_miss"),
        scalar_key::scalar("cci_z5_chi2_miss"),
        scalar_key::scalar("csi_rd"),
        scalar_key::scalar("csi_lb_rd"),
        scalar_key::scalar("csi_ub_rd"),
        scalar_key::scalar("csi_rr"),
        scalar_key::scalar("csi_lb_rr"),
        scalar_key::scalar("csi_ub_rr"),
        scalar_key::scalar("csi_chi2"),
        scalar_key::scalar("csi_p"),
        scalar_key::scalar("csi_afe"),
        scalar_key::scalar("csi_afp"),
        scalar_key::scalar("csi_or_v"),
        scalar_key::scalar("csi_orw_lb"),
        scalar_key::scalar("csi_orw_pe"),
        scalar_key::scalar("csi_tb_lb_rd"),
        scalar_key::scalar("csi_tb_lb_rr"),
        scalar_key::scalar("csi_cf_rc"),
        scalar_key::scalar("cci_neg_rc"),
        scalar_key::scalar("cci_frac_rc"),
        scalar_key::scalar("cci_upper_rc"),
        scalar_key::scalar("cc_fw_or"),
        scalar_key::scalar("cc_fw_chi2"),
        scalar_key::scalar("cc_by_or"),
        scalar_key::scalar("cc_by_lb"),
        scalar_key::scalar("cc_by_ub"),
        scalar_key::scalar("cc_by_chi2"),
        scalar_key::scalar("cc_by_df"),
        scalar_key::scalar("cc_by_chi2p"),
        scalar_key::scalar("cc_by_crude"),
        scalar_key::scalar("cc_by_afp"),
        scalar_key::scalar("cc_by_bd"),
        scalar_key::scalar("cc_by_tar"),
        scalar_key::scalar("cc_1g_or"),
        scalar_key::scalar("cc_1g_df_miss"),
        scalar_key::scalar("cs_by_rr"),
        scalar_key::scalar("cs_by_lb"),
        scalar_key::scalar("cs_by_ub"),
        scalar_key::scalar("cs_by_df"),
        scalar_key::scalar("cs_by_chi2mh"),
        scalar_key::scalar("cs_by_crude"),
        scalar_key::scalar("cs_by_afp"),
        scalar_key::scalar("cs_byor_or"),
        scalar_key::scalar("cs_byor_lb"),
        scalar_key::scalar("cs_byor_ub"),
        scalar_key::scalar("cs_byor_chi2"),
        scalar_key::scalar("cs_byor_chi2mh"),
        scalar_key::scalar("cci_by_rc"),
        scalar_key::scalar("cc_by_pref_rc"),
        scalar_key::scalar("cs_by_pref_rc"),
        scalar_key::scalar("unab_cci_ok"),
        scalar_key::scalar("unab_cs_ok"),
        scalar_key::scalar("cci_user_prog"),
        scalar_key::scalar("ac_notsset_rc"),
        scalar_key::scalar("pac_notsset_rc"),
        scalar_key::scalar("ac_g1"),
        scalar_key::scalar("ac_g3"),
        scalar_key::scalar("ac_g6"),
        scalar_key::scalar("ac_g7_miss"),
        scalar_key::scalar("pac_g1"),
        scalar_key::scalar("pac_g3"),
        scalar_key::scalar("pac_g6"),
        scalar_key::scalar("pac_yw1"),
        scalar_key::scalar("pac_yw3"),
        scalar_key::scalar("pac_yw6"),
        scalar_key::scalar("ac_dy1"),
        scalar_key::scalar("ac_dy4"),
        scalar_key::scalar("pac_dy1"),
        scalar_key::scalar("pac_dy4"),
        scalar_key::scalar("ac_if1"),
        scalar_key::scalar("ac_if3"),
        scalar_key::scalar("ac_if15_miss"),
        scalar_key::scalar("pac_gap1"),
        scalar_key::scalar("pac_gap4"),
        scalar_key::scalar("pac_gapyw1"),
        scalar_key::scalar("pac_gapyw4"),
        scalar_key::scalar("ac_const_miss"),
        scalar_key::scalar("ac_nogr_rc"),
        scalar_key::scalar("ac_l0_rc"),
        scalar_key::scalar("ac_l30_rc"),
        scalar_key::scalar("ac_yw_rc"),
        scalar_key::scalar("pac_fft_rc"),
        scalar_key::scalar("ac_dupgen_rc"),
        scalar_key::scalar("ac_str_rc"),
        scalar_key::scalar("ac_n1_rc"),
        scalar_key::scalar("ac_n2_rc"),
        scalar_key::scalar("ac_upper_rc"),
        scalar_key::scalar("ac_mpanel_rc"),
        scalar_key::scalar("ac_by_rc"),
        scalar_key::scalar("dip_noest_rc"),
        scalar_key::scalar("dip_sep_rc"),
        scalar_key::scalar("dip_bot_rc"),
        scalar_key::scalar("dip_miss_rc"),
        scalar_key::scalar("dip_raw_est"),
        scalar_key::scalar("dip_raw_se"),
        scalar_key::scalar("dip_raw_lb"),
        scalar_key::scalar("dip_raw_ub"),
        scalar_key::scalar("dip_raw_df"),
        scalar_key::scalar("dip_raw_crit"),
        scalar_key::scalar("dip_raw_z"),
        scalar_key::scalar("dip_raw_p"),
        scalar_key::scalar("dip_raw_cns"),
        scalar_key::scalar("dip_noprob_z_miss"),
        scalar_key::scalar("dip_free_est"),
        scalar_key::scalar("dip_free_se"),
        scalar_key::scalar("dip_free_lb"),
        scalar_key::scalar("dip_free_ub"),
        scalar_key::scalar("dip_free_z_miss"),
        scalar_key::scalar("dip_tanh_est"),
        scalar_key::scalar("dip_tanh_se"),
        scalar_key::scalar("dip_tanh_lb"),
        scalar_key::scalar("dip_tanh_ub"),
        scalar_key::scalar("dip_tanh_z"),
        scalar_key::scalar("dip_tanh_p"),
        scalar_key::scalar("dip_tanh_df"),
        scalar_key::scalar("dip_invl_est"),
        scalar_key::scalar("dip_invl_se"),
        scalar_key::scalar("dip_invl_lb"),
        scalar_key::scalar("dip_invl_ub"),
        scalar_key::scalar("dip_invl_p"),
        scalar_key::scalar("dip_prob_est"),
        scalar_key::scalar("dip_prob_lb"),
        scalar_key::scalar("dip_prob_ub"),
        scalar_key::scalar("dip_2eq_est"),
        scalar_key::scalar("dip_2eq_se"),
        scalar_key::scalar("dip_2eq_lb"),
        scalar_key::scalar("dip_2eq_ub"),
        scalar_key::scalar("dip_2eq_z"),
        scalar_key::scalar("dip_2eq_p"),
        scalar_key::scalar("dip_2log_est"),
        scalar_key::scalar("dip_2log_lb"),
        scalar_key::scalar("dip_2log_ub"),
        scalar_key::scalar("dip_2logit_lb"),
        scalar_key::scalar("dip_2logit_ub"),
        scalar_key::scalar("dip_v0_est"),
        scalar_key::scalar("dip_v0_se_miss"),
        scalar_key::scalar("dip_v0_lb_miss"),
        scalar_key::scalar("dip_v0_z_miss"),
        scalar_key::scalar("dip_lab_notab_rc"),
        scalar_key::scalar("dip_nod_rc"),
        scalar_key::scalar("dip_notable_rc"),
        scalar_key::scalar("dip_by_rc"),
        scalar_key::scalar("dip_upper_rc"),
        scalar_key::scalar("unab_dip_ok"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m12_r2_closure_parity() {
    let script = r#"
clear all

* P1-2: power Cartesian loop order (pos1 -> pos2 outermost) & multi-row equal-mean missing rows
power twomeans (0 1) (2 3), n(20 40) alpha(0.01 0.05) notable
mat Tr2a = r(pss_table)
scalar r2_p_ord_r2_a = Tr2a[2, 1]
scalar r2_p_ord_r2_n = Tr2a[2, 3]
scalar r2_p_ord_r2_m1 = Tr2a[2, 7]
scalar r2_p_ord_r2_m2 = Tr2a[2, 8]
scalar r2_p_ord_r2_pwr = Tr2a[2, 2]

power twomeans (0 0.5) (0.5 0.5), n(20) notable
mat Tr2b = r(pss_table)
scalar r2_p_eqm_rows = rowsof(Tr2b)
scalar r2_p_eqm_r1 = Tr2b[1, 2]
scalar r2_p_eqm_r3_miss = missing(Tr2b[3, 2])
scalar r2_p_eqm_r4_miss = missing(Tr2b[4, 2])

power twomeans (0 0.5) (0.5 1.0), power(0.8) notable
mat Tr2c = r(pss_table)
scalar r2_p_eqmn_r3_p = Tr2c[3, 2]
scalar r2_p_eqmn_r3_n_miss = missing(Tr2c[3, 3])
scalar r2_p_eqmn_r3_d = Tr2c[3, 6]

* P1-3: power solve-for-N target power in r(pss_table) & beta() column
power twomeans 0 0.5, power(0.8 0.9) notable
mat Tr2d = r(pss_table)
scalar r2_p_sn_r1 = Tr2d[1, 2]
scalar r2_p_sn_r2 = Tr2d[2, 2]
scalar r2_p_sn_pa = r(power_a)

power twomeans 0 0.5, beta(0.2 0.1) notable
mat Tr2e = r(pss_table)
local cn_beta : colnames Tr2e
scalar r2_p_beta_col_ok = (word("`cn_beta'", 2) == "beta")
scalar r2_p_beta_r1 = Tr2e[1, 2]
scalar r2_p_beta_r2 = Tr2e[2, 2]

power twomeans 0, n(50) beta(0.2) notable
mat Tr2f = r(pss_table)
local cn_beta2 : colnames Tr2f
scalar r2_p_beta2_col_ok = (word("`cn_beta2'", 2) == "beta")
scalar r2_p_beta2_r1 = Tr2f[1, 2]

* P2-4: power_missing_row preserves fixed r() scalars when last row hits r(498)
power twomeans 0 0.5, n(50 2 1) notable
scalar r2_p_miss_delta = r(delta)
scalar r2_p_miss_sd = r(sd)
scalar r2_p_miss_diff = r(diff)
scalar r2_p_miss_nrat = r(nratio)
scalar r2_p_miss_1s = r(onesided)

* P3-1: uppercase POWER rejected with r(199)
capture POWER twomeans 0 0.5, n(20)
scalar r2_power_upper_rc = _rc

* P1-4: cci integer bounds & scientific notation rejection
capture cci 2147483647 10 20 30
scalar r2_cci_i32max_rc = _rc
capture cci 2147483648 10 20 30
scalar r2_cci_over_rc = _rc
capture cci 3000000000 10 20 30
scalar r2_cci_3b_rc = _rc
capture cci 1e20 10 20 30
scalar r2_cci_1e20_rc = _rc
capture cci 1e5 10 20 30
scalar r2_cci_1e5_rc = _rc

* P1-5 & P2-3: exact omits chi2/p; zero-margin exact -> .; zero-cell afe/afp/lb_or; multi CI flags
cci 10 20 30 40, exact
scalar r2_cci_ex_chi2_miss = missing(r(chi2))
scalar r2_cci_ex_p_miss = missing(r(p))
csi 10 20 30 40, exact
scalar r2_csi_ex_chi2_miss = missing(r(chi2))
scalar r2_csi_ex_p_miss = missing(r(p))
cci 0 0 10 20, exact
scalar r2_cci_00_pe_miss = missing(r(p_exact))
scalar r2_cci_00_p1_miss = missing(r(p1_exact))
cci 10 20 0 30
scalar r2_cci_z3_uba_miss = missing(r(ub_afe))
csi 10 0 20 30
scalar r2_csi_z2_afe = r(afe)
scalar r2_csi_z2_afp = r(afp)
csi 10 0 0 30
scalar r2_csi_z23_afe = r(afe)
scalar r2_csi_z23_afp = r(afp)
csi 10 0 20 0
scalar r2_csi_z24_afe = r(afe)
scalar r2_csi_z24_afp = r(afp)
cci 10 20 0 0
scalar r2_cci_z34_lb = r(lb_or)
cci 10 0 20 0
scalar r2_cci_z24_lb = r(lb_or)
cci 10 20 30 40, cornfield woolf
scalar r2_cci_cfw_lb = r(lb_or)

* P1-1 & P2-3: stratified tb, by(, missing), by(v1 v2) -> r(103), bd/tarone zero-margin stratum
clear
set obs 40
gen byte cv = mod(_n, 3) == 0
gen byte ev = mod(_n, 2) == 0
gen byte g1 = cond(_n <= 20, 1, 2)
gen byte gm = cond(_n <= 20, 1, .)

cc cv ev, by(g1) tb
scalar r2_cc_tb_lb = r(lb_or)
scalar r2_cc_tb_ub = r(ub_or)
scalar r2_cc_tb_lbcr = r(lb_crude)
cs cv ev, by(g1) tb
scalar r2_cs_tb_lb = r(lb_rr)
scalar r2_cs_tb_lbcr = r(lb_crude)
scalar r2_cs_tb_ubcr = r(ub_crude)
cs cv ev, by(g1) or tb
scalar r2_csor_tb_lb = r(lb_or)
scalar r2_csor_tb_ub = r(ub_or)

capture cc cv ev, by(gm, missing)
scalar r2_cc_bym_rc = _rc
scalar r2_cc_bym_or = r(or)
scalar r2_cc_bym_df = r(df)
capture cc cv ev, by(gm, m)
scalar r2_cc_bym_bad_rc = _rc
capture cc cv ev, by(g1 gm)
scalar r2_cc_by2_rc = _rc

gen byte cv0 = cond(g1 == 1, cv, 0)
cc cv0 ev, by(g1) bd tarone
scalar r2_bd0_bd = r(chi2_bd)
scalar r2_bd0_dfbd = r(df_bd)
scalar r2_bd0_dft = r(df_t)

* P2-1: pac requires N >= 6 (r(2001) for N <= 5)
clear
set obs 20
gen int t = _n
gen double y = sin(_n/3) + 0.05*mod(_n*7, 11)
tsset t
capture pac y in 1/5, nodraw
scalar r2_pac_n5_rc = _rc
capture pac y in 1/4, lags(1) yw nodraw
scalar r2_pac_yw4_rc = _rc
capture pac y in 1/6, lags(1) nodraw
scalar r2_pac_n6_rc = _rc

* P2-2: _diparm ilogit, __lab__, __sep__/__bot__ r(301) & clear r(), zero-deriv V > 0, quoted d()
capture program drop _m12_r2_er
program define _m12_r2_er, eclass
    matrix b = (0.0, 0.5)
    matrix coln b = eq0:_cons eq1:_cons
    matrix V = (0.04, 0 \ 0, 0.04)
    matrix coln V = eq0:_cons eq1:_cons
    matrix rown V = eq0:_cons eq1:_cons
    ereturn post b V, dof(25)
end
_m12_r2_er
_diparm eq0, f(@^2) d(2*@) prob
scalar r2_dip_d0_est = r(est)
scalar r2_dip_d0_se = r(se)
scalar r2_dip_d0_lb = r(lb)
scalar r2_dip_d0_ub = r(ub)
scalar r2_dip_d0_z_miss = missing(r(z))

_diparm eq1, ilogit
scalar r2_dip_ilog_est = r(est)
scalar r2_dip_ilog_lb = r(lb)

_diparm __lab__, label("Header")
scalar r2_dip_lab_clears_r = missing(r(est))
_diparm eq1
_diparm __sep__
scalar r2_dip_sep_clears_r = missing(r(est))

capture _diparm eq0 eq1, f(@1+@2) d("@2 + 1" "@1")
scalar r2_dip_qderiv_rc = _rc

ereturn clear
capture _diparm __sep__
scalar r2_dip_sep_noest_rc = _rc
capture _diparm __bot__
scalar r2_dip_bot_noest_rc = _rc
capture _diparm __lab__, label("H")
scalar r2_dip_lab_noest_rc = _rc
"#;
    let case = DiffCase::new("wave2d_m12_r2_closure", script).require_scalars([
        scalar_key::scalar("r2_p_ord_r2_a"),
        scalar_key::scalar("r2_p_ord_r2_n"),
        scalar_key::scalar("r2_p_ord_r2_m1"),
        scalar_key::scalar("r2_p_ord_r2_m2"),
        scalar_key::scalar("r2_p_ord_r2_pwr"),
        scalar_key::scalar("r2_p_eqm_rows"),
        scalar_key::scalar("r2_p_eqm_r1"),
        scalar_key::scalar("r2_p_eqm_r3_miss"),
        scalar_key::scalar("r2_p_eqm_r4_miss"),
        scalar_key::scalar("r2_p_eqmn_r3_p"),
        scalar_key::scalar("r2_p_eqmn_r3_n_miss"),
        scalar_key::scalar("r2_p_eqmn_r3_d"),
        scalar_key::scalar("r2_p_sn_r1"),
        scalar_key::scalar("r2_p_sn_r2"),
        scalar_key::scalar("r2_p_sn_pa"),
        scalar_key::scalar("r2_p_beta_col_ok"),
        scalar_key::scalar("r2_p_beta_r1"),
        scalar_key::scalar("r2_p_beta_r2"),
        scalar_key::scalar("r2_p_beta2_col_ok"),
        scalar_key::scalar("r2_p_beta2_r1"),
        scalar_key::scalar("r2_p_miss_delta"),
        scalar_key::scalar("r2_p_miss_sd"),
        scalar_key::scalar("r2_p_miss_diff"),
        scalar_key::scalar("r2_p_miss_nrat"),
        scalar_key::scalar("r2_p_miss_1s"),
        scalar_key::scalar("r2_power_upper_rc"),
        scalar_key::scalar("r2_cci_i32max_rc"),
        scalar_key::scalar("r2_cci_over_rc"),
        scalar_key::scalar("r2_cci_3b_rc"),
        scalar_key::scalar("r2_cci_1e20_rc"),
        scalar_key::scalar("r2_cci_1e5_rc"),
        scalar_key::scalar("r2_cci_ex_chi2_miss"),
        scalar_key::scalar("r2_cci_ex_p_miss"),
        scalar_key::scalar("r2_csi_ex_chi2_miss"),
        scalar_key::scalar("r2_csi_ex_p_miss"),
        scalar_key::scalar("r2_cci_00_pe_miss"),
        scalar_key::scalar("r2_cci_00_p1_miss"),
        scalar_key::scalar("r2_cci_z3_uba_miss"),
        scalar_key::scalar("r2_csi_z2_afe"),
        scalar_key::scalar("r2_csi_z2_afp"),
        scalar_key::scalar("r2_csi_z23_afe"),
        scalar_key::scalar("r2_csi_z23_afp"),
        scalar_key::scalar("r2_csi_z24_afe"),
        scalar_key::scalar("r2_csi_z24_afp"),
        scalar_key::scalar("r2_cci_z34_lb"),
        scalar_key::scalar("r2_cci_z24_lb"),
        scalar_key::scalar("r2_cci_cfw_lb"),
        scalar_key::scalar("r2_cc_tb_lb"),
        scalar_key::scalar("r2_cc_tb_ub"),
        scalar_key::scalar("r2_cc_tb_lbcr"),
        scalar_key::scalar("r2_cs_tb_lb"),
        scalar_key::scalar("r2_cs_tb_lbcr"),
        scalar_key::scalar("r2_cs_tb_ubcr"),
        scalar_key::scalar("r2_csor_tb_lb"),
        scalar_key::scalar("r2_csor_tb_ub"),
        scalar_key::scalar("r2_cc_bym_rc"),
        scalar_key::scalar("r2_cc_bym_or"),
        scalar_key::scalar("r2_cc_bym_df"),
        scalar_key::scalar("r2_cc_bym_bad_rc"),
        scalar_key::scalar("r2_cc_by2_rc"),
        scalar_key::scalar("r2_bd0_bd"),
        scalar_key::scalar("r2_bd0_dfbd"),
        scalar_key::scalar("r2_bd0_dft"),
        scalar_key::scalar("r2_pac_n5_rc"),
        scalar_key::scalar("r2_pac_yw4_rc"),
        scalar_key::scalar("r2_pac_n6_rc"),
        scalar_key::scalar("r2_dip_d0_est"),
        scalar_key::scalar("r2_dip_d0_se"),
        scalar_key::scalar("r2_dip_d0_lb"),
        scalar_key::scalar("r2_dip_d0_ub"),
        scalar_key::scalar("r2_dip_d0_z_miss"),
        scalar_key::scalar("r2_dip_ilog_est"),
        scalar_key::scalar("r2_dip_ilog_lb"),
        scalar_key::scalar("r2_dip_lab_clears_r"),
        scalar_key::scalar("r2_dip_sep_clears_r"),
        scalar_key::scalar("r2_dip_qderiv_rc"),
        scalar_key::scalar("r2_dip_sep_noest_rc"),
        scalar_key::scalar("r2_dip_bot_noest_rc"),
        scalar_key::scalar("r2_dip_lab_noest_rc"),
    ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m12_epi_iterative_ci_parity() {
    // Exact Fisher noncentral hypergeometric and Cornfield OR CIs: Stata's iterative root-finders
    // stop at ~1e-3..1e-4 step tolerance while Rustata solves to 1e-12; verify agreement within 5e-4.
    let script = r#"
clear all
cci 10 20 30 40
scalar cci_lb = r(lb_or)
scalar cci_ub = r(ub_or)

cci 10 20 30 40, exact
scalar cci_ex_lb = r(lb_or)
scalar cci_ex_ub = r(ub_or)

cci 10 20 30 40, cornfield
scalar cci_cf_lb = r(lb_or)
scalar cci_cf_ub = r(ub_or)

cci 40 10 20 30, level(90)
scalar cci_risk_lb90 = r(lb_or)
scalar cci_risk_ub90 = r(ub_or)

cci 0 10 20 30
scalar cci_z1_ub = r(ub_or)
cci 10 0 20 30
scalar cci_z2_lb = r(lb_or)
scalar cci_z2_lba = r(lb_afe)
cci 10 0 0 30
scalar cci_z23_lba = r(lb_afe)
cci 10 20 0 30
scalar cci_z3_lb = r(lb_or)
cci 10 20 30 0
scalar cci_z4_ub = r(ub_or)

csi 10 20 30 40, or
scalar csi_or_lb = r(lb_or)
scalar csi_or_ub = r(ub_or)
"#;
    let case = DiffCase::new("wave2d_m12_epi_iterative_ci", script)
        .tolerances(5e-4, 5e-4)
        .require_scalars([
            scalar_key::scalar("cci_lb"),
            scalar_key::scalar("cci_ub"),
            scalar_key::scalar("cci_ex_lb"),
            scalar_key::scalar("cci_ex_ub"),
            scalar_key::scalar("cci_cf_lb"),
            scalar_key::scalar("cci_cf_ub"),
            scalar_key::scalar("cci_risk_lb90"),
            scalar_key::scalar("cci_risk_ub90"),
            scalar_key::scalar("cci_z1_ub"),
            scalar_key::scalar("cci_z2_lb"),
            scalar_key::scalar("cci_z2_lba"),
            scalar_key::scalar("cci_z23_lba"),
            scalar_key::scalar("cci_z3_lb"),
            scalar_key::scalar("cci_z4_ub"),
            scalar_key::scalar("csi_or_lb"),
            scalar_key::scalar("csi_or_ub"),
        ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m12_r2_fail_closed_and_huge_exact_guard() {
    use rustata_kernel::session::StataSession;

    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = StataSession::new(work.path());
    s.run_script(
        "clear\n\
         set obs 10\n\
         gen byte cv = mod(_n, 2)\n\
         gen byte ev = mod(_n, 3) == 0\n\
         gen byte g = cond(_n <= 5, 1, 2)\n\
         gen int nt = 10\n\
         gen double sw = 1\n",
    )
    .expect("setup");

    // Unimplemented statistical modes on `cc`/`cs` must fail closed with r(199), never silently
    // return wrong numbers at rc 0.
    for cmd in [
        "cs cv ev, binomial(nt)",
        "cc cv ev, binomial(nt)",
        "cs cv ev, by(g) pool",
        "cc cv ev, by(g) pool",
        "cs cv ev, by(g) standard(sw)",
        "cc cv ev, by(g) istandard",
        "cs cv ev, by(g) estandard",
    ] {
        let err = s.eval(cmd).expect_err(cmd);
        assert_eq!(err.rc(), 199, "{cmd}: {err:?}");
    }

    // Huge 2x2 counts with `exact` must NOT OOM or hang.
    s.eval("cci 1000000000 1000000000 1000000000 1000000000, exact")
        .expect("huge exact cci must return fast without OOM");

    // `power ..., beta(...) graph` must select `beta` on y-axis rather than falling back to
    // `alpha`.
    s.eval("power twomeans 0 0.5, beta(0.1 0.2 0.3) graph")
        .expect("power beta graph");
    let plot = s.latest_plot().expect("recorded power beta graph");
    assert_eq!(plot.x_title.as_deref(), Some("N"));
    assert_eq!(plot.y_title.as_deref(), Some("beta"));
}

#[test]
fn wave2d_m12_r3_closure_parity() {
    // Live StataNow/SE 19.5 closure assertions for every finding (P2-1..P2-4).
    let script = r#"
clear all

* P1-1: Stratified cc/cs homogeneity with zero cells (a=0, c=d=0, d=0, a=d=0, a=c=0, both a=0)
clear
input byte g byte cv byte ev int w
1 1 1 8
1 1 0 2
1 0 1 2
1 0 0 8
2 1 1 3
2 1 0 7
2 0 1 7
2 0 0 3
3 1 0 5
3 0 1 5
3 0 0 5
end
cc cv ev [fw=w], by(g)
scalar r3_cc_a0_df_miss = missing(r(df))
scalar r3_cc_a0_cp_miss = missing(r(chi2_p))
cs cv ev [fw=w], by(g)
scalar r3_cs_a0_df = r(df)
scalar r3_cs_a0_chi2 = r(chi2_mh)
cs cv ev [fw=w], by(g) or
scalar r3_csor_a0_df = r(df)
scalar r3_csor_a0_chi2 = r(chi2_mh)

* c=0, d=0 in stratum 3 (RR_3=1 finite, OR_3=.)
clear
input byte g byte cv byte ev int w
1 1 1 8
1 1 0 2
1 0 1 2
1 0 0 8
2 1 1 3
2 1 0 7
2 0 1 7
2 0 0 3
3 1 1 5
3 1 0 5
end
cc cv ev [fw=w], by(g)
scalar r3_cc_cd0_df_miss = missing(r(df))
cs cv ev [fw=w], by(g)
scalar r3_cs_cd0_df = r(df)
scalar r3_cs_cd0_chi2 = r(chi2_mh)
cs cv ev [fw=w], by(g) or
scalar r3_csor_cd0_df = r(df)
scalar r3_csor_cd0_chi2 = r(chi2_mh)

* d=0 in stratum 3 (RR_3>0, OR_3=0)
clear
input byte g byte cv byte ev int w
1 1 1 8
1 1 0 2
1 0 1 2
1 0 0 8
2 1 1 3
2 1 0 7
2 0 1 7
2 0 0 3
3 1 1 5
3 1 0 5
3 0 1 5
end
cc cv ev [fw=w], by(g)
scalar r3_cc_d0_df_miss = missing(r(df))
cs cv ev [fw=w], by(g)
scalar r3_cs_d0_df = r(df)
scalar r3_cs_d0_chi2 = r(chi2_mh)
cs cv ev [fw=w], by(g) or
scalar r3_csor_d0_df = r(df)
scalar r3_csor_d0_chi2 = r(chi2_mh)

* a=0, c=0 in stratum 3 (n1=0 -> RR_3=., OR_3=.)
clear
input byte g byte cv byte ev int w
1 1 1 8
1 1 0 2
1 0 1 2
1 0 0 8
2 1 1 3
2 1 0 7
2 0 1 7
2 0 0 3
3 1 0 5
3 0 0 5
end
cs cv ev [fw=w], by(g)
scalar r3_cs_ac0_df = r(df)
scalar r3_cs_ac0_chi2 = r(chi2_mh)
cs cv ev [fw=w], by(g) or
scalar r3_csor_ac0_df = r(df)
scalar r3_csor_ac0_chi2 = r(chi2_mh)

* Both strata a=0 (rr_mh=0, or_mh=0 -> df=1, chi2_mh=0)
clear
input byte g byte cv byte ev int w
1 1 0 5
1 0 1 5
1 0 0 5
2 1 0 4
2 0 1 6
2 0 0 4
end
cs cv ev [fw=w], by(g)
scalar r3_cs_2a0_df = r(df)
scalar r3_cs_2a0_chi2 = r(chi2_mh)
cs cv ev [fw=w], by(g) or
scalar r3_csor_2a0_df = r(df)
scalar r3_csor_2a0_chi2 = r(chi2_mh)

* P1-2: Zero-margin woolf/tb -> lb_or=. & multi-CI flag precedence (woolf > tb > cornfield > exact)
cci 10 20 0 0, woolf
scalar r3_cci_zm_w_miss = missing(r(lb_or))
cci 10 20 0 0, tb
scalar r3_cci_zm_tb_miss = missing(r(lb_or))
csi 10 20 0 0, or woolf
scalar r3_csi_zm_w_miss = missing(r(lb_or))
csi 10 20 0 0, or tb
scalar r3_csi_zm_tb_miss = missing(r(lb_or))

cci 10 20 30 40, woolf cornfield
scalar r3_cci_w_cf_lb = r(lb_or)
cci 10 20 30 40, woolf tb
scalar r3_cci_w_tb_lb = r(lb_or)
cci 10 20 30 40, tb woolf
scalar r3_cci_tb_w_lb = r(lb_or)
cci 10 20 30 40, tb cornfield
scalar r3_cci_tb_cf_lb = r(lb_or)
cci 10 20 30 40, cornfield tb
scalar r3_cci_cf_tb_lb = r(lb_or)
cci 10 20 30 40, exact woolf
scalar r3_cci_ex_w_lb = r(lb_or)
scalar r3_cci_ex_w_pe = r(p_exact)
cci 10 20 30 40, exact tb
scalar r3_cci_ex_tb_lb = r(lb_or)
csi 10 20 30 40, or woolf tb
scalar r3_csi_owtb_or = r(lb_or)
scalar r3_csi_owtb_rd = r(lb_rd)
scalar r3_csi_owtb_rr = r(lb_rr)
csi 10 20 30 40, or tb woolf
scalar r3_csi_otbw_or = r(lb_or)
scalar r3_csi_otbw_rd = r(lb_rd)

clear
set obs 40
gen byte cv = mod(_n, 3) == 0
gen byte ev = mod(_n, 2) == 0
gen byte g = cond(_n <= 20, 1, 2)
cc cv ev, by(g) woolf tb
scalar r3_ccby_wtb_mh = r(lb_or)
scalar r3_ccby_wtb_cr = r(lb_crude)
cc cv ev, by(g) tb woolf
scalar r3_ccby_tbw_mh = r(lb_or)
scalar r3_ccby_tbw_cr = r(lb_crude)
cs cv ev, by(g) or woolf tb
scalar r3_csorby_wtb_mh = r(lb_or)
scalar r3_csorby_wtb_cr = r(lb_crude)
cs cv ev, by(g) or tb woolf
scalar r3_csorby_tbw_mh = r(lb_or)
scalar r3_csorby_tbw_cr = r(lb_crude)
capture cs cv ev, woolf
scalar r3_cs_woolf_rc = _rc
capture cs cv ev, by(g) woolf
scalar r3_csby_woolf_rc = _rc

* Stratified zero-margin crude OR CI
clear
input byte g byte cv byte ev int w
1 1 1 5
1 1 0 5
2 1 1 5
2 1 0 5
end
cc cv ev [fw=w], by(g)
scalar r3_cczm_cr_lb = r(lb_crude)
cc cv ev [fw=w], by(g) woolf
scalar r3_cczm_w_miss = missing(r(lb_crude))
cs cv ev [fw=w], by(g) or
scalar r3_cszm_cr_lb = r(lb_crude)
cs cv ev [fw=w], by(g) or woolf
scalar r3_cszm_w_miss = missing(r(lb_crude))

* P2-1: by(var, missing) keeps extended missing values (. vs .a) in distinct strata
clear
set obs 60
gen byte cv = mod(_n, 3) == 0
gen byte ev = mod(_n + int(_n/7), 2) == 0
gen double gm = cond(_n <= 20, 1, cond(_n <= 40, ., .a))
cc cv ev, by(gm, missing)
scalar r3_extm_cc_df = r(df)
scalar r3_extm_cc_chi2 = r(chi2)
scalar r3_extm_cc_chi2p = r(chi2_p)
cs cv ev, by(gm, missing)
scalar r3_extm_cs_df = r(df)
scalar r3_extm_cs_rr = r(rr)
scalar r3_extm_cs_chi2mh = r(chi2_mh)

* P2-2: Counts > i32::MAX accepted on csi & non-exact cci, rejected r(19) only on exact cci
capture csi 2147483648 10 20 30
scalar r3_big_csi_rc = _rc
scalar r3_big_csi_rd = r(rd)
scalar r3_big_csi_rr = r(rr)
capture csi 999999999999999999999 10 20 30
scalar r3_huge_csi_rc = _rc
scalar r3_huge_csi_rd = r(rd)
capture cci 2147483648 10 20 30, woolf
scalar r3_big_cciw_rc = _rc
scalar r3_big_cciw_or = r(or)
scalar r3_big_cciw_lb = r(lb_or)
capture cci 2147483648 10 20 30, tb
scalar r3_big_ccitb_rc = _rc
capture cci 2147483648 10 20 30, cornfield
scalar r3_big_ccicf_rc = _rc
capture cci 2147483648 10 20 30, exact woolf
scalar r3_big_cciexw_rc = _rc
capture cci 2147483648 10 20 30, exact
scalar r3_big_cciex_rc = _rc
capture cci 999999999999999999999 10 20 30, woolf
scalar r3_huge_cciw_rc = _rc

* P2-3: _diparm multi-eq zero-deriv -> r(se)=. & outer-quoted single-expression f()/d()
capture program drop _m12_r3_er
program define _m12_r3_er, eclass
    matrix b = (0, 0.5, 0)
    matrix colnames b = eq0:_cons eq1:_cons eqz:_cons
    matrix V = (0.04, 0, 0 \ 0, 0.04, 0 \ 0, 0, 0.09)
    matrix rownames V = eq0:_cons eq1:_cons eqz:_cons
    matrix colnames V = eq0:_cons eq1:_cons eqz:_cons
    ereturn post b V
end
_m12_r3_er
_diparm eq0 eqz, f(@1*@2) d(@2 @1)
scalar r3_dip_m2z0_est = r(est)
scalar r3_dip_m2z0_se_miss = missing(r(se))
scalar r3_dip_m2z0_lb_miss = missing(r(lb))
capture _diparm eq1, f("@") d("1")
scalar r3_dip_q1_rc = _rc
scalar r3_dip_q1_est = r(est)
scalar r3_dip_q1_se = r(se)
capture _diparm eq1, f("1 + @") d("1 + 0")
scalar r3_dip_qsp_rc = _rc
scalar r3_dip_qsp_est = r(est)
capture _diparm eq0 eq1, f("@1 + @2") d("1 1")
scalar r3_dip_q2_rc = _rc
scalar r3_dip_q2_se = r(se)
capture _diparm eq0 eq1, f("@1+@2") d("@2+1" "@1")
scalar r3_dip_q2sep_rc = _rc
scalar r3_dip_q2sep_se = r(se)
capture _diparm eq0 eq1, f(@1+@2) d((@2 + 1) @1)
scalar r3_dip_m2par_rc = _rc

* P2-4: power r(direction) set iff solving for effect size across all 4 methods
power twomeans 0 0.5, n(40) notable
scalar r3_dir_2m_p = ("`r(direction)'" == "")
power twomeans 0, diff(0.5) n(40) notable
scalar r3_dir_2m_d = ("`r(direction)'" == "")
power twomeans 0, n(40) power(0.8) notable
scalar r3_dir_2m_eu = ("`r(direction)'" == "upper")
power twomeans 0, n(40) power(0.8) direction(lower) notable
scalar r3_dir_2m_el = ("`r(direction)'" == "lower")
power twomeans 0, n(40 1) power(0.8) direction(lower) notable
scalar r3_dir_2m_em = ("`r(direction)'" == "lower")
power onemean 0 0.5, n(40) notable
scalar r3_dir_1m_p = ("`r(direction)'" == "")
power onemean 0, n(40) power(0.8) notable
scalar r3_dir_1m_eu = ("`r(direction)'" == "upper")
power onemean 0, n(40) power(0.8) direction(lower) notable
scalar r3_dir_1m_el = ("`r(direction)'" == "lower")
power oneproportion 0.3 0.5, n(40) notable
scalar r3_dir_1p_p = ("`r(direction)'" == "")
power oneproportion 0.3, n(40) power(0.8) notable
scalar r3_dir_1p_eu = ("`r(direction)'" == "upper")
power oneproportion 0.3, n(40) power(0.8) direction(lower) notable
scalar r3_dir_1p_el = ("`r(direction)'" == "lower")
power twoproportions 0.3 0.5, n(40) notable
scalar r3_dir_2p_p = ("`r(direction)'" == "")
power twoproportions 0.3, n(40) power(0.8) notable
scalar r3_dir_2p_eu = ("`r(direction)'" == "upper")
"#;
    // Stratified `cc, by()` / `cs, by()` in Stata accumulate stratum intermediates in 32-bit
    // `float` (~1.2e-7 eps), while Rustata uses exact `f64`; 5e-7 covers float32 rounding.
    let case = DiffCase::new("wave2d_m12_r3_closure", script)
        .tolerances(5e-7, 5e-7)
        .require_scalars([
            scalar_key::scalar("r3_cc_a0_df_miss"),
            scalar_key::scalar("r3_cc_a0_cp_miss"),
            scalar_key::scalar("r3_cs_a0_df"),
            scalar_key::scalar("r3_cs_a0_chi2"),
            scalar_key::scalar("r3_csor_a0_df"),
            scalar_key::scalar("r3_csor_a0_chi2"),
            scalar_key::scalar("r3_cc_cd0_df_miss"),
            scalar_key::scalar("r3_cs_cd0_df"),
            scalar_key::scalar("r3_cs_cd0_chi2"),
            scalar_key::scalar("r3_csor_cd0_df"),
            scalar_key::scalar("r3_csor_cd0_chi2"),
            scalar_key::scalar("r3_cc_d0_df_miss"),
            scalar_key::scalar("r3_cs_d0_df"),
            scalar_key::scalar("r3_cs_d0_chi2"),
            scalar_key::scalar("r3_csor_d0_df"),
            scalar_key::scalar("r3_csor_d0_chi2"),
            scalar_key::scalar("r3_cs_ac0_df"),
            scalar_key::scalar("r3_cs_ac0_chi2"),
            scalar_key::scalar("r3_csor_ac0_df"),
            scalar_key::scalar("r3_csor_ac0_chi2"),
            scalar_key::scalar("r3_cs_2a0_df"),
            scalar_key::scalar("r3_cs_2a0_chi2"),
            scalar_key::scalar("r3_csor_2a0_df"),
            scalar_key::scalar("r3_csor_2a0_chi2"),
            scalar_key::scalar("r3_cci_zm_w_miss"),
            scalar_key::scalar("r3_cci_zm_tb_miss"),
            scalar_key::scalar("r3_csi_zm_w_miss"),
            scalar_key::scalar("r3_csi_zm_tb_miss"),
            scalar_key::scalar("r3_cci_w_cf_lb"),
            scalar_key::scalar("r3_cci_w_tb_lb"),
            scalar_key::scalar("r3_cci_tb_w_lb"),
            scalar_key::scalar("r3_cci_tb_cf_lb"),
            scalar_key::scalar("r3_cci_cf_tb_lb"),
            scalar_key::scalar("r3_cci_ex_w_lb"),
            scalar_key::scalar("r3_cci_ex_w_pe"),
            scalar_key::scalar("r3_cci_ex_tb_lb"),
            scalar_key::scalar("r3_csi_owtb_or"),
            scalar_key::scalar("r3_csi_owtb_rd"),
            scalar_key::scalar("r3_csi_owtb_rr"),
            scalar_key::scalar("r3_csi_otbw_or"),
            scalar_key::scalar("r3_csi_otbw_rd"),
            scalar_key::scalar("r3_ccby_wtb_mh"),
            scalar_key::scalar("r3_ccby_wtb_cr"),
            scalar_key::scalar("r3_ccby_tbw_mh"),
            scalar_key::scalar("r3_ccby_tbw_cr"),
            scalar_key::scalar("r3_csorby_wtb_mh"),
            scalar_key::scalar("r3_csorby_wtb_cr"),
            scalar_key::scalar("r3_csorby_tbw_mh"),
            scalar_key::scalar("r3_csorby_tbw_cr"),
            scalar_key::scalar("r3_cs_woolf_rc"),
            scalar_key::scalar("r3_csby_woolf_rc"),
            scalar_key::scalar("r3_cczm_cr_lb"),
            scalar_key::scalar("r3_cczm_w_miss"),
            scalar_key::scalar("r3_cszm_cr_lb"),
            scalar_key::scalar("r3_cszm_w_miss"),
            scalar_key::scalar("r3_extm_cc_df"),
            scalar_key::scalar("r3_extm_cc_chi2"),
            scalar_key::scalar("r3_extm_cc_chi2p"),
            scalar_key::scalar("r3_extm_cs_df"),
            scalar_key::scalar("r3_extm_cs_rr"),
            scalar_key::scalar("r3_extm_cs_chi2mh"),
            scalar_key::scalar("r3_big_csi_rc"),
            scalar_key::scalar("r3_big_csi_rd"),
            scalar_key::scalar("r3_big_csi_rr"),
            scalar_key::scalar("r3_huge_csi_rc"),
            scalar_key::scalar("r3_huge_csi_rd"),
            scalar_key::scalar("r3_big_cciw_rc"),
            scalar_key::scalar("r3_big_cciw_or"),
            scalar_key::scalar("r3_big_cciw_lb"),
            scalar_key::scalar("r3_big_ccitb_rc"),
            scalar_key::scalar("r3_big_ccicf_rc"),
            scalar_key::scalar("r3_big_cciexw_rc"),
            scalar_key::scalar("r3_big_cciex_rc"),
            scalar_key::scalar("r3_huge_cciw_rc"),
            scalar_key::scalar("r3_dip_m2z0_est"),
            scalar_key::scalar("r3_dip_m2z0_se_miss"),
            scalar_key::scalar("r3_dip_m2z0_lb_miss"),
            scalar_key::scalar("r3_dip_q1_rc"),
            scalar_key::scalar("r3_dip_q1_est"),
            scalar_key::scalar("r3_dip_q1_se"),
            scalar_key::scalar("r3_dip_qsp_rc"),
            scalar_key::scalar("r3_dip_qsp_est"),
            scalar_key::scalar("r3_dip_q2_rc"),
            scalar_key::scalar("r3_dip_q2_se"),
            scalar_key::scalar("r3_dip_q2sep_rc"),
            scalar_key::scalar("r3_dip_q2sep_se"),
            scalar_key::scalar("r3_dip_m2par_rc"),
            scalar_key::scalar("r3_dir_2m_p"),
            scalar_key::scalar("r3_dir_2m_d"),
            scalar_key::scalar("r3_dir_2m_eu"),
            scalar_key::scalar("r3_dir_2m_el"),
            scalar_key::scalar("r3_dir_2m_em"),
            scalar_key::scalar("r3_dir_1m_p"),
            scalar_key::scalar("r3_dir_1m_eu"),
            scalar_key::scalar("r3_dir_1m_el"),
            scalar_key::scalar("r3_dir_1p_p"),
            scalar_key::scalar("r3_dir_1p_eu"),
            scalar_key::scalar("r3_dir_1p_el"),
            scalar_key::scalar("r3_dir_2p_p"),
            scalar_key::scalar("r3_dir_2p_eu"),
        ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m12_r4_closure_parity() {
    // Live StataNow/SE 19.5 closure assertions for findings (P1-1 huge guard, P1-2
    // Tarone auto-fallback & degenerate BD/Tarone, P2-1 zero-cell > i32::MAX cci, P2-2 abbrevs
    // & cc, by() exact r(p1_exact)).
    let script = r#"
clear all

* P1-1: Huge counts > 2^53 where a + b == a must yield lb_or=. ub_or=. (no false lb_or=0)
cci 999999999999999999999 10 20 30, cornfield
scalar r4_cf_huge_lb_miss = missing(r(lb_or))
scalar r4_cf_huge_ub_miss = missing(r(ub_or))
csi 999999999999999999999 10 20 30, or
scalar r4_cs_huge_lb_miss = missing(r(lb_or))
scalar r4_cs_huge_ub_miss = missing(r(ub_or))
cci 999999999999999999999 0 20 30
scalar r4_cf0_huge_lb_miss = missing(r(lb_or))
scalar r4_cf0_huge_ub_miss = missing(r(ub_or))

* P2-1: Zero-cell cci with count > i32::MAX falls back to Cornfield at rc = 0
capture cci 2147483648 0 20 30
scalar r4_cci_zbig1_rc = _rc
scalar r4_cci_zbig1_ub_miss = missing(r(ub_or))
capture cci 2147483648 0 20 30, exact
scalar r4_cci_zbig2_rc = _rc
capture cci 0 2147483648 20 30
scalar r4_cci_zbig3_rc = _rc
scalar r4_cci_zbig3_lb = r(lb_or)
capture cci 10 20 2147483648 0, exact
scalar r4_cci_zbig4_rc = _rc
capture cci 2147483648 20 0 0, exact
scalar r4_cci_zbig5_rc = _rc
scalar r4_cci_zbig5_lb = r(lb_or)

* P1-2: cc, by() automatic Tarone fallback on zero cells, nohom suppression, degenerate or_mh
clear
input byte g byte cv byte ev int w
1 1 1 8
1 1 0 2
1 0 1 2
1 0 0 8
2 1 1 3
2 1 0 7
2 0 1 7
2 0 0 3
3 1 0 5
3 0 1 5
3 0 0 5
end
cc cv ev [fw=w], by(g)
scalar r4_ccz_df_miss = missing(r(df))
scalar r4_ccz_c2p_miss = missing(r(chi2_p))
scalar r4_ccz_dft = r(df_t)
scalar r4_ccz_c2t = r(chi2_t)
cc cv ev [fw=w], by(g) bd
scalar r4_ccz_bd_dft = r(df_t)
scalar r4_ccz_bd_c2t = r(chi2_t)
scalar r4_ccz_bd_dfbd = r(df_bd)
scalar r4_ccz_bd_c2bd = r(chi2_bd)
cc cv ev [fw=w], by(g) nohom
scalar r4_ccz_nh_dft_miss = missing(r(df_t))
scalar r4_ccz_nh_c2t_miss = missing(r(chi2_t))
cc cv ev [fw=w], by(g) nohom bd
scalar r4_ccz_nhbd_dfbd_miss = missing(r(df_bd))
cc cv ev [fw=w], by(g) exact
scalar r4_ccz_ex_p1 = r(p1_exact)
scalar r4_ccz_ex_pe_miss = missing(r(p_exact))
scalar r4_ccz_ex_c2 = r(chi2)

* All-positive strata with exact & nohom & or_mh == 1
clear
input byte g byte cv byte ev int w
1 1 1 8
1 1 0 2
1 0 1 2
1 0 0 8
2 1 1 3
2 1 0 7
2 0 1 7
2 0 0 3
end
cc cv ev [fw=w], by(g) exact
scalar r4_ccpos_ex_p1 = r(p1_exact)
scalar r4_ccpos_ex_dft_miss = missing(r(df_t))
cc cv ev [fw=w], by(g) nohom
scalar r4_ccpos_nh_df_miss = missing(r(df))

clear
input byte g byte cv byte ev int w
1 1 1 8
1 1 0 2
1 0 1 2
1 0 0 8
2 1 1 2
2 1 0 8
2 0 1 8
2 0 0 2
end
cc cv ev [fw=w], by(g) bd tarone
scalar r4_or1_pos_df = r(df)
scalar r4_or1_pos_c2p = r(chi2_p)
scalar r4_or1_pos_dft = r(df_t)
scalar r4_or1_pos_c2t_miss = missing(r(chi2_t))
scalar r4_or1_pos_dfbd = r(df_bd)
scalar r4_or1_pos_c2bd = r(chi2_bd)

* Complementary zero-cell or_mh == 1, or_mh == 0, or_mh == .
clear
input byte g byte cv byte ev int w
1 1 0 5
1 0 1 5
1 0 0 5
2 1 1 5
2 0 1 5
2 0 0 5
end
cc cv ev [fw=w], by(g) bd
scalar r4_or1_z_dft = r(df_t)
scalar r4_or1_z_c2t_miss = missing(r(chi2_t))
scalar r4_or1_z_dfbd = r(df_bd)
scalar r4_or1_z_c2bd = r(chi2_bd)

clear
input byte g byte cv byte ev int w
1 1 0 5
1 0 1 5
1 0 0 5
2 1 0 4
2 0 1 6
2 0 0 4
end
cc cv ev [fw=w], by(g) bd
scalar r4_or0_z_dft = r(df_t)
scalar r4_or0_z_c2t_miss = missing(r(chi2_t))
scalar r4_or0_z_dfbd = r(df_bd)
scalar r4_or0_z_c2bd = r(chi2_bd)

clear
input byte g byte cv byte ev int w
1 1 1 5
1 1 0 5
2 1 1 4
2 1 0 6
end
cc cv ev [fw=w], by(g) bd
scalar r4_orm_z_dft = r(df_t)
scalar r4_orm_z_c2t_miss = missing(r(chi2_t))
scalar r4_orm_z_dfbd = r(df_bd)
scalar r4_orm_z_c2bd = r(chi2_bd)

* P2-2: Minimum option abbreviations (e, co, cor, c, chi2, crude, by(, mis))
capture cci 10 20 30 40, e
scalar r4_opt_cci_e_rc = _rc
scalar r4_opt_cci_e_pe = r(p_exact)
capture cci 10 20 30 40, co
scalar r4_opt_cci_co_rc = _rc
capture cci 10 20 30 40, c
scalar r4_opt_cci_c_rc = _rc
scalar r4_opt_cci_c_c2 = r(chi2)
capture cci 10 20 30 40, chi2
scalar r4_opt_cci_chi2_rc = _rc
capture csi 10 20 30 40, e
scalar r4_opt_csi_e_rc = _rc
scalar r4_opt_csi_e_pe = r(p_exact)
capture csi 10 20 30 40, c
scalar r4_opt_csi_c_rc = _rc

clear
set obs 20
gen byte cv = mod(_n, 3) == 0
gen byte ev = mod(_n, 2) == 0
gen byte g = cond(_n <= 10, 1, .)
capture cc cv ev, e
scalar r4_opt_cc_e_rc = _rc
capture cc cv ev, co
scalar r4_opt_cc_co_rc = _rc
capture cc cv ev, c
scalar r4_opt_cc_c_rc = _rc
capture cc cv ev, chi2
scalar r4_opt_cc_chi2_rc = _rc
capture cs cv ev, e
scalar r4_opt_cs_e_rc = _rc
capture cs cv ev, c
scalar r4_opt_cs_c_rc = _rc
capture cc cv ev, by(g, mis)
scalar r4_opt_cc_mis_rc = _rc
capture cc cv ev, by(g, mi)
scalar r4_opt_cc_mi_rc = _rc
capture cs cv ev, by(g, mis)
scalar r4_opt_cs_mis_rc = _rc
capture cs cv ev, by(g, mi)
scalar r4_opt_cs_mi_rc = _rc
"#;
    let case = DiffCase::new("wave2d_m12_r4_closure", script)
        .tolerances(5e-7, 5e-7)
        .require_scalars([
            scalar_key::scalar("r4_cf_huge_lb_miss"),
            scalar_key::scalar("r4_cf_huge_ub_miss"),
            scalar_key::scalar("r4_cs_huge_lb_miss"),
            scalar_key::scalar("r4_cs_huge_ub_miss"),
            scalar_key::scalar("r4_cf0_huge_lb_miss"),
            scalar_key::scalar("r4_cf0_huge_ub_miss"),
            scalar_key::scalar("r4_cci_zbig1_rc"),
            scalar_key::scalar("r4_cci_zbig1_ub_miss"),
            scalar_key::scalar("r4_cci_zbig2_rc"),
            scalar_key::scalar("r4_cci_zbig3_rc"),
            scalar_key::scalar("r4_cci_zbig3_lb"),
            scalar_key::scalar("r4_cci_zbig4_rc"),
            scalar_key::scalar("r4_cci_zbig5_rc"),
            scalar_key::scalar("r4_cci_zbig5_lb"),
            scalar_key::scalar("r4_ccz_df_miss"),
            scalar_key::scalar("r4_ccz_c2p_miss"),
            scalar_key::scalar("r4_ccz_dft"),
            scalar_key::scalar("r4_ccz_c2t"),
            scalar_key::scalar("r4_ccz_bd_dft"),
            scalar_key::scalar("r4_ccz_bd_c2t"),
            scalar_key::scalar("r4_ccz_bd_dfbd"),
            scalar_key::scalar("r4_ccz_bd_c2bd"),
            scalar_key::scalar("r4_ccz_nh_dft_miss"),
            scalar_key::scalar("r4_ccz_nh_c2t_miss"),
            scalar_key::scalar("r4_ccz_nhbd_dfbd_miss"),
            scalar_key::scalar("r4_ccz_ex_p1"),
            scalar_key::scalar("r4_ccz_ex_pe_miss"),
            scalar_key::scalar("r4_ccz_ex_c2"),
            scalar_key::scalar("r4_ccpos_ex_p1"),
            scalar_key::scalar("r4_ccpos_ex_dft_miss"),
            scalar_key::scalar("r4_ccpos_nh_df_miss"),
            scalar_key::scalar("r4_or1_pos_df"),
            scalar_key::scalar("r4_or1_pos_c2p"),
            scalar_key::scalar("r4_or1_pos_dft"),
            scalar_key::scalar("r4_or1_pos_c2t_miss"),
            scalar_key::scalar("r4_or1_pos_dfbd"),
            scalar_key::scalar("r4_or1_pos_c2bd"),
            scalar_key::scalar("r4_or1_z_dft"),
            scalar_key::scalar("r4_or1_z_c2t_miss"),
            scalar_key::scalar("r4_or1_z_dfbd"),
            scalar_key::scalar("r4_or1_z_c2bd"),
            scalar_key::scalar("r4_or0_z_dft"),
            scalar_key::scalar("r4_or0_z_c2t_miss"),
            scalar_key::scalar("r4_or0_z_dfbd"),
            scalar_key::scalar("r4_or0_z_c2bd"),
            scalar_key::scalar("r4_orm_z_dft"),
            scalar_key::scalar("r4_orm_z_c2t_miss"),
            scalar_key::scalar("r4_orm_z_dfbd"),
            scalar_key::scalar("r4_orm_z_c2bd"),
            scalar_key::scalar("r4_opt_cci_e_rc"),
            scalar_key::scalar("r4_opt_cci_e_pe"),
            scalar_key::scalar("r4_opt_cci_co_rc"),
            scalar_key::scalar("r4_opt_cci_c_rc"),
            scalar_key::scalar("r4_opt_cci_c_c2"),
            scalar_key::scalar("r4_opt_cci_chi2_rc"),
            scalar_key::scalar("r4_opt_csi_e_rc"),
            scalar_key::scalar("r4_opt_csi_e_pe"),
            scalar_key::scalar("r4_opt_csi_c_rc"),
            scalar_key::scalar("r4_opt_cc_e_rc"),
            scalar_key::scalar("r4_opt_cc_co_rc"),
            scalar_key::scalar("r4_opt_cc_c_rc"),
            scalar_key::scalar("r4_opt_cc_chi2_rc"),
            scalar_key::scalar("r4_opt_cs_e_rc"),
            scalar_key::scalar("r4_opt_cs_c_rc"),
            scalar_key::scalar("r4_opt_cc_mis_rc"),
            scalar_key::scalar("r4_opt_cc_mi_rc"),
            scalar_key::scalar("r4_opt_cs_mis_rc"),
            scalar_key::scalar("r4_opt_cs_mi_rc"),
        ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m12_r4_cornfield_small_cell_parity() {
    // Small-positive-cell Cornfield CIs: Stata's fixed-point stops at ~1e-3..4e-3
    // relative on small cells, while Rustata bisects the exact Cornfield equation to 1e-12.
    let script = r#"
clear all
cci 13 2 7 13, cornfield
scalar r4_cf1_lb = r(lb_or)
scalar r4_cf1_ub = r(ub_or)
scalar r4_cf1_uba = r(ub_afe)

csi 13 2 7 13, or
scalar r4_cs1_lb = r(lb_or)
scalar r4_cs1_ub = r(ub_or)

cci 2 13 13 7, cornfield
scalar r4_cf2_lb = r(lb_or)
scalar r4_cf2_ub = r(ub_or)
scalar r4_cf2_uba = r(ub_afe)

cci 1 1 1 1, cornfield
scalar r4_cf3_lb = r(lb_or)
scalar r4_cf3_ub = r(ub_or)

cci 2147483648 0 20 30
scalar r4_cf4_lb = r(lb_or)

cci 0 2147483648 20 30
scalar r4_cf5_ub = r(ub_or)

clear
input byte g byte cv byte ev int w
1 1 1 8
1 1 0 1
1 0 1 3
1 0 0 7
2 1 1 5
2 1 0 1
2 0 1 4
2 0 0 6
end
cs cv ev [fw=w], by(g) or
scalar r4_csby_lb_cr = r(lb_crude)
scalar r4_csby_ub_cr = r(ub_crude)
"#;
    let case = DiffCase::new("wave2d_m12_r4_cornfield_small_cell", script)
        .tolerances(5e-3, 5e-3)
        .require_scalars([
            scalar_key::scalar("r4_cf1_lb"),
            scalar_key::scalar("r4_cf1_ub"),
            scalar_key::scalar("r4_cf1_uba"),
            scalar_key::scalar("r4_cs1_lb"),
            scalar_key::scalar("r4_cs1_ub"),
            scalar_key::scalar("r4_cf2_lb"),
            scalar_key::scalar("r4_cf2_ub"),
            scalar_key::scalar("r4_cf2_uba"),
            scalar_key::scalar("r4_cf3_lb"),
            scalar_key::scalar("r4_cf3_ub"),
            scalar_key::scalar("r4_cf4_lb"),
            scalar_key::scalar("r4_cf5_ub"),
            scalar_key::scalar("r4_csby_lb_cr"),
            scalar_key::scalar("r4_csby_ub_cr"),
        ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m13_eststo_marginsplot_epi_cii_parity() {
    let script = r#"
clear all

* ============================================================================
* 1. bysort: eststo: e(_estimates_title) & missing-group / error parity
* ============================================================================
clear
set obs 40
gen int g = cond(_n <= 10, 1, cond(_n <= 20, 2, .))
label define glbl 1 "Group One" 2 "Group Two"
gen int gl = g
label values gl glbl
gen int gp = cond(_n <= 10, 1, cond(_n <= 20, 2, 3))
label define gpl 1 "One" 2 "Two"
label values gp gpl
gen str10 gs = cond(_n <= 10, "  hi  ", cond(_n <= 20, "lo", ""))
gen int g2 = mod(_n, 2)
gen double gf = cond(_n <= 10, 1.5, cond(_n <= 20, 2.25, 3))
format gf %9.2f
gen double x = _n
gen double y = 1 + 2*x + mod(_n*7, 5)
gen double y2 = cond(g == 2, ., y)
gen double gallm = .

eststo clear
bysort g: eststo: quietly reg y x
scalar m13_by_num_cnt = wordcount("$eststo")
estout using "_m13_t_num.txt", replace mlabels(, titles)
file open fh using "_m13_t_num.txt", read
file read fh line
file close fh
scalar m13_by_num_hdr_ok = (strtrim(`"`line'"') == char(9) + "1" + char(9) + "2")

eststo clear
bysort gl: eststo: quietly reg y x
estout using "_m13_t_lbl.txt", replace mlabels(, titles)
file open fh using "_m13_t_lbl.txt", read
file read fh line
file close fh
scalar m13_by_lbl_hdr_ok = (strtrim(`"`line'"') == char(9) + "Group One" + char(9) + "Group Two")

eststo clear
bysort gp: eststo: quietly reg y x
estout using "_m13_t_gp.txt", replace mlabels(, titles)
file open fh using "_m13_t_gp.txt", read
file read fh line
file close fh
scalar m13_by_gp_hdr_ok = (strtrim(`"`line'"') == char(9) + "One" + char(9) + "Two" + char(9) + "3")

eststo clear
bysort gs: eststo: quietly reg y x
scalar m13_by_str_cnt = wordcount("$eststo")
estout using "_m13_t_str.txt", replace mlabels(, titles)
file open fh using "_m13_t_str.txt", read
file read fh line
file close fh
scalar m13_by_str_hdr_ok = (strtrim(`"`line'"') == char(9) + "hi" + char(9) + "lo")

eststo clear
bysort g g2: eststo: quietly reg y x
scalar m13_by_2v_cnt = wordcount("$eststo")
estout using "_m13_t_2v.txt", replace mlabels(, titles)
file open fh using "_m13_t_2v.txt", read
file read fh line
file close fh
scalar m13_by_2v_hdr_ok = (strtrim(`"`line'"') == char(9) + "1 0" + char(9) + "1 1" + char(9) + "2 0" + char(9) + "2 1")

eststo clear
bysort gf: eststo: quietly reg y x
estout using "_m13_t_gf.txt", replace mlabels(, titles)
file open fh using "_m13_t_gf.txt", read
file read fh line
file close fh
scalar m13_by_gf_hdr_ok = (strtrim(`"`line'"') == char(9) + "1.5" + char(9) + "2.25" + char(9) + "3")

eststo clear
bysort gl (x): eststo: quietly reg y x
estout using "_m13_t_so.txt", replace mlabels(, titles)
file open fh using "_m13_t_so.txt", read
file read fh line
file close fh
scalar m13_by_so_hdr_ok = (strtrim(`"`line'"') == char(9) + "Group One" + char(9) + "Group Two")

eststo clear
bysort gl: eststo, title("Custom"): quietly reg y x
estout using "_m13_t_cu.txt", replace mlabels(, titles)
file open fh using "_m13_t_cu.txt", read
file read fh line
file close fh
scalar m13_by_cu_hdr_ok = (strtrim(`"`line'"') == char(9) + "Custom" + char(9) + "Custom")

eststo clear
bysort gl: eststo m: quietly reg y x
scalar m13_by_named_cnt = wordcount("$eststo")
estout using "_m13_t_nm.txt", replace mlabels(, titles)
file open fh using "_m13_t_nm.txt", read
file read fh line
file close fh
scalar m13_by_nm_hdr_ok = (strtrim(`"`line'"') == char(9) + "Group Two")

eststo clear
bysort g: eststo: quietly reg y2 x
scalar m13_by_missy_cnt = wordcount("$eststo")

eststo clear
bysort gallm: eststo: quietly reg y x
scalar m13_by_allm_cnt = wordcount("$eststo")

capture bysort gp: eststo
scalar m13_by_nocolon_rc = _rc
capture bysort gp: eststo clear
scalar m13_by_clear_rc = _rc
capture bysort g: eststo, notitle: quietly reg y x
scalar m13_by_notitle_rc = _rc

clear
set obs 30
gen str5 sws = cond(_n <= 10, "   ", cond(_n <= 20, "a", ""))
gen double gn = cond(_n <= 15, -2, 100000000)
label define gnl -2 "Neg Two"
label values gn gnl
gen double x = _n
gen double y = 1 + 2*x + mod(_n*3, 5)
eststo clear
bysort sws: eststo: quietly reg y x
estout using "_m13_t_ws.txt", replace mlabels(, titles)
file open fh using "_m13_t_ws.txt", read
file read fh line
file close fh
scalar m13_by_ws_hdr_ok = (strtrim(`"`line'"') == char(9) + "1" + char(9) + "a")
eststo clear
bysort gn: eststo: quietly reg y x
estout using "_m13_t_neg.txt", replace mlabels(, titles)
file open fh using "_m13_t_neg.txt", read
file read fh line
file close fh
scalar m13_by_neg_hdr_ok = (strtrim(`"`line'"') == char(9) + "Neg Two" + char(9) + "100000000")

* ============================================================================
* 2. marginsplot accepting cmd == "margins" || cmd2 == "margins" (contrast / pwcompare / post)
* ============================================================================
clear
set obs 60
gen byte g = mod(_n, 3) + 1
gen byte h = mod(_n, 2)
gen double x = _n / 10
gen double y = 1 + 2*x + 3*(g==2) - (h==1) + mod(_n*7, 5)
quietly reg y i.g##i.h c.x

quietly margins g
capture marginsplot, nodraw
scalar m13_mp_plain_rc = _rc

quietly margins r.g
capture marginsplot, nodraw
scalar m13_mp_rg_rc = _rc
capture marginsplot, xdimension(g) nodraw
scalar m13_mp_rg_xdim_rc = _rc

quietly margins g, contrast
capture marginsplot, nodraw
scalar m13_mp_con_rc = _rc

quietly margins g, contrast post
quietly summarize y
capture marginsplot, nodraw
scalar m13_mp_con_post_rc = _rc

quietly reg y i.g##i.h c.x
quietly margins g, pwcompare
capture marginsplot, nodraw
scalar m13_mp_pw_rc = _rc

quietly margins g, pwcompare post
quietly summarize y
capture marginsplot, nodraw
scalar m13_mp_pw_post_rc = _rc

quietly reg y i.g##i.h c.x
quietly margins r.g, dydx(x)
capture marginsplot, nodraw
scalar m13_mp_rg_dydx_rc = _rc

quietly margins g, at(x=(1 2 3)) contrast(atcontrast(r))
capture marginsplot, nodraw
scalar m13_mp_atcon_rc = _rc

quietly margins g, at(x=(1 2 3)) contrast(atcontrast(a))
capture marginsplot, nodraw
scalar m13_mp_ag_rc = _rc

quietly margins g, at(x=(1 2 3)) contrast(atcontrast(ar))
capture marginsplot, nodraw
scalar m13_mp_arg_rc = _rc

program define _m13_fake_contrast, rclass
    return local cmd "contrast"
end
quietly reg y i.g##i.h c.x
_m13_fake_contrast
capture marginsplot, nodraw
scalar m13_mp_plain_con_rc = _rc
program drop _m13_fake_contrast

* ============================================================================
* 3. Carbon R4 P2/P3 epi polish: nohom/nocrude suppression, min-abbrevs, huge b/c/d Cornfield
* ============================================================================
clear
set obs 40
gen byte cv = mod(_n, 3) == 0
gen byte ev = mod(_n, 2) == 0
gen byte g = cond(_n <= 20, 1, 2)

cc cv ev, by(g) nocrude
scalar m13_cc_nc_cr_miss = missing(r(crude))
scalar m13_cc_nc_lbcr_miss = missing(r(lb_crude))
scalar m13_cc_nc_afp_miss = missing(r(afp))
scalar m13_cc_nc_df = r(df)

cc cv ev, by(g) noc
scalar m13_cc_noc_cr_miss = missing(r(crude))
cc cv ev, by(g) t
scalar m13_cc_t_dft = r(df_t)
cc cv ev, by(g) ta
scalar m13_cc_ta_dft = r(df_t)
cc cv ev, by(g) noh
scalar m13_cc_noh_df_miss = missing(r(df))
capture cc cv ev, by(g) no
scalar m13_cc_no_rc = _rc

cs cv ev, by(g) nohom
scalar m13_cs_nh_df_miss = missing(r(df))
scalar m13_cs_nh_c2_miss = missing(r(chi2_mh))
cs cv ev, by(g) noh
scalar m13_cs_noh_df_miss = missing(r(df))
cs cv ev, by(g) nocrude
scalar m13_cs_nc_cr_miss = missing(r(crude))
scalar m13_cs_nc_afp_miss = missing(r(afp))
scalar m13_cs_nc_df = r(df)
cs cv ev, by(g) noc
scalar m13_cs_noc_cr_miss = missing(r(crude))
cs cv ev, by(g) or nohom
scalar m13_csor_nh_df_miss = missing(r(df))
scalar m13_csor_nh_c2_miss = missing(r(chi2_mh))
cs cv ev, by(g) or nocrude
scalar m13_csor_nc_cr_miss = missing(r(crude))
scalar m13_csor_nc_afp_miss = missing(r(afp))

capture cci 10 20 30 40, t
scalar m13_cci_t_rc = _rc
capture cci 10 20 30 40, b
scalar m13_cci_b_rc = _rc
capture cci 10 20 30 40, noh
scalar m13_cci_noh_rc = _rc
capture cci 10 20 30 40, noc
scalar m13_cci_noc_rc = _rc
capture cci 10 20 30 40, no
scalar m13_cci_no_rc = _rc
capture cci 10 20 30 40, cr
scalar m13_cci_cr_rc = _rc

cci 10 999999999999999999999 20 30, cornfield
scalar m13_cf_bigb_lb = r(lb_or) * 1e21
scalar m13_cf_bigb_ub = r(ub_or) * 1e20
cci 10 20 10000000000000000 30, cornfield
scalar m13_cf_bigc_lb = r(lb_or) * 1e16
scalar m13_cf_bigc_ub = r(ub_or) * 1e15
cci 10 20 30 999999999999999999999, cornfield
scalar m13_cf_bigd_lb = r(lb_or) / 1e18
scalar m13_cf_bigd_ub = r(ub_or) / 1e19

* ============================================================================
* 4. Official `cii` (`means`, `proportions`, `variances`, legacy v13, errors)
* ============================================================================
cii means 100 5.5 2.1
scalar m13_cii_m_n = r(N)
scalar m13_cii_m_mean = r(mean)
scalar m13_cii_m_se = r(se)
scalar m13_cii_m_lb = r(lb)
scalar m13_cii_m_ub = r(ub)
scalar m13_cii_m_lvl = r(level)

cii mean 100 5.5 2.1, l(90)
scalar m13_cii_m90_lb = r(lb)
scalar m13_cii_m90_ub = r(ub)
scalar m13_cii_m90_lvl = r(level)

set level 90
cii means 100 5.5 2.1
scalar m13_cii_setl_lvl = r(level)
scalar m13_cii_setl_lb = r(lb)
set level 95

cii means 1 5.5 2.1
scalar m13_cii_m1_se = r(se)
scalar m13_cii_m1_lb_miss = missing(r(lb))
scalar m13_cii_m1_ub_miss = missing(r(ub))

cii means 100 20, poisson
scalar m13_cii_p_n = r(N)
scalar m13_cii_p_mean = r(mean)
scalar m13_cii_p_se = r(se)
scalar m13_cii_p_lb = r(lb)
scalar m13_cii_p_ub = r(ub)

cii means 100.5 20, p
scalar m13_cii_pf_n = r(N)
scalar m13_cii_pf_lb = r(lb)
scalar m13_cii_pf_ub = r(ub)

cii means 20 0, poisson
scalar m13_cii_p0_lb = r(lb)
scalar m13_cii_p0_ub = r(ub)

cii proportions 100 25
scalar m13_cii_pr_mean = r(mean)
scalar m13_cii_pr_prop = r(proportion)
scalar m13_cii_pr_se = r(se)
scalar m13_cii_pr_ex_lb = r(lb)
scalar m13_cii_pr_ex_ub = r(ub)

cii prop 100 25, exa
scalar m13_cii_pr_exa_lb = r(lb)

cii proportions 100 25, wald
scalar m13_cii_pr_wa_lb = r(lb)
scalar m13_cii_pr_wa_ub = r(ub)

cii proportions 100 25, wilson
scalar m13_cii_pr_wi_lb = r(lb)
scalar m13_cii_pr_wi_ub = r(ub)

cii proportions 100 25, a
scalar m13_cii_pr_ag_lb = r(lb)
scalar m13_cii_pr_ag_ub = r(ub)

cii proportions 100 25, j
scalar m13_cii_pr_jf_lb = r(lb)
scalar m13_cii_pr_jf_ub = r(ub)

cii proportions 100 0
scalar m13_cii_pr0_lb = r(lb)
scalar m13_cii_pr0_ub = r(ub)
cii proportions 100 100
scalar m13_cii_pr100_lb = r(lb)
scalar m13_cii_pr100_ub = r(ub)
cii proportions 100 1, wald
scalar m13_cii_pr1_wa_lb = r(lb)
cii proportions 100 99, agresti
scalar m13_cii_pr99_ag_ub = r(ub)
cii proportions 100 .253
scalar m13_cii_pr_dec1_p = r(proportion)
cii proportions 100 .255
scalar m13_cii_pr_dec2_p = r(proportion)
cii proportions 100 1.0
scalar m13_cii_pr_10_p = r(proportion)
cii proportions 1 1
scalar m13_cii_pr11_lb = r(lb)
cii proportions 1 0
scalar m13_cii_pr10_ub = r(ub)

cii variances 25 2.5
scalar m13_cii_v_n = r(N)
scalar m13_cii_v_var = r(Var)
scalar m13_cii_v_sd_miss = missing(r(sd))
scalar m13_cii_v_lb = r(lb)
scalar m13_cii_v_ub = r(ub)

cii var 25 2.5, sd l(90)
scalar m13_cii_vsd_sd = r(sd)
scalar m13_cii_vsd_var = r(Var)
scalar m13_cii_vsd_lb = r(lb)
scalar m13_cii_vsd_ub = r(ub)

version 13: cii 100 5.5 2.1
scalar m13_cii_v13_m_lb = r(lb)
version 13: cii 100 25
scalar m13_cii_v13_b_mean = r(mean)
scalar m13_cii_v13_b_prop_miss = missing(r(proportion))
scalar m13_cii_v13_b_lb = r(lb)
version 13: cii 100 25, wald
scalar m13_cii_v13_w_lb = r(lb)
version 13: cii 100 25, poisson
scalar m13_cii_v13_p_lb = r(lb)
scalar m13_cii_v13_lvl_miss = missing(r(level))
version 13: cii 100 25, w
scalar m13_cii_v13_wil_lb = r(lb)
version 13: cii 100 25, wal
scalar m13_cii_v13_wal_lb = r(lb)
version 13: cii 100 25, binomial poisson
scalar m13_cii_v13_bp_lb = r(lb)

cii means 100 5.5 2.1, normal
scalar m13_cii_norm_lb = r(lb)
cii proportions 100 0, jeffreys
scalar m13_cii_jf0_ub = r(ub)
cii proportions 100 100, jeffreys
scalar m13_cii_jf100_lb = r(lb)

* Error codes, r() clearing on failure, duplicate options & dispatch hygiene
cii means 100 5.5 2.1
capture cii means 100 5.5 0
scalar m13_cii_fail_r_clear = missing(r(N))
capture cii means 100 20, normal poisson
scalar m13_cii_np_rc = _rc
capture cii means 100 20, poisson poisson
scalar m13_cii_dup_p_rc = _rc
capture cii means 100 5.5 2.1, level(90) level(95)
scalar m13_cii_dup_l_rc = _rc
capture cii variances 25 2.5, sd sd
scalar m13_cii_dup_sd_rc = _rc
capture cii proportions 100 25, exact exact
scalar m13_cii_dup_ex_rc = _rc
capture cii 100 5.5 2.1
scalar m13_cii_nosub_rc = _rc
capture cii mea 100 5.5 2.1
scalar m13_cii_mea_rc = _rc
capture cii pro 100 25
scalar m13_cii_pro_rc = _rc
capture cii va 25 2.5
scalar m13_cii_va_rc = _rc
capture cii means 10 5.5 0
scalar m13_cii_sd0_rc = _rc
capture cii means 100.5 5.5 2.1
scalar m13_cii_nfrac_rc = _rc
capture cii proportions 100 1.5
scalar m13_cii_sfrac_rc = _rc
capture cii proportions 100 101
scalar m13_cii_sover_rc = _rc
capture cii proportions 100 25, ex
scalar m13_cii_ex_rc = _rc
capture cii proportions 100 25, wal
scalar m13_cii_wal_rc = _rc
capture cii proportions 100 25, wald wilson
scalar m13_cii_2meth_rc = _rc
capture cii variances 1 2.5
scalar m13_cii_v1_rc = _rc
capture cii variances 25 2.5, bonett
scalar m13_cii_bon_rc = _rc
capture cii variances 25 2.5, s
scalar m13_cii_s_rc = _rc
capture cii means 100 5.5 2.1, level(9)
scalar m13_cii_lvl9_rc = _rc
capture CII means 100 5.5 2.1
scalar m13_cii_upper_rc = _rc
capture bysort g: cii means 10 5 1
scalar m13_cii_by_rc = _rc
unabcmd cii
scalar m13_unab_cii_ok = (r(cmd) == "cii")

capture program drop cii
program define cii, rclass
    return scalar custom = 77
end
cii means 100 5.5 2.1
scalar m13_cii_shadow = r(custom)
program drop cii
"#;
    let case = DiffCase::new("wave2d_m13_eststo_marginsplot_epi_cii", script)
        .with_reference_ssc_packages(["estout"])
        .tolerances(2e-3, 1e-6)
        .require_scalars([
            scalar_key::scalar("m13_by_num_cnt"),
            scalar_key::scalar("m13_by_num_hdr_ok"),
            scalar_key::scalar("m13_by_lbl_hdr_ok"),
            scalar_key::scalar("m13_by_gp_hdr_ok"),
            scalar_key::scalar("m13_by_str_cnt"),
            scalar_key::scalar("m13_by_str_hdr_ok"),
            scalar_key::scalar("m13_by_2v_cnt"),
            scalar_key::scalar("m13_by_2v_hdr_ok"),
            scalar_key::scalar("m13_by_gf_hdr_ok"),
            scalar_key::scalar("m13_by_so_hdr_ok"),
            scalar_key::scalar("m13_by_cu_hdr_ok"),
            scalar_key::scalar("m13_by_named_cnt"),
            scalar_key::scalar("m13_by_nm_hdr_ok"),
            scalar_key::scalar("m13_by_missy_cnt"),
            scalar_key::scalar("m13_by_allm_cnt"),
            scalar_key::scalar("m13_by_nocolon_rc"),
            scalar_key::scalar("m13_by_clear_rc"),
            scalar_key::scalar("m13_by_notitle_rc"),
            scalar_key::scalar("m13_by_ws_hdr_ok"),
            scalar_key::scalar("m13_by_neg_hdr_ok"),
            scalar_key::scalar("m13_mp_plain_rc"),
            scalar_key::scalar("m13_mp_rg_rc"),
            scalar_key::scalar("m13_mp_rg_xdim_rc"),
            scalar_key::scalar("m13_mp_con_rc"),
            scalar_key::scalar("m13_mp_con_post_rc"),
            scalar_key::scalar("m13_mp_pw_rc"),
            scalar_key::scalar("m13_mp_pw_post_rc"),
            scalar_key::scalar("m13_mp_rg_dydx_rc"),
            scalar_key::scalar("m13_mp_atcon_rc"),
            scalar_key::scalar("m13_mp_ag_rc"),
            scalar_key::scalar("m13_mp_arg_rc"),
            scalar_key::scalar("m13_mp_plain_con_rc"),
            scalar_key::scalar("m13_cc_nc_cr_miss"),
            scalar_key::scalar("m13_cc_nc_lbcr_miss"),
            scalar_key::scalar("m13_cc_nc_afp_miss"),
            scalar_key::scalar("m13_cc_nc_df"),
            scalar_key::scalar("m13_cc_noc_cr_miss"),
            scalar_key::scalar("m13_cc_t_dft"),
            scalar_key::scalar("m13_cc_ta_dft"),
            scalar_key::scalar("m13_cc_noh_df_miss"),
            scalar_key::scalar("m13_cc_no_rc"),
            scalar_key::scalar("m13_cs_nh_df_miss"),
            scalar_key::scalar("m13_cs_nh_c2_miss"),
            scalar_key::scalar("m13_cs_noh_df_miss"),
            scalar_key::scalar("m13_cs_nc_cr_miss"),
            scalar_key::scalar("m13_cs_nc_afp_miss"),
            scalar_key::scalar("m13_cs_nc_df"),
            scalar_key::scalar("m13_cs_noc_cr_miss"),
            scalar_key::scalar("m13_csor_nh_df_miss"),
            scalar_key::scalar("m13_csor_nh_c2_miss"),
            scalar_key::scalar("m13_csor_nc_cr_miss"),
            scalar_key::scalar("m13_csor_nc_afp_miss"),
            scalar_key::scalar("m13_cci_t_rc"),
            scalar_key::scalar("m13_cci_b_rc"),
            scalar_key::scalar("m13_cci_noh_rc"),
            scalar_key::scalar("m13_cci_noc_rc"),
            scalar_key::scalar("m13_cci_no_rc"),
            scalar_key::scalar("m13_cci_cr_rc"),
            scalar_key::scalar("m13_cf_bigb_lb"),
            scalar_key::scalar("m13_cf_bigb_ub"),
            scalar_key::scalar("m13_cf_bigc_lb"),
            scalar_key::scalar("m13_cf_bigc_ub"),
            scalar_key::scalar("m13_cf_bigd_lb"),
            scalar_key::scalar("m13_cf_bigd_ub"),
            scalar_key::scalar("m13_cii_m_n"),
            scalar_key::scalar("m13_cii_m_mean"),
            scalar_key::scalar("m13_cii_m_se"),
            scalar_key::scalar("m13_cii_m_lb"),
            scalar_key::scalar("m13_cii_m_ub"),
            scalar_key::scalar("m13_cii_m_lvl"),
            scalar_key::scalar("m13_cii_m90_lb"),
            scalar_key::scalar("m13_cii_m90_ub"),
            scalar_key::scalar("m13_cii_m90_lvl"),
            scalar_key::scalar("m13_cii_setl_lvl"),
            scalar_key::scalar("m13_cii_setl_lb"),
            scalar_key::scalar("m13_cii_m1_se"),
            scalar_key::scalar("m13_cii_m1_lb_miss"),
            scalar_key::scalar("m13_cii_m1_ub_miss"),
            scalar_key::scalar("m13_cii_p_n"),
            scalar_key::scalar("m13_cii_p_mean"),
            scalar_key::scalar("m13_cii_p_se"),
            scalar_key::scalar("m13_cii_p_lb"),
            scalar_key::scalar("m13_cii_p_ub"),
            scalar_key::scalar("m13_cii_pf_n"),
            scalar_key::scalar("m13_cii_pf_lb"),
            scalar_key::scalar("m13_cii_pf_ub"),
            scalar_key::scalar("m13_cii_p0_lb"),
            scalar_key::scalar("m13_cii_p0_ub"),
            scalar_key::scalar("m13_cii_pr_mean"),
            scalar_key::scalar("m13_cii_pr_prop"),
            scalar_key::scalar("m13_cii_pr_se"),
            scalar_key::scalar("m13_cii_pr_ex_lb"),
            scalar_key::scalar("m13_cii_pr_ex_ub"),
            scalar_key::scalar("m13_cii_pr_exa_lb"),
            scalar_key::scalar("m13_cii_pr_wa_lb"),
            scalar_key::scalar("m13_cii_pr_wa_ub"),
            scalar_key::scalar("m13_cii_pr_wi_lb"),
            scalar_key::scalar("m13_cii_pr_wi_ub"),
            scalar_key::scalar("m13_cii_pr_ag_lb"),
            scalar_key::scalar("m13_cii_pr_ag_ub"),
            scalar_key::scalar("m13_cii_pr_jf_lb"),
            scalar_key::scalar("m13_cii_pr_jf_ub"),
            scalar_key::scalar("m13_cii_pr0_lb"),
            scalar_key::scalar("m13_cii_pr0_ub"),
            scalar_key::scalar("m13_cii_pr100_lb"),
            scalar_key::scalar("m13_cii_pr100_ub"),
            scalar_key::scalar("m13_cii_pr1_wa_lb"),
            scalar_key::scalar("m13_cii_pr99_ag_ub"),
            scalar_key::scalar("m13_cii_pr_dec1_p"),
            scalar_key::scalar("m13_cii_pr_dec2_p"),
            scalar_key::scalar("m13_cii_pr_10_p"),
            scalar_key::scalar("m13_cii_pr11_lb"),
            scalar_key::scalar("m13_cii_pr10_ub"),
            scalar_key::scalar("m13_cii_v_n"),
            scalar_key::scalar("m13_cii_v_var"),
            scalar_key::scalar("m13_cii_v_sd_miss"),
            scalar_key::scalar("m13_cii_v_lb"),
            scalar_key::scalar("m13_cii_v_ub"),
            scalar_key::scalar("m13_cii_vsd_sd"),
            scalar_key::scalar("m13_cii_vsd_var"),
            scalar_key::scalar("m13_cii_vsd_lb"),
            scalar_key::scalar("m13_cii_vsd_ub"),
            scalar_key::scalar("m13_cii_v13_m_lb"),
            scalar_key::scalar("m13_cii_v13_b_mean"),
            scalar_key::scalar("m13_cii_v13_b_prop_miss"),
            scalar_key::scalar("m13_cii_v13_b_lb"),
            scalar_key::scalar("m13_cii_v13_w_lb"),
            scalar_key::scalar("m13_cii_v13_p_lb"),
            scalar_key::scalar("m13_cii_v13_lvl_miss"),
            scalar_key::scalar("m13_cii_v13_wil_lb"),
            scalar_key::scalar("m13_cii_v13_wal_lb"),
            scalar_key::scalar("m13_cii_v13_bp_lb"),
            scalar_key::scalar("m13_cii_norm_lb"),
            scalar_key::scalar("m13_cii_jf0_ub"),
            scalar_key::scalar("m13_cii_jf100_lb"),
            scalar_key::scalar("m13_cii_fail_r_clear"),
            scalar_key::scalar("m13_cii_np_rc"),
            scalar_key::scalar("m13_cii_dup_p_rc"),
            scalar_key::scalar("m13_cii_dup_l_rc"),
            scalar_key::scalar("m13_cii_dup_sd_rc"),
            scalar_key::scalar("m13_cii_dup_ex_rc"),
            scalar_key::scalar("m13_cii_nosub_rc"),
            scalar_key::scalar("m13_cii_mea_rc"),
            scalar_key::scalar("m13_cii_pro_rc"),
            scalar_key::scalar("m13_cii_va_rc"),
            scalar_key::scalar("m13_cii_sd0_rc"),
            scalar_key::scalar("m13_cii_nfrac_rc"),
            scalar_key::scalar("m13_cii_sfrac_rc"),
            scalar_key::scalar("m13_cii_sover_rc"),
            scalar_key::scalar("m13_cii_ex_rc"),
            scalar_key::scalar("m13_cii_wal_rc"),
            scalar_key::scalar("m13_cii_2meth_rc"),
            scalar_key::scalar("m13_cii_v1_rc"),
            scalar_key::scalar("m13_cii_bon_rc"),
            scalar_key::scalar("m13_cii_s_rc"),
            scalar_key::scalar("m13_cii_lvl9_rc"),
            scalar_key::scalar("m13_cii_upper_rc"),
            scalar_key::scalar("m13_cii_by_rc"),
            scalar_key::scalar("m13_unab_cii_ok"),
            scalar_key::scalar("m13_cii_shadow"),
        ]);
    run_wave2d(&case);

    // Direct symmetry & precision check for huge `c = 1e21` (where unshifted `m0 - n1 + a1`
    // cancels `d - a` in IEEE-754 f64): `cci 10 20 1e21 30` must match `cci 10 1e21 20 30`
    // and bracket `r(or) = 1.5e-20`, while huge `a = 1e21` still returns missing bounds.
    let mut session = rustata_kernel::StataSession::new(std::env::temp_dir());
    let get_f64 = |s: &rustata_kernel::StataSession, k: &str| match s.r_returns().get_scalar(k) {
        Some(rustata_kernel::StataScalar::Float(v)) => *v,
        other => panic!("expected finite r({k}), got {other:?}"),
    };
    session
        .run_script("cci 10 999999999999999999999 20 30, cornfield\n")
        .expect("bigb cornfield");
    let bigb_lb = get_f64(&session, "lb_or");
    let bigb_ub = get_f64(&session, "ub_or");
    session
        .run_script("cci 10 20 999999999999999999999 30, cornfield\n")
        .expect("bigc cornfield");
    let bigc_or = get_f64(&session, "or");
    let bigc_lb = get_f64(&session, "lb_or");
    let bigc_ub = get_f64(&session, "ub_or");
    assert!(
        (bigb_lb - bigc_lb).abs() <= 1e-34 && (bigb_ub - bigc_ub).abs() <= 1e-33,
        "huge b/c Cornfield symmetry violated: bigb=({bigb_lb:e},{bigb_ub:e}) vs bigc=({bigc_lb:e},{bigc_ub:e})"
    );
    assert!(
        bigc_lb < bigc_or && bigc_or < bigc_ub,
        "huge c Cornfield CI must bracket OR: lb={bigc_lb:e}, or={bigc_or:e}, ub={bigc_ub:e}"
    );
    session
        .run_script("cci 999999999999999999999 10 20 30, cornfield\n")
        .expect("biga cornfield");
    assert!(
        session
            .r_returns()
            .get_scalar("lb_or")
            .is_none_or(rustata_kernel::StataScalar::is_missing)
            && session
                .r_returns()
                .get_scalar("ub_or")
                .is_none_or(rustata_kernel::StataScalar::is_missing),
        "huge a Cornfield CI must stay missing"
    );
}

#[test]
fn wave2d_m13_r2_closure_parity() {
    let script = r#"
clear all

* ============================================================================
* 1. P1-1: cii hang-free large integers (up to 2^53) & 1e16 integer bound
* ============================================================================
cii means 50000000 5.5 2.1
scalar r2_cii_m50m_lb = r(lb)
scalar r2_cii_m50m_ub = r(ub)

cii means 9007199254740992 5.5 2.1
scalar r2_cii_m2p53_lb = r(lb)
scalar r2_cii_m2p53_ub = r(ub)

cii means 100 9007199254740992, poisson
scalar r2_cii_p2p53_lb = r(lb) / 1e14
scalar r2_cii_p2p53_ub_miss = missing(r(ub))

cii means 100 9007199254740994, poisson
scalar r2_cii_p2p53p2_lb_miss = missing(r(lb))
scalar r2_cii_p2p53p2_ub_miss = missing(r(ub))

cii proportions 9007199254740992 1, exact
scalar r2_cii_pe1_lb = r(lb) * 1e18
scalar r2_cii_pe1_ub = r(ub) * 1e16

cii proportions 9007199254740992 1, jeffreys
scalar r2_cii_pj1_lb = r(lb) * 1e17
scalar r2_cii_pj1_ub = r(ub) * 1e16

cii proportions 9007199254740992 9007199254740991, exact
scalar r2_cii_pehi_lb = r(lb)
scalar r2_cii_pehi_ub = r(ub)

cii proportions 9007199254740992 9007199254740991, jeffreys
scalar r2_cii_pjhi_lb = r(lb)
scalar r2_cii_pjhi_ub = r(ub)

cii variances 9007199254740992 2.5
scalar r2_cii_v2p53_lb = r(lb)
scalar r2_cii_v2p53_ub = r(ub)

capture cii variances 1e20 4.0, sd
scalar r2_cii_v1e20_rc = _rc
capture cii means 1e16 5.5 2.1
scalar r2_cii_m1e16_rc = _rc
capture cii proportions 100 100.5
scalar r2_cii_p1005_rc = _rc
capture cii proportions 100 -1.5
scalar r2_cii_pneg_rc = _rc

* ============================================================================
* 2. P2-3 & P3-2: cii immediate expressions, v13 wa/ex/e, case-sensitive opts
* ============================================================================
clear
set obs 10
gen x = 10
scalar k = 10
cii means (5*2) (1+4.5) (2+0.1)
scalar r2_cii_ex1_n = r(N)
scalar r2_cii_ex1_lb = r(lb)
cii means 10+5 5 1
scalar r2_cii_ex2_n = r(N)
cii proportions 100 (1/4)
scalar r2_cii_ex3_p = r(proportion)
cii variances (20+5) (5/2), sd
scalar r2_cii_ex4_lb = r(lb)
cii means sqrt(100) 5 1
scalar r2_cii_ex5_n = r(N)
cii means k 5 1
scalar r2_cii_ex6_n = r(N)
cii means (x) 5 1
scalar r2_cii_ex7_n = r(N)
cii means 100 "5" 1
scalar r2_cii_ex8_m = r(mean)
capture cii means x 5 1
scalar r2_cii_barevar_rc = _rc
capture cii means (5 * 2) 5 1
scalar r2_cii_spparen_rc = _rc

version 13: cii 100 25, wa
scalar r2_cii_v13_wa_lb = r(lb)
version 13: cii 100 25, ex
scalar r2_cii_v13_ex_lb = r(lb)
version 13: cii 100 25, e
scalar r2_cii_v13_e_lb = r(lb)
version 13: cii (50+50) (10+15), wa
scalar r2_cii_v13_expr_lb = r(lb)

capture cii means 100 5.5 2.1, NORMAL
scalar r2_cii_up_norm_rc = _rc
capture cii means 100 5.5 2.1, Level(90)
scalar r2_cii_up_lvl_rc = _rc
capture cii proportions 100 25, WALD
scalar r2_cii_up_wald_rc = _rc
capture cii proportions 100 25, EXACT
scalar r2_cii_up_ex_rc = _rc
capture cii variances 25 2.5, SD
scalar r2_cii_up_sd_rc = _rc

* ============================================================================
* 3. P1-2: marginsplot _at contrast/pwcompare & single-level dimensions
* ============================================================================
clear
set obs 60
gen byte g = mod(_n, 3) + 1
gen byte h = mod(_n, 2)
gen double x = _n / 10
gen double z = mod(_n, 5)
gen double y = 1 + 2*x + 0.5*z + 3*(g==2) - (h==1) + mod(_n*7, 5)
quietly reg y i.g##i.h c.x c.z

quietly margins, at(x=(1 2 3)) contrast(atcontrast(r))
capture marginsplot, nodraw
scalar r2_mp_atcon_bare_rc = _rc
capture marginsplot, xdimension(_at) nodraw
scalar r2_mp_atcon_xat_rc = _rc
capture marginsplot, xdimension(x) nodraw
scalar r2_mp_atcon_xx_rc = _rc

quietly margins g, at(x=(1 2 3)) contrast(atcontrast(r))
capture marginsplot, plotdimension(_at) nodraw
scalar r2_mp_gatcon_pat_rc = _rc
capture marginsplot, xdimension(_at) plotdimension(g) nodraw
scalar r2_mp_gatcon_xat_pg_rc = _rc

quietly margins, at(x=(1 2) z=(3 4))
capture marginsplot, xdimension(_at) nodraw
scalar r2_mp_xz_xat_rc = _rc

quietly margins r.g#i.h
capture marginsplot, nodraw
scalar r2_mp_rgih_bare_rc = _rc
capture marginsplot, xdimension(g) plotdimension(h) nodraw
scalar r2_mp_rgih_xg_ph_rc = _rc
capture marginsplot, by(h) nodraw
scalar r2_mp_rgih_byh_rc = _rc
capture marginsplot, xdimension(h) nodraw
scalar r2_mp_rgih_xh_rc = _rc

quietly reg y i.g c.x
quietly margins 1.g, at(x=(1 2 3))
capture marginsplot, by(g) nodraw
scalar r2_mp_1g_byg_rc = _rc

* ============================================================================
* 4. P2-1 & P3-2: bysort: eststo: float, whitespace/quotes, inner in, case
* ============================================================================
clear
set obs 30
gen float gf = cond(_n <= 15, 1.1, 2.3)
gen str20 gsp = cond(_n <= 10, "  a   b  ", cond(_n <= 20, `"a "b" c"', "d"))
gen int gq = cond(_n <= 15, 1, 2)
label define r2qlbl 1 `"A "B" C"' 2 "  X   Y  "
label values gq r2qlbl
gen double x = _n
gen double y = 1 + 2*x + mod(_n*3, 5)

eststo clear
bysort gf: eststo: quietly reg y x
estout using "_r2_gf.txt", replace mlabels(, titles)
file open fh using "_r2_gf.txt", read
file read fh line
file close fh
scalar r2_by_f32_hdr_ok = (strtrim(`"`line'"') == char(9) + "1.1" + char(9) + "2.3")

eststo clear
bysort gsp: eststo: quietly reg y x
estout using "_r2_gsp.txt", replace mlabels(, titles)
file open fh using "_r2_gsp.txt", read
file read fh line
file close fh
scalar r2_by_gsp_hdr_ok = (strtrim(`"`line'"') == char(9) + "a b" + char(9) + "a b c" + char(9) + "d")

eststo clear
bysort gq: eststo: quietly reg y x
estout using "_r2_gq.txt", replace mlabels(, titles)
file open fh using "_r2_gq.txt", read
file read fh line
file close fh
scalar r2_by_qlbl_hdr_ok = (strtrim(`"`line'"') == char(9) + "A B C" + char(9) + "X Y")

clear
set obs 30
gen int g1 = cond(_n <= 15, 10, 20)
gen str5 s1 = cond(_n <= 15, "   ", "z")
gen int g2 = 1
gen double x = _n
gen double y = 1 + 2*x + mod(_n*3, 5)

eststo clear
bysort g1 s1 g2: eststo: quietly reg y x
estout using "_r2_mws.txt", replace mlabels(, titles)
file open fh using "_r2_mws.txt", read
file read fh line
file close fh
scalar r2_by_mws_hdr_ok = (strtrim(`"`line'"') == char(9) + "10 1" + char(9) + "20 z 1")

eststo clear
capture bysort g1: eststo: quietly reg y x in 1/5
scalar r2_by_in_rc = _rc
scalar r2_by_in_cnt = wordcount("$eststo")

capture ESTSTO: quietly reg y x
scalar r2_eststo_up_rc = _rc
capture bysort g1: ESTSTO: quietly reg y x
scalar r2_by_eststo_up_rc = _rc

* ============================================================================
* 5. P3-1 & P3-2: cc, by() nohom & zero-cell r(scalars) + epi case-sensitivity
* ============================================================================
clear
set obs 40
gen byte cv = mod(_n, 3) == 0
gen byte ev = mod(_n, 2) == 0
gen byte g = cond(_n <= 20, 1, 2)

cc cv ev, by(g) nohom nocrude
local sc : r(scalars)
scalar r2_cc_nhnc_nsc = wordcount("`sc'")
scalar r2_cc_nhnc_nodf = (strpos(" `sc' ", " df ") == 0) & (strpos(" `sc' ", " chi2_p ") == 0)

capture cc cv ev, by(g) NOHOM
scalar r2_cc_up_nohom_rc = _rc
capture cs cv ev, by(g) OR
scalar r2_cs_up_or_rc = _rc
capture cs cv ev, by(g) NOCRUDE
scalar r2_cs_up_nc_rc = _rc
capture csi 10 20 30 40, Exact
scalar r2_csi_up_ex_rc = _rc
capture cci 10 20 30 40, EXACT
scalar r2_cci_up_ex_rc = _rc

replace cv = 0 if g == 1 & ev == 1
cc cv ev, by(g)
local scz : r(scalars)
scalar r2_cc_zc_nodf = (strpos(" `scz' ", " df ") == 0) & (strpos(" `scz' ", " chi2_p ") == 0)
scalar r2_cc_zc_has_t = (strpos(" `scz' ", " df_t ") > 0) & (strpos(" `scz' ", " chi2_t ") > 0)
"#;
    let case = DiffCase::new("wave2d_m13_r2_closure", script)
        .with_reference_ssc_packages(["estout"])
        .tolerances(2e-3, 1e-6)
        .require_scalars([
            scalar_key::scalar("r2_cii_m50m_lb"),
            scalar_key::scalar("r2_cii_m50m_ub"),
            scalar_key::scalar("r2_cii_m2p53_lb"),
            scalar_key::scalar("r2_cii_m2p53_ub"),
            scalar_key::scalar("r2_cii_p2p53_lb"),
            scalar_key::scalar("r2_cii_p2p53_ub_miss"),
            scalar_key::scalar("r2_cii_p2p53p2_lb_miss"),
            scalar_key::scalar("r2_cii_p2p53p2_ub_miss"),
            scalar_key::scalar("r2_cii_pe1_lb"),
            scalar_key::scalar("r2_cii_pe1_ub"),
            scalar_key::scalar("r2_cii_pj1_lb"),
            scalar_key::scalar("r2_cii_pj1_ub"),
            scalar_key::scalar("r2_cii_pehi_lb"),
            scalar_key::scalar("r2_cii_pehi_ub"),
            scalar_key::scalar("r2_cii_pjhi_lb"),
            scalar_key::scalar("r2_cii_pjhi_ub"),
            scalar_key::scalar("r2_cii_v2p53_lb"),
            scalar_key::scalar("r2_cii_v2p53_ub"),
            scalar_key::scalar("r2_cii_v1e20_rc"),
            scalar_key::scalar("r2_cii_m1e16_rc"),
            scalar_key::scalar("r2_cii_p1005_rc"),
            scalar_key::scalar("r2_cii_pneg_rc"),
            scalar_key::scalar("r2_cii_ex1_n"),
            scalar_key::scalar("r2_cii_ex1_lb"),
            scalar_key::scalar("r2_cii_ex2_n"),
            scalar_key::scalar("r2_cii_ex3_p"),
            scalar_key::scalar("r2_cii_ex4_lb"),
            scalar_key::scalar("r2_cii_ex5_n"),
            scalar_key::scalar("r2_cii_ex6_n"),
            scalar_key::scalar("r2_cii_ex7_n"),
            scalar_key::scalar("r2_cii_ex8_m"),
            scalar_key::scalar("r2_cii_barevar_rc"),
            scalar_key::scalar("r2_cii_spparen_rc"),
            scalar_key::scalar("r2_cii_v13_wa_lb"),
            scalar_key::scalar("r2_cii_v13_ex_lb"),
            scalar_key::scalar("r2_cii_v13_e_lb"),
            scalar_key::scalar("r2_cii_v13_expr_lb"),
            scalar_key::scalar("r2_cii_up_norm_rc"),
            scalar_key::scalar("r2_cii_up_lvl_rc"),
            scalar_key::scalar("r2_cii_up_wald_rc"),
            scalar_key::scalar("r2_cii_up_ex_rc"),
            scalar_key::scalar("r2_cii_up_sd_rc"),
            scalar_key::scalar("r2_mp_atcon_bare_rc"),
            scalar_key::scalar("r2_mp_atcon_xat_rc"),
            scalar_key::scalar("r2_mp_atcon_xx_rc"),
            scalar_key::scalar("r2_mp_gatcon_pat_rc"),
            scalar_key::scalar("r2_mp_gatcon_xat_pg_rc"),
            scalar_key::scalar("r2_mp_xz_xat_rc"),
            scalar_key::scalar("r2_mp_rgih_bare_rc"),
            scalar_key::scalar("r2_mp_rgih_xg_ph_rc"),
            scalar_key::scalar("r2_mp_rgih_byh_rc"),
            scalar_key::scalar("r2_mp_rgih_xh_rc"),
            scalar_key::scalar("r2_mp_1g_byg_rc"),
            scalar_key::scalar("r2_by_f32_hdr_ok"),
            scalar_key::scalar("r2_by_gsp_hdr_ok"),
            scalar_key::scalar("r2_by_qlbl_hdr_ok"),
            scalar_key::scalar("r2_by_mws_hdr_ok"),
            scalar_key::scalar("r2_by_in_rc"),
            scalar_key::scalar("r2_by_in_cnt"),
            scalar_key::scalar("r2_eststo_up_rc"),
            scalar_key::scalar("r2_by_eststo_up_rc"),
            scalar_key::scalar("r2_cc_nhnc_nsc"),
            scalar_key::scalar("r2_cc_nhnc_nodf"),
            scalar_key::scalar("r2_cc_up_nohom_rc"),
            scalar_key::scalar("r2_cs_up_or_rc"),
            scalar_key::scalar("r2_cs_up_nc_rc"),
            scalar_key::scalar("r2_csi_up_ex_rc"),
            scalar_key::scalar("r2_cci_up_ex_rc"),
            scalar_key::scalar("r2_cc_zc_nodf"),
            scalar_key::scalar("r2_cc_zc_has_t"),
        ]);
    run_wave2d(&case);

    // Direct structural checks for P1-2 (`marginsplot` `_at` contrast/pwcompare & single-level
    // dimensions) and P2-2 (`cornfield_or_ci` 1200-step bisection at `b = c = 1e35`).
    let mut session = rustata_kernel::StataSession::new(std::env::temp_dir());
    session
        .run_script(
            "clear\nset obs 60\ngen byte g = mod(_n, 3) + 1\ngen byte h = mod(_n, 2)\n\
             gen double x = _n / 10\ngen double z = mod(_n, 5)\n\
             gen double y = 1 + 2*x + 0.5*z + 3*(g==2) - (h==1) + mod(_n*7, 5)\n\
             quietly reg y i.g##i.h c.x c.z\n\
             quietly margins, at(x=(1 2 3)) contrast(atcontrast(r))\n\
             marginsplot, nodraw\n",
        )
        .expect("marginsplot atcontrast bare");
    let mp = session
        .latest_plot()
        .expect("plot")
        .metadata
        .get("marginsplot")
        .expect("marginsplot metadata");
    assert_eq!(mp["xdimension"], "_at");
    assert_eq!(mp["plotdimension"].as_array().map(Vec::len), Some(0));
    let pts = mp["points"].as_array().expect("points");
    assert_eq!(pts.len(), 2);
    assert_ne!(
        pts[0]["x"], pts[1]["x"],
        "contrasted _at points must not collapse to a single x coordinate"
    );

    session
        .run_script(
            "quietly margins g, at(x=(1 2 3)) contrast(atcontrast(r))\n\
             marginsplot, plotdimension(_at) nodraw\n",
        )
        .expect("marginsplot g atcontrast plotdimension(_at)");
    let mp2 = session
        .latest_plot()
        .expect("plot")
        .metadata
        .get("marginsplot")
        .expect("marginsplot metadata");
    assert_eq!(mp2["xdimension"], "g");
    assert_eq!(mp2["plotdimension"], serde_json::json!(["_at"]));
    assert_eq!(mp2["series"].as_array().map(Vec::len), Some(2));
    // `margins g, at(x=(1 2 3)) contrast(atcontrast(r))` contrasts both `g` (2 levels) and `_at` (2 levels) -> 4 points.
    assert_eq!(mp2["points"].as_array().map(Vec::len), Some(4));

    session
        .run_script(
            "quietly margins, at(x=(1 2) z=(3 4))\n\
             marginsplot, xdimension(_at) nodraw\n",
        )
        .expect("marginsplot xdimension(_at) on 2 at-vars");
    let mp3 = session
        .latest_plot()
        .expect("plot")
        .metadata
        .get("marginsplot")
        .expect("marginsplot metadata");
    assert_eq!(mp3["xdimension"], "_at");
    assert_eq!(mp3["plotdimension"].as_array().map(Vec::len), Some(0));
    assert_eq!(mp3["points"].as_array().map(Vec::len), Some(4));

    session
        .run_script(
            "quietly margins r.g#i.h\n\
             marginsplot, by(h) nodraw\n",
        )
        .expect("marginsplot r.g#i.h by(h)");
    let mp4 = session
        .latest_plot()
        .expect("plot")
        .metadata
        .get("marginsplot")
        .expect("marginsplot metadata");
    assert_eq!(mp4["bydimension"], "h");
    assert_eq!(mp4["xdimension"], "g");
    assert_eq!(mp4["points"].as_array().map(Vec::len), Some(2));

    // `b = c = 1e35` Cornfield precision (true Cornfield ub ≈ 6.091e-68).
    session
        .run_script(
            "cci 10 100000000000000000000000000000000000 100000000000000000000000000000000000 30, cornfield\n",
        )
        .expect("huge b=c=1e35 cornfield");
    let get_f64 = |s: &rustata_kernel::StataSession, k: &str| match s.r_returns().get_scalar(k) {
        Some(rustata_kernel::StataScalar::Float(v)) => *v,
        other => panic!("expected finite r({k}), got {other:?}"),
    };
    let or_v = get_f64(&session, "or");
    let lb_v = get_f64(&session, "lb_or");
    let ub_v = get_f64(&session, "ub_or");
    assert!(
        lb_v > 0.0 && lb_v < or_v && or_v < ub_v,
        "b=c=1e35 Cornfield CI must bracket OR: lb={lb_v:e}, or={or_v:e}, ub={ub_v:e}"
    );
    let expected_ub = 6.091_055_7e-68_f64;
    assert!(
        ((ub_v - expected_ub) / expected_ub).abs() < 1e-3,
        "b=c=1e35 Cornfield ub under-converged: got {ub_v:e}, expected ~{expected_ub:e}"
    );
}

#[test]
fn wave2d_m14_cii_and_coefplot_value_opts_parity() {
    let script = r#"
clear all

* =====================================================================
* 1. cii M13-R2 [P2-R2-1] & [P3-R2-1]: bare var abbrevs, variable-shadowed
*    scalars, r(111) vs r(7), and negative/non-integer precedence
* =====================================================================
set obs 5
gen double xvar = 10
gen double yuniq = 12
scalar xvar = 20
scalar konly = 25

capture cii means xvar 5 1
scalar cii_shad_var_rc = _rc
capture cii means xv 5 1
scalar cii_abbr_var_rc = _rc
scalar xv = 15
capture cii means xv 5 1
scalar cii_uabbr_sc_rc = _rc

gen double xval = 30
capture cii means xv 5 1
scalar cii_amb_sc_rc = _rc
scalar cii_amb_sc_n = r(N)
scalar drop xv
capture cii means xv 5 1
scalar cii_amb_nosc_rc = _rc

cii means konly 5 1
scalar cii_konly_n = r(N)
cii means (xvar) 5 1
scalar cii_pvar_n = r(N)
cii means (yu) 5 1
scalar cii_pyu_n = r(N)
capture cii means (xv) 5 1
scalar cii_pamb_rc = _rc

capture cii means unknown_ident 5 1
scalar cii_m_unk1_rc = _rc
capture cii means 10 unknown_ident 1
scalar cii_m_unk2_rc = _rc
capture cii means 10 5 unknown_ident
scalar cii_m_unk3_rc = _rc
capture cii means "abc" 5 1
scalar cii_m_qstr_rc = _rc
capture cii means unknown_ident 5, poisson
scalar cii_po_unk1_rc = _rc
capture cii means 10 unknown_ident, poisson
scalar cii_po_unk2_rc = _rc
capture cii proportions unknown_ident 5
scalar cii_pr_unk1_rc = _rc
capture cii proportions 10 unknown_ident
scalar cii_pr_unk2_rc = _rc
capture cii variances unknown_ident 2.5
scalar cii_va_unk1_rc = _rc
capture cii variances 10 unknown_ident
scalar cii_va_unk2_rc = _rc

capture cii means -1.5 5 1
scalar cii_m_neg15_rc = _rc
capture cii means -1e16 5 1
scalar cii_m_neg16_rc = _rc
capture cii means 0.5 5 1
scalar cii_m_frac05_rc = _rc
capture cii means 1.5 5 1
scalar cii_m_frac15_rc = _rc
capture cii means 100 -1.5, poisson
scalar cii_po_neg15_rc = _rc
capture cii means 100 -1e16, poisson
scalar cii_po_neg16_rc = _rc
capture cii proportions -1.5 5
scalar cii_pr_neg15_rc = _rc
capture cii proportions -1e16 5
scalar cii_pr_neg16_rc = _rc
capture cii proportions 100 -1.5
scalar cii_pr_kneg_rc = _rc
capture cii variances -1.5 2.5
scalar cii_va_neg15_rc = _rc
capture cii variances -1e16 2.5
scalar cii_va_neg16_rc = _rc
capture cii variances 1.5 2.5
scalar cii_va_frac15_rc = _rc

* =====================================================================
* 2. coefplot value options: rescale, transform, df, citype, cismooth,
*    aux, bycoefs, generate/replace, || subgraphs, levels, r() returns
* =====================================================================
clear
set obs 40
gen double x = _n / 10
gen double z = mod(_n, 5) - 2
gen double w = sin(_n * 3)
gen double y = 0.5 + 0.25*x - 0.1*z + 0.2*w + 0.05*sin(_n)
qui reg y x z
est store m1
qui reg y x w
est store m2
qui reg y z w
est store m3

* 2a. rescale: bare, negative (no CI swap, untransformed se/V), patterns, multi-pat,
*     first-match-wins, empty, model override, and error codes
coefplot m1, rescale(10) generate(r1_) nodraw
scalar cp_r1_b1 = r1_b[1]
scalar cp_r1_se1 = r1_se[1]
scalar cp_r1_V1 = r1_V[1]
scalar cp_r1_ll1 = r1_ll1[1]
scalar cp_r1_ul1 = r1_ul1[1]
scalar cp_r1_t1 = r1_t[1]
scalar cp_r1_df1 = r1_df[1]
scalar cp_r1_p1 = r1_pval[1]
scalar cp_r1_np = r(n_plots)
scalar cp_r1_ns = r(n_subgr)
scalar cp_r1_nci = r(n_ci)
scalar cp_r1_gr_ok = (strlen(`"`r(graph)'"') > 0)

coefplot m1, rescale(-2) generate(rn_) nodraw
scalar cp_rn_b1 = rn_b[1]
scalar cp_rn_ll1 = rn_ll1[1]
scalar cp_rn_ul1 = rn_ul1[1]
scalar cp_rn_se1 = rn_se[1]

coefplot m1, rescale(x = 10 z = 20) generate(rp_) nodraw
scalar cp_rp_b1 = rp_b[1]
scalar cp_rp_b2 = rp_b[2]
scalar cp_rp_b3 = rp_b[3]

coefplot m1, rescale(x z = 10) generate(rm_) nodraw
scalar cp_rm_b1 = rm_b[1]
scalar cp_rm_b2 = rm_b[2]
scalar cp_rm_b3 = rm_b[3]

coefplot m1, rescale(x = 10 x = 20) generate(rf_) nodraw
scalar cp_rf_b1 = rf_b[1]

capture coefplot m1, rescale() nodraw
scalar cp_re_empty_rc = _rc
capture coefplot m1, rescale(2*5) nodraw
scalar cp_re_expr_rc = _rc
capture coefplot m1, resca(10) nodraw
scalar cp_re_abbr_rc = _rc
capture coefplot m1, RESCALE(10) nodraw
scalar cp_re_up_rc = _rc
capture coefplot (m1, resca(10)), nodraw
scalar cp_mod_re_abbr_rc = _rc
capture coefplot (m1, bogusopt), nodraw
scalar cp_mod_bogus_rc = _rc

coefplot (m1, rescale(10)) (m2), rescale(2) generate(ro_) nodraw
scalar cp_ro_b1 = ro_b[1]
scalar cp_ro_b2 = ro_b[2]

* 2b. transform + pipeline order (citype -> eform -> rescale -> transform)
coefplot m1, transform(x = 2*@ z = 3*@) generate(t1_) nodraw
scalar cp_t1_b1 = t1_b[1]
scalar cp_t1_b2 = t1_b[2]
scalar cp_t1_b3 = t1_b[3]
scalar cp_t1_ll1 = t1_ll1[1]
scalar cp_t1_se1 = t1_se[1]

coefplot m1, transform(* = ln(@)) generate(t2_) nodraw
scalar cp_t2_b1 = t2_b[1]
scalar cp_t2_b2_m = missing(t2_b[2])

coefplot m1, transform(* = -@) generate(t3_) nodraw
scalar cp_t3_b1 = t3_b[1]
scalar cp_t3_ll1 = t3_ll1[1]
scalar cp_t3_ul1 = t3_ul1[1]

coefplot m1, eform rescale(10) transform(* = @+100) generate(te1_) nodraw
scalar cp_te1_b1 = te1_b[1]
scalar cp_te1_ll1 = te1_ll1[1]
coefplot m1, transform(* = "@ + 100") rescale(10) eform generate(te2_) nodraw
scalar cp_te2_b1 = te2_b[1]
coefplot (m1, transform(* = 2*@)) (m2), eform generate(te3_) nodraw
scalar cp_te3_b1 = te3_b[1]
scalar cp_te3_b2 = te3_b[2]

capture coefplot m1, transform(2*@) nodraw
scalar cp_tr_noeq_rc = _rc
capture coefplot m1, transform(* = @ + 100) nodraw
scalar cp_tr_sp_rc = _rc

* 2c. df(): numeric, ., 0, -5, e(mat), missing name, matrix slice
coefplot m1, df(5) generate(d1_) nodraw
scalar cp_d1_df = d1_df[1]
scalar cp_d1_ll1 = d1_ll1[1]
scalar cp_d1_p1 = d1_pval[1]

coefplot m1, df(.) generate(d2_) nodraw
scalar cp_d2_df_m = missing(d2_df[1])
scalar cp_d2_ll1 = d2_ll1[1]
scalar cp_d2_p1 = d2_pval[1]

coefplot m1, df(0) generate(d3_) nodraw
scalar cp_d3_df = d3_df[1]
scalar cp_d3_ll1_m = missing(d3_ll1[1])
scalar cp_d3_p1_m = missing(d3_pval[1])

coefplot m1, df(-5) generate(d4_) nodraw
scalar cp_d4_df = d4_df[1]
scalar cp_d4_ll1_m = missing(d4_ll1[1])
scalar cp_d4_p1_m = missing(d4_pval[1])

coefplot m1, df(nonexistent_df) generate(d5_) nodraw
scalar cp_d5_df_m = missing(d5_df[1])

* 2d. citype(): normal, logit, probit, atanh, log + eform/rescale/transform + errors
coefplot m1, citype(logit) generate(cl_) nodraw
scalar cp_cl_ll1 = cl_ll1[1]
scalar cp_cl_ul1 = cl_ul1[1]
scalar cp_cl_ll2_m = missing(cl_ll1[2])

coefplot m1, citype(probit) generate(cp_) nodraw
scalar cp_cp_ll1 = cp_ll1[1]
scalar cp_cp_ul1 = cp_ul1[1]
scalar cp_cp_ll2_m = missing(cp_ll1[2])

coefplot m1, citype(atanh) generate(ca_) nodraw
scalar cp_ca_ll1 = ca_ll1[1]
scalar cp_ca_ul1 = ca_ul1[1]
scalar cp_ca_ll2 = ca_ll1[2]

coefplot m1, citype(log) generate(cg_) nodraw
scalar cp_cg_ll1 = cg_ll1[1]
scalar cp_cg_ul1 = cg_ul1[1]
scalar cp_cg_ll2_m = missing(cg_ll1[2])

coefplot m1, citype(logit) eform generate(cle_) nodraw
scalar cp_cle_b1 = cle_b[1]
scalar cp_cle_ll1 = cle_ll1[1]
scalar cp_cle_ul1 = cle_ul1[1]

coefplot m1, citype(logit) rescale(10) generate(clr_) nodraw
scalar cp_clr_ll1 = clr_ll1[1]

capture coefplot m1, citype(norm) nodraw
scalar cp_ci_norm_rc = _rc
capture coefplot m1, citype(nor) nodraw
scalar cp_ci_nor_rc = _rc
capture coefplot m1, citype(logi) nodraw
scalar cp_ci_logi_rc = _rc
capture coefplot m1, citype(LOGIT) nodraw
scalar cp_ci_up_rc = _rc
capture coefplot m1, citype(bogus) nodraw
scalar cp_ci_bad_rc = _rc

* 2e. cismooth + levels + noci
coefplot m1, cismooth(n(4)) generate(cs4_) nodraw
scalar cp_cs4_nci = r(n_ci)
scalar cp_cs4_ll1 = cs4_ll1[1]
scalar cp_cs4_ll2 = cs4_ll2[1]
scalar cp_cs4_ll3 = cs4_ll3[1]
scalar cp_cs4_ll4 = cs4_ll4[1]

coefplot m1, cismooth generate(cs50_) nodraw
scalar cp_cs50_nci = r(n_ci)
scalar cp_cs50_ll1 = cs50_ll1[1]
scalar cp_cs50_ul1 = cs50_ul1[1]

coefplot m1, cismooth(n(4)) noci generate(csn_) nodraw
scalar cp_csn_nci = r(n_ci)

coefplot m1, levels(95 90) cismooth(n(4)) generate(csl_) nodraw
scalar cp_csl_nci = r(n_ci)
scalar cp_csl_ll1 = csl_ll1[1]
scalar cp_csl_ll5 = csl_ll5[1]
scalar cp_csl_ll6 = csl_ll6[1]

coefplot m1, levels(95 90) cismooth(n(4)) noci generate(csln_) nodraw
scalar cp_csln_nci = r(n_ci)

capture coefplot m1, cismooth(n(3)) nodraw
scalar cp_cs_n3_rc = _rc
capture coefplot m1, cismooth(n(4.5)) nodraw
scalar cp_cs_frac_rc = _rc
capture coefplot m1, cismooth(n(0)) nodraw
scalar cp_cs_zero_rc = _rc

* 2f. multi-level CI across models
coefplot (m1, levels(95 90)) (m2, level(99)), generate(ml_) nodraw
scalar cp_ml_nci = r(n_ci)
scalar cp_ml_m1_ll1 = ml_ll1[1]
scalar cp_ml_m1_ll2 = ml_ll2[1]
scalar cp_ml_m2_ll1 = ml_ll1[2]
scalar cp_ml_m2_ll2_m = missing(ml_ll2[2])

* 2g. aux() and df() on estimates e() and matrix(M)
program define _w2d_m14_post_eaux, eclass
    tempname b V a d
    matrix `b' = (0.3, 0.6)
    matrix colnames `b' = x z
    matrix `V' = (0.01, 0 \ 0, 0.04)
    matrix rownames `V' = x z
    matrix colnames `V' = x z
    matrix `a' = (11, 22)
    matrix colnames `a' = x z
    matrix `d' = (5, 25)
    matrix colnames `d' = x z
    ereturn post `b' `V'
    ereturn matrix myaux = `a'
    ereturn matrix mydf = `d'
end
_w2d_m14_post_eaux
coefplot ., df(mydf) aux(myaux) generate(ea_) nodraw
scalar cp_ea_df1 = ea_df[1]
scalar cp_ea_df2 = ea_df[2]
scalar cp_ea_ll1 = ea_ll1[1]
scalar cp_ea_p2 = ea_pval[2]
scalar cp_ea_aux1 = ea_aux1[1]
scalar cp_ea_aux2 = ea_aux1[2]

coefplot m1, aux(no_such_aux) generate(axm_) nodraw
scalar cp_axm_m = missing(axm_aux1[1])

matrix M = (0.3, 0.6 \ 0.05, 0.08 \ 10, 20 \ 7, 8)
matrix rownames M = b se dfrow auxv
matrix colnames M = c1 c2
coefplot matrix(M[1,]), se(2) df(3) aux(4) citype(logit) rescale(10) generate(mx1_) nodraw
scalar cp_mx1_b1 = mx1_b[1]
scalar cp_mx1_se1 = mx1_se[1]
scalar cp_mx1_df1 = mx1_df[1]
scalar cp_mx1_ll1 = mx1_ll1[1]
scalar cp_mx1_ul1 = mx1_ul1[1]
scalar cp_mx1_aux1 = mx1_aux1[1]

coefplot matrix(M[1,]), se(2) df(M[3,]) aux(4) generate(mx2_) nodraw
scalar cp_mx2_df1 = mx2_df[1]
scalar cp_mx2_df2 = mx2_df[2]
scalar cp_mx2_aux2 = mx2_aux1[2]

capture coefplot matrix(M[1,]), se(2) df(M[dfrow,]) nodraw
scalar cp_mx_badslice_rc = _rc

matrix Z = (0.3, 0.6 \ 0, 0)
matrix colnames Z = a b
coefplot matrix(Z[1,]), se(2) citype(logit) generate(zs_) nodraw
scalar cp_zs_ll1 = zs_ll1[1]
scalar cp_zs_ul1 = zs_ul1[1]
scalar cp_zs_t_m = missing(zs_t[1])

* 2h. bycoefs + || subgraphs + offsets + multi-model
coefplot m1 m2, bycoefs generate(bc1_) nodraw
scalar cp_bc1_ns = r(n_subgr)
scalar cp_bc1_np = r(n_plots)
scalar cp_bc1_by1 = bc1_by[1]
scalar cp_bc1_p1 = bc1_plot[1]
scalar cp_bc1_at1 = bc1_at[1]
scalar cp_bc1_at2 = bc1_at[2]
scalar cp_bc1_by4 = bc1_by[4]
scalar cp_bc1_p4 = bc1_plot[4]

coefplot m1 || m2, bycoefs generate(bc2_) nodraw
scalar cp_bc2_ns = r(n_subgr)
scalar cp_bc2_np = r(n_plots)
scalar cp_bc2_at1 = bc2_at[1]
scalar cp_bc2_at4 = bc2_at[4]
scalar cp_bc2_by4 = bc2_by[4]

coefplot m1, rescale(10) || m2, rescale(100) || , generate(pp1_) nodraw
scalar cp_pp1_ns = r(n_subgr)
scalar cp_pp1_np = r(n_plots)
scalar cp_pp1_by1 = pp1_by[1]
scalar cp_pp1_b1 = pp1_b[1]
scalar cp_pp1_by2 = pp1_by[2]
scalar cp_pp1_b2 = pp1_b[2]

coefplot m1 || m2, rescale(10) generate(pp2_) nodraw
scalar cp_pp2_b1 = pp2_b[1]
scalar cp_pp2_b2 = pp2_b[2]

coefplot m1, rescale(10) || m2 || , rescale(100) generate(pp3_) nodraw
scalar cp_pp3_b1 = pp3_b[1]
scalar cp_pp3_b2 = pp3_b[2]

coefplot (m1, label(A)) (m2, label(B)) || m1, label(C) || , nodraw
scalar cp_msub_ns = r(n_subgr)
scalar cp_msub_np = r(n_plots)

coefplot m1 m2 m3, generate(p3_) nodraw
scalar cp_p3_at1 = p3_at[1]
scalar cp_p3_at2 = p3_at[2]
scalar cp_p3_at4 = p3_at[4]

coefplot m1 m2, nooffsets generate(no_) nodraw
scalar cp_no_at1 = no_at[1]
scalar cp_no_at2 = no_at[2]

coefplot (m1, offset(0.2)) (m2, offset(-0.2)), generate(of_) nodraw
scalar cp_of_at1 = of_at[1]
scalar cp_of_at2 = of_at[2]

* 2i. generate/replace errors, default prefix on _N == 0, and empty keep
capture coefplot m1, generate(1bad) nodraw
scalar cp_gen_bad_rc = _rc
capture coefplot m1, generate(r1_) nodraw
scalar cp_gen_dup_rc = _rc
capture coefplot m1, generate(r1_) repl nodraw
scalar cp_gen_replabbr_rc = _rc
capture coefplot m1, generate(fresh_) repl nodraw
scalar cp_gen_freshrepl_rc = _rc
coefplot m1, rescale(5) generate(r1_) replace nodraw
scalar cp_gen_repl_b1 = r1_b[1]

capture coefplot m1, keep(nosuchvar) generate(ek_) nodraw
scalar cp_ek_rc = _rc
scalar cp_ek_ns_m = missing(r(n_subgr))

* 2j. backslash merged sub-models & twoway styling options (`m()`, `bcolor()`, `mlabels()`, `nolabels`)
coefplot (m1, rescale(10) keep(x) \ m2, rescale(100) keep(w)), generate(bs1_) nodraw
scalar cp_bs1_ns = r(n_subgr)
scalar cp_bs1_np = r(n_plots)
scalar cp_bs1_b1 = bs1_b[1]
scalar cp_bs1_b2 = bs1_b[2]
scalar cp_bs1_p2 = bs1_plot[2]

coefplot (m1 \ m2, rescale(10)), generate(bs2_) nodraw
scalar cp_bs2_np = r(n_plots)
scalar cp_bs2_b1 = bs2_b[1]
scalar cp_bs2_b2 = bs2_b[2]

capture coefplot (m1, m(O) recast(bar) bcolor(blue) mlabels(x = 12 "hi")), nolabels nodraw
scalar cp_tw_opts_rc = _rc

clear
coefplot m1, generate nodraw
scalar cp_em_n = _N
scalar cp_em_b1 = __b[1]
scalar cp_em_b3 = __b[3]
"#;
    let mut case = DiffCase::new("wave2d_m14_cii_and_coefplot_value_opts", script)
        .with_reference_ssc_packages(["coefplot"])
        .tolerances(1e-5, 1e-6)
        .require_scalars([
            // cii M13-R2 closure
            scalar_key::scalar("cii_shad_var_rc"),
            scalar_key::scalar("cii_abbr_var_rc"),
            scalar_key::scalar("cii_uabbr_sc_rc"),
            scalar_key::scalar("cii_amb_sc_rc"),
            scalar_key::scalar("cii_amb_sc_n"),
            scalar_key::scalar("cii_amb_nosc_rc"),
            scalar_key::scalar("cii_konly_n"),
            scalar_key::scalar("cii_pvar_n"),
            scalar_key::scalar("cii_pyu_n"),
            scalar_key::scalar("cii_pamb_rc"),
            scalar_key::scalar("cii_m_unk1_rc"),
            scalar_key::scalar("cii_m_unk2_rc"),
            scalar_key::scalar("cii_m_unk3_rc"),
            scalar_key::scalar("cii_m_qstr_rc"),
            scalar_key::scalar("cii_po_unk1_rc"),
            scalar_key::scalar("cii_po_unk2_rc"),
            scalar_key::scalar("cii_pr_unk1_rc"),
            scalar_key::scalar("cii_pr_unk2_rc"),
            scalar_key::scalar("cii_va_unk1_rc"),
            scalar_key::scalar("cii_va_unk2_rc"),
            scalar_key::scalar("cii_m_neg15_rc"),
            scalar_key::scalar("cii_m_neg16_rc"),
            scalar_key::scalar("cii_m_frac05_rc"),
            scalar_key::scalar("cii_m_frac15_rc"),
            scalar_key::scalar("cii_po_neg15_rc"),
            scalar_key::scalar("cii_po_neg16_rc"),
            scalar_key::scalar("cii_pr_neg15_rc"),
            scalar_key::scalar("cii_pr_neg16_rc"),
            scalar_key::scalar("cii_pr_kneg_rc"),
            scalar_key::scalar("cii_va_neg15_rc"),
            scalar_key::scalar("cii_va_neg16_rc"),
            scalar_key::scalar("cii_va_frac15_rc"),
            // coefplot rescale & errors
            scalar_key::scalar("cp_r1_b1"),
            scalar_key::scalar("cp_r1_se1"),
            scalar_key::scalar("cp_r1_V1"),
            scalar_key::scalar("cp_r1_ll1"),
            scalar_key::scalar("cp_r1_ul1"),
            scalar_key::scalar("cp_r1_t1"),
            scalar_key::scalar("cp_r1_df1"),
            scalar_key::scalar("cp_r1_p1"),
            scalar_key::scalar("cp_r1_np"),
            scalar_key::scalar("cp_r1_ns"),
            scalar_key::scalar("cp_r1_nci"),
            scalar_key::scalar("cp_r1_gr_ok"),
            scalar_key::scalar("cp_rn_b1"),
            scalar_key::scalar("cp_rn_ll1"),
            scalar_key::scalar("cp_rn_ul1"),
            scalar_key::scalar("cp_rn_se1"),
            scalar_key::scalar("cp_rp_b1"),
            scalar_key::scalar("cp_rp_b2"),
            scalar_key::scalar("cp_rp_b3"),
            scalar_key::scalar("cp_rm_b1"),
            scalar_key::scalar("cp_rm_b2"),
            scalar_key::scalar("cp_rm_b3"),
            scalar_key::scalar("cp_rf_b1"),
            scalar_key::scalar("cp_re_empty_rc"),
            scalar_key::scalar("cp_re_expr_rc"),
            scalar_key::scalar("cp_re_abbr_rc"),
            scalar_key::scalar("cp_re_up_rc"),
            scalar_key::scalar("cp_mod_re_abbr_rc"),
            scalar_key::scalar("cp_mod_bogus_rc"),
            scalar_key::scalar("cp_ro_b1"),
            scalar_key::scalar("cp_ro_b2"),
            // transform & pipeline
            scalar_key::scalar("cp_t1_b1"),
            scalar_key::scalar("cp_t1_b2"),
            scalar_key::scalar("cp_t1_b3"),
            scalar_key::scalar("cp_t1_ll1"),
            scalar_key::scalar("cp_t1_se1"),
            scalar_key::scalar("cp_t2_b1"),
            scalar_key::scalar("cp_t2_b2_m"),
            scalar_key::scalar("cp_t3_b1"),
            scalar_key::scalar("cp_t3_ll1"),
            scalar_key::scalar("cp_t3_ul1"),
            scalar_key::scalar("cp_te1_b1"),
            scalar_key::scalar("cp_te1_ll1"),
            scalar_key::scalar("cp_te2_b1"),
            scalar_key::scalar("cp_te3_b1"),
            scalar_key::scalar("cp_te3_b2"),
            scalar_key::scalar("cp_tr_noeq_rc"),
            scalar_key::scalar("cp_tr_sp_rc"),
            // df()
            scalar_key::scalar("cp_d1_df"),
            scalar_key::scalar("cp_d1_ll1"),
            scalar_key::scalar("cp_d1_p1"),
            scalar_key::scalar("cp_d2_df_m"),
            scalar_key::scalar("cp_d2_ll1"),
            scalar_key::scalar("cp_d2_p1"),
            scalar_key::scalar("cp_d3_df"),
            scalar_key::scalar("cp_d3_ll1_m"),
            scalar_key::scalar("cp_d3_p1_m"),
            scalar_key::scalar("cp_d4_df"),
            scalar_key::scalar("cp_d4_ll1_m"),
            scalar_key::scalar("cp_d4_p1_m"),
            scalar_key::scalar("cp_d5_df_m"),
            // citype()
            scalar_key::scalar("cp_cl_ll1"),
            scalar_key::scalar("cp_cl_ul1"),
            scalar_key::scalar("cp_cl_ll2_m"),
            scalar_key::scalar("cp_cp_ll1"),
            scalar_key::scalar("cp_cp_ul1"),
            scalar_key::scalar("cp_cp_ll2_m"),
            scalar_key::scalar("cp_ca_ll1"),
            scalar_key::scalar("cp_ca_ul1"),
            scalar_key::scalar("cp_ca_ll2"),
            scalar_key::scalar("cp_cg_ll1"),
            scalar_key::scalar("cp_cg_ul1"),
            scalar_key::scalar("cp_cg_ll2_m"),
            scalar_key::scalar("cp_cle_b1"),
            scalar_key::scalar("cp_cle_ll1"),
            scalar_key::scalar("cp_cle_ul1"),
            scalar_key::scalar("cp_clr_ll1"),
            scalar_key::scalar("cp_ci_norm_rc"),
            scalar_key::scalar("cp_ci_nor_rc"),
            scalar_key::scalar("cp_ci_logi_rc"),
            scalar_key::scalar("cp_ci_up_rc"),
            scalar_key::scalar("cp_ci_bad_rc"),
            // cismooth + levels
            scalar_key::scalar("cp_cs4_nci"),
            scalar_key::scalar("cp_cs4_ll1"),
            scalar_key::scalar("cp_cs4_ll2"),
            scalar_key::scalar("cp_cs4_ll3"),
            scalar_key::scalar("cp_cs4_ll4"),
            scalar_key::scalar("cp_cs50_nci"),
            scalar_key::scalar("cp_cs50_ll1"),
            scalar_key::scalar("cp_cs50_ul1"),
            scalar_key::scalar("cp_csn_nci"),
            scalar_key::scalar("cp_csl_nci"),
            scalar_key::scalar("cp_csl_ll1"),
            scalar_key::scalar("cp_csl_ll5"),
            scalar_key::scalar("cp_csl_ll6"),
            scalar_key::scalar("cp_csln_nci"),
            scalar_key::scalar("cp_cs_n3_rc"),
            scalar_key::scalar("cp_cs_frac_rc"),
            scalar_key::scalar("cp_cs_zero_rc"),
            scalar_key::scalar("cp_ml_nci"),
            scalar_key::scalar("cp_ml_m1_ll1"),
            scalar_key::scalar("cp_ml_m1_ll2"),
            scalar_key::scalar("cp_ml_m2_ll1"),
            scalar_key::scalar("cp_ml_m2_ll2_m"),
            // aux() + matrix()
            scalar_key::scalar("cp_ea_df1"),
            scalar_key::scalar("cp_ea_df2"),
            scalar_key::scalar("cp_ea_ll1"),
            scalar_key::scalar("cp_ea_p2"),
            scalar_key::scalar("cp_ea_aux1"),
            scalar_key::scalar("cp_ea_aux2"),
            scalar_key::scalar("cp_axm_m"),
            scalar_key::scalar("cp_mx1_b1"),
            scalar_key::scalar("cp_mx1_se1"),
            scalar_key::scalar("cp_mx1_df1"),
            scalar_key::scalar("cp_mx1_ll1"),
            scalar_key::scalar("cp_mx1_ul1"),
            scalar_key::scalar("cp_mx1_aux1"),
            scalar_key::scalar("cp_mx2_df1"),
            scalar_key::scalar("cp_mx2_df2"),
            scalar_key::scalar("cp_mx2_aux2"),
            scalar_key::scalar("cp_mx_badslice_rc"),
            scalar_key::scalar("cp_zs_ll1"),
            scalar_key::scalar("cp_zs_ul1"),
            scalar_key::scalar("cp_zs_t_m"),
            // bycoefs + || subgraphs + offsets
            scalar_key::scalar("cp_bc1_ns"),
            scalar_key::scalar("cp_bc1_np"),
            scalar_key::scalar("cp_bc1_by1"),
            scalar_key::scalar("cp_bc1_p1"),
            scalar_key::scalar("cp_bc1_at1"),
            scalar_key::scalar("cp_bc1_at2"),
            scalar_key::scalar("cp_bc1_by4"),
            scalar_key::scalar("cp_bc1_p4"),
            scalar_key::scalar("cp_bc2_ns"),
            scalar_key::scalar("cp_bc2_np"),
            scalar_key::scalar("cp_bc2_at1"),
            scalar_key::scalar("cp_bc2_at4"),
            scalar_key::scalar("cp_bc2_by4"),
            scalar_key::scalar("cp_pp1_ns"),
            scalar_key::scalar("cp_pp1_np"),
            scalar_key::scalar("cp_pp1_by1"),
            scalar_key::scalar("cp_pp1_b1"),
            scalar_key::scalar("cp_pp1_by2"),
            scalar_key::scalar("cp_pp1_b2"),
            scalar_key::scalar("cp_pp2_b1"),
            scalar_key::scalar("cp_pp2_b2"),
            scalar_key::scalar("cp_pp3_b1"),
            scalar_key::scalar("cp_pp3_b2"),
            scalar_key::scalar("cp_msub_ns"),
            scalar_key::scalar("cp_msub_np"),
            scalar_key::scalar("cp_p3_at1"),
            scalar_key::scalar("cp_p3_at2"),
            scalar_key::scalar("cp_p3_at4"),
            scalar_key::scalar("cp_no_at1"),
            scalar_key::scalar("cp_no_at2"),
            scalar_key::scalar("cp_of_at1"),
            scalar_key::scalar("cp_of_at2"),
            // generate/replace + empty
            scalar_key::scalar("cp_gen_bad_rc"),
            scalar_key::scalar("cp_gen_dup_rc"),
            scalar_key::scalar("cp_gen_replabbr_rc"),
            scalar_key::scalar("cp_gen_freshrepl_rc"),
            scalar_key::scalar("cp_gen_repl_b1"),
            scalar_key::scalar("cp_ek_rc"),
            scalar_key::scalar("cp_ek_ns_m"),
            scalar_key::scalar("cp_bs1_ns"),
            scalar_key::scalar("cp_bs1_np"),
            scalar_key::scalar("cp_bs1_b1"),
            scalar_key::scalar("cp_bs1_b2"),
            scalar_key::scalar("cp_bs1_p2"),
            scalar_key::scalar("cp_bs2_np"),
            scalar_key::scalar("cp_bs2_b1"),
            scalar_key::scalar("cp_bs2_b2"),
            scalar_key::scalar("cp_tw_opts_rc"),
            scalar_key::scalar("cp_em_n"),
            scalar_key::scalar("cp_em_b1"),
            scalar_key::scalar("cp_em_b3"),
        ]);
    if let Some(home) = std::env::var_os("HOME") {
        let ssc_plus = std::path::PathBuf::from(home).join(".cache/rustata-crater-v2/ssc-plus");
        if ssc_plus.join("stata.trk").is_file() {
            case = case.with_reference_plus_dir(ssc_plus);
        }
    }
    run_wave2d(&case);
}

#[test]
fn wave2d_m14_r2_closure_parity() {
    let script = r#"
clear all
set obs 40
gen double x = _n / 10
gen double z = mod(_n, 5) - 2
gen double w = sin(_n * 3)
gen double y = 0.5 + 0.25*x - 0.1*z + 0.2*w + 0.05*sin(_n)
qui reg y x z
est store m1
qui reg y x w
est store m2
qui reg y z w
est store m3

* --- P1-1: trailing ||, leading ||, intermediate || ||, leading , opts || ---
qui reg y x z
coefplot m1 || m2, keep(w) ||
scalar r2_tr_ns = r(n_subgr)
scalar r2_tr_lbl_ok = (`"`r(labels)'"' == `"1 `"x"' 2 `"z"' 3 `"w"' 4 `"_cons"'"')

coefplot m1 || m2, rescale(100) ||
coefplot m1 || m2, rescale(100) || , generate(trs_) nodraw
scalar r2_trs_b1 = trs_b[1]
scalar r2_trs_b2 = trs_b[2]

qui reg y x z
coefplot || m2, generate(lp_) nodraw
scalar r2_lp_ns = r(n_subgr)
scalar r2_lp_by1 = lp_by[1]
scalar r2_lp_by2 = lp_by[2]

coefplot m1 || || m2, nodraw
scalar r2_mid_ns = r(n_subgr)

coefplot , keep(x) || m2, nodraw
scalar r2_lc_ns = r(n_subgr)
scalar r2_lc_lbl_ok = (`"`r(labels)'"' == `"1 `"x"' 2 `"w"' 3 `"_cons"'"')

* --- P1-2: levels() numlist + cis/cism/byc/byco min-3 abbreviations ---
coefplot m1, levels(80(5)95) generate(nl1_) nodraw
scalar r2_nl1_nci = r(n_ci)
scalar r2_nl1_ll1 = nl1_ll1[1]
scalar r2_nl1_ll4 = nl1_ll4[1]

coefplot m1, levels(90, 95) nodraw
scalar r2_nl2_nci = r(n_ci)

coefplot m1, cis nodraw
scalar r2_cis_nci = r(n_ci)
coefplot m1, cism nodraw
scalar r2_cism_nci = r(n_ci)
coefplot m1, byc nodraw
scalar r2_byc_ns = r(n_subgr)
coefplot m1, byco nodraw
scalar r2_byco_ns = r(n_subgr)

* --- P1-3: positional e() lookup for df() and aux() + e() slices ---
program define _w2d_m14_post_align, eclass
    tempname b V a_perm a_sub a_col d_perm m2r
    matrix `b' = (0.3, 0.6, 0.1)
    matrix colnames `b' = x z _cons
    matrix `V' = (0.01,0,0 \ 0,0.04,0 \ 0,0,0.09)
    matrix rownames `V' = x z _cons
    matrix colnames `V' = x z _cons
    matrix `a_perm' = (99, 11, 55)
    matrix colnames `a_perm' = _cons x z
    matrix `a_sub' = (77)
    matrix colnames `a_sub' = z
    matrix `a_col' = (33 \ 22 \ 11)
    matrix rownames `a_col' = _cons z x
    matrix `d_perm' = (50, 4, 12)
    matrix colnames `d_perm' = _cons x z
    matrix `m2r' = (10, 20, 30 \ 40, 50, 60)
    matrix rownames `m2r' = r1 r2
    ereturn post `b' `V'
    ereturn matrix a_perm = `a_perm'
    ereturn matrix a_sub = `a_sub'
    ereturn matrix a_col = `a_col'
    ereturn matrix d_perm = `d_perm'
    ereturn matrix m2r = `m2r'
    ereturn scalar s_df = 6
    ereturn scalar s_aux = 42
    ereturn local cmd "mycmd"
end
_w2d_m14_post_align
coefplot ., df(d_perm) aux(a_perm a_sub a_col s_aux) generate(al_) nodraw
scalar r2_al_df1 = al_df[1]
scalar r2_al_df2 = al_df[2]
scalar r2_al_df3 = al_df[3]
scalar r2_al_a1_1 = al_aux1[1]
scalar r2_al_a1_2 = al_aux1[2]
scalar r2_al_a1_3 = al_aux1[3]
scalar r2_al_a2_m = missing(al_aux2[1]) & missing(al_aux2[2]) & missing(al_aux2[3])
scalar r2_al_a3_m = missing(al_aux3[1]) & missing(al_aux3[2]) & missing(al_aux3[3])
scalar r2_al_a4_m = missing(al_aux4[1]) & missing(al_aux4[2]) & missing(al_aux4[3])

coefplot ., df(s_df) generate(als_) nodraw
scalar r2_als_df_m = missing(als_df[1])

coefplot ., aux(m2r[2,]) generate(sl1_) nodraw
scalar r2_sl1_1 = sl1_aux1[1]
scalar r2_sl1_2 = sl1_aux1[2]
scalar r2_sl1_3 = sl1_aux1[3]

coefplot ., df(m2r[2,]) generate(sl2_) nodraw
scalar r2_sl2_df1 = sl2_df[1]
scalar r2_sl2_df3 = sl2_df[3]

capture coefplot ., aux(m2r[r2,]) nodraw
scalar r2_sl_bad_rc = _rc

* --- P2-1: disjoint auto-dodging, r(legend), r(labels) bycoefs, top-level \ ---
coefplot (m1, keep(z)) (m2, keep(w)), generate(dj1_) nodraw
scalar r2_dj1_at1 = dj1_at[1]
scalar r2_dj1_at2 = dj1_at[2]

coefplot (m1, keep(x) rescale(10) \ m2, keep(w) rescale(100)) (m3, keep(z)), generate(dj2_) nodraw
scalar r2_dj2_at1 = dj2_at[1]
scalar r2_dj2_at2 = dj2_at[2]
scalar r2_dj2_at3 = dj2_at[3]
scalar r2_dj2_leg_ok = (`"`r(legend)'"' == `"label(2 `"m1"') label(4 `"m3"') all order(2 4)"')

coefplot m1 || m2, nodraw
scalar r2_p2_leg_ok = (`"`r(legend)'"' == `"label(2 `"m1"') all order(2)"')

coefplot m1 m2, bycoefs nodraw
scalar r2_bc1_lbl_ok = (`"`r(labels)'"' == `"1 `"m1"'"')

coefplot m1 || m2, bycoefs nodraw
scalar r2_bc2_lbl_ok = (`"`r(labels)'"' == `"1 `"m1"' 2 `"m2"'"')

qui reg y x z
coefplot m1 \ m2, nodraw
scalar r2_bs_np = r(n_plots)
scalar r2_bs_leg_ok = (`"`r(legend)'"' == `"label(2 `"m1"') label(4 `"."') label(6 `"m2"') all order(2 4 6)"')

* --- P2-2: r() clear on error, repeated opts, invalid df, bare vs empty-paren, flag args ---
coefplot m1, nodraw
capture coefplot m1, citype(bogus) nodraw
scalar r2_err_r_clr = missing(r(n_plots)) & missing(r(n_subgr)) & missing(r(n_ci))

capture coefplot m1, rescale(x = 10) rescale(z = 20) nodraw
scalar r2_rep_rs_rc = _rc
capture coefplot m1, transform(x = 2*@) transform(z = 3*@) nodraw
scalar r2_rep_tr_rc = _rc
capture coefplot m1, df(5) df(10) nodraw
scalar r2_rep_df_rc = _rc
capture coefplot m1, citype(normal) citype(logit) nodraw
scalar r2_rep_ci_rc = _rc
capture coefplot m1, cismooth(n(4)) cismooth(n(5)) nodraw
scalar r2_rep_cs_rc = _rc
capture coefplot m1, aux(a) aux(b) nodraw
scalar r2_rep_ax_rc = _rc

capture coefplot m1, df(5 10) nodraw
scalar r2_df_2tok_rc = _rc
capture coefplot ., df(e(df_r)) nodraw
scalar r2_df_eret_rc = _rc

capture coefplot m1, rescale nodraw
scalar r2_bare_rs_rc = _rc
capture coefplot m1, transform nodraw
scalar r2_bare_tr_rc = _rc
capture coefplot m1, aux nodraw
scalar r2_bare_ax_rc = _rc
capture coefplot (m1, offset), nodraw
scalar r2_bare_of_rc = _rc
capture coefplot m1, df nodraw
scalar r2_bare_df_rc = _rc
capture coefplot m1, citype nodraw
scalar r2_bare_ci_rc = _rc
capture coefplot m1, levels nodraw
scalar r2_bare_lv_rc = _rc

coefplot m1, df() nodraw
scalar r2_emp_df_nci = r(n_ci)
coefplot m1, citype() nodraw
scalar r2_emp_ci_nci = r(n_ci)
coefplot m1, levels() nodraw
scalar r2_emp_lv_nci = r(n_ci)
coefplot m1, cismooth() nodraw
scalar r2_emp_cs_nci = r(n_ci)

capture coefplot m1, bycoefs(1) nodraw
scalar r2_flag_bc_rc = _rc
capture coefplot m1, generate(fresh_r2_) replace(1) nodraw
scalar r2_flag_rp_rc = _rc

* --- P3-1: UTF-8 in transform() and df(1e20) pval domain bound ---
coefplot m1, df(1e20) generate(huge_) nodraw
scalar r2_huge_ll_ok = !missing(huge_ll1[1])
scalar r2_huge_p_m = missing(huge_pval[1])

* --- P2-3: cii poisson fractional rate, _all, string scalar, legacy version 13 ---
clear
set obs 5
gen double xvar = 10
scalar sbad = "hello"

cii means 10 0.5, poisson
scalar r2_cii_po05_m = r(mean)
cii means 10 0.25, poisson
scalar r2_cii_po25_m = r(mean)
scalar r2_cii_po25_lb = r(lb)
scalar r2_cii_po25_ub = r(ub)

capture cii means _all 5 1
scalar r2_cii_all_rc = _rc
capture cii means sbad 5 1
scalar r2_cii_msbad_rc = _rc
capture cii proportions 10 sbad
scalar r2_cii_psbad_rc = _rc
capture cii variances 10 sbad
scalar r2_cii_vsbad_rc = _rc

version 13: cii xvar 5 1
scalar r2_v13_var_n = r(N)
capture version 13: cii -1.5 5 1
scalar r2_v13_neg15_rc = _rc
capture version 13: cii 10 unknown_ident
scalar r2_v13_punk2_rc = _rc
capture version 13: cii 10 5 unknown_ident
scalar r2_v13_munk3_rc = _rc
capture version 13: cii 10 unknown_ident, poisson
scalar r2_v13_pounk2_rc = _rc
version 13: cii 10 0.25, poisson
scalar r2_v13_porate_m = r(mean)
"#;
    let mut case = DiffCase::new("wave2d_m14_r2_closure", script)
        .with_reference_ssc_packages(["coefplot"])
        .tolerances(1e-5, 1e-6)
        .require_scalars([
            scalar_key::scalar("r2_tr_ns"),
            scalar_key::scalar("r2_tr_lbl_ok"),
            scalar_key::scalar("r2_trs_b1"),
            scalar_key::scalar("r2_trs_b2"),
            scalar_key::scalar("r2_lp_ns"),
            scalar_key::scalar("r2_lp_by1"),
            scalar_key::scalar("r2_lp_by2"),
            scalar_key::scalar("r2_mid_ns"),
            scalar_key::scalar("r2_lc_ns"),
            scalar_key::scalar("r2_lc_lbl_ok"),
            scalar_key::scalar("r2_nl1_nci"),
            scalar_key::scalar("r2_nl1_ll1"),
            scalar_key::scalar("r2_nl1_ll4"),
            scalar_key::scalar("r2_nl2_nci"),
            scalar_key::scalar("r2_cis_nci"),
            scalar_key::scalar("r2_cism_nci"),
            scalar_key::scalar("r2_byc_ns"),
            scalar_key::scalar("r2_byco_ns"),
            scalar_key::scalar("r2_al_df1"),
            scalar_key::scalar("r2_al_df2"),
            scalar_key::scalar("r2_al_df3"),
            scalar_key::scalar("r2_al_a1_1"),
            scalar_key::scalar("r2_al_a1_2"),
            scalar_key::scalar("r2_al_a1_3"),
            scalar_key::scalar("r2_al_a2_m"),
            scalar_key::scalar("r2_al_a3_m"),
            scalar_key::scalar("r2_al_a4_m"),
            scalar_key::scalar("r2_als_df_m"),
            scalar_key::scalar("r2_sl1_1"),
            scalar_key::scalar("r2_sl1_2"),
            scalar_key::scalar("r2_sl1_3"),
            scalar_key::scalar("r2_sl2_df1"),
            scalar_key::scalar("r2_sl2_df3"),
            scalar_key::scalar("r2_sl_bad_rc"),
            scalar_key::scalar("r2_dj1_at1"),
            scalar_key::scalar("r2_dj1_at2"),
            scalar_key::scalar("r2_dj2_at1"),
            scalar_key::scalar("r2_dj2_at2"),
            scalar_key::scalar("r2_dj2_at3"),
            scalar_key::scalar("r2_dj2_leg_ok"),
            scalar_key::scalar("r2_p2_leg_ok"),
            scalar_key::scalar("r2_bc1_lbl_ok"),
            scalar_key::scalar("r2_bc2_lbl_ok"),
            scalar_key::scalar("r2_bs_np"),
            scalar_key::scalar("r2_bs_leg_ok"),
            scalar_key::scalar("r2_err_r_clr"),
            scalar_key::scalar("r2_rep_rs_rc"),
            scalar_key::scalar("r2_rep_tr_rc"),
            scalar_key::scalar("r2_rep_df_rc"),
            scalar_key::scalar("r2_rep_ci_rc"),
            scalar_key::scalar("r2_rep_cs_rc"),
            scalar_key::scalar("r2_rep_ax_rc"),
            scalar_key::scalar("r2_df_2tok_rc"),
            scalar_key::scalar("r2_df_eret_rc"),
            scalar_key::scalar("r2_bare_rs_rc"),
            scalar_key::scalar("r2_bare_tr_rc"),
            scalar_key::scalar("r2_bare_ax_rc"),
            scalar_key::scalar("r2_bare_of_rc"),
            scalar_key::scalar("r2_bare_df_rc"),
            scalar_key::scalar("r2_bare_ci_rc"),
            scalar_key::scalar("r2_bare_lv_rc"),
            scalar_key::scalar("r2_emp_df_nci"),
            scalar_key::scalar("r2_emp_ci_nci"),
            scalar_key::scalar("r2_emp_lv_nci"),
            scalar_key::scalar("r2_emp_cs_nci"),
            scalar_key::scalar("r2_flag_bc_rc"),
            scalar_key::scalar("r2_flag_rp_rc"),
            scalar_key::scalar("r2_huge_ll_ok"),
            scalar_key::scalar("r2_huge_p_m"),
            scalar_key::scalar("r2_cii_po05_m"),
            scalar_key::scalar("r2_cii_po25_m"),
            scalar_key::scalar("r2_cii_po25_lb"),
            scalar_key::scalar("r2_cii_po25_ub"),
            scalar_key::scalar("r2_cii_all_rc"),
            scalar_key::scalar("r2_cii_msbad_rc"),
            scalar_key::scalar("r2_cii_psbad_rc"),
            scalar_key::scalar("r2_cii_vsbad_rc"),
            scalar_key::scalar("r2_v13_var_n"),
            scalar_key::scalar("r2_v13_neg15_rc"),
            scalar_key::scalar("r2_v13_punk2_rc"),
            scalar_key::scalar("r2_v13_munk3_rc"),
            scalar_key::scalar("r2_v13_pounk2_rc"),
            scalar_key::scalar("r2_v13_porate_m"),
        ]);
    if let Some(home) = std::env::var_os("HOME") {
        let ssc_plus = std::path::PathBuf::from(home).join(".cache/rustata-crater-v2/ssc-plus");
        if ssc_plus.join("stata.trk").is_file() {
            case = case.with_reference_plus_dir(ssc_plus);
        }
    }
    run_wave2d(&case);
}

#[test]
fn wave2d_m15_coefplot_cii_polish_and_outfile_runtogether_parity() {
    let script = r#"
clear all
set obs 40
gen double x = _n / 10
gen double z = mod(_n, 5) - 2
gen double w = sin(_n * 3)
gen double y = 0.5 + 0.25*x - 0.1*z + 0.2*w + 0.05*sin(_n)
qui reg y x z
est store m1
qui reg y x w
est store m2
qui reg y z w
est store m3

* ============================================================================
* 1. [P2-R2-1] coefplot df()/aux() column slices, whitespace in slices,
*    empty/2D slice rejection, and unsliced matrix-mode df(D)/aux(D)
* ============================================================================
program define _w2d_m15_add_e, eclass
    tempname m2r mcol
    matrix `m2r' = (1, 2, 3 \ 10, 20, 30)
    matrix `mcol' = (11, 22 \ 33, 44 \ 55, 66)
    matrix colnames `mcol' = c1 c2
    ereturn matrix m2r = `m2r'
    ereturn matrix mcol = `mcol'
end
qui reg y x z
_w2d_m15_add_e
est store me

coefplot me, aux(mcol[,1]) df(mcol[,2]) generate(ec1_) nodraw
scalar m15_ec1_a1 = ec1_aux1[1]
scalar m15_ec1_a2 = ec1_aux1[2]
scalar m15_ec1_a3 = ec1_aux1[3]
scalar m15_ec1_d1 = ec1_df[1]
scalar m15_ec1_d2 = ec1_df[2]
scalar m15_ec1_d3 = ec1_df[3]

coefplot me, df(m2r[2, ]) aux(m2r[2, ] mcol[ , 2 ]) generate(ec2_) nodraw
scalar m15_ec2_d1 = ec2_df[1]
scalar m15_ec2_d3 = ec2_df[3]
scalar m15_ec2_a1_1 = ec2_aux1[1]
scalar m15_ec2_a2_1 = ec2_aux2[1]
scalar m15_ec2_a2_3 = ec2_aux2[3]

coefplot me, df(mcol[ , 2 ]) aux(m2r[2] mcol[., 2] m2r[., 2]) generate(ec3_) nodraw
scalar m15_ec3_d1 = ec3_df[1]
scalar m15_ec3_a1_1 = ec3_aux1[1]
scalar m15_ec3_a2_1 = ec3_aux2[1]
scalar m15_ec3_a3_m = missing(ec3_aux3[1]) & missing(ec3_aux3[2]) & missing(ec3_aux3[3])

capture coefplot me, aux(m2r[,]) nodraw
scalar m15_e_aux_empty_rc = _rc
capture coefplot me, df(m2r[,]) nodraw
scalar m15_e_df_empty_rc = _rc
capture coefplot me, aux(m2r[1,2]) nodraw
scalar m15_e_aux_2d_rc = _rc
capture coefplot me, df(m2r[1,2]) nodraw
scalar m15_e_df_2d_rc = _rc
capture coefplot me, aux(mcol[,c1]) nodraw
scalar m15_e_aux_named_rc = _rc
capture coefplot me, df(mcol[,c1]) nodraw
scalar m15_e_df_named_rc = _rc

matrix M = (1.0, 2.0 \ 0.1, 0.2)
matrix colnames M = a b
matrix D = (12, 24 \ 36, 48)
matrix Dcol = (15 \ 25)
matrix D3 = (12, 24, 36)

coefplot matrix(M[1,]), se(2) df(D) aux(D) generate(mx1_) nodraw
scalar m15_mx1_d1 = mx1_df[1]
scalar m15_mx1_d2 = mx1_df[2]
scalar m15_mx1_a1 = mx1_aux1[1]
scalar m15_mx1_a2 = mx1_aux1[2]

coefplot matrix(M[1,]), se(2) df(D[2, ]) aux(D[2, ]) generate(mx2_) nodraw
scalar m15_mx2_d1 = mx2_df[1]
scalar m15_mx2_d2 = mx2_df[2]
scalar m15_mx2_a1 = mx2_aux1[1]
scalar m15_mx2_a2 = mx2_aux1[2]

coefplot matrix(M[1,]), se(2) df(Dcol) aux(Dcol D3) generate(mx3_) nodraw
scalar m15_mx3_d_m = missing(mx3_df[1]) & missing(mx3_df[2])
scalar m15_mx3_a1_m = missing(mx3_aux1[1]) & missing(mx3_aux1[2])
scalar m15_mx3_a2_m = missing(mx3_aux2[1]) & missing(mx3_aux2[2])

coefplot matrix(M[,1]), df(Dcol[,1]) aux(Dcol[,1]) generate(mx4_) nodraw
scalar m15_mx4_d1 = mx4_df[1]
scalar m15_mx4_d2 = mx4_df[2]
scalar m15_mx4_a1 = mx4_aux1[1]
scalar m15_mx4_a2 = mx4_aux1[2]

coefplot matrix(M[,1]), df(Dcol) generate(mx5_) nodraw
scalar m15_mx5_d_m = missing(mx5_df[1]) & missing(mx5_df[2])

capture coefplot matrix(M[1,]), df(D[,]) nodraw
scalar m15_m_df_empty_rc = _rc
capture coefplot matrix(M[1,]), aux(D[,]) nodraw
scalar m15_m_aux_empty_rc = _rc
capture coefplot matrix(M[1,]), df(D[1,2]) nodraw
scalar m15_m_df_2d_rc = _rc
capture coefplot matrix(M[1,]), aux(D[1,2]) nodraw
scalar m15_m_aux_2d_rc = _rc
capture coefplot matrix(M[1,2]), nodraw
scalar m15_m_spec_2d_rc = _rc
capture coefplot matrix(M[,]), nodraw
scalar m15_m_spec_empty_rc = _rc

* ============================================================================
* 2. [P2-R2-2] Multi-subgraph graph-wide auto-dodging, cumulative r(legend),
*    and bycoefs r(labels) with bylabel() / bylabels()
* ============================================================================
coefplot (m1, keep(x)) (m2, keep(x)) || (m1, keep(z)) (m2, keep(w)), generate(dg1_) nodraw
scalar m15_dg1_at1 = dg1_at[1]
scalar m15_dg1_at2 = dg1_at[2]
scalar m15_dg1_at3 = dg1_at[3]
scalar m15_dg1_at4 = dg1_at[4]

coefplot (m1, keep(x)) (m2, keep(x)) || (m1, keep(x)), generate(dg2_) nodraw
scalar m15_dg2_at1 = dg2_at[1]
scalar m15_dg2_at2 = dg2_at[2]
scalar m15_dg2_at3 = dg2_at[3]

coefplot (m1, keep(z)) (m2, keep(w)) || (m1, keep(z)) (m2, keep(w)), generate(dg3_) nodraw
scalar m15_dg3_at1 = dg3_at[1]
scalar m15_dg3_at2 = dg3_at[2]
scalar m15_dg3_at3 = dg3_at[3]
scalar m15_dg3_at4 = dg3_at[4]

coefplot (m1, levels(95 90)) (m2, level(99)), nodraw
scalar m15_leg1_ok = (`"`r(legend)'"' == `"label(3 `"m1"') label(5 `"m2"') all order(3 5)"')

coefplot (m1, noci) (m2, levels(95 90)) (m3, level(99)), nodraw
scalar m15_leg2_ok = (`"`r(legend)'"' == `"label(1 `"m1"') label(4 `"m2"') label(6 `"m3"') all order(1 4 6)"')

coefplot (m1, noci) || (m2, levels(95 90)), nodraw
scalar m15_leg3_ok = (`"`r(legend)'"' == `"label(3 `"m1"') all order(3)"')

coefplot (m1, noci) (m2, level(95)) || (m1, levels(95 90)) (m2, noci), nodraw
scalar m15_leg4_ok = (`"`r(legend)'"' == `"label(3 `"m1"') label(5 `"m2"') all order(3 5)"')

coefplot (m1, label("Model A")) (m2, label("Model B")), bycoefs nodraw
scalar m15_bl1_ok = (`"`r(labels)'"' == `"1 `"m1"'"')

coefplot (m1, label("L1")) || (m2, label("L2")), bycoefs nodraw
scalar m15_bl2_ok = (`"`r(labels)'"' == `"1 `"m1"' 2 `"m2"'"')

coefplot m1, bylabel("Sub 1") || m2, bylabel("Sub 2") || , bycoefs nodraw
scalar m15_bl3_ok = (`"`r(labels)'"' == `"1 `"Sub 1"' 2 `"Sub 2"'"')

coefplot m1 || m2, bylabels("B 1" "B 2") bycoefs nodraw
scalar m15_bl4_ok = (`"`r(labels)'"' == `"1 `"B 1"' 2 `"B 2"'"')

coefplot m1, bylabel("SG1") || m2, bylabel("SG2") || , bylabels("OnlyOne") bycoefs nodraw
scalar m15_bl5_ok = (`"`r(labels)'"' == `"1 `"OnlyOne"' 2 `"SG2"'"')

coefplot m1 || m2, bylabels(1 "First" 2 "Second") bycoefs nodraw
scalar m15_bl6_ok = (`"`r(labels)'"' == `"1 `"1"' 2 `"First"'"')

coefplot m1 || m2, bylabel("Glob") bycoefs nodraw
scalar m15_bl7_ok = (`"`r(labels)'"' == `"1 `"Glob"' 2 `"Glob"'"')

coefplot matrix(M[1,]) || matrix(M[2,]), bycoefs nodraw
scalar m15_bl8_ok = (`"`r(labels)'"' == `"1 `"M"' 2 `"M"'"')

qui reg y x z
coefplot . || m2, bycoefs nodraw
scalar m15_bl9_ok = (`"`r(labels)'"' == `"1 `"."' 2 `"m2"'"')

capture coefplot m1, bylabel("A") bylabel("B") bycoefs nodraw
scalar m15_bl_dup_rc = _rc
capture coefplot m1, bylabels("A") bylabels("B") bycoefs nodraw
scalar m15_bls_dup_rc = _rc

* ============================================================================
* 3. [P2-R2-3] cismooth()/generate() no-op, flag vs arg, repeated levels/offset
* ============================================================================
coefplot (m1, cismooth()), cismooth nodraw
scalar m15_cs_inh_nci = r(n_ci)
coefplot m1, cismooth cismooth(n(4)) nodraw
scalar m15_cs_fa_nci = r(n_ci)
coefplot m1, cismooth(n(4)) cismooth nodraw
scalar m15_cs_af_nci = r(n_ci)
coefplot m1, cismooth cismooth() nodraw
scalar m15_cs_fe_nci = r(n_ci)
coefplot m1, cismooth() cismooth nodraw
scalar m15_cs_ef_nci = r(n_ci)
coefplot (m1, cismooth(n(4))), cismooth nodraw
scalar m15_cs_ma_nci = r(n_ci)
coefplot (m1, cismooth), cismooth(n(4)) nodraw
scalar m15_cs_mf_nci = r(n_ci)
capture coefplot m1, cismooth cismooth nodraw
scalar m15_cs_ff_rc = _rc
capture coefplot m1, cismooth() cismooth() nodraw
scalar m15_cs_ee_rc = _rc

coefplot m1, generate() nodraw
capture confirm var __b
scalar m15_gen_emp_hasb = (_rc == 0)

coefplot m1, generate generate(gp1_) nodraw
capture confirm var __b
scalar m15_gen_fa_hasb = (_rc == 0)
capture confirm var gp1_b
scalar m15_gen_fa_hasp1 = (_rc == 0)

coefplot m1, generate() generate nodraw
capture confirm var __b
scalar m15_gen_ef_hasb = (_rc == 0)
drop __*

capture coefplot m1, generate(gp2_) generate(gp3_) nodraw
scalar m15_gen_aa_rc = _rc
capture coefplot m1, generate() generate(gp2_) nodraw
scalar m15_gen_ea_rc = _rc
capture coefplot m1, generate() generate() nodraw
scalar m15_gen_ee_rc = _rc
capture coefplot m1, generate generate nodraw
scalar m15_gen_ff_rc = _rc

capture coefplot m1, levels(95) level(90) nodraw
scalar m15_lv_rep1_rc = _rc
capture coefplot m1, level(95) levels(90) nodraw
scalar m15_lv_rep2_rc = _rc
capture coefplot m1, level(95) level(90) nodraw
scalar m15_lv_rep3_rc = _rc
capture coefplot m1, levels(95) levels(90) nodraw
scalar m15_lv_rep4_rc = _rc

capture coefplot m1, offset(0.1) offset(0.2) nodraw
scalar m15_of_rep1_rc = _rc
capture coefplot m1, offset() offset(0.2) nodraw
scalar m15_of_rep2_rc = _rc
capture coefplot m1, offset() offset() nodraw
scalar m15_of_rep3_rc = _rc

* ============================================================================
* 4. [P3-R2-1] cii non-numeric string scalar / legacy string var error codes
* ============================================================================
clear
set obs 3
gen str5 svar = "abc"
scalar s_txt = "hello"

capture cii means s_txt 1 2
scalar m15_cii_m1_rc = _rc
capture cii means 10 s_txt 2
scalar m15_cii_m2_rc = _rc
capture cii means 10 1 s_txt
scalar m15_cii_m3_rc = _rc
capture cii means s_txt 5, poisson
scalar m15_cii_po1_rc = _rc
capture cii means 10 s_txt, poisson
scalar m15_cii_po2_rc = _rc
capture cii proportions s_txt 5
scalar m15_cii_p1_rc = _rc
capture cii proportions 10 s_txt
scalar m15_cii_p2_rc = _rc
capture cii variances s_txt 5
scalar m15_cii_v1_rc = _rc
capture cii variances 10 s_txt
scalar m15_cii_v2_rc = _rc
capture version 13: cii s_txt 1 2
scalar m15_cii_v13_m1_rc = _rc
capture version 13: cii 10 s_txt 2
scalar m15_cii_v13_m2_rc = _rc
capture version 13: cii 10 1 s_txt
scalar m15_cii_v13_m3_rc = _rc
capture version 13: cii s_txt 5, poisson
scalar m15_cii_v13_po1_rc = _rc
capture version 13: cii 10 s_txt, poisson
scalar m15_cii_v13_po2_rc = _rc
capture version 13: cii s_txt 5
scalar m15_cii_v13_p1_rc = _rc
capture version 13: cii 10 s_txt
scalar m15_cii_v13_p2_rc = _rc
capture version 13: cii svar 1 2
scalar m15_cii_v13_sv1_rc = _rc
capture version 13: cii 10 svar
scalar m15_cii_v13_sv2_rc = _rc

* ============================================================================
* 5. outfile, runtogether — exact byte concatenation, option & error parity
* ============================================================================
clear
set obs 4
gen str10 s1 = "ab" in 1
replace s1 = "" in 2
replace s1 = "café" in 3
replace s1 = "skip" in 4
format s1 %-12s
gen str6 s2 = "  " in 1
replace s2 = "cd " in 2
replace s2 = "!" in 3
replace s2 = "no" in 4
gen strL sl = `"x"y"' in 1
replace sl = "z" + char(9) + "w" in 2
replace sl = "" in 3
replace sl = "end" in 4
gen byte keep_row = (_n != 2)
gen double numx = _n

* Exact raw concatenation across str# + strL (no padding, quoting, trimming)
outfile s1 s2 sl using "rt_all.txt", runtogether replace
file open fh using "rt_all.txt", read
file read fh l1
local e1 = r(eof)
file read fh l2
local e2 = r(eof)
file read fh l3
local e3 = r(eof)
file read fh l4
local e4 = r(eof)
file read fh l5
local e5 = r(eof)
file close fh
scalar m15_rt_all_ok = (`e1' == 0) & (`e2' == 0) & (`e3' == 0) & (`e4' == 0) & (`e5' == 1) ///
    & (`"`l1'"' == `"ab  x"y"') ///
    & (`"`l2'"' == ("cd z" + char(9) + "w")) ///
    & (`"`l3'"' == "café!") ///
    & (`"`l4'"' == "skipnoend")
scalar m15_rt_all_len = strlen(`"`l1'"') + strlen(`"`l2'"') + strlen(`"`l3'"') + strlen(`"`l4'"') + 4

* if / in filtering
outfile s1 s2 using "rt_sub.txt" if keep_row in 1/3, runtogether replace
file open fh using "rt_sub.txt", read
file read fh s1l
local se1 = r(eof)
file read fh s2l
local se2 = r(eof)
file read fh s3l
local se3 = r(eof)
file close fh
scalar m15_rt_sub_ok = (`se1' == 0) & (`se2' == 0) & (`se3' == 1) ///
    & (`"`s1l'"' == "ab  ") ///
    & (`"`s2l'"' == "café!")

* Default .raw extension and r(602) without replace
outfile s1 using "rt_defext" in 1/1, runtogether replace
file open fh using "rt_defext.raw", read
file read fh dl1
local de1 = r(eof)
file read fh dl2
local de2 = r(eof)
file close fh
scalar m15_rt_def_ok = (`de1' == 0) & (`de2' == 1) & (`"`dl1'"' == "ab")
capture outfile s1 using "rt_defext" in 1/1, runtogether
scalar m15_rt_602_rc = _rc

* Numeric var -> r(109) before r(602), even on if 0, leaving existing file untouched
capture outfile s1 numx using "rt_defext", runtogether
scalar m15_rt_109_vs_602_rc = _rc
capture outfile s1 numx using "rt_defext" if 0, runtogether replace
scalar m15_rt_109_if0_rc = _rc
file open fh using "rt_defext.raw", read
file read fh kl1
local ke1 = r(eof)
file read fh kl2
local ke2 = r(eof)
file close fh
scalar m15_rt_109_untouched = (`ke1' == 0) & (`ke2' == 1) & (`"`kl1'"' == "ab")
capture outfile using "rt_omitted.raw", runtogether replace
scalar m15_rt_omitted_109_rc = _rc

* if-expression error precedes r(109)
capture outfile s1 numx using "rt_badif.raw" if nosuchvar, runtogether replace
scalar m15_rt_badif_111_rc = _rc

* if 0 on string-only varlist -> 0 bytes (immediate EOF)
outfile s1 s2 using "rt_if0_ok.raw" if 0, runtogether replace
file open fh using "rt_if0_ok.raw", read
file read fh if0l
local if0_eof = r(eof)
file close fh
scalar m15_rt_if0_len = cond(`if0_eof' == 1, 0, strlen(`"`if0l'"') + 1)

* Exact option syntax & incompatibility rules -> all r(198)
capture outfile s1 using "rt_opt.raw", run replace
scalar m15_rt_opt_run_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogethe replace
scalar m15_rt_opt_abbr_rc = _rc
capture outfile s1 using "rt_opt.raw", Runtogether replace
scalar m15_rt_opt_case_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether(1) replace
scalar m15_rt_opt_arg_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether runtogether replace
scalar m15_rt_opt_dup_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether noquote replace
scalar m15_rt_opt_nq_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether nolabel replace
scalar m15_rt_opt_nl_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether comma replace
scalar m15_rt_opt_co_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether wide replace
scalar m15_rt_opt_wi_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether dictionary replace
scalar m15_rt_opt_di_rc = _rc
capture outfile s1 using "rt_opt.raw", dictionary runtogether replace
scalar m15_rt_opt_di2_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether missing replace
scalar m15_rt_opt_mi_rc = _rc
capture outfile s1 using "rt_opt.raw", missing runtogether replace
scalar m15_rt_opt_mi2_rc = _rc
capture outfile s1 using "rt_opt.raw", runtogether rjs replace
scalar m15_rt_opt_rjs_rc = _rc

* Empty 0-var 0-obs and 0-var 2-obs datasets
clear
outfile using "rt_empty0.raw", runtogether replace
file open fh using "rt_empty0.raw", read
file read fh e0l
local e0_eof = r(eof)
file close fh
scalar m15_rt_empty0_len = cond(`e0_eof' == 1, 0, strlen(`"`e0l'"') + 1)
set obs 2
outfile using "rt_empty2.raw", runtogether replace
file open fh using "rt_empty2.raw", read
file read fh e2l1
local e2_1 = r(eof)
file read fh e2l2
local e2_2 = r(eof)
file read fh e2l3
local e2_3 = r(eof)
file close fh
scalar m15_rt_empty2_ok = (`e2_1' == 0) & (`e2_2' == 0) & (`e2_3' == 1) ///
    & (`"`e2l1'"' == "") & (`"`e2l2'"' == "")
"#;
    let mut case = DiffCase::new(
        "wave2d_m15_coefplot_cii_polish_and_outfile_runtogether",
        script,
    )
    .with_reference_ssc_packages(["coefplot"])
    .tolerances(1e-5, 1e-6)
    .require_scalars([
        // [P2-R2-1]
        scalar_key::scalar("m15_ec1_a1"),
        scalar_key::scalar("m15_ec1_a2"),
        scalar_key::scalar("m15_ec1_a3"),
        scalar_key::scalar("m15_ec1_d1"),
        scalar_key::scalar("m15_ec1_d2"),
        scalar_key::scalar("m15_ec1_d3"),
        scalar_key::scalar("m15_ec2_d1"),
        scalar_key::scalar("m15_ec2_d3"),
        scalar_key::scalar("m15_ec2_a1_1"),
        scalar_key::scalar("m15_ec2_a2_1"),
        scalar_key::scalar("m15_ec2_a2_3"),
        scalar_key::scalar("m15_ec3_d1"),
        scalar_key::scalar("m15_ec3_a1_1"),
        scalar_key::scalar("m15_ec3_a2_1"),
        scalar_key::scalar("m15_ec3_a3_m"),
        scalar_key::scalar("m15_e_aux_empty_rc"),
        scalar_key::scalar("m15_e_df_empty_rc"),
        scalar_key::scalar("m15_e_aux_2d_rc"),
        scalar_key::scalar("m15_e_df_2d_rc"),
        scalar_key::scalar("m15_e_aux_named_rc"),
        scalar_key::scalar("m15_e_df_named_rc"),
        scalar_key::scalar("m15_mx1_d1"),
        scalar_key::scalar("m15_mx1_d2"),
        scalar_key::scalar("m15_mx1_a1"),
        scalar_key::scalar("m15_mx1_a2"),
        scalar_key::scalar("m15_mx2_d1"),
        scalar_key::scalar("m15_mx2_d2"),
        scalar_key::scalar("m15_mx2_a1"),
        scalar_key::scalar("m15_mx2_a2"),
        scalar_key::scalar("m15_mx3_d_m"),
        scalar_key::scalar("m15_mx3_a1_m"),
        scalar_key::scalar("m15_mx3_a2_m"),
        scalar_key::scalar("m15_mx4_d1"),
        scalar_key::scalar("m15_mx4_d2"),
        scalar_key::scalar("m15_mx4_a1"),
        scalar_key::scalar("m15_mx4_a2"),
        scalar_key::scalar("m15_mx5_d_m"),
        scalar_key::scalar("m15_m_df_empty_rc"),
        scalar_key::scalar("m15_m_aux_empty_rc"),
        scalar_key::scalar("m15_m_df_2d_rc"),
        scalar_key::scalar("m15_m_aux_2d_rc"),
        scalar_key::scalar("m15_m_spec_2d_rc"),
        scalar_key::scalar("m15_m_spec_empty_rc"),
        // [P2-R2-2]
        scalar_key::scalar("m15_dg1_at1"),
        scalar_key::scalar("m15_dg1_at2"),
        scalar_key::scalar("m15_dg1_at3"),
        scalar_key::scalar("m15_dg1_at4"),
        scalar_key::scalar("m15_dg2_at1"),
        scalar_key::scalar("m15_dg2_at2"),
        scalar_key::scalar("m15_dg2_at3"),
        scalar_key::scalar("m15_dg3_at1"),
        scalar_key::scalar("m15_dg3_at2"),
        scalar_key::scalar("m15_dg3_at3"),
        scalar_key::scalar("m15_dg3_at4"),
        scalar_key::scalar("m15_leg1_ok"),
        scalar_key::scalar("m15_leg2_ok"),
        scalar_key::scalar("m15_leg3_ok"),
        scalar_key::scalar("m15_leg4_ok"),
        scalar_key::scalar("m15_bl1_ok"),
        scalar_key::scalar("m15_bl2_ok"),
        scalar_key::scalar("m15_bl3_ok"),
        scalar_key::scalar("m15_bl4_ok"),
        scalar_key::scalar("m15_bl5_ok"),
        scalar_key::scalar("m15_bl6_ok"),
        scalar_key::scalar("m15_bl7_ok"),
        scalar_key::scalar("m15_bl8_ok"),
        scalar_key::scalar("m15_bl9_ok"),
        scalar_key::scalar("m15_bl_dup_rc"),
        scalar_key::scalar("m15_bls_dup_rc"),
        // [P2-R2-3]
        scalar_key::scalar("m15_cs_inh_nci"),
        scalar_key::scalar("m15_cs_fa_nci"),
        scalar_key::scalar("m15_cs_af_nci"),
        scalar_key::scalar("m15_cs_fe_nci"),
        scalar_key::scalar("m15_cs_ef_nci"),
        scalar_key::scalar("m15_cs_ma_nci"),
        scalar_key::scalar("m15_cs_mf_nci"),
        scalar_key::scalar("m15_cs_ff_rc"),
        scalar_key::scalar("m15_cs_ee_rc"),
        scalar_key::scalar("m15_gen_emp_hasb"),
        scalar_key::scalar("m15_gen_fa_hasb"),
        scalar_key::scalar("m15_gen_fa_hasp1"),
        scalar_key::scalar("m15_gen_ef_hasb"),
        scalar_key::scalar("m15_gen_aa_rc"),
        scalar_key::scalar("m15_gen_ea_rc"),
        scalar_key::scalar("m15_gen_ee_rc"),
        scalar_key::scalar("m15_gen_ff_rc"),
        scalar_key::scalar("m15_lv_rep1_rc"),
        scalar_key::scalar("m15_lv_rep2_rc"),
        scalar_key::scalar("m15_lv_rep3_rc"),
        scalar_key::scalar("m15_lv_rep4_rc"),
        scalar_key::scalar("m15_of_rep1_rc"),
        scalar_key::scalar("m15_of_rep2_rc"),
        scalar_key::scalar("m15_of_rep3_rc"),
        // [P3-R2-1]
        scalar_key::scalar("m15_cii_m1_rc"),
        scalar_key::scalar("m15_cii_m2_rc"),
        scalar_key::scalar("m15_cii_m3_rc"),
        scalar_key::scalar("m15_cii_po1_rc"),
        scalar_key::scalar("m15_cii_po2_rc"),
        scalar_key::scalar("m15_cii_p1_rc"),
        scalar_key::scalar("m15_cii_p2_rc"),
        scalar_key::scalar("m15_cii_v1_rc"),
        scalar_key::scalar("m15_cii_v2_rc"),
        scalar_key::scalar("m15_cii_v13_m1_rc"),
        scalar_key::scalar("m15_cii_v13_m2_rc"),
        scalar_key::scalar("m15_cii_v13_m3_rc"),
        scalar_key::scalar("m15_cii_v13_po1_rc"),
        scalar_key::scalar("m15_cii_v13_po2_rc"),
        scalar_key::scalar("m15_cii_v13_p1_rc"),
        scalar_key::scalar("m15_cii_v13_p2_rc"),
        scalar_key::scalar("m15_cii_v13_sv1_rc"),
        scalar_key::scalar("m15_cii_v13_sv2_rc"),
        // outfile, runtogether
        scalar_key::scalar("m15_rt_all_ok"),
        scalar_key::scalar("m15_rt_all_len"),
        scalar_key::scalar("m15_rt_sub_ok"),
        scalar_key::scalar("m15_rt_def_ok"),
        scalar_key::scalar("m15_rt_602_rc"),
        scalar_key::scalar("m15_rt_109_vs_602_rc"),
        scalar_key::scalar("m15_rt_109_if0_rc"),
        scalar_key::scalar("m15_rt_109_untouched"),
        scalar_key::scalar("m15_rt_omitted_109_rc"),
        scalar_key::scalar("m15_rt_badif_111_rc"),
        scalar_key::scalar("m15_rt_if0_len"),
        scalar_key::scalar("m15_rt_opt_run_rc"),
        scalar_key::scalar("m15_rt_opt_abbr_rc"),
        scalar_key::scalar("m15_rt_opt_case_rc"),
        scalar_key::scalar("m15_rt_opt_arg_rc"),
        scalar_key::scalar("m15_rt_opt_dup_rc"),
        scalar_key::scalar("m15_rt_opt_nq_rc"),
        scalar_key::scalar("m15_rt_opt_nl_rc"),
        scalar_key::scalar("m15_rt_opt_co_rc"),
        scalar_key::scalar("m15_rt_opt_wi_rc"),
        scalar_key::scalar("m15_rt_opt_di_rc"),
        scalar_key::scalar("m15_rt_opt_di2_rc"),
        scalar_key::scalar("m15_rt_opt_mi_rc"),
        scalar_key::scalar("m15_rt_opt_mi2_rc"),
        scalar_key::scalar("m15_rt_opt_rjs_rc"),
        scalar_key::scalar("m15_rt_empty0_len"),
        scalar_key::scalar("m15_rt_empty2_ok"),
    ]);
    if let Some(home) = std::env::var_os("HOME") {
        let ssc_plus = std::path::PathBuf::from(home).join(".cache/rustata-crater-v2/ssc-plus");
        if ssc_plus.join("stata.trk").is_file() {
            case = case.with_reference_plus_dir(ssc_plus);
        }
    }
    run_wave2d(&case);
}

#[test]
fn wave2d_m15_r2_closure_parity() {
    let script = r#"
clear all
set obs 40
gen double x = _n / 10
gen double z = mod(_n, 5) - 2
gen double w = sin(_n * 3)
gen double y = 0.5 + 0.25*x - 0.1*z + 0.2*w + 0.05*sin(_n)
qui reg y x z
est store m1
qui reg y x w
est store m2
qui reg y z w
est store m3

program define _w2d_m15r2_add_e, eclass
    tempname m2r mcol
    matrix `m2r' = (1, 2, 3 \ 10, 20, 30)
    matrix `mcol' = (11, 22 \ 33, 44 \ 55, 66)
    ereturn matrix m2r = `m2r'
    ereturn matrix mcol = `mcol'
end
qui reg y x z
_w2d_m15r2_add_e
est store me

* --- P1-1: Matrix-mode aux() numeric base_mat vs external matrix name ---
matrix M2 = (1.0, 2.0 \ 0.1, 0.2 \ 5.0, 6.0)
matrix colnames M2 = a b
matrix rownames M2 = b D ronly
matrix D = (99, 88 \ 77, 66)

coefplot matrix(M2[1,]), se(2) df(D) aux("D" D "ronly" ronly 3 "2") generate(qm_) nodraw
scalar r2_p11_df1 = qm_df[1]
scalar r2_p11_a1 = qm_aux1[1]
scalar r2_p11_a2 = qm_aux2[1]
scalar r2_p11_a3_m = missing(qm_aux3[1])
scalar r2_p11_a4_m = missing(qm_aux4[1])
scalar r2_p11_a5 = qm_aux5[1]
scalar r2_p11_a6 = qm_aux6[1]

capture coefplot matrix(M2[1,]), se(2) aux(0) nodraw
scalar r2_p11_a0_rc = _rc
capture coefplot matrix(M2[1,]), se(2) aux(-1) nodraw
scalar r2_p11_aneg_rc = _rc
capture coefplot matrix(M2[1,]), se(2) aux(1.5) nodraw
scalar r2_p11_afl_rc = _rc

* --- P1-2: Out-of-bounds slice subscripts -> r(503) ---
capture coefplot me, df(m2r[3,]) nodraw
scalar r2_p12_edf_rc = _rc
capture coefplot me, aux(mcol[,3]) nodraw
scalar r2_p12_eaux_rc = _rc
capture coefplot me, df(mcol[4,]) nodraw
scalar r2_p12_edim_rc = _rc
capture coefplot me, aux(m2r[,4]) nodraw
scalar r2_p12_eadim_rc = _rc
capture coefplot matrix(M2[1,]), df(D[3,]) nodraw
scalar r2_p12_mdf_rc = _rc
capture coefplot matrix(M2[1,]), aux(4) nodraw
scalar r2_p12_maux_rc = _rc
capture coefplot matrix(M2[99,]), nodraw
scalar r2_p12_mspec_rc = _rc

* --- P2-1: matrix()/df()/aux() slice tokenization & error codes ---
capture coefplot matrix(M2[1), nodraw
scalar r2_p21_uncl1_rc = _rc
capture coefplot matrix(M2[1) , nodraw
scalar r2_p21_uncl2_rc = _rc
capture coefplot matrix(M2[b,]), nodraw
scalar r2_p21_named1_rc = _rc
capture coefplot (matrix(M2[b,])), nodraw
scalar r2_p21_named2_rc = _rc
capture coefplot matrix(M2["b",]), nodraw
scalar r2_p21_qname_rc = _rc
capture coefplot matrix(M2[1, ]), nodraw
scalar r2_p21_barews_rc = _rc
coefplot (matrix(M2[1, ])), generate(pws_) nodraw
scalar r2_p21_parws_b1 = pws_b[1]

coefplot me, df(m2r [2,]) aux(m2r [2,]) generate(spb_) nodraw
scalar r2_p21_spb_df1 = spb_df[1]
scalar r2_p21_spb_a1 = spb_aux1[1]

coefplot me, df(m2r[1.5,]) aux(mcol[,1.5]) generate(flt_) nodraw
scalar r2_p21_flt_df1 = flt_df[1]
scalar r2_p21_flt_a1 = flt_aux1[1]
coefplot matrix(M2[1.5,]), generate(mfl_) nodraw
scalar r2_p21_mfl_b1 = mfl_b[1]

capture coefplot me, df(m2r[0,]) nodraw
scalar r2_p21_z_rc = _rc
capture coefplot me, df(m2r[-1,]) nodraw
scalar r2_p21_neg_rc = _rc
capture coefplot matrix(M2[0,]), nodraw
scalar r2_p21_mz_rc = _rc
capture coefplot matrix(M2[-1,]), nodraw
scalar r2_p21_mneg_rc = _rc
capture coefplot matrix(), nodraw
scalar r2_p21_mempty_rc = _rc

* --- P2-2: model-scope bylabel, bylabels subopt, bylabel formatting, \-merge dodge, empty legend ---
capture coefplot (m1, bylabel("ModBL")) || m2, bycoefs nodraw
scalar r2_p22_modbl_rc = _rc
capture coefplot m1 || m2, bylabels("A" "B", box) bycoefs nodraw
scalar r2_p22_subopt_rc = _rc

coefplot m1, bylabel("") bycoefs nodraw
scalar r2_p22_bl_empq_ok = (`"`r(labels)'"' == `"1 `""""'"')
coefplot m1, bylabel() bycoefs nodraw
scalar r2_p22_bl_emp_ok = (`"`r(labels)'"' == `"1 `"m1"'"')
coefplot m1, bylabel("Line 1" "Line 2", box) bycoefs nodraw
scalar r2_p22_bl_multi_ok = (`"`r(labels)'"' == `"1 `""Line 1" "Line 2", box"'"')

coefplot (m1, keep(x) \ m2, keep(x)) (m3, keep(z)), generate(ov1_) nodraw
scalar r2_p22_ov1_at1 = ov1_at[1]
scalar r2_p22_ov1_at2 = ov1_at[2]
scalar r2_p22_ov1_at3 = ov1_at[3]

coefplot (m1, keep(nonexistent) levels(95 90)) (m2, keep(x)), nodraw
scalar r2_p22_empleg_ok = (`"`r(legend)'"' == `"label(1 `"1"') label(3 `"m2"') all order(1 3)"')

* --- P2-3: Per-plot cismooth sticky inheritance across subgraphs ---
coefplot m1, cismooth(n(6)) || m2 || , cismooth(n(10)) generate(cs1_) nodraw
scalar r2_p23_s1_nci = r(n_ci)
scalar r2_p23_s1_leg_ok = (`"`r(legend)'"' == `"label(7 `"m1"') all order(7)"')

coefplot m1, cismooth(n(6)) || m2, cismooth(n(8)) || , cismooth(n(10)) generate(cs2_) nodraw
scalar r2_p23_s2_nci = r(n_ci)
scalar r2_p23_s2_leg_ok = (`"`r(legend)'"' == `"label(9 `"m1"') all order(9)"')

coefplot (m1, cismooth(n(6))) (m2, cismooth(n(4))) || (m1) (m2) || , cismooth(n(10)) generate(cs3_) nodraw
scalar r2_p23_s3_nci = r(n_ci)
scalar r2_p23_s3_leg_ok = (`"`r(legend)'"' == `"label(7 `"m1"') label(12 `"m2"') all order(7 12)"')

* --- P3-2: coefplot option case sensitivity ---
capture coefplot m1, BYLABEL("X") bycoefs nodraw
scalar r2_p32_bl_rc = _rc
capture coefplot m1 || m2, BYLABELS("A" "B") bycoefs nodraw
scalar r2_p32_bls_rc = _rc
capture coefplot m1, LEVEL(90) nodraw
scalar r2_p32_lv_rc = _rc
capture coefplot m1, LEVELS(90) nodraw
scalar r2_p32_lvs_rc = _rc
capture coefplot m1, OFFSET(0.1) nodraw
scalar r2_p32_of_rc = _rc

* --- P3-1: cii empty/whitespace/missing-literal string scalars ---
clear
set obs 2
scalar s_emp = ""
scalar s_spc = "   "
scalar s_dot = "."
scalar s_dota = ".a"

capture cii means s_emp 1 2
scalar r2_p31_emp_m1_rc = _rc
capture cii means 10 s_emp 2
scalar r2_p31_emp_m2_rc = _rc
capture cii means s_spc 5, poisson
scalar r2_p31_spc_po1_rc = _rc
capture cii means 10 s_spc, poisson
scalar r2_p31_spc_po2_rc = _rc
capture cii means s_dot 1 2
scalar r2_p31_dot_m1_rc = _rc
capture cii means s_dota 5, poisson
scalar r2_p31_dota_po1_rc = _rc
capture version 13: cii s_emp 1 2
scalar r2_p31_v13_emp_rc = _rc

* --- P1-3 & P3-2: outfile repeated vars, replace validation, empty path, varlist precedence ---
clear
set obs 2
gen str4 s1 = "ab" in 1
replace s1 = "cd" in 2
gen str4 s2 = "XY" in 1
replace s2 = "ZW" in 2

outfile s1 s2 s1 using "r2_rep_rt.raw", runtogether replace
file open fh using "r2_rep_rt.raw", read
file read fh rl1
local re1 = r(eof)
file read fh rl2
local re2 = r(eof)
file read fh rl3
local re3 = r(eof)
file close fh
scalar r2_p13_rep_rt_ok = (`re1' == 0) & (`re2' == 0) & (`re3' == 1) ///
    & (`"`rl1'"' == "abXYab") & (`"`rl2'"' == "cdZWcd")

outfile s1 s1 using "r2_rep_norm.raw", comma replace
file open fh using "r2_rep_norm.raw", read
file read fh nl1
local ne1 = r(eof)
file read fh nl2
local ne2 = r(eof)
file read fh nl3
local ne3 = r(eof)
file close fh
scalar r2_p13_rep_norm_ok = (`ne1' == 0) & (`ne2' == 0) & (`ne3' == 1) ///
    & (`"`nl1'"' == `""ab","ab""') & (`"`nl2'"' == `""cd","cd""')

capture outfile s1 using "r2_opt.raw", runtogether REPLACE
scalar r2_p32_up_repl_rc = _rc
capture outfile s1 using "r2_opt.raw", runtogether replace()
scalar r2_p32_arg_repl_rc = _rc
capture outfile s1 using "r2_opt.raw", runtogether replace replace
scalar r2_p32_dup_repl_rc = _rc
capture outfile s1 using "", runtogether replace
scalar r2_p32_empty_file_rc = _rc
capture outfile nosuch using "r2_opt.raw", runtogether comma replace
scalar r2_p32_nosuch_combo_rc = _rc
capture outfile nosuch using "r2_opt.raw", runtogether bogus
scalar r2_p32_nosuch_bogus_rc = _rc
"#;
    let mut case = DiffCase::new("wave2d_m15_r2_closure", script)
        .with_reference_ssc_packages(["coefplot"])
        .tolerances(1e-5, 1e-6)
        .require_scalars([
            // P1-1
            scalar_key::scalar("r2_p11_df1"),
            scalar_key::scalar("r2_p11_a1"),
            scalar_key::scalar("r2_p11_a2"),
            scalar_key::scalar("r2_p11_a3_m"),
            scalar_key::scalar("r2_p11_a4_m"),
            scalar_key::scalar("r2_p11_a5"),
            scalar_key::scalar("r2_p11_a6"),
            scalar_key::scalar("r2_p11_a0_rc"),
            scalar_key::scalar("r2_p11_aneg_rc"),
            scalar_key::scalar("r2_p11_afl_rc"),
            // P1-2
            scalar_key::scalar("r2_p12_edf_rc"),
            scalar_key::scalar("r2_p12_eaux_rc"),
            scalar_key::scalar("r2_p12_edim_rc"),
            scalar_key::scalar("r2_p12_eadim_rc"),
            scalar_key::scalar("r2_p12_mdf_rc"),
            scalar_key::scalar("r2_p12_maux_rc"),
            scalar_key::scalar("r2_p12_mspec_rc"),
            // P2-1
            scalar_key::scalar("r2_p21_uncl1_rc"),
            scalar_key::scalar("r2_p21_uncl2_rc"),
            scalar_key::scalar("r2_p21_named1_rc"),
            scalar_key::scalar("r2_p21_named2_rc"),
            scalar_key::scalar("r2_p21_qname_rc"),
            scalar_key::scalar("r2_p21_barews_rc"),
            scalar_key::scalar("r2_p21_parws_b1"),
            scalar_key::scalar("r2_p21_spb_df1"),
            scalar_key::scalar("r2_p21_spb_a1"),
            scalar_key::scalar("r2_p21_flt_df1"),
            scalar_key::scalar("r2_p21_flt_a1"),
            scalar_key::scalar("r2_p21_mfl_b1"),
            scalar_key::scalar("r2_p21_z_rc"),
            scalar_key::scalar("r2_p21_neg_rc"),
            scalar_key::scalar("r2_p21_mz_rc"),
            scalar_key::scalar("r2_p21_mneg_rc"),
            scalar_key::scalar("r2_p21_mempty_rc"),
            // P2-2
            scalar_key::scalar("r2_p22_modbl_rc"),
            scalar_key::scalar("r2_p22_subopt_rc"),
            scalar_key::scalar("r2_p22_bl_empq_ok"),
            scalar_key::scalar("r2_p22_bl_emp_ok"),
            scalar_key::scalar("r2_p22_bl_multi_ok"),
            scalar_key::scalar("r2_p22_ov1_at1"),
            scalar_key::scalar("r2_p22_ov1_at2"),
            scalar_key::scalar("r2_p22_ov1_at3"),
            scalar_key::scalar("r2_p22_empleg_ok"),
            // P2-3
            scalar_key::scalar("r2_p23_s1_nci"),
            scalar_key::scalar("r2_p23_s1_leg_ok"),
            scalar_key::scalar("r2_p23_s2_nci"),
            scalar_key::scalar("r2_p23_s2_leg_ok"),
            scalar_key::scalar("r2_p23_s3_nci"),
            scalar_key::scalar("r2_p23_s3_leg_ok"),
            // P3-2 (coefplot)
            scalar_key::scalar("r2_p32_bl_rc"),
            scalar_key::scalar("r2_p32_bls_rc"),
            scalar_key::scalar("r2_p32_lv_rc"),
            scalar_key::scalar("r2_p32_lvs_rc"),
            scalar_key::scalar("r2_p32_of_rc"),
            // P3-1 (cii)
            scalar_key::scalar("r2_p31_emp_m1_rc"),
            scalar_key::scalar("r2_p31_emp_m2_rc"),
            scalar_key::scalar("r2_p31_spc_po1_rc"),
            scalar_key::scalar("r2_p31_spc_po2_rc"),
            scalar_key::scalar("r2_p31_dot_m1_rc"),
            scalar_key::scalar("r2_p31_dota_po1_rc"),
            scalar_key::scalar("r2_p31_v13_emp_rc"),
            // P1-3 & P3-2 (outfile)
            scalar_key::scalar("r2_p13_rep_rt_ok"),
            scalar_key::scalar("r2_p13_rep_norm_ok"),
            scalar_key::scalar("r2_p32_up_repl_rc"),
            scalar_key::scalar("r2_p32_arg_repl_rc"),
            scalar_key::scalar("r2_p32_dup_repl_rc"),
            scalar_key::scalar("r2_p32_empty_file_rc"),
            scalar_key::scalar("r2_p32_nosuch_combo_rc"),
            scalar_key::scalar("r2_p32_nosuch_bogus_rc"),
        ]);
    if let Some(home) = std::env::var_os("HOME") {
        let ssc_plus = std::path::PathBuf::from(home).join(".cache/rustata-crater-v2/ssc-plus");
        if ssc_plus.join("stata.trk").is_file() {
            case = case.with_reference_plus_dir(ssc_plus);
        }
    }
    run_wave2d(&case);
}

#[test]
fn wave2d_m16_c_filename_export_delimited_and_m15_polish_parity() {
    let script = r#"
* ============================================================================
* 1. c(filename) / $S_FN / c(filedate) / $S_FNDATE / c(changed) parity
* ============================================================================
clear
scalar m16_init_fn_empty = (`"`c(filename)'"' == "") & (`"$S_FN"' == "")
scalar m16_init_fd_empty = (`"`c(filedate)'"' == "") & (`"$S_FNDATE"' == "")
scalar m16_init_changed = c(changed)

set obs 4
gen double x = _n
gen double y = x * 2
scalar m16_gen_changed = c(changed)
scalar m16_gen_fn_empty = (`"`c(filename)'"' == "") & (`"`c(filedate)'"' == "")

* save appends .dta for bare relative path and sets c(filename), $S_FN, c(filedate), $S_FNDATE
save "m16_rel", replace
scalar m16_save_rel_fn_ok = (`"`c(filename)'"' == "m16_rel.dta") & (`"$S_FN"' == "m16_rel.dta")
scalar m16_save_rel_fd_ok = (strlen(`"`c(filedate)'"') == 17) & (`"`c(filedate)'"' == `"$S_FNDATE"')
scalar m16_save_rel_changed = c(changed)

* failed save (r(602)) preserves prior c(filename), c(filedate), and c(changed)
replace y = y + 1
capture save "m16_rel.dta"
scalar m16_save_r602_rc = _rc
scalar m16_save_r602_keep = (`"`c(filename)'"' == "m16_rel.dta") & (strlen(`"`c(filedate)'"') == 17) & (c(changed) == 1)

* XML .dta with tricky dataset label containing </header><timestamp> still round-trips c(filedate)
label data "</header><timestamp>fake"
save "m16_tricky.dta", replace
clear
use "m16_tricky", clear
scalar m16_tricky_fn_ok = (`"`c(filename)'"' == "m16_tricky.dta") & (`"$S_FN"' == "m16_tricky.dta")
scalar m16_tricky_fd_ok = (strlen(`"`c(filedate)'"') == 17) & (`"`c(filedate)'"' == `"$S_FNDATE"')
scalar m16_tricky_changed = c(changed)

* use "`c(filename)'" and use "$S_FN" reload the active dataset cleanly
capture use `"`c(filename)'"', clear
scalar m16_use_cfn_rc = _rc
scalar m16_use_cfn_ok = (`"`c(filename)'"' == "m16_tricky.dta") & (_N == 4)
capture use "$S_FN", clear
scalar m16_use_sfn_rc = _rc
scalar m16_use_sfn_ok = (`"`c(filename)'"' == "m16_tricky.dta") & (_N == 4)

* Subset use preserves c(filename) and c(filedate)
use x if x >= 3 using "m16_tricky", clear
scalar m16_use_sub_ok = (_N == 2) & (`"`c(filename)'"' == "m16_tricky.dta") & (strlen(`"`c(filedate)'"') == 17)

* Bare `use, clear` still fails with r(198) even when c(filename) is populated
capture use, clear
scalar m16_use_bare_rc = _rc

* saveold v12 (classic binary header) and v13 (v117 XML header) round-trip c(filedate)
use "m16_tricky", clear
saveold "m16_v12.dta", version(12) replace
scalar m16_so12_save_ok = (`"`c(filename)'"' == "m16_v12.dta") & (strlen(`"`c(filedate)'"') == 17)
clear
use "m16_v12.dta", clear
scalar m16_so12_use_ok = (`"`c(filename)'"' == "m16_v12.dta") & (strlen(`"`c(filedate)'"') == 17)
saveold "m16_v13.dta", version(13) replace
clear
use "m16_v13.dta", clear
scalar m16_so13_use_ok = (`"`c(filename)'"' == "m16_v13.dta") & (strlen(`"`c(filedate)'"') == 17)

* sysuse from cwd sets c(filename) equal to r(fn) (`./m16_rel.dta`)
sysuse m16_rel, clear
scalar m16_sysuse_ok = (`"`c(filename)'"' == "./m16_rel.dta") & (`"`r(fn)'"' == "./m16_rel.dta") & (strlen(`"`c(filedate)'"') == 17)

* global S_FN / S_FNDATE sync, macro drop semantics, and `: all globals` omission
use "m16_tricky.dta", clear
global S_FN "m16_via_sfn.dta"
capture save, replace
scalar m16_via_sfn_rc = _rc
capture confirm file "m16_via_sfn.dta"
scalar m16_via_sfn_exists = (_rc == 0)
scalar m16_via_sfn_fn_ok = (`"`c(filename)'"' == "m16_via_sfn.dta") & (`"$S_FN"' == "m16_via_sfn.dta")

global S_FNDATE "01 Jan 2020 00:00"
scalar m16_set_sfnd_ok = (`"`c(filedate)'"' == "01 Jan 2020 00:00") & (`"$S_FNDATE"' == "01 Jan 2020 00:00")
global S_FNDATE ""
scalar m16_clear_sfnd_ok = (`"`c(filedate)'"' == "") & (`"$S_FNDATE"' == "")

use "m16_tricky.dta", clear
global S_USER_PROBE "hello"
macro drop S_*
scalar m16_drop_sstar_ok = (`"$S_USER_PROBE"' == "") & (`"`c(filename)'"' == "m16_tricky.dta") & (strlen(`"`c(filedate)'"') == 17)
macro drop _all
scalar m16_drop_all_keeps = (`"`c(filename)'"' == "m16_tricky.dta") & (strlen(`"`c(filedate)'"') == 17)

global S_FN
capture save, replace
scalar m16_bare_sfn_save_rc = _rc
scalar m16_bare_sfn_state = (`"`c(filename)'"' == "") & (strlen(`"`c(filedate)'"') == 17)

use "m16_tricky.dta", clear
global S_FN ""
capture save, replace
scalar m16_empty_sfn_save_rc = _rc
scalar m16_empty_sfn_state = (`"`c(filename)'"' == "") & (strlen(`"`c(filedate)'"') == 17)

* preserve/restore and frames
use "m16_tricky.dta", clear
preserve
clear
scalar m16_pres_cleared = (`"`c(filename)'"' == "") & (`"`c(filedate)'"' == "")
restore
scalar m16_pres_restored = (`"`c(filename)'"' == "m16_tricky.dta") & (strlen(`"`c(filedate)'"') == 17)

frame copy default m16_fc, replace
frame change m16_fc
scalar m16_fcopy_ok = (`"`c(filename)'"' == "m16_tricky.dta") & (strlen(`"`c(filedate)'"') == 17) & (c(changed) == 0)
frame change default
frame create m16_fnew
frame change m16_fnew
scalar m16_fnew_ok = (`"`c(filename)'"' == "") & (`"`c(filedate)'"' == "") & (c(changed) == 0)
frame change default
frame drop m16_fc
frame drop m16_fnew

* drop _all clears filename/filedate; save, emptyok sets filename and c(changed)==0
drop _all
scalar m16_dropall_ok = (`"`c(filename)'"' == "") & (`"`c(filedate)'"' == "") & (c(changed) == 0)
save "m16_empty.dta", emptyok replace
scalar m16_emptyok_ok = (`"`c(filename)'"' == "m16_empty.dta") & (c(changed) == 0)

* import delimited & infile c(changed) / c(filename) / c(filedate)
file open fh using "m16_nonempty.csv", write replace
file write fh "a,b" _n "1,2" _n
file close fh
use "m16_tricky.dta", clear
import delimited using "m16_nonempty.csv", clear
scalar m16_imp_ne_ok = (c(changed) == 1) & (`"`c(filename)'"' == "") & (`"`c(filedate)'"' == "")

file open fh using "m16_hdr.csv", write replace
file write fh "a,b" _n
file close fh
use "m16_tricky.dta", clear
import delimited using "m16_hdr.csv", clear
scalar m16_imp_hdr_ok = (c(changed) == 1) & (`"`c(filename)'"' == "") & (`"`c(filedate)'"' == "")

file open fh using "m16_zero.csv", write replace
file close fh
use "m16_tricky.dta", clear
import delimited using "m16_zero.csv", clear
scalar m16_imp_zero_ok = (c(changed) == 0) & (`"`c(filename)'"' == "") & (`"`c(filedate)'"' == "")

file open fh using "m16_inf.raw", write replace
file write fh "1 10" _n "2 20" _n
file close fh
use "m16_tricky.dta", clear
infile double a double b using "m16_inf.raw", clear
scalar m16_infile_ok = (c(changed) == 1) & (`"`c(filename)'"' == "") & (`"`c(filedate)'"' == "")

* ============================================================================
* 2. export delimited storage-type-aware numeric formatting
* ============================================================================
clear
set obs 20
gen byte b = _n - 5
gen int i = (_n - 10) * 100
gen long l = (_n - 10) * 100000
gen double d = .
replace d = 0 in 1
replace d = -0.1 in 2
replace d = 0.1 + 0.2 in 3
replace d = 1/3 in 4
replace d = 0.9999999999999999 in 5
replace d = 0.00001 in 6
replace d = 9.99999999999999e-6 in 7
replace d = 0.000012345678901234567 in 8
replace d = 1.2345678901234567 in 9
replace d = 999999999999999.25 in 10
replace d = 1e15 + 0.5 in 11
replace d = 9999999999999998 in 12
replace d = 1e16 in 13
replace d = -1e16 in 14
replace d = 9.999999999999e99 in 15
replace d = 1e100 in 16
replace d = 9.99999999999e-100 in 17
replace d = 1e-100 in 18
replace d = . in 19
replace d = .a in 20
gen float fl = .
replace fl = 0 in 1
replace fl = -0.1 in 2
replace fl = 0.1 in 3
replace fl = 1/3 in 4
replace fl = 2^-12 in 5
replace fl = 3 * 2^-12 in 6
replace fl = -2^-12 in 7
replace fl = 1e-4 in 8
replace fl = 1e-5 in 9
replace fl = 0.000012345678 in 10
replace fl = 0.99999994 in 11
replace fl = 1234.5678 in 12
replace fl = 999999.94 in 13
replace fl = 9999999 in 14
replace fl = 12345678 in 15
replace fl = 9.999999e15 in 16
replace fl = 1e16 in 17
replace fl = -1e35 in 18
replace fl = . in 19
replace fl = .b in 20

export delimited using "m16_numfmt.csv", replace
file open fh using "m16_numfmt.csv", read
file read fh l0
forvalues k = 1/20 {
    file read fh l`k'
}
file read fh leof
local eof_ok = r(eof)
file close fh

scalar m16_ed_hdr_ok = (`"`l0'"' == "b,i,l,d,fl") & (`eof_ok' == 1)
scalar m16_ed_r1_5_ok = ///
    (`"`l1'"' == "-4,-900,-900000,0,0") & ///
    (`"`l2'"' == "-3,-800,-800000,-.1,-.1") & ///
    (`"`l3'"' == "-2,-700,-700000,.3,.1") & ///
    (`"`l4'"' == "-1,-600,-600000,.3333333333333333,.33333334") & ///
    (`"`l5'"' == "0,-500,-500000,.9999999999999999,.00024414063")
scalar m16_ed_r6_10_ok = ///
    (`"`l6'"' == "1,-400,-400000,.00001,.00073242188") & ///
    (`"`l7'"' == "2,-300,-300000,1.00000000000e-05,-.00024414063") & ///
    (`"`l8'"' == "3,-200,-200000,.0000123456789012,.000099999997") & ///
    (`"`l9'"' == "4,-100,-100000,1.234567890123457,9.9999997e-06") & ///
    (`"`l10'"' == "5,0,0,999999999999999.3,.000012345678")
scalar m16_ed_r11_15_ok = ///
    (`"`l11'"' == "6,100,100000,1000000000000001,.99999994") & ///
    (`"`l12'"' == "7,200,200000,9999999999999998,1234.5677") & ///
    (`"`l13'"' == "8,300,300000,1.00000000000e+16,999999.94") & ///
    (`"`l14'"' == "9,400,400000,-1.00000000000e+16,9999999") & ///
    (`"`l15'"' == "10,500,500000,1.00000000000e+100,12345678")
scalar m16_ed_r16_20_ok = ///
    (`"`l16'"' == "11,600,600000,1.0000000000e+100,9999999198822400") & ///
    (`"`l17'"' == "12,700,700000,1.0000000000e-99,1.0000000e+16") & ///
    (`"`l18'"' == "13,800,800000,1.0000000000e-100,-1.0000000e+35") & ///
    (`"`l19'"' == "14,900,900000,,") & ///
    (`"`l20'"' == "15,1000,1000000,.a,.b")

* datafmt still honors explicit display format
format d %9.2f
export delimited d in 3/4 using "m16_datafmt.csv", datafmt replace
file open fh using "m16_datafmt.csv", read
file read fh df0
file read fh df1
file read fh df2
file close fh
scalar m16_ed_datafmt_ok = (`"`df0'"' == "d") & (`"`df1'"' == "0.30") & (`"`df2'"' == "0.33")

* ============================================================================
* 3. M15 Carbon R2 P2/P3 closures (coefplot, cii, outfile)
* ============================================================================
clear
set obs 40
gen double x1 = mod(_n * 7, 13) / 4
gen double x2 = mod(_n * 5, 11) / 3
gen double y1 = 1 + 2 * x1 - 0.5 * x2 + sin(_n) * 0.4
gen double y2 = 2 + 1.5 * x1 + 0.8 * x2 + cos(_n) * 0.4
gen double y3 = 0.5 + 1.1 * x1 - 0.2 * x2 + sin(_n * 2) * 0.3
quietly regress y1 x1 x2
estimates store m1
quietly regress y2 x1 x2
estimates store m2
quietly regress y3 x1 x2
estimates store m3

* [P2-R2-1] Plot-wide 3-tier last-wins cismooth across subgraphs (plot > subgraph > global)
coefplot (m1, cismooth(n(8))) || (m2, cismooth(n(6))) || , cismooth(n(10)) gen(csa_) nodraw
scalar m16_csa_nci = r(n_ci)
capture confirm variable csa_ll6
local has6 = (_rc == 0)
capture confirm variable csa_ll7
local has7 = (_rc == 0)
scalar m16_csa_cols_ok = (`has6' == 1) & (`has7' == 0)
scalar m16_csa_ll1 = csa_ll1[1]
scalar m16_csa_ll6 = csa_ll6[1]
scalar m16_csa_ul1 = csa_ul1[1]
scalar m16_csa_ul6 = csa_ul6[1]

coefplot (m1) || (m2, cismooth(n(6))) || (m3) || , cismooth(n(10)) gen(csb_) nodraw
scalar m16_csb_nci = r(n_ci)
scalar m16_csb_sg1_ll6 = csb_ll6[1]
scalar m16_csb_sg3_ll6 = csb_ll6[3]

* Plot 1 inherits global n(10); plot 2 gets plot-level n(6) across both subgraphs
coefplot (m1) (m2, cismooth(n(6))) || (m3) (m1) || , cismooth(n(10)) gen(csc_) nodraw
scalar m16_csc_nci = r(n_ci)
scalar m16_csc_p1_ll10 = csc_ll10[1]
scalar m16_csc_p2_ll6 = csc_ll6[2]
scalar m16_csc_p2_ll7_miss = missing(csc_ll7[2])

* Subgraph-level n(4) beats global n(10) even for plot 2 in SG2
coefplot (m1), cismooth(n(4)) || (m2) (m3) || , cismooth(n(10)) gen(csd_) nodraw
scalar m16_csd_nci = r(n_ci)
scalar m16_csd_p2_ll4 = csd_ll4[3]

* Plot-level n(8) on plot 1 beats SG2 subgraph-level n(6), while plot 2 gets subgraph-level n(6)
coefplot (m1, cismooth(n(8))) (m2) || (m3) (m1), cismooth(n(6)) gen(cse_) nodraw
scalar m16_cse_nci = r(n_ci)
scalar m16_cse_p1_ll8 = cse_ll8[1]
scalar m16_cse_p2_ll6 = cse_ll6[2]
scalar m16_cse_p2_ll7_miss = missing(cse_ll7[2])

* [P2-R2-2] Quoted df("D") / df("m2r"), Matrix integer-float aux(2.0), Estimates numeric aux(2)/aux("2") r(198),
* case-sensitive MATRIX(...) r(111), missing matrix before <= 0 slice check df(nosuch[0,])
matrix D = (10, 20)
matrix colnames D = x1 x2
matrix M2 = (1, 2 \ 0.1, 0.2 \ 9, 8)
matrix colnames M2 = x1 x2
matrix m2r = (5, 6)
matrix colnames m2r = x1 x2

capture coefplot m1, df("D") gen(qdf_) nodraw
scalar m16_qdf_rc = _rc
scalar m16_qdf_ll1 = qdf_ll1[1]
capture coefplot matrix(M2[1,]), se(2) df("m2r") gen(qmdf_) nodraw
scalar m16_qmdf_rc = _rc
scalar m16_qmdf_ll1 = qmdf_ll1[1]
capture coefplot matrix(M2[1,]), aux(2.0) gen(mauxf_) nodraw
scalar m16_mauxf_rc = _rc
scalar m16_mauxf_v1 = mauxf_aux1[1]
capture coefplot m1, aux(2) nodraw
scalar m16_eaux_num_rc = _rc
capture coefplot m1, aux("2") nodraw
scalar m16_eaux_qnum_rc = _rc
capture coefplot MATRIX(M2[1,]), nodraw
scalar m16_mat_upper_rc = _rc
capture coefplot m1, df(nosuch[0,]) gen(nsdf_) nodraw
scalar m16_nsdf_rc = _rc
scalar m16_nsdf_ll1 = nsdf_ll1[1]
capture coefplot m1, aux(nosuch[0,]) gen(nsaux_) nodraw
scalar m16_nsaux_rc = _rc
scalar m16_nsaux_miss = missing(nsaux_aux1[1])

* [P3-R2-1] Non-final \-merged cismooth r(198), final \-merged cismooth rc=0,
* empty-kept cismooth plot slot r(102) (vs single empty plot rc=0), compound-quoted bylabel(`""')
capture coefplot (m1, cismooth(n(6)) \ m2), nodraw
scalar m16_merge_cs_rc = _rc
capture coefplot (m1 \ m2, cismooth(n(6))), nodraw
scalar m16_merge_cs_last_rc = _rc
scalar m16_merge_cs_last_nci = r(n_ci)
capture coefplot (m1, keep(nosuch) cismooth(n(6))) (m2), nodraw
scalar m16_empty_cs_rc = _rc
capture coefplot m1, keep(nosuch) cismooth(n(6)) nodraw
scalar m16_empty_cs_sole_rc = _rc
capture coefplot m1, bylabel(`""') bycoefs nodraw
scalar m16_bylbl_cmp_rc = _rc
scalar m16_bylbl_cmp_ok = (`"`r(labels)'"' == `"1 `"`""'"'"')

* [P3-R2-2] cii multi-token numeric string scalar & invalid dot-prefixed string scalar
scalar s_two = "10 20"
scalar s_dotA = ".A"
scalar s_dot2 = ".."
capture cii means s_two 1 2
scalar m16_cii_two_rc = _rc
capture cii means s_dotA 1 2
scalar m16_cii_dotA_rc = _rc
capture cii means s_dot2 1 2
scalar m16_cii_dot2_rc = _rc

* [P3-R2-2] outfile dual-error precedence (varlist & if before empty path / options)
clear
set obs 2
gen str4 s1 = "ab"
capture outfile nosuch using "", runtogether
scalar m16_outf_var_emp_rc = _rc
capture outfile s1 using "m16_outf.raw" if nosuch_if, bogus
scalar m16_outf_if_bogus_rc = _rc
capture outfile s1 using "m16_outf.raw" if nosuch_if, runtogether comma
scalar m16_outf_if_combo_rc = _rc
"#;
    let mut case = DiffCase::new(
        "wave2d_m16_c_filename_export_delimited_and_m15_polish",
        script,
    )
    .with_reference_ssc_packages(["coefplot"])
    .tolerances(1e-5, 1e-6)
    .require_scalars([
        // Part 1: c(filename) / $S_FN / c(filedate) / $S_FNDATE / c(changed)
        scalar_key::scalar("m16_init_fn_empty"),
        scalar_key::scalar("m16_init_fd_empty"),
        scalar_key::scalar("m16_init_changed"),
        scalar_key::scalar("m16_gen_changed"),
        scalar_key::scalar("m16_gen_fn_empty"),
        scalar_key::scalar("m16_save_rel_fn_ok"),
        scalar_key::scalar("m16_save_rel_fd_ok"),
        scalar_key::scalar("m16_save_rel_changed"),
        scalar_key::scalar("m16_save_r602_rc"),
        scalar_key::scalar("m16_save_r602_keep"),
        scalar_key::scalar("m16_tricky_fn_ok"),
        scalar_key::scalar("m16_tricky_fd_ok"),
        scalar_key::scalar("m16_tricky_changed"),
        scalar_key::scalar("m16_use_cfn_rc"),
        scalar_key::scalar("m16_use_cfn_ok"),
        scalar_key::scalar("m16_use_sfn_rc"),
        scalar_key::scalar("m16_use_sfn_ok"),
        scalar_key::scalar("m16_use_sub_ok"),
        scalar_key::scalar("m16_use_bare_rc"),
        scalar_key::scalar("m16_so12_save_ok"),
        scalar_key::scalar("m16_so12_use_ok"),
        scalar_key::scalar("m16_so13_use_ok"),
        scalar_key::scalar("m16_sysuse_ok"),
        scalar_key::scalar("m16_via_sfn_rc"),
        scalar_key::scalar("m16_via_sfn_exists"),
        scalar_key::scalar("m16_via_sfn_fn_ok"),
        scalar_key::scalar("m16_set_sfnd_ok"),
        scalar_key::scalar("m16_clear_sfnd_ok"),
        scalar_key::scalar("m16_drop_sstar_ok"),
        scalar_key::scalar("m16_drop_all_keeps"),
        scalar_key::scalar("m16_bare_sfn_save_rc"),
        scalar_key::scalar("m16_bare_sfn_state"),
        scalar_key::scalar("m16_empty_sfn_save_rc"),
        scalar_key::scalar("m16_empty_sfn_state"),
        scalar_key::scalar("m16_pres_cleared"),
        scalar_key::scalar("m16_pres_restored"),
        scalar_key::scalar("m16_fcopy_ok"),
        scalar_key::scalar("m16_fnew_ok"),
        scalar_key::scalar("m16_dropall_ok"),
        scalar_key::scalar("m16_emptyok_ok"),
        scalar_key::scalar("m16_imp_ne_ok"),
        scalar_key::scalar("m16_imp_hdr_ok"),
        scalar_key::scalar("m16_imp_zero_ok"),
        scalar_key::scalar("m16_infile_ok"),
        // Part 2: export delimited storage-type-aware numeric formatting
        scalar_key::scalar("m16_ed_hdr_ok"),
        scalar_key::scalar("m16_ed_r1_5_ok"),
        scalar_key::scalar("m16_ed_r6_10_ok"),
        scalar_key::scalar("m16_ed_r11_15_ok"),
        scalar_key::scalar("m16_ed_r16_20_ok"),
        scalar_key::scalar("m16_ed_datafmt_ok"),
        // Part 3: M15 closures
        scalar_key::scalar("m16_csa_nci"),
        scalar_key::scalar("m16_csa_cols_ok"),
        scalar_key::scalar("m16_csa_ll1"),
        scalar_key::scalar("m16_csa_ll6"),
        scalar_key::scalar("m16_csa_ul1"),
        scalar_key::scalar("m16_csa_ul6"),
        scalar_key::scalar("m16_csb_nci"),
        scalar_key::scalar("m16_csb_sg1_ll6"),
        scalar_key::scalar("m16_csb_sg3_ll6"),
        scalar_key::scalar("m16_csc_nci"),
        scalar_key::scalar("m16_csc_p1_ll10"),
        scalar_key::scalar("m16_csc_p2_ll6"),
        scalar_key::scalar("m16_csc_p2_ll7_miss"),
        scalar_key::scalar("m16_csd_nci"),
        scalar_key::scalar("m16_csd_p2_ll4"),
        scalar_key::scalar("m16_cse_nci"),
        scalar_key::scalar("m16_cse_p1_ll8"),
        scalar_key::scalar("m16_cse_p2_ll6"),
        scalar_key::scalar("m16_cse_p2_ll7_miss"),
        scalar_key::scalar("m16_qdf_rc"),
        scalar_key::scalar("m16_qdf_ll1"),
        scalar_key::scalar("m16_qmdf_rc"),
        scalar_key::scalar("m16_qmdf_ll1"),
        scalar_key::scalar("m16_mauxf_rc"),
        scalar_key::scalar("m16_mauxf_v1"),
        scalar_key::scalar("m16_eaux_num_rc"),
        scalar_key::scalar("m16_eaux_qnum_rc"),
        scalar_key::scalar("m16_mat_upper_rc"),
        scalar_key::scalar("m16_nsdf_rc"),
        scalar_key::scalar("m16_nsdf_ll1"),
        scalar_key::scalar("m16_nsaux_rc"),
        scalar_key::scalar("m16_nsaux_miss"),
        scalar_key::scalar("m16_merge_cs_rc"),
        scalar_key::scalar("m16_merge_cs_last_rc"),
        scalar_key::scalar("m16_merge_cs_last_nci"),
        scalar_key::scalar("m16_empty_cs_rc"),
        scalar_key::scalar("m16_empty_cs_sole_rc"),
        scalar_key::scalar("m16_bylbl_cmp_rc"),
        scalar_key::scalar("m16_bylbl_cmp_ok"),
        scalar_key::scalar("m16_cii_two_rc"),
        scalar_key::scalar("m16_cii_dotA_rc"),
        scalar_key::scalar("m16_cii_dot2_rc"),
        scalar_key::scalar("m16_outf_var_emp_rc"),
        scalar_key::scalar("m16_outf_if_bogus_rc"),
        scalar_key::scalar("m16_outf_if_combo_rc"),
    ]);
    if let Some(home) = std::env::var_os("HOME") {
        let ssc_plus = std::path::PathBuf::from(home).join(".cache/rustata-crater-v2/ssc-plus");
        if ssc_plus.join("stata.trk").is_file() {
            case = case.with_reference_plus_dir(ssc_plus);
        }
    }
    run_wave2d(&case);
}

#[test]
fn wave2d_m16_r2_closure_parity() {
    let script = r#"
* ============================================================================
* 1. [P1-1] 0-observation infile leaves N=0, k=0, c(changed)=0 (use without clear succeeds)
* ============================================================================
clear
set obs 2
gen double z = _n
save "m16r2_ref.dta", replace

file open fh using "m16r2_empty.raw", write replace
file close fh
file open fh using "m16r2_two.raw", write replace
file write fh "1 10" _n "2 20" _n
file close fh

clear
infile double a double b using "m16r2_empty.raw", clear
scalar r2_inf_emp_ok = (_N == 0) & (c(k) == 0) & (c(changed) == 0)
capture use "m16r2_ref.dta"
scalar r2_inf_emp_use_rc = _rc

clear
infile double a double b using "m16r2_two.raw" if a > 999, clear
scalar r2_inf_if0_ok = (_N == 0) & (c(k) == 0) & (c(changed) == 0)
capture use "m16r2_ref.dta"
scalar r2_inf_if0_use_rc = _rc

clear
infile double a double b using "m16r2_two.raw" if a > 0, clear
scalar r2_inf_if2_ok = (_N == 2) & (c(k) == 2) & (c(changed) == 1)
capture use "m16r2_ref.dta"
scalar r2_inf_if2_use_rc = _rc

* ============================================================================
* 2. [P1-3b] insheet marks non-empty & header-only datasets dirty (c(changed)==1, use -> r(4))
* ============================================================================
file open fh using "m16r2_insh_ne.csv", write replace
file write fh "a,b" _n "1,2" _n
file close fh
file open fh using "m16r2_insh_hdr.csv", write replace
file write fh "a,b" _n
file close fh

use "m16r2_ref.dta", clear
insheet using "m16r2_insh_ne.csv", clear
scalar r2_insh_ne_ok = (_N == 1) & (c(k) == 2) & (c(changed) == 1) & (`"`c(filename)'"' == "")
capture use "m16r2_ref.dta"
scalar r2_insh_ne_use_rc = _rc

use "m16r2_ref.dta", clear
insheet using "m16r2_insh_hdr.csv", clear
scalar r2_insh_hdr_ok = (_N == 0) & (c(k) == 2) & (c(changed) == 1) & (`"`c(filename)'"' == "")
capture use "m16r2_ref.dta"
scalar r2_insh_hdr_use_rc = _rc

* ============================================================================
* 3. [P1-3c] outfile precedence: varlist r(111) -> empty using "" r(198) -> if r(111) -> options
* ============================================================================
clear
set obs 2
gen str4 s1 = "ab"
capture outfile s1 using "" if nosuch_if, bogus
scalar r2_outf_emp_if_rc = _rc
capture outfile nosuch using "" if nosuch_if, bogus
scalar r2_outf_var_emp_if_rc = _rc

* ============================================================================
* 4. [P2-1] export delimited formats %t* / %d* time variables without datafmt
* ============================================================================
clear
set obs 3
gen double td1 = mdy(3, 27, 2020) in 1
replace td1 = . in 2
replace td1 = .a in 3
format td1 %td
gen double td2 = mdy(3, 27, 2020) in 1
format td2 %tdCCYY-NN-DD
gen double tm1 = ym(2020, 1) in 1
format tm1 %tm
gen double tq1 = yq(2020, 1) in 1
format tq1 %tq
gen double tc1 = tc(01jan2020 00:00:00) in 1
format tc1 %tc
gen double d1 = mdy(3, 27, 2020) in 1
format d1 %d
gen double tg1 = 12345 in 1
format tg1 %tg
label define tdlbl 22001 "mydate"
label values td1 tdlbl

export delimited using "m16r2_dt_def.csv", replace
export delimited using "m16r2_dt_nolbl.csv", nolabel replace
export delimited using "m16r2_dt_quote.csv", nolabel quote replace

file open fh using "m16r2_dt_def.csv", read
file read fh d0
file read fh d1
file read fh d2
file read fh d3
file close fh
scalar r2_ed_dt_def_ok = ///
    (`"`d1'"' == "mydate,2020-03-27,2020m1,2020q1,01jan2020 00:00:00,27mar2020,12345") & ///
    (`"`d2'"' == ",,,,,,") & (`"`d3'"' == ".a,,,,,,")

file open fh using "m16r2_dt_nolbl.csv", read
file read fh n0
file read fh n1
file read fh n2
file read fh n3
file close fh
scalar r2_ed_dt_nolbl_ok = ///
    (`"`n1'"' == "27mar2020,2020-03-27,2020m1,2020q1,01jan2020 00:00:00,27mar2020,12345") & ///
    (`"`n2'"' == ",,,,,,") & (`"`n3'"' == ".a,,,,,,")

file open fh using "m16r2_dt_quote.csv", read
file read fh q0
file read fh q1
file read fh q2
file read fh q3
file close fh
scalar r2_ed_dt_quote_ok = ///
    (`"`q1'"' == "27mar2020,2020-03-27,2020m1,2020q1,01jan2020 00:00:00,27mar2020,12345") & ///
    (`"`q2'"' == ",,,,,,") & (`"`q3'"' == ".a,,,,,,")

* ============================================================================
* 5. [P2-3] coefplot unquoting on df(...) and aux(...) (double & compound quotes)
* ============================================================================
clear
set obs 30
gen double x1 = mod(_n * 7, 13) / 4
gen double x2 = mod(_n * 5, 11) / 3
gen double y1 = 1 + 2 * x1 - 0.5 * x2 + sin(_n) * 0.4
quietly regress y1 x1 x2
estimates store m1
matrix D = (10, 20)
matrix colnames D = x1 x2
matrix M2 = (1, 2 \ 0.1, 0.2 \ 9, 8)
matrix colnames M2 = x1 x2

capture coefplot m1, df("10") gen(dfq10_) nodraw
scalar r2_cp_df_q10_rc = _rc
scalar r2_cp_df_q10_ll1 = dfq10_ll1[1]
capture coefplot m1, df(`"D"') gen(dfcD_) nodraw
scalar r2_cp_df_cD_rc = _rc
scalar r2_cp_df_cD_ll1 = dfcD_ll1[1]
capture coefplot m1, df("D[1,]") gen(dfqs_) nodraw
scalar r2_cp_df_qs_rc = _rc
scalar r2_cp_df_qs_ll1 = dfqs_ll1[1]
capture coefplot m1, df(`"D[1,]"') gen(dfcs_) nodraw
scalar r2_cp_df_cs_rc = _rc
scalar r2_cp_df_cs_ll1 = dfcs_ll1[1]
capture coefplot m1, df("") nodraw
scalar r2_cp_df_qemp_rc = _rc

capture coefplot m1, aux("b[1,]") gen(auxqs_) nodraw
scalar r2_cp_aux_qs_rc = _rc
scalar r2_cp_aux_qs_v1 = auxqs_aux1[1]
capture coefplot m1, aux(`"b[1,]"') gen(auxcs_) nodraw
scalar r2_cp_aux_cs_rc = _rc
scalar r2_cp_aux_cs_v1 = auxcs_aux1[1]
capture coefplot m1, aux(`"2"') nodraw
scalar r2_cp_aux_cnum_rc = _rc
capture coefplot matrix(M2[1,]), aux("2") gen(mauxq2_) nodraw
scalar r2_cp_maux_q2_rc = _rc
scalar r2_cp_maux_q2_v1 = mauxq2_aux1[1]
capture coefplot matrix(M2[1,]), aux(`"2.0"') gen(mauxc2_) nodraw
scalar r2_cp_maux_c2_rc = _rc
scalar r2_cp_maux_c2_v1 = mauxc2_aux1[1]
"#;
    let mut case = DiffCase::new("wave2d_m16_r2_closure", script)
        .with_reference_ssc_packages(["coefplot"])
        .tolerances(1e-5, 1e-6)
        .require_scalars([
            scalar_key::scalar("r2_inf_emp_ok"),
            scalar_key::scalar("r2_inf_emp_use_rc"),
            scalar_key::scalar("r2_inf_if0_ok"),
            scalar_key::scalar("r2_inf_if0_use_rc"),
            scalar_key::scalar("r2_inf_if2_ok"),
            scalar_key::scalar("r2_inf_if2_use_rc"),
            scalar_key::scalar("r2_insh_ne_ok"),
            scalar_key::scalar("r2_insh_ne_use_rc"),
            scalar_key::scalar("r2_insh_hdr_ok"),
            scalar_key::scalar("r2_insh_hdr_use_rc"),
            scalar_key::scalar("r2_outf_emp_if_rc"),
            scalar_key::scalar("r2_outf_var_emp_if_rc"),
            scalar_key::scalar("r2_ed_dt_def_ok"),
            scalar_key::scalar("r2_ed_dt_nolbl_ok"),
            scalar_key::scalar("r2_ed_dt_quote_ok"),
            scalar_key::scalar("r2_cp_df_q10_rc"),
            scalar_key::scalar("r2_cp_df_q10_ll1"),
            scalar_key::scalar("r2_cp_df_cD_rc"),
            scalar_key::scalar("r2_cp_df_cD_ll1"),
            scalar_key::scalar("r2_cp_df_qs_rc"),
            scalar_key::scalar("r2_cp_df_qs_ll1"),
            scalar_key::scalar("r2_cp_df_cs_rc"),
            scalar_key::scalar("r2_cp_df_cs_ll1"),
            scalar_key::scalar("r2_cp_df_qemp_rc"),
            scalar_key::scalar("r2_cp_aux_qs_rc"),
            scalar_key::scalar("r2_cp_aux_qs_v1"),
            scalar_key::scalar("r2_cp_aux_cs_rc"),
            scalar_key::scalar("r2_cp_aux_cs_v1"),
            scalar_key::scalar("r2_cp_aux_cnum_rc"),
            scalar_key::scalar("r2_cp_maux_q2_rc"),
            scalar_key::scalar("r2_cp_maux_q2_v1"),
            scalar_key::scalar("r2_cp_maux_c2_rc"),
            scalar_key::scalar("r2_cp_maux_c2_v1"),
        ]);
    if let Some(home) = std::env::var_os("HOME") {
        let ssc_plus = std::path::PathBuf::from(home).join(".cache/rustata-crater-v2/ssc-plus");
        if ssc_plus.join("stata.trk").is_file() {
            case = case.with_reference_plus_dir(ssc_plus);
        }
    }
    run_wave2d(&case);
}

#[test]
fn wave2d_m16_r2_sysuse_cwd_dot_parity() {
    // [P1-3a] Verify `sysuse` under relative working directory `"."` (default `rustata-cli`
    // `--cwd .`) sets both `c(filename)` and `r(fn)` to `"./<name>.dta"`.
    let dir = tempfile::tempdir().unwrap();
    let dta_path = dir.path().join("m16_dot_test.dta");
    let mut writer = rustata_kernel::session::StataSession::new(dir.path());
    writer
        .run_script("clear\nset obs 2\ngen double x = _n\nsave \"m16_dot_test.dta\", replace\n")
        .unwrap();
    assert!(dta_path.is_file());

    // Run via relative working directory `"."` on a confined MemoryFs AND via native relative
    // path by invoking `StataSession::new(".")`? Avoid mutating process cwd; instead exercise
    // `MemoryFs` rooted at `"."` AND verify native relative `working_directory` directly.
    let bytes = std::fs::read(&dta_path).unwrap();
    let mem = rustata_kernel::session::MemoryFs::new();
    let mem_dta = mem.root().join("m16_dot_test.dta");
    mem.write_bytes(&mem_dta, &bytes, true, true).unwrap();
    let mut mem_sess = rustata_kernel::session::StataSession::with_memory_fs("m16-r2-mem", mem);
    mem_sess
        .run_script(
            r#"
sysuse m16_dot_test, clear
scalar mem_ok = (`"`c(filename)'"' == "./m16_dot_test.dta") & (`"`r(fn)'"' == "./m16_dot_test.dta")
"#,
        )
        .unwrap();
    assert_eq!(
        mem_sess.scalar("mem_ok"),
        Some(&rustata_kernel::session::StataScalar::Float(1.0)),
    );

    // Native FS with relative working directory (simulating `--cwd <rel>` where `ado_search_dirs`
    // returns `""` or relative path components), including `[P1-R2-2]` `adopath + sub` + `save, replace`:
    let cwd_abs = std::env::current_dir().unwrap();
    let rel_probe = cwd_abs.join("target").join(".m16-r2-sysuse-probe");
    let _ = std::fs::remove_dir_all(&rel_probe);
    std::fs::create_dir_all(rel_probe.join("sub")).unwrap();
    std::fs::write(rel_probe.join("m16_dot_test.dta"), &bytes).unwrap();
    std::fs::write(rel_probe.join("sub").join("m16_sub_test.dta"), &bytes).unwrap();
    let mut rel_sess = rustata_kernel::session::StataSession::new("target/.m16-r2-sysuse-probe");
    let res = rel_sess.run_script(
        r#"
sysuse m16_dot_test, clear
scalar rel_ok = (`"`c(filename)'"' == "./m16_dot_test.dta") & (`"`r(fn)'"' == "./m16_dot_test.dta")
adopath + sub
sysuse m16_sub_test, clear
scalar sub_fn_ok = (`"`c(filename)'"' == "sub/m16_sub_test.dta") & (`"`r(fn)'"' == "sub/m16_sub_test.dta")
replace x = 99 in 1
save, replace
use "sub/m16_sub_test.dta", clear
scalar sub_save_ok = (x[1] == 99) & (`"`c(filename)'"' == "sub/m16_sub_test.dta")
"#,
    );
    let doubled_exists = rel_probe.join("target").exists();
    let _ = std::fs::remove_dir_all(&rel_probe);
    res.unwrap();
    assert!(
        !doubled_exists,
        "save, replace must not create doubled cwd path"
    );
    assert_eq!(
        rel_sess.scalar("rel_ok"),
        Some(&rustata_kernel::session::StataScalar::Float(1.0)),
    );
    assert_eq!(
        rel_sess.scalar("sub_fn_ok"),
        Some(&rustata_kernel::session::StataScalar::Float(1.0)),
    );
    assert_eq!(
        rel_sess.scalar("sub_save_ok"),
        Some(&rustata_kernel::session::StataScalar::Float(1.0)),
    );
}

#[test]
fn wave2d_m16_r3_closure_parity() {
    let script = r#"
* ============================================================================
* 1. [P1-R2-1] 0-observation dictionary infile preserves schema & sets c(changed)==1
* ============================================================================
clear
set obs 2
gen double z = _n
save "m16r3_ref.dta", replace

file open fh using "m16r3_empty.raw", write replace
file close fh
file open fh using "m16r3_two.raw", write replace
file write fh "1 10" _n "2 20" _n
file close fh

file open fh using "m16r3_d_empty.dct", write replace
file write fh `"dictionary using "m16r3_empty.raw" {"' _n
file write fh `"  int a "label a""' _n
file write fh `"  double b "label b""' _n
file write fh "}" _n
file close fh

file open fh using "m16r3_d_two.dct", write replace
file write fh `"dictionary using "m16r3_two.raw" {"' _n
file write fh `"  int a "label a""' _n
file write fh `"  double b "label b""' _n
file write fh "}" _n
file close fh

clear
infile using "m16r3_d_empty.dct", clear
local ta : type a
local la : variable label a
scalar r3_dict_emp_ok = (_N == 0) & (c(k) == 2) & (c(changed) == 1) & ("`ta'" == "int") & ("`la'" == "label a")
capture use "m16r3_ref.dta"
scalar r3_dict_emp_use_rc = _rc

clear
infile using "m16r3_d_two.dct" if a > 999, clear
local ta2 : type a
local la2 : variable label a
scalar r3_dict_if0_ok = (_N == 0) & (c(k) == 2) & (c(changed) == 1) & ("`ta2'" == "int") & ("`la2'" == "label a")
capture use "m16r3_ref.dta"
scalar r3_dict_if0_use_rc = _rc

* Free-format 0-obs infile still resets memory clean (N=0, k=0, c(changed)=0)
clear
infile double a double b using "m16r3_empty.raw", clear
scalar r3_free_emp_ok = (_N == 0) & (c(k) == 0) & (c(changed) == 0)
capture use "m16r3_ref.dta"
scalar r3_free_emp_use_rc = _rc

* ============================================================================
* 2. [P1-R2-2] sysuse via relative adopath + <subdir> records relative path & save, replace works
* ============================================================================
capture mkdir "m16r3_sub"
capture mkdir "m16r3_sub2"
capture mkdir "m16r3_sub3"
clear
set obs 2
gen double v = _n
save "m16r3_sub/s1.dta", replace
save "m16r3_sub2/s1b.dta", replace
save "m16r3_sub3/s1c.dta", replace

adopath + m16r3_sub
sysuse s1, clear
scalar r3_sys_sub_ok = (`"`c(filename)'"' == "m16r3_sub/s1.dta") & (`"`r(fn)'"' == "m16r3_sub/s1.dta")
replace v = 77 in 1
save, replace
use "m16r3_sub/s1.dta", clear
scalar r3_sys_sub_save_ok = (v[1] == 77)

adopath + ./m16r3_sub2
sysuse s1b, clear
scalar r3_sys_dotsub_ok = (`"`c(filename)'"' == "./m16r3_sub2/s1b.dta") & (`"`r(fn)'"' == "./m16r3_sub2/s1b.dta")

adopath + m16r3_sub3/
sysuse s1c, clear
scalar r3_sys_slash_ok = (`"`c(filename)'"' == "m16r3_sub3/s1c.dta") & (`"`r(fn)'"' == "m16r3_sub3/s1c.dta")

* ============================================================================
* 3. [P2-R2-2] export delimited never quotes non-string cells (%t*/%d*/datafmt) even with delimiter
* ============================================================================
clear
set obs 1
gen double x = 1234.56
format x %9.2fc
gen double d = mdy(3, 27, 2020)
format d %tdMonth_dd,_CCYY
gen double t = tc(01jan2020 12:34:56)
format t %tc
gen str20 s = "a,b"

export delimited x d s using "m16r3_q1.csv", datafmt replace
export delimited x d s using "m16r3_q2.csv", replace
export delimited t s using "m16r3_q3.csv", delimiter(" ") replace
export delimited t s using "m16r3_q4.csv", delimiter(" ") quote replace

file open fh using "m16r3_q1.csv", read
file read fh q1h
file read fh q1r
file close fh
scalar r3_ed_q1_ok = (`"`q1r'"' == `"1234.56,March 27, 2020,"a,b""')

file open fh using "m16r3_q2.csv", read
file read fh q2h
file read fh q2r
file close fh
scalar r3_ed_q2_ok = (`"`q2r'"' == `"1234.56,March 27, 2020,"a,b""')

file open fh using "m16r3_q3.csv", read
file read fh q3h
file read fh q3r
file close fh
scalar r3_ed_q3_ok = (`"`q3r'"' == "01jan2020 12:34:56 a,b")

file open fh using "m16r3_q4.csv", read
file read fh q4h
file read fh q4r
file close fh
scalar r3_ed_q4_ok = (`"`q4r'"' == `"01jan2020 12:34:56 "a,b""')

* ============================================================================
* 4. [P2-R2-3] coefplot aux() single-quoted multi-token lists and empty-string aux("")
* ============================================================================
clear
set obs 30
gen double x1 = mod(_n * 7, 13) / 4
gen double x2 = mod(_n * 5, 11) / 3
gen double y1 = 1 + 2 * x1 - 0.5 * x2 + sin(_n) * 0.4
quietly regress y1 x1 x2
estimates store m1
matrix M2 = (1, 2 \ 0.1, 0.2 \ 9, 8)
matrix colnames M2 = x1 x2

capture coefplot m1, aux("b[1,] V[1,]") gen(ca1_) nodraw
scalar r3_ca1_rc = _rc
scalar r3_ca1_v1 = ca1_aux1[1]
scalar r3_ca1_v2 = ca1_aux2[1]

capture coefplot m1, aux(`"b[1,] V[1,]"') gen(ca2_) nodraw
scalar r3_ca2_rc = _rc
scalar r3_ca2_v1 = ca2_aux1[1]
scalar r3_ca2_v2 = ca2_aux2[1]

capture coefplot m1, aux("b" "V") gen(ca3_) nodraw
scalar r3_ca3_rc = _rc
scalar r3_ca3_v1 = ca3_aux1[1]
scalar r3_ca3_v2 = ca3_aux2[1]

capture coefplot m1, aux("b [1,]") gen(ca4_) nodraw
scalar r3_ca4_rc = _rc
scalar r3_ca4_v1 = ca4_aux1[1]

capture coefplot matrix(M2[1,]), aux("2 3") gen(ca5_) nodraw
scalar r3_ca5_rc = _rc
scalar r3_ca5_v1 = ca5_aux1[1]
scalar r3_ca5_v2 = ca5_aux2[1]

capture coefplot m1, aux("") gen(ca6_) nodraw
scalar r3_ca6_rc = _rc
capture confirm variable ca6_aux1
scalar r3_ca6_no_aux = (_rc != 0)

capture coefplot m1, aux(`""') gen(ca7_) nodraw
scalar r3_ca7_rc = _rc
capture confirm variable ca7_aux1
scalar r3_ca7_no_aux = (_rc != 0)
"#;
    let mut case = DiffCase::new("wave2d_m16_r3_closure", script)
        .with_reference_ssc_packages(["coefplot"])
        .tolerances(1e-5, 1e-6)
        .require_scalars([
            scalar_key::scalar("r3_dict_emp_ok"),
            scalar_key::scalar("r3_dict_emp_use_rc"),
            scalar_key::scalar("r3_dict_if0_ok"),
            scalar_key::scalar("r3_dict_if0_use_rc"),
            scalar_key::scalar("r3_free_emp_ok"),
            scalar_key::scalar("r3_free_emp_use_rc"),
            scalar_key::scalar("r3_sys_sub_ok"),
            scalar_key::scalar("r3_sys_sub_save_ok"),
            scalar_key::scalar("r3_sys_dotsub_ok"),
            scalar_key::scalar("r3_sys_slash_ok"),
            scalar_key::scalar("r3_ed_q1_ok"),
            scalar_key::scalar("r3_ed_q2_ok"),
            scalar_key::scalar("r3_ed_q3_ok"),
            scalar_key::scalar("r3_ed_q4_ok"),
            scalar_key::scalar("r3_ca1_rc"),
            scalar_key::scalar("r3_ca1_v1"),
            scalar_key::scalar("r3_ca1_v2"),
            scalar_key::scalar("r3_ca2_rc"),
            scalar_key::scalar("r3_ca2_v1"),
            scalar_key::scalar("r3_ca2_v2"),
            scalar_key::scalar("r3_ca3_rc"),
            scalar_key::scalar("r3_ca3_v1"),
            scalar_key::scalar("r3_ca3_v2"),
            scalar_key::scalar("r3_ca4_rc"),
            scalar_key::scalar("r3_ca4_v1"),
            scalar_key::scalar("r3_ca5_rc"),
            scalar_key::scalar("r3_ca5_v1"),
            scalar_key::scalar("r3_ca5_v2"),
            scalar_key::scalar("r3_ca6_rc"),
            scalar_key::scalar("r3_ca6_no_aux"),
            scalar_key::scalar("r3_ca7_rc"),
            scalar_key::scalar("r3_ca7_no_aux"),
        ]);
    if let Some(home) = std::env::var_os("HOME") {
        let ssc_plus = std::path::PathBuf::from(home).join(".cache/rustata-crater-v2/ssc-plus");
        if ssc_plus.join("stata.trk").is_file() {
            case = case.with_reference_plus_dir(ssc_plus);
        }
    }
    run_wave2d(&case);
}

#[test]
fn wave2d_m17_xi_wrangle_macro_iv_anova_parity() {
    let script = r#"
* ============================================================================
* Wave 2D M17: xi / wrangle filedate / macro drop S_FN / ivreg2 & anova wildcards
* ============================================================================
clear all
program define _m17_echo
    global M17_ECHO `0'
end

set obs 40
gen id = _n
gen g = mod(_n, 4) + 1
gen a = mod(_n, 3) + 1
gen b = mod(_n, 2) + 1
gen date_id = mod(_n, 3) + 1
gen rank_id = mod(_n, 2) + 1
gen distcode7 = mod(_n, 4) + 1
gen double x1 = _n * 0.5 + mod(_n, 5)
gen double x2 = _n * 0.3 + g + mod(_n, 3)
gen double z1 = _n * 0.2 + mod(_n, 7)
gen double z2 = _n * 0.4 + mod(_n, 11)
gen double y = 2 + 0.5*x1 + 0.3*x2 + a + 0.2*b + 0.1*sin(_n)
save "m17_base.dta", replace

* --- Part 1: xi tilde/qmark, colon delim, standalone parens, prefix(), cutoff, dedup, errors ---
use "m17_base.dta", clear
xi i.dist~7
quietly ds _I*
scalar m17_xi_tilde1_ok = ("`r(varlist)'" == "_Idistcode7_2 _Idistcode7_3 _Idistcode7_4")

use "m17_base.dta", clear
xi i.d~c~7
quietly ds _I*
scalar m17_xi_tilde2_ok = ("`r(varlist)'" == "_Idistcode7_2 _Idistcode7_3 _Idistcode7_4")

use "m17_base.dta", clear
xi i.dat~id*i.ran~id
quietly ds _I*
scalar m17_xi_tilde_cc_ok = ("`r(varlist)'" == "_Idate_id_2 _Idate_id_3 _Irank_id_2 _IdatXran_2_2 _IdatXran_3_2")

use "m17_base.dta", clear
xi i.a*dist~7
quietly ds _I*
scalar m17_xi_tilde_cx_ok = ("`r(varlist)'" == "_Ia_2 _Ia_3 _IaXdistc_2 _IaXdistc_3")

use "m17_base.dta", clear
set varabbrev off
xi i.dist~7
quietly ds _I*
scalar m17_xi_tilde_vaoff_ok = ("`r(varlist)'" == "_Idistcode7_2 _Idistcode7_3 _Idistcode7_4")
capture xi i.dist
scalar m17_xi_abbr_vaoff_rc = _rc
set varabbrev on

use "m17_base.dta", clear
gen distcode8 = a
capture xi i.dist~
scalar m17_xi_tilde_ambig_rc = _rc
capture xi i.nope~x
scalar m17_xi_tilde_miss_rc = _rc

use "m17_base.dta", clear
xi i.distcode?
quietly ds _I*
scalar m17_xi_qm1_ok = ("`r(varlist)'" == "_Idistcode7_2 _Idistcode7_3 _Idistcode7_4")

use "m17_base.dta", clear
xi i.date_i?*i.rank_i?
quietly ds _I*
scalar m17_xi_qm_cc_ok = ("`r(varlist)'" == "_Idate_id_2 _Idate_id_3 _Irank_id_2 _IdatXran_2_2 _IdatXran_3_2")

use "m17_base.dta", clear
gen distcode8 = a
capture xi i.distcode?
scalar m17_xi_qm_ambig_rc = _rc
capture xi i.nope?
scalar m17_xi_qm_miss_rc = _rc

use "m17_base.dta", clear
global M17_ECHO ""
xi: _m17_echo opt(a:i.a) i.b:tail
scalar m17_xi_colon_ok = ("$M17_ECHO" == "opt(a:_Ia_*) _Ib_*:tail")

use "m17_base.dta", clear
xi (i.a i.b), noomit
quietly ds _I*
scalar m17_xi_sa_paren_ok = ("`r(varlist)'" == "_Ia_1 _Ia_2 _Ia_3 _Ib_1 _Ib_2")

use "m17_base.dta", clear
xi [i.date_id*i.rank_id]
quietly ds _I*
scalar m17_xi_sa_brack_ok = ("`r(varlist)'" == "_Idate_id_2 _Idate_id_3 _Irank_id_2 _IdatXran_2_2 _IdatXran_3_2")

* Bare xi drops previous prefix vars; bare xi: -> r(101)
use "m17_base.dta", clear
xi i.a
xi, pre(_Z) i.b
xi
capture unab _chk_i : _I*
scalar m17_xi_bare_drop_i_rc = _rc
quietly ds _Z*
scalar m17_xi_bare_keep_z_ok = ("`r(varlist)'" == "_Zb_2")
capture xi:
scalar m17_xi_bare_colon_rc = _rc

* prefix() empty / quoted / space-only / length / strict options
use "m17_base.dta", clear
xi, prefix() i.a
quietly ds _I*
scalar m17_xi_pre_emp_ok = ("`r(varlist)'" == "_Ia_2 _Ia_3")

use "m17_base.dta", clear
xi, prefix("") : regress y i.a
quietly ds _I*
scalar m17_xi_pre_empq_ok = ("`r(varlist)'" == "_Ia_2 _Ia_3")

use "m17_base.dta", clear
xi, prefix("_Z"): regress y i.a
quietly ds _Z*
scalar m17_xi_pre_q_ok = ("`r(varlist)'" == "_Za_2 _Za_3")

use "m17_base.dta", clear
xi, prefix(`"_Z"'): regress y i.a
quietly ds _Z*
scalar m17_xi_pre_cq_ok = ("`r(varlist)'" == "_Za_2 _Za_3")

use "m17_base.dta", clear
gen distcode789012 = a
xi, prefix(" ") i.distcode789012
quietly ds distcode789_*
scalar m17_xi_pre_spq_ok = ("`r(varlist)'" == "distcode789_2 distcode789_3")
scalar m17_xi_pre_spq_char_ok = ("`_dta[__xi__Vars__Prefix__]'" == "" & "`_dta[__xi__Vars__To__Drop__]'" == "distcode789_2 distcode789_3")

use "m17_base.dta", clear
xi, prefix( _Z ): regress y i.a
quietly ds _Z*
scalar m17_xi_pre_sp_pfx_ok = ("`r(varlist)'" == "_Za_2 _Za_3")
capture xi, prefix( _Z ) i.a
scalar m17_xi_pre_sp_lead_rc = _rc
capture xi, prefix(_I123) i.a
scalar m17_xi_pre_len5_rc = _rc
capture xi, prefix(1a) i.a
scalar m17_xi_pre_digit_rc = _rc
capture xi, p(_Z) i.a
scalar m17_xi_pre_p_rc = _rc
capture xi, NOOMIT i.a
scalar m17_xi_noomit_up_rc = _rc
capture xi, omit i.a
scalar m17_xi_omit_rc = _rc
capture xi, i.a
scalar m17_xi_comma_ia_rc = _rc
capture xi, pre(_Z) pre(_W): regress y i.a
scalar m17_xi_dup_pre_pfx_rc = _rc
capture xi i.a, pre(_Z) pre(_W)
scalar m17_xi_dup_pre_tr_rc = _rc
xi, pre(_Z) pre(_W) i.a
quietly ds _Z*
scalar m17_xi_dup_pre_lead_ok = ("`r(varlist)'" == "_Za_2 _Za_3")

* Integer suffix 1e9 cutoff, strL r(109), all-missing / 0-obs r(198), standalone if/in r(101)
use "m17_base.dta", clear
gen double big9 = cond(a == 1, 1, 999999999)
gen double big10 = cond(a == 1, 1, 1000000000)
xi i.big9
quietly ds _I*
scalar m17_xi_big9_ok = ("`r(varlist)'" == "_Ibig9_999999999")
xi i.big10*i.b
quietly ds _I*
scalar m17_xi_big10_ok = ("`r(varlist)'" == "_Ibig10_2 _Ib_2 _IbigXb_2_2")

use "m17_base.dta", clear
gen strL sl = "hi"
capture xi i.sl
scalar m17_xi_strl_rc = _rc
gen am = .
capture xi i.am
scalar m17_xi_allmiss_rc = _rc
capture xi i.a if x1 > 1
scalar m17_xi_sa_if_rc = _rc
capture xi i.a in 1/5
scalar m17_xi_sa_in_rc = _rc
xi, noomit i.a if x1 > 1
quietly ds _I*
scalar m17_xi_lead_if_ok = ("`r(varlist)'" == "_Ia_1 _Ia_2 _Ia_3")
drop if _n > 0
capture xi i.a
scalar m17_xi_zero_obs_rc = _rc

* CatCont continuous-var dedup & single-level CatCat
use "m17_base.dta", clear
global M17_ECHO ""
xi: _m17_echo i.a|x1 i.a*x1
scalar m17_xi_dedup1_ok = ("$M17_ECHO" == "x1 _IaXx1_* _Ia_* _IaXx1a*")
global M17_ECHO ""
xi: _m17_echo i.a*x1 i.b|x1
scalar m17_xi_dedup2_ok = ("$M17_ECHO" == "_Ia_* x1 _IaXx1_* _IbXx1_*")
global M17_ECHO ""
xi: _m17_echo x1 i.a*x1
scalar m17_xi_dedup3_ok = ("$M17_ECHO" == "x1 _Ia_* x1 _IaXx1_*")
gen one = 1
global M17_ECHO ""
xi: _m17_echo y i.one*i.b x1
scalar m17_xi_one_cc_ok = ("$M17_ECHO" == "y one x1")
quietly ds _I*
scalar m17_xi_one_cc_v_ok = ("`r(varlist)'" == "_Ib_2")

* Malformed i. terms & partial-creation ordering
use "m17_base.dta", clear
capture xi i.
scalar m17_xi_mal_bare_rc = _rc
capture xi: regress y i.(a b)
scalar m17_xi_mal_paren_rc = _rc
capture xi i.distcode*
scalar m17_xi_mal_star_rc = _rc
capture xi i.a|
scalar m17_xi_mal_pipe_rc = _rc
capture xi: regress y i.a*c.x1
scalar m17_xi_mal_cdot_rc = _rc
capture xi: regress y i.a#i.b
scalar m17_xi_mal_hash_rc = _rc
capture xi: regress y i.a-b
scalar m17_xi_mal_range_rc = _rc
capture xi foo: regress y i.a
scalar m17_xi_bad_pfx_rc = _rc
capture xi i.a i.b*
scalar m17_xi_part_mal_rc = _rc
quietly ds _I*
scalar m17_xi_part_mal_v_ok = ("`r(varlist)'" == "_Ia_2 _Ia_3")

* --- Part 2: wrangle file_date / cross & explicit macro drop S_FN / S_FNDATE ---
clear
set obs 4
gen id = _n
gen wv = _n * 10
gen grp = mod(_n, 2) + 1
gen p1 = _n
gen p2 = _n + 10
save "m17_w_base.dta", replace

clear
set obs 2
gen id = _n
gen zv = _n * 100
save "m17_w_um.dta", replace

clear
set obs 2
gen id = _n + 10
gen wv = _n * 5
gen grp = 1
gen p1 = _n
gen p2 = _n
save "m17_w_ua.dta", replace

use "m17_w_base.dta", clear
local w_fn = c(filename)
local w_fd = c(filedate)

use "m17_w_base.dta", clear
merge 1:1 id using "m17_w_um.dta", nogen
scalar m17_w_merge_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
capture merge 1:1 id using "m17_w_um.dta", assert(match)
scalar m17_w_merge_af_rc = _rc
scalar m17_w_merge_af_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
append using "m17_w_ua.dta"
scalar m17_w_append_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
contract grp
scalar m17_w_contract_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
fillin id grp
scalar m17_w_fillin_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
cross using "m17_w_um.dta"
scalar m17_w_cross_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
expand 2 if id <= 2
scalar m17_w_expand_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
collapse (mean) wv, by(grp)
scalar m17_w_collapse_clr = (c(filename) == "" & c(filedate) == "")

use "m17_w_base.dta", clear
macro drop S_FN
scalar m17_md_sfn_ok = (c(filename) == "" & "$S_FN" == "" & c(filedate) == "`w_fd'" & "$S_FNDATE" == "`w_fd'")

use "m17_w_base.dta", clear
macro drop S_FNDATE
scalar m17_md_sfnd_ok = (c(filename) == "`w_fn'" & "$S_FN" == "`w_fn'" & c(filedate) == "" & "$S_FNDATE" == "")

use "m17_w_base.dta", clear
macro drop S_FN S_FNDATE
scalar m17_md_both_ok = (c(filename) == "" & c(filedate) == "")

use "m17_w_base.dta", clear
macro drop S_*
scalar m17_md_sstar_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
macro drop S_FN*
scalar m17_md_sfnstar_ok = (c(filename) == "`w_fn'" & c(filedate) == "`w_fd'")

use "m17_w_base.dta", clear
global m17_user_g "keep"
macro drop _all
scalar m17_md_all_ok = (c(filename) != "" & c(filedate) != "" & "$m17_user_g" == "")

use "m17_w_base.dta", clear
macro drop s_fn
scalar m17_md_lower_ok = (c(filename) != "" & c(filedate) != "")

* --- Part 3: ivreg2 / ranktest partial(), fwl(), orthog(), endog() varlist expansion ---
use "m17_base.dta", clear
xi: ivreg2 y (x1 = z1) i.date_id*i.rank_id, partial(_IdatXran_*)
scalar m17_iv_cc_b = _b[x1]
scalar m17_iv_cc_se = _se[x1]
scalar m17_iv_cc_p_ok = ("`e(partial)'" == "_IdatXran_2_2 _IdatXran_3_2")

use "m17_base.dta", clear
xi i.distcode7
ivreg2 y (x1 = z1) _Idistcode7*, partial(_Idistcode7*)
scalar m17_iv_wild_b = _b[x1]
scalar m17_iv_wild_p_ok = ("`e(partial)'" == "_Idistcode7_2 _Idistcode7_3 _Idistcode7_4" & e(partialcons) == 1)

ivreg2 y (x1 = z1) _Idistcode7*, partial(_Idistcode7_2 - _Idistcode7_4)
scalar m17_iv_spdash_b = _b[x1]
scalar m17_iv_spdash_ok = ("`e(partial)'" == "_Idistcode7_2 _Idistcode7_3 _Idistcode7_4")

ivreg2 y (x1 = z1) _Idistcode7*, partial(_Idistcode7_?)
scalar m17_iv_qm_b = _b[x1]

set varabbrev off
ivreg2 y (x1 = z1) _Idistcode7*, partial(_Idist~2)
scalar m17_iv_tilde_b = _b[x1]
scalar m17_iv_tilde_p_ok = ("`e(partial)'" == "_Idistcode7_2")
set varabbrev on

ivreg2 y (x1 = z1) _Idistcode7*, partial(_all)
scalar m17_iv_pall_b = _b[x1]
scalar m17_iv_pall_pcons = e(partialcons)

ivreg2 y (x1 = z1) _Idistcode7*, noconstant partial(_all)
scalar m17_iv_pall_nc_b = _b[x1]
scalar m17_iv_pall_nc_pcons = e(partialcons)

ivreg2 y (x1 = z1), partial(_all)
scalar m17_iv_pall_noex_b = _b[x1]
scalar m17_iv_pall_noex_pcons = e(partialcons)

ivreg2 y (x1 = z1) _Idistcode7*, partial((_Idistcode7_2 _Idistcode7_3))
scalar m17_iv_paren_b = _b[x1]

ivreg2 y (x1 = z1) _Idistcode7*, fwl(_Idistcode7*)
scalar m17_iv_fwl_b = _b[x1]

ivreg2 y (x1 = z1) i.a _Idistcode7*, partial(i.a _Idistcode7*)
scalar m17_iv_fv_wild_b = _b[x1]

ivreg2 y (x1 = z1 _Idistcode7*), orthog(_Idistcode7*)
scalar m17_iv_orthog_c = e(cstat)

ivreg2 y (x1 = z1 z2 _Idistcode7*), orthog(z1-z2)
scalar m17_iv_orthog_d = e(cstat)

ivreg2 y (x1 x2 = z1 z2 _Idistcode7*), endog(x*)
scalar m17_iv_endog_w = e(estat)

ivreg2 y (x1 x2 = z1 z2 _Idistcode7*), endog(x1-x2)
scalar m17_iv_endog_d = e(estat)

capture ivreg2 y (x1 = z1) _Idistcode7* if 0, partial(_Inope*)
scalar m17_iv_miss_prec_rc = _rc
capture ivreg2 y (x1 = z1) _Idistcode7*, partial(_Idistcode7_4 - _Idistcode7_2)
scalar m17_iv_revdash_rc = _rc
capture ivreg2 y (x1 = z1) _Idistcode7*, partial(_Idist~)
scalar m17_iv_ambig_tilde_rc = _rc
capture ivreg2 y (x1 = z1) a, partial(_Idistcode7*)
scalar m17_iv_role_rc = _rc

ranktest (x1) (z1), partial(_Idistcode7*)
scalar m17_rt_wild_chi2 = r(chi2)
ranktest (x1) (z1), partial(_Idist~2)
scalar m17_rt_tilde_chi2 = r(chi2)

* --- Part 4: anova model term wildcard / range / tilde expansion ---
use "m17_base.dta", clear
xi i.distcode7
anova y _Idistcode7*
scalar m17_an_wild_df = e(df_m)
scalar m17_an_wild_f = e(F)

anova y _Idistcode7_2 - _Idistcode7_4
scalar m17_an_spdash_f = e(F)

anova y (_Idistcode7_2 - _Idistcode7_4)
scalar m17_an_pdash_f = e(F)

anova y _Idistcode7_?
scalar m17_an_qm_f = e(F)

set varabbrev off
anova y _Idist~2
scalar m17_an_tilde_f = e(F)
set varabbrev on

anova y b#_Idistcode7*
scalar m17_an_hash_f = e(F)

anova y b##_Idistcode7*
scalar m17_an_dhash_f = e(F)

anova y b|_Idistcode7*
scalar m17_an_pipe_f = e(F)

anova y c._Idistcode7*
scalar m17_an_c_f = e(F)

anova y b / _Idistcode7*
scalar m17_an_slash_f = e(F)
scalar m17_an_slash_f1 = e(F_1)

capture anova y _Inope*
scalar m17_an_miss_rc = _rc
capture anova y _Idistcode7_4-_Idistcode7_2
scalar m17_an_revdash_rc = _rc
capture anova y _Idist~
scalar m17_an_ambig_rc = _rc

* --- Part 5: R2 closures (unbalanced non-collinear ANOVA ##, xi option/empty-pre/colon/mix, IV operated ~/range/_all) ---
clear
set obs 53
gen id = _n
gen a = cond(_n <= 15, 1, cond(_n <= 35, 2, 3))
gen b = cond(mod(_n, 5) <= 1 + (a == 2), 1, 2)
gen c = cond(mod(_n * 3 + b, 7) <= 2, 1, cond(mod(_n * 3 + b, 7) <= 4, 2, 3))
gen distcode7 = c
gen distcode8 = a
gen double x1 = sin(_n * 1.3) + 0.4 * a - 0.2 * c
gen double x2 = cos(_n * 0.9) - 0.3 * b + 0.5 * c
gen double z1 = sin(_n * 0.7) + 0.6 * x1 - 0.1 * c
gen double z2 = cos(_n * 1.1) + 0.5 * x2 + 0.2 * a
gen double y = 2.0 + 0.7 * x1 - 0.3 * x2 + 0.6 * (a == 2) - 0.9 * (b == 2) + 0.8 * (c == 3) + 1.1 * (b == 2 & c == 2) + 0.5 * sin(_n * 2.1)
save "m17_r2_unbal.dta", replace

* [P1-1 / P2-2 / P3-1] Unbalanced non-collinear ANOVA ## term order (Type III & sequential) and first-component range
use "m17_r2_unbal.dta", clear
xi i.c
xi, pre(_A) i.a

anova y b##_Ic_*
scalar m17_r2_an_t3_ss3 = e(ss_3)
scalar m17_r2_an_t3_ss4 = e(ss_4)
scalar m17_r2_an_t3_ss5 = e(ss_5)

anova y b##_Ic_*, sequential
scalar m17_r2_an_t1_ss3 = e(ss_3)
scalar m17_r2_an_t1_ss4 = e(ss_4)
scalar m17_r2_an_t1_f3 = e(F_3)
scalar m17_r2_an_t1_f4 = e(F_4)

anova y _Ic_*##b, sequential
scalar m17_r2_an_lhs_ss2 = e(ss_2)
scalar m17_r2_an_lhs_ss3 = e(ss_3)
scalar m17_r2_an_lhs_ss4 = e(ss_4)

anova y _Aa_*##_Ic_*, sequential
scalar m17_r2_an_2x2_ss5 = e(ss_5)
scalar m17_r2_an_2x2_ss6 = e(ss_6)
scalar m17_r2_an_2x2_ss7 = e(ss_7)
scalar m17_r2_an_2x2_ss8 = e(ss_8)

anova y a##b##_Ic_*, sequential
scalar m17_r2_an_3w_ss4 = e(ss_4)
scalar m17_r2_an_3w_ss5 = e(ss_5)
scalar m17_r2_an_3w_ss6 = e(ss_6)
scalar m17_r2_an_3w_ss11 = e(ss_11)

anova y (_Ic_2 - _Ic_3)##b, sequential
scalar m17_r2_an_pdash_ss3 = e(ss_3)
scalar m17_r2_an_pdash_ss4 = e(ss_4)

anova y c.(_Ic_2 - _Ic_3)#b
scalar m17_r2_an_cpdash_f = e(F)

anova y b#_Ic_2-_Ic_3
scalar m17_r2_an_rhsdash_f = e(F)

anova y a#_Ic_2-_Ic_3#b
scalar m17_r2_an_middash_f = e(F)

capture anova y _Ic_2-_Ic_3#b
scalar m17_r2_an_ldash_h_rc = _rc
capture anova y _Ic_2-_Ic_3##b
scalar m17_r2_an_ldash_dh_rc = _rc
capture anova y _Ic_2-_Ic_3|b
scalar m17_r2_an_ldash_p_rc = _rc
capture anova y c._Ic_2-_Ic_3#b
scalar m17_r2_an_cldash_rc = _rc

* [P1-2] Leading-comma xi option errors after noomit never swallowed
use "m17_r2_unbal.dta", clear
quietly ds
local base_nv = wordcount("`r(varlist)'")

capture xi, noomit pre(_Z i.a
scalar m17_r2_xi_unm_rc = _rc
quietly ds
scalar m17_r2_xi_unm_nv_ok = (wordcount("`r(varlist)'") == `base_nv')

capture xi, noomit pre(q-b) i.a
scalar m17_r2_xi_badc_rc = _rc
quietly ds
scalar m17_r2_xi_badc_nv_ok = (wordcount("`r(varlist)'") == `base_nv')

capture xi, noomit pre(_I123) i.a
scalar m17_r2_xi_len5_rc = _rc
quietly ds
scalar m17_r2_xi_len5_nv_ok = (wordcount("`r(varlist)'") == `base_nv')

capture xi, noomit pre(1a) i.a
scalar m17_r2_xi_dig_rc = _rc
quietly ds
scalar m17_r2_xi_dig_nv_ok = (wordcount("`r(varlist)'") == `base_nv')

xi, noomit pre i.a
quietly ds _I*
scalar m17_r2_xi_barepre_ok = ("`r(varlist)'" == "_Ia_1 _Ia_2 _Ia_3")

use "m17_r2_unbal.dta", clear
xi, noomit pre( _Z ) i.a
quietly ds _Z*
scalar m17_r2_xi_no_sppre_ok = ("`r(varlist)'" == "_Za_1 _Za_2 _Za_3")

use "m17_r2_unbal.dta", clear
xi, pre(_Z) pre(_W i.a
quietly ds _Z*
scalar m17_r2_xi_dup_unm_ok = ("`r(varlist)'" == "_Za_2 _Za_3")

* [P2-1] Empty prefix(" ") bookkeeping preserves recorded names across calls
use "m17_r2_unbal.dta", clear
xi, prefix(" ") i.a
xi, prefix(" ") i.b
scalar m17_r2_xi_p21_1_ok = ("`_dta[__xi__Vars__Prefix__]'" == "" & "`_dta[__xi__Vars__To__Drop__]'" == "a_2 a_3 b_2")

use "m17_r2_unbal.dta", clear
xi, prefix(" ") i.a
xi, prefix(_Z) i.b
scalar m17_r2_xi_p21_2a_ok = ("`_dta[__xi__Vars__Prefix__]'" == "_Z" & "`_dta[__xi__Vars__To__Drop__]'" == "a_2 a_3 _Zb_2")
xi, prefix(_Z) i.c
scalar m17_r2_xi_p21_2b_ok = ("`_dta[__xi__Vars__Prefix__]'" == "_Z _Z" & "`_dta[__xi__Vars__To__Drop__]'" == "a_3 _Zb_2 _Zc_2 _Zc_3")

* [P2-3] Standalone xi rejects colon inside parens & unquoted body
use "m17_r2_unbal.dta", clear
capture xi (i.a:i.b)
scalar m17_r2_xi_pcol_rc = _rc
quietly ds
scalar m17_r2_xi_pcol_nv_ok = (wordcount("`r(varlist)'") == `base_nv')
capture xi (a:i.a)
scalar m17_r2_xi_pcol2_rc = _rc
capture xi, noomit i.a:i.b
scalar m17_r2_xi_ncol_rc = _rc

* [P2-4] Mixed ~ and ? in xi term always returns r(198)
use "m17_r2_unbal.dta", clear
capture xi i.dist~?
scalar m17_r2_xi_mix1_rc = _rc
capture xi i.d?st~
scalar m17_r2_xi_mix2_rc = _rc
capture xi i.nope~?
scalar m17_r2_xi_mix0_rc = _rc

* [P1-3 / P2-5] ivreg2 / ivreghdfe / ranktest operated tilde, strict ascending ranges, _all
use "m17_r2_unbal.dta", clear
xi i.distcode7
tsset id

ivreg2 y (x1 = z1) _Idistcode7*, partial(c._Idist~2)
scalar m17_r2_iv_ctilde_b = _b[x1]
scalar m17_r2_iv_ctilde_p_ok = ("`e(partial)'" == "_Idistcode7_2")

ivreg2 y (x1 = z1) i.distcode7, partial(i.dist~7)
scalar m17_r2_iv_itilde_b = _b[x1]

ivreg2 y (x1 = z1) i.a _Idistcode7*, partial((i.a _Idist~2))
scalar m17_r2_iv_ptilde_b = _b[x1]

ivreg2 y (x1 = z1) L._Idistcode7_2, partial(L._Idist~2)
scalar m17_r2_iv_ltilde_b = _b[x1]

ivreg2 y (x1 = z1) L(1/2)._Idistcode7_2, partial(L(1/2)._Idist~2)
scalar m17_r2_iv_l12tilde_b = _b[x1]

ivreg2 y (x1 = z1) i.a#c._Idistcode7_2, partial(i.a#c._Idist~2)
scalar m17_r2_iv_htilde_b = _b[x1]

ivreg2 y (x1 = z1) _Idistcode7*, partial(c.(_Idistcode7_2 - _Idistcode7_3))
scalar m17_r2_iv_cpdash_b = _b[x1]

capture ivreg2 y (x1 = z1) _Idistcode7*, partial(c._Idistcode7_3-_Idistcode7_2)
scalar m17_r2_iv_crev_rc = _rc
capture ivreg2 y (x1 = z1) _Idistcode7*, partial(i._Idistcode7_3-_Idistcode7_2)
scalar m17_r2_iv_irev_rc = _rc
capture ivreg2 y (x1 = z1) _Idistcode7*, partial(c.(_Idistcode7_3-_Idistcode7_2))
scalar m17_r2_iv_cprev_rc = _rc
capture ivreg2 y (x1 = z1) i.a _Idistcode7*, partial((i.a _Idistcode7_3-_Idistcode7_2))
scalar m17_r2_iv_prev_rc = _rc
capture ivreg2 y (x1 = z1) _Idistcode7*, partial(c._Idist~)
scalar m17_r2_iv_cambig_rc = _rc

capture ivreg2 y (x1 x2 = z1 z2) _Idistcode7*, endog(_all)
scalar m17_r2_iv_endog_all_rc = _rc
capture ivreg2 y (x1 = z1 z2) _Idistcode7*, orthog(_all)
scalar m17_r2_iv_orthog_all_rc = _rc

ranktest (x1) (z1), partial(c._Idist~2)
scalar m17_r2_rt_ctilde_chi2 = r(chi2)
capture ranktest (x1) (z1), partial(c._Idistcode7_3-_Idistcode7_2)
scalar m17_r2_rt_crev_rc = _rc
"#;
    let case = DiffCase::new("wave2d_m17_xi_wrangle_macro_iv_anova", script)
        .with_reference_ssc_packages(["ivreg2", "ranktest"])
        .tolerances(1e-5, 1e-6)
        .require_scalars([
            // Part 1: xi
            scalar_key::scalar("m17_xi_tilde1_ok"),
            scalar_key::scalar("m17_xi_tilde2_ok"),
            scalar_key::scalar("m17_xi_tilde_cc_ok"),
            scalar_key::scalar("m17_xi_tilde_cx_ok"),
            scalar_key::scalar("m17_xi_tilde_vaoff_ok"),
            scalar_key::scalar("m17_xi_abbr_vaoff_rc"),
            scalar_key::scalar("m17_xi_tilde_ambig_rc"),
            scalar_key::scalar("m17_xi_tilde_miss_rc"),
            scalar_key::scalar("m17_xi_qm1_ok"),
            scalar_key::scalar("m17_xi_qm_cc_ok"),
            scalar_key::scalar("m17_xi_qm_ambig_rc"),
            scalar_key::scalar("m17_xi_qm_miss_rc"),
            scalar_key::scalar("m17_xi_colon_ok"),
            scalar_key::scalar("m17_xi_sa_paren_ok"),
            scalar_key::scalar("m17_xi_sa_brack_ok"),
            scalar_key::scalar("m17_xi_bare_drop_i_rc"),
            scalar_key::scalar("m17_xi_bare_keep_z_ok"),
            scalar_key::scalar("m17_xi_bare_colon_rc"),
            scalar_key::scalar("m17_xi_pre_emp_ok"),
            scalar_key::scalar("m17_xi_pre_empq_ok"),
            scalar_key::scalar("m17_xi_pre_q_ok"),
            scalar_key::scalar("m17_xi_pre_cq_ok"),
            scalar_key::scalar("m17_xi_pre_spq_ok"),
            scalar_key::scalar("m17_xi_pre_spq_char_ok"),
            scalar_key::scalar("m17_xi_pre_sp_pfx_ok"),
            scalar_key::scalar("m17_xi_pre_sp_lead_rc"),
            scalar_key::scalar("m17_xi_pre_len5_rc"),
            scalar_key::scalar("m17_xi_pre_digit_rc"),
            scalar_key::scalar("m17_xi_pre_p_rc"),
            scalar_key::scalar("m17_xi_noomit_up_rc"),
            scalar_key::scalar("m17_xi_omit_rc"),
            scalar_key::scalar("m17_xi_comma_ia_rc"),
            scalar_key::scalar("m17_xi_dup_pre_pfx_rc"),
            scalar_key::scalar("m17_xi_dup_pre_tr_rc"),
            scalar_key::scalar("m17_xi_dup_pre_lead_ok"),
            scalar_key::scalar("m17_xi_big9_ok"),
            scalar_key::scalar("m17_xi_big10_ok"),
            scalar_key::scalar("m17_xi_strl_rc"),
            scalar_key::scalar("m17_xi_allmiss_rc"),
            scalar_key::scalar("m17_xi_sa_if_rc"),
            scalar_key::scalar("m17_xi_sa_in_rc"),
            scalar_key::scalar("m17_xi_lead_if_ok"),
            scalar_key::scalar("m17_xi_zero_obs_rc"),
            scalar_key::scalar("m17_xi_dedup1_ok"),
            scalar_key::scalar("m17_xi_dedup2_ok"),
            scalar_key::scalar("m17_xi_dedup3_ok"),
            scalar_key::scalar("m17_xi_one_cc_ok"),
            scalar_key::scalar("m17_xi_one_cc_v_ok"),
            scalar_key::scalar("m17_xi_mal_bare_rc"),
            scalar_key::scalar("m17_xi_mal_paren_rc"),
            scalar_key::scalar("m17_xi_mal_star_rc"),
            scalar_key::scalar("m17_xi_mal_pipe_rc"),
            scalar_key::scalar("m17_xi_mal_cdot_rc"),
            scalar_key::scalar("m17_xi_mal_hash_rc"),
            scalar_key::scalar("m17_xi_mal_range_rc"),
            scalar_key::scalar("m17_xi_bad_pfx_rc"),
            scalar_key::scalar("m17_xi_part_mal_rc"),
            scalar_key::scalar("m17_xi_part_mal_v_ok"),
            // Part 2: wrangle file_date / cross & macro drop S_FN / S_FNDATE
            scalar_key::scalar("m17_w_merge_ok"),
            scalar_key::scalar("m17_w_merge_af_rc"),
            scalar_key::scalar("m17_w_merge_af_ok"),
            scalar_key::scalar("m17_w_append_ok"),
            scalar_key::scalar("m17_w_contract_ok"),
            scalar_key::scalar("m17_w_fillin_ok"),
            scalar_key::scalar("m17_w_cross_ok"),
            scalar_key::scalar("m17_w_expand_ok"),
            scalar_key::scalar("m17_w_collapse_clr"),
            scalar_key::scalar("m17_md_sfn_ok"),
            scalar_key::scalar("m17_md_sfnd_ok"),
            scalar_key::scalar("m17_md_both_ok"),
            scalar_key::scalar("m17_md_sstar_ok"),
            scalar_key::scalar("m17_md_sfnstar_ok"),
            scalar_key::scalar("m17_md_all_ok"),
            scalar_key::scalar("m17_md_lower_ok"),
            // Part 3: ivreg2 / ranktest option varlist expansion
            scalar_key::scalar("m17_iv_cc_b"),
            scalar_key::scalar("m17_iv_cc_se"),
            scalar_key::scalar("m17_iv_cc_p_ok"),
            scalar_key::scalar("m17_iv_wild_b"),
            scalar_key::scalar("m17_iv_wild_p_ok"),
            scalar_key::scalar("m17_iv_spdash_b"),
            scalar_key::scalar("m17_iv_spdash_ok"),
            scalar_key::scalar("m17_iv_qm_b"),
            scalar_key::scalar("m17_iv_tilde_b"),
            scalar_key::scalar("m17_iv_tilde_p_ok"),
            scalar_key::scalar("m17_iv_pall_b"),
            scalar_key::scalar("m17_iv_pall_pcons"),
            scalar_key::scalar("m17_iv_pall_nc_b"),
            scalar_key::scalar("m17_iv_pall_nc_pcons"),
            scalar_key::scalar("m17_iv_pall_noex_b"),
            scalar_key::scalar("m17_iv_pall_noex_pcons"),
            scalar_key::scalar("m17_iv_paren_b"),
            scalar_key::scalar("m17_iv_fwl_b"),
            scalar_key::scalar("m17_iv_fv_wild_b"),
            scalar_key::scalar("m17_iv_orthog_c"),
            scalar_key::scalar("m17_iv_orthog_d"),
            scalar_key::scalar("m17_iv_endog_w"),
            scalar_key::scalar("m17_iv_endog_d"),
            scalar_key::scalar("m17_iv_miss_prec_rc"),
            scalar_key::scalar("m17_iv_revdash_rc"),
            scalar_key::scalar("m17_iv_ambig_tilde_rc"),
            scalar_key::scalar("m17_iv_role_rc"),
            scalar_key::scalar("m17_rt_wild_chi2"),
            scalar_key::scalar("m17_rt_tilde_chi2"),
            // Part 4: anova model term wildcard / range / tilde expansion
            scalar_key::scalar("m17_an_wild_df"),
            scalar_key::scalar("m17_an_wild_f"),
            scalar_key::scalar("m17_an_spdash_f"),
            scalar_key::scalar("m17_an_pdash_f"),
            scalar_key::scalar("m17_an_qm_f"),
            scalar_key::scalar("m17_an_tilde_f"),
            scalar_key::scalar("m17_an_hash_f"),
            scalar_key::scalar("m17_an_dhash_f"),
            scalar_key::scalar("m17_an_pipe_f"),
            scalar_key::scalar("m17_an_c_f"),
            scalar_key::scalar("m17_an_slash_f"),
            scalar_key::scalar("m17_an_slash_f1"),
            scalar_key::scalar("m17_an_miss_rc"),
            scalar_key::scalar("m17_an_revdash_rc"),
            scalar_key::scalar("m17_an_ambig_rc"),
            // Part 5: R2 closures (P1-1..P3-1)
            scalar_key::scalar("m17_r2_an_t3_ss3"),
            scalar_key::scalar("m17_r2_an_t3_ss4"),
            scalar_key::scalar("m17_r2_an_t3_ss5"),
            scalar_key::scalar("m17_r2_an_t1_ss3"),
            scalar_key::scalar("m17_r2_an_t1_ss4"),
            scalar_key::scalar("m17_r2_an_t1_f3"),
            scalar_key::scalar("m17_r2_an_t1_f4"),
            scalar_key::scalar("m17_r2_an_lhs_ss2"),
            scalar_key::scalar("m17_r2_an_lhs_ss3"),
            scalar_key::scalar("m17_r2_an_lhs_ss4"),
            scalar_key::scalar("m17_r2_an_2x2_ss5"),
            scalar_key::scalar("m17_r2_an_2x2_ss6"),
            scalar_key::scalar("m17_r2_an_2x2_ss7"),
            scalar_key::scalar("m17_r2_an_2x2_ss8"),
            scalar_key::scalar("m17_r2_an_3w_ss4"),
            scalar_key::scalar("m17_r2_an_3w_ss5"),
            scalar_key::scalar("m17_r2_an_3w_ss6"),
            scalar_key::scalar("m17_r2_an_3w_ss11"),
            scalar_key::scalar("m17_r2_an_pdash_ss3"),
            scalar_key::scalar("m17_r2_an_pdash_ss4"),
            scalar_key::scalar("m17_r2_an_cpdash_f"),
            scalar_key::scalar("m17_r2_an_rhsdash_f"),
            scalar_key::scalar("m17_r2_an_middash_f"),
            scalar_key::scalar("m17_r2_an_ldash_h_rc"),
            scalar_key::scalar("m17_r2_an_ldash_dh_rc"),
            scalar_key::scalar("m17_r2_an_ldash_p_rc"),
            scalar_key::scalar("m17_r2_an_cldash_rc"),
            scalar_key::scalar("m17_r2_xi_unm_rc"),
            scalar_key::scalar("m17_r2_xi_unm_nv_ok"),
            scalar_key::scalar("m17_r2_xi_badc_rc"),
            scalar_key::scalar("m17_r2_xi_badc_nv_ok"),
            scalar_key::scalar("m17_r2_xi_len5_rc"),
            scalar_key::scalar("m17_r2_xi_len5_nv_ok"),
            scalar_key::scalar("m17_r2_xi_dig_rc"),
            scalar_key::scalar("m17_r2_xi_dig_nv_ok"),
            scalar_key::scalar("m17_r2_xi_barepre_ok"),
            scalar_key::scalar("m17_r2_xi_no_sppre_ok"),
            scalar_key::scalar("m17_r2_xi_dup_unm_ok"),
            scalar_key::scalar("m17_r2_xi_p21_1_ok"),
            scalar_key::scalar("m17_r2_xi_p21_2a_ok"),
            scalar_key::scalar("m17_r2_xi_p21_2b_ok"),
            scalar_key::scalar("m17_r2_xi_pcol_rc"),
            scalar_key::scalar("m17_r2_xi_pcol_nv_ok"),
            scalar_key::scalar("m17_r2_xi_pcol2_rc"),
            scalar_key::scalar("m17_r2_xi_ncol_rc"),
            scalar_key::scalar("m17_r2_xi_mix1_rc"),
            scalar_key::scalar("m17_r2_xi_mix2_rc"),
            scalar_key::scalar("m17_r2_xi_mix0_rc"),
            scalar_key::scalar("m17_r2_iv_ctilde_b"),
            scalar_key::scalar("m17_r2_iv_ctilde_p_ok"),
            scalar_key::scalar("m17_r2_iv_itilde_b"),
            scalar_key::scalar("m17_r2_iv_ptilde_b"),
            scalar_key::scalar("m17_r2_iv_ltilde_b"),
            scalar_key::scalar("m17_r2_iv_l12tilde_b"),
            scalar_key::scalar("m17_r2_iv_htilde_b"),
            scalar_key::scalar("m17_r2_iv_cpdash_b"),
            scalar_key::scalar("m17_r2_iv_crev_rc"),
            scalar_key::scalar("m17_r2_iv_irev_rc"),
            scalar_key::scalar("m17_r2_iv_cprev_rc"),
            scalar_key::scalar("m17_r2_iv_prev_rc"),
            scalar_key::scalar("m17_r2_iv_cambig_rc"),
            scalar_key::scalar("m17_r2_iv_endog_all_rc"),
            scalar_key::scalar("m17_r2_iv_orthog_all_rc"),
            scalar_key::scalar("m17_r2_rt_ctilde_chi2"),
            scalar_key::scalar("m17_r2_rt_crev_rc"),
        ]);
    run_wave2d(&case);
}

#[test]
fn wave2d_m17_r3_closures_parity() {
    let script = r#"
* --- R3 closures: IV TS isolation & role errors, nested ANOVA ##/#/|// & paren ranges, xi quote-only colon ---
clear
set obs 53
gen id = _n
gen a = cond(_n <= 15, 1, cond(_n <= 35, 2, 3))
gen b = cond(mod(_n, 5) <= 1 + (a == 2), 1, 2)
gen c = cond(mod(_n * 3 + b, 7) <= 2, 1, cond(mod(_n * 3 + b, 7) <= 4, 2, 3))
gen d = cond(mod(_n * 5 + a, 6) <= 2, 1, 2)
gen double x1 = sin(_n * 1.3) + 0.4 * a - 0.2 * c
gen double x2 = cos(_n * 0.9) - 0.3 * b + 0.5 * c
gen double z1 = sin(_n * 0.7) + 0.6 * x1 - 0.1 * c
gen double z2 = cos(_n * 1.1) + 0.5 * x2 + 0.2 * a
gen double y = 2.0 + 0.7 * x1 - 0.3 * x2 + 0.6 * (a == 2) - 0.9 * (b == 2) + 0.8 * (c == 3) + 1.1 * (b == 2 & c == 2) + 0.5 * sin(_n * 2.1)
save "m17_r3_unbal.dta", replace

* [R2 P1-1] ivreg2 / ranktest TS column isolation and TS existence/role error precedence
capture ivreg2 y (x1 = z1) x2, partial(L.x2)
scalar m17_r3_iv_nots_p_rc = _rc
capture ivreg2 y (x1 = z1) x2, endog(L.x2)
scalar m17_r3_iv_nots_e_rc = _rc
capture ivreg2 y (x1 = z1) x2, orthog(L.x2)
scalar m17_r3_iv_nots_o_rc = _rc

tsset id
capture ivreg2 y (x1 = z1) x2, partial(L.x2)
scalar m17_r3_iv_ts_p_rc = _rc
capture ivreg2 y (x1 = z1) x2, partial(L.nosuch)
scalar m17_r3_iv_ts_pno_rc = _rc
capture ivreg2 y (x1 = z1) x2 if 0, partial(L.x2)
scalar m17_r3_iv_ts_if0_p_rc = _rc
capture ivreg2 y (x1 = z1) x2 if 0, partial(L.nosuch)
scalar m17_r3_iv_ts_if0_pno_rc = _rc
capture ivreg2 y (x1 = z1) x2, orthog(L.x2)
scalar m17_r3_iv_ts_o_rc = _rc
capture ivreg2 y (x1 = z1) x2, endog(L.x2)
scalar m17_r3_iv_ts_e_rc = _rc
capture ivreg2 y (x1 = z1) x2, partial(L(1/2).x2)
scalar m17_r3_iv_ts_p12_rc = _rc
capture ivreg2 y (x1 = z1) x2, orthog(L(1/2).x2)
scalar m17_r3_iv_ts_o12_rc = _rc

ivreg2 y (x1 = z1) x2 L.x2, partial(*x2)
scalar m17_r3_iv_pstar_pc = e(partial_ct)
scalar m17_r3_iv_pstar_bL = _b[L.x2]
scalar m17_r3_iv_pstar_bx1 = _b[x1]
scalar m17_r3_iv_pstar_ok = ("`e(partial)'" == "x2")

ivreg2 y (x1 = z1) x2 L.x2, partial(L.*x2)
scalar m17_r3_iv_pLstar_pc = e(partial_ct)
scalar m17_r3_iv_pLstar_bx2 = _b[x2]
scalar m17_r3_iv_pLstar_ok = ("`e(partial)'" == "L.x2")

ivreg2 y (x1 = z1) x2 L.x2, partial(~x2)
scalar m17_r3_iv_ptilde_pc = e(partial_ct)
scalar m17_r3_iv_ptilde_bL = _b[L.x2]
scalar m17_r3_iv_ptilde_ok = ("`e(partial)'" == "x2")

capture ivreg2 y (x1 = z1) x2 L.x2, partial(L~x2)
scalar m17_r3_iv_pLtilde_rc = _rc
capture ivreg2 y (x1 = z1) x2 L.x2, partial(L)
scalar m17_r3_iv_pL_rc = _rc
capture ivreg2 y (x1 = z1) L.x2, partial(*x2)
scalar m17_r3_iv_pstar_miss_rc = _rc

ivreg2 y (x1 = z1) x2 L.x2, partial(_all)
scalar m17_r3_iv_pall_pc = e(partial_ct)
scalar m17_r3_iv_pall_bx1 = _b[x1]

ivreg2 y (x1 = z1 z2 L.z2), orthog(*z2)
scalar m17_r3_iv_ostar_df = e(cstatdf)
scalar m17_r3_iv_ostar_c = e(cstat)

ivreg2 y (x1 = z1 z2 L.z2), orthog(L.*z2)
scalar m17_r3_iv_oLstar_df = e(cstatdf)
scalar m17_r3_iv_oLstar_c = e(cstat)

ivreg2 y (x1 L.x1 = z1 z2 L.z1 L.z2), endog(*x1)
scalar m17_r3_iv_estar_df = e(estatdf)
scalar m17_r3_iv_estar_e = e(estat)

ranktest (L.x1) (L.z1), partial(*x2)
scalar m17_r3_rt_pstar_chi2 = r(chi2)
ranktest (L.x1) (L.z1), partial(L.*x2)
scalar m17_r3_rt_pLstar_chi2 = r(chi2)
capture ranktest (L.x1) (L.z1), partial(L)
scalar m17_r3_rt_pL_rc = _rc

* [R2 P1-2 / P2-1 / P3-1] Nested ANOVA ## / # / | / / and parenthesized first-component ranges
use "m17_r3_unbal.dta", clear
xi i.c

anova y a##(b##c), sequential
scalar m17_r3_an_abc_ss4 = e(ss_4)
scalar m17_r3_an_abc_ss5 = e(ss_5)
scalar m17_r3_an_abc_ss6 = e(ss_6)
scalar m17_r3_an_abc_ss7 = e(ss_7)

anova y (a##b)##c, sequential
scalar m17_r3_an_ab_c_ss3 = e(ss_3)
scalar m17_r3_an_ab_c_ss4 = e(ss_4)
scalar m17_r3_an_ab_c_ss5 = e(ss_5)

anova y a##(b##_Ic_*), sequential
scalar m17_r3_an_abIc_ss5 = e(ss_5)
scalar m17_r3_an_abIc_ss6 = e(ss_6)
scalar m17_r3_an_abIc_ss7 = e(ss_7)
scalar m17_r3_an_abIc_ss8 = e(ss_8)

anova y a##(b##(_Ic_2 _Ic_3)), sequential
scalar m17_r3_an_abIcP_ss7 = e(ss_7)

anova y a##((b##_Ic_*)), sequential
scalar m17_r3_an_abIcPP_ss7 = e(ss_7)

anova y a#(b##c), sequential
scalar m17_r3_an_aHbc_ss1 = e(ss_1)
scalar m17_r3_an_aHbc_ss2 = e(ss_2)
scalar m17_r3_an_aHbc_ss3 = e(ss_3)

anova y (b##c)#a, sequential
scalar m17_r3_an_bcHa_ss1 = e(ss_1)
scalar m17_r3_an_bcHa_ss2 = e(ss_2)

anova y a|(b##c), sequential
scalar m17_r3_an_aPbc_ss1 = e(ss_1)
scalar m17_r3_an_aPbc_ss2 = e(ss_2)
scalar m17_r3_an_aPbc_ss3 = e(ss_3)

anova y a##(b|c), sequential
scalar m17_r3_an_aDHbPc_ss1 = e(ss_1)
scalar m17_r3_an_aDHbPc_ss2 = e(ss_2)
scalar m17_r3_an_aDHbPc_ss3 = e(ss_3)

anova y (b|c)##a, sequential
scalar m17_r3_an_bPcDHa_ss1 = e(ss_1)
scalar m17_r3_an_bPcDHa_ss2 = e(ss_2)

anova y a##b|c, sequential
scalar m17_r3_an_aDHbPc2_ss1 = e(ss_1)
scalar m17_r3_an_aDHbPc2_ss2 = e(ss_2)

anova y a|b##c, sequential
scalar m17_r3_an_aPbDHc_ss1 = e(ss_1)
scalar m17_r3_an_aPbDHc_ss2 = e(ss_2)

anova y (a b##_Ic_*), sequential
scalar m17_r3_an_grp_ss4 = e(ss_4)
scalar m17_r3_an_grp_ss5 = e(ss_5)

anova y a / (b##c)
scalar m17_r3_an_sl_p_f1 = e(F_1)
scalar m17_r3_an_sl_p_f3 = e(F_3)
scalar m17_r3_an_sl_p_f4 = e(F_4)

anova y a / b##c
scalar m17_r3_an_sl_u_f1 = e(F_1)
scalar m17_r3_an_sl_u_f3 = e(F_3)

capture anova y (a##b / c)
scalar m17_r3_an_sl_in1_rc = _rc
capture anova y (a / c)
scalar m17_r3_an_sl_in2_rc = _rc

capture anova y (_Ic_2-_Ic_3#b)
scalar m17_r3_an_prng_h_rc = _rc
capture anova y ((_Ic_2-_Ic_3#b))
scalar m17_r3_an_pprng_h_rc = _rc
capture anova y (a _Ic_2-_Ic_3#b)
scalar m17_r3_an_parng_h_rc = _rc
capture anova y (_Ic_2-_Ic_3##b)
scalar m17_r3_an_prng_dh_rc = _rc
capture anova y (_Ic_2-_Ic_3|b)
scalar m17_r3_an_prng_p_rc = _rc
capture anova y a##(_Ic_2-_Ic_3#b)
scalar m17_r3_an_adh_prng_rc = _rc
capture anova y (c._Ic_2-_Ic_3#b)
scalar m17_r3_an_pcrng_h_rc = _rc

anova y ((_Ic_2-_Ic_3)#b)
scalar m17_r3_an_pprng_ok_f = e(F)

* [R2 P2-2] xi quote-only colon splitting & prefix-header paren validation (fresh dataset per probe)
use "m17_r3_unbal.dta", clear
capture xi, pre(_Z:W) i.a
scalar m17_r3_xi_col_unq_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, pre(_Z:W): regress y i.a
scalar m17_r3_xi_col_unq2_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, pre(_Z:
scalar m17_r3_xi_col_eof_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, pre("z:w") i.a
scalar m17_r3_xi_col_q1_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, pre("z:w"): regress y i.a
scalar m17_r3_xi_col_q2_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi i.a, pre("z:w")
scalar m17_r3_xi_col_q3_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi i.a, pre(`"z:w"')
scalar m17_r3_xi_col_cq1_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, pre(`"z:w"') i.a
scalar m17_r3_xi_col_cq2_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, noomit (i.a:i.b)
scalar m17_r3_xi_no_pcol_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, noomit (a) : regress y i.a
scalar m17_r3_xi_no_balp_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, noomit (a : regress y i.a
scalar m17_r3_xi_no_unmp_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, pre(_Z) (a:b)
scalar m17_r3_xi_pre_pcol_rc = _rc

use "m17_r3_unbal.dta", clear
capture xi, (a : regress y i.a
scalar m17_r3_xi_leadp_rc = _rc

use "m17_r3_unbal.dta", clear
xi, pre (_Z): regress y i.a
quietly ds _Z*
scalar m17_r3_xi_sp_pre_ok = ("`r(varlist)'" == "_Za_2 _Za_3")

use "m17_r3_unbal.dta", clear
capture xi, pre (_Z) i.a
scalar m17_r3_xi_sp_pre_sa_rc = _rc

use "m17_r3_unbal.dta", clear
xi i.a
xi, pre(_Z):
quietly ds _I*
scalar m17_r3_xi_empty_cmd_ok = ("`r(varlist)'" == "_Ia_2 _Ia_3")

use "m17_r3_unbal.dta", clear
xi, pre("z"): regress y i.a
quietly ds za_*
scalar m17_r3_xi_q_valid_ok = ("`r(varlist)'" == "za_2 za_3")

* --- R4 closures (R3 P1-1, P1-2, P2-1, P2-2, P2-3, P3-1) ---
* [R3 P1-1] ANOVA equal left-to-right precedence for ##, #, |
use "m17_r3_unbal.dta", clear
anova y a##b#c, sequential
scalar m17_r4_an_dh_h_ss1 = e(ss_1)
scalar m17_r4_an_dh_h_ss2 = e(ss_2)
scalar m17_r4_an_dh_h_ss3 = e(ss_3)

anova y a##(b#c), sequential
scalar m17_r4_an_dh_ph_ss1 = e(ss_1)
scalar m17_r4_an_dh_ph_ss2 = e(ss_2)
scalar m17_r4_an_dh_ph_ss3 = e(ss_3)

anova y a#b##c, sequential
scalar m17_r4_an_h_dh_ss1 = e(ss_1)
scalar m17_r4_an_h_dh_ss2 = e(ss_2)

anova y c.x1##c.x2#b, sequential
scalar m17_r4_an_cdh_h_ss1 = e(ss_1)
scalar m17_r4_an_cdh_h_ss2 = e(ss_2)
scalar m17_r4_an_cdh_h_ss3 = e(ss_3)

* [R3 P2-1] ANOVA `/` error-term chaining & duplicate-term `/` binding
anova y a / b##c / d
scalar m17_r4_an_sl1_f1 = e(F_1)
scalar m17_r4_an_sl1_f2m = missing(e(F_2))
scalar m17_r4_an_sl1_f3 = e(F_3)
scalar m17_r4_an_sl1_f4 = e(F_4)

anova y a / (b c) / d
scalar m17_r4_an_sl2_f1 = e(F_1)
scalar m17_r4_an_sl2_f2m = missing(e(F_2))
scalar m17_r4_an_sl2_f3 = e(F_3)

anova y a / b / d
scalar m17_r4_an_sl3_f1 = e(F_1)
scalar m17_r4_an_sl3_f2 = e(F_2)

anova y a b / b##c
scalar m17_r4_an_sl4_f1 = e(F_1)
scalar m17_r4_an_sl4_f2 = e(F_2)
scalar m17_r4_an_sl4_f3m = missing(e(F_3))
scalar m17_r4_an_sl4_f4 = e(F_4)

anova y a b / (b c)
scalar m17_r4_an_sl5_f1 = e(F_1)
scalar m17_r4_an_sl5_f2 = e(F_2)

anova y a b / b
scalar m17_r4_an_sl6_f1 = e(F_1)
scalar m17_r4_an_sl6_f2 = e(F_2)

anova y a b / b / d
scalar m17_r4_an_sl7_f1 = e(F_1)
scalar m17_r4_an_sl7_f2 = e(F_2)

anova y a / b c / b
scalar m17_r4_an_sl8_f1 = e(F_1)
scalar m17_r4_an_sl8_f2m = missing(e(F_2))
scalar m17_r4_an_sl8_f3 = e(F_3)

capture anova y a / / b
scalar m17_r4_an_sl_dbl_rc = _rc

* [R3 P2-2] ANOVA continuous `c.x` + `|` factor-first normalization & nesting validation
anova y c.x1##(b|c), sequential
scalar m17_r4_an_cx_p_dfm = e(df_m)
scalar m17_r4_an_cx_p_ss1 = e(ss_1)
scalar m17_r4_an_cx_p_ss2 = e(ss_2)
scalar m17_r4_an_cx_p_ss3 = e(ss_3)
test b|c#c.x1
scalar m17_r4_an_cx_t1_f = r(F)
test c.x1#b|c
scalar m17_r4_an_cx_t2_f = r(F)

anova y (b|c)##c.x1, sequential
scalar m17_r4_an_p_cx_ss1 = e(ss_1)
scalar m17_r4_an_p_cx_ss2 = e(ss_2)

anova y c.x1#(b|c), sequential
scalar m17_r4_an_cxhp_ss1 = e(ss_1)

anova y c.x1#b|c, sequential
scalar m17_r4_an_cxhbc_ss1 = e(ss_1)

anova y a|(b#c.x1), sequential
scalar m17_r4_an_apbcx_ss1 = e(ss_1)

anova y (b#c.x1)|a, sequential
scalar m17_r4_an_bcxpa_ss1 = e(ss_1)

anova y c.x1#a#b|c, sequential
scalar m17_r4_an_cxabc_ss1 = e(ss_1)

capture anova y c.x1|c
scalar m17_r4_an_cxc_rc = _rc
capture anova y c|c.x1
scalar m17_r4_an_ccx_rc = _rc
capture anova y b|c.x1#c
scalar m17_r4_an_bcxc_rc = _rc
capture anova y (b|c.x1)#a
scalar m17_r4_an_pbcxa_rc = _rc
capture anova y a|(b##c.x1)
scalar m17_r4_an_apbdhcx_rc = _rc
capture anova y c.x1|(b##c)
scalar m17_r4_an_cxpbdhc_rc = _rc
capture anova y c.x1#c.x2|(b#c)
scalar m17_r4_an_cx2p_rc = _rc

* [R3 P2-3] ivreg2 endog()/orthog() canonical multi-lag & lowercase/explicit-1 TS specs
use "m17_r3_unbal.dta", clear
tsset id
ivreg2 y (x1 = z1 L(1/2).z2), orthog(L(1/2).*z2)
scalar m17_r4_iv_o12w_df = e(cstatdf)
scalar m17_r4_iv_o12w_c = e(cstat)
scalar m17_r4_iv_o12w_ok = ("`e(clist)'" == "L.z2 L2.z2")

ivreg2 y (x1 = z1 L(1/2).z2), orthog(L(1/2).z2)
scalar m17_r4_iv_o12_c = e(cstat)

ivreg2 y (x1 = z1 z2 L.z2), orthog(l.*z2)
scalar m17_r4_iv_olw_df = e(cstatdf)
scalar m17_r4_iv_olw_c = e(cstat)
scalar m17_r4_iv_olw_ok = ("`e(clist)'" == "L.z2")

ivreg2 y (x1 = z1 z2 L.z2), orthog(L1.*z2)
scalar m17_r4_iv_oL1w_c = e(cstat)

ivreg2 y (x1 = z1 z2 L.z2), orthog(c.L.z2)
scalar m17_r4_iv_ocL_c = e(cstat)

ivreg2 y (x1 = z1 z2 L.z2), orthog(c.z2)
scalar m17_r4_iv_ocz_c = e(cstat)
scalar m17_r4_iv_ocz_ok = ("`e(clist)'" == "z2")

ivreg2 y (x1 L(1/2).x1 = z1 z2 L(1/2).z1 L(1/2).z2), endog(L(1/2).*x1)
scalar m17_r4_iv_e12w_df = e(estatdf)
scalar m17_r4_iv_e12w_e = e(estat)
scalar m17_r4_iv_e12w_ok = ("`e(elist)'" == "L.x1 L2.x1")

ivreg2 y (x1 L(1/2).x1 = z1 z2 L(1/2).z1 L(1/2).z2), endog(L(1/2).x1)
scalar m17_r4_iv_e12_e = e(estat)

ivreg2 y (x1 L.x1 = z1 z2 L.z1 L.z2), endog(l.*x1)
scalar m17_r4_iv_elw_e = e(estat)
scalar m17_r4_iv_elw_ok = ("`e(elist)'" == "L.x1")

ivreg2 y (x1 L.x1 = z1 z2 L.z1 L.z2), endog(c.x1)
scalar m17_r4_iv_ecx_e = e(estat)
scalar m17_r4_iv_ecx_ok = ("`e(elist)'" == "x1")

capture ivreg2 y (x1 = z1) a, orthog(i.a)
scalar m17_r4_iv_oia_rc = _rc

* [R3 P1-2 & P3-1] xi empty post-colon command drops recorded dummies + dup prefix unclosed paren
use "m17_r3_unbal.dta", clear
xi i.a
xi,:
capture ds _Ia_*
scalar m17_r4_xi_ec_rc = _rc
scalar m17_r4_xi_ec_chr_ok = ("`_dta[__xi__Vars__To__Drop__]'" == "" & "`_dta[__xi__Vars__Prefix__]'" == "")

use "m17_r3_unbal.dta", clear
xi i.a
xi, noomit:
capture ds _Ia_*
scalar m17_r4_xi_en_rc = _rc
scalar m17_r4_xi_en_chr_ok = ("`_dta[__xi__Vars__To__Drop__]'" == "" & "`_dta[__xi__Vars__Prefix__]'" == "")

use "m17_r3_unbal.dta", clear
xi i.a
xi, pre(_Z) i.b
xi, pre(_Z):
capture ds _Zb_*
scalar m17_r4_xi_ez_rc = _rc
quietly ds _Ia_*
scalar m17_r4_xi_ez_ok = ("`r(varlist)'" == "_Ia_2 _Ia_3" & "`_dta[__xi__Vars__To__Drop__]'" == "_Ia_2 _Ia_3" & "`_dta[__xi__Vars__Prefix__]'" == "_I _I")

use "m17_r3_unbal.dta", clear
xi i.a
xi, pre(" "):
quietly ds _Ia_*
scalar m17_r4_xi_esp_ok = ("`r(varlist)'" == "_Ia_2 _Ia_3" & "`_dta[__xi__Vars__To__Drop__]'" == "_Ia_2 _Ia_3")

use "m17_r3_unbal.dta", clear
capture xi, pre(_Z) pre(_W: regress y i.a
scalar m17_r4_xi_dp_u1_rc = _rc
capture xi i.a, pre(_Z) pre(_W
scalar m17_r4_xi_dp_u2_rc = _rc
capture xi, pre(_Z) pre(_W): regress y i.a
scalar m17_r4_xi_dp_bal_rc = _rc
"#;
    let case = DiffCase::new("wave2d_m17_r3_closures", script)
        .with_reference_ssc_packages(["ivreg2", "ranktest"])
        .tolerances(1e-5, 1e-6)
        .require_scalars([
            scalar_key::scalar("m17_r3_iv_nots_p_rc"),
            scalar_key::scalar("m17_r3_iv_nots_e_rc"),
            scalar_key::scalar("m17_r3_iv_nots_o_rc"),
            scalar_key::scalar("m17_r3_iv_ts_p_rc"),
            scalar_key::scalar("m17_r3_iv_ts_pno_rc"),
            scalar_key::scalar("m17_r3_iv_ts_if0_p_rc"),
            scalar_key::scalar("m17_r3_iv_ts_if0_pno_rc"),
            scalar_key::scalar("m17_r3_iv_ts_o_rc"),
            scalar_key::scalar("m17_r3_iv_ts_e_rc"),
            scalar_key::scalar("m17_r3_iv_ts_p12_rc"),
            scalar_key::scalar("m17_r3_iv_ts_o12_rc"),
            scalar_key::scalar("m17_r3_iv_pstar_pc"),
            scalar_key::scalar("m17_r3_iv_pstar_bL"),
            scalar_key::scalar("m17_r3_iv_pstar_bx1"),
            scalar_key::scalar("m17_r3_iv_pstar_ok"),
            scalar_key::scalar("m17_r3_iv_pLstar_pc"),
            scalar_key::scalar("m17_r3_iv_pLstar_bx2"),
            scalar_key::scalar("m17_r3_iv_pLstar_ok"),
            scalar_key::scalar("m17_r3_iv_ptilde_pc"),
            scalar_key::scalar("m17_r3_iv_ptilde_bL"),
            scalar_key::scalar("m17_r3_iv_ptilde_ok"),
            scalar_key::scalar("m17_r3_iv_pLtilde_rc"),
            scalar_key::scalar("m17_r3_iv_pL_rc"),
            scalar_key::scalar("m17_r3_iv_pstar_miss_rc"),
            scalar_key::scalar("m17_r3_iv_pall_pc"),
            scalar_key::scalar("m17_r3_iv_pall_bx1"),
            scalar_key::scalar("m17_r3_iv_ostar_df"),
            scalar_key::scalar("m17_r3_iv_ostar_c"),
            scalar_key::scalar("m17_r3_iv_oLstar_df"),
            scalar_key::scalar("m17_r3_iv_oLstar_c"),
            scalar_key::scalar("m17_r3_iv_estar_df"),
            scalar_key::scalar("m17_r3_iv_estar_e"),
            scalar_key::scalar("m17_r3_rt_pstar_chi2"),
            scalar_key::scalar("m17_r3_rt_pLstar_chi2"),
            scalar_key::scalar("m17_r3_rt_pL_rc"),
            scalar_key::scalar("m17_r3_an_abc_ss4"),
            scalar_key::scalar("m17_r3_an_abc_ss5"),
            scalar_key::scalar("m17_r3_an_abc_ss6"),
            scalar_key::scalar("m17_r3_an_abc_ss7"),
            scalar_key::scalar("m17_r3_an_ab_c_ss3"),
            scalar_key::scalar("m17_r3_an_ab_c_ss4"),
            scalar_key::scalar("m17_r3_an_ab_c_ss5"),
            scalar_key::scalar("m17_r3_an_abIc_ss5"),
            scalar_key::scalar("m17_r3_an_abIc_ss6"),
            scalar_key::scalar("m17_r3_an_abIc_ss7"),
            scalar_key::scalar("m17_r3_an_abIc_ss8"),
            scalar_key::scalar("m17_r3_an_abIcP_ss7"),
            scalar_key::scalar("m17_r3_an_abIcPP_ss7"),
            scalar_key::scalar("m17_r3_an_aHbc_ss1"),
            scalar_key::scalar("m17_r3_an_aHbc_ss2"),
            scalar_key::scalar("m17_r3_an_aHbc_ss3"),
            scalar_key::scalar("m17_r3_an_bcHa_ss1"),
            scalar_key::scalar("m17_r3_an_bcHa_ss2"),
            scalar_key::scalar("m17_r3_an_aPbc_ss1"),
            scalar_key::scalar("m17_r3_an_aPbc_ss2"),
            scalar_key::scalar("m17_r3_an_aPbc_ss3"),
            scalar_key::scalar("m17_r3_an_aDHbPc_ss1"),
            scalar_key::scalar("m17_r3_an_aDHbPc_ss2"),
            scalar_key::scalar("m17_r3_an_aDHbPc_ss3"),
            scalar_key::scalar("m17_r3_an_bPcDHa_ss1"),
            scalar_key::scalar("m17_r3_an_bPcDHa_ss2"),
            scalar_key::scalar("m17_r3_an_aDHbPc2_ss1"),
            scalar_key::scalar("m17_r3_an_aDHbPc2_ss2"),
            scalar_key::scalar("m17_r3_an_aPbDHc_ss1"),
            scalar_key::scalar("m17_r3_an_aPbDHc_ss2"),
            scalar_key::scalar("m17_r3_an_grp_ss4"),
            scalar_key::scalar("m17_r3_an_grp_ss5"),
            scalar_key::scalar("m17_r3_an_sl_p_f1"),
            scalar_key::scalar("m17_r3_an_sl_p_f3"),
            scalar_key::scalar("m17_r3_an_sl_p_f4"),
            scalar_key::scalar("m17_r3_an_sl_u_f1"),
            scalar_key::scalar("m17_r3_an_sl_u_f3"),
            scalar_key::scalar("m17_r3_an_sl_in1_rc"),
            scalar_key::scalar("m17_r3_an_sl_in2_rc"),
            scalar_key::scalar("m17_r3_an_prng_h_rc"),
            scalar_key::scalar("m17_r3_an_pprng_h_rc"),
            scalar_key::scalar("m17_r3_an_parng_h_rc"),
            scalar_key::scalar("m17_r3_an_prng_dh_rc"),
            scalar_key::scalar("m17_r3_an_prng_p_rc"),
            scalar_key::scalar("m17_r3_an_adh_prng_rc"),
            scalar_key::scalar("m17_r3_an_pcrng_h_rc"),
            scalar_key::scalar("m17_r3_an_pprng_ok_f"),
            scalar_key::scalar("m17_r3_xi_col_unq_rc"),
            scalar_key::scalar("m17_r3_xi_col_unq2_rc"),
            scalar_key::scalar("m17_r3_xi_col_eof_rc"),
            scalar_key::scalar("m17_r3_xi_col_q1_rc"),
            scalar_key::scalar("m17_r3_xi_col_q2_rc"),
            scalar_key::scalar("m17_r3_xi_col_q3_rc"),
            scalar_key::scalar("m17_r3_xi_col_cq1_rc"),
            scalar_key::scalar("m17_r3_xi_col_cq2_rc"),
            scalar_key::scalar("m17_r3_xi_no_pcol_rc"),
            scalar_key::scalar("m17_r3_xi_no_balp_rc"),
            scalar_key::scalar("m17_r3_xi_no_unmp_rc"),
            scalar_key::scalar("m17_r3_xi_pre_pcol_rc"),
            scalar_key::scalar("m17_r3_xi_leadp_rc"),
            scalar_key::scalar("m17_r3_xi_sp_pre_ok"),
            scalar_key::scalar("m17_r3_xi_sp_pre_sa_rc"),
            scalar_key::scalar("m17_r3_xi_empty_cmd_ok"),
            scalar_key::scalar("m17_r3_xi_q_valid_ok"),
            // R4 closures
            scalar_key::scalar("m17_r4_an_dh_h_ss1"),
            scalar_key::scalar("m17_r4_an_dh_h_ss2"),
            scalar_key::scalar("m17_r4_an_dh_h_ss3"),
            scalar_key::scalar("m17_r4_an_dh_ph_ss1"),
            scalar_key::scalar("m17_r4_an_dh_ph_ss2"),
            scalar_key::scalar("m17_r4_an_dh_ph_ss3"),
            scalar_key::scalar("m17_r4_an_h_dh_ss1"),
            scalar_key::scalar("m17_r4_an_h_dh_ss2"),
            scalar_key::scalar("m17_r4_an_cdh_h_ss1"),
            scalar_key::scalar("m17_r4_an_cdh_h_ss2"),
            scalar_key::scalar("m17_r4_an_cdh_h_ss3"),
            scalar_key::scalar("m17_r4_an_sl1_f1"),
            scalar_key::scalar("m17_r4_an_sl1_f2m"),
            scalar_key::scalar("m17_r4_an_sl1_f3"),
            scalar_key::scalar("m17_r4_an_sl1_f4"),
            scalar_key::scalar("m17_r4_an_sl2_f1"),
            scalar_key::scalar("m17_r4_an_sl2_f2m"),
            scalar_key::scalar("m17_r4_an_sl2_f3"),
            scalar_key::scalar("m17_r4_an_sl3_f1"),
            scalar_key::scalar("m17_r4_an_sl3_f2"),
            scalar_key::scalar("m17_r4_an_sl4_f1"),
            scalar_key::scalar("m17_r4_an_sl4_f2"),
            scalar_key::scalar("m17_r4_an_sl4_f3m"),
            scalar_key::scalar("m17_r4_an_sl4_f4"),
            scalar_key::scalar("m17_r4_an_sl5_f1"),
            scalar_key::scalar("m17_r4_an_sl5_f2"),
            scalar_key::scalar("m17_r4_an_sl6_f1"),
            scalar_key::scalar("m17_r4_an_sl6_f2"),
            scalar_key::scalar("m17_r4_an_sl7_f1"),
            scalar_key::scalar("m17_r4_an_sl7_f2"),
            scalar_key::scalar("m17_r4_an_sl8_f1"),
            scalar_key::scalar("m17_r4_an_sl8_f2m"),
            scalar_key::scalar("m17_r4_an_sl8_f3"),
            scalar_key::scalar("m17_r4_an_sl_dbl_rc"),
            scalar_key::scalar("m17_r4_an_cx_p_dfm"),
            scalar_key::scalar("m17_r4_an_cx_p_ss1"),
            scalar_key::scalar("m17_r4_an_cx_p_ss2"),
            scalar_key::scalar("m17_r4_an_cx_p_ss3"),
            scalar_key::scalar("m17_r4_an_cx_t1_f"),
            scalar_key::scalar("m17_r4_an_cx_t2_f"),
            scalar_key::scalar("m17_r4_an_p_cx_ss1"),
            scalar_key::scalar("m17_r4_an_p_cx_ss2"),
            scalar_key::scalar("m17_r4_an_cxhp_ss1"),
            scalar_key::scalar("m17_r4_an_cxhbc_ss1"),
            scalar_key::scalar("m17_r4_an_apbcx_ss1"),
            scalar_key::scalar("m17_r4_an_bcxpa_ss1"),
            scalar_key::scalar("m17_r4_an_cxabc_ss1"),
            scalar_key::scalar("m17_r4_an_cxc_rc"),
            scalar_key::scalar("m17_r4_an_ccx_rc"),
            scalar_key::scalar("m17_r4_an_bcxc_rc"),
            scalar_key::scalar("m17_r4_an_pbcxa_rc"),
            scalar_key::scalar("m17_r4_an_apbdhcx_rc"),
            scalar_key::scalar("m17_r4_an_cxpbdhc_rc"),
            scalar_key::scalar("m17_r4_an_cx2p_rc"),
            scalar_key::scalar("m17_r4_iv_o12w_df"),
            scalar_key::scalar("m17_r4_iv_o12w_c"),
            scalar_key::scalar("m17_r4_iv_o12w_ok"),
            scalar_key::scalar("m17_r4_iv_o12_c"),
            scalar_key::scalar("m17_r4_iv_olw_df"),
            scalar_key::scalar("m17_r4_iv_olw_c"),
            scalar_key::scalar("m17_r4_iv_olw_ok"),
            scalar_key::scalar("m17_r4_iv_oL1w_c"),
            scalar_key::scalar("m17_r4_iv_ocL_c"),
            scalar_key::scalar("m17_r4_iv_ocz_c"),
            scalar_key::scalar("m17_r4_iv_ocz_ok"),
            scalar_key::scalar("m17_r4_iv_e12w_df"),
            scalar_key::scalar("m17_r4_iv_e12w_e"),
            scalar_key::scalar("m17_r4_iv_e12w_ok"),
            scalar_key::scalar("m17_r4_iv_e12_e"),
            scalar_key::scalar("m17_r4_iv_elw_e"),
            scalar_key::scalar("m17_r4_iv_elw_ok"),
            scalar_key::scalar("m17_r4_iv_ecx_e"),
            scalar_key::scalar("m17_r4_iv_ecx_ok"),
            scalar_key::scalar("m17_r4_iv_oia_rc"),
            scalar_key::scalar("m17_r4_xi_ec_rc"),
            scalar_key::scalar("m17_r4_xi_ec_chr_ok"),
            scalar_key::scalar("m17_r4_xi_en_rc"),
            scalar_key::scalar("m17_r4_xi_en_chr_ok"),
            scalar_key::scalar("m17_r4_xi_ez_rc"),
            scalar_key::scalar("m17_r4_xi_ez_ok"),
            scalar_key::scalar("m17_r4_xi_esp_ok"),
            scalar_key::scalar("m17_r4_xi_dp_u1_rc"),
            scalar_key::scalar("m17_r4_xi_dp_u2_rc"),
            scalar_key::scalar("m17_r4_xi_dp_bal_rc"),
        ]);
    run_wave2d(&case);
}

/// `xi` bookkeeping lists of different lengths (`_dta[__xi__Vars__Prefix__]` against
/// `_dta[__xi__Vars__To__Drop__]`), as a shipped `.dta` can carry them. Each `m171_chk` scalar is
/// `1 * prefix list + 10 * name list + 100 * variables`, so 111 means all three match.
#[test]
fn wave2d_m17_1_hotfix_parity() {
    let script = r#"
clear all
program define m171_chk
    args nm p n v
    local pc : char _dta[__xi__Vars__Prefix__]
    local nc : char _dta[__xi__Vars__To__Drop__]
    local vl
    foreach w of varlist _all {
        if !inlist("`w'", "a", "b", "x", "y") local vl `vl' `w'
    }
    scalar `nm' = ("`pc'" == "`p'") + 10 * ("`nc'" == "`n'") + 100 * ("`vl'" == "`v'")
end

* 1. Shape of the regressed paper: a shipped .dta with stale names beside fewer prefix words, then
*    repeated prefix-form calls. Every call must replace the previous call's dummies.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
char _dta[__xi__Vars__Prefix__] "_I _I _I"
char _dta[__xi__Vars__To__Drop__] "o1 o2 o3 o4 o5 o6 o7 o8"
quietly save "m17_1_stale.dta", replace
use "m17_1_stale.dta", clear
forvalues i = 1/6 {
    quietly xi: regress y i.a
    scalar m171_k`i' = c(k)
}
scalar m171_b2 = _b[_Ia_2]
m171_chk m171_stale6 "_I _I" "_Ia_2 _Ia_3" "_Ia_2 _Ia_3"
quietly xi: regress y i.a*x
quietly xi: regress y i.b
m171_chk m171_stale8 "_I" "_Ib_2" "_Ib_2"

* 2. Names without any prefix list; prefix words without names; more prefix words than names.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
char _dta[__xi__Vars__To__Drop__] "s1 s2 s3 s4 s5"
xi i.a
xi i.b
m171_chk m171_nopre "_I" "_Ib_2" "_Ib_2"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
char _dta[__xi__Vars__Prefix__] "_I _I _I"
xi i.a
xi i.b
m171_chk m171_noname "_I" "_Ib_2" "_Ib_2"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
char _dta[__xi__Vars__Prefix__] "_Z _Z _Z _I _I"
char _dta[__xi__Vars__To__Drop__] "s1 s2"
xi i.a
m171_chk m171_extrap "_I _I" "_Ia_2 _Ia_3" "_Ia_2 _Ia_3"

* 3. Equal lengths are trusted as they stand: another prefix's stale names stay recorded.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
char _dta[__xi__Vars__Prefix__] "_Z _Z _Z"
char _dta[__xi__Vars__To__Drop__] "s1 s2 s3"
xi i.a
xi i.b
m171_chk m171_equal "_Z _Z _Z _I" "s1 s2 s3 _Ib_2" "_Ib_2"

* 4. Surviving unlabelled variables carry no prefix word, so later words match by position.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte s1 = 1
gen byte s2 = 1
gen byte s3 = 1
gen byte s4 = 1
gen byte s5 = 1
char _dta[__xi__Vars__Prefix__] "_I _I"
char _dta[__xi__Vars__To__Drop__] "s1 s2 s3 s4 s5"
xi i.a
m171_chk m171_live1 "_I _I" "s1 s2 s3 s4 s5 _Ia_2 _Ia_3" "s1 s2 s3 s4 s5 _Ia_2 _Ia_3"
xi i.b
m171_chk m171_live2 "_I" "s3 s4 s5 _Ia_2 _Ia_3 _Ib_2" "s3 s4 s5 _Ia_2 _Ia_3 _Ib_2"
xi i.a
m171_chk m171_live3 "_I _I" "_Ia_2 _Ia_3 _Ib_2 _Iaa2 _Iaa3" "_Ia_2 _Ia_3 _Ib_2 _Iaa2 _Iaa3"

* 5. prefix(" ") calls record names without prefix words.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
xi i.a
xi i.b, prefix(" ")
xi i.a
m171_chk m171_blank1 "_I _I" "b_2 _Ia_2 _Ia_3" "b_2 _Ia_2 _Ia_3"
xi i.b
m171_chk m171_blank2 "_I" "_Ia_3 _Ib_2" "_Ia_3 _Ib_2"
xi i.a
m171_chk m171_blank3 "_I _I" "_Ia_2 _Ia_3" "_Ia_2 _Ia_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
xi i.a, prefix(" ")
xi i.b
xi i.b
xi i.b, prefix(_Z)
m171_chk m171_blank4 "_I _I _Z" "a_3 _Ib_2 _Iba2 _Zb_2" "a_3 _Ib_2 _Iba2 _Zb_2"

* 6. Prefix words are read back from the labels: custom prefixes, relabelled and renamed dummies.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
xi i.a*i.b i.b*x, prefix(SIK)
char _dta[__xi__Vars__To__Drop__] `: char _dta[__xi__Vars__To__Drop__]' stale
xi i.a, prefix(QQ)
m171_chk m171_sik1 "SIK SIK SIK SIK SIK SIK QQ QQ" "SIKa_2 SIKa_3 SIKb_2 SIKaXb_2_2 SIKaXb_3_2 SIKbXx_2 QQa_2 QQa_3" "SIKa_2 SIKa_3 SIKb_2 SIKaXb_2_2 SIKaXb_3_2 SIKbXx_2 QQa_2 QQa_3"
xi i.b, prefix(SIK)
m171_chk m171_sik2 "QQ QQ SIK" "QQa_2 QQa_3 SIKb_2" "QQa_2 QQa_3 SIKb_2"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
xi i.a i.b, prefix(_Zab)
char _dta[__xi__Vars__To__Drop__] `: char _dta[__xi__Vars__To__Drop__]' stale
xi i.a, prefix(QQ)
m171_chk m171_zab "_Z _Z _Za QQ QQ" "_Zaba_2 _Zaba_3 _Zabb_2 QQa_2 QQa_3" "_Zaba_2 _Zaba_3 _Zabb_2 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
xi i.a
label variable _Ia_2 "Treated"
xi i.b, prefix(_Z)
char _dta[__xi__Vars__To__Drop__] `: char _dta[__xi__Vars__To__Drop__]' stale
xi i.a, prefix(QQ)
m171_chk m171_relab1 "_I _Z QQ QQ" "_Ia_2 _Ia_3 _Zb_2 QQa_2 QQa_3" "_Ia_2 _Ia_3 _Zb_2 QQa_2 QQa_3"
xi i.b
m171_chk m171_relab2 "_Z QQ QQ _I" "_Ia_3 _Zb_2 QQa_2 QQa_3 _Ib_2" "_Ia_3 _Zb_2 QQa_2 QQa_3 _Ib_2"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
xi i.a
rename _Ia_2 foo
char _dta[__xi__Vars__To__Drop__] `: char _dta[__xi__Vars__To__Drop__]' stale
xi i.b
m171_chk m171_ren "_I" "_Ib_2" "foo _Ib_2"

* 7. Label shapes, read back through one live name next to a stale one.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 "a=1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab1 "_I QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 "a 1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab2 "QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 "a"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab3 "_I QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 "zzz==1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab4 "QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Iabcx_1 = 1
label variable _Iabcx_1 "abcdef==1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Iabcx_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab5 "_I QQ QQ" "_Iabcx_1 QQa_2 QQa_3" "_Iabcx_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Iabx_1 = 1
label variable _Iabx_1 "abcdef==1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Iabx_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab6 "QQ QQ" "_Iabx_1 QQa_2 QQa_3" "_Iabx_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte ZpoX_1 = 1
label variable ZpoX_1 "(poor==1)*x"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "ZpoX_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab7 "QQ QQ" "ZpoX_1 QQa_2 QQa_3" "ZpoX_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte ZpooX_1 = 1
label variable ZpooX_1 "(poor==1)*x"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "ZpooX_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab8 "Z QQ QQ" "ZpooX_1 QQa_2 QQa_3" "ZpooX_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 "((a==1))"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab9 "QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 " a==1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab10 "_I QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 "   a==1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab11 "QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Iab_1 = 1
label variable _Iab_1 "(  ab==1)"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Iab_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab12 "_I QQ QQ" "_Iab_1 QQa_2 QQa_3" "_Iab_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 "(  ab==1)"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab13 "QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ia_1 = 1
label variable _Ia_1 "a == 1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Ia_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab14 "QQ QQ" "_Ia_1 QQa_2 QQa_3" "_Ia_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte a_2 = 1
label variable a_2 "a==2"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "a_2 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab15 "QQ QQ" "a_2 QQa_2 QQa_3" "a_2 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte hijklma_1 = 1
label variable hijklma_1 "a==1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "hijklma_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab16 "hijklm QQ QQ" "hijklma_1 QQa_2 QQa_3" "hijklma_1 QQa_2 QQa_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _IA_1 = 1
label variable _IA_1 "a==1"
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_IA_1 stale"
xi i.a, prefix(QQ)
m171_chk m171_lab17 "QQ QQ" "_IA_1 QQa_2 QQa_3" "_IA_1 QQa_2 QQa_3"

* 8. A recorded name also stands for its unique abbreviation, under set varabbrev on only.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Iab_25 = 1
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Iab_2"
xi i.a
m171_chk m171_abb1 "_I _I" "_Ia_2 _Ia_3" "_Ia_2 _Ia_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Iab_25 = 1
char _dta[__xi__Vars__Prefix__] "_I _I"
char _dta[__xi__Vars__To__Drop__] "_Iab_2 zz zy"
xi i.a
m171_chk m171_abb2 "_I _I" "_Iab_2 _Ia_2 _Ia_3" "_Iab_25 _Ia_2 _Ia_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Iab_25 = 1
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Iab_2"
set varabbrev off
xi i.a
set varabbrev on
m171_chk m171_abb3 "_I _I" "_Ia_2 _Ia_3" "_Iab_25 _Ia_2 _Ia_3"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Iab_25 = 1
gen byte _Iab_26 = 1
char _dta[__xi__Vars__Prefix__] "_I"
char _dta[__xi__Vars__To__Drop__] "_Iab_2"
xi i.a
m171_chk m171_abb4 "_I _I" "_Ia_2 _Ia_3" "_Iab_25 _Iab_26 _Ia_2 _Ia_3"

* 9. The rebuild also happens for a bare call and a failing term, but not for an option error.

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ix_1 = 1
char _dta[__xi__Vars__Prefix__] "_Z"
char _dta[__xi__Vars__To__Drop__] "_Ix_1 stale"
capture xi i.a, bogus
scalar m171_opt_rc = _rc
m171_chk m171_opt "_Z" "_Ix_1 stale" "_Ix_1"
xi
m171_chk m171_bare "" "_Ix_1" "_Ix_1"

clear
quietly set obs 24
gen byte a = mod(_n, 3) + 1
gen byte b = mod(_n, 2) + 1
gen double x = sin(_n * 1.3)
gen double y = 2 + 0.5 * x + (a == 2) + cos(_n * 2.1)
gen byte _Ix_1 = 1
char _dta[__xi__Vars__Prefix__] "_Z"
char _dta[__xi__Vars__To__Drop__] "_Ix_1 stale"
capture xi i.a*i.nosuch, prefix(QQ)
scalar m171_err_rc = _rc
m171_chk m171_err "QQ QQ" "_Ix_1 QQa_2 QQa_3" "_Ix_1 QQa_2 QQa_3"
"#;
    let case = DiffCase::new("wave2d_m17_1_hotfix", script)
        .tolerances(1e-9, 1e-9)
        .require_scalars([
            scalar_key::scalar("m171_k1"),
            scalar_key::scalar("m171_k2"),
            scalar_key::scalar("m171_k3"),
            scalar_key::scalar("m171_k4"),
            scalar_key::scalar("m171_k5"),
            scalar_key::scalar("m171_k6"),
            scalar_key::scalar("m171_b2"),
            scalar_key::scalar("m171_stale6"),
            scalar_key::scalar("m171_stale8"),
            scalar_key::scalar("m171_nopre"),
            scalar_key::scalar("m171_noname"),
            scalar_key::scalar("m171_extrap"),
            scalar_key::scalar("m171_equal"),
            scalar_key::scalar("m171_live1"),
            scalar_key::scalar("m171_live2"),
            scalar_key::scalar("m171_live3"),
            scalar_key::scalar("m171_blank1"),
            scalar_key::scalar("m171_blank2"),
            scalar_key::scalar("m171_blank3"),
            scalar_key::scalar("m171_blank4"),
            scalar_key::scalar("m171_sik1"),
            scalar_key::scalar("m171_sik2"),
            scalar_key::scalar("m171_zab"),
            scalar_key::scalar("m171_relab1"),
            scalar_key::scalar("m171_relab2"),
            scalar_key::scalar("m171_ren"),
            scalar_key::scalar("m171_lab1"),
            scalar_key::scalar("m171_lab2"),
            scalar_key::scalar("m171_lab3"),
            scalar_key::scalar("m171_lab4"),
            scalar_key::scalar("m171_lab5"),
            scalar_key::scalar("m171_lab6"),
            scalar_key::scalar("m171_lab7"),
            scalar_key::scalar("m171_lab8"),
            scalar_key::scalar("m171_lab9"),
            scalar_key::scalar("m171_lab10"),
            scalar_key::scalar("m171_lab11"),
            scalar_key::scalar("m171_lab12"),
            scalar_key::scalar("m171_lab13"),
            scalar_key::scalar("m171_lab14"),
            scalar_key::scalar("m171_lab15"),
            scalar_key::scalar("m171_lab16"),
            scalar_key::scalar("m171_lab17"),
            scalar_key::scalar("m171_abb1"),
            scalar_key::scalar("m171_abb2"),
            scalar_key::scalar("m171_abb3"),
            scalar_key::scalar("m171_abb4"),
            scalar_key::scalar("m171_opt_rc"),
            scalar_key::scalar("m171_opt"),
            scalar_key::scalar("m171_bare"),
            scalar_key::scalar("m171_err_rc"),
            scalar_key::scalar("m171_err"),
        ]);
    run_wave2d(&case);
}

/// `xi` looks each distinct recorded name up once per call (a repeated
/// token is not tried again as an abbreviation), and a recorded storage type or qualifier word
/// never stands for a variable it abbreviates.
#[test]
fn wave2d_m18_xi_recorded_names_live_parity() {
    let script = r#"
clear all
set varabbrev on

program define m18_make
    args names prefixes vars
    clear
    quietly set obs 24
    gen byte a = mod(_n, 3) + 1
    gen byte b = mod(_n, 2) + 1
    foreach v of local vars {
        gen byte `v' = 1
    }
    char _dta[__xi__Vars__Prefix__] "`prefixes'"
    char _dta[__xi__Vars__To__Drop__] "`names'"
end
program define m18_chk
    args nm p n v
    local pc : char _dta[__xi__Vars__Prefix__]
    local nc : char _dta[__xi__Vars__To__Drop__]
    local vl
    foreach w of varlist _all {
        if !inlist("`w'", "a", "b") local vl `vl' `w'
    }
    scalar `nm' = ("`pc'" == "`p'") + 10 * ("`nc'" == "`n'") + 100 * ("`vl'" == "`v'")
end

* 1. `_Iab_2` listed twice drops `_Iab_2` and leaves `_Iab_25`, which the second one abbreviates.
m18_make "_Iab_2 _Iab_2" "_I _I" "_Iab_2 _Iab_25"
xi i.a
m18_chk m18_dup1 "_I _I" "_Ia_2 _Ia_3" "_Iab_25 _Ia_2 _Ia_3"

m18_make "_Iab_2 _Iab_2 _Iab_2" "_I _W _I" "_Iab_2 _Iab_25"
xi i.a, prefix(_Z)
xi i.a, prefix(_W)
* `_W` dropped `_Iab_2`, so here the name abbreviates `_Iab_25`.
xi i.a
m18_chk m18_dup2 "_Z _Z _W _W _I _I" "_Za_2 _Za_3 _Wa_2 _Wa_3 _Ia_2 _Ia_3" "_Za_2 _Za_3 _Wa_2 _Wa_3 _Ia_2 _Ia_3"

* 2. Words that cannot name a variable in a varlist.
local k 0
foreach w in in if using with byte int long float double strL str1 str244 str2045 str05 _skip {
    local ++k
    m18_make "`w'" "_I" "`w'x"
    xi i.b
    m18_chk m18_kw`k' "_I" "_Ib_2" "`w'x _Ib_2"
}

* 3. Look-alikes that do stand for the variable they abbreviate.
local k 0
foreach w in str str0 str2046 _b _se _n _cons strL1 IN by {
    local ++k
    m18_make "`w'" "_I" "`w'x"
    xi i.b
    m18_chk m18_nk`k' "_I" "_Ib_2" "_Ib_2"
}
"#;
    let names = ["m18_dup1", "m18_dup2"]
        .map(String::from)
        .into_iter()
        .chain((1..=15).map(|k| format!("m18_kw{k}")))
        .chain((1..=10).map(|k| format!("m18_nk{k}")));
    let case = DiffCase::new("wave2d_m18_xi_recorded_names", script)
        .tolerances(1e-9, 1e-9)
        .require_scalars(names.map(|n| scalar_key::scalar(&n)));
    run_wave2d(&case);
}

/// Block headers that put another block command behind a condition
/// (`if exp foreach ... {`, `else if exp forvalues ... {`, `else while exp {`), and `if` / `while`
/// conditions glued to the keyword (`else if"`x'"=="v" {`).
#[test]
fn wave2d_m18_compound_block_headers_live_parity() {
    let script = r#"
clear all
local n 3
local t v

* 1. Straight from a do-file.
local out
if 1 forvalues i = 1/`++n' {
    local out `out' `i'
}
else local out `out' E
scalar m18_t1 = ("`out' `n'" == "1 2 3 4 4")

local out
if 0 forvalues i = 1/`++n' {
    local out `out' `i'
}
else local out `out' E
scalar m18_t2 = ("`out' `n'" == "E 5")

local out
if 0 foreach i in a b {
    local out `out' `i'
}
else if "`t'" == "v" foreach i of numlist 1/3 5 {
    if `i' == 2 continue
    if `i' == 5 continue, break
    local out `out' `i'
}
else {
    local out `out' E
}
scalar m18_t3 = ("`out'" == "1 3")

local out
if (1 == 2) | inlist(3, 3) if !missing(1) {
    local out `out' x
}
if 1 frame default {
    local out `out' f
}
if 1 quietly {
    local out `out' q
}
scalar m18_t4 = ("`out'" == "x f q")

local out
if"`t'"=="w" {
    local out `out' a
}
else if"`t'"=="v" {
    local out `out' b
}
else {
    local out `out' c
}
if`"`t'"'=="v" {
    local out `out' d
}
if!0 {
    local out `out' e
}
if-1 foreach i in g h {
    local out `out' `i'
}
while"`t'"=="v" {
    local out `out' w
    local t u
}
scalar m18_t5 = ("`out'" == "b d e g h w")

* 2. Inside a loop, where `else` can also open a loop.
local out
forvalues k = 0/1 {
    if `k' {
        local out `out' T
    }
    else foreach i in a b {
        local out `out' `i'
    }
    local w 2
    if `k' while `w' > 0 {
        local out `out' w`w'
        local --w
    }
}
scalar m18_l1 = ("`out'" == "a b T w2 w1")

* 3. Inside a program.
program define m18_p, rclass
    args k t
    local out
    if `k' {
        local out `out' T
    }
    else forvalues i = 1/2 {
        local out `out' `i'
    }
    if"`t'"=="v" {
        local out `out' v
    }
    else if"`t'"=="w" foreach i in c d {
        local out `out' `i'
    }
    else {
        local out `out' z
    }
    if 0 {
    }
    else while 0 {
        local out `out' never
    }
    else local out `out' E
    local w 3
    if 0 {
    }
    else while `w' > 0 {
        local out `out' w`w'
        local --w
    }
    return local out `out'
end
m18_p 1 v
scalar m18_p1 = ("`r(out)'" == "T v E w3")
m18_p 0 w
scalar m18_p2 = ("`r(out)'" == "1 2 c d E w3")
m18_p 0 q
scalar m18_p3 = ("`r(out)'" == "1 2 z E w3")

* 4. Straight from a do-file, `else` cannot open a loop, whether or not it applies.
capture do "m18_e1.do"
scalar m18_e1 = _rc
capture do "m18_e2.do"
scalar m18_e2 = _rc
capture do "m18_e3.do"
scalar m18_e3 = _rc
capture do "m18_e4.do"
scalar m18_e4 = _rc

* 5. A range that is empty or has an unmatched parenthesis.
capture do "m18_r1.do"
scalar m18_r1 = _rc
capture do "m18_r2.do"
scalar m18_r2 = _rc
capture do "m18_r3.do"
scalar m18_r3 = _rc
program define m18_bad
    forvalues i = 1(1 {
    }
end
capture m18_bad
scalar m18_r4 = _rc
capture do "m18_r5.do"
scalar m18_r5 = _rc
capture do "m18_r6.do"
scalar m18_r6 = _rc
capture do "m18_r7.do"
scalar m18_r7 = _rc
local lone "a( b"
capture do "m18_r8.do"
scalar m18_r8 = _rc
local out
foreach i in "a(" `"b["' (c d] {
    local out `out' `i'
}
scalar m18_r9 = ("`out'" == "a( b[ (c d]")

* 6. A do-file run by a program is still read as a do-file.
program define m18_sub
    capture do "m18_e2.do"
    scalar m18_s1 = _rc
    capture include "m18_e2.do"
    scalar m18_s2 = _rc
    capture run "m18_r2.do"
    scalar m18_s3 = _rc
    global m18_w
    do "m18_w.do"
    scalar m18_s4 = ("$m18_w" == "3 2 1 0 -1")
    forvalues k = 1/1 {
        capture do "m18_e1.do"
        scalar m18_s5 = _rc
    }
    do "m18_p.do"
    scalar m18_s6 = r(ok)
end
m18_sub

* 7. In stored code the `while` behind an `if` re-reads its condition however macros build the
*    header: an operator, nothing at all, or the word `while` itself.
program define m18_w, rclass
    local op "=="
    local none
    local wh while
    local all 1 while
    local t while
    foreach form in op none quiet word all text glued twice {
        local w 3
        local g 0
        if "`form'" == "op" {
            if 1 `op' 1 while `w' > 0 {
                local --w
                if `++g' > 6 continue, break
            }
        }
        if "`form'" == "none" {
            if 1 `none' while `w' > 0 {
                local --w
                if `++g' > 6 continue, break
            }
        }
        if "`form'" == "quiet" {
            if 1 `op' 1 quietly while `w' > 0 {
                local --w
                if `++g' > 6 continue, break
            }
        }
        if "`form'" == "word" {
            if 1 `wh' `w' > 0 {
                local --w
                if `++g' > 6 continue, break
            }
        }
        if "`form'" == "all" {
            if `all' `w' > 0 {
                local --w
                if `++g' > 6 continue, break
            }
        }
        if "`form'" == "text" {
            if "`t'" == "while" while `w' > 0 {
                local --w
                if `++g' > 6 continue, break
            }
        }
        if "`form'" == "glued" {
            if 1 `op' 1 while!(`w' <= 0) {
                local --w
                if `++g' > 6 continue, break
            }
        }
        if "`form'" == "twice" {
            if 1 `op' 1 if 2 `op' 2 while `w' > 0 {
                local --w
                if `++g' > 6 continue, break
            }
        }
        return scalar `form' = `g'
    }
end
m18_w
foreach form in op none quiet word all text glued twice {
    scalar m18_w_`form' = r(`form')
}
"#;
    let own_do_files: [(&str, &str); 13] = [
        ("m18_e1.do", "if 1 {\n}\nelse foreach i in a b {\n}\n"),
        ("m18_e2.do", "if 0 {\n}\nelse forvalues i = 1/2 {\n}\n"),
        ("m18_e3.do", "if 0 {\n}\nelse while 0 {\n}\n"),
        ("m18_e4.do", "if 0 {\n}\nelse if 1 forvalues i = 1/2 {\n}\n"),
        ("m18_r1.do", "forvalues i = 1/ {\n}\n"),
        ("m18_r2.do", "forvalues i = 1(1 {\n}\n"),
        ("m18_r3.do", "forvalues i = 1 1)3 {\n}\n"),
        ("m18_r5.do", "if 0 forvalues i = 1(1 {\n}\n"),
        ("m18_r6.do", "forvalues i = \"(\" (1 {\n}\n"),
        ("m18_r7.do", "foreach i in a( b {\n}\n"),
        (
            "m18_r8.do",
            "local lone \"a( b\"\nforeach i in `lone' {\n}\n",
        ),
        (
            "m18_w.do",
            "local w 3\nif 1 while `w' > 0 {\nglobal m18_w $m18_w `w'\nlocal --w\nif `w' < -1 continue, break\n}\n",
        ),
        (
            "m18_p.do",
            "program define m18_inner, rclass\nif 0 {\n}\nelse foreach i in a b {\nreturn scalar ok = 1\n}\nend\nm18_inner\n",
        ),
    ];
    let mut case = DiffCase::new("wave2d_m18_block_headers", script);
    for (name, text) in own_do_files {
        case = case.with_input_file(name, text.as_bytes().to_vec());
    }
    let case = case.tolerances(1e-9, 1e-9).require_scalars(
        [
            "m18_t1",
            "m18_t2",
            "m18_t3",
            "m18_t4",
            "m18_t5",
            "m18_l1",
            "m18_p1",
            "m18_p2",
            "m18_p3",
            "m18_e1",
            "m18_e2",
            "m18_e3",
            "m18_e4",
            "m18_r1",
            "m18_r2",
            "m18_r3",
            "m18_r4",
            "m18_r5",
            "m18_r6",
            "m18_r7",
            "m18_r8",
            "m18_r9",
            "m18_s1",
            "m18_s2",
            "m18_s3",
            "m18_s4",
            "m18_s5",
            "m18_s6",
            "m18_w_op",
            "m18_w_none",
            "m18_w_quiet",
            "m18_w_word",
            "m18_w_all",
            "m18_w_text",
            "m18_w_glued",
            "m18_w_twice",
        ]
        .map(scalar_key::scalar),
    );
    run_wave2d(&case);
}

/// The closing brace of a `while` goes back to its header. In a program or
/// loop that is the whole line, so an `if` or `else` in front is tested again on every pass;
/// straight from a do-file it is only the `while`. A captured error ends the pass, not the loop.
#[test]
fn wave2d_m18_while_passes_live_parity() {
    let script = r#"
clear all

program define m18_same
    args nm got want
    scalar m18_`nm' = ("`got'" == "`want'")
end

* 1. In a program: the `if` in front is expanded and tested again, and a later `else` sees it.
program define m18_prog
    local ok 1
    local w 3
    local out
    if `ok' while `w' > 0 {
        local out `out' `w'
        local --w
        local ok 0
    }
    else local out `out' E
    m18_same flip "`out'" "3 E"

    local n 0
    local m 0
    local out
    if `++n' < 3 while `++m' < 9 {
        local out `out' x
    }
    else local out `out' E
    m18_same count "`out' `n' `m'" "x x E 3 3"

    local wh while
    local n 0
    local w 3
    local out
    if `++n' == 1 `wh' `w' > 0 {
        local out `out' `w'
        local --w
    }
    m18_same macro "`out' `n'" "3 2"

    local a 1
    local b 1
    local w 3
    local out
    if `a' if `b' quietly:while `w' > 0 {
        local out `out' `w'
        local --w
        local b = `w' > 1
    }
    else local out `out' E
    m18_same chain "`out'" "3 2"

    local w 3
    local out
    if `w' while `w' > 0 {
        local --w
        if `w' == 1 {
            continue
        }
        local out `out' `w'
    }
    else {
        local out `out' E
    }
    m18_same cont "`out'" "2 0 E"

    * `else while` runs once, and `continue` works in it.
    local out
    if 0 {
    }
    else while 1 {
        local out `out' a
        continue, break
        local out `out' b
    }
    else local out `out' E
    m18_same elsebrk "`out'" "a"
    local m 0
    local out
    if 0 {
    }
    else while `++m' < 9 {
        local out `out' a
        if 0 {
        }
    }
    else local out `out' E
    m18_same else "`out' `m'" "a 2"
end
m18_prog

* 2. In a loop: leaving the `else while` does not leave the loop around it.
local out
forvalues k = 1/3 {
    if `k' == 2 {
        local out `out' T
    }
    else while 1 {
        local out `out' `k'
        continue, break
    }
    local out `out' _
}
m18_same nest "`out'" "1 _ T _ 3 _"

* 3. Straight from a do-file the `if` is tested once.
scalar sk = 1
scalar sw = 3
local n 0
local out
if `++n' & sk while sw > 0 {
    local out `out' `=sw'
    scalar sw = sw - 1
    scalar sk = 0
}
else local out `out' E
m18_same top "`out' `n'" "3 2 1 1"

* 4. An `else` after a `while` runs unless the loop was left by `continue, break`.
local w 2
local out
if 1 {
}
while `w' > 0 {
    local out `out' `w'
    local --w
    if 1 {
    }
}
else local out `out' E
m18_same plain "`out'" "2 1 E"
local out
if 0 {
}
while 1 {
    local out `out' x
    continue, break
}
else local out `out' E
m18_same plainbrk "`out'" "x"

* 5. `capture` covers one pass at a time.
program define m18_cap
    local w 3
    local out
    capture while `w' > 0 {
        local out `out' `w':`=_rc'
        local --w
        error 7
    }
    m18_same capprog "`out' `=_rc'" "3:0 2:7 1:7 0"
    local w 3
    local out
    if `w' > 1 capture noisily while `w' > 0 {
        local out `out' `w'
        local --w
        if `w' == 1 exit 5
    }
    m18_same capif "`out' `=_rc'" "3 2 5"
end
capture
m18_cap
local w 3
local out
capture while `w' > 0 {
    local out `out' `w'
    local --w
    forvalues i = 1/2 {
        error 7
    }
}
m18_same captop "`out' `=_rc'" "3 2 1 0"
capture {
    while 1 {
        error 7
    }
}
scalar m18_capblock = _rc

* 6. A scalar or variable called `while`.
quietly set obs 2
scalar while = 3
local out
if 1 while while > 0 {
    local out `out' `=while'
    scalar while = while - 1
}
gen int whiles = 2
rename whiles while
program define m18_name
    local out
    if while[1] > 1 while while[1] > 0 {
        local out `out' `=while[1]'
        quietly replace while = while - 1
    }
    else local out `out' E
    c_local out2 `out'
end
m18_name
m18_same name "`out' `out2'" "3 2 1 2 E"
"#;
    let names = [
        "flip", "count", "macro", "chain", "cont", "elsebrk", "else", "nest", "top", "plain",
        "plainbrk", "capprog", "capif", "captop", "capblock", "name",
    ];
    let case = DiffCase::new("wave2d_m18_while_passes", script)
        .tolerances(1e-9, 1e-9)
        .require_scalars(names.map(|n| scalar_key::scalar(&format!("m18_{n}"))));
    run_wave2d(&case);
}

/// `text` with every `T mark` line (also behind an `else`) adding `mark` to `$m18_r`.
fn m18_record(text: &str) -> String {
    text.lines()
        .map(|line| match line.rsplit_once("T ") {
            Some((before, mark)) if before.is_empty() || before == "else " => {
                format!("{before}global m18_r $m18_r {mark}\n")
            }
            _ => format!("{line}\n"),
        })
        .collect()
}

/// Which `if` an `else` belongs to. A do-file, or a block that is not an
/// `if`, `else` or `while`, starts with the state of the `if` before it and gives that state back at its end,
/// whatever ran inside and however it ended. An `if` or `while` whose condition held leaves no
/// `else` to run, inside or after it, even after an error under `capture`.
#[test]
fn wave2d_m18_else_state_live_parity() {
    let blocks = [
        ("q", "quietly {\n", "}\n"),
        ("c", "capture {\n", "}\n"),
        ("fr", "frame default {\n", "}\n"),
        ("fv", "forvalues i = 1/2 {\n", "}\n"),
        ("fe", "capture foreach i in 1 {\n", "}\n"),
        ("qq", "quietly {\nnoisily {\n", "}\n}\n"),
        ("brk", "forvalues i = 1/2 {\n", "continue, break\n}\n"),
    ];
    // What runs inside; the ones ending in `err` leave the block early and need a `capture`.
    let inside = [
        ("none", ""),
        ("if0", "if 0 {\n}\n"),
        ("if1", "if 1 {\n}\n"),
        ("line", "if 1 local z 1\n"),
        ("wh", "local g 0\nwhile `g' < 2 {\nlocal ++g\n}\n"),
        ("whb", "while 1 {\ncontinue, break\n}\n"),
        ("cif", "capture if 1 {\nerror 7\n}\n"),
        ("err", "if 1 {\nerror 7\n}\n"),
        ("wherr", "while 1 {\nerror 7\n}\n"),
        ("linerr", "if 0 {\n}\nif 1 error 7\n"),
    ];
    // (name, text, record)
    let mut cases: Vec<(String, String, String)> = [
        (
            "o_cif",
            "if 0 {\n}\ncapture if 1 {\nT 1\nerror 7\n}\nelse T E\nT 3\n",
            "1 3",
        ),
        ("o_line", "capture if 1 error 7\nelse T E\nT 3\n", "3"),
        (
            "o_elif",
            "if 0 {\n}\ncapture else if 1 {\nT 1\nerror 7\n}\nelse T E\nT 3\n",
            "1 3",
        ),
        (
            "o_else",
            "if 0 {\n}\ncapture else {\nif 1 {\n}\nT 1\nerror 7\n}\nelse T E\nT 3\n",
            "1 E 3",
        ),
        ("o_in", "if 1 {\nelse T E\nT 1\n}\nT 3\n", "1 3"),
        (
            "o_wh",
            "local g 0\nwhile `g' < 2 {\nelse T in\nlocal ++g\n}\nelse T E\nT 3\n",
            "E 3",
        ),
        (
            "o_cwh",
            "local g 0\ncapture while `g' < 2 {\nlocal ++g\nT `g'\nerror 7\n}\nelse T E\nT 3\n",
            "1 2 E 3",
        ),
        (
            "o_do",
            "if 1 {\n}\nrun m18_e_sub.do 0\nelse T E\nif 0 {\n}\ninclude m18_e_sub.do\nrun m18_e_sub.do 1\nelse T F\nT 3\n",
            "in in F 3",
        ),
        (
            "o_ifloop",
            "if 1 forvalues i = 1/2 {\nif 0 {\n}\n}\nelse T E\nT 3\n",
            "3",
        ),
    ]
    .map(|(name, text, ran)| (name.to_string(), text.to_string(), ran.to_string()))
    .to_vec();
    for (block, open, close) in blocks {
        let (mut text, mut ran) = (String::new(), Vec::new());
        for (mark, body) in inside {
            if mark.ends_with("err") && !open.starts_with("capture") {
                continue;
            }
            for outer in [0, 1] {
                text += &format!("if {outer} {{\n}}\n{open}{body}{close}else T {mark}{outer}\n");
            }
            ran.push(format!("{mark}0"));
        }
        // The `else` of the `if` before the block, inside it.
        for (outer, mark) in [(0, "a"), (1, "b")] {
            text += &format!("if {outer} {{\n}}\n{open}else T {mark}\n{close}");
        }
        let passes = if block == "fv" { 2 } else { 1 };
        ran.extend(vec!["a".to_string(); passes]);
        cases.push((block.to_string(), text, ran.join(" ")));
    }
    let mut script = "clear all\n".to_string();
    let mut files: Vec<(String, String)> = vec![(
        "m18_e_sub.do".to_string(),
        m18_record("else T in\nif 0`1' {\n}\n"),
    )];
    let mut names: Vec<String> = Vec::new();
    for (name, text, ran) in cases {
        let text = m18_record(&text);
        script += &format!(
            "global m18_r\nrun \"m18_e_{name}.do\"\nscalar m18_ed_{name} = (\"$m18_r\" == \"{ran}\")\n\
             program define m18_e_{name}\n{text}end\nglobal m18_r\nm18_e_{name}\n\
             scalar m18_ep_{name} = (\"$m18_r\" == \"{ran}\")\n"
        );
        names.extend([format!("m18_ed_{name}"), format!("m18_ep_{name}")]);
        files.push((format!("m18_e_{name}.do"), text));
    }
    let mut case = DiffCase::new("wave2d_m18_else_state", script);
    for (name, text) in files {
        case = case.with_input_file(name, text.into_bytes());
    }
    let case = case
        .tolerances(1e-9, 1e-9)
        .require_scalars(names.iter().map(|n| scalar_key::scalar(n)));
    run_wave2d(&case);
}

/// A clean `exit` is not caught by `capture` around a block; it ends the
/// program or do-file, or the outermost loop when that one runs straight from a do-file. There,
/// `else forvalues ... {` opens no block, so its lines run by themselves. Each case is a do-file
/// or program that records what ran.
#[test]
fn wave2d_m18_block_exits_live_parity() {
    // (name, text run as a do-file and as a program, record do-file | program)
    let exits: [(&str, &str, &str, &str); 14] = [
        ("cap", "capture {\nT 1\nexit\nT 2\n}\nT 3\n", "1", "1"),
        (
            "capif",
            "capture noisily if 1 {\nT 1\nexit 0\n}\nelse T E\nT 3\n",
            "1",
            "1",
        ),
        (
            "wh",
            "capture while 1 {\nT 1\nexit\n}\nelse T E\nT 3\n",
            "1 3",
            "1",
        ),
        (
            "ifwh",
            "if 1 capture while 1 {\nT 1\nexit\n}\nelse T E\nT 3\n",
            "1 3",
            "1",
        ),
        (
            "capifwh",
            "capture if 1 while 1 {\nT 1\nif 1 exit\n}\nT 3\n",
            "1 3",
            "1",
        ),
        (
            "elwh",
            "if 1 {\n}\nif 0 {\n}\nelse quietly capture {\nT 1\nexit\n}\nT 3\n",
            "1",
            "1",
        ),
        ("plain", "while 1 {\nT 1\nexit\n}\nT 3\n", "1 3", "1"),
        (
            "fv",
            "forvalues i = 1/3 {\nif `i' == 2 {\nexit\n}\nT `i'\n}\nT 3\n",
            "1 3",
            "1",
        ),
        (
            "nest",
            "foreach a in 1 2 {\ncapture forvalues i = 1/3 {\nT `a'`i'\nif `i' == 2 exit\n}\nT x\n}\nT 3\n",
            "11 12 3",
            "11 12",
        ),
        (
            "capnest",
            "capture {\nwhile 1 {\ncapture {\nT 1\nexit\n}\nT x\n}\nT 2\n}\nT 3\n",
            "1 2 3",
            "1",
        ),
        (
            "err",
            "local n 0\ncapture while `n' < 2 {\nlocal ++n\nT `n'\nexit 5\n}\nT 3\n",
            "1 2 3",
            "1 2 3",
        ),
        (
            "fverr",
            "capture {\nforvalues i = 1/3 {\nT `i'\nexit 5\n}\n}\nT `=_rc'\n",
            "1 5",
            "1 5",
        ),
        (
            "call",
            "local n 0\ncapture while `n' < 2 {\nlocal ++n\nm18_exit\nT `n'\n}\nT 3\n",
            "in 1 in 2 3",
            "in 1 in 2 3",
        ),
        (
            "rc",
            "capture error 7\ncapture while 1 {\nexit\n}\nT `=_rc'\n",
            "0",
            "",
        ),
    ];
    // Straight from a do-file: (name, text, record, return code of the do-file)
    let loose: [(&str, &str, &str, u32); 19] = [
        (
            "ce",
            "if 0 {\n}\ncapture else forvalues i = 1/2 {\nT b`i'\n}\nT 3\n",
            "b",
            199,
        ),
        (
            "ec",
            "if 1 {\n}\nelse capture noisily while 1 {\nT b\n}\nT 3\n",
            "b",
            199,
        ),
        (
            "e",
            "if 1 {\n}\nquietly else foreach i in 1 2 {\nT b\n}\nT 3\n",
            "",
            198,
        ),
        (
            "rc",
            "if 0 {\n}\ncapture else while 1 {\nT `=_rc'\nif 1 {\nT 2\n}\n}\n",
            "198 2",
            199,
        ),
        (
            "exit",
            "if 0 {\n}\nelse capture while 1 {\nT b\nexit\n}\nT 3\n",
            "b",
            0,
        ),
        (
            "err",
            "if 0 {\n}\nelse capture while 1 {\nT b\nerror 7\n}\nT 3\n",
            "b",
            7,
        ),
        (
            "inif",
            "if 1 {\nT 1\nif 0 {\n}\ncapture else foreach i in 1 2 {\nT b`i'\n}\nT 2\n}\nT 3\n",
            "1 b 2",
            199,
        ),
        (
            "incap",
            "capture {\nT 1\nif 0 {\n}\nelse foreach i in 1 2 {\nT b`i'\n}\nT `=_rc'\n}\nT 3\n",
            "1 198",
            199,
        ),
        (
            "skip",
            "if 0 {\nT 1\nif 0 {\n}\nelse capture foreach i in 1 2 {\nT b`i'\n}\nT 2\n}\nT 3\n",
            "2",
            199,
        ),
        (
            "inloop",
            "forvalues k = 1/2 {\nif `k' == 1 {\n}\nelse capture foreach i in 1 2 {\nT b`i'\n}\nT `k'\n}\nT 3\n",
            "1 b1 b2 2 3",
            0,
        ),
        (
            "closed",
            "if 0 {\n}\nif 1 {\ncapture else foreach i in 1 2 {\nT b`i'\n}\nT 3\n",
            "b 3",
            0,
        ),
        (
            "macblock",
            "local q quietly\nif 1 `q' {\nif 0 {\n}\ncapture else foreach i in 1 2 {\nT b`i'\n}\nT 2\n}\nT 3\n",
            "b 2",
            199,
        ),
        (
            "macword",
            "local lp foreach\nif 0 {\n}\ncapture else `lp' i in 1 2 {\nT b`i'\n}\nT 3\n",
            "b",
            199,
        ),
        (
            "macskip",
            "local q quietly\nif 0 {\nif 1 {\n}\nelse `q' {\nT b\n}\nT 2\n}\nT 3\n",
            "2",
            199,
        ),
        ("mac1", "local e else\nif 1 `e' {\nT b\n}\nT 3\n", "", 198),
        (
            "mac2",
            "local e else\nif 0 `e' forvalues i = 1/2 {\nT b\n}\nT 3\n",
            "",
            198,
        ),
        (
            "mac3",
            "local e else\nif 1 quietly `e' {\nT b\n}\nT 3\n",
            "3",
            0,
        ),
        (
            "mac4",
            "local wh while\nlocal q quietly\nlocal w 2\nif 1 quietly `wh' `w' > 1 {\nT b\ncontinue, break\n}\nif 1 capture `q' {\nT c\n}\nT 3\n",
            "b c 3",
            0,
        ),
        (
            "mac5",
            "local e else\nif 1 quietly `e' forvalues i = 1/2 {\nT b\n}\nT 3\n",
            "",
            198,
        ),
    ];
    let mut script = "clear all\nprogram define m18_exit\nglobal m18_r $m18_r in\nexit\nglobal m18_r $m18_r no\nend\n".to_string();
    let mut files: Vec<(String, String)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for (name, text, by_do, by_program) in exits {
        let text = m18_record(text);
        script += &format!(
            "global m18_r\nrun \"m18_x_{name}.do\"\nscalar m18_xd_{name} = (\"$m18_r\" == \"{by_do}\")\n\
             program define m18_p_{name}\n{text}end\nglobal m18_r\nm18_p_{name}\n\
             scalar m18_xp_{name} = (\"$m18_r\" == \"{by_program}\")\n"
        );
        names.extend([format!("m18_xd_{name}"), format!("m18_xp_{name}")]);
        files.push((format!("m18_x_{name}.do"), text));
    }
    for (name, text, ran, rc) in loose {
        script += &format!(
            "global m18_r\ncapture run \"m18_l_{name}.do\"\n\
             scalar m18_l_{name} = (_rc == {rc}) + 10 * (\"$m18_r\" == \"{ran}\")\n"
        );
        names.push(format!("m18_l_{name}"));
        files.push((format!("m18_l_{name}.do"), m18_record(text)));
    }
    let mut case = DiffCase::new("wave2d_m18_block_exits", script);
    for (name, text) in files {
        case = case.with_input_file(name, text.into_bytes());
    }
    let case = case
        .tolerances(1e-9, 1e-9)
        .require_scalars(names.iter().map(|n| scalar_key::scalar(n)));
    run_wave2d(&case);
}

/// `ivreg2, partial()` with near-collinear trends. Stata drops a column
/// only when the columns before it leave under `1e-9` of its centred (raw with `nocons`) sum of
/// squares unexplained, and partials `year year2` out without an error.
#[test]
fn wave2d_m18_ivreg2_partial_collinearity_live_parity() {
    let script = r#"
clear all
set seed 1851
quietly set obs 300
gen int id = ceil(_n / 20)
bysort id: gen int year = 1980 + _n
gen double year2 = year^2
gen double year3 = year^3
gen double z = rnormal()
gen double z2 = rnormal()
gen double h = rnormal()
gen double nearh = h + 2e-5 * rnormal()
gen double nearz = z + 1e-5 * rnormal()
gen double w = 1 + 3 * runiform()
gen double u = rnormal()
gen double x = z + .5 * z2 + u + .1 * h
gen double y = x + h + .05 * (year - 1980) + u + rnormal()

program define m18_iv
    args nm collin partial partial1
    scalar `nm'_m = ("`e(collin)'" == "`collin'") + 10 * ("`e(partial)'" == "`partial'") + 100 * ("`e(partial1)'" == "`partial1'")
    scalar `nm'_ct = e(partial_ct)
    scalar `nm'_kz = e(rankzz)
    scalar `nm'_kx = e(rankxx)
    scalar `nm'_b = _b[x]
    scalar `nm'_se = _se[x]
    scalar `nm'_rss = e(rss)
    scalar `nm'_F = e(F)
    scalar `nm'_j = e(j)
    scalar `nm'_wid = e(widstat)
    scalar `nm'_k = colsof(e(b))
end

* 1. A quadratic trend stays whole; the cube goes.
quietly ivreg2 y h year year2 (x = z z2), partial(year year2)
m18_iv m18_a "" "year year2" "year year2"
quietly ivreg2 y h year year2 year3 (x = z z2) [aw=w], partial(year year2 year3) robust
m18_iv m18_b "year3" "year year2 year3" "year year2"
quietly ivreg2 y h year year2 year3 (x = z z2), partial(year*) cluster(id) nocons
m18_iv m18_c "year3" "year year2 year3" "year year2"

* 2. The model's order decides which column goes; partial() keeps its own order and repeats.
quietly ivreg2 y year3 year2 h year (x = z z2), partial(year year2 year3 h year) small
m18_iv m18_d "year" "year year2 year3 h year" "year2 year3 h"

* 3. Panel trends, and a trend that a full set of year dummies absorbs.
quietly ivreg2 y h i.id i.id#c.year (x = z z2), partial(i.id i.id#c.year) cluster(id)
scalar m18_e_ct = e(partial_ct)
scalar m18_e_b = _b[x]
scalar m18_e_se = _se[x]
scalar m18_e_n = `: word count `e(partial)''
scalar m18_e_n1 = `: word count `e(partial1)''
scalar m18_e_nc = `: word count `e(collin)''
quietly ivreg2 y h year i.year (x = z z2), partial(year i.year)
scalar m18_f_ct = e(partial_ct)
scalar m18_f_b = _b[x]
scalar m18_f_se = _se[x]
scalar m18_f_co = ("`e(collin)'" == "2000.year")
scalar m18_f_n = strpos("`e(partial)'", " 2000.year") > 0
scalar m18_f_n1 = `: word count `e(partial1)''

* 4. The same share decides for other exogenous columns, instruments and endogenous columns.
quietly ivreg2 y h nearh (x = z z2), partial(h nearh)
m18_iv m18_g "nearh" "h nearh" "h"
quietly ivreg2 y h (x = nearh z z2)
m18_iv m18_h "nearh" "" ""
quietly ivreg2 y h (x nearz = z z2 year)
m18_iv m18_i "z" "" ""
scalar m18_i_ec = ("`e(ecollin)'" == "nearz")

* 5. Two endogenous regressors that are nearly the same: the later one is dropped, not used as an
*    instrument, whatever its place in the list and even with a single instrument.
gen double z3 = rnormal()
gen double nearx = x + 1e-5 * rnormal()
quietly ivreg2 y h (x nearx = z z2 z3), robust
m18_iv m18_l "nearx" "" ""
scalar m18_l_ec = ("`e(ecollin)'`e(inexog1)'" == "h")
quietly ivreg2 y h year year2 year3 (nearx x = z), partial(year year2 year3)
scalar m18_m_co = ("`e(collin)'" == "x year3") + 10 * ("`e(ecollin)'" == "") + 100 * ("`e(partial1)'" == "year year2")
scalar m18_m_b = _b[nearx]
scalar m18_m_se = _se[nearx]
scalar m18_m_kz = e(rankzz)
quietly ivreg2 y h (x nearx = z z2 z3), nocons cluster(id)
m18_iv m18_n "nearx" "" ""

* 6. An endogenous regressor is not matched with an instrument that is itself dropped, and one
*    that only matches together with an earlier endogenous regressor displaces that one.
quietly regress year3 year year2
quietly predict double r3, residuals
gen double x3 = z + 1e6 * r3
quietly ivreg2 y year year2 year3 (x3 = z z2), partial(year year2 year3)
scalar m18_o_co = ("`e(collin)'" == "year3") + 10 * ("`e(ecollin)'" == "")
scalar m18_o_b = _b[x3]
scalar m18_o_se = _se[x3]
gen double jointx = h - x + 1e-5 * rnormal()
quietly ivreg2 y h (x jointx = z z2)
scalar m18_q_co = ("`e(collin)'" == "x") + 10 * ("`e(ecollin)'" == "jointx") + 100 * ("`e(inexog1)'" == "jointx h")

* 7. A column that barely varies around a large mean is judged by its variation, not its size,
*    down to a sum of squares of 1e-19.
gen double flat = 1e6 + (nearz - z)
quietly ivreg2 y h flat (x = z z2), partial(flat)
m18_iv m18_v "" "flat" "flat"
gen double flatz = 1e9 + 1e-3 * z2
quietly ivreg2 y h (x = z flatz) [aw=w], partial(h) robust
m18_iv m18_w "" "h" "h"
capture ivreg2 y h (x year = z flatz)
scalar m18_w_rc = _rc
gen double konst = (.1 + u) - u
quietly ivreg2 y h konst (x = z z2), partial(konst)
m18_iv m18_x "konst" "konst" ""
quietly summarize h
gen double unit = (h - r(mean)) / sqrt((r(N) - 1) * r(Var))
gen double above = sqrt(1.05e-19) * unit
gen double below = sqrt(.95e-19) * unit
quietly ivreg2 y above (x = z z2), partial(above)
scalar m18_y_above = e(partial_ct)
quietly ivreg2 y below (x = z z2), partial(below)
scalar m18_y_below = e(partial_ct)
quietly ivreg2 y below (x = z z2) [aw=1000*w], partial(below)
scalar m18_y_aw = e(partial_ct)

* 8. orthog() cannot name an instrument that was dropped, and that error comes before r(481).
capture ivreg2 y h (x u = z nearz), orthog(x)
scalar m18_z_1 = _rc
capture ivreg2 y h (x u = z nearz), orthog(nearz)
scalar m18_z_2 = _rc
capture ivreg2 y h (x u = z nearz), orthog(z)
scalar m18_z_3 = _rc
capture ivreg2 y h (x u = z nearz)
scalar m18_z_4 = _rc
capture ivreg2 y h (x = nearz z z2), orthog(z)
scalar m18_z_5 = _rc
capture ivreg2 y h nearh (x = z z2), orthog(nearh) partial(h)
scalar m18_z_6 = _rc
quietly ivreg2 y h (x = nearz z z2), orthog(nearz)
scalar m18_z_c = e(cstat)
scalar m18_z_j = e(j)
*    An endogenous regressor that joined the instruments can be named, the one it displaced not.
capture ivreg2 y h (x u nearz = z z2), orthog(z)
scalar m18_z_7 = _rc
capture ivreg2 y h (x u nearz = z z2), orthog(nearz)
scalar m18_z_8 = _rc
capture ivreg2 y h (x u nearh = z), orthog(h) partial(h)
scalar m18_z_9 = _rc
capture ivreg2 y h (x u nearh = z), orthog(nearh) robust
scalar m18_z_10 = _rc
capture ivreg2 y i.id (x u = z), orthog(id)
scalar m18_z_11 = _rc
quietly ivreg2 y h (x nearz = z z2 z3), orthog(nearz)
scalar m18_z_12 = e(cstat)

* 10. partial() costs the other coefficients no digits, however close its columns are to each
*     other, to the constant or to a regressor that stays.
gen double big1 = 5e12 + 1e11 * z3
gen double big2 = 5e12 - 1e11 * z3 + 5e6 * h
quietly ivreg2 y big1 big2 (x = z z2), partial(big1 big2)
m18_iv m18_aa "" "big1 big2" "big1 big2"
scalar m18_aa_r2 = e(r2)
quietly ivreg2 y big1 big2 (x = z z2) [aw=w], partial(big1) robust
m18_iv m18_ab "" "big1" "big1"
scalar m18_ab_r2 = e(r2)
scalar m18_ab_big = _b[big2]
gen double sum1 = z3 + 1e-4 * (z2 + u + rnormal())
quietly ivreg2 y z3 (x sum1 = z z2 h), partial(z3) nocons
m18_iv m18_ac "" "z3" "z3"
scalar m18_ac_sum = _b[sum1]

* 11. partial() may name an endogenous regressor that turns out to be exogenous (e(ecollin)); one
*     that stays endogenous is r(198).
gen double copyz = z
quietly ivreg2 y h (x copyz = z z2 z3), partial(copyz)
m18_iv m18_ad "" "copyz" "copyz"
scalar m18_ad_ec = ("`e(ecollin)'" == "copyz") + 10 * ("`e(inexog1)'" == "h")
quietly ivreg2 y h (x copyz = z z2 z3), partial(h copyz) gmm2s robust
m18_iv m18_ae "" "h copyz" "h copyz"
capture ivreg2 y h (x copyz = z z2 z3), partial(x)
scalar m18_z_13 = _rc

* 12. The r(2001) guard counts the instruments that are left.
clear
set seed 777
quietly set obs 8
forvalues k = 1/6 {
    gen double z`k' = rnormal()
}
gen double h = rnormal()
gen double nearh = h + 1e-6 * z5
gen double ze = rnormal()
gen double x = z1 + rnormal()
gen double y = x + h + rnormal()
capture ivreg2 y h nearh (x = z1 z2 z3 z4 ze)
scalar m18_r_rc = _rc
m18_iv m18_r "nearh" "" ""
capture ivreg2 y h nearh z4 (x = z1 z2 z3 ze z6), nocons partial(nearh)
scalar m18_s_rc = _rc
scalar m18_s_b = _b[x]
capture ivreg2 y h (x = z1 z2 z3 z4 ze z6)
scalar m18_u_rc = _rc
"#;
    let mut names: Vec<String> = Vec::new();
    for c in [
        "a", "b", "c", "d", "g", "h", "i", "l", "n", "r", "v", "w", "x", "aa", "ab", "ac", "ad",
        "ae",
    ] {
        for s in [
            "m", "ct", "kz", "kx", "b", "se", "rss", "F", "j", "wid", "k",
        ] {
            // Stata's own weighted sums round in the sixth digit on case w's column.
            let rounds = c == "w" && matches!(s, "F" | "j" | "wid");
            if !rounds && (s != "ct" || !matches!(c, "h" | "i" | "l" | "n" | "r")) {
                names.push(format!("m18_{c}_{s}"));
            }
        }
    }
    for s in [
        "e_ct", "e_b", "e_se", "e_n", "e_n1", "e_nc", "f_ct", "f_b", "f_se", "f_co", "f_n", "f_n1",
        "i_ec", "l_ec", "m_co", "m_b", "m_se", "m_kz", "o_co", "o_b", "o_se", "q_co", "r_rc",
        "s_rc", "s_b", "u_rc", "w_rc", "y_above", "y_below", "y_aw", "z_1", "z_2", "z_3", "z_4",
        "z_5", "z_6", "z_c", "z_j", "z_7", "z_8", "z_9", "z_10", "z_11", "z_12", "z_13", "aa_r2",
        "ab_r2", "ab_big", "ac_sum", "ad_ec",
    ] {
        names.push(format!("m18_{s}"));
    }
    let case = DiffCase::new("wave2d_m18_ivreg2_partial", script)
        .with_reference_ssc_packages(["ivreg2", "ranktest"])
        .tolerances(1e-5, 1e-6)
        .require_scalars(names.iter().map(|n| scalar_key::scalar(n)));
    run_wave2d(&case);
}

/// A user's own `ivreghdfe.ado` still runs under `--prefer-ado`, and
/// native `ivreghdfe` matches Stata in the forms the Dev paper uses.
#[test]
fn wave2d_m18_ivreghdfe_dispatch_live_parity() {
    let script = r#"
clear all
set seed 1852
quietly set obs 240
gen int id = ceil(_n / 20)
bysort id: gen int year = 1980 + _n
gen double z = rnormal()
gen double z2 = rnormal()
gen double h = rnormal()
gen double u = rnormal()
gen double x = z + .5 * z2 + u + .1 * h
gen double y = x + h + .05 * (year - 1980) + u + rnormal()

quietly ivreghdfe y h (x = z z2), absorb(id year) cluster(id)
scalar m18_iv_b = _b[x]
scalar m18_iv_se = _se[x]
scalar m18_iv_wid = e(widstat)
scalar m18_iv_n = e(N)
scalar m18_iv_cmd = ("`e(cmd)'" == "ivreghdfe")

capture program drop ivreghdfe
quietly adopath ++ "own_ado"
capture set rustata_prefer_ado on
ivreghdfe y h (x = z z2), absorb(id year) cluster(id)
scalar m18_own = r(own)
scalar m18_own_b = (_b[x] == m18_iv_b)
"#;
    let case = DiffCase::new("wave2d_m18_ivreghdfe_dispatch", script)
        .with_input_file(
            "own_ado/ivreghdfe.ado",
            b"program define ivreghdfe, rclass\nreturn scalar own = 42\nend\n".to_vec(),
        )
        .with_pinned_source(
            "own_ado/ivreghdfe.ado",
            "d397bf1425a2ecf23c88b2eac2ec19dcc6aba817853722b4a5594096cc3a97e2",
            "synthetic marker program written for this test (no third-party code)",
        )
        .with_reference_ssc_packages(["ivreghdfe", "reghdfe", "ftools", "ivreg2", "ranktest"])
        .tolerances(1e-6, 1e-6)
        .require_scalars(
            [
                "m18_iv_b",
                "m18_iv_se",
                "m18_iv_wid",
                "m18_iv_n",
                "m18_iv_cmd",
                "m18_own",
                "m18_own_b",
            ]
            .map(scalar_key::scalar),
        );
    run_wave2d(&case);
}

/// M18 (Rustata only): with an `ivreghdfe.ado` first on the adopath, `Auto`
/// runs the native command and says so once; `--prefer-ado` and an in-memory program still win.
#[test]
fn wave2d_m18_ivreghdfe_auto_runs_native() {
    use rustata_kernel::StataSession;

    let work = tempfile::tempdir().expect("work tempdir");
    let ado = work.path().join("ado");
    std::fs::create_dir_all(&ado).expect("ado dir");
    std::fs::write(
        ado.join("ivreghdfe.ado"),
        "program define ivreghdfe, rclass\n    return scalar own = 42\nend\n",
    )
    .expect("write ado");
    let setup = r#"
clear all
set seed 1853
set obs 120
gen int id = ceil(_n / 12)
gen double z = rnormal()
gen double x = z + rnormal()
gen double y = x + rnormal()
adopath ++ "ado"
"#;
    let call = "ivreghdfe y (x = z), absorb(id)\n";
    let own = |s: &StataSession| s.r_returns().get_scalar("own").is_some();

    let mut s = StataSession::new(work.path());
    s.run_script(setup).expect("setup");
    s.clear_output();
    s.run_script(&call.repeat(2)).expect("native ivreghdfe");
    assert!(!own(&s), "Auto must not run the .ado");
    assert!(s.e_returns().get_scalar("widstat").is_some());
    let out = s.take_output();
    let notes = out
        .lines()
        .filter(|l| l.contains("shadowing local ado") && l.contains("ivreghdfe.ado"))
        .count();
    assert_eq!(notes, 1, "one shadowing note expected; got:\n{out}");

    s.run_script("set rustata_prefer_ado on").expect("set");
    s.run_script(call).expect("own ivreghdfe.ado");
    assert!(own(&s), "--prefer-ado must run the .ado");

    let mut s = StataSession::new(work.path());
    s.run_script(setup).expect("setup");
    s.run_script("program define ivreghdfe, rclass\nreturn scalar own = 7\nend")
        .expect("define");
    s.run_script(call).expect("in-memory ivreghdfe");
    assert!(own(&s), "an in-memory program must run");
}

/// The lists of `foreach ... of varlist` (blanks around the dash of a range,
/// `~`, what is no range) and `foreach ... of newlist` (ranges, storage types, `:label`).
#[test]
fn wave2d_m19_foreach_lists_live_parity() {
    // (list, elements, return code)
    let lists: [(&str, &str, i32); 77] = [
        ("varlist a1 - a3", "a1 a2 a3", 0),
        ("varlist a1 -a2 b1- b2 zed", "a1 a2 b1 b2 zed", 0),
        ("varlist zed a1-a2 a1", "zed a1 a2 a1", 0),
        ("varlist (a1 - a2) b1", "a1 a2 b1", 0),
        ("varlist lo - lx", "longname2 lx", 0),
        ("varlist a1 - a1 b*", "a1 b1 b2", 0),
        ("varlist l~2 z~d", "longname2 zed", 0),
        ("varlist a3 - a1", "", 111),
        ("varlist a2-a1", "", 111),
        ("varlist b1 a2-a1", "", 111),
        ("varlist a1 - nosuch", "", 111),
        ("varlist nosuch a1 -", "", 111),
        ("varlist a - b1", "", 111),
        ("varlist a~", "", 111),
        ("varlist a1 - _all", "", 111),
        ("varlist a1 - a2 - a3", "", 198),
        ("varlist a1-a2-a3", "", 198),
        ("varlist a1 -", "", 198),
        ("varlist - a1", "", 198),
        ("varlist a1 -- a3", "", 198),
        ("varlist a* - b1", "", 198),
        ("varlist _all - b1", "", 198),
        ("varlist a1-1", "", 198),
        ("varlist a1 (- a3)", "", 198),
        ("varlist a1, a2", "", 101),
        ("varlist a1 if a1", "", 101),
        ("varlist i.a1", "", 101),
        ("varlist a1#a2", "", 101),
        ("varlist if", "", 100),
        ("varlist", "", 100),
        ("newlist n1-n3 m", "n1 n2 n3 m", 0),
        ("newlist x08 - x11", "x08 x9 x10 x11", 0),
        ("newlist x1_9-x1_10 a4-a5", "x1_9 x1_10 a4 a5", 0),
        ("newlist n1-n003", "n1 n2 n3", 0),
        (
            "newlist byte n1 str5 (n2 n3) n4:lab double n5-n6",
            "n1 n2 n3 n4 n5 n6",
            0,
        ),
        ("newlist double", "", 0),
        ("newlist str0 str2046x", "str0 str2046x", 0),
        ("newlist n3-n1", "", 198),
        ("newlist n1-n1", "", 198),
        ("newlist n1-m3", "", 198),
        ("newlist n1-n2-n3", "", 198),
        ("newlist n-n3", "", 198),
        ("newlist n1 -", "", 198),
        ("newlist (n1)", "", 198),
        ("newlist :lab n1", "", 198),
        ("newlist n1 n1", "", 110),
        ("newlist n1-n3 n3-n5", "", 110),
        ("newlist a2-a9", "", 110),
        ("newlist n1-n4992", "", 900),
        ("newlist _all", "", 101),
        ("newlist n1, n2", "", 101),
        ("newlist", "", 100),
        ("varlist nosuch~ - a1", "", 111),
        ("varlist i.nosuch", "", 111),
        ("varlist I.a1", "", 101),
        ("varlist l?~2", "", 198),
        ("varlist () ,", "", 101),
        ("varlist with", "", 100),
        ("varlist a1 byte", "", 101),
        ("varlist a1 - L.a2", "", 198),
        ("newlist n1-n4991 extra1", "", 900),
        ("newlist x2 1bad", "", 110),
        ("newlist n1-n3000 n1-n3000", "", 110),
        ("newlist x2-", "", 110),
        (
            "newlist a12345678901234567890123456789_9-a12345678901234567890123456789_10",
            "",
            198,
        ),
        ("newlist str0-str3", "", 198),
        ("newlist byte(n1:)", "", 198),
        ("newlist n1:lab:lab2", "", 198),
        ("newlist n0 int:lab", "", 198),
        ("newlist byte (n1):lab", "", 198),
        ("newlist n1:lab-n3:lab2 n4", "n1 n2 n3 n4", 0),
        ("newlist byte(n1 n2:lab)", "n1 n2", 0),
        ("newlist str5 n1:lab", "", 181),
        ("newlist byte(int n1)", "", 101),
        ("newlist byte(n1, n2)", "", 198),
        ("newlist byte ,", "", 101),
        ("newlist with", "", 100),
    ];
    let mut script = "clear all\nset obs 1\nforeach v in a1 a2 a3 b1 b2 zed longname2 lx x2 {\n\
                      generate `v' = 1\n}\n"
        .to_string();
    let mut names = Vec::new();
    for (i, (list, elements, rc)) in lists.iter().enumerate() {
        script += &format!(
            "global m19_r\nprogram define m19_l{i}\nforeach v of {list} {{\n\
             global m19_r $m19_r `v'\n}}\nend\ncapture m19_l{i}\nscalar m19_rc_{i} = _rc\n\
             scalar m19_ok_{i} = (_rc == {rc} & \"$m19_r\" == \"{elements}\")\n"
        );
        names.extend([format!("m19_rc_{i}"), format!("m19_ok_{i}")]);
    }
    // The longest range that fits, straight from a do-file, and variables made as the loop goes.
    script += "local k 0\nforeach v of newlist n1-n4991 {\nlocal ++k\n}\nscalar m19_fits = `k'\n\
               local r a1 - a3\nlocal k 0\nforeach v of varlist `r' b1 {\nlocal ++k\ncapture drop a2\n}\n\
               scalar m19_macro = `k'\nforeach v of newlist q1 - q3 {\ngenerate `v' = 1\n}\n\
               scalar m19_k = c(k)\n";
    names.extend(["m19_fits", "m19_macro", "m19_k"].map(String::from));
    run_wave2d(
        &DiffCase::new("wave2d_m19_foreach_lists", script)
            .tolerances(1e-9, 1e-9)
            .require_scalars(names.iter().map(|n| scalar_key::scalar(n))),
    );
}

/// Every pass of a `foreach` or `forvalues` and every program call starts
/// with the else state from outside and gives it back; a clean `exit` behind a one-line `capture`
/// still ends the program or do-file (or the outermost loop of a do-file).
#[test]
fn wave2d_m19_else_passes_and_captured_exit_live_parity() {
    // (name, text run as a do-file and as a program, record do-file | program)
    let cases: [(&str, &str, &str, &str); 28] = [
        (
            "pass1",
            "if 1 {\n}\nforvalues i = 1/3 {\nelse T e\nif 0 {\n}\n}\nelse T O\nT 3\n",
            "3",
            "3",
        ),
        (
            "pass0",
            "if 0 {\n}\nforeach i in 1 2 3 {\nelse T e\nif 1 {\n}\n}\nelse T O\nT 3\n",
            "e e e O 3",
            "e e e O 3",
        ),
        (
            "cont",
            "if 0 {\n}\nforvalues i = 1/2 {\nelse if 1 {\nT f\ncontinue\n}\nT no\n}\nelse T O\n",
            "f f O",
            "f f O",
        ),
        (
            "wh",
            "if 1 {\n}\nforvalues i = 1/2 {\nelse T e\nlocal w 1\nwhile `w' {\nlocal --w\n}\n}\nT 3\n",
            "3",
            "3",
        ),
        (
            "nest",
            "if 0 {\n}\nforvalues i = 1/2 {\nforeach j in 1 2 {\nelse T e\nif 1 {\n}\n}\nelse T f\n}\n",
            "e e f e e f",
            "e e f e e f",
        ),
        (
            "call1",
            "if 1 {\n}\nm19_if 0\nelse T a\ncapture m19_if 0 error 7\nelse T b\nT `=_rc'\n",
            "7",
            "7",
        ),
        (
            "call0",
            "if 0 {\n}\nm19_if 1\nelse T a\nquietly m19_if 1 exit\nelse {\nT b\n}\nT 3\n",
            "a b 3",
            "a b 3",
        ),
        (
            "callin",
            "if 0 {\n}\nm19_else\nif 1 {\n}\nm19_else\nT 3\n",
            "in 3",
            "in 3",
        ),
        ("cx", "T 1\ncapture exit\nT 2\n", "1", "1"),
        (
            "cxn",
            "T 1\nquietly capture noisily exit 0, clear\nT 2\n",
            "1",
            "1",
        ),
        ("cxif", "T 1\ncapture if 1 exit\nT 2\n", "1", "1"),
        ("ifcx", "T 1\nif 1 capture exit\nT 2\n", "1", "1"),
        ("elcx", "if 0 {\n}\nelse capture exit\nT 2\n", "", ""),
        ("cxmac", "local e exit\ncapture `e'\nT 2\n", "", ""),
        ("cx5", "T 1\ncapture exit 5\nT `=_rc'\n", "1 5", "1 5"),
        (
            "cxbad",
            "T 1\ncapture exit, nosuch\nT `=_rc'\n",
            "1 198",
            "1 198",
        ),
        (
            "cxprog",
            "capture error 7\ncapture m19_cx\nT `=_rc'\n",
            "cx 0",
            "cx 0",
        ),
        (
            "loop",
            "capture error 7\nforvalues i = 1/2 {\nT `i'\ncapture exit\nT no\n}\nT `=_rc'\n",
            "1 0",
            "1",
        ),
        (
            "loop2",
            "foreach i in 1 2 {\nforvalues j = 1/2 {\nT `i'`j'\nif 1 capture exit\n}\nT no\n}\nT 3\n",
            "11 3",
            "11",
        ),
        (
            "xi",
            "if 0 {\n}\nxi: if 1 capture exit\nelse T a\nT 3\n",
            "a 3",
            "a 3",
        ),
        (
            "eststo",
            "if 0 {\n}\neststo: if 1 exit\nelse T a\nT 3\n",
            "a 3",
            "a 3",
        ),
        (
            "rcof",
            "if 0 {\n}\nrcof \"if 1 error 7\" == 7\nelse T a\nT 3\n",
            "a 3",
            "a 3",
        ),
        (
            "rank",
            "if 0 {\n}\nranktest\nelse T a\nT 3\n",
            "in a 3",
            "in a 3",
        ),
        ("exi", "T 1\ncapture exi\nT 2\n", "1", "1"),
        ("e5", "T 1\ncapture e 5\nT `=_rc'\n", "1 5", "1 5"),
        (
            "exif",
            "capture exit if 1\nT `=_rc'\ncapture exit 0 if 1\nT `=_rc'\n",
            "111 101",
            "111 101",
        ),
        ("rcofrc", "rcof \"error 7\" == 7\nT `=_rc'\n", "7", "7"),
        (
            "byexit",
            "capture drop h\ngenerate h = 1\ncapture bysort h: eststo: exit\nT `=_rc'\n\
             capture bysort h: eststo: quietly capture exit, clear\nT `=_rc'\n",
            "111 301",
            "111 301",
        ),
    ];
    let mut script = format!(
        "clear all\nprogram define m19_if\nif `1' {{\n}}\nmacro shift\n`*'\nend\n\
         program define m19_else\n{}end\nprogram define ranktest\n{}end\n\
         program define m19_cx\n{}end\nset obs 1\n",
        m18_record("else T in\n"),
        m18_record("else T in\nif 1 {\n}\n"),
        m18_record("T cx\ncapture exit\nT no\n"),
    );
    let mut files: Vec<(String, String)> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for (name, text, in_do_file, in_program) in cases {
        let text = m18_record(text);
        script += &format!(
            "global m18_r\nrun \"m19_e_{name}.do\"\nscalar m19_ed_{name} = (\"$m18_r\" == \"{in_do_file}\")\n\
             program define m19_e_{name}\n{text}end\nglobal m18_r\nm19_e_{name}\n\
             scalar m19_ep_{name} = (\"$m18_r\" == \"{in_program}\")\n"
        );
        names.extend([format!("m19_ed_{name}"), format!("m19_ep_{name}")]);
        files.push((format!("m19_e_{name}.do"), text));
    }
    let mut case = DiffCase::new("wave2d_m19_else_passes_and_exit", script)
        .with_reference_ssc_packages(["estout"]);
    for (name, text) in files {
        case = case.with_input_file(name, text.into_bytes());
    }
    let case = case
        .tolerances(1e-9, 1e-9)
        .require_scalars(names.iter().map(|n| scalar_key::scalar(n)));
    run_wave2d(&case);
}

/// Under `by`, the built-in commands evaluate `r()` once, before the first
/// group, while `ci` (a program) reads what the group before it left.
#[test]
fn wave2d_m19_by_return_values_live_parity() {
    // (command, r() results to compare)
    let commands: [(&str, &[&str]); 14] = [
        ("count if x < r(N) - 40", &["N"]),
        ("cou if r(N) == 120 & x > r(mean) + r(sd)", &["N"]),
        ("count if x < r(N) - 40 & g == 1", &["N"]),
        ("count if x[_n-1] < r(mean)", &["N"]),
        ("summarize x if x > r(mean)", &["N", "mean", "sd", "max"]),
        ("su x y if x < r(N) - 40, detail", &["N", "p50", "sum"]),
        (
            "summarize x [aw=w] if x < r(max) - 30, meanonly",
            &["N", "sum_w", "mean"],
        ),
        ("tabulate c3 if x < r(N) - 40", &["N", "r"]),
        (
            "tab c3 b [fw=w] if x < r(N) - 40, chi2",
            &["N", "r", "c", "chi2"],
        ),
        ("correlate x y if x < r(N) - 40", &["N", "rho"]),
        ("oneway y b if x < r(N) - 40", &["N", "F", "df_r"]),
        ("ci means x if x < r(N) - 40", &["N"]),
        ("count if x < 50", &["N"]),
        ("count if x < `=r(N) - 40'", &["N"]),
    ];
    let mut script = "clear all\nset obs 120\ngenerate g = 1 + (_n > 25) + (_n > 60)\n\
                      generate x = mod(_n * 37, 120)\ngenerate y = mod(_n * 53 + int(_n / 7), 41)\n\
                      generate b = mod(_n * 11, 7) > 3\ngenerate c3 = mod(_n * 5, 3)\n\
                      generate w = 1 + mod(_n, 3)\ngenerate str1 s = \"a\"\ngenerate h = mod(_n, 2)\nsort g, stable\n"
        .to_string();
    let mut names: Vec<String> = Vec::new();
    for (i, (command, results)) in commands.iter().enumerate() {
        for (k, by) in ["by g", "by g, rc0", "bysort h (x)"].iter().enumerate() {
            script += &format!("quietly summarize x\n{by}: {command}\n");
            for result in *results {
                let name = format!("m19_b{i}_{k}_{result}");
                script += &format!("scalar {name} = r({result})\n");
                names.push(name);
            }
            script += "sort g x\n";
        }
    }
    // An error in the first group leaves `r()` alone; two in a row each see the `r()` before them.
    script += "quietly summarize x\ncapture by g: count if x < s + r(N)\nscalar m19_b_err = _rc\n\
               scalar m19_b_errN = r(N)\nby g: count if x < r(N) - 40\n\
               by g: count if x < r(N) + 5\nscalar m19_b_two = r(N)\n";
    names.extend(["m19_b_err", "m19_b_errN", "m19_b_two"].map(String::from));
    // What a group that fails, or a dataset without groups, leaves in `r()`.
    script += "forvalues k = 2/3 {\ngenerate w`k' = cond(g == `k' & mod(_n, 9) == 2, -1, 1)\n}\n";
    script += "program define m19_set, rclass\nreturn scalar N = 77\nreturn scalar mean = 9\nend\n\
               program define m19_rec, byable(recall)\nif _byindex() == 2 {\ncapture error 5\nerror 9\n}\nend\n";
    let failing = [
        "capture by g: summarize x [fw=w2] if x < r(N) + 5",
        "by g, rc0: summarize x [fw=w3] if x < r(N) + 5",
        "capture by g: summarize x [fw=w2] if s != \"r(N)\"",
        "by g, rc0: oneway y b if x < r(N) + 5 & g != 3",
        "by g: correlate x y if x < r(N) + 5 & g == 1",
        "count if 0\nby g: correlate x y if r(N) == 0 & g <= 2",
        "count if 0\nby g, rc0: correlate x b if s != \"r(N)\" & (g == 1 | _n == 1)",
        "capture by g: tabulate c3 if x < r(N) + 5, nosuch",
        "capture error 7\nby g, rc0: m19_rec",
        "drop if 1\nm19_set\nby g: count if x < r(N)",
        "m19_set\nbysort g, rc0: correlate x y",
        "m19_set\ncapture by nosuch: count",
    ];
    for (i, command) in failing.iter().enumerate() {
        script += &format!(
            "quietly summarize y\ncapture error 0\n{command}\nscalar m19_f{i}_rc = _rc\n\
             scalar m19_f{i}_N = r(N)\nscalar m19_f{i}_mean = r(mean)\n"
        );
        names.extend(["rc", "N", "mean"].map(|r| format!("m19_f{i}_{r}")));
        if command.contains("correlate") && !command.starts_with("m19_set") {
            script += &format!("matrix m19_C = r(C)\nscalar m19_f{i}_C = m19_C[1, 2]\n");
            names.push(format!("m19_f{i}_C"));
        }
    }
    run_wave2d(
        &DiffCase::new("wave2d_m19_by_return_values", script)
            .tolerances(1e-9, 1e-9)
            .require_scalars(names.iter().map(|n| scalar_key::scalar(n))),
    );
}

/// `cases` as do-files run under `capture`: each starts with `== name rc marks` (its return code and
/// the [`m18_record`] marks it leaves). `setup` runs before each of them.
fn m20_do_files(case: &str, setup: &str, cases: &str) -> DiffCase {
    let mut script = String::new();
    let mut names: Vec<String> = Vec::new();
    let mut files: Vec<(String, String)> = Vec::new();
    for text in cases.split("== ").skip(1) {
        let (head, text) = text.split_once('\n').expect("text");
        let mut head = head.splitn(3, ' ');
        let mut field = || head.next().unwrap_or_default();
        let (name, rc, marks) = (field(), field(), field());
        script += &format!(
            "global m18_r\n{setup}capture run \"m20_{name}.do\"\nscalar m20_rc_{name} = _rc\n\
             scalar m20_ok_{name} = (_rc == {rc} & \"$m18_r\" == \"{marks}\")\n"
        );
        names.extend([format!("m20_rc_{name}"), format!("m20_ok_{name}")]);
        files.push((format!("m20_{name}.do"), m18_record(text)));
    }
    files
        .into_iter()
        .fold(DiffCase::new(case, script), |case, (name, text)| {
            case.with_input_file(name, text.into_bytes())
        })
        .tolerances(1e-9, 1e-9)
        .require_scalars(names.iter().map(|n| scalar_key::scalar(n)))
}

/// A do-file is read line by line. What a block holds runs before its `}` is
/// found, a header that fails under `capture` opens no block, and a loop runs like a program.
#[test]
fn wave2d_m20_blocks_line_by_line_live_parity() {
    let cases = r#"
== open 198 a
if 1 {
T a
== opencap 0 a
capture {
T a
== opencaperr 0 a
capture {
T a
error 9
== opencaprc 0 a 9
run m20_opencaperr.do
T `=_rc'
== openloop 612 a
T a
if 0 forvalues i = 1/2 {
T b
== head 199 a 111 b
if 1 {
capture if nosuch {
T a
T `=_rc'
}
T b
}
T c
== headcap 199 a b
capture {
capture noisily frame nosuch {
T a
}
T b
}
T c
== headif 199 a
if 1 capture if nosuch {
T a
}
== loop 0 a 111 b 199
capture foreach x of varlist nosuch {
T a
T `=_rc'
}
T b
T `=_rc'
== loopin 0 a 9 b
if 1 {
capture forvalues i = a/b {
T a
error 9
}
T `=_rc'
}
T b
== looprc 0 a 0 b 7 c 5
capture foreach x in 1 2 {
T a
error 7
}
T `=_rc'
capture if 1 foreach x in 1 2 {
T b
error 7
}
T `=_rc'
capture {
foreach x in 1 2 {
T c
exit 5
}
}
T `=_rc'
== loopskip 0 7
capture error 7
if 0 capture foreach x of varlist nosuch {
T a
}
T `=_rc'
== brace 199 a b 198
capture {
T a
} else {
T b
T `=_rc'
}
== braceskip 198
if 0 {
T a
} junk
T b
== skip 0 a 7 b
capture {
T a
error 7
version 14: quietly {
else else {
T x
}
}
forvalues i = 1/2 {
T x
}
T x
}
T `=_rc'
T b
== skipcmd 199 b
if 0 {
version 14 {
T a
}
T b
}
T c
== skipmacro 199 b
local q quietly
if 0 {
`q' {
T a
}
T b
}
T c
== prog 0 a 111 199
program m20_p
capture foreach x of varlist nosuch {
T a
T `=_rc'
}
T b
end
capture m20_p
T `=_rc'
== progloop 0 b b 2
program m20_p
local wh while
if 1 quietly `wh' m20_g < 2 {
scalar m20_g = m20_g + 1
T b
}
T `=m20_g'
end
scalar m20_g = 0
m20_p
== progin 0 a b 199
program m20_p
if 1 {
capture forvalues i = a/b {
T a
}
T b
}
T c
end
capture m20_p
T `=_rc'
"#;
    let setup = "capture program drop m20_p\n";
    run_wave2d(&m20_do_files("wave2d_m20_blocks", setup, cases));
}

/// `program define` is an ordinary command of a do-file, behind prefixes,
/// `if` and macros too. The lines after a header that fails under `capture` run.
#[test]
fn wave2d_m20_program_define_live_parity() {
    let cases = r#"
== cap 0 0 z
capture program define m20_z
T z
end
T `=_rc'
m20_z
== exists 199 new
program m20_z
T old
end
capture program define m20_z
T new
end
== existsin 0 new 199 old
program m20_z
T old
end
capture {
capture noisily program m20_z
T new
end
T x
}
T `=_rc'
m20_z
== quiet 0 z 3
quietly program define m20_z, rclass
T z
return scalar k = 3
end
m20_z
T `r(k)'
== if1 0 z
if 1 program define m20_z
T z
end
m20_z
== if0 199 z
if 0 program define m20_z
T z
end
== macro 0 z5
local nm m20_z
program define `nm'
T z`1'
end
m20_z 5
== prefix 0 z
local pd capture program define
`pd' m20_z
T z
end
m20_z
== semi 0 z d
#delimit ;
capture program define m20_z ;
global m18_r
  $m18_r z;
end;
m20_z;
#delimit cr
T d
== semiline 0 b 9 a c d
local nm m20_z
#delimit ;
program define `nm'; global m18_r $m18_r b; /* c
c; */ error 9; end; capture program define m20_q; global m18_r $m18_r a; #delimit cr
T c
end
capture m20_z
T `=_rc'
m20_q
T d
== noend 0
capture program define m20_z
T z
== name 199 z
capture program define 1z
T z
end
== stray 199 a
T a
end
== stored 0 198 198 a
program m20_q
capture program define 1z
T `=_rc'
capture program
T `=_rc'
end
m20_q
T a
== ifcap 0 a 198 198 198
if 1 capture program
T a
T `=_rc'
if 0 display 1
else capture program define
T `=_rc'
version 14: capture program define 1z
T `=_rc'
== ifend 0 a
T a
if 1 capture program define m20_z
T z
== verend 0 a
T a
version 14: capture program define m20_z
#delimit foo
T z
end
== ifbad 198 a
T a
if 1 program define m20_z, nosuch
T z
end
"#;
    let setup = "capture program drop m20_z\ncapture program drop m20_q\n";
    run_wave2d(&m20_do_files("wave2d_m20_program_define", setup, cases));
}

/// The transcript of a session with `program define` behind prefixes runs
/// again with the same result.
#[test]
fn wave2d_m20_program_define_transcript_replays() {
    let script = "capture program define m20_a, rclass\nreturn scalar z = 7\nend\nm20_a\n\
                  #delimit ;\nif 1 capture program define m20_b,\n rclass sortpreserve;\n\
                  return scalar z =\n r(z) + 1;\nend;\nm20_b;\n#delimit cr\n\
                  if 1 {\ncapture {\nprogram m20_c, rclass\nreturn scalar z = r(z) + 1\nend\n}\n}\nm20_c\n";
    let dir = tempfile::tempdir().expect("tempdir");
    let run = |script: &str| {
        let mut session = rustata_kernel::StataSession::new(dir.path());
        session.run_script(script).expect(script);
        let z = session.r_returns().get_scalar("z").cloned();
        assert_eq!(z, Some(rustata_kernel::session::StataScalar::Float(9.0)));
        session.to_persisted_transcript().cleaned_script_text()
    };
    let replay = run(script);
    assert_eq!(replay.matches("m20_a, rclass").count(), 1, "{replay}");
    run(&replay);
}

/// `e(_estimates_name)` after `ereturn`, `_rc` after `eststo clear`, `r()`
/// after `drop`/`keep`, `exit` with quoted text, and programs named like a command.
#[test]
fn wave2d_m20_results_and_program_names_live_parity() {
    let mut script = "clear all\nset obs 20\ngenerate g = 1 + (_n > 10)\ngenerate x = mod(_n * 7, 20)\n\
                      generate y = mod(_n * 3, 11)\nprogram define m20_e, eclass\n`0'\nend\nsort g, stable\n"
        .to_string();
    let mut names: Vec<String> = Vec::new();
    let ereturn = [
        "scalar foo = 1",
        "local foo bar",
        "matrix foo = M",
        "hidden scalar foo = 1",
        "historical local foo bar",
        "hid scalar foo = 1",
        "hist(16.1) local foo bar",
        "historical(0) local foo bar",
        "hist(20) scalar foo = 1",
        "vis matrix foo = M",
        "hi scalar foo = 1",
        "Scalar foo = 1",
        "scalar foo = nosuch",
        "scalar foo",
        "matrix foo = NOSUCH",
        "local _estimates_name zz",
        "repost b = B",
        "repost b = NOSUCH",
        "display",
        "nosuch",
    ];
    for (i, command) in ereturn.iter().enumerate() {
        script += &format!(
            "quietly regress y x\nmatrix B = e(b)\nmatrix M = 1\nestimates store A\n\
             capture noisily m20_e ereturn {command}\nscalar m20_e{i} = _rc\n\
             scalar m20_n{i} = (\"`e(_estimates_name)'\" == \"A\") + 2 * (\"`e(_estimates_name)'\" == \"\")\n"
        );
        names.extend([format!("m20_e{i}"), format!("m20_n{i}")]);
    }
    script += "capture error 7\neststo clear\nscalar m20_c0 = _rc\neststo: quietly regress y x\n\
               capture error 7\neststo clear\nscalar m20_c1 = _rc\n";
    names.extend(["m20_c0", "m20_c1"].map(String::from));
    // One scalar for all: the harness reads at most 243.
    script += "scalar m20_vers = 0\n";
    names.push("m20_vers".to_string());
    for word in ["vers", "versi", "versio", "version"] {
        script += &format!(
            "capture by g: eststo: {word} 14: exit\nscalar m20_vers = 1000 * m20_vers + _rc\n"
        );
    }
    let drops = [
        ("drop if x > r(mean)", "N_drop"),
        ("drop in 1/3", "N_drop"),
        ("drop if 0", "N_drop"),
        ("keep if x > 5 in 1/15", "N_drop"),
        ("by g: keep if _n == 1", "N_drop"),
        ("drop x", "k_drop"),
        ("keep x-y", "k_drop"),
        ("drop _all", "k_drop"),
        ("keep _all", "k_drop"),
    ];
    for (i, (command, result)) in drops.iter().enumerate() {
        script += &format!(
            "preserve\nquietly summarize x\n{command}\nscalar m20_d{i} = r({result})\n\
             scalar m20_dn{i} = (\"`: r(scalars)'\" == \"{result}\")\nrestore\n"
        );
        names.extend([format!("m20_d{i}"), format!("m20_dn{i}")]);
    }
    // `by` refuses a list of variables, and does not run a command without observations.
    script += "preserve\nquietly summarize x\ncapture by g: drop x\nscalar m20_d_by = _rc + r(N) + c(k)/10\n\
               drop if 1\nquietly summarize y\nby g: drop x\nscalar m20_d_by0 = r(N) + c(k)/10\nrestore\n";
    names.extend(["m20_d_by", "m20_d_by0"].map(String::from));
    // A program sees an empty weight clause in `0`; to `syntax` it is no weight.
    for element in ["varlist", "anything"] {
        script += &format!(
            "capture program drop m20_w\nprogram m20_w\n\
             syntax {element} [if] [in] [aw] [, foo(string)]\nquietly count `if' `in'\n\
             scalar m20_w_{element} = r(N) + strpos(`\"`0'\"', \"[]\")/100\nend\n\
             m20_w x if x > 2 in 2/5 [], foo(a)\n"
        );
        names.push(format!("m20_w_{element}"));
    }
    // `syntax` keeps `[]` in `anything`, clears the standard macros if its specification is valid
    // and refuses `in` under `by`, unless an earlier element is wrong.
    let calls = [
        ("anything [if]", "x [] y if x > 2 []"),
        ("anything(everything)", "x [] in 1/2 []"),
        ("varlist", "x y [] []"),
        ("varlist [if] [in] [aw]", "x [awei = x] in 1/2"),
        ("varlist [in]", "nosuch in 1/2"),
        ("varlist [in] [, *]", "x in 1/2, nosuch"),
        ("varlist", "x in 1/2"),
        ("[varlist] [if]", ""),
        ("varlist [in]", "x in 1/7 if x > 1"),
        (
            "varlist(min=2) [in] [using/] [, bad]",
            "x in 1/3 using \"a b\" [], bad",
        ),
        ("varlist [in]", "x, bad, in 1/3"),
        ("varlist [, in(string)]", "x, in(hello)"),
        ("varlist [in] [, IN]", "x, in"),
        ("namelist(id=\"everything\") [in]", "foo in 1/3"),
        (
            "anything(id=\"a, b\" everything)",
            "x [] if x > 2 in 1/3 []",
        ),
        ("anything [if] [in]", "x [] in 1/3 [] if x > 2 []"),
        ("anything [using/]", "x [] using \"a [] b\" []"),
        ("newvarname =/exp [if]", "z = x[1] [] if x[2] > 2 []"),
        ("123bad", "x"),
        ("varlist [in], opt (", "x in 1/3"),
        ("varlist [in] [, foo_(]", "x in 1/3"),
        ("varlist [IN]", "x in 1/3"),
        ("anything=/exp", "foo [] = 1"),
        // Behind a string `[]` is text.
        ("varlist [if]", "x if \"a\" == \"a\"[]"),
        // Clauses are read from left to right, also behind the options.
        ("varlist", "x, , in 1/2"),
        ("varlist [in] [using/] [, *]", "x, bad, using foo in 1/3"),
        ("newvarname [=/exp] [in] [, *]", "z, bad, = 1 in 1/3"),
        ("anything(everything) [in] [, *]", "x, bad, in 1/3"),
        ("varlist [if] [in]", "if x > 2 in 1/3"),
        ("varlist if [in]", "x in 1/3"),
        ("varlist [in] [aw]", "[aw = x] in 1/3"),
        ("varlist [in] [, (", "x in 1/3"),
        ("anything(equalok) [if]", "x = y [] if x > 2"),
        ("anything(name=everything) [in]", "x in 1/3"),
        ("varlist [in] [,]", "x, , in 1/3"),
        ("varlist [in] [aw] [, bad]", "x, bad, y in 1/3"),
        ("varlist [in] [, bad]", "x, bad, y if x > 1 in 1/3"),
        (
            "varlist [if] [in] [, bad]",
            "x if x > 1, bad, if x > 2 in 1/3",
        ),
        ("varlist [if] [in] [, bad]", "x, bad, if x > 2 in 1/9 []"),
        ("varlist [in] [aw]", "x [pw = x] = 1 in 1/3"),
    ];
    for (i, (syntax, call)) in calls.iter().enumerate() {
        let runs = [("onecall", "by g: "), ("recall", "by g: "), ("recall", "")];
        for (j, (option, prefix)) in runs.iter().enumerate() {
            script += &format!(
                "capture program drop m20_y\nprogram m20_y, byable({option})\nlocal in I\n\
                 capture syntax {syntax}\nscalar m20_y{i}{j} = _rc\n\
                 local t `\"`varlist'`namelist'`anything'|`if'|`in'|`using'|`exp'\"'\n\
                 scalar m20_y{i}{j} = m20_y{i}{j} + length(`\"`t'\"')/100 + strpos(`\"`t'\"', \"|\")/10000\n\
                 end\n{prefix}m20_y {call}\n"
            );
            names.push(format!("m20_y{i}{j}"));
        }
    }
    // Up to version 15 `drop` and `keep` leave `r()` alone.
    for (i, version) in ["8", "15", "15.1"].iter().enumerate() {
        script += &format!(
            "preserve\nquietly summarize x\nversion {version}: drop if x > 5\n\
             scalar m20_dv{i} = cond(missing(r(N_drop)), -r(N), r(N_drop))\nrestore\n"
        );
        names.push(format!("m20_dv{i}"));
    }
    let exits = [
        "length(`\"a\" if \"b\"') + 1",
        "length(`\"a, b\"')",
        "2 if \"a\" == \"a\"",
        ".",
    ];
    for (i, operand) in exits.iter().enumerate() {
        script += &format!("capture noisily m20_e exit {operand}\nscalar m20_x{i} = _rc\n");
        names.push(format!("m20_x{i}"));
    }
    // Commands that are `.ado` files yield to a program, built-in ones do not.
    let words = "pred predict regress reg describe mean label merge graph collapse sc fac _return \
                 _estimates about insp _merge _predict tsrevar summarize gen char compress encode \
                 format correlate di clear window cont fil q mor net";
    for word in words.split_whitespace() {
        script += &format!(
            "global m20_u 0\ncapture program drop {word}\nprogram define {word}\nglobal m20_u 1\nend\n\
             capture {word} nosuch, nosuch(1)\nscalar m20_u_{word} = $m20_u\nprogram drop {word}\n"
        );
        names.push(format!("m20_u_{word}"));
    }
    // Under `by`: the built-in commands that run, and the program that a name means in an `.ado` file.
    for word in "_predict _regress compress tokenize confirm correlate count".split(' ') {
        script += &format!("capture by g: {word}\nscalar m20_b_{word} = _rc\n");
        names.push(format!("m20_b_{word}"));
    }
    for (i, call) in [
        "mean y x in 2/9",
        "logit y x",
        "M20sub y x",
        "M20sub y x if x > 3",
    ]
    .iter()
    .enumerate()
    {
        script += &format!(
            "global m20_a\ncapture m20_ado {call}\nscalar m20_ar{i} = _rc\n\
             scalar m20_an{i} = length(\"$m20_a\")\n"
        );
        names.extend([format!("m20_ar{i}"), format!("m20_an{i}")]);
    }
    let ado = "program m20_ado\nby g: `0'\nend\nprogram mean, byable(onecall) sortpreserve\nglobal m20_a `_byvars' [`0']\nend\nprogram logit\nglobal m20_a none\nend\nprogram M20sub, byable(recall)\nglobal m20_a $m20_a <`0' `=_by()'>\nend\n";
    run_wave2d(
        &DiffCase::new("wave2d_m20_results_and_program_names", script)
            .with_input_file("m20_ado.ado", ado.as_bytes().to_vec())
            .with_pinned_source(
                "m20_ado.ado",
                "ea115eea43b310d572804c13ec198c83018381a82c55115e2de99a771f4193e7",
                "synthetic programs written for this test (no third-party code)",
            )
            .with_reference_ssc_packages(["estout"])
            .tolerances(1e-9, 1e-9)
            .require_scalars(names.iter().map(|n| scalar_key::scalar(n))),
    );
}

/// For every `case => expected` of `cases` (one a line, or behind `;;`): the scalars `rc_<name>`, the
/// return code of the last line of `command`, and `ok_<name>`, whether `shown` then reads `expected`.
/// `@` stands for the case.
fn m21_checks(script: &mut String, command: &str, shown: &str, cases: &str) {
    for case in cases.split('\n').flat_map(|line| line.split(" ;; ")) {
        let (case, expected) = case.split_once(" => ").unwrap_or((case, ""));
        let name = script.matches("scalar ok_").count();
        let (setup, last) = command.rsplit_once('\n').unwrap_or(("", command));
        let lines = format!(
            "{setup}\ncapture {last}\nscalar rc_{name} = _rc\n\
             scalar ok_{name} = `\"{shown}\"' == `\"{expected}\"'\n"
        );
        *script += &lines.replace('@', case);
    }
}

/// Compare all scalars of [`m21_checks`] in `script`.
fn run_m21(case: &str, script: String) {
    let checks = script.matches("scalar ok_").count();
    let names = (0..checks).flat_map(|i| [format!("rc_{i}"), format!("ok_{i}")]);
    let names = names.map(|name| scalar_key::scalar(&name));
    run_wave2d(
        &DiffCase::new(case, script)
            .tolerances(1e-9, 1e-9)
            .require_scalars(names),
    );
}

/// Macro functions are known by their lower-case names, and what fails
/// inside `` `: ...' `` or `` `=...' `` expands to nothing.
#[test]
fn wave2d_m21_macro_functions_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 3\ngen price = _n\ngen displacement1 = _n\nlocal loc \"a b\"\nglobal gl xyz\n",
    );
    let errors = "log ;; log using ;; nosuch x ;; nosuch(1) ;; WORD count a b ;; word COUNT a b ;; wor count a
la x ;;  ;; permname ;; permname price loc ;; permname 1x ;; permname price, len(7) ;; strlen
length local loc x ;; copy LOCAL loc ;; permname a-b ;; permname a.b, len(7) ;; type ;; type price, ;; format price, ;; permname \"a,b\" ;; type \"price\" ;; type price displacement1 ;; type(price) ;; sortedby x ;; e(nosuch)
word,1 ;; strlen,local loc";
    let functions = "permname price => price1 ;; permname x, length(8) => x
permname displacement, l(12) => displacement ;; permname displacement1, length(9) => displacem
permname abcdefghijklmnopqrstuvwxyzabcdefgh => abcdefghijklmnopqrstuvwxyzabcdef
length local loc => 3 ;; strlen g gl => 3 ;; copy loca loc => a b ;; word count a b => 2 ;; di\"a\" => a";
    let inline = "local z a`:@'b\nscalar x = 1";
    let shown = "`=substr(\"`z'\", 2, length(\"`z'\") - 2)'";
    m21_checks(&mut script, inline, shown, errors);
    m21_checks(&mut script, inline, shown, functions);
    // Behind `local z :` an error is one, and the macro keeps its value.
    m21_checks(&mut script, "local z\nlocal z : @", "`z'", errors);
    m21_checks(&mut script, "local z : @", "`z'", functions);
    // An expression is read as far as it goes.
    let expressions = "nosuch ;; _se[nosuch] ;; 1 + ;; 1) ;; 5x ;; 2 ! 3 ;; 1 + `=nosuch' ;; 1 2 => 1 ;; 1, 2 => 1
1 if 2 => 1 ;; price[3] price => 3 ;; `:nosuch' 4 => 4 ;; 1,2 => 1 ;; 1=2 => 1 ;; \"a\"=\"b\" => a
1 = 2 ! 3 => 1 ;; 1 nosuch(1) => 1 ;; 1 : 2 ;; (1,2) ;; 1 == 1, x => 1 ;; max(1,2)=3 => 2 ;; 1 >= 2 => 0";
    m21_checks(&mut script, "local z `=@'", "`z'", expressions);
    // A `c()` name that is no setting expands to nothing, a missing setting to `.`.
    let settings = "nosuch => xy ;; max_memory => x.y ;; version_rng => x14y ;; version => x8.2y";
    let setting = "version 8.2\nlocal z x`c(@)'y";
    m21_checks(&mut script, setting, "`z'", settings);
    script += "version 19.5\n";
    // Below version 7 `: log` is the file of the unnamed log.
    let file = "`=substr(\"`z'\", -9, 9)'";
    let log = "version 6: local z : log";
    script += "log using m21_a.log, text name(m21)\n";
    m21_checks(&mut script, log, file, "");
    script += "log using m21_b.log, text\n";
    m21_checks(&mut script, log, file, " => m21_b.log");
    script += "log off\n";
    m21_checks(&mut script, log, file, " => m21_b.log");
    let log = "version 7: local z : log";
    m21_checks(&mut script, log, file, " => m21_b.log");
    script += "log close _all\nprogram m21_f, rclass\nreturn local a : nosuch\nend\n";
    m21_checks(&mut script, "m21_f", "", "");
    let glued = "if 1`:nosuch' global gl @";
    m21_checks(&mut script, glued, "$gl", "yes => yes");
    run_m21("wave2d_m21_macro_functions", script);
}

/// Text behind the `}` of a block is an error once the block has run (below
/// version 8 it is ignored), `version #:` and `frame name:` may stand before a block, prefixes may
/// stand alone.
#[test]
fn wave2d_m21_block_ends_and_prefixes_live_parity() {
    let cases = r#"
== end 198 a
if 1 { ;; T a ;; } * end if ;; T b
== endloop 198 a
foreach v in a b { ;; T `v' ;; } junk ;; T c
== endcont 198 a
foreach v in a b { ;; T `v' ;; continue ;; } junk
== endnone 0 b c
foreach v in { ;; T a ;; } junk ;; T b ;; if 0 foreach v in a b { ;; T a ;; } junk ;; T c
== endexit 0 a
forvalues i = 1/2 { ;; T a ;; exit ;; } junk
== endskip 198
if 0 { ;; T a ;; } junk ;; T b
== endelse 198 a
if 1 { ;; T a ;; } ;; else { ;; T b ;; } junk
== endcap 0 a 198 b
capture { ;; T a ;; } junk ;; T `=_rc' ;; T b
== endin 0 a 0
capture { ;; if 1 { ;; T a ;; } // end ;; } ;; T `=_rc'
== skipin 198
if 0 { ;; if 1 { ;; T a ;; } junk ;; }
== skipwhile 198 a
capture { ;; T a ;; error 9 ;; } ;; if 0 { ;; while 1 { ;; } junk ;; }
== skiploop 0 a b
if 0 { ;; foreach v in a b { ;; if 1 { ;; } else { ;; T a ;; } ;; } junk ;; capture { ;; if 1 {
} junk ;; } junk ;; } ;; foreach v in a b { ;; T `v' ;; continue ;; capture { ;; } junk ;; }
== skiprest 198 a
foreach v in a b { ;; T `v' ;; continue ;; if 1 { ;; } junk ;; }
== stray 199 a
T a ;; } junk
== oldtext 0 a b c d
version 7 ;; if 1 { ;; if 1 { ;; T a ;; } T no ;; local x b } T no ;; if 1 { local x `x' c } T no
T `x' ;; foreach v in d { ;; T `v' ;; } * end
== oldelse 199 a no
version 7 ;; if 1 { ;; T a ;; } else { ;; T no ;; }
== oldopen 0 a b
version 6 ;; if 1 { ;; T a ;; capture { ;; T b
== oldloop 612 a
version 7 ;; T a ;; foreach v in b { ;; T `v'
== oldcount 0 a d b d c a b c 199
version 7 ;; foreach v in a b { ;; if 1 { ;; if 1 { ;; T `v' ;; } } ;; T d ;; } ;; T c
capture foreach v in a b { ;; T `v' ;; } else { ;; T c ;; } ;; T `=_rc'
== version 0 14 a 1 m21f a default
version 14: quietly { ;; T `c(version)' ;; T a ;; } ;; T `=c(version) > 14'
frame create m21f ;; frame m21f: quietly { ;; T `c(frame)' ;; T a ;; } ;; T `c(frame)'
== versionloop 198
version 14: foreach v in a b { ;; T `v' ;; }
== versionprog 0 a b c
program m20_p ;; capture version 14: foreach v in a b { ;; T `v' ;; } ;; end ;; m20_p
version 14: if 1 { ;; T c ;; } ;; else { ;; T no ;; }
== versionbad 198
version 14 { ;; T a ;; }
== bare 0 7 7 0 0 0 0 7
capture error 7 ;; quietly ;; T `=_rc' ;; noisily quietly: ;; T `=_rc' ;; quietly capture
T `=_rc'
capture capture error 7 ;; T `=_rc' ;; capture noisily version 14: capture nosuch ;; T `=_rc'
capture capture { ;; error 7 ;; } ;; T `=_rc' ;; capture noisily error 7 ;; T `=_rc'
== oldscope 0 a b c 9
version 7: if 1 { local x a } junk ;; version 7: quietly { ;; local y b } junk ;; T `x' `y'
version 7: capture { ;; T c ;; if 1 { error 9 } junk ;; } junk ;; T `=_rc'
== newscope 198 a
version 7 ;; version 19.5: if 1 { ;; T a ;; } junk ;; T b
== oldif 198
version 7 ;; if 0 capture { ;; T a ;; }
== oldifcap 199 a
version 7 ;; capture if 1 quietly { ;; T a ;; } ;; T b
== loopelse 198 a
if 1 { ;; T a ;; } ;; else if 1 version 14: foreach v in a { ;; T b ;; }
else version 14: foreach v in a { ;; T b ;; }
== loopif0 198
if 0 version 14: foreach v in a { ;; T `v' ;; }
== loopcap 199 a
if 1 capture version 14: foreach v in x { ;; T a ;; } ;; T b
== skipcap 0 b
if 0 capture { ;; if 1 { ;; T a ;; } junk ;; } junk ;; else if 0 { ;; } ;; else capture { ;; T b
}
== errnext 0 7 198 7 0
capture { ;; if 1 { ;; error 7 ;; } junk ;; } junk ;; T `=_rc' ;; capture { ;; error 7
local x 1 ;; } junk ;; T `=_rc' ;; capture { ;; if 1 { ;; error 7 ;; local x 1 ;; } ;; } junk
T `=_rc' ;; capture capture { ;; error 7 ;; local x 1 ;; } junk ;; T `=_rc'
== skipcount 0 a a
if 0 { ;; foreach v in a { ;; if 1 { ;; local z "}" ;; } } ;; foreach v in a { ;; display } ;; }
if 0 { ;; frame default: { local z a ;; } ;; T a
program m20_p ;; if 0 { ;; foreach v in a { ;; if 1 { ;; } } ;; } ;; } ;; T a ;; exit ;; if 1 { ;; T b ;; } ;; end ;; m20_p
== skipwhile0 198
if 0 while 1 { ;; } junk
== eofcap 0 a
T a ;; if 0 capture { ;; T b
== oldglued 0 a b c d
version 7 ;; local n 1 ;; if `n'==1{ local z a } ;; T `z' ;; if `n' < 2{ ;; T b ;; } ;; else{
T no ;; } ;; capture{ ;; T c ;; } ;; foreach v in d{ ;; T `v' ;; }
== oldodd 198
version 7 ;; foreach v in a { ;; if 1 quietly { ;; T no ;; } ;; }
== elseifline 0 a b
if 1 { ;; } ;; else if 1 local z a { ;; T no ;; }
if 1 { ;; T a ;; } ;; else if 1 { local z no } ;; else if 1 { T no ;; T b
== scopeuser 198 a b c d
version 7 ;; version 19.5, user: if 1 { local z a } ;; T `z' ;; T b ;; version 14
version 7, user: if 1 quietly { ;; T c ;; } ;; version 7, user: if 1 { ;; T d ;; } junk
== oldskipped 0 a b
version 7 ;; if 1 { ;; T a ;; } ;; else if 1 quietly { ;; T no ;; } ;; if 0 { ;; version 14: if 1 {
} junk ;; } ;; if 0 { ;; if 1 quietly { ;; } ;; } ;; version 14 ;; if 0 version 7: if 1 quietly { ;; T no ;; } ;; T b
== capthrice 0 0
capture version 14: capture foreach v in a { ;; T `=_rc' ;; exit
== capfour 0 0
version 7 ;; capture capture if 1 quietly { ;; T `=_rc' ;; exit
== oneline 0 198 111 198 111 111
capture version 7.500: if 1 { T no } ;; T `=_rc' ;; version 7: capture if nosuch { T no }
T `=_rc' ;; version 7 ;; capture if 1 quietly { T no } ;; T `=_rc' ;; foreach v in 1 2 {
capture if nosuch { T no } ;; T `=_rc' ;; }
== openjunk 0 a b c
version 14: if 1 { junk ;; T a ;; } ;; frame default: quietly if 1 { & ;; T b ;; } ;; if 0 { ;; }
else quietly if 1 { junk ;; T c ;; }
== macroversion 0 1 2 a b
program m20_p ;; local i 1 ;; version `c(version)': while `i' < 3 { ;; T `i' ;; local ++i ;; } ;; end
m20_p ;; local n 14 ;; version `n': if 1 foreach v in a b { ;; T `v' ;; }
== macrocommand 0 x{ { a a b b
local flag 1 ;; if `flag' local z x{ ;; T `z' ;; program m20_p ;; T `0' ;; end ;; if `flag' m20_p { ;; scalar m20_p = 0 ;; local not !
foreach v in a b { ;; if `not' m20_p { * note ;; T `v' ;; } ;; if `not' m20_p foreach w in c { ;; T `v' ;; } ;; }
== elseprefix 0 a b a b a b a b a b
if 1 { ;; T a ;; } ;; else quietly if 1 { T no ;; T b ;; if 1 { ;; T a ;; } ;; else frame default: if 1 { T no
T b ;; if 1 { ;; T a ;; } ;; else quietly if 1 version 14: foreach v in a { ;; T no ;; } ;; T b
foreach v in 1 2 { ;; if 1 { ;; T a ;; } ;; else quietly if 1 { T no } ;; T b ;; }
== oldfailed 0 a
version 7 ;; capture if 1 quietly { ;; T a
== oldparen 100
version 7 ;; foreach v in (a { ;; T `v'
== oldtwice 0 0 0 100 0 0 0 8 m 0
version 7 ;; capture foreach v in a { error 7 } ;; T `=_rc' ;; capture while nosuch { T no } ;; T `=_rc'
capture foreach v in (a { T no } ;; T `=_rc' ;; capture { error 7 } ;; T `=_rc' ;; capture { if 1 error 7 } ;; T `=_rc'
foreach v in a { ;; capture { error 7 } ;; T `=_rc' ;; } ;; capture { error 7 ;; error 8 ;; } ;; T `=_rc' ;; capture { error 7 ;; T m ;; } ;; T `=_rc'
== oldprogram 0 a b c 1 d
version 7 ;; foreach v in a { ;; if 1 { ;; T `v' ;; } } ;; program m20_p ;; T b ;; end ;; m20_p ;; T c
capture foreach v in a { ;; T `v' ;; } else { ;; program m20_q ;; end ;; if _rc { ;; T `=_rc' d ;; }
== macroloop 0 a b a a a b b b
local not ! ;; if `not' missing(1) foreach v in a b { ;; T `v' ;; } ;; foreach v in a b {
if `not' missing(1) quietly { ;; T `v' ;; } ;; if "a"=="a"&`not' missing(1) { * note ;; T `v' ;; }
if 0 { ;; } ;; else quietly if 1 {  * note ;; T `v' ;; } ;; }
== macropass 0 14 14/14 15/15 15 16
program m20_p ;; local n 14 ;; if `n'==14 version `n': while `n' < 16 { ;; T `n' ;; local ++n ;; }
local n 14 ;; version `n': while `n' < 16 { ;; T `n'/`c(version)' ;; local ++n ;; } ;; local n 14
version `++n': while `n' < 17 { ;; T `n' ;; } ;; end ;; m20_p
== macropassbad 9 14
program m20_p ;; local n 14 ;; version `n': while `n' < 100 { ;; T `n' ;; local n 99 ;; } ;; end ;; m20_p
== macronames 0 a b c d
local not ! ;; local and & ;; local h 1 if 1 ;; scalar loc = 0 ;; scalar capture = 1 ;; scalar version = "12:00"
foreach v in a { ;; if (`not' loc ) { ;; T a ;; } ;; if 1 `and' capture ==1 { ;; T b ;; }
if 1 `and' version =="12:00" { ;; T c ;; } ;; } ;; if `h' { junk ;; T d ;; }
== macroops 0 a b c bar 1 2 n o n a b v
local x 1 ;; local not ! ;; local eq "==" ;; local and & ;; scalar y = 1 ;; foreach v in a { ;; if y ==1 `and' y `and' 1 ==1 { ;; T `v' ;; }
if `x' `eq' 1 `and' `x' { * note ;; T b ;; } ;; if `not' y `eq' 0 quietly { ;; T c ;; } ;; } ;; local z = regexm("foo", "(foo)")
if "`=regexs(1)'"=="foo" & `=regexm("bar", "(bar)")' quietly { ;; T `=regexs(1)' ;; }
program m20_p ;; local h 1 version 14: foreach v in 1 2 ;; if `h' { ;; T `v' ;; } ;; end ;; m20_p
scalar n = 0 ;; foreach op in & | { ;; if `x' `op' 0 { ;; T o ;; } ;; if `not' n { * note
T n ;; } ;; } ;; if `not' n < 0 foreach v in c { ;; T `v' ;; } ;; if `not' n foreach v in a b { ;; T `v' ;; }
version 7 ;; if 1 { ;; local op | ;; if `x' `op' 0 { ;; T v ;; } ;; }
== macrostale 0 14 15 1 0 111
local v 7 ;; foreach v in 14 15 { ;; version `v': if 1 { T no ;; T `v' ;; } ;; } ;; set seed 5 ;; local v = runiform()
local v = runiform() ;; set seed 5 ;; local e "\`=runiform()' < 2" ;; if `e' quietly { ;; T `=abs(runiform()-`v')<1e-9' ;; } ;; version 7
version 7: capture { error 7 } ;; T `=_rc' ;; capture frame nosuch: { T no } ;; T `=_rc'
== macroexp 0 1 2 a b{ c{
program m20_p ;; local i 1 ;; if `=1' while `i' < 3 { ;; T `i' ;; local ++i ;; } ;; end ;; m20_p
local z z ;; if `=1' local `z'1 b{ ;; version 7 ;; local v 7 ;; version `v': if `=1' { local x a } ;; local flag 1 ;; local n 14
if 1 { ;; version `n': if `flag' local `z'2 c{ ;; } ;; T `x' `z1' `z2'
== elsejunk 198 a
foreach v in a b { ;; T `v' ;; if 1 quietly else { ;; } junk ;; }
== whiletext 0 a a b b
local i 0 ;; foreach v in a { ;; quietly while `i' < 2 { * note ;; T `v' ;; local ++i ;; } ;; } ;; program m20_p
local i 0 ;; version 14: while `i' < 2 { junk ;; T b ;; local ++i ;; } ;; end ;; m20_p
== whiletextdo 198
while 0 { junk ;; }
== condtext 199 a b b c d
if 1 if 1 { junk ;; T a ;; } ;; program m20_p ;; local w 0 ;; if 1 while `w' < 2 { junk ;; T b ;; local ++w ;; } ;; end ;; m20_p
foreach v in c { ;; if 1 if 0 { junk ;; T no ;; } ;; if 0 { ;; } ;; else if 1 if 1 { junk ;; T `v' ;; } ;; } ;; if 0 if 1 { * note ;; T d ;; }
== macroreads 0 a b c 1 3 x0 0 d e
local open ( ;; local h "14: if 1" ;; local not ! ;; foreach v in a { ;; scalar n = 0 ;; if `open' 1 - n ) { ;; T `v' ;; } ;; version `h' { ;; T b ;; }
if 1 { ;; } ;; else if nosuch m20_p `v' { ;; } ;; } ;; T c ;; foreach v in 1 2 3 { ;; if `not' n { * note ;; if `v'==2 continue ;; T `v' ;; } ;; }
local v old ;; capture foreach v in a { ;; error 7 ;; } ;; T `v'x`=_rc' ;; if 1 version 7: capture { error 7 } ;; T `=_rc'
foreach v in a { ;; if 1 if 0 { junk ;; } ;; T d ;; exit ;; } ;; T e
== macroheader 0 1 2 a a 1 2 b 119 c d
program m20_p ;; local i 1 ;; local w while ;; `w' `i' < 3 { ;; T `i' ;; local ++i ;; } ;; foreach v in a a { ;; if 1 { * close }
T `v' ;; } ;; } ;; local i 1 ;; local q quietly ;; `q' while `i' < 3 { * note ;; T `i' ;; local ++i ;; } ;; end ;; m20_p
T b ;; capture foreach v of varlist nosuch { ;; capture continue ;; T `=_rc' ;; exit ;; } ;; T c ;; program drop m20_p
program m20_p ;; local i 1 ;; whil `i' < 2 { ;; local ++i ;; T d ;; whi`e'le 0 { ;; } ;; } ;; end ;; m20_p
== macrobreak 0 7 0 1 2 b c d d e f
local x "= 0" ;; local c if 1 ;; program m20_p ;; local b break ;; local ob "{" ;; local i 0 ;; capture `b' { ;; error 7 ;; }
T `=_rc' ;; while `i' < 1 `ob' ;; T `i' ;; local ++i ;; } ;; foreach v in 1 { ;; if `i' quietly { ;; } ;; while `v' < 3 `ob'
T `v' ;; local ++v ;; } ;; } ;; end ;; m20_p ;; if 1 ! `x' { * note ;; T b ;; } ;; foreach v in c { ;; wh!1 { ;; T no ;; }
T `v' ;; } ;; `c' foreach v in d d { ;; T `v' ;; } ;; T e
capture foreach v of varlist nosuch { ;; foreach w in f g { ;; T `w' ;; exit ;; } ;; T no ;; }
== contjunk 198 a
foreach v in a b { ;; capture { ;; T `v' ;; continue ;; } junk ;; } junk
== condelse 198 a b
local q quietly ;; foreach v in a { ;; if 1 quietly `q' { ;; T `v' ;; } ;; } ;; if 1 quietly else { ;; T no ;; }
T b ;; if 1 else { ;; T no ;; }
"#;
    let setup = "capture program drop m20_p\ncapture frame drop m21f\n";
    let cases = cases.replace(" ;; ", "\n");
    run_wave2d(&m20_do_files("wave2d_m21_block_ends", setup, &cases));
}

/// Lines with a second `{`, which the clean-room guard refuses, against
/// values that black-box Stata 19.5 gave for them.
#[test]
fn wave2d_m21_two_blocks_on_a_line() {
    let script = "scalar d = 6\nprogram p\nif `\"`0'\"' != \"\" {\nscalar d = d + 1\nexit\n}\nlocal flag 1\nlocal h 1 if 1\n\
        foreach v in z {\nif `flag' p `v' {\nif `h' p,`v' {\nif `h' quietly p {\nif `flag' c_local `v' x{\n}\nend\np\nscalar d = d * (\"`z'\" == \"x{\")\n\
        if 0 foreach v in a {\n}}\nif 0 foreach v in a {\nif 1 {\n} else { if 1 {\n}\n}\n}\nprogram pq\nif 0 while 1 { junk\nscalar d = d + 1\nend\npq\n\
         capture while 1 {{\nscalar d = d + (_rc == 198)\n\
        version 7\ncapture { if 1 { error 7 } }\nscalar a = _rc\ncapture { if 1 {\nerror 7\n}\nscalar b = 5\n}\nscalar c = _rc\nif 1 {\n}\nelse if 1 { if 1 {\nscalar b = 6\n}\n\
        capture { version 7: if 1 { error 8 } }\nscalar z = 10000 * d + 1000 * _rc + 100 * a + 10 * b + c\n";
    let mut session = rustata_kernel::StataSession::new(std::env::temp_dir());
    session.run_script(script).expect("blocks below version 8");
    let expected = rustata_kernel::session::StataScalar::from_f64(118750.0);
    assert_eq!(session.scalar("z"), Some(&expected));
}

/// Names and `=` of `return scalar`, an empty weight behind an expression
/// that ends in `[]`, the lower-case subcommands of `program`, and the numbers of `version`.
#[test]
fn wave2d_m21_syntax_details_live_parity() {
    let mut script = String::from("clear all\nset obs 5\ngen x = _n\nscalar sc = 2\n");
    let tails =
        " ;; a ;; 123 ;; a b ;; a 1 ;; a(1) ;; = 1 ;; a b = 1 ;; a == 1 ;; a.b = 1 ;; a, ;; a+1
a =1 ;; a = nosuch ;; abcdefghijklmnopqrstuvwxyzabcdefg = 1";
    for (class, store) in [("rclass", "return"), ("eclass", "ereturn")] {
        let program = format!(
            "capture program drop m21_r\nprogram m21_r, {class}\n{store} scalar @\nend\nm21_r"
        );
        m21_checks(&mut script, &program, "", tails);
    }
    script += "program m21_w\nsyntax varlist [if] [in] [aw] [, robust]\n\
               global m21 <`if'|`in'|`exp'|`robust'>\nend\n";
    let calls = "x if x > sc[] in 1/3 [] => <if x > sc[]|in 1/3||>
x if x > sc[] in 1/3 [], robust => <if x > sc[]|in 1/3||robust>
x if x > sc[] in 1/3 [aw=x] => <if x > sc[]|in 1/3|= x|>
x in 1/3 [] if x > sc[] => <if x > sc[]|in 1/3||>\nx if x > sc[] [] => <if x > sc[]|||>";
    let shown = "`: subinstr global m21 \" |\" \"|\", all'";
    m21_checks(&mut script, "m21_w @", shown, calls);
    script += "program Drop\nglobal m21 D\nend\nprogram Dir\nglobal m21 `0'\nend\n";
    m21_checks(&mut script, "@", "$m21", "Drop => D ;; Dir x => x");
    let calls =
        " ;; drop ;; drop Drop ;; Drop Dir ;; Dir ;; dir Dir ;; di Dir ;; list Dir ;; li Drop
dro Dir ;; define a b";
    m21_checks(&mut script, "program @", "", calls);
    m21_checks(&mut script, "@", "$m21", "Dir y => y");
    // A quote may follow the `using` of `file open` at once.
    let calls = "h using\"m21.txt\" ;; h using`\"m21.txt\"' ;; h using m21.txt ;; h ;; h using
h using m21 b.txt ;; h usin \"m21.txt\" ;; h \"m21.txt\" ;; h USING m21.txt ;; h using \"m21.txt\" \"b.txt\"";
    let open = "capture file close h\nfile open @, write replace";
    m21_checks(&mut script, open, "", calls);
    // With `user`, `version` leaves `c(version)` alone.
    let shown = "`=c(version) < 19' `=c(userversion) < 19'";
    let versions = "0 => 0 0 ;; 0.9 => 0 0 ;; 014 => 0 0 ;; 14. => 0 0 ;; 1e1 => 0 0 ;; 19.6 => 0 0
20 => 0 0 ;; -1 => 0 0 ;; x => 0 0 ;; 14 x => 0 0 ;; 19.5 => 0 0 ;; +14 => 0 0 ;; +8.5 => 1 1 ;; 1 => 1 1 ;; 14.25 => 1 1
8.2, missing => 1 1 ;; 14, user => 0 1 ;; 14, USER => 1 1 ;; 14, useronly => 1 1 ;; 14, user, user => 0 0
14, missing (user) => 1 1 ;; 14, (user) => 0 1 ;; 8. => 1 1 ;; 01.5 => 1 1 ;; 8.200 => 0 0 ;; 14.255 => 0 0";
    m21_checks(&mut script, "version 19.5\nversion @", shown, versions);
    script += "version 19.5\n";
    let run = "global m21\nversion @: global m21 ran";
    let versions = "014 => 19.5 ;; 1e1 => 19.5 ;; 20 => 19.5 ;; x => 19.5
14 => ran19.5 ;; 14, user => ran19.5";
    m21_checks(&mut script, run, "$m21`=c(version)'", versions);
    m21_checks(&mut script, "@ 14", "", "ver ;; Version");
    // `: rownames` and its family read one matrix name; behind a `(` the rest is ignored.
    script += "matrix M = (1,2\\3,4)\nmatrix rownames M = a b\n\
               matrix colnames M = p:c q:d\nmatrix b = (1,2)\nmatrix V = I(2)\n\
               matrix colnames b = u v\nmatrix colnames V = u v\nmatrix rownames V = u v\n\
               ereturn post b V\n";
    let errors =
        "rownames M x ;; rownames ((M)) ;; rownames inv(M) ;; rownames (inv(M)) ;; coleq M'
rownames M*M ;; rownames (1,2) ;; rownames e(nosuch) ;; rownames e(V x) ;; rownames M, x ;; row M";
    let names = "rownames (e(V)) => u v ;; rownames ( e ( V ) ) x => u v ;; coleq (M\\M) => p q
colfull (M[1,1]) => p:c q:d ;; rownames (M*M), quoted => a b ;; colf M => p:c q:d ;; rowsof M x => 2
colsof (e(V), y => 2 ;; cole M, q , => \"p\" \"q\" ;; rownames (M') => a b ;; rowsof e(b) => 1";
    m21_checks(&mut script, "local z\nlocal z : @", "`z'", errors);
    m21_checks(&mut script, "local z : @", "`z'", names);
    run_m21("wave2d_m21_syntax_details", script);
}

/// `sample` on twelve observations sorted by `g id`. `m22` is then `r(N) r(mean) : sort order : the
/// ids in their order : the next random number`.
const M22_SAMPLE: &str = r#"clear all
program m22_s
clear
set obs 12
gen id = _n
gen g = mod(_n, 3)
gen s = cond(mod(_n, 2), "a", "b")
gen m = cond(g == 0, ., cond(g == 1, .a, 1))
gen strL t = "long " + s
sort g id
set seed 5
summarize id
capture noisily `0'
local rc = _rc
local shown "`r(N)' `r(mean)' : `: sortedby' :"
forvalues i = 1/`=_N' {
local shown "`shown' `=id[`i']'"
}
global m22 "`shown' : `=floor(1e6 * runiform())'"
exit `rc'
end
program m22_b
clear
set obs 5000
gen id = _n
gen g = mod(_n * 7, 11)
gen s = string(mod(_n, 3)) + "x"
set seed 5
summarize id
capture noisily `0'
local rc = _rc
gen double w = sum(id * _n)
global m22 "`r(N)' `=_N' `: sortedby' `: display %15.0f w[_N]' `=id[1]' `=id[_N]' `=floor(1e6 * runiform())'"
exit `rc'
end
"#;

/// What [`M22_SAMPLE`] shows, or nothing when the data, `r()` and the generator are untouched.
const M22_SAMPLE_SHOWN: &str = "`: subinstr global m22 \
    \"12 6.5 : g id : 3 6 9 12 1 4 7 10 2 5 8 11 : 673064\" \"\"'";

/// Which observations `sample` keeps and in which order, with a
/// percentage or `count`, `by()`, `by varlist:`, `if` and `in`, and how far it moves the generator.
#[test]
fn wave2d_m22_sample_live_parity() {
    let mut script = String::from(M22_SAMPLE);
    let cases = "sample 50 => 12  :  : 6 8 1 4 7 5 : 266183
sample 33.3 => 12  :  : 6 8 1 4 : 266183
sample 1 => 12  :  : : 266183
sample 0 => 12  :  : : 266183
sample 100
sample 99.9 => 12  :  : 6 8 1 4 7 5 9 11 3 12 10 2 : 266183
sample +5. => 12  :  : 6 : 266183
sample 4, count => 12  :  : 6 8 1 4 : 266183
sample 11, c => 12  :  : 6 8 1 4 7 5 9 11 3 12 10 : 266183
sample 12, count
sample -1, count => 12  :  : : 266183
sample 50 if g==1 => 4  :  : 1 4 6 8 5 9 11 3 12 2 : 266183
sample 50 if g==9 => 0  : g id : 3 6 9 12 1 4 7 10 2 5 8 11 : 673064
sample 0 if g==1 => 4  :  : 6 8 5 9 11 3 12 2 : 266183
sample 9 if g==1, count => 4  :  : 1 4 7 10 6 8 5 9 11 3 12 2 : 266183
sample 50 if _n>3 in 2/9 => 6  :  : 1 4 7 6 8 5 9 11 3 : 266183
sample 50 in 5 => 1  :  : 1 6 8 4 7 5 9 11 3 12 10 2 : 266183
sample 50, by(g) => 12  : g : 6 9 1 4 8 5 : 266183
sample 1, count by(s g) => 12  : s g : 9 1 5 6 4 8 : 266183
sample 50 if id>4, by(m) => 8  : m : 8 5 2 6 9 3 7 1 4 : 266183
sample 50, by() => 12  :  : 6 8 1 4 7 5 : 266183
sample 100, by(g)
by g: sample 50 => 12  : g : 6 9 1 4 8 5 : 266183
by g: sample 50 if _n>1 => 11  : g : 6 9 3 1 4 8 5 : 266183
by g: sample 1 if _n<_N, count => 11  : g : 6 1 8 11 : 266183
by g: sample 100
sample 1, count by(t) => 12  : t : 1 6 : 266183
version 6: sample 50 => 12  :  : 6 8 1 4 7 5 : 279691
version 6: sample 2, count
version 13: sample 50 => 12  :  : 6 8 1 4 7 5 : 266183
version 13: sample 2, count by(g) => 12  : g : 6 9 1 4 8 5 : 266183";
    m21_checks(&mut script, "m22_s @", M22_SAMPLE_SHOWN, cases);
    // `set seed` in a `version 13` do-file starts the older generator.
    let cases = "sample 50 => 12  :  : 9 11 10 1 7 12 : 689285
sample 2, count by(g) => 12  : g : 9 12 10 1 11 8 : 689285";
    m21_checks(&mut script, "version 13: m22_s @", "$m22", cases);
    // 5,000 observations: `r(N)`, `_N`, the sort order, and a sum that depends on the row order.
    let cases = "sample 10 => 5000 500        305277594 666 2892 268388
sample 33.3, by(g) => 5000 1667 g      3402452008 4213 289 268388
sample 7, count by(g s) => 5000 231 g s        65147995 4191 1169 268388
sample 20 if s == \"1x\", by(g) => 1667 3663 g     16772241791 4213 4634 268388
sample 12.5 in 100/2000 => 1901 3337      18954232129 666 3163 268388
sample 29 if id <= 50 => 50 4964      31265992524 2 627 268388
sample 45 if id <= 70 => 70 4962      31359105111 62 627 268388
sample 1000, count => 5000 1000       1240912900 666 1905 268388";
    m21_checks(&mut script, "m22_b @", "$m22", cases);
    // Such a do-file keeps the draws as `float`: some tie, and the second draw orders them.
    let old = "version 13\nclear\nset obs 40000\ngen id = _n\nset seed 777\n\
        set rng mt64\nset seed 777\nsample @\ngen double w = sum(_n * id)";
    let kiss32 = old.replace("set rng mt64\nset seed 777\n", "");
    let shown = "`=_N' `: display %13.0f w[_N]'";
    m21_checks(&mut script, &kiss32, shown, "50 => 20000 4017285861196");
    m21_checks(&mut script, old, shown, "50 => 20000 3999607111821");
    run_m21("wave2d_m22_sample", script);
}

/// What `sample` refuses. Only `in` with `by()` moves the
/// generator and sets `r(N)`; the data never change.
#[test]
fn wave2d_m22_sample_errors_live_parity() {
    let mut script = String::from(M22_SAMPLE);
    let cases = "sample ;; sample 200 ;; sample -5 ;; sample . ;; sample x ;; sample g ;; sample s
sample 5+5 ;; sample 1 2 ;; sample =50 ;; sample=50 ;; sample 50% ;; sample 2.5, count
sample 3.0, count ;; sample 1e1, count ;; sample 50, foo ;; sample 50, by(nosuch)
sample 50, by(g) by(s) ;; sample 50 [fw=g] ;; sample 50 in 1/99 ;; sample 50 if nosuch
sample 50 if s ;; by g: sample 200 ;; by g: sample 50, by(s) ;; by g: sample 50, by(nosuch)
by g: sample 50 in 1/2 ;; by s: sample 50 ;; sampl 50
sample 50 in 2/11, by(g) => 10  : g id : 3 6 9 12 1 4 7 10 2 5 8 11 : 266183";
    m21_checks(&mut script, "m22_s @", M22_SAMPLE_SHOWN, cases);
    run_m21("wave2d_m22_sample_errors", script);

    // Below version 7 `by()` drew in another order, which is refused instead of guessed.
    let mut session = rustata_kernel::StataSession::new(std::env::temp_dir());
    let setup = "set obs 6\ngen g = mod(_n, 2)\nversion 6";
    session.run_script(setup).expect("data");
    let error = session.run_script("sample 50, by(g)").expect_err("refused");
    assert!(error.to_string().contains("r(199)"), "{error}");
    assert_eq!(session.dataset().n_obs(), 6);
}

/// `expand=exp` without a blank, the copies `expand` adds outside
/// `e(sample)`, and `e(sample)` after `sample`. `m22` is `r(N) : sort order : the ids, with e for
/// e(sample) and d for a marked copy : observations in e(sample) : e(N)`.
#[test]
fn wave2d_m22_expand_live_parity() {
    let mut script = String::from(
        r#"clear all
program m22_e
clear
set obs 6
gen id = _n
gen y = mod(_n * 5, 7)
gen k = mod(_n, 3)
gen neg = _n - 3
gen mis = cond(_n == 2, ., _n)
gen s = "a"
sort id
set seed 5
regress y id if inrange(id, 2, 5)
summarize id
capture noisily `0'
local rc = _rc
local shown "`r(N)' : `: sortedby' :"
capture gen d = 0
gen e = e(sample)
forvalues i = 1/`=_N' {
local shown "`shown' `=id[`i']'`=cond(e[`i'], "e", "")'`=cond(d[`i'], "d", "")'"
}
summarize y if e(sample)
global m22 "`shown' : `r(N)' `e(N)'"
exit `rc'
end
program m22_p
global m22 <`0'>
end
program m22_k
clear
set obs 4
gen id = _n
gen x = mod(_n * 3, 4)
global m22
end
"#,
    );
    let shown = "`: subinstr global m22 \"6 : id : 1 2e 3e 4e 5e 6 : 4 4\" \"\"'";
    let cases = "expand 2 => 6 :  : 1 2e 3e 4e 5e 6 1 2 3 4 5 6 : 4 4
expand=2 => 6 :  : 1 2e 3e 4e 5e 6 1 2 3 4 5 6 : 4 4
expand= 2 => 6 :  : 1 2e 3e 4e 5e 6 1 2 3 4 5 6 : 4 4
expand(2) => 6 :  : 1 2e 3e 4e 5e 6 1 2 3 4 5 6 : 4 4
expand=k => 6 :  : 1 2e 3e 4e 5e 6 2 5 : 4 4
expand=k+1 if id>2 => 6 :  : 1 2e 3e 4e 5e 6 4 5 5 : 4 4
expand=2 in 2/3, gen(d) => 6 :  : 1 2e 3e 4e 5e 6 2d 3d : 4 4
expand 3 if id==2, g(d) => 6 :  : 1 2e 3e 4e 5e 6 2d 2d : 4 4
expand 1, gen(d) => 6 :  : 1 2e 3e 4e 5e 6 : 4 4
expand 1 ;; expand 0 ;; expand . ;; expand s ;; expand ;; expand= ;; expand=nosuch
expand 2, foo ;; expand 2, gen(id) ;; expand 2, gen(d) gen(f)
expand neg => 6 :  : 1 2e 3e 4e 5e 6 5 6 6 : 4 4
expand mis => 6 :  : 1 2e 3e 4e 5e 6 3 3 4 4 4 5 5 5 5 6 6 6 6 6 : 4 4
expand 1.5 => 6 :  : 1 2e 3e 4e 5e 6 1 2 3 4 5 6 : 4 4
quietly expand=2 => 6 :  : 1 2e 3e 4e 5e 6 1 2 3 4 5 6 : 4 4
capture expand=2 if id==6 => 6 :  : 1 2e 3e 4e 5e 6 6 : 4 4
sample 50 => 6 :  : 2e 5e 6 : 2 4
sample 1 if id > 2, count by(k) => 4 : k : 6 4e 1 5e 2e : 3 4";
    m21_checks(&mut script, "m22_e @", shown, cases);
    // `=` ends every command word, of programs too, and no word before it becomes a command.
    let cases = "expand=2 => 82 ;; quietly expand=2 => 82 ;; noisily expand=2 => 82 ;; capture expand=2 => 82
expand=x => 72 ;; expand=2, gen(new) => 83 ;; by id, sort: expand=2 => 42 ;; expand2=2 => 42
m22_p=2 => 42<=2> ;; m22_p=2 3, x => 42<=2 3, x> ;; m22_p==2 => 42<==2> ;; quietly m22_p=2 => 42<=2>
x=1 => 42 ;; x==1 => 42 ;; id=x => 42 ;; quietly x=1 => 42 ;; capture x=1 => 42 ;; nosuch=5 => 42
_n=5 => 42 ;; y1=x => 42 ;; quietly=5 => 42 ;; set=5 => 42 ;; display=2 => 42 ;; count=1 => 42
regress=x => 42 ;; scalar=5 => 42 ;; do=5 => 42 ;; exit=3 => 42 ;; gen y=x => 43 ;; egen y=max(x) => 43";
    m21_checks(&mut script, "m22_k\n@", "`=_N'`=c(k)'$m22", cases);
    run_m21("wave2d_m22_expand", script);
}

/// `list, subvarname` heads a column with `x[varname]`, cut to the
/// characters of `abbreviate()`. `$m23` is the header without the frame.
#[test]
fn wave2d_m23_list_subvarname_live_parity() {
    let mut script = String::from(
        r#"clear all
set linesize 200
set obs 3
gen id = _n
gen str8 name = "a" + string(_n)
gen plain = _n
gen empty = _n
char id[varname] "ID"
char name[varname] "Title of four words"
char plain[note1] "x"
char empty[varname] ""
program m23_l
tempfile f
quietly log using "`f'", text replace name(own)
list `0'
quietly log close own
tempname in
global m23
file open `in' using "`f'", read text
file read `in' line
while r(eof) == 0 & "$m23" == "" {
if strpos(`"`line'"', "plain") global m23 = itrim(trim(subinstr(subinstr(`"`line'"', "|", "", .), "obs", "", .)))
file read `in' line
}
file close `in'
end
"#,
    );
    let cases = ", noobs => id name plain empty
, subvarname => ID Title of plain empty ;; , subvar => ID Title of plain empty
, subvarnam noobs => ID Title of plain empty ;; , subvarname clean => ID Title of plain empty
, subvarname clean noobs => ID Title of plain empty ;; , subvarname table => ID Title of plain empty
, clean table subvarn => ID Title of plain empty ;; , subvarname nolabel => ID Title of plain empty
, abbreviate(13) subvarname => ID Title of four plain empty
, subvarname ab(5) => ID Title plain empty ;; , subvarname ab(32) => ID Title of four words plain empty
, subvarname separator(0) => ID Title of plain empty ;; , subvarname sepby(id) => ID Title of plain empty
name plain if id > 1, subvarname => Title of plain ;; name plain in 2/3, subvarname noobs => Title of plain";
    m21_checks(&mut script, "m23_l @\nlist @", "$m23", cases);
    let refused = ", sub ;; , subv ;; , subva ;; , subvarname() ;; , subvarname(8) ;; , subvarnames
, subvarname subvarname ;; , subvarname if id > 1 ;; nosuch, subvarname ;; in 1/99, subvarname
if nosuch, subvarname ;; , subvarname nosuch";
    m21_checks(&mut script, "list @", "", refused);
    // `list` leaves `r()` alone.
    m21_checks(
        &mut script,
        "quietly count\nlist, @",
        "`r(N)'",
        "subvarname => 3",
    );
    run_m21("wave2d_m23_list_subvarname", script);
}

/// `median, exact`, with ties, missing values, groups that
/// `medianties(drop)` empties, and all values on one side of the median.
#[test]
fn wave2d_m23_median_exact_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 30\ngen x = mod(_n * 7, 11)\ngen g = mod(_n * 5, 13) > 6\n\
         gen h = 1 + mod(_n, 3)\ngen q = 1 + mod(_n * 3, 7)\ngen y = mod(_n * 11, 31) + 4 * h\n\
         gen z = cond(h == 3, ., x)\ngen t = cond(h == 2, 5, x)\ngen c = 1\n\
         gen s = cond(g, \"yes\", \"no\")\ngen u = cond(_n > 28, \"\", string(h))\n",
    );
    let shown = "`r(N)' `r(groups)' `: display %8.0g r(chi2)' `: display %8.0g r(p)' \
        `: display %8.0g r(chi2_cc)' `: display %8.0g r(p_cc)' `: display %8.0g r(p_exact)' \
        `: display %8.0g r(p1_exact)'";
    let cases = "x, by(g) => 30 2  1.15753  .281979   .50283  .478259        .        .
x, by(g) exact => 30 2  1.15753  .281979   .50283  .478259  .464247  .239506
x, by(g) e => 30 2  1.15753  .281979   .50283  .478259  .464247  .239506
x, by(g) exact med(above) => 30 2  2.32951  .126942  1.33868  .247267  .158978  .123496
x, by(g) exact medianties(drop) => 27 2   1.8989  .168201  .980975  .321958   .25186   .16122
x, by(s) exact mediant(below) => 30 2  1.15753  .281979   .50283  .478259  .464247  .239506
x, by(g) exact medianties() => 30 2  1.15753  .281979   .50283  .478259  .464247  .239506
x, by(h) exact => 30 3  .267857  .874653        .        .        1        .
x, by(h) => 30 3  .267857  .874653        .        .        .        .
y, by(h) exact => 30 3      7.2  .027324        .        .  .034184        .
y, by(g) exact => 30 2        0        1  .133929  .714393        1  .642375
y, by(g) exact medianties(split) => 30 2        0        1  .133929  .714393        1  .642375
y, by(q) exact => 30 7      2.4  .879487        .        .  .956554        .
x, by(q) exact medianties(above) => 30 7  1.90045  .928622        .        .  .971864        .
z, by(g) exact => 20 2   .73666  .390733  .165289  .684333  .653417  .342462
z, by(h) exact => 20 2   .20202  .653095        0        1        1       .5
y if _n > 9, by(h) exact => 21 3  11.8364   .00269        .        .  .003096        .
y in 1/12, by(q) exact => 12 7        2  .919699        .        .        1        .
y in 1/3, by(h) exact => 3 3        3   .22313        .        .        1        .
y, by(u) exact => 28 3  9.15556  .010278        .        .  .011539        .
t, by(h) exact medianties(drop) => 18 2        0        1     .225  .635256        1  .681407
t if h < 3, by(h) exact medianties(drop) => 9 1        .        .        .        .        .        .
c, by(g) exact => 30 2        .        .        .        .        .        .
c, by(g) medianties(above) => 30 2        .        .        .        .        .        .
c, by(g) exact medianties(drop) => . .        .        .        .        .        .        .";
    m21_checks(&mut script, "median @", shown, cases);
    let refused = "x, by(g) exact(1) ;; x, by(g) exac t ;; x, by(g) exactly ;; x, by(g) me(above)
x, by(g) medianties(ABOVE) ;; x, by(g) medianties(up) exact ;; x, exact ;; , by(g) exact
x y, by(g) exact ;; x, by(g h) exact ;; x, by(nosuch) exact ;; s, by(g) exact ;; nosuch, by(g)
x if g, by(g) exact ;; x if g > 5, by(g) exact ;; x in 1/99, by(g) exact ;; x if nosuch, by(g)
z if h > 1, by(h) exact";
    m21_checks(&mut script, "median @", "", refused);
    // Counts above and below the median in each of two unequal groups. `r(p1_exact)` is the
    // smaller tail if as many are above it as expected, whichever group comes first; otherwise the
    // tail on the side of the deviation, which is the larger one from `1 100 9 890` on (but for
    // `3 10 7 24`, where both are about equal).
    let equal = "clear\nset obs 4\ngen g = 1 + (_n > 2)\ngen x = mod(_n, 2)\n\
        expand real(word(\"@\", _n))\nmedian x, by(g) exact";
    let shown = "`r(N)' `: display %9.0g r(chi2)' `: display %9.0g r(p_exact)' \
        `: display %9.0g r(p1_exact)'";
    let cases = "2 4 1 2 => 9         0         1  .7619048
1 2 2 4 => 9         0         1  .7619048
10 40 2 8 => 60         0         1  .6463116
2 8 10 40 => 60         0         1  .6463116
1 5 3 15 => 24         0         1  .7120271
1 100 9 890 => 1000  .0001112         1   .732403
9 890 1 100 => 1000  .0001112         1   .732403
1 4 4 15 => 24  .0026593         1  .7295313
4 15 1 4 => 24  .0026593         1  .7295313
2 9 7 31 => 49  .0003256         1  .6790432
3 10 7 24 => 44  .0012845         1  .6285134";
    m21_checks(&mut script, equal, shown, cases);
    let cases = "4 2 2 1 => 9         0         1  .7619048
2 1 4 2 => 9         0         1  .7619048
40 10 8 2 => 60         0         1  .6463116
8 2 40 10 => 60         0         1  .6463116
100 1 890 9 => 1000  .0001112         1   .732403
4 1 15 4 => 24  .0026593         1  .7295313";
    m21_checks(
        &mut script,
        &format!("{equal} medianties(above)"),
        shown,
        cases,
    );
    // From 81 groups on it is refused.
    let many = "clear\nset obs 162\ngen g = 1 + mod(_n, @)\ngen x = _n > 81\nmedian x, by(g) exact";
    m21_checks(&mut script, many, "", "81");
    // Larger data, where the tables cannot be gone through one by one.
    let larger = "clear\nset obs 6000\ngen g = 1 + mod(_n, 5)\n\
        gen h = 1 + (_n > 900) + (_n > 2500)\ngen v = mod(_n * 577, 6007) + 90 * g + 200 * h\n\
        median v @ exact";
    let shown = "`: display %9.0g r(chi2)' `: display %9.0g r(p)' `: display %9.0g r(p_exact)'";
    let cases = ", by(g) =>      10.8  .0289061  .0288994
if _n <= 400, by(g) =>        .8  .9384481  .9415185
, by(h) =>  14.28559  .0007905  .0007884";
    m21_checks(&mut script, larger, shown, cases);
    // Groups so far apart that the p-value is smaller than any number.
    let apart = "clear\nset obs 3000\ngen g = cond(_n > 1500, 3, mod(_n, 2))\ngen v = _n\n\
        median v @ exact";
    let cases = ", by(g) =>      3000         0         0";
    m21_checks(&mut script, apart, shown, cases);
    run_m21("wave2d_m23_median_exact", script);

    // How `medianties(split)` deals ties out depends on Stata's sort: refused, not guessed.
    let mut session = rustata_kernel::StataSession::new(std::env::temp_dir());
    let setup = "set obs 9\ngen g = mod(_n, 2)\ngen x = min(_n, 5)";
    session.run_script(setup).expect("data");
    let error = session.run_script("median x, by(g) exact medianties(split)");
    let error = error.expect_err("refused").to_string();
    assert!(error.contains("r(199)"), "{error}");
}

/// `sample` checks `if` and `in` before the number, also when
/// it then does nothing; and `expand, generate()` leaves a value label `_merge` that exists alone.
#[test]
fn wave2d_m23_sample_expand_live_parity() {
    let mut script = String::from(M22_SAMPLE);
    let cases =
        "sample 100 if nosuch ;; sample 100 if s ;; sample 100 in 1/999 ;; sample 100 in 0/3
sample 100 in 3/1 ;; sample 100 in x ;; sample 100 if g == 1 ;; sample 100 in 2/3
sample 100 if runiform() < 2 ;; sample 12 if runiform() < 2, count ;; sample 12 if nosuch, count
sample 12 if s, count ;; sample 50 in 1/999, count ;; sample 100 if nosuch, by(g)
sample 100 if s, by(g) ;; sample x if nosuch ;; sample 101 if nosuch ;; sample -1 if nosuch, count
sample if nosuch ;; by g: sample 100 if nosuch ;; by g: sample 100 if s ;; by g: sample 100 in 1/3
version 6: sample 100 if nosuch";
    m21_checks(&mut script, "m22_s @", M22_SAMPLE_SHOWN, cases);
    let expand =
        "clear\nset obs 3\ngen id = _n\ncapture label drop _merge\n@\nexpand 2, generate(d)";
    let shown = "`=_N' `: value label d' `: label _merge 0', `: label _merge 1', `: label _merge 3', \
        `: variable label d'";
    let cases = "* none => 6 _merge Original observation, Duplicated observation, 3, Expanded observation type
label define _merge 1 \"one\" 3 \"three\" => 6  0, one, three, Expanded observation type
label define _merge 9 \"nine\" => 6  0, 1, 3, Expanded observation type
label define other 1 \"one\" => 6 _merge Original observation, Duplicated observation, 3, Expanded observation type";
    m21_checks(&mut script, expand, shown, cases);
    // The label of `merge`, of an earlier `expand`, and without a copy.
    let merged = "clear\nset obs 3\ngen id = _n\ntempfile f\nsave `f'\nmerge 1:1 id using `f'\n\
        expand @, generate(d)";
    let shown =
        "`=_N' `: value label d' `: value label _merge' `: label _merge 1' `: label _merge 3'";
    let cases =
        "2 => 6  _merge Master only (1) Matched (3) ;; 1 => 3  _merge Master only (1) Matched (3)";
    m21_checks(&mut script, merged, shown, cases);
    let twice = "clear\nlabel drop _all\nset obs 3\ngen id = _n\nexpand @, generate(d)\nexpand 2, generate(e)";
    let shown = "`=_N' `: value label d' `: value label e' `: label _merge 1'";
    m21_checks(
        &mut script,
        twice,
        shown,
        "2 => 12 _merge  Duplicated observation ;; 1 => 6 _merge  Duplicated observation",
    );
    run_m21("wave2d_m23_sample_expand", script);
}

/// The arguments of a function are evaluated from the last to
/// the first, the operands of an operator from the first to the last. The draws show the order.
#[test]
fn wave2d_m24_argument_order_live_parity() {
    let mut script = String::from("clear all\nset obs 6\ngen x = _n\ngen str8 s = \"abcdefgh\"\n");
    let functions = "cond(runiform()<.5,1,2,runiform())
cond(cond(runiform()<.5,.,runiform()),runiform(),runiform(),runiform())
max(runiform(),2*runiform(),runiform())
min(runiform(),2*runiform(),3*runiform())
inlist(round(3*runiform()),round(3*runiform()),round(3*runiform()))
inrange(runiform(),runiform(),runiform())
round(10*runiform(),runiform())
mod(10*runiform(),runiform())
clip(runiform(),runiform()/2,1-runiform()/2)
atan2(runiform(),runiform())
runiform(runiform(),1+runiform())
rnormal(runiform(),runiform())
runiformint(runiformint(1,3),runiformint(5,90))
normalden(runiform(),runiform(),1+runiform())
invttail(1+runiform(),runiform())
Ftail(1+runiform(),1+runiform(),runiform())
comb(20+round(9*runiform()),round(9*runiform()))
mdy(runiformint(1,12),runiformint(1,28),runiformint(1960,2000))
length(substr(s,runiformint(1,4),runiformint(1,4)))
real(subinstr(string(runiformint(1,999)),string(runiformint(0,9)),string(runiformint(0,9)),.))
x[runiformint(1,6)]-10*x[runiformint(1,6)]
max(sum(runiform()),sum(runiform()))
max(cond(runiform()<.5,runiform(),2),min(runiform(),runiform()*2))
round(runiform()*10,.5)+mod(runiform()*9,runiform())
cond(rnormal()>0,rnormal(1,2),rnormal(-1,2))
reldif(runiform(),runiform())
runiform()-2*runiform()+3*runiform()
runiform()^max(runiform(),runiform()*2)
(runiform()<.5)*rnormal()/runiform()";
    let mut names = Vec::new();
    for (i, expr) in functions.lines().enumerate() {
        script += &format!(
            "set seed 5\ngenerate double v = {expr}\nsummarize v\nscalar m_{i} = r(mean)\n\
             scalar d_{i} = r(sd)\nset seed 7\nscalar z_{i} = {expr}\ndrop v\n"
        );
        names.extend(["m", "d", "z"].map(|kind| scalar_key::scalar(&format!("{kind}_{i}"))));
    }
    // Commands that go through other evaluators, and strings.
    let commands = "replace y = max(runiform(), 2*runiform()) if runiform() < .7
replace y = max(runiform(), 2*runiform()) if max(runiform(), runiform()/2) < .7 in 2/5
bysort g: replace y = sum(max(runiform(), 2*runiform()))
egen y = mean(cond(runiform() < .5, 0, runiform()))
egen y = total(max(runiform(), 2*runiform())), by(g)
replace y = real(string(runiform()) + string(runiformint(1, 9)))
replace y = real(cond(runiform() < .5, string(runiform()), string(runiform())))
mata: st_store(., \"y\", rowmax((runiform(6, 1), 2 * runiform(6, 1))))";
    for (i, command) in commands.lines().enumerate() {
        let create = if command.contains("egen") {
            ""
        } else {
            "gen double y = 0\n"
        };
        script += &format!(
            "capture drop g\ngen g = _n > 3\nset seed 5\n{create}{command}\nsummarize y\n\
             scalar cm_{i} = r(mean)\nscalar cd_{i} = r(sd)\ndrop y\n"
        );
        names.extend(["cm", "cd"].map(|kind| scalar_key::scalar(&format!("{kind}_{i}"))));
    }
    // The last argument that is wrong is the one reported.
    let errors =
        "cond(nosuch,\"a\"+1,1) ;; cond(\"a\"+1,nosuch,1) ;; max(nosuch,s) ;; max(s,nosuch)
max(nosuch,ln(\"a\")) ;; max(ln(\"a\"),nosuch) ;; substr(1,nosuch,2) ;; substr(s,\"a\",nosuch)
substr(s,nosuch,\"a\") ;; nosuch+s ;; s+nosuch ;; max(runiform(),nosuch) ;; max(nosuch,runiform())";
    m21_checks(&mut script, "scalar z = @", "", errors);
    m21_checks(&mut script, "capture drop v\ngen v = @", "", errors);
    let checks = script.matches("scalar ok_").count();
    names.extend((0..checks).map(|i| scalar_key::scalar(&format!("rc_{i}"))));
    run_wave2d(
        &DiffCase::new("wave2d_m24_argument_order", script)
            .tolerances(1e-9, 1e-9)
            .require_scalars(names),
    );
}

/// `local ++k` needs a macro that exists and holds a number as
/// it is typed.
#[test]
fn wave2d_m24_local_increment_live_parity() {
    let mut script = String::from("clear all\nset obs 3\ngen x = _n\nscalar sc = 4\n");
    let values = " =>  ;; 0 => 1 ;; -2 => -1 ;; 2.5 => 3.5 ;; 1e3 => 1001 ;; 007 => 8 ;; -.5 => .5
9007199254740993 => 9007199254740992 ;; `\" 7 \"' => 8 ;; abc => abc ;; x => x ;; sc => sc ;; . => .
.a => .a ;; 1/3 => 1/3 ;; (3) => (3) ;; 0x1 => 0x1 ;; 2 3 => 2 3 ;; 1,2 => 1,2 ;; _n => _n";
    m21_checks(&mut script, "local k @\nlocal ++k", "`k'", values);
    let commands = "local --k => 4 ;; local ++ k => 6 ;; loc ++k => 6 ;; local ++k 3 => 5
local ++k = 3 => 5 ;; local ++k+1 => 5 ;; local ++k j => 5 ;; local ++ => 5 ;; local ++j => 5
local --j => 5";
    m21_checks(&mut script, "local k 5\n@", "`k'", commands);
    m21_checks(&mut script, "global gl 5\n@", "$gl", "global ++gl => 5");
    // Text with `++` in it expands without an error, and a loop can start from nothing.
    m21_checks(
        &mut script,
        "local k\nlocal z a`@'b",
        "`z'",
        "++k => ab ;; --k => ab",
    );
    let counted =
        "local n\nforvalues i = 1/3 {\ncapture local ++n\nif _rc local n 10\n}\nlocal ++n";
    m21_checks(&mut script, counted, "`n'", " => 13");
    run_m21("wave2d_m24_local_increment", script);
}

/// An opening quote that is never closed takes the rest of the line, and a
/// legend label may have quotes inside.
#[test]
fn wave2d_m24_open_quotes_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 4\ngen x = _n\ngen y = x^2\nsave m24_base, replace\nset obs 5\n\
         replace x = _n\nsave m24_five, replace\n",
    );
    let labels =
        "\"abc def => abc def ;; \"abc // no comment => abc // no comment ;; \"it's => it's
`\"abc => abc ;; \"abc, def => abc, def ;; \" => ";
    m21_checks(
        &mut script,
        "label variable x\nlabel variable x @",
        "`: variable label x'",
        labels,
    );
    m21_checks(
        &mut script,
        "label data\nlabel data @",
        "`: data label'",
        labels,
    );
    let define = "1 \"a\" 2 \"b c => a b c ;; 1 \"a\" 2 \"b, modify => a b, modify ;; 1 \"a => a 2
1`\"a\"' 2`\"b => a b ;; 1 \"a\" 2 `\"b `\"c\"' d => a b `\"c\"' d";
    let drop_l = "capture label drop L\nlabel define L @";
    m21_checks(&mut script, drop_l, "`: label L 1' `: label L 2'", define);
    m21_checks(
        &mut script,
        drop_l,
        "",
        "1 \"a\" 2 \"b\" c ;; 1 a\" ;; 1 \"a\"b\"",
    );
    // The options behind the quote are part of the file name.
    let files = "use m24_base, clear\n@";
    let shown = "`=_N' `=c(k)'";
    let reads = "use \"m24_five => 5 2 ;; merge 1:1 x using \"m24_five => 5 3 ;; use \"m24_five, clear => 4 2
use x\"m24_five\", clear => 4 2 ;; joinby x using `\"m24_five => 4 2";
    m21_checks(&mut script, files, shown, reads);
    let writes = "save \"m24_out, replace => 4 ;; export delimited using \"m24_out, replace => 4";
    m21_checks(
        &mut script,
        "use m24_base, clear\ncapture erase \"m24_out, replace.dta\"\ncapture erase \"m24_out, replace.csv\"\n@",
        "`=_N'",
        writes,
    );
    m21_checks(
        &mut script,
        "confirm file \"@\"",
        "",
        "m24_out, replace.dta ;; m24_out, replace.csv ;; m24_out.dta ;; m24_out.csv",
    );
    let runs = "do \"m24_none.do ;; run \"m24_none ;; include `\"m24_none.do";
    m21_checks(&mut script, "@", "", runs);
    let legend = "twoway (scatter y x) (line y x), nodraw legend(label(1 @))";
    let labels =
        "\"Share of \"x\" firms\" ;; \"\"abc\"\" ;; abc\"def\" ;; \"abc \"x\"\" ;; \"a\"+\"b\"
\"\" ;; \"a\" b ;; \"a\"\" ;; a\" ;; \"a";
    m21_checks(&mut script, legend, "", labels);
    let points = "scatteri 1 2 \"a, nodraw ;; scatteri 1 2 \"a\" 3 4 \"b ;; pci 1 2 3 4 \"a";
    m21_checks(&mut script, "twoway @", "", points);
    // In macro functions the last word gets the one closing quote that is missing.
    let words =
        "a \"b c => b c ;; a `\"b c => b c ;; a `\"b \"c\" d => b \"c\" d ;; a \"b c\" \"d => b c";
    m21_checks(&mut script, "local r : word 2 of @", "`r'", words);
    let lists = "a \"b c => a \"b c\" ;; a `\"b c => a `\"b c\"' ;; a \" => a \"\"";
    let uniq = "local A @\nlocal r : list uniq A";
    m21_checks(&mut script, uniq, "`r'", lists);
    let lists = "c \"a b => \"a b\" c ;; c `\"a => `\"a\"' c";
    let sort = "local A @\nlocal r : list sort A";
    m21_checks(&mut script, sort, "`r'", lists);
    let changes = "\"b\" \"X y => aX yc ;; \"b\" `\"X => aXc ;; `\"b\"' `\"X\" => aX\"c";
    let change = "local A abc\nlocal r : subinstr local A @";
    m21_checks(&mut script, change, "`r'", changes);
    for name in [
        "m24_base.dta",
        "m24_five.dta",
        "m24_out, replace.dta",
        "m24_out, replace.csv",
    ] {
        script += &format!("capture erase \"{name}\"\n");
    }
    let checks = script.matches("scalar ok_").count();
    let names = (0..checks).flat_map(|i| [format!("rc_{i}"), format!("ok_{i}")]);
    run_wave2d(
        &DiffCase::new("wave2d_m24_open_quotes", script)
            .tolerances(1e-9, 1e-9)
            .allow_missing_script("m24_none.do")
            .require_scalars(names.map(|name| scalar_key::scalar(&name))),
    );

    // Scripts compared with Stata may not write do-files, so an existing one is run here only.
    let dir = std::env::temp_dir().join(format!("wave2d_m24_{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("folder");
    std::fs::write(dir.join("m24 run.do"), "scalar ran = ran + 1\n").expect("do-file");
    let mut session = rustata_kernel::StataSession::new(dir.clone());
    let runs =
        "scalar ran = 0\ndo \"m24 run.do\nrun \"m24 run\ninclude `\"m24 run.do\nassert ran == 3";
    let result = session.run_script(runs);
    std::fs::remove_dir_all(&dir).expect("clean up");
    result.expect("open quotes around file names");
}

/// `bitesti` and `bitest`, with ties, counts at the mean, no
/// opposite tail, proportions for counts, and tables too large to go through.
#[test]
fn wave2d_m24_bitest_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 20\ngen y = mod(_n, 3) == 0\ngen m = cond(_n < 3, ., y)\ngen w = mod(_n, 4)\n\
         gen half = w / 2\ngen two = y + 1\ngen nil = 0\ngen str2 st = \"a\"\nscalar pr = .4\nscalar cnt = 12\n",
    );
    let tables = "bitesti 10 3 .5 ;; bitesti 10 5 .5 ;; bitesti 11 5 .5 ;; bitesti 10 0 .5 ;; bitesti 10 10 .5
bitesti 20 14 .5 ;; bitesti 15 4 .4 ;; bitesti 15 9 .4 ;; bitesti 8 5 .3 ;; bitesti 5 3 1/7
bitesti 9 0 .1 ;; bitesti 9 1 .1 ;; bitesti 19 12 3/5 ;; bitesti 38 13 1/3 ;; bitesti 2499 500 .2
bitesti 10 3 .3 ;; bitesti 90 9 .1 ;; bitesti 100 29 .29 ;; bitesti 100 7 .07 ;; bitesti 100 57 .57
bitesti 1 0 .3 ;; bitesti 1 1 .3 ;; bitesti 200 80 .49999999 ;; bitesti 200 120 .4999999
bitesti 1000 .4 .38 ;; bitesti 10 .35 .5 ;; bitesti 10 1.0001 .5 ;; bitesti 3 .5 .5
bitesti 2000000000 1000050000 .5 ;; bitesti 1e9 300030000 .3 ;; bitesti 1000 0 .38 ;; bitesti 50 46 .02
bitesti \"10 3 .5\" ;; bitesti 5+5 sqrt(9) (1/2) ;; bitesti cnt 3 pr ;; bitesti _N 7 y[3]/3
bitest y == .4 ;; bitest y=.4 ;; bitest m == pr ;; bitest y == 1/3 [fw=w] ;; bitest y == .4 if w in 3/15
bitest y == .4 [fweight=w] if _n > 4 ;; bitest nil == .4 ;; bitest y* == .2
bitesti 20000000 10000001 .50000009 ;; bitesti 20000001 9999999 .49999991 ;; bitesti 20000000 10000000 .49999991";
    for command in tables.split('\n').flat_map(|l| l.split(" ;; ")) {
        script += &format!(
            "{command}, detail\nmatrix T = nullmat(T) \\ (r(N), r(P_p), r(k), r(p_l), r(p_u), r(p), \
             r(k_opp), r(P_k), r(P_oppk), r(k_nopp), r(P_noppk))\n"
        );
    }
    let shown = "`r(N)' `r(k)' `r(P_k)' `r(k_nopp)'";
    m21_checks(
        &mut script,
        "@",
        shown,
        "bitesti 10 3 .5 => 10 3   ;; bitest y == .5 => 20 6  ",
    );
    // Every error clears `r()`.
    let refused = "bitesti ;; bitesti 10 3 ;; bitesti 10 3 = .5 ;; bitesti 10 3 == .5 ;; bitesti 10 3 .5 1
bitesti 10 3 .5 if y ;; bitesti 10 3 .5 [fw=2] ;; bitesti 10 3 .5, foo ;; bitesti 10 3 .5, level(90)
bitesti 10.5 3 .5 ;; bitesti . 3 .5 ;; bitesti -10 3 .5 ;; bitesti 0 0 .5 ;; bitesti 10 -1 .5 ;; bitesti 10 11 .5
bitesti 10 1.5 .5 ;; bitesti 10 . .5 ;; bitesti 10 3 0 ;; bitesti 10 3 1 ;; bitesti 10 3 1.2 ;; bitesti 10 3 .
bitesti 10 3 \"a\"+\"b\" ;; bitesti nosuch 3 .5 ;; bitest ;; bitest y .4 ;; bitest y == ;; bitest == .4
bitest y w == .4 ;; bitest nosuch == .4 ;; bitest st == .4 ;; bitest two == .4 ;; bitest y == 0 ;; bitest y == .
bitest y == st ;; bitest y == .4 if w == 9 ;; bitest y == .4 [aw=w] ;; bitest y == .4 [pw=w]
bitest y == .4 [fw=half] ;; bitest y == .4, foo ;; bitest m == .4 [fw=w-5*(_n<3)] ;; bitest m == .4 [fw=w+(_n<3)/2]
bitest two == .4 [fw=w-1] ;; bitest y == 2 [fw=half] ;; bitest y == .5 [fw=1e16]";
    m21_checks(&mut script, "bitesti 4 2 .5\n@", "`r(N)'", refused);
    let checks = script.matches("scalar ok_").count();
    let names = (0..checks).flat_map(|i| [format!("rc_{i}"), format!("ok_{i}")]);
    run_wave2d(
        &DiffCase::new("wave2d_m24_bitest", script)
            .tolerances(1e-9, 1e-9)
            .require_scalars(names.map(|name| scalar_key::scalar(&name)))
            .require_matrices(["T"]),
    );
}

/// `test` and `lincom` drop the quotes around a word, a name in brackets and
/// a name behind an equation. A quote inside a word or in parentheses is a string, r(109).
#[test]
fn wave2d_m25_quoted_coefficient_names_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 60\ngen x = mod(_n * 7, 11) + _n / 30\ngen z = mod(_n * 5, 13) - _n / 50\n\
         gen w = mod(_n * 3, 7)\ngen g = mod(_n, 3) + 1\ngen y = 2 * x - z + .3 * w + g + mod(_n * 17, 9) / 3\n\
         gen y2 = x + 2 * z - w + mod(_n * 19, 5)\nscalar cnt = 3\n",
    );
    let tests = "\"x\" ;; \"x\" \"z\" ;; \"x z\" ;; \"x\" z ;; x \"z\" w ;; \"x\"\"z\" ;; \"x\"z ;; \"x\"  \"z\"
\"x\" = \"z\" ;; \"x\" = z ;; x = \"z\" ;; \"x\"=z ;; \"x\"= \"z\" ;; \"x = z\" ;; \"x=z\" ;; \"x\" = 0 ;; \"x = 0\"
\"x\" = \"0\" ;; \"x\"=.5 ;; \"x\" = -0.5 ;; \"x\" + \"z\" = 1 ;; \"x\" + \"z\"=1 ;; \"x + z = 1\" ;; \"2*x\"=1 ;; \"x-z\"=0
\"x\"*2=1 ;; \"x\" = \"z\" = \"w\" ;; \"x\" == \"z\" ;; \"x\"== z ;; \"x\" - \"z\" = 0 ;; \"_b[x]\" = \"_b[z]\" ;; \"_cons\"
_b[\"x\"] = 0 ;; _b[\"x\"]=_b[\"z\"] ;; _b[ \"x\" ] = 0
_b[`\"x\"'] = 0 ;; `\"x\"' ;; `\"x\"' `\"z\"' ;; `\"x\"' = `\"z\"' ;; `\"x = z\"' ;; \"x ;; x \"z ;; \"x\" = \"z ;; \"x = z";
    let factors = "\"2.g\" ;; \"2.g\" \"3.g\" ;; \"1.g\" \"2.g\" \"3.g\" ;; \"2.g\" = \"3.g\" ;; \"2.g\"=3.g ;; \"2.g#c.x\"
\"2.g#c.x\" \"3.g#c.x\" ;; _b[\"2.g\"] = 0 ;; _b[\"2.g#c.x\"] = _b[\"3.g#c.x\"]";
    // `x` is the first name of both equations. Stata reads `[y]"z"` without `=` as that one.
    let equations = "\"x\" ;; \"w\" ;; \"x\" \"w\" ;; \"x\" = \"w\" ;; \"x\" = 0 ;; [\"y2\"]w ;; \"[y2]w\" ;; [\"y2\"]\"w\" = 0 ;; [y]\"z\"=0
[\"y\"]x = [\"y2\"]w ;; [y]\"z\" = [y2]\"x\" ;; [\"y\"]\"z\"=[\"y2\"]\"w\" ;; \"[y]z = [y2]w\" ;; \"[y]z\" = \"[y2]x\" ;; \"z\" = [y2]\"w\"
[\"y\"] ;; \"[y2]\" ;; [\"y2\"]: w ;; [y2]: \"w\" ;; [y]: \"z\" \"_cons\" ;; [\"y2\"]: \"w x\" ;; [y=y2]: \"x\" ;; [y=y2]: \"_cons\" \"x\"
\"[y]z\" \"[y2]w\" ;; [\"y\"]z [\"y2\"]w ;; _b[\"y:z\"] = _b[\"y2:w\"]
[\"y\"]_b[z] = [\"y2\"]_b[\"w\"] ;; [y]\"z\"+[y2]\"w\" = 1 ;; 2*[y]\"z\" = 1";
    let sums = "\"x\" ;; \"x + z\" ;; \"x\" + \"z\" ;; \"x\" - \"z\" ;; \"x\" + z ;; x + \"z\" ;; \"x\"+z ;; \"x\"+ \"z\" ;; \"2\"*x
\"(x + z)/2\" ;; \"x\" - \"z\" - \"w\" ;; \"x\" * 2 ;; \"x\"/2 ;; 2 * \"x\" ;; 2 * x + \"z\" ;; \"x-z\"*2 ;; \"2*x\"+z ;; \"x+\"z
\"x\" \"+\" \"z\" ;; \"x\" \"+z\" ;; \"x + \" \"z\" ;; \" x + z \" ;; \"-x\" ;; - \"x\" ;; \"x\"\"+\"\"z\" ;; \"x + 1\" ;; \"x\" + 3
\"_b[x]\" + \"_b[z]\" ;; \"_b[x]\"-_b[z] ;; \"_cons\" ;; \"scalar(cnt)*x\" ;; \"x\" + scalar(cnt) ;; \"x\" + \"cnt\"
_b[\"x\"] ;; _b[\"x\"]-_b[\"z\"] ;; (_b[\"x\"]-_b[\"z\"])/2 ;; 2*_b[\"x\"] ;; _coef[\"x\"] ;; _b[\"x\" ]+z ;; `\"x + z\"'
`\"x\"' + `\"z\"' ;; \"x ;; \"x\" + \"z ;; \"x + z ;; \"x\", level(90) ;; \"x + z\", level(90)";
    let factor_sums = "\"2.g\" ;; \"2.g\" + \"3.g\" ;; \"2.g\" - 3.g ;; \"2.g + 2.g#c.x*3\" ;; \"2.g#c.x\" + \"x\"
_b[\"2.g\"] ;; _b[\"2.g\"]+_b[\"2.g#c.x\"]";
    let equation_sums = "\"x\" ;; \"w\" ;; [\"y\"]z ;; [\"y\"]z - [\"y2\"]w ;; [y]\"z\" - [y2]\"w\" ;; [\"y\"]\"z\"-[\"y2\"]\"w\"
\"[y]z - [y2]w\" ;; \"[y]z\" - \"[y2]w\" ;; [\"y2\"]_b[\"w\"] ;; _b[\"y:z\"] - _b[\"y2:w\"] ;; _b[\"y2\":\"w\"] ;; [`\"y\"']z
([y]\"z\"+[y2]\"w\")/2 ;; 2*[y2]\"w\" ;; [ \"y\" ]z ;; [\"y\"]\"_cons\" ;; [\"y\"]\"z\" + \"w\" ;; [y2]\"w\"*2 ;; \"x\"-[y2]\"w\"";
    let stats = "cond(missing(r(F)), r(chi2), r(F)), r(p), r(df)";
    for (model, command, cases, stats) in [
        ("regress y x z w", "test", tests, stats),
        ("regress y x i.g c.x#i.g", "test", factors, stats),
        ("sureg (y x z) (y2 x w)", "test", equations, stats),
        (
            "regress y x z w",
            "lincom",
            sums,
            "r(estimate), r(se), r(level)",
        ),
        (
            "regress y x i.g c.x#i.g",
            "lincom",
            factor_sums,
            "r(estimate), r(se), r(level)",
        ),
        (
            "sureg (y x z) (y2 x w)",
            "lincom",
            equation_sums,
            "r(estimate), r(se), r(level)",
        ),
    ] {
        script += &format!("{model}\n");
        for case in cases.split('\n').flat_map(|line| line.split(" ;; ")) {
            script += &format!("{command} {case}\nmatrix T = nullmat(T) \\ ({stats})\n");
        }
    }
    script += "regress y x z w\n";
    let refused = "test \"x\"=\"z\" ;; test x=\"z\" ;; test \"x\"+\"z\"=1 ;; test 2*\"x\"=1 ;; test (\"x\" = \"z\") ;; test (x = \"z\")
test (\"x\") = (\"z\") ;; test \"nosuch\" ;; test _b[\"nosuch\"] = 0
lincom \"x\"+\"z\" ;; lincom x+\"z\" ;; lincom \"x\"-\"z\" ;; lincom (\"x\") ;; lincom (\"x\" + \"z\") ;; lincom ( \"x\" + \"z\" ) / 2
lincom (\"x + z\")/2 ;; lincom 2*\"x\" ;; lincom -\"x\" ;; lincom \"x\"+\"z\", level(90) ;; lincom \"\" ;; lincom \"nosuch\"
lincom \"x = 1\" ;; lincom \"_b[x]\"+\"_b[z]\" ;; test _b[\" x \"] = 0 ;; lincom _b[\" x \"] ;; test _b[\"x] = 0
test [\" #1 \"]x = 0 ;; test [\"#1\"z]x = 0 ;; lincom [\"#1\"\"z\"]x ;; lincom [\" #1 \"]_b[x] ;; lincom [\"\"]x
test \"2\" ;; test \"x\" 2 ;; test \"x\" + z ;; test \"x-z\" ;; test _b[\"x\"] ;; test \"x\" _b[z]";
    m21_checks(&mut script, "@", "", refused);
    let checks = script.matches("scalar ok_").count();
    let names = (0..checks).flat_map(|i| [format!("rc_{i}"), format!("ok_{i}")]);
    run_wave2d(
        &DiffCase::new("wave2d_m25_quoted_coefficient_names", script)
            .tolerances(1e-8, 1e-8)
            .require_scalars(names.map(|name| scalar_key::scalar(&name)))
            .require_matrices(["T"]),
    );
}

/// `_b["x"]`, `_se["x"]`, `_b["eq:x"]` and `["eq"]_b[x]` in expressions,
/// `nlcom`, `predictnl` and `margins`. A subscript of a matrix keeps its quotes.
#[test]
fn wave2d_m25_quoted_names_in_expressions_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 60\ngen x = mod(_n * 7, 11) + _n / 30\ngen z = mod(_n * 5, 13) - _n / 50\n\
         gen g = mod(_n, 3) + 1\ngen y = 2 * x - z + g + mod(_n * 17, 9) / 3\ngen y2 = x + 2 * z + mod(_n * 19, 5)\n\
         matrix M = (1.5, 2)\nmatrix colnames M = c1 c2\n\
         program mixed, eclass\nmatrix B = (1.25, 2.5, 3, 4.5)\nmatrix V = diag((.04, .09, .16, .25))\n\
         matrix colnames B = `0'\nmatrix colnames V = `0'\nmatrix rownames V = `0'\nereturn post B V\nend\n",
    );
    let single = "_b[\"x\"] ;; _se[\"x\"] ;; _coef[\"x\"] ;; _b[\"2.g\"] ;; _se[\"2.g\"] ;; _b[\"_cons\"] ;; _b[ \"x\" ]
_b[`\"x\"'] ;; _b[\"x\"] + _b[\"z\"]*2 ;; _b[\"x\"] == _b[x] ;; _b[\"nosuch\"] ;; _b[\" x \"] ;; _b[\"X\"]
_b[`\"\"x\"\"'] ;; _b[] ;; [\"y\"]_b[x] ;; _b[\"y:x\"] ;; M[1, \"c2\"] ;; [\"_\"]_b[x] ;; [_]_b[\"x\"] ;; _b[\"_:x\"]
_b[\"_\":\"x\"] ;; [\"_\"]_se[x]";
    let multiple = "_b[\"x\"] ;; [\"y2\"]_b[x] ;; [\"y2\"]_se[\"x\"] ;; _b[\"y2:x\"] ;; _b[\"y2\":\"x\"] ;; _b[y2:\"x\"]
[\"nosuch\"]_b[x] ;; [\"#2\"]_b[x] ;; [\"y2\"]_b[nosuch] ;; [\"y2\"]_b[\"nosuch\"] ;; [\"_\"]_b[x] ;; _b[\"_:x\"]
[\" y2 \"]_b[x] ;; [\"y2\"z]_b[x] ;; [\"y2\"\"z\"]_b[x] ;; [\"\"]_b[x] ;; _b[\"y2:nosuch\"]";
    // An equation without a name beside named ones: `_` and its number look in all equations.
    let mixed = "[\"_\"]_b[x] ;; _b[\"_:x\"] ;; _b[\"_\":x] ;; _b[_:\"x\"] ;; [\"_\"]_se[x] ;; _se[\"_:x\"] ;; [\"_\"]_b[\"z\"]
[\"_\"]_b[w] ;; [\"#2\"]_b[x] ;; [\"#1\"]_b[\"x\"] ;; [\"eq1\"]_b[x] ;; [\"eq1\"]_b[z] ;; _b[\"x\"] ;; [\"_\"]_b[no]";
    for (model, cases) in [
        ("regress y x z i.g", single),
        ("sureg (y x z) (y2 x z)", multiple),
        ("mixed eq1:x _:x _:z eq2:w", mixed),
        ("mixed _:x eq1:x eq1:z _:w", mixed),
    ] {
        script += &format!("{model}\n");
        for case in cases.split('\n').flat_map(|line| line.split(" ;; ")) {
            let name = script.matches("scalar rc_").count();
            script += &format!(
                "scalar v = -9\ncapture scalar v = {case}\nscalar rc_{name} = _rc\nscalar ok_{name} = v\n\
                 capture drop t\ncapture gen double t = {case}\nmatrix G = nullmat(G) \\ (_rc)\n"
            );
        }
    }
    script += "regress y x z i.g\n";
    for (command, stats) in [
        ("nlcom _b[\"x\"]/_b[\"z\"]", "el(r(b),1,1), el(r(V),1,1)"),
        (
            "nlcom (a: _b[\"x\"]) (b: _b[\"2.g\"]*2)",
            "el(r(b),1,2), el(r(V),1,2)",
        ),
        (
            "margins, expression(_b[\"x\"]*x)",
            "el(r(b),1,1), el(r(V),1,1)",
        ),
        ("predictnl double p = _b[\"x\"]*x, se(q)", "p[2], q[2]"),
    ] {
        script += &format!("{command}\nmatrix T = nullmat(T) \\ ({stats})\n");
    }
    let checks = script.matches("scalar rc_").count();
    let names = (0..checks).flat_map(|i| [format!("rc_{i}"), format!("ok_{i}")]);
    run_wave2d(
        &DiffCase::new("wave2d_m25_quoted_names_in_expressions", script)
            .tolerances(1e-7, 1e-7)
            .require_scalars(names.map(|name| scalar_key::scalar(&name)))
            .require_matrices(["T", "G"]),
    );
}

/// A code twice in one `label define` takes the last text, an
/// empty text takes away the text of a code, and only a code that had one before the command is r(180).
#[test]
fn wave2d_m25_label_define_repeated_code_live_parity() {
    let mut script = String::from("clear all\nset obs 4\ngen q = cond(_n < 4, _n, .a)\n");
    // The texts of 1, 2, 3 and .a and the number of codes afterwards.
    let cases = "l 1 \"a\" 1 \"b\" => b,,,,1 ;; l 1 \"a\" 2 \"b\" 1 \"c\" => c,b,,,2 ;; l 1 \"\" 1 \"b\" => b,,,,1
l 1 \"a\" 1 \"\" => ,,,,0 ;; l 1 \"a\" 1 \"\" 1 \"b\" => b,,,,1 ;; l 1 \"\" => ,,,,1 ;; l 1 \"\" 1 \"\" => ,,,,0 ;; l 1 \"\", modify => ,,,,1
l 1 \"a\" 1 \"b\", add => b,,,,1 ;; l 1 \"a\" 1 \"b\", replace => b,,,,1 ;; l 1 \"a\" 1 \"b\", modify => b,,,,1
l 1 \"a\" 01 \"b\" => b,,,,1 ;; l -1 \"a\" 1 \"c\" -1 \"b\" => c,,,,2 ;; l .a \"a\" 1 \"x\" .a \"b\" => x,,,b,2 ;; l .a \"a\" .b \"\" .a \"c\" => ,,,c,2
o 3 \"a\" 3 \"b\", add => one,two,b,,3 ;; o 3 \"a\" 3 \"b\", modify => one,two,b,,3 ;; o 3 \"\" 3 \"c\", add => one,two,c,,3
o 3 \"a\" 1 \"b\", add => one,two,,,2 ;; o 3 \"a\" 3 \"b\" 1 \"c\", add => one,two,,,2 ;; o 1 \"a\" 1 \"b\", add => one,two,,,2
o 1 \"\", add => ,two,,,1 ;; o 3 \"c\" 1 \"\", add => ,two,c,,2 ;; o 1 \"\" 1 \"x\", add => one,two,,,2 ;; o 1 \"\" 1 \"\", add => ,two,,,2
o 3 \"\", modify => one,two,,,3 ;; o 1 \"\", modify => ,two,,,1 ;; o 1 \"\" 2 \"\", modify => ,,,,0 ;; o 1 \"x\" 1 \"\", modify => ,two,,,1
o 1 \"a\" 1 \"b\", modify => b,two,,,2 ;; o 1 \"a\" 1 \"b\" => one,two,,,2 ;; o 1 \"a\" 1 \"b\", replace => b,,,,1 ;; o 3 \"c\" 3 \"\", replace => ,,,,0
o 1 \"x\", add replace => one,two,,,2 ;; o 1 \"x\", modify replace => one,two,,,2 ;; o 1 \"x\", add modify => x,two,,,2";
    for (i, case) in cases
        .split('\n')
        .flat_map(|line| line.split(" ;; "))
        .enumerate()
    {
        let (define, expected) = case.split_once(" => ").expect("texts of the codes");
        let label = &define[..1];
        script += &format!(
            "label values q\nlabel drop _all\nlabel define o 1 \"one\" 2 \"two\"\ncapture label define {define}\n\
             scalar rc_{i} = _rc\nlabel list {label}\nlocal k = r(k)\nlabel values q {label}\ncapture drop dq\n\
             decode q, gen(dq)\n\
             scalar ok_{i} = dq[1] + \",\" + dq[2] + \",\" + dq[3] + \",\" + dq[4] + \",`k'\" == \"{expected}\"\n"
        );
    }
    run_m21("wave2d_m25_label_define_repeated_code", script);
}

/// `"text":label` is the code of a text in a value label, everywhere an
/// expression stands.
#[test]
fn wave2d_m26_label_literals_live_parity() {
    let mut script = String::from(
        r#"clear all
set obs 6
gen x = _n
gen byte f = mod(_n, 3)
gen str5 s = "yes"
label define yn 0 "no" 1 "yes" 2 "Yes" 3 "a b" 4 " lead" 7 "trail " .a "refused" .z "zed" 5 "yes" -1 "minus"
label define dup 9 "d" 3 "d" -4 "e" 6 "e" .b "g" 2 "g" .c "h" 8 "k:l, m)"
label define big 2147483620 "big" -2147483647 "low"
label define q 1 `"say "hi""' 2 "it's" 3 "é"
label define f 8 "yes"
label define _under 4 "yes"
label define é 6 "yes"
label values f yn
matrix A = (1, 2 \ 3, 4)
scalar ss = "yes"
"#,
    );
    let cases = r#""yes":yn ;; `"yes"':yn ;; "yes" :yn ;; "yes": yn ;; "yes"  :  yn ;; ("yes" : yn) ;; ( "yes": yn ) ;; "YES":yn
"Yes":yn ;; "yes":YN ;; "nosuch":yn ;; "yes":nosuch ;; "refused":yn ;; "zed":yn ;; -"minus":yn ;; "yes":yn+1 ;; 1 + "yes":yn
-"yes":yn ;; "Yes":yn*3 ;; "Yes":yn^3 ;; 3^"Yes":yn ;; "Yes":yn/4 ;; !"yes":yn ;; "yes":yn=="yes":yn
1=="yes":yn ;; "yes":yn<2 & "no":yn==0 ;; "yes":yn|0 ;; "":yn ;; "a b":yn ;; "a  b":yn ;; " lead":yn ;; "lead":yn ;; "trail ":yn
"trail":yn ;; "yes":f ;; "yes":x ;; "yes":_under ;; "yes":é ;; x:yn ;; 1:yn ;; s:yn ;; ss:yn ;; "yes": ;; :yn
"yes":yn 1 ;; "yes":yn yn ;; "y"+"es":yn ;; "yes":yn + "a" ;; "yes":yn == "yes" ;; "d":dup ;; "e":dup ;; "g":dup ;; "h":dup
"k:l, m)":dup ;; "big":big ;; "low":big ;; "big":big+1 ;; `"say "hi""':q ;; "it's":q ;; "é":q ;; "É":q ;; cond("yes":yn==1, 5, 6)
cond(1,"yes" : yn,6) ;; max("yes":yn, "Yes":yn, "a b":yn) ;; inlist(2, "yes":yn, "Yes":yn) ;; missing("refused":yn)
mi("yes":nosuch) ;; strlen("yes":yn) ;; abs("minus":yn) ;; x["Yes":yn] ;; x["Yes":yn+1] ;; x[_n-"yes":yn] ;; A["yes":yn, 2]
el(A, "yes":yn, "Yes":yn) ;; ("yes":yn+"Yes":yn)*2 ;; "yes":yn >= "refused":yn ;; "yes":yn != . ;; sum("yes":yn) ;; _n + "yes":yn
ss=="yes":yn ;; s=="yes":yn ;; .a == "refused":yn ;; f == "Yes":yn | x == 6 ;; ( x == "Yes" : yn )
x > "yes":yn & x < "refused":yn ;; !("yes":yn == x) ;; "nosuch":yn == . ;; x == "nosuch":yn ;; x < "nosuch":yn"#;
    let cases = cases.split('\n').flat_map(|line| line.split(" ;; "));
    let mut names = Vec::new();
    for (i, case) in cases.enumerate() {
        script += &format!(
            "scalar v = -9\ncapture scalar v = {case}\nscalar c_{i} = string(_rc)\ncapture scalar v = string(v, \"%21.0g\")\n\
             scalar c_{i} = c_{i} + \" \" + v\ncapture drop t\ncapture gen double t = {case}\nscalar c_{i} = c_{i} + \" \" + string(_rc)\n\
             capture scalar c_{i} = c_{i} + \" \" + string(t[2], \"%21.0g\") + \" \" + string(t[6], \"%21.0g\")\n\
             capture count if {case}\nscalar c_{i} = c_{i} + \" \" + string(_rc) + \" \" + cond(_rc, \"\", string(r(N)))\n"
        );
        names.push(format!("scalar(c_{i})"));
    }
    run_wave2d(&DiffCase::new("wave2d_m26_label_literals", script).require_scalars(names));
}

/// Label literals inside commands, prefixes, blocks, macros and programs.
/// A `use ... if` reads them before the file's labels are there.
#[test]
fn wave2d_m26_label_literals_in_commands_live_parity() {
    let mut script = String::from(
        r#"clear all
program pif, rclass
syntax varlist [if] [in]
marksample touse
count if `touse'
return scalar N = r(N)
end
program pgen
gen z = `0'
end
program pcolon
_on_colon_parse `0'
`s(after)'
end
"#,
    );
    let cases = r#"replace x = 9 if f=="yes":yn ;; keep if f == "yes" : yn ;; drop if f=="yes":yn | f=="a b":yn
su x if f=="Yes":yn [aw=g], detail ;; count if f=="yes":yn in 1/5 ;; count in 1/5 if f!="yes":yn ;; count if "no":yn
count if s=="yes":yn ;; tab f g if f!="no":yn, chi2 ;; regress x g if f=="yes":yn | f=="no":yn
replace s = "yes":yn ;; replace f = "refused":yn if f=="no":yn ;; gen z = L.f=="yes":yn ;; egen z = total(f=="yes":yn), by(g)
egen z = mean(cond(f=="yes":yn, x, .)) ;; bysort f (x): gen z = x[1] if f=="yes":yn ;; quietly bysort g: replace x = 0 if f=="yes":yn
capture noisily: count if f=="yes":yn ;; version 10: gen z = "yes":yn ;; if "yes":yn==1 gen z = 3 ;; if f[1]=="yes":yn{~gen z = 5~}
if f[1]=="no":yn {~gen z = 5~}~else if f[1]=="yes":yn gen z = 6 ;; local i 0~while `i' < "a b":yn {~local ++i~gen z`i' = 1~}
gen z = `="Yes":yn+1' ;; forvalues i = 1/`="Yes":yn' {~gen z`i' = 1~} ;; foreach l in yes no {~count if f=="`l'":yn~gen z`l' = r(N)~}
local l : value label f~count if f=="yes":`l' ;; count if f=="`: label yn 1'":yn ;; local a = "yes":yn~gen z = `a'
local a : display ("yes":yn)~gen z = `a'
collapse (sum) x if f!="yes":yn, by(g)~count ;; assert f!="yes":yn ;; assert f=="yes":yn if x==1 ;; pif x if f == "yes" : yn in 1/5
pgen "yes":yn + 1 if x>2 ;; mark z if f=="yes":yn ;; expand 1+(f=="yes":yn) ;; label drop yn~count if f=="yes":yn
label define yn 1 "oui", modify~count if f=="oui":yn ;; label values f~count if f=="yes":yn ;; drop _all~set obs 2~gen z = "yes":yn
frame create o~frame o: set obs 2~frame o: gen x = "yes":yn~frame o: su x ;; count if x=="a, b":w ;; count if x=="x if y":w
count if x=="in 1":w in 1/3 ;; su x if x>"[aw=x]":w [aw=g] ;; count if x=="using z":w ;; count if x=="a(b":w ;; gen z = "p = q":w
egen z = total(x=="a, b":w | x=="a(b":w) ;; label define r 5 "caf`=char(233)'"~gen z = "caf`=char(233)'":r
capture statsby m=r(mean), by(g) clear: su x if f=="yes":yn~gen z = _rc~count ;; statsby m=r(mean), by(g) clear: su x if s!="a:b"
use m26_labels if f=="yes":yn, clear ;; use m26_labels if f!="yes":yn, clear ;; use m26_labels if f=="yes":yn | x == 2, clear
use x f if f=="yes":yn using m26_labels, clear ;; use m26_labels if "yes":yn == ., clear
clear~set obs 3~gen x = _n~save m26_plain, replace~use m26_plain if c(changed) == 0, clear ;; statsby z=r(mean), by(g) clear: su x if (f=="yes":yn)
statsby z=r(mean), by(g) clear: su x if inlist(f, "yes":yn, 3) ;; statsby z=r(mean), by(g) clear: pcolon "tag": su x
statsby z=r(mean), by(g) clear: pcolon tag: su x if f=="yes":yn ;; statsby z=r(mean), by(g) clear: pcolon x if s=="yes": su x
forvalues i = 1/3 {~label define yn `i' "yes", replace~replace x = x + 10 * "yes":yn if t > "yes":yn~}
forvalues i = 1/3 {~label define yn `i' "yes", replace~su x if x >= "yes":yn, meanonly~}
forvalues i = 1/3 {~label define yn 1 "no" 2 "no" 3 "no" `i' "yes", modify~foreach v in x t {~replace `v' = `v' + "yes":yn~}~}
forvalues i = 1/3 {~if `i' == 3 label drop yn~replace x = cond("yes":yn == ., 99, x)~}
frame copy default o~frame o: label define yn 5 "yes", replace~foreach l in default o {~frame change `l'~replace x = 0 if x >= "yes":yn~}~count
preserve~label define yn 8 "yes", replace~forvalues i = 1/2 {~su x if x > "yes":yn~if `i' == 1 restore~}"#;
    let cases = cases.split('\n').flat_map(|line| line.split(" ;; "));
    let mut names = Vec::new();
    for (i, case) in cases.enumerate() {
        script += &format!(
            r#"frame change default
capture frame drop o
clear
set obs 12
gen x = _n
gen byte f = mod(_n, 4)
gen byte g = 1 + mod(_n, 2)
gen t = _n
tsset t
gen str5 s = "yes"
label drop _all
label define yn 0 "no" 1 "yes" 2 "Yes" 3 "a b" .a "refused"
label define w 1 "a, b" 2 "x if y" 3 "in 1" 5 "using z" 6 "p = q" 7 "[aw=x]" 9 "a(b"
label values f yn
save m26_labels, replace
su x in 1/2
capture {{
{}
}}
scalar rc_{i} = _rc
scalar r_{i} = cond(r(N) < ., r(N), -1)
scalar all_{i} = _N
foreach v in x f z z1 z2 zyes {{
capture su `v', meanonly
scalar all_{i} = all_{i} * 3 + cond(_rc, -1, r(sum) + r(N) / 100)
}}
"#,
            case.replace('~', "\n")
        );
        names.extend(["rc", "r", "all"].map(|name| format!("{name}_{i}")));
    }
    let names = names.iter().map(|name| scalar_key::scalar(name));
    run_wave2d(
        &DiffCase::new("wave2d_m26_label_literals_in_commands", script)
            .tolerances(1e-9, 1e-9)
            .require_scalars(names),
    );
}

/// `n` is another word for `m` in the first word of `merge`; both are
/// lowercase only.
#[test]
fn wave2d_m26_merge_n_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 5\ngen k = _n + 1\ngen j = 1\ngen w = 7\nsave m26_v, replace\ngen c = _n\nexpand 3 if k == 4\n\
         save m26_n, replace\nclear\nset obs 5\ngen k = _n\ngen j = 1\ngen w = 10 * _n\nsave m26_u, replace\ngen b = 1\n\
         expand 2 if k < 3\nsave m26_m, replace\n",
    );
    let mut cases = Vec::new();
    let kinds = "1:1 m:1 1:m m:m n:1 1:n n:m m:n n:n N:1 1:N N:N M:1 1:M M:M m:N 1:x x:1 n:2 nn:1 1:nn n:1: n1 m1 n: :n 0:1";
    for kind in kinds.split(' ') {
        for (master, using) in [("u", "v"), ("m", "v"), ("u", "n"), ("m", "n")] {
            cases.push(format!("m26_{master} ;; {kind} k using m26_{using}"));
        }
    }
    let options = "n:1 k j using m26_v ;; \"n:1\" k using m26_v ;; `\"n:1\"' k using m26_v ;; n : 1 k using m26_v ;; n:1k using m26_v
n:1 _n using m26_v ;; 1:n _n using m26_v ;; n:n _n using m26_v ;; n:1 using m26_v ;; n:1 nosuch using m26_v
n:1 b using m26_v ;; n:1 k using m26_v, nogen ;; n:1 k using m26_v, keep(match) ;; n:1 k using m26_v, keep(1 3) gen(b2)
n:1 k using m26_v, assert(3) ;; n:1 k using m26_v, update ;; n:1 k using m26_v, update replace ;; n:1 k using m26_v, keepusing(j)
n:1 k using m26_v, unique ;; n:1 k using m26_v m26_u";
    let options = options.split('\n').flat_map(|line| line.split(" ;; "));
    cases.extend(options.map(|case| format!("m26_m ;; {case}")));
    let mut names = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let (master, line) = case
            .split_once(" ;; ")
            .expect("a file and the rest of the line");
        script += &format!(
            "use {master}, clear\ncapture merge {line}\nscalar c_{i} = string(_rc) + \" \" + string(_N) + \" \" + string(c(k))\n\
             foreach v in k w c b _merge b2 {{\ncapture su `v', meanonly\n\
             scalar c_{i} = c_{i} + \" \" + cond(_rc, \"-\", string(r(sum)) + \"/\" + string(r(N)))\n}}\n"
        );
        names.push(format!("scalar(c_{i})"));
    }
    run_wave2d(&DiffCase::new("wave2d_m26_merge_n", script).require_scalars(names));
}

/// `regress, coeflegend` leaves the results of the usual table.
#[test]
fn wave2d_m26_regress_coeflegend_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 40\ngen x = mod(_n * 7, 11) + _n / 30\ngen z = mod(_n * 5, 13) - _n / 50\ngen z2 = 2 * z\n\
         gen g = mod(_n, 3) + 1\ngen y = 2 * x - z + g + mod(_n * 17, 9) / 3\ngen wt = 1 + mod(_n, 4)\ngen t = _n\ntsset t\n",
    );
    let fits = "y x z, coeflegend ;; y x z, coefl ;; y x z, coef ;; y x z, coeflegen ;; y x z, coeflegends ;; y x z, COEFL
y x z, coeflegend() ;; y x z, coeflegend(1) ;; y x z, coeflegend coefl ;; y x z, beta coeflegend ;; y x z, coeflegend eform(OR)
y x z, notable coeflegend ;; y x z, noheader coeflegend ;; y x z, level(90) coeflegend ;; y x z, coeflegend level(5)
y x z, coeflegend nocons ;; y x z, coeflegend r ;; y x z, cluster(g) coeflegend ;; y x z, vce(hc3) coeflegend
y x z z2, coeflegend ;; y i.g x, coeflegend ;; y ib3.g##c.x, coeflegend ;; y L.x, coeflegend ;; y, coeflegend
y x z if t > 10 [aw=wt], coeflegend ;; y x z in 1/20 [fw=wt], coeflegend ;; y x nosuch, coeflegend ;; y x if t > 99, coeflegend
y x z, beta coeflegend cluster(g)";
    let replays = "regress ;; regress, coeflegend ;; regress, coefl ;; regress, coef ;; regress, coeflegend level(90)
regress, coeflegend beta ;; regress, coeflegend eform(OR) ;; regress, coeflegend notable ;; regress, coeflegend noheader
regress, coeflegend robust ;; regress, coeflegend vce(robust) ;; regress, coeflegend coeflegend ;; quietly regress, coeflegend";
    let list = |text: &'static str| text.split('\n').flat_map(|line| line.split(" ;; "));
    let models = [
        "regress y x z",
        "regress y i.g x, robust",
        "areg y x, absorb(g)",
    ];
    let mut cases: Vec<String> = Vec::new();
    for prefix in ["", "quietly ", "xi: "] {
        let fits = list(fits).take(if prefix.is_empty() { 99 } else { 2 });
        cases.extend(fits.map(|fit| format!("quietly regress z x\n{prefix}regress {fit}")));
    }
    for model in models {
        // Stata refuses `beta` on a replay after `areg`; Rustata does not.
        let replays = list(replays).filter(|r| !model.starts_with("areg") || !r.contains("beta"));
        cases.extend(replays.map(|replay| format!("quietly {model}\n{replay}")));
    }
    cases.extend(
        [
            "logit g x\nregress, coeflegend",
            "ereturn clear\nregress, coeflegend",
        ]
        .map(str::to_string),
    );
    let mut names = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        let (setup, command) = case.split_once('\n').expect("two commands");
        script += &format!(
            "capture {setup}\ncapture noisily {command}\nlocal rc = _rc\nscalar c_{i} = \"`rc' `e(cmdline)'\"\n\
             if !`rc' scalar c_{i} = c_{i} + \" `r(PT_has_legend)' `r(level)'\"\nmatrix R = r(table)\n\
             if `rc' | rowsof(R) != 9 matrix R = J(9, 1, -1)\nlocal names : colnames R\nscalar n_{i} = \"`names'\"\n\
             matrix rownames R = b se t p ll ul df crit eform\nmatrix colnames R = m{i}:c\nmatrix T = nullmat(T), R\n"
        );
        names.extend([format!("scalar(c_{i})"), format!("scalar(n_{i})")]);
    }
    run_wave2d(
        &DiffCase::new("wave2d_m26_regress_coeflegend", script)
            .tolerances(1e-8, 1e-8)
            .require_scalars(names)
            .require_matrices(["T"]),
    );
}

/// The cases of a list with ` ;; ` or a line break between two of them.
fn m27_cases(list: &str) -> impl Iterator<Item = &str> {
    list.split('\n').flat_map(|line| line.split(" ;; "))
}

/// After the first comma, a command's segments alternate between options
/// and qualifiers (`if`, `in`, a weight, `using`); empty ones are skipped.
#[test]
fn wave2d_m27_post_option_qualifiers_live_parity() {
    let mut script = String::from(
        r#"clear all
set obs 60
gen id = ceil(_n / 6)
gen t = mod(_n - 1, 6) + 1
gen g = mod(_n, 3) + 1
gen h = mod(_n, 2)
gen x = mod(_n * 37, 101) / 10
gen z = mod(_n * 53, 97) / 10
gen y = 1 + x - z / 2 + mod(_n * 29, 89) / 20
gen b = y > 3
gen w = 1 + mod(_n, 4)
gen str4 s = "a" + string(g)
save m27_a, replace
keep if t < 4
keep id t x
rename x q
save m27_b, replace
use m27_a, clear
outsheet x y using m27_c.csv, comma replace
outsheet x y using m27_t.txt, replace
regress y x
estimates store A
"#,
    );
    let cases = r#"collapse y, by(g), if b ;; collapse y, by(g), [aw=w] ;; collapse (mean) y (sum) q=x, by(g), if b [aw=w], fast
collapse (mean) y, by(g), in 1/30 if b ;; collapse y, by(g),, cw ;; collapse y if h, by(g), in 1/30 ;; collapse y if h, by(g), if b
collapse y, by(g), fast ;; collapse y, by(g), if b, fast, if h ;; collapse y, by(g), [aw=w], fast, [aw=w] ;; collapse y, , by(g)
regress y x, robust, if~b ;; regress y x, robust, [aw=w]if~b ;; regress y x, robust, level(90)
contract g h, freq(q), if b ;; egen q = mean(y), by(g), if b ;; egen q = mean(y), by(g), if b in 1/30 ;; egen q = mean(y), by(g), by(h)
recode g (1=2), gen(q), if b ;; recode g (1=2), gen(q), test ;; replace x = 5, nopromote, if b ;; replace x = 5,, if b
replace x = max(y, 5),, if b ;; gen q = x + y,, if b ;; expand 2, gen(q), if b ;; encode s, gen(q), if b ;; mkmat x y, matrix(M), if b
duplicates drop g h, force, if b ;; duplicates report g, , if b ;; duplicates tag g h, gen(q), if b ;; codebook x, compact, if b
_pctile x, nq(4), if b ;; _pctile x, nq(4), [aw=w] ;; assert y > 3, fast, if b ;; bsqreg y x, reps(2), if b
stset t, failure(b), if h ;; stset t, failure(b),, id(id) ;; stset t, failure(b), [pw=w] ;; svyset id, strata(h), [pw=w]
svyset id^svy: mean y, over(g), if b ;; svyset id^svy: regress y x, level(90), if b ;; svyset id^svy, subpop(b): mean y, over(g)
sureg (y x) (z x), corr, if b ;; sureg (y x) (z x), corr, small
use m27_a, clear, if b ;; use m27_a, clear, in 1/10 ;; use x y, clear, using m27_a ;; use x y, clear, using m27_a, nolabel ;; use m27_a, clear, nolabel
merge 1:1 id t, nogenerate, using m27_b ;; merge 1:1 id t, nogenerate, using m27_b, keep(match) ;; merge 1:1 id t using m27_b, nogenerate,, keep(match)
merge 1:1 id t using m27_b, nogenerate, keep(match) ;; joinby id, unmatched(both), using m27_b ;; joinby id t using m27_b,, unmatched(both)
insheet, clear, using m27_t.txt ;; import delimited, clear, using m27_c.csv ;; import delimited using m27_c.csv, clear, varnames(1)
export delimited x y, replace, using m27_d.csv^import delimited using m27_d.csv, clear ;; export delimited x y using m27_d.csv, replace, if b^import delimited using m27_d.csv, clear
outfile x y using m27_e.raw, replace, if b^infile x y using m27_e.raw, clear
save m27_f, replace, orphans ;; reshape wide x y z b w g h s, i(id),, j(t) ;; reshape wide x y z b w g h s, i(id), j(t)
kdensity x, nograph, if b ;; kdensity x, nograph gen(q z2), [aw=w] ;; kdensity x, nograph, normal ;; tostring x, gen(q),, force ;; tostring x, gen(q), force
split s, parse(a),, gen(q) ;; destring s, gen(q),, force ;; gsort g -x, mfirst, ;; tsset id t,, yearly ;; xtset id t, yearly, delta(1)
summarize y, detail, if s != "a||1" ;; tabulate g if s != "a||1", nolabel,, missing ;; list y if s == "a:1", noobs,, clean
replace x = 9, nopromote, if s != "a||1" ;; svyset id^svy: mean y, over(g), if s != "a: 1 || 2" ;; collapse y, by(g), if s != "a:1"
version 7: estimates local q a b, c, if d > 0^matrix q = e(b)^gen q = length("`e(q)'") if "`e(q)'" == "a b, c, if d > 0"
version 7: estimates local q a, b,^gen q = length("`e(q)'") ;; version 7: estimates local q a, b, c^gen q = length("`e(q)'")
graph bar y, over(g), if b ;; graph bar y, over(g), [aw=w], title(a) ;; graph bar y, over(g), title(a) ;; graph hbox y, over(g), if b
graph pie y, over(g), if b ;; graph matrix x y, half, if b ;; xtset id t^xtline y, overlay, if b
graph bar y^graph export m27_g.svg,, replace ;; graph bar y^graph export m27_g.svg, replace,, as(svg) ;; graph bar y^graph save m27_g.gph, , replace
graph bar y^graph export m27_g.svg, replace, as(svg) ;; graph bar y^graph save m27_g.gph, replace, asis"#;
    let mut names = Vec::new();
    for (i, case) in m27_cases(cases).enumerate() {
        script += &format!(
            r#"use m27_a, clear
quietly estimates restore A
capture {{
{}
}}
scalar c_{i} = string(_rc) + " " + string(_N) + " " + string(c(k)) + " " + string(e(N))
foreach v in x y q w {{
capture su `v', meanonly
scalar c_{i} = c_{i} + " " + cond(_rc, "-", string(r(sum)) + "/" + string(r(N)))
}}
"#,
            case.replace('^', "\n")
        );
        names.push(format!("scalar(c_{i})"));
    }
    run_wave2d(&DiffCase::new("wave2d_m27_post_option_qualifiers", script).require_scalars(names));
}

/// Which plot types may be shortened, and how far; `recast()` takes any
/// word.
#[test]
fn wave2d_m27_plot_types_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 20\ngen t = _n\ngen x = mod(_n * 37, 101) / 10\ngen y = x + mod(_n * 29, 89) / 20\ngen z = 12 + x / 2\n\
         gen f = _n > 15\ntsset t\n",
    );
    let pairs = "s sc scatte scatters SC Scatter l li lin LINE c co con conn connecte CON a are b ba spik dro mspl lowes lfi qf lpol tslin";
    let ones = "his hist histogra HIST kdens kdensit Kdensity";
    let ranges = "r rl rlin RLINE rsp rca rare rba tsrlin";
    let words = |list: &'static str, vars: &'static str| {
        list.split(' ')
            .map(move |word| (word, format!("{word} {vars}")))
    };
    let all = words(pairs, "y x")
        .chain(words(ones, "x"))
        .chain(words(ranges, "y z t"))
        .chain(words("fu fun functio FUN", "y = x"))
        .chain(words("pcbarrowi pcspik pcarrowi pci", "1 2 3 4"));
    let mut cases = Vec::new();
    for (word, plot) in all {
        cases.push(format!("twoway {plot}"));
        // One refused and one accepted word of each kind in the other places.
        if [
            "co", "con", "his", "hist", "r", "rl", "fu", "fun", "CON", "kdens", "li",
        ]
        .contains(&word)
        {
            cases.extend([
                format!("twoway ({plot}) (scatter y x)"),
                format!("twoway scatter y x || {plot}"),
                format!("graph twoway {plot}"),
                format!("sts graph, addplot({plot})"),
            ]);
        }
    }
    for word in ["", "li", "co", "LINE", "foo", "\"line\""] {
        cases.push(format!("twoway scatter y x, recast({word})"));
    }
    cases.extend(
        [
            "scatter y x, recast(l)",
            "line y x, recast(sc)",
            "twoway rarea y z t, recast(rli)",
        ]
        .map(str::to_string),
    );
    script += "quietly stset t, failure(f)\n";
    let mut names = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        script += &format!("capture {case}\nscalar rc_{i} = _rc\n");
        names.push(format!("scalar(rc_{i})"));
    }
    run_wave2d(&DiffCase::new("wave2d_m27_plot_types", script).require_scalars(names));
}

/// The texts `legend(position())` takes.
#[test]
fn wave2d_m27_legend_position_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 20\ngen x = _n\ngen y = mod(_n * 7, 11)\ngen g = mod(_n, 2)\n",
    );
    let legends = "pos(6) ;; pos(0) ;; pos(12) ;; pos(13) ;; pos(-1) ;; pos(06) ;; pos(1.5) ;; pos(6 3) ;; pos() ;; pos( ) ;; pos(\"6\") ;; pos(\"bottom left\")
pos(ne) ;; pos(sw) ;; pos(s) ;; pos(bottom) ;; pos(b) ;; pos(Left) ;; pos(top right) ;; pos(middle) ;; position(6) ring(0) ;; pos(r) cols(1)
pos ;; pos(6,) ;; pos(6, 3) ;; pos((6)) ;; pos(6(3)) ;; pos(6) pos(3)";
    let mut cases: Vec<String> = m27_cases(legends)
        .map(|legend| format!("twoway (scatter y x) (line y x), legend({legend})"))
        .collect();
    cases.extend(
        [
            "graph bar y x, over(g) legend(pos(ne))",
            "graph bar y x, over(g) legend(pos(6, 3))",
            "scatter y x, by(g, legend(pos(se)))",
            "twoway scatter y x, legend(on pos(n)) legend(off)",
            "twoway (scatter y x) (line y x), legend(pos(6)) legend(pos(3))",
            "twoway (scatter y x) (line y x), by(g, legend(pos(6) pos(3)))",
            "twoway (scatter y x) (line y x), by(g, legend(pos(3) pos() pos(6, 3)))",
            "twoway (scatter y x) (line y x), by(g, legend(pos))",
            "twoway (scatter y x) (line y x), by(g, legend(pos(6, 3)))",
            "graph bar y x, by(g, legend(pos(6) pos(3)))",
            "histogram x, by(g, legend(pos(6) pos(3)))",
            // A line refused for its commas leaves nothing in `r()` either.
            "graph bar y, over(g), title(a)",
            "graph hbox y if x > 3, over(g), if g",
            "graph pie y, over(g), title(a)",
            "graph matrix x y, half, title(a)",
            "graph combine nosuch, rows(1), title(a)",
        ]
        .map(str::to_string),
    );
    let mut names = Vec::new();
    for (i, case) in cases.iter().enumerate() {
        script += &format!(
            "quietly summarize x\ncapture {case}\nscalar rc_{i} = _rc + cond(r(N) < ., 0.5, 0)\n"
        );
        names.push(format!("scalar(rc_{i})"));
    }
    run_wave2d(&DiffCase::new("wave2d_m27_legend_position", script).require_scalars(names));
}

/// A histogram's `start()` may lie above the minimum by a relative
/// difference of 1e-5, whatever the storage type.
#[test]
fn wave2d_m27_histogram_start_live_parity() {
    let mut script = String::from(
        "clear all\nset obs 12\ngen t = _n\ngen f = _n > 9\nquietly stset t, failure(f)\n",
    );
    let data = [
        ("float", "-0.1", "0.1", "-0.1 -0.0999 -0.09998 -0.2 0"),
        (
            "float",
            "0.1",
            "0.1",
            "0.1 0.10001 0.1002 0.11 0 0.10000000149",
        ),
        (
            "double",
            "0.1",
            "0.1",
            "0.1 0.1000000000000001 0.10001 0.10002",
        ),
        ("double", "0", "0.1", "0 1e-300 1e-6 9e-6 2e-5 -1"),
        (
            "double",
            "123456789.125",
            "1000",
            "123456789.2 123456800 123459000",
        ),
        ("byte", "-3", "1", "-3 -2.99999 -2.9999 -3.5 -2"),
        ("int", "300", "7", "300.001 300.004 299"),
        ("float", "0.7", "0.05", "0.7 0.70001 0.70002"),
    ];
    let mut names = Vec::new();
    for (d, (kind, first, step, starts)) in data.into_iter().enumerate() {
        script += &format!("capture drop x\ngen {kind} x = {first} + (_n - 1) * {step}\n");
        for (i, start) in starts.split(' ').enumerate() {
            let last = i + 1 == starts.split(' ').count();
            let mut options = vec![String::new(), format!(" width({step})")];
            if i == 0 || last {
                options.extend([" bin(3) percent".to_string(), " discrete".to_string()]);
            }
            for (j, option) in options.iter().enumerate() {
                script += &format!(
                    "capture histogram x, start({start}){option}\nscalar c_{d}_{i}_{j} = _rc\n"
                );
                names.push(format!("scalar(c_{d}_{i}_{j})"));
            }
            script += &format!(
                "capture twoway histogram x, start({start})\nscalar t_{d}_{i} = _rc\n\
                 capture sts graph, addplot(histogram x, start({start}))\nscalar s_{d}_{i} = _rc\n"
            );
            names.extend([format!("scalar(t_{d}_{i})"), format!("scalar(s_{d}_{i})")]);
        }
    }
    run_wave2d(&DiffCase::new("wave2d_m27_histogram_start", script).require_scalars(names));
}

/// Run `template` with each case in the place of `@` (`^` in a case begins another line) and
/// compare the return code and what `probes` measure after it: one row of a matrix for each case.
fn m28_run(name: &str, setup: &str, template: &str, cases: &str, probes: &[&str]) {
    let cases: Vec<_> = m27_cases(cases).collect();
    let mut script = format!(
        "{setup}matrix P = J({}, {}, 0)\n",
        cases.len(),
        1 + probes.len()
    );
    for (i, case) in cases.iter().enumerate() {
        script += &template.replace('@', &case.replace('^', "\ncapture "));
        for (k, probe) in ["_rc"].iter().chain(probes).enumerate() {
            script += &format!("\nscalar p{k} = {probe}");
        }
        for k in 0..=probes.len() {
            script += &format!("\nmatrix P[{}, {}] = scalar(p{k})", i + 1, k + 1);
        }
        script.push('\n');
    }
    run_wave2d(&DiffCase::new(name, script).require_matrices(["P"]));
}

const M28_DATA: &str = r#"clear all
set obs 60
gen g = mod(_n, 3) + 1
gen h = mod(_n, 2)
replace h = 1 if g == 3
gen x = mod(_n * 37, 101) / 10
gen y = 1 + x + mod(_n * 29, 89) / 20
gen w = 1 + mod(_n, 4)
gen cl = mod(_n, 11)
gen b = y > 3
gen str12 s = "a" + string(g)
"#;

/// The display options of `regress`: their shortest forms, which of them
/// may be given twice or together, and which errors clear `r()`.
#[test]
fn wave2d_m28_regress_options_live_parity() {
    m28_run(
        "wave2d_m28_regress_options",
        M28_DATA,
        "quietly regress y x\nquietly summarize x in 1/7\ncapture regress y x i.g##i.h, @",
        r#"baselev ;; bas ;; allbase ;; nobase ;; noomit ;; noomi ;; omit ;; noempty ;; empty ;; nofvlab ;; fvlab ;; noci ;; ci ;; nopv ;; nop ;; nocoefl ;; coefl ;; selegend ;; selegen ;; plus ;; plu ;; ms ;; nolstr ;; vsquish ;; tab ;; notab ;; nota ;; noh ;; cnsr ;; nobeta
NoCI ;; BASELEVELS ;; Beta ;; noci(1) ;; baselevels(1) ;; mse1(1) ;; zzz ;; noci, zzz
cf(%9.2f) ;; cformat() ;; cformat("%9.2f") ;; cformat(%-9.2f) ;; cformat(%td) ;; cformat(%21x) ;; cformat(x) ;; cformat(%9s) ;; cformat(9.2f) ;; cformat(%9.9f) ;; cformat(%f) ;; cformat(%9.2f foo) ;; pf(%5.3f) ;; pformat(x) ;; sf(%5.1f) ;; sformat(x) ;; cformat ;; fvwrap(1) ;; fvwrap(-1) ;; fvwrap(x) ;; fvwrap("1") ;; fvwrapon(word) ;; fvwrapon(x)
level() ;; level(5) ;; level ;; level("") ;; level(90) level(80) ;; level(90) level(95) ;; level(95) level(90) ;; level(90) level() ;; level(90) level(95) level(95) ;; eform() ;; eform ;; eform(OR) eform(OR)
noci noci ;; baselevels baselevels ;; noomitted noomitted ;; plus plus ;; mse1 mse1 ;; beta beta ;; noheader noheader ;; robust robust ;; coefl coefl ;; cformat(%9.2f) cformat(%9.2f) ;; depname(a) depname(a)
noci nopv ;; noci beta ;; nopv beta ;; coefl selegend ;; baselevels nobase ;; omit noomit ;; empty noempty ;; plus noplus ;; beta nobeta ;; noci coefl ;; noci noheader level(90) ;; selegend robust ;; noci robust ;; coefl eform(OR) ;; noci eform(OR) ;; selegend notable
dep(foo) ;; depname(x) ;; depname() ;; depname(L.y) ;; depname("foo") ;; depname(foo bar) ;; depname(1a) ;; depname(1.g) ;; depname(foo-bar) ;; depname(Lx.y) ;; depname(L.D2.y) ;; allbase noallbase ;; lstr nolstr ;; depname(foo) notable
mse1 noconstant ;; mse1 robust ;; mse1 vce(cluster cl) ;; mse1 noci depname(foo) ;; mse1 beta ;; mse1 noconstant tsscons"#,
        &[
            "10 * (r(N) < .) + (r(PT_has_legend) > 0) + 5 * (r(PT_k_ctitles) == 2)",
            "cond(r(level) < ., r(level), 0) + 1000 * (\"`e(depvar)'\" == \"y\")",
            "round(e(rmse) + 10 * e(F) + 100 * e(r2_a) + 1000 * e(df_r), 1e-6)",
        ],
    );
}

/// Replays of `regress`, what `mse1` and `depname()` leave for other
/// commands, and which errors around the options clear `r()`.
#[test]
fn wave2d_m28_regress_replay_live_parity() {
    m28_run(
        "wave2d_m28_regress_replay",
        M28_DATA,
        "capture drop q\nquietly regress y x\nquietly summarize x in 1/7\ncapture @",
        r#"regress y x^regress, noci ;; regress y x^regress, baselev cformat(%9.2f) ;; regress y x^regress, selegend ;; regress y x^regress, mse1 ;; regress y x^regress, depname(foo) ;; regress y x^regress, zzz ;; regress y x^regress, robust ;; regress y x^regress, noci noci
noisily regress y x i.g##i.h, noci noomitted cformat(%9.2f) ;; noisily regress y x i.g##i.h, selegend ;; noisily regress y x i.g##i.h, nopv plus ;; regress y x i.g, noci beta notable ;; regress y x i.g, noci beta coefl
regress y x, mse1^regress ;; regress y x, mse1^test x ;; regress y x, mse1^lincom x ;; regress y x, mse1^predict double q, stdp^summarize q ;; regress y x, mse1^predict double q, rstudent^summarize q ;; regress y x, mse1^predict double q, hat^summarize q ;; regress y x i.g, mse1^predict double q, cooksd^summarize q ;; regress y x, depname(foo)^regress, level(90) ;; regress y x, depname(foo)^predict double q^summarize q ;; regress y x, depname(x)^predict double q, residuals^summarize q ;; regress y x, depname(foo)^predict double q, residuals
regress y x [aw=w], mse1 ;; regress y x [fw=w], mse1 ;; regress y x [pw=w], mse1 ;; regress y, mse1 ;; regress y x [iw=w/3], mse1 ;; regress y x i.g [iw=3.5/_N], mse1^predict double q, stdp^summarize q ;; regress y x [iw=1/_N], mse1 noconstant ;; regress x x, mse1 ;; regress y x in 1/2, mse1 ;; regress y x in 1/1, mse1 ;; regress y x, mse1 cluster() cluster(cl) ;; regress y x [iw=w/3], mse1 noconstant tsscons
areg y x, absorb(g)^regress, beta ;; areg y x, absorb(g)^regress, noci ;; areg y x, absorb(g)^regress, mse1 ;; anova y g^regress, beta ;; anova y g^regress, nopv ;; rreg y x^regress, beta ;; logit h x^regress, beta ;; regress y x, robust^regress, beta ;; regress y x, cluster(cl)^regress, beta
regress y nosuch ;; regress y nosuch, zzz ;; regress y nosuch, level(5) ;; regress y x if nosuch ;; regress y x if nosuch, zzz ;; regress y x [aw=nosuch] ;; regress y x [zz=w] ;; regress y x if y > 100 ;; regress y x if y > 100, zzz ;; regress y x if y > 100, depname(1a) ;; regress y x in 1/1
regress y x, vce(foo) ;; regress y x, vce(foo) noci noci ;; regress y x, vce(robust) robust ;; regress y x, cluster(cl) beta ;; regress y x, cluster(nosuch) ;; regress y x [pw=w], vce(ols)"#,
        &[
            "1000 * (r(N) < .) + cond(r(level) < ., r(level), 0)",
            "r(mean)",
            "round(e(rmse) + 10 * e(F) + 100 * e(r2_a) + 1000 * e(df_r), 1e-6)",
        ],
    );
}

/// `marginsplot, recast()`, malformed `legend(position())` of the graph
/// commands, and qualifiers behind the options of `graph save` and `graph export`.
#[test]
fn wave2d_m28_graph_options_live_parity() {
    let setup = format!(
        "{M28_DATA}twoway scatter y x, name(g1, replace) nodraw\nquietly logit b x i.g\n\
         quietly margins g\n"
    );
    let words = "scatter;line;connected;area;bar;spike;dropline;dot;\"line\"; line ;rarea;rcap;\
                 rspike;rconnected;rcapsym;tsline;lfit;sc;connect;b;ba;Line;foo;line scatter;\
                 line) recast(scatter";
    let mut cases: Vec<String> = Vec::new();
    for word in words.split(';') {
        cases.push(format!("marginsplot, recast({word})"));
        cases.push(format!("marginsplot, recastci({word})"));
    }
    cases.extend(["rec(line)", "recas(line)", "recast"].map(|o| format!("marginsplot, {o}")));
    for legend in "pos;pos(6) pos(3);pos pos(6);pos(3,);pos();pos(6) cols(1)".split(';') {
        for caller in [
            "marginsplot, @",
            "lowess y x, @",
            "lpoly y x, @",
            "scatter y x, by(g, @)",
        ] {
            cases.push(caller.replace('@', &format!("legend({legend})")));
        }
    }
    for stray in "[aw=w];using;using f2;if b;in 1/3;=3;[aw=w], as(svg);f2;;, as(svg)".split(';') {
        for file in ["save m28f", "save g1 m28f", "export m28f.svg"] {
            cases.push(format!("graph {file}, replace, {stray}"));
        }
    }
    cases.extend(["[aw=w]", "using"].map(|stray| format!("graph save, replace, {stray}")));
    m28_run(
        "wave2d_m28_graph_options",
        &setup,
        "capture erase m28f.gph\ncapture erase m28f.svg\ngraph display g1\ncapture @",
        &cases.join("\n"),
        &["fileexists(\"m28f.gph\") + 2 * fileexists(\"m28f.svg\")"],
    );
}

/// `mod()` with a second argument that is not positive, a plus sign in
/// front of a name, and brackets inside compound quotes.
#[test]
fn wave2d_m28_mod_and_qualifiers_live_parity() {
    let mut cases = String::new();
    for y in ["-2.5", "-1e-300", "0", "0.3", "2", "1e300", "."] {
        for x in ["-3", "0", "0.3", "7.5", ".a"] {
            cases += &format!(
                "scalar m = mod({x}, {y})^gen double q = mod({x}, y - y + {y})^collapse q\n\
                 scalar m = {y}^gen double q = mod(g - g + {x}, m)^collapse q\n"
            );
        }
    }
    cases += r#"summarize y, detail, if+b ;; summarize y, detail, if +b ;; summarize y, detail, if + b ;; summarize y, detail, if + 1 ;; summarize y, detail, if+1 ;; summarize y, detail, if-b ;; collapse y, by(g), if+b
summarize y if s != `"a "b [aw=w] c" d"' ;; summarize y, detail, if s != `"" [aw=w]"' ;; summarize y if s != `"a "[1]" b"' [aw=w]
regress y x if s != `"a "b [aw=w] c" d"' [aw=w], robust ;; regress y x, robust, if s != `"say "hi [1]" now"' [aw=w] ;; summarize y if s != "a [aw=w] b" [aw=w]"#;
    m28_run(
        "wave2d_m28_mod_and_qualifiers",
        &format!("{M28_DATA}save m28d, replace\n"),
        "use m28d, clear\nereturn clear\nscalar m = .\ncapture @",
        &cases,
        &["m", "r(mean)", "_N", "e(rmse)"],
    );
}

/// `mse1` with `vce(jackknife)` would leave a wrong `e(V_modelbased)`; it is
/// refused and the last fit stays.
#[test]
fn wave2d_m28_mse1_with_jackknife_is_refused() {
    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    s.run_script("set obs 9\ngen x = _n\ngen y = mod(_n, 4)\ngen c = mod(_n, 3)\nregress y x\n")
        .expect("setup");
    for vce in [
        "vce(jack)",
        "vce(jackknife, cluster(c))",
        "vce(jackknife) cluster(c)",
    ] {
        let line = format!("regress y x in 1/8, mse1 {vce}");
        assert_eq!(s.eval(&line).expect_err(&line).rc(), 199, "{line}");
        s.run_script("assert e(N) == 9 & e(rmse) != 1")
            .expect(&line);
    }
}

/// The variable `q` a case made: its position, value label and sum, and the next random number.
const M29_WHERE: &str = "program define m29where\n\
    unab all : _all\n\
    local at : list posof \"q\" in all\n\
    scalar at = `at'\n\
    local l\n\
    capture local l : value label q\n\
    scalar lab = \"`l'\" == \"L\"\n\
    capture summarize q\n\
    scalar total = cond(_rc, -1, r(sum) + 1e6 * r(N))\n\
    scalar next = runiform()\n\
    end\n";

/// `generate` with `before()` and `after()`, a value label behind the name,
/// `= exp` and qualifiers in every position, and the random numbers drawn by `if` and the value.
#[test]
fn wave2d_m29_generate_live_parity() {
    let cases = r#"generate q = 5, before(x) ;; generate q = 5, b(x) ;; generate q = 5, befor(x) ;; generate q = 5, after(x) ;; generate q = 5, a(x) ;; generate q = 5, aft(s) ;; generate q = 5, B(x) ;; generate q = 5, Before(x) ;; generate q = 5, before (x) ;; generate q = 5, before( x ) ;; generate q = 5, before("x") ;; generate q = 5, before(`"x"') ;; generate q = 5, before(" x ") ;; generate q = 5, before("x y") ;; generate q = 5, before(x y) ;; generate q = 5, before() ;; generate q = 5, after("") ;; generate q = 5, before(x) after() ;; generate q = 5, before() before() ;; generate q = 5, before(x) before(x)
generate q = 5, before(x) after(y) ;; generate q = 5, before(nosuch) after(y) ;; generate q = 5, before(nosuch) ;; generate q = 5, before(nosuch) foo ;; generate q = 5, before(x) foo ;; generate q = 5, foo ;; generate q = 5, before ;; generate q = 5, before(q) ;; generate q = 5, before(x-y) ;; generate q = 5, before(s*) ;; generate q = 5, before(_all) ;; generate q = 5, before(1) ;; generate q = 5, before(L.x) ;; generate q = nosuch, before(nosuch) ;; generate x = 5, before(nosuch) ;; generate q = "a" + 1, foo ;; generate str2 q = "abc", after(g) ;; generate byte q = 1000, before(g) ;; generate q = x if h in 1/9, a(g) ;; generate q = 5, before(x), after(y) ;; generate q = 5, , before(x)
rename x xlong^generate q = 5, before(xl) ;; rename x xlong^rename y xlast^generate q = 5, before(xl) ;; set varabbrev off^generate q = 5, before(cl) ;; rename x xlong^set varabbrev off^generate q = 5, before(xl) ;; bysort g (w x): generate q = _n, before(x) ;; by g, sort: generate q = _N, after(g) ;; bysort g (w x): generate q = 5, before(x), in 1/9 ;; quietly generate q = 5, after(x)
generate q:L = 5 ;; generate q: L = 5 ;; generate q :L=5 ;; generate byte q : L = h if h, before(x) ;; generate q:L M = 5 ;; generate q: = 5 ;; generate str3 q:L = "a" ;; generate strL q:L = "a" ;; generate str3 q:L = 5 ;; generate q:L = "a" ;; generate x:L = 5 ;; generate q:L = nosuch ;; generate q:L = 5, foo ;; generate byte q r:L = 5 ;; label define L 5 "five"^generate q:L = 5^decode q, generate(d) ;; replace x:L = 5
generate q, before(y), = 5 ;; generate q, , = 5 ;; generate q, before(y), =x if h ;; generate q, before(y), = x in 1/5 ;; generate q if h, before(y), = x ;; generate q in 1/9, before(y), = x if h ;; generate q if h, before(y), = x if h ;; generate q, before(y), in 1/5, , = 5 ;; generate q = 5, before(y), = 6 ;; generate q, = 5 ;; generate q, before(y), if h ;; generate q, before(x), = x == 3 ;; generate q, before(x), = 5 if~h ;; replace x, nopromote, = 5 ;; replace x if h, nopromote, = 5 ;; replace x in 1/5, nopromote, = 5 if h ;; xtile q, nq(4), = x ;; xtile q, nq(4), = x if h ;; xtile q if h, nq(4), = x ;; xtile q, nq(4), = x [aw=w] ;; bysort g (w x): generate q, before(y), = _n ;; egen q, by(g), = mean(x) ;; summarize x, detail, = 5
generate q if h = 5 ;; generate double q in 1/9 = x ;; generate q if h in 1/9 = 5 ;; generate q if h = 5 in 1/9 ;; generate q if h = 5 if h ;; generate q in 1/9 = 5 in 1/9 ;; generate q if g == 1 = x == 3 ;; generate q if~h = 5 ;; generate ;; generate q ;; generate = 5 ;; generate q r = 5 ;; generate foo q = 5 ;; generate byte q r = 5 ;; generate q = 5 in 1/99
generate q = runiform() if runiform() > .3 ;; generate double q = rnormal() if runiform() > .5 in 5/50 ;; generate q = runiform() if runiform() > .3 & h, before(x) ;; generate q = sum(runiform()) if runiform() > .3 ;; generate q = real(string(runiform())) if runiform() > .3 ;; generate byte q = 10 * runiform() if runiform() > .3 ;; generate q = rnormal(5, 2) if h | rnormal() > 0 ;; generate q = runiformint(1, 9) if runiform() > .3 ;; generate q = 1 if runiform() > .3 ;; generate q = runiform() if h ;; bysort g (w x): generate q = x[_n-1] + runiform() if runiform() > .3 ;; generate q = runiform() if nosuch ;; generate q = nosuch + runiform() ;; generate q = runiform(), before(nosuch) ;; generate str3 q = runiform() ;; generate q = runiform() if s ;; generate q = real(regexs(1)) + runiform() if regexm(s, "a(.)") & runiform() > .4"#;
    m28_run(
        "wave2d_m29_generate",
        &format!("{M28_DATA}{M29_WHERE}save m29d, replace\n"),
        "use m29d, clear\nset varabbrev on\nset seed 7\ncapture @",
        cases,
        &["0\nm29where\nscalar p1 = at + 100 * lab", "total", "next"],
    );
}

/// `if~exp` behind a weight, an `in` range or an expression, `using` behind
/// the options, weights next to quoted brackets, and the random numbers of an estimation sample.
#[test]
fn wave2d_m29_qualifiers_live_parity() {
    let setup = format!(
        "{M28_DATA}gen id = _n\nsave m29q, replace\noutfile id x using m29in.raw, replace\n\
         keep id x\nsave m29u, replace\n"
    );
    let cases = r#"regress y x [aw=w]if~h ;; regress y x [aw=w] if~h in 1/40 ;; summarize y if~h ;; regress y x in 1/40 if~h ;; summarize y [aw=w]if~h ;; summarize y in 1/20 if~h ;; summarize y, detail, in 1/30 if~h ;; correlate y x [aw=w]if~h ;; tabulate g [aw=w] if~h ;; areg y x [aw=w] if~h, absorb(g) ;; ivregress 2sls y (x = cl) [aw=w] if~h ;; mean x [aw=w] if~h^test x = 3 ;; logit b x [fw=w] if~s ;; count in 1/20 if~h ;; keep in 1/20 if~h ;; drop in 1/20 if~h ;; keep if~h
replace x = 1 if~h ;; replace x = 1 in 1/20 if~h ;; replace x if~h = 1 ;; replace x in 1/20 if~h = 1 ;; replace x = -x if~(h) ;; replace x = 1 if~h&g == 1 ;; assert x > 0 if~h ;; assert x if~h ;; assert x > 0 in 1/20 if~h ;; replace s = "x if~h" ;; generate q = x if~h^replace x = q ;; egen q = mean(x) in 1/20 if~h^replace x = q
outfile id x if h, comma, using m29f^infile a x using m29f.raw, clear ;; outfile id x in 1/9, comma, using m29f if h^infile a x using m29f.raw, clear ;; outfile if h, comma, using m29f^infile a b c d e x using m29f.raw, clear ;; infile id x using m29in, clear,, ;; separate x, by(h), if g > 1^replace x = x1 ;; merge 1:1 id, nogenerate, using m29u^summarize x ;; use id x if id > 5, clear, using m29u ;; export delimited id x if h, replace, using m29f.csv^import delimited m29f.csv, clear
regress y x if s != `"Note: "use [aw=w]" here"' ;; regress y x if s != `"a [1] b"' ;; regress y x if s != `"`"x [aw=w]"' [fw=w]"' [aw=w] ;; regress y x [aw=cond(s == `"[aw=w]"', 2, w)] if s != "x]" ;; summarize y if inlist(s, "a1", `"b [1]"') [aw=w] ;; logit b x if s != `"Note: "use [aw=w]" here"'
regress y x if runiform() > .3 ;; regress y x [aw=runiform()] ;; regress y x i.g if runiform() > .3, vce(robust) ;; regress y x if runiform() > .3, noconstant ;; probit h x if runiform() > .3 ;; logit h x if runiform() > .3 ;; areg y x if runiform() > .3, absorb(g) ;; regress y x if runiform() > .3 & nosuch
rename h été^scatter y x if été, nodraw ;; rename x été^scatter y été [aw=w] if h, nodraw ;; rename x été^twoway (scatter y été) (line y été if h in 1/20), nodraw ;; rename x été^histogram été if h, nodraw ;; rename h été^graph bar y if !été, over(g) nodraw ;; replace s = "é"^scatter y x if s == "é", nodraw ;; rename x été^scatter y nosuché, nodraw"#;
    m28_run(
        "wave2d_m29_qualifiers",
        &setup,
        "use m29q, clear\nereturn clear\nset seed 7\nquietly summarize x\ncapture @",
        cases,
        &[
            "cond(e(N) < ., 1000 * e(N), 0) + r(mean)",
            "round(cond(e(rmse) < ., e(rmse), e(ll)), 1e-7)",
            "0\ncapture summarize x\nscalar p3 = cond(_rc, -1, r(sum) + 1e4 * _N)",
        ],
    );
}

/// Stata takes any text as the value label name and `= =5` as the value 5.
/// Rustata refuses both, and a refused line leaves no variable and no file behind.
#[test]
fn wave2d_m29_odd_generate_lines_are_refused() {
    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    s.run_script("set obs 9\ngen x = _n\n").expect("setup");
    for (line, rc) in [
        ("generate q:1L = 5", 199),
        ("generate q:L.x = 5", 199),
        ("generate q:if = 5, before(x)", 199),
        ("generate q, before(x), == 5", 198),
        ("export delimited m29.csv, replace, = 5", 198),
    ] {
        assert_eq!(s.eval(line).expect_err(line).rc(), rc, "{line}");
        s.run_script("assert c(k) == 1").expect(line);
    }
    assert_eq!(std::fs::read_dir(work.path()).expect("work").count(), 0);
}

/// Macro names with letters beyond ASCII, `xi` and `vce(cluster)` with accented
/// variables. Before, `local contrôles z` stored the macro `contr`, and a regression on
/// `` `contrôles' `` ran without its controls.
#[test]
fn wave2d_m30_accented_names_live_parity() {
    let setup = format!(
        "{M28_DATA}gen gé = g\ngen année = cl\ngen éx = x\ngen bé = h\nsave m30d, replace\n\
         matrix L = J(1, 6, 0)\nforeach é in 3 4 {{\nmatrix L[1, 1] = L[1, 1] * 10 + `é'\n}}\n\
         foreach v_é of varlist x y {{\nquietly summarize `v_é'\nmatrix L[1, 2] = L[1, 2] + r(sum)\n}}\n\
         forvalues jäh = 1/3 {{\nmatrix L[1, 3] = L[1, 3] * 10 + `jäh'\n}}\n\
         local n_é 0\nwhile `n_é' < 4 {{\nlocal ++n_é\n}}\nmatrix L[1, 4] = `n_é'\n\
         local année = 2020\nif `année' == 2020 {{\nmatrix L[1, 5] = 1\n}}\n\
         levelsof g, local(stufenä)\nmatrix L[1, 6] = `: word count `stufenä''\n\
         program m30cl\nc_local v=\"1\u{a0}2\"\nc_local w:di\"\u{3000}3\"\nend\n"
    );
    let long = "é".repeat(31);
    let cases = r#"local contrôles x w^regress y cl `contrôles' ;; local contrôles x w^regress y cl `contrôles', vce(cluster gé) ;; local é = 5^scalar r = `é' ;; local xé 5^scalar r = `xé' ;; local aé 1^local aéb 2^scalar r = `aé'`aéb' ;; local a 7^scalar r = 1`aé' ;; local a1é 5^local i 1^scalar r = `a`i'é' ;; local é 1^local ++é^scalar r = `é' ;; local é 1^scalar r = `++é'`é++'`é' ;; local --é ;; local é : word count a b c^scalar r = `é' ;; local é a b^local ñ b c^local k : list é - ñ^scalar r = "`k'" == "a" ;; local é a b^local k : list sizeof é^scalar r = `k' ;; local é a b^local k : list sizeof local(é)^scalar r = `k' ;; local é a b^gettoken ñ é : é^scalar r = "`ñ'|`é'" == "a| b" ;; local é-b 5^scalar r = "`é'" == "-b 5" ;; local é.b 5 ;; local a.b 5 ;; local a. = 5 ;; local a .5^scalar r = `a' ;; global a.5 ;; global é.`x' ;; local 日本 5^scalar r = `日本' ;; local a€ 5^scalar r = `a€' ;; local a–b 5^scalar r = `a–b'
global é 5^scalar r = $é ;; global pfadgröße 5^scalar r = $pfadgröße ;; global aé 5^scalar r = ${aé} ;; global x 5^scalar r = 1$xé ;; global x 5^scalar r = 1$x*2 ;; global x 5^scalar r = length("$x–") ;; scalar r = length("a$éa b") ;; scalar r = length("5$€") ;; scalar r = length("5$–$²$1") ;; local n é^global gé 7^scalar r = $g`n' ;; local n é^global éa 7^scalar r = $`n'a ;; local n €^scalar r = length("$`n'a") ;; global gé 7^global gë 8^macro drop gé^scalar r = 1$gé$gë ;; global _é 5 ;; global €a 5 ;; global 1é 5 ;; scalar r = length("Panel $Ⅰa: x $Ⓐ") ;; global Ⅰ 5 ;; local n Ⅰ^scalar r = length("$`n'a") ;; local a 99^local aNBSP 5^scalar r = 100 * `aNBSP' + `a' ;; local aNBSP = 5^scalar r = `macval(aNBSP)' ;; global aNBSP 5^scalar r = ${aNBSP} ;; localNBSPa 5 ;; globalNBSPa 5 ;; localNBSP++a ;; m30cl^scalar r = 10 * length("`v'") + length("`w'")
local LONG 5^scalar r = `LONG' ;; local LONGé 5 ;; global LONGé 5^scalar r = $LONGé ;; global LONGéé 5 ;; local k : list sizeof LONGé ;; local ++LONGé
regress y x, vce(cluster gé) ;; regress y x i.g, vce(cluster année) ;; logit h x, vce(cluster gé) ;; probit h x, vce(cluster année) ;; logistic h x, vce(cluster gé) ;; regress y x, vce(cluster anné) ;; regress y x, vce(cluster é) ;; regress y x, vce(cluster gé*) ;; regress y x, vce(cluster i.gé) ;; regress y x, vce(cluster gé-éx) ;; regress y x, vce(cluster nosuché)
xi: regress y x i.gé ;; xi: regress y i.gé*x ;; xi: regress y i.gé|x ;; xi: regress y i.g*éx ;; xi: regress y i.gé*i.bé ;; xi i.année^scalar r = c(k) ;; xi i.gé^regress y _Igé_2 _Igé_3 ;; xi, prefix(é) i.gé^regress y égé_2 égé_3 ;; xi, prefix(éàü) i.gé ;; xi i.nosuché ;; xi i.g?^scalar r = c(k) ;; xi: regress y i.ann?e*x ;; xi: regress y i.a~e ;; anova y g? ;; anova y ann?e ;; xi: logit h i.gé*éx
xi, prefix(" ") i.g^xi: regress y i.gé*i.année^xi: regress y i.gé*i.année^scalar r = c(k) ;; xi i.gé*i.année^char _dta[__xi__Vars__Prefix__] "_I"^xi i.g^scalar r = c(k) ;; xi i.année|x^char _dta[__xi__Vars__Prefix__]^xi: regress y i.g^scalar r = c(k) ;; xi i.bé*éx i.gé^char _dta[__xi__Vars__Prefix__] "_I _I"^xi, prefix(é) i.g^scalar r = c(k) ;; rename gé niño^xi i.niño*x^char _dta[__xi__Vars__Prefix__] "_I"^xi i.g^scalar r = c(k) ;; rename gé niño^rename année _Inina^label variable _Inina "niño==2"^char _dta[__xi__Vars__To__Drop__] "_Inina"^xi i.g^scalar r = c(k) ;; xi, prefix(€) i.gé^scalar r = c(k) ;; xi, prefix(ño) i.gé^scalar r = c(k) ;; xi, prefix(Ⅰ): regress y i.gé^scalar r = c(k)
rename x protéin^scatter y protéin if protéin > h[1], nodraw ;; rename x réif^scatter y réif [aw=w], nodraw ;; outfile g x, comma, using if~1.raw, replace^infile a b using if~1.raw, clear^scalar r = _N ;; scalar r = regexm("z9", "z(.)")^generate q = 1 if regexm(s, "a(.)"), foo^scalar r = regexs(1) == "9" ;; scalar r = regexm("z9", "z(.)")^generate q = regexm(s, "a(.)"), before(nosuch)^scalar r = regexs(1) == "9""#
        .replace("LONG", &long)
        .replace("NBSP", "\u{a0}");
    m28_run(
        "wave2d_m30_accented_names",
        &setup,
        "use m30d, clear\nmacro drop _all\nereturn clear\nscalar r = -9\ncapture @",
        &cases,
        &[
            "scalar(r)",
            "cond(e(N) < ., 1000 * e(N) + e(df_m), 0)",
            "round(cond(e(rmse) < ., e(rmse), e(ll)), 1e-7)",
            "cond(e(N_clust) < ., e(N_clust), 0)",
        ],
    );
}

/// Lines that Stata 19.5 answers with r(198): malformed qualifiers that ran since
/// M29, and loops over a name of 32 characters (31 are fine). A no-break space behind the name of a
/// loop belongs to the name in Stata; it is refused here instead of running with another name.
#[test]
fn wave2d_m30_malformed_qualifiers_are_refused() {
    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    s.run_script("set obs 9\ngen x = _n\noutfile x using t.raw\n")
        .expect("setup");
    for line in [
        "generate q = x[1]if~x",
        "replace x = x[1]if~x",
        "assert x[1]if~x",
        "infile a using t.raw, clear, [aw=x]",
        "infile a using t.raw, clear, using nosuch.raw",
        "infile a, clear, using t.raw garbage",
        "infile, clear, using t.raw if x > 2",
    ] {
        assert_eq!(s.eval(line).expect_err(line).rc(), 198, "{line}");
        s.run_script("assert x == _n & _N == 9 & c(k) == 1")
            .expect(line);
    }
    for (name, rc) in [
        ("é".repeat(31), 0),
        ("a".repeat(32), 198),
        ("é".repeat(32), 198),
        ("v\u{a0}".to_string(), 198),
    ] {
        for head in [
            "foreach NAME in 1 2",
            "foreach NAME of varlist x",
            "forvalues NAME = 1/2",
        ] {
            let done = s.run_script(&format!("{} {{\n}}\n", head.replace("NAME", &name)));
            assert_eq!(done.map_or_else(|e| e.rc(), |_| 0), rc, "{head} {name}");
        }
    }
}

/// A line with accented names does what the same line does with plain ones. The
/// plain twin comes from the accented line, letter by letter.
#[test]
fn wave2d_m30_accented_lines_equal_their_plain_twins() {
    let plain = |text: &str| -> String {
        let twin = |c| match c {
            'é' => 'e',
            'ô' => 'o',
            'ñ' => 'n',
            'ü' => 'u',
            'ß' => 's',
            other => other,
        };
        text.chars().map(twin).collect()
    };
    let run = |setup: &str, line: &str| -> (i32, String) {
        let work = tempfile::tempdir().expect("work tempdir");
        let mut s = rustata_kernel::session::StataSession::new(work.path());
        s.run_script(setup).expect("setup");
        s.take_output();
        let done = s.run_script(&line.replace('^', "\n"));
        let rc = done.map_or_else(|e| e.rc(), |_| 0);
        let dir = work.path().to_string_lossy();
        (rc, s.take_output().replace(&*dir, "DIR"))
    };
    for line in M30_LINES.lines().flat_map(|l| l.split(" ;; ")) {
        let (rc, shown) = run(M30_SETUP, line);
        let twin = run(&plain(M30_SETUP), &plain(line));
        assert_eq!((rc, plain(&shown)), twin, "{line}");
    }
}

const M30_SETUP: &str = r#"set obs 60
set seed 3
gen é = _n
gen éx = runiform()
gen ñ = éx + rnormal()
gen gé = mod(_n, 3) + 1
gen bü = runiform() > .5
gen wß = 1 + mod(_n, 4)
gen été = mod(_n, 10)
gen str8 sß = "é" + string(gé) + "ñ"
label define lé 1 "éa" 2 "ñb"
label values gé lé
label variable éx "Größe é"
save dé, replace
"#;

const M30_LINES: &str = r#"regress ñ c.éx##i.gé, vce(cluster gé) ;; regress ñ ib2.gé#c.éx [aw=wß] if été > 2, robust beta ;; logit bü éx i.gé, or nolog vce(cluster gé) ;; probit bü éx, nolog vce(cluster été) ;; areg ñ éx, absorb(gé) ;; ivregress 2sls ñ (éx = été) i.gé, cluster(gé) ;; reghdfe ñ éx, absorb(fé=gé) ;; mean éx ñ, over(gé) ;; xi: regress ñ i.gé*éx ;; xi: regress ñ i.gé|éx, noheader
regress ñ i.gé##c.éx^margins gé, at(éx=(0 1)) ;; regress ñ éx i.gé^margins, dydx(*) ;; regress ñ éx i.gé^test 2.gé 3.gé ;; regress ñ éx été^lincom éx - été ;; regress ñ éx été^predict pé, resid^summarize pé ;; regress ñ éx été^display _b[éx] _se[été] ;; regress ñ éx i.gé^eststo mé^esttab mé, keep(éx) label
summarize éx ñ, detail ;; tabulate gé bü, chi2 row ;; tabstat éx ñ, by(gé) stat(mean sd) ;; collapse (mean) éx (sd) sé=ñ [aw=wß], by(gé)^list ;; egen qé = mean(éx), by(gé)^summarize qé ;; merge 1:1 é using dé, gen(mé)^tabulate mé ;; encode sß, gen(eß)^tabulate eß ;; decode gé, gen(dß)^list dß in 1/3 ;; rename é* q*^describe, simple ;; order ñ, before(éx)^describe, simple ;; gsort -gé +éx^list é in 1/3 ;; count if strpos(sß, "é") & gé==2
scatter ñ éx if bü [aw=wß], by(gé) nodraw ;; twoway (scatter ñ éx if été > 2) (lfit ñ éx in 1/40), nodraw ;; histogram éx if été, nodraw ;; graph bar éx, over(gé) nodraw title("é") ;; line ñ é, sort nodraw ;; kdensity éx, nodraw ;; lowess ñ éx, nodraw
local é 5^display `é' + 1 ;; local contrôles éx été^regress ñ `contrôles' ;; local aé x y^local n : word count `aé'^display `n' ;; local aé x y^local bé : list aé | aé^display "`bé'" ;; local aé : variable label éx^display "[`aé']" ;; local a1é 5^local i 1^display `a`i'é' ;; local lé "a é b"^foreach wé of local lé {^display "`wé'"^} ;; forvalues é = 1/3 {^display "é`é'"^} ;; global gé "ñ"^display "$gé" "${gé}é" ;; local ++é ;; levelsof gé, local(né)^display "`né'"
program define pé^syntax varlist [if] [, Oé(string)]^display "`varlist' `oé'"^end^pé éx if été > 2, oé(ñ) ;; program define qé^args aé bé^display "`bé'`aé'"^end^qé 1 2 ;; tempvar té^gen `té' = éx^summarize `té', meanonly^display r(N) ;; matrix Mé = (1, 2)^matrix list Mé ;; scalar sé = 5^display sé ;; tokenize "é ñ"^display "`2'" ;; mata: st_local("é", "5")^display "`é'""#;

/// The rules of `recode`, with every value of the variable: short keywords,
/// quotes, blanks around `/`, which keywords stand together, and the data-changed flag.
#[test]
fn wave2d_m31_recode_rules_live_parity() {
    // The seven values in two numbers, missing ones as 50 (`.`) to 53 (`.c`).
    let value = |i: usize| format!("cond(g[{i}] < ., g[{i}], 50 + (g[{i}] > .) + (g[{i}] > .a))");
    let packed = |rows: &[usize]| {
        let terms = rows
            .iter()
            .map(|&i| format!("100^{} * {}", i % 4, value(i)));
        terms.collect::<Vec<_>>().join(" + ")
    };
    let (first, last) = (packed(&[1, 2, 3]), packed(&[4, 5, 6, 7]));
    m28_run(
        "wave2d_m31_recode_rules",
        "clear all\nset obs 7\ngen g = _n - 1 if _n < 6\nreplace g = .a in 6\nreplace g = -7 in 7\n\
         replace g = 1.5 in 1\nsave m31g\n",
        "quietly use m31g, clear\ncapture recode g @",
        r#"(mis = 9) ;; (nonm = 9) ;; 1=2 mis=9 ;; mis=9 ;; (mi = 9) ;; (non = 9) ;; ("1" = 9) ;; (1 = "9") ;; ("." = 9) ;; "-7" = . "2" = 5 ;; ("mis" = 9) ;; (" 1 " = 9) ;; (1 = " 9 ") ;; ("1" "2" = 9) ;; ("."/".z" = 9) ;; ("1"/"2" = 9) ;; "1 2" = 3 ;; ("1/2" = 3) ;; ("abc" = 9)
(1 / 2 = 9) ;; (min / 2 = 9) ;; (1/ 2 = 9) ;; 1 / 2 = 9 ;; 1/ 2 = 9 3=4 ;; 1 2/3 = 4 mis=5 ;; (1 2 / 3 = 9) ;; (-7 / -1 = 9) ;; (- 7 = 9) ;; (1/2/3 = 9) ;; (/2 = 9) ;; (1/ = 9) ;; (min=1) ;; max=1 ;; (min max = 5) ;; (1 min = 5) ;; ("min"/2 = 9) ;; (1.5 = 3) ;; (.5/1.5 = 3)
(nonm=1) (mis=0) ;; mis=0 nonm=1 ;; (mis=0) (1=2) ;; (nonmissing=0) (.=2) ;; (1=2) (mis=4) (nonm=0) ;; (1 missing = 5) ;; (else 1 = 5) ;; (* 1 = 5) ;; (missing nonmissing = 5) ;; (1=2) (*=0) ;; (else=0) (1=2) ;; (missing=2) (else=0) ;; (nonmissing=2) (*=0) ;; (1=2) (else=0) (else=4) ;; (1=2) (mis=0) (mis=4) ;; 1=2 else=0 3=4 ;; .=0 *=1
(MIS = 9) ;; (Else = 9) ;; (Min/2 = 9) ;; (.A = 9) ;; (.a = 9) ;; (1=.A) ;; (1=.a) ;; (-7 = .) (1 = 2 "x") ;; (1 = "9" "lab") ;; (77 = 1) ;; (77 = 1) (78 = 2) ;; (1 = 1) ;; 5=5 ;; (1=2)(2=1) ;; min/1 = 1 2/max = 2 mis = 3 ;; g2 1=2 ;; = 2 ;; nosuch 1=2"#,
        &["c(changed)", &first, &last],
    );
}

const M31_DATA: &str = r#"clear all
set seed 5
set obs 60
gen id = ceil(_n / 6)
gen x = rnormal()
gen z = rnormal()
gen y = x + 0.1 * z + rnormal()
gen y2 = z + rnormal()
gen g = mod(_n, 3) + 1
gen g2 = mod(_n, 4)
gen h = y > 0
gen w = 1 + mod(_n, 4)
label define gl 1 "a" 2 "b" 3 "c"
label values g gl
sort id
save m31, replace
outfile x y z using m31o in 1/5, replace
matrix M = (1, 2)
matrix S = (2, .5 \ .5, 1)
matrix bad = (1, 2, 3)
"#;

/// `test` with `matvlc()`, `coef` and `constant`.
#[test]
fn wave2d_m31_test_options_live_parity() {
    let cases = r#"regress y x z i.g^test x, matvlc(V) ;; regress y x z i.g^test x z, matvlc(V) ;; regress y x z i.g^test (x = z) (2.g = 3.g) (_cons = 1), matvlc(V) ;; regress y x z i.g^test x = z, matvlc(V) notest ;; regress y x z^test (x = z) (x = z), matvlc(V) ;; regress y x z^test x, matvlc() ;; regress y x z^test x, matvlc(1a) ;; regress y x z^test x, matvl(V) ;; regress y x z, robust^test x z, coef matvlc(V) ;; regress y x z^test x = 1, coef ;; regress y x z^test x, constant ;; regress y x z^test x, con ;; regress y x z^test x z, coef cons ;; anova y g^test g, matvlc(V)
sureg (y x z) (y2 x z)^test [y=y2], matvlc(V) ;; sureg (y x z) (y2 x z)^test [y=y2], cons matvlc(V) ;; sureg (y x z) (y2 x z)^test [y], cons matvlc(V) ;; sureg (y x z) (y2 x z)^test [y2]x, matvlc(V) ;; sureg (y x z) (y2 x z)^test[y2]x, coef ;; sureg (y x z) (y2 x z)^test [y=y2]: x, cons ;; mlogit g x z, baseoutcome(3)^test [a], cons ;; mlogit g x z, baseoutcome(3)^test [a=b], cons ;; logit h x z^test x z, matvlc(V) coef ;; logit h x z^te x = z ;; logit h x z^tes x
sureg (y x z) (y2 x)^test [y=y2] ;; sureg (y x z) (y2 x)^test [y2=y], cons ;; sureg (y x z) (y2 x z, noconstant)^test [y=y2], cons ;; sureg (y x z) (y2 x z, noconstant)^test [y=y2] ;; sureg (y x) (y2 z)^test [y=y2], cons ;; sureg (y x z) (y2 z x)^test [y2=y], cons ;; regress y x z^summarize x if x > 99^test x = r(mean), coef"#;
    m28_run(
        "wave2d_m31_test_options",
        M31_DATA,
        "matrix V = (0)\nreturn clear\nquietly @",
        cases,
        &[
            "round(cond(r(F) < ., r(F), r(chi2)), 1e-6)",
            "round(r(p), 1e-8)",
            "r(df)",
            "r(df_r)",
            "round(V[1,1], 1e-10) + 100 * rowsof(V)",
            "round(V[rowsof(V),1], 1e-10)",
        ],
    );
}

/// Short options of `tabulate` and `tab2`, and `describe using`, by what they
/// leave in `r()`.
#[test]
fn wave2d_m31_tabulate_and_describe_live_parity() {
    m28_run(
        "wave2d_m31_tabulate_and_describe",
        M31_DATA,
        "quietly use m31, clear\nreturn clear\ncapture @",
        r#"tabulate g g2, f ;; tab g g2, fr cel ;; tab g g2, chi fre ;; tab g, fr ;; tab g g2, w ;; tab g, p ;; tab g g2, g ;; tab g g2, t ;; tab g g2, al ;; tab g g2, clr lr ;; tab2 g g2 h, first chi ;; tab2 g g2 h, firsto chi ;; tab2 g g2 h, chi
replace x = 1^describe using m31 ;; describe x y using m31.dta, short ;; describe using m31, varlist ;; describe x using m31, varlist ;; describe zz using m31 ;; describe using nosuch ;; describe using m31, numbers ;; describe using m31, simple ;; describe ;; describe x, varlist ;; recode g (1=5), gen(q)
gen byte b = g^recode b (1=5), gen(q) ;; gen byte b = g^recode b (1=5.5), gen(q) ;; gen byte b = g^recode b g (1=5), gen(q r) ;; gen double d = g / 10^recode d (.1=5), gen(q) ;; gen f = g / 10^recode f (.1/.2=.1), gen(q) ;; gen f = g / 10^recode f (.1/.2=.1) ;; gen f = g / 10^recode f g (1=5), pre(n_) ;; gen f = g / 10^recode f g (.1=5), pre(n_) ;; gen long l = cond(g == 2, 16777217, g)^recode l (1=1.5), gen(q) ;; set type double^recode g (1=5), gen(q)^set type float ;; set type double^recode g (1=.1) (2=5), gen(q)^set type float ;; gen byte b = g^recode b (1=.1) (2=300) (3=5), gen(q) ;; gen byte b = g^gen int i = g^recode i b g (1=300), gen(q r u) ;; gen byte b = g^gen int i = g^recode b i (1=300), gen(q r) ;; gen byte b = g^recode b (1=1.00000001), gen(q) ;; gen byte b = g^recode b (1=1.00000001)"#,
        &[
            "r(N)",
            "r(k) + 1000 * r(width)",
            "round(r(chi2) + 10 * r(gamma) + 100 * r(taub), 1e-7)",
            "round(r(chi2) + r(r), 1e-7)",
            "length(\"`r(varlist)'\") + 100 * length(\"`r(sortlist)'\")",
        ],
    );
}

/// Options and sources that commands take by short or old names, and names of
/// commands and settings the dispatcher did not list, by the data they leave.
#[test]
fn wave2d_m31_short_names_live_parity() {
    let cases = r#"contract g g2, f(n)^summarize n ;; contract g, f(n) p(q)^summarize q ;; contract g, cf(n) cp(q) format(%9.1f)^summarize q ;; contract g h, z^summarize _freq ;; contract g, c(n) ;; contract g, freq(n) percent(q)^summarize q
regress y x^drawnorm a b, n(50) means(e(b)) cov(e(V)) clear seed(7)^summarize a ;; regress y x^drawnorm a b, n(50) means( e(b) ) cov( e(V) ) clear seed(7)^summarize b ;; drawnorm a b, n(50) means(M) cov(S) clear seed(7)^summarize b ;; regress y x^drawnorm a b, n(50) means(e(zz)) cov(e(V)) clear ;; regress y x^drawnorm a b, n(50) means(M) cov(e(b)) clear ;; drawnorm a b, n(50) means(bad) cov(S) clear ;; drawnorm a b, n(50) means(e(b)) cov(S) clear
scatter y x, symbol(O) nodraw ;; scatter y x, s(o) nodraw ;; twoway (scatter y x, symbol(i) mlabel(g)), nodraw ;; line y x, sy(i) nodraw
infile a1-a3 using m31o.raw, clear^summarize a3 ;; infile str12 a1-a3 using m31o.raw, clear ;; infile double a1-a2 a3 using m31o.raw, clear ;; infile double (a1-a2) int t using m31o.raw, clear^summarize a2 ;; infile a01-a03 using m31o.raw, clear^summarize a2 ;; infile a09-a11 using m31o.raw, clear^summarize a11 ;; infile a1-b2 t using m31o.raw, clear ;; infile a3-a1 using m31o.raw, clear ;; infile a1-3 using m31o.raw, clear ;; infile a1-a1 b using m31o.raw, clear ;; infile a1-a+3 using m31o.raw, clear ;; infile a1 b:gl-c using m31o.raw, clear
ano y g ;; anov y g ;; app using m31 ;; cp m31.dta m31c.dta^cp m31.dta m31c.dta ;; ap using m31c ;; logit h x^margin, dydx(x) ;; qby id: gen n = _N^summarize n ;; qbys g: gen n = _N^summarize n ;; beep ;; be ;; poisson w x^xtpois w x, i(id) fe ;; margi, dydx(x) ;; ty m31o.raw ;; mixed[pw=w] y x || id: ;; regress y x^test[x] ;; qbyso g: gen n = 1
set ty double^gen q = 1 / 3^infile a b using m31o.raw, clear^set type float ;; set typ float ;; set t float ;; set mo off ;; set m off ;; set lev 90^regress y x^set level 95 ;; set ob 70 ;; set o 70 ;; set logt text ;; set r off ;; set scrollbufsize 500000 ;; set scrollbuf 500000 ;; set timeout1 60, permanently ;; set timeout1 abc ;; set virtual on ;; set virtual 5 ;; set autotabgraphs on, perm ;; set output proc ;; set nosuch on"#;
    m28_run(
        "wave2d_m31_short_names",
        M31_DATA,
        "quietly use m31, clear\nereturn clear\nquietly count\ncapture @",
        cases,
        // After an error Stata has cleared the data of some commands.
        &[
            "cond(p0 == 0, _N + 1000 * c(k) + 1e6 * (\"`e(cmd)'\" == \"\") * c(width), 0)",
            "cond(p0 == 0, round(r(mean), 1e-7), 0)",
        ],
    );
}

/// Which commands leave `c(changed)` alone, on unchanged and changed data.
#[test]
fn wave2d_m31_data_changed_flag_live_parity() {
    let mut cases = String::new();
    for case in r#"svyset id [pw=w], strata(g);svyset, clear;stset w, failure(h);stset, clear;xi i.g;xi: regress y x i.g;xi: gen q = 1;fvset base 2 g;fvset clear _all;numlabel gl, add;numlabel, remove;regress y x^dfbeta;regress y x^dfbeta, stub(d_);xi, prefix(I_) i.g;xi i.g, prefix(_J);xi, prefix(" "): regress y i.g;xi, prefix(I_) i.g^save m31x, replace^use m31x, clear^xi, prefix(I_): regress y i.g;recode x (77 = 1);recode x (min/max = 1);gen q = 1;sort x;svyset nosuch;stset nosuch;xi: nosuch i.g;describe using m31"#
        .split(';')
    {
        cases += &format!("{case}\nreplace x = 0 in 1^{case}\n");
    }
    m28_run(
        "wave2d_m31_data_changed_flag",
        M31_DATA,
        "quietly use m31, clear\ncapture @",
        &cases,
        &["c(changed)", "c(k)"],
    );
}

/// A private program comes before a short name, but not before a built-in one.
#[test]
fn wave2d_m31_private_programs_and_short_names() {
    let work = tempfile::tempdir().expect("work tempdir");
    let ado = "program m31_sub\nte\nty m31_sub.ado\ncapture app\nglobal rc = _rc\nend\nprogram append\nexit 9\nend\nprogram te\nglobal hit 1\nend\nprogram ty\nexit 9\nend\n";
    std::fs::write(work.path().join("m31_sub.ado"), ado).expect("ado");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    s.run_script("m31_sub\nassert $hit == 1 & $rc == 199\n")
        .expect("run");
}

/// The table of `test, coef`, with the numbers of Stata 19.5.
#[test]
fn wave2d_m31_constrained_coefficients_table() {
    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    s.run_script(M31_DATA).expect("setup");
    s.run_script("quietly regress y x z\n").expect("fit");
    s.take_output();
    s.run_script("test x = z, coef\n").expect("test");
    let shown = s.take_output();
    let table: Vec<_> = shown
        .lines()
        .skip_while(|l| !l.starts_with("Constr"))
        .collect();
    let words = |line: &str| line.split_whitespace().collect::<Vec<_>>().join(" ");
    let rows: Vec<_> = table[2..].iter().map(|line| words(line)).collect();
    let stata = [
        "x | .581546 .0891268 6.52 0.000 .4068607 .7562312",
        "z | .581546 .0891268 6.52 0.000 .4068607 .7562312",
        "_cons | .0796697 .1306425 0.61 0.542 -.1763849 .3357242",
    ];
    assert_eq!(rows, stata, "{shown}");
    s.run_script("test 1e6*x = 1e-6, coef\n").expect("test");
    assert!(s.take_output().contains("x |    1.00e-12\n"));
}

const M32_DATA: &str = r#"clear all
set seed 5
set obs 200
gen id = ceil(_n / 10)
gen x = rnormal()
gen z = rnormal()
gen y = x - 0.5 * z + rnormal()
gen g = mod(_n, 4) + 1
gen b = 1 + (y > -.5) + (y > .8)
gen str2 s = "a" + string(mod(_n * 7, 5))
label define gl 1 "a" 2 "b"
label values g gl
char x[c] "d"
sort id
save m32, replace
program m32_caller
global c1 = _caller()
version 11
global c2 = _caller()
version `=_caller()': m32_inner
end
program m32_inner
global c3 = _caller()
end
"#;

/// How matrix names with a free parameter print, and what `_caller()` is.
#[test]
fn wave2d_m32_parameter_names_and_caller_live_parity() {
    let cases = r#"ologit b x z ;; oprobit b x ;; version 15: ologit b x ;; version 10: ologit b x ;; svyset id^svy: ologit b x
m32_caller ;; version 14: m32_caller ;; version 12: m32_caller ;; version 16: m32_caller
matrix colnames C = /cut1 x /b ;; matrix colnames C = /:cut1 y:x /b"#;
    m28_run(
        "wave2d_m32_parameter_names_and_caller",
        &(M32_DATA.to_string() + "matrix C = (1, 2, 3)\n"),
        "quietly use m32, clear\nquietly regress y x\nmacro drop c1 c2 c3\ncapture @\nscalar rc = _rc\nglobal n1 : colfullnames e(b)\nglobal n2 : colvarlist e(b)\nglobal n3 : colfullnames C",
        cases,
        &[
            "scalar(rc)",
            "strlen(\"$n1\") + 100 * strpos(\"$n1\", \"cut1:_cons\") + 1e4 * strpos(\"$n1\", \" /cut1\")",
            "strlen(\"$n2\") + 100 * strpos(\"$n2\", \"_cons\")",
            "strlen(\"$n3\") + 100 * strpos(\"$n3\", \"/cut1\") + 1e4 * strpos(\"$n3\", \"/b\")",
            "real(\"0$c1\") + 100 * real(\"0$c2\") + 1e4 * real(\"0$c3\")",
        ],
    );
}

/// `/cut1` in `test`, `lincom` and `estimates table`.
#[test]
fn wave2d_m32_free_parameters_in_expressions_live_parity() {
    m28_run(
        "wave2d_m32_free_parameters_in_expressions",
        M32_DATA.split("program").next().expect("data"),
        "quietly use m32, clear\nquietly ologit b x z\nquietly summarize x in 1/9\ncapture @",
        r#"test /cut1 ;; test /cut1 = /cut2 ;; test /cut1 = 0 ;; test /cut1 /cut2 ;; test (/cut1 = 1) (x = 1) ;; test 2*/cut1 = /cut2 ;; test /nosuch ;; test x/2 = z/2 ;; test _b[/cut1] = 0
lincom /cut2 - /cut1 ;; lincom (/cut1 + /cut2)/2 ;; lincom /cut1/2 ;; lincom x + /cut1 ;; lincom /nosuch ;; lincom x/2 + z/2
estimates store m^estimates table m, keep(/cut1) ;; estimates store m^estimates table m, drop(/cut1 x) ;; estimates store m^estimates table m, keep(/nosuch)
test x z, min ;; test x z, mini ;; test x z, minimum ;; test x z, mi ;; test x z, minimum(1)"#,
        &[
            "r(drop) + 10 * r(df)",
            "round(r(chi2), 1e-3)",
            "round(r(estimate), 1e-5)",
            "round(r(se), 1e-5)",
            "c(k)",
        ],
    );
}

/// `gsort, generate()`, words that start with `=` behind `scalar`, the first
/// word of `correlation()`, `foreach ... of any`, and the macro `_sortindex`.
#[test]
fn wave2d_m32_sorting_scalars_and_words_live_parity() {
    let setup = M32_DATA.split("program").next().expect("data").to_string()
        + "program m32_sort, sortpreserve\ngsort -y\nglobal si = `_sortindex'[1]\ngen q = `_sortindex' + 1\nend\nprogram m32_any\nforeach v of any `0' {\nglobal si = \"$si\" + \"1\"\n}\nend\n";
    m28_run(
        "wave2d_m32_sorting_scalars_and_words",
        &setup,
        "quietly use m32, clear\nmacro drop si\nereturn clear\ncapture scalar drop _all\ncapture @\nscalar rc = _rc\nscalar q1 = 0\ncapture scalar q1 = q[1] + 1000 * q[7] + 1e6 * q[200]\ncapture scalar q1 = _b[x]",
        r#"gsort -x, gen(q) ;; gsort g -x, gen(q) ;; gsort -g, gen(q) ;; gsort -g s, generate(q) ;; gsort + g - s, ge(q) ;; gsort -x, g(q) mfirst ;; replace x = . in 5/9^gsort -x, gen(q) ;; replace x = . in 5/9^gsort -x, gen(q) mfirst ;; replace x = . in 5/9^gsort -x, m ;; gsort -g, gen(x) ;; gsort -g, gen(1q) ;; gsort -g, nosuch
scalar l = 5^gen q = scalar(l) ;; scalar li=5^gen q = scalar(li) ;; scalar lis = 2^scalar lis ;; scalar def l = 4^gen q = scalar(l) ;; scalar d = 3^gen q = scalar(d) ;; scalar drop = 3 ;; scalar di ;; scalar dir
xtset id x ;; gen t = _n - 10 * (id - 1)^xtset id t^xtpcse y x, correlation(ar 1) ;; gen t = _n - 10 * (id - 1)^xtset id t^xtpcse y x, c(a) ;; gen t = _n - 10 * (id - 1)^xtset id t^xtpcse y x, c(psar 1) ;; gen t = _n - 10 * (id - 1)^xtset id t^xtpcse y x, c(q) ;; gen t = _n - 10 * (id - 1)^xtset id t^xtgls y x, corr(ar 1) panels(het x)
m32_sort ;; gsort x^m32_sort ;; m32_any a b c ;; m32_any "a b" 3 ;; m32_any"#,
        &[
            "scalar(rc) + 1000 * c(k)",
            // Rows with equal keys are in random order.
            "g[150]",
            "round(scalar(q1), 1e-6)",
            "real(\"0$si\")",
        ],
    );
}

/// More commands that leave `c(changed)` alone.
#[test]
fn wave2d_m32_data_changed_flag_live_parity() {
    let setup = M32_DATA.split("program").next().expect("data").to_string()
        + "program m32_tmp\ntempvar t\nquietly encode s, gen(`t')\nend\nprogram m32_lab\ntempname l\nlabel define `l' 1 \"a\"\nlabel define `l' 2 \"b\", add\nlabel drop `l'\nend\nprogram m32_hold\ntempname h\n_estimates hold `h', restore\nend\n";
    m28_run(
        "wave2d_m32_data_changed_flag",
        &setup,
        "quietly use m32, clear\nquietly regress y x\nestimates store m1\nquietly save m32, replace\ncapture @",
        r#"estimates drop m1 ;; estimates drop _all ;; estimates clear ;; estimates restore m1 ;; _estimates hold h ;; _estimates hold h^_estimates unhold h ;; m32_hold ;; m32_tmp ;; m32_lab ;; encode s, gen(q)
label drop _all ;; label drop gl ;; label define gl 1 "a", modify ;; label values g gl ;; label values g ;; label variable x "" ;; label variable x "ex" ;; char x[c] "d" ;; char x[c] "e" ;; char x[c] ;; char x[f]
replace x = 0 in 1^estimates clear ;; replace x = 0 in 1^m32_tmp ;; replace x = 0 in 1^label drop _all ;; replace x = 0 in 1^label values g gl"#,
        &["c(changed)", "c(k)"],
    );
}

/// The influence statistics of `predict` after `regress`.
#[test]
fn wave2d_m32_influence_statistics_live_parity() {
    let mut cases = String::new();
    for model in [
        "regress y x z i.g in 1/90",
        "regress y x z [fw=g] in 1/90",
        "regress y x [aw=g] in 1/90",
        "regress y x z in 1/90, noconstant",
        "regress y x, robust",
        "areg y x z in 1/90, absorb(g)",
    ] {
        for option in [
            "dfits",
            "dfit",
            "df",
            "welsch",
            "w",
            "covratio",
            "cov",
            "stdr",
            "stdf",
            "std",
            "dfbeta(x)",
            "dfb(2.g)",
            "dfbeta(_cons)",
            "dfbeta(x z)",
            "dfbeta()",
            "dfbeta",
        ] {
            // Rustata refuses this one, because Stata counts a constant that is not there.
            if !(model.contains("noconstant") && option == "dfbeta(x)") {
                cases += &format!("quietly {model}^predict double q, {option}\n");
            }
        }
    }
    cases += "quietly regress y x z in 1/90, mse1^predict double q, covratio\n";
    // Without the outlier the fit is perfect.
    let outlier = "quietly gen o = _n == 3^quietly gen m = mod(_n, 2)^quietly regress o m in 1/4";
    for option in ["dfits", "welsch", "covratio"] {
        cases += &format!("{outlier}^predict double q, {option}\n");
    }
    m28_run(
        "wave2d_m32_influence_statistics",
        M32_DATA.split("program").next().expect("data"),
        "quietly use m32, clear\n@\nscalar rc = _rc\nforeach i in 3 88 150 {\nscalar q`i' = 0\ncapture scalar q`i' = round(q[`i'], 1e-9)\n}\nlocal l \"\"\ncapture local l : variable label q",
        &cases,
        &[
            "scalar(rc)",
            "scalar(q3)",
            "scalar(q88)",
            "scalar(q150)",
            "strlen(\"`l'\")",
        ],
    );
}

/// `dfbeta()` is refused where Stata fits other rows or another constant.
#[test]
fn wave2d_m32_dfbeta_refusals() {
    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    let setup = "set obs 30\ngen x = mod(_n * 37, 61) / 10\ngen d = mod(_n, 3) == 1\n\
        gen e = !d\ngen y = x + mod(_n * 7, 11)\ngen o = 3 * d + 2 + 5 * (_n == 3)\n\
        gen yr = 1980 + _n\ngen double u = (yr - 1990) / 8 + 1e4 * (_n == 7)\n\
        gen double v = u + mod(_n * 7, 11) / 10\n";
    s.run_script(setup).expect("setup");
    for (model, options, rc) in [
        ("y x d in 1/20", "if e(sample), dfbeta(x)", 0),
        ("y x d in 1/20", "in 1/25, dfbeta(x)", 0),
        ("y x d in 1/20", "if x > 2, dfbeta(x)", 199),
        ("y x d in 1/20", "in 1/19, dfbeta(x)", 199),
        ("y x d, noconstant", ", dfbeta(x)", 199),
        ("y x d e, hascons", ", dfbeta(x)", 199),
        // Without row 3 the fit is perfect.
        ("o d", ", dfbeta(d)", 199),
        ("o x d", ", dfbeta(d)", 199),
        ("u yr", ", dfbeta(yr)", 199),
        ("v yr", ", dfbeta(yr)", 0),
        ("o d", ", dfits", 0),
    ] {
        let script = format!("regress {model}\ncapture drop q\npredict q {options}\n");
        let found = s.run_script(&script).map_or_else(|error| error.rc(), |_| 0);
        assert_eq!(found, rc, "{model} {options}");
    }
}

/// Short forms and negative numbers of the directives of `display`, with the
/// text of Stata 19.5.
#[test]
fn wave2d_m32_display_directives() {
    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    for (command, stata) in [
        ("di \"a\" _sk(2) \"b\"", "a  b\n"),
        ("di \"a\" _sk(-2) \"b\"", "ab\n"),
        ("di \"a\" _skip(-200) \"b\"", "ab\n"),
        ("di \"a\" _col(-3) \"b\"", "ab\n"),
        ("di \"a\" _d(3) \"-\" \"b\"", "a---b\n"),
        ("di \"a\" _ne \"b\"", "a\nb\n"),
        ("di \"a\" _con\ndi \"b\"", "ab\n"),
    ] {
        s.run_script(&format!("{command}\n")).expect(command);
        assert_eq!(s.take_output(), stata, "{command}");
    }
    for command in [
        "di \"a\" _dup(-3) \"b\"",
        "di \"a\" _n(-1) \"b\"",
        "di \"a\" _skip(.)",
    ] {
        let error = s.run_script(&format!("{command}\n")).expect_err(command);
        assert_eq!(error.rc(), 198, "{command}");
    }
}

/// The rows of tables of `cut1:_cons`, the name of a cutpoint under version
/// 10, with the names that `esttab` and `outreg2` print in Stata 19.5.
#[test]
fn wave2d_m32_cutpoint_rows_of_tables() {
    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    let setup = "set obs 60\ngen x = mod(_n * 37, 61) / 10\ngen b = 1 + mod(_n + (x > 3), 3)\n\
        regress b x\nestimates store m1\nversion 10: ologit b x\nestimates store m2\n";
    s.run_script(setup).expect("setup");
    for (command, rows) in [
        ("esttab m2 @, tab", "b|x|cut1|_cons|cut2|_cons|N"),
        ("esttab m1 m2 @, tab eqlabels(none)", "x|_cons|cut1|cut2|N"),
        (
            "esttab m1 m2 @, tab eqlabels(none) label",
            "x|Constant|cut1|cut2|Observations",
        ),
        (
            "esttab m2 @, tab eqlabels(none) coeflabels(_cons c cut2:_cons C2)",
            "x|cut1|c|N",
        ),
        (
            "esttab m2 @, tab eqlabels(none) coeflabels(cut2:_cons C2)",
            "x|cut1|C2|N",
        ),
        ("esttab m2 @, tab eqlabels(none) keep(cut1:)", "_cons|N"),
        ("esttab m1 m2 @, tab eqlabels(none) unstack", "x|_cons|N"),
        (
            "outreg2 [m2] @, nonotes noobs nor2",
            "VARIABLES|x|Constant cut1|Constant cut2",
        ),
        (
            "outreg2 [m1 m2] @, nonotes noobs nor2",
            "VARIABLES|x|Constant cut1|Constant cut2|Constant",
        ),
        ("outreg2 [m2] @, nonotes noobs nor2 nocons", "VARIABLES|x"),
    ] {
        let command = command.replace('@', "using o.txt") + " replace\n";
        s.run_script(&command).expect(&command);
        let text = std::fs::read_to_string(work.path().join("o.txt")).expect("o.txt");
        let names = text.lines().filter_map(|line| line.split_once('\t'));
        let names: Vec<&str> = names
            .map(|(name, _)| name)
            .filter(|name| !name.is_empty())
            .collect();
        assert_eq!(names.join("|"), rows, "{command}");
    }
}

/// `hat` and `covratio` after `regress` with iweights, whose sum need not be a whole number.
#[test]
fn wave2d_m33_influence_with_iweights_live_parity() {
    let mut cases = String::new();
    for weight in [
        "g / 3",
        "g",
        "id",
        "1 / (g + .5)",
        "cond(g == 2, 0, .7)",
        "1e6 * g + .3",
    ] {
        for model in [
            "y x z i.g in 1/90",
            "y x in 1/12",
            "y x z in 1/90, noconstant",
            "y x, mse1",
        ] {
            for option in ["hat", "leverage", "covratio"] {
                let model = match model.split_once(',') {
                    Some((model, option)) => format!("{model} [iw=v], {option}"),
                    None => format!("{model} [iw=v]"),
                };
                cases += &format!(
                    "quietly gen double v = {weight}^quietly regress {model}^predict double q, {option}\n"
                );
            }
        }
    }
    m28_run(
        "wave2d_m33_influence_with_iweights",
        M32_DATA.split("program").next().expect("data"),
        "quietly use m32, clear\n@\nscalar rc = _rc\nforeach i in 3 88 {\nscalar q`i' = 0\ncapture scalar q`i' = round(q[`i'], 1e-9)\n}",
        &cases,
        &["scalar(rc)", "scalar(q3)", "scalar(q88)"],
    );
}

/// `dfbeta()` with an outlier that leaves only 1e-14 to 1e-2 of the residual sum of squares to the
/// other rows. Of its own value Stata has only two digits then.
#[test]
fn wave2d_m33_dfbeta_with_outliers_live_parity() {
    let mut cases = String::new();
    for (noise, outlier) in [
        ("1", "-99"),
        ("1", "9999"),
        ("1", "99999"),
        ("1", "999999"),
        (".01", "99999"),
    ] {
        for model in ["x z", "x i.g", "x z in 1/40", "x yr", "x z i.id"] {
            let x = if model == "x yr" { "yr" } else { "x" };
            cases += &format!(
                "quietly gen double v = .05 + .002 * {x} + {noise} * (y - x)^quietly replace v = {outlier} in 3^quietly regress v {model}^predict double q, dfbeta({x})\n"
            );
        }
    }
    // Other coefficients, or two other rows of the outcome that leave the sum of squares as it is.
    let edit = "quietly predict double e, residuals^quietly replace v = v - (2 * e[5] + 1) / (2 * e[6]) in 6^quietly replace v = v + 1 in 5";
    for change in ["m34_repost .1", "m34_repost -1e-3", edit] {
        for model in ["x z", "x i.g", "x z in 1/40"] {
            cases += &format!(
                "quietly gen double v = .002 * x + .01 * (y - x)^quietly replace v = 99999 in 3^quietly regress v {model}^{change}^predict double q, dfbeta(x)\n"
            );
        }
    }
    let setup = M32_DATA.split("program").next().expect("data").to_string()
        + "program m34_repost, eclass\nmatrix b = e(b)\nmatrix b[1, 1] = b[1, 1] + `0'\n\
           ereturn repost b = b\nend\n";
    m28_run(
        "wave2d_m33_dfbeta_with_outliers",
        &setup,
        "quietly use m32, clear\ngen yr = 1980 + mod(_n, 30)\n@\nscalar rc = _rc\nforeach i in 2 28 150 {\nscalar q`i' = round(q[`i'], 1e-9)\n}",
        cases.trim_end(),
        &[
            "scalar(rc)",
            "scalar(q2)",
            "scalar(q28)",
            "scalar(q150)",
            // Stata prints about 1e-304 where the difference is negative, not a missing value.
            "max(sign(q[3]) * round(log10(abs(q[3])), .1), -300)",
        ],
    );
}

/// Everything that `_ms_lf_info` leaves in `r()`, as one text whose hash the cases compare.
const M33_LF_INFO: &str = r#"
scalar rc = _rc
local t "`r(k_lf)'|`r(varlist)'|`r(old)'"
forvalues i = 1/7 {
local t "`t'|`r(lf`i')'|`r(varlist`i')'|`r(k`i')'|`r(freeparm`i')'|`r(cons`i')'"
}
mata: st_numscalar("h", hash1(st_local("t")))"#;

/// `_ms_lf_info`: the linear forms of matrices with all kinds of names, its options and errors.
#[test]
fn wave2d_m33_linear_forms_of_matrices_live_parity() {
    let mut cases = String::new();
    for names in [
        "x z g y:x y:_cons w",
        "x _cons z y:x y:z y:_cons",
        "_cons x _cons y:_cons y:x y:_cons",
        "_cons _cons _cons y:_cons w:_cons w:_cons",
        "y:_cons w:x w:z /l v:q v:_cons",
        "y:x w:x y:x w:x w:z y:z",
        "/cut1 /cut2 y:x y:_cons /cut3 _:x",
        "/:cut1 /:_cons y:/cut1 /x _:x _:_cons",
        "/cut1 /cut1 /cut1 /cut2 /cut2 /cut1",
        "/:o.x /:1b.g /:2o.g /:3.g /:1b.g#co.x /:L2.x",
        "o.x 1b.g 2o.g 3.g 1b.g#co.x 2.g#c.x",
        "o._cons 1bn.g 2.g L.x L2D.x c.x#c.z",
        "e.y var(e.y) y:e.x _:cov(x,z) mean(x) /var(e.y)",
        "r1 c2 y1 c4 c5 c6",
        "é ñandu:x ñandu:é y:b /é _:_cons",
        "_cons:x _cons:_cons x:_cons 1:x 2:x 3:_cons",
        "cut1:_cons cut2:_cons y:x y:_cons lnsig:_cons w:x",
        "_ x _CONS _cons2 x _cons",
        "y:x y:o._cons w:o._cons w:x w:o._cons v:o._cons",
        "_:x _:o.z _:o._cons /:o._cons /:_cons y:o._cons",
        "/mills:lambda /mills:o.lambda y:x /a:2o.g /a:_cons /:c",
        "_:x _:c.x#c.z _:x _:x _:1.g#c._cons _:c._cons",
        "_:x _:x _:x _:x _:x _:1.g#c._cons",
        "y:x y:1._cons w:x w:e._cons v:x v:c._cons",
        "y:x y:2o._cons w:x w:1b._cons v:x v:L._cons",
        "_:x _:/cut1 /:/x /eq:/x /cut2 y:/x",
        "_:/cut1 _:/cut2 /cut3 y:x /y:/x _:/_cons",
    ] {
        cases += &format!("matrix colnames A = {names}^_ms_lf_info, matrix(A)\n");
    }
    cases += r#"_ms_lf_info, mat(A) ;; _ms_lf_info, matrix( A ) ;; _ms_lf_info, matrix("A") ;; _ms_lf_info, matrix(A) row ;; matrix rownames A = y:x^_ms_lf_info, row matrix(A) ;; _ms_lf_info, matrix(B) ;; _ms_lf_info, matrix(B) row ;; _ms_lf_info, matrix(e(b)) ;; _ms_lf_info, matrix(e(V)) ;; _ms_lf_info, matrix() ;; _ms_lf_info ;; version 9: _ms_lf_info ;; matrix A = A[1, 2..3]^_ms_lf_info, matrix(A)
_ms_lf_info, row ;; _ms_lf_info, matrix(e(b)) row ;; _ms_lf_info, matrix(e(V)) row ;; _ms_lf_info, matrix(e(z)) row ;; _ms_lf_info, matrix(e(z)) ;; _ms_lf_info, matrix(z) ;; _ms_lf_info, matrix(z) row ;; _ms_lf_info, matrix ;; _ms_lf_info, matrix(A A) ;; _ms_lf_info, matrix(A') ;; _ms_lf_info, matrix(e(N)) ;; _ms_lf_info, m(A) ;; _ms_lf_info, matrix(A) ro ;; _ms_lf_info, matrix(A) zz ;; _ms_lf_info A ;; _ms_lf_info x ;; _ms_lf_info if x ;; _ms_lf_info in 1 ;; by g, sort: _ms_lf_info ;; _ms_lf ;; ereturn clear^_ms_lf_info ;; ereturn clear^_ms_lf_info, row
ereturn clear^_ms_lf_info, matrix(e(b)) row ;; ereturn clear^_ms_lf_info, matrix(e(V)) row ;; _ms_lf_info, matrix(e(Cns)) ;; _ms_lf_info, matrix(e(Cns)) row ;; _ms_lf_info, matrix(s(b)) ;; _ms_lf_info, matrix(c(b)) row ;; _ms_lf_info, matrix(e(beta)) row ;; m33_post^_ms_lf_info, matrix(e(V)) ;; m33_post^_ms_lf_info, matrix(e(V)) row ;; m33_post C^_ms_lf_info, matrix(e(Cns)) ;; quietly regress y x i.g, robust^_ms_lf_info, matrix(e(V_modelbased)) row ;; quietly regress y i.g^quietly margins g, post^_ms_lf_info, matrix(e(Jacobian)) row"#;
    let setup = M32_DATA.split("program").next().expect("data").to_string()
        + "program m33_old, rclass\nreturn scalar old = 1\nend\n\
           program m33_post, eclass\nmatrix b = (1, 2)\nmatrix colnames b = q:x q:_cons\n\
           if \"`0'\" == \"\" {\nereturn post b\n}\nelse {\nmatrix V = I(2)\n\
           matrix colnames V = q:x q:_cons\nmatrix rownames V = q:x q:_cons\nmatrix C = (1, 0, 3)\n\
           matrix colnames C = q:x q:_cons _Cns:_r\nereturn post b V C\n}\nend\n";
    m28_run(
        "wave2d_m33_linear_forms_of_matrices",
        &setup,
        &("quietly use m32, clear\nquietly regress y x z\nmatrix A = (1, 2, 3, 4, 5, 6)\nmatrix B = I(3)\nmatrix rownames B = y:x y:_cons /cut1\nm33_old\ncapture @"
            .to_string()
            + M33_LF_INFO),
        &cases,
        &["scalar(rc)", "scalar(h)"],
    );
}

/// `_ms_lf_info` after estimation commands, and that a matrix in `r()` is refused.
#[test]
fn wave2d_m33_linear_forms_of_models_live_parity() {
    let cases = r#"regress y x z, noconstant ;; regress y ;; regress y ib2.g##c.x ;; logit b2 x i.g ;; logit b2 x, noconstant offset(z) ;; mlogit b x z ;; mlogit b x, base(2) ;; ologit b x z ;; version 10: ologit b x z ;; oprobit b x i.g ;; poisson b x ;; nbreg b x z ;; tobit y x z, ll(0) ;; heckman y x, select(b2 = x z) ;; heckman y x, select(b2 = x z) twostep ;; biprobit (b2 = x) (b3 = z) ;; sureg (y x z) (b x) ;; reg3 (y x z) (b x) ;; ivregress 2sls y x (z = id) ;; areg y x z, absorb(g) ;; xtset id^xtreg y x z, fe ;; mixed y x || g: ;; truncreg y x, ll(-1) ;; zip b0 x, inflate(z) ;; glm y x z ;; stset id^streg x z, distribution(weibull) ;; stset id^stcox x z ;; mean x z ;; qreg y x z ;; regress y x i.g^margins g, post ;; regress y x i.g^margins, dydx(*) post ;; nl (y = {a} + {b} * x) ;; regress y x^estimates store m1^regress z x^estimates store m2^suest m1 m2"#;
    let setup = M32_DATA.split("program").next().expect("data").to_string()
        + "gen byte b2 = b > 1\ngen byte b3 = mod(_n, 3) == 1\ngen b0 = b - 1\nsave m32, replace\n";
    m28_run(
        "wave2d_m33_linear_forms_of_models",
        &setup,
        &("quietly use m32, clear\nquietly @\ncapture _ms_lf_info".to_string() + M33_LF_INFO),
        cases,
        &["scalar(rc)", "scalar(h)"],
    );
    let work = tempfile::tempdir().expect("work tempdir");
    let mut s = rustata_kernel::session::StataSession::new(work.path());
    s.run_script("set obs 9\ngen x = _n\ngen y = x^2\nregress y x\n")
        .expect("fit");
    s.run_script("matrix A = (1, 2)\nmatrix colnames A = /:1.g|2.h /a:1.g@2.h\n")
        .expect("names");
    for (source, rc) in [("r(table)", 199), ("r(nosuch)", 111), ("A", 199)] {
        let command = format!("_ms_lf_info, matrix({source})\n");
        let error = s.run_script(&command).expect_err(source);
        assert_eq!(error.rc(), rc, "{source}");
    }
}

/// The names of `e(b)`, with their marks for omitted terms, as a number.
const M34_NAMES: &str = "\nscalar rc = _rc\nscalar names = 0\nif !rc {\nlocal t : colfullnames e(b)\n\
     mata: st_numscalar(\"names\", hash1(st_local(\"t\")))\n}";

/// Which of several collinear terms an estimator omits: it tests the variables first and then the
/// interactions, so that `did` stays and a cell of `i.f##i.g` goes, wherever they stand.
#[test]
fn wave2d_m34_order_of_collinear_terms_live_parity() {
    let mut cases = String::new();
    for model in [
        "regress y @",
        "regress y @ [aw=w], robust",
        "regress y @, noconstant",
        "regress y @, vce(jackknife)",
        "rreg y @",
        "areg y @, absorb(id)",
        "areg y @, absorb(id) vce(cluster h)",
        "xtreg y @, fe",
        "xtreg y @, fe vce(cluster id)",
        "xtreg y @, re",
        "xtreg y @, mle",
        "ivregress 2sls y @ (z = e1)",
        "newey y @, lag(1) force",
        "qreg y @",
        "logit b @",
        "probit b @",
        "poisson cnt @",
        "nbreg cnt @, iterate(3)",
        "glm y @",
        "tobit y @, ll(5)",
        "ologit o @",
        "mlogit o @",
        "sureg (y @) (y2 z)",
        "prais y @",
        "mixed y @ || id:, iterate(2)",
        "stcox @",
        "heckman y @, select(b = z) iterate(3)",
        "svy: regress y @",
    ] {
        for terms in ["i.f##i.g did", "i.f##i.g##c.x did x2", "c.x#i.f x2 x"] {
            cases += &format!("{}\n", model.replace('@', terms));
        }
    }
    for terms in [
        "did i.f##i.g",
        "i.g two",
        "i.g#c.x x",
        "x i.g#c.x",
        "ibn.g did i.f",
        "c.x#c.x xx",
        "c.x#c.x i.g xx",
        "i.f#i.g c.x#c.x#c.x xx c.x#c.x i.g",
    ] {
        cases += &format!("regress y {terms}\nareg y {terms}, absorb(id)\nlogit b {terms}\n");
    }
    // Regressors and instruments are tested as one list.
    for lists in [
        "did (e1 = z i.f##i.g)",
        "i.g (e1 = z did i.g#i.f i.f)",
        "x (e1 = z i.g#c.x i.g)",
        "x x2 (e1 = z)",
        "x (e1 = z x2)",
    ] {
        cases += &format!("ivprobit b {lists}, twostep\n");
    }
    cases += "ivregress 2sls y x (e1 = z i.f##i.g did)^assert strpos(e(insts), \" did\")\n";
    // Collinear only within the groups. With clusters of another variable the order of the terms
    // does not count for these: the one that varies least within the groups goes, here the last.
    for terms in [
        "x small z",
        "large i.g x",
        "i.f##i.g tenth",
        "x i.f##i.g##c.x tenth small",
    ] {
        for rest in [
            ", absorb(id) vce(cluster h)",
            " [aw=w], absorb(id) vce(cluster h)",
            ", absorb(id) vce(cluster id)",
        ] {
            cases += &format!("areg y {terms}{rest}\n");
        }
    }
    m28_run(
        "wave2d_m34_order_of_collinear_terms",
        "clear all\nset obs 240\ngen g = mod(_n, 4) + 1\ngen f = 1 + (_n > 120)\n\
         gen byte did = f == 2 & g > 2\ngen byte two = g == 2\n\
         gen double x = mod(_n * 37, 101) / 10\ngen double z = mod(_n * 53, 89) / 9\n\
         gen double x2 = 3 * x + 1\ngen double xx = x^2\ngen double e1 = z + mod(_n * 7, 13)\n\
         gen y = 2 * did + g + f + x + mod(_n * 29, 97) / 20\ngen double y2 = y + z\n\
         gen byte b = y > 9\ngen int cnt = floor(y)\ngen o = 1 + (y > 8) + (y > 11)\n\
         gen h = mod(_n * 7, 9)\n\
         gen w = 1 + mod(_n, 3)\ngen id = ceil(_n / 6)\ngen t = mod(_n - 1, 6) + 1\n\
         gen double small = x / 2 + id\ngen double large = 3 * x - 2 * id\n\
         gen double tenth = did / 10 + id / 7\n\
         xtset id t\nstset y\nsvyset id [pw=w]\n",
        &("quietly @".to_string() + M34_NAMES),
        cases.trim_end(),
        &["scalar(rc)", "scalar(names)", "e(rank)"],
    );
}

/// How much of a regressor's sum of squares may be left when `regress` omits it: 1e-9, but 1e-8 as
/// soon as any term has a factor-variable operator.
#[test]
fn wave2d_m34_limits_of_collinear_regressors_live_parity() {
    let mut cases = String::new();
    for share in ["8e-10", "1.25e-9", "8e-9", "1.25e-8"] {
        for model in [
            "regress y x x2",
            "regress y x2 z x, robust",
            "regress y c.x c.x2 [aw=w]",
            "regress y x x2, vce(cluster id)",
            "regress y x x2 i.g",
            "regress y x x2 2.g, vce(hc3)",
            "regress y x x2 c.z#c.w [fw=w]",
            "rreg y x x2",
            "rreg y x x2 i.g",
            "regress y x x2 i.g, vce(jackknife)",
        ] {
            cases += &format!("gen double x2 = x + sqrt({share}) * left^quietly {model}\n");
        }
    }
    for (x2, model) in [
        ("x + sqrt(8e-10) * left", "regress y x x2, vce(jackknife)"),
        ("x + sqrt(8e-9) * left", "regress y x x2, vce(jackknife)"),
        // Clusters of another variable have a lower limit.
        ("x + sqrt(8e-9) * left + id", "areg y x x2, absorb(id)"),
        (
            "x + sqrt(8e-9) * left + id",
            "areg y x x2, absorb(id) vce(cluster w)",
        ),
        (
            "x + z / 10 + 8e-7 * age + id",
            "areg y x x2 z, absorb(id) vce(cluster w)",
        ),
    ] {
        cases += &format!("gen double x2 = {x2}^quietly {model}\n");
    }
    for terms in [
        "yr yr2",
        "yr2 yr3 yr",
        "yr yr2 yr3 yr4",
        "c.yr##c.yr",
        "c.yr##c.yr##c.yr",
        "i.g##c.yr##c.yr",
        "i.g#c.yr yr3 yr4",
        "yr c.yr#c.yr yr2 i.g",
        "age age2 age3 age4 yr",
    ] {
        cases += &format!("quietly regress y {terms}\n");
    }
    m28_run(
        "wave2d_m34_limits_of_collinear_regressors",
        "clear all\nset obs 240\ngen g = mod(_n, 4) + 1\ngen double x = mod(_n * 37, 101) / 10\n\
         gen double z = mod(_n * 53, 89) / 9\ngen y = g + x + mod(_n * 29, 97) / 20\n\
         gen w = 1 + mod(_n, 3)\ngen id = ceil(_n / 6)\ngen yr = 1980 + mod(_n, 40)\n\
         gen age = 18 + mod(_n * 37, 61)\nforeach v in yr age {\nforeach p in 2 3 4 {\n\
         gen double `v'`p' = `v'^`p'\n}\n}\nquietly summarize x\nscalar all = r(Var)\n\
         quietly regress z x\nquietly predict double left, residuals\nquietly summarize left\n\
         quietly replace left = left * sqrt(all / r(Var))\nsave m34, replace\n",
        &("quietly use m34, clear\n@".to_string() + M34_NAMES),
        cases.trim_end(),
        &["scalar(rc)", "scalar(names)", "round(e(rss), 1e-3)"],
    );
}

/// `areg` with clusters of another variable: of the regressors that are collinear only within the
/// groups the smallest goes, regressors stay that hardly differ within them, and one of a size far
/// from that of the others or of the constant goes, wherever it stands.
#[test]
fn wave2d_m35_areg_omits_by_size_within_groups_live_parity() {
    let mut cases = String::new();
    for terms in [
        // Collinear within the groups.
        "bonus wage total",
        "total bonus wage",
        "wage total bonus",
        "log10_rev log_net tax_pct growth",
        "growth tax_pct log_net log10_rev",
        "i.f##i.g policy",
        "i.f##i.g tenth",
        // Nearly collinear there.
        "fee_k base_rev total_rev",
        "total_rev fee_k base_rev",
        "log_rev log_net tax_pct",
        "bid ask",
        "x bid ask i.g",
        // Of very different size.
        "cell_e11 i.f##i.g",
        "x_e12 x",
        "gdp share",
        "share gdp_m x",
        "x k100 gdp10",
        "gdp x k100",
        "c.gdp_m##c.share",
    ] {
        for rest in [
            ", absorb(id) vce(cluster h)",
            " [aw=w], absorb(id) vce(cluster h)",
            " if t > 2 & h != 4 [pw=w], absorb(id) vce(cluster h)",
        ] {
            cases += &format!("areg y {terms}{rest}\n");
        }
        cases += &format!("areg y {terms}, absorb(id) vce(cluster id)\n");
        cases += &format!("areg y {terms}, absorb(id)\n");
    }
    m28_run(
        "wave2d_m35_areg_omits_by_size_within_groups",
        "clear all\nset obs 400\ngen id = mod(_n - 1, 20) + 1\ngen t = floor((_n - 1) / 20)\n\
         gen h = mod(_n - 1, 17) + 1\ngen w = (1 + mod(_n, 3)) / 4000\nsort id t\n\
         gen f = 1 + (mod(_n, 5) > 2)\ngen g = mod(_n, 4) + 1\n\
         gen double x = sin(_n * .37) + .3 * id\n\
         gen double bonus = mod(_n * 61, 83) / 40\ngen double wage = mod(_n * 53, 97)\n\
         gen double total = wage + 2 * bonus + (10 / 3) * id\ngen double fee_k = bonus / 10\n\
         gen double base_rev = 1000 * wage\n\
         gen double total_rev = base_rev + bonus + (10000 / 3) * id\n\
         gen double log_rev = 10 + mod(_n * 37, 101) / 20\n\
         gen double tax_pct = mod(_n * 41, 89) / 44\n\
         gen double log_net = log_rev + ln(1 - tax_pct / 100)\n\
         gen double log10_rev = log_rev / ln(10)\n\
         bysort id (t): gen double growth = log_rev - log_rev[1]\n\
         gen double policy = 1.5 * (f == 2 & g == 2) + 2 * id\ngen double tenth = policy / 10\n\
         gen double cell_e11 = 1e-11 * (f == 2 & g == 2)\ngen double x_e12 = 1e-12 * x\n\
         gen double bid = 100 + mod(_n * 29, 71) / 3 + id\n\
         gen double ask = bid + .0002 * (1 + mod(_n * 31, 13) / 13)\n\
         gen double gdp = 1e12 * (5 + sin(_n * .7) + id)\ngen double gdp_m = gdp / 1e6\n\
         gen double gdp10 = gdp / 30\ngen double k100 = 100 * cos(_n * 1.9)\n\
         gen double share = .2 + mod(_n * 17, 53) / 100\n\
         gen double y = 1 + wage / 50 + bonus + 2 * (f == 2 & g == 2) + .5 * x + g + 2 * log_rev \
         + 10 * tax_pct + 2000 * (ask - bid) + mod(_n * 19, 23) / 10\n",
        &("capture @".to_string() + M34_NAMES),
        cases.trim_end(),
        &[
            "scalar(rc)",
            "scalar(names)",
            "round(e(rss), 1e-2)",
            "round(_b[_cons], 1e-3)",
        ],
    );
}

/// `regress, vce(jackknife)` first omits what is collinear beside its sum of squares around zero,
/// as `_rmcoll` does, and an omission there changes the test of `regress` itself.
#[test]
fn wave2d_m35_jackknife_omits_by_raw_size_live_parity() {
    let mut cases = String::new();
    for terms in [
        "yr yr2",
        "yr2 yr",
        "x yr yr2 i.g",
        "c.yr##c.yr",
        "c.yr##c.yr i.g",
        "age age2",
        "x twice near",
        "x near twice",
        "x near",
        "big x",
        "x big yr yr2",
        "i.g#c.yr yr2",
    ] {
        for rest in [
            ", vce(jackknife)",
            " [pw=w], vce(jackknife)",
            " if x > 2, vce(jackknife) noconstant",
            " if g != 2, vce(jackknife)",
            ", vce(hc3)",
        ] {
            cases += &format!("regress y {terms}{rest}\n");
        }
    }
    // The first test follows `noconstant`, although `hascons` keeps a constant in the design.
    cases += "regress y x twice near ibn.g, vce(jackknife) noconstant hascons\n";
    m28_run(
        "wave2d_m35_jackknife_omits_by_raw_size",
        "clear all\nset obs 120\ngen g = mod(_n, 4) + 1\ngen double x = mod(_n * 37, 101) / 10\n\
         gen w = 1 + mod(_n, 3)\ngen yr = 1980 + mod(_n, 40)\n\
         gen age = 18 + mod(_n * 37, 61)\ngen double yr2 = yr^2\ngen double yr3 = yr^3\n\
         gen double age2 = age^2\ngen double age3 = age^3\ngen double twice = 2 * x + 3\n\
         gen double near = x + 4e-5 * mod(_n * 17, 23)\ngen double big = 1e6 + mod(_n * 7, 13)\n\
         gen y = g + x + yr / 10 + mod(_n * 29, 97) / 20\n",
        &("capture @".to_string() + M34_NAMES),
        cases.trim_end(),
        &["scalar(rc)", "scalar(names)", "round(e(rss), 1e-3)"],
    );
}

/// `xtreg, fe` with clusters of panels omits like `areg` with clusters of another variable: in
/// varlist order what is collinear in the data, then the smallest of what is collinear within the
/// panels. Regressors stay that hardly differ there.
#[test]
fn wave2d_m36_xtreg_fe_cluster_omits_by_size_within_panels_live_parity() {
    let mut cases = String::new();
    for terms in [
        // Collinear within the panels.
        "total bonus wage",
        "log10_rev log_net tax_pct growth",
        "i.f##i.g policy lasting",
        // Nearly collinear there.
        "total_rev fee_k base_rev",
        "x bid ask i.g",
        // Of very different size.
        "cell_e11 i.f##i.g",
        "x_e12 x",
        "gdp x k100",
        "c.gdp_m##c.share",
    ] {
        for rest in [
            ", fe vce(cluster h)",
            " if t > 2 & h != 4 [pw=w], fe vce(cluster h)",
            ", fe vce(cluster id)",
        ] {
            cases += &format!("xtreg y {terms}{rest}\n");
        }
    }
    m28_run(
        "wave2d_m36_xtreg_fe_cluster_omits_by_size_within_panels",
        "clear all\nset obs 400\ngen id = ceil(_n / 10)\ngen t = mod(_n - 1, 10) + 1\n\
         gen h = ceil(id / 3)\ngen w = 1 + mod(id, 3)\nxtset id t\n\
         gen f = 1 + (mod(_n, 5) > 2)\ngen g = mod(_n, 4) + 1\n\
         gen double x = sin(_n * .37) + .3 * id\ngen double lasting = 3 * mod(id, 7)\n\
         gen double bonus = mod(_n * 61, 83) / 40\ngen double wage = mod(_n * 53, 97)\n\
         gen double total = wage + 2 * bonus + (10 / 3) * id\ngen double fee_k = bonus / 10\n\
         gen double base_rev = 1000 * wage\n\
         gen double total_rev = base_rev + bonus + (10000 / 3) * id\n\
         gen double log_rev = 10 + mod(_n * 37, 101) / 20\n\
         gen double tax_pct = mod(_n * 41, 89) / 44\n\
         gen double log_net = log_rev + ln(1 - tax_pct / 100)\n\
         gen double log10_rev = log_rev / ln(10)\n\
         bysort id (t): gen double growth = log_rev - log_rev[1]\n\
         gen double policy = 1.5 * (f == 2 & g == 2) + 2 * id\n\
         gen double cell_e11 = 1e-11 * (f == 2 & g == 2)\ngen double x_e12 = 1e-12 * x\n\
         gen double bid = 100 + mod(_n * 29, 71) / 3 + id\n\
         gen double ask = bid + .0002 * (1 + mod(_n * 31, 13) / 13)\n\
         gen double gdp = 1e12 * (5 + sin(_n * .7) + id)\ngen double gdp_m = gdp / 1e6\n\
         gen double k100 = 100 * cos(_n * 1.9)\n\
         gen double share = .2 + mod(_n * 17, 53) / 100\n\
         gen double y = 1 + wage / 50 + bonus + 2 * (f == 2 & g == 2) + .5 * x + g + 2 * log_rev \
         + 10 * tax_pct + 2000 * (ask - bid) + mod(_n * 19, 23) / 10\n",
        &("capture @".to_string() + M34_NAMES),
        cases.trim_end(),
        &[
            "scalar(rc)",
            "scalar(names)",
            "round(e(rss), 1e-2)",
            "e(rank)",
            "round(_b[_cons], 1e-3)",
        ],
    );
}

/// `regress, hascons` tests its regressors like `noconstant` and then `_cons`, which goes if they
/// nearly span it, as a year and its square do.
#[test]
fn wave2d_m36_hascons_omits_a_nearly_spanned_constant_live_parity() {
    let mut cases = String::new();
    for terms in [
        "yr2 x yr",
        "c.yr##c.yr gdp",
        "yr",
        "d1 d2 d3 x",
        "ibn.g yr yr2",
        // The others leave 5e-8 or 2e-10 of the constant.
        "x sum5e8",
        "i.g x sum5e8",
        "x sum2e10",
        // Collinear beside sums of squares around zero, not around the mean.
        "x log_rev log_net",
        "log_net tax_pct log_rev i.g",
        "shifted z",
    ] {
        for rest in [", hascons", " [aw=w], hascons", ", hascons vce(jackknife)"] {
            cases += &format!("regress y {terms}{rest}\n");
        }
    }
    // The rounding of Stata decides over `e(rank)` if less is left of the constant.
    for terms in ["yr2 x yr", "c.yr##c.yr gdp", "ibn.g yr yr2"] {
        cases += &format!("regress y {terms}, hascons vce(hc3)\n");
    }
    m28_run(
        "wave2d_m36_hascons_omits_a_nearly_spanned_constant",
        "clear all\nset obs 120\ngen g = mod(_n, 3) + 1\ngen w = 1 + mod(_n, 4)\n\
         gen double z = mod(_n * 53, 89) / 9\ngen double x = mod(_n * 37, 101) / 10\n\
         gen double sign = 1 - 2 * mod(_n, 2)\ngen yr = 1980 + mod(_n, 40)\n\
         gen double yr2 = yr^2\ngen double gdp = 1e6 * (5 + sin(_n * 1.7))\n\
         gen d1 = g == 1\ngen d2 = g == 2\ngen d3 = g == 3\n\
         gen double sum5e8 = 1 + x + sqrt(5e-8) * sign\n\
         gen double sum2e10 = 1 + x + sqrt(2e-10) * sign\n\
         gen double log_rev = 14 + sin(_n * .29)\ngen double tax_pct = mod(_n * 41, 89) / 99\n\
         gen double log_net = log_rev + ln(1 - tax_pct / 1000)\n\
         gen double shifted = 1e6 + z\n\
         gen double y = g + x + yr / 10 + mod(_n * 29, 97) / 20\n",
        &("capture @".to_string() + M34_NAMES),
        cases.trim_end(),
        &[
            "scalar(rc)",
            "scalar(names)",
            "round(e(rss), 1e-3)",
            "round(e(mss), 1e-3)",
            "e(rank)",
            "e(df_m)",
        ],
    );
}

/// `e(rank)` does not count a coefficient with a standard error below about 3e-10, as that of GDP
/// in dollars. With a robust VCE the test of the model then has fewer terms, and no `e(F)`.
#[test]
fn wave2d_m36_rank_leaves_out_tiny_variances_live_parity() {
    let mut cases = String::new();
    for terms in ["gdp x", "x gdp_m", "x gdp i.g", "c.gdp##c.x", "stamp x"] {
        for model in [
            "regress y @",
            "regress y @ [aw=w], robust",
            "regress y @, vce(cluster id)",
            "regress y @, noconstant vce(hc3)",
            "regress y @, vce(jackknife)",
            "areg y @, absorb(id)",
            "areg y @, absorb(id) robust",
            "areg y @, absorb(id) vce(cluster h)",
        ] {
            cases += &model.replace('@', terms);
            cases.push('\n');
        }
    }
    cases += "regress y yr yr2\nregress y yr yr2 z\nregress y utm_n utm_e\nregress y x price\n\
              areg y x price, absorb(id) vce(cluster h)\n";
    m28_run(
        "wave2d_m36_rank_leaves_out_tiny_variances",
        "clear all\nset obs 600\ngen id = ceil(_n / 15)\ngen t = mod(_n - 1, 15) + 1\n\
         gen h = ceil(id / 2)\ngen g = mod(_n, 4) + 1\ngen w = 1 + mod(_n, 3)\n\
         gen yr = 1999 + t\ngen double yr2 = yr^2\ngen double x = mod(_n * 37, 101) / 10\n\
         gen double z = mod(_n * 53, 89) / 9\ngen double gdp = 1e10 * (5 + sin(_n) + id / 9)\n\
         gen double gdp_m = gdp / 1e6\ngen double utm_n = 4500000 + 30 * x\n\
         gen double utm_e = 585000 + 4 * z\ngen double stamp = 1.5e12 + 86400000 * (_n - 1)\n\
         gen double price = 1e-6 * z\n\
         gen double y = x + z + sin(_n * 2.3) + mod(id, 5) + .1 * t\n",
        "capture @",
        cases.trim_end(),
        &["e(rank)", "e(df_m)", "e(F) < .", "round(e(F), .1)"],
    );
}

/// `predict, cooksd` and `dfbeta()` count the terms of the model, not `e(rank)`. An exact fit has no
/// Cook's distance.
#[test]
fn wave2d_m36_influence_counts_tiny_variances_live_parity() {
    m28_run(
        "wave2d_m36_influence_counts_tiny_variances",
        "clear all\nset obs 60\ngen g = mod(_n, 5)\ngen double x = mod(_n * 37, 101) / 10\n\
         gen double gdp = 1e10 * (5 + sin(_n))\ngen double twice = 2 * x\n\
         gen yr = 1980 + mod(_n, 40)\ngen double yr2 = yr^2\ngen one = 1\n\
         gen double y = 5 + sin(_n) + x + g + mod(_n * 29, 97) / 20\n\
         program define zero, eclass\nmatrix V = e(V)\nmatrix V[1, 1] = J(1, 3, 0)\nmatrix V[1, 1] = J(3, 1, 0)\n\
         ereturn repost V = V\nend\n",
        "capture drop p\ncapture @\nscalar rc = _rc\nscalar m = .\ncapture summarize p\n\
         if _rc == 0 scalar m = r(mean) + r(sd)",
        "regress y gdp x^predict double p, dfbeta(x)\n\
         regress y gdp, noconstant^predict double p, cooksd\n\
         regress y i.g gdp x twice^predict double p, cooksd\n\
         areg y gdp x, absorb(g)^predict double p, cooksd\n\
         areg twice x, absorb(g)^predict double p, cooksd\n\
         regress y one gdp x, hascons^zero^predict double p, cooksd\n\
         regress y gdp x^zero^predict double p, cooksd\nregress y yr yr2^predict double p, cooksd",
        &["scalar(rc)", "round(scalar(m), 1e-7)"],
    );
}

/// `pcorr` is arithmetic on the `regress` of its list, which stays in `e()`, and says r(102) if that
/// has an `e(rank)` below 3.
#[test]
fn wave2d_m36_pcorr_reads_its_regression_live_parity() {
    m28_run(
        "wave2d_m36_pcorr_reads_its_regression",
        "clear all\nset obs 120\ngen t = _n\ntsset t\ngen g = mod(_n, 3)\ngen w = 1 + mod(_n, 3)\n\
         gen double u = mod(_n * 37, 101) / 10\ngen double v = mod(_n * 53, 89) / 9\n\
         gen double z = mod(_n * 31, 71) / 9\ngen double twice = 2 * u + 1\ngen five = 5\n\
         gen double lagged = 2 * L.u\ngen double gu = (g == 1) * u\n\
         gen double utm_n = 4500000 + 30 * u\ngen double utm_e = 585000 + 4 * v\n\
         gen double stamp = 2e12 + 1e6 * u\ngen double stamp2 = 2e12 + 1e6 * v\n\
         gen double yr = 1980 + mod(_n, 40)\ngen double yr2 = yr^2\n\
         gen double y = u + v / 2 + z / 3 + mod(_n * 29, 97) / 20\ngen double sum = u + 2 * v\n\
         gen double y100 = 100 * y\ngen double gdp = 1e10 * (5 + sin(_n))\n",
        "quietly regress y t\nquietly summarize t\nmatrix A = J(1, 1, 0)\nmatrix B = A\n\
         capture pcorr @\nscalar rc = _rc\ncapture matrix A = r(p_corr)\ncapture matrix B = r(sp_corr)\n\
         local rows : rowfullnames A\nmata: st_numscalar(\"rows\", hash1(st_local(\"rows\")))\n\
         matrix one = J(1, rowsof(A), 1)\nforeach m in A B {\nscalar sum`m' = 0\n\
         forvalues i = 1/`=rowsof(A)' {\nif `m'[`i', 1] < . scalar sum`m' = sum`m' + `i' * `m'[`i', 1]\n}\n}",
        "y u v\ny z u u v\ny ibn.g u\ny gu u i.g#c.u v\ny lagged L.u v\ny gdp gdp u v\ny100 gdp u v\ny y v\ny twice u v z\n\
         y u v five\ny u twice\nfive u v\nsum u v\ny utm_n utm_e\ny stamp stamp2 z\ny yr yr2\n\
         y yr yr2 z\ny u v [aw=w]\ny u v [fw=w]\ny u v [pw=w]\ny u v [fw=w/2]\ny u v [aw=2-w]\n\
         y u v z if z > 3 in 5/80 [aw=w]\ny u v if t < 4\ny u v if t < 1\ny u v ,\n\
         y u\ny u nosuch\ny u-z",
        &[
            "scalar(rc)",
            "scalar(rows)",
            "round(scalar(sumA), 1e-6)",
            "round(scalar(sumB), 1e-6)",
            "r(N)",
            "r(df)",
            "e(rank)",
            "e(N)",
            "round(e(rss), 1e-4)",
            "\"`e(cmd)'\" == \"regress\"",
        ],
    );
}

const M37_DATA: &str = "clear all\nset obs 60\ngen g = mod(_n, 5) + 1\ngen h = ceil(_n / 6)\n\
    gen w = 1 + mod(_n, 3)\ngen one = 1\ngen double x = mod(_n * 37, 101) / 10\n\
    gen double z = mod(_n * 53, 89) / 9\ngen double e = mod(_n * 29, 97) / 48 - 1\n\
    gen double yr = 1980 + mod(_n, 40)\ngen double yr2 = yr^2\ngen double big = 1e5 + z\n\
    gen double exact = 3 + 2 * x - z\ngen double low = exact + 6e-7 * e\n\
    gen double over = exact + 2e-6 * e\ngen double low_g = 40 * g + low\n\
    gen double tiny = 1e-14 * (exact + 4 * e)\ngen flat = 5\ngen flat_g = 7 * g\n\
    gen double high = 1e7 + low\nquietly regress e x z\npredict double edge, residuals\n\
    scalar rss = e(rss)\nquietly regress exact x z\n\
    replace edge = exact + sqrt(9.97e-15 * e(mss) / rss) * edge\n";

/// Up to 1e-14 of the total sum of squares, `regress` and `areg` take residuals for rounding and
/// post zeros without an `e(ll)`. A robust `e(V)` stays, and so do the residuals with clusters of
/// another variable than the absorbed one. A tiny outcome is as good as any.
#[test]
fn wave2d_m37_exact_fits_post_zeros_live_parity() {
    let robust = [
        "regress @ x z, vce(robust)",
        "regress @ x z, vce(cluster h)",
        "regress @ x z, vce(hc3)",
        "regress @ x z [pw=w]",
        "regress @ x z, noconstant tsscons robust",
        "areg @ x z, absorb(g) vce(robust)",
        "areg @ x z [pw=w], absorb(g)",
        "areg @ x z, absorb(g) vce(cluster g)",
        "areg @ x z, absorb(g) vce(cluster h)",
    ];
    let plain = [
        "regress @ x z",
        "regress @ x z, noconstant",
        "regress @ one x z, hascons",
        "regress @ x z, mse1",
        "regress @ x z [fw=w]",
        "regress @ x z [aw=w], beta",
        "regress @ x z [iw=w]",
        "regress @ i.g x z",
        "areg @ x z, absorb(g)",
        "areg @ x z [aw=w], absorb(g)",
        "areg @ x z [fw=w] if z > 1, absorb(h)",
    ];
    let mut cases = String::new();
    for y in ["low", "over", "low_g", "exact", "tiny", "flat", "flat_g"] {
        let noisy = y.starts_with("low") || y == "over";
        for model in plain.iter().chain(robust.iter().filter(|_| noisy)) {
            cases += &model.replace('@', y);
            cases.push('\n');
        }
    }
    // Just above the limit, and fits without a degree of freedom left.
    cases += "regress edge x z\nregress edge x z, robust\nareg exact x in 1/6, absorb(g)\n\
        areg low_g in 1/5, absorb(g)\nareg exact x [aw=w] in 1/6, absorb(g)\n\
        areg exact x in 1/6, absorb(g) vce(robust)\nareg exact x in 1/7, absorb(g)\n\
        regress low x z in 1/3\nregress exact x i.g in 1/6\n";
    m28_run(
        "wave2d_m37_exact_fits_post_zeros",
        M37_DATA,
        "capture @\nmatrix V = e(V)",
        cases.trim_end(),
        &[
            "(e(rss) == 0) + 2 * (e(rmse) == 0) + 4 * (trace(V) == 0) + 8 * (e(rank) > 0) \
             + 16 * (e(F) < .) + 32 * (e(ll) < .) + 64 * (e(ll_0) < .) + 128 * (e(mss) > 0) \
             + 256 * (e(F_absorb) < .)",
            "round(e(r2), 1e-9)",
            "round(e(r2_a), 1e-9)",
        ],
    );
}

/// `predict` after an exact fit: the leverage comes from the fit, whatever happened to the data
/// since, and studentized residuals are zero.
#[test]
fn wave2d_m37_exact_fits_predict_live_parity() {
    let mut cases = String::new();
    for model in [
        "regress low x z",
        "regress low yr yr2 x z",
        "regress exact yr yr2 x z",
        "regress low x big if h > 1",
        "regress exact x big",
        "regress low x z [aw=w]^drop w",
        "regress exact x z [aw=w]^replace w = 4 - w",
        "regress low x z^keep in 1/30",
        "regress exact x z^replace x = x + e in 1/9",
        "regress low x z^estimates store A^regress x z^estimates restore A",
        "regress low x z in 1/4",
        "regress low x z in 1/5",
        "regress tiny x z",
        "areg low_g x z, absorb(g)",
        "areg low_g yr yr2 x [aw=w], absorb(g)^drop g w",
        "areg exact x z, absorb(g)",
    ] {
        cases += &format!("{model}^predict double p, hat\n");
    }
    for stat in "leverage stdp stdr stdf rstandard rstudent cooksd dfits welsch covratio".split(' ')
    {
        for model in [
            "regress low x z",
            "regress low x z if h > 1, noconstant",
            "regress over x z",
            "regress high x z",
            "areg low_g x z, absorb(g)",
        ] {
            cases += &format!("{model}^predict double p, {stat}\n");
        }
    }
    m28_run(
        "wave2d_m37_exact_fits_predict",
        M37_DATA,
        "preserve\ncapture @\nscalar rc = _rc\nscalar m = .\nscalar n = .\n\
         capture summarize p\nif _rc == 0 scalar n = r(N)\n\
         if _rc == 0 scalar m = r(mean) + r(max)\nlocal posted : e(matrices)\nrestore",
        cases.trim_end(),
        &[
            "scalar(rc)",
            "scalar(n)",
            "round(scalar(m), 1e-6)",
            "wordcount(\"`posted'\")",
        ],
    );
}

const M38_DATA: &str = "clear all\nset obs 120\ngen id = ceil(_n / 5)\ngen state = ceil(id / 3)\n\
    gen year = 2000 + _n - (id - 1) * 5\ngen birth = 1950 + mod(id * 17, 31)\n\
    gen age = year - birth\ngen school = 10 + mod(id, 7)\ngen exper = age - school\n\
    gen w = 1 + mod(id, 3)\ngen f = 1 + mod(_n, 2)\ngen u = mod(_n * 37, 121)\n\
    gen double x = mod(_n * 37, 101) / 25 - 2\ngen double z = mod(_n * 53, 89) / 9\n\
    gen double big = 1000 * id + x\ngen double both = 3 * x + id\ngen double third = x / 3 + id / 7\n\
    gen float rough = x + id / 10\ngen double e = mod(_n * 29, 97) / 48 - 1\n\
    gen double y = x / 2 + z / 9 + e + id / 10\ngen double k = mod(_n * 11, 7)\n\
    gen double exact = 3 + 2 * x - z\ngen double near = exact + 1e-9 * (e + 0.001)\ngen double exact_id = exact + id\ngen double xz = x + z\n\
    gen double gdp = x * 3e9\ngen double low = y / 100\ngen double high = y * 100\n\
    gen double far = 1e8 + x\ngen double off = 1e8 + z\ngen double left = 2 * far - 2 * off + 1e-7 * e\n\
    quietly xtset id year\n";

/// Regressors that are equal within the groups, up to a multiple: with clusters of another variable
/// the last bits of a QR decomposition choose the one that stays, whatever its place in the list.
#[test]
fn wave2d_m38_ties_within_groups_live_parity() {
    let lists = [
        "year age",
        "age year",
        "exper year age",
        "age x school year z",
        "x big both",
        "both z big x",
        "rough x big z",
        "i.year age",
        "c.x##c.year c.x#c.age age",
        "year age x if year > 2001",
    ];
    let mut cases = String::new();
    for list in lists {
        let (terms, rows) = list.split_once(" if ").map_or((list, ""), |(t, r)| (t, r));
        let rows = if rows.is_empty() {
            String::new()
        } else {
            format!(" if {rows}")
        };
        for weight in ["", " [aw=w]"] {
            cases += &format!("xtreg y {terms}{rows}{weight}, fe vce(cluster state)\n");
        }
        for weight in ["", " [aw=f]", " [pw=w]", " [fw=w]"] {
            cases += &format!("areg y {terms}{rows}{weight}, absorb(id) vce(cluster state)\n");
        }
        cases += &format!("sort u^xtreg y {terms}{rows}, fe vce(cluster state)\n");
        cases += &format!("sort u^areg y {terms}{rows}, absorb(id) vce(cluster state)\n");
    }
    m28_run(
        "wave2d_m38_ties_within_groups",
        M38_DATA,
        "sort id year\ncapture @\nmatrix b = e(b)\nscalar kept = 0\n\
         forvalues i = 1/`=colsof(b)' {\nscalar kept = 2 * kept + (b[1, `i'] != 0)\n}",
        cases.trim_end(),
        &["scalar(kept)", "round(e(rss), 1e-6)"],
    );
}

/// After ordinary least squares `test` goes by `(X'WX)^-1`: the units of the outcome do not matter,
/// and an exact fit has restrictions but no `F`. After anything else it goes by `e(V)`.
#[test]
fn wave2d_m38_test_variance_limit_live_parity() {
    let tests = ["test gdp = 0", "testparm gdp z"];
    let mut cases = String::new();
    for y in ["low", "high"] {
        for fit in [
            "regress @ gdp z [aw=w]",
            "regress @ gdp z, mse1",
            "regress @ gdp z, robust",
            "areg @ gdp z, absorb(id)",
            "areg @ gdp z, absorb(id) vce(cluster id)",
            "xtreg @ gdp z, fe",
            "xtreg @ gdp z, re",
            "prais @ gdp z",
        ] {
            for test in tests {
                cases += &format!("{}^{test}\n", fit.replace('@', y));
            }
        }
        for change in [
            "matrix V = e(V)^change repost V = V",
            "matrix b = 2 * e(b)^change repost b = b",
            "matrix b = e(b)^matrix V = e(V)^change post b V",
            "estimates store A^regress y x^estimates restore A",
        ] {
            cases += &format!("regress {y} gdp z^{change}^test gdp z\n");
        }
        let post = "matrix b = e(b)^matrix V = e(V)^change post b V, noclear";
        for fit in [
            "regress @ gdp z",
            "areg @ gdp z, absorb(id)",
            "xtreg @ gdp z, fe",
            "rreg @ gdp z",
        ] {
            cases += &format!(
                "{0}^test gdp z\n{0}^{post}^test gdp z\n",
                fit.replace('@', y)
            );
        }
        cases += &format!("bootstrap, reps(5) seed(1): rreg {y} gdp z^test gdp z\n");
        cases += &format!("jackknife: anova {y} c.gdp c.z k^test gdp\n");
    }
    cases += "anova y c.gdp c.z k^test gdp\n";
    cases += "anova exact c.x c.z k^test x\nanova exact c.x c.z k^test x = z\n";
    for fit in [
        "regress exact x z xz",
        "regress exact x z i.k",
        "regress exact x z [aw=w]",
        "regress exact x z xz, robust",
        "regress exact x z, mse1",
        "areg exact_id x z xz, absorb(id)",
        "xtreg exact_id x z xz, fe",
        "xtreg exact_id x z, fe vce(cluster state)",
        "regress y x z in 1/3",
        "regress exact x z^matrix V = e(V)^change repost V = V",
        "regress exact x z^matrix b = 2 * e(b)^change repost b = b",
        "regress exact x z^estimates store A^regress y x^estimates restore A",
    ] {
        for test in ["test (x = 0) (z = 0) (x = z)", "test _cons"] {
            cases += &format!("{fit}^{test}\n");
        }
    }
    m28_run(
        "wave2d_m38_test_variance_limit",
        &format!("{M38_DATA}program change, eclass\nereturn `0'\nend\n"),
        "mata: st_rclear()\ncapture @",
        cases.trim_end(),
        &[
            "r(df)",
            "r(drop) + 2 * (r(dropped_1) < .) * r(dropped_1) + 16 * (r(dropped_2) < .) * r(dropped_2)",
            "round(r(F), 1e-6)",
            "round(r(chi2), 1e-6)",
        ],
    );
}

/// Studentized residuals after an exact fit whose terms cancel, and `predict` once `e(V)` is
/// replaced: the leverage is zero then.
#[test]
fn wave2d_m38_exact_fit_residuals_live_parity() {
    let mut cases = String::new();
    for fit in [
        "regress left far off",
        "regress left far off [aw=w]",
        "regress near x z^matrix V = e(V)^change repost V = V",
    ] {
        for stat in ["rstudent", "dfits", "welsch", "stdp", "cooksd"] {
            cases += &format!("{fit}^predict double p, {stat}\n");
        }
    }
    cases += "regress near x z^predict double p, hat\n";
    cases += "regress near x z^matrix V = e(V)^change repost V = V^predict double p, hat\n";
    cases += "xtreg near x z, fe^matrix b = e(b)^matrix V = e(V)^change post b V, noclear^xtreg\n";
    m28_run(
        "wave2d_m38_exact_fit_residuals",
        &format!("{M38_DATA}program change, eclass\nereturn `0'\nend\n"),
        "capture drop p\ncapture @\nscalar rc = _rc\nscalar n = .\nscalar m = .\n\
         capture summarize p\nif _rc == 0 scalar n = r(N)\nif _rc == 0 scalar m = r(mean)",
        cases.trim_end(),
        &[
            "scalar(rc)",
            "scalar(n)",
            "round(scalar(m), 1e-6)",
            "strpos(\"`: e(macros)'\", \"posted\")",
        ],
    );
}

/// Every bit of `hqrdp()` with one pinned column, whose arithmetic changes with the number of rows
/// and with the place of a column.
#[test]
fn wave2d_m38_one_pinned_column_live_parity() {
    let setup = "clear all\nmata:\nreal scalar bits(real matrix X)\n{\n\
        real matrix unit\nunit = 2 :^ (floor(ln(abs(X) + (X :== 0)) / ln(2)) :- 52)\n\
        return(sum(mod(abs(X) :/ unit, 65536) :* (mod(1::rows(X), 97) * (1..cols(X)))))\n}\n\
        void pinned(real scalar n, real scalar k, real scalar constant)\n{\n\
        real matrix X, H, tau, R\nreal rowvector p\n\
        X = 3 :+ mod((1::n) * (7919 :* (1..k)) :+ (1::n):^2 * (104729 :+ 31 :* (1..k)), 1048573) :/ 99991\n\
        X[., 2] = (constant == 1 ? J(n, 1, 1) : X[., 2] / 10^constant)\np = J(1, k, 0)\np[2] = 1\nH = tau = R = .\n\
        hqrdp(X, H, tau, R, p)\nst_numscalar(\"r\", bits(R))\nst_numscalar(\"h\", bits(H))\n\
        st_numscalar(\"tau\", bits(tau))\nst_numscalar(\"p\", p * (10 :^ (0::k-1)))\n}\nend\n";
    let mut cases = String::new();
    for rows in [1, 2, 9, 20, 21, 64, 65, 200] {
        for cols in [2, 5, 8] {
            for constant in [0, 1] {
                cases += &format!("mata: pinned({rows}, {cols}, {constant})\n");
            }
        }
    }
    // The squares of these are too small for a plain dot product, or just large enough.
    cases += "mata: pinned(200, 3, 156)\nmata: pinned(200, 3, 148)\nmata: pinned(200, 3, 146)\n";
    m28_run(
        "wave2d_m38_one_pinned_column",
        setup,
        "capture @",
        cases.trim_end(),
        &["scalar(r)", "scalar(h) + scalar(tau)", "scalar(p)"],
    );
}

/// Patterns for `regex_bracket_table`, whose bracket expressions the `regex` crate would read in its
/// own way: `[`, a leading `]`, `&&`, `--` and `~~`, dashes, escapes, classes and braces.
const REGEX_BRACKET_PATTERNS: &str = r#"[[] [[]b [^[] [x[] [([] [][()] [][] [[][0-9]+[]] [^][] ^[^]]$ [\[]b \[b []] [^]] a] [a[] [[-a] [a-[] [a-]] [a-]b
[~~] [a~~b] [~~a]b [a&b] [&-a] [&-] [-&] [x&-z] [\w&-c] [a][&-c] [a-c&-] [a&-[b]] [\-&-c] [a-c] [a-] [-a] [^-a] [^-] [a\-c] [a-c-] [a-c-e] [\w-] [-\w] [\w.-] [\w-.] [--a] [---] [c-a] [.] [$] [^$] [a^] [\^a]
[\\] [/\] [\\-a] [a-\\] [\]] [\]a] [\d] [^\d] [\D\S] [\s\S] [^\s\S] [\W\D] [^\W_] [\n] [^\n] [\t.] [\.] [\5] [\y] [\e] [\a] [\
[[:alpha:]] [^[:alpha:]] [[:^alpha:]] [[:ALPHA:]] [[:digit:]-] [[:digit:]-a] [[:punct:]] [^[:space:]] [[:blank:]] [[:alpha:] [:alpha:] [[:alnum:]_]+ [[:upper:][:digit:]]
{ {a} a{ {a}} \{a\} a{1} a{1,} a{1,2}b a{,1} a{1}{1} a+* a??b ^* \b+ b. .c ^c b$ ^a.*d$ b[^x]c \y \_ (a|b)[[] [[](a|b)
"#;

/// Compares `functions` (one line of Stata or Mata per pattern list) on every pattern and text: one
/// observation for each pattern with the answers for all texts. `!` is a line end in a pattern.
fn regex_bracket_table(name: &str, extra: &[&str], calls: &str) {
    let list: Vec<_> = REGEX_BRACKET_PATTERNS
        .split_whitespace()
        .chain(extra.iter().copied())
        .map(|p| format!("\"{p}\""))
        .collect();
    let mut patterns = String::new();
    for part in list.chunks(12) {
        patterns += &format!("P = P \\ ({})\n", part.join(" \\ "));
    }
    let script = format!(
        r#"clear all
mata:
P = J(0, 1, "")
{patterns}P = subinstr(P, "!", char(10))
S = "a[b" \ "[1]" \ "x&&y" \ "a-b" \ "a]b" \ "{{a}}" \ "(~^\/" \ "a.b_" \ "Ae é5" \ ("ab" + char(10) + "cd") \ "+,-." \ "$ y"
n = rows(P)
k = rows(S)
st_addobs(n * k)
(void) st_addvar("str80", ("p", "s"))
st_sstore(., "p", P[ceil((1::n * k) / k)])
st_sstore(., "s", S[mod(0::n * k - 1, k) :+ 1])
end
"#
    );
    run_wave2d(&DiffCase::new(name, script + calls).compare_dataset(true));
}

const REGEX_BRACKET_COLLECT: &str = r#"
mata:
R = st_sdata(., ("m", "r", "um", "ur"))
C = P
for (i = 1; i <= n; i++) {
for (c = 1; c <= 4; c++) {
C[i] = C[i] + "  "
for (j = 1; j <= k; j++) C[i] = C[i] + subinstr(R[(i - 1) * k + j, c], char(10), "N") + (mod(c, 2) ? "" : " ")
}
}
stata("clear")
st_addobs(n)
(void) st_addvar("str300", "answers")
st_sstore(., "answers", C)
end
"#;

/// Which texts a pattern matches and what is left after a replacement: `regexm()` and `regexr()`
/// follow Boost, the `ustrregex*()` functions ICU.
#[test]
fn regex_brackets_live_parity() {
    let calls = "gen str m = string(regexm(s, p))\ngen str r = regexr(s, p, \"#\")\n\
                 gen str um = string(ustrregexm(s, p))\ngen str ur = ustrregexra(s, p, \"#\")\n";
    regex_bracket_table(
        "regex_brackets",
        &[
            "[[:foo:]]",
            "[+--]",
            "[a&&b]",
            "[x&&y]&",
            "[a-c&&b]",
            "[a-c&&[^b]]",
            "[a--b]",
            "[a-c--b]",
            "[&&a]",
            "[a&&]",
            "[[a-c]&[b]]",
            "[[a-c]-[b]]",
            "[a-c[x-z]]",
            "[a-c-[b]]",
            "[^A-Z &-.]",
            "[a&--c]",
            r"[[a-c]-[b]\d1]",
            r"[[a-c]-[b]1\d]",
            r"\x41",
            r"[\x41]",
            r"\h",
            r"[\h]",
            "[[.a.]]",
            r"\<b",
            r"b\'",
            r"\u",
            "a{1, 2}",
            "a{1, }",
            "{ 1 }",
            r"\k",
            r"\0400",
            r"[\p{L}-[a]]",
            r"[^\p{L}&[ab]]",
            "[:}:]",
            "(?x)a # [c!b",
            r"(?x)a # \!b",
            "(?x)[ a - c ]",
            "(?x)a{1, 2} b",
            "((?x) a b)| y",
            "(?x:a b)(?-x: )",
            "(?x) [] a]",
            "(?x) [^] #c! ]+",
            r"(?x:[$\[]) y",
            r"(?x)[(\[ \\ ] #c",
            "(?x)[a - #c! b & [ b ] ]",
            "(?x)a{1, #c! 2}",
            r"(?x)[\x {61}]",
            "(?x)(? :a)",
            r"(?x)[\p #c! {L}]",
            "(?x)([[: General_Category = Uppercase_Letter #c! : ]])",
            "(?x)a{00000000000000000000000000000001 , 2}",
            r"\x{80}",
        ],
        &format!("{calls}{REGEX_BRACKET_COLLECT}"),
    );
}

/// The same table for the functions of Mata, which have an engine of their own.
#[test]
fn mata_regex_brackets_live_parity() {
    let calls = "mata:\nm = r = um = ur = J(n * k, 1, \"\")\nfor (i = 1; i <= n; i++) {\n\
                 for (j = 1; j <= k; j++) {\nat = (i - 1) * k + j\nm[at] = strofreal(regexm(S[j], P[i]))\n\
                 r[at] = regexr(S[j], P[i], \"#\")\num[at] = strofreal(ustrregexm(S[j], P[i]))\n\
                 ur[at] = ustrregexra(S[j], P[i], \"#\")\n}\n}\n\
                 (void) st_addvar(\"str20\", (\"m\", \"r\", \"um\", \"ur\"))\n\
                 st_sstore(., (\"m\", \"r\", \"um\", \"ur\"), (m, r, um, ur))\nend\n";
    regex_bracket_table(
        "mata_regex_brackets",
        &["a?", "a{1, 2}", "a{ 1 }", "[:^:]", "[^A-Z &-.]"],
        &format!("{calls}{REGEX_BRACKET_COLLECT}"),
    );
}

/// Lookahead and possessive repeats in Mata: what matches, the first two groups and what is left
/// after a replacement, one observation for each pattern.
#[test]
fn mata_regex_lookahead_live_parity() {
    let patterns: String = [
        r"a(?=b) a(?!b) (?=a)\w (?!a)\w (?!.*a)\w (?=.*\d)\w+ ^(?=.*b)(?!.*c)\w+$ (?=$) (?!$)",
        r"(?=(a+))a (?=(a)|(b))\w (?!(a))b (?:(?=(\w))\w)+ ((?=a)a)+ (?=(?=(a)))a (?=(?!b)a)a",
        r"(?=) (?!) (?=)b (?=|a)b (?=a (?!a (?=a)) (?=(a)\1)a (a)(?=\1)a (\w+)(?=1) (\w+?)(?=1)",
        r"((?=b))*a (?:(?=a))+a (?=a)|(?=b) b1\1 (a)?b\1 \1(a)b (a)\2 (a)\1 (a*)b\1",
        r"a++a a++b a*+a a?+a [a]++a (a+)++a (a|aa)++b a{1,2}+a (?:a|b)++1 ((a)|b)++ (?=a++a)a",
        r"(?:a++)*b (?:a?+)+b a++(?=b) ([ab]++)(?!1) (?i)A++(?=B) (?i)(?=A)a",
        r"(?:(?=(a))b|a) (?!(?=(a))b)a (?:(?=(a))|a)+b (?!(?!(a)))a (?:(a)++x)?a (?:(?=(a+))a)*b",
        r"((?=\w).*?)* (?:a??)*b (a??)+ (a|)+b (|a)+b (?:()|a)+b ((a)?b?)* ((((a+)+)+)+)+",
    ]
    .iter()
    .map(|line| format!("P = P \\ tokens(`\"{line}\"')'\n"))
    .collect();
    let script = r#"clear all
mata:
string scalar bytes(string scalar s, string scalar p)
{
    if (!regexm(s, p)) return("0")
    return("<" + regexs(0) + "><" + (strpos(subinstr(p, "(?", ""), "(") ? regexs(1) : "") + ">")
}
string scalar text(string scalar s, string scalar p)
{
    real scalar r
    r = ustrregexm(s, p)
    if (r != 1) return(strofreal(r))
    return("<" + ustrregexs(0) + "><" + (strpos(subinstr(p, "(?", ""), "(") ? ustrregexs(1) : "") + ">")
}
P = J(0, 1, "")
"#
    .to_string()
        + &patterns
        + r#"S = "aab", "ab1", "b a", "aaa", ""
C = P
for (i = 1; i <= rows(P); i++) {
for (j = 1; j <= cols(S); j++) {
C[i] = C[i] + "  " + bytes(S[j], P[i]) + " " + text(S[j], P[i])
C[i] = C[i] + " " + regexr(S[j], P[i], "~") + " " + ustrregexra(S[j], P[i], "~")
}
}
st_addobs(rows(P))
(void) st_addvar("str300", "answers")
st_sstore(., "answers", C)
end
"#;
    let case = DiffCase::new("mata_regex_lookahead", script).compare_dataset(true);
    run_wave2d(&case);
}

/// Ranges that end in the letter of a class, hexadecimal codes with blanks, matches of nothing and
/// the replacement texts of ICU: one observation for each pattern or replacement.
#[test]
fn ustrregex_ranges_and_replacements_live_parity() {
    let quoted = |list: &[&str]| -> String {
        let texts = list.iter().map(|text| format!(" `\"{text}\"'"));
        texts.collect()
    };
    let ranges = quoted(&[
        r"[a-\h]",
        r"[a-\H]",
        r"[+-\v]",
        r"[+-\V]",
        r"[a-\p{L}]",
        r"[A-\P{L}]",
        r"[a-\d]",
        r"[a-\h-z]",
        r"[a-\h&&[b]]",
        r"[a&-\h]",
        r"(?x)[a - \h ]",
        r"(?x)[a - \p {L}]",
        r"(?x)\x{ 61}",
        r"(?x)[\x 61-c]",
        r"\x{0x61}",
        r"\x{+61}",
        r"\x{61 }",
        r"\x 1",
        r"a{ +2}",
        r"a{1,+2}",
    ]);
    let nothing = quoted(&[
        ".*", "a*", "", "a*?", r"\b", "X?", "(a)|", "$", "^", "b*$", "a|", "[a-z]*", ".*$", "^.*",
        "[0-9]*$", "é*", r"\s*",
    ]);
    // `D` and `B` stand for a dollar sign and a backslash.
    let texts = quoted(&[
        "D",
        "Dx",
        "DD",
        "BD",
        "D1",
        "D2",
        "D10",
        "D01",
        "D3",
        "xD",
        "D{n}",
        "D{1}",
        "D{n",
        "D-1",
        "B",
        "xB",
        "Bn",
        "BB1",
        "BBD1",
        "D1B",
        "Bu0041",
        "Bu41xyz",
        "BU00000041x",
        "Bu",
        "Bx41",
        "D1BD",
        "BuFFFF",
    ]);
    let script = format!(
        r##"clear all
set obs 64
gen str30 what = ""
gen str60 one = ""
gen str60 two = ""
gen str60 three = ""
local i = 0
foreach p in{ranges} {{
local ++i
replace what = `"`p'"' in `i'
foreach s in a b c h i p v z 1 2 {{
replace one = one + " " + string(regexm("`s'", `"`p'"')) in `i'
replace two = two + " " + string(ustrregexm("`s'", `"`p'"')) in `i'
}}
replace three = string(regexm("aa", `"^(`p')$"')) + string(regexm(char(6) + "1", `"`p'"')) in `i'
}}
foreach p in{nothing} {{
local ++i
replace what = `"`p'"' in `i'
replace one = ustrregexra("aab a1b2 ", `"`p'"', "#") in `i'
replace two = ustrregexra("héé aXbX", `"`p'"', "<\$0>") in `i'
replace three = ustrregexra("", `"`p'"', "#") + "," + ustrregexrf("ba", `"`p'"', "#") in `i'
}}
foreach r in{texts} {{
local ++i
replace what = `"`r'"' in `i'
local to subinstr(subinstr("`r'", "D", char(36), .), "B", char(92), .)
replace one = ustrregexra("abcab", "a(b)", `to') + "," + ustrregexrf("abcab", "a(b)", `to') in `i'
replace two = ustrregexra("abcab", "(?<n>a)b", `to') + "," + ustrregexra("abcab", "zz", `to') in `i'
mata: st_sstore(`i', "three", ustrregexra("abcab", "a(b)", `to') + "," + ustrregexrf("abcab", "zz|b", `to'))
}}
replace three = three + ustrregexra("ABC", "a", "x", .) in 1
"##
    );
    let case = DiffCase::new("ustrregex_replacements", script).compare_dataset(true);
    run_wave2d(&case);
}

/// `_ms_display` after estimation and for a matrix, its notes and wide titles: every result, one
/// observation a call.
#[test]
fn ms_display_notes_and_widths_live_parity() {
    let script = r#"clear all
program el
capture _ms_display, `0'
local all = _rc
if !`all' {
foreach c in scalars macros {
local names : r(`c')
local names : list sort names
foreach k of local names {
if "`c'" == "scalars" local all `"`all' `k'=`=string(r(`k'), "%6.4f")'"'
else local all `"`all' `k'=[`r(`k')']"'
}
}
local all = subinstr(`"`all'"', ".0000", "", .)
}
frame post out (`"`0'"') (`"`all'"')
end
program notes
gettoken n 0 : 0, parse(,)
local all
forvalues i = 1/`n' {
capture _ms_display `0' element(`i')
local all `"`all' `r(note)'`=r(skip)'`=r(k_term)'`r(term1)'`r(term2)'`r(term3)'`=r(beta) < . & "`e(cmd)'" != "anova"'"'
}
frame post out (`"`n'`0'"') (`"`all'"')
end
frame create out str60 call str400 answer
set obs 60
gen x = mod(_n * 37, 61)
gen g = mod(_n, 3) + 1
gen h = mod(int(_n / 2), 2)
gen t = _n
gen some_long_name12 = mod(_n * 11, 23)
gen y = x + mod(_n * 7, 11)
gen twice = 2 * x
gen twin = g
gen start = cond(_n == 1, 1, 2 + mod(_n, 2))
gen k = cond(h, 1, 1 + mod(_n, 3))
gen 中文测试变量名 = mod(_n, 5) > 2
tsset t
label define gl 1 "low" 2 "a rather long label" 3 "ab_cdefghijk12"
label values g gl
quietly regress y L(0/1).x twice i.g##i.h i.g#c.some_long_name12 c.x#c.some_long_name12 if g != 2 | h == 0
forvalues i = 1/21 {
el element(`i')
}
foreach w in 1 9 16 80 {
el element(6) width(`w')
el element(16) width(`w') nofvlabel
el element(19) width(`w')
}
el el(6) matrix(e(V)) eq(#1)
el element(6) row
el element(0)
el element(1.5)
el element(-1)
el element(99)
el element(1) eq(zz)
el element(1) matrix(nosuch)
el x, element(1)
matrix M = J(2, 14, 1)
matrix rownames M = 2.g x
matrix colnames M = a:x a:x a:L.x a:o.x a:2.g a:2o.g a:3.g#c.x b:1b.g#c.x b:1b.g#1o.h b:L2D.x b:co.x#co.t b:2.g#3.h#c.x#c.some_long_name12 /cut1 /var(e.y)
foreach i in 1 2 3 4 5 7 {
el element(`i') matrix(M)
}
forvalues i = 3/7 {
el element(`i') matrix(M) equation(b)
}
foreach w in 7 8 11 13 14 17 24 {
el element(5) matrix(M) equation(b) width(`w')
}
el element(1) matrix(M) row
el element(3) matrix(M) row
el element(2) matrix(M) equation(/)
label values g
quietly logit h x i.g
el element(3)
el element(5)
quietly ologit g x h
el element(2)
el element(2) equation(/)
quietly regress y i.g#i.h, noconstant
el element(1)
el element(4)
quietly regress y i.g#i.h#c.x i.twin#i.h#c.x i.h#c.x 9.g i.g##c.some_long_name12, beta
notes 23,
forvalues i = 1(3)22 {
el element(`i')
}
quietly regress y i.g#i.h x i.g#c.x i.twin#c.x
foreach i in 2 6 8 11 12 {
el element(`i')
}
quietly regress y ib2.g if g != 2
el element(2)
foreach w in 7 10 17 {
el element(5) matrix(M) equation(b) width(`w')
el element(7) matrix(M) width(`w')
}
el element(2) matrix(M) equation(/) width(7)
quietly regress y x h, vce(bootstrap, reps(2) seed(1))
notes 1,
matrix C = 0, 0, 1
matrix colnames C = o.x x 2o.g
ereturn post C
el element(1)
el element(2)
el element(3)
matrix C = 1
matrix colnames C = c.café_a#c.café_b#c.中文测试变量名
foreach w in 9 17 18 22 {
notes 1, matrix(C) width(`w')
}
* The notes are those of the fit, whatever happens to the data.
preserve
quietly regress y i.L.start ib9.h i.中文测试变量名 c.中文测试变量名#c.x
notes 11,
quietly regress y x x L.x x
notes 5,
quietly logit h i.k#c.t i.k
notes 8,
replace k = 2
notes 8,
quietly regress y x twice i.g##i.h 9.k if g != 2 | h
notes 14,
drop if g == 1
notes 14,
replace g = 1
notes 14,
restore
* Levels that predict perfectly, empty base cells, observations without an outcome.
preserve
generate treat = _n > 45
generate up = treat | mod(_n, 3) == 1
quietly logit up x i.treat
notes 4,
quietly logit up i.L.start##i.h i.treat
notes 14,
generate two = g == 2
generate part = cond(two, max(0, _n - 40), mod(_n, 5))
replace up = cond(two & part, 1, mod(_n, 2))
quietly logit up two i.two#c.part i.two
notes 5,
replace h = 1 if g == 1
quietly anova y g##h
notes 12,
replace y = . if g == 2 & h | mod(_n, 4) == 0
quietly heckman y i.g##i.h x, select(some_long_name12 x) twostep
notes 13,
quietly xtreg y x, be i(g)
notes 1,
* The data and the sample of results that come back may be gone.
quietly regress y i.g##i.h
estimates store kept
quietly regress y x
clear
quietly estimates restore kept
notes 12,
restore
ereturn clear
el element(1)
el element(5) matrix(M)
frame change out
"#;
    run_wave2d(&DiffCase::new("ms_display_notes_and_widths", script).compare_dataset(true));
}

/// Every result of `_ms_element_info`, one observation a call.
#[test]
fn ms_element_info_results() {
    let script = r#"clear all
program el
local 0 = strtrim(`"`0'"')
capture _ms_element_info, `0'
local all = _rc
if !`all' {
foreach c in scalars macros {
local names : r(`c')
local unposted beta
local names : list sort names
if "`e(cmd)'" == "anova" local names : list names - unposted
foreach k of local names {
if "`c'" == "scalars" local all `"`all' `k'=`=string(r(`k'), "%6.4f")'"'
else local all `"`all' `k'=[`r(`k')']"'
}
}
local all = subinstr(`"`all'"', ".0000", "", .)
}
frame post out (`"`0'"') (`"`all'"')
end
program els
args last
local options : list 0 - last
forvalues i = 1/`last' {
el element(`i') `options'
}
end
frame create out str60 call str400 answer
set obs 60
gen x = mod(_n * 37, 61)
gen g = mod(_n, 3) + 1
gen h = mod(int(_n / 2), 2)
gen t = _n
gen some_long_name12 = mod(_n * 11, 23)
gen y = x + mod(_n * 7, 11)
tsset t
label define gl 1 "low" 2 "a rather long label" 3 "ab_cdefghijk12"
label values g gl
quietly regress y L(0/1).x i.g##i.h i.g#c.some_long_name12 c.x#c.some_long_name12 if g != 2 | h == 0
els 20
els 20 width(8)
els 20 width(16) nofvlabel
foreach option in nofvl nolev allbaselevels noomit noempty vsquish lstretch fvwrap(1) fvwrapon(width) ///
fvwrapon(x) indent(3) noabbrev abbrev cformat(%9.0g) level(95) sort {
el element(2) `option'
el element(5) `option'
el element(8) `option'
}
matrix B = e(b)
els 20 matrix(B)
el element(6) matrix(e(V)) equation(#1)
el element(6) row
el element(0)
el element(1.5)
el element(99)
el element(1) equation(zz)
el element(1) matrix(nosuch)
matrix M = J(2, 13, 1)
matrix rownames M = 2.g x
matrix colnames M = a:x a:x a:L.x a:o.x a:2.g a:2o.g a:3.g#c.x b:1b.g#c.x b:1b.g#1o.h b:L2D.x b:co.x#co.t /cut1 /var(e.y)
els 7 matrix(M)
els 4 matrix(M) equation(b)
els 2 matrix(M) equation(/) width(8)
els 2 matrix(M) row
quietly regress y i.g#i.h, noconstant beta
els 6
quietly ologit g x h
els 2 equation(/)
quietly anova y g##h
els 12
ereturn clear
el element(1)
frame change out
"#;
    run_wave2d(&DiffCase::new("ms_element_info_results", script).compare_dataset(true));
}

/// Programs for the next three tests. `notes` posts one observation for each side of a matrix, with
/// the first letter of the note of every name.
const NAME_NOTES: &str = r#"clear all
program notes
args tag matrix
if "`matrix'" == "" local matrix "e(b)"
foreach side in col row {
local count = `side'sof(`matrix')
local option = cond("`side'" == "row", "row", "")
local all
forvalues i = 1/`count' {
capture _ms_display, element(`i') matrix(`matrix') equation(#1) `option'
local all `all' `=cond(_rc, "`=_rc'", substr("`r(note)'(-", 2, 1))'
}
if `count' > 1 frame post out ("`tag' `side'") ("`all'")
}
end
program data
args edit
clear
set obs 60
gen id = mod(_n, 10) + 1
gen g = mod(_n - 1, 3) + 1
gen h = mod(floor((_n - 1) / 3), 2) + 1
replace h = 2 if g == 1
gen x = mod(_n * 37, 61)
gen y = g + h + x + mod(_n * 7, 11)
quietly regress y i.g##i.h x if id < 10
if "`edit'" == "fill" replace h = 1 if g == 1 & mod(_n, 2)
if "`edit'" == "empty" drop if g == 2 & h == 2
if "`edit'" == "base" drop if g == 1
end
frame create out str40 call str244 answer
"#;

/// Which omitted names of a matrix are a base and which are empty, after the ways to make a matrix
/// from others.
#[test]
fn matrix_factor_notes_follow_names() {
    let script = [
        NAME_NOTES,
        r#"data
matrix B = e(b)
matrix V = e(V)
local names : colnames B
local k = colsof(B)
matrix U = J(1, `k', 0)
matrix colnames U = `names'
matrix W = J(`k', `k', 1)
matrix colnames W = `names'
matrix rownames W = `names'
matrix S = I(`k') + diag(vecdiag(V))
quietly regress y i.h x
matrix H = e(b)
quietly regress y ib2.g x if g != 3
matrix G = e(b)
matrix X = G[1, "x".."_cons"]
foreach m in B V U W S H G X {
notes `m' `m'
}
data
foreach how in "U + B" "B + U" "B - U" "U, B" "B, U" "B \ U" "U \ B" "B * W" "U * V" "V * W" "W * V" "-B" "B / 2" "2 * B" "hadamard(B, U)" "hadamard(U, B)" "vecdiag(V)" "vec(B')" "vec(B)" "I(1) # B" "B # I(1)" "diag(B)" "B'" "V[1..3, 4..6]" "syminv(S)" "invvech(vech(V))" "invvecp(vecp(V)')" "inv(S)" "cholesky(S)" "corr(S)" "sweep(S, 1)" "(B, 5)" "nullmat(none) \ B" "G, H" "H, G" "B, H" "H, X" "X, H" "get(VCE)" "get(_b)" {
matrix P = `how'
notes "`how'" P
}
matrix T = r(table)
matrix symeigen P L = S
notes symeigen P
matrix P = V
matrix P[1, 1] = W[1..2, 1..2]
notes "part of V" P
matrix P = W
matrix P[1, 1] = V[1..2, 1..2]
notes "part of W" P
matrix P = B
matrix rownames P = z
notes rownames P
matrix P = B
matrix roweq P = z
notes roweq P
matrix P = V
matrix colnames P = `names'
notes colnames P
matrix P = V
matrix coleq P = q
notes coleq P
matrix P = B
matrix colnames P = q:
notes equation P
matrix P = B
mata: st_replacematrix("P", st_matrix("B") * 2)
notes st_replacematrix P
matrix P = B
mata: st_matrix("P", st_matrix("B") * 2)
notes st_matrix P
matrix P = V
mata: st_matrixrowstripe("P", st_matrixrowstripe("V"))
notes st_matrixrowstripe P
matrix P = V
mata: st_matrixcolstripe("P", st_matrixcolstripe("V"))
notes st_matrixcolstripe P
matrix P = J(1, `k', 0)
capture _copy_mat_stripes P : B
notes copied P
program returns, rclass
matrix Z = B
return matrix mine = Z
end
returns
matrix P = r(mine)
notes returned P
matrix accum A = i.g##i.h x if g != 2, means(M)
notes accum A
notes means M
matrix vecaccum A = y i.g x
notes vecaccum A
* A cell with one base level is a base next to the main effect of the other factor.
matrix P = B[1, 6..11]
notes "without main effects" P
matrix P = P, B[1, 1..5]
notes "main effects behind" P
matrix P = B[1, 4..11]
notes "with one main effect" P
quietly regress y i.g#c.x
notes slopes
frame change out
"#,
    ]
    .concat();
    run_wave2d(&DiffCase::new("matrix_factor_notes_follow_names", script).compare_dataset(true));
}

/// The same for results that programs post again, on data that has changed since the fit, and for
/// stored and saved results.
#[test]
fn posted_and_saved_results_factor_notes() {
    let script = [
        NAME_NOTES,
        r#"program again, eclass
args how
local names : colnames e(b)
matrix B = e(b)
matrix V = e(V)
gen byte used = e(sample)
if inlist("`how'", "eq", "eqbuild") matrix coleq B = q
if "`how'" == "names" {
matrix colnames B = `names'
matrix colnames V = `names'
matrix rownames V = `names'
}
if inlist("`how'", "eq", "rename") ereturn repost b = B, rename
if inlist("`how'", "eqbuild", "renbuild") ereturn repost b = B, rename buildfvinfo
if inlist("`how'", "post", "names") ereturn post B V, noclear
if "`how'" == "sample" ereturn post B V, noclear esample(used)
if "`how'" == "build" ereturn post B V, noclear esample(used) buildfvinfo
if "`how'" == "repost" ereturn repost, esample(used)
if "`how'" == "keep" ereturn repost b = B, buildfvinfo
end
foreach how in eq rename eqbuild post names sample build repost keep {
foreach edit in none fill empty base {
data `edit'
again `how'
notes "`how' `edit'"
matrix P = e(b)
notes "`how' `edit' copy" P
}
}
program saved
args tag
notes "`tag'"
matrix P = e(b)
notes "`tag' copy" P
matrix P = e(V)
notes "`tag' V" P
end
tempfile f f2
data
estimates store kept
quietly estimates save `f'
data base
quietly regress y x
quietly estimates restore kept
saved stored
quietly estimates use `f'
saved used
foreach how in rename renbuild post repost {
quietly estimates use `f'
capture drop used
again `how'
notes "used `how'"
}
quietly estimates use `f'
quietly estimates store kept
quietly regress y x
quietly estimates restore kept
saved "used, stored"
quietly estimates save `f2'
quietly estimates use `f2'
saved "used twice"
_estimates hold held
_estimates unhold held
saved "used, held"
* `margins` has names and notes of its own.
data
generate zero = 0
foreach what in "g" "g#h" ", dydx(g h x)" "h, at(x = (1 2))" {
quietly regress y i.g##i.h x zero
matrix E = e(b)
quietly margins `what'
matrix P = r(V)
matrix R = r(table)
notes "`what' V" P
notes "`what' table" R
quietly margins `what' `=cond(strpos("`what'", ","), "", ",")' post
notes "`what' post"
matrix P = e(b), E
notes "`what' joined" P
}
foreach gone in x g {
data
quietly regress y i.g##c.x
drop `gone'
again build
notes "without `gone'"
}
data
* So has the table of a fit with a row like `alpha`.
quietly generate count = rpoisson(exp(rnormal() + g))
quietly nbreg count i.g x
matrix P = r(table)
matrix Q = r(table)[1, 1..4]
notes "nbreg table" P
notes "part of nbreg table" Q
data
quietly anova y g##h
quietly estimates save `f', replace
clear
quietly estimates use `f'
saved "used anova"
frame change out
"#,
    ]
    .concat();
    let case = DiffCase::new("posted_and_saved_results_factor_notes", script);
    run_wave2d(&case.compare_dataset(true));
}

/// Names of several matrices tell about each other, a variable may have the name `_at`, and
/// `buildfvinfo` looks at lagged levels and refuses samples without observations.
#[test]
fn factor_notes_of_joined_names_and_new_samples() {
    let script = [
        NAME_NOTES,
        r#"data
gen t = _n
gen k = mod(_n, 2) + 1
gen _at = h
tsset t
program again, eclass
args how
matrix B = e(b)
matrix V = e(V)
capture drop used
gen byte used = e(sample)
if "`how'" == "rename" ereturn repost b = B, rename buildfvinfo
else ereturn post B V, esample(used) buildfvinfo
end
local n = 0
foreach terms in "i.g##i.h x" "i.g#c.x" "i.g##i.h##c.x" "i.g#i.h#i.k" "ibn.g##ibn.h, noconstant" "i._at##i.g" {
local ++n
quietly regress y `terms'
notes "`terms'"
matrix M`n' = e(b)
local names : colnames M`n'
matrix H`n' = J(1, colsof(M`n'), 1)
matrix colnames H`n' = `names'
}
forvalues i = 1/`n' {
forvalues j = 1/`n' {
matrix P = M`i', M`j'
notes "fits `i' `j'" P
if !inlist(5, `i', `j') {
matrix P = M`i', H`j'
notes "fit `i', hand `j'" P
matrix P = H`i', M`j'
notes "hand `i', fit `j'" P
}
}
}
* A cell needs the main effect in its own equation.
matrix E1 = 1
matrix colnames E1 = one
matrix E2 = 1
matrix colnames E2 = two
matrix P = E1 # M1[1, 6..11], E2 # M1[1, 1..5]
notes "two equations" P
foreach edit in none gap missing unsorted {
foreach terms in "iL.g##i.h x" "i.g##i.h c.L.x" {
foreach how in rename post {
data
gen t = _n
quietly tsset t
quietly regress y `terms'
if "`edit'" == "gap" quietly drop if mod(t, 2)
if "`edit'" == "missing" quietly replace g = . if h == 1
if "`edit'" == "unsorted" sort x
capture again `how'
local rc = _rc
notes "`edit' `terms' `how' `rc'"
}
}
}
foreach edit in allx one negative fraction string gone _at {
data
gen _at = h
if "`edit'" == "_at" quietly regress y i.g##i._at
if "`edit'" == "allx" quietly replace x = .
if "`edit'" == "one" quietly replace g = . if _n != 10
if "`edit'" == "negative" quietly replace g = -1 in 9
if "`edit'" == "fraction" quietly replace g = 1.5 in 8
if "`edit'" == "string" {
drop x
gen str1 x = "a"
}
if "`edit'" == "gone" drop g
if "`edit'" == "_at" drop _at
capture again post
local rc = _rc
notes "sample `edit' `rc'"
}
* Results that go away, and those that a file brings back.
data
ereturn clear
matrix P = r(table)
notes "table without results" P
data
tempfile f
quietly estimates save `f'
quietly estimates use `f'
quietly estimates store kept, nocopy
quietly regress y x
quietly estimates restore kept
notes "used, moved"
quietly regress y x
quietly estimates restore kept
notes "used, moved twice"
data
quietly jackknife, nodots: regress y i.g##i.h x
matrix P = e(b_jk)
notes "jackknife" P
* Each equation needs observations of its own.
program equations, eclass
matrix B = (0, 1, 0, 1)
matrix colnames B = `0'
gen byte used = 1
ereturn post B, esample(used) buildfvinfo
end
foreach names in "a:1b.g a:2.g b:1b.h b:2.h" "a:1b.g a:2.g b:x b:y" "a:x a:y b:1b.h b:2.h" {
foreach last in 0 1 5 {
data
quietly replace g = . if _n > 10
quietly replace y = . if _n > 10
quietly replace h = . if !inrange(_n, 11, 10 + `last')
quietly replace x = . if !inrange(_n, 11, 10 + `last')
capture equations `names'
local rc = _rc
notes "`names' `last' `rc'"
}
}
* The same command again is a new fit, not the old one shown again.
program renamed, eclass
matrix B = e(b)
local names : colnames B
matrix colnames B = `names'
ereturn repost b = B, rename
end
foreach fit in "areg y i.g##i.h x, absorb(id)" "ivregress 2sls y i.g##i.h x" "anova y g##h" "regress y i.g##i.h x" {
data
quietly `fit'
renamed
quietly `fit'
notes "`fit'"
}
data
constraint 1 x = 1
quietly cnsreg y i.g##i.h x, constraints(1)
matrix P = get(Cns)
notes "constraints" P
frame change out
"#,
    ]
    .concat();
    let case = DiffCase::new("factor_notes_of_joined_names_and_new_samples", script);
    run_wave2d(&case.compare_dataset(true));
}

const OPTION_DATA: &str = r#"
clear all
set obs 120
gen id = ceil(_n/6)
gen t = mod(_n-1, 6) + 1
gen x = mod(_n*37, 61)/10
gen z = mod(_n*7, 11)
gen y = 1 + x + mod(_n*5, 7) + mod(id*7, 5)
gen d = mod(_n, 3) > 0
gen y2 = cond(_n > 5, y + (z > 5), .)
xtset id t
"#;

#[test]
fn short_options_of_import_and_estimation_commands_parity() {
    let script = [
        OPTION_DATA,
        r#"
frame create out str40 what double(rc value)
outsheet x z using short.csv, comma replace
outsheet x z using short.txt, replace
foreach options in c "c ca" "c nam" "c non" d t "c t" "t c" C "c(1)" n no {
    local kind = cond(strpos("`options'", "t"), "txt", "csv")
    frame create one
    frame one {
        capture insheet using short.`kind', `options'
        local rc = _rc
    }
    frame one: local k = c(k)
    frame post out ("`kind' `options'") (`rc') (`k')
    frame drop one
}
frame post out ("mi()") (mi()) (missing())
quietly regress y x
foreach options in c "c r" "c n" "c var(q)" "v(q)" e "copy(1)" {
    capture _estimates hold h, `options'
    frame post out ("hold `options'") (_rc) (e(N))
    capture _estimates unhold h
    capture drop q
}
foreach version in 7 8 {
    foreach words in "hold h" "unhold h" "hold h, copy" "unhold h, not" "unhold h" {
        capture version `version': estimates `words'
        local rc = _rc
        frame post out ("version `version': `words'") (`rc') (e(N))
    }
}
quietly save held, replace
foreach words in "h h, C" "h h, c var(q)" "ho i" "drop h" "u h" "unh i" "hold j" "drop _all" "unhold j" {
    capture version 7: estimates `words'
    frame post out ("version 7: `words'") (_rc) (c(changed))
}
foreach options in dif diff difficult "showstep trace gradient hessian" "technique(nr)" "difficult(1)" {
    foreach command in logit probit {
        capture `command' d x, `options'
        frame post out ("`command' `options'") (_rc) (e(ll))
    }
}
foreach list in "y= x" "y =x z" "y=x" "y = x z" "y == x" {
    capture heckman `list', select(d = z t) twostep
    frame post out ("heckman `list'") (_rc) (_b[y:x])
}
capture etregress y= x, treat(d= z) twostep
frame post out ("etregress") (_rc) (_b[y:x])
capture regress y= x
frame post out ("regress") (_rc) (.)
foreach options in sub subst su l li list "sub list" "sub(1)" L SUB {
    capture tsrevar x L.x, `options'
    frame post out ("tsrevar `options'") (_rc) (`: word count `r(varlist)'')
}
quietly regress y x
foreach df in 10 2.5 . "" 0 -1 x {
    capture nlcom (a: _b[x]*2), df(`df')
    local rc = _rc
    matrix T = J(9, 1, .)
    if `rc' == 0 matrix T = r(table)
    frame post out ("nlcom `df'") (`rc') (T[4,1])
}
set level 90
quietly nlcom (a: _b[x]*2), df(10) post level()
matrix T = r(table)
frame post out ("nlcom, level") (r(level)) (T[5,1])
foreach command in "ci means x" "ci proportions d" "ci variances x" "prtest d == .5" "prtesti 40 .4 .5" "ameans x" {
    quietly `command'
    frame post out ("level: `command'") (r(level)) (r(lb))
}
set level 95
quietly test a
frame post out ("nlcom, post") (e(df_r)) (r(F))
* Only the outer pair of compound quotes counts.
local text one
capture local a `"x `"y"'
frame post out ("quotes 1") (_rc) (`: length local a')
capture local a `"`a' 1 `"" "`text'"' "'
frame post out ("quotes 2") (_rc) (`: length local a')
capture local a `"x"' y
frame post out ("quotes 3") (_rc) (`: length local a')
capture global a `"x" y"'
frame post out ("quotes 4") (_rc) (`: length global a')
capture xtivreg y (x = z), fe
frame post out ("xtivreg `e(version)'") (_rc) (.)
capture xtivreg y (x = z), fd
frame post out ("xtivreg, fd `e(version)'") (_rc) (.)
foreach means in "3 4" ". 4" "abc 4" ".a 4" {
    tokenize `means'
    capture sdtesti 10 `1' 2 15 `2' 3
    local rc = _rc
    frame post out ("sdtesti `means'") (`rc') (cond(`rc', ., r(sd)))
}
* How often the table has the number of observations of a row.
foreach list in "mean x" "mean x) statistic(count x" "count x) statistic(mean x z" "mean x z) statistic(n z" "mean x) nformat(%9.2f n" "mean x) sformat(N=%s n" {
    quietly table d, statistic(`list') showcounts nototals
    quietly collect export counts.txt, replace
    file open counts using counts.txt, read text
    file read counts line
    local seen 0
    while r(eof) == 0 {
        foreach word in `=subinstr("`line'", char(9), " ", .)' {
            local seen = `seen' + ("`word'" == "40")
        }
        file read counts line
    }
    file close counts
    frame post out ("table, statistic(`list')") (`seen') (.)
}
frame change out
quietly replace what = string(rc) + " " + what
drop rc
"#,
    ]
    .concat();
    let case = DiffCase::new("short_options_of_import_and_estimation_commands", script);
    run_wave2d(&case.compare_dataset(true));
}

#[test]
fn collected_results_without_a_list_parity() {
    let script = [
        OPTION_DATA,
        r#"
program own, rclass
    return scalar abc = 3
    return scalar B_2 = 4
    return local text "a"
end
program plain
    syntax [if] [in]
    summarize x `if' `in'
end
program added, rclass
    syntax [if] [in]
    return scalar zz = 1
    return scalar aa = 1
    summarize x `if' `in', meanonly
    return add
    return scalar zz = 2
end
program shown
    summarize x
end
program interval, rclass
    return scalar se = 1
    return scalar mean = 2
    return scalar N = 3
end
program wrapped
    interval
end
program around, rclass
    return scalar before = 1
    interval
    return add
    return scalar after = 1
end
program pair, rclass
    return scalar N = 3
    return scalar rho = 2
end
program both, rclass
    summarize x, meanonly
    return add
    return scalar N = 3
end
gen late = cond(id == 1, ., x)
gen dlate = cond(id == 1, ., d)
gen zlate = cond(id == 1, 1, z)
frame create out str80 what double rc str244 names double value
program collected
    args what rc
    local names
    local last .
    if `rc' == 0 {
        quietly describe, varlist
        local names "`r(varlist)'"
        local last : word count `names'
        local last : word `last' of `names'
        local text : variable label `last'
        local names "`names' | `text' | `: data label'"
        local last = `last'[_N]
    }
    frame post out ("`what'") (`rc') ("`names'") (`last')
end
local commands `" "summarize x, detail" "summarize x, meanonly" "ci means x" "ci proportions d" "ameans x" "tabulate d" "count if x > 2" "display 1" "summarize late" "summarize late, detail" "summarize late, meanonly" "tabulate dlate t, chi2" "regress y x zlate" "'
local commands `" `commands' "ttest x == 0" "ttest x == y" "prtest d == .5" "sdtest x == y" "ci variances x" "correlate x y, covariance" "sktest x" "centile x" "kwallis x, by(d)" "signtest x = y" "robvar x, by(d)" "oneway x d" "swilk x" "inspect x" "'
foreach command of local commands {
    preserve
    capture statsby, by(id) clear: `command'
    collected "statsby `command'" `=_rc'
    restore
}
foreach command in own plain added shown wrapped around pair both "version 18: own" {
    preserve
    capture simulate, reps(2): `command'
    collected "simulate `command'" `=_rc'
    restore
}
foreach options in total "total nodots" {
    preserve
    capture statsby, by(d) clear `options': summarize x
    collected "`options'" `=_rc'
    restore
}
preserve
capture rolling, window(3) clear: summarize x
collected "rolling" `=_rc'
restore
preserve
capture rolling, window(3) clear: version 18: summarize x
collected "rolling, version" `=_rc'
restore
preserve
capture simulate, reps(3): summarize x
collected "simulate" `=_rc'
restore
preserve
capture statsby _b r2=e(r2), by(id) clear: regress y x zlate
collected "mixed list" `=_rc'
restore
frame change out
quietly replace what = string(rc) + " " + what
drop rc
"#,
    ]
    .concat();
    let case = DiffCase::new("collected_results_without_a_list", script);
    run_wave2d(&case.compare_dataset(true));
}

#[test]
fn intreg_with_a_model_for_the_variance_parity() {
    let script = [
        OPTION_DATA,
        r#"
frame create out str32 what str120 names double(value se)
program fitted
    args what rc
    if `rc' {
        frame post out ("`what'") ("") (`rc') (.)
        exit
    }
    local columns = colsof(r(table))
    local names : colfullnames e(b)
    local last : word `=colsof(e(b)) - 1' of `names'
    frame post out ("`what'") ("`names'") (_b[model:x]) (_se[model:x])
    frame post out ("`what'") ("`last'") (_b[`last']) (_se[`last'])
    local text "`columns' `e(het)' `e(chi2type)' `e(vce)'"
    foreach name in N ll_0 df_m k k_eq k_eq_model k_aux rank sigma N_clust {
        local text "`text' `=string(e(`name'))'"
    }
    frame post out ("`what'") ("`text'") (e(ll)) (e(chi2))
end
foreach options in "het(z)" "h(z)" "het(z x)" "het(i.t z) vce(robust)" "het(z) vce(cluster id)" "het()" "het(z, noconstant)" "het(z, nocons) noconstant" "het(z z)" "het(z, zz)" "het(z, nocon)" het "het(nothere)" "het(, noconstant)" {
    capture intreg y y2 x, `options'
    fitted "`options'" `=_rc'
}
quietly intreg y y2 x, het(z)
predict double p1
predict double p2, stdp
predict double p3, e(2,5)
predict double p4, pr(2,5)
predict double p5, ystar(2,5)
capture predict double p6, sigma
fitted "sigma" `=_rc'
estimates store single
quietly intreg y y2 x z, het(i.d)
estimates store other
quietly suest single other
frame post out ("suest") ("") (_b[single_model:x]) (_se[single_lnsigma:z])
frame post out ("suest") ("") (_b[other_lnsigma:1.d]) (_se[other_lnsigma:1.d])
estimates restore single
test [lnsigma]z
frame post out ("test") ("") (r(chi2)) (r(p))
foreach name of varlist p1-p5 {
    frame post out ("`name'") ("`: variable label `name''") (`name'[8]) (`name'[77])
}
frame change out
"#,
    ]
    .concat();
    let case = DiffCase::new("intreg_with_a_model_for_the_variance", script);
    // Both programs stop at about seven digits.
    run_wave2d(&case.compare_dataset(true).tolerances(1e-6, 1e-6));
}

#[test]
fn mixed_predictions_up_to_a_level_parity() {
    let script = [
        OPTION_DATA,
        r#"
gen g = ceil(_n/24)
frame create out str32 what str80 text double(rc a b)
program noted
    args what rc
    if `rc' {
        frame post out ("`what'") ("") (`rc') (.) (.)
        exit
    }
    foreach name of varlist new* {
        frame post out ("`what'") ("`: variable label `name''") (0) (`name'[8]) (`name'[77])
    }
    drop new*
end
quietly mixed y x || g: || id:
foreach options in "fitted relevel(g)" "fitted relevel(id)" "fitted relev(i)" "fitted rele(id)" "fitted relevel()" "residuals relevel(g)" "rstandard relevel(g)" "reffects relevel(id)" "reffects relevel(g)" "fitted relevel(x)" "fitted relevel(nothere)" "fitted relevel(g id)" "xb relevel(g)" "stdp relevel(g)" "fitted level(g)" {
    capture predict double new1, `options'
    noted "`options'" `=_rc'
}
* Rows of a group that the fit has not seen, and a row outside of it in one that it has.
gen far = y + mod(g*3, 5)
quietly mixed far x if !inrange(_n, 100, 114) || g: || id:
foreach options in "fitted" "residuals" "reffects" "fitted relevel(g)" "residuals relevel(g)" "reffects relevel(g)" "reses relevel(g)" "reffects relevel(g) reses(newse)" {
    local names new1
    if inlist("`options'", "reffects") local names new1 new2
    predict double `names', `options'
    foreach name of varlist new* {
        quietly summarize `name'
        frame post out ("`options'") ("outside") (r(N)) (`name'[100]) (`name'[112])
    }
    drop new*
}
* The variable of an `R.` equation is no level: a new value costs its own effect only.
gen part = cond(_n < 3, 9, mod(id, 3))
gen cross = far + 2*mod(id, 3)
quietly mixed cross x if part < 9 & g < 5 || _all: R.part || id:
foreach options in "fitted" "residuals" "reffects relevel(id)" "fitted relevel(_all)" {
    predict double new1, `options'
    quietly summarize new1
    frame post out ("R. `options'") ("`=new1[110] < .'") (r(N)) (new1[1]) (new1[77])
    drop new1
}
gen steep = y + z*(mod(id*3, 7) - 3)/2
quietly mixed steep x || id: z
foreach list in "new1 new2" "new1" "new1 new2 new3" {
    capture predict double `list', reffects relevel(id)
    noted "`list'" `=_rc'
}
capture predict double new1 new2, reses relevel(id)
noted "reses" `=_rc'
quietly version 13: xtmixed y x || g: || id:
foreach options in "fitted level(g)" "fitted l(id)" "fitted relevel(g)" "reffects level(id)" {
    capture predict double new1, `options'
    noted "xtmixed `options'" `=_rc'
}
frame change out
quietly replace what = string(rc) + " " + what
drop rc
"#,
    ]
    .concat();
    let case = DiffCase::new("mixed_predictions_up_to_a_level", script);
    // The fits with a random slope agree to about six digits.
    run_wave2d(&case.compare_dataset(true).tolerances(1e-5, 1e-5));
}

/// The data for expression lists behind prefixes. `tried` notes the names, labels and numbers of the
/// data that a command makes, or of the `e(b)` it posts.
const PREFIX_DATA: &str = r#"
clear
set obs 60
gen g = 1 + (_n > 30)
gen t = _n
gen x = mod(_n*7, 11)
gen z = mod(_n*4, 9)
gen y1 = x + mod(_n*5, 7)
gen y2 = 2*x - z + mod(_n*3, 13)
gen o = 1 + mod(_n*_n, 5)*(mod(_n*_n, 5) < 3)
tsset t
frame create out str600 found double(first last)
program listed
    gettoken rc 0 : 0
    local command `0'
    if `rc' {
        frame post out (`"`command': `rc' `=_N'"') (.) (.)
        exit
    }
    capture confirm variable g y1 y2
    if !_rc {
        tempname b
        matrix `b' = e(b)
        frame post out (`"`command': `: colfullnames `b''"') (`b'[1,1]) (`b'[1,colsof(`b')])
        exit
    }
    local labels
    foreach name of varlist _all {
        local labels "`labels' `: variable label `name''"
        local other `last'
        local last `name'
    }
    frame post out (`"`command': `other' `last' `=_N'`labels'"') (`other'[1]) (`last'[_N])
end
program tried
    preserve
    capture `0'
    listed `=_rc' `0'
    restore
    ereturn clear
end
"#;

#[test]
fn expression_lists_with_equations_parity() {
    let script = [
        PREFIX_DATA,
        r#"
local two "sureg (y1 x) (y2 x z)"
foreach list in "[y1]_b" "[y1]_se" "[#2]_b" "[ y2 ] _se" "[y2]_se [y1]_b e(N)" "[y1]_b [y1]_se e(N)" "_b [y1]_se n=e(N)" "[y1]_b (q: e(N) k=e(k)) e(k)" "[nope]_b" "[#3]_b" "a=[y1]_b" "(q: [y1]_b)" "([y1]_b)" {
    tried statsby `list', by(g) clear: `two'
    tried rolling `list', window(40) stepsize(10) clear: `two'
    tried simulate `list', reps(1): `two'
}
foreach list in "[y1]_b" "[#2]_se [y1]_b e(N)" "_b [y1]_se" {
    tried bootstrap `list', reps(2) seed(1): `two'
    tried jackknife `list' in 1/12: `two'
}
foreach list in "[/]_b [/]_se" "_b [/]_se e(N)" "_b _se" {
    tried statsby `list', by(g) clear: ologit o x
    tried bootstrap `list', reps(2) seed(1): ologit o x
}
foreach list in "[_]_b" "[y1]_b" "_b r2=e(r2) e(N)" "e(N) _b" "(q: a=_b[x]) e(N)" "" {
    tried statsby `list', by(g) clear: regress y1 x
    tried rolling `list', window(20) stepsize(20) clear: regress y1 x
}
foreach command in "regress y1 i.o x" "regress y1 L.x" "poisson y1 x" {
    tried statsby _b, by(g) clear: `command'
    tried rolling, window(40) stepsize(20) clear: `command'
}
* The lags at the edges of a window come from the periods next to it, and the `if` or `in` of the
* command counts as that of `rolling`.
foreach declared in t "g t" {
    preserve
    if "`declared'" != "t" quietly replace t = _n - 30*(_n > 30)
    quietly tsset `declared'
    foreach command in "regress y1 L.x" "regress D.y1 L(1/2).x" "regress y1 F.x if x > 2" "newey y1 L.x, lag(1)" "regress y1 x if t > 8 [aw=z]" "regress y1 x in 5/50" {
        tried rolling, window(10) stepsize(10) clear: `command'
        tried rolling if t > 7, window(10) stepsize(10) clear: `command'
    }
    restore
}
* What no run can compute stops the command; a level that one group lacks does not.
gen level = cond(g == 1, 1 + mod(_n, 2), 3 + mod(_n, 3))
foreach list in "_b[zz]" "m=nosuch" "[nope]_b[x]" "e(cmd)" "e(b)" "_b[x] nosuch" "e(nothere)" "_b[5.level]" "_b[2.level] _b[x]" "_b[9.level]" {
    tried statsby `list', by(g) clear: regress y1 i.level x
    tried rolling `list', window(40) stepsize(20) clear: regress y1 i.level x
}
frame change out
"#,
    ]
    .concat();
    run_wave2d(&DiffCase::new("expression_lists_with_equations", script).compare_dataset(true));
}

#[test]
fn programs_for_each_group_parity() {
    let script = [
        PREFIX_DATA,
        r#"
program ignores, rclass
    quietly summarize x
    return scalar m = r(mean)
    return scalar n = _N
end
program takes, rclass
    syntax [if] [in]
    quietly summarize x `if' `in'
    return scalar m = r(mean)
    return scalar n = _N
end
program weighs, rclass
    syntax varlist [if] [in] [aw] [, k(real 1)]
    marksample touse
    quietly summarize `varlist' if `touse' [`weight'`exp']
    return scalar m = r(mean)*`k'
    return scalar n = `k'
end
program leaves
    syntax [if]
    quietly summarize x `if'
end
program names, rclass
    syntax varlist
    quietly summarize `varlist'
    return scalar m = r(mean)
    return scalar n = _N
end
program fits, eclass
    syntax [if] [in]
    quietly regress y1 x `if' `in'
end
program all_rows, eclass
    quietly regress y1 x
end
program draws, rclass
    syntax [if]
    return scalar m = runiform()
end
program before
    gettoken colon 0 : 0, parse(":")
    `0'
end
foreach declared in 1 0 {
    if !`declared' quietly tsset, clear
    foreach command in ignores takes "takes if x > 2" "takes in 5/50" "weighs x [aw=z], k(2)" leaves "names x" fits all_rows "quietly takes" "before: summarize x" {
        tried statsby, by(g) clear: `command'
        if `declared' tried rolling, window(20) stepsize(10) clear: `command'
        if `declared' tried rolling if t > 5, window(20) stepsize(10) clear: `command'
    }
    tried statsby m=r(m) n=r(n), by(g) clear total: ignores
    tried statsby m=r(m) n=r(n), by(g) clear: takes
    set seed 1
    tried statsby m=r(m), by(g) clear: draws
}
quietly tsset t
set seed 1
tried rolling m=r(m), window(20) stepsize(10) clear: draws
tried rolling m=r(m) n=r(n), window(20) stepsize(10) recursive clear: ignores
quietly replace t = . in 1/4
gsort -x t
tried rolling m=r(m) n=r(n), window(20) stepsize(10) clear: takes
sort t
quietly replace g = 1 + (_n > 30)
quietly replace t = _n - 30*(_n > 30)
quietly tsset g t
tried rolling m=r(m) n=r(n), window(10) stepsize(10) clear: ignores
tried rolling m=r(m) n=r(n), window(10) stepsize(10) clear: takes
* An older model is gone for `rolling`.
quietly regress y1 z
tried rolling, window(10) clear: takes
quietly regress y1 z
tried rolling _b, window(10) clear: takes
* Without a time variable the data are sorted by the group, the rows of none last.
program place, rclass
    syntax [in]
    return scalar first = id[1]
    return scalar own = "`in'" != ""
    quietly summarize id `in'
    return scalar mean = r(mean)
end
gen id = _n
foreach declared in id "g id" , {
    quietly replace g = cond(id < 8, ., 1 + mod(id*id, 3))
    quietly tsset `declared' `=cond("`declared'" == ",", "clear", "")'
    set sortseed 5
    tried statsby, by(g) clear: place
    tried statsby, by(g, missing) clear: place
    set sortseed 5
    tried statsby if x > 2, by(g) clear total: place
    foreach command in "summarize x" place {
        preserve
        set sortseed 5
        quietly statsby r(mean), by(g) saving(groups, replace): `command'
        frame post out ("`command': `: sortedby' `=id[1]'") (id[2]) (id[31])
        restore
    }
}
frame change out
"#,
    ]
    .concat();
    run_wave2d(&DiffCase::new("programs_for_each_group", script).compare_dataset(true));
}

#[test]
fn row_weights_and_quoted_lists_parity() {
    let script = [
        PREFIX_DATA,
        r##"
* A weight may count the rows, or read other rows: of all of the data, not of the group.
set sortseed 5
quietly replace g = 1 + mod(_n*_n, 3)
gen id = _n
foreach declared in id , {
    quietly tsset `declared' `=cond("`declared'" == ",", "clear", "")'
    foreach weight in _n _N-_n+1 z[_n+1]+1 "1+ _n/_N" "z + 1" {
        tried statsby m=r(mean) n=r(N), by(g) clear: summarize x [aw=`weight']
        tried statsby _b, by(g) clear total: regress y1 x [aw=`weight'] if _n > 7
        if "`declared'" == "," continue
        tried rolling m=r(mean) n=r(N), window(20) stepsize(10) clear: summarize x [aw=`weight'] if id > 5
        tried rolling _b, window(20) stepsize(20) clear: regress y1 x [aw=`weight']
    }
    * So do expressions of the list that read the data.
    foreach list in "m=r(N) n=_N" "a=id[3] b=id" "a=x[_N] b=(r(mean)+id[2])" {
        tried statsby `list', by(g) clear: summarize x
        if "`declared'" == "id" tried rolling `list' if id > 5, window(20) stepsize(20) clear: summarize x
    }
}
quietly tsset id
* Data with a time variable are sorted by it first.
preserve
gsort x -id
tried statsby m=r(mean) n=id[2] if _n > 20, by(g) clear: summarize x [aw=_n]
quietly statsby r(mean), by(g) saving(groups, replace): summarize x
frame post out ("`: sortedby'") (id[1]) (id[60])
restore
* Lists in quotes.
foreach list in `""_b""' `""_se" "_b""' `""_b[x] _se[x]""' `""_b[x]" "_se[x]""' `""r(mean) r(sd)""' `"m="r(mean)" s = "r(sd)""' `""m=r(mean) s=r(sd)""' `"m=(r(mean)) "r(sd)" k=r(N)"' `""t=_b[x]/_se[x]" _b"' "_b[ ]" `""_b _se""' `""_b e(N)""' `""_b[ ]""' `""_b[x] - 1" e(N)"' `""r(mean), r(sd)""' {
    local command = cond(strpos(`"`list'"', "r(mean)"), "summarize x", "regress y1 x")
    tried statsby `list', by(g) clear: `command'
    tried rolling `list', window(20) stepsize(20) clear: `command'
}
foreach list in `""_b _se""' "_b[ ]" {
    tried simulate `list', reps(1): regress y1 x
    tried bootstrap `list', reps(2) seed(1): regress y1 x
}
* The form of older versions has the command in front.
foreach list in "_b" "_b _se e(N)" `""_b[x] _se[x]""' "e(N) k=e(r2)" "" "k=e(r2)/2 e(N)" {
    tried statsby "regress y1 x" `list', by(g) clear
}
tried statsby "sureg (y1 x) (y2 x z)" _b, by(g) clear
tried statsby "regress y1 i.o, robust" _b, by(g) clear total
tried statsby "summarize x" m=r(mean) r(N), by(g) clear
tried statsby "summarize x" m=r(mean) if id > 4, by(g) clear
tried statsby "summarize x if x > 3" m=r(mean), by(g) clear
* Without by() all rows are one group.
tried statsby _b, clear: regress y1 x
tried statsby, clear total: summarize x
tried statsby m=r(mean) n=r(N) if x > 4, by() clear: summarize x [aw=_n]
tried statsby _b, by(g g) clear: regress y1 x
* What is left behind: r(by), r(N_groups), and an older model if nothing was fitted.
foreach by in by(g) "by(g o)" "" {
    quietly regress y2 z in 1/50
    quietly statsby r(mean), `by' saving(groups, replace): summarize x
    quietly count if e(sample)
    frame post out ("`r(by)' `e(depvar)'") (r(N)) (_b[z])
    quietly statsby r(mean), `by' saving(groups, replace): summarize x
    frame post out ("`r(by)' `e(depvar)'") (r(N_groups)) (e(N))
}
* The fit of the last group stays in e(), with its sample if the data stay.
foreach command in "regress y1 x if t > 9" "regress y1 x [aw=_n]" "logit d x" {
    capture gen d = mod(_n, 2)
    ereturn clear
    quietly statsby _b, by(g) saving(groups, replace): `command'
    quietly predict double fitted
    quietly summarize fitted if e(sample)
    frame post out ("`command': `e(cmd)' `=e(N)'") (r(N)) (r(mean))
    drop fitted
    quietly margins, dydx(x)
    matrix b = r(b)
    frame post out ("margins") (b[1,1]) (r(N))
}
quietly replace y1 = . if g == 3
quietly statsby _b, by(g) saving(groups, replace): regress y1 x
frame post out ("no fit: `e(cmd)'") (r(N_groups)) (.)
tried statsby n=id[3] k=id, by(g) clear total: summarize x in 5/40
quietly tsset id
quietly sort x id
tried statsby m=r(mean) in 5/40, by(g) clear: summarize x [aw=_n]
* The total comes before the sort by time, and so does the error of a lag in unsorted data.
tried statsby m=r(mean) a=id[1] in 5/40, by(g) clear total: summarize x
tried statsby m=r(mean) a=id[1], by(g) clear total: summarize x [aw=_n]
foreach command in "regress y2 L.x" "summarize x" {
    capture statsby r(r2), by(g) saving(groups, replace): `command'
    frame post out ("`command': `: sortedby'") (_rc) (id[1])
}
* Without by(), and for a command that takes no `in`, the data keep their order.
program ifonly, rclass
    syntax [if]
    summarize x `if' [aw=_n]
    return scalar m = r(mean)
    return scalar f = id[1]
end
foreach by in "" "by(g)" "by(g) total" {
    foreach command in "a=id[1]: summarize x [aw=_n]" "f=r(f): ifonly" {
        gettoken list run : command, parse(":")
        preserve
        sort x id
        quietly statsby `list', `by' saving(groups, replace) `run'
        frame post out ("`by' `command' `: sortedby'") (id[1]) (id[60])
        use groups, clear
        rename (`=word(subinstr("`list'", "=", " ", 1), 1)') value
        frame post out ("values") (value[1]) (value[_N])
        restore
    }
}
* A time or panel variable that is gone does not sort the data.
quietly bysort o (id): gen place = _n
foreach gone in o place {
    preserve
    quietly xtset o place
    drop `gone'
    sort g x id
    tried statsby a=id[1] m=r(mean), by(g) clear: summarize x [aw=_n]
    quietly statsby r(mean), by(g) saving(groups, replace): summarize x
    frame post out ("without `gone': `: sortedby'") (id[1]) (id[60])
    restore
}
* Names of results are no variables, but c(N) reads the data.
gen N_obs = _n
quietly tsset id
tried rolling e(N) n=c(N), window(20) stepsize(20) clear: regress y2 x
foreach list in `"m=s=="even""' `"m=(s=="even")"' {
    preserve
    gen s = "odd"
    gen even = "odd"
    tried statsby `list', by(g) clear: summarize x
    restore
}
foreach options in "by" "by(, missing)" "by( )" {
    tried statsby r(mean), `options' clear: summarize x
}
* The marks of the sample move with the rows.
foreach command in "regress y2 x [aw=_n] if z > 3" "summarize x" {
    preserve
    sort x id
    quietly regress y1 z if z > 5
    if strpos("`command'", "z > 3") quietly replace g = .
    quietly statsby n=1, by(g) total saving(groups, replace): `command'
    quietly summarize z if e(sample)
    frame post out ("sample of `command': `e(cmd)'") (r(N)) (r(mean))
    restore
}
tried statsby m="r(mean)"+1, by(g) clear: summarize x
tried statsby "m"=r(mean), by(g) clear: summarize x
* The total is the last fit if there is no group.
quietly replace g = .
quietly statsby _b, by(g) total saving(groups, replace): regress y2 x
quietly count if e(sample)
frame post out ("total: `e(cmd)'") (r(N)) (e(N))
frame change out
"##,
    ]
    .concat();
    run_wave2d(&DiffCase::new("row_weights_and_quoted_lists", script).compare_dataset(true));
}

#[test]
fn text_that_touches_the_word_before_parity() {
    let script = [
        PREFIX_DATA,
        r##"
gen d = mod(_n, 2)
quietly tsset g t
* An option ends at the parenthesis that closes its argument.
foreach command in "logit d x, cluster(g)nolog" "logit d x, vce(cluster g)or" "probit d x, level(90)nolog" "poisson y1 x, vce(robust)irr" "glm y1 x, family(gaussian)link(identity)" "tobit y1 x, ll(0)nolog" "ologit o x, cluster(g)nolog" "xtreg y1 x, re vce(robust)level(90)" "xtreg y1 x, fe cluster(g)nonest" "xtgls y1 x, panels(heteroskedastic)corr(ar1)" "ivregress 2sls y1 (x=z), vce(cluster g)first" "qreg y1 x, quantile(.5)level(90)" "newey y1 x, lag(1)force" "regress y1 x, vce(cluster g)noheader" "logit d x, constraints(1)nolog vce(robust)" "logit d x, level (90)nolog" "logit d x, cluster(g)nosuch" {
    capture quietly `command'
    local rc = _rc
    if `rc' frame post out ("`command': `rc'") (.) (.)
    else {
        matrix b = e(b)
        matrix V = e(V)
        frame post out ("`command': `e(cmd)' `e(vce)'") (b[1,1]) (V[1,1])
    }
}
* A quote ends a name.
label variable x"One thing"
label data"Two things"
label variable z`"Three "things""'
tempname fh
file open `fh' using touching.txt, write replace
file write `fh'"abc"_n"def"
file close `fh'
file open `fh' using touching.txt, read
file read `fh' first
file close `fh'
frame post out (`"`: variable label x'/`: data label'/`: variable label z'/`first'"') (.) (.)
keep t x
quietly save touching, replace
quietly merge 1:1 _n using"touching", keep(match)nogenerate
frame post out ("merge") (_N) (c(k))
frame change out
"##,
    ]
    .concat();
    let case = DiffCase::new("text_that_touches_the_word_before", script);
    // `xtgls` and the likelihood fits agree to about eight digits.
    run_wave2d(&case.compare_dataset(true).tolerances(1e-7, 1e-7));
}

#[test]
fn small_forms_of_common_commands_parity() {
    let script = [
        PREFIX_DATA,
        r##"
* The value of an expression with `in` is that of the first row.
foreach exp in "t in 7" "t in 7/9" "t in -2" "t in l" "x[_n+1] in 3" "t[_N] in 3" "sum(t) in 5" `"string(t) + "b" in 2"' "3 in 2" "t in 99" "t in 9/3" "t x" `""t in 3""' {
    local a none
    capture local a = `exp'
    local rc = _rc
    capture global a = `exp'
    frame post out (`"`exp': `a' $a"') (`rc') (_rc)
}
* A lag in at() can have a `c.`.
quietly regress y1 cL.x##cL.z
foreach at in "l.c.x=(1 2)" "cL.x=3 L.c.z=1" "L1.x=2" {
    quietly margins, dydx(l.c.z) at(`at')
    matrix b = r(b)
    frame post out ("at(`at')") (b[1,1]) (b[1,colsof(b)])
}
matrix A = (1,2\3,4)
svmat A, names("v")
frame post out ("svmat") (v1[2]) (v2[1])
outfile t x using small.txt in 1/2, c w replace
outfile t x using small.txt in 1/2, noq nol replace
log using small.log, text replace name("small")
capture log close small
frame post out ("log") (_rc) (.)
quietly sureg (y1 x) (y2 z), cor
frame post out ("sureg") (e(chi2_bp)) (.)
quietly svyset t
quietly svy: tabulate g o, stubw(20) cellw(12) csepw(2)
frame post out ("svy: tabulate") (e(F_Pear)) (.)
frame change out
"##,
    ]
    .concat();
    run_wave2d(&DiffCase::new("small_forms_of_common_commands", script).compare_dataset(true));
}

/// `posted` runs a command and posts its return code and the numbers of `r()`; `printed` keeps what
/// it prints, line by line.
const RESULT_PROGRAMS: &str = r##"
clear
set obs 60
gen id = 1 + int((_n-1)/6)
gen t = 1 + mod(_n-1, 6)
gen x = sin(_n) + 2
gen z = cos(_n*3) + 3
gen u = mod(_n*7, 11)
gen v = mod(_n*5, 7)
gen y = 1 + .1*x - 0.1*z + .03*u + .05*v + mod(_n, 7)/5
gen y2 = x + mod(_n, 5)
gen d = y > 1.9
gen w = 1 + mod(_n, 3)
gen s = 1 + mod(int(_n*1.7), 3)
replace s = . in 9
replace s = .a in 10
gen f = s/3
gen s2 = cond(id < 5, 1, s)
gen gap = t + 5*(t > 4)
gen str2 st = cond(mod(_n,3) == 0, "a", "b")
label define sl 1 "one" 2 "a very long label here"
gen labelled = s
label values labelled sl
label variable labelled "My label of this variable"
xtset id t
frame create out str2000 found double(value)
program posted, rclass
    capture `0'
    local rc = _rc
    local scalars : r(scalars)
    local scalars : list sort scalars
    local shown
    foreach name of local scalars {
        local shown "`shown' `name' `=string(r(`name'), "%7.5g")'"
    }
    frame post out (`"`0':`shown'"') (`rc')
    local matrices : r(matrices)
    local matrices : list sort matrices
    foreach name of local matrices {
        tempname m
        matrix `m' = r(`name')
        local sum 0
        forvalues i = 1/`=rowsof(`m')' {
            forvalues j = 1/`=colsof(`m')' {
                local sum = `sum' + cond(missing(`m'[`i',`j']), 1000, `m'[`i',`j'])*(`i' + 7*`j')
            }
        }
        frame post out (`"`name': `: rowfullnames `m'' / `: colfullnames `m''"') (`sum')
    }
end
program printed
    quietly log using printed.txt, text replace name(printed)
    display "<<<"
    capture noisily `0'
    display ">>>"
    quietly log close printed
    tempname fh
    file open `fh' using printed.txt, read text
    file read `fh' line
    local inside 0
    local lines
    while !r(eof) {
        if `"`line'"' == ">>>" local inside 0
        if `inside' & `"`line'"' != "" local lines `"`lines'`line'|"'
        if `"`line'"' == "<<<" local inside 1
        file read `fh' line
    }
    file close `fh'
    frame post out (`"`lines'"') (.)
end
"##;

#[test]
fn tests_of_nonlinear_equations_parity() {
    let script = [
        RESULT_PROGRAMS,
        r##"
posted testnl _b[x] = 2
quietly regress y x z
foreach command in "_b[x] = 2" "(_b[x]*_b[z] = -1) (_b[x] = 2)" "_b[x]^2 = _b[z]^2 = 4" "(_b[x] = 2) (_b[x]*3 = 6)" "_b[x]*_b[z] = -1, df(20)" "(_b[x] = 2) (_b[z] = 1), mtest(holm) df(12)" "(_b[x] = 2) (2*_b[x] = 4) (_b[z] = 1), mtest(sidak)" "_b[x] = _se[x]" "2 = 2" "ln(_b[x]-9) = 1" "_b[x]" "_b[q] = 1" "x = 2" "_b[x] = 2, df(0)" "_b[x] = 2, df(.)" "_b[x] = 2, level(90)" "_b[x] = 2, nosvyadjust" {
    posted testnl `command'
}
printed testnl _b[x]=_b[z]=_b[_cons], df(20)
printed testnl (_b[x] = 2) (_b[z] = -0.5), mtest(b)
quietly sureg (y x z) (y2 x)
posted testnl [y]_b[x] = [y2]_b[x]
posted testnl _b[y:x] = _b[y2:x]
quietly svyset id [pw=w]
quietly svy: regress y x z
posted testnl (_b[x] = 2) (_b[z] = -0.4)
posted testnl (_b[x] = 2) (_b[z] = -0.4), df(6)
posted testnl (_b[x] = 2) (_b[z] = -0.4), nosvyadjust
quietly logit d x z
posted testnl exp(_b[x]) = 1
posted testnl (_b[x]^2 = 4) (_b[x] = 2)
capture testnl _b[x] = e(N)
frame post out ("e()") (_rc)
* A slope near zero, and names that are variables too.
gen double big = x*1e6
quietly regress y big z
foreach command in "1/_b[big] = 1e7" "ln(abs(_b[big])) = -16" "_b[big] = bi" "[y]c.big#c.z = [y2]c.big#c.z" "[y] c.big#c.z = c.big" "[y]z = _n" "[y]z = x[_n]" "[y]z = x[_N]" {
    scalar bi = 1
    posted testnl `command'
    if strpos("`command'", "bi") quietly sureg (y c.big##c.z) (y2 c.big##c.z)
    capture gen cost = 1
}
* The first step goes past a pole or the end of the domain.
local found
foreach b in 1e-9 .999 .99999 {
    foreach term in "1/_b[a]" "1/_b[a]^2" "1/(1-_b[a])" "_b[c]/(1-_b[a])^2" "ln(1-_b[a])" "1/_b[a] = 1e5" {
        if strpos("`term'", "=") & `b' > .1 continue
        matrix B = (`b', .3)
        matrix V = (min(`b', 1-`b')^2/1e4, 0 \ 0, .01)
        matrix colnames B = a c
        matrix colnames V = a c
        matrix rownames V = a c
        ereturn post B V
        gettoken left : term, parse("=")
        local right = cond(strpos("`term'", "="), 1e5, 1)
        quietly testnl `left' = `right'
        local chi2 = string(r(chi2), "%9.3g")
        quietly nlcom `left'
        matrix V = r(V)
        local found "`found' | `b' `term' `chi2' `=string(V[1,1], "%9.2e")'"
    }
}
* Slopes of zero next to others.
gen double usd = (x + 5)*1e4
quietly logit d usd
quietly nlcom (a: invlogit(_b[_cons] + _b[usd]*5e4)) (b: invlogit(_b[_cons] + _b[usd]*1e8)), post
quietly lincom a - b
local found "`found' | `=string(r(se), "%9.3g")'"
quietly regress y i.s usd z
quietly nlcom _b[z] + _b[1b.s]*ln(abs(_b[usd]))
matrix V = r(V)
frame post out ("`found' `=string(V[1,1], "%9.3g")'") (.)
frame change out
"##,
    ]
    .concat();
    let case = DiffCase::new("tests_of_nonlinear_equations", script).compare_dataset(true);
    run_wave2d(&case.tolerances(1e-7, 1e-7));
}

#[test]
fn single_tests_next_to_a_joint_one_parity() {
    let script = [
        RESULT_PROGRAMS,
        r##"
quietly regress y x z u v
foreach options in mt "mtest(b)" "mtest(sid)" "mtest(noadj)" "mtest()" "mtest(n)" "mtest(B)" "MTEST" "mtest(zz)" "mtest(b) mtest(s)" "mtest df(10)" "mtest(b) notest" {
    posted test x z u v, `options'
}
posted test (x = 1) (2*x = 2) (z = 1), mtest(b)
posted test x, mtest
posted test (x = x), mtest
quietly test x
posted test z, accumulate mtest(b)
posted test x z u v, mtest(h)
printed test (x=0) (z=.1) (u=0) (v=0) (2*x=0) (x+u=0) (3*z=.3) (2*v=0) (_cons=1) (2*_cons=2), mtest
quietly logit d x z
printed test x z, mtest(s)
quietly svyset id [pw=w]
quietly svy: regress y x z
posted test x z, mtest(s)
* Some of the tests have no p-value.
gen twice = 2*x
quietly regress y twice x z u
foreach method in noadj b h s {
    posted test twice x z u, mtest(`method')
}
posted test (x = x) (z = z), mtest(s)
printed testnl (_b[x] = 0) (_b[z] = 0) (_b[u] = 0), mtest(h)
frame change out
"##,
    ]
    .concat();
    let case = DiffCase::new("single_tests_next_to_a_joint_one", script).compare_dataset(true);
    run_wave2d(&case.tolerances(1e-7, 1e-7));
}

#[test]
fn panel_tables_and_sums_over_groups_parity() {
    let script = [
        RESULT_PROGRAMS,
        r##"
foreach rest in "s" "f in 1/20" "st" "s u" "s, foo" "nosuch" "s if x > 9" "L.s" "s [fw=w]" {
    posted xttab `rest'
    posted xttrans `rest'
}
posted xttab
posted xttrans
printed xttab labelled
printed xttrans s2 in 1/50, freq
posted xttrans s if x != t, i(id) t(t)
posted xttrans s, i(t)
posted xttab s, i(t)
frame post out ("`: char _dta[_TSpanel]' `: char _dta[_TStvar]'") (.)
posted xttrans s
xtset, clear
posted xttrans s, t(t)
posted xttrans s, i(id) t(t)
frame post out ("`: char _dta[_TSpanel]' `: char _dta[_TStvar]'") (.)
posted xttrans s if id > 3
xtset id gap
posted xttrans s, fre
sort x
posted xttab s in 1/20
frame post out ("`: sortedby'") (x[1])
sort id gap x
posted xttab s in 1/20, i(id)
sort x
* Neighbours in the panel, not in the group; values as floats.
gen half = t > 3
foreach by in half d {
    bysort `by' (x): xttrans s, fre
    frame post out ("`by'") (r(N))
    by `by': xttab s2 if _n < 45
    frame post out ("") (r(n) + el(r(results),1,2)/100)
}
gen long code = 1e8 + s
posted xttrans code
gen double wide = cond(s == 1, -(2^127), cond(s == 2, 0, cond(mod(x, 2) < 1, 2^(-128), 2^127)))
posted xttrans wide
by d: xttab s2, i(id)
frame post out ("`: char _dta[_TSpanel]' `: char _dta[_TStvar]'") (el(r(results),1,6))
sort id t
posted matrix opaccum A = x z, group(id) opvar(y)
matrix list A
posted matrix opaccum B = x in 1/1, group(id) opvar(y)
foreach rest in "x z, group(id) opvar(y)" "x s if t != 2 in 2/40, group(id) opvar(y) nocons" ", group(id) opvar(y)" "x, group(id) opvar(s)" "x, group(t) opvar(y)" "x, group(id)" "x, opvar(y)" "x [aw=w], group(id) opvar(y)" "i.s, group(id) opvar(y)" "x, group(nosuch) opvar(y)" "x, group(id) opvar(y) dev" {
    matrix A = J(1,1,.)
    posted matrix opaccum A = `rest'
    frame post out ("`: colfullnames A' / `: rowfullnames A'") (trace(A))
    frame post out ("") (A[rowsof(A),1])
}
matrix A == J(2,2,3)
matrix A[1+1,2]==r(N)
frame post out ("==") (A[1,1] + 10*A[2,2])
char x[a] "one two"
char x[b] 5
char s[a] old
char s[c] keep
foreach rest in "x s" "x s, rep" "s" "s x t" "s nosuch" "_dta x" "x s, replace" {
    posted char rename `rest'
    local of_x : char x[]
    local of_s : char s[]
    frame post out ("`: list sort of_x' / `: list sort of_s' / `: char s[a]'") (.)
}
frame change out
"##,
    ]
    .concat();
    run_wave2d(&DiffCase::new("panel_tables_and_sums_over_groups", script).compare_dataset(true));
}

/// Stata's own derivatives are off in some of these.
#[test]
fn derivatives_near_poles_peaks_and_flat_places() {
    let cases = [
        ("1e-9", "1/_b[a]", "1e18"),
        ("-1e-12", "1/_b[a]^2", "2e36"),
        ("1-1e-7", "1/(1-_b[a])", "1e14"),
        ("1-1e-5", "ln(1-_b[a])", "1e5"),
        ("1e-9", "sqrt(_b[a])", ".5/sqrt(1e-9)"),
        ("1e-20", "1/_b[a]", "1e40"),
        ("1", "exp(-(1e6*(_b[a]-1-1e-6))^2)", "2e6*exp(-1)"),
        ("1e-6", "invlogit(1e7*_b[a]-10)", "1e7/4"),
        ("2", "2 + exp(1e3*(_b[a]-2)) - 1e3*_b[a]", "0"),
        ("1", "(_b[a]-1)^2*1e9", "0"),
        ("1e-6", "normal(3e7*_b[a]) + 0*ln(_b[a])", "0"),
        ("1e-5", "1e-3 + exp(-5e6*_b[a])", "5e6*exp(-50)"),
        ("0", "abs(_b[a])", "0"),
        ("3", "1e6 + _b[a]", "1"),
    ];
    let mut session = rustata_kernel::StataSession::new(".");
    for (at, term, slope) in cases {
        let script = format!(
            "matrix B = ({at})\nmatrix V = (1)\nmatrix colnames B = a\nmatrix colnames V = a\n\
             matrix rownames V = a\nereturn post B V\nnlcom {term}\nmatrix W = r(V)\n\
             assert abs(sqrt(W[1,1]) - {slope}) <= 1e-4*{slope} + 1e-5\n"
        );
        session
            .run_script(&script)
            .unwrap_or_else(|error| panic!("{term} at {at}: {error}"));
    }
    // There is no slope at a jump.
    for command in ["nlcom floor(_b[a])", "testnl floor(_b[a]) = 2"] {
        assert!(
            session.run_script(&format!("{command}\n")).is_err(),
            "{command}"
        );
    }
}

/// Stata sorts by the panel and the time first, we refuse row numbers on data in another order.
#[test]
fn row_numbers_of_panel_tables_need_sorted_panels() {
    for declared in ["xtset id t", "iis id\ntis t"] {
        for order in ["id x", "id", "x", "id t"] {
            for rows in ["in 1/20", "if _n < 9", "if s[_n-1] == 1", "if sum(x) < 99"] {
                let mut session = rustata_kernel::StataSession::new(".");
                let data = "set obs 40\ngen id = 1 + int((_n-1)/4)\ngen t = 1 + mod(_n-1, 4)\n\
                            gen s = mod(_n, 3)\ngen x = mod(_n*7, 41)\n";
                let script = format!("{data}{declared}\nsort {order}\nxttab s {rows}, i(id)\n");
                let result = session.run_script(&script);
                assert_eq!(
                    result.is_ok(),
                    order == "id t",
                    "{declared}, {order}, {rows}"
                );
            }
        }
    }
}

#[test]
fn leftovers_of_group_commands_and_options_parity() {
    let script = [
        PREFIX_DATA,
        r##"
* The number of random numbers that the sorts take, seen in the order of ties afterwards.
gen p6 = 1 + int((_n - 1)/10)
foreach clauses in "" "if t <= 50" "if t > 10" "if t != 30" {
    foreach group in g o p6 {
        sort t
        set sortseed 777
        quietly statsby m=r(mean) `clauses', by(`group') saving(sorted, replace): summarize x
        sort o
        frame post out ("`group' `clauses'") (t[1]) (t[31])
    }
}
sort t
foreach list in `""r(mean)" (r(sd))"' `""m=" (r(mean))"' `""_b"=r(mean)"' `""r(mean)" r(sd)"' {
    capture statsby `list', by(g) saving(listed, replace): summarize x
    local rc = _rc
    capture rolling `list', window(20) stepsize(20) saving(listed, replace): summarize x
    frame post out (`"`list'"') (`rc') (_rc)
}
gen byte flag = mod(t, 2)
capture statsby "(_b[x:z])" "(_b[x:z]/_b[y2:z])", by(g) saving(listed, replace): sureg (x z) (y2 z)
frame post out ("equations") (_rc) (.)
quietly regress y2 z
quietly statsby n=1, by(g) saving(listed, replace): ereturn post, esample(flag)
frame post out ("fit: `e(cmd)'") (e(N)) (.)
quietly svyset t
foreach options in "STUBW(20)" "stubw(20) stubw(20)" "stubw(abc)" "stubw(2.5)" "stubw(-1)" "cellw" "csepwidth(2)" "missing" "mis" {
    capture svy: tabulate g o, `options'
    frame post out ("svy: tabulate, `options'") (_rc) (.)
}
foreach options in comma Comma "comma(1)" "comma comma" wide "wide(1)" noquote NOQ nolabel missing {
    capture outfile t x using small.txt in 1/2, `options' replace
    frame post out ("outfile, `options'") (_rc) (.)
}
keep t x
rename x other
quietly save touching, replace
capture merge t using"touching"
frame post out ("merge") (_rc) (.)
capture joinby t using"touching"
frame post out ("joinby") (_rc) (_N)
frame change out
"##,
    ]
    .concat();
    let case = DiffCase::new("leftovers_of_group_commands_and_options", script);
    run_wave2d(&case.compare_dataset(true));
}
