//! Clean-room synthetic parity tests for two commands that showed numbers which are not there:
//! autocorrelations of a constant, and `ereturn display, eform()` with coefficients for ratios.
//!
//! Each case ends with a dataset of what the commands leave in `r()`: lines of names and numbers, and
//! the return codes.

use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

/// The commands run `quietly`: the golden would also hold what is on the screen, without comparing it.
fn compare(name: &str, commands: &str) {
    let commands = format!("{COLLECT}{commands}{STORE}");
    let case = DiffCase::new(name, "quietly do commands.do\n")
        .with_input_file("commands.do", commands.into_bytes())
        .compare_dataset(true);
    run_case_from_env(&case, &GoldenStore::workspace_default())
        .unwrap_or_else(|e| panic!("{name} parity failed: {e:?}"));
}

/// Without a variance there is no autocorrelation, also where the mean of the constant is not exact.
#[test]
fn a_constant_has_no_autocorrelations() {
    compare(
        "corrgram_constant",
        r#"
set obs 20
generate t = _n
tsset t
generate double y = .
generate float f = .
foreach constant in .1 1/3 _pi 1e10+.1 -2.7 5 0 {
    quietly replace y = `constant'
    quietly replace f = `constant'
    foreach name in y f {
        keep_r corrgram `name', lags(4)
    }
    keep_r corrgram y
    keep_r corrgram y, lags(4) yw
    keep_r wntestq y, lags(4)
}
"#,
    );
}

/// What counts is the sample. `yw` takes the partial autocorrelations of all rows.
#[test]
fn a_sample_can_be_constant() {
    compare(
        "corrgram_constant_sample",
        r#"
set obs 40
generate t = _n
tsset t
generate double y = cond(t > 20, .1 + .01 * t, .1)
generate double one = cond(t == 7, .2, .1)
generate double tiny = 1 + .001 * (mod(t * 7, 11) + mod(t * 3, 5))
foreach sample in "if t <= 20" "in 1/20" "if t <= 20 & t != 9" "if t <= 21" "" {
    keep_r corrgram y `sample', lags(4)
    keep_r corrgram y `sample', lags(4) yw
}
keep_r corrgram one in 1/20, lags(4)
keep_r corrgram one in 1/20 if t != 7, lags(4)
keep_r corrgram tiny, lags(4)
foreach call in "in 3, lags(4)" "in 3, lags(1)" "in 3" "in 3/4" "in 3/4, lags(2)" "in 3/4, lags(1)" "if t > 99" "if t > 99, lags(1)" ", lags(0)" ", lags(-1)" ", lags(40)" {
    keep_r corrgram y `call'
}
foreach sample in "if mod(t, 2)" "if inlist(mod(t, 4), 1, 2)" {
    corrgram tiny `sample', lags(4)
    // Stata has a zero for a lag without any pair.
    mata: all = st_matrix("r(AC)") \ st_matrix("r(Q)") \ st_matrix("r(P)")
    mata: keep("gaps `sample'", (cols(all), cols(st_matrix("r(PAC)")), all[1, 4], all[2, 4], all[3, 4]))
}
"#,
    );
}

/// The numbers that `ac` and `pac` draw, and the test for serial correlation after a perfect fit.
#[test]
fn a_constant_has_no_other_serial_correlation() {
    compare(
        "ac_pac_bgodfrey_constant",
        r#"
set graphics off
set obs 30
generate t = _n
tsset t
generate double x = mod(t * 7, 11) + mod(t, 4) / 4
generate double y = .
foreach constant in .1 1/3 1e10+.1 0 {
    quietly replace y = `constant'
    foreach graph in "ac y in 1/20" "pac y" "pac y in 1/20" "ac y if t != 9" {
        capture drop shown
        capture `graph', lags(4) generate(shown)
        local rc = _rc
        quietly count if shown < .
        mata: keep("`constant' `graph' rc, lags with a number", (`rc', `r(N)'))
    }
    foreach model in "y x" "y" "y x if t != 9" {
        quietly regress `model'
        keep_r estat bgodfrey, lags(1/3)
        keep_r estat bgodfrey, lags(2) small
        keep_r estat bgodfrey, lags(2) nomiss0
        keep_r estat bgodfrey, lags(2) nomiss0 small
    }
}
quietly replace y = cond(t == 7, .2, .1)
foreach graph in ac pac {
    drop shown
    `graph' y, lags(4) generate(shown)
    mata: keep("`graph'", st_data((1, 4), "shown")')
}
quietly regress y x
keep_r estat bgodfrey, lags(1/2)
replace y = 2 * x + sin(t)
quietly regress y x
replace y = 5
keep_r estat bgodfrey, lags(1/2)
// What counts is the outcome of today, however well the model fitted the one of the estimation.
foreach fitted in "2 * x + 1" "2 * x + 1 + 1e-10 * sin(t)" "1e6 + 1e-3 * x + 1e-3 * sin(t)" ".1" {
    foreach sample in "" "if t <= 20" "in 5/25" {
        foreach today in 5 "3 + x + sin(t)" "cond(t <= 20, 5, sin(t))" {
            quietly replace y = `fitted'
            quietly regress y x `sample'
            quietly replace y = `today'
            estat bgodfrey, lags(1/2)
            matrix chi2 = r(chi2)
            estat bgodfrey, lags(2) small
            mata: keep("`fitted' `sample', then `today'", (st_matrix("chi2"), st_matrix("r(F)"), st_matrix("r(df_r)")))
        }
    }
}
"#,
    );
}

/// `eform()` changes all coefficients, also the constant and the other parameters, but not those of a
/// model that has only cut points.
#[test]
fn ereturn_display_shows_ratios() {
    compare(
        "ereturn_display_eform",
        &format!(
            r#"{DATA}
foreach fit in "poisson count x i.g" "poisson count x, irr" "poisson count x, vce(cluster id)" "nbreg count x" "logit b x" "logistic b x" "regress y x i.g" "ologit o x" "ologit o" "mlogit o x" "glm count x, family(poisson)" "proportion g" {{
    quietly `fit'
    keep_r ereturn display, eform(IRR)
    keep_r ereturn display, eform("My ratio") level(80)
    quietly ereturn display, level(90)
    matrix T = r(table)
    mata: keep("`fit' plain", st_matrix("T")[(1, 5, 6, 9), 1]')
}}
"#
        ),
    );
}

/// The results of a program: several equations, free parameters, numbers that `exp()` cannot hold,
/// and `first` and `neq()`, which leave the later equations as they are.
#[test]
fn ereturn_display_shows_ratios_of_a_program() {
    compare(
        "ereturn_display_eform_program",
        r#"
program define post_them, eclass
    args b v names df
    tempname B V
    matrix `B' = (`b')
    matrix `V' = diag((`v'))
    matrix colnames `B' = `names'
    matrix rownames `V' = `names'
    matrix colnames `V' = `names'
    if "`df'" == "" ereturn post `B' `V'
    else ereturn post `B' `V', dof(`df')
end
post_them ".3, -.2, 1" ".04, .01, .25" "x z _cons"
keep_r ereturn display, eform(OR)
post_them ".3, -.2, 1" ".04, .01, .25" "x z _cons" 12
keep_r ereturn display, eform(OR) level(80)
post_them ".3, 800, -800, 709" ".04, 1, 1, 9" "x z w _cons"
keep_r ereturn display, eform(OR)
post_them "1, 0" "1e6, 0" "x z"
keep_r ereturn display, eform(OR)
post_them ".3, -.2, 1, 2, .5" ".04, .01, .25, .1, .2" "one:x one:_cons two:x two:_cons /:s"
foreach options in "" "first " "neq(1) " "neq(2) " "neq(9) " "neq(0) " "coeflegend " "selegend " "noci " "level(90) plus " {
    keep_r ereturn display, `options'eform(OR)
}
post_them "709, 709.05, -709.05" "1e-6, 1e-6, 1e-6" "x z w"
keep_r ereturn display, eform(OR)
post_them ".3, 1, -.2, .4" ".04, .25, .01, .09" "one:x two:z one:w two:q"
foreach options in "first " "neq(2) " "" {
    keep_r ereturn display, `options'eform(OR)
}
capture ereturn display, bogus
mata: keep("after an error", (rows(st_dir("r()", "numscalar", "*")), rows(st_dir("r()", "matrix", "*"))))
program define zero_equations, eclass
    ereturn scalar k_eform = 0
end
zero_equations
keep_r ereturn display, eform(OR)
// `first` counts more than `neq()`, in any order.
foreach names in "x z w" "one:x one:z two:x" "one:x two:x three:x" "one:x two:x /:s" {
    post_them ".3, 1, -.2" ".04, .25, .01" "`names'"
    foreach order in "" "first @" "@ first" "nofirst @" {
        mata: shown = J(1, 0, .)
        foreach number in 0 1 2 3 9 {
            local options = cond("`order'" == "", "@", "`order'")
            local options = subinstr("`options'", "@", "neq(`number')", 1)
            ereturn display, `options' eform(OR)
            mata: shown = shown, st_numscalar("r(k_eform)"), st_matrix("r(table)")[1, .]
        }
        mata: keep("`names' `order'", shown)
    }
}
"#,
    );
}

/// `etable` shows the results as `ereturn display` has shown them last, until the next fit. Only the
/// numbers are compared, because the layout of the file differs from Stata's.
#[test]
fn etable_follows_the_last_display() {
    compare(
        "etable_after_ereturn_display",
        &format!(
            r#"{DATA}
program define shown
    args when
    quietly etable, cstat(_r_b, nformat(%14.8f)) cstat(_r_lb, nformat(%14.8f)) export(shown.txt, replace)
    file open table using shown.txt, read
    file read table line
    mata: cells = J(1, 0, .)
    while r(eof) == 0 {{
        local last = real(word("`line'", -1))
        if `last' < . mata: cells = cells, `last'
        file read table line
    }}
    file close table
    mata: keep("`when'", cells)
end
foreach fit in "poisson count x" "logit b x" "regress y x" {{
    quietly `fit'
    quietly ereturn display, eform(IRR) level(80)
    shown "`fit', ratios"
    quietly summarize x
    shown "`fit', ratios, summarize"
    estimates store kept
    quietly ereturn display, level(90)
    shown "`fit', plain"
    quietly regress y x, level(70)
    shown "`fit', next fit"
    quietly `fit'
    shown "`fit', again"
    quietly estimates restore kept
    shown "`fit', restored"
    capture ereturn display, bogus
    shown "`fit', refused"
}}
"#
        ),
    );
}

/// Every option of Stata is accepted, whether the table follows it or not, and no other one.
#[test]
fn ereturn_display_knows_its_options() {
    compare(
        "ereturn_display_options",
        &format!(
            r#"{DATA}
keep_r ereturn display, bogus
quietly poisson count x
foreach option in eform eform() "eform( )" "eform(a) eform(b)" EFORM(a) efo(a) bogus or irr level level() level(80) l(80) level(5) "level(90) level(80)" LEVEL(90) noomitted omitted noomit vsquish noemptycells emptycells noempty baselevels base allbaselevels nobaselevels nofvlabel fvlabel nofvlab fvwrap(2) fvwrapon(word) cformat(%9.3f) cformat(bad) cformat() cformat pformat(%5.2f) sformat(%5.2f) nolstretch lstretch plus pl first f neq(1) neq(x) neq(1.5) coeflegend coefl selegend noci nopvalues nopv "noci nopvalues" cnsreport omit noempty fvlab fvl nofirst noplus "first nofirst" "plus noplus" "omit noomit" "vsquish novsquish" "vsquish vsquish" "noomit noomit" "coefl selegend" "noci coefl" citype(normal) citype(norm) citype(bogus) abbrev noabbrev "abbrev noabbrev" mcompare(noadjust) mcomp(noadj) mcompare(x) nonoci nonopv cformat(%9,2f) cformat(%21x) cformat(%-9,2fc) pformat(%16H) sformat(%d) markdown novsquish noheader notable post title(x) "eform(a) bogus" "vsquish, plus" {{
    keep_r ereturn display, `option'
}}
keep_r ereturn display x
keep_r ereturn display eform(a)
// Each option alone, then twice: as it is, with `no`, and with `nono`.
foreach name in first plus omitted emptycells baselevels allbaselevels fvlabel lstretch abbrev cnsreport vsquish markdown coeflegend selegend compare fullcnsr fullcnsreport ci pvalues {{
    mata: codes = J(1, 0, .)
    foreach one in "" no nono {{
        foreach two in "" "`name'" "no`name'" "nono`name'" {{
            capture ereturn display, `one'`name' `two'
            mata: codes = codes, `=_rc'
        }}
    }}
    mata: keep("`name'", codes)
}}
foreach options in "allbaselevels nobaselevels" "noallbaselevels baselevels" "nobaselevels compare noci" "noci nonoci nopvalues" "nonoci nopvalues" "coeflegend nocoeflegend selegend" "nocoeflegend selegend" "nofullcns" "nopv nonopv" "compar" "neq()" "nolevel(80)" "noeform(a)" {{
    capture ereturn display, `options'
    mata: keep("`options'", `=_rc')
}}
// Standardized coefficients belong to one command.
generate t = _n
tsset t
foreach fit in "regress y x" "newey y x, lag(1)" "areg y x, absorb(g)" "poisson count x" {{
    quietly `fit'
    mata: codes = J(1, 0, .)
    foreach options in b beta nobeta "beta nobeta" "beta noci" "beta nonoci" "nobeta nopvalues" "beta abbrev" "nobeta abbrev" "beta noabbrev" "beta eform(a) level(80)" {{
        capture ereturn display, `options'
        mata: codes = codes, `=_rc'
    }}
    mata: keep("`fit', beta", codes)
}}
"#
        ),
    );
}

/// The heading, and dots for what doesn't exist.
#[test]
fn what_is_on_the_screen() {
    let dir = tempfile::tempdir().unwrap();
    let mut session = rustata_kernel::session::StataSession::new(dir.path());
    let mut shown = |commands: &str| {
        let run = session.run_script(commands).expect("the commands run");
        assert_eq!(run.rc, 0, "{}", run.output);
        run.output
    };
    shown(DATA);
    shown("quietly poisson count x");
    assert!(shown("ereturn display").contains("Coefficient"));
    for (option, heading) in [
        ("IRR", "IRR"),
        ("\"My ratio\"", "My ratio"),
        ("exp(b)", "exp(b)"),
    ] {
        let table = shown(&format!("ereturn display, eform({option})"));
        assert!(
            table.contains(heading) && !table.contains("Coefficient"),
            "{table}"
        );
    }
    assert!(shown("ereturn display, eform(IRR) coeflegend").contains("Coefficient"));
    shown("generate t = _n\ntsset t\ngenerate double one = .1\nquietly regress one x");
    for command in ["corrgram one, lags(2)", "estat bgodfrey, lags(1/2)"] {
        let table = shown(command);
        let dots = table.split_whitespace().filter(|word| *word == ".").count();
        assert!(dots >= 4 && !table.contains("NaN"), "{table}");
    }
}

const DATA: &str = r#"
set obs 60
generate double x = mod(_n * 7, 11) / 4
generate byte g = mod(_n, 3)
generate double e = mod(_n * 13, 17) / 8
generate count = mod(_n * 5, 7)
generate byte b = mod(_n * 11, 7) + x > 4
generate o = 1 + (e + x > 1) + (e + x > 2.6)
generate id = mod(_n, 8)
generate double y = 1 + .3 * x - .2 * g + e
"#;

/// `keep_r` runs a command and keeps its return code and the names and numbers in `r()` as one line.
const COLLECT: &str = r#"
clear all
mata:
lines = J(0, 1, "")
string scalar as_line(string scalar what, real rowvector numbers)
{
    real scalar i
    string scalar line
    line = what + ":"
    for (i = 1; i <= cols(numbers); i++) {
        // Seven digits, and not the rounding error of a zero.
        line = line + " " + strofreal(abs(numbers[i]) < 1 ? round(numbers[i], 1e-7) + 0 : numbers[i], "%9.0g")
    }
    return(line)
}
void keep(string scalar what, real rowvector numbers)
{
    external string colvector lines
    lines = lines \ as_line(what, numbers)
}
void add(string scalar what, real rowvector numbers)
{
    external string colvector lines
    lines[rows(lines)] = lines[rows(lines)] + " | " + as_line(what, numbers)
}
void keep_all()
{
    string colvector found
    string matrix columns, rows
    real matrix cells
    real rowvector numbers
    real scalar i, j
    string scalar name
    found = sort(st_dir("r()", "numscalar", "*"), 1)
    found = select(found, substr(found, 1, 3) :!= "PT_")
    numbers = J(1, 0, .)
    for (i = 1; i <= rows(found); i++) numbers = numbers, st_numscalar("r(" + found[i] + ")")
    if (rows(found)) add(invtokens(found'), numbers)
    found = sort(st_dir("r()", "matrix", "*"), 1)
    for (i = 1; i <= rows(found); i++) {
        if (found[i] == "PT") continue
        name = "r(" + found[i] + ")"
        cells = st_matrix(name)
        columns = st_matrixcolstripe(name)
        rows = st_matrixrowstripe(name)
        for (j = 1; j <= cols(cells); j++) {
            // Stata tests no free parameter of its own commands, and stores `.b` for `z` and `p`.
            if (found[i] == "table" & columns[j, 1] == "/") cells[(3, 4), j] = J(2, 1, .)
        }
        add(found[i] + " " + invtokens(rows[., 2]') + ", " + invtokens((columns[., 1] :+ ":" :+ columns[., 2])'), vec(cells')')
    }
}
end
program define keep_r
    return clear
    capture `0'
    local rc = _rc
    mata: keep(st_local("0") + " rc", `rc')
    if `rc' == 0 mata: keep_all()
end
"#;

const STORE: &str = r#"
clear
mata: st_addobs(rows(lines))
mata: st_sstore(., st_addvar(max(strlen(lines)), "line"), lines)
"#;
