//! `tnbreg` of skewed counts, where the path of Stata 19.5 can run away to a dispersion without
//! limit, and of counts above high limits. The maximum is near the values of the data. The
//! likelihoods are those of Stata where it finds the maximum.

use rustata_kernel::session::StataSession;

fn run(script: &str) {
    let mut session = StataSession::new(std::env::temp_dir());
    session
        .run_script(script)
        .unwrap_or_else(|err| panic!("{err}"));
}

#[test]
fn the_maximum_is_found_when_the_dispersion_runs_away() {
    run(r#"
clear
quietly set obs 500
generate double x = 0
generate c = 0
foreach seed in 1 2 3 4 5 2024 {
    set seed `seed'
    quietly replace x = rnormal()
    quietly replace c = rpoisson(exp(-.5 + 1.5 * x) * rgamma(1, 1))
    quietly replace c = . if c == 0
    quietly tnbreg c x
    assert e(converged) == 1 & e(rank) == 3
    assert abs(_b[x] - 1.5) < 4 * _se[x]
    assert abs(_b[/lnalpha]) < 4 * _se[/lnalpha]
}
* Many ones: here Stata finds the maximum on a way past the same region.
clear
set seed 2024
quietly set obs 500
generate double x = rnormal()
generate c = 1
quietly replace c = 1 + rpoisson(exp(.5 + 1.5 * x) * rgamma(1, 1)) if x > 0
quietly tnbreg c x
assert reldif(e(ll), -740.5270502) < 1e-9
assert reldif(_b[x], 2.774834) < 1e-6 & reldif(_se[_cons], .296025) < 1e-5
"#);
}

#[test]
fn small_samples_above_low_limits() {
    run(r#"
foreach seed in 1001 1002 {
    clear
    set seed `seed'
    quietly set obs 250
    generate double x = rnormal()
    generate double z = rnormal()
    generate c = rpoisson(exp(.3 + .9 * x + .3 * z) * rgamma(.4, 2.5))
    quietly tnbreg c x z if c > 1, ll(1) dispersion(constant)
    assert reldif(e(ll), cond(`seed' == 1001, -182.000777, -200.012646)) < 1e-6
    assert _se[/lndelta] < .
    if `seed' == 1001 {
        assert reldif(e(ll_0), -192.117432) < 1e-6
        quietly tnbreg c x z if c > 3, ll(3) dispersion(constant)
        assert reldif(e(ll), -96.8969637) < 1e-7 & reldif(_b[x], 1.17076) < 1e-5
        quietly tnbreg c x z if c > 3, ll(3)
        assert reldif(e(ll), -98.1823013) < 1e-7
    }
    else {
        quietly tnbreg c x z if c > 1, ll(1)
        assert reldif(e(ll_0), -205.259763) < 1e-6 & e(ll) > -198.35775
    }
}
"#);
}

/// The likelihood rises without an end where one value of `x` has all the mean, and there it is
/// higher than at the maximum that Stata finds.
#[test]
fn a_maximum_is_found_below_an_endless_ridge() {
    run(r#"
clear
set seed 1
quietly set obs 250
generate double x = rnormal()
generate double z = rnormal()
generate double skip = rnormal()
generate c = rpoisson(exp(.7 + .5 * x))
quietly replace c = rpoisson(exp(3.95 + .1 * x))
quietly replace c = rpoisson(exp(.2 + 1.2 * x) * rgamma(.5, 2))
quietly tnbreg c x if c > 0, dispersion(constant)
assert reldif(e(ll), -278.36051871) < 1e-9 & reldif(e(ll_0), -289.08714315) < 1e-7
assert reldif(_b[x], 1.58696) < 1e-5 & reldif(_b[/lndelta], 2.33832) < 1e-5 & e(rank) == 3
* With small weights the likelihood is so flat far out that the tolerances are met there.
quietly set obs 2000
quietly replace c = 0 if missing(c)
quietly replace x = rnormal() if missing(x)
foreach w in 1/_N .0007 {
    foreach kind in pw iw {
        quietly tnbreg c x [`kind' = `w'] if c > 0, dispersion(constant)
        assert reldif(_b[x], 1.58696) < 1e-4 & e(rank) == 3
    }
}
* Here Stata reports r(430).
clear
set seed 135
quietly set obs 250
generate double x = rnormal()
generate double c = rpoisson(exp(.2 + 1.2 * x) * rgamma(.5, 2))
quietly tnbreg c x if c > 0, dispersion(constant)
assert reldif(e(ll), -283.723469) < 1e-8 & reldif(_b[x], 1.56127) < 1e-5
"#);
}

/// Calendar years, and counts of which few are above the limit.
#[test]
fn skewed_counts_above_high_limits() {
    run(r#"
program counts
    args seed obs first years mean
    clear
    set seed `seed'
    quietly set obs `obs'
    generate double x = rnormal()
    generate year = `first' + mod(_n * 7, `years')
    generate c = rpoisson(`mean')
    quietly keep if c > 250
end
counts 7001 400 1998 23 "exp(4.8 + .5 * x + .25 * (year - 2009)) * rgamma(.4, 2.5)"
quietly tnbreg c x year, ll(250) dispersion(constant)
assert reldif(e(ll), -742.0564929) < 1e-8
* The model without regressors has no maximum: its likelihood rises slowly to a limit.
assert e(ll_0) > -751.3622140 & e(ll_0) < -751.35
counts 9104 500 1995 26 "exp(5.2 + .5 * x + .3 * (year - 2008)) * rgamma(.4, 2.5)"
quietly tnbreg c x year, ll(250) dispersion(constant)
assert reldif(e(ll), -1287.0003955) < 1e-8 & reldif(e(ll_0), -1310.8804942) < 1e-8
counts 7001 200 1998 23 "exp(4 + .8 * x + .3 * (year - 2009)) * rgamma(.25, 4)"
quietly replace x = x + 500
quietly tnbreg c x, ll(250) dispersion(constant)
assert reldif(e(ll), -231.7233975) < 1e-8 & reldif(e(ll_0), -231.7789694) < 1e-8
* Here Stata reports r(430), but there is a maximum.
quietly tnbreg c x year, ll(250) dispersion(constant)
assert reldif(e(ll), -227.1556508) < 1e-8 & reldif(e(ll_0), -231.7789694) < 1e-8
"#);
}

/// Tolerances above the defaults stop before the maximum, and the fit stays there.
#[test]
fn loose_tolerances_stop_where_stata_stops() {
    run(r#"
clear
set seed 301
quietly set obs 180
generate double x = rnormal()
generate double z = rnormal()
generate double w = 1 / _N
generate double c = rpoisson(exp(0.3 + 1.2 * x - 0.4 * z) * rgamma(0.4, 2.5))
quietly keep if c > 0
quietly tnbreg c x z [pw = w], tol(.05) ltol(.05) nrtol(.05)
assert e(ic) == 2 & reldif(e(ll), -1.15807724118) < 1e-8 & reldif(e(ll_0), -1.36166245571) < 1e-8
quietly tnbreg c x z [pw = w], ltol(.01) nrtol(.1)
assert e(ic) == 6 & reldif(e(ll), -1.15564330701) < 1e-8 & reldif(e(ll_0), -1.34594525724) < 1e-8
clear
set seed 30
quietly set obs 60
generate double x = rnormal()
generate double z = rnormal()
generate double c = rpoisson(exp(0.3 + 1.0 * x - 0.5 * z) * rgamma(0.5, 2.0))
quietly keep if c > 0
quietly tnbreg c x z, dispersion(constant) tol(.1) ltol(.1) nrtol(.1)
assert e(ic) == 4 & reldif(e(ll), -50.2145388495) < 1e-8 & reldif(_b[x], -.63359967) < 1e-6
clear
set seed 33
quietly set obs 250
generate double x = rnormal()
generate double z = rnormal()
generate double c = rpoisson(exp(0.3 + 1.0 * x - 0.5 * z) * rgamma(0.5, 2.0))
quietly keep if c > 0
quietly tnbreg c, dispersion(constant) tol(.1) ltol(.1) nrtol(.1)
assert e(ic) == 1 & reldif(e(ll), -247.039935774) < 1e-8 & reldif(_b[_cons], -2.1859046) < 1e-6
"#);
}

/// A stop before the maximum is no reason to take a point on a ridge or the start itself.
#[test]
fn loose_tolerances_do_not_stop_on_a_ridge() {
    run(r#"
set seed 275
quietly set obs 180
generate double x = rnormal()
generate double c = rpoisson(exp(.2 + 1.2 * x) * rgamma(.4, 2.5))
quietly keep if c > 0
foreach tolerances in "nrtol(2e-5)" "nrtol(1e-4)" "tol(1e-4) ltol(1e-4) nrtol(1e-4)" {
    quietly tnbreg c x, dispersion(constant) `tolerances'
    assert reldif(e(ll), -168.863187) < 1e-8 & reldif(_b[x], .996773) < 1e-5 & e(rank) == 3
}
* Here Stata reports r(430).
clear
set seed 135
quietly set obs 250
generate double x = rnormal()
generate double c = rpoisson(exp(.2 + 1.2 * x) * rgamma(.5, 2))
quietly keep if c > 0
foreach tolerances in "nrtol(2e-5)" "tol(1e-4) ltol(1e-4) nrtol(1e-4)" "tol(.01) ltol(.01) nrtol(.01)" {
    quietly tnbreg c x, dispersion(constant) `tolerances'
    assert reldif(e(ll), -283.723469) < 1e-8 & reldif(_b[x], 1.561271) < 1e-5
}
"#);
}

/// Counts next to a Poisson model: the dispersion runs to 0, and the constant of the model without
/// regressors to minus infinity, where the likelihood of the full one is flat at its start.
#[test]
fn loose_tolerances_leave_a_flat_start() {
    run(r#"
set seed 285
quietly set obs 180
generate double x = rnormal()
generate double c = rpoisson(exp(0.2 + 1.4 * x) * rgamma(200, 0.005))
quietly keep if c > 0
generate double w = 1 / _N
foreach tolerances in "tol(2e-6) ltol(2e-7) nrtol(2e-5)" "tol(.01)" "nrtol(1e-3)" "" {
    quietly tnbreg c x, dispersion(constant) `tolerances'
    assert reldif(e(ll), -201.1885) < 1e-6 & reldif(_b[x], 1.3436) < 1e-4 & e(ic) > 10
    quietly tnbreg c x [pw = w], dispersion(constant) `tolerances'
    assert reldif(e(ll) * _N, -201.1885) < 1e-5 & reldif(_b[x], 1.3436) < 1e-3
}
"#);
}

/// At the Poisson model there is no information about the dispersion, and its size has no limit.
#[test]
fn stops_at_the_poisson_model_are_those_of_stata() {
    run(r#"
set seed 2005
quietly set obs 80
generate double x = rnormal()
generate double z = rnormal()
generate double c = rpoisson(exp(-1.2 + 0.3 * x - 0.2 * z))
quietly keep if c > 0
quietly tnbreg c x z, dispersion(constant) tol(.5) ltol(.5) nrtol(.5)
assert e(ic) == 1 & reldif(e(ll), -7.68832875508) < 1e-8 & reldif(_b[x], .34807176163) < 1e-6
quietly tnbreg c x z, dispersion(constant) tol(.1) ltol(.1) nrtol(.1)
assert e(ic) == 2 & reldif(e(ll), -7.50034703296) < 1e-8 & reldif(_b[x], .46065727859) < 1e-6
clear
set seed 1005
quietly set obs 80
generate double x = rnormal()
generate double z = rnormal()
generate double c = rpoisson(exp(-1.5 + 0.02 * x) * rgamma(50, 0.02))
quietly keep if c > 0
foreach w in 1e-7 1e-8 1e-9 {
    quietly tnbreg c x z [pw = `w'], dispersion(constant)
    assert reldif(e(ll) / `w', -8.0861297) < 1e-7 & reldif(_b[x], -.30414236) < 1e-6
}
"#);
}

/// A stop at the Poisson model has the variance of that model, whatever the estimator.
#[test]
fn stops_at_the_poisson_model_have_its_variance() {
    run(r#"
set seed 7008
quietly set obs 100
generate double x = rnormal()
generate g = mod(_n, 10)
generate double y = rpoisson(exp(14 + 0.3 * x))
foreach kind in oim opg robust "cluster g" {
    foreach tolerances in "tol(.1) ltol(.1) nrtol(.1)" "ltol(1e-6)" {
        quietly tnbreg y x, `tolerances' vce(`kind')
        matrix v = e(V)
        assert e(rank) == 2 & v[3, 3] == 0 & v[3, 1] == 0 & v[1, 1] > 0
        if "`kind'" == "opg" & "`tolerances'" != "ltol(1e-6)" {
            assert abs(v[1, 1] / 1.07447e-8 - 1) < 1e-4 & abs(v[1, 2] / -3.50125e-11 - 1) < 1e-2
            quietly test x
            assert reldif(r(chi2), 8385297) < 1e-4
        }
    }
}
"#);
}

/// Large counts have a maximum close to the Poisson model. Stata's path ends at the model itself,
/// with a likelihood of -1024.658, and that of the other data has none.
#[test]
fn large_counts_keep_a_small_dispersion() {
    run(r#"
set seed 7
quietly set obs 100
generate double x = rnormal()
generate double mu = exp(16 + 0.3 * x) * max(0.01, 1 + rnormal() * sqrt(2 / exp(16)))
generate double c = round(mu + rnormal() * sqrt(mu))
foreach options in "" "vce(opg)" "iterate(20)" "tol(.01) ltol(.01) nrtol(.01)" {
    quietly tnbreg c x, `options'
    assert reldif(e(ll), -990.8303) < 1e-6 & e(rank) == 3 & reldif(e(chi2_c), 67.6563) < 1e-4
}
clear
set seed 777
quietly set obs 200
generate double x = rnormal()
generate double mu = exp(22.3 + 0.4 * x) * (1 + rnormal() * sqrt(5e-10))
generate double c = round(mu + rnormal() * sqrt(mu))
quietly tnbreg c x
assert reldif(e(ll), -2642.201227) < 1e-6 & e(rank) == 3 & reldif(_b[/lnalpha], -21.38) < 1e-2
"#);
}

/// The number of `iterate()` holds for loose tolerances too, and a row that is nearly never above 0
/// does not keep the path at its start.
#[test]
fn iterate_ends_the_path_where_it_is() {
    run(r#"
set seed 275
quietly set obs 180
generate double x = rnormal()
generate double c = rpoisson(exp(.2 + 1.2 * x) * rgamma(.4, 2.5))
quietly keep if c > 0
forvalues most = 1/12 {
    quietly tnbreg c x, dispersion(constant) iterate(`most') nrtol(.01)
    assert e(ic) <= `most'
}
clear
set seed 505
quietly set obs 100
generate double x = rnormal()
generate double c = rpoisson(exp(0.5 + 0.8 * x) * rgamma(0.8, 1.25))
quietly replace c = 1 if c == 0
generate double o = -30 * (_n == 1)
foreach most in 7 20 50 {
    quietly tnbreg c x, offset(o) iterate(`most')
    assert reldif(e(ll), -136.9274) < 1e-4 & reldif(_b[x], .9475) < 2e-3
}
"#);
}

/// The scale of the weights does not decide which point is the maximum.
#[test]
fn small_weights_keep_the_maximum() {
    run(r#"
set seed 17
quietly set obs 150
generate double x = rnormal()
generate double c = rpoisson(exp(1.2 + 0.02 * x) * rgamma(0.8, 1.25))
quietly keep if c > 0
sort x
quietly replace c = 200 in l
quietly replace x = 3.0 in l
foreach kind in pw iw {
    quietly tnbreg c x [`kind' = .0007], dispersion(constant)
    assert reldif(e(ll), -.19123879629) < 1e-8 & reldif(_b[x], -1.6091) < 1e-3 & e(rank) == 3
}
* Two maxima, the other one at -208.655. Stata reports r(430). The criterion of `nrtolerance()` is
* not scaled, so the smaller the weights, the earlier it stops.
clear
set seed 320
quietly set obs 180
generate double x = rnormal()
generate double z = rnormal()
generate double c = rpoisson(exp(0.3 + 1.2 * x - 0.4 * z) * rgamma(0.4, 2.5))
quietly keep if c > 0
foreach w in 1e-7 3e-6 1e-5 1e-3 1 {
    quietly tnbreg c x z [pw = `w'], dispersion(constant)
    assert reldif(e(ll) / `w', -206.09087) < 1e-5
}
"#);
}
