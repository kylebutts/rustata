//! Clean-room synthetic differential parity tests:
//! - `ivreg2` / `ivreghdfe` 2-step efficient GMM (`gmm2s`):
//!   unadjusted/robust/cluster/2-way cluster/HAC `bw(#)`/`kernel(...)`/`dkraay(#)`/`psd0`/`psda`,
//!   `small`, `noconstant`, `[fw|aw|pw]`, collinearity/factors, `partial(...)`, `endog(...)`,
//!   `orthog(...)`, `(= z1 z2)` exogenous-only overidentified GMM, `ivreghdfe, absorb(...)` with
//!   nested/non-nested clusters + `resid(...)` + `savefe`, `predict`, and exact `r(102)`/`r(506)`.
//! - `ivreg2` / `ivreghdfe` `sfirst`, `nofooter` (`nofo`), and `noheader` (`nohe`):
//!   `e(first)` 21xK1 matrix, Anderson-Rubin & Stock-Wright stats, `partial()`, `gmm2s`,
//!   `first`/`savefirst`, `ivreghdfe`, and exact option case/abbrev/duplicate error codes.
//! - `ivregress` (`2sls`, `liml`, `gmm`) & legacy `ivreg` without an `(endog = inst)` block:
//!   `unadjusted`/`robust`/`cluster`/`hac`, `small`, `noconstant`, factors & glued parens,
//!   parens in `if`, collinear/zero regressors, intercept-only, empty `()`, `[fw|aw|pw|iw]`,
//!   `predict`, `test`, `margins`, and exact `e()` scalar/macro/matrix omission parity.

use std::sync::{Mutex, MutexGuard};

use rustata_kernel::session::{StataScalar, StataSession};
use rustata_stata_test::{DiffCase, GoldenStore, live_engine_lock, run_case_from_env};

use crate::common::{counted, script_scalars};

static ENGINE_LOCK: Mutex<()> = Mutex::new(());

fn engine_lock() -> Option<MutexGuard<'static, ()>> {
    live_engine_lock(&ENGINE_LOCK)
}

fn run(case: &DiffCase) {
    run_case_from_env(case, &GoldenStore::workspace_default())
        .unwrap_or_else(|e| panic!("wave2c_m10 parity failed for {}: {e:?}", case.case_id));
}

#[test]
fn wave2c_m10_ivreg2_gmm2s_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set seed 10201
set obs 200
gen byte cl1 = 1 + mod(_n, 25)
gen byte cl2 = 1 + mod(floor((_n - 1)/10), 20)
gen byte ca = 1 + mod(_n, 2)
gen byte cb = 1 + (_n > 100)
gen byte g = 1 + mod(_n, 3)
gen int pid = 1 + floor((_n - 1)/20)
gen int tid = 1 + mod(_n - 1, 20)
gen int t = _n
gen int fw = 1 + mod(_n, 3)
gen double aw = 0.5 + mod(_n, 5)*0.4
gen double x1 = rnormal()
gen double x2 = 0.3*x1 + rnormal()
gen double x1dup = 2*x1
gen double z1 = rnormal()
gen double z2 = rnormal()
gen double z3 = rnormal()
gen double z1dup = 3*z1
gen double e = (1 + 0.5*abs(x1) + 0.8*abs(z1))*rnormal()
gen double d1 = 0.5*z1 + 0.4*z2 + 0.2*z3 + 0.2*x1 + 0.6*e + rnormal()
gen double d2 = 0.3*z1 - 0.5*z2 + 0.4*z3 + 0.4*e + rnormal()
gen double y = 1.0 + 0.8*d1 - 0.5*d2 + 0.4*x1 - 0.3*x2 + e

* 1. Unadjusted iid gmm2s & gmm2s small
ivreg2 y x1 x2 (d1 = z1 z2), gmm2s
scalar g1_b1 = _b[d1]
scalar g1_se1 = _se[d1]
scalar g1_j = e(j)
scalar g1_jp = e(jp)
scalar g1_sar = e(sargan)
scalar g1_F = e(F)
scalar g1_Fp = e(Fp)
scalar g1_r2 = e(r2)
scalar g1_r2a = e(r2_a)
scalar g1_r2c = e(r2c)
scalar g1_r2u = e(r2u)
scalar g1_rmse = e(rmse)
scalar g1_rss = e(rss)
scalar g1_ll = e(ll)
scalar g1_w11 = el(e(W), 1, 1)
scalar g1_s11 = el(e(S), 1, 1)
scalar g1_mod_ok = (`"`e(model)'"' == "gmm2s")
scalar g1_tit_ok = (`"`e(title)'"' == "2-Step GMM estimation")

ivreg2 y x1 x2 (d1 = z1 z2), gmm2 small
scalar g2_b1 = _b[d1]
scalar g2_se1 = _se[d1]
scalar g2_rmse = e(rmse)
scalar g2_F = e(F)

* 2. Robust, robust small, robust noconstant, just-id, 2-endog
ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust
scalar g3_b1 = _b[d1]
scalar g3_se1 = _se[d1]
scalar g3_bx1 = _b[x1]
scalar g3_sex1 = _se[x1]
scalar g3_j = e(j)
scalar g3_jp = e(jp)
scalar g3_no_sar = missing(e(sargan))
scalar g3_F = e(F)
scalar g3_Fp = e(Fp)
scalar g3_r2 = e(r2)
scalar g3_r2a = e(r2_a)
scalar g3_rmse = e(rmse)
scalar g3_ll = e(ll)
scalar g3_w11 = el(e(W), 1, 1)
scalar g3_w12 = el(e(W), 1, 2)
predict double pg_xb, xb
predict double pg_res, resid
scalar g3_pxb1 = pg_xb[1]
scalar g3_pres1 = pg_res[1]

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust small
scalar g4_b1 = _b[d1]
scalar g4_se1 = _se[d1]
scalar g4_rmse = e(rmse)
scalar g4_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust noconstant
scalar g5_b1 = _b[d1]
scalar g5_se1 = _se[d1]
scalar g5_j = e(j)
scalar g5_r2 = e(r2)
scalar g5_r2a = e(r2_a)
scalar g5_r2c = e(r2c)
scalar g5_r2u = e(r2u)
scalar g5_F = e(F)

ivreg2 y x1 x2 (d1 = z1), gmm2s robust
scalar g6_b1 = _b[d1]
scalar g6_se1 = _se[d1]
scalar g6_j = e(j)
scalar g6_jdf = e(jdf)
scalar g6_no_jp = missing(e(jp))

ivreg2 y x1 x2 (d1 d2 = z1 z2 z3), gmm2s robust
scalar g7_b1 = _b[d1]
scalar g7_b2 = _b[d2]
scalar g7_se1 = _se[d1]
scalar g7_se2 = _se[d2]
scalar g7_j = e(j)
scalar g7_jp = e(jp)

* 3. 1-way & 2-way cluster + small + psda
ivreg2 y x1 x2 (d1 = z1 z2), gmm2s cluster(cl1)
scalar g8_b1 = _b[d1]
scalar g8_se1 = _se[d1]
scalar g8_j = e(j)
scalar g8_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s cluster(cl1) small
scalar g9_b1 = _b[d1]
scalar g9_se1 = _se[d1]
scalar g9_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s cluster(cl1 cl2)
scalar g10_b1 = _b[d1]
scalar g10_se1 = _se[d1]
scalar g10_j = e(j)
scalar g10_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s cluster(cl1 cl2) small
scalar g11_b1 = _b[d1]
scalar g11_se1 = _se[d1]
scalar g11_F = e(F)

ivreg2 y x1 (d1 = z1 z2), gmm2s cluster(ca cb) psda
scalar g12_b1 = _b[d1]
scalar g12_se1 = _se[d1]
scalar g12_j = e(j)
scalar g12_rS = e(rankS)

* 4. AC / HAC / Parzen / dkraay
tsset t
ivreg2 y x1 x2 (d1 = z1 z2), gmm2s bw(3)
scalar g13_b1 = _b[d1]
scalar g13_se1 = _se[d1]
scalar g13_j = e(j)
scalar g13_sar = e(sargan)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust bw(3)
scalar g14_b1 = _b[d1]
scalar g14_se1 = _se[d1]
scalar g14_j = e(j)
scalar g14_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust bw(3) kernel(parzen) small
scalar g15_b1 = _b[d1]
scalar g15_se1 = _se[d1]
scalar g15_j = e(j)

xtset pid tid
ivreg2 y x1 x2 (d1 = z1 z2), gmm2s dkraay(3)
scalar g16_b1 = _b[d1]
scalar g16_se1 = _se[d1]
scalar g16_j = e(j)
scalar g16_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s dkraay(3) small
scalar g17_b1 = _b[d1]
scalar g17_se1 = _se[d1]
scalar g17_F = e(F)

* 5. Weights: fw, aw, pw
ivreg2 y x1 x2 (d1 = z1 z2) [fw=fw], gmm2s robust small
scalar g18_N = e(N)
scalar g18_b1 = _b[d1]
scalar g18_se1 = _se[d1]
scalar g18_j = e(j)

ivreg2 y x1 x2 (d1 = z1 z2) [aw=aw], gmm2s cluster(cl1) small
scalar g19_b1 = _b[d1]
scalar g19_se1 = _se[d1]
scalar g19_j = e(j)

ivreg2 y x1 x2 (d1 = z1 z2) [pw=aw], gmm2s
scalar g20_b1 = _b[d1]
scalar g20_se1 = _se[d1]
scalar g20_j = e(j)

* 6. Collinearity, factors, exogenous-only (= z1 z2), duplicate endog=exog
ivreg2 y x1 x1dup (d1 = z1 z1dup z2), gmm2s robust
scalar g21_b1 = _b[d1]
scalar g21_se1 = _se[d1]
scalar g21_j = e(j)

ivreg2 y i.g x1 (d1 = z1 z2), gmm2s robust
scalar g22_b1 = _b[d1]
scalar g22_se1 = _se[d1]
scalar g22_b2g = _b[2.g]
scalar g22_j = e(j)

ivreg2 y x1 x2 (= z1 z2), gmm2s robust small
scalar g23_b1 = _b[x1]
scalar g23_se1 = _se[x1]
scalar g23_j = e(j)
scalar g23_jdf = e(jdf)
scalar g23_F = e(F)

ivreg2 y x1 (x1 = z1), gmm2s robust
scalar g24_b1 = _b[x1]
scalar g24_se1 = _se[x1]
scalar g24_j = e(j)

* 7. partial(), endog(), orthog() with gmm2s
ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust partial(x2) small
scalar g25_b1 = _b[d1]
scalar g25_se1 = _se[d1]
scalar g25_j = e(j)
scalar g25_r2 = e(r2)
scalar g25_r2a = e(r2_a)
scalar g25_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s cluster(cl1) partial(x2) small
scalar g26_b1 = _b[d1]
scalar g26_se1 = _se[d1]
scalar g26_j = e(j)
scalar g26_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust partial(x2) noconstant
scalar g27_b1 = _b[d1]
scalar g27_se1 = _se[d1]
scalar g27_j = e(j)
scalar g27_F = e(F)

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust endog(d1) orthog(z2)
scalar g28_b1 = _b[d1]
scalar g28_estat = e(estat)
scalar g28_cstat = e(cstat)

* 8. ivreghdfe absorb(...) gmm2s: iid, robust, nested cluster, non-nested cluster, resid & savefe
ivreghdfe y x1 (d1 = z1 z2), absorb(cl1) gmm2s
scalar g29_b1 = _b[d1]
scalar g29_se1 = _se[d1]
scalar g29_j = e(j)
scalar g29_r2 = e(r2)
scalar g29_r2a = e(r2_a)
scalar g29_rmse = e(rmse)
scalar g29_F = e(F)

ivreghdfe y x1 (d1 = z1 z2), absorb(fe_gmm=cl1) gmm2s robust resid(r_gmm)
scalar g30_b1 = _b[d1]
scalar g30_se1 = _se[d1]
scalar g30_j = e(j)
scalar g30_r2a = e(r2_a)
scalar g30_F = e(F)
quietly summarize r_gmm
scalar g30_rsd = r(sd)
quietly summarize fe_gmm
scalar g30_fesd = r(sd)
scalar g30_femean = r(mean)

ivreghdfe y x1 (d1 = z1 z2), absorb(cl1) gmm2s cluster(cl1)
scalar g31_b1 = _b[d1]
scalar g31_se1 = _se[d1]
scalar g31_j = e(j)
scalar g31_rmse = e(rmse)
scalar g31_F = e(F)

ivreghdfe y x1 (d1 = z1 z2), absorb(cl1) gmm2s cluster(cl2)
scalar g32_b1 = _b[d1]
scalar g32_se1 = _se[d1]
scalar g32_j = e(j)
scalar g32_F = e(F)

ivreghdfe y x1 (d1 = z1 z2), noabsorb gmm2s robust
scalar g33_b1 = _b[d1]
scalar g33_se1 = _se[d1]
scalar g33_j = e(j)
"#;

    let case = DiffCase::new("wave2c_m10_ivreg2_gmm2s_parity", script)
        .require_addons(["ivreghdfe", "reghdfe", "ftools", "ivreg2", "ranktest"])
        .require_scalars(counted(167, script_scalars(script)))
        .tolerances(1e-5, 1e-5);
    run(&case);
}

#[test]
fn wave2c_m10_ivreg2_sfirst_nofooter_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set seed 10202
set obs 200
gen byte cl1 = 1 + mod(_n, 20)
gen int fw = 1 + mod(_n, 3)
gen double x1 = rnormal()
gen double x2 = 0.3*x1 + rnormal()
gen double z1 = rnormal()
gen double z2 = rnormal()
gen double z3 = rnormal()
gen double d1 = 0.5*z1 + 0.4*z2 + 0.2*x1 + rnormal()
gen double d2 = 0.3*z2 + 0.5*z3 - 0.1*x1 + rnormal()
gen double y = 1.0 + 0.7*d1 - 0.4*d2 + 0.5*x1 + 0.3*x2 + rnormal()

* 1. nofooter / nofo / noheader / nohe on ivreg2 & ivreghdfe
ivreg2 y x1 x2 (d1 = z1 z2), robust nofooter
scalar nf1_b1 = _b[d1]
scalar nf1_se1 = _se[d1]
scalar nf1_j = e(j)

ivreg2 y x1 x2 (d1 = z1 z2), robust nofo nohe small
scalar nf2_b1 = _b[d1]
scalar nf2_se1 = _se[d1]

ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust nofooter noheader
scalar nf3_b1 = _b[d1]
scalar nf3_se1 = _se[d1]
scalar nf3_j = e(j)

ivreghdfe y x1 (d1 = z1 z2), absorb(cl1) nofooter noheader
scalar nf4_b1 = _b[d1]
scalar nf4_se1 = _se[d1]

* 2. sfirst on 2-endog robust: e(first) 21x2, AR & Stock-Wright stats
ivreg2 y x1 x2 (d1 d2 = z1 z2 z3), robust sfirst
matrix F1 = e(first)
scalar sf1_rows = rowsof(F1)
scalar sf1_cols = colsof(F1)
scalar sf1_f1 = F1[4, 1]
scalar sf1_f2 = F1[4, 2]
scalar sf1_swf1 = F1[8, 1]
scalar sf1_swf2 = F1[8, 2]
scalar sf1_apf1 = F1[15, 1]
scalar sf1_apf2 = F1[15, 2]
scalar sf1_shea1 = F1[2, 1]
scalar sf1_pr21 = F1[3, 1]
scalar sf1_arf = e(arf)
scalar sf1_arfp = e(arfp)
scalar sf1_archi2 = e(archi2)
scalar sf1_archi2p = e(archi2p)
scalar sf1_ardf = e(ardf)
scalar sf1_ardfr = e(ardf_r)
scalar sf1_sstat = e(sstat)
scalar sf1_sstatp = e(sstatp)
scalar sf1_sstatdf = e(sstatdf)

* 3. sfirst + gmm2s + cluster + partial + noconstant + fw + savefirst + ivreghdfe
ivreg2 y x1 x2 (d1 d2 = z1 z2 z3), gmm2s cluster(cl1) sfirst
matrix F2 = e(first)
scalar sf2_b1 = _b[d1]
scalar sf2_j = e(j)
scalar sf2_swf1 = F2[8, 1]
scalar sf2_arf = e(arf)
scalar sf2_sstat = e(sstat)

ivreg2 y x1 x2 (d1 = z1 z2), robust partial(x2) sfirst
matrix F3 = e(first)
scalar sf3_f1 = F3[4, 1]
scalar sf3_arf = e(arf)

ivreg2 y x1 x2 (d1 = z1 z2) [fw=fw], sfirst noconstant
matrix F4 = e(first)
scalar sf4_f1 = F4[4, 1]
scalar sf4_arf = e(arf)
scalar sf4_sstat = e(sstat)

ivreg2 y x1 x2 (d1 = z1 z2), robust sfirst savefirst
estimates restore _ivreg2_d1
scalar sf5_saved_b = _b[z1]

* Verify sfirst without savefirst preserves existing _ivreg2_d1
ivreg2 y x1 x2 (d1 = z1 z2), robust sfirst
estimates restore _ivreg2_d1
scalar sf5_kept_b = _b[z1]

* sfirst with no endogenous variables
ivreg2 y x1 x2, sfirst
scalar sf6_b1 = _b[x1]
scalar sf6_no_arf = missing(e(arf))

ivreg2 y x1 x2 (= z1 z2), sfirst
scalar sf7_b1 = _b[x1]
scalar sf7_j = e(j)
scalar sf7_no_arf = missing(e(arf))

ivreghdfe y x1 (d1 = z1 z2), absorb(cl1) robust sfirst
matrix F8 = e(first)
scalar sf8_b1 = _b[d1]
scalar sf8_f1 = F8[4, 1]
scalar sf8_arf = e(arf)
"#;

    let case = DiffCase::new("wave2c_m10_ivreg2_sfirst_nofooter_parity", script)
        .require_addons(["ivreghdfe", "reghdfe", "ftools", "ivreg2", "ranktest"])
        .require_scalars(counted(49, script_scalars(script)))
        .tolerances(1e-5, 1e-5);
    run(&case);
}

#[test]
fn wave2c_m10_ivregress_noendog_parity() {
    let _guard = engine_lock();
    let script = r#"
clear all
set seed 10203
set obs 200
gen byte g = 1 + mod(_n, 3)
gen byte cl = 1 + mod(_n, 20)
gen int t = _n
tsset t
gen int fw = 1 + mod(_n, 3)
gen double pw = 0.5 + mod(_n, 4)*0.3
gen double x1 = rnormal()
gen double x2 = 0.4*x1 + rnormal()
gen double x1dup = 2*x1
gen double c0 = 0
gen double y = 1.5 + 0.8*x1 - 0.5*x2 + 0.3*(g==2) + rnormal()

* 1. ivregress 2sls without endogenous variable: unadjusted, small, robust, cluster, noconstant
ivregress 2sls y x1 x2
scalar i1_N = e(N)
scalar i1_b1 = _b[x1]
scalar i1_se1 = _se[x1]
scalar i1_chi2 = e(chi2)
scalar i1_r2 = e(r2)
scalar i1_r2a = e(r2_a)
scalar i1_rmse = e(rmse)
scalar i1_kend = e(k_endog)
scalar i1_no_instd = (`"`e(instd)'"' == "")
scalar i1_no_idtype = (`"`e(idtype)'"' == "")
scalar i1_exogr_ok = (`"`e(exogr)'"' == "x1 x2")
scalar i1_insts_ok = (`"`e(insts)'"' == "x1 x2")
test x1 = x2
scalar i1_test = r(chi2)
predict double p1_xb, xb
predict double p1_res, resid
predict double p1_stdp, stdp
predict double p1_stdf, stdf
scalar i1_pxb1 = p1_xb[1]
scalar i1_pres1 = p1_res[1]
scalar i1_pstdp1 = p1_stdp[1]
scalar i1_pstdf1 = p1_stdf[1]
margins, dydx(x1)
scalar i1_m_b = el(r(b), 1, 1)
scalar i1_m_se = sqrt(el(r(V), 1, 1))

ivregress 2sls y x1 x2, small
scalar i2_se1 = _se[x1]
scalar i2_F = e(F)
scalar i2_dfr = e(df_r)

ivregress 2sls y x1 x2, vce(robust)
scalar i3_se1 = _se[x1]
scalar i3_chi2 = e(chi2)
scalar i3_vmb11 = el(e(V_modelbased), 1, 1)

ivregress 2sls y x1 x2, vce(cluster cl) small
scalar i4_se1 = _se[x1]
scalar i4_F = e(F)
scalar i4_dfr = e(df_r)
scalar i4_ncl = e(N_clust)

ivregress 2sls y x1 x2, noconstant
scalar i5_b1 = _b[x1]
scalar i5_se1 = _se[x1]
scalar i5_chi2 = e(chi2)
scalar i5_no_r2 = missing(e(r2))

* 2. Factors, glued parens c.(...), parens in if, collinear, zero regressor, intercept-only, empty ()
ivregress 2sls y i.g c.(x1 x2) if (x1 > -2)
scalar i6_N = e(N)
scalar i6_b2g = _b[2.g]
scalar i6_bx1 = _b[x1]
scalar i6_dfm = e(df_m)

ivregress 2sls y x1 x1dup
scalar i7_b1 = _b[x1]
scalar i7_dfm = e(df_m)
scalar i7_rank = e(rank)

ivregress 2sls y c0
scalar i8_b0 = _b[_cons]
scalar i8_dfm = e(df_m)
scalar i8_chi2_miss = missing(e(chi2))

ivregress 2sls y
scalar i9_b0 = _b[_cons]
scalar i9_se0 = _se[_cons]
scalar i9_dfm = e(df_m)
scalar i9_r2 = e(r2)
scalar i9_r2a = e(r2_a)
scalar i9_chi2_miss = missing(e(chi2))
scalar i9_no_exogr = (`"`e(exogr)'"' == "")
scalar i9_no_insts = (`"`e(insts)'"' == "")

ivregress 2sls y, small
scalar i10_se0 = _se[_cons]
scalar i10_dfr = e(df_r)
scalar i10_F_miss = missing(e(F))

ivregress 2sls y x1 ()
scalar i11_b1 = _b[x1]
scalar i11_se1 = _se[x1]

* 3. Weights & HAC & first
ivregress 2sls y x1 x2 [pw=pw]
scalar i12_b1 = _b[x1]
scalar i12_se1 = _se[x1]

ivregress 2sls y x1 x2 [fw=fw], first
scalar i13_N = e(N)
scalar i13_b1 = _b[x1]
scalar i13_se1 = _se[x1]

ivregress 2sls y x1 x2, vce(hac bartlett 2)
scalar i14_se1 = _se[x1]
scalar i14_chi2 = e(chi2)

* 4. ivregress liml without endogenous variable
ivregress liml y x1 x2
scalar i15_b1 = _b[x1]
scalar i15_se1 = _se[x1]
scalar i15_kappa = e(kappa)
scalar i15_chi2 = e(chi2)

ivregress liml y x1 x2, small noconstant
scalar i16_b1 = _b[x1]
scalar i16_se1 = _se[x1]
scalar i16_no_F = missing(e(F))

ivregress liml y, small
scalar i17_b0 = _b[_cons]
scalar i17_F_miss = missing(e(F))

* 5. ivregress gmm without endogenous variable
ivregress gmm y x1 x2
scalar i18_b1 = _b[x1]
scalar i18_se1 = _se[x1]
scalar i18_J = e(J)
scalar i18_chi2 = e(chi2)
scalar i18_s11 = el(e(S), 1, 1)
scalar i18_w11 = el(e(W), 1, 1)

ivregress gmm y x1 x2, wmatrix(unadjusted) vce(unadjusted)
scalar i19_se1 = _se[x1]
scalar i19_chi2 = e(chi2)

ivregress gmm y x1 x2, wmatrix(cluster cl) vce(cluster cl) small
scalar i20_se1 = _se[x1]
scalar i20_F = e(F)
scalar i20_dfr = e(df_r)

ivregress gmm y x1 x2, wmatrix(hac bartlett 2)
scalar i21_se1 = _se[x1]
scalar i21_chi2 = e(chi2)

ivregress gmm y, small
scalar i22_b0 = _b[_cons]
scalar i22_se0 = _se[_cons]
scalar i22_F_miss = missing(e(F))

* 6. Legacy ivreg without endogenous variable
ivreg y x1 x2
scalar i23_b1 = _b[x1]
scalar i23_se1 = _se[x1]
scalar i23_F = e(F)
scalar i23_dfr = e(df_r)
scalar i23_no_instd = (`"`e(instd)'"' == "")
"#;

    let case = DiffCase::new("wave2c_m10_ivregress_noendog_parity", script)
        .require_scalars(counted(93, script_scalars(script)))
        .tolerances(1e-5, 1e-5);
    run(&case);
}

#[test]
fn wave2c_m10_iv_error_and_fail_closed_unit() {
    let mut session = StataSession::new(std::env::temp_dir());
    let setup = r#"
clear all
set seed 10204
set obs 200
gen byte cl1 = 1 + mod(_n, 25)
gen byte cl3 = 1 + mod(_n, 3)
gen byte cl4 = 1 + mod(_n, 4)
gen byte ca = 1 + mod(_n, 2)
gen byte cb = 1 + (_n > 100)
gen double c0 = 0
gen double x1 = rnormal()
gen double x2 = 0.3*x1 + rnormal()
gen double z1 = rnormal()
gen double z2 = rnormal()
gen double z_fe = cl1 * 2.5
gen double e = (1 + 0.5*abs(x1) + 0.8*abs(z1))*rnormal()
gen double d1 = 0.5*z1 + 0.4*z2 + 0.2*x1 + 0.6*e + rnormal()
gen double y = 1.0 + 0.8*d1 + 0.4*x1 - 0.3*x2 + e
"#;
    session.run_script(setup).expect("setup failed");

    let expected_rcs: &[(&str, i32)] = &[
        // ivreg2 / ivreghdfe gmm2s without (endog = inst) clause -> r(102)
        ("ivreg2 y x1 x2, gmm2s", 102),
        ("ivreg2 y x1 x2, gmm2s robust", 102),
        ("ivreghdfe y x1, absorb(cl1) gmm2s", 102),
        // ivreg2 / ivreghdfe gmm2s with singular / non-PD S -> r(506)
        ("ivreg2 y x1 x2 (d1 = z1 z2), gmm2s cluster(cl3)", 506),
        ("ivreg2 y x1 x2 (d1 = z1 z2), gmm2s cluster(cl4)", 506),
        ("ivreg2 y x1 (d1 = z1 z2), gmm2s cluster(ca cb)", 506),
        ("ivreg2 y x1 (d1 = z1 z2), gmm2s cluster(ca cb) psd0", 506),
        (
            "ivreghdfe y x1 (d1 = z1 z2 z_fe), absorb(cl1) gmm2s robust",
            506,
        ),
        // Strict Stata option case / abbrev / arg / duplicate checks -> r(198)
        ("ivreg2 y x1 x2 (d1 = z1 z2), gmm", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), GMM2S robust", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), gmm2s(1) robust", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), gmm2s gmm2s robust", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), sfir", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), SFIRST", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), sfirst(1)", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), sfirst sfirst", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), nof", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), NOFOOTER", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), nofooter(1)", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), nofooter nofooter", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), noh", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), NOHEADER", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), noheader(1)", 198),
        ("ivreg2 y x1 x2 (d1 = z1 z2), noheader noheader", 198),
        // Still-unimplemented ivreg2 options stay fail-closed r(199)
        ("ivreg2 y x1 x2 (d1 = z1 z2), savesfirst", 199),
        ("ivreg2 y x1 x2 (d1 = z1 z2), savesfprefix(sf_)", 199),
        ("ivreg2 y x1 x2 (d1 = z1 z2), liml kclass(.5)", 199),
        ("ivreg2 y x1 x2 (d1 = z1 z2), kclass(1e6)", 199),
        ("ivreg2 y x1 x2 (d1 = z1 z2), cue", 199),
        // ivregress no-endog & malformed IV clause errors
        ("ivregress 2sls y, noconstant", 498),
        ("ivregress liml y, noconstant", 498),
        ("ivregress gmm y, noconstant", 498),
        ("ivregress 2sls y c0, noconstant", 498),
        ("ivregress 2sls y x1 (= z1)", 498),
        ("ivregress 2sls y x1 (x2 = )", 102),
        ("ivregress 2sls y x1 (=)", 102),
        ("ivregress 2sls y x1 (x2 z1)", 198),
    ];

    for &(cmd, want_rc) in expected_rcs {
        let err = session
            .run_script(cmd)
            .expect_err(&format!("expected r({want_rc}) for `{cmd}`"));
        assert_eq!(
            err.rc(),
            want_rc,
            "expected r({want_rc}) for `{cmd}`, got r({}): {err}",
            err.rc()
        );
    }

    // Exact scale-invariance check for gmm2s down to 1e-10 (proving cholesky_inv_scaled_strict
    // and stata_invsym_scaled stay invariant across 10 orders of magnitude).
    session
        .run_script(
            r#"
gen double z1_s = 1e-10 * z1
gen double d1_s = 1e-10 * d1
ivreg2 y x1 x2 (d1 = z1 z2), gmm2s robust
scalar u0_b1 = _b[d1]
scalar u0_se1 = _se[d1]
scalar u0_j = e(j)
scalar u0_F = e(F)
scalar u0_rss = e(rss)

ivreg2 y x1 x2 (d1_s = z1_s z2), gmm2s robust
scalar u10_b1 = _b[d1_s] * 1e-10
scalar u10_se1 = _se[d1_s] * 1e-10
scalar u10_j = e(j)
scalar u10_F = e(F)
scalar u10_rss = e(rss)
"#,
        )
        .expect("scale-invariance gmm2s check should succeed");

    for (a, b) in [
        ("u0_b1", "u10_b1"),
        ("u0_se1", "u10_se1"),
        ("u0_j", "u10_j"),
        ("u0_F", "u10_F"),
        ("u0_rss", "u10_rss"),
    ] {
        let va = match session.scalars().get(a) {
            Some(StataScalar::Float(v)) => *v,
            other => panic!("expected finite scalar {a}, got {other:?}"),
        };
        let vb = match session.scalars().get(b) {
            Some(StataScalar::Float(v)) => *v,
            other => panic!("expected finite scalar {b}, got {other:?}"),
        };
        let rel = (va - vb).abs() / va.abs().max(1.0);
        assert!(
            rel < 1e-8,
            "gmm2s scale invariance mismatch {a}={va} vs {b}={vb} (rel={rel})"
        );
    }
}
