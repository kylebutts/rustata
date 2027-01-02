//! `cf`, lists of variables in exports, formats that `putexcel` keeps or sets, repeated names in
//! `reshape`, units of time in `tsset`, the old `parse`, `svyset, srs` and `: _length`.

use crate::helper_commands::check;

/// The command, its return code and what it leaves.
const TRY: &str = r#"
program try
    capture `0'
    local rc = _rc
    display `"`0' | `rc' | `r(Nsum)'"'
end
"#;

#[test]
fn cf_compares_variables_with_a_file() {
    let script = r#"
quietly set obs 11
generate x = _n
generate str3 s = "a" + string(_n)
generate double y = _n / 3
generate byte m = cond(_n == 2, ., 1)
generate only1 = 1
generate byte t = 1
generate strL big = "q"
generate a_name_longer_than_others = 1
quietly save one
quietly {
    drop only1 t
    replace a_name_longer_than_others = 2 in 3
    generate only2 = 1
    generate str1 t = "1"
    recast float y, force
    replace m = .a in 2
    replace big = "r" in 2/l
    replace x = 9 in 2/3
    replace s = "zz" in 4
    replace big = "a longer text, with blanks" in l
    format m %td
    save two
    use one, clear
}
quietly {
    format y %4.1f
    label define L 9 "nine" 2 "two"
    label values x L
}
foreach options in "" ", all" ", verbose" ", al v" {
    display "options `options'"
    capture noisily cf _all using two`options'
    display _rc " `r(Nsum)'"
    capture noisily cf _all using one`options'
    display _rc " `r(Nsum)'"
}
program refusals
    foreach c in "x using one" "x s using two" "only1 using two" "t x using two" "on using two" "x* using two" "x using two, V" "x using two, ALL" "x using two if x" "x using two in 1" "x using" "using two" "nosuch using two" "x using nofile" "x x using one" "x using one two" "x using two, a" "x using one, all all" "x using one, v verb" "x using one, A" {
        try cf `c'
    }
end
refusals
quietly drop in 4
try cf x using one
try cf nosuch using one
display _N " `: sortedby'"
"#;
    check(
        "cf_compares_variables_with_a_file",
        &format!("{TRY}{script}"),
    );
}

#[test]
fn exported_lists_repeat_variables() {
    let script = r#"
quietly set obs 2
generate a = _n
generate b = _n * 2
generate c = _n * 3
program lists
    foreach list in "a b a" "a a" "(a b)" "a(b)" "a (b)" "(a) (b)" "a - b" "a* a" "(a b) a" "a nosuch" {
        foreach word in outsheet outfile "export delimited" {
            capture erase f.txt
            capture `word' `list' using f.txt, replace
            display "`word' `list' | " _rc _continue
            capture file open in using f.txt, read text
            if !_rc {
                file read in line
                display `" `: subinstr local line "`=char(9)'" ";", all'"' _continue
                file close in
            }
            display
        }
        capture export excel `list' using f.xlsx, replace
        display "export excel `list' | " _rc
    }
    quietly export delimited () using f.txt, replace
    quietly import delimited using f.txt, clear
    quietly describe
    display "export delimited () | " r(N) " " r(k)
end
lists
"#;
    check("exported_lists_repeat_variables", script);
}

#[test]
fn reshape_with_repeated_names() {
    let script = r#"
program made
    drop _all
    quietly set obs 4
    generate id = ceil(_n / 2)
    generate t = mod(_n - 1, 2) + 1
    generate y = 10 * id + t
    generate k = 4 + id
end
program tried
    capture reshape `0'
    display `"`0' | "' _rc _continue
    quietly ds
    display " | `r(varlist)'"
end
foreach memory in "" " favor(memory)" " favor(speed)" {
    foreach c in "wide y, i(id id) j(t)" "wide y id, i(id) j(t)" "wide y, i(id t) j(t)" "wide y t, i(id) j(t)" "WIDE y, i(id) j(t)" "wide y, I(id) j(t)" "wide y k, i(id id k) j(t)" {
        made
        tried `c'`memory'
    }
    foreach c in "long y, i(id id) j(t)" "LONG y, i(id) j(t)" "long y, i(id) J(t)" {
        made
        quietly reshape wide y, i(id) j(t)
        quietly reshape clear
        tried `c'`memory'
    }
}
foreach c in "I id" "i id" "J t" "Xij y" "CLEAR" "clear" {
    made
    tried `c'
}
"#;
    check("reshape_with_repeated_names", script);
}

#[test]
fn units_of_time_can_be_cut_short() {
    let script = r#"
program shown
    args what
    display "`what' | " _rc " | `r(unit)' `r(unit1)' | `r(tsfmt)' | `r(tdelta)' | `: format t'"
    local names : r(scalars)
    display "    `: list sort names'"
end
program made
    drop _all
    quietly set obs 4
    generate id = ceil(_n / 2)
    generate t = mod(_n - 1, 2) + 1
end
program cut
    foreach c in "tsset id t, da" "tsset id t, yea" "tsset id t, cl" "tsset id t, hal" "xtset id t, g" "tsset id t, DAILY" "tsset id t, Delta(2)" "tsset id t, noq" "tsset id t, noquery" "tsset id t, noquer" "tsset id t, no" "tsset id t id" "tsset, clear daily" "tsset, clear delta(1)" {
        made
        capture `c'
        shown "`c'"
    }
end
cut
foreach format in %d %-d %dm_d_Y %dD_m_Y %td %tdm_d_Y %-td %9.0g %tg {
    made
    format t `format'
    capture tsset id t
    shown "`format'"
}
made
quietly drop in 1/l
capture tsset id t
shown "no rows"
capture xtset id t, daily
shown "no rows, daily"
foreach c in "xtset id t, daily" "xtset id t" {
    made
    quietly drop in 1/l
    quietly save none, replace
    quietly use none, clear
    `c'
    display "`c' without rows | " c(changed)
}
foreach times in "1 2 ." "1 2 .a" "1 .a ." ".a .b .c" ".a . ." ". . ." {
    made
    quietly drop in 4
    forvalues row = 1/3 {
        quietly replace t = `: word `row' of `times'' in `row'
    }
    capture tsset t
    display "times `times' | " _rc " | " r(tmin) " " r(tmax) " " r(gaps) " | `r(tmins)' `r(tmaxs)'"
}
"#;
    check("units_of_time_can_be_cut_short", script);
}

#[test]
fn old_parse_and_small_helpers() {
    let script = r#"
program old
    version 5
    local varlist `"$V"'
    local if `"$I"'
    local in "opt"
    local weight `"$W"'
    local using `"$U"'
    parse "`*'"
    global got "v=`varlist' if=`if' in=`in' w=`weight' e=`exp' u=`using'"
end
program tried
    global V "`1'"
    global I "`2'"
    global W "`3'"
    global U "`4'"
    global got ""
    capture old `5'
    display "`1';`2';`3';`4';`5' | " _rc
    display "  $got"
end
quietly set obs 3
generate x = _n
generate y = 2
tried "req ex" "opt" "" "" "x if y == 2"
tried "req ex" "opt nopre" "" "" "x if y == 2"
tried "req ex" "opt noprefix" "" "" "x"
tried "req ex" "req pre" "" "" "x"
tried "req ex" "other" "" "" "x"
tried "req ex" "opt" "aweight fweight" "" "x [fw=y]"
tried "req ex" "opt" "aweight noprefix" "" "x [w=y] in 1/2"
tried "req ex" "opt" "aweight noprefix" "" "x [fw=y]"
tried "req ex" "opt" "fweight pre" "" "x [fw=y]"
tried "req ex" "opt" "" "opt" "x using f"
tried "req ex" "opt" "" "req nopre" "x using f"
tried "opt ex none" "opt" "" "" ""
tried "none" "opt" "" "" ""
tried "opt" "opt" "" "" ""
tried "ex" "opt" "" "" ""
tried "req ex max(1)" "opt" "" "" "x y"
tried "req ex" "opt" "opt aweight" "" "x [fw=y]"
tried "req ex" "opt" "opt" "" "x"
tried "req new max(1)" "opt" "" "" "made"
program add
    version 5
    local varlist "req new"
    parse "`*'"
    global got "`varlist' | `typlist'"
end
foreach list in "double p q" "str5 r" "s" "byte(u v) long w" {
    global got ""
    capture add `list'
    display "add `list' | " _rc " | $got"
}
foreach name of varlist _all {
    display "`name' `: type `name''"
}
keep x y

program designs
    foreach c in "svyset, srs" "svyset x, srs" "svyset [pw=y], srs" "svyset, srs srs" "svyset, SRS" "svyset, srs strata(y)" "svyset, srs clear" "svyset, srs clear clear" "svyset, srs clear(x)" "svyset, srs singleunit(certainty)" "svyset, srs vce(linearized)" "svyset, srs dof(5)" "svyset, srs psu(y)" "svyset, sr" {
        quietly svyset x [pw=y]
        capture `c'
        display "`c' | " _rc _continue
        quietly svyset
        display " | `r(settings)' | `r(su1)'"
    }
end
designs
quietly svyset, clear
quietly regress x y
foreach c in "_prefix_footnote" "_prefix_footnote, any" "_prefix_footnote x" {
    capture `c'
    display "`c' | " _rc " `e(cmd)'"
}
program widths
    foreach text in "abc d" "Study ID" "0.37 (0.28, 0.47)" "{bf:abc}" "I{sup:2}" "{&alpha}" "é" "–" "{it:{bf:ab}}" "a{b" "" {
        display %6.4f `: _length "`text'"'
    }
    foreach text in "{&lt}5{&gt}" "{&plusmn}{&minus}{&degree}" "{&times}" "{&nope}x" "{res:a}{txt:b}" "{ul:a{&beta}}" {
        display %6.4f `: _length "`text'"'
    }
    foreach text in "{BF:a}" "{bf:{x}}" "{sans:a}" "{stSans:a}" "{bf}a" "{&alpha }" "{ &alpha}" "{ul on}ab{ul off}" "{reset}a" "{p = 0.05}" {
        display %6.4f `: _length "`text'"'
    }
    local open = char(123)
    display %6.4f `: _length "`open'bf:a"' " " %6.4f `: _length "`open'&alpha"'
end
widths
capture local width : _length abc d
display _rc " `: _length abc'"
local width : _length `"`"abc"'"'
display "`width'"

generate text = "a"
quietly tsset x
foreach c in tsunab fvunab {
    foreach list in "text" "L.text" "L(1/2).text" "L(1/2)(y text)" "(L.text)" "D.text y" "L.(y text)" "(y L.text)" "y#L.text" {
        local names
        capture `c' names : `list'
        display "`c' `list' | " _rc " `names'"
    }
}
"#;
    check("old_parse_and_small_helpers", script);
}

#[test]
fn panel_options_beside_noquery_and_clear() {
    let script = r#"
quietly set obs 6
generate id = ceil(_n / 3)
generate t = _n - 3 * (id - 1)
quietly save panel
program panel
    quietly use panel, clear
    if strpos("`0'", ",") == 6 quietly xtset id t
    capture `0'
    display "`0' | " _rc " `: format t' `_dta[_TStvar]' `_dta[iis]'"
end
foreach options in "q noq" "noqu quarterly" "q noquery" "y noq" "clear noq" {
    panel xtset id t, `options'
    panel tsset id t, `options'
    panel xtset id, `options'
}
panel xtset id t, clear clear
foreach options in noq "q noq" "clear noq" "clear noquery" "clear clear" clear {
    panel xtset, `options'
    panel tsset, `options'
}
"#;
    check("panel_options_beside_noquery_and_clear", script);
}
