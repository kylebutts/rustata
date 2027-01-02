//! Clean-room parity test on made-up data: `gmm` with the instruments of `xtinstruments()`.

use rustata_kernel::session::StataSession;
use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

/// One equation with `winitial(xt)`, and two equations with a sample each and a matrix to start from.
#[test]
fn gmm_with_panel_instruments() {
    let mut calls = String::new();
    let one = "(y - {l}*l - {k}*k - {xh: v v2} - {a0})";
    for (rows, options) in [
        ("", "quickd instruments(1: v2) xtinstruments(l k, l(0/.))"),
        ("", "xtinstruments(l k, l(0/.)) vce(cluster grp)"),
        ("", "instruments(v2, noconstant) xtinstruments(l k, l(0/.))"),
        (
            "",
            "xtinstruments(l, l(0/.)) xtinstruments(k, l(1 3)) instruments(v2)",
        ),
        ("if t > 1", "xtinstruments(l k, l(0/.)) instruments(v)"),
        (
            "if t != 3",
            "xtinstruments(1: l k, l(2/.)) instruments(1: v v2)",
        ),
        ("if !hole", "xtinstruments(L.l k, l(0/2)) instruments(v2)"),
        (
            "",
            "xtinstruments(l k, l(0/.)) instruments(v2) conv_maxiter(1)",
        ),
    ] {
        for start in ["xt L", "xt D"] {
            calls += &format!("see {one} {rows}, {options} winitial({start}) onestep\n");
        }
    }
    calls += &format!("see {one}, xtinstruments(l k, l(0/.)) winitial(xt L) twostep\n");

    let lists = "xtinstruments(l k, l(0/1)) winitial(xt L)";
    for options in [
        "twostep wmatrix(robust) vce(cluster grp)",
        "twostep wmatrix(cluster grp) vce(robust)",
        "igmm igmmiterate(3) wmatrix(robust) vce(cluster grp)",
    ] {
        calls += &format!("see {one}, {lists} {options}\n");
    }
    for list in [
        "L(1/2).l, l(0/1)",
        "L.(l k), l(0/1)",
        "l, lags(0 / .)",
        "l, l(0 / 2)",
    ] {
        calls += &format!("see {one}, xtinstruments({list}) winitial(xt L) onestep\n");
    }

    for (combination, instruments) in [
        ("i.g0 _cons", ""),
        ("k k _cons", "instruments(, noconstant)"),
    ] {
        let model = format!("(y - {{l}}*l - {{xb: {combination}}})");
        let options = format!("xtinstruments(l, l(0/1)) {instruments} winitial(xt L) onestep");
        calls += &format!("see {model}, {options}\n");
    }

    let two = "(1: y - {l}*l - {a0}) (2: y - {l}*l - {k}*lk - {a0} - {e0})";
    let quoted = r#"(1: y - {l}*l "-{a0}") (2: y - {l}*l "- {k}*lk" - {a0} - {e0})"#;
    let panel = "xtinstruments(1: l, l(0/1)) xtinstruments(2: l, l(0/1))";
    let lists = format!("{panel} instruments(2: lk)");
    for (model, options) in [
        (two, format!("{lists} nocommonesample onestep")),
        (two, format!("{lists} onestep")),
        (two, format!("{lists} nocommonesample twostep")),
        (
            two,
            format!("{lists} nocommonesample onestep vce(cluster grp)"),
        ),
        (
            two,
            format!("{lists} instruments(1: lhole) nocommonesample onestep"),
        ),
        (
            two,
            "xtinstruments(l, l(0/1)) instruments(lk) nocommonesample onestep".to_string(),
        ),
        (
            quoted,
            format!("{lists} nocommonesample onestep quickd technique(gn)"),
        ),
    ] {
        calls += &format!("sized {model}, {options}\n");
    }
    calls += &format!("sized {two} if t != 2, {lists} nocommonesample onestep\n");
    calls += &format!("sized {two} if t > 1, {lists} nocommonesample onestep\n");
    calls += "sized (y - {l}*l - {a0}), xtinstruments(l, l(0/1)) onestep\n";
    let missing = "instruments(1: lhole lk) instruments(2: k)";
    calls += &format!("sized {two}, {panel} {missing} nocommonesample onestep\n");
    // Omitted and collinear instruments.
    for instruments in ["i.g0 k", "k l k"] {
        for panel in ["", "xtinstruments(l, l(0/1))"] {
            calls += &format!(
                "sized (y - {{l}}*l - {{a0}}), {panel} instruments({instruments}) onestep\n"
            );
        }
    }
    calls += "see (y - {l}*l - {a0}) [pw=p], xtinstruments(l, l(0/1)) winitial(xt L) onestep\n";

    // Panels without a residual, a cluster or a variable of a combination, one with a single row,
    // and rows without a time.
    calls += "replace y = . if id == 7\nreplace v = . if id == 12\nreplace grp = . if id < 9\n\
              replace grp = .a if id == 8 & t > 2\n\
              drop if id == 9 & t > 1\nset obs 197\nreplace grp = 99 in 197\n";
    for (rows, options) in [("", "onestep"), ("", "twostep"), ("if t > 1", "onestep")] {
        calls += &format!(
            "see {one} {rows}, xtinstruments(l k, l(0/1)) winitial(xt L) {options} vce(cluster grp)\n"
        );
    }
    for options in ["winitial(xt L) onestep", "winitial(xt D) twostep"] {
        calls += &format!("see {one}, xtinstruments(l k, l(0/1)) {options}\n");
        calls +=
            &format!("see (D.y - {{b}}*D.l - {{c}}*D.k), xtinstruments(l, l(1/.)) {options}\n");
    }
    calls += &format!("sized {two}, {panel} {missing} nocommonesample onestep\n");
    calls += "replace grp = . if id == 20 & t == 1\n";
    calls += &format!("see {one}, xtinstruments(l, l(0/1)) winitial(xt L) vce(cluster grp)\n");
    calls += "replace lhole = . if id > 20\nreplace lk = . if id > 30\nreplace k = . if id > 30\n";
    calls += &format!("sized {two}, {panel} {missing} nocommonesample onestep\n");
    calls += "replace lhole = .\n";
    calls += &format!(
        "see {two}, {panel} {missing} nocommonesample onestep winitial(W)\nreplace t = 2 in 3\n"
    );
    calls += &format!("see {one}, xtinstruments(l, l(0/1)) winitial(xt L) onestep\n");

    let case = DiffCase::new(
        "gmm_panel_instruments",
        "quietly run calls.do\ntype seen.txt\n",
    )
    .with_input_file(
        "calls.do",
        format!("{DATA}\n{calls}\nfile close seen\n").into_bytes(),
    )
    .compare_stdout(true);
    run_case_from_env(&case, &GoldenStore::workspace_default())
        .unwrap_or_else(|err| panic!("Stata and Rustata must give the same: {err}"));
}

/// Stata mixes up the moments of the periods where panels start late, and clusters that are not in the
/// order of the panels: an error here, but only there.
#[test]
fn gmm_refuses_late_panels() {
    let lists = "xtinstruments(l, l(0/1)) winitial(xt L) onestep";
    let level = |rows| format!("gmm (y - {{l}}*l - {{a0}}) {rows}, {lists}");
    // The second equation has no panel instruments.
    let two = "gmm (1: y - {l}*l - {a0}) (2: y - {l}*l - {k}*k - {a0}), instruments(2: l k) \
               xtinstruments(1: l, l(0/1)) onestep";
    let (all, later) = (level(""), level("if t > 1"));
    let script = format!(
        "{DATA}\n{all} vce(cluster grp)\ngen int back = -grp\n\
         capture {all} vce(cluster back)\nassert _rc == 199\n\
         gen int start = grp if id != 5 | t == 1\n{later} vce(cluster start)\n\
         drop if id == 1 & t == 1\ncapture {all}\nassert _rc == 199\n\
         capture {later}\nassert _rc == 199\ngmm (D.y - {{l}}*D.l), {lists}\n\
         matrix W = I(12)\ncapture {two} winitial(W)\nassert _rc == 199\n\
         replace id = 99 if id == 1\nxtset id t\n{all}\ncapture {later}\nassert _rc == 199\n"
    );
    let folder = tempfile::tempdir().expect("a folder");
    let mut session = StataSession::new(folder.path().to_path_buf());
    session.run_script(&script).expect("the refusal");
}

const DATA: &str = r#"
clear all
set obs 40
gen int id = _n
gen double a = mod(_n*17, 41)/10 - 2
expand 5
bysort id: gen int t = _n
xtset id t
gen double k = a + .3*t + mod(_n*7919, 1009)/300 - 1.7
gen double l = .5*a + .3*k + mod(_n*10473, 997)/300 - 1.6
gen double v = .4*a + mod(_n*12997, 991)/300 - 1.6
gen double v2 = v^2
gen double y = .6*l + .3*k + a + .4*v + mod(_n*15485, 983)/900 - .5
gen byte hole = mod(_n, 17) == 0
gen byte g0 = mod(id, 3)
gen int grp = ceil(id/4)
gen double p = 1 + mod(_n, 3)
gen double lk = L.k
gen double lhole = L2.l
scalar n_calls = 0
file open seen using seen.txt, write text

program see
    capture gmm `0'
    local rc = _rc
    scalar n_calls = n_calls + 1
    file write seen (n_calls) " rc " (`rc') _n
    if `rc' exit
    foreach s in N n_moments N_clust J J_df rank xtinst1_n xtinst2_n converged {
        file write seen " `s' " %9.6g (e(`s'))
    }
    file write seen _n "`e(winit)' `e(xtlags1_1)' `e(inst_1)' `e(nocommonesample)'" _n
    tempname b V W S
    foreach m in b V W S {
        matrix ``m'' = e(`m')
    }
    forvalues j = 1/`= colsof(`b')' {
        file write seen " " %9.6g (`b'[1,`j']) " " %9.6g (sqrt(`V'[`j',`j']))
    }
    local names : colfullnames `W'
    file write seen _n "`names'" _n
    capture confirm matrix e(N_byequation)
    if !_rc {
        matrix `b' = e(N_byequation)
        file write seen "by equation " (`b'[1,1]) " " (`b'[1,2]) _n
    }
    foreach j in 1 3 6 {
        file write seen " " %9.5g (`W'[`j',`j']) " " %9.5g (`S'[`j',`j']) " " %9.5g (`S'[`j',2])
    }
    file write seen _n
end

* `gmm` with a starting matrix of the size that it takes.
program sized
    forvalues q = 2/40 {
        matrix W = I(`q')
        forvalues i = 1/`q' {
            matrix W[`i',`i'] = `i'
        }
        capture gmm `0' winitial("W")
        if _rc != 503 {
            see `0' winitial("W")
            exit
        }
    }
    file write seen "no size" _n
end
"#;
