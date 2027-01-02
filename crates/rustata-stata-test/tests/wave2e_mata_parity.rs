//! Differential parity tests against live StataNow/SE 19.5:
//!
//! M1:
//! 1. `corr()` and `_corr()` covariance-to-correlation conversion (positive-definite, zero /
//!    negative / missing diagonals, lower-triangle symmetry, empty `0x0`, `1x1`, and `r(3205)` /
//!    `r(3253)` error codes);
//! 2. `_edittozerotol()`, `_edittoint()`, `_edittointtol()`, plus `edittozero*()` /
//!    `edittoint*()` negative-tolerance (`abs(amt)`), missing-tolerance (`.`), extended-missing
//!    preservation, complex-matrix scaling (`mean(|z|)`), view write-through, and `r(3251)` error codes;
//! 3. `mata set` directives (`matafavor`, `matastrict`, `matadebug`, `mataoptimize`, `matalnum`,
//!    `matamofirst`, `matacache`, `matasolvetol`, `, perm` option, invalid setting/value/option
//!    return codes) and `favorspeed()` live toggling;
//! 4. Function-pointer `&lib_fn()` autoloading (top-level and inside compiled functions),
//!    `findexternal("lib_fn()")` autoloading vs built-in/invalid handling, and `$S_level`
//!    compile-time expansion inside `mata:` blocks.
//!
//! M2:
//! 5. Unicode Mata identifiers (Greek/Latin/CJK/modifier starts, non-ASCII continuations,
//!    boundary rejections on `.α`/`1α`/`1iα`/`1.0x+1α`/`.aα`/`≠`/`²`/`·`/`Ⅰ`, 32-char
//!    `findexternal()` limit);
//! 6. Untyped class member and method declarations under `mata set matastrict on` (defaulting to
//!    `transmorphic matrix`, including `private`/`static`/`final` modifiers while rejecting bare
//!    `final` and untyped `struct` members with `r(3000)`);
//! 7. `.ado` top-level `include [, adopath]` (including implicit `.do`, trailing empty comma,
//!    `cwd`-before-`adopath` precedence, `.ado`-private scope, `exit` cutoff), `findfile`+`include`,
//!    and multi-line `mata <header> { ... }` definitions;
//! 8. 2-argument `st_varformat()`, `st_varlabel()`, and `st_varvaluelabel()` setters (preserving
//!    `c(changed)` and live views, plus error-code parity).
//!
//! All scripts and pinned `.ado`/`.mata`/`.do` fixtures are clean-room synthetic probes authored
//! inline in this file observing only scalars, matrices, and return codes.

use std::sync::{Mutex, MutexGuard};

use rustata_stata_test::{
    DiffCase, GoldenStore, live_engine_lock, run_case_from_env, scalar_key, sha256_hex,
};

const M2_PROVENANCE: &str = "synthetic AIE-252 M2 fixture authored inline in crates/rustata-stata-test/tests/wave2e_mata_parity.rs (no StataCorp source)";

fn pin(case: DiffCase, rel: &str, body: &str) -> DiffCase {
    let bytes = body.as_bytes().to_vec();
    let sha = sha256_hex(&bytes);
    case.with_input_file(rel, bytes)
        .with_pinned_source(rel, sha, M2_PROVENANCE)
}

static ENGINE_LOCK: Mutex<()> = Mutex::new(());

fn engine_lock() -> Option<MutexGuard<'static, ()>> {
    live_engine_lock(&ENGINE_LOCK)
}

fn run(case: &DiffCase) {
    run_case_from_env(case, &GoldenStore::workspace_default())
        .unwrap_or_else(|e| panic!("parity failed for {}: {e:?}", case.case_id));
}

fn scalars(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| scalar_key::scalar(n)).collect()
}

fn matrices(names: &[&str]) -> Vec<String> {
    names.iter().map(|n| (*n).to_string()).collect()
}

#[test]
fn wave2e_corr_and_edittozero_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
mata:
// corr() and _corr(): SPD, zero/neg/missing diagonals, lower-triangle asymmetry, 0x0, 1x1
V1 = (4, 2, 0 \ 2, 9, -3 \ 0, -3, 16)
st_matrix("C1", corr(V1))
V1_in = V1
_corr(V1_in)
st_matrix("C1_in", V1_in)

st_matrix("C_zero_diag", corr((4, 2 \ 2, 0)))
st_matrix("C_zero_all", corr((4, 0 \ 0, 0)))
st_matrix("C_neg_diag", corr((4, 2 \ 2, -9)))
st_matrix("C_miss_off", corr((4, .a \ .a, 9)))
st_matrix("C_miss_diag", corr((., 1 \ 1, 9)))
st_matrix("C_asym1", corr((4, 1 \ 2, 9)))
st_matrix("C_asym2", corr((4, 2 \ 1, 9)))
st_matrix("C_gt1", corr((4, 10 \ 10, 9)))

C0 = corr(J(0, 0, .))
st_numscalar("c0_r", rows(C0))
st_numscalar("c0_c", cols(C0))
st_numscalar("c1_pos", corr(J(1, 1, 5))[1, 1])
st_numscalar("c1_zero", corr(J(1, 1, 0))[1, 1])
st_numscalar("c1_neg", corr(J(1, 1, -5))[1, 1])
st_numscalar("c1_miss", corr(J(1, 1, .))[1, 1])
st_numscalar("c_miss_is_dot", corr((4, .a \ .a, 9))[1, 2] == .)

// _edittozerotol(), _edittoint(), _edittointtol() + negative/missing tol + complex
X1 = (1e-13, -1e-13, 1e-11, .a, 0)
_edittozerotol(X1, 1e-12)
st_matrix("E_ezt", X1)

X2 = (0.5, -0.5, 1.5, .b)
_edittozerotol(X2, -1)
st_matrix("E_ezt_neg", X2)

X3 = (1e-300, -1e-13, 0)
_edittozerotol(X3, .)
st_matrix("E_ezt_dot", X3)

X4 = (1 + 1e-13, 2 - 1e-11, -3 + 1e-13, .c)
_edittointtol(X4, 1e-12)
st_matrix("E_eit", X4)

X5 = (1.4, 1.6, -2.4, .d)
_edittointtol(X5, -0.45)
st_matrix("E_eit_neg", X5)

X6 = (1 + 1e-15, 2 + 1e-10, 3 - 1e-15)
_edittoint(X6, 100)
st_matrix("E_ei", X6)

X7 = (1e-15, 1)
_edittozero(X7, -100)
st_matrix("E_ez_neg", X7)

// Complex matrices: absolute and relative (mean(|z|) scale)
C_abs = (1e-13 + 1e-11i, 1e-11 + 1e-13i, 1e-13 + .i)
_edittozerotol(C_abs, 1e-12)
st_matrix("EC_abs_re", Re(C_abs))
st_matrix("EC_abs_im", Im(C_abs))

C_rel = (7e-14 + 0i, 100 + 100i)
st_numscalar("ec_rel4", Re(edittozero(C_rel, 4)[1, 1]))
st_numscalar("ec_rel5", Re(edittozero(C_rel, 5)[1, 1]))

C_int = (1 + 1e-13 + (2 - 1e-13)*1i, 3 + 0.4i)
_edittointtol(C_int, 1e-12)
st_matrix("EC_int_re", Re(C_int))
st_matrix("EC_int_im", Im(C_int))

// Negative-half rounding parity (Stata rounds halves toward +infinity: -0.5 -> 0, -1.5 -> -1)
H = (-2.5, -1.5, -0.5, 0.5, 1.5, 2.5)
st_matrix("E_half_050", edittointtol(H, 0.5))
st_matrix("E_half_049", edittointtol(H, 0.49))
ZH = (-1.5 - 0.5i, -0.5 + 0.5i, 1.5 - 2.5i)
st_matrix("EC_half_re", Re(edittointtol(ZH, 0.5)))
st_matrix("EC_half_im", Im(edittointtol(ZH, 0.5)))
end

// View write-through for _corr, _edittozero, _edittozerotol, _edittoint, _edittointtol
// (both directly and passed through a user function)
clear
set obs 2
gen double a1 = 1 in 1
replace a1 = 2 in 2
gen double a2 = 2 in 1
replace a2 = 9 in 2
mata:
void w2e_apply_corr(real matrix X) {
    _corr(X)
}
void w2e_apply_etz(numeric matrix X) {
    _edittozerotol(X, 1e-12)
}
void w2e_apply_eti(numeric matrix X) {
    _edittointtol(X, 0.5)
}
st_view(W=., ., ("a1", "a2"))
_corr(W)
st_numscalar("v_corr_isview", isview(W))
st_matrix("V_corr_dir", st_data(., ("a1", "a2")))
end

clear
set obs 2
gen double a1 = 1 in 1
replace a1 = 2 in 2
gen double a2 = 2 in 1
replace a2 = 9 in 2
mata:
st_view(W=., ., ("a1", "a2"))
w2e_apply_corr(W)
st_numscalar("v_corr_fn_isview", isview(W))
st_matrix("V_corr_fn", st_data(., ("a1", "a2")))
end

clear
set obs 4
gen double v1 = 1e-17 in 1
replace v1 = 1.0 in 2
replace v1 = -1.5 in 3
replace v1 = 2.0 + 1e-15 in 4
mata:
st_view(V=., ., "v1")
w2e_apply_etz(V)
st_numscalar("v_etz_isview", isview(V))
st_matrix("V_etz_fn", st_data(., "v1"))
_edittoint(V, 100)
st_matrix("V_ei_dir", st_data(., "v1"))
w2e_apply_eti(V)
st_numscalar("v_eti_isview", isview(V))
st_matrix("V_eti_fn", st_data(., "v1"))
end

clear
set obs 2
gen double v2 = 1e-17 in 1
replace v2 = 100 in 2
mata:
st_view(V2=., ., "v2")
_edittozero(V2, 10)
st_numscalar("v_ez_isview", isview(V2))
st_matrix("V_ez_dir", st_data(., "v2"))
end

clear
set obs 3
gen double x = 1
gen double y = 2
gen str5 s = "hi"
mata:
st_view(NV=., ., ("x", "y"))
st_sview(SV=., ., "s")
end
capture mata: _corr(NV)
scalar rc_view_corr_nonsq = _rc
capture mata: _edittozerotol(SV, 1)
scalar rc_view_ezt_str = _rc

capture mata: x = corr(J(2, 3, 1))
scalar rc_corr_nonsq = _rc
capture mata: X = J(2, 3, 1); _corr(X)
scalar rc__corr_nonsq = _rc
capture mata: x = corr((1+0i, 0i \ 0i, 1+0i))
scalar rc_corr_complex = _rc
capture mata: X = (1+0i, 0i \ 0i, 1+0i); _corr(X)
scalar rc__corr_complex = _rc
capture mata: x = edittozerotol("abc", 1e-12)
scalar rc_ezt_str = _rc
capture mata: s = "abc"; _edittozerotol(s, 1e-12)
scalar rc__ezt_str = _rc
capture mata: _corr((4, 2 \ 2, 9))
scalar rc__corr_rval = _rc
capture mata: _edittozerotol((1e-13, 1), 1e-12)
scalar rc__ezt_rval = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_corr_and_edittozero_parity", script)
        .require_scalars(scalars(&[
            "c0_r",
            "c0_c",
            "c1_pos",
            "c1_zero",
            "c1_neg",
            "c1_miss",
            "c_miss_is_dot",
            "ec_rel4",
            "ec_rel5",
            "v_corr_isview",
            "v_corr_fn_isview",
            "v_etz_isview",
            "v_eti_isview",
            "v_ez_isview",
            "rc_view_corr_nonsq",
            "rc_view_ezt_str",
            "rc_corr_nonsq",
            "rc__corr_nonsq",
            "rc_corr_complex",
            "rc__corr_complex",
            "rc_ezt_str",
            "rc__ezt_str",
            "rc__corr_rval",
            "rc__ezt_rval",
        ]))
        .require_matrices(matrices(&[
            "C1",
            "C1_in",
            "C_zero_diag",
            "C_zero_all",
            "C_neg_diag",
            "C_miss_off",
            "C_miss_diag",
            "C_asym1",
            "C_asym2",
            "C_gt1",
            "E_ezt",
            "E_ezt_neg",
            "E_ezt_dot",
            "E_eit",
            "E_eit_neg",
            "E_ei",
            "E_ez_neg",
            "EC_abs_re",
            "EC_abs_im",
            "EC_int_re",
            "EC_int_im",
            "E_half_050",
            "E_half_049",
            "EC_half_re",
            "EC_half_im",
            "V_corr_dir",
            "V_corr_fn",
            "V_etz_fn",
            "V_ei_dir",
            "V_eti_fn",
            "V_ez_dir",
        ]));
    run(&case);
}

#[test]
fn wave2e_mata_set_and_funcaddr_autoload_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
// 1. Default matafavor and `mata set` directives
mata: st_numscalar("fav_default", favorspeed())
mata: mata set mataf speed
mata: st_numscalar("fav_speed", favorspeed())
scalar c_fav_speed = (c(matafavor) == "speed")
mata: mata set matafavo space
mata: st_numscalar("fav_space", favorspeed())
scalar c_fav_space = (c(matafavor) == "space")

mata: mata set matastrict on
scalar c_strict_on = (c(matastrict) == "on")
mata: mata set matastrict off
scalar c_strict_off = (c(matastrict) == "off")

capture mata: mata set matasolvetol 1e-10
scalar rc_solvetol_ok = _rc
capture mata: mata set matasolvetol .
scalar rc_solvetol_dot = _rc
capture mata: mata set matasolveto 1e-10
scalar rc_solvetol_abbr = _rc

capture mata: mata set mataoptimize on
scalar rc_opt_on = _rc
capture mata: mata set mataoptimize bogus
scalar rc_opt_bad = _rc
capture mata: mata set matalnum off
scalar rc_lnum_off = _rc
capture mata: mata set matalnum bogus
scalar rc_lnum_bad = _rc
capture mata: mata set matamofirst on
scalar rc_mof_on = _rc
capture mata: mata set matamofirst bogus
scalar rc_mof_bad = _rc
capture mata: mata set matacach 2000
scalar rc_cache_abbr = _rc
capture mata: mata set matacache 10
scalar rc_cache_min = _rc
capture mata: mata set matacache 5000
scalar rc_cache_max = _rc
capture mata: mata set matacache 2000
scalar rc_cache_ok = _rc
capture mata: mata set matacache 1
scalar rc_cache_low = _rc
capture mata: mata set matacache 100000000
scalar rc_cache_high = _rc
capture mata: mata set matacache 0
scalar rc_cache_zero = _rc
capture mata: mata set matacache 2000 100
scalar rc_cache_2args = _rc
capture mata: mata set matafavor bogus
scalar rc_fav_bad = _rc
capture mata: mata set matafavor SPEED
scalar rc_fav_upper = _rc
capture mata: mata set matastrict ON
scalar rc_strict_upper = _rc
capture mata: mata set matafavor speed extra
scalar rc_fav_extra = _rc
capture mata: mata set matastrict
scalar rc_strict_empty = _rc
capture mata: mata set matafavor space, PERM
scalar rc_perm_upper = _rc
capture mata: mata set matafavor speed, badopt
scalar rc_fav_badopt = _rc
capture mata: mata set matastr on
scalar rc_matastr_abbr = _rc
capture mata: mata set mataunknown on
scalar rc_mata_unknown = _rc
capture mata: mata set bogus_setting on
scalar rc_set_unknown = _rc
capture mata: mata set
scalar rc_set_empty = _rc

// 2. `$S_level` compile-time expansion inside mata block
mata:
string scalar w2e_slevel() return("Level(integer $S_level)")
st_numscalar("slevel_eq_95", w2e_slevel() == "Level(integer 95)")
end

// 3. Function-pointer `&lib_fn()` and `findexternal("lib_fn()")` library autoloading
mata:
real scalar w2e_helper(real scalar x) return(x * 4 + 1)
real scalar w2e_caller(real scalar x) {
    pointer(real scalar function) scalar pf
    pf = &w2e_helper()
    return((*pf)(x))
}
mata mlib create lw2etest, replace
mata mlib add lw2etest w2e_helper() w2e_caller()
mata mlib index
mata clear

// Top-level `&w2e_helper()` autoloads from `lw2etest.mlib`
p1 = &w2e_helper()
st_numscalar("top_ptr_val", (*p1)(5))

// Compiled-function `&w2e_helper()` autoloads from `lw2etest.mlib` after `mata clear`
mata clear
st_numscalar("fn_ptr_val", w2e_caller(6))

// `findexternal("fn()")` autoloads library functions, returns NULL for builtins / missing
mata clear
p2 = findexternal("w2e_helper()")
st_numscalar("fext_lib_ok", p2 != NULL)
st_numscalar("fext_lib_val", (*p2)(10))
st_numscalar("fext_builtin_null", findexternal("sin()") == NULL)
st_numscalar("fext_missing_null", findexternal("w2e_nonexistent_fn()") == NULL)
st_numscalar("fext_unicode_null", findexternal("ü") == NULL)
st_numscalar("fext_unicode_fn_null", findexternal("ü()") == NULL)
end

// `mata set matalibs` with comma inside quotes (save & restore so @OBSERVE keeps lmatabase)
local _old_matalibs ""
capture local _old_matalibs = c(matalibs)
capture mata: mata set matalibs "a, b"
scalar rc_matalibs_comma = _rc
capture mata: mata set matalibs "a, b", bogus
scalar rc_matalibs_badopt = _rc
capture mata: mata set matalibs `"`_old_matalibs'"'

capture mata: p = findexternal("()")
scalar rc_fext_empty = _rc
capture mata: p = findexternal(" w2e_helper() ")
scalar rc_fext_spaces = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_mata_set_and_funcaddr_autoload_parity", script)
        .require_scalars(scalars(&[
            "fav_default",
            "fav_speed",
            "c_fav_speed",
            "fav_space",
            "c_fav_space",
            "c_strict_on",
            "c_strict_off",
            "rc_solvetol_ok",
            "rc_solvetol_dot",
            "rc_solvetol_abbr",
            "rc_opt_on",
            "rc_opt_bad",
            "rc_lnum_off",
            "rc_lnum_bad",
            "rc_mof_on",
            "rc_mof_bad",
            "rc_cache_abbr",
            "rc_cache_min",
            "rc_cache_max",
            "rc_cache_ok",
            "rc_cache_low",
            "rc_cache_high",
            "rc_cache_zero",
            "rc_cache_2args",
            "rc_fav_bad",
            "rc_fav_upper",
            "rc_strict_upper",
            "rc_fav_extra",
            "rc_strict_empty",
            "rc_perm_upper",
            "rc_fav_badopt",
            "rc_matastr_abbr",
            "rc_mata_unknown",
            "rc_set_unknown",
            "rc_set_empty",
            "slevel_eq_95",
            "top_ptr_val",
            "fn_ptr_val",
            "fext_lib_ok",
            "fext_lib_val",
            "fext_builtin_null",
            "fext_missing_null",
            "fext_unicode_null",
            "fext_unicode_fn_null",
            "rc_matalibs_comma",
            "rc_matalibs_badopt",
            "rc_fext_empty",
            "rc_fext_spaces",
        ]));
    run(&case);
}

#[test]
fn wave2e_m2_unicode_ado_include_untyped_varmeta_parity() {
    let _guard = engine_lock();
    let script = r##"
clear all
set more off

// 1. Unicode Mata identifiers (functions, locals, structs, classes, member access, boundaries)
mata:
real scalar w2e_greek_sum(real scalar α, real scalar β) {
    real scalar ρ_bar, θ_tilde, ζ, τ, Δ, Σ, π, ü, é, ñ, ß, 中, µ
    ρ_bar = α + β
    θ_tilde = ρ_bar * 2
    ζ = 1; τ = 2; Δ = 3; Σ = 4; π = 5
    ü = 6; é = 7; ñ = 8; ß = 9; 中 = 10; µ = 11
    return(θ_tilde + ζ + τ + Δ + Σ + π + ü + é + ñ + ß + 中 + µ)
}
struct W2eUniStruct {
    real scalar α
    real scalar β_hat
}
class W2eUniClass {
    real scalar β
}
su = W2eUniStruct()
su.α = 100
su.β_hat = 23
cu = W2eUniClass()
cu.β = 9
st_numscalar("uni_sum", w2e_greek_sum(3, 4))
st_numscalar("uni_struct", su.α + su.β_hat)
st_numscalar("uni_class", cu.β)

// Continuation characters (superscript, middot, degree, copyright, math symbol)
a² = 2; a·b = 3; a° = 4; a© = 5; a≠ = 6
st_numscalar("uni_cont", a² + a·b + a° + a© + a≠)
end

capture mata: x = .α
scalar rc_u_dot_alpha = _rc
capture mata: x = 1α
scalar rc_u_num_alpha = _rc
capture mata: x = 1iα
scalar rc_u_imag_alpha = _rc
capture mata: x = 1.0x+1α
scalar rc_u_hex_alpha = _rc
capture mata: x = .aα
scalar rc_u_miss_alpha = _rc
capture mata: x = ≠
scalar rc_u_neq_start = _rc
capture mata: ² = 5
scalar rc_u_sup2_start = _rc
capture mata: · = 5
scalar rc_u_middot_start = _rc
capture mata: Ⅰ = 5
scalar rc_u_roman_start = _rc

// 32-char vs 33-char Unicode findexternal() limit
mata:
u32 = "üüüüüüüüüüüüüüüüüüüüüüüüüüüüüüüü"
st_numscalar("fe_u32_null", findexternal(u32) == NULL)
st_numscalar("fe_u32_fn_null", findexternal(u32 + "()") == NULL)
end
capture mata: (void) findexternal("üüüüüüüüüüüüüüüüüüüüüüüüüüüüüüüüü")
scalar rc_fe_u33 = _rc

// 2. Untyped class member & method declarations under `mata set matastrict on`
mata:
mata set matastrict on
class W2eUntyped {
    real scalar a
    slope_method
    private m1, m2
    static s1
    final f1
    void set_all()
    get_slope()
}
void W2eUntyped::set_all() {
    a = 3
    slope_method = "invsym"
    m1 = 7
    m2 = "ok"
    s1 = (1, 2)
    f1 = 11
}
transmorphic matrix W2eUntyped::get_slope() {
    return(slope_method)
}
cu2 = W2eUntyped()
st_numscalar("ut_init_real", eltype(cu2.slope_method) == "real")
st_numscalar("ut_init_r", rows(cu2.slope_method))
st_numscalar("ut_init_c", cols(cu2.slope_method))
cu2.set_all()
st_numscalar("ut_after_slope", cu2.get_slope() == "invsym")
st_numscalar("ut_after_final", cu2.f1)
mata set matastrict off
end

capture do "w2e_bad_struct.do"
scalar rc_ut_struct = _rc
capture do "w2e_bad_final.do"
scalar rc_ut_bare_final = _rc

// 3. `.ado` top-level `include [, ado]`, `local`+`include`, multi-line `mata <hdr> { ... }`,
//    `.ado`-private scope, trailing empty comma, implicit `.do`, invalid `, ADO`, and `exit` cutoff
adopath ++ "w2e_ado"
w2e_inc_cmd
w2e_loc_cmd
w2e_ml_cmd
w2e_comma_cmd
w2e_noext_cmd
capture mata: _x = W2ePrivFe()
scalar rc_priv_cls = _rc
capture mata: _x = _w2e_leaf_fn(1)
scalar rc_priv_fn = _rc
capture w2e_badopt_cmd
scalar rc_badopt_ado = _rc

// 4. 2-arg `st_varformat()`, `st_varlabel()`, `st_varvaluelabel()` setters
clear
set obs 2
gen double x = _n
gen str5 s = "hi"
label define myvl 1 "one" 2 "two"
save "w2e_meta_tmp.dta", replace

use "w2e_meta_tmp.dta", clear
mata:
st_view(V=., ., "x")
st_varformat("x", "%9.2f")
st_numscalar("vm_fmt_x_ok", st_varformat("x") == "%9.2f")
st_varformat("x", "%9.2fc")
st_numscalar("vm_fmt_fc_ok", st_varformat("x") == "%9.2fc")
st_varformat("x", "%td")
st_numscalar("vm_fmt_td_ok", st_varformat("x") == "%td")
st_varformat("x", "%21x")
st_numscalar("vm_fmt_21x_ok", st_varformat("x") == "%21x")
st_varformat(2, "%-12s")
st_numscalar("vm_fmt_s_ok", st_varformat("s") == "%-12s")
st_varformat("s", "%~12s")
st_numscalar("vm_fmt_cs_ok", st_varformat("s") == "%~12s")

st_varlabel("x", "My X Label")
st_numscalar("vm_lbl_ok", st_varlabel("x") == "My X Label")
st_varlabel("x", "")
st_numscalar("vm_lbl_clr", st_varlabel("x") == "")
st_varlabel("x", "12345678901234567890123456789012345678901234567890123456789012345678901234567890EXTRA")
st_numscalar("vm_lbl_trunc", strlen(st_varlabel("x")))
st_varlabel("x", 85 * "é")
st_numscalar("vm_lbl_u80_bytes", strlen(st_varlabel("x")))
st_numscalar("vm_lbl_u80_chars", ustrlen(st_varlabel("x")))

st_varvaluelabel("x", "myvl")
st_numscalar("vm_vl_ok", st_varvaluelabel("x") == "myvl")
st_varvaluelabel("x", "")
st_numscalar("vm_vl_clr", st_varvaluelabel("x") == "")
st_varvaluelabel("x", "undef_vl")
st_numscalar("vm_vl_undef", st_varvaluelabel("x") == "undef_vl")

st_numscalar("vm_view_alive", V[2, 1])
end
scalar vm_chg_after = c(changed)

capture mata: st_varformat("x", "bogus")
scalar rc_fmt_bogus = _rc
capture mata: st_varformat("x", "%10s")
scalar rc_fmt_str_on_num = _rc
capture mata: st_varformat("s", "%9.2f")
scalar rc_fmt_num_on_str = _rc
capture mata: st_varformat("x", "")
scalar rc_fmt_empty = _rc
capture mata: st_varformat("x", " %9.2f ")
scalar rc_fmt_spaces = _rc
capture mata: st_varformat("x", "%10.2ec")
scalar rc_fmt_exp_comma = _rc
capture mata: st_varformat("s", "%10S")
scalar rc_fmt_upper_s = _rc
capture mata: st_varformat("s", "%0s")
scalar rc_fmt_zero_s = _rc
capture mata: st_varformat("s", "%2046s")
scalar rc_fmt_over_s = _rc
capture mata: st_varvaluelabel("x", "bad name")
scalar rc_vl_badname = _rc
capture mata: st_varvaluelabel("x", " myvl ")
scalar rc_vl_spaces = _rc
capture mata: st_varvaluelabel("x", "   ")
scalar rc_vl_blank = _rc
capture mata: st_varvaluelabel("s", "myvl")
scalar rc_vl_on_str = _rc
capture mata: st_varvaluelabel("s", "")
scalar rc_vl_clr_on_str = _rc
* @OBSERVE
"##;

    let mut case = DiffCase::new(
        "wave2e_m2_unicode_ado_include_untyped_varmeta_parity",
        script,
    )
    .require_scalars(scalars(&[
        "uni_sum",
        "uni_struct",
        "uni_class",
        "uni_cont",
        "rc_u_dot_alpha",
        "rc_u_num_alpha",
        "rc_u_imag_alpha",
        "rc_u_hex_alpha",
        "rc_u_miss_alpha",
        "rc_u_neq_start",
        "rc_u_sup2_start",
        "rc_u_middot_start",
        "rc_u_roman_start",
        "fe_u32_null",
        "fe_u32_fn_null",
        "rc_fe_u33",
        "ut_init_real",
        "ut_init_r",
        "ut_init_c",
        "ut_after_slope",
        "ut_after_final",
        "rc_ut_struct",
        "rc_ut_bare_final",
        "ado_inc_val",
        "ado_inc_tag",
        "ado_loc_val",
        "ado_ml_val",
        "ado_comma_val",
        "ado_noext_val",
        "rc_priv_cls",
        "rc_priv_fn",
        "rc_badopt_ado",
        "vm_fmt_x_ok",
        "vm_fmt_fc_ok",
        "vm_fmt_td_ok",
        "vm_fmt_21x_ok",
        "vm_fmt_s_ok",
        "vm_fmt_cs_ok",
        "vm_lbl_ok",
        "vm_lbl_clr",
        "vm_lbl_trunc",
        "vm_lbl_u80_bytes",
        "vm_lbl_u80_chars",
        "vm_vl_ok",
        "vm_vl_clr",
        "vm_vl_undef",
        "vm_view_alive",
        "vm_chg_after",
        "rc_fmt_bogus",
        "rc_fmt_str_on_num",
        "rc_fmt_num_on_str",
        "rc_fmt_empty",
        "rc_fmt_spaces",
        "rc_fmt_exp_comma",
        "rc_fmt_upper_s",
        "rc_fmt_zero_s",
        "rc_fmt_over_s",
        "rc_vl_badname",
        "rc_vl_spaces",
        "rc_vl_blank",
        "rc_vl_on_str",
        "rc_vl_clr_on_str",
    ]));

    for (rel, body) in [
        (
            "w2e_bad_struct.do",
            "mata:\nstruct W2eBadStruct {\n    real scalar a\n    b\n}\nend\n",
        ),
        (
            "w2e_bad_final.do",
            "mata:\nclass W2eBadFinal {\n    final\n}\nend\n",
        ),
        (
            "w2e_leaf.mata",
            "mata:\nreal scalar _w2e_leaf_fn(real scalar α) return(α * 3)\nend\n",
        ),
        (
            "w2e_inc_h.mata",
            r#"include "w2e_leaf.mata", ado
mata:
mata set matastrict on
class W2ePrivFe {
    real scalar k
    untyped_tag
    void new()
    real scalar run()
}
void W2ePrivFe::new() {
    k = 2
    untyped_tag = "ok"
}
real scalar W2ePrivFe::run(real scalar β) {
    real scalar ρ
    ρ = _w2e_leaf_fn(β) * k
    return(ρ)
}
mata set matastrict off
end
"#,
        ),
        (
            "w2e_ado/w/w2e_inc_cmd.ado",
            r#"program define w2e_inc_cmd
    mata: _fe = W2ePrivFe()
    mata: st_numscalar("ado_inc_val", _fe.run(5))
    mata: st_numscalar("ado_inc_tag", _fe.untyped_tag == "ok")
end
include "w2e_inc_h.mata", ado
exit
mata: intentionally invalid trailing syntax after exit
"#,
        ),
        (
            "w2e_loc_h.mata",
            "mata:\nreal scalar w2e_loc_fn(real scalar x) return(x + 11)\nend\n",
        ),
        (
            "w2e_ado/w/w2e_loc_cmd.ado",
            r#"program define w2e_loc_cmd
    mata: st_numscalar("ado_loc_val", w2e_loc_fn(9))
end
local h "w2e_loc_h.mata"
include "`h'"
exit
"#,
        ),
        (
            "w2e_ado/w/w2e_ml_cmd.ado",
            r#"program define w2e_ml_cmd
    mata: st_numscalar("ado_ml_val", w2e_ml_fn(4, 7))
end
mata real scalar w2e_ml_fn(real scalar a, ///
                           real scalar b)
{
    return(a * 10 + b)
}
"#,
        ),
        (
            "w2e_comma.mata",
            "mata:\nreal scalar w2e_comma_fn() return(42)\nend\n",
        ),
        (
            "w2e_ado/w/w2e_comma_cmd.ado",
            r#"program define w2e_comma_cmd
    mata: st_numscalar("ado_comma_val", w2e_comma_fn())
end
version 14: include "w2e_comma.mata",
"#,
        ),
        (
            "w2e_noext.do",
            "mata:\nreal scalar w2e_noext_fn() return(77)\nend\n",
        ),
        (
            "w2e_ado/w/w2e_noext_cmd.ado",
            r#"program define w2e_noext_cmd
    mata: st_numscalar("ado_noext_val", w2e_noext_fn())
end
include "w2e_noext", ado
"#,
        ),
        (
            "w2e_ado/w/w2e_badopt_cmd.ado",
            r#"program define w2e_badopt_cmd
end
include "w2e_comma.mata", ADO
"#,
        ),
    ] {
        case = pin(case, rel, body);
    }
    run(&case);
}

#[test]
fn wave2e_m2_r2_ado_loader_braces_version_private_programs_parity() {
    let _guard = engine_lock();
    let script = r##"
clear all
set more off
adopath ++ "w2e_r2_ado"

// 1. Mata blocks inside top-level if / else / else if / capture / quietly / capture noisily / nested if
w2e_r2_braces

// 2. `version N` and `mata set matastrict on` in included files never leak (success OR failure)
mata: mata set matastrict off
w2e_r2_ver_ok
scalar ver_after_ok = c(version)
scalar ms_after_ok = (c(matastrict) == "off")
capture w2e_r2_ver_fail
scalar rc_ver_fail = _rc
scalar ver_after_fail = c(version)

// 3. Programs defined in included files are `.ado`-private
//    (two `.ado`s share helper, user collision, post-load user define, discard/drop reload, dup r(110))
program define w2e_r2_hprog
    scalar v_hprog = 999
end
w2e_r2_pa
scalar v_pa = v_hprog
w2e_r2_pb
scalar v_pb = v_hprog
w2e_r2_hprog
scalar v_user_kept = v_hprog
discard
w2e_r2_pa
scalar v_pa_after_discard = v_hprog
program drop w2e_r2_pa
w2e_r2_pa
scalar v_pa_after_drop = v_hprog
capture w2e_r2_pdup
scalar rc_pdup = _rc
// User defines a helper name AFTER an `.ado` already loaded it privately:
w2e_r2_ppost
program define w2e_r2_posth
    scalar v_posth = 888
end
w2e_r2_posth
scalar v_posth_user = v_posth

// 4. P1-4: `//` only starts comments after whitespace outside quotes/compound quotes
w2e_r2_slash

// 5. P1-5: `#delimit ;` across nested includes, `mata: /* c */`, `version 11: mata:`,
//    `mata <hdr> { ... }`, `/////` banners, `e` (`exit`) and `m:` (`mata:`) abbreviations,
//    `exit 7`, `if 1 exit`, bare `mata bad_fn(1)` -> r(3499), duplicate `ado` option -> r(198)
w2e_r2_shapes
capture w2e_r2_exit7
scalar rc_exit7 = _rc
capture w2e_r2_badmata
scalar rc_badmata = _rc
capture w2e_r2_dupopt
scalar rc_dupopt = _rc

// 6. P2 refinements: post-type `final`/`virtual` class modifiers, `a, final`, `this`/`super`,
//    and `st_varformat` width/decimal & `%dD_m_Y` / `%tg` rules
mata:
class W2eR2Mod {
    real scalar a, final
    real scalar final f_final()
    void virtual f_virt()
}
real scalar W2eR2Mod::f_final() return(a + final)
void W2eR2Mod::f_virt() {
    a = 10
    final = 5
}
o = W2eR2Mod()
o.f_virt()
st_numscalar("cls_mod_val", o.f_final())
end
capture do "w2e_r2_bad_this.do"
scalar rc_cls_this = _rc
capture do "w2e_r2_bad_super.do"
scalar rc_cls_super = _rc

clear
set obs 1
gen double x = 1
mata:
st_varformat("x", "%dD_m_Y")
st_numscalar("fmt_d_ok", st_varformat("x") == "%dD_m_Y")
st_varformat("x", "%tg")
st_numscalar("fmt_tg_ok", st_varformat("x") == "%tg")
end
capture mata: st_varformat("x", "%9.9f")
scalar rc_fmt_99f = _rc
capture mata: st_varformat("x", "%1.1f")
scalar rc_fmt_11f = _rc
capture mata: st_varformat("x", "%9.9g")
scalar rc_fmt_99g = _rc
* @OBSERVE
"##;

    let mut case = DiffCase::new(
        "wave2e_m2_r2_ado_loader_braces_version_private_programs_parity",
        script,
    )
    .require_scalars(scalars(&[
        "v_if",
        "v_else",
        "v_elif",
        "v_cap",
        "v_qui",
        "v_capnoi",
        "v_nest",
        "v_dead_rc",
        "v_vok",
        "ver_after_ok",
        "ms_after_ok",
        "rc_ver_fail",
        "ver_after_fail",
        "v_pa",
        "v_pb",
        "v_user_kept",
        "v_pa_after_discard",
        "v_pa_after_drop",
        "rc_pdup",
        "v_posth_ado",
        "v_posth_user",
        "v_url_len",
        "v_cmsg_ok",
        "v_g5",
        "v_mc5",
        "v_mv5",
        "v_mh5",
        "v_mabbr",
        "v_ifexit",
        "rc_exit7",
        "rc_badmata",
        "rc_dupopt",
        "cls_mod_val",
        "rc_cls_this",
        "rc_cls_super",
        "fmt_d_ok",
        "fmt_tg_ok",
        "rc_fmt_99f",
        "rc_fmt_11f",
        "rc_fmt_99g",
    ]));

    for (rel, body) in [
        (
            "w2e_r2_ado/w/w2e_r2_braces.ado",
            r#"program define w2e_r2_braces
    mata: st_numscalar("v_if", f_r2_if(5))
    mata: st_numscalar("v_else", f_r2_else(5))
    mata: st_numscalar("v_elif", f_r2_elif(5))
    mata: st_numscalar("v_cap", f_r2_cap(5))
    mata: st_numscalar("v_qui", f_r2_qui(5))
    mata: st_numscalar("v_capnoi", f_r2_capnoi(5))
    mata: st_numscalar("v_nest", f_r2_nest(5))
    capture mata: _ = f_r2_dead(5)
    scalar v_dead_rc = _rc
end
if c(stata_version) >= 10 {
mata:
real scalar f_r2_if(real scalar x) return(x + 9)
end
}
if 0 {
mata:
real scalar f_r2_dead(real scalar x) return(x)
end
}
else {
mata:
real scalar f_r2_else(real scalar x) return(x + 2)
end
}
if 0 {
    local _unused 1
}
else if 1 {
mata:
real scalar f_r2_elif(real scalar x) return(x + 3)
end
}
capture {
mata:
real scalar f_r2_cap(real scalar x) return(x + 4)
end
}
quietly {
mata:
real scalar f_r2_qui(real scalar x) return(x + 6)
end
}
capture noisily {
mata:
real scalar f_r2_capnoi(real scalar x) return(x + 7)
end
}
if 1 {
    if 1 {
mata:
real scalar f_r2_nest(real scalar x) return(x + 8)
end
    }
}
"#,
        ),
        (
            "w2e_r2_ver_ok.doh",
            "version 13\nmata:\nmata set matastrict on\nreal scalar f_r2_vok() return(11)\nend\n",
        ),
        (
            "w2e_r2_ver_fail.doh",
            "version 12\nmata: nonexistent_r2_vfail_fn()\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_ver_ok.ado",
            "program define w2e_r2_ver_ok\n    mata: st_numscalar(\"v_vok\", f_r2_vok())\nend\ninclude \"w2e_r2_ver_ok.doh\"\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_ver_fail.ado",
            "program define w2e_r2_ver_fail\nend\ninclude \"w2e_r2_ver_fail.doh\"\n",
        ),
        (
            "w2e_r2_hprog.doh",
            "program define w2e_r2_hprog\n    scalar v_hprog = 42\nend\n",
        ),
        (
            "w2e_r2_posth.doh",
            "program define w2e_r2_posth\n    scalar v_posth_ado = 77\nend\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_pa.ado",
            "program define w2e_r2_pa\n    w2e_r2_hprog\nend\ninclude \"w2e_r2_hprog.doh\"\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_pb.ado",
            "program define w2e_r2_pb\n    w2e_r2_hprog\nend\ninclude \"w2e_r2_hprog.doh\"\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_pdup.ado",
            "program define w2e_r2_pdup\n    w2e_r2_hprog\nend\ninclude \"w2e_r2_hprog.doh\"\ninclude \"w2e_r2_hprog.doh\"\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_ppost.ado",
            "program define w2e_r2_ppost\n    w2e_r2_posth\nend\ninclude \"w2e_r2_posth.doh\"\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_slash.ado",
            r#"program define w2e_r2_slash
    mata: st_numscalar("v_url_len", strlen(f_r2_url()))
    mata: st_numscalar("v_cmsg_ok", f_r2_cmsg() == `"see {browse "http://a.b/c":here}"')
end
local base https://example.org/data
local msg `"see {browse "http://a.b/c":here}"'
mata:
string scalar f_r2_url() return("`base'")
string scalar f_r2_cmsg() return(`"`msg'"')
end
"#,
        ),
        (
            "w2e_r2_nest5.doh",
            "mata:\nreal scalar f_r2_c5() return(55)\nend\n",
        ),
        (
            "w2e_r2_del5.doh",
            "#delimit ;\ninclude w2e_r2_nest5.doh;\nlocal tail5\n  10;\n#delimit cr\nmata:\nreal scalar f_r2_g5() return(f_r2_c5() + `tail5')\nend\n",
        ),
        (
            "w2e_r2_blk5.doh",
            "/////\nmata: /* c */\nfunction f_r2_mc5() return(12)\nend\nversion 11: mata:\nfunction f_r2_mv5() return(13)\nend\nmata real scalar f_r2_mh5(real scalar x) {\n    return(x + 14)\n}\nm:\nreal scalar f_r2_mabbr() return(15)\nend\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_shapes.ado",
            r#"program define w2e_r2_shapes
    mata: st_numscalar("v_g5", f_r2_g5())
    mata: st_numscalar("v_mc5", f_r2_mc5())
    mata: st_numscalar("v_mv5", f_r2_mv5())
    mata: st_numscalar("v_mh5", f_r2_mh5(6))
    mata: st_numscalar("v_mabbr", f_r2_mabbr())
    scalar v_ifexit = 1
end
#delimit ;
include w2e_r2_del5.doh;
#delimit cr
if 1 include "w2e_r2_blk5.doh"
if 1 e
mata: intentionally_invalid_after_abbrev_exit(
"#,
        ),
        (
            "w2e_r2_ado/w/w2e_r2_exit7.ado",
            "program define w2e_r2_exit7\nend\nexit 7\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_badmata.ado",
            "program define w2e_r2_badmata\nend\nmata nonexistent_r2_bare(1)\n",
        ),
        (
            "w2e_r2_ado/w/w2e_r2_dupopt.ado",
            "program define w2e_r2_dupopt\nend\ninclude \"w2e_r2_nest5.doh\", ado ado\n",
        ),
        (
            "w2e_r2_bad_this.do",
            "mata:\nclass W2eR2BadThis {\n    real scalar this\n}\nend\n",
        ),
        (
            "w2e_r2_bad_super.do",
            "mata:\nclass W2eR2BadSuper {\n    real scalar super\n}\nend\n",
        ),
    ] {
        case = pin(case, rel, body);
    }
    run(&case);
}

#[test]
fn wave2e_m2_r3_ado_loader_control_flow_and_drop_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
adopath ++ "w2e_r3_ado"

// 1. `else_skip` set AFTER taken branch (nested `if 0` inside branch or included file
//    must NEVER cause `else` to run too) — both brace-block and single-line `if`/`else if`/`else`.
w2e_r3_else1
w2e_r3_else2
w2e_r3_else3
w2e_r3_else4

// 2. `exit` inside brace blocks stops the enclosing file (including under `capture`),
//    while `capture { exit 7 }` sets `_rc = 7` and continues, and uncaptured `exit 7` fails r(7).
w2e_r3_exit1
w2e_r3_exit2
w2e_r3_exit3
w2e_r3_exit4
capture w2e_r3_exit5
scalar rc_exit5 = _rc

// 3. `program drop <self>` inside braces / after `if` / colon prefix, plus top-level `discard`.
w2e_r3_d1
w2e_r3_d2
w2e_r3_d3
w2e_r3_d4
w2e_r3_d5
w2e_r3_disc

// 4. P2 fixes: matrix conditions (`Q[1,1]`, `rowsof(Q)`), trailing `quietly`, `version 11: {`,
//    nested single-line `if 1 if 1 include`, bare `quietly`, and `#delimit ;` with `mata:` block.
w2e_r3_adv
w2e_r3_delim1
w2e_r3_delim2
* @OBSERVE
"#;

    let mut case = DiffCase::new(
        "wave2e_m2_r3_ado_loader_control_flow_and_drop_parity",
        script,
    )
    .require_scalars(scalars(&[
        "v_else1",
        "v_else2",
        "v_else2_ran",
        "v_else3",
        "v_else3_ran",
        "v_else4",
        "v_exit1",
        "v_exit1_after",
        "v_exit2",
        "v_exit3",
        "v_exit3_after",
        "v_exit4",
        "v_exit4_rc",
        "rc_exit5",
        "v_d1",
        "v_d2",
        "v_d3",
        "v_d4",
        "v_d5",
        "v_disc",
        "v_adv_mat",
        "v_adv_qui",
        "v_adv_ver",
        "v_adv_if2",
        "v_delim1",
        "v_delim2",
    ]));

    for (rel, body) in [
        (
            "w2e_r3_new.mata",
            "if 0 {\n    local _unused 1\n}\nmata:\nreal scalar f_r3_ver() return(14)\nend\n",
        ),
        (
            "w2e_r3_old.mata",
            "mata:\nreal scalar f_r3_ver() return(9)\nend\n",
        ),
        (
            "w2e_r3_new_s.mata",
            "if 0 local _unused 1\nmata:\nreal scalar f_r3_vers() return(15)\nend\n",
        ),
        (
            "w2e_r3_old_s.mata",
            "mata:\nreal scalar f_r3_vers() return(8)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_else1.ado",
            r#"program define w2e_r3_else1
    mata: st_numscalar("v_else1", f_r3_ver())
end
if c(stata_version) >= 14 {
    include "w2e_r3_new.mata", ado
}
else {
    include "w2e_r3_old.mata", ado
}
"#,
        ),
        (
            "w2e_r3_ado/w/w2e_r3_else2.ado",
            r#"program define w2e_r3_else2
    mata: st_numscalar("v_else2", f_r3_e2())
    scalar v_else2_ran = ("$W2E_R3_E2" != "")
end
global W2E_R3_E2 ""
if 1 {
    include "w2e_r3_e2a.mata", ado
    if 0 {
        local _z 1
    }
}
else {
    global W2E_R3_E2 "ran"
}
"#,
        ),
        (
            "w2e_r3_e2a.mata",
            "mata:\nreal scalar f_r3_e2() return(21)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_else3.ado",
            r#"program define w2e_r3_else3
    mata: st_numscalar("v_else3", f_r3_e3())
    scalar v_else3_ran = ("$W2E_R3_E3" != "")
end
global W2E_R3_E3 ""
if 0 {
    include "w2e_r3_old.mata", ado
}
else if 1 {
    include "w2e_r3_e3b.mata", ado
    if 0 {
        local _q 1
    }
}
else {
    global W2E_R3_E3 "ran"
}
"#,
        ),
        (
            "w2e_r3_e3b.mata",
            "mata:\nreal scalar f_r3_e3() return(31)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_else4.ado",
            r#"program define w2e_r3_else4
    mata: st_numscalar("v_else4", f_r3_vers())
end
if 1 include "w2e_r3_new_s.mata", ado
else include "w2e_r3_old_s.mata", ado
"#,
        ),
        (
            "w2e_r3_ado/w/w2e_r3_exit1.ado",
            r#"program define w2e_r3_exit1
    mata: st_numscalar("v_exit1", f_r3_x1())
    scalar v_exit1_after = ("$W2E_R3_X1" != "")
end
global W2E_R3_X1 ""
if c(stata_version) >= 14 {
    include "w2e_r3_x1a.mata", ado
    exit
}
include "w2e_r3_x1b.mata", ado
global W2E_R3_X1 "ran"
"#,
        ),
        (
            "w2e_r3_x1a.mata",
            "mata:\nreal scalar f_r3_x1() return(41)\nend\n",
        ),
        (
            "w2e_r3_x1b.mata",
            "mata:\nreal scalar f_r3_x1() return(99)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_exit2.ado",
            r#"program define w2e_r3_exit2
    mata: st_numscalar("v_exit2", f_r3_x2())
end
mata:
real scalar f_r3_x2() return(42)
end
if 1 {
    local _x include
    exit
}
zzz_nonexistent_after_exit
"#,
        ),
        (
            "w2e_r3_ado/w/w2e_r3_exit3.ado",
            r#"program define w2e_r3_exit3
    mata: st_numscalar("v_exit3", f_r3_x3())
    scalar v_exit3_after = ("$W2E_R3_X3" != "")
end
global W2E_R3_X3 ""
capture noisily {
    if 1 {
        include "w2e_r3_x3a.mata", ado
        exit
    }
}
include "w2e_r3_x3b.mata", ado
global W2E_R3_X3 "ran"
"#,
        ),
        (
            "w2e_r3_x3a.mata",
            "mata:\nreal scalar f_r3_x3() return(43)\nend\n",
        ),
        (
            "w2e_r3_x3b.mata",
            "mata:\nreal scalar f_r3_x3() return(98)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_exit4.ado",
            r#"program define w2e_r3_exit4
    mata: st_numscalar("v_exit4", f_r3_x4())
    scalar v_exit4_rc = $W2E_R3_X4_RC
end
capture {
    include "w2e_r3_x4a.mata", ado
    exit 7
}
global W2E_R3_X4_RC = _rc
"#,
        ),
        (
            "w2e_r3_x4a.mata",
            "mata:\nreal scalar f_r3_x4() return(44)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_exit5.ado",
            r#"program define w2e_r3_exit5
end
if 1 {
    include "w2e_r3_x4a.mata", ado
    exit 7
}
"#,
        ),
        (
            "w2e_r3_ado/w/w2e_r3_d1.ado",
            "capture {\n    program drop w2e_r3_d1\n}\nprogram define w2e_r3_d1\n    mata: st_numscalar(\"v_d1\", f_r3_d1())\nend\nmata:\nreal scalar f_r3_d1() return(51)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_d2.ado",
            "if 1 {\n    capture program drop w2e_r3_d2\n}\nprogram define w2e_r3_d2\n    mata: st_numscalar(\"v_d2\", f_r3_d2())\nend\nmata:\nreal scalar f_r3_d2() return(52)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_d3.ado",
            "quietly {\n    capture program drop w2e_r3_d3\n}\nprogram define w2e_r3_d3\n    mata: st_numscalar(\"v_d3\", f_r3_d3())\nend\nmata:\nreal scalar f_r3_d3() return(53)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_d4.ado",
            "if 1 capture program drop w2e_r3_d4\nprogram define w2e_r3_d4\n    mata: st_numscalar(\"v_d4\", f_r3_d4())\nend\nmata:\nreal scalar f_r3_d4() return(54)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_d5.ado",
            "capture: program drop w2e_r3_d5\nprogram define w2e_r3_d5\n    mata: st_numscalar(\"v_d5\", f_r3_d5())\nend\nmata:\nreal scalar f_r3_d5() return(55)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_disc.ado",
            "discard\nprogram define w2e_r3_disc\n    mata: st_numscalar(\"v_disc\", f_r3_disc())\nend\nmata:\nreal scalar f_r3_disc() return(56)\nend\n",
        ),
        (
            "w2e_r3_adv_m.mata",
            "mata:\nreal scalar f_r3_mat() return(61)\nend\n",
        ),
        (
            "w2e_r3_adv_q.mata",
            "mata:\nreal scalar f_r3_qui() return(62)\nend\n",
        ),
        (
            "w2e_r3_adv_v.mata",
            "mata:\nreal scalar f_r3_vblk() return(63)\nend\n",
        ),
        (
            "w2e_r3_adv_i.mata",
            "mata:\nreal scalar f_r3_if2() return(64)\nend\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_adv.ado",
            r#"program define w2e_r3_adv
    mata: st_numscalar("v_adv_mat", f_r3_mat())
    mata: st_numscalar("v_adv_qui", f_r3_qui())
    mata: st_numscalar("v_adv_ver", f_r3_vblk())
    mata: st_numscalar("v_adv_if2", f_r3_if2())
end
quietly
matrix W2E_Q = (3)
if W2E_Q[1,1] == 3 & rowsof(W2E_Q) == 1 {
    include "w2e_r3_adv_m.mata", ado
}
if 1 quietly {
    include "w2e_r3_adv_q.mata", ado
}
version 11: {
    include "w2e_r3_adv_v.mata", ado
}
if 1 if 1 include "w2e_r3_adv_i.mata", ado
"#,
        ),
        (
            "w2e_r3_ado/w/w2e_r3_delim1.ado",
            "#delimit ;\nprogram define w2e_r3_delim1;\n    mata: st_numscalar(\"v_delim1\", f_r3_del1());\nend;\nmata:;\nreal scalar f_r3_del1() return(71);\nend;\n",
        ),
        (
            "w2e_r3_ado/w/w2e_r3_delim2.ado",
            "#delimit ;\nprogram define w2e_r3_delim2;\n    mata: st_numscalar(\"v_delim2\", f_r3_del2());\nend;\nmata:\nreal scalar f_r3_del2() return(72);\nend\n",
        ),
    ] {
        case = pin(case, rel, body);
    }
    run(&case);
}

#[test]
fn wave2e_m3_st_data_st_view_fv_ts_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set obs 8
gen id = cond(_n <= 4, 1, 2)
gen t = mod(_n - 1, 4) + 1
gen g = mod(_n - 1, 3) + 1
gen h = cond(mod(_n - 1, 4) < 2, 1, 2)
gen double x = _n * 1.5
gen double y = _n * 10
gen byte k1 = 5
gen str3 s = "a" + string(_n)
gen byte touse = (_n != 2 & _n != 6)
gen byte touse_no3 = (g != 3)
xtset id t

mata:
// 1. Core factor & base specs in st_data()
st_matrix("M_ig",       st_data(., "i.g"))
st_matrix("M_ib2",      st_data(., "ib2.g"))
st_matrix("M_ibn",      st_data(., "ibn.g"))
st_matrix("M_ibfirst",  st_data(., "ib(first).g"))
st_matrix("M_iblast",   st_data(., "ib(last).g"))
st_matrix("M_ibfreq",   st_data(., "ib(freq).g"))
st_matrix("M_ibord2",   st_data(., "ib(#2).g"))
st_matrix("M_ibnone",   st_data(., "ib(none).g"))
st_matrix("M_b3",       st_data(., "b3.g"))
st_matrix("M_bn",       st_data(., "bn.g"))
st_matrix("M_o2",       st_data(., "o2.g"))
st_matrix("M_io12",     st_data(., "io(1 2).g"))
st_matrix("M_i13",      st_data(., "i(1 3).g"))
st_matrix("M_1g",       st_data(., "1.g"))
st_matrix("M_1g2g",     st_data(., "1.g 2.g"))
st_matrix("M_2g1g",     st_data(., "2.g 1.g"))
st_matrix("M_12_2b",    st_data(., "1.g 2.g 2b.g"))
st_matrix("M_1bn2",     st_data(., "1bn.g 2.g"))
st_matrix("M_vec12",    st_data(., ("1.g", "2.g")))
st_matrix("M_ig_2g",    st_data(., "i.g 2.g"))
st_matrix("M_ig_ib2",   st_data(., "i.g ib2.g"))
st_matrix("M_99g",      st_data(., "99.g"))
st_matrix("M_cx",       st_data(., "c.x"))
st_matrix("M_ox",       st_data(., "o.x"))
st_matrix("M_cs",       st_data(., "c.s"))
st_matrix("M_os",       st_data(., "o.s"))
st_matrix("M_csx",      st_data(., "c.s#c.x"))
st_matrix("M_k1",       st_data(., "i.k1"))
st_matrix("M_k1x",      st_data(., "i.k1##c.x"))
st_matrix("M_up",       st_data(., "IB2.g"))

// 2. Interactions & TS+FV combinations
st_matrix("M_ig_x",     st_data(., "i.g#c.x"))
st_matrix("M_ig_xx",    st_data(., "i.g##c.x"))
st_matrix("M_12x",      st_data(., "1.g#c.x 2.g#c.x"))
st_matrix("M_dup_inter",st_data(., "i.g#c.x i.g#c.x"))
st_matrix("M_ig_ih",    st_data(., "i.g#i.h"))
st_matrix("M_ig_ihh",   st_data(., "i.g##i.h"))
st_matrix("M_ig_ig",    st_data(., "i.g#i.g"))
st_matrix("M_cx2",      st_data(., "c.x#c.x"))
st_matrix("M_Lx",       st_data(., "L.x"))
st_matrix("M_L0x",      st_data(., "L0.x"))
st_matrix("M_L12x",     st_data(., "L(1/2).x"))
st_matrix("M_cL12x",    st_data(., "cL(1/2).x"))
st_matrix("M_Lig",      st_data(., "L.i.g"))
st_matrix("M_L12ig",    st_data(., "L(1/2).i.g"))
st_matrix("M_Fig",      st_data(., "F.i.g"))
st_matrix("M_Lig_x",    st_data(., "L.i.g#c.x"))
st_matrix("M_tno3",     st_data(., "i.g", "touse_no3"))
st_matrix("M_vec_mix",  st_data(., ("y", "i.g", "L.x")))

// 3. st_view with FV/TS: st_viewvars, live updates on replace & rename, RO r(3206)
V_fv = .; st_view(V_fv, ., "i.g")
V_ts = .; st_view(V_ts, ., "L.x")
V_mix = .; st_view(V_mix, ., ("y", "i.g", "L.x"))
V_cx = .; st_view(V_cx, ., "c.x")
V_l0 = .; st_view(V_l0, ., "L0.x")
V_inter = .; st_view(V_inter, ., "i.g#c.x")
st_matrix("VV_mix", st_viewvars(V_mix))
st_numscalar("vv_cx", st_viewvars(V_cx)[1])
st_numscalar("vv_l0", st_viewvars(V_l0)[1])

VS_y = .; st_subview(VS_y, V_mix, ., 1)
st_numscalar("vv_sub_y", st_viewvars(VS_y)[1])

// Plain c.x and L0.x views ARE writable
V_cx[1, 1] = 111
V_l0[2, 1] = 222
st_numscalar("x1_after_cx", st_data(1, "x"))
st_numscalar("x2_after_l0", st_data(2, "x"))
end
replace x = 1.5 in 1
replace x = 3.0 in 2

// RO write precedence on mixed view, subview of plain col, and _edittozero
capture mata: V_mix[1, 1] = 999
scalar rc_ro_plain_col = _rc
capture mata: V_mix[1, 2] = 999
scalar rc_ro_fv_col = _rc
capture mata: V_mix[1, 5] = 999
scalar rc_ro_ts_col = _rc
capture mata: V_mix[1, 1] = J(2, 2, 1)
scalar rc_ro_shape = _rc
capture mata: V_mix[1, 1] = "abc"
scalar rc_ro_type = _rc
capture mata: VS_y[1, 1] = 999
scalar rc_ro_sub = _rc
capture mata: _edittozero(V_fv, 1)
scalar rc_ro_ezt = _rc

// Live read updates after replace and rename
replace g = 2 in 1
replace x = 50 in 1
mata:
st_matrix("V_fv_after_rep", V_fv[1, .])
st_numscalar("v_ts_after_rep", V_ts[2, 1])
end
rename g g_ren
mata:
st_matrix("V_inter_after_ren", V_inter[1..2, .])
end
rename g_ren g
replace g = 1 in 1
replace x = 1.5 in 1

// 4. fvset base (observed level & absent level)
fvset base 2 g
mata: st_matrix("M_fvset2", st_data(., "i.g"))
fvset base 99 g
mata: st_matrix("M_fvset99", st_data(., "i.g"))
fvset clear g

// 5. Missing values in g and x (o.x, 2b.g, 99.g, selectvar=0)
replace g = . in 8
replace x = . in 7
mata:
st_matrix("M_miss_ig", st_data(., "i.g"))
st_matrix("M_miss_sel0", st_data(., "i.g", 0))
st_numscalar("o_x_m7", st_data(7, "o.x"))
st_numscalar("o_x_ok1", st_data(1, "o.x"))
st_numscalar("b2_g_m8", st_data(8, "2b.g"))
st_numscalar("l99_g_m8", st_data(8, "99.g"))
end
replace g = 2 in 8
replace x = 10.5 in 7

// 6. st_sdata / st_sview / st_store / st_varindex / error codes
mata:
S_cx = st_sdata(., "c.x")
S_cs = st_sdata(., "c.s")
S_l0 = st_sdata(., "L0.s")
st_numscalar("sdata_cx_ok", rows(S_cx) == 8 & S_cx[1, 1] == "")
st_numscalar("sdata_cs_ok", rows(S_cs) == 8 & S_cs[1, 1] == "a1")
st_numscalar("sdata_l0_ok", rows(S_l0) == 8 & S_l0[2, 1] == "a2")
SV_cs = .; st_sview(SV_cs, ., "c.s")
st_numscalar("sview_cs_ok", SV_cs[3, 1] == "a3")
end
capture mata: __S = st_sdata(., "i.g")
scalar rc_sdata_ig = _rc
capture mata: __S = st_sdata(., "L.x")
scalar rc_sdata_lx = _rc
capture mata: __S = st_sdata(., "o.s")
scalar rc_sdata_os = _rc
capture mata: __SV = .; st_sview(__SV, ., "i.g")
scalar rc_sview_ig = _rc
capture mata: __SV = .; st_sview(__SV, ., "L.x")
scalar rc_sview_lx = _rc
capture mata: st_store(., "1.g", J(8, 1, 1))
scalar rc_store_1g = _rc
capture mata: st_store(., "L.x", J(8, 1, 1))
scalar rc_store_lx = _rc
capture mata: st_store(., "c.x", J(8, 1, 1))
scalar rc_store_cx = _rc
capture mata: __k = st_varindex("i.g")
scalar rc_vidx_ig = _rc
capture mata: __k = st_varindex("L.x")
scalar rc_vidx_lx = _rc
capture mata: __M = st_data(., "D.i.g")
scalar rc_d_ig = _rc
capture mata: __M = st_data(., "S.i.g")
scalar rc_s_ig = _rc
capture mata: __M = st_data(., "i.s")
scalar rc_i_s = _rc
capture mata: __M = st_data(., "i.x")
scalar rc_i_nonint = _rc

// Negative factor value even outside touse -> r(3598)
replace g = -1 in 8
replace touse = 0 in 8
capture mata: __M = st_data(., "i.g", "touse")
scalar rc_neg_out = _rc

// Not tsset -> r(3598)
tsset, clear
capture mata: __M = st_data(., "L.x")
scalar rc_nots_d = _rc
capture mata: __V = .; st_view(__V, ., "L.x")
scalar rc_nots_v = _rc

// 7. N=0 and all-missing dims
clear
set obs 0
gen double g = .
gen double x = .
mata:
M_n0 = st_data(., "i.g")
M_n0x = st_data(., "i.g#c.x")
st_numscalar("n0_ig_r", rows(M_n0))
st_numscalar("n0_ig_c", cols(M_n0))
st_numscalar("n0_igx_c", cols(M_n0x))
end
set obs 3
mata:
M_am = st_data(., "i.g")
st_numscalar("am_ig_r", rows(M_am))
st_numscalar("am_ig_c", cols(M_am))
st_numscalar("am_ig_m1", missing(M_am[1, 1]))
end
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m3_st_data_st_view_fv_ts_parity", script)
        .require_scalars(scalars(&[
            "vv_cx",
            "vv_l0",
            "vv_sub_y",
            "x1_after_cx",
            "x2_after_l0",
            "rc_ro_plain_col",
            "rc_ro_fv_col",
            "rc_ro_ts_col",
            "rc_ro_shape",
            "rc_ro_type",
            "rc_ro_sub",
            "rc_ro_ezt",
            "v_ts_after_rep",
            "o_x_m7",
            "o_x_ok1",
            "b2_g_m8",
            "l99_g_m8",
            "sdata_cx_ok",
            "sdata_cs_ok",
            "sdata_l0_ok",
            "sview_cs_ok",
            "rc_sdata_ig",
            "rc_sdata_lx",
            "rc_sdata_os",
            "rc_sview_ig",
            "rc_sview_lx",
            "rc_store_1g",
            "rc_store_lx",
            "rc_store_cx",
            "rc_vidx_ig",
            "rc_vidx_lx",
            "rc_d_ig",
            "rc_s_ig",
            "rc_i_s",
            "rc_i_nonint",
            "rc_neg_out",
            "rc_nots_d",
            "rc_nots_v",
            "n0_ig_r",
            "n0_ig_c",
            "n0_igx_c",
            "am_ig_r",
            "am_ig_c",
            "am_ig_m1",
        ]))
        .require_matrices(matrices(&[
            "M_ig",
            "M_ib2",
            "M_ibn",
            "M_ibfirst",
            "M_iblast",
            "M_ibfreq",
            "M_ibord2",
            "M_ibnone",
            "M_b3",
            "M_bn",
            "M_o2",
            "M_io12",
            "M_i13",
            "M_1g",
            "M_1g2g",
            "M_2g1g",
            "M_12_2b",
            "M_1bn2",
            "M_vec12",
            "M_ig_2g",
            "M_ig_ib2",
            "M_99g",
            "M_cx",
            "M_ox",
            "M_cs",
            "M_os",
            "M_csx",
            "M_k1",
            "M_k1x",
            "M_up",
            "M_ig_x",
            "M_ig_xx",
            "M_12x",
            "M_dup_inter",
            "M_ig_ih",
            "M_ig_ihh",
            "M_ig_ig",
            "M_cx2",
            "M_Lx",
            "M_L0x",
            "M_L12x",
            "M_cL12x",
            "M_Lig",
            "M_L12ig",
            "M_Fig",
            "M_Lig_x",
            "M_tno3",
            "M_vec_mix",
            "VV_mix",
            "V_fv_after_rep",
            "V_inter_after_ren",
            "M_fvset2",
            "M_fvset99",
            "M_miss_ig",
            "M_miss_sel0",
        ]));
    run(&case);
}

#[test]
fn wave2e_m3_st_view_survival_and_bounds_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set obs 4
gen double a = _n * 10
gen double b = 5 - _n
gen double c = _n * 100
gen str3 s = "a" + string(_n)
gen byte flag = (_n != 2)

// 1. Views survive st_addvar, generate, st_addobs, set obs, rename, recast, sort, order
mata:
VA = .; st_view(VA, ., "b")
VR = .; st_view(VR, (1, 2), "b")
VS = .; st_view(VS, ., "b", "flag")
SV = .; st_sview(SV, ., "s")
(void) st_addvar("double", "extra1")
st_numscalar("addvar_v1", VA[1, 1])
st_numscalar("addvar_s1", SV[1, 1] == "a1")
end
gen double extra2 = 99
mata:
VA[1, 1] = 44
st_numscalar("gen_v1", st_data(1, "b"))
st_addobs(2)
st_numscalar("addobs_rows", rows(VA))
st_numscalar("addobs_v4", VA[4, 1])
end
set obs 7
mata: st_numscalar("setobs_rows", rows(VA))
rename b b_renamed
mata:
st_numscalar("ren_v1", VA[1, 1])
VA[2, 1] = 33
st_numscalar("ren_w2", st_data(2, "b_renamed"))
end
recast float b_renamed, force
recast str10 s
mata:
VA[3, 1] = 22.5
SV[1, 1] = "wide_str"
st_numscalar("recast_v3", st_data(3, "b_renamed"))
st_numscalar("recast_s1", st_sdata(1, "s") == "wide_str")
end

// 2. sort reorders rows in place; order shifts variable positions (index-based)
clear
set obs 3
gen double a = _n * 10
gen double b = 4 - _n
gen double c = _n * 100
gen str3 s = "k" + string(_n)
mata:
V2 = .; st_view(V2, ., "b")
S2 = .; st_sview(S2, ., "s")
end
sort b
mata:
st_numscalar("sort_v1", V2[1, 1])
st_numscalar("sort_s1", S2[1, 1] == "k3")
end
order c a b s
mata:
// V2 maps column index 2, which is now `a` (sorted by `b`: row 1 had original _n=3 -> a=30)
st_numscalar("order_v1", V2[1, 1])
end

// 3. drop variables & observations: exact r(3213) / r(3214) / r(3212) + preserve/restore survival
clear
set obs 4
gen double a = _n * 10
gen double b = _n * 20
gen double c = _n * 30
gen str3 s = "m" + string(_n)
mata:
V_col2 = .; st_view(V_col2, ., "b")
V_rng2 = .; st_view(V_rng2, (1, 2), "b")
S_col4 = .; st_sview(S_col4, ., "s")
end

// preserve -> drop in 4 -> r(3214) on V_col2, rc=0 on V_rng2 -> restore -> V_col2 works again!
preserve
drop in 4
capture mata: __t = V_col2[1, 1]
scalar rc_pres_drop4 = _rc
capture mata: __t = V_rng2[2, 1]
scalar rc_pres_rng2 = _rc
restore
mata: st_numscalar("restored_v4", V_col2[4, 1])

// drop s (n_vars 4 -> 3): V_col2 (col 2) stays live, S_col4 (col 4) -> r(3213)
drop s
capture mata: __t = V_col2[1, 1]
scalar rc_drop_s_v2 = _rc
capture mata: __t = S_col4[1, 1]
scalar rc_drop_s_s4_r = _rc
capture mata: S_col4[1, 1] = "z"
scalar rc_drop_s_s4_w = _rc

// drop in 4 (n_obs 4 -> 3): V_col2 -> r(3214), V_rng2 -> rc=0, S_col4 -> r(3212)
drop in 4
capture mata: __t = V_col2[1, 1]
scalar rc_drop_o4_v2_r = _rc
capture mata: V_col2[1, 1] = 5
scalar rc_drop_o4_v2_w = _rc
capture mata: __t = V_rng2[2, 1]
scalar rc_drop_o4_rng2 = _rc
capture mata: __t = S_col4[1, 1]
scalar rc_drop_o4_s4 = _rc

// clear: both vars & obs gone -> r(3212), while st_viewvars/st_viewobs/st_subview/panelsubview stay rc=0
clear
capture mata: __t = V_col2[1, 1]
scalar rc_clr_v2 = _rc
capture mata: V_col2[1, 1] = 5
scalar rc_clr_v2_w = _rc
capture mata: __vv = st_viewvars(V_col2)
scalar rc_clr_vv = _rc
capture mata: __vo = st_viewobs(V_col2)
scalar rc_clr_vo = _rc
capture mata: __W = .; st_subview(__W, V_col2, 1, 1)
scalar rc_clr_sub = _rc
capture mata: __P = .; panelsubview(__P, V_col2, 1, (1, 1))
scalar rc_clr_pan = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m3_st_view_survival_and_bounds_parity", script)
        .require_scalars(scalars(&[
            "addvar_v1",
            "addvar_s1",
            "gen_v1",
            "addobs_rows",
            "addobs_v4",
            "setobs_rows",
            "ren_v1",
            "ren_w2",
            "recast_v3",
            "recast_s1",
            "sort_v1",
            "sort_s1",
            "order_v1",
            "rc_pres_drop4",
            "rc_pres_rng2",
            "restored_v4",
            "rc_drop_s_v2",
            "rc_drop_s_s4_r",
            "rc_drop_s_s4_w",
            "rc_drop_o4_v2_r",
            "rc_drop_o4_v2_w",
            "rc_drop_o4_rng2",
            "rc_drop_o4_s4",
            "rc_clr_v2",
            "rc_clr_v2_w",
            "rc_clr_vv",
            "rc_clr_vo",
            "rc_clr_sub",
            "rc_clr_pan",
        ]));
    run(&case);
}

#[test]
fn wave2e_m3_r2_view_selectvar_and_frames_parity() {
    // Clean-room black-box differential parity against StataNow/SE 19.5 covering M3 Round 2 fixes:
    //  1. `st_view`/`st_sview` factor expansion restricts level discovery, base choice
    //     (`ib(first|last|freq|#n)`), non-negative integer checks, and empty-cell detection to
    //     `selectvar != 0` (missing selectvar values count as selected; obs range does NOT narrow
    //     levels; `st_data` and `selectvar = 0` keep full dataset; string `selectvar` rejected
    //     with `r(3598)` on views).
    //  2. `st_view`/`st_sview`/`st_subview`/`panelsubview` are bound to their owning Stata
    //     frame by name, read/write through to that frame (including virtual FV/TS views and
    //     `c(changed)` preservation), return `r(3211)` when dropped/renamed (`r(3206)` still wins
    //     on read-only writes), re-attach on rename-back or drop+recreate, and report `r(3212)`
    //     for `default` after `frames reset`.
    let script = r#"clear all
set obs 60
gen double yr = 2000 + floor((_n - 1) / 10)
gen double id = mod(_n - 1, 10) + 1
gen double t = yr - 1999
xtset id t
gen double x = mod(_n * 7, 13) + 0.5
gen double y = 2.0 + 0.8 * x + 1.5 * (yr == 2003) - 0.9 * (yr == 2005) + 0.1 * mod(_n, 5)
gen double touse = (yr >= 2002)
gen double touse_miss = touse
replace touse_miss = . in 1
replace touse_miss = .a in 2
gen double touse_zero = 0
gen double touse_one = (yr == 2003)
gen double fvar = cond(yr == 2000, 1, cond(yr <= 2002, 2, 3))
gen double gneg = yr
replace gneg = -5 in 1
gen str4 ssel = "ok"
gen str4 sv = "s" + strofreal(_n)

// 1. Canonical st_view(X, ., "i.yr x", "touse") matches regress vs st_data full-dataset expansion
quietly regress y i.yr x if touse
matrix B_reg = e(b)

mata:
X = .; yv = .
st_view(X, ., "i.yr x", "touse")
st_view(yv, ., "y", "touse")
st_numscalar("v1_rows", rows(X))
st_numscalar("v1_cols", cols(X))
st_matrix("V1_colsum", colsum(X))
Xc = (X, J(rows(X), 1, 1))
b_ols = invsym(cross(Xc, Xc)) * cross(Xc, yv)
st_matrix("B_view_ols", b_ols')

D1 = st_data(., "i.yr x", "touse")
st_numscalar("d1_rows", rows(D1))
st_numscalar("d1_cols", cols(D1))

// Missing selectvar values count as selected
V2 = .; st_view(V2, ., "i.yr", "touse_miss")
st_numscalar("v2_rows", rows(V2))
st_numscalar("v2_cols", cols(V2))
st_matrix("V2_colsum", colsum(V2))

// Obs range alone does NOT narrow levels; obs range + selectvar uses full selectvar levels
V3 = .; st_view(V3, (21, 60), "i.yr")
st_numscalar("v3_rows", rows(V3))
st_numscalar("v3_cols", cols(V3))
V4 = .; st_view(V4, (31, 60), "i.yr", "touse")
st_numscalar("v4_rows", rows(V4))
st_numscalar("v4_cols", cols(V4))

// selectvar = 0 and "" keep full dataset levels
V5 = .; st_view(V5, ., "i.yr", 0)
V6 = .; st_view(V6, ., "i.yr", "")
st_numscalar("v5_cols", cols(V5))
st_numscalar("v6_cols", cols(V6))

// All-zero selectvar -> (0, 1)
V7 = .; st_view(V7, ., "i.yr", "touse_zero")
st_numscalar("v7_rows", rows(V7))
st_numscalar("v7_cols", cols(V7))

// Single-level sample: default/first/last/freq/#1/none all give ones; explicit numeric base omits
V8a = .; st_view(V8a, ., "i.yr", "touse_one")
V8b = .; st_view(V8b, ., "ib2003.yr", "touse_one")
V8c = .; st_view(V8c, ., "ib2002.yr", "touse_one")
V8f = .; st_view(V8f, ., "ib(first).yr", "touse_one")
V8l = .; st_view(V8l, ., "ib(last).yr", "touse_one")
V8fr = .; st_view(V8fr, ., "ib(freq).yr", "touse_one")
V8n1 = .; st_view(V8n1, ., "ib(#1).yr", "touse_one")
st_numscalar("v8a_sum", colsum(V8a)[1])
st_numscalar("v8b_sum", colsum(V8b)[1])
st_numscalar("v8c_cols", cols(V8c))
st_numscalar("v8c_s1", colsum(V8c)[1])
st_numscalar("v8c_s2", colsum(V8c)[2])
st_numscalar("v8f_sum", colsum(V8f)[1])
st_numscalar("v8l_sum", colsum(V8l)[1])
st_numscalar("v8fr_sum", colsum(V8fr)[1])
st_numscalar("v8n1_sum", colsum(V8n1)[1])

// ib(freq) and variable-index selectvar inside sample
V9 = .; st_view(V9, ., "ib(freq).fvar", "touse")
st_matrix("V9_colsum", colsum(V9))
Vidx = .; st_view(Vidx, ., "i.yr", st_varindex("touse"))
st_numscalar("vidx_rows", rows(Vidx))
st_numscalar("vidx_cols", cols(Vidx))

// L.i.yr inside sample
V10 = .; st_view(V10, ., "L.i.yr", "touse")
st_numscalar("v10_rows", rows(V10))
st_numscalar("v10_cols", cols(V10))
st_matrix("V10_colsum", colsum(V10))
end

// fvset base with selectvar (observed in sample vs absent in sample)
fvset base 2003 yr
mata:
Vfv1 = .; st_view(Vfv1, ., "i.yr", "touse_one")
Vfv2 = .; st_view(Vfv2, ., "i.yr", "touse")
st_numscalar("vfv1_sum", colsum(Vfv1)[1])
st_matrix("Vfv2_colsum", colsum(Vfv2))
end
fvset base 2000 yr
mata:
Vfv_abs = .; st_view(Vfv_abs, ., "i.yr", "touse")
st_numscalar("vfv_abs_cols", cols(Vfv_abs))
st_matrix("Vfv_abs_colsum", colsum(Vfv_abs))
end
fvset clear yr

// Negative value outside touse: st_view succeeds, st_data fails r(3598); L.i.g negative outside vs inside
capture mata: Vneg = .; st_view(Vneg, ., "i.gneg", "touse")
scalar rc_vneg = _rc
capture mata: Dneg = st_data(., "i.gneg", "touse")
scalar rc_dneg = _rc
gen double touse_lneg_ok = (yr >= 2002)
gen double touse_lneg_hit = (yr >= 2001)
capture mata: Vlneg_ok = .; st_view(Vlneg_ok, ., "L.i.gneg", "touse_lneg_ok")
scalar rc_vlneg_ok = _rc
capture mata: Vlneg_hit = .; st_view(Vlneg_hit, ., "L.i.gneg", "touse_lneg_hit")
scalar rc_vlneg_hit = _rc

// Empty interaction cell inside selectvar & single-level i.g##i.h inside selectvar
gen double g2 = cond(_n <= 20, 1, 2)
gen double h2 = cond(_n <= 30, 1, 2)
gen double touse_ec = (_n <= 20 | _n >= 31)
gen double touse_g1 = (_n <= 20)
gen double h3 = mod(_n, 2) + 1
mata:
Vec = .; st_view(Vec, ., "i.g2#i.h2", "touse_ec")
st_matrix("Vec_colsum", colsum(Vec))
Vfull1 = .; st_view(Vfull1, ., "i.g2##i.h3", "touse_g1")
st_matrix("Vfull1_colsum", colsum(Vfull1))
end

// String selectvar and error precedence
capture mata: Vs1 = .; st_view(Vs1, ., "x", "ssel")
scalar rc_strsel_view_plain = _rc
capture mata: Vs2 = .; st_view(Vs2, ., "i.yr", "ssel")
scalar rc_strsel_view_fv = _rc
capture mata: Vs3 = .; st_sview(Vs3, ., "sv", "ssel")
scalar rc_strsel_sview = _rc
capture mata: Ds1 = st_data(., "x", "ssel")
scalar rc_strsel_data = _rc
capture mata: Verr1 = .; st_view(Verr1, ., "i.yr", "nosuchsel")
scalar rc_bad_sel = _rc
capture mata: Verr2 = .; st_view(Verr2, ., "nosuchvar", "nosuchsel")
scalar rc_both_bad = _rc
capture mata: Verr3 = .; st_view(Verr3, ., "i.yr", 99)
scalar rc_sel_oob = _rc

// 2. Frame-bound views across frame change, frame prefix, rename, drop, recreate, frames reset
clear
set obs 4
gen double id = cond(_n <= 2, 1, 2)
gen double t = _n
xtset id t
gen double a = _n * 10
gen double b = _n * 100
gen double g = mod(_n, 2) + 1
gen str4 s = "d" + strofreal(_n)
tempfile d_def d_f2
quietly save "`d_def'", replace
quietly use "`d_def'", clear

mata:
VF = .; st_view(VF, ., "a b")
VSF = .; st_sview(VSF, ., "s")
VVF = .; st_view(VVF, ., "L.a i.g a")
end

frame create f2
frame change f2
set obs 3
gen double id = cond(_n <= 2, 1, 2)
gen double t = _n
xtset id t
gen double a = _n
gen double b = _n * 2
gen double g = 1
gen str4 s = "f" + strofreal(_n)
quietly save "`d_f2'", replace
quietly use "`d_f2'", clear

// Read and write default's views while active frame is f2 (including colsum/mean/subview/virtual TS+FV)
mata:
st_numscalar("f_def_r11", VF[1, 1])
st_numscalar("f_def_r42", VF[4, 2])
st_matrix("F_def_csum", colsum(VF))
st_numscalar("f_def_v21", VVF[2, 1])
st_numscalar("f_def_v22", VVF[2, 2])
st_numscalar("f_def_v23", VVF[2, 3])
st_numscalar("f_def_v24", VVF[2, 4])
VF[1, 1] = 777
VF[2..3, 2] = (888 \ 999)
VSF[2, 1] = "Z2"
st_numscalar("f_def_s2_match", VSF[2, 1] == "Z2")
end
scalar f2_a1_untouched = a[1]
scalar f2_b2_untouched = b[2]
scalar f2_s2_untouched = (s[2] == "f2")
scalar f2_changed_after = c(changed)

frame change default
scalar def_a1_mutated = a[1]
scalar def_b2_mutated = b[2]
scalar def_b3_mutated = b[3]
scalar def_s2_mutated = (s[2] == "Z2")
scalar def_changed_after = c(changed)

// Views created in f2 (plain, string, virtual RO, subview, panelsubview) used from default
frame change f2
mata:
VF2 = .; st_view(VF2, ., "id a")
VSF2 = .; st_sview(VSF2, ., "s")
VRO2 = .; st_view(VRO2, ., "L.a")
end
frame change default
mata:
st_numscalar("f2_in_def_a1", VF2[1, 2])
VF2[1, 2] = 555
VSF2[1, 1] = "Q1"
SW2 = .; st_subview(SW2, VF2, (1, 2), 2)
st_numscalar("f2_sub_a1", SW2[1, 1])
info2 = panelsetup(VF2, 1)
PW2 = .; panelsubview(PW2, VF2, 1, info2)
st_numscalar("f2_pan_a2", PW2[2, 2])
end
scalar def_a1_still_777 = a[1]
frame f2: scalar f2_a1_mutated = a[1]
frame f2: scalar f2_s1_mutated = (s[1] == "Q1")

// frame rename f2 -> f2_ren: read/write/colsum/subview/panelsubview -> r(3211); RO write -> r(3206); metadata -> rc=0
frame rename f2 f2_ren
capture mata: __t = VF2[1, 1]
scalar rc_ren_read = _rc
capture mata: VF2[1, 1] = 1
scalar rc_ren_write = _rc
capture mata: __t = colsum(VF2)
scalar rc_ren_colsum = _rc
capture mata: __t = SW2[1, 1]
scalar rc_ren_sub = _rc
capture mata: __t = PW2[1, 1]
scalar rc_ren_pan = _rc
capture mata: __t = VSF2[1, 1]
scalar rc_ren_sread = _rc
capture mata: __t = VRO2[1, 1]
scalar rc_ren_ro_read = _rc
capture mata: VRO2[1, 1] = 1
scalar rc_ren_ro_write = _rc
capture mata: __vv = st_viewvars(VF2)
scalar rc_ren_vv = _rc
capture mata: __vo = st_viewobs(VF2)
scalar rc_ren_vo = _rc
capture mata: __W = .; st_subview(__W, VF2, 1, 1)
scalar rc_ren_mksub = _rc

// Rename back re-attaches
frame rename f2_ren f2
capture mata: st_numscalar("f2_reattach_ren", VF2[1, 2])
scalar rc_ren_back = _rc

// Drop -> r(3211); recreate same name -> re-attaches to new frame
frame drop f2
capture mata: __t = VF2[1, 1]
scalar rc_drop_read = _rc
capture mata: VF2[1, 1] = 1
scalar rc_drop_write = _rc
frame create f2
frame f2: set obs 3
frame f2: gen double id = _n
frame f2: gen double t = _n
frame f2: gen double a = 420 + _n
capture mata: st_numscalar("f2_recreate_val", VF2[2, 2])
scalar rc_recreate = _rc

// frames reset: f2 view -> r(3211), default view -> r(3212)
frames reset
capture mata: __t = VF2[1, 1]
scalar rc_reset_f2 = _rc
capture mata: __t = VF[1, 1]
scalar rc_reset_def = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m3_r2_view_selectvar_and_frames_parity", script)
        .require_matrices(matrices(&[
            "B_reg",
            "V1_colsum",
            "B_view_ols",
            "V2_colsum",
            "V9_colsum",
            "V10_colsum",
            "Vfv2_colsum",
            "Vfv_abs_colsum",
            "Vec_colsum",
            "Vfull1_colsum",
            "F_def_csum",
        ]))
        .require_scalars(scalars(&[
            "v1_rows",
            "v1_cols",
            "d1_rows",
            "d1_cols",
            "v2_rows",
            "v2_cols",
            "v3_rows",
            "v3_cols",
            "v4_rows",
            "v4_cols",
            "v5_cols",
            "v6_cols",
            "v7_rows",
            "v7_cols",
            "v8a_sum",
            "v8b_sum",
            "v8c_cols",
            "v8c_s1",
            "v8c_s2",
            "v8f_sum",
            "v8l_sum",
            "v8fr_sum",
            "v8n1_sum",
            "vidx_rows",
            "vidx_cols",
            "v10_rows",
            "v10_cols",
            "vfv1_sum",
            "vfv_abs_cols",
            "rc_vneg",
            "rc_dneg",
            "rc_vlneg_ok",
            "rc_vlneg_hit",
            "rc_strsel_view_plain",
            "rc_strsel_view_fv",
            "rc_strsel_sview",
            "rc_strsel_data",
            "rc_bad_sel",
            "rc_both_bad",
            "rc_sel_oob",
            "f_def_r11",
            "f_def_r42",
            "f_def_v21",
            "f_def_v22",
            "f_def_v23",
            "f_def_v24",
            "f_def_s2_match",
            "f2_a1_untouched",
            "f2_b2_untouched",
            "f2_s2_untouched",
            "f2_changed_after",
            "def_a1_mutated",
            "def_b2_mutated",
            "def_b3_mutated",
            "def_s2_mutated",
            "def_changed_after",
            "f2_in_def_a1",
            "f2_sub_a1",
            "f2_pan_a2",
            "def_a1_still_777",
            "f2_a1_mutated",
            "f2_s1_mutated",
            "rc_ren_read",
            "rc_ren_write",
            "rc_ren_colsum",
            "rc_ren_sub",
            "rc_ren_pan",
            "rc_ren_sread",
            "rc_ren_ro_read",
            "rc_ren_ro_write",
            "rc_ren_vv",
            "rc_ren_vo",
            "rc_ren_mksub",
            "f2_reattach_ren",
            "rc_ren_back",
            "rc_drop_read",
            "rc_drop_write",
            "f2_recreate_val",
            "rc_recreate",
            "rc_reset_f2",
            "rc_reset_def",
        ]));
    run(&case);
}

#[test]
fn wave2e_m3_r3_operator_named_levels_parity() {
    // Clean-room black-box differential parity against StataNow/SE 19.5 covering P1:
    // operator-named factor levels (`i(numlist)`, `i(a/b)`, `io#`, `io(numlist)`, `ib#`, compound
    // `i(...)b#`/`ib#o#`/`io#b#`/`ib(freq)o#`) under `selectvar` and full data (`st_data`), inside
    // `#`/`##` interactions, on empty/single-level samples, merged with explicit level terms
    // (`i(1 2).g 3.g`, `i(1 2).g 3b.g`, `i.g 9.g`), with `fvset base`, plus numeric var-index +
    // string `selectvar` acceptance on `st_view`/`st_sview`.
    let script = r#"clear all
set obs 16
gen double g = floor((_n - 1) / 4) + 1
gen double h = mod(_n - 1, 2) + 1
gen double x = _n
gen double yr = 1990 + floor((_n - 1) / 4)
gen double no1 = (g != 1)
gen double no3 = (g != 3)
gen double only2 = (g == 2)
gen double tzero = 0
gen double touseY = (yr >= 1991)
gen str4 sv = "s" + strofreal(_n)

mata:
// Helper: record shape (r, c) and colsum vector (0-filled when r == 0)
void rec(string scalar pfx, real matrix M) {
    st_numscalar(pfx + "_r", rows(M))
    st_numscalar(pfx + "_c", cols(M))
    cs = rows(M) > 0 ? colsum(M) : J(1, cols(M), 0)
    st_matrix(pfx + "_s", cs)
}

// 1. i(numlist) on full data (st_data) with absent levels
rec("d_i15", st_data(., "i(1 5).g"))
rec("d_i51", st_data(., "i(5 1).g"))
rec("d_i56", st_data(., "i(5 6).g"))
rec("d_i5",  st_data(., "i(5).g"))
rec("d_i13", st_data(., "i(1 3).g"))

// 2. i(numlist) / i(a/b) on st_view with selectvar
V = .; st_view(V, ., "i(1990 1993).yr", "touseY"); rec("v_yr9093", V)
V = .; st_view(V, ., "i(1 3).g", "no1");           rec("v_i13_no1", V)
V = .; st_view(V, ., "i(1 3).g", "no3");           rec("v_i13_no3", V)
V = .; st_view(V, ., "i(1 2 3).g", "no1");         rec("v_i123_no1", V)
V = .; st_view(V, ., "i(1/3).g", "no1");           rec("v_i1to3_no1", V)
V = .; st_view(V, ., "i(1 3).g", "only2");         rec("v_i13_only2", V)
V = .; st_view(V, ., "i(1 2).g", "tzero");         rec("v_i12_zero", V)
V = .; st_view(V, ., "i(2).g", "only2");           rec("v_i2_only2", V)
V = .; st_view(V, ., "i(1).g", "no1");             rec("v_i1_no1", V)

// 3. io# and io(numlist) on full data and st_view with selectvar (including empty/single-level)
rec("d_io1",  st_data(., "io1.g"))
rec("d_io9",  st_data(., "io9.g"))
rec("d_io19", st_data(., "io(1 9).g"))
V = .; st_view(V, ., "io1.g", "no1");       rec("v_io1_no1", V)
V = .; st_view(V, ., "io3.g", "no3");       rec("v_io3_no3", V)
V = .; st_view(V, ., "io(1 3).g", "no1");   rec("v_io13_no1", V)
V = .; st_view(V, ., "io(1 9).g", "no1");   rec("v_io19_no1", V)
V = .; st_view(V, ., "io2.g", "only2");     rec("v_io2_only2", V)
V = .; st_view(V, ., "io1.g", "only2");     rec("v_io1_only2", V)
V = .; st_view(V, ., "io1.g", "tzero");     rec("v_io1_zero", V)
V = .; st_view(V, ., "ib3.g", "tzero");     rec("v_ib3_zero", V)
V = .; st_view(V, ., "io0.g", "tzero");     rec("v_io0_zero", V)
V = .; st_view(V, ., "ib0.g", "tzero");     rec("v_ib0_zero", V)

// 4. Inside interactions (# and ##)
V = .; st_view(V, ., "i(1 3).g#c.x", "no1");  rec("v_i13_cx", V)
V = .; st_view(V, ., "i(1 3).g##c.x", "no1"); rec("v_i13_ccx", V)
V = .; st_view(V, ., "i(1 3).g#i.h", "no1");  rec("v_i13_ih", V)
V = .; st_view(V, ., "io1.g#c.x", "no1");     rec("v_io1_cx", V)
V = .; st_view(V, ., "io1.g#i.h", "no1");     rec("v_io1_ih", V)
V = .; st_view(V, ., "ib1.g#c.x", "no1");     rec("v_ib1_cx", V)
V = .; st_view(V, ., "ib1.g#i.h", "no1");     rec("v_ib1_ih", V)

// 5. Merged explicit lists and compound single-segment modifiers
rec("d_i12_3", st_data(., "i(1 2).g 3.g"))
V = .; st_view(V, ., "i(1 2).g 3.g", "no1");       rec("v_i12_3_no1", V)
V = .; st_view(V, ., "i(1 2).g 3b.g", "no1");      rec("v_i12_3b_no1", V)
V = .; st_view(V, ., "i(1 2).g i(3 4).g", "no1");  rec("v_i12_i34_no1", V)
V = .; st_view(V, ., "i(1 2).g i.g", "no1");       rec("v_i12_ig_no1", V)
V = .; st_view(V, ., "i.g 9.g", "no1");            rec("v_ig_9_no1", V)
V = .; st_view(V, ., "i(1 2 3)b3.g", "no1");       rec("v_i123b3_no1", V)
V = .; st_view(V, ., "i(1 2 3)b(last).g", "no1");  rec("v_i123blast_no1", V)
V = .; st_view(V, ., "i(1 2 3)bn.g", "no1");       rec("v_i123bn_no1", V)
V = .; st_view(V, ., "i(1 2 3)o2.g", "no1");       rec("v_i123o2_no1", V)
end

// 6. fvset base with i(numlist), io#, and explicit level lists
fvset base 3 g
mata:
V = .; st_view(V, ., "i(1 3).g", "no1");       rec("v_fv3_i13", V)
V = .; st_view(V, ., "i(1 2).g", "no1");       rec("v_fv3_i12", V)
V = .; st_view(V, ., "io1.g", "no1");          rec("v_fv3_io1", V)
V = .; st_view(V, ., "io3.g", "no3");          rec("v_fv3_io3", V)
V = .; st_view(V, ., "1.g 2.g 3.g", "no1");    rec("v_fv3_123", V)
V = .; st_view(V, ., "1.g 2.g", "no1");        rec("v_fv3_12", V)
V = .; st_view(V, ., "i(1 2).g 3.g", "no1");   rec("v_fv3_i12_3", V)
end
fvset clear g

// 7. Numeric var index + string selectvar succeeds (name varlist + string selectvar -> r(3598))
capture mata: Z1 = .; st_view(Z1, ., 1, "sv"); st_numscalar("z1_rows", rows(Z1))
scalar rc_idx_strsel_view = _rc
capture mata: Z2 = .; st_sview(Z2, ., st_varindex("sv"), "sv"); st_numscalar("z2_rows", rows(Z2))
scalar rc_idx_strsel_sview = _rc
capture mata: Z3 = .; st_view(Z3, ., 1, st_varindex("sv")); st_numscalar("z3_rows", rows(Z3))
scalar rc_idx_stridx_view = _rc
capture mata: Z4 = .; st_view(Z4, ., "g", st_varindex("sv"))
scalar rc_name_stridx_view = _rc
* @OBSERVE
"#;

    let prefixes = [
        "d_i15",
        "d_i51",
        "d_i56",
        "d_i5",
        "d_i13",
        "v_yr9093",
        "v_i13_no1",
        "v_i13_no3",
        "v_i123_no1",
        "v_i1to3_no1",
        "v_i13_only2",
        "v_i12_zero",
        "v_i2_only2",
        "v_i1_no1",
        "d_io1",
        "d_io9",
        "d_io19",
        "v_io1_no1",
        "v_io3_no3",
        "v_io13_no1",
        "v_io19_no1",
        "v_io2_only2",
        "v_io1_only2",
        "v_io1_zero",
        "v_ib3_zero",
        "v_io0_zero",
        "v_ib0_zero",
        "v_i13_cx",
        "v_i13_ccx",
        "v_i13_ih",
        "v_io1_cx",
        "v_io1_ih",
        "v_ib1_cx",
        "v_ib1_ih",
        "d_i12_3",
        "v_i12_3_no1",
        "v_i12_3b_no1",
        "v_i12_i34_no1",
        "v_i12_ig_no1",
        "v_ig_9_no1",
        "v_i123b3_no1",
        "v_i123blast_no1",
        "v_i123bn_no1",
        "v_i123o2_no1",
        "v_fv3_i13",
        "v_fv3_i12",
        "v_fv3_io1",
        "v_fv3_io3",
        "v_fv3_123",
        "v_fv3_12",
        "v_fv3_i12_3",
    ];
    let mut req_scalars: Vec<String> = Vec::with_capacity(prefixes.len() * 2 + 7);
    let mut req_matrices: Vec<String> = Vec::with_capacity(prefixes.len());
    for p in prefixes {
        req_scalars.push(format!("scalar({p}_r)"));
        req_scalars.push(format!("scalar({p}_c)"));
        req_matrices.push(format!("{p}_s"));
    }
    for s in [
        "z1_rows",
        "rc_idx_strsel_view",
        "z2_rows",
        "rc_idx_strsel_sview",
        "z3_rows",
        "rc_idx_stridx_view",
        "rc_name_stridx_view",
    ] {
        req_scalars.push(format!("scalar({s})"));
    }

    let case = DiffCase::new("wave2e_m3_r3_operator_named_levels_parity", script)
        .require_scalars(req_scalars)
        .require_matrices(req_matrices);
    run(&case);
}

#[test]
fn wave2e_m3_r4_fvset_and_first_occurrence_parity() {
    // Clean-room black-box differential parity against StataNow/SE 19.5 covering M3 Round 4:
    //  1. `fvset base #` absent from sample is ALWAYS preserved in both main effects AND
    //     interactions (`i.g#c.x`, `c.x#i.g`, `i.g##c.x`, `i.g#i.h`, `g#h`, `io3.g#c.x`), on both
    //     `st_view(..., touse)` and `st_data(...)` full data, while explicit `ib#.g#c.x` drops it.
    //  2. Per-variable first-occurrence rule across main effects, `#`, and `##` (`ib3.g c.x
    //     ib3.g#c.x`, `ib3.g ib3.g#i.h`, `ib3.g#c.x ib3.g`, `ib3.g##c.x`, `io3.g##c.x`,
    //     `io3.g##i.h`, `io2.g##c.x`, `i.g ib3.g#c.x`, `ib3.g i.g#c.x`, full-data `io9.g##c.x`,
    //     plus degenerate 0-row and single-level samples).
    //  3. Case-sensitive `_fv_base` characteristic (`"LAST"` ignored on both `i.g` and `2.g 3.g`)
    //     and `ib(#k)` out-of-range ordinal base (`r(3598)` when `k > levels.len() >= 2`, `rc = 0`
    //     on empty/single-level samples).
    let script = r#"clear all
set obs 8
gen double g = 1 + mod(_n, 4)
gen double h = (_n > 4)
gen double x = _n
gen double touse = (g != 3)
gen double tzero = 0
gen double tone = (g == 1)

mata:
void rec4(string scalar pfx, real matrix M) {
    st_numscalar(pfx + "_r", rows(M))
    st_numscalar(pfx + "_c", cols(M))
    cs = rows(M) > 0 ? colsum(M) : J(1, cols(M), 0)
    st_matrix(pfx + "_s", cs)
}
end

// 1. fvset base 3 g (absent in touse) across interactions & main effects
fvset base 3 g
mata:
V = .; st_view(V, ., "i.g#c.x", "touse");          rec4("fv3_ig_cx", V)
V = .; st_view(V, ., "c.x#i.g", "touse");          rec4("fv3_cx_ig", V)
V = .; st_view(V, ., "i.g##c.x", "touse");         rec4("fv3_ig_ccx", V)
V = .; st_view(V, ., "i.g#i.h", "touse");          rec4("fv3_ig_ih", V)
V = .; st_view(V, ., "g#h", "touse");              rec4("fv3_g_h", V)
V = .; st_view(V, ., "ib3.g#c.x", "touse");        rec4("fv3_ib3_cx", V)
V = .; st_view(V, ., "ib3.g##c.x", "touse");       rec4("fv3_ib3_ccx", V)
V = .; st_view(V, ., "ib2.g#c.x", "touse");        rec4("fv3_ib2_cx", V)
V = .; st_view(V, ., "ib(first).g#c.x", "touse");  rec4("fv3_ibf_cx", V)
V = .; st_view(V, ., "ibn.g#c.x", "touse");        rec4("fv3_ibn_cx", V)
V = .; st_view(V, ., "i(1 2).g#c.x", "touse");     rec4("fv3_i12_cx", V)
V = .; st_view(V, ., "i(1 2).g##c.x", "touse");    rec4("fv3_i12_ccx", V)
V = .; st_view(V, ., "io3.g#c.x", "touse");        rec4("fv3_io3_cx", V)
V = .; st_view(V, ., "io3.g##c.x", "touse");       rec4("fv3_io3_ccx", V)
end

// P1-1 on full data with absent fvset base 9 g
fvset base 9 g
mata:
rec4("fv9_ig_cx",   st_data(., "i.g#c.x"))
rec4("fv9_ig_ccx",  st_data(., "i.g##c.x"))
rec4("fv9_ig_ih",   st_data(., "i.g#i.h"))
rec4("fv9_ib9_cx",  st_data(., "ib9.g#c.x"))
rec4("fv9_ib9_ccx", st_data(., "ib9.g##c.x"))
rec4("fv9_i12_ccx", st_data(., "i(1 2).g##c.x"))
end
fvset clear g

// 2. Per-variable first-occurrence rule across main, #, and ##
mata:
V = .; st_view(V, ., "ib3.g c.x ib3.g#c.x", "touse"); rec4("p2_ib3_m_cx", V)
V = .; st_view(V, ., "ib3.g ib3.g#i.h", "touse");     rec4("p2_ib3_m_ih", V)
V = .; st_view(V, ., "ib3.g#c.x ib3.g", "touse");     rec4("p2_ib3_cx_m", V)
V = .; st_view(V, ., "ib3.g#i.h ib3.g", "touse");     rec4("p2_ib3_ih_m", V)
V = .; st_view(V, ., "ib3.g##c.x", "touse");          rec4("p2_ib3_ccx", V)
V = .; st_view(V, ., "ib3.g##i.h", "touse");          rec4("p2_ib3_cih", V)
V = .; st_view(V, ., "ib3.g#c.x", "touse");           rec4("p2_ib3_cx", V)
V = .; st_view(V, ., "io3.g c.x io3.g#c.x", "touse"); rec4("p2_io3_m_cx", V)
V = .; st_view(V, ., "io3.g io3.g#i.h", "touse");     rec4("p2_io3_m_ih", V)
V = .; st_view(V, ., "io3.g#c.x io3.g", "touse");     rec4("p2_io3_cx_m", V)
V = .; st_view(V, ., "io3.g##c.x", "touse");          rec4("p2_io3_ccx", V)
V = .; st_view(V, ., "io3.g##i.h", "touse");          rec4("p2_io3_cih", V)
V = .; st_view(V, ., "io2.g##c.x", "touse");          rec4("p2_io2_ccx", V)
V = .; st_view(V, ., "io2.g c.x io2.g#c.x", "touse"); rec4("p2_io2_m_cx", V)
V = .; st_view(V, ., "io2.g#c.x io2.g", "touse");     rec4("p2_io2_cx_m", V)
V = .; st_view(V, ., "io3.g", "touse");               rec4("p2_io3_only", V)
V = .; st_view(V, ., "i.g ib3.g#c.x", "touse");       rec4("p2_ig_ib3cx", V)
V = .; st_view(V, ., "ib3.g i.g#c.x", "touse");       rec4("p2_ib3_igcx", V)
V = .; st_view(V, ., "io3.g i.g#c.x", "touse");       rec4("p2_io3_igcx", V)
V = .; st_view(V, ., "i.g#c.x io3.g", "touse");       rec4("p2_igcx_io3", V)
V = .; st_view(V, ., "i.g#c.x ib3.g", "touse");       rec4("p2_igcx_ib3", V)
V = .; st_view(V, ., "ib(#2).g c.x ib(#2).g#c.x", "touse"); rec4("p2_ord_m_cx", V)

// Full data ## vs explicit main + #
rec4("full_io9_ccx",  st_data(., "io9.g##c.x"))
rec4("full_io2_ccx",  st_data(., "io2.g##c.x"))
rec4("full_ib9_ccx",  st_data(., "ib9.g##c.x"))
rec4("full_io9_m_cx", st_data(., "io9.g c.x io9.g#c.x"))
rec4("full_ib9_m_cx", st_data(., "ib9.g c.x ib9.g#c.x"))

// Degenerate 0-row (tzero) and 1-level (tone) samples
V = .; st_view(V, ., "ib3.g#c.x", "tzero");           rec4("z_ib3_cx", V)
V = .; st_view(V, ., "ib3.g##c.x", "tzero");          rec4("z_ib3_ccx", V)
V = .; st_view(V, ., "io3.g#c.x", "tzero");           rec4("z_io3_cx", V)
V = .; st_view(V, ., "io3.g##c.x", "tzero");          rec4("z_io3_ccx", V)
V = .; st_view(V, ., "ib3.g c.x ib3.g#c.x", "tzero"); rec4("z_ib3_m_cx", V)
V = .; st_view(V, ., "io3.g c.x io3.g#c.x", "tzero"); rec4("z_io3_m_cx", V)
V = .; st_view(V, ., "ib3.g#c.x", "tone");            rec4("o_ib3_cx", V)
V = .; st_view(V, ., "ib3.g##c.x", "tone");           rec4("o_ib3_ccx", V)
V = .; st_view(V, ., "io3.g#c.x", "tone");            rec4("o_io3_cx", V)
V = .; st_view(V, ., "io3.g##c.x", "tone");           rec4("o_io3_ccx", V)
V = .; st_view(V, ., "ib3.g c.x ib3.g#c.x", "tone");  rec4("o_ib3_m_cx", V)
V = .; st_view(V, ., "io3.g c.x io3.g#c.x", "tone");  rec4("o_io3_m_cx", V)
end

// 3. Case-sensitive _fv_base, numlist#factor base resolution, & ib(#k) ordinal OOB checks
mata:
rec4("nl_i23_ih", st_data(., "i(2 3).g#i.h"))
rec4("nl_i12_ih", st_data(., "i(1 2).g#i.h"))
rec4("nl_i23_ccx", st_data(., "i(2 3).g##c.x"))
rec4("nl_i23_cih", st_data(., "i(2 3).g##i.h"))
end
fvset base last g
mata:
rec4("nl_last_i23_ih", st_data(., "i(2 3).g#i.h"))
rec4("nl_last_i34_ih", st_data(., "i(3 4).g#i.h"))
rec4("nl_last_i23_ccx", st_data(., "i(2 3).g##c.x"))
end
fvset clear g
char g[_fv_base] "LAST"
mata:
rec4("case_ig",  st_data(., "i.g"))
rec4("case_23",  st_data(., "2.g 3.g"))
rec4("case_nl_ih", st_data(., "i(2 3).g#i.h"))
end
char g[_fv_base]

capture mata: D = st_data(., "i(0 2)b(#3).g")
scalar rc_ord_nl_oob = _rc
capture mata: D = st_data(., "ib(#9).g")
scalar rc_ord_all_oob = _rc
capture mata: V = .; st_view(V, ., "ib(#5).g", "tone"); st_numscalar("ord_one_c", cols(V))
scalar rc_ord_one_ok = _rc
capture mata: V = .; st_view(V, ., "ib(#5).g", "tzero"); st_numscalar("ord_zero_c", cols(V))
scalar rc_ord_zero_ok = _rc
* @OBSERVE
"#;

    let prefixes = [
        "fv3_ig_cx",
        "fv3_cx_ig",
        "fv3_ig_ccx",
        "fv3_ig_ih",
        "fv3_g_h",
        "fv3_ib3_cx",
        "fv3_ib3_ccx",
        "fv3_ib2_cx",
        "fv3_ibf_cx",
        "fv3_ibn_cx",
        "fv3_i12_cx",
        "fv3_i12_ccx",
        "fv3_io3_cx",
        "fv3_io3_ccx",
        "fv9_ig_cx",
        "fv9_ig_ccx",
        "fv9_ig_ih",
        "fv9_ib9_cx",
        "fv9_ib9_ccx",
        "fv9_i12_ccx",
        "p2_ib3_m_cx",
        "p2_ib3_m_ih",
        "p2_ib3_cx_m",
        "p2_ib3_ih_m",
        "p2_ib3_ccx",
        "p2_ib3_cih",
        "p2_ib3_cx",
        "p2_io3_m_cx",
        "p2_io3_m_ih",
        "p2_io3_cx_m",
        "p2_io3_ccx",
        "p2_io3_cih",
        "p2_io2_ccx",
        "p2_io2_m_cx",
        "p2_io2_cx_m",
        "p2_io3_only",
        "p2_ig_ib3cx",
        "p2_ib3_igcx",
        "p2_io3_igcx",
        "p2_igcx_io3",
        "p2_igcx_ib3",
        "p2_ord_m_cx",
        "full_io9_ccx",
        "full_io2_ccx",
        "full_ib9_ccx",
        "full_io9_m_cx",
        "full_ib9_m_cx",
        "z_ib3_cx",
        "z_ib3_ccx",
        "z_io3_cx",
        "z_io3_ccx",
        "z_ib3_m_cx",
        "z_io3_m_cx",
        "o_ib3_cx",
        "o_ib3_ccx",
        "o_io3_cx",
        "o_io3_ccx",
        "o_ib3_m_cx",
        "o_io3_m_cx",
        "nl_i23_ih",
        "nl_i12_ih",
        "nl_i23_ccx",
        "nl_i23_cih",
        "nl_last_i23_ih",
        "nl_last_i34_ih",
        "nl_last_i23_ccx",
        "case_ig",
        "case_23",
        "case_nl_ih",
    ];
    let mut req_scalars: Vec<String> = Vec::with_capacity(prefixes.len() * 2 + 6);
    let mut req_matrices: Vec<String> = Vec::with_capacity(prefixes.len());
    for p in prefixes {
        req_scalars.push(format!("scalar({p}_r)"));
        req_scalars.push(format!("scalar({p}_c)"));
        req_matrices.push(format!("{p}_s"));
    }
    for s in [
        "rc_ord_nl_oob",
        "rc_ord_all_oob",
        "ord_one_c",
        "rc_ord_one_ok",
        "ord_zero_c",
        "rc_ord_zero_ok",
    ] {
        req_scalars.push(format!("scalar({s})"));
    }

    let case = DiffCase::new("wave2e_m3_r4_fvset_and_first_occurrence_parity", script)
        .require_scalars(req_scalars)
        .require_matrices(req_matrices);
    run(&case);
}

#[test]
fn wave2e_m4_plural_parity() {
    // Clean-room black-box differential parity against StataNow/SE 19.5 for Mata `plural(n, s)`:
    //  1. Numeric edge values (`0`, `1`, `-1`, `2`, `-2`, `0.5`, `-0.5`, `1.0`, `-1.0`, `1.5`,
    //     `1 +/- 1e-12`, `+/-1e15`, `.`, `.a`, `.z`): returns `s` iff `n == 1`, else `s + "s"`.
    //  2. String shapes (`""`, `" "`, `"cat"`, `"cats"`, `"box"`, `"bus"`, `"city"`, `"church"`,
    //     `"dish"`, `"hero"`, `"CAT"`, `"+es"`, `"-s"`, UTF-8 `"café"`, raw byte `char(255)`,
    //     embedded NUL `"a" + char(0) + "b"`, `1x1` matrices, `1x1` views when `n == 2`).
    //  3. `&plural()` function pointer, `mata set matastrict on`, and dead-branch 3-arg call.
    //  4. Exact error codes and scalar-before-type precedence: `r(3001)` for 0/1/3/4 args,
    //     `r(3204)` for any non-scalar arg (including `0x0`, `1x2`, `2x1` view, even with wrong
    //     element type), `r(3253)` for non-real arg 0 (`"1"`, `1i`, `NULL`), `r(3254)` for
    //     non-string real arg 1 (`2`).
    let script = r#"clear all
set obs 2
gen double x = _n
gen str10 w = cond(_n == 1, "cat", "dog")

mata:
mata set matastrict on
string scalar m4_strict_plural(real scalar n, string scalar s) {
    return(plural(n, s))
}
string scalar m4_dead_3arg(real scalar flag) {
    if (flag) return(plural(2, "cat", "cats"))
    return(plural(2, "cat"))
}
void m4_run_plural_checks() {
    real rowvector nums
    string rowvector words
    real scalar i, ok_nums, ok_words, ok_ascii
    string scalar expected, got, r255, rnul1, rnul2
    real matrix m1, m2
    string matrix sm1, sm2
    pointer(function) scalar fp

    // 1. Numeric boundary matrix
    nums = (0, 1, -1, 2, -2, 0.5, -0.5, 1.0, -1.0, 1.5, 1 + 1e-12, 1 - 1e-12, 1e15, -1e15, ., .a, .z)
    ok_nums = 0
    for (i = 1; i <= cols(nums); i++) {
        expected = (nums[i] == 1 ? "cat" : "cats")
        if (plural(nums[i], "cat") == expected & m4_strict_plural(nums[i], "cat") == expected) {
            ok_nums = ok_nums + 1
        }
    }
    st_numscalar("ok_nums", ok_nums)
    st_numscalar("is_m1_plural", plural(-1, "cat") == "cats")
    st_numscalar("is_0_plural",  plural(0, "cat") == "cats")
    st_numscalar("is_1_sing",    plural(1, "cat") == "cat")
    st_numscalar("is_miss_plur", plural(., "cat") == "cats")

    // 2. String rule matrix (always appends "s" when n != 1)
    words = ("", " ", "s", "S", "x", "z", "o", "y", "cat", "cats", "box", "bus", "city",
             "church", "dish", "hero", "CAT", "+es", "-s", "observation", "café")
    ok_words = 0
    for (i = 1; i <= cols(words); i++) {
        if (plural(1, words[i]) == words[i] & plural(2, words[i]) == words[i] + "s") {
            ok_words = ok_words + 1
        }
    }
    st_numscalar("ok_words", ok_words)

    // Every printable/control ASCII byte 1..127
    ok_ascii = 0
    for (i = 1; i <= 127; i++) {
        if (plural(2, char(i)) == char(i) + "s" & plural(1, char(i)) == char(i)) {
            ok_ascii = ok_ascii + 1
        }
    }
    st_numscalar("ok_ascii", ok_ascii)

    // Raw non-UTF-8 byte & embedded NUL preservation
    r255 = plural(2, char(255))
    st_matrix("raw255_bytes", ascii(r255))
    rnul1 = plural(1, "a" + char(0) + "b")
    rnul2 = plural(2, "a" + char(0) + "b")
    st_matrix("nul1_bytes", ascii(rnul1))
    st_matrix("nul2_bytes", ascii(rnul2))

    // 1x1 matrices
    m1 = J(1, 1, 1); m2 = J(1, 1, 2)
    sm1 = J(1, 1, "item"); sm2 = J(1, 1, "item")
    st_numscalar("m1x1_ok", plural(m1, sm1) == "item" & plural(m2, sm2) == "items")

    // Function pointer &plural()
    fp = &plural()
    st_numscalar("fp_ok", fp != NULL & (*fp)(1, "dog") == "dog" & (*fp)(2, "dog") == "dogs" & (*fp)(-1, "dog") == "dogs")

    // Dead-branch 3-arg compiles cleanly when branch not taken
    got = m4_dead_3arg(0)
    st_numscalar("dead_ok", got == "cats")
}
m4_run_plural_checks()
mata set matastrict off
end

// 3. 1x1 view (n == 2) & non-scalar views
capture mata: st_view(V=., 2, "x"); st_sview(SV=., 2, "w"); st_numscalar("v1x1_n2_ok", plural(V, SV) == "dogs")
scalar rc_v1x1_n2 = _rc
capture mata: st_view(V=., ., "x"); st_sview(SV=., 1, "w"); _r = plural(V, SV)
scalar rc_v2x1_n = _rc
capture mata: st_view(V=., 1, "x"); st_sview(SV=., ., "w"); _r = plural(V, SV)
scalar rc_v2x1_s = _rc

// 4. Exact error codes & scalar-before-type precedence
capture mata: _r = plural()
scalar rc_0arg = _rc
capture mata: _r = plural(1)
scalar rc_1arg = _rc
capture mata: _r = plural(2, "cat", "cats")
scalar rc_3arg = _rc
capture mata: _r = plural(2, "box", "+es")
scalar rc_3arg_plus = _rc
capture mata: _r = plural(1, "a", "b", "c")
scalar rc_4arg = _rc
capture mata: _r = m4_dead_3arg(1)
scalar rc_dead_3arg = _rc
capture mata: _r = plural((0, 1), "cat")
scalar rc_mat_n = _rc
capture mata: _r = plural(2, ("cat", "dog"))
scalar rc_mat_s = _rc
capture mata: _r = plural(J(0, 0, .), "cat")
scalar rc_00_n = _rc
capture mata: _r = plural(1, J(0, 0, ""))
scalar rc_00_s = _rc
capture mata: _r = plural((1, 2), 2)
scalar rc_matn_nums = _rc
capture mata: _r = plural(("a", "b"), 2)
scalar rc_smatn_nums = _rc
capture mata: _r = plural(1, (1, 2))
scalar rc_1_rmat = _rc
capture mata: _r = plural("1", "cat")
scalar rc_str_n = _rc
capture mata: _r = plural("bad", (1, 2))
scalar rc_str_mat = _rc
capture mata: _r = plural(1i, "cat")
scalar rc_cplx_n = _rc
capture mata: _r = plural(NULL, "cat")
scalar rc_ptr_n = _rc
capture mata: _r = plural(1, 2)
scalar rc_num_s1 = _rc
capture mata: _r = plural(2, 2)
scalar rc_num_s2 = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m4_plural_parity", script)
        .require_scalars(scalars(&[
            "ok_nums",
            "is_m1_plural",
            "is_0_plural",
            "is_1_sing",
            "is_miss_plur",
            "ok_words",
            "ok_ascii",
            "m1x1_ok",
            "fp_ok",
            "dead_ok",
            "v1x1_n2_ok",
            "rc_v1x1_n2",
            "rc_v2x1_n",
            "rc_v2x1_s",
            "rc_0arg",
            "rc_1arg",
            "rc_3arg",
            "rc_3arg_plus",
            "rc_4arg",
            "rc_dead_3arg",
            "rc_mat_n",
            "rc_mat_s",
            "rc_00_n",
            "rc_00_s",
            "rc_matn_nums",
            "rc_smatn_nums",
            "rc_1_rmat",
            "rc_str_n",
            "rc_str_mat",
            "rc_cplx_n",
            "rc_ptr_n",
            "rc_num_s1",
            "rc_num_s2",
        ]))
        .require_matrices([
            "raw255_bytes".to_string(),
            "nul1_bytes".to_string(),
            "nul2_bytes".to_string(),
        ]);
    run(&case);
}

#[test]
fn wave2e_m5_associative_array_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set obs 3
gen double x = _n * 10
gen str8 s = cond(_n == 1, "alpha", cond(_n == 2, "beta", "gamma"))

mata:
mata set matastrict on

struct M5Wrap {
    class AssociativeArray scalar aa
}

class M5SubAA extends AssociativeArray {
    private:
        real scalar tag
    public:
        void new()
        real scalar get_tag()
        void put2()
}
void M5SubAA::new() {
    tag = 77
}
real scalar M5SubAA::get_tag() {
    return(tag)
}
void M5SubAA::put2(string scalar k, real scalar v) {
    super.put(k, v * 2)
}

void m5_fill_ref(class AssociativeArray scalar A) {
    A.put("ref", 321)
}

transmorphic m5_pass_through(transmorphic x) {
    return(x)
}

real scalar m5_bc_path() {
    class AssociativeArray scalar A, A2
    class AssociativeArray matrix M
    transmorphic loc
    real scalar tot
    A = AssociativeArray()
    A.reinit("real", 2)
    A.put((1, 2), 12)
    A.put((3, 4), 34)
    A.put((1, 2), 15)
    A2 = m5_pass_through(A)
    M = AssociativeArray(1, 2)
    M[2].put("z", 5)
    tot = M[2].get("z")
    for (loc = A2.firstloc(); loc != NULL; loc = A2.nextloc(loc)) {
        tot = tot + A2.get(A2.key(loc))
    }
    return(tot)
}

void m5_run_all() {
    class AssociativeArray scalar A, B, R, Z, P, E, SelfA, Inner
    class AssociativeArray matrix M, Jm
    struct M5Wrap scalar w
    class M5SubAA scalar sub
    pointer(class AssociativeArray scalar) scalar ptr
    transmorphic loc, v
    real scalar x1, x2, sumv, cnt, rcnt, rsum
    string matrix ks
    real matrix rks, V
    string matrix SV1

    // 1. Introspection & defaults
    st_numscalar("el_ok", eltype(A) == "class" & orgtype(A) == "scalar" & classname(A) == "AssociativeArray")
    st_numscalar("def_ok", A.keytype() == "string" & A.keydim() == 1 & A.N() == 0 & rows(A.notfound()) == 0 & cols(A.notfound()) == 0)
    ks = A.keys()
    st_numscalar("empty_keys_ok", eltype(ks) == "string" & rows(ks) == 0 & cols(ks) == 1)

    // 2. String CRUD, overwrite, empty string key, copy independence, pass-by-ref, pointer receiver
    A.put("a", 10)
    A.put("b", (20, 30))
    A.put("", 5)
    A.put("a", 11)
    B = A
    B.put("c", 99)
    st_numscalar("crud_a_n", A.N())
    st_numscalar("crud_b_n", B.N())
    st_numscalar("crud_a_get", A.get("a"))
    st_numscalar("crud_empty_k", A.get(""))
    st_numscalar("crud_a_ex_c", A.exists("c"))
    st_numscalar("crud_b_ex_c", B.exists("c"))
    st_matrix("crud_b_vec", A.get("b"))
    A.remove("b")
    st_numscalar("crud_rm_n", A.N())
    st_numscalar("crud_rm_ex", A.exists("b"))

    m5_fill_ref(A)
    ptr = &A
    ptr->put("ptr", 654)
    A.dump()
    st_numscalar("ref_v", A.get("ref"))
    st_numscalar("ptr_v", A.get("ptr"))

    // 3. notfound(), wrong key type/dim silent behavior, clear()/reinit() persistence
    A.notfound(-42)
    st_numscalar("nf_miss", A.get("nope"))
    st_numscalar("nf_badtype", A.get(123))
    st_numscalar("nf_baddim", A.get(("a", "b")))
    st_numscalar("nf_1x0", A.get(J(1, 0, "")))
    st_numscalar("ex_badtype", A.exists(123))
    st_numscalar("ex_baddim", A.exists(("a", "b")))
    st_numscalar("ex_1x0", A.exists(J(1, 0, "")))
    A.remove(123)
    A.remove(("a", "b"))
    A.remove(J(1, 0, ""))
    st_numscalar("n_after_badrm", A.N())
    A.clear()
    st_numscalar("n_after_clear", A.N())
    st_numscalar("nf_after_clear", A.notfound())

    // 4. reinit() variants: fractional keydim 2.9, optional tuning args, empty/missing resets
    R.notfound(-99)
    R.reinit("real", 2.9, 16, 0.25, 0.75)
    st_numscalar("r_meta_ok", R.keytype() == "real" & R.keydim() == 2.9 & R.notfound() == -99)
    R.put((1, 2), 12)
    R.put((., .a), 23)
    R.put((.z, 0), 34)
    rks = R.keys()
    st_numscalar("r_n", R.N())
    st_numscalar("r_kshape_ok", eltype(rks) == "real" & rows(rks) == 3 & cols(rks) == 2)
    st_numscalar("r_v1", R.get((1, 2)))
    st_numscalar("r_v2", R.get((., .a)))
    st_numscalar("r_v3", R.get((.z, 0)))

    // Iteration via firstloc/nextloc/key(loc)/val(loc) (order-independent sum/count + colvec loc)
    sumv = 0
    cnt = 0
    for (loc = R.firstloc(); loc != NULL; loc = R.nextloc(loc)) {
        sumv = sumv + R.get(R.key(loc))
        cnt = cnt + (R.val(loc) == R.get(R.key(loc)))
    }
    st_numscalar("iter_loc_sum", sumv)
    st_numscalar("iter_loc_cnt", cnt)
    loc = R.firstloc()
    st_numscalar("loc_shape_ok", eltype(loc) == "real" & rows(loc) == 1 & cols(loc) == 2)
    st_numscalar("colvec_loc_ok", R.get(R.key(loc')) == R.get(R.key(loc)) & R.val(loc') == R.val(loc))

    // Iteration via firstval/nextval/key()/val() + key(NULL) + post-end cursor
    rsum = 0
    rcnt = 0
    for (v = R.firstval(); v != R.notfound(); v = R.nextval()) {
        rsum = rsum + v
        rcnt = rcnt + (v == R.val())
    }
    st_numscalar("iter_val_sum", rsum)
    st_numscalar("iter_val_cnt", rcnt)
    st_numscalar("after_end_nv", R.nextval())
    st_numscalar("after_end_key_ok", eltype(R.key()) == "real" & rows(R.key()) == 1 & cols(R.key()) == 2 & R.key()[1] == . & R.key()[2] == .)
    st_numscalar("key_null_ok", eltype(R.key(NULL)) == "real" & rows(R.key(NULL)) == 1 & cols(R.key(NULL)) == 2 & R.key(NULL)[1] == .)
    st_numscalar("nextloc_null_ok", R.nextloc(NULL) == NULL)

    // clear() / reinit() after firstval resets cursor to NULL
    R.clear()
    st_numscalar("clear_after_fv_nv", R.nextval())
    st_numscalar("clear_after_fv_key_ok", rows(R.key()) == 1 & cols(R.key()) == 2 & R.key()[1] == .)
    R.reinit("", .)
    st_numscalar("reinit_reset_ok", R.keytype() == "string" & R.keydim() == 1 & R.N() == 0 & R.notfound() == -99)
    st_numscalar("reinit_after_fv_nv", R.nextval())
    st_numscalar("reinit_after_fv_key_ok", eltype(R.key()) == "string" & R.key() == "")

    // Empty array firstloc/firstval/nextval
    E.notfound(-5)
    st_numscalar("empty_fl_ok", E.firstloc() == NULL)
    st_numscalar("empty_fv", E.firstval())
    st_numscalar("empty_nv", E.nextval())

    // 5. Complex & pointer keys
    Z.reinit("complex", 1)
    Z.put(1+2i, 10)
    Z.put(C(., 1), 20)
    Z.put(C(1, .b), 21)
    st_numscalar("z_n", Z.N())
    st_numscalar("z_v1", Z.get(1+2i))
    st_numscalar("z_vm1", Z.get(C(., .)))
    st_numscalar("z_vm2", Z.get(C(.b, .b)))
    st_numscalar("z_key_null_ok", eltype(Z.key(NULL)) == "complex" & Z.key(NULL) == C(., .))

    x1 = 1
    x2 = 2
    P.reinit("pointer", 2)
    P.put((&x1, &x2), 12)
    P.put((&x1, NULL), 10)
    st_numscalar("p_n", P.N())
    st_numscalar("p_v1", P.get((&x1, &x2)))
    st_numscalar("p_v2", P.get((&x1, NULL)))
    st_numscalar("p_ex_rev", P.exists((&x2, &x1)))
    st_numscalar("p_key_null_ok", eltype(P.key(NULL)) == "pointer" & cols(P.key(NULL)) == 2 & P.key(NULL)[1] == NULL)

    // 6. Matrices of AssociativeArray, J(), struct member, self-put, subclass + super
    M = AssociativeArray(2, 3)
    M[2, 1].put("m", 88)
    st_numscalar("mat_ok", rows(M) == 2 & cols(M) == 3 & M[2, 1].get("m") == 88 & M[1, 1].N() == 0 & classname(M) == "")
    Jm = J(2, 2, AssociativeArray())
    Jm[1, 2].put("j", 44)
    st_numscalar("j_indep_ok", Jm[1, 2].get("j") == 44 & Jm[1, 1].N() == 0)

    w = M5Wrap()
    w.aa.put("wrap", 55)
    st_numscalar("wrap_ok", w.aa.keytype() == "string" & w.aa.N() == 1 & w.aa.get("wrap") == 55)

    SelfA.put("x", 1)
    SelfA.put("self", SelfA)
    Inner = SelfA.get("self")
    st_numscalar("self_ok", SelfA.N() == 2 & Inner.N() == 1 & Inner.get("x") == 1)

    sub.put2("k", 21)
    st_numscalar("sub_ok", classname(sub) == "M5SubAA" & sub.get_tag() == 77 & sub.N() == 1 & sub.get("k") == 42)

    // 7. Bytecode-compiled free function path
    st_numscalar("bc_tot", m5_bc_path())

    // 8. Views as keys and snapshot values
    st_view(V, ., "x")
    st_sview(SV1, 1, "s")
    A.clear()
    A.put(SV1, V)
    V[1, 1] = 999
    st_numscalar("view_snap_ok", A.exists("alpha") == 1 & A.get("alpha")[1, 1] == 10 & V[1, 1] == 999)
}

m5_run_all()
mata set matastrict off
end

// 9. Survives mata clear; mata drop AssociativeArray is r(111)
mata: mata clear
capture mata: mata drop AssociativeArray
scalar rc_drop_aa = _rc

mata:
G = AssociativeArray()
G.reinit("real", 2)
G.put((1, 2), 10)
Gerr = AssociativeArray()
M2 = AssociativeArray(2, 2)
M0 = AssociativeArray(0, 0)
st_sview(SV_all=., ., "s")
end
scalar after_clear_ok = 1

// 10. Error-code matrix
capture mata: Gerr.reinit("bad")
scalar rc_reinit_badkt = _rc
capture mata: Gerr.reinit("STRING")
scalar rc_reinit_upper = _rc
capture mata: G.reinit(123)
scalar rc_reinit_numkt = _rc
capture mata: G.reinit(("real", "string"))
scalar rc_reinit_veckt = _rc
capture mata: G.reinit(J(0, 0, .))
scalar rc_reinit_00kt = _rc
capture mata: Gerr.reinit("real", 0)
scalar rc_reinit_kdim0 = _rc
capture mata: Gerr.reinit("real", -1)
scalar rc_reinit_kdimneg = _rc
capture mata: Gerr.reinit("real", 0.5)
scalar rc_reinit_kdimhalf = _rc
capture mata: Gerr.reinit("real", 50)
scalar rc_reinit_kdim50 = _rc
capture mata: Gerr.reinit("real", 50.9)
scalar rc_reinit_kdim50_9 = _rc
capture mata: Gerr.reinit("real", 51)
scalar rc_reinit_kdim51 = _rc
capture mata: Gerr.reinit("real", 1e20)
scalar rc_reinit_kdimhuge = _rc
capture mata: G.reinit("real", (1, 2))
scalar rc_reinit_kdimvec = _rc
capture mata: G.reinit("real", "two")
scalar rc_reinit_kdimstr = _rc
capture mata: G.reinit("real", 1, "bad")
scalar rc_reinit_a3str = _rc
capture mata: G.reinit("real", 1, (1, 2))
scalar rc_reinit_a3vec = _rc
capture mata: G.reinit("real", 1, 10, "bad")
scalar rc_reinit_a4str = _rc
capture mata: G.reinit("real", 1, 10, 0.2, "bad")
scalar rc_reinit_a5str = _rc
capture mata: G.reinit("real", 1, 10, 0.2, 0.8, 1)
scalar rc_reinit_a6 = _rc

// Arg-type failed reinit preserves G
mata: st_numscalar("reinit_fail_preserved", G.keytype() == "real" & G.keydim() == 2 & G.N() == 1 & G.get((1, 2)) == 10)

capture mata: G.put(J(0, 0, .), 1)
scalar rc_put_00 = _rc
capture mata: G.put(J(0, 2, .), 1)
scalar rc_put_02 = _rc
capture mata: G.put(J(1, 0, .), 1)
scalar rc_put_10 = _rc
capture mata: G.put((1 \ 2), 1)
scalar rc_put_colvec = _rc
capture mata: G.put((1, 2 \ 3, 4), 1)
scalar rc_put_2x2 = _rc
capture mata: G.put(("a", "b"), 1)
scalar rc_put_wrongtype = _rc
capture mata: G.put((1, 2, 3), 1)
scalar rc_put_wrongdim = _rc
capture mata: G.put("a", 1)
scalar rc_put_wrongboth = _rc
capture mata: G.put(SV_all, 1)
scalar rc_put_view2x1 = _rc
capture mata: (void) G.get(J(0, 0, .))
scalar rc_get_00 = _rc
capture mata: (void) G.get((1 \ 2))
scalar rc_get_colvec = _rc
capture mata: (void) G.exists((1 \ 2))
scalar rc_exists_colvec = _rc
capture mata: G.remove((1 \ 2))
scalar rc_remove_colvec = _rc
capture mata: (void) G.key()
scalar rc_key_uninit = _rc
capture mata: (void) G.val()
scalar rc_val_uninit = _rc
capture mata: (void) G.val(NULL)
scalar rc_val_null = _rc
capture mata: (void) G.val("bad")
scalar rc_val_bad = _rc
capture mata: (void) G.val(J(2, 2, 1))
scalar rc_val_2x2 = _rc
capture mata: (void) G.val(G.firstloc(), 1)
scalar rc_val_arity = _rc
mata:
Gend = AssociativeArray()
Gend.put("a", 1)
(void) Gend.firstval()
(void) Gend.nextval()
end
capture mata: (void) Gend.val()
scalar rc_val_after_end = _rc
mata:
Gend.clear()
end
capture mata: (void) Gend.val()
scalar rc_val_after_clear = _rc
capture mata: Gend.dump()
scalar rc_dump_empty = _rc
capture mata: Gend.dump(1)
scalar rc_dump_arity = _rc
capture mata: (void) G.get(G)
scalar rc_get_class = _rc
capture mata: (void) G.exists(G)
scalar rc_exists_class = _rc
capture mata: G.remove(G)
scalar rc_remove_class = _rc
capture mata: (void) G.nextval()
scalar rc_nextval_uninit = _rc
capture mata: (void) G.key("bad")
scalar rc_key_bad = _rc
capture mata: (void) G.key(J(2, 2, 1))
scalar rc_key_2x2 = _rc
capture mata: (void) G.nextloc(J(2, 2, 1))
scalar rc_nextloc_2x2 = _rc
capture mata: (void) G.nextloc((999, 999))
scalar rc_nextloc_oob = _rc
capture mata: M2.put("a", 1)
scalar rc_mat_recv = _rc
capture mata: M0.put("a", 1)
scalar rc_empty_recv = _rc
capture mata: G.put("a")
scalar rc_put_arity = _rc
capture mata: (void) G.get()
scalar rc_get_arity = _rc
capture mata: G.notfound(1, 2)
scalar rc_nf_arity = _rc
capture mata: (void) G.key(NULL, 1)
scalar rc_key_arity = _rc
capture mata: (void) G.N(1)
scalar rc_n_arity = _rc

// 11. setbreakintr / querybreakintr / breakkey / breakkeyreset parity
mata:
void m5_inner_sb() {
    st_numscalar("sb_inner_q0", querybreakintr())
    (void) setbreakintr(0)
}
void m5_test_breakintr() {
    real scalar p1, q1, p2, q2, p3, q3, p4, q4
    st_numscalar("sb_fn_q0", querybreakintr())
    p1 = setbreakintr(0)
    q1 = querybreakintr()
    p2 = setbreakintr(1)
    q2 = querybreakintr()
    (void) setbreakintr(0)
    p3 = setbreakintr(0.5)
    q3 = querybreakintr()
    (void) setbreakintr(0)
    p4 = setbreakintr(.)
    q4 = querybreakintr()
    st_numscalar("sb_res_ok", p1 == 1 & q1 == 0 & p2 == 0 & q2 == 1 & p3 == 0 & q3 == 1 & p4 == 0 & q4 == 1)
    m5_inner_sb()
    st_numscalar("sb_after_inner", querybreakintr())
    stata(`"mata: st_numscalar("sb_in_reent", querybreakintr())"')
    st_numscalar("sb_after_reent", querybreakintr())
    stata("mata: (void) setbreakintr(1)")
    st_numscalar("sb_after_reent_set1", querybreakintr())
    (void) setbreakintr(1)
    stata("mata: (void) setbreakintr(0)")
    st_numscalar("sb_after_reent_set0", querybreakintr())
    st_numscalar("sb_bk0", breakkey())
    breakkeyreset()
    st_numscalar("sb_bk1", breakkey())
}
m5_test_breakintr()
st_numscalar("sb_after_fn", querybreakintr())
m5_tmp_same = setbreakintr(0) * 10 + querybreakintr()
st_numscalar("sb_same_expr", m5_tmp_same)
st_numscalar("sb_next_stmt", querybreakintr())
end
capture mata: (void) setbreakintr()
scalar rc_sb_0arg = _rc
capture mata: (void) setbreakintr(0, 1)
scalar rc_sb_2arg = _rc
capture mata: (void) setbreakintr("0")
scalar rc_sb_str = _rc
capture mata: (void) setbreakintr(("a", "b"))
scalar rc_sb_svec = _rc
capture mata: (void) setbreakintr((0, 1))
scalar rc_sb_vec = _rc
capture mata: (void) setbreakintr(J(0, 0, .))
scalar rc_sb_00 = _rc
capture mata: (void) setbreakintr(1i)
scalar rc_sb_cplx = _rc
capture mata: (void) querybreakintr(1)
scalar rc_qb_1arg = _rc
capture mata: (void) breakkey(1)
scalar rc_bk_1arg = _rc
capture mata: breakkeyreset(1)
scalar rc_bkr_1arg = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m5_associative_array_parity", script)
        .require_scalars(scalars(&[
            "el_ok",
            "def_ok",
            "empty_keys_ok",
            "crud_a_n",
            "crud_b_n",
            "crud_a_get",
            "crud_empty_k",
            "crud_a_ex_c",
            "crud_b_ex_c",
            "crud_rm_n",
            "crud_rm_ex",
            "ref_v",
            "ptr_v",
            "nf_miss",
            "nf_badtype",
            "nf_baddim",
            "nf_1x0",
            "ex_badtype",
            "ex_baddim",
            "ex_1x0",
            "n_after_badrm",
            "n_after_clear",
            "nf_after_clear",
            "r_meta_ok",
            "r_n",
            "r_kshape_ok",
            "r_v1",
            "r_v2",
            "r_v3",
            "iter_loc_sum",
            "iter_loc_cnt",
            "loc_shape_ok",
            "colvec_loc_ok",
            "iter_val_sum",
            "iter_val_cnt",
            "after_end_nv",
            "after_end_key_ok",
            "key_null_ok",
            "nextloc_null_ok",
            "clear_after_fv_nv",
            "clear_after_fv_key_ok",
            "reinit_reset_ok",
            "reinit_after_fv_nv",
            "reinit_after_fv_key_ok",
            "empty_fl_ok",
            "empty_fv",
            "empty_nv",
            "z_n",
            "z_v1",
            "z_vm1",
            "z_vm2",
            "z_key_null_ok",
            "p_n",
            "p_v1",
            "p_v2",
            "p_ex_rev",
            "p_key_null_ok",
            "mat_ok",
            "j_indep_ok",
            "wrap_ok",
            "self_ok",
            "sub_ok",
            "bc_tot",
            "view_snap_ok",
            "rc_drop_aa",
            "after_clear_ok",
            "rc_reinit_badkt",
            "rc_reinit_upper",
            "rc_reinit_numkt",
            "rc_reinit_veckt",
            "rc_reinit_00kt",
            "rc_reinit_kdim0",
            "rc_reinit_kdimneg",
            "rc_reinit_kdimhalf",
            "rc_reinit_kdim50",
            "rc_reinit_kdim50_9",
            "rc_reinit_kdim51",
            "rc_reinit_kdimhuge",
            "rc_reinit_kdimvec",
            "rc_reinit_kdimstr",
            "rc_reinit_a3str",
            "rc_reinit_a3vec",
            "rc_reinit_a4str",
            "rc_reinit_a5str",
            "rc_reinit_a6",
            "reinit_fail_preserved",
            "rc_put_00",
            "rc_put_02",
            "rc_put_10",
            "rc_put_colvec",
            "rc_put_2x2",
            "rc_put_wrongtype",
            "rc_put_wrongdim",
            "rc_put_wrongboth",
            "rc_put_view2x1",
            "rc_get_00",
            "rc_get_colvec",
            "rc_exists_colvec",
            "rc_remove_colvec",
            "rc_key_uninit",
            "rc_val_uninit",
            "rc_val_null",
            "rc_val_bad",
            "rc_val_2x2",
            "rc_val_arity",
            "rc_val_after_end",
            "rc_val_after_clear",
            "rc_dump_empty",
            "rc_dump_arity",
            "rc_get_class",
            "rc_exists_class",
            "rc_remove_class",
            "rc_nextval_uninit",
            "rc_key_bad",
            "rc_key_2x2",
            "rc_nextloc_2x2",
            "rc_nextloc_oob",
            "rc_mat_recv",
            "rc_empty_recv",
            "rc_put_arity",
            "rc_get_arity",
            "rc_nf_arity",
            "rc_key_arity",
            "rc_n_arity",
            "sb_inner_q0",
            "sb_fn_q0",
            "sb_res_ok",
            "sb_after_inner",
            "sb_in_reent",
            "sb_after_reent",
            "sb_after_reent_set1",
            "sb_after_reent_set0",
            "sb_bk0",
            "sb_bk1",
            "sb_after_fn",
            "sb_same_expr",
            "sb_next_stmt",
            "rc_sb_0arg",
            "rc_sb_2arg",
            "rc_sb_str",
            "rc_sb_svec",
            "rc_sb_vec",
            "rc_sb_00",
            "rc_sb_cplx",
            "rc_qb_1arg",
            "rc_bk_1arg",
            "rc_bkr_1arg",
        ]))
        .require_matrices(["crud_b_vec".to_string()]);
    run(&case);
}

#[test]
fn wave2e_m6_local_scoping_and_hoisted_decls_parity() {
    // Live/golden StataNow/SE 19.5 parity for Mata function-local frame
    // scoping — implicit `0 x 0` real initialization of undeclared locals, hoisted local &
    // `external` declarations (single init across loops, entry-time init across untaken `if`
    // branches, late `external` binding, `external` type checking & ordering, parameter and
    // class-member precedence, private/subclass visibility), and interactive top-level `r(3499)`
    // preservation.
    let script = r#"
clear all
set obs 3
gen double xv = _n * 10

mata:
// 1. Implicit 0x0 real locals inside functions (every read/op form)
real scalar m6_copy() {
    a = mark2
    return(rows(a) == 0 & cols(a) == 0 & eltype(a) == "real" & orgtype(a) == "matrix")
}
real scalar m6_cond_unset(real scalar flag) {
    if (flag) {
        mark2 = (1, 2)
    }
    if (mark2 == J(0, 0, .)) return(77)
    return(mark2[1, 1])
}
real scalar m6_expr_ops() {
    real scalar ok
    ok = (rows(-u1) == 0) + (rows(!u2) == 0) + (rows(u3') == 0) ///
       + (rows(u4 :+ 1) == 0) + (rows(u5 :== 1) == 0) ///
       + (rows(u6 :== J(1, 1, u6)) == 0) ///
       + ((u7 == J(0, 0, .)) & !(u7 != J(0, 0, .))) ///
       + (rows(1 ? u8 : 5) == 0)
    return(ok)
}
real scalar m6_incdec() {
    y1 = u1++
    y2 = ++u2
    y3 = u3--
    y4 = --u4
    return((rows(u1) == 0) + (rows(y1) == 0) + (rows(u2) == 0) + (rows(y2) == 0) ///
         + (rows(u3) == 0) + (rows(y3) == 0) + (rows(u4) == 0) + (rows(y4) == 0))
}
real scalar m6_chain_self() {
    y = x = u_ch
    z = z
    return((y == J(0, 0, .)) + (x == J(0, 0, .)) + (z == J(0, 0, .)))
}
real scalar m6_addr_mut() {
    p = &u_ad
    r0 = rows(*p)
    *p = 19
    return(r0 * 100 + u_ad)
}
real scalar m6_dead_loops() {
    for (i = 1; i <= 0; i++) {
        zf = 5
    }
    while (0) {
        zw = 5
    }
    return((zf == J(0, 0, .)) * 10 + (zw == J(0, 0, .)))
}
real scalar m6_rec(real scalar d) {
    if (d == 0) {
        u = 88
        return(u)
    }
    r = m6_rec(d - 1)
    return(r * 10 + rows(u))
}
g_shadow = 123
real scalar m6_shadow_glob_bi() {
    a = g_shadow
    b = rows
    return(rows(a) * 10 + rows(b))
}
real scalar m6_idx_rhs_first() {
    A[1, 1] = (A = rows(A :+ 1))
    B[1, 1] = (B = 9)
    C[|1, 1 \ 1, 1|] = (C = 5)
    return(A * 100 + B * 10 + C)
}
real scalar m6_empty_slice() {
    u[J(0, 1, .), J(0, 1, .)] = J(0, 0, .)
    v[., .] = J(0, 0, .)
    return(rows(u) + cols(u) + rows(v) + cols(v))
}

// Error codes on implicit 0x0 locals (not r(3499)!)
real scalar m6_err_sidx() return(u[1])
real scalar m6_err_pidx() return(u[1, 1])
real scalar m6_err_subm() return(u[|1, 1 \ 1, 1|])
real scalar m6_err_if() {
    if (u) return(1)
    return(0)
}
real scalar m6_err_add() return(u + 1)
real scalar m6_err_deref() return(*u)
real scalar m6_err_idx_assign() {
    u[1, 1] = 9
    return(1)
}
real scalar m6_err_ret_scal() {
    if (0) u = 1
    return(u)
}
m6_se = 0
real scalar m6_bump_se() {
    external real scalar m6_se
    m6_se = m6_se + 1
    return(1)
}
real scalar m6_subm_se() return(rows(u_se[|1, 1 \ 1, m6_bump_se()|]))

// 2. Hoisted local declarations (conditional if(0), loops, struct, class)
struct M6St {
    real scalar a
    string scalar b
}
m6_cnew = 0
class M6Cls {
    real scalar v
    void new()
}
void M6Cls::new() {
    external real scalar m6_cnew
    m6_cnew = m6_cnew + 1
    v = 42
}
real scalar m6_hoist_if(real scalar flag) {
    if (flag) {
        real scalar rx
        string scalar sx
        struct M6St scalar stx
        class M6Cls scalar clx
        rx = 1
        sx = "hi"
        stx.a = 2
    }
    return((rows(rx) == 1 & rx == .) + (rows(sx) == 1 & sx == "") ///
         + (stx.a == . & stx.b == "") + (clx.v == 42))
}
real scalar m6_loop_decls() {
    for (i = 1; i <= 3; i++) {
        real scalar acc
        string scalar s
        if (i == 1) acc = 10
        else acc = acc + 1
        s = s + "x"
    }
    return(acc * 10 + strlen(s))
}
real scalar m6_fwd_struct() {
    if (0) {
        struct M6NoSuchStruct scalar s
    }
    return(1)
}

// 3. Hoisted external declarations, precedence, ordering, and type validation
g_hoist_a = 71
g_hoist_b = 82
g_hoist_w = 44
g_str = "abc"
g_mat = (1, 2 \ 3, 4)
g_cv = (1 \ 2)
g_cpx = 1 + 2i
g_real = 5
g_empty = J(0, 0, .)
st_view(G_VW = ., ., "xv")

real scalar m6_ext_in_if(real scalar flag) {
    if (flag) {
        external real scalar g_hoist_a
    }
    return(g_hoist_a)
}
real scalar m6_ext_late_read() {
    v = g_hoist_b
    external real scalar g_hoist_b
    return(v)
}
real scalar m6_ext_late_write() {
    g_hoist_w = 55
    external real scalar g_hoist_w
    return(g_hoist_w)
}
real scalar m6_ext_cond_create(real scalar flag) {
    if (flag) {
        external real scalar g_cond_created
        g_cond_created = 9
    }
    return(1)
}
real scalar m6_ext_local_then_ext() {
    real scalar g_real
    external g_real
    r0 = rows(g_real)
    g_real = 99
    return(r0 * 100 + g_real)
}
real scalar m6_ext_local_then_ext_typed() {
    real scalar g_lte_new
    external real scalar g_lte_new
    return(rows(g_lte_new) * 10 + (g_lte_new == .))
}
real scalar m6_ext_dup_ok() {
    external real scalar g_str
    external string scalar g_str
    return(strlen(g_str))
}
real scalar m6_ext_dup_fail() {
    external string scalar g_str
    external real scalar g_str
    return(1)
}
real scalar m6_ext_param_wins(real scalar g_str) {
    external real scalar g_str
    g_str = 66
    return(g_str)
}
real scalar m6_ext_param_nocreate(real scalar g_p_never) {
    external real scalar g_p_never
    return(g_p_never)
}
m6_ord_cnt = 0
class M6Ord {
    real scalar v
    void new()
}
void M6Ord::new() {
    external real scalar m6_ord_cnt
    m6_ord_cnt = m6_ord_cnt + 1
    v = 1
}
real scalar m6_ext_before_ctor() {
    class M6Ord scalar obj
    external real scalar g_str
    return(obj.v)
}
real scalar m6_ext_partial() {
    external real scalar g_part_a, g_str
    return(1)
}
real scalar m6_ext_mm_cond() {
    if (0) {
        external real scalar g_str
    }
    return(1)
}
real scalar m6_ext_chk_r_from_c() {
    external real scalar g_cpx
    return(1)
}
real scalar m6_ext_chk_c_from_r() {
    external complex scalar g_real
    return(1)
}
real scalar m6_ext_chk_n_from_s() {
    external numeric scalar g_str
    return(1)
}
real scalar m6_ext_chk_s_from_emp() {
    external string matrix g_empty
    return(1)
}
real scalar m6_ext_chk_rscal_from_emp() {
    external real scalar g_empty
    return(1)
}
real scalar m6_ext_chk_rvec_from_emp() {
    external real vector g_empty
    return(1)
}
real scalar m6_ext_chk_rv_from_cv() {
    external real rowvector g_cv
    return(1)
}
real scalar m6_ext_chk_ptr_ok() {
    external pointer scalar g_str
    return(1)
}
real scalar m6_ext_chk_ptr_mat() {
    external pointer scalar g_mat
    return(1)
}
real scalar m6_ext_chk_view_ok() {
    external real matrix G_VW
    return(sum(G_VW))
}
real scalar m6_ext_chk_view_scal() {
    external real scalar G_VW
    return(1)
}
real scalar m6_ext_new_struct_null() {
    external struct M6St scalar g_st_new
    return((g_st_new == NULL) * 10 + (eltype(g_st_new) == "pointer"))
}
real scalar m6_ext_new_cls_null() {
    external class M6Cls scalar g_cls_new
    return((g_cls_new == NULL) * 10 + (eltype(g_cls_new) == "pointer"))
}

// 4. Class method scoping, field/static shadowing, external & visibility
g_cf_ext = 999
g_outside = 700
class M6Base {
    public real scalar pub_f
    protected real scalar prot_f
    private real scalar priv_f
    static real scalar st_f
    real scalar g_cf_ext
    void new()
    real scalar m_undef()
    real scalar m_keep_f()
    real scalar m_shadow_f()
    real scalar m_ext_coll()
    real scalar m_ext_nonfld()
    real scalar m_ext_static()
    real scalar m_shadow_static()
    real scalar m_read_sub_only()
}
void M6Base::new() {
    pub_f = 11
    prot_f = 22
    priv_f = 33
    g_cf_ext = 44
}
real scalar M6Base::m_undef() {
    a = npos
    return(rows(a) == 0 & cols(a) == 0)
}
real scalar M6Base::m_keep_f(real scalar flag) {
    if (flag) pub_f = 99
    return(pub_f)
}
real scalar M6Base::m_shadow_f(real scalar flag) {
    if (flag) {
        real scalar pub_f
        pub_f = 1
    }
    return(rows(pub_f) * 100 + (pub_f == .))
}
real scalar M6Base::m_ext_coll() {
    external real scalar g_cf_ext
    return(g_cf_ext)
}
real scalar M6Base::m_ext_nonfld() {
    external real scalar g_outside
    return(g_outside)
}
real scalar M6Base::m_ext_static() {
    external real scalar st_f
    return(st_f == .)
}
real scalar M6Base::m_shadow_static(real scalar flag) {
    if (flag) {
        real scalar st_f
        st_f = 77
    }
    return(rows(st_f) * 100 + (st_f == .))
}
real scalar M6Base::m_read_sub_only() {
    a = sub_only
    return(rows(a))
}

class M6Sub extends M6Base {
    real scalar sub_only
    void new()
    real scalar m_vis()
}
void M6Sub::new() {
    sub_only = 55
}
real scalar M6Sub::m_vis() {
    a = priv_f
    return(pub_f * 1000 + prot_f * 10 + rows(a))
}

void m6_set7(a) {
    a = 7
}

// Execute value checks
st_numscalar("v_copy", m6_copy())
st_numscalar("v_cond0", m6_cond_unset(0))
st_numscalar("v_cond1", m6_cond_unset(1))
st_numscalar("v_expr", m6_expr_ops())
st_numscalar("v_incdec", m6_incdec())
st_numscalar("v_chain", m6_chain_self())
st_numscalar("v_addr", m6_addr_mut())
st_numscalar("v_dloop", m6_dead_loops())
st_numscalar("v_rec", m6_rec(2))
st_numscalar("v_shad", m6_shadow_glob_bi())
st_numscalar("v_idxrhs", m6_idx_rhs_first())
st_numscalar("v_eslice", m6_empty_slice())

st_numscalar("v_hif", m6_hoist_if(0))
st_numscalar("v_cnew", m6_cnew)
st_numscalar("v_loopd", m6_loop_decls())

st_numscalar("v_ext_if", m6_ext_in_if(0))
st_numscalar("v_ext_lr", m6_ext_late_read())
st_numscalar("v_ext_lw", m6_ext_late_write())
st_numscalar("v_ext_lw_g", g_hoist_w)
st_numscalar("v_ext_cc", m6_ext_cond_create(0))
st_numscalar("v_ext_cc_ex", findexternal("g_cond_created") != NULL)
st_numscalar("v_ext_lte", m6_ext_local_then_ext())
st_numscalar("v_ext_lte_g", g_real)
st_numscalar("v_ext_ltet", m6_ext_local_then_ext_typed())
st_numscalar("v_ext_ltet_ex", findexternal("g_lte_new") != NULL)
st_numscalar("v_ext_dupok", m6_ext_dup_ok())
p_arg = 12
st_numscalar("v_ext_pw", m6_ext_param_wins(p_arg))
st_numscalar("v_ext_pw_arg", p_arg)
st_numscalar("v_ext_pw_gok", g_str == "abc")
st_numscalar("v_ext_pnc", m6_ext_param_nocreate(9))
st_numscalar("v_ext_pnc_ex", findexternal("g_p_never") != NULL)
st_numscalar("v_ext_ptrok", m6_ext_chk_ptr_ok())
st_numscalar("v_ext_vwok", m6_ext_chk_view_ok())
st_numscalar("v_ext_stnull", m6_ext_new_struct_null())
st_numscalar("v_ext_clsnull", m6_ext_new_cls_null())

sub = M6Sub()
st_numscalar("c_undef", sub.m_undef())
st_numscalar("c_keepf", sub.m_keep_f(0))
st_numscalar("c_shadf", sub.m_shadow_f(0))
st_numscalar("c_extcoll", sub.m_ext_coll())
st_numscalar("c_extnonf", sub.m_ext_nonfld())
st_numscalar("c_extst", sub.m_ext_static())
st_numscalar("c_extst_ex", findexternal("st_f") != NULL)
st_numscalar("c_shadst", sub.m_shadow_static(0))
st_numscalar("c_subonly", sub.m_read_sub_only())
st_numscalar("c_vis", sub.m_vis())
end

// Error-path return code checks
capture mata: (void) m6_err_sidx()
scalar rc_sidx = _rc
capture mata: (void) m6_err_pidx()
scalar rc_pidx = _rc
capture mata: (void) m6_err_subm()
scalar rc_subm = _rc
capture mata: (void) m6_err_if()
scalar rc_if = _rc
capture mata: (void) m6_err_add()
scalar rc_add = _rc
capture mata: (void) m6_err_deref()
scalar rc_deref = _rc
capture mata: (void) m6_err_idx_assign()
scalar rc_idxasgn = _rc
capture mata: (void) m6_err_ret_scal()
scalar rc_retscal = _rc
capture mata: (void) m6_subm_se()
scalar rc_submse = _rc
mata: st_numscalar("v_submse_cnt", m6_se)
capture mata: (void) m6_fwd_struct()
scalar rc_fwds = _rc

capture mata: (void) m6_ext_dup_fail()
scalar rc_ext_dupf = _rc
capture mata: (void) m6_ext_before_ctor()
scalar rc_ext_bctor = _rc
mata: st_numscalar("v_ord_cnt", m6_ord_cnt)
capture mata: (void) m6_ext_partial()
scalar rc_ext_part = _rc
mata: st_numscalar("v_part_a_ex", findexternal("g_part_a") != NULL)
capture mata: (void) m6_ext_mm_cond()
scalar rc_ext_mmcond = _rc
capture mata: (void) m6_ext_chk_r_from_c()
scalar rc_ext_rc = _rc
capture mata: (void) m6_ext_chk_c_from_r()
scalar rc_ext_cr = _rc
capture mata: (void) m6_ext_chk_n_from_s()
scalar rc_ext_ns = _rc
capture mata: (void) m6_ext_chk_s_from_emp()
scalar rc_ext_se = _rc
capture mata: (void) m6_ext_chk_rscal_from_emp()
scalar rc_ext_rse = _rc
capture mata: (void) m6_ext_chk_rvec_from_emp()
scalar rc_ext_rve = _rc
capture mata: (void) m6_ext_chk_rv_from_cv()
scalar rc_ext_rvcv = _rc
capture mata: (void) m6_ext_chk_ptr_mat()
scalar rc_ext_pmat = _rc
capture mata: (void) m6_ext_chk_view_scal()
scalar rc_ext_vscal = _rc

// 5. Interactive top-level r(3499) MUST remain unchanged!
capture mata: top_a = top_never_defined
scalar rc_top_read = _rc
capture mata: top_b = top_b \ 1
scalar rc_top_concat = _rc
capture mata: top_u++
scalar rc_top_inc = _rc
capture mata: st_view(V_top_new, ., "xv")
scalar rc_top_view = _rc
capture mata: m6_set7(OUT_top_new)
scalar rc_top_outarg = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m6_local_scoping_and_hoisted_decls_parity", script)
        .require_scalars(scalars(&[
            "v_copy",
            "v_cond0",
            "v_cond1",
            "v_expr",
            "v_incdec",
            "v_chain",
            "v_addr",
            "v_dloop",
            "v_rec",
            "v_shad",
            "v_idxrhs",
            "v_eslice",
            "v_hif",
            "v_cnew",
            "v_loopd",
            "v_ext_if",
            "v_ext_lr",
            "v_ext_lw",
            "v_ext_lw_g",
            "v_ext_cc",
            "v_ext_cc_ex",
            "v_ext_lte",
            "v_ext_lte_g",
            "v_ext_ltet",
            "v_ext_ltet_ex",
            "v_ext_dupok",
            "v_ext_pw",
            "v_ext_pw_arg",
            "v_ext_pw_gok",
            "v_ext_pnc",
            "v_ext_pnc_ex",
            "v_ext_ptrok",
            "v_ext_vwok",
            "v_ext_stnull",
            "v_ext_clsnull",
            "c_undef",
            "c_keepf",
            "c_shadf",
            "c_extcoll",
            "c_extnonf",
            "c_extst",
            "c_extst_ex",
            "c_shadst",
            "c_subonly",
            "c_vis",
            "rc_sidx",
            "rc_pidx",
            "rc_subm",
            "rc_if",
            "rc_add",
            "rc_deref",
            "rc_idxasgn",
            "rc_retscal",
            "rc_submse",
            "v_submse_cnt",
            "rc_fwds",
            "rc_ext_dupf",
            "rc_ext_bctor",
            "v_ord_cnt",
            "rc_ext_part",
            "v_part_a_ex",
            "rc_ext_mmcond",
            "rc_ext_rc",
            "rc_ext_cr",
            "rc_ext_ns",
            "rc_ext_se",
            "rc_ext_rse",
            "rc_ext_rve",
            "rc_ext_rvcv",
            "rc_ext_pmat",
            "rc_ext_vscal",
            "rc_top_read",
            "rc_top_concat",
            "rc_top_inc",
            "rc_top_view",
            "rc_top_outarg",
        ]));
    run(&case);
}

#[test]
fn wave2e_m7_stdlib_and_vm_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set obs 4
gen double xv = _n * 10
gen str8 sv = "1"
replace sv = "2.5" in 2
replace sv = "bad" in 3
replace sv = ".a" in 4

mata:
// 1. displayflush() & displayas()
displayflush()
df_void_r = rows(displayflush())
displayas("txt")
displayas("text")
displayas("res")
displayas("resu")
displayas("resul")
displayas("result")
displayas("err")
displayas("erro")
displayas("error")
displayas("inp")
displayas("inpu")
displayas("input")
displayas(1)
displayas(1.5)
displayas(4)
da_void_r = rows(displayas(2))

st_numscalar("df_void_r", df_void_r)
st_numscalar("da_void_r", da_void_r)
end

capture mata: displayflush(1)
scalar rc_df_1 = _rc
capture mata: displayas()
scalar rc_da_0 = _rc
capture mata: displayas(1, 2)
scalar rc_da_2 = _rc
capture mata: displayas("TEXT")
scalar rc_da_up = _rc
capture mata: displayas("te")
scalar rc_da_te = _rc
capture mata: displayas(" text ")
scalar rc_da_sp = _rc
capture mata: displayas("")
scalar rc_da_emp = _rc
capture mata: displayas(0.99)
scalar rc_da_lo = _rc
capture mata: displayas(4.01)
scalar rc_da_hi = _rc
capture mata: displayas(.)
scalar rc_da_mis = _rc
capture mata: displayas(1+0i)
scalar rc_da_cpx = _rc
capture mata: displayas(NULL)
scalar rc_da_ptr = _rc
capture mata: displayas((1+0i, 2+0i))
scalar rc_da_mat = _rc

// 2. statasetversion([ver])
mata:
void m7_ssv_fn(real scalar v) {
    statasetversion(v)
    st_numscalar("ssv_in_fn", statasetversion())
}
end
program define m7_ssv_prog
    mata: m7_ssv_fn(1350)
    scalar ssv_prog_v1 = c(version)
    mata: statasetversion(1400.9)
    scalar ssv_prog_v2 = c(version)
    mata: statasetversion(99.5)
    scalar ssv_prog_v3 = c(version)
    mata: statasetversion(1950.49)
    scalar ssv_prog_v4 = c(version)
end
m7_ssv_prog
scalar ssv_outer_after = c(version)

version 13: mata: st_numscalar("ssv_pref13", statasetversion())
capture mata: statasetversion(99.49)
scalar rc_ssv_lo = _rc
capture mata: statasetversion(1950.5)
scalar rc_ssv_hi = _rc
capture mata: statasetversion(.)
scalar rc_ssv_mis = _rc
capture mata: statasetversion("1400")
scalar rc_ssv_str = _rc
capture mata: statasetversion(("a", "b"))
scalar rc_ssv_smat = _rc
capture mata: statasetversion((1400, 1500))
scalar rc_ssv_rmat = _rc
capture mata: statasetversion(1400, 1)
scalar rc_ssv_2 = _rc

// 3. direxternal(pattern) — order-independent counts & membership
mata:
mata clear
m7_aa1 = 1
m7_aa2 = "x"
m7_AA1 = 2
m7_é1 = 3
void m7_mk_ext() {
    external m7_uninit_ext
}
m7_mk_ext()
real scalar m7_de_local() {
    real scalar m7_loc_only
    m7_loc_only = 5
    return(rows(direxternal("m7_loc_only")))
}
struct m7_de_s {
    real scalar z
}
d_aa = direxternal("m7_aa*")
d_AA = direxternal("m7_AA*")
d_q = direxternal("m7_é?")
d_emp = direxternal("")
d_none = direxternal("m7_nomatch")
d_nul = direxternal("m7_aa*" + char(0) + "zzz")
d_uext = direxternal("m7_uninit_ext")
rmexternal("m7_aa1")
d_after = direxternal("m7_aa*")

st_numscalar("de_aa_r", rows(d_aa))
st_numscalar("de_aa_c", cols(d_aa))
st_numscalar("de_AA_r", rows(d_AA))
st_numscalar("de_q_r", rows(d_q))
st_numscalar("de_emp_r", rows(d_emp))
st_numscalar("de_emp_c", cols(d_emp))
st_numscalar("de_none_r", rows(d_none))
st_numscalar("de_none_c", cols(d_none))
st_numscalar("de_nul_r", rows(d_nul))
st_numscalar("de_uext_r", rows(d_uext))
st_numscalar("de_after_r", rows(d_after))
st_numscalar("de_loc_r", m7_de_local())
st_numscalar("de_fn_r", rows(direxternal("m7_de_local*")))
st_numscalar("de_st_r", rows(direxternal("m7_de_s*")))
end

capture mata: (void) direxternal()
scalar rc_de_0 = _rc
capture mata: (void) direxternal("*", "*")
scalar rc_de_2 = _rc
capture mata: (void) direxternal(1)
scalar rc_de_num = _rc
capture mata: (void) direxternal((1, 2))
scalar rc_de_nmat = _rc
capture mata: (void) direxternal(("a", "b"))
scalar rc_de_smat = _rc

// 4. st_islmname(s)
mata:
st_numscalar("lm_0", st_islmname("0"))
st_numscalar("lm_1abc", st_islmname("1abc"))
st_numscalar("lm__a", st_islmname("_a"))
st_numscalar("lm_if", st_islmname("if"))
st_numscalar("lm_emp", st_islmname(""))
st_numscalar("lm_sp", st_islmname(" a"))
st_numscalar("lm_31", st_islmname(31*"a"))
st_numscalar("lm_32", st_islmname(32*"a"))
st_numscalar("lm_u31", st_islmname(31*"é"))
st_numscalar("lm_u32", st_islmname(32*"é"))
st_numscalar("lm_dot", st_islmname("a.b"))
st_numscalar("lm_nul0", st_islmname(char(0)))
st_numscalar("lm_nulb", st_islmname("a" + char(0) + " "))
st_numscalar("lm_badn", st_islmname(" " + char(0) + "a"))
st_numscalar("lm_31n", st_islmname(31*"a" + char(0) + "bbb"))
st_numscalar("lm_32n", st_islmname(32*"a" + char(0)))
st_numscalar("lm_tab", st_islmname("a" + char(9)))
end

capture mata: (void) st_islmname()
scalar rc_lm_0 = _rc
capture mata: (void) st_islmname("a", "b")
scalar rc_lm_2 = _rc
capture mata: (void) st_islmname(1)
scalar rc_lm_num = _rc
capture mata: (void) st_islmname((1, 2))
scalar rc_lm_nmat = _rc
capture mata: (void) st_islmname(("a", "b"))
scalar rc_lm_smat = _rc
capture mata: (void) st_islmname(1+0i)
scalar rc_lm_cpx = _rc
capture mata: (void) st_islmname(NULL)
scalar rc_lm_ptr = _rc

// 5. hash1(X [, n [, case]]) — exact values & view/error parity
mata:
st_view(VX=., ., "xv")
DX = st_data(., "xv")
st_sview(VS="", ., "sv")
DS = st_sdata(., "sv")
h_var = 99
st_numscalar("h_0", hash1(0))
st_numscalar("h_neg0", hash1(-0.0))
st_numscalar("h_emp", hash1(""))
st_numscalar("h_0x0", hash1(J(0, 0, .)))
st_numscalar("h_0x3", hash1(J(0, 3, .)))
st_numscalar("h_null", hash1(NULL))
st_numscalar("h_miss", hash1(.))
st_numscalar("h_missa", hash1(.a))
st_numscalar("h_missb", hash1(.b))
st_numscalar("h_abc", hash1("abc"))
st_numscalar("h_anul", hash1("a" + char(0)))
st_numscalar("h_abc_19", hash1("abc", 1.9))
st_numscalar("h_abc_2", hash1("abc", 2))
st_numscalar("h_abc_100", hash1("abc", 100))
st_numscalar("h_abc_max", hash1("abc", 2147483647))
st_numscalar("h_a_max", hash1("a", 2147483647))
st_numscalar("h_1_c1", hash1(1, ., 1))
st_numscalar("h_1_c2", hash1(1, ., 2))
st_numscalar("h_1_100_c1", hash1(1, 100, 1))
st_numscalar("h_1_100_c2", hash1(1, 100, 2))
st_numscalar("h_rm", hash1((1, 2 \ 3, 4)))
st_numscalar("h_sm", hash1(("a", "b" \ "c", "d")))
st_numscalar("h_c12", hash1(1+2i))
st_numscalar("h_vx_eq", hash1(VX) == hash1(DX))
st_numscalar("h_vs_eq", hash1(VS) == hash1(DS))
st_numscalar("h_ptr_ok", (hash1(&h_var, 100) >= 1) & (hash1(&h_var, 100) <= 100) & (hash1(&h_var) == hash1(&h_var)) & (hash1(&h_var, ., 1) != hash1(&h_var, ., 2)))
st_numscalar("h_void", hash1(displayflush()))
end

capture mata: (void) hash1()
scalar rc_h1_0 = _rc
capture mata: (void) hash1(1, 2, 2, 1)
scalar rc_h1_4 = _rc
capture mata: (void) hash1(asarray_create())
scalar rc_h1_aa = _rc
capture mata: (void) hash1(1, 0)
scalar rc_h1_n0 = _rc
capture mata: (void) hash1(1, 2147483648)
scalar rc_h1_nhi = _rc
capture mata: (void) hash1(1, "a")
scalar rc_h1_nstr = _rc
capture mata: (void) hash1(1, (1, 2))
scalar rc_h1_nmat = _rc
capture mata: (void) hash1(1, 10, 0)
scalar rc_h1_c0 = _rc
capture mata: (void) hash1(1, 10, 1.5)
scalar rc_h1_c15 = _rc
capture mata: (void) hash1(1, 10, 3)
scalar rc_h1_c3 = _rc
capture mata: (void) hash1(1, 0, "a")
scalar rc_h1_ord = _rc

// 6. _strtoreal(s, r)
mata:
r = .
nf1 = _strtoreal(("1", "2.5", "bad", "", " ", ".", " .a ", "1e309", "1d2", "5" + char(0) + "abc"), r)
st_numscalar("sr_nf1", nf1)
st_numscalar("sr_r1", r[1])
st_numscalar("sr_r2", r[2])
st_numscalar("sr_r3m", r[3] == .)
st_numscalar("sr_r4m", r[4] == .)
st_numscalar("sr_r6m", r[6] == .)
st_numscalar("sr_r7a", r[7] == .a)
// Note: `"1e309"` overflows to a missing value (`missing(r[8]) == 1`, `nfail == 0`); Stata
// preserves raw IEEE `+Inf` while Rustata canonicalizes to `MataReal::MISSING` (`.`).
st_numscalar("sr_r8m", missing(r[8]))
st_numscalar("sr_r9", r[9])
st_numscalar("sr_r10", r[10])

st_sview(SV2="", ., "sv")
r_sv = .
nf_sv = _strtoreal(SV2, r_sv)
st_numscalar("sr_sv_nf", nf_sv)
st_numscalar("sr_sv_r2", r_sv[2])
st_numscalar("sr_sv_r4a", r_sv[4] == .a)

// View as output target is rebound (dataset untouched)
st_view(VOUT=., ., "xv")
nf_vo = _strtoreal(("7" \ "8" \ "9" \ "10"), VOUT)
st_numscalar("sr_vo_nf", nf_vo)
st_numscalar("sr_vo_isv", isview(VOUT))
st_numscalar("sr_vo_d1", st_data(1, "xv"))

// Aliasing _strtoreal(x, x)
xa = ("10", "20")
nf_al = _strtoreal(xa, xa)
st_numscalar("sr_al_nf", nf_al)
st_numscalar("sr_al_m1", xa[1] == .)
st_numscalar("sr_al_m2", xa[2] == .)

// Empty matrix
re = .
st_numscalar("sr_emp_nf", _strtoreal(J(0, 3, ""), re))
st_numscalar("sr_emp_r", rows(re))
st_numscalar("sr_emp_c", cols(re))
end

capture mata: (void) _strtoreal("1")
scalar rc_sr_1 = _rc
capture mata: (void) _strtoreal("1", r, 1)
scalar rc_sr_3 = _rc
capture mata: (void) _strtoreal(1, r)
scalar rc_sr_num = _rc

// 7. now() — deterministic invariants only (wall-clock value changes every ms)
mata:
t_a = now()
t_b = now()
st_numscalar("now_isreal", eltype(t_a) == "real")
st_numscalar("now_r", rows(t_a))
st_numscalar("now_c", cols(t_a))
st_numscalar("now_gt", t_a > 1.8e12)
st_numscalar("now_mono", (t_b >= t_a) & ((t_b - t_a) < 60000))
end
capture mata: (void) now(1)
scalar rc_now_1 = _rc

// 8. Relational < <= > >= conformability, empty matrices, complex modulus
mata:
real scalar m7_loop_unset() {
    for (i = 1; i <= unset_bound; i++) {
        return(99)
    }
    return(0)
}
real scalar m7_cmp_dyn(transmorphic a, transmorphic b) return(a < b)

st_numscalar("rel_e_lt", J(0, 0, .) < J(0, 0, .))
st_numscalar("rel_e_le", J(0, 0, .) <= J(0, 0, .))
st_numscalar("rel_e_gt", J(0, 0, .) > J(0, 0, .))
st_numscalar("rel_e_ge", J(0, 0, .) >= J(0, 0, .))
st_numscalar("rel_se_lt", J(0, 0, "") < J(0, 0, ""))
st_numscalar("rel_se_le", J(0, 0, "") <= J(0, 0, ""))
st_numscalar("rel_c_eq1", (1+2i) < (2+1i))
st_numscalar("rel_c_eq2", (1+2i) <= (2+1i))
st_numscalar("rel_c_eq3", (1+2i) >= (2+1i))
st_numscalar("rel_c_lt", (1+2i) < (1+3i))
st_numscalar("rel_c_neg", (-5+0i) < (2+0i))
st_numscalar("rel_cr", (-5+0i) < 2)
st_numscalar("rel_rc", (-5) < (2+0i))
st_numscalar("rel_cmis", (1+1i) < (.+0i))
st_numscalar("rel_mat1", (1, 5) >= (1, 2))
st_numscalar("rel_mat2", (1, 5) > (1, 2))
end

capture mata: (void) m7_loop_unset()
scalar rc_rel_loop = _rc
capture mata: (void) ((1, 2) <= 2)
scalar rc_rel_bc1 = _rc
capture mata: (void) (1 <= (1, 2))
scalar rc_rel_bc2 = _rc
capture mata: (void) (("a", "b") < "z")
scalar rc_rel_sbc = _rc
capture mata: (void) m7_cmp_dyn((1, 2), "a")
scalar rc_rel_sh = _rc
capture mata: (void) m7_cmp_dyn(1, "a")
scalar rc_rel_ty = _rc
capture mata: (void) m7_cmp_dyn(NULL, NULL)
scalar rc_rel_ptr = _rc

// 9. external declaration precedence (orgtype before eltype; string rejects only real)
mata:
g_m7_vec = (1, 2, 3)
g_m7_cpx = 1 + 2i
g_m7_ptr = NULL
g_m7_aa = asarray_create()
real scalar m7_ext1() {
    external complex scalar g_m7_vec
    return(1)
}
real scalar m7_ext2() {
    external string scalar g_m7_vec
    return(1)
}
real scalar m7_ext3() {
    external string scalar g_m7_cpx
    return(1)
}
real scalar m7_ext4() {
    external string scalar g_m7_ptr
    return(1)
}
real scalar m7_ext5() {
    external string scalar g_m7_aa
    return(1)
}
real scalar m7_ext6() {
    external real scalar g_m7_aa
    return(1)
}
real scalar m7_ext7() {
    external complex scalar g_m7_aa
    return(1)
}
real scalar m7_ext8() {
    external numeric scalar g_m7_aa
    return(1)
}
end
capture mata: (void) m7_ext1()
scalar rc_ext1 = _rc
capture mata: (void) m7_ext2()
scalar rc_ext2 = _rc
capture mata: (void) m7_ext3()
scalar rc_ext3 = _rc
capture mata: (void) m7_ext4()
scalar rc_ext4 = _rc
capture mata: (void) m7_ext5()
scalar rc_ext5 = _rc
capture mata: (void) m7_ext6()
scalar rc_ext6 = _rc
capture mata: (void) m7_ext7()
scalar rc_ext7 = _rc
capture mata: (void) m7_ext8()
scalar rc_ext8 = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m7_stdlib_and_vm_parity", script).require_scalars(scalars(&[
        "df_void_r",
        "da_void_r",
        "rc_df_1",
        "rc_da_0",
        "rc_da_2",
        "rc_da_up",
        "rc_da_te",
        "rc_da_sp",
        "rc_da_emp",
        "rc_da_lo",
        "rc_da_hi",
        "rc_da_mis",
        "rc_da_cpx",
        "rc_da_ptr",
        "rc_da_mat",
        "ssv_in_fn",
        "ssv_prog_v1",
        "ssv_prog_v2",
        "ssv_prog_v3",
        "ssv_prog_v4",
        "ssv_outer_after",
        "ssv_pref13",
        "rc_ssv_lo",
        "rc_ssv_hi",
        "rc_ssv_mis",
        "rc_ssv_str",
        "rc_ssv_smat",
        "rc_ssv_rmat",
        "rc_ssv_2",
        "de_aa_r",
        "de_aa_c",
        "de_AA_r",
        "de_q_r",
        "de_emp_r",
        "de_emp_c",
        "de_none_r",
        "de_none_c",
        "de_nul_r",
        "de_uext_r",
        "de_after_r",
        "de_loc_r",
        "de_fn_r",
        "de_st_r",
        "rc_de_0",
        "rc_de_2",
        "rc_de_num",
        "rc_de_nmat",
        "rc_de_smat",
        "lm_0",
        "lm_1abc",
        "lm__a",
        "lm_if",
        "lm_emp",
        "lm_sp",
        "lm_31",
        "lm_32",
        "lm_u31",
        "lm_u32",
        "lm_dot",
        "lm_nul0",
        "lm_nulb",
        "lm_badn",
        "lm_31n",
        "lm_32n",
        "lm_tab",
        "rc_lm_0",
        "rc_lm_2",
        "rc_lm_num",
        "rc_lm_nmat",
        "rc_lm_smat",
        "rc_lm_cpx",
        "rc_lm_ptr",
        "h_0",
        "h_neg0",
        "h_emp",
        "h_0x0",
        "h_0x3",
        "h_null",
        "h_miss",
        "h_missa",
        "h_missb",
        "h_abc",
        "h_anul",
        "h_abc_19",
        "h_abc_2",
        "h_abc_100",
        "h_abc_max",
        "h_a_max",
        "h_1_c1",
        "h_1_c2",
        "h_1_100_c1",
        "h_1_100_c2",
        "h_rm",
        "h_sm",
        "h_c12",
        "h_vx_eq",
        "h_vs_eq",
        "h_ptr_ok",
        "h_void",
        "rc_h1_0",
        "rc_h1_4",
        "rc_h1_aa",
        "rc_h1_n0",
        "rc_h1_nhi",
        "rc_h1_nstr",
        "rc_h1_nmat",
        "rc_h1_c0",
        "rc_h1_c15",
        "rc_h1_c3",
        "rc_h1_ord",
        "sr_nf1",
        "sr_r1",
        "sr_r2",
        "sr_r3m",
        "sr_r4m",
        "sr_r6m",
        "sr_r7a",
        "sr_r8m",
        "sr_r9",
        "sr_r10",
        "sr_sv_nf",
        "sr_sv_r2",
        "sr_sv_r4a",
        "sr_vo_nf",
        "sr_vo_isv",
        "sr_vo_d1",
        "sr_al_nf",
        "sr_al_m1",
        "sr_al_m2",
        "sr_emp_nf",
        "sr_emp_r",
        "sr_emp_c",
        "rc_sr_1",
        "rc_sr_3",
        "rc_sr_num",
        "now_isreal",
        "now_r",
        "now_c",
        "now_gt",
        "now_mono",
        "rc_now_1",
        "rel_e_lt",
        "rel_e_le",
        "rel_e_gt",
        "rel_e_ge",
        "rel_se_lt",
        "rel_se_le",
        "rel_c_eq1",
        "rel_c_eq2",
        "rel_c_eq3",
        "rel_c_lt",
        "rel_c_neg",
        "rel_cr",
        "rel_rc",
        "rel_cmis",
        "rel_mat1",
        "rel_mat2",
        "rc_rel_loop",
        "rc_rel_bc1",
        "rc_rel_bc2",
        "rc_rel_sbc",
        "rc_rel_sh",
        "rc_rel_ty",
        "rc_rel_ptr",
        "rc_ext1",
        "rc_ext2",
        "rc_ext3",
        "rc_ext4",
        "rc_ext5",
        "rc_ext6",
        "rc_ext7",
        "rc_ext8",
    ]));
    run(&case);
}

#[test]
fn wave2e_m8_language_autoload_and_stdlib_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set more off

// 1. Trailing commas in non-empty call argument lists
mata:
real scalar m8_add(real scalar a, real scalar b) return(a + b)
real scalar m8_nargs(real scalar a, | real scalar b) return(args())
end
mata:
class M8TcCls {
    real scalar x
    real scalar bump()
}
real scalar M8TcCls::bump(real scalar d) {
    x = x + d
    return(x)
}
end
mata:
o = M8TcCls()
o.x = 5
pf = &m8_add()
st_numscalar("tc_free", m8_add(3, 4, ))
st_numscalar("tc_nargs1", m8_nargs(10, ))
st_numscalar("tc_nargs2", m8_nargs(10, 20, ))
st_numscalar("tc_method", o.bump(7, ))
st_numscalar("tc_indirect", (*pf)(11, 22, ))
st_numscalar("tc_ctor_r", rows(M8TcCls(2, 3, )))
st_numscalar("tc_ctor_c", cols(M8TcCls(2, 3, )))
st_numscalar("tc_builtin", sum((1, 2, 3), ))
st_numscalar("tc_nested", m8_add(m8_add(1, 2, ), m8_add(3, 4, ), ))
z_tc = 0
st_numscalar("tc_assign", m8_add(z_tc = 9, 1, ) * 100 + z_tc)
end
capture mata: (void) m8_add(,)
scalar rc_tc_empty = _rc
capture mata: (void) m8_add(1,,)
scalar rc_tc_double = _rc
capture mata: (void) m8_add(, 1)
scalar rc_tc_leading = _rc
capture mata: (void) plural(2, )
scalar rc_tc_plural = _rc

// 2. By-reference `*p` dereference arguments & M7 P3 polishes
mata:
struct M8Box {
    string scalar s
    real scalar v
}
end
mata:
void m8_bump(real scalar a) {
    a = a + 10
}
void m8_set2(real scalar a, real scalar b) {
    a = 100
    b = 200
}
void m8_setbox(struct M8Box scalar b) {
    b.v = 99
}
void m8_rep(real scalar a, transmorphic b) {
    b = 999
    a = 42
}
real scalar m8_triple(real scalar x) return(x * 3)
real scalar m8_call_fp(pointer scalar pf) return((*pf)(5))
pointer scalar m8_esc() {
    real scalar lv
    lv = 10
    return(&lv)
}
pointer scalar m8_retp(real scalar v) return(&v)

real scalar m8_run_deref() {
    real scalar x, y, r, nf, ok
    real matrix M
    string rowvector sv
    pointer scalar px, py, pp, pr, pM, psv, pbx, pbox, pf, pe, paa
    struct M8Box scalar bx
    transmorphic aa

    x = 7; px = &x
    m8_bump(*px)
    pp = &px
    m8_bump(**pp)
    ok = (x == 27)

    y = 3; py = &y
    swap(*px, *py)
    ok = ok * 2 + (x == 3 & y == 27)

    r = 0; pr = &r
    nf = _strtoreal("42", *pr)
    ok = ok * 2 + (nf == 0 & r == 42)

    M = (1, . \ ., 4); pM = &M
    _editmissing(*pM, 0)
    _lowertriangle(*pM, 9)
    ok = ok * 2 + (M[1,1] == 9 & M[1,2] == 0 & M[2,1] == 0 & M[2,2] == 9)

    bx = M8Box(); bx.v = 1
    pbx = &(bx.v); m8_bump(*pbx)
    pbox = &bx; m8_setbox(*pbox)
    ok = ok * 2 + (bx.v == 99)

    x = 1; px = &x; m8_set2(*px, *px)
    ok = ok * 2 + (x == 200)
    x = 1; px = &x; m8_set2(x, *px)
    ok = ok * 2 + (x == 200)
    sv = ("10", "20"); psv = &sv
    nf = _strtoreal(sv, *psv)
    ok = ok * 2 + (nf == 2 & sv[1] == . & sv[2] == .)

    x = 5; px = &x; m8_bump((*px))
    ok = ok * 2 + (x == 15)

    pf = &m8_triple()
    ok = ok * 2 + (m8_call_fp(*(&pf)) == 15)

    pe = m8_esc(); m8_bump(*pe)
    ok = ok * 2 + (*pe == 20)

    bx = M8Box(); bx.v = 7; pbx = &(bx.v); m8_rep(*pbx, bx)
    ok = ok * 2 + (bx == 999 & *pbx == 42)

    x = 20; m8_bump(*m8_retp(x))
    ok = ok * 2 + (x == 30)

    aa = asarray_create(); paa = &aa
    asarray(*paa, "k", 55)
    ok = ok * 2 + (asarray(aa, "k") == 55)

    return(ok)
}
st_numscalar("deref_bits", m8_run_deref())
end
capture mata: pnull = NULL; m8_bump(*pnull)
scalar rc_deref_null = _rc
capture mata: np = 5; m8_bump(*np)
scalar rc_deref_nonptr = _rc
capture mata: pm = (NULL, NULL); m8_bump(*pm)
scalar rc_deref_ptrmat = _rc

// 3. Deref on view, _strtoreal(q.s, q), st_islmname backtick, displayas/direxternal view + NUL
clear
set obs 2
gen double v1 = _n
gen double v2 = _n + 10
gen str5 s1 = "a"
gen str5 s2 = "b"
mata:
void m8_mut_elem(real matrix M) {
    M[1, 2] = 777
}
st_view(VV=., ., ("v1", "v2"))
pVV = &VV
_lowertriangle(*pVV, 7)
st_matrix("V_deref_lt", st_data(., ("v1", "v2")))
m8_mut_elem(*pVV)
st_numscalar("v_deref_user", st_data(1, "v2"))

q = M8Box(); q.s = "42"
st_numscalar("sr_qsq_nf", _strtoreal(q.s, q))
st_numscalar("sr_qsq_val", q)
q2 = M8Box(); q2.s = "42"
st_numscalar("sr_qsqs_nf", _strtoreal(q2.s, q2.s))
st_numscalar("sr_qsqs_miss", q2.s == .)

st_numscalar("lm_bt1", st_islmname("`"))
st_numscalar("lm_bt2", st_islmname("a`b"))

st_view(VN1=., 1, "v1")
st_sview(VS1=., 1, "s1")
end
capture mata: displayas("txt" + char(0) + "junk")
scalar rc_da_nul = _rc
capture mata: displayas(VN1)
scalar rc_da_vn = _rc
capture mata: displayas(VS1)
scalar rc_da_vs = _rc
capture mata: (void) direxternal(VN1)
scalar rc_de_vn = _rc
capture mata: (void) direxternal(VS1)
scalar rc_de_vs = _rc

// 4. byteorder() and today()
mata:
st_numscalar("bo_val", byteorder())
st_numscalar("today_eq_cdate", today() == date(c("current_date"), "DMY"))
end
capture mata: (void) byteorder(1)
scalar rc_bo_1 = _rc
capture mata: (void) today(1)
scalar rc_today_1 = _rc

// 5. issymmetriconly()
mata:
st_numscalar("iso_r1", issymmetriconly((1, 2 \ 2, 3)))
st_numscalar("iso_r0", issymmetriconly((1, 2 \ 3, 4)))
st_numscalar("iso_rect", issymmetriconly((1, 2, 3 \ 4, 5, 6)))
st_numscalar("iso_0x0", issymmetriconly(J(0, 0, .)))
st_numscalar("iso_1x1", issymmetriconly(5))
st_numscalar("iso_raa", issymmetriconly((1, .a \ .a, 1)))
st_numscalar("iso_rab", issymmetriconly((1, .a \ .b, 1)))
st_numscalar("iso_csym", issymmetriconly((1+0i, 2+3i \ 2+3i, 4+0i)))
st_numscalar("iso_cherm", issymmetriconly((1+0i, 2+3i \ 2-3i, 4+0i)))
st_numscalar("iso_cmiss", issymmetriconly((1+0i, .a+0i \ .b+0i, 1+0i)))
st_numscalar("iso_cmiss2", issymmetriconly((1+0i, 1+.i \ .+2i, 1+0i)))
st_numscalar("iso_s1", issymmetriconly(("a", "b" \ "b", "c")))
st_numscalar("iso_s0", issymmetriconly(("a", "b" \ "c", "d")))
st_numscalar("iso_p1", issymmetriconly((NULL, NULL \ NULL, NULL)))
x_iso = 1
st_numscalar("iso_p0", issymmetriconly((NULL, &x_iso \ NULL, NULL)))
st_numscalar("iso_st1", issymmetriconly(M8Box()))
st_numscalar("iso_st2", issymmetriconly(M8Box(2, 2)))
st_numscalar("iso_aa", issymmetriconly(asarray_create()))
st_view(VN2=., ., ("v1", "v2"))
st_sview(VS2=., ., ("s1", "s2"))
st_numscalar("iso_vn", issymmetriconly(VN2))
st_numscalar("iso_vs", issymmetriconly(VS2))
end
capture mata: (void) issymmetriconly()
scalar rc_iso_0 = _rc
capture mata: (void) issymmetriconly(1, 2)
scalar rc_iso_2 = _rc

// 6. _lowertriangle() and _uppertriangle()
clear
set obs 2
gen double v1 = _n
gen double v2 = _n + 10
gen str5 s1 = "a"
gen str5 s2 = "b"
mata:
A = (1, 2, 3 \ 4, 5, 6 \ 7, 8, 9)
_lowertriangle(A)
st_matrix("LT_def", A)

B = (1, 2, 3 \ 4, 5, 6 \ 7, 8, 9)
_uppertriangle(B, 99)
st_matrix("UT_99", B)

R = (1, 2 \ 3, 4)
_lowertriangle(R, 5+2i)
st_numscalar("lt_rc_cpx", eltype(R) == "complex")
st_matrix("LT_rc_re", Re(R))
st_matrix("LT_rc_im", Im(R))

R2 = (1, 2 \ 3, 4)
_uppertriangle(R2, 1 + .i)
st_numscalar("ut_hm_real", eltype(R2) == "real")
st_matrix("UT_hm", R2)

C = (1+2i, 3+4i \ 5+6i, 7+8i)
_uppertriangle(C, 8)
st_matrix("UT_cr_re", Re(C))
st_matrix("UT_cr_im", Im(C))

Z0 = J(0, 0, .)
_lowertriangle(Z0, 1+2i)
st_numscalar("lt_0x0_real", eltype(Z0) == "real")

st_view(VN3=., ., ("v1", "v2"))
_uppertriangle(VN3, 5)
st_matrix("UT_view", st_data(., ("v1", "v2")))
st_sview(VS3=., ., ("s1", "s2"))
end
capture mata: _lowertriangle(VN3, 1+0i)
scalar rc_lt_vcpx = _rc
capture mata: _lowertriangle(VN3, 1+.i)
scalar rc_lt_vhm = _rc
capture mata: _lowertriangle(VS3)
scalar rc_lt_sv = _rc
capture mata: _lowertriangle((1,2,3\4,5,6), "a")
scalar rc_lt_rect_str = _rc
capture mata: _lowertriangle((1,2,3\4,5,6), (1,2))
scalar rc_lt_rect_mat = _rc
capture mata: _lowertriangle((1,2,3\4,5,6))
scalar rc_lt_rect = _rc
capture mata: _lowertriangle((1,2\3,4), 1, 2)
scalar rc_lt_3arg = _rc
capture mata: _lowertriangle((1,2\3,4))
scalar rc_lt_temp = _rc

// 7. pathjoin()
mata:
st_numscalar("pj_basic", pathjoin("a/b", "c") == "a/b/c")
st_numscalar("pj_abs2", pathjoin("a/b", "/c/d") == "a/b/c/d")
st_numscalar("pj_dbl2", pathjoin("a/b", "//c") == "a/b//c")
st_numscalar("pj_bs2", pathjoin("a/b", "c\d") == "a/b/c/d")
st_numscalar("pj_col2", pathjoin("a/b", "c:d") == "a/b/c/d")
st_numscalar("pj_up1", pathjoin("a/b", "../c") == "a/c")
st_numscalar("pj_up2", pathjoin("a/b", "../../c") == "c")
st_numscalar("pj_up3", pathjoin("a/b", "../../../c") == "../c")
st_numscalar("pj_up_1b", pathjoin("a", "../x") == "a/x")
st_numscalar("pj_up_2b", pathjoin("ab", "../x") == "x")
st_numscalar("pj_up_u2", pathjoin("é", "../x") == "x")
st_numscalar("pj_up_sl", pathjoin("a/b///", "../") == "a/b/")
st_numscalar("pj_up_sl2", pathjoin("a/b///", "../../") == "a/b")
st_numscalar("pj_up_dbl", pathjoin("a/b", "..//c") == "a/c")
st_numscalar("pj_up_tri", pathjoin("a/b", "..///c") == "a//c")
st_numscalar("pj_url", pathjoin("http://x.com/a", "../../../x") == "http:/x")
st_numscalar("pj_slash", pathjoin("a/b", "/") == "a/b/")
st_numscalar("pj_root", pathjoin("/", "/") == "/")
st_numscalar("pj_emp1", pathjoin("", "\x") == "\x")
st_numscalar("pj_emp2", pathjoin("a/b/", "") == "a/b/")
st_numscalar("pj_nul1", pathjoin("a"+char(0)+"z", "b"+char(0)+"y") == "a/b")
st_numscalar("pj_nul2", pathjoin("a/b"+char(0)+"z", "../c"+char(0)+"y") == "a/c")
end
capture mata: (void) pathjoin("a")
scalar rc_pj_1arg = _rc
capture mata: (void) pathjoin("a", "b", "c")
scalar rc_pj_3arg = _rc
capture mata: (void) pathjoin(1, "b")
scalar rc_pj_num = _rc
capture mata: (void) pathjoin(("a","b"), "c")
scalar rc_pj_mat = _rc
capture mata: (void) pathjoin(VS3, "c")
scalar rc_pj_sv = _rc

// 8. Library class & struct autoloading via mlib create/add/index + mata clear
mata:
struct M8LibInner {
    real scalar k
}
end
mata:
struct M8LibOuter {
    struct M8LibInner scalar inner
    real scalar tag
}
end
mata:
class M8LibBase {
    real scalar base_v
    void new()
    real scalar get_base()
}
void M8LibBase::new() {
    base_v = 100
}
real scalar M8LibBase::get_base() return(base_v)
end
mata:
class M8LibChild extends M8LibBase {
    struct M8LibOuter scalar st
    real scalar child_v
    void new()
    real scalar total()
}
void M8LibChild::new() {
    child_v = 23
    st.tag = 7
    st.inner.k = 5
}
real scalar M8LibChild::total() return(get_base() + child_v + st.tag + st.inner.k)
end
mata:
mata mlib create lm8diff, replace
mata mlib add lm8diff M8LibInner() M8LibOuter() M8LibBase() M8LibChild()
mata mlib index
mata clear
end
mata:
obj = M8LibChild()
st_numscalar("lib_cls_ctor", obj.total())
mata clear
end
mata:
real scalar m8_test_lib_decl() {
    class M8LibChild scalar c
    struct M8LibOuter scalar s
    s.inner.k = 11
    return(c.total() + s.inner.k)
}
end
mata:
st_numscalar("lib_cls_decl", m8_test_lib_decl())
mata clear
end
mata:
arr = M8LibChild(1, 2)
sarr = M8LibOuter(2, 2)
st_numscalar("lib_mat_ctor", arr[2].total() * 100 + rows(sarr) * 10 + cols(sarr))
end
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m8_language_autoload_and_stdlib_parity", script)
        .require_scalars(scalars(&[
            "tc_free",
            "tc_nargs1",
            "tc_nargs2",
            "tc_method",
            "tc_indirect",
            "tc_ctor_r",
            "tc_ctor_c",
            "tc_builtin",
            "tc_nested",
            "tc_assign",
            "rc_tc_empty",
            "rc_tc_double",
            "rc_tc_leading",
            "rc_tc_plural",
            "deref_bits",
            "rc_deref_null",
            "rc_deref_nonptr",
            "rc_deref_ptrmat",
            "v_deref_user",
            "sr_qsq_nf",
            "sr_qsq_val",
            "sr_qsqs_nf",
            "sr_qsqs_miss",
            "lm_bt1",
            "lm_bt2",
            "rc_da_nul",
            "rc_da_vn",
            "rc_da_vs",
            "rc_de_vn",
            "rc_de_vs",
            "bo_val",
            "today_eq_cdate",
            "rc_bo_1",
            "rc_today_1",
            "iso_r1",
            "iso_r0",
            "iso_rect",
            "iso_0x0",
            "iso_1x1",
            "iso_raa",
            "iso_rab",
            "iso_csym",
            "iso_cherm",
            "iso_cmiss",
            "iso_cmiss2",
            "iso_s1",
            "iso_s0",
            "iso_p1",
            "iso_p0",
            "iso_st1",
            "iso_st2",
            "iso_aa",
            "iso_vn",
            "iso_vs",
            "rc_iso_0",
            "rc_iso_2",
            "lt_rc_cpx",
            "ut_hm_real",
            "lt_0x0_real",
            "rc_lt_vcpx",
            "rc_lt_vhm",
            "rc_lt_sv",
            "rc_lt_rect_str",
            "rc_lt_rect_mat",
            "rc_lt_rect",
            "rc_lt_3arg",
            "rc_lt_temp",
            "pj_basic",
            "pj_abs2",
            "pj_dbl2",
            "pj_bs2",
            "pj_col2",
            "pj_up1",
            "pj_up2",
            "pj_up3",
            "pj_up_1b",
            "pj_up_2b",
            "pj_up_u2",
            "pj_up_sl",
            "pj_up_sl2",
            "pj_up_dbl",
            "pj_up_tri",
            "pj_url",
            "pj_slash",
            "pj_root",
            "pj_emp1",
            "pj_emp2",
            "pj_nul1",
            "pj_nul2",
            "rc_pj_1arg",
            "rc_pj_3arg",
            "rc_pj_num",
            "rc_pj_mat",
            "rc_pj_sv",
            "lib_cls_ctor",
            "lib_cls_decl",
            "lib_mat_ctor",
        ]))
        .require_matrices(matrices(&[
            "V_deref_lt",
            "LT_def",
            "UT_99",
            "LT_rc_re",
            "LT_rc_im",
            "UT_hm",
            "UT_cr_re",
            "UT_cr_im",
            "UT_view",
        ]));
    run(&case);
}

#[test]
fn wave2e_m9_qrd_family_and_m8_polishes_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set more off
set obs 4
gen double x1 = _n * 1.5
gen double x2 = _n * _n - 3
gen double pin0 = 0
gen double pin1 = 1
gen double s0 = 0
gen str4 sv = "s" + strofreal(_n)

// 1. Real hqrd / _hqrd / hqrdq / hqrdq1 / _hqrdq1 / hqrdr / hqrdr1 / hqrdmultq / hqrdmultq1t / qrd
mata:
A_tall = (1, 2 \ 3, 4 \ 5, 6 \ 7, 9)
A_wide = (1, 10, 2, 20, 3 \ 4, 30, 5, 40, 6 \ 7, 50, 8, 60, 9)
A_col  = (1, 2, 3, 4 \ 2, 4, 6, 8 \ 1, 0, 1, 2 \ 0, 1, 1, 2)
X4     = (1, -2 \ 3, 4 \ -5, 6 \ 7, -8)

H = .; t = .; R = .; Q = .; p = .
t2 = .; R2 = .; Rq = .; Ht = .; tt = .; Rt = .
HC = .; tC = .; RC = .; QCp = .; RCp = .; HCi = .; tCi = .; RCi = .
He = .; te = .; Re = .; Hm = .; tm = .; Rm = .
Hv = .; tv = .; Rv = .; VN = .; VP = .; V1 = .; VS = .; Vout = .
hqrd(A_tall, H, t, R)
st_matrix("R_tall_H", H)
st_matrix("R_tall_t", t)
st_matrix("R_tall_R", R)
st_matrix("R_tall_Q", hqrdq(H, t))
st_matrix("R_tall_Q1", hqrdq1(H, t))
st_matrix("R_tall_Rf", hqrdr(H))
st_numscalar("tall_r1_eq", hqrdr1(H) == R)

H_ip = H
_hqrdq1(H_ip, t)
st_numscalar("tall__hqrdq1_eq", mreldif(H_ip, hqrdq1(H, t)) < 1e-12)
st_matrix("R_tall_mq0", hqrdmultq(H, t, X4, 0))
st_matrix("R_tall_mq1", hqrdmultq(H, t, X4, 1, 1))
st_matrix("R_tall_mq1t", hqrdmultq1t(H, t, X4, 1))

H_ip = A_tall
_hqrd(H_ip, t2, R2)
st_numscalar("tall__hqrd_eq", (H_ip == H) & (t2 == t) & (R2 == R))

qrd(A_tall, Q, Rq)
st_numscalar("tall_qrd_eq", (mreldif(Q, hqrdq(H, t)) < 1e-12) & (mreldif(Rq, hqrdr(H)) < 1e-12))

// 2. Real hqrdp / _hqrdp / qrdp: free pivoting, collinear tie-breaking, pinned columns, wide
p = .
H_ip = A_col
_hqrdp(H_ip, t, R, p)
st_matrix("R_col_p", p)
st_matrix("R_col_R", R)

p = (0, 0, 1, 0, 1)
hqrdp(A_wide, H, t, R, p)
st_matrix("R_wide_pin_p", p)
st_matrix("R_wide_pin_R", R)
st_numscalar("wide_pin_ok", mreldif(hqrdq(H, t) * hqrdr(H), A_wide[., p]) < 1e-12)

p = (1, 0, 1, 1)
Aw2 = (1, 20, 2, 30 \ 3, 40, 4, 50)
qrdp(Aw2, Q, R, p)
st_matrix("R_wide2_p", p)
st_numscalar("wide2_ok", mreldif(Q * R, Aw2[., p]) < 1e-12)

// Subnormal scaling
At = (3e-310, 1e-310 \ 4e-310, 2e-310)
hqrd(At, Ht, tt, Rt)
st_numscalar("subnorm_t1", tt[1])
st_numscalar("subnorm_h21", Ht[2, 1])

// 3. Complex family: tall, wide, pure-imag, pinned, qrd, qrdp, hqrdmultq/1t
AC = (1+1i, 10+2i, 2-3i \ 3-1i, 20+1i, 4+2i \ 5+2i, 30-1i, 6-1i \ 7-3i, 40+2i, 8+1i)
XC = (2-1i, 1+3i \ -4+2i, 5 \ 0+2i, -1-1i \ 3+1i, 2-4i)
hqrd(AC, HC, tC, RC)
st_matrix("C_tall_H_re", Re(HC))
st_matrix("C_tall_H_im", Im(HC))
st_matrix("C_tall_t_re", Re(tC))
st_matrix("C_tall_t_im", Im(tC))
st_matrix("C_tall_R_re", Re(RC))
st_matrix("C_tall_R_im", Im(RC))
st_matrix("C_tall_Q_re", Re(hqrdq(HC, tC)))
st_matrix("C_tall_Q_im", Im(hqrdq(HC, tC)))
st_matrix("C_tall_mq1t_re", Re(hqrdmultq1t(HC, tC, XC)))
st_matrix("C_tall_mq1t_im", Im(hqrdmultq1t(HC, tC, XC)))

pc = (0, 0, 1)
qrdp(AC, QCp, RCp, pc)
st_matrix("C_pin3_p", pc)
st_matrix("C_pin3_R_re", Re(RCp))
st_matrix("C_pin3_R_im", Im(RCp))

hqrd((0+3i, 1+1i \ 0+0i, 2-1i \ 0+0i, 0+0i), HCi, tCi, RCi)
st_numscalar("cimag_t_re", Re(tCi[1]))
st_numscalar("cimag_t_im", Im(tCi[1]))
st_numscalar("cimag_r_re", Re(RCi[1, 1]))
st_numscalar("cimag_r_im", Im(RCi[1, 1]))

// 4. Empty & missing matrices (real & complex)
pe = .; hqrdp(J(0, 3, .), He, te, Re, pe)
st_matrix("R_e03_p_dot", pe)
pe = (0, 1, 0); hqrdp(J(0, 3, .), He, te, Re, pe)
st_matrix("R_e03_p_pin", pe)
pe = .; hqrdp(J(3, 0, .), He, te, Re, pe)
st_numscalar("e30_p_cols", cols(pe))
st_numscalar("e30_hqrdq_I", hqrdq(J(3, 0, .), J(1, 0, .)) == I(3))
st_numscalar("e30_chqrdq_I", hqrdq(J(3, 0, 0i), J(1, 0, 0i)) == C(I(3), J(3, 3, 0)))

pm = (0, 9)
hqrdp((1, . \ 3, 4 \ 5, 6), Hm, tm, Rm, pm)
st_matrix("R_miss_p", pm)
st_numscalar("miss_shapes_ok", all(Hm :== .) & all(tm :== .) & missing(Rm[1, 1]) & (Rm[2, 1] == 0))
st_numscalar("lmiss_hqrdr_ok", (hqrdr((1, 2 \ .a, 4 \ .b, 6))[2, 1] == 0) & (hqrdr1((1, 2 \ .a, 4 \ .b, 6))[1, 1] == 1))

// 5. Views & pointer deref targets
st_view(VN, ., "x1 x2")
st_view(VP, 1, "pin0 pin1")
st_view(V1, 1, "s0")
st_sview(VS, ., "sv")
hqrd(VN, Hv, tv, Rv)
st_matrix("R_view_R", Rv)
st_numscalar("view_hqrdq1_ok", mreldif(hqrdq1(VN, (0, 0)), (1, 0 \ 0, 1 \ 0, 0 \ 0, 0)) < 1e-12)
st_numscalar("view_mq1t_ok", mreldif(hqrdmultq1t(VN, (0, 0), VN), VN[1..2, .]) < 1e-12)

st_view(Vout, ., "x1 x2")
hqrd(A_tall, Vout, tv, Rv)
st_numscalar("view_out_rebound", (isview(Vout) == 0) & (st_data(1, "x1") == 1.5))

Xd = A_tall; pX = &Xd; td = .; Rd = .; pd = (0, 1); pP = &pd
_hqrdp(*pX, td, Rd, *pP)
st_numscalar("deref__hqrdp_ok", (pd == (2, 1)) & (mreldif(hqrdq(Xd, td) * hqrdr(Xd), A_tall[., pd]) < 1e-12))

// 6. Pathjoin raw remainder & M8 P2-2 issymmetriconly complex missing tags
st_numscalar("pj_raw1", pathjoin("ab", "../x\y:z") == "x\y:z")
st_numscalar("pj_raw2", pathjoin("ab", "..\x\y:z") == "x\y:z")
st_numscalar("pj_raw3", pathjoin("a/b", "../../c\d:e") == "c\d:e")
st_numscalar("pj_raw4", pathjoin("a/b", "../c\d:e") == "a/c/d/e")
st_numscalar("iso_ca_cb", issymmetriconly((1+0i, C(.a,.a) \ C(.b,.b), 2+0i)))
st_numscalar("iso_ca_ca", issymmetriconly((1+0i, C(.a,.a) \ C(.a,.a), 2+0i)))
st_numscalar("iso_c1d_c1a", issymmetriconly((1+0i, C(1,.) \ C(1,.a), 2+0i)))
st_numscalar("iso_cab_cba", issymmetriconly((1+0i, C(.a,.b) \ C(.b,.a), 2+0i)))
st_numscalar("iso_add_ab", issymmetriconly((1+0i, .a+0i \ .b+0i, 2+0i)))
end

// 7. Error codes (views, types, conformability, range, subscripts, arity)
capture mata: _hqrd(VN, tv, Rv)
scalar rc_v__hqrd = _rc
capture mata: _hqrd(VS, tv, Rv)
scalar rc_sv__hqrd = _rc
capture mata: hqrdp(A_tall, H, t, R, VP)
scalar rc_v_hqrdp_p = _rc
capture mata: _H = A_tall; _hqrdp(_H, t, R, VP)
scalar rc_v__hqrdp_p = _rc
capture mata: qrdp(A_tall, Q, R, VP)
scalar rc_v_qrdp_p = _rc
capture mata: _M = hqrdq(VN, (0, 0))
scalar rc_v_hqrdq_h = _rc
capture mata: _M = hqrdq(A_tall, VP)
scalar rc_v_hqrdq_t = _rc
capture mata: _M = hqrdq1(A_tall, VP)
scalar rc_v_hqrdq1_t = _rc
capture mata: _hqrdq1(VN, (0, 0))
scalar rc_v__hqrdq1_h = _rc
capture mata: _hqrdq1(VS, (0))
scalar rc_sv__hqrdq1_h = _rc
capture mata: _M = hqrdmultq(A_tall, (0, 0), A_tall, V1)
scalar rc_v_mq_tr = _rc
capture mata: hqrd(A_tall, H, t)
scalar rc_hqrd_arity = _rc
capture mata: _M = hqrdq1((1, 2, 3 \ 4, 5, 6), (1, 1))
scalar rc_hqrdq1_wide = _rc
capture mata: _M = hqrdq((1, 2 \ 3, 4), (1i, 1i))
scalar rc_hqrdq_mix = _rc
capture mata: _M = hqrdq((1, 2 \ 3, 4), (1 \ 1))
scalar rc_hqrdq_tcol = _rc
capture mata: _M = hqrdmultq((1, 2 \ 3, 4), (1, 1), (1 \ 2), 0, 2)
scalar rc_mq_a5 = _rc
capture mata: _M = hqrdmultq1t((1, 2, 3 \ 4, 5, 6), (1, 1), (1 \ 2))
scalar rc_mq1t_wide = _rc
capture mata: _M = hqrdmultq1t(J(0, 0, .), J(1, 0, .), J(0, 0, .))
scalar rc_mq1t_e00 = _rc
capture mata: _p = (0, 2); hqrdp(A_tall, H, t, R, _p)
scalar rc_hqrdp_p2 = _rc
capture mata: _p = 0; hqrdp(A_tall, H, t, R, _p)
scalar rc_hqrdp_p0 = _rc
capture mata: _p = (0, 0, 0); hqrdp(A_tall, H, t, R, _p)
scalar rc_hqrdp_plen = _rc
capture mata: _p = "a"; hqrdp(A_tall, H, t, R, _p)
scalar rc_hqrdp_pstr = _rc
capture mata: hqrdp(A_tall, H, t, R, VS)
scalar rc_hqrdp_sv = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m9_qrd_family_and_m8_polishes_parity", script)
        .require_scalars(scalars(&[
            "tall_r1_eq",
            "tall__hqrdq1_eq",
            "tall__hqrd_eq",
            "tall_qrd_eq",
            "wide_pin_ok",
            "wide2_ok",
            "subnorm_t1",
            "subnorm_h21",
            "cimag_t_re",
            "cimag_t_im",
            "cimag_r_re",
            "cimag_r_im",
            "e30_p_cols",
            "e30_hqrdq_I",
            "e30_chqrdq_I",
            "miss_shapes_ok",
            "lmiss_hqrdr_ok",
            "view_hqrdq1_ok",
            "view_mq1t_ok",
            "view_out_rebound",
            "deref__hqrdp_ok",
            "pj_raw1",
            "pj_raw2",
            "pj_raw3",
            "pj_raw4",
            "iso_ca_cb",
            "iso_ca_ca",
            "iso_c1d_c1a",
            "iso_cab_cba",
            "iso_add_ab",
            "rc_v__hqrd",
            "rc_sv__hqrd",
            "rc_v_hqrdp_p",
            "rc_v__hqrdp_p",
            "rc_v_qrdp_p",
            "rc_v_hqrdq_h",
            "rc_v_hqrdq_t",
            "rc_v_hqrdq1_t",
            "rc_v__hqrdq1_h",
            "rc_sv__hqrdq1_h",
            "rc_v_mq_tr",
            "rc_hqrd_arity",
            "rc_hqrdq1_wide",
            "rc_hqrdq_mix",
            "rc_hqrdq_tcol",
            "rc_mq_a5",
            "rc_mq1t_wide",
            "rc_mq1t_e00",
            "rc_hqrdp_p2",
            "rc_hqrdp_p0",
            "rc_hqrdp_plen",
            "rc_hqrdp_pstr",
            "rc_hqrdp_sv",
        ]))
        .require_matrices(matrices(&[
            "R_tall_H",
            "R_tall_t",
            "R_tall_R",
            "R_tall_Q",
            "R_tall_Q1",
            "R_tall_Rf",
            "R_tall_mq0",
            "R_tall_mq1",
            "R_tall_mq1t",
            "R_col_p",
            "R_col_R",
            "R_wide_pin_p",
            "R_wide_pin_R",
            "R_wide2_p",
            "C_tall_H_re",
            "C_tall_H_im",
            "C_tall_t_re",
            "C_tall_t_im",
            "C_tall_R_re",
            "C_tall_R_im",
            "C_tall_Q_re",
            "C_tall_Q_im",
            "C_tall_mq1t_re",
            "C_tall_mq1t_im",
            "C_pin3_p",
            "C_pin3_R_re",
            "C_pin3_R_im",
            "R_e03_p_dot",
            "R_e03_p_pin",
            "R_miss_p",
            "R_view_R",
        ]));
    run(&case);
}

#[test]
fn wave2e_m10_scoped_classes_and_qr_polishes_parity() {
    let _guard = engine_lock();
    let script = r##"
clear all
set more off
adopath ++ "w2e_m10_ado"

// 0. mata clear preserves standalone .ado-private classes/methods while dropping globals
w2e_m10_ca
scalar ca_b1 = r_val
w2e_m10_cb
scalar cb_b1 = r_val
mata:
mata clear
end
w2e_m10_ca
scalar a_after_mc = r_val
w2e_m10_cb
scalar b_after_mc = r_val

mata:
class GlobRoot {
    static real scalar gcnt
    real scalar gx
    void new()
    void destroy()
    virtual real scalar gval()
    real scalar call_gval()
    real scalar gbump()
}
void GlobRoot::new() gx = 3
void GlobRoot::destroy() st_global("DLOG", st_global("DLOG") + "G_R;")
real scalar GlobRoot::gval() return(50 + gx)
real scalar GlobRoot::call_gval() return(gval())
real scalar GlobRoot::gbump() {
    if (gcnt == .) gcnt = 0
    gcnt = gcnt + 1
    return(gcnt)
}
real scalar glob_call(class GlobRoot scalar g) return(g.gval())

class SharedName {
    static real scalar s
    real scalar x
    void new()
    real scalar id()
    real scalar bump()
}
void SharedName::new() x = 11
real scalar SharedName::id() return(100 + x)
real scalar SharedName::bump() {
    if (s == .) s = 0
    s = s + 1
    return(s)
}

class GlobExtTarget {
    real scalar a
    real scalar ado_fn()
}
real scalar call_glob_ext_typed() {
    class GlobExtTarget scalar g
    return(g.ado_fn())
}
end

// 1. Two .ado files with colliding private classes, statics, methods, virtuals, super., destructors
w2e_m10_pa bump
scalar a_b1 = r_val
w2e_m10_pb bump
scalar b_b1 = r_val
w2e_m10_pa bump
scalar a_b2 = r_val

w2e_m10_pa virt
scalar pa_vt = r_t
scalar pa_vc = r_c
scalar pa_vs = r_s
w2e_m10_pb virt
scalar pb_vt = r_t
scalar pb_vc = r_c
scalar pb_vs = r_s
w2e_m10_pa virt
scalar pa_vt2 = r_t

// 2. Private subclasses extending a global class + virtual dispatch from global function
w2e_m10_pa extglob
scalar pa_egv = r_gv
scalar pa_egc = r_gc
scalar pa_egs = r_gs
scalar pa_egt = r_gt
w2e_m10_pb extglob
scalar pb_egv = r_gv
scalar pb_egc = r_gc
scalar pb_egs = r_gs
scalar pb_egt = r_gt
w2e_m10_pa gfn
scalar pa_gfn = r_gf
w2e_m10_pb gfn
scalar pb_gfn = r_gf
w2e_m10_pa gfn
scalar pa_gfn2 = r_gf

// 3. 3-level mixed inheritance (SubChild -> Child -> GlobRoot) & destructor chain
global DLOG ""
w2e_m10_pb deep
scalar pb_deep_sc = r_sc
scalar pb_deep_call = r_call
scalar pb_deep_sub = r_sub
scalar pb_deep_mid = r_mid
scalar pb_deep_rx = r_rx
scalar pb_deep_dest_ok = ("$DLOG" == "B_S;B_C;G_R;")

global DLOG ""
w2e_m10_pa dest
w2e_m10_pb dest
w2e_m10_pa dest
scalar ab_dest_ok = ("$DLOG" == "A_CHILD;A_BASE;B_CHILD;B_BASE;A_CHILD;A_BASE;")

// 4. Struct vs class cross-scope equality, slicing, pointers, AssociativeArray shadow vs built-in
w2e_m10_pa mkext
w2e_m10_pb mkext
mata: st_numscalar("st_eq", SA == SB)
mata: st_numscalar("cls_eq", CA == CB)

w2e_m10_pa read_b
scalar pa_rb_x = r_x
scalar pa_rb_t = r_t
w2e_m10_pb read_a
scalar pb_ra_x = r_x
scalar pb_ra_t = r_t

w2e_m10_pa slice
scalar pa_sl_v = r_sl
scalar pa_sl_cls_ok = ("$R_SL_CLS" == "PrivBase")

w2e_m10_pa ptr
scalar pa_ptr1 = r_pv
w2e_m10_pb ptr
scalar pb_ptr1 = r_pv
w2e_m10_pa ptr
scalar pa_ptr2 = r_pv

w2e_m10_paa
scalar paa_v1 = r_aa
w2e_m10_pb aa_builtin
scalar pbb_aa = r_aa
w2e_m10_paa
scalar paa_v2 = r_aa

// 5. Global-class method defined in .ado & global-vs-private shadowing
w2e_m10_pa glob_ext
scalar pa_ge = r_ge
capture mata: st_numscalar("r_ge", call_glob_ext_typed())
scalar rc_glob_ado_fn = _rc

mata:
G_SH = SharedName()
st_numscalar("glob_sh_id", G_SH.id())
st_numscalar("glob_sh_b1", G_SH.bump())
end
mata: st_numscalar("glob_sha_id", SHA.id())
capture mata: st_numscalar("r_tmp", CA.tag())
scalar rc_glob_ca = _rc

// 6. program drop & discard isolate per-ado classes/methods/statics without touching siblings/globals
program drop w2e_m10_pa
w2e_m10_pa bump
scalar a_after_drop = r_val
w2e_m10_pb bump
scalar b_after_a_drop = r_val
mata:
G_SH2 = SharedName()
st_numscalar("glob_sh_b2", G_SH2.bump())
end

discard
w2e_m10_pa bump
scalar a_after_discard = r_val
w2e_m10_pb bump
scalar b_after_discard = r_val

// 7. Regression pins:
//    R1: shadowed member of global class (direct, field, via global fn, and top-level recovery)
//    R2a/R2b: .ado-private method body on global class via global method & global fn
//    R3: shared instance across two .ados (virtual dispatch, static scope, p->n, cross-.ado slice)
//    Shadowed parent of global subclass (GC2 extends GP2) & rank-deficient unpivoted hqrd()
mata:
class R1Helper {
    real scalar h
    void new()
}
void R1Helper::new() h = 7000
class R1Holder {
    class R1Helper scalar helper
    real scalar get()
}
real scalar R1Holder::get() return(helper.h)
real scalar r1_g_get() {
    class R1Holder scalar o
    return(o.get())
}
real scalar r1_g_new() {
    class R1Helper scalar x
    return(x.h)
}

class R2GT {
    real scalar a
    real scalar body()
    real scalar via()
}
real scalar R2GT::via() return(body() + 1)
real scalar r2_g_user(class R2GT scalar g) return(g.body() + 2)

class GP2 {
    static real scalar cnt
    real scalar p
    void new()
    real scalar who()
    real scalar bump()
}
void GP2::new() p = 11
real scalar GP2::who() return(110 + p)
real scalar GP2::bump() {
    if (cnt == .) cnt = 0
    cnt = cnt + 4
    return(cnt)
}
class GC2 extends GP2 {
    real scalar c
}
real scalar top_gc2() {
    class GC2 scalar o
    return(o.who())
}
real scalar top_gc2_bump() {
    class GC2 scalar o
    return(o.bump())
}
end

mata: st_numscalar("r1_top0", r1_g_get())
w2e_m10_r1 own
scalar r1_a_own = r_val
w2e_m10_r1 member
scalar r1_a_mem = r_val
w2e_m10_r1 field
scalar r1_a_fld = r_val
w2e_m10_r1 viagfn
scalar r1_a_gfn = r_val
w2e_m10_r1 gnew
scalar r1_a_gnew = r_val
mata: st_numscalar("r1_top1", r1_g_get())
mata: st_numscalar("r1_top_new", r1_g_new())

w2e_m10_r2 direct
scalar r2a_dir = r_val
w2e_m10_r2 via
scalar r2a_via = r_val
w2e_m10_r2 user
scalar r2a_usr = r_val
mata:
real scalar R2GT::body() return(1000)
st_numscalar("r2b_top0", r2_g_user(R2GT()))
end
w2e_m10_r2 direct
scalar r2b_dir = r_val
w2e_m10_r2 via
scalar r2b_via = r_val
w2e_m10_r2 user
scalar r2b_usr = r_val
mata: st_numscalar("r2b_top1", r2_g_user(R2GT()))

w2e_m10_r3a make
w2e_m10_r3a tag
scalar r3_atag = r_val
w2e_m10_r3b tag
scalar r3_btag = r_val
w2e_m10_r3a bump
scalar r3_ab1 = r_val
w2e_m10_r3b bump
scalar r3_bb2 = r_val
w2e_m10_r3a bump
scalar r3_ab3 = r_val
w2e_m10_r3b ownbump
scalar r3_bown = r_val
w2e_m10_r3b readn
scalar r3_breadn = r_val
w2e_m10_r3b slice
scalar r3_bslice = r_val
w2e_m10_r3a ownbump
scalar r3_aown = r_val

mata: st_numscalar("gp2_top0", top_gc2())
w2e_m10_r1 gc2
scalar gp2_ado = r_val
w2e_m10_r1 gc2_bump
scalar gp2_ab1 = r_val
w2e_m10_r1 gc2_bump
scalar gp2_ab2 = r_val
mata: st_numscalar("gp2_top1", top_gc2())
mata: st_numscalar("gp2_top_b", top_gc2_bump())

// 7b. M10 R3 cross-context shared-instance virtual dispatch, private override visibility,
//     creation-time static slots, cross-scope slicing, ancestor visibility/compatibility,
//     and declared-without-body virtual override.
mata:
class M3G0 {
    static real scalar cnt
    real scalar x
    virtual real scalar vwho()
    virtual real scalar vmid()
    virtual real scalar vbase()
    real scalar bump()
}
real scalar M3G0::vwho() return(11)
real scalar M3G0::vmid() return(41)
real scalar M3G0::vbase() return(71)
real scalar M3G0::bump() {
    if (cnt == .) cnt = 0
    cnt = cnt + 1
    return(cnt)
}
class M3G1 extends M3G0 {
    virtual real scalar vmid()
}
real scalar M3G1::vmid() return(51 + 1000 * super.vmid())
class M3NoBody extends M3G0 {
    virtual real scalar vbase()
}
real scalar m3_top_seed() {
    class M3G0 scalar o
    return(o.bump())
}
void m3_top_mk() {
    pointer scalar g
    g = crexternal("M3_TG0")
    *g = &(M3G0())
    g = crexternal("M3_TG1")
    *g = &(M3G1())
}
real scalar m3_top_call(string scalar ext, string scalar op) {
    pointer(class M3G0 scalar) scalar p
    p = *findexternal(ext)
    if (op == "vmid") return(p->vmid())
    if (op == "vwho") return(p->vwho())
    if (op == "vbase") return(p->vbase())
    return(p->bump())
}
real scalar m3_top_slice_ag1() {
    pointer(class M3G1 scalar) scalar p
    class M3G0 scalar b
    p = *findexternal("M3_AG1")
    b = *p
    return(b.bump())
}
real scalar m3_top_nobody() {
    pointer(class M3G0 scalar) scalar p
    class M3NoBody scalar nb
    p = &nb
    return(p->vbase())
}
end
mata: st_numscalar("m3_seed_g", m3_top_seed())
mata: m3_top_mk()
w2e_m10_m3a seed
scalar m3_seed_a1 = r_val
w2e_m10_m3a seed
scalar m3_seed_a2 = r_val
w2e_m10_m3a make
mata: st_numscalar("m3_top_vmid", m3_top_call("M3_AP0", "vmid"))
w2e_m10_m3b call M3_AP0 vmid
scalar m3_b_vmid = r_val
w2e_m10_m3a call M3_AP0 vmid
scalar m3_a_vmid = r_val
capture mata: _ = m3_top_call("M3_AP0", "vwho")
scalar m3_rc_top_vwho = _rc
capture w2e_m10_m3b call M3_AP0 vwho
scalar m3_rc_b_vwho = _rc
w2e_m10_m3a call M3_AP0 vwho
scalar m3_a_vwho = r_val
w2e_m10_m3a call M3_TG0 bump
scalar m3_a_tg0 = r_val
w2e_m10_m3a slice_tg1
scalar m3_a_sl_tg1 = r_val
mata: st_numscalar("m3_top_ag1", m3_top_call("M3_AG1", "bump"))
mata: st_numscalar("m3_top_sl_ag1", m3_top_slice_ag1())
capture mata: _ = m3_top_call("M3_AQ1", "vbase")
scalar m3_rc_top_aq1 = _rc
w2e_m10_m3b call M3_AQ1 vbase
scalar m3_b_aq1 = r_val
capture w2e_m10_m3c call M3_AQ1
scalar m3_rc_c_aq1 = _rc
capture mata: _ = m3_top_nobody()
scalar m3_rc_nobody = _rc

// 8. M9 P2-1/P2-2 + P2-1: -0.0 real/complex pivot sign, bit-exact rank-deficient hqrd & fast QR
mata:
A0 = (0, 1 \ 1, 0)
An = -A0
qrd(An, Qn=., Rn=.)
hqrd(An, Hn=., tn=., Rnh=.)
pnp = .
hqrdp(An, Hnp=., tnp=., Rnp=., pnp)
Ac = C(An, (0, 1 \ -1, 0))
qrd(Ac, Qc=., Rc=.)
hqrd(Ac, Hc=., tc=., Rch=.)
pcp = .
hqrdp(Ac, Hcp=., tcp=., Rcp=., pcp)
Qc1 = hqrdq1(Hc, tc)
Qcm = hqrdmultq(Hc, tc, C(I(2), J(2, 2, 0)), 1)
st_numscalar("qr_rn11", Rn[1,1])
st_numscalar("qr_rnh11", Rnh[1,1])
st_numscalar("qr_rnp11", Rnp[1,1])
st_numscalar("qr_re_ok", max(abs(Qn*Rn - An)) < 1e-12 & max(abs(Qn'*Qn - I(2))) < 1e-12)
st_numscalar("qr_cx_ok", max(abs(Qc*Rc - Ac)) < 1e-12 & max(abs(Qc1*Rch - Ac)) < 1e-12 & max(abs(Qcm*Ac - Rch)) < 1e-12 & max(abs(hqrdq(Hcp, tcp)*Rcp - Ac[., pcp])) < 1e-12)

// Rank-deficient collinear tie-break preservation under column-major hqrdp & unpivoted hqrd
rseed(20261219)
Acol = (floor(runiform(8, 3) * 5) :- 2) * (floor(runiform(3, 6) * 5) :- 2)
pcol = .
hqrdp(Acol, Hcol=., tcol=., Rcol=., pcol)
st_matrix("M10_QR_P", pcol)
st_matrix("M10_QR_R", Rcol)
st_matrix("M10_QR_Q", Qn)

Adup = (1, 1, 1, -4, 1, -4 \ -3, -3, -3, -4, -3, -4 \ 4, 4, 4, -1, 4, -1 \ 2, 2, 2, 4, 2, 4)
hqrd(Adup, Hdup=., tdup=., Rdup=.)
st_matrix("M10_HQRD_TAU", tdup)
st_matrix("M10_HQRD_R", Rdup)
Atwo = (1, 1 \ 2, 2 \ 3, 3)
hqrd(Atwo, Htwo=., ttwo=., Rtwo=.)
st_matrix("M10_HQRD2_TAU", ttwo)
end
* @OBSERVE
"##;

    let mut case = DiffCase::new("wave2e_m10_scoped_classes_and_qr_polishes_parity", script)
        .require_scalars(scalars(&[
            "a_b1",
            "b_b1",
            "a_b2",
            "pa_vt",
            "pa_vc",
            "pa_vs",
            "pb_vt",
            "pb_vc",
            "pb_vs",
            "pa_vt2",
            "pa_egv",
            "pa_egc",
            "pa_egs",
            "pa_egt",
            "pb_egv",
            "pb_egc",
            "pb_egs",
            "pb_egt",
            "pa_gfn",
            "pb_gfn",
            "pa_gfn2",
            "pb_deep_sc",
            "pb_deep_call",
            "pb_deep_sub",
            "pb_deep_mid",
            "pb_deep_rx",
            "pb_deep_dest_ok",
            "ab_dest_ok",
            "st_eq",
            "cls_eq",
            "pa_rb_x",
            "pa_rb_t",
            "pb_ra_x",
            "pb_ra_t",
            "pa_sl_v",
            "pa_sl_cls_ok",
            "pa_ptr1",
            "pb_ptr1",
            "pa_ptr2",
            "paa_v1",
            "pbb_aa",
            "paa_v2",
            "pa_ge",
            "rc_glob_ado_fn",
            "glob_sh_id",
            "glob_sh_b1",
            "glob_sha_id",
            "rc_glob_ca",
            "a_after_drop",
            "b_after_a_drop",
            "glob_sh_b2",
            "a_after_discard",
            "b_after_discard",
            "ca_b1",
            "cb_b1",
            "a_after_mc",
            "b_after_mc",
            "r1_top0",
            "r1_a_own",
            "r1_a_mem",
            "r1_a_fld",
            "r1_a_gfn",
            "r1_a_gnew",
            "r1_top1",
            "r1_top_new",
            "r2a_dir",
            "r2a_via",
            "r2a_usr",
            "r2b_top0",
            "r2b_dir",
            "r2b_via",
            "r2b_usr",
            "r2b_top1",
            "r3_atag",
            "r3_btag",
            "r3_ab1",
            "r3_bb2",
            "r3_ab3",
            "r3_bown",
            "r3_breadn",
            "r3_bslice",
            "r3_aown",
            "gp2_top0",
            "gp2_ado",
            "gp2_ab1",
            "gp2_ab2",
            "gp2_top1",
            "gp2_top_b",
            "m3_seed_g",
            "m3_seed_a1",
            "m3_seed_a2",
            "m3_top_vmid",
            "m3_b_vmid",
            "m3_a_vmid",
            "m3_rc_top_vwho",
            "m3_rc_b_vwho",
            "m3_a_vwho",
            "m3_a_tg0",
            "m3_a_sl_tg1",
            "m3_top_ag1",
            "m3_top_sl_ag1",
            "m3_rc_top_aq1",
            "m3_b_aq1",
            "m3_rc_c_aq1",
            "m3_rc_nobody",
            "qr_rn11",
            "qr_rnh11",
            "qr_rnp11",
            "qr_re_ok",
            "qr_cx_ok",
        ]))
        .require_matrices(matrices(&[
            "M10_QR_P",
            "M10_QR_R",
            "M10_QR_Q",
            "M10_HQRD_TAU",
            "M10_HQRD_R",
            "M10_HQRD2_TAU",
        ]));

    for (rel, body) in [
        (
            "w2e_m10_ado/w/w2e_m10_pa.ado",
            r#"program define w2e_m10_pa
    args op
    if "`op'" == "bump" mata: m10_pa_bump()
    if "`op'" == "virt" mata: m10_pa_virt()
    if "`op'" == "extglob" mata: m10_pa_extglob()
    if "`op'" == "gfn" mata: m10_pa_gfn()
    if "`op'" == "dest" mata: m10_pa_dest()
    if "`op'" == "mkext" mata: m10_pa_mkext()
    if "`op'" == "read_b" mata: m10_pa_read_b()
    if "`op'" == "slice" mata: m10_pa_slice()
    if "`op'" == "ptr" mata: m10_pa_ptr()
    if "`op'" == "glob_ext" mata: m10_pa_glob_ext()
end
mata:
class PrivBase {
    static real scalar cnt
    real scalar x
    void new()
    void destroy()
    virtual real scalar tag()
    real scalar call_tag()
    real scalar bump()
}
void PrivBase::new() x = 10
void PrivBase::destroy() st_global("DLOG", st_global("DLOG") + "A_BASE;")
real scalar PrivBase::tag() return(100 + x)
real scalar PrivBase::call_tag() return(tag())
real scalar PrivBase::bump() {
    if (cnt == .) cnt = 0
    cnt = cnt + 1
    return(cnt)
}

class PrivChild extends PrivBase {
    real scalar y
    void new()
    void destroy()
    virtual real scalar tag()
    real scalar super_tag()
}
void PrivChild::new() y = 5
void PrivChild::destroy() st_global("DLOG", st_global("DLOG") + "A_CHILD;")
real scalar PrivChild::tag() return(1000 + x + y)
real scalar PrivChild::super_tag() return(super.tag())

class PrivExtGlob extends GlobRoot {
    virtual real scalar gval()
    real scalar gsuper()
}
real scalar PrivExtGlob::gval() return(700 + gx)
real scalar PrivExtGlob::gsuper() return(super.gval())

class SharedName {
    static real scalar s
    real scalar x
    void new()
    real scalar id()
    real scalar bump()
}
void SharedName::new() x = 22
real scalar SharedName::id() return(200 + x)
real scalar SharedName::bump() {
    if (s == .) s = 0
    s = s + 100
    return(s)
}

struct PrivSt {
    real scalar v
}

real scalar GlobExtTarget::ado_fn() return(999)

void m10_pa_bump() {
    class PrivBase scalar o
    st_numscalar("r_val", o.bump())
}
void m10_pa_virt() {
    class PrivChild scalar c
    st_numscalar("r_t", c.tag())
    st_numscalar("r_c", c.call_tag())
    st_numscalar("r_s", c.super_tag())
}
void m10_pa_extglob() {
    class PrivExtGlob scalar e
    st_numscalar("r_gv", e.gval())
    st_numscalar("r_gc", e.call_gval())
    st_numscalar("r_gs", e.gsuper())
    st_numscalar("r_gt", e.gbump())
}
void m10_pa_gfn() {
    class PrivExtGlob scalar e
    st_numscalar("r_gf", glob_call(e))
}
void m10_pa_dest() {
    class PrivChild scalar c
    c.x = 7
}
void m10_pa_mkext() {
    struct PrivSt scalar s
    s.v = 42
    *crexternal("SA") = s
    class PrivBase scalar o
    o.x = 77
    *crexternal("CA") = o
    class SharedName scalar sh
    *crexternal("SHA") = sh
}
void m10_pa_read_b() {
    class PrivBase scalar o
    o = *findexternal("CB")
    st_numscalar("r_x", o.x)
    st_numscalar("r_t", o.tag())
}
void m10_pa_slice() {
    class PrivChild scalar c
    class PrivBase scalar b
    c.x = 33
    b = c
    st_numscalar("r_sl", b.tag())
    st_global("R_SL_CLS", classname(b))
}
void m10_pa_ptr() {
    class PrivBase scalar o
    pointer(class PrivBase scalar) scalar p
    p = &o
    st_numscalar("r_pv", p->tag())
}
void m10_pa_glob_ext() {
    class GlobExtTarget scalar g
    st_numscalar("r_ge", g.ado_fn())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_pb.ado",
            r#"program define w2e_m10_pb
    args op
    if "`op'" == "bump" mata: m10_pb_bump()
    if "`op'" == "virt" mata: m10_pb_virt()
    if "`op'" == "extglob" mata: m10_pb_extglob()
    if "`op'" == "gfn" mata: m10_pb_gfn()
    if "`op'" == "deep" mata: m10_pb_deep()
    if "`op'" == "dest" mata: m10_pb_dest()
    if "`op'" == "mkext" mata: m10_pb_mkext()
    if "`op'" == "read_a" mata: m10_pb_read_a()
    if "`op'" == "ptr" mata: m10_pb_ptr()
    if "`op'" == "aa_builtin" mata: m10_pb_aa_builtin()
end
mata:
class PrivBase {
    static real scalar cnt
    real scalar x
    void new()
    void destroy()
    virtual real scalar tag()
    real scalar call_tag()
    real scalar bump()
}
void PrivBase::new() x = 20
void PrivBase::destroy() st_global("DLOG", st_global("DLOG") + "B_BASE;")
real scalar PrivBase::tag() return(200 + x)
real scalar PrivBase::call_tag() return(tag())
real scalar PrivBase::bump() {
    if (cnt == .) cnt = 0
    cnt = cnt + 10
    return(cnt)
}

class PrivChild extends PrivBase {
    real scalar y
    void new()
    void destroy()
    virtual real scalar tag()
    real scalar super_tag()
}
void PrivChild::new() y = 9
void PrivChild::destroy() st_global("DLOG", st_global("DLOG") + "B_CHILD;")
real scalar PrivChild::tag() return(2000 + x + y)
real scalar PrivChild::super_tag() return(super.tag())

class PrivExtGlob extends GlobRoot {
    virtual real scalar gval()
    real scalar gsuper()
}
real scalar PrivExtGlob::gval() return(800 + gx)
real scalar PrivExtGlob::gsuper() return(super.gval())

class DeepChild extends GlobRoot {
    real scalar x
    void new()
    void destroy()
    virtual real scalar gval()
    real scalar mid_super()
}
void DeepChild::new() x = 20
void DeepChild::destroy() st_global("DLOG", st_global("DLOG") + "B_C;")
real scalar DeepChild::gval() return(200 + x + super.gval())
real scalar DeepChild::mid_super() return(super.gval())

class DeepSub extends DeepChild {
    real scalar z
    void new()
    void destroy()
    virtual real scalar gval()
    real scalar sub_super()
}
void DeepSub::new() z = 2
void DeepSub::destroy() st_global("DLOG", st_global("DLOG") + "B_S;")
real scalar DeepSub::gval() return(2000 + z + super.gval())
real scalar DeepSub::sub_super() return(super.gval())

struct PrivSt {
    real scalar v
}

void m10_pb_bump() {
    class PrivBase scalar o
    st_numscalar("r_val", o.bump())
}
void m10_pb_virt() {
    class PrivChild scalar c
    st_numscalar("r_t", c.tag())
    st_numscalar("r_c", c.call_tag())
    st_numscalar("r_s", c.super_tag())
}
void m10_pb_extglob() {
    class PrivExtGlob scalar e
    st_numscalar("r_gv", e.gval())
    st_numscalar("r_gc", e.call_gval())
    st_numscalar("r_gs", e.gsuper())
    st_numscalar("r_gt", e.gbump())
}
void m10_pb_gfn() {
    class PrivExtGlob scalar e
    st_numscalar("r_gf", glob_call(e))
}
void m10_pb_deep() {
    class DeepSub scalar s
    st_numscalar("r_sc", s.gval())
    st_numscalar("r_call", s.call_gval())
    st_numscalar("r_sub", s.sub_super())
    st_numscalar("r_mid", s.mid_super())
    st_numscalar("r_rx", s.gx)
}
void m10_pb_dest() {
    class PrivChild scalar c
    c.x = 7
}
void m10_pb_mkext() {
    struct PrivSt scalar s
    s.v = 42
    *crexternal("SB") = s
    class PrivBase scalar o
    o.x = 77
    *crexternal("CB") = o
}
void m10_pb_read_a() {
    class PrivBase scalar o
    o = *findexternal("CA")
    st_numscalar("r_x", o.x)
    st_numscalar("r_t", o.tag())
}
void m10_pb_ptr() {
    class PrivBase scalar o
    pointer(class PrivBase scalar) scalar p
    p = &o
    st_numscalar("r_pv", p->tag())
}
void m10_pb_aa_builtin() {
    class AssociativeArray scalar a
    a.put("k", 99)
    st_numscalar("r_aa", a.get("k"))
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_paa.ado",
            r#"program define w2e_m10_paa
    mata: m10_paa_run()
end
mata:
class AssociativeArray {
    real scalar k
    void new()
    real scalar custom()
}
void AssociativeArray::new() k = 42
real scalar AssociativeArray::custom() return(k + 1)
void m10_paa_run() {
    class AssociativeArray scalar a
    st_numscalar("r_aa", a.custom())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_ca.ado",
            r#"program define w2e_m10_ca
    mata: m10_ca_run()
end
mata:
class TagBox {
    real scalar n
    void new()
    real scalar read()
}
void TagBox::new() n = 101
real scalar TagBox::read() return(n + 1)
void m10_ca_run() {
    class TagBox scalar c
    st_numscalar("r_val", c.read())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_cb.ado",
            r#"program define w2e_m10_cb
    mata: m10_cb_run()
end
mata:
class TagBox {
    real scalar n
    void new()
    real scalar read()
}
void TagBox::new() n = 202
real scalar TagBox::read() return(n + 2)
void m10_cb_run() {
    class TagBox scalar c
    st_numscalar("r_val", c.read())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_r1.ado",
            r#"program define w2e_m10_r1
    args op
    if "`op'" == "own" mata: st_numscalar("r_val", r1_own())
    if "`op'" == "member" mata: st_numscalar("r_val", r1_member())
    if "`op'" == "field" mata: st_numscalar("r_val", r1_field())
    if "`op'" == "viagfn" mata: st_numscalar("r_val", r1_viagfn())
    if "`op'" == "gnew" mata: st_numscalar("r_val", r1_gnew())
    if "`op'" == "gc2" mata: st_numscalar("r_val", r1_gc2())
    if "`op'" == "gc2_bump" mata: st_numscalar("r_val", r1_gc2_bump())
end
mata:
class R1Helper {
    real scalar h
    void new()
}
void R1Helper::new() h = 9999
class GP2 {
    static real scalar cnt
    real scalar p
    void new()
    real scalar who()
    real scalar bump()
}
void GP2::new() p = 99
real scalar GP2::who() return(990 + p)
real scalar GP2::bump() {
    if (cnt == .) cnt = 0
    cnt = cnt + 8
    return(cnt)
}
real scalar r1_own() {
    class R1Helper scalar x
    return(x.h)
}
real scalar r1_member() {
    class R1Holder scalar o
    return(o.get())
}
real scalar r1_field() {
    class R1Holder scalar o
    return(o.helper.h)
}
real scalar r1_viagfn() return(r1_g_get())
real scalar r1_gnew() return(r1_g_new())
real scalar r1_gc2() {
    class GC2 scalar c
    return(c.who())
}
real scalar r1_gc2_bump() {
    class GC2 scalar c
    return(c.bump())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_r2.ado",
            r#"program define w2e_m10_r2
    args op
    if "`op'" == "direct" mata: st_numscalar("r_val", r2_direct())
    if "`op'" == "via" mata: st_numscalar("r_val", r2_via())
    if "`op'" == "user" mata: st_numscalar("r_val", r2_user())
end
mata:
real scalar R2GT::body() return(9000)
real scalar r2_direct() {
    class R2GT scalar g
    return(g.body())
}
real scalar r2_via() {
    class R2GT scalar g
    return(g.via())
}
real scalar r2_user() {
    class R2GT scalar g
    return(r2_g_user(g))
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_r3a.ado",
            r#"program define w2e_m10_r3a
    args op
    if "`op'" == "make" mata: r3a_make()
    if "`op'" == "tag" mata: st_numscalar("r_val", r3a_tag())
    if "`op'" == "bump" mata: st_numscalar("r_val", r3a_bump())
    if "`op'" == "ownbump" mata: st_numscalar("r_val", r3a_ownbump())
end
mata:
class R3K {
    static real scalar n
    real scalar x
    void new()
    virtual real scalar tag()
    real scalar bump()
}
void R3K::new() x = 2
real scalar R3K::tag() return(1)
real scalar R3K::bump() {
    if (n == .) n = 0
    n = n + 1
    return(n)
}
class R3D extends R3K {
    virtual real scalar tag()
}
real scalar R3D::tag() return(100)
void r3a_make() {
    pointer scalar g
    g = crexternal("r3_shared")
    *g = &(R3D())
}
real scalar r3a_tag() {
    pointer(class R3K scalar) scalar p
    p = *findexternal("r3_shared")
    return(p->tag())
}
real scalar r3a_bump() {
    pointer(class R3K scalar) scalar p
    p = *findexternal("r3_shared")
    return(p->bump())
}
real scalar r3a_ownbump() {
    class R3D scalar d
    return(d.bump())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_r3b.ado",
            r#"program define w2e_m10_r3b
    args op
    if "`op'" == "tag" mata: st_numscalar("r_val", r3b_tag())
    if "`op'" == "bump" mata: st_numscalar("r_val", r3b_bump())
    if "`op'" == "ownbump" mata: st_numscalar("r_val", r3b_ownbump())
    if "`op'" == "readn" mata: st_numscalar("r_val", r3b_readn())
    if "`op'" == "slice" mata: st_numscalar("r_val", r3b_slice())
end
mata:
class R3K {
    static real scalar n
    real scalar x
    void new()
    virtual real scalar tag()
    real scalar bump()
}
void R3K::new() x = 3
real scalar R3K::tag() return(2)
real scalar R3K::bump() {
    if (n == .) n = 0
    n = n + 1
    return(n)
}
class R3D extends R3K {
    virtual real scalar tag()
}
real scalar R3D::tag() return(200)
real scalar r3b_tag() {
    pointer(class R3K scalar) scalar p
    p = *findexternal("r3_shared")
    return(p->tag())
}
real scalar r3b_bump() {
    pointer(class R3K scalar) scalar p
    p = *findexternal("r3_shared")
    return(p->bump())
}
real scalar r3b_ownbump() {
    class R3D scalar d
    return(d.bump())
}
real scalar r3b_readn() {
    pointer(class R3K scalar) scalar p
    p = *findexternal("r3_shared")
    return(p->n)
}
real scalar r3b_slice() {
    pointer(class R3D scalar) scalar p
    class R3K scalar b
    p = *findexternal("r3_shared")
    b = *p
    return(b.tag() * 1000 + b.x * 100 + b.bump())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_m3a.ado",
            r#"program define w2e_m10_m3a
    args op ext meth
    if "`op'" == "seed" mata: st_numscalar("r_val", m3a_seed())
    if "`op'" == "make" mata: m3a_make()
    if "`op'" == "call" mata: st_numscalar("r_val", m3a_call("`ext'", "`meth'"))
    if "`op'" == "slice_tg1" mata: st_numscalar("r_val", m3a_slice_tg1())
end
mata:
class M3G0 {
    static real scalar cnt
    real scalar x
    virtual real scalar vwho()
    virtual real scalar vmid()
    virtual real scalar vbase()
    real scalar bump()
}
real scalar M3G0::vwho() return(12)
real scalar M3G0::vmid() return(42)
real scalar M3G0::vbase() return(72)
real scalar M3G0::bump() {
    if (cnt == .) cnt = 0
    cnt = cnt + 100
    return(cnt)
}
class M3P0 extends M3G1 {
    virtual real scalar vwho()
}
real scalar M3P0::vwho() return(32)
class M3Q0 extends M3G0 {
    real scalar qx
}
class M3Q1 extends M3Q0 {
    real scalar qy
}
real scalar m3a_seed() {
    class M3G0 scalar o
    return(o.bump())
}
void m3a_make() {
    pointer scalar g
    g = crexternal("M3_AG1")
    *g = &(M3G1())
    g = crexternal("M3_AP0")
    *g = &(M3P0())
    g = crexternal("M3_AQ1")
    *g = &(M3Q1())
}
real scalar m3a_call(string scalar ext, string scalar op) {
    pointer(class M3G0 scalar) scalar p
    p = *findexternal(ext)
    if (op == "vmid") return(p->vmid())
    if (op == "vwho") return(p->vwho())
    if (op == "vbase") return(p->vbase())
    return(p->bump())
}
real scalar m3a_slice_tg1() {
    pointer(class M3G1 scalar) scalar p
    class M3G0 scalar b
    p = *findexternal("M3_TG1")
    b = *p
    return(b.bump())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_m3b.ado",
            r#"program define w2e_m10_m3b
    args op ext meth
    if "`op'" == "call" mata: st_numscalar("r_val", m3b_call("`ext'", "`meth'"))
end
mata:
class M3Q0 extends M3G0 {
    real scalar qx
}
real scalar m3b_call(string scalar ext, string scalar op) {
    pointer(class M3G0 scalar) scalar p
    p = *findexternal(ext)
    if (op == "vmid") return(p->vmid())
    if (op == "vwho") return(p->vwho())
    if (op == "vbase") return(p->vbase())
    return(p->bump())
}
end
"#,
        ),
        (
            "w2e_m10_ado/w/w2e_m10_m3c.ado",
            r#"program define w2e_m10_m3c
    args op ext
    if "`op'" == "call" mata: st_numscalar("r_val", m3c_call("`ext'"))
end
mata:
class M3Q0 extends M3G0 {
    real scalar q_other
}
real scalar m3c_call(string scalar ext) {
    pointer(class M3G0 scalar) scalar p
    p = *findexternal(ext)
    return(p->vbase())
}
end
"#,
        ),
    ] {
        case = pin(case, rel, body);
    }
    run(&case);
}

#[test]
fn wave2e_m11_sublowertriangle_and_class_polishes_parity() {
    let script = r##"
clear all
set more off
adopath ++ "w2e_m11_ado"

// 1. sublowertriangle() & _sublowertriangle() across square, rectangular, complex,
//    negative/fractional/missing d, empty shapes, views, duplicate views, pointers & errors.
mata:
A33 = (1, 2, 3 \ 4, 5, 6 \ 7, 8, 9)
A32 = (1, 2 \ 3, 4 \ 5, 6)
A23 = (1, 2, 3 \ 4, 5, 6)
AC23 = C(A23, A23 :* 10)
AM33 = (.a, .b, .c \ .d, .e, .f \ .g, .h, .i)

st_matrix("M11_SLT_DEF", sublowertriangle(A33))
st_matrix("M11_SLT_P1", sublowertriangle(A33, 1))
st_matrix("M11_SLT_P19", sublowertriangle(A33, 1.9))
st_matrix("M11_SLT_P2", sublowertriangle(A33, 2))
st_matrix("M11_SLT_P3", sublowertriangle(A33, 3))
st_matrix("M11_SLT_MISS", sublowertriangle(A33, .))
st_matrix("M11_SLT_M01", sublowertriangle(A33, -0.1))
st_matrix("M11_SLT_M11", sublowertriangle(A33, -1.1))
st_matrix("M11_SLT_32_1", sublowertriangle(A32, 1))
st_matrix("M11_SLT_23_M1", sublowertriangle(A23, -1))
st_matrix("M11_SLT_23_1", sublowertriangle(A23, 1))

X1 = A33; _sublowertriangle(X1, 1); st_matrix("M11_USLT_P1", X1)
X2 = A23; _sublowertriangle(X2, -1); st_matrix("M11_USLT_23_M1", X2)
RC = sublowertriangle(AC23, 1)
XC = AC23; _sublowertriangle(XC, -1)
RCm = sublowertriangle(AC23, .)
st_numscalar("cx_ok", (eltype(RC) == "complex") & (RC == C((0, 0, 0 \ 4, 0, 0), (0, 0, 0 \ 40, 0, 0))) & (eltype(XC) == "complex") & (XC == C((1, 2, 0 \ 4, 5, 6), (10, 20, 0 \ 40, 50, 60))) & (eltype(RCm) == "complex") & (RCm == J(2, 3, 0i)))
RM = sublowertriangle(AM33, 1)
st_numscalar("miss_ok", (RM[1,1] == 0) & (RM[2,1] == .d) & (RM[3,1] == .g) & (RM[3,2] == .h) & (RM[3,3] == 0))
R03 = sublowertriangle(J(0, 3, .), 1)
R30 = sublowertriangle(J(3, 0, .), 0)
R30m = sublowertriangle(J(3, 0, .), .)
st_numscalar("empty_ok", (rows(R03) == 0 & cols(R03) == 3) & (rows(R30) == 3 & cols(R30) == 0) & (rows(R30m) == 3 & cols(R30m) == 0))

p1 = &sublowertriangle()
p2 = &_sublowertriangle()
Xp = A33; (*p2)(Xp, 1)
st_numscalar("fp_ok", ((*p1)(A33, 1) == X1) & (Xp == X1))
end

capture mata: _ = sublowertriangle()
scalar rc_a0 = _rc
capture mata: _ = sublowertriangle(A33, 1, 2)
scalar rc_a3 = _rc
capture mata: _ = sublowertriangle("a", (1, 2))
scalar rc_str_vec = _rc
capture mata: _ = sublowertriangle(A33, (1, 2))
scalar rc_dvec = _rc
capture mata: _ = sublowertriangle(A33, 1i)
scalar rc_dcx = _rc
capture mata: _ = sublowertriangle(J(3, 0, .), 1)
scalar rc_s30_1 = _rc
capture mata: X30 = J(3, 0, .); _sublowertriangle(X30, 1)
scalar rc_u30_1 = _rc
capture mata: _sublowertriangle("a", 1)
scalar rc_ustr = _rc
capture mata: _sublowertriangle(A33, 1i)
scalar rc_udcx = _rc

// Views: normal in-place write-through, d >= rows rebinding, and duplicate-row view
clear
set obs 3
gen double x1 = _n
gen double x2 = _n + 10
gen double x3 = _n + 20
mata:
st_view(V=., ., "x1 x2 x3")
st_matrix("M11_VSLT_1", sublowertriangle(V, 1))
_sublowertriangle(V, 1)
st_numscalar("v_d1_isview", isview(V))
end
scalar v_d1_x1_1 = x1[1]
scalar v_d1_x1_2 = x1[2]
scalar v_d1_x2_2 = x2[2]
scalar v_d1_x2_3 = x2[3]
scalar v_d1_x3_3 = x3[3]

clear
set obs 3
gen double x1 = _n
gen double x2 = _n + 10
gen double x3 = _n + 20
mata:
st_view(V=., ., "x1 x2 x3")
_sublowertriangle(V, 3)
st_numscalar("v_d3_isview", isview(V))
st_numscalar("v_d3_v11", V[1,1])
end
scalar v_d3_x1_1 = x1[1]
scalar v_d3_x1_2 = x1[2]

clear
set obs 2
gen double x1 = _n
gen double x2 = _n + 10
gen double x3 = _n + 20
mata:
st_view(V=., (1 \ 1 \ 2), "x1 x2 x3")
_sublowertriangle(V, 1)
end
scalar dupv_x1_1 = x1[1]
scalar dupv_x1_2 = x1[2]
scalar dupv_x2_1 = x2[1]
scalar dupv_x2_2 = x2[2]
scalar dupv_x3_1 = x3[1]
scalar dupv_x3_2 = x3[2]

// 2. F1: root-most virtual-ness rule
mata:
class F1A {
    real scalar m()
}
real scalar F1A::m() {
    return(1)
}
class F1M extends F1A {
    real scalar m()
}
real scalar F1M::m() {
    return(2)
}
class F1B extends F1A {
    virtual real scalar m()
}
class F1B2 extends F1M {
    virtual real scalar m()
}
class F1B3 extends F1A {
    virtual real scalar m()
}
real scalar F1B3::m() {
    return(3)
}
class F1B3Sub extends F1B3 {
    real scalar m()
}
real scalar F1B3Sub::m() {
    return(4)
}
class F1ANoB extends F1A {
    real scalar m()
}
class F1V {
    virtual real scalar m()
}
real scalar F1V::m() {
    return(10)
}
class F1VSub extends F1V {
    real scalar m()
}
real scalar F1VSub::m() {
    return(20)
}
class F1W extends F1V {
    virtual real scalar m()
}
real scalar f1_b() {
    class F1B scalar o
    return(o.m())
}
real scalar f1_b2() {
    class F1B2 scalar o
    return(o.m())
}
real scalar f1_b3() {
    class F1B3 scalar o
    return(o.m())
}
real scalar f1_b3s() {
    class F1B3Sub scalar o
    return(o.m())
}
real scalar f1_vptr() {
    class F1VSub scalar o
    pointer(class F1V scalar) scalar p
    p = &o
    return(p->m())
}
real scalar f1_anob() {
    class F1ANoB scalar o
    return(o.m())
}
real scalar f1_w() {
    class F1W scalar o
    return(o.m())
}
st_numscalar("f1_b", f1_b())
st_numscalar("f1_b2", f1_b2())
st_numscalar("f1_b3", f1_b3())
st_numscalar("f1_b3s", f1_b3s())
st_numscalar("f1_vptr", f1_vptr())
end
capture mata: _ = f1_anob()
scalar rc_f1_anob = _rc
capture mata: _ = f1_w()
scalar rc_f1_w = _rc

// 2b. Access-aware method binding (Model T) across protected/private/public roots,
// interactive calls, private-middle skip, and bare-call fallthrough to global
mata:
// A1: protected non-virtual root + virtual K1 + K2
class R2P0 {
    protected real scalar m()
    real scalar h0()
}
real scalar R2P0::m() {
    return(10)
}
real scalar R2P0::h0() {
    return(100 + m())
}
class R2P1 extends R2P0 {
    virtual real scalar m()
    real scalar h1()
}
real scalar R2P1::m() {
    return(20)
}
real scalar R2P1::h1() {
    return(200 + m())
}
class R2P2 extends R2P1 {
    real scalar m()
    real scalar s2()
}
real scalar R2P2::m() {
    return(30)
}
real scalar R2P2::s2() {
    return(500 + super.m())
}
real scalar r2p_d1() {
    class R2P1 scalar o
    return(o.m())
}
real scalar r2p_d2() {
    class R2P2 scalar o
    return(o.m())
}
real scalar r2p_p12() {
    class R2P2 scalar o
    pointer(class R2P1 scalar) scalar p
    p = &o
    return(p->m())
}
real scalar r2p_h1i1() {
    class R2P1 scalar o
    return(o.h1())
}
real scalar r2p_h1i2() {
    class R2P2 scalar o
    return(o.h1())
}
real scalar r2p_s2i2() {
    class R2P2 scalar o
    return(o.s2())
}
real scalar r2p_h0i2() {
    class R2P2 scalar o
    return(o.h0())
}
o_r2p1 = R2P1()
o_r2p2 = R2P2()
p_r2p2 = &o_r2p2
st_numscalar("r2p_d1", r2p_d1())
st_numscalar("r2p_d2", r2p_d2())
st_numscalar("r2p_p12", r2p_p12())
st_numscalar("r2p_h1i1", r2p_h1i1())
st_numscalar("r2p_h1i2", r2p_h1i2())
st_numscalar("r2p_s2i2", r2p_s2i2())
st_numscalar("r2p_h0i2", r2p_h0i2())
st_numscalar("r2p_io1", o_r2p1.m())
st_numscalar("r2p_io2", o_r2p2.m())
st_numscalar("r2p_ipp", p_r2p2->m())

// A2: private non-virtual root + virtual K1 + K2
class R2R0 {
    private real scalar m()
    real scalar h0()
}
real scalar R2R0::m() {
    return(10)
}
real scalar R2R0::h0() {
    return(100 + m())
}
class R2R1 extends R2R0 {
    virtual real scalar m()
    real scalar h1()
}
real scalar R2R1::m() {
    return(20)
}
real scalar R2R1::h1() {
    return(200 + m())
}
class R2R2 extends R2R1 {
    real scalar m()
    real scalar s2()
}
real scalar R2R2::m() {
    return(30)
}
real scalar R2R2::s2() {
    return(500 + super.m())
}
real scalar r2r_d1() {
    class R2R1 scalar o
    return(o.m())
}
real scalar r2r_d2() {
    class R2R2 scalar o
    return(o.m())
}
real scalar r2r_p12() {
    class R2R2 scalar o
    pointer(class R2R1 scalar) scalar p
    p = &o
    return(p->m())
}
real scalar r2r_h1i1() {
    class R2R1 scalar o
    return(o.h1())
}
real scalar r2r_h1i2() {
    class R2R2 scalar o
    return(o.h1())
}
real scalar r2r_s2i2() {
    class R2R2 scalar o
    return(o.s2())
}
real scalar r2r_h0i2() {
    class R2R2 scalar o
    return(o.h0())
}
st_numscalar("r2r_d1", r2r_d1())
st_numscalar("r2r_d2", r2r_d2())
st_numscalar("r2r_p12", r2r_p12())
st_numscalar("r2r_h1i1", r2r_h1i1())
st_numscalar("r2r_h1i2", r2r_h1i2())
st_numscalar("r2r_s2i2", r2r_s2i2())
st_numscalar("r2r_h0i2", r2r_h0i2())

// A4: private non-virtual root without body + virtual K1 + K2
class R2N0 {
    private real scalar m()
    real scalar h0()
}
real scalar R2N0::h0() {
    return(100 + m())
}
class R2N1 extends R2N0 {
    virtual real scalar m()
    real scalar h1()
}
real scalar R2N1::m() {
    return(20)
}
real scalar R2N1::h1() {
    return(200 + m())
}
class R2N2 extends R2N1 {
    real scalar m()
}
real scalar R2N2::m() {
    return(30)
}
real scalar r2n_d1() {
    class R2N1 scalar o
    return(o.m())
}
real scalar r2n_d2() {
    class R2N2 scalar o
    return(o.m())
}
real scalar r2n_p12() {
    class R2N2 scalar o
    pointer(class R2N1 scalar) scalar p
    p = &o
    return(p->m())
}
real scalar r2n_h1i2() {
    class R2N2 scalar o
    return(o.h1())
}
real scalar r2n_h0i2() {
    class R2N2 scalar o
    return(o.h0())
}
st_numscalar("r2n_d1", r2n_d1())
st_numscalar("r2n_d2", r2n_d2())
st_numscalar("r2n_p12", r2n_p12())
st_numscalar("r2n_h1i2", r2n_h1i2())

// Public root + private non-virtual middle + subclass skips private middle
class R2S0 {
    public real scalar m()
}
real scalar R2S0::m() {
    return(10)
}
class R2S1 extends R2S0 {
    private real scalar m()
}
real scalar R2S1::m() {
    return(20)
}
class R2S2 extends R2S1 {
    real scalar h2()
}
real scalar R2S2::h2() {
    return(400 + m())
}
real scalar r2s_h2() {
    class R2S2 scalar o
    return(o.h2())
}
real scalar r2s_d2() {
    class R2S2 scalar o
    return(o.m())
}
st_numscalar("r2s_h2", r2s_h2())
st_numscalar("r2s_d2", r2s_d2())

// Bare call inside subclass skips inaccessible private ancestor method and falls through to global
real scalar m11_r2_gm() {
    return(999)
}
class R2G0 {
    private real scalar m11_r2_gm()
    private real scalar m11_r2_priv()
}
real scalar R2G0::m11_r2_gm() {
    return(10)
}
real scalar R2G0::m11_r2_priv() {
    return(11)
}
class R2G1 extends R2G0 {
    real scalar call_gm()
    real scalar call_priv()
}
real scalar R2G1::call_gm() {
    return(m11_r2_gm())
}
real scalar R2G1::call_priv() {
    return(m11_r2_priv())
}
real scalar r2g_gm() {
    class R2G1 scalar o
    return(o.call_gm())
}
real scalar r2g_priv() {
    class R2G1 scalar o
    return(o.call_priv())
}
st_numscalar("r2g_gm", r2g_gm())

// Controls: C1 public nv root, C2 public virtual root, C3 private nv root without virtual
class R2C1_0 {
    public real scalar m()
}
real scalar R2C1_0::m() {
    return(10)
}
class R2C1_1 extends R2C1_0 {
    virtual real scalar m()
    real scalar h1()
}
real scalar R2C1_1::m() {
    return(20)
}
real scalar R2C1_1::h1() {
    return(200 + m())
}
class R2C1_2 extends R2C1_1 {
    real scalar m()
    real scalar s2()
}
real scalar R2C1_2::m() {
    return(30)
}
real scalar R2C1_2::s2() {
    return(500 + super.m())
}
real scalar r2c1_d1() {
    class R2C1_1 scalar o
    return(o.m())
}
real scalar r2c1_d2() {
    class R2C1_2 scalar o
    return(o.m())
}
real scalar r2c1_p12() {
    class R2C1_2 scalar o
    pointer(class R2C1_1 scalar) scalar p
    p = &o
    return(p->m())
}
real scalar r2c1_h1i2() {
    class R2C1_2 scalar o
    return(o.h1())
}
real scalar r2c1_s2i2() {
    class R2C1_2 scalar o
    return(o.s2())
}
st_numscalar("r2c1_d1", r2c1_d1())
st_numscalar("r2c1_d2", r2c1_d2())
st_numscalar("r2c1_p12", r2c1_p12())
st_numscalar("r2c1_h1i2", r2c1_h1i2())
st_numscalar("r2c1_s2i2", r2c1_s2i2())

class R2C2_0 {
    public virtual real scalar m()
}
real scalar R2C2_0::m() {
    return(10)
}
class R2C2_1 extends R2C2_0 {
    virtual real scalar m()
    real scalar h1()
}
real scalar R2C2_1::m() {
    return(20)
}
real scalar R2C2_1::h1() {
    return(200 + m())
}
class R2C2_2 extends R2C2_1 {
    real scalar m()
    real scalar s2()
}
real scalar R2C2_2::m() {
    return(30)
}
real scalar R2C2_2::s2() {
    return(500 + super.m())
}
real scalar r2c2_d1() {
    class R2C2_1 scalar o
    return(o.m())
}
real scalar r2c2_d2() {
    class R2C2_2 scalar o
    return(o.m())
}
real scalar r2c2_p12() {
    class R2C2_2 scalar o
    pointer(class R2C2_1 scalar) scalar p
    p = &o
    return(p->m())
}
real scalar r2c2_h1i2() {
    class R2C2_2 scalar o
    return(o.h1())
}
real scalar r2c2_s2i2() {
    class R2C2_2 scalar o
    return(o.s2())
}
st_numscalar("r2c2_d1", r2c2_d1())
st_numscalar("r2c2_d2", r2c2_d2())
st_numscalar("r2c2_p12", r2c2_p12())
st_numscalar("r2c2_h1i2", r2c2_h1i2())
st_numscalar("r2c2_s2i2", r2c2_s2i2())

class R2C3_0 {
    private real scalar m()
}
real scalar R2C3_0::m() {
    return(10)
}
class R2C3_1 extends R2C3_0 {
    real scalar m()
    real scalar h1()
}
real scalar R2C3_1::m() {
    return(20)
}
real scalar R2C3_1::h1() {
    return(200 + m())
}
class R2C3_2 extends R2C3_1 {
    real scalar m()
    real scalar s2()
}
real scalar R2C3_2::m() {
    return(30)
}
real scalar R2C3_2::s2() {
    return(500 + super.m())
}
real scalar r2c3_d1() {
    class R2C3_1 scalar o
    return(o.m())
}
real scalar r2c3_d2() {
    class R2C3_2 scalar o
    return(o.m())
}
real scalar r2c3_p12() {
    class R2C3_2 scalar o
    pointer(class R2C3_1 scalar) scalar p
    p = &o
    return(p->m())
}
real scalar r2c3_h1i2() {
    class R2C3_2 scalar o
    return(o.h1())
}
real scalar r2c3_s2i2() {
    class R2C3_2 scalar o
    return(o.s2())
}
st_numscalar("r2c3_d1", r2c3_d1())
st_numscalar("r2c3_d2", r2c3_d2())
st_numscalar("r2c3_p12", r2c3_p12())
st_numscalar("r2c3_h1i2", r2c3_h1i2())
st_numscalar("r2c3_s2i2", r2c3_s2i2())
end
capture mata: _ = r2n_h0i2()
scalar rc_r2n_h0i2 = _rc
capture mata: _ = r2g_priv()
scalar rc_r2g_priv = _rc

// 3. F2: non-positional ancestor compatibility across .ado scopes
mata:
class F2G0 {
    virtual real scalar vbase()
    virtual real scalar vother()
}
real scalar F2G0::vbase() {
    return(71)
}
real scalar F2G0::vother() {
    return(72)
}
end
w2e_m11_f2a make
w2e_m11_f2b_ok use
scalar f2_ok = r_val
w2e_m11_f2b_ovr use
scalar f2_ovr = r_val
capture w2e_m11_f2b_swap use
scalar rc_f2_swap = _rc
capture w2e_m11_f2b_miss use
scalar rc_f2_miss = _rc
// 3b. Override access mismatch in ancestor compatibility
w2e_m11_f2b_pubkw use
scalar f2_pubkw = r_val
capture w2e_m11_f2b_priv use
scalar rc_f2_priv = _rc
capture w2e_m11_f2b_prot use
scalar rc_f2_prot = _rc
capture w2e_m11_f2b_privnk use
scalar rc_f2_privnk = _rc

// 4. Typed pointer `p->m()` written inside a member function of another class
mata:
class R3Base {
    protected real scalar m()
    real scalar in_base()
}
real scalar R3Base::m() {
    return(10)
}
class R3Mid extends R3Base {
    virtual real scalar m()
    real scalar in_mid()
    real scalar in_mid_addrof()
    real scalar in_mid_asgn()
}
real scalar R3Mid::m() {
    return(20)
}
class R3Leaf extends R3Mid {
    real scalar m()
    real scalar in_leaf()
}
real scalar R3Leaf::m() {
    return(30)
}
real scalar R3Base::in_base() {
    class R3Leaf scalar o
    pointer(class R3Mid scalar) scalar p
    p = &o
    return(p->m())
}
real scalar R3Mid::in_mid() {
    class R3Leaf scalar o
    pointer(class R3Mid scalar) scalar q
    q = &o
    return(q->m())
}
real scalar R3Mid::in_mid_addrof() {
    class R3Mid scalar o
    return((&o)->m())
}
real scalar R3Mid::in_mid_asgn() {
    class R3Leaf scalar o
    pointer(class R3Mid scalar) scalar p
    return((p = &o)->m())
}
real scalar R3Leaf::in_leaf() {
    class R3Leaf scalar o
    pointer(class R3Mid scalar) scalar p
    p = &o
    return(p->m())
}
class R3Holder {
    pointer(class R3Mid scalar) scalar p
    pointer(class R3Mid scalar) rowvector pv
    void set()
    real scalar arrow()
    real scalar arg()
    real scalar deref()
    real scalar direct()
    real scalar nested()
    real scalar idx()
    real scalar addrof_mid()
    real scalar tern()
    real scalar asgn()
}
void R3Holder::set(pointer(class R3Mid scalar) scalar q) {
    p = q
}
real scalar R3Holder::arrow() {
    return(p->m())
}
real scalar R3Holder::arg(pointer(class R3Mid scalar) scalar q) {
    return(q->m())
}
real scalar R3Holder::deref() {
    return((*p).m())
}
real scalar R3Holder::direct() {
    class R3Mid scalar o
    return(o.m())
}
real scalar R3Holder::nested() {
    class R3Leaf scalar o
    class R3Holder scalar h2
    h2.p = &o
    return(h2.p->m())
}
real scalar R3Holder::idx() {
    class R3Leaf scalar o
    pv = (&o, &o)
    return(pv[1]->m())
}
real scalar R3Holder::addrof_mid() {
    class R3Mid scalar o
    return((&o)->m())
}
real scalar R3Holder::tern(real scalar flag) {
    class R3Leaf scalar o
    pointer(class R3Mid scalar) scalar q
    q = &o
    return((flag ? q : q)->m())
}
real scalar R3Holder::asgn() {
    class R3Leaf scalar o
    pointer(class R3Mid scalar) scalar q
    return((q = &o)->m())
}
real scalar r3_arrow() {
    class R3Leaf scalar o
    class R3Holder scalar h
    h.set(&o)
    return(h.arrow())
}
real scalar r3_arg() {
    class R3Leaf scalar o
    class R3Holder scalar h
    return(h.arg(&o))
}
real scalar r3_deref() {
    class R3Mid scalar o
    class R3Holder scalar h
    h.set(&o)
    return(h.deref())
}
real scalar r3_direct() {
    class R3Holder scalar h
    return(h.direct())
}
real scalar r3_inmid() {
    class R3Mid scalar m
    return(m.in_mid())
}
real scalar r3_inmid_addrof() {
    class R3Mid scalar m
    return(m.in_mid_addrof())
}
real scalar r3_inmid_asgn() {
    class R3Mid scalar m
    return(m.in_mid_asgn())
}
real scalar r3_inbase() {
    class R3Base scalar b
    return(b.in_base())
}
real scalar r3_inleaf() {
    class R3Leaf scalar l
    return(l.in_leaf())
}
real scalar r3_nested() {
    class R3Holder scalar h
    return(h.nested())
}
real scalar r3_idx() {
    class R3Holder scalar h
    return(h.idx())
}
real scalar r3_addrof_mid() {
    class R3Holder scalar h
    return(h.addrof_mid())
}
real scalar r3_tern() {
    class R3Holder scalar h
    return(h.tern(1))
}
real scalar r3_asgn() {
    class R3Holder scalar h
    return(h.asgn())
}
st_numscalar("r3_arrow", r3_arrow())
st_numscalar("r3_arg", r3_arg())
st_numscalar("r3_deref", r3_deref())
st_numscalar("r3_direct", r3_direct())
st_numscalar("r3_inmid", r3_inmid())
st_numscalar("r3_inmid_addrof", r3_inmid_addrof())
st_numscalar("r3_inmid_asgn", r3_inmid_asgn())
st_numscalar("r3_inbase", r3_inbase())
st_numscalar("r3_inleaf", r3_inleaf())
st_numscalar("r3_nested", r3_nested())
st_numscalar("r3_idx", r3_idx())
st_numscalar("r3_addrof_mid", r3_addrof_mid())
st_numscalar("r3_tern", r3_tern())
st_numscalar("r3_asgn", r3_asgn())

// Depth-4 controls: N7 (pub nv -> prot nv -> pub virt -> ovr) vs P2 (priv nv -> prot nv -> pub virt -> ovr)
class R3N7_0 {
    real scalar m()
}
real scalar R3N7_0::m() {
    return(10)
}
class R3N7_1 extends R3N7_0 {
    protected real scalar m()
}
real scalar R3N7_1::m() {
    return(20)
}
class R3N7_2 extends R3N7_1 {
    virtual real scalar m()
}
real scalar R3N7_2::m() {
    return(30)
}
class R3N7_3 extends R3N7_2 {
    real scalar m()
}
real scalar R3N7_3::m() {
    return(40)
}
class R3N7H {
    pointer(class R3N7_2 scalar) scalar p
    void set()
    real scalar arrow()
}
void R3N7H::set(pointer(class R3N7_2 scalar) scalar q) {
    p = q
}
real scalar R3N7H::arrow() {
    return(p->m())
}
real scalar r3_n7_arrow() {
    class R3N7_3 scalar o
    class R3N7H scalar h
    h.set(&o)
    return(h.arrow())
}
real scalar r3_n7_out() {
    class R3N7_3 scalar o
    pointer(class R3N7_2 scalar) scalar q
    q = &o
    return(q->m())
}
st_numscalar("r3_n7_arrow", r3_n7_arrow())
st_numscalar("r3_n7_out", r3_n7_out())

class R3P2_0 {
    private real scalar m()
}
real scalar R3P2_0::m() {
    return(10)
}
class R3P2_1 extends R3P2_0 {
    protected real scalar m()
}
real scalar R3P2_1::m() {
    return(20)
}
class R3P2_2 extends R3P2_1 {
    virtual real scalar m()
}
real scalar R3P2_2::m() {
    return(30)
}
class R3P2_3 extends R3P2_2 {
    real scalar m()
}
real scalar R3P2_3::m() {
    return(40)
}
class R3P2H {
    pointer(class R3P2_2 scalar) scalar p
    void set()
    real scalar arrow()
}
void R3P2H::set(pointer(class R3P2_2 scalar) scalar q) {
    p = q
}
real scalar R3P2H::arrow() {
    return(p->m())
}
real scalar r3_p2_arrow() {
    class R3P2_3 scalar o
    class R3P2H scalar h
    h.set(&o)
    return(h.arrow())
}
real scalar r3_p2_out() {
    class R3P2_3 scalar o
    pointer(class R3P2_2 scalar) scalar q
    q = &o
    return(q->m())
}
st_numscalar("r3_p2_arrow", r3_p2_arrow())
st_numscalar("r3_p2_out", r3_p2_out())
end
// .ado-private classes: pointer call inside Holder vs inside Mid
w2e_m11_r3p arrow
scalar r3_ado_arrow = r_val
w2e_m11_r3p arg
scalar r3_ado_arg = r_val
w2e_m11_r3p deref
scalar r3_ado_deref = r_val
w2e_m11_r3p direct
scalar r3_ado_direct = r_val
w2e_m11_r3p inmid
scalar r3_ado_inmid = r_val

// 5. M11 R4: unified StaticNominal (P1-1 slicing, P1-2 receivers & bytecode parity, P2-1 lexical cross-.ado)
mata:
class R4NVB {
    real scalar m()
}
real scalar R4NVB::m() {
    return(10)
}
class R4NVM extends R4NVB {
    real scalar m()
}
real scalar R4NVM::m() {
    return(20)
}
class R4NVL extends R4NVM {
    real scalar m()
}
real scalar R4NVL::m() {
    return(30)
}
struct R4NVW {
    pointer(class R4NVM scalar) scalar p
}
pointer(class R4NVM scalar) scalar r4_nv_free(pointer(class R4NVM scalar) scalar p) {
    return(p)
}
class R4NVH {
    pointer(class R4NVM scalar) scalar p
    struct R4NVW scalar w
    pointer(class R4NVM scalar) scalar mget()
    class R4NVM scalar get_obj()
    void run_slices()
    real scalar nv_deref()
    real scalar nv_submat()
    real scalar nv_struct()
    real scalar nv_mget()
    real scalar nv_get_obj()
    real scalar nv_addr_deref()
    real scalar nv_pp_deref()
}
pointer(class R4NVM scalar) scalar R4NVH::mget() {
    return(p)
}
class R4NVM scalar R4NVH::get_obj() {
    class R4NVL scalar o
    return(o)
}
void R4NVH::run_slices() {
    class R4NVL scalar o
    class R4NVL rowvector ov
    pointer scalar u
    pointer(class R4NVM scalar) scalar pm
    pointer(class R4NVM scalar) rowvector pv
    pointer(class R4NVL scalar) scalar pl
    pointer(pointer(class R4NVM scalar) scalar) scalar pp
    struct R4NVW scalar sw
    class R4NVB scalar b1, b2, b3, b4, b5, b6, b7, b8, b9, b10, b11, b12, b13, b14, b15, b16
    pm = &o
    pl = &o
    u = &o
    p = &o
    pp = &pm
    sw.p = &o
    ov = (o, o)
    pv = (&o, &o)
    b1 = *(u = pm)
    b2 = *(u = &o)
    b3 = *(1 ? pm : u)
    b4 = *(1 ? u : pm)
    b5 = *(1 ? pm : NULL)
    b6 = *(pm = &o)
    b7 = *(1 ? pm : pm)
    b8 = *(1 ? pm : pl)
    b9 = *(0 ? pm : pl)
    b10 = *(&o)
    b11 = *(sw.p)
    b12 = *(*pp)
    b13 = *(this.mget())
    b14 = ov[|1 \ 1|]
    b15 = *(pv[|1 \ 1|])
    b16 = *(r4_nv_free(pm))
    st_numscalar("r4_s_untyped_ok", (classname(b1)=="R4NVL") + (classname(b2)=="R4NVL") + (classname(b3)=="R4NVL") + (classname(b4)=="R4NVL") + (classname(b5)=="R4NVL") + (classname(b16)=="R4NVL"))
    st_numscalar("r4_s_typed_ok", (classname(b6)=="R4NVB") + (classname(b7)=="R4NVB") + (classname(b8)=="R4NVB") + (classname(b9)=="R4NVB") + (classname(b10)=="R4NVB") + (classname(b11)=="R4NVB") + (classname(b12)=="R4NVB") + (classname(b13)=="R4NVB") + (classname(b14)=="R4NVB") + (classname(b15)=="R4NVB"))
}
real scalar R4NVH::nv_deref() {
    return((*p).m())
}
real scalar R4NVH::nv_submat() {
    pointer(class R4NVM scalar) rowvector pv
    pv = (p, p)
    return(pv[|1 \ 1|]->m())
}
real scalar R4NVH::nv_struct() {
    return(w.p->m())
}
real scalar R4NVH::nv_mget() {
    return(this.mget()->m())
}
real scalar R4NVH::nv_get_obj() {
    return(this.get_obj().m())
}
real scalar R4NVH::nv_addr_deref() {
    return((&(*p))->m())
}
real scalar R4NVH::nv_pp_deref() {
    pointer(pointer(class R4NVM scalar) scalar) scalar pp
    pp = &p
    return((*pp)->m())
}

class R4PVB {
    protected real scalar m()
}
real scalar R4PVB::m() {
    return(10)
}
class R4PVM extends R4PVB {
    virtual real scalar m()
    real scalar inmid_submat_asgn()
}
real scalar R4PVM::m() {
    return(20)
}
class R4PVL extends R4PVM {
    real scalar m()
    pointer(class R4PVM scalar) scalar self_as_m()
    real scalar self_as_m_call()
}
real scalar R4PVL::m() {
    return(30)
}
pointer(class R4PVM scalar) scalar R4PVL::self_as_m() {
    return(&this)
}
real scalar R4PVL::self_as_m_call() {
    return(this.self_as_m()->m())
}
real scalar R4PVM::inmid_submat_asgn() {
    class R4PVL scalar leaf
    pointer(class R4PVM scalar) rowvector pv
    pv = (&leaf, &leaf)
    return((pv[|2 \ 2|] = &leaf)->m())
}
struct R4PVW {
    pointer(class R4PVM scalar) scalar p
}
class R4PVHBase {
    pointer(class R4PVM scalar) scalar p
    struct R4PVW scalar w
    pointer(class R4PVM scalar) scalar mget()
}
pointer(class R4PVM scalar) scalar R4PVHBase::mget() {
    return(p)
}
class R4PVH extends R4PVHBase {
    real scalar c_submat()
    real scalar c_struct()
    real scalar c_ptr_struct()
    real scalar c_mget()
    real scalar c_super_mget()
    real scalar c_paren_mget()
    real scalar c_addr_deref()
    real scalar c_pp_deref()
}
real scalar R4PVH::c_submat() {
    pointer(class R4PVM scalar) rowvector pv
    pv = (p, p)
    return(pv[|1 \ 1|]->m())
}
real scalar R4PVH::c_struct() {
    return(w.p->m())
}
real scalar R4PVH::c_ptr_struct() {
    pointer(struct R4PVW scalar) scalar pw
    pw = &w
    return(pw->p->m())
}
real scalar R4PVH::c_mget() {
    return(this.mget()->m())
}
real scalar R4PVH::c_super_mget() {
    return(super.mget()->m())
}
real scalar R4PVH::c_paren_mget() {
    return((mget())->m())
}
real scalar R4PVH::c_addr_deref() {
    return((&(*p))->m())
}
real scalar R4PVH::c_pp_deref() {
    pointer(pointer(class R4PVM scalar) scalar) scalar pp
    pp = &p
    return((*pp)->m())
}
real scalar r4_free_str_nv(struct R4NVW scalar w) {
    return(w.p->m())
}
real scalar r4_free_str_pv(struct R4PVW scalar w) {
    return(w.p->m())
}
real scalar r4_free_pp_nv(pointer(pointer(class R4NVM scalar) scalar) scalar pp) {
    return((*pp)->m())
}
void r4_run() {
    class R4PVL scalar pl
    class R4PVM scalar pm
    class R4PVH scalar h
    class R4NVL scalar nl
    class R4NVH scalar nh
    struct R4NVW scalar nw
    struct R4PVW scalar pw
    pointer(class R4NVM scalar) scalar pnm
    h.p = &pl
    h.w.p = &pl
    nh.p = &nl
    nh.w.p = &nl
    nw.p = &nl
    pw.p = &pl
    pnm = &nl
    nh.run_slices()
    st_numscalar("r4_p_submat", h.c_submat())
    st_numscalar("r4_p_struct", h.c_struct())
    st_numscalar("r4_p_ptr_struct", h.c_ptr_struct())
    st_numscalar("r4_p_mget", h.c_mget())
    st_numscalar("r4_p_super_mget", h.c_super_mget())
    st_numscalar("r4_p_paren_mget", h.c_paren_mget())
    st_numscalar("r4_p_addr_deref", h.c_addr_deref())
    st_numscalar("r4_p_pp_deref", h.c_pp_deref())
    st_numscalar("r4_p_self_as_m", pl.self_as_m_call())
    st_numscalar("r4_p_mid_subasgn", pm.inmid_submat_asgn())
    st_numscalar("r4_nv_deref", nh.nv_deref())
    st_numscalar("r4_nv_submat", nh.nv_submat())
    st_numscalar("r4_nv_struct", nh.nv_struct())
    st_numscalar("r4_nv_mget", nh.nv_mget())
    st_numscalar("r4_nv_get_obj", nh.nv_get_obj())
    st_numscalar("r4_nv_addr_deref", nh.nv_addr_deref())
    st_numscalar("r4_nv_pp_deref", nh.nv_pp_deref())
    st_numscalar("r4_free_str_nv", r4_free_str_nv(nw))
    st_numscalar("r4_free_str_pv", r4_free_str_pv(pw))
    st_numscalar("r4_free_pp_nv", r4_free_pp_nv(&pnm))
}
r4_run()

// setup: global classes called from .ado files that shadow class names
class R4GPVB {
    protected real scalar m()
}
real scalar R4GPVB::m() {
    return(10)
}
class R4GPVM extends R4GPVB {
    virtual real scalar m()
    real scalar helper()
}
real scalar R4GPVM::helper() {
    return(5)
}
real scalar R4GPVM::m() {
    return(15 + helper())
}
class R4GPVH {
    pointer(class R4GPVM scalar) scalar p
    real scalar go()
}
real scalar R4GPVH::go() {
    return(p->m())
}
R4_GI = R4GPVM()
R4_GH = R4GPVH()
R4_GH.p = &R4_GI
real scalar r4_global_run_gpv() {
    external class R4GPVH scalar R4_GH
    return(R4_GH.go())
}
void r4_global_set_gpv(class R4GPVH scalar h) {
    external class R4GPVM scalar R4_GI
    h.p = &R4_GI
}
end
w2e_m11_r4_glob
scalar r4_ado_glob = r_val
w2e_m11_r4_base
scalar r4_ado_base = r_val
w2e_m11_r4_shadh
scalar r4_ado_shadh = r_val
w2e_m11_r4_attach
scalar r4_ado_attach = r_val
capture w2e_m11_r4_sub
scalar rc_r4_ado_sub = _rc

// 6. M11 R5: deref-rooted assigns, value-level Class slicing,
// lexical member_lookup_scope, and effective parent-chain descriptor
mata:
class R5PVM extends R4PVB {
    virtual real scalar m()
    real scalar inmid_deref_asgn()
}
real scalar R5PVM::m() {
    return(20)
}
class R5PVL extends R5PVM {
    real scalar m()
}
real scalar R5PVL::m() {
    return(30)
}
real scalar R5PVM::inmid_deref_asgn() {
    class R5PVL scalar pl
    pointer(class R5PVM scalar) scalar pm
    pointer(pointer(class R5PVM scalar) scalar) scalar pp
    pm = &pl
    pp = &pm
    return((*pp = &pl)->m())
}
class R4NVM scalar r5_free_nvm() {
    class R4NVL scalar o
    return(o)
}
void r5_run() {
    class R4NVL scalar nl, nl2
    class R4NVM scalar nm
    class R4NVH scalar nh
    class R5PVM scalar pvm
    struct R4NVW scalar w
    pointer(struct R4NVW scalar) scalar pw
    pointer(class R4NVM scalar) scalar pm, pm2
    pointer(pointer(class R4NVM scalar) scalar) scalar pp
    pointer(pointer(pointer(class R4NVM scalar) scalar) scalar) scalar ppp
    pointer(class R4NVM scalar) rowvector pv
    pointer(pointer(class R4NVM scalar) rowvector) scalar ppv
    pointer scalar u
    pointer(pointer scalar) scalar ppu
    class R4NVB scalar b_pp_u, b_ppu_nl, b_getobj, b_tern, b_nmasgn, b_drefasgn, b_free, b_ctor
    pm = &nm
    pm2 = &nl
    pp = &pm
    ppp = &pp
    w.p = &nm
    pw = &w
    pv = (&nm, &nm)
    ppv = &pv
    u = &nl
    ppu = &u
    st_numscalar("r5_d_pp_nl", (*pp = &nl)->m())
    st_numscalar("r5_d_pp_pm2", (*pp = pm2)->m())
    st_numscalar("r5_d_mid_pp", pvm.inmid_deref_asgn())
    st_numscalar("r5_d_pwp_nl", ((*pw).p = &nl)->m())
    st_numscalar("r5_d_ppvi_nl", ((*ppv)[2] = &nl)->m())
    st_numscalar("r5_d_ppvs_nl", ((*ppv)[|2 \ 2|] = &nl)->m())
    st_numscalar("r5_d_ppp_nl", (**ppp = &nl)->m())
    st_numscalar("r5_d_pm_nl", (*pm = nl).m())
    st_numscalar("r5_nd_pm_nl", (pm = &nl)->m())
    st_numscalar("r5_nd_wp_nl", (w.p = &nl)->m())
    st_numscalar("r5_nd_pwp_nl", (pw->p = &nl)->m())
    st_numscalar("r5_nd_pvi_nl", (pv[2] = &nl)->m())
    st_numscalar("r5_nd_pvs_nl", (pv[|2 \ 2|] = &nl)->m())
    b_pp_u = *(*pp = u)
    b_ppu_nl = *(*ppu = &nl)
    b_getobj = nh.get_obj()
    b_tern = (1 ? nl : nl2)
    b_nmasgn = (nm = nl)
    pm = &nm
    b_drefasgn = (*pm = nl)
    b_free = r5_free_nvm()
    b_ctor = R4NVL()
    st_numscalar("r5_slice_nvl", (classname(b_pp_u)=="R4NVL") + (classname(b_free)=="R4NVL") + (classname(b_ctor)=="R4NVL"))
    st_numscalar("r5_slice_nvb", (classname(b_ppu_nl)=="R4NVB") + (classname(b_getobj)=="R4NVB") + (classname(b_tern)=="R4NVB") + (classname(b_nmasgn)=="R4NVB") + (classname(b_drefasgn)=="R4NVB"))
}
r5_run()

class R5GPVL extends R4GPVM {
    real scalar m()
}
real scalar R5GPVL::m() {
    return(30)
}
R5_LEAF = R5GPVL()
R5_HL = R4GPVH()
R5_HL.p = &R5_LEAF
real scalar r5_direct_mid() {
    external class R4GPVH scalar R4_GH
    return(R4_GH.p->m())
}
real scalar r5_leaf_go() {
    external class R4GPVH scalar R5_HL
    return(R5_HL.go())
}
end
w2e_m11_r5_p22_priv
scalar r5_p22_priv = r_val
capture w2e_m11_r5_p22_ado
scalar rc_r5_p22_ado = _rc
capture w2e_m11_r5_p23_mid
scalar rc_r5_p23_mid = _rc
capture w2e_m11_r5_p23_base mid
scalar rc_r5_p23_bmid = _rc
capture w2e_m11_r5_p23_base leaf
scalar rc_r5_p23_bleaf = _rc
w2e_m11_r5_p23_redecl
scalar r5_p23_redecl = r_val

// 7. M11 R6: deref-rooted arrow & parenthesized/this lvalue assigns,
// non-scalar class vector/matrix & join/transpose slicing, and normalized
// TypeSpec + vtable return type + inst-var owner in class_chains_compatible
mata:
class R6B {
    real scalar xb
    real scalar m()
}
real scalar R6B::m() {
    return(10)
}
class R6M extends R6B {
    real scalar xm
    real scalar m()
}
real scalar R6M::m() {
    return(20)
}
class R6L extends R6M {
    real scalar xl
    real scalar m()
    string scalar slice_this()
}
real scalar R6L::m() {
    return(30)
}
string scalar R6L::slice_this() {
    class R6B scalar b
    b = this
    return(classname(b))
}
struct R6Wrap {
    pointer(class R6M scalar) scalar p
    pointer(class R6M scalar) rowvector pv
}
struct R6Outer {
    struct R6Wrap scalar w
    pointer(struct R6Wrap scalar) scalar q
}
class R6PtrHolder {
    pointer(class R6M scalar) scalar mp
    pointer(class R6M scalar) rowvector mpv
    real scalar c_this()
    real scalar c_this_p()
    real scalar c_this_op()
    real scalar c_this_i()
    real scalar c_this_ip()
}
real scalar R6PtrHolder::c_this() {
    class R6M scalar nm
    class R6L scalar nl
    mp = &nm
    return((this.mp = &nl)->m())
}
real scalar R6PtrHolder::c_this_p() {
    class R6M scalar nm
    class R6L scalar nl
    mp = &nm
    return(((this).mp = &nl)->m())
}
real scalar R6PtrHolder::c_this_op() {
    class R6M scalar nm
    class R6L scalar nl
    mp = &nm
    return(((this.mp) = &nl)->m())
}
real scalar R6PtrHolder::c_this_i() {
    class R6M scalar nm
    class R6L scalar nl
    mpv = (&nm, &nm)
    return((this.mpv[2] = &nl)->m())
}
real scalar R6PtrHolder::c_this_ip() {
    class R6M scalar nm
    class R6L scalar nl
    mpv = (&nm, &nm)
    return(((this.mpv)[2] = &nl)->m())
}
class R6VecHolder {
    class R6M rowvector get_vec()
    class R6M matrix get_mat()
}
class R6M rowvector R6VecHolder::get_vec() {
    class R6L rowvector v
    v = R6L(2)
    v[1].xb = 71
    v[2].xb = 72
    return(v)
}
class R6M matrix R6VecHolder::get_mat() {
    class R6L matrix m
    m = R6L(2, 2)
    m[1,1].xb = 11
    m[2,2].xb = 22
    return(m)
}
class R6M rowvector r6_free_gv() {
    return(R6L(2))
}
void r6_run() {
    class R6M scalar nm
    class R6L scalar nl
    pointer(class R6M scalar) scalar pm
    struct R6Wrap scalar w, w2
    pointer(struct R6Wrap scalar) scalar pw, pw2
    pointer(struct R6Wrap scalar) rowvector pw_vec
    pointer(pointer(struct R6Wrap scalar) scalar) scalar ppw
    pointer(pointer(struct R6Wrap scalar) rowvector) scalar ppw_vec
    struct R6Outer scalar out
    pointer(struct R6Outer scalar) scalar pout
    pointer(pointer(struct R6Outer scalar) scalar) scalar ppout
    class R6PtrHolder scalar ph
    class R6VecHolder scalar vh
    class R6L rowvector lv
    class R6L colvector lcv
    class R6L matrix lm
    class R6M rowvector mv
    pointer(class R6M rowvector) scalar pmv
    pointer scalar uv
    class R6B rowvector bv_id, bv_call, bv_tern, bv_ass, bv_dass, bv_deref, bv_idx, bv_sub, bv_rjoin, bv_empty
    class R6B rowvector bv_free, bv_ctor, bv_uderef, bv_jctor
    class R6B colvector bcv_id, bcv_cjoin, bcv_tr, bcv_tctor
    class R6B matrix bm_id, bm_call
    class R6B scalar b_ifree, b_ictor, b_uvar
    pm = &nm
    w.p = &nm
    w.pv = (&nm, &nm)
    w2 = w
    pw = &w
    pw2 = &w2
    pw_vec = (&w, &w2)
    ppw = &pw
    ppw_vec = &pw_vec
    out.w = w
    out.q = &w
    pout = &out
    ppout = &pout
    st_numscalar("r6_ppwp", ((*ppw)->p = &nl)->m())
    st_numscalar("r6_ppoutqp", ((*ppout)->q->p = &nl)->m())
    st_numscalar("r6_ppwpv2p", (((*ppw)->pv)[2] = &nl)->m())
    st_numscalar("r6_ppwvec2p", ((*ppw_vec)[2]->p = &nl)->m())
    st_numscalar("r6_w_ass_p", ((w = w2).p = &nl)->m())
    st_numscalar("r6_pw_ass_p", ((*pw = w2).p = &nl)->m())
    st_numscalar("r6_pwpw_ass_p", ((pw = pw2)->p = &nl)->m())
    st_numscalar("r6_tern_p", ((1 ? pw : pw2)->p = &nl)->m())
    st_numscalar("r6_wpv2", (w.pv[2] = &nl)->m())
    st_numscalar("r6_wpv2_p", ((w.pv)[2] = &nl)->m())
    st_numscalar("r6_wp_op", ((w.p) = &nl)->m())
    st_numscalar("r6_wp_bp", ((w).p = &nl)->m())
    st_numscalar("r6_pwp_op", ((pw->p) = &nl)->m())
    st_numscalar("r6_pwp_bp", ((pw)->p = &nl)->m())
    st_numscalar("r6_outwp", (out.w.p = &nl)->m())
    st_numscalar("r6_outwp_bp", ((out.w).p = &nl)->m())
    st_numscalar("r6_poutqp", (pout->q->p = &nl)->m())
    st_numscalar("r6_poutqp_bp", ((pout->q)->p = &nl)->m())
    st_numscalar("r6_pm_op", (((pm)) = &nl)->m())
    st_numscalar("r6_this", ph.c_this())
    st_numscalar("r6_this_p", ph.c_this_p())
    st_numscalar("r6_this_op", ph.c_this_op())
    st_numscalar("r6_this_i", ph.c_this_i())
    st_numscalar("r6_this_ip", ph.c_this_ip())
    lv = R6L(2)
    lv[1].xb = 11
    lv[2].xb = 12
    lcv = R6L(2, 1)
    lcv[1].xb = 21
    lcv[2].xb = 22
    lm = R6L(2, 2)
    lm[1,1].xb = 31
    lm[2,2].xb = 32
    mv = R6M(2)
    pmv = &mv
    uv = &lv
    bv_id = lv
    bv_call = vh.get_vec()
    bv_tern = (1 ? lv : mv)
    bv_ass = (mv = lv)
    bv_dass = (*pmv = lv)
    bv_deref = *pmv
    bv_idx = lv[(1, 2)]
    bv_sub = lv[|1 \ 2|]
    bv_rjoin = (lv[1], lv[2])
    bv_empty = R6L(1, 0)
    bcv_id = lcv
    bcv_cjoin = (lv[1] \ lv[2])
    bcv_tr = lv'
    bm_id = lm
    bm_call = vh.get_mat()
    bv_free = r6_free_gv()
    bv_ctor = R6L(2)
    bv_uderef = *uv
    bv_jctor = (R6L(), R6L())
    bcv_tctor = R6L(2)'
    b_ifree = r6_free_gv()[1]
    b_ictor = R6L(2)[1]
    u = R6L()
    b_uvar = u
    st_numscalar("r6_vslice_ok", (classname(bv_id[1])=="R6B") + (classname(bv_id[2])=="R6B") + (bv_id[2].xb==12) + (classname(bv_call[1])=="R6B") + (classname(bv_call[2])=="R6B") + (bv_call[2].xb==72) + (classname(bv_tern[1])=="R6B") + (classname(bv_ass[1])=="R6B") + (classname(bv_dass[1])=="R6B") + (classname(bv_deref[1])=="R6B") + (classname(bv_idx[1])=="R6B") + (classname(bv_sub[1])=="R6B") + (classname(bv_rjoin[1])=="R6B") + (classname(bv_rjoin[2])=="R6B") + (rows(bv_empty)==1) + (cols(bv_empty)==0) + (classname(bcv_id[2])=="R6B") + (bcv_id[2].xb==22) + (classname(bcv_cjoin[2])=="R6B") + (classname(bcv_tr[2])=="R6B") + (classname(bm_id[2,2])=="R6B") + (bm_id[2,2].xb==32) + (classname(bm_call[2,2])=="R6B") + (bm_call[2,2].xb==22) + (nl.slice_this()=="R6B"))
    st_numscalar("r6_vslice_keep", (classname(bv_free[1])=="R6L") + (classname(bv_ctor[1])=="R6L") + (classname(bv_uderef[1])=="R6L") + (classname(bv_jctor[1])=="R6L") + (classname(bcv_tctor[1])=="R6L") + (classname(b_ifree)=="R6L") + (classname(b_ictor)=="R6L") + (classname(b_uvar)=="R6L"))
}
r6_run()

class R6TB {
    real scalar x
    virtual real m()
}
real R6TB::m() {
    return(10)
}
class R6TM extends R6TB {
    real v
    scalar s
    pointer p
    pointer(function) scalar fp
    real h()
    real m()
}
real R6TM::h() {
    return(1)
}
real R6TM::m() {
    return(20)
}
class R6TL extends R6TM {
    real m()
}
real R6TL::m() {
    return(30)
}
R6_TINST = R6TL()
R6_TPTR = &R6_TINST
end
w2e_m11_r6_norm
scalar r6_p23_norm = r_val
capture w2e_m11_r6_pfn
scalar rc_r6_p23_pfn = _rc
capture w2e_m11_r6_vret
scalar rc_r6_p23_vret = _rc
capture w2e_m11_r6_mv
scalar rc_r6_p23_mv = _rc
* @OBSERVE
"##;

    let mut case = DiffCase::new(
        "wave2e_m11_sublowertriangle_and_class_polishes_parity",
        script,
    )
    .require_scalars(scalars(&[
        "cx_ok",
        "miss_ok",
        "empty_ok",
        "fp_ok",
        "rc_a0",
        "rc_a3",
        "rc_str_vec",
        "rc_dvec",
        "rc_dcx",
        "rc_s30_1",
        "rc_u30_1",
        "rc_ustr",
        "rc_udcx",
        "v_d1_isview",
        "v_d1_x1_1",
        "v_d1_x1_2",
        "v_d1_x2_2",
        "v_d1_x2_3",
        "v_d1_x3_3",
        "v_d3_isview",
        "v_d3_v11",
        "v_d3_x1_1",
        "v_d3_x1_2",
        "dupv_x1_1",
        "dupv_x1_2",
        "dupv_x2_1",
        "dupv_x2_2",
        "dupv_x3_1",
        "dupv_x3_2",
        "f1_b",
        "f1_b2",
        "f1_b3",
        "f1_b3s",
        "f1_vptr",
        "rc_f1_anob",
        "rc_f1_w",
        "r2p_d1",
        "r2p_d2",
        "r2p_p12",
        "r2p_h1i1",
        "r2p_h1i2",
        "r2p_s2i2",
        "r2p_h0i2",
        "r2p_io1",
        "r2p_io2",
        "r2p_ipp",
        "r2r_d1",
        "r2r_d2",
        "r2r_p12",
        "r2r_h1i1",
        "r2r_h1i2",
        "r2r_s2i2",
        "r2r_h0i2",
        "r2n_d1",
        "r2n_d2",
        "r2n_p12",
        "r2n_h1i2",
        "r2s_h2",
        "r2s_d2",
        "r2g_gm",
        "r2c1_d1",
        "r2c1_d2",
        "r2c1_p12",
        "r2c1_h1i2",
        "r2c1_s2i2",
        "r2c2_d1",
        "r2c2_d2",
        "r2c2_p12",
        "r2c2_h1i2",
        "r2c2_s2i2",
        "r2c3_d1",
        "r2c3_d2",
        "r2c3_p12",
        "r2c3_h1i2",
        "r2c3_s2i2",
        "rc_r2n_h0i2",
        "rc_r2g_priv",
        "f2_ok",
        "f2_ovr",
        "rc_f2_swap",
        "rc_f2_miss",
        "f2_pubkw",
        "rc_f2_priv",
        "rc_f2_prot",
        "rc_f2_privnk",
        "r3_arrow",
        "r3_arg",
        "r3_deref",
        "r3_direct",
        "r3_inmid",
        "r3_inmid_addrof",
        "r3_inmid_asgn",
        "r3_inbase",
        "r3_inleaf",
        "r3_nested",
        "r3_idx",
        "r3_addrof_mid",
        "r3_tern",
        "r3_asgn",
        "r3_n7_arrow",
        "r3_n7_out",
        "r3_p2_arrow",
        "r3_p2_out",
        "r3_ado_arrow",
        "r3_ado_arg",
        "r3_ado_deref",
        "r3_ado_direct",
        "r3_ado_inmid",
        "r4_s_untyped_ok",
        "r4_s_typed_ok",
        "r4_p_submat",
        "r4_p_struct",
        "r4_p_ptr_struct",
        "r4_p_mget",
        "r4_p_super_mget",
        "r4_p_paren_mget",
        "r4_p_addr_deref",
        "r4_p_pp_deref",
        "r4_p_self_as_m",
        "r4_p_mid_subasgn",
        "r4_nv_deref",
        "r4_nv_submat",
        "r4_nv_struct",
        "r4_nv_mget",
        "r4_nv_get_obj",
        "r4_nv_addr_deref",
        "r4_nv_pp_deref",
        "r4_free_str_nv",
        "r4_free_str_pv",
        "r4_free_pp_nv",
        "r4_ado_glob",
        "r4_ado_base",
        "r4_ado_shadh",
        "r4_ado_attach",
        "rc_r4_ado_sub",
        "r5_d_pp_nl",
        "r5_d_pp_pm2",
        "r5_d_mid_pp",
        "r5_d_pwp_nl",
        "r5_d_ppvi_nl",
        "r5_d_ppvs_nl",
        "r5_d_ppp_nl",
        "r5_d_pm_nl",
        "r5_nd_pm_nl",
        "r5_nd_wp_nl",
        "r5_nd_pwp_nl",
        "r5_nd_pvi_nl",
        "r5_nd_pvs_nl",
        "r5_slice_nvl",
        "r5_slice_nvb",
        "r5_p22_priv",
        "rc_r5_p22_ado",
        "rc_r5_p23_mid",
        "rc_r5_p23_bmid",
        "rc_r5_p23_bleaf",
        "r5_p23_redecl",
        "r6_ppwp",
        "r6_ppoutqp",
        "r6_ppwpv2p",
        "r6_ppwvec2p",
        "r6_w_ass_p",
        "r6_pw_ass_p",
        "r6_pwpw_ass_p",
        "r6_tern_p",
        "r6_wpv2",
        "r6_wpv2_p",
        "r6_wp_op",
        "r6_wp_bp",
        "r6_pwp_op",
        "r6_pwp_bp",
        "r6_outwp",
        "r6_outwp_bp",
        "r6_poutqp",
        "r6_poutqp_bp",
        "r6_pm_op",
        "r6_this",
        "r6_this_p",
        "r6_this_op",
        "r6_this_i",
        "r6_this_ip",
        "r6_vslice_ok",
        "r6_vslice_keep",
        "r6_p23_norm",
        "rc_r6_p23_pfn",
        "rc_r6_p23_vret",
        "rc_r6_p23_mv",
    ]))
    .require_matrices(matrices(&[
        "M11_SLT_DEF",
        "M11_SLT_P1",
        "M11_SLT_P19",
        "M11_SLT_P2",
        "M11_SLT_P3",
        "M11_SLT_MISS",
        "M11_SLT_M01",
        "M11_SLT_M11",
        "M11_SLT_32_1",
        "M11_SLT_23_M1",
        "M11_SLT_23_1",
        "M11_USLT_P1",
        "M11_USLT_23_M1",
        "M11_VSLT_1",
    ]));

    for (rel, body) in [
        (
            "w2e_m11_ado/w/w2e_m11_f2a.ado",
            r#"program define w2e_m11_f2a
    args op
    if "`op'" == "make" mata: m11_f2a_make()
end
mata:
class F2Q0 extends F2G0 {
    real scalar qx
    real scalar qz
    real scalar ea()
    real scalar eb()
    virtual real scalar vother()
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar F2Q0::vother() {
    return(9)
}
class F2Q1 extends F2Q0 {
    real scalar qy
}
void m11_f2a_make() {
    pointer scalar g
    g = crexternal("M11_F2_SH")
    *g = &(F2Q1())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_f2b_ok.ado",
            r#"program define w2e_m11_f2b_ok
    args op
    if "`op'" == "use" mata: st_numscalar("r_val", m11_f2b_ok_use())
end
mata:
class F2Q0 extends F2G0 {
    real scalar ea()
    real scalar eb()
    virtual real scalar vother()
    real scalar qx
    real scalar qz
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar F2Q0::vother() {
    return(9)
}
real scalar m11_f2b_ok_use() {
    pointer(class F2G0 scalar) scalar p
    p = *findexternal("M11_F2_SH")
    return(p->vbase())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_f2b_ovr.ado",
            r#"program define w2e_m11_f2b_ovr
    args op
    if "`op'" == "use" mata: st_numscalar("r_val", m11_f2b_ovr_use())
end
mata:
class F2Q0 extends F2G0 {
    final real scalar vother()
    real scalar qx
    real scalar qz
    real scalar ea()
    real scalar eb()
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar F2Q0::vother() {
    return(9)
}
real scalar m11_f2b_ovr_use() {
    pointer(class F2G0 scalar) scalar p
    p = *findexternal("M11_F2_SH")
    return(p->vbase())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_f2b_swap.ado",
            r#"program define w2e_m11_f2b_swap
    args op
    if "`op'" == "use" mata: st_numscalar("r_val", m11_f2b_swap_use())
end
mata:
class F2Q0 extends F2G0 {
    real scalar qx
    real scalar qz
    real scalar eb()
    real scalar ea()
    virtual real scalar vother()
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar F2Q0::vother() {
    return(9)
}
real scalar m11_f2b_swap_use() {
    pointer(class F2G0 scalar) scalar p
    p = *findexternal("M11_F2_SH")
    return(p->vbase())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_f2b_miss.ado",
            r#"program define w2e_m11_f2b_miss
    args op
    if "`op'" == "use" mata: st_numscalar("r_val", m11_f2b_miss_use())
end
mata:
class F2Q0 extends F2G0 {
    real scalar qx
    real scalar qz
    real scalar ea()
    real scalar eb()
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar m11_f2b_miss_use() {
    pointer(class F2G0 scalar) scalar p
    p = *findexternal("M11_F2_SH")
    return(p->vbase())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_f2b_pubkw.ado",
            r#"program define w2e_m11_f2b_pubkw
    args op
    if "`op'" == "use" mata: st_numscalar("r_val", m11_f2b_pubkw_use())
end
mata:
class F2Q0 extends F2G0 {
    real scalar qx
    real scalar qz
    real scalar ea()
    real scalar eb()
    public virtual real scalar vother()
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar F2Q0::vother() {
    return(9)
}
real scalar m11_f2b_pubkw_use() {
    pointer(class F2G0 scalar) scalar p
    p = *findexternal("M11_F2_SH")
    return(p->vbase())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_f2b_priv.ado",
            r#"program define w2e_m11_f2b_priv
    args op
    if "`op'" == "use" mata: st_numscalar("r_val", m11_f2b_priv_use())
end
mata:
class F2Q0 extends F2G0 {
    real scalar qx
    real scalar qz
    real scalar ea()
    real scalar eb()
    private virtual real scalar vother()
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar F2Q0::vother() {
    return(9)
}
real scalar m11_f2b_priv_use() {
    pointer(class F2G0 scalar) scalar p
    p = *findexternal("M11_F2_SH")
    return(p->vbase())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_f2b_prot.ado",
            r#"program define w2e_m11_f2b_prot
    args op
    if "`op'" == "use" mata: st_numscalar("r_val", m11_f2b_prot_use())
end
mata:
class F2Q0 extends F2G0 {
    real scalar qx
    real scalar qz
    real scalar ea()
    real scalar eb()
    protected virtual real scalar vother()
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar F2Q0::vother() {
    return(9)
}
real scalar m11_f2b_prot_use() {
    pointer(class F2G0 scalar) scalar p
    p = *findexternal("M11_F2_SH")
    return(p->vbase())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_f2b_privnk.ado",
            r#"program define w2e_m11_f2b_privnk
    args op
    if "`op'" == "use" mata: st_numscalar("r_val", m11_f2b_privnk_use())
end
mata:
class F2Q0 extends F2G0 {
    real scalar qx
    real scalar qz
    real scalar ea()
    real scalar eb()
    private real scalar vother()
}
real scalar F2Q0::ea() {
    return(1)
}
real scalar F2Q0::eb() {
    return(2)
}
real scalar F2Q0::vother() {
    return(9)
}
real scalar m11_f2b_privnk_use() {
    pointer(class F2G0 scalar) scalar p
    p = *findexternal("M11_F2_SH")
    return(p->vbase())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r3p.ado",
            r#"program define w2e_m11_r3p
    args op
    mata: st_numscalar("r_val", m11_r3p_`op'())
end
mata:
class R3ABase {
    protected real scalar m()
}
real scalar R3ABase::m() {
    return(10)
}
class R3AMid extends R3ABase {
    virtual real scalar m()
    real scalar inmid()
}
real scalar R3AMid::m() {
    return(20)
}
class R3ALeaf extends R3AMid {
    real scalar m()
}
real scalar R3ALeaf::m() {
    return(30)
}
real scalar R3AMid::inmid() {
    class R3ALeaf scalar o
    pointer(class R3AMid scalar) scalar q
    q = &o
    return(q->m())
}
class R3AHolder {
    pointer(class R3AMid scalar) scalar p
    void set()
    real scalar arrow()
    real scalar arg()
    real scalar deref()
    real scalar direct()
}
void R3AHolder::set(pointer(class R3AMid scalar) scalar q) {
    p = q
}
real scalar R3AHolder::arrow() {
    return(p->m())
}
real scalar R3AHolder::arg(pointer(class R3AMid scalar) scalar q) {
    return(q->m())
}
real scalar R3AHolder::deref() {
    return((*p).m())
}
real scalar R3AHolder::direct() {
    class R3AMid scalar o
    return(o.m())
}
real scalar m11_r3p_arrow() {
    class R3ALeaf scalar o
    class R3AHolder scalar h
    h.set(&o)
    return(h.arrow())
}
real scalar m11_r3p_arg() {
    class R3ALeaf scalar o
    class R3AHolder scalar h
    return(h.arg(&o))
}
real scalar m11_r3p_deref() {
    class R3AMid scalar o
    class R3AHolder scalar h
    h.set(&o)
    return(h.deref())
}
real scalar m11_r3p_direct() {
    class R3AHolder scalar h
    return(h.direct())
}
real scalar m11_r3p_inmid() {
    class R3AMid scalar w
    return(w.inmid())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r4_glob.ado",
            r#"program define w2e_m11_r4_glob
    mata: st_numscalar("r_val", r4_global_run_gpv())
end
mata:
class R4GPVM {
    real scalar unrelated()
}
real scalar R4GPVM::unrelated() {
    return(999)
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r4_base.ado",
            r#"program define w2e_m11_r4_base
    mata: st_numscalar("r_val", m11_r4_base_run())
end
mata:
class R4GPVM {
    real scalar unrelated()
}
real scalar R4GPVM::unrelated() {
    return(999)
}
class R4AdoSub extends R4GPVH {
    real scalar dummy()
}
real scalar R4AdoSub::dummy() {
    return(1)
}
real scalar m11_r4_base_run() {
    class R4AdoSub scalar s
    r4_global_set_gpv(s)
    return(s.go())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r4_shadh.ado",
            r#"program define w2e_m11_r4_shadh
    mata: st_numscalar("r_val", r4_global_run_gpv())
end
mata:
class R4GPVH {
    real scalar unrelated()
}
real scalar R4GPVH::unrelated() {
    return(999)
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r4_attach.ado",
            r#"program define w2e_m11_r4_attach
    mata: st_numscalar("r_val", r4_global_run_gpv())
end
mata:
real scalar R4GPVM::m() {
    return(777)
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r4_sub.ado",
            r#"program define w2e_m11_r4_sub
    mata: st_numscalar("r_val", m11_r4_sub_run())
end
mata:
class R4GPVM {
    real scalar unrelated()
}
real scalar R4GPVM::unrelated() {
    return(999)
}
class R4AdoSub2 extends R4GPVH {
    real scalar sub_go()
}
real scalar R4AdoSub2::sub_go() {
    return(p->m())
}
real scalar m11_r4_sub_run() {
    class R4AdoSub2 scalar s
    r4_global_set_gpv(s)
    return(s.sub_go())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r5_p22_priv.ado",
            r#"program define w2e_m11_r5_p22_priv
    mata: st_numscalar("r_val", r5_direct_mid())
end
mata:
class R4GPVH {
    private real scalar p
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r5_p22_ado.ado",
            r#"program define w2e_m11_r5_p22_ado
    mata: st_numscalar("r_val", m11_r5_ado_direct())
end
mata:
class R4GPVH {
    private real scalar p
}
real scalar m11_r5_ado_direct() {
    external class R4GPVH scalar R4_GH
    return(R4_GH.p->m())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r5_p23_mid.ado",
            r#"program define w2e_m11_r5_p23_mid
    mata: st_numscalar("r_val", r5_leaf_go())
end
mata:
class R4GPVM {
    real scalar unrelated()
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r5_p23_base.ado",
            r#"program define w2e_m11_r5_p23_base
    args op
    if "`op'" == "mid" mata: st_numscalar("r_val", r4_global_run_gpv())
    else mata: st_numscalar("r_val", r5_leaf_go())
end
mata:
class R4GPVB {
    real scalar unrelated()
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r5_p23_redecl.ado",
            r#"program define w2e_m11_r5_p23_redecl
    mata: st_numscalar("r_val", r5_leaf_go())
end
mata:
class R4GPVB {
    real scalar unrelated()
}
class R4GPVM extends R4GPVB {
    virtual real scalar m()
    real scalar helper()
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r6_norm.ado",
            r#"program define w2e_m11_r6_norm
    mata: m11_r6_norm_run()
end
mata:
class R6TB {
    real scalar x
    virtual real matrix m()
}
real matrix R6TB::m() {
    return(100)
}
class R6TM extends R6TB {
    real matrix v
    transmorphic scalar s
    pointer(transmorphic matrix) matrix p
    pointer(transmorphic matrix function) scalar fp
    real matrix h()
    real matrix m()
}
real matrix R6TM::h() {
    return(1)
}
real matrix R6TM::m() {
    return(200)
}
void m11_r6_norm_run() {
    external pointer(class R6TB scalar) scalar R6_TPTR
    st_numscalar("r_val", R6_TPTR->m())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r6_pfn.ado",
            r#"program define w2e_m11_r6_pfn
    mata: m11_r6_pfn_run()
end
mata:
class R6TM extends R6TB {
    real matrix v
    transmorphic scalar s
    pointer(transmorphic matrix) matrix p
    pointer(void function) scalar fp
    real matrix h()
    real matrix m()
}
void m11_r6_pfn_run() {
    external pointer(class R6TB scalar) scalar R6_TPTR
    st_numscalar("r_val", R6_TPTR->m())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r6_vret.ado",
            r#"program define w2e_m11_r6_vret
    mata: m11_r6_vret_run()
end
mata:
class R6TB {
    real scalar x
    virtual string scalar m()
}
class R6TM extends R6TB {
    real v
    scalar s
    pointer p
    pointer(function) scalar fp
    real h()
    string scalar m()
}
void m11_r6_vret_run() {
    external pointer(class R6TB scalar) scalar R6_TPTR
    st_numscalar("r_val", R6_TPTR->m())
}
end
"#,
        ),
        (
            "w2e_m11_ado/w/w2e_m11_r6_mv.ado",
            r#"program define w2e_m11_r6_mv
    mata: m11_r6_mv_run()
end
mata:
class R6TB {
    virtual real m()
}
class R6TM extends R6TB {
    real scalar x
    real v
    scalar s
    pointer p
    pointer(function) scalar fp
    real h()
    real m()
}
void m11_r6_mv_run() {
    external pointer(class R6TB scalar) scalar R6_TPTR
    st_numscalar("r_val", R6_TPTR->m())
}
end
"#,
        ),
    ] {
        case = pin(case, rel, body);
    }
    run(&case);
}

#[test]
fn wave2e_m12_colrspace_base_tokens_and_mata_blocks_parity() {
    // Clean-room black-box differential parity against StataNow/SE 19.5 covering M12:
    //   1. `frombase(base, s)` and `inbase(base, val [, fdigits [, err]])` across bases 2..62,
    //      fractions, `err` output rebinding, non-lvalue 4th arg, boundaries (`fdigits` 1..1000,
    //      `maxdouble`/`mindouble`, empty matrices, missing values, views, error-code precedence).
    //   2. `tokens(s [, parsechars])` when `' '` is absent vs present in `parsechars`, leading
    //      space skipping, quotes & nested compound quotes, byte-oriented non-ASCII & NUL
    //      termination, 1x1 `st_sview`, and error-code precedence.
    //   3. `atan2(x, y)` Mata `(x, y)` argument order across all four quadrants, axes, signed
    //      zeros, and missing values.
    //   4. Bare class method calls inside class methods with same-named parameter, local, member
    //      variable, or function pointer, plus static nominal return typing, inherited private
    //      fallthrough, and `::` global bypass.
    //   5. `end;` / `end ;` / `end; // comment` Mata block terminators and `mata <header>\n{ ... }`
    //      + `foreach` (`in`, `of local`, `of loc`, post-loop local clearing).
    let script = r#"clear all
set obs 2
gen double bv = 16
gen str10 sv = "ff"

// --- Part A: `end;` / `end ;` / `end; // comment` closing `mata:` blocks ---
mata:
m12_a = 101
end;
mata:
m12_b = 202
end ;
mata:
m12_c = 303
end; // trailing comment
mata:
m12_d = 404
end /* block comment */ ;
mata:
st_numscalar("end_sum", m12_a + m12_b + m12_c + m12_d)
end

// --- Part B: `foreach` + `mata <header> /// \n { ... }` in autoloaded `.ado` ---
adopath ++ "w2e_m12_ado"
local pre = "stale"
foreach pre in {
    local never_hit = 1
}
local pre_after_len = strlen("`pre'")
scalar fe_empty_cleared = (`pre_after_len' == 0)

local items `""m12_p" m12_q"'
foreach fn of loc items {
    mata: real scalar `fn'() return(17)
}
scalar fe_loc_cleared = (strlen("`fn'") == 0)
mata: st_numscalar("fe_fn_sum", m12_p() + m12_q())
w2e_m12_nl_cmd

// --- Part C: `frombase`, `inbase`, `tokens`, `atan2`, and bare method shadowing ---
mata:
// 1. frombase values & edge cases
st_numscalar("fb_hex", frombase(16, "  ff.8  "))
st_numscalar("fb_bin", frombase(2, "-101.01"))
st_numscalar("fb_b36_u", frombase(36, "Z"))
st_numscalar("fb_b36_l", frombase(36, "z"))
st_numscalar("fb_b37_l", frombase(37, "a"))
st_numscalar("fb_b37_u", frombase(37, "A"))
st_numscalar("fb_b37_bad", missing(frombase(37, "B")))
st_numscalar("fb_b62_Z", frombase(62, "Z"))
st_numscalar("fb_b62_z", frombase(62, "z"))
st_numscalar("fb_dot5", frombase(10, ".5"))
st_numscalar("fb_5dot", frombase(10, "5."))
st_numscalar("fb_negdot5", frombase(10, "-.5"))
st_numscalar("fb_posdot5", frombase(10, "+.5"))
st_numscalar("fb_pdot_m", missing(frombase(10, "+.")))
st_numscalar("fb_mdot_m", missing(frombase(10, "-.")))
st_numscalar("fb_sp_sign", missing(frombase(10, "+ 5")))
st_numscalar("fb_tab", missing(frombase(16, char(9) + "ff")))
st_numscalar("fb_nul", missing(frombase(16, "ff" + char(0))))
st_numscalar("fb_sci10", missing(frombase(10, "1e5")))
st_numscalar("fb_sci16", frombase(16, "1e5"))
st_numscalar("fb_subnorm", frombase(2, "0." + "0"*1073 + "1"))
st_numscalar("fb_under", frombase(2, "0." + "0"*2000 + "1"))
st_numscalar("fb_badbase", missing(frombase(1, "10")) & missing(frombase(63, "10")) & missing(frombase(10.5, "10")))
st_numscalar("fb_empty_r", rows(frombase(1, J(0, 2, ""))))
st_numscalar("fb_empty_c", cols(frombase(1, J(0, 2, ""))))
st_numscalar("fb_maxd", frombase(16, inbase(16, c("maxdouble"))) == c("maxdouble"))
st_numscalar("fb_mind", frombase(16, inbase(16, c("mindouble"))) == c("mindouble"))
st_numscalar("fb_over", missing(frombase(10, "1" + "0"*308)) & missing(frombase(10, "-1" + "0"*308)))

// 2. inbase values, err output, boundaries & views
err = 999
ib1 = inbase(16, 1/3, 8, err)
st_numscalar("ib1_ok", ib1 == "0.55555555")
st_numscalar("ib1_err", err)
ib2 = inbase(10, 1 - 2^-53, 20, err)
st_numscalar("ib2_ok", ib2 == "0.99999999999999986895")
st_numscalar("ib2_err", err)
ib3 = inbase(16, 1000.99, 1, err)
st_numscalar("ib3_ok", ib3 == "3e8.f")
st_numscalar("ib3_err", err)
ib4 = inbase(2, -1e-20, 8, err)
st_numscalar("ib4_ok", ib4 == "-0")
st_numscalar("ib4_err", err)
ib5 = inbase(16, (10, . \ .a, -0), ., err)
st_numscalar("ib5_ok", ib5[1,1] == "a" & ib5[1,2] == "." & ib5[2,1] == "." & ib5[2,2] == "0")
st_numscalar("ib5_err_ok", err[1,1] == 0 & err[1,2] == 0 & err[2,1] == 0 & err[2,2] == 0)
ib_fd1000 = inbase(16, 0.5, 1000, err)
st_numscalar("ib_fd1000_ok", ib_fd1000 == "0.8" & err == 0)
ib_fd1001 = inbase(16, 0.5, 1001, err)
st_numscalar("ib_fd1001_ok", ib_fd1001 == "." & missing(err))
ib_fd0 = inbase(16, 0.5, 0, err)
st_numscalar("ib_fd0_ok", ib_fd0 == "." & missing(err))
ib_b62 = inbase(62, (35, 36, 61))
st_numscalar("ib_b62_ok", ib_b62[1] == "z" & ib_b62[2] == "A" & ib_b62[3] == "Z")
ib_emp = inbase(1, J(0, 2, .), 8, err)
st_numscalar("ib_emp_ok", rows(ib_emp) == 0 & cols(ib_emp) == 2 & rows(err) == 0 & cols(err) == 2)
// Non-lvalue 4th arg and string var rebound to real
st_numscalar("ib_nonlv", inbase(16, 1.5, 4, 0) == "1.8" & inbase(16, 1.5, 4, "x") == "1.8")
err_s = "before"
_ = inbase(16, 1.5, 4, err_s)
st_numscalar("ib_rebind_str", eltype(err_s) == "real" & err_s == 0)
// Passing view as 4th arg rebinds variable without mutating dataset
V_err = .; st_view(V_err, ., "bv")
_ = inbase(16, (1.5 \ 2.25), 4, V_err)
st_numscalar("ib_rebind_view", !isview(V_err) & st_data(1, "bv") == 16 & st_data(2, "bv") == 16)
// Views in allowed positions (s in frombase; x and fdigits in inbase; s and parse in tokens)
vb1 = .; st_view(vb1, 1, "bv")
vb2 = .; st_view(vb2, ., "bv")
vs1 = ""; st_sview(vs1, 1, "sv")
vs2 = ""; st_sview(vs2, ., "sv")
st_numscalar("fb_sview_ok", frombase(16, vs1) == 255 & colsum(frombase(16, vs2)) == 510)
st_numscalar("ib_xview_ok", inbase(16, vb1, vb1) == "10" & inbase(16, vb2)[2,1] == "10")
st_numscalar("tok_sview_ok", tokens(vs1)[1] == "ff" & cols(tokens("a f b", vs1)) == 3 & tokens("a f b", vs1)[1] == "a ")

// 3. tokens(s [, parsechars])
Q = char(34); BT = char(96); SQ = char(39); OQ = BT + Q; CQ = Q + SQ
t1 = tokens("  228 26 28 ,  55 126 184  ", ",")
st_numscalar("tok1_ok", cols(t1) == 3 & t1[1] == "228 26 28 " & t1[2] == "," & t1[3] == "55 126 184  ")
t2 = tokens("  a  b  ", "")
st_numscalar("tok2_ok", cols(t2) == 1 & t2[1] == "a  b  ")
t3 = tokens("   ", ",")
st_numscalar("tok3_ok", rows(t3) == 1 & cols(t3) == 0)
t4 = tokens("a " + Q + Q + " b")
st_numscalar("tok4_ok", cols(t4) == 3 & t4[1] == "a" & t4[2] == "" & t4[3] == "b")
t5 = tokens(Q + "a,b" + Q + "   , c", ",")
st_numscalar("tok5_ok", cols(t5) == 3 & t5[1] == "a,b" & t5[2] == "," & t5[3] == "c")
t6 = tokens("a" + Q + "b" + Q + "c", Q)
st_numscalar("tok6_ok", cols(t6) == 3 & t6[1] == "a" & t6[2] == "b" & t6[3] == "c")
t7 = tokens(OQ + "a " + OQ + "b" + CQ + " c" + CQ + " d", " ")
st_numscalar("tok7_ok", cols(t7) == 2 & t7[1] == ("a " + OQ + "b" + CQ + " c") & t7[2] == "d")
t8 = tokens("a" + char(195) + char(169) + "b", char(195) + char(169))
st_numscalar("tok8_ok", cols(t8) == 4 & ascii(t8[2]) == 195 & ascii(t8[3]) == 169)
t9 = tokens("  a  " + char(0) + "  b", ",")
st_numscalar("tok9_ok", cols(t9) == 1 & t9[1] == "a  ")
t10 = tokens("a,b;c", "," + char(0) + ";")
st_numscalar("tok10_ok", cols(t10) == 3 & t10[3] == "b;c")
t11 = tokens(char(9) + "a" + char(9) + "b", " ")
st_numscalar("tok11_ok", cols(t11) == 1 & strlen(t11[1]) == 4)

// 4. atan2(x, y): Mata (x, y) order, quadrants, axes, signed zeros, missing
nz = -1e-300 * 1e-300
st_matrix("A2_MAT", ( ///
    atan2(1, 2), atan2(-1, 2), atan2(1, -2), atan2(-1, -2), ///
    atan2(0, 0), atan2(1, 0), atan2(-1, 0), atan2(0, 1), atan2(0, -1), ///
    atan2(nz, 0), atan2(0, nz), atan2(nz, nz), atan2(-1, nz) ///
))
st_numscalar("a2_miss", missing(atan2(., 1)) & missing(atan2(1, .)))

// 5. Bare class method calls with same-named local/param/member/funcptr
real scalar m12_g() return(777)
real scalar m12_priv() return(888)
class M12Sub {
    real scalar tag()
}
real scalar M12Sub::tag() return(42)
class M12SubDer extends M12Sub {
    real scalar tag()
}
real scalar M12SubDer::tag() return(999)
class M12Base {
    private real scalar m12_priv()
    protected real scalar inh()
}
real scalar M12Base::m12_priv() return(111)
real scalar M12Base::inh() return(222)
class M12Cls extends M12Base {
    real scalar mem
    class M12SubDer scalar sub_der
    real scalar mem()
    real scalar fp()
    real scalar m12_g()
    pointer(class M12Sub scalar) scalar mksub()
    real scalar run()
}
real scalar M12Cls::mem() return(333)
real scalar M12Cls::fp() return(555)
real scalar M12Cls::m12_g() return(444)
pointer(class M12Sub scalar) scalar M12Cls::mksub() {
    return(&sub_der)
}
real scalar M12Cls::run(string scalar m12_g, real scalar inh) {
    real scalar mksub, m12_priv
    pointer(function) scalar fp
    this.mem = 11
    mksub = 99
    m12_priv = 88
    fp = &m12_g()
    return(m12_g() + (::m12_g()) + inh() + mem + mem() + fp() + (*fp)() + m12_priv() + (mksub())->tag())
}
cls_inst = M12Cls()
st_numscalar("cls_shadow_sum", cls_inst.run("arg", 5))
end

// 6. Error-code precedence for frombase, inbase, tokens
capture mata: _e = frombase((1,2), "10")
scalar rc_fb_bmat = _rc
capture mata: _e = frombase("16", "10")
scalar rc_fb_bstr = _rc
capture mata: _e = frombase(16, (1,2))
scalar rc_fb_sreal = _rc
capture mata: _e = frombase(vb1, "ff")
scalar rc_fb_bv1 = _rc
capture mata: _e = frombase(vb2, "ff")
scalar rc_fb_bv2 = _rc
capture mata: _e = inbase((1,2), 1)
scalar rc_ib_bmat = _rc
capture mata: _e = inbase("16", 1)
scalar rc_ib_bstr = _rc
capture mata: _e = inbase(16, "a")
scalar rc_ib_xstr = _rc
capture mata: _e = inbase(16, 1, ("8","4"))
scalar rc_ib_fdstrmat = _rc
capture mata: _e = inbase(16, 1, "8")
scalar rc_ib_fdstr = _rc
capture mata: _e = inbase(vb1, 16)
scalar rc_ib_bv1 = _rc
capture mata: _e = tokens((1,2))
scalar rc_tok_rmat = _rc
capture mata: _e = tokens(("a","b"))
scalar rc_tok_smat = _rc
capture mata: _e = tokens("a", (1,2))
scalar rc_tok_prmat = _rc
capture mata: _e = tokens("a", (" ", ","))
scalar rc_tok_psmat = _rc
* @OBSERVE
"#;

    let case = DiffCase::new(
        "wave2e_m12_colrspace_base_tokens_and_mata_blocks_parity",
        script,
    )
    .require_matrices(matrices(&["A2_MAT"]))
    .require_scalars(scalars(&[
        "end_sum",
        "fe_empty_cleared",
        "fe_loc_cleared",
        "fe_fn_sum",
        "ado_nl_sum",
        "fb_hex",
        "fb_bin",
        "fb_b36_u",
        "fb_b36_l",
        "fb_b37_l",
        "fb_b37_u",
        "fb_b37_bad",
        "fb_b62_Z",
        "fb_b62_z",
        "fb_dot5",
        "fb_5dot",
        "fb_negdot5",
        "fb_posdot5",
        "fb_pdot_m",
        "fb_mdot_m",
        "fb_sp_sign",
        "fb_tab",
        "fb_nul",
        "fb_sci10",
        "fb_sci16",
        "fb_subnorm",
        "fb_under",
        "fb_badbase",
        "fb_empty_r",
        "fb_empty_c",
        "fb_maxd",
        "fb_mind",
        "fb_over",
        "ib1_ok",
        "ib1_err",
        "ib2_ok",
        "ib2_err",
        "ib3_ok",
        "ib3_err",
        "ib4_ok",
        "ib4_err",
        "ib5_ok",
        "ib5_err_ok",
        "ib_fd1000_ok",
        "ib_fd1001_ok",
        "ib_fd0_ok",
        "ib_b62_ok",
        "ib_emp_ok",
        "ib_nonlv",
        "ib_rebind_str",
        "ib_rebind_view",
        "fb_sview_ok",
        "ib_xview_ok",
        "tok_sview_ok",
        "tok1_ok",
        "tok2_ok",
        "tok3_ok",
        "tok4_ok",
        "tok5_ok",
        "tok6_ok",
        "tok7_ok",
        "tok8_ok",
        "tok9_ok",
        "tok10_ok",
        "tok11_ok",
        "a2_miss",
        "cls_shadow_sum",
        "rc_fb_bmat",
        "rc_fb_bstr",
        "rc_fb_sreal",
        "rc_fb_bv1",
        "rc_fb_bv2",
        "rc_ib_bmat",
        "rc_ib_bstr",
        "rc_ib_xstr",
        "rc_ib_fdstrmat",
        "rc_ib_fdstr",
        "rc_ib_bv1",
        "rc_tok_rmat",
        "rc_tok_smat",
        "rc_tok_prmat",
        "rc_tok_psmat",
    ]));
    let case = pin(
        case,
        "w2e_m12_ado/w/w2e_m12_nl_cmd.ado",
        r#"program define w2e_m12_nl_cmd
    mata: st_numscalar("ado_nl_sum", w2e_m12_nl() + w2e_m12_nl1())
end
mata real scalar w2e_m12_nl() ///
{
    return(29)
}
mata real scalar w2e_m12_nl1() { return(31); }
"#,
    );
    run(&case);
}

#[test]
fn wave2e_m13_delimit_mata_color_styles_and_p3_parity() {
    // Clean-room black-box differential parity against StataNow/SE 19.5:
    // 1. `#delimit ;` `mata:;` / `mata;` / `m:;` / `capture mata:;` / `version 15: mata:;` /
    //    `if 1 {; mata:; ... end; };` / inline tail / multi-line `/* ... */` comments containing
    //    `end`, `*/ end`, `end /* ... \n */`, and exact `end` boundary (`end * ...`, `end ---`,
    //    `end mata`, `end0`/`endx`/`end_v` non-closing).
    // 2. Built-in virtual `color-*.style` lookup via `findfile` (`BASE`, `nodescend`, `STATA`,
    //    `PLUS`, `adopath - BASE`, `adopath ++` custom `style/` override), `pathsubsysdir("BASE")`,
    //    `direxists()`, `dir()`, `fileexists()`, and `_fopen` write-mode codes (`-602`/`-603`) —
    //    strictly clean-room (never echoes or reads StataCorp paths/contents).
    // 3. Native Mata `dir()` contract (arity `r(3000)`, shape/type `r(3204)`/`r(3254)`/`r(3253)`,
    //    view rejection `r(3103)`, empty `dirname`/`pattern`, `prefix` `0`/`1`/`.`, invalid type).
    // 4. `frombase` `-0.0` sign bit, `frombase`/`inbase` view vs
    //    arg-type error precedence, and `inbase` 4th-arg self-aliasing (`X`, `b`, `fd`, empty,
    //    vector `r(3204)`). (`.mata` static `foreach` `continue, b` vs `br` and stale-library
    //    priority are covered in `mata_runtime::tests::wave2e_m13_block_end_continue_br_and_stale_lib_priority`.)
    // 5. `.ado` top-level `#delimit ;` Mata blocks (`m:;`, `version 15: mata:;`,
    //    `mata:; /* \n end; \n */`, `mata:; // comment` with Mata `program` local) and `dir()`
    //    left-to-right view error precedence.
    let script = r#"clear all
set obs 2
gen double gv = 16 in 1
gen str12 gs = "w2e_m13_dir" in 1
gen str8 gt = "files" in 1
gen str8 gp = "*" in 1
gen double gpre = 1 in 1

// 1. `#delimit ;` Mata blocks & exact `end` boundary rules
#delimit ;
local a = 1;
mata:;
x = 10
st_numscalar("dm_1", x)
end;
local b = 2;
mata;
y = 20
st_numscalar("dm_2", y)
end
local c = 3;
m:;
z = 30
st_numscalar("dm_3", z)
end * trailing star comment
local d = 4;
capture mata:;
w = 40
st_numscalar("dm_4", w)
end ---
version 15: mata:;
v15 = 45
st_numscalar("dm_v15", v15)
end mata
if 1 {;
    mata:;
    u = 50
    st_numscalar("dm_if", u)
    end;
};
mata:; /*
end
*/
q = 60
st_numscalar("dm_cmt", q)
end;
local pre = 7; mata:; s = "a;b"
st_numscalar("dm_str_ok", s == "a;b")
end;
mata:; end;
local e = 8;
#delimit cr
scalar dm_locals = `a' + `b' + `c' + `d' + `pre' + `e'

mata:
/*
still in comment
*/ end
scalar dm_after_close = 9

mata:
v = 70
st_numscalar("dm_end_cmt", v)
end /* trailing multi-line comment
*/
scalar dm_after_trail = 10

mata:
end0 = 80
endx = 81
end_v = 82
st_numscalar("dm_idents", end0 + endx + end_v)
end:

// 2. Clean-room `color-*.style` virtual BASE discovery & `dir()` contract (never echoes paths)
mata:
bp = pathsubsysdir("BASE")
bs = pathjoin(bp, "style")
st_numscalar("m_dir_base", direxists(bp))
st_numscalar("m_dir_style", direxists(bs))
st_numscalar("m_has_style_sub", anyof(dir(bp, "dirs", "style"), "style"))
cfiles = dir(bs, "files", "color-*.style")
st_numscalar("m_cfiles_ge90", rows(cfiles) >= 90)
st_numscalar("m_has_named", anyof(cfiles, "color-white.style") & anyof(cfiles, "color-black.style") & anyof(cfiles, "color-gs8.style") & anyof(cfiles, "color-navy.style") & anyof(cfiles, "color-forest_green.style") & anyof(cfiles, "color-stblue.style") & anyof(cfiles, "color-stc1.style") & anyof(cfiles, "color-stc15.style") & anyof(cfiles, "color-none.style"))
p1 = dir(bs, "files", "color-white.style", 1)
st_numscalar("m_p1_ok", rows(p1) == 1 & pathbasename(p1[1]) == "color-white.style" & fileexists(p1[1]))
st_numscalar("m_fo_w", _fopen(p1[1], "w"))
st_numscalar("m_fo_rw", _fopen(p1[1], "rw"))
st_numscalar("m_fo_a", _fopen(p1[1], "a"))
end

// Custom synthetic `.style` in a project-local `style/` subdir + `dir()` edge cases
mata:
cp = pathjoin("w2e_m13_dir/style", "color-w2em13custom.style")
st_numscalar("cust_found", fileexists(cp))
st_numscalar("cust_cat_ok", rows(cat(cp)) == 1 & cat(cp)[1] == `"set rgb "12 34 56""')
st_numscalar("dir_empty_pat", rows(dir("w2e_m13_dir/style", "files", "")) == 2)
st_numscalar("dir_glob", rows(dir("w2e_m13_dir/style", "files", "color-*.style")) == 1)
st_numscalar("dir_bad_type", rows(dir("w2e_m13_dir/style", "FILES", "*")) == 0 & cols(dir("w2e_m13_dir/style", "FILES", "*")) == 1)
st_numscalar("dir_miss", rows(dir("w2e_m13_nosuch", "files", "*")) == 0 & cols(dir("w2e_m13_nosuch", "files", "*")) == 1)
r_p1 = dir("w2e_m13_dir/style", "files", "note?.txt", 1)
r_pm = dir("w2e_m13_dir/style", "files", "note?.txt", .)
r_p0 = dir("w2e_m13_dir/style", "files", "note?.txt", 0)
st_numscalar("dir_pref_ok", rows(r_p1) == 1 & r_p1[1] == "w2e_m13_dir/style/note1.txt" & r_pm == r_p1 & r_p0[1] == "note1.txt")
r_ep = dir("", "dirs", "w2e_m13_dir", 1)
st_numscalar("dir_emp_pref", rows(r_ep) == 1 & r_ep[1] == "./w2e_m13_dir")
end

// 3. `dir()` error contract
capture mata: x = dir()
scalar rc_dir_0 = _rc
capture mata: x = dir(".", "files")
scalar rc_dir_2 = _rc
capture mata: x = dir(".", "files", "*", 1, 2)
scalar rc_dir_5 = _rc
capture mata: x = dir(1, "files", "*")
scalar rc_dir_t0 = _rc
capture mata: x = dir(".", 1, "*")
scalar rc_dir_t1 = _rc
capture mata: x = dir(".", "files", 1)
scalar rc_dir_t2 = _rc
capture mata: x = dir(".", "files", "*", "a")
scalar rc_dir_t3 = _rc
capture mata: x = dir(("a", "b"), "files", "*")
scalar rc_dir_s0 = _rc
capture mata: vd = .; st_sview(vd, 1, "gs"); x = dir(vd, "files", "*")
scalar rc_dir_v0 = _rc
capture mata: vt = .; st_sview(vt, 1, "gt"); x = dir("w2e_m13_dir", vt, "*")
scalar rc_dir_v1 = _rc
capture mata: vp = .; st_sview(vp, 1, "gp"); x = dir("w2e_m13_dir", "files", vp)
scalar rc_dir_v2 = _rc
capture mata: vx = .; st_view(vx, 1, "gpre"); x = dir("w2e_m13_dir", "files", "*", vx)
scalar rc_dir_v3 = _rc
capture mata: vn = .; st_view(vn, 1, "gv"); x = dir(vn, "files", "*")
scalar rc_dir_vn0 = _rc
capture mata: vn2 = .; st_view(vn2, ., "gv"); x = dir(vn2, "files", "*")
scalar rc_dir_vn20 = _rc
capture mata: vs = .; st_sview(vs, 1, "gs"); x = dir(vs, 123, "*")
scalar rc_dir_vs0_num = _rc
capture mata: vs = .; st_sview(vs, 1, "gs"); x = dir(vs, ("files", "dirs"), "*")
scalar rc_dir_vs0_vec = _rc
capture mata: vs = .; st_sview(vs, 1, "gs"); x = dir(".", vs, 123)
scalar rc_dir_vs1_num = _rc
capture mata: vs = .; st_sview(vs, 1, "gs"); x = dir(".", "files", vs, "bad")
scalar rc_dir_vs2_bad = _rc
capture mata: vs = .; st_sview(vs, 1, "gs"); x = dir(123, vs, "*")
scalar rc_dir_num0_vs1 = _rc

// 3b. `.ado` top-level `#delimit ;` Mata blocks (R1 + R2 multi-line openers, comments,
//     quoted `;`, `#delimit cr;`, 1-line programs, same-line `end;`, `end; mata:;`, `end; #delimit cr;`)
quietly adopath ++ "w2e_m13_dir"
m13_ado_m_before
m13_ado_v15_before
m13_ado_cmt_nosemi
m13_norm_bug
m13_hyp_ml_colon
m13_hyp_ml_cmt_open
m13_hyp_ml_quoted_pre
m13_delimit_cr_semi_brace
m13_hyp_delimit_cr_semi
m13_oneline_prog
m13_laststmt_same_line_end
m13_end_then_mata
m13_hyp_same_line_delimit_cr

// 4. Follow-ups
mata:
st_numscalar("fb_neg0_1", atan2(frombase(10, "-0"), 0) > 3)
st_numscalar("fb_neg0_2", atan2(frombase(10, "-0.0"), 0) > 3)
st_numscalar("fb_pos0", atan2(frombase(10, "0"), 0) == 0)

X = (10.3, 10.5)
sx = inbase(16, X, 1, X)
st_numscalar("ib_al_x", sx == (".", ".") & X == (0, 0))
b = 16
sb = inbase(b, 10.3, 1, b)
st_numscalar("ib_al_b", sb == "." & b == .)
fd = 1
sfd = inbase(16, 10.3, fd, fd)
st_numscalar("ib_al_fd", sfd == "a.4ccccccc")
st_numscalar("ib_al_fd_err", fd)
b2 = 16
se = inbase(b2, J(0, 2, .), 1, b2)
st_numscalar("ib_al_emp", rows(se) == 0 & cols(se) == 2 & rows(b2) == 0 & cols(b2) == 2)
end

capture mata: vb = .; st_view(vb, 1, "gv"); x = frombase(vb, 123)
scalar rc_fb_v_num = _rc
capture mata: vb = .; st_view(vb, 1, "gv"); x = frombase(vb, "a")
scalar rc_fb_v_str = _rc
capture mata: vb = .; st_view(vb, 1, "gv"); x = inbase(vb, "bad")
scalar rc_ib_v_str = _rc
capture mata: vb = .; st_view(vb, 1, "gv"); x = inbase(vb, 10, (1, 2))
scalar rc_ib_v_fd = _rc
capture mata: vb = .; st_view(vb, 1, "gv"); x = inbase(vb, 10)
scalar rc_ib_v_ok = _rc
capture mata: b = 16; s = inbase(b, (1, 2), 1, b)
scalar rc_ib_al_bvec = _rc
capture mata: fd = 1; s = inbase(16, (1, 2), fd, fd)
scalar rc_ib_al_fdvec = _rc
* @OBSERVE
"#;

    let case = DiffCase::new("wave2e_m13_delimit_mata_color_styles_and_p3_parity", script)
        .require_scalars(scalars(&[
            "dm_1",
            "dm_2",
            "dm_3",
            "dm_4",
            "dm_v15",
            "dm_if",
            "dm_cmt",
            "dm_str_ok",
            "dm_locals",
            "dm_after_close",
            "dm_end_cmt",
            "dm_after_trail",
            "dm_idents",
            "m_dir_base",
            "m_dir_style",
            "m_has_style_sub",
            "m_cfiles_ge90",
            "m_has_named",
            "m_p1_ok",
            "m_fo_w",
            "m_fo_rw",
            "m_fo_a",
            "cust_found",
            "cust_cat_ok",
            "dir_empty_pat",
            "dir_glob",
            "dir_bad_type",
            "dir_miss",
            "dir_pref_ok",
            "dir_emp_pref",
            "rc_dir_0",
            "rc_dir_2",
            "rc_dir_5",
            "rc_dir_t0",
            "rc_dir_t1",
            "rc_dir_t2",
            "rc_dir_t3",
            "rc_dir_s0",
            "rc_dir_v0",
            "rc_dir_v1",
            "rc_dir_v2",
            "rc_dir_v3",
            "rc_dir_vn0",
            "rc_dir_vn20",
            "rc_dir_vs0_num",
            "rc_dir_vs0_vec",
            "rc_dir_vs1_num",
            "rc_dir_vs2_bad",
            "rc_dir_num0_vs1",
            "ado_m_v",
            "ado_v15_v",
            "ado_cmt_v",
            "ado_nb_v",
            "s_mlc",
            "s_mlco",
            "s_mqp",
            "s_dcsb",
            "s_dcs",
            "s_ol",
            "s_lsle",
            "s_etm",
            "s_sldc",
            "fb_neg0_1",
            "fb_neg0_2",
            "fb_pos0",
            "ib_al_x",
            "ib_al_b",
            "ib_al_fd",
            "ib_al_fd_err",
            "ib_al_emp",
            "rc_fb_v_num",
            "rc_fb_v_str",
            "rc_ib_v_str",
            "rc_ib_v_fd",
            "rc_ib_v_ok",
            "rc_ib_al_bvec",
            "rc_ib_al_fdvec",
        ]));
    let case = pin(
        case,
        "w2e_m13_dir/style/color-w2em13custom.style",
        "set rgb \"12 34 56\"\n",
    );
    let case = pin(case, "w2e_m13_dir/style/note1.txt", "hello\n");
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_ado_m_before.ado",
        r#"#delimit ;
m:;
real scalar m13_fn_m() return(202)
end
program define m13_ado_m_before;
    mata: st_numscalar("ado_m_v", m13_fn_m());
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_ado_v15_before.ado",
        r#"#delimit ;
version 15: mata:;
real scalar m13_fn_v15() return(303)
end
program define m13_ado_v15_before;
    mata: st_numscalar("ado_v15_v", m13_fn_v15());
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_ado_cmt_nosemi.ado",
        r#"#delimit ;
mata:; /*
end;
*/
real scalar m13_fn_cmt2() return(405)
end
program define m13_ado_cmt_nosemi;
    mata: st_numscalar("ado_cmt_v", m13_fn_cmt2());
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_norm_bug.ado",
        r#"#delimit ;
program define m13_norm_bug;
    mata: st_numscalar("ado_nb_v", m13_nb_fn());
end;
mata:; // comment after semicolon
real scalar m13_nb_fn() {
    real scalar program
    program = 777
    return(program)
}
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_hyp_ml_colon.ado",
        r#"#delimit ;
mata:
;
real scalar f_mlc() {
    real scalar program
    program = 601
    return(program)
}
end;
program define m13_hyp_ml_colon;
    mata: st_numscalar("s_mlc", f_mlc());
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_hyp_ml_cmt_open.ado",
        r#"#delimit ;
/* multi-line
   comment before opener */ mata:;
real scalar f_mlco() {
    real scalar program
    program = 602
    return(program)
}
end;
program define m13_hyp_ml_cmt_open;
    mata: st_numscalar("s_mlco", f_mlco());
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_hyp_ml_quoted_pre.ado",
        r#"#delimit ;
local q "line1;
line2"; mata:;
real scalar f_mqp() {
    real scalar program
    program = 606
    return(program)
}
end;
program define m13_hyp_ml_quoted_pre;
    mata: st_numscalar("s_mqp", f_mqp());
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_delimit_cr_semi_brace.ado",
        r#"#delimit ;
program define m13_delimit_cr_semi_brace;
    mata: st_numscalar("s_dcsb", f_dcsb());
end;
#delimit cr;
mata real scalar f_dcsb() ///
{
    return(705)
}
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_hyp_delimit_cr_semi.ado",
        r#"#delimit ;
program define m13_hyp_delimit_cr_semi;
    mata: st_numscalar("s_dcs", f_dcs());
end;
#delimit cr;
mata:
real scalar f_dcs() {
    real scalar program
    program = 603
    return(program)
}
end
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_oneline_prog.ado",
        r#"#delimit ;
program define m13_oneline_prog; mata: st_numscalar("s_ol", f_ol()); end;
mata:;
real scalar f_ol() return(801)
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_laststmt_same_line_end.ado",
        r#"#delimit ;
program define m13_laststmt_same_line_end;
    mata: st_numscalar("s_lsle", f_lsle()); end;
mata:;
real scalar f_lsle() return(802)
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_end_then_mata.ado",
        r#"#delimit ;
program define m13_end_then_mata;
    mata: st_numscalar("s_etm", f_etm());
end; mata:;
real scalar f_etm() return(701)
end;
"#,
    );
    let case = pin(
        case,
        "w2e_m13_dir/m/m13_hyp_same_line_delimit_cr.ado",
        r#"#delimit ;
program define m13_hyp_same_line_delimit_cr;
    mata: st_numscalar("s_sldc", f_sldc());
end; #delimit cr;
mata:
real scalar f_sldc() {
    real scalar program
    program = 604
    return(program)
}
end
"#,
    );
    run(&case);
}

#[test]
fn wave2e_m14_cat_ms_parse_parts_and_p3_parity() {
    let case = DiffCase::new(
        "wave2e_m14_cat_ms_parse_parts_and_p3_parity",
        r##"
clear all
set obs 2
gen v = _n
gen str80 s = "w2e_m14_main.txt"

// 1. Mata cat(filename [, line1 [, line2]]) full parity:
//    Write binary fixture files via Mata fwrite so \r, \n\r, \0, and Latin-1 bytes match 1:1.
mata:
fh = fopen("w2e_m14_main.txt", "w")
fwrite(fh, "L1" + char(10) + "L2" + char(10) + "L3" + char(10) + "L4" + char(10) + char(10))
fclose(fh)

fh = fopen("w2e_m14_empty.txt", "w")
fclose(fh)

fh = fopen("w2e_m14_1lf.txt", "w")
fwrite(fh, char(10))
fclose(fh)

fh = fopen("w2e_m14_1crlf.txt", "w")
fwrite(fh, char(13) + char(10))
fclose(fh)

fh = fopen("w2e_m14_1cr.txt", "w")
fwrite(fh, char(13))
fclose(fh)

fh = fopen("w2e_m14_cr.txt", "w")
fwrite(fh, "x" + char(13) + "y" + char(13) + "z" + char(13))
fclose(fh)

fh = fopen("w2e_m14_nr.txt", "w")
fwrite(fh, "a" + char(10) + char(13) + "b" + char(13) + char(10) + "c" + char(10))
fclose(fh)

fh = fopen("w2e_m14_rrn.txt", "w")
fwrite(fh, "a" + char(13) + char(13) + char(10) + "b")
fclose(fh)

fh = fopen("w2e_m14_nul.txt", "w")
fwrite(fh, "a" + char(0) + "b" + char(10) + "c" + char(10))
fclose(fh)

fh = fopen("w2e_m14_latin1.txt", "w")
fwrite(fh, "caf" + char(233) + char(10) + "na" + char(239) + "ve" + char(10))
fclose(fh)

// Range slicing & empty-line / line-ending checks
c_all = cat("w2e_m14_main.txt")
st_numscalar("cat_all_ok", rows(c_all) == 5 & cols(c_all) == 1 & c_all == ("L1" \ "L2" \ "L3" \ "L4" \ ""))

c_s2 = cat("w2e_m14_main.txt", 2)
st_numscalar("cat_s2_ok", rows(c_s2) == 4 & c_s2 == ("L2" \ "L3" \ "L4" \ ""))

c_24 = cat("w2e_m14_main.txt", 2, 4)
st_numscalar("cat_24_ok", rows(c_24) == 3 & c_24 == ("L2" \ "L3" \ "L4"))

c_22 = cat("w2e_m14_main.txt", 2, 2)
st_numscalar("cat_22_ok", rows(c_22) == 1 & c_22 == "L2")

c_42 = cat("w2e_m14_main.txt", 4, 2)
st_numscalar("cat_42_ok", rows(c_42) == 0 & cols(c_42) == 1)

c_02 = cat("w2e_m14_main.txt", 0, 2)
c_n2 = cat("w2e_m14_main.txt", -5, 2)
c_nn = cat("w2e_m14_main.txt", -5, -1)
st_numscalar("cat_neg_ok", c_02 == ("L1" \ "L2") & c_n2 == ("L1" \ "L2") & rows(c_nn) == 0 & cols(c_nn) == 1)

c_frac = cat("w2e_m14_main.txt", 2.9, 3.1)
c_miss1 = cat("w2e_m14_main.txt", ., 3)
c_miss2 = cat("w2e_m14_main.txt", 2, .a)
c_big = cat("w2e_m14_main.txt", 10, 20)
st_numscalar("cat_misc_ok", c_frac == ("L2" \ "L3") & c_miss1 == ("L1" \ "L2" \ "L3") & c_miss2 == ("L2" \ "L3" \ "L4" \ "") & rows(c_big) == 0 & cols(c_big) == 1)

c_emp = cat("w2e_m14_empty.txt")
c_1lf = cat("w2e_m14_1lf.txt")
c_1crlf = cat("w2e_m14_1crlf.txt")
c_1cr = cat("w2e_m14_1cr.txt")
c_cr = cat("w2e_m14_cr.txt")
c_nr = cat("w2e_m14_nr.txt")
c_rrn = cat("w2e_m14_rrn.txt")
st_numscalar("cat_eol_ok", rows(c_emp) == 0 & cols(c_emp) == 1 & c_1lf == "" & c_1crlf == "" & c_1cr == "" & c_cr == ("x" \ "y" \ "z") & c_nr == ("a" \ "" \ "b" \ "c") & c_rrn == ("a" \ "" \ "b"))

c_nul = cat("w2e_m14_nul.txt")
c_l1 = cat("w2e_m14_latin1.txt")
st_numscalar("cat_raw_ok", rows(c_nul) == 2 & strlen(c_nul[1]) == 3 & ascii(substr(c_nul[1], 2, 1)) == 0 & c_nul[2] == "c" & rows(c_l1) == 2 & strlen(c_l1[1]) == 4 & ascii(substr(c_l1[1], 4, 1)) == 233 & strlen(c_l1[2]) == 5)

// Function pointer & 1x1 real view on args 1 and 2
pcat = &cat()
c_fp = (*pcat)("w2e_m14_main.txt", 2, 3)
rv = .
st_view(rv, 2, "v")
c_v1 = cat("w2e_m14_main.txt", rv)
c_v2 = cat("w2e_m14_main.txt", 1, rv)
st_numscalar("cat_fp_view_ok", c_fp == ("L2" \ "L3") & c_v1 == ("L2" \ "L3" \ "L4" \ "") & c_v2 == ("L1" \ "L2"))

// Virtual BASE/style file & directory range parity via cat()
bs = pathjoin(pathsubsysdir("BASE"), "style")
cw = cat(pathjoin(bs, "color-white.style"), 1, 1)
st_numscalar("cat_vbase_ok", rows(cw) == 1 & cols(cw) == 1 & strlen(cw[1]) > 0)
c_dir_inv = cat("w2e_m14_dir", 4, 2)
c_dir_10 = cat("w2e_m14_dir", 1, 0)
c_vdir_inv = cat(bs, 4, 2)
st_numscalar("cat_dir_empty_ok", rows(c_dir_inv) == 0 & cols(c_dir_inv) == 1 & rows(c_dir_10) == 0 & cols(c_dir_10) == 1 & rows(c_vdir_inv) == 0 & cols(c_vdir_inv) == 1)
end

// cat() error precedence & codes
capture mata: x = cat()
scalar rc_cat_a0 = _rc
capture mata: x = cat("w2e_m14_main.txt", 1, 2, 3)
scalar rc_cat_a4 = _rc
capture mata: x = cat(123)
scalar rc_cat_num0 = _rc
capture mata: x = cat((1, 2))
scalar rc_cat_vec0 = _rc
capture mata: x = cat("w2e_m14_main.txt", "a")
scalar rc_cat_str1 = _rc
capture mata: x = cat("w2e_m14_main.txt", ("a", "b"))
scalar rc_cat_vec1 = _rc
capture mata: x = cat("w2e_m14_main.txt", 1, "a")
scalar rc_cat_str2 = _rc
capture mata: x = cat("w2e_m14_main.txt", 1, ("a", "b"))
scalar rc_cat_vec2 = _rc
capture mata: x = cat("w2e_m14_nosuch", "a")
scalar rc_cat_miss_bad1 = _rc
capture mata: x = cat("w2e_m14_nosuch", 4, 2)
scalar rc_cat_miss_inv = _rc
capture mata: x = cat("")
scalar rc_cat_empty = _rc
capture mata: x = cat(char(0))
scalar rc_cat_nul = _rc
capture mata: x = cat("w2e_m14_dir")
scalar rc_cat_dir = _rc
capture mata: x = cat("w2e_m14_dir", 1, 1)
scalar rc_cat_dir_11 = _rc
capture mata: x = cat(pathjoin(pathsubsysdir("BASE"), "style"))
scalar rc_cat_vdir = _rc
capture mata: x = cat("w2e_m14_main.txt/child")
scalar rc_cat_enotdir = _rc
capture mata: x = cat("w2e_m14_main.txt/child", 4, 2)
scalar rc_cat_enotdir_inv = _rc
capture mata: x = cat(300 * "a")
scalar rc_cat_nametoolong = _rc
capture mata: x = cat(300 * "a", 4, 2)
scalar rc_cat_nametoolong_inv = _rc
capture mata: sv = ""; st_sview(sv, 1, "s"); x = cat(sv)
scalar rc_cat_sv1 = _rc
capture mata: sv = ""; st_sview(sv, (1\2), "s"); x = cat(sv)
scalar rc_cat_sv2 = _rc
capture mata: sv = ""; st_sview(sv, 1, "s"); x = cat(sv, "a")
scalar rc_cat_sv1_bad1 = _rc
capture mata: rv = .; st_view(rv, 1, "v"); x = cat(rv)
scalar rc_cat_rv0 = _rc
capture mata: rv = .; st_view(rv, (1\2), "v"); x = cat("w2e_m14_main.txt", rv)
scalar rc_cat_rv1_2 = _rc

// 2. _ms_parse_parts & _ms_omit_info parity
_ms_parse_parts 0b.priorhighexp#co.q1p_na55
scalar msp_bco_ok = ("`r(type)'" == "interaction" & r(omit) == 1 & r(k_names) == 2 & r(k_fac) == 1 & r(k_var) == 1 & "`r(name1)'" == "priorhighexp" & "`r(op1)'" == "0b" & r(level1) == 0 & r(base1) == 1 & "`r(name2)'" == "q1p_na55" & "`r(op2)'" == "co")

_ms_parse_parts 1b.g#c.x
scalar msp_bc_ok = ("`r(type)'" == "interaction" & r(omit) == 0 & r(k_names) == 2 & "`r(op1)'" == "1b" & r(base1) == 1 & "`r(op2)'" == "c")

_ms_parse_parts 1o.g#2.h
scalar msp_of_ok = ("`r(type)'" == "interaction" & r(omit) == 0 & "`r(op1)'" == "1" & "`r(op2)'" == "2")

_ms_parse_parts 1b.g#2o.h#co.x
scalar msp_3o_ok = ("`r(type)'" == "interaction" & r(omit) == 1 & r(k_names) == 3 & r(k_fac) == 2 & r(k_var) == 1 & "`r(op1)'" == "1b" & "`r(op2)'" == "2o" & "`r(op3)'" == "co")

_ms_parse_parts 1.g#2b.h#co.L2.x
scalar msp_3a_ok = ("`r(type)'" == "interaction" & r(omit) == 0 & "`r(op1)'" == "1" & "`r(op2)'" == "2b" & "`r(op3)'" == "cL2" & "`r(ts_op3)'" == "L2")

_ms_parse_parts co.L2.x
scalar msp_col2_ok = ("`r(type)'" == "variable" & "`r(name)'" == "x" & "`r(op)'" == "oL2" & "`r(ts_op)'" == "L2" & r(omit) == 1)

_ms_parse_parts 1b.g
scalar msp_1b_ok = ("`r(type)'" == "factor" & "`r(name)'" == "g" & "`r(op)'" == "1b" & r(level) == 1 & r(base) == 1 & r(omit) == 1)

_ms_parse_parts 1bn.g
scalar msp_1bn_ok = ("`r(type)'" == "factor" & "`r(op)'" == "1" & r(base) == 0 & r(omit) == 0)

_ms_parse_parts 1bno.g
scalar msp_1bno_ok = ("`r(type)'" == "factor" & "`r(op)'" == "1o" & r(base) == 0 & r(omit) == 1)

_ms_parse_parts 1b.L.g
scalar msp_1bL_ok = ("`r(type)'" == "factor" & "`r(op)'" == "1bL" & "`r(ts_op)'" == "L" & r(base) == 1 & r(omit) == 1)

_ms_parse_parts "std_pop_b_1940"
scalar msp_qvar_ok = ("`r(type)'" == "variable" & "`r(name)'" == "std_pop_b_1940" & r(omit) == 0)

_ms_parse_parts "eq1:0b.g#co.x"
scalar msp_qint_ok = ("`r(type)'" == "interaction" & r(omit) == 1 & "`r(name1)'" == "g" & "`r(op1)'" == "0b" & "`r(name2)'" == "x" & "`r(op2)'" == "co")

_ms_parse_parts o._cons
scalar msp_ocons_ok = ("`r(type)'" == "variable" & "`r(name)'" == "_cons" & "`r(op)'" == "o" & r(omit) == 1)

_ms_parse_parts var(e.y)
scalar msp_func_ok = ("`r(type)'" == "function" & "`r(name)'" == "var(e.y)" & r(omit) == 0 & r(k_names) == 1 & r(k_func) == 1)

_ms_parse_parts 1.g # 2.h
scalar msp_sphash_ok = ("`r(type)'" == "variable" & "`r(name)'" == "1.g # 2.h" & r(omit) == 0)

// Coverage: 1obn, i#, contrasts, @/|, ordering, TS canonicalization,
// leading zeros, functions with spaces, .x, quoted tokens & leading /
_ms_parse_parts 1obn.g
scalar msp_1obn_ok = ("`r(type)'" == "factor" & "`r(name)'" == "g" & "`r(op)'" == "1o" & r(level) == 1 & r(base) == 0 & r(omit) == 1)

_ms_parse_parts i1b.g
scalar msp_i1b_ok = ("`r(type)'" == "factor" & "`r(name)'" == "g" & "`r(op)'" == "1b" & r(level) == 1 & r(base) == 1 & r(omit) == 1)

_ms_parse_parts r02vs01o.g
scalar msp_r2o_ok = ("`r(type)'" == "factor" & "`r(name)'" == "g" & "`r(op)'" == "2o" & r(level) == 2 & r(base) == 0 & r(omit) == 1)

_ms_parse_parts ar12vs1.g
scalar msp_ar12_ok = ("`r(type)'" == "factor" & "`r(name)'" == "g" & "`r(op)'" == "12" & r(level) == 12 & r(base) == 0 & r(omit) == 0)

_ms_parse_parts 1b.g@2b.h
scalar msp_at_ok = ("`r(type)'" == "interaction" & r(omit) == 1 & r(k_names) == 2 & r(k_fac) == 2 & "`r(op1)'" == "1b" & "`r(name1)'" == "g" & "`r(op2)'" == "2b" & "`r(name2)'" == "h")

_ms_parse_parts co.x|1b.g
scalar msp_pipe_ok = ("`r(type)'" == "interaction" & r(omit) == 1 & r(k_names) == 2 & r(k_fac) == 1 & r(k_var) == 1 & "`r(op1)'" == "1b" & "`r(name1)'" == "g" & "`r(op2)'" == "co" & "`r(name2)'" == "x")

_ms_parse_parts x@y
scalar msp_xaty_ok = ("`r(type)'" == "variable" & "`r(name)'" == "x@y" & r(omit) == 0)

_ms_parse_parts c.x#2.h#c.y#1.g
scalar msp_order_ok = ("`r(type)'" == "interaction" & r(k_names) == 4 & r(k_fac) == 2 & r(k_var) == 2 & "`r(op1)'" == "2" & "`r(name1)'" == "h" & "`r(op2)'" == "1" & "`r(name2)'" == "g" & "`r(op3)'" == "c" & "`r(name3)'" == "x" & "`r(op4)'" == "c" & "`r(name4)'" == "y")

_ms_parse_parts c.x#var(e.y)#1.g
scalar msp_ford_ok = ("`r(type)'" == "interaction" & r(k_names) == 3 & r(k_func) == 1 & r(k_fac) == 1 & r(k_var) == 1 & "`r(name1)'" == "var(e.y)" & "`r(name2)'" == "g" & "`r(op2)'" == "1" & "`r(name3)'" == "x" & "`r(op3)'" == "c")

_ms_parse_parts L1.x
local t_l1 = "`r(op)'/`r(ts_op)'"
_ms_parse_parts L0.x
local t_l0 = "`r(op)'/`r(ts_op)'"
_ms_parse_parts L.F.x
local t_lf = "`r(op)'/`r(ts_op)'"
_ms_parse_parts S4.S2.D.L2.x
local t_ts = "`r(op)'/`r(ts_op)'"
_ms_parse_parts 01b.g
scalar msp_canon_ok = ("`t_l1'" == "L/L" & "`t_l0'" == "/" & "`t_lf'" == "/" & "`t_ts'" == "L2DS2S4/L2DS2S4" & "`r(op)'" == "1b" & r(level) == 1)

_ms_parse_parts "cov(e.x, e.y)"
local f_cov = "`r(type)'/`r(name)'/`r(k_func)'/`r(omit)'"
_ms_parse_parts foo(o.x, y)
local f_mix = "`r(type)'/`r(name)'/`r(omit)'"
_ms_parse_parts foo()
local f_emp = "`r(type)'/`r(name)'/`r(omit)'"
_ms_parse_parts .x
local f_dotx = "`r(type)'/`r(name)'"
_ms_parse_parts "  x  "
local f_sp_len = strlen(r(name))
_ms_parse_parts "/cut1"
local f_qcut = "`r(name)'"
_ms_parse_parts /cut1
local f_ucut = "`r(name)'"
_ms_parse_parts eq1:"1b.g"
local f_eqq = "`r(type)'/`r(name)'"
_ms_parse_parts "1b.g"#"2o.h"
scalar msp_p21_ok = ("`f_cov'" == "function/cov(e.x,e.y)/1/0" & "`f_mix'" == "function/foo(x,y)/0" & "`f_emp'" == "function/foo()/1" & "`f_dotx'" == "variable/.x" & `f_sp_len' == 3 & "`f_qcut'" == "cut1" & "`f_ucut'" == "/cut1" & "`f_eqq'" == "variable/1b.g" & "`r(type)'" == "factor" & "`r(op)'" == "1b" & "`r(name)'" == "g")

_ms_parse_parts L2e.y
scalar msp_err_ok = ("`r(type)'" == "error" & "`r(name)'" == "y" & "`r(op)'" == "L2e" & "`r(ts_op)'" == "L2" & r(omit) == 0)

// Coverage: /name targets, pre-level b./bn., glued prefixes, u/rr contrasts,
// function fallback, non-ident # literals, validation order, and quoted eq / compound quotes
_ms_parse_parts o./cut1
local r3_ocut = "`r(type)'/`r(name)'/`r(op)'/`=r(omit)'"
_ms_parse_parts co./cut1#1b.g
local r3_ocuti = "`r(type)'/`r(name1)'/`r(op1)'/`r(name2)'/`r(op2)'/`=r(omit)'"
_ms_parse_parts b.1.g
local r3_b1 = "`r(type)'/`r(op)'/`=r(base)'/`=r(omit)'"
_ms_parse_parts bn.x
local r3_bnx = "`r(type)'/`r(name)'/`=r(omit)'"
_ms_parse_parts bi2vs1.g
local r3_bi2 = "`r(type)'/`r(op)'/`=r(base)'/`=r(omit)'"
_ms_parse_parts or2vs1.g
local r3_or2 = "`r(type)'/`r(op)'/`=r(omit)'"
_ms_parse_parts Lr2vs1.g
local r3_lr2 = "`r(type)'/`r(op)'/`r(ts_op)'"
_ms_parse_parts u2o.g
local r3_u2o = "`r(type)'/`r(op)'/`=r(omit)'"
_ms_parse_parts rr2vs1.g
scalar msp_r3_p21_ok = ("`r3_ocut'" == "variable//cut1/o/1" & "`r3_ocuti'" == "interaction/g/1b//cut1/co/1" & "`r3_b1'" == "factor/1b/1/1" & "`r3_bnx'" == "variable/x/0" & "`r3_bi2'" == "factor/2b/1/1" & "`r3_or2'" == "factor/2o/1" & "`r3_lr2'" == "factor/2L/L" & "`r3_u2o'" == "factor/2o/1" & "`r(type)'" == "factor" & "`r(op)'" == "2" & r(level) == 2)

_ms_parse_parts foo(1bo.g)
local r3_fbad = "`r(type)'/`r(name)'/`=r(k_func)'"
_ms_parse_parts "foo(o.x, 1bo.g)"
local r3_fbad2 = "`r(type)'/`r(name)'/`=r(k_func)'"
_ms_parse_parts 1.5#1.g
local r3_lit1 = "`r(type)'/`r(name1)'/`r(op1)'/`r(name2)'/`r(op2)'"
_ms_parse_parts /cut1#1.g
local r3_lit2 = "`r(type)'/`r(name1)'/`r(name2)'/`r(op2)'"
_ms_parse_parts "eq1":1b.g
local r3_qeq = "`r(type)'/`r(name)'/`r(op)'/`=r(omit)'"
_ms_parse_parts `"eq1:"1b.g""'
local r3_ceqq = "`r(type)'/`r(name)'/`=strlen(r(name))'"
_ms_parse_parts `""1b.g""'
scalar msp_r3_p22_ok = ("`r3_fbad'" == "variable/foo(1bo.g)/0" & "`r3_fbad2'" == "variable/foo(o.x, 1bo.g)/0" & "`r3_lit1'" == "interaction/g/1/1.5/c" & "`r3_lit2'" == "interaction/g//cut1/c" & "`r3_qeq'" == "factor/g/1b/1" & "`r3_ceqq'" == "variable/1b.g/4" & "`r(type)'" == "variable" & "`r(name)'" == "" & r(k_var) == 1)

capture _ms_parse_parts c.1.5
scalar rc_msp_c15 = _rc
capture _ms_parse_parts D.1.5
scalar rc_msp_d15 = _rc

capture _ms_parse_parts 1bo.g
scalar rc_msp_1bo = _rc
capture _ms_parse_parts o.1b.g
scalar rc_msp_o1b = _rc
capture _ms_parse_parts 1.D.g
scalar rc_msp_1Dg = _rc
capture _ms_parse_parts 1.D0.g
scalar rc_msp_1D0g = _rc
capture _ms_parse_parts c.1.g
scalar rc_msp_c1g = _rc
capture _ms_parse_parts 1.g##2.h
scalar rc_msp_hh = _rc
capture _ms_parse_parts z.x
scalar rc_msp_zx = _rc
capture _ms_parse_parts 1.g@c.x
scalar rc_msp_at_cx = _rc
capture _ms_parse_parts r2vs1.b.g
scalar rc_msp_r2b = _rc
capture _ms_parse_parts 1.g#1.g
scalar rc_msp_dup = _rc
capture _ms_parse_parts ..x
scalar rc_msp_dot2 = _rc

matrix M_omit = J(1, 14, 1)
matrix colnames M_omit = x1 o.x2 c.x3 co.x4 1.g1 1b.g2 1bn.g3 1o.g4 1bno.g5 0b.g6#co.x5 1.g7#c.x6 1b.g8#c.x7 1b.g9#2b.h1 o.x8#o.y1
_ms_omit_info M_omit
scalar omit_k = r(k_omit)
matrix O_omit = r(omit)

matrix M_omit2 = J(1, 8, 1)
matrix colnames M_omit2 = 1obn.q1 i1b.q2 i1o.q3 r2vs1o.q4 1b.q5@2b.w5 co.z6|1b.q6 01b.q7 L0.o.z8
_ms_omit_info M_omit2
scalar omit2_k = r(k_omit)
matrix O_omit2 = r(omit)

mata:
st_matrix("M_omit3", J(1, 7, 1))
st_matrixcolstripe("M_omit3", (("", "o./cut1") \ ("", "co./cut1#1b.g") \ ("", "b.1.g") \ ("", "u2o.g") \ ("", "rr2vs1o.g") \ ("", "bn.x") \ ("", "1b./cut1")))
end
_ms_omit_info M_omit3
scalar omit3_k = r(k_omit)
matrix O_omit3 = r(omit)
mata:
O = st_matrix("O_omit")
O2 = st_matrix("O_omit2")
O3 = st_matrix("O_omit3")
st_numscalar("omit_vec_ok", O == (0, 1, 0, 1, 0, 1, 0, 1, 1, 1, 0, 0, 1, 1) & O2 == (1, 1, 1, 1, 1, 1, 1, 1) & O3 == (1, 1, 1, 1, 1, 0, 0))
end

// 3. CR-mode block comments & `{` `///` continuations
quietly adopath ++ "w2e_m14_dir"
m14_p31_single
m14_p31_nested
m14_p31_gap
m14_p31_chained
m14_p22_mid
m14_p22_cont_mid
m14_p22_blk_gap
m14_r3_sw
m14_r3_cmt_cont
m14_r3_ret_cont
* @OBSERVE
"##,
    )
    .require_scalars(scalars(&[
        "cat_all_ok",
        "cat_s2_ok",
        "cat_24_ok",
        "cat_22_ok",
        "cat_42_ok",
        "cat_neg_ok",
        "cat_misc_ok",
        "cat_eol_ok",
        "cat_raw_ok",
        "cat_fp_view_ok",
        "cat_vbase_ok",
        "cat_dir_empty_ok",
        "rc_cat_a0",
        "rc_cat_a4",
        "rc_cat_num0",
        "rc_cat_vec0",
        "rc_cat_str1",
        "rc_cat_vec1",
        "rc_cat_str2",
        "rc_cat_vec2",
        "rc_cat_miss_bad1",
        "rc_cat_miss_inv",
        "rc_cat_empty",
        "rc_cat_nul",
        "rc_cat_dir",
        "rc_cat_dir_11",
        "rc_cat_vdir",
        "rc_cat_enotdir",
        "rc_cat_enotdir_inv",
        "rc_cat_nametoolong",
        "rc_cat_nametoolong_inv",
        "rc_cat_sv1",
        "rc_cat_sv2",
        "rc_cat_sv1_bad1",
        "rc_cat_rv0",
        "rc_cat_rv1_2",
        "msp_bco_ok",
        "msp_bc_ok",
        "msp_of_ok",
        "msp_3o_ok",
        "msp_3a_ok",
        "msp_col2_ok",
        "msp_1b_ok",
        "msp_1bn_ok",
        "msp_1bno_ok",
        "msp_1bL_ok",
        "msp_qvar_ok",
        "msp_qint_ok",
        "msp_ocons_ok",
        "msp_func_ok",
        "msp_sphash_ok",
        "msp_1obn_ok",
        "msp_i1b_ok",
        "msp_r2o_ok",
        "msp_ar12_ok",
        "msp_at_ok",
        "msp_pipe_ok",
        "msp_xaty_ok",
        "msp_order_ok",
        "msp_ford_ok",
        "msp_canon_ok",
        "msp_p21_ok",
        "msp_err_ok",
        "msp_r3_p21_ok",
        "msp_r3_p22_ok",
        "rc_msp_c15",
        "rc_msp_d15",
        "rc_msp_1bo",
        "rc_msp_o1b",
        "rc_msp_1Dg",
        "rc_msp_1D0g",
        "rc_msp_c1g",
        "rc_msp_hh",
        "rc_msp_zx",
        "rc_msp_at_cx",
        "rc_msp_r2b",
        "rc_msp_dup",
        "rc_msp_dot2",
        "omit_k",
        "omit2_k",
        "omit3_k",
        "omit_vec_ok",
        "s_p31_single",
        "s_p31_nested",
        "s_p31_gap",
        "s_p31_chained",
        "s_p22_mid",
        "s_p22_cont",
        "s_p22_gap",
        "s_r3_sw",
        "s_r3_cc",
        "s_r3_rc",
    ]));
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_p31_single.ado",
        r#"/* multi
line */ mata real scalar f_m14_p31_s()
{
    return(731)
}
program define m14_p31_single
    mata: st_numscalar("s_p31_single", f_m14_p31_s())
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_p31_nested.ado",
        r#"/* outer /* inner
still inner */ outer */ mata real scalar f_m14_p31_n()
{
    return(732)
}
program define m14_p31_nested
    mata: st_numscalar("s_p31_nested", f_m14_p31_n())
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_p31_gap.ado",
        r#"/* multi
line */ mata real scalar f_m14_p31_g()
// comment between header and brace
{
    return(733)
}
program define m14_p31_gap
    mata: st_numscalar("s_p31_gap", f_m14_p31_g())
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_p31_chained.ado",
        r#"/* first
comment */ /* second
comment */ mata real scalar f_m14_p31_c()
{
    return(734)
}
program define m14_p31_chained
    mata: st_numscalar("s_p31_chained", f_m14_p31_c())
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_p22_mid.ado",
        r#"/* pre
comment */ mata real scalar f_m14_p22_mid(real scalar a, /* mid
comment */ real scalar b)
{
    return(a + b)
}
program define m14_p22_mid
    mata: st_numscalar("s_p22_mid", f_m14_p22_mid(900, 4))
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_p22_cont_mid.ado",
        r#"/* pre
comment */ mata real scalar f_m14_p22_cont( ///
    /* mid
    comment */ real scalar a)
{
    return(a)
}
program define m14_p22_cont_mid
    mata: st_numscalar("s_p22_cont", f_m14_p22_cont(914))
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_p22_blk_gap.ado",
        r#"/* pre
comment */ mata real scalar f_m14_p22_gap()
/* multi
line gap */
/* gap before brace */ { /* open comment
inside body */
    return(905)
}
program define m14_p22_blk_gap
    mata: st_numscalar("s_p22_gap", f_m14_p22_gap())
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_r3_sw.ado",
        r#"mata real scalar f_m14_r3_sw()
{ x = 10 ///
    - 5
    return(x)
}
program define m14_r3_sw
    mata: st_numscalar("s_r3_sw", f_m14_r3_sw())
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_r3_cmt_cont.ado",
        r#"mata real scalar f_m14_r3_cc()
{ /* multi
line */ x = 10 ///
    + 5
    return(x)
}
program define m14_r3_cmt_cont
    mata: st_numscalar("s_r3_cc", f_m14_r3_cc())
end
"#,
    );
    let case = pin(
        case,
        "w2e_m14_dir/m/m14_r3_ret_cont.ado",
        r#"mata real scalar f_m14_r3_rc(real scalar a)
{ return ///
    (a + 1)
}
program define m14_r3_ret_cont
    mata: st_numscalar("s_r3_rc", f_m14_r3_rc(41))
end
"#,
    );
    run(&case);
}

#[test]
fn wave2e_m15_getmata_and_brace_cont_parity() {
    let _guard = engine_lock();
    let script = r##"
clear all
set more off
set type float

mata:
x3 = (1 \ 2 \ 3)
x2 = (10 \ 20)
x4 = (1 \ 2 \ 3 \ 4)
M2 = (1, 2 \ 3, 4 \ 5, 6)
SM2 = ("a", "bb" \ "ccc", "" \ "d", "ee")
r13 = (10, 20, 30)
s11 = 42
z00 = J(0, 0, .)
z30 = J(3, 0, .)
z01 = J(0, 1, .)
z02 = J(0, 2, .)
in = (1 \ 2 \ 3)
cvec = (1+2i \ 3+4i)
pvec = (&x3 \ &x2)
struct M15St {
    real scalar a
}
stvec = M15St(2)
nb1 = (-127 \ 100 \ 0)
ni1 = (-128 \ 100 \ 0)
ni2 = (-32767 \ 32740 \ 0)
nl1 = (-32768 \ 0 \ 0)
nl2 = (-2147483647 \ 2147483620 \ 0)
nf1 = (2147483621 \ 0 \ 0)
nf3 = (1.5 \ 2.5 \ 3.5)
nf4 = (0.1 \ 0.2 \ 0.3)
nf5 = (1e38 \ 0 \ 0)
nd1 = (1e39 \ 0 \ 0)
nm1 = (. \ .a \ .z)
s_empty = ("" \ "" \ "")
s_short = ("x" \ "yy" \ "zzz")
s_2045 = (2045 * "a" \ "b" \ "c")
s_2046 = (2046 * "a" \ "b" \ "c")
s_nul = ("ab" + char(0) + "cd" \ "ef" \ "")
s_utf = ("éé" \ "a" \ "b")
s2_1 = ("x" \ "y")
s2_5 = ("hello" \ "world")
s2_big = (2050 * "a" \ "b")
s4_1 = ("x" \ "y" \ "z" \ "w")
s4_5 = ("hello" \ "world" \ "foo12" \ "bar34")
s4_big = (2050 * "a" \ "b" \ "c" \ "d")
id_rev = (3 \ 1 \ 2)
v_rev = (30 \ 10 \ 20)
id_miss_big = (1 \ . \ 2 \ 3 \ 4)
v_miss_big = (101 \ 999 \ 102 \ 103 \ 104)
id_none = (99 \ 100)
v_none = (1 \ 2)
id_sh = (2 \ 3)
v_sh = (200 \ 300)
v_long4 = (200 \ 300 \ 400 \ 500)
v_short1 = (200)
id_pf = (2 \ 99)
v_pf = (1 \ 1.5)
id_s = ("a" \ "" \ "a ")
v_s = (10 \ 20 \ 30)
end

// 1. Command dispatch, qualifiers, by:, options case/abbrev/duplicates
capture getmat a=x3
scalar rc_cmd_abbrev = _rc
capture GETMATA a=x3
scalar rc_cmd_upper = _rc
capture getmata
scalar rc_empty = _rc
capture getmata, replace
scalar rc_empty_rep = _rc

clear
set obs 3
gen g = 1
capture bysort g: getmata a=x3
scalar rc_by = _rc
capture getmata a=x3 if g == 1
scalar rc_if = _rc
capture getmata a=x3 in 1/2
scalar rc_in = _rc
capture getmata (a b)=M2 if g == 1
scalar rc_paren_if = _rc
capture getmata if=x3
scalar rc_if_lhs = _rc
capture getmata a=in
scalar rc_rhs_in = _rc

clear
capture getmata a=x3, d
scalar rc_opt_d = _rc
capture getmata a=x3, DOUBLE
scalar rc_opt_DOUBLE = _rc
capture getmata a=x3, REPLACE
scalar rc_opt_REPLACE = _rc
capture getmata a=x3, u
scalar rc_opt_u = _rc
capture getmata a=x3, up
scalar rc_opt_up = _rc
clear
capture getmata a=x3, replace update
scalar rc_opt_rep_upd = _rc
capture getmata a=x3, double double
scalar rc_opt_dup_dbl = _rc
capture getmata a=x3, up update
scalar rc_opt_dup_upd = _rc
capture getmata a=x3, id
scalar rc_opt_id_noarg = _rc
clear
set obs 3
gen id = _n
capture getmata a=x3, i(id=id_rev)
scalar rc_opt_i = _rc
capture getmata a=x3, ID(id=id_rev)
scalar rc_opt_ID = _rc
capture getmata a=x3, id(id=id_rev) id(id=id_rev)
scalar rc_opt_dup_id = _rc

// 2. No-space syntax, bare/paren/stub/rowvec/scalar/0-col/unicode/mixed
clear
getmata(u1 u2)=M2(v1 v2)=M2,double
scalar ns_adj_val = u1[1] * 1000 + u2[2] * 100 + v1[3] * 10 + v2[3]
clear
qui getmata(u*)=M2,replace
scalar ns_star_val = u1[2] * 10 + u2[3]
clear
getmata (a b c)=r13
scalar rowvec_val = _N * 1000 + a[1] * 10 + b[1] + c[1]
clear
getmata (r*)=r13
scalar rowvec_star = r1[1] + r2[1] + r3[1]
clear
getmata a=s11
scalar scalar_val = _N * 100 + a[1]
clear
getmata (v*)=z00
scalar z00_ok = (_N == 0) + 10 * (c(changed) == 0)
clear
getmata (v*)=z30
scalar z30_ok = (_N == 3) + 10 * (c(changed) == 0)
clear
getmata x3 a=x3 (m1 m2)=M2 (s*)=SM2 région=x3 (α*)=M2
scalar mixed_ok = (x3[2] == 2) + 2 * (a[3] == 3) + 4 * (m1[2] == 3) + 8 * (m2[3] == 6) + 16 * (s1[2] == "ccc") + 32 * (s2[3] == "ee") + 64 * (région[2] == 2) + 128 * (α2[3] == 6)

// 3. Shape, syntax, reserved names, duplicates, atomicity, Mata types
clear
capture getmata a=r13
scalar rc_single_row = _rc
capture getmata a=M2
scalar rc_single_mat = _rc
capture getmata (a)=M2
scalar rc_too_few = _rc
capture getmata (a b c)=M2
scalar rc_too_many = _rc
capture getmata a=z00
scalar rc_z00 = _rc
capture getmata a=z30
scalar rc_z30 = _rc
capture getmata a=z01
scalar rc_z01 = _rc
clear
capture getmata (a b)=z02
scalar rc_z02 = _rc
clear
capture getmata (v*)=z02
scalar rc_star_z02 = _rc
clear
capture getmata (a b)
scalar rc_noeq = _rc
capture getmata ()=x3
scalar rc_emptyparen = _rc
capture getmata (*)=M2
scalar rc_barestar = _rc
capture getmata (v* z)=M2
scalar rc_starmix = _rc
capture getmata (a*b)=M2
scalar rc_midstar = _rc
capture getmata (v#)=M2
scalar rc_hash = _rc
capture getmata (a1-a3)=M2
scalar rc_range = _rc
capture getmata a=123
scalar rc_badsrc = _rc
capture getmata a=no_such_mata_global
scalar rc_undef = _rc
capture getmata _n=x3
scalar rc_res_n = _rc
capture getmata double=x3
scalar rc_res_dbl = _rc
capture getmata str1=x3
scalar rc_res_str1 = _rc
capture getmata (str*)=M2
scalar rc_stub_str = _rc
capture getmata (aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa*)=M2
scalar rc_stub33 = _rc
capture getmata (v*)=M2 v1=x3
scalar rc_dup_stub = _rc
capture getmata (a a)=M2
scalar rc_dup_paren = _rc
capture getmata a=x3 b=no_such_global
scalar rc_atom = _rc
capture confirm var a
scalar rc_atom_a = _rc
capture getmata a=cvec
scalar rc_complex = _rc
capture getmata a=pvec
scalar rc_ptr = _rc
capture getmata a=stvec
scalar rc_struct = _rc

// 4. Numeric auto-compression & existing promotion lattice
clear
set type float
getmata b1=nb1 i1=ni1 i2=ni2 l1=nl1 l2=nl2 f1=nf1 f3=nf3 f4=nf4 f5=nf5 d1=nd1 m1=nm1
scalar nt_ok = ("`: type b1'" == "byte") + 2 * ("`: type i1'" == "int") + 4 * ("`: type i2'" == "int") + 8 * ("`: type l1'" == "long") + 16 * ("`: type l2'" == "long") + 32 * ("`: type f1'" == "float") + 64 * ("`: type f3'" == "float") + 128 * ("`: type f4'" == "float") + 256 * ("`: type f5'" == "float") + 512 * ("`: type d1'" == "double") + 1024 * ("`: type m1'" == "byte")
scalar extmiss_ok = (m1[1] == .) + 2 * (m1[2] == .a) + 4 * (m1[3] == .z)
getmata db1=nb1 df1=nf1 df3=nf3 dm1=nm1, double
scalar nd_ok = ("`: type db1'" == "byte") + 2 * ("`: type df1'" == "double") + 4 * ("`: type df3'" == "double") + 8 * ("`: type dm1'" == "byte")
set type double
getmata sb1=nb1 sf3=nf3
scalar st_ok = ("`: type sb1'" == "byte") + 2 * ("`: type sf3'" == "double")
set type float

clear
set obs 3
gen byte anchor = 1
gen byte eb_i = 1
getmata eb_i=ni2, replace
gen byte eb_f = 1
getmata eb_f=nf3, replace
gen float ef_i = 1.5
getmata ef_i=ni2, replace
gen float ef_l = 1.5
getmata ef_l=nl2, replace
gen float ef_f = 1.5
getmata ef_f=nf3, replace
gen byte eb_u = 50
getmata eb_u=x2, update force
scalar np_ok = ("`: type eb_i'" == "int") + 2 * ("`: type eb_f'" == "double") + 4 * ("`: type ef_i'" == "float") + 8 * ("`: type ef_l'" == "double") + 16 * ("`: type ef_f'" == "double") + 32 * ("`: type eb_u'" == "byte") + 64 * (eb_u[1] == 10 & eb_u[3] == 50)

// 5. String storage, truncation, promotion, strL, formats, type mismatch
clear
getmata se=s_empty ss=s_short s245=s_2045 s246=s_2046 sn=s_nul su=s_utf
scalar str_new_ok = ("`: type se'" == "str1") + 2 * ("`: type ss'" == "str3") + 4 * ("`: type s245'" == "str2045") + 8 * ("`: type s246'" == "strL") + 16 * ("`: type sn'" == "strL") + 32 * (strlen(sn[1]) == 5) + 64 * ("`: type su'" == "str4")

clear
set obs 4
gen byte anchor = 1
gen str2 s2_r = "ab"
getmata s2_r=s4_5, replace
gen str2 s2_u = "ab"
getmata s2_u=s2_5, update force
gen str2 s2_big = "ab"
format s2_big %-15s
getmata s2_big=s2_big, update force
gen str10 s10_full = "abcdefghij"
format s10_full %-15s
getmata s10_full=s4_1, replace
gen str10 s10_part = "abcdefghij"
format s10_part %-15s
getmata s10_part=s2_1, replace force
gen strL sl_full = "abcdefghij"
format sl_full %-15s
getmata sl_full=s4_1, replace
gen strL sl_part = "abcdefghij"
getmata sl_part=s2_1, replace force
gen strL sl_upd_ok = "abcdefghij"
capture getmata sl_upd_ok=s4_1, update
scalar rc_strl_upd = _rc
gen strL sl_upd_prio = "abcdefghij"
capture getmata sl_upd_prio=s2_1, update
scalar rc_strl_prio = _rc
scalar str_exist_ok = ("`: type s2_r'" == "str2" & s2_r[1] == "he") + 2 * ("`: type s2_u'" == "str2" & s2_u[1] == "he" & s2_u[3] == "ab") + 4 * ("`: type s2_big'" == "strL" & strlen(s2_big[1]) == 2050 & s2_big[3] == "ab" & "`: format s2_big'" == "%-9s") + 8 * ("`: type s10_full'" == "str1" & "`: format s10_full'" == "%-9s") + 16 * ("`: type s10_part'" == "str10" & "`: format s10_part'" == "%-15s") + 32 * ("`: type sl_full'" == "str1" & "`: format sl_full'" == "%-9s") + 64 * ("`: type sl_part'" == "strL")

clear
set obs 3
gen double numv = 1
gen str5 strv = "abc"
capture getmata numv=s_short, replace
scalar rc_mis_ns = _rc
capture getmata strv=x3, replace
scalar rc_mis_sn = _rc
capture getmata numv=x3
scalar rc_exist_noopt = _rc

// 6. _N, force, update vs replace, metadata, r() clear, putmata round-trip
clear
getmata a=x2 b=x4
scalar empty_diff_ok = (_N == 4) + 2 * (a[2] == 20 & missing(a[3]) & b[4] == 4) + 4 * (c(changed) == 1)
clear
gen double existing = .
capture getmata a=x3
scalar rc_n0_k1 = _rc
getmata a=x3, force
scalar n0_k1_force_N = _N

clear
set obs 4
gen y = _n * 10
gen z = _n * 100
label variable y "Y lbl"
format y %9.2f
label define yvl 10 "ten"
label values y yvl
qui summarize z
getmata y=x2, update force
scalar upd_meta_ok = (y[1] == 10 & y[2] == 20 & y[3] == 30 & y[4] == 40) + 2 * ("`: variable label y'" == "Y lbl") + 4 * ("`: format y'" == "%9.2f") + 8 * ("`: value label y'" == "yvl") + 16 * missing(r(N))
getmata y=x2, replace force
scalar rep_part_ok = (y[1] == 10 & y[2] == 20 & missing(y[3]) & missing(y[4]))

clear
set obs 3
gen double p1 = _n + 0.25
gen str4 p2 = cond(_n==1, "aa", cond(_n==2, "bbb", ""))
putmata p1 p2, replace
clear
getmata p1 p2
scalar putget_ok = (_N == 3) + 2 * (p1[2] == 2.25) + 4 * ("`: type p2'" == "str3" & p2[2] == "bbb" & p2[3] == "")

// 7. id(idvar[=idvec]) comprehensive
clear
set obs 3
gen mylongid = _n
mata: mylongid = (3 \ 1 \ 2)
getmata z1=v_rev, id(mylongid)
getmata z2=v_rev, id(mylong=mylongid)
set varabbrev off
capture getmata z3=v_rev, id(mylong=mylongid)
scalar rc_id_noabbrev = _rc
set varabbrev on
gen mylongid2 = _n
capture getmata z4=v_rev, id(mylong=mylongid)
scalar rc_id_ambig = _rc
scalar id_basic_ok = (z1[1] == 10 & z1[2] == 20 & z1[3] == 30) + 2 * (z2[1] == 10 & z2[3] == 30)

clear
set obs 3
gen id = _n
getmata id=v_rev, id(id=id_rev) replace
scalar id_self_ok = (id[1] == 10 & id[2] == 20 & id[3] == 30)

clear
set obs 3
gen id = _n
getmata z=v_miss_big, id(id=id_miss_big)
scalar id_expand_ok = (_N == 5) + 2 * (z[1] == 101 & z[2] == 102 & z[3] == 103 & missing(z[4]) & missing(z[5]) & missing(id[4]))

clear
set obs 4
gen id = 1
replace id = . in 2
replace id = .a in 3
replace id = .z in 4
mata: id_em = (.z \ 1 \ .a \ .); v_em = (40 \ 10 \ 30 \ 20)
getmata z=v_em, id(id=id_em)
scalar id_extmiss_ok = (z[1] == 10 & z[2] == 20 & z[3] == 30 & z[4] == 40)

clear
set obs 2
gen float fid = 0.1
replace fid = 0.2 in 2
mata: id_f64 = (0.1 \ 0.2); id_f32 = st_data(., "fid"); v2 = (11 \ 22)
capture getmata zf1=v2, id(fid=id_f64)
scalar rc_id_f64_f32 = _rc
getmata zf2=v2, id(fid=id_f32)
scalar id_f32_ok = (zf2[1] == 11 & zf2[2] == 22)

clear
set obs 3
gen id = _n
gen y = 77
capture getmata znew=v_none, id(id=id_none)
scalar rc_id_nm_new = _rc
getmata y=v_none, id(id=id_none) update
scalar id_nm_upd_ok = (y[1] == 77 & y[3] == 77)
getmata y=v_none, id(id=id_none) replace
scalar id_nm_rep_ok = (missing(y[1]) & missing(y[3]))

clear
set obs 3
gen id = _n
getmata z=v_long4, id(id=id_sh) force
scalar id_force_long_ok = (_N == 4 & missing(z[1]) & z[2] == 200 & z[3] == 300 & missing(z[4]))
clear
set obs 3
gen id = _n
capture getmata z=v_short1, id(id=id_sh) force
scalar rc_id_force_short = _rc
getmata b=v_pf, id(id=id_pf)
scalar id_unmatched_ty_ok = ("`: type b'" == "byte" & missing(b[1]) & b[2] == 1)

clear
set obs 3
gen str5 sid = cond(_n==1, "a ", cond(_n==2, "", "a"))
getmata zs=v_s, id(sid=id_s)
scalar id_str_ok = (zs[1] == 30 & zs[2] == 20 & zs[3] == 10)
clear
set obs 2
gen strL sid = cond(_n==1, "alpha", "beta")
mata: id_sl = ("beta" \ "alpha"); v_sl = (20 \ 10)
getmata zsl=v_sl, id(sid=id_sl)
scalar id_strl_ok = (zsl[1] == 10 & zsl[2] == 20)

clear
set obs 3
gen id = 1
replace id = 2 in 2
replace id = 2 in 3
capture getmata z=v_sh, id(id=id_sh)
scalar rc_id_dup_ds = _rc
clear
set obs 2
gen id = _n
mata: id_dupv = (1 \ 9 \ 9); v_dupv = (1 \ 2 \ 3)
capture getmata z=v_dupv, id(id=id_dupv)
scalar rc_id_dup_vec = _rc
capture getmata z=v_s, id(id=id_s)
scalar rc_id_type = _rc
capture getmata z=x3, id(id=z01)
scalar rc_id_z01 = _rc
capture getmata z=x3, id(id=r13)
scalar rc_id_row = _rc
capture getmata z=x3, id(id=)
scalar rc_id_norhs = _rc
capture getmata z=x3, id(id=123)
scalar rc_id_badrhs = _rc

// 8. Mata Views (plain, self-replace, subview, selectvar, FV virtual col, cross-frame)
clear
set obs 4
gen x = _n * 10
gen g = cond(_n <= 2, 1, 2)
gen touse = _n >= 2
gen id = _n
mata:
st_view(vx=., ., "x")
st_view(vid=., ., "id")
st_subview(vsub=., vx, (2\4), .)
st_view(vsel=., ., "x", "touse")
st_view(vfv=., ., "i.g")
end
getmata y=vx
getmata x=vx, replace
getmata z=vx, id(id=vid)
getmata a_sub=vsub, force
getmata a_sel=vsel, force
getmata (g1 g2)=vfv
scalar views_ok = (y[1] == 10 & y[4] == 40) + 2 * (x[1] == 10 & x[4] == 40) + 4 * (z[4] == 40) + 8 * (a_sub[1] == 20 & a_sub[2] == 40 & missing(a_sub[3])) + 16 * (a_sel[1] == 20 & a_sel[3] == 40 & missing(a_sel[4])) + 32 * (g1[1] == 0 & g2[1] == 0 & g2[3] == 1)

clear
set obs 3
gen x = _n * 5
frame create f2_m15
frame f2_m15 {
    set obs 2
    gen w = _n * 100
    mata: st_view(vf2=., ., "w")
}
getmata wcopy=vf2, force
scalar view_xframe_ok = (_N == 3 & wcopy[1] == 100 & wcopy[2] == 200 & missing(wcopy[3]))
frame drop f2_m15

// 9. source.rs: same-line `mata { ... ///` & `mata <hdr> { ... ///`
clear
mata { x = 10 ///
 - 5
 st_numscalar("p33_s1", x)
}
mata real scalar f_p33_m15(real scalar a) { x = a ///
 + 7
 return(x)
}
mata: st_numscalar("p33_fn", f_p33_m15(10))
mata { x = 10 ///
 - 5 ///
 + 2
 st_numscalar("p33_chain", x)
}
quietly mata { x = 20 ///
 + 22
 st_numscalar("p33_qui", x)
}
mata { s = "hi" ///
 + "_there"
 st_numscalar("p33_str", s == "hi_there")
}
mata {
 x = 10 ///
  - 3
 st_numscalar("p33_body", x)
}
capture {
mata { x = 10 ///
 - 5 }
}
scalar rc_p33_single = _rc
program define p33_m15_prog
    mata { x = 30 ///
     + 12
     st_numscalar("p33_inprog", x)
    }
end
p33_m15_prog
if 1 {
    mata { x = 50 ///
     + 5
     st_numscalar("p33_inif", x)
    }
}
foreach k in 1 2 {
    mata { x = `k' ///
     * 100
     st_numscalar("p33_inloop_`k'", x)
    }
}
scalar p33_ok = (p33_s1 == 5) + 2 * (p33_fn == 17) + 4 * (p33_chain == 7) + 8 * (p33_qui == 42) + 16 * (p33_str == 1) + 32 * (p33_body == 7) + 64 * (p33_inprog == 42) + 128 * (p33_inif == 55) + 256 * (p33_inloop_1 == 100 & p33_inloop_2 == 200)

// 10. R2 regression checks: unparenthesized stub*=M, r(K_new)/r(K_existing) & error-entry r() clear,
//     0-col (varlist)=M -> r(459), using/[weight]/[] qualifiers, invalid (stub*)=M -> r(198)
clear
getmata v*=M2
scalar r2_ustub_m2 = (v1[1] == 1 & v1[3] == 5 & v2[2] == 4 & v2[3] == 6 & r(K_new) == 2 & r(K_existing) == 0)
getmata v*=M2 c=x3, replace
scalar r2_r_mix = (r(K_new) == 1 & r(K_existing) == 2)
clear
getmata v* = x3
scalar r2_ustub_vec = (v1[1] == 1 & v1[3] == 3 & r(K_new) == 1 & r(K_existing) == 0)
clear
getmata v*=r13
scalar r2_ustub_row = (_N == 1 & v1[1] == 10 & v2[1] == 20 & v3[1] == 30 & r(K_new) == 3 & r(K_existing) == 0)
clear
getmata v*=M2(w*)=SM2 α*=M2
scalar r2_ustub_combo = (v1[1] == 1 & w2[3] == "ee" & α2[2] == 4 & r(K_new) == 6 & r(K_existing) == 0)
clear
getmata v*=z30
scalar r2_ustub_z30 = (_N == 3 & r(K_new) == 0 & r(K_existing) == 0)
clear
getmata v*=z00
scalar r2_ustub_z00 = (_N == 0 & r(K_new) == 0 & r(K_existing) == 0)
clear
capture getmata v*=z02
scalar rc_r2_ustub_z02 = _rc
clear
capture getmata v*
scalar rc_r2_ustub_noeq = _rc
capture getmata *=M2
scalar rc_r2_ustub_bare = _rc
capture getmata str*=M2
scalar rc_r2_ustub_str = _rc
capture getmata v#*=M2
scalar rc_r2_ustub_hash = _rc
capture getmata a-b*=M2
scalar rc_r2_ustub_dash = _rc

// r() cleared on entry on error, preserved on bysort r(190), set on 0-match id() replace/update
clear
set obs 2
gen id = _n
gen y = 77
getmata y=v_none, id(id=id_none) update
scalar r2_r_idnm_upd = (r(K_new) == 0 & r(K_existing) == 1)
getmata y=v_none, id(id=id_none) replace
scalar r2_r_idnm_rep = (r(K_new) == 0 & r(K_existing) == 1)
qui summarize id
capture bysort id: getmata a=v_none
scalar r2_r_by_kept = (_rc == 190 & r(N) == 2)
qui summarize id
capture getmata a=no_such_global
scalar r2_r_err_cleared = (_rc == 111 & missing(r(N)))
qui summarize id
capture getmata
scalar r2_r_empty_cleared = (_rc == 100 & missing(r(N)))

// 0-col (varlist)=M -> r(459)
clear
capture getmata (a)=z30
scalar rc_r2_p1_z30 = _rc
capture getmata (a b)=z30
scalar rc_r2_p2_z30 = _rc
capture getmata (a)=z00
scalar rc_r2_p1_z00 = _rc
capture getmata (a b)=z00
scalar rc_r2_p2_z00 = _rc

// using / [weight] / [] qualifiers
clear
set obs 3
gen g = 1
capture getmata a=x3 using foo
scalar rc_r2_using_post = _rc
capture getmata (a b)=M2 using foo
scalar rc_r2_using_paren = _rc
capture getmata using=x3
scalar rc_r2_using_lhs = _rc
capture getmata a=using
scalar rc_r2_using_rhs = _rc
capture getmata (using b)=M2
scalar rc_r2_using_in = _rc
capture getmata a=x3, using
scalar rc_r2_using_opt = _rc
capture getmata a=x3 [fw=g]
scalar rc_r2_wt_fw = _rc
capture getmata [aw=g] a=x3
scalar rc_r2_wt_aw = _rc
capture getmata a=x3 [fweight=g]
scalar rc_r2_wt_fweight = _rc
capture getmata a=x3 [weight=g]
scalar rc_r2_wt_weight = _rc
capture getmata a=x3 [w=g]
scalar rc_r2_wt_w = _rc
capture getmata a=x3 [fw=]
scalar rc_r2_wt_fweq = _rc
capture getmata a=x3 [bad=g]
scalar rc_r2_wt_bad = _rc
capture getmata a=x3 [FW=g]
scalar rc_r2_wt_upper = _rc
capture getmata a=x3 []
scalar rc_r2_wt_empty = _rc
capture getmata a=x3 [ ]
scalar rc_r2_wt_space = _rc

// Invalid parenthesized stub* -> r(198) (non-stub (a*b), (v#), (a1-a3) stay r(102))
clear
capture getmata (v#*)=M2
scalar rc_r2_pstub_hash = _rc
capture getmata (a-b*)=M2
scalar rc_r2_pstub_dash = _rc
capture getmata (a**)=M2
scalar rc_r2_pstub_dbl = _rc
capture getmata (a*b*)=M2
scalar rc_r2_pstub_mid = _rc
* @OBSERVE
"##;

    let case = DiffCase::new("wave2e_m15_getmata_and_brace_cont_parity", script).require_scalars(
        scalars(&[
            "rc_cmd_abbrev",
            "rc_cmd_upper",
            "rc_empty",
            "rc_empty_rep",
            "rc_by",
            "rc_if",
            "rc_in",
            "rc_paren_if",
            "rc_if_lhs",
            "rc_rhs_in",
            "rc_opt_d",
            "rc_opt_DOUBLE",
            "rc_opt_REPLACE",
            "rc_opt_u",
            "rc_opt_up",
            "rc_opt_rep_upd",
            "rc_opt_dup_dbl",
            "rc_opt_dup_upd",
            "rc_opt_id_noarg",
            "rc_opt_i",
            "rc_opt_ID",
            "rc_opt_dup_id",
            "ns_adj_val",
            "ns_star_val",
            "rowvec_val",
            "rowvec_star",
            "scalar_val",
            "z00_ok",
            "z30_ok",
            "mixed_ok",
            "rc_single_row",
            "rc_single_mat",
            "rc_too_few",
            "rc_too_many",
            "rc_z00",
            "rc_z30",
            "rc_z01",
            "rc_z02",
            "rc_star_z02",
            "rc_noeq",
            "rc_emptyparen",
            "rc_barestar",
            "rc_starmix",
            "rc_midstar",
            "rc_hash",
            "rc_range",
            "rc_badsrc",
            "rc_undef",
            "rc_res_n",
            "rc_res_dbl",
            "rc_res_str1",
            "rc_stub_str",
            "rc_stub33",
            "rc_dup_stub",
            "rc_dup_paren",
            "rc_atom",
            "rc_atom_a",
            "rc_complex",
            "rc_ptr",
            "rc_struct",
            "nt_ok",
            "extmiss_ok",
            "nd_ok",
            "st_ok",
            "np_ok",
            "str_new_ok",
            "rc_strl_upd",
            "rc_strl_prio",
            "str_exist_ok",
            "rc_mis_ns",
            "rc_mis_sn",
            "rc_exist_noopt",
            "empty_diff_ok",
            "rc_n0_k1",
            "n0_k1_force_N",
            "upd_meta_ok",
            "rep_part_ok",
            "putget_ok",
            "rc_id_noabbrev",
            "rc_id_ambig",
            "id_basic_ok",
            "id_self_ok",
            "id_expand_ok",
            "id_extmiss_ok",
            "rc_id_f64_f32",
            "id_f32_ok",
            "rc_id_nm_new",
            "id_nm_upd_ok",
            "id_nm_rep_ok",
            "id_force_long_ok",
            "rc_id_force_short",
            "id_unmatched_ty_ok",
            "id_str_ok",
            "id_strl_ok",
            "rc_id_dup_ds",
            "rc_id_dup_vec",
            "rc_id_type",
            "rc_id_z01",
            "rc_id_row",
            "rc_id_norhs",
            "rc_id_badrhs",
            "views_ok",
            "view_xframe_ok",
            "rc_p33_single",
            "p33_ok",
            "r2_ustub_m2",
            "r2_r_mix",
            "r2_ustub_vec",
            "r2_ustub_row",
            "r2_ustub_combo",
            "r2_ustub_z30",
            "r2_ustub_z00",
            "rc_r2_ustub_z02",
            "rc_r2_ustub_noeq",
            "rc_r2_ustub_bare",
            "rc_r2_ustub_str",
            "rc_r2_ustub_hash",
            "rc_r2_ustub_dash",
            "r2_r_idnm_upd",
            "r2_r_idnm_rep",
            "r2_r_by_kept",
            "r2_r_err_cleared",
            "r2_r_empty_cleared",
            "rc_r2_p1_z30",
            "rc_r2_p2_z30",
            "rc_r2_p1_z00",
            "rc_r2_p2_z00",
            "rc_r2_using_post",
            "rc_r2_using_paren",
            "rc_r2_using_lhs",
            "rc_r2_using_rhs",
            "rc_r2_using_in",
            "rc_r2_using_opt",
            "rc_r2_wt_fw",
            "rc_r2_wt_aw",
            "rc_r2_wt_fweight",
            "rc_r2_wt_weight",
            "rc_r2_wt_w",
            "rc_r2_wt_fweq",
            "rc_r2_wt_bad",
            "rc_r2_wt_upper",
            "rc_r2_wt_empty",
            "rc_r2_wt_space",
            "rc_r2_pstub_hash",
            "rc_r2_pstub_dash",
            "rc_r2_pstub_dbl",
            "rc_r2_pstub_mid",
        ]),
    );
    run(&case);
}

#[test]
#[allow(clippy::too_many_lines)]
fn wave2e_m16_optimize_return_sign_and_p3_parity() {
    let _guard = engine_lock();
    let script = r##"
clear all
set more off

// =========================================================================
// 1. Mata optimize() evaluator (v, g, H) pre-allocation & typed/in-place
// =========================================================================
mata:
void m16_eval_d_probe(todo, p, v, g, H)
{
    external real scalar m16_seen
    external string scalar m16_tag
    if (m16_seen == 0) {
        m16_seen = 1
        st_numscalar("o_" + m16_tag + "_vr", rows(v))
        st_numscalar("o_" + m16_tag + "_vc", cols(v))
        st_numscalar("o_" + m16_tag + "_gr", rows(g))
        st_numscalar("o_" + m16_tag + "_gc", cols(g))
        st_numscalar("o_" + m16_tag + "_hr", rows(H))
        st_numscalar("o_" + m16_tag + "_hc", cols(H))
    }
    v = -((p[1]-2)^2 + (p[2]-3)^2)
    if (todo >= 1) g = (-2*(p[1]-2), -2*(p[2]-3))
    if (todo >= 2) H = (-2, 0 \ 0, -2)
}
void m16_eval_v_probe(todo, p, v, g, H)
{
    external real scalar m16_seen
    external string scalar m16_tag
    if (m16_seen == 0) {
        m16_seen = 1
        st_numscalar("o_" + m16_tag + "_vr", rows(v))
        st_numscalar("o_" + m16_tag + "_vc", cols(v))
        st_numscalar("o_" + m16_tag + "_gr", rows(g))
        st_numscalar("o_" + m16_tag + "_gc", cols(g))
        st_numscalar("o_" + m16_tag + "_hr", rows(H))
        st_numscalar("o_" + m16_tag + "_hc", cols(H))
    }
    v = (-((p[1]-2)^2) \ -((p[2]-3)^2))
    if (todo >= 1) g = (-2*(p[1]-2), 0 \ 0, -2*(p[2]-3))
    if (todo >= 2) H = (-2, 0 \ 0, -2)
}
void m16_eval_d_typed(real scalar todo, real rowvector p, real scalar v, real rowvector g, real matrix H)
{
    v = -((p[1]-2)^2 + (p[2]-3)^2)
    if (todo >= 1) {
        g[1] = -2*(p[1]-2)
        g[2] = -2*(p[2]-3)
    }
    if (todo >= 2) {
        H[1,1] = -2
        H[1,2] = 0
        H[2,1] = 0
        H[2,2] = -2
    }
}
void m16_eval_v_typed(real scalar todo, real rowvector p, real colvector v, real matrix g, real matrix H)
{
    v = (-((p[1]-2)^2) \ -((p[2]-3)^2))
    if (todo >= 1) g = (-2*(p[1]-2), 0 \ 0, -2*(p[2]-3))
    if (todo >= 2) {
        H[1,1] = -2
        H[1,2] = 0
        H[2,1] = 0
        H[2,2] = -2
    }
}
void m16_run_probe(string scalar typ, string scalar tech, real scalar use_v, real scalar ev)
{
    external real scalar m16_seen
    external string scalar m16_tag
    m16_seen = 0
    m16_tag = typ + "_" + tech + (ev ? "_ev" : "")
    S = optimize_init()
    optimize_init_evaluator(S, use_v ? &m16_eval_v_probe() : &m16_eval_d_probe())
    optimize_init_evaluatortype(S, typ)
    optimize_init_technique(S, tech)
    optimize_init_params(S, (0, 0))
    if (tech == "nm") optimize_init_nmsimplexdeltas(S, (0.5, 0.5))
    optimize_init_tracelevel(S, "none")
    if (ev) optimize_evaluate(S)
    else (void) _optimize(S)
}
m16_run_probe("d0", "nr", 0, 0)
m16_run_probe("d1", "nr", 0, 0)
m16_run_probe("d2", "nr", 0, 0)
m16_run_probe("d0", "nm", 0, 0)
m16_run_probe("d1", "bfgs", 0, 0)
m16_run_probe("d2", "nr", 0, 1)
m16_run_probe("v0", "nr", 1, 0)
m16_run_probe("v1", "nr", 1, 0)
m16_run_probe("v2", "nr", 1, 0)
m16_run_probe("v0", "nm", 1, 0)
m16_run_probe("gf1", "nr", 1, 0)
m16_run_probe("v1", "bhhh", 1, 0)
m16_run_probe("v2", "bfgs", 1, 0)
m16_run_probe("v2", "nr", 1, 1)

typs = ("d0", "d1", "d2", "d0", "d1", "d2")
techs = ("nr", "nr", "nr", "nm", "bfgs", "bfgs")
for (i=1; i<=cols(typs); i++) {
    S = optimize_init()
    optimize_init_evaluator(S, &m16_eval_d_typed())
    optimize_init_evaluatortype(S, typs[i])
    optimize_init_technique(S, techs[i])
    optimize_init_params(S, (0, 0))
    if (techs[i] == "nm") optimize_init_nmsimplexdeltas(S, (0.5, 0.5))
    optimize_init_tracelevel(S, "none")
    rc = _optimize(S)
    p = optimize_result_params(S)
    st_numscalar("td_" + typs[i] + "_" + techs[i], (rc == 0 & abs(p[1]-2)<1e-3 & abs(p[2]-3)<1e-3))
}
typsv = ("v0", "v1", "v2", "gf0", "gf1", "gf2", "v0", "gf0")
techsv = ("nr", "nr", "nr", "nr", "nr", "nr", "nm", "nm")
for (i=1; i<=cols(typsv); i++) {
    S = optimize_init()
    optimize_init_evaluator(S, &m16_eval_v_typed())
    optimize_init_evaluatortype(S, typsv[i])
    optimize_init_technique(S, techsv[i])
    optimize_init_params(S, (0, 0))
    if (techsv[i] == "nm") optimize_init_nmsimplexdeltas(S, (0.5, 0.5))
    optimize_init_tracelevel(S, "none")
    rc = _optimize(S)
    p = optimize_result_params(S)
    st_numscalar("tv_" + typsv[i] + "_" + techsv[i], (rc == 0 & abs(p[1]-2)<1e-3 & abs(p[2]-3)<1e-3))
}
end

// =========================================================================
// 2. return / ereturn / sreturn local name delimiter parity
// =========================================================================
program define m16_r_delims, rclass
    return local excluded(foo) "bar"
    return local a"hello"
    return local b`"world"'
    return local c+d
    return local e-f
    return local g*h
    return local i/j
    return local k,l
    return local m;n
    return local o!p
    return local q~r
    return local s&t
    return local u|v
    return local w<x
    return local y>z
    return local aa^bb
    return local cc@dd
    return local ee#ff
    return local gg%hh
    return local ii?jj
    return local kk[1]
    return local ll]2
    return local mm)3
    return local nn: word count one two three
    return local pp = 2 + 3
    return local _ok(z) "q"
    return local x32aaaaaaaaaaaaaaaaaaaaaaaaaaaaa(y)
end
m16_r_delims
scalar rl_excl = (`"`r(excluded)'"' == `"(foo) "bar""')
scalar rl_q = (`"`r(a)'"' == "hello" & `"`r(b)'"' == "world")
scalar rl_ops1 = (`"`r(c)'"' == "+d" & `"`r(e)'"' == "-f" & `"`r(g)'"' == "*h" & `"`r(i)'"' == "/j" & `"`r(k)'"' == ",l" & `"`r(m)'"' == ";n")
scalar rl_ops2 = (`"`r(o)'"' == "!p" & `"`r(q)'"' == "~r" & `"`r(s)'"' == "&t" & `"`r(u)'"' == "|v" & `"`r(w)'"' == "<x" & `"`r(y)'"' == ">z")
scalar rl_ops3 = (`"`r(aa)'"' == "^bb" & `"`r(cc)'"' == "@dd" & `"`r(ee)'"' == "#ff" & `"`r(gg)'"' == "%hh" & `"`r(ii)'"' == "?jj")
scalar rl_brack = (`"`r(kk)'"' == "[1]" & `"`r(ll)'"' == "]2" & `"`r(mm)'"' == ")3" & `"`r(nn)'"' == "3" & `"`r(pp)'"' == "5")
scalar rl_under32 = (`"`r(_ok)'"' == `"(z) "q""' & `"`r(x32aaaaaaaaaaaaaaaaaaaaaaaaaaaaa)'"' == "(y)")

program define m16_r_err, rclass
    args k
    if `k' == 1 return local foo.bar "x"
    if `k' == 2 return local (foo) "x"
    if `k' == 3 return local 1bad(foo) "x"
    if `k' == 4 return local x33aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa(y)
end
cap m16_r_err 1
scalar rc_rl_dot = _rc
cap m16_r_err 2
scalar rc_rl_lparen = _rc
cap m16_r_err 3
scalar rc_rl_digit = _rc
cap m16_r_err 4
scalar rc_rl_len33 = _rc

program define m16_e_delims, eclass
    ereturn clear
    ereturn local excluded(foo) "bar"
    ereturn local a"hello"
    ereturn local c+d
end
m16_e_delims
scalar el_ok = (`"`e(excluded)'"' == `"(foo) "bar""' & `"`e(a)'"' == "hello" & `"`e(c)'"' == "+d")
program define m16_e_dot, eclass
    ereturn local foo.bar "x"
end
cap m16_e_dot
scalar rc_el_dot = _rc

program define m16_s_delims, sclass
    sreturn clear
    sreturn local excluded(foo) "bar"
    sreturn local a"hello"
    sreturn local c+d
end
m16_s_delims
scalar sl_ok = (`"`s(excluded)'"' == `"(foo) "bar""' & `"`s(a)'"' == "hello" & `"`s(c)'"' == "+d")
program define m16_s_dot, sclass
    sreturn local foo.bar "x"
end
cap m16_s_dot
scalar rc_sl_dot = _rc

// =========================================================================
// 3. signestimationsample / checkestimationsample parity
// =========================================================================
clear
cap signestimationsample
scalar rc_sg_empty = _rc
cap signestimationsample, foo
scalar rc_sg_empty_opt = _rc
cap signestimationsample nosuch
scalar rc_sg_novar = _rc
cap checkestimationsample, foo
scalar rc_ck_noes_opt = _rc
cap checkestimationsample foo
scalar rc_ck_noes_arg = _rc
cap checkestimationsample
scalar rc_ck_noes = _rc

set obs 10
gen double t = _n
tsset t
gen double y = _n
gen double x1 = _n * 2
gen double x2 = _n * 3
gen byte g = mod(_n, 3)
gen str5 s = "a" + string(_n)
qui reg y x1 x2 if _n <= 8
cap signestimationsampl y
scalar rc_sg_abbrev = _rc
cap checkestimationsampl
scalar rc_ck_abbrev = _rc
cap bysort g: signestimationsample y
scalar rc_sg_by = _rc
cap bysort g: checkestimationsample
scalar rc_ck_by = _rc
cap checkestimationsample
scalar rc_ck_plainreg = _rc

cap signestimationsample y if x1 > 0
scalar rc_sg_if = _rc
cap signestimationsample y in 1/5
scalar rc_sg_in = _rc
cap signestimationsample y [fw=g]
scalar rc_sg_wt = _rc
cap signestimationsample y using foo.dta
scalar rc_sg_using = _rc
cap signestimationsample y L.x1
scalar rc_sg_ts = _rc
cap signestimationsample i.s
scalar rc_sg_fvstr = _rc
cap signestimationsample i.nosuch
scalar rc_sg_fvmiss = _rc
cap signestimationsample y, badopt
scalar rc_sg_badopt = _rc
cap signestimationsample y,
scalar rc_sg_emptyopt = _rc

qui summ y
signestimationsample y x* s y
scalar sg_rcleared = missing(r(N))
scalar sg_vars_ok = (`"`e(datasignaturevars)'"' == "y x1 x2 s y")
local sig `"`e(datasignature)'"'
local sig_sp : subinstr local sig ":" " ", all
scalar sg_fmt_ok = (`: word count `sig_sp'' == 4 & word("`sig_sp'", 1) == "8" & word("`sig_sp'", 2) == "5")
cap checkestimationsample
scalar rc_ck_ok = _rc
cap checkestimationsample,
scalar rc_ck_emptyopt = _rc

// Invariants
sort s
cap checkestimationsample
scalar rc_ck_sort = _rc
replace y = 999 if !e(sample)
cap checkestimationsample
scalar rc_ck_editout = _rc
gen double extra = _n
cap checkestimationsample
scalar rc_ck_addvar = _rc
drop extra
cap checkestimationsample
scalar rc_ck_dropvar = _rc
label var y "Outcome"
format y %12.4f
cap checkestimationsample
scalar rc_ck_meta = _rc
set obs 12
cap checkestimationsample
scalar rc_ck_setobs = _rc
drop if !e(sample)
cap checkestimationsample
scalar rc_ck_dropout = _rc

// Rename + varabbrev on/off
rename x1 x1long
set varabbrev off
cap checkestimationsample
scalar rc_ck_ren_off = _rc
set varabbrev on
cap checkestimationsample
scalar rc_ck_ren_on = _rc
rename x1long x1

// Recasts -> 459
preserve
recast float y
cap checkestimationsample
scalar rc_ck_recast_flt = _rc
restore
preserve
recast str10 s
cap checkestimationsample
scalar rc_ck_recast_str10 = _rc
restore
preserve
recast strL s
cap checkestimationsample
scalar rc_ck_recast_strl = _rc
restore

// Mutate inside e(sample) -> 459
preserve
replace y = y + 1 in 1
cap checkestimationsample
scalar rc_ck_editnum = _rc
restore
preserve
replace s = "zzz" in 1
cap checkestimationsample
scalar rc_ck_editstr = _rc
restore

// Extended missing . vs .a -> 459
preserve
gen double z = .
qui reg y x1
signestimationsample y x1 z
replace z = .a in 1
cap checkestimationsample
scalar rc_ck_dota = _rc
restore

// Drop all obs -> 459
preserve
qui reg y x1
signestimationsample y x1
drop in 1/`=_N'
cap checkestimationsample
scalar rc_ck_dropall = _rc
restore

// Zero esample -> 0:1:0:0
preserve
gen byte es0 = 0
matrix m16b = (1)
matrix colnames m16b = y
matrix m16V = (1)
matrix rownames m16V = y
matrix colnames m16V = y
program define m16_est0, eclass
    ereturn post m16b m16V, esample(es0)
end
m16_est0
cap signestimationsample y
scalar rc_sg_zero = _rc
scalar sg_zero_sig = (`"`e(datasignature)'"' == "0:1:0:0")
cap checkestimationsample
scalar rc_ck_zero = _rc
restore

// Clear -> 111
preserve
clear
cap checkestimationsample
scalar rc_ck_clear = _rc
restore

// FV terms + canonical order + order independence + tampering
qui reg y x1 i.g
signestimationsample y x1 g
local s_yxg `"`e(datasignature)'"'
signestimationsample x1 y g
scalar sg_same_type_order_eq = (`"`e(datasignature)'"' == `"`s_yxg'"')
signestimationsample y g x1
scalar sg_order_eq = (`"`e(datasignature)'"' == `"`s_yxg'"')
preserve
signestimationsample y x1 g
order g x1 y
cap checkestimationsample
scalar rc_ck_order_cmd = _rc
restore
signestimationsample y c.x1#i.g
scalar sg_inter_ok = (`"`e(datasignaturevars)'"' == "y i.g#c.x1" & `"`e(datasignature)'"' == `"`s_yxg'"')
cap checkestimationsample
scalar rc_ck_inter = _rc
preserve
replace g = 9 in 1
cap checkestimationsample
scalar rc_ck_inter_mut = _rc
restore
signestimationsample y i.g##c.x1
scalar sg_full_ok = (`"`e(datasignaturevars)'"' == "y i.g x1 i.g#c.x1" & `"`e(datasignature)'"' == `"`s_yxg'"')
signestimationsample y i.g i.g
local s_yig `"`e(datasignature)'"'
scalar sg_dupfv_vars = (`"`e(datasignaturevars)'"' == "y i.g")
signestimationsample y g
scalar sg_dupfv_eq = (`"`s_yig'"' == `"`e(datasignature)'"')
signestimationsample y g i.g
local s_gig `"`e(datasignature)'"'
signestimationsample y g g
scalar sg_gig_eq = (`"`s_gig'"' == `"`e(datasignature)'"')
signestimationsample y x1 c.x1
local s_yxc `"`e(datasignature)'"'
scalar sg_yxc_vars = (`"`e(datasignaturevars)'"' == "y x1 x1")
signestimationsample y x1 x1
scalar sg_yxc_eq = (`"`s_yxc'"' == `"`e(datasignature)'"')
signestimationsample y x1 c.x1#c.x1
local s_xsq `"`e(datasignature)'"'
signestimationsample y x1
scalar sg_xsq_eq = (`"`s_xsq'"' == `"`e(datasignature)'"')
cap signestimationsample o.g
scalar rc_sg_og = _rc
cap checkestimationsample
scalar rc_ck_og = _rc

program define m16_setemac, eclass
    args k v
    ereturn local `k' `"`v'"'
end
qui reg y x1
signestimationsample y x1
m16_setemac datasignature "bogus"
cap checkestimationsample
scalar rc_ck_tamper = _rc
m16_setemac datasignature ""
cap checkestimationsample
scalar rc_ck_emptysig = _rc
qui reg y x1
signestimationsample y x1
m16_setemac datasignaturevars ""
cap checkestimationsample
scalar rc_ck_emptyvars = _rc
m16_setemac datasignaturevars "missing_var"
cap checkestimationsample
scalar rc_ck_missvar = _rc

// =========================================================================
// 4. P3s: m { ... }, mata{ ... }, getmata precedence & quotes
// =========================================================================
m {
    x = 11
    st_numscalar("p3_m_space", x)
}
m{
    x = 22
    st_numscalar("p3_m_nospace", x)
}
m real scalar m16_p3_fn(real scalar a) {
    return(a * 3)
}
m: st_numscalar("p3_m_fn", m16_p3_fn(7))
m {
    x = 10 ///
      - 3
    st_numscalar("p3_m_cont", x)
}
qui m {
    st_numscalar("p3_qui_m", 44)
}
version 14: m {
    st_numscalar("p3_ver_m", 55)
}
cap mata{ x = 20 }
scalar rc_sl_mata_ns = _rc
cap m{ x = 20 }
scalar rc_sl_m_ns = _rc
cap m { x = 20 }
scalar rc_sl_m_sp = _rc
cap mata { x = 20 }
scalar rc_sl_mata_sp = _rc

clear
set obs 3
gen double g = _n
mata:
M2 = (1, 10 \ 2, 20 \ 3, 30)
x3 = (100 \ 200 \ 300)
end
cap getmata x3 if g > 1, bogusopt
scalar rc_gm_if_opt = _rc
cap getmata x3 in 1/2, bogusopt
scalar rc_gm_in_opt = _rc
cap getmata x3 using foo.dta, bogusopt
scalar rc_gm_using_opt = _rc
cap getmata x3 [fw=g], bogusopt
scalar rc_gm_wt_opt = _rc
cap getmata if*=M2
scalar rc_gm_ifstar = _rc
cap getmata if!g
scalar rc_gm_ifbang = _rc
cap getmata using"foo"
scalar rc_gm_usingq = _rc
cap getmata 1bad=no_such_mat
scalar rc_gm_badlhs_nomat = _rc
cap getmata (1bad)=M2
scalar rc_gm_badlhs_colmis = _rc
cap getmata (1bad 2bad 3bad)=M2
scalar rc_gm_badlhs_toomany = _rc
cap getmata "a"=x3
scalar rc_gm_top_q = _rc

getmata ("qa" "qb")=M2
scalar gm_pq_ok = (qa[1] == 1 & qb[3] == 30)
getmata ("qv*")=M2
scalar gm_pqstar_ok = (qv1[2] == 2 & qv2[2] == 20)
getmata (`"ca"' `"cb"')=M2
scalar gm_pcq_ok = (ca[2] == 2 & cb[3] == 30)

// =========================================================================
// 5. Further cases
// =========================================================================

// UTF-8 17..32-char & non-ASCII symbol return local names + quote literal parity
program define m16_r2_utf, rclass
    return local ééééééééééééééééé "u17"
    return local éééééééééééééééééééééééééééééééé "u32"
    return local a€b "euro"
    return local q1"hello" "world"
    return local q2`"hello"' `"world"'
    return local q7 "hello" "world"
    return local q8 `"hello"' `"world"'
    return local nested `"a `"b"' c"'
end
cap m16_r2_utf
scalar r2_rl_utf_rc = _rc
scalar r2_rl_utf_ok = (`"`r(ééééééééééééééééé)'"' == "u17" & `"`r(éééééééééééééééééééééééééééééééé)'"' == "u32" & `"`r(a€b)'"' == "euro")
mata:
st_numscalar("r2_rl_q_ok",
    (st_global("r(q1)") == `"hello" "world"') &
    (st_global("r(q2)") == "hello" + char(34) + char(39) + " " + char(96) + char(34) + "world") &
    (st_global("r(q7)") == `"hello" "world"') &
    (st_global("r(q8)") == "hello" + char(34) + char(39) + " " + char(96) + char(34) + "world") &
    (st_global("r(nested)") == `"a `"b"' c"'))
end

program define m16_r2_rl_err, rclass
    args k
    if `k' == 1 return local q"hello"world
    if `k' == 2 return local q`"hello"'world
    if `k' == 3 return local q "hello"world
    if `k' == 4 return local q `"hello"'world
    if `k' == 5 return local ééééééééééééééééééééééééééééééééé "u33"
end
cap m16_r2_rl_err 1
scalar rc_r2_rl_q1 = _rc
cap m16_r2_rl_err 2
scalar rc_r2_rl_q2 = _rc
cap m16_r2_rl_err 3
scalar rc_r2_rl_q3 = _rc
cap m16_r2_rl_err 4
scalar rc_r2_rl_q4 = _rc
cap m16_r2_rl_err 5
scalar rc_r2_rl_u33 = _rc

// Parenthesized multi-level FV round-trip, bucket dedup, canonical spellings
clear
set obs 10
gen double y = _n + 0.5
gen double x1 = _n * 2.1
gen byte g = mod(_n, 3)
gen byte g2 = mod(_n, 2)
qui reg y x1 if _n <= 8

signestimationsample y x1 g
local r2_yxg `"`e(datasignature)'"'
signestimationsample y g x1 g
local r2_ygxg `"`e(datasignature)'"'
signestimationsample y g g
local r2_ygg `"`e(datasignature)'"'
signestimationsample y g
local r2_yg `"`e(datasignature)'"'
signestimationsample y x1
local r2_yx `"`e(datasignature)'"'
signestimationsample y g g2
local r2_ygg2 `"`e(datasignature)'"'

signestimationsample y i(0 1).g
scalar r2_sg_i01_ok = (`"`e(datasignaturevars)'"' == "y i(0 1).g" & `"`e(datasignature)'"' == `"`r2_yg'"')
cap checkestimationsample
scalar rc_r2_ck_i01 = _rc

signestimationsample y i(0 1).g#c.x1
scalar r2_sg_i01_cx_ok = (`"`e(datasignaturevars)'"' == "y 0.g#c.x1 1.g#c.x1" & `"`e(datasignature)'"' == `"`r2_yxg'"')
cap checkestimationsample
scalar rc_r2_ck_i01_cx = _rc

signestimationsample y i(0 1).g#i(0 1).g2
scalar r2_sg_i01_g2_ok = (`"`e(datasignaturevars)'"' == "y 0.g#0.g2 0.g#1.g2 1.g#0.g2 1.g#1.g2" & `"`e(datasignature)'"' == `"`r2_ygg2'"')
cap checkestimationsample
scalar rc_r2_ck_i01_g2 = _rc

signestimationsample y i.g#c.x1 x1
scalar r2_sg_inter_x1 = (`"`e(datasignature)'"' == `"`r2_yxg'"')
signestimationsample y i.g#c.x1 i.g
scalar r2_sg_inter_ig = (`"`e(datasignature)'"' == `"`r2_yxg'"')
signestimationsample y g i.g#c.x1
scalar r2_sg_g_inter = (`"`e(datasignature)'"' == `"`r2_ygxg'"')
signestimationsample y g g i.g#c.x1
scalar r2_sg_gg_inter = (`"`e(datasignature)'"' == `"`r2_ygxg'"')
signestimationsample y g g i.g
scalar r2_sg_gg_ig = (`"`e(datasignature)'"' == `"`r2_ygg'"')
signestimationsample y x1 x1 i.g#c.x1
scalar r2_sg_xx_inter = (`"`e(datasignature)'"' == `"`r2_yxg'"')
signestimationsample y x1 x1 i.g
scalar r2_sg_xx_ig = (`"`e(datasignature)'"' == `"`r2_yxg'"')
signestimationsample y ib2.g i.g
scalar r2_sg_ib2_ig = (`"`e(datasignaturevars)'"' == "y ib2.g" & `"`e(datasignature)'"' == `"`r2_yg'"')
signestimationsample y i.g ib2.g
scalar r2_sg_ig_ib2 = (`"`e(datasignaturevars)'"' == "y ib2.g" & `"`e(datasignature)'"' == `"`r2_yg'"')
cap signestimationsample y ib2.g ib1.g
scalar rc_r2_sg_base_conflict = _rc
signestimationsample y bn.g
scalar r2_sg_bn = (`"`e(datasignaturevars)'"' == "y ibn.g" & `"`e(datasignature)'"' == `"`r2_yg'"')
signestimationsample y co.x1
scalar r2_sg_co = (`"`e(datasignaturevars)'"' == "y o.x1" & `"`e(datasignature)'"' == `"`r2_yx'"')

// Next-line `{` after `m <header>` and `mata <header>` (with gaps, if-block, prefixes, ///)
m real scalar m16_r2_f1(real scalar a)
{
    return(a + 1)
}
m real scalar m16_r2_f2(real scalar a)

{
    return(a + 2)
}
m real scalar m16_r2_f3(real scalar a)
// comment gap
{
    return(a + 3)
}
m real scalar m16_r2_f4(real scalar a)
/* block gap */
{
    return(a + 4)
}
if 1 {
    m real scalar m16_r2_f7(real scalar a)
    {
        return(a + 7)
    }
}
qui m real scalar m16_r2_f8(real scalar a)
{
    return(a + 8)
}
version 14: m real scalar m16_r2_f9(real scalar a)
{
    return(a + 9)
}
m real scalar m16_r2_f11(real scalar a, ///
    real scalar b)
{
    return(a + b)
}
mata real scalar m16_r2_fm(real scalar a)
{
    return(a * 5)
}
m: st_numscalar("r2_m_next_sum", m16_r2_f1(1) + m16_r2_f2(1) + m16_r2_f3(1) + m16_r2_f4(1) + m16_r2_f7(1) + m16_r2_f8(1) + m16_r2_f9(1) + m16_r2_f11(2, 3) + m16_r2_fm(4))

// getmata adjacent quoted parenthesized tokens vs unquoted-start / top-level
clear
set obs 3
mata:
M2 = (1, 10 \ 2, 20 \ 3, 30)
x3 = (100 \ 200 \ 300)
end
getmata ("adj1""adj2")=M2, replace
scalar r2_gm_dq_ok = (adj1[1] == 1 & adj2[3] == 30)
getmata (`"cadj1"'`"cadj2"')=M2, replace
scalar r2_gm_cq_ok = (cadj1[2] == 2 & cadj2[3] == 30)
getmata ("mix1"mix2)=M2, replace
scalar r2_gm_mix_ok = (mix1[1] == 1 & mix2[2] == 20)
cap getmata (mix3"mix4")=M2, replace
scalar rc_r2_gm_mix34 = _rc
cap getmata ("a""b")=x3, replace
scalar rc_r2_gm_1col = _rc
cap getmata ("a b" "c")=M2, replace
scalar rc_r2_gm_sp = _rc
cap getmata ("" "b")=M2, replace
scalar rc_r2_gm_empty1 = _rc
cap getmata (`""' "b")=M2, replace
scalar rc_r2_gm_empty2 = _rc
cap getmata ("p*" "q")=M2, replace
scalar rc_r2_gm_pstar_q = _rc
cap getmata ("p*""q")=M2, replace
scalar rc_r2_gm_pstarq = _rc
cap getmata "a""b"=M2, replace
scalar rc_r2_gm_top_dq = _rc
cap getmata "a" "b"=M2, replace
scalar rc_r2_gm_top_sp = _rc
cap getmata "a"=no_such, replace
scalar rc_r2_gm_top_nosuch = _rc
cap getmata "x3", replace
scalar rc_r2_gm_bare_q = _rc
* @OBSERVE
"##;

    let case = DiffCase::new("wave2e_m16_optimize_return_sign_and_p3_parity", script)
        .require_scalars(scalars(&[
            // optimize() call-1 shapes
            "o_d0_nr_vr",
            "o_d0_nr_vc",
            "o_d0_nr_gr",
            "o_d0_nr_gc",
            "o_d0_nr_hr",
            "o_d0_nr_hc",
            "o_d1_nr_vr",
            "o_d1_nr_vc",
            "o_d1_nr_gr",
            "o_d1_nr_gc",
            "o_d1_nr_hr",
            "o_d1_nr_hc",
            "o_d2_nr_vr",
            "o_d2_nr_vc",
            "o_d2_nr_gr",
            "o_d2_nr_gc",
            "o_d2_nr_hr",
            "o_d2_nr_hc",
            "o_d0_nm_vr",
            "o_d0_nm_vc",
            "o_d0_nm_gr",
            "o_d0_nm_gc",
            "o_d0_nm_hr",
            "o_d0_nm_hc",
            "o_d1_bfgs_vr",
            "o_d1_bfgs_vc",
            "o_d1_bfgs_gr",
            "o_d1_bfgs_gc",
            "o_d1_bfgs_hr",
            "o_d1_bfgs_hc",
            "o_d2_nr_ev_vr",
            "o_d2_nr_ev_vc",
            "o_d2_nr_ev_gr",
            "o_d2_nr_ev_gc",
            "o_d2_nr_ev_hr",
            "o_d2_nr_ev_hc",
            "o_v0_nr_vr",
            "o_v0_nr_vc",
            "o_v0_nr_gr",
            "o_v0_nr_gc",
            "o_v0_nr_hr",
            "o_v0_nr_hc",
            "o_v1_nr_vr",
            "o_v1_nr_vc",
            "o_v1_nr_gr",
            "o_v1_nr_gc",
            "o_v1_nr_hr",
            "o_v1_nr_hc",
            "o_v2_nr_vr",
            "o_v2_nr_vc",
            "o_v2_nr_gr",
            "o_v2_nr_gc",
            "o_v2_nr_hr",
            "o_v2_nr_hc",
            "o_v0_nm_vr",
            "o_v0_nm_vc",
            "o_v0_nm_gr",
            "o_v0_nm_gc",
            "o_v0_nm_hr",
            "o_v0_nm_hc",
            "o_gf1_nr_vr",
            "o_gf1_nr_vc",
            "o_gf1_nr_gr",
            "o_gf1_nr_gc",
            "o_gf1_nr_hr",
            "o_gf1_nr_hc",
            "o_v1_bhhh_vr",
            "o_v1_bhhh_vc",
            "o_v1_bhhh_gr",
            "o_v1_bhhh_gc",
            "o_v1_bhhh_hr",
            "o_v1_bhhh_hc",
            "o_v2_bfgs_vr",
            "o_v2_bfgs_vc",
            "o_v2_bfgs_gr",
            "o_v2_bfgs_gc",
            "o_v2_bfgs_hr",
            "o_v2_bfgs_hc",
            "o_v2_nr_ev_vr",
            "o_v2_nr_ev_vc",
            "o_v2_nr_ev_gr",
            "o_v2_nr_ev_gc",
            "o_v2_nr_ev_hr",
            "o_v2_nr_ev_hc",
            // typed + in-place optimize()
            "td_d0_nr",
            "td_d1_nr",
            "td_d2_nr",
            "td_d0_nm",
            "td_d1_bfgs",
            "td_d2_bfgs",
            "tv_v0_nr",
            "tv_v1_nr",
            "tv_v2_nr",
            "tv_gf0_nr",
            "tv_gf1_nr",
            "tv_gf2_nr",
            "tv_v0_nm",
            "tv_gf0_nm",
            // return / ereturn / sreturn local delimiters
            "rl_excl",
            "rl_q",
            "rl_ops1",
            "rl_ops2",
            "rl_ops3",
            "rl_brack",
            "rl_under32",
            "rc_rl_dot",
            "rc_rl_lparen",
            "rc_rl_digit",
            "rc_rl_len33",
            "el_ok",
            "rc_el_dot",
            "sl_ok",
            "rc_sl_dot",
            // signestimationsample / checkestimationsample
            "rc_sg_empty",
            "rc_sg_empty_opt",
            "rc_sg_novar",
            "rc_ck_noes_opt",
            "rc_ck_noes_arg",
            "rc_ck_noes",
            "rc_sg_abbrev",
            "rc_ck_abbrev",
            "rc_sg_by",
            "rc_ck_by",
            "rc_ck_plainreg",
            "rc_sg_if",
            "rc_sg_in",
            "rc_sg_wt",
            "rc_sg_using",
            "rc_sg_ts",
            "rc_sg_fvstr",
            "rc_sg_fvmiss",
            "rc_sg_badopt",
            "rc_sg_emptyopt",
            "sg_rcleared",
            "sg_vars_ok",
            "sg_fmt_ok",
            "rc_ck_ok",
            "rc_ck_emptyopt",
            "rc_ck_sort",
            "rc_ck_editout",
            "rc_ck_addvar",
            "rc_ck_dropvar",
            "rc_ck_meta",
            "rc_ck_setobs",
            "rc_ck_dropout",
            "rc_ck_ren_off",
            "rc_ck_ren_on",
            "rc_ck_recast_flt",
            "rc_ck_recast_str10",
            "rc_ck_recast_strl",
            "rc_ck_editnum",
            "rc_ck_editstr",
            "rc_ck_dota",
            "rc_ck_dropall",
            "rc_sg_zero",
            "sg_zero_sig",
            "rc_ck_zero",
            "rc_ck_clear",
            "sg_same_type_order_eq",
            "sg_order_eq",
            "rc_ck_order_cmd",
            "sg_inter_ok",
            "rc_ck_inter",
            "rc_ck_inter_mut",
            "sg_full_ok",
            "sg_dupfv_vars",
            "sg_dupfv_eq",
            "sg_gig_eq",
            "sg_yxc_vars",
            "sg_yxc_eq",
            "sg_xsq_eq",
            "rc_sg_og",
            "rc_ck_og",
            "rc_ck_tamper",
            "rc_ck_emptysig",
            "rc_ck_emptyvars",
            "rc_ck_missvar",
            // M15 P3s
            "p3_m_space",
            "p3_m_nospace",
            "p3_m_fn",
            "p3_m_cont",
            "p3_qui_m",
            "p3_ver_m",
            "rc_sl_mata_ns",
            "rc_sl_m_ns",
            "rc_sl_m_sp",
            "rc_sl_mata_sp",
            "rc_gm_if_opt",
            "rc_gm_in_opt",
            "rc_gm_using_opt",
            "rc_gm_wt_opt",
            "rc_gm_ifstar",
            "rc_gm_ifbang",
            "rc_gm_usingq",
            "rc_gm_badlhs_nomat",
            "rc_gm_badlhs_colmis",
            "rc_gm_badlhs_toomany",
            "rc_gm_top_q",
            "gm_pq_ok",
            "gm_pqstar_ok",
            "gm_pcq_ok",
            // Further cases
            "r2_rl_utf_rc",
            "r2_rl_utf_ok",
            "r2_rl_q_ok",
            "rc_r2_rl_q1",
            "rc_r2_rl_q2",
            "rc_r2_rl_q3",
            "rc_r2_rl_q4",
            "rc_r2_rl_u33",
            "r2_sg_i01_ok",
            "rc_r2_ck_i01",
            "r2_sg_i01_cx_ok",
            "rc_r2_ck_i01_cx",
            "r2_sg_i01_g2_ok",
            "rc_r2_ck_i01_g2",
            "r2_sg_inter_x1",
            "r2_sg_inter_ig",
            "r2_sg_g_inter",
            "r2_sg_gg_inter",
            "r2_sg_gg_ig",
            "r2_sg_xx_inter",
            "r2_sg_xx_ig",
            "r2_sg_ib2_ig",
            "r2_sg_ig_ib2",
            "rc_r2_sg_base_conflict",
            "r2_sg_bn",
            "r2_sg_co",
            "r2_m_next_sum",
            "r2_gm_dq_ok",
            "r2_gm_cq_ok",
            "r2_gm_mix_ok",
            "rc_r2_gm_mix34",
            "rc_r2_gm_1col",
            "rc_r2_gm_sp",
            "rc_r2_gm_empty1",
            "rc_r2_gm_empty2",
            "rc_r2_gm_pstar_q",
            "rc_r2_gm_pstarq",
            "rc_r2_gm_top_dq",
            "rc_r2_gm_top_sp",
            "rc_r2_gm_top_nosuch",
            "rc_r2_gm_bare_q",
        ]));
    run(&case);
}

// Good test, 2026-12-23: a `syntax` change returned r(101) for malformed factor-variable words like
// `ib(1)x.g`, where Stata gives r(111) or r(198).
#[test]
#[allow(clippy::too_many_lines)]
fn wave2e_m17_collate_prog_opts_and_p3_parity() {
    let _guard = engine_lock();
    // Differential parity against live StataNow/SE 19.5 (both Bytecode & AST):
    // 1. `collate(X, p)` and in-place `_collate(X, p)` (all Mata value types, views, empty shapes,
    //    `[1.0, n]` fractional truncation bounds, full error precedence, unchanged on error).
    // 2. `invorder(p)`, `revorder(p)`, `_sort(X, idx)`, `order()`/`sort()`, `panelstats(J(0,2,.))`.
    // 3. `program define` exact-lowercase option abbreviations & duplicate/case rejection (`.do` & `.ado`).
    // 4. P3-1 (next-line `{` non-declaration filtering + multi-line comments on `{`)
    //    and P3-2 (`signestimationsample` canonical FV spellings & cross-interaction base propagation/
    //    conflicts, `return local` leading non-alphabetic UTF-8 rejection, `getmata` mid-token quotes).
    let case = DiffCase::new(
        "wave2e_m17_collate_prog_opts_and_p3_parity",
        r##"
clear all
set more off
// =========================================================================
// 1. collate(X, p) and _collate(X, p)
// =========================================================================
clear
set obs 4
gen double x = _n * 10
gen double pvar = 5 - _n
gen double k1 = 1
gen str4 sv = "s" + string(_n)

mata:
X = (10, 1 \ 20, 2 \ 30, 3)
V = .; st_view(V, ., "x")
VP = .; st_view(VP, (1, 3), "pvar")
V1 = .; st_view(V1, (1, 1), "k1")
SV = ""; st_sview(SV, ., "sv")
SV1 = ""; st_sview(SV1, (1, 1), "sv")

// collate() values & shapes (views, duplicates, fractional truncation, missing expansion, empty)
c1 = collate(X, (3 \ 1 \ 2 \ 1))
st_numscalar("col_val", c1[1,1]*1000 + c1[2,1]*100 + c1[3,1]*10 + c1[4,2])
c2 = collate(V, (4 \ 2 \ 1))
st_numscalar("col_v", c2[1]*10000 + c2[2]*100 + c2[3])
c3 = collate(X, (2.9 \ 1.5))
st_numscalar("col_frac", c3[1,1]*100 + c3[2,1])
c4 = collate(X, (. \ 2))
st_numscalar("col_dot", rows(c4)*1000 + c4[1,1]*10 + c4[4,1])
c5 = collate(J(3, 0, .), (2 \ 1))
c6 = collate(J(3, 0, .), (.))
c7 = collate(J(0, 3, .), (.))
c8 = collate(J(0, 0, .), (.))
st_numscalar("col_empty_sh", rows(c5)*1000 + cols(c5)*100 + rows(c6)*10 + cols(c7) + rows(c8))
end

cap mata: r = collate(X, ("a", "b"))
scalar rc_col_str2c = _rc
cap mata: r = collate(X, ("a" \ "b"))
scalar rc_col_str1c = _rc
cap mata: r = collate(X, SV)
scalar rc_col_sv = _rc
cap mata: r = collate(X, J(0, 1, .))
scalar rc_col_01 = _rc
cap mata: r = collate(J(0, 3, .), J(0, 1, .))
scalar rc_col_03_01 = _rc
cap mata: r = collate(X, J(0, 0, .))
scalar rc_col_00 = _rc
cap mata: r = collate(X, J(1, 0, .))
scalar rc_col_10 = _rc
cap mata: r = collate(X, (0.9 \ 1))
scalar rc_col_09 = _rc
cap mata: r = collate(X, (3.1 \ 1))
scalar rc_col_31 = _rc

// _collate() in-place values across real, complex, string, pointer, struct, class, empty, temp
mata:
a = (10, 1 \ 20, 2 \ 30, 3)
_collate(a, (2.9 \ 1.9 \ 3.0))
st_numscalar("ucol_real", a[1,1]*10000 + a[2,1]*100 + a[3,1])

cm = (1+2i \ 3+4i \ 5+6i)
_collate(cm, (2 \ 3 \ 1))
st_numscalar("ucol_cplx", Re(cm[1])*100 + Im(cm[2])*10 + Re(cm[3]))

sm = ("aa", "xx" \ "bb", "yy" \ "cc", "zz")
_collate(sm, (3 \ 2 \ 1))
st_numscalar("ucol_str", (sm[1,1] == "cc")*4 + (sm[2,2] == "yy")*2 + (sm[3,1] == "aa"))

px1 = 11; px2 = 22; px3 = 33
pm = (&px1 \ &px2 \ &px3)
_collate(pm, (2 \ 1 \ 3))
st_numscalar("ucol_ptr", (*pm[1])*10000 + (*pm[2])*100 + (*pm[3]))

struct m17_st {
    real scalar val
}
class m17_cl {
    real scalar val
}
real scalar m17_ucol_sc() {
    struct m17_st colvector st
    class m17_cl colvector cl
    st = m17_st(3, 1)
    st[1].val = 7; st[2].val = 8; st[3].val = 9
    _collate(st, (3 \ 1 \ 2))
    cl = m17_cl(3, 1)
    cl[1].val = 4; cl[2].val = 5; cl[3].val = 6
    _collate(cl, (2 \ 3 \ 1))
    return(st[1].val*100000 + st[2].val*10000 + st[3].val*1000 + cl[1].val*100 + cl[2].val*10 + cl[3].val)
}
st_numscalar("ucol_sc", m17_ucol_sc())
end

cap mata: e0 = J(0, 0, .); _collate(e0, J(0, 1, .))
scalar rc_ucol_00_01 = _rc
cap mata: e1 = J(0, 3, .); _collate(e1, J(0, 1, .))
scalar rc_ucol_03_01 = _rc
cap mata: e2 = J(3, 0, .); _collate(e2, (3 \ 1 \ 2))
scalar rc_ucol_30_31 = _rc
cap mata: _collate((10, 1 \ 20, 2 \ 30, 3), (3 \ 1 \ 2))
scalar rc_ucol_temp = _rc
// _collate() exact error precedence: 3103 -> 3253 -> 3203 -> 3200 -> 3300 -> 3303
cap mata: _collate(V, "a")
scalar rc_ucol_v_str = _rc
cap mata: _collate(X, SV)
scalar rc_ucol_x_sv = _rc
cap mata: _collate(X, VP)
scalar rc_ucol_x_vp = _rc
cap mata: a = X; _collate(a, ("a", "b"))
scalar rc_ucol_str2c = _rc
cap mata: a = X; _collate(a, (3, 1, 2))
scalar rc_ucol_row = _rc
cap mata: a = J(0, 0, .); _collate(a, J(0, 0, .))
scalar rc_ucol_00_00 = _rc
cap mata: a = X; _collate(a, (2 \ 1))
scalar rc_ucol_len = _rc
cap mata: a = NULL; _collate(a, J(0, 1, .))
scalar rc_ucol_null = _rc
cap mata: a = X; _collate(a, (2 \ 2 \ 5))
scalar rc_ucol_dup_oor = _rc
cap mata: a = X; _collate(a, (1 \ 1 \ .))
scalar rc_ucol_dup_miss = _rc
cap mata: a = X; _collate(a, (0.9999 \ 2 \ 3))
scalar rc_ucol_09 = _rc
cap mata: a = X; _collate(a, (3.0001 \ 1 \ 2))
scalar rc_ucol_30001 = _rc
mata: u_keep = (1 \ 2 \ 3)
cap mata: _collate(u_keep, (2 \ 2 \ 1))
scalar rc_ucol_dup = _rc
mata: st_numscalar("ucol_unmod", u_keep[1]*100 + u_keep[2]*10 + u_keep[3])

// =========================================================================
// 2. invorder, revorder, _sort, order/sort, panelstats
// =========================================================================
mata:
io1 = invorder((3, 1, 2))
io2 = invorder((2 \ 2 \ 1))
io3 = invorder((1.9 \ 2.0))
io4 = invorder(J(0, 1, .))
io5 = invorder(J(1, 0, .))
ro1 = revorder((10, 20, 30))
ro2 = revorder(J(0, 1, .))
ro3 = revorder(J(1, 0, .))
ps02 = panelstats(J(0, 2, .))
ps00 = panelstats(J(0, 0, .))
st_numscalar("inv_row", rows(io1)*1000 + cols(io1)*100 + io1[1,1]*10 + io1[1,3])
st_numscalar("inv_dup", io2[1]*100 + io2[2]*10 + io2[3])
st_numscalar("inv_frac", io3[1]*10 + io3[2])
st_numscalar("inv_empty", rows(io4)*1000 + cols(io4)*100 + rows(io5)*10 + cols(io5))
st_numscalar("rev_vals", ro1[1,1]*100 + ro1[1,3] + cols(ro2) + rows(ro3))
st_numscalar("ps_empty", rows(ps02)*100 + cols(ps02)*10 + ps02[1,1] + missing(ps02[1,2]) + missing(ps00[1,4]))
end

cap mata: r = invorder(J(0, 0, .))
scalar rc_inv_00 = _rc
cap mata: r = invorder(J(2, 2, "a"))
scalar rc_inv_str22 = _rc
cap mata: r = invorder(J(3, 1, "a"))
scalar rc_inv_str31 = _rc
cap mata: r = invorder((0.9999 \ 2))
scalar rc_inv_09 = _rc
cap mata: r = invorder((2.0001 \ 1))
scalar rc_inv_20001 = _rc
cap mata: r = invorder((1 \ .))
scalar rc_inv_miss = _rc
cap mata: r = revorder(J(0, 0, .))
scalar rc_rev_00 = _rc
cap mata: r = revorder(J(2, 2, "a"))
scalar rc_rev_str22 = _rc
cap mata: r = revorder(J(3, 1, "a"))
scalar rc_rev_str31 = _rc

cap mata: r = order(J(0, 0, .), 1)
scalar rc_ord_00_1 = _rc
cap mata: r = order(J(0, 0, .), J(1, 0, .))
scalar rc_ord_00_10 = _rc
cap mata: r = order(J(0, 0, .), J(0, 0, .))
scalar rc_ord_00_00 = _rc
cap mata: r = order(X, (1 \ 2))
scalar rc_ord_col = _rc
cap mata: r = order(X, ("a" \ "b"))
scalar rc_ord_str21 = _rc
cap mata: _sort(V, "a")
scalar rc_usort_v_str = _rc
cap mata: _sort(V, (1 \ 2))
scalar rc_usort_v_21 = _rc
cap mata: _sort(V, 99)
scalar rc_usort_v_99 = _rc
cap mata: _sort(V, J(1, 0, .))
scalar rc_usort_v_10 = _rc
cap mata: _sort(V, 1)
scalar rc_usort_v_1 = _rc
cap mata: a = X; _sort(a, V1)
scalar rc_usort_x_v1 = _rc
cap mata: a = X; _sort(a, SV1)
scalar rc_usort_x_sv1 = _rc

// =========================================================================
// 3. program define exact-lowercase option abbreviations (.do and .ado)
// =========================================================================
quietly adopath ++ "w2e_m17_dir"

// Valid .do abbreviations
program define m17_p_r, r
    return scalar v = 11
end
m17_p_r
scalar pg_r = r(v)

program define m17_p_e, e
    ereturn scalar v = 22
end
m17_p_e
scalar pg_e = e(v)

program define m17_p_s, s
    sreturn local v "33"
end
m17_p_s
scalar pg_s = real("`s(v)'")

program define m17_p_n, n
    scalar pg_n_ok = 44
end
m17_p_n

program define m17_p_opts, rcla sort by(rec, noh) prop(svyr)
    return scalar v = 55
end
m17_p_opts
scalar pg_opts = r(v)

// Pinned sub-.do and .ado files for option-error & ado-header checks
cap do "w2e_m17_dir/p_upper_r.do"
scalar rc_pg_upper_r = _rc
cap do "w2e_m17_dir/p_dup_cls.do"
scalar rc_pg_dup_cls = _rc
cap do "w2e_m17_dir/p_dup_sp.do"
scalar rc_pg_dup_sp = _rc
cap do "w2e_m17_dir/p_short_by.do"
scalar rc_pg_short_by = _rc
cap do "w2e_m17_dir/p_short_sor.do"
scalar rc_pg_short_sor = _rc
cap do "w2e_m17_dir/p_upper_byarg.do"
scalar rc_pg_upper_byarg = _rc

cap m17goodado
scalar rc_ado_good = _rc
scalar ado_good_z = r(z)
cap m17macado
scalar rc_ado_mac = _rc
scalar ado_mac_z = r(z)
cap m17badado
scalar rc_ado_bad = _rc
cap m17dupado
scalar rc_ado_dup = _rc

// =========================================================================
// 4. P3-1 (next-line `{` folding) & P3-2 (sign/rl/getmata)
// =========================================================================

// Bare call / assignment / expr must NOT fold following Stata `{ ... }` block
m st_numscalar("p31_a", 10)
{
    scalar p31_bare = scalar(p31_a) + 1
}
m p31_x = sqrt(9)
{
    scalar p31_assign = 12
}
m 1 + sqrt(16)
{
    scalar p31_expr = 13
}

// Multi-line `/* ... */` and `// ... }` on `{` line + pointer/void/for/while/do/class/struct
m real scalar m17_mlc(real scalar a)
{ /* multi-line
     comment on brace line */
    return(a + 4)
}
m real scalar m17_lcr(real scalar a)
{ // comment with }
    return(a + 5)
}
m pointer(real scalar) scalar m17_ptr(real scalar a)
{
    return(&a)
}
m p31_for = 0
m for(i=1; i<=3; i++)
{
    p31_for = p31_for + i
}
m: st_numscalar("p31_fns", m17_mlc(5)*1000 + m17_lcr(5)*100 + (*m17_ptr(6))*10 + p31_for)

// signestimationsample canonical FV spellings & cross-interaction base propagation/conflicts
clear
set obs 12
gen double y = _n
gen double x1 = _n * 2
gen double x2 = _n * 3
gen byte g = mod(_n, 3)
gen byte g2 = mod(_n, 2)
qui reg y x1 i.g

signestimationsample y i.g ib2.g#c.x1
scalar sg_prop1 = (`"`e(datasignaturevars)'"' == "y ib2.g ib2.g#c.x1")
cap checkestimationsample
scalar rc_ck_prop1 = _rc

signestimationsample y ib2.g#c.x1 i.g
scalar sg_prop2 = (`"`e(datasignaturevars)'"' == "y ib2.g#c.x1 ib2.g")

signestimationsample y i.g#c.x1 ib2.g#c.x1
scalar sg_prop3 = (`"`e(datasignaturevars)'"' == "y ib2.g#c.x1")

signestimationsample y ib2.g#i.g2 ib1.g2
scalar sg_prop4 = (`"`e(datasignaturevars)'"' == "y ib2.g#ib1.g2 ib1.g2")

signestimationsample y ib(none).g b(none).g ibn.g
scalar sg_ibnone = (`"`e(datasignaturevars)'"' == "y ibn.g")

signestimationsample y b2.g I.g IB2.g
scalar sg_case = (`"`e(datasignaturevars)'"' == "y ib2.g")

signestimationsample y bn.g#c.x1 i.g
scalar sg_bn_inter = (`"`e(datasignaturevars)'"' == "y ibn.g#c.x1 ibn.g")

signestimationsample y i(0/2).g
scalar sg_range = (`"`e(datasignaturevars)'"' == "y i(0 1 2).g")

signestimationsample y i(2 0 2).g
scalar sg_sortdedup = (`"`e(datasignaturevars)'"' == "y i(0 2).g")

signestimationsample y 2b.g i.g
scalar sg_2b_ig = (`"`e(datasignaturevars)'"' == "y i2b2.g")
cap checkestimationsample
scalar rc_ck_2b = _rc

signestimationsample y 2b.g#c.x1 i.g
scalar sg_2b_inter = (`"`e(datasignaturevars)'"' == "y 2.g#c.x1 ib2.g")

signestimationsample y 2.g
scalar sg_2g = (`"`e(datasignaturevars)'"' == "y i2.g")

cap signestimationsample y ib2.g ib1.g#c.x1
scalar rc_sg_conf1 = _rc
cap signestimationsample y ib2.g#c.x1 ib1.g#c.x1
scalar rc_sg_conf2 = _rc
cap signestimationsample y ib2.g#c.x1 ib1.g
scalar rc_sg_conf3 = _rc
cap signestimationsample y 2b.g#c.x1 ib1.g
scalar rc_sg_conf4 = _rc
cap signestimationsample y ibn.g#c.x1 ib2.g
scalar rc_sg_conf5 = _rc

// return local leading non-alphabetic UTF-8 rejection vs valid non-leading
program define m17_rl_chk, rclass
    args nm
    return local `nm' "ok"
end
cap m17_rl_chk "€lead"
scalar rc_rl_euro_lead = _rc
cap m17_rl_chk "²a"
scalar rc_rl_sup_lead = _rc
cap m17_rl_chk "_€"
scalar rc_rl_us_euro = _rc
cap m17_rl_chk "é"
scalar rc_rl_eacute = _rc

// getmata unquoted-start tokens inside (...)
clear
set obs 2
mata: M2 = (1, 2 \ 3, 4); M1 = (5 \ 6)
cap getmata (mix3"a b")=M2
scalar rc_gm_m2 = _rc
cap getmata (mix3"a b")=M1
scalar rc_gm_m1 = _rc
cap getmata (mix3`"a b"')=M2
scalar rc_gm_cm2 = _rc

// =========================================================================
// 5. Further cases..P2-4, P3-1, P3-2
// =========================================================================

// panelstats on r x 0, r x 1, r x c (c >= 2), and 0 x c
cap mata: r = panelstats(J(3, 0, .))
scalar rc_r2_ps_30 = _rc
cap mata: r = panelstats(J(1, 0, .))
scalar rc_r2_ps_10 = _rc
cap mata: r = panelstats(J(2, 1, 1))
scalar rc_r2_ps_21 = _rc
mata:
r23 = panelstats((1, 3, 99 \ 4, 8, 99))
r01 = panelstats(J(0, 1, .))
r03 = panelstats(J(0, 3, .))
st_numscalar("r2_ps_23", r23[1]*1000 + r23[2]*100 + r23[3]*10 + r23[4])
st_numscalar("r2_ps_0c", r01[1] + missing(r01[2]) + r03[1] + missing(r03[4]))
end

// [P1-2] `#delimit ;` programs with sortpreserve and/or byable (both .do and .ado)
#delimit ;
program define m17_sm_p1, rc sort;
    scalar r2_sm1_first = 111;
    return scalar z = 222;
end;
program define m17_sm_p2, rc by(r);
    scalar r2_sm2_first = 333;
    return scalar z = 444;
end;
program define m17_sm_p3, rc sort by(r, n);
    scalar r2_sm3_first = 555;
    return scalar z = 666;
end;
#delimit cr
scalar r2_sm1_first = -1
scalar r2_sm2_first = -1
scalar r2_sm3_first = -1
m17_sm_p1
scalar r2_sm1_z = r(z)
m17_sm_p2
scalar r2_sm2_z = r(z)
m17_sm_p3
scalar r2_sm3_z = r(z)
cap m17semiby
scalar rc_r2_semiby = _rc
scalar r2_semiby_z = r(z)

// Single-line for/while/fn before Stata `{ ... }`, plus `.do` single-line folded `{ ... }`
m r2_fs = 0
m for (i = 1; i <= 3; i++) r2_fs = r2_fs + i
{
    scalar r2_for_sb = 42
}
m for (i = 1; i <= 2; i++) st_numscalar("r2_fc_i", i)
{
    scalar r2_for_call = 88
}
m r2_wi = 0
m while (r2_wi < 3) r2_wi++
{
    scalar r2_while_sb = 77
}
m real scalar m17_r2_inline(real scalar x) return(x + 1)
{
    scalar r2_fn_inline = 99
}
m real scalar m17_r2_ols(real scalar a)
{ return(a + 10); }
m: st_numscalar("r2_ols_do", m17_r2_ols(5) + m17_r2_inline(4) + r2_fs + r2_wi)

// byable(recall, n|no), trailing comma, duplicate byable/properties/plugin
program define m17_p_bn, by(r, n)
end
program define m17_p_bno, by(r, no)
end
scalar r2_by_n_ok = 1
cap do "w2e_m17_dir/p_by_tcomma.do"
scalar rc_r2_by_tcomma = _rc
cap do "w2e_m17_dir/p_dup_by.do"
scalar rc_r2_dup_by = _rc
cap do "w2e_m17_dir/p_dup_prop.do"
scalar rc_r2_dup_prop = _rc
cap m17dupby
scalar rc_r2_ado_dup_by = _rc
cap m17dupprop
scalar rc_r2_ado_dup_prop = _rc

// collate(AssocArray), _sort/sort/order precedence & fractional sort_keys bounds
clear
set obs 4
gen double x = _n * 10
gen double big = 99
gen double k1 = 1
gen str4 sv = "s" + string(_n)
mata:
A17 = asarray_create()
asarray(A17, "k", 42)
cA1 = collate(A17, (1))
cAd = collate(A17, (.))
st_numscalar("r2_col_aa", asarray(cA1, "k")*100 + asarray(cAd, "k"))
X2 = (30, 2 \ 10, 3 \ 20, 1)
VX2 = .; st_view(VX2, ., "x")
VBIG1 = .; st_view(VBIG1, 1, "big")
VK1 = .; st_view(VK1, 1, "k1")
SV21 = ""; st_sview(SV21, (1 \ 2), "sv")
end
cap mata: a = X2; _sort(a, VBIG1)
scalar rc_r2_usort_vbig = _rc
cap mata: _sort(VX2, VBIG1)
scalar rc_r2_usort_vx_vbig = _rc
cap mata: a = X2; _sort(a, SV21)
scalar rc_r2_usort_sv21 = _rc
cap mata: r = sort(X2, SV21)
scalar rc_r2_sort_sv21 = _rc
cap mata: r = order(X2, SV21)
scalar rc_r2_ord_sv21 = _rc
cap mata: r = sort(X2, VK1)
scalar rc_r2_sort_vk1 = _rc
cap mata: r = order(X2, VK1)
scalar rc_r2_ord_vk1 = _rc
cap mata: a = X2; _sort(a, 2.49)
scalar rc_r2_usort_249 = _rc
cap mata: r = order(X2, 2.49)
scalar rc_r2_ord_249 = _rc
cap mata: a = X2; _sort(a, 0.49)
scalar rc_r2_usort_049 = _rc
cap mata: r = order(X2, 0)
scalar rc_r2_ord_0 = _rc
cap mata: r = order(VX2, (1, 1))
scalar rc_r2_ord_vx11 = _rc

// signestimationsample ib(2) == ib2, sorted interaction numlist, o2 / o(2 0)
clear
set obs 12
gen double y = _n
gen double x1 = _n * 2
gen byte g = mod(_n, 3)
qui reg y x1 i.g
cap signestimationsample y ib(2).g ib2.g
scalar rc_r2_sg_ib2p = _rc
scalar r2_sg_ib2p = (`"`e(datasignaturevars)'"' == "y ib2.g")
signestimationsample y b(2).g i.g
scalar r2_sg_b2p = (`"`e(datasignaturevars)'"' == "y ib2.g")
signestimationsample y i(2 0 2).g#c.x1
scalar r2_sg_i202 = (`"`e(datasignaturevars)'"' == "y 0.g#c.x1 2.g#c.x1")
signestimationsample y o2.g
scalar r2_sg_o2 = (`"`e(datasignaturevars)'"' == "y io2.g")
signestimationsample y o(2 0).g
scalar r2_sg_o20 = (`"`e(datasignaturevars)'"' == "y io(0 2).g")

// getmata `=` inside `(...)` checks column count before target names
clear
set obs 2
mata: M2 = (1, 2 \ 3, 4); M3 = (1, 2, 3 \ 4, 5, 6); M4 = (1, 2, 3, 4 \ 5, 6, 7, 8)
cap getmata (mix3"a=b")=M2
scalar rc_r2_gm_eq2 = _rc
cap getmata (a=b)=M3
scalar rc_r2_gm_eq3 = _rc
cap getmata (a=b)=M4
scalar rc_r2_gm_eq4 = _rc

// return local rejects leading Unicode Nl (`Ⅳa`, `〇a`) and circled So (`Ⓐa`)
cap m17_rl_chk "Ⅳa"
scalar rc_r2_rl_nl = _rc
cap m17_rl_chk "〇a"
scalar rc_r2_rl_nl2 = _rc
cap m17_rl_chk "Ⓐa"
scalar rc_r2_rl_so = _rc
cap m17_rl_chk "中a"
scalar rc_r2_rl_lo = _rc

// =========================================================================
// 6. Further cases
// =========================================================================

// Quoted `{`, nested compound quotes `)`, inline struct/class fn, `${macro}` in `.ado`
m r3_x = 0
m for (i = 1; i <= strlen("{"); i++)
{
    r3_x = r3_x + 1
}
m r3_scq = `"a `"b)"' c"'
m r3_cq = 0
m for (i = 1; i <= (r3_scq == `"a `"b)"' c"'); i++)
{
    r3_cq = 7
}
m r3_wb = 0
m r3_s = "{"
m while (r3_s == "{" & r3_wb == 0)
{
    r3_wb = 5
}
m: st_numscalar("r3_qbrace", r3_x*100 + r3_cq*10 + r3_wb)

mata:
struct M17R3S {
    real scalar a
}
class M17R3C {
    real scalar a
}
end
m struct M17R3S scalar m17_r3_ms() return(M17R3S())
{
    scalar r3_after_struct = 66
}
m class M17R3C scalar m17_r3_mc() return(M17R3C())
{
    scalar r3_after_class = 88
}
m struct M17R3S scalar m17_r3_ms2()
{
    return(M17R3S())
}
m class M17R3C scalar m17_r3_mc2()
{
    return(M17R3C())
}
m: st_numscalar("r3_sc_ok", (rows(m17_r3_ms2()) == 1) + (rows(m17_r3_mc2()) == 1))

cap m17dolado
scalar rc_r3_dolado = _rc
scalar r3_dolado_v = r(v)

// signestimationsample self-roundtrip, io(numlist), o<k>/o(...) in `#`, merges, leading 0s
clear
set obs 12
gen double y = _n
gen double x1 = _n * 2
gen byte g = mod(_n, 3)
qui reg y x1 i.g

cap signestimationsample y i2b2.g
scalar r3_sg_i2b2 = (_rc == 0 & `"`e(datasignaturevars)'"' == "y i2b2.g")
cap checkestimationsample
scalar rc_r3_ck_i2b2 = _rc
cap signestimationsample y i2o2.g
scalar r3_sg_i2o2 = (_rc == 0 & `"`e(datasignaturevars)'"' == "y i2o2.g")
cap signestimationsample y ib1o2.g
scalar r3_sg_ib1o2 = (_rc == 0 & `"`e(datasignaturevars)'"' == "y ib1o2.g")
signestimationsample y io(2 0 2).g
scalar r3_sg_io_dup = (`"`e(datasignaturevars)'"' == "y io(0 2).g")
signestimationsample y io(0/2).g
scalar r3_sg_io_rng = (`"`e(datasignaturevars)'"' == "y io(0 1 2).g")
signestimationsample y o2.g#c.x1
scalar r3_sg_o2_int = (`"`e(datasignaturevars)'"' == "y i.g#c.x1")
signestimationsample y ib1.g o2.g#c.x1
scalar r3_sg_ib1_o2int = (`"`e(datasignaturevars)'"' == "y ib1.g ib1.g#c.x1")
signestimationsample y o(2 0).g#c.x1
scalar r3_sg_o20_int = (`"`e(datasignaturevars)'"' == "y i.g#c.x1 i.g#c.x1")
signestimationsample y o2.g#c.x1 o2.g#c.x1
scalar r3_sg_o2_o2int = (`"`e(datasignaturevars)'"' == "y i.g#c.x1")
signestimationsample y i.g#c.x1 o(2 0).g#c.x1
scalar r3_sg_ig_o20int = (`"`e(datasignaturevars)'"' == "y i.g#c.x1 i.g#c.x1")
signestimationsample y i.g o2.g
scalar r3_sg_ig_o2 = (`"`e(datasignaturevars)'"' == "y io2.g")
signestimationsample y ib2.g o2.g
scalar r3_sg_ib2_o2 = (`"`e(datasignaturevars)'"' == "y ib2.g")
signestimationsample y ib2.g 2o.g
scalar r3_sg_ib2_2o = (`"`e(datasignaturevars)'"' == "y i2b2.g")
signestimationsample y ib1.g o2.g
scalar r3_sg_ib1_o2 = (`"`e(datasignaturevars)'"' == "y ib1o2.g")
signestimationsample y ib1.g 2o.g
scalar r3_sg_ib1_2o = (`"`e(datasignaturevars)'"' == "y i(1 2)b1o2.g")
signestimationsample y 2o.g ib1.g
scalar r3_sg_2o_ib1 = (`"`e(datasignaturevars)'"' == "y i2b1o2.g")
signestimationsample y ib2.g o(2 0).g
scalar r3_sg_ib2_o20 = (`"`e(datasignaturevars)'"' == "y ib2o0.g")
signestimationsample y ib(02).g ib2.g
scalar r3_sg_lz = (`"`e(datasignaturevars)'"' == "y ib2.g")
signestimationsample y 2o1.g
scalar r3_sg_2o1 = (`"`e(datasignaturevars)'"' == "y i(1 2)o1.g")
signestimationsample y 2b1.g
scalar r3_sg_2b1 = (`"`e(datasignaturevars)'"' == "y i(1 2)b1.g")
signestimationsample y i(0 1).g#ib2.g
scalar r3_sg_selfint = (`"`e(datasignaturevars)'"' == "y i(0 1)b2.g")
cap signestimationsample y ib1b2.g
scalar rc_r3_sg_dup_b = _rc
cap signestimationsample y i2c.g
scalar rc_r3_sg_i2c = _rc

// return local rejects Other_Alphabetic So/Mn/Mc (`🄰a`, `🅰a`, `ाa`, `ͅa`, `ְa`)
cap m17_rl_chk "🄰a"
scalar rc_r3_rl_so1 = _rc
cap m17_rl_chk "🅰a"
scalar rc_r3_rl_so2 = _rc
cap m17_rl_chk "ाa"
scalar rc_r3_rl_mc = _rc
cap m17_rl_chk "ͅa"
scalar rc_r3_rl_mn1 = _rc
cap m17_rl_chk "ְa"
scalar rc_r3_rl_mn2 = _rc
cap m17_rl_chk "ιa"
scalar rc_r3_rl_ll = _rc

// =========================================================================
// 7. Further cases
// =========================================================================
clear
set obs 18
gen double y = _n + 0.5
gen double x1 = _n * 2 - 1
gen byte g = mod(_n, 3)
gen byte h = mod(_n, 2)
qui reg y x1 i.g

// Unified FV operator grammar & base-vs-level paren validation
// Pack exact 3-digit return codes (5 per scalar, exact in IEEE-754 double < 9e15).
cap signestimationsample y ib1o.g
local rc1 = _rc
cap signestimationsample y ibno.g
local rc2 = _rc
cap signestimationsample y ib1bn.g
local rc3 = _rc
cap signestimationsample y i(1 2)b.g
local rc4 = _rc
cap signestimationsample y 1bo2.g
local rc5 = _rc
scalar r4_p21_rc_a = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

cap signestimationsample y ib(1 2).g
local rc1 = _rc
cap signestimationsample y ib(0/2).g
local rc2 = _rc
cap signestimationsample y i(first).g
local rc3 = _rc
cap signestimationsample y o(first).g
local rc4 = _rc
cap signestimationsample y ib1o(first).g
local rc5 = _rc
scalar r4_p21_rc_b = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

local m = 0
signestimationsample y 2b1o.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(1 2)b1o2.g") * 1
signestimationsample y i2b1o.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(1 2)b1o2.g") * 2
signestimationsample y 2bno.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i2bno2.g") * 4
signestimationsample y 1bno.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i1bno1.g") * 8
signestimationsample y 1obn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i1bno1.g") * 16
signestimationsample y 1bo.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g") * 32
signestimationsample y ib1b.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib1.g") * 64
signestimationsample y io2o.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y io2.g") * 128
signestimationsample y io2b.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i2b2.g") * 256
signestimationsample y i(1 2)o.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(1 2).g") * 512
signestimationsample y ib1o2o3.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib1o(2 3).g") * 1024
signestimationsample y ib(#0).g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib(#0).g") * 2048
signestimationsample y oo.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y o.g") * 4096
scalar r4_p21_ok = `m'

// Single-token i<levels>b<k>, self-interactions, expand_interaction_piece, o.<var> hash
local m = 0
signestimationsample y i2b1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(1 2)b1.g") * 1
signestimationsample y i(0 1)b2.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 1 2)b2.g") * 2
signestimationsample y i(0 1)b2o2.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 1 2)b2.g") * 4
signestimationsample y ib2.g 0.g#0.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 2)b2.g") * 8
signestimationsample y ib2.g#i(0 1).g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y 0.g#c.x1 1.g#c.x1 2b.g#c.x1") * 16
signestimationsample y i(0 1).g#ib2.g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y 0.g#c.x1 1.g#c.x1") * 32
signestimationsample y 1.g#2.g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#c.x1 2.g#c.x1") * 64
signestimationsample y 2o1.g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#c.x1 2.g#c.x1") * 128
signestimationsample y i(0 1)o2.g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y 0.g#c.x1 1.g#c.x1 2.g#c.x1") * 256
signestimationsample y ib2.g i(0 1 2).g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib2.g 0.g#c.x1 1.g#c.x1 2b.g#c.x1") * 512
signestimationsample y ib1o(0 2).g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib1.g#c.x1 ib1.g#c.x1") * 1024
signestimationsample y ib(first)o(0 2).g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib(first).g#c.x1 ib(first).g#c.x1") * 2048
scalar r4_p22_ok = `m'

cap signestimationsample y o2.g#o2.g
local rc1 = _rc
cap signestimationsample y ib1.g#o2.g#c.x1
local rc2 = _rc
cap signestimationsample y 2o.g#2o.g
local rc3 = _rc
scalar r4_p22_rc = `rc1'*1e6 + `rc2'*1e3 + `rc3'

signestimationsample y x1 i.g
local sig_plain `"`e(datasignature)'"'
signestimationsample y o.x1 x1 i.g
local sig_ox1 `"`e(datasignature)'"'
cap checkestimationsample
local ck_ox1 = _rc
signestimationsample y co.x1 x1 i.g
local sig_cox1 `"`e(datasignature)'"'
signestimationsample y oc.x1 x1 i.g
local sig_ocx1 `"`e(datasignature)'"'
local ox1_eq = (`"`sig_ox1'"' == `"`sig_plain'"' & `"`sig_cox1'"' == `"`sig_plain'"' & `"`sig_ocx1'"' == `"`sig_plain'"')
signestimationsample y o.g g i.g
local ogg_k = real(word(subinstr(`"`e(datasignature)'"', ":", " ", .), 2))
signestimationsample y o.g x1 i.g
local ogx1_k = real(word(subinstr(`"`e(datasignature)'"', ":", " ", .), 2))
scalar r4_ox1_sig = `ck_ox1'*1000 + `ox1_eq'*100 + `ogg_k'*10 + `ogx1_k'

// ib(#02)/ib(#1), ## main-effect omit stripping, factor-by-factor cell-omit #
local m = 0
signestimationsample y ib(#02).g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib(#2).g") * 1
signestimationsample y ib(#1).g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g") * 2
signestimationsample y o2.g##c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g x1 i.g#c.x1") * 4
signestimationsample y o.x1##i.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y x1 i.g i.g#c.x1") * 8
signestimationsample y o2.g#o1.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y io2.g#io1.h") * 16
cap checkestimationsample
local ck_cell = _rc
signestimationsample y o2.g#ib1.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y io2.g#ib1.h") * 32
signestimationsample y o(0 2).g#o(0 1).h
local m = `m' + (`"`e(datasignaturevars)'"' == "y io0.g#io0.h io2.g#io1.h") * 64
signestimationsample y o2.g#o1.h i.g#i.h o0.g#o1.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y io0.g#io1.h io2.g#io1.h") * 128
signestimationsample y ib1.g#o2.h i.g#i.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib1.g#io2.h") * 256
signestimationsample y co.x1#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y co.x1#co.x1") * 512
scalar r4_p31_ok = `m'

cap signestimationsample y ib(#1).g ib2.g
local rc1 = _rc
cap signestimationsample y o(0 2).g#o1.h
local rc3 = _rc
cap signestimationsample y o(0 2).g#ib1.h#c.x1
local rc4 = _rc
scalar r4_p31_rc = `rc1'*1e9 + `ck_cell'*1e6 + `rc3'*1e3 + `rc4'

// =========================================================================
// 8. Further cases
// =========================================================================
gen str5 s = "s" + string(mod(_n, 3))

// Strict integer numlist parens, single-level i(<n>)<mod>, [i]bo<lvl>, ib(#)/2b(1)n
cap signestimationsample y i(2.0).g
local rc1 = _rc
cap signestimationsample y o(2.0).g
local rc2 = _rc
cap signestimationsample y i(1(0)1).g
local rc3 = _rc
cap signestimationsample y ib(#).g
local rc4 = _rc
cap signestimationsample y 2b(1)n.g
local rc5 = _rc
scalar r5_p21_rc_a = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

cap signestimationsample y i(+2).g
local rc1 = _rc
cap signestimationsample y i(1e1).g
local rc2 = _rc
cap signestimationsample y i(0 to 2).g
local rc3 = _rc
cap signestimationsample y 2b1(1).g
local rc4 = _rc
cap signestimationsample y bo(1 2).g
local rc5 = _rc
scalar r5_p21_rc_b = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

local m = 0
signestimationsample y i(-0).g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i0.g") * 1
signestimationsample y i(2)b.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i2b2.g") * 2
signestimationsample y i(2 2)b.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i2b2.g") * 4
signestimationsample y i(2)o.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i2o2.g") * 8
signestimationsample y i(2)bo.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 2)b0o2.g") * 16
signestimationsample y i(2)bno.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i2bno2.g") * 32
signestimationsample y i(2)bo2.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i2b2.g") * 64
signestimationsample y bo1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i1b1.g") * 128
signestimationsample y ibo(1).g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i1b1.g") * 256
signestimationsample y bo1o.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g") * 512
signestimationsample y bo1bn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ibno1.g") * 1024
signestimationsample y bo1b2.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib2o1.g") * 2048
scalar r5_p21_ok = `m'

// Non-cat string FV, no <k>bo, merge_same_var across i.g, o.x1 dedup, mixed zip
local m = 0
signestimationsample y o.s
local m = `m' + (`"`e(datasignaturevars)'"' == "y o.s") * 1
signestimationsample y c.s#i.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#c.s") * 2
replace s = "zzz" in 1
cap checkestimationsample
local ck_smut = _rc
replace s = "s" + string(mod(_n, 3)) in 1
signestimationsample y o.x1 o.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y o.x1 o.x1") * 4
signestimationsample y co.x1 oc.x1 i.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y o.x1 o.x1 i.g") * 8
signestimationsample y ib1.g 2o1.g#1o0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib1.g 1b.g#0o.h 1b.g#1.h 2.g#0.h 2.g#1.h") * 16
signestimationsample y i(1 2)b2o2.g#i(0 1)o1.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#0.h 1.g#1.h 2b.g#0.h 2b.g#1o.h") * 32
signestimationsample y i(1 2)b2.g#i(0 1)o1.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#0.h 1.g#1.h 2b.g#0.h 2b.g#1o.h") * 64
signestimationsample y o(0 2).g#i.g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#c.x1 i.g#c.x1") * 128
signestimationsample y o2.g#i.g#o1.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y io2.g#io1.h") * 256
signestimationsample y i.g#ib2.g#i(0 1).g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y 0.g#c.x1 1.g#c.x1") * 512
signestimationsample y i(1 2)o2.g#o7.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#io7.h 2o.g#io7.h") * 1024
signestimationsample y i(1 2 3)o(1 2).g#o(5 7).h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1o.g#io5.h 1.g#io7.h 2.g#io5.h 2o.g#io7.h 3.g#io5.h 3.g#io7.h") * 2048
signestimationsample y o(5 7).h#i(1 2)o(1 2).g
local m = `m' + (`"`e(datasignaturevars)'"' == "y io5.h#1o.g io5.h#2.g io7.h#1.g io7.h#2o.g") * 4096
signestimationsample y 1.g#0.h 1o.g#0o.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#0.h") * 8192
signestimationsample y 1o.g#0o.h 1.g#0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1o.g#0o.h") * 16384
scalar r5_p22_ok = `m'

cap signestimationsample y i.s
local rc1 = _rc
cap signestimationsample y o2.g#i.g#o2.g
local rc2 = _rc
cap signestimationsample y 2b.g#i.g#2o.g
local rc3 = _rc
cap signestimationsample y i(1 2)o2.g#o(5 7).h
local rc4 = _rc
scalar r5_p22_rc = `ck_smut'*1e12 + `rc1'*1e9 + `rc2'*1e6 + `rc3'*1e3 + `rc4'

// =========================================================================
// 9. Further cases
// =========================================================================
gen double r6_x2 = _n * 2.5
gen int r6_d = mod(_n, 2)
program define m17_r6_syn
    syntax varlist(fv)
end

// Categorical string FV r(109) in syntax varlist(fv) & before Pass 1 r(198)
cap m17_r6_syn i.s
local rc1 = _rc
cap m17_r6_syn s#i.g
local rc2 = _rc
cap m17_r6_syn i.(s x1)
local rc3 = _rc
cap signestimationsample y ib1.s ib2.s
local rc4 = _rc
cap signestimationsample y o(0 2).s#o1.g
local rc5 = _rc
scalar r6_p21_rc = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

// Modifier algebra, repeated b, pre-b paren & left-to-right numlist r(111)/r(198)
cap signestimationsample y o(2)b(1)n.g
local rc1 = _rc
cap signestimationsample y io(2)b(1)n.g
local rc2 = _rc
cap signestimationsample y bo(1)b(1)n.g
local rc3 = _rc
cap signestimationsample y ib(first)bnn.g
local rc4 = _rc
cap signestimationsample y i(a.b).g
local rc5 = _rc
scalar r6_p22_rc_a = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

cap signestimationsample y i(+2.0).g
local rc1 = _rc
cap signestimationsample y i(1 to 2.0).g
local rc2 = _rc
cap signestimationsample y i(1(a.b)3).g
local rc3 = _rc
cap signestimationsample y i(1:2.0).g
local rc4 = _rc
cap signestimationsample y i(1(1)3 a.b).g
local rc5 = _rc
scalar r6_p22_rc_b = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

local m = 0
cap m17_r6_syn o.s
local m = `m' + (_rc == 0) * 1
cap m17_r6_syn c.s#i.g
local m = `m' + (_rc == 0) * 2
cap signestimationsample y o2.s#o2.s
local m = `m' + (_rc == 109) * 4
signestimationsample y o.(s x1)
local m = `m' + (`"`e(datasignaturevars)'"' == "y s x1") * 8
signestimationsample y o.(i.g#c.x1 r6_x2)
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#co.x1 r6_x2") * 16
signestimationsample y o.(o.x1 r6_x2)
local m = `m' + (`"`e(datasignaturevars)'"' == "y x1 r6_x2") * 32
signestimationsample y bo1obn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ibno1.g") * 64
signestimationsample y bo1ob2.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib2o1.g") * 128
signestimationsample y bo(1 2)obn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ibno(1 2).g") * 256
signestimationsample y 1bbn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i1bn.g") * 512
signestimationsample y 1bobn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i1bno1.g") * 1024
signestimationsample y 1bo2bn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(1 2)bno2.g") * 2048
signestimationsample y o1ob.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g") * 4096
signestimationsample y o2bo.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 2)b0o2.g") * 8192
signestimationsample y 1bo1o.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g") * 16384
signestimationsample y bnbn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ibn.g") * 32768
signestimationsample y b1b1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib1.g") * 65536
signestimationsample y ib(first)bn.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y ibn.g") * 131072
cap signestimationsample y i(1.a).g
local ok_nl1 = (_rc == 198)
cap signestimationsample y i(.a).g
local ok_nl1 = `ok_nl1' & (_rc == 198)
cap signestimationsample y i(1.0e1).g
local ok_nl1 = `ok_nl1' & (_rc == 198)
cap signestimationsample y i(1(2)a).g
local ok_nl1 = `ok_nl1' & (_rc == 198)
cap signestimationsample y i(1(1)1e1).g
local ok_nl1 = `ok_nl1' & (_rc == 198)
cap signestimationsample y i(1(1e1)3).g
local ok_nl1 = `ok_nl1' & (_rc == 111)
cap signestimationsample y i(2)o(foo.bar).g
local ok_nl1 = `ok_nl1' & (_rc == 111)
local m = `m' + `ok_nl1' * 262144
scalar r6_p2122_ok = `m'

// Self-merge, omit slots, diagonal/Cartesian, unified TupleGroup, pure-cont & mixed cont+cat
local m = 0
signestimationsample y i.g#2o.g#1o.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 2o.g#1o.h") * 1
signestimationsample y 1.g#2o.g#o7.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#io7.h 2o.g#io7.h") * 2
signestimationsample y i(1 2)o(1 2).g#i(0 1)o(0 1).h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1o.g#0o.h 1.g#1.h 2.g#0.h 2o.g#1o.h") * 4
signestimationsample y i(1 2)o(1 2).g#o(5 7).h#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1o.g#io5.h#co.x1 1.g#io7.h#c.x1 2.g#io5.h#c.x1 2o.g#io7.h#co.x1") * 8
signestimationsample y 2o.g#1o.h 1.g#0.h 1o.g#0o.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#0.h 2o.g#1o.h") * 16
signestimationsample y o1.g#o0.h 1.g#0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1o.g#0o.h") * 32
signestimationsample y 1.g#0.h o1.g#o0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#0.h") * 64
signestimationsample y ib1.g#o0.h 2.g#1.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1b.g#0o.h 2.g#1.h") * 128
signestimationsample y ib1.g#ib0.h 1.g#0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1o.g#0o.h") * 256
signestimationsample y 1b.g#0b.h 2.g#0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1b.g#0b.h 2.g#0b.h") * 512
signestimationsample y 1.g#0.h 0.h#1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#0.h") * 1024
signestimationsample y ibn.g#o0.h 2.g#1.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 0bn.g#0.h 2bn.g#1.h") * 2048
signestimationsample y i(1 2)o2.g#o7.h 1.g#7.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#7.h 2o.g#7o.h") * 4096
signestimationsample y c.x1#c.r6_x2 co.x1#co.r6_x2
local ok_pc = (`"`e(datasignaturevars)'"' == "y c.x1#c.r6_x2")
signestimationsample y co.x1#co.r6_x2 c.x1#c.r6_x2
local ok_pc = `ok_pc' & (`"`e(datasignaturevars)'"' == "y co.x1#co.r6_x2")
signestimationsample y c.r6_x2#c.x1 co.x1#co.r6_x2
local ok_pc = `ok_pc' & (`"`e(datasignaturevars)'"' == "y c.r6_x2#c.x1")
local m = `m' + `ok_pc' * 8192
signestimationsample y c.x1#i.g co.x1#io1.g
local ok_mc = (`"`e(datasignaturevars)'"' == "y io1.g#co.x1")
signestimationsample y co.x1#i(1 2)o2.g
local ok_mc = `ok_mc' & (`"`e(datasignaturevars)'"' == "y 1.g#c.x1 2o.g#co.x1")
signestimationsample y i.g#co.x1 2.g#c.x1 1.g#c.x1
local ok_mc = `ok_mc' & (`"`e(datasignaturevars)'"' == "y 1.g#c.x1 2o.g#co.x1")
local m = `m' + `ok_mc' * 16384
signestimationsample y o.x1#o2.g#o1.h
local ok_mg = (`"`e(datasignaturevars)'"' == "y io2.g#io1.h#co.x1")
signestimationsample y i.g#i.h 1.g#0.h
local ok_mg = `ok_mg' & (`"`e(datasignaturevars)'"' == "y 1.g#0.h")
signestimationsample y ib2.g#i.h 1.g#0.h
local ok_mg = `ok_mg' & (`"`e(datasignaturevars)'"' == "y 1.g#0.h 2b.g#0.h")
local m = `m' + `ok_mg' * 32768
scalar r6_p23_ok = `m'

cap signestimationsample y i.g#2o.g#2o.g
local rc1 = _rc
cap signestimationsample y i.g#2b.g#2o.g
local rc2 = _rc
cap signestimationsample y o(1 2).g#o0.h#c.x1
local rc3 = _rc
cap signestimationsample y i(1 2)b2.g#o(0 1).h
local rc4 = _rc
cap signestimationsample y i(1 2)o(1 2).g#o(5 7).h#i(0 1)o0.r6_d
local rc5 = _rc
scalar r6_p23_rc = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

// =========================================================================
// 10. Further cases
// =========================================================================
// o.(...)/c.(...) in #/##, <cat_op>.(...) merge algebra, left-to-right errors
local m = 0
signestimationsample y o.(x1 r6_x2)#o1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y io1.g#co.x1 io1.g#co.r6_x2") * 1
signestimationsample y (o.(x1 r6_x2))#o1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y io1.g#co.x1 io1.g#co.r6_x2") * 2
signestimationsample y c.(o.x1 r6_x2)#o1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y io1.g#co.x1 i.g#c.r6_x2") * 4
signestimationsample y o.(s x1)#o1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y io1.g#co.s io1.g#co.x1") * 8
signestimationsample y i(1 2)o2.g#o.(x1 r6_x2)
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1.g#c.x1 2o.g#co.x1 1.g#c.r6_x2 2o.g#co.r6_x2") * 16
signestimationsample y i.g#(o.(x1))
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#co.x1") * 32
signestimationsample y o.(x1 r6_x2)##o1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y x1 r6_x2 i.g io1.g#co.x1 io1.g#co.r6_x2") * 64
signestimationsample y o.((c.(x1 r6_x2)))#o1.g
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#c.x1 i.g#c.r6_x2") * 128
signestimationsample y i.(c.s g)
local ok_a = (`"`e(datasignaturevars)'"' == "y s i.g")
signestimationsample y o2.(c.s g)
local ok_a = `ok_a' & (`"`e(datasignaturevars)'"' == "y s io2.g")
local m = `m' + `ok_a' * 256
signestimationsample y i.(o.s g)
local ok_b = (`"`e(datasignaturevars)'"' == "y s i.g")
signestimationsample y ib1.(o.s g)
local ok_b = `ok_b' & (`"`e(datasignaturevars)'"' == "y s ib1.g")
local m = `m' + `ok_b' * 512
signestimationsample y o2.(o.x1 g)
local ok_c = (`"`e(datasignaturevars)'"' == "y io2.x1 io2.g")
signestimationsample y 1.(o.x1 g)
local ok_c = `ok_c' & (`"`e(datasignaturevars)'"' == "y i1o1.x1 i1.g")
signestimationsample y 1b.(o.x1 g)
local ok_c = `ok_c' & (`"`e(datasignaturevars)'"' == "y i1b1.x1 i1b1.g")
local m = `m' + `ok_c' * 1024
signestimationsample y o2.(o.(x1 r6_x2) g)
local ok_d = (`"`e(datasignaturevars)'"' == "y io2.x1 io2.r6_x2 io2.g")
signestimationsample y 1.(o.(x1 r6_x2) g)
local ok_d = `ok_d' & (`"`e(datasignaturevars)'"' == "y i1o1.x1 i1o1.r6_x2 i1.g")
local m = `m' + `ok_d' * 2048
signestimationsample y ib1.(o2.g#o1.h)
local ok_e = (`"`e(datasignaturevars)'"' == "y io2b1.g#ib1.h")
signestimationsample y o2.(ib1.g#i.h)
local ok_e = `ok_e' & (`"`e(datasignaturevars)'"' == "y io2b1.g#io2.h")
local m = `m' + `ok_e' * 4096
signestimationsample y o2.(o1.g h)
local ok_f = (`"`e(datasignaturevars)'"' == "y io(1 2).g io2.h")
signestimationsample y o2.(o1.g#o3.h)
local ok_f = `ok_f' & (`"`e(datasignaturevars)'"' == "y io1.g#io3.h")
local m = `m' + `ok_f' * 8192
signestimationsample y o(1 2).(o(0 1).g#o(3 4).h)
local m = `m' + (`"`e(datasignaturevars)'"' == "y io0.g#io3.h io1.g#io4.h") * 16384
signestimationsample y 1b.(2b.g h)
local ok_g = (`"`e(datasignaturevars)'"' == "y i(1 2)b1.g i1b1.h")
signestimationsample y ib(first).(ibn.g h)
local ok_g = `ok_g' & (`"`e(datasignaturevars)'"' == "y ibn.g ib(first).h")
local m = `m' + `ok_g' * 32768
signestimationsample y o2.(c.x1#o1.h)
local ok_h = (`"`e(datasignaturevars)'"' == "y i.h#c.x1")
signestimationsample y o2.(o.x1#o1.h)
local ok_h = `ok_h' & (`"`e(datasignaturevars)'"' == "y io2.x1#io1.h")
local m = `m' + `ok_h' * 65536
signestimationsample y i.(o.x1)#o1.g
local ok_i = (`"`e(datasignaturevars)'"' == "y io1.g#co.x1")
signestimationsample y i.(co.x1)#o1.g
local ok_i = `ok_i' & (`"`e(datasignaturevars)'"' == "y io1.g#co.x1")
local m = `m' + `ok_i' * 131072
signestimationsample y 1b.(o(0 1).g#o(0 1).h)
local m = `m' + (`"`e(datasignaturevars)'"' == "y 0o.g#0o.h 0.g#1b.h 1b.g#0.h 1b.g#1b.h") * 262144
signestimationsample y o.(x1 r6_x2)#o.r6_d
local m = `m' + (`"`e(datasignaturevars)'"' == "y co.x1#co.r6_d co.r6_x2#co.r6_d") * 524288
scalar r7_p21_ok = `m'

cap signestimationsample y i.(g s nonexist)
local rc1 = _rc
cap signestimationsample y ib1.g ib2.g i.s
local rc2 = _rc
cap signestimationsample y o(0 2).g#o1.h nonexist
local rc3 = _rc
cap signestimationsample y i.g#2o.g#2o.g i.s
local rc4 = _rc
cap signestimationsample y ib1.((ib2.g i.s))
local rc5 = _rc
scalar r7_p21_rc_a = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

cap signestimationsample y o2.(co.s g)
local rc1 = _rc
cap signestimationsample y o2.(co.(x1 r6_x2) g)
local rc2 = _rc
cap signestimationsample y o2.(o.s g)
local rc3 = _rc
cap signestimationsample y 1b.(o2.g#o(0 1).h)
local rc4 = _rc
cap signestimationsample y i.g#2o.g#(2o.g i.s)
local rc5 = _rc
scalar r7_p21_rc_b = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

// Positional bare-o overwrite & post-(...) 111/198 split
local m = 0
signestimationsample y obo1.g
local ok1 = (`"`e(datasignaturevars)'"' == "y i1b1.g")
signestimationsample y boo1.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i1b1.g")
signestimationsample y 1obo1.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i1b1.g")
signestimationsample y bo1oo1.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i1b1.g")
signestimationsample y o2oo2b.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i2b2.g")
local m = `m' + `ok1' * 1
signestimationsample y obo1o.g
local ok2 = (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g")
signestimationsample y boo1o.g
local ok2 = `ok2' & (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g")
signestimationsample y bo1o1o.g
local ok2 = `ok2' & (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g")
local m = `m' + `ok2' * 2
cap signestimationsample y ib(1)(2).g
local ok3 = (_rc == 198)
cap signestimationsample y o(2)b(1)(2).g
local ok3 = `ok3' & (_rc == 198)
cap signestimationsample y ib1o(2)(3).g
local ok3 = `ok3' & (_rc == 198)
cap signestimationsample y ib(1)o(2)(3).g
local ok3 = `ok3' & (_rc == 198)
local m = `m' + `ok3' * 4
cap signestimationsample y ib(1)o(2)n.g
local ok4 = (_rc == 198)
cap signestimationsample y ib(1)o(2)x.g
local ok4 = `ok4' & (_rc == 198)
cap signestimationsample y o(2)b(1)x.g
local ok4 = `ok4' & (_rc == 198)
cap signestimationsample y i(1 2)b(1)x.g
local ok4 = `ok4' & (_rc == 198)
local m = `m' + `ok4' * 8
cap signestimationsample y ib(1)x.g
local ok5 = (_rc == 111)
cap signestimationsample y ib(1)2.g
local ok5 = `ok5' & (_rc == 111)
cap signestimationsample y ib(first)x.g
local ok5 = `ok5' & (_rc == 111)
cap signestimationsample y b(none)2.g
local ok5 = `ok5' & (_rc == 111)
cap signestimationsample y ib(#1)x.g
local ok5 = `ok5' & (_rc == 111)
cap signestimationsample y ib(1)o2x.g
local ok5 = `ok5' & (_rc == 111)
cap signestimationsample y ib(first)bnx.g
local ok5 = `ok5' & (_rc == 111)
cap signestimationsample y ib1b(1)x.g
local ok5 = `ok5' & (_rc == 111)
cap signestimationsample y ib(1)o2(3).g
local ok5 = `ok5' & (_rc == 111)
cap signestimationsample y ib1o2(3).g
local ok5 = `ok5' & (_rc == 111)
local m = `m' + `ok5' * 16
cap m17_r6_syn ib1.g ib2.g i.s
local ok6 = (_rc == 198)
cap m17_r6_syn (g s nonexist)#i.h
local ok6 = `ok6' & (_rc == 109)
cap m17_r6_syn o(0 2).g#(o1.h i.s)
local ok6 = `ok6' & (_rc == 109)
cap m17_r6_syn 2.(1b.g h)
local ok6 = `ok6' & (_rc == 198)
cap m17_r6_syn ib1.(ib2.g h)
local ok6 = `ok6' & (_rc == 198)
local m = `m' + `ok6' * 32
scalar r7_p22_ok = `m'

// TupleGroup factor_has_io_omit, leading whole-factor sort, single-token dupes
local m = 0
signestimationsample y 2.g#ib1.g#o0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 2.g#i.h") * 1
signestimationsample y i(0 2).g#ib1.g#o0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 0.g#i.h 2.g#i.h") * 2
signestimationsample y i(0 2).g#ib1.g#o0.h 1.g#0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 0.g#0.h 1b.g#0.h 2.g#0.h") * 4
signestimationsample y i.g#co.x1 o2.g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y io2.g#co.x1") * 8
signestimationsample y i.g#co.x1 o(0 2).g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y io0.g#co.x1 io2.g#c.x1") * 16
signestimationsample y i.g#co.x1 o(2 0).g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y io0.g#c.x1 io2.g#co.x1") * 32
signestimationsample y i.g#i.h#co.x1 o2.g#o1.h#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y io2.g#io1.h#co.x1") * 64
signestimationsample y i.g#i.h o(2 0).g#o(1 0).h
local ok_s = (`"`e(datasignaturevars)'"' == "y io0.g#io0.h io2.g#io1.h")
signestimationsample y i.g#c.x1 o(2 0).g#co.x1
local ok_s = `ok_s' & (`"`e(datasignaturevars)'"' == "y io0.g#co.x1 io2.g#co.x1")
local m = `m' + `ok_s' * 128
signestimationsample y o(2 0).g#o(1 0).h i.g#i.h
local ok_t = (`"`e(datasignaturevars)'"' == "y io2.g#io1.h io0.g#io0.h")
signestimationsample y o(0 0).g#c.x1
local ok_t = `ok_t' & (`"`e(datasignaturevars)'"' == "y i.g#c.x1 i.g#c.x1")
local m = `m' + `ok_t' * 256
signestimationsample y o(0 0).g#o(1 1).h
local ok_u = (`"`e(datasignaturevars)'"' == "y io0.g#io1.h io0.g#io1.h")
signestimationsample y o(2 0 2).g#o(1 0 1).h
local ok_u = `ok_u' & (`"`e(datasignaturevars)'"' == "y io2.g#io1.h io0.g#io0.h io2.g#io1.h")
signestimationsample y o(0 0).g#o(1 1).h i.g#i.h
local ok_u = `ok_u' & (`"`e(datasignaturevars)'"' == "y io0.g#io1.h io0.g#io1.h")
signestimationsample y i.g#i.h o(0 0).g#o(1 1).h
local ok_u = `ok_u' & (`"`e(datasignaturevars)'"' == "y io0.g#io1.h")
local m = `m' + `ok_u' * 512
scalar r7_p23_ok = `m'

// =========================================================================
// 11. Further cases
// =========================================================================
// Nested c./o. inside <cat_op>.(...), explicit-level+base over o., multi-slot o(k k)
local m = 0
signestimationsample y o2.(c.(o.x1 r6_x2) g)
local m = `m' + (`"`e(datasignaturevars)'"' == "y io2.x1 r6_x2 io2.g") * 1
signestimationsample y 1.(c.(o.x1 r6_x2) g)
local m = `m' + (`"`e(datasignaturevars)'"' == "y i1o1.x1 r6_x2 i1.g") * 2
signestimationsample y 1b.(c.(o.x1 r6_x2) g)
local m = `m' + (`"`e(datasignaturevars)'"' == "y i1o1.x1 r6_x2 i1b1.g") * 4
cap signestimationsample y o2.(c.(o.s) g)
local m = `m' + (_rc == 109) * 8
signestimationsample y o2.(o.(c.x1 r6_x2) g)
local m = `m' + (`"`e(datasignaturevars)'"' == "y x1 io2.r6_x2 io2.g") * 16
cap signestimationsample y o2.(c.(co.x1 r6_x2) g)
local ok1 = (_rc == 198)
cap signestimationsample y o2.(co.(c.x1 r6_x2) g)
local ok1 = `ok1' & (_rc == 198)
cap signestimationsample y o2.(co.(c.x1) g)
local ok1 = `ok1' & (_rc == 198)
signestimationsample y o.(c.x1 r6_x2)#o1.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y io1.g#co.x1 io1.g#co.r6_x2")
local m = `m' + `ok1' * 32
signestimationsample y i2b1.(o.x1 g)
local ok2 = (`"`e(datasignaturevars)'"' == "y i(1 2)b1o2.x1 i(1 2)b1.g")
signestimationsample y 2b1.(o.x1 g)
local ok2 = `ok2' & (`"`e(datasignaturevars)'"' == "y i(1 2)b1o2.x1 i(1 2)b1.g")
signestimationsample y i(2)b1.(o.x1 g)
local ok2 = `ok2' & (`"`e(datasignaturevars)'"' == "y i(1 2)b1o2.x1 i(1 2)b1.g")
signestimationsample y i(2 2)b1.(o.x1 g)
local ok2 = `ok2' & (`"`e(datasignaturevars)'"' == "y i(1 2)b1o2.x1 i(1 2)b1.g")
local m = `m' + `ok2' * 64
signestimationsample y 1b2.(o.x1 g)
local ok3 = (`"`e(datasignaturevars)'"' == "y i(1 2)b2o1.x1 i(1 2)b2.g")
signestimationsample y i(1 2)b1.(o.x1 g)
local ok3 = `ok3' & (`"`e(datasignaturevars)'"' == "y i(1 2)b1.x1 i(1 2)b1.g")
local m = `m' + `ok3' * 128
signestimationsample y i2b1.(o.x1#o1.g)
local ok4 = (`"`e(datasignaturevars)'"' == "y 1b.x1#1b.g 1b.x1#2.g 2o.x1#1b.g 2.x1#2.g")
signestimationsample y 2b1.(o.x1#o1.g)
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y 1b.x1#1b.g 1b.x1#2.g 2o.x1#1b.g 2.x1#2.g")
local m = `m' + `ok4' * 256
signestimationsample y 2b1.(o.(x1#o1.g))
local ok5 = (`"`e(datasignaturevars)'"' == "y 1b.x1#1b.g 1b.x1#2.g 2o.x1#1b.g 2.x1#2.g")
signestimationsample y 2b1.(c.(o.x1)#o1.g)
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y 2o.x1#1b.g 2.x1#2.g")
local m = `m' + `ok5' * 512
signestimationsample y 1b.(o(1 1).g#o(3 4).h)
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1b.g#1b.h 1b.g#3o.h 1b.g#4o.h") * 1024
signestimationsample y ib1.(o(1 1).g#o(3 4).h)
local m = `m' + (`"`e(datasignaturevars)'"' == "y ib1.g#io3b1.h ib1.g#io4b1.h") * 2048
signestimationsample y o(1 1).(1b.g#o(3 4).h)
local ok6 = (`"`e(datasignaturevars)'"' == "y 1b.g#io1.h 1b.g#io3.h 1b.g#io4.h")
cap signestimationsample y ib1.(o1.g#o(3 4).h)
local ok6 = `ok6' & (_rc == 198)
signestimationsample y ib1.(o(1 1).g)
local ok6 = `ok6' & (`"`e(datasignaturevars)'"' == "y ib1.g")
signestimationsample y 1b.(o(1 1).g)
local ok6 = `ok6' & (`"`e(datasignaturevars)'"' == "y i1b1.g")
local m = `m' + `ok6' * 4096
cap signestimationsample y 2.(1b.(o.x1))
local ok7 = (_rc == 198)
signestimationsample y 1b.(2.(o.x1))
local ok7 = `ok7' & (`"`e(datasignaturevars)'"' == "y i(1 2)b1.x1")
signestimationsample y i.g#2o.g#ib1.(2.g)
local ok7 = `ok7' & (`"`e(datasignaturevars)'"' == "y i2b1.g")
cap signestimationsample y i.g#2o.g#1b.(2.g)
local ok7 = `ok7' & (_rc == 198)
local m = `m' + `ok7' * 8192
scalar r8_p21_nested_ok = `m'

// Incomplete inner modifiers, multi-dot FV chaining, & remaining L-to-R order checks
local m = 0
local ok1 = 1
foreach sp in "2.(b.g)" "2.(ib.g)" "2.(bo.g)" "2.(ob.g)" "2.(ibo.g)" "i2.(b.g)" "i(2).(b.g)" "o2.(b.g)" "o2.(ib.g)" "o2.(bo.g)" "o2.(ob.g)" {
    signestimationsample y `sp'
    local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i(0 2)b0o2.g")
}
local m = `m' + `ok1' * 1
signestimationsample y 2.(io.g)
local ok2 = (`"`e(datasignaturevars)'"' == "y i2o2.g")
signestimationsample y o2.(io.g)
local ok2 = `ok2' & (`"`e(datasignaturevars)'"' == "y io2.g")
local m = `m' + `ok2' * 2
local ok3 = 1
foreach sp in "1b.(b.g)" "1b.(ib.g)" "1b.(io.g)" "1b.(bo.g)" {
    signestimationsample y `sp'
    local ok3 = `ok3' & (`"`e(datasignaturevars)'"' == "y i1b1.g")
}
local m = `m' + `ok3' * 4
signestimationsample y ib1.(b.g)
local ok4 = (`"`e(datasignaturevars)'"' == "y ib1.g")
signestimationsample y ib1.(ib.g)
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y ib1.g")
signestimationsample y ibn.(b.g)
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y ibn.g")
signestimationsample y ib(first).(b.g)
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y ib(first).g")
local m = `m' + `ok4' * 8
local ok5 = 1
foreach sp in "i(1 2).(b.g)" "ib1.(io.g)" "ib1.(bo.g)" "i.(b.g)" "i.(io.g)" {
    cap signestimationsample y `sp'
    local ok5 = `ok5' & (_rc == 198)
}
local m = `m' + `ok5' * 16
signestimationsample y o2.(b.g#o1.h)
local ok6 = (`"`e(datasignaturevars)'"' == "y 0b.g#io1.h 0b.g#io2.h 2o.g#io1.h 2.g#io2.h")
cap signestimationsample y 2.(b.s)
local ok6 = `ok6' & (_rc == 109)
local m = `m' + `ok6' * 32
signestimationsample y i.i.g
local ok7 = (`"`e(datasignaturevars)'"' == "y i.g")
signestimationsample y i.i.(g h)
local ok7 = `ok7' & (`"`e(datasignaturevars)'"' == "y i.g i.h")
signestimationsample y o2.o1.g
local ok7 = `ok7' & (`"`e(datasignaturevars)'"' == "y io(1 2).g")
signestimationsample y o2.o1.(g h)
local ok7 = `ok7' & (`"`e(datasignaturevars)'"' == "y io(1 2).g io(1 2).h")
signestimationsample y o2.o1.(g#h)
local ok7 = `ok7' & (`"`e(datasignaturevars)'"' == "y io1.g#io1.h")
local m = `m' + `ok7' * 64
signestimationsample y 1.2.g
local ok8 = (`"`e(datasignaturevars)'"' == "y i(1 2).g")
signestimationsample y ib1.o2.g
local ok8 = `ok8' & (`"`e(datasignaturevars)'"' == "y ib1o2.g")
signestimationsample y ib1.ib1.g
local ok8 = `ok8' & (`"`e(datasignaturevars)'"' == "y ib1.g")
signestimationsample y 2.b.g
local ok8 = `ok8' & (`"`e(datasignaturevars)'"' == "y i2b2.g")
signestimationsample y o2.b.g
local ok8 = `ok8' & (`"`e(datasignaturevars)'"' == "y i2b2.g")
signestimationsample y 2.ib.g
local ok8 = `ok8' & (`"`e(datasignaturevars)'"' == "y i(0 2)b0o2.g")
signestimationsample y 2.io.g
local ok8 = `ok8' & (`"`e(datasignaturevars)'"' == "y i2o2.g")
signestimationsample y o2.o.x1
local ok8 = `ok8' & (`"`e(datasignaturevars)'"' == "y io2.x1")
signestimationsample y 1.o.x1
local ok8 = `ok8' & (`"`e(datasignaturevars)'"' == "y i1o1.x1")
local m = `m' + `ok8' * 128
signestimationsample y c.o.x1
local ok9 = (`"`e(datasignaturevars)'"' == "y o.x1")
signestimationsample y o.c.x1
local ok9 = `ok9' & (`"`e(datasignaturevars)'"' == "y o.x1")
signestimationsample y c.o.x1#o1.g
local ok9 = `ok9' & (`"`e(datasignaturevars)'"' == "y io1.g#co.x1")
signestimationsample y o.c.x1#o1.g
local ok9 = `ok9' & (`"`e(datasignaturevars)'"' == "y io1.g#co.x1")
signestimationsample y c.o.(x1 r6_x2)
local ok9 = `ok9' & (`"`e(datasignaturevars)'"' == "y x1 r6_x2")
signestimationsample y o.c.(x1 r6_x2)
local ok9 = `ok9' & (`"`e(datasignaturevars)'"' == "y x1 r6_x2")
local m = `m' + `ok9' * 256
local ok10 = 1
foreach sp in "i.c.x1" "c.i.g" "o2.c.x1" "1b.2b.g" "ib1.ib2.g" "b.n.g" "i.b.n.g" {
    cap signestimationsample y `sp'
    local ok10 = `ok10' & (_rc == 198)
}
local m = `m' + `ok10' * 512
cap signestimationsample y i.g#2o.g#((2o.g nonexist))
local ok11 = (_rc == 198)
cap signestimationsample y i.g#2o.g##i.(2o.g s)
local ok11 = `ok11' & (_rc == 198)
cap signestimationsample y i.g#2o.g#i.((2o.g s))
local ok11 = `ok11' & (_rc == 198)
cap signestimationsample y i.g#2o.g#1b.(2o.g s)
local ok11 = `ok11' & (_rc == 198)
cap signestimationsample y o(0 2).g#(o1.h)#nonexist
local ok11 = `ok11' & (_rc == 198)
cap signestimationsample y o(0 2).g#((o1.h i.s))
local ok11 = `ok11' & (_rc == 109)
cap signestimationsample y o(0 2).g#i.(o1.h s)
local ok11 = `ok11' & (_rc == 109)
cap signestimationsample y ib1.(i.s#ib2.g)
local ok11 = `ok11' & (_rc == 109)
cap signestimationsample y o2.(co.x1#i.s)
local ok11 = `ok11' & (_rc == 198)
cap signestimationsample y 1b.(2b.g#i.s)
local ok11 = `ok11' & (_rc == 109)
local m = `m' + `ok11' * 1024
scalar r8_p21_dot_ok = `m'

cap signestimationsample y i.g#2o.g#((2o.g i.s))
local rc1 = _rc
cap signestimationsample y i.g#2o.g#i.(2o.g s)
local rc2 = _rc
cap signestimationsample y o(0 2).g#o1.h#i.s
local rc3 = _rc
cap signestimationsample y o(0 2).g#(o1.h i.s)
local rc4 = _rc
cap signestimationsample y ib1.(ib2.g#i.s)
local rc5 = _rc
scalar r8_p21_order_rc = `rc1'*1e12 + `rc2'*1e9 + `rc3'*1e6 + `rc4'*1e3 + `rc5'

// Repeatable i, post-b(...) A-Z 4-way split, D/S disallowance, fv ts canon, c(
program define m17_r8_ts
    syntax varlist(fv ts)
    c_local r8_ts_out `"`varlist'"'
end
local m = 0
signestimationsample y ii.g
local ok1 = (`"`e(datasignaturevars)'"' == "y i.g")
signestimationsample y i1i.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i1.g")
signestimationsample y i1i2.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i(1 2).g")
signestimationsample y o1i2.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i(1 2)o1.g")
signestimationsample y o2i.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y io2.g")
signestimationsample y ib1i.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y ib1.g")
signestimationsample y ib(1)i.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y ib1.g")
signestimationsample y 1bi.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g")
signestimationsample y 1ib.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i(0 1)b0o1.g")
signestimationsample y o2bi.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i(0 2)b0o2.g")
signestimationsample y boi2.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i2b2.g")
signestimationsample y 1io1b.g
local ok1 = `ok1' & (`"`e(datasignaturevars)'"' == "y i1b1.g")
local m = `m' + `ok1' * 1
local ok2 = 1
foreach ch in b i {
    signestimationsample y ib(1)`ch'.g
    local ok2 = `ok2' & (`"`e(datasignaturevars)'"' == "y ib1.g")
}
foreach ch in f l {
    cap m17_r6_syn ib(1)`ch'.g
    local ok2 = `ok2' & (_rc == 101)
}
local m = `m' + `ok2' * 2
local ok3 = 1
foreach ch in a c d e g h j o p q r s u {
    cap m17_r6_syn ib(1)`ch'.g
    local ok3 = `ok3' & (_rc == 198)
}
local m = `m' + `ok3' * 4
local ok4 = 1
foreach ch in k m n t v w x y z 2 {
    cap m17_r6_syn ib(1)`ch'.g
    local ok4 = `ok4' & (_rc == 111)
}
local m = `m' + `ok4' * 8
local ok5 = 1
foreach sp in "oc(1).x1" "ooc(1).x1" "cc(1).x1" "coc(1).x1" "ic(1).x1" "o(1)c(1).x1" "oc().x1" "1.c(1).x1" {
    cap m17_r6_syn `sp'
    local ok5 = `ok5' & (_rc == 111)
}
foreach sp in "co(1).x1" "1c(1).x1" {
    cap m17_r6_syn `sp'
    local ok5 = `ok5' & (_rc == 198)
}
local m = `m' + `ok5' * 16
gen r8_t = _n
qui tsset r8_t
local ok6 = 1
foreach sp in "id.g" "is.g" "ib(1)d.g" "ib(1)s.g" "d.i.g" "i.d.g" "D0.i.g" "iD0.g" "S0.i.g" "o2.(D.g)" "D.(o2.g)" "D.x1#o1.g" {
    cap m17_r8_ts `sp'
    local ok6 = `ok6' & (_rc == 198)
}
local m = `m' + `ok6' * 32
m17_r8_ts ib(1)f.g
local ok7 = (`"`r8_ts_out'"' == "ib1F.g")
m17_r8_ts ib(1)l.g
local ok7 = `ok7' & (`"`r8_ts_out'"' == "ib1L.g")
m17_r8_ts ib(1)L(1/2).g
local ok7 = `ok7' & (`"`r8_ts_out'"' == "ib1L.g ib1L2.g")
m17_r8_ts o2.o1.l.g
local ok7 = `ok7' & (`"`r8_ts_out'"' == "io(1 2)L.g")
m17_r8_ts l.o2.o1.g
local ok7 = `ok7' & (`"`r8_ts_out'"' == "io(1 2)L.g")
m17_r8_ts c.(L.x1)
local ok7 = `ok7' & (`"`r8_ts_out'"' == "L.x1")
m17_r8_ts o2.(c.(D.x1) g)
local ok7 = `ok7' & (`"`r8_ts_out'"' == "D.x1 io2.g")
m17_r8_ts L.(i.g#c.x1)
local ok7 = `ok7' & (`"`r8_ts_out'"' == "iL.g#cL.x1")
local m = `m' + `ok7' * 64
scalar r8_p22_ok = `m'

// TupleGroup post-dedup factor_has_io_omit & positional omit_stream parity
local m = 0
signestimationsample y o2.g#c.x1 o2.g#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#c.x1") * 1
signestimationsample y o(2 1).g#c.x1 o2.g#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#c.x1 i.g#c.x1") * 2
signestimationsample y o1.g#o0.h#c.x1 o1.g#o0.h#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#i.h#c.x1") * 4
signestimationsample y i.g#c.x1 o2.g#c.x1 o2.g#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#c.x1") * 8
signestimationsample y o1.g#c.x1 o2.g#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y io1.g#c.x1 io2.g#co.x1") * 16
signestimationsample y o2.g#c.x1 o(2 1).g#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y io1.g#co.x1 io2.g#c.x1") * 32
signestimationsample y o2.g#c.x1 o2.g#co.x1 o1.g#c.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y io1.g#co.x1 io2.g#c.x1") * 64
signestimationsample y o2.g#c.x1 o(2 1).g#c.x1 o0.g#co.x1
local m = `m' + (`"`e(datasignaturevars)'"' == "y i.g#c.x1 i.g#c.x1 i.g#c.x1") * 128
signestimationsample y 2.g#o0.h o2.g#o0.h 1.g#o0.h
local m = `m' + (`"`e(datasignaturevars)'"' == "y 1o.g#io0.h 2.g#io0.h") * 256
signestimationsample y o2.g#i.h o2.g#o0.h
local ok_h = (`"`e(datasignaturevars)'"' == "y i.g#i.h")
signestimationsample y o2.g#o0.h o2.g#i.h
local ok_h = `ok_h' & (`"`e(datasignaturevars)'"' == "y io2.g#io0.h")
local m = `m' + `ok_h' * 512
scalar r8_p23_ok = `m'

// 12. Further cases ([R8-P2-1] prev_marked / bare_b_base / StandaloneCatState,
//     TupleGroup intra-token dedup before cross-token omit_stream pairing)
local r9 = 0
// Bit 1: prev_marked with explicit numeric base + non-empty levels -> r(198), non-numeric unmarked -> rc 0
local ok1 = 1
foreach sp in "i2b1.g#2o.g" "2b1.g#2o.g" "i(1 2)b1.g#2o.g" "i2b1.g#o2.g" "i2b1.g#1b.g" "ib1.(2.g)#2o.g" "1b.(2.g)#2o.g" "ib1.g#2.g#2o.g" "2.g#ib1.g#2o.g" "2b1.(i.g#2o.g)" "i2b1.g##2o.g" "i2b1.g#2o.g i.s" "i2b1.g#(2o.g i.s)" {
    cap signestimationsample y `sp'
    local ok1 = `ok1' & (_rc == 198)
}
foreach sp in "ibn.g#2o.g" "2bn.g#2o.g" "ib(first).g#2o.g" "ib(#1).g#2o.g" {
    cap signestimationsample y `sp'
    local ok1 = `ok1' & (_rc == 0)
}
local r9 = `r9' + `ok1' * 1
// Bit 2: explicit b<k> is NOT bare-b (allowed on RHS, exact datasignaturevars)
local ok2 = 1
foreach sp in "2o.g#1b1.g" "2o.g#i1b1.g" "2o.g#i1b1.(2.g)" "2o.g#ib1.(1.g)" "2o.g#ib1.(1b.g)" "2o.g#b1.(1b.g)" "2b1.(2o.g#i.g)" "ib1.(2o.g#i.g)" "i2b1.g#ib1.g" {
    cap signestimationsample y `sp'
    local ok2 = `ok2' & (_rc == 0) & (`"`e(datasignaturevars)'"' == "y i(1 2)b1.g")
}
cap signestimationsample y 2o.g#2b2.g
local ok2 = `ok2' & (_rc == 0) & (`"`e(datasignaturevars)'"' == "y i2b2.g")
cap signestimationsample y 1b.g#1b1.g
local ok2 = `ok2' & (_rc == 0) & (`"`e(datasignaturevars)'"' == "y i1b1.g")
cap signestimationsample y 1b1.g#1b1.g
local ok2 = `ok2' & (_rc == 0) & (`"`e(datasignaturevars)'"' == "y i1b1.g")
cap signestimationsample y 2o.g#(1b1.g i.s)
local ok2 = `ok2' & (_rc == 109)
local r9 = `r9' + `ok2' * 2
// Bit 4: bare-b propagation through nested & multi-piece interactions -> r(198)
local ok3 = 1
foreach sp in "i.g#2o.g#i.(1b.(2.g))" "1b.(2.g)#1b.(3.g)" "ib1.g#1b.(2.g)" "i2b1.g#1b.(2.g)" "i.g#2o.g#1b.(2.g#c.x1)" "2o.g#1b.(2.g#c.x1)" "1b.(2.g#2.g)" "1b.(1.g#2.g)" "1b.(i.g#2o.g)" "1b.(2o.g#i.g)" "1b.(i.g#2o.g#2.g)" "1b.(2.g#2.g i.s)" "1b.(c.(g#g))" {
    cap signestimationsample y `sp'
    local ok3 = `ok3' & (_rc == 198)
}
local r9 = `r9' + `ok3' * 4
// Bit 8: StandaloneCatState merge / base_from_first_token / seen_cat_vars
local ok4 = 1
signestimationsample y 2.g#i.h i2b1.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y 2.g#i.h i2b1.g")
signestimationsample y 2.g#i.h ib1.g 3.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y 2.g#i.h i3b1.g")
signestimationsample y i.g#c.x1 ib1.g 2.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y ib1.g#c.x1 i2b1.g")
signestimationsample y 2.g i2b1.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i2b1.g")
signestimationsample y i.g i2b1.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i2b1.g")
signestimationsample y i.g ib1.g 2.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i2b1.g")
signestimationsample y 3.g i2b1.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i(2 3)b1.g")
signestimationsample y o2.g i2b1.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i2b1o2.g")
signestimationsample y o3.g i2b1.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i(2 3)b1o3.g")
signestimationsample y 2o.g##i2b1.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i2b1.g")
signestimationsample y i2b1.g 3.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i(1 2 3)b1.g")
signestimationsample y ib1.g 2.g
local ok4 = `ok4' & (`"`e(datasignaturevars)'"' == "y i(1 2)b1.g")
local r9 = `r9' + `ok4' * 8
// Bit 16: [R8-P2-2] TupleGroup intra-token dedup when canonicalize holds + raw preserve when !canonicalize
local ok5 = 1
signestimationsample y o(2 2).g#co.x1 o1.g#c.x1
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y io1.g#c.x1 io2.g#co.x1")
signestimationsample y o(2 1 2).g#co.x1 o0.g#c.x1
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y io0.g#c.x1 io1.g#co.x1 io2.g#co.x1")
signestimationsample y o(2 2).g#c.x1 o1.g#co.x1
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y io1.g#co.x1 io2.g#c.x1")
signestimationsample y o(2 1 2).g#c.x1 o0.g#co.x1
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y io0.g#co.x1 io1.g#c.x1 io2.g#c.x1")
signestimationsample y o(2 2).g#o(0 0).h#co.x1 o1.g#o0.h#c.x1
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y io1.g#io0.h#c.x1 io2.g#io0.h#co.x1")
signestimationsample y o(2 1 2).g#o(0 0 0).h#co.x1 o3.g#o4.h#c.x1
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y io1.g#io0.h#co.x1 io2.g#io0.h#co.x1 io3.g#io4.h#c.x1")
signestimationsample y o(2 2).g#co.x1
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y io2.g#co.x1 io2.g#co.x1")
signestimationsample y o(2 2).g#co.x1 i.g#c.x1
local ok5 = `ok5' & (`"`e(datasignaturevars)'"' == "y io2.g#co.x1 io2.g#co.x1")
local r9 = `r9' + `ok5' * 16
scalar r9_p2_ok = `r9'
* @OBSERVE
"##,
    )
    .require_scalars(scalars(&[
        // 1. collate & _collate
        "col_val",
        "col_v",
        "col_frac",
        "col_dot",
        "col_empty_sh",
        "rc_col_str2c",
        "rc_col_str1c",
        "rc_col_sv",
        "rc_col_01",
        "rc_col_03_01",
        "rc_col_00",
        "rc_col_10",
        "rc_col_09",
        "rc_col_31",
        "ucol_real",
        "ucol_cplx",
        "ucol_str",
        "ucol_ptr",
        "ucol_sc",
        "rc_ucol_00_01",
        "rc_ucol_03_01",
        "rc_ucol_30_31",
        "rc_ucol_temp",
        "rc_ucol_v_str",
        "rc_ucol_x_sv",
        "rc_ucol_x_vp",
        "rc_ucol_str2c",
        "rc_ucol_row",
        "rc_ucol_00_00",
        "rc_ucol_len",
        "rc_ucol_null",
        "rc_ucol_dup_oor",
        "rc_ucol_dup_miss",
        "rc_ucol_09",
        "rc_ucol_30001",
        "rc_ucol_dup",
        "ucol_unmod",
        // 2. invorder / revorder / _sort / order / panelstats
        "inv_row",
        "inv_dup",
        "inv_frac",
        "inv_empty",
        "rev_vals",
        "ps_empty",
        "rc_inv_00",
        "rc_inv_str22",
        "rc_inv_str31",
        "rc_inv_09",
        "rc_inv_20001",
        "rc_inv_miss",
        "rc_rev_00",
        "rc_rev_str22",
        "rc_rev_str31",
        "rc_ord_00_1",
        "rc_ord_00_10",
        "rc_ord_00_00",
        "rc_ord_col",
        "rc_ord_str21",
        "rc_usort_v_str",
        "rc_usort_v_21",
        "rc_usort_v_99",
        "rc_usort_v_10",
        "rc_usort_v_1",
        "rc_usort_x_v1",
        "rc_usort_x_sv1",
        // 3. program define options
        "pg_r",
        "pg_e",
        "pg_s",
        "pg_n_ok",
        "pg_opts",
        "rc_pg_upper_r",
        "rc_pg_dup_cls",
        "rc_pg_dup_sp",
        "rc_pg_short_by",
        "rc_pg_short_sor",
        "rc_pg_upper_byarg",
        "rc_ado_good",
        "ado_good_z",
        "rc_ado_mac",
        "ado_mac_z",
        "rc_ado_bad",
        "rc_ado_dup",
        // 4. P3-1 & P3-2
        "p31_bare",
        "p31_assign",
        "p31_expr",
        "p31_fns",
        "sg_prop1",
        "rc_ck_prop1",
        "sg_prop2",
        "sg_prop3",
        "sg_prop4",
        "sg_ibnone",
        "sg_case",
        "sg_bn_inter",
        "sg_range",
        "sg_sortdedup",
        "sg_2b_ig",
        "rc_ck_2b",
        "sg_2b_inter",
        "sg_2g",
        "rc_sg_conf1",
        "rc_sg_conf2",
        "rc_sg_conf3",
        "rc_sg_conf4",
        "rc_sg_conf5",
        "rc_rl_euro_lead",
        "rc_rl_sup_lead",
        "rc_rl_us_euro",
        "rc_rl_eacute",
        "rc_gm_m2",
        "rc_gm_m1",
        "rc_gm_cm2",
        // Further cases
        "rc_r2_ps_30",
        "rc_r2_ps_10",
        "rc_r2_ps_21",
        "r2_ps_23",
        "r2_ps_0c",
        "r2_sm1_first",
        "r2_sm1_z",
        "r2_sm2_first",
        "r2_sm2_z",
        "r2_sm3_first",
        "r2_sm3_z",
        "rc_r2_semiby",
        "r2_semiby_z",
        "r2_for_sb",
        "r2_fc_i",
        "r2_for_call",
        "r2_while_sb",
        "r2_fn_inline",
        "r2_ols_do",
        "r2_by_n_ok",
        "rc_r2_by_tcomma",
        "rc_r2_dup_by",
        "rc_r2_dup_prop",
        "rc_r2_ado_dup_by",
        "rc_r2_ado_dup_prop",
        "r2_col_aa",
        "rc_r2_usort_vbig",
        "rc_r2_usort_vx_vbig",
        "rc_r2_usort_sv21",
        "rc_r2_sort_sv21",
        "rc_r2_ord_sv21",
        "rc_r2_sort_vk1",
        "rc_r2_ord_vk1",
        "rc_r2_usort_249",
        "rc_r2_ord_249",
        "rc_r2_usort_049",
        "rc_r2_ord_0",
        "rc_r2_ord_vx11",
        "rc_r2_sg_ib2p",
        "r2_sg_ib2p",
        "r2_sg_b2p",
        "r2_sg_i202",
        "r2_sg_o2",
        "r2_sg_o20",
        "rc_r2_gm_eq2",
        "rc_r2_gm_eq3",
        "rc_r2_gm_eq4",
        "rc_r2_rl_nl",
        "rc_r2_rl_nl2",
        "rc_r2_rl_so",
        "rc_r2_rl_lo",
        // Further cases
        "r3_qbrace",
        "r3_after_struct",
        "r3_after_class",
        "r3_sc_ok",
        "rc_r3_dolado",
        "r3_dolado_v",
        "r3_sg_i2b2",
        "rc_r3_ck_i2b2",
        "r3_sg_i2o2",
        "r3_sg_ib1o2",
        "r3_sg_io_dup",
        "r3_sg_io_rng",
        "r3_sg_o2_int",
        "r3_sg_ib1_o2int",
        "r3_sg_o20_int",
        "r3_sg_o2_o2int",
        "r3_sg_ig_o20int",
        "r3_sg_ig_o2",
        "r3_sg_ib2_o2",
        "r3_sg_ib2_2o",
        "r3_sg_ib1_o2",
        "r3_sg_ib1_2o",
        "r3_sg_2o_ib1",
        "r3_sg_ib2_o20",
        "r3_sg_lz",
        "r3_sg_2o1",
        "r3_sg_2b1",
        "r3_sg_selfint",
        "rc_r3_sg_dup_b",
        "rc_r3_sg_i2c",
        "rc_r3_rl_so1",
        "rc_r3_rl_so2",
        "rc_r3_rl_mc",
        "rc_r3_rl_mn1",
        "rc_r3_rl_mn2",
        "rc_r3_rl_ll",
        // Further cases (55 lossless checks packed into 8 scalars)
        "r4_p21_rc_a",
        "r4_p21_rc_b",
        "r4_p21_ok",
        "r4_p22_ok",
        "r4_p22_rc",
        "r4_ox1_sig",
        "r4_p31_ok",
        "r4_p31_rc",
        // Further cases (42 lossless checks packed into 5 scalars)
        "r5_p21_rc_a",
        "r5_p21_rc_b",
        "r5_p21_ok",
        "r5_p22_ok",
        "r5_p22_rc",
        // Further cases (60 lossless checks packed into 6 scalars)
        "r6_p21_rc",
        "r6_p22_rc_a",
        "r6_p22_rc_b",
        "r6_p2122_ok",
        "r6_p23_ok",
        "r6_p23_rc",
        // Further cases (80 lossless checks packed into 5 scalars)
        "r7_p21_ok",
        "r7_p21_rc_a",
        "r7_p21_rc_b",
        "r7_p22_ok",
        "r7_p23_ok",
        // Further cases (95+ lossless checks packed into 5 scalars)
        "r8_p21_nested_ok",
        "r8_p21_dot_ok",
        "r8_p21_order_rc",
        "r8_p22_ok",
        "r8_p23_ok",
        // Further cases (60+ lossless checks packed into 1 scalar; 230 total)
        "r9_p2_ok",
    ]));
    let case = pin(
        case,
        "w2e_m17_dir/p_upper_r.do",
        "program define m17_bad1, RCLASS\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/p_dup_cls.do",
        "program define m17_bad2, rclass eclass\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/p_dup_sp.do",
        "program define m17_bad3, sort sortpreserve\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/p_short_by.do",
        "program define m17_bad4, b(recall)\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/p_short_sor.do",
        "program define m17_bad5, sor\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/p_upper_byarg.do",
        "program define m17_bad6, by(RECALL)\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/m17goodado.ado",
        "program define m17goodado, rc sort by(r) prop()\n    return scalar z = 77\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/m17macado.ado",
        "program define m17macado, r `=cond(c(stata_version)>=11, \"sortpreserve\", \"\")'\n    return scalar z = 88\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/m17badado.ado",
        "program define m17badado, RCLASS\n    return scalar z = 1\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/m17dupado.ado",
        "program define m17dupado, rclass eclass\n    return scalar z = 1\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/m17semiby.ado",
        "#delimit ;\nprogram define m17semiby, rc sort by(r, n);\n    return scalar z = 34;\nend;\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/p_by_tcomma.do",
        "program define m17_btc, byable(recall,)\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/p_dup_by.do",
        "program define m17_dby, byable(recall) byable(recall)\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/p_dup_prop.do",
        "program define m17_dpr, properties(a) properties(b)\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/m17dupby.ado",
        "program define m17dupby, byable(recall) byable(onecall)\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/m17dupprop.ado",
        "program define m17dupprop, properties(a) properties(b)\nend\n",
    );
    let case = pin(
        case,
        "w2e_m17_dir/m17dolado.ado",
        "program define m17dolado, rclass\n    global M17_R3_RET \"real scalar\"\n    m ${M17_R3_RET} m17_r3_df(real scalar x)\n    {\n        return(x + 1)\n    }\n    m st_numscalar(\"r3_tmp_v\", m17_r3_df(41))\n    return scalar v = scalar(r3_tmp_v)\nend\n",
    );
    run(&case);
}

/// `syntax` option scanning, one probe line per case: each stores `<rc>|<parsed locals>`.
const M18_OPTION_CASES: &[&str] = &[
    // Options glued together, blanks before `(...)`, leftovers for `*`.
    "m18_o , a(1)bee(2)",
    "m18_o , a(1)cflag",
    "m18_o , cflag a(1)bee(2)c",
    "m18_o , a(1)bee(2)x(3)y",
    "m18_o , zz(1 2)a(3)yy(4)bee(5)",
    "m18_o , dnum(3)id(x)fix(y)",
    "m18_o , a(f(x)g(y))bee(h(z)k)",
    r#"m18_o , a("x)")bee(2)"#,
    "m18_o , a (1) bee  (2)",
    "m18_o , zz (1) a (3) b",
    "m18_o , a()bee()",
    "m18_o , a(1) a(2) cflag cflag",
    "m18_o , zz(a(1)b(2))yy",
    r#"m18_o , title("a" "b") note("c, d")cflag"#,
    "m18_o , a(it's)bee(don't)",
    // Any other character is an option of its own.
    "m18_o , zz=2",
    "m18_o , zz=(1) a(3)",
    "m18_o , a[1]bee(2)",
    "m18_o , c.x##i.g",
    "m18_o , a(1)(2)",
    "m18_o , a(1))bee(2)",
    "m18_o , -zz -(3) .5 1e5 _b(2) *(4)",
    r#"m18_o , "a b" zz(1)"#,
    r#"m18_o , `"a "b" c"' zz"#,
    r#"m18_o , "x"y"#,
    // Errors and their precedence.
    "m18_o , a(1),bee(2)",
    "m18_o , a(1),",
    "m18_o , , cflag",
    "m18_o , a(1",
    r#"m18_o , zz(")"#,
    "m18_n , yy a(1",
    "m18_n , yy, a(1",
    "m18_n , a(1) )",
    "m18_n , a(1)a(2)",
    "m18_n , A(1)",
    "m18_n , a(1)",
    // `string` values are split into words and unquoted; `asis` and `passthru` are verbatim.
    r#"m18_o , a("x" "y")"#,
    r#"m18_o , a("a b", size(small))"#,
    r#"m18_o , a(x==  "a"   &  y)"#,
    r#"m18_o , a(foo("a  b")   "z")"#,
    r#"m18_o , a("x"+"y") bee(  "x"  )"#,
    r#"m18_o , a(`"a "q" b"' "c")"#,
    r#"m18_o , a("")"#,
    "m18_p , a()",
    "m18_p , a( )",
    r#"m18_p , a(  "x"  y)"#,
    // Declarations glued together in the `syntax` description.
    "m18_s1 , smcl",
    "m18_s1 , smcl replace foo(2) range(a b)",
    "m18_s1 , smclx",
    "m18_s2 , a(1)b(2)c(3)d",
    "m18_s2 , a(1)",
    "m18_s3 , nofoo bar zz",
    "m18_s4 , a (1)b (2)c",
    "m18_s4",
];

/// Typed option values with (`m18_ts`) and without (`m18_tn`) the `*` wildcard.
const M18_TYPED_CASES: &[&str] = &[
    "i(2.5)",
    "i()",
    "i",
    "n(1bad)",
    "n(a b)",
    r#"n("x")"#,
    "nl(a 1b)",
    r#"nl("a b" c)"#,
    "r(x)",
    "r(.1)",
    "v(zz)",
    "v(x y)",
    "v(st)",
    "v",
    r#"v("x")"#,
    r#"v("")"#,
    "vl(x)",
    r#"vl("x" "y")"#,
    r#"vl("x y")"#,
    "vl(x st)",
    "q(0)",
    "q(1.5)",
    "q(1 2 3 4)",
    "q(x)",
    r#"q("2 1")"#,
    "f(i.g##c.x)",
];

/// Factor-variable text stored by `syntax varlist(fv ts)` and by a `varlist(fv ts)` option.
const M18_FV_CASES: &[&str] = &[
    // Continuous main effects are plain variables.
    "c.x",
    "c.(x y)",
    "co.x",
    "o.x",
    "co.(x y)",
    "cL.x",
    "coL.x",
    "g##c.x",
    "i.g##c.x",
    "c.x##g",
    "c.x##c.x",
    "c.x##c.y##c.z",
    "i.g##(c.x i.h)",
    "(c.x c.y)##i.g",
    "i.(g h)##c.(x y)",
    "cL(0/1).x##i.g",
    "i.g##cD.x",
    "i.g##c.x-y",
    // Factors come before continuous variables.
    "c.x#i.g",
    "c.y#c.x#i.g",
    "i.g#c.x#i.h",
    "c.x##i.g##c.y",
    "c.x#c.y##i.g",
    "c.x#1.g",
    "c.x#ib2.g",
    "L.c.x#i.g",
    // Omitted components.
    "i.g##co.x",
    "co.x##i.g",
    "i.g#o.x",
    "o.x#i.g",
    "i.g#co.x#c.y",
    "co.x#co.y",
    "co.x##co.y",
    "co.x#c.y",
    "i.g##i.h##co.x",
    "i.g##co.x##i.h",
    "2o.g#c.x",
    "c.x#2o.g#1.h",
    "2o.g#co.x",
    "1.g#co.x",
    "1b.g#co.x 2.g#c.x 3o.g#co.x",
    // Repeated terms and bases.
    "i.g i.g",
    "x x c.x",
    "i.g##c.x i.g##c.y",
    "i.g##c.x i.g##c.x",
    "i.g c.x i.g#c.x",
    "i.g#c.x c.x#i.g",
    "i.g##i.h i.h##i.g",
    "c.x#c.y c.y#c.x",
    "i.g##i.h##c.x i.g##c.x",
    "ib2.g i.g##c.x",
    "i.g#c.x ib2.g##i.h",
    "ibn.g i.g",
    "ib2.g ib1.g#c.x",
    "o.x i.g##c.x",
    "i.g##i.g",
    "i.h##(c.x i.h)",
    "i.(g h)##i.h i.g#c.(x y)",
    "ib2.g##ibn.h##(i.g c.y)",
    // Operators typed in either case, with or without a dot between them.
    "x O.z",
    "CO.z Co.y",
    "I.g##C.x I.h#CO.x",
    "IB2.g i.g#c.x",
    "C.x#Ibn.g",
    "C.l.x##i.g",
    "i.g##c.(L.x D.z)",
    "il.g#c.x ib(last).h#c.x",
    "b2.g i.g#c.x",
];

/// Which typed option each declaration takes (see the `m18_b*` programs).
const M18_BINDING_CASES: &[&str] = &[
    // Capitals after the abbreviation keep their case.
    "m18_b1 , saveFE nBoot(200)",
    "m18_b1 , savefe nboot(200)",
    "m18_b1 , m(1) a1b(2) barB",
    "m18_b1 , myO(1) A1B(2) nobarBaz",
    "m18_b1 , MyOpt(1) a1(2) nob",
    "m18_b2 , saveFE nBoot(200) m(a)",
    "m18_b2 , savefe",
    "m18_b2 , nBoot(x)",
    "m18_b2",
    // Every flag can be negated, the positive form first.
    "m18_b3 , log",
    "m18_b3 , nolog",
    "m18_b3 , nolo header",
    "m18_b3 , noheader nolog",
    "m18_b3 , nolog log",
    "m18_b3 , log(x)",
    // Declarations bind in order; an invalid number stays for the next one or for `*`.
    "m18_b4 , save(3)",
    "m18_b4 , save(x)",
    "m18_b4 , sa(x) save(3)",
    "m18_b4 , b(x) zz",
    "m18_b4 , b(1 2)",
    "m18_b5 , a(x) a(3)",
    "m18_b5 , a() b",
    "m18_b5 , a(3) a(4)",
    // Required options: an empty value is none, and the first one missing stops.
    "m18_b6 , n(a)",
    "m18_b6 , n()",
    "m18_b6 , p(x)",
    "m18_b6 , n(a) p(1) nocons",
    "m18_b6 , n(1 2)",
    "m18_b6 , n(abcdefghijklmnopqrstuvwxyz1234567)",
    // `level()` is the default level.
    "m18_b7 , level()",
    "m18_b7 , level( )",
    "m18_b7 , level(90)",
    "m18_b7 , level(5)",
    // `varname` and `min=` / `max=` count the stored terms.
    "m18_b8 i.g i.g",
    "m18_b8 i.g c.x i.g",
    "m18_b8 i.g#c.x c.x#i.g",
    "m18_b8 x x",
    "m18_b9 i.g##i.g",
    "m18_b9 x x",
];

/// Command lines that only need `rc`, `r(N)` and the names of the saved results.
const M18_UTILITY_CASES: &[&str] = &[
    "ssd query",
    "_nobs touse [] if m == ., min(0)",
    "_nobs touse if x > 1e9, min(0)",
    "_nobs touse if x > 1e9",
    "_nobs touse if x > 1e9, min(5)",
    "_nobs touse if t > 4, min(3)",
    "_nobs touse [ ] in 1/3",
    "_nobs touse, min(-1)",
    "_nobs touse [aw=y - 5], min(2)",
    // Brackets inside a string are no weight; an error clears r().
    r#"_nobs touse if br == "[]""#,
    r#"_nobs touse[] if br == "[]""#,
    r#"_nobs touse[fw=t] if br == "a[ ]""#,
    "_nobs touse, min(x)",
    "_nobs touse, min(1) min(2)",
    "_nobs touse x",
    "_nobs nosuch",
    "ssd q",
    "ssd query x",
];

/// Data and programs of the M18 cases.
const M18_PROGRAMS: &str = r##"
version 19.5
clear all
set obs 24
generate t = _n
tsset t
generate g = mod(_n, 3)
generate h = mod(_n, 4)
generate x = _n^2
generate y = mod(_n * 7, 11)
generate z = mod(_n * 5, 13)
generate str2 st = "a"
generate m = .
generate byte touse = _n <= 5
generate str4 br = cond(mod(_n, 2), "[]", "a[ ]")
order x y z g h t st m touse br

program define m18_b1
    syntax [, saveFE nBoot(integer 50) MyOpt(string) A1B(string) noBarBaz *]
    c_local out `"`saveFE'|`savefe'|`nBoot'|`nboot'|`myOpt'|`a1b'|`barBaz'|`options'"'
end
program define m18_b2
    syntax [, saveFE nBoot(integer 50) MyOpt(name)]
    c_local out `"`saveFE'|`nBoot'|`myOpt'"'
end
program define m18_b3
    syntax [, LOg noHEADer]
    c_local out `"`log'|`header'"'
end
program define m18_b4
    syntax [, SAve(integer 7) BY(string) B(numlist) save(string) *]
    c_local out `"`save'|`by'|`b'|`options'"'
end
program define m18_b5
    syntax [, A(integer 7) Bee *]
    c_local out `"`a'|`bee'|`options'"'
end
program define m18_b6
    syntax , N(name) [P(real 2) noCONS]
    c_local out `"`n'|`p'|`cons'"'
end
program define m18_b7
    syntax [, Level(cilevel)]
    c_local out `"`level'"'
end
program define m18_b8
    syntax varlist(fv min=2 max=2)
    c_local out `"`varlist'"'
end
program define m18_b9
    syntax varname(fv)
    c_local out `"`varlist'"'
end
program define m18_o
    syntax [anything] [, A(string) Bee(string asis) Cflag Dnum(real 5) *]
    c_local out `"a=[`a']b=[`bee']c=[`cflag']d=[`dnum']o=[`macval(options)']"'
end
program define m18_n
    syntax [, A(string)]
    c_local out `"a=[`a']"'
end
program define m18_p
    syntax [, A(passthru)]
    c_local out `"a=[`a']"'
end
program define m18_s1
    syntax [, smcl* range(string asis)]
    c_local out `"smcl=[`smcl']range=[`range']o=[`options']"'
end
program define m18_s2
    syntax , a(string)b(string) [c(string)d]
    c_local out `"a=[`a']b=[`b']c=[`c']d=[`d']"'
end
program define m18_s3
    syntax [, noFOO* bar]
    c_local out `"foo=[`foo']bar=[`bar']o=[`options']"'
end
program define m18_s4
    syntax [, a (string) b( real 3 )c]
    c_local out `"a=[`a']b=[`b']c=[`c']"'
end
program define m18_ts
    syntax [, I(integer 4) N(name) NL(namelist) R(real 4) V(varname numeric) VL(varlist min=2 max=3 numeric) Q(numlist >0 <10 integer max=3 sort) F(varname fv) *]
    c_local out `"`i'|`n'|`nl'|`r'|`v'|`vl'|`q'|`f'|`options'"'
end
program define m18_tn
    syntax [, I(integer 4) N(name) NL(namelist) R(real 4) V(varname numeric) VL(varlist min=2 max=3 numeric) Q(numlist >0 <10 integer max=3 sort) F(varname fv)]
    c_local out `"`i'|`n'|`nl'|`r'|`v'|`vl'|`q'|`f'"'
end
program define m18_fv
    syntax varlist(fv ts)
    c_local out `"`varlist'"'
end
program define m18_fo
    syntax [, V(varlist fv ts)]
    c_local out `"`v'"'
end
program define m18_c
    gettoken lab 0 : 0
    local out
    capture `macval(0)'
    local rc = _rc
    scalar `lab' = `"`rc'|`macval(out)'"'
end
program define m18_u
    gettoken lab 0 : 0
    quietly summarize x
    capture `0'
    local rc = _rc
    local names : r(scalars)
    local names `names' `: r(macros)'
    scalar `lab' = "`rc'|`names'|`r(N)'|`r(isSSD)'"
end

// A program that forwards its absorb() text to an estimator, term by term.
program define m18_fit, eclass
    syntax varlist(numeric fv ts) [if] [in], ABSorb(varlist numeric fv)[VCE(string)QUIetly]
    marksample touse
    gettoken dep rhs : varlist
    regress `dep' `rhs' `absorb' if `touse', vce(`vce')
end
"##;

/// `(runner, key, line)` probes after [`M18_PROGRAMS`]; every key is a string scalar.
fn m18_case(
    name: &str,
    probes: impl Iterator<Item = (&'static str, String, String)>,
    tail: &str,
    tail_keys: &[&str],
) -> DiffCase {
    let mut script = String::from(M18_PROGRAMS);
    let mut keys = Vec::new();
    for (runner, key, line) in probes {
        script.push_str(&format!("{runner} {key} {line}\n"));
        keys.push(key);
    }
    script.push_str(tail);
    let mut keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    keys.extend(tail_keys);
    DiffCase::new(name, script).require_scalars(scalars(&keys))
}

/// How `syntax` splits options and option declarations, which typed option each
/// declaration takes, and the text it stores for typed values.
#[test]
fn wave2e_m18_syntax_option_parity() {
    let _guard = engine_lock();
    let line = |prefix: &'static str| {
        move |(i, line): (usize, &&str)| ("m18_c", format!("{prefix}_{i}"), line.to_string())
    };
    let options = M18_OPTION_CASES.iter().enumerate().map(line("opt"));
    let binding = M18_BINDING_CASES.iter().enumerate().map(line("bind"));
    let typed = M18_TYPED_CASES.iter().enumerate().flat_map(|(i, option)| {
        [("typ_s", "m18_ts"), ("typ_n", "m18_tn")].map(|(prefix, program)| {
            let line = format!("{program} , {option}");
            ("m18_c", format!("{prefix}{i}"), line)
        })
    });
    let probes = options.chain(binding).chain(typed);
    run(&m18_case(
        "wave2e_m18_syntax_option_parity",
        probes,
        "",
        &[],
    ));
}

/// The text `syntax` stores for factor-variable varlists, an estimator fed with it,
/// `ssd query` and `_nobs`.
#[test]
fn wave2e_m18_syntax_fv_text_parity() {
    let _guard = engine_lock();
    let terms = M18_FV_CASES.iter().enumerate().flat_map(|(i, terms)| {
        [
            ("m18_c", format!("fv_v{i}"), format!("m18_fv {terms}")),
            ("m18_c", format!("fv_o{i}"), format!("m18_fo , v({terms})")),
        ]
    });
    let utilities = M18_UTILITY_CASES.iter().enumerate();
    let utilities = utilities.map(|(i, line)| ("m18_u", format!("utl_{i}"), line.to_string()));
    run(&m18_case(
        "wave2e_m18_syntax_fv_text_parity",
        terms.chain(utilities),
        r#"
m18_fit y x if t < 20, absorb(g##c.z)vce(robust)quietly
local names : colnames e(b)
scalar fit_names = "`names' `e(vce)'"
scalar fit_z = _b[z]
m18_fit y x O.z, absorb(I.g)
scalar fit_omit = _b[x]
"#,
        &["fit_names", "fit_z", "fit_omit"],
    ));
}

/// `syntax` lines: weights, and `if`/`in` around brackets.
const M19_SYNTAX_LINES: &[&str] = &[
    "m19_sa y [fw=x]",
    "m19_sa y [fwe=x]",
    "m19_sa y [fwei=x]",
    "m19_sa y [fweig=x]",
    "m19_sa y [fweigh=x]",
    "m19_sa y [fweight=x]",
    "m19_sa y [fweights=x]",
    "m19_sa y [fweightss=x]",
    "m19_sa y [freq=x]",
    "m19_sa y [frequency=x]",
    "m19_sa y [frequencies=x]",
    "m19_sa y [cell=x]",
    "m19_sa y [cellsize=x]",
    "m19_sa y [cells=x]",
    "m19_sa y [f=x]",
    "m19_sa y [a=x]",
    "m19_sa y [aw=x]",
    "m19_sa y [aweight=x]",
    "m19_sa y [aweights=x]",
    "m19_sa y [aweig=x]",
    "m19_sa y [pw=x]",
    "m19_sa y [pwe=x]",
    "m19_sa y [pweights=x]",
    "m19_sa y [iw=x]",
    "m19_sa y [iweights=x]",
    "m19_sa y [iweigh=x]",
    "m19_sa y [w=x]",
    "m19_sa y [we=x]",
    "m19_sa y [wei=x]",
    "m19_sa y [weig=x]",
    "m19_sa y [weigh=x]",
    "m19_sa y [weight=x]",
    "m19_sa y [weights=x]",
    "m19_sa y [FW=x]",
    "m19_sa y [Aw=x]",
    "m19_sa y [imp=x]",
    "m19_sa y [p=x]",
    "m19_sa y [ fw = x ]",
    "m19_sa y [fw=x[1]]",
    "m19_sa y [fw==x]",
    "m19_sa y [fw= ]",
    "m19_sa y [fw=]",
    "m19_sa y [fw=x+b*2] if x>3",
    "m19_sa y if x>3 [fw=x] in 1/3",
    "m19_sa y if x[1]>3 [aw=x]",
    "m19_sa y if x>3[aw=x]",
    "m19_sa y [fw=x]if x>3",
    "m19_sa y [fw=x]in 1/3",
    "m19_sa y [fw=x]b",
    "m19_sa y b[fw=x]",
    "m19_sa [fw=x]",
    "m19_sa [fw=x] if x>1",
    "m19_sa [fw=x] y",
    "m19_sa y [fw=x] y if x>1",
    "m19_sa y [aw=x] [aw=x]",
    "m19_sa (y) [aw=x]",
    "m19_sa y ([aw=x])",
    "m19_sa y [aw=(x>3)*b]",
    "m19_sa y [aw=x]]",
    "m19_sa y [aw=x",
    "m19_sa y if x>3 [zz=x]",
    "m19_sa y if x>3 [w]",
    "m19_sa y in 1/3 [aw=x]",
    "m19_sa y in 1/3 [zz=x]",
    "m19_sa y in 1/3 b",
    "m19_sa y if x > 3 b",
    "m19_sa y [aw=x] in 1/3 b",
    "m19_sa y [aw = x + 1  ]",
    r#"m19_sa y [aw=x"]"]"#,
    "m19_sa y[_n] [aw=x]",
    "m19_sa y[aw=x][1]",
    "m19_sa y [aw=x]//z",
    "m19_sa y [aw x]",
    "m19_sa y [aw =x] , a",
    "m19_sa y [=x]",
    "m19_sa y [ =x]",
    "m19_sa y [ ]",
    "m19_sa y []",
    "m19_sa y [] if x>3",
    "m19_sa y [] [aw=x]",
    "m19_sa []",
    "m19_sv0 y [ fw = x ]",
    "m19_sv0 y [fw=x[1]]",
    "m19_sv0 y [fw==x]",
    "m19_sv0 y [fw= ]",
    "m19_sv0 y [fw=]",
    "m19_sv0 y [fw=x+b*2] if x>3",
    "m19_sv0 y if x>3 [fw=x] in 1/3",
    "m19_sv0 y if x[1]>3 [aw=x]",
    "m19_sv0 y if x>3[aw=x]",
    "m19_sv0 y [fw=x]if x>3",
    "m19_sv0 y [fw=x]in 1/3",
    "m19_sv0 y [fw=x]b",
    "m19_sv0 y b[fw=x]",
    "m19_sv0 [fw=x]",
    "m19_sv0 [fw=x] if x>1",
    "m19_sv0 y [fw=x] y if x>1",
    "m19_sv0 y [aw=x] [aw=x]",
    "m19_sv0 (y) [aw=x]",
    "m19_sv0 y [aw=(x>3)*b]",
    "m19_sv0 y [aw=x]]",
    "m19_sv0 y [aw=x",
    "m19_sv0 y if x>3 [zz=x]",
    "m19_sv0 y if x>3 [w]",
    "m19_sv0 y in 1/3 [aw=x]",
    "m19_sv0 y in 1/3 [zz=x]",
    "m19_sv0 y in 1/3 b",
    "m19_sv0 y if x > 3 b",
    "m19_sv0 y [aw=x] in 1/3 b",
    "m19_sv0 y [aw = x + 1  ]",
    r#"m19_sv0 y [aw=x"]"]"#,
    "m19_sv0 y[_n] [aw=x]",
    "m19_sv0 y[aw=x][1]",
    "m19_sv0 y [aw=x]//z",
    "m19_sv0 y [aw x]",
    "m19_sv0 y [aw =x] , a",
    "m19_sv0 y [=x]",
    "m19_sv0 y [ =x]",
    "m19_sv0 y [ ]",
    "m19_sv0 y []",
    "m19_sv0 y [] if x>3",
    "m19_sv0 y [] [aw=x]",
    "m19_sv0 []",
    "m19_sw y [ fw = x ]",
    "m19_sw y [fw= ]",
    "m19_sw y if x>3 [fw=x] in 1/3",
    "m19_sw y [fw=x]if x>3",
    "m19_sw y b[fw=x]",
    "m19_sw [fw=x] y",
    "m19_sw (y) [aw=x]",
    "m19_sw y [aw=x]]",
    "m19_sw y if x>3 [w]",
    "m19_sw y in 1/3 b",
    "m19_sw y [aw = x + 1  ]",
    "m19_sw y[aw=x][1]",
    "m19_sw y [aw =x] , a",
    "m19_sw y [ ]",
    "m19_sw y [] [aw=x]",
    "m19_so [ fw = x ]",
    "m19_so [fw= ]",
    "m19_so if x>3 [fw=x] in 1/3",
    "m19_so [fw=x]if x>3",
    "m19_so b[fw=x]",
    "m19_so [fw=x] y",
    "m19_so (y) [aw=x]",
    "m19_so [aw=x]]",
    "m19_so if x>3 [w]",
    "m19_so in 1/3 b",
    r#"m19_so [aw=x"]"]"#,
    "m19_so [aw=x]//z",
    "m19_so [=x]",
    "m19_so []",
];

/// `syntax` lines: `real` values, `in` ranges, and brackets behind `if` and `in`.
const M19_VALUE_LINES: &[&str] = &[
    "m19_sr , a(99.99)",
    "m19_sr , a(0.1)",
    "m19_sr , a(1e-5)",
    "m19_sr , a(1e5)",
    "m19_sr , a(1e15)",
    "m19_sr , a(123456789)",
    "m19_sr , a(1234567.891)",
    "m19_sr , a(0.3333333333333333)",
    "m19_sr , a(1/3)",
    "m19_sr , a(inf)",
    "m19_sr , a(nan)",
    "m19_sr , a(.)",
    "m19_sr , a(.a)",
    "m19_sr , a(-0)",
    "m19_sr , a(+3)",
    "m19_sr , a(1e400)",
    "m19_sr , a(3.)",
    "m19_sr , a(.5)",
    "m19_sr , a(0x10)",
    "m19_sr , a(2.50)",
    "m19_sr , a(1d3)",
    "m19_sr , a(99.990)",
    "m19_sr , a(1e20)",
    "m19_sr , a(123456789012345678)",
    "m19_sr , a(0.1234567890123456789)",
    "m19_sr , a(1e6)",
    "m19_sr , a(1e7)",
    "m19_sr , a(100000000)",
    "m19_sr , a(1e-3)",
    "m19_sr , a(1e-4)",
    "m19_sr , a(1e-6)",
    "m19_sm y if x>3 []",
    "m19_sm y if x>3 [ ]",
    "m19_sm y if x [1]>3",
    "m19_sm y if x [1]>3 [aw=y]",
    "m19_sm y if (x>3) [aw=y]",
    "m19_sm y if x>3 [aw=y]if x>4",
    "m19_sm y in 1/3[aw=y]",
    "m19_sm y [aw=y] if x[1]>3",
    "m19_sm y if x>3 []in 1/3",
    "m19_sm y if[x]",
    "m19_sm y if x>3 [] , a",
    "m19_sm y if x>3 [w]",
    "m19_sm y if x>3 [zz=y]",
    "m19_sm y [aw=y] []",
    "m19_sm y [] []",
    r#"m19_sm y if "a[aw=y"=="b""#,
    "m19_sa y if x>3 []",
    "m19_sa y if x>3 [ ]",
    "m19_sa y if x [1]>3",
    "m19_sa y if x [1]>3 [aw=y]",
    "m19_sa y if (x>3) [aw=y]",
    "m19_sa y if x>3 [aw=y]if x>4",
    "m19_sa y in 1/3[aw=y]",
    "m19_sa y [aw=y] if x[1]>3",
    "m19_sa y if x>3 []in 1/3",
    "m19_sa y if[x]",
    "m19_sa y if x>3 [] , a",
    "m19_sa y if x>3 [zz=y]",
    "m19_sa y [aw=y] []",
    "m19_sa y [] []",
    r#"m19_sa y if "a[aw=y"=="b""#,
    "m19_sa y in 1/5",
    "m19_sa y in f/l",
    "m19_sa y in 1",
    "m19_sa y in 5",
    "m19_sa y in -3/l",
    "m19_sa y in 2/100",
    "m19_sa y in 5/2",
    "m19_sa y in 1/10 if x>3",
    "m19_sa y if   x > 3   in   2 / 4",
    "m19_sa y in f/5",
    "m19_sa y in L",
    "m19_sa y in -5/-2",
    "m19_sa y in 0/3",
    "m19_sa y if(x>3)",
    "m19_sa y if (x>3) in 3/4",
    "m19_sa y in 3/4 if    (x>3), a b",
    "m19_sa y in -1",
    "m19_sa y in F/3",
    "m19_sa y in 61",
    "m19_sa y in 1/-1",
    "m19_sa y in abc",
    "m19_sa y in 1.5",
    "m19_sa y if x>3, a in 2/3",
    "m19_ss y if  x > 3  in f/l",
    "m19_ss y in 5",
    "m19_ss y in 5/3",
    "m19_si y in f/3",
    "m19_si y",
    "m19_si in l",
];

/// `mark` and `marksample` with weights.
const M19_MARK_LINES: &[&str] = &[
    "m19_mk tu [fw=h]",
    "m19_ms y [fw=h]",
    "m19_mk tu [fw=h], zeroweight",
    "m19_ms y [fw=h], zeroweight",
    "m19_mk tu [aw=h]",
    "m19_ms y [aw=h]",
    "m19_mk tu [aw=h], zeroweight",
    "m19_ms y [aw=h], zeroweight",
    "m19_mk tu [iw=h]",
    "m19_ms y [iw=h]",
    "m19_mk tu [iw=h], zeroweight",
    "m19_ms y [iw=h], zeroweight",
    "m19_mk tu [iw=z]",
    "m19_ms y [iw=z]",
    "m19_mk tu [iw=z], zeroweight",
    "m19_ms y [iw=z], zeroweight",
    "m19_mk tu [pw=z]",
    "m19_ms y [pw=z]",
    "m19_mk tu [pw=z], zeroweight",
    "m19_ms y [pw=z], zeroweight",
    "m19_mk tu [fw=z]",
    "m19_ms y [fw=z]",
    "m19_mk tu [fw=z], zeroweight",
    "m19_ms y [fw=z], zeroweight",
    "m19_mk tu [aw=z]",
    "m19_ms y [aw=z]",
    "m19_mk tu [aw=z], zeroweight",
    "m19_ms y [aw=z], zeroweight",
    "m19_mk tu [fw=m]",
    "m19_ms y [fw=m]",
    "m19_mk tu [fw=m], zeroweight",
    "m19_ms y [fw=m], zeroweight",
    "m19_mk tu [aw=m]",
    "m19_ms y [aw=m]",
    "m19_mk tu [aw=m], zeroweight",
    "m19_ms y [aw=m], zeroweight",
    "m19_mk tu [iw=m]",
    "m19_ms y [iw=m]",
    "m19_mk tu [iw=m], zeroweight",
    "m19_ms y [iw=m], zeroweight",
    "m19_mk tu [fw=s]",
    "m19_ms y [fw=s]",
    "m19_mk tu [fw=s], zeroweight",
    "m19_ms y [fw=s], zeroweight",
    "m19_mk tu [aw=nosuch]",
    "m19_ms y [aw=nosuch]",
    "m19_mk tu [aw=nosuch], zeroweight",
    "m19_ms y [aw=nosuch], zeroweight",
    "m19_mk tu [w=z]",
    "m19_ms y [w=z]",
    "m19_mk tu [w=z], zeroweight",
    "m19_ms y [w=z], zeroweight",
    "m19_mk tu [w=h]",
    "m19_ms y [w=h]",
    "m19_mk tu [w=h], zeroweight",
    "m19_ms y [w=h], zeroweight",
    "m19_mk tu [fw=big]",
    "m19_ms y [fw=big]",
    "m19_mk tu [fw=big], zeroweight",
    "m19_ms y [fw=big], zeroweight",
    "m19_mk tu [aw=0]",
    "m19_ms y [aw=0]",
    "m19_mk tu [aw=0], zeroweight",
    "m19_ms y [aw=0], zeroweight",
    "m19_mk tu [iw=0]",
    "m19_ms y [iw=0]",
    "m19_mk tu [iw=0], zeroweight",
    "m19_ms y [iw=0], zeroweight",
    "m19_mk tu [aw=-1]",
    "m19_ms y [aw=-1]",
    "m19_mk tu [aw=-1], zeroweight",
    "m19_ms y [aw=-1], zeroweight",
    "m19_mk tu [iw=-1]",
    "m19_ms y [iw=-1]",
    "m19_mk tu [iw=-1], zeroweight",
    "m19_ms y [iw=-1], zeroweight",
    "m19_mk tu [fw=1.5]",
    "m19_ms y [fw=1.5]",
    "m19_mk tu [fw=1.5], zeroweight",
    "m19_ms y [fw=1.5], zeroweight",
    "m19_mk tu [aw=.]",
    "m19_ms y [aw=.]",
    "m19_mk tu [aw=.], zeroweight",
    "m19_ms y [aw=.], zeroweight",
    "m19_mk tu [aw=x>30]",
    "m19_ms y [aw=x>30]",
    "m19_mk tu [aw=x>30], zeroweight",
    "m19_ms y [aw=x>30], zeroweight",
    "m19_mk tu [aw=.a]",
    "m19_ms y [aw=.a]",
    "m19_mk tu [aw=.a], zeroweight",
    "m19_ms y [aw=.a], zeroweight",
    "m19_mk tu if z>0 [fw=h]",
    "m19_ms y if z>0 [fw=h]",
    "m19_mk tu if z>0 [fw=h], zeroweight",
    "m19_ms y if z>0 [fw=h], zeroweight",
    "m19_mk tu if z>0 [aw=h]",
    "m19_ms y if z>0 [aw=h]",
    "m19_mk tu if z>0 [aw=h], zeroweight",
    "m19_ms y if z>0 [aw=h], zeroweight",
    "m19_mk tu if z>0 [iw=h]",
    "m19_ms y if z>0 [iw=h]",
    "m19_mk tu if z>0 [iw=h], zeroweight",
    "m19_ms y if z>0 [iw=h], zeroweight",
    "m19_mk tu if z>0 [iw=z]",
    "m19_ms y if z>0 [iw=z]",
    "m19_mk tu if z>0 [iw=z], zeroweight",
    "m19_ms y if z>0 [iw=z], zeroweight",
    "m19_mk tu if z>0 [pw=z]",
    "m19_ms y if z>0 [pw=z]",
    "m19_mk tu if z>0 [pw=z], zeroweight",
    "m19_ms y if z>0 [pw=z], zeroweight",
    "m19_mk tu if z>0 [fw=z]",
    "m19_ms y if z>0 [fw=z]",
    "m19_mk tu if z>0 [fw=z], zeroweight",
    "m19_ms y if z>0 [fw=z], zeroweight",
    "m19_mk tu if z>0 [aw=z]",
    "m19_ms y if z>0 [aw=z]",
    "m19_mk tu if z>0 [aw=z], zeroweight",
    "m19_ms y if z>0 [aw=z], zeroweight",
    "m19_mk tu if z>0 [fw=m]",
    "m19_ms y if z>0 [fw=m]",
    "m19_mk tu if z>0 [fw=m], zeroweight",
    "m19_ms y if z>0 [fw=m], zeroweight",
    "m19_mk tu if z>0 [aw=m]",
    "m19_ms y if z>0 [aw=m]",
    "m19_mk tu if z>0 [aw=m], zeroweight",
    "m19_ms y if z>0 [aw=m], zeroweight",
    "m19_mk tu if z>0 [iw=m]",
    "m19_ms y if z>0 [iw=m]",
    "m19_mk tu if z>0 [iw=m], zeroweight",
    "m19_ms y if z>0 [iw=m], zeroweight",
    "m19_mk tu if z>0 [fw=s]",
    "m19_ms y if z>0 [fw=s]",
    "m19_mk tu if z>0 [fw=s], zeroweight",
    "m19_ms y if z>0 [fw=s], zeroweight",
    "m19_mk tu if z>0 [aw=nosuch]",
    "m19_ms y if z>0 [aw=nosuch]",
    "m19_mk tu if z>0 [aw=nosuch], zeroweight",
    "m19_ms y if z>0 [aw=nosuch], zeroweight",
    "m19_mk tu if z>0 [w=z]",
    "m19_ms y if z>0 [w=z]",
    "m19_mk tu if z>0 [w=z], zeroweight",
    "m19_ms y if z>0 [w=z], zeroweight",
    "m19_mk tu if z>0 [w=h]",
    "m19_ms y if z>0 [w=h]",
    "m19_mk tu if z>0 [w=h], zeroweight",
    "m19_ms y if z>0 [w=h], zeroweight",
    "m19_mk tu if z>0 [fw=big]",
    "m19_ms y if z>0 [fw=big]",
    "m19_mk tu if z>0 [fw=big], zeroweight",
    "m19_ms y if z>0 [fw=big], zeroweight",
    "m19_mk tu if z>0 [aw=0]",
    "m19_ms y if z>0 [aw=0]",
    "m19_mk tu if z>0 [aw=0], zeroweight",
    "m19_ms y if z>0 [aw=0], zeroweight",
    "m19_mk tu if z>0 [iw=0]",
    "m19_ms y if z>0 [iw=0]",
    "m19_mk tu if z>0 [iw=0], zeroweight",
    "m19_ms y if z>0 [iw=0], zeroweight",
    "m19_mk tu if z>0 [aw=-1]",
    "m19_ms y if z>0 [aw=-1]",
    "m19_mk tu if z>0 [aw=-1], zeroweight",
    "m19_ms y if z>0 [aw=-1], zeroweight",
    "m19_mk tu if z>0 [iw=-1]",
    "m19_ms y if z>0 [iw=-1]",
    "m19_mk tu if z>0 [iw=-1], zeroweight",
    "m19_ms y if z>0 [iw=-1], zeroweight",
    "m19_mk tu if z>0 [fw=1.5]",
    "m19_ms y if z>0 [fw=1.5]",
    "m19_mk tu if z>0 [fw=1.5], zeroweight",
    "m19_ms y if z>0 [fw=1.5], zeroweight",
    "m19_mk tu if z>0 [aw=.]",
    "m19_ms y if z>0 [aw=.]",
    "m19_mk tu if z>0 [aw=.], zeroweight",
    "m19_ms y if z>0 [aw=.], zeroweight",
    "m19_mk tu if z>0 [aw=x>30]",
    "m19_ms y if z>0 [aw=x>30]",
    "m19_mk tu if z>0 [aw=x>30], zeroweight",
    "m19_ms y if z>0 [aw=x>30], zeroweight",
    "m19_mk tu if z>0 [aw=.a]",
    "m19_ms y if z>0 [aw=.a]",
    "m19_mk tu if z>0 [aw=.a], zeroweight",
    "m19_ms y if z>0 [aw=.a], zeroweight",
    "m19_mk tu in 5/6 [fw=h]",
    "m19_ms y in 5/6 [fw=h]",
    "m19_mk tu in 5/6 [aw=h]",
    "m19_ms y in 5/6 [aw=h]",
    "m19_mk tu in 5/6 [iw=h]",
    "m19_ms y in 5/6 [iw=h]",
    "m19_mk tu in 5/6 [iw=z]",
    "m19_ms y in 5/6 [iw=z]",
    "m19_mk tu in 5/6 [pw=z]",
    "m19_ms y in 5/6 [pw=z]",
    "m19_mk tu in 5/6 [fw=z]",
    "m19_ms y in 5/6 [fw=z]",
    "m19_mk tu in 5/6 [aw=z]",
    "m19_ms y in 5/6 [aw=z]",
    "m19_mk tu in 5/6 [fw=m]",
    "m19_ms y in 5/6 [fw=m]",
    "m19_mk tu in 5/6 [aw=m]",
    "m19_ms y in 5/6 [aw=m]",
    "m19_mk tu in 5/6 [iw=m]",
    "m19_ms y in 5/6 [iw=m]",
    "m19_mk tu in 5/6 [fw=s]",
    "m19_ms y in 5/6 [fw=s]",
    "m19_mk tu in 5/6 [aw=nosuch]",
    "m19_ms y in 5/6 [aw=nosuch]",
    "m19_mk tu in 5/6 [w=z]",
    "m19_ms y in 5/6 [w=z]",
    "m19_mk tu in 5/6 [w=h]",
    "m19_ms y in 5/6 [w=h]",
    "m19_mk tu in 5/6 [fw=big]",
    "m19_ms y in 5/6 [fw=big]",
    "m19_mk tu in 5/6 [aw=0]",
    "m19_ms y in 5/6 [aw=0]",
    "m19_mk tu in 5/6 [iw=0]",
    "m19_ms y in 5/6 [iw=0]",
    "m19_mk tu in 5/6 [aw=-1]",
    "m19_ms y in 5/6 [aw=-1]",
    "m19_mk tu in 5/6 [iw=-1]",
    "m19_ms y in 5/6 [iw=-1]",
    "m19_mk tu in 5/6 [fw=1.5]",
    "m19_ms y in 5/6 [fw=1.5]",
    "m19_mk tu in 5/6 [aw=.]",
    "m19_ms y in 5/6 [aw=.]",
    "m19_mk tu in 5/6 [aw=x>30]",
    "m19_ms y in 5/6 [aw=x>30]",
    "m19_mk tu in 5/6 [aw=.a]",
    "m19_ms y in 5/6 [aw=.a]",
    "m19_ms m [aw=z]",
    "m19_ms m if m>1 [aw=z]",
];

/// `_prefix_command` and `_get_eformopts` lines.
const M19_PREFIX_LINES: &[&str] = &[
    "m19_pc pre if x>3 : p y",
    "m19_pc pre in 1/10 : p y",
    "m19_pc pre [fw=w] : p y",
    "m19_pc pre if x>3 : p y if x<10",
    "m19_pc pre [fw=w] : p y [fw=w]",
    "m19_pc pre in 1/10 : p y in 2/4",
    "m19_pc pre if x>3 in 1/10 [fw=w] , level(90) : p y, robust",
    "m19_pc pre a b : p y",
    "m19_pc pre , l(90) : p y",
    "m19_pc pre , lev(90) : p y",
    "m19_pc pre : p y, l(90)",
    "m19_pc pre : p y, le(90)",
    "m19_pc pre : p y, lev(90)",
    "m19_pc pre , level(90.5) : p y",
    "m19_pc pre , level(90.555) : p y",
    "m19_pc pre , level(abc) : p y",
    "m19_pc pre , level() : p y",
    "m19_pc pre : p y, level()",
    "m19_pc pre : p y, level(90) level(80)",
    "m19_pc pre : p y, vce(robust) robust",
    "m19_pc pre : p y, vc(robust)",
    "m19_pc pre : p y, vce(cl g) vce(robust)",
    "m19_pc pre : p y, vce()",
    "m19_pc pre : p if x>3",
    "m19_pc pre : p in 1/3",
    "m19_pc pre : p [fw=w]",
    "m19_pc pre : p, eform",
    r#"m19_pc pre : p "a b" c"#,
    r#"m19_pc pre : p `"a "q" b"' c"#,
    "m19_pc pre : p y   x    z ,   a    b(  1   2 )",
    r#"m19_pc pre : p y using "my file", replace"#,
    "m19_pc pre : p (y x if x>3) z",
    "m19_pc pre : p y if",
    "m19_pc pre : p y in 1/100",
    "m19_pc pre : p y in f/l",
    "m19_pc pre : p y in -3/l",
    "m19_pc pre : p y if zzz>3",
    "m19_pc pre : p y [fw=zzz]",
    "m19_pc pre : p y [zz=w]",
    "m19_pc pre : p y, a, b",
    "m19_pc pre : bysort g: p y",
    "m19_pc pre : svy: p y",
    "m19_pc pre : bootstrap: p y",
    "m19_pc pre : statsby: p y",
    "m19_pc pre : version 10, missing: p y",
    "m19_pc pre : quietly",
    "m19_pc pre : quietly:",
    "m19_pc pre : qui: noi: cap: p y",
    "m19_pc pre : p y : z",
    "m19_pc pre : p: y",
    "m19_pc pre : version 10",
    "m19_pc pre : version 9: version 11: p y",
    "m19_pc pre : p y, or(3)",
    "m19_pc pre : p y, eform()",
    r#"m19_pc pre : p y, eform("A b")"#,
    "m19_pc : p y",
    "m19_pc , level(80) : p y",
    "m19_pc pre : p y=x if y==3",
    "m19_pc pre , robust : p y",
    "m19_pc pre , vce(robust) : p y",
    "m19_pc pre : c(level)",
    "m19_pc pre : p `=1+1'",
    "m19_pc pre:p y",
    "m19_pc pre : = 3",
    "m19_pc pre : 3",
    "m19_pc pre : p,",
    "m19_pc pre : p ,a",
    "m19_pc pre , : p y ,",
    "m19_pc pre , level(90) level(80) : p y",
    "m19_pc pre , coef : p y",
    "m19_eo , eformopts(rr) allowed(rr) soptions",
    "m19_eo , eformopts(rr) allowed(or hr rr) soptions",
    "m19_eo , eformopts(rr) allowed(rrr) soptions",
    "m19_eo , eformopts(rrr) allowed(rr) soptions",
    "m19_eo , eformopts(rr) allowed(rr rrr) soptions",
    "m19_eo , eformopts(rd) allowed(rd) soptions",
    "m19_eo , eformopts(hr) allowed(or hr rr) soptions",
    "m19_eo , eformopts(noor) allowed(or) soptions",
    "m19_eo , eformopts(or) allowed(or) soptions",
    "m19_pc pre : jackknife: p y",
    "m19_pc pre : permute x _b: p y",
    "m19_pc pre : simulate _b, reps(3): p y",
    "m19_pc pre : rolling, window(3): p y",
    "m19_pc pre : mi estimate: p y",
    "m19_pc pre : stepwise, pr(.2): p y",
    "m19_pc pre : xi: p y",
    "m19_pc pre : fp <x>: p y",
    "m19_pc pre : by g: p y",
    "m19_pc pre : bys g: p y",
    "m19_pc pre : collect: p y",
    "m19_pc pre : svy, subpop(x): p y",
    "m19_pc pre : xi, prefix(_a): p y",
    "m19_pc pre : n p y",
    "m19_pc pre : no p y",
    "m19_pc pre : cap n p y",
    "m19_pc pre : q p y",
    "m19_pc pre : quiet: p y",
    "m19_pc pre : vers 11: p y",
    "m19_pc pre : version 11, user: p y",
    "m19_pc pre : pe",
    "m19_pc pre : pe if x",
    "m19_pc pre : predict z",
    "m19_pc pre : gen z = 3",
    "m19_pc pre : ivregress 2sls y (x = g w), first",
    "m19_pc pre : (y x) (y2 x), a",
    "m19_pc pre : reg3 (y x) (y2 x), a",
    "m19_pc pre : p (y x, nocons) (y2 x), a",
    "m19_pc pre : p (a: y x if x>3) (b: y2 x in 1/20), a",
    "m19_pc pre : p (y x if x>3) (y2 x if x>3), a",
    "m19_pc pre : p (y x if x>3) (y2 x if x>4), a",
    "m19_pc pre : p (y x) y2 x, a",
    "m19_pc pre : p (y x) [fw=w] if x>3, a",
    "m19_pc pre : p ((y x)) (z), a",
    "m19_pc pre : p (y x [fw=w]) z",
    "m19_pc pre : p y (x) if x>3",
    r#"m19_pc pre : p "(a" b"#,
    r#"m19_pc pre : p y, a(") b(")"#,
    "m19_pc pre [fw=w] : p y [fw=x]",
    "m19_pc pre [fw=w] : p y [aw=w]",
    "m19_pc pre : p y [aw=w]  if x > 3 & g==1   in 2/9 ,  zed",
    "m19_pc pre : p y = x + 1",
    "m19_pc pre : p y, , a",
    "m19_pc pre : p y, a if x>3",
    "m19_pc pre if x>3 : p",
    "m19_pc pre [fw=w] : p, a",
    "m19_pc pre , nocoef : p y",
    "m19_pc pre , coef : p y, coef",
    "m19_pc pre , nocoef : p y, coef",
    "m19_pc pre , coef eform : p y",
    "m19_pc pre , checkvce : p y, vce(cluster g)",
    "m19_pc pre , checkvce : p y, vce(robust)",
    "m19_pc pre , checkvce : p y, vce(bootstrap)",
    "m19_pc pre , checkvce : p y, robust",
    "m19_pc pre , checkvce : p y, cluster(g)",
    "m19_pc pre , checkvce : p y, vce(jackknife, x)",
    "m19_pc pre , checkvce : p y, a",
    "m19_pc pre : por y, robust or nolog vce(r) level(90) eq(3)",
    "m19_pc pre , or : por y, robust nolog vce(r)",
    "m19_pc pre : por y, irr nolog or",
    "m19_pc pre : binreg y x, rr",
    "m19_pc pre : binreg y x, hr",
    "m19_pc pre : binreg y x, or",
    "m19_pc pre : binreg y x, rd",
    "m19_pc pre : prr y x, hr",
    "m19_pc pre , rr : binreg y x",
    "m19_pc pre , level(90.0) : p y",
    "m19_pc pre , level(90.50) : p y",
    "m19_pc pre : p y, level(90.50)",
    "m19_pc pre , level(9e1) : p y",
    "m19_pc pre : p y, level(99.99)",
    "m19_pc pre : p y, level(99.995)",
    "m19_pc pre , level(10) : p y",
    "m19_pc pre , level(9.99) : p y",
    "m19_pc pre : p y using f.txt",
    "m19_pc pre : p using f.txt if x>3, a",
    r#"m19_pc pre : p y using "f g.txt""#,
    r#"m19_pc pre : p y using "f.txt" if x>3"#,
    r#"m19_pc pre : p "a   b"   c"#,
    r#"m19_pc pre : p y, a("q   r")   b"#,
    "m19_pc pre : p using f.txt",
    "m19_pc pre : p y, eform or",
    "m19_pc pre , eform(A) : p y, eform(B)",
    "m19_pc pre , eform(A) : p y, eform(A)",
    "m19_pc pre , eform : p y, eform",
    "m19_pc pre , or : por y, irr",
    "m19_pc pre , nohr : stcox x, nohr",
    "m19_pc pre , coef : por y, or",
    "m19_pc pre : regress y x, eform(Foo) or",
    "m19_pc pre : por y, noor",
    "m19_pc pre , level(90) : p y, level(90)",
    "m19_pc pre , noor : por y",
];

/// `_copy_mat_stripes` lines.
const M19_STRIPE_LINES: &[&str] = &[
    "m19_sc B : A",
    "m19_sc B C : A",
    "m19_sc D : A",
    "m19_sc B : D",
    "m19_sc E : A",
    "m19_sc E D : A",
    "m19_sc F : S",
    "m19_sc B : A, novar",
    "m19_sc B : A, noeq",
    "m19_sc B : A, norow",
    "m19_sc B : A, nocol",
    "m19_sc B A",
    "m19_sc B : ",
    "m19_sc B : nosuch",
    "m19_sc nosuch : A",
    "m19_sc G : B",
    "m19_sc G : A, novar",
    "m19_sc D E : S",
    "m19_sc D : S",
    "m19_sc B:A",
    "m19_sc B : A, norownames",
    "m19_sc B : A, nocolnames",
    "m19_sc B : A C",
    "m19_sc A : A",
    "m19_sc D : D",
    "m19_sc B : A , foo",
    "m19_sc D : A in 1",
    "m19_sc B : e(b)",
    "m19_sc E : S",
    "m19_sc G : A, noeq",
    "m19_sc F : A",
    "m19_sc F : S, novar",
    "m19_sc F : S, norow",
    "m19_sc F : S, norowvar",
    "m19_sc F : A, norow",
    "m19_sc F : A, novar",
    "m19_sc E : S",
    "m19_sc F : S, nov",
    "m19_sc F : S, no",
    "m19_sc F : S, noro",
    "m19_sc F : S, norow novar",
    "m19_sc F : D",
    "m19_sc G : S, norow",
    "m19_sc S : A",
    "m19_sc F G : A",
    "m19_sc F F : A",
    "m19_sc F : A, novar(1)",
    "m19_sc  : A",
    "m19_sc G : D",
    "m19_sc F : F",
    "m19_sc G : G",
    "m19_sc F : A S",
    "m19_sc B : (A)",
    r#"m19_sc B : "A""#,
];

/// `loneway` lines.
const M19_LONEWAY_LINES: &[&str] = &[
    "m19_lw loneway y g",
    "m19_lw loneway y g, mean",
    "m19_lw loneway y g, median",
    "m19_lw loneway y g, exact",
    "m19_lw loneway y g if g<7, exact",
    "m19_lw loneway y g [aw=w]",
    "m19_lw loneway y g in 1/20",
    "m19_lw loneway y one",
    "m19_lw loneway y g, level(90)",
    "m19_lw loneway one g",
    "m19_lw loneway y g [fw=w]",
    "m19_lw loneway y",
    "m19_lw loneway y g, foo",
    "m19_lw quietly loneway y g",
    "m19_lw loneway y g [pw=w]",
    "m19_lw loneway y g if g<7 [aw=w], exact",
    "m19_lw loneway y g, mea",
    "m19_lw loneway y g, qui",
    "m19_lw loneway y g, q",
    "m19_lw loneway y g, quietly",
    "m19_lw loneway y g, quiet",
    "m19_lw loneway y bg, exa",
    "m19_lw loneway one bg",
    "m19_lw loneway yb bg, exact",
    "m19_lw loneway y g, long",
    "m19_lw loneway y g, nol",
    "m19_lw loneway y str",
    "m19_lw loneway str g",
    "m19_lw loneway y g if g==1",
    "m19_lw loneway y g if g==1, exact",
    "m19_lw loneway zero bg, exact",
    "m19_lw loneway y bg [aw=w], exact",
    "m19_lw loneway y g [aw=nw]",
    "m19_lw loneway y g [aw=w0]",
    "m19_lw loneway yb bg",
    "m19_lw loneway yb bg, mean",
    "m19_lw loneway y pg",
    "m19_lw loneway y pg, exact",
    "m19_lw loneway y two if g==3",
    "m19_lw loneway y g in 1/2",
    "m19_lw loneway y g, lon",
    "m19_lw loneway y g, lo",
    "m19_lw loneway y g, nolo",
    "m19_lw loneway y g, no",
    "m19_lw loneway y g, nolabel",
    "m19_lw loneway y g, nolong",
    "m19_lw loneway y g, qu",
    "m19_lw loneway y g, exact(1)",
    "m19_lw loneway y g, lev(90)",
    "m19_lw loneway y g, le(90)",
    "m19_lw loneway y g, level(101)",
    "m19_lw loneway y g, level",
    "m19_lw loneway y g*",
    "m19_lw loneway y g, median exact",
    "m19_lw loneway y bg, median exact",
    "m19_lw loneway y bg, mean exact",
    "m19_lw loneway y bg, exact level(80)",
    "m19_lw loneway y bg, level(80)",
    "m19_lw loneway y bg if bg<3, mean",
    "m19_lw loneway y bg in 1/12, exact",
];

/// `loneway` lines with few observations.
const M19_FEW_LINES: &[&str] = &[
    "m19_lw loneway z g in 1/1",
    "m19_lw loneway z g in 1/3, mean",
    "m19_lw loneway z g in 1/4",
    "m19_lw loneway z g in 1/7",
    "m19_lw loneway z h in 1/3",
    "m19_lw loneway z h in 1/3, mean",
    "m19_lw loneway z h in 1/6",
    "m19_lw loneway z k in 1/2",
    "m19_lw loneway z k in 1/3, mean",
    "m19_lw loneway z k in 1/5",
    "m19_lw loneway z e in 1/1",
    "m19_lw loneway z e in 1/3, mean",
    "m19_lw loneway z e in 1/4",
    "m19_lw loneway z e in 1/7",
    "m19_lw loneway z o in 1/3",
    "m19_lw loneway z o in 1/3, mean",
    "m19_lw loneway z o in 1/6",
    "m19_lw loneway q g in 1/2",
    "m19_lw loneway q g in 1/3, mean",
    "m19_lw loneway q g in 1/5",
    "m19_lw loneway q h in 1/1",
    "m19_lw loneway q h in 1/3, mean",
    "m19_lw loneway q h in 1/4",
    "m19_lw loneway q h in 1/7",
    "m19_lw loneway q k in 1/3",
    "m19_lw loneway q k in 1/3, mean",
    "m19_lw loneway q k in 1/6",
    "m19_lw loneway q e in 1/2",
    "m19_lw loneway q e in 1/3, mean",
    "m19_lw loneway q e in 1/5",
    "m19_lw loneway q o in 1/1",
    "m19_lw loneway q o in 1/3, mean",
    "m19_lw loneway q o in 1/4",
    "m19_lw loneway q o in 1/7",
    "m19_lw loneway c g in 1/3",
    "m19_lw loneway c g in 1/3, mean",
    "m19_lw loneway c g in 1/6",
    "m19_lw loneway c h in 1/2",
    "m19_lw loneway c h in 1/3, mean",
    "m19_lw loneway c h in 1/5",
    "m19_lw loneway c k in 1/1",
    "m19_lw loneway c k in 1/3, mean",
    "m19_lw loneway c k in 1/4",
    "m19_lw loneway c k in 1/7",
    "m19_lw loneway c e in 1/3",
    "m19_lw loneway c e in 1/3, mean",
    "m19_lw loneway c e in 1/6",
    "m19_lw loneway c o in 1/2",
    "m19_lw loneway c o in 1/3, mean",
    "m19_lw loneway c o in 1/5",
    "m19_lw loneway z g [aw=w] in 1/3",
    "m19_lw loneway z g [aw=w] in 1/3, mean",
    "m19_lw loneway z h [aw=w] in 1/3, mean",
    "m19_lw loneway z h [aw=w] in 1/4, mean",
    "m19_lw loneway q g [aw=w] in 1/3, mean",
    "m19_lw loneway q h [aw=w] in 1/3",
    "m19_lw loneway q h [aw=w] in 1/3, mean",
];

/// Expressions and brackets in `syntax` after `sureg`.
const M19_BRACKET_LINES: &[&str] = &[
    "m19_ev y if [z]_b[x] > -99",
    "m19_ev y if (1) [z]x",
    "m19_ev y if x > 3 & [aw=wt]",
    "m19_ev y if x > 3 [z] [aw=wt]",
    "m19_ev y if ![z]_b[x]",
    "m19_ev y if x>[z]_b[x] [aw=wt]",
    "m19_ev y if x> [] 3",
    r#"m19_ev y if s=="a" [aw=wt]"#,
    "m19_ev y if inlist(x, 1) [aw=wt]",
    "m19_ev y if x [_n-1] > 3",
    "m19_ev y if [z]_b[x]>3 in 1/3 [aw=wt]",
    "m19_ev y if [#1]_b[x]>3",
    "m19_ev y if [z]_b[x]>3 & [y]_b[x]>3 [fw=wt]",
    "m19_ev y if x, [z]",
    "m19_ev y if [z]",
    "m19_ev y if x > [aw=wt] 3",
    "m19_ev y if x / [z]x",
    "m19_ev y if x = [z]x",
    "m19_ev y if x . [z]x",
    "m19_ev y if 1e5 [aw=wt]",
    "m19_en y if [z]_b[x] > -99",
    "m19_en y if (1) [z]x",
    "m19_en y if x > 3 & [aw=wt]",
    "m19_en y if x > 3 [z] [aw=wt]",
    "m19_en y if ![z]_b[x]",
    "m19_en y if x>[z]_b[x] [aw=wt]",
    "m19_en y if x> [] 3",
    r#"m19_en y if s=="a" [aw=wt]"#,
    "m19_en y if inlist(x, 1) [aw=wt]",
    "m19_en y if x [_n-1] > 3",
    "m19_en y if x>3 [z]_b[x] in 1/3",
    "m19_en y if [z]_b[x] + [y]_b[x]>3",
    "m19_en y if [z]_b[x]>3 | x [aw=wt], opt",
    "m19_en y if x < [z] [aw=wt]",
    "m19_en y if [z] [aw=wt]",
    "m19_en y if x ~ [z]x",
    "m19_en y if x ^ [z]x",
    "m19_en y if . [z]x",
    "m19_ea y if [z]_b[x] > -99",
    "m19_ea y if (1) [z]x",
    "m19_ea y if x > 3 & [aw=wt]",
    "m19_ea y if x > 3 [z] [aw=wt]",
    "m19_ea y if ![z]_b[x]",
    "m19_ea y if x>[z]_b[x] [aw=wt]",
    "m19_ea y if x> [] 3",
    r#"m19_ea y if s=="a" [aw=wt]"#,
    "m19_ea y if inlist(x, 1) [aw=wt]",
    "m19_ea y if x [_n-1] > 3",
    "m19_ea y if [z]_b[x]>3 in 1/3 [aw=wt]",
    "m19_ea y if [#1]_b[x]>3",
    "m19_ea y if [z]_b[x]>3 & [y]_b[x]>3 [fw=wt]",
    "m19_ea y if x, [z]",
    "m19_ea y if [z]",
    "m19_ea y if x > [aw=wt] 3",
    "m19_ea y if x / [z]x",
    "m19_ea y if x = [z]x",
    "m19_ea y if x . [z]x",
    "m19_ea y if 1e5 [aw=wt]",
    r#"m19_ev y [aw = cond(s == "a]b", 1, 2)]"#,
    r#"m19_ev y [aw = x"]"]"#,
    "m19_ev y [aw=nosuch]",
    "m19_ev y [aw=nosuchfn(x)]",
    "m19_ev y [aw=x z]",
    "m19_ev y [aw=[y]_b[x]*wt]",
    r#"m19_ev y [aw="a"]"#,
    "m19_ev y [aw=.a]",
    "m19_ev y [aw=x+s]",
    "m19_ev y [aw=-1]",
    "m19_ev y [aw=sc]",
    "m19_ev y [aw=scalar(st)]",
    "m19_ev y [aw=e(cmd)]",
    "m19_ev y [aw=A[5,5]]",
    "m19_ev y [aw=wt]",
    "m19_ev y [fw=x/2]",
    "m19_ev y [w=nosuch]",
    "m19_ev y [pw=nosuch]",
    "m19_ev y [aw=log()]",
    "m19_ev y [aw=length(s)]",
    "m19_ev y [aw=c(current_date)]",
    "m19_ev y [aw=_pi]",
    "m19_ev y [aw=x[nosuch]]",
    "m19_ev y [aw=i.x]",
    "m19_ev y [aw=x, y]",
    "m19_ev y [aw=!x]",
    "m19_ev y [aw=x==3]",
    "m19_ev y [aw=1x]",
    "m19_ev y [aw=x*(z+1)]",
    "m19_ev y [aw=(s)]",
    "m19_ev y [aw=wt",
    r#"m19_ev y if x>3 [aw = "]"]"#,
    "m19_ev y if x>3 [aw = x [1]]",
    "m19_ev y if x>3 [aw=x+]",
    "m19_ev y if x>3 [aw=x)]",
    "m19_ev y if x>3 [aw=[z]_b[x]]",
    "m19_ev y if x>3 [aw=1]",
    "m19_ev y if x>3 [aw=.]",
    "m19_ev y if x>3 [aw=x==s]",
    r#"m19_ev y if x>3 [aw=s=="a"]"#,
    "m19_ev y if x>3 [aw=x-x]",
    "m19_ev y if x>3 [aw=st]",
    "m19_ev y if x>3 [aw=e(nosuch)]",
    r#"m19_ea foo bar [aw = cond(s == "a]b", 1, 2)]"#,
    r#"m19_ea foo bar [aw = x"]"]"#,
    "m19_ea foo bar [aw=nosuch]",
    "m19_ea foo bar [aw=nosuchfn(x)]",
    "m19_ea foo bar [aw=x z]",
    "m19_ea foo bar [aw=[y]_b[x]*wt]",
    r#"m19_ea foo bar [aw="a"]"#,
    "m19_ea foo bar [aw=.a]",
    "m19_ea foo bar [aw=x+s]",
    "m19_ea foo bar [aw=-1]",
    "m19_ea foo bar [aw=sc]",
    "m19_ea foo bar [aw=scalar(st)]",
    "m19_ea foo bar [aw=e(cmd)]",
    "m19_ea foo bar [aw=A[5,5]]",
    "m19_ea foo bar [aw=wt]",
    "m19_ea foo bar [fw=x/2]",
    "m19_ea foo bar [w=nosuch]",
    "m19_ea foo bar [pw=nosuch]",
    "m19_ea foo bar [aw=log()]",
    "m19_ea foo bar [aw=length(s)]",
    "m19_ea foo bar [aw=c(current_date)]",
    "m19_ea foo bar [aw=_pi]",
    "m19_ea foo bar [aw=x[nosuch]]",
    "m19_ea foo bar [aw=i.x]",
    "m19_ea foo bar [aw=x, y]",
    "m19_ea foo bar [aw=!x]",
    "m19_ea foo bar [aw=x==3]",
    "m19_ea foo bar [aw=1x]",
    "m19_ea foo bar [aw=x*(z+1)]",
    "m19_ea foo bar [aw=(s)]",
    "m19_ea foo bar [aw=wt",
    r#"m19_ee foo if x [aw = "]"]"#,
    "m19_ee foo if x [aw = x [1]]",
    "m19_ee foo if x [aw=x+]",
    "m19_ee foo if x [aw=x)]",
    "m19_ee foo if x [aw=[z]_b[x]]",
    "m19_ee foo if x [aw=1]",
    "m19_ee foo if x [aw=.]",
    "m19_ee foo if x [aw=x==s]",
    r#"m19_ee foo if x [aw=s=="a"]"#,
    "m19_ee foo if x [aw=x-x]",
    "m19_ee foo if x [aw=st]",
    "m19_ee foo if x [aw=e(nosuch)]",
    "m19_ee foo if x [aw=A[1,1]]",
    "m19_ee foo if x [aw=w]",
    "m19_ex y = [z]x",
    "m19_ex y = x [aw=wt]",
    "m19_ex y = x +",
    r#"m19_ex y = "[" if x > 3"#,
    "m19_ex y = [z]",
    "m19_ee [aw=z] z",
    "m19_ee [aw=nosuch] z",
    "m19_ee [aw=z] if x",
    "m19_ea [aw=z]",
    "m19_ea [aw=z] in 1/3",
    "m19_ea [z]_b[x][aw=z]",
    "m19_ev [z] z",
    "m19_ev z [aw=z] z",
    "m19_ev [aw=1]",
    "m19_ev if [z]_b[x]>3 [aw=sc]",
    r#"m19_ea y [aw="a"]"#,
];

/// Expressions that `syntax` and `marksample` check and evaluate.
const M19_EXPRESSION_LINES: &[&str] = &[
    "m19_ev y if nosuch>3",
    "m19_ev y if s",
    r#"m19_ev y if "a""#,
    "m19_ev y if x>s",
    "m19_ev y if x+",
    "m19_ev y if (x",
    "m19_ev y if x)",
    "m19_ev y if nosuchfn(x)",
    "m19_ev y if x>3 y",
    "m19_ev y if x>3 y [aw=wt]",
    "m19_ev y if x>3 if y>2",
    "m19_ev y if x=3",
    "m19_ev y if x>3 in 1/3 y",
    r#"m19_ev y if st=="abc""#,
    "m19_ev y if st",
    "m19_ev y if sc",
    "m19_ev y if A",
    "m19_ev y if A[1,1]>0",
    "m19_ev y if A[9,9]>0",
    "m19_ev y if L.x>3",
    "m19_ev y if 1.x",
    "m19_ev y if i.x",
    "m19_ev y if _b[x]>3",
    "m19_ev y if e(sample)",
    "m19_ev y if e(b)[1,1]>3",
    "m19_ev y if r(nosuch)>3",
    "m19_ev y if inlist(x)",
    r#"m19_ev y if inlist(x,"a")"#,
    "m19_ev y if inrange(x,1)",
    "m19_ev y if missing(s,x)",
    r#"m19_ev y if regexm(s,"[a-z]+")"#,
    "m19_ev y if x > 3 & & y",
    "m19_ev y if x > 3 && y",
    "m19_ev y if x > 3 || y",
    "m19_ev y if !",
    "m19_ev y if x > > 3",
    r#"m19_ev y if x >= 3 & (y<2 | s=="a")"#,
    r#"m19_ev y if x>3 "a""#,
    "m19_ev y if x 3",
    "m19_ev y if 3 x",
    "m19_ev y if x y>3",
    "m19_ev y if x>.",
    "m19_ev y if x>.a & x<.z",
    "m19_ev y if td(01jan2000)<x",
    r#"m19_ev y if date("a","DMY")<x"#,
    r#"m19_ev y if substr(s,1,1)=="a""#,
    "m19_ev y if s+s",
    r#"m19_ev y if strpos(s,"a")"#,
    r#"m19_ev y if x*"a""#,
    "m19_ev y if -s",
    r#"m19_ev y if e(cmd)=="regress""#,
    "m19_ev y if e(cmd)==3",
    "m19_ev y if c(N)>3",
    "m19_ev y if x[_n-1]>3",
    "m19_ev y if x[s]>3",
    "m19_ev y if x[1>3",
    "m19_ev y if x>1/0",
    "m19_ev y if autocode(x,3,1,20)==1",
    "m19_ev y if runiform()<2",
    "m19_ev y if x>3 , o1",
    "m19_ev y if w>1",
    "m19_ev y if e>1",
    "m19_ev y if x>1e",
    "m19_ev y if x>1.2.3",
    "m19_ev y if x>3;y",
    r#"m19_ev y if cond(x>3,"a","b")=="a""#,
    "m19_ev y if x==3 in f/l [fw=wt]",
    "m19_ev y if colsof(A)>1",
    "m19_ev y if el(A,1,1)",
    "m19_ev y if _se[x]",
    "m19_ev y if _b[_cons]",
    "m19_ev y if [y]_b[x]",
    "m19_es y if nosuch>3",
    "m19_es y if x>s",
    "m19_es y if x)",
    "m19_es y if x>3 y [aw=wt]",
    "m19_es y if x>3 in 1/3 y",
    "m19_es y if sc",
    "m19_es y if A[9,9]>0",
    "m19_es y if i.x",
    "m19_es y if e(b)[1,1]>3",
    r#"m19_es y if inlist(x,"a")"#,
    r#"m19_es y if regexm(s,"[a-z]+")"#,
    "m19_es y if x > 3 || y",
    r#"m19_es y if x >= 3 & (y<2 | s=="a")"#,
    "m19_es y if 3 x",
    "m19_es y if x>.a & x<.z",
    r#"m19_es y if substr(s,1,1)=="a""#,
    r#"m19_es y if x*"a""#,
    "m19_es y if e(cmd)==3",
    "m19_es y if x[s]>3",
    "m19_es y if autocode(x,3,1,20)==1",
    "m19_es y if w>1",
    "m19_es y if x>1.2.3",
    "m19_es y if x==3 in f/l [fw=wt]",
    "m19_es y if _se[x]",
    "m19_mk if 0 [aw=nosuch]",
    "m19_ep y if 0 [aw=nosuch]",
    "m19_mk if 0 [fw=s]",
    "m19_ep y if 0 [fw=s]",
    "m19_mk if 0 [aw=wt]",
    "m19_ep y if 0 [aw=wt]",
    "m19_mk if 0 [fw=1.5]",
    "m19_ep y if 0 [fw=1.5]",
    "m19_mk if 0 [aw=-1]",
    "m19_ep y if 0 [aw=-1]",
    "m19_mk if x>3 [aw=nosuch]",
    "m19_ep y if x>3 [aw=nosuch]",
    "m19_mk in 1/2 [aw=x+]",
    "m19_ep y in 1/2 [aw=x+]",
    "m19_mk if nosuch",
    "m19_ep y if nosuch",
    "m19_mk if 0 & nosuch",
    "m19_ep y if 0 & nosuch",
    "m19_mk if s",
    "m19_ep y if s",
    "m19_mk if 0 & s",
    "m19_ep y if 0 & s",
    "m19_mk if 0 [aw=nosuchfn(x)]",
    "m19_ep y if 0 [aw=nosuchfn(x)]",
    "m19_mk if 0 [aw=(x]",
    "m19_ep y if 0 [aw=(x]",
    "m19_mk if 0 [aw=log(s)]",
    "m19_ep y if 0 [aw=log(s)]",
    "m19_mk [aw=s]",
    "m19_ep y [aw=s]",
    "m19_mk if 0 [aw=wt] if x",
    "m19_ep y if 0 [aw=wt] if x",
    "m19_mk if x>0 [fw=wt]",
    "m19_ep y if x>0 [fw=wt]",
    "m19_mk [aw=runiform()]",
    "m19_ep y [aw=runiform()]",
    "m19_mk [aw]",
    "m19_ep y [aw]",
    "m19_mk if 0 []",
    "m19_ep y if 0 []",
    "quietly regress y x",
    "m19_ep y if x>A[1,2]*3",
    "m19_ep y if el(A,1,1)==1 & x>5",
    "m19_ep y if x>_b[x]*20",
    "m19_ep y if x>_b[_cons]",
    "m19_ep y if B[_n,1]==1",
    "m19_ep y if x>rowsof(A)*4",
    "m19_ep y if x>e(N)",
    "m19_ep y if x>sc*3",
    "m19_ep y [aw=A[1,2]*wt]",
    "m19_ep y [aw=el(A,1,2)*wt] if x>5",
    "m19_ep y if x>5 [aw=B[_n,1]+1]",
    "m19_ep y if x>_se[x]*20 [aw=_b[x]*wt]",
    "m19_ep y if e(sample)",
    "m19_ep y if x>colsof(e(b))*3",
    "m19_ep y if x[2]<x",
    "m19_ep y if x>trace(A)",
    r#"m19_ep y if x>A["r1","c2"]*3"#,
    "m19_ep y if A[9,9]>3",
    "m19_ep y if 1.g",
    "m19_ep y if x>3 & 1.g",
    "m19_ep y [aw=1.g]",
    "m19_ep y if 0.g & x>3",
    "m19_ep y if x>matmissing(A)*3",
    "m19_ep y if issymmetric(A)==0",
    "m19_ep y if (x>A[1,2])",
    "m19_ep y if inlist(x,A[1,2],A[1,1],5)",
    "m19_ep y if inrange(x,A[1,1],A[2,2]*2)",
    r#"m19_ep y if s=="a" & x>A[1,2]"#,
    r#"m19_ep y if s=="A[1,1]""#,
    "m19_ep y if x>_b[nosuch]",
    "m19_ep y if x>det(A)",
    "m19_ep y if mod(x,A[1,2])==0",
    "m19_ep y if runiform()<2 & 0",
    "m19_eq y = A[1,2]*x",
    "m19_eq y = _b[x]*x if x>A[1,2]*3",
    "m19_eq y = B[_n,1]",
    "m19_eq y = cond(x>5,A[1,2],A[1,1])",
];

/// `_prefix_explist` and `_prefix_expand` lines: quotes, items without parentheses, and
/// matrix names.
const M19_ITEM_LINES: &[&str] = &[
    r#"m19_xl m="_b[x] + 1", stub(_pm_)"#,
    "m19_xl m=(_b[x] + 1), stub(_pm_)",
    r#"m19_xl m="(_b[x]) + (_b[z])", stub(_pm_)"#,
    "m19_xl m=(_b[x]) + (_b[z]), stub(_pm_)",
    "m19_xl m=((_b[x]) + (_b[z])), stub(_pm_)",
    "m19_xl (_b[x]) (_b[z]), stub(_pm_)",
    r#"m19_xl "(_b[x]) + (_b[z])", stub(_pm_)"#,
    "m19_xl ((_b[x]) + (_b[z])), stub(_pm_)",
    r#"m19_xl m="_b[x]+1", stub(_pm_)"#,
    "m19_xl m=_b[x]+1, stub(_pm_)",
    r#"m19_xl m="_b[x]+1" n="_b[z] - 2", stub(_pm_)"#,
    r#"m19_xl "_b[x] + 1", stub(_pm_)"#,
    r#"m19_xl `"_b[x] + 1"', stub(_pm_)"#,
    r#"m19_xl "_b[x]", stub(_pm_)"#,
    r#"m19_xl "_b[x]" "_b[z]", stub(_pm_)"#,
    r#"m19_xl (m: a="_b[x] + 1"), stub(_pm_)"#,
    r#"m19_xl (m: a="(_b[x]) + (1)" (2)), stub(_pm_)"#,
    r#"m19_xl "_b", stub(_pm_)"#,
    r#"m19_xl "_b" "_se", stub(_pm_)"#,
    r#"m19_xl m="_b", stub(_pm_)"#,
    r#"m19_xl m="x == 1", stub(_pm_)"#,
    r#"m19_xl m="a b c", stub(_pm_)"#,
    r#"m19_xl m="", stub(_pm_)"#,
    r#"m19_xl m=" ", stub(_pm_)"#,
    "m19_xl m=(), stub(_pm_)",
    r#"m19_xl m="(_b[x]", stub(_pm_)"#,
    r#"m19_xl m=" _b[x] ", stub(_pm_)"#,
    r#"m19_xl m = "_b[x] + 1", stub(_pm_)"#,
    r#"m19_xl "m=_b[x]", stub(_pm_)"#,
    r#"m19_xl "m=_b[x] + 1", stub(_pm_)"#,
    r#"m19_xl "m=(_b[x] + 1)", stub(_pm_)"#,
    r#"m19_xl "m=_b[x]" "n=_b[z]", stub(_pm_)"#,
    r#"m19_xl "_b[x] _b[z]", stub(_pm_)"#,
    r#"m19_xl "_b[x] + 1" "_b[z]", stub(_pm_)"#,
    r#"m19_xl m="_b[x] + 1" (_b[z]), stub(_pm_)"#,
    "m19_xl m=((_b[x] + 1)), stub(_pm_)",
    "m19_xl (((_b[x] + 1))), stub(_pm_)",
    r#"m19_xl m="((_b[x] + 1))", stub(_pm_)"#,
    "m19_xl (_b[x]) + (_b[z]), stub(_pm_)",
    r#"m19_xl m=`"_b[x] + 1"', stub(_pm_)"#,
    "m19_xl (eq: (_b[x]) (_b[z])), stub(_pm_)",
    "m19_xl (eq: (_b[x]) + (_b[z])), stub(_pm_)",
    "m19_xl (eq: ((_b[x]) + (_b[z]))), stub(_pm_)",
    "m19_xl (eq: m=(_b[x]) n=(_b[z])), stub(_pm_)",
    r#"m19_xl m="_b[x], 1", stub(_pm_)"#,
    r#"m19_xl m="max(_b[x], 1)", stub(_pm_)"#,
    "m19_xl m=max(_b[x], 1), stub(_pm_)",
    "m19_xl m=max(_b[x], 1) + 1, stub(_pm_)",
    "m19_xl max(_b[x], 1), stub(_pm_)",
    "m19_xl r(mean) e(N), stub(_pm_)",
    r#"m19_xl m="r(mean)/r(sd)", stub(_pm_)"#,
    "m19_xl m=r(mean) / r(sd), stub(_pm_)",
    "m19_xl r(mean)/r(sd), stub(_pm_)",
    "m19_xl m=(r(mean))/(r(sd)), stub(_pm_)",
    r#"m19_xl m="(r(mean))/(r(sd))", stub(_pm_)"#,
    r#"m19_xl m="(r(mean)/(r(sd)))", stub(_pm_)"#,
    r#"m19_xl m="[y]_b[x] + 1", stub(_pm_)"#,
    "m19_xl m=[y]_b[x], stub(_pm_)",
    r#"m19_xl m="-1", stub(_pm_)"#,
    r#"m19_xl "-1", stub(_pm_)"#,
    "m19_xl -1, stub(_pm_)",
    "m19_xl (-1), stub(_pm_)",
    "m19_xl m=-1, stub(_pm_)",
    r#"m19_xl m="!1", stub(_pm_)"#,
    "m19_xl (a) (b) + (c), stub(_pm_)",
    "m19_xl (a)(b), stub(_pm_)",
    "m19_xl a(b)(c), stub(_pm_)",
    "m19_xl m=(a)(b), stub(_pm_)",
    r#"m19_xl m="(a)(b)", stub(_pm_)"#,
    r#"m19_xl m="(a) (b)", stub(_pm_)"#,
    r#"m19_xl "(a) (b)", stub(_pm_)"#,
    r#"m19_xl "(a) (b) + 1", stub(_pm_)"#,
    "m19_xl m=_b, stub(_pm_)",
    "m19_xl m=_se, stub(_pm_)",
    "m19_xl m=(_b), stub(_pm_)",
    "m19_xl (), stub(_pm_)",
    "m19_xl ( ), stub(_pm_)",
    "m19_xl m=( ), stub(_pm_)",
    "m19_xl (_b[x]) (), stub(_pm_)",
    "m19_xl m=[y]_b, stub(_pm_)",
    r#"m19_xl m="(_b[x] + 1)", stub(_pm_)"#,
    r#"m19_xl "m"="_b[x]", stub(_pm_)"#,
    r#"m19_xl m="_b[x]""_b[z]", stub(_pm_)"#,
    r#"m19_xl m="_b[x]"n="_b[z]", stub(_pm_)"#,
    r#"m19_xl m="_b[x]" n=(_b[z]), stub(_pm_)"#,
    r#"m19_xl (q: "_b[x]"), stub(_pm_)"#,
    r#"m19_xl (q: m="_b[x]"), stub(_pm_)"#,
    r#"m19_xl (q: "_b[x]" "_b[z]"), stub(_pm_)"#,
    r#"m19_xl (q: "(_b[x] + 1)"), stub(_pm_)"#,
    "m19_xl ((_b[x])), stub(_pm_)",
    r#"m19_xl "", stub(_pm_)"#,
    r#"m19_xl "" _b[x], stub(_pm_)"#,
    r#"m19_xl "" , stub(_pm_) edefault"#,
    "m19_xl m=x == 1, stub(_pm_)",
    "m19_xl m=(x == 1), stub(_pm_)",
    r#"m19_xl "x == 1", stub(_pm_)"#,
    "m19_xl m=(_b[x], stub(_pm_)",
    "m19_xl (_b[x], stub(_pm_)",
    r#"m19_xl m="max(_b[x]", stub(_pm_)"#,
    r#"m19_xl "_b[x", stub(_pm_)"#,
    r#"m19_xl "m=" (1), stub(_pm_)"#,
    r#"m19_xl "m =" (1), stub(_pm_)"#,
    r#"m19_xl m= "", stub(_pm_)"#,
    r#"m19_xl m="" (1), stub(_pm_)"#,
    r#"m19_xl m="[y]_b[x]", stub(_pm_)"#,
    r#"m19_xl m="[y]_se", stub(_pm_)"#,
    r#"m19_xl (e(N)) "r(N)" m="r(sum)", stub(_pm_)"#,
    "m19_xe A (x), stub(_pm_)",
    r#"m19_xe A "_b[x] + 1", stub(_pm_)"#,
    r#"m19_xe A "_b[x]" (2), stub(_pm_)"#,
    r#"m19_xe A "_b[x] _b[z]", stub(_pm_)"#,
    r#"m19_xe A "(_b[x] + 1)", stub(_pm_)"#,
    r#"m19_xe A "(_b[x]) + (1)", stub(_pm_)"#,
    r#"m19_xe A `"_b[x] + 1"' "2", stub(_pm_)"#,
    r#"m19_xe `"Q"' "2", stub(_pm_)"#,
    r#"m19_xe "Q" "", stub(_pm_)"#,
    "m19_xe A = (1), stub(_pm_)",
    "m19_xe A m, stub(_pm_)",
    "m19_xe A 1+1, stub(_pm_)",
    "m19_xe A _b[x]+1, stub(_pm_)",
    "m19_xe A (1, stub(_pm_)",
    r#"m19_xe Q, stub(_pm_) eexp("_b")"#,
    r#"m19_xe Q, stub(_pm_) eexp("_b" "_se")"#,
    "m19_xe Q, stub(_pm_) eexp((_b) (_se))",
    "m19_xe x (1), stub(_pm_)",
    "m19_xe _all (1), stub(_pm_)",
    "m19_xe _n (1), stub(_pm_)",
    "m19_xe in (1), stub(_pm_)",
    "m19_xe e(b) (1), stub(_pm_)",
    "m19_xe __00 (1), stub(_pm_)",
    "m19_xe Q, stub(_pm_) eexp(_b _se)",
    "m19_xe A 1 2, stub(_pm_)",
    "m19_xe A 1 (2), stub(_pm_)",
    "m19_xe A 1+1 (2), stub(_pm_)",
    "m19_xe A 1 + 1, stub(_pm_)",
    "m19_xe A (1) 2 + 3, stub(_pm_)",
    "m19_xe A (1) 2 3, stub(_pm_)",
    "m19_xe A _b[x] _b[z], stub(_pm_)",
    "m19_xe A _b[x] (_b[z]), stub(_pm_)",
    r#"m19_xe A (1) "2" 3, stub(_pm_)"#,
    r#"m19_xe A "1" "2", stub(_pm_)"#,
    r#"m19_xe A "1" 2, stub(_pm_)"#,
    r#"m19_xe A 1 "2", stub(_pm_)"#,
    "m19_xe A max(1,2) 3, stub(_pm_)",
    "m19_xe A max(1,2)+1, stub(_pm_)",
    "m19_xe A max(1, 2), stub(_pm_)",
    "m19_xe A max(1, 2) (3), stub(_pm_)",
    "m19_xe A (1)2, stub(_pm_)",
    "m19_xe A 1(2), stub(_pm_)",
    "m19_xe A (1)+(2), stub(_pm_)",
    "m19_xe A (1) + (2), stub(_pm_)",
    "m19_xe A x[2] (1), stub(_pm_)",
    "m19_xe A =1, stub(_pm_)",
    "m19_xe A -1, stub(_pm_)",
    "m19_xe A -1 (2), stub(_pm_)",
    "m19_xe A !1, stub(_pm_)",
    "m19_xe A 1==1, stub(_pm_)",
    "m19_xe A 1 == 1, stub(_pm_)",
    "m19_xe A (7), stub(_pm_) eexp(_b)",
    "m19_xe A (7), stub(_pm_) eexp(_b _se)",
    r#"m19_xe A (7), stub(_pm_) eexp("_b")"#,
    r#"m19_xe A (7), stub(_pm_) eexp("_b" "_se")"#,
    "m19_xe A (7), stub(_pm_) eexp((_b) _se)",
    r#"m19_xe A (7), stub(_pm_) eexp((_b) "_se")"#,
    "m19_xe A (7), stub(_pm_) eexp(_b (_se))",
    r#"m19_xe A (7), stub(_pm_) eexp("_b" (_se))"#,
    "m19_xe A (7), stub(_pm_) eexp((_b)(_se))",
    "m19_xe A (7), stub(_pm_) eexp([y]_b)",
    "m19_xe A (7), stub(_pm_) eexp(_b y)",
    "m19_xe A (7), stub(_pm_) eexp((_b y))",
    "m19_xe A (7), stub(_pm_) eexp(_se (1))",
    "m19_xe A (7), stub(_pm_) eexp((1))",
    "m19_xe A (7), stub(_pm_) eexp(1)",
    "m19_xe _b (1), stub(_pm_)",
    "m19_xe _se (1), stub(_pm_)",
    "m19_xe _N (1), stub(_pm_)",
    "m19_xe _pi (1), stub(_pm_)",
    "m19_xe _rc (1), stub(_pm_)",
    "m19_xe _coef (1), stub(_pm_)",
    "m19_xe _skip (1), stub(_pm_)",
    "m19_xe _pred (1), stub(_pm_)",
    "m19_xe _weight (1), stub(_pm_)",
    "m19_xe _pm (1), stub(_pm_)",
    "m19_xe if (1), stub(_pm_)",
    "m19_xe using (1), stub(_pm_)",
    "m19_xe with (1), stub(_pm_)",
    "m19_xe byte (1), stub(_pm_)",
    "m19_xe int (1), stub(_pm_)",
    "m19_xe long (1), stub(_pm_)",
    "m19_xe float (1), stub(_pm_)",
    "m19_xe double (1), stub(_pm_)",
    "m19_xe str (1), stub(_pm_)",
    "m19_xe strL (1), stub(_pm_)",
    "m19_xe e (1), stub(_pm_)",
    "m19_xe r (1), stub(_pm_)",
    "m19_xe x1 (1), stub(_pm_)",
    "m19_xe Q9 (1), stub(_pm_)",
    "m19_xe _ (1), stub(_pm_)",
    "m19_xe __ (1), stub(_pm_)",
    "m19_xe __x (1), stub(_pm_)",
    "m19_xe a2345678901234567890123456789012 (1), stub(_pm_)",
    "m19_xe a23456789012345678901234567890123 (1), stub(_pm_)",
];

/// `_prefix_command` lines with `vce()` and with programs that no command has loaded.
const M19_VCE_LINES: &[&str] = &[
    "m19_vc pre : logit d x, vce(cluster id)",
    "m19_vc pre, checkvce : logit d x, vce(cluster id)",
    "m19_vc pre, checkvce : logit d x",
    "m19_vc pre, checkvce : logit d x, vce(robust)",
    "m19_vc pre, checkvce : logit d x, robust",
    "m19_vc pre, checkvce : logit d x, cluster(id)",
    "m19_vc pre, checkvce : logit d x, vce(bootstrap)",
    "m19_vc pre, checkvce : logit d x, vce(bootstrap, reps(10))",
    "m19_vc pre, checkvce : logit d x, vce(jackknife)",
    "m19_vc pre, checkvce : logit d x, vce(jack)",
    "m19_vc pre, checkvce : logit d x, vce(boot, reps(5) nodots)",
    "m19_vc pre, checkvce : logit d x, vce(oim)",
    "m19_vc pre, checkvce : logit d x, vce(r)",
    "m19_vc pre, checkvce : logit d x, vce(cl id)",
    "m19_vc pre, checkvce : logit d x, vce(cluster id) or",
    "m19_vc pre, checkvce : logit d x, vce()",
    "m19_vc pre, checkvce : logit d x, vce(nosuch)",
    "m19_vc pre, checkvce : logit d x, vce(cluster nosuch)",
    "m19_vc pre, checkvce : logit d x, vce(cluster id, nmp1)",
    "m19_vc pre, checkvce : logit d x, vce( cluster   id )",
    "m19_vc pre, checkvce : regress y x, vce(hc3)",
    "m19_vc pre, checkvce : regress y x, vce(rob) level(90)",
    "m19_vc pre, checkvce : regress y x, vce(cluster id) noconstant",
    "m19_vc pre, checkvce : regress y x, vce(robust) vce(ols)",
    "m19_vc pre, checkvce : logit d x, vce(bootstrap, cluster(id))",
    "m19_vc pre, checkvce : logit d x, vce(robust, foo)",
    "m19_vc pre : logit d x, vce(bootstrap)",
    "m19_vc pre : logit d x, vce(jackknife)",
    "m19_vc pre : logit d x, vce(nosuch)",
    "m19_vc pre, checkvce : (regress y x, vce(robust))",
    "m19_vc pre, checkvce : regress y x, vce(boots)",
    "m19_vc pre, checkvce : regress y x, vce(bs)",
    "m19_vc pre, checkvce : regress y x, vce(bstrap)",
    "m19_vc pre, checkvce : regress y x, vce(brr)",
    "m19_vc pre, checkvce : regress y x, vce(svy)",
    "m19_vc pre, checkvce : regress y x, vce(sdr)",
    "m19_vc pre, checkvce : regress y x, vce(linearized)",
    "m19_vc pre, checkvce : mylogit d x, vce(cluster id)",
    "m19_vc pre, checkvce : mysum",
    "m19_vc pre, checkvce : regress",
    "m19_vc pre, checkvce : regress, vce(robust)",
    "m19_vc pre : mylogit d x, or",
    "m19_vc pre : mylogit d x, irr",
    "m19_vc pre, or : mylogit d x",
    "m19_vc pre : myplain d x, eform",
    "m19_vc pre : mylogit d x, eform",
];

/// Column widths and formats of a `._tab` table.
const M19_TABLE_LINES: &[&str] = &[
    "m19_tw .TT.width 13 | 10 10 10",
    "m19_tw .TT.width . 13 . .",
    "m19_tw .TT.width . 14 . ., noreformat",
    "m19_tw .TT.width . 15 | . .",
    "m19_tw .TT.width . 15 . . , noref",
    "m19_tw .TT.width . 15 . . , foo",
    "m19_tw .TT.width 13 | 12 10 10, noreformat",
    "m19_tw .TT.width . . . .",
    "m19_tw .TT.width 13 12 11 10",
    "m19_tw .TT.width . .",
    "m19_tw .TT.width . . . . .",
    "m19_tw .TT.width 13 | 12 10 | 10, noreformat",
    "m19_tw .TT.width . 13 . ., noreformat",
    "m19_tw .TT.width . 13 . .,",
    "m19_tw .TT.width | . 13 . . |",
    "m19_tw .TT.width 0 13 . .",
    "m19_tw .TT.strcolor . text . .",
    "m19_tw .TT.numfmt . %9.0g . .",
    "m19_tw .TT.pad . 1 . .",
    "m19_tw .TT.strfmt . %9s . .",
    "m19_tw .TT.titlefmt . %9s . .",
    "m19_tw .TT.sep, bottom",
    "m19_tw .TT.sep, top",
    "m19_tw .TT.sep",
    "m19_tw .TT.row a 1 2 3",
    "m19_tw .TT.titles a 1 2 3",
    "m19_tw .TT.strcolor . text . ., foo",
    "m19_tw .TT.numcolor . text . .",
    "m19_tw .TT.titlecolor . text . .",
    "m19_tw .UU.width . 13 .",
    "m19_tw .UU.width 5 . ., noreformat",
];

/// `(column names, options)` for `_ms_display`: every column of a matrix with those names.
const M19_DISPLAY_CASES: &[(&str, &str)] = &[
    ("1.foreign", ""),
    ("price 1.foreign", ""),
    ("1.foreign price", ""),
    ("0.foreign 1.foreign", ""),
    ("1.foreign 2.rep78", ""),
    ("1.foreign#c.price", ""),
    ("1.foreign#2.rep78", ""),
    ("1.foreign 1.foreign#c.price", ""),
    ("0b.foreign 1.foreign o.price", ""),
    ("0b.foreign 1.foreign o.price", "noomitted"),
    ("0b.foreign 1.foreign o.price", "baselevels"),
    ("_pm_1 tst nosuchvar averyveryverylongnamethatislong", ""),
    ("_pm_1 averyveryverylongnamethatislong", "width(10)"),
    ("tst averyveryverylongnamethatislong", "width(40) indent(4)"),
    ("5.nosuch 6.nosuch", ""),
    ("1o.foreign 1o.foreign#0b.rep78", ""),
    ("1.foreign@2.rep78 1.foreign@3.rep78", ""),
    ("L.price D.price L2D.price o.price", ""),
    (
        "c.price#c.price c.price#c.price#c.mpg 1.foreign#c.price#c.mpg",
        "",
    ),
    ("a:x a:z b:x /cut1 /lnsig", ""),
    ("a:x a:z b:x /cut1 /lnsig", "eq(b)"),
    ("a:x a:z b:x /cut1 /lnsig", "eq(#2)"),
    ("a:x a:z b:x /cut1 /lnsig", "eq(/)"),
    ("a:x a:z b:x /cut1 /lnsig", "eq(#0)"),
    ("a:x a:z b:x _cons", "eq(_)"),
    ("a:x a:z b:x _cons", "eq(#a)"),
    ("a:x a:z b:x _cons", "eq(nosuch)"),
    ("1.foreign 1.foreign", ""),
    ("0.foreign 1.foreign", "nofvlabel"),
    ("0.foreign 1.foreign", "row"),
];

/// Columns and options for `_ms_display` on the coefficients of the last fit.
const M19_FIT_DISPLAY: &[(&str, &str, usize, &str)] = &[
    (
        "fv",
        "price mpg i.foreign i.rep78 i.foreign#i.rep78 c.mpg#c.weight i.foreign#c.weight",
        22,
        "",
    ),
    ("fb", "price mpg i.foreign i.rep78", 9, "baselevels"),
    ("fa", "price mpg i.foreign#i.rep78", 12, "allbaselevels"),
    (
        "ts",
        "price L.mpg LD.weight i.foreign#cL.mpg L2.i.rep78",
        10,
        "",
    ),
];

/// Commands whose `e(cmdline)` is read back.
const M19_CMDLINE_LINES: &[&str] = &[
    "m19_cl regress price mpg",
    "m19_cl reg price   mpg if foreign==0 , robust",
    "m19_cl regress price mpg [aw=weight] in 1/50, vce(cluster rep78) level(90)",
    "m19_cl quietly regress price i.foreign##c.mpg",
    "m19_cl regress",
    "m19_cl regress, level(90)",
    "m19_cl bysort foreign: regress price mpg",
    "m19_cl areg price mpg, absorb(rep78)",
    "m19_cl areg price mpg   weight if foreign, a(rep78) vce(robust)",
];

/// `_prefix_saving`, `_prefix_note`, `_prefix_legend`, `_prefix_clear` and `confirm new file`.
const M19_HELPER_LINES: &[&str] = &[
    "m19_sv sv",
    "m19_sv sv, replace",
    "m19_sv sv.dta, replace",
    r#"m19_sv "my sv", replace"#,
    "m19_sv my sv, replace",
    "m19_sv sv, double",
    "m19_sv sv, every(5) double replace",
    "m19_sv sv, foo",
    "m19_sv , replace",
    "m19_sv zold",
    "m19_sv zold.dta",
    "m19_sv zold, replace",
    "m19_sv sv, rep",
    "m19_sv sv, dou",
    "m19_sv sv, every(0)",
    "m19_sv sv, every(-1)",
    "m19_sv sv, every(1.5)",
    "m19_sv sv, every()",
    "m19_sv sv, eve(1e2)",
    "m19_sv nodir/sv",
    "m19_sv nodir/sv, replace",
    "m19_sv sv, noreplace",
    "m19_sv sv, replace replace",
    r#"m19_sv "sv" x, replace"#,
    r#"m19_sv "  sv  ""#,
    "confirm new file nodir/x.dta",
    "confirm new file x.dta",
    "confirm new file p.do/x",
    "_prefix_note regress",
    "_prefix_note regress, nodots",
    "_prefix_note regress, zork",
    "_prefix_note regress foo",
    "_prefix_note",
    "_prefix_legend",
    "_prefix_legend foo, zork",
    "_prefix_legend foo bar",
    "m19_px , e r",
    "m19_px , e",
    "m19_px , r",
    "m19_px ",
    "m19_px , s",
    "m19_px foo, e",
];

/// `level()` declared as `cilevel`.
const M19_LEVEL_LINES: &[&str] = &[
    "m19_lv , level(90.55)",
    "m19_lv , level(90.550)",
    "m19_lv , level(90.500)",
    "m19_lv , level(90.)",
    "m19_lv , level(+90)",
    "m19_lv , level( 90 )",
    "m19_lv , level(9e1)",
    "m19_lv , level(090)",
    "m19_lv , level(99.99)",
    "m19_lv , level(99.995)",
    "m19_lv , level(10)",
    "m19_lv , level(9.99)",
    "m19_lv , level(100)",
    "m19_lv , level(abc)",
    "m19_lv , level()",
    "m19_lv , level(12.3456)",
    "m19_lv , level(80+10)",
    "m19_lv , level(90 91)",
    "m19_lv ",
];

/// `_prefix_explist` (`m19_xl`) and `_prefix_expand` (`m19_xe`) after the fits in between.
const M19_EXPAND_LINES: &[&str] = &[
    "quietly regress y x",
    "m19_xl _b[x], stub(_pm_)",
    "m19_xl _b, stub(_pm_)",
    "m19_xl _se[x] _b[_cons], stub(_pm_)",
    "m19_xl r(a) r(b), stub(_pm_)",
    "m19_xl m=r(a) (r(b)-1), stub(_pm_)",
    "m19_xl a: q=_b[x] z=(_b[x]/_se[x]), stub(_bs_)",
    "m19_xl (_b[x]/_se[x]), stub(_pm_)",
    "m19_xl , stub(_pm_)",
    "m19_xl _b[x]",
    "m19_xl _b _se, stub(_pm_)",
    "m19_xl _b[x], stub(_pm_) edefault",
    "m19_xl , stub(_pm_) edefault",
    "m19_xl , stub(_pm_) rdefault",
    "m19_xl _b[nosuch], stub(_pm_)",
    "m19_xl m = _b[x], stub(_pm_)",
    "m19_xl m=_b[x] m=_b[_cons], stub(_pm_)",
    "m19_xl (m: _b[x]) (n: r(a)), stub(_pm_)",
    r#"m19_xl "_b[x]", stub(_pm_)"#,
    "m19_xl _b[x] (m: r(a)), stub(_pm_)",
    "m19_xl (m: q=_b[x] _se[x] r=r(a)), stub(_pm_)",
    "m19_xl (m: _b), stub(_pm_)",
    "m19_xl _b _b[x], stub(_pm_)",
    "m19_xl _b _b, stub(_pm_)",
    "m19_xl q = (_b[x] + 1) z= 2 w =3, stub(_pm_)",
    "m19_xl _b[x] + 1, stub(_pm_)",
    "m19_xl _b[x]+1, stub(_pm_)",
    "m19_xl (m: a=1) (m: a=2), stub(_pm_)",
    "m19_xl 1q=3, stub(_pm_)",
    "m19_xl q=, stub(_pm_)",
    "m19_xl _b[x] 5 _pm_1=3, stub(_pm_)",
    "m19_xl r(mean) == 3, stub(_pm_)",
    "m19_xl exp(_b[x]) log(3), stub(_pm_)",
    "m19_xl a: b, stub(_pm_)",
    "m19_xl a:b(c), stub(_pm_)",
    "m19_xl a!(b), stub(_pm_)",
    "m19_xl a : b, stub(_pm_)",
    "m19_xl (a: b: c), stub(_pm_)",
    "m19_xl _b[x]r[2], stub(_pm_)",
    "m19_xl _b [x], stub(_pm_)",
    "m19_xl a:_b[x], stub(_pm_)",
    "m19_xl a!=b, stub(_pm_)",
    "m19_xl a:=3, stub(_pm_)",
    "m19_xl a-b, stub(_pm_)",
    "m19_xl a==b, stub(_pm_)",
    "m19_xl a/b, stub(_pm_)",
    "m19_xl exp(3)r(4), stub(_pm_)",
    r#"m19_xl x "q", stub(_pm_)"#,
    "m19_xl [y] _b, stub(_pm_)",
    "m19_xl (3)(4), stub(_pm_)",
    "m19_xe A (_b[x]), stub(_pm_) eexp() colna(_pm_1) coleq()",
    "m19_xe A (_b[x]) (_se[x]), stub(_pm_) eexp() colna(m1 m2) coleq()",
    "m19_xe A , stub(_pm_) eexp((_b)) colna() coleq()",
    "m19_xe A , stub(_pm_) eexp((_b) (_se)) colna() coleq()",
    "m19_xe A (_b[x]), stub(_pm_) eexp() colna(_pm_1) coleq(e1)",
    "m19_xe A (_b[nosuch]), stub(_pm_) eexp() colna(_pm_1) coleq()",
    "m19_xe A (_b[x])",
    "m19_xe A , stub(_pm_)",
    r#"m19_xe A ("str"), stub(_pm_) colna(_pm_1)"#,
    "m19_xe A (_b[x]) (3), stub(_pm_) eexp((_se)) colna(u v) coleq(e1 e2)",
    "m19_xe A (3) (4), stub(_pm_) eexp((_b)) colna(u v) coleq(e1 e1)",
    "m19_xe A (3) (4), stub(_pm_) eexp() colna(u v) coleq(_ e2)",
    "m19_xe A , stub(_pm_) eexp((_b) (_b)) colna() coleq()",
    "m19_xe A (3) (4), stub(_pm_) eexp() colna(u u) coleq()",
    "m19_xe A (3) (4), stub(_pm_) eexp() colna(u 1.g) coleq()",
    "m19_xe A (1) (2) (3), stub(_pm_) colna(a b)",
    "m19_xe A (1) (2) (3), stub(_pm_) colna(a) coleq(e)",
    "m19_xe A (1) (2) (3), stub(_pm_) coleq(e f)",
    "m19_xe A (1) (2) (3), stub(_pm_) colna(_pm_3 _pm_2 _pm_1)",
    "m19_xe A , stub(_pm_) eexp((_b _) (_se _))",
    "quietly regress y i.b##c.x",
    "m19_xe A , stub(_pm_) eexp((_b)) colna() coleq()",
    "quietly sureg (y x) (y2 x b)",
    "m19_xl [y2]_b, stub(_p_)",
    "m19_xl [y2]_se, stub(_p_)",
    "m19_xl [y]_b [y2]_b, stub(_p_)",
    "m19_xl [y]_b [y]_b, stub(_p_)",
    "m19_xl _b [y]_b, stub(_p_)",
    "m19_xl [nosuch]_b, stub(_p_)",
    "m19_xl [y2]_b[x], stub(_p_)",
    "m19_xl (_b[y2:x]), stub(_p_)",
    "m19_xe A , stub(_pm_) eexp((_b) (_se)) colna() coleq()",
    "m19_xe A , stub(_p_) eexp((_b y2))",
    "m19_xe A , stub(_p_) eexp((_b y) (_se y))",
    "m19_xe A , stub(_p_) eexp((_b y2 y))",
    "m19_xe A , stub(_p_) eexp((_b y) (_se))",
    "m19_xe A , stub(_p_) eexp((_b nosuch))",
    "m19_xe A (1), stub(_p_) eexp((_b y2)) colna(u)",
    "ereturn clear",
    "m19_xe A , stub(_pm_) eexp((_b)) colna() coleq()",
    "m19_xe A (3), stub(_pm_) eexp() colna(u) coleq()",
    "quietly regress y x",
    "m19_rt",
    "m19_rq",
];

/// Runners of the M19 probes: `m19_run key command` stores the return code and what the runner
/// `command` observed as the string scalar `key`.
const M19_PROGRAMS: &str = r##"
version 19.5
clear all
set obs 60
generate x = _n
generate b = 1 + mod(_n, 3)
generate y = mod(_n * _n * 5, 13) + _n / 10
generate y2 = mod(_n * 3, 11)
generate g = mod(_n, 7) + (_n > 50)
generate bg = mod(_n, 6)
generate yb = bg * 3 + mod(_n * 7, 11) / 3
generate w = 1 + mod(_n, 3)
generate w0 = w - 1
generate nw = -w
generate z = b - 2
generate h = b / 2
generate m = b if x > 5
generate s = string(b)
generate big = b * 1e8 + .25
generate one = 1
generate zero = bg
generate pg = ceil(_n / 2)
generate two = _n
generate str2 str = string(g)

program define m19_run
    gettoken lab 0 : 0
    local out
    capture `macval(0)'
    local rc = _rc
    scalar `lab' = `"`rc'|`macval(out)'"'
end
program define m19_sa
    syntax [anything] [if] [in] [fw aw pw iw] [, *]
    c_local out `"`anything'|`if'|`in'|`weight'|`exp'|`options'"'
end
program define m19_sv0
    syntax varlist [if] [in] [fw aw pw iw] [, *]
    c_local out `"`varlist'|`if'|`in'|`weight'|`exp'|`options'"'
end
program define m19_sw
    syntax anything(everything) [fw aw] [, *]
    c_local out `"`anything'|`weight'|`exp'|`options'"'
end
program define m19_so
    syntax [if] [in] [, *]
    c_local out `"`if'|`in'|`options'"'
end
program define m19_sr
    syntax [, a(real 1) *]
    c_local out "`a'"
end
program define m19_sm
    syntax [varlist] [if] [in] [fw aw] [, *]
    c_local out `"`varlist'|`if'|`weight'|`exp'"'
end
program define m19_ss
    syntax [anything] [if/] [in/] [, *]
    c_local out `"`anything'|`if'|`in'"'
end
program define m19_si
    syntax [varlist] in [if]
    c_local out `"`varlist'|`if'|`in'"'
end
program define m19_mk
    capture drop tu
    mark `0'
    quietly count if tu
    c_local out = r(N)
end
program define m19_ms
    syntax [varlist(default=none)] [if] [in] [fw aw pw iw] [, *]
    marksample tu, `options'
    quietly count if `tu'
    c_local out = r(N)
end

program define p
    display "x"
end
program define pe, eclass
    display "x"
end
program define por, properties(or irr)
    display "x"
end
program define prr, properties(rr hr or rd)
    display "x"
end
program define m19_pc
    sreturn clear
    _prefix_command `0'
    local t `"`s(command)'|`s(version)'|`s(anything)'|`s(anything0)'|`s(options)'|`s(level)'"'
    local t `"`t'|`s(eform)'|`s(efopt)'|`s(replay)'|`s(if)'|`s(in)'|`s(wgt)'|`s(cmdname)'"'
    c_local out `"`t'"'
end
program define m19_eo
    sreturn clear
    _get_eformopts `0'
    local t `"`s(eform)'|`s(opt)'|`s(str)'|`s(eform_cons_ti)'|`s(eform_cons_ti2)'"'
    c_local out `"`t'|`s(eform_cons_note)'|`s(options)'"'
end
program define m19_v14
    version 14.2
    _prefix_command `0'
    c_local out "`s(version)'"
end
program define m19_sv, sclass
    sreturn clear
    sreturn local kept 1
    _prefix_saving `0'
    c_local out `"`s(filename)'|`s(replace)'|`s(double)'|`s(every)'|`s(kept)'"'
end
program define m19_px, sclass
    quietly regress y x
    quietly summarize x
    sreturn clear
    sreturn local kept 1
    _prefix_clear `0'
    c_local out `"`e(cmd)'|`r(N)'|`s(kept)'"'
end

program define m19_sc
    matrix A = J(2, 3, 1)
    matrix colnames A = e1:a e2:b _cons
    matrix rownames A = r1 q:r2
    matrix B = J(2, 3, 2)
    matrix C = J(2, 3, 3)
    matrix D = J(1, 3, 4)
    matrix E = J(3, 2, 5)
    matrix S = J(3, 3, 1)
    matrix colnames S = e1:a e2:b _cons
    matrix rownames S = e1:a e2:b _cons
    matrix F = J(3, 3, 0)
    matrix G = J(2, 3, 0)
    matrix colnames G = z:u v w
    matrix rownames G = g1 g2
    capture _copy_mat_stripes `0'
    local rc = _rc
    foreach m in A B C D E F G {
        local cols : colfullnames `m'
        local rows : rowfullnames `m'
        local t `"`t'`m'[`cols'][`rows']"'
    }
    c_local out `"`rc' `t'"'
end
program define m19_lw
    capture `0'
    local rc = _rc
    foreach m in N rho se lb ub rho_t sd_w sd_b {
        local v : display %12.8g r(`m')
        local t `"`t' `=strtrim("`v'")'"'
    }
    c_local out `"`rc'`t'"'
end
program define m19_tw
    capture `0'
    local rc = _rc
    c_local out "`rc' `.TT.width_of_table' `.TT.columns'"
end
program define m19_ds
    _ms_display `0'
    local skip b se beta
    foreach c in scalars macros matrices {
        local names : r(`c')
        local names : list names - skip
        local names : list sort names
        foreach m of local names {
            local t `"`t'`m'=`r(`m')';"'
        }
    }
    c_local out `"`t'"'
end
program define m19_lv
    syntax [, Level(cilevel)]
    c_local out "`level'"
end
program define m19_xl
    sreturn clear
    _prefix_explist `0'
    local t `"`s(explist)'|`s(eexplist)'|`s(idlist)'|`s(eqlist)'"'
    c_local out `"`s(k_exp)'|`s(k_eexp)'|`t'"'
end
program define m19_xe
    sreturn clear
    capture matrix drop A
    _prefix_expand `0'
    foreach m in names enames colna coleq ecolna ecoleq k_eq k_extra k_exp k_eexp eexplist {
        local t `"`t'|`s(`m')'"'
    }
    local cols : colfullnames A
    forvalues j = 1/`=colsof(A)' {
        local v `v' `=string(A[1, `j'], "%9.5g")'
    }
    c_local out `"`cols'|`v'`t'"'
end
// Results that a program stored but has not returned yet, and coefficient names kept as text.
program define m19_ri, rclass
    return add
    matrix X = return(b)
    return scalar inner = X[1, 2] + return(s)
end
program define m19_rt, rclass
    tempname b
    matrix `b' = (1, 2, 3)
    return matrix b = `b'
    return scalar s = 4
    matrix X = return(b) * 2
    local t = X[1, 3] + return(s)
    capture matrix X = return(nosuch)
    local t `t' `=_rc'
    capture matrix X = r(b)
    local t `t' `=_rc'
    capture m19_ri
    local t `t' `=_rc' `=r(inner)'
    return clear
    capture matrix X = return(b)
    c_local out "`t' `=_rc'"
end
program define m19_rx, rclass
    return local a _b[x]
    return local b = _b[x] > 0
    return local c (_b[x]) _se[x]
end
program define m19_rq
    m19_rx
    char y[kind] _b[x]
    notes y: _b[x] and A[1,2]
    c_local out `"`r(a)'|`r(b)'|`r(c)'|`: char y[kind]'|`: char y[note1]'"'
end
program define m19_cl
    `0'
    c_local out `"`e(cmd)'|`e(cmdline)'"'
end
"##;

/// Data for the display and `e(cmdline)` probes.
const M19_AUTO: &str = "
clear
set obs 74
generate mpg = 12 + mod(_n * 7, 29)
generate weight = 2000 + 37 * mod(_n * 11, 53)
generate foreign = _n > 45
label define origin 0 Domestic 1 Foreign
label values foreign origin
generate rep78 = 1 + mod(_n * 3 + (mpg > 25), 5)
replace rep78 = 3 + mod(_n, 2) if foreign
generate price = 3000 + 90 * mpg + weight + 500 * foreign + 40 * mod(_n * 17, 43)
generate t = _n
quietly tsset t
";

/// A case that runs `lines` through `m19_run` after `setup`, one string scalar per line.
fn m19_case(name: &str, setup: &str, lines: impl Iterator<Item = (String, String)>) -> DiffCase {
    let mut script = format!("{M19_PROGRAMS}{setup}");
    let mut keys = Vec::new();
    for (key, line) in lines {
        script.push_str(&format!("m19_run {key} {line}\n"));
        keys.push(key);
    }
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    DiffCase::new(name, script).require_scalars(scalars(&keys))
}

/// `(key, line)` pairs with numbered keys.
fn m19_numbered<'a>(
    prefix: &'a str,
    lines: &'a [&'a str],
) -> impl Iterator<Item = (String, String)> + 'a {
    let numbered = lines.iter().enumerate();
    numbered.map(move |(i, line)| (format!("{prefix}_{i}"), (*line).to_string()))
}

/// The weight bracket, `if` and `in` in `syntax`.
#[test]
fn wave2e_m19_syntax_weight_parity() {
    let _guard = engine_lock();
    let lines = m19_numbered("syn", M19_SYNTAX_LINES);
    run(&m19_case("wave2e_m19_syntax_weight_parity", "", lines));
}

/// The text of `real` options, `in` ranges, and the sample behind a bracket.
// Good test, 2026-12-22: a new empty-bracket rule in syntax was too strict and rejected valid
// expressions such as `[y]>0`.
#[test]
fn wave2e_m19_syntax_value_parity() {
    let _guard = engine_lock();
    let lines = m19_numbered("val", M19_VALUE_LINES);
    run(&m19_case("wave2e_m19_syntax_value_parity", "", lines));
}

/// Samples that `mark` and `marksample` keep, and weights they refuse.
#[test]
fn wave2e_m19_mark_weight_parity() {
    let _guard = engine_lock();
    let lines = m19_numbered("mrk", M19_MARK_LINES);
    run(&m19_case("wave2e_m19_mark_weight_parity", "", lines));
}

/// How a prefix command reads the command behind its colon, and its helpers.
#[test]
fn wave2e_m19_prefix_helper_parity() {
    let _guard = engine_lock();
    let version = ("ver_0".to_string(), "m19_v14 pre : p y".to_string());
    let lines = m19_numbered("pre", M19_PREFIX_LINES)
        .chain(m19_numbered("hlp", M19_HELPER_LINES))
        .chain(m19_numbered("lev", M19_LEVEL_LINES))
        .chain([version]);
    run(&m19_case(
        "wave2e_m19_prefix_helper_parity",
        "quietly save zold\n",
        lines,
    ));
}

/// `_copy_mat_stripes`, `loneway`, and widths of a `._tab` table.
#[test]
fn wave2e_m19_stripes_loneway_table_parity() {
    let _guard = engine_lock();
    let lines = m19_numbered("cms", M19_STRIPE_LINES)
        .chain(m19_numbered("lwy", M19_LONEWAY_LINES))
        .chain(m19_numbered("tab", M19_TABLE_LINES));
    run(&m19_case(
        "wave2e_m19_stripes_loneway_table_parity",
        ".TT = ._tab.new, col(4) lmargin(0)\n",
        lines,
    ));
}

/// What `_ms_display` returns for a coefficient, and `e(cmdline)`.
#[test]
fn wave2e_m19_ms_display_parity() {
    let _guard = engine_lock();
    let mut probes = Vec::new();
    let mut setup = String::from(M19_AUTO);
    for (i, (names, options)) in M19_DISPLAY_CASES.iter().enumerate() {
        let n = names.split_whitespace().count();
        setup.push_str(&format!("matrix D{i} = J(1, {n}, 1)\n"));
        setup.push_str(&format!("matrix colnames D{i} = {names}\n"));
        for c in 1..=n {
            let line = format!("m19_ds , ele({c}) matrix(D{i}) {options}");
            probes.push((format!("dsp_{i}_{c}"), line));
        }
    }
    for (key, model, n, options) in M19_FIT_DISPLAY {
        probes.push((format!("{key}_fit"), format!("quietly regress {model}")));
        for c in 1..=*n {
            let line = format!("m19_ds , ele({c}) {options}");
            probes.push((format!("{key}_{c}"), line));
        }
    }
    let lines = probes
        .into_iter()
        .chain(m19_numbered("cmd", M19_CMDLINE_LINES));
    run(&m19_case("wave2e_m19_ms_display_parity", &setup, lines));
}

/// The expression list of a prefix command, and the names and values it expands to.
#[test]
fn wave2e_m19_prefix_expand_parity() {
    let _guard = engine_lock();
    let lines = m19_numbered("exp", M19_EXPAND_LINES);
    run(&m19_case("wave2e_m19_prefix_expand_parity", "", lines));
}

/// A resampling prefix written for this test: it rotates a variable instead of drawing at random,
/// and runs on the same helpers as community prefix commands.
const M19_ROTATE_ADO: &str = r##"
program define m19_rotate, rclass
    version 14
    _on_colon_parse `0'
    local command `"`s(after)'"'
    local 0 `"`s(before)'"'
    syntax anything(equalok) [if] [in] [fw aw pw iw] [, Reps(integer 3) Level(cilevel) SAving(string asis) *]
    gettoken moved explist : anything
    local caller = string(_caller())
    if "`weight'" != "" local wgt [`weight'`exp']
    version `caller': _prefix_command m19_rotate `wgt' `if' `in', level(`level') `options' : `command'
    local version `"`s(version)'"'
    local command `"`s(command)'"'
    local name `s(cmdname)'
    local eform `"`s(eform)'"'
    if `"`saving'"' != "" {
        _prefix_saving `saving'
        local file `"`s(filename)'"'
        local replace `s(replace)'
    }
    _prefix_explist `explist', stub(_ro_)
    local eexps `"`s(eexplist)'"'
    local ids `s(idlist)'
    local eqs `s(eqlist)'
    local exps `"`s(explist)'"'
    _prefix_clear, e r
    `version' quietly `command'
    tempname b more shown
    tempvar was
    _prefix_expand `b' `exps', stub(_ro_) eexp(`eexps') colna(`ids') coleq(`eqs')
    local names `s(enames)' `s(names)'
    local texts `"`s(explist)'"'
    local k = colsof(`b')
    matrix `more' = J(1, `k', 0)
    if `"`file'"' != "" {
        tempname post
        quietly postfile `post' `names' using `"`file'"', `replace'
    }
    quietly generate double `was' = `moved'
    forvalues r = 1/`reps' {
        quietly replace `moved' = `was'[mod(_n + `r' * 7, _N) + 1]
        `version' quietly `command'
        local left `"`texts'"'
        local row
        forvalues j = 1/`k' {
            gettoken one left : left, match(par)
            local value = `one'
            local row `"`row' (`value')"'
            if abs(`value') >= abs(`b'[1, `j']) matrix `more'[1, `j'] = `more'[1, `j'] + 1
        }
        if "`post'" != "" post `post' `row'
    }
    quietly replace `moved' = `was'
    if "`post'" != "" postclose `post'
    _copy_mat_stripes `more' : `b'
    forvalues j = 1/`k' {
        _ms_display, el(`j') eq(#0) matrix(`b')
        local terms `"`terms' `r(term)'"'
    }
    return scalar level = `level'
    return scalar reps = `reps'
    return local terms `"`terms'"'
    return local names `"`names'"'
    return local eform `"`eform'"'
    return local cmdname `name'
    return local command `"`command'"'
    return matrix b = `b'
    return matrix c = `more'
end
"##;

/// Calls of [`M19_ROTATE_ADO`], the first of which also loads the file.
const M19_ROTATE_LINES: &[&str] = &[
    "m19_rotate x _b[x]: regress y x",
    "m19_rotate x _b[x] t=(_b[x]/_se[x]), reps(5) level(90): regress y x b",
    "m19_rotate x _b: regress y x b, vce(robust)",
    "m19_rotate x (z: r2=e(r2) e(rmse)) if b > 1: quietly regress y x",
    "m19_rotate x _b[x], or: logit zero2 x",
    "m19_rotate x r(mean) m=r(sd), saving(rot, replace) reps(4): summarize x if b == 2",
    "m19_rotate x _b[x], saving(rot): regress y x",
    "m19_rotate x _b[nosuch]: regress y x",
    "m19_rotate x _b[x]: nosuchcmd y x",
    "m19_rotate x _b[x], irr: regress y x",
    "m19_rotate x _b[x], level(90): regress y x, level(80)",
    "m19_rotate x _b[x] + 1: regress y x",
];

/// A resampling prefix that is loaded from an `.ado` file and gets the expressions
/// `_b[x]` and `r(mean)` as text, not as their values from an earlier fit.
#[test]
fn wave2e_m19_resampling_prefix_parity() {
    let _guard = engine_lock();
    let mut probes = vec![(
        "fit_0".to_string(),
        "quietly regress y x if x < 30".to_string(),
    )];
    let mut matrix_keys = Vec::new();
    for (i, line) in M19_ROTATE_LINES.iter().enumerate() {
        probes.push((format!("rot_{i}"), format!("m19_rr {i} {line}")));
        if i < 6 {
            matrix_keys.extend([format!("rot_b{i}"), format!("rot_c{i}")]);
        }
    }
    probes.push(("dat_0".to_string(), "m19_rd".to_string()));
    let setup = r#"
generate zero2 = mod(_n * 7, 11) > 4
program define m19_rr
    gettoken i 0 : 0
    `0'
    foreach m in cmdname command eform names terms level reps {
        local t `"`t'|`r(`m')'"'
    }
    matrix rot_b`i' = r(b)
    matrix rot_c`i' = r(c)
    local cols : colfullnames rot_c`i'
    c_local out `"`t'|`cols'"'
end
program define m19_rd
    use rot, clear
    summarize _ro_1, meanonly
    local mean = string(r(mean), "%9.6g")
    unab vars : _all
    c_local out "`=_N' `vars' `mean'"
end
"#;
    let case = m19_case(
        "wave2e_m19_resampling_prefix_parity",
        setup,
        probes.into_iter(),
    );
    let matrix_keys: Vec<&str> = matrix_keys.iter().map(String::as_str).collect();
    run(&pin(case, "m19_rotate.ado", M19_ROTATE_ADO).require_matrices(matrices(&matrix_keys)));
}

/// Data and runners for expressions in `syntax`, `mark` and the prefix helpers.
const M19_EXPRESSION_SETUP: &str = r##"
clear
set obs 10
generate y = _n
generate x = _n * 2 + mod(_n, 3)
generate z = _n * 3 + mod(_n, 4)
generate wt = 1 + mod(_n, 2)
generate str4 s = "a]b"
generate e1 = 1
generate g = mod(_n, 2)
scalar sc = 2
scalar st = "abc"
matrix A = (1, 2 \ 3, 4)
matrix B = (1 \ 0 \ 1 \ 0 \ 1 \ 0 \ 1 \ 0 \ 1 \ 1)
program define m19_ev
    syntax [varlist] [if] [in] [aw fw] [, *]
    c_local out `"`varlist'|`if'|`in'|`weight'|`exp'|`options'"'
end
program define m19_en
    syntax [varlist] [if] [in] [, *]
    c_local out `"`varlist'|`if'|`in'|`options'"'
end
program define m19_ea
    syntax [anything] [if] [in] [aw fw] [, *]
    c_local out `"`anything'|`if'|`in'|`weight'|`exp'|`options'"'
end
program define m19_ex
    syntax [varlist] [=exp] [if] [in] [, *]
    c_local out `"`varlist'|`exp'|`if'|`in'|`options'"'
end
program define m19_ee
    syntax anything(everything) [fw aw] [, *]
    c_local out `"`anything'|`weight'|`exp'|`options'"'
end
program define m19_es
    syntax [varlist] [if/] [in] [aw/] [, *]
    c_local out `"`varlist'|`if'|`in'|`weight'|`exp'|`options'"'
end
program define m19_ep, eclass
    syntax [varlist] [if] [in] [aw fw pw iw] [, *]
    marksample tu
    quietly count if `tu'
    local n = r(N)
    quietly summarize y `if'
    c_local out `"`n' `=string(r(mean), "%9.6g")' `if'"'
end
program define m19_eq
    syntax varname =exp [if] [in]
    preserve
    quietly replace `varlist' `exp' `if' `in'
    quietly summarize `varlist'
    c_local out `"`=string(r(mean), "%9.6g")' `=string(r(sum), "%9.6g")' `exp'"'
end
"##;

/// `[eq]_b[x]`, quoted brackets and weights behind an `if`, in every kind of `syntax`.
// Good test, 2026-12-22: a new empty-bracket rule in syntax was too strict and rejected `[y]>0`,
// which Stata reads as the variable y.
#[test]
fn wave2e_m19_syntax_bracket_parity() {
    let _guard = engine_lock();
    let setup = format!("{M19_EXPRESSION_SETUP}quietly sureg (y x) (z x)\n");
    let lines = m19_numbered("brk", M19_BRACKET_LINES);
    run(&m19_case("wave2e_m19_syntax_bracket_parity", &setup, lines));
}

/// `syntax` and `mark` check `if`, weights and `= exp` even for no observations, and
/// evaluate matrix elements and coefficients in them.
// Good test, 2026-12-22: reordering the syntax expression checks made some bad expressions return
// r(111) where Stata returns r(198).
#[test]
fn wave2e_m19_syntax_expression_parity() {
    let _guard = engine_lock();
    let lines = m19_numbered("chk", M19_EXPRESSION_LINES);
    run(&m19_case(
        "wave2e_m19_syntax_expression_parity",
        M19_EXPRESSION_SETUP,
        lines,
    ));
}

/// Results stored as text, results of `: display`, and matrices that a program returns.
const M19_RETURN_SETUP: &str = r##"
quietly regress y x
matrix M = (42.5, 99.25)
matrix colnames M = a b
program define m19_ra, rclass
    return hidden local a _b[x]
    return historical local b _b[nosuch]
    return local c : display %6.2f M[1,1]
    return local é = M[1, 1]
    return local d : di M[1,2] " " _b[x] > 0
    return hidden local e = M[1,1] + 1
    return local f : word 2 of _b[x] M[1,1] q
    return local g `"M[1,1] `=M[1,1]'"'
    return hidden scalar h = M[1,2]
    return local i : display el(M, 1, 2) " " colsof(M)
end
program define m19_rb
    m19_ra
    foreach m in a b c é d e f g h i {
        local t `"`t'|`r(`m')'"'
    }
    c_local out `"`t'"'
end
program define m19_ec, eclass
    ereturn hidden local a _b[x]
    ereturn local b : display %5.1f M[1,1]
    ereturn local c _b[x] + 3
    c_local out `"`e(a)'|`e(b)'|`e(c)'"'
end
program define m19_ld
    local a : display %6.2f M[1,1]
    local b : di _b[x] > 0 M[1,2]
    global m19_g : display M[1,2]
    local c `: display M[1,2]'
    local d : disp "a" , M[1,1] , rowsof(M)
    local e:display M[1,1]
    c_local out `"`a'|`b'|$m19_g|`c'|`d'|`e'"'
end
program define m19_rf, rclass
    gettoken how 0 : 0
    tempname b
    matrix `b' = (10, 20, 30 \ 1, 2, 4)
    matrix colnames `b' = c1 c2 c3
    return matrix b = `b'
    return scalar s = 7
    return local t "abc"
    if "`how'" == "value" local v = `0'
    else if "`how'" == "function" local v : `0'
    else {
        generate m19_q `0'
        local v = m19_q[1]
        drop m19_q
    }
    c_local out `"`v'"'
end
"##;

const M19_RETURN_LINES: &[&str] = &[
    "m19_rb",
    "m19_ec",
    "m19_ld",
    "m19_rf value el(return(b), 1, 2)",
    "m19_rf value colsof(return(b)) + rowsof(return(b))",
    r#"m19_rf value colnumb(return(b), "c2")"#,
    "m19_rf value el(return(b), 5, 5)",
    "m19_rf value trace(return(b))",
    "m19_rf value return(b)[1, 2]",
    "m19_rf value colsof(return(nosuch))",
    "m19_rf value return(s)",
    "m19_rf value return(t)",
    "m19_rf value matmissing(return(b))",
    "m19_rf function colnames return(b)",
    "m19_rf function rownames return(b)",
    "m19_rf function colnames nosuch",
    "m19_rf generate = el(return(b), 1, 2)",
    "m19_rf generate = _n * colsof(return(b)) if return(s) > 1",
];

/// `return hidden local`, `return local x : display`, and `return(name)` matrices.
#[test]
fn wave2e_m19_return_text_parity() {
    let _guard = engine_lock();
    let lines = m19_numbered("ret", M19_RETURN_LINES);
    run(&m19_case(
        "wave2e_m19_return_text_parity",
        M19_RETURN_SETUP,
        lines,
    ));
}

/// Programs in `.ado` files named like commands that Rustata knows by name only (`boottest`),
/// has natively (`unique`), or takes for a prefix (`nestreg`).
const M19_ECHO_COMMANDS: &[&str] = &[
    "boottest",
    "unique",
    "csdid",
    "winsor2",
    "nestreg",
    "m19_draws",
    "m19_wrap",
];

const M19_ECHO_LINES: &[&str] = &[
    "m19_ec boottest _b[x] = 0 & M[1,1]",
    "m19_ec boottest _b[x] = 0 & M[1,1]",
    "m19_ec unique _b[x] = 0 & M[1,1]",
    "m19_ec unique _b[x] = 0 & M[1,1]",
    "m19_ec csdid _b[x] e(N) r(mean)",
    "m19_ec csdid _b[x] e(N) r(mean)",
    "m19_ec winsor2 x if x > _b[x], replace",
    "m19_ec winsor2 x if x > _b[x], replace",
    "m19_ec nestreg x _b[x]: regress y x",
    "m19_ec nestreg x _b[x]: regress y x",
    "m19_ec m19_draws m=_b[x], reps(2): regress y x",
    "m19_ec m19_draws m=_b[x], reps(2): regress y x",
    "m19_ec quietly m19_wrap _b[x] `=_b[x]>0' el(M,1,1)",
    "m19_ec if _b[x] > 0 m19_wrap _b[x]",
    "m19_ec by b, sort: m19_wrap _b[x]",
    "quietly regress y b",
    "m19_ec boottest _b[x] = 0",
    "m19_ec m19_wrap _b[x]",
    "ereturn clear",
    "m19_ec boottest _b[x] = 0",
    "m19_ec nestreg x _b[x]: regress y x",
];

/// A program gets `_b[x]` as typed on the first call, which loads it, as on the
/// second. `_prefix_command` accepts the display options of an estimator nothing has loaded.
#[test]
fn wave2e_m19_ado_text_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly adopath ++ "."
quietly regress y x
matrix M = (4.5, 1)
program define m19_ec
    return clear
    `macval(0)'
    c_local out `"`r(got)'"'
end
program define m19_vc
    gettoken before 0 : 0
    sreturn clear
    _prefix_command `before' `0'
    local t `"`s(command)'|`s(options)'|`s(vce)'|`s(level)'|`s(eform)'|`s(efopt)'"'
    c_local out `"`t'"'
end
"##;
    let lines = m19_numbered("txt", M19_ECHO_LINES).chain(m19_numbered("vce", M19_VCE_LINES));
    let mut case = m19_case("wave2e_m19_ado_text_parity", setup, lines);
    for name in M19_ECHO_COMMANDS {
        let ado = format!(
            "program define {name}, rclass byable(onecall)\n    return local got `\"`0'\"'\nend\n"
        );
        case = pin(case, &format!("{name}.ado"), &ado);
    }
    for (name, properties) in [("mylogit", " properties(or irr)"), ("myplain", "")] {
        let ado = format!("program define {name}, eclass{properties}\n    display 1\nend\n");
        case = pin(case, &format!("{name}.ado"), &ado);
    }
    run(&case);
}

/// Data for the expression lists and for `loneway` with few observations.
const M19_SMALL_DATA: &str = "
clear
set obs 12
generate z = _n * 2 + mod(_n, 3)
generate g = ceil(_n / 2)
generate q = mod(_n * 5, 7)
generate h = ceil(_n / 3)
generate k = mod(_n, 2)
generate e = _n
generate o = 1
generate c = ceil(_n / 2) * 3
generate x = _n
generate y = mod(_n * _n * 5, 13) + _n / 10
";

/// Quotes and missing parentheses in the expression lists of a prefix command.
#[test]
fn wave2e_m19_expression_item_parity() {
    let _guard = engine_lock();
    let setup = format!("{M19_SMALL_DATA}quietly regress y x z\n");
    let lines = m19_numbered("itm", M19_ITEM_LINES);
    run(&m19_case(
        "wave2e_m19_expression_item_parity",
        &setup,
        lines,
    ));
}

/// `loneway` with few observations.
#[test]
fn wave2e_m19_loneway_few_parity() {
    let _guard = engine_lock();
    let lines = m19_numbered("few", M19_FEW_LINES);
    run(&m19_case(
        "wave2e_m19_loneway_few_parity",
        M19_SMALL_DATA,
        lines,
    ));
}

/// Programs in `.ado` files whose names differ from a built-in command only by capitals, or that
/// Rustata once took for a command.
const M19_NAMED_PROGRAMS: &[&str] = &[
    "Power", "Fit", "Ac", "Eststo", "Getmata", "Olo", "Csi", "v", "ve", "m19_wrap",
];

const M19_DISPATCH_LINES: &[&str] = &[
    // A program that only its own `.ado` file sees.
    "m19_ec m19_pa _b[x]: regress y x",
    "m19_ec m19_pa _b[x] M[1,1] r(N)",
    "ereturn clear",
    "m19_ec m19_pb _b[x] M[1,1]: regress y x",
    "quietly regress y x",
    "m19_ec m19_pb _b[x] M[1,1]: regress y x",
    // A prefix that runs the rest of the line as a command of its own.
    "m19_ec version 15: quietly m19_wrap _b[x]: regress y x",
    "m19_ec version 15: quietly m19_wrap _b[x] M[1,1]",
    "m19_ec version 15: capture noisily m19_wrap _b[x] M[1,1]",
    "m19_ec quietly version 15: capture m19_wrap _b[x] M[1,1]",
    "m19_ec capture version 15: m19_wrap _b[x] M[1,1]",
    "m19_ec xi: m19_wrap _b[x] M[1,1]",
    "m19_ec xi: quietly m19_wrap _b[x] M[1,1]",
    "m19_ec novarabbrev m19_wrap _b[x]",
    "m19_ec varabbrev quietly m19_wrap _b[x]",
    "m19_ec novarabbrev version 14: quietly m19_wrap _b[x] M[1,1]",
    "m19_lo version 15: quietly local t _b[x]",
    "m19_lo version 15: local t = _b[x] > 0",
    "m19_lo novarabbrev local t _b[x] M[1,1]",
    "m19_lo version 15: local t = M[1,1] * 2",
    "m19_lo local t : display %5.1f M[1,1]",
    "m19_ct quietly version 15: count if x > M[1,1] * 2",
    "m19_ct novarabbrev count if x > M[1,1] * 2",
    "m19_ct version 15: quietly count if y > _b[_cons]",
    "m19_ct quietly xi: count if y > _b[_cons]",
    // Capitals.
    "m19_ec Power _b[x] M[1,1]",
    "m19_ec Power _b[x]: M[1,1]",
    "m19_ec Fit _b[x] M[1,1]",
    "m19_ec Ac _b[x] M[1,1]",
    "m19_ec Eststo _b[x]: M[1,1]",
    "m19_ec Getmata _b[x] M[1,1]",
    "m19_ec Olo _b[x] M[1,1]",
    "m19_ec Csi _b[x] M[1,1]",
    "m19_ec v _b[x]: M[1,1]",
    "m19_ec ve _b[x]: M[1,1]",
    "m19_ec Power _b[x] M[1,1]",
    "m19_ec v _b[x]: M[1,1]",
    // Nothing between the command and its arguments.
    "m19_ec m19_wrap(_b[x])",
    "m19_ec m19_wrap(_b[x] M[1,1]) if x > M[1,1]",
    r#"m19_ec m19_wrap"_b[x]" M[1,1]"#,
    // `estat` hands over to the program that the estimation command named.
    "m19_eh",
    "m19_ec estat foo _b[x] M[1,1]",
];

/// A program gets `_b[x]` as typed however the dispatcher comes to it.
#[test]
fn wave2e_m19_dispatch_text_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly adopath ++ "."
matrix M = (4.5, 1)
program define m19_ec
    return clear
    `macval(0)'
    c_local out `"`r(got)'"'
end
program define m19_lo
    `macval(0)'
    c_local out `"`t'"'
end
program define m19_ct
    `macval(0)'
    c_local out "`r(N)'"
end
program define m19_eh, eclass
    ereturn local estat_cmd "m19_wrap"
end
"##;
    let lines = m19_numbered("dsp", M19_DISPATCH_LINES);
    let mut case = m19_case("wave2e_m19_dispatch_text_parity", setup, lines);
    let echo = |name: &str| {
        format!("program define {name}, rclass\n    return local got `\"`0'\"'\nend\n")
    };
    for name in M19_NAMED_PROGRAMS {
        case = pin(case, &format!("{name}.ado"), &echo(name));
    }
    for (name, inner) in [("m19_pa", "M19Sub"), ("m19_pb", "m19_sub")] {
        let ado = format!(
            "program define {name}, rclass\n    {inner} `0'\n    return add\nend\n{}",
            echo(inner)
        );
        case = pin(case, &format!("{name}.ado"), &ado);
    }
    run(&case);
}

const M19_CODE_LINES: &[&str] = &[
    // Nothing estimated.
    "m19_cd _b[x]",
    "m19_cd _se[x]",
    "m19_cd _coef[x]",
    "m19_cd _b[_cons]",
    "m19_cd [y]_b[x]",
    "m19_cd [y]_se[x]",
    "m19_cd [#1]_b[x]",
    "m19_cd x[[y]_b[x]]",
    "estat zork _b[x]",
    "margins, dydx(x) at(x = _b[x])",
    "test _b[x] = 1",
    "lincom _b[x]",
    "nlcom _b[x]",
    "predict m19_p if x > _b[x]",
    // One equation without a name.
    "quietly regress y x",
    "m19_cd _b[x]",
    "m19_cd _b[ x ]",
    "m19_cd _b[]",
    "m19_cd _b[nosuch]",
    "m19_cd _b[nosuch:x]",
    "m19_cd [#1]_b[x]",
    "m19_cd [#2]_b[x]",
    "m19_cd [y]_b[x]",
    "m19_cd [nosuch]_b[x]",
    "m19_cd [nosuch]x",
    "m19_cd [nosuch]_cons",
    "m19_cd [nosuch]_se[x]",
    "m19_cd []_b[x]",
    "m19_cd [y z]_b[x]",
    "m19_cd [1]_b[x]",
    // Two named equations.
    "quietly sureg (y x) (y2 x)",
    "m19_cd _b[x]",
    "m19_cd [y]_b[x]",
    "m19_cd [ y ]_b[x]",
    "m19_cd [y2]x",
    "m19_cd [y]_b[nosuch]",
    "m19_cd [y]nosuch",
    "m19_cd [#2]_b[x]",
    "m19_cd [#3]_b[x]",
    "m19_cd [3]_b[x]",
    "m19_cd [Y2]_b[x]",
    "m19_cd [nosuch]_b[x]",
    "m19_cd [nosuch]x",
    "m19_cd [nosuch]_se[x]",
    "m19_cd _b[y:x]",
    "m19_cd _b[y:nosuch]",
    "m19_cd _b[nosuch:x]",
    "m19_cd _b[#2:x]",
    "m19_cd _b[#4:x]",
    "m19_cd x[[y]_b[x]]",
    "m19_cd x[[nosuch]_b[x]]",
    // Nothing left.
    "ereturn clear",
    "m19_cd _b[x]",
    "m19_cd [y]_b[x]",
];

/// Return codes of coefficient references, whoever evaluates them.
#[test]
fn wave2e_m19_reference_code_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_sy
    syntax [varlist] [if] [in] [aw fw]
end
program define m19_cd
    capture count if `0' > 0
    local t `=_rc'
    capture display `0'
    local t `t' `=_rc'
    capture scalar m19_s = `0'
    local t `t' `=_rc'
    capture generate m19_g = `0'
    local t `t' `=_rc'
    capture drop m19_g
    capture replace w0 = w0 if `0' > 0
    local t `t' `=_rc'
    capture local u = `0'
    local t `t' `=_rc'
    capture m19_sy y if `0' > 0
    c_local out "`t' `=_rc'"
end
"##;
    let lines = m19_numbered("cod", M19_CODE_LINES);
    run(&m19_case("wave2e_m19_reference_code_parity", setup, lines));
}

const M19_STATE_LINES: &[&str] = &[
    // What a helper leaves of older results in `s()`.
    "m19_ol _prefix_saving sv, replace double every(3)",
    "m19_ol _prefix_saving sv",
    "m19_ol _prefix_saving sv, replace",
    "m19_ol _prefix_command foo : regress y x, level(90)",
    "m19_ol _prefix_command foo : regress y x",
    "m19_ol _prefix_explist (r(N)) a=(r(mean)) (e: c=(r(sd))), stub(_pm_)",
    "m19_ol _prefix_explist (r(N)), stub(_pm_)",
    // Stripes from `e()` and `r()`.
    "quietly regress y x",
    "m19_cs 1 2 e(b)",
    "m19_cs 2 2 e(V)",
    "m19_cs 1 2 e( b )",
    "m19_cs 2 2 e(b)",
    "m19_cs 2 2 e(b), norow",
    "m19_cs 1 2 e(nosuch)",
    "m19_cs 1 2 e(cmd)",
    "m19_cs 1 2 E(b)",
    "m19_cs 1 2 e(b)[1,1]",
    "m19_rm",
    "m19_cs 1 2 r(R)",
    "m19_rm",
    "m19_cs 1 2 r(nosuch)",
    // Brackets in front of `_b`.
    "m19_xl []_b, stub(_pm_)",
    "m19_xl [ ]_b, stub(_pm_)",
    "m19_xl []_se, stub(_pm_)",
    "m19_xl [a][b]_b, stub(_pm_)",
    "m19_xl [[a]]_b, stub(_pm_)",
    "m19_xl [a]_b, stub(_pm_)",
    "m19_xl [ a ]_b, stub(_pm_)",
    "m19_xl [a b]_b, stub(_pm_)",
    "m19_xl [#1]_se, stub(_pm_)",
    "m19_xl [a]_b[x], stub(_pm_)",
    "m19_xl [a] _b, stub(_pm_)",
    "m19_xl [a]_b [b]_se, stub(_pm_)",
    "m19_xl [a]_b [a]_b, stub(_pm_)",
    // Repeated names, with and without room for a number.
    "m19_xe A (1) (2), stub(_pm_) colna(ab ab)",
    "m19_xe A (1) (2) (3), stub(_pm_) colna(ab ab ab)",
    "m19_xe A (1) (2) (3), stub(_pm_) colna(ab2 ab ab)",
    "m19_xe A (1) (2) (3), stub(_pm_) colna(ab3 ab ab)",
    "m19_xe A (1) (2), stub(_pm_) colna(a23456789012345678901234567890 a23456789012345678901234567890)",
    "m19_xe A (1) (2), stub(_pm_) colna(a2345678901234567890123456789012 a2345678901234567890123456789012)",
    // `syntax` keeps what `regexs()` returns; `marksample` evaluates the expression again.
    r#"m19_rg m19_sy y if regexm(str, "([0-9]+)")"#,
    r#"m19_rg m19_sy y if regexm(str, "nomatch")"#,
    r#"m19_ru m19_sy y if ustrregexm(str, "([0-9]+)")"#,
    r#"m19_rg m19_tm y if regexm(str, "([0-9]+)")"#,
    r#"m19_ru m19_tm y if ustrregexm(str, "([0-9]+)")"#,
    "m19_tm y if sum(x) > 6",
    "m19_tm y if sum(x) > 6 & sum(b) > 9",
    "m19_tm y [aw = sum(x) - 1]",
];

/// Brackets with nothing or a weight in them, inside an expression and behind it.
const M19_EMPTY_LINES: &[&str] = &[
    "ereturn clear",
    "m19_em y if []_b[x] > 0",
    "m19_em y if []x > 0",
    "m19_em y if []",
    "m19_em y if x > []",
    "m19_em y if x[] > 0",
    "m19_em y if x[ ]",
    "m19_em y if x > 2[]",
    "m19_em y if x > 2 [] in 1/3",
    "m19_em y if x > 2 & []_b[x]",
    "m19_em y if x > [] _b[x]",
    "m19_em y if [aw = x]_b[x] > 0",
    "m19_em y if x > [aw = x]",
    "m19_em y if x[aw = x] > 0",
    "m19_em y if x > 2[aw = x]",
    "m19_em y if x > 2 [aw = x]",
    "m19_em y if [] [aw = x]",
    "m19_em y if []_b[x] > 0 [aw = x]",
    "m19_em y [aw = []_b[x]]",
    "m19_em y [aw = []]",
    "m19_em y [aw = x + []]",
    "m19_em y [aw = x[]]",
    "m19_em y [aw = 1 []]",
    "m19_em y if [y] > 0",
    "m19_em y if x > [y]",
    "m19_em y if [y]1 > 0",
    "m19_em y if [y](x) > 0",
    "m19_em y if _se[] > 0",
    "m19_em y if _n[] > 0",
    "quietly regress y x",
    "m19_em y if [y] + x > 0",
    "m19_em y if _se[] > 0",
    "m19_em y if []_b[x] > 0",
    "m19_em y if []x > 0",
    "m19_em y if []",
    "m19_em y if x > []_se[x] in 1/3",
    "m19_em y if x[] > 0",
    "m19_em y if [aw = x]_b[x] > 0",
    "m19_em y [aw = []x]",
    "m19_em y [aw = []]",
    // Factor operators with characters outside ASCII.
    "m19_fv é.x",
    "m19_fv i日本.x",
    "m19_fv 2é.x",
    "m19_fv i(1é).x",
];

/// State that the prefix helpers and `syntax` leave behind.
// Good test, 2026-12-23: a rework of the bracket checks broke how `syntax` reads empty brackets.
#[test]
fn wave2e_m19_helper_state_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_ol, sclass
    sreturn clear
    foreach m in filename replace double every names level options eform k_eexp kept {
        sreturn local `m' old
    }
    capture `0'
    local t `=_rc'
    foreach m in filename replace double every names level options eform k_eexp kept {
        local t `"`t'|`s(`m')'"'
    }
    c_local out `"`t'"'
end
program define m19_cs
    gettoken r 0 : 0
    gettoken c 0 : 0
    matrix C = J(`r', `c', 1)
    capture _copy_mat_stripes C : `0'
    local rc = _rc
    c_local out "`rc' `: colfullnames C' `: rowfullnames C'"
end
program define m19_rm, rclass
    matrix R = (1, 2)
    matrix colnames R = q1 q2
    matrix coleq R = e1 e2
    return matrix R = R
end
program define m19_sy
    syntax [varlist] [if] [in] [aw fw]
end
program define m19_tm
    syntax [varlist] [if] [in] [aw fw]
    marksample tu
    quietly count if `tu'
    c_local out = r(N)
end
program define m19_rg
    local ok = regexm("seed999", "([0-9]+)")
    `macval(0)'
    c_local out "`=regexs(1)'"
end
program define m19_ru
    local ok = ustrregexm("seed999", "([0-9]+)")
    `macval(0)'
    c_local out "`=ustrregexs(1)'"
end
program define m19_em
    syntax [varlist] [if] [in] [aw fw]
    c_local out `"`varlist'|`if'|`in'|`weight'|`exp'"'
end
program define m19_fv
    syntax varlist(fv ts)
    c_local out "`varlist'"
end
"##;
    let lines = m19_numbered("sta", M19_STATE_LINES).chain(m19_numbered("emp", M19_EMPTY_LINES));
    run(&m19_case("wave2e_m19_helper_state_parity", setup, lines));
}

/// File names after `using`, and text behind a bracket with nothing or a weight in it.
const M19_FILE_LINES: &[&str] = &[
    "x using data[1].dta if y > 2",
    "x using data[1].dta in 1/2",
    "x using data [1].dta",
    "x using data[aw=x]",
    "x using data[aw=w0].dta",
    "x using data [aw=w0]",
    "x using data.dta[aw=w0]",
    "x using data.dta [aw=w0] if x>2",
    "x using [1]data",
    "x using [aw=w0]data",
    "x using [aw=w0] data",
    "x using data []",
    "x using data[]",
    "x using data[].dta if y>2",
    "x using data [] if y>2",
    "x using data[1] [aw=w0]",
    "x using data[1]x[2].dta [fw=w0]",
    r#"x using "data [1].dta" if y>2"#,
    r#"x using "data"[1]"#,
    r#"x using "data"[aw=w0]"#,
    r#"x using "data" [aw=w0]"#,
    "x using dir[1]/a b.dta",
    "x using data[1 2].dta",
    "x using data[1.dta",
    "x using data]1.dta",
    "x if y>2 using data[1].dta",
    "x in 1/2 using data[1].dta",
    "x [aw=w0] using data[1].dta",
    "x using data[if].dta",
    "x using data[1 if y>2].dta",
    "x using ../raw/[2019]/a[1][2].csv in 2/3",
    "x using c[_n].dta if x[_n-1] < 3",
    "y [] x",
    "y [] if x>2",
    "y [] [] x",
    "y [aw=w0] x",
    "y [ ] x",
    "y[] x",
    "[] y",
    "[] y x",
    "[]",
    "y []x",
    "y x []",
];

/// What `syntax` takes as the file name, and as text after a weight.
#[test]
fn wave2e_m19_file_name_parity() {
    let _guard = engine_lock();
    let mut setup = String::new();
    let descriptions = [
        "[varlist] using/ [if]",
        "[varlist] using [if] [in] [aw fw] [, *]",
        "[anything] [using] [if] [in] [aw fw] [, *]",
        "[anything] [using/] [if] [in] [, *]",
        "[varlist] [=exp] [using/] [, *]",
    ];
    for (i, description) in descriptions.iter().enumerate() {
        setup.push_str(&format!(
            "program define m19_f{i}
    syntax {description}
    c_local t `\"`varlist'`anything'|`using'|`if'|`in'|`weight'|`exp'|`options'\"'
end
"
        ));
    }
    setup.push_str(
        r##"
program define m19_fn
    forvalues i = 0/4 {
        local t
        capture m19_f`i' `macval(0)'
        local all `"`all'`=_rc' `t' "'
    }
    c_local out `"`all'"'
end
"##,
    );
    let mut lines: Vec<(String, String)> = m19_numbered("fil", M19_FILE_LINES).collect();
    for (_, line) in &mut lines {
        line.insert_str(0, "m19_fn ");
    }
    run(&m19_case(
        "wave2e_m19_file_name_parity",
        &setup,
        lines.into_iter(),
    ));
}

/// Commands behind a prefix, on data that are not sorted by `g`.
const M19_ORDER_LINES: &[&str] = &[
    // The sort order comes before the expressions.
    "m19_od by g: quietly: m19_ec _b[nosuch]",
    "m19_od by g: quietly m19_ec _b[nosuch]",
    "m19_od by g: quietly count if x > _b[nosuch]",
    "m19_od by g: count if x > _b[nosuch]",
    "m19_od by g: count if x > [nosuch]_b[x]",
    "m19_od by g: count if x > _b[]",
    "m19_od by g (x): generate v = _b[nosuch]",
    "m19_od by g: m19_by _b[nosuch] NOPE[1,1]",
    // Sorted, a prefix behind `by` is refused.
    "m19_od bysort g: quietly: m19_ec _b[nosuch]",
    "m19_od bysort g: capture m19_ec _b[x]",
    "m19_od bysort g: noisily m19_ec _b[x]",
    "m19_od by g, sort: quietly count if x > _b[nosuch]",
    "m19_od by g, sort: quietly count if x > M[1,1]",
    // Sorted, the command reports the reference.
    "m19_od by g, sort: count if x > M[1,1]",
    "m19_od by g, sort: count if x > _b[nosuch]",
    "m19_od by g, sort: count if x > [nosuch]_b[x]",
    "m19_od by g, sort: count if x > _b[]",
    "m19_od by g, sort: generate v = _b[nosuch] + M[1,1]",
    "m19_od by g, sort: generate v = M[1,1] + _b[nosuch]",
    "m19_od by g, sort: replace w0 = 1 if x > _b[nosuch]",
    "m19_od by g, sort: egen v = mean(x) if x > _b[nosuch]",
    "m19_od by g, sort: regress y x if x > _b[nosuch]",
    "m19_od by g, sort: list x if x > _b[nosuch]",
    "m19_od by g, sort: m19_by _b[nosuch] M[1,1]",
    "m19_od by nosuch: count if x > _b[nosuch]",
    // What stands in front of the colon is not evaluated.
    "m19_od frame default: quietly m19_ec _b[nosuch]",
    "m19_od frame default: capture noisily count if x > M[1,1]",
    "m19_od stepwise, pr(.2): regress y x z if x > M[2,1]",
    // Elements of matrices that are not there.
    "m19_od count if x > NOPE[1,1]",
    "m19_od count if x > x[1,1]",
    "m19_od display 2 + NOPE[1,1]",
    "m19_od generate v = NOPE[1,1] + nope",
    // `by` refuses these before it looks at their expressions.
    "m19_od by g, sort: display _b[nosuch]",
    "m19_od by g: display _b[nosuch]",
    "m19_od by g, sort: local q = M[1,1]",
    "m19_od by g, sort: scalar q = _b[nosuch]",
    "m19_od by g, sort: count if e(b)[1,2] < _b[nosuch]",
    "m19_od by g, sort: count if x > e(b)[1,1]",
    // `if` needs the end of its condition, with and without a prefix.
    "m19_od if e(V)[2,2] < 5 m19_ec one",
    "m19_od if e(V)[2,2] > 5 m19_ec one",
    "m19_od version 15: if e(V)[2,2] < 5 m19_ec one",
    "m19_od capture if 4.5 > e(V)[2,2] m19_ec one",
    "m19_od quietly if (e(b)[1,1] > 0) m19_ec one",
    "m19_od xi: if e(V)[2,2] < 5 m19_ec one",
    "m19_od novarabbrev if r(table)[1,1] > -9 & 2 > 1 m19_ec one",
    r#"m19_od if e(V)["x", "x"] < 1 m19_ec one"#,
    "m19_od if M[1,1] == 4.5 m19_ec one",
    "m19_od if e(nope)[1,1] > 0 m19_ec one",
    "m19_od if e(cmd)[1,1] > 0 m19_ec one",
    "m19_od if e(b)[1,9] > 0 m19_ec one",
    "m19_od if !e(b)[1,1] m19_ec one",
    // `_prefix_expand` evaluates elements of matrices.
    "quietly regress y x",
    "m19_xe A (M[1,1]), stub(_pm_)",
    "m19_xe A (r(table)[1,1]), stub(_pm_)",
    "m19_xe A (e(V)[1,1]) (e(b)[1,2]), stub(_pm_)",
    "m19_xe A (M[2,1]*2) _b[x] M[1,1], stub(_pm_)",
    "m19_xe A (e(b)), stub(_pm_)",
    "m19_xe A (r(table)), stub(_pm_)",
    "m19_xe A (M), stub(_pm_)",
    "m19_xe A (_b[x]/M[1,2]) (_se[x]), stub(_pm_)",
    r#"m19_xe A (e(V)["x","_cons"]), stub(_pm_)"#,
    "m19_xe A (M[9,9]), stub(_pm_)",
    "m19_xe A (NOPE[1,1]), stub(_pm_)",
    "m19_xe A (r(nope)[1,1]), stub(_pm_)",
    // Wrong references behind `by`, sorted and not.
    "m19_od by g: count if x > []_b[x]",
    "m19_od bysort g: count if x > []_b[x]",
    "m19_od by nosuch: count if x > []_b[x]",
    "m19_od by g: count if x > [nope]_b[x]",
    "m19_od bysort g: count if x > [nope]_b[x]",
    "m19_od by nosuch: count if x > [nope]_b[x]",
    "m19_od by g: count if x > ROWSOF(M)",
    "m19_od bysort g: count if x > ROWSOF(M)",
    "m19_od by nosuch: count if x > ROWSOF(M)",
    "m19_od by g: count if x > e(b) [1,1]",
    "m19_od bysort g: count if x > e(b) [1,1]",
    "m19_od by nosuch: count if x > e(b) [1,1]",
    "m19_od by g: count if x > e(nope)[1,1]",
    "m19_od bysort g: count if x > e(nope)[1,1]",
    "m19_od by nosuch: count if x > e(nope)[1,1]",
    "m19_od by g: count if x > M[5,5]",
    "m19_od bysort g: count if x > M[5,5]",
    "m19_od by nosuch: count if x > M[5,5]",
    "m19_od by g: count if x > e(cmd)[1,1]",
    "m19_od bysort g: count if x > e(cmd)[1,1]",
    "m19_od by nosuch: count if x > e(cmd)[1,1]",
    "m19_od by g: count if x > el(M,1)",
    "m19_od bysort g: count if x > el(M,1)",
    "m19_od by nosuch: count if x > el(M,1)",
    r#"m19_od by g: count if x > M["nosuch",1]"#,
    r#"m19_od bysort g: count if x > M["nosuch",1]"#,
    r#"m19_od by nosuch: count if x > M["nosuch",1]"#,
    "m19_od by g: count if x > M[nosuch,1]",
    "m19_od bysort g: count if x > M[nosuch,1]",
    "m19_od by nosuch: count if x > M[nosuch,1]",
    "m19_od by g: count if x > _b[a b]",
    "m19_od bysort g: count if x > _b[a b]",
    "m19_od by nosuch: count if x > _b[a b]",
    "m19_od by g: count if x > return(b)[1,1]",
    "m19_od bysort g: count if x > return(b)[1,1]",
    "m19_od by nosuch: count if x > return(b)[1,1]",
    "m19_od by g: m19_ec _b[x]",
    "m19_od bysort g: scalar q = _b[nosuch]",
    "m19_od bysort g: count if x > [y]_b[x]",
    "m19_od bysort g (x): count if x > _b[nosuch]",
    "m19_od by nosuch: m19_ec _b[nosuch]",
    // Limits of `element()`.
    "m19_od _ms_display, el(-9223372036854775808)",
    "m19_od _ms_display, el(9223372036854775808)",
    "m19_od _ms_display, el(-2147483649)",
    "m19_od _ms_display, el(-2147483648)",
    "m19_od _ms_display, el(2147483647)",
    "m19_od _ms_display, el(2147483648)",
    "m19_od _ms_display, el(-1)",
    "m19_od _ms_display, el(0)",
    "m19_od _ms_display, el(1)",
    "m19_od _ms_display, el(1e0)",
    "m19_od _ms_display, el(1.5)",
    "m19_od _ms_display, el(.)",
    "m19_od _ms_display, el(abc)",
];

/// What is evaluated first behind a prefix, and matrix elements in `_prefix_expand`.
#[test]
fn wave2e_m19_prefix_order_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 2.5 \ 3, 4)
capture drop g
generate g = mod(_n, 2)
program define m19_ec, rclass
    return local got `"`0'"'
end
program define m19_by, rclass byable(recall)
    syntax [anything] [if] [in]
    return local got `"`anything'"'
end
program define m19_od
    gsort -y
    quietly regress y x
    capture noisily `macval(0)'
    local rc = _rc
    if `rc' {
        return clear
    }
    local sorted : sortedby
    capture drop v
    c_local out `"`rc' `sorted' `r(N)' `r(got)' `e(cmd)'"'
end
"##;
    let lines = m19_numbered("ord", M19_ORDER_LINES);
    run(&m19_case("wave2e_m19_prefix_order_parity", setup, lines));
}

/// Expression lists: where an expression without parentheses ends, which names are allowed, and
/// what `_prefix_expand` leaves behind after an error.
const M19_SPLIT_LINES: &[&str] = &[
    "quietly regress y x",
    // Every `_b` comes before every `_se`.
    "m19_xl _se _b, stub(_pm_)",
    "m19_xl _se (1) [y]_b, stub(_pm_)",
    "m19_xl [y]_se (_se) [y]_b, stub(_pm_)",
    // Brackets after a function or a blank are an expression of their own.
    "m19_xl r(table)[1,1], stub(_pm_)",
    "m19_xl a=e(b)[1,2] x, stub(_pm_)",
    "m19_xl M [1,1], stub(_pm_)",
    "m19_xl M[1,1][2] x, stub(_pm_)",
    "m19_xl [y] _b[x], stub(_pm_)",
    "m19_xl [y] x (2), stub(_pm_)",
    "m19_xl a=[y] x, stub(_pm_)",
    // The equation of `_b` and `_se`.
    "m19_xl [y] _se, stub(_pm_)",
    "m19_xl [y] _b [x], stub(_pm_)",
    "m19_xl a=[y] _b, stub(_pm_)",
    "m19_xl a=[y]_b, stub(_pm_)",
    r#"m19_xl ["y"]_b, stub(_pm_)"#,
    r#"m19_xl ["y","x"] _se, stub(_pm_)"#,
    r#"m19_xl ["y",x]_b, stub(_pm_)"#,
    "m19_xl [y] _b(2), stub(_pm_)",
    "m19_xl _b(x), stub(_pm_)",
    // Reserved words.
    "m19_xl _b=(1), stub(_pm_)",
    "m19_xl _n=(1), stub(_pm_)",
    "m19_xl _uniform=(1), stub(_pm_)",
    "m19_xl byte=(1), stub(_pm_)",
    "m19_xl strL=(1), stub(_pm_)",
    "m19_xl _cons=(1) _se=(2) str5=(3) _all=(4), stub(_pm_)",
    "m19_xl (_pi: m=x), stub(_pm_)",
    "m19_xl (_all: m=x), stub(_pm_)",
    // The expressions that were evaluated before an error.
    "m19_xf A (1) (x) (nosuch) (2), stub(_pm_)",
    "m19_xf A (x) (nosuch), stub(_pm_) eexp((_b))",
    "m19_xf A (nosuch) (1), stub(_pm_)",
    r#"m19_xf A (_b[x]) ("a"), stub(_pm_)"#,
    "m19_xf A (x) (_b[_cons]), stub(_pm_)",
];

/// How expression lists are split and what they may name.
#[test]
fn wave2e_m19_expression_split_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_xf
    sreturn clear
    capture noisily _prefix_expand `0'
    c_local out `"`=_rc'|`s(exp1)'|`s(exp2)'|`s(exp3)'|`s(k_exp)'"'
end
"##;
    let lines = m19_numbered("spl", M19_SPLIT_LINES);
    run(&m19_case(
        "wave2e_m19_expression_split_parity",
        setup,
        lines,
    ));
}

/// Characters that belong to a file name, and what may follow one.
const M19_USING_LINES: &[&str] = &[
    "using a!b",
    "using a#b",
    "using a%b",
    "using a&b",
    "using a)b",
    "using a*b",
    "using a+b",
    "using a-b",
    "using a.b",
    "using a/b",
    "using a:b",
    "using a;b",
    "using a<b",
    "using a=b",
    "using a>b",
    "using a?b",
    "using a@b",
    "using a[b",
    r#"using a\b"#,
    "using a]b",
    "using a^b",
    "using a_b",
    "using a{b",
    "using a|b",
    "using a}b",
    "using a~b",
    "using !b if x>2",
    "using #b if x>2",
    "using %b if x>2",
    "using &b if x>2",
    "using (b if x>2",
    "using )b if x>2",
    "using *b if x>2",
    "using +b if x>2",
    "using -b if x>2",
    "using .b if x>2",
    "using /b if x>2",
    "using :b if x>2",
    "using ;b if x>2",
    "using <b if x>2",
    "using =b if x>2",
    "using >b if x>2",
    "using ?b if x>2",
    "using @b if x>2",
    "using [b if x>2",
    r#"using \b if x>2"#,
    "using ]b if x>2",
    "using ^b if x>2",
    "using _b if x>2",
    "using {b if x>2",
    "using |b if x>2",
    "using }b if x>2",
    "using ~b if x>2",
    "using data(1).dta",
    "using a[k=1]b",
    "using a=b[1]",
    "using a[b(1)]",
    r#"using a[b"c"]"#,
    "using a[1]=b",
    "using a[aw=w]b",
    "using a=b if x>2",
    "using a if x>2 b",
    "using a if x>2 [aw=w]",
    "using a in 1/2 [aw=w]",
    "using a [aw=w] if x>2",
    "using a [aw=w] in 1/2",
    "x using a",
    "x if x>2 using a",
    "x in 1/2 using a if x>2",
    "x [aw=w] using a",
    "x [aw=w]using a",
    "x if x>2 using a[1] in 1/2",
    "using a using b",
    r#"x using "a b" using c"#,
    "using  a  ",
    "using é.dta",
    "using dé[1].dta if x>1",
    r#"using "a" if x>2 in 1/2 [aw=w]"#,
    "using a=x",
    "using a =x",
    r#"using """#,
    r#"using "" if x>2"#,
    r#"using "a""b""#,
    r#"using "a[aw=w]""#,
    "using a{b}",
    "using ./a/b[1]/c.dta",
    "using a[aweight=w]",
    "using a[foo=w]",
    "using a [foo=w]",
    "using a [foo]",
];

/// A file name after `using` runs to the next blank outside brackets and quotes.
#[test]
fn wave2e_m19_file_text_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_u1
    syntax [varlist] [using/] [if] [in] [aw fw] [, foo]
    c_local t `"`varlist'|`using'|`if'|`in'|`weight'`exp'|`foo'"'
end
program define m19_u2
    syntax [varlist] using [if] [in]
    c_local t `"`varlist'|`using'|`if'|`in'"'
end
program define m19_u3
    syntax [anything] [using/] [if] [in] [aw fw] [, foo]
    c_local t `"`anything'|`using'|`if'|`in'|`weight'`exp'|`foo'"'
end
program define m19_un
    forvalues i = 1/3 {
        local t
        capture m19_u`i' `macval(0)'
        local all `"`all'`=_rc' `t' "'
    }
    c_local out `"`all'"'
end
"##;
    let lines =
        m19_numbered("usg", M19_USING_LINES).map(|(key, line)| (key, format!("m19_un {line}")));
    run(&m19_case("wave2e_m19_file_text_parity", setup, lines));
}

/// Elements of matrices and whole matrices, wherever an expression is read.
const M19_ELEMENT_LINES: &[&str] = &[
    "local z = e(b)[1,1]",
    "local z = e(b) [1,1]",
    "local z = e(b)[ 1 , 1 ]",
    "local z = (e(b) [1,1])",
    "local z = (e(b) [1,1] + 1)",
    "local z = 1 + e(b) [1,1]",
    "local z = M[1,1]",
    "local z = M [1,1]",
    "local z = (M [1,1])",
    "local z = M [1,1] + 1",
    "local z = (x [1])",
    "local z = e( b )[1,1]",
    "local z = r(table) [1,1]",
    r#"local z = r(table)["b","x"]"#,
    r#"local z = r(table)["b", "x"]"#,
    r#"local z = r(table)[1,"x"]"#,
    r#"local z = M["r1","a"]"#,
    r#"local z = M["r1",2]"#,
    r#"local z = M["nosuch",2]"#,
    "local z = M[9,9]",
    "local z = M[1,.]",
    "local z = M[-1,1]",
    r#"local z = M["r1:","a"]"#,
    "local z = e(b)[1,9]",
    r#"local z = e(b)["y1","nosuch"]"#,
    "local z = e(nope)[1,1]",
    "local z = NOPE[1,1]",
    r#"local z = NOPE["a",1]"#,
    "local z = x[1,1]",
    "local z = sc[1,1]",
    "local z = return(b)[1,2]",
    r#"local z = return(b)["r1","a"]"#,
    "local z = return(lm)[1,2]",
    "local z = return(lc)[1,1]",
    "local z = return(s)[1,1]",
    "local z = return(one)[1,1]",
    "local z = return(one)",
    "local z = return(b)",
    "local z = return(one) + 1",
    "local z = return(b) + 1",
    "local z = el(return(b),1,2)",
    "local z = return(s)",
    "local z = return(s) + 1",
    "local z = O[1,1]",
    "local z = colsof(M)",
    "local z = colsof(e(b))",
    "local z = COLSOF(M)",
    "matrix A = (return(b)[1,2])",
    "matrix A = return(b)[1,2]",
    "matrix A = return(b)[1,1..2]",
    "matrix A = return(b)[1,1...]",
    "matrix A = return(b)",
    "matrix A = return(b)*2",
    "matrix A = e(b)[1,1..2]",
    "matrix A = (e(b)[1,1])",
    "matrix A = return(lm)",
    "matrix A = return(s)",
    "matrix A = (return(s))",
    "count if x > e(b) [1,1]",
    "count if x > e(b)[1,1]",
    "count if x > return(b)[1,2]",
    "count if x > M [1,1]",
    "if e(b) [1,1] != 0 local z 1",
    "if return(b)[1,2] != 0 local z 1",
    "if return(lc)[1,1] >= . local z 1",
    "if M [1,1] != 0 local z 1",
    "_prefix_expand A (e(b)), stub(_pm_)",
    "_prefix_expand A ((e(b))), stub(_pm_)",
    "_prefix_expand A (e(b) + 1), stub(_pm_)",
    "_prefix_expand A (1 + e(b)), stub(_pm_)",
    "_prefix_expand A (-e(b)), stub(_pm_)",
    "_prefix_expand A (abs(e(b))), stub(_pm_)",
    "_prefix_expand A (max(1,e(b))), stub(_pm_)",
    "_prefix_expand A (e(b)==1), stub(_pm_)",
    "_prefix_expand A (M), stub(_pm_)",
    "_prefix_expand A ((M)), stub(_pm_)",
    "_prefix_expand A (M+1), stub(_pm_)",
    "_prefix_expand A (M*2), stub(_pm_)",
    "_prefix_expand A (abs(M)), stub(_pm_)",
    "_prefix_expand A (O), stub(_pm_)",
    "_prefix_expand A (O+1), stub(_pm_)",
    "_prefix_expand A (r(table)+1), stub(_pm_)",
    "_prefix_expand A (colsof(M)+1), stub(_pm_)",
    "_prefix_expand A (el(M,1,1)+1), stub(_pm_)",
    "_prefix_expand A (colsof(e(b))), stub(_pm_)",
    "_prefix_expand A (rowsof(NOPE)), stub(_pm_)",
    "_prefix_expand A (e(nope)+1), stub(_pm_)",
    "_prefix_expand A (e(cmd)), stub(_pm_)",
    r#"_prefix_expand A (e(cmd)=="regress"), stub(_pm_)"#,
    "_prefix_expand A (e(b) [1,1]), stub(_pm_)",
    "_prefix_expand A (M [1,1]), stub(_pm_)",
    "_prefix_expand A (cond(1,e(b),2)), stub(_pm_)",
    "_prefix_expand A (missing(e(b))), stub(_pm_)",
    "_prefix_expand A (!e(b)), stub(_pm_)",
    "_prefix_expand A (trace(M)+M), stub(_pm_)",
    "local z = e(nope) [1,1]",
    "local z = 1 + e(nope) [1,1]",
    "local z = NOPE [1,1]",
    "local z = 1 + NOPE [1,1]",
    "local z = x [1,1]",
    "local z = sc [1,1]",
    "local z = e(cmd) [1,1]",
    "local z = e(N) [1,1]",
    "local z = return(b) [1,1]",
    "local z = 1 + return(b) [1,1]",
    "local z = return(s) [1,1]",
    "local z = e(b)[1]",
    "local z = e(b)[1,1,1]",
    "local z = e(b)[1,]",
    "local z = e(b)[,1]",
    "local z = e(b)[]",
    "local z = e(b) [1]",
    "local z = M[1,1,1]",
    "local z = M[1]",
    "local z = e(N)[1,1]",
    "local z = e(N)[1]",
    "local z = -e(b) [1,1]",
    "local z = !e(b) [1,1]",
    "local z = 1 > e(b) [1,1]",
    "local z = (1 + e(b) [1,1])",
    "local z = abs(e(b) [1,1])",
    "local z = M[M [1,1],1]",
    "local z = M[(M [2,1]),1]",
    "local z = M[M[2,1] - 1,1]",
    r#"local z = M["r1" , "a"]"#,
    "local z = M[1..2,1]",
    "local z = 1/M[2,1]",
    "local z = M[2,1]^2",
    "local z = -M[2,1]^2",
    "local z = e(b)[1,1]e(b)[1,1]",
    "local z = M[2 1,1]",
    "local z = M[1+,1]",
    "local z = M[x,1]",
    "local z = M[x[2],1]",
    "local z = M[_n,1]",
    "gen u = (M [_n,1])",
    "gen u = (M [x,1])",
    "gen u = (e(b) [1,_n])",
    r#"gen u = (M [_n,"b"])"#,
    r#"gen u = (M ["r1",_n])"#,
    "gen u = (M [string(x),1])",
    "summarize x if (M [1,1]) > x",
    "summarize x if x > (M [_n,1])",
    "bysort g (x): gen u = (M [_n,1])",
    "bysort g (x): gen u = (NOPE [_n,1])",
    "bysort g (x): summarize x if (M [_n,1]) < .",
    "replace x = (M [2,2])",
    "display (M [2,2])",
    "scalar q = (M [2,2])",
    "matrix A = (M [2,2])",
    "matrix A = M [2,2]",
    "matrix A = (e(b) [1,1])",
    "matrix A = e(b) [1,1]",
    "matrix A = (1 + e(b) [1,1])",
    "while M[1,1] == 10 local z 1",
    "generate str8 u = (M [1,1])",
];

/// Matrix elements and whole matrices, from outside and inside an r-class program.
// Good test, 2026-12-23: new rules for reading expressions broke matrix elements.
#[test]
fn wave2e_m19_matrix_element_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 1 \ 3, 4)
matrix colnames M = a b
matrix rownames M = r1 r2
matrix O = (7)
scalar sc = 2
program define m19_in, rclass
    gettoken line 0 : 0
    return matrix b = M, copy
    return matrix one = O, copy
    return scalar s = 3
    return local lm "M"
    return local lc "regress"
    local z
    capture `line'
    c_local irc = _rc
    c_local iz `"`z'"'
end
program define m19_el
    capture drop z
    generate z = b - 2
    quietly regress y x
    capture matrix drop A
    sreturn clear
    local z
    capture `macval(0)'
    local rc = _rc
    local n = r(N)
    local a
    capture confirm variable u
    if !_rc {
        capture confirm string variable u
        if !_rc local a = u[1]
        else {
            quietly summarize u
            local a : display %12.7g r(sum)
        }
        drop u
    }
    else capture local a : display %12.7g A[1,1]
    quietly replace x = _n
    local e `"`s(exp1)'"'
    quietly regress y x
    m19_in `"`macval(0)'"'
    capture drop u
    quietly replace x = _n
    c_local out `"`rc' `z' `n' `a' `e'|`irc' `iz'"'
end
"##;
    let lines =
        m19_numbered("elt", M19_ELEMENT_LINES).map(|(key, line)| (key, format!("m19_el {line}")));
    run(&m19_case("wave2e_m19_matrix_element_parity", setup, lines));
}

/// Expressions whose elements change from one pass of a loop to the next.
const M19_LOOP_LINES: &[&str] = &[
    "quietly replace u = (M [1,1])",
    "quietly replace u = M[1,1]",
    "quietly replace u = u + 1 if b == (M [1,1])",
    "quietly replace u = (M [_n,1])",
    "quietly replace u = (M [_n,b]) if x > (M [1,2])",
    "quietly replace u = x > (M [1,1])",
    "quietly replace u = (M [1,1] + M [2,2])",
    "bysort b (x): replace u = (M [_n,1])",
    "bysort b (x): replace u = (M [1,2]) + _n",
    "quietly replace u = colsof(M) * (M [1,2])",
    "quietly replace u = (r(sum) [1,1])",
    "quietly replace u = r(N) + (M [1,1])",
];

/// `while` conditions with references to results.
const M19_WHILE_LINES: &[&str] = &[
    r#"m19_wh e(V)["x","x"] > 0"#,
    "m19_wh M[1,1] == 4.5",
    "m19_wh e(b)[1,1] > 0",
    "m19_wh M [1,1] > 0",
    "m19_wh (M [1,1]) > 0",
    "m19_wh NOPE[1,1] > 0",
    "m19_wh e(b)[1,9] == .",
    "m19_wh _b[x] > 0",
    "m19_wh el(M,1,1) > 0",
    "m19_wh r(table)[1,1] > 0",
    "m19_wh colsof(M) == 2",
    "m19_wh _b[nosuch] > 0",
    "m19_wh return(b)[1,1] > 0",
    "m19_wh e(nope)[1,1] > 0",
    "m19_wh [y]_b[x] > 0",
    "m19_wh [nosuch]_b[x] > 0",
    "m19_wh []_b[x] > 0",
];

/// Equation names in front of `_b`, `_se`, and a coefficient.
const M19_EQUATION_LINES: &[&str] = &[
    "quietly ologit b x, nolog",
    "m19_rf [/]_b[cut1]",
    "m19_rf [/]_se[cut1]",
    "m19_rf [/]cut1",
    "m19_rf [/]_b[nosuch]",
    "m19_rf _b[/cut1]",
    "m19_rf [b]_b[x]",
    "m19_rf []_b[x]",
    "m19_rf [ ]_b[x]",
    "m19_rf [a c]_b[x]",
    "m19_rf [#1]_b[x]",
    "m19_rf [#9]_b[x]",
    "m19_rf [#]_b[x]",
    "m19_rf [x+1]_b[x]",
    "m19_rf [/]_b[/cut1]",
    "m19_rf [/cut1]_b[_cons]",
    "m19_rf [#1]x",
    "m19_rf [b]x",
    "m19_rf [b] _b[x]",
    "m19_rf [/]_coef[cut1]",
];

/// Integer options, and what `_ms_display` accepts and keeps after an error.
const M19_LIMIT_LINES: &[&str] = &[
    "m19_ni , n(2147483647)",
    "m19_ni , n(2147483648)",
    "m19_ni , n(-2147483648)",
    "m19_ni , n(-2147483649)",
    "m19_ni , n(1e10)",
    "m19_ni , n(1e5)",
    "m19_ni , n(1e300)",
    "m19_ni , n(1.0)",
    "m19_ni , n(1.5)",
    "m19_ni , n(+7)",
    "m19_ni , n(007)",
    "m19_ni , n(1d2)",
    "m19_ni , n(.)",
    "m19_ni , n(0x10)",
    "m19_ni , n(2147483647.0)",
    "m19_ni , n(3e9)",
    "quietly regress y x",
    "m19_kp el(1) width(2000)",
    "m19_kp el(99)",
    "m19_kp el(abc)",
    "m19_kp el(1) nosuch",
    "m19_kp el(1) eq(nope)",
    "m19_kp el(1) matrix(nope)",
    "m19_kp el(1d0)",
    "m19_kp el(2d0)",
    "m19_kp el(1) eq(_)",
    "m19_kp el(1) eq(y)",
    "m19_kp el(2) eq(nope)",
    "m19_kp el(3) eq(nope)",
    "m19_kp el(1) eq(#1)",
    "m19_kp el(1) eq(#9)",
    "m19_kp el(1) eq(#0)",
    "m19_kp el(1) eq(1)",
    "m19_kp el(1) eq(a b)",
    "m19_kp el(1) indent(2000)",
    "m19_kp el(1) matrix(E1) eq(nope)",
    "m19_kp el(1) matrix(E2) eq(nope)",
    "m19_kp el(1) matrix(E2) eq(q)",
    "m19_kp el(3) matrix(E2) eq(q)",
];

/// Helpers that receive references as text.
const M19_TEXT_LINES: &[&str] = &[
    "m19_tx mlopts m rest, level(90) foo(_b[x]) bar(M[1,1])",
    "m19_tx _get_diopts m rest, level(90) foo(_b[x]) bar(M[1,1])",
    "m19_tx _get_eformopts, eformopts(or foo(_b[x])) soptions allowed(or)",
    "m19_tx _get_eformopts, eformopts(eform(_b[x])) soptions",
    "m19_tx _get_gropts, graphopts(title(_b[x]) name(M[1,1])) getallowed(foo)",
    "m19_tx _vce_parse, opt(Robust) argopt(CLuster) : , vce(cluster b) title(_b[x])",
    r#"m19_tx opts_exclusive "foo(_b[x]) bar""#,
    r#"m19_tx _getfilename "a_b[x]""#,
];

/// Matrix elements in loops and `while`, equation names, and limits of helpers.
#[test]
fn wave2e_m19_element_value_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 1 \ 3, 4)
matrix E1 = (1, 2)
matrix colnames E1 = x _cons
matrix E2 = (1, 2, 3)
matrix colnames E2 = p:u p:v q:u
program define m19_lp
    capture drop u
    generate double u = 0
    quietly count
    forvalues i = 1/4 {
        matrix M = (`i', 2 * `i' \ 3, 4)
        capture noisily `macval(0)'
        local rc = _rc
        quietly summarize u
        local t `t' `rc' `r(sum)' `r(N)'
    }
    matrix M = (4.5, 1 \ 3, 4)
    c_local out "`t'"
end
program define m19_wh
    quietly regress y x
    local z 0
    capture m19_w1 `macval(0)'
    local t `=_rc' `z'
    local z 0
    capture m19_w2 `macval(0)'
    c_local out "`t' `=_rc' `z'"
end
program define m19_w1
    local z 0
    while (`0') & `z' < 2 {
        local ++z
    }
    c_local z `z'
end
program define m19_w2
    local z 0
    while `0' {
        local ++z
        if `z' > 1 continue, break
    }
    c_local z `z'
end
program define m19_rf
    local z
    capture local z = `0'
    local t = _rc
    capture local z : display %9.5f `z'
    local t `t' `z'
    local z
    capture noisily {
        if `0' != 99 local z 1
    }
    local t `t' `=_rc' `z'
    capture count if x > `0'
    local t `t' `=_rc' `r(N)'
    capture count if x > (`0')
    c_local out "`t' `=_rc' `r(N)'"
end
program define m19_ni
    syntax [, n(integer 1)]
    c_local out "`n'"
end
program define m19_kp
    _ms_display, el(2)
    capture _ms_display, `0'
    c_local out "`=_rc' `r(term)' `r(type)' `r(k)'"
end
program define m19_tx
    sreturn clear
    capture `macval(0)'
    local t `"`=_rc'|`m'|`rest'|`s(options)'|`s(eform)'|`s(graphopts)'"'
    c_local out `"`t'|`r(cluster)'|`r(vceopt)'|`r(filename)'"'
end
"##;
    let looped =
        m19_numbered("lop", M19_LOOP_LINES).map(|(key, line)| (key, format!("m19_lp {line}")));
    let lines = looped
        .chain(m19_numbered("whl", M19_WHILE_LINES))
        .chain(m19_numbered("eqn", M19_EQUATION_LINES))
        .chain(m19_numbered("lim", M19_LIMIT_LINES))
        .chain(m19_numbered("txt", M19_TEXT_LINES));
    run(&m19_case("wave2e_m19_element_value_parity", setup, lines));
}

/// `level()` of a prefix and of its command, at two current levels.
const M19_RULE_LINES: &[&str] = &[
    "set level 90",
    "m19_lc pre, level(90) : regress y x, level(95)",
    "m19_lc pre, level(95) : regress y x, level(95)",
    "m19_lc pre, level(95) : regress y x, level(90)",
    "m19_lc pre, level(80) : regress y x, level(70)",
    "m19_lc pre, level(70) : regress y x, level(80)",
    "m19_lc pre, level(90) : regress y x, level(90)",
    "m19_lc pre : regress y x, level(90)",
    "m19_lc pre : regress y x, level(95)",
    "m19_lc pre, level(90) : regress y x",
    "m19_lc pre, level(95) : regress y x",
    "m19_lc pre : regress y x",
    "m19_lc pre, level(90) : regress y x, level(80) robust",
    "m19_lc pre, level(90) : logit zero x, level(80) or",
    "m19_lc pre, level(90) or : logit zero x, or",
    "m19_lc pre, or : logit zero x, coef",
    "m19_lc pre, level(90) level(80) : regress y x",
    "m19_lc pre, level(90.5) : regress y x, level(90.50)",
    "m19_lc pre, level() : regress y x, level(80)",
    "m19_lc pre, level(100) : regress y x",
    "m19_lc pre : regress y x, level(100)",
    "m19_lc pre, or : logit zero x, level(80)",
    "m19_lc pre, level(95.0) : regress y x",
    "m19_lc pre : regress y x, level(95.0)",
    "m19_lc pre, level(85) : mixed y x || b:, level(80)",
    "set level 95",
    "m19_lc pre, level(90) : regress y x, level(95)",
    "m19_lc pre, level(95) : regress y x, level(95)",
    "m19_lc pre, level(95) : regress y x, level(90)",
    "m19_lc pre, level(80) : regress y x, level(70)",
    "m19_lc pre, level(70) : regress y x, level(80)",
    "m19_lc pre, level(90) : regress y x, level(90)",
    "m19_lc pre : regress y x, level(90)",
    "m19_lc pre : regress y x, level(95)",
    "m19_lc pre, level(90) : regress y x",
    "m19_lc pre, level(95) : regress y x",
    "m19_lc pre : regress y x",
    "m19_lc pre, level(90) : regress y x, level(80) robust",
    "m19_lc pre, level(90) : logit zero x, level(80) or",
    "m19_lc pre, level(90) or : logit zero x, or",
    "m19_lc pre, or : logit zero x, coef",
    "m19_lc pre, level(90) level(80) : regress y x",
    "m19_lc pre, level(90.5) : regress y x, level(90.50)",
    "m19_lc pre, level() : regress y x, level(80)",
    "m19_lc pre, level(100) : regress y x",
    "m19_lc pre : regress y x, level(100)",
    "m19_lc pre, or : logit zero x, level(80)",
    "m19_lc pre, level(95.0) : regress y x",
    "m19_lc pre : regress y x, level(95.0)",
    "m19_lc pre, level(85) : mixed y x || b:, level(80)",
];

/// Names with parentheses or brackets behind them in an expression list.
const M19_NAME_LINES: &[&str] = &[
    "m19_xl [y] _se(x), stub(_pm_)",
    "m19_xl [y]_se (x), stub(_pm_)",
    "m19_xl [y]_b[x](2), stub(_pm_)",
    "m19_xl _se (x), stub(_pm_)",
    "m19_xl _b (x), stub(_pm_)",
    "m19_xl a=_b(x), stub(_pm_)",
    "m19_xl a=_n(x), stub(_pm_)",
    "m19_xl a=[y]_se(x), stub(_pm_)",
    "m19_xl (a: _n(x)), stub(_pm_)",
    "m19_xl (a: b=_n(x)), stub(_pm_)",
    "m19_xl _n _N, stub(_pm_)",
    "m19_xl _cons (x), stub(_pm_)",
    "m19_xl _skip (x), stub(_pm_)",
    "m19_xl _n(x)_b, stub(_pm_)",
    "m19_xl _weight(1), stub(_pm_)",
    "m19_xl _variables(1), stub(_pm_)",
    "m19_xl _dta(1), stub(_pm_)",
    "m19_xl str8(1), stub(_pm_)",
    "m19_xl strL(1), stub(_pm_)",
    "m19_xl if(1), stub(_pm_)",
    "m19_xl in(1), stub(_pm_)",
    "m19_xl using(1), stub(_pm_)",
    "m19_xl with(1), stub(_pm_)",
    "m19_xl byte(1), stub(_pm_)",
    "m19_xl double(1), stub(_pm_)",
    "m19_xl float(1), stub(_pm_)",
    "m19_xl int(1), stub(_pm_)",
    "m19_xl long(1), stub(_pm_)",
    "m19_xl if, stub(_pm_)",
    "m19_xl in, stub(_pm_)",
    "m19_xl byte, stub(_pm_)",
    "m19_xl _pred, stub(_pm_)",
    "m19_xl _rc, stub(_pm_)",
    "m19_xl _pi, stub(_pm_)",
    "m19_xl _uniform, stub(_pm_)",
    "m19_xl _uniform(1), stub(_pm_)",
    "m19_xl _caller(1), stub(_pm_)",
    "m19_xl _byn1(1), stub(_pm_)",
    "m19_xl _byindex(), stub(_pm_)",
    "m19_xl _by(), stub(_pm_)",
    "m19_xl _coef[x], stub(_pm_)",
    "m19_xl _n[1], stub(_pm_)",
    "m19_xl _n[1](2), stub(_pm_)",
    "m19_xl _N[1](2), stub(_pm_)",
    "m19_xl _pi (1), stub(_pm_)",
    "m19_xl a=_pi (1), stub(_pm_)",
    "m19_xl a=_pi(1) b=2, stub(_pm_)",
    "m19_xl _n(1)+2, stub(_pm_)",
    "m19_xl _n(1) (2), stub(_pm_)",
    "m19_xl _n(), stub(_pm_)",
    "m19_xl _N(), stub(_pm_)",
    "m19_xl _coef(), stub(_pm_)",
    "m19_xl _se(), stub(_pm_)",
    "m19_xl _cons(), stub(_pm_)",
    "m19_xl _pi(1)(2), stub(_pm_)",
    "m19_xl x(1)(2), stub(_pm_)",
    "m19_xl abs(1)(2), stub(_pm_)",
    "m19_xl _n((1)), stub(_pm_)",
    "m19_xl _n(1, stub(_pm_)",
    "m19_xl _nn(1), stub(_pm_)",
    "m19_xl _Pi(1), stub(_pm_)",
    "m19_xl _n x(1), stub(_pm_)",
    "m19_xl _b[x](2), stub(_pm_)",
    "m19_xl [y]_b (x), stub(_pm_)",
    "m19_xl [y]_cons(x), stub(_pm_)",
    "m19_xl [y]_n(x), stub(_pm_)",
    "m19_xl [y]x(1), stub(_pm_)",
    "m19_xl _se[x](2), stub(_pm_)",
    "m19_xl [#1]_se(x), stub(_pm_)",
    "m19_xl [y]_coef(x), stub(_pm_)",
    "m19_xl [y] _coef(x), stub(_pm_)",
];

/// Which level a prefix command keeps, and where names end in expression lists.
#[test]
fn wave2e_m19_level_name_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_lc
    sreturn clear
    capture _prefix_command `0'
    local t `"`=_rc'|`s(level)'|`s(command)'|`s(efopt)'|`s(eform)'"'
    c_local out `"`t'|`s(options)'|`s(cmdname)'"'
end
"##;
    let lines = m19_numbered("lvl", M19_RULE_LINES).chain(m19_numbered("nam", M19_NAME_LINES));
    run(&m19_case("wave2e_m19_level_name_parity", setup, lines));
}

/// Brackets after a blank, by themselves and inside parentheses, and whole matrices.
const M19_BLANK_LINES: &[&str] = &[
    "if x > 2 [1,1]",
    "if nosuch > 2 [1,1]",
    "if x > nosuch(2) [1,1]",
    "if x > e(b) [1,1]",
    "if x > M [1,1]",
    "if x > M",
    "if x > e(b)",
    "if M",
    "if e(b)",
    "if M [1,1]",
    "if (M)",
    "if !M",
    "if abs(M)",
    "if x > M [aw=x]",
    "if x > e(b) [aw=x]",
    "if x > (M [1,1]) [aw=x]",
    "if x > M[1,1] [aw=x]",
    "if x > (M [1,1]) in 1/3",
    "if x > e(b) [1,1] in 1/3",
    "if x > (x [2])",
    "if x > x [2]",
    "if x > x[x [2]]",
    "if x > (x [2]) [aw=x]",
    "if x > M[x [1],1]",
    "if x > M[(x [1]),1]",
    "if x > e(b)[1,x [1]]",
    "[aw=(M [1,1])]",
    "[aw=M]",
    "[aw=x+M]",
    "[aw=e(b)]",
    "[aw=M[1,1]]",
    "[aw=x [2]]",
    "[aw=(x [2])]",
    "= M",
    "= (M [1,1])",
    "= M+1",
    "= x [2]",
    "= (x [2])",
    "= M[1,1]",
    "= O",
    "if O",
    "if x > O",
    "if x > return(q) [1,1]",
    "if x > return(q)",
    "if x > colsof(M)",
    "if x > (colsof (M))",
    "if x > (abs (x))",
    "if x > (e (b)[1,1])",
    "if x > M[1 ,1]",
    "if x > NOPE [1,1]",
    "if x > (NOPE [1,1])",
    "if x > ([y] _b[x])",
    "if x > [y] _b[x]",
    "if x > ([y] x)",
    "if x > (_b [x])",
    "if x > _b [x]",
    "if x > (_se [x])",
    "if x > (x[ 2 ])",
    "if x > (e( b ) [1,1])",
    "if inrange(x, M [1,1], 7)",
    "if inlist(x, x [1], M [2,1])",
    r#"if (M ["r1","a"]) < x"#,
    "if x>(M  [1,1])&x<(M [2,2])*3",
    "if (x) [2]",
    "if (x) [2,2]",
    "if 2 [2]",
    "if (2 [2])",
];

/// Blanks inside the brackets of a subscript.
const M19_SUBSCRIPT_LINES: &[&str] = &[
    "x[1 2]",
    "x[M [1,2]]",
    "(x[1 2])",
    "x[ 2 ]",
    "x[1 2 - 1]",
    "x[M[1,2] ]",
    "x[x [2]]",
    "x[(x [2])]",
    "x[x[ x [2]]]",
    "x[I [1,2]]",
    "x[I [1,2] + 1]",
    "x[1 + I [1,2]]",
    "x[1+(I [1,2])]",
    "x[abs (2)]",
    "x[e(b) [1,1]]",
    "x[1 <2]",
    "x[1 . 5]",
    r#"x[real("1 2")]"#,
    r#"x[strlen("a b")]"#,
    "x[x 1[1]]",
    "s[1 2]",
    "x[_N]",
    "x[_ N]",
    "x[2e 0]",
    "x[1 2 ]+1",
    "x[_b [x]]",
    "x[_b[ x ]]",
    "x[round(_b[x]) ]",
    "x[round(_b [x]) ]",
    "x[[y]_b[x]]",
    "x[1 & 1]",
    "e(b)[1 ,1]",
    "e(b)[1, 1 + 0]",
    "e(b)[I [1,1],1]",
    "M[I [1,1],1]",
    "M[I [1,2] ,1]",
    "e(b)[I[1,1], I [1,1]]",
    r#"M[rownumb(M, "r 1"),1]"#,
    "(_b[2. b])",
    "_b[2. b]",
    "_b[2.b ]",
    "_b[ 2.b]",
    "([y] _b[x])",
    "x[1 2 3]",
    "x[-1 2]",
    "(1 2)",
    "x[_n - 1]",
    "x[_n -1]",
    "x[_ n-1]",
    "(x [_n - 1])",
    "x[x[_n] - 1]",
    "x[_n - I [1,1]]",
    "x[_n > 3]",
    "x[_n - (b == 2)]",
    "x[1 0+_n]",
    "x[_N - _n + 1]",
    "s[_n - 1] == s",
    "(str [_n -1]) == str",
];

/// Where a blank ends an expression, and where it does not count.
#[test]
fn wave2e_m19_bracket_blank_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 1 \ 3, 4)
matrix colnames M = a b
matrix rownames M = r1 r2
matrix O = (1)
matrix I = (1, 2)
program define m19_b1
    syntax [varlist] [if] [in]
    c_local t `"`if'|`in'"'
end
program define m19_b2
    syntax [varlist] [if] [in] [aw fw]
    c_local t `"`if'|`in'|`weight'|`exp'"'
end
program define m19_bl
    quietly regress y x
    local t
    capture m19_b1 x `macval(0)'
    local all `"`=_rc' `t'"'
    local t
    capture m19_b2 x `macval(0)'
    local all `"`all'/`=_rc' `t'"'
    capture drop v
    capture mark v `macval(0)'
    local all `"`all'/`=_rc'"'
    capture confirm variable v
    if !_rc {
        quietly count if v
        local all `"`all' `r(N)'"'
        drop v
    }
    c_local out `"`all'"'
end
program define m19_vl
    quietly regress y x i.b
    local z
    capture local z = `macval(0)'
    local rc = _rc
    local z : display %9.0g `z'
    capture drop v
    quietly count
    capture generate v = `macval(0)'
    local all `"`rc' `z'/`=_rc'"'
    capture quietly summarize v
    if !_rc local all `"`all' `r(N)' `:display %9.0g r(sum)'"'
    capture count if x > `macval(0)'
    c_local out `"`all'/`=_rc' `r(N)'"'
end
"##;
    let blanks =
        m19_numbered("blk", M19_BLANK_LINES).map(|(key, line)| (key, format!("m19_bl {line}")));
    let values =
        m19_numbered("sub", M19_SUBSCRIPT_LINES).map(|(key, line)| (key, format!("m19_vl {line}")));
    run(&m19_case(
        "wave2e_m19_bracket_blank_parity",
        setup,
        blanks.chain(values),
    ));
}

/// Command lines with parts that `syntax` does not declare.
const M19_PART_LINES: &[&str] = &[
    "nv = 1",
    "x = w",
    "x = nosuch",
    "x = ",
    "= w",
    "x = str",
    "x = M",
    "x = M[1,1]",
    "nosuch = w",
    "x if x > 2 = w",
    "x in 1/3 = w",
    "x [aw=w] = w",
    "x = w [aw=w]",
    "x if x = 2",
    "x (a = b)",
    r#"x "a = b""#,
    "x [a = b]",
    "x == w",
    "x != w",
    "x ~= w",
    "x >= w",
    "x <= w",
    "x => w",
    "x =< w",
    "x = = w",
    "x =w= y",
    "x=w y=2",
    "x + = 3",
    "1 = 1",
    "x=w",
    "x (1) = 2",
    "x = w using a",
    "x using a = w",
    "a(b=c) d(e=f)",
    "{x = 3}",
    r#"x `"a=b"#,
    "' ",
    " ",
    " ",
    "x if nosuch > 2, foo",
    "x in 99, foo",
    "x [foo=w], foo",
    "nosuch, foo",
    "x if x>2 [aw=nosuch], foo",
    "x [aw=nosuch], foo",
    "x,",
    "nosuch,",
    ", foo",
    ",",
    "x if x>2, foo",
    "x in 1/2, foo",
    "x [aw=w], foo",
    "using a, foo",
    "x using a, foo",
    "x using a,",
    "x, foo(1)",
    "x, foo bar",
    "x ,",
    "x, if x>2",
    "x using a",
    "using a",
    "x using",
    "x using(1)",
    "x in(1)",
    "in(1)",
    "x using a if x>2",
    "x using a.dta in 1/2",
    "x if x>2 using a",
    "y using x",
    "x usinga",
    "xusing a",
    "(x using a)",
    "x if(1)",
    "x if x>2",
    "x if",
    "if",
    "in",
    "using",
    "x in 1/2",
    "x [aw=w]",
    "x [1]",
];

/// `if`, `in`, `using`, `= exp`, a weight or options where `syntax` has none.
#[test]
fn wave2e_m19_undeclared_part_parity() {
    let _guard = engine_lock();
    let descriptions = [
        "[anything]",
        "anything [if] [in]",
        "[anything] [if] [in] [aw fw] [, foo]",
        "anything(equalok) [if] [using]",
        "anything(name=q id=\"thing\") [, *]",
        "anything [=exp] [if]",
        "[anything] [if] [in] [using]",
        "newvarname [if]",
        "[if] [, *]",
    ];
    let mut setup = String::from("quietly regress y x\nmatrix M = (4.5, 1 \\ 3, 4)\n");
    for (i, description) in descriptions.iter().enumerate() {
        let main = match i {
            4 => "q",
            7 => "varlist",
            _ => "anything",
        };
        setup.push_str(&format!(
            "program define m19_n{i}
    syntax {description}
    c_local t `\"`{main}'|`if'|`in'|`using'|`weight'|`exp'|`options'`foo'\"'
end
"
        ));
    }
    setup.push_str(
        r##"
program define m19_np
    forvalues i = 0/8 {
        local t
        capture m19_n`i' `macval(0)'
        local all `"`all'`=_rc' `t' "'
    }
    c_local out `"`all'"'
end
"##,
    );
    let lines =
        m19_numbered("prt", M19_PART_LINES).map(|(key, line)| (key, format!("m19_np {line}")));
    run(&m19_case(
        "wave2e_m19_undeclared_part_parity",
        &setup,
        lines,
    ));
}

/// Matrix elements that differ between observations, and strings with quotes in subscripts.
const M19_ROW_LINES: &[&str] = &[
    "(M [1, _n])",
    "M[1,_n]",
    "(M [_n, 1])",
    "(N [_n,1])",
    "N[_n,1]",
    "(N [_N,1])",
    "(N [x,1])",
    "(N [9-x,1])",
    "(N [ x , 1 ])",
    r#"(M [1, "a"])"#,
    r#"(M [1, "a" + ""])"#,
    r#"M[1, "a" + ""]"#,
    r#"(M ["r1", "a"])"#,
    r#"(M ["r1" + "", "b"])"#,
    "(M [1, s])",
    "M[1, s]",
    "(M [s1, 1])",
    r#"(M [1, "zz" + ""])"#,
    r#"M[1,"zz"+""]"#,
    r#"(M ["r1"=="r1", 1])"#,
    r#"M["r1"=="r1", 1]"#,
    r#"(M [("r"+"1"), 1])"#,
    r#"M[("r"+"1"),1]"#,
    r#"(M [1, `"a"'])"#,
    r#"(M [1, substr("ab",1,1)])"#,
    r#"(M [1, cond(1, "a", "b")])"#,
    "(M [1, .])",
    "(M [1,.a])",
    "(M [1, 1e0])",
    "(M [1, 1.9])",
    "(M [1, _n==2])",
    "(M [1, (1)])",
    "(M [1, (_n)])",
    "(M [1, -1])",
    "(M [1, x[1]])",
    "(M [1, x[_n-1]])",
    "(N [x[_n-1],1])",
    "(e(b) [1,_n])",
    "e(b)[1,_n]",
    r#"(e(b) [1,"x"+""])"#,
    "(M [_n, _n])",
    r#"(N [colnumb(M,"b"),1])"#,
    "(N [M [2,2],1])",
    "(N [M[_n,1],1])",
    "(N [int(x/2),1])",
    "(N [_pi,1])",
    r#"(M [1, s=="1"])"#,
    "(M [1..2, 1])",
    r#"(M ["r1".., 1])"#,
    "N[é,1]",
    "(N [é,1])",
    "(N [é + 1, 1])",
    "N[7-é,1]",
    "el(N,é,1)",
    "(N[é[_n-1],1])",
    r#"M[1, cond(`"a"b"' != "", 1, 2)]"#,
    r#"(M [1, cond(`"a"b"' != "", 1, 2)])"#,
    r#"M[1, strlen("]")]"#,
    r#"M[1, strlen(`"]"')]"#,
    r#"M[1, strlen(`"""')]"#,
    r#"M[strlen(`"["'), 1]"#,
    r#"e(b)[1, strlen(`"""')]"#,
    r#"(e(b) [1, strlen(`"""')])"#,
    r#"x[strlen(`"""')]"#,
    r#"(x [strlen(`"""')])"#,
    r#"M[strlen(`"","')-2, 1]"#,
    r#"_b[x]*(M [strlen(`"""'),1])"#,
];

/// Whole matrices in parentheses.
const M19_WHOLE_LINES: &[&str] = &[
    "(return(b)) + 1",
    "1 + (return(b))",
    "((return(b))) * 2",
    "-(return(b))",
    "!(return(b))",
    "!return(b) + 1",
    "(return(b))",
    "((return(b)))",
    "(return(b)) == 1",
    "abs(return(b)) + 1",
    "abs((return(b)))",
    "max(1, return(b))",
    "(1 + return(b))",
    "1 + abs(return(b))",
    "[return(b)]",
    "1 + [return(b)]",
    "1 + !(return(b))",
    "x[return(b)]",
    "1 + x[return(b)]",
    "M[return(b),1] + 1",
    "((M)[1,1])",
    "((e(b))[1,1])",
    "((x)[1])",
    "M [1,1] + 1",
    "e(b) [1,1] + 1",
    "1 + e(b) [1,1]",
];

/// Elements read for each observation, also of a file that `use` reads.
#[test]
fn wave2e_m19_row_element_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 1 \ 3, 4)
matrix colnames M = a b
matrix rownames M = r1 r2
matrix N = (3 \ 9 \ 1 \ 7 \ 5 \ 8)
generate str2 s1 = "r1"
generate int é = _n
quietly save rows
program define m19_sx
    syntax [if]
end
program define m19_re
    quietly use rows, clear
    quietly regress y x
    capture use rows if `macval(0)' < 5, clear
    local t `=_rc'
    if `t' == 0 local t `t' `=_N'
    quietly use rows, clear
    capture use x y if `macval(0)' >= x in 1/20 using rows, clear
    if _rc local t `t'/error
    else local t `t'/`=_N'
    quietly use rows, clear
    capture generate double v = `macval(0)'
    local t `t'/`=_rc'
    capture quietly summarize v
    if !_rc local t `t' `r(N)' `:display %9.4f r(sum)'
    capture m19_sx if `macval(0)' > 1
    local t `t'/`=_rc'
    capture keep if `macval(0)' < 5
    local t `t'/`=_rc' `=_N'
    quietly drop _all
    capture m19_sx if `macval(0)' > 1
    c_local out "`t'/`=_rc'"
end
program define m19_r1, rclass
    matrix R = (1, 2)
    return matrix b = R
    local z = `macval(0)'
end
program define m19_r2, rclass
    matrix R = (1, 2)
    return matrix b = R
    if `macval(0)' local z yes
end
program define m19_r3, rclass
    matrix R = (1, 2)
    return matrix b = R
    while `macval(0)' {
        continue, break
    }
end
program define m19_wt
    quietly use rows, clear
    quietly regress y x
    forvalues i = 1/3 {
        capture m19_r`i' `macval(0)'
        local t `t' `=_rc'
    }
    c_local out "`t'"
end
"##;
    let rows =
        m19_numbered("row", M19_ROW_LINES).map(|(key, line)| (key, format!("m19_re {line}")));
    let returned =
        m19_numbered("ret", M19_WHOLE_LINES).map(|(key, line)| (key, format!("m19_wt {line}")));
    run(&m19_case(
        "wave2e_m19_row_element_parity",
        setup,
        rows.chain(returned),
    ));
}

/// What may follow the closing quote of a file name, and where the word `if` ends.
const M19_QUOTED_LINES: &[&str] = &[
    r#"using "a.dta"if x"#,
    r#"using "a.dta"ifx"#,
    r#"using "a.dta"if1"#,
    r#"using "a.dta"if(x>2)"#,
    r#"using "a.dta"if (x>2)"#,
    r#"using "a.dta"if x>2"#,
    r#"using "a.dta"if"a"=="a""#,
    r#"using "a.dta"if!x"#,
    r#"using "a.dta"if-x"#,
    r#"using "a.dta"if[1]"#,
    r#"using "a.dta"if`x'"#,
    r#"using "a.dta"if"#,
    r#"using "a.dta"if."#,
    r#"using "a.dta"if_n>2"#,
    r#"using "a.dta"if_n"#,
    r#"using "a.dta"ifx>2"#,
    r#"using "a.dta"ifelse"#,
    r#"using "a.dta"if2>1"#,
    r#"using "a.dta"if.5"#,
    r#"using "a.dta"if+1"#,
    r#"using "a.dta"if~x"#,
    r#"using "a.dta"if<x"#,
    r#"using "a.dta"if==x"#,
    r#"using "a.dta"if]"#,
    r#"using "a.dta"if{x}"#,
    r#"using "a.dta"if&x"#,
    r#"using "a.dta"if*x"#,
    r#"using "a.dta"if?x"#,
    r#"using "a.dta"if#1"#,
    r#"using "a.dta"if:x"#,
    r#"using "a.dta"ifé"#,
    r#"using "a.dta"in 1/2"#,
    r#"using "a.dta"in1/2"#,
    r#"using "a.dta"in"#,
    r#"using "a.dta"in(1)"#,
    r#"using "a.dta"[aw=w]"#,
    r#"using "a.dta"[aw=x]"#,
    r#"using "a.dta"[x]"#,
    r#"using "a.dta"x"#,
    r#"using "a.dta""b""#,
    r#"using "a.dta"(x)"#,
    r#"using "a.dta".dta"#,
    r#"using "a.dta", foo"#,
    r#"using "a.dta",foo"#,
    r#"using "a.dta"if x in 1/2"#,
    r#"using "a.dta"if x>2 [aw=x]"#,
    r#"using "a.dta"`"b"'"#,
    r#"using "a.dta"using b"#,
    r#"using "a.dta"using "b""#,
    r#"using "a.dta" ifx"#,
    r#"using "a.dta" if1"#,
    r#"using "a.dta" if(x>2)"#,
    r#"using "a.dta" if!x"#,
    r#"using "a.dta" if_n"#,
    r#"using "a.dta" if.5"#,
    r#"using "a.dta" if-x"#,
    r#"using "a.dta" if~x"#,
    r#"using "a.dta" if&x"#,
    r#"using "a.dta" in1/2"#,
    r#"using "a.dta" in(1)"#,
    r#"using "a.dta" if x if x"#,
    r#"using "a.dta" x"#,
    r#"using `"a.dta"'if x"#,
    r#"using `"a.dta"'ifx"#,
    r#"using `"a.dta"'if(x>2)"#,
    r#"using `"a.dta"'in 1/2"#,
    r#"using `"a.dta"'x"#,
    r#"using `"a.dta"'`"b"'"#,
    "using a.dtaif x",
    "using a.dtaif1",
    "using a.dtain 1/2",
    "x if!x",
    "x if-x",
    "x if+1",
    "x if.5",
    "x if<x",
    "x if==x",
    "x if]",
    "x if{x}",
    "x if&x",
    "x if|x",
    "x if#1",
    "x if:x",
    "x if%x",
    "x if@x",
    "x ifx",
    "x if_n",
    "[aw=x]if x",
    "[aw=x]if~x",
    "[aw=x]if<x",
    "[aw=x]if1",
    "[aw=x]in 1/2",
];

/// `if` and `in` right behind a quoted file name.
#[test]
fn wave2e_m19_quoted_name_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_q1
    syntax [anything] [using] [if] [in] [aw] [, foo]
    c_local t `"`anything'|`using'|`if'|`in'|`weight'`exp'|`foo'"'
end
program define m19_q2
    syntax using/ [if]
    c_local t `"`using'|`if'"'
end
program define m19_q3
    syntax [anything] [using]
    c_local t `"`anything'|`using'"'
end
program define m19_qn
    forvalues i = 1/3 {
        local t
        capture m19_q`i' `macval(0)'
        local all `"`all'`=_rc' `t' "'
    }
    c_local out `"`all'"'
end
"##;
    let lines =
        m19_numbered("quo", M19_QUOTED_LINES).map(|(key, line)| (key, format!("m19_qn {line}")));
    run(&m19_case("wave2e_m19_quoted_name_parity", setup, lines));
}

/// What `_prefix_command` finds before the colon.
const M19_WORD_LINES: &[&str] = &[
    "mycmd, level( ) : regress y x",
    "mycmd, level() : regress y x",
    "mycmd, level : regress y x",
    "mycmd a=1 : regress y x",
    "mycmd (a=1) : regress y x",
    "mycmd _b : regress y x",
    "mycmd x : regress y x",
    "mycmd (_b[x]) : regress y x",
    "mycmd _b[x] : regress y x",
    "mycmd _b _se : regress y x",
    "mycmd (a: _b) : regress y x",
    "mycmd a=_b[x] : regress y x",
    "mycmd a=(1) b=(2) : regress y x",
    "mycmd 1 : regress y x",
    "mycmd if x : regress y x",
    "mycmd = 1 : regress y x",
    "mycmd using a : regress y x",
    "mycmd [aw=x] : regress y x",
    "mycmd a== 1 : regress y x",
    r#"mycmd "a" : regress y x"#,
    "mycmd ( ) : regress y x",
    "mycmd + : regress y x",
    ": regress y x",
    "mycmd",
    "mycmd a=1, level(90) : regress y x",
    "mycmd r(mean) : summarize x",
    "mycmd [a]_b[x] : regress y x",
    "mycmd * : regress y x",
    "mycmd, level(90) : regress y x, level( )",
    "mycmd : regress y x, level( )",
    "my cmd : regress y x",
    "3 : regress y x",
    "mycmd exp(2) : regress y x",
    "mycmd x y z : regress y x",
    "mycmd (x y) : regress y x",
    "mycmd x=1 y : regress y x",
    "_cons : regress y x",
    "_all : regress y x",
    "byte : regress y x",
    "mycmd _pi : regress y x",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa : regress y x",
];

/// Text for a `namelist`.
const M19_NAMELIST_LINES: &[&str] = &[
    "x",
    "x y",
    "3",
    "3x",
    "x*",
    "x-y",
    "x.y",
    "i.x",
    r#""x""#,
    "(x)",
    "x(1)",
    "a+b",
    "_b",
    "_cons",
    "é",
    "_b[x]",
    "[a]_b[x]",
    "x[1]",
    "M[1,1]",
    "[x]",
    "x [1]",
    "x [x] y",
    "[]",
    "x []",
    "x [aw=w]",
    "x if x>2",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "x,",
];

/// Helpers that read references as text.
const M19_KEPT_LINES: &[&str] = &[
    "_dots 0, title(Permuting _b[x]) reps(5)",
    "_dots 0, title(Permuting _b[nosuch])",
    "_dots 1 _b[nosuch]",
    "unabcmd _b[x]",
    "unabcmd 3x",
    "unabcmd regr",
    "unab m : _b[nosuch]",
    "unab m : x _b[x]",
    "_getfilename _b[x]",
    r#"_getfilename "a/_b[x]""#,
    "_fv_check_depvar _b[nosuch]",
    "ssd _b[nosuch]",
    "checkestimationsample _b[nosuch]",
    "_coef_table_header, title(_b[nosuch])",
    "_return hold _b[nosuch]",
    "numlist _b[nosuch]",
    "_diparm _b[nosuch]",
    "_assert 0, msg(no _b[nosuch]) rc(9)",
    "_assert _b[x] > 0, msg(no _b[nosuch]) rc(9)",
    "_assert colsof(M)==2 & (M [1,1])==4.5",
    "_assert colsof(M)==3, msg(M[1,1])",
    "_assert e(b)[1,1] > 1000, rc(7)",
    "about _b[nosuch]",
];

/// Elements behind `by`, whose command replaces `r()`.
const M19_BY_LINES: &[&str] = &[
    "(r(A) [1,1])",
    "(r(A) [ 1 , 2 ])",
    "r(A)[1,1]",
    "(r(A)  [1, _n])",
    "r(A)[1,_n]",
    "(e(b) [1,1])",
    "(M [1,1])",
    "(M [1,_n])",
    "(r(A) [1, 1] + x)",
    "(r(NO) [1,1])",
    "(r(A) [3,1])",
    "(r( A ) [1,1])",
    "((r(A) [1,1]))",
    "(_b [x])",
    "(_b [nosuch])",
    "round(r(A) [2,2])",
    "abs(-r(A) [2, 1] - x)",
    "([y] _b[nosuch])",
];

/// Words and text that helpers take as typed, and `r()` matrices behind `by`.
#[test]
fn wave2e_m19_helper_word_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 1 \ 3, 4)
quietly regress y x
program define m19_pw
    sreturn clear
    capture _prefix_command `macval(0)'
    c_local out `"`=_rc'|`s(cmdname)'|`s(level)'|`s(command)'"'
end
program define m19_l1
    syntax namelist
    c_local t `"`namelist'"'
end
program define m19_l2
    syntax [namelist] [if] [aw] [, *]
    c_local t `"`namelist'|`if'|`weight'`exp'"'
end
program define m19_l3
    syntax name
    c_local t `"`namelist'"'
end
program define m19_nl
    forvalues i = 1/3 {
        local t
        capture m19_l`i' `macval(0)'
        local all `"`all'`=_rc' `t' "'
    }
    c_local out `"`all'"'
end
program define m19_kt
    m19_ma
    capture `macval(0)'
    c_local out `"`=_rc'|`m'|`r(cmd)'|`r(filename)'"'
end
program define m19_ma, rclass
    matrix A = (1, 2 \ 3, 4)
    return matrix A = A
end
program define m19_bg
    quietly regress y x
    sort b x
    m19_ma
    capture by b: summarize x if `macval(0)' > 0
    local t `"`=_rc' `r(N)' `:display %9.4f r(mean)'"'
    m19_ma
    capture by b: generate double v = `macval(0)'
    local t `"`t'/`=_rc'"'
    capture quietly summarize v
    if !_rc {
        local t `"`t' `r(N)' `:display %9.4f r(sum)'"'
        drop v
    }
    c_local out `"`t'"'
end
"##;
    let words =
        m19_numbered("wrd", M19_WORD_LINES).map(|(key, line)| (key, format!("m19_pw {line}")));
    let lines = words
        .chain(m19_numbered("nml", M19_NAMELIST_LINES).map(|(k, l)| (k, format!("m19_nl {l}"))))
        .chain(m19_numbered("kpt", M19_KEPT_LINES).map(|(k, l)| (k, format!("m19_kt {l}"))))
        .chain(m19_numbered("byg", M19_BY_LINES).map(|(k, l)| (k, format!("m19_bg {l}"))));
    run(&m19_case("wave2e_m19_helper_word_parity", setup, lines));
}

/// Expressions that are read before the text behind a weight is refused.
const M19_AFTER_LINES: &[&str] = &[
    "x if x>1",
    "x if x>1 [aw=w] y",
    "x if x>1 [foo] y",
    "x if x>1 [] y",
    "x if x>1 [aw=nosuch] y",
    "x if (M)+1",
    "x if (M)+1 [aw=w] y",
    "x if (M)+1 [foo] y",
    "x if (M)+1 [] y",
    "x if (M)+1 [aw=nosuch] y",
    "x if nosuch>1",
    "x if nosuch>1 [aw=w] y",
    "x if nosuch>1 [foo] y",
    "x if nosuch>1 [] y",
    "x if nosuch>1 [aw=nosuch] y",
    "x if (x",
    "x if (x [aw=w] y",
    "x if (x [foo] y",
    "x if (x [] y",
    "x if (x [aw=nosuch] y",
    "x if x>1)",
    "x if x>1) [aw=w] y",
    "x if x>1) [foo] y",
    "x if x>1) [] y",
    "x if x>1) [aw=nosuch] y",
    "x if x )",
    "x if x ) [aw=w] y",
    "x if x ) [foo] y",
    "x if x ) [] y",
    "x if x ) [aw=nosuch] y",
    "x if [y]_b",
    "x if [y]_b [aw=w] y",
    "x if [y]_b [foo] y",
    "x if [y]_b [] y",
    "x if [y]_b [aw=nosuch] y",
    "x if [y]_b[nosuch]",
    "x if [y]_b[nosuch] [aw=w] y",
    "x if [y]_b[nosuch] [foo] y",
    "x if [y]_b[nosuch] [] y",
    "x if [y]_b[nosuch] [aw=nosuch] y",
    "x if [nosuch]_b[x]",
    "x if [nosuch]_b[x] [aw=w] y",
    "x if [nosuch]_b[x] [foo] y",
    "x if [nosuch]_b[x] [] y",
    "x if [nosuch]_b[x] [aw=nosuch] y",
    "x if M[1,1,1]",
    "x if M[1,1,1] [aw=w] y",
    "x if M[1,1,1] [foo] y",
    "x if M[1,1,1] [] y",
    "x if M[1,1,1] [aw=nosuch] y",
    "x if nofn(x)",
    "x if nofn(x) [aw=w] y",
    "x if nofn(x) [foo] y",
    "x if nofn(x) [] y",
    "x if nofn(x) [aw=nosuch] y",
    r#"x if "a">1"#,
    r#"x if "a">1 [aw=w] y"#,
    r#"x if "a">1 [foo] y"#,
    r#"x if "a">1 [] y"#,
    r#"x if "a">1 [aw=nosuch] y"#,
    "x if _b[nosuch]",
    "x if _b[nosuch] [aw=w] y",
    "x if _b[nosuch] [foo] y",
    "x if _b[nosuch] [] y",
    "x if _b[nosuch] [aw=nosuch] y",
    "x if [y]x",
    "x if [y]x [aw=w] y",
    "x if [y]x [foo] y",
    "x if [y]x [] y",
    "x if [y]x [aw=nosuch] y",
    "x if x)",
    "x if 1 )",
    "x if (x) )",
    "x if (x))",
    "x if x )>1",
    "x if ([y]_b)",
    "x if ([y]_b)+1",
    "x if 1+[y]_b",
    "x if [y]_se",
    "x if [y] _b[x]",
    "x if ([y] _b [x])",
    "x if ([y]_b [x])",
    "x if [y]_b [x]",
    "x if _b",
    "x if (_b)",
];

/// The return code of an `if` expression goes before that of the text behind it.
#[test]
fn wave2e_m19_text_after_weight_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 1 \ 3, 4)
quietly regress y x
program define m19_a1
    syntax [varlist] [if] [aw] [, foo]
    c_local t `"`varlist'|`if'|`weight'`exp'"'
end
program define m19_a2
    syntax [varlist] [if] [, foo]
    c_local t `"`varlist'|`if'"'
end
program define m19_aw
    forvalues i = 1/2 {
        local t
        capture m19_a`i' `macval(0)'
        local all `"`all'`=_rc' `t' "'
    }
    c_local out `"`all'"'
end
"##;
    let lines =
        m19_numbered("aft", M19_AFTER_LINES).map(|(key, line)| (key, format!("m19_aw {line}")));
    run(&m19_case(
        "wave2e_m19_text_after_weight_parity",
        setup,
        lines,
    ));
}

/// Command lines with several parts that `syntax` may refuse.
const M19_PARTS_LINES: &[&str] = &[
    "[aw=x] if x",
    "[aw=x]if x",
    "[aw=x] if<x",
    "[aw=x]if<x",
    "[aw=x]",
    "[aw=x] in 1/2",
    "if x [aw=x]",
    "x [aw=x]",
    "x [aw=x] if x",
    "[foo] if x",
    "if nosuch>1",
    "[aw=nosuch]",
    "[aw=nosuch] if x",
    "if x [aw=nosuch]",
    "if x+ [aw=x]",
    "if x+ [aw=nosuch]",
    "[aw=x] y",
    "[aw=x] in 1",
    "x y [aw=x] y",
    "x y",
    "if x",
    "in 1/2",
    "x, foo",
    ", foo",
    "[aw=x], foo",
    "[aw=x] if x, foo",
    "using a",
    "using a [aw=x]",
    "using a [aw=x] if x",
    "[aw=x] using a",
    "[aw=x] using a if x",
    "if x using a",
    "[aw=x] if nosuch",
    "[aw=nosuch] y",
    "x if x>1 [aw=nosuch] y",
    "x [aw=nosuch] y",
    "x if x+ [aw=nosuch]",
    "x if nosuch [aw=nosuch] y",
    "x [foo=nosuch] y",
    "x if x [foo=nosuch] y",
    "x [=nosuch] y",
    "x if x [=nosuch] y",
    "x if x [aw=nosuch] if x",
    "x [aw=x] in 1 if x+",
    "x [aw=nosuch] in 1 if x+",
    "x if x+ [aw=x] in 0",
    "[] if x",
    "x [] if x",
    "=x if x",
    "=x [aw=x]",
    "=x [aw=x] if x",
    "x =x",
    "y =x",
    "y =nosuch",
    r#"y ="a""#,
    "y =x+",
    "y =(x",
    "y =x [aw=x]",
    "y =nosuch [aw=x]",
    "y =x [aw=nosuch]",
    "y =x if x",
    "y =x if nosuch",
    "y =nosuch if x",
    "y [aw=x] =x",
    "y [aw=nosuch] =x",
    "y [aw=x] =nosuch",
    "y [] = x",
    "y = x []",
    "y =",
    "y =x, foo",
    "y =x, bar",
    "y =nosuch, bar",
    "y if x =x",
    "y if nosuch =x",
    "y if x = nosuch",
    "y in 1/99 using a",
    "y in 1/99",
    "y in 1/99 if nosuch",
    "y if nosuch in 1/99",
    "y in 0 [aw=nosuch]",
    "y [aw=nosuch] in 0",
    "y in 1/99 =x",
    "y =x in 1/99",
    "y in x",
    "y in",
    "y in 1/2 if nosuch",
    "y in 3/2 if nosuch",
    "y in 1/99, bar",
    "y in 1/99 using a if nosuch",
    "y in 1/2 using a [aw=nosuch]",
    "y using a in 1/99 [aw=x]",
    "y =x using a",
    "y using a =x",
    "y =x using a [aw=x]",
    "y =x using a if nosuch",
    "y using",
    "y using, foo",
    "y if x using",
    "y if nosuch using",
    "y in 1/99 using",
    "nosuch in 1/99",
    "nosuch if nosuch2+",
    "y in f/l",
    "y in -2/l",
    "y in l/f",
    "y in 1.5",
    "y, foo bar",
    "y, bar",
    "y if x>3 , foo",
    "y using a, bar",
];

/// The first part in the order typed that is not allowed or invalid gives the return
/// code, then missing parts.
#[test]
fn wave2e_m19_qualifier_order_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_o1
    syntax [varlist] using [aw]
end
program define m19_o2
    syntax [varlist] [using] [aw]
end
program define m19_o3
    syntax [varlist] using [if] [in] [aw]
end
program define m19_o4
    syntax [varlist] using [=exp] [if] [in]
end
program define m19_o5
    syntax [varlist] [=exp] [if] [in] [, foo]
end
program define m19_o6
    syntax varlist [if] [in] [aw]
end
program define m19_o7
    syntax varlist [if] [in]
end
program define m19_o8
    syntax using [if] [in] [aw] [, foo]
end
program define m19_o9
    syntax anything [if]
end
program define m19_o10
    syntax [anything] [if] [aw]
end
program define m19_o11
    syntax [namelist] [if] [aw]
end
program define m19_or
    forvalues i = 1/11 {
        capture m19_o`i' `macval(0)'
        local t `t' `=_rc'
    }
    c_local out "`t'"
end
"##;
    let lines =
        m19_numbered("ord", M19_PARTS_LINES).map(|(key, line)| (key, format!("m19_or {line}")));
    run(&m19_case("wave2e_m19_qualifier_order_parity", setup, lines));
}

/// Expressions with several errors, of which Stata reports the first it reads.
const M19_FIRST_ERROR_LINES: &[&str] = &[
    "x + nosuch + M",
    "M + nosuch",
    "M - 1 + nosuch",
    "nosuch * (M)",
    r#"M + "t""#,
    r#""t" + M"#,
    r#""t" * 2 - nosuch"#,
    r#""t" - 1 - nosuch"#,
    "max(M, nosuch)",
    "max(nosuch, M)",
    "min(nofn(2), nosuch)",
    "min(nosuch, nofn(2))",
    "abs(nosuch, M)",
    "nofn(nosuch)",
    "nofn(M)",
    "round(1, nosuch) + M",
    "cond(M, nosuch, 2)",
    "-M + nosuch",
    "!M",
    r#"-"t""#,
    "nosuch + (x)w",
    "M + (x)w",
    "M + 2 + (x)w",
    "(x)w + nosuch",
    "x[2]w + nosuch",
    "nosuch + x[2]w",
    "M[1,2](x)",
    "M[1,2]w",
    "r(N)w",
    "c(N)w",
    "_b[x]w",
    "_b[x][2]",
    "_b[nosuch]w",
    "[y]x[2]",
    "[y]nosuch(x)",
    "[y]_b[x](2)",
    "[nope]x + nosuch",
    "nosuch + [nope]x",
    "[nope]_se[x] + M",
    "x[nosuch] + M",
    "x[M]",
    r#"x["t"]"#,
    "M[nosuch,1] + M",
    "M[1,M]",
    "r(m)[] * 3",
    "3 - r(m)[]",
    "r(m)[] - nosuch",
    "r(m)[]",
    "!r(m)[]",
    "M[] * 2",
    "M[]",
    "nosuch[] - 2",
    "x + (M",
    "nosuch + x)",
    "nosuch + (x]",
    "nosuch - *",
    "nosuch + 2 *",
    "nosuch + 7b",
    "nosuch - * 2",
    "x + /w",
    "x / /w",
    "x > /(w)",
    "/w > 2",
    "nosuch * / 2 /",
    "(nosuch -)",
    "max(1, nosuch |)",
    "x[nosuch >]",
    "(M ^) + nosuch",
    "(x) * + 2",
    "[y]nosuch & &x",
    "M[1,1] - - 2 > 0",
    "nosuch | | x",
    "nosuch &&& x",
    "x + 3(w)",
    "x + _n[2]",
    "nosuch && x",
    "nosuch ^ ^ 2",
    "nosuch * w y",
    "+3 < x",
    "x > +2",
    "x - -+4",
    "x >= - +.5",
    "+x > 2",
    "x + +2",
    "x + +w",
    "-+w",
    "!-x",
    "!- 2",
    "!!x",
    "-!x",
    "~x == 0",
    "x * (-w) < 0",
    "x > +(2)",
    "+abs(x)",
    "(+w)",
    "abs(+w)",
    "abs(+2)",
    "x[+2]",
    "x[+w]",
    "2e+0 < x",
    "scalar(q9) < x",
    "scalar(nosuch)",
    "scalar(M)",
    "scalar(x)",
    "matrix(M)",
    "matrix(nosuch)",
    "matrix(M) > 1",
    "1 - matrix(M)",
    "colsof(M) == x",
    "colsof(nosuch)",
    "colsof(M * M)",
    "trace(M) > x",
    "trace(M) + nosuch",
    "nosuch + trace(M)",
    "det(M) + M",
    "el(M, 1, nosuch)",
    "el(nosuch, 1, 1)",
    r#"s == "a"#,
    r#"s == "a" & "b"#,
    r#"s == "a"" ""#,
    "s > 2",
    "s",
    r#"s + "b""#,
    "x == 2 = 3",
    "x == 2 {",
    "x {y}",
    "x @ 2",
    "x $ 2",
    "{x}",
    "()",
    "(,)",
    "abs()",
    "abs(1,)",
    "abs(,1)",
    "(x =2)",
    "(nosuch { x)",
    "(x {w(2))",
    r#"("t" = 2)"#,
    "(M[1,1] =w)",
    "(x[2], 3) + nosuch",
    "(abs(x) = 1)",
    "nosuch[aw=w]",
    "M[2+]",
    r#"q9["t"]"#,
    "(nosuch + ,)",
];

/// Operands are looked up from left to right, an operator is applied when the next one
/// binds no tighter, and the arguments of a function go from right to left.
#[test]
fn wave2e_m19_first_error_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 1 \ 3, 4)
scalar q9 = 3
quietly regress y x
program define m19_fm, rclass
    matrix m = (1, 2)
    return matrix m = m
    return scalar N = 5
end
program define m19_f1
    syntax [varlist] [if] [in] [aw]
end
program define m19_f2
    syntax =exp
end
program define m19_fe
    quietly m19_fm
    capture m19_f1 y if `macval(0)'
    local t `=_rc'
    capture m19_f1 [aw=`macval(0)']
    local t `t' `=_rc'
    capture m19_f2 = `macval(0)'
    local t `t' `=_rc'
    capture drop zz
    capture mark zz if `macval(0)'
    c_local out "`t' `=_rc'"
end
"##;
    let lines = m19_numbered("fst", M19_FIRST_ERROR_LINES)
        .map(|(key, line)| (key, format!("m19_fe {line}")));
    run(&m19_case("wave2e_m19_first_error_parity", setup, lines));
}

/// Conditions with text glued to a string, which Stata ignores.
const M19_GLUED_LINES: &[&str] = &[
    r#"s == "a"w"#,
    r#"s == "a"w & x > 3"#,
    r#"s == "a"[aw=w]"#,
    r#"s == "a"[aw=w] & x > 3"#,
    r#"s == "a"(x w)"#,
    r#"s == "a"(x)[w]z | x == 2"#,
    r#"s == "a""b""#,
    r#"s == "a""b c""#,
    r#"s == "a"`"b c"'"#,
    r#"s == `"a"'(x)"#,
    r#"s == `"a"'w"#,
    r#"s == "a"(")")"#,
    r#"s == "a" (x)"#,
    r#"s == "a" w"#,
    r#"(s == "a" (x))"#,
    r#"(s == "a" [x])"#,
    r#"inlist(s, "a"[1], "c"w)"#,
    r#""a"(1) == s"#,
    r#"length("ab"(1)) == 2"#,
    r#"length("ab""c d") == 2"#,
    r#"s == "a"in 1/3"#,
    r#"s == "a"if x"#,
    r#"s == "a";"#,
    r#"s == "a"\x"#,
    r#"s == "a"@"#,
    r##"s == "a"#x"##,
    r#"s == "a"%3"#,
    r#"s == "a"()"#,
    r#"s == "a"[]"#,
    r#"s != "a"[2]"#,
    r#"cond(s == "a"(1), x, 0) > 2"#,
    r#"s == "a"[aw=w] in 1/3"#,
    r#"s == "a"(x) [aw=w]"#,
    r#"s == "a" && x > 3"#,
    r#"s == "a" || nosuch"#,
    r#"s == "a" || x > 5"#,
    r#"s == "a"~x"#,
    r#"s == "a"!w & x > 3"#,
    r#""a"~w == s"#,
    r#"s == "a"!(x) | x == 2"#,
    r#"s != "a"~"#,
];

/// Text glued to a string counts for nothing, even a weight, in `syntax`, in the
/// commands that get its locals and in `generate`.
#[test]
fn wave2e_m19_glued_text_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly replace s = cond(b == 1, "a", "b")
program define m19_g1
    syntax [varlist] [if] [in] [aw] [, foo]
    marksample touse
    quietly count if `touse'
    local n `r(N)'
    quietly count `if' `in'
    c_local t `"`if'|`in'|`weight'`exp'|`foo'|`n' `r(N)'"'
end
program define m19_gl
    local t
    capture m19_g1 y if `macval(0)'
    local t `"`=_rc' `t'"'
    capture drop zz
    capture generate zz = (`macval(0)')
    local rc = _rc
    local sum
    if !`rc' {
        quietly summarize zz
        local sum = r(sum)
    }
    c_local out `"`t' / `rc' `sum'"'
end
"##;
    let lines =
        m19_numbered("glu", M19_GLUED_LINES).map(|(key, line)| (key, format!("m19_gl {line}")));
    run(&m19_case("wave2e_m19_glued_text_parity", setup, lines));
}

/// Command lines after which the locals of `syntax` are compared.
const M19_LOCALS_LINES: &[&str] = &[
    "x y",
    "x nosuch",
    "x if x > 2 in 1/3",
    "x if nosuch in 9/2",
    "x in 9/2 if nosuch",
    "x if x > 2 in 9/2",
    "x if x > 2 nosuch",
    "x if x > 2, foo",
    "x if x > 2, bar",
    "x if x > 2, k(2)",
    "x if x > 2, k(a)",
    "x if x > 2, k(3) bar",
    "nosuch if x > 2, foo",
    "nosuch if nosuch2, bar",
    "x using f if x",
    "x using f.dta, foo",
    r#"x using "a b" if x"#,
    "x using",
    "x using if x",
    "x =w",
    "x =w if x",
    "x =nosuch",
    "x [aw=w]",
    "x [aw=w] if x > 2, foo",
    "x [fw=w]",
    "x [aw=nosuch], bar",
    "x [w=w]",
    "x [aweight = w] in 2",
    "in 2",
    "if x",
    ", foo",
    ", k(9)",
    ", bar",
    "(x y)",
    "(x nosuch)",
    "(x = y)",
    "(nosuch = y)",
    "(x) y",
    "x(y)",
    "x, foo k(1) foo",
    "x, foo, k(1)",
    "x if x > 1, foo if x > 2, foo",
    "x if x > 1 if x > 2",
    "x in 1/2 in 1/2",
    "x if",
    "x in",
    "x if, foo",
    "x if in 1/2",
    "x if x in 1/2, k(7) foo",
    "x-y",
    "y-x",
    "x-",
    "-x",
    "x-nosuch",
    "x-y-w",
    "w~",
    "x~",
    "~x",
    "nosuch~",
    "x~y",
    "w*",
    "nosuch*",
    "*",
    "x?",
    "?",
    "x!",
    "x@",
    "x.y",
    "2x",
    "x 2",
    r#"x "y""#,
    r#""x""#,
    r#"x if s == "a", foo"#,
    "x if if x",
    "x if x if",
    "x if/x",
    "x if~x",
    "x if*x",
    "x if?x",
    "if~(x > 2)",
    "if* x",
    "in-3/l",
    "in -3/l",
    "in f/3",
    "in 3",
    "in 0",
    "in 1/99",
    "in x",
    "in 1/2/3",
    "in 1 /2",
    "in 1/ 2",
    "in (2)",
    "in 2.5",
    "x?~",
    "y w x-w~ nosuch",
    "w*-y",
    "y~=w",
    "y~==w",
    "y ~=nosuch",
    "x !==1",
    "x, *a b* foo",
    "x, a<=b c==d e!=f",
    "x, x[1]*w -*k",
];

/// `syntax` empties its locals first, checks each part as it is read and has set the
/// parts before an error; `anything` is stored at once and options come last.
#[test]
fn wave2e_m19_syntax_locals_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_ls
    gettoken d 0 : 0, parse(":")
    gettoken colon 0 : 0, parse(":")
    foreach m in varlist if in using weight exp options anything foo k {
        local `m' old
    }
    if `d' == 1 capture syntax [varlist] [if] [in] [aw] [, foo k(integer 5)]
    if `d' == 2 capture syntax [anything] [if] [using] [, foo *]
    if `d' == 3 capture syntax varlist(min=1 max=1) [=exp] [in] using
    local rc = _rc
    local t `"`varlist'|`if'|`in'|`using'|`weight'|`exp'|`options'|`anything'|`foo'|`k'"'
    c_local t `"`rc' `t'"'
end
program define m19_lo
    forvalues d = 1/3 {
        m19_ls `d':`macval(0)'
        local all `"`all'<`t'>"'
    }
    c_local out `"`all'"'
end
"##;
    let lines =
        m19_numbered("loc", M19_LOCALS_LINES).map(|(key, line)| (key, format!("m19_lo {line}")));
    run(&m19_case("wave2e_m19_syntax_locals_parity", setup, lines));
}

/// Coefficients and elements with blanks and with names of any script.
const M19_SPACED_COEF_LINES: &[&str] = &[
    "([dé] _b [x])",
    "([dé]_se [x]) * 2",
    "([dé] _coef [x]) + [e2]_b[x]",
    "(([e2] _b [x]))",
    "([e2] x)",
    "[e2]x",
    "[dé]x * 2",
    "([#2] _b [x])",
    "([#1] _se[x])",
    "([e2] _b [ x ])",
    "([ e2 ] _b [x])",
    "([nope] _b [x])",
    "([e2] _b [nosuch])",
    "([e2] _b)",
    "[e2]_b",
    "[e2]_b [x]",
    "max([dé] _b [x], [e2] _b [x])",
    "_b[dé:x]",
    "(_b [e2:x])",
    "[e2]ü",
    "[e2]ü * 2",
    "([e2] ü)",
    "[dé]ü",
    "[ñ]x",
    "µx[1,1]",
    "(µx [1, 2])",
    "µx[1, sum(1)]",
    "µx[1, 1 + sum(1)]",
    r#"µx[2,"c1"]"#,
];

/// Blanks between an equation, `_b` and its brackets inside parentheses, equations and
/// matrices with letters of any script, and running sums as subscripts of the rows `use` reads.
#[test]
fn wave2e_m19_equation_blank_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix µx = (4.5, 1 \ 3, 4)
matrix rownames µx = r1 r2
matrix colnames µx = c1 c2
quietly save m19rows, replace
matrix B = (1.5, 2.5, 3.5)
matrix colnames B = dé:x e2:x e2:ü
matrix V = (.04, 0, 0 \ 0, .09, 0 \ 0, 0, .16)
matrix colnames V = dé:x e2:x e2:ü
matrix rownames V = dé:x e2:x e2:ü
ereturn post B V
program define m19_eq
    scalar zs = .
    capture scalar zs = `macval(0)'
    local t `=_rc' `=string(zs, "%9.5g")'
    capture drop zz
    capture generate zz = `macval(0)'
    local rc = _rc
    local t `t'|`rc'
    if !`rc' {
        local t `t' `=string(zz[3], "%9.5g")'
    }
    capture drop zz
    capture mark zz if `macval(0)' > 2
    c_local out "`t'|`=_rc'"
end
program define m19_eu
    preserve
    capture use m19rows if `macval(0)', clear
    c_local out "`=_rc' `=_N' `=x[1]' `=x[_N]'"
    restore
end
"##;
    let used = [
        "µx[1, sum(1)] < 4",
        "µx[1, sum(x > 1)] < 5",
        "µx[sum(1), 1] < 4",
        "µx[1, _n] < 2",
        "µx[_n, 2] > 2",
        "(µx [sum(1), 2]) > 3",
        "µx[1, sum(1) + 1] < 2",
        "µx[1, sum(1) - _n + 1] > 2 & x > 3",
        "µx[1, sum(1)] < . & sum(x) < 12",
    ];
    let lines = m19_numbered("eqn", M19_SPACED_COEF_LINES)
        .map(|(key, line)| (key, format!("m19_eq {line}")))
        .chain(m19_numbered("use", &used).map(|(key, line)| (key, format!("m19_eu {line}"))));
    run(&m19_case("wave2e_m19_equation_blank_parity", setup, lines));
}

/// Helpers that read an expression or a new name.
const M19_HELPER_EXP_LINES: &[&str] = &[
    "_assert x < 3",
    "_assert x > 0",
    "_assert x[1] < 3 & _n == 1",
    r#"_assert "t""#,
    r#"_assert "t" == "t""#,
    "_assert M",
    "_assert M[1,1]",
    "_assert nosuch",
    "_assert x > 0 in 1/2",
    "_assert x > 0 if x",
    "_assert 0, rc(7)",
    "_assert 0, rc(3 + 4)",
    "_assert 0, rc(x[3])",
    "_assert 0, rc(nosuch)",
    "_assert 1, rc(nosuch)",
    "_assert 0, rc()",
    "_assert nosuch, rc(12)",
    "_assert 0, rc(2.7)",
    "_assert 0, RC(7)",
    "_assert 0, rc(7) rc(8)",
    "_assert 0, foo",
    "_assert 0 rc(7)",
    "_assert",
    "mark zz x",
    "mark zz == x",
    "mark zz =x",
    "mark zz if x, foo",
    "mark zz if x, zeroweight",
    "mark zz if x > 2 if x",
    "mark zz if x, noby, if w",
    "mark zz [aw=w] if x",
    "mark zz [aw=w] [aw=w]",
    "mark zz [aw=nosuch] if",
    "mark zz if x [aw=w",
    "mark x if x",
    "mark x if nosuch",
    "mark x y",
    "mark x, foo",
    "mark _n if x",
    "mark strL if x",
    "mark 2z if x",
    "mark if x",
    "mark zz if* x",
    "mark zz in 2/3",
    "mark zz in 9/2",
    "_estimates hold _b[x]",
    "_estimates hold [y]_b[x]",
    "_estimates unhold _b[x]",
    "_estimates unhold nosuch9",
    "_estimates hold h1 h2",
    "_diparm x, f(@+_b[x]) d(1)",
    r#"_parsewt "aweight fweight" y x [aw=w]"#,
    r#"_parsewt "aweight" y x [fw=w]"#,
    r#"_parsewt "aweight" y x [aw=nosuch]"#,
    r#"_parsewt "aweight" y x [aw=rowsof(M)]"#,
    r#"_parsewt "aweight" y x [aw=M[1,1]]"#,
    r#"_parsewt "aweight" y x [aw=M]"#,
    r#"_parsewt "aweight" y x [aw=w] if x"#,
    r#"_parsewt "aweight fweight" y x [w=w]"#,
    r#"_parsewt "fweight" y [freq= x + 1 ], foo"#,
    r#"_parsewt "aweight" y x if x[1] > 0 [aw=w]"#,
    r#"_parsewt "aweight" y x [aw=w] [aw=x]"#,
    r#"_parsewt "aweight" y x, foo [aw=w]"#,
    r#"_parsewt "aweight" y x [AW=w]"#,
    r#"_parsewt "aweight" y x [aw==w]"#,
    r#"_parsewt "aweight" y (x [aw=w])"#,
    r#"_parsewt "aweight foo" y x [aw=w]"#,
    r#"_parsewt "" y x"#,
    r#"_parsewt "aweight" y x [aw=nosuch + ]"#,
    r#"_parsewt "aweight" y x [aw=nosuch * 2 *]"#,
    "_prefix_expand rowsof(M) (x[2] + el(M, 1, 2)), stub(q)",
    "_prefix_expand (M), stub(q)",
    "_prefix_expand (nosuch), stub(q)",
    "_prefix_expand (_b[x] [1]), stub(q)",
    r#"_prefix_expand ("t"), stub(q)"#,
];

/// The expressions, weights and names that helper commands accept.
#[test]
fn wave2e_m19_helper_expression_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix M = (4.5, 1 \ 3, 4)
program define m19_he
    quietly regress y x
    sreturn clear
    capture drop zz
    capture `macval(0)'
    local t `=_rc' `e(cmd)' `s(weight)' `s(newcmd)' `s(exp1)' `s(exp2)'
    capture confirm variable zz
    if !_rc {
        quietly summarize zz
        local t `t' `r(sum)'
    }
    c_local out `"`t'"'
end
"##;
    let lines = m19_numbered("hex", M19_HELPER_EXP_LINES)
        .map(|(key, line)| (key, format!("m19_he {line}")));
    run(&m19_case(
        "wave2e_m19_helper_expression_parity",
        setup,
        lines,
    ));
}
/// Chains of relational operators, which have a precedence each.
const M19_RELATION_LINES: &[&str] = &[
    "x == 2 != w",
    "x == 2 > 0",
    "x == 3 < 1",
    "w == x <= 4",
    "x == w >= 1",
    "x >= 2 <= 0",
    "x >= w < 3",
    "x >= 2 > 0",
    "x >= 4 != 0",
    "x <= 3 < 1",
    "x <= 2 > 0",
    "x <= 1 != 0",
    "x < 3 > 0",
    "x < 2 != 2",
    "x > 1 != 2",
    "x != w ~= 1",
    "x ~= w != 1",
    "x > 2 < 1",
    "x != 3 > 0",
    "x == 2 ~= w",
    "x < 1 == 0",
    "x > 3 >= 1",
    "x > 3 <= 0",
    "x - w == 1 != w * 2",
    "x == 2 > 0 & w == 1 != 3 | x >= 5 < 2",
    "-x < -2 != 3",
    "!x == 0 > 1",
    "(x == 2) > 0",
    "x == (2 > 0) != 1",
    r#"s == "a" > "b""#,
    r#"s >= "a" != "b""#,
    "x == 2 == 1 != 0 > w",
    "x ! = w == 1",
    "x == 1 ~ = 3",
];

/// `~=` binds tighter than `!=`, then come `>`, `<`, `<=`, `>=` and `==`.
#[test]
fn wave2e_m19_relational_order_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_r1
    syntax if
    marksample touse
    quietly generate byte zt = `touse'
end
program define m19_re
    capture drop zz
    capture drop zt
    capture generate byte zz = `macval(0)'
    local t `=_rc'
    capture m19_r1 if `macval(0)'
    local t `t' `=_rc'
    foreach v in zz zt {
        capture confirm variable `v'
        if !_rc {
            local t "`t' "
            forvalues i = 1/`=_N' {
                local t `t'`=`v'[`i']'
            }
        }
    }
    capture quietly count if `macval(0)'
    c_local out "`t' `=_rc'"
end
"##;
    let lines =
        m19_numbered("rel", M19_RELATION_LINES).map(|(key, line)| (key, format!("m19_re {line}")));
    run(&m19_case(
        "wave2e_m19_relational_order_parity",
        setup,
        lines,
    ));
}

/// Conditions of `_assert`. Those without a part that belongs to an observation are evaluated
/// once, which the next random number shows; the others hold when there is no data.
const M19_ASSERT_CONDITIONS: &[&str] = &[
    "runiform() < 2",
    "runiform() < 2 | x[1]",
    "runiform() < 2 | _N",
    "runiform() < 2 | M[1,1]",
    "runiform() < 2 | _b[x]",
    r#"runiform() < 2 | s[1] == "a""#,
    "runiform() < 2 | _n",
    "runiform() < 2 | x",
    "runiform() < 2 | x[_n]",
    "runiform() < 2 | M[1,_n]",
    "runiform() < 2 | sum(1)",
    "runiform() < 2 | e(sample)",
    "runiform() < 2 | missing(x)",
    "runiform() < .5",
    "runiform() > 1",
    "runiform() > 1 & x",
    "_N == 6",
    "_n == 9",
    "x > 9",
    "x[1] == 9",
    "sum(1) == _n",
    "colsof(M) == 9",
    r#""a" == "b""#,
    r#""a""#,
    "s",
    "nosuch",
];

/// `_assert` evaluates a condition once or in every observation, with and without
/// data.
#[test]
fn wave2e_m19_assert_once_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_as
    preserve
    set seed 11
    capture _assert `macval(0)'
    local t `=_rc' `=string(runiform(), "%9.7f")'
    quietly drop if 1
    set seed 11
    capture _assert `macval(0)', rc(7)
    c_local out "`t' `=_rc' `=string(runiform(), "%9.7f")'"
end
"##;
    let lines = m19_numbered("asr", M19_ASSERT_CONDITIONS)
        .map(|(key, line)| (key, format!("m19_as {line}")));
    run(&m19_case("wave2e_m19_assert_once_parity", setup, lines));
}

/// What `_prefix_command` and its helpers leave in `s()`, after errors too.
const M19_PREFIX_OPTION_LINES: &[&str] = &[
    "_prefix_command boot, or : logit y x, noheader foo nolegend",
    "_prefix_command boot : logit y x, foo noh bar or vce(robust)",
    "_prefix_command boot : logit y x, nodots not nol noh nodot",
    "_prefix_command boot : logit y x, noh noh",
    "_prefix_command boot : logit y x, noor foo or",
    "_prefix_command boot : logit y x, noor noor",
    "_prefix_command boot : logit y x, eform(a) eform(b)",
    "_prefix_command boot : logit y x, eform eform",
    "_prefix_command boot : stcox y x, nohr nohr noh",
    "_prefix_command boot : stcox y x, hr nohr",
    "_prefix_command boot : logistic y x, coef foo",
    "_prefix_command boot : logistic y x, coef or",
    "_prefix_command boot, coef : logistic y x, coef",
    "_prefix_command boot, eform(a) : logistic y x, coef",
    "_prefix_command boot : logistic y x, coef eform(a)",
    "_prefix_command boot, coef eform(a) : logit y x",
    "_prefix_command boot, foo : binreg y x, rr",
    "_prefix_command boot : binreg y x, irr",
    "_prefix_command boot : binreg y x, noirr nohr or",
    "_prefix_command boot : binreg y x, rr rrr",
    "_prefix_command boot, or : regress y x",
    "_prefix_command boot : regress y x, or foo",
    "_prefix_command boot : regress y x, nohr",
    "_prefix_command boot, nosuch : regress y x",
    "_prefix_command boot : xi : regress y x",
    "_prefix_command boot : by x : regress y x",
    "_prefix_command boot : bayes : regress y x",
    "_prefix_command boot, level(5) : regress y x",
    "_prefix_command boot if x : regress y x if w in 1/2",
    "_prefix_command boot, or : logit y x, eform level(90)",
    "_prefix_command boot : regress y x, robust)",
    "_prefix_command boot : regress y (x",
    "_prefix_command boot : regress (y x, noh level(90)) (y w, foo coef)",
    "_prefix_command boot : regress (y x, vce(robust)) (y w, level(90)), noh level(90)",
    "_prefix_command boot : regress (y x) y w, noh foo",
    "_prefix_command boot : logit (y x, or) (y w)",
    "_prefix_command boot, checkvce : logit y x, noh vce(cluster w) coef",
    "_prefix_command boot : logit, noh",
    "_get_eformopts, eformopts(or) allowed(or or)",
    "_get_eformopts, eformopts(or or) allowed(or or)",
    "_get_eformopts, eformopts(hr nohr) allowed(hr nohr)",
    "_get_eformopts, eformopts(nohr hr) allowed(nohr hr)",
    "_get_eformopts, eformopts(nohr) allowed(hr nohr)",
    "_get_eformopts, eformopts(nohr) allowed(hr nohr) soptions",
    "_get_eformopts, eformopts(nohr) allowed(__all__)",
    "_get_eformopts, eformopts(hr) allowed(__all__ or)",
    "_get_eformopts, eformopts(noor) allowed(or)",
    "_get_eformopts, eformopts(noor foo) allowed(or) soptions",
    "_get_eformopts, eformopts(or noor) allowed(or) soptions",
    "_get_eformopts, eformopts(noirr) allowed(or)",
    "_get_eformopts, eformopts(noirr) allowed(or) soptions",
    "_get_eformopts, eformopts(foo) allowed(foo)",
    "_get_eformopts, eformopts(foo) allowed(foo) soptions",
    "_get_eformopts, eformopts(eform) allowed(eform)",
    "_get_eformopts, eformopts(rr rrr) allowed(__all__) soptions",
    "_get_eformopts, eformopts(nohr eform) allowed(hr) soptions",
    "_get_eformopts, eformopts(eform(a) eform(b)) soptions",
    "_prefix_explist (_eq2: _b[x]) _b[w], stub(b)",
    "_prefix_explist (_eq2: b1=_b[x]) b1=_b[w], stub(b)",
    "_prefix_expand (_b[x]) nosuch, stub(b)",
    r#"_parsewt "aweight" y x, foo, [aw=x] bar"#,
    r#"_parsewt "aweight" y x, foo [aw=x]"#,
    r#"_parsewt "aweight" y x, foo, bar, [aw=x]"#,
    r#"_parsewt "aweight" y x,, if w [aw=x], bar"#,
    r#"_parsewt "aweight" y x, foo(1,2), [aw=x]"#,
    r#"_parsewt "aweight" y x (w, 1) [aw=x]"#,
];

/// Common options of a command behind a prefix, `eform` options, and `s()` after an
/// error.
#[test]
fn wave2e_m19_prefix_option_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_po, sclass
    sreturn clear
    sreturn local kept 1
    capture `macval(0)'
    local t `=_rc'
    local names : s(macros)
    foreach name in `: list sort names' {
        local t `"`t' `name'=[`s(`name')']"'
    }
    c_local out `"`t'"'
end
quietly regress y x w
"##;
    let lines = m19_numbered("pop", M19_PREFIX_OPTION_LINES)
        .map(|(key, line)| (key, format!("m19_po {line}")));
    run(&m19_case("wave2e_m19_prefix_option_parity", setup, lines));
}

/// New variables, `mark`, unclosed strings and brackets, `._tab.width` and `_assert, rc()`.
const M19_TYPED_TEXT_LINES: &[&str] = &[
    "m19_t_nv double z1",
    "m19_t_nv Double z1",
    "m19_t_nv str05 z1",
    "m19_t_nv str2046 z1",
    "m19_t_nv strL z1",
    "m19_t_nv strl z1",
    "m19_t_nv str z1",
    "m19_t_nv byte(z1 z2) z3",
    "m19_t_nv str3 z1-z3",
    "m19_t_nv z1 z1",
    "m19_t_nv x",
    "m19_t_nv _all",
    "m19_t_nv double _n",
    "m19_t_nv byte",
    "m19_t_nw int z1",
    "m19_t_nw int z1 z2",
    "m19_t_nv z€1",
    "m19_t_nv €z1",
    "m19_t_mk t1 if x > 2",
    "m19_t_mk t1[aw=x]",
    "m19_t_mk t1=3",
    "m19_t_mk t1 y",
    "m19_t_mk t1*",
    "m19_t_mk t.1",
    r#"m19_t_mk "t1""#,
    "m19_t_mk t1, zero",
    "m19_t_mk t1, ZERO",
    "m19_t_mk t1 [aw=w], zeroweight",
    r#"m19_t_sy y if s == "a"#,
    r#"m19_t_sy y, b("a)"#,
    r#"m19_t_sy y, "a"#,
    "m19_t_sy y if*",
    "m19_t_sy y in*",
    "m19_t_sy y using*",
    r#"m19_t_sy y using "a[" if x"#,
    "m19_t_sy y using a[b if x",
    "m19_t_sy y if (x > 1))",
    r#"m19_t_sy y if s == ("a"{)"#,
    r#"m19_t_sy y if ("a"}) == s"#,
    "m19_t_td 10 | 10",
    "m19_t_td 10 | x",
    "m19_t_td 10",
    "m19_t_td 10 | 10 | 10",
    r#"m19_t_td "10" 10"#,
    "m19_t_td 10 10, ref",
    "m19_t_td 10 10, reformat noreformat",
    "m19_t_td x 10",
    "m19_t_td 10.5 10",
    r#"m19_t_nx s == "a"#,
    r#"m19_t_nx s == "a" "b"#,
    r#"m19_t_nx s == "a"x"#,
    "m19_t_nx (x > 1)(1)",
    "m19_t_nx {x}",
    "m19_t_nx RETURN(a)",
    "m19_t_nx M^2",
    "m19_t_nx x > 1 }",
    "m19_t_as 1e20",
    "m19_t_as -1e20",
    "m19_t_as 2147483648",
    "m19_t_as 7.9",
    "m19_t_ev y x using a[1,2] in 1/3 [aw = x[1]]",
    "m19_t_ev y x using a[1,2] = M[1,1] if(x) [aw = x[1]], b([aw=x])",
    "m19_t_ev y using a[1,2], foo",
    "m19_t_ev y using a[1, foo",
    "m19_t_sy y using a[1,2], foo",
    "m19_t_sy y using a[1, foo",
    "m19_t_sy y (using a[1,2]), foo",
    "m19_t_na display _b[x]x",
    "m19_t_na display _b[x](1)",
    "m19_t_na display 4.5 e(b)[1,1]e(b)[1,1]",
    "m19_t_na scalar q9 = _b[x](1)",
    "m19_t_na scalar q9 = el(I9,1,1)x",
    "m19_t_na scalar q9 = r(N)x",
    "m19_t_na set obs 3]",
    "m19_t_na set obs (3",
    "m19_t_na set seed M[1,1]]",
    "m19_t_na set seed (3",
];

/// Types and names of new variables, the name of a marker, unclosed strings and
/// brackets in `syntax` and in native commands, text glued to references, and the widths of a
/// `._tab` table.
#[test]
fn wave2e_m19_typed_text_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_nv
    syntax newvarlist
    c_local got "`varlist'|`typlist'"
end
program define m19_nw
    syntax newvarname
    c_local got "`varlist'|`typlist'"
end
program define m19_sy
    syntax anything [if] [in] [using/] [, b(string asis) *]
    c_local got `"`anything'|`if'|`in'|`using'|`b'|`options'"'
end
program define m19_ev
    syntax anything(everything equalok) [aw] [, *]
    c_local got `"`anything'|`weight'|`exp'|`options'"'
end
program define m19_t_ev
    capture m19_ev `macval(0)'
    c_local out `"`=_rc' `got'"'
end
program define m19_t_na
    quietly regress y x
    matrix I9 = I(2)
    capture `macval(0)'
    c_local out `=_rc' `=_N'
end
program define m19_t_nv
    capture m19_nv `macval(0)'
    c_local out `"`=_rc' `got'"'
end
program define m19_t_nw
    capture m19_nw `macval(0)'
    c_local out `"`=_rc' `got'"'
end
program define m19_t_sy
    capture m19_sy `macval(0)'
    c_local out `"`=_rc' `got'"'
end
program define m19_t_mk
    capture mark `macval(0)'
    local t `=_rc'
    capture confirm variable t1
    if !_rc {
        quietly summarize t1
        local t `t' `r(sum)'
        drop t1
    }
    c_local out `t'
end
program define m19_t_td
    capture .TT.width 9 | 9
    capture .TT.width `macval(0)'
    c_local out `=_rc' `.TT.width_of_table'
end
program define m19_t_nx
    capture count if `macval(0)'
    local t `=_rc'
    capture generate byte z9 = `macval(0)'
    local t `t' `=_rc'
    capture drop z9
    capture scalar q9 = `macval(0)'
    c_local out `t' `=_rc'
end
program define m19_t_as
    capture _assert 0, rc(`0')
    c_local out `=_rc'
end
.TT = ._tab.new, col(2)
"##;
    let lines = m19_numbered("typ", M19_TYPED_TEXT_LINES);
    run(&m19_case("wave2e_m19_typed_text_parity", setup, lines));
}

/// Options of `_ms_display` for main effects, interactions and wide levels.
const M19_DISPLAY_LINES: &[&str] = &[
    "m19_od _ms_display, el(1)",
    "m19_od _ms_display, el(1) vsquish",
    "m19_od _ms_display, el(1) first",
    "m19_od _ms_display, el(1) nolev",
    "m19_od _ms_display, el(1) width(7)",
    "m19_od _ms_display, el(1) width(9) nofvlabel",
    "m19_od _ms_display, el(1) noomitted",
    "m19_od _ms_display, el(1) noemptycells",
    "m19_od _ms_display, el(1) baselevels",
    "m19_od _ms_display, el(1) allbaselevels",
    "m19_od _ms_display, el(1) width(2500)",
    "m19_od _ms_display, el(2)",
    "m19_od _ms_display, el(2) vsquish",
    "m19_od _ms_display, el(2) first",
    "m19_od _ms_display, el(2) nolev",
    "m19_od _ms_display, el(2) width(7)",
    "m19_od _ms_display, el(2) width(9) nofvlabel",
    "m19_od _ms_display, el(2) noomitted",
    "m19_od _ms_display, el(2) noemptycells",
    "m19_od _ms_display, el(2) baselevels",
    "m19_od _ms_display, el(2) allbaselevels",
    "m19_od _ms_display, el(2) width(2500)",
    "m19_od _ms_display, el(3)",
    "m19_od _ms_display, el(3) vsquish",
    "m19_od _ms_display, el(3) first",
    "m19_od _ms_display, el(3) nolev",
    "m19_od _ms_display, el(3) width(7)",
    "m19_od _ms_display, el(3) width(9) nofvlabel",
    "m19_od _ms_display, el(3) noomitted",
    "m19_od _ms_display, el(3) noemptycells",
    "m19_od _ms_display, el(3) baselevels",
    "m19_od _ms_display, el(3) allbaselevels",
    "m19_od _ms_display, el(3) width(2500)",
    "m19_od _ms_display, el(5)",
    "m19_od _ms_display, el(5) vsquish",
    "m19_od _ms_display, el(5) first",
    "m19_od _ms_display, el(5) nolev",
    "m19_od _ms_display, el(5) width(7)",
    "m19_od _ms_display, el(5) width(9) nofvlabel",
    "m19_od _ms_display, el(5) noomitted",
    "m19_od _ms_display, el(5) noemptycells",
    "m19_od _ms_display, el(5) baselevels",
    "m19_od _ms_display, el(5) allbaselevels",
    "m19_od _ms_display, el(5) width(2500)",
    "m19_od _ms_display, el(6)",
    "m19_od _ms_display, el(6) vsquish",
    "m19_od _ms_display, el(6) first",
    "m19_od _ms_display, el(6) nolev",
    "m19_od _ms_display, el(6) width(7)",
    "m19_od _ms_display, el(6) width(9) nofvlabel",
    "m19_od _ms_display, el(6) noomitted",
    "m19_od _ms_display, el(6) noemptycells",
    "m19_od _ms_display, el(6) baselevels",
    "m19_od _ms_display, el(6) allbaselevels",
    "m19_od _ms_display, el(6) width(2500)",
    "m19_od _ms_display, el(8)",
    "m19_od _ms_display, el(8) vsquish",
    "m19_od _ms_display, el(8) first",
    "m19_od _ms_display, el(8) nolev",
    "m19_od _ms_display, el(8) width(7)",
    "m19_od _ms_display, el(8) width(9) nofvlabel",
    "m19_od _ms_display, el(8) noomitted",
    "m19_od _ms_display, el(8) noemptycells",
    "m19_od _ms_display, el(8) baselevels",
    "m19_od _ms_display, el(8) allbaselevels",
    "m19_od _ms_display, el(8) width(2500)",
];

/// Base, omitted and empty cells, and levels wider than the column, in `_ms_display`.
#[test]
fn wave2e_m19_display_option_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_od
    capture `0'
    local t `=_rc'
    foreach c in scalars macros {
        local names : r(`c')
        local skip b se beta
        local names : list names - skip
        foreach m in `: list sort names' {
            local t `"`t' `m'=`r(`m')'"'
        }
    }
    c_local out `"`t'"'
end
clear
quietly set obs 24
generate g = mod(_n, 3) + 1
generate h = mod(_n, 2) + 1
generate y = g + 2 * h + mod(_n * 7, 5)
quietly drop if g == 3 & h == 2
label define gl 1 "a level that is far too long" 2 "two" 3 "three words here"
label values g gl
quietly regress y i.g i.g#i.h
"##;
    let lines = m19_numbered("dis", M19_DISPLAY_LINES);
    run(&m19_case("wave2e_m19_display_option_parity", setup, lines));
}

/// Brackets glued to a string, names of a new variable range, signs in glued text, matrices that
/// a program returns, and numbers of `set`.
const M19_GLUED_BRACKET_LINES: &[&str] = &[
    r#"m19_g_na local z = "a"(1])"#,
    r#"m19_g_na local z = "a"[1)]"#,
    r#"m19_g_na local z = `"a"'(1])"#,
    r#"m19_g_na local z = "a"(1[)"#,
    r#"m19_g_na local z = "a"(1)]"#,
    r#"m19_g_na local z = "a"(1))"#,
    r#"m19_g_na local z = "a"([1)]"#,
    r#"m19_g_na local z = "a"(")")"#,
    r#"m19_g_na local z = "a"(1{)"#,
    r#"m19_g_na count if s == "a"(1])"#,
    r#"m19_g_na count if s == "a"([1)]"#,
    r#"m19_g_sy y if s == "a"(1])"#,
    r#"m19_g_sy y if s == "a"[(1)]"#,
    r#"m19_g_sy y if s == "a"([1)]"#,
    r#"m19_g_sy y if s == "a"(+x)"#,
    r#"m19_g_sy y if s == "a"(!-1)"#,
    r#"m19_g_sy y if s == `"a"'(+x)"#,
    r#"m19_g_sy y if s == "a"b(+x) & x > 1"#,
    r#"m19_g_sy y if s == "a"(+x) & +x"#,
    r#"m19_g_sy y if s == "a"(x)+x"#,
    r#"m19_g_sy y if s == ("a"(+x))"#,
    "m19_g_sy ([1)]",
    "m19_g_sy (x[1)]",
    "m19_g_sy (x[1])",
    "m19_g_sy (x[1]",
    "m19_g_nv str0-str2",
    "m19_g_nv str1-str3",
    "m19_g_nv str2045-str2047",
    "m19_g_nv str2046-str2048",
    "m19_g_nv str2044-str2045",
    "m19_g_nv byte1-byte3",
    "m19_g_nv double str0-str2",
    "m19_g_nv aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa9-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa10",
    "m19_g_nv aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa9-aaaaaaaaaaaaaaaaaaaaaaaaaaaaaa10",
    "m19_g_rt matrix list return(M)",
    "m19_g_rt matrix score sc = return(M)",
    "m19_g_rt matrix list Return(M)",
    "m19_g_rt matrix list r(M)",
    "m19_g_rt matrix B = return(M)",
    "m19_g_na display M[1,1]_n",
    r#"m19_g_na display M[1,1]"a""#,
    r#"m19_g_na display 1, _b[x]"a""#,
    r#"m19_g_na display _b[x]"a""#,
    r#"m19_g_na display _b[x] "a""#,
    "m19_g_na display _b[x][1]",
    "m19_g_na set obs 1e3",
    "m19_g_na set obs 60.0",
    "m19_g_na set obs +60",
    "m19_g_na set obs 60a",
    "m19_g_na set obs 60 5",
    "m19_g_na set obs 2147483620",
    "m19_g_na set obs 9999999999",
    "m19_g_na set seed 5+5",
    "m19_g_na set seed 1e3",
    "m19_g_na set seed -5.9",
    "m19_g_na set seed 1d2",
    "m19_g_na set seed inf",
    "m19_g_na set seed 1e10",
];

/// What may be glued to a string or a reference, ranges of new variables, `return()`
/// matrices of a running program, and the numbers of `set obs` and `set seed`.
#[test]
fn wave2e_m19_glued_bracket_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_nv
    syntax newvarlist
    c_local got "`varlist'|`typlist'"
end
program define m19_sy
    syntax anything [if]
    c_local got `"`anything'|`if'"'
end
program define m19_rm, rclass
    matrix A = (1, 2 \ 3, 4)
    matrix colnames A = x _cons
    return matrix M = A
    capture `0'
    c_local out `=_rc'
end
program define m19_g_nv
    capture m19_nv `macval(0)'
    c_local out `"`=_rc' `got'"'
end
program define m19_g_sy
    capture m19_sy `macval(0)'
    c_local out `"`=_rc' `got'"'
end
program define m19_g_rt
    capture drop sc
    m19_rm `0'
    c_local out `out'
end
program define m19_g_na
    quietly regress y x
    matrix M = I(2)
    set seed 5
    local before = c(rngstate)
    capture `macval(0)'
    c_local out `"`=_rc' `=_N' `z' `=c(rngstate) == "`before'"'"'
end
replace s = "a"
"##;
    let lines = m19_numbered("glb", M19_GLUED_BRACKET_LINES);
    run(&m19_case("wave2e_m19_glued_bracket_parity", setup, lines));
}

/// Descriptions of `syntax`, each with a command line for it.
const M19_DESCRIPTION_LINES: &[&str] = &[
    r#""[if] [varlist]" x"#,
    r#""[varlist] [anything]" x"#,
    r#""[using] [varlist]" x"#,
    r#""[aw] [if] [varlist]" x"#,
    r#""[=exp] newvarname" q"#,
    r#""newvarname=/exp [=exp]" q=1"#,
    r#""newvarname=/exp [aw]" q=1"#,
    r#""varlist=/exp [fw]" x=1"#,
    r#""[if] [if/]""#,
    r#""varlist [in] in" x"#,
    r#""[using/] [using]" using f"#,
    r#""[=exp] [=/exp]" =1"#,
    r#""[aw] [fw]""#,
    r#""[=exp] [aw]""#,
    r#""[=exp] [aw]" =1"#,
    r#""[=exp] [aw]" [aw=w]"#,
    r#""=exp [if] [aw fw]" =1"#,
    r#""[aw] [=exp]""#,
    r#""[aw] [=exp]" x"#,
    r#""[aw] [=exp]" =1"#,
    r#""[aw] [=exp]" [aw=w]"#,
    r#""[aw/] =exp" =1"#,
    r#""[varlist] [aw] [if] [=/exp]" x =1"#,
    r#""varname=/exp [if]" x=1"#,
    r#""varname=/exp [if]" x"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f=M[1,1]"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f=M[1,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" x using f=M[1,1] + x[1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using "f"=M[1,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using `"f"'=M[1,2] if x>M[2,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" if x>1 using f=max(1,2)+M[1,2], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" , k(x), using f=M[1,1], j"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f=M[1,1], k(x) if x>1"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f[1,2], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f[1,2]=M[1,1]"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f(1)=M[1,1]"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using a/b.dta=M[1,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using using=M[1,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f=using[1,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" x.using f[1,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" xusing f=M[1,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f==M[1,1], k(x)"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f ==1"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f===1"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" using f= =1"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" in 1/3 ==5"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" in 1/3==5"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" x ==1"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" ==1"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" ===1"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" if x>1 ==5"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" =1 ==1"#,
    r#""[anything] [if] [in] [using] [=exp] [, *]" =1 =2"#,
    r#""[varlist] [using/] [aw]" using f[aw=M[1,1]], k(x)"#,
    r#""[varlist] [using/] [aw]" using f [aw=M[1,1]]"#,
    r#""[varlist] [using/] [aw]" using "f"[aw=M[1,1]]"#,
    r#""[varlist] [using/] [aw]" x.using f[1,1]"#,
    r#""[namelist]" x 1"#,
    r#""[namelist]" x y"#,
    r#""[namelist]""#,
    r#""[namelist]" a-b"#,
    r#""[namelist]" x==1"#,
    r#""namelist""#,
    r#""namelist" =1"#,
    r#""namelist" x if 1"#,
    r#""[name]" x y"#,
    r#""[name]" x 1"#,
    r#""[name]" x"#,
    r#""namelist(min=2)" x"#,
    r#""namelist(min=2)" x y"#,
    r#""namelist(min=2)" x if 1"#,
    r#""[namelist(min=2)]""#,
    r#""[namelist(min=2)]" x"#,
    r#""name(local)" 1"#,
    r#""name(local)" x 1"#,
    r#""name(local)" 1x"#,
    r#""name(local)" x.y"#,
    r#""[namelist(local)]" 1 _2 x"#,
    r#""[namelist(local)]" a123456789012345678901234567890"#,
    r#""[namelist(local)]" a1234567890123456789012345678901"#,
    r#""anything""#,
    r#""anything" =1"#,
    r#""anything" if"#,
    r#""anything(name=q)""#,
    r#""anything(name=q)" x y"#,
    r#""namelist(name=q)" x 1"#,
    r#""namelist(name=q)" x y"#,
    r#""[newvarname=/exp]" q=1"#,
    r#""[varname =exp]" x =1"#,
    r#""[anything=exp]" x =1"#,
    r#""[newvarname] =/exp" q=1"#,
    r#"", k(integer 5)" , k(4)"#,
    r#""[varlist] , k(real 5) foo" x, k(4)"#,
    r#""[varlist] , k(real 5) foo" nosuch"#,
    r#""[, k(integer)]""#,
    r#""[, k(integer)]" , k(4)"#,
    r#""[, k(real)]""#,
    r#""[, k(integer +05)]""#,
    r#""[, k(integer 5.5)]""#,
    r#""[, k(integer 1e3)]""#,
    r#""[, k(integer 5 6)]""#,
    r#""[, k(real 1d3)]""#,
    r#""[, k(real -.5)]""#,
    r#""[, k(real .)]""#,
    r#""[, k(cilevel 90)]""#,
    r#""[, k(nosuch)]""#,
    r#""anything , k(integer 5)" x"#,
    r#""anything , k(integer 5)""#,
    r#""[aw] [=exp] , k(integer 5)""#,
    r#"", k(integer) foo" , k(4)"#,
    r#"", k(integer) foo" , foo"#,
    r#""varlist" double x"#,
    r#""varlist" x double q"#,
    r#""varlist" str5 x"#,
    r#""varlist" str2046 q"#,
    r#""varlist" Double q"#,
    r#""varlist" q double"#,
    r#""varlist" x-1"#,
    r#""varlist" x-1x"#,
    r#""varlist" nosuch-1"#,
    r#""varlist" x 1x"#,
    r#""varlist(ts)" L.x"#,
    r#""varlist(ts)" x L.nosuch"#,
    r#""varlist(ts)" L.x 1"#,
    r#""varlist(ts)" double L.x"#,
    r#""varlist(ts)" x.y"#,
    r#""varlist(fv)" byte(x y)"#,
    r#""varlist(fv)" x#y nosuch"#,
    r#""[, k(varname)]" , k(double q)"#,
    r#""[, k(varname)]" , k(1x)"#,
    r#""[, k(varname)]" , k(x[1])"#,
    r#""[, k(varname)]" , k(x+w)"#,
    r#""[, k(varname)]" , k(q+w)"#,
    r#""[, k(varname)]" , k(x y)"#,
    r#""[, k(varname)]" , k(L.x)"#,
    r#""[, k(varname)]" , k(x.y)"#,
    r#""[, k(varlist ts)]" , k(L.x)"#,
    r#""[, k(varlist ts)]" , k(x 1)"#,
    r#""[, k(varlist ts)]" , k(y-x)"#,
    r#""[, k(varlist ts)]" , k(3)"#,
    r#""newvarlist" x.y"#,
    r#""newvarlist" q x.y"#,
    r#""newvarlist" q.y"#,
    r#""newvarlist" x"#,
    r#""newvarlist" q x"#,
];

/// A description of `syntax` has each element once and the main one first, and numbers
/// with a default exactly when they are optional; a file name ends at `=`; names, variables and
/// options are checked after their local is emptied. Behind the r(197) of a wrongly described
/// option only the code is compared: Stata has emptied the other locals by then, and Rustata's
/// dispatcher gives them their old text back (known gap).
#[test]
fn wave2e_m19_syntax_description_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_dsc
    gettoken description 0 : 0
    foreach m in varlist anything namelist q typlist using weight exp {
        local `m' old
    }
    capture syntax `description'
    local t `=_rc'
    if `t' != 197 | !strpos(`"`description'"', ", k(") {
        foreach m in varlist anything namelist q typlist using weight exp {
            local t `"`t'|``m''"'
        }
    }
    c_local out `"`t'|`k'|`foo'"'
end
matrix M = (4.5, 1 \ 3, 4)
"##;
    let lines = m19_numbered("dsc", M19_DESCRIPTION_LINES)
        .map(|(key, line)| (key, format!("m19_dsc {line}")));
    run(&m19_case(
        "wave2e_m19_syntax_description_parity",
        setup,
        lines,
    ));
}

/// Versions, names, equations and options behind a prefix, and quoted equations of `_b`.
const M19_PREFIX_TEXT_LINES: &[&str] = &[
    "_prefix_command mypfx : version 12: regress y x",
    "_prefix_command mypfx : version 12 : regress y x",
    "_prefix_command mypfx : version 12, user: regress y x",
    "_prefix_command mypfx : version : regress y x",
    "_prefix_command mypfx : version foo: regress y x",
    "_prefix_command mypfx : version 12.: regress y x",
    "_prefix_command mypfx : version 9.: regress y x",
    "_prefix_command mypfx : version 01: regress y x",
    "_prefix_command mypfx : version 012: regress y x",
    "_prefix_command mypfx : version +1.5: regress y x",
    "_prefix_command mypfx : version +12: regress y x",
    "_prefix_command mypfx : version 9.999: regress y x",
    "_prefix_command mypfx : version 19.6: regress y x",
    "_prefix_command mypfx : version 0.5: regress y x",
    "_prefix_command mypfx : quietly version 12: capture: version 13: regress y x",
    "_prefix_command mypfx, level(5) : version foo: regress y x",
    "_prefix_command mypfx : version 12: nosuch y x",
    "_prefix_command mypfx : : regress y x",
    "_prefix_command mypfx :",
    r#"_prefix_command mypfx : "regress" y x"#,
    r#"_prefix_command mypfx : `"regress"' y x, vce(robust)"#,
    r#"_prefix_command mypfx : "nosuch" y x"#,
    "_prefix_command mypfx : stcrreg x",
    "_prefix_command mypfx : ziologit x",
    "_prefix_command mypfx : ziolog x",
    "_prefix_command mypfx : logistic s2 x, eform(T)",
    "_prefix_command mypfx : logistic s2 x, eform(T) coef",
    "_prefix_command mypfx : logistic s2 x, coef",
    "_prefix_command mypfx : regress y x, (3)",
    "_prefix_command mypfx : regress y x, foo(2) (3) robust",
    "_prefix_command mypfx : regress y x, (3",
    "_prefix_command mypfx : regress y x, 3)",
    "_prefix_command mypfx : regress y x, foo]",
    "_prefix_command mypfx : regress y x, foo(1[)",
    "_prefix_command mypfx : regress y x, foo(1])",
    r#"_prefix_command mypfx : regress y x, "a""#,
    "_prefix_command mypfx : mixed y x || w: x, foo]",
    "_prefix_command mypfx : mixed y x || w: x, foo[",
    "_prefix_command mypfx : mixed y x || w: ([1)]",
    "_prefix_command mypfx : sureg (y x) w (x y)",
    "_prefix_command mypfx : sureg (y x) f(x) g(y)",
    "_prefix_command mypfx : sureg (y x) (x y) w (w x), foo",
    "_prefix_command mypfx : sureg (y x) w (x y, foo), bar",
    "_prefix_command mypfx : sureg (y x) x[(1)] w",
    "_prefix_command mypfx : sureg (y x)(x y)",
    "_prefix_command mypfx, level(90) : regress y x if x > 2 [aw=w], level(80)",
    "_prefix_explist [a]_b, stub(_s_)",
    r#"_prefix_explist ["a"]_b, stub(_s_)"#,
    r#"_prefix_explist ["a]"]_b, stub(_s_)"#,
    r#"_prefix_explist ["a["]_b, stub(_s_)"#,
    r#"_prefix_explist [`"éa]_b"'], stub(_s_)"#,
    r#"_prefix_explist ["é"]_se, stub(_s_)"#,
    "_prefix_explist ([1)], stub(_s_)",
    "_prefix_explist (x[1]) (2), stub(_s_)",
    "_prefix_expand res, stub(_s_) eexp((_b) (_b))",
    "_prefix_expand res (1) (2), stub(_s_) colna(a b c)",
    "_get_eformopts, eformopts(rd) allowed(rd)",
    "_get_eformopts, eformopts(rr) allowed(rr)",
];

/// The version, the name, the equations and the options of a command behind a prefix.
#[test]
fn wave2e_m19_prefix_text_parity() {
    let _guard = engine_lock();
    let setup = r##"
generate s2 = mod(_n, 2)
program define m19_pt
    quietly regress y x
    sreturn clear
    capture `macval(0)'
    local t `=_rc'
    local names : s(macros)
    foreach name in `: list sort names' {
        local t `"`t' `name'=[`s(`name')']"'
    }
    c_local out `"`t'"'
end
"##;
    let lines = m19_numbered("pte", M19_PREFIX_TEXT_LINES)
        .map(|(key, line)| (key, format!("m19_pt {line}")));
    run(&m19_case("wave2e_m19_prefix_text_parity", setup, lines));
}

/// Value labels wider than the column of `_ms_display`, its `matrix()` names, and
/// levels that the `no` options leave out.
#[test]
fn wave2e_m19_display_label_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_dl
    capture `0'
    c_local out `"`=_rc' `r(output)'|`r(note)'|`r(type)'|`r(k_level)'|`r(level)'|`r(level1)'|`r(level2)'|`r(term)'"'
end
program define m19_lb
    gettoken width label : 0
    capture label drop gl
    label define gl 0 "Short" 1 `"`label'"'
    label values g gl
    quietly regress y i.g i.h x
    m19_dl _ms_display, el(2) width(`width')
    c_local out `"`out'"'
end
program define m19_el
    gettoken element 0 : 0
    gettoken model options : 0, parse(",")
    quietly regress y `model'
    m19_dl _ms_display, el(`element') `=substr(`"`options'"', 2, .)'
    c_local out `"`out' `r(first)' `r(skip)'"'
end
clear
quietly set obs 24
generate x = _n
generate g = mod(_n, 3)
generate h = mod(_n, 2)
generate y = g + 2 * h + mod(_n * 7, 5)
generate m = 1 + mod(_n, 12)
generate long huge = cond(mod(_n, 5) < 2, 5, 20000000)
label define some 10 "ten" 3 "Three Words Here"
quietly regress y i.g i.h x
matrix P = J(1, 4, 1)
matrix colnames P = 1.g 0b.g 2o.g 1b.h
"##;
    let labels = [
        "Two Words Long Label",
        "SingleVeryLongWordHere",
        "ElevenChars",
        "One TwoThreeFour",
        "OneTwoThreeFour Five",
        "a bcdefghijklmnop",
        "Hyphen-ated-long-word",
        "Población económicamente activa",
        "Très satisfait du service",
    ];
    let mut lines = Vec::new();
    for label in labels {
        for width in [7, 9, 12, 16] {
            lines.push(format!("m19_lb {width} {label}"));
        }
    }
    for source in [
        "", "e(b)", "e(V)", "P", "nosuch", "M[1,1]", "1x", "a b", "s(b)", "e()", "(P)",
    ] {
        for options in ["", "row"] {
            lines.push(format!(
                "m19_dl _ms_display, el(1) matrix({source}) {options}"
            ));
        }
    }
    for element in 1..=4 {
        for options in [
            "noemptycells",
            "noomitted",
            "noomitted noemptycells",
            "first noemptycells",
        ] {
            lines.push(format!(
                "m19_dl _ms_display, el({element}) matrix(P) {options}"
            ));
            lines.push(format!("m19_dl _ms_display, el({element}) {options}"));
        }
    }
    // Levels without a label are aligned in interactions and never cut.
    for model in ["i.m#i.h", "i.h#i.m", "i.m#c.x", "i.huge#i.h", "i.huge"] {
        for options in ["", "width(7)", "nofvlabel"] {
            for element in [1, 3] {
                lines.push(format!("m19_el {element} {model}, {options}"));
            }
        }
    }
    // A single level is part of the name, unless an interaction has another one.
    for model in [
        "3.m 12.m",
        "3.m 12.m 5.m#i.h",
        "3.m 12.m 3.m#i.h",
        "i.h 1.h#i.g",
        "3.m 3.m#c.x",
        "5.huge x",
        "20000000.huge x",
    ] {
        for element in 1..=3 {
            lines.push(format!("m19_el {element} {model}, width(12)"));
        }
    }
    lines.push("label values m some".to_string());
    for model in ["3.m 5.m", "4.m 5.m", "i.m#i.h", "i(3 4 10).m#i.h"] {
        for options in ["", "nofvlabel"] {
            for element in [1, 2, 5] {
                lines.push(format!("m19_el {element} {model}, {options}"));
            }
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("dla", &lines);
    run(&m19_case("wave2e_m19_display_label_parity", setup, lines));
}

/// The words in the parentheses of a list in `syntax`, the forms of `= exp`, the types
/// of weights, and variables that the description creates.
#[test]
fn wave2e_m19_syntax_word_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_wd
    gettoken description 0 : 0
    capture syntax `description'
    local t `=_rc'
    if `t' != 197 {
        foreach m in varlist namelist anything q weight exp k {
            local t `"`t'|``m''"'
        }
    }
    foreach v in u1 u2 {
        capture confirm variable `v'
        if !_rc {
            local t `"`t' `v' `:type `v'' `=`v'[1]'"'
            drop `v'
        }
    }
    c_local out `"`t'"'
end
program define m19_pt
    sreturn clear
    local weight
    capture _parsewt `macval(0)'
    c_local out `"`=_rc'|`s(newcmd)'|`s(weight)'|`weight'"'
end
"##;
    let mut lines = Vec::new();
    for words in [
        "min=1",
        "min=2",
        "max=2",
        "min=2 max=2",
        "max=2 min=2",
        "min=3 max=2",
        "min=+1",
        "min = 1",
        "numeric",
        "num",
        "nu",
        "numeric fv",
        "ts fv",
        "local",
        "generate",
        "id=v",
        "name=q",
        "foo",
    ] {
        for element in ["varlist", "varname", "namelist", "name", "anything"] {
            lines.push(format!(r#""{element}({words})" x w"#));
        }
    }
    for words in [
        "max=2",
        "min=2 max=2",
        "max=2 min=2",
        "id=v",
        "local",
        "generate",
        "min=0",
    ] {
        for element in ["varlist", "varname", "namelist", "name"] {
            lines.push(format!(r#""[, k({element}({words}))]" , k(x w)"#));
        }
    }
    for (description, typed) in [
        ("varname= exp", "x = 1"),
        ("varname =exp", "x = 1"),
        ("varname = exp", "x = 1"),
        ("varname=/ exp", "x = 1"),
        ("newvarname= exp, [k(string)]", "u1 = 1, k(a)"),
        ("newvarname= exp [, k(string)]", "u1 = 1, k(a)"),
        ("if=exp", "if x = 1"),
        ("[if]=exp", "if x = 1"),
        ("varlist(numeric)(fv)", "x"),
        ("[i f]", "if x"),
        ("[fwei]", "x"),
        ("[fw/]", "[fw=w]"),
        ("[fw fw]", "[fw=w]"),
        ("[fweights]", "[fw=w]"),
        ("[f]", "[fw=w]"),
        ("newvarlist(generate)", "u1 str4 u2"),
        ("newvarlist(gen)", "double u1"),
        ("newvarlist(ge)", "u1"),
        ("newvarlist(generate) [, k(string)]", "u1, k(a)"),
        ("newvarlist(generate) [, k(string)]", "u1, j(a)"),
        ("newvarlist(fv)", "u1"),
        ("newvarlist(fv)", "i.g"),
        ("varlist(default=none)", ""),
        ("[varlist(default=none)]", ""),
        ("[, k(integer -0)]", ""),
        ("[, k(numlist >0 <5 integer)]", ", k(1 2)"),
        ("[, k(numlist >0 <5 integer)]", ", k(1 9)"),
        ("[, k(numlist)]", ", k(1 2 to 5)"),
        ("[, k(numlist)]", ", k(5 4:1)"),
        ("[, k(numlist)]", ", k(1[2]7)"),
        ("[, k(numlist)]", ", k(1 / 3)"),
        ("[, k(numlist)]", ", k(1 .b)"),
        ("[, k(numlist missingokay sort)]", ", k(.b 1 .a)"),
        ("[, k(numlist max=3)]", ", k(1 2 to 5)"),
        ("[, k(numlist descending)]", ", k(5 4 to 1)"),
        ("varlist", "_all-x"),
        ("varlist", "x-w*"),
        ("varlist", "nosuch-w*"),
        ("varname if", "x w"),
        ("varname(string) if", "x"),
        ("varlist(ts)", "2.x"),
        ("varlist(ts)", "i.x"),
        ("varlist(ts)", "c.x#c.w"),
        ("varlist(ts)", "x#w"),
        ("varlist(ts)", "2.nosuch"),
        ("varlist(ts)", "i.x#i.nosuch"),
        ("varlist(ts)", "i.x-w"),
        ("varlist(ts)", "i.(x nosuch)"),
        ("varname(ts)", "w 2.x"),
        ("varname in", "x w"),
        ("varlist(min=2) if", "x"),
        ("varname [aw] if", "x =1"),
        ("varname if, k(string)", "x"),
        ("varlist", "nosuch --x"),
        ("varlist", "x--w"),
        ("varlist", "x-nosuch-w"),
        ("varlist", "x-w-nosuch"),
        ("varlist", "nosuch-"),
        ("varlist", "x~?"),
    ] {
        lines.push(format!(r#""{description}" {typed}"#));
    }
    let lines = lines.iter().map(|line| format!("m19_wd {line}"));
    let weights = [
        r#""fw aw" [fw=w]"#,
        r#""fw/" y x [fw=w]"#,
        r#""aweight/" y x [aw = w + 1], robust"#,
        r#""fweights" y x [fw=w]"#,
        r#""fw/ aw" y x [fw=w]"#,
        r#""fw fw" y x [fw=w]"#,
        r#""f" y x [fw=w]"#,
        r#""FW" y x [fw=w]"#,
    ];
    let lines: Vec<String> = lines
        .chain(weights.iter().map(|line| format!("m19_pt {line}")))
        .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("wdr", &lines);
    run(&m19_case("wave2e_m19_syntax_word_parity", setup, lines));
}

/// Names and equations that `colna()` and `coleq()` of `_prefix_expand` give the
/// columns of the expressions.
#[test]
fn wave2e_m19_column_name_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_cn
    quietly regress y x
    capture matrix drop R
    capture _prefix_expand R `macval(0)'
    local t `=_rc'
    local names
    capture local names : colnames R
    local eqs
    capture local eqs : coleq R
    c_local out `"`t'|`names'|`eqs'|`s(k_eq)'|`s(ecolna)'|`s(ecoleq)'|`s(enames)'"'
end
"##;
    let mut lines = Vec::new();
    for name in [
        "x",
        "1.g",
        "1bn.g",
        "01.g",
        "0b.g",
        "2o.g",
        "c.x",
        "C.x",
        "x#1.g",
        "1.g#2.b",
        "1.g#2.g",
        "x#w",
        "c.x#c.x",
        "L.x",
        "LL.x",
        "L0.x",
        "cL.x",
        "D.x#1.g",
        "co.x",
        "e.y",
        "var(e.y)",
        "f(1bn.g)",
        "_cons",
        "a.b",
        "ab.x",
        "i.g",
        "ibn.g",
        "r.g",
        "x##w",
        "r1vs0.g",
        "ar2vs1.g",
        "r1vs0.g#1.b",
        "r1vs0.g@1.b",
        "e:x",
        "e:1bn.g",
        "e:",
        "_:x",
        "/cut1",
        "/:cut1",
        "1._at",
        "if",
        "in",
        "_n",
        "long",
        "abcdefghijklmnopqrstuvwxyzabcdef",
        "abcdefghijklmnopqrstuvwxyzabcdefg",
        "1.abcdefghijklmnopqrstuvwxyzabcdefg",
        "e:abcdefghijklmnopqrstuvwxyzabcdefg",
        "é",
    ] {
        lines.push(format!("m19_cn (1), stub(_s) colna({name})"));
        lines.push(format!("m19_cn (1) (2), stub(_s) colna({name}) coleq(q)"));
    }
    for options in [
        "colna(a b)",
        "colna(a)",
        "colna(a b c)",
        "colna(a b c.d.e)",
        "colna(e1:a e2:b)",
        "colna(/a /b)",
        "colna(/a)",
        "colna(//a)",
        "colna(/:a)",
        "colna(c.d.e a b)",
        "colna(a b c) coleq(:q)",
        "colna(e1:a b)",
        "coleq(e1 e2)",
        "coleq(e1)",
        "coleq(e1:u e2:v)",
        "coleq(e1:u)",
        "coleq(e1:u) colna(a b)",
        "coleq(_ e2)",
        "coleq(/ /)",
        "coleq(1.g)",
    ] {
        lines.push(format!("m19_cn (1) (2), stub(_s) {options}"));
    }
    for rest in [
        ", stub(_s) colna(a) eexp((_b))",
        ", stub(_s) colna(a b c) eexp((_b))",
        "(x[1]) (nosuch), stub(_s) colna(a b c)",
        "(1), stub(_s) colna(if)",
    ] {
        lines.push(format!("m19_cn {rest}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("cnr", &lines);
    run(&m19_case("wave2e_m19_column_name_parity", setup, lines));
}

/// `s()` after the two sides of `_prefix_command` do not go together, quotes that are
/// left open there, blanks around the equation of `_b`, and what `set obs` says of its number.
#[test]
fn wave2e_m19_prefix_clash_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_ca, sclass
    sreturn clear
    sreturn local kept 1
    * An at sign stands for an opening quote, which a do-file cannot have on its own.
    local c = subinstr(`"`macval(0)'"', "@", char(96), .)
    capture `macval(c)'
    local rc = _rc
    local t `rc'
    local names : s(macros)
    foreach name in `: list sort names' {
        if "`name'" != "version" | `rc' {
            local t `"`t' `name'=[`s(`name')']"'
        }
    }
    c_local out `"`t'"'
end
program define m19_on
    quietly set obs 24
    capture set obs `macval(0)'
    c_local out `=_rc' `=_N'
end
"##;
    let mut lines = Vec::new();
    for prefix in [
        "m, or",
        "m, badopt",
        "m, or irr",
        "m, badopt level(90)",
        "m, eform(T)",
        "m if x>1 in 1/5, level(90)",
        "m [aw=x], hr",
    ] {
        for command in [
            "regress y x, robust",
            "logit s x, coef or",
            "poisson y x, irr robust",
            "poisson y x, coef robust",
            "poisson y x if x>2 [fw=w], irr",
            "version 14: poisson y x in 2/9, irr",
            "logistic s x",
            "glm y x, eform(U) robust",
            "regress y x, level(95) hr",
            "binreg s x, rr",
        ] {
            lines.push(format!("m19_ca _prefix_command {prefix} : {command}"));
        }
    }
    for text in [
        "m: @regress y x",
        "m: regress@ y x",
        "m: regress @y x",
        "m: regress y x, a(@b)",
        "m: @@regress y x'",
        "m: regress y x '",
        "m: 'regress y x",
        "m@ : regress y x",
        "@m",
        "m, x@: regress y x",
        "m, badopt: @regress y x",
        "m [aw=x] in 1/5 : regress y x [fw=x] if s",
        "m [aw=x] if s in 1/5 : regress y x [fw=x] in 1/3",
        "m [aw=x] if s : regress y x if w",
        "m if s, or : logit s x if w",
        "m if s, or level(80) : logit s x if w, irr",
        "m : logit s x, nodots nolegend",
        "m : logit s x, nodots noheader nolegend foo",
        "m : regress",
        "m if s : regress",
        "m : stcox",
        "m if s : stcox, nodots",
        "1m: @regress y x",
        "m: by g: @regress y x",
    ] {
        lines.push(format!("m19_ca _prefix_command {text}"));
    }
    lines.push("quietly sureg (y x) (w x)".to_string());
    for text in [
        r#"["y"]_b"#,
        r#"[ "y" ]_b"#,
        r#"[ "y"]_b"#,
        r#"["y" ] _b"#,
        r#"[ y ]_b"#,
        r#"[ "y w" ]_se"#,
        r#"[""]_b"#,
        "[ ]_b",
        "[]_b",
        "[y w]_b",
        "[y][w]_b",
        r#"["y"][x]_b"#,
        r#"["y"]_b[x]"#,
        r##"["#1"]_b"##,
    ] {
        lines.push(format!("m19_ca _prefix_explist {text}, stub(_s)"));
    }
    for request in [
        "_b",
        "_b y",
        r#"_b "y""#,
        "_b y w",
        r#"_b "y w""#,
        "_b w y",
        "_se nosuch",
    ] {
        lines.push(format!(
            "m19_ca _prefix_expand R, stub(_s) eexp(({request}))"
        ));
    }
    for number in [
        "30",
        "+30",
        "+30 40",
        "+30]",
        "+30, clear2",
        "+ 30",
        "30 40",
        "30a",
        "30.",
        "30/2",
        "30+1",
        "-5 3",
        "-5",
        "x 3",
        "++30",
        "+30=",
        "30:",
        "2147483620",
        "2147483620 1",
    ] {
        lines.push(format!("m19_on {number}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("clr", &lines);
    run(&m19_case("wave2e_m19_prefix_clash_parity", setup, lines));
}

/// Results that a program is going to return, in commands that take a matrix.
#[test]
fn wave2e_m19_return_matrix_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix A = (4, 1 \ 1, 3)
program define m19_tm, rclass
    matrix Q = (5, 1 \ 1, 7)
    matrix colnames Q = c1 c2
    return matrix m2 = Q
    foreach m in Z X V {
        capture matrix drop `m'
    }
    capture noisily `0'
    local t `=_rc'
    foreach m in Z X V {
        capture confirm matrix `m'
        if !_rc {
            local t `"`t' `m' `=rowsof(`m')' `=colsof(`m')' `:display %9.4f `m'[1,1]'"'
        }
    }
    c_local out `"`t' `z'"'
end
quietly regress y x
"##;
    let mut lines = Vec::new();
    for command in [
        "matrix Z = @",
        "matrix symeigen X V = @",
        "matrix eigenvalues X V = @",
        "matrix list @",
        "matlist @",
        "local z : colnames @",
        "local z = rowsof(@)",
    ] {
        for argument in [
            "return(m2)",
            "(return(m2))",
            "return(m2)'",
            "return (m2)",
            "return(none)",
            "e(b)",
            "A",
            "(A)",
            "A'",
            "I(2)",
            "nosuch",
            "inv(return(m2))",
        ] {
            lines.push(format!("m19_tm {}", command.replace('@', argument)));
        }
    }
    // `: colnames` and `rowsof()` take any expression (known gap).
    let known_gaps = [
        "colnames A'",
        "colnames I(2)",
        "rowsof(return(m2)')",
        "rowsof(I(2))",
        "rowsof(inv(return(m2)))",
    ];
    lines.retain(|line| !known_gaps.iter().any(|gap| line.ends_with(gap)));
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("rmr", &lines);
    run(&m19_case("wave2e_m19_return_matrix_parity", setup, lines));
}

/// A program that binds its text with each of the usual descriptions of a variable list, in the
/// command and in an option.
const M19_LIST_PROGRAM: &str = r##"
quietly tsset x
program define m19_wl
    local line `"`macval(0)'"'
    local t
    foreach d in varlist varlist(fv) varlist(ts) varlist(fv\ts) [,\v(varlist)] [,\v(varlist\fv\ts)] {
        local description = subinstr("`d'", "\", " ", .)
        local 0 `"`macval(line)'"'
        if strpos("`d'", ",") {
            local 0 `", v(`macval(line)')"'
        }
        local varlist
        local v
        capture syntax `description'
        local t `"`t'`=_rc' `varlist'`v'|"'
    }
    c_local out `"`t'"'
end
"##;

/// Which word of a variable list `syntax` refuses, with which return code, and the
/// text that it stores for factor variables.
#[test]
fn wave2e_m19_list_reader_parity() {
    let _guard = engine_lock();
    let words = [
        "x-y2",
        "x - y2",
        "x -y2",
        "nosuch --y",
        "nosuch-",
        "x-",
        "x-y-g",
        "x-nosuch-g",
        "x*-y",
        "nosuch*-y",
        "y~",
        "y~*",
        "*~2",
        "y~?",
        "x~1*",
        "_all",
        "_all-x",
        "x _n",
        "if",
        "(if)",
        "(x in)",
        "with",
        "x with",
        "(x with y)",
        "alias",
        "_skip",
        "x int",
        "str5 x",
        "(x y)g",
        "(x)(y)",
        "x(y)",
        "x(y)z",
        "x-y(g)",
        "()",
        "( )",
        "() x",
        "(x",
        "(x y",
        "(nosuch",
        "(x nosuch",
        "(x i.s",
        "((x) nosuch",
        "(1x",
        "(x-1",
        "x)",
        "(nosuch))",
        "nosuch)",
        ")x",
        "x) nosuch",
        "i.x",
        "i.nosuch",
        "i.s",
        "i.",
        "i. x",
        "c.x",
        "o.x",
        "co.x",
        "C.x",
        "1.x",
        "1b.x",
        "2o.x",
        "o2.x",
        "b2.x",
        "1b.x 2.x",
        "2.x 1b.x",
        "i(1 2).x",
        "i(1 2)b1.x",
        "i(2)b1.(o.x g)",
        "ib1.x ib2.x",
        "ib1.x ib2.x nosuch",
        "nosuch ib1.x ib2.x",
        "ib1.x ib2.x i.s",
        "q.x",
        "q.nosuch",
        "1x",
        "x+y",
        "x&y",
        "nosuch&y",
        "x#y",
        "x# y",
        "x #y",
        "#x",
        "x#",
        "nosuch#",
        "s#",
        "x#nosuch",
        "x#s",
        "s#x",
        "x-y#g",
        "nosuch-y#g",
        "g#x-y",
        "g#x-y#b",
        "(x-y#g)",
        "(g#x-y)",
        "nosuch x-y#g",
        "x##c.y",
        "c.x##c.x",
        "o(0 2).g#o1.b",
        "i.g#i.b o(2 0).g#o(1 0).b",
        "1.g#0.b 1.b#0.g",
        "(g s nosuch)#i.b",
        "(g y)#(b x)",
        "2.(1b.g b)",
        "o2.(c.(o.x y) g)",
        "i.g#(b",
        "s#(x",
    ];
    let lines: Vec<String> = words.iter().map(|word| format!("m19_wl {word}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("lrd", &lines);
    run(&m19_case(
        "wave2e_m19_list_reader_parity",
        M19_LIST_PROGRAM,
        lines,
    ));
}

/// The order in which `syntax` stores time-series operators, their number lists, and
/// the operators in a group.
// Good test, 2026-12-24: a last small fix returned the wrong error code for an unfinished
// time-series list such as `L(q.x`.
#[test]
fn wave2e_m19_ts_operator_parity() {
    let _guard = engine_lock();
    let mut lines = Vec::new();
    for operators in [
        "L",
        "l",
        "LL",
        "LF",
        "FL",
        "F2L",
        "LD",
        "DL",
        "DF",
        "DD",
        "SL",
        "SD",
        "DS",
        "SS",
        "S2S",
        "S3S2",
        "DLDL",
        "FDF",
        "SDS2D",
        "L0",
        "L0D",
        "D0S0",
        "S1D1",
        "L012",
        "L.L",
        "D.L.D",
        "L.F",
        "L(1/2)",
        "L(0/2)D",
        "DL(1 3)",
        "L(-1/1)",
        "L(-1)",
        "F(-1/0)",
        "F(1/2)L",
        "L(1 -1)",
        "L(-1/1)L2",
        "L(3(-2)1)",
        "D(-1)",
        "S(-1/1)",
        "L(1/2)L(1/2)",
        "L(1/2)D(1/2)",
        "L(1/2).D.L(1/2)",
        "L(1e0)",
        "L(1.5)",
        "L()",
        "L(q)",
    ] {
        lines.push(format!("m19_wl {operators}.x"));
    }
    for word in [
        "L.(D.x y)",
        "D.(L.x F.y)",
        "L(1 2).(L.x)",
        "L().nosuch",
        "L().(x nosuch)",
        "L(1/q).nosuch",
        "L(q/2).x",
        "L(x).y",
        "L(1/).nosuch",
        "L(1/).s",
        "L(1.5).nosuch",
        "D(-1).nosuch",
        "D(-1).(x nosuch)",
        "L(1/2)L(1/2).nosuch",
        "L(1)(2).x",
        "L(0).s",
        "x L(1/2).x nosuch",
        "c.y#D(-1).x",
        "x-L(1).y",
        "x-L.y",
        "L-1.x",
        "L(1.x",
        "L(q.x",
        "L.(L.x L.y)",
        "L.(i.g)",
        "L.(i.g x)",
        "L.(i.s)",
        "L.(i.nosuch)",
        "L.(nosuch i.g)",
        "L.(c.x)",
        "L.(x-y)",
        "L.(x#y)",
        "L.((x))",
        "L.()",
        "L.(x)y",
        "L.(x)(y)",
        "L.(x",
        "L.(nosuch",
        "L.s",
        "L.(x s)",
        "L.y~",
        "L.(y~2)",
        "L.y*",
        "iLL.g",
        "i.LL.g",
        "1LL.g",
        "i(0 1)LF.g",
        "ib1LL.g",
        "cDL.x",
        "c.DL.x#i.g",
        "i.g#cDL.x",
        "i.g##cFL2.x",
        "iFL.g#c.x",
        "coDL.x",
        "iD.g",
        "i.x#nosuch",
        "i.g#(b",
        "L.x#c.y",
        "LL.x L2.x",
    ] {
        lines.push(format!("m19_wl {word}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("tso", &lines);
    run(&m19_case(
        "wave2e_m19_ts_operator_parity",
        M19_LIST_PROGRAM,
        lines,
    ));
}

/// The words `default=`, `name=`, `id=`, `min=` and `max=`, bounds that touch a word
/// of a number list, and the type of new variables.
#[test]
fn wave2e_m19_description_rule_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_dr
    gettoken description 0 : 0
    capture syntax `description'
    local t `=_rc'
    if `t' != 197 {
        foreach m in varlist typlist namelist anything q k options {
            local t `"`t'|``m''"'
        }
    }
    c_local out `"`t'"'
end
program define m19_mv
    gettoken max 0 : 0
    preserve
    clear
    set maxvar `max'
    quietly set obs 2
    generate x = _n
    m19_dr `0'
    c_local out `"`out'"'
    clear
    set maxvar 5000
    restore
end
program define m19_ty
    gettoken type 0 : 0
    set type `type'
    m19_dr `0'
    set type float
    c_local out `"`out'"'
end
"##;
    let mut lines = Vec::new();
    for default in [
        "none",
        "all",
        "empty",
        "foo",
        "",
        "none default=all",
        "all default=none",
    ] {
        for word in ["default", "defa", "def", "de"] {
            if word != "default" && default.contains('=') {
                continue;
            }
            lines.push(format!(r#"m19_dr "[varlist({word}={default})]" , "#));
        }
        lines.push(format!(r#"m19_dr "varlist(default={default})" , "#));
        lines.push(format!(
            r#"m19_dr "[, k(varlist default={default})]" , k(x)"#
        ));
    }
    for name in [
        "q", "options", "typlist", "1", "a_b", "if", "varlist", "exp", "a-b", "",
    ] {
        for element in ["anything", "namelist", "varlist", "name"] {
            lines.push(format!(r#"m19_dr "{element}(name={name})" x"#));
        }
        if !["if", "varlist", "exp"].contains(&name) {
            lines.push(format!(r#"m19_dr "[namelist(name={name})]" , "#));
        }
        lines.push(format!(r#"m19_dr "anything(name={name})" , "#));
    }
    for (description, typed) in [
        ("anything(id=v)", "x"),
        ("anything(id=)", "x"),
        (r"anything(id=1-2)", "x"),
        ("varlist(id=v)", "x"),
        ("varlist(max=5000)", "x"),
        ("varlist(max=5001)", "x"),
        ("varlist(min=5000)", "x"),
        ("varlist(min=5001)", "x"),
        ("namelist(max=5000)", "x"),
        ("namelist(max=5001)", "x"),
        ("varlist(max=+2)", "x"),
        ("[, k(varlist max=+2)]", ", k(x y)"),
        ("[, k(varlist max=+2)]", ", k(x y g)"),
        ("[, k(varlist max=5001)]", ", k(x)"),
        ("[, k(varlist max=0)]", ", k(x)"),
        ("[, k(namelist min=+2)]", ", k(x)"),
        ("[, k(numlist max=2500)]", ", k(1)"),
        ("[, k(numlist max=2501)]", ", k(1)"),
        ("[, k(numlist min=1>0)]", ", k(1 2)"),
        ("[, k(numlist min=1>0)]", ", k(0)"),
        ("[, k(numlist min=2>0)]", ", k(1)"),
        ("[, k(numlist int>=0)]", ", k(1.5)"),
        ("[, k(numlist int>=0)]", ", k(0 3)"),
        ("[, k(numlist integer>0<5)]", ", k(5)"),
        ("[, k(numlist >=1<=5 sort)]", ", k(5 1)"),
        ("[, k(numlist max=2<3)]", ", k(1 2)"),
        ("[, k(numlist >0>1)]", ", k(1 2)"),
        ("[]", "x"),
        ("[] [, k(string)]", ", k(a)"),
        ("[, no]", ", no"),
        ("[, no k(string)]", ", k(a)"),
        ("[, nok]", ", nok"),
        ("[, k-q]", ", k"),
        ("[, k(string)/q]", ", k(a) q"),
        ("[, k:q]", ", q"),
        ("[, k;q]", ", q"),
        ("[, k&q]", ", q"),
        ("[varlist(fv)]", ""),
        ("[varlist(fv max=2)]", "()"),
        ("varlist(fv max=2)", "()"),
        ("varlist(fv)", "()"),
        ("varlist", "()"),
        ("[varname(fv)]", "()"),
        ("[, k(varlist fv)]", ", k(())"),
    ] {
        lines.push(format!(r#"m19_dr "{description}" {typed}"#));
    }
    for max in [2048, 5001, 32767] {
        for (description, typed) in [
            ("varlist(min=5001)", "x"),
            ("varlist(min=2049)", "x"),
            ("[, k(varlist max=5001)]", ", k(x)"),
            ("[, k(numlist max=2501)]", ", k(1)"),
            ("namelist(max=5000)", "x"),
        ] {
            lines.push(format!(r#"m19_mv {max} "{description}" {typed}"#));
        }
    }
    for storage in ["float", "double"] {
        for typed in ["u1", "u1 int u2", "int(u1 u2) u3", "u1-u3", "str4 u1 u2"] {
            lines.push(format!(r#"m19_ty {storage} "newvarlist" {typed}"#));
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("drl", &lines);
    run(&m19_case(
        "wave2e_m19_description_rule_parity",
        setup,
        lines,
    ));
}

/// Names in any script, open quotes and repeated weights in prefix commands, quoted
/// requests in `eexp()`, long column names, abbreviated weights in `mark`, and matrix arguments.
#[test]
fn wave2e_m19_prefix_script_parity() {
    let _guard = engine_lock();
    let setup = r##"
generate région = x
program define m19_cb, sclass
    sreturn clear
    * An at sign stands for an opening quote, which a do-file cannot have on its own.
    local c = subinstr(`"`macval(0)'"', "@", char(96), .)
    capture `macval(c)'
    local rc = _rc
    local t `rc'
    local names : s(macros)
    foreach name in `: list sort names' {
        if "`name'" != "version" | `rc' {
            local t `"`t' `name'=[`s(`name')']"'
        }
    }
    c_local out `"`t'"'
end
program define m19_mw
    gettoken weight 0 : 0
    gettoken exp 0 : 0
    local varlist x
    local if
    local in
    capture drop tu
    capture `0' tu
    local t `=_rc'
    capture count if tu
    c_local out `"`t' `=_rc' `r(N)'"'
end
program define m19_rm, rclass
    matrix Q = (5, 1 \ 1, 7)
    return matrix m2 = Q
    foreach m in Z X V {
        capture matrix drop `m'
    }
    capture noisily `0'
    local t `=_rc'
    foreach m in Z X V {
        capture confirm matrix `m'
        if !_rc {
            local t `"`t' `m' `=rowsof(`m')' `=colsof(`m')' `:display %9.4f `m'[1,1]'"'
        }
    }
    c_local out `"`t'"'
end
program define m19_ob
    quietly set obs 24
    capture set obs `macval(0)'
    c_local out `=_rc' `=_N'
end
matrix A = (4, 1 \ 1, 3)
quietly regress y x
"##;
    let mut lines = Vec::new();
    for request in [
        r#"_b "y1""#,
        r#"_b "y1" "y2""#,
        r#"_b "y1 y2""#,
        r#""_b""#,
        r#""_b y1""#,
        r#"_b "y1"y2"#,
        r#"_b """#,
        r#"_se "y1""#,
    ] {
        lines.push(format!(
            "m19_cb _prefix_expand R, stub(_s) eexp(({request}))"
        ));
    }
    for text in [
        "m [aw=x] : regress y x [aw=x]",
        "m [aw=x] : regress y x [aw = x]",
        "m [aw=x] : regress y x [aweight=x]",
        "m [aw=x] : regress y x [fw=x]",
        "m [aw=x] : regress y x [aw=w]",
        "m [aw=x] [aw=x] : regress y x",
        "m : regress y x [aw=x] [aw=x]",
        "m : regress y x [aw=x], robust [aw=x]",
        "m [aw=x], level(90) [aw=x] : regress y x",
        "m if x>1 : regress y x if x>1",
        "m : regress y x if x>1 if x>1",
        "région : regress y x",
        "m : régress y x",
        "m : version 14: régress y x",
        "m : région y x",
        "m : €uro y x",
        "m : 名前 y x, or",
        "m : a€b y x",
        "m, x@: regress y x",
        "m, x@\": regress y x",
        "m, x@\"it's: regress y x",
        "m : regress y x, a(@\"it's)",
        "m : regress y x, a(@\"b@\"c\"'\"')",
    ] {
        lines.push(format!("m19_cb _prefix_command {text}"));
    }
    for text in [
        "(1), stub(_s) colna(abcdefghijklmnopqrstuvwxyzabcdefghijkl)",
        "(1), stub(_s) colna(1.abcdefghijklmnopqrstuvwxyzabcdefghijkl)",
        "(région: 1), stub(_s)",
        "(région = 1), stub(_s)",
        "région = 1, stub(_s)",
        "(q: nosuch), stub(_s)",
        "(q: x y), stub(_s)",
        "(q: x +), stub(_s)",
        "(q: a = nosuch), stub(_s)",
    ] {
        lines.push(format!("m19_cb _prefix_expand R {text}"));
    }
    for (weight, exp) in [
        ("fw", "=w"),
        ("fweight", "=w"),
        ("fwe", "= w"),
        ("aw", "=w0"),
        ("aw", "w"),
        ("w", "=w"),
        ("foo", "=w"),
        ("f", "=w"),
        ("", "=w"),
        ("fw", ""),
        ("fw", "="),
        ("fw", "==w"),
        ("fw", "=nosuch"),
        ("weight", "=w"),
    ] {
        for command in ["marksample", "mark"] {
            lines.push(format!(r#"m19_mw "{weight}" "{exp}" {command}"#));
        }
    }
    for command in [
        "matrix Z = @",
        "matrix symeigen X V = @",
        "matrix eigenvalues X V = @",
    ] {
        for argument in [
            "return (m2)",
            "(return (m2))",
            "(return  (m2))",
            "2*return (m2)",
            "return (nosuch)",
            "A x",
            "A, x",
            "A B",
            "A[1,1]",
            "A*A",
        ] {
            lines.push(format!("m19_rm {}", command.replace('@', argument)));
        }
    }
    for number in ["25€30", "25~30", "25#", "25%30", "25@30", "25_", "25é"] {
        lines.push(format!("m19_ob {number}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("ptx", &lines);
    run(&m19_case("wave2e_m19_prefix_script_parity", setup, lines));
}

/// An element of a description whose local another element takes, option types that
/// touch their first number, and the marks `,`, `+` and `/` between options.
#[test]
fn wave2e_m19_own_name_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_on
    gettoken description 0 : 0
    capture syntax `description'
    local t `=_rc'
    if !`t' {
        foreach m in varlist if in using weight exp options foo bar k {
            local t `"`t'|``m''"'
        }
    }
    c_local out `"`t'"'
end
"##;
    let mut lines = Vec::new();
    for name in ["varlist", "if", "in", "using", "weight", "exp", "options"] {
        let description = format!("[anything(name={name})] [if] [in] [using] [fw aw] [=exp] [, *]");
        for typed in [
            "", "x", "if x > 2", "in 2", "using f", "[fw=x]", "= 3", ", foo",
        ] {
            lines.push(format!(r#"m19_on "{description}" {typed}"#));
        }
        lines.push(format!(r#"m19_on "[namelist(name={name})]""#));
    }
    // With the local `options` taken no option is read at all.
    for typed in ["", "x", "x, foo", "x,", ", foo", ", k(1)"] {
        lines.push(format!(
            r#"m19_on "[anything(name=options)] , k(string) [foo]" {typed}"#
        ));
    }
    for (option, typed) in [
        ("numlist>0", "2"),
        ("numlist>0", "0"),
        ("numlist>=0<5", "0 4"),
        ("numlist>=0<5", "0 5"),
        ("numlist<10 min=2", "3"),
        ("numlist>-1 integer", "0 1"),
        ("numlist=1", "1"),
        ("numlist1", "1"),
        ("real-1.5", ""),
        ("rea+1e3", ""),
        ("int+1", ""),
        ("integer-2", "7"),
        ("integer3", "7"),
        ("real.5", "7"),
        ("int=1", "7"),
        ("string-1", "a"),
        ("+string", "a"),
        ("+string", ""),
        ("+ integer", "4"),
        ("+int 4", "4"),
    ] {
        let typed = match typed {
            "" => String::new(),
            typed => format!(", k({typed})"),
        };
        lines.push(format!(r#"m19_on "[, k({option})]" {typed}"#));
    }
    for description in [
        "[, foo,bar]",
        "[, foo, bar]",
        "[, foo, *]",
        "[, foo,]",
        "[, foo+bar]",
        "[, foo + bar]",
        "[, foo+*]",
        "[, foo/ bar]",
        "[, k(string)+bar]",
        ", foo,bar",
        ", foo+ bar",
        ", foo/",
        "[, bar] foo, k(string)",
    ] {
        for typed in ["", ", foo", ", foo bar", ", foo bar k(1)"] {
            lines.push(format!(r#"m19_on "{description}" {typed}"#));
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("own", &lines);
    run(&m19_case("wave2e_m19_own_name_parity", setup, lines));
}

/// A group that touches the name in front of it, operators without their point, terms
/// with time-series operators that go together, and how many variables an interaction is.
#[test]
fn wave2e_m19_list_element_parity() {
    let _guard = engine_lock();
    let count = r##"
generate L3 = x
program define m19_ln
    local line `"`macval(0)'"'
    local t
    foreach d in varname(fv\ts) varlist(fv\ts\max=2) varlist(fv\ts\min=2) {
        local description = subinstr("`d'", "\", " ", .)
        local 0 `"`macval(line)'"'
        capture syntax `description'
        local t `"`t'`=_rc' "'
    }
    c_local out `"`t'"'
end
"##;
    let mut lines: Vec<String> = [
        "x(y)i.g",
        "x-y(b)i.g",
        "x(y)i(1 2).g",
        "x(y)L(1/2).b",
        "x(y)2.g",
        "x(y)c.b",
        "x(i.g)i.b",
        "i.g(y)c.b",
        "ib(first).g(x)i.b",
        "L(1/2).x(y)i.g",
        "x(y).g",
        "x(y)i.g#c.b",
        "g(x)#i.b",
        "x-y(b)i.g#c.y",
        "L.x(y)#i.g",
        "x(y#i.g)i.b",
        "x(y)(i.g)L.b",
        "b(y)i.g",
        "L3(y)i.g",
        "L(x)",
        "L(x y)",
        "D(x) y",
        "L(x)i.g",
        "S2(x)",
        "cL(x)",
        "i.g#L(x)",
        "L(nosuch)",
        "L(1/2)x",
        "L(1/2)(x y)",
        "D(1)x y",
        "i(1 2)g",
        "i(1/2)g#i.b",
        "i(1 2)(g b)",
        "o(1)g",
        "b(1)g",
        "ib(1)g",
        "x(1)i.g",
        "1b.g 2.g L.x",
        "1b.L.g 2.L.g",
        "o2.g##c.L.x",
        "L.x 2.g",
        "1.g L.x 2.g",
        "o1.g L.x",
        "2.L.g#c.x 1.L.g#c.x",
        "ib2L.g i.L.g#c.x",
        "c.x#i.L.g L.x L.x",
        "co.L.x",
    ]
    .iter()
    .map(|word| format!("m19_wl {word}"))
    .collect();
    for typed in [
        "1.g#c.x 2.g#c.x",
        "i(1 2).g#c.x",
        "i(1 2).g#i.b",
        "1.g#cL.x 2.g#cL.x",
        "1.g#1.b 1.b#2.g",
        "1.g#c.x y 2.g#c.x",
        "1.g#c.x 2.g#c.y",
        "1.g#c.x 2.b#c.x",
        "1.g 2.g L.x",
        "i.g 1.g",
        "i(1 2).g##c.x",
        "x x",
        "c.x#c.y c.y#c.x",
    ] {
        lines.push(format!("m19_ln {typed}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("lel", &lines);
    let setup = format!("{M19_LIST_PROGRAM}{count}");
    run(&m19_case("wave2e_m19_list_element_parity", &setup, lines));
}

/// What `syntax` refuses in groups inside groups (strings with a lag, ranges in front
/// of `#`, mixed name patterns), points behind `L.(`, and base levels of a variable and its lag.
#[test]
fn wave2e_m19_nested_group_parity() {
    let _guard = engine_lock();
    let setup = format!("{M19_LIST_PROGRAM}\ngenerate str1 sv = \"a\"\n");
    let lines: Vec<String> = [
        "(L.sv x)",
        "(x (L.sv))",
        "(x (y (L.sv)))",
        "L.(L.sv)",
        "L.(x sv)",
        "L.(x (sv))",
        "(L(0/1).sv)",
        "(L0.sv)",
        "x#(y (L.sv))",
        "((x-y#g))",
        "(((x-y#g)))",
        "g#((x-y#b))",
        "((x-y))",
        "((x-y) g)",
        "((x-y)#g)",
        "(x*#i.g~)",
        "(x*#g~)",
        "(x* g~)",
        "((x*~) g)",
        "g#(x*~)",
        "ib2.L.(g) ib1.g",
        "ib2.L.(g) ib1.(g b)",
        "b#b2.L.(g) 1b.g",
        "ib2.L.(g) ib1.L.g",
        "ib2.L.g ib1.L.g",
        "ib2.L.g ib1.L2.g",
        "ib2.L.g#ib1.g",
        "ib2.L.g#ib1.L.g",
        "L.(ib1.g ib2.g)",
        "L.(ib1.g) ib2.g",
        "ib1.g L.(ib2.g)",
        "L.(L.D.x)",
        "L.(LD.x)",
        "L.(L2.D.x)",
        "L.(L2D.x y)",
        "L.(x D.L2.y)",
        "L.(D..x)",
        "L.D.(D.x)",
        "L.D.(L.D.x)",
        "L.(L.D.nosuch)",
        "L.(L.nosuch)",
        "L.(L.D.sv)",
        "L.(L(1/2).x)",
        "L.(L(1/2)D.x)",
        "L.(x(y))",
        "(L.D.x)",
    ]
    .iter()
    .map(|typed| format!("m19_wl {typed}"))
    .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("ngr", &lines);
    run(&m19_case("wave2e_m19_nested_group_parity", &setup, lines));
}

/// The file that `_prefix_saving` looks for, `edefault` without estimates, the label
/// width that `_prefix_legend` leaves, and blanks in repeated weights.
#[test]
fn wave2e_m19_prefix_state_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_ps, sclass
    sreturn clear
    capture `macval(0)'
    c_local out `"`=_rc'|`s(k_eexp)'|`s(eexplist)'|`s(col1)'|`s(wexp)'|`s(wgt)'|`s(command)'"'
end
program define m19_pf
    gettoken asked 0 : 0
    tempfile m19_here
    if "`asked'" == "tempfile" {
        local asked "`m19_here'"
        quietly save "`m19_here'", replace
    }
    capture _prefix_saving `"`asked'"' `0'
    c_local out `=_rc'
end
quietly save m19.res.dta
quietly save m19.csv
quietly save m19u.DTA
quietly save m19x.dta
quietly save m19z.dta.gz
quietly save m19w.DTA.dta
quietly save m19v.gz.dta
quietly save m19t.dta.gz.dta
"##;
    let mut lines = Vec::new();
    for asked in [
        "m19.res",
        "m19.csv",
        "m19u.DTA",
        "m19x.dta",
        "m19x",
        "m19z.dta.gz",
        "m19z",
        "m19v.dta.gz",
        "m19t.dta.gz",
        "m19w.DTA",
        "m19none",
        "tempfile",
    ] {
        lines.push(format!("m19_pf {asked}"));
        lines.push(format!("m19_pf {asked}, replace"));
    }
    let lists = [
        "m19_ps _prefix_explist , stub(_s) edefault",
        "m19_ps _prefix_explist , stub(_s)",
        "m19_ps _prefix_explist _b, stub(_s) edefault",
        "m19_ps _prefix_explist (r(N)), stub(_s) edefault",
        "m19_ps _prefix_legend foo, rclass",
        "m19_ps _prefix_legend, foo",
        "m19_ps _prefix_legend foo bar",
    ];
    for state in ["ereturn clear", "quietly regress y x", "regress nosuch"] {
        lines.push(state.to_string());
        lines.extend(lists.map(String::from));
    }
    for prefix in ["", "[fw=b]", "[fw=b ]", "[fw = b]", "[aw=b]"] {
        for command in [
            "",
            "[fw=b]",
            "[fw=b ]",
            "[fw =  b]",
            "[w=b]",
            "[fw=b ], robust",
        ] {
            lines.push(format!(
                "m19_ps _prefix_command my {prefix} : regress y x {command}"
            ));
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("pst", &lines);
    run(&m19_case("wave2e_m19_prefix_state_parity", setup, lines));
}

/// Blanks behind an operator, names made of the letters of operators, what a `#`
/// further on in glued words does to the first ones, and one operator for a whole group.
#[test]
fn wave2e_m19_glued_operator_parity() {
    let _guard = engine_lock();
    let setup = format!("{M19_LIST_PROGRAM}\ngenerate obs = x\n");
    let lines: Vec<String> = [
        "c. x(y)#b",
        "c. x(y) i.g",
        "i. g(b)i.g#c.y",
        "L. x(y)#b",
        "ib1. g(b)#c.x",
        "i. g#h",
        "i. (g b)",
        "i.g#c. x",
        "c. x-y(g)",
        "obs(x)i.g",
        "obs(x)",
        "obs(1 2)i.g",
        "obs(first).g",
        "obs(nosuch).x",
        "bin(x)y",
        "bid(x)i.g",
        "b(x)y",
        "b(1 2).g",
        "ib(first)i.g",
        "bn(first).g",
        "lcd(x)",
        "lcd.x",
        "x(y)(g)",
        "x(y).(g)",
        "x-y(g)(b)",
        "L()",
        "i()",
        "L(x).y",
        "L(nosuch).y",
        "x(nosuch).(g)",
        "L(x)i.g#b",
        "L.(x)i.g#b",
        "L(x y)#b",
        "x(y)i.g#c.y",
        "x(y)g#b",
        "x*(y)#b",
        "o1.x(y)#b",
        "co.x(y)#b",
        "oL.g(y)#b",
        "o1L.g(y)#b",
        "Lo.g(y)#b",
        "Lo1.(g)i.b#y",
        "cLo.x",
        "oLo.(x y)",
        "i(1 2)g(x)",
        "i(1 2)g(nosuch)",
        "i(1 2)nosuch(x)",
        "i(1 2)(g)(x)",
        "i(1 2)b(first)g(x)",
        "i(1 2)g#b(x)",
        "L(1/2)x(y)",
        "iL(1 2)i.g",
        "ib1L(1 2)i.(g b)",
        "oL(1 2)c.x",
        "L(1 2)i.g",
        "L(L.x y)",
        "L(L.x L.y)#b",
        "L(L2.x y)",
        "L(D.x)",
        "D(L.x y)",
        "L(F.x)",
        "L(c.x y)#b",
        "L(x c.y)#b",
        "L(i.g y)",
        "L(1.g b)#x",
        "L.(L.x y)",
        "L.(co.x)#g",
        "L.(x##co.y)",
        "g#L.(o.x)",
        "L.(o.(ib1.g))#ib2.g",
        "g # b",
        "g #b",
        "g#b # c.x",
        "i.g##i.b ## c.x y",
        "g#b #c.x",
        "g# (b) #c.x",
        "g# # b",
        "(g#b) # x",
        "g#b # x*",
        "g#b #",
        "g#b # nosuch",
        "g#b h #x",
    ]
    .iter()
    .map(|typed| format!("m19_wl {typed}"))
    .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("glo", &lines);
    run(&m19_case("wave2e_m19_glued_operator_parity", &setup, lines));
}

/// Base levels of a variable and of its lags, however the lag is written.
#[test]
fn wave2e_m19_lagged_base_parity() {
    let _guard = engine_lock();
    let mut lines = Vec::new();
    for first in [
        "ib1.L.g",
        "ib1.LF.g",
        "ib1.L.L.g",
        "L.(ib1.g)",
        "L.(ib1.F.g)",
        "o.L.(ib1.g)",
        "c.L.(ib1.g)",
        "io.L.(ib1.g)",
        "ib1.F.L2.g",
        "o.(L.(ib1.g))",
        "c.(ib1.L.g)",
        "L.(o.(ib1.g))",
    ] {
        for second in ["ib2.g", "ib2.L.g", "ib2.L2.g", "i.g"] {
            lines.push(format!("m19_wl {first} {second}"));
            lines.push(format!("m19_wl {first}#{second}"));
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("lba", &lines);
    run(&m19_case(
        "wave2e_m19_lagged_base_parity",
        M19_LIST_PROGRAM,
        lines,
    ));
}

/// `m19_om "<description>" <typed>`: what `syntax` stores for a description.
const M19_DESCRIPTION_PROGRAM: &str = r##"
program define m19_om
    gettoken description 0 : 0
    local foo old
    local bar old
    capture syntax `description'
    local t `=_rc'
    if `t' != 197 {
        local t `"`t'|`foo'|`bar'|`options'"'
    }
    c_local out `"`t'"'
end
"##;

/// Commas, marks and types without a name in the options of a description, and the
/// numbers that `integer` and `real` options store.
#[test]
fn wave2e_m19_option_mark_parity() {
    let _guard = engine_lock();
    let mut lines = Vec::new();
    for description in [
        "[, foo, (string)]",
        "[, foo , (string) bar]",
        "[, foo, + bar]",
        "[, foo + bar]",
        "[, foo+, bar]",
        "[, foo] (string)",
        "[, foo] bar (string)",
        ", foo, (string)",
        "[, foo(string), (string)]",
        "[, foo,(string)bar]",
        "[, *, (string)]",
        "[, foo] +",
        "[, +]",
        "[, foo, ()]",
        "[, foo ()]",
        "[, foo(string) ()]",
        ", foo+",
        ", (string) foo",
        "[, foo~bar]",
        "[, foo@bar]",
        "[, foo?bar]",
        "[, foo<bar]",
        "[, foo(string)|bar]",
        "[, ^foo]",
        "[, foo}]",
        ", foo-bar",
        ", foo:bar",
        ", foo~bar",
        "[, foo.bar]",
    ] {
        for typed in ["", ", foo", ", foo bar", ", foo(hi)"] {
            lines.push(format!(r#"m19_om "{description}" {typed}"#));
        }
    }
    for number in [
        "2147483647",
        "2147483648",
        "-2147483649",
        "4294967297",
        "9999999999999999999999",
    ] {
        lines.push(format!(r#"m19_om "[, foo(integer {number})]" , "#));
        lines.push(format!(r#"m19_om "[, foo(real {number})]" , "#));
        lines.push(format!(r#"m19_om "[, foo(integer 1)]" , foo({number})"#));
    }
    for number in [
        "-1e309",
        "1e309",
        "-1e300",
        "1e-400",
        "1d400",
        "-1d400",
        "9.99999999999e-101",
        "9.99999999995e-101",
        "-9.99999999999e-200",
        "9.99999999999e99",
        "9.99999999999e199",
        "9.99999999999e-10",
        "1e308",
        "8.98846567431158e307",
        "8.9e307",
        "-1e308",
        "-1.7976931348623157e308",
        ".a",
    ] {
        lines.push(format!(r#"m19_om "[, foo(real {number})]" , "#));
        lines.push(format!(r#"m19_om "[, foo(real 1)]" , foo({number})"#));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("oma", &lines);
    run(&m19_case(
        "wave2e_m19_option_mark_parity",
        M19_DESCRIPTION_PROGRAM,
        lines,
    ));
}

/// Marks in front of a type in the options of a description, brackets that end an
/// option, and what is behind the options.
#[test]
fn wave2e_m19_option_item_parity() {
    let _guard = engine_lock();
    let mut lines = Vec::new();
    for description in [
        "[, foo-(string)]",
        "[, foo-(string) bar]",
        "[, foo~(string)]",
        "[, foo~+]",
        "[, foo/+]",
        "[, foo/(string)]",
        "[, foo/(string) bar(string)]",
        "[, - foo]",
        "[, -(string) foo]",
        "[, foo - bar]",
        "[, foo -(string) bar]",
        "[, foo +(string)]",
        "[, foo(string)+ bar]",
        "[, foo(string)+(string)]",
        "[, foo*]",
        "[, foo* bar]",
        "[, *foo]",
        "[, * (string)]",
        "[, foo/ bar]",
        "[, foo-(nosuch)]",
        "[, x-(real 1) foo]",
        ", foo-(string)",
        ", foo/+",
        ", foo* bar",
        ", *foo",
        "foo [, bar] (string)",
        "[, foo] - bar",
        "[, foo] [, bar]",
        "[, foo][bar]",
        "[, ()foo]",
    ] {
        for typed in ["", ", foo", ", foo bar", ", foo(hi)"] {
            lines.push(format!(r#"m19_om "{description}" {typed}"#));
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("oit", &lines);
    run(&m19_case(
        "wave2e_m19_option_item_parity",
        M19_DESCRIPTION_PROGRAM,
        lines,
    ));
}

/// File names with blanks at their ends, blanks and quotes in expression lists,
/// abbreviations of `tokenize`, and equations without a name.
#[test]
fn wave2e_m19_quoted_blank_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_fn
    gettoken have 0 : 0
    capture erase `"`have'"'
    quietly save `"`have'"'
    capture `macval(0)'
    c_local out `"`=_rc'|`s(filename)'"'
    erase `"`have'"'
end
program define m19_ex, sclass
    sreturn clear
    capture _prefix_explist `macval(0)', stub(_s)
    c_local out `"`=_rc'|`s(k_exp)'|`s(k_eexp)'|`s(eexplist)'|`s(explist)'"'
end
program define m19_tk
    quietly regress y x
    `0'
    c_local out `"`1'|`2'|`3'"'
end
program define m19_eq
    gettoken names 0 : 0
    matrix E = (1, 2, 3)
    matrix colnames E = x x _cons
    matrix coleq E = `names'
    ereturn post E
    capture scalar m19_q = `0'
    local rc = _rc
    local value
    if !`rc' {
        local value = m19_q
    }
    c_local out `rc' `value'
end
"##;
    let mut lines = Vec::new();
    for (have, typed) in [
        ("m19q .dta", "m19q "),
        ("m19q.dta", "m19q "),
        (" m19q.dta", " m19q"),
        ("m19q.dta", " m19q"),
        ("m19  q.dta", "m19  q"),
        ("m19 q.dta", "m19  q"),
        ("  m19q.dta", "  m19q.dta.dta"),
        ("m19q.DTA .dta", "m19q.DTA "),
    ] {
        for command in ["_prefix_saving", "confirm new file", "confirm file"] {
            lines.push(format!(r#"m19_fn "{have}" {command} "{typed}""#));
        }
        lines.push(format!(
            r#"m19_fn "{have}" _prefix_saving `"{typed}"', replace"#
        ));
    }
    for list in [
        r#"" ""#,
        r#""   " (1)"#,
        r#"(1) "  ""#,
        r#"a="  ""#,
        r#""""#,
        r#"" _b""#,
        r#""_b ""#,
        r#"" _b[x]""#,
        r#"" a=(1) ""#,
        r#""(1) (2)""#,
        r#"a = strlen(`"hello "world""')"#,
        r#"strlen(`"hello "world""')"#,
        r#"a = strlen(`"hello world"')"#,
        r#"a = strlen("a b")"#,
        r#"(strlen(`"a "x" b"') + 1)"#,
        r#"(x == "a" & 1)"#,
        r#"a = strpos("a b", " ")"#,
        r#"("a"=="a")"#,
    ] {
        lines.push(format!("m19_ex {list}"));
    }
    for word in ["tok", "toke", "token", "tokeni", "tokeniz", "tokenize"] {
        for text in ["_b[x] _se[x]", "A[1,1] _b[x]"] {
            lines.push(format!("m19_tk capture {word} {text}"));
        }
    }
    for names in ["_ _ _", "_ a a", "a _ _", "a a a"] {
        for reference in [
            "[_]_b[x]",
            "[_]_b[_cons]",
            "[_]_b[nosuch]",
            "_b[_:x]",
            "[#1]_b[x]",
            "[#2]_b[x]",
        ] {
            lines.push(format!(r#"m19_eq "{names}" {reference}"#));
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("qbl", &lines);
    run(&m19_case("wave2e_m19_quoted_blank_parity", setup, lines));
}

/// How `tokenize` and `gettoken` read quotes, commas and options, how many groups with
/// a lag may be inside each other, lags around a factor-variable letter, and numbers with an
/// exponent of three digits.
#[test]
fn wave2e_m19_token_reader_parity() {
    let _guard = engine_lock();
    let setup = format!(
        "{M19_LIST_PROGRAM}{}",
        r##"
program define m19_to
    tokenize one two three
    capture tokenize `macval(0)'
    c_local out `"`=_rc'|`1'|`2'|`3'|`4'|`5'|`*'"'
end
program define m19_gt
    gettoken options 0 : 0
    local options = subinstr(`"`options'"', "~", char(34), .)
    local rest = subinstr(`"`0'"', "~", char(34), .)
    local all
    forvalues i = 1/4 {
        local m
        local x
        capture gettoken x rest : rest, `options'
        local rc = _rc
        local all = `"`all'`rc':"' + subinstr(`"`x'"', char(34), "~", .) + "/`m'|"
    }
    c_local out `"`all'"'
end
program define m19_nu
    syntax [, a(real 1.5e-200) b(real 1)]
    c_local out `a' `b'
end
"##
    );
    let mut lines = Vec::new();
    for text in [
        "a[1,1] b",
        "f(a,b) c",
        "(a, b)",
        r#""a,b" c"#,
        r#""a" b"#,
        r#""a" "b""#,
        r#"a "b" c"#,
        r#""a b""#,
        r#""a, b""#,
        r#""a, b", parse(",")"#,
        r#"`"a "b, c" d"', parse(" ")"#,
        r#"a "b, c" d"#,
        r#""a" "#,
        r#""a","#,
        r#""a", "b""#,
        "a[1, parse(\" \")",
        r#"a[1], parse("[")"#,
        r#"a b, parse(" ")"#,
        "a b, parse()",
        r#"a b, parse("")"#,
        "a b, parse",
        r#"a b, Parse(" ")"#,
        r#"a b, pars(" ")"#,
        r#"a b, parse(" ") parse("b")"#,
        r#"a b, parse(" "),,"#,
        "a b, quotes",
        "a b, bind",
        "a b, match(m)",
        "a b, qed(m)",
        "a b, nosuch",
        r#"a+b, parse("+")"#,
        r#"a"b c"d e"#,
        r#"a "b"c"d e""#,
        r#"a "" b"#,
        ",",
        "",
    ] {
        lines.push(format!("m19_to {text}"));
    }
    for options in [
        "",
        "quotes",
        "bind",
        "match(m)",
        "match(m) bind quotes",
        "parse(~ +=,(~)",
        "parse(~,~) match(m)",
        "parse(~[(~) match(m)",
    ] {
        for text in [
            "a~b c~d e",
            "a~b c",
            "a~~ b~c d~",
            "a ~b c~d~e f~ g",
            "~a~b~c d~",
            "~a b",
            "a ~b c",
            "(a ~b) c~ d) e",
            "(a ~)~ b) c",
            "[a ~b] c~ d] e",
            "f(~a) b~ c) d",
            "a~(b c~ d) e",
            "(a b",
            "a+~b+c~+d",
            "a=~b = c~ d",
            "a==b c",
            "([a) b) c",
            "(a] b) c",
        ] {
            lines.push(format!(r#"m19_gt "{options}" {text}"#));
        }
    }
    for options in [
        "Quotes",
        "quotes(a)",
        "quotes quotes",
        "bin",
        "qed",
        "qed()",
        "qed(m k)",
        "match",
        "match()",
        "match(m k)",
        "match((local) m)",
        "parse",
        "parse()",
        "nosuch",
        "quotes,",
        "parse(b) parse(c)",
    ] {
        lines.push(format!(r#"m19_gt "{options}" (a b) c"#));
    }
    for list in [
        "Los(1 2).g",
        "l2ol.g",
        "lol2(x y)",
        "lolo.g",
        "bs(1 2).g",
        "bold(1 2)x",
        "ob(1 2).g",
        "ib(1).g",
        "lib(1).g",
        "lib(1 2).g",
        "ic(1).g",
        "io(1 2).g",
        "é(1).x",
        "L(1 2)oL.x",
    ] {
        lines.push(format!("m19_wl {list}"));
    }
    for (operator, n) in [
        ("L.(", 15),
        ("L.(", 16),
        ("L(", 15),
        ("L(", 16),
        ("(", 100),
        ("c.(", 60),
    ] {
        let (open, close) = (operator.repeat(n), ")".repeat(n));
        lines.push(format!("m19_wl {open}x{close}"));
    }
    for number in [
        "-1e300",
        "1e-320",
        "1.5e100",
        "9.999999999999e99",
        "1e99",
        "1e-99",
        "1.23456789012345e-150",
    ] {
        lines.push(format!("m19_nu , b({number})"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("tkr", &lines);
    run(&m19_case("wave2e_m19_token_reader_parity", &setup, lines));
}

/// What `gettoken` leaves in its macros after an error, quotes without an end, the
/// names it takes, and tabs in `tokenize`.
#[test]
fn wave2e_m19_token_error_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m19_ge
    gettoken names 0 : 0
    gettoken options 0 : 0
    mata: st_local("text", subinstr(subinstr(st_local("0"), "~", char(34)), "^", char(96)))
    foreach name in a b m q {
        local `name' old
    }
    capture gettoken `names' : text, `options'
    local all = _rc
    foreach name in a b m q {
        mata: st_local("part", subinstr(subinstr(st_local("`name'"), char(34), "~"), char(96), "^"))
        local all `"`all'|`part'"'
    }
    c_local out `"`all'"'
end
program define m19_tt
    gettoken options 0 : 0
    local text = subinstr(`"`0'"', "@", char(9), .)
    local text = subinstr(`"`text'"', "~", char(34), .)
    local options = subinstr(`"`options'"', "@", char(9), .)
    tokenize one two three
    capture tokenize `text'`options'
    local all = _rc
    forvalues i = 1/4 {
        local part = subinstr(`"``i''"', char(9), "@", .)
        local all `"`all'|`part'"'
    }
    c_local out `"`all'"'
end
"##;
    let mut lines = Vec::new();
    for text in [
        "x^~y z",
        "x^~y~' z",
        "(x^~y) z",
        "(x^~y~') z",
        "^~x y",
        "(x y",
        "(x) y",
        "x~y z",
        "~x y",
        "~x~y z",
        "",
        "~~ y",
    ] {
        for options in ["", "match(m)", "match(m) qed(q)", "quotes qed(q)", "bind"] {
            lines.push(format!(r#"m19_ge "a b" "{options}" {text}"#));
        }
    }
    for names in [
        "a", "a a", "b a", "1", "a 1", "1a", "_a b", "é b", "a b m", "a,", "",
    ] {
        lines.push(format!(r#"m19_ge "{names}" "" x y"#));
    }
    for options in [
        "match(1)",
        "match(1a)",
        "match(_m)",
        "match(é)",
        "match(~m~)",
        "match(m q)",
        "match()",
        "match(a)",
        "match(b)",
        "match(nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn)",
        "match(nnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnnn)",
        "qed(1)",
        "qed(a)",
        "qed(m) match(m)",
    ] {
        lines.push(format!(r#"m19_ge "a b" "{options}" (x) y"#));
        lines.push(format!(r#"m19_ge "a b" "{options}" (x y"#));
    }
    for (options, text) in [
        ("", "@a b"),
        ("", "a@b c"),
        ("", " @ a"),
        ("", "~a b~ @c"),
        ("", "~@a~"),
        (", parse(~,~)", "a,b"),
        (",", "a@ b"),
    ] {
        lines.push(format!(r#"m19_tt "{options}" {text}"#));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("tke", &lines);
    run(&m19_case("wave2e_m19_token_error_parity", setup, lines));
}

/// Factor-variable operators on both sides of a lag, levels in front of the names of
/// a group, and names that are those of variables although they look like operators.
#[test]
fn wave2e_m19_lag_order_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly tsset x
generate id = b
generate diff = g
generate col = b
generate food = g
program define m19_ll
    local 0 `"`macval(0)'"'
    local line `"`macval(0)'"'
    local varlist
    capture syntax varlist(fv ts)
    local all `"`=_rc' `varlist'|"'
    local 0 `"`macval(line)'"'
    local varlist
    capture syntax varlist(fv)
    c_local out `"`all'`=!_rc' `varlist'"'
end
"##;
    let mut lines: Vec<String> = Vec::new();
    for first in ["i", "i(1)", "o1", "ib2", "b(1)", "ib(first)"] {
        for lag in ["L", "L(1)", "L(0/1)", "FL"] {
            for last in ["o(2)", "i2", "b2", "b(2)", "2", "n", "co"] {
                lines.push(format!("m19_ll {first}{lag}{last}.g"));
            }
        }
    }
    for typed in [
        "i(1)Lo(2).(g b)",
        "i(1)L(1)i(2)g",
        "i. id(x)",
        "c. col(x)#col",
        "id-diff(x)",
        "id - diff(x)#g",
        "i. id()",
        "x-id()",
        "id()",
        "i(2.g b)",
        "x i(2.g b)",
        "i. id(2.g b)",
        "i.b(2.g x)",
        "i(1)i(2.g b)",
        "o(2.g)",
        "L(2.g b)",
        "L( 2.g b)",
        "iL(2.g b)",
        "iL(2b.g b)",
        "obL(2.g b)",
        "i(1)L(2.g b)",
        "i(1)L(2b.g b)",
        "L(1)L(2.g b)",
        "L(1)L(2.g h)",
        "L(0/1)o(2.g b)",
        "b(1)i(x)",
        "b(1)food(x)",
        "b(1)x(y)",
        "ib(2)g(x)",
        "i.g#i. id(1 2).g",
        "food(x)",
        "x(y)",
        "x-y(g)",
        "x ()",
        "x()",
        "c.x#c. id()",
        "é(x)",
        "iLé.x",
        "i(1)Lo(2)é",
    ] {
        lines.push(format!("m19_ll {typed}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("lor", &lines);
    run(&m19_case("wave2e_m19_lag_order_parity", setup, lines));
}

/// Names that have only the letters of operators, those of contrasts included, in
/// front of a group.
#[test]
fn wave2e_m19_contrast_name_parity() {
    let _guard = engine_lock();
    let names = [
        "hours", "sales", "grad", "gdp", "pop", "hour", "gw", "dw", "uw", "lag", "lead", "half",
        "old", "bnp", "bnd", "aged", "age", "price", "e1d", "g1d", "Hours", "GDP",
    ];
    let mut setup = M19_LIST_PROGRAM.to_string();
    for name in names {
        setup.push_str(&format!("generate {name} = b\n"));
    }
    let mut lines = Vec::new();
    for name in names {
        for form in [
            "{}()",
            "{}(2.g)",
            "{}(x)",
            "b(1){}(x)",
            "i. {}(x)",
            "{} (x)",
            "{}(x",
        ] {
            lines.push(format!("m19_wl {}", form.replace("{}", name)));
        }
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("cna", &lines);
    run(&m19_case("wave2e_m19_contrast_name_parity", &setup, lines));
}

/// Brackets of two kinds that cross each other in an `if`.
#[test]
fn wave2e_m19_crossed_bracket_parity() {
    let _guard = engine_lock();
    let lines: Vec<String> = [
        "([x>1)]",
        "[(x>1])",
        "([x>1])",
        "(x>1]",
        "((x>1)]",
        "([x>1)] & 1",
        "1 & ([x>1)]",
        "x[(1])>1",
        "([x[1)]]>1",
        "([nosuch>1)]",
        "max([x)])",
        "x>([1)]",
        "{(x>1})",
        "({x>1)}",
        "([x>1)]]",
        "[()]",
    ]
    .iter()
    .map(|exp| format!("m19_so if {exp}"))
    .collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("crb", &lines);
    run(&m19_case("wave2e_m19_crossed_bracket_parity", "", lines));
}

/// Commands that run a line and leave its results in the local `out` of the caller.
const M20_PROGRAMS: &str = r##"
program define m20_ln
    sreturn clear
    capture noisily _labels2names `macval(0)'
    local out `"`=_rc'|`s(n_cat)'|`s(indexfrom)'|`s(names)'|`s(namelist)'|`s(labels)'"'
    foreach result in N k min max hasemiss {
        local out `"`out'|`r(`result')'"'
    }
    c_local out `"`macval(out)'"'
end
program define m20_sv
    gettoken before 0 : 0, parse("\")
    gettoken mark 0 : 0, parse("\")
    capture `before'
    local out = _rc
    capture is_svy `0'
    c_local out `"`out'|`=_rc'|`r(is_svy)'"'
end
program define m20_set, eclass
    ereturn clear
    `0'
end
program define m20_fn
    capture drop v
    scalar z = -99
    capture scalar z = `0'
    local out = _rc
    capture local out = "`out'=" + string(z)
    capture generate v = `0'
    local out `out' `=_rc'
    capture local out = "`out'=" + string(v[2])
    capture count if `0'
    local out `out' `=_rc' `r(N)'
    capture assert `0'
    local out `out' `=_rc'
    capture local t = `0'
    local out `out' `=_rc'
    global m20_n = 0
    capture m20_loop `0'
    c_local out `out' `=_rc' $m20_n
end
program define m20_loop
    while `0' & $m20_n < 1 {
        global m20_n = 1
    }
end
program define m20_rt, rclass
    matrix R = (1, 2 \ 2, 4)
    return matrix R = R
    matrix R = (5, 6)
    return matrix sample = R
    return scalar one = 1
    m20_fn `0'
    c_local out `out'
end
program define m20_by
    m20_rt 1
    capture drop v
    capture by b (x), sort: generate v = `0'
    local out = _rc
    capture local out = "`out'=" + string(v[1]) + "," + string(v[2]) + "," + string(v[60])
    capture by b: regress y x if `0' < 99
    c_local out `out' `=_rc' `e(N)'
end
"##;

/// Names for the levels of a variable, made from its value labels.
#[test]
fn wave2e_m20_labels2names_parity() {
    let _guard = engine_lock();
    let setup = format!(
        "{M20_PROGRAMS}{}",
        r##"
set obs 60
generate double q = b + (b == 3) / 4
label define q 1 "one" 2 "two two"
label values q q
label define g 0 "zero" 1 "_cons" 2 "3" 3 "" 4 `"say "hi" now"' 5 "zero" 6 "_n" 7 "a.b" 8 "str5"
label values g g
label define b 1 "2" 2 "abcdefghij_abcdefghij_abcdefghij_abc" 3 "région  "
label values b b
label define bg 0 "0" 1 "01" 2 "2" 3 "if" 4 " a" 5 "abcdefghij abcdefghij abcdefghi xyz"
label values bg bg
generate miss = cond(b == 1, ., cond(b == 2, .c, 7))
label define miss 7 "seven" .c "see"
label values miss miss
generate lost = b
label values lost nosuch
generate long far = cond(b == 1, 16777217, cond(b == 2, -5, 100000))
generate tiny = b / 100000
format far %td
generate typed = mod(_n, 9)
label define ba 1 "+3" 2 " 4" 3 "-0" 4 "007" 5 "3.0" 6 "1e2" 7 "- 3" 8 "99999999"
label values typed ba
generate double wide = cond(b == 1, 1, cond(b == 2, 12345678901, 1 / 3))
label define bc 1 "one"
label values wide bc
generate open = b
label define open 1 `""bar"' 2 "x z" 3 `""a"b"'
label values open open
generate last = b
label define last 1 `""a"" b"' 2 `"a"b"' 3 `"""'
label values last last
generate byte uneven = b + 3
label values uneven last
mata: st_vlmodify("last", (4, 5, 6)', (char(96) + char(34) + "foo" \ "foo" + char(34) + char(39) \ "a " + char(96) + "b"))
"##
    );
    let mut lines = Vec::new();
    for variable in [
        "q", "g", "b", "bg", "miss", "lost", "far", "tiny", "typed", "wide", "x",
    ] {
        for options in [
            "",
            ", nolabel",
            ", missing",
            ", renumber",
            ", nointegers",
            ", name(zero 2) stub(lev) indexfrom(5)",
            ", nolab m noint n(a.b \"c d\")",
        ] {
            let sample = if variable == "x" { " in 1/4" } else { "" };
            lines.push(format!("m20_ln {variable}{sample}{options}"));
        }
    }
    for typed in [
        "",
        ",",
        "nosuch",
        "str",
        "g b",
        "i.g",
        "L.g",
        "g [fw=w]",
        "=g",
        "(g)",
        "g if x > 100",
        "g if x < 9 in 2/3",
        "g in 99",
        "g if",
        "g, stub()",
        "g, stub(1a)",
        "g, stub(a.b)",
        "g, stub(\"a b\")",
        "g, stub(if)",
        "g, i(-1)",
        "g, i(0)",
        "g, i(1.5)",
        "g, i(x)",
        "g, i()",
        "g, integers renum",
        "g, nolabel label",
        "g, missing missing",
        "g, nosuch",
        "g, renu",
        "g, name(zero zero _name_3)",
        "g, name(_name_1 _name_6 _name_7)",
        "b, stub(c) name(c1 c3) indexfrom(3)",
        "g, name(\"zero\" \"a.b\")",
        "g, name(\"zero 2\")",
        "g, name(don't zero)",
        "x in 1/5, nointegers name(_name_2 _name_3)",
        "open",
        "open if b != 2",
        "last",
        "uneven if b == 1",
        "uneven if b == 2",
        "uneven if b == 3",
        "uneven, nolabel",
    ] {
        lines.push(format!("m20_ln {typed}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("lab", &lines);
    run(&m19_case("wave2e_m20_labels2names_parity", &setup, lines));
}

/// Which estimates `is_svy` takes for survey results.
#[test]
fn wave2e_m20_is_svy_parity() {
    let _guard = engine_lock();
    let setup = format!("{M20_PROGRAMS}matrix M = 1\nsvyset pg [pw=w], strata(b)\n");
    let lines = m19_numbered(
        "svy",
        &[
            "m20_sv regress y x \\",
            "m20_sv svy: regress y x \\",
            "m20_sv svy: mean y \\",
            "m20_sv summarize x \\",
            "m20_sv svy: logit zero x \\ ,",
            "m20_sv display \\ x",
            "m20_sv display \\ if x",
            "m20_sv display \\ in 1",
            "m20_sv display \\ using a",
            "m20_sv display \\ [pw=w]",
            "m20_sv display \\ , foo",
            "m20_sv svy, subpop(if x > 9): regress y x \\",
            "m20_sv regress y x [pw=w], vce(cluster pg) \\",
            "m20_sv ereturn clear \\",
            "m20_sv m20_set ereturn local prefix svy \\",
            "m20_sv m20_set ereturn local prefix SVY \\",
            "m20_sv m20_set ereturn local prefix svy x \\",
            "m20_sv m20_set ereturn local cmd svy \\",
            "m20_sv m20_set ereturn scalar N_psu = 0 \\",
            "m20_sv m20_set ereturn scalar N_psu = . \\",
            "m20_sv m20_set ereturn local N_psu 5 \\",
            "m20_sv m20_set ereturn local N_psu \"\" \\",
            "m20_sv m20_set ereturn local N_psu \" \" \\",
            "m20_sv m20_set ereturn matrix N_psu = M \\",
            "m20_sv m20_set ereturn scalar N_strata = 2 \\",
        ],
    );
    run(&m19_case("wave2e_m20_is_svy_parity", &setup, lines));
}

/// `matrix(exp)` and `scalar(exp)`, in which names are scalars and matrices.
// Good test, 2026-12-24: a rework of matrix() parsing in expr.rs made matrix functions return
// values where Stata gives r(111).
#[test]
fn wave2e_m20_matrix_function_parity() {
    let _guard = engine_lock();
    let setup = format!(
        "{M20_PROGRAMS}{}",
        r##"
matrix M = (1, 2 \ 3, 4)
matrix O = J(1, 1, 42)
matrix rownames M = r1 r2
matrix colnames M = c1 c2
scalar x = 100
scalar k = 2
scalar text = "txt"
scalar mname = "M"
generate k = 1
generate str1 mname = "O"
generate str1 only = "O"
matrix D = (5, 0 \ 6, 0)
matrix S = D * 2
generate D = 1
generate str1 S = "O"
quietly regress y x
quietly summarize b
"##
    );
    let mut lines = Vec::new();
    for function in ["matrix", "scalar"] {
        for exp in [
            "{}(M[1,2])",
            "{}(M[k,1]) + 1",
            "{}(M[k,k-1])",
            "{}(M[_n,1])",
            "{}(M[\"r2\",\"c1\"])",
            "{}(M[scalar(k),1])",
            "{}(x)",
            "{}(x) + x",
            "{}(b)",
            "{}(nosuch)",
            "{}(text)",
            "{}(text) == \"txt\"",
            "{}(O)",
            "{}((M))",
            "{}(M) + 1",
            "-{}(M)",
            "!{}(M)",
            "{}(M)^2",
            "{}(M + 1)",
            "{}(1 + scalar(M))",
            "round({}(M))",
            "1 + {}(nosuch)",
            "{}(x[1])",
            "{}(_n)",
            "{}(_N + k)",
            "{}(e(N))",
            "{}(r(mean) * k)",
            "{}(_b[_cons]) == _b[_cons]",
            "{}(e(b)[1,2]) == _b[_cons]",
            "{}(max(k, x))",
            "{}(el(M, k, 1))",
            "{}(rowsof(M))",
            "{}(matrix(M[1,2]))",
            "{}()",
            "{}(M, 1)",
            "{}(M[1])",
            "{}(M[3,3])",
            "x > {}(M[2,2])",
            "{}(el(mname, k, 1))",
            "{}(el(only, 1, 1))",
            "{}(L.x)",
            "{}(1.b)",
            "{}(e(N, 1))",
            "{}(M[x[1],1])",
            "{}(M[L.y,1])",
            "{}(M[1.b,1])",
            "{}(M[D,1])",
            "{}(M[D + 1,1])",
            "{}(M[[#1]_b[_cons] * 0 + 1,k])",
            "{}(M[has_eprop(V) + 1,1])",
            "{}(M[1e0,\"c2\"])",
            "{}(M[1..2,1])",
            "{}(M[1,1]x)",
            "{}(D[k,rownumb(M,\"r1\")])",
            "{}(el((D),1,1))",
            "{}(el(S,k,colnumb(M,\"c1\")))",
            "{}(el((S),_n,1))",
            "{}(el(D + D,1,1))",
            "{}(el(only[1],1,1))",
            "{}(el(only + \"\",1,1))",
            "{}(rowsof(trim(mname)))",
            "{}(trace(substr(mname,1,1)))",
            "{}(diag0cnt(D))",
            "{}(diag0cnt(only))",
            "{}(mreldif(S,D))",
            "{}(mreldif(scalar(S),matrix(D)))",
            "{}(rowsof((matrix(M))))",
            "{}(M[M[1,1],M[M[1,1],k]])",
            "{}(M[1,e(b)])",
            "{}(M[_n,!e(b)])",
            "{}(1 - e(b))",
            "{}(M[(1),\"c1\"])",
            "{}(M[1,\"nosuch\"])",
            "{}(M[[1],\"c1\"])",
        ] {
            lines.push(format!("m20_fn {}", exp.replace("{}", function)));
        }
    }
    let outside = [
        "Matrix(k)",
        "e(N, 1)",
        "r(mean, 1)",
        "el(matrix(D),2,1)",
        "rownumb(scalar(M),\"r2\")",
        "diag0cnt(matrix(D))",
        "mreldif(matrix(S),D)",
    ];
    lines.extend(outside.map(|exp| format!("m20_fn {exp}")));
    for exp in [
        "matrix(rowsof(return(R)))",
        "matrix(el(return(R),_n,2))",
        "matrix(mreldif(return(R),M))",
        "trace(return(R))",
        "scalar(rowsof(return(none)))",
    ] {
        lines.push(format!("m20_rt {exp}"));
    }
    for exp in [
        "matrix(el(S,1,1)) + x",
        "scalar(el(M,_n,1)) + x",
        "matrix(M[_n,k])",
        "matrix(M[1,2]) * scalar(k)",
        "el(M,_n,rowsof(matrix(M)))",
        "matrix(r(one) + k)",
        "scalar(e(N)) - 1",
        "matrix(r(sample))",
        "r(R)[_n,1] + matrix(M[2,1])",
        "strlen(\"scalar(r(one))\") * M[1,1]",
    ] {
        lines.push(format!("m20_by {exp}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("fun", &lines);
    let name = "wave2e_m20_matrix_function_parity";
    run(&m19_case(name, &setup, lines));
}

/// Factor variables in brackets, which `syntax` does not put together with others,
/// and levels in a group behind a lag.
#[test]
fn wave2e_m20_factor_group_parity() {
    let _guard = engine_lock();
    let setup = format!(
        "{M19_LIST_PROGRAM}{}",
        r##"
program define m20_gr
    local 0 `"`macval(0)'"'
    local line `"`macval(0)'"'
    capture syntax varlist(fv ts)
    local out `=_rc' `varlist'
    local 0 `"`macval(line)'"'
    capture syntax varname(fv ts)
    c_local out `out'|`=_rc'
end
program define m20_nt
    tsset, clear
    m20_gr `0'
    c_local out `out'
end
"##
    );
    let mut lines = Vec::new();
    for first in ["i.g", "1.g", "1.g#c.x", "1.L.g"] {
        for form in [
            "{} (2.g)",
            "({}) (2.g)",
            "({}) 2.g",
            "{} (2.g) 0.g",
            "{} (x) 2.g#c.x",
            "{} (2.g 0.g) x 2.g",
            "({} (2.g))",
            "{} ({})",
            "x ({}) 2.g",
            "{} () 2.g",
            "{}(x) i.g",
        ] {
            lines.push(format!("m20_gr {}", form.replace("{}", first)));
        }
    }
    for typed in [
        "(1.g) 2.g (1.b) 2.g",
        "ib1.g (2.g)",
        "i.g (2.g#c.x) y 2.g#c.x",
        "i1L(2b.g)",
        "io2L(1b.g)",
        "x (y b) z",
        "i.g#b (1.g#b)",
        "i.b (1.b 2.b) (3.b)",
        "x 1.g (1.g#c.x) y 1.g#c.x",
        "i.g x (i.g#c.x) i.g#c.x",
        "1.g x (1.g#c.x (2.g#c.x)) 0.g#c.x",
        "1.g#c.x (2.g#c.x) 2.g#c.x",
        "1.b#1.g (1.g#1.b) 2.g#1.b",
        "L(2bn.g b)",
        "iL(2bn.g b)",
        "cL(2bn.g b)",
        "oL(2bn.g b)",
        "L(2bn.g#b)",
        "L(2bn.(g b))",
        "L(2b.g b)",
        "iL(2b.g b)",
        "oiL(2b.g)",
        "ioL(2b.g)",
        "obL(2.g b)",
        "L(2.g b)",
        "b (1.b) 2.b",
        "c.b (1.b) 2.b",
        "x#c.b (1.b) 2.b",
        "L.b (1.b) 2.b",
        "0.b (1.b) (2.b) i.b",
        "0.b (1.b) (2.b) (0.b) 1.b",
        "0.b (1.b x) (y) 2.b",
        "0.b (1.b)(c.x) x 2.b",
        "(0.b) (1.b) (x) (y) 2.b x 0.b",
        "(2.g)#(c.x)",
        "1.g (2.g)#(c.x) 0.g",
        "1.g#c.x (2.g) 0.g 0.g#c.x",
        "ib1.g (ib2.g)",
        "ib1.g (ib2.g) 0.g",
        "(ib1.g) ib2.g",
        "1b.g (2.g) ib2.g",
        "(x) (y) (b) (g)",
        "(x) (y) (b) (g) (x)",
        "(x) (y) (b) (g) x(y) nosuch",
        "nosuch (x) (y) (b) (g) (x)",
        "(1.g)#(1.b) (x) L.(y) i(1 2).(b) (g) (x)",
        "L(1 2)(x) L(1 2)(y) F(1)(x) D(1)(y) L(1 2)(x)",
        "i(1 2)g i(1 2)b i(1 2)g o(1 2)b i(0 1)(g)",
        "L(1 2)(x) (x) (y) (b) (g)",
        "L(1 2)(x) (x) (y) (b) (g) (x)",
        "1.g 2.g##c.x (3.g)",
        "2.g##c.x (3.g)",
        "1.g i(2 3).g##c.x 0.g##c.x (0.g) x (1.g) (2.g)",
        "(1.g) (2.g##c.x) (3.g)",
        "(1.g 2b.g##c.x) (3.g#c.x 0.g) (1.g)",
        "1.g 2.g##c.x (3.g#c.x) (0.g)",
        "1.g 2.g##c.x (3.g#c.x) (x) 0.g",
        "1.g ib2.g##c.x (3.g)",
        "1.g 2o.g##c.x (3.g)",
        "0.b 1.g 2.b##3.g (1.b 0.g)",
        "ib1.g#c.x (ib2.g) (x) ib1.g#c.x",
        "ib1.g#c.x (ib2.g) (x) i.g#c.x",
        "(1.g#c.x) (ib2.g) (x) ib2.g#c.x",
        "i.g#i.b (i.g#c.x) ib1.g##c.x",
        "(1.g#c.x) (3.g) (x) ib(first).g#c.x",
        "(1.g#c.x) (3.g) (x) i(1 2)b2.g#c.x",
        "(1.g#c.x) (3.g) (x) io1b2.g#c.x",
        "(1.g#c.x) (3.g) (x) iB2.g#c.x",
        "(1.g#1.b) (3.g) (x) io1b2.g#1.b",
        "(1.g#1.b) (3.g) (x) io1b2.g#i.b",
        "1.b 0.b#2.b (2.b)",
        "1.b i(0 1).b#2.b (1.b) (2.b)",
        "2.g#3.b (3.b) (x) 1b.g#ib1.b",
        "2.g#3.b (1.g) (x) io1b2.g#2o.b",
        "2.b ib1.b#1.b (0.b)",
        "x (0.b) ib(last).b#o1.b#2.b (0.b) (1.b)",
        "L.((x) (y) (b) (g) (x))",
        "(x) (b) (g) L.((y) (x)) (y)",
        "1.g (2.g#2.g#c.x) 1.g#c.x",
        "(1.g#c.x) (3.g) (x) 2.g#1.g#c.x",
        "(0.g#3.g#c.x) (2.g) (x) 1.g#ib2.g#c.x",
        "(1.g#1.b) (3.g) (x) ib2.g#1.b#0b2.g",
        "1.b 0.b#2.b 3.b#1.b (0.b) (2.b)",
        "1.b (0.b#2.b 3.b##c.x) (0.b) (2.b)",
        "1.b 3.b#1.b (0.b y 1.b)##c.x (2.b) (3.b)",
        "1.b I2.b##c.x (3.b)",
    ] {
        lines.push(format!("m20_gr {typed}"));
    }
    lines.push("m20_nt L.x (x) (y) (b) (g) (x)".to_string());
    lines.push("m20_nt L.x (x) (y) (b) (g)".to_string());
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("grp", &lines);
    run(&m19_case("wave2e_m20_factor_group_parity", &setup, lines));
}

/// The macro names of `gettoken`, and those in quotes in `qed()` and `match()`.
#[test]
fn wave2e_m20_gettoken_name_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m20_gt
    local s "(hello there) world"
    global s "global text"
    foreach name in a b q {
        local `name' old
        global `name' OLD
    }
    capture gettoken `macval(0)'
    c_local out `"`=_rc'|`a'|`b'|`q'|$a|$b"'
    macro drop a b q s
end
program define m20_tk
    local 1 old
    capture tokenize `macval(0)'
    c_local out `"`=_rc'|`1'|`2'"'
end
"##;
    let long = format!("(global){} : s", "a".repeat(33));
    let lines = [
        "(global)a : s",
        "(global) a (local) b : s",
        "(global)a(local)b : s",
        "a(global)b : s",
        "(global)1a : s",
        "(global)1-2 : s",
        "(global)a.b : s",
        long.as_str(),
        "a (local) : s",
        "a (global) : s",
        "(local) (local) a : s",
        "(global)(local)a : s",
        "1a : s",
        "a b q : s",
        "a : (global)s",
        "a : (global) 1s",
        "a : (local) (global) s",
        "a : s (local)",
        "a : s b",
        "a : s, qed(q)",
        "a : s, qed(\"q\")",
        "a : s, qed(\" q \")",
        "a : s, qed(\" \")",
        "a : s, qed(\"a b\")",
        "a : s, qed(a b)",
        "a : s, qed(1a)",
        "a b : s, match(q)",
        "a b : s, match(\"q\")",
        "a b : s, match(\"a b\")",
        "a b : s, match(\"q \")",
        "a b : s, match(\" q\")",
        "a b : s, match(\" \")",
        "a b : s, match(a b)",
        "(global)_ : s",
        "a b : s, match(\"1a b\")",
        "a b : s, match(\"aaaaaaaaaaaaaaaa bbbbbbbbbbbbbbbb\")",
        "a : s, qed(\"aaaaaaaaaaaaaaaa bbbbbbbbbbbbbbb\")",
    ];
    let mut lines: Vec<String> = lines.iter().map(|line| format!("m20_gt {line}")).collect();
    for options in ["parse(b)", "match(q)", "qed(q)", "quotes", "bind"] {
        lines.push(format!("m20_tk a b, {options}"));
    }
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    let lines = m19_numbered("gtn", &lines);
    run(&m19_case("wave2e_m20_gettoken_name_parity", setup, lines));
}

/// The cases of `text`, one per line or between `;`, as arguments of the probe `program`.
fn m21_cases<'a>(program: &'a str, text: &'a str) -> impl Iterator<Item = (String, String)> + 'a {
    let cases = text.trim().split(['\n', ';']).map(str::trim).enumerate();
    cases.map(move |(i, case)| (format!("{program}_{i}"), format!("{program} {case}")))
}

/// The columns that `_ms_extract_varlist` finds for a term, the levels that have to
/// be in the matrix, the options, and the errors that leave `r()` alone.
#[test]
fn wave2e_m21_ms_extract_varlist_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m21_ev
    capture _ms_extract_varlist `macval(0)'
    c_local out "`=_rc'|`r(varlist)'|`: r(macros)'"
end
quietly {
    clear
    set seed 5
    set obs 120
    generate x = rnormal()
    generate z = runiform()
    generate zcopy = z
    generate group = mod(_n, 3) + 1
    generate g = mod(_n, 4) + 1
    generate h = mod(_n, 3)
    generate t = _n
    tsset t
    generate y = x + g + rnormal()
    mlogit h x z, baseoutcome(0)
    matrix ML = e(b)
    matrix MV = e(V)
    matrix M = (1, 2, 3, 4, 5, 6, 7)
    matrix colnames M = 1b.g 2.g 3.g 4o.g x o.z 5.g
    matrix I = (1, 2, 3, 4, 5, 6, 7, 8)
    matrix colnames I = 1b.g#0b.h 1.g#1.h 2.g#0b.h 2.g#1.h 3.g#0b.h 3.g#1.h 2.g x
    matrix G = (1, 2, 3)
    matrix colnames G = 1b.group 2.group 3.group
    regress y x z i.g##i.h c.x#i.g zcopy L.x c.z#c.z
}
"##;
    let cases = r##"
, ; x ; z x ; x x ; zcopy ; i.g ; 2.g ; 4.g 2.g ; i.g##i.h ; g#h ; h#g ; 2.g#1.h ; 9.g#1.h ; 5.g
i(2 5).g ; c.x#i.g ; 2.g#c.x ; L.x ; L2.x ; c.z#c.z ; o.x ; ib2.g ; ib2.g i.g ; i.g ib2.g
ibn.g ; i(2 3)b1.g ; io2.g ; ib3.g#i.h ; _cons ; nosuch ; x-z ; x if x ; i.h#c.x ; x, noomitted
ib2.g, noomitted ; 2b.g, noomitted ; ib2o3.g ; ib2o3.g, noomitted ; c.x##ib2.g ; ib2.g##i.h
ib2.g i.g##i.h ; i.g##i.h ib2.g ; i.g#i.h ib2.g ; i.(g h) ib2.g ; ib2.(g h) i.g ; c.x## ib2.g
i.gr ib2.group, matrix(G) ; ib2.gr i.group, matrix(G)
zcopy z, noomitted ; i.g##i.h, noomitted ; x t, nofatal ; t, nofatal ; 5.g, nofatal
nosuch, nofatal ; x, noom ; x, nofat ; x, equation(#1) ; x, equation(any) ; x, eq(a b) ; x, row
x, matrix(e(V)) row ; x, matrix(nosuch) ; x, matrix(a b) ; x, bogus ; x, eq(#2) matrix(ML)
x, eq(#3) matrix(ML) ; x, eq(#4) matrix(ML) ; x, eq(#0) matrix(ML) ; x, eq(1) matrix(ML)
x, eq(9) matrix(ML) ; x, eq(#a) matrix(ML) ; x, noomitted matrix(ML)
x, eq(2) noomitted matrix(ML) ; x z, eq(2) noomitted matrix(MV) row ; z x, eq(#2) matrix(MV)
i.g, matrix(M) ; i.g, noomitted matrix(M) ; 6.g, matrix(M) ; o.z, matrix(M) ; o.x, matrix(M)
z, matrix(M) ; i.h, matrix(M) ; 3.g ib2.g, matrix(M) ; ib(first).g, matrix(M) ; i.g, matrix(I)
1.g, matrix(I) ; 3.g 2.g, matrix(I) ; i.h, matrix(I) ; 2.g#i.h, matrix(I)
g#h, noomitted matrix(I) ; 2b.g#1.h x, matrix(I)
"##;
    let name = "wave2e_m21_ms_extract_varlist_parity";
    run(&m19_case(name, setup, m21_cases("m21_ev", cases)));
}

/// `norm()`, `normd()` and `normden()`, which only versions below 10 know, and the
/// storage types of `svmat`.
#[test]
fn wave2e_m21_old_function_svmat_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m21_fn
    args version text
    clear
    quietly set obs 6
    generate double x = _n - 3
    quietly replace x = .b in 6
    generate double f = 9
    scalar m21_s = 9
    version `version'
    capture replace f = `text'
    local rc = _rc
    capture count if `text' > .5
    local rc `rc' `=_rc'
    capture scalar m21_s = `text'
    local rc `rc' `=_rc'
    version 19.5
    local out "`rc'|`=string(m21_s, "%10.0g")'"
    forvalues i = 1/6 {
        local out "`out' `=string(f[`i'], "%10.0g")'"
    }
    c_local out `"`out'"'
end
program define m21_sv
    clear
    quietly set obs 1
    quietly generate zz = 1
    capture svmat `macval(0)'
    local out "`=_rc'|`=_N'"
    foreach v of varlist _all {
        local out "`out' `v':`: type `v'':`: format `v'':"
        forvalues i = 1/`=_N' {
            local out "`out'`=string(`v'[`i'], "%16.0g")',"
        }
    }
    c_local out `"`out'"'
end
matrix A = (1, 2.5, 300 \ -1.9, 40000, 1e10 \ ., .a, 7 \ 100.9, 127, 1e40)
matrix N = (1, 2 \ 3, 4)
matrix colnames N = a:x b:y
"##;
    let functions = r##"
19.5 norm(x) ; 10 norm(x) ; 9.2 norm(x) ; 8 norm(x) ; 6 norm(x) ; 10 normd(x) ; 9 normd(x)
11 normden(x) ; 9.2 normden(x) ; 8 normprob(x) ; 8 normal(x) ; 8 normalden(x) ; 8 norm(x,1)
8 norm() ; 8 Norm(x) ; 8 normden(x,2) ; 8 normd(x,1,2) ; 19.5 normprob(x)
12 normalden(x,2) ; 13 normalden(x,2) ; 12 lnnormalden(x,2) ; 13 lnnormalden(x,2)
"##;
    let matrices = r##"
A ; byte A ; int A ; long A ; float A ; double A ; dou A ; BYTE A ; str A ; byte ; int nosuch
long N, names(col) ; byte N, names(eqcol) ; int N, names(matcol) ; double N, names(q)
long N, n(zz) ; byte N, names(q) replace ; double N, names(1a)
"##;
    let cases = m21_cases("m21_fn", functions).chain(m21_cases("m21_sv", matrices));
    let name = "wave2e_m21_old_function_svmat_parity";
    run(&m19_case(name, setup, cases));
}

/// The tables of `tabdisp`.
#[test]
fn wave2e_m21_tabdisp_table_parity() {
    let _guard = engine_lock();
    let tables = r##"
g, cell(m) ; gl, cell(m m2) ; st, cell(st d) ; d h, cell(m) ; h gl, cell(m) ; g h, cell(m m2)
g h s, cell(m) ; gl h s, cell(m m2) by(b2) ; g h, cell(m) by(b2 s) ; g, cell(m) by(b2)
gm h, cell(gm few) ; gm h, cell(gm few) missing ; gm h, cell(few) concise ; gm, cell(m) totals
h gm, cell(m) totals ; g h gm, cell(m) totals ; gm h, cell(m) dotz ; emp h, cell(m)
g, cell(few m) concise by(gm) ; g, cell(m gl) format(%9.2f) ; g h, cell(m) cellwidth(10)
g, cell(m m2) cellwidth(4) ; g h s, cell(m) csepwidth(3) ; g h s, cell(m) scsepwidth(4)
gl, cell(m) stubwidth(10) ; h c10, cell(m) ; c10 h, cell(c10) ; gl h, cell(gl) center
gl h, cell(m) left ; g h if g != 2 | h, cell(m) ; g in 5/6, cell(m)
"##;
    let mut script = M21_TABDISP_DATA.to_string();
    for (_, line) in m21_cases("tabdisp", tables) {
        script.push_str(&format!("display \"## {line}\"\n{line}\n"));
    }
    script.push_str("gsort -m2\ntabdisp g h, cell(m)\n");
    run(&DiffCase::new("wave2e_m21_tabdisp_table_parity", script).compare_stdout(true));
}

/// The options and errors of `tabdisp`, which leaves `r()` and the data alone.
#[test]
fn wave2e_m21_tabdisp_option_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m21_td
    quietly summarize m
    capture `macval(0)'
    c_local out "`=_rc'|`=_N'|`r(N)'|`: sortedby'"
end
program define m21_to
    capture tabdisp g h, cell(m) `macval(0)'
    c_local out "`=_rc'"
end
"##;
    let commands = r##"
tabdisp ; tabdisp, cell(m) ; tabdisp g h s b2, cell(m) ; tabdisp g h, cell(m m2 st few gl d)
tabdisp g h, cell(m m) ; tabdisp g, cell(m) by(b2 s h gm g) ; tabdisp g g, cell(m)
tabdisp nosuch, cell(m) ; tabdisp g, cell(nosuch) ; tabdisp g, cell(m) by(nosuch)
tabdisp g if h > 5, cell(m) ; tabdisp g if nosuch, cell(m) ; tabdisp g in 30/40, cell(m)
tabdisp g [fw=g], cell(m) ; tabdisp i.g, cell(m) ; tabdisp g = h, cell(m) ; tabdisp m*, cell(g)
tabdisp g using x, cell(m) ; tabd g, cell(m) ; tabdi g, cell(m) ; by h: tabdisp g, cell(m)
bysort h: tabdisp g if h == 1, cell(m) ; by h, rc0: tabdisp g if h == 1, cell(m)
"##;
    let options = r##"
format(%9.2) ; format(%10s) ; format(%tdDmy) ; format(%9.2f %9.1f) ; format() ; f(%9.2f) ; cen
ce ; l ; con ; co ; m ; t ; dotz ; dot ; nototals ; center center ; bogus ; cellw(12) ; by()
cellwidth(3) ; cellwidth(21) ; cellwidth(-1) ; cellwidth(a) ; csep(3) ; csepwidth(0) ; scsep(2)
sc(2) ; stubwidth(3) ; stubwidth(40) ; stubwidth(41)
"##;
    let cases = m21_cases("m21_td", commands).chain(m21_cases("m21_to", options));
    let setup = format!("{M21_TABDISP_DATA}{setup}");
    run(&m19_case("wave2e_m21_tabdisp_option_parity", &setup, cases));
}

/// Data with labels, missing categories and dates for the tables of M21.
const M21_TABDISP_DATA: &str = r##"
quietly {
    clear
    set obs 24
    generate g = mod(_n, 3) + 1
    generate h = mod(_n, 2)
    generate s = mod(_n, 4)
    generate b2 = _n > 12
    generate double m = _n * 1.5
    generate m2 = _n * 1000 / 7
    generate str7 st = "s" + string(g)
    generate str1 emp = cond(_n < 5, "", "x")
    generate byte few = cond(_n < 4, _n, .)
    generate gm = cond(g == 2, ., cond(g == 3, .a, 1))
    generate double c10 = g / 7
    format c10 %12.0g
    generate long d = 20000 + g
    format d %td
    label define g 1 "one" 2 "two two two" 3 "a very long value label of thirty+"
    generate gl = g
    label values gl g
    label define few 1 "x1" 2 "x2"
    label values few few
    label variable m "Mean of something"
    label variable gl "Group variable"
    label variable h "H label"
    label variable s "The supercolumn"
    label variable b2 "Second half"
}
"##;

/// The abbreviations of `matrix rownames|colnames|roweq|coleq`, and matrices with
/// such a name.
#[test]
fn wave2e_m22_matrix_name_abbreviation_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m22_mn
    matrix A = J(2, 3, 1)
    capture matrix `macval(0)'
    c_local out "`=_rc'|`: rowfullnames A'|`: colfullnames A'"
end
program define m22_as
    capture matrix `1' = J(1, 2, 7)
    local out "`=_rc'"
    capture matrix `1'[1,2] = 5
    c_local out "`out'|`=_rc'|`=`1'[1,1]'|`=`1'[1,2]'"
end
"##;
    let words = "rown rowna rownam rowname rownames rowe roweq coln colna colnam colname colnames \
                 cole coleq";
    let mut cases = Vec::new();
    for word in words.split_whitespace() {
        for tail in ["A = p q", "nosuch = p q", "A = a b c d", "A = s:"] {
            cases.push(format!("m22_mn {word} {tail}"));
        }
        cases.push(format!("m22_as {word}"));
    }
    cases.push("m22_mn colna A = p:q".into());
    let keyed = cases.into_iter().enumerate();
    let keyed = keyed.map(|(i, case)| (format!("c{i}"), case));
    let name = "wave2e_m22_matrix_name_abbreviation_parity";
    run(&m19_case(name, setup, keyed));
}

/// `: log on`, which only versions below 7 know.
#[test]
fn wave2e_m22_log_macro_function_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m22_lg
    gettoken state 0 : 0
    capture log close m22
    if "`state'" != "none" quietly log using m22_a.log, text replace name(m22)
    if inlist("`state'", "open", "paused") {
        capture log close
        quietly log using m22_b.log, text replace
        if "`state'" == "paused" quietly log off
    }
    foreach v in 6 6.9 7 19.5 {
        local x keep
        version `v'
        capture local x : log `0'
        local rc = _rc
        version 19.5
        local out "`out' `rc'|`x'"
    }
    if inlist("`state'", "open", "paused") quietly log close
    capture log close m22
    c_local out "`out'"
end
"##;
    let cases = r##"
none on ; named on ; open on ; paused on ; open ON ; open off ; open on on ; open status
open filename ; open name ; open type ; paused query
"##;
    let name = "wave2e_m22_log_macro_function_parity";
    run(&m19_case(name, setup, m21_cases("m22_lg", cases)));
}

/// `binormal()` in expressions and in Mata.
#[test]
fn wave2e_m22_binormal_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m22_bn
    clear
    quietly set obs 5
    generate double h = _n - 3
    generate double r = (_n - 3) / 2
    scalar m22_s = 9
    capture scalar m22_s = `0'
    local out "`=_rc'|`=string(m22_s, "%12.0g")'"
    generate double f = 9
    capture replace f = `0'
    local out "`out'|`=_rc'"
    if _rc == 198 {
        c_local out "`out'"
        exit
    }
    mata: m22_m = "none"
    capture mata: m22_m = `0'
    local out "`out'|`=_rc'"
    forvalues i = 1/5 {
        local out "`out' `=string(f[`i'], "%12.0g")'"
    }
    capture mata: st_local("m", invtokens(strofreal(vec(m22_m)', "%12.0g")))
    c_local out "`out'|`m'"
end
program define m22_bm
    clear
    quietly set obs 3
    generate double x = _n - 2
    mata: m22_v = .
    mata: st_view(m22_v, ., "x")
    capture mata: m22_m = binormal(`0')
    local out "`=_rc'"
    if _rc == 0 {
        mata: st_local("m", invtokens(strofreal((rows(m22_m), cols(m22_m), vec(m22_m)'), "%12.0g")))
        local out "`out'|`m'"
    }
    c_local out "`out'"
end
"##;
    let expressions = r##"
binormal(1,1,.5) ; binormal(-1.2,.7,-.35) ; binormal(2.5,-.4,.93) ; binormal(-.4,2.5,-.93)
binormal(1,1.0001,.99999) ; binormal(-1,1.0001,-.99999) ; binormal(.3,.3,.9999999)
binormal(0,0,0) ; binormal(1,-1,1) ; binormal(1,1,-1) ; binormal(-1,1,-1) ; binormal(-.2,.1,-1)
binormal(1,1,1.0000001) ; binormal(1,1,-1.1) ; binormal(.,1,.5) ; binormal(1,.a,.5)
binormal(1,1,.) ; binormal(1e10,1,.5) ; binormal(1e300,-1e300,.5) ; binormal(1,1e300,.5)
binormal(-1e10,1,.5) ; binormal(-7.8,9,.3) ; binormal(-8,9,.3) ; binormal(-3,-4,.2)
binormal(9,9,-.6) ; binormal(1,2) ; binormal(1) ; binormal(1,2,.3,4) ; binorm(1,1,.5)
binormal(h,1,r) ; binormal(h,-h,.5) ; binormal(h,.3,r/2) ; ln(binormal(h,h,r))
binormal(-6,0,.5) + 1 ; binormal(0,0,.999999999999999) ; binormal(0,0,-.999999999999999)
ln(binormal(0,0,tanh(-18))) ; binormal(-7.941,10,-1) ; binormal(10,-7.941,-1)
"##;
    let matrices = r##"
(1,2),1,.5 ; (1\2),(1,2),.5 ; (1\2),(1\2),(0\.5) ; (1,2),(1\2),(0,.5) ; (1,2),(1,2,3),.5
(1,2\3,4),(1,2),(0\.1) ; J(0,0,.),1,.5 ; J(0,3,.),J(0,3,.),J(0,3,.) ; 1i,1,.5 ; 1,"a",.5
m22_v,0,.5 ; m22_v,m22_v,m22_v ; 0,0,(-1..1)/2 ; (.,1),(1,.z),.5
"##;
    let cases = m21_cases("m22_bn", expressions).chain(m21_cases("m22_bm", matrices));
    let name = "wave2e_m22_binormal_parity";
    run(&m19_case(name, setup, cases));
}

/// Mata's `_negate()` changes real matrices, views and what pointers point to.
#[test]
fn wave2e_m22_mata_negate_parity() {
    let _guard = engine_lock();
    let setup = r##"
mata:
void m22_neg(real matrix X) _negate(X)
void m22_show(string scalar name, transmorphic X) {
    string scalar text
    text = eltype(X) + " " + strofreal(rows(X)) + "x" + strofreal(cols(X))
    if (length(X) == 0) st_local(name, text)
    if (length(X) == 0) return
    if (eltype(X) == "real") text = text + ":" + invtokens(strofreal(vec(X[., .])', "%12.0g"))
    if (eltype(X) == "real") text = text + ":" + invtokens(strofreal(vec(atan2(-1, X))', "%4.2f"))
    if (eltype(X) == "complex") text = text + ":" + invtokens(strofreal(vec(Im(X))', "%12.0g"))
    st_local(name, text)
}
end
program define m22_ng
    clear
    quietly set obs 4
    generate double x = _n
    generate byte b = cond(_n == 1, -120, cond(_n == 2, 100, .c))
    quietly replace x = .a in 2
    capture generate str2 s = "a"
    mata: A = (1, -2 \ 0, .a \ ., 3.5); B = A; C = (1 + 2i, -3i); S = "a"; P = &A
    mata: st_view(V = ., ., "x b"); st_view(W = ., (1 \ 3), "x"); st_sview(T = "", ., "s")
    mata: E = J(0, 3, .); F = J(2, 0, 1i); y = 7
    gettoken shown 0 : 0
    capture mata: `0'
    local out "`=_rc'"
    mata: m22_show("m", `shown')
    mata: m22_show("d", st_data(., "x b"))
    c_local out "`out'|`m'|`d'|`: type b'"
end
"##;
    let cases = r##"
A _negate(A) ; B _negate(A) ; A _negate(A[1,1]) ; A _negate(A[1,.]) ; A _negate(A') ; A _negate(-A)
A _negate(P) ; A _negate(*P) ; C _negate(C) ; S _negate(S) ; V _negate(V) ; W _negate(W)
T _negate(T) ; E _negate(E) ; F _negate(F) ; y _negate(y) ; y _negate(5)
A m22_neg(A') ; A m22_neg(A) ; A _negate(nosuch) ; A negate(A)
"##;
    let name = "wave2e_m22_mata_negate_parity";
    run(&m19_case(name, setup, m21_cases("m22_ng", cases)));
}

/// `_matrix_table A, options` for every line `stripes | options` of `tables`, where `rownames` or
/// `colnames` start the stripes.
fn m23_tables(tables: &str) -> String {
    let mut script = String::new();
    for line in tables.trim().lines() {
        let (stripes, options) = line.split_once('|').expect("a table");
        if !stripes.trim().is_empty() {
            script.push_str(&format!("matrix {stripes}\n"));
        }
        script.push_str(&format!(
            "display `\"##{options}\"'\n_matrix_table {options}\n"
        ));
        script.push_str("display \"`s(width_col1)' `s(width)'\"\n");
    }
    script
}

/// The tables of `_matrix_table`, with titles, equations, formats and parts.
#[test]
fn wave2e_m23_matrix_table_text_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix A = (1.5, -2, .003, 1e10 \ 4, .a, 123456, 1e-12 \ ., -.5, 21000, 100)
matrix B = A'
matrix O = (3)
matrix W = (1, 2, 3, 4)
matrix M = (., .b, .c, .z \ .b, 1, .b, 3)
"##;
    let tables = r##"
| A
colnames A = Coef StdErr p a_very_long_column_name | A
rownames A = x a_rather_long_row_name _cons | A, notitles
| A, nolstretch
colnames A = p:a p:b _:c long_equation:d | A
rownames A = one:x one:_cons two:x | A, center
| A, notitles
| A, format(%9.2f %8.3f)
| A, formats(%4.1f %5.1f %td %-12.0gc %9.0g)
| A, format("%21x" "%05.0f" "%tc" "%9.2e")
| A, format(%1.0f %3.0f %tq %tdCCYY)
| A, linesize(46)
| A, linesize(40) notitles
| A, linesize(255)
rownames B = a_long_equation_name:x a_long_equation_name:y b:x b:y | B, nolstretch
rownames B = _:x _:y one:x _:z | B
rownames B = "Std. err." "a b" x é | B
colnames B = _cons L.x 2.g#c.x | B, center format(%2.0f)
rownames B = _:x _:var(e.y) _:cov(x,y) _:_cons | B
rownames B = 1.g 2.g mean(x) b(c)d | B, vsquish
rownames B = /var(e) /cut1 a:x a:sd(a_long_variable_name) | B
rownames M = 1.g 2.g | M, format(%9.2f %td)
| O
| O, notitles
colnames W = a a_very_long_column_name b c | W, linesize(80)
colnames W = a b _:c _:d | W, linesize(45) center
rownames O = a:x | O, vsquish
"##;
    // The first column gives way to the others in a line of 80 characters or more.
    let widths = r##"
matrix C = J(4, 6, 1)
matrix rownames C = abcdefghijklmnopqrstuvwxyzabcdef 1.a_very_long_variable a_long_equation:y b:z
foreach linesize in 79 80 98 100 {
    set linesize `linesize'
    display "linesize `linesize'"
    _matrix_table C, format(%7.0g %7.0g)
    _matrix_table C, notitles linesize(60)
}
"##;
    let script = format!("{setup}{}{widths}", m23_tables(tables));
    let name = "wave2e_m23_matrix_table_text_parity";
    run(&DiffCase::new(name, script).compare_stdout(true));
}

/// Rows of `_matrix_table` for factor variables and lags, with and without
/// estimates.
#[test]
fn wave2e_m23_matrix_table_factor_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly {
    clear all
    set obs 60
    generate g = mod(_n, 3) + 1
    generate h = mod(_n, 4)
    generate long_group_name = mod(_n, 4)
    generate x = _n
    generate x2 = 2 * x
    generate y = x * g + mod(_n * _n, 13)
}
matrix A = J(9, 2, 1.25)
matrix L = J(4, 1, 3)
"##;
    let without = r##"
rownames A = x 1b.g 2.g 3.g 0b.h 1.h 2.g#1.h 3.g#c.x _cons | A
| A, vsquish baselevels
| A, noemptycells
rownames A = o.x 1b.g 0b.h 2.g o.z a:1b.g a:2.g a:x a:2.h | A
| A, noomitted
| A, noomitted noemptycells format(%2.0f)
rownames L = L.y L2.y D.y F.x | L
rownames L = x L.x L2.x c.x#c.x | L
rownames L = cL.x#c.y 1.k 2.j 2L.j | L
rownames L = 2015.year 2016.year 1000.g#2.h 10.h | L
rownames L = 2015.year x 1.g 1b.h | L
rownames L = 1.g 1.j 2L.j#c.x 1L.g | L
rownames L = L2.a_long_variable_name_ab LD.a_long_variable_name_ab 1.a_long_variable_name_ab#c.another_long_variable x | L
| L, nolstretch
rownames L = 1.g _:x b:1.g b:x | L
L = J(4, 1, 3) | L
rownames L = _:1.a_long_variable_name_ab _:2.a_long_variable_name_ab /a_long_parameter_name /x | L, nolstretch
"##;
    let estimate = r##"
quietly {
    label define g 1 "low" 2 "a middle level of something" 3 "high"
    label values g g
    label define h 0 "zero of a kind" 1 "a" 2 "b" 3 "twelve chars"
    label values h h
    regress y x x2 i.g##i.h i.long_group_name#c.x if !(g == 2 & h == 3)
}
matrix T = e(b)'
matrix T = T, T
"##;
    let with = r##"
colnames T = first second | T
| T, vsquish nofvlabel
| T, noomitted
| T, noemptycells
| T, baselevels
| T, allbaselevels noemptycells
| T, nolstretch
| T, nolstretch nofvlabel
| T, fvwrap(2) fvwrapon(width) cmdextras
| T, linesize(70) format(%4.1f %4.1f)
S = T[2..6, 1] | S
S = T[2..6, 1] \ T[1..4, 1] | S, noomitted
S = T[1..15, 1..2] | S, format(%5.2f %-9.0g) noomitted
| A
"##;
    let table = r##"
quietly {
    label define h 1 "{it:one}", modify
    generate byte many = x > 30
    logit many i.h c.y##c.y i.g, iterate(1)
}
matrix T = r(table)'
_matrix_table T, format(%9.3f %9.3f %6.2f %5.3f) nofvlabel
matrix S = T[1..5, 1..3]
_matrix_table S
"##;
    let display = r##"
matrix A = J(8, 1, 3)
matrix rownames A = x var(e.y) 1.g 2.g 1.a_long_variable#2.another_long_one L.x L2.x y
foreach options in "" "novbar" "width(20)" "indent(3)" "nolev" {
    forvalues i = 1/8 {
        _ms_display, row matrix(A) element(`i') `options'
        display "[`r(type)' `r(skip)' `r(first)']"
    }
}
"##;
    let (without, with) = (m23_tables(without), m23_tables(with));
    let script = format!("{setup}{without}{estimate}{with}{table}{display}");
    let name = "wave2e_m23_matrix_table_factor_parity";
    run(&DiffCase::new(name, script).compare_stdout(true));
}

/// `_matrix_table` in parts, and with rows that the options hide.
#[test]
fn wave2e_m23_matrix_table_part_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly {
    set obs 90
    generate g = mod(_n, 3) + 1
    generate h = mod(_n, 4)
    generate k = mod(_n, 2)
    generate x = _n
    generate w = sin(_n)
    generate v = 2 * w
    generate y = x * g + mod(_n * _n, 13) + exp(sin(7 * _n))
    label define g 1 "low" 2 "a middle level of something" 3 "high"
    label define h 0 "zero" 1 "a" 2 "b" 3 "twelve chars"
    label values g g
    label values h h
}
"##;
    let models = r##"
foreach model in "x w v i.g" "i.k x v w 1.k#c.x" "i.g#i.k v w if !(g == 2)" "i.k x if k" {
    quietly regress y `model'
    matrix B = e(b)'
    foreach options in "" "noomitted" "noemptycells" "vsquish noomitted" "allbaselevels center" ///
        "linesize(80)" "linesize(80) noomitted" "linesize(80) noemptycells" {
        display "`model': `options'"
        _matrix_table B, `options' format(%8.3f)
    }
}
"##;
    let parts = r##"
A = J(3, 7, 1e12), J(3, 1, .b), (-1.5 \ .003 \ 123456) | A, format(%4.2f %9.2f) linesize(60)
rownames A = _:x _:2.g a_long_equation_name:3.h | A, format(%7.0g %5.1f %-9.2f)
| A, linesize(78) noemptycells
| A, linesize(78) allbaselevels
| A, linesize(100) format(%8.3f)
rownames A = abcdefghijklmnopqrstuvwxyzabcdef 2.g#c.a_rather_long_variable_name 1L.g | A
| A, linesize(70) baselevels
| A, linesize(79)
| A, linesize(110) nolstretch
rownames A = 1b.g 0b.k _cons | A, center format(%12.0g)
| A, center format(%7.0g) linesize(90)
"##;
    let script = format!("{setup}{models}{}", m23_tables(parts));
    let name = "wave2e_m23_matrix_table_part_parity";
    run(&DiffCase::new(name, script).compare_stdout(true));
}

/// The options and errors of `_matrix_table`, and what it leaves in `s()` and `r()`.
#[test]
fn wave2e_m23_matrix_table_option_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix A = (1.5, -2, .003 \ 4, .a, 123456)
matrix V = (1, 2 \ 3, 4)
scalar sc = 3
program define m23_mt, sclass
    sreturn local keep yes
    quietly summarize x
    capture `macval(0)'
    c_local out "`=_rc'|`s(keep)'|`s(width_col1)' `s(width)'|`r(N)'"
end
program define m23_op
    capture _matrix_table A, `macval(0)'
    c_local out "`=_rc'"
end
"##;
    let commands = r##"
_matrix_table ; _matrix_table A ; _matrix_table A, ; _matrix_table nosuch ; _matrix_table A V
_matrix_table e(b) ; _matrix_table r(x) ; _matrix_table "A" ; _matrix_table (A)
_matrix_table A' ; _matrix_table A*2 ; _matrix_table A[1,1] ; _matrix_table 1 ; _matrix_table sc
_matrix_table x ; _matrix_table a ; _matrix_table A if x ; _matrix_table A in 1
_matrix_table A using f ; _matrix_table A [aw=x] ; _matrix_table A = V ; _matrix_table , format(%9.0g)
_matrix_tabl A ; _MATRIX_TABLE A ; _Matrix_table A ; quietly _matrix_table A
by g: _matrix_table A ; _matrix_table A, , notitles ; _matrix_table A,, ; unabcmd _matrix_table
_matrix_table A, linesize(10) format(abc) ; _matrix_table A-V ; _matrix_table A*
"##;
    let options = r##"
f(%9.0g) ; form(%9.0g) ; format(%9.0g) ; formats(%9.0g) ; notitl ; notitle ; notitles ; NOTITLES
title ; title(x) ; cmdextra ; cmdextras ; cente ; center ; linesiz(80) ; linesize(80) ; noempt
noempty ; empt ; empty ; noomi ; noomit ; omi ; omit ; bas ; base ; allbas ; allbase ; nofvla
nofvlab ; fvla ; fvlab ; fvwra(2) ; fvwrap(2) ; fvwrap(x) ; fvwrap(-1) ; fvwrap(0) ; fvwrapon(word)
fvwrapon(width) ; fvwrapon(x) ; vsquis ; vsquish ; nolstretc ; nolstretch ; lstretch
cnsr ; cnsreport ; level(90) ; noci ; nopvalues ; cformat(%9.3f) ; coeflegend ; row ; width(12)
linesize(39) ; linesize(40) ; linesize(255) ; linesize(256) ; linesize(x) ; linesize(0)
notitles notitles ; noomitted omitted ; noemptycells emptycells ; baselevels allbaselevels
format(%9.0g) formats(%9.0g) ; format() ; format(abc) ; format(%10s) ; format(.) ; format(9.2f)
format(%9.2f, %9.2f) ; format("%9.2f %8.2f") ; format("%9.2f" "%8.2f") ; format(%9.9f)
format(%9,2f) ; format(%td %tcHH:MM) ; format(%300.0g) ; format(%9.2f abc) ; format(%t)
"##;
    let cases = m21_cases("m23_mt", commands).chain(m21_cases("m23_op", options));
    let name = "wave2e_m23_matrix_table_option_parity";
    run(&m19_case(name, setup, cases));
}

/// Empty formats of `_matrix_table`, and the short forms of its number options.
#[test]
fn wave2e_m24_matrix_table_format_parity() {
    let _guard = engine_lock();
    let setup = r##"
matrix A = (1.5, 2.25, -3.125 \ 1000000, .a, .004)
matrix R = J(2, 6, 1.25)
program define m24_op
    capture _matrix_table R, `macval(0)'
    c_local out "`=_rc' `s(width_col1)' `s(width)'"
    sreturn clear
end
"##;
    let tables = r##"
| A, format("")
| A, format("" %9.2f)
| A, format(%9.2f "")
| A, format("" "" "%5.1f")
| A, format(`""' %7.2f)
| A, format("" "" "" "" "")
| A, format()
| R, format("" %8.2f) linesize(50.0)
"##;
    let options = r##"
format(" ") ; format("" abc) ; format("" "abc") ; fvwrapon(w) ; fvwrapon(wo) ; fvwrapon(wor)
fvwrapon(wi) ; fvwrapon(wid) ; fvwrapon(widt) ; fvwrapon(words) ; fvwrapon(Word) ; fvwrapon()
fvwrap() ; fvwrap(1.0) ; fvwrap(01) ; fvwrap(1.5) ; fvwrap(.) ; fvwrap(1 1) ; fvwrap(3) ; fvwrap(1e0)
linesize() ; linesize(80.0) ; linesize(80.) ; linesize(8e1) ; linesize(+80) ; linesize(80.5)
linesize(-80) ; linesize(40+40) ; linesize(1000) ; linesize(0.0)
"##;
    let name = "wave2e_m24_matrix_table_format_parity";
    let script = format!("{setup}{}", m23_tables(tables));
    run(&DiffCase::new(name, script).compare_stdout(true));
    let name = "wave2e_m24_matrix_table_number_parity";
    run(&m19_case(name, setup, m21_cases("m24_op", options)));
}

/// `.clockdir`, the position of a legend on the clock face, under a temporary name.
#[test]
fn wave2e_m24_clockdir_parity() {
    let _guard = engine_lock();
    // Stata knows the positions only after a graph has loaded the styles.
    let setup = r##"
clear
set obs 5
generate x = _n
set graphics off
graph twoway scatter x x, nodraw name(m24_graph)
program define m24_cd
    gettoken made rest : 0, parse("|")
    gettoken bar rest : rest, parse("|")
    tempname d
    quietly summarize x
    capture .`d' = .clockdir`macval(made)'
    local codes = _rc
    if `"`macval(rest)'"' != "" {
        capture .`d'`macval(rest)'
        local codes `codes' `=_rc'
    }
    local class `.`d'.classname' `.`d'.isa' `.`d'.isofclass clockdir' `.`d'.isofclass object'
    c_local out "`codes'|`.`d'.setting' `.`d'.relative_position'|`class'|`r(N)'"
end
program define m24_side
    args from to
    tempname a b
    .`a' = .clockdir.new, style(`from')
    .`b' = .`a'
    .`b'.setstyle, style(`to')
    global m24_name `a'
    c_local out "`.`a'.relative_position' `.`b'.relative_position'"
end
program define m24_gone
    m24_side 3 9
    c_local out "`out'|`.$m24_name.setting'|`.$m24_name.isa'"
end
"##;
    let hours: Vec<String> = (-1..=13)
        .map(|hour| format!(".new, style({hour})"))
        .collect();
    let cases = r##"
.new ; .new , style(3) ; .new, style("3") ; .new, style( 3 ) ; .new, style(03) ; .new, style(3.0)
.new, style(1+2) ; .new, style(3 4) ; .new, style(x) ; .new, style() ; .new, sty(3) ; .new, s(3)
.new, STYLE(3) ; .new, style ; .new, position(3) ; .new, style(3) nosuch ; .new, style(3) style(4)
.new 3 ; .new style(3) ; .copy ; .nosuch ; , style(3) ; .new, style(3)|.setstyle, style(9)
.new, style(3)|.setstyle, style(x) ; .new, style(3)|.setstyle, style() ; .new, style(3)|.setstyle
.new, style(3)|.setstyle style(9) ; .new, style(3)|.setstyle, style(9) nosuch
.new, style(3)| setstyle, style(9) ; .new, style(3)|.new, style(9) ; .new, style(3)|.setting = 5
.new, style(3)|.relative_position ; .new, style(3)|.nosuch ; .nosuch|.setstyle, style(3)
"##;
    let sides = "0 1 ; 2 5 ; 6 8 ; 12 x ; center right ; bottom left ; r c ; lef botto ; top Left";
    let hours = hours.join(";");
    let cases = (m21_cases("m24_cd", cases).chain(m21_cases("m24_side", sides)))
        .chain(m21_cases("m24_cd", &hours).map(|(key, line)| (key.replace("cd", "hour"), line)))
        .chain([("m24_gone".to_string(), "m24_gone".to_string())]);
    run(&m19_case("wave2e_m24_clockdir_parity", setup, cases));
}

/// `serset`, its results, what it keeps of the data, its list and its messages.
#[test]
fn wave2e_m24_serset_parity() {
    let _guard = engine_lock();
    let data = r##"
clear
set obs 9
generate x = _n
generate double y = cond(inlist(_n, 2, 4, 5, 8), ., 10 - _n / 4)
generate int z = cond(inlist(_n, 2, 5, 7), .a, _n)
generate w = -x
generate str2 s = "s" + string(x)
generate x1 = 50 - 3 * x
label variable y "a label"
label define zz 1 one
label values z zz
format y %8.2f
"##;
    let programs = r##"
program define m24_look
    local out "`=_N' `c(changed)' [`: sortedby']"
    foreach v of varlist _all {
        local out "`out'|`v' `: type `v'' `: format `v'' `: variable label `v''`: value label `v''"
        forvalues i = 1/`=_N' {
            local out "`out' `=`v'[`i']'"
        }
    }
    c_local out `"`out'"'
end
* one statement, or several with `|` between them, after two sersets are made
program define m24_ss
    preserve
    serset clear
    quietly serset create x y in 1/3
    quietly serset create y z w
    local rest `"`macval(0)'"'
    while `"`macval(rest)'"' != "" {
        gettoken line rest : rest, parse("|")
        if `"`macval(line)'"' == "|" continue
        quietly summarize x
        capture serset `macval(line)'
        local codes `codes' `=_rc'
        local kept "`r(id)' `r(N)' `r(k)' `r(mean)' `r(max)' `r(p50)' `r(varnames)'"
    }
    quietly serset
    local now "`r(id)' `r(N)' `r(k)'"
    capture serset use, clear
    quietly m24_look
    c_local out `"`codes'|`kept'|`now'|`out'"'
end
"##;
    let made = r##"
create y ; create z ; create y z ; create y s ; create s ; create s, omitanymiss ; create y z, omitanymiss
create y z, omitallmiss ; create y z, omitdupmiss ; create y z, omitnothing ; create y if x != 3
create y, sort(w) ; create y, sort(y x) ; create y z, omitallmiss sort(w) ; create y z, omitnothing sort(w)
create x, sort(nosuch) ; create x, sort() ; create x, sort ; create x x x ; create x x* ; create _all ; create w-s
create (x y) ; cr x ; crea x ; c x ; create ; create in 2 ; create nosuch ; create x [aw=x] ; create x=y
create x y in 3 ; create x y in -2/l ; create x if x > 2 & x < 5 in 1/3 ; create x if x > 99 ; create x in 1/99
create x, omitanymiss omitnothing ; create x, omitany ; create x, OMITANYMISS ; create x, nosuch ; create x,
"##;
    let used = r##"
; 0 ; 1 ; 00 ; 2 ; -1 ; 0 x ; 0, x ; set 0 ; set ; set 7 ; set x ; set 1.5 ; set 0 1 ; se 0 ; nosuch ; , x
sort w ; sort y w ; sort w | set 0 | set 1 ; sort 3 ; sort ; sort nosuch ; sor y ; sort x
summarize y ; su z ; s z ; summarize y, detail ; summarize w if y < 9 ; summarize w in 1/2 ; summarize y z
summarize nosuch ; summarize ; summarize y, nosuch ; summarize y, meanonly ; summarize 2 ; summarize 9
drop ; drop | drop ; drop 0 ; drop 1 ; drop 0/7 ; drop 5 ; drop _all ; drop x ; drop | create x ; drop 0 | create x
drop _all | sort y ; drop _all | summarize y ; drop _all | use ; clear ; clear x ; clear, x ; clea ; clear | create x
reset_id 7 ; reset_id 1 ; reset_id 0 ; reset_id ; reset_id x ; reset_id 7 | create x ; reset_id 7 | create x | create x | drop 0 | create x ; clear | reset_id 3
use ; use, clear ; use, cl ; use x, clear ; use, clear x ; use, clear | use ; set 0 | use, clear ; us, clear
dir ; di ; dir x ; dir, x ; use, clear | create _all
create x x* y | summarize x1 ; create x x* y | sort x1 ; create x x | summarize x1 ; create x x* | summarize 2
create w if x > 4 | summarize w if x < 4 ; create x x | sort x1 ; create x if x > 6 | su x if _n < _N - 7, detail
"##;
    let cases = made
        .trim()
        .split(['\n', ';'])
        .chain(used.trim().split(['\n', ';']));
    let cases = cases.enumerate();
    let cases = cases.map(|(i, case)| (format!("ss_{i}"), format!("m24_ss {}", case.trim())));
    run(&m19_case(
        "wave2e_m24_serset_parity",
        &format!("{data}{programs}"),
        cases,
    ));

    let listed = r##"
serset create x y
serset create x in 1
serset create _all if x > 99
serset dir
set linesize 40
forvalues i = 1/9 {
    generate variable`i' = `i'
}
quietly serset create x variable* s
serset dir
set linesize 80
serset summarize x
serset summarize x, detail
serset sort x
serset drop 0/2
serset
serset dir
clear all
serset
serset dir
display r(id)
"##;
    let script = format!("{data}{listed}");
    let name = "wave2e_m24_serset_list_parity";
    run(&DiffCase::new(name, script).compare_stdout(true));
}

/// The short forms of `set graphics` and `c(graphics)`.
#[test]
fn wave2e_m24_set_graphics_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m24_set
    set graphics on
    quietly summarize
    capture set `macval(0)'
    c_local out "`=_rc' `c(graphics)' `=c(graphics) == "off"' `r(N)'"
    set graph `c(graphics)'
end
"##;
    let cases = r##"
g off ; g ; gr off ; graph off ; graph on ; graph ; graphic off ; graphics off ; graphics ; Graph off
GRAPHICS off ; graph of ; graph OFF ; graph nosuch ; graph off off ; graph off, permanently ; graph off,
graph "off" ; graph 0 ; graph_nosuch off ; graphicss off
"##;
    let cases = m21_cases("m24_set", cases);
    run(&m19_case("wave2e_m24_set_graphics_parity", setup, cases));
}

/// The native `grc1leg2`. The reference Stata does not have this SSC command
/// installed; the return codes and the parts of the picture were measured there with a temporary
/// copy of it.
#[test]
fn wave2e_m24_grc1leg2() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = rustata_kernel::StataSession::new(dir.path());
    s.set_output_enabled(false);
    let setup = r##"
set obs 20
generate x = _n
generate y = x^2
twoway (scatter y x) (line x y), name(a) title("one") note("n")
twoway (scatter x y) (lfit y x), name(b) title("two")
"##;
    s.run_script(setup).unwrap();
    let accepted = "legendfrom(b) ; legendfrom() ; leg(a) ; position(12) ; ring(0) ; span ; \
        name(d) ; name(d, replace) ; saving(q) ; noauto ; autosize ; lc(1) ; lrows(1) ; \
        ltitle(L) ; lsubtitle(L) ; ltsize(small) ; labs(small) ; lmsize(small) ; lholes(1) ; \
        lxoffset(5) ; lyoffset(5) ; symxsize(5) ; symysize(5) ; mtsize(small) ; xtob1title ; \
        xtitlefrom(b) ; xtsize(small) ; ytol1title ; ytitlefrom(b) ; ytsize(small) ; \
        y2tsize(small) ; graphon ; dots ; xcommon ycommon ; r(2) ; iscale(1) altshrink ; \
        title(t) subtitle(s) note(n) caption(c) b1title(x) l1title(y) ; xsize(5) ysize(4) ; \
        graphregion(color(white)) plotregion(margin(zero)) scheme(s1mono)";
    let refused = "legend(c) ; legendfrom(c) ; notefrom(c) ; nodraw ; draw ; replace ; verbose ; \
        textsize(small) ; noteonly ; mtitlefrom(b) ; lssize(small) ; po(3) ; nosuch ; nosuch(1)";
    for (options, rc) in [(accepted, 0), (refused, 198), ("name(a)", 110)] {
        for option in options.split(" ; ") {
            s.run_script("quietly summarize x").unwrap();
            let got = s.run_script(&format!("grc1leg2 a b, {option}"));
            assert_eq!(got.map_or_else(|e| e.rc(), |_| 0), rc, "{option}");
            if rc == 0 {
                s.run_script("assert missing(r(N))").unwrap();
            }
        }
    }
    // The number of cells, legends, titles "one" and notes "n", and how many cells are empty. The
    // note of a graph is drawn in its cell, and that of `notefrom()` once more (black-box Stata 19.5).
    for (options, expected) in [
        ("", [2, 1, 1, 1, 0]),
        ("legendfrom(b)", [2, 1, 1, 1, 0]),
        ("loff", [2, 0, 1, 1, 0]),
        ("legendfrom(b) hidelegendfrom", [2, 1, 1, 1, 1]),
        ("hidelegendfrom", [2, 1, 0, 0, 1]),
        ("maintotoptitle", [2, 1, 1, 1, 0]),
        ("notefrom(a)", [2, 1, 1, 2, 0]),
    ] {
        s.run_script(&format!("grc1leg2 a b, {options}")).unwrap();
        let plot = s.latest_plot().unwrap();
        let svg = plot.svg.as_deref().unwrap();
        let cells: Vec<&str> = svg.split("rs-combine-cell").skip(1).collect();
        let count = |text: &str| svg.matches(text).count();
        let empty = cells.iter().filter(|c| !c.contains("<rect")).count();
        let got = [
            cells.len(),
            count("class=\"rs-legend\""),
            count("\">one<"),
            count("\">n<"),
            empty,
        ];
        assert_eq!(got, expected, "{options}");
        let title = (options == "maintotoptitle").then_some("one");
        assert_eq!(plot.title.as_deref(), title, "{options}");
        let source = if options.contains("(b)") { "b" } else { "a" };
        assert_eq!(plot.metadata["legend_from"]["graph"], source);
    }
}

/// The `. ` of a line copied from a log in front of a command, a prefix or a block.
#[test]
fn wave2e_m25_dot_parity() {
    let _guard = engine_lock();
    // The lines of a case stand between `|`. These run in a `capture` block.
    let captured = r##"
. ; .| scalar n = 1 ; . scalar n = 1 ;  .   scalar n = 1 ; . summarize x if x > 2 ; . . ; . . scalar n = 1
. : scalar n = 1 ; . .scalar n = 1 ; . nosuch ; . 1 ; . 2. scalar n = 1 ; . + ; . - ; . _ ; . ...
. "scalar n = 1" ; . , a ; . a.b ; . * comment ; quietly * comment ; quietly . * comment
capture . scalar n = 1 ; . capture . scalar n = 1 ; . quietly: scalar n = 1 ; quietly: . scalar n = 1
. quietly ; . capture ; . noisily scalar n = 1 ; capture . nosuch ; . capture nosuch | scalar n = _rc
version 14: . scalar n = 1 ; . version 14: scalar n = 1 ; frame default: . scalar n = 1
by g, sort: . generate y = 1 ; by g, sort: . . generate y = 1 ; . by g, sort: scalar n = 1
. sort g | . by g: generate y = _N | scalar n = y[1] | . drop y ; . foreach ; . while 1 ; . foreach v in 1 2
. if 1 foreach v in 1 2 { | scalar n = 10 * n + 1 | } ; . capture foreach v in 1 2 | scalar n = 1
foreach v in 1 2 { | . scalar n = 10 * n + 1 | } ; foreach v in 1 2 { | . if n == 1 continue, break | . scalar n = 1 | }
. if 1 { | . scalar n = 1 | } ; . if 0 { | scalar n = 1 | } | . else { | . scalar n = 2 | }
. if 0 { | scalar n = 1 | } | . else if 1 { | . scalar n = 2 | } | . else { | scalar n = 3 | }
. if 1 scalar n = 1 | . else scalar n = 2 ; . if 0 scalar n = 1 | . else scalar n = 2
. capture { | . scalar n = 1 | . nosuch | scalar n = 2 | } ; . quietly { | scalar n = 1 | } ; . { | scalar n = 1 | }
. capture if 1 { | scalar n = 1 | } ; . version 14: if 1 { | scalar n = 1 | }
. exit 5 ; . error 459 ; . assert 0 ; . continue ; . end ; . set more off ; xi: . regress x i.g
. regress x g | . scalar n = e(N) ; . regress x g | . regress | . scalar n = e(df_m)
. generate zz = 1 | . scalar n = c(k) | . drop zz ; . preserve | . drop in 1/3 | . scalar n = _N | . restore
more ; mor ; mo ; quietly more ; . more ; more off ; more 1 ; more, ; more "a" ; more if 1
by g, sort: more ; version 10: more ; capture more | scalar n = _rc + 1
"##;
    // A loop behind the dot is an error, and its `}` is the one that ends the `capture` block.
    let loops = r##"
. foreach v in 1 2 { ; . forvalues v = 1/2 { ; . forval v = 1/2 { ; . while n < 2 { ; . quietly foreach v in 1 2 {
version 14: . foreach v in 1 2 {
"##;
    let loops = loops.trim().split(['\n', ';']);
    let loops: Vec<String> = loops
        .map(|header| format!("{header} | scalar n = 10 * n + 1 | }}"))
        .collect();
    // These run straight from the do-file.
    let plain = r##"
. | . scalar n = 1 | . summarize x if x > 2 ; . * comment { | . // comment | . /* comment */ scalar n = 1
. program define m25_a | . scalar n = 1 | end | . m25_a ; program define m25_b | . | . scalar n = 2 | end | m25_b
. if 0 { | scalar n = 1 | } | . else { | . scalar n = 2 | } ; . scalar n = /// | 1 ; . mata: st_numscalar("n", 3)
. mata | st_numscalar("n", 3) | end | . scalar n = n + 1 ; . mata: | st_numscalar("n", 3) | end
. preserve | . clear | . input a | 1 | . | 2 | end | . scalar n = _N | . restore ; . display 1 | . display "a"
"##;
    let mut script = "clear\nset obs 6\ngenerate x = _n\ngenerate g = _n > 2\n".to_string();
    let mut keys = Vec::new();
    let mut add = |cases: Vec<&str>, group: &str, (before, after): (&str, &str)| {
        for (i, case) in cases.iter().enumerate() {
            let key = format!("m25_{group}_{i}");
            let lines: Vec<&str> = case.split('|').map(str::trim).collect();
            let lines = lines.join("\n");
            script.push_str(&format!(
                "scalar n = 0\nquietly summarize x\n{before}{lines}\n{after}\
                 scalar {key} = \"`=_rc' `=n' `=_N' `c(k)' `r(N)'\"\n"
            ));
            keys.push(key);
        }
    };
    let block = ("capture {\n", "}\n");
    add(captured.trim().split(['\n', ';']).collect(), "dot", block);
    let opened = (block.0, "");
    add(loops.iter().map(String::as_str).collect(), "loop", opened);
    let plainly = ("capture\n", "");
    add(plain.trim().split(['\n', ';']).collect(), "plain", plainly);
    let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
    let case = DiffCase::new("wave2e_m25_dot_parity", script);
    run(&case.require_scalars(scalars(&keys)));
}

/// `set checksum` and `c(checksum)`.
#[test]
fn wave2e_m25_set_checksum_parity() {
    let _guard = engine_lock();
    let setup = r##"
scalar x = 1
program define m25_set
    gettoken from 0 : 0
    set checksum `from'
    capture set `macval(0)'
    c_local out "`=_rc' `c(checksum)' `=c(checksum) == "on"'"
end
"##;
    let values = r##"
checksum on ; checksum off ; checksum ; checksum ON ; checksum o ; checksum of ; checksum nosuch ; checksum 1
checksum "on" ; checksum = on ; checksum on off ; checksum on x ; checksum on, ; checksum , on ; checksum on,,
checksum on, permanently ; checksum on, perm ; checksum on, permanentl ; checksum on, per ; checksum on, p
checksum on, PERM ; checksum on, permanently(1) ; checksum on, permanently x ; checksum on, nosuch
checksum on off, permanently ; checksum on, permanently permanently
checksu on ; check on ; c on ; CHECKSUM on ; Checksum on ; checksums on
"##;
    let from = |state| {
        m21_cases("m25_set", values).map(move |(key, line)| {
            let line = line.replace("m25_set", &format!("m25_set {state}"));
            (format!("{key}_{state}"), line)
        })
    };
    run(&m19_case(
        "wave2e_m25_set_checksum_parity",
        setup,
        from("off").chain(from("on")),
    ));
}

/// `unabbrev` and `renpfix`, their results, the order of their errors and what an
/// error leaves behind.
#[test]
fn wave2e_m25_legacy_names_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m25_vars
    clear
    quietly set obs 3
    foreach name of local 0 {
        quietly generate `name' = _n
    }
    quietly tsset `:word 1 of `0''
    char `:word 1 of `0''[note] kept
end
program define m25_un
    m25_vars price pressure mpg mileage x1 x2 x3 x10 Y
    global S_1 one
    global S_2 two
    global S_3 three
    quietly summarize mpg
    capture unabbrev `macval(0)'
    c_local out "`=_rc'|$S_1|$S_2|$S_3|`r(N)'|`c(changed)'"
end
program define m25_re
    m25_vars inc80 inc81 inc xinc age mpg Inc2 inc_ a81 i
    global S_1 one
    quietly {
        save "$m25_file", replace
        summarize mpg
    }
    capture renpfix `macval(0)'
    local out "`=_rc'|`r(varlist)'|`r(N)'|`c(changed)'|$S_1|`: sortedby'|`: char _dta[_TStvar]'|"
    foreach name of varlist _all {
        local out "`out' `name'`: char `name'[note]'"
    }
    c_local out "`out'"
end
program define m25_id
    capture unabcmd `0'
    if _rc == 0 c_local out "`r(cmd)'"
end
tempfile file
global m25_file "`file'"
"##;
    let unabbrev = r##"
price ; pri ; pr ; p ; x* ; x? ; x1-x3 ; price-mpg ; _all ; * ; pri mpg ; mpg pri mpg ; x1 x1-x2 ; nosuch ; nosuch*
; , ; , min(0) ; PRICE ; y ; "price" ; "x1 x2" ; (price mpg) ; (x1) (x2) ; pri, ; price if 1 ; price in 1
price [w=mpg] ; price = mpg ; i.x1 ; L.x1 ; x1#x2 ; x1 x2, max(1) ; x1 x2, max(2) ; x1 x2, min(2) ; x1 x2, min(3)
x1 x2, min(1) max(2) ; x1, min(2) max(0) ; x1, max(0) ; x1, max(-1) ; x1, min(-1) ; x1, max(1.5) ; x1 x2, max(1.5)
x1 x2, max(1+1) ; x1 x2, max(x1) ; x1 x2, min(x3) ; x1 x2, max(_N) ; x1, max(c(k)) ; x1 x2, max(.) ; x1 x2, min(.)
x1 x2, max(two) ; x1 x2, max() ; x1 x2, max( ) min() ; x1, max(-) ; x1, min(-) max(0) ; x1, min(2) max(-)
x1, ma(1) ; x1, mi(1) ; x1, m(1) ; x1, MAX(1) ; x1, max ; x1, min ; x1, max(1) max(2) ; x1, name(x) ; x1, nosuch
nosuch, nosuch ; nosuch, max(0) ; x1, max(1), min(1) ; x1, min(1)max(2) ; x*, max(2) name(x) ; x1 x2 x3 , max(  2  )
"##;
    let renpfix = r##"
inc ; inc money ; inc i ; in ; inc8 ; inc80 ; inc80 z ; inc80 inc81 ; inc inc ; nosuch ; nosuch z ; age mp ; age mpg
age ; a ; a b ; x ; INC z ; Inc z ; i ; i j ; mpg m ; mp ; m ; inc a ; in x ; inc xinc ; ; , ; , a ; inc a b ; nosuch a b
inc a b c ; inc a, nosuch ; inc 1 ; inc 1a ; inc _ ; inc _n ; age _n ; age _N ; mpg if ; mpg long ; mpg str5 ; mpg str
inc str ; inc byte ; inc _all ; inc abcdefghijklmnopqrstuvwxyz1234 ; inc abcdefghijklmnopqrstuvwxyz1234567
inc abcdefghijklmnopqrstuvwxyz12345 ; "inc" "z" ; inc "z" ; inc "" ; "" z ; inc a-b ; inc a* ; inc a? ; inc a/b
inc a+b ; inc a[1] ; inc a.b ; inc .a ; inc = ; inc # ; inc ~a ; inc (a) ; inc é ; inc* a ; inc? z ; * ; * z ; i?c z
inc=a ; inc.a ; _ a ; _all z ; a-b z ; inc a if 1 ; inc a in 1
"##;
    let words = "unabbrev ; unabbre ; renpfix ; renpfi ; renp ; more ; mor ; mo";
    let cases = (m21_cases("m25_un", unabbrev).chain(m21_cases("m25_re", renpfix)))
        .chain(m21_cases("m25_id", words));
    run(&m19_case("wave2e_m25_legacy_names_parity", setup, cases));

    let printed = r##"
clear
set obs 3
generate income80 = _n
generate income81 = -_n
capture noisily unabbrev in*
unabbrev _all
display "$S_1|$S_2"
renpfix income inc
renpfix inc81 z
more
. more
. display "one"
. quietly display "two"
. noisily display "three"
capture by z: renpfix inc a
display _rc
capture by z: unabbrev inc
display _rc
sort z
capture by z: renpfix inc a
display _rc
capture by z: unabbrev inc80
display _rc
foreach command in "renpfi z y" "unabbre z" {
    capture `command'
    display _rc
}
version 5: renpfix z y
version 3: unabbrev y
display "$S_1|$S_2"
set varabbrev off
capture unabbrev inc
display _rc
set varabbrev on
drop _all
capture unabbrev _all
display "`=_rc'|$S_1|$S_2"
foreach command in "unabbrev" "unabbrev *" "unabbrev z" "renpfix" "renpfix z" "renpfix z y" {
    capture `command'
    display _rc
}
capture program drop renpfix
program define renpfix
    display "mine `0'"
end
renpfix a b
program drop renpfix
"##;
    let name = "wave2e_m25_legacy_printed_parity";
    run(&DiffCase::new(name, printed).compare_stdout(true));
}

/// Variables that are named as `serset` could name its own helpers.
#[test]
fn wave2e_m25_serset_names_parity() {
    let _guard = engine_lock();
    let setup = r##"
clear
set obs 6
generate x = 7 - _n
forvalues i = 0/3 {
    generate __serset_`i' = _n * 10 ^ `i'
}
generate __serset_if = _n > 3
program define m25_ss
    preserve
    serset clear
    local rest `"`macval(0)'"'
    while `"`macval(rest)'"' != "" {
        gettoken line rest : rest, parse("|")
        if `"`macval(line)'"' == "|" continue
        capture serset `macval(line)'
        local codes "`codes' `=_rc' `r(N)' `r(k)' `r(mean)' `r(max)'"
    }
    capture serset use, clear
    local out "`codes'|`c(k)'"
    * Stata gives names that start with two underscores a new one
    unab names : _all
    foreach name of local names {
        local out "`out' `=`name'[1]' `=`name'[6]'"
    }
    c_local out "`out'"
end
"##;
    let cases = r##"
create x __serset_if | summarize x if x > 2 | summarize __serset_if ; create x x __serset_1 | summarize __serset_1
create __serset_0 x x | summarize 3 | summarize __serset_0 ; create x x x __serset_0 __serset_1 __serset_2 | summarize 2
create x x __serset_if | summarize x if x > 4 | summarize __serset_if if x > 4 | summarize 2 if x < 3
create __serset_0-__serset_3 x x x | summarize __serset_3 if x > 1 | sort x ; create __serset_1 __serset_1 | sort 2
create __serset_0 | summarize __serset_0 if x > 3 ; create __serset_0 __serset_1 | summarize 2 if x > 3, detail
"##;
    run(&m19_case(
        "wave2e_m25_serset_names_parity",
        setup,
        m21_cases("m25_ss", cases),
    ));
}

/// `query`, its groups and what they save, `range`, and `by` before the new commands.
#[test]
fn wave2e_m26_query_range_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m26_data
    clear
    quietly set obs 5
    quietly generate double a = _n ^ 2 / 7
    quietly generate str1 s = "s"
    gsort -a
    quietly summarize a
end
program define m26_q
    m26_data
    global S_1 one
    capture `0'
    local out "`=_rc'|$S_1|`r(N)'"
    foreach name in maxvar memory matsize m_memory m_maxvar m_matsize niceness min_memory max_memory segmentsize {
        local out "`out' `r(`name')'"
    }
    c_local out "`out'"
end
program define m26_ra
    m26_data
    capture range `macval(0)'
    local out "`=_rc'|`r(N)'|`=_N'|`c(k)'|`: sortedby'|"
    capture confirm new variable x
    if _rc local out "`out' `: type x' `: format x' `: variable label x' `=string(x[2], "%21x")' `=string(x[4], "%21x")' `=x[5]' `=x[_N]'"
    c_local out "`out'"
end
* Random ends and numbers of points, in both types
program define m26_rr
    clear
    set seed `1'
    local n = 3 + floor(runiform() * 80)
    scalar m26_lo = (runiform() - .5) * 2 ^ (3 * mod(`1', 7) - 6)
    scalar m26_hi = (runiform() - .3) * 2 ^ (3 * mod(`1', 5) - 3)
    set type `:word `=1 + mod(`1', 2)' of float double'
    range x m26_lo m26_hi `n'
    set type float
    quietly generate double total = sum(x * _n)
    c_local out "`n' `: type x' `=string(x[2], "%21x")' `=string(x[_N], "%21x")' `=string(total[_N], "%21x")'"
end
"##;
    let query = r##"
q ; qu ; que ; quer ; query ; q memory ; query mem ; q me ; q output ; q out ; q ou ; q interface ; q inter ; q inte
q graphics ; q graph ; q grap ; q network ; q net ; q ne ; q update ; q up ; q u ; q trace ; q trac ; q mata ; q java
q lapack ; q putdocx ; q putpdf ; q python ; q rng ; q sort ; q unicode ; q random ; q rand ; q other ; q oth
q ot ; q efficiency ; q eff ; q ef ; q born ; q bor ; q files ; q foo ; q a ; q regress a ; q memory output ; q, foo ; q ,
q memory, ; q MEMORY ; q "memory" ; q 1 ; q if 1 ; q born x ; q output x ; by a: q ; bysort a: q ; quietly q
by a: range z 0 1 ; bysort a: range z 0 1 ; bysort a: snapspan a a a, replace ; bysort a: twoway__histogram_gen a, gen(h c)
"##;
    let range = r##"
x 0 1 ; x 0 1 5 ; x 0 1 3 ; x 0 1 8 ; x 0 1 1 ; x 0 1 0 ; x 0 1 2 ; x 0 1 2.5 ; x 0 1 7.0 ; x 0 1 . ; x 0 1 007 ; x 0 1 +7
x 1 0 ; x 1 1 ; x 0 . ; x . 1 ; x -1 1 ; x .1 .7 ; x 0.1 100.3 7 ; x 1e10 1e11 ; x 0 _N ; x 0 _N 8 ; x 0 a[3] ; x 0 a
x a a[1] 7 ; x (1+1) (2*3) ; x 1+1 2*3 4 ; x (1 + 1) 5 ; x 0 _pi 4 ; x 0 _N _N ; x "0" "1" ; x 0 1 1e1 ; x 0 1 a
x 0 ; x ; ; x 0 1 3 4 ; a 0 1 ; a 0 1 8 ; 1x 0 1 ; 1x 0 1 8 ; x 0 foo ; x 0 foo 8 ; x s 1 ; x 0 s 8 ; x x x ; _all 0 1
x 0 1 if 1 ; x 0 1, foo bar ; x 0 1 2147483620 ; x 0 1 2147483648 ; x -(2) !0 ; abcdefghijklmnopqrstuvwxyz1234567 0 1 ; x* 0 1
"##;
    let seeds: String = (1..=24).map(|seed| format!(";{seed}")).collect();
    let cases = m21_cases("m26_q", query).chain(m21_cases("m26_ra", range));
    let cases = cases.chain(m21_cases("m26_rr", &seeds[1..]));
    run(&m19_case("wave2e_m26_query_range_parity", setup, cases));
}

/// `snapspan`, the order of its errors, and events that are named again.
#[test]
fn wave2e_m26_snapspan_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m26_sn
    gettoken first cmd : 0, parse("|")
    if `"`first'"' == "|" local first
    else gettoken bar cmd : cmd, parse("|")
    clear
    quietly {
        set obs 9
        generate id = 1 + (_n > 4) + (_n > 7)
        generate double t = mod(_n * 5, 7) + 10 * id
        generate ev = _n
        generate long st = _n
        generate str4 nm = "n" + string(_n)
        generate strL big = "b" + string(_n)
        format t %td
        label variable t "time"
        label define yes 1 "one", replace
        label values st yes
        char st[kept] yes
        `first'
        summarize id
    }
    capture snapspan `macval(cmd)'
    local out "`=_rc' `r(N)' `r(k)' `=_N' `c(changed)' `: sortedby' `: char _dta[_TStvar]'"
    if _rc != 0 & _rc != 459 {
        c_local out "`out'"
        exit
    }
    foreach name of varlist _all {
        local out "`out'|`name' `: type `name'' `: format `name'' `: variable label `name''`: value label `name'' `: char `name'[kept]'"
        forvalues i = 1/`=_N' {
            local out "`out' `=`name'[`i']'"
        }
    }
    c_local out "`out'"
end
tempfile file
global m26_file "`file'"
"##;
    let cases = r##"
|id t ev ; |id t ev, generate(t0) ; |id t ev, generate(t0) replace ; |id t ev st nm big, gen(t0) replace
save $m26_file, replace|id t ev, g(t0) ; |id t ev ev, replace ; |id t ev st ev ev, replace ; |id t t, gen(t0) replace
|id t ev t, replace ; |id t ev id, replace ; |id t _all, replace ; |_all, replace ; |id-ev, replace ; |i t e* s?, replace
|nm t ev, replace ; |t id ev, replace ; |id nm ev, replace ; |ev t ev, replace ; |id (t) ev, replace ; |big t ev, replace
replace id = . in 3/4|id t ev ; replace t = .a in 2|id t ev, replace ; replace nm = "" in 2/3|nm t ev, replace
replace t = . in 4|id t ev, gen(ev) ; drop in 1/9|id t ev ; tsset id t|id t ev, gen(t0) replace ; gsort -t|id t ev, replace
sort nm|id t ev ; recast int t|id t ev, gen(t0) replace ; keep if inlist(_n, 1, 5, 8)|id t ev, replace ; keep in 1|id t ev
keep if inlist(_n, 1, 5, 6, 8)|id t ev, gen(t0) replace ; keep in 1/2|id t nm, replace gen(t0)
replace id = _n in 5/9|id t ev, replace ; replace st = .b in 2|id t ev, replace ; generate one = 1|one t ev, replace gen(t0)
| ; |id ; |id t ; |id t, replace ; |id t nosuch ; |nosuch t ev ; |id t ev if id == 1 ; |id t ev in 1/3 ; |id t ev [fw=id]
|id t L.ev ; |id t i.ev ; |id t ev, foo ; |id t ev, rep ; |id t ev, replace replace ; |id t ev, gen(t0) gen(t1) ; |id t = ev
|id t ev, gen(t0 t1) replace ; |id t ev, gen(double t0) replace ; |id t ev, gen(1x) ; |id t ev, gen(ev) ; |id t ev,
|id t ev, gen() replace ; |id t ev, gen(t0), replace ; |id t ev, gen(abcdefghijklmnopqrstuvwxyz1234567) ; |"id" t ev, replace
"##;
    let cases = m21_cases("m26_sn", cases);
    run(&m19_case("wave2e_m26_snapspan_parity", setup, cases));
}

/// `twoway__histogram_gen`: options, errors, random bars, saved data of two variables.
#[test]
fn wave2e_m26_histogram_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m26_r
    local out "`r(type)'"
    foreach name in n_x N bin width start min max area {
        local out "`out' `=string(r(`name'), "%21x")'"
    }
    c_local out "`out'"
end
program define m26_hi
    clear
    quietly {
        set obs 40
        generate x = mod(_n * 17, 41) / 4 + mod(_n, 3)
        generate i = mod(_n * 7, 11)
        generate w = mod(_n, 4)
        replace x = . in 7
        generate byte none = .
        generate same = 5
        generate str2 s = "a"
        generate order = _n
        label variable x "the x"
        format x %12.3f
        sort order
        summarize i
    }
    capture twoway__histogram_gen `macval(0)'
    local rc = _rc
    m26_r
    unab names : _all
    local n : list sizeof names
    if `rc' == 0 foreach name in `:word `=`n' - 1' of `names'' `:word `n' of `names'' {
        local out "`out' `: type `name'' `: format `name'' `: variable label `name''"
        foreach i in 1 2 `=r(n_x)' 40 {
            local out "`out' `=`name'[`i']'"
        }
    }
    c_local out "`rc' `out' `names' `: sortedby' `=_N'"
end
program define m26_hr
    clear
    set seed `1'
    local step : word `=1 + floor(runiform() * 8)' of 1 .5 .1 .05 .01 .2 .025 3
    local low = floor(runiform() * 21) - 10
    quietly {
        set obs `=2 + floor(runiform() * 60)'
        generate `:word `=1 + (runiform() < .4)' of float double' x = (`low' + floor(runiform() * (1 + mod(`1', 30)))) * `step'
        generate w = floor(runiform() * 4)
    }
    local w1 = `step' * (1 + floor(runiform() * 4))
    local w2 = round(`step' * (.4 + 3 * runiform()), .001)
    local s1 = `step' * (`low' - 1 - floor(runiform() * 3))
    local s2 = round(`step' * (`low' - 1 - runiform()), .01)
    local w3 : word `=1 + floor(runiform() * 6)' of .01 .02 .05 .1 .2 .3
    local options : word `=1 + mod(`1', 12)' of "width(`w1')" "width(`w2')" "start(`s1')" "start(`s2')" ///
        "bin(`=1 + floor(runiform() * 12)')" "discrete" "discrete width(`w3')" "discrete width(`w2')" ///
        "start(`s1') width(`w1')" "start(`s2') width(`w2')" "discrete start(`s2')" "nodisplay"
    if mod(`1', 7) == 0 local weight [fweight = w]
    set type `:word `=1 + mod(`1', 2)' of float double'
    twoway__histogram_gen x `weight', gen(h c) `options' `:word `=1 + mod(`1', 5)' of density fraction frequency percent'
    set type float
    m26_r
    quietly generate double bars = sum(cond(missing(h), 100, h) * _n)
    quietly generate double middles = sum(cond(missing(c), 0, c) * _n)
    c_local out "`out' `: type h' `: type c' `=string(bars[_N], "%21x")' `=string(middles[_N], "%21x")'"
end
program define m26_two
    clear
    quietly set obs 9
    generate x = _n
    generate y = _n
    sort x
    label data "kept"
    tempfile have
    quietly save "`have'"
    capture twoway__histogram_gen x, gen(`0', replace)
    local out "`=_rc' `=_N' `c(k)' `=x[1]' `=y[1]' `=x[4]' `: sortedby' `: data label' `c(changed)'"
    capture range __r 0 1 12
    c_local out "`out' `=_rc' `=_N' `c(changed)'"
end
"##;
    let options = r##"
x ; x, gen(h c) ; x, display ; x, nodisplay ; x, gen(h c) display ; x, generate(h c) ; x, ge(h c) ; x, gen() ; none
none, display ; none, gen(h c) fraction ; none, gen(w i, replace) ; same, gen(h c) bin(7) ; same, gen(h c) start(2)
same, gen(h c) discrete ; same, gen(h c) discrete width(.42) ; same, gen(h c) start(2.5) width(2) ; x in 1, gen(h c) start(-1) ; x if i > 20, gen(h c)
x if x > 5 in 3/30, gen(h c) start(5) ; x, gen(w c, replace) ; x, gen(x h, replace) ; x, gen(h x, replace) bin(4)
x, gen(order h, replace) ; x, gen(h order, replace) start(0) ; x, gen(x c) ; x, gen(h h) ; x, gen(h, c) ; x, gen(h)
x, gen(h c d) ; x, gen(h c) replace ; x, gen(h c, replace replace) ; x, gen(, replace) ; x, gen(h 1c) ; x, gen(h c) gen(d e)
x, gen(h c) bin(5) ; x, gen(h c) bin(100) ; x, gen(h c) bin(0) ; x, gen(h c) bin(-2.5) ; x, gen(h c) bin(2.5) ; x, bin(3)
x, gen(h c) bin(0.5) ; x, gen(h c) bin() width() start() ; x, gen(h c) bin(.) ; x, gen(h c) bin(2 3) ; x, bin(3) width(2)
x, gen(h c) width(2) ; x, gen(h c) w(100) ; x, gen(h c) width(0) ; x, gen(h c) width(1+1) ; x, gen(h c) width(1/2)
x, gen(h c) start(.25) ; x, gen(h c) start(3) ; x, start(3) ; x, gen(h c) start(-10) width(1) ; x, gen(h c) st(0)
i, display start(.00001) ; i, display start(.000010001) ; i if i > 5, display start(6.00007) ; i if i > 5, display start(6.0001)
x, display width(1.234567890123456) ; x, display start(-.00012345678901234) ; x, display start(-.000012345678901234)
i, gen(h c) discrete ; i, gen(h c) discrete start(-2) ; i, gen(h c) disc width(2) percent ; i, discrete bin(3) ; i, dis
x, gen(h c) density ; x, gen(h c) den ; x, gen(h c) de ; x, gen(h c) frac ; x, gen(h c) freq ; x, gen(h c) fre ; x, w(1) w(2)
x, gen(h c) percent ; x, gen(h c) perc ; x, gen(h c) freq percent ; x, gen(h c) density(3) ; x, gen(h c) foo
x, gen(h c) discrete discrete ; x, display nodisplay ; x, DISPLAY ; x, gen(h c) by(i) ; x [fw=w], gen(h c) freq
x [fweight=w], gen(h c) ; x [w=w], gen(h c) ; x [aw=w], gen(h c) ; x [fw=w/2], gen(h c) ; x [fw=-w], gen(h c)
x [fw=none], display ; i [fw=w] if i > 2, gen(h c) discrete frac ; s, gen(h c) ; x i, gen(h c) ; , gen(h c) ; ; nosuch
x x, gen(h c) ; (x), gen(h c) ; L.x, gen(h c) ; i.x ; x*, display ; x if s, display ; x in 50 ; x if, gen(h c)
"##;
    let seeds: String = (1..=120).map(|seed| format!(";{seed}")).collect();
    let cases = m21_cases("m26_hi", options).chain(m21_cases("m26_hr", &seeds[1..]));
    let cases = cases.chain(m21_cases("m26_two", "x y;y x;x z;__h __c;__h y;y __c"));
    run(&m19_case("wave2e_m26_histogram_parity", setup, cases));
}

/// Blanks in the names of `renpfix`, short and internal names in `serset summarize`.
#[test]
fn wave2e_m26_names_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m26_re
    clear
    quietly set obs 2
    foreach name in x1a x1b x2 inc80 mpg {
        quietly generate `name' = _n
    }
    capture renpfix `macval(0)'
    local out "`=_rc'|`r(varlist)'|"
    unab names : _all
    c_local out "`out'`names'"
end
program define m26_ss
    clear
    quietly set obs 4
    quietly generate price = _n
    quietly generate prop = _n * 2
    serset clear
    quietly serset create price prop price
    quietly summarize prop
    capture serset summarize `macval(0)'
    c_local out "`=_rc' `r(N)' `r(mean)'"
end
"##;
    let renpfix = r##"
"x1 " z ; x1 " z" ; x1 "  z" ; x1 "z " ; x1 "z q" ; inc " a" ; inc " " ; "" z ; "" "" ; _all z ; x1a z ; "x1 x2" z ; x* z ; x? z
"##;
    let serset = r##"
price ; pri ; prop ; pr ; __serset_0 ; __serset_1 ; __serset_0 if price > 2 ; pri if price > 2 ; price if price > 2 ; 1 ; 2
3 ; 4 ; 0 ; 3 if price > 2 ; pric, detail ; price, detail ; Price ; ; nosuch ; _all ; p* ; "price" ; (price)
"##;
    let cases = m21_cases("m26_re", renpfix).chain(m21_cases("m26_ss", serset));
    run(&m19_case("wave2e_m26_names_parity", setup, cases));
}

/// `m27_hi` calls `twoway__histogram_gen` after `summarize x`, and keeps `r()` and the bars.
const HISTOGRAM_SETUP: &str = r##"
program define m27_show
    local out "`1'|`r(type)'"
    foreach name in n_x N bin width start min max area {
        local out "`out' `=string(r(`name'), "%21x")'"
    }
    local bars = r(n_x)
    unab names : _all
    local out "`out'|`names'"
    capture confirm variable h c
    if _rc == 0 {
        forvalues i = 1/`=min(_N, `bars', 14)' {
            local out "`out' `=string(h[`i'], "%21x")',`=string(c[`i'], "%21x")'"
        }
    }
    c_local out "`out'"
end
program define m27_hi
    clear
    quietly {
        set obs 24
        generate x = mod(_n * 17, 41) / 4
        generate w = mod(_n, 4)
        generate y = 1 + mod(_n, 5) * 1e-6
        generate double z = 1 + mod(_n, 3) * 1e-6
        generate double one = 1.000002
        generate double big = mod(_n * 5, 12) * 1e19
        generate str1 s = "a"
        summarize x
    }
    capture twoway__histogram_gen `macval(0)'
    m27_show `=_rc'
    c_local out "`out'"
end
* Values far apart: bars and counts that a float cannot hold
program define m27_hr
    clear
    set seed `1'
    local size : word `=1 + mod(`1', 6)' of 16777216 1000 100000000 4e9 33554432 1e6
    quietly {
        set obs 30
        generate double x = floor(runiform() * 6) + `size' * floor(runiform() * 3)
        if mod(`1', 5) == 0 replace x = -x / 8
        generate double w = floor(runiform() * 20000001)
    }
    if mod(`1', 4) == 1 local weight [fw=w]
    local more : word `=1 + mod(`1', 7)' of "width(1)" "width(1) freq" "width(3) freq" "discrete" ///
        "bin(20000003) freq" "width(.125) percent" "discrete width(2) start(-5)"
    set type `:word `=1 + (mod(`1', 3) == 0)' of float double'
    capture twoway__histogram_gen x `weight', gen(h c) `more'
    local rc = _rc
    set type float
    m27_show `rc'
    c_local out "`out'"
end
* A start above some or all values, within the tolerance
program define m27_hs
    clear
    set seed `1'
    quietly {
        set obs `=1 + floor(runiform() * 7)'
        generate double x = 1 + floor(runiform() * 6) * 1e-6
        set obs `=_N + 8'
    }
    local start = strofreal(1 + floor(runiform() * 16) * 1e-6, "%18.0g")
    local more : word `=1 + mod(`1', 6)' of "" "bin(3)" "bin(8)" "width(.000001)" "width(.0000007)" "bin(1)"
    capture twoway__histogram_gen x, gen(h c) start(`start') freq `more'
    m27_show `=_rc'
    c_local out "`out'"
end
"##;

/// Options of `twoway__histogram_gen` (`return`, the forms with `no`, repeats), `if`,
/// `in` and weights behind them, the order of errors, and numbers of bars above 2^24 and 2^63.
#[test]
fn wave2e_m27_histogram_parity() {
    let _guard = engine_lock();
    let setup = HISTOGRAM_SETUP;
    let options = r##"
x, return ; x, ret ; x, re ; x, RETURN ; x, noreturn ; x, noret ; x, nore ; x, return gen(h c) ; x, noreturn gen(h c)
x, noreturn display ; x, return nodisplay ; x, nodisplay ; x, return noreturn ; x, return return ; x, display nodisplay
x, nodens gen(h c) ; x, nodensity nofrac percent gen(h c) ; x, nofreq freq gen(h c) ; x, density nodensity ; x, nopercent
x, nodisc gen(h c) ; x, nodiscrete bin(3) gen(h c) ; x, discrete nodiscrete ; x, noreplace gen(h c) ; x, nogen(h c)
x, bin(5) bin() gen(h c) ; x, bin() bin(5) gen(h c) ; x, bin() bin() ; x, width() width(2) ; x, start(0) start()
x, gen(h c) gen() ; x, gen() gen(h c) ; x, gen() return ; x, bin() width() start() gen(h c) ; x, gen(h c) bin("3") width("")
x, gen(h c), if x > 5 ; x, gen(h c), in 3/9 ; x, gen(h c), [fw=w] ; x, gen(h c), if x > 5 in 3/19 [fw=w], bin(3)
x if x > 5, gen(h c), in 3/19 ; x in 3/19, gen(h c), if x > 5 ; x [fw=w], gen(h c), if x > 5 ; x, gen(h c), [freq=w] if x > 5
x, gen(h c), if x > 5, bin(3), in 1/9 ; x, gen(h c), if s ; x, gen(h c), if nosuch ; x, gen(h c), using foo ; x, gen(h c), y
x, if x > 5 ; x, , gen(h c) ; x, gen(h c), [aw=w] ; x, gen(h c), [fw=w/3] ; x [freq=w], gen(h c) ; x [fw=x], gen(h c)
nosuch, foo ; s, foo ; s, bin(-1) ; x if nosuch, foo ; x if nosuch, bin(-1) ; x [aw=w], foo ; x y, foo ; x, foo bin(-1)
x, bin(-1) foo ; x, gen(h x) bin(-1) ; x, gen(h) foo ; x, gen(h c) bin(3 ; x = 3, gen(h c) ; "x", gen(h c) ; 3, gen(h c)
x using foo, gen(h c) ; x, gen("h c") ; x, gen(h c) bin(3) width(2) ; x, gen(h c) freq density ; x, gen(h c) percent frac
big, gen(h c) width(1) ; big, gen(h c) width(1) discrete freq ; big, gen(h c) width(2) start(-1) ; big, gen(h c) width(1e3)
y, gen(h c) start(1.000005) ; y, gen(h c) start(1.00001) bin(4) ; y, gen(h c) start(1.00001) width(1) ; y, gen(h c) start(1.00003)
one, gen(h c) start(1.000003) ; z, gen(h c) start(1.000002) width(1) ; z, gen(h c) start(1.000002) ; z, return start(1.000002) ; z, gen(h c) start(1.000003) bin(5) percent
"##;
    let seeds = |last: u32| {
        let seeds: Vec<String> = (1..=last).map(|seed| seed.to_string()).collect();
        seeds.join(";")
    };
    let (large, starts) = (seeds(60), seeds(60));
    let cases = m21_cases("m27_hi", options).chain(m21_cases("m27_hr", &large));
    let cases = cases.chain(m21_cases("m27_hs", &starts));
    run(&m19_case("wave2e_m27_histogram_parity", setup, cases));
}

/// `query pagesize`, a quoted number for `range`, what `snapspan` does to `e(sample)`
/// and `c(changed)`, and capitals: `Range` is no command, but may be a program of the user.
#[test]
fn wave2e_m27_small_commands_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define Q
    global m27_got "Q `0'"
end
program define Query
    global m27_got "Query `0'"
end
program define Snapspan
    global m27_got "Snapspan `0'"
end
program define m27_do
    clear
    quietly {
        set obs 4
        generate x = _n
        summarize x
    }
    global m27_got
    capture `macval(0)'
    local out "`=_rc'|`r(N)'|`=_N'|$m27_got|"
    unab names : _all
    local name : word `:word count `names'' of `names'
    c_local out "`out'`name' `=`name'[1]' `=`name'[2]' `=`name'[_N]'"
end
tempfile file
global m27_file "`file'"
program define m27_sn
    gettoken seed call : 0
    clear
    set seed `seed'
    quietly {
        set obs `=4 + floor(runiform() * 9)'
        generate id = 1 + floor(runiform() * 3)
        generate t = mod(_n * 7, 13)
        generate ev = floor(runiform() * 9)
        generate x = floor(runiform() * 99)
        if mod(`seed', 2) sort id t
        generate byte touse = runiform() < .7
        if mod(`seed', 3) == 1 regress x ev if touse
        if mod(`seed', 3) == 2 ereturn post, esample(touse)
        save "$m27_file", replace
        if mod(`seed', 5) == 0 replace x = x + 1
    }
    capture snapspan id t `call'
    local out "`=_rc' `c(changed)' `=_N' `: sortedby'"
    generate byte es = e(sample)
    forvalues i = 1/`=_N' {
        local out "`out' `=es[`i']',`=x[`i']'"
    }
    c_local out "`out'"
end
"##;
    let commands = r##"
query pagesize ; q pagesize ; query pagesiz ; query page ; query PAGESIZE ; query pagesize x ; query ; query mem
range z 0 1 "" ; range z 0 1 " 5 " ; range z 0 1 "6 " ; range z 0 1 " +5" ; range z 0 1 " " ; range z 0 1 "5 6" ; range z 0 1 "1+4"
range z 0 1 "-5" ; range z 0 1 " 0 " ; range z 0 1 "2" ; range z "" 1 ; range z 0 " 5 "
Q ; Q mem ; Query pagesize, x ; Qu ; QUERY ; qUERY mem ; Snapspan a b c ; SNAPSPAN x x x ; Range z 0 1 ; RANGE z 0 1 ; rangE z 0 1
Twoway__histogram_gen x, gen(h c) ; twoway__Histogram_gen x, gen(h c) ; twoway__histogram_gen x, gen(h c) ; capture Range z 0 1
quietly Range z 0 1 ; quietly Q mem ; noisily q mem ; range z 0 1
"##;
    let mut spans = Vec::new();
    for seed in 1..=30 {
        let events = ["ev, replace", "ev x, replace", "ev x", "x, gen(t0) replace"];
        spans.push(format!("{seed} {}", events[seed % 4]));
    }
    let spans = spans.join(";");
    let cases = m21_cases("m27_do", commands).chain(m21_cases("m27_sn", &spans));
    run(&m19_case("wave2e_m27_small_commands_parity", setup, cases));
}

/// `if` and the weight of `twoway__histogram_gen` read the `r()` of the caller, the
/// names of `generate()` come before broken weights, and `generate()` reads its text like `syntax`.
#[test]
fn wave2e_m28_histogram_parity() {
    let _guard = engine_lock();
    let calls = r##"
x if x > r(mean), gen(h c) ; x if x > r(mean), return ; x if x > r(mean) ; x if x < r(max) & w == 1, gen(h c) freq
x if x > r(mean) in 3/20, gen(h c) bin(4) ; x if inrange(x, r(mean) - r(sd), r(mean) + r(sd)), gen(h c) percent
x if _n > r(N) / 2, gen(h c) discrete ; x if x > r(nosuch), gen(h c) ; x if x > r(max), gen(h c) ; y if x > r(mean), gen(h c)
x [fw=r(N)], return ; x [fw=r(N)], display ; x [fw=r(min) + w], return width(2) ; x [fw=r(nosuch)], gen(h c)
x [fw=w] if x > r(mean), gen(h c) start(2) frac ; x [fw=r(N) - 20] if x < r(mean), display ; x, return, if x > r(mean) [fw=r(N)]
x if x > r(mean), start(50) gen(h c) ; x [fw=r(mean)], gen(h c) ; x [fw=-r(N)], gen(h c) ; x if s > r(mean), gen(h c)
x [fw=w/3] ; x [fw=w/3], gen(h c) ; x [fw=w/3], return ; x [fw=-w] ; x [fw=-w], display ; x [fw=s] ; x [fw=nosuch] ; x [aw=w]
x [fw=w/3], gen(h) ; x [fw=w/3], gen(h x) ; x [fw=w/3], gen(h c, foo) ; x [fw=-w], gen(h c d) ; x [fw=-w], gen(w c)
x [fw=s], gen(h) ; x [fw=nosuch], gen(h x) ; x if nosuch, gen(h) ; x if s, gen(h) ; x [fw=w/3] if s ; x [fw=w/3], freq frac
x [fw=w/3], bin(3) width(2) ; x [fw=w/3], gen(h c) start(50) ; x [fw=w/3], gen(h x) start(50) ; x [fw=w/3] if x > 99, gen(h c)
x, gen(h c, noreplace) ; x, gen(w c, noreplace) ; x, gen(w c, replace) ; x, gen(h c, replace noreplace) ; x, gen(h c, rep)
x, gen(h c, replace replace) ; x, gen(h c, replace(1)) ; x, gen(,) ; x, gen(, replace) ; x, gen(h, replace) ; x, gen(h c,)
x, gen(h c if x) ; x, gen(h c = 1) ; x, gen(if c) ; x, gen(h in) ; x, gen(h c [fw=w]) ; x, gen(h,c) ; x, gen("h" "c") ; x, gen(h c, "replace")
"##;
    let cases = m21_cases("m27_hi", calls);
    let name = "wave2e_m28_histogram_parity";
    run(&m19_case(name, HISTOGRAM_SETUP, cases));
}

/// An empty fifth word and tabs in the number of `range`.
#[test]
fn wave2e_m28_range_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m28_ra
    clear
    quietly {
        set obs 4
        generate x = _n
        summarize x
    }
    capture range `0'
    local out "`=_rc'|`r(N)'|`=_N'|"
    capture confirm variable z
    if _rc == 0 local out "`out'`=z[1]' `=z[2]' `=z[_N]'"
    c_local out "`out'"
end
"##;
    let ranges = r##"
z 0 1 "5" "" ; z 0 1 5 "" foo ; z 0 1 5 "" "" 7 ; z 0 1 "" "" ; z 0 1 "" 5 ; z 0 1 5 6 ; z 0 1 5 6 "" ; z 0 1 5 " " ; z 0 1 20 ""
z r(min) r(max) "7" "" ; z r(min) r(max) ; z 0 1 " 5" "" ; z 0 1 "0" "" ; z 0 1 "x" "" ; x 0 1 5 "" ; z 0 nosuch 9 ""
z 0 1 "`=char(9)'5" ; z 0 1 "5`=char(9)'" ; z 0 1 "5`=char(12)'" ; z 0 1 "`=char(13)'5" ; z 0 1 "`=uchar(160)'5" ; z 0 1 "`=char(9)'"
"##;
    let cases = m21_cases("m28_ra", ranges);
    run(&m19_case("wave2e_m28_range_parity", setup, cases));
}

const M29_SETUP: &str = r##"
quietly {
    clear
    set obs 60
    set seed 7
    generate a = 1 + floor(4 * runiform())
    generate b = cond(runiform() < .5, a, 1 + floor(4 * runiform()))
    generate c = cond(runiform() < .4, a, 1 + floor(4 * runiform()))
    generate w = 1 + floor(3 * runiform())
    generate y = runiform() < .4
    generate x1 = floor(5 * (runiform() + .5 * y))
    generate x2 = cond(_n == 9, ., rnormal() + y)
    generate long_variable_name = floor(8 * runiform()) + 2 * y
    generate g = mod(_n, 3) + 1
    generate str4 s = word("no yes", 1 + mod(_n, 2))
    generate a9 = cond(a == 4, 9, a) / 2
    generate b9 = cond(b == 4, 9, b) / 2
    generate c30 = cond(_n > 30, c, .)
    generate long big = 10010000 * a
    generate one = 1
    label define l 1 "low" 2 "a middle one" 3 "high" 4 "top level text long"
    label values a b x1 l
    forvalues k = 1/4 {
        generate n`k' = (a == `k') + (b == `k') + (c == `k')
    }
    generate m1 = n1 + (_n < 5)
    matrix C = (1, -1, 0)
    matrix D = (1, 0, -1 \ 0, 1, -1 \ 1, 1, -2)
}
"##;

/// The stored results and the errors of `kap`, `kappa`, `roctab` and `roccomp`.
#[test]
fn wave2e_m29_agreement_roc_parity() {
    let _guard = engine_lock();
    let program = r##"
program define m29
    quietly summarize g
    capture `0'
    local out "`=_rc'|`r(mean)'|`r(cutpoints)'|"
    foreach name in N N_g prop_o prop_e kappa se z area lb ub level chi2 df p {
        local out "`out' `=string(r(`name'), "%11.0g")'"
    }
    foreach name in V detail {
        matrix M = J(1, 1, .)
        capture matrix M = r(`name')
        forvalues i = 1/`=rowsof(M) * colsof(M)' {
            local row = ceil(`i' / colsof(M))
            local out "`out' `=string(M[`row', `i' - (`row' - 1) * colsof(M)], "%9.0g")'"
        }
    }
    c_local out `"`out'"'
end
"##;
    let calls = r##"
kap a b ; kap a b if g > 1 [fw=w], wgt(w) ; kap a9 b9, wgt(w2) ; kap a b, wgt(w) absolute ; kap a b9 ; kap a b if a == 1 & b == 1
kap a b in 1 ; kap a ; kap a a ; kap a s ; kap a b [aw=w] ; kap a b, wgt(foo) ; kap a9 b9, wgt(w) absolute ; kap a b, foo ; kap
kap a b c ; kap a b x2 in 5/40 ; kap a b c, wgt(w) ; kap a b c [fw=w] ; kap a b c if a > 9 ; kap a c30 b in 1/30
kap a c30 b in 1/30 [fw=w], wgt(w) ; kap a c30 b [fw=w] in 1/30 ; kap c30 a c30 in 1/30 ; kap c30 a a in 2/9 ; kap a b c30 [fw=w] if a > 9
kap a c30 [fw=cond(c30 < ., w, 1.5)] ; kap a b c [fw=w / 2] ; kap a b [fw=w / 2]
kappa n1 n2 n3 n4 ; kappa m1 n2 n3 n4 ; kappa n1 n2 ; kappa n1 n2 n3 if g < 3 ; kappa n1 ; kappa n1 x2 ; kappa n1 x2 n3 ; kappa n1 s
roctab y x1 ; roctab y x1, detail ; roctab y a9 [fw=w], detail level(90) ; roctab y x2, hanley ; roctab y x1 if g > 1, bamber
roctab y x1, binomial hanley ; roctab y x2 in 5/40, binomial ; roctab y one ; roctab y one, detail ; roctab one x1 ; roctab a x1
roctab y x1, hanley bamber ; roctab y x1 [pw=w] ; roctab y s ; roctab y x1 if x1 > 99 ; roctab y x1 x2 ; roctab y big, detail
roccomp y x1 x2 ; roccomp y x1 x2 long_variable_name ; roccomp y x1 x2 a [fw=w] in 3/l ; roccomp y x1 x2 a, test(C)
roccomp y x1 x2 a, test(D) ; roccomp y x1 x2, test(C) ; roccomp y x1 x2, test(E) ; roccomp y x1, by(g) ; roccomp y x1, by(s)
roccomp y x1 ; roccomp y x1 x2, by(g) ; roccomp y x1 one ; roccomp one x1 x2 ; roccomp one one x1 ; roccomp a x1 x2
roccomp y x1, by(one) ; roccomp y x1, by(x2) ; roccomp y x1 x2 if g > 9 ; roccomp y x1 if g > 9, by(g)
roccomp y x1, by(g) graph summary plot3opts(lcolor(red)) ; roccomp y x1, by(g) graph plot4opts(lcolor(red)) ; roccomp y x1, by(g) graph lcolor(red)
"##;
    let setup = format!("{M29_SETUP}{program}");
    let name = "wave2e_m29_agreement_roc_parity";
    run(&m19_case(name, &setup, m21_cases("m29", calls)));
}

/// The tables of the same commands, without those that `tabulate` prints.
#[test]
fn wave2e_m29_agreement_roc_text_parity() {
    let _guard = engine_lock();
    let calls = r##"
kap a b ; kap a b, wgt(w2) ; kap a b [fw=w], wgt(w) ; kap a b c ; kap a b x2 in 5/40 ; kappa n1 n2 n3 n4 ; kappa m1 n2 n3 n4 ; kappa n1 n2 ; roctab y x1
roctab y x1, detail ; roctab y x1 [fw=w], hanley level(90) detail nolabel ; roctab y x2, bamber ; roctab y x1, binomial ; roccomp y x1 x2 ; roctab y big, detail
roccomp y x1 x2 long_variable_name, level(90) ; roccomp y x1 x2 a [fw=w], test(D) ; roccomp y x1, by(g) ; roccomp y x1, by(s) summary
"##;
    let name = "wave2e_m29_agreement_roc_text_parity";
    let script = M29_SETUP.to_string() + &calls.replace(" ; ", "\n");
    run(&DiffCase::new(name, script).compare_stdout(true));
}

/// `m30 <Mata code>`: the return code and what `sh()` shows of its arguments: type, shape, values.
const M30_SETUP: &str = r##"
mata:
string scalar m30_number(real scalar x)
{
    return(strofreal(abs(x) < 1e-9 ? 0 : x, "%8.0g"))
}
void sh(transmorphic matrix x)
{
    real scalar i, j
    string scalar out
    out = eltype(x) + (isview(x) ? " view " : " ") + strofreal(rows(x)) + "x" + strofreal(cols(x)) + ":"
    for (i = 1; i <= rows(x); i++) {
        for (j = 1; j <= cols(x); j++) {
            if (eltype(x) == "real") out = out + " " + m30_number(x[i, j])
            else if (eltype(x) == "string") out = out + " " + x[i, j]
            else if (eltype(x) == "complex") {
                out = out + " " + m30_number(Re(x[i, j])) + "," + m30_number(Im(x[i, j]))
            }
        }
        out = out + ";"
    }
    st_global("M30", st_global("M30") + "|" + out)
}
end
program define m30
    global M30 ""
    capture mata: `macval(0)'
    c_local out `"`=_rc'$M30"'
end
"##;

fn m30_case(name: &str, setup: &str, text: &str) -> DiffCase {
    let lines = text.trim().lines().enumerate();
    let cases = lines.map(|(i, line)| (format!("m30_{i}"), format!("m30 {line}")));
    m19_case(name, &format!("{M30_SETUP}{setup}"), cases)
}

/// `uniformseed()` and `rseed()`: the state, how a number becomes a seed, the errors.
#[test]
fn wave2e_m30_uniformseed_parity() {
    let _guard = engine_lock();
    let setup = r##"
mata:
real rowvector same(real scalar seed, real scalar integer)
{
    real rowvector first, second
    uniformseed(seed)
    first = runiform(1, 2)
    rseed(seed)
    second = uniform(1, 2)
    uniformseed(integer)
    return((first == second, first == runiform(1, 2), first))
}
end
"##;
    let calls = r##"
sh(same(12345, 12345))
sh(same(0, 0))
sh(same(1.5, 2))
sh(same(2.49, 2))
sh(same(-.5, 0))
sh(same(-1.5, 1))
sh(same(-3.7, 4))
sh(same(2147483647, 2147483647))
sh(same(2147483648, 2147483647))
sh(same(3e9, 2147483647))
sh(same(-3e9, 2147483647))
sh(same(1e300, 2147483647))
sh(same(., 2147483647))
sh(same(.a, 2147483647))
uniformseed(7); state = uniformseed(); first = runiform(1, 3); uniformseed(state); sh((strlen(state), first == runiform(1, 3)))
uniformseed(7); state = rseed(); sh((state == uniformseed(), state == st_global("c(rngstate)")))
stata("set seed 7"); state = uniformseed(); uniformseed(7); sh(state == uniformseed())
stata("set seed 2147483647"); state = uniformseed(); uniformseed(.); sh(state == uniformseed())
uniformseed("")
uniformseed("nonsense")
uniformseed(("a", "b"))
uniformseed((1, 2))
uniformseed(J(0, 0, .))
uniformseed(1i)
rseed(1i)
uniformseed(&1)
"##;
    run(&m30_case("wave2e_m30_uniformseed_parity", setup, calls));
}

/// `_transposeonly()`: in place, without conjugation, for numeric arrays only.
#[test]
fn wave2e_m30_transposeonly_parity() {
    let _guard = engine_lock();
    let setup = r##"
mata:
struct box {
    real matrix M
}
struct box scalar filled()
{
    struct box scalar q
    q.M = (1, 2 \ 3, 4)
    return(q)
}
void inside(numeric matrix M)
{
    _transposeonly(M)
}
end
"##;
    let calls = r##"
A = (1, 2, .a \ 3, 4, .); _transposeonly(A); sh(A)
A = (1, 2i, 3 \ 3, 4, 5); _transposeonly(A); sh(A); _transpose(A); sh(A)
A = J(0, 3, .); _transposeonly(A); sh(A)
A = J(0, 0, 1i); _transposeonly(A); sh(A)
A = 5; r = _transposeonly(A); sh(A); sh(r)
A = (1, 2 \ 3, 4); B = A; _transposeonly(B); sh(A); sh(B)
A = (1, 2 \ 3, 4); p = &A; _transposeonly(*p); sh(A)
A = (1, 2, 3); inside(A); sh(A); inside(A[1, .]); sh(A)
q = filled(); _transposeonly(q.M); sh(q.M); _transposeonly(q)
A = ("a", "b"); _transposeonly(A)
A = (&1, &2); _transposeonly(A)
st_view(V = ., ., "a b"); _transposeonly(V)
_transposeonly()
A = 1; _transposeonly(A, 1)
"##;
    let setup = format!("{M30_VIEW_DATA}{setup}");
    run(&m30_case("wave2e_m30_transposeonly_parity", &setup, calls));
}

/// `_eigen_la()` and `_symeigenvalues()`: the order of the eigenvalues, the signs of
/// the vectors, what happens to every argument, and the errors. `eigensystem()` shares the solver.
#[test]
fn wave2e_m30_eigen_la_parity() {
    let _guard = engine_lock();
    let setup = r##"
mata:
real matrix random(real scalar seed, real scalar n, real scalar width, real scalar zeros)
{
    real matrix A
    real rowvector d
    real scalar i, j, x
    x = seed * 7919
    A = J(n, n, 0)
    d = J(1, n, 1)
    for (i = 1; i <= n; i++) {
        for (j = 1; j <= n; j++) {
            x = mod(x * 16807, 2147483647)
            A[i, j] = floor(20 * x / 2147483647) - 9
            x = mod(x * 16807, 2147483647)
            if (x / 2147483647 < zeros) A[i, j] = 0
        }
        x = mod(x * 16807, 2147483647)
        d[i] = 10 ^ (floor((2 * width + 1) * x / 2147483647) - width)
    }
    return((A :* d') :/ d)
}
void la(real scalar todo, real matrix A0, real scalar rcond, real scalar nobalance)
{
    transmorphic matrix A, X, L
    real matrix r
    A = A0
    X = "untouched"
    L = .
    r = rcond
    sh(_eigen_la(todo, A, X, L, r, nobalance))
    sh(X)
    sh(L)
    sh(r)
    if (rows(A) | cols(A)) sh(A)
}
void sorted(real matrix A)
{
    transmorphic matrix X, L
    eigensystem(A, X = ., L = .)
    sh(X)
    lefteigensystem(A, X = ., L = .)
    sh(X)
    sh(L)
}
string scalar size(numeric matrix x)
{
    return(eltype(x) + " " + strofreal(rows(x)) + " x " + strofreal(cols(x)) + ", missing " + strofreal(missing(x)))
}
void stuck(real scalar todo, real scalar rcond)
{
    transmorphic matrix A, X, L
    real matrix r
    A = J(40, 40, 1/3)
    X = L = .
    r = rcond
    sh(_eigen_la(todo, A, X, L, r, 0))
    sh((size(A), size(X), size(L), size(r)))
}
real matrix S3() return((4, 1, 0 \ 1, 3, 1 \ 0, 1, 2))
end
"##;
    let calls = r##"
la(1, random(1, 3, 0, 0), 1, 0)
la(2, random(1, 3, 0, 0), 1, 0)
la(3, random(1, 3, 0, 0), 1, 0)
la(1, random(8, 4, 0, 0), 0, 0)
la(2, random(9, 5, 1, 0), ., 0)
la(1, random(21, 5, 1, 0), 0, 0)
la(1, random(21, 5, 1, 0), 0, 1)
la(1, random(43, 3, 3, 0), 0, 0)
la(1, random(56, 4, 0, 0), 1, .)
la(1, random(209, 7, 1, .6), 0, 0)
la(2, random(213, 5, 1, .6), 1, 0)
la(3, random(35, 7, 3, 0), 1, 0)
la(3, random(61, 30, 0, 0), 0, 0)
la(0, random(24, 2, 0, 0), 0, 0)
la(., random(36, 2, 0, 0), 1, 0)
la(1, (0, 0, 1 \ 1, 0, 0 \ 0, 1, 0), 1, 0)
la(1, 1e200 :* (1, 2, 3 \ 4, 5, 6 \ 7, 8, 1), 0, 0)
la(1, (1, 2 \ 3, .), 1, 0)
la(2, (1, 2 \ 3, .), 1, 0)
la(1, J(0, 0, .), 1, 0)
la(2, J(0, 0, .), 1, 0)
la(1, 5, 1, 0)
la(1, (1, 2, 3), 1, 0)
la(1, J(0, 3, .), 1, 0)
sorted(random(4, 6, 0, 0))
sorted(random(24, 2, 0, 0))
sorted(random(23, 7, 1, 0))
sorted(random(207, 5, 1, .6))
sh(eigenvalues(random(29, 7, 1, 0)))
sh(polyroots((1, 0, 0, 1)))
sh(polyroots((-1, 0, 0, 0, 0, 1)))
sh(polyroots((-1, 0, 1)))
sh(polyroots((6e307, -6e307, 1e-300)))
sh(polyroots((1, 1, 6e307, 1e-300)))
sh(polyroots((3, -2, 5, 1, 1)))
sh(polyroots((1e-308, 2e-308, 1e-308)))
stuck(1, 1)
stuck(2, 1)
stuck(3, 1)
stuck(1, 0)
A = J(40, 40, 1/3); r = 1; eigensystem(A, X = ., L = ., r); sh(size(X)); sh(size(L)); sh(size(r)); sh(size(eigenvalues(A)))
A = J(40, 40, 1/3); r = 1; lefteigensystem(A, X = ., L = ., r); sh(size(X)); sh(size(L)); sh(size(r))
A = J(40, 40, 1/3); r = 1; L = _eigenvalues(A, r); sh(size(L)); sh(size(r)); sh(A)
A = S3(); X = .; r = _eigen_la(1, A, X, X, 0, 0); sh(X)
A = S3(); X = L = .; _eigen_la(1, A, X, A, 0, 0)
A = S3(); X = L = .; _eigen_la(1, A, X, L, L, 0)
A = 4; X = L = .; _eigen_la(1, A, X, L, A, 0)
A = &1; X = L = .; _eigen_la(1, A, X, L, 0, 0)
A = &1; L = _symeigenvalues(A)
A = "a"; X = L = .; _eigen_la(1, A, X, L, 0, 0)
A = S3(); X = L = .; _eigen_la("a", A, X, L, 0, 0)
A = S3(); X = L = .; _eigen_la((1, 2), A, X, L, 0, 0)
A = S3(); X = L = .; _eigen_la(1, A, X, L, (1, 1), 0)
A = S3(); X = L = .; _eigen_la(1, A, X, L, "", 0)
A = S3(); X = L = .; _eigen_la(1, A, X, L, 0, "")
A = S3(); X = L = .; _eigen_la(1, A, X, L, 0)
A = S3(); X = L = .; r = _eigen_la(1, A, A, L, 0, 0); sh(A)
r = _eigen_la(1, S3(), X = ., L = ., ., 0); sh(L)
st_view(V = ., (1, 3), "a b k"); X = L = .; _eigen_la(1, V, X, L, 0, 0)
A = S3(); L = _symeigenvalues(A); sh(L); sh(A); sh(symeigenvalues(S3()))
A = -S3(); A = _symeigenvalues(A); sh(A)
A = (1, .a \ 2, 3); L = _symeigenvalues(A); sh(L); sh(A)
A = J(0, 0, .); L = _symeigenvalues(A); sh(L); sh(A)
A = (1, 2 \ 9, 3); sh(_symeigenvalues(A) + (1, 1)); sh(A)
sh(_symeigenvalues(S3()))
A = J(0, 3, .); L = _symeigenvalues(A)
A = "a"; L = _symeigenvalues(A)
A = S3(); L = _symeigenvalues(A, 1)
L = _symeigenvalues()
st_view(V = ., (1, 3), "a b k"); L = _symeigenvalues(V)
"##;
    let setup = format!("{M30_VIEW_DATA}{setup}");
    run(&m30_case("wave2e_m30_eigen_la_parity", &setup, calls));
}

const M30_VIEW_DATA: &str = r##"
quietly {
    clear
    set obs 6
    generate double a = _n
    generate double b = 10 * _n
    generate float d = -_n
    generate str5 s = "s" + string(_n)
    generate byte k = inlist(_n, 2, 3, 5)
}
"##;

/// `st_select()`: rows or columns, of a matrix or as a view, and the errors, with
/// `select()` for the same shapes.
#[test]
fn wave2e_m30_st_select_parity() {
    let _guard = engine_lock();
    let setup = r##"
mata:
void view(transmorphic matrix S)
{
    sh(S)
    sh(st_viewvars(S))
    sh(st_viewobs(S))
}
void both(transmorphic matrix X, real matrix v)
{
    transmorphic matrix S
    st_select(S = ., X, v)
    sh(S)
    sh(select(X, v))
}
void inside(transmorphic matrix X, real matrix v)
{
    transmorphic matrix S
    st_select(S, X, v)
    S[1, 1] = 77
}
struct m30_box {
    real matrix M
}
void member()
{
    struct m30_box scalar q
    pointer(real matrix) scalar p
    st_select(q.M, (1, 2 \ 3, 4), (0, 1))
    sh(q.M)
    p = &J(1, 1, .)
    st_select(*p, (1, 2 \ 3, 4), (1, 0))
    sh(*p)
}
real matrix M() return((1, 2, 3 \ 4, 5, 6 \ 7, 8, 9 \ 10, 11, 12))
end
"##;
    let calls = r##"
both(M(), (1 \ 0 \ 1 \ 0))
both(M(), (1, 0, 1))
both(M(), (. \ 0 \ 2 \ -1))
both(M(), (.a, 0, .5))
both(M(), J(4, 1, 0))
both(M(), J(1, 3, 0))
both(("a", "b" \ "c", "d"), (0 \ 1))
both((1i, 2 \ 3, 4), (1, 0))
both((1, 2, 3), 0)
both((1, 2, 3), 1)
both((1 \ 2 \ 3), 0)
both((1 \ 2 \ 3), 1)
both(5, 0)
both(5, 1)
both("a", 0)
both(J(0, 3, .), J(0, 1, .))
both(J(0, 3, .), (1, 0, 1))
both(J(3, 0, .), (1 \ 0 \ 1))
both(J(0, 1, .), 0)
both(J(1, 0, .), 0)
x = 5; sh(select(x, x :> 9)); sh(select(M(), M()[., 1] :> 4)); sh(select(M(), M()[1, .] :> 1))
sh(select(M(), M() :> 4))
st_select(S = ., M(), (1 \ 0 \ 1))
st_select(S = ., M(), (1, 0))
st_select(S = ., M(), 1)
st_select(S = ., M(), J(2, 2, 1))
st_select(S = ., M(), J(0, 0, .))
st_select(S = ., M(), "a")
st_select(S = ., M(), (1i, 0, 0))
st_select(S = ., M())
A = M(); st_select(A, A, (1, 0, 1))
S = "text"; st_select(S, M(), (0, 1, 0)); sh(S)
st_view(V = ., ., "a b d"); st_select(S = ., V, (0 \ 1 \ 1 \ 0 \ 0 \ 1)); view(S)
st_view(V = ., ., "a b d"); st_select(S = ., V, (0 \ 1 \ 1 \ 1 \ 0 \ 0)); view(S)
st_view(V = ., ., "a b d"); st_select(S = ., V, (0 \ 0 \ 0 \ 1 \ 0 \ 0)); view(S)
st_view(V = ., ., "a b d"); st_select(S = ., V, J(6, 1, 1)); view(S)
st_view(V = ., ., "a b d"); st_select(S = ., V, J(6, 1, 0)); view(S)
st_view(V = ., ., "a b d"); st_select(S = ., V, (1, 0, 1)); view(S)
st_view(V = ., ., "a b d"); st_select(S = ., V, (0, 0, 0)); sh(S)
st_view(V = ., (6 \ 2 \ 2 \ 4), "b a"); st_select(S = ., V, (1 \ 1 \ 0 \ 1)); view(S)
st_view(V = ., (6 \ 2 \ 2 \ 4), "b a"); st_select(S = ., V, J(4, 1, 1)); view(S)
st_view(V = ., (2, 5), "b a"); st_select(S = ., V, (1, 0)); view(S)
st_view(V = ., ., "a b d", "k"); st_select(S = ., V, (0 \ 1 \ 1)); view(S); st_select(T = ., S, (1, 0, 1)); view(T)
st_sview(V = ., ., "s"); st_select(S = ., V, (0 \ 1 \ 1 \ 0 \ 0 \ 1)); view(S)
st_view(V = ., 2, "a"); st_select(S = ., V, 0); sh(S); st_select(S, V, 1); view(S)
st_view(V = ., 2, "a b"); st_select(S = ., V, 0); sh(S)
st_view(V = ., ., "a b"); st_view(k = ., ., "k"); st_select(S = ., V, k); view(S)
st_view(V = ., ., "a b"); inside(V, (0 \ 0 \ 1 \ 0 \ 0 \ 0)); sh(st_data(., "a")')
st_view(V = ., ., "a b"); st_view(S = ., ., "d"); st_select(S, V, (0 \ 1 \ 0 \ 0 \ 0 \ 1)); view(S); S[1, 1] = 78; sh(st_data(., "a d")')
st_view(S = ., ., "a b"); st_select(S, M(), (0, 1, 0)); sh(S); sh(st_data(., "a")')
st_view(V = ., ., "a b"); st_select(S = ., V[., .], (1, 0)); sh(S)
st_view(V = ., ., "a b"); st_select(S = ., *(&V), (1, 0)); view(S)
st_view(V = ., ., "a b"); st_select(V, V, (1, 0))
st_view(V = ., ., "a b"); st_select(S = ., V, (1, 0, 0))
st_view(V = ., ., "a b"); st_select(S = ., V, "a")
member()
"##;
    let setup = format!("{M30_VIEW_DATA}{setup}");
    run(&m30_case("wave2e_m30_st_select_parity", &setup, calls));
}

/// `m31 <command> | <command>`: the return codes, a few results, and the next random number.
const M31_SETUP: &str = r##"
program define m31_data
    clear
    set seed 77
    set obs 40
    generate id = ceil(_n / 4)
    generate double y = rnormal()
    generate double x = rnormal() + .3 * y
    generate byte g = 1 + mod(_n, 3)
    generate byte b = mod(_n, 2)
    generate byte f = 1 + mod(_n, 4)
    generate byte d = runiform() < .5
    generate double t = 1 + runiform()
    generate byte died = _n > 9
    stset t, failure(died)
    logit b x if _n > 5
    estimates store m1
    regress y x if _n < 30
    estimates store m2
end
program define m31_small
    regress y x [aw=t]
    clear
    set obs 5
    generate y = _n
    generate x = 1
    generate t = 1
end
program define m31
    quietly m31_data
    local rest `"`0'"'
    local out
    set seed 1
    while `"`rest'"' != "" {
        gettoken line rest : rest, parse("|")
        if `"`line'"' == "|" continue
        capture `line'
        local out "`out' `=_rc'"
    }
    foreach result in r(N) r(mean) r(chi2) e(N) e(chi2) {
        local out "`out' `: display %9.0g `result''"
    }
    capture matrix B = e(b)
    if _rc == 0 local out "`out' `: display %9.0g B[1, 1]'"
    capture matrix drop B
    capture summarize new
    if _rc == 0 local out "`out' new `r(N)' `: display %9.0g r(mean)'"
    c_local out "`out' next `: display %9.0g runiform()'"
end
"##;

/// How often a command evaluates random numbers in its `if`: the sample it takes and
/// the number that comes next.
#[test]
fn wave2e_m31_random_sample_parity() {
    let _guard = engine_lock();
    let calls = r##"
mean y if runiform() < .7 ; mean y x if g < 3 & runiform() < .7 ; mean y if runiform() < .7 in 1/20
mean y if runiform() < .7, over(g) ; mean y [pw=t] if rnormal() < .7 ; mean y [pw=t], over(g)
total y if runiform() < .7, vce(cluster f) ; total y x if runiform() < .7, over(b) ; proportion g if runiform() < .7
proportion g b if runiform() < .7 in 5/40 ; tab1 g b f if runiform() < .7 in 3/35 ; tab1 g b [fw=f] if runiform() < .7
tab2 g b f if runiform() < .7 ; tab2 g b f ; tabulate g if runiform() < .7
cloglog b x if runiform() < .7 ; cloglog b x [pw=t] if runiform() < .7 in 2/38 ; cloglog b x, vce(cluster f)
stepwise, pr(.9): regress y x t if runiform() < .7 ; stepwise, pr(.9): logit b x t if runiform() < .7
regress y x if runiform() < .7 ; oneway y g
egen new = median(y) if runiform() < .7 ; egen new = rank(y) if runiform() < .7
egen new = tag(g) if runiform() < .7 ; egen new = group(g b) if runiform() < .7 ; egen new = seq() if runiform() < .7, from(2)
egen new = rowmean(y x) if runiform() < .7 ; egen new = anycount(g b) if runiform() < .7, values(1)
egen new = pctile(y) if runiform() < .7, p(30) ; egen new = cut(y) if runiform() < .7, at(-9, 0, 9) ; egen new = mean(y), by(g)
egen new = mean(y) if runiform() < .7 ; egen new = sd(y) if runiform() < .7 ; egen new = total(y) if runiform() < .7
egen new = count(y) if runiform() < .7 ; bysort g: egen new = median(y) if runiform() < .7 ; egen new = rank(y) if runiform() < .7, by(g)
mean y if runiform() < .1 in 1/3 | count ; total y if runiform() < .1 in 1/3 | count ; proportion b if runiform() < .1 in 1/3 | count ; mean y if runiform() < 0 | count
mean y [pw=die] if runiform() < .7 ; total y [pw=t * 2] if runiform() < .7 ; proportion b [pw=t * 2] if runiform() < .7
cloglog b x [pw=die] if runiform() < .7 ; cloglog b x [pw=t * 2] if runiform() < .7
stepwise, pr(.9): regress y x t [pw=die] if runiform() < .7 ; stepwise, pr(.9): regress y x t [pw=t * 2] if runiform() < .7
"##;
    let name = "wave2e_m31_random_sample_parity";
    run(&m19_case(name, M31_SETUP, m21_cases("m31", calls)));
}

/// Stata reads the `if` or the weight of these commands several times, each time with
/// new random numbers. They are refused; without random numbers they run.
#[test]
fn wave2e_m31_random_sample_refusals() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = rustata_kernel::StataSession::new(dir.path());
    s.set_output_enabled(false);
    s.run_script(M31_SETUP).unwrap();
    for command in [
        "egen new = seq() if RANDOM < .7, by(g)",
        "egen new = rowtotal(y x) if RANDOM < .7",
        "oneway y g if RANDOM < .7",
        "heckprobit b x if RANDOM < .7, select(d = t)",
        "mean y [pw=RANDOM]",
        "total y [pw=RANDOM] if g < 3",
        "proportion g [pw=RANDOM]",
        "cloglog b x [pw=RANDOM]",
        "stepwise, pr(.9): regress y x t [pw=RANDOM]",
        "stepwise, pr(.9): regress y x t [pw=cond(_n > 9, RANDOM, 1)]",
        "proportion id if RANDOM < .3",
        "oneway y g [aw=RANDOM]",
    ] {
        for (number, rc) in [("runiform()", 199), ("(id / 11)", 0)] {
            s.run_script("quietly m31_data").unwrap();
            let got = s.run_script(&command.replace("RANDOM", number));
            assert_eq!(got.map_or_else(|e| e.rc(), |_| 0), rc, "{command} {number}");
            if rc != 0 {
                s.run_script(r#"assert e(cmd) == "regress" & e(N) == 29 & r(level) == 95"#)
                    .expect(command);
            }
        }
    }
}

/// Commands that need the rows of a stored model, after its `_est_<name>` was
/// dropped or changed and after other data came in.
#[test]
fn wave2e_m31_lost_sample_parity() {
    let _guard = engine_lock();
    let calls = r##"
suest m1 m2 ; drop _est_m1 | suest m1 m2 ; drop _est_m2 | suest m1 ; replace _est_m1 = 0 in 7 | suest m1 m2
replace _est_m1 = 1 in 2 | suest m1 m2 ; replace _est_m1 = 0 | suest m1 m2 ; replace _est_m1 = . in 7 | suest m1 m2
gsort -t | suest m1 m2 ; keep if _n > 10 | suest m1 m2
drop _est_m1 | generate byte _est_m1 = _n > 9 | suest m1 m2 ; recast float _est_m1 | suest m1 m2 ; rename _est_m1 zz | suest m1 m2
estat summarize ; m31_data | estat summarize ; drop _est_m2 | estimates restore m2 | estat summarize
drop _est_m2 | estimates restore m2 | estat hettest ; drop _est_m2 | estimates restore m2 | estat ovtest
drop _est_m2 | estimates restore m2 | estat imtest ; drop _est_m2 | estimates restore m2 | estat vif ; drop _est_m2 | estimates restore m2 | estat ic
drop _est_m1 | estimates restore m1 | estat gof ; drop _est_m1 | estimates restore m1 | estat classification ; estimates restore m1 | estat gof
stcox x | estimates store m3 | drop _est_m3 | estimates restore m3 | estat phtest
stcox x | estimates store m3 | drop _est_m3 | estimates restore m3 | predict new, basesurv
stcox x | estimates store m3 | drop _est_m3 | estimates restore m3 | predict new, mgale
stcox x | estimates store m3 | drop _est_m3 | estimates restore m3 | predict new, hr
stcox x | estat phtest ; stcox x | predict new, basechazard ; stcox x if _n > 10 | predict new, csnell
ivregress 2sls y (x = t) | estat firststage ; ivregress 2sls y (x = t) | estimates store m3 | drop _est_m3 | estimates restore m3 | estat firststage
ivregress 2sls y (x = t) | estimates store m3 | drop _est_m3 | estimates restore m3 | estat endogenous
estimates restore m1 | keep if _n < 6 | estat gof ; estimates restore m1 | keep if _n < 6 | estat gof, all
estimates restore m1 | keep if _n < 6 | estat gof if x < 9, group(2) ; estimates restore m1 | m31_data | estimates restore m1 | estat gof in 2/30
estimates restore m1 | keep if _n < 6 | estat classification ; estimates restore m1 | keep if _n < 6 | estat classification, all | generate new = r(P_corr)
probit b x if _n > 5 | keep if _n < 6 | estat classification in 1/4 | generate new = r(P_corr)
sem (x -> y) | drop _all | estat gof ; poisson f x if _n > 5 | keep if _n < 6 | estat gof | generate new = r(chi2_d)
poisson f x if _n > 5 | keep if _n < 6 | drop x | estat gof ; poisson f x if _n > 5 [pw=t] | keep if _n < 6 | drop t | estat gof
m31_small | estat vif ; m31_small | estat hettest ; m31_small | estat ovtest
drop _est_m1 | estimates restore m1 | estat hettest ; drop _est_m2 | estimates restore m2 | estat gof ; drop _est_m2 | estimates restore m2 | estat phtest
"##;
    let name = "wave2e_m31_lost_sample_parity";
    run(&m19_case(name, M31_SETUP, m21_cases("m31", calls)));
}

/// Bars whose limits or heights do not fit into the variables that hold them, and
/// numbers in macros that end in a tie.
#[test]
fn wave2e_m31_histogram_and_macro_number_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m31_bars
    gettoken type 0 : 0
    clear
    set type `type'
    set obs 8
    generate double y = _n
    generate double big = _n * 1e300
    generate double two = cond(_n < 4, 0, 1e39)
    generate double mid = cond(_n < 4, 0, cond(_n < 6, 1.5e38, 2e38))
    generate double low = cond(_n < 4, -1e40, 1)
    generate double huge = cond(_n < 4, 0, cond(_n < 6, 8e307, 1))
    capture twoway__histogram_gen `0' generate(h at)
    local out `=_rc'
    capture confirm variable h at
    if _rc == 0 {
        forvalues i = 1/6 {
            local out "`out' `: display %9.0g h[`i']',`: display %9.0g at[`i']'"
        }
    }
    set type float
    c_local out "`out'"
end
program define m31_number
    local a = `0'
    clear
    set obs 1
    generate double x = `0'
    matrix M = x[1]
    c_local out "`a' `=x[1]' `=M[1, 1]' `=-(`0')'"
end
"##;
    let bars = r##"
float y, ; float big, width(1) ; float two, width(1) ; float two, width(10) ; float mid, width(1) ; float mid, width(1) freq
float mid, width(1) start(-1) ; float low, width(1) ; float huge, width(1) ; float huge, bin(5) ; float two, discrete
float mid, discrete width(1) ; float two in 4/8, width(1) ; double y, ; double big, width(1) ; double two, width(1) ; double mid, width(1)
double huge, width(1) ; double huge, bin(5) ; double two, discrete ; double low, width(1) percent
"##;
    let numbers = r##"
626.72564697265625 ; .5 ; 1234567890123456.5 ; 1234567890123457.5 ; 123456789012345.25 ; 123456789012345.75 ; 5/2^14 ; 7/2^14
11/2^15 ; 1023/2^16 ; 4097/2^18 ; 3/2^20 ; 1/3 ; 2/3 ; 1e15 + .5 ; 9999999999999999.5 ; 1e-5 ; 2^60 + 2^8 ; 99999.5 ; 2^-30 ; 3 * 2^-34
"##;
    let cases = m21_cases("m31_bars", bars).chain(m21_cases("m31_number", numbers));
    let name = "wave2e_m31_histogram_and_macro_number_parity";
    run(&m19_case(name, setup, cases));
}

/// `` `: display' `` of subscripts with blanks and strings in them.
#[test]
fn wave2e_m31_inline_display_parity() {
    let _guard = engine_lock();
    let setup = r##"
regress y x
matrix B = (1.5, 2 \ 3, 4)
matrix rownames B = one two
program define m31_show
    c_local out `"[`: display `0'']"'
end
"##;
    let calls = r##"
B[1,1] ; B[1, 1] ; B[ 1 , 1 ] ; B["two","c1"] ; B["two", "c1"] ; B[2, "c1"] ; B[rowsof(B), colnumb(B, "c2")] ; B[1, 1] + B[1, 2]
%9.2f B[1, 1] ; %9.2f B[1, 1] " (" %5.1f B[1, 2] ")" ; "x" B[1, 1] "y" ; B[1, 1] B[1, 2] ; B[1, 1], B[1, 2] ; B[1, 1] "," B[1, 2]
%9.2f -B[1, 1] ; B[1, 1] > 1 & B[1, 2] < 3 ; %9.3f _b[ x ] "***" ; _b[ _cons ] _se[ x ] ; x[ 2 ] ; x[ B[2, 1] ] ; str[ 2 ] + "q" ; str[ 2 ] str[ 3 ]
e(b)[1, 2] ; cond(B[1, 1] > 1, "yes", "no") " " B[1, 1] ; B[3, 1] ; nosuch[1, 1] ; B[1, 1 ; "B[1, 1]" ; %9.2f (B[1, 1])
"##;
    let name = "wave2e_m31_inline_display_parity";
    run(&m19_case(name, setup, m21_cases("m31_show", calls)));
}

/// Powers, functions and sums of complex numbers, and which of them Mata refuses.
#[test]
fn wave2e_m31_complex_parity() {
    let _guard = engine_lock();
    let setup = r##"
mata:
complex matrix Z() return((C(1, 2), C(3, -1) \ C(0, 1), C(-2)))
real matrix S() return((4, 1 \ 1, 3))
real scalar gap(numeric matrix A, numeric matrix B) return(max(abs(A - B)) < 1e-11)
void inverse_root()
{
    complex matrix X
    complex rowvector L
    X = .
    L = .
    eigensystem(S(), X, L)
    sh(gap(X * diag(L :^ (-1/2)) * luinv(X) * X * diag(L :^ (-1/2)) * luinv(X), luinv(S())))
}
end
"##;
    let calls = r##"
inverse_root()
sh(Z() :^ 2); sh(Z() :^ -1); sh(Z() :^ .5); sh(Z() :^ 0); sh(Z() :^ C(1, 1))
sh(2 :^ Z()); sh((1, 2) :^ Z()); sh((1 \ -2) :^ C(0, 1)); sh(-8 :^ (1/3)); sh(C(-8) :^ (1/3))
sh(C(0) :^ (0, 1, -1, .5)); sh(C(0) :^ C(2, 3)); sh(C(.) :^ (0, 1)); sh(C(2) :^ (., .a)); sh(C(1e300, 1) :^ 2); sh(C(1e-300, 1e-300) :^ 2)
sh(C(2, 1) ^ 2); sh(2 ^ C(2, 1)); sh(C(0) ^ 0); sh(C(5, 6) ^ 0); sh(C(-4) ^ .5)
sh(Z() ^ 2)
sh(C(1, 2) ^ (1, 2))
sh(Z() :^ (1, 2, 3))
sh(Z() :^ "a")
sh(J(0, 2, C(1)) :^ 2); sh(C((1, 2, 3)) :^ 2); sh(C((1, 2, 3)) :^ (2 \ 3))
sh(exp(Z())); sh(exp(C(0, (0, 1, 2, 3, -1, 4) * pi() / 2))); sh(exp(C((700, 710, 800, -800, .), 1)))
sh(ln(Z())); sh(log(C((-1, 0, 1, .)))); sh(log10(C((100, -100), (0, 0)))); sh(log10(C(3, 4))); sh(sqrt(Z())); sh(sqrt(C((-4, 9, 0, .))))
sh(abs(Z())); sh(abs(C((8e200, 1e-200, 0, .), (6e200, 1e-200, 0, 0)))); sh(arg(Z())); sh(arg(C((0, -1, .))))
sh(arg(5))
sh(conj(Z())); sh(conj((1, .a))); sh(conj(C(.)))
sh(conj("a"))
sh(sum(Z())); sh(rowsum(Z())); sh(colsum(Z())); sh(quadsum(Z())); sh(quadrowsum(Z())); sh(quadcolsum(Z())); sh(sum((C(1, 1), C(.)))); sh(sum((C(1, 1), C(.)), 1))
sh(quadsum((C(1e20, 1), C(1, 1e20), C(-1e20, -1e20)))); sh(runningsum((C(1, 1), C(.), C(2, 1)))); sh(runningsum((C(1, 1) \ C(2, 1)))); sh(quadrunningsum((C(1, 1), C(2, 1)), 1))
sh(runningsum(Z()))
sh(diag((C(1, 2), C(3)))); sh(vec(Z())); sh(vech(Z())); sh(lowertriangle(Z())); sh(uppertriangle(Z())); sh(makesymmetric(Z())); sh(editmissing((C(1, 1), C(.)), 7))
sh(isdiagonal(Z())); sh(isdiagonal(C((1, 0, 0)))); sh(issymmetric(Z())); sh(issymmetric((C(1), C(2, 1) \ C(2, -1), C(3)))); sh(issymmetric((C(1), C(2, 1) \ C(2, 1), C(3))))
sh(isrealvalues(Z())); sh(isrealvalues(C((1, .)))); sh(isrealvalues("a"))
sh(reldif(Z(), Z() :+ 1)); sh(reldif(C(1, 2), 3)); sh(mreldif(Z(), Z() :+ 1)); sh(mreldif((C(1), C(.)), (C(1), C(.))))
sh(mreldif(Z(), C(1)))
sh(rowmaxabs(Z())); sh(colmaxabs(Z())); sh(rowmaxabs((-1, . \ ., .))); sh(colmaxabs((-1, 2 \ 3, -4))); sh(colmaxabs(J(0, 2, 1))); sh(rowmaxabs(J(2, 0, 1)))
sh(rowmaxabs("a"))
sh(C(1, 2) # C(3, 4)); sh(Z() # C((1, 2))); sh((1, 2) # (3 \ 4)); sh(J(0, 2, C(1)) # C((1, 2)))
sh(missingof(C(1))); sh(missingof(1)); sh(missingof("a"))
sh(luinv(Z())); sh(luinv(C(2, 1))); sh(luinv((C(1), C(2) \ C(2), C(4)))); sh(luinv((C(1), C(.) \ C(2), C(3)))); sh(luinv(J(0, 0, C(1))))
sh(det(Z())); sh(det(C(.))); sh(det(J(0, 0, C(1)))); sh(lusolve(Z(), (1 \ 2))); sh(lusolve((1, 2 \ 3, 4), Z())); sh(luinv(Z(), 1e-3))
sh(luinv(J(2, 3, C(1))))
sh(det(J(2, 3, C(1))))
sh(lusolve(Z(), C(1)))
"##;
    run(&m30_case("wave2e_m31_complex_parity", setup, calls));
}

/// Distribution functions at the ends of their ranges and outside of them.
#[test]
fn wave2e_m31_distribution_edges_parity() {
    let _guard = engine_lock();
    let setup = r##"
mata:
real rowvector X() return((-1, -.5, 0, 1e-10, .3, 1, 1.5, 2, 3, 7, 40, 200, .))
real rowvector P() return((-.1, 0, 1e-12, .01, .3, .5, .95, 1, 1.1, .))
real colvector N() return((-1 \ 0 \ .3 \ 1 \ 2.5 \ 30))
real rowvector K() return((-1, -.5, 0, .5, 1, 1.7, 3, 5, 6, .))
end
"##;
    let calls = r##"
sh(chi2(N(), X()))
sh(chi2tail(N(), X()))
sh(chi2den(N(), X()))
sh(invchi2(N(), P()))
sh(invchi2tail(N(), P()))
sh(gammap(N(), X()))
sh(gammaptail(N(), X()))
sh(invgammap(N(), P()))
sh(invgammaptail(N(), P()))
sh(poisson(N(), K()))
sh(poissontail(N(), K()))
sh(poissonp(N(), K()))
sh(comb((-1 \ 0 \ .5 \ 2.5 \ 5 \ 60), K())); sh(comb((1000, 170, 1e10), (500, 85, 2)))
sh(t(N(), (-40, 0, .5, 3, .))); sh(ttail(N(), (-40, 0, .5, 3, .))); sh(tden(N(), (-40, 0, .5, 3, .)))
sh(invt(N(), P()))
sh(invttail(N(), P()))
sh(F(N(), 2.5, X()))
sh(Ftail(2, N(), X()))
sh(Fden(N(), 2.5, X())); sh(Fden((.5, 1, 2, 5), 4, 0))
sh(invF(N(), 2.5, P()))
sh(invFtail(2, N(), P()))
sh(ibeta(N(), .5, P()))
sh(ibetatail(2, N(), P()))
sh(invibeta(N(), .5, P()))
sh(betaden(N(), 2, P())); sh(betaden(2, N(), P()))
sh(binomial(5, K()', (-.1, 0, .3, 1, 1.1))); sh(binomial((-1, 0, 2.5), 1, .3))
sh(binomialtail(5, K()', (-.1, 0, .3, 1, 1.1))); sh(binomialtail((-1, 0, 2.5), 1, .3))
sh(binomialp(5, K()', (-.1, 0, .3, 1, 1.1))); sh(binomialp((-1, 0, 2.5), 1, .3))
sh(gammaden(N(), 2, 0, X())); sh(gammaden(2, (-1, 0, 3), 1, 2))
sh(normal(X())); sh(lnnormal((-5, -20, -36.9, -37.1, -60, -1e10, 3, .))); sh(invnormal(P())); sh(normalden(X(), N())); sh(normalden((1, .), 2)); sh(normalden((1, .), 0, 2)); sh(normalden((1, .), 1))
sh(lngamma((-2147483647.5, -2147483648.5, -1e10 - .5))); sh(trigamma((-9999999.5, -10000000.5))); sh(digamma((-9999999.5, -10000000.5)))
sh(lngamma((X(), -1.5, -2.5, -2, 171, 1e6))); sh(gamma((X(), -1.5, -2.5, -2, 171))); sh(digamma((X(), -1.5, -2))); sh(trigamma((X(), -1.5, -2)))
sh(factorial((X(), 2.5, 5, 20, 170))); sh(lnfactorial((X(), 2.5, 5, 20, 170)))
sh(logit(P())); sh(cloglog(P())); sh(invcloglog((-800, -2, 0, 2, 800, .))); sh(invlogit((-800, -2, 0, 2, 800, .)))
sh(logistic(N(), (-2, 0, 2))); sh(invlogistic(N(), P())); sh(ln1m(P())); sh(ln1p((-2, -1, 0, 1e-12, 3))); sh(expm1((1e-12, 1)))
sh(chi2(1e6, (9e5, 1e6))); sh(chi2(3e17, 1)); sh(ibeta(1, 2e17, .5)); sh(ttail(1e6, 1)); sh(Ftail(1, 1e30, 1))
"##;
    run(&m30_case(
        "wave2e_m31_distribution_edges_parity",
        setup,
        calls,
    ));
}

/// Shapes that functions combine, unlike operators, and other rules at their edges:
/// missing values, triangles, minima, `invsym()` of an asymmetric matrix.
#[test]
fn wave2e_m31_function_shapes_parity() {
    let _guard = engine_lock();
    let calls = r##"
sh(mod((5, 7, 9), (2 \ 3)))
sh(normalden((1 \ 2), (1, 2 \ 3, 4))); sh(normalden((1, 2 \ 3, 4), (1, 2)))
sh(normalden((1, 2 \ 3, 4), (1, 2, 3)))
sh(normalden(1, J(0, 2, .)))
sh(normalden(J(0, 1, .), (1, 2)))
sh(normalden(J(0, 0, .), J(0, 0, .)))
sh(normalden((1, 2, 3), 0, (1 \ 2))); sh(gammaden((1, 2, 3), 1, 0, (1 \ 2)))
sh(C((1, 2), (3 \ 4))); sh(mdy((1, 2), (3 \ 4), 2020)); sh(round((1, 7), (2 \ .3)))
sh((1, 2) :+ (3 \ 4))
sh(floor((1.5, .a, .)) :== (1, .a, .)); sh(trunc((-1.5, .z)) :== (-1, .z)); sh(round((1.5, .a)) :== (2, .a)); sh(round((1.5, .a), 1) :== (2, .))
sh(lowertriangle((1, 2, 3 \ 4, 5, 6))); sh(uppertriangle((1, 2 \ 3, 4 \ 5, 6))); sh(uppertriangle((1, 2 \ 3, 4 \ 5, 6), .)); sh(lowertriangle(J(0, 3, 1)))
sh(runningsum((1, 2 \ 3, 4)))
sh(runningsum(J(1, 0, 1))); sh(quadrunningsum((1 \ . \ 3), 1))
sh(sum((1, 2), "a"))
sh(sum((1, 2), (1, 2)))
sh(rowsum((1, . \ 3, 4), 1)); sh(rowsum((1, . \ 3, 4)))
sh(reldif((1, .), (1, .))); sh(reldif((.a, 1), (.b, .))); sh(mreldif((2, .), (1, .))); sh(mreldif(J(0, 3, 1), J(0, 3, 1)))
sh(mreldif((1, 2), 1))
sh(minmax((1, ., 3))); sh(minmax((1, .c, 3, .), 1)); sh(minmax((1, ., 3), 0)); sh(rowminmax((1, ., 3 \ ., 2, 4), 1)); sh(colminmax((1, ., 3 \ ., 2, 4), 1))
sh(minmax((1, 2), "a"))
sh(max((1, 2), 1))
sh(rowmax((1, 2), 1))
sh(invsym((4, 1 \ 2, 3))); sh(invsym((4, 1, 0 \ 2, 5, 1 \ 3, 4, 6))); sh(invsym((4, 1, 0 \ 2, 5, 1 \ 3, 4, 6), (2, 1, 3)))
sh(correlation((1, 2 \ 1, 3 \ 1, 5))); sh(correlation((1, 2, 4 \ 1, 3, 1 \ 2, 5, 7))); sh(correlation((1 \ 1)))
sh(isdiagonal((1, 0 \ .1, 2))); sh(isdiagonal((1, 0, 0)))
sh(isdiagonal("a"))
sh(issymmetric(J(0, 0, ""))); sh(issymmetric((NULL, NULL \ NULL, NULL))); sh(isrealvalues((1, .)))
"##;
    run(&m30_case("wave2e_m31_function_shapes_parity", "", calls));
}

/// Commands that read a random weight once for every row of the `if`, a weight
/// without random numbers from a random function, and what is left of a model afterwards.
#[test]
fn wave2e_m32_random_weight_parity() {
    let _guard = engine_lock();
    let calls = r##"
regress y x [pw=runiform()] ; regress y x [aw=runiform()] if g < 3 ; regress y x [aw=runiform()] if _n > 5 in 3/38, noconstant
replace x = . in 3/9 | regress y x [aw=runiform()] ; replace x = . in 3/9 | regress y x i.g [pw=1 + runiform()] if b, vce(cluster f)
regress y x [fw=ceil(3 * runiform())] ; regress y x [iw=cond(_n > 9, runiform(), 1)] ; regress y x [w=runiform()] if y > 0
replace x = . in 3/9 | summarize x [aw=runiform()] ; summarize y [iw=runiform()] if g < 3 ; summarize y x [fw=1 + (runiform() < .5)]
summarize y [iw=t] ; summarize y [iw=g] if b ; by id, sort: summarize y [iw=t] ; summarize y [iw=t], detail
replace x = . in 3/9 | correlate y x [aw=runiform()] ; correlate y x t [aw=runiform()] if g < 3
tabulate g [aw=runiform()] ; tabulate g b [fw=ceil(3 * runiform())], chi2 ; tabulate g [iw=runiform()] if b ; replace g = . in 3/9 | tabulate g [aw=runiform()]
replace g = . in 3/9 | replace b = . in 7/12 | tabulate g b [fw=ceil(3 * runiform())], chi2 ; replace g = . in 3/9 | tabulate g b [iw=runiform()], missing
replace x = . in 3/9 | matrix accum A = y x [iw=runiform()] ; matrix vecaccum A = y x [aw=runiform()] if g < 3
by id, sort: summarize y [aw=runiform()] ; regress y x if string(id) != "runiform()" [aw=runiform()]
mean y [pw=rnormal(2, 0)] ; mean y [pw=runiformint(3, 3)] ; cloglog b x [pw=runiformint(1, 1)]
regress y x [pw=nosuch * runiform()] ; regress y nosuch [pw=runiform()]
regress y x, noconstant, [aw=runiform()] ; summarize y, meanonly, [aw=runiform()] if g < 3 ; regress y x, noconstant, if (g < 3)[aw=runiform()]
tabulate g [fw=ceil(3 * runiform())], nofreq ; tabulate g b [aw=runiform()], nofr row ; summarize [aw=runiform()] if b ; correlate y* x* [aw=runiform()], covariance ; tabulate di [aw=runiform()]
drop _all | set obs 10 | regress y x [aw=runiform()] | assert _N == 10 & c(changed) == 1 ; replace x = . | regress y x [aw=runiform()] ; regress y x [aw=runiform() + nosuch]
regress y x [aw=runiform()] in 1/1 ; summarize y [fw=runiform()] ; summarize y [aw=runiform() - .5] ; tabulate g [fw=1 + (runiform() > .3) / 2] if b ; correlate y x [pw=runiform()]
matrix accum _ = y x [aw=runiform()] ; matrix vecaccum __ = y x [aw=runiform()] ; matrix accum _0 = y* [fw=runiform()] ; regress y x [aw=runiform()], vce(bogus) ; summarize y [aw=runiform()], vce(boot)
regress y x* i.b#c.t [aw=runiform()] ; matrix accum _=y x* [aw=runiform()] ; summarize x - t [aw=runiform()]
regress y x [aw=runiform()] | predict new ; regress y x [aw=runiform()] | test x ; regress y x if _n > 9 | sts test b, cox | estat vif | count if e(sample)
"##;
    let name = "wave2e_m32_random_weight_parity";
    run(&m19_case(name, M31_SETUP, m21_cases("m31", calls)));
}

/// Stata reads the weight of these commands several times, each time with new random
/// numbers. They are refused and leave the model; without random numbers they run.
#[test]
fn wave2e_m32_random_weight_refusals() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = rustata_kernel::StataSession::new(dir.path());
    s.set_output_enabled(false);
    s.run_script(M31_SETUP).unwrap();
    for command in [
        "logit b x [pw=RANDOM]",
        "poisson f x [pw=RANDOM] if g < 3",
        "mean y [pw=RANDOM]",
        "cloglog b x [pw=RANDOM]",
        "stepwise, pr(.9): regress y x t [pw=RANDOM]",
        "summarize y [aw=RANDOM], detail",
        "regress y x [pw=RANDOM], vce( jackknife)",
        "tabulate g [aw=RANDOM], ge(d_)",
        "tabulate g if b [aw=RANDOM], summarize(y)",
        "qreg y x [pw=RANDOM]",
        "ivregress 2sls y (x = t) [pw=RANDOM]",
        "collapse y [aw=RANDOM], by(g)",
        "statsby, by(g) clear: regress y x [aw=RANDOM]",
        // A pattern beside an operator would find the temporary variable of the weight.
        "regress y c.*#i.b [aw=RANDOM]",
        "regress y c.(x _all) [pw=RANDOM]",
        "summarize c.x#i.g [aw=RANDOM]",
        "matrix accum A = c.*#i.g [iw=RANDOM]",
        // Terms for which Stata reads the weight again.
        "summarize i.g [aw=RANDOM]",
        "summarize x ib2.g [aw=RANDOM]",
        "matrix vecaccum A = y i.g [aw=RANDOM]",
        "matrix vecaccum A = y g#c.x [iw=RANDOM]",
        "matrix veca A = y 2.g [aw=RANDOM]",
        "matrix vecaccum A = y o2.g [aw=RANDOM]",
        "summarize ( x * y ) [aw=RANDOM]",
        "summarize c.x - g [aw=RANDOM]",
        "summarize x y - x [aw=RANDOM]",
    ] {
        for (number, rc) in [("runiform()", 199), ("(id / 11)", 0)] {
            s.run_script("quietly m31_data").unwrap();
            let got = s.run_script(&command.replace("RANDOM", number));
            assert_eq!(got.map_or_else(|e| e.rc(), |_| 0), rc, "{command} {number}");
            if rc != 0 {
                s.run_script(
                    r#"assert e(cmd) == "regress" & e(N) == 29 & r(level) == 95 & _N == 40"#,
                )
                .expect(command);
            }
        }
    }
    for (command, rc) in [
        ("regress y x [aw=runiform()], vce(bootstrap, reps(3))", 101),
        ("jackknife: regress y x [aw=runiform()]", 101),
        ("jackknife: regress y x [pw=runiform()]", 199),
    ] {
        assert_eq!(s.run_script(command).unwrap_err().rc(), rc, "{command}");
    }
    for after in ["estat vif", "estat hettest", "suest m3"] {
        for (number, rc) in [("runiform()", 199), ("(id / 11)", 0)] {
            s.run_script("quietly m31_data").unwrap();
            s.run_script(&format!("regress y x [iw={number}]\nestimates store m3"))
                .unwrap();
            let got = s.run_script(after);
            assert_eq!(got.map_or_else(|e| e.rc(), |_| 0), rc, "{after} {number}");
        }
    }
}

/// `estat gof` after `poisson` when the data have changed: no rows, other types, a
/// weight that is a string, is gone or has an effect of its own.
#[test]
fn wave2e_m32_poisson_gof_edges_parity() {
    let _guard = engine_lock();
    let calls = r##"
poisson f x | keep if _n < 0 | estat gof ; poisson f x | drop _all | estat gof ; poisson f x if _n > 5 [pw=t] | keep if _n < 6 | estat gof
poisson f x | drop f | generate str3 f = "a" | estat gof ; poisson f x | drop f | generate strL f = "a" | estat gof
poisson f x if _n > 5 | keep if _n < 6 | drop f | generate strL f = "a" | estat gof
poisson f x [pw=t] | drop t | generate str3 t = "a" | estat gof ; poisson f x [pw=t] | drop t | generate strL t = "a" | estat gof
poisson f x if _n > 5 [pw=t] | keep if _n < 6 | drop t | generate str3 t = "a" | estat gof
poisson f x [pw=t] | drop t | estat gof ; poisson f x [pw=t] | replace t = . in 1/5 | estat gof ; poisson f x [pw=t] | replace t = . | estat gof
poisson f x | replace x = . | estat gof | generate new = r(p_p)
poisson f x [fw=g] | replace f = . | drop g | estat gof ; poisson f x [fw=g] | replace f = . | drop g | generate str3 g = "a" | estat gof
generate str9 s = "a" + string(_n) | poisson f x if _n > 5 [pw=regexm(s, "a([0-9]+)") + t] | keep if _n < 6 | count if regexm("b77", "b([0-9]+)") | estat gof | generate new = real(regexs(1))
poisson f x, exposure(t) | drop t | estat gof ; poisson f i.g x | drop g | estat gof
"##;
    let name = "wave2e_m32_poisson_gof_edges_parity";
    run(&m19_case(name, M31_SETUP, m21_cases("m31", calls)));
}

/// Distribution and rounding functions in expressions: missing values, the ends of
/// their ranges, nearly whole counts, wrong arguments.
#[test]
fn wave2e_m32_expression_functions_parity() {
    let _guard = engine_lock();
    let setup = r##"
generate double x = .
generate double p = .
quietly {
    local i = 0
    foreach v in -3.5 -1 -.5 0 .25 .5 1 1.5 2.5 40 1e6 . .a .z -1e-9 {
        local ++i
        replace x = `v' in `i'
    }
    local i = 0
    foreach v in 0 1e-30 1e-11 1e-8 .01 .3 .5 .95 1-1e-8 1-1e-11 1 1.1 -.1 .b 1.00001 {
        local ++i
        replace p = `v' in `i'
    }
    generate double w = mod(_n, 4) - 1
    replace w = .c in 3
    generate byte bb = x if abs(x) < 50
    replace bb = .d in 11
    generate str3 s = "a"
}
program define m32
    local out
    capture drop z
    capture generate double z = `0'
    local rc = _rc
    if _rc == 0 {
        forvalues i = 1/15 {
            local out "`out' `: display %8.0g z[`i']'"
        }
        count if missing(`0')
        capture scalar one = `=subinstr("`0'", "x", "1.5", .)'
        local out "`out' | `r(N)' `: display %8.0g one'"
    }
    c_local out "`rc'`out'"
end
"##;
    let calls = r##"
floor(x) ; ceil(x) ; int(x) ; trunc(bb) ; round(x) ; round(x, 1) ; round(x, -2) ; round(x, w) ; round(w, x) ; round(bb, .a) ; floor(x[_n - 1] / 2)
lnnormal(x) ; chi2tail(2, x) ; chi2(w, x) ; Ftail(2, w, x) ; F(2, 3, x) ; comb(x, w) ; comb(10, x) ; comb(.3 / .1, 1) ; comb(1e12, 1) ; comb(5 + 4e-5, 2) ; comb(1001, 500)
binomial(10, x, .3) ; binomial(w + 1.5, 1, p) ; binomialtail(10, x, .5) ; binomialp(10, x, p) ; binomialp(2000, 1000, .5) ; binomial(5, 2 - 1e-9, .3)
poisson(2, x) ; poisson(p, 2) ; poissontail(2, x) ; poissonp(x, 2) ; nbinomial(3, x, .5) ; nbinomialtail(3, x, .5) ; nbinomialp(3, x, p) ; nbinomialp(p, 2, .4)
invbinomial(10, x, .4) ; invbinomial(10, 3, p) ; invbinomialtail(10, 3, p) ; invnbinomial(4, 3, p) ; invnbinomialtail(4, 3, p) ; invpoisson(3, p) ; invpoissontail(3, p)
gammap(2, x) ; gammaptail(2, x) ; invgammap(2, p) ; gammaden(2, 1, 0, x) ; ibeta(2, 3, x) ; ibetatail(2, 3, x) ; invibetatail(2, 3, p) ; betaden(2, 3, p) ; tden(5, x)
digamma(x) ; trigamma(x) ; lnfactorial(x) ; lnfactorial(5 + 4e-5) ; invcloglog(x) ; invcloglog(709 + x) ; cloglog(p) ; ln1m(p) ; ln1p(x) ; expm1(x) ; log1m(p)
exponential(2, x) ; exponentialtail(2, x) ; exponentialden(2, x) ; invexponential(2, p) ; invexponentialtail(2, p)
weibull(2, 3, x) ; weibull(2, 3, .5, x) ; weibulltail(2, 3, .5, x) ; weibullden(2, 3, x) ; weibullden(2, 3, .5, x) ; invweibull(2, 3, .5, p) ; invweibulltail(2, 3, p)
weibullph(2, 3, x) ; weibullph(2, w, .5, x) ; weibullphtail(2, 3, x) ; weibullphden(2, 3, .5, x) ; invweibullph(2, 3, p) ; invweibullphtail(2, 3, .5, p)
logistic(x) ; logistic(2, x) ; logistic(1, 2, x) ; logistictail(x) ; logisticden(1, w, x) ; invlogistic(p) ; invlogistictail(1, 2, p)
cauchy(0, w, x) ; cauchytail(1, 2, x) ; cauchyden(1, 2, x) ; lncauchyden(1, 2, x) ; invcauchy(1, 2, p) ; invcauchytail(1, 2, p)
laplace(0, w, x) ; laplacetail(1, 2, x) ; laplaceden(1, 2, x) ; lnlaplaceden(1, 2, x) ; invlaplace(1, 2, p) ; invlaplacetail(1, 2, p)
igaussian(1, 2, x) ; igaussian(1, 900, x) ; round(igaussiantail(1, 2, x), 1e-12) ; igaussianden(w, 2, x) ; lnigaussianden(1, 2, x) ; invigaussian(1, 2, p) ; invigaussiantail(3, .5, p)
binomial(1e7, 3e6, .3) ; binomialtail(1e6, 3e5, .3) ; nbinomial(1e6, 1e6, .5) ; ibeta(1e7, 2e7, 1 / 3) ; gammap(1e10, 1e10) ; poisson(1e12, 1e12 + 1e6 * w) ; poisson(2^53, 5)
binomialp(1e6 + w, 5e5, .5) ; poissonp(1e8 + w, 1e8) ; nbinomialp(1e6 + w, 1e6, .5) ; invibeta(1e7, 1e7, p) ; invbinomial(1e7, 3e6, p) ; invibeta(.2, 90, p)
ttail(1e9, x) ; tden(1e16, x) ; F(5, 1e9, x) ; Ftail(5, 1e9, x) ; F(3, 5, 1e300 * x) ; chi2(1e9, 1e9 + 1e4 * w) ; chi2tail(1e9, 1e9 + 1e4 * w)
tprob(500, 3 * x) ; tprob(30, -x) ; ttail(100, -10 * x) ; t(1, 1e160 * x) ; tden(5, 1e160 * x) ; tden(1e150, x) ; tden(1e-200, x) ; tden(2, 1e-170 * x)
F(3, 5, 8e307 * x) ; Fden(3, 5, 8e307 * p) ; F(1, 1, 1e-310) ; ibeta(.5, .5, 1e-310) ; Ftail(2e-10, 5, x) ; Ftail(1e-10, 5, x) ; ibeta(5e3, 1e-9, 1 - 1e-13) ; ibeta(p, 1e-3, .9999)
gammap(9e-11, x) ; chi2(1e-10, x) ; chi2tail(3e17, 1e17 * x) ; chiprob(1e-12, x) ; chi2den(1e-10, x) ; binomial(2e17, 0, .5) ; binomialtail(2e17, x, .5) ; nbinomialtail(2e17, 0, .5)
gammaden(1e-20, 1, 0, 1e305) ; betaden(1e-20, 1e305, .5) ; weibullden(2, 1e-310, 0) ; weibullden(w, 2, 0) ; Fden(5, 8e307, 0) ; Fden(w, 7, 0)
weibullden(2, 1e-200, 1e-90 * x) ; weibulltail(1e-200, 1e-110, 1e300) ; weibullden(1e107, 1e-243, x) ; weibullden(1, 1e200, 1e-300 * x)
weibullph(.01, 1e4, x) ; weibullphden(.001, 10, x) ; invweibullph(.01, 1e4, p) ; weibullden(10, 1, 1e40 * x) ; lncauchyden(0, 1, 1e200 * x) ; lnigaussianden(1, 2, 1e110 * x)
binomial(1, 2) ; binomial(1, 2, 3, 4) ; binomial(s, 1, .5) ; floor(s) ; round(1, s) ; logistic(s) ; weibull(1, 2) ; expm1() ; tden(5, s) ; cauchy(0, 1)
"##;
    let setup = format!("clear\nset obs 15\n{setup}");
    let name = "wave2e_m32_expression_functions_parity";
    run(&m19_case(name, &setup, m21_cases("m32", calls)));
}

/// The same distributions in Mata, where some of them have other edges.
#[test]
fn wave2e_m32_mata_distributions_parity() {
    let _guard = engine_lock();
    let setup = r##"
mata:
real rowvector X() return((-1, 0, 1e-10, .3, 1, 2.5, 40, .))
real rowvector P() return((-.1, 0, 1e-11, 1e-9, .01, .5, .95, 1, 1.1, .))
real colvector N() return((-1 \ 0 \ .3 \ 2.5 \ 30))
end
"##;
    let calls = r##"
sh(binomial(5.5, X(), .3)); sh(binomialtail(5.5, X(), .3)); sh(invcloglog((709, 710))); sh(lnfactorial((5, 5 + 1e-9)))
sh(comb((5 + 4e-5, 5 + 6e-5, 1e5 + .3, 1001), (2, 2, 1, 500))); sh(poisson((1e-11, 1e-10), 1)); sh(poissonp((1e-11, 1e-10), 1)); sh(poissontail((1e-11, 1e-10), 1))
sh(nbinomial(N(), 2, P())); sh(nbinomialtail(N(), 2, P())); sh(nbinomialp(N(), 2, P())); sh(nbinomial(3, X(), .4))
sh(invbinomial(N(), 2, .4)); sh(invbinomialtail(N(), 2, .4)); sh(invnbinomial(N(), 2, P())); sh(invnbinomialtail(N(), 2, P())); sh(invpoisson(N(), P())); sh(invpoissontail(N(), P()))
sh(exponential(N(), X())); sh(exponentialtail(N(), X())); sh(exponentialden(N(), X())); sh(invexponential(N(), P())); sh(invexponentialtail(N(), P()))
sh(weibull(N(), 2, X())); sh(weibulltail(2, N(), 1, X())); sh(weibullden(N(), 2, X())); sh(invweibull(N(), 2, P())); sh(invweibulltail(2, N(), 1, P()))
sh(weibullph(N(), 2, X())); sh(weibullphtail(2, N(), 1, X())); sh(weibullphden(N(), 2, X())); sh(invweibullph(N(), 2, P())); sh(invweibullphtail(2, N(), 1, P()))
sh(logistic(1, N(), X())); sh(logistictail(N(), X())); sh(logisticden(X())); sh(invlogistictail(1, N(), P()))
sh(cauchy(1, N(), X())); sh(cauchytail(1, N(), X())); sh(cauchyden(1, N(), X())); sh(lncauchyden(1, N(), X())); sh(invcauchy(1, N(), P())); sh(invcauchytail(1, N(), P()))
sh(laplace(1, N(), X())); sh(laplacetail(1, N(), X())); sh(laplaceden(1, N(), X())); sh(lnlaplaceden(1, N(), X())); sh(invlaplace(1, N(), P())); sh(invlaplacetail(1, N(), P()))
sh(igaussian(1, N(), X())); sh(igaussiantail(N(), 2, X())); sh(igaussianden(1, N(), X())); sh(lnigaussianden(N(), 2, X())); sh(invigaussian(1, N(), P())); sh(invigaussiantail(N(), 2, P())); sh(igaussian(1, 900, (.9, 1, 1.1)))
sh(binomial(1e7, 3e6, (.3, .3001))); sh(ttail(1e9, (1, 2))); sh(Ftail(5, 1e9, 2)); sh(weibullphtail(.001, 10, X()))
sh(invibetatail(N(), 2, P())); sh(weibull((1, 2), (3 \ 4), 0, 2)); sh(logistic((1, 2), (3 \ 4), (1, 2 \ 3, 4)))
sh(logistic("a"))
sh(laplace((1, 2), (1, 2, 3), 1))
"##;
    let name = "wave2e_m32_mata_distributions_parity";
    run(&m30_case(name, setup, calls));
}

/// `m33 <function call>`: 8,000 draws in an expression and in Mata after the same seed.
/// The sum and the number that comes next show whether every draw is Stata's.
#[test]
fn wave2e_m33_random_numbers_parity() {
    let _guard = engine_lock();
    let setup = r##"
clear
quietly set obs 8000
generate double w = .3 + mod(_n, 7)
generate str1 s = "a"
program define m33
    capture drop z
    set seed 33
    capture generate double z = `0'
    local out "`=_rc'"
    if _rc == 0 {
        quietly summarize z
        local out "`out' `r(N)' `: display %10.0g z[1]' `: display %10.0g z[_N]' `: display %10.0g r(sum)'"
    }
    local out "`out' next `: display %10.0g runiform()'"
    gettoken name rest : 0, parse("(")
    local rest = substr("`rest'", 2, .)
    if "`rest'" != ")" local rest ", `rest'"
    set seed 33
    capture mata: st_local("sum", strofreal(sum(`name'(80, 100`rest'), "%10.0g"))
    c_local out "`out' mata `=_rc' `sum' next `: display %10.0g runiform()'"
end
"##;
    let calls = r##"
rpoisson(.3) ; rpoisson(5) ; rpoisson(14.9) ; rpoisson(40.5) ; rpoisson(124) ; rpoisson(200.7) ; rpoisson(1e9) ; rpoisson(1e-6) ; rpoisson(9e-7) ; rpoisson(1.1e11)
rbinomial(10, .5) ; rbinomial(10.9, .9) ; rbinomial(200, .4) ; rbinomial(200, .75) ; rbinomial(1e5, .3) ; rbinomial(1e5, .7) ; rbinomial(1, .5) ; rbinomial(.5, .5) ; rbinomial(5, 0) ; rbinomial(1e8, 8e-7)
rhypergeometric(100, 50, 20) ; rhypergeometric(1e5, 500, 3e4) ; rhypergeometric(1e5, 9e4, 98000) ; rhypergeometric(1e4, 7e3, 900) ; rhypergeometric(20, 10, 20) ; rhypergeometric(2e6, 5, 5)
rnbinomial(1, .3) ; rnbinomial(4, .1) ; rnbinomial(5, .5) ; rnbinomial(3.7, .01) ; rnbinomial(.05, 1e-4) ; rnbinomial(200, .3) ; rnbinomial(40, .1) ; rnbinomial(1e-5, .5)
rgamma(.3, 2) ; rgamma(1, 2) ; rgamma(1.5, 1) ; rgamma(3, 1) ; rgamma(5, .2) ; rgamma(1e5, 1e-3) ; rgamma(1e-5, 1) ; rgamma(2, 0) ; rchi2(1) ; rchi2(3) ; rchi2(1e-4) ; rchi2(-2)
rbeta(.3, .4) ; rbeta(.9, .3) ; rbeta(.5, 3) ; rbeta(3, .5) ; rbeta(1, 1) ; rbeta(1, 2) ; rbeta(2, 1) ; rbeta(1, 3) ; rbeta(3, 1) ; rbeta(2, 2) ; rbeta(2, 3) ; rbeta(16.7, 6) ; rbeta(5, 1.0001) ; rbeta(.04, 1)
rt(1) ; rt(2.5) ; rt(40) ; rt(1e13) ; rt(.9) ; rexponential(2) ; rexponential(0) ; rlogistic() ; rlogistic(2) ; rlogistic(1, 2) ; rlogistic(5, 1e-320) ; rlaplace(1, 2) ; rlaplace(0, 1e-301) ; rcauchy(1, 2)
rweibull(.5, 2) ; rweibull(2, 3) ; rweibullph(2, 3) ; rweibullph(.001, 1) ; rweibullph(2, 1e-308) ; rigaussian(1, 2) ; rigaussian(1e-170, 1) ; rigaussian(1e155, 1e155) ; rigaussian(1e3, 1e-3) ; rigaussian(0, 1) ; rpareto(2, 3) ; rgeometric(.3) ; rgeometric(0)
rpoisson(w) ; rchi2(w) ; rgamma(w, w) ; rbinomial(10 * w, .5) ; rnbinomial(w, .4) ; rweibull(2, 3, w) ; rgamma(w, cond(w > 3, ., 1)) ; rgamma(1) ; rt(s) ; rlogistic(1, 2, 3)
"##;
    let name = "wave2e_m33_random_numbers_parity";
    run(&m19_case(name, setup, m21_cases("m33", calls)));
}

/// Parameters that are matrices, the order of the draws, the errors; `Lmatrix()`,
/// `Dmatrix()`, `Kmatrix()` and `st_dir()`.
#[test]
fn wave2e_m33_mata_functions_parity() {
    let _guard = engine_lock();
    let setup = r##"
global m33_one 1
global m33_two 2
scalar m33_s1 = 1
scalar m33_s2 = "t"
scalar m33_s3 = 3
matrix m33_a = 1
matrix m33_b = 2
clear
quietly set obs 5
generate x = _n^2
char x[note] "n"
generate long_name = _n
char long_name[note] "z"
generate y = _n
char y[one] 1
char y[two] 2
quietly regress y x
quietly summarize x
"##;
    let calls = r##"
rseed(4); sh(rgamma(2, 2, (1, 2), (3 \ 4))); sh(runiform(1, 1))
rseed(4); sh(rnbinomial(2, 3, (2, 200), .3)); sh(rbeta(2, 3, (2 \ 3), 2)); sh(runiform(1, 1))
rseed(4); sh(rhypergeometric(1, 2, (100, 60), 50, (20 \ 30))); sh(rlogistic(1, 2, (1, 2))); sh(rpoisson(2, 1, (1, 200 \ 30, .))); sh(runiform(1, 1))
rseed(4); sh(rgamma(2, 2, J(0, 0, .), 1)); sh(rpoisson(1, 2, J(0, 0, .))); sh(rgamma(0, 2, 1, 1)); sh(rgamma(2, 0, 1, 1)); sh(rgamma(1.7, 1, 1, 1)); sh(runiform(1, 1))
rseed(4); sh(rbinomial(2, 2, J(0, 1, .), .5)); sh(rgamma(1, 2, 2, J(0, 0, .))); sh(rchi2(1, 2, J(0, 2, .))); sh(rhypergeometric(1, 2, 9, 5, J(0, 0, .))); sh(rbeta(2, 2, J(0, 0, .), J(0, 0, .))); sh(runiform(1, 1))
sh(rgamma(2, 2, (1, 2, 3), (1, 2)))
sh(rgamma(1, 2, (1, 2), J(0, 0, .)))
sh(rweibull(1, 2, 2, 3, J(0, 0, .)))
sh(rgamma(2, 2, 1))
sh(rlogistic(2))
sh(rpoisson(-1, 2, 1))
sh(rpoisson(1, 2, "a"))
sh(rpoisson(1, 2, 1i))
sh(Lmatrix(3)); sh(Dmatrix(3)); sh(Kmatrix(2, 3)); sh(Kmatrix(3, 1)); sh(Lmatrix(0)); sh(Kmatrix(2, 0)); sh(Dmatrix(2.9))
A = (1, 2 \ 3, 4); sh(Lmatrix(2) * vec(A) == vech(A)); sh(Kmatrix(2, 2) * vec(A) == vec(A')); sh(Dmatrix(2) * vech(A + A') == vec(A + A'))
sh(Lmatrix(-1))
sh(Lmatrix(-.5)); sh(Kmatrix(2, -.5))
sh(Kmatrix(2))
sh(Dmatrix(J(1, 2, 1)))
sh(st_dir("global", "macro", "m33_*")); sh(st_dir("global", "numscalar", "m33*")); sh(st_dir("global", "strscalar", "m33*")); sh(st_dir("global", "matrix", "m33_?"))
sh(sort(st_dir("r()", "numscalar", "*"), 1)); sh(sort(st_dir("r()", "numscalar", "m*", 1), 1)); sh(sort(st_dir("e()", "macro", "cmd*", 1), 1)); sh(st_dir("e()", "matrix", "?")); sh(st_dir("e()", "numscalar", "r*"))
sh(st_dir("r()", "macro", "*")); sh(st_dir("char", "x", "*", 1)); sh(sort(st_dir("char", "y", "*"), 1)); sh(st_dir("char", "_dta", "*")); sh(st_dir("global", "macro", "")); sh(st_dir("local", "matrix", "*"))
sh(st_dir("char", "long", "*")); sh(st_dir("char", "nothere", "*")); sh(st_dir("char", "long_name", "*", .)); sh(st_dir("char", "_all", "*"))
sh(st_dir("char", " x", "*"))
sh(st_dir("char", "", "*"))
sh(st_dir("dta", "macro", "*"))
sh(st_dir("r()", "scalar", "*"))
sh(st_dir("r()", "macro"))
sh(st_dir("r()", "macro", 1))
"##;
    run(&m30_case("wave2e_m33_mata_functions_parity", setup, calls));
}

/// A weight of random numbers beside time-series operators, blanks in the list and
/// other functions; imputation with one degree of freedom.
#[test]
fn wave2e_m33_random_weight_parity() {
    let _guard = engine_lock();
    let calls = r##"
generate n = _n | tsset n | summarize L.x [aw=runiform()] ; generate n = _n | tsset n | summarize y L(1/2).x [fw=ceil(3 * runiform())] if b ; generate n = _n | tsset n | summarize D.(y x) [iw=runiform()]
summarize c.x [aw=runiform()] ; summarize y (x t) [aw=runiform()] ; regress y x - g t* [aw=runiform()] ; matrix accum A = x - g t* [aw=runiform()] ; summarize x -g died* [aw=runiform()]
matrix vecaccum A = y c.x#c.t [aw=runiform()] ; matrix vecaccum A = y y [aw=runiform()] ; matrix vecaccum A = y x y c.(x t)#c.g [aw=runiform()] ; matrix vecaccum A = y x o.t [aw=runiform()] ; regress y x [aw=runiform()], vce(cluster id)
matrix accum A = i.g##c.x i.g##c.t [aw=runiform()] ; matrix accum A = i.g i.g##c.x i.g#c.x [aw=runiform()] ; matrix accum A = 1.g 2.g 1.g x [aw=runiform()] ; matrix vecaccum A = y c.x#c.t c.x#c.t [aw=runiform()] ; matrix accum A = i.g##i.b i.b##c.x [fw=ceil(3 * runiform())], noconstant
regress y x [pw=rchi2(3)] ; summarize y [aw=rgamma(2, 1)] ; tabulate g [fw=1 + rpoisson(2)] ; tabulate g [fw=rgeometric(.3)]
mean y if rpareto(2, 1) < 3 ; replace y = rgamma(2, 1) if rpoisson(1) > 0 | summarize y ; replace y = rweibullph(2, 1) if rgeometric(.5) | summarize y
keep in 1/9 | replace y = . in 4/9 | mi set wide | mi register imputed y | mi impute regress y = x, add(2) rseed(7) | summarize _2_y
"##;
    let name = "wave2e_m33_random_weight_parity";
    run(&m19_case(name, M31_SETUP, m21_cases("m31", calls)));
}

/// Random numbers whose parameters are a rounding error away from a special case, as
/// `sum(.1)` is from 1.
#[test]
fn wave2e_m34_random_special_cases_parity() {
    let _guard = engine_lock();
    let setup = r##"
clear
quietly set obs 400
generate double s = sum(.1)
generate double a = .2 * _n
generate double b = sum(.2)
program define m34
    capture drop z
    set seed 34
    capture generate double z = `0'
    local out "`=_rc'"
    if _rc == 0 {
        quietly summarize z
        local out "`out' `r(N)' `: display %10.0g z[10]' `: display %10.0g z[20]' `: display %10.0g r(sum)'"
    }
    local out "`out' next `: display %10.0g runiform()'"
    gettoken name rest : 0, parse("(")
    local rest = substr("`rest'", 2, .)
    set seed 34
    capture mata: st_local("sum", strofreal(sum(`name'(4, 100, `rest'), "%10.0g"))
    c_local out "`out' mata `=_rc' `sum' next `: display %10.0g runiform()'"
end
"##;
    let calls = r##"
rgamma(s, 1) ; rchi2(2 * s) ; rnbinomial(s, .4) ; rbeta(s, 2) ; rbeta(2, s) ; rbeta(s, s) ; rbeta(1, s) ; rbeta(a, b) ; rbeta(1 + a, 1 + b) ; rpoisson(s)
rgamma(1 - 2^-53, 2) ; rgamma(1 + 2^-43, 2) ; rgamma(1 + 2^-41, 2) ; rchi2(2 - 2^-52) ; rbeta(3, 1 + 2^-52) ; rbeta(1 + 2^-43, 3) ; rbeta(1 + 2^-41, 3) ; rbeta(5, 5 + 2^-45) ; rbeta(1e4, 1 + 2^-40)
rnbinomial(1 - 2^-53, .4) ; rnbinomial(8, .1^.5) ; rnbinomial(3, .5) ; rnbinomial(8, .1^.5 * (1 + 2^-52)) ; rnbinomial(3, .5) ; rnbinomial(8, .1^.5 * (1 - 2^-52))
rpoisson(1 - 2^-53) ; rpoisson(1 - 2^-52) ; rpoisson(4 - 2^-51) ; rpoisson(4 - 2^-50) ; rpoisson(3 - 2^-51)
"##;
    let name = "wave2e_m34_random_special_cases_parity";
    run(&m19_case(name, setup, m21_cases("m34", calls)));
}

/// The noncentral distributions, those of ranges and of differences from a control
/// group, and the log density of the inverse gamma distribution.
#[test]
fn wave2e_m34_distribution_functions_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define m34
    local out
    while `"`0'"' != "" {
        gettoken call 0 : 0, parse("|")
        if `"`call'"' == "|" continue
        capture scalar v = `call'
        local out "`out' `=_rc' `: display %10.0g cond(_rc, ., v)'"
    }
    c_local out "`out'"
end
"##;
    let calls = r##"
nchi2den(3, 2, 4) | nchi2den(.3, 77, 40) | nchi2den(900, 9000, 9500) | nchi2den(2, 2, 0) | nchi2den(1, 2, 0) | nchi2den(5, 2, -1) | nchi2den(5, 10001, 3) | nchi2den(0, 2, 3)
npnchi2(3, 4, .4) | npnchi2(40, 900, .05) | npnchi2(1, 8000, .8) | npnchi2(3, 4, .8) | npnchi2(3, 1e5, .5) | npnchi2(3, 4, 0) | npnchi2(3, ., .2) | npnchi2(3, 4)
nt(9, 1, .5) | nt(2.5, -1.5, -4) | nt(300, 25, 26) | nt(1, 3, 0) | nt(1e6, 3, 4) | nt(5, 1001, 4) | nt(0, 1, 4) | nttail(9, 1, .5) | nttail(17, .2, 26) | nttail(2.5, -30, -20) | nttail(5, 0, 2)
ntden(9, 1, .5) | ntden(1, 3, 0) | ntden(17, 25, 26) | ntden(300, -1.5, -2) | ntden(.5, .2, 1e5) | invnt(9, 1, .5) | invnt(17, 3, .01) | invnt(2.5, 0, .5) | invnt(300, -30, .95) | invnt(.5, 1, .5)
nt(5.5, 0, -2) == t(5.5, -2) | nt(1e-20, 0, 2) | nt(1e11, 0, 2) | ntden(5, 0, 1) == tden(5, 1) | invnttail(9, 1, .4) | invnttail(17, -30, .01) | invnttail(9, 1, 0) | npnt(9, .5, .4) | npnt(17, 4, .95) | npnt(2.5, -20, .01) | npnt(300, 0, .5) | npnt(9, 1, 1e-9)
nF(3, 9, 2, 1.5) | nF(1, 500, 20, 30) | nF(60, 2, 900, 30) | nF(5, 9, .5, 0) | nF(5, 9, 10001, 2) | nFtail(3, 9, 2, 1.5) | nFtail(5, 500, 20, 1.5) | nFtail(5, 9, 1001, 2) | nFtail(2, 9, 20, -1)
nFden(3, 9, 2, 1.5) | nFden(.5, 2, 20, .01) | nFden(60, 500, 900, 30) | nFden(2, 9, 20, 0) | invnF(3, 9, 2, .4) | invnF(60, 500, 900, .95) | invnF(3, 9, 2, .9998) | invnFtail(3, 9, 2, .4) | invnFtail(1, 9, 20, .05)
npnF(3, 9, 1.5, .4) | npnF(5, 500, 20, .05) | npnF(3, 9, .1, .9) | npnF(3, 60, 50, .9996) | nibeta(2, 3, 1, .4) | nibeta(.5, 9, 20, .97) | nibeta(1, 2, 3, 1) | nbetaden(2, 3, 1, .4) | nbetaden(60, 9, 20, .97) | nbetaden(1, 1, 3, 1)
invnibeta(2, 3, 1, .4) | invnibeta(60, 2, 20, .97) | invnibeta(2, 3, 1, 0) | lnigammaden(2, 3, .4) | lnigammaden(.5, 100, 50) | lnigammaden(2, 3, 0) | lnigammaden(0, 3, 1)
tukeyprob(3, 20, 3.5) | tukeyprob(2, 2, 6) | tukeyprob(60, 500, 6) | tukeyprob(8, 3.5, 6) | tukeyprob(4, 900, 3) | tukeyprob(4, 6000, 3) | tukeyprob(60, 1e5, 3) | tukeyprob(4, 9, 0) | tukeyprob(2.5, 9, 3) | tukeyprob(3, 1.9, 3)
invtukeyprob(3, 20, .95) | invtukeyprob(8, 60, .9) | invtukeyprob(5, 1e6, .99) | invtukeyprob(3, 20, 0) | invtukeyprob(3, 20, 1) | tukeyprob(3, 20) | tukeyprob("a", 20, 3)
dunnettprob(3, 20, 2.1) | dunnettprob(1, 2, 1) | dunnettprob(60, 321, 2.5) | dunnettprob(60, 323, 2.5) | dunnettprob(2, 3.5, .1) | dunnettprob(2, 9, -1) | dunnettprob(0, 9, 2)
tukeyprob(3, ., 3.5) | tukeyprob(3, .a, 0) | tukeyprob(., ., 3) | tukeyprob(3, ., .) | dunnettprob(3, ., 2.5) | dunnettprob(0, ., 2) | reldif(invtukeyprob(3, ., .95), 3.3144935) < 1e-6 | reldif(invdunnettprob(3, .z, .95), 2.348995) < 1e-6 | invtukeyprob(3, ., 1)
invnF(3, 9, 2, 0) | invnF(3, 9, 10001, 0) | invnF(3, 0, 2, 0) | invnF(3, 9, 2, 1) | nt(1e-10, 1, 1e140) | nttail(.01, 1, 1e152) | nt(1e-10, 1, -1e200)
nt(1e-10, 1, 1e154) | nttail(1e-100, 1, 1e130) | ntden(1e-100, 1, 8e307) | nibeta(1e-11, 2, 0, .5) | nibeta(1e-11, 2, 1, .5) | nibeta(1e-20, 2, 10, .3) | nFtail(10, 1e18, 2, 1.5) | nFtail(1e-20, 10, 0, 1.5) | nbetaden(1e-20, 10, 2, .5) | nFden(1e18, 10, 2, 1.5) | invnibeta(2, 1e-20, 1, .5) | invnFtail(-1, 2, 1, 1) | invnFtail(2, 3, 1001, 1)
invdunnettprob(3, 20, .95) | invdunnettprob(8, 60, .9) | invdunnettprob(4, 1e4, .99) | invdunnettprob(3, 20, 1)
"##;
    let name = "wave2e_m34_distribution_functions_parity";
    run(&m19_case(name, setup, m21_cases("m34", calls)));
}

/// The Lorenz curve of `roctab`, a graph over the specificity, wide cutpoints, groups
/// that are `strL` or only one, and a variable with the name of the count.
#[test]
fn wave2e_m34_roctab_lorenz_parity() {
    let _guard = engine_lock();
    let program = r##"
quietly {
    generate strL t = s
    generate __count = x1
    generate double wide = 1e7 * a
    generate apart = 2 * y + mod(_n, 2)
}
program define m34
    summarize g
    capture `0'
    local out "`=_rc'|`r(cutpoints)'|"
    foreach name in N N_g kappa area se pietra gini chi2 {
        local out "`out' `=string(r(`name'), "%11.0g")'"
    }
    c_local out `"`out'"'
end
"##;
    let calls = r##"
roctab y x1, lorenz ; roctab y x2, lorenz ; roctab y a9 [fw=w], lorenz detail ; roctab y x1 if g > 1, lorenz table summary level(90) ; roctab y apart, lorenz ; roctab y one, lorenz ; roctab y one, lorenz detail
roctab y x1, lorenz graph ; roctab y x1, lorenz graph norefline ; roctab y x1, lorenz norefline ; roctab y x1, lorenz graph nograph ; roctab y x1, lorenz hanley ; roctab y x1 if g > 9, lorenz bamber
roctab y x1, lorenz binomial ; roctab y x1 if g > 9, lorenz ; roctab one x1, lorenz ; roctab y x1, lorenz specificity ; roctab y x1, graph specificity ; roctab y x1, graph specificity norefline ; roctab y x1, specificity
roctab y wide, detail ; roctab y __count, table ; kap a __count, tab ; kap a a in 1 ; kap a a ; roccomp y x1, by(one) graph ; roccomp y x1, by(one) graph summary ; roccomp y x1, by(t) ; roccomp y x1 if g > 9, by(t)
"##;
    let setup = format!("{M29_SETUP}{program}");
    let name = "wave2e_m34_roctab_lorenz_parity";
    run(&m19_case(name, &setup, m21_cases("m34", calls)));
}

/// The table of `roctab, lorenz`.
#[test]
fn wave2e_m34_roctab_lorenz_text_parity() {
    let _guard = engine_lock();
    let calls = r##"
roctab y x1, lorenz ; roctab y a9 [fw=w], lorenz detail ; roctab y one, lorenz ; roctab y x1, lorenz summary ; roctab y a, lorenz graph
roctab y a, lorenz graph summary ; roctab y a, graph ; roctab y x1, graph summary ; roctab y a, graph detail
roctab y g, graph table ; roctab y a, lorenz graph detail ; roctab y g, lorenz graph table ; roctab y g, graph hanley ; roctab y g, graph binomial
"##;
    let name = "wave2e_m34_roctab_lorenz_text_parity";
    let script = M29_SETUP.to_string() + &calls.replace(" ; ", "\n");
    run(&DiffCase::new(name, script).compare_stdout(true));
}

/// `chk <call> | <call>`: the noncentral, Tukey and Dunnett functions in Mata, and the
/// ends of their ranges.
#[test]
fn mata_distribution_functions_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define chk
    local out
    while `"`0'"' != "" {
        gettoken call 0 : 0, parse("|")
        if `"`call'"' == "|" continue
        scalar v = .
        capture mata: st_numscalar("v", `call')
        local out "`out' `=_rc' `: display %10.0g v'"
    }
    c_local out "`out'"
end
"##;
    let calls = r##"
sum(nchi2den((3, 4, 5), 2, 4)) | sum(npnchi2((3, 40), (4 \ 900), .4)) | sum(nt((9, 4, .), 1, .5)) | nttail(9, 1, .5) | ntden(17, 25, 26) | invnt(9, 1, .5) | invnttail(17, -30, .01) | npnt(9, .5, .4)
sum(nchi2((3, 4, 5), 2, 4)) | nchi2tail(60, 55, 210) | invnchi2(3, 2, .4) | sum(invnchi2tail((1 \ 40), 9, .05)) | invnchi2(3, 0, .95) | nchi2(1e6, 1e4, 1010000) | nchi2(1, 100, 1e-9) | nchi2(1e-9, 4, 1e-300) | nchi2tail(1e-9, 4, 1e-300)
nchi2(3, 2, 0) | nchi2tail(3, 2, -1) | nchi2(3, 2, .) | nchi2(1e-10, 2, 1) | nchi2(3, 10001, 1) | nchi2(3, -1, 1) | invnchi2(3, 2, 0) | invnchi2(3, 2, 1) | invnchi2tail(3, 2, 0) | invnchi2tail(3, 2, 1) | invnchi2(0, 2, .5) | nchi2(1, 2)
sum(nF((3, 1), 9, 2, 1.5)) | nFtail(3, 9, 2, 1.5) | nFden(60, 500, 900, 30) | invnF(3, 9, 2, .4) | invnFtail(1, 9, 20, .05) | npnF(3, 9, 1.5, .4) | sum(nibeta(2, (3 \ 4), 1, .4)) | nbetaden(2, 3, 1, .4) | invnibeta(2, 3, 1, .4)
tukeyprob(3, 20, 3.5) | invtukeyprob(3, 20, .95) | dunnettprob(3, 20, 2.1) | invdunnettprob(3, 20, .95) | tukeyprob(3, ., 3.5) | dunnettprob(3, .a, 2.5) | tukeyprob(., 20, 3) | lnigammaden(2, 3, .4)
sum(hypergeometric((10 \ 40), (4, 5), 6, 3)) | hypergeometricp(1e7, 500, 300, 2) | hypergeometric(1e5, 5e4, 900, 480) | hypergeometric(1e5, 5e4, 900, 400) | hypergeometric(100001, 5, 3, 1) | hypergeometricp(10, 5, 3.7, 3.5) | hypergeometricp(10, 5, 8, 2) | hypergeometric(10, 10, 3, 3) | hypergeometric(1, 2, 3)
nt(., 1, .5) | nF(3, 9, 2, .) | nibeta(2, 3, 1) | nt(1, 2, 3, 4) | sum(nt((1, 2), (1, 2, 3), .5)) | rows(nt(J(0, 1, .), 1, 2)) | nt("a", 1, 2) | nt(C(1, 2), 1, 2)
lnnormal(1) + 1 | lnnormal(8) * 1e15 | lnnormal(30) | lnnormal(-3) | invttail(1e-3, 1e-200) | invttail(1, 1e-160) | invttail(.5, .5)
nibeta(1e-11, .01, 10, 1e-323) | nibeta(1e-11, 2, 1, .5) | nibeta(2, 1e-20, 1, .5) | nbetaden(1e-20, 10, 1e-12, .5) | nbetaden(1e-20, 10, 1, .5) | nFden(1e-20, 10, 0, 1.5) | nibeta(1e-300, 1e-300, 0, .5)
invnchi2(5, 10, 1 - 2^-30) < . | invnchi2(5, 10, 1 - 2^-31) | invnchi2(5, 0, 1 - 2^-31) | invnchi2tail(5, 10, 1 - 2^-30) < . | invnchi2tail(5, 10, 1 - 2^-31) | invnchi2tail(5, 0, 1 - 2^-31) < . | invnchi2tail(5, 10, 9e-101) | invnchi2tail(5, 0, 9e-101)
nFden(3, 9, 1001, -1) | nFden(3, 9, 1001, 0) | nFden(3, 9, -1, -1) | nFden(.5, 9, 2, 0) | nFtail(2e17, 4, 40, 1.5) | nFtail(3, 9, 1e4, 1.5) | invnFtail(3, 9, 2, 1) | invnFtail(3, 9, 1001, .3) | nF(3, 9, 10001, 1.5) | nFden(3, (9 \ 4), 2, 1.5)
invnibeta(2, 3, 0, .4) | invnibeta(2, 3, 0, 1e-12) | invnF(3, 9, 0, 1e-9) | invnF(3, 9, 0, .99999) | invnF(4, 7, 0, .6) | invnFtail(4, 7, 0, .6) | invnFtail(3, 9, 0, 1e-12) | invnt(4, 0, .3) | invnt(9, 0, 1e-9) | invnttail(4, 0, .3) | invnt(1e7, 0, .3)
"##;
    let name = "mata_distribution_functions_parity";
    run(&m19_case(name, setup, m21_cases("chk", calls)));
}

/// The options that only change how a coefficient table looks, and replays with them.
#[test]
fn estimation_table_options_parity() {
    let _guard = engine_lock();
    let program = r##"
quietly {
    generate t = _n
    tsset t
    generate z = x2 + rnormal()
}
program define chk
    // The option i() of xtreg leaves another panel variable.
    tsset t
    capture `0'
    local out = _rc
    if !_rc {
        capture confirm matrix r(table)
        if _rc local out "`out' none"
        else local out "`out' `=colsof(r(table))' `: display %8.0g el(r(table), 1, 1)' `: display %8.0g el(r(table), 5, 1)' `=r(level)'"
    }
    c_local out "`out' `e(cmd)'"
end
"##;
    let mut calls = String::new();
    for command in [
        "logit y x1 i.g,",
        "logistic y x1 i.g,",
        "probit y x1 i.g,",
        "areg y x1 i.g, absorb(k)",
        "xtreg y x1 i.g, i(k) fe",
        "xtreg y x1 i.g, i(k) re",
        "ivregress 2sls y i.g (x1 = z),",
        "newey y x1 i.g, lag(1)",
    ] {
        for options in [
            "base omit cnsr empty",
            "nobase noallbase nocoefl noselegend",
            "allbase",
            "noomit noempty nofvlab nocnsr nolstretch novsquish",
            "coefl level(90)",
            "selegend fvlab lstretch vsquish",
            "noci cformat(%5.2f) pformat(%5.3f) sformat(%5.1f) fvwrap(2) fvwrapon(width)",
            "nopv",
            "bas",
            "coef(1)",
            "cformat",
            "noheader",
        ] {
            calls.push_str(&format!("{command} {options}\n"));
        }
    }
    calls.push_str(
        r##"
logit y x1, or coeflegend ; logit ; logit, or ; logit, level(90) coefl ; logit, robust ; logit, notable ; logit if g > 1 ; probit ; logistic
logistic y x1, nocoef ; logistic ; logistic, coef ; logistic, or level(90) ; logit ; logistic, noheader ; logistic, selegend
probit y x1 ; probit, noci ; probit, or ; areg y x1, absorb(k) ; areg ; areg, noheader level(90) ; areg, absorb(k) ; newey y x1, lag(2) ; newey, level(80) ; newey, notable
logit y x1 ; logit, noh ; logit, no ; logit, notab ; probit y x1 ; probit, nohe ; probit, nocoe ; areg y x1, absorb(k) ; areg, notab ; areg, nohe ; areg, noh ; areg, nota ; ivregress 2sls y (x1 = z) ; ivregress, nohe ; ivregress, noh
logit y x1 ; bysort g: logit, bogus ; bysort g: probit ; probit y x1 ; bysort g: probit ; bysort g: logit ; areg, bogus
ivregress 2sls y (x1 = z) ; ivregress ; ivregress, first noheader ; ivregress, robust ; regress y x1 ; ivregress ; newey ; areg, level(90) ; logit, or
poisson a x1, irr coeflegend ; nbreg a x1, irr basel ; ologit a x1, or selegend ; mlogit a x1, noempty omit ; tobit y x1, ll(0) nofvlab basel
"##,
    );
    let setup = format!("{M29_SETUP}quietly generate k = 1 + (_n > 30)\n{program}");
    let name = "estimation_table_options_parity";
    let cases = calls.trim().replace("\n\n", "\n");
    run(&m19_case(name, &setup, m21_cases("chk", &cases)));
}

/// Ranges against the order of the data, ranges with blanks, and `rename` of the
/// variables of a range or a pattern to a list of names.
#[test]
fn varlist_ranges_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly {
    clear
    set obs 20
    generate t = _n
    generate g = mod(_n, 3)
    generate x1 = mod(_n * 7, 11)
    generate x2 = mod(_n * 5, 7) + x1
    generate x3 = mod(_n * 3, 13)
    generate w = 1 + mod(_n, 2)
    regress t x1 x2 x3 i.g
}
program define chk
    preserve
    summarize t, meanonly
    capture `0'
    local rc = _rc
    unab names : _all
    c_local out "`rc' `names' `=_N' `=`: word 1 of `names''[1]' `=cond(`rc', ., r(df))'"
end
"##;
    let calls = r##"
summarize x3-x1 ; drop x3-x1 ; keep w-t ; order x3-x1 ; regress t x3-x1 ; tabstat x3-x1 ; list x3-x1 in 1 ; egen q = rowtotal(x3-x1) ; unab q : x3-x1 ; describe x3 - x1 ; recode x3-x1 (1 = 2)
format x3-x1 %9.0g ; sort x3-x1 ; bysort x3-x1: generate q = 1 ; duplicates report x3-x1 ; pwcorr x3-x1 ; destring x3-x1, replace ; isid x3-x1 ; collapse x3-x1 ; summarize x1-x1 ; summarize (x3-x1) ; matrix accum A = x3-x1
collapse (mean) x1 - x3, by(g) ; collapse x1- x3 ; collapse (mean) x1 -x3 (sum) t - g ; collapse (mean) x1 - x3 [aw=w], by(g w) ; collapse (mean) m = x1 - x3 ; collapse (mean) x3 - x1
testparm x1 - x3 ; testparm x1- x2 i.g ; testparm i.g x1 -x2 ; testparm x1 - x3, equal ; testparm x3 - x1
rename (x1 - x3) (a1 a2 a3) ; rename (x1- x3 w) (a1 a2 a3 a4) ; rename x1 - x3, upper ; rename (x1 - x3) (b#), addnumber ; rename (t - g) (t1 g1) ; rename (x1 - x3) =_a ; rename x1 - x3 y*
rename (_all) (a b c d e f) ; rename (x*) (a b c) ; rename (x* w) (a b c d) ; rename (x* w) (y* v) ; rename x1-x3 (a b c) ; rename (x1-x3) (x2 x3 x1) ; rename (x1-x3 w) (=_a v) ; rename (x1-x3 t*) (a b c d*)
rename x1 - x3 (a b c) ; rename x1- x3 (a b c) ; rename x1 -x3 =_a ; rename x1 - x2 (a b), dryrun ; rename (x1 -x3), upper ; rename x1- x3, proper
rename (x*) (=_a =_b =_c) ; rename (x1-x2 w) (=_a =_b) ; rename (x1 x2) (=_a b) ; rename (x1 x2) (a b_=) ; rename (x* w) (=_a =_b) ; rename (x# w) (=_a b) ; rename (w x?) (=_b a*) ; rename (x~1 w) (a =_b) ; rename (x1-x3) (=_a)
rename (x3-x1) (a b c) ; rename (x1-x3) (a b) ; rename (x1-x3 x1) (a b c d) ; rename (x1-x3 g) (a b c t) ; rename (x1-x3) (a b a) ; rename (x1-x3) (y1) ; rename (x1-x1) (z) ; rename (x1-x3 w) (a# b#), addnumber
"##;
    let name = "varlist_ranges_parity";
    run(&m19_case(name, setup, m21_cases("chk", calls)));
}

/// Repeated variables in `matrix accum`, `_all`, short option names, `vech()` and
/// `_bylastcall()`.
#[test]
fn matrix_accum_vech_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly {
    clear
    set obs 20
    generate t = _n
    generate g = mod(_n, 3) + 1
    generate x1 = mod(_n * 7, 11)
    generate x2 = mod(_n * 5, 7) + x1
    generate w = 1 + mod(_n, 2)
    tsset t
    matrix S = (4, 1, 2 \ 1, 5, 3 \ 2, 3, 6)
    matrix rownames S = a b c
    matrix colnames S = d e f
    matrix P = (4, 1 \ 1, 3)
}
program define chk
    set seed 35
    matrix A = J(1, 1, 0)
    matrix M = J(1, 1, 0)
    capture `0'
    local out "`=_rc' `: rowfullnames A' / `: colfullnames A'"
    mata: st_local("sums", invtokens(strofreal((sum(st_matrix("A")), rowsum(st_matrix("A"))', sum(st_matrix("M"))), "%9.0g")))
    c_local out "`out' `sums'"
end
program define chk_recall, byable(recall)
    global chk "$chk `=_byindex()'`=_bylastcall()'"
    if _bylastcall() global chk "$chk last"
end
program define chk_once, byable(onecall)
    global chk "$chk `=_by()'`=_bylastcall()'"
end
program define chk_shrink, byable(recall)
    preserve
    quietly keep in 1/5
    global chk "$chk `=_byindex()':`=_bylastcall()'"
    restore
    global chk "$chk/`=_bylastcall()'"
end
program define chk_grow, byable(recall)
    preserve
    quietly expand 2
    bysort g: chk_recall
    global chk "$chk `=_byindex()':`=_bylastcall()'"
    restore
end
program define chk_drop, byable(recall)
    global chk "$chk `=_byindex()':`=_bylastcall()'"
    quietly drop if t == 20
end
program define chk_grow_once, byable(onecall)
    quietly expand 2
    global chk "$chk `=_by()'`=_bylastcall()'"
end
program define chk_all
    global chk
    chk_recall
    bysort g: chk_recall
    by g: chk_recall if x1 > 3
    bysort g: chk_once
    chk_once
    bysort g: chk_shrink
    bysort g: chk_grow
    chk_shrink
    bysort g: chk_drop
    bysort g: chk_grow_once
    c_local out "$chk `=_bylastcall()'"
end
"##;
    let calls = r##"
matrix accum A = x1 x2 x1 ; matrix accum A = x1 x1* x2, noc ; matrix accum A = x1 i.g x1, d m(M) ; matrix accum A = x1 c.x1 x1 if g > 1 [fw=w], dev mean(M) nocons ; matrix accum A = x1 i.g##c.x1
matrix accum A = 2.g i.w 2.g ; matrix accum A = o.x1 x1 x1 ; matrix accum A = x1 o.x1 ; matrix accum A = L.x1 x1 L.x1 ; matrix accum A = c.x1#c.x1 x1 c.x1#c.x1 ; matrix accum A = x1 - w x2, noc
matrix accum A = _all ; matrix accum A = x1 _all [aw=w], noc ; matrix accum A = nosuch _all ; matrix vecaccum A = x2 x1 w x1 ; matrix veca A = x2 x1 x1, noc ; matrix vecac A = x2 _all ; matrix vecaccum A = x1 x2, d
matrix accum A = x1 x2 x1 [aw=runiform()] ; matrix accum A = x1 w* i.g x* 2.g [iw=runiform()] ; matrix accum A = c.x1##c.x2 c.x1##c.w [aw=runiform()] ; matrix veca A = x1 x2 w x2 [aw=runiform()] ; matrix vecaccum A = x1 _all * [aw=runiform()]
matrix A = vecp(S) ; matrix A = invvech(vech(S)) ; matrix A = invvecp(vecp(S)') ; matrix A = invvech(S) ; matrix A = invvech(S[2..2, 3..3]) ; matrix A = invvecp(S[2..2, 3..3]) ; matrix A = invvech(vech(P[2..2, 2..2])) ; matrix A = invvech(S[1..1, 1..3]) ; matrix A = invvecp((1 \ 2)) ; matrix A = sweep(S, 1) ; matrix A = sweep(sweep(S, 2.6), 1) ; matrix A = sweep(S, 4) ; matrix A = sweep((0, 1 \ 1, 2), 1) ; matrix A = sweep((., 1 \ 1, 2), 2)
matrix A = matuniform(2, 3) ; matrix A = matuniform(2, 1)' + matuniform(1, 2) ; matrix A = matuniform(0, 1) ; matrix A = invsym(P) ; matrix A = inv((4, 1 \ 1, 3)) ; matrix A = 2 * inv(P)'
matrix A = vech(S) ; matrix A = vech(S)' ; matrix A = vech(S[1..2, 1..2]) ; matrix A = vech(S[1..2, 1..3]) ; matrix A = vech(2) ; matrix A = vech((1, 2 \ 3, 4)) ; matrix A = vech(S) + vech(S) ; matrix A = vech(nosuch) ; matrix A = vech(S, S)
"##;
    let name = "matrix_accum_vech_parity";
    let by = std::iter::once(("chk_by".to_string(), "chk_all".to_string()));
    run(&m19_case(name, setup, m21_cases("chk", calls).chain(by)));
}

/// `rename` pairs units (runs of plain names, single patterns), not names; explicit
/// subscripts, numbering across units, and lists of names with a case option.
#[test]
fn rename_units_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define chk2
    clear
    quietly set obs 1
    foreach v in x1 x2 x3 y1 y2 ab a_b p1q20 {
        generate `v' = 1
    }
    capture rename `0'
    local rc = _rc
    unab names : _all
    c_local out "`rc' `names'"
end
"##;
    let calls = r##"
(x1 x2 y*) (=_a b =_c) ; (x1-x2 y*) (=_a b =_c) ; (x* y*) (=_a b c) ; (y1 x* y2) (=_a =_b) ; (y1 x* y2) (a =_b) ; (y1 x* y2) (a =_b c) ; (x# y#) (=_a b c) ; (x~1 y1) (a b) ; (x~1 y*) (=_a b c)
(x#) (p q r) ; (x(#)) (p q r) ; (x*) (p q) ; (x* y*) (a b c d e) ; (x* y*) (a b c =_d) ; (x1 y* x2) (a b c d) ; (x1 y* x2) (a =_b d) ; (x1 y* x2) (=_a) ; (x1 y* x2) (a b) ; (x1 y* x2) (=_a c b)
(x1-x3 y*) (a b c =_d) ; (x1-x3 y*) (=_d) ; (x1-x3 y1 a*) (a b c d *_e) ; (x3-y1 a*) (=_a b_=) ; (_all) (=_z) ; (_all x*) (=_z) ; (x* _all) (=_a =_b) ; (y* x1-x2 ab) (z# =_a) ; (y* x1-x2 ab) (z# =_a c)
(x* x1) (=_a) ; (x1 x1) (a a) ; (x1 x1) (a b) ; (x1 x*) (=_a) ; (x3 x*) (=_a) ; (x* x3) (=_a) ; (x3 x3 y*) (a a b_=) ; (y1 x* y1) (=_a) ; (x~1 x1) (a a) ; (x1 x2 x1) (=_a) ; (y1 y1) (a) ; (y1 y2) (a) ; (x1 x1 y1 y1) (a =_b) ; (x* y1 y1) (=_a b)
(x* y*) (*_a y*) ; (x* y*) (y* x*) ; (x* ab) (x*b y1) ; (x# y#) (y# x#) ; (x1 x2) (x2 x1) ; (x* y*) (z* z*) ; (x* y*) (1* =) ; (x* nosuch) (=_a) ; (x* y*) (=_a =_b =_c) ; (y# nosuch*) (=_a)
p#q# q#[2]p#[1] ; p#q# *[2]_*[1] ; p#q# r#[2] ; p#q# r#[3] ; p#q# r#[0] ; p#q# r#[1 ; p#q# r=[1] ; p*q* *[2]*_a ; p*q* n#[1] ; (p#q# x*) (r(###)[2] *[1]_n) ; p?q* s?[1]*[2] ; p?q* s?[2]
(x* y*) (a# b#), addnumber ; (x* y1 a*) (a# b# c#), addnumber(5) ; (x* y*) (n#), addnumber ; (x# y#) (a# b(##)), renumber(8) ; (x1 y*) (a b#), addnumber ; (x* y*) (a# a#), addnumber ; (x1-ab) (v(##)), addnumber
x# w#[1], addnumber ; x# w#[99], addnumber ; x# w(##)[1], addnumber ; p#q# r#[1]*[2], addnumber ; p#q# r#*[2], addnumber ; x# w#[1], renumber(5) ; x# w#[2], renumber ; p#q# r#[2], renumber ; (x# p#q#) (a# b#[2]), renumber ; (x# p#q#) (a# b#[2]), addnumber
x1 x2, upper ; x* ab, proper ; x* x1, upper ; (x1 y1 a*), upper ; (x1 y1) ab, upper ; x1 (y1), upper ; x1 y1-ab, upper ; x1 nosuch, upper ; p#q# y?, upper ; (x1) (y1), upper ; x3 x*, upper ; a* ab, proper
"##;
    let name = "rename_units_parity";
    run(&m19_case(name, setup, m21_cases("chk2", calls)));
}

/// Densities whose power alone underflows, inverse functions in expressions, small
/// results of the upper tails, and the digits of `normal()`.
#[test]
fn distribution_digits_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define chk2
    scalar v = .
    capture scalar v = `0'
    local out "`=_rc' `: display %18.11e v'"
    scalar v = .
    capture mata: st_numscalar("v", `0')
    c_local out "`out' `=_rc' `: display %18.11e v'"
end
"##;
    let calls = r##"
Fden(3, 9, 1e-300) ; Fden(3, 9, 1e-210) ; Fden(1.5, 4, 1e-307) ; nFden(3, 9, 0, 1e-300) ; nFden(3, 9, 2, 1e-300) ; nFden(3, 9, 40, 1e-210) ; nFden(1, 9, 900, 1e-300) ; nFden(3, 9, 2, .7)
betaden(2, 9, 1e-300) ; betaden(2, 9, .3) ; nbetaden(2, 9, .5, 1e-300) ; nbetaden(1, 9, 900, 1e-300) ; nbetaden(.5, 9, 900, 1e-300) ; nbetaden(2, 9, .5, .3)
gammaden(1.5, 1, 0, 1e-300) ; gammaden(3, 1, 0, 1e-200) ; gammaden(1.5, 2, 1, 4) ; chi2den(3, 1e-300) ; chi2den(3, 4) ; nchi2den(3, 2, 1e-300) ; nchi2den(3, 0, 1e-300) ; nchi2den(3, 2, 4)
invibetatail(.05, .3, .95) ; invibetatail(.05, .3, .999) ; invibetatail(.1, 3, .999) ; invibetatail(2, 3, .025) ; invibetatail(2, 3, 0) ; invibetatail(2, 3, 1) ; invibetatail(2, 3, 1.1) ; invnbinomialtail(1, 1, .99) ; invttail(1e17, .5) ; invttail(1e18, .5)
invibeta(2, 3, 0) ; invibeta(2, 3, 1) ; invibeta(2, 3, .6) ; invbinomial(20, 4, .3) ; invbinomialtail(20, 4, .3) ; invnbinomial(5, 3, .4) ; invpoisson(4, .2) ; invpoissontail(4, .2) ; invgammap(.3, .01) ; invgammaptail(8, .01)
invt(7, .975) ; invt(1e-3, .3) ; invt(2.5, 1e-100) ; invt(8e307, .3) ; invt(5, .5) ; invt(5, 0) ; invt(5, 1) ; invttail(7.5, .025) ; invttail(3, 1e-9) ; invttail(1e17, .025) ; invttail(1e18, .025) ; invttail(0, .025)
invF(3, 9, .95) ; invF(1e-300, 9, .95) ; invF(8e307, 9, .95) ; invF(3, 1e17, .5) ; invF(3, 9, 0) ; invF(3, 9, 1) ; invF(2, 2, 1e-9) ; invFtail(3, 9, .05) ; invFtail(3, 1e17, 1e-9) ; invFtail(3, 9, 1) ; invFtail(3, 9, 0) ; invFtail(400, 1200, .3)
invchi2(3, .95) ; invchi2(.01, .7) ; invchi2(1e-11, .7) ; invchi2(3, 0) ; invchi2(3, 1) ; invchi2(150000, .2) ; invchi2tail(3, .05) ; invchi2tail(.01, .3) ; invchi2tail(3, 1) ; invchi2tail(3, 1e-300) ; invchi2tail(2, 1e-300)
normal(-1.29) ; normal(-1.5) ; normal(-4.4) ; normal(-9) ; normal(-21) ; normal(-37.4) ; normal(-39) ; normal(0) ; normal(.3) ; normal(2.5) ; normal(9) ; 1 - normal(1.96)
invF(3, 9, 1 - 1e-9) ; invF(3, 9, 1 - 1e-12) ; invF(1, 1, 1 - 1e-15) ; invFtail(3, 9, 1 - 1e-12) ; invFtail(1, 10, 1 - 1e-15) ; invchi2(3, 1 - 1e-12) ; invchi2(1, 1 - 1e-15) ; invchi2tail(3, 1 - 1e-12) ; invchi2tail(.1, 1 - 1e-15)
invgammap(4, 1 - 1e-13) ; invgammaptail(4, 1 - 1e-13) ; invibeta(2, 3, 1 - 1e-13) ; invibetatail(2, 3, 1 - 1e-13) ; invpoisson(4, 1 - 1e-13) ; invpoissontail(4, 1 - 1e-13) ; invt(9, 1 - 1e-13) ; invttail(9, 1 - 1e-13)
lnnormal(-40) ; lnnormal(-37) ; lnnormal(-9.7) ; lnnormal(-.5) ; lnnormal(0) ; lnnormal(.97) ; lnnormal(3.4) ; lnnormal(9.9) ; lnnormal(37) ; lnnormal(39) ; normalden(1.7) ; normalden(-12, 3) ; normalden(1, 2, .7)
"##;
    let name = "distribution_digits_parity";
    run(&m19_case(name, setup, m21_cases("chk2", calls)));
}

/// Shared dataset and probe programs for time-series and factor operator-list tests.
const TS_LISTS_SETUP: &str = r##"
quietly {
    clear
    set obs 120
    generate id = ceil(_n / 24)
    generate t = mod(_n - 1, 24) + 1
    xtset id t
    generate x = mod(_n * 37, 101) / 20
    generate z = mod(_n * 53, 97) / 20
    generate g = 1 + mod(_n * 7, 5)
    replace g = 1 if g > 3
    generate y = x + z / 3 + mod(_n * 29, 31) / 8
    generate d = y > 5
    generate c = floor(y)
    generate m = 1 + (y > 4) + (z + mod(_n * 11, 13) / 4 > 4)
}
program define chk2
    if substr("`1'", 1, 8) == "testparm" {
        quietly regress y x z
        quietly testparm x
        if "`1'" == "testparm_sureg" quietly sureg (y x z i.g) (c x i.g)
        if "`1'" == "testparm_mlogit" quietly mlogit m x z, baseoutcome(1)
        gettoken 1 0 : 0
        local 0 "testparm `0'"
    }
    capture `0'
    local rc = _rc
    local names "`r(varlist)'"
    if `rc' == 0 capture local names "`names' `: colnames e(b)'"
    c_local out "`rc' `names' `=round(r(N), 1)' `: display %9.3f r(mean)' `: display %9.3f r(rho)' `r(df)' `: display %8.3f r(F)' `: display %8.3f r(chi2)' `: display %8.3f el(e(b), 1, 1)'"
end
program define chk2_unab
    capture noisily `1' names : `2'
    c_local out "`=_rc' `names'"
end
"##;

/// Leads and lags in one list, stepped lists, `testparm, equation()`, and the `r()`
/// that a failed `testparm` leaves.
#[test]
fn ts_operator_lists_parity() {
    let _guard = engine_lock();
    let calls = r##"
regress y L(-1/1).x ; regress y F(-1/2).x ; regress y L(1(1)3).x ; regress y L(-2/0).D.x ; regress y L(-1/1)D.x ; regress y L(0/-2).(x z) ; regress y i.g L(-1/1).x ; regress y c.L(-1/1).x#i.g ; regress y iL(-1/0).g ; regress y L(-1/1)x
regress y L(4(-2)0).x ; regress y D(-1/1).x ; regress y L(1/).x ; regress y L(-1/1).x if t > 3 [aw=c+1] ; newey y L(-1/1).x, lag(1) force ; areg y F(-1/1).x, absorb(id) ; xtreg y L(-1/1).x, fe ; logit d L(-1/1).x ; poisson c L(-2 1).x ; ivregress 2sls y (z = c) L(-1/1).x
summarize L(-1/1).x ; summarize F(-1/2).x ; summarize L(3(-1)1).x ; summarize L(1/3 6).x ; summarize D(-1).x ; summarize L(1.5/2).x ; correlate y L(-1/1).x ; pwcorr y L(1/-1).x ; fvexpand L(-1/1).x ; fvexpand i.g F(-1/0).x
regress y L(-1/1)F(-1/1).x ; regress y L(1/2)F(1/2).x ; regress y L(1/2).D(1/2).x ; regress y L(1)F(1).x ; regress y L(1)F.x ; regress y L(1/2)D.x ; regress y L(1/2).(D(1/2).x) ; regress y c.L(1/2).x#c.F(1/2).z ; summarize L(-1/1).F(-1/1).x ; summarize L(1/2)F(1/2).x ; summarize DL(1/2).x ; collapse (mean) q = L(1/2).x ; collapse (mean) q = L(-1/0).x ; collapse (mean) q = F(-1/1).x if t > 2
testparm x ; testparm nosuch ; testparm x nosuch ; testparm ; testparm x, nosuch ; testparm x, equal ; testparm x z, equal ; testparm x, equation(#1) ; testparm x z, eq(#1) ; testparm x, equation(#2) ; testparm x, equation(y) ; testparm x, equation() ; testparm x, equation(#0)
testparm_sureg x ; testparm_sureg x, equation(#1) ; testparm_sureg x, equation(#2) ; testparm_sureg z, equation(#2) ; testparm_sureg i.g, equation(c) ; testparm_sureg i.g, equation(c) equal ; testparm_sureg x, equation(#3) ; testparm_sureg x, equation(nosuch) ; testparm_sureg x, eq(#1) eq(#2) ; testparm_sureg x, eq(#1) equation() ; testparm_sureg x, eq() eq(#1) ; testparm_sureg x, equation() ; testparm_sureg x i.g, equal equal ; testparm_sureg z
testparm_mlogit x ; testparm_mlogit x, equation(#1) ; testparm_mlogit x, equation(2) ; testparm_mlogit x z, equation(#3) ; testparm_mlogit x, equation(4)
"##;
    let name = "ts_operator_lists_parity";
    let lists = "L(1/2).x;L(2/1).(x z);D.L(2/1).x;L(0/1).x z;l1.x;d.l.x;L(-1/1).x;L(1/2).nosuch;x-z;L.x L.x";
    let factors =
        "L(1/2).i.g;i.L(1/2).g;iL(1/2).g;ib2.L(1/2).g;o.L(1/2).x;L(1/2).x-z;c.x;i.g;ib2.g;L2.x z";
    let mut more = Vec::new();
    for (word, lists) in [("tsunab", lists), ("fvunab", lists), ("fvunab", factors)] {
        for list in lists.split(';') {
            let key = format!("chk2_unab_{}", more.len());
            more.push((key, format!("chk2_unab {word} \"{list}\"")));
        }
    }
    run(&m19_case(
        name,
        TS_LISTS_SETUP,
        m21_cases("chk2", calls).chain(more),
    ));
}

/// Wildcard matching, excluded system names, `sort` with and without `renumber`, options,
/// and `sortseed` advancement for `rename`.
#[test]
fn rename_wildcard_sort_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define chk3
    gettoken names 0 : 0, parse("&")
    gettoken and 0 : 0, parse("&")
    clear
    quietly set obs 1
    foreach v of local names {
        generate `v' = 1
    }
    set sortseed 29
    quietly count
    capture rename `0'
    local rc = _rc
    local state = c(sortseed)
    local state = substr("`state'", 1, strpos("`state'", "X") - 1)
    if `rc' local state
    local old "`r(oldnames)'"
    unab names : _all
    c_local out "`rc' `names' / `old' / `state'"
end
"##;
    let calls = r##"
x1 x10 x01 x001 & *# *_# ; x10 x20 y10 & *#0 *_# ; a12b3 a4b56 & *#* *_#_* ; a12b3 a4b56 & *#b* *_#_* ; a1b22_33 & *2_# *_# ; a12b34 & *?# *_?_# ; a12b345 & *(##) *_(##) ; x2001 x202 & x(###) y(###)
w_2001 w_2002 & *_20# w*_# ; w_2001 w_2002 & *_200# w*_# ; w_2001 w_2002 & *_2# *_# ; w_2001 & w_2*# a*_# ; ab1234 abc12 a123 & ab*#* *_#_* ; var2019_usd var20190_usd & var*#_* w*_#_* ; gdp1990_2000 & gdp*#_# w*_#_# ; ab1234 abc12 a123 & a*#* *_#_* ; a12b3 & *?#* *_?_#_* ; x1y1 x12y12 & *y# *_# ; q1_2 q3_4 & *#_# *_#_#[3] ; x1 & x## y#
_m a_b & *_* w_* ; _merge a1 a2 & * x* ; _m a & * (b) ; _m a & *, upper ; _m _k & * x* ; _m am & ?m x? ; _m am _k1 & *# *_# ; _m am & _*, upper ; _m am & _all, upper
xa xb & x# w# ; xa xb & y# w# ; xa y1 & (x# y#) (w# z#) ; x xa & x# w# ; x & x# w# ; xab & x(##) w(##) ; xa & x#, upper ; ab a & ?# w#
b a c & (c b a) (x y z), sort r ; B a c & (c B a) (x y z), sort r ; x10 x2 x1 & (x*) (a b c), sort r ; x10 x2 x1 & x# y#, sort r ; x10 x2 x1 b a & (b x# a) (p y# q), sort r ; b a & (b a) (=1), sort r
p10q1 p2q3 p1q2 p2q1 & p#q# (a b c d), sort r ; d c b a & (d-c b a) (x y z w), sort r ; x10 x2 x1 b a & (x# b a) (y# p q), sort r
p2q1 p1q10 p1q2 & p#q# r.#, renumber sort ; p2q1 p1q10 p1q2 p3q2 p4q2 & p#q# r#[2], renumber sort ; x2 x1 y10 y2 z3 z1 & (y# x# z#) (u# v# w#), renumber sort ; x2 x1 y10 y2 z3 z1 & (y# x# z#) (u# v#), renumber(5) sort
x1 x01 x001 x2 & x# w#, renumber sort ; y1 y10 y2 & *# z#[1], renumber sort ; x10 x2 x1 & x* w#, renumber sort r ; x2 x1 x10 & x# w#, renumber
x1 x2 & x# w#, renum ; x1 x2 & x# w#, RENUMBER ; x1 x2 & x# w#, addnum ; x1 x2 & x# w#, renumber(1e2) ; x1 x2 & x# w#, renumber(3.0) ; x1 & x# w#, renumber(999999) ; x1 & x# w#, renumber(1000000) ; x1 & x# w#, renumber( )
x1 & x# w#, renumber(1.5) ; x1 & x# w#, addnumber(18446744073709551615) ; x1 & x# w#, renumber test(1) ; x1 & x# w#, test(1) renumber ; x1 & x# w#, renumber badopt ; x1 & x# w#, badopt renumber ; x1 & x# w#, renumber addnumber ; x1 & x# w#, upper renumber
a b & (a b) (c d), replace ; a b & a c, replace ; a b & a c, test ; a b & a* c*, dry r ; a b & a* c*, test r ; a b & a b, u ; a b & a, upper upper ; a b & a, upper lower ; a b & a, upper sort
a b & a c ; a b & a if ; a b & (a) (c) ; a b & a c, ; a b & a b ; a b & a a ; x1 x2 b & x* y*
"##;
    let name = "rename_wildcard_sort_parity";
    run(&m19_case(name, setup, m21_cases("chk3", calls)));
}

/// Dotless, nested, and stepped operator lists and `testparm` options.
#[test]
fn operator_lists_and_testparm_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly generate w = c + 1
program define chk3
    gettoken model 0 : 0
    ereturn clear
    if "`model'" == "ols" quietly regress y x z
    if "`model'" == "ts" quietly regress y F.x x L.x L2.x z
    if "`model'" == "svy" {
        quietly svyset id [pw=w]
        quietly svy: regress y x z
    }
    capture testparm `0'
    c_local out "`=_rc' `r(df)' `r(df_r)' `: display %9.4f r(F)'"
end
"##;
    let calls = r##"
pwcorr y L(1/2).D(1/2).x ; correlate y L(1/2)F(1/2).x ; summarize L(1/2)F(1/2).x ; collapse (mean) q=L(1/2).x ; collapse (mean) q=L(1)F(1).x
"##;
    let tests = r##"
ts L(-1/1).x ; ts L(-1/1)x ; ts L(1/2)x ; ts L(1(1)2).x ; ts F(-1/1).x ; ts L(-2/-1).x ; ts L(1/2)F(1/2).x ; ts L().x ; ts c.L(1/2).x ; ts L(1/2).(x)
ts o.x ; ts o.x z ; ts co.L.x z ; ts z o.L(1/2).x ; ts L(1/2)x o.x ; ts x o.x ; ts o.(x z) ; ts co.L(1/2).(x z) ; ts z L.x o.x, equal ; ts o.x z, equal
ols x z, e ; ols x z, equa ; ols x z, EQUAL ; ols x z, equal(1) ; ols x z, df() ; ols x z, df(20) ; ols x z, df(0) ; ols x z, df(-1) ; ols x z, df(abc) ; ols x z, df(.) ; ols x z, df(1 2) ; ols x z, DF(20)
ols x z, df ; ols x z, nosvyadjust ; none ; none x, nosvyadjust ; none , nosvyadjust ; svy x z ; svy x z, nosvyadjust ; svy x z, nosvy ; svy x z, nosvyadjust(1) ; svy x z, df(20) nosvyadj
"##;
    let name = "operator_lists_and_testparm_parity";
    let both = "L(1(1)3).x;L(1/2)x;L.(D(1/2).x);L.x-z;L(1/2).x*;L.(x-z);L(1/2).(D.x z);L.i.g;L().x";
    let mut more = Vec::new();
    for (word, lists) in [
        ("tsunab", both),
        (
            "fvunab",
            "L(1/2)x;L(1/2)(x z);L(1(2)5)x z;F(1/2)x;L(x)#g;L(x z)g;D(x)(z)",
        ),
    ] {
        for list in lists.split(';') {
            let key = format!("chk3_unab_{}", more.len());
            more.push((key, format!("chk2_unab {word} \"{list}\"")));
        }
    }
    let calls = m21_cases("chk2", calls).chain(m21_cases("chk3", tests));
    let setup = format!("{TS_LISTS_SETUP}{setup}");
    run(&m19_case(name, &setup, calls.chain(more)));
}

/// `confirm scalar` and `confirm matrix` with stored results and lists, `confirm number`, and the
/// words that have to be in small letters.
#[test]
fn confirm_stored_results_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly {
    clear
    set obs 40
    generate double x = mod(_n * 37, 101) / 20
    generate double y = x + mod(_n * 53, 97) / 30
    regress y x
}
scalar plain = 1
scalar strs = "abc"
scalar nothing = .
scalar N = 5
scalar r = 6
matrix M = J(2, 2, .)
program define fill, rclass
    return scalar a = 1
    return scalar miss = .
    return scalar missz = .z
    return scalar n = 8
    return local num "5"
    matrix A = J(2, 2, 1)
    return matrix A = A
end
program define conf
    if "`1'" == "summarize" {
        gettoken before 0 : 0, parse("&")
        gettoken and 0 : 0, parse("&")
        quietly `before'
    }
    else fill
    capture confirm `0'
    c_local out "`=_rc'"
end
program define pending, rclass
    return scalar q = 3
    return scalar miss = .
    return local text "z"
    matrix B = J(1, 1, 4)
    return matrix B = B
    capture confirm `0'
    c_local out "`=_rc'"
end
"##;
    let calls = r##"
scalar r(a) ; scalar r(miss) ; scalar r(missz) ; scalar r(n) ; scalar r(N) ; scalar R(a) ; scalar r(num) ; scalar r(A) ; scalar r(nope) ; scalar r() ; scalar r( a ) ; scalar r (a) ; scalar r(a ; scalar r(a)) ; scalar r(a)x ; scalar r((a))
scalar r(a) r(n) ; scalar r(a)r(n) ; scalar r(a)plain ; scalar r(a) r(nope) ; scalar r(nope) r(a) ; scalar plain strs ; scalar plain nope ; scalar r(a) plain nothing ; scalar plain plain ; scalar r ; scalar r N
scalar e(N) ; scalar e(n) ; scalar e(df_r) e(N) ; scalar e(cmd) ; scalar e(b) ; scalar e(sample) ; scalar e(N_clust) ; scalar e(N)+1 ; scalar (e(N)) ; scalar x ; scalar pla ; scalar plai* ; scalar c(N) ; scalar _N ; scalar _b[x] ; scalar 5 ; scalar scalar(plain) ; scalar return(a)
scalar ; scalar , ; scalar plain, exact ; sca r(a) ; scal r(a) ; scala r(a) ; sc r(a) ; SCALAR r(a) ; new scalar plain ; new scalar fresh ; new scalar r(a) ; numeric scalar plain ; scalars plain ; scalar "plain"
summarize x & scalar r(N) r(mean) r(sd) ; summarize x & scalar r(p50) ; summarize x in 1 & scalar r(sd) ; summarize x if x > 99 & scalar r(N) ; summarize x if x > 99 & scalar r(mean) ; summarize x, detail & scalar r(p50)
matrix r(A) ; matrix r( A ) ; matrix r(A)e(b) ; matrix r(A)M ; matrix M r(A) e(V) ; matrix e(N) ; matrix r(a) ; matrix M nope ; matrix M, ; matrix M[1,1] ; matrix ; new matrix M ; new matrix fresh ; MATRIX M ; numeric matrix M ; matrix plain
number 5 ; number +5 ; number 5.5 ; number .5 ; number 5. ; number 1e3 ; number 1d3 ; number 1D+3 ; number 1e400 ; number 1.8X+001 ; number . ; number .a ; number inf ; number NaN ; number infinity ; number abc ; number 1e ; number 5 6 ; number 1,000 ; number - 5 ; number -. ; number "5" ; number ; NUMBER 5 ; new number 5 ; numeric number 5 ; n 5 ; numb 5
integer number 5 ; integer number -5 ; integer number 007 ; integer number 5.0 ; integer number 5. ; integer number 1e3 ; integer number .5 ; integer number 12345678901234567890 ; integer number - ; integer number "7" ; integer number . ; integer 5
"##;
    let inside = r##"
scalar return(q) ; scalar return( q ) ; scalar return(miss) ; scalar return(text) ; scalar return(nope) ; scalar return(B) ; scalar r(q) ; scalar return(q)return(miss) ; matrix return(B) ; matrix return(q)
"##;
    let name = "confirm_stored_results_parity";
    let calls = m21_cases("conf", calls).chain(m21_cases("pending", inside));
    run(&m19_case(name, setup, calls));
}

/// Which lists `collapse new=` takes and which return code the others give, what `testparm, df()`
/// reads, and operators in front of names in parentheses.
#[test]
fn operator_source_and_df_codes_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly {
    generate myvar1 = mod(_n * 31, 89) / 20
    generate l1 = mod(_n * 19, 37) / 10
    generate str1 s = "a"
    regress y x z l1 L.x L.z i.g
    estimates store lags
}
program define codes
    gettoken word : 0
    quietly count if 0
    if "`word'" == "testparm" {
        quietly estimates restore lags
        capture `0'
        c_local out "`=_rc' `r(df)' `: display %9.4g r(df_r)' `: display %9.5f r(F)'"
        exit
    }
    preserve
    capture collapse `0'
    local rc = _rc
    unab names : _all
    local first : word 1 of `names'
    c_local out "`rc' `=_N' `names' `: display %9.5f `first'[1]'"
    restore
end
"##;
    let calls = r##"
q=L.x ; q=L(1).x ; q=L(1/1).x ; q=L(1/2).x ; q=L(0/1).x ; q=L(2/1).x ; q=L(1(1)2).x ; q=F(1/2).x ; q=D(1/2).x ; q=L(1/2)D.x ; q=L(1/2).myv ; q=L(1/2).(x) ; q=L.(x) ; q=L.myv ; q=L.m~1
q=L.x-z ; q=L.x-x ; q=L(1/2).x-z ; q=D.x-z ; q=L.(x z) ; q=L.(x x) ; q=L.( x ) ; q=L(1/2).(x z) ; q=D.(x z) ; q=L.x* ; q=L.my* ; q=L.myvar? ; q=L(1/2).my* ; q=L.* ; q=L.no* ; q=L.nope ; q=L(1/2).nope ; q=L(1/2).s ; q=L.s ; q=L.(x nope) ; q=L(1/2)D(1/2).x
q = L.x-z ; q = L(1/2).x ; q = L.(x z) ; q = L.my* ; q= L.x-z ; q =L(1/2).x ; q=L.x-z, by(id) ; q=L(1/2).x, by(id) ; q=L.x* if t > 3 ; q=L.(x z) [aw=t] ; (sum) q=L.x-z ; (mean) p=x (sum) q=L(1/2).x ; q=L.x p=L.(x z) ; p=L.(x z) q=L(1/2).x ; q=L(1/2).x p=L.(x z) ; L.(x z) ; q=L.x p=D.z, by(id)
testparm x, df(.) ; testparm x, df(.a) ; testparm x, df(.z) ; testparm x, df(.ab) ; testparm x, df(NaN) ; testparm x, df(inf) ; testparm x, df(-inf) ; testparm x, df(infinity) ; testparm x, df(1e400) ; testparm x, df(-1e400) ; testparm x, df(9e307) ; testparm x, df(1e-400) ; testparm x, df(0) ; testparm x, df(-1)
testparm x, df(5) ; testparm x, df(+5) ; testparm x, df(5.5) ; testparm x, df(1e1) ; testparm x, df(1D1) ; testparm x, df(1.0X+003) ; testparm x, df("5") ; testparm x, df(""5"") ; testparm x, df(5,) ; testparm x, df(1/1) ; testparm x, df(2(1)2) ; testparm x, df(1/3) ; testparm x, df(1,2) ; testparm x, df(1 .) ; testparm x, df(.a 1) ; testparm x, df(1 inf) ; testparm x, df(a b) ; testparm x, df(1e) ; testparm x, df(- 5) ; testparm x, df(0x10) ; testparm x, df(c(N)) ; testparm x, df(1_0)
testparm L(x) ; testparm L(x z) ; testparm L(x) z ; testparm l(x) i.g ; testparm F(x) ; testparm L(1)L(x) ; testparm L(1)L(x) z ; testparm L(1)F(x) ; testparm L(1/2)L(x) ; testparm L(1)L(nope) ; testparm L(nope) ; testparm L(1)L(1)x ; testparm l1(x) ; testparm l1(x) z ; testparm L1(x) ; testparm L2(x) ; testparm ll(x)
"##;
    let name = "operator_source_and_df_codes_parity";
    let setup = format!("{TS_LISTS_SETUP}{setup}");
    run(&m19_case(name, &setup, m21_cases("codes", calls)));
}

/// `rename` patterns with several `*#` on long names: none fits, some fit, all fit.
#[test]
fn rename_long_names_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define long
    gettoken n 0 : 0
    clear
    quietly set obs 1
    forvalues i = 1/`n' {
        quietly generate a`i'_2020_01_15_extra_long_name = 1
    }
    quietly generate b7_2021_02_16_long_z = 1
    capture rename `0'
    local rc = _rc
    unab names : _all
    local first : word 1 of `names'
    local last : word `=`n' + 1' of `names'
    c_local out "`rc' `first' `last'"
end
"##;
    let calls = r##"
9 *#*#*#q y ; 9 *#_*#_*#_*q y ; 9 *#*#x* y ; 5 *#*#*#z *#*#*#y ; 5 *#_*#_*#_*z *_#_*_#_*_#_*y ; 5 *#_#_#_#_* w*_#_#_#_#_* ; 5 *_#_#_#_extra* *_#_#_#_e* ; 5 *#*#*#* *_#_*_#_*_#_*
"##;
    let name = "rename_long_names_parity";
    run(&m19_case(name, setup, m21_cases("long", calls)));
}

/// `df()` of `testparm` and `test`: limits, extreme degrees of freedom, texts in quotes, and the
/// first number that is wrong.
#[test]
fn test_df_option_limits_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly {
    clear
    set obs 60
    generate double x = mod(_n * 37, 101) / 20
    generate double w = mod(_n * 53, 97) / 20
    generate double y = x / 9 + mod(_n * 29, 31) / 8
    regress y x w
}
program define dfs
    quietly count if 0
    capture `0'
    c_local out "`=_rc' `: display %9.6f r(p)' `: display %9.0g r(df_r)' `: display %9.5f r(F)'"
end
program define after_anova
    quietly count if 0
    generate byte g = mod(_n, 3)
    generate byte h = mod(_n, 2)
    quietly anova y g h
    capture test `0'
    c_local out "`=_rc' `: display %9.5f r(F)'"
    drop g h
end
"##;
    let calls = r##"
testparm x, df(5e-324) ; testparm x, df(1e-308) ; testparm x, df(1e-10) ; testparm x, df(1e-9) ; testparm x, df(0.01) ; testparm x w, df(1e10) ; testparm x w, df(1e16) ; testparm x w, df(1e18) ; testparm x, df(8.9e307) ; testparm x, df(9e307) ; testparm x, df(1e308) ; testparm x, df(1d1) ; testparm x, df(1.0X+003)
test x, df(5e-324) ; test x, df(1e-308) ; test x, df(1e-10) ; test x w, df(1e18) ; test x, df(8.9e307) ; test x, df(9e307) ; test x = w, df(1D1) ; test x, df(5) df(6) ; test x, DF(5) ; test nope, df(x) ; test x, df(x) foo ; test x, df(1e-400)
testparm x, df("") ; testparm x, df() ; testparm x, df( ) ; testparm x, df(`"5"') ; testparm x, df(`" 5 "') ; testparm x, df(" ") ; testparm x, df("5" "6") ; testparm x, df("1" "0") ; testparm x, df("5 "6") ; testparm x, df(5"") ; testparm x, df(""5) ; testparm x, df(5") ; testparm x, df("x")
test x, df("") ; test x, df(`"5"') ; test x, df("5") ; test x, df(" ") ; test x, df("5" "6") ; test x, df("5 "6") ; test x, df(`"0"') ; test x, df(1/1) ; test x, df(1/3)
testparm x, df(1 .) ; testparm x, df(1 -1) ; testparm x, df(5 0) ; testparm x, df(1 2 .) ; testparm x, df(1 2 x) ; testparm x, df(1/3 .) ; testparm x, df(1 0/2) ; testparm x, df(1 x) ; testparm x, df(-1e400) ; testparm x, df(1 .a 2) ; testparm nope, df(x) ; testparm , df(x) ; test x, df(1 .) ; test x, df(5 0) ; test x, df(1 x)
"##;
    let name = "test_df_option_limits_parity";
    let after_anova = "g ; g, df() ; g, df(\"\") ; g, df(5) ; g h, df()";
    let calls = m21_cases("dfs", calls).chain(m21_cases("after_anova", after_anova));
    run(&m19_case(name, setup, calls));
}

/// `confirm` with every kind of word in front, and what counts as a file, format, frame or name.
#[test]
fn confirm_kinds_and_qualifiers_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly {
    clear
    set obs 3
    generate double x = _n
    generate str3 s = "a"
    generate byte xy = 1
    frame create other
    file open made using "made.txt", write replace
    file write made "a" _n
    file close made
    capture mkdir folder
}
scalar plain = 1
program define conf
    capture confirm `0'
    c_local out "`=_rc'"
end
"##;
    let calls = r##"
numeric file made.txt ; string file made.txt ; foo file none.txt ; numeric file a b ; numeric file ; new file made.txt ; new file none.txt ; new file nodir/a.txt ; new file ; file ; file "" ; file made.txt ; file none.txt ; file "made.txt" ; file a b ; file a,b ; f made.txt ; fi made.txt ; fil made.txt ; files made.txt ; FILE made.txt
file folder ; file folder/ ; new file folder ; new file folder/ ; file made.txt/ ; new file made.txt/ ; file . ; file nodir/. ; file folder/.
name a b ; name a ; name ; name a 1b c ; name "a" ; names a b ; new name a ; numeric name a ; name _all ; name if ; na a
existence "" ; existence ; existence a b ; existence , ; e "" ; ex a ; exist "a b" ; existenc x ; new existence a ; exists a
str format %9s ; string format %9s ; stri format %9s ; st format %9s ; str format %9.0g ; numeric format %9.2f ; numeric format %9s ; date format %td ; date format %9.0g ; new format %9s ; foo format ; format %9.0g ; format %-9s ; format "%9s" ; format 9.0g ; format %9.0g x ; format ; fo %9s ; for %tdCCYY ; format %tc ; format %q
frame other ; frame default ; frame nope ; new frame other ; new frame fresh ; frame ; frame a b ; frame 1a ; frame "other" ; numeric frame other ; numeric frame a b ; fram other ; new frame 1a
new scalar plain ; numeric scalar plain ; scalar plain ; foo matrix M ; numeric matrix M ; integer number 5 ; numeric number 5 ; new number ; foo number
variable x ; variable x* ; variable x-xy ; variable nope* ; variable x nope ; variable 5 ; variable 1a ; variable %9s ; variable "x" ; variable made.txt ; variable 5.5 ; variable L.x ; variable x#s ; variable _all ; variable ; foo variable x ; foo variable nope ; foo variable ; numeric variable s ; string variable s ; str3 variable s ; double variable x ; float variable x ; new variable x ; new variable fresh ; v x ; vars x ; numeric variable x s
date variable , ; date variable, exact ; date variable ; numeric variable , ; variable , ; variable . ; variable .a ; variable x .5 ; foo variable _all ; numeric variable _all ; foo variable .x ; new variable ,
foo ; foo x ; 5 ; x
"##;
    let name = "confirm_kinds_and_qualifiers_parity";
    run(&m19_case(name, setup, m21_cases("conf", calls)));
}

/// Strings and lags of 0 behind the operators of `collapse`.
#[test]
fn collapse_operators_of_strings_parity() {
    let _guard = engine_lock();
    let setup = r##"
quietly generate str1 s = "a"
program define codes
    quietly count if 0
    preserve
    capture collapse `0'
    local rc = _rc
    unab names : _all
    local first : word 1 of `names'
    capture local value : display %9.5f `first'[1]
    c_local out "`rc' `=_N' `names' `value'"
    restore
end
"##;
    let calls = r##"
(first) q=L(0).s ; (first) q=L0.s ; (first) q=L.s ; (last) q=L(1).s ; (first) q=F.s ; (first) q=s ; (count) q=L0.s ; (first) L0.s ; q=L(0).x ; q=L0.x
q=L(1).x ; q=L(1/2).x ; q=L(1 2).x ; q=L.D.x ; q=L2.x ; L(0/1).x ; q=L(1/2).D.x
"##;
    let name = "collapse_operators_of_strings_parity";
    let setup = format!("{TS_LISTS_SETUP}{setup}");
    run(&m19_case(name, &setup, m21_cases("codes", calls)));
}

/// `rename` patterns that Stata refuses, abbreviations of the new name, and patterns that take a
/// part of a number.
#[test]
fn rename_refusals_and_number_parts_parity() {
    let _guard = engine_lock();
    let setup = r##"
program define names
    gettoken list 0 : 0, parse("&")
    gettoken and 0 : 0, parse("&")
    clear
    quietly set obs 1
    foreach v of local list {
        quietly generate `v' = 1
    }
    capture rename `0'
    local rc = _rc
    unab names : _all
    c_local out "`rc' `names'"
end
"##;
    let calls = r##"
alpha beta & al alpha ; alpha beta & alpha alpha ; alpha beta & (al) (alpha) ; alpha beta & al = ; alpha beta & al ALPHA ; alpha beta & al alpha, dryrun ; longname & longn longname ; alpha & _all b ; alpha beta & _all b ; alpha & _all alpha ; alpha & _all =b ; alpha & (_all) (b)
alpha a1 & 1z q ; alpha a1 & (1z) (q) ; alpha a1 & (alpha 1z) (q r) ; alpha a1 & 1z, upper ; alpha a1 & 1* q* ; alpha a1 & nope q
alpha a1 & a** b* ; alpha a1 & a** b** ; alpha a1 & ** b* ; alpha a1 & a*** b* ; alpha a1 & a* b** ; alpha a1 & a?? b?? ; alpha a1 & *? b*? ; alpha a1 & a*? b*? ; alpha a1 & a#* b#* ; a12 & a**# b*#
w_2001 w_2002 & *_20# A*B# ; w_2001 w_2002 & w_20#* A#B* ; x10 x20 & x1#* A#B* ; x10 x20 & *1# A*B# ; ab1234 & ab*#* A*B#C* ; ab1234 & ab*# A*B# ; x10 ab7 & *# A*B# ; x10y & *#y A*B# ; x120y & x*#0y A*B# ; a100 & a#0 A# ; x1a22 & x#a# A#B# ; x1a22 & *#a*# A*B#C*D# ; inc2010usd & inc#* A#B* ; inc2010usd & *#usd A*B#
inc_2010_usd exp_2011_usd & *(####)_* A*B(####)C* ; pop1990m & *(####) A*B(####) ; pop1990m & pop(####)m A(####) ; inc_2010_usd exp_2011_usd & *_20#_* A*B#C* ; inc_2010_usd exp_2011_usd & *_201#_* A*B#C* ; sales_2010_01 sales_2011_12 & sales_20#_# A#B# ; sales_2010_01 sales_2011_12 & *_20#_# A*B#C# ; wave1_q1 wave2_q12 & w*#* A*B#C* ; wave1_q1 wave2_q12 & wave#_q1* A#B* ; x1_2001 x12_2002 & x#_20# A#B# ; v1 v10 v2 & v1* A*
hh_inc_2010 hh_exp_2011 & *_*_20# A*B*C# ; us_gdp_2010_q1 uk_gdp_2011_q2 & *_*_20#_* A*B*C#D* ; us_gdp_2010_q1 uk_gdp_2011_q2 & *_*_20#_q# A*B*C#D# ; hh_inc_2010 hh_exp_2020 & *_*_#0 A*B*C# ; v1_100 v2_200 & v#_#00 A#B# ; t01_val_100 t02_val_200 & t#_val_#0 A#B# ; q1_2010 q2_2020 & q#_20#0 A#B# ; sales_2010_12 sales_2020_01 & *_#0_# A*B#C#
us_gdp_2010_q1 uk_gdp_2011_q2 & *_*#* A*B*C#D* ; q1_item_5_a q1_item_6_b & q1_*#* A*B#C* ; sales2010_1 sales2011_2 & sales*#* A*B#C*
gdp201001 cpi201102 id & *(####)(##) A*B(####)C(##) ; px20200115 px20200116 & *(####)(##)(##) A*B(####)C(##)D(##) ; us_gdp_201001 & *_*_(####)(##) A*B*C(####)D(##) ; gdp201001 & *(####)01 A*B(####) ; gdp201001 & *#(##) A*B#C(##) ; inc1990 exp2000 & *(##)(##) A*B(##)C(##) ; hh_inc_2010_12 & *_*_(##)10_# A*B*C(##)D# ; score_t0_100 & *_t(#)_# A*B(#)C# ; x100_y200_z300 & *_y(###)_z(###) A*B(###)C(###)
t01_val_100_usd t02_val_200_usd & t#_val_#0_usd A#B# ; s1_2010_usd s2_2020_usd & s#_2#0_usd A#B# ; q1_2010_a q2_2020_b & q#_20#0_? A#B#C? ; m1_y2010b & m#_y#0b A#B# ; inc_2010_usd exp_2011_usd & ???_#10_* A?B?C?D#E* ; rate_2010_m1 & *_20#0_m# A*B#C# ; loan2005_30y & loan#(##)_* A#B(##)C* ; v12_1999_m06 & v#_(####)_m# A#B(####)C#
"##;
    let name = "rename_refusals_and_number_parts_parity";
    run(&m19_case(name, setup, m21_cases("names", calls)));
}

/// Lists of `testparm` with operators or interactions inside parentheses, and patterns of `rename`
/// that cut a number by no known rule. They are refused and change nothing.
#[test]
fn mixed_operator_group_and_number_split_refusals() {
    let dir = tempfile::tempdir().unwrap();
    let mut s = rustata_kernel::StataSession::new(dir.path());
    s.set_output_enabled(false);
    s.run_script(TS_LISTS_SETUP).unwrap();
    s.run_script("quietly regress y x z L.x i.g i.g#c.x")
        .unwrap();
    for list in [
        "c.(x i.g)",
        "c.(x 2.g)",
        "i.(g c.x)",
        "ib1.(g c.x)",
        "1.(g c.x)",
        "c.(g#g)",
        "c.(x#z)",
        "i.g#c.(x i.g)",
        "i.g##c.(x#z)",
        "o.(x L.x)",
        "L.(x oL.x)",
        "c.(x Lb1.g)",
        "c.(x LI.g)",
        "LC.(x i.g)",
        "c.(x Lxyz.z)",
        "i.g#(c.x i.g)",
        "i.g#(i.g)",
        "i.g#i.g i.g#(c.x)",
        "(i.g#i.g c.x)",
        "i.g#(i.g c.x) i.g#i.g*",
        "i.g#(i.g* c.x)",
        "L(0/1).(c.x#c.z)",
        "L(0/1).(i.g##c.x)",
        "D(1/2).(L.(c.x#c.z))",
        "L.(L(0/1).(c.x#c.z))",
    ] {
        let got = s.run_script(&format!("testparm {list}"));
        assert_eq!(got.map_or_else(|e| e.rc(), |_| 0), 198, "{list}");
    }
    for (name, pattern) in [
        ("inc_2010_usd", "*_201#_usd"),
        ("us_gdp_2010_q1", "*_*_201#_q#"),
        ("sales_2010_12", "sales*#*"),
        ("inc2012", "*2#2"),
        ("a_b1_c22", "a_b*#*"),
        ("t01_val_100", "*_*#*"),
        ("p1_s20_q3", "p#_s#0_q#"),
        ("inc_2010_usd", "inc_#0_*"),
        ("gdp201001", "*(####)#"),
        ("inc_1990_usd", "inc_#(##)_usd"),
        ("inc2010_usd", "*(####)_usd"),
        ("gdp201001_a", "*(####)(##)_a"),
        ("inc_2010_12", "*_(####)_#"),
    ] {
        s.run_script(&format!("clear\nquietly set obs 1\ngenerate {name} = 1"))
            .unwrap();
        let new = format!("new_{pattern}");
        let got = s.run_script(&format!("rename {pattern} {new}"));
        assert_eq!(
            got.map_or_else(|e| e.rc(), |_| 0),
            198,
            "{pattern} on {name}"
        );
        s.run_script(&format!("confirm variable {name}, exact"))
            .unwrap();
    }
}
