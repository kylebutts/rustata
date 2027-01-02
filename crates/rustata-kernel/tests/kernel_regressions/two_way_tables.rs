//! Two-way tables with many categories.

use rustata_kernel::{StataScalar, StataSession};

fn number(value: Option<&StataScalar>) -> Option<f64> {
    match value {
        Some(StataScalar::Float(x)) => Some(*x),
        _ => None,
    }
}

/// 5,000 row values that lie in order inside twenty column values: a perfect association. Adding up
/// all other cells for each of the 100,000 cells takes minutes, with and without the options.
#[test]
fn a_two_way_table_with_many_cells_is_not_quadratic() {
    let mut s = StataSession::new(".");
    s.run_script("set obs 10000\ngen int g = ceil(_n / 2)\ngen byte k = ceil(_n / 500)\n")
        .unwrap();
    s.run_script("tabulate g k\n").unwrap();
    let r = |s: &StataSession, name: &str| number(s.r_returns().get_scalar(name)).unwrap();
    assert_eq!((r(&s, "r"), r(&s, "c")), (5000.0, 20.0));
    assert!(s.r_returns().get_scalar("gamma").is_none());

    // Pairs with different values of `k` are all concordant.
    let n = 10_000.0f64 * 10_000.0;
    let taub = (n - 20.0 * 500.0 * 500.0) / (n - 5000.0 * 4.0);
    s.run_script("quietly tabulate g k, gamma taub\n").unwrap();
    assert_eq!((r(&s, "gamma"), r(&s, "ase_gam")), (1.0, 0.0));
    assert!((r(&s, "taub") - taub.sqrt()).abs() < 1e-12);
}

/// `tabulate`, `tabi` and `estpost tabulate` agree. Black-box Stata 19.5: no such statistics with
/// `aweight`, also where all weights are the same.
#[test]
fn gamma_and_taub_agree_between_the_commands() {
    let mut s = StataSession::new(".");
    s.run_script(
        "set obs 200
gen byte a = mod(_n * 7, 5)
gen byte b = mod(_n * _n + a, 4)
gen double half = .5
gen fw = 2
",
    )
    .unwrap();
    let weighted = s.run_script("quietly tabulate a b [aw = half], gamma taub\n");
    assert_eq!(weighted.unwrap_err().rc(), 406);
    let mut results = |command: &str| -> Vec<f64> {
        s.run_script(command).unwrap();
        let value = |name: &str| {
            let r = number(s.r_returns().get_scalar(name));
            r.or_else(|| number(s.e_returns().get_scalar(name)))
                .unwrap()
        };
        ["gamma", "ase_gam", "taub", "ase_taub"].map(value).to_vec()
    };
    let plain = results("quietly tabulate a b, gamma taub\n");
    let typed = "quietly tabulate a b, matcell(c)
local cells
forvalues i = 1/`=rowsof(c)' {
    if `i' > 1 local cells `cells' \\
    forvalues j = 1/`=colsof(c)' {
        local cells `cells' `=c[`i',`j']'
    }
}
quietly tabi `cells', gamma taub
";
    assert_eq!(plain, results(typed));
    let twice = results("quietly tabulate a b [fw = fw], gamma taub\n");
    assert!((twice[0] - plain[0]).abs() < 1e-12);
    let estpost = results("quietly estpost tabulate a b, gamma taub\n");
    assert!((estpost[0] - plain[0]).abs() < 1e-12);
    assert!((estpost[2] - plain[2]).abs() < 1e-12);
}

/// Black-box Stata 19.5: `tabulate` stores everything but the p-value before it stops, `tabi`
/// stores nothing.
#[test]
fn an_exact_test_that_needs_too_much_memory_is_r_910() {
    let table =
        "83 46 \\ 68 53 \\ 59 47 \\ 61 42 \\ 47 41 \\ 42 48 \\ 66 35 \\ 61 39 \\ 42 39 \\ 53 28";
    let mut s = StataSession::new(".");
    let rc = |s: &mut StataSession, line: &str| s.run_script(line).unwrap_err().rc();
    s.run_script(&format!("quietly tabi {table}, chi2 replace\n"))
        .unwrap();
    assert_eq!(rc(&mut s, &format!("tabi {table}, exact chi2\n")), 910);
    assert!(s.r_returns().get_scalar("N").is_none());
    let again = "tabulate row col [fw = pop], exact chi2 matcell(M)\n";
    assert_eq!(rc(&mut s, again), 910);
    let r = |name: &str| number(s.r_returns().get_scalar(name));
    assert_eq!(["N", "r", "c"].map(r), [1000.0, 10.0, 2.0].map(Some));
    assert!(r("chi2").is_some() && r("p_exact").is_none());
    assert_eq!(s.matrix("M").unwrap().rows, 10);
}
