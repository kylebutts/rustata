//! Native `outreg2` (Wada) and `outreg` (Gallup) regression tables.
//!
//! Both read the active `e()` results (`e(b)`, `e(V)`, `e(N)`, `e(r2)`, `e(df_r)`,
//! `e(depvar)`, `e(vcetype)`) and write tables through the workspace write policy. Layouts were
//! implemented from the packages' documentation and pinned by black-box differential execution
//! against the reference SSC packages (`community_helpers_parity.rs`):
//!
//! - `outreg2 [varlist] using file` writes a tab-delimited `file.txt` (title, `(1)` column
//!   numbers, `VARIABLES` / depvar header, coefficient + `(se)` row pairs with `Constant` last,
//!   `Observations` / `R-squared` / `e()` / `addtext()` / `addstat()` rows, then notes), plus
//!   `tex[()]` (`.tex`), `excel` (`.xml` SpreadsheetML), `word` (`.rtf`) and `dta`
//!   (`file_dta.dta`) renderings of the same cells. Numbers use `auto(3)`: `3 - trunc(log10|x|)`
//!   decimals (scientific beyond 6), thousands separators; `dec()` / `bdec()` / `sdec()` /
//!   `rdec()` fix decimals. `append` re-reads the `.txt` table and adds a column: new variables
//!   enter before `Constant`, unless the new column has strictly more coefficient rows, whose
//!   order then leads (`Table2::append`). Omitted `o.x` terms keep a `-` row; notes stay those
//!   of the first table while `LABELS` follow the latest call. Each call also records itself
//!   in `outreg2.pref` beside a project-bundled `outreg2.ado` (`write_outreg2_pref`). These
//!   rules are pinned in `gauntlet_w2_native_community.rs`.
//! - `outreg using file` writes a LaTeX (`tex`, `fragment`) or RTF (`.doc`) table with
//!   coefficients over `|t|` (or `se`) and `* p<0.05; ** p<0.01` stars; `merge` adds a column
//!   to the table held for the session, `replay` rewrites it and `clear` drops it.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};
use std::sync::Mutex;

use crate::commands::community_helpers::write_confined;
use crate::commands::data_glue::detail_percentile;
use crate::commands::inspect::SummaryStats;
use crate::commands::vars_egen::{DetailStats, Need, Numbers, detail_stats};
use crate::commands::{ParsedOption, parse_options, split_options, unquote_stata_string};
use crate::dataset::{ColumnData, StataDataset, StataValue, StataVariable};
use crate::estimation::fvcmd::{expand_tildes, join_range_spacing, separate_groups};
use crate::estimation::ml_common::{chi2_tail, f_tail};
use crate::estimation::result::two_sided_tail;
use crate::estimation::sample::WeightKind;
use crate::runtime::expr::{BinaryOp, Expr, UnaryOp, eval_expr, parse_expr};
use crate::session::{MatrixCell, ReturnStore, SessionError, StataScalar, StataSession, WriteMode};

// =============================================================================================
// Shared estimation extraction
// =============================================================================================

/// One reported coefficient of the active estimation.
#[derive(Debug, Clone)]
struct Coef {
    /// Display equation column label (`""` unless `onecol` emits an `EQUATION` column).
    eq: String,
    /// Raw `e(b)` equation stripe name (preserved even on 1-column stacked tables so distinct
    /// equations stack cleanly with per-equation `Constant` and per-equation deduplication).
    raw_eq: String,
    /// Stripe name (`x1`, `1.g`, `_cons`; `o.x` for an omitted term).
    name: String,
    b: f64,
    se: f64,
    /// An omitted (`o.x`) term: `outreg2` lists it with a `-` cell, `outreg` skips it.
    omitted: bool,
}

struct ActiveFit {
    coefs: Vec<Coef>,
    depvar: String,
    /// Whether the active estimation is a multi-equation model (other than `ologit`/`oprobit`)
    /// that uses a leading `EQUATION` column under `outreg2, onecol`.
    multi_eq_onecol: bool,
    n: Option<f64>,
    r2: Option<f64>,
    df_r: Option<f64>,
    robust: bool,
}

fn e_scalar(session: &StataSession, name: &str) -> Option<f64> {
    finite_scalar(session.e_returns(), name)
}

/// Bytes of `text` in a file, where a byte that is not UTF-8 counts once.
fn written_len(text: &str) -> usize {
    crate::byte_text::text_to_bytes(text).len()
}

fn finite_scalar(e: &ReturnStore, name: &str) -> Option<f64> {
    match e.get_scalar(name) {
        Some(StataScalar::Float(v)) if v.is_finite() => Some(*v),
        _ => None,
    }
}

fn active_fit(session: &StataSession) -> Result<ActiveFit, SessionError> {
    active_fit_for_eq(session, None, None, false)
}

/// Extract active estimation results, optionally restricted to a single equation (used when
/// `margins, post` has multiple equations such as `0b.d` and `1.d`, which `outreg2` places in
/// separate side-by-side columns).
fn active_fit_for_eq(
    session: &StataSession,
    only_eq: Option<&str>,
    eq_index: Option<usize>,
    onecol: bool,
) -> Result<ActiveFit, SessionError> {
    let e = session.e_returns();
    let b = e
        .get_matrix("b")
        .ok_or_else(|| SessionError::runtime(301, "last estimates not found"))?;
    let v = e.get_matrix("V");
    let depvar = if let Some(eq) = only_eq
        && !eq.is_empty()
    {
        eq.to_string()
    } else {
        e.get_macro("depvar").unwrap_or_default().to_string()
    };
    let cmd = e.get_macro("cmd").unwrap_or_default().to_string();
    let is_margins = cmd.eq_ignore_ascii_case("margins");
    let is_ordered = matches!(
        cmd.to_ascii_lowercase().as_str(),
        "ologit" | "oprobit" | "slogit" | "gologit2"
    );
    let all_same_eq = b
        .col_stripes
        .first()
        .is_none_or(|(e0, _)| b.col_stripes.iter().all(|(e2, _)| e2 == e0));
    let multi_eq_onecol = onecol && only_eq.is_none() && !is_ordered && !all_same_eq;
    let mut coefs = Vec::new();
    for (j, (eq, name)) in b.col_stripes.iter().enumerate() {
        if let Some(target_eq) = only_eq
            && eq != target_eq
        {
            continue;
        }
        // Main-effect factor base (`0b.g`) terms are not reported for regular regressions; plain
        // `o.x` and omitted main-effect factor levels (`1o.g2`, `2o.g2`) are kept as omitted `-`
        // rows, and interaction base/omitted terms (`0b.a#0b.b`, `0b.a#1o.b`) are kept with their
        // values (`0.00`/`(0.00)`), matching SSC `outreg2` on Stata 19.5. Under `margins, post`,
        // `_predict` terms are also kept.
        let head = name.split('.').next().unwrap_or("");
        // Black-box SSC `outreg2`: `o._cons` (e.g. base outcome of `mlogit`) prints `0` / `(0)`,
        // while `o.x` and omitted factor levels (`1o.g2`) print `-` with a blank sub-statistic.
        let omitted = name != "o._cons"
            && (name.starts_with("o.")
                || (!is_margins
                    && !name.contains('#')
                    && name.contains('.')
                    && head.ends_with('o')
                    && !head.ends_with("bo")));
        let eq_col = if multi_eq_onecol && eq != "/" {
            eq.clone()
        } else {
            String::new()
        };
        if omitted {
            coefs.push(Coef {
                eq: eq_col,
                raw_eq: eq.clone(),
                name: name.clone(),
                b: 0.0,
                se: f64::NAN,
                omitted: true,
            });
            continue;
        }
        let bj = match b.values.get(j) {
            Some(MatrixCell::Finite(x)) => *x,
            _ => continue,
        };
        let se = v
            .and_then(|m| m.values.get(j * m.cols + j))
            .and_then(|c| match c {
                MatrixCell::Finite(x) if *x >= 0.0 => Some(x.sqrt()),
                _ => None,
            })
            .unwrap_or(f64::NAN);
        if name != "o._cons"
            && !name.contains('#')
            && name.contains('.')
            && head.ends_with('b')
            && (!is_margins || (bj == 0.0 && se == 0.0))
        {
            continue;
        }
        let full = if only_eq.is_some() || eq.is_empty() || all_same_eq {
            name.clone()
        } else if eq == "/" {
            // Cutpoints and auxiliary parameters (`("/", "cut1")` -> `"/cut1"`, `("/", "var(e.y)")`
            // -> `"/var(e.y)"` when not split into its own equation column).
            format!("/{name}")
        } else if is_ordered && eq.starts_with("cut") && name == "_cons" {
            // Black-box SSC `outreg2`: `cut1:_cons`, the name under versions below 11.
            format!("Constant {eq}")
        } else {
            // Black-box SSC `outreg2`: stacked non-`/` equations (both `onecol` and non-split
            // `[estlist]` columns) display bare parameter names rather than `eq:name`.
            name.clone()
        };
        coefs.push(Coef {
            eq: eq_col,
            raw_eq: eq.clone(),
            name: full,
            b: bj,
            se,
            omitted: false,
        });
    }
    let r2 = eq_index
        .filter(|_| is_equation_system(e))
        .and_then(|idx| e_scalar(session, &format!("r2_{}", idx + 1)))
        .or_else(|| e_scalar(session, "r2"));
    Ok(ActiveFit {
        coefs,
        depvar,
        multi_eq_onecol,
        n: e_scalar(session, "N"),
        r2,
        df_r: e_scalar(session, "df_r"),
        robust: e
            .get_macro("vcetype")
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("robust")),
    })
}

/// Two-sided p-value of `b / se` (Student-t on `e(df_r)` when posted, else normal).
/// Returns `NaN` (missing, no stars) when `se <= 0` or non-finite (e.g. boundary VCE where
/// `V[j,j] == 0`), matching Stata 19.5 where `b / 0 = .`.
fn p_value(fit: &ActiveFit, b: f64, se: f64) -> f64 {
    if !(se > 0.0 && se.is_finite()) {
        return f64::NAN;
    }
    two_sided_tail(b / se, fit.df_r)
}

fn critical_value(fit: &ActiveFit, level: f64) -> f64 {
    let alpha = 1.0 - level / 100.0;
    match fit.df_r {
        Some(df) => super::postest::invttail(df, alpha / 2.0),
        None => {
            use statrs::distribution::{ContinuousCDF, Normal};
            Normal::new(0.0, 1.0).map_or(f64::NAN, |d| d.inverse_cdf(1.0 - alpha / 2.0))
        }
    }
}

fn option_text(opt: &ParsedOption) -> String {
    let raw = opt.arg.as_deref().unwrap_or("").trim();
    if raw.starts_with('"') || raw.starts_with("`\"") {
        unquote_stata_string(raw).unwrap_or_else(|_| raw.to_string())
    } else {
        raw.to_string()
    }
}

/// Parse `outreg`/`frmttable` `note(...)`: empty parentheses `note()` and a bare single comma
/// (`note(,)`, `note( , )`, `note(",")`, ``note(`","')``) mean no note (`None`), while
/// `note("")`, ``note(`""')``, `note(" ")`, `note(", ")`, `note(" , ")`, `note(" ,")`,
/// `note(",,")`, and `note(", ,")` produce a note entry (`Some(...)`).
fn parse_outreg_note_opt(opt: &ParsedOption) -> Option<String> {
    let raw = opt.arg.as_deref().unwrap_or("").trim();
    if raw.is_empty() || raw == "," {
        return None;
    }
    let text = option_text(opt);
    if text == "," {
        return None;
    }
    Some(text)
}

fn int_option(opt: &ParsedOption) -> Result<usize, SessionError> {
    let text = option_text(opt);
    let v: f64 = text
        .parse::<f64>()
        .map_err(|_| SessionError::runtime(121, format!("option {}() invalid", opt.name)))?;
    if !v.is_finite() || v.fract() != 0.0 {
        return Err(SessionError::runtime(
            121,
            format!("option {}() invalid", opt.name),
        ));
    }
    if !(0.0..=15.0).contains(&v) {
        return Err(SessionError::runtime(
            125,
            format!("option {}() out of range", opt.name),
        ));
    }
    Ok(v as usize)
}

/// Decimals of `outreg2 ..., dec(#)` and its siblings. Black-box Stata 19.5: 0 to 11, else r(125);
/// a fraction is r(126), a second number r(123) and a word r(121); `dec()` is no request at all.
fn outreg2_decimals(opt: &ParsedOption) -> Result<Option<usize>, SessionError> {
    let text = option_text(opt);
    let fail = |rc| SessionError::runtime(rc, format!("option {}() invalid", opt.name));
    if text.is_empty() {
        return Ok(None);
    }
    if text.split_whitespace().count() > 1 {
        let listed = matches!(opt.name.to_ascii_lowercase().as_str(), "bdec" | "sdec");
        return Err(fail(if listed { 198 } else { 123 }));
    }
    let decimals: f64 = text.parse().map_err(|_| fail(121))?;
    if decimals.fract() != 0.0 {
        return Err(fail(126));
    }
    if !(0.0..=11.0).contains(&decimals) {
        return Err(fail(125));
    }
    Ok(Some(decimals as usize))
}

/// The value of an `outreg2` option that takes one whole number, however it is written (`3.0`,
/// `1e1`). Black-box Stata 19.5: r(198) for anything else, and outside the range of a `long`.
fn whole_number(opt: &ParsedOption) -> Result<i64, SessionError> {
    let text = opt.arg.as_deref().unwrap_or("").trim();
    text.parse::<f64>()
        .ok()
        .filter(|x| x.fract() == 0.0 && (-2_147_483_648.0..=2_147_483_647.0).contains(x))
        .map(|x| x as i64)
        .ok_or_else(|| SessionError::syntax(format!("option {}() invalid", opt.name)))
}

/// Terms of `outreg2 ..., keep()`, `drop()` or `sortvar()`.
///
/// Black-box Stata 19.5: each list is read like the variables of a command, so a word `if`, `in`
/// or `using` starts another part of it even where a pattern (`keep(in*)`) or a range
/// (`keep(a-in)`) was meant, and so does `=`: r(101). `sortvar()` lets those through that match a
/// variable ([`outreg2_sortvar_names`]). A comma outside the operator arguments of `keep()` /
/// `drop()`, or anywhere before the end of `sortvar()`, and an unpaired bracket are r(198).
fn outreg2_list_terms(opt: &ParsedOption) -> Result<Vec<String>, SessionError> {
    let sorting = opt.name.eq_ignore_ascii_case("sortvar");
    let text = option_text(opt);
    let fail = |rc| SessionError::runtime(rc, format!("option {}() invalid", opt.name));
    let (text, behind) = match text.split_once(',') {
        Some((text, behind)) if sorting => (text, behind),
        _ => (text.as_str(), ""),
    };
    if !behind.trim().is_empty() {
        return Err(fail(198));
    }
    let mut depth = 0_usize;
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        let rest = &text[at + c.len_utf8()..];
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth > 0 => {}
            ',' if !sorting => return Err(fail(198)),
            '=' if !"=<>!~".contains(before) && !rest.starts_with('=') => return Err(fail(101)),
            _ if match sorting {
                true => before.is_whitespace() || before == '#',
                false => !joins_word(before),
            } =>
            {
                let pattern = |after: &str| {
                    let term = after.split_whitespace().next().unwrap_or("");
                    after.starts_with(['*', '~', '?']) && before != '#' && !term.contains('#')
                };
                if after_reserved_word(&text[at..])
                    .is_some_and(|after| !(sorting && pattern(after)))
                {
                    return Err(fail(101));
                }
            }
            _ => {}
        }
        before = c;
    }
    if text.matches('[').count() != text.matches(']').count() {
        return Err(fail(198));
    }
    Ok(text.split_whitespace().map(str::to_string).collect())
}

/// Whether a word goes on behind `c`, or belongs to the bracket or operator that `c` is.
fn joins_word(c: char) -> bool {
    c.is_alphanumeric() || "_.([]".contains(c)
}

/// The text behind the word `if`, `in` or `using` that `text` starts with.
fn after_reserved_word(text: &str) -> Option<&str> {
    let name_char = |c: char| c.is_alphanumeric() || c == '_' || c == '.';
    let end = text.find(|c| !name_char(c)).unwrap_or(text.len());
    matches!(&text[..end], "if" | "in" | "using").then(|| &text[end..])
}

/// Whether the word `if`, `in` or `using` stands in one term of a list, not in a group.
fn holds_reserved_word(term: &str) -> bool {
    let mut before = ' ';
    term.char_indices().any(|(at, c)| {
        let starts = !joins_word(std::mem::replace(&mut before, c));
        starts && after_reserved_word(&term[at..]).is_some_and(|after| !after.starts_with(')'))
    })
}

/// Byte length of the quoted string (`"..."` or `` `"..."' ``) that opens `text`, through its
/// closing quote.
fn quoted_len(text: &str) -> Option<usize> {
    let Some(body) = text.strip_prefix("`\"") else {
        return text.strip_prefix('"')?.find('"').map(|end| end + 2);
    };
    let mut depth = 1usize;
    let mut i = 0;
    while i < body.len() {
        if body[i..].starts_with("`\"") {
            depth += 1;
            i += 2;
        } else if body[i..].starts_with("\"'") {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return Some(2 + i);
            }
        } else {
            i += body[i..].chars().next().map_or(1, char::len_utf8);
        }
    }
    None
}

/// `raw` with plain quotes around every compound-quoted string that holds no quote mark: the
/// option readers of `outreg2` treat the two alike (black-box).
fn plain_quotes(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let (token, next) = rest.split_at(quoted_len(rest).unwrap_or(c.len_utf8()));
        let compound = token
            .strip_prefix("`\"")
            .and_then(|t| t.strip_suffix("\"'"));
        match compound.filter(|text| !text.contains('"')) {
            Some(text) => out.extend(["\"", text, "\""]),
            None => out.push_str(token),
        }
        rest = next;
    }
    out
}

/// Black-box: a compound-quoted string in `ctitle()`, `cttop()` or `addtext()` may hold quote marks
/// in pairs only.
fn check_paired_marks(raw: &str) -> Result<(), SessionError> {
    let mut rest = raw;
    while let Some(c) = rest.chars().next() {
        let (token, next) = rest.split_at(quoted_len(rest).unwrap_or(c.len_utf8()));
        if token.starts_with("`\"") && token.matches('"').count() % 2 == 1 {
            return Err(SessionError::syntax("quotation marks do not match"));
        }
        rest = next;
    }
    Ok(())
}

/// The words of `text`, one blank apart.
fn one_blank_apart(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The text of a whole string `item`, which may be a string again, without the quotes around it.
fn string_text(item: &str) -> Option<&str> {
    let mut text = item.trim();
    while quoted_len(text) == Some(text.len()) {
        text = strip_string(text);
    }
    (text.len() < item.trim().len()).then_some(text)
}

/// `item` without its quote marks, where `in_string` tells whether it starts inside of a string (a
/// comma in it splits a string). Black-box: a string keeps the blanks it holds and gets one behind
/// it, whatever follows; blanks outside of strings count as one, and those in front of the item
/// are left out.
fn unquote_item(item: &str, mut in_string: bool) -> String {
    let mut out = String::new();
    let item = item.replace("`\"", "\"").replace("\"'", "\"");
    let mut parts = item.split('"').peekable();
    while let Some(part) = parts.next() {
        let text = match in_string {
            true => part.to_string(),
            false => one_blank_apart(part),
        };
        out.push_str(&text);
        if parts.peek().is_some() && (in_string || !text.is_empty()) {
            out.push(' ');
        }
        in_string = !in_string;
    }
    if item.ends_with(' ') && !out.ends_with(' ') {
        out.push(' ');
    }
    out.trim_start().to_string()
}

/// `text` without the quotes around it.
fn strip_marks(text: &str) -> &str {
    let mut text = text.trim();
    loop {
        let next = text
            .strip_prefix("`\"")
            .or_else(|| text.strip_prefix('"'))
            .unwrap_or(text);
        let next = next
            .strip_suffix("\"'")
            .or_else(|| next.strip_suffix('"'))
            .unwrap_or(next)
            .trim();
        if next.len() == text.len() {
            return text;
        }
        text = next;
    }
}

/// What the active `margins` results are derivatives of, as in Stata's `e(derivatives)`. Results
/// for several outcomes lack that macro here, so their command line tells.
fn margins_derivatives(session: &StataSession) -> Option<String> {
    let returns = session.e_returns();
    if let Some(derivatives) = returns.get_macro("derivatives") {
        return Some(derivatives.to_string());
    }
    let cmdline = returns.get_macro("cmdline")?;
    let kinds = [
        ("dydx(", "dy/dx"),
        ("eyex(", "ey/ex"),
        ("dyex(", "dy/ex"),
        ("eydx(", "ey/dx"),
    ];
    let kind = kinds.iter().find(|(option, _)| cmdline.contains(option));
    kind.map(|(_, label)| label.to_string())
}

/// Every other token of an `outreg2` option argument, quotes included.
///
/// Black-box Stata 19.5: `addtext()`, `addnote()`, `title()` and `symbol()` are read token by
/// token up to and including their closing parenthesis, and items and separators take turns. In
/// place of an item that is missing or that holds a parenthesis comes the next comma or that `)`:
/// `a, , c` is `a`, `,` and `)`, and `a (b), c` is `a (b`, `,` and `)`. Where `is_string` allows
/// it, a quoted string is one token, whatever it holds. Each item comes with whether it starts
/// inside of a string.
fn token_items(raw: &str, is_string: impl Fn(usize) -> bool) -> Vec<(String, bool)> {
    let text = format!("{raw})");
    let mut tokens = Vec::new();
    let mut at = 0;
    while !text[at..].trim_start().is_empty() {
        let rest = &text[at..];
        let blanks = rest.len() - rest.trim_start().len();
        let string = is_string(at).then(|| quoted_len(&rest[blanks..])).flatten();
        let len = match string {
            Some(len) => blanks + len,
            None => match rest.find([',', ')']) {
                // A blank item is none, but an empty string within a string is one.
                Some(end)
                    if strip_marks(&rest[..end]).is_empty()
                        && rest[..end].matches('"').count() < 4 =>
                {
                    end + 1
                }
                Some(end) => end,
                None => rest.len(),
            },
        };
        let token = match &rest[..len] {
            token if string.is_none() && token.ends_with([',', ')']) => &token[token.len() - 1..],
            token => token,
        };
        let marks = text[..at].matches('"').count();
        tokens.push((token.to_string(), marks % 2 == 1));
        at += len;
    }
    tokens.into_iter().step_by(2).collect()
}

/// `outreg2 ..., addtext()` items. Black-box: a string that starts right after a comma keeps its
/// commas and parentheses (`"P","y",`"A, B"',"x"`); anywhere else -- the first item, or after `, `
/// -- the quote marks are dropped (`"P", "y", "A, B", "x"` gives the items `P y A B x`).
fn addtext_items(raw: &str) -> Vec<String> {
    let is_nested = raw.matches('"').count() >= 4;
    if strip_marks(raw).is_empty() && !raw.contains(' ') && !is_nested {
        return Vec::new();
    }
    let is_string = |at: usize| raw[..at].ends_with(',') && raw[at..].starts_with(['"', '`']);
    let items = token_items(raw, is_string).into_iter().enumerate();
    // Black-box: a string right after a comma keeps no runs of blanks, any other does. Of a string
    // with quote marks in it, the first item loses what stands before them, the others what stands
    // behind.
    let unquoted = items.map(|(at, (item, in_string))| {
        if at > 0 && item.starts_with(['"', '`']) {
            return one_blank_apart(&strip_string(&item).replace('"', " "));
        }
        let string = string_text(&item);
        let text = match string.map(|text| text.split_once('"').ok_or(text)) {
            Some(Ok((_, text))) if at == 0 => text.replace('"', ""),
            Some(Ok((text, _)) | Err(text)) => text.to_string(),
            None => unquote_item(&item, in_string),
        };
        text.trim().to_string()
    });
    unquoted.collect()
}

/// Split `a, b, c` / `a \ b` option lists, honouring double quotes.
fn split_list(text: &str, seps: &[char]) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in text.chars() {
        if ch == '"' {
            quoted = !quoted;
            continue;
        }
        if !quoted && seps.contains(&ch) {
            out.push(cur.trim().to_string());
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    out.push(cur.trim().to_string());
    out
}

/// `addnote()` items, of which a string keeps its commas and parentheses (`"A, B", "C"` gives
/// `A, B` and `C`). Black-box: the text up to a quote mark inside an item is lost (`A "B"` is `B`).
fn addnote_items(raw: &str) -> Vec<String> {
    if raw.is_empty() {
        return Vec::new();
    }
    let items = string_items(raw).into_iter();
    let unquoted = items.map(|item| {
        let text = string_text(&item).unwrap_or(&item);
        match text.split_once('"') {
            Some((_, text)) => text.replace('"', "").trim_start().to_string(),
            None => text.to_string(),
        }
    });
    unquoted.collect()
}

/// The items of `addnote()` and `symbol()`: strings, or bare text up to the next comma.
fn string_items(raw: &str) -> Vec<String> {
    let items = token_items(raw, |_| true).into_iter();
    let unquoted = items.map(|(item, _)| match quoted_len(item.trim_start()) {
        Some(_) => strip_string(item.trim()).to_string(),
        None => item.trim().to_string(),
    });
    unquoted.collect()
}

/// `text`, a whole quoted string, without its quotes.
fn strip_string(text: &str) -> &str {
    let compound = text
        .strip_prefix("`\"")
        .and_then(|text| text.strip_suffix("\"'"));
    compound.unwrap_or_else(|| text.trim_matches('"'))
}

/// `x` with thousands separators and `decimals` fixed decimals.
fn fixed_with_commas(x: f64, decimals: usize) -> String {
    if !x.is_finite() {
        return ".".to_string();
    }
    let text = format!("{:.*}", decimals, x.abs());
    let (int_part, frac) = text
        .split_once('.')
        .map_or((text.as_str(), None), |(a, b)| (a, Some(b)));
    let mut grouped = String::new();
    for (i, ch) in int_part.chars().enumerate() {
        if i > 0 && (int_part.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(ch);
    }
    let negative = x < 0.0 && text.chars().any(|c| c.is_ascii_digit() && c != '0');
    let mut out = String::new();
    if negative {
        out.push('-');
    }
    out.push_str(&grouped);
    if let Some(frac) = frac {
        out.push('.');
        out.push_str(frac);
    }
    out
}

/// `x` with thousands separators and `decimals` fixed decimals, keeping the sign of a negative
/// value that rounds to zero (`-0.000`): `outreg2` coefficient cells under `dec()` / `bdec()`,
/// R-squared rows and `sum(log)` cells under `dec()` (black-box; `addstat()` under `adec()` drops it, see
/// [`fixed_with_commas`]).
fn fixed_signed(x: f64, decimals: usize) -> String {
    let text = fixed_with_commas(x, decimals);
    if x < 0.0 && !text.starts_with('-') {
        format!("-{text}")
    } else {
        text
    }
}

/// `x` as Stata displays it under `%12.<decimals>fc`, the format of every `outreg2` cell with a
/// fixed number of decimals (`dec()`, `adec()`): a value too wide for 12 characters loses its
/// thousands separators (`2997038.743`), and then switches to exponential form (`1.235e+08`). The
/// sign of a negative value that rounds to zero is kept (`-0.000`).
fn fixed_12(x: f64, decimals: usize) -> String {
    let short = fixed_signed(x, decimals);
    // Stata drops the zero before the decimal point first, so a fraction always fits.
    if short.len() <= 12 || x.abs() < 1.0 {
        return short;
    }
    crate::runtime::expr_ext::format_display(
        crate::dataset::StataNum::Finite(x),
        &format!("%12.{decimals}fc"),
    )
    .map_or(short, |text| text.trim().to_string())
}

/// Cell of an `outreg2` statistic added by `addstat()` or, with `exact_int_only`, `e()`.
fn added_stat_text(x: f64, adec: Option<usize>, sig: i64, exact_int_only: bool) -> String {
    match adec {
        // Black-box: `addstat()` drops the sign of a value that rounds to zero, `e()` keeps it.
        Some(d) if !exact_int_only && fixed_with_commas(x, d).len() <= 12 => {
            fixed_with_commas(x, d)
        }
        Some(d) => fixed_12(x, d),
        None => stat_auto_format(x, sig, exact_int_only),
    }
}

/// Black-box Stata 19.5: `outreg2` passes added statistics on as one comma-separated list of
/// labels and formatted values, so a thousands separator splits a value and shifts every pair
/// after it (`e(N_g rmse) adec(0)` with 1,240 groups: `N_g 1`, `240 rmse`, `1 ""`), and so does an
/// empty value: the list is read as label, comma, value, comma. An empty label counts.
fn comma_split_pairs(items: Vec<(String, String)>) -> Vec<(String, String)> {
    let is_whole = |text: &str| !text.contains(',') && !text.is_empty();
    if items.iter().all(|(_, text)| is_whole(text)) {
        return items;
    }
    let mut words = Vec::new();
    for (label, text) in &items {
        words.extend([label.trim(), ","]);
        for part in text.split(',').map(str::trim) {
            words.extend(Some(part).filter(|part| !part.is_empty()));
            words.push(",");
        }
    }
    words.pop();
    let pair = |words: &[&str]| (words[0].into(), words.get(2).copied().unwrap_or("").into());
    words.chunks(4).map(pair).collect()
}

/// `outreg2` `auto(sig)` rendering:
/// - Values smaller in magnitude than `5e-11` underflow to `"0"` (or `"-0"` when negative).
/// - Values strictly exceeding `1e6` in magnitude switch to scientific notation with `sig`
///   mantissa decimals.
/// - Exact integers (`|x| <= 1e6`) print without decimal places (`1`, `100`, `1,000,000`).
/// - Otherwise `sig - trunc(ln(|x|) / ln(10))` decimals (at least 0), switching to scientific
///   notation (`sig - 1` decimals, or `5` when `sig <= 1`) when that exceeds 6 decimals.
fn auto_format(x: f64, sig: i64) -> String {
    if !x.is_finite() {
        return ".".to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    if x.abs() < 5e-11 {
        return if x < 0.0 {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    if (x - x.round()).abs() < 5e-11 && x.round().abs() <= 1e6 {
        return fixed_with_commas(x.round(), 0);
    }
    if x.abs() > 1e6 {
        return scientific(x, sig.clamp(0, 5) as usize);
    }
    let mag = (x.abs().ln() / 10.0_f64.ln()).trunc() as i64;
    let decimals = (sig - mag).max(0);
    if decimals > 6 {
        let sci_dec = if sig <= 1 {
            5
        } else {
            (sig - 1).min(5) as usize
        };
        return scientific(x, sci_dec);
    }
    let text = fixed_with_commas(x, decimals as usize);
    // Unlike under `dec(0)`, a negative value that rounds to zero keeps its sign.
    if x < 0.0 && !text.starts_with('-') {
        return format!("-{text}");
    }
    text
}

/// `outreg2` automatic rendering of an added statistic (`addstat()`, `e()`) without `adec()`:
/// no thousands separators, all-zero decimals dropped (`2`, `100`, `0.500`; for `e()` scalars
/// `exact_int_only` preserves `.0` when a non-integer rounds to an integer like `-133.0`), and a
/// value that rounds above one million in `d.ddde+NN` form (`1.235e+06`; `1000000` stays plain).
fn stat_auto_format(x: f64, sig: i64, exact_int_only: bool) -> String {
    if !x.is_finite() || sig > 12 {
        return ".".to_string();
    }
    if x == 0.0 {
        return "0".to_string();
    }
    let orig_neg = x < 0.0;
    let x = crate::runtime::expr_ext::format_display(crate::dataset::StataNum::Finite(x), "%9.0g")
        .and_then(|s| s.trim().parse::<f64>().ok())
        .unwrap_or(x);
    if (-5e-11..5e-11).contains(&x) {
        return if exact_int_only && orig_neg {
            "-0".to_string()
        } else {
            "0".to_string()
        };
    }
    if x.abs().round() > 1e6 {
        let sci = scientific(x, sig.clamp(0, 5) as usize);
        if !exact_int_only && sci.parse::<f64>().is_ok_and(|v| v.abs() == 1e6) {
            return if x < 0.0 {
                "-1000000".to_string()
            } else {
                "1000000".to_string()
            };
        }
        return sci;
    }
    let mag = (x.abs().ln() / 10.0_f64.ln()).trunc() as i64;
    let decimals = (sig - mag).max(0);
    if decimals > 6 {
        let sci_dec = if sig <= 1 {
            5
        } else {
            (sig - 1).min(5) as usize
        };
        let sci = scientific(x, sci_dec);
        if !exact_int_only && sci.parse::<f64>().is_ok_and(|v| v == -5e-11) {
            return "-0".to_string();
        }
        return sci;
    }
    let text = format!("{:.*}", decimals as usize, x);
    let near_int = x.fract() == 0.0
        || (x - x.round()).abs() < 5e-7 * 10_f64.powi(x.abs().log10().floor() as i32);
    let text = match text.split_once('.') {
        Some((int_part, frac))
            if (!exact_int_only || near_int) && frac.bytes().all(|b| b == b'0') =>
        {
            int_part.to_string()
        }
        _ => text,
    };
    if text == "-0" { "0".to_string() } else { text }
}

/// `d.ddde+NN` with `mantissa_decimals` decimals, rounding the exact decimal expansion half up
/// (`1000500` -> `1.001e+06`).
fn scientific(x: f64, mantissa_decimals: usize) -> String {
    let text = format!("{:.30e}", x.abs());
    let (mantissa, exp) = text.split_once('e').unwrap_or((text.as_str(), "0"));
    let mut exp: i32 = exp.parse().unwrap_or(0);
    let mut digits: Vec<u8> = mantissa.bytes().filter(u8::is_ascii_digit).collect();
    let keep = mantissa_decimals + 1;
    let round_up = digits.get(keep).is_some_and(|d| *d >= b'5');
    digits.truncate(keep);
    if round_up {
        let mut i = keep;
        loop {
            if i == 0 {
                digits.insert(0, b'1');
                digits.truncate(keep);
                exp += 1;
                break;
            }
            i -= 1;
            if digits[i] == b'9' {
                digits[i] = b'0';
            } else {
                digits[i] += 1;
                break;
            }
        }
    }
    let mut out = String::new();
    if x < 0.0 {
        out.push('-');
    }
    out.push(char::from(digits[0]));
    if mantissa_decimals > 0 {
        out.push('.');
        out.extend(digits[1..].iter().map(|d| char::from(*d)));
    }
    let sign = if exp < 0 { '-' } else { '+' };
    out.push_str(&format!("e{sign}{:02}", exp.abs()));
    out
}

/// A Stata-style compact number for notes (`0.01`, `0.1`).
fn alpha_text(a: f64) -> String {
    let s = format!("{a}");
    if s.starts_with('.') {
        format!("0{s}")
    } else {
        s
    }
}

/// Unwrap a single balanced outer quote layer (`"..."` without internal `"` or `` `"..."' ``)
/// so options like `ctitle("A, B")` and `cttop(" ")` distinguish empty `""` from `" "` and
/// multi-item `"A", "B"`.
fn unwrap_single_outer_quotes(s: &str) -> Option<&str> {
    if let Some(body) = s.strip_prefix("`\"").and_then(|x| x.strip_suffix("\"'")) {
        let bytes = body.as_bytes();
        let mut depth = 1usize;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i..].starts_with(b"`\"") {
                depth += 1;
                i += 2;
            } else if bytes[i..].starts_with(b"\"'") {
                depth -= 1;
                if depth == 0 {
                    return None;
                }
                i += 2;
            } else {
                i += 1;
            }
        }
        return (depth == 1).then_some(body);
    }
    if let Some(body) = s.strip_prefix('"').and_then(|x| x.strip_suffix('"'))
        && !body.contains('"')
    {
        return Some(body);
    }
    None
}

fn tex_escape(text: &str) -> String {
    text.replace('\\', "\\textbackslash ")
        .replace('_', "\\_")
        .replace('%', "\\%")
        .replace('&', "\\&")
        .replace('#', "\\#")
        .replace('$', "\\$")
}

/// Black-box Stata 19.5 (`outreg2, tex`): escapes `%` -> `\%` and `#` -> `\#`, leaves `\`, `$`,
/// and `&` unescaped, and escapes `_` -> `\_` only when the text does not contain a math-mode pair
/// of `$` delimiters (fewer than two `$` characters).
fn outreg2_tex_escape(text: &str) -> String {
    let mut s = text.replace('%', "\\%").replace('#', "\\#");
    if text.bytes().filter(|&b| b == b'$').count() < 2 {
        s = s.replace('_', "\\_");
    }
    s
}

/// Black-box Stata 19.5 (`outreg2, tex` stats/`addtext()` Column 2+ cells and `onecol` labels):
/// escapes `#` -> `\#`, `_` -> `\_` unconditionally (even inside `$ ... $`), `%` -> `$`,
/// `<` -> `$<$`, `>` -> `$>$`, `|` -> `$|$`, and `{` / `}` -> `\{` / `\}` (leaving `&` and `\`
/// unescaped). The cells of variables, where `symbol()` puts such characters, follow the same rule.
fn outreg2_tex_escape_stat_cell(text: &str) -> String {
    text.replace('#', "\\#")
        .replace('_', "\\_")
        .replace('%', "$")
        .replace('<', "$<$")
        .replace('>', "$>$")
        .replace('|', "$|$")
        .replace('{', "\\{")
        .replace('}', "\\}")
}

/// Black-box Stata 19.5 (`outreg2, tex` notes): escapes `%` -> `\%` and `#` -> `\#`, never
/// converts `>`, spaces `<=` as ` <= `, turns `<` (eating adjacent single spaces) into `$<$`,
/// and escapes `_` -> `\_` only when the resulting note holds fewer than two `$` characters.
/// The words are put one blank apart behind a leading one, and the line then goes through macro
/// expansion, where the `$b` of `a$<$b` is a global.
fn tex_note(text: &str, globals: &BTreeMap<String, String>) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let base = format!(" {}", words.join(" "))
        .replace('%', "\\%")
        .replace('#', "\\#");
    let bytes = base.as_bytes();
    let mut s = String::with_capacity(base.len() + 8);
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if bytes.get(i + 1) == Some(&b'=') {
                if !s.is_empty() && !s.ends_with(' ') {
                    s.push(' ');
                }
                s.push_str("<=");
                i += 2;
                if i < bytes.len() && bytes[i] != b' ' {
                    s.push(' ');
                }
            } else {
                if s.ends_with(' ') {
                    s.pop();
                }
                s.push_str("$<$");
                i += 1;
                if i < bytes.len() && bytes[i] == b' ' {
                    i += 1;
                }
            }
        } else {
            let ch = base[i..].chars().next().unwrap();
            s.push(ch);
            i += ch.len_utf8();
        }
    }
    let mut pieces = s.split('$');
    let mut expanded = pieces.next().unwrap_or_default().to_string();
    for piece in pieces {
        let is_name = |c: char| c.is_alphanumeric() || c == '_';
        let end = piece.find(|c| !is_name(c)).unwrap_or(piece.len());
        let (name, rest) = piece.split_at(end);
        if name.starts_with(|c: char| c.is_alphabetic() || c == '_') {
            expanded.push_str(globals.get(name).map_or("", String::as_str));
        } else {
            expanded.push('$');
            expanded.push_str(name);
        }
        expanded.push_str(rest);
    }
    if expanded.bytes().filter(|&b| b == b'$').count() < 2 {
        expanded = expanded.replace('_', "\\_");
    }
    expanded
}

/// The `LABELS` cell of an `outreg2` coefficient row: `Constant`, `<label of x> = o,` for an
/// omitted `o.x` (black-box), otherwise [`variable_label`].
fn row_label(session: &StataSession, name: &str) -> String {
    if name == "Constant" || name == "_cons" {
        return "Constant".to_string();
    }
    // Cutpoints (`/cut1`, `/cut2`, ...), variance/ancillary terms (`var(e.y)`), omitted
    // constants (`o._cons`), and factor/continuous interactions (`#`) carry an empty label cell
    // under `label` (RTF/TeX fall back to `name` when the label is empty).
    // So do `Constant cut1` and the like.
    let is_parameter = name.starts_with('/') || name.starts_with("Constant ");
    if is_parameter || name.contains('(') || name == "o._cons" || name.contains('#') {
        return String::new();
    }
    if let Some((prefix, var)) = name.split_once('.') {
        let digits: String = prefix.chars().take_while(char::is_ascii_digit).collect();
        let suffix = &prefix[digits.len()..];
        if !digits.is_empty() && (suffix.is_empty() || suffix.eq_ignore_ascii_case("o")) {
            let Some(v) = session.dataset().variable(var) else {
                return String::new();
            };
            let base_lbl = v
                .label_raw_bytes()
                .filter(|b| !b.is_empty())
                .map(|b| crate::byte_text::bytes_to_text(b).into_owned())
                .unwrap_or_else(|| var.to_string());
            if suffix.eq_ignore_ascii_case("o") {
                return format!("{base_lbl} = {digits}, omitted");
            }
            if let Some(vl_name) = v.value_label_name.as_deref() {
                if let Ok(code) = digits.parse::<i32>()
                    && let Some(val_lbl_bytes) =
                        session.dataset().value_label_entry_bytes(vl_name, code)
                    && !val_lbl_bytes.is_empty()
                {
                    let val_lbl = crate::byte_text::bytes_to_text(val_lbl_bytes);
                    return format!("{base_lbl} = {digits}, {val_lbl}");
                }
                return format!("{base_lbl} = {digits}, {digits}");
            }
            return format!("{base_lbl} = {digits}");
        }
        if !prefix.is_empty() && prefix.bytes().all(|b| b.is_ascii_alphanumeric()) {
            let Some(v) = session.dataset().variable(var) else {
                return String::new();
            };
            let base_lbl = v
                .label_raw_bytes()
                .filter(|b| !b.is_empty())
                .map(|b| crate::byte_text::bytes_to_text(b).into_owned())
                .unwrap_or_else(|| var.to_string());
            if prefix.eq_ignore_ascii_case("c") {
                return base_lbl;
            }
            // Black-box SSC `outreg2, label`: single-character operator prefixes (`o.`, `L.`,
            // `D.`, `F.`, `S.`) display as `<label> = <op>,`; multi-character prefixes (`L2.`,
            // `D2.`, `oL.`, `oS.`, `oD2.`, `oLD.`) drop their final character (`L`, `D`, `o`,
            // `o`, `oD`, `oL`).
            let op_disp = if prefix.len() > 1 {
                &prefix[..prefix.len() - 1]
            } else {
                prefix
            };
            return format!("{base_lbl} = {op_disp},");
        }
        return String::new();
    }
    // Non-dataset ancillary parameters (e.g. `lnsig2u`, `athrho`, `lnsigma`) emit an empty
    // `LABELS` cell in `.txt` (RTF/TeX fall back to `name`).
    let Some(v) = session.dataset().variable(name) else {
        return String::new();
    };
    v.label_raw_bytes()
        .filter(|b| !b.is_empty())
        .map(|b| crate::byte_text::bytes_to_text(b).into_owned())
        .unwrap_or_else(|| name.to_string())
}

fn variable_label(session: &StataSession, name: &str) -> String {
    if name == "_cons" {
        return "Constant".to_string();
    }
    if let Some((level, var)) = name.split_once('.') {
        let digits: String = level.chars().take_while(char::is_ascii_digit).collect();
        if !digits.is_empty()
            && let Some(v) = session.dataset().variable(var)
        {
            let base_lbl = v
                .label_raw_bytes()
                .filter(|b| !b.is_empty())
                .map(|b| crate::byte_text::bytes_to_text(b).into_owned())
                .unwrap_or_else(|| var.to_string());
            if let Some(vl_name) = v.value_label_name.as_deref()
                && let Ok(code) = digits.parse::<i32>()
                && let Some(val_lbl_bytes) =
                    session.dataset().value_label_entry_bytes(vl_name, code)
                && !val_lbl_bytes.is_empty()
            {
                let val_lbl = crate::byte_text::bytes_to_text(val_lbl_bytes);
                return format!("{base_lbl} = {digits}, {val_lbl}");
            }
            return format!("{base_lbl} = {digits}");
        }
    }
    session
        .dataset()
        .variable(name)
        .and_then(|v| v.label_raw_bytes())
        .filter(|b| !b.is_empty())
        .map(|b| crate::byte_text::bytes_to_text(b).into_owned())
        .unwrap_or_else(|| name.to_string())
}

/// Simple `keep()` / `drop()` / `sortvar()` matcher (exact names and `*` / `?` wildcards).
/// Strip Stata factor-variable display flags (`b`, `bn`, `o`, `n`) and standalone continuous `c.`
/// prefix so `keep(2.race)` matches `2bn.race`, `keep(1.x)` matches `1b.x`, and `keep(c.natdis)`
/// matches `natdis`.
fn strip_fv_flags(name: &str) -> String {
    if !name.contains('#')
        && let Some((prefix, rest)) = name.split_once('.')
        && prefix.eq_ignore_ascii_case("c")
    {
        return rest.to_string();
    }
    name.split('#')
        .map(|part| {
            let Some((prefix, rest)) = part.split_once('.') else {
                return part.to_string();
            };
            let trimmed = prefix.trim_end_matches(['b', 'n', 'o', 'B', 'N', 'O']);
            if trimmed.is_empty() {
                part.to_string()
            } else {
                format!("{trimmed}.{rest}")
            }
        })
        .collect::<Vec<_>>()
        .join("#")
}

/// Canonicalize a pure time-series operator string (`l`, `l1`, `L2`, `dl`, `sd`, `f1`, ...):
/// uppercases `L`/`F`/`D`/`S`, drops implicit count `1`, and commutes compound operators into
/// Stata's canonical order (`L`, `F`, `D`, `S`, e.g. `dl` -> `LD`, `sd` -> `DS`).
fn canonicalize_ts_ops(ops: &str) -> Option<String> {
    if ops.is_empty() {
        return None;
    }
    let bytes = ops.as_bytes();
    let mut parts: Vec<(u8, &str)> = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let up = bytes[i].to_ascii_uppercase();
        if !matches!(up, b'L' | b'F' | b'D' | b'S') {
            return None;
        }
        i += 1;
        let dstart = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let num = &ops[dstart..i];
        parts.push((up, if num == "1" { "" } else { num }));
    }
    if parts.is_empty() {
        return None;
    }
    parts.sort_by_key(|(op, _)| match op {
        b'L' => 0u8,
        b'F' => 1u8,
        b'D' => 2u8,
        b'S' => 3u8,
        _ => 4u8,
    });
    let mut out = String::with_capacity(ops.len());
    for (op, num) in parts {
        out.push(op as char);
        out.push_str(num);
    }
    Some(out)
}

/// Normalize time-series operator prefixes (`l.`/`l1.`/`L1.` -> `L.`, `dl.` -> `LD.`,
/// `1.g#cl.x1` -> `1.g#cL.x1`, `0.L.g` -> `0L.g`, preserving factor-variable flags) for `outreg2`
/// `keep()`/`drop()`.
fn normalize_ts_prefix(name: &str) -> String {
    name.split('#')
        .map(|part| {
            let Some((p1, rest1)) = part.split_once('.') else {
                return part.to_string();
            };
            // Dotted FV+TS or continuous+TS: `0.L.g` -> `0L.g`, `1b.l2.g` -> `1bL2.g`, `c.l.x1` -> `cL.x1`.
            if let Some((p2, var)) = rest1.split_once('.')
                && !var.is_empty()
                && !var.contains('.')
                && let Some(canon_ts) = canonicalize_ts_ops(p2)
            {
                if p1.eq_ignore_ascii_case("c") {
                    return format!("c{canon_ts}.{var}");
                }
                if !p1.is_empty()
                    && p1.bytes().all(|b| {
                        b.is_ascii_digit() || matches!(b.to_ascii_lowercase(), b'b' | b'n' | b'o')
                    })
                {
                    return format!("{p1}{canon_ts}.{var}");
                }
            }
            if p1.is_empty() {
                return part.to_string();
            }
            // Continuous + TS interaction prefix: `cl.x1` -> `cL.x1`, `cL1.x1` -> `cL.x1`.
            let bytes = p1.as_bytes();
            if matches!(bytes[0], b'c' | b'C')
                && let Some(canon_ts) = canonicalize_ts_ops(&p1[1..])
            {
                return format!("c{canon_ts}.{rest1}");
            }
            // Optional leading FV level digits and/or `b`/`n`/`o` flags + TS ops:
            // `l.x1` -> `L.x1`, `dl.x1` -> `LD.x1`, `0l.g` -> `0L.g`, `1bl1.g` -> `1bL.g`.
            let mut split_at = 0;
            while split_at < bytes.len() && bytes[split_at].is_ascii_digit() {
                split_at += 1;
            }
            while split_at < bytes.len()
                && matches!(bytes[split_at].to_ascii_lowercase(), b'b' | b'n' | b'o')
            {
                split_at += 1;
            }
            if let Some(canon_ts) = canonicalize_ts_ops(&p1[split_at..]) {
                return format!("{}{canon_ts}.{rest1}", &p1[..split_at]);
            }
            part.to_string()
        })
        .collect::<Vec<_>>()
        .join("#")
}

/// Whether two coefficient names agree once their time-series operators are canonical.
fn ts_name_equal(a: &str, b: &str) -> bool {
    a == b || normalize_ts_prefix(a) == normalize_ts_prefix(b)
}

fn coef_matches(pattern: &str, name: &str) -> bool {
    crate::commands::wildcard_match(pattern, name)
        || crate::commands::wildcard_match(&strip_fv_flags(pattern), &strip_fv_flags(name))
}

/// `using filename` split out of `rest` (filename unquoted).
fn split_using(main: &str) -> (String, Option<String>) {
    let Some(at) = using_pos(main) else {
        return (main.trim().to_string(), None);
    };
    let raw = main[at + 5..].trim();
    let file = if raw.starts_with('"') || raw.starts_with("`\"") {
        unquote_stata_string(raw).unwrap_or_else(|_| raw.trim_matches('"').to_string())
    } else {
        raw.to_string()
    };
    (main[..at].trim().to_string(), Some(file))
}

/// Byte offset of the `using` keyword in `main`.
fn using_pos(main: &str) -> Option<usize> {
    let lower = main.to_ascii_lowercase();
    let mut search = 0usize;
    while let Some(pos) = lower[search..].find("using") {
        let at = search + pos;
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = &main[at + 5..];
        let after_ok =
            after.is_empty() || after.starts_with(char::is_whitespace) || after.starts_with('"');
        if before_ok && after_ok {
            return Some(at);
        }
        search = at + 5;
    }
    None
}

/// [`split_using`] for `outreg2`: the target is the first (possibly quoted) token after
/// `using`, returned with the text after it (an `if`/`in` qualifier).
fn split_using_qualified(main: &str) -> (String, Option<(String, String)>) {
    let Some(at) = using_pos(main) else {
        return (main.trim().to_string(), None);
    };
    let raw = main[at + 5..].trim();
    let len = crate::commands::io::first_token_len(raw);
    let token = &raw[..len];
    let file = if token.starts_with('"') || token.starts_with("`\"") {
        unquote_stata_string(token).unwrap_or_else(|_| token.trim_matches('"').to_string())
    } else {
        token.to_string()
    };
    (
        main[..at].trim().to_string(),
        Some((file, raw[len..].trim().to_string())),
    )
}

// =============================================================================================
// outreg2
// =============================================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SubStat {
    Coef,
    Se,
    Tstat,
    Pval,
    Ci,
    CiLow,
    CiHigh,
    /// Explicit `stats(coef blank)`: emits an empty sub-row below each coefficient.
    Blank,
    /// `stats(coef)` with no sub-statistic: suppresses sub-rows below coefficients.
    None,
}

impl SubStat {
    /// The name that `stats()` and `asterisk()` have for it.
    fn name(self) -> &'static str {
        match self {
            Self::Coef => "coef",
            Self::Se => "se",
            Self::Tstat => "tstat",
            Self::Pval => "pval",
            Self::Ci => "ci",
            Self::CiLow => "ci_low",
            Self::CiHigh => "ci_high",
            Self::Blank => "blank",
            Self::None => "",
        }
    }

    /// The statistic that `stats()` calls `name`.
    fn named(name: &str) -> Option<Self> {
        let all = [
            Self::Coef,
            Self::Se,
            Self::Tstat,
            Self::Pval,
            Self::Ci,
            Self::CiLow,
            Self::CiHigh,
            Self::Blank,
        ];
        all.into_iter().find(|statistic| statistic.name() == name)
    }

    /// Its name in the note under a table, and above the columns of a `sideway` one.
    fn title(self, eform: bool) -> String {
        let same = matches!(self, Self::Tstat | Self::Pval | Self::Blank | Self::None);
        let form = if eform && !same { "Eform" } else { "" };
        format!("{}{form}", self.name())
    }
}

#[derive(Debug, Clone)]
struct Outreg2Opts {
    replace: bool,
    append: bool,
    tex: Option<Vec<String>>,
    excel: bool,
    word: bool,
    dta: bool,
    sig: i64,
    bdec: Option<usize>,
    sdec: Option<usize>,
    tdec: Option<usize>,
    pdec: Option<usize>,
    rdec: Option<usize>,
    adec: Option<usize>,
    /// `dec()` as such, which the ends of the interval in `stats()` go by.
    dec: Option<usize>,
    substat: SubStat,
    /// The `stats()` list, a row each. Its second statistic is `substat`.
    stats: Vec<SubStat>,
    /// True when `stats(...)` was explicitly supplied (vs bare `se`/`tstat`/`pval`/`ci`).
    explicit_stats: bool,
    /// What is wrong with the `stats()` list.
    stats_error: Option<SessionError>,
    symbol_error: Option<SessionError>,
    /// `sideway` / `sideways` / `side`: place sub-statistic beside coefficient in its own column.
    sideway: bool,
    /// Standalone `tstat` / `pval` / `ci` (as opposed to `stats(coef ...)` or `se`) suppresses
    /// the leading `<depvar>` header row on `outreg2, eform`.
    suppress_eform_depvar_row: bool,
    /// `nodepvar` / `nodepvars`: suppresses the leading `<depvar>` row on `outreg2, eform`.
    nodepvar: bool,
    paren: bool,
    bracket: bool,
    /// `ctitle()` items (one header row per comma item, the last on the `VARIABLES` row).
    ctitle: Option<Vec<String>>,
    /// `cttop()`: column-title rows above the `VARIABLES` header (one per comma item).
    cttop: Vec<String>,
    title: Option<String>,
    /// `(label, text, is_lone)` where `is_lone` is true for an odd trailing `addtext(Label)` item
    /// with no paired value (as opposed to an explicit empty-value pair `addtext(FE, "")`).
    addtext: Vec<(String, String, bool)>,
    /// `addstat()` as typed, unless empty.
    addstat: Option<String>,
    /// The values of `addstat()` and its rows as formatted for the column at hand
    /// (`format_addstat_rows`).
    addstat_values: Vec<AddstatValue>,
    addstat_rows: Vec<(String, String)>,
    /// `addstat()` was typed with a string in compound quotes.
    addstat_compound: bool,
    estats: Vec<String>,
    /// `e(all)`: `all` typed as a word of its own (a comma next to it makes it a plain name).
    estats_all: bool,
    /// `keep()`, `drop()` and `sortvar()` as typed, when they are not empty.
    keep_list: Option<ParsedOption>,
    drop_list: Option<ParsedOption>,
    sortvar_list: Option<ParsedOption>,
    /// Coefficient names that `keep()` selects.
    keep: Option<Vec<String>>,
    /// Coefficient names that `drop()` selects.
    drop: Vec<String>,
    /// Row names that `sortvar()` puts first.
    sortvar: Vec<String>,
    nocons: bool,
    noomitted: bool,
    noobs: bool,
    nor2: bool,
    noni: bool,
    adjr2: bool,
    label: bool,
    stars: bool,
    /// The words of `asterisk()`, unless it is absent or empty ([`Outreg2Opts::has_stars`]).
    asterisk: Option<Vec<String>>,
    notes: bool,
    alpha: Vec<f64>,
    /// Literal user-supplied `alpha()` text tokens (e.g. `"0.10"` preserves trailing zero).
    alpha_labels: Vec<String>,
    symbol: Vec<String>,
    /// `alpha()` and `symbol()` as typed, unless empty ([`resolve_outreg2_alpha`]).
    own_alpha: Option<String>,
    own_symbol: Option<String>,
    addnote: Vec<String>,
    level: f64,
    /// `sum(log)`, `sum(detail)`: a table of summary statistics instead of the active estimates.
    sum: bool,
    sum_detail: bool,
    /// `eform`: report exponentiated coefficients (`exp(b)`) and delta-method SEs (`exp(b)*se`).
    eform: bool,
    /// `onecol`: keep multi-equation estimates stacked in a single column.
    onecol: bool,
    /// The header rows and `Constant` of `sideway` follow `onecol` although the table does not.
    onecol_header: bool,
    /// `eqkeep()`: kept equation names (or `sum(log)` statistics in the order given).
    eqkeep: Option<Vec<String>>,
    /// `eqdrop()`: dropped equation names (or `sum(log)` statistics).
    eqdrop: Vec<String>,
    /// The lower-cased name of every option given.
    given: Vec<String>,
}

/// One `outreg2` variable row: `(name, label, cells)`, each cell `(coefficient, sub-statistic)`.
type VarRow = (String, String, Vec<(String, String)>);

/// The `outreg2` table as text cells: one column of `(coefficient, sub-statistic)` per model.
#[derive(Debug, Clone, Default)]
struct Table2 {
    title: Option<String>,
    labels: bool,
    /// Multi-equation `onecol` table with a leading `EQUATION` column before `VARIABLES`.
    equations: bool,
    /// Equation name for each row in `vars` (parallel to `vars`; empty when not in an equation).
    var_eqs: Vec<String>,
    ctitles: Vec<String>,
    /// Per column, its `cttop()` rows (top to bottom).
    cttops: Vec<Vec<String>>,
    /// `(name, label, cells)`; each cell is `(coef_line, substat_line)`.
    vars: Vec<VarRow>,
    /// `(label, cells)`.
    stats: Vec<(String, Vec<String>)>,
    notes: Vec<String>,
    /// Count of leading `notes` entries originating from lone / empty-value `addtext()` items on
    /// this call (used by [`Table2::append`] to merge/insert them ahead of footer notes).
    lone_addtext_count: usize,
    /// How many columns at the end a tab in an option made; they have no number.
    unnumbered: usize,
    /// Labels originating from explicit empty-value pairs `addtext(Label, "")` (as opposed to odd
    /// lone `addtext(Label)` items), which stay in place under `sideway` instead of dropping below
    /// valued rows.
    empty_pair_addtext: Vec<String>,
    /// A `sum(log)` table: one row per variable (no sub-statistic rows), no statistics or
    /// notes, and appends put the new table's variables first.
    summary: bool,
    /// Per-row flag indicating whether each variable row in `vars` emits a sub-statistic row
    /// below it (true if any contributing table gave that row a sub-row).
    var_has_sub: Vec<bool>,
}

/// Starts the names that [`Table2::hide_equations`] gives; no variable name holds it.
const HIDDEN_ROW: char = '\u{1}';

/// How many text lines the rows take.
fn line_count(rows: &[VarRow], subs: &[bool]) -> usize {
    let below = rows.iter().zip(subs).filter(|(_, sub)| **sub);
    let below = below.map(|((_, _, cells), _)| sub_rows(cells).len());
    rows.len() + below.sum::<usize>()
}

/// How many different variables have a row.
fn variable_count(rows: &[VarRow]) -> usize {
    let names = rows.iter().map(|row| row.0.as_str());
    let names: std::collections::HashSet<&str> = names.filter(|name| !name.is_empty()).collect();
    names.len()
}

/// One text line of the coefficient part of a table.
#[derive(Clone)]
struct CoefLine {
    name: String,
    label: String,
    cells: Vec<String>,
    /// The variable and whether the line counts as its sub-statistics when tables are merged.
    key: Option<(String, bool)>,
}

/// The lines of `rows`, those of a new result or of a table that exists.
///
/// Black-box Stata 19.5: an existing table is read back as text. A line without a name holds the
/// sub-statistics of the line above, and so does, wrongly, the second of two lines that name the
/// same variable; a nameless line after such a pair belongs to nothing.
fn coef_lines(rows: Vec<(VarRow, bool)>, is_new: bool) -> Vec<CoefLine> {
    let mut lines: Vec<CoefLine> = Vec::with_capacity(2 * rows.len());
    for ((name, label, cells), has_sub) in rows {
        let (coefs, subs): (Vec<String>, Vec<String>) = cells.into_iter().unzip();
        let above = lines.last().and_then(|line| line.key.clone());
        let key = match above {
            Some((above, false)) if !is_new && (name.is_empty() || name == above) => {
                Some((above, true))
            }
            _ => (!name.is_empty()).then(|| (name.clone(), false)),
        };
        let sub_key = match &key {
            Some((name, false)) => Some((name.clone(), true)),
            _ => None,
        };
        lines.push(CoefLine {
            name,
            label,
            cells: coefs,
            key,
        });
        if has_sub {
            lines.push(CoefLine {
                name: String::new(),
                label: String::new(),
                cells: subs,
                key: sub_key,
            });
        }
    }
    lines
}

/// Merge the coefficient lines of two tables, each padded to the full width, when a variable has
/// several rows in one of them (a multi-equation result in one column).
///
/// Black-box Stata 19.5: the k-th line of a key meets its k-th line on the other side, and the
/// side with fewer lines repeats its last one. The lines of `lead` come first, in its order; the
/// extra ones of `follow` join the last line of their key there.
fn merge_repeated_rows(lead: &[CoefLine], follow: &[CoefLine]) -> Vec<(VarRow, bool)> {
    let count = |lines: &[CoefLine], key: &(String, bool)| {
        let same = lines.iter().filter(|line| line.key.as_ref() == Some(key));
        same.count()
    };
    let mut lines: Vec<CoefLine> = Vec::with_capacity(lead.len() + follow.len());
    let mut used = vec![false; follow.len()];
    for (at, line) in lead.iter().enumerate() {
        let Some(key) = &line.key else {
            lines.push(line.clone());
            continue;
        };
        let is_last = count(&lead[at + 1..], key) == 0;
        let partners: Vec<usize> = (0..follow.len())
            .filter(|&i| follow[i].key.as_ref() == Some(key))
            .collect();
        let from = count(&lead[..at], key).min(partners.len().saturating_sub(1));
        let to = if is_last { partners.len() } else { from + 1 };
        for &i in partners.iter().take(to).skip(from) {
            let other = &follow[i];
            let pick = |a: &String, b: &String| if a.is_empty() { b } else { a }.clone();
            let cells = line.cells.iter().zip(&other.cells);
            lines.push(CoefLine {
                name: pick(&line.name, &other.name),
                label: pick(&line.label, &other.label),
                cells: cells.map(|(a, b)| pick(a, b)).collect(),
                key: line.key.clone(),
            });
            used[i] = true;
        }
        if partners.is_empty() {
            lines.push(line.clone());
        }
        // Sub-statistics that only `follow` has stay below their coefficient.
        let sub_key = (key.0.clone(), true);
        if is_last && !key.1 && count(lead, &sub_key) == 0 {
            for (i, other) in follow.iter().enumerate() {
                if other.key.as_ref() == Some(&sub_key) {
                    lines.push(other.clone());
                    used[i] = true;
                }
            }
        }
    }
    let new = follow.iter().zip(used).filter(|(_, used)| !used);
    lines.extend(new.map(|(line, _)| line.clone()));

    let mut rows: Vec<(VarRow, bool)> = Vec::with_capacity(lines.len());
    let mut open = false;
    for line in lines {
        if open
            && line.name.is_empty()
            && let Some(((_, _, cells), has_sub)) = rows.last_mut()
        {
            for (cell, sub) in cells.iter_mut().zip(line.cells) {
                cell.1 = sub;
            }
            *has_sub = true;
            open = false;
            continue;
        }
        open = !line.name.is_empty();
        let cells = line.cells.into_iter().map(|coef| (coef, String::new()));
        rows.push(((line.name, line.label, cells.collect()), false));
    }
    rows
}

impl Table2 {
    fn ncols(&self) -> usize {
        self.ctitles.len()
    }

    /// The `cttop()` header rows (data columns only): as many rows as the longest column list,
    /// each column's items bottom-aligned against the `VARIABLES` row.
    fn cttop_rows(&self) -> Vec<Vec<String>> {
        let nc = self.ncols();
        let k = self.cttops.iter().map(Vec::len).max().unwrap_or(0);
        (0..k)
            .map(|i| {
                (0..nc)
                    .map(|j| {
                        let items = self.cttops.get(j).map_or(&[][..], Vec::as_slice);
                        let pad = k - items.len();
                        if i >= pad {
                            items[i - pad].clone()
                        } else {
                            String::new()
                        }
                    })
                    .collect()
            })
            .collect()
    }

    fn title_rows(&self) -> impl Iterator<Item = &str> {
        self.title.iter().flat_map(|title| title.split('\n'))
    }

    /// Rows of cells exactly as written to the `.txt` file.
    fn rows(&self) -> Vec<Vec<String>> {
        let nc = self.ncols();
        let eq_col = usize::from(self.equations);
        let var_col = eq_col;
        let lead = eq_col + if self.labels { 2 } else { 1 };
        let width = lead + nc;
        let blank = || vec![String::new(); width];
        let mut rows = Vec::new();
        for line in self.title_rows() {
            let mut r = blank();
            r[var_col] = line.trim_start().to_string();
            rows.push(r);
        }
        let mut r = blank();
        for (j, number) in self.numbers().enumerate() {
            r[lead + j] = number;
        }
        rows.push(r);
        for cells in self.cttop_rows() {
            let mut r = blank();
            for (j, c) in cells.into_iter().enumerate() {
                r[lead + j] = c;
            }
            rows.push(r);
        }
        let mut r = blank();
        if self.equations {
            r[0] = "EQUATION".to_string();
        }
        r[var_col] = "VARIABLES".to_string();
        if self.labels {
            r[var_col + 1] = "LABELS".to_string();
        }
        for (j, t) in self.ctitles.iter().enumerate() {
            r[lead + j] = t.clone();
        }
        rows.push(r);
        rows.push(blank());
        let mut prev_eq: Option<&str> = None;
        for (idx, (name, label, cells)) in self.vars.iter().enumerate() {
            let mut top = blank();
            if self.equations {
                let eq = self.var_eqs.get(idx).map(String::as_str).unwrap_or("");
                if !eq.is_empty() && prev_eq != Some(eq) {
                    top[0] = eq.to_string();
                }
                prev_eq = if eq.is_empty() { None } else { Some(eq) };
            }
            top[var_col] = name.clone();
            if self.labels {
                top[var_col + 1] = label.clone();
            }
            for (j, (c, _)) in cells.iter().enumerate() {
                top[lead + j] = c.clone();
            }
            rows.push(top);
            if self.var_has_sub.get(idx).copied().unwrap_or(!self.summary) {
                for subs in sub_rows(cells) {
                    let mut bottom = blank();
                    bottom[lead..lead + subs.len()].clone_from_slice(&subs);
                    rows.push(bottom);
                }
            }
        }
        rows.push(blank());
        for (label, cells) in &self.stats {
            let mut r = blank();
            r[var_col] = label.clone();
            for (j, c) in cells.iter().enumerate() {
                r[lead + j] = c.clone();
            }
            rows.push(r);
        }
        for note in &self.notes {
            let mut r = blank();
            r[var_col] = note.clone();
            rows.push(r);
        }
        rows
    }

    /// The numbers above the columns.
    fn numbers(&self) -> impl Iterator<Item = String> {
        let nc = self.ncols();
        let numbered = nc - self.unnumbered.min(nc);
        (1..=nc).map(move |j| match j <= numbered {
            true => format!("({j})"),
            false => String::new(),
        })
    }

    /// Whether the table has several statistics below a coefficient, and rows that meet those of
    /// another table by more than the name of their variable.
    fn is_unmergeable(&self, other: &Self) -> bool {
        let long = |t: &Self| {
            let several = |(_, sub): &(String, String)| sub.contains('\n');
            let mut rows = t.vars.iter();
            rows.any(|(name, _, cells)| cells.iter().any(several) || t.equations && name.is_empty())
        };
        let plain = |t: &Self| !t.equations && variable_count(&t.vars) == t.vars.len();
        (long(self) || long(other)) && !(plain(self) && plain(other))
    }

    /// Put the tabs of the options back.
    fn unmark_tabs(&mut self) {
        let titles = self.title.iter_mut().chain(&mut self.ctitles);
        let notes = titles
            .chain(&mut self.notes)
            .chain(self.cttops.iter_mut().flatten());
        let stats = self.stats.iter_mut();
        let stats = stats.flat_map(|(label, cells)| std::iter::once(label).chain(cells));
        for text in notes.chain(stats) {
            *text = text.replace(TAB_MARK, "\t");
        }
        for (cell, sub) in self.vars.iter_mut().flat_map(|(_, _, cells)| cells) {
            *cell = cell.replace(TAB_MARK, "\t");
            *sub = sub.replace(TAB_MARK, "\t");
        }
    }

    /// The text of a table with tabs of the options in it, and whether Stata goes on with it.
    ///
    /// Black-box Stata 19.5: the file is read again, and a tab below the title starts another
    /// cell. Where that gives the table a column with nothing in it, the call stops with r(109)
    /// before it adds the title; else the other rows get the new columns too. `may_stop` is false
    /// for the tables that Stata finishes all the same; their tabs stay as they are.
    fn split_marked_tabs(&mut self, may_stop: bool) -> (String, bool) {
        let title = self.title.take();
        self.unmark_tabs();
        let mut body: Vec<String> = self.to_txt().lines().map(str::to_string).collect();
        let tabs = |line: &String| line.matches('\t').count();
        let width = body.first().map_or(0, tabs);
        let widest = body.iter().map(tabs).max().unwrap_or(0);
        let has_text = |at: usize| {
            let mut cells = body.iter().filter_map(|line| line.split('\t').nth(at));
            cells.any(|cell| !cell.is_empty())
        };
        let goes_on = (width + 1..=widest).all(has_text);
        if !goes_on && may_stop {
            return (body.join("\n") + "\n", false);
        }
        if goes_on && widest > width {
            for line in &mut body {
                line.push_str(&"\t".repeat(widest - tabs(line)));
            }
            if let Some(read) = Self::parse_txt(&body.join("\n")) {
                *self = read;
                self.unnumbered = widest - width;
            }
        }
        self.title = title;
        let text = self.to_txt().replace(TAB_MARK, "\t");
        self.unmark_tabs();
        (text, true)
    }

    fn to_txt(&self) -> String {
        let mut out = String::new();
        for row in self.rows() {
            out.push_str(&row.join("\t"));
            out.push('\n');
        }
        out
    }

    /// Re-read a table written by [`Table2::to_txt`] (for `append`).
    fn parse_txt(text: &str) -> Option<Self> {
        let rows: Vec<Vec<String>> = text
            .lines()
            .map(|l| l.split('\t').map(str::to_string).collect())
            .collect();
        let var_row = rows.iter().position(|r| {
            r.first().is_some_and(|c| c == "VARIABLES")
                || (r.first().is_some_and(|c| c == "EQUATION")
                    && r.get(1).is_some_and(|c| c == "VARIABLES"))
        })?;
        let is_blank = |r: &Vec<String>| r.iter().all(String::is_empty);
        if var_row == 0 || var_row + 1 >= rows.len() || !is_blank(&rows[var_row + 1]) {
            return None;
        }
        let equations = rows[var_row].first().is_some_and(|c| c == "EQUATION");
        let var_col = usize::from(equations);
        let labels = rows[var_row]
            .get(var_col + 1)
            .is_some_and(|c| c == "LABELS");
        let lead = var_col + if labels { 2 } else { 1 };
        let ctitles: Vec<String> = rows[var_row].iter().skip(lead).cloned().collect();
        let nc = ctitles.len();
        // The column-number row (`(1)` ...) follows the optional title; any rows between it
        // and `VARIABLES` are `cttop()` rows.
        let num_row = rows[..var_row]
            .iter()
            .position(|r| r.get(lead).is_some_and(|c| c == "(1)"))
            .unwrap_or(var_row - 1);
        let title_rows = rows[..num_row].iter();
        let title_rows = title_rows.map(|r| r.get(var_col).map_or("", String::as_str));
        let title = Some(title_rows.collect::<Vec<_>>().join("\n")).filter(|t| !t.is_empty());
        let cttop_count = var_row.saturating_sub(num_row + 1);
        let mut cttops: Vec<Vec<String>> = (0..nc)
            .map(|j| {
                let mut items: Vec<String> = rows[num_row + 1..var_row]
                    .iter()
                    .map(|r| r.get(lead + j).cloned().unwrap_or_default())
                    .collect();
                let leading = items.iter().take_while(|c| c.is_empty()).count();
                items.drain(..leading);
                items
            })
            .collect();
        if cttop_count > 0 && cttops.iter().all(Vec::is_empty) && !cttops.is_empty() {
            cttops[0] = vec![String::new(); cttop_count];
        }
        let cell = |r: &Vec<String>, j: usize| r.get(lead + j).cloned().unwrap_or_default();
        let var_start = var_row + 2;
        // Locate the terminating blank separator row between the variable block and the
        // statistics/notes footer. Any blank row after a non-blank note row belongs to
        // trailing empty `addnote("")` items; any blank row before a footer statistic belongs
        // inside the variable block or IS the separator itself.
        let is_substat_cell = |s: &str| {
            let t = s.trim();
            t.starts_with('(')
                || t.starts_with('[')
                || t == "."
                || t == "-"
                || t.contains(" - ")
                || t.parse::<f64>().is_ok()
        };
        let is_footer_stat_label = |s: &str| {
            matches!(s, "Observations" | "R-squared" | "Adjusted R-squared")
                || s.starts_with("Number of ")
        };
        let sep_row = match rows[var_start..]
            .iter()
            .rposition(|r| (0..nc).any(|j| !cell(r, j).is_empty()))
        {
            None => var_start + rows[var_start..].iter().position(&is_blank)?,
            Some(lv_rel) => {
                let lv = var_start + lv_rel;
                // First non-blank note row after `lv` (never a variable row); any blank rows at
                // or after `notes_cut` are trailing empty `addnote("")` items.
                let notes_cut = rows[lv + 1..]
                    .iter()
                    .position(|r| !is_blank(r))
                    .map_or(rows.len(), |rel| lv + 1 + rel);
                let prev_blank = rows[var_start..lv]
                    .iter()
                    .rposition(&is_blank)
                    .map(|rel| var_start + rel);
                // Several statistics below each coefficient, some of them blank, do not tell where
                // they end unless a footer follows: such a table is refused.
                let nameless = |row: &Vec<String>| row.get(var_col).is_none_or(String::is_empty);
                let last_below = rows.iter().rposition(|r| nameless(r) && !is_blank(r));
                let mut pairs = rows[..=last_below.unwrap_or(0)].windows(2).skip(var_start);
                if lv + 1 == notes_cut {
                    // No blank row between `lv` and the notes/EOF, so `lv` is a footer statistic
                    // and the separator is the last blank row strictly before `lv`.
                    prev_blank?
                } else if pairs.any(|pair| pair.iter().all(nameless)) {
                    return None;
                } else {
                    // `rows[lv + 1 .. notes_cut]` consists of 1+ blank rows. Decide whether
                    // `prev_blank` is the separator (with `nonotes addnote("")` blanks after `lv`)
                    // or an interior blank sub-row of a footerless (`noobs nor2`) table.
                    let prev_is_sep = prev_blank.is_some_and(|b| {
                        let b_after_cons = b > var_start
                            && (rows[b - 1].get(var_col).is_some_and(|c| c == "Constant")
                                || (b >= var_start + 2
                                    && rows[b - 1].get(var_col).is_none_or(String::is_empty)
                                    && rows[b - 2].get(var_col).is_some_and(|c| c == "Constant")));
                        let footer_starts_at_b = rows[b + 1]
                            .get(var_col)
                            .is_some_and(|c| is_footer_stat_label(c));
                        if b_after_cons || footer_starts_at_b {
                            return true;
                        }
                        let after_b_has_cons = rows[b + 1..=lv]
                            .iter()
                            .any(|r| r.get(var_col).is_some_and(|c| c == "Constant"));
                        if after_b_has_cons {
                            return false;
                        }
                        let lv_is_substat_row = lv > b + 1
                            && rows[lv].get(var_col).is_none_or(String::is_empty)
                            && !is_blank(&rows[lv - 1])
                            && (0..nc).all(|j| {
                                let c = cell(&rows[lv], j);
                                c.is_empty() || is_substat_cell(&c)
                            });
                        if lv_is_substat_row {
                            return false;
                        }
                        let trailing_blank_subrow = b > var_start
                            && !is_blank(&rows[b - 1])
                            && lv + 2 < notes_cut
                            && rows[lv].get(var_col).is_some_and(|c| !c.is_empty());
                        !trailing_blank_subrow
                    });
                    if prev_is_sep {
                        prev_blank?
                    } else {
                        // Footerless (`noobs nor2` / `sum(log)`): `lv` is inside the variable
                        // block. If `lv` is a top row with its own blank sub-row, `sep_row` is
                        // the second blank (`lv + 2`); otherwise it is `lv + 1`.
                        let lv_is_top = rows[lv].get(var_col).is_some_and(|c| !c.is_empty());
                        let prior_has_substat = rows[var_start..lv]
                            .iter()
                            .any(|r| !is_blank(r) && r.get(var_col).is_none_or(String::is_empty));
                        let prior_has_val = rows[var_start..lv]
                            .iter()
                            .any(|r| (0..nc).any(|j| !cell(r, j).is_empty()));
                        let lv_has_blank_sub = lv_is_top
                            && lv + 2 < notes_cut
                            && (prev_blank.is_some()
                                || prior_has_substat
                                || (!prior_has_val
                                    && (0..nc).any(|j| {
                                        cell(&rows[lv], j) == "-"
                                            && !matches!(
                                                ctitles.get(j).map(String::as_str),
                                                Some("coef" | "coefEform")
                                            )
                                    }))
                                || rows
                                    .get(notes_cut)
                                    .and_then(|r| r.get(var_col))
                                    .is_some_and(|c| c.contains("blank in ")));
                        if lv_has_blank_sub { lv + 2 } else { lv + 1 }
                    }
                }
            }
        };
        let mut i = var_start;
        let mut vars = Vec::new();
        let mut var_eqs = Vec::new();
        let mut var_has_sub = Vec::new();
        let mut cur_eq = String::new();
        // Rows without a name hold the statistics below a coefficient, except that a name with
        // several rows has a second coefficient there (`merge_repeated_rows`).
        let block = rows[var_start..sep_row.max(var_start)].iter();
        let named = block.filter_map(|row| row.get(var_col).filter(|name| !name.is_empty()));
        let named: Vec<&String> = named.collect();
        let distinct: std::collections::HashSet<_> = named.iter().collect();
        let most_below = if distinct.len() < named.len() {
            1
        } else {
            usize::MAX
        };
        while i < sep_row {
            let top = &rows[i];
            let below = rows[i + 1..sep_row.max(i + 1)]
                .iter()
                .take_while(|row| row.get(var_col).is_none_or(String::is_empty))
                .take(most_below);
            let bottom: Vec<&Vec<String>> = below.collect();
            let vname = top.get(var_col).cloned().unwrap_or_default();
            if equations {
                let eq_cell = top.first().map(String::as_str).unwrap_or("");
                if !eq_cell.is_empty() {
                    cur_eq = eq_cell.to_string();
                }
                var_eqs.push(cur_eq.clone());
            }
            let label = if labels {
                top.get(var_col + 1).cloned().unwrap_or_default()
            } else {
                String::new()
            };
            let cells = (0..nc)
                .map(|j| {
                    let subs: Vec<String> = bottom.iter().map(|row| cell(row, j)).collect();
                    (cell(top, j), subs.join("\n"))
                })
                .collect();
            vars.push((vname, label, cells));
            var_has_sub.push(!bottom.is_empty());
            i += 1 + bottom.len();
        }
        if sep_row >= rows.len() || !is_blank(&rows[sep_row]) {
            return None;
        }
        i = sep_row + 1;
        // Statistics rows run through the LAST row with any non-empty value cell so empty
        // interior rows (such as repeated lone `addtext()` entries promoted ahead of later
        // statistics) are preserved across repeated `append` cycles instead of truncating
        // subsequent statistic rows into `notes`.
        let last_valued = rows[i..]
            .iter()
            .rposition(|r| (0..nc).any(|j| !cell(r, j).is_empty()));
        let stats_end = match last_valued {
            Some(rel) => i + rel + 1,
            None => i,
        };
        let mut stats = Vec::new();
        while i < stats_end {
            let r = &rows[i];
            let values: Vec<String> = (0..nc).map(|j| cell(r, j)).collect();
            stats.push((r.get(var_col).cloned().unwrap_or_default(), values));
            i += 1;
        }
        // Note rows follow the statistics: text in the variable column only.
        let notes: Vec<String> = rows[i..]
            .iter()
            .filter_map(|r| r.get(var_col).filter(|c| !c.is_empty()).cloned())
            .collect();
        // Identify a `sum(log)` table positively by its summary-statistic column headers rather
        // than inferring it from an empty footer (regression tables with `noobs nonotes` also have
        // empty footers).
        let summary = !vars.is_empty()
            && var_has_sub.iter().all(|&h| !h)
            && stats.iter().all(|(l, _)| l.starts_with("Number of "))
            && nc >= 2
            && ctitles.iter().all(|c| SUMMARY_STATS.contains(&c.as_str()));
        Some(Self {
            title,
            labels,
            equations,
            var_eqs,
            ctitles,
            cttops,
            vars,
            stats,
            notes,
            lone_addtext_count: 0,
            unnumbered: 0,
            empty_pair_addtext: Vec::new(),
            summary,
            var_has_sub,
        })
    }

    /// Give the rows of equations names that match no other row, and return their equations and
    /// names for [`Self::show_equations`]. Black-box: once a result with one equation joins a
    /// `onecol` list, the results are merged like those of any table, the longer one first, and
    /// the rows of equations are rows that no later result has.
    fn hide_equations(&mut self) -> Vec<(String, String)> {
        let mut eqs = std::mem::take(&mut self.var_eqs);
        eqs.resize(self.vars.len(), String::new());
        self.equations = false;
        let names = self.vars.iter_mut().enumerate().map(|(at, row)| {
            let hidden = format!("{HIDDEN_ROW}{at}");
            std::mem::replace(&mut row.0, hidden)
        });
        eqs.into_iter().zip(names).collect()
    }

    /// Undo [`Self::hide_equations`]; the rows added since then belong to no equation.
    fn show_equations(&mut self, hidden: Vec<(String, String)>) {
        self.var_eqs = vec![String::new(); self.vars.len()];
        self.equations = true;
        for (row, eq) in self.vars.iter_mut().zip(&mut self.var_eqs) {
            let at = row.0.strip_prefix(HIDDEN_ROW).map(str::parse::<usize>);
            if let Some((own_eq, name)) = at.and_then(|at| hidden.get(at.ok()?)) {
                eq.clone_from(own_eq);
                row.0.clone_from(name);
            }
        }
    }

    /// Move the equation of each row into its name, `<equation>:<name>`, and return the equation
    /// and name that each of the new names stands for.
    fn qualify_names(&mut self) -> HashMap<String, (String, String)> {
        let mut eqs = std::mem::take(&mut self.var_eqs);
        eqs.resize(self.vars.len(), String::new());
        self.equations = false;
        let rows = self.vars.iter_mut().zip(eqs).map(|((name, _, _), eq)| {
            let qualified = match eq.as_str() {
                "" => name.clone(),
                eq => format!("{eq}:{name}"),
            };
            let name = std::mem::replace(name, qualified.clone());
            (qualified, (eq, name))
        });
        rows.collect()
    }

    /// Undo [`Self::qualify_names`]. Black-box: a list that ends with an error leaves the names
    /// `<equation>:<name>`, which a later `onecol` call splits once its own rows have joined.
    fn split_qualified_names(&mut self) {
        if self.equations || !self.vars.iter().any(|(name, _, _)| name.contains(':')) {
            return;
        }
        self.equations = true;
        let eqs = self.vars.iter_mut().map(|(name, _, _)| {
            let (eq, own) = name.split_once(':').unwrap_or(("", name));
            let (eq, own) = (eq.to_string(), own.to_string());
            *name = own;
            eq
        });
        self.var_eqs = eqs.collect();
    }

    /// Add the next result with equations to a `onecol` list of such results. Black-box: the two
    /// are merged like tables without equations whose rows have the names `<equation>:<name>`,
    /// the longer one first. The rows of the new result then get their equations back and those
    /// that only earlier results have go under `SINGLE`, by their full names. The `Constant` rows
    /// of the new result close the table.
    fn append_equations(&mut self, mut other: Table2) {
        let known = other.qualify_names();
        self.qualify_names();
        self.append(other, false);
        self.equations = true;
        let mut constants = Vec::new();
        let mut rows = Vec::new();
        let subs = std::mem::take(&mut self.var_has_sub);
        for (mut row, sub) in std::mem::take(&mut self.vars).into_iter().zip(subs) {
            let mut eq = String::new();
            if let Some((own_eq, name)) = known.get(&row.0) {
                eq.clone_from(own_eq);
                row.0.clone_from(name);
            }
            if eq.is_empty() {
                eq.push_str("SINGLE");
            }
            match row.0.as_str() {
                "Constant" => constants.push((row, eq, sub)),
                _ => rows.push((row, eq, sub)),
            }
        }
        self.var_eqs.clear();
        for (row, eq, sub) in rows.into_iter().chain(constants) {
            self.vars.push(row);
            self.var_eqs.push(eq);
            self.var_has_sub.push(sub);
        }
    }

    /// Put the rows named in `sortvar()` first. Black-box: once a result with one equation has
    /// joined a `onecol` list, only the rows without an equation are sorted (`unnamed_only`).
    ///
    /// The rows of the equations `known` stay together there, in their order. Black-box: others
    /// follow as they appear in the rows sorted over all of them, `together` only where a second
    /// column of the last result has met them.
    fn sort_rows(
        &mut self,
        sortvar: &[String],
        unnamed_only: bool,
        known: Option<&[String]>,
        together: bool,
    ) {
        if sortvar.is_empty() {
            return;
        }
        let mut eqs = std::mem::take(&mut self.var_eqs);
        eqs.resize(self.vars.len(), String::new());
        let mut subs = std::mem::take(&mut self.var_has_sub);
        subs.resize(self.vars.len(), !self.summary);
        // Nameless lines move with the row above them.
        let mut rows: Vec<Vec<(VarRow, String, bool)>> = Vec::with_capacity(self.vars.len());
        let vars = std::mem::take(&mut self.vars);
        for ((row, eq), sub) in vars.into_iter().zip(eqs).zip(subs) {
            match rows.last_mut() {
                Some(above) if row.0.is_empty() => above.push((row, eq, sub)),
                _ => rows.push(vec![(row, eq, sub)]),
            }
        }
        rows.sort_by_key(|lines| match (lines[0].0.0.as_str(), lines[0].1.as_str()) {
            ("Constant" | "_cons", _) if !self.equations && known.is_none() => usize::MAX,
            (_, eq) if unnamed_only && !eq.is_empty() => sortvar.len(),
            (name, _) => {
                let place = sortvar.iter().position(|target| target == name);
                place.unwrap_or(sortvar.len())
            }
        });
        if let Some(known) = known {
            let mut order = known.to_vec();
            order.extend(rows.iter().map(|lines| lines[0].1.clone()));
            let limit = if together { order.len() } else { known.len() };
            rows.sort_by_key(|lines| {
                let place = order.iter().position(|eq| *eq == lines[0].1);
                place.map(|place| place.min(limit))
            });
        }
        for (row, eq, sub) in rows.into_iter().flatten() {
            self.vars.push(row);
            self.var_eqs.push(eq);
            self.var_has_sub.push(sub);
        }
    }

    /// Take the columns after the first off a `sideway` result with rows that belong to no
    /// equation (`/athrho`). Black-box: the columns of such a result join a table one after the
    /// other, and these rows never meet, so each column brings its own.
    fn split_ancillary(&mut self) -> Vec<Table2> {
        if !self.equations || !self.var_eqs.iter().any(String::is_empty) {
            return Vec::new();
        }
        let column = |at: usize| Table2 {
            ctitles: vec![self.ctitles[at].clone()],
            cttops: self.cttops.get(at).cloned().into_iter().collect(),
            vars: (self.vars.iter())
                .map(|(name, label, cells)| (name.clone(), label.clone(), vec![cells[at].clone()]))
                .collect(),
            stats: Vec::new(),
            notes: Vec::new(),
            lone_addtext_count: 0,
            unnumbered: 0,
            empty_pair_addtext: Vec::new(),
            ..self.clone()
        };
        let later = (1..self.ncols()).map(column).collect();
        self.ctitles.truncate(1);
        self.cttops.truncate(1);
        for (_, _, cells) in &mut self.vars {
            cells.truncate(1);
        }
        for (_, cells) in &mut self.stats {
            cells.truncate(1);
        }
        later
    }

    /// Give rows without an equation that of the row above, as reading a table back does.
    fn fill_equations(&mut self) {
        let mut above = String::new();
        for eq in &mut self.var_eqs {
            match eq.as_str() {
                "" => eq.clone_from(&above),
                _ => above.clone_from(eq),
            }
        }
    }

    /// Bring the rows of each equation together, its `Constant` last.
    fn regroup_equations(&mut self) {
        let mut order: Vec<&str> = Vec::new();
        for eq in &self.var_eqs {
            if !order.contains(&eq.as_str()) {
                order.push(eq);
            }
        }
        let place = |at: usize| {
            let eq = order.iter().position(|eq| *eq == self.var_eqs[at]);
            (eq, self.vars[at].0 == "Constant")
        };
        let mut rows: Vec<usize> = (0..self.vars.len()).collect();
        rows.sort_by_key(|&at| place(at));
        self.vars = rows.iter().map(|&at| self.vars[at].clone()).collect();
        self.var_has_sub = rows.iter().map(|&at| self.var_has_sub[at]).collect();
        self.var_eqs = rows.iter().map(|&at| self.var_eqs[at].clone()).collect();
    }

    /// Add `other`'s columns to `self`. Estimation tables keep the existing row order (new
    /// variables enter before `Constant`, new statistics at the end); `sum(log)` tables list
    /// `other`'s variables first, in its order, then the remaining existing ones.
    fn append(&mut self, other: Table2, constant_last: bool) {
        let nc = self.ncols();
        let add = other.ncols();
        self.ctitles.extend(other.ctitles);
        self.cttops.resize(nc, Vec::new());
        self.cttops.extend(other.cttops);
        let empty = (String::new(), String::new());
        for (_, _, cells) in &mut self.vars {
            cells.resize(nc + add, empty.clone());
        }
        // Black-box row order: a `sum(log)` table, or a column with strictly more coefficient
        // rows (omitted `o.` rows and `Constant` included) than the table so far, puts its own
        // rows first and the earlier-only rows after them; otherwise the earlier order stays and
        // new rows go before `Constant`. `Constant` always closes a regression table.
        let prev_self_has_eq = self.equations;
        if other.equations {
            self.equations = true;
        }
        let self_has_eq = self.equations;
        let mut self_eqs = std::mem::take(&mut self.var_eqs);
        self_eqs.resize(self.vars.len(), String::new());
        let mut other_eqs = other.var_eqs;
        other_eqs.resize(other.vars.len(), String::new());
        let mut self_subs = std::mem::take(&mut self.var_has_sub);
        self_subs.resize(self.vars.len(), !self.summary);
        let mut other_subs = other.var_has_sub;
        other_subs.resize(other.vars.len(), !other.summary);
        if !prev_self_has_eq && other.equations && !other.summary {
            // Black-box SSC `outreg2, onecol`: appending a multi-equation model onto a
            // single-equation table labels empty equations `"SINGLE"` (both prior rows and
            // equationless `/` ancillary rows). Whichever table has strictly more lines leads
            // (a `sideway` result has one per row); non-Constant rows of the leading table come
            // first, then non-Constant rows of the trailing table, then leading Constant rows,
            // then trailing Constant rows.
            let norm_eq = |eq: String| {
                if eq.is_empty() {
                    "SINGLE".to_string()
                } else {
                    eq
                }
            };
            let lines = |subs: &[bool]| subs.len() + subs.iter().filter(|&&sub| sub).count();
            let other_leads = lines(&other_subs) > lines(&self_subs);
            let mut other_non_cons: Vec<(VarRow, String, bool)> = Vec::new();
            let mut other_cons: Vec<(VarRow, String, bool)> = Vec::new();
            for (((name, label, cells), eq), osub) in
                other.vars.into_iter().zip(other_eqs).zip(other_subs)
            {
                let mut padded = vec![empty.clone(); nc + add];
                for (j, cell) in cells.into_iter().take(add).enumerate() {
                    padded[nc + j] = cell;
                }
                let is_cons = name == "Constant" || name == "_cons";
                let entry = ((name, label, padded), norm_eq(eq), osub);
                if is_cons {
                    other_cons.push(entry);
                } else {
                    other_non_cons.push(entry);
                }
            }
            let mut self_non_cons: Vec<(VarRow, String, bool)> = Vec::new();
            let mut self_cons: Vec<(VarRow, String, bool)> = Vec::new();
            for ((row, eq), ssub) in std::mem::take(&mut self.vars)
                .into_iter()
                .zip(self_eqs)
                .zip(self_subs)
            {
                let is_cons = row.0 == "Constant" || row.0 == "_cons";
                let entry = (row, norm_eq(eq), ssub);
                if is_cons {
                    self_cons.push(entry);
                } else {
                    self_non_cons.push(entry);
                }
            }
            let (first_nc, second_nc, first_c, second_c) = if other_leads {
                (other_non_cons, self_non_cons, other_cons, self_cons)
            } else {
                (self_non_cons, other_non_cons, self_cons, other_cons)
            };
            let mut out_vars = Vec::new();
            let mut out_eqs = Vec::new();
            let mut out_subs = Vec::new();
            for (row, eq, sub) in first_nc
                .into_iter()
                .chain(second_nc)
                .chain(first_c)
                .chain(second_c)
            {
                out_vars.push(row);
                out_eqs.push(eq);
                out_subs.push(sub);
            }
            self.vars = out_vars;
            self.var_eqs = out_eqs;
            self.var_has_sub = out_subs;
        } else if prev_self_has_eq && !other.equations && !other.summary {
            // Black-box SSC `outreg2, onecol`: appending a single-equation model onto a
            // multi-equation table regroups existing rows contiguously by equation (moving
            // `Constant` to the end of each existing group), fills EVERY existing row across all
            // equations whose variable name matches, and appends unmatched variables under
            // `"SINGLE"` below them, even when a `"SINGLE"` group stands further up. When the new
            // model has more lines of its own than the table, the rows it fills lead each group in
            // its order.
            let own_lines = |rows: &[VarRow], subs: &[bool], theirs: &[VarRow]| -> usize {
                let own = rows.iter().zip(subs).filter(|((name, _, _), _)| {
                    theirs.iter().all(|(other_name, _, _)| other_name != name)
                });
                own.map(|(_, sub)| 1 + usize::from(*sub)).sum()
            };
            let new_leads = own_lines(&other.vars, &other_subs, &self.vars)
                > own_lines(&self.vars, &self_subs, &other.vars);
            let order: Vec<String> = match new_leads {
                true => other.vars.iter().map(|(name, _, _)| name.clone()).collect(),
                false => Vec::new(),
            };
            let norm_eq = |eq: String| {
                if eq.is_empty() {
                    "SINGLE".to_string()
                } else {
                    eq
                }
            };
            let mut eq_order: Vec<String> = Vec::new();
            let mut groups: std::collections::HashMap<String, Vec<(VarRow, bool)>> =
                std::collections::HashMap::new();
            for ((row, eq), ssub) in std::mem::take(&mut self.vars)
                .into_iter()
                .zip(self_eqs)
                .zip(self_subs)
            {
                let eq = norm_eq(eq);
                if !groups.contains_key(&eq) {
                    eq_order.push(eq.clone());
                }
                groups.entry(eq).or_default().push((row, ssub));
            }
            for rows in groups.values_mut() {
                rows.sort_by_key(|((name, _, _), _)| {
                    let place = order.iter().position(|led| led == name);
                    (name == "Constant", place.unwrap_or(order.len()))
                });
            }
            let mut unmatched: Vec<(VarRow, bool)> = Vec::new();
            for ((name, label, cells), osub) in other.vars.into_iter().zip(other_subs) {
                let mut matched_any = false;
                for eq in &eq_order {
                    if let Some(rows) = groups.get_mut(eq) {
                        for (row, ssub) in rows.iter_mut() {
                            if row.0 == name {
                                matched_any = true;
                                *ssub = *ssub || osub;
                                if row.1.is_empty() && !label.is_empty() {
                                    row.1 = label.clone();
                                }
                                for (j, cell) in cells.iter().take(add).enumerate() {
                                    row.2[nc + j] = cell.clone();
                                }
                            }
                        }
                    }
                }
                if !matched_any {
                    let mut padded = vec![empty.clone(); nc + add];
                    for (j, cell) in cells.into_iter().take(add).enumerate() {
                        padded[nc + j] = cell;
                    }
                    unmatched.push(((name, label, padded), osub));
                }
            }
            let mut out_vars = Vec::new();
            let mut out_eqs = Vec::new();
            let mut out_subs = Vec::new();
            for eq in eq_order {
                for (row, sub) in groups.remove(&eq).unwrap_or_default() {
                    out_vars.push(row);
                    out_eqs.push(eq.clone());
                    out_subs.push(sub);
                }
            }
            for (row, sub) in unmatched {
                out_vars.push(row);
                out_eqs.push("SINGLE".to_string());
                out_subs.push(sub);
            }
            self.vars = out_vars;
            self.var_eqs = out_eqs;
            self.var_has_sub = out_subs;
        } else if self_has_eq && !other.summary {
            // Black-box SSC `outreg2, onecol`: merge rows independently within each equation
            // group, keeping equation blocks contiguous (existing equations first, then new
            // equations; incoming equationless `/` rows stay distinct from prior `"SINGLE"` rows
            // and render as `"SINGLE"` at the end) and placing `Constant` last within each group.
            // The rows of the side with more lines of its own come first in every group.
            type Rows<'a> = Vec<((&'a str, &'a str), bool)>;
            let own_lines = |rows: &Rows, theirs: &Rows| -> usize {
                let met = |key: (&str, &str)| theirs.iter().any(|(other, _)| *other == key);
                let own = rows.iter().filter(|(key, _)| !met(*key));
                own.map(|(_, sub)| 1 + usize::from(*sub)).sum()
            };
            let new_leads = {
                let mine: Rows = (self.vars.iter().zip(&self_eqs).zip(&self_subs))
                    .map(|((row, eq), sub)| {
                        let eq = if eq.is_empty() { "SINGLE" } else { eq.as_str() };
                        ((eq, row.0.as_str()), *sub)
                    })
                    .collect();
                let new: Rows = (other.vars.iter().zip(&other_eqs).zip(&other_subs))
                    .map(|((row, eq), sub)| ((eq.as_str(), row.0.as_str()), *sub))
                    .collect();
                own_lines(&new, &mine) > own_lines(&mine, &new)
            };
            let mut eq_order: Vec<String> = Vec::new();
            let mut self_groups: std::collections::HashMap<String, Vec<(VarRow, bool)>> =
                std::collections::HashMap::new();
            for ((row, eq), ssub) in std::mem::take(&mut self.vars)
                .into_iter()
                .zip(self_eqs)
                .zip(self_subs)
            {
                let eq = if eq.is_empty() {
                    "SINGLE".to_string()
                } else {
                    eq
                };
                if !self_groups.contains_key(&eq) {
                    eq_order.push(eq.clone());
                }
                self_groups.entry(eq).or_default().push((row, ssub));
            }
            let mut other_groups: std::collections::HashMap<String, Vec<(VarRow, bool)>> =
                std::collections::HashMap::new();
            for ((row, eq), osub) in other.vars.into_iter().zip(other_eqs).zip(other_subs) {
                if !self_groups.contains_key(&eq) && !other_groups.contains_key(&eq) {
                    eq_order.push(eq.clone());
                }
                other_groups.entry(eq).or_default().push((row, osub));
            }
            let mut out_vars = Vec::new();
            let mut out_eqs = Vec::new();
            let mut out_subs = Vec::new();
            for eq in eq_order {
                let mut s_rows = self_groups.remove(&eq).unwrap_or_default();
                let o_rows = other_groups.remove(&eq).unwrap_or_default();
                let mut merged: Vec<(VarRow, bool)> = if o_rows.is_empty() {
                    s_rows
                } else if s_rows.is_empty() {
                    o_rows
                        .into_iter()
                        .map(|((name, label, cells), osub)| {
                            let mut padded = vec![empty.clone(); nc + add];
                            for (j, cell) in cells.into_iter().take(add).enumerate() {
                                padded[nc + j] = cell;
                            }
                            ((name, label, padded), osub)
                        })
                        .collect()
                } else if new_leads {
                    let mut group = Vec::with_capacity(o_rows.len() + s_rows.len());
                    for ((name, label, cells), osub) in o_rows {
                        let (mut row, sub) =
                            match s_rows.iter().position(|((n, _, _), _)| *n == name) {
                                Some(at) => {
                                    let (mut r, ssub) = s_rows.remove(at);
                                    if !label.is_empty() {
                                        r.1 = label;
                                    }
                                    (r, ssub || osub)
                                }
                                None => ((name, label, vec![empty.clone(); nc + add]), osub),
                            };
                        for (j, cell) in cells.into_iter().take(add).enumerate() {
                            row.2[nc + j] = cell;
                        }
                        group.push((row, sub));
                    }
                    group.extend(s_rows);
                    group
                } else {
                    for ((name, label, cells), osub) in o_rows {
                        // Rows of an unnamed block, read back as part of the equation above it,
                        // repeat the names there; each takes the new values.
                        for (row, _) in s_rows.iter_mut().filter(|(row, _)| row.0 == name) {
                            for (j, cell) in cells.iter().take(add).enumerate() {
                                row.2[nc + j] = cell.clone();
                            }
                        }
                        let index = match s_rows.iter().position(|((n, _, _), _)| *n == name) {
                            Some(at) => {
                                s_rows[at].1 = s_rows[at].1 || osub;
                                if s_rows[at].0.1.is_empty() && !label.is_empty() {
                                    s_rows[at].0.1 = label;
                                }
                                at
                            }
                            None => {
                                s_rows.push(((name, label, vec![empty.clone(); nc + add]), osub));
                                s_rows.len() - 1
                            }
                        };
                        for (j, cell) in cells.into_iter().take(add).enumerate() {
                            s_rows[index].0.2[nc + j] = cell;
                        }
                    }
                    s_rows
                };
                merged.sort_by_key(|((name, _, _), _)| name == "Constant");
                let out_eq = if eq.is_empty() {
                    "SINGLE".to_string()
                } else {
                    eq
                };
                for (row, sub) in merged {
                    out_vars.push(row);
                    out_eqs.push(out_eq.clone());
                    out_subs.push(sub);
                }
            }
            self.vars = out_vars;
            self.var_eqs = out_eqs;
            self.var_has_sub = out_subs;
        } else if !other.summary
            && (variable_count(&self.vars) < self.vars.len()
                || variable_count(&other.vars) < other.vars.len())
        {
            // Black-box: the columns of a `sideway` result are merged one after the other.
            for col in 0..add {
                let mine = std::mem::take(&mut self.vars);
                let mine = coef_lines(mine.into_iter().zip(self_subs).collect(), false);
                let theirs = other.vars.iter().map(|(name, label, cells)| {
                    let mut padded = vec![empty.clone(); nc + add];
                    padded[nc + col].clone_from(&cells[col]);
                    (name.clone(), label.clone(), padded)
                });
                let theirs = coef_lines(theirs.zip(other_subs.iter().copied()).collect(), true);
                // Black-box: the table with more lines once the two are merged leads, and as a
                // line that meets one of the other table counts for both, that is the one with
                // more lines of its own.
                let own = |lines: &[CoefLine], other: &[CoefLine]| {
                    let met = |line: &CoefLine| other.iter().any(|o| o.key == line.key);
                    let own = lines.iter().filter(|line| line.key.is_none() || !met(line));
                    own.count()
                };
                let mut merged = if own(&theirs, &mine) > own(&mine, &theirs) {
                    merge_repeated_rows(&theirs, &mine)
                } else {
                    merge_repeated_rows(&mine, &theirs)
                };
                if constant_last {
                    // The nameless sub-statistic lines stay with their variable.
                    let mut constants = Vec::new();
                    let mut in_constant = false;
                    merged.retain(|row| {
                        in_constant = row.0.0 == "Constant" || (in_constant && row.0.0.is_empty());
                        if in_constant {
                            constants.push(row.clone());
                        }
                        !in_constant
                    });
                    merged.append(&mut constants);
                }
                (self.vars, self_subs) = merged.into_iter().unzip();
            }
            self.var_eqs = vec![String::new(); self.vars.len()];
            self.var_has_sub = self_subs;
        } else if other.summary
            || line_count(&other.vars, &other_subs) > line_count(&self.vars, &self_subs)
        {
            let mut rest = std::mem::take(&mut self.vars);
            let mut rest_eqs = self_eqs;
            let mut rest_subs = self_subs;
            let mut out_eqs = Vec::with_capacity(other.vars.len() + rest.len());
            let mut out_subs = Vec::with_capacity(other.vars.len() + rest.len());
            for (((name, label, cells), oeq), osub) in
                other.vars.into_iter().zip(other_eqs).zip(other_subs)
            {
                let pos = rest.iter().enumerate().position(|(idx, (n, _, _))| {
                    *n == name && (!self_has_eq || rest_eqs[idx] == oeq)
                });
                let (mut row, req, rsub) = match pos {
                    Some(at) => {
                        let mut row = rest.remove(at);
                        let req = rest_eqs.remove(at);
                        let ssub = rest_subs.remove(at);
                        if !label.is_empty() {
                            row.1 = label;
                        }
                        (row, req, ssub || osub)
                    }
                    None => ((name, label, vec![empty.clone(); nc + add]), oeq, osub),
                };
                for (j, cell) in cells.into_iter().take(add).enumerate() {
                    row.2[nc + j] = cell;
                }
                self.vars.push(row);
                out_eqs.push(req);
                out_subs.push(rsub);
            }
            self.vars.extend(rest);
            out_eqs.extend(rest_eqs);
            out_subs.extend(rest_subs);
            if other.summary {
                self.summary = true;
            } else if constant_last
                && !self_has_eq
                && let Some(at) = self.vars.iter().position(|(n, _, _)| n == "Constant")
            {
                let constant = self.vars.remove(at);
                let ceq = out_eqs.remove(at);
                let csub = out_subs.remove(at);
                self.vars.push(constant);
                out_eqs.push(ceq);
                out_subs.push(csub);
            }
            self.var_eqs = out_eqs;
            self.var_has_sub = out_subs;
        } else {
            for (((name, label, cells), oeq), osub) in
                other.vars.into_iter().zip(other_eqs).zip(other_subs)
            {
                let index = match self.vars.iter().enumerate().position(|(idx, (n, _, _))| {
                    *n == name && (!self_has_eq || self_eqs[idx] == oeq)
                }) {
                    Some(at) => {
                        self_subs[at] = self_subs[at] || osub;
                        at
                    }
                    None => {
                        let pos = if self_has_eq || !constant_last {
                            self.vars.len()
                        } else {
                            self.vars
                                .iter()
                                .position(|(n, _, _)| n == "Constant")
                                .unwrap_or(self.vars.len())
                        };
                        self.vars
                            .insert(pos, (name, label, vec![empty.clone(); nc + add]));
                        self_eqs.insert(pos, oeq);
                        self_subs.insert(pos, osub);
                        pos
                    }
                };
                for (j, cell) in cells.into_iter().take(add).enumerate() {
                    self.vars[index].2[nc + j] = cell;
                }
            }
            self.var_eqs = self_eqs;
            self.var_has_sub = self_subs;
        }
        for (_, cells) in &mut self.stats {
            cells.resize(nc + add, String::new());
        }
        let other_lone: Vec<String> = other
            .notes
            .iter()
            .take(other.lone_addtext_count.min(other.notes.len()))
            .cloned()
            .collect();
        let mut row_preexisting: Vec<bool> = vec![true; self.stats.len()];
        // Existing lone `addtext()` rows in `self.notes` that also appear as lone `addtext()` on
        // `other` are promoted into `self.stats` as pre-existing rows before merging.
        for lone in &other_lone {
            if !self.stats.iter().any(|(l, _)| l == lone)
                && let Some(pos) = self.notes.iter().position(|n| n == lone)
            {
                let label = self.notes.remove(pos);
                self.stats.push((label, vec![String::new(); nc + add]));
                row_preexisting.push(true);
            }
        }
        let mut other_stat_rows: Vec<(String, Vec<String>)> = other.stats;
        for lone in &other_lone {
            if !other_stat_rows.iter().any(|(l, _)| l == lone) {
                other_stat_rows.push((lone.clone(), vec![String::new(); add]));
            }
        }
        let other_stat_order: Vec<String> =
            other_stat_rows.iter().map(|(l, _)| l.clone()).collect();
        let other_has_r2 = other_stat_order.iter().any(|l| l == "R-squared");
        let mut other_label_counts: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for (l, _) in &other_stat_rows {
            *other_label_counts.entry(l.clone()).or_insert(0) += 1;
        }
        let mut preexisting_indices: std::collections::HashMap<String, Vec<usize>> =
            std::collections::HashMap::new();
        for (idx, (l, _)) in self.stats.iter().enumerate() {
            preexisting_indices.entry(l.clone()).or_default().push(idx);
        }
        let mut seen_other_occ: std::collections::HashMap<String, usize> =
            std::collections::HashMap::new();
        for (label, cells) in other_stat_rows {
            let occ = {
                let entry = seen_other_occ.entry(label.clone()).or_insert(0);
                let cur = *entry;
                *entry += 1;
                cur
            };
            let existing = preexisting_indices.get(&label).map(Vec::as_slice);
            let other_total = other_label_counts.get(&label).copied().unwrap_or(1);
            if let Some(indices) = existing
                && !indices.is_empty()
            {
                if other_total == 1 {
                    for &idx in indices {
                        for (j, value) in cells.iter().take(add).enumerate() {
                            self.stats[idx].1[nc + j] = value.clone();
                        }
                    }
                    continue;
                } else if let Some(&idx) = indices.get(occ) {
                    for (j, value) in cells.into_iter().take(add).enumerate() {
                        self.stats[idx].1[nc + j] = value;
                    }
                    continue;
                }
            }
            let promoted = if occ == 0
                && let Some(pos) = self.notes.iter().position(|n| n == &label)
            {
                self.notes.remove(pos);
                true
            } else {
                false
            };
            let mut new_cells = vec![String::new(); nc + add];
            for (j, value) in cells.into_iter().take(add).enumerate() {
                new_cells[nc + j] = value;
            }
            self.stats.push((label, new_cells));
            row_preexisting.push(promoted);
        }
        // Black-box SSC `outreg2` `Table2::append` statistics ordering:
        // 1. Leading blank-label stat rows (e.g. `addstat("", 1)`) stay at the top.
        // 2. All rows labelled `Observations` move together immediately after leading blank rows.
        // 3. When `other` supplies `R-squared` and `add == 1 || nc == 1`, `R-squared` moves
        //    immediately after `Observations`.
        // 4. Remaining rows split into:
        //    - Bucket A (non-empty in `self`'s pre-append cols `0..nc.min(2)`), preserving
        //      relative order (with `R-squared` moved ahead of `Number of <ivar>` when both
        //      are in Bucket A).
        //    - Bucket B (empty in `0..nc.min(2)`), ordered as:
        //      (a) `R-squared` supplied by `other` (new or shared, when not fast-tracked),
        //      (b) shared rows (pre-existing and also supplied by `other`) in the table's order,
        //      (c) new-only rows in `other`'s order (including new lone `addtext()` rows),
        //      (d) old-only rows in the table's existing order.
        // 5. Trailing all-empty non-blank-label rows (lone `addtext()`) demote to the front of
        //    `self.notes` so footer rendering matches Stata 19.5 across `.txt`/`.tex`/`.rtf`.
        let hoist_base = self
            .stats
            .iter()
            .take_while(|(l, _)| l.trim().is_empty())
            .count();
        let mut head: Vec<(String, Vec<String>)> = self.stats.drain(..hoist_base).collect();
        let rest_pre: Vec<bool> = row_preexisting.drain(hoist_base..).collect();
        let rest = std::mem::take(&mut self.stats);
        let mut obs_rows: Vec<(String, Vec<String>)> = Vec::new();
        let mut r2_fast_rows: Vec<(String, Vec<String>)> = Vec::new();
        let mut bucket_a: Vec<(String, Vec<String>)> = Vec::new();
        let mut bucket_b_other_r2: Vec<(String, Vec<String>)> = Vec::new();
        let mut bucket_b_shared: Vec<(String, Vec<String>)> = Vec::new();
        let mut bucket_b_new: Vec<(usize, (String, Vec<String>))> = Vec::new();
        let mut bucket_b_old: Vec<(String, Vec<String>)> = Vec::new();
        let fast_track_r2 = other_has_r2 && (add == 1 || nc == 1);
        let bucket_a_cols = nc.min(2);
        for ep in other.empty_pair_addtext {
            if !self.empty_pair_addtext.iter().any(|x| x == &ep) {
                self.empty_pair_addtext.push(ep);
            }
        }
        for (row, is_preexisting) in rest.into_iter().zip(rest_pre.into_iter()) {
            if row.0 == "Observations" {
                obs_rows.push(row);
            } else if fast_track_r2 && row.0 == "R-squared" {
                r2_fast_rows.push(row);
            } else if row.1.iter().take(bucket_a_cols).any(|c| !c.is_empty()) {
                bucket_a.push(row);
            } else {
                let other_pos = other_stat_order.iter().position(|l| l == &row.0);
                if other_pos.is_some() && row.0 == "R-squared" {
                    bucket_b_other_r2.push(row);
                } else if is_preexisting && other_pos.is_some() {
                    bucket_b_shared.push(row);
                } else if !is_preexisting {
                    bucket_b_new.push((other_pos.unwrap_or(usize::MAX), row));
                } else {
                    bucket_b_old.push(row);
                }
            }
        }
        if let Some(num_pos) = bucket_a
            .iter()
            .position(|(l, _)| l.starts_with("Number of "))
            && let Some(r2_pos) = bucket_a.iter().position(|(l, _)| l == "R-squared")
            && num_pos < r2_pos
        {
            let r2_row = bucket_a.remove(r2_pos);
            bucket_a.insert(num_pos, r2_row);
        }
        bucket_b_new.sort_by_key(|(opos, _)| *opos);
        let fixed_prefix_len = head.len() + obs_rows.len() + r2_fast_rows.len();
        head.extend(obs_rows);
        head.extend(r2_fast_rows);
        head.extend(bucket_a);
        head.extend(bucket_b_other_r2);
        head.extend(bucket_b_shared);
        head.extend(bucket_b_new.into_iter().map(|(_, r)| r));
        head.extend(bucket_b_old);
        // Black-box SSC `outreg2`: appending a multi-column (`sideway`) model onto a 1-column
        // table executes one internal append per column. Pass 1 above appends column 1 under the
        // 1-column rule (`bucket_a_cols = 1`); Pass 2 below re-partitions the post-prefix rows
        // under the 2-column rule (`bucket_a_cols = 2`) as the empty `se` column is appended.
        if nc == 1 && add >= 2 && !other.summary && fixed_prefix_len < head.len() {
            let tail: Vec<(String, Vec<String>)> = head.drain(fixed_prefix_len..).collect();
            let mut pass2_a: Vec<(String, Vec<String>)> = Vec::new();
            let mut pass2_b: Vec<(String, Vec<String>)> = Vec::new();
            for row in tail {
                if row.1.iter().take(2).any(|c| !c.is_empty())
                    || self.empty_pair_addtext.iter().any(|p| p == &row.0)
                {
                    pass2_a.push(row);
                } else {
                    pass2_b.push(row);
                }
            }
            if let Some(num_pos) = pass2_a
                .iter()
                .position(|(l, _)| l.starts_with("Number of "))
                && let Some(r2_pos) = pass2_a.iter().position(|(l, _)| l == "R-squared")
                && num_pos < r2_pos
            {
                let r2_row = pass2_a.remove(r2_pos);
                pass2_a.insert(num_pos, r2_row);
            }
            head.extend(pass2_a);
            head.extend(pass2_b);
        }
        let mut demoted_lones: Vec<String> = Vec::new();
        while head.last().is_some_and(|(l, cells)| {
            !l.is_empty()
                && cells.iter().all(String::is_empty)
                && !self.empty_pair_addtext.iter().any(|p| p == l)
        }) {
            if let Some((l, _)) = head.pop() {
                demoted_lones.push(l);
            }
        }
        for lone in demoted_lones {
            if !self.notes.iter().any(|n| n == &lone) {
                self.notes.insert(0, lone);
            }
        }
        self.stats = head;
        if other.title.is_some() {
            self.title = other.title;
        }
        // Black-box: appended tables always keep the first table's notes (even when the first
        // table was `sum(log)` or a `nonotes` regression), while the `LABELS` column follows the
        // latest call's `label` (`relabel` updates regression rows; summary rows keep theirs).
        self.labels = other.labels;
    }

    /// Recompute every coefficient row's `LABELS` cell from the current dataset (an appended
    /// `label` call labels the earlier columns' rows too).
    fn relabel(&mut self, session: &StataSession) {
        for (name, label, _) in &mut self.vars {
            *label = row_label(session, name);
        }
    }

    fn to_tex(&self, opts: &[String], globals: &BTreeMap<String, String>) -> String {
        let has_prefix = |full: &str, min_len: usize| {
            opts.iter().any(|o| {
                let l = o.to_ascii_lowercase();
                l.len() >= min_len && full.starts_with(&l)
            })
        };
        let frag = has_prefix("fragment", 2);
        let pretty = has_prefix("pretty", 2);
        let landscape = has_prefix("landscape", 1);
        let nc = self.ncols();
        let eq_extra = usize::from(self.equations);
        let total_cols = nc + 1 + eq_extra;
        let mut out = String::new();
        if !frag {
            if landscape {
                out.push_str("\\documentclass[landscape]{article}\n");
                out.push_str(
                    "\\setlength{\\pdfpagewidth}{11in} \\setlength{\\pdfpageheight}{8.5in}\n",
                );
            } else {
                out.push_str("\\documentclass[]{article}\n");
                out.push_str(
                    "\\setlength{\\pdfpagewidth}{8.5in} \\setlength{\\pdfpageheight}{11in}\n",
                );
            }
            out.push_str("\\begin{document}\n");
        }
        if pretty {
            out.push_str("\\begin{center}\n");
        }
        out.push_str(&format!(
            "\\begin{{tabular}}{{l{}}}",
            "c".repeat(nc + eq_extra)
        ));
        let mut title_rows = self.title_rows().peekable();
        if title_rows.peek().is_some() {
            out.push('\n');
        }
        while let Some(line) = title_rows.next() {
            // Black-box: the title of a table with equations is not escaped.
            let mut title = match self.equations {
                true => line.to_string(),
                false => outreg2_tex_escape(line),
            };
            if pretty {
                title = format!("\\begin{{large}}{title}\\end{{large}}");
            }
            out.push_str(&format!(
                "\\multicolumn{{{total_cols}}}{{c}}{{{title}}} \\\\"
            ));
            if title_rows.peek().is_some() {
                out.push('\n');
            }
        }
        out.push_str(" \\hline\n");
        let line = |first: &str, cells: &[String]| -> String {
            let mut s = first.to_string();
            for c in cells {
                s.push_str(" & ");
                s.push_str(c);
            }
            s.push_str(" \\\\");
            s
        };
        let mut nums: Vec<String> = Vec::with_capacity(nc + eq_extra);
        if self.equations {
            nums.push(String::new());
        }
        nums.extend(self.numbers());
        out.push_str(&line("", &nums));
        out.push('\n');
        for cells in self.cttop_rows() {
            let mut escaped: Vec<String> = Vec::with_capacity(nc + eq_extra);
            if self.equations {
                escaped.push(String::new());
            }
            escaped.extend(cells.iter().map(|c| outreg2_tex_escape(c)));
            out.push_str(&line("", &escaped));
            out.push('\n');
        }
        let mut head = if self.equations {
            let mut cols = vec!["VARIABLES".to_string()];
            cols.extend(self.ctitles.iter().map(|c| outreg2_tex_escape(c)));
            line("EQUATION", &cols)
        } else {
            let escaped_ctitles: Vec<String> =
                self.ctitles.iter().map(|c| outreg2_tex_escape(c)).collect();
            line("VARIABLES", &escaped_ctitles)
        };
        head.push_str(" \\hline");
        out.push_str(&head);
        out.push('\n');
        // Body rows: (first cell, cells, is_substat).
        // Black-box Stata 19.5 `outreg2`: emit the secondary stat row for every variable whenever
        // the table has secondary rows (including collinear/omitted rows whose own SE is empty);
        // omit secondary rows only when the whole table has none (`nose` or `sum(log)`).
        let has_substat_rows = self
            .vars
            .iter()
            .any(|(_, _, cells)| cells.iter().any(|c| !c.1.is_empty()));
        let mut body: Vec<(String, Vec<String>, bool)> = Vec::new();
        body.push((String::new(), vec![String::new(); nc + eq_extra], true));
        let mut prev_eq: Option<&str> = None;
        for (idx, (name, label, cells)) in self.vars.iter().enumerate() {
            let row_has_sub = self
                .var_has_sub
                .get(idx)
                .copied()
                .unwrap_or(has_substat_rows);
            let var_text = if self.labels && !label.is_empty() {
                label
            } else {
                name
            };
            let var_text = match self.equations {
                true => outreg2_tex_escape_stat_cell(var_text),
                false => outreg2_tex_escape(var_text),
            };
            if self.equations {
                let eq = self.var_eqs.get(idx).map(String::as_str).unwrap_or("");
                let eq_first = if !eq.is_empty() && prev_eq != Some(eq) {
                    outreg2_tex_escape(eq)
                } else {
                    String::new()
                };
                prev_eq = if eq.is_empty() { None } else { Some(eq) };
                let mut row_cells = Vec::with_capacity(nc + 1);
                row_cells.push(var_text);
                row_cells.extend(cells.iter().map(|c| outreg2_tex_escape_stat_cell(&c.0)));
                body.push((eq_first, row_cells, false));
            } else {
                let coefs = cells.iter().map(|c| outreg2_tex_escape_stat_cell(&c.0));
                body.push((var_text, coefs.collect(), false));
            }
            for subs in sub_rows(cells).iter().filter(|_| row_has_sub) {
                let mut row = vec![String::new(); eq_extra];
                row.extend(subs.iter().map(|sub| outreg2_tex_escape_stat_cell(sub)));
                body.push((String::new(), row, true));
            }
        }
        body.push((String::new(), vec![String::new(); nc + eq_extra], true));
        // Black-box: `pretty` takes every row without a first cell for a row of standard errors,
        // which in a table with equations are all but the first of each.
        for row in &mut body {
            row.2 = row.0.is_empty();
        }
        let n_body = body.len();
        let n_stats = self.stats.len();
        for (idx, (first, cells, sub)) in body.iter().enumerate() {
            let next_is_sub = body.get(idx + 1).is_none_or(|b| b.2);
            if pretty && *sub {
                let wrapped: Vec<String> = cells
                    .iter()
                    .map(|c| format!("\\begin{{footnotesize}}{c}\\end{{footnotesize}}"))
                    .collect();
                let is_last = idx + 1 == n_body && !(self.equations && n_stats > 0);
                // Black-box: no room below the last row of a table without statistics and notes.
                let ends = is_last && n_stats == 0 && self.notes.is_empty();
                let lead = if ends || next_is_sub && !is_last {
                    String::new()
                } else {
                    "\\vspace{4pt}".to_string()
                };
                out.push_str(&line(&lead, &wrapped));
            } else {
                out.push_str(&line(first, cells));
            }
            if n_stats == 0 && idx + 1 == n_body {
                out.push_str(" \\hline");
            }
            out.push('\n');
        }
        for (idx, (label, cells)) in self.stats.iter().enumerate() {
            let is_last = idx + 1 == n_stats;
            let label = if self.equations {
                outreg2_tex_escape_stat_cell(label)
            } else if pretty && label == "R-squared" {
                if is_last { " $R^2$" } else { "$R^2$" }.to_string()
            } else if is_last && !label.is_empty() {
                tex_note(label, globals)
            } else {
                outreg2_tex_escape(label)
            };
            let mut row = vec![label];
            row.extend(cells.iter().map(|c| outreg2_tex_escape_stat_cell(c)));
            if self.equations {
                row.insert(0, String::new());
            }
            if pretty && row[0].is_empty() {
                for cell in &mut row[1..] {
                    *cell = format!("\\begin{{footnotesize}}{cell}\\end{{footnotesize}}");
                }
                let next = self.stats.get(idx + 1);
                if next.is_none_or(|(label, _)| !self.equations && !label.is_empty()) {
                    row[0] = "\\vspace{4pt}".to_string();
                }
            }
            out.push_str(&line(&row[0], &row[1..]));
            if is_last {
                out.push_str(" \\hline");
            }
            out.push('\n');
        }
        for note in &self.notes {
            let text = if self.equations {
                outreg2_tex_escape(note)
            } else {
                tex_note(note, globals)
            };
            let text = match pretty {
                true => format!("\\begin{{footnotesize}}{text}\\end{{footnotesize}}"),
                false => text,
            };
            out.push_str(&format!(
                "\\multicolumn{{{total_cols}}}{{c}}{{{text}}} \\\\\n"
            ));
        }
        out.push_str("\\end{tabular}\n");
        if pretty {
            out.push_str("\\end{center}\n");
        }
        if !frag {
            out.push_str("\\end{document}\n");
        }
        out
    }

    /// The table rows of the `excel`/`word` renderings, without title or notes: ONE leading
    /// column (the variable label under `label`, else the name), the column numbers, the
    /// `cttop()` rows, the `VARIABLES` header, the coefficient rows and the statistics.
    fn display_rows(&self) -> Vec<Vec<String>> {
        let nc = self.ncols();
        let eq_extra = usize::from(self.equations);
        let width = nc + 1 + eq_extra;
        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut nums = vec![String::new(); 1 + eq_extra];
        nums.extend(self.numbers());
        rows.push(nums);
        for cells in self.cttop_rows() {
            let mut r = vec![String::new(); 1 + eq_extra];
            r.extend(cells);
            rows.push(r);
        }
        let mut head = if self.equations {
            vec!["EQUATION".to_string(), "VARIABLES".to_string()]
        } else {
            vec!["VARIABLES".to_string()]
        };
        head.extend(self.ctitles.iter().cloned());
        rows.push(head);
        rows.push(vec![String::new(); width]);
        let mut prev_eq: Option<&str> = None;
        for (idx, (name, label, cells)) in self.vars.iter().enumerate() {
            let vtext = if self.labels && !label.is_empty() {
                label.clone()
            } else {
                name.clone()
            };
            let mut top = Vec::with_capacity(width);
            if self.equations {
                let eq = self.var_eqs.get(idx).map(String::as_str).unwrap_or("");
                if !eq.is_empty() && prev_eq != Some(eq) {
                    top.push(eq.to_string());
                } else {
                    top.push(String::new());
                }
                prev_eq = if eq.is_empty() { None } else { Some(eq) };
            }
            top.push(vtext);
            top.extend(cells.iter().map(|c| c.0.clone()));
            rows.push(top);
            if self.var_has_sub.get(idx).copied().unwrap_or(!self.summary) {
                for subs in sub_rows(cells) {
                    let mut bottom = vec![String::new(); 1 + eq_extra];
                    bottom.extend(subs);
                    rows.push(bottom);
                }
            }
        }
        rows.push(vec![String::new(); width]);
        for (label, cells) in &self.stats {
            let mut r = Vec::with_capacity(width);
            if self.equations {
                r.push(String::new());
            }
            r.push(label.clone());
            r.extend(cells.iter().cloned());
            rows.push(r);
        }
        rows
    }

    /// The texts that the width of the first `excel` / `word` column follows. Black-box: the
    /// header does not count.
    fn first_column<'a>(&self, rows: &'a [Vec<String>]) -> Vec<&'a str> {
        let header = 2 + self.cttop_rows().len();
        let texts = rows.iter().skip(header).map(|row| row[0].as_str());
        texts.collect()
    }

    /// `excel` rendering (SpreadsheetML): an empty first row, the bold title row, the table
    /// rows (rules above the column numbers and below the header, below the last statistic)
    /// and the notes. The first column's width follows its longest table cell `n` (title and
    /// notes do not count): 100 up to 10 characters, `6n` up to 40, `6n - n/5` up to 60 and 220
    /// beyond (black-box: 10 -> 100, 11 -> 66, 40 -> 240, 41 -> 238, 60 -> 348, 61 -> 220);
    /// every model column is 58.
    fn to_xml(&self) -> String {
        let rows = self.display_rows();
        let width = self.ncols() + 1 + usize::from(self.equations);
        // Black-box: `&` is written as it is.
        let esc = |s: &str| {
            s.replace('<', "&lt;")
                .replace('>', "&gt;")
                .replace('"', "&quot;")
        };
        let mut out = String::from(
            "<?xml version=\"1.0\" encoding=\"US-ASCII\" standalone=\"yes\"?><?mso-application progid=\"Excel.Sheet\"?><Workbook xmlns=\"urn:schemas-microsoft-com:office:spreadsheet\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\" xmlns:ss=\"urn:schemas-microsoft-com:office:spreadsheet\" xmlns:html=\"http://www.w3.org/TR/REC-html40\"><DocumentProperties xmlns=\"urn:schemas-microsoft-com:office:office\"><Author></Author><LastAuthor></LastAuthor><Created></Created><LastSaved></LastSaved><Company></Company><Version></Version></DocumentProperties><ExcelWorkbook  xmlns=\"urn:schemas-microsoft-com:office:excel\"><ProtectStructure>False</ProtectStructure><ProtectWindows>False</ProtectWindows></ExcelWorkbook><Styles><Style ss:ID=\"Default\" ss:Name=\"Normal\"><Alignment ss:Vertical=\"Bottom\"/><Borders/><Font ss:FontName=\"Calibri\" ss:Size=\"10\"/><Interior/><NumberFormat/><Protection/></Style><Style ss:ID=\"s1\"><Font ss:FontName=\"Calibri\" ss:Bold=\"1\" ss:Size=\"12\"/><NumberFormat/></Style><Style ss:ID=\"s21\"><Alignment ss:Horizontal=\"Center\" ss:Vertical=\"Bottom\"/><NumberFormat/><Font ss:FontName=\"Calibri\" ss:Size=\"10\"/><Borders><Border ss:Position=\"Top\" ss:LineStyle=\"Continuous\" ss:Weight=\"1\"/></Borders></Style><Style ss:ID=\"s22\"><Alignment ss:Horizontal=\"Center\" ss:Vertical=\"Bottom\"/><Font ss:FontName=\"Calibri\" ss:Size=\"10\"/><NumberFormat/></Style><Style ss:ID=\"s23\"><Alignment ss:Horizontal=\"Center\" ss:Vertical=\"Bottom\"/><NumberFormat/><Font ss:FontName=\"Calibri\" ss:Size=\"10\"/><Borders><Border ss:Position=\"Bottom\" ss:LineStyle=\"Continuous\" ss:Weight=\"1\"/></Borders></Style><Style ss:ID=\"s24\"><Font ss:FontName=\"Calibri\" ss:Size=\"10\"/><NumberFormat/></Style><Style ss:ID=\"s31\"><Font ss:FontName=\"Calibri\" ss:Size=\"10\"/><Borders><Border ss:Position=\"Top\" ss:LineStyle=\"Continuous\" ss:Weight=\"1\"/></Borders></Style><Style ss:ID=\"s32\"><Font ss:FontName=\"Calibri\" ss:Size=\"10\"/><Borders/></Style><Style ss:ID=\"s33\"><Font ss:FontName=\"Calibri\" ss:Size=\"10\"/><Borders><Border ss:Position=\"Bottom\" ss:LineStyle=\"Continuous\" ss:Weight=\"1\"/></Borders></Style></Styles><Names></Names>",
        );
        let title_rows = self.title_rows().count();
        let table_rows = rows.len();
        out.push_str(&format!(
            "<Worksheet ss:Name=\"Sheet1\"><Table ss:ExpandedColumnCount=\"{width}\" ss:ExpandedRowCount=\"{}\" x:FullColumns=\"1\" x:FullRows=\"1\">",
            1 + title_rows + table_rows + self.notes.len()
        ));
        for j in 0..width {
            let w = if j == 0 {
                let texts = self.first_column(&rows);
                let n = texts.into_iter().map(written_len).max().unwrap_or(0);
                match n {
                    0..=10 => 100,
                    11..=40 => 6 * n,
                    41..=60 => 6 * n - n / 5,
                    _ => 220,
                }
            } else {
                58
            };
            out.push_str(&format!("<Column ss:AutoFitWidth=\"0\" ss:Width=\"{w}\"/>"));
        }
        let cell = |style: &str, text: &str| {
            format!(
                "<Cell ss:StyleID=\"{style}\"><Data ss:Type=\"String\">{}</Data></Cell>",
                esc(text)
            )
        };
        out.push_str("<Row></Row>");
        for line in self.title_rows() {
            out.push_str(&format!("<Row>{}</Row>", cell("s1", line)));
        }
        // The row below the `VARIABLES` header carries the second top rule.
        let below_header = 2 + self.cttop_rows().len();
        for (k, row) in rows.iter().enumerate() {
            let (first, rest) = if k == 0 || k == below_header {
                ("s31", "s21")
            } else if k + 1 == table_rows {
                ("s33", "s23")
            } else {
                ("s32", "s22")
            };
            out.push_str("<Row>");
            for (j, text) in row.iter().enumerate() {
                out.push_str(&cell(if j == 0 { first } else { rest }, text));
            }
            out.push_str("</Row>");
        }
        // Black-box: a lone note row is left out of the sheet (still counted in
        // `ExpandedRowCount`); two or more are all written, as blank rows below an `EQUATION`
        // column.
        if self.notes.len() > 1 {
            for note in &self.notes {
                let note = if self.equations { "" } else { note };
                out.push_str(&format!("<Row>{}</Row>", cell("s24", note)));
            }
        }
        out.push_str("</Table><WorksheetOptions xmlns=\"urn:schemas-microsoft-com:office:excel\"><ProtectedObjects>False</ProtectedObjects><ProtectedScenarios>False</ProtectedScenarios></WorksheetOptions></Worksheet></Workbook>");
        out
    }

    /// `word` rendering: the table rows with labels (when requested) in the first column, cell
    /// widths of `(longest cell in bytes + 1) * 144` twips, rules above the column numbers, below the
    /// header and below the last statistic, then the notes as centred paragraphs. Black-box: text
    /// is written as it is, `\`, `{` and `}` included, and a title that is not shown because it
    /// stands above the second column counts in the width of that column.
    fn to_rtf(&self, hidden_title: &str) -> String {
        let nc = self.ncols();
        let width = nc + 1 + usize::from(self.equations);
        let rows = self.display_rows();
        let head = 1 + self.cttop_rows().len();
        let mut cellx = Vec::with_capacity(width);
        let mut acc = 0usize;
        for j in 0..width {
            let mut texts = match j {
                0 => self.first_column(&rows),
                _ => rows.iter().map(|row| row[j].as_str()).collect(),
            };
            if j == 1 {
                texts.extend(hidden_title.split('\n'));
            }
            let longest = texts.into_iter().map(written_len).max();
            let cell = (longest.unwrap_or(0) + 1) * 144;
            // Black-box: an `EQUATION` column has a least width.
            acc += if j == 0 && self.equations {
                cell.max(1350)
            } else {
                cell
            };
            cellx.push(acc);
        }
        let row_def = |extra: &str, cell_border: &str| -> String {
            // `\intbl` precedes `\trqc`; a row border (`\trbrdrb`) follows it.
            let mut s = if extra.starts_with("\\trbrdr") {
                format!("\\trowd\\trgaph75\\trleft-75\\trqc{extra}")
            } else {
                format!("\\trowd\\trgaph75\\trleft-75{extra}\\trqc")
            };
            for x in &cellx {
                s.push_str(cell_border);
                s.push_str(&format!("\\cellx{x}"));
            }
            s.push('\n');
            s
        };
        let row_text = |r: &[String]| -> String {
            let mut s = String::new();
            for (j, c) in r.iter().enumerate() {
                s.push_str(if j == 0 { "\\ql " } else { "\\qc " });
                s.push_str(c);
                s.push_str("\\cell");
            }
            s.push_str("\\row\n");
            s
        };
        let mut out = String::from("{\\rtf1\\fs24\n");
        if self.title.is_some() {
            out.push_str("\\pard\\qc\n");
        }
        for line in self.title_rows() {
            out.push_str(&format!("{line}\\par\n"));
        }
        out.push_str(&row_def("\\intbl", "\\clbrdrt\\brdrs"));
        out.push_str(&row_text(&rows[0]));
        for r in &rows[1..head] {
            out.push_str(&row_def("", ""));
            out.push_str(&row_text(r));
        }
        out.push_str(&row_def("", ""));
        out.push_str(&row_def("", "\\clbrdrb\\brdrs"));
        out.push_str(&row_text(&rows[head]));
        out.push_str(&row_def("", ""));
        let last = rows.len() - 1;
        for (i, r) in rows.iter().enumerate().skip(head + 1) {
            if i == last {
                out.push_str(&row_def("\\trbrdrb\\brdrs", "\\clbrdrb\\brdrs"));
            }
            out.push_str(&row_text(r));
        }
        if !self.notes.is_empty() {
            out.push_str("\\pard\\qc\n");
            for note in &self.notes {
                out.push_str(note);
                out.push_str("\\par\n");
            }
        }
        out.push('}');
        out
    }

    fn to_dataset(&self) -> Result<StataDataset, SessionError> {
        let rows = self.rows();
        let width = rows.first().map_or(1, Vec::len);
        let mut ds = StataDataset::new();
        ds.set_obs(rows.len())?;
        for j in 0..width {
            let raw_values: Vec<Vec<u8>> = rows
                .iter()
                .map(|r| crate::byte_text::text_to_bytes(&r[j]).into_owned())
                .collect();
            let max_len = raw_values.iter().map(Vec::len).max().unwrap_or(0);
            let var = if max_len > usize::from(crate::dataset::MAX_FIXED_STR_WIDTH) {
                StataVariable::new(
                    format!("v{}", j + 1),
                    ColumnData::StrL(
                        raw_values
                            .into_iter()
                            .map(|b| match String::from_utf8(b) {
                                Ok(s) => crate::dataset::StrLValue::Text(s),
                                Err(e) => crate::dataset::StrLValue::Binary(e.into_bytes()),
                            })
                            .collect(),
                    ),
                )
            } else {
                let w =
                    u16::try_from(max_len.max(1)).unwrap_or(crate::dataset::MAX_FIXED_STR_WIDTH);
                let mut col = ColumnData::fixed_strings(w, vec![String::new(); rows.len()]);
                for (row_idx, bytes) in raw_values.into_iter().enumerate() {
                    let val = match String::from_utf8(bytes) {
                        Ok(s) => crate::dataset::StataValue::Str(s),
                        Err(e) => crate::dataset::StataValue::StrBytes(e.into_bytes()),
                    };
                    let _ = col.set_value(row_idx, val);
                }
                let mut v = StataVariable::new(format!("v{}", j + 1), col);
                v.display_format = format!("%{w}s");
                v
            };
            ds.add_variable(var)?;
        }
        Ok(ds)
    }
}

impl Outreg2Opts {
    /// `adec()` as it counts in a column. Black-box: behind a first `addstat()` value that is no
    /// number, statistics have two decimals.
    fn stat_decimals(&self) -> Option<usize> {
        match self.addstat_values.first() {
            Some(first) if first.value.is_err() => Some(2),
            _ => self.adec,
        }
    }

    /// Whether the stars go to this statistic. Black-box: `asterisk()` lists the names of those
    /// that get them, and other words in it are ignored.
    fn has_stars(&self, statistic: &str) -> bool {
        let listed = self.asterisk.as_deref();
        listed.map_or(statistic == "coef", |words| {
            words.iter().any(|word| word == statistic)
        })
    }
}

/// The rows below the first one of a variable. A cell has a line for each of them.
fn sub_rows(cells: &[(String, String)]) -> Vec<Vec<String>> {
    let lines = cells.iter().map(|(_, sub)| sub.split('\n').count());
    let line = |sub: &str, at: usize| sub.split('\n').nth(at).unwrap_or("").to_string();
    (0..lines.max().unwrap_or(1))
        .map(|at| cells.iter().map(|(_, sub)| line(sub, at)).collect())
        .collect()
}

/// The options of `outreg2` that may be abbreviated: with an argument or without, and how many
/// letters they need (black-box Stata 19.5, each name probed at each length).
const OUTREG2_ABBREVIATIONS: [(&str, bool, usize); 34] = [
    ("addnote", true, 4),
    ("addstat", true, 4),
    ("addtext", true, 4),
    ("adec", true, 2),
    ("asterisk", true, 5),
    ("bdec", true, 2),
    ("cdec", true, 2),
    ("ctitle", true, 2),
    ("level", true, 1),
    ("pdec", true, 2),
    ("rdec", true, 2),
    ("sdec", true, 2),
    ("stats", true, 2),
    ("symbol", true, 3),
    ("tdec", true, 1),
    ("title", true, 2),
    ("adjr2", false, 3),
    ("append", false, 2),
    ("aster", false, 2),
    ("bracket", false, 2),
    ("coefastr", false, 3),
    ("eform", false, 2),
    ("label", false, 3),
    ("noaster", false, 4),
    ("nobase", false, 3),
    ("nocons", false, 5),
    ("nolabel", false, 5),
    ("nonotes", false, 5),
    ("noparen", false, 4),
    ("nor2", false, 3),
    ("onecol", false, 1),
    ("pvalue", false, 1),
    ("r2", false, 1),
    ("sideway", false, 4),
];

/// The full name of an option of `outreg2`. Black-box: capital letters are not accepted.
fn outreg2_option_name(typed: &str, has_arg: bool) -> &str {
    let full = OUTREG2_ABBREVIATIONS.iter().find(|(full, arg, least)| {
        *arg == has_arg && typed.len() >= *least && full.starts_with(typed)
    });
    full.map_or(typed, |(full, ..)| full)
}

/// Read the options of `outreg2`.
///
/// Black-box Stata 19.5: a call with several wrong options fails with the code of a `*dec()`
/// value, `dec()` before the others, and with r(198) only when those are fine. What depends on
/// the data or on other options is checked later, in the order of [`exec_outreg2_table`].
fn parse_outreg2_opts(opts: Vec<ParsedOption>) -> Result<Outreg2Opts, SessionError> {
    let mut o = Outreg2Opts {
        replace: false,
        append: false,
        tex: None,
        excel: false,
        word: false,
        dta: false,
        sig: 3,
        bdec: None,
        sdec: None,
        tdec: None,
        pdec: None,
        rdec: None,
        adec: None,
        dec: None,
        substat: SubStat::Se,
        stats: Vec::new(),
        explicit_stats: false,
        stats_error: None,
        symbol_error: None,
        sideway: false,
        suppress_eform_depvar_row: false,
        nodepvar: false,
        paren: true,
        bracket: false,
        ctitle: None,
        cttop: Vec::new(),
        title: None,
        addtext: Vec::new(),
        addstat: None,
        addstat_values: Vec::new(),
        addstat_rows: Vec::new(),
        addstat_compound: false,
        estats: Vec::new(),
        estats_all: false,
        keep_list: None,
        drop_list: None,
        sortvar_list: None,
        keep: None,
        drop: Vec::new(),
        sortvar: Vec::new(),
        nocons: false,
        noomitted: false,
        noobs: false,
        nor2: false,
        noni: false,
        adjr2: false,
        label: false,
        stars: true,
        asterisk: None,
        notes: true,
        alpha: Vec::new(),
        alpha_labels: vec!["0.01".into(), "0.05".into(), "0.1".into()],
        symbol: vec!["***".into(), "**".into(), "*".into()],
        own_alpha: None,
        own_symbol: None,
        addnote: Vec::new(),
        level: crate::estimation::result::DEFAULT_CONFIDENCE_LEVEL,
        sum: false,
        sum_detail: false,
        eform: false,
        onecol: false,
        onecol_header: false,
        eqkeep: None,
        eqdrop: Vec::new(),
        given: Vec::new(),
    };
    let mut seen_opts: std::collections::HashSet<&'static str> = std::collections::HashSet::new();
    let check_once = |seen: &mut std::collections::HashSet<&'static str>,
                      key: &'static str,
                      opt_name: &str|
     -> Result<(), SessionError> {
        if !seen.insert(key) {
            return Err(SessionError::runtime(
                198,
                format!("option {opt_name} specified more than once"),
            ));
        }
        Ok(())
    };
    let check_no_arg = |has_arg: bool, opt_name: &str| -> Result<(), SessionError> {
        if has_arg {
            return Err(SessionError::runtime(
                198,
                format!("option {opt_name} takes no argument"),
            ));
        }
        Ok(())
    };
    let mut read = |opt: ParsedOption| -> Result<(), SessionError> {
        let has_arg = opt.arg.is_some();
        let name = outreg2_option_name(&opt.raw_name, has_arg).to_string();
        // Black-box: `sortvar() groupvar(x)` is no contrary pair, an empty option is absent.
        let is_list = matches!(name.as_str(), "sortvar" | "groupvar");
        if !(is_list && option_text(&opt).is_empty()) {
            o.given.push(name.clone());
        }
        match name.as_str() {
            "replace" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "replace", &opt.name)?;
                o.replace = true;
            }
            "append" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "append", &opt.name)?;
                o.append = true;
            }
            "tex" => {
                check_once(&mut seen_opts, "tex", &opt.name)?;
                if opt.arg.as_deref() == Some("") {
                    return Ok(());
                }
                o.tex = Some(
                    opt.arg
                        .as_deref()
                        .unwrap_or("")
                        .split([',', ' '])
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                        .collect(),
                );
            }
            "excel" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "excel", &opt.name)?;
                o.excel = true;
            }
            "word" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "word", &opt.name)?;
                o.word = true;
            }
            "dta" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "dta", &opt.name)?;
                o.dta = true;
            }
            "auto" if has_arg => {
                check_once(&mut seen_opts, "auto", &opt.name)?;
                o.sig = whole_number(&opt)?;
            }
            "dec" if has_arg => {
                check_once(&mut seen_opts, "dec", &opt.name)?;
                o.dec = outreg2_decimals(&opt)?;
            }
            "bdec" if has_arg => {
                check_once(&mut seen_opts, "bdec", &opt.name)?;
                o.bdec = outreg2_decimals(&opt)?;
            }
            "sdec" if has_arg => {
                check_once(&mut seen_opts, "sdec", &opt.name)?;
                o.sdec = outreg2_decimals(&opt)?;
            }
            "tdec" if has_arg => {
                check_once(&mut seen_opts, "tdec", &opt.name)?;
                o.tdec = outreg2_decimals(&opt)?;
            }
            "pdec" if has_arg => {
                check_once(&mut seen_opts, "pdec", &opt.name)?;
                o.pdec = outreg2_decimals(&opt)?;
            }
            "cdec" if has_arg => {
                check_once(&mut seen_opts, "cdec", &opt.name)?;
                outreg2_decimals(&opt)?;
            }
            "rdec" if has_arg => {
                check_once(&mut seen_opts, "rdec", &opt.name)?;
                o.rdec = outreg2_decimals(&opt)?;
            }
            "adec" if has_arg => {
                check_once(&mut seen_opts, "adec", &opt.name)?;
                o.adec = outreg2_decimals(&opt)?;
            }
            "se" => {
                check_no_arg(has_arg, &opt.name)?;
                // Black-box: the default, whatever else is given beside it.
                check_once(&mut seen_opts, "se", &opt.name)?;
            }
            "tstat" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "tstat", &opt.name)?;
                o.substat = SubStat::Tstat;
                o.suppress_eform_depvar_row = true;
            }
            "pvalue" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "pval", &opt.name)?;
                o.substat = SubStat::Pval;
                o.suppress_eform_depvar_row = true;
            }
            "ci" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "ci", &opt.name)?;
                o.substat = SubStat::Ci;
                o.suppress_eform_depvar_row = true;
            }
            "coefastr" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "coefastr", &opt.name)?;
            }
            "stats" if has_arg => {
                check_once(&mut seen_opts, "stats", &opt.name)?;
                let text = option_text(&opt);
                for word in text.split([',', ' ']).filter(|word| !word.is_empty()) {
                    o.explicit_stats = true;
                    match SubStat::named(word) {
                        Some(statistic) if !o.stats.contains(&statistic) => o.stats.push(statistic),
                        _ => {
                            let message = format!("outreg2 stats(): `{word}` is not available");
                            o.stats_error = Some(SessionError::syntax(message));
                        }
                    }
                }
                if !o.explicit_stats && opt.arg.is_some_and(|text| !text.is_empty()) {
                    o.stats_error = Some(SessionError::syntax("stats() requires a statistic"));
                }
                if o.explicit_stats {
                    o.substat = o.stats.get(1).copied().unwrap_or(SubStat::None);
                }
            }
            "noparen" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "noparen", &opt.name)?;
                o.paren = false;
            }
            "bracket" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "bracket", &opt.name)?;
                o.bracket = true;
            }
            "ctitle" if has_arg => {
                check_once(&mut seen_opts, "ctitle", &opt.name)?;
                // Black-box Stata 19.5 `outreg2`:
                // - Single empty `ctitle("")` / `ctitle()` falls back to the default column title.
                // - Single balanced quoted `ctitle("A, B")` or `ctitle(`"F, G"')` unwraps its
                //   outer quotes first so internal commas split into stacked header rows
                //   (`ctitle(" ")` yields a single explicit blank header).
                // - Multi-item `ctitle("", "")` or `ctitle("C", "D", "E")` splits on top-level
                //   commas without mangling adjacent quoted tokens.
                check_paired_marks(opt.arg.as_deref().unwrap_or(""))?;
                let raw = plain_quotes(opt.arg.as_deref().unwrap_or("").trim());
                let raw = raw.as_str();
                if let Some(inner) = unwrap_single_outer_quotes(raw) {
                    if !inner.is_empty() {
                        o.ctitle = Some(title_lines(inner));
                    }
                } else if !raw.is_empty() {
                    o.ctitle = Some(title_lines(raw));
                }
            }
            "cttop" if has_arg => {
                // Black-box Stata 19.5 `outreg2`: exact empty `cttop("")` / `cttop()` is treated
                // as absent (no extra header row), whereas whitespace-only `cttop(" ")` or
                // multi-item `cttop("", "")` emits explicit blank header row(s).
                check_paired_marks(opt.arg.as_deref().unwrap_or(""))?;
                let raw = plain_quotes(opt.arg.as_deref().unwrap_or("").trim());
                let raw = raw.as_str();
                if let Some(inner) = unwrap_single_outer_quotes(raw) {
                    if inner.is_empty() {
                        o.cttop.clear();
                    } else {
                        o.cttop = title_lines(inner);
                    }
                } else if raw.is_empty() {
                    o.cttop.clear();
                } else {
                    o.cttop = title_lines(raw);
                }
            }
            "title" if has_arg => {
                check_once(&mut seen_opts, "title", &opt.name)?;
                let typed = opt.arg.filter(|text| !text.is_empty());
                o.title = typed.map(|text| outreg2_title(&plain_quotes(&text)));
            }
            "addtext" if has_arg => {
                check_once(&mut seen_opts, "addtext", &opt.name)?;
                check_paired_marks(opt.arg.as_deref().unwrap_or(""))?;
                let typed = opt.arg.as_deref().unwrap_or("").trim();
                let items = addtext_items(&plain_quotes(typed));
                o.addtext.extend(items.chunks(2).map(|c| {
                    // Black-box: a pair without a value is a line of text in the exports too.
                    let is_lone = c.get(1).is_none_or(String::is_empty);
                    (c[0].clone(), c.get(1).cloned().unwrap_or_default(), is_lone)
                }));
            }
            "addstat" if has_arg => {
                check_once(&mut seen_opts, "addstat", &opt.name)?;
                let typed = opt.arg.filter(|text| !text.is_empty());
                o.addstat_compound = typed.as_ref().is_some_and(|text| text.contains("`\""));
                o.addstat = typed.map(|text| plain_quotes(&text));
            }
            "e" if has_arg => {
                check_once(&mut seen_opts, "e", &opt.name)?;
                // Black-box Stata 19.5 (`outreg2`): `e(...)` accepts both whitespace- and
                // comma-separated scalar lists (e.g. `e(r2_a, F)` and `e(r2_a,F)`); each item is
                // a name (`e(r2*)`, `e(e(r2))` are r(198)).
                let text = option_text(&opt);
                // `e(all)` ignores the other items, whatever they are.
                o.estats_all = text.split_whitespace().any(|word| word == "all");
                o.estats = text
                    .split(|c: char| c == ',' || c.is_whitespace())
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .collect();
            }
            "keep" if has_arg => {
                check_once(&mut seen_opts, "keep", &opt.name)?;
                o.keep_list = Some(opt).filter(|opt| !option_text(opt).is_empty());
            }
            "drop" if has_arg => {
                check_once(&mut seen_opts, "drop", &opt.name)?;
                o.drop_list = Some(opt).filter(|opt| !option_text(opt).is_empty());
            }
            "nocons" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "nocons", &opt.name)?;
                o.nocons = true;
            }
            // Black-box: the rows of base levels do not change.
            "nobase" => check_no_arg(has_arg, &opt.name)?,
            // `noom` is an error, the longer forms are not.
            name if name == "noo" || name.len() > 4 && "noomitted".starts_with(name) => {
                check_no_arg(has_arg, &opt.name)?;
                o.noomitted = true;
            }
            "noobs" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "noobs", &opt.name)?;
                o.noobs = true;
            }
            "nor2" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "nor2", &opt.name)?;
                o.nor2 = true;
            }
            "adjr2" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "adjr2", &opt.name)?;
                o.adjr2 = true;
            }
            "r2" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "r2", &opt.name)?;
            }
            "label" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "label", &opt.name)?;
                o.label = true;
            }
            "noaster" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "noaster", &opt.name)?;
                o.stars = false;
            }
            "2aster" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "2aster", &opt.name)?;
                o.alpha_labels = vec!["0.01".into(), "0.05".into()];
                o.symbol = vec!["**".into(), "*".into()];
            }
            "10pct" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "10pct", &opt.name)?;
                o.alpha_labels = vec!["0.01".into(), "0.05".into(), "0.1".into()];
                o.symbol = vec!["**".into(), "*".into(), "+".into()];
            }
            "aster" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "aster", &opt.name)?;
            }
            "asterisk" if has_arg => {
                check_once(&mut seen_opts, "asterisk", &opt.name)?;
                if opt.arg.as_deref() != Some("") {
                    let text = option_text(&opt);
                    let words = text.split([',', ' ']).filter(|word| !word.is_empty());
                    o.asterisk = Some(words.map(str::to_string).collect());
                }
            }
            "nonotes" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "nonotes", &opt.name)?;
                o.notes = false;
            }
            "alpha" if has_arg => {
                check_once(&mut seen_opts, "alpha", &opt.name)?;
                o.own_alpha = opt.arg.filter(|text| !text.is_empty());
            }
            "symbol" if has_arg => {
                check_once(&mut seen_opts, "symbol", &opt.name)?;
                let typed = opt.arg.filter(|text| !text.is_empty());
                match typed.map(|text| symbol_list(&text)).transpose() {
                    Ok(symbols) => o.own_symbol = symbols,
                    Err(err) => o.symbol_error = Some(err),
                }
            }
            "addnote" if has_arg => {
                check_once(&mut seen_opts, "addnote", &opt.name)?;
                // Black-box Stata 19.5 `outreg2`: whitespace-only interior notes collapse to `""`
                // and trailing blank notes are dropped (`addnote("")`, `addnote(" ")`, and
                // `addnote("A", "")` emit no trailing blank row, while `addnote("", "B")` and
                // `addnote("A", "", "B")` retain the interior blank row).
                let mut items: Vec<String> = addnote_items(opt.arg.as_deref().unwrap_or(""))
                    .into_iter()
                    .map(|s| {
                        if s.trim().is_empty() {
                            String::new()
                        } else {
                            s
                        }
                    })
                    .collect();
                while items.last().is_some_and(String::is_empty) {
                    items.pop();
                }
                o.addnote.extend(items);
            }
            "nodepvar" | "nodepvars" | "depvar" | "depvars" if !has_arg => {
                // Black-box: the two may not be combined either.
                check_once(&mut seen_opts, "nodepvar", &opt.name)?;
                o.nodepvar = name.starts_with("no");
            }
            "level" if has_arg => {
                check_once(&mut seen_opts, "level", &opt.name)?;
                o.level = whole_number(&opt)? as f64;
            }
            "sum" if has_arg => {
                check_once(&mut seen_opts, "sum", &opt.name)?;
                match option_text(&opt).trim() {
                    "" => {}
                    "log" => o.sum = true,
                    "detail" => (o.sum, o.sum_detail) = (true, true),
                    kind => return Err(SessionError::syntax(format!("sum({kind}) invalid"))),
                }
            }
            "eqkeep" if has_arg => {
                check_once(&mut seen_opts, "eqkeep", &opt.name)?;
                let text = option_text(&opt);
                let names = text.split_whitespace().map(str::to_string);
                o.eqkeep = Some(names.collect()).filter(|names: &Vec<_>| !names.is_empty());
            }
            "eqdrop" if has_arg => {
                check_once(&mut seen_opts, "eqdrop", &opt.name)?;
                o.eqdrop
                    .extend(option_text(&opt).split_whitespace().map(str::to_string));
            }
            "sortvar" if has_arg => {
                check_once(&mut seen_opts, "sortvar", &opt.name)?;
                o.sortvar_list = Some(opt);
            }
            "eform" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "eform", &opt.name)?;
                o.eform = true;
            }
            "onecol" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "onecol", &opt.name)?;
                o.onecol = true;
            }
            "sideway" => {
                check_no_arg(has_arg, &opt.name)?;
                check_once(&mut seen_opts, "sideway", &opt.name)?;
                o.sideway = true;
            }
            "groupvar" if !has_arg => {
                return Err(SessionError::syntax("option groupvar() required"));
            }
            "groupvar" | "seeout" | "see" | "noni" | "nolabel" | "quote" | "long" => {
                let key = match name.as_str() {
                    "groupvar" => "groupvar",
                    "seeout" | "see" => "seeout",
                    "noni" => "noni",
                    "nolabel" => "nolabel",
                    "quote" => "quote",
                    _ => "long",
                };
                if key != "groupvar" {
                    check_no_arg(has_arg, &opt.name)?;
                }
                check_once(&mut seen_opts, key, &opt.name)?;
                if key == "noni" {
                    o.noni = true;
                }
            }
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
        Ok(())
    };
    let mut failures: Vec<(u8, SessionError)> = Vec::new();
    for opt in opts {
        let is_dec = opt.name.eq_ignore_ascii_case("dec");
        if let Err(err) = read(opt) {
            let rank = match (&err, err.rc()) {
                (SessionError::NotImplemented { .. }, _) => 3,
                (_, 198) => 2,
                _ => u8::from(!is_dec),
            };
            failures.push((rank, err));
        }
    }
    if let Some((_, err)) = failures.into_iter().min_by_key(|(rank, _)| *rank) {
        return Err(err);
    }
    if let Some(d) = o.dec {
        o.bdec = o.bdec.or(Some(d));
        o.sdec = o.sdec.or(Some(d));
        o.tdec = o.tdec.or(Some(d));
        o.pdec = o.pdec.or(Some(d));
        o.rdec = o.rdec.or(Some(d));
    }
    // Black-box: these tables have no stars, so that `symbol()` is refused.
    o.stars &= !o.sum;
    if o.keep_list.is_some() && o.drop_list.is_some() {
        return Err(SessionError::syntax(
            "keep() and drop() may not be combined",
        ));
    }
    let given = |name: &str| o.given.iter().any(|given| given == name);
    let contrary = [
        ("label", "nolabel"),
        ("r2", "nor2"),
        ("aster", "noaster"),
        ("sortvar", "groupvar"),
    ];
    let both = contrary.iter().find(|(a, b)| given(a) && given(b));
    if let Some((a, b)) = both {
        return Err(SessionError::syntax(format!(
            "options {a} and {b} may not be combined"
        )));
    }
    Ok(o)
}

/// Stands for a tab in an argument of `outreg2` until the table is written.
const TAB_MARK: char = '\u{e009}';

/// The options of `outreg2` with a mark for each tab between parentheses. Black-box: only spaces
/// are blanks there, a tab (of a macro, those that are typed are read as spaces) is text.
fn mark_tabs(raw: &str) -> Cow<'_, str> {
    if !raw.contains('\t') {
        return raw.into();
    }
    let (mut out, mut depth, mut rest) = (String::with_capacity(raw.len()), 0_usize, raw);
    while let Some(c) = rest.chars().next() {
        let quoted = quoted_len(rest).filter(|_| depth > 0);
        let (token, next) = rest.split_at(quoted.unwrap_or(c.len_utf8()));
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        match depth {
            0 => out.push_str(token),
            _ => out.extend(token.chars().map(|c| if c == '\t' { TAB_MARK } else { c })),
        }
        rest = next;
    }
    out.into()
}

/// Give the options that were typed with nothing but blanks between their parentheses a blank
/// argument, which the option parser trims away. Black-box: `title( )`, `symbol( )` and
/// `addnote( )` read the closing parenthesis as their text, `addstat( )` and `alpha( )` are
/// errors, and `title()` or `alpha()` are as good as absent. A blank behind the text of `title()`
/// belongs to it.
fn keep_blank_arguments(raw: &str, opts: &mut [ParsedOption]) {
    let mut opts = opts.iter_mut().filter(|opt| opt.arg.is_some());
    let (mut depth, mut at, mut start) = (0_usize, 0, 0);
    while let Some(c) = raw[at..].chars().next() {
        let rest = &raw[at..];
        if depth > 0 && rest.starts_with(['"', '`']) {
            at += quoted_len(rest).unwrap_or(1);
            continue;
        }
        at += c.len_utf8();
        depth = match c {
            '(' => depth + 1,
            ')' => depth.saturating_sub(1),
            _ => continue,
        };
        if c == '(' && depth == 1 {
            start = at;
        } else if c == ')' && depth == 0 {
            let typed = &raw[start..at - 1];
            let (Some(opt), true) = (opts.next(), typed.ends_with(' ')) else {
                continue;
            };
            let text = typed.trim();
            let is_title = outreg2_option_name(&opt.raw_name, true) == "title";
            if text.is_empty() || is_title && !text.trim_end_matches('\'').ends_with('"') {
                opt.arg = Some(format!("{text} "));
            }
        }
    }
}

/// The `outreg2` options that Stata checks once it knows the results of the table (black-box).
fn check_outreg2_statistics(o: &Outreg2Opts) -> Result<(), SessionError> {
    let given = |names: &[&str]| o.given.iter().any(|g| names.contains(&g.as_str()));
    let alone = [
        given(&["tstat"]),
        given(&["pvalue"]),
        given(&["ci"]),
        o.explicit_stats,
    ];
    if alone.into_iter().filter(|given| *given).count() > 1 {
        return Err(SessionError::syntax(
            "only one of tstat, pval, ci and stats() is allowed",
        ));
    }
    if given(&["level"]) {
        crate::estimation::result::parse_level_option(Some(&o.level.to_string()))?;
    }
    if let Some(err) = &o.symbol_error {
        return Err(err.clone());
    }
    if o.asterisk.is_some() && !o.stars {
        return Err(SessionError::syntax(
            "options asterisk() and noaster may not be combined",
        ));
    }
    let stars = [given(&["10pct"]), o.own_symbol.is_some(), !o.stars];
    if stars.into_iter().filter(|given| *given).count() > 1 {
        return Err(SessionError::syntax(
            "only one of 10pct, symbol() and noaster is allowed",
        ));
    }
    // Black-box: `sum()` does not read `stats()`.
    if let (Some(err), false) = (&o.stats_error, o.sum) {
        return Err(err.clone());
    }
    // `adec(#)` alone is an error, whatever the table.
    if o.adec.is_some() && o.addstat.is_none() && o.estats.is_empty() {
        return Err(SessionError::syntax("adec() requires addstat() or e()"));
    }
    Ok(())
}

/// The list of `symbol()` with plain quotes around its strings.
///
/// Black-box Stata 19.5: a string that starts with `'` ends the quotes Stata puts around the list,
/// which leaves the symbols `**`, `*` and `+`. A string within a string counts once, and an odd
/// number of quote marks inside of a string is r(132) at the end of the list and r(109) before it.
fn symbol_list(typed: &str) -> Result<String, SessionError> {
    let mut list = String::with_capacity(typed.len());
    let mut rest = typed;
    while let Some(c) = rest.chars().next() {
        let (token, next) = rest.split_at(quoted_len(rest).unwrap_or(c.len_utf8()));
        rest = next;
        match string_text(token) {
            Some(text) if !text.contains('"') => list.extend(["\"", text, "\""]),
            Some(_) if token.matches('"').count() % 2 == 1 => {
                let rc = if rest.is_empty() { 132 } else { 109 };
                return Err(SessionError::runtime(rc, "symbol() invalid"));
            }
            _ => list.push_str(token),
        }
    }
    let ends_quotes = has_leading_apostrophe(typed);
    check_quoted_symbols(&plain_quotes(typed), ends_quotes)?;
    Ok(match ends_quotes {
        true => "**, *, +".to_string(),
        false => list,
    })
}

/// Whether a plain string of `symbol()` starts with `'`.
fn has_leading_apostrophe(typed: &str) -> bool {
    let mut rest = typed;
    while let Some(c) = rest.chars().next() {
        let (token, next) = rest.split_at(quoted_len(rest).unwrap_or(c.len_utf8()));
        let string = token.strip_prefix('"').filter(|text| !text.is_empty());
        if string.is_some_and(|text| text.trim_start().starts_with('\'')) {
            return true;
        }
        rest = next;
    }
    false
}

/// Check the quoted items of `symbol()`.
///
/// Black-box Stata 19.5 (every ASCII character, alone and next to a letter): the list is put
/// between quotes of its own and compared with an empty string, so what stands between the user's
/// quotes ends up outside of them, as code. Letters, digits and marks such as `†`, `#` or `!`
/// belong to the string in front of them and are fine, and so are `+` signs, which join strings.
/// Other operators do not take strings and a comma, a brace or a blank separates two of them:
/// r(109). An operator needs a string next, r(198), and brackets have to pair up, r(132).
///
/// `ends_quotes` tells that a string starts with `'` (see [`symbol_list`]). The code starts with the
/// last of these then, without a string in front of it: `':` is r(109), and a `+` is r(198).
/// Operators before it are fine.
fn check_quoted_symbols(typed: &str, ends_quotes: bool) -> Result<(), SessionError> {
    let mismatch = || Err(SessionError::type_mismatch("symbol() invalid"));
    let code: Vec<&str> = typed.split('"').skip(1).step_by(2).collect();
    if ends_quotes {
        let mut after_marks = code
            .iter()
            .filter_map(|text| text.trim_start().strip_prefix("' "));
        if after_marks.any(|text| text.trim_start().starts_with(['(', ')', '[', ']'])) {
            return mismatch();
        }
    }
    let mut open: Vec<char> = Vec::new();
    for c in code.iter().flat_map(|text| text.chars()) {
        let closes = match c {
            '(' | '[' => {
                open.push(c);
                continue;
            }
            ')' => '(',
            ']' => '[',
            _ => continue,
        };
        // Behind a leading `'`, `([)]` pairs up as well.
        match open.iter().rposition(|open| *open == closes) {
            Some(at) if ends_quotes || at + 1 == open.len() => open.remove(at),
            _ => return Err(SessionError::runtime(132, "too many ')' or ']'")),
        };
    }
    if !open.is_empty() {
        return Err(SessionError::runtime(132, "too many '(' or '['"));
    }
    let is_mark = |text: &&str| ends_quotes && text.trim_start().starts_with('\'');
    let first = code.iter().rposition(is_mark);
    let mut depth = 0_usize;
    for (at, text) in code.into_iter().enumerate() {
        let is_first = first == Some(at);
        let is_before = first.is_some_and(|first| at < first);
        let after_mark = text.trim_start().strip_prefix('\'');
        let code = after_mark.filter(|_| is_first).unwrap_or(text);
        let mut chars = code.chars().peekable();
        // The string in front of the code takes the characters up to an operator.
        let mut in_string = is_first && text.starts_with(' ') || first.is_some_and(|f| at > f);
        while let Some(c) = chars.next() {
            match c {
                '(' | '[' => depth += 1,
                ')' | ']' => depth -= 1,
                _ if depth > 0 => {}
                ':' if in_string => {}
                ' ' => {
                    while chars.next_if_eq(&' ').is_some() {}
                    let continues = match is_first {
                        true => "&|<>=+-*/^#~!'",
                        false => "&|<>=+-*/^",
                    };
                    if !chars.peek().is_some_and(|c| continues.contains(*c)) {
                        return mismatch();
                    }
                }
                '&' | '|' | '<' | '>' | '+' | '-' | '*' | '/' | '^' | '=' => {
                    let doubled = chars.next_if_eq(&c).is_some();
                    if c == '=' && !doubled {
                        return mismatch();
                    }
                    if matches!(c, '<' | '>') {
                        chars.next_if_eq(&'=');
                    }
                    if is_before {
                        continue;
                    }
                    while chars.next_if_eq(&' ').is_some() {}
                    let last = chars.next_if(|c| "+-!~".contains(*c)).unwrap_or(c);
                    while chars.next_if_eq(&' ').is_some() {}
                    if chars.peek().is_some() {
                        return Err(SessionError::syntax("symbol() invalid"));
                    }
                    if first.is_some() && last == '+' {
                        return Err(SessionError::syntax("symbol() invalid"));
                    }
                    if last != '+' || c != '+' {
                        return mismatch();
                    }
                }
                ':' | ',' | '{' | '}' => return mismatch(),
                _ => {}
            }
            in_string = true;
        }
    }
    Ok(())
}

/// The lines of `ctitle()` and `cttop()`. Black-box: only a string right after a comma keeps its
/// commas (`"A","B, C"`, but not `"A", "B, C"`) and is a line of its own, whatever follows it. The
/// words of a line are put one blank apart, as are the strings.
fn title_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut rest = text;
    let mut after_comma = false;
    loop {
        let string = after_comma.then(|| quoted_len(rest)).flatten();
        let end = string.or_else(|| rest.find(',')).unwrap_or(rest.len());
        let line = rest[..end].replace("`\"", " ").replace("\"'", " ");
        lines.push(one_blank_apart(&line.replace('"', " ")));
        rest = &rest[end..];
        if string.is_some() {
            rest = rest.trim_start();
        }
        if rest.is_empty() {
            return lines;
        }
        after_comma = rest.starts_with(',');
        rest = rest.strip_prefix(',').unwrap_or(rest);
    }
}

/// The lines of `title()`, one for each item, separated by `\n`.
///
/// Black-box: a string is one item where it starts the list or stands right after a comma, and
/// loses its runs of blanks there; see [`unquote_item`] for any other item. The blanks in front of
/// an item are left out unless the title is a single string.
fn outreg2_title(raw: &str) -> String {
    if let Some(text) = unwrap_single_outer_quotes(raw.trim()) {
        let lead = if text.starts_with(' ') { " " } else { "" };
        return lead.to_string() + &one_blank_apart(&text.replace('"', " "));
    }
    let raw = raw.trim_start();
    let is_string =
        |at: usize| at == 0 || raw[..at].ends_with(',') && raw[at..].starts_with(['"', '`']);
    let items = token_items(raw, is_string).into_iter();
    let lines = items.map(|(item, in_string)| {
        if quoted_len(&item) == Some(item.len()) {
            return one_blank_apart(&strip_string(&item).replace('"', " "));
        }
        match string_text(&item).and_then(|text| text.split_once('"')) {
            Some((text, _)) => text.trim_start().to_string(),
            None => unquote_item(&item, in_string),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// Read the `alpha()` levels and pair them with the `symbol()` list.
///
/// Black-box Stata 19.5: one of them alone keeps as many defaults of the other as it has items
/// (`alpha(.1)` is `*** p<0.1`, `symbol(+)` is `+ p<0.01`), of which there have to be enough:
/// r(198), as for two lists of different lengths. An `alpha()` item that is no number is r(7),
/// and so is a `symbol()` that is one. `noaster` leaves both lists unread.
fn resolve_outreg2_alpha(o: &mut Outreg2Opts) -> Result<(), SessionError> {
    let given = |name: &str| o.given.iter().any(|given| given == name);
    if !o.stars {
        return Ok(());
    }
    if let Some(text) = &o.own_alpha {
        let labels = split_list(text, &[',']).into_iter();
        let labels = labels.map(|label| match label.starts_with('.') && label.len() > 1 {
            true => format!("0{label}"),
            false => label,
        });
        o.alpha_labels = labels.collect();
    }
    let read = |labels: &[String]| -> Result<Vec<f64>, SessionError> {
        let numbers = labels.iter().map(|label| label.parse::<f64>());
        let numbers = numbers.collect::<Result<_, _>>();
        numbers.map_err(|_| SessionError::runtime(7, "alpha() invalid"))
    };
    read(&o.alpha_labels)?;
    // Black-box: `10pct` has three symbols for `alpha()`, and `2aster` gives the third level none.
    let own_three = o.own_alpha.is_some() && o.alpha_labels.len() == 3;
    if given("10pct") && o.own_alpha.is_some() && !own_three {
        return Err(SessionError::syntax("10pct needs three levels in alpha()"));
    }
    if given("10pct") && given("2aster") && !own_three {
        return Err(SessionError::runtime(133, "2aster and 10pct combined"));
    }
    match &o.own_symbol {
        Some(text) => {
            let items = string_items(text);
            // Black-box: the strings of a list of several items need commas between them.
            let code: Vec<&str> = text.split('"').step_by(2).collect();
            let between = code.get(1..code.len() - 1).unwrap_or_default();
            let touching = between.iter().any(|code| !code.contains(','));
            if split_list(text, &[',']).len() > 1 && touching {
                return Err(SessionError::syntax("symbol() invalid"));
            }
            for symbol in &items {
                // A bare symbol is code as well: no `=` or `:` to start with.
                let quoted = text.contains(&format!("\"{symbol}\""));
                let rc = match symbol.as_str() {
                    symbol if macro_number(symbol).is_some() => 7,
                    _ if quoted => continue,
                    symbol if symbol.starts_with(':') || symbol.starts_with("==") => 101,
                    "=" => 198,
                    _ => continue,
                };
                return Err(SessionError::runtime(
                    rc,
                    format!("symbol {symbol} invalid"),
                ));
            }
            // Other quote marks inside of a string give mangled cells in Stata.
            if items.iter().any(|symbol| symbol.contains('"')) {
                return Err(SessionError::syntax("symbol() invalid"));
            }
            o.symbol = items.iter().map(|item| item.trim().to_string()).collect();
        }
        None if own_three && given("10pct") => {
            o.symbol = vec!["**".into(), "*".into(), "+".into()];
        }
        None if own_three && given("2aster") => {
            o.symbol = vec!["**".into(), "*".into(), String::new()];
        }
        // Two levels take the last two of `***`, `**` and `*`, one takes the first.
        None if o.alpha_labels.len() == 2 => o.symbol = vec!["**".into(), "*".into()],
        None => o.symbol.truncate(o.alpha_labels.len()),
    }
    if o.own_alpha.is_none() {
        if given("2aster") && o.symbol.len() == 3 {
            return Err(SessionError::runtime(133, "2aster has two levels"));
        }
        o.alpha_labels.truncate(o.symbol.len());
    }
    o.alpha = read(&o.alpha_labels)?;
    if o.alpha.len() != o.symbol.len() {
        return Err(SessionError::syntax(
            "alpha() and symbol() must have the same number of elements",
        ));
    }
    Ok(())
}

/// `adjr2` needs `e(r2_a)`, except for equation systems (black-box, `nor2` or not).
fn check_outreg2_adjr2(e: &ReturnStore, o: &Outreg2Opts) -> Result<(), SessionError> {
    if o.adjr2 && finite_scalar(e, "r2_a").is_none() && !is_equation_system(e) {
        return Err(SessionError::syntax("adjr2 requires e(r2_a)"));
    }
    Ok(())
}

/// Whether the active results are those of an ordered-outcome model.
fn active_is_ordered(session: &StataSession) -> bool {
    is_ordered_model(session.e_returns())
}

fn is_ordered_model(e: &ReturnStore) -> bool {
    e.get_macro("cmd").is_some_and(|c| {
        matches!(
            c.to_ascii_lowercase().as_str(),
            "ologit" | "oprobit" | "slogit" | "gologit2"
        )
    })
}

/// Whether the results are those of a system of linear equations. Black-box: only for these does
/// `outreg2` show `e(r2_#)` and title a column of several equations with their names.
fn is_equation_system(e: &ReturnStore) -> bool {
    matches!(e.get_macro("cmd"), Some("sureg" | "reg3" | "mvreg"))
}

/// Whether `e(b)` names two or more equations; the cutpoints of an ordered model do not count.
fn has_several_equations(e: &ReturnStore) -> bool {
    !is_ordered_model(e) && equation_names(e).len() > 1
}

/// Names of the equations of `e(b)`, in order.
fn equation_names(e: &ReturnStore) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for (eq, _) in e.get_matrix("b").into_iter().flat_map(|b| &b.col_stripes) {
        if !eq.is_empty() && !names.contains(eq) {
            names.push(eq.clone());
        }
    }
    names
}

/// The equations that `eqkeep()` lists (each once, in the order typed) or `eqdrop()` leaves.
/// Black-box: `eqkeep()` counts the names as typed, whether or not the results have them.
fn chosen_equations(e: &ReturnStore, o: &Outreg2Opts) -> Vec<String> {
    match &o.eqkeep {
        Some(keep) => {
            let mut names: Vec<String> = Vec::new();
            for name in keep {
                if !names.contains(name) {
                    names.push(name.clone());
                }
            }
            names
        }
        None => {
            let mut names = equation_names(e);
            names.retain(|name| !o.eqdrop.contains(name));
            names
        }
    }
}

/// How `outreg2` lays out results with several equations.
enum EquationColumns {
    /// A column per entry: the equation whose rows it shows, and the name it goes by.
    Split(Vec<(String, String)>),
    /// One column with the rows of every equation; the names chosen are its title.
    Stacked(Vec<String>),
    /// No column, as `eqdrop()` names every equation.
    Dropped,
}

/// The part of a result with several equations that one column shows.
#[derive(Default)]
struct EquationView<'a> {
    /// The equation whose rows it shows, all without one.
    rows: Option<&'a str>,
    /// Which `e(r2_#)` it shows.
    r2_index: Option<usize>,
    /// Dependent variables other than `e(depvar)`.
    depvar: Option<String>,
    /// Title other than the dependent variable or its label.
    title: Option<String>,
    /// All equations share the column although the results could split.
    stacked: bool,
}

/// Columns of the active results, `None` for one equation or the `onecol` form.
///
/// Black-box Stata 19.5: `eqkeep()` with one name never splits, whatever the name, and with two
/// or more it splits every result with several equations (`splits` or not) into the listed ones.
/// A name that is not an equation repeats the rows of the one before it, r(111) if it is the
/// first. `eqdrop()` splits while more than one equation is left and, in a list, every result
/// before split as well (`splits`).
fn outreg2_equation_columns(
    e: &ReturnStore,
    o: &Outreg2Opts,
    splits: bool,
) -> Result<Option<EquationColumns>, SessionError> {
    if o.onecol || o.onecol_header || !has_several_equations(e) {
        return Ok(None);
    }
    let chosen = chosen_equations(e, o);
    let keeps = o.eqkeep.is_some();
    Ok(Some(match chosen.len() {
        0 if splits => EquationColumns::Dropped,
        2.. if keeps || splits => {
            let present = equation_names(e);
            let mut columns: Vec<(String, String)> = Vec::with_capacity(chosen.len());
            for name in chosen {
                let rows = if present.contains(&name) {
                    name.clone()
                } else if let Some((rows, _)) = columns.last() {
                    rows.clone()
                } else {
                    return Err(SessionError::runtime(
                        111,
                        format!("equation {name} not found"),
                    ));
                };
                columns.push((rows, name));
            }
            EquationColumns::Split(columns)
        }
        _ => EquationColumns::Stacked(chosen),
    }))
}

/// Column header of `outreg2 [m1 m2 ...]`; it takes the place of `cttop()`.
#[derive(Clone, Default)]
struct ListHeader {
    /// Rows above the dependent variable: the name of the stored result first.
    top: Vec<String>,
    /// Title rows for the dependent variable when they are not those of the column's own fit.
    depvar: Option<Vec<String>>,
    /// The `_est_<name>` variable of the stored result.
    sample_var: Option<String>,
}

/// The dependent variables of the results. Black-box: a table in `onecol` form knows only the first
/// one of an interval regression.
fn outreg2_depvars<'a>(e: &'a ReturnStore, o: &Outreg2Opts) -> &'a str {
    let depvars = e.get_macro("depvar").unwrap_or("");
    let interval = matches!(e.get_macro("cmd"), Some("intreg" | "xtintreg"));
    match interval && (o.onecol || o.onecol_header) {
        true => depvars.split_whitespace().next().unwrap_or(""),
        false => depvars,
    }
}

/// Header rows of a dependent variable. Under `label` its label splits at the commas into rows
/// (`Log (y), December 2011` stacks bottom-aligned above `VARIABLES`).
fn outreg2_depvar_title(session: &StataSession, depvar: &str, label: bool) -> Vec<String> {
    // Black-box: results without a dependent variable go by the name `y1`.
    let depvar = if depvar.is_empty() { "y1" } else { depvar };
    if label {
        variable_label(session, depvar)
            .split(',')
            .map(|part| part.split_whitespace().collect::<Vec<_>>().join(" "))
            .collect()
    } else {
        vec![depvar.to_string()]
    }
}

fn outreg2_columns_for_active(
    session: &StataSession,
    list_header: Option<&ListHeader>,
    o: &Outreg2Opts,
    equations: Option<&EquationColumns>,
) -> Result<Vec<Table2>, SessionError> {
    let e = session.e_returns();
    let mut view = EquationView::default();
    match equations {
        Some(EquationColumns::Split(columns)) => {
            let mut cols = Vec::with_capacity(columns.len());
            for (idx, (rows, name)) in columns.iter().enumerate() {
                // Black-box SSC `outreg2 [t1 s1]`: stored model name sits only over the first
                // equation column of each split model, not repeated over later equations;
                // `e(r2_#)` is indexed by column position, not by equation.
                let name_rows = usize::from(idx == 0);
                let name_only = list_header.map(|header| ListHeader {
                    top: header.top.iter().take(name_rows).cloned().collect(),
                    depvar: None,
                    sample_var: header.sample_var.clone(),
                });
                let view = EquationView {
                    rows: Some(rows),
                    r2_index: Some(idx),
                    depvar: Some(name.clone()),
                    ..EquationView::default()
                };
                cols.push(outreg2_column(session, name_only.as_ref(), &view, o)?);
            }
            return Ok(cols);
        }
        Some(EquationColumns::Stacked(names)) => {
            // Black-box: several equations in one column show the R-squared of the last one.
            view.r2_index = equation_names(e).len().checked_sub(1);
            view.stacked = true;
            let depvars = e.get_macro("depvar").unwrap_or("").split_whitespace();
            let depvars: Vec<&str> = depvars.collect();
            if depvars.len() > 1 {
                let system = is_equation_system(e);
                view.depvar = system.then(|| names.join(" "));
                // The title of the active results is not labelled; an entry of a list has its own.
                view.title = list_header.is_none().then(|| match system {
                    true => names.join(" "),
                    false => depvars.join(" ; "),
                });
            } else if list_header.is_none() {
                view.title = Some(depvars.join(" "));
            }
        }
        Some(EquationColumns::Dropped) => return Ok(Vec::new()),
        None => {}
    }
    Ok(vec![outreg2_column(session, list_header, &view, o)?])
}

/// The labels and values of `addstat()` as typed. Black-box Stata 19.5: only a comma inside of a
/// string is no separator.
fn split_addstat(typed: &str) -> Vec<String> {
    let mut items = vec![String::new()];
    let mut rest = typed;
    while let Some(c) = rest.chars().next() {
        let (token, next) = rest.split_at(quoted_len(rest).unwrap_or(c.len_utf8()));
        match items.last_mut() {
            Some(item) if token != "," => item.push_str(token),
            _ => items.push(String::new()),
        }
        rest = next;
    }
    items
}

/// The labels and values of `addstat()`, quotes included. Black-box Stata 19.5: parentheses that do
/// not pair up within a value are r(132) (`max(1, 2)`), also those of a string, and a blank item or a
/// label without a value is r(198).
fn addstat_items(typed: &str) -> Result<Vec<String>, SessionError> {
    let items = split_addstat(typed).into_iter();
    let items: Vec<String> = items.map(|item| item.trim().to_string()).collect();
    let mut values = items.iter().skip(1).step_by(2);
    if values.any(|value| value.matches('(').count() != value.matches(')').count()) {
        return Err(SessionError::runtime(
            132,
            "too many '(' or ')' in addstat()",
        ));
    }
    if !items.len().is_multiple_of(2) || items.iter().any(String::is_empty) {
        return Err(SessionError::syntax(
            "option addstat() requires label, value pairs",
        ));
    }
    Ok(items)
}

/// The text of a label of `addstat()` that holds a string. Black-box: what stands in front of a
/// quote mark is lost, and the label has to end with the string, which may not start with `'`.
fn addstat_label(item: &str, at: usize) -> Result<String, SessionError> {
    let mark = item.find('"').unwrap_or(0);
    let mark = mark - usize::from(item[..mark].ends_with('`'));
    let string = &item[mark..];
    let text = strip_string(string);
    if quoted_len(string) != Some(string.len()) || text.starts_with('\'') {
        let rc = if text.starts_with('\'') && at > 0 {
            133
        } else {
            198
        };
        return Err(SessionError::runtime(
            rc,
            format!("addstat() label {item} invalid"),
        ));
    }
    let text = text.split_once('"').map_or(text, |(_, text)| text);
    Ok(text.replace('"', "").trim().to_string())
}

/// A value of `addstat()` that holds a string. Black-box: a value that is one string counts as the
/// expression in it, but not the last one, which only fails with the error of that expression, if
/// it has one; any other value may not start with a string.
fn addstat_string(
    session: &StataSession,
    item: String,
    is_last: bool,
    has_adec: bool,
) -> Result<String, SessionError> {
    if !item.starts_with(['"', '`']) {
        return Ok(item);
    }
    let string = &item[..quoted_len(&item).unwrap_or(item.len())];
    if !is_last && string.len() == item.len() {
        return Ok(strip_string(&item).to_string());
    }
    if is_last {
        let _ = number_or_text(session, strip_string(string).trim())?;
    }
    let rc = if is_last && !has_adec { 132 } else { 198 };
    Err(SessionError::runtime(
        rc,
        format!("addstat() value {item} invalid"),
    ))
}

/// One `label, value` pair of `outreg2, addstat()`.
#[derive(Debug, Clone)]
struct AddstatValue {
    label: String,
    /// The expression, as far as `outreg2` still knows it.
    text: String,
    /// The number, `None` for a missing one, or the text that `adec()` prints instead.
    value: Result<Option<f64>, String>,
}

impl AddstatValue {
    /// The value in the column of a listed result, whose `e()` results are active; `list` is all of
    /// `addstat()`, as the call formatted it.
    ///
    /// Black-box Stata 19.5: a number of the call stays, but a text is computed again. Without a
    /// number, one with an `e()` prints as typed again if it still starts with something
    /// ([`addstat_starts_macro`]), else as `.`, and any other prints what its macro holds
    /// ([`addstat_macro`]).
    fn for_column(&self, session: &StataSession, list: &str) -> Result<Self, SessionError> {
        let mut out = self.clone();
        let Err(printed) = self.value.as_ref() else {
            return Ok(out);
        };
        if printed.is_empty() && !self.text.is_empty() {
            return Ok(out);
        }
        let value = number_or_text(session, &self.text)?;
        out.value = match value.unwrap_or_else(|found| macro_number(&found)) {
            None if !self.text.contains("e(") => {
                Err(addstat_macro(session, &self.text).unwrap_or_default())
            }
            None if addstat_starts_macro(session, &self.text, addstat_arguments(list, true)) => {
                return Ok(out);
            }
            None => Err(".".to_string()),
            found => Ok(found),
        };
        Ok(out)
    }
}

/// How many arguments `outreg2` has where it reads a value of `addstat(<list>)` as a macro name.
///
/// Black-box Stata 19.5: six, and one for each word of the list and the parentheses around it, with
/// a string as a word of its own. In the columns, the list has no blanks behind its commas.
fn addstat_arguments(list: &str, is_column: bool) -> usize {
    let list = if is_column { list.trim_end() } else { list };
    let mut words = 1;
    let (mut in_word, mut in_string, mut skips_blanks) = (true, false, is_column);
    for c in list.chars() {
        if c == '"' {
            words += usize::from(!in_string);
            in_string = !in_string;
            in_word = false;
            skips_blanks = false;
        } else if !in_string && c.is_whitespace() {
            in_word &= skips_blanks;
        } else if !in_string {
            words += usize::from(!in_word);
            in_word = true;
            skips_blanks = is_column && c == ',';
        }
    }
    6 + words + usize::from(!in_word)
}

/// Whether Stata finds something when it expands an `addstat()` value as if it were a macro name:
/// a result ([`addstat_macro`]), or one of the `arguments` for a leading number (`2*e(p)`).
fn addstat_starts_macro(session: &StataSession, text: &str, arguments: usize) -> bool {
    let end = text.find(|c: char| !c.is_alphanumeric() && c != '_');
    let word = &text[..end.unwrap_or(text.len())];
    let number = word.parse::<usize>().ok();
    number.is_some_and(|n| n <= arguments && n.to_string() == word)
        || addstat_macro(session, text).is_some_and(|found| !found.is_empty())
}

/// Format the values of `outreg2, addstat()`, as of the call or for the column of a result.
///
/// Black-box Stata 19.5: the call reads its formatted list again as `label, value` pairs, which take
/// the place of the values, rounded as they are, and are expressions for the columns
/// ([`AddstatValue::for_column`]). A thousands separator splits a value, so that labels may become
/// values (`Mean y` is r(111), the name of a variable its first value). In a column the pairs only
/// shift ([`comma_split_pairs`]).
fn format_addstat_rows(
    o: &mut Outreg2Opts,
    is_call: bool,
    clears: &mut bool,
) -> Result<Option<SessionError>, SessionError> {
    let missing = |text: &str| SessionError::syntax(format!("addstat() value `{text}` is missing"));
    let adec = o.stat_decimals();
    let mut rows = Vec::with_capacity(o.addstat_values.len());
    for AddstatValue { label, text, value } in &o.addstat_values {
        let cell = match value {
            // Black-box: only what the call formats loses the sign of a value that rounds to zero.
            Ok(Some(x)) => added_stat_text(*x, adec, o.sig, !is_call),
            // Black-box: a missing `e(name)` fails after the check of the names of `e()`.
            Ok(None) if plain_e_name(text).is_some() => return Ok(Some(missing(text))),
            Ok(None) => return Err(missing(text)),
            Err(text) => text.clone(),
        };
        rows.push((label.clone(), cell));
        *clears |= adec.is_none();
    }
    if is_call {
        // Labels, and values as printed, each with its expression.
        let mut parts = Vec::with_capacity(2 * rows.len());
        for (stat, (label, cell)) in o.addstat_values.iter().zip(&rows) {
            parts.push((label.clone(), label.clone()));
            let is_whole = stat.value.is_err() && !cell.contains(',');
            // Black-box: in a label's place, the call keeps the sign of what rounds to zero.
            let has_lost_sign =
                matches!(stat.value, Ok(Some(x)) if x < 0.0 && !cell.starts_with('-'));
            let cell = format!("{}{cell}", if has_lost_sign { "-" } else { "" });
            parts.extend(cell.split(',').map(|part| {
                let text = if is_whole { &stat.text } else { part };
                (part.to_string(), text.to_string())
            }));
        }
        let is_split = parts.len() > 2 * rows.len();
        if !parts.len().is_multiple_of(2) {
            // The names of `e()` and their values follow in the same list; the last value is missing.
            let names = o.estats.iter().flat_map(|name| [name.as_str(), "."]);
            parts.extend(names.chain(["?"]).map(|text| (text.into(), text.into())));
        }
        let pairs = parts.chunks(2).map(|pair| {
            let (printed, text) = pair[1].clone();
            let value = match printed.parse::<f64>() {
                Ok(x) if x.is_finite() => Ok(Some(x + 0.0)),
                _ => Err(printed),
            };
            // Black-box: an empty value in a label's place prints as `.`, but not a label `""`,
            // which has no expression (r(198) in a value's place).
            let label = match &pair[0] {
                (label, text) if label.is_empty() && !text.is_empty() => ".".to_string(),
                (label, _) => label.clone(),
            };
            AddstatValue { label, text, value }
        });
        o.addstat_values = pairs.collect();
        if is_split {
            let cell = |stat: &AddstatValue| match &stat.value {
                Ok(x) => added_stat_text(x.unwrap_or_default(), adec, o.sig, false),
                Err(text) => text.clone(),
            };
            let values = o.addstat_values.iter();
            rows = values
                .map(|stat| (stat.label.clone(), cell(stat)))
                .collect();
        }
    }
    // Black-box: the closing parenthesis of the list belongs to what comes last in it, and a value
    // ends at the first one.
    if let Some((_, text)) = rows.last_mut().filter(|_| o.estats.is_empty()) {
        *text = match text.split_once(')') {
            Some((head, rest)) if !rest.is_empty() => head.to_string(),
            None if text.is_empty() => ")".to_string(),
            _ => text.clone(),
        };
    }
    o.addstat_rows = rows;
    Ok(None)
}

/// The name in a plain `e(<name>)`.
fn plain_e_name(text: &str) -> Option<&str> {
    let name = text.strip_prefix("e(")?.strip_suffix(')')?;
    crate::commands::is_valid_stata_name_syntax(name).then_some(name)
}

/// The failure of a matrix in place of a number.
fn refused_matrix(rc: i32) -> SessionError {
    SessionError::runtime(rc, "matrix in place of a number")
}

/// Take the matrices out of an expression; returns whether it is one itself. `refused` is the
/// return code of one in place of a number.
///
/// Black-box: a matrix is r(109) as an argument of a function, after `!` and beside `^`, in the
/// order in which the expression is read, like a string there, which takes its place. Beside
/// another operator, it is r(509) after all other failures, whatever is on the other side.
fn remove_matrices(
    session: &StataSession,
    expr: &mut Expr,
    refused: &mut Option<i32>,
) -> Result<bool, SessionError> {
    let mut number = |expr: &mut Expr| {
        if remove_matrices(session, expr, refused)? {
            *refused = Some(109);
            *expr = Expr::Str(String::new());
        }
        Ok::<_, SessionError>(())
    };
    match expr {
        // Variables, their abbreviations and scalars come before matrices.
        Expr::Ident(name) => {
            let is_matrix = session.matrix(name).is_some();
            return Ok(is_matrix && eval_expr(expr, session, None).is_err());
        }
        Expr::Subscript { name, index } => {
            // Only variables have elements. The first one fails otherwise.
            let first = parse_expr(&format!("{name}[1]"))?;
            match eval_expr(&first, session, None) {
                Ok(_) => number(index)?,
                Err(_) => *expr = first,
            }
        }
        Expr::Unary { op, expr } => match (*op, &**expr) {
            (UnaryOp::Neg, _) | (UnaryOp::Plus, Expr::Num(_)) => {
                if remove_matrices(session, expr, refused)? {
                    return Err(refused_matrix(509));
                }
            }
            // Black-box: neither `+x` nor `!-x` is an expression.
            (UnaryOp::Plus, _)
            | (
                _,
                Expr::Unary {
                    op: UnaryOp::Neg, ..
                },
            ) => {
                return Err(SessionError::syntax("invalid syntax"));
            }
            _ => number(expr)?,
        },
        Expr::Binary { op, left, right } if *op == BinaryOp::Pow => {
            number(left)?;
            number(right)?;
        }
        Expr::Binary { left, right, .. } => {
            let is_left = remove_matrices(session, left, refused)?;
            let other = match (is_left, remove_matrices(session, right, refused)?) {
                (true, true) => return Err(refused_matrix(509)),
                (false, false) => return Ok(false),
                _ => {
                    if is_left {
                        right.clone()
                    } else {
                        left.clone()
                    }
                }
            };
            refused.get_or_insert(509);
            let (name, args) = ("missing".into(), vec![*other]);
            *expr = Expr::Call { name, args };
        }
        Expr::Call { name, args } => {
            let results = match name.as_str() {
                "e" => Some(session.e_returns()),
                "r" => Some(session.r_returns()),
                "c" | "s" | "scalar" => return Ok(false),
                _ => None,
            };
            if let Some(results) = results {
                return Ok(matches!(args.as_slice(), [Expr::Ident(name)]
                    if results.get_value(name).is_none() && results.get_matrix(name).is_some()));
            }
            // How many arguments may be a matrix. None may compute with one.
            let matrices = match name.as_str() {
                "el" | "rownumb" | "colnumb" => 1,
                "rowsof" | "colsof" | "trace" | "det" | "issymmetric" | "matmissing"
                | "mreldif" | "diag0cnt" => 2,
                _ => 0,
            };
            for (at, arg) in args.iter_mut().enumerate() {
                match arg {
                    // Black-box: a direct element is an unknown matrix there (`rowsof(x[e(s)])`).
                    Expr::Subscript { name, .. } if matrices == 2 => {
                        *arg = Expr::Ident(format!("{name}[]"));
                    }
                    // What computes a matrix there fails at once.
                    _ if at < matrices => {
                        let mut inner = None;
                        remove_matrices(session, arg, &mut inner)?;
                        inner.map_or(Ok(()), |rc| Err(refused_matrix(rc)))?;
                    }
                    _ => number(arg)?,
                }
            }
        }
        _ => {}
    }
    Ok(false)
}

/// The failure of a text that is an expression only up to some place. Black-box: that part is
/// computed first (`Mean y`, `N/T.`), what follows a comma is an option (`x, z`), and there is no
/// blank between a name and a parenthesis (`Chi2 (2)`) or bracket.
fn cut_failure(session: &StataSession, text: &str, is_parsed: bool) -> Option<SessionError> {
    for (at, cut) in text.char_indices().rev() {
        let head = text[..at].trim_end();
        let rest = text[at + cut.len_utf8()..].trim_start();
        let is_operand = |c: char| c.is_alphanumeric() || "_.(\"".contains(c);
        let is_cut = match cut {
            ' ' => !is_parsed || rest.starts_with(['(', '[']),
            ',' | '{' => !is_parsed,
            _ => !is_parsed && "+-*/^&|<>".contains(cut) && rest.starts_with(is_operand),
        };
        if is_cut && parse_expr(head).is_ok() {
            return Some(match number_or_text(session, head) {
                Err(first) => first,
                Ok(_) if cut == ',' || rest.starts_with([',', '[']) => {
                    SessionError::runtime(101, "options not allowed")
                }
                Ok(_) => SessionError::syntax(format!("{text} invalid")),
            });
        }
    }
    None
}

/// The number of an expression (`None` if it is missing), or its text.
fn number_or_text(
    session: &StataSession,
    text: &str,
) -> Result<Result<Option<f64>, String>, SessionError> {
    let parsed = parse_expr(text);
    if let Some(err) = cut_failure(session, text, parsed.is_ok()) {
        return Err(err);
    }
    let mut refused = None;
    let mut expr = parsed?;
    if remove_matrices(session, &mut expr, &mut refused)? {
        return Err(refused_matrix(109));
    }
    let value = eval_expr(&expr, session, None).map_err(|err| match err.rc() {
        199 => SessionError::runtime(133, format!("unknown function in {text}")),
        _ => err,
    })?;
    if let Some(rc) = refused {
        return Err(refused_matrix(rc));
    }
    Ok(match value.as_bytes_if_string() {
        Some(found) => Err(String::from_utf8_lossy(found).into_owned()),
        None => Ok(value.as_num()?.finite()),
    })
}

/// The `e()`, `r()` or `c()` result that an `addstat()` value starts with, as text. Black-box:
/// Stata expands the value as if it were a macro name, which ignores all that comes after the
/// closing parenthesis (`e(depvar)+"x"` is the text of `e(depvar)`).
fn addstat_macro(session: &StataSession, text: &str) -> Option<String> {
    let call = &text[..=text.find(')')?];
    let name = call[..call.len() - 1].strip_prefix(['e', 'r', 'c'])?;
    let name = name.strip_prefix('(')?.trim();
    if !crate::commands::is_valid_stata_name_syntax(name) {
        return None;
    }
    match number_or_text(session, call).ok()? {
        Err(found) => Some(found),
        Ok(Some(x)) => Some(x.to_string()),
        Ok(None) => {
            let exists = match call.as_bytes()[0] {
                b'e' => session.e_returns().get_value(name).is_some(),
                b'r' => session.r_returns().get_value(name).is_some(),
                _ => crate::commands::data_glue::c_setting(session, name)
                    .or_else(|| crate::runtime::ado_spine::c_value(session, name))
                    .is_some(),
            };
            exists.then(|| ".".into())
        }
    }
}

/// The `e(p)` that `outreg2` computes where the results have none, as those of `regress` and
/// `ivregress`; `None` in it is a missing one.
///
/// Black-box Stata 19.5: from `e(F)` with both degrees of freedom, else from `e(chi2)`, whether
/// these are scalars or macros. It only stands in for a plain `e(p)`.
fn computed_p(e: &ReturnStore) -> Option<Option<f64>> {
    if e.get_value("p").is_some() || e.get_matrix("p").is_some() {
        return None;
    }
    let number = |name: &str| match e.get_value(name)? {
        StataScalar::Float(x) => Some(x),
        StataScalar::String(text) => Some(macro_number(&text).unwrap_or(f64::NAN)),
        _ => Some(f64::NAN),
    };
    let df_m = number("df_m")?;
    let p = match (number("F"), number("df_r")) {
        (Some(f), Some(df_r)) => f_tail(df_m, df_r, f),
        _ => chi2_tail(df_m, number("chi2")?),
    };
    Some(Some(p).filter(|p| p.is_finite()))
}

/// The value of an `addstat()` expression: a number, `None` for a missing one, or the text that
/// `adec()` prints instead.
///
/// Black-box Stata 19.5: a string is good if it spells a number. Any other text, and a missing
/// number, is computed again from the macro that the expression starts with (`e(depvar)` is the
/// first value of that variable, `e(N)/0` that of `e(N)`), r(198) without one or if it gives a
/// string again. Under `adec()`, an expression with an `e()` that has no number prints as typed, up
/// to a quote mark, or as nothing if [`addstat_starts_macro`] is false. With `e(<names>)`
/// the text in front of a quote mark is read again: r(198) if it ends with a blank or the string
/// has compound quotes, else the operator at its end goes away, and the pairs behind it do too. The
/// strings may not hold a comma, nor a blank without `e(<names>)`: r(109) at the end of the list,
/// else r(198).
fn addstat_value(
    session: &StataSession,
    text: &str,
    is_last: bool,
    o: &Outreg2Opts,
    clears: &mut bool,
) -> Result<Result<Option<f64>, String>, SessionError> {
    let has_adec = o.adec.is_some();
    let no_number = || SessionError::syntax(format!("{text} is no number"));
    if text == "e(p)"
        && let Some(p) = computed_p(session.e_returns())
    {
        return p.map(|p| Ok(Some(p))).ok_or_else(no_number);
    }
    let value = number_or_text(session, text)?;
    let is_string = value.is_err();
    if let Some(x) = value.unwrap_or_else(|found| macro_number(&found)) {
        return Ok(Ok(Some(x)));
    }
    let found = addstat_macro(session, text).filter(|found| !found.is_empty());
    if has_adec && text.contains("e(") {
        let arguments = addstat_arguments(o.addstat.as_deref().unwrap_or(""), false);
        if !addstat_starts_macro(session, text, arguments) {
            return Ok(Err(String::new()));
        }
        let mut printed = text;
        if let Some(at) = text.find(['"', '`']) {
            printed = &text[..at];
            let has_names = !o.estats.is_empty();
            let mut strings = text.split('"').skip(1).step_by(2);
            if strings.any(|text| text.contains(',') || (!has_names && text.contains(' '))) {
                let rc = if is_last && !has_names { 109 } else { 198 };
                return Err(SessionError::runtime(rc, format!("{text} invalid")));
            }
            if has_names && (printed.ends_with(' ') || o.addstat_compound) {
                return Err(SessionError::syntax(format!("{text} invalid")));
            }
            if has_names {
                printed = printed.trim_end_matches(['+', ' ']);
            }
        }
        return Ok(Err(printed.trim().to_string()));
    }
    let Some(found) = found else {
        // Black-box: without `adec()`, a missing number without an `e()` or a macro fails as soon as
        // the other values are computed.
        return match text.contains("e(") || (has_adec && !is_string) {
            true => Ok(Ok(None)),
            false => Err(no_number()),
        };
    };
    *clears = true;
    match number_or_text(session, &found)?.unwrap_or_else(|again| macro_number(&again)) {
        None if has_adec => Ok(Err(String::new())),
        None if is_string => Err(no_number()),
        found => Ok(Ok(found)),
    }
}

/// Compute the values and rows of `outreg2, addstat()`; returns the failures that Stata reports only
/// after other checks, in front of and behind that of the names of `e()`.
///
/// Black-box Stata 19.5: the expressions are computed first, from the results active when
/// `outreg2` is called, so every column of `outreg2 [m1 m2], addstat(F, e(F))` shows the same
/// value ([`addstat_value`], but see [`AddstatValue::for_column`]); a matrix is r(109) and a missing
/// value (an `e()` or `r()` result that does not exist included) r(198). Without `adec()` the first
/// formatted value clears `r()`; with it, formatting comes after the checks of other options.
fn outreg2_addstat_rows(
    session: &StataSession,
    o: &mut Outreg2Opts,
    clears: &mut bool,
) -> Result<[Option<SessionError>; 2], SessionError> {
    let Some(typed) = &o.addstat else {
        return Ok([None, None]);
    };
    let items = addstat_items(typed)?;
    let e = session.e_returns();
    // Black-box: the text of a macro takes its place in the list, so its commas shift the pairs
    // after it, except where `adec()` prints an `e()` as typed.
    let mut spliced = Vec::with_capacity(items.len());
    let last = items.len() - 1;
    let (mut has_quoted_label, mut deferred) = (false, None);
    let is_text = |item: &str| matches!(number_or_text(session, item), Ok(Err(_)));
    for (at, item) in items.into_iter().enumerate() {
        let item = match item.contains('"') {
            true if at % 2 == 0 => {
                has_quoted_label = true;
                addstat_label(&item, at)?
            }
            true => match addstat_string(session, item, at == last, o.adec.is_some()) {
                Err(err) if at == last && err.rc() == 198 => {
                    deferred = Some(err);
                    ".".into()
                }
                item => item?,
            },
            false => item,
        };
        let is_expanded = at % 2 == 1 && !(o.adec.is_some() && item.contains("e("));
        let found = addstat_macro(session, &item).filter(|_| is_expanded);
        match found.filter(|found| found.contains(',') && is_text(&item)) {
            Some(found) => {
                *clears = true;
                spliced.extend(found.split(',').map(|part| part.trim().to_string()));
            }
            None => spliced.push(item),
        }
    }
    let mut values = Vec::with_capacity(spliced.len() / 2);
    let (mut kept, mut missing) = (usize::MAX, None);
    let last_label = spliced.len().saturating_sub(2);
    for (at, pair) in spliced.chunks(2).enumerate() {
        let [label, text] = pair else {
            let text = format!("addstat() value `{}` is missing", pair[0]);
            return Err(SessionError::syntax(text));
        };
        // Black-box: a plain `e(name)`, and a string beside `adec()`, fail after the other checks.
        let name = plain_e_name(text);
        if name.is_some_and(|name| e.get_value(name).is_none() && e.get_matrix(name).is_some()) {
            return Err(SessionError::type_mismatch(format!("{text} is a matrix")));
        }
        let value = match addstat_value(session, text, 2 * at >= last_label, o, clears) {
            Err(err) if name.is_some() || (o.adec.is_some() && is_text(text)) => {
                deferred.get_or_insert(err);
                Ok(None)
            }
            Err(err) if matches!(number_or_text(session, text), Ok(Ok(None))) => {
                missing.get_or_insert(err);
                Ok(None)
            }
            value => value?,
        };
        let mut text = text.clone();
        if let Err(printed) = &value
            && !printed.is_empty()
            && text.contains(['"', '`'])
        {
            kept = kept.min(values.len() + 1);
            // The names of `e()` leave only what is printed.
            if !o.estats.is_empty() {
                text.clone_from(printed);
            }
        }
        values.push(AddstatValue {
            label: label.clone(),
            text,
            value,
        });
    }
    missing.map_or(Ok(()), Err)?;
    // Black-box: a quoted label does not go together with `e()`.
    if has_quoted_label && !o.estats.is_empty() {
        deferred = Some(SessionError::syntax("addstat() labels may not be quoted"));
    }
    if deferred.is_some() {
        return Ok([deferred, None]);
    }
    if !o.estats.is_empty() {
        values.truncate(kept);
    }
    o.addstat_values = values;
    Ok(match format_addstat_rows(o, true, clears) {
        Ok(failure) => [None, failure],
        Err(err) => [Some(err), None],
    })
}

/// `Number of <e(ivar)>` row of panel results. Mixed-effects estimators (`mixed` / `xtmixed` /
/// `melogit`) post their group counts in matrix `e(N_g)`, whose first element SSC `outreg2`
/// reports as `Number of groups`.
fn group_count_row(session: &StataSession) -> Option<(String, String)> {
    let e = session.e_returns();
    let ivar = e.get_macro("ivar").unwrap_or("").trim();
    if let Some(n_g) = e_scalar(session, "N_g")
        && !ivar.is_empty()
    {
        return Some((format!("Number of {ivar}"), fixed_with_commas(n_g, 0)));
    }
    match e.get_matrix("N_g")?.values.first()? {
        MatrixCell::Finite(n_g) => Some(("Number of groups".into(), fixed_with_commas(*n_g, 0))),
        _ => None,
    }
}

/// Check the names of `outreg2, e(<names>)` against the results `e` of a column.
///
/// Black-box Stata 19.5: they fail in the order given, r(198) for what is not a name and r(109)
/// for a matrix.
fn check_outreg2_e_names(e: &ReturnStore, o: &Outreg2Opts) -> Result<(), SessionError> {
    for name in o.estats.iter().filter(|_| !o.estats_all) {
        if !crate::commands::is_valid_stata_name_syntax(name) {
            return Err(SessionError::syntax(format!("{name} invalid name")));
        }
        if e.get_value(name).is_none() && e.get_matrix(name).is_some() {
            let text = format!("e({name}) is a matrix");
            return Err(SessionError::type_mismatch(text));
        }
        if name == "p" && o.adec.is_none() && computed_p(e) == Some(None) {
            return Err(SessionError::syntax("e(p) is missing"));
        }
    }
    Ok(())
}

/// Compute and format the `addstat()` rows of the active results; `called` are the values as of the
/// call.
fn column_addstat_rows(
    session: &StataSession,
    called: &[AddstatValue],
    o: &mut Outreg2Opts,
) -> Result<(), SessionError> {
    if called.iter().all(|stat| stat.value.is_ok()) {
        return Ok(());
    }
    // Black-box: this list has the labels as typed, with their quotes and blanks, but the values as
    // the call printed them.
    let typed = split_addstat(o.addstat.as_deref().unwrap_or(""));
    let mut labels = typed.iter().step_by(2);
    let mut list = String::new();
    for AddstatValue { label, text, value } in called {
        let mut left = labels.clone();
        let item = left.find(|item| item.replace('"', "").trim() == label);
        if item.is_some() {
            labels = left;
        }
        list += item.unwrap_or(label);
        list += ",";
        list += value.as_ref().err().unwrap_or(text);
        list += ",";
    }
    list.pop();
    let values = called.iter().map(|stat| stat.for_column(session, &list));
    o.addstat_values = values.collect::<Result<_, _>>()?;
    match format_addstat_rows(o, false, &mut false)? {
        Some(err) => Err(err),
        None => Ok(()),
    }
}

/// Rows of `outreg2, e(<names>)`; `sample_var` is the `_est_<name>` variable of a listed result.
///
/// Black-box Stata 19.5: a scalar and a macro that holds a number are printed in the table's
/// number format, `.` stands for a result the fit does not have, and `e(sample)` is `1` or `0` for the first observation. A missing scalar prints as its code and
/// a macro as its text, but under `adec()` both turn into `e(<name>)`. When the first added
/// statistic of the column is not a number, `adec()` stops counting: the others get 2 decimals.
fn outreg2_e_rows(
    session: &StataSession,
    names: &[String],
    sample_var: Option<&str>,
    o: &Outreg2Opts,
) -> Vec<(String, String)> {
    let e = session.e_returns();
    let mut adec = o.stat_decimals();
    let mut rows: Vec<(String, String)> = Vec::with_capacity(names.len());
    for name in names {
        if rows.iter().any(|(label, _)| label == name) {
            continue;
        }
        // `Err` holds what is not a number: its text, empty for a result that does not exist.
        let value = match e.get_value(name) {
            Some(StataScalar::Float(v)) if v.is_finite() => Ok(v),
            Some(StataScalar::String(text)) => macro_number(&text).ok_or(text),
            Some(StataScalar::Missing(code)) => Err(code.to_string()),
            Some(_) => Err(".".to_string()),
            None if name == "p" => computed_p(e).flatten().ok_or(String::new()),
            None if name == "sample" => Ok(f64::from(u8::from(first_obs_in_sample(
                session, sample_var,
            )))),
            None => Err(String::new()),
        };
        if rows.is_empty() && o.addstat_rows.is_empty() && value.is_err() {
            adec = adec.map(|_| 2);
        }
        let text = match value {
            Ok(v) => added_stat_text(v, adec, o.sig, true),
            Err(text) if text.is_empty() => ".".to_string(),
            Err(_) if adec.is_some() => format!("e({name})"),
            Err(text) => text,
        };
        rows.push((name.clone(), text));
    }
    rows
}

/// The number a macro's text spells, if it is one; its exponent may be written `d` or `e`.
fn macro_number(text: &str) -> Option<f64> {
    let text = text.trim();
    text.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '-' | '+'))
        .then(|| text.replace(['d', 'D'], "e").parse::<f64>().ok())
        .flatten()
        .filter(|v| v.is_finite())
}

/// `e(sample)` of the first observation: from the variable `estimates store` keeps it in for a
/// listed result, else from the active one (0 for results posted without a sample).
fn first_obs_in_sample(session: &StataSession, sample_var: Option<&str>) -> bool {
    match sample_var {
        Some(var) => session
            .dataset()
            .variable(var)
            .and_then(|v| v.data().get_num(0))
            .is_some_and(|used| used.finite() == Some(1.0)),
        None => session
            .e_sample()
            .and_then(|mask| mask.first().copied())
            .unwrap_or(false),
    }
}

/// Entry of [`ReturnStore::scalar_order`] that closes a list written by
/// [`reverse_e_scalar_list`]: names before it are Stata's own `e()` scalar list, names after it
/// were posted later. It is never a scalar name, so [`ReturnStore::scalar_names_in_posting_order`]
/// skips it.
const E_SCALAR_LIST_END: &str = "\u{1}e-scalar-list";

/// The `e()` scalars of `e` in the order Stata walks them for `outreg2, e(all)`: the saved list
/// (newer postings first) once [`reverse_e_scalar_list`] ran, else the order of a fresh fit.
fn e_scalar_list(e: &ReturnStore) -> Vec<String> {
    let Some(end) = e.scalar_order.iter().rposition(|n| n == E_SCALAR_LIST_END) else {
        return fresh_e_scalar_list(e);
    };
    let mut out: Vec<String> = Vec::with_capacity(e.scalars.len());
    for name in e.scalar_order[end + 1..]
        .iter()
        .rev()
        .chain(&e.scalar_order[..end])
        .chain(e.scalars.keys())
    {
        if e.scalars.contains_key(name) && !out.contains(name) {
            out.push(name.clone());
        }
    }
    out
}

/// Whether the active results are those stored as `name`. Black-box: `ereturn` turns them into
/// results of their own, also when only their `e(sample)` is new, so that `outreg2 [name]` takes
/// the stored ones.
pub(crate) fn active_is_stored(session: &StataSession, name: &str) -> bool {
    let active = session.e_returns();
    let same = |stored: &ReturnStore| {
        let macros = |e: &ReturnStore| -> BTreeMap<String, String> {
            let kept = e.macros.iter();
            kept.filter(|(name, _)| !name.starts_with("_estimates_"))
                .map(|(name, text)| (name.clone(), text.clone()))
                .collect()
        };
        stored.scalars == active.scalars
            && stored.matrices == active.matrices
            && macros(stored) == macros(active)
    };
    // `estadd ...: name` takes the sample from `_est_<name>`, which the user may have changed.
    let sample = session.e_sample();
    let in_variable = |variable: &str| {
        let var = session.dataset().variable(variable);
        let used = |(row, used): (usize, &bool)| {
            let cell = var.and_then(|var| var.data().get_num(row));
            *used == cell.is_some_and(|cell| cell.finite().is_some_and(|x| x != 0.0))
        };
        sample.is_some() == var.is_some() && sample.unwrap_or_default().iter().enumerate().all(used)
    };
    let stored_sample = session.stored_estimate_sample(name);
    active.get_macro("_estimates_name") == Some(name)
        && session.stored_estimates().get(name).is_some_and(|slot| {
            same(&slot.e_returns)
                && (stored_sample.is_none_or(|stored| sample == Some(stored))
                    || in_variable(&slot.effective_sample_var()))
        })
}

/// Reverse the order in which Stata lists the scalars of `e`.
///
/// Black-box Stata 19.5: results copied into or out of storage come back with their `e()` scalar
/// list reversed. Each `outreg2` call leaves the active list reversed (whether or not it
/// succeeds), and each `estimates restore` that really swaps results in hands back the reversed
/// list and leaves the stored one reversed for the next restore. `outreg2, e(all)` prints that
/// list, so the same results print in alternating directions.
pub(crate) fn reverse_e_scalar_list(e: &mut ReturnStore) {
    if e.scalars.is_empty() {
        return;
    }
    let mut list = e_scalar_list(e);
    list.reverse();
    list.push(E_SCALAR_LIST_END.to_string());
    e.scalar_order = list;
}

/// What `estadd` does to the `e()` scalar list before it posts. Black-box Stata 19.5: each call on
/// stored results, a failed one too, hands back the reverse of the stored list, whatever
/// `outreg2` has done to the active one since, and stores it; results that are not stored keep
/// theirs. Returns whether the active results are stored.
pub(crate) fn reverse_stored_scalar_list(session: &mut StataSession) -> bool {
    let name = session.e_returns().get_macro("_estimates_name");
    let Some(name) = name.filter(|name| active_is_stored(session, name)) else {
        return false;
    };
    let name = name.to_string();
    if let Some(slot) = session.stored_estimates_mut().get_mut(&name) {
        reverse_e_scalar_list(&mut slot.e_returns);
        let order = slot.e_returns.scalar_order.clone();
        session.e_returns_mut().scalar_order = order;
    }
    true
}

/// Order of the scalars `ivregress` posts, newest first (black-box Stata 19.5).
fn ivregress_scalar_order(e: &ReturnStore, has_clust: bool) -> Vec<&'static str> {
    let small = e.scalars.contains_key("F");
    let two_stage = e.get_macro("estimator") == Some("2sls");
    let robust = e.scalars.contains_key("rank_mb");
    let mut order: Vec<&str> = Vec::with_capacity(20);
    if !two_stage {
        order.push("rank");
    }
    if small && has_clust {
        order.push("df_r");
    }
    order.extend(["N_clust", "iterations", "k_endog"]);
    order.extend(if small { &["F"][..] } else { &["df_r", "chi2"] });
    if two_stage && robust {
        order.extend(["rank", "rank_mb"]);
    }
    order.extend(["r2_a", "r2"]);
    order.extend(if two_stage {
        &["df_m"][..]
    } else {
        &["mss", "rmse"]
    });
    if small && !has_clust {
        order.push("df_r");
    }
    if !two_stage {
        order.extend(["df_m", "rss", "kappa", "J"]);
        return order;
    }
    if !robust {
        order.push("rank");
    }
    order.extend(["rmse", "rss", "tss", "mss", "kappa"]);
    order
}

/// Names the first block of Stata's `e()` scalar list holds.
const E_SCALAR_BLOCK: usize = 20;

/// Scalars of a fresh fit in the order black-box Stata 19.5 lists them (`outreg2, e(all)`).
///
/// Stata keeps a first block of up to 20 names, printed newest first, and prints the rest of the
/// list after it. A scalar posted later joins the first block while that has room and otherwise
/// goes right behind it. The estimator's own scalars follow Stata's per-command order; a scalar
/// that order does not know comes last.
fn fresh_e_scalar_list(e: &ReturnStore) -> Vec<String> {
    let posted_rev: Vec<String> = e
        .scalar_names_in_posting_order()
        .into_iter()
        .rev()
        .map(str::to_string)
        .collect();
    let has_clust = posted_rev.iter().any(|s| s == "N_clust");
    let is_robust = e
        .get_macro("vcetype")
        .is_some_and(|v| v.eq_ignore_ascii_case("Robust"));
    let cmd = e.get_macro("cmd").unwrap_or("").to_ascii_lowercase();
    let ivregress;
    let canonical: Option<&[&str]> = match cmd.as_str() {
        "regress" => Some(&[
            "rank", "ll_0", "ll", "r2_a", "rss", "mss", "rmse", "r2", "F", "df_r", "df_m", "sum_w",
            "N_clust",
        ]),
        "dprobit" => Some(&[
            "offbar", "xbar", "pbar", "N_cds", "N_cdf", "r2_p", "chi2", "df_m", "ll", "ll_0",
            "N_clust",
        ]),
        "logit" | "probit" | "logistic" => {
            if has_clust {
                Some(&[
                    "N_cds",
                    "N_cdf",
                    "p",
                    "chi2",
                    "df_m",
                    "ll_0",
                    "k_eq_model",
                    "ll",
                    "N_clust",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                    "r2_p",
                ])
            } else {
                Some(&[
                    "r2_p",
                    "N_cds",
                    "N_cdf",
                    "p",
                    "chi2",
                    "df_m",
                    "ll_0",
                    "k_eq_model",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                ])
            }
        }
        "nbreg" => {
            let (is_nocons, is_consonly) =
                match (finite_scalar(e, "noconstant"), finite_scalar(e, "consonly")) {
                    (Some(nc), Some(co)) => (nc == 1.0, co == 1.0),
                    (Some(nc), None) => (nc == 1.0, false),
                    (None, Some(co)) => (false, co == 1.0),
                    (None, None) => {
                        if let Some(b) = e.get_matrix("b") {
                            let first_eq = b.col_stripes.first().map(|(eq, _)| eq.as_str());
                            let main_terms: Vec<&str> = b
                                .col_stripes
                                .iter()
                                .filter(|(eq, _)| Some(eq.as_str()) == first_eq)
                                .map(|(_, nm)| nm.as_str())
                                .collect();
                            let has_cons = main_terms.contains(&"_cons");
                            (!has_cons, has_cons && main_terms.len() == 1)
                        } else {
                            (false, false)
                        }
                    }
                };
            if has_clust {
                if is_nocons || is_consonly {
                    Some(&[
                        "alpha",
                        "delta",
                        "k_aux",
                        "r2_p",
                        "p",
                        "chi2",
                        "df_m",
                        "rank0",
                        "ll_0",
                        "k_eq_model",
                        "ll",
                        "N_clust",
                        "k_autoCns",
                        "rc",
                        "converged",
                        "k_dv",
                        "consonly",
                        "noconstant",
                        "k_eq",
                        "k",
                        "ic",
                        "rank",
                    ])
                } else {
                    Some(&[
                        "r2_p",
                        "p",
                        "chi2",
                        "df_m",
                        "rank0",
                        "ll_0",
                        "k_eq_model",
                        "ll",
                        "N_clust",
                        "k_autoCns",
                        "rc",
                        "converged",
                        "k_dv",
                        "consonly",
                        "noconstant",
                        "k_eq",
                        "k",
                        "ic",
                        "rank",
                        "alpha",
                        "delta",
                        "k_aux",
                    ])
                }
            } else if e.get_scalar("chi2_c").is_none() {
                // `nbreg, vce(robust)` (no LR test of alpha=0): standard fits post `alpha`/`delta`
                // last, while `noconstant` or constant-only fits post it ahead of `k_aux`.
                if is_nocons || is_consonly {
                    Some(&[
                        "alpha",
                        "delta",
                        "k_aux",
                        "r2_p",
                        "p",
                        "chi2",
                        "df_m",
                        "rank0",
                        "ll_0",
                        "k_eq_model",
                        "ll",
                        "k_autoCns",
                        "rc",
                        "converged",
                        "k_dv",
                        "consonly",
                        "noconstant",
                        "k_eq",
                        "k",
                        "ic",
                        "rank",
                    ])
                } else {
                    Some(&[
                        "k_aux",
                        "r2_p",
                        "p",
                        "chi2",
                        "df_m",
                        "rank0",
                        "ll_0",
                        "k_eq_model",
                        "ll",
                        "k_autoCns",
                        "rc",
                        "converged",
                        "k_dv",
                        "consonly",
                        "noconstant",
                        "k_eq",
                        "k",
                        "ic",
                        "rank",
                        "alpha",
                        "delta",
                    ])
                }
            } else if is_nocons {
                Some(&[
                    "k_aux",
                    "r2_p",
                    "chi2_c",
                    "ll_c",
                    "p",
                    "chi2",
                    "df_m",
                    "rank0",
                    "ll_0",
                    "k_eq_model",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                    "alpha",
                    "delta",
                ])
            } else {
                Some(&[
                    "chi2_c",
                    "ll_c",
                    "p",
                    "chi2",
                    "df_m",
                    "rank0",
                    "ll_0",
                    "k_eq_model",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                    "alpha",
                    "delta",
                    "k_aux",
                    "r2_p",
                ])
            }
        }
        "ologit" | "oprobit" => {
            if has_clust {
                Some(&[
                    "k_cat",
                    "N_cd",
                    "p",
                    "chi2",
                    "df_m",
                    "ll_0",
                    "k_eq_model",
                    "ll",
                    "N_clust",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                    "version",
                    "r2_p",
                    "k_aux",
                ])
            } else {
                Some(&[
                    "k_aux",
                    "k_cat",
                    "N_cd",
                    "p",
                    "chi2",
                    "df_m",
                    "ll_0",
                    "k_eq_model",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                    "version",
                    "r2_p",
                ])
            }
        }
        "mlogit" => {
            if has_clust {
                Some(&[
                    "k_eq_model",
                    "k_eq",
                    "ibaseout",
                    "N_cd",
                    "p",
                    "chi2",
                    "df_m",
                    "ll_0",
                    "ll",
                    "N_clust",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k",
                    "ic",
                    "rank",
                    "k_eq_base",
                    "k_eform",
                    "r2_p",
                    "k_out",
                    "baseout",
                ])
            } else {
                Some(&[
                    "k_eq_model",
                    "k_eq",
                    "baseout",
                    "ibaseout",
                    "N_cd",
                    "p",
                    "chi2",
                    "df_m",
                    "ll_0",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k",
                    "ic",
                    "rank",
                    "k_eq_base",
                    "k_eform",
                    "r2_p",
                    "k_out",
                ])
            }
        }
        "clogit" => {
            if has_clust {
                Some(&[
                    "N_clust",
                    "p",
                    "chi2",
                    "ll_0",
                    "N_group_drop",
                    "N_drop",
                    "df_m",
                    "k_eq_model",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                    "r2_p",
                ])
            } else if is_robust {
                Some(&[
                    "r2_p",
                    "p",
                    "chi2",
                    "ll_0",
                    "N_group_drop",
                    "N_drop",
                    "df_m",
                    "k_eq_model",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                ])
            } else {
                Some(&[
                    "r2_p",
                    "N_group_drop",
                    "N_drop",
                    "p",
                    "chi2",
                    "df_m",
                    "ll_0",
                    "k_eq_model",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "k_dv",
                    "consonly",
                    "noconstant",
                    "k_eq",
                    "k",
                    "ic",
                    "rank",
                ])
            }
        }
        "tobit" => {
            if has_clust {
                Some(&[
                    "k_rs",
                    "k_eq_model",
                    "k_dv",
                    "fmmcmd",
                    "irtcmd",
                    "xtcmd",
                    "mecmd",
                    "k_eq",
                    "k",
                    "estimates",
                    "ll",
                    "N_clust",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "consonly",
                    "noconstant",
                    "ic",
                    "rank",
                    "N_groups",
                    "k_rc",
                    "N_rc",
                    "N_lc",
                    "N_unc",
                    "version",
                    "k_aux",
                    "p",
                    "F",
                    "df_m",
                    "ll_0",
                    "r2_p",
                    "df_r",
                    "k_hinfo",
                    "gsem_nlevels",
                    "gsem_crossdim",
                    "gsem_ncross",
                    "gsem_hascross",
                    "k_gauss",
                    "k_mult",
                    "yinfo1_cons",
                    "yinfo1_yidx",
                    "k_yinfo",
                    "listwise",
                    "gsem_vers",
                ])
            } else if is_robust || e.get_scalar("F").is_some() {
                Some(&[
                    "k_rs",
                    "k_rc",
                    "k_eq_model",
                    "k_dv",
                    "fmmcmd",
                    "irtcmd",
                    "xtcmd",
                    "mecmd",
                    "k_eq",
                    "k",
                    "estimates",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "consonly",
                    "noconstant",
                    "ic",
                    "rank",
                    "N_groups",
                    "N_rc",
                    "N_lc",
                    "N_unc",
                    "version",
                    "k_aux",
                    "p",
                    "F",
                    "df_m",
                    "ll_0",
                    "r2_p",
                    "df_r",
                    "k_hinfo",
                    "gsem_nlevels",
                    "gsem_crossdim",
                    "gsem_ncross",
                    "gsem_hascross",
                    "k_gauss",
                    "k_mult",
                    "yinfo1_cons",
                    "yinfo1_yidx",
                    "k_yinfo",
                    "listwise",
                    "gsem_vers",
                ])
            } else {
                Some(&[
                    "N_groups",
                    "k_rs",
                    "k_rc",
                    "N_rc",
                    "N_lc",
                    "N_unc",
                    "version",
                    "k_aux",
                    "chi2",
                    "p",
                    "k_eq_model",
                    "k_dv",
                    "fmmcmd",
                    "irtcmd",
                    "xtcmd",
                    "mecmd",
                    "k_eq",
                    "k",
                    "estimates",
                    "ll",
                    "k_autoCns",
                    "rc",
                    "converged",
                    "consonly",
                    "noconstant",
                    "ic",
                    "rank",
                    "ll_0",
                    "r2_p",
                    "df_r",
                    "df_m",
                    "k_hinfo",
                    "gsem_nlevels",
                    "gsem_crossdim",
                    "gsem_ncross",
                    "gsem_hascross",
                    "k_gauss",
                    "k_mult",
                    "yinfo1_cons",
                    "yinfo1_yidx",
                    "k_yinfo",
                    "listwise",
                    "gsem_vers",
                ])
            }
        }
        "poisson" => Some(&[
            "r2_p",
            "p",
            "chi2",
            "df_m",
            "ll_0",
            "k_eq_model",
            "ll",
            "N_clust",
            "k_autoCns",
            "rc",
            "converged",
            "k_dv",
            "consonly",
            "noconstant",
            "k_eq",
            "k",
            "ic",
            "rank",
        ]),
        "ivregress" => {
            ivregress = ivregress_scalar_order(e, has_clust);
            Some(&ivregress)
        }
        "areg" => {
            if has_clust {
                Some(&[
                    "k_absorb", "ar2", "rc", "rmse", "rank", "p", "F", "df_m", "ll_0", "ll", "tss",
                    "df_a", "r2_a", "rss", "mss", "r2", "df_r", "sum_w", "N_clust",
                ])
            } else {
                Some(&[
                    "k_absorb", "ar2", "rc", "p", "rank", "p_absorb", "F_absorb", "r2_c", "ll_0",
                    "ll", "tss", "df_a", "r2_a", "rss", "mss", "rmse", "r2", "F", "df_r", "df_m",
                    "sum_w",
                ])
            }
        }
        "xtreg" => {
            let model = e.get_macro("model").unwrap_or("").to_ascii_lowercase();
            if model == "re" {
                Some(&[
                    "r2_w", "r2_b", "r2_o", "theta", "g_max", "g_avg", "g_min", "N_g", "Tcon",
                    "Tbar", "rmse", "rho", "sigma", "sigma_e", "sigma_u", "p", "chi2", "df_m",
                    "rank", "N_clust",
                ])
            } else if has_clust {
                Some(&[
                    "p", "df_r_mb", "rank_mb", "r2_w", "df_m", "df_b", "F", "ll_0", "ll", "tss",
                    "df_a", "r2_a", "rss", "mss", "rmse", "r2", "df_r", "sum_w", "N_clust", "rank",
                    "rho", "sigma", "sigma_e", "r2_b", "r2_o", "corr", "sigma_u", "ui", "rc",
                    "k_absorb", "N_g", "g_max", "g_avg", "g_min", "Tcon", "Tbar",
                ])
            } else {
                Some(&[
                    "rank", "rho", "sigma", "sigma_e", "r2_b", "r2_o", "corr", "sigma_u", "ui",
                    "rc", "k_absorb", "N_g", "g_max", "g_avg", "g_min", "Tcon", "Tbar", "p_f",
                    "F_f", "r2_c", "p", "r2_w", "df_m", "df_b", "ll_0", "ll", "tss", "df_a",
                    "r2_a", "rss", "mss", "rmse", "r2", "F", "df_r", "sum_w",
                ])
            }
        }
        _ => None,
    };
    let Some(canon) = canonical else {
        let mut out = posted_rev;
        let later = out.len().saturating_sub(E_SCALAR_BLOCK);
        out.rotate_left(later);
        return out;
    };
    // `e(N)` is posted right before `e(ic)` by maximum-likelihood fits, before `e(rmse)` by
    // `xtreg, re`, and first by every other listed command.
    let n_after = if canon.contains(&"ic") {
        Some("ic")
    } else {
        canon.contains(&"theta").then_some("Tbar")
    };
    let is_own = |name: &str| name == "N" || canon.contains(&name);
    let added = posted_rev.iter().take_while(|name| !is_own(name)).count();
    let mut out: Vec<String> = Vec::with_capacity(posted_rev.len());
    for &nm in canon {
        if posted_rev.iter().any(|p| p == nm) {
            out.push(nm.to_string());
        }
        if n_after == Some(nm) && e.scalars.contains_key("N") {
            out.push("N".to_string());
        }
    }
    if e.scalars.contains_key("N") && !out.iter().any(|name| name == "N") {
        out.push("N".to_string());
    }
    for nm in &posted_rev[added..] {
        if !out.contains(nm) {
            out.push(nm.clone());
        }
    }
    // `areg` starts a new first block after the regression it runs inside. That of `xtreg, fe`
    // is full in Stata, whichever of its scalars are posted here.
    let (rest_from, room) = match (cmd.as_str(), has_clust) {
        ("areg", false) => ("ll_0", None),
        ("xtreg", false) if canon.contains(&"p_f") => ("p", Some(0)),
        ("xtreg", true) if canon.contains(&"corr") => ("rank", Some(0)),
        _ => ("", None),
    };
    let block = out
        .iter()
        .position(|own| own == rest_from)
        .unwrap_or(out.len())
        .min(E_SCALAR_BLOCK);
    // Newest first: the last names of `posted_rev[..added]` were posted first and fill the block.
    let behind = added.saturating_sub(room.unwrap_or(E_SCALAR_BLOCK - block));
    let rest = out.split_off(block);
    let mut list = posted_rev[behind..added].to_vec();
    list.append(&mut out);
    list.extend_from_slice(&posted_rev[..behind]);
    list.extend(rest);
    list
}

/// The rows of `addtext()`, `addstat()` and `e()` of one column; `empty_pairs` gets the labels of the
/// `addtext()` pairs whose value is empty.
fn outreg2_added_rows(
    session: &StataSession,
    sample_var: Option<&str>,
    o: &Outreg2Opts,
    empty_pairs: &mut Vec<String>,
) -> Vec<(String, String)> {
    let mut rows = Vec::new();
    // Black-box SSC `outreg2`: footer statistic sections always appear in the order
    // `addtext()`, then `addstat()`, then `e(...)`, regardless of command-line option order.
    for (label, text, is_lone) in &o.addtext {
        if !is_lone && text.is_empty() && !label.is_empty() {
            empty_pairs.push(label.clone());
        }
        rows.push((label.clone(), text.clone()));
    }
    let is_whole = |(_, text): &(String, String)| !text.is_empty() && !text.contains(',');
    let has_shift = !o.addstat_rows.iter().all(is_whole);
    // Black-box: `e(all)` lists every scalar and ignores the other names; otherwise each name
    // keeps its row in the order typed.
    let estats: Vec<String> = if o.estats_all {
        let mut all = e_scalar_list(session.e_returns());
        all.retain(|name| name != "N");
        all
    } else {
        o.estats.clone()
    };
    let mut e_rows = outreg2_e_rows(session, &estats, sample_var, o);
    if has_shift {
        // The names of `e()` follow in the same list.
        e_rows.splice(..0, o.addstat_rows.iter().cloned());
    } else {
        rows.extend(o.addstat_rows.iter().cloned());
    }
    rows.extend(comma_split_pairs(e_rows));
    rows
}

fn outreg2_column(
    session: &StataSession,
    list_header: Option<&ListHeader>,
    view: &EquationView,
    o: &Outreg2Opts,
) -> Result<Table2, SessionError> {
    let only_eq = view.rows;
    let mut fit = active_fit_for_eq(session, only_eq, view.r2_index, o.onecol)?;
    if let Some(depvar) = &view.depvar {
        fit.depvar = depvar.clone();
    } else if only_eq.is_none() {
        fit.depvar = outreg2_depvars(session.e_returns(), o).to_string();
    }
    // Black-box: results without a dependent variable go by the name `y1`.
    if fit.depvar.is_empty() {
        fit.depvar = "y1".to_string();
    }
    let fit = fit;
    // Black-box: a value that is missing, or that `auto(13)` and up cannot show, stays blank and
    // without its parentheses, where fixed decimals print `.`.
    let auto = |x: f64| match x.is_finite() && o.sig <= 12 {
        true => auto_format(x, o.sig),
        false => String::new(),
    };
    let list = match o.explicit_stats {
        true => o.stats.clone(),
        false => vec![SubStat::Coef, o.substat],
    };
    // Black-box SSC `outreg2`: each sub-statistic reads its own `*dec()` option (`sdec`/`tdec`/
    // `pdec` or `dec()`), falling back to 3 fixed decimals when `bdec()` is specified. The ends of
    // the interval go by `dec()` alone.
    let format = |statistic: SubStat, x: f64| {
        let own = match statistic {
            SubStat::Coef => o.bdec,
            SubStat::Se => o.sdec,
            SubStat::Tstat => o.tdec,
            SubStat::Pval => o.pdec,
            SubStat::Ci | SubStat::CiLow | SubStat::CiHigh => o.dec,
            SubStat::Blank | SubStat::None => None,
        };
        match own.or_else(|| o.bdec.map(|_| 3)) {
            Some(d) => fixed_12(x, d),
            None => auto(x),
        }
    };
    // Black-box: every second statistic of the list stands in parentheses, but only standard
    // errors do when they are alone or beside the coefficient. `bracket` takes all that are no
    // coefficients.
    let only_se = o.explicit_stats && (o.sideway || list.len() == 1);
    let in_paren = |at: usize| match list[at] {
        statistic if o.bracket => o.paren && statistic != SubStat::Coef,
        statistic if only_se => o.paren && statistic == SubStat::Se,
        _ => o.paren && at % 2 == 1,
    };
    // The cell of a variable, a line for each statistic, from the text of each.
    let lines = |text: &dyn Fn(usize) -> String| -> (String, String) {
        let subs: Vec<String> = (1..list.len()).map(text).collect();
        (text(0), subs.join("\n"))
    };
    let wrap = |at: usize, text: String| match (in_paren(at), o.bracket) {
        (false, _) => text.trim().to_string(),
        (true, _) if text.is_empty() => text,
        (true, true) => format!("[{text}]"),
        (true, false) => format!("({text})"),
    };
    let crit = critical_value(&fit, o.level);
    // `exec_outreg2` resolved both lists to whole coefficient names (`outreg2_name_list`).
    let listed = |names: &[String], name: &str| names.iter().any(|n| ts_name_equal(n, name));
    let filtered_out = |name: &str| {
        o.keep.as_ref().is_some_and(|keep| !listed(keep, name)) || listed(&o.drop, name)
    };
    let has_equations = o.onecol && fit.multi_eq_onecol;
    let mut vars: Vec<VarRow> = Vec::new();
    let mut var_eqs: Vec<String> = Vec::new();
    let mut seen_var_names: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    let mut cons: Option<(String, VarRow)> = None;
    let mut cur_eq_group: Option<String> = None;
    let is_margins = session.e_returns().get_macro("cmd") == Some("margins");
    let from_data = (o.eform
        || (o.explicit_stats && o.stats != [SubStat::Coef, SubStat::Se])
        || (o.sideway && o.substat == SubStat::Se))
        && !o.suppress_eform_depvar_row
        && !o.nodepvar
        && !is_margins;
    // Black-box Stata 19.5 `outreg2`: `eform`, explicit `stats(coef [tstat|pval|ci])`, and
    // `sideway` with `se` emit a `<depvar>` header row unless suppressed by standalone
    // `tstat`/`pval`/`ci`, `nodepvar`, results posted by `margins` (even with an `e(depvar)`), or
    // filtered out by `keep()`/`drop()`. Its missing cells
    // render as `.` / `(.)` (or `(. - .)` / `( - )` / `-` under `noparen` for `ci`) whenever
    // fixed decimals are active. The row of a dependent variable that names an equation opens
    // that equation, any other one the table, the last one first. Equations in one column have no
    // such row for the `y1` that stands for a missing dependent variable.
    let depvar_row = |name: &str| -> VarRow {
        let cells = vec![lines(&|at| {
            let missing = format(list[at], f64::NAN);
            match list[at] {
                SubStat::Blank | SubStat::None => String::new(),
                SubStat::Ci => wrap(at, format!("{missing} - {missing}")),
                _ => wrap(at, missing),
            }
        })];
        (name.to_string(), row_label(session, name), cells)
    };
    let mut depvars: Vec<&str> = fit.depvar.split_whitespace().collect();
    let no_depvar = view.stacked && session.e_returns().get_macro("depvar").is_none();
    depvars.retain(|name| from_data && !no_depvar && !filtered_out(name));
    depvars.reverse();
    let mut push_depvar_rows =
        |vars: &mut Vec<VarRow>, var_eqs: &mut Vec<String>, eq: Option<&str>| {
            depvars.retain(|name| {
                let here = match eq {
                    Some(eq) => *name == eq,
                    None => fit.coefs.iter().all(|c| c.raw_eq != *name),
                };
                if here {
                    vars.push(depvar_row(name));
                    var_eqs.push(if has_equations { *name } else { "" }.to_string());
                }
                !here
            });
        };
    push_depvar_rows(&mut vars, &mut var_eqs, None);
    let omitted = lines(&|at| match in_paren(at) || list[at] == SubStat::Blank {
        true => String::new(),
        false => "-".to_string(),
    });
    for c in &fit.coefs {
        let row_eq = if has_equations {
            c.eq.clone()
        } else {
            String::new()
        };
        // Always flush `Constant` and scope duplicate-name suppression per raw equation stripe
        // (even on 1-column stacked tables without an `EQUATION` column, e.g. `sureg`/`mlogit`/
        // `heckman` after single-equation `eqkeep()`/`eqdrop()`).
        if cur_eq_group.as_deref() != Some(c.raw_eq.as_str()) {
            if let Some((ceq, crow)) = cons.take() {
                vars.push(crow);
                var_eqs.push(ceq);
            }
            cur_eq_group = Some(c.raw_eq.clone());
            push_depvar_rows(&mut vars, &mut var_eqs, Some(&c.raw_eq));
        }
        let is_cutpoint = c.name.starts_with("Constant ");
        let is_cons = is_cutpoint || c.name == "_cons" || c.name.ends_with(":_cons");
        if is_cons && o.nocons {
            continue;
        }
        if !is_cons && !seen_var_names.insert((c.raw_eq.clone(), c.name.clone())) {
            // Black-box SSC `outreg2`: duplicate coefficient names in the same equation (e.g.
            // repeated `o.z` from multiple `##` interactions with an absorbed variable) emit
            // only their first row.
            continue;
        }
        if c.omitted {
            // Black-box: an omitted `o.x` keeps its row, in `e(b)` order: a `-` for all that is
            // not in parentheses and the label `<label of x> = o,`; `keep()` /
            // `drop()` test the whole `o.x` (`drop(x)` / `drop(x*)` keep it, `keep(o.x)` /
            // `drop(o.x)` match it), and omitted main-effect factor levels (`1o.g2`) only match
            // exact names (not `i.g2`).
            if o.noomitted || filtered_out(&c.name) {
                continue;
            }
            vars.push((
                c.name.clone(),
                row_label(session, &c.name),
                vec![omitted.clone()],
            ));
            var_eqs.push(row_eq);
            continue;
        }
        if !is_cons && filtered_out(&c.name) {
            continue;
        }
        // Black-box: the layouts with a dependent-variable row take the estimates from `float`
        // variables, which do not hold every value, and every sub-statistic follows from those.
        let stored = |x: f64| match x as f32 {
            // The rest of the `float` range, from 2^127, holds the missing values.
            float if float.abs() < f32::from_bits(0x7f00_0000) => f64::from(float),
            _ => f64::NAN,
        };
        let (b, se) = if from_data {
            (stored(c.b), stored(c.se))
        } else {
            (c.b, c.se)
        };
        let p = p_value(&fit, b, se);
        let stars = if o.stars {
            o.alpha
                .iter()
                .zip(&o.symbol)
                .find(|(a, s)| p < **a && !s.is_empty())
                .map(|(_, s)| s.clone())
                .unwrap_or_default()
        } else {
            String::new()
        };
        let disp_b = if o.eform { b.exp() } else { b };
        let disp_se = if o.eform { b.exp() * se } else { se };
        let starred = |statistic: &str| if o.has_stars(statistic) { &stars } else { "" };
        // Black-box: `eform` has no interval around an estimate that is out of range.
        let end = |x: f64| match o.eform {
            true if disp_b.is_normal() => x.exp(),
            true => f64::NAN,
            false => x,
        };
        let (low, high) = (end(b - crit * se), end(b + crit * se));
        let cells = lines(&|at| {
            let statistic = list[at];
            let value = match statistic {
                SubStat::Coef => disp_b,
                SubStat::Se => disp_se,
                SubStat::Tstat if se > 0.0 && se.is_finite() => b / se,
                SubStat::Pval if p.is_finite() => p,
                SubStat::CiLow => low,
                SubStat::CiHigh => high,
                _ => f64::NAN,
            };
            let text = match statistic {
                SubStat::Ci => format!("{} - {}", format(statistic, low), format(statistic, high)),
                SubStat::Blank | SubStat::None => String::new(),
                _ => format(statistic, value),
            };
            format!("{}{}", wrap(at, text), starred(statistic.name()))
        });
        let display = if is_cons && !is_cutpoint {
            "Constant".to_string()
        } else {
            c.name.clone()
        };
        let label = row_label(session, &c.name);
        let entry = (display, label, vec![cells]);
        if is_cons {
            cons = Some((row_eq, entry));
        } else {
            vars.push(entry);
            var_eqs.push(row_eq);
        }
    }
    if let Some((ceq, crow)) = cons {
        // Black-box SSC `outreg2`: in 1-column tables carrying `/` auxiliary parameters (e.g.
        // `nbreg, eqdrop(/)`), `Constant` precedes `/lnalpha` rather than trailing after it.
        if let Some(slash_pos) = vars.iter().position(|(name, _, _)| name.starts_with('/')) {
            vars.insert(slash_pos, crow);
            var_eqs.insert(slash_pos, ceq);
        } else {
            vars.push(crow);
            var_eqs.push(ceq);
        }
    }
    if view.stacked && o.sideway && o.substat != SubStat::None {
        // Black-box: `sideway` puts the `Constant` rows of stacked equations last.
        vars.sort_by_key(|(name, _, _)| name == "Constant");
    }
    let rfmt = |x: f64| fixed_signed(x, o.rdec.unwrap_or(3));
    let mut stats: Vec<(String, Vec<String>)> = Vec::new();
    if !o.noobs {
        // Black-box: results posted without `e(N)` still get the row, an empty one if `e(N)` is a
        // text.
        let n = match fit.n {
            Some(n) => fixed_with_commas(n, 0),
            None if session.e_returns().get_macro("N").is_some() => String::new(),
            None => ".".to_string(),
        };
        stats.push(("Observations".into(), vec![n]));
    }
    // Black-box SSC `outreg2`: on a 1-column panel fit (`xtreg, fe`), `Number of <e(ivar)>`
    // appears before `R-squared`; `Table2::append` reorders `R-squared` ahead of `Number of`
    // on multi-column tables.
    if !o.noni
        && let Some((label, count)) = group_count_row(session)
    {
        stats.push((label, vec![count]));
    }
    if !o.nor2 {
        // Black-box: under `adjr2`, equation systems show the unadjusted value of each equation.
        let (label, r2) = match (o.adjr2, e_scalar(session, "r2_a")) {
            (true, Some(r2_a)) => ("Adjusted R-squared", Some(r2_a)),
            (true, None) => ("Adjusted R-squared", fit.r2),
            (false, _) => ("R-squared", fit.r2),
        };
        if let Some(r2) = r2 {
            stats.push((label.into(), vec![rfmt(r2)]));
        }
    }
    let sample_var = list_header.and_then(|header| header.sample_var.as_deref());
    let mut empty_pair_addtext = Vec::new();
    for (label, text) in outreg2_added_rows(session, sample_var, o, &mut empty_pair_addtext) {
        stats.push((label, vec![text]));
    }
    // Demote trailing empty-cell lone `addtext()` rows into `notes` so single-column tables render
    // them as footer notes while keeping rows followed by `addstat()`/`e()` inside `stats` and
    // keeping explicit `addtext(FE, "")` pairs in place.
    let mut lone_labels = Vec::new();
    while stats.last().is_some_and(|(l, cells)| {
        !l.is_empty()
            && cells.iter().all(String::is_empty)
            && !empty_pair_addtext.iter().any(|p| p == l)
    }) {
        if let Some((l, _)) = stats.pop() {
            lone_labels.push(l);
        }
    }
    lone_labels.reverse();
    let lone_addtext_count = lone_labels.len();
    let mut notes = lone_labels;
    if o.notes {
        if o.paren {
            if o.explicit_stats && o.bracket {
                if o.eform {
                    notes.push("in brackets".to_string());
                }
            } else {
                // Black-box: the note names what stands in parentheses.
                let named: Vec<SubStat> = match only_se {
                    true => vec![SubStat::Se],
                    false => list.iter().skip(1).step_by(2).copied().collect(),
                };
                let text = match named[..] {
                    [SubStat::Se] if !o.eform => "Standard errors".to_string(),
                    [SubStat::Tstat] if fit.df_r.is_some() => "t-statistics".to_string(),
                    [SubStat::Tstat] => "z-statistics".to_string(),
                    _ => {
                        let titles: Vec<String> = named.iter().map(|s| s.title(o.eform)).collect();
                        titles.join(" ")
                    }
                };
                let text = match fit.robust {
                    true => format!("Robust {}", text.to_lowercase()),
                    false => text,
                };
                notes.push(format!(
                    "{text} in {}",
                    if o.bracket { "brackets" } else { "parentheses" }
                ));
            }
        }
        if o.stars {
            notes.push(
                o.symbol
                    .iter()
                    .enumerate()
                    .map(|(idx, s)| {
                        let txt = o
                            .alpha_labels
                            .get(idx)
                            .cloned()
                            .unwrap_or_else(|| alpha_text(o.alpha[idx]));
                        format!("{s} p<{txt}")
                    })
                    .collect::<Vec<_>>()
                    .join(", "),
            );
        }
    }
    // `nonotes` drops only the standard notes: `addnote()` rows stay.
    notes.extend(o.addnote.iter().cloned());
    for note in &mut notes {
        *note = note.trim().to_string();
    }
    // Under `label` the default column title is the dependent variable's label (an ordered model
    // titled by `cttop()` or a result name included). `ctitle("A, B")` / `ctitle(C, D, E)` split
    // into header rows as well; an explicit `ctitle()` takes the column's header over, so
    // `cttop()` is then ignored.
    // Black-box: `cttop()` sits over the first equation only, as the name of a stored result does,
    // and gives way to the title of equations in one column. That title is blank for results
    // without a dependent variable; those of `margins` then show what they are derivatives of.
    let blank_title = view.title.as_deref() == Some("");
    let cttop_rows = || match list_header {
        Some(header) => header.top.clone(),
        None if view.rows.is_some() && view.r2_index != Some(0) => Vec::new(),
        None if view.title.is_none() || blank_title && o.sideway => o.cttop.clone(),
        None if blank_title && session.e_returns().get_macro("cmd") == Some("margins") => {
            margins_derivatives(session).into_iter().collect()
        }
        None => Vec::new(),
    };
    let is_ordered = active_is_ordered(session);
    // In `onecol` form, which an ordered model always takes, a column has no title of its own.
    let onecol = o.onecol || o.onecol_header || (is_ordered && list_header.is_none());
    let titled = list_header.is_some() || !o.cttop.is_empty();
    let (mut cttop, mut parts) = match &o.ctitle {
        Some(items) => (Vec::new(), items.clone()),
        None => {
            let own = view.title.as_ref().map(|title| vec![title.clone()]);
            let depvar = own.or_else(|| list_header.and_then(|header| header.depvar.clone()));
            let use_label = o.label && (!onecol || titled) && only_eq.is_none();
            (
                cttop_rows(),
                depvar.unwrap_or_else(|| outreg2_depvar_title(session, &fit.depvar, use_label)),
            )
        }
    };
    let ctitle = parts.pop().unwrap_or_default();
    cttop.extend(parts);
    if o.sideway {
        // A column named after a stored result keeps its dependent variable on the title row.
        let has_cttop = titled;
        let mut headers: Vec<String> = list.iter().map(|s| s.title(o.eform)).collect();
        if o.substat == SubStat::None {
            let var_has_sub = vec![false; vars.len()];
            let own_title = o.ctitle.is_some() || has_cttop || view.stacked && !blank_title;
            let (ctitles, cttops) = if only_eq.is_some() || own_title {
                // Black-box: only the first of the `y1 ; y2` that would title two columns.
                let first = view.title.as_ref().and_then(|_| ctitle.split(" ; ").next());
                let title = first.map_or(ctitle.clone(), str::to_string);
                (vec![title], vec![cttop])
            } else {
                cttop.push(ctitle);
                headers.truncate(1);
                (headers, vec![cttop])
            };
            return Ok(Table2 {
                title: o.title.clone(),
                labels: o.label,
                equations: has_equations,
                var_eqs,
                ctitles,
                cttops,
                vars,
                stats,
                notes,
                lone_addtext_count,
                unnumbered: 0,
                empty_pair_addtext,
                summary: false,
                var_has_sub,
            });
        }
        // A column for each statistic of the list.
        let ncols = headers.len();
        let var_has_sub = vec![false; vars.len()];
        let sw_vars: Vec<VarRow> = vars
            .into_iter()
            .map(|(name, label, cells)| {
                let (first, others) = cells.into_iter().next().unwrap_or_default();
                let texts = std::iter::once(first.as_str()).chain(others.split('\n'));
                let cells = texts.map(|text| (text.to_string(), String::new()));
                (name, label, cells.collect())
            })
            .collect();
        let mut sw_stats = stats;
        for (_, cells) in &mut sw_stats {
            cells.resize(ncols, String::new());
        }
        // Multi-column tables (including `sideway`) place `R-squared` ahead of
        // `Number of <ivar>`, matching `Table2::append` and live Stata 19.5.
        if let Some(num_pos) = sw_stats
            .iter()
            .position(|(l, _)| l.starts_with("Number of "))
            && let Some(r2_pos) = sw_stats.iter().position(|(l, _)| l == "R-squared")
            && num_pos < r2_pos
        {
            let r2_row = sw_stats.remove(r2_pos);
            sw_stats.insert(num_pos, r2_row);
        }
        // Black-box: in `onecol` form the titles sit above a `coef` / `se` row, and a column
        // without a title of its own leaves its title row blank.
        let own_title =
            o.ctitle.is_some() || (has_cttop || view.stacked) && !(blank_title && o.sideway);
        let (ctitles, mut cttops) = if only_eq.is_some() {
            // Black-box: the titles of an equation sit over all of its columns.
            (vec![ctitle; ncols], vec![cttop; ncols])
        } else if own_title && !onecol {
            // Black-box: the `y1 ; y2` of a model that is no system titles both columns.
            let mut titles = ctitle.split(" ; ").map(str::to_string);
            match (&view.title, titles.next(), titles.next()) {
                (Some(_), Some(first), Some(second)) => {
                    headers[0] = first;
                    headers[1] = second;
                }
                _ => headers[0] = ctitle,
            }
            (headers, vec![cttop])
        } else {
            if own_title || !onecol {
                cttop.push(ctitle);
            } else {
                cttop = vec![String::new()];
            }
            (headers, vec![cttop])
        };
        cttops.resize(ncols, Vec::new());
        return Ok(Table2 {
            title: o.title.clone(),
            labels: o.label,
            equations: has_equations,
            var_eqs,
            ctitles,
            cttops,
            vars: sw_vars,
            stats: sw_stats,
            notes,
            lone_addtext_count,
            unnumbered: 0,
            empty_pair_addtext,
            summary: false,
            var_has_sub,
        });
    }
    let var_has_sub = vec![o.substat != SubStat::None; vars.len()];
    Ok(Table2 {
        title: o.title.clone(),
        labels: o.label,
        equations: has_equations,
        var_eqs,
        ctitles: vec![ctitle],
        cttops: vec![cttop],
        vars,
        stats,
        notes,
        lone_addtext_count,
        unnumbered: 0,
        empty_pair_addtext,
        summary: false,
        var_has_sub,
    })
}

/// Base path (without a known table extension) of an `outreg2 using` target.
fn outreg2_base(file: &str) -> String {
    let lower = file.to_ascii_lowercase();
    for ext in [
        ".txt", ".tex", ".xml", ".xls", ".xlsx", ".doc", ".rtf", ".csv", ".dta",
    ] {
        if lower.ends_with(ext) {
            return file[..file.len() - ext.len()].to_string();
        }
    }
    file.to_string()
}

/// Coefficient names selected by the terms of an `outreg2` `keep()` / `drop()` list, or `None`
/// when the list filters nothing.
///
/// Black-box Stata 19.5: every blank-separated term expands on its own as `fvexpand` does over the
/// data in memory (`c.a##c.b` is `a b c.a#c.b`, `i.g` the levels now present with today's base,
/// `a*` / `_all` variables only) and then has to equal a whole coefficient name. A term that does
/// not expand (one half of `(a b)`) selects nothing, except that one with unsuitable levels
/// (`a#b` with non-integer `a`) selects again what the last `fvexpand` left in `r(varlist)`, be it
/// from before the call. A list that selects nothing keeps every row. `keep()` alone also checks
/// the list as one varlist first, which is where its errors come from.
fn outreg2_name_list(
    session: &mut StataSession,
    terms: &[String],
    is_keep: bool,
) -> Result<Option<Vec<String>>, SessionError> {
    if terms.is_empty() {
        return Ok(None);
    }
    if is_keep {
        check_outreg2_varlist(session, &terms.join(" "))?;
    }
    let mut names: Vec<String> = Vec::new();
    let r = session.r_returns();
    let mut left = r.get_macro("varlist").unwrap_or("").to_string();
    for term in terms {
        let expanded = expand_tildes(session.dataset(), term).and_then(|term| {
            check_varlist_pieces(session, &separate_groups(&term), true)?;
            fvexpand_names(session, &term)
        });
        match expanded {
            Ok(expanded) => left = expanded.join(" "),
            Err(err) if matches!(err.rc(), 175 | 452) => {}
            Err(_) => left.clear(),
        }
        for name in left.split_whitespace() {
            if !names.iter().any(|known| known == name) {
                names.push(name.to_string());
            }
        }
    }
    Ok((!names.is_empty()).then_some(names))
}

/// The `fvexpand` names of `text`, leaving `r()` untouched.
fn fvexpand_names(session: &mut StataSession, text: &str) -> Result<Vec<String>, SessionError> {
    let text = if text == "_all" { "*" } else { text };
    let saved = std::mem::take(session.r_returns_mut());
    let expanded = crate::estimation::fvcmd::exec(session, "fvexpand", text);
    let r = std::mem::replace(session.r_returns_mut(), saved);
    expanded?;
    let names = r.get_macro("varlist").unwrap_or("").split_whitespace();
    Ok(names.map(str::to_string).collect())
}

/// Split a varlist at blanks and `#` outside parentheses; `a##b` yields an empty piece.
fn varlist_pieces(list: &str) -> Vec<Vec<&str>> {
    let mut depth = 0_usize;
    let mut outside = |c: char| {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0
    };
    list.split(|c: char| outside(c) && c.is_whitespace())
        .filter(|term| !term.is_empty())
        .map(|term| {
            let mut depth = 0_usize;
            term.split(|c: char| {
                match c {
                    '(' => depth += 1,
                    ')' => depth = depth.saturating_sub(1),
                    _ => {}
                }
                depth == 0 && c == '#'
            })
            .collect()
        })
        .collect()
}

/// Return codes of `outreg2 ..., keep()` for a list Stata does not accept as one varlist
/// (black-box: those of `fvunab` over the whole list): r(111) for a name, a reversed range or an
/// operator without a variable, r(109) for a time-series or factor operator on a string variable,
/// r(132) for a word `if`, `in` or `using` in a group, r(198) for anything that is not a varlist. Level errors (non-integer factors) are not list
/// errors.
fn check_outreg2_varlist(session: &mut StataSession, list: &str) -> Result<(), SessionError> {
    let mut joined = join_range_spacing(list);
    // `a# b` is one term, unlike `a #b` and `ib(# 2).a`.
    while let Some((at, _)) = joined.match_indices("# ").find(|(at, _)| {
        let before = &joined[..*at];
        before.matches('(').count() == before.matches(')').count()
    }) {
        joined.remove(at + 1);
    }
    let joined = expand_tildes(session.dataset(), &joined)?;
    check_varlist_pieces(session, &separate_groups(&joined), false)?;
    let joined = joined
        .split_whitespace()
        .map(|t| if t == "_all" { "*" } else { t })
        .collect::<Vec<_>>()
        .join(" ");
    match fvexpand_names(session, &joined) {
        Err(err) if matches!(err.rc(), 109 | 111 | 132 | 198) => Err(err),
        _ => Ok(()),
    }
}

/// Check every `[operators.]variables` piece of `list`. `expanding` is the stricter `fvexpand`
/// rule, under which a time-series operator may not reach a string variable through `L.(a-b)`.
fn check_varlist_pieces(
    session: &StataSession,
    list: &str,
    expanding: bool,
) -> Result<(), SessionError> {
    let invalid = |piece: &str| SessionError::syntax(format!("{piece} invalid name"));
    let not_found = |piece: &str| SessionError::runtime(111, format!("variable {piece} not found"));
    let terms = varlist_pieces(list);
    // A second group behind a name is refused before any name is looked up.
    let mut pieces = terms.iter().flatten();
    if let Some(piece) = pieces.find(|piece| crate::estimation::fvcmd::has_second_group(piece)) {
        return Err(invalid(piece));
    }
    for term in terms {
        let last = term.len() - 1;
        for (i, piece) in term.iter().enumerate() {
            if piece.is_empty() {
                // `a##b` is one operator; a dangling `#` is not.
                match i {
                    0 => return Err(invalid(&term.join("#"))),
                    _ if i == last => return Err(not_found(&term.join("#"))),
                    _ => continue,
                }
            }
            check_varlist_piece(session, piece, term.len() > 1, expanding)?;
        }
    }
    Ok(())
}

fn check_varlist_piece(
    session: &StataSession,
    piece: &str,
    interacted: bool,
    expanding: bool,
) -> Result<(), SessionError> {
    let invalid = || SessionError::syntax(format!("{piece} invalid name"));
    let not_found = || SessionError::runtime(111, format!("variable {piece} not found"));
    let mut depth = 0_usize;
    let mut dot = None;
    // Inside the argument of an operator such as `i(1/3)`, which `fvexpand` checks.
    let mut in_argument = false;
    for (at, c) in piece.char_indices() {
        match c {
            '(' => {
                if depth == 0 {
                    in_argument = piece[..at].ends_with(|c: char| c.is_ascii_alphabetic());
                }
                depth += 1;
            }
            ')' => depth = depth.saturating_sub(1),
            '.' if depth == 0 => dot = Some(at),
            _ if c.is_alphanumeric() || matches!(c, '_' | '*' | '?' | '-' | '#' | '.') => {}
            _ if depth > 0 && (in_argument || c.is_whitespace()) => {}
            // The name in front of a stray character is looked up first, `{` included.
            _ => {
                let name = piece[dot.map_or(0, |dot| dot + 1)..at].trim_start_matches('(');
                let name = name.split_whitespace().next_back().unwrap_or("");
                let unknown = name.starts_with(|c: char| c.is_alphabetic() || c == '_')
                    && (c == '{'
                        || crate::commands::resolve_varlist(session.dataset(), name, false)
                            .is_err());
                return Err(if unknown { not_found() } else { invalid() });
            }
        }
    }
    let (ops, base) = dot.map_or(("", piece), |at| (&piece[..at], &piece[at + 1..]));
    if ops.contains(['*', '?']) {
        return Err(not_found());
    }
    // Operator letters outside `L(...)` / `i(...)` arguments, zero lags (`L0`) dropped.
    let mut letters = String::new();
    let mut depth = 0_usize;
    for (at, c) in ops.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 && c.is_ascii_alphabetic() => {
                let count: String = ops[at + 1..]
                    .chars()
                    .take_while(char::is_ascii_digit)
                    .collect();
                if count.is_empty() || count.contains(|d| d != '0') {
                    letters.push(c.to_ascii_lowercase());
                }
            }
            _ => {}
        }
    }
    let is_operator = ops.contains(|c: char| c.is_ascii_alphanumeric())
        && ops.is_ascii()
        && !ops.contains('_')
        && letters.chars().all(|c| "lfdscionb".contains(c))
        && letters.matches('n').count() == letters.matches("bn").count();
    if base.is_empty() {
        return Err(if is_operator { not_found() } else { invalid() });
    }
    if dot == Some(0) || base.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(invalid());
    }
    if dot.is_some() && !is_operator {
        return Err(invalid());
    }
    let factor = (dot.is_none() && interacted)
        || ops.starts_with(|c: char| c.is_ascii_digit())
        || letters.contains(['i', 'b']);
    let time_series =
        letters.contains(['l', 'f', 'd', 's']) && (expanding || !base.starts_with('('));
    // A name that keeps its group is one that no operator rule accepts (`pol()`, `a-(b)`). Black-box:
    // time-series operators without a variable (`d()`, `d()l()`) are looked for all the same.
    if base.contains('(') && !base.starts_with('(') {
        let is_operator = |c: char| "lfds".contains(c.to_ascii_lowercase());
        let is_lone = dot.is_none()
            && !interacted
            && base.split_inclusive(')').all(|part| {
                part.split_once('(').is_some_and(|(name, group)| {
                    let letters = name.trim_start_matches(['b', 'c', 'B', 'C']);
                    !letters.is_empty() && letters.chars().all(is_operator) && group.trim() == ")"
                })
            });
        return Err(if is_lone { not_found() } else { invalid() });
    }
    let group = base
        .strip_prefix('(')
        .map(|group| group.trim_end_matches(')'));
    let is_number = |word: &str| word.starts_with(|c: char| c.is_ascii_digit());
    let mut parts = base.split('(');
    parts.next_back();
    let has_named_group = parts.any(|part| part.ends_with(|c: char| c.is_alphanumeric()));
    if dot.is_none() && (group.is_some_and(is_number) || has_named_group) {
        return Err(invalid());
    }
    if base.contains(['.', '#'])
        || group.is_some_and(|group| {
            group.trim_matches('(').trim().is_empty() || group.split_whitespace().any(is_number)
        })
    {
        // An empty list, or a nested one such as `i.(a c.b#d)`: the whole-list check decides.
        return Ok(());
    }
    let ds = session.dataset();
    let resolve =
        |names: &str| crate::commands::resolve_varlist(ds, names, false).map_err(|_| not_found());
    if let Some(group) = group {
        let words = group.split(|c: char| c.is_whitespace() || c == '(' || c == ')');
        for word in words.filter(|word| !word.is_empty()) {
            if crate::estimation::fvcmd::is_reserved_word(word) {
                return Err(SessionError::runtime(132, "too many '(' or '['"));
            }
            if word.starts_with('-') || word.ends_with('-') {
                return Err(invalid());
            }
            if resolve(word).is_err() {
                break;
            }
        }
    }
    // A range runs between two names, nothing else, and forward in dataset order.
    let range = base
        .split_once('-')
        .filter(|_| !base.starts_with('(') && !base.contains(char::is_whitespace));
    if range.is_some_and(|(from, to)| {
        from.is_empty() || from.contains(['*', '?']) || to.contains(['*', '?', '-'])
    }) {
        return Err(invalid());
    }
    let resolved = resolve(base)?;
    let reversed = range.is_some_and(|(from, to)| {
        let at = |name| ds.variable_index(resolve(name).ok()?.first()?);
        at(from) > at(to)
    });
    if reversed || (resolved.is_empty() && !base.starts_with('(')) {
        return Err(not_found());
    }
    let has_string = resolved.iter().any(|name| {
        ds.variable(name)
            .is_some_and(|v| v.storage_type().is_string())
    });
    if has_string && (factor || time_series) {
        return Err(SessionError::type_mismatch(format!(
            "{piece}: string variables may not be used with operators"
        )));
    }
    Ok(())
}

/// Row names an `outreg2, sortvar()` list puts first. Black-box Stata 19.5: a term expands as
/// `tsunab` does (abbreviations, wildcards, `a-b`, `L(0/1).a`, dataset order); any other term,
/// factor-variable terms included, stands for the one row of exactly that name, unless a word
/// `in`, `if` or `using` stands in it: r(101).
fn outreg2_sortvar_names(
    session: &mut StataSession,
    terms: &[String],
) -> Result<Vec<String>, SessionError> {
    let mut names = Vec::new();
    for term in terms {
        let expanded = expand_tildes(session.dataset(), term)
            .ok()
            .and_then(|text| {
                let balanced = text.matches('(').count() == text.matches(')').count();
                if text.contains('#')
                    || text.contains("((")
                    || !balanced
                    || check_varlist_pieces(session, &text, false).is_err()
                {
                    return None;
                }
                let Some((ops, base)) = text.rsplit_once('.') else {
                    return crate::commands::resolve_varlist(session.dataset(), &text, false).ok();
                };
                let is_time_series = ops.split('.').all(|op| {
                    let letters = op.split('(').next().unwrap_or("");
                    canonicalize_ts_ops(letters).is_some()
                });
                (is_time_series && !base.contains(['*', '?']))
                    .then(|| fvexpand_names(session, &text).ok())
                    .flatten()
            });
        match expanded {
            Some(expanded) => names.extend(expanded),
            None if holds_reserved_word(term) => {
                return Err(SessionError::runtime(101, "option sortvar() invalid"));
            }
            None => names.push(term.clone()),
        }
    }
    Ok(names)
}

/// `estimates store m` keeps `e(sample)` in the variable `_est_m`.
const EST_SAMPLE_PREFIX: &str = "_est_";

/// Split the varlist of `outreg2` into the names of its `[estlist]` and the variables around it.
/// Black-box: brackets that do not pair up are r(198), and a second pair is ignored.
fn split_outreg2_varlist(raw: &str) -> Result<(String, String), SessionError> {
    let (mut listed, mut variables) = (String::new(), String::new());
    let mut open = false;
    let mut lists = 0;
    for c in raw.chars() {
        match c {
            '[' if !open => {
                open = true;
                lists += 1;
            }
            ']' if open => {
                open = false;
                variables.push(' ');
            }
            '[' | ']' => return Err(SessionError::syntax("unmatched bracket in outreg2 varlist")),
            _ if open && lists == 1 => listed.push(c),
            _ if open => {}
            _ => variables.push(c),
        }
    }
    if open {
        return Err(SessionError::syntax("unmatched '[' in outreg2 model list"));
    }
    Ok((listed, variables.trim().to_string()))
}

fn stored_not_found(name: &str) -> SessionError {
    SessionError::runtime(111, format!("estimation result {name} not found"))
}

/// The stored results that the names of an `outreg2` `[estlist]` stand for.
fn outreg2_stored_names(session: &StataSession, listed: &str) -> Result<Vec<String>, SessionError> {
    let mut models: Vec<String> = Vec::new();
    for pat in listed.split_whitespace() {
        if pat == "." {
            return Err(SessionError::runtime(
                101,
                "active estimate '.' not allowed inside [estlist]",
            ));
        }
        // Black-box Stata 19.5: the list names the `_est_<name>` sample variables, so wildcards
        // follow dataset order, unambiguous abbreviations work, and results whose variable is
        // gone (`use ..., clear`, `drop _est_*`) are r(111). A variable without results only fails
        // when its turn comes.
        let not_found = || stored_not_found(pat);
        let pattern = expand_tildes(session.dataset(), &format!("{EST_SAMPLE_PREFIX}{pat}"))?;
        let found = crate::commands::resolve_varlist(session.dataset(), &pattern, false)
            .map_err(|_| not_found())?;
        for var in found {
            let name = var.strip_prefix(EST_SAMPLE_PREFIX).unwrap_or(&var);
            if !models.iter().any(|known| known == name) {
                models.push(name.to_string());
            }
        }
    }
    Ok(models)
}

/// One group of `by ...: outreg2`.
struct ByGroup {
    by_vars: Vec<String>,
    /// `name value` for each `by` variable.
    titles: Vec<String>,
    /// Only the first group replaces the file, also when it has no results.
    first: bool,
}

/// Execute `[by ...:] outreg2 [varlist] using filename [, options]`.
///
/// Black-box Stata 19.5: under `by` each group writes its columns as a call of its own would, all
/// but the first with `append`.
pub fn exec_outreg2(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let context = session.set_by_group_context(None);
    let mut clears = false;
    let result = match &context {
        Some(context) => {
            // Black-box: under `by`, `r()` is gone before the first group, also in a call that fails.
            session.r_returns_mut().clear();
            outreg2_by_groups(session, rest, context)
        }
        None => exec_outreg2_table(session, rest, None, &mut clears),
    };
    session.set_by_group_context(context);
    reverse_e_scalar_list(session.e_returns_mut());
    if result.is_ok() || clears {
        // Black-box: a finished table leaves no scalar or matrix in `r()`, so the `r(mean)` of an
        // earlier `summarize` is gone for the next call's `addstat()`. A call that fails has
        // cleared it when it got past the first of the steps that set `clears`.
        session.r_returns_mut().clear();
    }
    let written = result?;
    if !written.is_empty() {
        for path in written {
            session.write_output_line(&path);
        }
        session.write_output_line("dir : seeout");
    }
    Ok(())
}

/// The calls of `by ...: outreg2`, one per group; returns the files written.
fn outreg2_by_groups(
    session: &mut StataSession,
    call: &str,
    context: &crate::runtime::expr::ByGroupContext,
) -> Result<Vec<String>, SessionError> {
    use crate::dataset::StataNum;

    let main = split_options(call).0;
    if main.trim_end() == call.trim_end() {
        // Black-box: without the comma of options, `by` is r(198) before anything runs.
        return Err(SessionError::syntax("outreg2 under by needs options"));
    }
    let (varlist, target) = split_using_qualified(main);
    let qualifier = target.map_or_else(String::new, |(_, qualifier)| qualifier);
    let (_, condition, in_range) = crate::commands::extract_if_in(&varlist)?;
    if in_range.is_some() {
        return Err(SessionError::runtime(190, "in may not be combined with by"));
    }
    let weight = session.e_returns().get_macro("wexp").unwrap_or("");
    let read = [condition.as_deref().unwrap_or(""), &qualifier, weight];
    if read.iter().any(|text| holds_row_count(text)) {
        // Black-box: the reference pads a group with fewer observations than variables, so that
        // `_N` is not the number of its observations.
        return Err(SessionError::not_implemented(
            "outreg2 under by with _N in its if or in the weights",
        ));
    }
    // Black-box: the `if` of the call is read on the whole dataset, and by a table of `sum()` once
    // more on the rows that this leaves of the group.
    let chosen = summary_sample(session, &varlist, &qualifier)?;
    let mut written = Vec::new();
    let mut row = 0;
    while let Some((start, end)) = context.group_bounds(row) {
        let title = |name: &String| {
            let variable = session.dataset().variable(name);
            let value = match variable.and_then(|variable| variable.data().get(start)) {
                Some(StataValue::Numeric(StataNum::Finite(value))) => {
                    crate::session::format_macro_number(value)
                }
                // Black-box: so is every value of a string variable.
                _ => ".".to_string(),
            };
            format!("{name} {value}")
        };
        let group = ByGroup {
            titles: context.by_vars().iter().map(title).collect(),
            by_vars: context.by_vars().to_vec(),
            first: row == 0,
        };
        row = end;
        // Black-box: weights and the variables in `addstat()` are read on the group alone too.
        let data = session.dataset().clone();
        let rows: Vec<bool> = (0..data.n_obs())
            .map(|at| (start..end).contains(&at) && chosen[at])
            .collect();
        let result = session.dataset_mut().retain_rows(&rows);
        let result =
            result.and_then(|()| exec_outreg2_table(session, call, Some(&group), &mut false));
        session.set_dataset(data);
        written = result?;
    }
    Ok(written)
}

/// Keep the rows that are marked, and those that have no mark.
fn retain_marked<T>(rows: &mut Vec<T>, marks: &[bool]) {
    let mut marks = marks.iter();
    rows.retain(|_| marks.next().is_none_or(|kept| *kept));
}

/// Whether `_N` stands in an expression, outside of its strings.
fn holds_row_count(text: &str) -> bool {
    let mut parts = text.split('"').step_by(2);
    parts.any(|part| {
        let mut words = part.split(|c: char| !c.is_alphanumeric() && c != '_');
        words.any(|word| word == "_N")
    })
}

/// Make `_est_<name>` the last variable of the dataset. Black-box Stata 19.5: storing and restoring
/// results put it there, and neither changes `c(changed)`.
pub(crate) fn move_stored_sample_last(
    session: &mut StataSession,
    name: &str,
) -> Result<(), SessionError> {
    let variable = format!("{EST_SAMPLE_PREFIX}{name}");
    let dataset = session.dataset_mut();
    let last = dataset.variables().last();
    if last.is_none_or(|last| last.name == variable) || dataset.variable_index(&variable).is_none()
    {
        return Ok(());
    }
    let was_dirty = dataset.is_dirty();
    let sample = dataset.remove_variable(&variable)?;
    dataset.add_variable(sample)?;
    if !was_dirty {
        dataset.mark_clean();
    }
    Ok(())
}

/// Columns of `outreg2 [m1 m2 ...]`, one or more per stored result.
///
/// Black-box Stata 19.5: each result comes in through `estimates restore` (a no-op for one that
/// is already active, which only the first can be). A result that fails ends the list and the
/// call, once the columns before it are written. One without an equation left by `eqdrop()` is
/// passed over, and if it is the first, `replace` goes with it.
fn outreg2_columns_for_stored(
    session: &mut StataSession,
    est_names: &[String],
    o: &mut Outreg2Opts,
) -> Result<(Vec<Table2>, Option<SessionError>), SessionError> {
    // Black-box: multi-equation results split into one column per equation as long as every
    // result before them did (`[t1 s1 r1]`), and take one column after the first that does not
    // (`[r1 t1]`, the `s1` of `[t1 r1 s1]`).
    let mut allow_split = true;
    let mut cols: Vec<Table2> = Vec::with_capacity(est_names.len());
    // Black-box: `sideway` titles every unsplit column after the first listed result, and a
    // column that follows a split result carries the name of that result's last equation.
    let mut header = ListHeader::default();
    let mut last_eq: Option<String> = None;
    let mut failure = None;
    let addstat = o.addstat_values.clone();
    let first_is_active = est_names
        .first()
        .is_some_and(|name| active_is_stored(session, name));
    for (idx, name) in est_names.iter().enumerate() {
        let mut slot_e = if idx == 0 && first_is_active {
            session.e_returns().clone()
        } else {
            let Some(slot) = session.stored_estimates_mut().get_mut(name) else {
                failure = Some(stored_not_found(name));
                break;
            };
            // The first one was restored before the last option checks.
            if idx > 0 {
                reverse_e_scalar_list(&mut slot.e_returns);
            }
            slot.e_returns.clone()
        };
        std::mem::swap(session.e_returns_mut(), &mut slot_e);
        let checked = check_outreg2_e_names(session.e_returns(), o)
            .and_then(|()| column_addstat_rows(session, &addstat, o))
            .and_then(|()| check_outreg2_adjr2(session.e_returns(), o))
            .and_then(|()| outreg2_equation_columns(session.e_returns(), o, allow_split));
        let equations = match checked {
            Ok(equations) => equations,
            Err(err) => {
                std::mem::swap(session.e_returns_mut(), &mut slot_e);
                failure = Some(err);
                break;
            }
        };
        let split = matches!(equations, Some(EquationColumns::Split(_)));
        let dropped = matches!(equations, Some(EquationColumns::Dropped));
        o.replace &= !(idx == 0 && dropped);
        allow_split = allow_split && (split || dropped);
        header.sample_var = Some(format!("{EST_SAMPLE_PREFIX}{name}"));
        if !o.sideway || header.depvar.is_none() {
            let e = session.e_returns();
            let title = match &equations {
                _ if !is_equation_system(e) => None,
                Some(EquationColumns::Stacked(names)) => Some(names.join(" ")),
                Some(EquationColumns::Split(_)) if o.eqkeep.is_none() && o.eqdrop.is_empty() => {
                    None
                }
                Some(_) => Some(chosen_equations(e, o).join(" ")),
                None => None,
            };
            let title = title.unwrap_or_else(|| outreg2_depvars(e, o).to_string());
            // Black-box: without a dependent variable, one equation goes by the name `y1` and
            // several by none.
            header.depvar = Some(match equations.is_some() && title.is_empty() {
                true => vec![title],
                false => outreg2_depvar_title(session, &title, o.label),
            });
        }
        if o.sideway {
            header.top = vec![if split { name } else { &est_names[0] }.clone()];
        } else {
            header.top = std::iter::once(name.clone())
                .chain(last_eq.clone())
                .collect();
        }
        let res = outreg2_columns_for_active(session, Some(&header), o, equations.as_ref());
        std::mem::swap(session.e_returns_mut(), &mut slot_e);
        let res = res?;
        if let [_, .., last] = res.as_slice() {
            last_eq = last.ctitles.last().cloned();
        }
        cols.extend(res);
    }
    match failure {
        Some(err) if cols.is_empty() => Err(err),
        failure => Ok((cols, failure)),
    }
}

/// Black-box Stata 19.5: the order of the checks below decides the return code of a call with
/// several errors, and `clears` whether `r()` is gone after a failure. Returns the files written.
fn exec_outreg2_table(
    session: &mut StataSession,
    rest: &str,
    group: Option<&ByGroup>,
    clears: &mut bool,
) -> Result<Vec<String>, SessionError> {
    let (main, opts_raw) = split_options(rest);
    let opts_raw = &mark_tabs(opts_raw);
    let (varlist, target) = split_using_qualified(main);
    let Some((file, qualifier)) = target else {
        return Err(SessionError::runtime(100, "using required"));
    };
    // Black-box: an option whose `(` is never closed is r(100), any other malformed one r(198).
    let mut typed_opts = parse_options(opts_raw).map_err(|err| {
        if opts_raw.matches('(').count() > opts_raw.matches(')').count() {
            SessionError::runtime(100, "varlist required")
        } else {
            err
        }
    })?;
    if varlist.matches('(').count() != varlist.matches(')').count() {
        return Err(SessionError::syntax(
            "unmatched parenthesis in outreg2 varlist",
        ));
    }
    if let Some(rest) = varlist.trim_start().strip_prefix('(') {
        // Black-box Stata 19.5: a call that starts with a group repeats the last `outreg2` call
        // and leaves its own file and options unread. Only `append`, which mostly names the file
        // of the last call, writes a table here.
        if rest.starts_with(')') {
            return Err(SessionError::runtime(199, "() is not a varlist"));
        }
        if rest.contains([',', '"']) {
            return Err(SessionError::syntax(format!("{varlist} invalid varlist")));
        }
        if !typed_opts.iter().any(|opt| opt.name == "append") {
            session.write_output_line("(no table written: a varlist may not start with a group)");
            return Ok(Vec::new());
        }
    }
    keep_blank_arguments(opts_raw, &mut typed_opts);
    let mut o = parse_outreg2_opts(typed_opts.clone())?;
    if let Some(group) = group {
        o.replace &= group.first;
        o.cttop.extend(group.titles.iter().cloned());
    }
    let (listed, variables) = split_outreg2_varlist(&varlist)?;
    if main.ends_with("using") && !typed_opts.is_empty() {
        return Err(SessionError::syntax("using requires a filename"));
    }
    let mut words = variables.split_whitespace();
    if words.any(|word| after_reserved_word(word).is_some()) && !o.sum {
        return Err(SessionError::runtime(101, "varlist not allowed"));
    }
    if o.sum && !listed.is_empty() {
        return Err(SessionError::not_implemented(
            "outreg2 sum() with weights or a list of results",
        ));
    }
    *clears |= !variables.is_empty();
    if o.eqkeep.is_some() && !o.eqdrop.is_empty() {
        return Err(SessionError::syntax(
            "eqkeep() and eqdrop() may not be combined",
        ));
    }
    let [failed_text, failed_number] = outreg2_addstat_rows(session, &mut o, clears)?;
    let terms = |list: Option<ParsedOption>| list.map(|opt| outreg2_list_terms(&opt)).transpose();
    let (keep, drop) = (terms(o.keep_list.take())?, terms(o.drop_list.take())?);
    *clears |= !o.sum && (keep.is_some() || drop.is_some());
    // Black-box: r(198), though `keep()` works.
    if group.is_some() && drop.is_some() {
        return Err(SessionError::syntax("drop() may not be combined with by"));
    }
    let sortvar = terms(o.sortvar_list.take())?.unwrap_or_default();
    o.sortvar = outreg2_sortvar_names(session, &sortvar)?;
    let mut est_names = Vec::new();
    if !o.sum {
        if !qualifier.is_empty() {
            return Err(SessionError::not_implemented(
                "outreg2 if/in qualifiers on an estimation table",
            ));
        }
        est_names = outreg2_stored_names(session, &listed)?;
        // Black-box: r(111) without active results, even for a list of stored ones, but r(198)
        // from a later step when there is a `keep()`.
        let active = session.e_returns();
        let no_results = active.get_matrix("b").is_none()
            || (est_names.is_empty() && active.get_matrix("V").is_none());
        if no_results && keep.is_none() {
            return Err(SessionError::runtime(111, "last estimates not found"));
        }
        check_outreg2_statistics(&o)?;
        if let Some(first) = est_names.first() {
            // Black-box: this is where the first result is restored, unless it is active already.
            *clears = true;
            if !active_is_stored(session, first) {
                let slot = session.stored_estimates_mut().get_mut(first);
                let slot = slot.ok_or_else(|| stored_not_found(first))?;
                reverse_e_scalar_list(&mut slot.e_returns);
                move_stored_sample_last(session, first)?;
            }
        }
        // Those of the other listed results are checked when their turn comes.
        let first = est_names.first();
        let first = first.and_then(|name| session.stored_estimates().get(name));
        let first = first.map_or(session.e_returns(), |slot| &slot.e_returns);
        failed_text.map_or(Ok(()), Err)?;
        check_outreg2_e_names(first, &o)?;
        failed_number.map_or(Ok(()), Err)?;
        if no_results {
            return Err(SessionError::syntax("last estimates not found"));
        }
        if est_names.is_empty() {
            let addstat = o.addstat_values.clone();
            column_addstat_rows(session, &addstat, &mut o)?;
            check_outreg2_adjr2(session.e_returns(), &o)?;
        }
    } else {
        failed_text.map_or(Ok(()), Err)?;
        check_outreg2_e_names(session.e_returns(), &o)?;
        failed_number.map_or(Ok(()), Err)?;
        let addstat = o.addstat_values.clone();
        column_addstat_rows(session, &addstat, &mut o)?;
    }
    if let Some(keep) = keep {
        // Black-box: beside a varlist that names variables in the data, `keep()` is read term by
        // term as `drop()` is.
        let checked = variables.is_empty()
            || variables.contains('#')
            || varlist.trim_start().starts_with('(')
            || check_outreg2_varlist(session, &variables).is_err();
        let names = outreg2_name_list(session, &keep, checked);
        if names.is_err() && o.sum {
            *clears = !listed.trim().is_empty();
        }
        o.keep = names?;
    }
    o.drop = outreg2_name_list(session, &drop.unwrap_or_default(), false)?.unwrap_or_default();
    if !o.sum {
        *clears = true;
        resolve_outreg2_alpha(&mut o)?;
    }
    let base = outreg2_base(&file);
    let ext = (file.len() > base.len()).then(|| file[base.len() + 1..].to_string());
    let ext_is = |names: &[&str]| {
        ext.as_deref()
            .is_some_and(|e| names.iter().any(|n| e.eq_ignore_ascii_case(n)))
    };
    let mut failure = None;
    // The labels and the title come in after the last result of a list, which one that fails never
    // reaches.
    let mut unfinished = false;
    // Black-box SSC `outreg2`: on an estimation table, the variables outside `[estlist]` do not
    // filter regression rows (only `keep()` / `drop()` filter).
    let mut columns = if o.sum {
        check_outreg2_statistics(&o)?;
        let sample = summary_sample(session, &variables, &qualifier)?;
        vec![outreg2_summary_table(session, &sample, &o, group)?]
    } else {
        // Black-box: an ordered model active at the call puts the whole list in `onecol` form,
        // and a call that ends with an EQUATION column then fails once the `.txt` is written, as
        // does one whose `eqkeep()` has several names. A table whose first result has one
        // equation, or one chosen by `eqkeep()` / `eqdrop()`, gets no EQUATION column: only the
        // header rows and `Constant` of `sideway` are those of `onecol`.
        let first = est_names.first().map(|name| {
            let slot = session.stored_estimates().get(name);
            slot.map(|slot| &slot.e_returns)
        });
        let first = first.unwrap_or_else(|| Some(session.e_returns()));
        let several =
            first.is_some_and(|e| has_several_equations(e) && chosen_equations(e, &o).len() != 1);
        let ordered = !est_names.is_empty() && active_is_ordered(session);
        let onecol = o.onecol || ordered;
        o.onecol = onecol && several;
        o.onecol_header = onecol;
        if est_names.is_empty() {
            let equations = outreg2_equation_columns(session.e_returns(), &o, true)?;
            o.replace &= !matches!(equations, Some(EquationColumns::Dropped));
            outreg2_columns_for_active(session, None, &o, equations.as_ref())?
        } else {
            // Black-box: the values of `addstat()` find no `r()` results in listed columns.
            let r = std::mem::take(session.r_returns_mut());
            let columns = outreg2_columns_for_stored(session, &est_names, &mut o);
            *session.r_returns_mut() = r;
            let (columns, stopped) = columns?;
            unfinished = stopped.is_some();
            let listed = o.eqkeep.is_some() && chosen_equations(session.e_returns(), &o).len() > 1;
            failure = match stopped {
                None if ordered && listed => Some(SessionError::syntax("invalid syntax")),
                stopped => stopped,
            };
            columns
        }
    };
    if let Some(group) = group {
        // Black-box: the `by` variables have no row, with `onecol` not even as an omitted level.
        let is_level = |level: &str| level.parse::<u32>().is_ok() && o.onecol_header;
        for column in &mut columns {
            let kept = column.vars.iter().map(|(name, _, _)| {
                let level = name.split_once("o.").filter(|(level, _)| is_level(level));
                let name = level.map_or(name.as_str(), |(_, name)| name);
                group.by_vars.iter().all(|by| by != name)
            });
            let kept: Vec<bool> = kept.collect();
            retain_marked(&mut column.vars, &kept);
            retain_marked(&mut column.var_eqs, &kept);
            retain_marked(&mut column.var_has_sub, &kept);
        }
    }
    let txt_path = format!("{base}.txt");
    let resolved = session.resolve_write_path(&txt_path)?;
    let exists = session.fs_exists(&resolved);
    let excel_path = if ext_is(&["xls", "xlsx", "xml", "csv"]) {
        Some(file.clone())
    } else {
        o.excel.then(|| format!("{base}.xml"))
    };
    let word_path = if ext_is(&["doc", "rtf"]) {
        Some(file.clone())
    } else {
        o.word.then(|| format!("{base}.rtf"))
    };
    let tex_opts = o.tex.clone().or_else(|| ext_is(&["tex"]).then(Vec::new));
    // Protect pre-existing companion output files (e.g. `a.xls` when `a.txt` is absent and
    // `replace` was not requested) from silent truncation.
    if !o.replace && !exists {
        for cand in [
            excel_path.as_deref(),
            word_path.as_deref(),
            tex_opts.as_ref().map(|_| ""),
        ]
        .into_iter()
        .flatten()
        {
            let target = if cand.is_empty() {
                format!("{base}.tex")
            } else {
                cand.to_string()
            };
            let cand_resolved = session.resolve_write_path(&target)?;
            if session.fs_exists(&cand_resolved) {
                return Err(SessionError::runtime(
                    602,
                    format!("file {} already exists", cand_resolved.display()),
                ));
            }
        }
    }
    // Black-box SSC `outreg2`: when neither `replace` nor `append` is specified and the target
    // `.txt` table already exists, `outreg2` defaults to appending to it.
    let mut columns = columns.into_iter();
    let appending = !o.replace && exists;
    // Black-box: `Constant` stays where each row of `sortvar()` stays in its equation.
    let mut sortvar = o.sortvar.clone();
    if est_names.is_empty() || o.sideway {
        sortvar.retain(|name| name != "Constant");
    }
    let mut table = if appending {
        let previous_bytes =
            session
                .fs_read_bytes(&resolved)
                .map_err(|err| SessionError::IoError {
                    message: format!("could not read {txt_path}: {err}"),
                    rc: 603,
                })?;
        let previous = crate::byte_text::bytes_to_text(&previous_bytes);
        Table2::parse_txt(&previous).ok_or_else(|| {
            SessionError::runtime(198, format!("{txt_path} is not an outreg2 table"))
        })?
    } else {
        let mut first = columns.next().ok_or_else(|| {
            SessionError::runtime(
                601,
                format!("no equations remain; file {txt_path} not found"),
            )
        })?;
        // Black-box SSC `outreg2`: a fresh 2+ column `sideway` table behaves like an internal
        // append of the sub-stat column onto col 0, so odd lone `addtext(Label)` rows (empty in
        // col 0 and not explicit `addtext(FE, "")` pairs) drop below valued stat rows and demote
        // into `notes`. So do those of the columns of `sum()`.
        if (o.sideway && o.substat != SubStat::None) || first.summary {
            let mut valued = Vec::with_capacity(first.stats.len());
            let mut lones = Vec::new();
            for (label, cells) in std::mem::take(&mut first.stats) {
                let is_lone_empty = !matches!(label.as_str(), "" | "Observations")
                    && cells.iter().all(String::is_empty)
                    && !first.empty_pair_addtext.iter().any(|p| p == &label);
                if is_lone_empty {
                    lones.push(label);
                } else {
                    valued.push((label, cells));
                }
            }
            first.stats = valued;
            for lone in lones.into_iter().rev() {
                if !first.notes.iter().any(|n| n == &lone) {
                    first.notes.insert(0, lone);
                    first.lone_addtext_count += 1;
                }
            }
        }
        first
    };
    // Black-box: `sideway onecol` leaves `Constant` where the leading table has it.
    let constant_last = !(o.sideway && (o.onecol || o.onecol_header));
    if !appending {
        for column in table.split_ancillary() {
            table.fill_equations();
            table.append(column, constant_last);
        }
    }
    let mut met = false;
    let single = est_names.is_empty();
    let mut hidden: Option<Vec<(String, String)>> = None;
    // Black-box: a `onecol` list loses the labels of variables that only results before its first
    // one with one equation have, or only its first result where all have several, and under
    // `sideway` of those that its last result does not have. An existing table with equations
    // loses those that a result with one equation does not have, and where each row is one line
    // those that the new result does not have; so does one without equations when several columns
    // with equations join it.
    let one_line = o.sideway || o.substat == SubStat::None;
    let mut labelled: Option<std::collections::HashSet<String>> = None;
    for (idx, mut column) in columns.enumerate() {
        if table.is_unmergeable(&column) {
            return Err(SessionError::not_implemented(
                "outreg2 stats() with several statistics beside equations in one column",
            ));
        }
        // Black-box: the first result of a list joins the equations of an existing table.
        if (table.equations || hidden.is_some()) && (!appending || idx > 0) {
            let labelled = labelled.get_or_insert_default();
            if o.sideway {
                labelled.clear();
            } else if !column.equations && hidden.is_none() {
                hidden = Some(table.hide_equations());
                labelled.clear();
            }
            labelled.extend(column.vars.iter().map(|(name, _, _)| name.clone()));
        } else if one_line && (table.equations || (column.equations && column.ncols() > 1)) {
            labelled = Some(column.vars.iter().map(|row| row.0.clone()).collect());
        } else if table.equations && table.labels {
            let known = table.vars.iter().filter(|(_, label, _)| !label.is_empty());
            let known = known.filter(|_| column.equations).chain(&column.vars);
            labelled = Some(known.map(|(name, _, _)| name.clone()).collect());
        }
        if hidden.is_some() {
            column.equations = false;
            column.var_eqs.clear();
        }
        let in_list = !appending || idx > 0;
        if table.equations && column.equations && in_list && !o.sideway {
            table.append_equations(column);
            table.sort_rows(&sortvar, false, None, false);
        } else {
            if o.sideway {
                table.fill_equations();
            }
            let mut later = column.split_ancillary();
            let last = later.pop();
            met = last.is_some();
            let known = table.var_eqs.clone();
            table.append(column, constant_last);
            for column in later {
                table.append(column, constant_last);
            }
            if single {
                if o.sideway && table.equations && !met {
                    table.regroup_equations();
                }
                let together = o.sideway && o.substat != SubStat::None;
                let known = Some(known.as_slice()).filter(|_| table.equations || !constant_last);
                table.sort_rows(&sortvar, false, known, together);
            }
            // Black-box: the last column joins the sorted table, so that its rows that belong to no
            // equation close it.
            if let Some(last) = last {
                table.append(last, constant_last);
            }
        }
    }
    let unnamed_block = hidden.is_some();
    if let Some(hidden) = hidden {
        table.show_equations(hidden);
    }
    if appending && !single && o.sideway && table.equations && !met {
        // Black-box: the second column of a `sideway` result meets the equations of the first.
        table.regroup_equations();
    }
    if table.ncols() > 1 && !(appending && single) {
        let known = table.var_eqs.clone();
        let known = Some(known.as_slice())
            .filter(|_| (single || o.sideway) && (table.equations || !constant_last));
        table.sort_rows(&sortvar, unnamed_block, known, true);
    }
    if unfinished {
        table.labels = false;
        table.title = None;
        if table.equations {
            table.qualify_names();
        }
    } else if appending && o.onecol_header {
        table.split_qualified_names();
    }
    if table.labels {
        table.relabel(session);
        if let Some(labelled) = labelled {
            for ((name, label, _), eq) in table.vars.iter_mut().zip(&table.var_eqs) {
                if !eq.is_empty() && !labelled.contains(name) && name != "Constant" {
                    label.clear();
                }
            }
        }
    }
    let mut text = table.to_txt();
    let mut goes_on = true;
    if text.contains(TAB_MARK) {
        // Black-box: only a table of one column stops the call, or a note of a `sideway` table.
        let stops = match o.sideway {
            true => table.notes.iter().any(|note| note.contains(TAB_MARK)),
            false => table.ncols() == 1,
        };
        (text, goes_on) = table.split_marked_tabs(stops && !appending);
    }
    write_confined(
        session,
        &txt_path,
        &crate::byte_text::text_to_bytes(&text),
        WriteMode::Truncate,
    )?;
    if !goes_on {
        return Err(SessionError::type_mismatch(
            "a column of the table is empty",
        ));
    }
    if let Some(err) = failure {
        return Err(err);
    }
    if table.equations && !table.summary && active_is_ordered(session) {
        return Err(SessionError::syntax("invalid syntax"));
    }
    let mut written = vec![txt_path.clone()];
    // Companion formats resolved above (`excel_path`, `word_path`, `tex_opts`) were validated
    // against preexisting non-outreg2 files before writing `txt_path`.
    // Black-box: `onecol` tables without equations show names in place of labels there, unless
    // the active results are those of an ordered model, and those with equations lose the title
    // outside TeX.
    let onecol = o.onecol_header && !active_is_ordered(session);
    let (labels, title) = (table.labels, table.title.clone());
    let (vars, stats, notes) = (table.vars.clone(), table.stats.clone(), table.notes.clone());
    // Black-box: there the table reaches down to the last blank row, so the notes above a blank
    // one belong to it.
    if let Some(blank) = notes.iter().rposition(String::is_empty) {
        let blanks = vec![String::new(); table.ncols()];
        let above = table.notes.drain(..=blank);
        table.stats.extend(above.map(|note| (note, blanks.clone())));
    }
    if table.labels && !table.equations && onecol {
        // Black-box: the labels then stand in for the cells that the first column lacks.
        table.labels = false;
        for (_, label, cells) in &mut table.vars {
            if let Some((cell, _)) = cells.first_mut().filter(|cell| cell.0.is_empty()) {
                cell.clone_from(label);
            }
        }
    }
    if let Some(tex_opts) = &tex_opts {
        let path = format!("{base}.tex");
        write_confined(
            session,
            &path,
            &crate::byte_text::text_to_bytes(&table.to_tex(tex_opts, session.globals())),
            WriteMode::Truncate,
        )?;
        written.push(path);
    }
    let mut hidden_title = "";
    if table.equations && (onecol || !table.labels) {
        hidden_title = title.as_deref().unwrap_or("");
        table.title = title.as_ref().map(|title| title.replace(|c| c != '\n', ""));
    }
    if let Some(path) = excel_path {
        write_confined(
            session,
            &path,
            &crate::byte_text::text_to_bytes(&table.to_xml()),
            WriteMode::Truncate,
        )?;
        written.push(path);
    }
    if let Some(path) = word_path {
        write_confined(
            session,
            &path,
            &crate::byte_text::text_to_bytes(&table.to_rtf(hidden_title)),
            WriteMode::Truncate,
        )?;
        written.push(path);
    }
    (table.labels, table.title, table.vars) = (labels, title, vars);
    (table.stats, table.notes) = (stats, notes);
    if o.dta {
        let path = format!("{base}_dta.dta");
        let ds = table.to_dataset()?;
        let resolved = session.resolve_write_path(&path)?;
        let bytes = crate::dataset::dta_io::encode_dta(&ds, &resolved)?;
        write_confined(session, &path, &bytes, WriteMode::Truncate)?;
        written.push(path);
    }
    write_outreg2_pref(session, &file, &typed_opts)?;
    Ok(written)
}

/// Black-box side effect: `outreg2` records its last call in `outreg2.pref` next to the
/// `outreg2.ado` it ran from -- `c(current_date)`, ``using `"<file>"'`` (a bare name gains
/// `.txt`) and the typed options other than `replace` / `sum()`, joined by single spaces with
/// no final newline (slot #17 leaves `Code/ado/o/outreg2.pref`). Rustata writes it only when
/// that `outreg2.ado` lies under the working directory (a project's bundled ado folder), never
/// into a system or user ado tree.
fn write_outreg2_pref(
    session: &mut StataSession,
    file: &str,
    typed_opts: &[ParsedOption],
) -> Result<(), SessionError> {
    let Some(ado) = crate::runtime::ado_loader::find_ado_file(session, "outreg2") else {
        return Ok(());
    };
    let (Some(Ok(dir)), Ok(cwd)) = (
        ado.parent().map(std::path::Path::canonicalize),
        session.working_directory().canonicalize(),
    ) else {
        return Ok(());
    };
    if !dir.starts_with(&cwd) {
        return Ok(());
    }
    let Some(StataValue::Str(date)) = crate::runtime::ado_spine::c_value(session, "current_date")
    else {
        return Ok(());
    };
    let using = if outreg2_base(file).len() == file.len() {
        format!("{file}.txt")
    } else {
        file.to_string()
    };
    let options: Vec<String> = typed_opts
        .iter()
        .filter(|opt| {
            let name = opt.name.to_ascii_lowercase();
            name != "replace" && name != "sum"
        })
        .map(|opt| match &opt.arg {
            Some(arg) => format!("{}({arg})", opt.name),
            None => opt.name.clone(),
        })
        .collect();
    let options = options.join(" ").replace(TAB_MARK, "\t");
    let text = format!("{date}\nusing `\"{using}\"'\n{options}");
    let path = dir.join("outreg2.pref");
    write_confined(
        session,
        &path.to_string_lossy(),
        text.as_bytes(),
        WriteMode::Truncate,
    )?;
    Ok(())
}

/// Options black-box verified for `outreg2 ..., sum()`; any other is not implemented.
const SUMMARY_OPTIONS: &[&str] = &[
    "stats", "sum", "replace", "append", "excel", "word", "tex", "label", "keep", "drop", "eqkeep",
    "eqdrop", "sortvar", "ctitle", "title", "addnote", "seeout", "see", "dec", "bdec", "sdec",
    "auto", "noaster", "noni", "noobs", "nocons", "nonotes", "nor2", "adjr2", "bracket", "br",
    "addtext", "addstat", "adec", "e", "cttop", "sideway", "nodepvar", "noparen", "2aster",
    "alpha", "tdec", "pdec", "rdec", "nolabel",
];

/// The columns of `sum(detail)`; those of `sum(log)` are the first five.
const SUMMARY_STATS: [&str; 19] = [
    "N", "mean", "sd", "min", "max", "sum_w", "Var", "skewness", "kurtosis", "sum", "p1", "p5",
    "p10", "p25", "p50", "p75", "p90", "p95", "p99",
];

/// One of the `SUMMARY_STATS` of a variable with these moments, values and sorted values.
fn summary_statistic(
    name: &str,
    moments: &SummaryStats,
    [values, sorted]: [&[f64]; 2],
) -> Option<f64> {
    let n = moments.n as f64;
    match name {
        "N" | "sum_w" => Some(n),
        "mean" => moments.mean,
        "sd" => moments.sd,
        "min" => moments.min,
        "max" => moments.max,
        "Var" => moments.var,
        "sum" => Some(moments.sum),
        "skewness" | "kurtosis" => {
            let mean = moments.mean?;
            let central = |k| values.iter().map(|v| (v - mean).powi(k)).sum::<f64>() / n;
            let m2 = central(2);
            let shape = match name {
                "skewness" => central(3) / m2.powf(1.5),
                _ => central(4) / (m2 * m2),
            };
            (m2 > 0.0).then_some(shape)
        }
        _ if sorted.is_empty() => None,
        _ => Some(detail_percentile(
            sorted,
            name.strip_prefix('p')?.parse().ok()?,
        )),
    }
}

/// Rows of the dataset with their weights of this kind.
type WeightedRows = (WeightKind, Vec<(usize, f64)>);

/// The rows of `rows` with a weight in the active results, and that weight. Black-box: the tables of
/// `sum()` use the weights of these results, and `pweight` is r(101).
fn summary_weights(
    session: &StataSession,
    rows: impl Iterator<Item = usize>,
) -> Result<Option<WeightedRows>, SessionError> {
    let part = |name| session.e_returns().get_macro(name).unwrap_or("").trim();
    let text = part("wexp").trim_start_matches('=').trim();
    let Some(kind) = WeightKind::parse(part("wtype")).filter(|_| !text.is_empty()) else {
        return Ok(None);
    };
    if kind == WeightKind::Probability {
        return Err(SessionError::runtime(101, "pweights not allowed"));
    }
    let not_found = |_| SessionError::runtime(111, format!("{text} not found"));
    let expr = parse_expr(text).map_err(not_found)?;
    let mut weights = Vec::new();
    for row in rows {
        let value = eval_expr(&expr, session, Some(row)).and_then(|value| value.as_num());
        match value.map_err(not_found)?.finite() {
            None | Some(0.0) => {}
            Some(weight) if weight < 0.0 && kind == WeightKind::Importance => {
                return Err(SessionError::not_implemented(
                    "outreg2 sum() with negative iweights",
                ));
            }
            Some(weight) if weight < 0.0 => {
                return Err(SessionError::runtime(402, "negative weights encountered"));
            }
            Some(weight) if kind == WeightKind::Frequency && weight.fract() != 0.0 => {
                return Err(SessionError::runtime(
                    401,
                    "may not use noninteger frequency weights",
                ));
            }
            Some(weight) => weights.push((row, weight)),
        }
    }
    Ok(Some((kind, weights)))
}

/// One of the `SUMMARY_STATS` of a variable with these `(value, weight)`. Black-box: `N` counts the
/// observations of an `iweight`, where one has no spread and several equal ones have none left even
/// if their weights sum to less than 1.
fn weighted_statistic(
    name: &str,
    kind: WeightKind,
    values: &[(f64, f64)],
    stats: &DetailStats,
) -> Option<f64> {
    let importance = kind == WeightKind::Importance;
    let constant = [stats.min, stats.max] == [stats.mean; 2] && stats.n != 1.0;
    let var = match stats.var {
        _ if importance && values.len() < 2 => None,
        None if importance && constant => Some(0.0),
        var => var,
    };
    match name {
        "N" if importance => Some(values.len() as f64),
        "N" => Some(stats.n),
        "mean" => stats.mean,
        "sd" => var.map(f64::sqrt),
        "min" => stats.min,
        "max" => stats.max,
        "sum_w" => Some(values.iter().map(|(_, weight)| weight).sum()),
        "Var" => var,
        "skewness" => stats.skewness,
        "kurtosis" => stats.kurtosis,
        "sum" => Some(stats.sum),
        _ => {
            let percent: u32 = name.strip_prefix('p')?.parse().ok()?;
            stats.pctiles.iter().find(|(p, _)| *p == percent)?.1
        }
    }
}

/// The columns of a `sum()` table, as `(title, statistic)`. Black-box: `eqkeep()` sets their order,
/// and a name that is no statistic of the table repeats the column to its left.
fn summary_columns(o: &Outreg2Opts) -> Result<Vec<(String, &'static str)>, SessionError> {
    let table = &SUMMARY_STATS[..if o.sum_detail { 19 } else { 5 }];
    let all = || table.iter().map(ToString::to_string).collect();
    let mut columns: Vec<(String, &str)> = Vec::new();
    for name in o.eqkeep.clone().unwrap_or_else(all) {
        if o.eqdrop.contains(&name) || columns.iter().any(|(title, _)| *title == name) {
            continue;
        }
        let known = table.iter().find(|stat| **stat == name).copied();
        let Some(stat) = known.or(columns.last().map(|(_, stat)| *stat)) else {
            return Err(SessionError::runtime(111, format!("{name} not found")));
        };
        columns.push((name, stat));
    }
    if columns.len() < 2 {
        // The reference stacks every statistic of a one-statistic table into a single column.
        return Err(SessionError::not_implemented(
            "outreg2 sum() with a single statistic",
        ));
    }
    Ok(columns)
}

/// The rows that the `if` and `in` of an `outreg2 ..., sum()` choose. Black-box: they stand before
/// `using`, behind a list of variables that has no effect, or behind the file name.
fn summary_sample(
    session: &StataSession,
    varlist: &str,
    qualifier: &str,
) -> Result<Vec<bool>, SessionError> {
    let (_, if_before, in_before) = crate::commands::extract_if_in(varlist)?;
    let (extra, if_expr, in_range) = crate::commands::extract_if_in(qualifier)?;
    let twice = !qualifier.is_empty() && (if_before.is_some() || in_before.is_some());
    if !extra.trim().is_empty() || twice {
        return Err(SessionError::syntax(format!("invalid '{qualifier}'")));
    }
    let (if_expr, in_range) = (if_before.or(if_expr), in_before.or(in_range));
    crate::commands::eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())
}

/// A `sum()` cell: blank when missing, `d.ddde+NN` once it rounds above one million,
/// an exact integer without decimals (`2,000`, `5`, `0`), otherwise `auto(sig)`.
fn summary_cell(x: Option<f64>, sig: i64) -> String {
    let Some(x) = x.filter(|v| v.is_finite()) else {
        return String::new();
    };
    if x.abs().round() > 1e6 {
        return scientific(x, sig.clamp(0, 99) as usize);
    }
    if x == x.trunc() {
        return fixed_with_commas(x, 0);
    }
    auto_format(x, sig)
}

/// The `outreg2 ..., sum()` table with the `summary_columns` and a row per numeric variable (dataset
/// order, `keep()`/`drop()` applied) with observations in the sample. The values of a `by` group
/// title its first column (`grp 0`, one row per `by` variable).
fn outreg2_summary_table(
    session: &StataSession,
    mask: &[bool],
    o: &Outreg2Opts,
    group: Option<&ByGroup>,
) -> Result<Table2, SessionError> {
    if let Some(name) = o
        .given
        .iter()
        .find(|n| !SUMMARY_OPTIONS.contains(&n.as_str()))
    {
        return Err(SessionError::not_implemented(format!(
            "outreg2 sum() with {name}()"
        )));
    }
    let columns = summary_columns(o)?;
    let used = || (0..mask.len()).filter(|&row| mask[row]);
    let weights = summary_weights(session, used())?;
    let rows_used: Vec<(usize, f64)> = match &weights {
        Some((_, weights)) => weights.clone(),
        None => used().map(|row| (row, 1.0)).collect(),
    };
    if rows_used.is_empty() {
        // Black-box: r(111) in the first group of a `by`.
        let rc = if group.is_some_and(|group| group.first) {
            111
        } else {
            198
        };
        return Err(SessionError::runtime(rc, "no observations"));
    }
    let kind = weights.map(|(kind, _)| kind);
    if o.sum_detail && kind == Some(WeightKind::Importance) {
        return Err(SessionError::runtime(101, "iweights not allowed"));
    }
    let ds = session.dataset();
    let vars: Vec<String> = ds
        .variables()
        .iter()
        .filter(|v| !v.storage_type().is_string())
        .map(|v| v.name.clone())
        .filter(|name| {
            o.keep.as_ref().is_none_or(|keep| keep.contains(name)) && !o.drop.contains(name)
        })
        .collect();
    let k = columns.len();
    // Black-box: a summary table still reports the groups of active panel results, and each of its
    // columns has the added rows.
    let group_rows = group_count_row(session).filter(|_| !o.noni);
    let mut empty_pair_addtext = Vec::new();
    let added = outreg2_added_rows(session, None, o, &mut empty_pair_addtext);
    if o.estats_all && added.is_empty() {
        return Err(SessionError::syntax("no e() results"));
    }
    let stats = group_rows.into_iter().chain(added);
    let stats = stats.map(|(label, text)| (label, vec![text; k])).collect();
    let mut rows: Vec<VarRow> = Vec::new();
    for name in &vars {
        let Some(var) = ds.variable(name) else {
            continue;
        };
        let value = |&(row, weight): &(usize, f64)| {
            let value = var.data().get_num(row).and_then(|value| value.finite());
            value.map(|value| (value, weight))
        };
        let mut values: Vec<(f64, f64)> = rows_used.iter().filter_map(value).collect();
        if values.is_empty() {
            continue;
        }
        let weighted = kind.map(|kind| {
            let need = if o.sum_detail {
                Need::DETAIL
            } else {
                Need::VARIANCE
            };
            let numbers = Numbers::Weighted(&mut values, kind);
            (kind, detail_stats(numbers, need, false))
        });
        let moments = crate::commands::inspect::compute_summary_stats(var.data(), mask);
        let plain: Vec<f64> = values.iter().map(|(value, _)| *value).collect();
        let mut sorted = if o.sum_detail {
            plain.clone()
        } else {
            Vec::new()
        };
        sorted.sort_by(f64::total_cmp);
        let cells = columns
            .iter()
            .map(|(_, stat)| {
                let value = match &weighted {
                    Some((kind, stats)) => weighted_statistic(stat, *kind, &values, stats),
                    None => summary_statistic(stat, &moments, [&plain, &sorted]),
                };
                // `dec(d)`: every cell, `N` included, in signed fixed `d` decimals
                // (black-box: `60.00`, `-0.00`).
                let cell = match o.bdec {
                    Some(d) => value
                        .filter(|v| v.is_finite())
                        .map_or_else(|| ".".to_string(), |v| fixed_12(v, d)),
                    None => summary_cell(value, o.sig),
                };
                (cell, String::new())
            })
            .collect();
        rows.push((name.clone(), variable_label(session, name), cells));
    }
    let titles: Vec<String> = columns.iter().map(|(title, _)| title.clone()).collect();
    let own_title = o.ctitle.as_deref().and_then(<[String]>::split_last);
    let mut cttops = vec![own_title.map_or_else(Vec::new, |(_, above)| above.to_vec()); k];
    if own_title.is_none() {
        cttops[0].clone_from(&o.cttop);
    }
    let var_has_sub = vec![false; rows.len()];
    Ok(Table2 {
        title: o.title.clone(),
        labels: o.label,
        equations: false,
        var_eqs: Vec::new(),
        ctitles: own_title.map_or(titles, |(title, _)| vec![title.clone(); k]),
        cttops,
        vars: rows,
        stats,
        notes: o.addnote.clone(),
        lone_addtext_count: 0,
        unnumbered: 0,
        empty_pair_addtext,
        summary: true,
        var_has_sub,
    })
}

// =============================================================================================
// outreg (Gallup)
// =============================================================================================

#[derive(Debug, Clone, Default)]
struct OutregTable {
    ctitles: Vec<String>,
    /// Optional header cells for the leading row-title column(s) from `ctitles(...)`.
    rtitle_headers: Vec<String>,
    /// `(name, cells)`; each cell `(coef_line, substat_line)`.
    vars: Vec<(String, Vec<(String, String)>)>,
    /// Optional per-row sub-row titles (`frmttable` `substat(1)` odd `rtitles` entries).
    sub_rtitles: Vec<String>,
    /// Parallel to `vars`: true when row `i` originated from a two-stat (`!single_stat && !side`)
    /// table and therefore owns its inline `.1` sub-statistic row (even when its sub-stat is `.`).
    var_has_sub_slot: Vec<bool>,
    /// Parallel to `vars`: true strictly for `outreg`'s `_cons` intercept row (never for slope
    /// regressors or `frmttable` rows, regardless of display label such as `"Constant"`).
    var_is_cons: Vec<bool>,
    /// `(tex title, rtf title, cells)`.
    stats: Vec<(String, String, Vec<String>)>,
    legend: Vec<(String, f64)>,
    title: Option<String>,
    note: Option<String>,
    /// `plain` layout: no `\noalign{\smallskip}`, no `\begin{footnotesize}`, plain `R2`/`N`.
    plain: bool,
    /// `nocenter`: omit `\begin{center}` / `\end{center}`.
    nocenter: bool,
    /// `nolegend`: suppress significance-star legend.
    nolegend: bool,
    /// Optional explicit LaTeX tabular column alignment string (e.g. `lrr`, `llcc`).
    coljust: Option<String>,
    /// Whether the leftmost column holds row labels (`false` for label-less `frmttable`).
    has_row_titles: bool,
    /// Number of row-title columns (`1` normally; `>= 2` when `rtitles` has comma-separated cols).
    rtitle_cols: usize,
    /// `nosubstat`: statistics sit in their own columns, so there are no sub-statistic rows.
    side: bool,
    /// Single-stat mode (`stats(b)`): no sub-statistic rows at all.
    single_stat: bool,
    /// Extra rows added via `addrows(...)`: `(label, cells)`.
    extra_rows: Vec<(String, Vec<String>)>,
    /// True when `extra_rows` belong to an untitled `frmttable` block, so each `(c0, cells)`
    /// entry stores `1 + cells.len()` data cells without a row-title column.
    extra_rows_untitled: bool,
    /// Vertically appended sub-tables (`append`).
    appended: Vec<OutregTable>,
    /// True when constructed by `frmttable` (as opposed to `outreg`).
    from_frmttable: bool,
    /// True when the base call was two-stat (`!side && !single_stat`), which fixes whether RTF
    /// applies alternating `{\fs24}`/`{\fs20}` font wrappers and `\sa79` spacing and whether TeX
    /// emits `\noalign{\smallskip}` / `\begin{footnotesize}`. Fixed by the base call.
    base_styled: bool,
    /// True when styled appended blocks should alternate `\sa0` / `\sa79` by font slot
    /// (`frmttable substat(1)` without `addrows`, or `outreg noautosumm` with `_cons` and no
    /// `addrows`). Fixed by the base call.
    appended_alt_sa: bool,
    /// Fixed merge insertion point `Some((block_idx, before_cons))`, or `None` when the table is
    /// open (`frmttable` without `addrows()`). `block_idx == 0` targets `self`; `block_idx == 1 + j`
    /// targets `self.appended[j]`. When `before_cons` is true (`outreg` with `_cons`), unmatched
    /// rows insert before the trailing `_cons` of that block; otherwise they insert at the end of
    /// that block's body rows (before its `stats` / `extra_rows`).
    merge_marker: Option<(usize, bool)>,
}

static OUTREG_TABLES: Mutex<Option<HashMap<String, OutregTable>>> = Mutex::new(None);

fn with_outreg_tables<T>(f: impl FnOnce(&mut HashMap<String, OutregTable>) -> T) -> T {
    // All sessions share these tables. A repetition that may not change them ends after this.
    if crate::outside::may_change_other().is_err() {
        return f(&mut HashMap::new());
    }
    let mut guard = OUTREG_TABLES
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f(guard.get_or_insert_with(HashMap::new))
}

struct RtfFlatRow {
    label: String,
    plain_label: String,
    cells: Vec<String>,
    styled_slot: Option<usize>,
    use_alt_sa: bool,
}

impl OutregTable {
    fn n_cols(&self) -> usize {
        self.ctitles
            .len()
            .max(self.vars.iter().map(|(_, c)| c.len()).max().unwrap_or(0))
            .max(
                self.stats
                    .iter()
                    .map(|(_, _, c)| c.len())
                    .max()
                    .unwrap_or(0),
            )
            .max(
                self.extra_rows
                    .iter()
                    .map(|(_, c)| {
                        if self.extra_rows_untitled {
                            1 + c.len()
                        } else {
                            c.len()
                        }
                    })
                    .max()
                    .unwrap_or(0),
            )
            .max(
                self.appended
                    .iter()
                    .map(OutregTable::n_cols)
                    .max()
                    .unwrap_or(0),
            )
    }

    fn merge(&mut self, mut other: OutregTable, stored_merge: bool) {
        let nc = self.n_cols();
        let added = other.n_cols();
        if !self.ctitles.is_empty() || !other.ctitles.is_empty() {
            if self.ctitles.len() < nc {
                self.ctitles.resize(nc, String::new());
            }
            let mut other_ct = other.ctitles;
            if other_ct.len() < added {
                other_ct.resize(added, String::new());
            }
            self.ctitles.extend(other_ct);
        }
        let empty = (String::new(), String::new());
        for (_, cells) in &mut self.vars {
            cells.resize(nc + added, empty.clone());
        }
        if self.sub_rtitles.len() < self.vars.len() {
            self.sub_rtitles.resize(self.vars.len(), String::new());
        }
        let default_self_sub = !self.single_stat && !self.side;
        if self.var_has_sub_slot.len() < self.vars.len() {
            self.var_has_sub_slot
                .resize(self.vars.len(), default_self_sub);
        }
        if self.var_is_cons.len() < self.vars.len() {
            self.var_is_cons.resize(self.vars.len(), false);
        }
        for app in &mut self.appended {
            if app.sub_rtitles.len() < app.vars.len() {
                app.sub_rtitles.resize(app.vars.len(), String::new());
            }
            let default_app_sub = !app.single_stat && !app.side;
            if app.var_has_sub_slot.len() < app.vars.len() {
                app.var_has_sub_slot.resize(app.vars.len(), default_app_sub);
            }
            if app.var_is_cons.len() < app.vars.len() {
                app.var_is_cons.resize(app.vars.len(), false);
            }
        }
        let mut other_subs = other.sub_rtitles;
        if other_subs.len() < other.vars.len() {
            other_subs.resize(other.vars.len(), String::new());
        }
        let default_other_sub = !other.single_stat && !other.side;
        let mut other_has_subs = other.var_has_sub_slot;
        if other_has_subs.len() < other.vars.len() {
            other_has_subs.resize(other.vars.len(), default_other_sub);
        }
        let mut other_is_cons = other.var_is_cons;
        if other_is_cons.len() < other.vars.len() {
            other_is_cons.resize(other.vars.len(), false);
        }
        let cons_insert_pos = |is_cons: &[bool]| -> usize {
            let Some(mut pos) = is_cons.iter().rposition(|&c| c) else {
                return is_cons.len();
            };
            while pos > 0 && is_cons[pos - 1] {
                pos -= 1;
            }
            pos
        };
        let other_has_appended = !other.appended.is_empty();
        let other_extra_untitled = other.extra_rows_untitled;
        let any_self_titled = self.has_row_titles || self.appended.iter().any(|b| b.has_row_titles);
        let other_has_cons_footer = other.merge_marker.is_some_and(|(_, bc)| bc);
        let mut consumed_other_appended = false;
        let mut consumed_other_footers = false;
        let mut touched_base = false;
        let merge_footers_into =
            |target_extra_untitled: &mut bool,
             target_stats: &mut Vec<(String, String, Vec<String>)>,
             target_extra: &mut Vec<(String, Vec<String>)>,
             in_stats: Vec<(String, String, Vec<String>)>,
             in_extra: Vec<(String, Vec<String>)>| {
                for (_, _, cells) in target_stats.iter_mut() {
                    if cells.len() < nc + added {
                        cells.resize(nc + added, String::new());
                    }
                }
                for (tex, rtf, cells) in in_stats {
                    if let Some(existing) = target_stats.iter_mut().find(|(t, _, _)| *t == tex) {
                        for (k, value) in cells.into_iter().take(added).enumerate() {
                            existing.2[nc + k] = value;
                        }
                    } else {
                        let mut new_cells = vec![String::new(); nc];
                        new_cells.extend(cells.into_iter().take(added));
                        new_cells.resize(nc + added, String::new());
                        target_stats.push((tex, rtf, new_cells));
                    }
                }
                if !*target_extra_untitled
                    && other_extra_untitled
                    && !any_self_titled
                    && target_extra.is_empty()
                {
                    *target_extra_untitled = true;
                }
                if *target_extra_untitled && (in_extra.is_empty() || other_extra_untitled) {
                    let rest_w = (nc + added).saturating_sub(1);
                    for (_, cells) in target_extra.iter_mut() {
                        if cells.len() < rest_w {
                            cells.resize(rest_w, String::new());
                        }
                    }
                    for (idx, (in_c0, in_rest)) in in_extra.into_iter().enumerate() {
                        let mut in_cells: Vec<String> = Vec::with_capacity(added);
                        in_cells.push(in_c0);
                        in_cells.extend(in_rest);
                        if let Some(existing) = target_extra.get_mut(idx) {
                            for (k, value) in in_cells.into_iter().take(added).enumerate() {
                                let col = nc + k;
                                if col == 0 {
                                    existing.0 = value;
                                } else if col - 1 < existing.1.len() {
                                    existing.1[col - 1] = value;
                                }
                            }
                        } else {
                            let mut row = vec![String::new(); nc + added];
                            for (k, value) in in_cells.into_iter().take(added).enumerate() {
                                if nc + k < row.len() {
                                    row[nc + k] = value;
                                }
                            }
                            let c0 = row.first().cloned().unwrap_or_default();
                            let rest = if row.len() > 1 {
                                row[1..].to_vec()
                            } else {
                                Vec::new()
                            };
                            target_extra.push((c0, rest));
                        }
                    }
                } else if other_extra_untitled {
                    for (_, cells) in target_extra.iter_mut() {
                        if cells.len() < nc + added {
                            cells.resize(nc + added, String::new());
                        }
                    }
                    for (idx, (in_c0, in_rest)) in in_extra.into_iter().enumerate() {
                        let mut in_cells: Vec<String> = Vec::with_capacity(added);
                        in_cells.push(in_c0);
                        in_cells.extend(in_rest);
                        if let Some(existing) = target_extra.get_mut(idx) {
                            for (k, value) in in_cells.into_iter().take(added).enumerate() {
                                existing.1[nc + k] = value;
                            }
                        } else {
                            let mut new_cells = vec![String::new(); nc];
                            new_cells.extend(in_cells.into_iter().take(added));
                            new_cells.resize(nc + added, String::new());
                            target_extra.push((String::new(), new_cells));
                        }
                    }
                } else {
                    for (_, cells) in target_extra.iter_mut() {
                        if cells.len() < nc + added {
                            cells.resize(nc + added, String::new());
                        }
                    }
                    for (label, cells) in in_extra {
                        if let Some(existing) = target_extra.iter_mut().find(|(l, _)| *l == label) {
                            for (k, value) in cells.into_iter().take(added).enumerate() {
                                existing.1[nc + k] = value;
                            }
                        } else {
                            let mut new_cells = vec![String::new(); nc];
                            new_cells.extend(cells.into_iter().take(added));
                            new_cells.resize(nc + added, String::new());
                            target_extra.push((label, new_cells));
                        }
                    }
                }
            };
        if !any_self_titled || !other.has_row_titles {
            touched_base = true;
            // Positional merge whenever either side lacks custom row titles; adopt the titled
            // side's row names when merging a titled table into an untitled base.
            let adopt_other_names = !self.has_row_titles && other.has_row_titles;
            if adopt_other_names {
                self.has_row_titles = true;
                if self.extra_rows_untitled {
                    self.extra_rows_untitled = false;
                    for (c0, rest) in &mut self.extra_rows {
                        let mut cells = Vec::with_capacity(1 + rest.len());
                        cells.push(std::mem::take(c0));
                        cells.extend(std::mem::take(rest));
                        *rest = cells;
                    }
                }
            }
            for (idx, ((((name, cells), sub_rt), row_has_sub), row_is_cons)) in other
                .vars
                .into_iter()
                .zip(other_subs.into_iter())
                .zip(other_has_subs.into_iter())
                .zip(other_is_cons.into_iter())
                .enumerate()
            {
                if let Some(existing) = self.vars.get_mut(idx) {
                    if adopt_other_names {
                        existing.0 = name;
                        if let Some(slot) = self.sub_rtitles.get_mut(idx) {
                            *slot = sub_rt;
                        }
                        if let Some(slot) = self.var_is_cons.get_mut(idx) {
                            *slot = row_is_cons;
                        }
                    } else if let Some(slot) = self.var_is_cons.get_mut(idx) {
                        *slot = *slot || row_is_cons;
                    }
                    if let Some(slot) = self.var_has_sub_slot.get_mut(idx) {
                        *slot = *slot || row_has_sub;
                    }
                    for (k, cell) in cells.into_iter().take(added).enumerate() {
                        existing.1[nc + k] = cell;
                    }
                } else {
                    let mut new_cells = vec![empty.clone(); nc];
                    new_cells.extend(cells.into_iter().take(added));
                    new_cells.resize(nc + added, empty.clone());
                    self.vars.push((name, new_cells));
                    self.sub_rtitles.push(sub_rt);
                    self.var_has_sub_slot.push(row_has_sub);
                    self.var_is_cons.push(row_is_cons);
                }
            }
            if self.merge_marker.is_none()
                && let Some((_, bc)) = other.merge_marker
            {
                self.merge_marker = Some((0, bc));
            }
        } else if self.has_row_titles
            && other_has_appended
            && self.appended.len() == other.appended.len()
        {
            touched_base = true;
            // Parallel multi-block titled merge (`replay(p) merge(q)` with equal block counts):
            // match and insert top-block rows in `self.vars` and merge appended blocks pairwise.
            let base_before_cons = self.merge_marker.is_some_and(|(_, bc)| bc);
            let mut ins_pos = if base_before_cons {
                cons_insert_pos(&self.var_is_cons)
            } else {
                self.vars.len()
            };
            #[derive(Clone, Copy)]
            enum BaseBlankAnchor {
                Leading(usize),
                Matched { next_idx: usize, on_sub_slot: bool },
                CrossedNextBlock,
                Unmatched,
            }
            let mut blank_anchor = BaseBlankAnchor::Leading(0);
            type CarriedBlankRow = (Vec<(String, String)>, String, bool);
            let mut carried_next_blanks: Vec<CarriedBlankRow> = Vec::new();
            let can_cross_to_first_app = self.merge_marker.is_none()
                && self.stats.is_empty()
                && self.extra_rows.is_empty()
                && self.appended.first().is_some_and(|b| {
                    b.vars
                        .first()
                        .is_some_and(|(n, _)| !b.has_row_titles || n.is_empty())
                });
            for ((((name, cells), sub_rt), row_has_sub), row_is_cons) in other
                .vars
                .into_iter()
                .zip(other_subs.into_iter())
                .zip(other_has_subs.into_iter())
                .zip(other_is_cons.into_iter())
            {
                let is_cons_footer = other_has_cons_footer && row_is_cons;
                if !is_cons_footer && name.is_empty() {
                    match blank_anchor {
                        BaseBlankAnchor::Leading(idx) => {
                            if self.vars.get(idx).is_some_and(|(n, _)| n.is_empty()) {
                                for (k, cell) in cells.into_iter().take(added).enumerate() {
                                    self.vars[idx].1[nc + k] = cell;
                                }
                                self.var_has_sub_slot[idx] =
                                    self.var_has_sub_slot[idx] || row_has_sub;
                                blank_anchor = BaseBlankAnchor::Leading(idx + 1);
                            } else if idx > 0 {
                                let mut new_cells = vec![empty.clone(); nc];
                                new_cells.extend(cells.into_iter().take(added));
                                new_cells.resize(nc + added, empty.clone());
                                self.vars.insert(idx, (String::new(), new_cells));
                                self.sub_rtitles.insert(idx, sub_rt);
                                self.var_has_sub_slot.insert(idx, row_has_sub);
                                self.var_is_cons.insert(idx, false);
                                if idx <= ins_pos {
                                    ins_pos += 1;
                                }
                                blank_anchor = BaseBlankAnchor::Leading(idx + 1);
                            } else {
                                let mut new_cells = vec![empty.clone(); nc];
                                new_cells.extend(cells.into_iter().take(added));
                                new_cells.resize(nc + added, empty.clone());
                                self.vars.insert(ins_pos, (name, new_cells));
                                self.sub_rtitles.insert(ins_pos, sub_rt);
                                self.var_has_sub_slot.insert(ins_pos, row_has_sub);
                                self.var_is_cons.insert(ins_pos, false);
                                ins_pos += 1;
                                blank_anchor = BaseBlankAnchor::Unmatched;
                            }
                        }
                        BaseBlankAnchor::Matched {
                            next_idx,
                            on_sub_slot,
                        } => {
                            if on_sub_slot {
                                let matched_idx = next_idx - 1;
                                for (k, cell) in cells.into_iter().take(added).enumerate() {
                                    self.vars[matched_idx].1[nc + k].1 = cell.0;
                                }
                                blank_anchor = BaseBlankAnchor::Matched {
                                    next_idx,
                                    on_sub_slot: false,
                                };
                            } else if self.vars.get(next_idx).is_some_and(|(n, _)| n.is_empty()) {
                                for (k, cell) in cells.into_iter().take(added).enumerate() {
                                    self.vars[next_idx].1[nc + k] = cell;
                                }
                                self.var_has_sub_slot[next_idx] =
                                    self.var_has_sub_slot[next_idx] || row_has_sub;
                                blank_anchor = BaseBlankAnchor::Matched {
                                    next_idx: next_idx + 1,
                                    on_sub_slot: false,
                                };
                            } else if next_idx == self.vars.len() && can_cross_to_first_app {
                                carried_next_blanks.push((cells, sub_rt, row_has_sub));
                                blank_anchor = BaseBlankAnchor::CrossedNextBlock;
                            } else {
                                let mut new_cells = vec![empty.clone(); nc];
                                new_cells.extend(cells.into_iter().take(added));
                                new_cells.resize(nc + added, empty.clone());
                                self.vars.insert(next_idx, (String::new(), new_cells));
                                self.sub_rtitles.insert(next_idx, sub_rt);
                                self.var_has_sub_slot.insert(next_idx, row_has_sub);
                                self.var_is_cons.insert(next_idx, false);
                                if next_idx <= ins_pos {
                                    ins_pos += 1;
                                }
                                blank_anchor = BaseBlankAnchor::Matched {
                                    next_idx: next_idx + 1,
                                    on_sub_slot: false,
                                };
                            }
                        }
                        BaseBlankAnchor::CrossedNextBlock => {
                            carried_next_blanks.push((cells, sub_rt, row_has_sub));
                        }
                        BaseBlankAnchor::Unmatched => {
                            let mut new_cells = vec![empty.clone(); nc];
                            new_cells.extend(cells.into_iter().take(added));
                            new_cells.resize(nc + added, empty.clone());
                            self.vars.insert(ins_pos, (name, new_cells));
                            self.sub_rtitles.insert(ins_pos, sub_rt);
                            self.var_has_sub_slot.insert(ins_pos, row_has_sub);
                            self.var_is_cons.insert(ins_pos, false);
                            ins_pos += 1;
                        }
                    }
                    continue;
                }
                let found_idx = if is_cons_footer {
                    if base_before_cons {
                        self.vars
                            .iter()
                            .enumerate()
                            .rposition(|(i, (n, _))| self.var_is_cons[i] && *n == name)
                    } else {
                        None
                    }
                } else {
                    self.vars
                        .iter()
                        .enumerate()
                        .position(|(i, (n, _))| !self.var_is_cons[i] && *n == name)
                };
                if let Some(idx) = found_idx {
                    let has_sub_slot = self.var_has_sub_slot[idx];
                    let next_idx = idx + 1;
                    let next_is_blank = self.vars.get(next_idx).is_some_and(|(n, _)| n.is_empty());
                    let cross_blank = next_idx == self.vars.len() && can_cross_to_first_app;
                    if row_has_sub && !has_sub_slot && (next_is_blank || cross_blank) {
                        let sub_cells: Vec<(String, String)> = cells
                            .into_iter()
                            .take(added)
                            .enumerate()
                            .map(|(k, (main, sub))| {
                                self.vars[idx].1[nc + k] = (main, String::new());
                                (sub, String::new())
                            })
                            .collect();
                        if next_is_blank {
                            for (k, cell) in sub_cells.into_iter().enumerate() {
                                self.vars[next_idx].1[nc + k] = cell;
                            }
                            blank_anchor = BaseBlankAnchor::Matched {
                                next_idx: next_idx + 1,
                                on_sub_slot: false,
                            };
                        } else {
                            carried_next_blanks.push((sub_cells, sub_rt, false));
                            blank_anchor = BaseBlankAnchor::CrossedNextBlock;
                        }
                    } else {
                        for (k, cell) in cells.into_iter().take(added).enumerate() {
                            self.vars[idx].1[nc + k] = cell;
                        }
                        if row_has_sub {
                            self.var_has_sub_slot[idx] = true;
                        }
                        blank_anchor = BaseBlankAnchor::Matched {
                            next_idx,
                            on_sub_slot: !is_cons_footer && other.single_stat && has_sub_slot,
                        };
                    }
                } else {
                    let mut new_cells = vec![empty.clone(); nc];
                    new_cells.extend(cells.into_iter().take(added));
                    new_cells.resize(nc + added, empty.clone());
                    if is_cons_footer {
                        self.vars.push((name, new_cells));
                        self.sub_rtitles.push(sub_rt);
                        self.var_has_sub_slot.push(row_has_sub);
                        self.var_is_cons.push(true);
                    } else {
                        self.vars.insert(ins_pos, (name, new_cells));
                        self.sub_rtitles.insert(ins_pos, sub_rt);
                        self.var_has_sub_slot.insert(ins_pos, row_has_sub);
                        self.var_is_cons.insert(ins_pos, row_is_cons);
                        ins_pos += 1;
                    }
                    blank_anchor = BaseBlankAnchor::Unmatched;
                }
            }
            if !carried_next_blanks.is_empty()
                && let Some(first_oa) = other.appended.first_mut()
            {
                if first_oa.sub_rtitles.len() < first_oa.vars.len() {
                    first_oa
                        .sub_rtitles
                        .resize(first_oa.vars.len(), String::new());
                }
                let first_oa_default_sub = !first_oa.single_stat && !first_oa.side;
                if first_oa.var_has_sub_slot.len() < first_oa.vars.len() {
                    first_oa
                        .var_has_sub_slot
                        .resize(first_oa.vars.len(), first_oa_default_sub);
                }
                if first_oa.var_is_cons.len() < first_oa.vars.len() {
                    first_oa.var_is_cons.resize(first_oa.vars.len(), false);
                }
                for (cells, sub_rt, row_has_sub) in carried_next_blanks.into_iter().rev() {
                    first_oa.vars.insert(0, (String::new(), cells));
                    first_oa.sub_rtitles.insert(0, sub_rt);
                    first_oa.var_has_sub_slot.insert(0, row_has_sub);
                    first_oa.var_is_cons.insert(0, false);
                }
            }
            if self.merge_marker.is_none()
                && let Some((_, bc)) = other.merge_marker
            {
                self.merge_marker = Some((0, bc));
            } else if let Some((0, false)) = self.merge_marker
                && other_has_cons_footer
            {
                self.merge_marker = Some((0, true));
            }
        } else {
            // Unified titled merge:
            // - Closed (`Some((m, before_cons))`): search titled blocks `0..=m`, insert unmatched
            //   rows and merge footers into block `m` (before its trailing `_cons` iff
            //   `before_cons`, else at the end of block `m`'s body rows).
            // - Open (`None`): search all titled blocks `0..=self.appended.len()`, append
            //   unmatched rows and footers at the end, and adopt `other.merge_marker` at the
            //   block where `other`'s main rows/footers landed.
            let (search_end, marker_block, marker_before_cons) = match self.merge_marker {
                Some((m, bc)) => {
                    let m = m.min(self.appended.len());
                    (m, Some(m), bc)
                }
                None => (self.appended.len(), None, false),
            };
            for app in &mut self.appended[..search_end] {
                for (_, cells) in &mut app.vars {
                    if cells.len() < nc + added {
                        cells.resize(nc + added, empty.clone());
                    }
                }
            }
            #[derive(Clone, Copy)]
            enum BlankAnchor {
                /// Leading blank rows before any non-empty title in `other.vars`; only anchor into
                /// the leading blank prefix of base block 0 (`self.vars[0..]`).
                Leading(usize),
                /// Blank sub-rows following a matched non-empty title in base block 0 (`None`) or
                /// appended block `Some(app_idx)`.
                Matched {
                    block: Option<usize>,
                    next_idx: usize,
                    on_sub_slot: bool,
                },
                /// Blanks after an unmatched row (or a leading blank that did not match base row
                /// 0) stay attached to `unmatched`.
                Unmatched,
            }
            let mut blank_anchor = BlankAnchor::Leading(0);
            let mut unmatched = Vec::new();
            for ((((name, cells), sub_rt), row_has_sub), row_is_cons) in other
                .vars
                .into_iter()
                .zip(other_subs.into_iter())
                .zip(other_has_subs.into_iter())
                .zip(other_is_cons.into_iter())
            {
                let is_cons_footer = other_has_cons_footer && row_is_cons;
                if is_cons_footer {
                    let matched = if let Some(m) = marker_block
                        && marker_before_cons
                    {
                        let (target_vars, target_has_subs, target_is_cons) = if m == 0 {
                            (
                                &mut self.vars,
                                &mut self.var_has_sub_slot,
                                &mut self.var_is_cons,
                            )
                        } else {
                            let b = &mut self.appended[m - 1];
                            (&mut b.vars, &mut b.var_has_sub_slot, &mut b.var_is_cons)
                        };
                        if let Some(idx) = target_vars
                            .iter()
                            .enumerate()
                            .rposition(|(i, (n, _))| target_is_cons[i] && *n == name)
                        {
                            let has_sub_slot = target_has_subs.get(idx).copied().unwrap_or(false);
                            if target_vars[idx].1.len() < nc + added {
                                target_vars[idx].1.resize(nc + added, empty.clone());
                            }
                            let s_idx = idx + 1;
                            let next_is_blank =
                                target_vars.get(s_idx).is_some_and(|(n, _)| n.is_empty());
                            let next_idx = if row_has_sub && !has_sub_slot && next_is_blank {
                                let sub_cells: Vec<(String, String)> = cells
                                    .iter()
                                    .take(added)
                                    .enumerate()
                                    .map(|(k, (main, sub))| {
                                        target_vars[idx].1[nc + k] = (main.clone(), String::new());
                                        (sub.clone(), String::new())
                                    })
                                    .collect();
                                if target_vars[s_idx].1.len() < nc + added {
                                    target_vars[s_idx].1.resize(nc + added, empty.clone());
                                }
                                for (k, cell) in sub_cells.into_iter().enumerate() {
                                    target_vars[s_idx].1[nc + k] = cell;
                                }
                                s_idx + 1
                            } else {
                                for (k, cell) in cells.iter().take(added).enumerate() {
                                    target_vars[idx].1[nc + k] = cell.clone();
                                }
                                if row_has_sub && let Some(slot) = target_has_subs.get_mut(idx) {
                                    *slot = true;
                                }
                                idx + 1
                            };
                            if m > 0 {
                                self.appended[m - 1].single_stat =
                                    self.appended[m - 1].single_stat && other.single_stat;
                            } else {
                                touched_base = true;
                            }
                            blank_anchor = BlankAnchor::Matched {
                                block: if m == 0 { None } else { Some(m - 1) },
                                next_idx,
                                on_sub_slot: false,
                            };
                            true
                        } else {
                            false
                        }
                    } else {
                        false
                    };
                    if !matched {
                        let mut new_cells = vec![empty.clone(); nc];
                        new_cells.extend(cells.into_iter().take(added));
                        new_cells.resize(nc + added, empty.clone());
                        unmatched.push((name, new_cells, sub_rt, row_has_sub, true));
                        blank_anchor = BlankAnchor::Unmatched;
                    }
                    continue;
                }
                if name.is_empty() {
                    match blank_anchor {
                        BlankAnchor::Leading(idx) => {
                            let is_blank_slot = self
                                .vars
                                .get(idx)
                                .is_some_and(|(n, _)| !self.has_row_titles || n.is_empty());
                            if is_blank_slot {
                                touched_base = true;
                                for (k, cell) in cells.into_iter().take(added).enumerate() {
                                    self.vars[idx].1[nc + k] = cell;
                                }
                                self.var_has_sub_slot[idx] =
                                    self.var_has_sub_slot[idx] || row_has_sub;
                                blank_anchor = BlankAnchor::Leading(idx + 1);
                            } else if idx > 0 {
                                touched_base = true;
                                let mut new_cells = vec![empty.clone(); nc];
                                new_cells.extend(cells.into_iter().take(added));
                                new_cells.resize(nc + added, empty.clone());
                                if self.sub_rtitles.len() < self.vars.len() {
                                    self.sub_rtitles.resize(self.vars.len(), String::new());
                                }
                                self.vars.insert(idx, (String::new(), new_cells));
                                self.sub_rtitles.insert(idx, sub_rt);
                                self.var_has_sub_slot.insert(idx, row_has_sub);
                                self.var_is_cons.insert(idx, false);
                                blank_anchor = BlankAnchor::Leading(idx + 1);
                            } else {
                                let mut new_cells = vec![empty.clone(); nc];
                                new_cells.extend(cells.into_iter().take(added));
                                new_cells.resize(nc + added, empty.clone());
                                unmatched.push((name, new_cells, sub_rt, row_has_sub, false));
                                blank_anchor = BlankAnchor::Unmatched;
                            }
                        }
                        BlankAnchor::Matched {
                            block,
                            next_idx,
                            on_sub_slot,
                        } => {
                            if on_sub_slot {
                                let target_vars = match block {
                                    None => {
                                        touched_base = true;
                                        &mut self.vars
                                    }
                                    Some(app_idx) => {
                                        let app = &mut self.appended[app_idx];
                                        app.single_stat = app.single_stat && other.single_stat;
                                        &mut app.vars
                                    }
                                };
                                let matched_idx = next_idx - 1;
                                if target_vars[matched_idx].1.len() < nc + added {
                                    target_vars[matched_idx].1.resize(nc + added, empty.clone());
                                }
                                for (k, cell) in cells.into_iter().take(added).enumerate() {
                                    target_vars[matched_idx].1[nc + k].1 = cell.0;
                                }
                                blank_anchor = BlankAnchor::Matched {
                                    block,
                                    next_idx,
                                    on_sub_slot: false,
                                };
                            } else {
                                let (cur_len, cur_slot_is_blank, cur_no_footer) = match block {
                                    None => (
                                        self.vars.len(),
                                        self.vars.get(next_idx).is_some_and(|(n, _)| {
                                            !self.has_row_titles || n.is_empty()
                                        }),
                                        self.stats.is_empty() && self.extra_rows.is_empty(),
                                    ),
                                    Some(app_idx) => {
                                        let app = &self.appended[app_idx];
                                        (
                                            app.vars.len(),
                                            app.vars.get(next_idx).is_some_and(|(n, _)| {
                                                !app.has_row_titles || n.is_empty()
                                            }),
                                            app.stats.is_empty() && app.extra_rows.is_empty(),
                                        )
                                    }
                                };
                                let next_app = match block {
                                    None => 0,
                                    Some(i) => i + 1,
                                };
                                let can_cross = next_idx == cur_len
                                    && cur_no_footer
                                    && next_app < search_end
                                    && self.appended[next_app].vars.first().is_some_and(
                                        |(n, _)| {
                                            !self.appended[next_app].has_row_titles || n.is_empty()
                                        },
                                    );
                                if cur_slot_is_blank {
                                    let (target_vars, target_has_subs) = match block {
                                        None => {
                                            touched_base = true;
                                            (&mut self.vars, &mut self.var_has_sub_slot)
                                        }
                                        Some(app_idx) => {
                                            let app = &mut self.appended[app_idx];
                                            app.single_stat = app.single_stat && other.single_stat;
                                            (&mut app.vars, &mut app.var_has_sub_slot)
                                        }
                                    };
                                    if target_vars[next_idx].1.len() < nc + added {
                                        target_vars[next_idx].1.resize(nc + added, empty.clone());
                                    }
                                    for (k, cell) in cells.into_iter().take(added).enumerate() {
                                        target_vars[next_idx].1[nc + k] = cell;
                                    }
                                    if let Some(slot) = target_has_subs.get_mut(next_idx) {
                                        *slot = *slot || row_has_sub;
                                    }
                                    blank_anchor = BlankAnchor::Matched {
                                        block,
                                        next_idx: next_idx + 1,
                                        on_sub_slot: false,
                                    };
                                } else if can_cross {
                                    let app = &mut self.appended[next_app];
                                    if app.vars[0].1.len() < nc + added {
                                        app.vars[0].1.resize(nc + added, empty.clone());
                                    }
                                    for (k, cell) in cells.into_iter().take(added).enumerate() {
                                        app.vars[0].1[nc + k] = cell;
                                    }
                                    if let Some(slot) = app.var_has_sub_slot.get_mut(0) {
                                        *slot = *slot || row_has_sub;
                                    }
                                    app.single_stat = app.single_stat && other.single_stat;
                                    blank_anchor = BlankAnchor::Matched {
                                        block: Some(next_app),
                                        next_idx: 1,
                                        on_sub_slot: false,
                                    };
                                } else {
                                    let (target_vars, target_subs, target_has_subs, target_is_cons) =
                                        match block {
                                            None => {
                                                touched_base = true;
                                                (
                                                    &mut self.vars,
                                                    &mut self.sub_rtitles,
                                                    &mut self.var_has_sub_slot,
                                                    &mut self.var_is_cons,
                                                )
                                            }
                                            Some(app_idx) => {
                                                let app = &mut self.appended[app_idx];
                                                app.single_stat =
                                                    app.single_stat && other.single_stat;
                                                (
                                                    &mut app.vars,
                                                    &mut app.sub_rtitles,
                                                    &mut app.var_has_sub_slot,
                                                    &mut app.var_is_cons,
                                                )
                                            }
                                        };
                                    let mut new_cells = vec![empty.clone(); nc];
                                    new_cells.extend(cells.into_iter().take(added));
                                    new_cells.resize(nc + added, empty.clone());
                                    if target_subs.len() < target_vars.len() {
                                        target_subs.resize(target_vars.len(), String::new());
                                    }
                                    target_vars.insert(next_idx, (String::new(), new_cells));
                                    target_subs.insert(next_idx, sub_rt);
                                    target_has_subs.insert(next_idx, row_has_sub);
                                    target_is_cons.insert(next_idx, false);
                                    blank_anchor = BlankAnchor::Matched {
                                        block,
                                        next_idx: next_idx + 1,
                                        on_sub_slot: false,
                                    };
                                }
                            }
                        }
                        BlankAnchor::Unmatched => {
                            let mut new_cells = vec![empty.clone(); nc];
                            new_cells.extend(cells.into_iter().take(added));
                            new_cells.resize(nc + added, empty.clone());
                            unmatched.push((name, new_cells, sub_rt, row_has_sub, false));
                        }
                    }
                    continue;
                }
                if self.has_row_titles
                    && let Some(idx) = self
                        .vars
                        .iter()
                        .enumerate()
                        .position(|(i, (n, _))| !self.var_is_cons[i] && *n == name)
                {
                    touched_base = true;
                    let has_sub_slot = self.var_has_sub_slot[idx];
                    let s_idx = idx + 1;
                    let next_is_blank = self.vars.get(s_idx).is_some_and(|(n, _)| n.is_empty());
                    let can_cross = s_idx == self.vars.len()
                        && self.stats.is_empty()
                        && self.extra_rows.is_empty()
                        && 0 < search_end
                        && self.appended[0]
                            .vars
                            .first()
                            .is_some_and(|(n, _)| !self.appended[0].has_row_titles || n.is_empty());
                    if row_has_sub && !has_sub_slot && (next_is_blank || can_cross) {
                        let sub_cells: Vec<(String, String)> = cells
                            .into_iter()
                            .take(added)
                            .enumerate()
                            .map(|(k, (main, sub))| {
                                self.vars[idx].1[nc + k] = (main, String::new());
                                (sub, String::new())
                            })
                            .collect();
                        if next_is_blank {
                            for (k, cell) in sub_cells.into_iter().enumerate() {
                                self.vars[s_idx].1[nc + k] = cell;
                            }
                            blank_anchor = BlankAnchor::Matched {
                                block: None,
                                next_idx: s_idx + 1,
                                on_sub_slot: false,
                            };
                        } else {
                            let app = &mut self.appended[0];
                            if app.vars[0].1.len() < nc + added {
                                app.vars[0].1.resize(nc + added, empty.clone());
                            }
                            for (k, cell) in sub_cells.into_iter().enumerate() {
                                app.vars[0].1[nc + k] = cell;
                            }
                            app.single_stat = app.single_stat && other.single_stat;
                            blank_anchor = BlankAnchor::Matched {
                                block: Some(0),
                                next_idx: 1,
                                on_sub_slot: false,
                            };
                        }
                    } else {
                        for (k, cell) in cells.into_iter().take(added).enumerate() {
                            self.vars[idx].1[nc + k] = cell;
                        }
                        if row_has_sub {
                            self.var_has_sub_slot[idx] = true;
                        }
                        blank_anchor = BlankAnchor::Matched {
                            block: None,
                            next_idx: s_idx,
                            on_sub_slot: other.single_stat && has_sub_slot,
                        };
                    }
                } else if let Some((app_idx, existing)) = self.appended[..search_end]
                    .iter()
                    .enumerate()
                    .filter(|(_, b)| b.has_row_titles)
                    .find_map(|(bi, b)| {
                        b.vars
                            .iter()
                            .enumerate()
                            .position(|(i, (n, _))| !b.var_is_cons[i] && *n == name)
                            .map(|idx| (bi, idx))
                    })
                {
                    let has_sub_slot = self.appended[app_idx].var_has_sub_slot[existing];
                    let s_idx = existing + 1;
                    let next_app = app_idx + 1;
                    let slot_is_blank =
                        self.appended[app_idx]
                            .vars
                            .get(s_idx)
                            .is_some_and(|(n, _)| {
                                !self.appended[app_idx].has_row_titles || n.is_empty()
                            });
                    let can_cross = s_idx == self.appended[app_idx].vars.len()
                        && self.appended[app_idx].stats.is_empty()
                        && self.appended[app_idx].extra_rows.is_empty()
                        && next_app < search_end
                        && self.appended[next_app].vars.first().is_some_and(|(n, _)| {
                            !self.appended[next_app].has_row_titles || n.is_empty()
                        });
                    if row_has_sub && !has_sub_slot && (slot_is_blank || can_cross) {
                        let sub_cells: Vec<(String, String)> = {
                            let app = &mut self.appended[app_idx];
                            if app.vars[existing].1.len() < nc + added {
                                app.vars[existing].1.resize(nc + added, empty.clone());
                            }
                            app.single_stat = app.single_stat && other.single_stat;
                            cells
                                .into_iter()
                                .take(added)
                                .enumerate()
                                .map(|(k, (main, sub))| {
                                    app.vars[existing].1[nc + k] = (main, String::new());
                                    (sub, String::new())
                                })
                                .collect()
                        };
                        if slot_is_blank {
                            let app = &mut self.appended[app_idx];
                            if app.vars[s_idx].1.len() < nc + added {
                                app.vars[s_idx].1.resize(nc + added, empty.clone());
                            }
                            for (k, cell) in sub_cells.into_iter().enumerate() {
                                app.vars[s_idx].1[nc + k] = cell;
                            }
                            blank_anchor = BlankAnchor::Matched {
                                block: Some(app_idx),
                                next_idx: s_idx + 1,
                                on_sub_slot: false,
                            };
                        } else {
                            let next_b = &mut self.appended[next_app];
                            if next_b.vars[0].1.len() < nc + added {
                                next_b.vars[0].1.resize(nc + added, empty.clone());
                            }
                            for (k, cell) in sub_cells.into_iter().enumerate() {
                                next_b.vars[0].1[nc + k] = cell;
                            }
                            next_b.single_stat = next_b.single_stat && other.single_stat;
                            blank_anchor = BlankAnchor::Matched {
                                block: Some(next_app),
                                next_idx: 1,
                                on_sub_slot: false,
                            };
                        }
                    } else {
                        let app = &mut self.appended[app_idx];
                        if app.vars[existing].1.len() < nc + added {
                            app.vars[existing].1.resize(nc + added, empty.clone());
                        }
                        for (k, cell) in cells.into_iter().take(added).enumerate() {
                            app.vars[existing].1[nc + k] = cell;
                        }
                        if row_has_sub {
                            app.var_has_sub_slot[existing] = true;
                        }
                        app.single_stat = app.single_stat && other.single_stat;
                        blank_anchor = BlankAnchor::Matched {
                            block: Some(app_idx),
                            next_idx: s_idx,
                            on_sub_slot: other.single_stat && has_sub_slot,
                        };
                    }
                } else {
                    let mut new_cells = vec![empty.clone(); nc];
                    new_cells.extend(cells.into_iter().take(added));
                    new_cells.resize(nc + added, empty.clone());
                    unmatched.push((name, new_cells, sub_rt, row_has_sub, row_is_cons));
                    blank_anchor = BlankAnchor::Unmatched;
                }
            }
            if let Some(m) = marker_block {
                let mut dest_m = m;
                if !unmatched.is_empty() {
                    let insert_fresh_block = m > 0
                        && !marker_before_cons
                        && self.appended[m - 1].stats.is_empty()
                        && self.appended[m - 1].extra_rows.is_empty()
                        && (!self.appended[m - 1].has_row_titles
                            || self.appended[m - 1].single_stat != other.single_stat);
                    if insert_fresh_block {
                        let mut new_vars = Vec::with_capacity(unmatched.len());
                        let mut new_subs = Vec::with_capacity(unmatched.len());
                        let mut new_has_subs = Vec::with_capacity(unmatched.len());
                        let mut new_is_cons = Vec::with_capacity(unmatched.len());
                        for (name, new_cells, sub_rt, row_has_sub, row_is_cons) in unmatched {
                            new_vars.push((name, new_cells));
                            new_subs.push(sub_rt);
                            new_has_subs.push(row_has_sub);
                            new_is_cons.push(row_is_cons);
                        }
                        self.appended.insert(
                            m,
                            OutregTable {
                                vars: new_vars,
                                sub_rtitles: new_subs,
                                var_has_sub_slot: new_has_subs,
                                var_is_cons: new_is_cons,
                                side: other.side,
                                single_stat: other.single_stat,
                                base_styled: other.base_styled,
                                has_row_titles: other.has_row_titles,
                                rtitle_cols: other.rtitle_cols,
                                from_frmttable: other.from_frmttable,
                                ..Default::default()
                            },
                        );
                        dest_m = m + 1;
                        self.merge_marker = Some((dest_m, other_has_cons_footer));
                    } else {
                        let (
                            target_has_rt,
                            target_vars,
                            target_subs,
                            target_has_subs,
                            target_is_cons,
                        ) = if m == 0 {
                            touched_base = true;
                            (
                                &mut self.has_row_titles,
                                &mut self.vars,
                                &mut self.sub_rtitles,
                                &mut self.var_has_sub_slot,
                                &mut self.var_is_cons,
                            )
                        } else {
                            let b = &mut self.appended[m - 1];
                            b.single_stat = b.single_stat && other.single_stat;
                            (
                                &mut b.has_row_titles,
                                &mut b.vars,
                                &mut b.sub_rtitles,
                                &mut b.var_has_sub_slot,
                                &mut b.var_is_cons,
                            )
                        };
                        if target_subs.len() < target_vars.len() {
                            target_subs.resize(target_vars.len(), String::new());
                        }
                        if !*target_has_rt {
                            // Keep pre-existing untitled rows blank while exposing titles on
                            // newly inserted titled rows.
                            for (n, _) in target_vars.iter_mut() {
                                n.clear();
                            }
                            for s in target_subs.iter_mut() {
                                s.clear();
                            }
                            *target_has_rt = true;
                        }
                        let mut ins_pos = if marker_before_cons {
                            cons_insert_pos(target_is_cons)
                        } else {
                            target_vars.len()
                        };
                        for (name, new_cells, sub_rt, row_has_sub, row_is_cons) in unmatched {
                            if other_has_cons_footer && row_is_cons {
                                target_vars.push((name, new_cells));
                                target_subs.push(sub_rt);
                                target_has_subs.push(row_has_sub);
                                target_is_cons.push(true);
                            } else {
                                target_vars.insert(ins_pos, (name, new_cells));
                                target_subs.insert(ins_pos, sub_rt);
                                target_has_subs.insert(ins_pos, row_has_sub);
                                target_is_cons.insert(ins_pos, row_is_cons);
                                ins_pos += 1;
                            }
                        }
                    }
                }
                if dest_m > 0 && (!other.stats.is_empty() || !other.extra_rows.is_empty()) {
                    consumed_other_footers = true;
                    let b = &mut self.appended[dest_m - 1];
                    merge_footers_into(
                        &mut b.extra_rows_untitled,
                        &mut b.stats,
                        &mut b.extra_rows,
                        std::mem::take(&mut other.stats),
                        std::mem::take(&mut other.extra_rows),
                    );
                }
                if !marker_before_cons && other_has_cons_footer {
                    self.merge_marker = Some((dest_m, true));
                }
            } else if self.appended.is_empty() {
                if !unmatched.is_empty() {
                    touched_base = true;
                }
                for (name, new_cells, sub_rt, row_has_sub, row_is_cons) in unmatched {
                    self.vars.push((name, new_cells));
                    self.sub_rtitles.push(sub_rt);
                    self.var_has_sub_slot.push(row_has_sub);
                    self.var_is_cons.push(row_is_cons);
                }
                if let Some((_, bc)) = other.merge_marker {
                    self.merge_marker = Some((0, bc));
                }
            } else {
                if !unmatched.is_empty() {
                    let append_into_last = !other_has_appended
                        && other.from_frmttable
                        && self.appended.last().is_some_and(|la| {
                            la.from_frmttable
                                && la.has_row_titles
                                && la.single_stat == other.single_stat
                        });
                    if append_into_last && let Some(last_app) = self.appended.last_mut() {
                        if last_app.sub_rtitles.len() < last_app.vars.len() {
                            last_app
                                .sub_rtitles
                                .resize(last_app.vars.len(), String::new());
                        }
                        for (name, new_cells, sub_rt, row_has_sub, row_is_cons) in unmatched {
                            last_app.vars.push((name, new_cells));
                            last_app.sub_rtitles.push(sub_rt);
                            last_app.var_has_sub_slot.push(row_has_sub);
                            last_app.var_is_cons.push(row_is_cons);
                        }
                        last_app.single_stat = last_app.single_stat && other.single_stat;
                    } else {
                        let mut new_vars = Vec::with_capacity(unmatched.len());
                        let mut new_subs = Vec::with_capacity(unmatched.len());
                        let mut new_has_subs = Vec::with_capacity(unmatched.len());
                        let mut new_is_cons = Vec::with_capacity(unmatched.len());
                        for (name, new_cells, sub_rt, row_has_sub, row_is_cons) in unmatched {
                            new_vars.push((name, new_cells));
                            new_subs.push(sub_rt);
                            new_has_subs.push(row_has_sub);
                            new_is_cons.push(row_is_cons);
                        }
                        self.appended.push(OutregTable {
                            vars: new_vars,
                            sub_rtitles: new_subs,
                            var_has_sub_slot: new_has_subs,
                            var_is_cons: new_is_cons,
                            side: other.side,
                            single_stat: other.single_stat,
                            base_styled: other.base_styled,
                            has_row_titles: other.has_row_titles,
                            rtitle_cols: other.rtitle_cols,
                            from_frmttable: other.from_frmttable,
                            ..Default::default()
                        });
                    }
                }
                let target_m = self.appended.len();
                if (!other.stats.is_empty() || !other.extra_rows.is_empty())
                    && let Some(last_app) = self.appended.last_mut()
                {
                    consumed_other_footers = true;
                    merge_footers_into(
                        &mut last_app.extra_rows_untitled,
                        &mut last_app.stats,
                        &mut last_app.extra_rows,
                        std::mem::take(&mut other.stats),
                        std::mem::take(&mut other.extra_rows),
                    );
                }
                if let Some((_, bc)) = other.merge_marker {
                    self.merge_marker = Some((target_m, bc));
                }
                if other_has_appended {
                    consumed_other_appended = true;
                    for mut oa in std::mem::take(&mut other.appended) {
                        for (_, cells) in &mut oa.vars {
                            let mut shifted = vec![empty.clone(); nc];
                            shifted.extend(cells.iter().take(added).cloned());
                            shifted.resize(nc + added, empty.clone());
                            *cells = shifted;
                        }
                        for (_, _, cells) in &mut oa.stats {
                            let mut shifted = vec![String::new(); nc];
                            shifted.extend(cells.iter().take(added).cloned());
                            shifted.resize(nc + added, String::new());
                            *cells = shifted;
                        }
                        for (c0, cells) in &mut oa.extra_rows {
                            if !oa.extra_rows_untitled {
                                let mut shifted = vec![String::new(); nc];
                                shifted.extend(cells.iter().take(added).cloned());
                                shifted.resize(nc + added, String::new());
                                *cells = shifted;
                            } else {
                                let mut row = vec![String::new(); nc];
                                row.push(std::mem::take(c0));
                                row.extend(cells.iter().cloned());
                                row.truncate(nc + added);
                                row.resize(nc + added, String::new());
                                *c0 = row.first().cloned().unwrap_or_default();
                                *cells = if row.len() > 1 {
                                    row[1..].to_vec()
                                } else {
                                    Vec::new()
                                };
                            }
                        }
                        self.appended.push(oa);
                    }
                }
            }
        }
        if !consumed_other_footers {
            merge_footers_into(
                &mut self.extra_rows_untitled,
                &mut self.stats,
                &mut self.extra_rows,
                other.stats,
                other.extra_rows,
            );
        } else {
            for (_, _, cells) in &mut self.stats {
                cells.resize(nc + added, String::new());
            }
            let extra_w = if self.extra_rows_untitled {
                (nc + added).saturating_sub(1)
            } else {
                nc + added
            };
            for (_, cells) in &mut self.extra_rows {
                cells.resize(extra_w, String::new());
            }
        }
        if !consumed_other_appended && !other.appended.is_empty() {
            if self.appended.len() == other.appended.len() {
                for (sa, oa) in self.appended.iter_mut().zip(other.appended.into_iter()) {
                    sa.merge(oa, false);
                }
            } else {
                self.appended.extend(other.appended);
            }
        }
        self.side = self.side || other.side;
        if touched_base {
            self.single_stat = self.single_stat && other.single_stat;
        }
        self.plain = other.plain;
        self.nocenter = other.nocenter;
        self.rtitle_cols = self.rtitle_cols.max(other.rtitle_cols);
        if other.coljust.is_some() {
            self.coljust = other.coljust;
        }
        // Black-box Stata 19.5 (`outreg`/`frmttable` merge):
        // - Fresh-call `merge`: replace the notes block iff `note(...)` was specified.
        // - Stored-table `replay(p) merge(q)`: replace iff `q` has a legend or a `note(...)`.
        let replace_notes = if stored_merge {
            !other.legend.is_empty() || other.note.is_some()
        } else {
            other.note.is_some()
        };
        if replace_notes {
            self.legend = other.legend;
            self.note = other.note;
            self.nolegend = other.nolegend;
        }
        if other.title.is_some() {
            self.title = other.title;
        }
    }

    fn append_vertical(&mut self, mut other: OutregTable) {
        self.rtitle_cols = self.rtitle_cols.max(other.rtitle_cols);
        self.plain = other.plain;
        self.nocenter = other.nocenter;
        // Black-box Stata 19.5 (`outreg`/`frmttable` append): replace the notes block iff the
        // appended call has a non-empty legend or specifies `note(...)` (including `note("")`).
        if !other.legend.is_empty() || other.note.is_some() {
            self.legend = std::mem::take(&mut other.legend);
            self.note = other.note.take();
            self.nolegend = other.nolegend;
        }
        let nested = std::mem::take(&mut other.appended);
        self.appended.push(other);
        for sub in nested {
            self.append_vertical(sub);
        }
    }

    fn apply_rtitles(&mut self, rt: &[String]) {
        let cols = rt
            .iter()
            .map(|s| s.split('\x1f').count())
            .max()
            .unwrap_or(1);
        self.has_row_titles = true;
        self.rtitle_cols = self.rtitle_cols.max(cols);
        let stride = if !self.single_stat && !self.side && rt.len() >= self.vars.len() * 2 {
            2
        } else {
            1
        };
        self.sub_rtitles.resize(self.vars.len(), String::new());
        let mut used = 0usize;
        for (i, (name, _)) in self.vars.iter_mut().enumerate() {
            let idx = i * stride;
            if let Some(lbl) = rt.get(idx) {
                *name = lbl.clone();
                if stride == 2 {
                    self.sub_rtitles[i] = rt.get(idx + 1).cloned().unwrap_or_default();
                }
                used = idx + stride;
            }
        }
        for sub in &mut self.appended {
            let s_stride = if !sub.single_stat && !sub.side && rt.len() >= used + sub.vars.len() * 2
            {
                2
            } else {
                1
            };
            sub.sub_rtitles.resize(sub.vars.len(), String::new());
            for (i, (name, _)) in sub.vars.iter_mut().enumerate() {
                if let Some(lbl) = rt.get(used) {
                    *name = lbl.clone();
                    if s_stride == 2 {
                        sub.sub_rtitles[i] = rt.get(used + 1).cloned().unwrap_or_default();
                    }
                    used += s_stride;
                }
            }
        }
    }

    fn legend_tex(&self) -> String {
        self.legend
            .iter()
            .map(|(s, p)| {
                let text = crate::session::format_macro_number(*p);
                let digits = text.trim_start_matches('0');
                format!("{s} $p<0${digits}")
            })
            .collect::<Vec<_>>()
            .join("; ")
    }

    fn to_tex(
        &self,
        fragment: bool,
        drop_empty_subs: bool,
        landscape: bool,
        bf: &TexBaseFont,
    ) -> String {
        let plain = self.plain;
        let base_styled = self.base_styled;
        let wrap_center = !self.nocenter;
        let show_rtitles = self.has_row_titles
            || !self.stats.is_empty()
            || self
                .appended
                .iter()
                .any(|b| b.has_row_titles || !b.stats.is_empty());
        let rt_cols = if show_rtitles {
            self.rtitle_cols.max(1)
        } else {
            0
        };
        let max_untitled_extra = std::iter::once(self)
            .chain(self.appended.iter())
            .filter(|b| b.extra_rows_untitled)
            .flat_map(|b| b.extra_rows.iter())
            .map(|(_, c)| 1 + c.len())
            .max()
            .unwrap_or(0);
        let nc = self.n_cols().max(max_untitled_extra);
        let fmt_rtitle = |raw: &str| -> String {
            let mut parts: Vec<String> = raw.split('\x1f').map(tex_escape).collect();
            parts.resize(rt_cols, String::new());
            parts.join(" & ")
        };
        let empty_rt = if rt_cols > 0 {
            vec![String::new(); rt_cols].join(" & ")
        } else {
            String::new()
        };
        let mut out = String::new();
        if !fragment {
            let doc_opts = if landscape {
                if !bf.doc_opt.is_empty() {
                    format!("{},landscape", bf.doc_opt)
                } else if !bf.body_prefix.is_empty() {
                    ",landscape".to_string()
                } else {
                    "landscape".to_string()
                }
            } else {
                bf.doc_opt.clone()
            };
            if landscape {
                out.push_str(&format!(
                    "\\documentclass[{doc_opts}]{{article}}\\pagestyle{{empty}}\\setlength{{\\pdfpagewidth}}{{11in}}\\setlength{{\\pdfpageheight}}{{8.5in}}\\begin{{document}}"
                ));
            } else {
                out.push_str(&format!(
                    "\\documentclass[{doc_opts}]{{article}}\\pagestyle{{empty}}\\begin{{document}}"
                ));
            }
            out.push_str(&bf.body_prefix);
            out.push('\n');
        }
        if wrap_center {
            out.push_str("\\begin{center}\n");
        }
        if let Some(t) = &self.title {
            if plain {
                out.push_str(&format!("{}\\\\\n", tex_escape(t)));
            } else {
                out.push_str(&format!("{}\\\\\n\\smallskip\n", tex_escape(t)));
            }
        }
        let col_spec = if let Some(cj) = &self.coljust {
            let mut s: String = cj
                .chars()
                .filter(|c| matches!(c, 'l' | 'c' | 'r'))
                .collect();
            let want = nc + rt_cols;
            if s.len() < want {
                s.push_str(&"c".repeat(want - s.len()));
            }
            s
        } else {
            format!("{}{}", "l".repeat(rt_cols), "c".repeat(nc))
        };
        out.push_str(&format!("\\begin{{tabular}}{{{col_spec}}}\n"));
        let has_rt_hdr = rt_cols > 0 && self.rtitle_headers.iter().any(|t| !t.is_empty());
        let has_header =
            (!self.ctitles.is_empty() && self.ctitles.iter().any(|t| !t.is_empty())) || has_rt_hdr;
        if has_header {
            let mut titles: Vec<String> = self.ctitles.iter().map(|t| tex_escape(t)).collect();
            titles.resize(nc, String::new());
            let rt_hdr = if rt_cols > 0 {
                let mut parts: Vec<String> = self
                    .rtitle_headers
                    .iter()
                    .take(rt_cols)
                    .map(|t| tex_escape(t))
                    .collect();
                parts.resize(rt_cols, String::new());
                parts.join(" & ")
            } else {
                String::new()
            };
            if plain {
                if rt_cols > 0 {
                    out.push_str(&format!("\\hline {rt_hdr} & {}\\\\\n", titles.join(" & ")));
                } else {
                    out.push_str(&format!("\\hline {}\\\\\n", titles.join(" & ")));
                }
            } else if rt_cols > 0 {
                out.push_str(&format!(
                    "\\hline \\noalign{{\\smallskip}}{rt_hdr} & {}\\\\\n",
                    titles.join(" & ")
                ));
            } else {
                out.push_str(&format!(
                    "\\hline \\noalign{{\\smallskip}}{}\\\\\n",
                    titles.join(" & ")
                ));
            }
        } else if !plain && self.vars.is_empty() {
            out.push_str("\\hline \\noalign{\\smallskip}\n");
        }
        for (i, (name, cells)) in self.vars.iter().enumerate() {
            let prefix = if plain {
                if i == 0 { "\\hline " } else { "" }
            } else if i == 0 && has_header {
                "\\noalign{\\smallskip}\\hline \\noalign{\\smallskip}"
            } else if i == 0 {
                "\\hline \\noalign{\\smallskip}"
            } else if base_styled {
                "\\noalign{\\smallskip}"
            } else {
                ""
            };
            let mut coefs: Vec<String> = cells.iter().map(|c| c.0.clone()).collect();
            coefs.resize(nc, String::new());
            if rt_cols > 0 {
                let rt = if self.has_row_titles {
                    fmt_rtitle(name)
                } else {
                    empty_rt.clone()
                };
                out.push_str(&format!("{prefix}{rt} & {}\\\\\n", coefs.join(" & ")));
            } else {
                out.push_str(&format!("{prefix}{}\\\\\n", coefs.join(" & ")));
            }
            let row_has_sub_slot = self
                .var_has_sub_slot
                .get(i)
                .copied()
                .unwrap_or(self.base_styled);
            let emit_sub =
                (row_has_sub_slot && !drop_empty_subs) || cells.iter().any(|c| !c.1.is_empty());
            if !emit_sub {
                continue;
            }
            let mut subs: Vec<String> = if plain || !base_styled {
                cells.iter().map(|c| c.1.clone()).collect()
            } else {
                cells
                    .iter()
                    .map(|c| format!("\\begin{{footnotesize}}{}\\end{{footnotesize}}", c.1))
                    .collect()
            };
            let sub_pad = if plain || !base_styled {
                String::new()
            } else {
                "\\begin{footnotesize}\\end{footnotesize}".to_string()
            };
            subs.resize(nc, sub_pad);
            if rt_cols > 0 {
                out.push_str(&format!("{empty_rt} & {}\\\\\n", subs.join(" & ")));
            } else {
                out.push_str(&format!("{}\\\\\n", subs.join(" & ")));
            }
        }
        let fmt_stat_tex_label = |tex: &str, rtf: &str| -> Vec<String> {
            let tex_parts: Vec<&str> = tex.split('\x1f').collect();
            let rtf_parts: Vec<&str> = rtf.split('\x1f').collect();
            let mut lparts: Vec<String> = tex_parts
                .iter()
                .enumerate()
                .map(|(k, tp)| {
                    if plain {
                        let rp = rtf_parts.get(k).copied().unwrap_or("");
                        if rp.contains("super 2") {
                            "R2".to_string()
                        } else if rp == "{\\i N}" {
                            "N".to_string()
                        } else {
                            (*tp).to_string()
                        }
                    } else {
                        (*tp).to_string()
                    }
                })
                .collect();
            lparts.resize(rt_cols.max(1), String::new());
            lparts
        };
        for (i, (tex, rtf, cells)) in self.stats.iter().enumerate() {
            let prefix = if plain || !base_styled || i > 0 {
                ""
            } else {
                "\\noalign{\\smallskip}"
            };
            let mut padded = cells.clone();
            padded.resize(nc, String::new());
            let lparts = fmt_stat_tex_label(tex, rtf);
            out.push_str(&format!(
                "{prefix}{} & {}\\\\\n",
                lparts.join(" & "),
                padded.join(" & ")
            ));
        }
        for (i, (label, cells)) in self.extra_rows.iter().enumerate() {
            let prefix = if !plain && base_styled && self.stats.is_empty() && i == 0 {
                "\\noalign{\\smallskip}"
            } else {
                ""
            };
            if !self.extra_rows_untitled {
                let mut escaped_cells: Vec<String> = cells.iter().map(|c| tex_escape(c)).collect();
                escaped_cells.resize(nc, String::new());
                out.push_str(&format!(
                    "{prefix}{} & {}\\\\\n",
                    fmt_rtitle(label),
                    escaped_cells.join(" & ")
                ));
            } else {
                let mut all_cells = Vec::with_capacity(nc);
                all_cells.push(tex_escape(label));
                all_cells.extend(cells.iter().map(|c| tex_escape(c)));
                all_cells.resize(nc, String::new());
                if rt_cols > 0 {
                    out.push_str(&format!(
                        "{prefix}{empty_rt} & {}\\\\\n",
                        all_cells.join(" & ")
                    ));
                } else {
                    out.push_str(&format!("{prefix}{}\\\\\n", all_cells.join(" & ")));
                }
            }
        }
        for sub in &self.appended {
            for (i, (name, cells)) in sub.vars.iter().enumerate() {
                let mut coefs: Vec<String> = cells.iter().map(|c| c.0.clone()).collect();
                coefs.resize(nc, String::new());
                if rt_cols > 0 {
                    let rt = if sub.has_row_titles {
                        fmt_rtitle(name)
                    } else {
                        empty_rt.clone()
                    };
                    out.push_str(&format!("{rt} & {}\\\\\n", coefs.join(" & ")));
                } else {
                    out.push_str(&format!("{}\\\\\n", coefs.join(" & ")));
                }
                let row_has_sub_slot = sub
                    .var_has_sub_slot
                    .get(i)
                    .copied()
                    .unwrap_or(sub.base_styled);
                let emit_sub =
                    (row_has_sub_slot && !drop_empty_subs) || cells.iter().any(|c| !c.1.is_empty());
                if emit_sub {
                    let mut subs: Vec<String> = if plain || !base_styled {
                        cells.iter().map(|c| c.1.clone()).collect()
                    } else {
                        cells
                            .iter()
                            .map(|c| format!("\\begin{{footnotesize}}{}\\end{{footnotesize}}", c.1))
                            .collect()
                    };
                    let sub_pad = if plain || !base_styled {
                        String::new()
                    } else {
                        "\\begin{footnotesize}\\end{footnotesize}".to_string()
                    };
                    subs.resize(nc, sub_pad);
                    if rt_cols > 0 {
                        out.push_str(&format!("{empty_rt} & {}\\\\\n", subs.join(" & ")));
                    } else {
                        out.push_str(&format!("{}\\\\\n", subs.join(" & ")));
                    }
                }
            }
            for (tex, rtf, cells) in &sub.stats {
                let mut padded = cells.clone();
                padded.resize(nc, String::new());
                let lparts = fmt_stat_tex_label(tex, rtf);
                out.push_str(&format!(
                    "{} & {}\\\\\n",
                    lparts.join(" & "),
                    padded.join(" & ")
                ));
            }
            for (label, cells) in &sub.extra_rows {
                if !sub.extra_rows_untitled {
                    let mut padded: Vec<String> = cells.iter().map(|c| tex_escape(c)).collect();
                    padded.resize(nc, String::new());
                    out.push_str(&format!(
                        "{} & {}\\\\\n",
                        fmt_rtitle(label),
                        padded.join(" & ")
                    ));
                } else {
                    let mut all_cells = Vec::with_capacity(nc);
                    all_cells.push(tex_escape(label));
                    all_cells.extend(cells.iter().map(|c| tex_escape(c)));
                    all_cells.resize(nc, String::new());
                    if rt_cols > 0 {
                        out.push_str(&format!("{empty_rt} & {}\\\\\n", all_cells.join(" & ")));
                    } else {
                        out.push_str(&format!("{}\\\\\n", all_cells.join(" & ")));
                    }
                }
            }
        }
        if plain {
            out.push_str("\\hline\\end{tabular}\\\\\n");
        } else {
            out.push_str("\\noalign{\\smallskip}\\hline\\end{tabular}\\\\\n");
        }
        if !self.legend.is_empty() {
            if plain {
                out.push_str(&format!("\\ {}\\\\\n", self.legend_tex()));
            } else {
                let has_footer_rows = !self.stats.is_empty()
                    || !self.extra_rows.is_empty()
                    || self
                        .appended
                        .iter()
                        .any(|b| !b.stats.is_empty() || !b.extra_rows.is_empty());
                let lead = if has_footer_rows { "\\smallskip" } else { "" };
                out.push_str(&format!(
                    "{lead}\\begin{{footnotesize}}\\ {}\\end{{footnotesize}}\\\\\n",
                    self.legend_tex()
                ));
            }
        }
        if let Some(n) = &self.note {
            if n.is_empty() {
                out.push_str("\\hfil\\\\\n");
            } else if plain {
                out.push_str(&format!("{}\\\\\n", tex_escape(n)));
            } else {
                out.push_str(&format!(
                    "\\begin{{footnotesize}}{}\\end{{footnotesize}}\\\\\n",
                    tex_escape(n)
                ));
            }
        }
        if !plain && !self.nolegend && !self.legend.is_empty() {
            out.push_str("\\smallskip\n");
        }
        if wrap_center {
            out.push_str("\\end{center}\n");
        }
        if !fragment {
            out.push_str("\\end{document}\n");
        }
        out
    }

    fn to_rtf(&self, drop_empty_subs: bool, landscape: bool, bf: &RtfBaseFont) -> String {
        let base_fs = bf.base_fs;
        let eff_pt = base_fs as f64 / 2.0;
        let sp = (eff_pt * 6.6).round() as u32;
        let title_fs = (eff_pt * 2.4).round() as u32;
        let sub_fs = 2 * (eff_pt * 0.85).round() as u32;
        let note_fs = (eff_pt * 1.58).round() as u32;
        let esc = |s: &str| {
            s.replace('\\', "\\\\")
                .replace('{', "\\{")
                .replace('}', "\\}")
        };
        let rtf_label_cell = |s: &str| {
            if !self.plain {
                match s {
                    "N" => return "{\\i N}".to_string(),
                    "R2" => return "{\\i R}{\\super 2}".to_string(),
                    _ => {}
                }
            }
            esc(s)
        };
        let rtf_label = |s: &str| {
            if s.contains('\x1f') {
                s.split('\x1f')
                    .map(rtf_label_cell)
                    .collect::<Vec<_>>()
                    .join("\x1f")
            } else {
                rtf_label_cell(s)
            }
        };
        // Plain-text width of a summary-statistic title (`{\i R}{\super 2}` counts as `R2`).
        let plain_cell = |rtf: &str| match rtf {
            "{\\i R}{\\super 2}" => "R2".to_string(),
            "{\\i N}" => "N".to_string(),
            other => other.to_string(),
        };
        let plain = |rtf: &str| {
            if rtf.contains('\x1f') {
                rtf.split('\x1f')
                    .map(plain_cell)
                    .collect::<Vec<_>>()
                    .join("\x1f")
            } else {
                plain_cell(rtf)
            }
        };
        let max_untitled_extra = std::iter::once(self)
            .chain(self.appended.iter())
            .filter(|b| b.extra_rows_untitled)
            .flat_map(|b| b.extra_rows.iter())
            .map(|(_, c)| 1 + c.len())
            .max()
            .unwrap_or(0);
        let nc = self.n_cols().max(max_untitled_extra);
        let base_has_sub = self.base_styled;
        let show_rt = self.has_row_titles
            || !self.stats.is_empty()
            || self
                .appended
                .iter()
                .any(|b| b.has_row_titles || !b.stats.is_empty());
        let rt_cols = if show_rt { self.rtitle_cols.max(1) } else { 0 };

        let mut flat_rows: Vec<RtfFlatRow> = Vec::new();
        let mut next_styled_slot = 0usize;
        let push_block = |block: &OutregTable,
                          allow_styled: bool,
                          vars_alt_sa: bool,
                          extra_alt_sa: bool,
                          slot_counter: &mut usize,
                          out: &mut Vec<RtfFlatRow>| {
            for (i, (name, cells)) in block.vars.iter().enumerate() {
                let raw_name = if block.has_row_titles {
                    name.as_str()
                } else {
                    ""
                };
                let mut coefs: Vec<String> = cells.iter().map(|c| c.0.clone()).collect();
                coefs.resize(nc, String::new());
                let slot = if allow_styled {
                    let s = *slot_counter;
                    *slot_counter += 1;
                    Some(s)
                } else {
                    None
                };
                out.push(RtfFlatRow {
                    label: rtf_label(raw_name),
                    plain_label: raw_name.to_string(),
                    cells: coefs,
                    styled_slot: slot,
                    use_alt_sa: vars_alt_sa,
                });
                let raw_sub = if block.has_row_titles {
                    block.sub_rtitles.get(i).map(String::as_str).unwrap_or("")
                } else {
                    ""
                };
                let row_has_sub_slot = block
                    .var_has_sub_slot
                    .get(i)
                    .copied()
                    .unwrap_or(block.base_styled);
                let emit_sub = (row_has_sub_slot && !drop_empty_subs)
                    || cells.iter().any(|c| !c.1.is_empty())
                    || !raw_sub.is_empty();
                if emit_sub {
                    let mut subs: Vec<String> = cells.iter().map(|c| c.1.clone()).collect();
                    subs.resize(nc, String::new());
                    let sub_slot = if allow_styled {
                        let s = *slot_counter;
                        *slot_counter += 1;
                        Some(s)
                    } else {
                        None
                    };
                    out.push(RtfFlatRow {
                        label: rtf_label(raw_sub),
                        plain_label: raw_sub.to_string(),
                        cells: subs,
                        styled_slot: sub_slot,
                        use_alt_sa: vars_alt_sa,
                    });
                } else if allow_styled && row_has_sub_slot {
                    // Black-box Stata 19.5 (`outreg`): dropping an all-empty sub-row preserves the
                    // `{\fs24}`/`{\fs20}` parity of all subsequent rows.
                    *slot_counter += 1;
                }
            }
            for (_, rtf, cells) in &block.stats {
                let mut padded = cells.clone();
                padded.resize(nc, String::new());
                let plain_lbl = plain(rtf);
                let label = if self.plain {
                    plain_lbl.clone()
                } else {
                    rtf.clone()
                };
                out.push(RtfFlatRow {
                    label,
                    plain_label: plain_lbl,
                    cells: padded,
                    styled_slot: None,
                    use_alt_sa: false,
                });
            }
            let style_extra = allow_styled && block.from_frmttable && block.stats.is_empty();
            for (label, cells) in &block.extra_rows {
                let slot = if style_extra {
                    let s = *slot_counter;
                    *slot_counter += 1;
                    Some(s)
                } else {
                    None
                };
                if !block.extra_rows_untitled {
                    let mut padded = cells.clone();
                    padded.resize(nc, String::new());
                    out.push(RtfFlatRow {
                        label: rtf_label(label),
                        plain_label: label.clone(),
                        cells: padded,
                        styled_slot: slot,
                        use_alt_sa: extra_alt_sa,
                    });
                } else {
                    let mut all_cells = Vec::with_capacity(nc);
                    all_cells.push(label.clone());
                    all_cells.extend(cells.iter().cloned());
                    all_cells.resize(nc, String::new());
                    out.push(RtfFlatRow {
                        label: String::new(),
                        plain_label: String::new(),
                        cells: all_cells,
                        styled_slot: slot,
                        use_alt_sa: extra_alt_sa,
                    });
                }
            }
        };
        push_block(
            self,
            base_has_sub,
            true,
            false,
            &mut next_styled_slot,
            &mut flat_rows,
        );
        let style_appended = base_has_sub
            && self.stats.is_empty()
            && (self.from_frmttable || self.extra_rows.is_empty());
        for block in &self.appended {
            push_block(
                block,
                style_appended,
                self.appended_alt_sa,
                self.appended_alt_sa,
                &mut next_styled_slot,
                &mut flat_rows,
            );
        }

        let mut char_widths = vec![0usize; rt_cols + nc];
        let mut has_dec = vec![false; nc];
        let mut max_before = vec![0usize; nc];
        let mut max_after = vec![0usize; nc];
        let mut note_len = |j: usize, s: &str| {
            if let Some(slot) = char_widths.get_mut(j) {
                *slot = (*slot).max(s.chars().count());
            }
        };
        let mut note_dec = |j: usize, s: &str| {
            if let Some((b, a)) = s.split_once('.')
                && j < has_dec.len()
            {
                has_dec[j] = true;
                max_before[j] = max_before[j].max(b.chars().count());
                max_after[j] = max_after[j].max(a.chars().count());
            }
        };
        for row in &flat_rows {
            if rt_cols > 0 {
                for (k, part) in row.plain_label.split('\x1f').take(rt_cols).enumerate() {
                    note_len(k, part);
                }
            }
            for (j, c) in row.cells.iter().enumerate() {
                note_len(rt_cols + j, c);
                note_dec(j, c);
            }
        }
        let has_rt_hdr = rt_cols > 0
            && self
                .rtitle_headers
                .iter()
                .take(rt_cols)
                .any(|t| !t.is_empty());
        if has_rt_hdr {
            for (k, hdr) in self.rtitle_headers.iter().take(rt_cols).enumerate() {
                note_len(k, hdr);
            }
        }
        for (j, t) in self.ctitles.iter().enumerate() {
            note_len(rt_cols + j, t);
        }
        let cellx: Vec<usize> = (0..(rt_cols + nc))
            .map(|j| 7 * base_fs as usize * char_widths[j].max(1))
            .scan(0usize, |acc, w| {
                *acc += w;
                Some(*acc)
            })
            .collect();
        // Black-box Stata 19.5 (`frmttable` / `outreg` RTF): decimal tab stop per column scales
        // linearly with `basefont(fs<pt>)`: `round((16.3 + 5.7 * (eff_cw + shift)) * eff_pt)`,
        // where `eff_pt = base_fs / 2.0`.
        let tabs: Vec<usize> = (0..nc)
            .map(|j| {
                let dec_span = if has_dec[j] {
                    max_before[j] + 1 + max_after[j]
                } else {
                    0
                };
                let eff_cw = char_widths[rt_cols + j].max(dec_span).max(1) as isize;
                let shift = max_before[j] as isize - max_after[j] as isize;
                ((16.3 + 5.7 * (eff_cw + shift) as f64) * eff_pt)
                    .round()
                    .max(0.0) as usize
            })
            .collect();
        let p_align = if self.nocenter { "" } else { "\\qc" };
        let tr_align = if self.nocenter { "" } else { "\\trqc" };
        let row_head = |sb: u32, sa: u32, border: Option<&str>| -> String {
            let mut s = if self.plain {
                format!("\\trowd\\intbl\\trautofit1\\trgaph144{tr_align}")
            } else {
                format!("\\trowd\\intbl\\trautofit1\\trgaph144\\sb{sb}\\sa{sa}{tr_align}")
            };
            for x in &cellx {
                if let Some(b) = border {
                    s.push_str(b);
                }
                s.push_str(&format!("\\cellx{x}"));
            }
            s.push_str(&format!("\\fs{base_fs} "));
            s
        };
        let body_row = |first: &str, cells: &[String], size: Option<u32>| -> String {
            let mut s = String::new();
            if rt_cols > 0 {
                let mut parts = first.split('\x1f');
                for k in 0..rt_cols {
                    if k > 0 {
                        s.push(' ');
                    }
                    let part = parts.next().unwrap_or("");
                    s.push_str(&format!("\\pard\\intbl\\ql {part}\\cell"));
                }
            }
            for (j, c) in cells.iter().enumerate() {
                let content = match size {
                    Some(fs) => format!("{{\\fs{fs} {}}}", esc(c)),
                    None => esc(c),
                };
                let tab = tabs.get(j).copied().unwrap_or(67);
                if rt_cols > 0 || j > 0 {
                    s.push(' ');
                }
                s.push_str(&format!("\\pard\\intbl\\tqdec\\tx{tab} {content}\\cell"));
            }
            s.push_str("\\row\n");
            s
        };
        let mut out = String::from(
            "{\\rtf1\\ansi\\deff0{\\fonttbl{\\f0\\froman Times New Roman;}{\\f1\\fswiss Arial;}{\\f2\\fmodern Courier New;}}",
        );
        out.push_str(&bf.header_prefix);
        if landscape {
            out.push_str("\\paperw15840\\paperh12240\\lndscpsxn");
        }
        out.push('\n');
        if let Some(t) = &self.title {
            if self.plain {
                out.push_str(&format!("\\pard{p_align} {}\\par\n", esc(t)));
            } else {
                out.push_str(&format!(
                    "\\pard{p_align}\\sb{sp}\\sa{sp}\\fs{title_fs} {}\\par\n",
                    esc(t)
                ));
            }
        }
        if !self.ctitles.is_empty() || has_rt_hdr {
            out.push_str(&row_head(sp, sp, Some("\\clbrdrt\\brdrs")));
            for k in 0..rt_cols {
                if k > 0 {
                    out.push(' ');
                }
                let hdr = self.rtitle_headers.get(k).map(String::as_str).unwrap_or("");
                out.push_str(&format!("\\ql {}\\cell", esc(hdr)));
            }
            for j in 0..nc {
                let t = self.ctitles.get(j).map(String::as_str).unwrap_or("");
                if rt_cols > 0 || j > 0 {
                    out.push(' ');
                }
                out.push_str(&format!("\\qc {}\\cell", esc(t)));
            }
            out.push_str("\\row\n");
        }
        let n_flat = flat_rows.len();
        for (i, row) in flat_rows.iter().enumerate() {
            let is_first = i == 0;
            let is_last = i + 1 == n_flat;
            let (raw_size, sa) = match row.styled_slot {
                Some(slot) if !row.use_alt_sa => (
                    Some(if slot % 2 == 0 { base_fs } else { sub_fs }),
                    if is_last { sp } else { 0 },
                ),
                Some(slot) if slot % 2 == 0 => (Some(base_fs), 0),
                Some(_) => (Some(sub_fs), sp),
                None => (None, if is_last { sp } else { 0 }),
            };
            let size = if self.plain { None } else { raw_size };
            let border = match (is_first, is_last) {
                (true, true) => Some("\\clbrdrt\\brdrs\\clbrdrb\\brdrs"),
                (true, false) => Some("\\clbrdrt\\brdrs"),
                (false, true) => Some("\\clbrdrb\\brdrs"),
                (false, false) => None,
            };
            out.push_str(&row_head(if is_first { sp } else { 0 }, sa, border));
            out.push_str(&body_row(&row.label, &row.cells, size));
        }
        if !self.legend.is_empty() {
            if self.plain {
                let legend = self
                    .legend
                    .iter()
                    .map(|(s, p)| format!("{s} p<{}", alpha_text(*p)))
                    .collect::<Vec<_>>()
                    .join("; ");
                out.push_str(&format!("\\pard{p_align} {legend}\\par\n"));
            } else {
                let legend = self
                    .legend
                    .iter()
                    .map(|(s, p)| format!("{s} {{\\i p}}<{}", alpha_text(*p)))
                    .collect::<Vec<_>>()
                    .join("; ");
                let has_legend_footer = !self.stats.is_empty()
                    || (!self.from_frmttable && !self.extra_rows.is_empty())
                    || self.appended.iter().any(|b| {
                        !b.stats.is_empty() || (!b.from_frmttable && !b.extra_rows.is_empty())
                    });
                let sb = if has_legend_footer { sp } else { 0 };
                let sa = if self.note.is_some() { 0 } else { sp };
                out.push_str(&format!(
                    "\\pard{p_align}\\sb{sb}\\sa{sa}\\fs{note_fs} {legend}\\par\n"
                ));
            }
        }
        if let Some(n) = &self.note {
            if self.plain {
                out.push_str(&format!("\\pard{p_align} {}\\par\n", esc(n)));
            } else {
                out.push_str(&format!(
                    "\\pard{p_align}\\sb0\\sa{sp}\\fs{note_fs} {}\\par\n",
                    esc(n)
                ));
            }
        }
        out.push_str(&format!("\\pard\\sb0\\sa0\\fs{base_fs}\\par\n}}\n"));
        out
    }

    fn display(&self, session: &mut StataSession) {
        let mut lines = Vec::new();
        let mut head = format!("{:<14}", "");
        for t in &self.ctitles {
            head.push_str(&format!("{t:>14}"));
        }
        lines.push(head);
        for (name, cells) in &self.vars {
            let mut top = format!("{name:<14}");
            let mut bottom = format!("{:<14}", "");
            for (c, s) in cells {
                top.push_str(&format!("{c:>14}"));
                bottom.push_str(&format!("{s:>14}"));
            }
            lines.push(top);
            lines.push(bottom);
        }
        for (_, rtf, cells) in &self.stats {
            let label = if rtf.contains("super 2") { "R2" } else { "N" };
            let mut r = format!("{label:<14}");
            for c in cells {
                r.push_str(&format!("{c:>14}"));
            }
            lines.push(r);
        }
        for line in lines {
            session.write_output_line(&line);
        }
    }
}

/// Parsed `outreg` / `frmttable` RTF `basefont(...)` settings.
struct RtfBaseFont {
    header_prefix: String,
    base_fs: u32,
}

impl Default for RtfBaseFont {
    fn default() -> Self {
        Self {
            header_prefix: String::new(),
            base_fs: 24,
        }
    }
}

/// Parsed `outreg` / `frmttable` TeX `basefont(...)` settings.
#[derive(Default)]
struct TexBaseFont {
    doc_opt: String,
    body_prefix: String,
}

/// Tokenize a Stata whitespace-delimited option value, keeping `"..."` and `` `"...'" `` as
/// single tokens so `basefont("arial fs9")` is rejected as one invalid token while
/// `basefont("arial" "fs9")` yields two valid tokens.
fn split_stata_tokens(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = raw.trim_start();
    while !rest.is_empty() {
        let (tok, tail) = if let Some(body) = rest.strip_prefix("`\"") {
            let mut depth = 1usize;
            let mut i = 0;
            while i < body.len() && depth > 0 {
                if body[i..].starts_with("`\"") {
                    depth += 1;
                    i += 2;
                } else if body[i..].starts_with("\"'") {
                    depth -= 1;
                    i += 2;
                } else {
                    i += body[i..].chars().next().map_or(1, char::len_utf8);
                }
            }
            let end = if depth == 0 { i - 2 } else { i };
            (body[..end].to_string(), &body[i..])
        } else if let Some(body) = rest.strip_prefix('"') {
            let end = body.find('"').unwrap_or(body.len());
            (body[..end].to_string(), body.get(end + 1..).unwrap_or(""))
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            (rest[..end].to_string(), &rest[end..])
        };
        out.push(tok);
        rest = tail.trim_start();
    }
    out
}

/// Parse `outreg` / `frmttable` RTF `basefont(...)` tokens (`roman`, `arial`, `courier`, `plain`,
/// `scaps`, `b`, `i`, `ul`, `uldb`, `ulw`, and integer/fractional `fs<pt>` with `round(2*pt) >= 2`).
fn parse_basefont_rtf(raw: Option<&str>) -> Result<RtfBaseFont, SessionError> {
    let mut bf = RtfBaseFont::default();
    let Some(raw) = raw else {
        return Ok(bf);
    };
    for tok in split_stata_tokens(raw) {
        match tok.as_str() {
            "roman" => bf.header_prefix.push_str("\\f0"),
            "arial" => bf.header_prefix.push_str("\\f1"),
            "courier" => bf.header_prefix.push_str("\\f2"),
            "plain" => bf.header_prefix.push_str("\\plain"),
            "scaps" => bf.header_prefix.push_str("\\scaps"),
            "b" => bf.header_prefix.push_str("\\b"),
            "i" => bf.header_prefix.push_str("\\i"),
            "ul" => bf.header_prefix.push_str("\\ul"),
            "uldb" => bf.header_prefix.push_str("\\uldb"),
            "ulw" => bf.header_prefix.push_str("\\ulw"),
            other => {
                if let Some(rest) = other.strip_prefix("fs")
                    && let Ok(pt) = rest.parse::<f64>()
                    && pt.is_finite()
                {
                    let half_pts = (pt * 2.0).round();
                    if half_pts >= 2.0 && half_pts <= u32::MAX as f64 {
                        bf.base_fs = half_pts as u32;
                        bf.header_prefix.push_str(&format!("\\fs{}", bf.base_fs));
                        continue;
                    }
                }
                return Err(SessionError::syntax(format!(
                    "basefont() option {tok} invalid"
                )));
            }
        }
    }
    Ok(bf)
}

/// Parse `outreg` / `frmttable` TeX `basefont(...)` tokens (`a4paper`, `fs11`, `fs12`,
/// `tiny`..`Huge`, `rm`/`sf`/`tt`/`bf`/`it`/`sl`/`sc`/`em`).
fn parse_basefont_tex(raw: Option<&str>) -> Result<TexBaseFont, SessionError> {
    let mut bf = TexBaseFont::default();
    let Some(raw) = raw else {
        return Ok(bf);
    };
    for tok in split_stata_tokens(raw) {
        match tok.as_str() {
            "a4paper" => {
                if bf.doc_opt.ends_with("pt") {
                    bf.doc_opt.push_str(",a4paper");
                } else {
                    bf.doc_opt = "a4paper".to_string();
                }
            }
            "fs11" | "fs12" => {
                let sz = if tok == "fs11" { "11pt" } else { "12pt" };
                if bf.doc_opt == "a4paper" {
                    bf.doc_opt = format!("a4paper,{sz}");
                } else {
                    bf.doc_opt = sz.to_string();
                }
            }
            "tiny" | "scriptsize" | "footnotesize" | "small" | "normalsize" | "large" | "Large"
            | "LARGE" | "huge" | "Huge" | "rm" | "sf" | "tt" | "bf" | "it" | "sl" | "sc" | "em" => {
                bf.body_prefix.push('\\');
                bf.body_prefix.push_str(&tok);
            }
            _ => {
                return Err(SessionError::syntax(format!(
                    "basefont() option {tok} invalid"
                )));
            }
        }
    }
    Ok(bf)
}

/// Parse `outreg` `summstat(...)` into a 2D matrix of stat names (`\` = rows, `,` = columns).
/// Mirrors Stata's `string` option parsing: tokenize via `split_stata_tokens`, rejoin with a single
/// space, then split on `\` and `,` with `.trim_start()` on each cell (preserving trailing spaces).
fn parse_summstat_matrix(raw: &str) -> Vec<Vec<String>> {
    let normalized = split_stata_tokens(raw).join(" ");
    normalized
        .split('\\')
        .map(|row| row.split(',').map(|c| c.trim_start().to_string()).collect())
        .collect()
}

/// Split a 2D `outreg` `summtitle(...)` option (`\` separates rows, `,` separates columns outside
/// quotes), stripping outer quotes while preserving internal/trailing whitespace inside quotes.
fn split_summtitle_matrix(text: &str) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let mut cur_row = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let finish = |raw: &str| -> String {
        let t = raw.trim();
        if t.len() >= 4 && t.starts_with("`\"") && t.ends_with("\"'") {
            t[2..t.len() - 2].to_string()
        } else if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') {
            t[1..t.len() - 1].to_string()
        } else {
            t.to_string()
        }
    };
    for ch in text.chars() {
        if ch == '"' {
            quoted = !quoted;
            cur.push(ch);
            continue;
        }
        if !quoted && ch == '\\' {
            cur_row.push(finish(&cur));
            cur.clear();
            rows.push(std::mem::take(&mut cur_row));
        } else if !quoted && ch == ',' {
            cur_row.push(finish(&cur));
            cur.clear();
        } else {
            cur.push(ch);
        }
    }
    cur_row.push(finish(&cur));
    rows.push(cur_row);
    rows
}

/// Format one `outreg` summary-statistic title cell into `(tex, rtf)` forms: bare `"R2"` and `"N"`
/// receive standard math/italic markup; all other strings stay raw in RTF and escape `#` in TeX.
fn format_outreg_stat_title_cell(raw: &str) -> (String, String) {
    match raw {
        "R2" => ("$R^2$".to_string(), "{\\i R}{\\super 2}".to_string()),
        "N" => ("$N$".to_string(), "{\\i N}".to_string()),
        other => (other.replace('#', "\\#"), other.to_string()),
    }
}

/// Stata `proper(s)` title casing used for default `outreg` `summstat(...)` row labels.
fn outreg_proper_stat_title(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut cap_next = true;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            if cap_next {
                out.push(ch.to_ascii_uppercase());
                cap_next = false;
            } else {
                out.push(ch.to_ascii_lowercase());
            }
        } else {
            out.push(ch);
            cap_next = true;
        }
    }
    out
}

/// Parse a single integer or list of integers (separated by whitespace, commas, or `\`).
fn int_list_option(opt: &ParsedOption) -> Result<Vec<usize>, SessionError> {
    let raw = option_text(opt);
    let mut out = Vec::new();
    for tok in raw.split(|c: char| c.is_whitespace() || c == ',' || c == '\\') {
        let tok = tok.trim();
        if tok.is_empty() {
            continue;
        }
        let v = tok
            .parse::<f64>()
            .ok()
            .filter(|v| *v >= 0.0 && v.fract() == 0.0 && *v <= 15.0)
            .map(|v| v as usize)
            .ok_or_else(|| SessionError::syntax(format!("option {}() invalid", opt.name)))?;
        out.push(v);
    }
    if out.is_empty() {
        return Err(SessionError::syntax(format!(
            "option {}() invalid",
            opt.name
        )));
    }
    Ok(out)
}

/// Split a Stata `frmttable`/`outreg` matrix-string option like `"a", "b" \ "c", "d"` or
/// space-separated quoted cells `"a" "b" \ "c" "d"` into rows of cells.
fn split_matrix_string(raw: &str) -> Vec<Vec<String>> {
    /// Split one comma-delimited piece: if it is a sequence of quoted strings separated by
    /// whitespace (e.g. `"" "All Cities"` or `"Minority" " 0-3 Days"`), emit each quoted string
    /// as its own cell; otherwise emit the single trimmed/unquoted phrase.
    fn push_piece(piece: &str, row: &mut Vec<String>) {
        let t = piece.trim();
        if t.is_empty() {
            row.push(String::new());
            return;
        }
        if t.starts_with('"') || t.starts_with("`\"") {
            let mut rest = t;
            let mut parsed = Vec::new();
            let mut ok = true;
            while !rest.is_empty() {
                if let Some(after) = rest.strip_prefix("`\"") {
                    let mut depth = 1usize;
                    let bytes = after.as_bytes();
                    let mut k = 0usize;
                    while k < bytes.len() && depth > 0 {
                        if k + 1 < bytes.len() && bytes[k] == b'`' && bytes[k + 1] == b'"' {
                            depth += 1;
                            k += 2;
                        } else if k + 1 < bytes.len() && bytes[k] == b'"' && bytes[k + 1] == b'\'' {
                            depth -= 1;
                            if depth == 0 {
                                parsed.push(after[..k].to_string());
                                rest = after[k + 2..].trim_start();
                                break;
                            }
                            k += 2;
                        } else {
                            k += 1;
                        }
                    }
                    if depth != 0 {
                        ok = false;
                        break;
                    }
                } else if let Some(after) = rest.strip_prefix('"') {
                    if let Some(end) = after.find('"') {
                        parsed.push(after[..end].to_string());
                        rest = after[end + 1..].trim_start();
                    } else {
                        ok = false;
                        break;
                    }
                } else {
                    ok = false;
                    break;
                }
            }
            if ok && !parsed.is_empty() {
                row.extend(parsed);
                return;
            }
        }
        let cleaned = if t.starts_with('"') || t.starts_with("`\"") {
            unquote_stata_string(t).unwrap_or_else(|_| t.to_string())
        } else {
            t.to_string()
        };
        row.push(cleaned);
    }

    let mut rows = Vec::new();
    let mut cur_row = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut compound_depth = 0usize;
    let chars: Vec<char> = raw.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if !in_quotes && ch == '`' && i + 1 < chars.len() && chars[i + 1] == '"' {
            compound_depth += 1;
            cur.push(ch);
            cur.push('"');
            i += 2;
            continue;
        }
        if compound_depth > 0 && ch == '"' && i + 1 < chars.len() && chars[i + 1] == '\'' {
            compound_depth -= 1;
            cur.push('"');
            cur.push('\'');
            i += 2;
            continue;
        }
        if compound_depth == 0 && ch == '"' {
            in_quotes = !in_quotes;
            cur.push(ch);
        } else if !in_quotes && compound_depth == 0 && ch == ',' {
            push_piece(&cur, &mut cur_row);
            cur.clear();
        } else if !in_quotes && compound_depth == 0 && ch == '\\' {
            push_piece(&cur, &mut cur_row);
            cur.clear();
            rows.push(std::mem::take(&mut cur_row));
        } else {
            cur.push(ch);
        }
        i += 1;
    }
    if !cur.trim().is_empty() || !cur_row.is_empty() {
        push_piece(&cur, &mut cur_row);
        rows.push(cur_row);
    }
    rows
}

/// Split `ctitles(...)` entries left-to-right across row-title columns (`0..rt_c`) and data
/// columns (`nc`), matching Stata `outreg` / `frmttable` alignment whenever `has_rt` is true.
fn split_ctitles_with_rtitle_headers(
    mut v: Vec<String>,
    has_rt: bool,
    rt_c: usize,
    nc: usize,
) -> (Vec<String>, Vec<String>) {
    if !has_rt || rt_c == 0 {
        if v.len() < nc {
            v.resize(nc, String::new());
        }
        return (Vec::new(), v);
    }
    let take_rt = v.len().min(rt_c);
    let mut hdrs: Vec<String> = v.drain(0..take_rt).collect();
    hdrs.resize(rt_c, String::new());
    if v.len() < nc {
        v.resize(nc, String::new());
    }
    (hdrs, v)
}

/// Parse a single factor atom `<level><op>.<var>` (e.g. `2.g`, `1b.g`, `2bn.g`) into
/// `(level, op_suffix, var_name)`. Continuous (`c.x`), omitted (`o.x`), and plain names return `None`.
fn parse_outreg_factor_atom(atom: &str) -> Option<(i64, &str, &str)> {
    let dot = atom.find('.')?;
    let prefix = &atom[..dot];
    let var = &atom[dot + 1..];
    if prefix.is_empty() || var.is_empty() {
        return None;
    }
    let bytes = prefix.as_bytes();
    let mut num_end = usize::from(bytes[0] == b'-');
    let digits_start = num_end;
    while num_end < bytes.len() && bytes[num_end].is_ascii_digit() {
        num_end += 1;
    }
    if num_end == digits_start {
        return None;
    }
    let op = &prefix[num_end..];
    if !op.bytes().all(|b| b.is_ascii_alphabetic()) {
        return None;
    }
    let level = prefix[..num_end].parse::<i64>().ok()?;
    Some((level, op, var))
}

/// Return true when a `#`-interaction stripe contains an omitted/base atom (`b.`, `o.`, `co.`).
fn is_outreg_omitted_interaction_coef(c: &Coef) -> bool {
    if c.omitted {
        return true;
    }
    if !(c.name.contains('#') && c.b == 0.0 && (c.se == 0.0 || c.se.is_nan())) {
        return false;
    }
    c.name.split('#').any(|atom| {
        if let Some((_, op, _)) = parse_outreg_factor_atom(atom) {
            op.contains('b') || op.contains('B') || op.contains('o') || op.contains('O')
        } else if let Some((prefix, _)) = atom.split_once('.') {
            prefix.eq_ignore_ascii_case("o") || prefix.eq_ignore_ascii_case("co")
        } else {
            false
        }
    })
}

/// Black-box Stata 19.5 (`outreg`): after `keep()`/`drop()`/`nocons` filtering, when a factor
/// variable has `>= 2` distinct non-omitted levels among the kept coefficients and no kept
/// stripe already carries an explicit `b`/`bn` marker for that factor, `outreg` labels the
/// first-encountered level with `bn.` (e.g. `2bn.g`, `20bn.ccode`, `3bn.g#c.x1`).
fn outreg_factor_bn_first_levels(coefs: &[&Coef]) -> HashMap<String, i64> {
    let mut info: HashMap<String, (bool, Option<i64>, std::collections::HashSet<i64>)> =
        HashMap::new();
    for c in coefs {
        for atom in c.name.split('#') {
            if let Some((lvl, op, var)) = parse_outreg_factor_atom(atom) {
                let entry = info.entry(var.to_string()).or_default();
                if op.contains('b') || op.contains('B') {
                    entry.0 = true;
                }
                if entry.1.is_none() {
                    entry.1 = Some(lvl);
                }
                entry.2.insert(lvl);
            }
        }
    }
    info.into_iter()
        .filter_map(|(var, (has_base, first_lvl, lvls))| {
            if !has_base && lvls.len() >= 2 {
                first_lvl.map(|lvl| (var, lvl))
            } else {
                None
            }
        })
        .collect()
}

fn outreg_format_factor_stripe(name: &str, bn_mins: &HashMap<String, i64>) -> String {
    if bn_mins.is_empty() || !name.contains('.') {
        return name.to_string();
    }
    let mut changed = false;
    let parts: Vec<String> = name
        .split('#')
        .map(|atom| {
            if let Some((lvl, op, var)) = parse_outreg_factor_atom(atom)
                && op.is_empty()
                && bn_mins.get(var) == Some(&lvl)
            {
                changed = true;
                return format!("{lvl}bn.{var}");
            }
            atom.to_string()
        })
        .collect();
    if changed {
        parts.join("#")
    } else {
        name.to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OutregSubStat {
    None,
    Se,
    T,
    /// `stats(t)`, which keeps the sign.
    SignedT,
    P,
    Ci,
}

/// The row title of `name` under `varlabels`.
fn varlabels_title(session: &StataSession, name: &str) -> String {
    if name == "_cons" {
        return "Constant".to_string();
    }
    session
        .dataset()
        .variable(name)
        .and_then(|v| v.label_raw_bytes())
        .filter(|b| !b.is_empty())
        .map_or_else(
            || name.to_string(),
            |b| crate::byte_text::bytes_to_text(b).into_owned(),
        )
}

fn unsupported_stats(text: &str) -> SessionError {
    SessionError::runtime(198, format!("outreg, stats({text}) is not supported"))
}

/// The marginal effects of `mfx` or `dprobit`, which `outreg, marginal` prints for coefficients.
/// `mfx, varlist()` leaves the others missing.
fn marginal_effects(e: &ReturnStore) -> Option<Vec<Coef>> {
    let (fx, se) = if let Some(kind) = e.get_macro("Xmfx_type") {
        (format!("Xmfx_{kind}"), format!("Xmfx_se_{kind}"))
    } else {
        ("dfdx".to_string(), "se_dfdx".to_string())
    };
    let (fx, se) = (e.get_matrix(&fx)?, e.get_matrix(&se)?);
    let finite = |cell: &MatrixCell| match cell {
        MatrixCell::Finite(v) => Some(*v),
        MatrixCell::Missing(_) => None,
    };
    let coefs = fx.col_stripes.iter().zip(fx.values.iter().zip(&se.values));
    Some(
        coefs
            .filter_map(|((eq, name), (b, se))| {
                Some(Coef {
                    eq: String::new(),
                    raw_eq: eq.clone(),
                    name: name.clone(),
                    b: finite(b)?,
                    se: finite(se).unwrap_or(f64::NAN),
                    omitted: false,
                })
            })
            .collect(),
    )
}

/// Execute `outreg [using filename] [, options]`.
#[allow(clippy::too_many_lines)]
pub fn exec_outreg(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let (varlist, file) = split_using(main);
    let mut replace = false;
    let mut merge = false;
    let mut merge_name: Option<String> = None;
    let mut append = false;
    let mut append_name: Option<String> = None;
    let mut store_name: Option<String> = None;
    let mut sub_stat = OutregSubStat::T;
    let mut single_stat_opt = false;
    let mut marginal = false;
    let mut squarebrack = false;
    let mut annotate: Option<String> = None;
    // Whether every name in `stats()` ends in `_dfdx`.
    let mut stats_dfdx: Option<bool> = None;
    let mut ci_level = 95.0f64;
    let mut dbldiv = " - ".to_string();
    let mut plain = false;
    let mut nocenter = false;
    let mut nolegend = false;
    let mut coljust: Option<String> = None;
    let mut bdec_list: Option<Vec<usize>> = None;
    let mut sdec_list: Option<Vec<usize>> = None;
    let mut tdec_list: Option<Vec<usize>> = None;
    let mut summdec_list: Option<Vec<usize>> = None;
    let mut tex = false;
    let mut fragment = false;
    let mut varlabels = false;
    let mut keep: Option<Vec<String>> =
        (!varlist.is_empty()).then(|| varlist.split_whitespace().map(str::to_string).collect());
    let mut drop: Vec<String> = Vec::new();
    let mut nocons = false;
    let mut noautosumm = false;
    let mut starlevels = vec![5.0, 1.0];
    let mut sigsymbols: Option<Vec<String>> = None;
    let mut starloc = 2usize;
    let mut nostars = false;
    let mut nosubstat = false;
    let mut landscape = false;
    let mut replay = false;
    let mut replay_name: Option<String> = None;
    let mut clear = false;
    let mut clear_name: Option<String> = None;
    let mut nodisplay = false;
    let mut ctitles: Option<Vec<String>> = None;
    let mut rtitles: Option<Vec<String>> = None;
    let mut title: Option<String> = None;
    let mut note: Option<String> = None;
    let mut summstat: Option<Vec<Vec<String>>> = None;
    let mut summtitle: Option<Vec<Vec<String>>> = None;
    let mut basefont: Option<String> = None;
    let mut addrows: Vec<(String, Vec<String>)> = Vec::new();
    for opt in parse_options(opts_raw)? {
        let lower = opt.name.to_ascii_lowercase();
        let has_arg = opt.arg.is_some();
        match lower.as_str() {
            "replace" | "repl" | "repla" | "replac" => replace = true,
            "merge" | "mer" | "merg" | "addtable" => {
                merge = true;
                if has_arg {
                    merge_name = Some(option_text(&opt));
                }
            }
            "append" | "app" | "appe" | "appen" => {
                append = true;
                if has_arg {
                    append_name = Some(option_text(&opt));
                }
            }
            "store" | "stor" | "sto" if has_arg => store_name = Some(option_text(&opt)),
            "se" => {
                sub_stat = OutregSubStat::Se;
                single_stat_opt = false;
            }
            "tstat" => {
                sub_stat = OutregSubStat::T;
                single_stat_opt = false;
            }
            "pvalue" | "p" => {
                sub_stat = OutregSubStat::P;
                single_stat_opt = false;
            }
            "ci" => {
                sub_stat = OutregSubStat::Ci;
                single_stat_opt = false;
            }
            "stats" | "stat" | "st" if has_arg => {
                let text = option_text(&opt);
                let names = text
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|name| !name.is_empty());
                let all_dfdx = names.clone().all(|name| name.ends_with("_dfdx"));
                stats_dfdx = Some(all_dfdx);
                let toks: Vec<&str> = names
                    .map(|name| {
                        name.strip_suffix("_dfdx")
                            .filter(|_| all_dfdx)
                            .unwrap_or(name)
                    })
                    .collect();
                single_stat_opt = toks.len() == 1;
                sub_stat = match toks.as_slice() {
                    ["b"] => OutregSubStat::None,
                    [name] | ["b", name] => match *name {
                        "se" => OutregSubStat::Se,
                        "t" => OutregSubStat::SignedT,
                        "t_abs" => OutregSubStat::T,
                        "p" => OutregSubStat::P,
                        "ci" => OutregSubStat::Ci,
                        _ => return Err(unsupported_stats(&text)),
                    },
                    _ => return Err(unsupported_stats(&text)),
                };
            }
            "bdec" | "bd" | "bde" if has_arg => bdec_list = Some(int_list_option(&opt)?),
            "sdec" | "sd" | "sde" if has_arg => sdec_list = Some(int_list_option(&opt)?),
            "tdec" | "td" | "tde" if has_arg => tdec_list = Some(int_list_option(&opt)?),
            "summdec" | "summd" | "summde" if has_arg => {
                summdec_list = Some(int_list_option(&opt)?)
            }
            "tex" => tex = true,
            "fragment" | "frag" | "fr" | "fra" => fragment = true,
            "varlabels" | "varlabel" | "varlabe" | "varlab" | "varla" | "varl" | "var" | "va" => {
                varlabels = true
            }
            "keep" | "k" | "ke" | "kee" if has_arg => {
                keep = Some(
                    option_text(&opt)
                        .split_whitespace()
                        .map(str::to_string)
                        .collect(),
                );
            }
            "drop" | "d" | "dr" | "dro" if has_arg => {
                drop.extend(option_text(&opt).split_whitespace().map(str::to_string))
            }
            "nocons" | "noconstant" | "nocon" => nocons = true,
            "noautosumm" | "noautosum" | "noautosu" | "noautos" | "noauto" | "noaut" | "noau"
            | "noa" => noautosumm = true,
            "starlevels" | "starlevel" | "starleve" | "starlev" if has_arg => {
                starlevels = option_text(&opt)
                    .split(|c: char| c.is_whitespace() || c == ',')
                    .filter(|s| !s.is_empty())
                    .map(str::parse::<f64>)
                    .collect::<Result<_, _>>()
                    .map_err(|_| SessionError::syntax("starlevels() invalid"))?;
            }
            "sigsymbols" | "sigsymbol" | "sigsymbo" | "sigsymb" | "sigsym" | "sigsy" | "sigs"
            | "sig" | "si"
                if has_arg =>
            {
                sigsymbols = Some(split_list(
                    &opt.arg.clone().unwrap_or_default(),
                    &[',', '\\'],
                ));
            }
            "starloc" if has_arg => starloc = int_option(&opt)?,
            "nostars" | "nostar" => nostars = true,
            "nosubstat" | "nosubsta" | "nosubst" | "nosubs" | "nosub" => nosubstat = true,
            "landscape" | "land" | "la" => landscape = true,
            "plain" => plain = true,
            "nocenter" => nocenter = true,
            "nolegend" => nolegend = true,
            "coljust" if has_arg => coljust = Some(option_text(&opt)),
            "dbldiv" if has_arg => dbldiv = option_text(&opt),
            "level" | "l" if has_arg => {
                ci_level = option_text(&opt)
                    .parse::<f64>()
                    .ok()
                    .filter(|v| *v > 0.0 && *v < 100.0)
                    .ok_or_else(|| SessionError::syntax("level() invalid"))?;
            }
            "replay" | "re" | "rep" => {
                replay = true;
                if has_arg {
                    replay_name = Some(option_text(&opt));
                }
            }
            "clear" | "cl" | "cle" | "clea" => {
                clear = true;
                if has_arg {
                    clear_name = Some(option_text(&opt));
                }
            }
            "ctitles" | "ctitle" | "ct" | "cti" if has_arg => {
                let rows = split_matrix_string(&opt.arg.clone().unwrap_or_default());
                ctitles = rows.into_iter().last();
            }
            "rtitles" | "rtitle" | "rt" | "rti" if has_arg => {
                let mat = split_matrix_string(&opt.arg.clone().unwrap_or_default());
                rtitles = Some(mat.into_iter().map(|r| r.join("\x1f")).collect());
            }
            "addrows" | "addrow" | "addr" if has_arg => {
                for row in split_matrix_string(&opt.arg.clone().unwrap_or_default()) {
                    if let Some((first, rest_cells)) = row.split_first() {
                        addrows.push((first.clone(), rest_cells.to_vec()));
                    }
                }
            }
            "title" | "ti" | "tit" | "titl" if has_arg => title = Some(option_text(&opt)),
            "note" | "no" | "not" if has_arg => note = parse_outreg_note_opt(&opt),
            "summstat" | "summsta" | "summst" | "summs" if has_arg => {
                summstat = Some(parse_summstat_matrix(&opt.arg.clone().unwrap_or_default()));
            }
            "summtitle" | "summtitl" | "summtit" | "summti" | "summt" if has_arg => {
                summtitle = Some(split_summtitle_matrix(&opt.arg.clone().unwrap_or_default()));
            }
            "basefont" | "basefon" | "basefo" | "basef" | "base" | "bas" | "ba" if has_arg => {
                basefont = opt.arg.clone();
            }
            "nodisplay" | "nodisp" => nodisplay = true,
            "marginal" | "margina" | "margin" | "margi" | "marg" | "mar" | "ma" => marginal = true,
            "squarebrack" | "squarebrac" | "squarebra" | "squarebr" | "squareb" | "square"
            | "squar" | "squa" | "squ" | "sq" => squarebrack = true,
            "annotate" if has_arg => annotate = Some(option_text(&opt)),
            "rtitles" | "rtitle" | "titlfont" | "statfont" | "notefont" | "colwidth" | "hlines"
            | "vlines" | "asymbol" | "blankrows" | "spacebef" | "spaceaft" | "hlstyle"
            | "vlstyle" => {}
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }
    if marginal && stats_dfdx.is_some() {
        return Err(SessionError::syntax(
            "outreg: marginal and stats() may not be combined",
        ));
    }
    let table_key = |name: Option<&str>| -> String {
        match name.map(str::trim).filter(|s| !s.is_empty()) {
            Some(n) => format!("{}:{n}", session.incarnation_id()),
            None => session.incarnation_id().to_string(),
        }
    };
    let key = table_key(
        store_name
            .as_deref()
            .or(replay_name.as_deref())
            .or(merge_name.as_deref())
            .or(append_name.as_deref()),
    );
    if clear {
        let ckey = table_key(clear_name.as_deref());
        with_outreg_tables(|t| t.remove(&ckey));
        if file.is_none() && !replay {
            return Ok(());
        }
    }
    let bdec_default = bdec_list
        .as_ref()
        .and_then(|v| v.first().copied())
        .or_else(|| sdec_list.as_ref().and_then(|v| v.first().copied()))
        .unwrap_or(3);
    let sub_dec_default = tdec_list
        .as_ref()
        .and_then(|v| v.first().copied())
        .or_else(|| {
            sdec_list
                .as_ref()
                .and_then(|v| v.get(1).or_else(|| v.first()).copied())
        });
    let table = if replay {
        let rkey = table_key(replay_name.as_deref());
        let mut base = with_outreg_tables(|t| t.get(&rkey).cloned())
            .ok_or_else(|| SessionError::runtime(198, "no outreg table to replay"))?;
        if merge {
            let mkey = table_key(merge_name.as_deref());
            if let Some(other) = with_outreg_tables(|t| t.get(&mkey).cloned()) {
                base.merge(other, true);
            }
        }
        if append {
            let akey = table_key(append_name.as_deref());
            if let Some(other) = with_outreg_tables(|t| t.get(&akey).cloned()) {
                base.append_vertical(other);
            }
        }
        if let Some(rt) = &rtitles {
            base.apply_rtitles(rt);
        }
        if !addrows.is_empty() {
            if !base.has_row_titles && base.extra_rows.is_empty() {
                base.extra_rows_untitled = true;
            }
            let nc = base.n_cols().max(1);
            let target = if base.extra_rows_untitled {
                nc.saturating_sub(1)
            } else {
                nc
            };
            for (lbl, mut cells) in addrows {
                if cells.len() < target {
                    cells.resize(target, String::new());
                }
                base.extra_rows.push((lbl, cells));
            }
            if base.merge_marker.is_none() {
                base.merge_marker = Some((0, false));
            }
        }
        if let Some(ct) = &ctitles {
            let nc = base.n_cols();
            let rt_c = base.rtitle_cols.max(1);
            let (hdrs, cols) =
                split_ctitles_with_rtitle_headers(ct.clone(), base.has_row_titles, rt_c, nc);
            base.rtitle_headers = hdrs;
            if !cols.is_empty() {
                base.ctitles = cols;
            }
        }
        if let Some(st) = &summtitle {
            for (i, row_titles) in st.iter().enumerate() {
                if let Some((tex_t, rtf_t, _)) = base.stats.get_mut(i) {
                    let mut tex_parts = Vec::with_capacity(row_titles.len());
                    let mut rtf_parts = Vec::with_capacity(row_titles.len());
                    for cell in row_titles {
                        let (tt, rt) = format_outreg_stat_title_cell(cell);
                        tex_parts.push(tt);
                        rtf_parts.push(rt);
                    }
                    *tex_t = tex_parts.join("\x1f");
                    *rtf_t = rtf_parts.join("\x1f");
                }
            }
        }
        if let Some(t) = &title {
            base.title = Some(t.clone());
        }
        if let Some(n) = &note {
            // Black-box Stata 19.5 (`outreg, replay(...) note(...)`): passing `note()` on replay
            // replaces the stored note block (which includes the star legend).
            base.legend.clear();
            base.note = Some(n.clone());
        }
        base.plain = plain;
        base.nocenter = nocenter;
        if coljust.is_some() {
            base.coljust = coljust.clone();
        }
        base
    } else {
        let mut fit = active_fit(session)?;
        if marginal || stats_dfdx == Some(true) {
            fit.coefs = marginal_effects(session.e_returns())
                .ok_or_else(|| SessionError::runtime(301, "marginal effects not found"))?;
        }
        let lone_stat = (single_stat_opt && sub_stat != OutregSubStat::None).then_some(sub_stat);
        if lone_stat.is_some() {
            sub_stat = OutregSubStat::None;
        }
        // Black-box Stata 19.5: a matrix that does not exist annotates nothing.
        if annotate.is_some_and(|name| session.matrix(&name).is_some()) {
            return Err(SessionError::runtime(
                198,
                "outreg, annotate() is not supported",
            ));
        }
        let stars_for = |p: f64| -> String {
            if nostars {
                return String::new();
            }
            let mut levels: Vec<(usize, f64)> = starlevels.iter().copied().enumerate().collect();
            levels.sort_by(|a, b| b.1.total_cmp(&a.1));
            let mut matched = 0usize;
            for (_, lvl) in &levels {
                if p < lvl / 100.0 {
                    matched += 1;
                }
            }
            if matched == 0 {
                String::new()
            } else if let Some(syms) = &sigsymbols {
                syms.get(matched - 1)
                    .cloned()
                    .unwrap_or_else(|| "*".repeat(matched))
            } else {
                "*".repeat(matched)
            }
        };
        let mut vars: Vec<(String, Vec<(String, String)>)> = Vec::new();
        let mut kept_coefs: Vec<&Coef> = Vec::new();
        for c in fit
            .coefs
            .iter()
            .filter(|c| !is_outreg_omitted_interaction_coef(c))
        {
            let is_cons = c.name == "_cons";
            let lone_test = matches!(
                lone_stat,
                Some(OutregSubStat::SignedT | OutregSubStat::T | OutregSubStat::P)
            );
            if is_cons && (nocons || (lone_test && keep.is_none())) {
                continue;
            }
            if let Some(k) = &keep
                && !k.iter().any(|p| coef_matches(p, &c.name))
            {
                continue;
            }
            if drop.iter().any(|p| coef_matches(p, &c.name)) {
                continue;
            }
            kept_coefs.push(c);
        }
        let bn_mins = outreg_factor_bn_first_levels(&kept_coefs);
        let custom_rnames: Option<Vec<String>> = rtitles.as_ref().map(|rt| {
            let non_empty: Vec<String> = rt
                .iter()
                .filter(|s| !s.split('\x1f').all(str::is_empty))
                .cloned()
                .collect();
            if rt.len() >= kept_coefs.len() * 2 && sub_stat != OutregSubStat::None && !nosubstat {
                (0..kept_coefs.len())
                    .map(|idx| rt.get(idx * 2).cloned().unwrap_or_default())
                    .collect()
            } else if non_empty.len() == kept_coefs.len() {
                non_empty
            } else {
                rt.clone()
            }
        });
        let mut var_is_cons = Vec::with_capacity(kept_coefs.len());
        for (idx, c) in kept_coefs.iter().enumerate() {
            let is_cons = c.name == "_cons";
            let p = p_value(&fit, c.b, c.se);
            let stars = stars_for(p);
            let bdec = bdec_list
                .as_ref()
                .and_then(|v| v.get(idx).or_else(|| v.last()).copied())
                .unwrap_or(bdec_default);
            let mut coef = fixed_signed(c.b, bdec);
            let wrap_sub = |inner: String| -> String {
                if nosubstat || lone_stat.is_some() {
                    inner
                } else if squarebrack {
                    format!("[{inner}]")
                } else {
                    format!("({inner})")
                }
            };
            let (mut sub, has_sub) = match lone_stat.unwrap_or(sub_stat) {
                OutregSubStat::None => (String::new(), false),
                OutregSubStat::Se => {
                    let sd = sub_dec_default.unwrap_or(bdec);
                    (wrap_sub(fixed_with_commas(c.se, sd)), true)
                }
                stat @ (OutregSubStat::T | OutregSubStat::SignedT) => {
                    if c.se > 0.0 && c.se.is_finite() {
                        let sd = sub_dec_default.unwrap_or(2);
                        let t = c.b / c.se;
                        let t = if stat == OutregSubStat::T { t.abs() } else { t };
                        (wrap_sub(fixed_signed(t, sd)), true)
                    } else {
                        (String::new(), false)
                    }
                }
                OutregSubStat::P => {
                    if p.is_finite() {
                        let sd = sub_dec_default.unwrap_or(2);
                        (wrap_sub(format!("{p:.sd$}")), true)
                    } else {
                        (String::new(), false)
                    }
                }
                OutregSubStat::Ci => {
                    let sd = sub_dec_default.unwrap_or(bdec);
                    let crit = critical_value(&fit, ci_level);
                    let lo = fixed_signed(c.b - crit * c.se, sd);
                    let hi = fixed_signed(c.b + crit * c.se, sd);
                    (wrap_sub(format!("{lo}{dbldiv}{hi}")), true)
                }
            };
            if lone_stat.is_some() {
                coef = std::mem::take(&mut sub);
            }
            if starloc == 1 {
                coef.push_str(&stars);
            } else if sub_stat != OutregSubStat::None && has_sub {
                sub.push_str(&stars);
            }

            let name = custom_rnames
                .as_ref()
                .and_then(|r| r.get(idx))
                .filter(|s| !s.is_empty())
                .cloned()
                .unwrap_or_else(|| {
                    let stripe = outreg_format_factor_stripe(&c.name, &bn_mins);
                    if varlabels {
                        varlabels_title(session, &stripe)
                    } else {
                        stripe
                    }
                });
            if nosubstat && sub_stat != OutregSubStat::None {
                vars.push((name, vec![(coef, String::new()), (sub, String::new())]));
            } else {
                vars.push((name, vec![(coef, sub)]));
            }
            var_is_cons.push(is_cons);
        }
        let stat_rows: Vec<Vec<String>> = if (noautosumm || nosubstat) && summstat.is_none() {
            Vec::new()
        } else {
            summstat.clone().unwrap_or_else(|| {
                if fit.r2.is_some() {
                    vec![vec!["r2".into()], vec!["N".into()]]
                } else {
                    vec![vec!["N".into()]]
                }
            })
        };
        let mut stats = Vec::new();
        for (i, row_names) in stat_rows.iter().enumerate() {
            let first_raw = row_names.first().map(String::as_str).unwrap_or("");
            let first_trimmed = first_raw.trim();
            if summstat.is_none() && e_scalar(session, first_trimmed).is_none() {
                continue;
            }
            let (tex_t, rtf_t) = if let Some(titles) = &summtitle {
                if let Some(row_titles) = titles.get(i) {
                    let mut tp = Vec::with_capacity(row_titles.len());
                    let mut rp = Vec::with_capacity(row_titles.len());
                    for cell in row_titles {
                        let (t, r) = format_outreg_stat_title_cell(cell);
                        tp.push(t);
                        rp.push(r);
                    }
                    (tp.join("\x1f"), rp.join("\x1f"))
                } else {
                    (String::new(), String::new())
                }
            } else if summstat.is_none() {
                let raw = match first_trimmed {
                    "r2" => "R2",
                    "N" => "N",
                    other => other,
                };
                format_outreg_stat_title_cell(raw)
            } else {
                let raw = outreg_proper_stat_title(first_raw);
                format_outreg_stat_title_cell(&raw)
            };
            let explicit_dec = summdec_list
                .as_ref()
                .and_then(|v| v.get(i).or_else(|| v.last()).copied());
            let mut cells = Vec::with_capacity(row_names.len());
            for raw_name in row_names {
                let name = raw_name.trim();
                let value = e_scalar(session, name);
                let text = match value {
                    None => ".".to_string(),
                    Some(value) => {
                        if let Some(d) = explicit_dec {
                            fixed_signed(value, d)
                        } else if name == "N" || value.fract() == 0.0 && value.abs() >= 1.0 {
                            fixed_signed(value, 0)
                        } else {
                            fixed_signed(value, 2)
                        }
                    }
                };
                cells.push(text);
            }
            if nosubstat && sub_stat != OutregSubStat::None && cells.len() == 1 {
                cells.push(String::new());
            }
            stats.push((tex_t, rtf_t, cells));
        }
        if !stat_rows.is_empty()
            && let Some(titles) = &summtitle
        {
            let stat_cell_cols = stat_rows.iter().map(Vec::len).max().unwrap_or(1);
            for row_titles in titles.iter().skip(stat_rows.len()) {
                let mut tp = Vec::with_capacity(row_titles.len());
                let mut rp = Vec::with_capacity(row_titles.len());
                for cell in row_titles {
                    let (t, r) = format_outreg_stat_title_cell(cell);
                    tp.push(t);
                    rp.push(r);
                }
                let mut cells = vec![String::new(); stat_cell_cols];
                if nosubstat && sub_stat != OutregSubStat::None && cells.len() == 1 {
                    cells.push(String::new());
                }
                stats.push((tp.join("\x1f"), rp.join("\x1f"), cells));
            }
        }
        let mut levels = starlevels.clone();
        levels.sort_by(|a, b| b.total_cmp(a));
        let has_stars = !nostars && (starloc == 1 || sub_stat != OutregSubStat::None);
        let legend = if !has_stars || nolegend {
            Vec::new()
        } else {
            levels
                .iter()
                .enumerate()
                .map(|(i, l)| {
                    let sym = sigsymbols
                        .as_ref()
                        .and_then(|s| s.get(i).cloned())
                        .unwrap_or_else(|| "*".repeat(i + 1));
                    (sym, l / 100.0)
                })
                .collect()
        };
        let summ_rt_cols = if stat_rows.is_empty() {
            1
        } else {
            summtitle
                .as_ref()
                .map_or(1, |st| st.iter().map(Vec::len).max().unwrap_or(1))
        };
        let rt_cols_col = rtitles
            .as_ref()
            .map_or(1, |rt| {
                rt.iter()
                    .map(|s| s.split('\x1f').count())
                    .max()
                    .unwrap_or(1)
            })
            .max(summ_rt_cols);
        let (rtitle_headers, column_titles) = if nosubstat && sub_stat != OutregSubStat::None {
            match &ctitles {
                Some(c) => {
                    let (hdrs, mut cols) =
                        split_ctitles_with_rtitle_headers(c.clone(), true, rt_cols_col, 2);
                    cols.truncate(2);
                    (hdrs, cols)
                }
                None => (Vec::new(), Vec::new()),
            }
        } else {
            match &ctitles {
                Some(c) => {
                    let (hdrs, mut cols) =
                        split_ctitles_with_rtitle_headers(c.clone(), true, rt_cols_col, 1);
                    cols.truncate(1);
                    (hdrs, cols)
                }
                None => (
                    Vec::new(),
                    vec![if varlabels {
                        variable_label(session, &fit.depvar)
                    } else {
                        fit.depvar.clone()
                    }],
                ),
            }
        };
        let extra_rows: Vec<(String, Vec<String>)> = addrows
            .into_iter()
            .map(|(lbl, mut cells)| {
                if cells.is_empty() {
                    cells.push(String::new());
                }
                if nosubstat && sub_stat != OutregSubStat::None && cells.len() == 1 {
                    cells.push(String::new());
                }
                (lbl, cells)
            })
            .collect();
        let has_cons = kept_coefs.iter().any(|c| c.name == "_cons");
        let appended_alt_sa = has_cons && extra_rows.is_empty();
        let is_side = nosubstat && sub_stat != OutregSubStat::None;
        let is_single = sub_stat == OutregSubStat::None;
        let base_styled = !is_side && !is_single;
        let var_has_sub_slot = vec![base_styled; vars.len()];
        let column = OutregTable {
            ctitles: column_titles,
            rtitle_headers,
            side: is_side,
            single_stat: is_single,
            vars,
            sub_rtitles: Vec::new(),
            var_has_sub_slot,
            var_is_cons,
            stats,
            extra_rows,
            extra_rows_untitled: false,
            appended: Vec::new(),
            legend,
            title: title.clone(),
            note: note.clone(),
            plain,
            nocenter,
            nolegend,
            coljust: coljust.clone(),
            has_row_titles: true,
            rtitle_cols: rt_cols_col,
            from_frmttable: false,
            base_styled,
            appended_alt_sa,
            merge_marker: Some((0, has_cons)),
        };
        if merge {
            let mkey = table_key(merge_name.as_deref());
            if let Some(mut base) = with_outreg_tables(|t| t.get(&mkey).cloned()) {
                base.merge(column, false);
                base
            } else {
                column
            }
        } else if append {
            let akey = table_key(append_name.as_deref());
            if let Some(mut base) = with_outreg_tables(|t| t.get(&akey).cloned()) {
                base.append_vertical(column);
                base
            } else {
                column
            }
        } else {
            column
        }
    };
    with_outreg_tables(|t| t.insert(key, table.clone()));
    if let Some(file) = file {
        let has_ext = std::path::Path::new(&file).extension().is_some();
        let path = if has_ext {
            file.clone()
        } else if tex {
            format!("{file}.tex")
        } else {
            format!("{file}.doc")
        };
        let body = if tex {
            let tex_bf = if fragment {
                TexBaseFont::default()
            } else {
                parse_basefont_tex(basefont.as_deref())?
            };
            table.to_tex(fragment, !replay, landscape, &tex_bf)
        } else {
            let rtf_bf = parse_basefont_rtf(basefont.as_deref())?;
            table.to_rtf(!replay, landscape, &rtf_bf)
        };
        let resolved = session.resolve_write_path(&path)?;
        if session.fs_exists(&resolved) && !replace && !merge && !append && !replay {
            return Err(SessionError::runtime(
                602,
                format!("file {path} already exists"),
            ));
        }
        write_confined(session, &path, body.as_bytes(), WriteMode::Truncate)?;
    }
    if !nodisplay {
        table.display(session);
    }
    Ok(())
}

/// Parse a `frmttable` 2D decimal grid like `2,3 \ 4,5` or `3`.
fn sdec_grid_option(opt: &ParsedOption) -> Result<Vec<Vec<usize>>, SessionError> {
    let raw = option_text(opt);
    let mut rows = Vec::new();
    for row_str in raw.split('\\') {
        let mut row = Vec::new();
        for tok in row_str.split(|c: char| c.is_whitespace() || c == ',') {
            let tok = tok.trim();
            if tok.is_empty() {
                continue;
            }
            let v = tok
                .parse::<f64>()
                .ok()
                .filter(|v| *v >= 0.0 && v.fract() == 0.0 && *v <= 15.0)
                .map(|v| v as usize)
                .ok_or_else(|| SessionError::syntax(format!("option {}() invalid", opt.name)))?;
            row.push(v);
        }
        if !row.is_empty() {
            rows.push(row);
        }
    }
    if rows.is_empty() {
        return Err(SessionError::syntax(format!(
            "option {}() invalid",
            opt.name
        )));
    }
    Ok(rows)
}

/// Execute `frmttable [using filename] [, statmat(M) substat(#) sdec(...) store/merge/append/replay/clear tex fragment replace ...]`.
#[allow(clippy::too_many_lines)]
pub fn exec_frmttable(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let (_varlist, file) = split_using(main);
    let mut statmat: Option<String> = None;
    let mut substat: usize = 0;
    let mut sdec_grid: Option<Vec<Vec<usize>>> = None;
    let mut store_name: Option<String> = None;
    let mut merge = false;
    let mut merge_name: Option<String> = None;
    let mut append = false;
    let mut append_name: Option<String> = None;
    let mut replay = false;
    let mut replay_name: Option<String> = None;
    let mut clear = false;
    let mut clear_name: Option<String> = None;
    let mut replace = false;
    let mut tex = false;
    let mut fragment = false;
    let mut landscape = false;
    let mut nodisplay = false;
    let mut plain = false;
    let mut nocenter = false;
    let mut nolegend = false;
    let mut coljust: Option<String> = None;
    let mut squarebrack = false;
    let mut varlabels = false;
    let mut ctitles_rows: Option<Vec<Vec<String>>> = None;
    let mut rtitles: Option<Vec<String>> = None;
    let mut title: Option<String> = None;
    let mut note: Option<String> = None;
    let mut basefont: Option<String> = None;
    let mut addrows: Vec<(String, Vec<String>)> = Vec::new();
    let mut annotate_mat: Option<String> = None;
    let mut asymbols: Vec<String> = Vec::new();
    for opt in parse_options(opts_raw)? {
        let lower = opt.name.to_ascii_lowercase();
        let has_arg = opt.arg.is_some();
        match lower.as_str() {
            "statmat" | "statm" | "statma" if has_arg => statmat = Some(option_text(&opt)),
            "substat" | "subs" | "subst" | "substa" if has_arg => {
                substat = int_option(&opt)?;
            }
            "sdec" | "sd" | "sde" if has_arg => sdec_grid = Some(sdec_grid_option(&opt)?),
            "store" | "stor" | "sto" if has_arg => store_name = Some(option_text(&opt)),
            "merge" | "mer" | "merg" | "addtable" => {
                merge = true;
                if has_arg {
                    merge_name = Some(option_text(&opt));
                }
            }
            "append" | "app" | "appe" | "appen" => {
                append = true;
                if has_arg {
                    append_name = Some(option_text(&opt));
                }
            }
            "replay" | "re" | "rep" => {
                replay = true;
                if has_arg {
                    replay_name = Some(option_text(&opt));
                }
            }
            "clear" | "cl" | "cle" | "clea" => {
                clear = true;
                if has_arg {
                    clear_name = Some(option_text(&opt));
                }
            }
            "replace" | "repl" | "repla" | "replac" => replace = true,
            "tex" => tex = true,
            "fragment" | "frag" | "fr" | "fra" => fragment = true,
            "landscape" | "land" | "la" => landscape = true,
            "nodisplay" | "nodisp" => nodisplay = true,
            "plain" => plain = true,
            "nocenter" => nocenter = true,
            "nolegend" => nolegend = true,
            "coljust" if has_arg => coljust = Some(option_text(&opt)),
            "squarebrack" | "squarebrac" | "squarebra" | "squarebr" | "squareb" | "square"
            | "squar" | "squa" | "squ" | "sq" => squarebrack = true,
            "ctitles" | "ctitle" | "ct" | "cti" if has_arg => {
                ctitles_rows = Some(split_matrix_string(&opt.arg.clone().unwrap_or_default()));
            }
            "rtitles" | "rtitle" | "rt" | "rti" if has_arg => {
                let mat = split_matrix_string(&opt.arg.clone().unwrap_or_default());
                rtitles = Some(mat.into_iter().map(|r| r.join("\x1f")).collect());
            }
            "title" | "ti" | "tit" | "titl" if has_arg => title = Some(option_text(&opt)),
            "note" | "no" | "not" if has_arg => note = parse_outreg_note_opt(&opt),
            "addrows" | "addrow" | "addr" if has_arg => {
                for row in split_matrix_string(&opt.arg.clone().unwrap_or_default()) {
                    if let Some((first, rest_cells)) = row.split_first() {
                        addrows.push((first.clone(), rest_cells.to_vec()));
                    }
                }
            }
            "annotate" | "ann" if has_arg => annotate_mat = Some(option_text(&opt)),
            "asymbol" | "asym" if has_arg => {
                asymbols = split_list(&opt.arg.clone().unwrap_or_default(), &[',', '\\']);
            }
            "basefont" | "basefon" | "basefo" | "basef" | "base" | "bas" | "ba" if has_arg => {
                basefont = opt.arg.clone();
            }
            "varlabels" | "varlabel" | "varlabe" | "varlab" | "varla" | "varl" | "var" | "va" => {
                varlabels = true;
            }
            "dbldiv" | "hlines" | "vlines" | "hlstyle" | "vlstyle" | "colwidth" | "titlfont"
            | "statfont" | "notefont" | "spacebef" | "spaceaft" | "blankrows" | "rtitles"
            | "rtitle" => {}
            _ => {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }

    let table_key = |name: Option<&str>| -> String {
        match name.map(str::trim).filter(|s| !s.is_empty()) {
            Some(n) => format!("{}:{n}", session.incarnation_id()),
            None => session.incarnation_id().to_string(),
        }
    };
    let save_key = table_key(
        store_name
            .as_deref()
            .or(merge_name.as_deref())
            .or(append_name.as_deref())
            .or(replay_name.as_deref()),
    );
    if clear {
        let ckey = table_key(clear_name.as_deref());
        with_outreg_tables(|t| t.remove(&ckey));
        if file.is_none() && !replay && statmat.is_none() {
            return Ok(());
        }
    }

    let build_from_statmat = |mat_name: &str| -> Result<OutregTable, SessionError> {
        let m = session
            .matrix(mat_name)
            .ok_or_else(|| SessionError::runtime(111, format!("matrix {mat_name} not found")))?
            .clone();
        let ann = annotate_mat
            .as_deref()
            .and_then(|an| session.matrix(an).cloned());
        let stride = substat + 1;
        let logical_cols = if stride > 1 && m.cols >= stride {
            m.cols / stride
        } else {
            m.cols
        };
        let dec_at = |r: usize, sub_idx: usize, lc: usize| -> usize {
            if let Some(grid) = &sdec_grid {
                let phys_row = r * stride + sub_idx;
                let row_idx = if substat >= 1 && grid.len() == stride {
                    phys_row % stride
                } else {
                    phys_row.min(grid.len() - 1)
                };
                let row = &grid[row_idx];
                row[lc.min(row.len() - 1)]
            } else {
                2
            }
        };
        let fmt_cell = |r: usize, c: usize, sub_idx: usize, lc: usize, wrap_sub: bool| -> String {
            let cell = m.values.get(r * m.cols + c);
            let Some(MatrixCell::Finite(v)) = cell else {
                return String::new();
            };
            let d = dec_at(r, sub_idx, lc);
            let mut txt = fixed_signed(*v, d);
            if wrap_sub {
                txt = if squarebrack {
                    format!("[{txt}]")
                } else {
                    format!("({txt})")
                };
            }
            if let Some(am) = &ann
                && r < am.rows
                && c < am.cols
                && let Some(MatrixCell::Finite(code)) = am.values.get(r * am.cols + c)
            {
                let idx = *code as isize;
                if idx > 0
                    && let Some(sym) = asymbols.get((idx - 1) as usize)
                {
                    txt.push_str(sym);
                }
            }
            txt
        };
        let has_roweq = rtitles.is_none()
            && m.row_stripes
                .iter()
                .take(m.rows)
                .any(|(eq, _)| !eq.is_empty() && eq != "_");
        let mut vars: Vec<(String, Vec<(String, String)>)> = Vec::with_capacity(m.rows);
        let mut sub_rtitles: Vec<String> = Vec::with_capacity(m.rows);
        let mut prev_eq = String::new();
        for r in 0..m.rows {
            let mut sub_rname = String::new();
            let titled = |name: &str| {
                if varlabels {
                    varlabels_title(session, name)
                } else {
                    name.to_string()
                }
            };
            let rname = if let Some(rt) = &rtitles {
                if substat >= 1 {
                    sub_rname = rt.get(r * stride + 1).cloned().unwrap_or_default();
                    rt.get(r * stride).cloned().unwrap_or_default()
                } else {
                    rt.get(r).cloned().unwrap_or_default()
                }
            } else if has_roweq {
                let (eq, name) = m
                    .row_stripes
                    .get(r)
                    .map(|(e, n)| (e.trim(), n.trim()))
                    .unwrap_or(("", ""));
                let clean_eq = if eq == "_" { "" } else { eq };
                let col0 = if clean_eq == prev_eq { "" } else { clean_eq };
                prev_eq.clear();
                prev_eq.push_str(clean_eq);
                format!("{col0}\x1f{}", titled(name))
            } else {
                m.row_stripes
                    .get(r)
                    .map(|(_, n)| titled(n.trim()))
                    .unwrap_or_default()
            };
            let mut row_cells = Vec::with_capacity(logical_cols);
            for lc in 0..logical_cols {
                if substat == 0 || m.cols < stride {
                    row_cells.push((fmt_cell(r, lc, 0, lc, false), String::new()));
                } else {
                    let main_c = lc * stride;
                    let sub_c = main_c + 1;
                    row_cells.push((
                        fmt_cell(r, main_c, 0, lc, false),
                        fmt_cell(r, sub_c, 1, lc, true),
                    ));
                }
            }
            vars.push((rname, row_cells));
            sub_rtitles.push(sub_rname);
        }
        // Black-box Stata 19.5 (`frmttable`): omits the row-title column iff the first matrix
        // row name is the default `r1` (and neither `rtitles()` nor row equations are present).
        let has_custom_rownames = rtitles.is_none()
            && !has_roweq
            && m.row_stripes
                .first()
                .map(|(_, n)| n.trim())
                .is_some_and(|n| !n.is_empty() && n != "r1");
        let has_rt = rtitles.is_some() || has_roweq || has_custom_rownames;
        let rt_cols_val = if has_roweq {
            2
        } else if has_rt {
            rtitles.as_ref().map_or(1, |rt| {
                rt.iter()
                    .map(|s| s.split('\x1f').count())
                    .max()
                    .unwrap_or(1)
            })
        } else {
            0
        };
        let (rtitle_headers, col_titles) = if let Some(ct_rows) = &ctitles_rows {
            let last = ct_rows.last().cloned().unwrap_or_default();
            split_ctitles_with_rtitle_headers(last, has_rt, rt_cols_val, logical_cols)
        } else {
            (Vec::new(), Vec::new())
        };
        let extra_rows: Vec<(String, Vec<String>)> = addrows
            .iter()
            .map(|(lbl, cells)| {
                let mut c = cells.clone();
                let target = if has_rt {
                    logical_cols
                } else {
                    logical_cols.saturating_sub(1)
                };
                if c.len() < target {
                    c.resize(target, String::new());
                }
                (lbl.clone(), c)
            })
            .collect();
        let appended_alt_sa = extra_rows.is_empty();
        let merge_marker = if extra_rows.is_empty() {
            None
        } else {
            Some((0, false))
        };
        let extra_rows_untitled = !has_rt && !extra_rows.is_empty();
        let base_styled = substat != 0;
        let var_has_sub_slot = vec![base_styled; vars.len()];
        let var_is_cons = vec![false; vars.len()];
        Ok(OutregTable {
            ctitles: col_titles,
            rtitle_headers,
            side: false,
            single_stat: substat == 0,
            vars,
            sub_rtitles,
            var_has_sub_slot,
            var_is_cons,
            stats: Vec::new(),
            extra_rows,
            extra_rows_untitled,
            appended: Vec::new(),
            legend: Vec::new(),
            title: title.clone(),
            note: note.clone(),
            plain,
            nocenter,
            nolegend,
            coljust: coljust.clone(),
            has_row_titles: has_rt,
            rtitle_cols: rt_cols_val,
            from_frmttable: true,
            base_styled,
            appended_alt_sa,
            merge_marker,
        })
    };

    let table = if let Some(mname) = &statmat {
        let col = build_from_statmat(mname)?;
        if merge {
            let mkey = table_key(merge_name.as_deref());
            if let Some(mut base) = with_outreg_tables(|t| t.get(&mkey).cloned()) {
                base.merge(col, false);
                base
            } else {
                col
            }
        } else if append {
            let akey = table_key(append_name.as_deref());
            if let Some(mut base) = with_outreg_tables(|t| t.get(&akey).cloned()) {
                base.append_vertical(col);
                base
            } else {
                col
            }
        } else {
            col
        }
    } else if replay {
        let rkey = table_key(replay_name.as_deref());
        let mut base = with_outreg_tables(|t| t.get(&rkey).cloned())
            .ok_or_else(|| SessionError::runtime(198, "no frmttable table to replay"))?;
        if merge {
            let mkey = table_key(merge_name.as_deref());
            if let Some(other) = with_outreg_tables(|t| t.get(&mkey).cloned()) {
                base.merge(other, true);
            }
        } else if append {
            let akey = table_key(append_name.as_deref());
            if let Some(other) = with_outreg_tables(|t| t.get(&akey).cloned()) {
                base.append_vertical(other);
            }
        }
        if let Some(rt) = &rtitles {
            base.apply_rtitles(rt);
        }
        if !addrows.is_empty() {
            if !base.has_row_titles && base.extra_rows.is_empty() {
                base.extra_rows_untitled = true;
            }
            let nc = base.n_cols().max(1);
            let target = if base.extra_rows_untitled {
                nc.saturating_sub(1)
            } else {
                nc
            };
            for (lbl, mut cells) in addrows {
                if cells.len() < target {
                    cells.resize(target, String::new());
                }
                base.extra_rows.push((lbl, cells));
            }
            if base.merge_marker.is_none() {
                base.merge_marker = Some((0, false));
            }
        }
        if let Some(ct_rows) = &ctitles_rows {
            let nc = base.n_cols();
            let rt_c = base.rtitle_cols.max(1);
            let last = ct_rows.last().cloned().unwrap_or_default();
            let (hdrs, cols) =
                split_ctitles_with_rtitle_headers(last, base.has_row_titles, rt_c, nc);
            base.rtitle_headers = hdrs;
            if !cols.is_empty() {
                base.ctitles = cols;
            }
        }
        if let Some(t) = &title {
            base.title = Some(t.clone());
        }
        if let Some(n) = &note {
            base.legend.clear();
            base.note = Some(n.clone());
        }
        base.plain = plain;
        base.nocenter = nocenter;
        if coljust.is_some() {
            base.coljust = coljust.clone();
        }
        base
    } else if merge || append {
        let mkey = table_key(if merge {
            merge_name.as_deref()
        } else {
            append_name.as_deref()
        });
        let mut base = with_outreg_tables(|t| t.get(&mkey).cloned())
            .ok_or_else(|| SessionError::runtime(198, "no frmttable table found"))?;
        if let Some(rt) = &rtitles {
            base.apply_rtitles(rt);
        }
        if !addrows.is_empty() {
            if !base.has_row_titles && base.extra_rows.is_empty() {
                base.extra_rows_untitled = true;
            }
            let nc = base.n_cols().max(1);
            let target = if base.extra_rows_untitled {
                nc.saturating_sub(1)
            } else {
                nc
            };
            for (lbl, mut cells) in addrows {
                if cells.len() < target {
                    cells.resize(target, String::new());
                }
                base.extra_rows.push((lbl, cells));
            }
            if base.merge_marker.is_none() {
                base.merge_marker = Some((0, false));
            }
        }
        if let Some(ct_rows) = &ctitles_rows {
            let nc = base.n_cols();
            let rt_c = base.rtitle_cols.max(1);
            let last = ct_rows.last().cloned().unwrap_or_default();
            let (hdrs, cols) =
                split_ctitles_with_rtitle_headers(last, base.has_row_titles, rt_c, nc);
            base.rtitle_headers = hdrs;
            if !cols.is_empty() {
                base.ctitles = cols;
            }
        }
        if let Some(t) = &title {
            base.title = Some(t.clone());
        }
        if let Some(n) = &note {
            base.legend.clear();
            base.note = Some(n.clone());
        }
        base.plain = plain;
        base.nocenter = nocenter;
        if coljust.is_some() {
            base.coljust = coljust.clone();
        }
        base
    } else {
        return Err(SessionError::syntax(
            "frmttable requires statmat() or replay",
        ));
    };

    with_outreg_tables(|t| t.insert(save_key, table.clone()));
    if let Some(file) = file {
        let has_ext = std::path::Path::new(&file).extension().is_some();
        let path = if has_ext {
            file.clone()
        } else if tex {
            format!("{file}.tex")
        } else {
            format!("{file}.doc")
        };
        let body = if tex {
            let tex_bf = if fragment {
                TexBaseFont::default()
            } else {
                parse_basefont_tex(basefont.as_deref())?
            };
            table.to_tex(fragment, false, landscape, &tex_bf)
        } else {
            let rtf_bf = parse_basefont_rtf(basefont.as_deref())?;
            table.to_rtf(false, landscape, &rtf_bf)
        };
        let resolved = session.resolve_write_path(&path)?;
        if session.fs_exists(&resolved) && !replace && !merge && !append && !replay {
            return Err(SessionError::runtime(
                602,
                format!("file {path} already exists"),
            ));
        }
        write_confined(session, &path, body.as_bytes(), WriteMode::Truncate)?;
    }
    if !nodisplay {
        table.display(session);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_format_matches_outreg2_rule() {
        assert_eq!(auto_format(0.2764, 3), "0.276");
        assert_eq!(auto_format(1.255_465, 3), "1.255");
        assert_eq!(auto_format(0.000_286_4, 3), "0.000286");
        assert_eq!(auto_format(6.79e-5, 3), "6.79e-05");
        assert_eq!(auto_format(-7_019.57, 3), "-7,020");
        assert_eq!(auto_format(1_493.85, 3), "1,494");
        assert_eq!(auto_format(0.089_04, 3), "0.0890");
        assert_eq!(auto_format(13.4567, 3), "13.46");
        assert_eq!(auto_format(0.000_29, 2), "0.00029");
        assert_eq!(auto_format(-1.0 + 4e-11, 3), "-1");
        assert_eq!(auto_format(-1.0 + 6e-11, 3), "-1.000");
        assert_eq!(auto_format(1.0 + 5e-11, 3), "1.000");
        assert_eq!(auto_format(1e6 + 4e-11, 3), "1,000,000");
        assert_eq!(auto_format(1e6 + 6e-11, 3), "1.000e+06");
        assert_eq!(auto_format(-1e6 - 4e-11, 3), "-1,000,000");
        assert_eq!(auto_format(-1e6 - 6e-11, 3), "-1.000e+06");
    }

    #[test]
    fn fixed_with_commas_groups_thousands() {
        assert_eq!(fixed_with_commas(-7_019.569_78, 5), "-7,019.56978");
        assert_eq!(fixed_with_commas(30.0, 0), "30");
        assert_eq!(fixed_with_commas(-0.0001, 2), "0.00");
        assert_eq!(fixed_with_commas(1_234_567.0, 0), "1,234,567");
    }

    #[test]
    fn txt_round_trips_for_append() {
        let table = Table2 {
            title: Some("T".into()),
            labels: true,
            ctitles: vec!["y".into()],
            vars: vec![
                (
                    "x1".into(),
                    "First".into(),
                    vec![("0.1".into(), "(0.2)".into())],
                ),
                (
                    "Constant".into(),
                    "Constant".into(),
                    vec![("1".into(), "(2)".into())],
                ),
            ],
            stats: vec![("Observations".into(), vec!["30".into()])],
            notes: vec!["note".into()],
            ..Default::default()
        };
        let parsed = Table2::parse_txt(&table.to_txt()).expect("parse");
        assert_eq!(parsed.title.as_deref(), Some("T"));
        assert!(parsed.labels);
        assert_eq!(parsed.vars.len(), 2);
        assert_eq!(parsed.stats.len(), 1);
    }

    #[test]
    fn split_using_extracts_target() {
        assert_eq!(
            split_using("x1 using \"a b/t1\""),
            ("x1".to_string(), Some("a b/t1".to_string()))
        );
        assert_eq!(
            split_using("using t1"),
            (String::new(), Some("t1".to_string()))
        );
    }

    /// The rows `outreg2, e(all)` prints: `e(N)` has its own row.
    fn e_all_rows(session: &StataSession) -> Vec<String> {
        let mut list = e_scalar_list(session.e_returns());
        list.retain(|name| name != "N");
        list
    }

    #[test]
    fn outreg2_eall_nbreg_robust_order_matches_stata() {
        let dir = tempfile::tempdir().unwrap();
        let mut session = StataSession::new(dir.path());
        session.e_returns_mut().set_macro("cmd", "nbreg");
        for &(k, v) in &[
            ("N", 100.0),
            ("rank", 3.0),
            ("ic", 4.0),
            ("k", 4.0),
            ("k_eq", 2.0),
            ("noconstant", 0.0),
            ("consonly", 0.0),
            ("k_dv", 1.0),
            ("converged", 1.0),
            ("rc", 0.0),
            ("k_autoCns", 0.0),
            ("ll", -120.0),
            ("k_eq_model", 1.0),
            ("ll_0", -140.0),
            ("rank0", 2.0),
            ("df_m", 2.0),
            ("chi2", 25.0),
            ("p", 0.001),
            ("r2_p", 0.14),
            ("k_aux", 1.0),
            ("alpha", 0.5),
        ] {
            session
                .e_returns_mut()
                .set_scalar(k, crate::session::StataScalar::Float(v));
        }
        assert_eq!(
            e_all_rows(&session),
            vec![
                "k_aux",
                "r2_p",
                "p",
                "chi2",
                "df_m",
                "rank0",
                "ll_0",
                "k_eq_model",
                "ll",
                "k_autoCns",
                "rc",
                "converged",
                "k_dv",
                "consonly",
                "noconstant",
                "k_eq",
                "k",
                "ic",
                "rank",
                "alpha",
            ]
        );
        // `noconstant` or constant-only `nbreg, vce(robust)` posts `alpha` ahead of `k_aux`.
        session
            .e_returns_mut()
            .set_scalar("noconstant", crate::session::StataScalar::Float(1.0));
        assert_eq!(
            e_all_rows(&session),
            vec![
                "alpha",
                "k_aux",
                "r2_p",
                "p",
                "chi2",
                "df_m",
                "rank0",
                "ll_0",
                "k_eq_model",
                "ll",
                "k_autoCns",
                "rc",
                "converged",
                "k_dv",
                "consonly",
                "noconstant",
                "k_eq",
                "k",
                "ic",
                "rank",
            ]
        );
        // Clustered `nbreg, nocons` also places `alpha, k_aux` ahead of `r2_p..N_clust..rank`.
        session
            .e_returns_mut()
            .set_scalar("N_clust", crate::session::StataScalar::Float(10.0));
        assert_eq!(
            e_all_rows(&session),
            vec![
                "alpha",
                "k_aux",
                "r2_p",
                "p",
                "chi2",
                "df_m",
                "rank0",
                "ll_0",
                "k_eq_model",
                "ll",
                "N_clust",
                "k_autoCns",
                "rc",
                "converged",
                "k_dv",
                "consonly",
                "noconstant",
                "k_eq",
                "k",
                "ic",
                "rank",
            ]
        );
        // Fallback via `e(b)` stripes when `noconstant`/`consonly` scalars are absent.
        let mut s_fb = StataSession::new(dir.path());
        s_fb.e_returns_mut().set_macro("cmd", "nbreg");
        for &(k, v) in &[
            ("N", 100.0),
            ("rank", 2.0),
            ("ll", -120.0),
            ("p", 0.001),
            ("r2_p", 0.14),
            ("k_aux", 1.0),
            ("alpha", 0.5),
        ] {
            s_fb.e_returns_mut()
                .set_scalar(k, crate::session::StataScalar::Float(v));
        }
        let b_nocons = crate::session::StataMatrix {
            rows: 1,
            cols: 2,
            values: vec![
                crate::session::MatrixCell::Finite(0.3),
                crate::session::MatrixCell::Finite(-0.5),
            ],
            row_stripes: vec![(String::new(), "y1".into())],
            col_stripes: vec![("cnt".into(), "x1".into()), ("/".into(), "lnalpha".into())],
            notes: Default::default(),
        };
        s_fb.e_returns_mut().set_matrix("b", b_nocons);
        assert_eq!(
            e_all_rows(&s_fb),
            vec!["alpha", "k_aux", "r2_p", "p", "ll", "rank"]
        );
        // `nbreg, dispersion(constant)` posts `delta` in the exact `alpha` slot.
        let mut s_dc = StataSession::new(dir.path());
        s_dc.e_returns_mut().set_macro("cmd", "nbreg");
        for &(k, v) in &[
            ("N", 100.0),
            ("rank", 3.0),
            ("ll", -120.0),
            ("p", 0.001),
            ("chi2_c", 4.2),
            ("ll_c", -122.1),
            ("r2_p", 0.14),
            ("k_aux", 1.0),
            ("delta", 0.5),
            ("noconstant", 0.0),
        ] {
            s_dc.e_returns_mut()
                .set_scalar(k, crate::session::StataScalar::Float(v));
        }
        assert_eq!(
            e_all_rows(&s_dc),
            vec![
                "chi2_c",
                "ll_c",
                "p",
                "ll",
                "noconstant",
                "rank",
                "delta",
                "k_aux",
                "r2_p"
            ]
        );
        s_dc.e_returns_mut()
            .set_scalar("noconstant", crate::session::StataScalar::Float(1.0));
        assert_eq!(
            e_all_rows(&s_dc),
            vec![
                "k_aux",
                "r2_p",
                "chi2_c",
                "ll_c",
                "p",
                "ll",
                "noconstant",
                "rank",
                "delta"
            ]
        );
    }
}
