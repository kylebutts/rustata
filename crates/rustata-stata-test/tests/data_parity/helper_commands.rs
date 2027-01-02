//! Commands and functions that community programs call: `_marg_save`, `_mkvec`, `infix`,
//! `bsubstr()`, `bstrlen()`, `fmtwidth()`, `c(obs_t)` and `: tsnorm`.

use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

/// Compares what the case prints and the data that it leaves.
pub fn check(name: &str, script: &str) {
    let case = DiffCase::new(name, format!("clear all\n{script}\n* @OBSERVE\n"));
    let case = case.compare_dataset(true).compare_stdout(true);
    run_case_from_env(&case, &GoldenStore::workspace_default())
        .unwrap_or_else(|err| panic!("{}: {err}", case.case_id));
}

#[test]
fn byte_functions_and_format_widths() {
    check(
        "byte_functions_and_format_widths",
        r#"
quietly set obs 3
generate str8 s = cond(_n == 1, "añb", cond(_n == 2, "xyz", ""))
generate str8 cut = bsubstr(s, 4, .)
generate n = bstrlen(s)
display bsubstr("hello", 2, 3) "|" bsubstr("hello", -3, 2) "|" bstrlen("né")
foreach n in 100 101 32740 32741 {
    quietly set obs `n'
    display "`c(obs_t)' `=c(obs_t)'"
}
quietly keep in 1/3
foreach s in l ldl L2D2 s1 f2l lf sd dl2s12 q l.x "" s12s2 ds4s1 l2d11d10 l.d.s2.s1 l. d21 x ld.x l2l3.x L0.x ls4d.x l.nosuch 1.x i.x xyz.x "l.x l.y" L(1/2).x "" s12.s2.x d11.d10.x L.1.x ib2.x l.x#l.y {
    if "`s'" == "x" local varname , varname
    local r
    capture local r : tsnorm `s' `varname'
    display "`s' " _rc " `r'"
}
mata: st_local("cut", bsubstr("hello", 2, 3) + strofreal(bstrlen("né")))
display "`cut'"
capture display fmtwidth(3)
display _rc
foreach f in %9.0g %-12.3f %010.2f %8.0gc %s %12s %-5s %~20s %f %g %td %tc %tC %tm %tq %tw %th %ty %tg %tb %tdMonth_dd,_CCYY %tmMonth_CCYY %tcMonth_DD_hh:MM_AM %3000s abc {
    display "`f' " fmtwidth("`f'")
}
display fmtwidth("")
"#,
    );
}

/// Only an exactly empty `saving()` is ignored, and it counts when the option is given twice.
#[test]
fn empty_saving_option_of_graphs() {
    check(
        "empty_saving_option_of_graphs",
        r#"
quietly set obs 9
generate x = _n
generate y = _n^2
program show
    capture `0'
    local rc = _rc
    local files : dir . files "*.gph"
    display `"`0' -> `rc' `=subinstr(`"`files'"', char(34), "", .)'"'
    capture erase q.gph
end
local calls `""twoway scatter y x, saving()" "twoway scatter y x, sav()" "twoway scatter y x, saving" "twoway scatter y x, saving(q)" "twoway scatter y x, saving(q) saving()" "twoway scatter y x, saving() saving(q)" "twoway scatter y x, saving() saving()" "twoway scatter y x, saving() saving" "twoway (scatter y x) (line y x, saving())" "twoway (scatter y x, saving()) (line y x), saving()" "graph bar y, saving()" "histogram y, saving()""'
foreach call of local calls {
    show `call'
}
"#,
    );
}

/// Files and a program that prints what one `infix` command left.
const TEXT_FILES: &str = r#"
file open w1 using a.raw, write text
file write w1 "001 12.5abc  7" _n "002  3.0 de -8" _n "003  .a xyz" _n "" _n "005 1e2  q  9 extra" _n "006 xx.1hello1" _n
file open w2 using two.raw, write text
file write w2 "1 aa" _n "10 20" _n "2 bb" _n "30 40" _n "3 cc" _n
file open w3 using unended.raw, write text
file write w3 "001 abc 7" _n "002 de 81"
file open w4 using n.raw, write text
file write w4 "300 1 2 1d2 +3  .z  .A 1,5" _n `""12" "ab""' _n "1" _tab "2" _n
file close _all
program show
    capture `0'
    display `"`0' -> "' _rc " " _N " " c(k) " " c(changed)
    if _rc | c(k) == 0 exit
    foreach v of varlist _all {
        display "  `v' `: type `v'' `: format `v''" _continue
        forvalues i = 1/`=_N' {
            display "|" `v'[`i'] _continue
        }
        display
    }
    clear
end
"#;

#[test]
fn infix_specifications() {
    let script = r#"
foreach spec in "id 1-3 v 5-8 str s 9-11 n 12-14" "byte id v 1-8" "a1-a3 1-3" "a1-a3 1-4" {
    show infix `spec' using a.raw
}
foreach spec in "2 lines 1: id 1 str s 3-4 2: a 1-2 b 4-5" "id 1 str s 3-4 / a 1-2 b 4-5" "3 lines id 1" "id 1 /" "3: 1: id 1" "2 lines id 1 / /" "2 firstlineoffile 2 lines a 1-2 b 4-5" "2: b 4-5 1: id 1" {
    show infix `spec' using two.raw
}
foreach bad in "id" "1-3" "id 3-1" "id 0-2" "id 1-" "id -3" "2 fir id 1" "2 line id 1" "1 lines 2: id 1" "int 1" "id 1-3 -4" "id 1-3 4" "float" "str4 long 1" "x.y 1-3" "9z 1" "id 1.5-3" "(a b) 1-4" "id 1 id 2" "a1-a1 1-2" "a-a 1-2" {
    show infix `bad' using a.raw
}
local calls `""int id 1 - 3 double v 5-8 str2 s 9-11 using a" "byte a 1-3 int b 5-8 long c 5 double d 3 using a.raw in 1/3" "id 1-3 str s 9-11 using a.raw if id > 2" "id 1-3 using a.raw in 4/l" "byte a 1-3 b 5-7 c 9-11 d 13-14 e 17-18 f 21-22 g 24-26 using n.raw" "a 1-4 str b 6-9 str c 1-9 using n.raw" "str wide 1-300 strL s 1-3 using a.raw in 1/2" "str id 1-3 str s 5-12 using unended.raw" "n 9 s 8-9 end 8-12 using unended.raw" "id 1-3 using a.raw v 5-8" "id 1-3, using(a.raw)" "id 1-3 using nofile.raw" "id 1-3 using a.raw, foo" "id 1-3 using a.raw in -2/l""'
foreach call of local calls {
    show infix `call'
}
quietly set obs 2
generate q = 1
label define yes 1 "Yes"
capture infix id 1-3 using a.raw
display _rc " " c(k)
capture infix id 1-3 using nofile.raw, clear
display _rc " " c(k) " " c(changed) " `: label yes 1'"
set type double
quietly infix id 1-3 v 5-8 str s 9-11 using a.raw, clear
"#;
    check("infix_specifications", &format!("{TEXT_FILES}{script}"));
}

#[test]
fn infix_dictionaries() {
    let script = r#"
file open w5 using d.dct, write text
file write w5 "infix dictionary using a.raw {" _n "* a } comment" _n "  int id" _n "  1-3 float v 5-8" _n "  str3 s 9-11" _n "}" _n
file open w6 using own.dct, write text
file write w6 "infix dictionary {" _n "  2 firstlineoffile" _n "  id 1-2" _n "  str s 3-4" _n "}" _n "zz--" _n "11ab" _n "12cd" _n
file open w7 using lines.dct, write text
file write w7 "infix dictionary using two.raw {" _n "  2 lines * two" _n "  1: id 1 str s 3-4 * one }" _n "  2: a 1-2 b 4-5" _n "}" _n
file open w9 using other.dct, write text
file write w9 "dictionary using a.raw {" _n "  id 1-2" _n "}" _n
file close _all
foreach call in "d" "d.dct in 1/2" "d if id == 2" "own" "lines" "lines, using(a.raw)" "other" "nofile" "d x 1" {
    show infix using `call'
}
capture infix using lines, clear
"#;
    check("infix_dictionaries", &format!("{TEXT_FILES}{script}"));
}

#[test]
fn infix_dictionary_comments() {
    let script = r#"
program try
    args line
    quietly file open d using c.dct, write text replace
    file write d "infix dictionary using two.raw {" _n `"`line'"' _n "}" _n
    file close d
    show infix using c, clear
end
local lines `""2 lines * a" "2 lines 1: * a" "id 1 * a" "id 1 - 2 * a" "id 1-2 * a" "id 1 / * a" "2 firstlineoffile * a" "2 first * a" "lines * a" "id 1 /b * a" "id 1- * a" "id * a" "str * a" "2: * a" "* a" "id 1 2: * a""'
foreach line of local lines {
    try "`line'"
}
"#;
    check(
        "infix_dictionary_comments",
        &format!("{TEXT_FILES}{script}"),
    );
}

#[test]
fn infix_dictionary_comments_depend_on_earlier_lines() {
    let script = r#"
program try
    args first second
    quietly file open d using c.dct, write text replace
    file write d "infix dictionary using two.raw {" _n `"`first'"' _n `"`second'"' _n "3 x 3-4" _n "}" _n
    file close d
    show infix using c, clear
end
try "id 1-2 first * a"
try "id 1 lines * a" "3"
try "id 1-2 2 lines * a" "/"
try "2 lines 1 first * a" "/"
try "2" "lines * a"
try "id" "1 first * a"
try "id" "* a"
try "id 1" "* a"
try "id 1-2 x" "3-4 lines * a"
"#;
    check(
        "infix_dictionary_comments_depend_on_earlier_lines",
        &format!("{TEXT_FILES}{script}"),
    );
}

#[test]
fn marg_save_writes_the_last_margins() {
    check(
        "marg_save_writes_the_last_margins",
        r#"
set seed 5
quietly set obs 200
generate x = rnormal()
generate g = mod(_n, 3)
generate h = mod(_n, 2)
label define gl 0 "none" 1 "some" 2 "all"
label values g gl
label variable x "Income"
generate y = x + g * .3 + h * x * .2 + rnormal()
generate d = y > .5
quietly logit d i.g##c.x i.h
program saved
    quietly _marg_save, saving(file, replace) `0'
    display r(level) " " rowsof(r(table)) " " colsof(r(table)) " " c(k)
    preserve
    quietly use file, clear
    format _margin-_ci_ub %9.6f
    list _deriv-_atopt, noobs clean
    list _m* _se_margin _pvalue _ci_lb _ci_ub, noobs clean
    restore
end
foreach call in "g," "g, at(x = (-1 0 1))" "h, dydx(x)" ", dydx(*)" "r.g," "g, pwcompare" "g, over(h) level(90)" "g, predict(xb)" "g, pwcompare mcompare(bonferroni)" "r.g, mcompare(sidak)" {
    quietly margins `call'
    saved
}
generate o = 1 + (y > 0) + (y > 1)
quietly svyset g
foreach model in "ologit o i.g x" "mlogit o i.g x" "svy: regress y i.h x" "svy: ologit o i.h x" {
    quietly `model'
    quietly margins, dydx(x) at(x = (0 1))
    saved level(90)
}
quietly logit d i.g x
quietly margins g, post
_marg_save, saving(posted, double) level(80)
quietly regress y i.g x, vce(cluster h)
quietly margins g, pwcompare
_return hold first
forvalues i = 1/9 {
    quietly margins g, at(x = `i')
}
quietly regress y i.g x
quietly margins g, pwcompare
_return restore first
saved
quietly generate t = _n
quietly tsset t
quietly regress y L.x x i.g
quietly margins g, at(L.x = (0 1))
saved
quietly regress y i.g x
capture _marg_save, saving(none)
display "no results " _rc
quietly margins g
rename g renamed
capture _marg_save, saving(new)
display _rc
rename renamed g
foreach bad in ", saving(posted)" ", saving(posted, replace) level(5)" ", saving(new) foo" ", level(90)" ", saving(, replace)" "g, saving(new)" ", saving(new)" {
    capture _marg_save `bad'
    local kept : r(scalars)
    display "`bad' " _rc " `: word count `kept''"
}
quietly use posted, clear
"#,
    );
}

#[test]
fn mkvec_makes_starting_values() {
    check(
        "mkvec_makes_starting_values",
        r#"
matrix b0 = (1, 2, 3)
matrix colnames b0 = x z _cons
matrix eqs = (1, 2, 3, 4)
matrix colnames eqs = eq1:x eq1:z eq1:_cons lnsig:_cons
matrix odd = (5, 6)
matrix colnames odd = z q
matrix two = (1, 2 \ 3, 4)
matrix __mkvec = b0
program show, sclass
    args old
    macro shift
    capture matrix drop V
    if "`old'" == "old" {
        matrix V = (9, 8, 7)
        matrix colnames V = x z _cons
    }
    sreturn clear
    capture _mkvec V, `*'
    display `"`*' -> "' _rc " k=`s(k)' fill=`s(k_fill)' copy=`s(copy)' skip=`s(skip)'"
    capture confirm matrix V
    if _rc exit
    display "  `: rowfullnames V' `: colfullnames V'" _continue
    forvalues j = 1/`=colsof(V)' {
        display " " V[1, `j'] _continue
    }
    display
end
local three colnames(x z _cons)
local four colnames(eq1:x eq1:z eq1:_cons lnsig:_cons)
local calls `""new from(b0)" "new from(1 2 3, copy)" "new from(x=1 z=2)" "new from(b0) `three'" "new from(odd) `three'" "new from(odd, skip) `three'" "new from(1 2 3, copy) `three'" "new from(1 2, copy) `three'" "new from(x=1) `three'" "new from(eqs) `four'" "new from(z=7 /lnsig=3) `four'" "new from(o.x=1 x=2 o.x=3) colnames(eq1:x eq2:o.x)" "new from(x=1, skip) colnames(eq1:xlong eq2:z)" "new from(x=1) colnames(eq1:xa eq2:xb)" "new from(e:1b.g=4 _:x=5) colnames(eq1:0b.g eq1:1.g eq2:x)" "new from(x=1, copy) colnames(x)" "new from(b0) `four'" "new from(b0 x=7) `three'" "new from(lnsig:_cons=4) `four'" "new from(nomat)" "new from(two)" "new from(x=a)" "new from(1 2 3)" "new from(, skip)" "new `three'" "new from(b0) foo" "old update from(odd)" "old update from(odd, skip)" "old update from(z=5)" "old update from(5 6 7, copy)" "old update from(b0) `three'""'
foreach call of local calls {
    show `call'
}
capture _mkvec two, update from(1 2 3 4, copy)
display _rc " " two[1, 1] " " colsof(__mkvec)
"#,
    );
}

#[test]
fn mkvec_reads_marks_and_short_names() {
    check(
        "mkvec_reads_marks_and_short_names",
        r#"
program show
    args from columns
    capture matrix drop V
    capture _mkvec V, from(`from') colnames(`columns')
    display "`from' in `columns' -> " _rc _continue
    capture confirm matrix V
    if !_rc {
        forvalues j = 1/`=colsof(V)' {
            display " " V[1, `j'] _continue
        }
    }
    display
end
local names `""L.o.x=5" "O.x=5" "OL.x=5" "1b.g=5" "1o.g=5" "1.g=5" "0B.g#CO.x=5" "0b.g#c.x=5" "0.g#co.x=5" "0.g#c.x=5" "1b.g#1b.h=5" "1.g#1b.h=5" "0b.g=1 0.g=2" "1b.g=1 2b.g=3" "L.x=2 L.o.x=1" "x=5""'
local lists `""a:L.x b:oL.x" "a:x b:o.x" "a:1.g b:1b.gg" "a:1.gg b:1b.g" "a:1.g b:1b.g" "a:0.g a:0.g#c.x b:0b.g#co.x" "a:0b.gg a:0.gg#c.x" "a:1.gg#1.hh b:1b.gg#1b.hh" "a:1b.gg#1b.hh" "a:0.g" "a:xlong a:z" "a:xa b:xb""'
foreach list of local lists {
    foreach name of local names {
        show "`name'" "`list'"
    }
}
foreach name in "e:=5" ":x=5" "/=5" "e:x:=5" "1.=5" ".=5" "x#=5" "1.g#c.=5" {
    show "`name'" "e:x e:z"
}
foreach version in 15 16 {
    version `version': show "x=5" "a:xlong a:z"
}
set varabbrev off
show "x=5" "a:xlong a:z"
set varabbrev on
"#,
    );
}

/// A comment ends the specification before it.
#[test]
fn infix_dictionary_comments_end_specifications() {
    let script = r#"
program try
    quietly file open d using c.dct, write text replace
    file write d "infix dictionary using two.raw {" _n
    while `"`1'"' != "" {
        file write d `"`1'"' _n
        macro shift
    }
    file write d "}" _n
    file close d
    show infix using c, clear
end
try "2 * a" "lines" "id 1-2"
try "id 1 * a" "-2"
try "id 1" "-2"
try "id 1 * a - b" "x 3"
try "id 1 * a" "* b" "-2"
try "1 * a" ": id 1"
try "3 * a" "firstlineoffile" "id 1"
try "/ * a" "id 1"
try "1: * a" "id 1"
"#;
    check(
        "infix_dictionary_comments_end_specifications",
        &format!("{TEXT_FILES}{script}"),
    );
}

#[test]
fn mkvec_checks_names() {
    check(
        "mkvec_checks_names",
        r###"
foreach name in "c.x#=5" "#c.x=5" "1.g##2.h=5" "1.g#.h=5" "x##c.x=5" "i.g=5" "i.g#c.x=5" "##=5" "x#=5" "a.=5" ".a=5" "1.=5" "/a:=5" "e:=5" "e:x::=5" "e:x:y=5" "e:c.x#=5" {
    foreach columns in "" "colnames(e:x e:1.g#2.h a:_cons)" {
        capture matrix drop V
        capture _mkvec V, from(`name') `columns'
        local rc = _rc
        capture confirm matrix V
        if _rc {
            display "`name' `columns' -> `rc'"
        }
        else {
            display "`name' `columns' -> `rc' `: colfullnames V' " V[1, 1]
        }
    }
}
"###,
    );
}

#[test]
fn vce_parse_options_have_long_names() {
    check(
        "vce_parse_options_have_long_names",
        r#"
program try
    capture _vce_parse, `0'
    display "`0' -> " _rc " `r(vceopt)' `r(cluster)'"
end
quietly set obs 10
generate id = mod(_n, 3)
generate x = 1
foreach option in op opt optl optlist optlists {
    try `option'(Robust OIM) : , vce(robust)
}
foreach option in argop argopt argoptl argoptlist argoptlists {
    try `option'(CLuster) : , vce(cluster id)
}
try optlist(Robust OIM) argoptlist(CLuster) pwallowed(oim) old : [pw=id], cluster(id)
try optlist(OIM) opt(Robust) : , vce(oim)
foreach typed in "cluster()" "robust cluster()" "vce(cluster id) cluster()" "vce(oim) cluster()" "cluster() cluster(id)" "cluster(id x)" "vce( )" {
    try opt(Robust OIM) argopt(CLuster) old : , `typed'
    try opt(Robust OIM) argopt(CLuster) old : [pw=x], `typed'
}
"#,
    );
}

#[test]
fn temporary_names_may_start_with_a_digit() {
    check(
        "temporary_names_may_start_with_a_digit",
        r#"
program try
    capture `0'
    local rc = _rc
    display "`0' -> `rc' " (`"`1'"' != "") (`"`2'"' != "") (`"`01'"' != "") (`"`1a'"' != "")
end
foreach command in tempvar tempname tempfile {
    foreach names in "1" "2 1" "x 01" "1a" "x-1" "1.5" "1é" "1234567890123456789012345678901" "12345678901234567890123456789012" {
        try `command' `names'
    }
}
program steps
    args
    tempvar 1 2
    generate `1' = 5
    generate `2' = `1' + 1
    summarize `2'
end
quietly set obs 3
steps
"#,
    );
}

/// Operators in the list of a loop, and numbers in the form of `%21x`.
#[test]
fn loops_take_time_series_operators() {
    check(
        "loops_take_time_series_operators",
        r#"
program loop
    global seen
    foreach v of varlist `0' {
        global seen $seen <`v'>
    }
end
program number
    syntax [, small(real 1.0x-1a) count(integer 3)]
    global seen `small' `count'
end
quietly set obs 12
generate id = ceil(_n / 4)
generate time = mod(_n - 1, 4) + 1
generate y = _n
generate x = _n
generate x2 = _n
generate long1 = _n
generate str1 s = "a"
capture loop L.y
display _rc
quietly xtset id time
program lists
    foreach list in "L.y x" "L.y L.y x x" "L(1/2).(y x) x" "l1.y l(1 2).x (F.y)" "L.long D.lo~1" "y-x L.x2" "DL.y L.D.(x y) S2.y" "_all L.y" "L.nosuch" "L.x*" "L.y-x2" "L.y - x2" "L.y if x" "L.y, x" "L.y i.id" "L.y#x" "Ly.x" "L.s" "L.y byte" "L._all" "d(x) L(y x2)" "dd(L.y)" "d(x)L.y" "L.y(x)" "F1(y)" "L.D(1/2).y" "D.L(1/2).(y x)" "L(1/2)D.y" "L(1/2)D(1/2).y" "L(1/2).D(1/2).y" "L(1/2)" "L(-1/2).y" "L(-1).y" "F(-1/1).y" "L(-2/-1).(x y)" "L( 1/2).y" "D( 1/2)L.y" "L.(D._all)" "d(L._all)" "D(x y._all)" {
        capture loop `list'
        display "`list' -> $seen " _rc
    }
end
lists
foreach options in "" "small(1.8X+3)" "small(-1.0x-01a) count(1.0x+1)" "small(1.gx+1)" "small(1.0x)" "count(1.8x+0)" {
    capture number, `options'
    display "`options' -> $seen " _rc
}
clear
"#,
    );
}

/// Parentheses, lists of steps, `_all` and tabs in the list of a loop and of `tsunab`.
#[test]
fn lists_check_parentheses_and_blanks() {
    check(
        "lists_check_parentheses_and_blanks",
        r#"
program loop
    global seen
    foreach v of varlist `0' {
        global seen $seen <`v'>
    }
end
program try
    args list
    capture loop `list'
    local rc = _rc
    local out
    capture tsunab out : `list'
    display `"`list' -> `rc' $seen | "' _rc " `out'"
end
quietly set obs 8
generate id = ceil(_n / 4)
generate time = mod(_n - 1, 4) + 1
generate x = _n
generate y = _n
generate z = _n
quietly xtset id time
program lists
    foreach list in "x(y)" "x(L.y)" "x (y)" "(x)y" "(x)(y)" "x(y) z" "(x)L.y" "L.x(y)" "L.x (y)" "L.(x)(y)" "L.(x)y" "(L.x)y" "(x(y))" "((x) (y))" "((x)y)" "() x" "x*(y)" "(x*)(y)" "_all(x)" "(x-y)" "L(1 2)(x y)" "L(1/2)(x)" "L(1(1)3).y" "L(-2(1)2).y" "L(1(1)3).(x y)" "L(1(1)3)(x y)" "L(0(2)4).y z" "L(1(1)2 4).y" "L(1(1)2).D.y" "D.L(1(1)2).y" "L(1(1)2)D.y" "L(3(-1)1).y" "L(-1/2)(x y)" "L((1)).y" {
        try "`list'"
    }
    foreach code in 9 10 13 {
        local blank = char(`code')
        foreach list in "L(@1/2).y" "L(1/2@).y" "L(1/2).(x@y)" "x@y" "L(@-1/2).y" {
            capture loop `=subinstr("`list'", "@", "`blank'", 1)'
            local rc = _rc
            capture tsunab out : `=subinstr("`list'", "@", "`blank'", 1)'
            display "`code' `list' `rc' " _rc
        }
    }
    foreach pass in 1 2 3 {
        foreach list in "_all" "L._all" "(L._all)" "(L.(D._all))" "L.(_all.y)" "L.(D._all)" "L.(x _all)" "(_all L.x)" "L(1/2)._all" "(x L._all)" "((L._all))" {
            try "`list'"
        }
        if `pass' < 3 generate _all`pass' = _n
    }
    foreach list in "x - y(z)" "x- y(z)" "x -y(z)" "id x - y(z)" "x y(z)" {
        capture loop `list'
        display "`list' " _rc " $seen"
    }
end
lists
clear
"#,
    );
}

#[test]
fn time_settings_in_words() {
    check(
        "time_settings_in_words",
        r#"
program show
    args what rc
    display `"`what' `rc' "' _continue
    if `rc' display
    else display (r(tdelta)) " <`r(tdeltas)'> <`r(tmins)'> <`r(tmaxs)'> <`r(tsfmt)'> <`r(unit)'> <`r(unit1)'> <`r(timevar)'> <`r(panelvar)'> " (r(tmin)) " " (r(gaps))
end
quietly set obs 4
generate byte id = 1
generate int t = _n * 2
generate double c = 1e12 + 604800000 * _n
format c %tc
program units
    foreach unit in "1 hour" "2 hours" "1 min" "30 minutes" "10 secs" "1 week" "0.5 hours" "(1/3) mins" "1 hour 30 minutes" "30 secs 1 min" "1 hour 30" "1 hour(2) mins" "(1)hour" "1e3" "61000" "1" "" "1 ms" "1 hr" "1hour" "30 1 hour" "1 month" "1.5" "0 hours" "-1 hour" "0.0005 secs" "4.35 mins" "hour" "1 hours hours" "(.) hours" "2 weeks" {
        capture tsset c, delta(`unit')
        show "c `unit'" `=_rc'
    }
    foreach format in %td %tw %tm %tq %th %ty %tg %9.0g %8.2f %tC %-9.0f %d {
        format t `format'
        foreach unit in "2 days" "1 week" "2 months" "2 quarter" "2 halfyears" "2 years" "2 units" "2" "4" "2 hours" "1 secs" {
            capture tsset t, delta(`unit')
            show "`format' `unit'" `=_rc'
        }
        capture tsset t, generic
        show "`format' generic" `=_rc'
        display "`: format t'"
    }
end
units
program again
    foreach panel in "" id {
        foreach option in daily "format(%ty)" "delta(1)" noquery "delta()" "delta(2) weekly" "delta(3)" "clocktime delta(.002 secs)" {
            format t %9.0g
            quietly tsset `panel' t, delta(2)
            capture tsset, `option'
            show "`option'" `=_rc'
            capture tsset
            show "then" `=_rc'
        }
    }
    quietly xtset id t
    foreach option in daily "delta(2)" noquery "format(%td)" {
        capture xtset, `option'
        show "xtset, `option'" `=_rc'
        capture xtset id, `option'
        show "xtset id, `option'" `=_rc'
    }
    capture tsset t, clear
    show "clear" `=_rc'
    capture tsset t, delta(1) delta(2)
    show "twice" `=_rc'
    foreach command in "tsset t, delta" "tsset, delta" "xtset id t, del" "xtset none" "xtset id none" "xtset, daily" "xtset id, daily" "xtset id t, other" "xtset id id" "tsset none" {
        quietly count
        capture `command'
        display "`command' " _rc " " r(N)
    }
    quietly format t %tbnone
    foreach unit in "2 days" "1 day" 2 {
        capture tsset t, delta(`unit')
        display "business `unit' " _rc " " r(tdelta)
    }
end
again
format t %td
tsset id t, delta(2)
xtset id
quietly replace id = 2 in 4
xtset id t, delta(2)
xtset id c, delta(1 week)
format t %9.0g
quietly replace t = . in 1/4
capture tsset t
show "missing" `=_rc'
display r(tmax)
clear
"#,
    );
}

#[test]
fn transposed_numbers_stay_numbers() {
    check(
        "transposed_numbers_stay_numbers",
        r#"
scalar S = 3
matrix A = (1, 2 \ 3, 4)
matrix b = (1, 2)
program try
    foreach place in "" "[1,2]" {
        matrix B = J(2, 2, 0)
        capture matrix B`place' = $E
        display "$E `place' " _rc
        if !_rc display rowsof(B) "x" colsof(B) " " B[1, 1] " " B[1, colsof(B)] " " B[rowsof(B), 1]
    }
end
foreach e in ".3/.4'" "3'/4'" "S/S'" "S'/S'" "3'^2" "3^2'" "A/3'" "A[1,2]'/A[2,2]'" "(.3/.4', 1)" "b'/2'" "1/(2)'" "1/(1+1)'" "1/b[1,2]''" "sqrt(4')" "J(1, 2', 1)" "!3'" "2>1'" ".'/2" "1/b'" "1/A[1,1..2]'" "b'^2" "1/(b*b')'" {
    global E "`e'"
    try
}
clear
"#,
    );
}
