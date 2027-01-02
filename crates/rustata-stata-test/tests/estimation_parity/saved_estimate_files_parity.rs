//! How a file of `estimates save` starts, and what saving over other files does, against
//! StataNow/SE 19.5.

use rustata_stata_test::{DiffCase, GoldenStore, run_case_from_env};

/// Made-up data, and the program `seefile`, which posts whether the file starts as the files of the
/// program that runs: `*! Stata(` in Stata, `{"format"` in Rustata. Rustata tells Stata's files,
/// which it must not replace, by this start, so the golden must say 1 for each of them.
const START: &str = r#"
clear all
tempfile results
tempname all
postfile `all' str40 what double(rc starts) using "`results'"
global all `all'
mata:
real scalar starts(string scalar name)
{
    real scalar h
    string scalar start
    h = fopen(name, "r")
    start = fread(h, 9)
    fclose(h)
    return(start == "*! Stata(" | start == "{" + char(34) + "format" + char(34))
}
end
program define seefile
    args what file rc
    local starts .
    mata: st_local("starts", fileexists(st_local("file")) ? strofreal(starts(st_local("file"))) : ".")
    post $all ("`what'") (`rc') (`starts')
end
program define made_up
    drop _all
    quietly set obs 240
    generate id = ceil(_n / 6)
    generate t = mod(_n - 1, 6) + 1
    generate double x = mod(_n * 7, 11) + 0.25
    generate double z = mod(_n * 5, 13)
    generate double w = 0.5 * x + mod(_n * 17, 19) / 4
    generate byte g = mod(_n, 4)
    generate byte many = mod(_n, 60)
    generate double y = 1 + 2 * x - z + mod(_n * 3, 7)
    generate double y2 = 3 - x + mod(_n * 19, 23) / 3
    generate byte d = x - z / 2 + mod(_n * 13, 17) / 2 > 4
    generate count = mod(_n * 11, 7)
    quietly xtset id t
    quietly svyset id [pw=t]
end
program define posted, eclass
    tempname b V
    matrix `b' = (1, 2)
    matrix `V' = (1, 0 \ 0, 1)
    matrix colnames `b' = first second
    matrix colnames `V' = first second
    matrix rownames `V' = first second
    ereturn post `b' `V', obs(10)
    ereturn local cmd "posted"
end
made_up
"#;

const END: &str = r#"
postclose $all
use "`results'", clear
"#;

fn check(name: &'static str, steps: &str) {
    let script = format!("{START}{steps}{END}\n* @OBSERVE\n");
    let case = DiffCase::new(name, script).compare_dataset(true);
    run_case_from_env(&case, &GoldenStore::workspace_default())
        .unwrap_or_else(|err| panic!("{name}: {err}"));
}

#[test]
fn start_of_saved_estimates() {
    check(
        "start_of_saved_estimates",
        r#"
local k 0
foreach fit in "regress y" "regress y i.many##c.x" "areg y x, absorb(id)" "logit d x z" "poisson count x" "mlogit g x" "xtreg y x, fe" "xtreg y x, re" "mixed y x || id:" "ivregress 2sls y (x = w) z" "svy: mean y" "svy: regress y x" "sureg (y x) (y2 x z)" "bootstrap, reps(5) seed(1): regress y x" "qreg y x" "posted" {
    local ++k
    quietly `fit'
    capture estimates save "saved_`k'", replace
    seefile "`fit'" "saved_`k'.ster" `=_rc'
}

* Several results in a file, a title and notes (which Rustata doesn't have yet)
quietly regress y x
capture estimates title: {"format":"rustata-ster"}
capture estimates notes: a note
estimates save "saved_more", replace
seefile "title and note" "saved_more.ster" 0
quietly logit d x
estimates save "saved_more", append
seefile "append" "saved_more.ster" 0
estimates save "saved_new", append
seefile "append, new file" "saved_new.ster" 0
estimates save "saved_more", replace
seefile "replace" "saved_more.ster" 0
estimates use "saved_more"
estimates save "saved_again", replace
seefile "loaded" "saved_again.ster" 0

* Older versions
foreach number in 9 10 11 12 13 14.2 15.1 16 17 18 {
    local ++k
    version `number': quietly regress y x
    version `number': estimates save "saved_`k'", replace
    seefile "version `number'" "saved_`k'.ster" 0
}
"#,
    );
}

/// Over a file that neither program saved: `replace` works, `append` doesn't. Afterwards Stata has
/// erased the file that it couldn't append to. Rustata keeps it, so the case only looks at the
/// return code there.
#[test]
fn save_over_other_files() {
    check(
        "save_over_other_files",
        r#"
local k 0
foreach text in "made up" "*! Stat" "{" {
    local ++k
    foreach how in "" ", append" ", replace" {
        tempname h
        file open `h' using "other.ster", write replace text
        file write `h' "`text'" _n
        file close `h'
        quietly regress y x
        capture estimates save "other"`how'
        local rc = _rc
        local file = cond("`how'" == ", append", "", "other.ster")
        seefile "text `k'`how'" "`file'" `rc'
        post $all ("results") (_b[x]) (e(N))
    }
}
"#,
    );
}
