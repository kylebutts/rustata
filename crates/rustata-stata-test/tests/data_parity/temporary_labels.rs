//! Value labels under temporary names, which go when the program ends that made the names.

use crate::helper_commands::check;

const LABELS: &str = r#"
program labels
    args what
    quietly label dir
    local found
    foreach label in `r(names)' {
        local found `found' `=cond(substr("`label'", 1, 2) == "__", "temporary" + substr("`label'", 9, .), "`label'")'
    }
    local found : list sort found
    display `"`what' | `found' | "' c(changed) " " c(k) " `c(frame)' `: value label x'"
end
program start
    capture frame change default
    capture frame drop other
    clear
    label drop _all
    quietly set obs 2
    generate x = _n
    label define user 1 "u"
    quietly save data, replace
end
"#;

#[test]
fn labels_under_temporary_names_go_with_the_program() {
    let script = r#"
program by_name
    tempname v
    label define `v' 1 "x"
end
program by_variable
    tempvar v
    generate `v' = 1
    label define `v' 1 "x"
    label values `v' `v'
end
program longer
    tempname v
    label define `v'a 1 "x"
    label define `v'b 1 "x"
end
program inner
    tempname v
    label define `v' 1 "x"
    labels inner
end
program outer
    tempname v
    label define `v' 1 "x"
    inner
    labels outer
end
program fails
    tempname v
    label define `v' 1 "x"
    error 9
end
program preserves
    tempname v
    label define `v' 1 "x"
    preserve
    drop _all
end
program in_frame
    tempname v
    frame create other
    frame other: label define `v' 1 "x"
    frame other: label define stay 1 "x"
end
program leaves_frame
    tempname v
    label define `v' 1 "x"
    frame create other
    frame change other
    generate x = 1
end
program own_frame
    tempname v f
    label define `v' 1 "x"
    frame create `f'
    frame change `f'
end
program encodes
    tempvar v
    generate str1 s = "a"
    encode s, generate(`v')
    drop s
end
program rows, byable(recall)
    tempname v
    label define `v' 1 "x"
end
program by_group
    by x, sort: rows
end
foreach p in by_name by_variable longer outer fails preserves in_frame own_frame encodes by_group {
    start
    forvalues i = 1/2 {
        capture `p'
        labels "`p' `i' `=_rc'"
        if "`c(frame)'" == "other" frame change default
        capture frame drop other
    }
}
start
leaves_frame
labels leaves_frame
program keeps
    tempname v
    label define `v' 1 "old"
    label define keep 1 "k"
    quietly save old, replace
end
program nothing
    tempname v
end
program loads
    tempvar v
    quietly use old, clear
end
start
keeps
foreach p in nothing loads {
    quietly use old, clear
    labels file
    `p'
    labels `p'
}
label define __0000 1 "a"
label define __A00000 1 "b"
nothing
labels short
"#;
    check(
        "labels_under_temporary_names_go_with_the_program",
        &format!("{LABELS}{script}"),
    );
}
