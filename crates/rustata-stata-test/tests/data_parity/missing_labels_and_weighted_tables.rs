//! Labels of extended missing values in `: label` and `egen, concat() decode`, and two-way tables
//! with weights, against StataNow/SE 19.5.

use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

use crate::tabulate_summarize::printed_for;

const LABELED: &str = r#"clear
set obs 9
generate double x = cond(_n == 1, .a, cond(_n == 2, .b, cond(_n == 3, ., cond(_n == 4, .z, cond(_n < 8, _n / 2, 123456)))))
generate byte tag = cond(_n < 4, .c, 1)
generate plain = x
generate str3 s = " s"
label define l 2 "two" 3 "three" -1 "minus" 4 "a   " .a "Refused" .b "Does not know" .z "é b"
label define tags 1 "yes" .c "no answer"
label values x l
label values tag tags
"#;

#[test]
fn label_of_a_value() {
    let calls = r#"
foreach call in "(x) .a" "(x) .b" "(x) ." "(x) .z" "(x) .y" "(tag) .c" "(plain) .a" "(s) .a" "nosuch .b" "l .b" "l 2" "l 7" "l 2.5" "l 2.0" "l 2e0" "l 007" "l +7" "l -1" "l 99999999999" "l 2147483622" {
    foreach rest in "" " 3" ", strict" " 1, str" {
        capture local text : label `call'`rest'
        display "`call'`rest': " _rc " |`text'|"
        local text
    }
}
foreach call in "l .b 0" "l .b 99" "l 4" "l maxlength" "nosuch maxlength" "(tag) maxlength" "( x ) .a" "(x).a 4" "l .A" "l .aa" "l x" "l" "(x)" "l .a -1" "l .a 1.5" "l .a x" "l .a, upper" "(nosuch) .a" {
    capture local text : label `call'
    display "`call': " _rc " |`text'|"
    local text
}
forvalues i = 1/9 {
    local text : label (x) `=x[`i']'
    display "`i' `text'"
}
"#;
    printed_for(LABELED, "label_of_an_extended_missing_value", calls);
}

/// Texts and storage types.
#[test]
fn concat_with_decoded_missing_values() {
    let script = format!(
        r#"{LABELED}
egen one = concat(x), decode
egen several = concat(x tag plain s), decode punct("; ")
egen cut = concat(x tag s), decode maxlength(2)
egen some = concat(tag x) if _n > 2, decode format(%9.1f)
egen codes = concat(x tag)
decode x, generate(decoded)
decode x, generate(short) maxlength(3)
label define accents 2 "é" 3 "日本" 4 " no" .a "Écarté" .b "Refusé" .z "日本語"
label values x accents
foreach length in 1 2 3 6 {{
    egen letters`length' = concat(x x), decode maxlength(`length') punct("/")
    decode x, generate(alone`length') maxlength(`length')
}}
* @OBSERVE
"#
    );
    let case = DiffCase::new("concat_with_decoded_missing_values", script).compare_dataset(true);
    run_case_from_env(&case, &GoldenStore::workspace_default()).unwrap_or_else(|e| panic!("{e:?}"));
}

const WEIGHTED: &str = r#"clear
set obs 24
generate a = mod(_n, 3)
generate longname = mod(_n * _n, 5)
generate c = mod(_n, 2)
generate w = 1 + mod(_n, 4)
generate double third = w / 3
generate part = 1 + w / 8
generate double many = 1e6 * w * (1 + mod(_n, 5))
generate x = _n
sort c
"#;

#[test]
fn tests_refuse_weights() {
    let calls = r#"
foreach options in "" chi2 lrchi2 V gamma taub exact all "chi2 row" "nofreq V" "exact(2)" "row col cell" "matcell(F)" "matcell(F) chi2" {
    foreach weight in aw iw pw fw {
        foreach call in "tabulate a longname" "by c: tabulate a longname" "tab2 a longname" {
            quietly summarize x
            capture `call' [`weight'=w], `options'
            display "`call' [`weight'], `options': " _rc " " r(chi2) " " r(p_exact) " " r(mean)
        }
    }
}
quietly tabulate a longname [fw=w], all exact
display r(N) " " %12.0g r(chi2) " " %12.0g r(chi2_lr) " " %12.0g r(CramersV) " " %12.0g r(gamma) " " %12.0g r(ase_taub) " " %12.0g r(p_exact)
foreach call in "a longname [aw=-w], chi2" "a longname [aw=third] if x > 99, V" "a longname [iw=x - x], chi2" "a longname [aw=nosuch], chi2" "a nosuch [aw=w], chi2" "a longname [aw=w] if nosuch, chi2" "a [aw=w]" "a longname [aw=w], summarize(x)" "a longname [w=w], chi2" {
    capture tabulate `call'
    display "`call': " _rc
}
"#;
    printed_for(WEIGHTED, "tabulate_tests_refuse_weights", calls);
}

#[test]
fn weighted_counts_as_shown() {
    let calls = r#"
tabulate a longname [aw=third]
tabulate a longname [iw=third], row
tabulate a longname [aw=w], column nofreq
tabulate a longname [iw=part], cell
tabulate a longname [aw=part], row column cell
tabulate a c [iw=part]
tabulate a [iw=third]
tabulate a [aw=part]
tabulate a c [iw=many]
tabulate a c [fw=many]
tabulate a c [fw=100 * w]
tabulate a c if a < 2 & x < 5
"#;
    printed_for(WEIGHTED, "tabulate_weighted_counts_as_shown", calls);
}

/// The digits of a count alone in its row, in both tables, and where the commas end.
#[test]
fn digits_of_a_count() {
    let calls = r#"
foreach w in .3333333333333333 12.34567890123 26.433915211970076 38.34999990463257 1.9999999999999996 1234.5678901 1234.5678912 12345.678901 999999.95 1234567.8901 12345678.901 123456789.01 1234567890.1 12345678901 1e15 .00001234567 .000123456789 1e-7 99999999.4 99999999.5 999999999.4 999999999.5 {
    quietly replace third = cond(c, `w', 2000)
    tabulate a c [iw=third] if inlist(x, 1, 2)
    tabulate c [iw=third] if inlist(x, 1, 2)
}
"#;
    printed_for(WEIGHTED, "tabulate_digits_of_a_count", calls);
}

#[test]
fn estpost_tests_refuse_weights() {
    let calls = r#"
foreach options in "" chi2 lrchi2 gamma taub "chi2 nototal" "missing gamma" {
    foreach weight in aw iw pw fw {
        quietly regress x a
        capture estpost tabulate a longname [`weight'=w], `options'
        display "[`weight'], `options': " _rc " `e(cmd)' " e(N) " " e(chi2) " " %9.5f e(gamma)
    }
}
foreach call in "a longname [aw=w] if x > 99, chi2" "a longname [aw=-w], chi2" "a c [aw=w], exact" "a c [iw=w], exact" "a [aw=w]" "a longname [w=w], chi2" {
    capture estpost tabulate `call'
    display "`call': " _rc " `e(wtype)' " e(N)
}
"#;
    let show = format!("{WEIGHTED}\nprogram show\n{calls}\nend\n");
    let case = DiffCase::new(
        "estpost_tests_refuse_weights",
        "run show.do\nshow\n* @OBSERVE\n",
    )
    .with_input_file("show.do", show.into_bytes())
    .with_reference_ssc_packages(["estout"])
    .compare_stdout(true);
    run_case_from_env(&case, &GoldenStore::workspace_default()).unwrap_or_else(|e| panic!("{e:?}"));
}
