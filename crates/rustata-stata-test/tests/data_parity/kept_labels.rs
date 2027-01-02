//! Labels, characteristics and notes that `reshape`, `joinby`, `cross` and `notes drop` keep, add
//! or drop.

use crate::helper_commands::check;

/// `show` runs a command and shows its return code, the characteristics of the data and the names
/// of the value labels. `make` makes data with labels.
const PROGRAMS: &str = r#"
program chars
    args target
    local names : char `target'[]
    local names : list sort names
    foreach name of local names {
        if !strpos("`name'", "ReS_") {
            display `"  `target'[`name'] = `: char `target'[`name']'"'
        }
    }
end
program show
    display strtrim(`"`0'"')
    capture `0'
    local rc = _rc
    quietly label dir
    local names `r(names)'
    display "  rc `rc', labels: `: list sort names'"
    chars _dta
end
program variables
    foreach v of varlist _all {
        display `"  `v' `: format `v'' [`: value label `v''] `: variable label `v''"'
    }
end
program make
    clear
    quietly set obs 6
    generate id = ceil(_n / 2)
    generate t = 1 + mod(_n, 2)
    generate y = _n
    generate abcdefghijklmnopqrstu = _n
    generate abcdefghijklmnopqrstuvwxyz1 = 1
    generate abcdefghijklmnopqrstuvwxyz2 = 2
    label variable t "Label of t"
    label variable y "Label of y"
    label variable abcdefghijklmnopqrstu "Label of u"
    label variable abcdefghijklmnopqrstuvwxyz1 "Label of z1"
    label define T 1 "one" 2 `"a "quoted" text"' -3 "negative" .a "missing"
    label define unused 1 "unused"
    label values t T
end
"#;

#[test]
fn reshape_keeps_labels_of_long_names_and_of_j() {
    let script = r#"
local z abcdefghijklmnopqrstuvwxyz
foreach favor in memory speed {
    make
    reshape favor `favor'
    show reshape wide y `z'1 `z'2 abcdefghijklmnopqrstu, i(id) j(t)
    label define later 1 "defined later"
    label define T 2 "changed"
    show reshape long
    variables
    label list T
    label variable `z'2 "New label"
    label variable abcdefghijklmnopqrstu
    show reshape wide
    drop y* `z'1*
    show reshape long `z'2 abcdefghijklmnopqrstu, i(id) j(when)
    show reshape wide
    show reshape long `z'2 abcdefghijklmnopqrstu, i(id) j(text) string
    variables
}
make
quietly replace t = 1
show reshape wide y `z'1 `z'2 abcdefghijklmnopqrstu, i(id) j(t)
make
show reshape wide y `z'1 `z'2, i(id) j(t)
make
quietly replace t = . in 1
show reshape wide y `z'1 `z'2 abcdefghijklmnopqrstu, i(id) j(t)
make
label drop T
show reshape wide y `z'1 `z'2 abcdefghijklmnopqrstu, i(id) j(t)
show reshape long
variables
"#;
    check(
        "reshape_keeps_labels_of_long_names_and_of_j",
        &format!("{PROGRAMS}{script}"),
    );
}

#[test]
fn reshape_keeps_formats_and_forgets_undefined_labels() {
    let script = r#"
foreach favor in memory speed {
    foreach change in "" "label drop T" "label define T 1 a_longer_text_than_any_before, modify" {
        make
        generate narrow = 1
        generate wide = 1
        generate none = 1
        label values narrow T, nofix
        label values wide T
        label values none nosuch
        format narrow %4.0g
        reshape favor `favor'
        show reshape wide y abcdefghijklmnopqrstuvwxyz1 abcdefghijklmnopqrstuvwxyz2 abcdefghijklmnopqrstu, i(id) j(t)
        `change'
        show reshape long
        variables
    }
    foreach name in é234567890123456789 é2345678901234567890 漢漢漢漢漢漢ab 漢漢漢漢漢漢abc {
        make
        rename y `name'
        keep id t `name'
        reshape favor `favor'
        show reshape wide `name', i(id) j(t)
        show reshape long
        display "  `: variable label `name''"
    }
}
"#;
    check(
        "reshape_keeps_formats_and_forgets_undefined_labels",
        &format!("{PROGRAMS}{script}"),
    );
}

#[test]
fn joined_data_get_characteristics_and_notes() {
    let script = r#"
program both
    show `0'
    chars id
    chars y
    chars x
end
quietly set obs 4
generate id = ceil(_n / 2)
generate y = -_n
generate x = _n
char _dta[both] of the using data
char _dta[using] of the using data
char id[both] of the using data
char id[using] of the using data
char y[using] of the using data
char x[using] of the using data
note: in both
note: of the using data
note id: about id
note y: about y in the using data
note x: about x
quietly save using
foreach command in "joinby id" "joinby id, unmatched(both)" "cross" "merge 1:m id" "append" {
    drop _all
    label drop _all
    quietly set obs 2
    generate id = _n
    generate y = _n
    char _dta[both] of the master
    char id[both] of the master
    note: of the master
    note: in both
    note y: about y
    gettoken first options : command, parse(",")
    both `first' using using`options'
}
"#;
    check(
        "joined_data_get_characteristics_and_notes",
        &format!("{PROGRAMS}{script}"),
    );
}

#[test]
fn notes_drop_counts_what_is_left() {
    let script = r#"
foreach list in "_all" "_dta" "x" "_dta x" "x _all" "_all in 1" "_all in 2/3" "x-y" "" "in 1" "nosuch" {
    drop _all
    quietly set obs 2
    generate x = 1
    generate y = 2
    foreach note in "first" "second" "third" {
        note: `note'
        note x: `note'
    }
    note y: only
    show notes drop `list'
    chars x
    chars y
    note: next
    display "  `: char _dta[note0]'"
}
"#;
    check(
        "notes_drop_counts_what_is_left",
        &format!("{PROGRAMS}{script}"),
    );
}

/// Without arguments, `reshape long` checks data that are long already.
#[test]
fn reshape_long_checks_long_data() {
    let script = r#"
foreach change in "drop if id" "drop id" "rename id ID" "tostring t, replace" "char _dta[ReS_str] 1" "replace t = . in 1" {
    make
    quietly reshape wide y abcdefghijklmnopqrstu abcdefghijklmnopqrstuvwxyz1 abcdefghijklmnopqrstuvwxyz2, i(id) j(t)
    quietly reshape long
    quietly `change'
    capture reshape long
    display `"`change': "' _rc
}
clear
"#;
    check(
        "reshape_long_checks_long_data",
        &format!("{PROGRAMS}{script}"),
    );
}

/// The labels are noted before `reshape wide` looks for most errors, and data that have `j` count as
/// long.
#[test]
fn reshape_that_stops_keeps_labels() {
    let script = r#"
foreach favor in memory speed {
    foreach change in "generate y1 = 5" "replace t = 1.5 in 1" "drop if id" "replace x = _n" "replace t = . in 1" "drop y" "drop abcdefghijklmnopqrstu" {
        make
        generate x = 1
        reshape favor `favor'
        `change'
        display "`favor': `change'"
        show reshape wide y abcdefghijklmnopqrstu abcdefghijklmnopqrstuvwxyz1 abcdefghijklmnopqrstuvwxyz2, i(id) j(t)
        show reshape long
    }
}
clear
"#;
    check(
        "reshape_that_stops_keeps_labels",
        &format!("{PROGRAMS}{script}"),
    );
}

#[test]
fn reshape_keeps_the_label_of_an_earlier_j() {
    let script = r#"
local z abcdefghijklmnopqrstuvwxyz
foreach favor in memory speed {
    make
    generate w = id
    label variable w "Label of w"
    reshape favor `favor'
    show reshape wide y `z'1 `z'2 abcdefghijklmnopqrstu, i(id) j(t)
    drop y* a*
    expand 2
    bysort id: generate n = _n
    show reshape wide w, i(id) j(n)
    show reshape long
    variables
    make
    generate kept = 1
    generate left = 1
    label values kept unused
    label define left 1 "of a variable that goes"
    label values left left
    reshape favor `favor'
    show reshape wide y `z'1 `z'2 abcdefghijklmnopqrstu, i(id) j(t)
    reshape i id
    reshape j t 1 2
    reshape xij y
    reshape xi kept
    show reshape long
    variables
}
clear
"#;
    check(
        "reshape_keeps_the_label_of_an_earlier_j",
        &format!("{PROGRAMS}{script}"),
    );
}

#[test]
fn joinby_needs_observations_in_the_using_data() {
    let script = r#"
quietly set obs 0
generate id = .
generate z = .
quietly save empty
foreach n in 0 3 {
    foreach call in "joinby id using empty" "joinby using empty" "joinby id using empty, unmatched(both)" "joinby id using empty, unmatched(master) _merge(m)" {
        clear
        quietly set obs `n'
        generate id = _n
        show `call'
        variables
    }
}
"#;
    check(
        "joinby_needs_observations_in_the_using_data",
        &format!("{PROGRAMS}{script}"),
    );
}

#[test]
fn notes_take_ranges_and_one_name() {
    let script = r#"
program try_notes
    drop _all
    quietly set obs 2
    generate x = 1
    generate y = 2
    foreach note in "first" "second" "third" "fourth" {
        note: `note'
        note x: `note'
    }
    quietly notes drop x in 1
    display "notes `0'"
    capture notes `0'
    display "  rc " _rc
    chars _dta
    chars x
end
program try_all
    foreach call in "drop _dta in 2/1" "drop _dta in 0" "drop _dta in 0/2" "drop _dta in l" "drop _dta in 2/l" "drop _dta in f/2" "drop _dta in 1/" "drop _dta in 9" "list x in 3/1" "x in 2/1" "renumber" "renumber _all" "renumber x y" "renumber x in 1" "renumber x" "renumber nosuch" "replace x in 2: new" "replace x in l: new" "replace x in 01: new" "replace x in 0: new" "drop x in F" "drop x in L" "replace x in 9: new" "replace x in 1/2: new" "replace x: new" "replace in 2: new" "replace x in 2:" {
        try_notes `call'
    }
end
try_all
"#;
    check(
        "notes_take_ranges_and_one_name",
        &format!("{PROGRAMS}{script}"),
    );
}

/// The option `favor()` of `reshape`, and what the commands without arguments check.
#[test]
fn reshape_takes_favor_and_checks_notes() {
    let script = r#"
program after
    local rc = _rc
    quietly ds
    display `"`0': `rc' "' _N " `r(varlist)' [`: char _dta[ReS_favor]'] [`: char _dta[ReS_ver]']"
end
program small
    args string
    clear
    quietly set obs 6
    generate id = ceil(_n / 2)
    generate t = mod(_n - 1, 2) + 1
    generate y = _n
    if "`string'" != "" quietly tostring t, replace
end
foreach option in "favor(memory)" "favor(speed)" "favor()" "favor( memory )" `"favor("speed")"' "favor(mem)" "favor(speed memory)" "fav(speed)" "favor" "favor(speed) favor(memory)" {
    foreach before in "" memory speed {
        foreach values in "" "2 7" "7 2" "7" "7 8" {
            small
            if "`before'" != "" reshape favor `before'
            capture reshape wide y, i(id) j(t `values') `option'
            after `"`before' j(t `values') `option'"'
        }
        capture reshape long
        after "  long"
    }
    small
    quietly reshape wide y, i(id) j(t)
    capture reshape long y, i(id) j(t) `option'
    after `"long `option'"'
}
foreach string in "" string {
    foreach values in "7" "7 8" "1" "1 7" {
        small `string'
        quietly reshape wide y, i(id) j(t) `string'
        quietly reshape long
        char _dta[ReS_jv] "`values'"
        capture reshape wide
        after "`string' values `values'"
    }
    foreach note in "" " " "0" "1" "x" {
        small `string'
        quietly reshape wide y, i(id) j(t) `string'
        quietly reshape long
        char _dta[ReS_str] "`note'"
        capture reshape long
        after "`string' note <`note'> long"
        capture reshape wide
        after "`string' note <`note'> wide"
    }
}
foreach value in " " " 1" "1 " "1 2" "" {
    small string
    quietly reshape wide y, i(id) j(t) string
    quietly reshape long
    quietly replace t = "`value'" in 2
    capture reshape long
    after "value <`value'>"
}
foreach option in "" "favor(memory)" "favor(speed)" {
    foreach call in "wide y, i(id) j(t)" "wide y, i(none) j(t)" "wide y, i(id) j(t) string" "wide none, i(id) j(t)" "wide y, i(id) j(t 7)" "long y, i(id) j(t)" "long y, i(none) j(u)" {
        small
        quietly replace t = 1 in 2
        reshape favor memory
        quietly save clean, replace
        quietly use clean, clear
        capture reshape `call' `option'
        after "`call' `option' `=c(changed)'"
    }
}
foreach command in "clear" "favor speed" "i id" "j t" "xij y" "query" {
    quietly use clean, clear
    quietly reshape `command'
    display "`command' " c(changed)
}
clear
"#;
    check("reshape_takes_favor_and_checks_notes", script);
}
