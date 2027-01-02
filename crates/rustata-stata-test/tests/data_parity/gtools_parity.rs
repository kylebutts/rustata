//! Differential parity for the native `gtools` compatibility aliases: `gcollapse`,
//! `gegen`, `greshape`, `gduplicates`, `glevelsof`, `gunique`, `gdistinct`, `gisid`, `gstats`
//! (`sum`/`tab`/`winsor`) and `fasterxtile`.
//!
//! Reference oracle: the SSC `gtools` package (`Distribution-Date: 20221205`), run as a black
//! box under StataNow/SE 19.5. Only return codes, `r()` results (copied into named scalars),
//! matrices and the resulting datasets are compared.
//!
//! Live runs stage the package from `$HOME/ado/plus` (see
//! [`rustata_stata_test::driver::host_reference_plus_dir`]). When that tree does not hold a
//! verified `gtools` install, the private reference install under `$RUSTATA_GTOOLS_REFERENCE_HOME`
//! (default `$HOME/.cache/rustata-wave2-ado/gtools`) is used instead; live mode fails closed when
//! no verified reference install is present (never falling back silently to goldens).
//!
//! Features without a native implementation must fail loudly with a named `_rc = 199`
//! ([`gtools_unsupported_features_are_named_199`], Rustata only: the reference answers those
//! with its own codes or behaviour).

use std::env;
use std::path::PathBuf;
use std::sync::OnceLock;

use rustata_stata_test::driver::host_reference_plus_dir;
use rustata_stata_test::{
    DiffCase, DifferentialEngine, ENV_STATA_MODE, ExecutionMode, GoldenStore, RustataEngine,
    ScalarValue, run_case_from_env, scalar_key, verify_tracked_package,
};

use crate::data_glue_fn_parity::{data_case, scalar_case};

const REFERENCE_HOME_ENV: &str = "RUSTATA_GTOOLS_REFERENCE_HOME";
const REFERENCE_HOME_DEFAULT: &str = ".cache/rustata-wave2-ado/gtools";

/// Grouped panel with labels, formats, characteristics, missing values and every storage type.
const SETUP: &str = r#"clear
set obs 12
gen byte g = 1 + mod(_n - 1, 3)
label define gl 1 "one" 2 "two" 3 "three"
label values g gl
label variable g "group"
gen int x = _n * 3
label variable x "X label"
format x %6.0f
gen double y = _n / 4
replace y = . in 5
replace y = .a in 9
gen float b = mod(_n * 7, 11) + 0.5
label variable b "Bee"
gen long l = _n * 1000
gen byte w = 1 + mod(_n, 3)
gen str3 s = cond(mod(_n, 2), "a", "bb")
gen double neg = _n - 6.5
gen byte gm = g
replace gm = . in 3
label data "gtools data"
char _dta[note1] "kept"
char g[note] "gchar"
char x[note] "xchar"
"#;

/// Wide panel for `greshape long`.
const WIDE: &str = r#"clear
set obs 4
gen int id = 5 - _n
gen double inc1 = _n * 10
gen double inc2 = _n * 20
gen double inc3 = _n * 30
gen byte sex = mod(_n, 2)
gen float inca = _n + 0.5
gen float incb = _n + 1.5
gen str2 ua = "u" + string(_n)
gen str2 ub = "v" + string(_n)
label data "wide data"
char _dta[keep] "yes"
"#;

/// Long panel for `greshape wide`.
const LONG: &str = r#"clear
set obs 6
gen int id = 1 + floor((_n - 1) / 2)
gen byte year = 1 + mod(_n - 1, 2)
gen float x = 10 - _n * 1.5
label variable x "the x"
gen double y = 7 - _n
gen byte k = id * 2
"#;

/// `scalar <prefix>_<name> = r(<name>)` for every name.
fn grab(prefix: &str, names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("scalar {prefix}_{n} = r({n})"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// `scalar <prefix>_<name> = "`r(<name>)'"` (compound-quoted) for every macro name.
fn grab_macros(prefix: &str, names: &[&str]) -> String {
    names
        .iter()
        .map(|n| format!("scalar {prefix}_{n} = `\"`r({n})'\"'"))
        .collect::<Vec<_>>()
        .join("\n")
}

const SHAPE: &[&str] = &["N", "J", "minJ", "maxJ"];

#[derive(Debug)]
enum GtoolsReference {
    Ready(PathBuf),
    Absent(String),
    ExplicitInvalid(String),
}

/// Resolves the `gtools` reference `ado/plus` directory once without mutating process `HOME`.
fn reference_state() -> &'static GtoolsReference {
    static STATE: OnceLock<GtoolsReference> = OnceLock::new();
    STATE.get_or_init(|| {
        if let Some(explicit) = env::var_os(REFERENCE_HOME_ENV) {
            if explicit.is_empty() {
                return GtoolsReference::ExplicitInvalid(format!(
                    "{REFERENCE_HOME_ENV} is set but empty (fail closed)"
                ));
            }
            let home = PathBuf::from(explicit);
            let plus = home.join("ado").join("plus");
            return match verify_tracked_package(&plus, "gtools") {
                Ok(()) => GtoolsReference::Ready(plus),
                Err(why) => GtoolsReference::ExplicitInvalid(format!(
                    "{REFERENCE_HOME_ENV}={} is not a complete gtools install: ado/plus {why} (fail closed)",
                    home.display()
                )),
            };
        }
        if let Some(plus) = host_reference_plus_dir()
            && verify_tracked_package(&plus, "gtools").is_ok()
        {
            return GtoolsReference::Ready(plus);
        }
        let Some(home) = env::var_os("HOME").filter(|h| !h.is_empty()) else {
            return GtoolsReference::Absent(format!(
                "HOME is unset and {REFERENCE_HOME_ENV} is not set"
            ));
        };
        let default_home = PathBuf::from(home).join(REFERENCE_HOME_DEFAULT);
        let plus = default_home.join("ado").join("plus");
        match verify_tracked_package(&plus, "gtools") {
            Ok(()) => GtoolsReference::Ready(plus),
            Err(why) => GtoolsReference::Absent(format!(
                "default gtools reference install {} {why} (set {REFERENCE_HOME_ENV})",
                default_home.display()
            )),
        }
    })
}

fn run(case: DiffCase) {
    let mut case = case.with_reference_ssc_packages(["gtools"]);
    let store = GoldenStore::workspace_default();
    let reference = reference_state();
    if let GtoolsReference::ExplicitInvalid(why) = reference {
        panic!("{}: {why}", case.case_id);
    }
    let mode = ExecutionMode::from_env()
        .unwrap_or_else(|err| panic!("{}: invalid {ENV_STATA_MODE}: {err}", case.case_id));
    if mode == ExecutionMode::Live {
        match reference {
            GtoolsReference::Ready(plus) => {
                case = case.with_reference_plus_dir(plus.clone());
            }
            GtoolsReference::Absent(why) => {
                panic!(
                    "{}: {ENV_STATA_MODE}=live requires a complete gtools reference install, \
                     but {why} (fail closed; never silently falls back to goldens)",
                    case.case_id
                );
            }
            GtoolsReference::ExplicitInvalid(_) => unreachable!("checked above"),
        }
    }
    if let Err(err) = run_case_from_env(&case, &store) {
        panic!("{} failed: {err}", case.case_id);
    }
}

// ============================================================================================
// gcollapse
// ============================================================================================

#[test]
fn gtools_gcollapse_core_statistics() {
    let script = format!(
        "{SETUP}
capture noisily gcollapse (mean) x y (sum) sy=y (count) cx=x cy=y (min) mn=b (max) mx=b \
(first) f=y (last) la=y (firstnm) fnm=y (lastnm) lnm=y (median) md=b, by(g) freq(n)
scalar c_rc = _rc
{}
",
        grab("c", SHAPE)
    );
    run(data_case("gtools_gcollapse_core", 5, &script));
}

#[test]
fn gtools_gcollapse_extended_statistics() {
    let script = format!(
        "{SETUP}
capture noisily gcollapse (p10) p10=b (p2.5) p25=b (iqr) iqr=b (sd) sd=b (variance) var=b \
(cv) cv=b (semean) se=b (range) rg=x rb=b (nunique) nu=y (nmissing) nm=y (nansum) ns=y \
(rawsum) rs=y (percent) pc=b (skewness) sk=b (kurtosis) ku=b (geomean) gmn=b (gini) gi=b \
(gini|dropneg) gd=neg (select2) s2=b (select-1) sm1=b (rawselect-2) rs2=b (sebinomial) sbn=b \
(sepoisson) spo=b (range) rl=l (mean) ml=l (count) cl=l, by(s)
scalar e_rc = _rc
{}
",
        grab("e", SHAPE)
    );
    run(data_case("gtools_gcollapse_extended", 5, &script));
}

#[test]
fn gtools_gcollapse_weights() {
    let fw = format!(
        "{SETUP}
capture noisily gcollapse (mean) m=b (sum) sm=b (count) c=b (sd) sd=b (median) md=b \
(rawsum) rs=b (nmissing) nm=y (p25) p25=b (select3) s3=b (percent) pc=b (rawselect-1) rw=b \
(select-2) sw2=b [fw=w], by(g)
scalar w_rc = _rc
{}
",
        grab("w", SHAPE)
    );
    run(data_case("gtools_gcollapse_fweight", 5, &fw));
    let aw = format!(
        "{SETUP}
capture noisily gcollapse (mean) m=b (sum) sm=b (count) c=b (sd) sd=b (semean) se=b \
(p25) p25=b (nunique) nu=b [aw=w] if x > 6, by(g) rawstat(y)
scalar a_rc = _rc
{}
",
        grab("a", SHAPE)
    );
    run(data_case("gtools_gcollapse_aweight", 5, &aw));
}

#[test]
fn gtools_gcollapse_merge_replace() {
    let script = format!(
        "{SETUP}
capture noisily gcollapse (mean) mb=b (count) cb=b (sum) sx=x if g != 3, by(g) merge
scalar m1_rc = _rc
{}
capture noisily gcollapse (max) mb=x (sum) sx=x, by(g) merge replace
scalar m2_rc = _rc
{}
capture noisily gcollapse (mean) mb=b, by(g) merge
scalar m3_rc = _rc
",
        grab("m1", SHAPE),
        grab("m2", SHAPE)
    );
    run(data_case("gtools_gcollapse_merge", 11, &script));
    // Row-picking targets are cast into an existing variable; other statistics re-create a
    // variable whose storage type changes at the end of the dataset.
    let retype = format!(
        "{SETUP}
capture noisily gcollapse (mean) w x l b, by(g) merge replace
scalar t1_rc = _rc
capture noisily gcollapse (max) w=b (count) x=b (sum) neg=b (min) y=x, by(g) merge replace
scalar t2_rc = _rc
"
    );
    run(data_case("gtools_gcollapse_merge_retype", 2, &retype));
}

#[test]
fn gtools_gcollapse_labelformat_and_wildparse() {
    let labels = format!(
        "{SETUP}
capture noisily gcollapse (mean) b (p10) p10=b (sd) sd=b (select-3) s3=b (lastnm) ln=y, \
by(g) labelformat(#Stat# of #sourcelabel# [#stat:pretty#] #sourcelabel:2:3# #STAT#)
scalar lf_rc = _rc
"
    );
    run(data_case("gtools_gcollapse_labelformat", 1, &labels));
    let wild = format!(
        "{SETUP}
drop s
gen float x1 = _n / 3
gen int x2 = _n * 2
label variable x2 \"second\"
capture noisily gcollapse (mean) mean_x* = x* (max) m?=?, by(g) wildparse
scalar wp_rc = _rc
"
    );
    run(data_case("gtools_gcollapse_wildparse", 1, &wild));
}

#[test]
fn gtools_gcollapse_options() {
    let nobys = format!(
        "{SETUP}
capture noisily gcollapse (sum) y (mean) b (count) n=x if g != 2 in 2/11
scalar o_rc = _rc
{}
",
        grab("o", SHAPE)
    );
    run(data_case("gtools_gcollapse_nobys", 5, &nobys));
    let flags = format!(
        "{SETUP}
capture noisily gcollapse (sum) sx=x (count) cx=x (mean) mx=x (first) fx=x (range) rx=x \
(sum) sl=l, by(g gm) double unsorted cw verbose hashmethod(default)
scalar f_rc = _rc
{}
",
        grab("f", SHAPE)
    );
    run(data_case("gtools_gcollapse_double_unsorted", 5, &flags));
    let sumcheck = format!(
        "{SETUP}
capture noisily gcollapse (sum) sx=x sw=w sl=l (sum) sb=b (count) cx=x, by(g) sumcheck
scalar sc_rc = _rc
"
    );
    run(data_case("gtools_gcollapse_sumcheck", 1, &sumcheck));
}

#[test]
fn gtools_gcollapse_errors() {
    let script = format!(
        "{SETUP}
capture gcollapse (foo) x, by(g)
scalar r_stat = _rc
capture gcollapse (mean) s, by(g)
scalar r_str = _rc
capture gcollapse (mean) g=x, by(g)
scalar r_tby = _rc
capture gcollapse (mean) z=x (sum) z=b, by(g)
scalar r_dup = _rc
capture gcollapse (mean) x, by(nosuch)
scalar r_by = _rc
capture gcollapse (p100) x, by(g)
scalar r_p100 = _rc
capture gcollapse (mean) x, by(g) freq
scalar r_freq = _rc
capture gcollapse (sd) x [pw=w], by(g)
scalar r_pw = _rc
capture gcollapse (mean) m_* = x*, by(g)
scalar r_wild = _rc
capture gcollapse (mean) x if x > 1000, by(g)
scalar r_noobs = _rc
capture gcollapse (mean) b [aw=neg], by(g)
scalar r_neg = _rc
capture gcollapse (mean) b, by(g) labelprogram(myprog)
scalar r_lprog = _rc
capture gcollapse (mean) b, by(g) merge
scalar r_exists = _rc
"
    );
    run(data_case("gtools_gcollapse_errors", 13, &script));
}

// ============================================================================================
// gegen
// ============================================================================================

#[test]
fn gtools_gegen_functions() {
    let script = format!(
        "{SETUP}
gegen mb = mean(b), by(g)
{}
gegen tb = total(b), by(g)
gegen cy = count(y), by(g)
gegen nu = nunique(y), by(g)
gegen nm = nmissing(y), by(g)
gegen md = median(b), by(g)
gegen p25 = pctile(b), by(g) p(25)
gegen sd = sd(b), by(g)
gegen mn = min(x), by(g)
gegen mx = max(l), by(g)
gegen rg = range(x), by(g)
gegen fi = first(y), by(g)
gegen la = last(y), by(g)
gegen fnm = firstnm(y), by(g)
gegen lnm = lastnm(y), by(g)
gegen iq = iqr(b), by(g)
gegen pc = percent(b), by(g)
gegen sk = skew(b), by(g)
gegen ku = kurt(b), by(g)
gegen s2 = select(b), by(g) n(2)
gegen sm1 = select(b), by(g) n(-1)
gegen vr = variance(l), by(g)
gegen cvb = cv(b), by(s)
gegen gmn = geomean(b)
{}
gegen ns = nansum(y), by(s)
gegen tg = tag(gm)
{}
gegen tgm = tag(gm), missing
gegen gr = group(s gm)
{}
gegen grm = group(gm s), missing counts(cnt)
",
        grab("ge1", SHAPE),
        grab("ge2", SHAPE),
        grab("ge3", SHAPE),
        grab("ge4", SHAPE)
    );
    run(data_case("gtools_gegen_functions", 16, &script));
}

#[test]
fn gtools_gegen_prefix_weights_expressions() {
    let script = format!(
        "{SETUP}
sort g x
by g: gegen pm = mean(b)
{}
sort s x
by s: gegen pmx = max(x)
gegen wm = mean(b) [aw=w], by(g)
gegen wc = count(b) [fw=w], by(g)
gegen wsd = sd(b) [fw=w], by(g)
gegen im = mean(b) if x > 6, by(g)
{}
gegen em = mean(b * 2), by(g)
gegen ex = max(x + 1), by(g)
gegen ec = count(y / 2), by(g)
gegen double dm = max(x), by(g)
gegen int it = sum(x), by(g)
gegen mb = mean(b), by(g)
gegen mb = median(x), by(g) replace
{}
",
        grab("pr", SHAPE),
        grab("ifs", SHAPE),
        grab("rep", SHAPE)
    );
    run(data_case("gtools_gegen_prefix_weights", 12, &script));
}

/// `by g:` counts rows within the groups in the argument only, `by(g)` nowhere.
#[test]
fn gtools_gegen_counts_rows_in_the_argument() {
    let script = format!(
        "{SETUP}
gen o = _n
sort g o
by g: gegen double first = total(o * (_n == 1))
by g: gegen double lag = max(o[_n-1])
by g: gegen double last = firstnm(o / (_n == _N))
by g: gegen double some = total(o * _N) if _n > 2
by g: gegen double wide = mean(_n) [fw = _n]
gegen double first_by = total(o * (_n == 1)), by(g)
gegen double lag_by = max(o[_n-1]) if _n > 2, by(g)
gegen double size_by = mean(_N), by(g)
sort o
"
    );
    run(data_case("gtools_gegen_counts_rows", 0, &script));
}

#[test]
fn gtools_gegen_fallback_and_errors() {
    let script = format!(
        "{SETUP}
quietly summarize x
gegen rm = rowmean(x b)
scalar fb_N = r(N)
gegen rt = rowtotal(x b)
gegen rnm = rownonmiss(x y b)
capture gegen z1 = rawsum(b), by(g)
scalar r_raw = _rc
capture gegen z2 = foo(b), by(g)
scalar r_foo = _rc
capture gegen z3 = mean(b), by(nosuch)
scalar r_by = _rc
capture gegen z4 = count(s), by(g)
scalar r_str = _rc
capture gegen z5 = select(b), by(g)
scalar r_sel = _rc
capture gegen z6 = group(g), label
scalar r_lab = _rc
capture gegen rm = mean(b)
scalar r_exists = _rc
capture gegen z7 = sd(b) [pw=w], by(g)
scalar r_pw = _rc
capture gegen z8 = tag(g), by(g)
scalar r_tagby = _rc
capture by g: gegen z9 = mean(b), by(s)
scalar r_byby = _rc
"
    );
    run(data_case("gtools_gegen_fallback_errors", 11, &script));
}

// ============================================================================================
// greshape
// ============================================================================================

#[test]
fn gtools_greshape_long() {
    let plain = format!(
        "{WIDE}
capture noisily greshape long inc, i(id) j(year)
scalar l_rc = _rc
scalar l_N = r(N)
"
    );
    run(data_case("gtools_greshape_long", 2, &plain));
    let sorted = format!(
        "{WIDE}
sort id
capture noisily greshape long inc, by(id) keys(year) fast
scalar ls_rc = _rc
"
    );
    run(data_case("gtools_greshape_long_sorted", 1, &sorted));
    let string = format!(
        "{WIDE}
drop inc1 inc2 inc3
capture noisily greshape long inc u, i(id) j(t) string
scalar lstr_rc = _rc
"
    );
    run(data_case("gtools_greshape_long_string", 1, &string));
    let default_j = format!(
        "{WIDE}
drop inca incb ua ub
capture noisily greshape long inc, i(id) nochecks unsorted
scalar lj_rc = _rc
"
    );
    run(data_case("gtools_greshape_long_default_j", 1, &default_j));
}

#[test]
fn gtools_greshape_wide() {
    let plain = format!(
        "{LONG}
capture noisily greshape wide x y, i(id) j(year)
scalar w_rc = _rc
"
    );
    run(data_case("gtools_greshape_wide", 1, &plain));
    let formatted = format!(
        "{LONG}
capture noisily greshape wide x, by(id) keys(year) labelformat(#stubname# #keyvalue#) xi(drop)
scalar wf_rc = _rc
"
    );
    run(data_case("gtools_greshape_wide_labelformat", 1, &formatted));
    let string = format!(
        "{LONG}
gen str2 yr = \"y\" + string(year)
drop year
capture noisily greshape wide x y, i(id) j(yr) string
scalar ws_rc = _rc
"
    );
    run(data_case("gtools_greshape_wide_string", 1, &string));
}

#[test]
fn gtools_greshape_errors() {
    let script = format!(
        "{WIDE}
capture greshape long inc, i(sex) j(year)
scalar r_dupi = _rc
capture greshape long q, i(id) j(t)
scalar r_stub = _rc
capture greshape long inc, i(nosuch) j(t)
scalar r_i = _rc
capture greshape long inc, i(id) j(sex)
scalar r_jexists = _rc
capture greshape foo inc, i(id) j(t)
scalar r_sub = _rc
{LONG}
replace k = _n
capture greshape wide x, i(id) j(year)
scalar r_vary = _rc
"
    );
    run(data_case("gtools_greshape_errors", 6, &script));
}

// ============================================================================================
// gduplicates
// ============================================================================================

#[test]
fn gtools_gduplicates() {
    let script = format!(
        "{SETUP}
quietly summarize x
capture noisily gduplicates report g s
scalar dr_rc = _rc
scalar dr_uv = r(unique_value)
scalar dr_N = r(N)
capture noisily gduplicates tag g s, gen(dt)
scalar dt_rc = _rc
scalar dt_N = r(N)
capture noisily gduplicates list g s
scalar dl_rc = _rc
capture noisily gduplicates examples g
scalar de_rc = _rc
capture gduplicates drop g
scalar dd_noforce = _rc
capture noisily gduplicates drop g s, force
scalar dd_rc = _rc
scalar dd_N = r(N)
scalar dd_ndrop = r(N_drop)
"
    );
    run(data_case("gtools_gduplicates", 11, &script));
}

// ============================================================================================
// glevelsof
// ============================================================================================

#[test]
fn gtools_glevelsof() {
    let mut script = format!(
        "{SETUP}
gen float fr = _n / 10
gen double tiny = 1e-5 * _n
replace tiny = 1e20 in 1
replace tiny = 2.5e15 in 2
replace tiny = -0.001 in 3
replace tiny = 0.125 in 4
replace tiny = 123456789.25 in 5
"
    );
    let calls: &[(&str, &str)] = &[
        ("a", "g"),
        ("b", "y"),
        ("c", "y, missing"),
        ("d", "neg"),
        ("e", "neg, separate(,)"),
        ("f", "fr"),
        ("g", "tiny"),
        ("h", "s"),
        ("i", "s, clean separate(;)"),
        ("j", "g s"),
        ("k", "g s, colseparate(-) clean"),
        ("l", "g if x > 20"),
        ("m", "g in 2/4, s(|)"),
        ("n", "g, nolocalvar"),
        ("o", "x if x > 1000"),
    ];
    for (tag, call) in calls {
        script.push_str(&format!(
            "capture noisily glevelsof {call}\nscalar {tag}_rc = _rc\n{}\n{}\n",
            grab(tag, SHAPE),
            grab_macros(tag, &["levels", "sep", "colsep"])
        ));
    }
    script.push_str(
        "capture noisily glevelsof b, local(lv)
scalar lv_txt = \"`lv'\"
capture glevelsof g, matrow(M)
scalar r_matrow = _rc
capture glevelsof x, format(%5.2f)
scalar r_format = _rc
capture glevelsof nosuch
scalar r_nosuch = _rc
",
    );
    run(scalar_case("gtools_glevelsof", 124, &script));
}

// ============================================================================================
// gunique / gdistinct / gisid
// ============================================================================================

#[test]
fn gtools_gunique_gdistinct() {
    let unique_shape: &[&str] = &["N", "J", "unique", "minJ", "maxJ"];
    let distinct: &[&str] = &["N", "ndistinct", "J", "minJ", "maxJ"];
    let script = format!(
        "{SETUP}
capture noisily gunique g
scalar u1_rc = _rc
{}
capture noisily gunique g s
{}
capture noisily gunique y
{}
capture noisily gunique y, missing
{}
capture noisily gunique g if x > 6
{}
capture noisily gunique s, by(g) gen(ng)
{}
capture gunique g, unsorted
scalar r_unsorted = _rc
capture noisily gdistinct g y s
{}
matrix d1 = r(distinct)
capture noisily gdistinct g y, missing
{}
matrix d2 = r(distinct)
capture noisily gdistinct g s, joint
{}
matrix d3 = r(distinct)
capture gdistinct g, sort
scalar r_sort = _rc
",
        grab("u1", unique_shape),
        grab("u2", unique_shape),
        grab("u3", unique_shape),
        grab("u4", unique_shape),
        grab("u5", unique_shape),
        grab("u6", unique_shape),
        grab("d1", distinct),
        grab("d2", distinct),
        grab("d3", distinct)
    );
    run(data_case("gtools_gunique_gdistinct", 48, &script).require_matrices(["d1", "d2", "d3"]));
}

#[test]
fn gtools_gisid() {
    let footprint: &[&str] = &[
        "N", "J", "minJ", "maxJ", "kvar", "knum", "kint", "kstr", "kstrL",
    ];
    let script = format!(
        "{SETUP}
gen int id = _n
gen double xd = _n / 2
replace xd = . in 4
capture noisily gisid id
scalar i1_rc = _rc
{}
{}
matrix inv1 = r(invert)
capture noisily gisid s id
scalar i2_rc = _rc
{}
{}
matrix inv2 = r(invert)
capture noisily gisid xd, missok
scalar i3_rc = _rc
{}
capture noisily gisid g if x <= 9
scalar i4_rc = _rc
{}
capture gisid g
scalar i5_rc = _rc
scalar i5_N = r(N)
capture gisid xd
scalar i6_rc = _rc
capture gisid id, sort
scalar i7_rc = _rc
capture gisid nosuch
scalar i8_rc = _rc
",
        grab("i1", footprint),
        grab_macros("i1", &["byvars", "bynum", "bystr"]),
        grab("i2", footprint),
        grab_macros("i2", &["byvars", "bynum", "bystr"]),
        grab("i3", footprint),
        grab("i4", footprint)
    );
    run(scalar_case("gtools_gisid", 51, &script).require_matrices(["inv1", "inv2"]));
}

// ============================================================================================
// gstats
// ============================================================================================

const SUM_DETAIL: &[&str] = &[
    "N",
    "sum_w",
    "sum",
    "mean",
    "min",
    "max",
    "Var",
    "sd",
    "p1",
    "p5",
    "p10",
    "p25",
    "p50",
    "p75",
    "p90",
    "p95",
    "p99",
    "skewness",
    "kurtosis",
    "smallest1",
    "smallest2",
    "smallest3",
    "smallest4",
    "largest1",
    "largest2",
    "largest3",
    "largest4",
    "J",
    "minJ",
    "maxJ",
];

#[test]
fn gtools_gstats_summarize() {
    let script = format!(
        "{SETUP}
capture noisily gstats sum b
{}
capture noisily gstats sum b y, by(g)
{}
capture noisily gstats sum b [fw=w]
{}
capture noisily gstats sum b [aw=w] if x > 3
{}
capture noisily gstats sum y, nodetail
{}
capture noisily gstats sum l, meanonly
{}
capture gstats sum
scalar r_novar = _rc
",
        grab("s1", SUM_DETAIL),
        grab("s2", SUM_DETAIL),
        grab("s3", SUM_DETAIL),
        grab("s4", SUM_DETAIL),
        grab("s5", SUM_DETAIL),
        grab("s6", SUM_DETAIL)
    );
    run(scalar_case("gtools_gstats_sum", 181, &script));
}

/// Only what the command stores: the table is refused ([`gtools_unsupported_features_are_named_199`]).
#[test]
fn gtools_gstats_tab() {
    let script = format!(
        "{SETUP}
quietly gstats tab b, by(g)
scalar t1_rc = _rc
{}
quietly gstats tabstat b x if x > 6
scalar t2_rc = _rc
{}
capture gstats tab b, by(g) nototal
scalar r_nototal = _rc
",
        grab("t1", &["J", "minJ", "maxJ", "N"]),
        grab("t2", &["J", "minJ", "maxJ", "N"])
    );
    run(scalar_case("gtools_gstats_tab", 11, &script));
}

#[test]
fn gtools_gstats_winsor() {
    let cuts: &[&str] = &["cutlow", "cuthigh", "J", "minJ", "maxJ", "N"];
    let script = format!(
        "{SETUP}
capture noisily gstats winsor b y
scalar w1_rc = _rc
{}
capture noisily gstats winsor b, cuts(10 90) by(g) suffix(_x)
scalar w2_rc = _rc
{}
capture noisily gstats winsor y neg, trim cuts(5 80)
scalar w3_rc = _rc
capture noisily gstats winsor x, gen(xw) label cuts(20 80)
scalar w4_rc = _rc
capture noisily gstats winsor l if g != 1, prefix(p_) cuts(25 75)
scalar w5_rc = _rc
capture noisily gstats winsor b [fw=w], gen(bf) cuts(30 70)
scalar w6_rc = _rc
{}
capture noisily gstats winsor neg, replace cuts(10 90)
scalar w7_rc = _rc
capture gstats winsor b
scalar r_exists = _rc
",
        grab("w1", cuts),
        grab("w2", cuts),
        grab("w6", cuts)
    );
    run(data_case("gtools_gstats_winsor", 26, &script));
}

#[test]
fn gtools_fasterxtile() {
    let script = format!(
        "{SETUP}
capture noisily fasterxtile q4 = b, nquantiles(4)
scalar fx1_rc = _rc
capture noisily fasterxtile q3 = y if g != 2, nq(3)
scalar fx2_rc = _rc
"
    );
    run(data_case("gtools_fasterxtile", 2, &script));
}

// ============================================================================================
// Rustata-only: named `_rc = 199` boundaries
// ============================================================================================

#[test]
fn gtools_unsupported_features_are_named_199() {
    let calls: &[&str] = &[
        "gegen z = mean(b), by(g) fill(missing)",
        "greshape spread x, i(id) j(year)",
        "greshape gather inc1 inc2, values(v) keys(k)",
        "greshape long inc, i(id) j(year) dropmiss",
        "greshape long inc, i(id) j(year) match(regex)",
        "glevelsof g, gen(lv_)",
        "glevelsof g, numfmt(%5.1f)",
        "gstats range x",
        "gstats transform x",
        "gstats hdfe x, absorb(g)",
        "gstats moving x",
        "gstats sum b, tab",
        "gstats sum b, separator(2)",
        "gstats sum b, format",
        "noisily gstats tab b",
        "noisily gstats tab b, by(g)",
        "gstats tab b, stats(mean sd p50)",
        "gstats tab b, stat(nonsense)",
        "gstats tab b, by(g) s(mean)",
        "gstats tab b, columns(stats)",
        "gstats tab b, format(%9.2f)",
        "gquantiles q = b, xtile nquantiles(4)",
        "fasterxtile q = b, nq(4) by(g)",
    ];
    let mut script = String::from(SETUP);
    let mut names = Vec::new();
    for (k, call) in calls.iter().enumerate() {
        script.push_str(&format!("capture {call}\nscalar u{k} = _rc\n"));
        names.push(format!("u{k}"));
    }
    script.push_str("* @OBSERVE\n");
    let case = DiffCase::new("gtools_unsupported_199", script)
        .require_scalars(names.iter().map(|n| scalar_key::scalar(n)));
    let observed = RustataEngine::new()
        .execute(&case)
        .unwrap_or_else(|e| panic!("Rustata run failed: {e:?}"));
    for (k, call) in calls.iter().enumerate() {
        assert_eq!(
            observed.scalars.get(&scalar_key::scalar(&format!("u{k}"))),
            Some(&ScalarValue::Float(199.0)),
            "`{call}` must fail with a named _rc = 199"
        );
    }
}
