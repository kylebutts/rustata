//! Clean-room native Rust factorial, nested, and continuous ANOVA (`anova`).
//!
//! Supports:
//! - `anova depvar [termlist] [if] [in] [aweight|fweight] [, partial sequential noconstant dropemptycells level(#) ...]`
//! - Stata 11+ factor-variable ANOVA syntax: bare variables default to factors (`i.`), continuous
//!   variables use `c.`, interactions `#` / full factorials `##`, nesting `|` (`b|a`, `c|b|a`,
//!   `c|a#b`), and custom error-term dividers `/` (`a / b|a`, `a b / c|a#b`, `a / b|a / c|b|a`)
//! - Exact Type III (`partial`, default) Sums of Squares via Goodnight's (1980) estimable-function
//!   projection (exact on balanced, unbalanced, missing-cell, nested, and continuous-interaction
//!   models) and exact Type I (`sequential`) Sums of Squares
//! - Full postestimation parity: `anova` replay, `regress` replay (keeping `e(cmd) == "anova"`),
//!   `test term` & `test term / errterm`, `predict` (`regres_p`), `margins`, and `mfx`
//! - Fails closed (`r(199)`) on unsupported options (`repeated()`, `bse()`, `bseunit()`).

use std::collections::{BTreeMap, BTreeSet};
use std::f64::consts::PI;
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use crate::commands::{extract_if_in, split_options};
use crate::dataset::ColumnData;
use crate::dataset::ts_ops::with_ts_columns;
use crate::estimation::estimability::{DesignAliasSnapshot, DesignAliases};
use crate::estimation::factor::{FittedColumnSpec, FittedComponent, FittedDesignSpec, LevelTag};
use crate::estimation::fixreg_bridge::extract_numeric_cow;
use crate::estimation::ml_common::{abbrev, cross, put, put_macros, put_weight_macros};
use crate::estimation::result::{
    DEFAULT_CONFIDENCE_LEVEL, DisplayOptions, EstimationResult, PredictionLink,
    abbreviated_display_option,
};
use crate::estimation::sample::{
    SampleRoleSpec, WeightKind, build_estimation_sample, extract_weight_clause_with_default,
};
use crate::runtime::ado_loader::split_option_tokens;
use crate::session::{SessionError, StataScalar, StataSession};

mod covariates;
mod wide;

use covariates::{FewRows, UsedColumn};
use rustata_mata::elimination::{self, Pivot, Wanted};

/// From this many steps (rows times squared columns) on, the design is fitted by [`wide`]. Below it
/// a fit takes a few hundredths of a second.
const WIDE_STEPS: usize = 10_000_000;

/// Finding the rows with an equal design does not pay for a design with fewer columns.
const WIDE_COLUMNS: usize = 16;

/// From this many degrees of freedom on, a Wald statistic is computed without an inverse matrix.
const WALD_WITHOUT_INVERSE: usize = 128;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum AnovaBaseSpec {
    Default,
    Level(i64),
    First,
    Last,
    Freq,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct AnovaAtom {
    var: String,
    is_continuous: bool,
    base_spec: AnovaBaseSpec,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct AnovaTerm {
    /// Atoms in display/expansion order (`a`, `b` for `a#b` or `b`, `a` for `b|a`).
    atoms: Vec<AnovaAtom>,
    /// Separator between `atoms[i]` and `atoms[i+1]` (`'#'` or `'|'`).
    seps: Vec<char>,
    /// Canonical Stata `e(term_k)` name (`"a"`, `"x"`, `"a#b"`, `"b|a"`, `"a#x"`).
    name: String,
    /// Optional error term index (assigned by `/`).
    error_term: Option<usize>,
    /// True when this term is the terminal denominator after `/` (gets missing `e(F_k)`).
    is_terminal_error: bool,
}

/// Compact O(p^2) postestimation state stored on `EstimationResult` for `anova` so `test` never
/// re-reads or re-fits against the live dataset (survives `sort`, `replace`, `drop`, `expand`,
/// `clear`, `rename`, `estimates store`/`restore`, and `estimates save`/`use`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AnovaTestState {
    varnames: Vec<String>,
    terms: Vec<AnovaTerm>,
    has_const: bool,
    p_raw: usize,
    term_raw_indices: Vec<Vec<usize>>,
    col_active: Vec<bool>,
    col_dropped_collinear: Vec<bool>,
    #[serde(with = "crate::session::json_form::numbers")]
    raw_scales: Vec<f64>,
    kept_raw_set: BTreeSet<usize>,
    #[serde(with = "crate::session::json_form::numbers")]
    b_raw: Vec<f64>,
    #[serde(with = "crate::session::json_form::numbers")]
    ginv_raw: Vec<f64>,
    #[serde(with = "crate::session::json_form::number_rows")]
    r0: Vec<Vec<f64>>,
    #[serde(with = "crate::session::json_form::numbers")]
    col_norms: Vec<f64>,
}

impl AnovaTerm {
    /// True iff `self` strictly contains `other` in Stata/Goodnight Type III ANOVA:
    /// both terms have the exact same set of unique continuous variable names, and `self`'s
    /// set of unique factor variable names is a strict superset of `other`'s.
    fn strictly_contains(&self, other: &Self) -> bool {
        let mut self_fac: BTreeSet<&str> = BTreeSet::new();
        let mut self_cont: BTreeSet<&str> = BTreeSet::new();
        for a in &self.atoms {
            if a.is_continuous {
                self_cont.insert(a.var.as_str());
            } else {
                self_fac.insert(a.var.as_str());
            }
        }
        let mut other_fac: BTreeSet<&str> = BTreeSet::new();
        let mut other_cont: BTreeSet<&str> = BTreeSet::new();
        for a in &other.atoms {
            if a.is_continuous {
                other_cont.insert(a.var.as_str());
            } else {
                other_fac.insert(a.var.as_str());
            }
        }
        self_cont == other_cont
            && self_fac.len() > other_fac.len()
            && other_fac.is_subset(&self_fac)
    }
}

fn resolve_anova_var(session: &StataSession, raw: &str) -> Result<String, SessionError> {
    let idx = crate::commands::abbreviated_variable_index(session.dataset(), raw)?;
    Ok(session.dataset().variables()[idx].name.clone())
}

fn resolve_anova_var_from_names(varnames: &[String], raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(exact) = varnames.iter().find(|v| v.as_str() == t) {
        return Some(exact.clone());
    }
    let mut matches = varnames.iter().filter(|v| v.starts_with(t));
    let first = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(first.clone())
}

fn parse_anova_base_prefix(pl: &str) -> Option<AnovaBaseSpec> {
    if pl == "i" {
        return Some(AnovaBaseSpec::Default);
    }
    let rest = pl.strip_prefix("ib").or_else(|| pl.strip_prefix('b'))?;
    if rest == "n" || rest == "none" {
        Some(AnovaBaseSpec::None)
    } else if rest == "first" || rest == "(first)" {
        Some(AnovaBaseSpec::First)
    } else if rest == "last" || rest == "(last)" {
        Some(AnovaBaseSpec::Last)
    } else if rest == "freq" || rest == "frequent" || rest == "(freq)" || rest == "(frequent)" {
        Some(AnovaBaseSpec::Freq)
    } else if let Ok(v) = rest.parse::<i64>() {
        Some(AnovaBaseSpec::Level(v))
    } else {
        None
    }
}

fn parse_anova_atom_with(
    resolve_var: &dyn Fn(&str) -> Result<String, SessionError>,
    raw: &str,
) -> Result<AnovaAtom, SessionError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SessionError::runtime(198, "invalid anova term"));
    }
    if let Some((prefix, var_raw)) = trimmed.split_once('.') {
        let pl = prefix.to_ascii_lowercase();
        if pl == "c" {
            let var = resolve_var(var_raw.trim())?;
            return Ok(AnovaAtom {
                var,
                is_continuous: true,
                base_spec: AnovaBaseSpec::Default,
            });
        }
        if let Some(base_spec) = parse_anova_base_prefix(&pl) {
            let var = resolve_var(var_raw.trim())?;
            return Ok(AnovaAtom {
                var,
                is_continuous: false,
                base_spec,
            });
        }
        return Err(SessionError::not_implemented(format!(
            "anova factor/time-series operator `{trimmed}`"
        )));
    }
    let var = resolve_var(trimmed)?;
    Ok(AnovaAtom {
        var,
        is_continuous: false,
        base_spec: AnovaBaseSpec::Default,
    })
}

fn canonical_term_name(atoms: &[AnovaAtom], seps: &[char]) -> String {
    // Black-box Stata 19.5: pure `#` interactions order factor atoms before continuous atoms
    // (`c.x#a` -> `a#x`), while nested `|` expressions preserve their explicit order (`b|a`).
    if !seps.contains(&'|') && atoms.len() > 1 {
        let mut ordered: Vec<&AnovaAtom> = atoms.iter().collect();
        ordered.sort_by_key(|a| u8::from(a.is_continuous));
        return ordered
            .iter()
            .map(|a| a.var.as_str())
            .collect::<Vec<_>>()
            .join("#");
    }
    let mut s = String::new();
    for (i, a) in atoms.iter().enumerate() {
        if i > 0 {
            s.push(seps[i - 1]);
        }
        s.push_str(&a.var);
    }
    s
}

/// Factor-first normalized ANOVA term builder: factor atoms stay in order separated by their
/// `#`/`|` operators, followed by continuous atoms joined with `#`. Black-box StataNow/SE 19.5
/// rejects `|` only when either operand has zero factor atoms (`c.x|a`, `b|c.x#c`, `a|(b##c.x)`),
/// while accepting mixed terms like `c.x##(b|c)`, `c.x#b|c`, and `a|(b#c.x)` as `b|c#c.x` /
/// `a|b#c.x`.
#[derive(Debug, Clone)]
struct AnovaAtomParts {
    factors: Vec<AnovaAtom>,
    factor_seps: Vec<char>,
    conts: Vec<AnovaAtom>,
}

impl AnovaAtomParts {
    fn single(atom: AnovaAtom) -> Self {
        if atom.is_continuous {
            Self {
                factors: Vec::new(),
                factor_seps: Vec::new(),
                conts: vec![atom],
            }
        } else {
            Self {
                factors: vec![atom],
                factor_seps: Vec::new(),
                conts: Vec::new(),
            }
        }
    }

    fn combine(&self, op: char, rhs: &Self, context: &str) -> Result<Self, SessionError> {
        if op == '|' && (self.factors.is_empty() || rhs.factors.is_empty()) {
            return Err(SessionError::runtime(
                198,
                format!("continuous variable not allowed in nested term `{context}`"),
            ));
        }
        let mut factors = self.factors.clone();
        factors.extend(rhs.factors.iter().cloned());
        let mut factor_seps = self.factor_seps.clone();
        if !self.factors.is_empty() && !rhs.factors.is_empty() {
            factor_seps.push(op);
        }
        factor_seps.extend(rhs.factor_seps.iter().copied());
        let mut conts = self.conts.clone();
        conts.extend(rhs.conts.iter().cloned());
        Ok(Self {
            factors,
            factor_seps,
            conts,
        })
    }

    fn into_term(self) -> AnovaTerm {
        let has_fac = !self.factors.is_empty();
        let mut atoms = self.factors;
        let mut seps = self.factor_seps;
        for (idx, c) in self.conts.into_iter().enumerate() {
            if has_fac || idx > 0 {
                seps.push('#');
            }
            atoms.push(c);
        }
        let name = canonical_term_name(&atoms, &seps);
        AnovaTerm {
            atoms,
            seps,
            name,
            error_term: None,
            is_terminal_error: false,
        }
    }
}

/// Parse one single (non-`##`, non-`/`, non-parenthesized) ANOVA `#` / `|` term token into an
/// `AnovaTerm` (used by `test` term lookup; `parse_anova_termlist` uses the recursive
/// `expand_anova_expr_atoms` parser).
fn parse_anova_term_token_with(
    resolve_var: &dyn Fn(&str) -> Result<String, SessionError>,
    token: &str,
) -> Result<Vec<AnovaTerm>, SessionError> {
    if token.contains('(') || token.contains(')') {
        return Err(SessionError::not_implemented(format!(
            "anova parenthesized term `{token}`"
        )));
    }
    let mut parts_raw = Vec::new();
    let mut seps = Vec::new();
    let mut start = 0usize;
    for (i, &b) in token.as_bytes().iter().enumerate() {
        if b == b'#' || b == b'|' {
            let part = token[start..i].trim();
            if part.is_empty() {
                return Err(SessionError::runtime(
                    198,
                    format!("invalid anova term `{token}`"),
                ));
            }
            parts_raw.push(part);
            seps.push(b as char);
            start = i + 1;
        }
    }
    let tail = token[start..].trim();
    if tail.is_empty() {
        return Err(SessionError::runtime(
            198,
            format!("invalid anova term `{token}`"),
        ));
    }
    parts_raw.push(tail);
    let mut acc = AnovaAtomParts::single(parse_anova_atom_with(resolve_var, parts_raw[0])?);
    for (sep, raw_rhs) in seps.into_iter().zip(&parts_raw[1..]) {
        let rhs = AnovaAtomParts::single(parse_anova_atom_with(resolve_var, raw_rhs)?);
        acc = acc.combine(sep, &rhs, token)?;
    }
    Ok(vec![acc.into_term()])
}

/// Split `raw` on top-level whitespace (depth 0 outside `(...)`).
fn split_top_level_ws(raw: &str) -> Result<Vec<String>, SessionError> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0usize;
    for ch in raw.chars() {
        match ch {
            '(' => {
                depth += 1;
                cur.push(ch);
            }
            ')' => {
                if depth == 0 {
                    return Err(SessionError::runtime(198, "unmatched `)` in anova model"));
                }
                depth -= 1;
                cur.push(ch);
            }
            c if c.is_whitespace() && depth == 0 => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            _ => cur.push(ch),
        }
    }
    if depth != 0 {
        return Err(SessionError::runtime(198, "unmatched `(` in anova model"));
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    Ok(out)
}

/// Distributively expand parenthesized ANOVA groups such as `(a)`, `(a b)`, `a#(b c)`, `(a b)#c`,
/// and `a / (b|a)`.
fn expand_anova_parens(tok: &str, depth: usize) -> Result<Vec<String>, SessionError> {
    if depth > 16 {
        return Err(SessionError::runtime(
            198,
            "anova parenthesized term nested too deeply",
        ));
    }
    let Some(open) = tok.find('(') else {
        if tok.contains(')') {
            return Err(SessionError::runtime(198, "unmatched `)` in anova model"));
        }
        return Ok(vec![tok.to_string()]);
    };
    let mut d = 0usize;
    let mut close = None;
    for (off, ch) in tok[open..].char_indices() {
        match ch {
            '(' => d += 1,
            ')' => {
                d -= 1;
                if d == 0 {
                    close = Some(open + off);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(close) = close else {
        return Err(SessionError::runtime(198, "unmatched `(` in anova model"));
    };
    let prefix = &tok[..open];
    let inner = tok[open + 1..close].trim();
    let suffix = &tok[close + 1..];
    if inner.is_empty() {
        return Err(SessionError::runtime(198, "empty `()` in anova model"));
    }
    let parts = split_top_level_ws(inner)?;
    let mut out = Vec::new();
    for part in parts {
        let combined = format!("{prefix}{part}{suffix}");
        out.extend(expand_anova_parens(&combined, depth + 1)?);
    }
    Ok(out)
}

/// Join whitespace around varlist range dashes (`v1 - v3` -> `v1-v3`) in ANOVA model terms.
fn join_anova_range_spacing(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '-' {
            while out.ends_with(char::is_whitespace) {
                out.pop();
            }
            out.push('-');
            while chars.peek().is_some_and(|c| c.is_whitespace()) {
                chars.next();
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn resolve_anova_tilde_var(
    dataset: &crate::dataset::StataDataset,
    tok: &str,
) -> Result<Vec<String>, SessionError> {
    let matches: Vec<String> = dataset
        .variables()
        .iter()
        .filter(|v| crate::commands::xi::byte_glob_matches(tok.as_bytes(), v.name.as_bytes(), true))
        .map(|v| v.name.clone())
        .collect();
    match matches.len() {
        0 => Err(SessionError::runtime(
            111,
            format!("variable {tok} not found"),
        )),
        1 => Ok(matches),
        _ if tok.contains(['*', '?']) => Ok(matches),
        _ => Err(SessionError::runtime(
            111,
            format!("{tok} ambiguous abbreviation"),
        )),
    }
}

/// Reject an unparenthesized `-` variable range in the first component of a `#`, `##`, or `|`
/// interaction/nesting term anywhere in `tok` — both at depth 0 (`_Ic_2-_Ic_3#b`,
/// `c._Ic_2-_Ic_3#b`) and recursively inside balanced `(...)` groups (`(_Ic_2-_Ic_3#b)`,
/// `(a _Ic_2-_Ic_3#b)`, `a##(_Ic_2-_Ic_3#b)`), while allowing ranges wrapped in their own parens
/// (`(_Ic_2-_Ic_3)#b`, `((_Ic_2-_Ic_3)#b)`, `c.(_Ic_2-_Ic_3)#b`) and non-first components
/// (`b#_Ic_2-_Ic_3`, `a#_Ic_2-_Ic_3#b`).
fn check_anova_first_component_range(tok: &str, depth: usize) -> Result<(), SessionError> {
    if depth > 16 {
        return Err(SessionError::runtime(
            198,
            "anova parenthesized term nested too deeply",
        ));
    }
    let bytes = tok.as_bytes();
    let mut paren_depth = 0usize;
    let mut first_op = None;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => paren_depth += 1,
            b')' => {
                if paren_depth == 0 {
                    return Err(SessionError::runtime(198, "unmatched `)` in anova model"));
                }
                paren_depth -= 1;
            }
            b'#' | b'|' if paren_depth == 0 && first_op.is_none() => {
                first_op = Some(i);
            }
            _ => {}
        }
    }
    if paren_depth != 0 {
        return Err(SessionError::runtime(198, "unmatched `(` in anova model"));
    }
    if let Some(op_idx) = first_op {
        let first = &tok[..op_idx];
        // Find the last depth-0 `.` so negative base prefixes like `ib-1.neg#b` are not treated as
        // variable ranges; any depth-0 `-` in the variable tail after `.` is an unparenthesized
        // range.
        let fbytes = first.as_bytes();
        let mut d = 0usize;
        let mut tail_start = 0usize;
        for (i, &b) in fbytes.iter().enumerate() {
            match b {
                b'(' => d += 1,
                b')' => d = d.saturating_sub(1),
                b'.' if d == 0 => tail_start = i + 1,
                _ => {}
            }
        }
        let mut td = 0usize;
        for &b in &fbytes[tail_start..] {
            match b {
                b'(' => td += 1,
                b')' => td = td.saturating_sub(1),
                b'-' if td == 0 => {
                    return Err(SessionError::runtime(
                        198,
                        format!("invalid varlist range in interaction term `{tok}`"),
                    ));
                }
                _ => {}
            }
        }
    }
    // Recursively validate every top-level balanced `(...)` group at its own relative depth 0.
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'(' {
            let start = i + 1;
            let mut d = 1usize;
            i += 1;
            while i < bytes.len() && d > 0 {
                match bytes[i] {
                    b'(' => d += 1,
                    b')' => d -= 1,
                    _ => {}
                }
                i += 1;
            }
            let inner = tok[start..i - 1].trim();
            if !inner.is_empty() {
                for part in split_top_level_ws(inner)? {
                    check_anova_first_component_range(&part, depth + 1)?;
                }
            }
        } else {
            i += 1;
        }
    }
    Ok(())
}

/// True when `tok` is wrapped in a single balanced outer `(...)` pair.
fn is_anova_wrapped_in_parens(tok: &str) -> bool {
    let bytes = tok.as_bytes();
    if bytes.len() < 2 || bytes[0] != b'(' || bytes[bytes.len() - 1] != b')' {
        return false;
    }
    let mut depth = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && i + 1 < bytes.len() {
                    return false;
                }
            }
            _ => {}
        }
    }
    depth == 0
}

/// Find the last `.` at parenthesis depth 0 in `tok`.
fn last_anova_top_level_dot(tok: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut last = None;
    for (i, &b) in tok.as_bytes().iter().enumerate() {
        match b {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b'.' if depth == 0 => last = Some(i),
            _ => {}
        }
    }
    last
}

/// Split `tok` on all top-level ANOVA interaction/nesting operators (`##`, `#`, `|`) outside
/// parentheses. Black-box StataNow/SE 19.5 gives `##`, `#`, and `|` equal precedence
/// left-to-right outside parentheses (`a##b#c` = `(a##b)#c`, `a##b|c` = `(a##b)|c`,
/// `a|b##c` = `(a|b)##c`), with parentheses overriding grouping (`a##(b#c)`, `a#(b##c)`,
/// `a|(b##c)`, `a##(b|c)`). Returns `None` if `tok` has no top-level operator.
fn split_top_level_anova_ops(tok: &str) -> Option<(Vec<&str>, Vec<&str>)> {
    let bytes = tok.as_bytes();
    let mut parts = Vec::new();
    let mut seps = Vec::new();
    let mut depth = 0usize;
    let mut start = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'(' => {
                depth += 1;
                i += 1;
            }
            b')' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b'#' if depth == 0 => {
                parts.push(&tok[start..i]);
                if bytes[i..].starts_with(b"##") {
                    seps.push("##");
                    i += 2;
                } else {
                    seps.push("#");
                    i += 1;
                }
                start = i;
            }
            b'|' if depth == 0 => {
                parts.push(&tok[start..i]);
                seps.push("|");
                i += 1;
                start = i;
            }
            _ => i += 1,
        }
    }
    if seps.is_empty() {
        return None;
    }
    parts.push(&tok[start..]);
    Some((parts, seps))
}

/// Recursively expand any non-`/` ANOVA expression — including nested `a##(b##_Ic_*)`,
/// `(a##b)##c`, `a##b#c`, `a#(b##c)`, `a|(b##c)`, `c.x##(b|c)`, `c.x#b|c`, `(a b##c)`,
/// `c.(_Ic_2 - _Ic_3)#b`, and plain wildcards/ranges/tildes — into StataNow/SE 19.5's exact
/// progressive left-to-right order.
fn expand_anova_expr_atoms(
    session: &StataSession,
    expr: &str,
    depth: usize,
) -> Result<Vec<AnovaAtomParts>, SessionError> {
    if depth > 16 {
        return Err(SessionError::runtime(
            198,
            "anova parenthesized term nested too deeply",
        ));
    }
    let trimmed = expr.trim();
    if trimmed.is_empty() {
        return Err(SessionError::runtime(198, "invalid anova term"));
    }
    if is_anova_wrapped_in_parens(trimmed) {
        let inner = trimmed[1..trimmed.len() - 1].trim();
        if inner.is_empty() {
            return Err(SessionError::runtime(198, "empty `()` in anova model"));
        }
        let mut out = Vec::new();
        for part in split_top_level_ws(inner)? {
            out.extend(expand_anova_expr_atoms(session, &part, depth + 1)?);
        }
        return Ok(out);
    }
    if let Some((raw_parts, op_seps)) = split_top_level_anova_ops(trimmed) {
        if raw_parts.iter().any(|p| p.trim().is_empty()) {
            return Err(SessionError::runtime(
                198,
                format!("invalid anova term `{trimmed}`"),
            ));
        }
        let mut acc = expand_anova_expr_atoms(session, raw_parts[0], depth + 1)?;
        for (op, raw_rhs) in op_seps.into_iter().zip(&raw_parts[1..]) {
            let rhs = expand_anova_expr_atoms(session, raw_rhs, depth + 1)?;
            if op == "##" {
                // Progressive factorial expansion: `(A1 A2)##(C1 C2)` yields
                // `A1, A2, C1, C2, A1#C1, A1#C2, A2#C1, A2#C2`; `a##(b##_Ic_*)` yields
                // `a, b, _Ic_2, _Ic_3, b#_Ic_2, b#_Ic_3, a#b, a#_Ic_2, a#_Ic_3, a#b#_Ic_2, a#b#_Ic_3`.
                let cur_len = acc.len();
                for r in &rhs {
                    acc.push(r.clone());
                }
                for prev_idx in 0..cur_len {
                    let left = acc[prev_idx].clone();
                    for r in &rhs {
                        acc.push(left.combine('#', r, trimmed)?);
                    }
                }
            } else {
                let sep_ch = if op == "|" { '|' } else { '#' };
                let mut next = Vec::with_capacity(acc.len().saturating_mul(rhs.len()));
                for left in &acc {
                    for r in &rhs {
                        next.push(left.combine(sep_ch, r, trimmed)?);
                    }
                }
                acc = next;
            }
        }
        return Ok(acc);
    }
    // Operator-prefixed parenthesized group (`c.(_Ic_2-_Ic_3)`, `i.(a b)`).
    if let Some(dot) = last_anova_top_level_dot(trimmed)
        && is_anova_wrapped_in_parens(&trimmed[dot + 1..])
    {
        let mut out = Vec::new();
        for item in expand_anova_parens(trimmed, depth)? {
            out.extend(expand_anova_expr_atoms(session, &item, depth + 1)?);
        }
        return Ok(out);
    }
    // Plain atom or wildcard/range/tilde atom.
    let mut out = Vec::new();
    for var_tok in expand_anova_atom_wildcards(session.dataset(), trimmed)? {
        let atom = parse_anova_atom_with(&|raw| resolve_anova_var(session, raw), &var_tok)?;
        out.push(AnovaAtomParts::single(atom));
    }
    Ok(out)
}

/// Convert one non-`/` ANOVA expression into ordered `AnovaTerm`s.
fn expand_anova_non_slash_piece(
    session: &StataSession,
    piece: &str,
) -> Result<Vec<AnovaTerm>, SessionError> {
    Ok(expand_anova_expr_atoms(session, piece, 0)?
        .into_iter()
        .map(AnovaAtomParts::into_term)
        .collect())
}

fn resolve_anova_range_endpoint(
    dataset: &crate::dataset::StataDataset,
    name: &str,
) -> Result<usize, SessionError> {
    if name.contains('~') {
        let matched = resolve_anova_tilde_var(dataset, name)?;
        if matched.len() != 1 {
            return Err(SessionError::runtime(
                111,
                format!("{name} ambiguous abbreviation"),
            ));
        }
        return dataset
            .variable_index(&matched[0])
            .ok_or_else(|| SessionError::runtime(111, format!("variable {name} not found")));
    }
    crate::commands::abbreviated_variable_index(dataset, name)
}

fn expand_anova_atom_wildcards(
    dataset: &crate::dataset::StataDataset,
    atom: &str,
) -> Result<Vec<String>, SessionError> {
    let (prefix, tail) = match atom.rfind('.') {
        Some(dot) => (&atom[..=dot], &atom[dot + 1..]),
        None => ("", atom),
    };
    if !tail.contains(['*', '?', '~', '-']) {
        return Ok(vec![atom.to_string()]);
    }
    let vars: Vec<String> = if let Some((lhs, rhs)) = tail.split_once('-') {
        let s_idx = resolve_anova_range_endpoint(dataset, lhs)?;
        let e_idx = resolve_anova_range_endpoint(dataset, rhs)?;
        if s_idx > e_idx {
            return Err(SessionError::runtime(
                111,
                format!("variables out of order: {tail}"),
            ));
        }
        let all = dataset.variables();
        all[s_idx..=e_idx].iter().map(|v| v.name.clone()).collect()
    } else if tail.contains('~') {
        resolve_anova_tilde_var(dataset, tail)?
    } else {
        crate::commands::resolve_varlist(dataset, tail, false)?
    };
    Ok(vars.into_iter().map(|v| format!("{prefix}{v}")).collect())
}

/// Parse full ANOVA termlist including `/` error-term dividers.
fn parse_anova_termlist(session: &StataSession, raw: &str) -> Result<Vec<AnovaTerm>, SessionError> {
    let normalized = join_anova_range_spacing(raw);
    let mut spaced = String::with_capacity(normalized.len() + 8);
    let mut depth = 0usize;
    for ch in normalized.chars() {
        match ch {
            '(' => {
                depth += 1;
                spaced.push(ch);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                spaced.push(ch);
            }
            '/' if depth == 0 => spaced.push_str(" / "),
            _ => spaced.push(ch),
        }
    }

    enum AnovaItem {
        Slash,
        Term(AnovaTerm),
    }

    let mut items: Vec<AnovaItem> = Vec::new();
    for word in split_top_level_ws(&spaced)? {
        if word == "/" {
            items.push(AnovaItem::Slash);
            continue;
        }
        if word.contains('/') {
            // Black-box StataNow/SE 19.5 rejects `/` inside parentheses (`(a / c)`, `(a##b / c)`).
            return Err(SessionError::runtime(198, "invalid `/` in anova model"));
        }
        check_anova_first_component_range(&word, 0)?;
        for term in expand_anova_non_slash_piece(session, &word)? {
            items.push(AnovaItem::Term(term));
        }
    }

    let mut terms: Vec<AnovaTerm> = Vec::new();
    let mut pending_for_slash: Vec<usize> = Vec::new();
    // True when `pending_for_slash` holds solely the immediately preceding error term (e.g., `b`
    // in `a / b`): another `/` right away (`a / b / d`) promotes `b` to be tested against `d`,
    // whereas any intervening new term (`a / b##c / d` or `a / (b c) / d`) leaves `b` as an
    // error-only divisor and replaces `pending_for_slash` with the new terms.
    let mut pending_is_error_only = false;
    let mut awaiting_error_term = false;
    // True when a duplicate term was skipped right after `/` (`a b / b / d`), so a second `/` is
    // not treated as an adjacent double slash (`a / / b`).
    let mut saw_duplicate_after_slash = false;

    for item in items {
        let term = match item {
            AnovaItem::Slash => {
                if (awaiting_error_term && !saw_duplicate_after_slash)
                    || pending_for_slash.is_empty()
                {
                    return Err(SessionError::runtime(198, "invalid `/` in anova model"));
                }
                // If a prior term was marked as terminal error, a following `/` promotes it to be
                // tested against the next error term (or residual if `/` is trailing).
                for &idx in &pending_for_slash {
                    terms[idx].is_terminal_error = false;
                }
                awaiting_error_term = true;
                saw_duplicate_after_slash = false;
                continue;
            }
            AnovaItem::Term(term) => term,
        };
        if awaiting_error_term {
            // Black-box StataNow/SE 19.5: duplicate terms already in the model are skipped after
            // `/` (`a b / b##c` binds `c` as the divisor for `a, b`; `a b / b` drops the
            // redundant divisor and tests `a, b` against residual; `a b / b / d` tests `a, b`
            // against `d`).
            if terms.iter().any(|t| t.name == term.name) {
                saw_duplicate_after_slash = true;
                continue;
            }
            let err_idx = terms.len();
            terms.push(term);
            for &p_idx in &pending_for_slash {
                terms[p_idx].error_term = Some(err_idx);
                terms[p_idx].is_terminal_error = false;
            }
            terms[err_idx].is_terminal_error = true;
            pending_for_slash = vec![err_idx];
            pending_is_error_only = true;
            awaiting_error_term = false;
            saw_duplicate_after_slash = false;
        } else if !terms.iter().any(|e| e.name == term.name) {
            if pending_is_error_only {
                pending_for_slash.clear();
                pending_is_error_only = false;
            }
            let idx = terms.len();
            terms.push(term);
            pending_for_slash.push(idx);
        }
    }
    // A trailing `/` after an error term (`anova y a / b|a /`) means test `b|a` against residual.
    if awaiting_error_term {
        for &idx in &pending_for_slash {
            terms[idx].is_terminal_error = false;
        }
    }
    Ok(terms)
}

/// Row-reduced echelon form of the matrix `m` with `cols` columns, stored by row, using per-column
/// pivot tolerances `col_tols`; returns `(rref_rows, pivot_cols)`. The rows with a pivot before column
/// `from` are left unfinished.
fn rref_dense_col_tol(
    mut m: Vec<f64>,
    cols: usize,
    col_tols: &[f64],
    from: usize,
) -> (Vec<f64>, Vec<usize>) {
    let judge = |c: usize, best: f64| {
        let tol = col_tols.get(c).copied().unwrap_or(1e-11);
        if !best.is_finite() || best <= tol {
            Pivot::Skip
        } else {
            Pivot::Use
        }
    };
    let wanted = Wanted {
        among: cols,
        from,
        spreads: false,
    };
    let pivots = elimination::eliminate(&mut m, cols, wanted, judge).unwrap_or_default();
    m.truncate(pivots.len() * cols);
    (m, pivots)
}

/// Invert a small symmetric positive-definite matrix (`n x n`) via symmetrically diagonally scaled
/// pivoted Gauss-Jordan so arbitrary covariate units (`income`, `population`, `year^2`) never hit
/// an absolute pivot floor.
fn invert_small_sym(a: &[f64], n: usize) -> Option<Vec<f64>> {
    if n == 0 {
        return Some(Vec::new());
    }
    let mut d_scale = vec![1.0; n];
    for i in 0..n {
        let diag = a[i * n + i].abs();
        let row_max = (0..n).map(|j| a[i * n + j].abs()).fold(0.0_f64, f64::max);
        let s = if diag > 0.0 && diag.is_finite() {
            diag.sqrt()
        } else if row_max > 0.0 && row_max.is_finite() {
            row_max.sqrt()
        } else {
            return None;
        };
        if !s.is_finite() || s <= 0.0 {
            return None;
        }
        d_scale[i] = s;
    }
    let mut m = vec![0.0; n * (2 * n)];
    for i in 0..n {
        for j in 0..n {
            m[i * 2 * n + j] = a[i * n + j] / (d_scale[i] * d_scale[j]);
        }
        m[i * 2 * n + n + i] = 1.0;
    }
    let judge = |_, best: f64| {
        if !best.is_finite() || best <= 1e-12 {
            Pivot::Stop
        } else {
            Pivot::Use
        }
    };
    let wanted = Wanted {
        among: n,
        from: 0,
        spreads: true,
    };
    elimination::eliminate(&mut m, 2 * n, wanted, judge)?;
    let mut inv = vec![0.0; n * n];
    for i in 0..n {
        for j in 0..n {
            let val = m[i * 2 * n + n + j] / (d_scale[i] * d_scale[j]);
            if !val.is_finite() {
                return None;
            }
            inv[i * n + j] = val;
        }
    }
    Some(inv)
}

/// The Wald statistic `b' inv(V) b` of the symmetric `n x n` matrix `v`; `None` if it is singular.
fn wald_statistic(b: &[f64], v: &[f64], n: usize) -> Option<f64> {
    if n >= WALD_WITHOUT_INVERSE
        && let Some(q) = wide::wald(b, v, n)
    {
        return Some(q);
    }
    let v_inv = invert_small_sym(v, n)?;
    let mut q = 0.0;
    for i in 0..n {
        for j in 0..n {
            q += b[i] * v_inv[i * n + j] * b[j];
        }
    }
    Some(q)
}

/// Invert an upper-triangular `r x r` matrix `R` (row-major) by exact back-substitution.
fn invert_upper_tri(r_mat: &[f64], r: usize) -> Option<Vec<f64>> {
    if (0..r).any(|i| !r_mat[i * r + i].is_finite() || r_mat[i * r + i].abs() <= 1e-14) {
        return None;
    }
    let mut inv = vec![0.0; r * r];
    // From the last row up: row `i` needs only the finished rows below it. Every cell sums its
    // products in the order of `k`.
    for i in (0..r).rev() {
        let (above, below) = inv.split_at_mut((i + 1) * r);
        let row = &mut above[i * r..];
        for (k, below) in (i + 1..r).zip(below.chunks_exact(r)) {
            let f = r_mat[i * r + k];
            for (sum, v) in row[k..].iter_mut().zip(&below[k..]) {
                *sum += f * v;
            }
        }
        let di = r_mat[i * r + i];
        for sum in &mut row[i + 1..] {
            *sum = -*sum / di;
        }
        row[i] = 1.0 / di;
    }
    Some(inv)
}

/// Relative QR residual cutoff for collinearity screening in `anova`: black-box Stata 19.5
/// omits columns with `||r|| / ||x|| <= 1e-4` when the model contains any factor or interaction,
/// and `<= sqrt(1e-9) (~3.162e-5)` for pure-continuous models — cleanly omitting float-precision
/// and rounded unit duplicates (`kg`/`lbs`, `pop`/`round(pop/1000)`, float shares summing to 1)
/// while preserving well-defined polynomial terms (`c.year c.year#c.year`, whose centered relative
/// residual is `~2.6e-3`).
fn anova_collinear_tol(raw_cols: &[AnovaColMeta]) -> f64 {
    if raw_cols
        .iter()
        .any(|c| c.levels.len() > 1 || c.levels.iter().any(Option::is_some))
    {
        1e-4
    } else {
        1e-9_f64.sqrt()
    }
}

/// A column minus its weighted mean, times the square roots of the weights, at unit length.
struct UnitColumn {
    mean: f64,
    norm: f64,
    values: Vec<f64>,
}

/// Orthonormal columns `q` (one after the other, without the constant), the raw columns they come
/// from, and the triangular factor of these at unit length (`r_cols`).
#[derive(Default)]
struct Basis {
    q: Vec<f64>,
    r_cols: Vec<Vec<f64>>,
    kept: Vec<usize>,
    means: Vec<f64>,
    norms: Vec<f64>,
}

/// Twice-reorthogonalized Modified Gram-Schmidt achieves full Householder-level orthogonality.
fn orthonormal_basis(
    candidates: &[usize],
    n: usize,
    tol: f64,
    noise_dropped: &mut [bool],
    column: impl Fn(usize) -> Option<UnitColumn>,
) -> Basis {
    let mut basis = Basis::default();
    for &raw_idx in candidates {
        let Some(unit) = column(raw_idx) else {
            continue;
        };
        let mut v = unit.values;
        let k_cur = basis.kept.len();
        let mut r_col = vec![0.0_f64; k_cur + 1];
        for _ in 0..2 {
            for (m, qm) in basis.q.chunks_exact(n).enumerate() {
                let dot: f64 = v.iter().zip(qm).map(|(a, b)| a * b).sum();
                r_col[m] += dot;
                if dot != 0.0 {
                    for (dst, &qv) in v.iter_mut().zip(qm) {
                        *dst -= dot * qv;
                    }
                }
            }
        }
        let r_diag = v.iter().map(|x| x * x).sum::<f64>().sqrt();
        if !r_diag.is_finite() || r_diag <= tol {
            noise_dropped[raw_idx] = r_diag.is_finite() && r_diag > 1e-11;
            continue;
        }
        r_col[k_cur] = r_diag;
        basis.q.extend(v.iter().map(|x| x / r_diag));
        basis.r_cols.push(r_col);
        basis.kept.push(raw_idx);
        basis.means.push(unit.mean);
        basis.norms.push(unit.norm);
    }
    basis
}

/// Solve weighted OLS on candidate columns (with `_cons` at `candidates[0]` when `has_const`) via
/// shift-invariant centered twice-reorthogonalized Modified Gram-Schmidt QR (`MGS2`), returning
/// `(kept_raw_indices_in_candidate_order, b_kept, xtx_inv_kept, basis)` in exact original units
/// without squaring condition numbers (so `income ~ 60,000` and `c.year c.year#c.year` retain
/// 12–15 digits and never drop `_cons`).
type WeightedOlsQrSolution = (Vec<usize>, Vec<f64>, Vec<f64>, Basis);

#[allow(clippy::too_many_arguments)]
fn solve_weighted_ols_qr(
    raw_cols: &[AnovaColMeta],
    candidates: &[usize],
    has_const: bool,
    y: &[f64],
    w: &[f64],
    sqrt_w: &[f64],
    n_eff: f64,
    y_mean: f64,
    is_wide: bool,
    noise_dropped: &mut [bool],
) -> Result<WeightedOlsQrSolution, SessionError> {
    let n = y.len();
    // `candidates[0]` is `_cons` (`raw_idx == 0`). Center & L2-normalize all slope candidates
    // against weighted mean so polynomial terms like `c.year c.year#c.year` stay well-scaled.
    let slopes = &candidates[usize::from(has_const)..];
    let column = |raw_idx: usize| -> Option<UnitColumn> {
        let vals = &raw_cols[raw_idx].values;
        let mut mean = 0.0_f64;
        let mut rms_sq = 0.0_f64;
        let mut values = Vec::with_capacity(n);
        if has_const {
            let constant = &raw_cols[candidates[0]].values;
            for ((&wi, &x), one) in w.iter().zip(vals).zip(constant) {
                mean += wi * one * x;
                rms_sq += wi * x * x;
            }
            mean /= n_eff;
            let cells = sqrt_w.iter().zip(vals).zip(constant);
            values.extend(cells.map(|((sw, x), one)| sw * (x - mean * one)));
        } else {
            values.extend(sqrt_w.iter().zip(vals).map(|(sw, x)| sw * (x - mean)));
        }
        let rounded_off = sqrt_w.iter().zip(&raw_cols[raw_idx].rounded_off);
        for (v, (sw, x)) in values.iter_mut().zip(rounded_off) {
            *v += sw * x;
        }
        let norm_sq = values.iter().fold(0.0, |sum, v| sum + v * v);
        let norm = norm_sq.sqrt();
        let rms = rms_sq.sqrt();
        if !norm.is_finite() || norm <= 1e-7 * rms.max(1e-15) || norm <= 1e-15 {
            return None;
        }
        for x in &mut values {
            *x /= norm;
        }
        Some(UnitColumn { mean, norm, values })
    };
    let tol = anova_collinear_tol(raw_cols);
    let basis = if is_wide {
        wide::orthonormal_basis(slopes, n, tol, noise_dropped, column)
    } else {
        orthonormal_basis(slopes, n, tol, noise_dropped, column)
    };

    let r = basis.kept.len();
    let mut r_mat = vec![0.0_f64; r * r];
    for (j, col) in basis.r_cols.iter().enumerate() {
        for (i, &val) in col.iter().enumerate() {
            r_mat[i * r + j] = val;
        }
    }
    let mut b_std = vec![0.0_f64; r];
    for (qty, qm) in b_std.iter_mut().zip(basis.q.chunks_exact(n)) {
        for i in 0..n {
            *qty += qm[i] * sqrt_w[i] * y[i];
        }
    }
    for i in (0..r).rev() {
        let mut s = b_std[i];
        for j in (i + 1)..r {
            s -= r_mat[i * r + j] * b_std[j];
        }
        b_std[i] = s / r_mat[i * r + i];
    }
    let b_slopes: Vec<f64> = b_std
        .iter()
        .zip(&basis.norms)
        .map(|(b, norm)| b / norm)
        .collect();

    // Exact centered covariance inverse `(X_c' W X_c)^{-1} = S S'`, `S = D^{-1} R^{-1}`: the cross
    // product of the rows of `S'`.
    let r_inv = invert_upper_tri(&r_mat, r)
        .ok_or_else(|| SessionError::runtime(498, "numerical singularity in anova QR solve"))?;
    let mut s_transposed = vec![0.0_f64; r * r];
    for i in 0..r {
        for j in i..r {
            s_transposed[j * r + i] = r_inv[i * r + j] / basis.norms[i];
        }
    }
    let v_slopes = cross(&s_transposed, &s_transposed, &vec![1.0; r], r, r, r);
    if !has_const {
        return Ok((basis.kept.clone(), b_slopes, v_slopes, basis));
    }

    // Uncenter into `[cons, slopes...]`:
    // `V_{s,c} = -V_{s,s} mu`, `V_{c,c} = 1/n_eff + mu' V_{s,s} mu`.
    let k_tot = r + 1;
    let mut kept_all = Vec::with_capacity(k_tot);
    kept_all.push(candidates[0]);
    kept_all.extend_from_slice(&basis.kept);
    let mut b_cons = y_mean;
    for (mean, b) in basis.means.iter().zip(&b_slopes) {
        b_cons -= mean * b;
    }
    let mut b_all = Vec::with_capacity(k_tot);
    b_all.push(b_cons);
    b_all.extend_from_slice(&b_slopes);
    let mut v_all = vec![0.0_f64; k_tot * k_tot];
    let mut v_mu = vec![0.0_f64; r];
    for (i, sum) in v_mu.iter_mut().enumerate() {
        for (v, mean) in v_slopes[i * r..].iter().zip(&basis.means) {
            *sum += v * mean;
        }
    }
    let mut mu_v_mu = 0.0_f64;
    for (mean, cov) in basis.means.iter().zip(&v_mu) {
        mu_v_mu += mean * cov;
    }
    v_all[0] = 1.0 / n_eff + mu_v_mu;
    for (i, cov) in v_mu.iter().enumerate() {
        v_all[(i + 1) * k_tot] = -cov;
        v_all[i + 1] = -cov;
        for j in 0..r {
            v_all[(i + 1) * k_tot + (j + 1)] = v_slopes[i * r + j];
        }
    }
    Ok((kept_all, b_all, v_all, basis))
}

/// Project every raw column of `sqrt(W) * X_raw_scaled` onto the exact fitted orthonormal basis
/// (`k_kept x n`, the constant first) produced by `solve_weighted_ols_qr`. Guarantees `r0` has exact
/// row dimension `k_kept` with zero rank drift between OLS, Type III, and `test`.
#[allow(clippy::too_many_arguments)]
fn build_scaled_qr_r0(
    raw_cols: &[AnovaColMeta],
    raw_scales: &[f64],
    w: &[f64],
    sqrt_w: &[f64],
    n_eff: f64,
    has_const: bool,
    basis: &Basis,
    is_wide: bool,
) -> (Vec<Vec<f64>>, Vec<f64>) {
    let p_raw = raw_cols.len();
    let n = sqrt_w.len();
    let cons = usize::from(has_const);
    let r = cons + basis.kept.len();
    let mut r0 = vec![vec![0.0_f64; p_raw]; r];
    let mut col_norms = vec![0.0_f64; p_raw];
    if r == 0 {
        return (r0, col_norms);
    }
    let mut store = |j: usize, proj: &[f64]| {
        let pnorm = proj.iter().map(|x| x * x).sum::<f64>().sqrt();
        if pnorm.is_finite() && pnorm > 1e-11 {
            col_norms[j] = pnorm;
            for (row, &val) in r0.iter_mut().zip(proj) {
                row[j] = val;
            }
        }
    };

    if is_wide {
        // A column is its mean, along the constant, and a rest. The factor of the fit has the
        // coordinates of the rest for the kept columns; the others are projected now.
        let root_n = n_eff.sqrt();
        let mut proj = vec![0.0; r];
        if has_const {
            proj[0] = root_n / raw_scales[0];
            store(0, &proj);
        }
        let factor = basis.r_cols.iter().zip(&basis.means).zip(&basis.norms);
        let mut projected = vec![false; p_raw];
        for (&j, ((r_col, mean), norm)) in basis.kept.iter().zip(factor) {
            proj.fill(0.0);
            proj[..cons].fill(root_n * mean / raw_scales[j]);
            for (dst, coord) in proj[cons..].iter_mut().zip(r_col) {
                *dst = coord * norm / raw_scales[j];
            }
            store(j, &proj);
            projected[j] = true;
        }
        let others: Vec<usize> = (cons..p_raw)
            .filter(|&j| !projected[j] && raw_cols[j].values.iter().any(|&x| x != 0.0))
            .collect();
        for panel in others.chunks(64) {
            let mut x = Vec::with_capacity(panel.len() * n);
            let mut means = Vec::with_capacity(panel.len());
            for &j in panel {
                let vals = &raw_cols[j].values;
                let cells = sqrt_w.iter().zip(vals);
                let first = x.len();
                let mut mean = 0.0;
                if has_const {
                    let constant = &raw_cols[0].values;
                    let sum = w.iter().zip(vals).zip(constant);
                    mean = sum.map(|((wi, x), one)| wi * one * x).sum::<f64>() / n_eff;
                    let cells = cells.zip(constant);
                    x.extend(cells.map(|((sw, x), one)| sw * ((x - mean * one) / raw_scales[j])));
                } else {
                    x.extend(cells.map(|(sw, x)| sw * ((x - mean) / raw_scales[j])));
                }
                let rounded_off = sqrt_w.iter().zip(&raw_cols[j].rounded_off);
                for (v, (sw, x)) in x[first..].iter_mut().zip(rounded_off) {
                    *v += sw * (x / raw_scales[j]);
                }
                means.push(mean);
            }
            let coords = wide::coordinates(&basis.q, x, n);
            for ((&j, mean), coords) in panel.iter().zip(means).zip(coords) {
                proj[..cons].fill(root_n * mean / raw_scales[j]);
                proj[cons..].copy_from_slice(&coords);
                store(j, &proj);
            }
        }
        return (r0, col_norms);
    }

    let inv_sqrt_neff = 1.0 / n_eff.sqrt();
    let constant: Vec<f64> = sqrt_w.iter().map(|&sw| sw * inv_sqrt_neff).collect();
    for j in 0..p_raw {
        let scale = raw_scales[j];
        let vals = &raw_cols[j].values;
        let mut v = vec![0.0_f64; n];
        for i in 0..n {
            v[i] = sqrt_w[i] * (vals[i] / scale);
        }
        let mut proj = vec![0.0_f64; r];
        for _ in 0..2 {
            let columns = constant
                .chunks_exact(n)
                .take(cons)
                .chain(basis.q.chunks_exact(n));
            for (m, qm) in columns.enumerate() {
                let dot: f64 = v.iter().zip(qm).map(|(a, b)| a * b).sum();
                proj[m] += dot;
                if dot != 0.0 {
                    for (dst, &qv) in v.iter_mut().zip(qm) {
                        *dst -= dot * qv;
                    }
                }
            }
        }
        store(j, &proj);
    }

    (r0, col_norms)
}

/// The matrix with these rows of `cols` cells, stored by column.
fn columns_of(rows: &[f64], cols: usize) -> Vec<f64> {
    (0..cols)
        .flat_map(|column| rows.iter().skip(column).step_by(cols).copied())
        .collect()
}

/// `A' B` of two matrices with `n` rows, stored by row: every cell adds its `n` products in order.
fn transposed_times(a: &[f64], b: &[f64], n: usize) -> Vec<f64> {
    cross(a, b, &vec![1.0; n], n, a.len() / n, b.len() / n)
}

/// Evaluate one Goodnight (1980) Type III contrast block given ordered column blocks
/// `(before_cols, target_cols, higher_cols)` over the thin QR factor `r0` (`rank x p_raw`),
/// returning `(df, ss)`. Fails closed on singular projection or Wald matrix inversion.
#[allow(clippy::too_many_arguments)]
fn eval_goodnight_block(
    r0: &[Vec<f64>],
    col_norms: &[f64],
    raw_scales: &[f64],
    b_raw: &[f64],
    ginv: &[f64],
    p_raw: usize,
    before_cols: &[usize],
    target_cols: &[usize],
    higher_cols: &[usize],
) -> Result<(usize, f64), SessionError> {
    let mut perm = Vec::with_capacity(before_cols.len() + target_cols.len() + higher_cols.len());
    perm.extend_from_slice(before_cols);
    let k_start = perm.len();
    perm.extend_from_slice(target_cols);
    let k_end = perm.len();
    let h_start = perm.len();
    perm.extend_from_slice(higher_cols);
    let m_cols = perm.len();
    if m_cols == 0 || r0.is_empty() {
        return Ok((0, 0.0));
    }

    let mut r_perm: Vec<f64> = Vec::with_capacity(r0.len() * m_cols);
    for row in r0 {
        r_perm.extend(perm.iter().map(|&ci| row[ci]));
    }
    let col_tols: Vec<f64> = perm
        .iter()
        .map(|&ci| 1e-10 * col_norms[ci].max(1e-15))
        .collect();
    let (mut r_rows, pivots) = rref_dense_col_tol(r_perm, m_cols, &col_tols, k_start);
    // Unscale RREF rows back to original `X_raw` units BEFORE Goodnight `HH`/`KH` projection so
    // mixed factor+continuous `noconstant` terms (e.g. `anova y a c.age a#c.age, noconstant`)
    // preserve exact unscaled inner-product weights while keeping RREF pivot detection scale-free.
    for row in r_rows.chunks_exact_mut(m_cols) {
        for (v, &orig_c) in row.iter_mut().zip(&perm) {
            *v *= raw_scales[orig_c];
        }
    }
    // The pivots are in ascending order.
    let rows_before = |c: usize| m_cols * pivots.partition_point(|&piv| piv < c);
    let rows_k = &r_rows[rows_before(k_start)..rows_before(k_end)];
    let mut rows_h = r_rows[rows_before(h_start)..].to_vec();

    let df_k = rows_k.len() / m_cols;
    if df_k == 0 {
        return Ok((0, 0.0));
    }

    // Project `rows_k` orthogonal to `rows_h` so higher-order interactions receive balanced
    // Type III weights. Normalize each `rows_h` row to unit L2 norm first so `HH` has unit
    // diagonal and never overflows even for covariates at `1e9` scale.
    let mut l_perm = rows_k.to_vec();
    if !rows_h.is_empty() {
        for rh in rows_h.chunks_exact_mut(m_cols) {
            let nm = rh.iter().map(|x| x * x).sum::<f64>().sqrt();
            if nm.is_finite() && nm > 1e-30 {
                for x in rh.iter_mut() {
                    *x /= nm;
                }
            }
        }
        let nh = rows_h.len() / m_cols;
        let h_columns = columns_of(&rows_h, m_cols);
        let hh = transposed_times(&h_columns, &h_columns, m_cols);
        let hh_inv = invert_small_sym(&hh, nh).ok_or_else(|| {
            SessionError::runtime(498, "singular higher-order projection in anova Type III SS")
        })?;
        let hk = transposed_times(&h_columns, &columns_of(&l_perm, m_cols), m_cols);
        let coeff = transposed_times(&hk, &hh_inv, nh);
        elimination::take_multiples(&mut l_perm, m_cols, &coeff, &rows_h);
    }

    // Unpermute `l_perm` (already in original unscaled `X_raw` parameterization) into `l_mat`.
    let mut l_mat = vec![0.0; p_raw * df_k];
    for (l, row) in l_mat
        .chunks_exact_mut(p_raw)
        .zip(l_perm.chunks_exact(m_cols))
    {
        for (v, &orig_c) in row.iter().zip(&perm) {
            l[orig_c] = *v;
        }
    }
    let lb = l_mat.chunks_exact(p_raw);
    let lb = lb.map(|l| l.iter().zip(b_raw).map(|(x, y)| x * y).sum::<f64>());
    let lb: Vec<f64> = lb.collect();
    // `M = L * G^- * L'` (`df_k x df_k`).
    let l_columns = columns_of(&l_mat, p_raw);
    let gl = transposed_times(ginv, &l_columns, p_raw);
    let mut m_mat = transposed_times(&gl, &l_columns, p_raw);
    for i in 0..df_k {
        for j in 0..i {
            m_mat[j * df_k + i] = m_mat[i * df_k + j];
        }
    }
    let q = wald_statistic(&lb, &m_mat, df_k).ok_or_else(|| {
        SessionError::runtime(
            498,
            "singular contrast covariance matrix in anova Type III SS",
        )
    })?;
    Ok((df_k, q.max(0.0)))
}

/// Compute exact Goodnight (1980) Type III (partial) `(df_k, ss_k)` for every term `k = 0..m-1`
/// that is not `maximal`; the caller computes those from the fitted coefficients.
#[allow(clippy::too_many_arguments)]
fn compute_type3_ss(
    r0: &[Vec<f64>],
    col_norms: &[f64],
    col_active: &[bool],
    col_dropped_collinear: &[bool],
    kept_raw_set: &BTreeSet<usize>,
    raw_scales: &[f64],
    b_raw: &[f64],
    ginv: &[f64],
    p_raw: usize,
    has_const: bool,
    terms: &[AnovaTerm],
    maximal: &[bool],
    term_cols: &[Vec<usize>],
) -> Result<Vec<(usize, f64)>, SessionError> {
    let m = terms.len();
    let mut results = Vec::with_capacity(m);
    for k in 0..m {
        if maximal[k] {
            results.push((0, 0.0));
            continue;
        }
        let higher: Vec<usize> = (0..m)
            .filter(|&j| j != k && terms[j].strictly_contains(&terms[k]))
            .collect();
        let other: Vec<usize> = (0..m).filter(|&j| j != k && !higher.contains(&j)).collect();

        let mut before_cols = Vec::new();
        let mut k_cols = Vec::new();
        let mut higher_cols = Vec::new();
        if has_const {
            before_cols.push(0);
            for &j in &other {
                for &c in &term_cols[j] {
                    if kept_raw_set.contains(&c) {
                        before_cols.push(c);
                    }
                }
            }
            for &c in &term_cols[k] {
                if !col_dropped_collinear[c] {
                    k_cols.push(c);
                }
            }
            for &j in &higher {
                let has_cont = terms[j].atoms.iter().any(|a| a.is_continuous);
                for &c in &term_cols[j] {
                    if !has_cont || !col_dropped_collinear[c] {
                        higher_cols.push(c);
                    }
                }
            }
        } else {
            let mut inactive_lower = Vec::new();
            for &j in &other {
                for &c in &term_cols[j] {
                    if kept_raw_set.contains(&c) {
                        before_cols.push(c);
                    } else if !col_active[c] && !col_dropped_collinear[c] && !higher.is_empty() {
                        inactive_lower.push(c);
                    }
                }
            }
            for &c in &term_cols[k] {
                if col_dropped_collinear[c] {
                    continue;
                }
                if col_active[c] {
                    k_cols.push(c);
                } else if !higher.is_empty() {
                    inactive_lower.push(c);
                }
            }
            if !higher.is_empty() {
                higher_cols.extend_from_slice(&inactive_lower);
                for &j in &higher {
                    let has_cont = terms[j].atoms.iter().any(|a| a.is_continuous);
                    for &c in &term_cols[j] {
                        if !has_cont || !col_dropped_collinear[c] {
                            higher_cols.push(c);
                        }
                    }
                }
            }
        }
        results.push(eval_goodnight_block(
            r0,
            col_norms,
            raw_scales,
            b_raw,
            ginv,
            p_raw,
            &before_cols,
            &k_cols,
            &higher_cols,
        )?);
    }
    Ok(results)
}

/// Compute exact Type I (sequential) `(df_k, ss_k)`: the kept columns enter the orthonormal basis of
/// the fit in term order, so the sum of squares of a term is that of `y` along its columns.
fn compute_type1_ss(
    basis: &Basis,
    term_cols: &[Vec<usize>],
    y: &[f64],
    sqrt_w: &[f64],
) -> Vec<(usize, f64)> {
    let y_work: Vec<f64> = sqrt_w.iter().zip(y).map(|(sw, yi)| sw * yi).collect();
    let mut kept = basis
        .kept
        .iter()
        .zip(basis.q.chunks_exact(y.len()))
        .peekable();
    let mut results = Vec::with_capacity(term_cols.len());
    for cols in term_cols {
        let mut df_k = 0usize;
        let mut ss_k = 0.0_f64;
        while let Some((_, q)) = kept.next_if(|(raw_idx, _)| cols.contains(raw_idx)) {
            let proj: f64 = q.iter().zip(&y_work).map(|(a, b)| a * b).sum();
            ss_k += proj * proj;
            df_k += 1;
        }
        results.push((df_k, ss_k.max(0.0)));
    }
    results
}

/// Format an ANOVA column stripe matching Stata 19.5 (`1b.a`, `1bn.a`, `2.a`, `1b.b|2o.a`, `2.a#2.b`, `x`).
fn format_anova_stripe(
    atoms: &[AnovaAtom],
    seps: &[char],
    levels: &[Option<i64>],
    base_levels: &[Option<i64>],
    components: &[FittedComponent],
    is_omitted: bool,
) -> String {
    let mut out = String::new();
    for (i, a) in atoms.iter().enumerate() {
        if i > 0 {
            out.push(seps[i - 1]);
        }
        if a.is_continuous {
            if atoms.len() == 1 {
                if is_omitted {
                    out.push_str("o.");
                }
            } else if is_omitted {
                out.push_str("co.");
            } else {
                out.push_str("c.");
            }
            out.push_str(&a.var);
        } else {
            let lv = levels[i].expect("factor level");
            let is_base = base_levels[i].is_some() && levels[i] == base_levels[i];
            let is_base_none = matches!(
                components.get(i),
                Some(FittedComponent::FactorLevel {
                    tag: LevelTag::BaseNone,
                    ..
                })
            );
            if is_base {
                out.push_str(&format!("{lv}b.{}", a.var));
            } else if is_base_none {
                if is_omitted {
                    out.push_str(&format!("{lv}bno.{}", a.var));
                } else {
                    out.push_str(&format!("{lv}bn.{}", a.var));
                }
            } else if is_omitted {
                out.push_str(&format!("{lv}o.{}", a.var));
            } else {
                out.push_str(&format!("{lv}.{}", a.var));
            }
        }
    }
    out
}

struct AnovaColMeta {
    term_idx: Option<usize>,
    levels: Vec<Option<i64>>,
    base_levels: Vec<Option<i64>>,
    is_base_combo: bool,
    components: Vec<FittedComponent>,
    values: Vec<f64>,
    /// What rounding took from `values`, see `CellRows`. Empty if they are values of the data.
    rounded_off: Vec<f64>,
}

struct AnovaParsedCmd {
    depvar: String,
    terms: Vec<AnovaTerm>,
    weight: Option<crate::estimation::sample::WeightSpec>,
    if_expr: Option<String>,
    in_range: Option<crate::commands::InRange>,
    sequential: bool,
    noconstant: bool,
    dropemptycells: bool,
    display: DisplayOptions,
}

fn parse_anova_command(session: &StataSession, rest: &str) -> Result<AnovaParsedCmd, SessionError> {
    let (main_raw, opts_raw) = split_options(rest);
    let mut partial_opt = false;
    let mut sequential = false;
    let mut noconstant = false;
    let mut dropemptycells = false;
    let mut display = DisplayOptions::default();

    // Black-box Stata 19.5: empty comma-only option clauses (`anova y a b, ,` / `anova y a b, ,,`)
    // and trailing commas after options (`anova y a b, partial,`) are allowed (rc 0), while leading
    // or internal commas with options (`anova y a b, , partial`, `anova y a b, partial , level(90)`)
    // remain r(198).
    let opts_clean = {
        let t = opts_raw.trim();
        if t.chars().all(|c| c == ',' || c.is_whitespace()) {
            ""
        } else if t.starts_with(',') {
            t
        } else {
            t.trim_end_matches(',').trim()
        }
    };
    for opt in split_option_tokens(opts_clean) {
        let lower = opt.name.to_ascii_lowercase();
        if abbrev(&lower, "partial", 4) && opt.arg.is_none() {
            partial_opt = true;
        } else if abbrev(&lower, "sequential", 3) && opt.arg.is_none() {
            sequential = true;
        } else if abbrev(&lower, "noconstant", 6) && opt.arg.is_none() {
            noconstant = true;
        } else if abbrev(&lower, "dropemptycells", 9) && opt.arg.is_none() {
            dropemptycells = true;
        } else if abbrev(&lower, "repeated", 3) {
            return Err(SessionError::not_implemented("anova with repeated()"));
        } else if lower == "bse" || lower == "bseunit" || lower == "prvalues" {
            return Err(SessionError::not_implemented(format!(
                "anova with {lower}()"
            )));
        } else if let Some(d) = abbreviated_display_option(&lower)
            && opt.arg.is_none()
        {
            display.set(d);
        } else if matches!(
            lower.as_str(),
            "noomitted"
                | "noemptycells"
                | "baselevels"
                | "allbaselevels"
                | "nofvlabel"
                | "fvlabel"
                | "cformat"
                | "pformat"
                | "sformat"
                | "fvwrap"
                | "fvwrapon"
        ) {
        } else {
            return Err(SessionError::option_not_allowed(&opt.name));
        }
    }
    if partial_opt && sequential {
        return Err(SessionError::runtime(
            198,
            "options partial and sequential may not be combined",
        ));
    }

    let (body, weight) = extract_weight_clause_with_default(main_raw, WeightKind::Analytic)?;
    if let Some(ref w) = weight
        && !matches!(w.kind, WeightKind::Analytic | WeightKind::Frequency)
    {
        return Err(SessionError::runtime(101, "weights not allowed"));
    }
    let (model_raw, if_expr, in_range) = extract_if_in(&body)?;
    let model_trim = model_raw.trim();
    if model_trim.is_empty() {
        return Err(SessionError::runtime(100, "varlist required"));
    }
    let (dep_raw, terms_raw) = match model_trim.split_once(char::is_whitespace) {
        Some((d, r)) => (d, r.trim()),
        None => (model_trim, ""),
    };
    let depvar = resolve_anova_var(session, dep_raw)?;
    let terms = parse_anova_termlist(session, terms_raw)?;
    Ok(AnovaParsedCmd {
        depvar,
        terms,
        weight,
        if_expr,
        in_range,
        sequential,
        noconstant,
        dropemptycells,
        display,
    })
}

struct AnovaFitSystem {
    depvar: String,
    varnames: Vec<String>,
    terms: Vec<AnovaTerm>,
    weight: Option<crate::estimation::sample::WeightSpec>,
    has_const: bool,
    sequential: bool,
    dropemptycells: bool,
    display: DisplayOptions,
    esample: Vec<bool>,
    /// The variables of the model in the rows of the sample, if these are few of all rows.
    sample_only: Option<DesignAliasSnapshot>,
    n_eff: f64,
    sum_w_reported: f64,
    aw_ll_adj: f64,
    y: Vec<f64>,
    w: Vec<f64>,
    y_mean: f64,
    yty: f64,
    /// `X b` in every row.
    fitted: Vec<f64>,
    /// Type I `(df, ss)` per term under `sequential`.
    type1_ss: Vec<(usize, f64)>,
    factor_levels: BTreeMap<String, Vec<i64>>,
    raw_cols: Vec<AnovaColMeta>,
    term_raw_indices: Vec<Vec<usize>>,
    col_active: Vec<bool>,
    col_dropped_collinear: Vec<bool>,
    raw_scales: Vec<f64>,
    reg_order: Vec<usize>,
    kept_raw_set: BTreeSet<usize>,
    kept_reg_pos: Vec<usize>,
    b_kept: Vec<f64>,
    xtx_inv: Vec<f64>,
    b_raw: Vec<f64>,
    ginv_raw: Vec<f64>,
    r0: Vec<Vec<f64>>,
    col_norms: Vec<f64>,
}

fn resolve_anova_base_level(
    ds: &crate::dataset::StataDataset,
    var: &str,
    atom_spec: AnovaBaseSpec,
    model_spec: Option<AnovaBaseSpec>,
    lvls: &[i64],
    counts: &BTreeMap<i64, f64>,
) -> Option<i64> {
    let eff_spec = match atom_spec {
        AnovaBaseSpec::Default => match model_spec {
            Some(ms) => ms,
            None => match ds.characteristic(var, "_fv_base").map(str::trim) {
                Some(s) if s.eq_ignore_ascii_case("first") => AnovaBaseSpec::First,
                Some(s) if s.eq_ignore_ascii_case("last") => AnovaBaseSpec::Last,
                Some(s) if s.eq_ignore_ascii_case("freq") || s.eq_ignore_ascii_case("frequent") => {
                    AnovaBaseSpec::Freq
                }
                Some(s) if s.eq_ignore_ascii_case("none") => AnovaBaseSpec::None,
                Some(s) => s
                    .parse::<i64>()
                    .map_or(AnovaBaseSpec::Default, AnovaBaseSpec::Level),
                None => AnovaBaseSpec::Default,
            },
        },
        other => other,
    };
    let cand = match eff_spec {
        AnovaBaseSpec::None => None,
        AnovaBaseSpec::Default | AnovaBaseSpec::First => lvls.first().copied(),
        AnovaBaseSpec::Last => lvls.last().copied(),
        AnovaBaseSpec::Level(v) => Some(v),
        AnovaBaseSpec::Freq => lvls.iter().copied().max_by(|l1, l2| {
            let c1 = counts.get(l1).copied().unwrap_or(0.0);
            let c2 = counts.get(l2).copied().unwrap_or(0.0);
            c1.total_cmp(&c2).then_with(|| l2.cmp(l1))
        }),
    };
    cand.filter(|lvl| lvls.contains(lvl))
}

#[allow(clippy::too_many_lines)]
fn build_anova_fit_system(
    session: &StataSession,
    parsed: AnovaParsedCmd,
) -> Result<AnovaFitSystem, SessionError> {
    let AnovaParsedCmd {
        depvar,
        terms,
        weight,
        if_expr,
        in_range,
        sequential,
        noconstant,
        dropemptycells,
        display,
    } = parsed;

    // Gather unique RHS variable names in order of first appearance (for `e(varnames)` and sample).
    let mut varnames: Vec<String> = Vec::new();
    let mut factor_var_set: BTreeSet<String> = BTreeSet::new();
    let mut model_explicit_base: BTreeMap<String, AnovaBaseSpec> = BTreeMap::new();
    for t in &terms {
        for a in &t.atoms {
            if !varnames.contains(&a.var) {
                varnames.push(a.var.clone());
            }
            if !a.is_continuous {
                factor_var_set.insert(a.var.clone());
                if a.base_spec != AnovaBaseSpec::Default {
                    model_explicit_base
                        .entry(a.var.clone())
                        .or_insert(a.base_spec);
                }
            }
        }
    }

    let mut required_numeric_vars = vec![depvar.clone()];
    required_numeric_vars.extend(varnames.iter().cloned());
    let sample = build_estimation_sample(
        session,
        &SampleRoleSpec {
            if_expr,
            in_range,
            required_numeric_vars,
            required_any_type_vars: Vec::new(),
            weight: weight.clone(),
        },
    )?;

    let ds = session.dataset();
    let kept_rows = sample.kept_rows();
    let esample = sample.kept_mask();
    let raw_weights_opt = sample.weights();
    let n = kept_rows.len();
    if n == 0 {
        return Err(SessionError::runtime(2000, "no observations"));
    }
    let y: Vec<f64> = extract_numeric_cow(ds, &depvar, kept_rows)?.into_owned();

    // Effective weights (`[aw]` normalized to sum to `n` with exact `0.5 * sum(ln(w_norm))`
    // log-likelihood adjustment; `[fw]` integer weights).
    let (w, n_eff, sum_w_reported, aw_ll_adj) = match (&weight, raw_weights_opt) {
        (Some(ws), Some(raw_w)) if ws.kind == WeightKind::Frequency => {
            let sw: f64 = raw_w.iter().copied().sum();
            (raw_w.to_vec(), sw, sw, 0.0)
        }
        (Some(ws), Some(raw_w)) if ws.kind == WeightKind::Analytic => {
            let sw: f64 = raw_w.iter().copied().sum();
            if sw <= 0.0 || !sw.is_finite() {
                return Err(SessionError::runtime(2000, "no observations"));
            }
            let norm: Vec<f64> = raw_w.iter().map(|&wi| wi * (n as f64) / sw).collect();
            let ll_adj = 0.5 * norm.iter().map(|&wi| wi.ln()).sum::<f64>();
            (norm, n as f64, sw, ll_adj)
        }
        _ => (vec![1.0; n], n as f64, n as f64, 0.0),
    };
    let mut y_mean = 0.0_f64;
    let mut yty = 0.0_f64;
    for i in 0..n {
        y_mean += w[i] * y[i];
        yty += w[i] * y[i] * y[i];
    }
    y_mean /= n_eff;

    // Extract all RHS columns and validate non-negative integer levels for every factor variable.
    let mut col_data: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut factor_levels: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    let mut factor_counts: BTreeMap<String, BTreeMap<i64, f64>> = BTreeMap::new();
    for vname in &varnames {
        let vals: Vec<f64> = extract_numeric_cow(ds, vname, kept_rows)?.into_owned();
        if factor_var_set.contains(vname) {
            let mut lvls = BTreeSet::new();
            let mut counts: BTreeMap<i64, f64> = BTreeMap::new();
            for (i, &v) in vals.iter().enumerate() {
                if !v.is_finite() || v < 0.0 || v.fract() != 0.0 || v > i64::MAX as f64 {
                    return Err(SessionError::runtime(
                        452,
                        format!(
                            "{vname}: factor variables may not contain noninteger or negative values"
                        ),
                    ));
                }
                let lv = v as i64;
                lvls.insert(lv);
                *counts.entry(lv).or_insert(0.0) += w[i];
            }
            factor_levels.insert(vname.clone(), lvls.into_iter().collect());
            factor_counts.insert(vname.clone(), counts);
        }
        col_data.insert(vname.clone(), vals);
    }

    let sample_only = (n < ds.n_obs() / 4).then(|| {
        let cells = |values: &Vec<f64>| ColumnData::from_finite_doubles(values.iter().copied());
        let columns = col_data.iter();
        DesignAliasSnapshot {
            n_obs: n,
            columns: columns
                .map(|(name, values)| (name.clone(), Arc::new(cells(values))))
                .collect(),
            esample: Arc::new(vec![true; n]),
            weights: None,
        }
    });

    // Rows with equal values of all variables of the model have the same design. A wide design has
    // one row for all of them, with the sum of their weights and their mean of `y`. With a constant,
    // `y` is fitted as deviations, so the mean of a cell keeps the digits of large values.
    //
    // A covariate has another value in every row. Then rows with equal levels of all factors are a
    // cell, and `FewRows` has a few rows for each, with the products of its covariates.
    let has_const = !noconstant;
    let center = if has_const { y_mean } else { 0.0 };
    let width = terms.iter().fold(usize::from(has_const), |width, term| {
        let levels = term.atoms.iter().filter(|a| !a.is_continuous);
        let columns = levels.fold(1, |columns: usize, a| {
            columns.saturating_mul(factor_levels[&a.var].len())
        });
        width.saturating_add(columns)
    });
    let steps = n.saturating_mul(width).saturating_mul(width);
    let is_wide = width >= WIDE_COLUMNS && steps >= WIDE_STEPS;
    let few_rows = is_wide.then(|| FewRows::of(&terms, &col_data, width, &w, &y, center));
    let mut few_rows = few_rows.flatten();
    let (cell_of_row, y_fit, w_fit) = if let Some(few) = &mut few_rows {
        for vals in col_data.values_mut() {
            *vals = few.first_rows.iter().map(|&row| vals[row]).collect();
        }
        let (y_fit, w_fit) = (&mut few.cells.y, &mut few.cells.weights);
        (Vec::new(), std::mem::take(y_fit), std::mem::take(w_fit))
    } else if is_wide {
        let columns: Vec<&[f64]> = col_data.values().map(Vec::as_slice).collect();
        let (first_rows, cell_of_row) = wide::cells(&columns, n);
        for vals in col_data.values_mut() {
            *vals = first_rows.iter().map(|&row| vals[row]).collect();
        }
        let mut y_fit = vec![0.0; first_rows.len()];
        let mut w_fit = vec![0.0; first_rows.len()];
        for i in 0..n {
            y_fit[cell_of_row[i]] += w[i] * (y[i] - center);
            w_fit[cell_of_row[i]] += w[i];
        }
        for (sum, wi) in y_fit.iter_mut().zip(&w_fit) {
            *sum /= wi;
        }
        (cell_of_row, y_fit, w_fit)
    } else {
        let y_fit = y.iter().map(|yi| yi - center).collect();
        ((0..n).collect(), y_fit, w.clone())
    };
    let sqrt_w: Vec<f64> = w_fit.iter().map(|&wi| wi.sqrt()).collect();

    // Build overparameterized raw matrix `X_raw` (`n x p_raw`, col 0 = `_cons` if `!noconstant`).
    let n_fit = y_fit.len();
    let mut raw_cols: Vec<AnovaColMeta> = Vec::new();
    let mut raw_scales: Vec<f64> = Vec::new();
    if has_const {
        raw_cols.push(AnovaColMeta {
            term_idx: None,
            levels: Vec::new(),
            base_levels: Vec::new(),
            is_base_combo: false,
            components: vec![FittedComponent::Constant],
            values: match &few_rows {
                Some(few) => few.cells.constant.clone(),
                None => vec![1.0; n_fit],
            },
            rounded_off: Vec::new(),
        });
        raw_scales.push(1.0);
    }

    let mut term_raw_indices: Vec<Vec<usize>> = Vec::with_capacity(terms.len());
    for (ti, term) in terms.iter().enumerate() {
        let mut per_atom_choices: Vec<Vec<Option<i64>>> = Vec::with_capacity(term.atoms.len());
        let mut base_levels: Vec<Option<i64>> = Vec::with_capacity(term.atoms.len());
        for a in &term.atoms {
            if a.is_continuous {
                per_atom_choices.push(vec![None]);
                base_levels.push(None);
            } else {
                let lvls = factor_levels.get(&a.var).expect("factor levels");
                let counts = factor_counts.get(&a.var).expect("factor counts");
                let b_lvl = resolve_anova_base_level(
                    ds,
                    &a.var,
                    a.base_spec,
                    model_explicit_base.get(&a.var).copied(),
                    lvls,
                    counts,
                );
                base_levels.push(b_lvl);
                per_atom_choices.push(lvls.iter().copied().map(Some).collect());
            }
        }
        // Term-uniform scale for continuous product (preserves balanced Type III equal weighting
        // across factor levels of mixed terms like `a#c.income` while bringing `income`/`year^2`
        // to O(1) scale).
        //
        // The factors of a term come first, then its continuous variables, or their product in rows
        // that stand for a cell.
        let mut rounded_off: &[f64] = &[];
        let in_few_rows = few_rows
            .as_ref()
            .and_then(|few| Some((few, few.place(term)?)));
        let continuous: Vec<&[f64]> = match in_few_rows {
            Some((few, at)) => {
                rounded_off = &few.cells.rounded_off[at];
                vec![&few.cells.columns[at]]
            }
            _ => {
                let atoms = term.atoms.iter().filter(|a| a.is_continuous);
                atoms.map(|a| col_data[&a.var].as_slice()).collect()
            }
        };
        let term_cont_scale = if !continuous.is_empty() {
            let mut prod = vec![1.0_f64; n_fit];
            for vc in &continuous {
                for i in 0..n_fit {
                    prod[i] *= vc[i];
                }
            }
            let rms = (prod
                .iter()
                .enumerate()
                .map(|(i, &v)| w_fit[i] * v * v)
                .sum::<f64>()
                / n_eff)
                .sqrt();
            if rms.is_finite() && rms > 1e-15 {
                rms
            } else {
                1.0
            }
        } else {
            1.0
        };

        let mut combos: Vec<Vec<Option<i64>>> = vec![Vec::new()];
        for choices in &per_atom_choices {
            let mut next = Vec::with_capacity(combos.len() * choices.len());
            for prefix in &combos {
                for &ch in choices {
                    let mut c = prefix.clone();
                    c.push(ch);
                    next.push(c);
                }
            }
            combos = next;
        }

        let mut idxs = Vec::with_capacity(combos.len());
        for combo in combos {
            // Without a covariate a column is a multiple of the constant in each cell.
            let mut vals = match &few_rows {
                Some(few) if continuous.is_empty() => few.cells.constant.clone(),
                _ => vec![1.0_f64; n_fit],
            };
            let mut comps = Vec::with_capacity(term.atoms.len());
            let mut is_base_combo = false;
            for (ai, a) in term.atoms.iter().enumerate() {
                let vcol = &col_data[&a.var];
                if a.is_continuous {
                    comps.push(FittedComponent::Continuous {
                        var: a.var.clone(),
                        omitted_tag: false,
                    });
                } else {
                    let lv = combo[ai].expect("factor level");
                    let is_base = base_levels[ai].is_some() && combo[ai] == base_levels[ai];
                    let is_base_none = base_levels[ai].is_none()
                        && factor_levels
                            .get(&a.var)
                            .and_then(|v| v.first())
                            .is_some_and(|&first_lv| lv == first_lv);
                    if is_base {
                        is_base_combo = true;
                    }
                    let lv_f = lv as f64;
                    for (dst, &xv) in vals.iter_mut().zip(vcol) {
                        if (xv - lv_f).abs() > 0.0 {
                            *dst = 0.0;
                        }
                    }
                    comps.push(FittedComponent::FactorLevel {
                        var: a.var.clone(),
                        level: lv,
                        tag: if is_base {
                            LevelTag::Base
                        } else if is_base_none {
                            LevelTag::BaseNone
                        } else {
                            LevelTag::Normal
                        },
                    });
                }
            }
            let rounded_off = vals.iter().zip(rounded_off).map(|(is_here, x)| is_here * x);
            let rounded_off = rounded_off.collect();
            for column in &continuous {
                for (dst, &xv) in vals.iter_mut().zip(*column) {
                    *dst *= xv;
                }
            }
            let idx = raw_cols.len();
            raw_cols.push(AnovaColMeta {
                term_idx: Some(ti),
                levels: combo,
                base_levels: base_levels.clone(),
                is_base_combo,
                components: comps,
                values: vals,
                rounded_off,
            });
            raw_scales.push(term_cont_scale);
            idxs.push(idx);
        }
        term_raw_indices.push(idxs);
    }

    let p_raw = raw_cols.len();
    // Black-box Stata 19.5: under `noconstant`, any all-base pure-factor cell (`1b.a`, `1b.b`,
    // `1b.a#1b.b` — where every atom is a factor atom with a base level currently at that base,
    // excluding `ibn.` which has `base_levels[ai] == None`) is excluded from the fitted subspace.
    let col_active: Vec<bool> = (0..p_raw)
        .map(|idx| {
            if has_const {
                true
            } else {
                let Some(ti) = raw_cols[idx].term_idx else {
                    return true;
                };
                let term = &terms[ti];
                let meta = &raw_cols[idx];
                let all_atoms_at_base = !term.atoms.is_empty()
                    && term.atoms.iter().enumerate().all(|(ai, a)| {
                        !a.is_continuous
                            && meta.base_levels[ai].is_some()
                            && meta.levels[ai] == meta.base_levels[ai]
                    });
                !all_atoms_at_base
            }
        })
        .collect();

    // Build Stata's regression-parameterized ordering (term columns, then `_cons`).
    let mut reg_order: Vec<usize> = Vec::with_capacity(p_raw);
    for idxs in &term_raw_indices {
        reg_order.extend_from_slice(idxs);
    }
    if has_const {
        reg_order.push(0);
    }

    let term_atom_sets: Vec<BTreeSet<(String, bool)>> = terms
        .iter()
        .map(|t| {
            t.atoms
                .iter()
                .map(|a| (a.var.clone(), a.is_continuous))
                .collect()
        })
        .collect();
    let is_structural_base_col = |raw_idx: usize| -> bool {
        let meta = &raw_cols[raw_idx];
        let Some(ti) = meta.term_idx else {
            return false;
        };
        let term = &terms[ti];
        let mut base_factor_positions = Vec::new();
        for (ai, a) in term.atoms.iter().enumerate() {
            if !a.is_continuous
                && meta.base_levels[ai].is_some()
                && meta.levels[ai] == meta.base_levels[ai]
            {
                base_factor_positions.push(ai);
            }
        }
        if base_factor_positions.is_empty() {
            return false;
        }
        // All atoms are base-level factors (both 1-factor main effects and interactions like
        // `1b.a#1b.b` — omitted both with and without `_cons`, unless `ibn.` removes the base).
        if base_factor_positions.len() == term.atoms.len() {
            return true;
        }
        // Removing some non-empty subset of base-level factor atoms leaves another term in model.
        let base_var_set: BTreeSet<(String, bool)> = base_factor_positions
            .iter()
            .map(|&ai| (term.atoms[ai].var.clone(), false))
            .collect();
        let my_set = &term_atom_sets[ti];
        for (oj, other_set) in term_atom_sets.iter().enumerate() {
            if oj == ti || other_set.len() >= my_set.len() || !other_set.is_subset(my_set) {
                continue;
            }
            if my_set
                .difference(other_set)
                .all(|a| base_var_set.contains(a))
            {
                return true;
            }
        }
        false
    };

    // Pivot candidates in Stata's forward order (`_cons` first if `!noconstant`, then non-base
    // columns term-by-term) and solve via centered/scaled MGS2 QR.
    let mut pivot_candidates: Vec<usize> = Vec::with_capacity(reg_order.len());
    if has_const {
        pivot_candidates.push(0);
    }
    for idxs in &term_raw_indices {
        for &raw_idx in idxs {
            if col_active[raw_idx] && !is_structural_base_col(raw_idx) {
                pivot_candidates.push(raw_idx);
            }
        }
    }

    let mut noise_dropped = vec![false; p_raw];
    let (kept_cand_order, b_cand, v_cand, basis) = solve_weighted_ols_qr(
        &raw_cols,
        &pivot_candidates,
        has_const,
        &y_fit,
        &w_fit,
        &sqrt_w,
        n_eff,
        y_mean,
        is_wide,
        &mut noise_dropped,
    )?;
    let kept_raw_set: BTreeSet<usize> = kept_cand_order.iter().copied().collect();
    let mut col_dropped_collinear = vec![false; p_raw];
    for &cand_idx in &pivot_candidates {
        if !kept_raw_set.contains(&cand_idx) {
            col_dropped_collinear[cand_idx] = true;
        }
    }
    // Distinguish float/rounding-noise collinear duplicates (and completely collinear
    // pure-continuous duplicate terms such as exact `double x2 = 2*x1`) from exact structural
    // aliases inside factor interactions (e.g. `arm##c.dose` with zero dose in control arm,
    // or empty base cells in `a##b##c.x`): exact structural aliases must remain in the
    // Goodnight Type III higher-order block so the Type III hypothesis is preserved.
    let mut term_all_dropped_cont = vec![false; terms.len()];
    for (ti, idxs) in term_raw_indices.iter().enumerate() {
        let is_pure_cont = terms[ti].atoms.iter().all(|a| a.is_continuous);
        if is_pure_cont && !idxs.is_empty() && idxs.iter().all(|i| !kept_raw_set.contains(i)) {
            term_all_dropped_cont[ti] = true;
        }
    }
    for i in 0..p_raw {
        let pure_cont_dropped = raw_cols[i]
            .term_idx
            .is_some_and(|ti| term_all_dropped_cont[ti]);
        col_dropped_collinear[i] =
            col_dropped_collinear[i] && (noise_dropped[i] || pure_cont_dropped);
    }
    let type1_ss = if sequential {
        compute_type1_ss(&basis, &term_raw_indices, &y_fit, &sqrt_w)
    } else {
        Vec::new()
    };

    // Permute QR solution from `kept_cand_order` into `reg_order` (`[term_cols..., _cons]`).
    let kept_reg_pos: Vec<usize> = reg_order
        .iter()
        .enumerate()
        .filter(|(_, raw_idx)| kept_raw_set.contains(raw_idx))
        .map(|(pos, _)| pos)
        .collect();
    let k_kept = kept_reg_pos.len();
    let mut cand_pos_for_reg: Vec<usize> = Vec::with_capacity(k_kept);
    for &pa in &kept_reg_pos {
        let ra = reg_order[pa];
        let cp = kept_cand_order
            .iter()
            .position(|&x| x == ra)
            .expect("kept raw idx in candidate solution");
        cand_pos_for_reg.push(cp);
    }
    let mut b_kept = vec![0.0_f64; k_kept];
    let mut xtx_inv = vec![0.0_f64; k_kept * k_kept];
    for a in 0..k_kept {
        let ca = cand_pos_for_reg[a];
        b_kept[a] = b_cand[ca];
        for b in 0..k_kept {
            let cb = cand_pos_for_reg[b];
            xtx_inv[a * k_kept + b] = v_cand[ca * k_kept + cb];
        }
    }

    // Embed exact centered-QR `(b_kept, xtx_inv)` as a symmetric generalized inverse `(b_raw, ginv)`
    // over `X_raw` (since `col(X_kept) == col(X_raw_active)`, every estimable contrast `L b` and
    // `L G^- L'` is mathematically identical AND retains full centered-QR precision).
    let mut b_raw = vec![0.0_f64; p_raw];
    let mut ginv_raw = vec![0.0_f64; p_raw * p_raw];
    for (a, &pa) in kept_reg_pos.iter().enumerate() {
        let ra = reg_order[pa];
        b_raw[ra] = b_kept[a];
        for (b, &pb) in kept_reg_pos.iter().enumerate() {
            let rb = reg_order[pb];
            ginv_raw[ra * p_raw + rb] = xtx_inv[a * k_kept + b];
        }
    }

    let (r0, col_norms) = build_scaled_qr_r0(
        &raw_cols,
        &raw_scales,
        &w_fit,
        &sqrt_w,
        n_eff,
        has_const,
        &basis,
        is_wide,
    );

    // The columns of `e(b)` add up in this order.
    let used = b_kept.iter().zip(&kept_reg_pos);
    let used = used.map(|(b, &pa)| (*b, &raw_cols[reg_order[pa]]));
    let fitted = match &few_rows {
        Some(few) => {
            let used = used.map(|(b, col)| UsedColumn {
                b,
                term: col.term_idx.map(|ti| &terms[ti]),
                levels: &col.levels,
            });
            few.fitted(&used.collect::<Vec<_>>(), &col_data)
        }
        None => {
            let mut of_cells = vec![0.0; n_fit];
            for (b, col) in used {
                for (fit, x) in of_cells.iter_mut().zip(&col.values) {
                    *fit += b * x;
                }
            }
            cell_of_row.iter().map(|&cell| of_cells[cell]).collect()
        }
    };

    Ok(AnovaFitSystem {
        depvar,
        varnames,
        terms,
        weight,
        has_const,
        sequential,
        dropemptycells,
        display,
        esample,
        sample_only,
        n_eff,
        sum_w_reported,
        aw_ll_adj,
        y,
        w,
        y_mean,
        yty,
        fitted,
        type1_ss,
        factor_levels,
        raw_cols,
        term_raw_indices,
        col_active,
        col_dropped_collinear,
        raw_scales,
        reg_order,
        kept_raw_set,
        kept_reg_pos,
        b_kept,
        xtx_inv,
        b_raw,
        ginv_raw,
        r0,
        col_norms,
    })
}

/// Execute `anova depvar [termlist] [if] [in] [aweight|fweight] [, options]`.
pub fn exec_anova(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    with_ts_columns(session, true, |session| exec_anova_inner(session, rest))
}

#[allow(clippy::too_many_lines)]
fn exec_anova_inner(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main_raw, opts_raw) = split_options(rest);
    // Replay: `anova` with empty main body replays active `anova` estimates.
    if main_raw.trim().is_empty() {
        let mut display = DisplayOptions::default();
        let opts_clean = {
            let t = opts_raw.trim();
            if t.chars().all(|c| c == ',' || c.is_whitespace()) {
                ""
            } else if t.starts_with(',') {
                t
            } else {
                t.trim_end_matches(',').trim()
            }
        };
        for opt in split_option_tokens(opts_clean) {
            let lower = opt.name.to_ascii_lowercase();
            if let Some(d) = abbreviated_display_option(&lower)
                && opt.arg.is_none()
            {
                display.set(d);
            } else if !matches!(
                lower.as_str(),
                "noomitted"
                    | "noemptycells"
                    | "baselevels"
                    | "allbaselevels"
                    | "nofvlabel"
                    | "fvlabel"
                    | "cformat"
                    | "pformat"
                    | "sformat"
                    | "fvwrap"
                    | "fvwrapon"
            ) {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
        let Some(est) = session.active_estimation().cloned() else {
            return Err(SessionError::runtime(301, "last estimates not found"));
        };
        if est.cmd != "anova" {
            return Err(SessionError::runtime(301, "last estimates not found"));
        }
        return est.publish_owned_with_display(session, DEFAULT_CONFIDENCE_LEVEL, display);
    }

    let parsed = parse_anova_command(session, rest)?;
    let sys = build_anova_fit_system(session, parsed)?;
    let n = sys.y.len();
    let p_raw = sys.raw_cols.len();
    let k_kept = sys.kept_reg_pos.len();

    // Refine partial (Type III) SS for maximal terms (terms with no strictly containing
    // higher-order term in the model): black-box Stata 19.5 computes their partial SS as the
    // exact Wald SS of their kept regression columns in `X_kept`, which matches Goodnight Type III
    // on standard hierarchical models AND handles non-hierarchical overlapping terms such as
    // `anova y a#b a#c` (`df_1 = 5`, `df_2 = 3`).
    let term_atom_sets: Vec<BTreeSet<(String, bool)>> = sys
        .terms
        .iter()
        .map(|t| {
            t.atoms
                .iter()
                .map(|a| (a.var.clone(), a.is_continuous))
                .collect()
        })
        .collect();
    let maximal: Vec<bool> = (0..sys.terms.len())
        .map(|ti| {
            let my_set = &term_atom_sets[ti];
            let has_higher =
                term_atom_sets.iter().enumerate().any(|(oj, oset)| {
                    oj != ti && oset.len() > my_set.len() && my_set.is_subset(oset)
                }) || sys
                    .terms
                    .iter()
                    .enumerate()
                    .any(|(oj, ot)| oj != ti && ot.strictly_contains(&sys.terms[ti]));
            !has_higher
        })
        .collect();
    let mut term_ss_df: Vec<(usize, f64)> = if sys.sequential {
        sys.type1_ss
    } else {
        compute_type3_ss(
            &sys.r0,
            &sys.col_norms,
            &sys.col_active,
            &sys.col_dropped_collinear,
            &sys.kept_raw_set,
            &sys.raw_scales,
            &sys.b_raw,
            &sys.ginv_raw,
            p_raw,
            sys.has_const,
            &sys.terms,
            &maximal,
            &sys.term_raw_indices,
        )?
    };
    if !sys.sequential {
        for ti in (0..sys.terms.len()).filter(|&ti| maximal[ti]) {
            let kept_pos_for_ti: Vec<usize> = sys
                .kept_reg_pos
                .iter()
                .enumerate()
                .filter(|&(_, &pa)| sys.raw_cols[sys.reg_order[pa]].term_idx == Some(ti))
                .map(|(ki, _)| ki)
                .collect();
            let df_k = kept_pos_for_ti.len();
            if df_k == 0 {
                term_ss_df[ti] = (0, 0.0);
                continue;
            }
            let mut sub_inv = vec![0.0; df_k * df_k];
            for (r, &kr) in kept_pos_for_ti.iter().enumerate() {
                for (c, &kc) in kept_pos_for_ti.iter().enumerate() {
                    sub_inv[r * df_k + c] = sys.xtx_inv[kr * k_kept + kc];
                }
            }
            let sub_b: Vec<f64> = kept_pos_for_ti.iter().map(|&k| sys.b_kept[k]).collect();
            let q = wald_statistic(&sub_b, &sub_inv, df_k).ok_or_else(|| {
                SessionError::runtime(498, "singular covariance block in anova Wald SS")
            })?;
            term_ss_df[ti] = (df_k, q.max(0.0));
        }
    }

    // Compute exact RSS, TSS, MSS, df_m, df_r, RMSE, F, R2, R2_a, ll, ll_0.
    let mut rss = 0.0_f64;
    let mut tss_centered = 0.0_f64;
    for i in 0..n {
        let r_i = sys.y[i] - sys.fitted[i];
        rss += sys.w[i] * r_i * r_i;
        let dy = sys.y[i] - sys.y_mean;
        tss_centered += sys.w[i] * dy * dy;
    }
    let tss = if sys.has_const { tss_centered } else { sys.yty };
    let mss = (tss - rss).max(0.0);
    let rank = k_kept;
    let df_m = if sys.has_const {
        rank.saturating_sub(1) as f64
    } else {
        rank as f64
    };
    let df_r = (sys.n_eff - rank as f64).max(0.0);
    let mse = if df_r > 0.0 { rss / df_r } else { f64::NAN };
    let rmse = if mse.is_finite() && mse >= 0.0 {
        mse.sqrt()
    } else {
        f64::NAN
    };
    let f_model = if df_m == 0.0 {
        0.0
    } else if df_m > 0.0 && df_r > 0.0 && mse > 0.0 {
        (mss / df_m) / mse
    } else {
        f64::NAN
    };
    let r2 = if df_m == 0.0 {
        0.0
    } else if tss > 0.0 {
        mss / tss
    } else {
        f64::NAN
    };
    let r2_a = if df_r > 0.0 && tss > 0.0 {
        let denom_df = sys.n_eff - if sys.has_const { 1.0 } else { 0.0 };
        if denom_df > 0.0 {
            1.0 - (1.0 - r2) * (denom_df / df_r)
        } else {
            f64::NAN
        }
    } else {
        f64::NAN
    };
    let ll = if rss > 0.0 {
        -0.5 * sys.n_eff * (1.0 + (2.0 * PI).ln() + (rss / sys.n_eff).ln()) + sys.aw_ll_adj
    } else {
        f64::NAN
    };
    let ll_0 = if sys.has_const && tss_centered > 0.0 {
        -0.5 * sys.n_eff * (1.0 + (2.0 * PI).ln() + (tss_centered / sys.n_eff).ln()) + sys.aw_ll_adj
    } else {
        f64::NAN
    };

    // Assemble final `e(b)`, `e(V)`, `stripes`, and `FittedDesignSpec` (respecting `dropemptycells`).
    let mut out_raw_indices: Vec<usize> = Vec::with_capacity(sys.reg_order.len());
    for &raw_idx in &sys.reg_order {
        let kept = sys.kept_raw_set.contains(&raw_idx);
        let is_empty_cell = !kept
            && !sys.raw_cols[raw_idx].is_base_combo
            && sys.raw_cols[raw_idx].values.iter().all(|&v| v == 0.0);
        if sys.dropemptycells && is_empty_cell {
            continue;
        }
        out_raw_indices.push(raw_idx);
    }
    let k_full = out_raw_indices.len();
    let mut b_full = vec![0.0; k_full];
    let mut v_full = vec![0.0; k_full * k_full];
    let mut kept_to_out: Vec<usize> = Vec::with_capacity(k_kept);
    for &pa in &sys.kept_reg_pos {
        let ra = sys.reg_order[pa];
        let out_pos = out_raw_indices
            .iter()
            .position(|&x| x == ra)
            .expect("kept col present in output");
        kept_to_out.push(out_pos);
    }
    for (a, &oa) in kept_to_out.iter().enumerate() {
        b_full[oa] = sys.b_kept[a];
        if mse.is_finite() {
            for (b, &ob) in kept_to_out.iter().enumerate() {
                v_full[oa * k_full + ob] = mse * sys.xtx_inv[a * k_kept + b];
            }
        }
    }

    let mut columns: Vec<FittedColumnSpec> = Vec::with_capacity(k_full);
    let mut stripes: Vec<(String, String)> = Vec::with_capacity(k_full);
    for &raw_idx in &out_raw_indices {
        let meta = &sys.raw_cols[raw_idx];
        let is_kept = sys.kept_raw_set.contains(&raw_idx);
        let is_omitted = !is_kept;
        let term_str = match meta.term_idx {
            None => "_cons".to_string(),
            Some(ti) => format_anova_stripe(
                &sys.terms[ti].atoms,
                &sys.terms[ti].seps,
                &meta.levels,
                &meta.base_levels,
                &meta.components,
                is_omitted,
            ),
        };
        let stripe = (String::new(), term_str);
        stripes.push(stripe.clone());
        let is_empty = !is_kept && !meta.is_base_combo && meta.values.iter().all(|&v| v == 0.0);
        columns.push(FittedColumnSpec {
            stripe,
            components: meta.components.clone(),
            is_base: is_omitted && meta.is_base_combo,
            is_empty,
            is_duplicate: false,
            is_omitted,
            drops_predicted_obs: false,
            perfect_pred_kept_value: 0.0,
        });
    }

    let ds = session.dataset();
    let mut design = FittedDesignSpec {
        equation: String::new(),
        columns,
        factor_levels: sys.factor_levels,
        include_constant: sys.has_const,
        aliases: None,
        alias_snapshot: None,
    };
    design.aliases = match &sys.sample_only {
        Some(rows) => DesignAliases::compute_from_snapshot(&design, rows),
        None => DesignAliases::compute(&design, ds, &sys.esample),
    };

    // Populate exact Stata 19.5 `e()` scalars and macros.
    let mut scalars = BTreeMap::new();
    put(&mut scalars, "N", sys.n_eff);
    put(&mut scalars, "sum_w", sys.sum_w_reported);
    put(&mut scalars, "df_m", df_m);
    put(&mut scalars, "df_r", df_r);
    put(&mut scalars, "F", f_model);
    put(&mut scalars, "r2", r2);
    put(&mut scalars, "r2_a", r2_a);
    put(&mut scalars, "rmse", rmse);
    put(&mut scalars, "mss", mss);
    put(&mut scalars, "rss", rss);
    put(&mut scalars, "ll", ll);
    if sys.has_const {
        put(&mut scalars, "ll_0", ll_0);
    }
    put(&mut scalars, "rank", rank as f64);
    put(&mut scalars, "version", 2.0);

    let mut macros = BTreeMap::new();
    put_macros(
        &mut macros,
        &[
            ("cmd", "anova"),
            ("cmdline", &format!("anova {}", rest.trim())),
            ("depvar", &sys.depvar),
            ("varnames", &sys.varnames.join(" ")),
            (
                "sstype",
                if sys.sequential {
                    "sequential"
                } else {
                    "partial"
                },
            ),
            ("model", "ols"),
            ("predict", "regres_p"),
            ("estat_cmd", "anova_estat"),
            ("properties", "b V"),
        ],
    );
    put_weight_macros(&mut macros, sys.weight.as_ref());

    for (ti, term) in sys.terms.iter().enumerate() {
        let k1 = ti + 1;
        let (df_k, ss_k) = term_ss_df[ti];
        macros.insert(format!("term_{k1}"), term.name.clone());
        if df_k > 0 {
            put(&mut scalars, &format!("ss_{k1}"), ss_k);
        } else if sys.sequential {
            put(&mut scalars, &format!("ss_{k1}"), 0.0);
        } else {
            put(&mut scalars, &format!("ss_{k1}"), f64::NAN);
        }
        put(&mut scalars, &format!("df_{k1}"), df_k as f64);
        if let Some(err_idx) = term.error_term {
            let (df_d, ss_d) = term_ss_df[err_idx];
            macros.insert(format!("errorterm_{k1}"), sys.terms[err_idx].name.clone());
            if df_d > 0 {
                put(&mut scalars, &format!("ssdenom_{k1}"), ss_d);
            } else if sys.sequential {
                put(&mut scalars, &format!("ssdenom_{k1}"), 0.0);
            } else {
                put(&mut scalars, &format!("ssdenom_{k1}"), f64::NAN);
            }
            put(&mut scalars, &format!("dfdenom_{k1}"), df_d as f64);
            if df_k > 0 && df_d > 0 && ss_d > 0.0 {
                let f_k = (ss_k / df_k as f64) / (ss_d / df_d as f64);
                put(&mut scalars, &format!("F_{k1}"), f_k);
            } else {
                put(&mut scalars, &format!("F_{k1}"), f64::NAN);
            }
        } else if !term.is_terminal_error {
            if df_k > 0 && df_r > 0.0 && mse > 0.0 {
                let f_k = (ss_k / df_k as f64) / mse;
                put(&mut scalars, &format!("F_{k1}"), f_k);
            } else {
                put(&mut scalars, &format!("F_{k1}"), f64::NAN);
            }
        }
    }

    let anova_state = AnovaTestState {
        varnames: sys.varnames,
        terms: sys.terms,
        has_const: sys.has_const,
        p_raw,
        term_raw_indices: sys.term_raw_indices,
        col_active: sys.col_active,
        col_dropped_collinear: sys.col_dropped_collinear,
        raw_scales: sys.raw_scales,
        kept_raw_set: sys.kept_raw_set,
        b_raw: sys.b_raw,
        ginv_raw: sys.ginv_raw,
        r0: sys.r0,
        col_norms: sys.col_norms,
    };

    let result = EstimationResult {
        cmd: "anova".to_string(),
        depvar: sys.depvar,
        title: "Analysis of variance".to_string(),
        stripes,
        b: b_full,
        v: v_full,
        scalars,
        macros,
        extra_matrices: BTreeMap::new(),
        esample: sys.esample,
        design,
        absorbed_fe: Vec::new(),
        absorbed_constant_shift: 0.0,
        prediction_link: PredictionLink::Linear,
        use_t_dist: true,
        areg_sample_signature: None,
        ml_model: None,
        anova_state: Some(Box::new(anova_state)),
    };
    result.publish_owned_with_display(session, DEFAULT_CONFIDENCE_LEVEL, sys.display)
}

/// Evaluate exact Stata 19.5 Type III (partial) `(df, ss)` for a subset of ANOVA term indices
/// `target_term_indices` using only the compact stored [`AnovaTestState`]:
/// - For a single term `S = {t}`: standard Goodnight Type III (`before = other`, `K = raw(t)`,
///   `higher = raw(strict supersets)`, plus under `noconstant` inactive all-base columns from
///   terms strictly contained in `higher`).
/// - For multiple terms `S` (`|S| >= 2`): exact Stata multi-term Type III (`before = kept(non-S
///   non-strict-superset-of-union(S))`, `K = kept(S)`, `higher = raw(strict-superset-of-union(S))`
///   plus under `noconstant` inactive all-base columns from lower terms strictly contained in
///   `higher`).
fn eval_anova_test_subset(
    state: &AnovaTestState,
    target_term_indices: &[usize],
) -> Result<(usize, f64), SessionError> {
    let p_raw = state.p_raw;
    let m = state.terms.len();
    if target_term_indices.len() == 1 {
        let k = target_term_indices[0];
        let higher: Vec<usize> = (0..m)
            .filter(|&j| j != k && state.terms[j].strictly_contains(&state.terms[k]))
            .collect();
        let other: Vec<usize> = (0..m).filter(|&j| j != k && !higher.contains(&j)).collect();
        let mut before_cols = Vec::new();
        let mut k_cols = Vec::new();
        let mut higher_cols = Vec::new();
        if state.has_const {
            before_cols.push(0);
            for &j in &other {
                for &c in &state.term_raw_indices[j] {
                    if state.kept_raw_set.contains(&c) {
                        before_cols.push(c);
                    }
                }
            }
            for &c in &state.term_raw_indices[k] {
                if !state.col_dropped_collinear[c] {
                    k_cols.push(c);
                }
            }
            for &j in &higher {
                let has_cont = state.terms[j].atoms.iter().any(|a| a.is_continuous);
                for &c in &state.term_raw_indices[j] {
                    if !has_cont || !state.col_dropped_collinear[c] {
                        higher_cols.push(c);
                    }
                }
            }
        } else {
            let mut inactive_lower = Vec::new();
            for &j in &other {
                for &c in &state.term_raw_indices[j] {
                    if state.kept_raw_set.contains(&c) {
                        before_cols.push(c);
                    } else if !state.col_active[c]
                        && !state.col_dropped_collinear[c]
                        && !higher.is_empty()
                    {
                        inactive_lower.push(c);
                    }
                }
            }
            for &c in &state.term_raw_indices[k] {
                if state.col_dropped_collinear[c] {
                    continue;
                }
                if state.col_active[c] {
                    k_cols.push(c);
                } else if !higher.is_empty() {
                    inactive_lower.push(c);
                }
            }
            if !higher.is_empty() {
                higher_cols.extend_from_slice(&inactive_lower);
                for &j in &higher {
                    let has_cont = state.terms[j].atoms.iter().any(|a| a.is_continuous);
                    for &c in &state.term_raw_indices[j] {
                        if !has_cont || !state.col_dropped_collinear[c] {
                            higher_cols.push(c);
                        }
                    }
                }
            }
        }
        return eval_goodnight_block(
            &state.r0,
            &state.col_norms,
            &state.raw_scales,
            &state.b_raw,
            &state.ginv_raw,
            p_raw,
            &before_cols,
            &k_cols,
            &higher_cols,
        );
    }

    let target_set: BTreeSet<usize> = target_term_indices.iter().copied().collect();
    let mut union_fac: BTreeSet<&str> = BTreeSet::new();
    let mut union_cont: BTreeSet<&str> = BTreeSet::new();
    for &ti in &target_set {
        for a in &state.terms[ti].atoms {
            if a.is_continuous {
                union_cont.insert(a.var.as_str());
            } else {
                union_fac.insert(a.var.as_str());
            }
        }
    }
    let mut higher_terms: Vec<usize> = Vec::new();
    for (ti, term) in state.terms.iter().enumerate() {
        if target_set.contains(&ti) {
            continue;
        }
        let mut t_fac: BTreeSet<&str> = BTreeSet::new();
        let mut t_cont: BTreeSet<&str> = BTreeSet::new();
        for a in &term.atoms {
            if a.is_continuous {
                t_cont.insert(a.var.as_str());
            } else {
                t_fac.insert(a.var.as_str());
            }
        }
        if t_cont == union_cont && t_fac.len() > union_fac.len() && union_fac.is_subset(&t_fac) {
            higher_terms.push(ti);
        }
    }
    let higher_set: BTreeSet<usize> = higher_terms.iter().copied().collect();

    let mut before_cols = Vec::new();
    if state.has_const && state.kept_raw_set.contains(&0) {
        before_cols.push(0);
    }
    let mut k_cols = Vec::new();
    let mut higher_cols = Vec::new();
    let mut inactive_lower = Vec::new();
    for (ti, term) in state.terms.iter().enumerate() {
        if target_set.contains(&ti) {
            for &c in &state.term_raw_indices[ti] {
                if state.kept_raw_set.contains(&c) {
                    k_cols.push(c);
                } else if !state.has_const
                    && !higher_terms.is_empty()
                    && !state.col_active[c]
                    && !state.col_dropped_collinear[c]
                {
                    inactive_lower.push(c);
                }
            }
        } else if higher_set.contains(&ti) {
            let has_cont = term.atoms.iter().any(|a| a.is_continuous);
            for &c in &state.term_raw_indices[ti] {
                if !has_cont || !state.col_dropped_collinear[c] {
                    higher_cols.push(c);
                }
            }
        } else {
            for &c in &state.term_raw_indices[ti] {
                if state.kept_raw_set.contains(&c) {
                    before_cols.push(c);
                } else if !state.has_const
                    && !higher_terms.is_empty()
                    && !state.col_active[c]
                    && !state.col_dropped_collinear[c]
                {
                    inactive_lower.push(c);
                }
            }
        }
    }
    if !state.has_const && !higher_terms.is_empty() && !inactive_lower.is_empty() {
        let mut combined_higher = inactive_lower;
        combined_higher.extend_from_slice(&higher_cols);
        higher_cols = combined_higher;
    }
    eval_goodnight_block(
        &state.r0,
        &state.col_norms,
        &state.raw_scales,
        &state.b_raw,
        &state.ginv_raw,
        p_raw,
        &before_cols,
        &k_cols,
        &higher_cols,
    )
}

/// Handle `test <term>`, `test <term1> <term2> ...`, and `test <terms> / <errterm>` after `anova`.
/// Returns `Ok(Some(()))` when handled as an ANOVA term test, or `Ok(None)` to fall through to
/// standard linear-equation `test` (e.g. `test 2.a = 3.a` or bare continuous `test income`).
pub(crate) fn try_exec_anova_test(
    session: &mut StataSession,
    main: &str,
) -> Result<Option<()>, SessionError> {
    if session.e_returns().get_macro("cmd") != Some("anova") {
        return Ok(None);
    }
    let e = session.e_returns().clone();
    let trimmed = main.trim();
    if trimmed.is_empty() || trimmed.contains('=') || trimmed.contains('(') {
        return Ok(None);
    }

    // Collect posted ANOVA terms `(index_1based, name, ss, df)`.
    let mut anova_terms: Vec<(usize, String, f64, f64)> = Vec::new();
    let mut k = 1usize;
    while let Some(name) = e.get_macro(&format!("term_{k}")) {
        let ss = match e.get_scalar(&format!("ss_{k}")) {
            Some(StataScalar::Float(v)) => *v,
            _ => f64::NAN,
        };
        let df = match e.get_scalar(&format!("df_{k}")) {
            Some(StataScalar::Float(v)) => *v,
            _ => f64::NAN,
        };
        anova_terms.push((k, name.to_string(), ss, df));
        k += 1;
    }
    if anova_terms.is_empty() {
        return Ok(None);
    }

    let stored_state = session
        .active_estimation()
        .and_then(|est| est.anova_state.clone());
    let stored_varnames: Vec<String> = if let Some(ref st) = stored_state {
        st.varnames.clone()
    } else {
        e.get_macro("varnames")
            .map(|s| s.split_whitespace().map(str::to_string).collect())
            .unwrap_or_default()
    };

    let resolve_test_var = |raw: &str| -> Result<String, SessionError> {
        if let Some(found) = resolve_anova_var_from_names(&stored_varnames, raw) {
            return Ok(found);
        }
        resolve_anova_var(session, raw)
    };

    let term_multiset = |term: &AnovaTerm| -> BTreeMap<(String, bool), usize> {
        let mut m = BTreeMap::new();
        for a in &term.atoms {
            *m.entry((a.var.clone(), a.is_continuous)).or_insert(0) += 1;
        }
        m
    };

    let find_term = |raw_tok: &str| -> Option<(usize, f64, f64)> {
        let parsed = parse_anova_term_token_with(&resolve_test_var, raw_tok).ok()?;
        if parsed.len() != 1 {
            return None;
        }
        let target = &parsed[0].name;
        if let Some(&(idx, _, ss, df)) = anova_terms.iter().find(|(_, n, _, _)| n == target) {
            return Some((idx, ss, df));
        }
        if let Some(ref st) = stored_state {
            let target_ms = term_multiset(&parsed[0]);
            if let Some((pos, _)) = st
                .terms
                .iter()
                .enumerate()
                .find(|(_, t)| term_multiset(t) == target_ms)
            {
                let idx = pos + 1;
                if let Some(&(_, _, ss, df)) = anova_terms.iter().find(|(i, _, _, _)| *i == idx) {
                    return Some((idx, ss, df));
                }
            }
        }
        None
    };

    let (num_tok, den_tok) = if let Some((l, r)) = trimmed.split_once('/') {
        (l.trim(), Some(r.trim()))
    } else {
        (trimmed, None)
    };
    let num_parts: Vec<&str> = num_tok.split_whitespace().collect();
    if num_parts.is_empty() {
        return Ok(None);
    }

    // Black-box Stata 19.5: bare `test x` (WITHOUT `c.` prefix and without `/`) on a continuous
    // covariate in `anova` falls through to standard linear coefficient `test` (posting `r(F)`,
    // `r(df)`, `r(df_r)`, `r(p)`, `r(drop)`), whereas `test c.x` runs the ANOVA term test
    // (posting `r(F)`, `r(df)`, `r(df_r)`, `r(ss)`, `r(rss)`).
    let has_c_prefix = num_parts[0].starts_with("c.") || num_parts[0].starts_with("C.");
    if den_tok.is_none()
        && num_parts.len() == 1
        && !has_c_prefix
        && !num_parts[0].contains('#')
        && !num_parts[0].contains('|')
        && let Some(b_mat) = e.get_matrix("b")
        && let Ok(resolved) = resolve_test_var(num_parts[0])
        && b_mat
            .col_stripes
            .iter()
            .any(|(_, c)| c == &resolved || c == &format!("o.{resolved}"))
    {
        return Ok(None);
    }

    // Resolve all numerator term indices (1-based) and optional denominator term index.
    let mut num_term_idxs: Vec<(usize, f64, f64)> = Vec::with_capacity(num_parts.len());
    for tok in &num_parts {
        let Some(hit) = find_term(tok) else {
            return Ok(None);
        };
        if !num_term_idxs.iter().any(|(i, _, _)| *i == hit.0) {
            num_term_idxs.push(hit);
        }
    }
    let den_term_info: Option<(usize, f64, f64)> = match den_tok {
        Some(dt) if !dt.is_empty() => {
            let Some(hit) = find_term(dt) else {
                return Err(SessionError::runtime(
                    198,
                    format!("error term {dt} not found in anova model"),
                ));
            };
            Some(hit)
        }
        _ => None,
    };

    let is_sequential = e.get_macro("sstype") == Some("sequential");
    // Black-box Stata 19.5: the residual part is that of the fit, whatever a program has stored.
    let own = |name: &str| match session.active_estimation()?.scalars.get(name) {
        Some(StataScalar::Float(v)) => Some(*v),
        _ => None,
    };
    let stored = |name: &str| match e.get_scalar(name) {
        Some(StataScalar::Float(v)) => Some(*v),
        _ => None,
    };
    let fitted = crate::estimation::postest::fitted_df_r(session);
    let residual = match fitted.zip(own("rss")) {
        Some((df_r, rss)) => (rss, df_r),
        None => (
            stored("rss").unwrap_or(f64::NAN),
            stored("df_r").unwrap_or(f64::NAN),
        ),
    };
    // Fast path: single-term numerator after `partial` ANOVA can read `e(ss_k)` / `e(df_k)`
    // directly without running Goodnight.
    let ((ss_num, df_num), (rss_den, df_den)) = if !is_sequential && num_term_idxs.len() == 1 {
        let (_, ss_n, df_n) = num_term_idxs[0];
        let den = match den_term_info {
            Some((_, ss_d, df_d)) => (ss_d, df_d),
            None => residual,
        };
        ((ss_n, df_n), den)
    } else {
        // Multi-term `test` or `test` after `, sequential`: evaluate exact partial (Type III)
        // Goodnight SS purely from the stored `AnovaTestState` (zero dataset reads!).
        let state = stored_state.ok_or_else(|| {
            SessionError::runtime(301, "stored anova postestimation state not found")
        })?;
        let num_0based: Vec<usize> = num_term_idxs.iter().map(|(i, _, _)| i - 1).collect();
        let (df_n, ss_n) = eval_anova_test_subset(&state, &num_0based)?;
        let den = match den_term_info {
            Some((den_1based, ss_d, df_d)) => {
                if is_sequential {
                    let (d_df, d_ss) = eval_anova_test_subset(&state, &[den_1based - 1])?;
                    (d_ss, d_df as f64)
                } else {
                    (ss_d, df_d)
                }
            }
            None => residual,
        };
        ((ss_n, df_n as f64), den)
    };

    let f_val = if df_num > 0.0 && df_den > 0.0 && rss_den > 0.0 {
        (ss_num / df_num) / (rss_den / df_den)
    } else {
        f64::NAN
    };
    let r = session.r_returns_mut();
    r.clear();
    r.set_scalar("ss", StataScalar::from_f64(ss_num));
    r.set_scalar("df", StataScalar::from_f64(df_num));
    r.set_scalar("rss", StataScalar::from_f64(rss_den));
    r.set_scalar("df_r", StataScalar::from_f64(df_den));
    r.set_scalar("F", StataScalar::from_f64(f_val));
    session.write_output_line(&format!("F({:.0}, {:.0}) = {:8.2}", df_num, df_den, f_val));
    Ok(Some(()))
}
