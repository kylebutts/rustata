//! Structured graphics commands (`twoway`, `graph`, `histogram`, `binscatter`, `coefplot`).
//!
//! Every graphics command is dispatched here by `runtime/mod.rs` (including the `twoway`
//! plottype shorthands `scatter`, `sc`, `line`, `connected`, which arrive as
//! `exec_twoway(session, "<plottype> ...")`). A graph is recorded on the session as a
//! [`PlotSpec`] through [`StataSession::next_plot_id`] and [`StataSession::push_plot`], carrying
//! the exact plotted data, the kernel-resolved axes ([`PlotSpec::x_axis`] / [`PlotSpec::y_axis`])
//! and a deterministic standalone SVG rendering ([`PlotSpec::svg`]); `graph export` writes that
//! SVG to a path authorised by [`graph_export_path`].
//!
//! Plotted data:
//!
//! - `twoway` (`scatter`, `line`, `connected`, `bar`, `rcap`, `area`, `lfit`; layered
//!   `(plot) (plot)`, `||`-separated, or a single shorthand plot) keeps every observation of the
//!   global and per-plot `if`/`in` sample with non-missing coordinates, in data order (`sort`
//!   sorts on x). Each y variable is one series. `lfit y x` is the exact OLS line of the filtered
//!   non-missing sample, drawn between the smallest and largest x. `rcap y1 y2 x` keeps
//!   `(x, min, max)`. `by()` draws one facet per group (sorted; missing groups dropped unless
//!   `by(..., missing)`), with layers in panel-major order (`metadata.series_count` per panel).
//! - `histogram` follows black-box Stata 19.5 rules: bins `[a, b)` with the last bin closed;
//!   the default bin count is `floor(min(sqrt(N), 10 ln(N) / ln(10)))` (at least 1);
//!   `width(#)` gives `ceil((max - start) / width)` bins; a zero range uses width 1; `discrete`
//!   draws one bar of the minimum gap width centred on each distinct value; `start()` above the
//!   minimum, `bin()` with `width()`, or two height scales are `r(198)`, `bin(0)` is `r(125)`,
//!   and an empty sample is `r(2000)`. `by()` facets share the bins of the whole sample; each
//!   facet's heights are scaled by its own N.
//! - `binscatter` residualizes every y and x on `controls()` and the `absorb()` fixed effects
//!   (Frisch-Waugh-Lovell: exact group demeaning, alternating projections for several effects,
//!   then an OLS projection on the demeaned controls), adds the sample means back, cuts x into
//!   `nquantiles()` bins with Stata's `xtile` rule, and plots the within-bin means. The
//!   `linetype(lfit)` slope is the OLS slope on the residualized data, which equals the `x`
//!   coefficient of `reghdfe y x controls, absorb(fe)`. With `by()` each group is residualized,
//!   binned and fitted on its own sample. Fit parameters are kept in `metadata.fits`.
//! - `coefplot` reads `e(b)`, `e(V)` and `e(df_r)` of the active or stored estimates, keeps the
//!   `(equation, term)` stripes (dropping `o.` omitted and `b.` base columns unless kept
//!   explicitly or with `omitted` / `baselevels`), and posts `b +/- crit * sqrt(V[i,i])` at
//!   `level()` with a Student-t critical value on `e(df_r)` when it is posted, else normal.
//!
//! Drawing follows the Rustata visual design system (v1.0): a fixed eight-colour
//! colour-blind-safe [`SERIES_PALETTE`] referenced by [`PlotLayer::palette_slot`], a white
//! 720-wide canvas, left and bottom spines only, horizontal gridlines (vertical for a horizontal
//! `coefplot`), one sans-serif stack, U+2212 minus signs, and data marks only inside
//! `<g class="rs-marks">`.

use std::cell::{LazyCell, RefCell};
use std::cmp::Ordering;
use std::collections::btree_map::Entry;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::rc::Rc;

use serde::{Deserialize, Serialize};
use serde_json::json;
use statrs::distribution::{ContinuousCDF, Normal, StudentsT};

use crate::commands::{
    InRange, ParsedOption, eval_row_mask, extract_if_in, parse_options, resolve_varlist,
    split_command_clauses, split_options, split_options_relocated, split_quoted_tokens,
    unquote_stata_string,
};
use crate::dataset::{
    ColumnData, PackedDouble, PackedNum, RowGroups, StataDataset, StataNum, StataValue,
    StataVariable, sort_numbers, ts_ops,
};
use crate::plot::{
    AxisSpec, AxisTick, CoefEntry, HistogramBin, HistogramScale, LayerStyle, LegendPosition,
    LegendSpec, Orientation, PlotKind, PlotLayer, PlotPanel, PlotSpec,
};
use crate::runtime::ado_loader::strip_enclosing_quotes;
use crate::runtime::control_flow::{NumlistItem, visit_numlist};
use crate::runtime::expr::{Expr, eval_expr, parse_expr};
use crate::runtime::expr_ext::reset_running_sums;
use crate::runtime::relocate_post_option_qualifiers;
use crate::session::inner_sorts::Run;
use crate::session::{
    MatrixCell, PathAccess, ReturnStore, SessionError, StataMatrix, StataScalar, StataSession,
};

mod addplot;
mod bar;
mod colors;
mod combine;
mod contour;
mod export;
mod gr_edit;
mod marginsplot;
mod matrix;
mod pie;
mod smooth;
mod standalone;
mod symbols;
use symbols::Symbol;

pub use addplot::exec_addplot;
pub(crate) use colors::resolve_stata_color;
pub use combine::exec_grc1leg;
pub(crate) use gr_edit::parse_stata_width;
pub use gr_edit::{GR_EDIT_WARN_PREFIX, exec_gr_edit};
pub use marginsplot::exec_marginsplot;
pub(crate) use standalone::record_power_graph;
pub use standalone::{
    exec_ac, exec_kdensity_graph, exec_lowess, exec_lpoly, exec_pac, kdensity_draws_graph,
};

/// Diagnostic prefix of a graphics command (or graph family) that is not implemented yet.
pub const GRAPHICS_STUB_MESSAGE: &str = "graphics command not yet implemented";

/// Return code of a graphics command (or graph family) that is not implemented yet.
pub const GRAPHICS_STUB_RC: i32 = 199;

// =============================================================================================
// Visual design constants (Rustata visual design system v1.0, Appendix A)
// =============================================================================================

/// Canvas width (every figure is 720 user units wide).
pub const CANVAS_W: f64 = 720.0;
/// Single-panel canvas height (16:10).
pub const CANVAS_H: f64 = 450.0;

/// Background of every exported figure.
pub const CANVAS: &str = "#FFFFFF";
/// Title, axis titles, facet headers, coefplot term labels.
pub const INK: &str = "#14181F";
/// Tick labels, subtitle, legend labels.
pub const INK_2: &str = "#4A5361";
/// Notes and the legend's "+N more".
pub const INK_3: &str = "#667080";
/// Left and bottom spines and tick marks.
pub const SPINE: &str = "#8B93A0";
/// Major gridlines.
pub const GRID: &str = "#E4E7EB";
/// `xline()` / `yline()` reference lines.
pub const REFLINE: &str = "#5B6470";
/// Dash pattern of reference lines.
pub const REFLINE_DASH: &str = "4 3";

/// The eight series colours, in slot order (never reordered).
pub const SERIES_PALETTE: [&str; 8] = [
    "#2953B4", // 0 cobalt
    "#C55638", // 1 oxide
    "#2BA19D", // 2 teal
    "#B49100", // 3 ochre
    "#7E3E75", // 4 plum
    "#325909", // 5 moss
    "#777DD2", // 6 iris
    "#303745", // 7 graphite
];
/// Each series colour at 72% over the canvas (bar and histogram fills).
pub const SERIES_TINT: [&str; 8] = [
    "#6583C9", "#D58570", "#66BBB8", "#C9B047", "#A2749C", "#6B874E", "#9DA1DF", "#6A6F79",
];
/// Histogram bar stroke (a canvas-coloured hairline between bins).
pub const HIST_STROKE: &str = "#FFFFFF";
/// `rcap` whiskers after a bar or standing alone (graphite, slot 7).
pub const RCAP_NEUTRAL: &str = "#303745";
/// Slot of [`RCAP_NEUTRAL`].
pub const RCAP_NEUTRAL_SLOT: u8 = 7;
/// Fill opacity of `area` washes.
pub const AREA_FILL_OPACITY: &str = "0.2";
/// Fill opacity of confidence ribbons (`rarea`, the `lfitci` band; no stroke).
pub const RIBBON_FILL_OPACITY: &str = "0.16";

/// The figure font stack (set once on the root `<svg>`).
pub const FONT_SANS: &str =
    "Helvetica, Arial, 'Liberation Sans', 'Nimbus Sans', 'DejaVu Sans', sans-serif";
/// Title size (weight 700, line box 20, baseline +15).
pub const TITLE_PX: f64 = 15.0;
/// Subtitle size (weight 400, line box 16, baseline +12).
pub const SUBTITLE_PX: f64 = 12.0;
/// Axis title size.
pub const AXIS_TITLE_PX: f64 = 12.0;
/// Tick label size.
pub const TICK_PX: f64 = 11.0;
/// `by()` facet header size (weight 700).
pub const FACET_PX: f64 = 11.0;
/// Legend label size.
pub const LEGEND_PX: f64 = 11.0;

pub const PAD_L: f64 = 16.0;
pub const PAD_R: f64 = 20.0;
pub const PAD_T: f64 = 16.0;
pub const PAD_B: f64 = 12.0;
pub const TITLE_LH: f64 = 20.0;
pub const SUB_GAP: f64 = 2.0;
pub const SUB_LH: f64 = 16.0;
pub const LEG_GAP: f64 = 8.0;
pub const LEG_ROW: f64 = 16.0;
pub const LEG_ROW_GAP: f64 = 4.0;
pub const LEG_KEY_GAP: f64 = 6.0;
pub const LEG_ITEM_GAP: f64 = 16.0;
pub const LEG_MAX_ROWS: usize = 3;
pub const HEAD_GAP: f64 = 14.0;
pub const YTITLE_BOX: f64 = 16.0;
pub const YTITLE_GAP: f64 = 8.0;
pub const TICK: f64 = 4.0;
pub const TICK_GAP: f64 = 4.0;
pub const XLAB_LH: f64 = 14.0;
pub const XTITLE_GAP: f64 = 6.0;
pub const XTITLE_LH: f64 = 16.0;
pub const INSET: f64 = 12.0;
pub const MIN_PLOT_H: f64 = 120.0;
pub const TICK_TARGET: usize = 6;
pub const TICK_TARGET_BY_X: usize = 4;
pub const TICK_TARGET_BY_Y: usize = 5;

pub const BY_GAP_X: f64 = 28.0;
pub const BY_GAP_Y: f64 = 12.0;
pub const BY_FACET_H: f64 = 20.0;
/// `by()` panel height / panel width, clamped to `120..=300`.
pub const BY_ASPECT: f64 = 0.72;

pub const LINE_W: &str = "2";
pub const AREA_LINE_W: &str = "1.5";
pub const BAR_WIDTH_RATIO: f64 = 0.64;
pub const RCAP_W: &str = "1.25";
pub const RCAP_HALF_CAP: f64 = 4.0;
pub const CONNECTED_R: &str = "3";
pub const BINSCATTER_R: &str = "4";
pub const COEF_R: &str = "3.5";
pub const COEF_CI_W: &str = "1.5";
pub const COEF_TERM_MAX_W: f64 = 220.0;
/// Height of a `coefplot` equation header row.
pub const COEF_HEADER_H: f64 = 22.0;
/// Scatter marker tiers: `(max points, r, fill-opacity, ring width or none)`.
pub const SCATTER_TIERS: [(usize, &str, &str, Option<&str>); 3] = [
    (300, "3", "0.8", Some("0.75")),
    (2000, "2.5", "0.6", Some("0.75")),
    (usize::MAX, "1.75", "0.4", None),
];

/// Advance widths (units per 1000 em) of code points 32..=126 (Helvetica/Arial metrics).
const ADV_ASCII: [u16; 95] = [
    278, 278, 355, 556, 556, 889, 667, 191, 333, 333, 389, 584, 278, 333, 278, 278, // 32..=47
    556, 556, 556, 556, 556, 556, 556, 556, 556, 556, // 0-9
    278, 278, 584, 584, 584, 556, 1015, // 58..=64
    667, 667, 722, 722, 667, 611, 778, 722, 278, 500, 667, 556, 833, // A-M
    722, 778, 667, 778, 722, 667, 611, 722, 667, 944, 667, 667, 611, // N-Z
    278, 278, 278, 469, 556, 333, // 91..=96
    556, 556, 500, 556, 556, 278, 556, 556, 222, 222, 500, 222, 833, // a-m
    556, 556, 556, 556, 333, 500, 278, 556, 500, 722, 500, 500, 500, // n-z
    334, 260, 334, 584, // 123..=126
];

/// Unicode minus sign used on negative tick labels.
const MINUS: char = '\u{2212}';

// =============================================================================================
// Entry points
// =============================================================================================

/// `twoway <plottype> ... [|| <plottype> ...] [(...) (...)] [if] [in] [, options]`.
pub fn exec_twoway(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    draw_twoway(session, rest, true)
}

/// [`exec_twoway`], where the panels of `by()` read the rows in the order of its variables if
/// `sorts`, and else in the order in memory.
fn draw_twoway(session: &mut StataSession, rest: &str, sorts: bool) -> Result<(), SessionError> {
    session.r_returns_mut().clear();
    let command = format!("twoway {}", rest.trim());
    let (plots, columns) = read_twoway(session, rest)?;
    if plots.0.is_empty() {
        return Err(SessionError::syntax("twoway: plot required"));
    }
    with_lag_columns(session, &columns, |session| {
        let mut gopts = GraphOptions::default();
        let plots = parse_twoway_plots(session, plots, &mut gopts)?;
        let by = gopts.by.clone().map(|by| (by, sorts));
        let (views, weights) = twoway_views(session, &plots, by, !columns.is_empty())?;
        let mut draw = |session: &mut StataSession| {
            build_twoway_plots(session, &views, &command, &mut gopts, 0)
        };
        let spec = if weights.is_empty() {
            draw(session)?
        } else {
            let mut data = session.dataset().clone();
            for (name, cells) in weights {
                let data_type = ColumnData::Double(cells.into_iter().collect());
                data.add_variable(StataVariable::new(name, data_type))?;
            }
            on_dataset(session, data, draw)?
        };
        record_plot(session, spec, gopts.target())
    })
}

/// `graph <subcommand> ...` (`graph twoway`, `graph bar` / `hbar`, `graph combine`,
/// `graph export`, `graph save` / `use`, `graph display`, `graph drop`, `graph close`,
/// `graph dir`). Other graph families (`graph box`, `graph pie`, ...) are not implemented yet
/// and fail with [`GRAPHICS_STUB_RC`]. `graph set ...` never reaches here (the
/// runtime treats it as a preference no-op).
///
/// `r()` (black-box verified against Stata/SE 19.5): every
/// command that draws (`twoway` and its plottype shorthands, `histogram`, `graph bar` / `hbar`,
/// `graph combine`, `graph use`) clears `r()` before anything else, so even a failing one
/// leaves it empty; `graph display` and `graph save` clear it once the graph is found / the
/// file is written (a failure leaves it alone); `graph dir` clears it (even when failing) and
/// sets `r(list)`; `graph export`, `graph rename`,
/// `graph drop` and `graph close` leave it alone. (Stata's drawing commands may also leave the
/// internal `r(key)` / `r(name)` handles of its graph objects, which differ on every run and
/// are not reproduced.)
pub fn exec_graph(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (sub, tail) = split_first_word(rest);
    // A comma ends the subcommand too: `graph dir, memory`.
    let (sub, tail) = match sub.find(',') {
        Some(i) => (&sub[..i], &rest.trim_start()[i..]),
        None => (sub, tail),
    };
    let lower = sub.to_ascii_lowercase();
    if lower.len() >= 2 && "twoway".starts_with(&lower) {
        return exec_twoway(session, tail);
    }
    match lower.as_str() {
        "export" => {
            refuse_post_option_qualifiers(tail, 198)?;
            exec_graph_export(session, &relocate_post_option_qualifiers(tail)?)
        }
        "save" | "sav" => {
            refuse_post_option_qualifiers(tail, 101)?;
            combine::exec_graph_save(session, &relocate_post_option_qualifiers(tail)?)?;
            session.r_returns_mut().clear();
            Ok(())
        }
        "use" => {
            session.r_returns_mut().clear();
            combine::exec_graph_use(session, tail)
        }
        s if s.len() >= 3 && "combine".starts_with(s) => {
            session.r_returns_mut().clear();
            combine::exec_graph_combine(session, &relocate_post_option_qualifiers(tail)?)
        }
        "bar" | "hbar" | "dot" => {
            session.r_returns_mut().clear();
            let tail = relocate_post_option_qualifiers(tail)?;
            let list = leading_list(&tail, split_weight);
            with_lags(session, &tail, list, |session, tail| {
                bar::exec_graph_bar(session, tail, &lower)
            })
        }
        "box" | "hbox" => {
            session.r_returns_mut().clear();
            let tail = relocate_post_option_qualifiers(tail)?;
            let list = leading_list(&tail, split_weight);
            with_lags(session, &tail, list, |session, tail| {
                bar::exec_graph_box(session, tail, lower == "hbox")
            })
        }
        "pie" => {
            session.r_returns_mut().clear();
            let tail = relocate_post_option_qualifiers(tail)?;
            let list = leading_list(&tail, crate::estimation::sample::extract_weight_clause);
            with_lags(session, &tail, list, pie::exec_graph_pie)
        }
        "matrix" => {
            session.r_returns_mut().clear();
            let tail = relocate_post_option_qualifiers(tail)?;
            with_lags(
                session,
                &tail,
                leading_list(&tail, split_weight),
                matrix::exec_graph_matrix,
            )
        }
        "copy" => {
            exec_graph_copy(session, tail)?;
            session.r_returns_mut().clear();
            Ok(())
        }
        s if s.len() >= 2 && "display".starts_with(s) => {
            exec_graph_display(session, tail)?;
            session.r_returns_mut().clear();
            Ok(())
        }
        "drop" => exec_graph_drop(session, tail),
        "rename" => exec_graph_rename(session, tail),
        "close" => exec_graph_close(session, tail),
        "dir" => exec_graph_dir(session, tail),
        "" => Err(SessionError::syntax("graph: subcommand required")),
        _ => Err(not_yet("graph", rest)),
    }
}

/// `graph save` and `graph export` take no qualifiers, so one behind the options must not become a
/// part of the file name. Black-box Stata 19.5: r(101), or `using_rc` for `using`; without a file
/// name, r(100) for `save`.
fn refuse_post_option_qualifiers(tail: &str, using_rc: i32) -> Result<(), SessionError> {
    let clauses = split_command_clauses(tail, true)?;
    let Some(q) = clauses.post_qualifiers.first() else {
        return Ok(());
    };
    let rc = if clauses.main.trim().is_empty() {
        if using_rc == 101 { 100 } else { using_rc }
    } else if q.starts_with("using") {
        using_rc
    } else {
        101
    };
    Err(SessionError::runtime(rc, format!("{q} not allowed")))
}

/// The variables that `rest` begins with, up to where the graph command itself finds `if`, `in`,
/// options and, with its own `split_weight`, weights.
fn leading_list<W>(
    rest: &str,
    split_weight: impl Fn(&str) -> Result<(String, W), SessionError>,
) -> &str {
    let list = split_weight(split_options(rest).0).and_then(|(main, _)| extract_if_in(&main));
    let list = list.map(|(list, ..)| list).unwrap_or_default();
    let blank = rest.len() - rest.trim_start().len();
    let leading = rest.get(..blank + list.len());
    leading.filter(|l| l.ends_with(&list)).unwrap_or_default()
}

/// Run a graph command with temporary columns for the variables under time-series operators in
/// `list`, the beginning of `rest`.
fn with_lags(
    session: &mut StataSession,
    rest: &str,
    list: &str,
    exec: impl FnOnce(&mut StataSession, &str) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    let (mut rewritten, columns) = ts_ops::rewrite_ts_list(session.dataset(), list)?;
    let tail = &rest[list.len()..];
    if tail.starts_with(char::is_alphabetic) {
        rewritten.push(' '); // `L.(x y)if x > 0`
    }
    rewritten.push_str(tail);
    with_lag_columns(session, &columns, |session| exec(session, &rewritten))
}

/// Run `draw` while the temporary `columns` of time-series operators exist.
fn with_lag_columns(
    session: &mut StataSession,
    columns: &[String],
    draw: impl FnOnce(&mut StataSession) -> Result<(), SessionError>,
) -> Result<(), SessionError> {
    if columns.is_empty() {
        return draw(session);
    }
    ts_ops::with_ts_columns(session, true, |session| {
        ts_ops::materialize_ts_columns(session, columns)?;
        draw(session)
    })
}

/// `serrbar mvar svar xvar [if] [in] [, scale(#) ...]`: standard-error bar chart.
pub fn exec_serrbar(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    session.r_returns_mut().clear();
    let (main_raw, opts_raw) = split_options(rest);
    let (vars_raw, if_expr, in_range) = extract_if_in(main_raw)?;
    let mut scale = 1.0f64;
    let mut gopts = GraphOptions::default();
    for opt in graph_options(opts_raw)? {
        let l = opt.name.to_ascii_lowercase();
        refuse_by(&opt)?;
        if opt_is(&l, "scale", 2) {
            scale = opt
                .arg
                .as_deref()
                .and_then(|s| s.trim().parse::<f64>().ok())
                .filter(|v| v.is_finite())
                .ok_or_else(|| SessionError::runtime(198, "scale() requires a number"))?;
        } else if gopts.take(&opt, true)? {
        } else if is_in(
            "mvo.pts mc.olor ms.ymbol sy.mbol msi.ze lc.olor lw.idth lp.attern addplot reset",
            &l,
        ) {
            gopts.ignored.push(opt.name.clone());
        } else {
            return Err(SessionError::option_not_allowed(&opt.name));
        }
    }
    let vars = resolve_varlist(session.dataset(), &vars_raw, false)?;
    if vars.len() != 3 {
        return Err(SessionError::runtime(
            if vars.len() < 3 { 102 } else { 103 },
            "serrbar requires 3 variables (mvar svar xvar)",
        ));
    }
    for v in &vars {
        if session
            .dataset()
            .variable(v)
            .is_some_and(|var| var.storage_type().is_string())
        {
            return Err(SessionError::runtime(109, "type mismatch"));
        }
    }
    let mask = eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    let mut pts = Vec::new();
    let mut intervals = Vec::new();
    for (row, &on) in mask.iter().enumerate() {
        if !on {
            continue;
        }
        let m = match session
            .dataset()
            .variable(&vars[0])
            .and_then(|v| v.data().get_num(row))
        {
            Some(StataNum::Finite(v)) => v,
            _ => continue,
        };
        let s = match session
            .dataset()
            .variable(&vars[1])
            .and_then(|v| v.data().get_num(row))
        {
            Some(StataNum::Finite(v)) => v,
            _ => continue,
        };
        let x = match session
            .dataset()
            .variable(&vars[2])
            .and_then(|v| v.data().get_num(row))
        {
            Some(StataNum::Finite(v)) => v,
            _ => continue,
        };
        pts.push((x, m));
        intervals.push((x, m - scale * s, m + scale * s));
    }
    gopts.axis_vars.insert(0, Some(vars[2].clone()));
    let mut spec = PlotSpec::new("", PlotKind::Twoway);
    spec.layers.push(PlotLayer::Rcap {
        label: Some(format!("±{scale}*{}", vars[1])),
        intervals,
        panel: None,
        style: LayerStyle::default(),
        palette_slot: Some(0),
    });
    spec.layers.push(PlotLayer::Scatter {
        label: Some(vars[0].clone()),
        points: pts,
        panel: None,
        style: LayerStyle::default(),
        palette_slot: Some(0),
    });
    apply_graph_options(
        session,
        &mut spec,
        &gopts,
        Some(vars[2].clone()),
        Some(vars[0].clone()),
    )?;
    spec.legend.show = false;
    record_plot(session, spec, gopts.target())
}

/// `screeplot [matname] [, neigen(#) mean ci(...) ...]`: scree plot of eigenvalues.
pub fn exec_screeplot(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    session.r_returns_mut().clear();
    let (main_raw, opts_raw) = split_options(rest);
    let mut neigen: Option<usize> = None;
    let mut gopts = GraphOptions::default();
    for opt in graph_options(opts_raw)? {
        let l = opt.name.to_ascii_lowercase();
        refuse_by(&opt)?;
        if opt_is(&l, "neigen", 3) {
            neigen = Some(
                opt.arg
                    .as_deref()
                    .and_then(|s| s.trim().parse::<usize>().ok())
                    .filter(|&n| n >= 1)
                    .ok_or_else(|| {
                        SessionError::runtime(198, "neigen() requires a positive integer")
                    })?,
            );
        } else if gopts.take(&opt, true)? {
        } else {
            gopts.ignored.push(opt.name.clone());
        }
    }
    let ev_mat = if !main_raw.trim().is_empty() {
        let mname = main_raw.trim();
        session
            .matrix(mname)
            .cloned()
            .ok_or_else(|| SessionError::runtime(111, format!("matrix {mname} not found")))?
    } else {
        session
            .e_returns()
            .get_matrix("Ev")
            .cloned()
            .ok_or_else(|| SessionError::runtime(301, "last estimates not found"))?
    };
    let mut evs: Vec<f64> = Vec::new();
    for cell in &ev_mat.values {
        if let crate::session::MatrixCell::Finite(v) = cell {
            evs.push(*v);
        }
    }
    if let Some(limit) = neigen {
        evs.truncate(limit);
    }
    let pts: Vec<(f64, f64)> = evs
        .iter()
        .enumerate()
        .map(|(i, &v)| (i as f64 + 1.0, v))
        .collect();
    let mut spec = PlotSpec::new("", PlotKind::Twoway);
    spec.layers.push(PlotLayer::Connected {
        label: Some("Eigenvalues".to_string()),
        points: pts,
        panel: None,
        style: LayerStyle::default(),
        palette_slot: Some(0),
    });
    apply_graph_options(
        session,
        &mut spec,
        &gopts,
        Some("Number".to_string()),
        Some("Eigenvalues".to_string()),
    )?;
    record_plot(session, spec, gopts.target())
}

/// `histogram varname [if] [in] [fw=exp] [, bin(#) width(#) start(#) density|fraction|frequency|
/// percent discrete by(...) title(...) ...]`.
pub fn exec_histogram(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let command = format!("histogram {}", rest.trim());
    // The `if` reads the `r()` from before the command.
    let built = build_histogram(session, rest, &command);
    session.r_returns_mut().clear();
    let (spec, target) = built?;
    record_plot(session, spec, target)
}

/// `xtline varlist [if] [in] [, overlay i(panelvar) t(timevar) ...]`.
///
/// Plots panel time series using the declared `xtset` panel and time variables (or `i()`/`t()`):
/// overlaid curves by panel when `overlay` is given, or small-multiples `by(panel)` otherwise.
pub fn exec_xtline(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let list = leading_list(rest, |main| Ok((main.to_string(), ())));
    with_lags(session, rest, list, draw_xtline)
}

fn draw_xtline(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main_raw, opts_raw) = split_options(rest);
    if split_weight(main_raw)?.1.is_some() {
        return Err(SessionError::runtime(101, "weights not allowed"));
    }
    let (mut overlay, mut panel_opt, mut time_opt) = (None, None, None);
    // Black-box Stata 19.5: the options of the graph, of `by()`, of the lines, and of the line of
    // each panel under `overlay`, which knows no other than `recast()` for all of them.
    let (mut passthrough, mut by, mut added) = (Vec::new(), String::new(), GraphOptions::default());
    let (mut lines, mut not_overlaid) = (String::new(), None);
    let mut lines_of: BTreeMap<usize, String> = BTreeMap::new();
    for opt in graph_options(opts_raw)? {
        let n = opt.name.as_str();
        refuse_by(&opt)?;
        let text = (opt.arg.as_ref()).map_or(n.to_string(), |arg| format!("{n}({arg})"));
        let plot = n.strip_prefix("plot").and_then(|rest| {
            let word = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            let k = rest[..rest.len() - word.len()].parse::<usize>().ok()?;
            "opts".starts_with(word).then_some(k)
        });
        match (&opt.arg, plot) {
            (None, _) if overlay.is_none() && is_switch(n, "ov.erlay") => {
                overlay = Some(!n.starts_with("no"));
            }
            (Some(arg), _) if n == "i" && panel_opt.is_none() => {
                panel_opt = Some(arg.trim().to_string());
            }
            (Some(arg), _) if n == "t" => time_opt = Some(arg.trim().to_string()),
            _ if added.take_addplot(&opt)? => {}
            (Some(arg), _) if opt_is(n, "byopts", 4) => {
                by += arg;
                by += if opt.is_given() { " " } else { "" };
            }
            (None, _) if is_switch(n, "sort") => return Err(SessionError::option_not_allowed(n)),
            (Some(arg), Some(k)) => *lines_of.entry(k).or_default() += &format!(" {arg}"),
            _ if GraphOptions::default().take(&opt, true)? => passthrough.push(text),
            _ => {
                if n != "recast" {
                    not_overlaid = Some(n.to_string());
                }
                lines.push_str(&format!(" {text}"));
            }
        }
    }
    let (varlist_raw, if_expr, in_range) = extract_if_in(main_raw)?;
    let vars = resolve_varlist(session.dataset(), varlist_raw.trim(), false)?;
    let known = |name: &String| {
        let error = || SessionError::runtime(111, format!("variable {name} not found"));
        (session.dataset().variable(name).map(drop)).ok_or_else(error)
    };
    panel_opt.iter().chain(&time_opt).try_for_each(known)?;
    let overlay = overlay == Some(true);
    if overlay && !by.is_empty() {
        not_overlaid = Some("byopts".to_string());
    }
    let plot_of = |k: &usize| format!("plot{k}opts");
    let wrong = if overlay {
        not_overlaid
    } else {
        lines_of.keys().next().map(plot_of)
    };
    if let Some(name) = wrong {
        return Err(SessionError::option_not_allowed(&name));
    }
    if panel_opt.is_some() != time_opt.is_some() {
        return Err(SessionError::syntax("i() and t() must be given together"));
    }
    let declared = |name: &str| {
        let key = ("_dta".to_string(), name.to_string());
        session.dataset().characteristics().get(&key).cloned()
    };
    let panel_var = panel_opt
        .or_else(|| declared(crate::dataset::CHAR_TS_PANEL))
        .ok_or_else(|| SessionError::runtime(459, "panel variable not set; use xtset"))?;
    let time_var = time_opt
        .or_else(|| declared("_TStvar"))
        .ok_or_else(|| SessionError::runtime(459, "time variable not set; use xtset"))?;
    [&panel_var, &time_var].into_iter().try_for_each(known)?;
    if vars.is_empty() {
        return Err(too_few_variables());
    }
    if overlay && vars.len() > 1 {
        return Err(SessionError::syntax(
            "option overlay not allowed with multiple variables",
        ));
    }
    let in_clause = if let Some(in_r) = &in_range {
        let fmt_b = |b: crate::commands::InBound| match b {
            crate::commands::InBound::First => "f".to_string(),
            crate::commands::InBound::Last => "l".to_string(),
            crate::commands::InBound::Index(i) => i.to_string(),
        };
        format!(" in {}/{}", fmt_b(in_r.start), fmt_b(in_r.end))
    } else {
        String::new()
    };
    let also = (if_expr.as_ref()).map_or(String::new(), |e| format!("({e}) & "));
    let mask = crate::commands::eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    let panels = group_rows(session, std::slice::from_ref(&panel_var), &mask, false)?;
    if panels.is_empty() {
        return Err(SessionError::runtime(2000, "no observations"));
    }
    // Black-box Stata 19.5: the options of the graph come after those of the lines and before those
    // of `addplot()`. The names of the panels come before all.
    let mut defaults = String::new();
    let plots = if overlay {
        // Black-box Stata 19.5: the keys of the legend name the panels, by their value labels if
        // the variable has any.
        let has_labels = (session.dataset().variable(&panel_var))
            .is_some_and(|variable| variable.value_label_name.is_some());
        let (mut plots, mut keys) = (Vec::new(), String::new());
        for (i, (key, _)) in panels.iter().enumerate() {
            let (value, text) = match &key[0] {
                KeyAtom::Num(v) => {
                    let v = v.finite().unwrap_or_default();
                    let text = crate::session::format_macro_number(v);
                    (crate::session::format_stata_number(v), text)
                }
                KeyAtom::Str(s) => (format!("`\"{s}\"'"), s.clone()),
            };
            let label = atom_text(session, &panel_var, &key[0]).1;
            let text = match label {
                Some(label) => label,
                None if has_labels => text,
                None => format!("{panel_var} = {text}"),
            };
            let sample = format!("if {also}{panel_var} == {value}{in_clause}");
            let own = lines_of.get(&(i + 1)).map_or("", String::as_str);
            let plot = format!("line {} {time_var} {sample}, sort{lines} {own}", vars[0]);
            plots.push(plot);
            keys.push_str(&format!(" label({} `\"{text}\"')", i + 1));
        }
        if let Some(k) = lines_of.keys().find(|&&k| k == 0 || k > panels.len()) {
            return Err(SessionError::option_not_allowed(&plot_of(k)));
        }
        defaults = format!(", legend({keys}) || ");
        plots
    } else {
        passthrough.push(format!("by({panel_var}, {by})"));
        let sample = format!("if {also}!missing({panel_var}){in_clause}");
        let ys = vars.join(" ");
        vec![format!("line {ys} {time_var} {sample}, sort{lines}")]
    };
    if let ([y], true) = (&vars[..], added.has_added()) {
        passthrough.insert(0, format!("ytitle(`\"{}\"')", var_label(session, y)));
    }
    let mut added = added.add_plots.into_iter().flatten().collect::<Vec<_>>();
    added.insert(
        0,
        format!(
            "{defaults}({} {})",
            plots.join(") ("),
            passthrough.join(" ")
        ),
    );
    draw_twoway(session, &added.join(" || "), false)
}

/// `binscatter y [y ...] x [if] [in] [, nquantiles(#) controls(...) absorb(...) by(...)
/// linetype(lfit|connect|none) ...]`.
pub fn exec_binscatter(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let command = format!("binscatter {}", rest.trim());
    let (spec, target) = build_binscatter(session, rest, &command)?;
    record_plot(session, spec, target)
}

/// `coefplot [name | (name [, label(...)]) ...] [, keep(...) drop(...) vertical horizontal
/// level(#) xline(...) yline(...) omitted baselevels rescale(...) transform(...) df(...)
/// citype(...) cismooth aux(...) bycoefs generate[(prefix)] replace ...]`.
pub fn exec_coefplot(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    // Stata's `coefplot` clears `r()` before option validation so failed calls leave `r()` empty.
    session.r_returns_mut().clear();
    let command = format!("coefplot {}", rest.trim());
    let (spec, target, effects) = build_coefplot(session, rest, &command)?;
    effects.validate_generate(session)?;
    record_plot(session, spec, target)?;
    effects.apply(session)
}

/// Expand a leading `~` or `~/` path prefix using `home` (matching Stata 19.5 on Unix/macOS), and
/// `~\` on Windows only: elsewhere the backslash is part of a file name (`~\a.dta` is a file in
/// the working directory). Leaves `~otheruser/...` untouched and leaves the path unchanged when
/// `home` is `None` or empty.
pub fn expand_tilde_path_with_home(raw: &str, home: Option<&std::ffi::OsStr>) -> String {
    expand_tilde(raw, home, cfg!(windows))
}

fn expand_tilde(raw: &str, home: Option<&std::ffi::OsStr>, windows: bool) -> String {
    if (raw == "~" || raw.starts_with("~/") || (windows && raw.starts_with("~\\")))
        && let Some(home) = home.filter(|h| !h.is_empty())
    {
        let home_str = home.to_string_lossy();
        let home_trimmed = home_str.trim_end_matches(['/', '\\']);
        if raw.len() == 1 {
            return home_str.into_owned();
        }
        return format!("{home_trimmed}{}", &raw[1..]);
    }
    raw.to_string()
}

/// Expand a leading `~` or `~/` path prefix using `$HOME`, else `%USERPROFILE%`. Callers still
/// pass the resulting path through [`StataSession::authorize_path`], so workspace confinement
/// remains enforced.
pub(crate) fn expand_tilde_path(raw: &str) -> String {
    expand_tilde_path_with_home(raw, crate::state_root::user_home().as_deref())
}

/// [`expand_tilde_path`] for a path of `session`: an in-memory file system has no home folder, so
/// that of the host stays out of it.
pub(crate) fn expand_session_tilde(session: &StataSession, raw: &str) -> String {
    if session.is_virtual_fs() {
        return raw.to_string();
    }
    expand_tilde_path(raw)
}

/// Extract the format extension from a `graph export` filename, matching StataNow/SE 19.5:
/// strip any directory prefix at the last `/` or `\`, take the substring after the basename's
/// first `.`, and trim trailing ASCII spaces (not tabs). This accepts dot-prefixed filenames such
/// as `.pdf`, `sub/.pdf`, `.hidden/.pdf`, ` .pdf`, and `.pdf `, while rejecting multi-dot
/// basenames (`a.b.pdf`, `..pdf`, `a.pdf.`) unless an explicit `as()` format is given.
fn graph_export_extension(raw: &str) -> Option<&str> {
    let base = raw.rsplit(['/', '\\']).next().unwrap_or(raw);
    let (_, ext) = base.split_once('.')?;
    let ext = ext.trim_end_matches(' ');
    (!ext.is_empty()).then_some(ext)
}

/// Authorised destination of `graph export <raw>`: `.svg` is appended to an extensionless name,
/// and the FINAL path is checked against the session's workspace-root confinement
/// ([`StataSession::authorize_path`]).
pub fn graph_export_path(session: &StataSession, raw: &str) -> Result<PathBuf, SessionError> {
    let expanded = expand_tilde_path(raw);
    let mut path = session.lexical_path(&expanded);
    if graph_export_extension(&expanded).is_none() {
        let mut os = path.into_os_string();
        os.push(".svg");
        path = PathBuf::from(os);
    }
    session.authorize_path(&path, PathAccess::Write)
}

/// Resolve `spec`'s axes ([`PlotSpec::x_axis`], [`PlotSpec::y_axis`]) and its deterministic
/// standalone SVG ([`PlotSpec::svg`]).
pub fn finalize_plot(spec: &mut PlotSpec) {
    let layout = Layout::compute(spec);
    // Other renderers draw bars from 0 on.
    let DataExtent { loose, .. } = data_extent(spec);
    let is_cut = |axis: &NumAxis| axis.lo > 0.0 || axis.hi < 0.0;
    let has_colors = |layer: &PlotLayer| {
        let style = layer_style(layer);
        style.color.is_some() || style.fill.is_some() || style.outline.is_some()
    };
    let has_colors = !is_flag(spec, "map_mode") && spec.layers.iter().any(has_colors);
    if has_colors || loose[0] && is_cut(&layout.x) || loose[1] && is_cut(&layout.y) {
        spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
    }
    spec.x_axis = Some(layout.x_axis.clone());
    spec.y_axis = Some(layout.y_axis.clone());
    spec.svg = Some(render_with_layout(spec, &layout));
}

/// Deterministic standalone SVG of `spec` (the document `graph export` writes). Two calls on
/// the same spec are byte-identical.
#[must_use]
pub fn render_svg(spec: &PlotSpec) -> String {
    let layout = Layout::compute(spec);
    render_with_layout(spec, &layout)
}

/// Where a finished graph goes: its `name()` (`(name, replace)`; `Graph` by default) and an
/// optional `saving(filename[, replace])` `.gph` file.
#[derive(Debug, Default, Clone)]
struct GraphTarget {
    name: Option<(String, bool)>,
    saving: Option<(String, bool)>,
    nodraw: bool,
}

/// Metadata flag of a graph the kernel draws itself ([`PlotSpec::svg`]) because a layer-only
/// renderer cannot (dual y axes, horizontal bars, combined graphs): its layers are kept in
/// `metadata.kernel_layers` and [`PlotSpec::layers`] is left empty, so every renderer shows the
/// kernel's SVG.
const KERNEL_DRAWN: &str = "kernel_drawn";
/// Metadata key of the sizes of markers with weights: `{layer: [size of each marker]}`, where `1`
/// is a normal marker and `null` one that is not drawn. An empty list hides all of them.
const MARKER_SIZES: &str = "marker_sizes";
/// Metadata key of the labels at markers: `{layer: [[text, hour of the clock] of each marker]}`.
const MARKER_LABELS: &str = "marker_labels";
/// Metadata key of the symbols of markers other than circles: `{layer: word of msymbol()}`.
const MARKER_SYMBOLS: &str = "marker_symbols";
/// Metadata key of the palette slots that plots with `pstyle()` have without it: `{layer: slot}`.
const USUAL_SLOTS: &str = "usual_slots";
/// Metadata key of the colors of reference lines: `[[whether it is a y line, its place, color]]`.
const LINE_COLORS: &str = "line_colors";
/// Metadata key of the x axes of a graph with others than the first one.
const OTHER_X: &str = "other_x";
/// Metadata key of the layers whose bars or areas start at 0 without `base()`: `{layer: true}`.
/// Black-box Stata 19.5: their axis need not reach the 0, and then they start at its end.
const LOOSE_START: &str = "loose_start";
/// Metadata key of the layers that `addplot, norescaling` leaves out of the axes: `{layer: true}`.
const UNSCALED: &str = "unscaled";
/// Metadata key of a graph with `legend(off)` (`true`), or of a command without a legend (`false`).
const LEGEND_OFF: &str = "legend_off";
/// Metadata key of the names of layers that have another one in the legend: `{layer: name}`.
const OWN_NAMES: &str = "own_names";
/// Metadata key holding the layers of a [`KERNEL_DRAWN`] graph.
const KERNEL_LAYERS: &str = "kernel_layers";
/// Metadata key of the ticks of each `by()` panel with categories of its own: `[axis, ticks]`.
const PANEL_TICKS: &str = "panel_ticks";
/// Metadata flag of a composite graph (`graph combine`, `grc1leg`) whose SVG is assembled
/// from its member graphs rather than laid out from layers.
const COMPOSITE: &str = "composite";
/// Metadata flag marking a graph created with `nodraw` or closed via `graph close` (present in
/// memory for `graph display` / `graph combine`, but NOT currently displayed for `graph export`).
const NODRAW_PLOT: &str = "nodraw_plot";

/// Parse a `saving(filename [, replace | noreplace | asis])` or `outfile(filename [, replace | noreplace])`
/// specification strictly, rejecting unknown, malformed, or conflicting suboptions with `r(198)`
/// so existing files are never clobbered on `noreplace` or invalid syntax.
pub(crate) fn parse_saving_spec(
    raw: &str,
    allow_asis: bool,
    allow_noreplace: bool,
) -> Result<(String, bool), SessionError> {
    let (fp_raw, sub_raw) = crate::commands::split_options(raw.trim());
    let fp = fp_raw.trim().trim_matches('"').trim();
    if fp.is_empty() {
        return Err(SessionError::syntax("saving() requires a filename"));
    }
    let mut replace = false;
    let mut seen_replace = false;
    let mut seen_noreplace = false;
    let mut seen_asis = false;
    for opt in crate::commands::parse_options(sub_raw)? {
        let l = opt.name.to_ascii_lowercase();
        opt.no_arg()?;
        match l.as_str() {
            "replace" => {
                if seen_replace || seen_noreplace {
                    return Err(SessionError::syntax(
                        "options replace and noreplace may not be combined or repeated",
                    ));
                }
                seen_replace = true;
                replace = true;
            }
            "noreplace" if allow_noreplace => {
                if seen_replace || seen_noreplace {
                    return Err(SessionError::syntax(
                        "options replace and noreplace may not be combined or repeated",
                    ));
                }
                seen_noreplace = true;
                replace = false;
            }
            "asis" if allow_asis => {
                if seen_asis {
                    return Err(SessionError::syntax("option asis specified more than once"));
                }
                seen_asis = true;
            }
            other => {
                return Err(SessionError::option_not_allowed(other));
            }
        }
    }
    Ok((fp.to_string(), replace))
}

/// Parse a `name([graphname] [, replace])` specification strictly.
///
/// Black-box Stata 19.5: empty `name()` or `name(, replace)` defaults to unnamed `"Graph"`
/// (overwriting any existing `"Graph"`), while suboptions are still validated strictly.
pub(crate) fn parse_name_spec(raw: &str) -> Result<(String, bool), SessionError> {
    let (nm_raw, sub_raw) = crate::commands::split_options(raw.trim());
    let nm = nm_raw.trim().trim_matches('"').trim();
    let mut replace = false;
    for opt in crate::commands::parse_options(sub_raw)? {
        let l = opt.name.to_ascii_lowercase();
        if l == "replace" && opt.arg.is_none() && !replace {
            replace = true;
        } else {
            return Err(SessionError::syntax(format!(
                "option {} not allowed in name()",
                opt.name
            )));
        }
    }
    if nm.is_empty() {
        return Ok(("Graph".to_string(), true));
    }
    if !crate::commands::is_valid_stata_name_syntax(nm) {
        return Err(SessionError::runtime(
            198,
            format!("name({nm}) invalid graph name"),
        ));
    }
    Ok((nm.to_string(), replace))
}

/// Register a custom-built [`PlotSpec`] (e.g. `spmap` choropleth maps) on the session, running
/// standard SVG finalization, `name()` replacement checks, and optional `.gph` `saving()`.
pub(crate) fn record_custom_plot(
    session: &mut StataSession,
    spec: PlotSpec,
    name: Option<(String, bool)>,
    saving: Option<(String, bool)>,
) -> Result<(), SessionError> {
    record_custom_plot_with_nodraw(session, spec, name, saving, false)
}

/// Register a custom-built [`PlotSpec`] honoring an explicit `nodraw` flag (e.g. `sts graph` /
/// `stcurve`), so `nodraw` graphs remain in memory without displacing the displayed graph.
pub(crate) fn record_custom_plot_with_nodraw(
    session: &mut StataSession,
    spec: PlotSpec,
    name: Option<(String, bool)>,
    saving: Option<(String, bool)>,
    nodraw: bool,
) -> Result<(), SessionError> {
    record_plot(
        session,
        spec,
        GraphTarget {
            name,
            saving,
            nodraw,
        },
    )
}

fn record_plot(
    session: &mut StataSession,
    mut spec: PlotSpec,
    target: GraphTarget,
) -> Result<(), SessionError> {
    let (name, replace) = target.name.unwrap_or_else(|| ("Graph".to_string(), true));
    check_graph_name(session, &name, replace)?;
    if !is_flag(&spec, COMPOSITE) {
        finalize_plot(&mut spec);
    }
    if is_flag(&spec, KERNEL_DRAWN) && !spec.layers.is_empty() {
        let layers = std::mem::take(&mut spec.layers);
        spec.metadata.insert(
            KERNEL_LAYERS.into(),
            serde_json::to_value(layers).unwrap_or_default(),
        );
    }
    if target.nodraw {
        spec.metadata.insert(NODRAW_PLOT.into(), json!(true));
    } else {
        spec.metadata.remove(NODRAW_PLOT);
    }
    let spec = install_plot_with_display(session, spec, &name, !target.nodraw)?;
    if let Some((file, replace)) = target.saving {
        combine::save_gph(session, &spec, &file, replace)?;
    }
    Ok(())
}

/// `r(110)` when a graph called `name` exists and `replace` was not given.
fn check_graph_name(session: &StataSession, name: &str, replace: bool) -> Result<(), SessionError> {
    if !replace
        && session
            .plots()
            .iter()
            .any(|p| p.name.as_deref() == Some(name))
    {
        return Err(SessionError::runtime(
            110,
            format!("graph {name} already exists"),
        ));
    }
    Ok(())
}

fn install_plot_with_display(
    session: &mut StataSession,
    mut spec: PlotSpec,
    name: &str,
    make_displayed: bool,
) -> Result<PlotSpec, SessionError> {
    spec.name = Some(name.to_string());
    if spec.id.is_empty() {
        spec.id = session.next_plot_id();
    }
    spec.validate()
        .map_err(|err| SessionError::runtime(459, format!("invalid plot: {err}")))?;
    if make_displayed {
        spec.metadata.remove(NODRAW_PLOT);
    } else {
        spec.metadata.insert(NODRAW_PLOT.into(), json!(true));
    }
    // Install in-place via `StataSession::install_retained_plot` (O(1) amortized, enforces
    // `MAX_RETAINED_PLOTS` cap, avoids cloning the retained plot list): named graphs replace any
    // prior memory graph with the same name, unnamed `"Graph"` appends to preserve workbench
    // history, `current_plot_name` tracks the latest created/modified memory graph for bare
    // `graph display` and `gr_edit .`, and `displayed_plot` updates only when `!nodraw`.
    session.install_retained_plot(spec.clone(), name != "Graph", make_displayed);
    Ok(spec)
}

/// The latest graph called `name` (`None` = the current graph).
fn find_graph<'a>(session: &'a StataSession, name: Option<&str>) -> Option<&'a PlotSpec> {
    match name {
        Some(n) => session
            .plots()
            .iter()
            .rev()
            .find(|p| p.name.as_deref() == Some(n)),
        None => session.latest_plot(),
    }
}

fn is_flag(spec: &PlotSpec, key: &str) -> bool {
    spec.metadata
        .get(key)
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

/// `spec` with the layers of a [`KERNEL_DRAWN`] graph restored (to re-lay it out).
pub(crate) fn drawable(spec: &PlotSpec) -> PlotSpec {
    let mut out = spec.clone();
    if out.layers.is_empty()
        && let Some(v) = out.metadata.remove(KERNEL_LAYERS)
        && let Ok(layers) = serde_json::from_value::<Vec<PlotLayer>>(v)
    {
        out.layers = layers;
    }
    out
}

fn not_yet(command: &str, rest: &str) -> SessionError {
    let rest = rest.trim();
    let shown = if rest.is_empty() {
        command.to_string()
    } else {
        format!("{command} {rest}")
    };
    SessionError::runtime(
        GRAPHICS_STUB_RC,
        format!("{GRAPHICS_STUB_MESSAGE}: {shown}"),
    )
}

fn too_few_variables() -> SessionError {
    SessionError::runtime(102, "too few variables specified")
}

fn too_many_variables() -> SessionError {
    SessionError::runtime(103, "too many variables specified")
}

// =============================================================================================
// graph export / display / drop
// =============================================================================================

fn exec_graph_export(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let tokens = split_quoted_tokens(main.trim())?;
    let raw = match tokens.as_slice() {
        [one] => unquote_stata_string(one)?,
        [] => return Err(SessionError::syntax("graph export: filename required")),
        _ => return Err(SessionError::syntax("graph export: invalid filename")),
    };
    if raw.is_empty() {
        return Err(SessionError::syntax("graph export: filename required"));
    }
    let parsed_opts = parse_options(opts_raw)?;
    // Black-box StataNow/SE 19.5: duplicate bare `replace` is rejected first (`r(198)`), and
    // otherwise when bare `replace` is omitted, Stata checks destination file existence (`r(602)`,
    // or `r(603)` for `"."`) BEFORE validating other options, inferred format, or graph presence.
    let bare_replace_count = parsed_opts
        .iter()
        .filter(|o| o.raw_name == "replace" && o.arg.is_none())
        .count();
    if bare_replace_count > 1 {
        return Err(SessionError::runtime(
            198,
            "option replace specified more than once",
        ));
    }
    let replace = bare_replace_count == 1;
    let expanded_raw = expand_tilde_path(&raw);
    let lexical = session.lexical_path(&expanded_raw);
    let dest_path = session.authorize_path(&lexical, PathAccess::Write)?;
    let non_file_dest = expanded_raw.ends_with('/')
        || expanded_raw.ends_with("/.")
        || expanded_raw.ends_with("/..");
    let parent_ok = !non_file_dest
        && dest_path
            .parent()
            .is_none_or(|p| p.as_os_str().is_empty() || session.fs_is_dir(p));
    let mut case_alias = false;
    if !replace {
        // Black-box StataNow/SE 19.5: without `replace`, `graph export` checks destination
        // availability (`confirm new file` semantics: `"."` -> `r(603)`, existing file/dir ->
        // `r(602)`, missing/non-directory parent or non-file trailing path -> `r(603)`) BEFORE
        // validating other options, inferred format, or graph presence.
        if raw == "." {
            return Err(SessionError::IoError {
                message: "file . could not be opened".to_string(),
                rc: 603,
            });
        }
        let exists = if session.is_virtual_fs() {
            session.fs_exists(&dest_path)
        } else {
            std::fs::symlink_metadata(&dest_path).is_ok()
        };
        // On a case-folding volume an invalid extension like .PDF can alias
        // an existing .pdf. Validate the requested format first in that case,
        // but still refuse to write through the alias without replace.
        if exists
            && cfg!(target_os = "macos")
            && !session.is_virtual_fs()
            && let Ok(actual) = dest_path.canonicalize()
            && let (Some(a), Some(b)) = (actual.file_name(), lexical.file_name())
        {
            case_alias = a != b && a.eq_ignore_ascii_case(b);
        }
        if exists && !case_alias {
            return Err(SessionError::runtime(
                602,
                format!("file {} already exists", dest_path.display()),
            ));
        }
        if !parent_ok {
            return Err(SessionError::IoError {
                message: format!("file {} could not be opened", dest_path.display()),
                rc: 603,
            });
        }
    }
    let mut name: Option<String> = None;
    let mut format: Option<String> = None;
    let mut seen_as = false;
    let mut seen_noreplace = false;
    let mut width: Option<u32> = None;
    let mut height: Option<u32> = None;
    let mut seen_cmyk = false;
    let mut seen_preview = false;
    let mut seen_logo = false;
    let mut seen_orientation = false;
    let mut mag_val: Option<u32> = None;
    let mut seen_pathprefix = false;
    let mut seen_svg_flags: std::collections::HashSet<&'static str> =
        std::collections::HashSet::new();
    let mut ps_page = export::PsPageOptions::default();
    let mut seen_ps_pagesize = false;
    let mut seen_fontdir = false;
    let mut quality: Option<u8> = None;
    let mut seen_fonts: std::collections::HashSet<&'static str> = std::collections::HashSet::new();
    let mut unknown_opt: Option<String> = None;
    let mut deferred_svg_flag_err: Option<SessionError> = None;
    let mut seen_name_opt = false;
    let validate_on_off = |opt: &ParsedOption| -> Result<(), SessionError> {
        let a = opt.arg.as_deref().map(str::trim).unwrap_or("");
        if a == "on" || a == "off" {
            Ok(())
        } else {
            Err(SessionError::runtime(
                198,
                format!("option {}() must be on or off", opt.raw_name),
            ))
        }
    };
    // Black-box Stata 19.5: `width()`, `height()`, and `mag()` require strict ASCII integer
    // literals (`100.0`, `1e2`, `1.0`, `160.5` are r(198) before touching any destination file).
    let parse_strict_uint = |opt: &ParsedOption| -> Result<u32, SessionError> {
        let a = opt.arg.as_deref().map(str::trim).unwrap_or("");
        if a.is_empty() || !a.bytes().all(|b| b.is_ascii_digit()) {
            return Err(SessionError::runtime(
                198,
                format!("{}() invalid", opt.raw_name),
            ));
        }
        a.parse::<u32>()
            .map_err(|_| SessionError::runtime(198, format!("{}() invalid", opt.raw_name)))
    };
    for opt in parsed_opts {
        // Black-box Stata 19.5: `graph export` option names and `as()` values are case-sensitive
        // (`REPLACE` does not trigger replace; `as(SVG)` is r(198)).
        match opt.raw_name.as_str() {
            "replace" => {
                if opt.arg.is_some() {
                    return Err(SessionError::runtime(198, "option replace() not allowed"));
                }
            }
            "noreplace" => {
                if opt.arg.is_some() {
                    return Err(SessionError::runtime(198, "option noreplace() not allowed"));
                }
                if replace {
                    return Err(SessionError::runtime(
                        198,
                        "options replace and noreplace may not be combined",
                    ));
                }
                if seen_noreplace {
                    return Err(SessionError::runtime(
                        198,
                        "option noreplace specified more than once",
                    ));
                }
                seen_noreplace = true;
            }
            "name" => {
                if opt.arg.is_none() {
                    return Err(SessionError::runtime(
                        198,
                        "option name() requires parentheses",
                    ));
                }
                if seen_name_opt {
                    return Err(SessionError::runtime(
                        198,
                        "option name() specified more than once",
                    ));
                }
                seen_name_opt = true;
                let a_raw = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if !a_raw.is_empty() {
                    let was_quoted = a_raw.starts_with('"') || a_raw.starts_with("`\"");
                    let a = unquote_stata_string(a_raw)?;
                    // Black-box StataNow/SE 19.5: unquoted empty `name()` exports the current
                    // displayed graph, whereas whitespace `name( )` and quoted `name("")` /
                    // `name(" ")` name an explicit non-existent graph and fail with r(693).
                    if was_quoted || !a.trim().is_empty() {
                        name = Some(a);
                    }
                } else if opt.is_blank() {
                    name = Some(" ".to_string());
                }
            }
            "as" => {
                if opt.arg.is_none() {
                    return Err(SessionError::runtime(
                        198,
                        "option as() requires parentheses",
                    ));
                }
                if seen_as {
                    return Err(SessionError::runtime(
                        198,
                        "option as() specified more than once",
                    ));
                }
                seen_as = true;
                // Black-box StataNow/SE 19.5: `as(...)` trims only ASCII spaces (`' '`) outside
                // tokens/quotes and before `(`, never tabs (`'\t'`), which are r(198).
                if opt.tab_before_arg {
                    return Err(SessionError::runtime(
                        198,
                        "graph export: invalid as() syntax",
                    ));
                }
                let inner = opt.raw_arg.as_deref().unwrap_or("").trim_matches(' ');
                if inner.is_empty() {
                    // Black-box Stata 19.5: empty/space-only `as()` falls back to filename ext.
                } else if let Some(a_unq) = inner
                    .strip_prefix("`\"")
                    .and_then(|s| s.strip_suffix("\"'"))
                    .or_else(|| inner.strip_prefix('"').and_then(|s| s.strip_suffix('"')))
                {
                    if !a_unq.is_empty() {
                        let a_trimmed = a_unq.trim_end_matches(' ');
                        if a_trimmed.is_empty() {
                            return Err(SessionError::runtime(
                                198,
                                "graph export: invalid as() format",
                            ));
                        }
                        format = Some(a_trimmed.to_string());
                    }
                } else {
                    format = Some(inner.to_string());
                }
            }
            // Pixel size of a raster/SVG export (vector print formats keep their own size).
            "width" | "height" => {
                if (opt.raw_name == "width" && width.is_some())
                    || (opt.raw_name == "height" && height.is_some())
                {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() specified more than once", opt.raw_name),
                    ));
                }
                let v = parse_strict_uint(&opt)?;
                if opt.raw_name == "width" {
                    width = Some(v);
                } else {
                    height = Some(v);
                }
            }
            "cmyk" => {
                if seen_cmyk {
                    return Err(SessionError::runtime(
                        198,
                        "option cmyk() specified more than once",
                    ));
                }
                validate_on_off(&opt)?;
                seen_cmyk = true;
            }
            "preview" => {
                if seen_preview {
                    return Err(SessionError::runtime(
                        198,
                        "option preview() specified more than once",
                    ));
                }
                validate_on_off(&opt)?;
                seen_preview = true;
            }
            "logo" => {
                if seen_logo {
                    return Err(SessionError::runtime(
                        198,
                        "option logo() specified more than once",
                    ));
                }
                validate_on_off(&opt)?;
                seen_logo = true;
            }
            "orientation" => {
                if seen_orientation {
                    return Err(SessionError::runtime(
                        198,
                        "option orientation() specified more than once",
                    ));
                }
                let a = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if a != "portrait" && a != "landscape" {
                    return Err(SessionError::runtime(
                        198,
                        format!("orientation({a}) invalid"),
                    ));
                }
                ps_page.landscape = a == "landscape";
                seen_orientation = true;
            }
            "mag" => {
                if mag_val.is_some() {
                    return Err(SessionError::runtime(
                        198,
                        "option mag() specified more than once",
                    ));
                }
                mag_val = Some(parse_strict_uint(&opt)?);
            }
            "pathprefix" => {
                if seen_pathprefix {
                    return Err(SessionError::runtime(
                        198,
                        "option pathprefix() specified more than once",
                    ));
                }
                let a = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if a.is_empty() {
                    return Err(SessionError::runtime(
                        198,
                        "option pathprefix() requires an argument",
                    ));
                }
                seen_pathprefix = true;
            }
            "clipstroke" | "scalestrokewidth" | "ignorefont" | "baselineshift" | "nbsp"
            | "bgfill" => {
                if opt.arg.is_none() {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() requires parentheses", opt.raw_name),
                    ));
                }
                let key: &'static str = match opt.raw_name.as_str() {
                    "clipstroke" => "clipstroke",
                    "scalestrokewidth" => "scalestrokewidth",
                    "ignorefont" => "ignorefont",
                    "baselineshift" => "baselineshift",
                    "nbsp" => "nbsp",
                    _ => "bgfill",
                };
                if !seen_svg_flags.insert(key) {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() specified more than once", opt.raw_name),
                    ));
                }
                // Black-box Stata 19.5: empty `bgfill()` / `bgfill("")` / `clipstroke("")` uses
                // the default, and quoted `"on"` / `"off"` is accepted; invalid values fail with
                // r(100) AFTER checking that `name()` refers to the active displayed graph (r(693)).
                let a_raw = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if !a_raw.is_empty() {
                    let a_unq = if a_raw.starts_with('"') || a_raw.starts_with("`\"") {
                        unquote_stata_string(a_raw).unwrap_or_else(|_| a_raw.to_string())
                    } else {
                        a_raw.to_string()
                    };
                    if !a_unq.is_empty()
                        && a_unq != "on"
                        && a_unq != "off"
                        && deferred_svg_flag_err.is_none()
                    {
                        deferred_svg_flag_err = Some(SessionError::runtime(
                            100,
                            format!("option {}() must be on or off", opt.raw_name),
                        ));
                    }
                }
            }
            "pagesize" => {
                if seen_ps_pagesize {
                    return Err(SessionError::runtime(
                        198,
                        "option pagesize() specified more than once",
                    ));
                }
                let a_raw = opt.arg.as_deref().map(str::trim).unwrap_or("");
                let a_unq = if a_raw.starts_with('"') || a_raw.starts_with("`\"") {
                    unquote_stata_string(a_raw)?
                } else {
                    a_raw.to_string()
                };
                // Black-box Stata 19.5: `pagesize("a4")` is accepted, whereas whitespace INSIDE
                // quotes (`pagesize(" a4 ")`, `pagesize("a4 ")`) is rejected with r(198).
                let a = a_unq.as_str();
                let dims = match a.to_ascii_lowercase().as_str() {
                    "letter" => Some((612.0, 792.0)),
                    "legal" => Some((612.0, 1008.0)),
                    "a4" => Some((595.28, 841.89)),
                    "executive" => Some((522.0, 756.0)),
                    "custom" => Some((720.0, 450.0)),
                    _ => None,
                };
                let Some((pw, ph)) = dims else {
                    return Err(SessionError::runtime(
                        198,
                        format!("option pagesize({a_raw}) invalid"),
                    ));
                };
                ps_page.page_width_pt = Some(pw);
                ps_page.page_height_pt = Some(ph);
                seen_ps_pagesize = true;
            }
            "tmargin" | "lmargin" => {
                let is_top = opt.raw_name == "tmargin";
                if (is_top && ps_page.tmargin_in.is_some())
                    || (!is_top && ps_page.lmargin_in.is_some())
                {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() specified more than once", opt.raw_name),
                    ));
                }
                let a = opt.arg.as_deref().map(str::trim).unwrap_or("");
                let val: f64 = a.parse().map_err(|_| {
                    SessionError::runtime(198, format!("option {}({a}) invalid", opt.raw_name))
                })?;
                // Black-box Stata 19.5: PostScript `tmargin()` and `lmargin()` are bounded in
                // `[0, 20]` inches (`20` succeeds, `20.001` / `21` / `2.1e1` return r(198)).
                if !val.is_finite() || !(0.0..=20.0).contains(&val) {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}({a}) invalid", opt.raw_name),
                    ));
                }
                if is_top {
                    ps_page.tmargin_in = Some(val);
                } else {
                    ps_page.lmargin_in = Some(val);
                }
            }
            "quality" => {
                if quality.is_some() {
                    return Err(SessionError::runtime(
                        198,
                        "option quality() specified more than once",
                    ));
                }
                let q = parse_strict_uint(&opt)?;
                if !(1..=100).contains(&q) {
                    return Err(SessionError::runtime(
                        198,
                        format!("quality({q}) must be between 1 and 100"),
                    ));
                }
                quality = Some(q as u8);
            }
            "fontdir" => {
                if seen_fontdir {
                    return Err(SessionError::runtime(
                        198,
                        "option fontdir() specified more than once",
                    ));
                }
                let a = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if a.is_empty() {
                    return Err(SessionError::runtime(
                        198,
                        "option fontdir() requires an argument",
                    ));
                }
                seen_fontdir = true;
            }
            "fontface" | "fontfacesans" | "fontfaceserif" | "fontfacemono" | "fontfacesymbol" => {
                let key: &'static str = match opt.raw_name.as_str() {
                    "fontface" => "fontface",
                    "fontfacesans" => "fontfacesans",
                    "fontfaceserif" => "fontfaceserif",
                    "fontfacemono" => "fontfacemono",
                    _ => "fontfacesymbol",
                };
                if !seen_fonts.insert(key) {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() specified more than once", opt.raw_name),
                    ));
                }
                let a = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if a.is_empty() {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() requires an argument", opt.raw_name),
                    ));
                }
            }
            other => {
                if unknown_opt.is_none() {
                    unknown_opt = Some(other.to_string());
                }
            }
        }
    }
    if let Some(ref bad) = unknown_opt {
        return Err(SessionError::option_not_allowed(bad));
    }
    let ext = graph_export_extension(&raw);
    let fmt_word = match (&format, ext) {
        (Some(f), _) => {
            if f.bytes().any(|b| b.is_ascii_uppercase()) {
                return Err(SessionError::runtime(
                    198,
                    format!("graph export: {f} is not a supported export format"),
                ));
            }
            f.as_str()
        }
        (None, Some(e)) => {
            if e.bytes().any(|b| b.is_ascii_uppercase()) {
                return Err(SessionError::runtime(
                    198,
                    format!("graph export: {e} is not a supported export format"),
                ));
            }
            e
        }
        // Stata 19.5 (black-box): an extensionless name without `as()` is `r(198)`.
        (None, None) => {
            return Err(SessionError::runtime(
                198,
                "graph export: the file format could not be determined; specify a file \
                 extension or as()",
            ));
        }
    };
    // Black-box Stata 19.5: `.tif` and `.jpeg` return `r(111)` on Linux (`Graph2tif` /
    // `Graph2jpeg` translator not found), whereas `.tiff` and any whitespace-bearing format
    // token (e.g. `a.pdf\t`, `a. pdf`, `as(" pdf")`, `as("pdf\t")`) return `r(198)`.
    if matches!(fmt_word, "tif" | "jpeg") {
        return Err(SessionError::runtime(
            111,
            format!("graph export: {fmt_word} export is not available"),
        ));
    }
    if fmt_word.bytes().any(|b| b.is_ascii_whitespace()) {
        return Err(SessionError::runtime(
            198,
            format!("graph export: {fmt_word} is not a supported export format"),
        ));
    }
    let Some(fmt) = export::ExportFormat::parse(fmt_word) else {
        return Err(SessionError::runtime(
            198,
            format!("graph export: {fmt_word} is not a supported export format"),
        ));
    };
    if case_alias {
        return Err(SessionError::runtime(
            602,
            format!("file {} already exists", dest_path.display()),
        ));
    }
    if quality.is_some() && fmt != export::ExportFormat::Jpg {
        return Err(SessionError::runtime(
            198,
            "option quality() only allowed for JPEG export",
        ));
    }
    if (width.is_some() || height.is_some())
        && matches!(
            fmt,
            export::ExportFormat::Pdf | export::ExportFormat::Ps | export::ExportFormat::Eps
        )
    {
        return Err(SessionError::runtime(
            198,
            "option width() / height() not allowed for PDF/PS/EPS export",
        ));
    }
    // Black-box Stata 19.5: PNG raster dimensions must be integers in 8..=16000 (`width(1)`,
    // `width(7)`, `width(16001)` are r(198), while `width(8)`..`width(16000)` succeed). SVG
    // accepts any non-negative integer `width()`/`height()` (including `0` and `> 16000`).
    if matches!(fmt, export::ExportFormat::Png | export::ExportFormat::Jpg) {
        if let Some(w) = width
            && !(8..=16_000).contains(&w)
        {
            return Err(SessionError::runtime(
                198,
                format!("width() invalid for {} export", fmt.label()),
            ));
        }
        if let Some(h) = height
            && !(8..=16_000).contains(&h)
        {
            return Err(SessionError::runtime(
                198,
                format!("height() invalid for {} export", fmt.label()),
            ));
        }
    }
    // Black-box Stata 19.5: `cmyk()`, `logo()`, `orientation()`, `mag()` apply only to
    // PDF/PS/EPS, `preview()` applies only to EPS, `pathprefix()` and SVG flags apply only to SVG,
    // `pagesize()`/`tmargin()`/`lmargin()`/`pageheight()`/`pagewidth()` apply only to PS, and
    // `fontdir()` applies only to EPS/PS. On PDF, `mag(0)` is r(198) while `mag(>=1)` succeeds;
    // on EPS/PS, any non-negative integer `mag()` (including 0 and >1000) succeeds.
    let is_print_vec = matches!(
        fmt,
        export::ExportFormat::Pdf | export::ExportFormat::Ps | export::ExportFormat::Eps
    );
    if (seen_cmyk || seen_logo || seen_orientation || mag_val.is_some()) && !is_print_vec {
        return Err(SessionError::runtime(
            198,
            "cmyk()/logo()/orientation()/mag() not allowed for this export format",
        ));
    }
    if fmt == export::ExportFormat::Pdf
        && let Some(m) = mag_val
        && m == 0
    {
        return Err(SessionError::runtime(198, "mag() invalid for PDF export"));
    }
    if seen_preview && fmt != export::ExportFormat::Eps {
        return Err(SessionError::runtime(
            198,
            "option preview() only allowed for EPS export",
        ));
    }
    if (seen_pathprefix || !seen_svg_flags.is_empty()) && fmt != export::ExportFormat::Svg {
        return Err(SessionError::runtime(
            198,
            "SVG-only option not allowed for this export format",
        ));
    }
    let seen_ps_only =
        seen_ps_pagesize || ps_page.tmargin_in.is_some() || ps_page.lmargin_in.is_some();
    if seen_ps_only && fmt != export::ExportFormat::Ps {
        return Err(SessionError::runtime(
            198,
            "PS-only option not allowed for this export format",
        ));
    }
    if seen_fontdir && !matches!(fmt, export::ExportFormat::Eps | export::ExportFormat::Ps) {
        return Err(SessionError::runtime(
            198,
            "option fontdir() only allowed for EPS/PS export",
        ));
    }
    // Black-box StataNow/SE 19.5: `graph export` exports ONLY the currently displayed graph;
    // specifying `name(X)` when `X` is not the active displayed graph (e.g. displaced by a newer
    // graph, drawn with `nodraw`, or renamed in memory) fails with `r(693)` BEFORE validating
    // format-specific SVG flags (`r(100)`) or opening/overwriting any destination file.
    let active_plot = session.displayed_plot();
    let plot = match &name {
        Some(n) => active_plot
            .filter(|p| p.name.as_deref() == Some(n.as_str()))
            .ok_or_else(|| SessionError::runtime(693, format!("graph {n} not found")))?,
        None => active_plot.ok_or_else(|| SessionError::runtime(601, "no graph in memory"))?,
    };
    if let Some(err) = deferred_svg_flag_err {
        return Err(err);
    }
    let svg = plot.svg.clone().unwrap_or_else(|| render_svg(plot));
    if session.fs_is_dir(&dest_path) {
        return Err(match fmt {
            export::ExportFormat::Pdf => SessionError::IoError {
                message: format!("file {} could not be opened", dest_path.display()),
                rc: 691,
            },
            export::ExportFormat::Png | export::ExportFormat::Jpg => {
                SessionError::runtime(198, format!("invalid destination {}", dest_path.display()))
            }
            export::ExportFormat::Svg | export::ExportFormat::Eps | export::ExportFormat::Ps => {
                let rc = if raw == "." { 603 } else { 608 };
                SessionError::IoError {
                    message: format!("file {} could not be opened", dest_path.display()),
                    rc,
                }
            }
        });
    }
    if !parent_ok {
        return Err(match fmt {
            export::ExportFormat::Pdf => SessionError::IoError {
                message: format!("file {} could not be opened", dest_path.display()),
                rc: 691,
            },
            export::ExportFormat::Png | export::ExportFormat::Jpg => {
                SessionError::runtime(198, format!("invalid destination {}", dest_path.display()))
            }
            export::ExportFormat::Svg | export::ExportFormat::Eps | export::ExportFormat::Ps => {
                SessionError::IoError {
                    message: format!("file {} could not be opened", dest_path.display()),
                    rc: 603,
                }
            }
        });
    }
    if fmt != export::ExportFormat::Svg {
        let bytes = export::export_svg(&svg, fmt, width, height, quality, ps_page)
            .map_err(|err| SessionError::runtime(459, format!("graph export: {err}")))?;
        crate::commands::io::write_session_bytes_atomically(session, &dest_path, &bytes, replace)?;
        session.write_output_line(&format!("file {raw} saved as {} format", fmt.label()));
        return Ok(());
    }
    // Black-box Stata 19.5: `graph export` writes to the exact filename for both inferred `.svg`
    // (including dot-prefixed `.svg` / `sub/.svg`) and explicit `as(svg)`.
    let svg_out = export::resize_svg_root(&svg, width, height);
    crate::commands::io::write_session_bytes_atomically(
        session,
        &dest_path,
        svg_out.as_bytes(),
        replace,
    )?;
    session.write_output_line(&format!("file {raw} saved as SVG format"));
    Ok(())
}

/// `graph dir [pattern] [, memory gph detail]`: lists the graphs in memory, then the `.gph`
/// files in the working directory, each group in byte order (`B2 Graph _z a1`), and replaces
/// `r()` with `r(list)`: the two groups joined by one space even when either is empty
/// (black-box verified: `" "` with neither, `"g1 "` with no file, `" a.gph"` with no graph in
/// memory).
///
/// Black-box Stata 19.5: `pattern` is one case-sensitive
/// wildcard (`*`, `?`; quotes stripped) matched against each memory name and each file name
/// with its `.gph` (`graph dir a*, memory` is `"aa "`, `graph dir review*` `" review_g.gph"`,
/// `graph dir ab` matches neither `ab2` nor `ab.gph`); `memory` lists only memory graphs and
/// `gph` only files (both: all), `detail` leaves `r(list)` as it is, each abbreviable to one
/// letter. A second pattern is r(101); an unknown or repeated option, or an option argument,
/// r(198). `r()` is cleared even when the command fails.
fn exec_graph_dir(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    session.r_returns_mut().clear();
    let (main, opts) = split_options(rest);
    let (mut memory, mut gph, mut detail) = (false, false, false);
    for opt in parse_options(opts)? {
        let flag = if opt_is(&opt.name, "memory", 1) {
            &mut memory
        } else if opt_is(&opt.name, "gph", 1) {
            &mut gph
        } else if opt_is(&opt.name, "detail", 1) {
            &mut detail
        } else {
            return Err(SessionError::option_not_allowed(&opt.name));
        };
        if opt.arg.is_some() || std::mem::replace(flag, true) {
            return Err(SessionError::option_not_allowed(&opt.name));
        }
    }
    let pattern = match split_quoted_tokens(main)?.as_slice() {
        [] => None,
        [one] => Some(unquote_stata_string(one)?),
        [_, extra, ..] => {
            return Err(SessionError::runtime(101, format!("{extra} not allowed")));
        }
    };
    let (memory, gph) = if memory || gph {
        (memory, gph)
    } else {
        (true, true)
    };
    let wanted = |name: &str| {
        pattern
            .as_deref()
            .is_none_or(|pattern| crate::commands::wildcard_match(pattern, name))
    };
    let mut names: Vec<String> = Vec::new();
    if memory {
        for name in session.plots().iter().filter_map(|p| p.name.clone()) {
            if wanted(&name) && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names.sort();
    let mut files: Vec<String> = if gph {
        if let Some(mem_fs) = session.memory_fs() {
            mem_fs
                .list_dir(&session.lexical_path("."))
                .map(|entries| {
                    entries
                        .into_iter()
                        .filter(|e| !e.is_dir)
                        .map(|e| e.name)
                        .filter(|n| {
                            std::path::Path::new(n)
                                .extension()
                                .is_some_and(|x| x == "gph")
                                && wanted(n)
                        })
                        .collect()
                })
                .unwrap_or_default()
        } else {
            std::fs::read_dir(session.lexical_path("."))
                .map(|dir| {
                    dir.filter_map(Result::ok)
                        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                        .filter_map(|e| e.file_name().into_string().ok())
                        .filter(|n| {
                            std::path::Path::new(n)
                                .extension()
                                .is_some_and(|x| x == "gph")
                                && wanted(n)
                        })
                        .collect()
                })
                .unwrap_or_default()
        }
    } else {
        Vec::new()
    };
    files.sort();
    let shown: Vec<&str> = names.iter().chain(&files).map(String::as_str).collect();
    if !shown.is_empty() {
        session.write_output_line(&shown.join("  "));
    }
    let list = format!("{} {}", names.join(" "), files.join(" "));
    session.r_returns_mut().set_macro("list", list);
    Ok(())
}

fn exec_graph_display(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, _) = split_options(rest);
    let name = main.trim();
    let plots = session.plots().to_vec();
    let idx = if name.is_empty() {
        // Black-box StataNow/SE 19.5: bare `graph display` displays the current memory graph
        // (`session.current_plot_name()`), falling back to the default unnamed `"Graph"` if in
        // memory; if neither exists (e.g. after `graph drop B` with only named `A` remaining),
        // bare `graph display` returns r(111).
        session
            .current_plot_name()
            .and_then(|cur| plots.iter().rposition(|p| p.name.as_deref() == Some(cur)))
            .or_else(|| {
                plots
                    .iter()
                    .rposition(|p| p.name.as_deref() == Some("Graph"))
            })
    } else {
        plots.iter().rposition(|p| p.name.as_deref() == Some(name))
    };
    let Some(idx) = idx else {
        let shown = if name.is_empty() { "Graph" } else { name };
        return Err(SessionError::runtime(
            111,
            format!("graph {shown} not found"),
        ));
    };
    // The displayed graph becomes the current displayed window (target of `graph export`),
    // sets `current_plot_name`, and moves to the back of `plots`.
    let mut next_plots = Vec::with_capacity(plots.len());
    let mut shown = None;
    for (i, mut plot) in plots.into_iter().enumerate() {
        if i == idx {
            plot.metadata.remove(NODRAW_PLOT);
            shown = Some(plot);
        } else {
            next_plots.push(plot);
        }
    }
    if let Some(plot) = shown {
        session.set_current_plot_name(plot.name.clone());
        session.set_displayed_plot(Some(plot.clone()));
        next_plots.push(plot);
    }
    session.set_plots_only(next_plots);
    Ok(())
}

fn exec_graph_close(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    // Black-box StataNow/SE 19.5 batch/console mode: `graph close` closes GUI windows only
    // and leaves the active rendered image intact for `graph export`, while clearing the
    // current-graph pointer when `_all` (or the current graph name) is closed so bare
    // `graph display` returns r(111) when no `"Graph"` exists.
    let (main, _) = split_options(rest);
    let names: Vec<&str> = main.split_whitespace().collect();
    if names.is_empty()
        || names.contains(&"_all")
        || session
            .current_plot_name()
            .is_some_and(|cur| names.contains(&cur))
    {
        session.set_current_plot_name(None);
    }
    Ok(())
}

/// `graph rename [oldname] newname [, replace]`: one name renames the current graph (black-box
/// verified: no name r(100), three r(103), a missing `oldname` r(111), an existing `newname`
/// without `replace` r(110); with `replace` the existing `newname` graph is discarded).
fn exec_graph_rename(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts) = split_options(rest);
    let mut replace = false;
    for opt in opts.split_whitespace() {
        if opt.eq_ignore_ascii_case("replace") {
            replace = true;
        } else {
            return Err(SessionError::option_not_allowed(opt));
        }
    }
    let names: Vec<&str> = main.split_whitespace().collect();
    let plots = session.plots().to_vec();
    let (idx, old, new) = match names.as_slice() {
        [] => return Err(SessionError::runtime(100, "graph name required")),
        [new] => {
            let Some(cur) = session.current_plot_name() else {
                return Err(SessionError::runtime(111, "no current graph"));
            };
            let Some(idx) = plots.iter().rposition(|p| p.name.as_deref() == Some(cur)) else {
                return Err(SessionError::runtime(111, "no current graph"));
            };
            (idx, cur.to_string(), *new)
        }
        [old, new] => {
            let Some(idx) = plots.iter().rposition(|p| p.name.as_deref() == Some(*old)) else {
                return Err(SessionError::runtime(111, format!("graph {old} not found")));
            };
            (idx, (*old).to_string(), *new)
        }
        _ => return Err(SessionError::runtime(103, "too many names specified")),
    };
    if old == new {
        return Ok(());
    }
    if !replace && plots.iter().any(|p| p.name.as_deref() == Some(new)) {
        return Err(SessionError::runtime(
            110,
            format!("graph {new} already exists"),
        ));
    }
    // Black-box StataNow/SE 19.5: `graph rename` renames the stored memory graph (updating
    // `current_plot_name` if the renamed graph was current); the currently displayed window
    // retains its previous name until redrawn, re-displayed, or edited with `gr_edit .`.
    let mut next_plots = Vec::with_capacity(plots.len());
    for (i, mut plot) in plots.into_iter().enumerate() {
        if i == idx {
            plot.name = Some(new.to_string());
        } else if plot.name.as_deref() == Some(new) || plot.name.as_deref() == Some(old.as_str()) {
            continue;
        }
        next_plots.push(plot);
    }
    session.set_plots_only(next_plots);
    if session.current_plot_name() == Some(old.as_str()) {
        session.set_current_plot_name(Some(new.to_string()));
    }
    Ok(())
}

/// `graph copy [oldname] newname [, replace]`: copy a stored graph under a new name
/// (black-box Stata 19.5: clears `r()` on success; existing `newname` without `replace` is
/// r(110); missing `oldname` is r(111)).
fn exec_graph_copy(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts) = split_options(rest);
    let mut replace = false;
    for opt in opts.split_whitespace() {
        if opt.eq_ignore_ascii_case("replace") {
            replace = true;
        } else {
            return Err(SessionError::option_not_allowed(opt));
        }
    }
    let names: Vec<&str> = main.split_whitespace().collect();
    let plots = session.plots().to_vec();
    let (src_idx, new_name) = match names.as_slice() {
        [] => return Err(SessionError::runtime(100, "graph name required")),
        [new] => {
            let Some(cur) = session.current_plot_name() else {
                return Err(SessionError::runtime(111, "no current graph"));
            };
            let Some(idx) = plots.iter().rposition(|p| p.name.as_deref() == Some(cur)) else {
                return Err(SessionError::runtime(111, "no current graph"));
            };
            (idx, *new)
        }
        [old, new] => {
            let Some(idx) = plots.iter().rposition(|p| p.name.as_deref() == Some(*old)) else {
                return Err(SessionError::runtime(111, format!("graph {old} not found")));
            };
            (idx, *new)
        }
        _ => return Err(SessionError::runtime(103, "too many names specified")),
    };
    if plots[src_idx].name.as_deref() == Some(new_name) {
        return Ok(());
    }
    if !replace && plots.iter().any(|p| p.name.as_deref() == Some(new_name)) {
        return Err(SessionError::runtime(
            110,
            format!("graph {new_name} already exists"),
        ));
    }
    let mut cloned = plots[src_idx].clone();
    cloned.name = Some(new_name.to_string());
    let mut next_plots: Vec<PlotSpec> = plots
        .into_iter()
        .filter(|p| p.name.as_deref() != Some(new_name))
        .collect();
    next_plots.push(cloned);
    session.set_plots_only(next_plots);
    // Black-box Stata 19.5: `graph copy` makes the newly created copy the current graph.
    session.set_current_plot_name(Some(new_name.to_string()));
    Ok(())
}

fn exec_graph_drop(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let names: Vec<&str> = rest.split_whitespace().collect();
    if names.is_empty() {
        return Err(SessionError::syntax("graph drop: graph name required"));
    }
    if names.contains(&"_all") {
        session.drop_all_plots();
        return Ok(());
    }
    let plots = session.plots().to_vec();
    for n in &names {
        if !plots.iter().any(|p| p.name.as_deref() == Some(*n)) {
            return Err(SessionError::runtime(111, format!("graph {n} not found")));
        }
    }
    // Black-box StataNow/SE 19.5: `graph drop <name>` removes `<name>` from memory WITHOUT
    // altering the currently displayed window, and clears `current_plot_name` if the current
    // graph was dropped (so a subsequent bare `graph display` returns r(111)).
    let remaining: Vec<PlotSpec> = plots
        .into_iter()
        .filter(|plot| !names.iter().any(|n| plot.name.as_deref() == Some(*n)))
        .collect();
    session.set_plots_only(remaining);
    if session
        .current_plot_name()
        .is_some_and(|cur| names.contains(&cur))
    {
        session.set_current_plot_name(None);
    }
    Ok(())
}

/// `gr_current localname : [graphname] [, newgraph replace query draw nodraw]`:
/// Stata's internal graphics utility for resolving or claiming the current graph name into
/// `localname` without altering `r()` (black-box verified against StataNow/SE 19.5).
pub fn exec_gr_current(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let Some((lhs, rhs)) = rest.split_once(':') else {
        return Err(SessionError::runtime(9, "gr_current: colon `:` required"));
    };
    let mac_name = lhs.trim();
    if mac_name.is_empty() || mac_name.contains(char::is_whitespace) {
        return Err(SessionError::runtime(
            9,
            "gr_current: single macro name required",
        ));
    }
    let (main_raw, opts_raw) = split_options(rhs);
    let mut newgraph = false;
    let mut replace = false;
    let mut query = false;
    let mut draw = false;
    let mut nodraw = false;
    for opt in parse_options(opts_raw)? {
        if opt.arg.is_some() {
            return Err(SessionError::syntax(format!(
                "option {}() not allowed",
                opt.raw_name
            )));
        }
        let l = opt.name.as_str();
        if opt_is(l, "newgraph", 1) {
            newgraph = true;
        } else if opt_is(l, "query", 1) {
            query = true;
        } else if l == "replace" {
            replace = true;
        } else if l == "draw" {
            draw = true;
        } else if l == "nodraw" {
            nodraw = true;
        } else {
            return Err(SessionError::option_not_allowed(&opt.raw_name));
        }
    }
    if draw && nodraw {
        return Err(SessionError::syntax(
            "options draw and nodraw may not be combined",
        ));
    }
    let trimmed_main = main_raw.trim();
    let explicit_name = if trimmed_main.is_empty() {
        None
    } else {
        let tokens: Vec<&str> = trimmed_main.split_whitespace().collect();
        if tokens.len() > 1 {
            return Err(SessionError::runtime(103, "too many graph names"));
        }
        let tok = tokens[0];
        if tok.starts_with('"')
            || tok.starts_with("`\"")
            || !crate::commands::is_valid_stata_name_syntax(tok)
        {
            return Err(SessionError::syntax(format!("{tok} invalid graph name")));
        }
        Some(tok.to_string())
    };

    // Black-box Stata 19.5: `query` makes `gr_current` strictly read-only even when combined with
    // `newgraph` and/or `replace` — it never drops any graph and never alters `current_plot_name`.
    if query {
        if let Some(gname) = explicit_name {
            let exists = session
                .plots()
                .iter()
                .any(|p| p.name.as_deref() == Some(gname.as_str()));
            if !exists {
                return Err(SessionError::runtime(
                    111,
                    format!("graph {gname} not found"),
                ));
            }
            session.set_local_macro(mac_name, gname);
            return Ok(());
        }
        let cur_name = match session.current_plot_name() {
            Some(cur) => cur.to_string(),
            None => {
                if session
                    .plots()
                    .iter()
                    .any(|p| p.name.as_deref() == Some("Graph"))
                {
                    "Graph".to_string()
                } else {
                    return Err(SessionError::syntax("no current graph"));
                }
            }
        };
        let exists = session
            .plots()
            .iter()
            .any(|p| p.name.as_deref() == Some(cur_name.as_str()));
        if !exists {
            return Err(SessionError::runtime(
                111,
                format!("graph {cur_name} not found"),
            ));
        }
        session.set_local_macro(mac_name, cur_name);
        return Ok(());
    }

    if newgraph {
        let target = explicit_name.unwrap_or_else(|| "Graph".to_string());
        let exists = session
            .plots()
            .iter()
            .any(|p| p.name.as_deref() == Some(target.as_str()));
        if exists {
            if !replace {
                return Err(SessionError::runtime(
                    110,
                    format!("graph {target} already exists"),
                ));
            }
            let remaining: Vec<PlotSpec> = session
                .plots()
                .iter()
                .filter(|p| p.name.as_deref() != Some(target.as_str()))
                .cloned()
                .collect();
            session.set_plots_only(remaining);
        }
        // Black-box Stata 19.5: `gr_current ..., newgraph` claims `target` as the active
        // current-graph name before the caller draws it (so a subsequent bare `, query` sees
        // a named-but-unbuilt target -> `r(111)`, whereas an empty current pointer -> `r(198)`).
        session.set_current_plot_name(Some(target.clone()));
        session.set_local_macro(mac_name, target);
        return Ok(());
    }

    if let Some(gname) = explicit_name {
        let exists = session
            .plots()
            .iter()
            .any(|p| p.name.as_deref() == Some(gname.as_str()));
        if !exists {
            return Err(SessionError::runtime(
                111,
                format!("graph {gname} not found"),
            ));
        }
        session.set_current_plot_name(Some(gname.clone()));
        if draw {
            exec_graph_display(session, &gname)?;
        }
        session.set_local_macro(mac_name, gname);
        return Ok(());
    }

    // No explicit graph name, not `query`, not `newgraph`: resolve active `current_plot_name`,
    // falling back to the default unnamed `"Graph"` when `current_plot_name` is cleared (e.g.
    // after `graph drop g2`) and `"Graph"` is still in memory (black-box Stata 19.5).
    let cur_name = match session.current_plot_name() {
        Some(cur) => cur.to_string(),
        None => {
            if session
                .plots()
                .iter()
                .any(|p| p.name.as_deref() == Some("Graph"))
            {
                "Graph".to_string()
            } else {
                return Err(SessionError::runtime(111, "graph Graph not found"));
            }
        }
    };
    let exists = session
        .plots()
        .iter()
        .any(|p| p.name.as_deref() == Some(cur_name.as_str()));
    if !exists {
        return Err(SessionError::runtime(
            111,
            format!("graph {cur_name} not found"),
        ));
    }
    if draw {
        exec_graph_display(session, &cur_name)?;
    }
    session.set_local_macro(mac_name, cur_name);
    Ok(())
}

/// `plot yvar [yvar2 [yvar3]] xvar [if] [in] [, hlines(#) vlines(#) columns(#) lines(#) encode]`:
/// Stata's legacy ASCII scatter plot command (byable, preserves `r()`, rejects weights with
/// `r(101)`, black-box verified against StataNow/SE 19.5).
pub fn exec_plot(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main_raw, opts_raw) = split_options(rest);
    let main_noweight = split_weight_disallowed(main_raw)?;
    let (varlist_raw, if_expr, in_range) = extract_if_in(&main_noweight)?;
    let trimmed_vars = varlist_raw.trim();
    if trimmed_vars.is_empty() {
        return Err(SessionError::runtime(100, "varlist required"));
    }
    for tok in trimmed_vars.split_whitespace() {
        if tok.contains('.') || tok.contains('#') {
            if tok.starts_with("c.")
                || tok.starts_with("C.")
                || tok.starts_with('.')
                || tok.as_bytes().first().is_some_and(u8::is_ascii_digit)
            {
                return Err(SessionError::syntax(format!("{tok} invalid name")));
            }
            return Err(SessionError::runtime(
                101,
                "factor-variable and time-series operators not allowed",
            ));
        }
    }
    let vars = resolve_varlist(session.dataset(), trimmed_vars, false)?;
    if vars.len() < 2 {
        return Err(SessionError::runtime(102, "too few variables specified"));
    }
    if vars.len() > 4 {
        return Err(SessionError::runtime(103, "too many variables specified"));
    }

    let mut columns: usize = 75;
    let mut lines: usize = 23;
    let mut hlines: Option<usize> = None;
    let mut vlines: Option<usize> = None;
    let mut encode = false;
    let parse_int_opt = |opt: &ParsedOption| -> Result<i64, SessionError> {
        let raw = opt
            .arg
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| SessionError::syntax(format!("option {}() invalid", opt.raw_name)))?;
        raw.parse::<i64>()
            .map_err(|_| SessionError::syntax(format!("option {}() invalid", opt.raw_name)))
    };
    for opt in parse_options(opts_raw)? {
        let l = opt.name.as_str();
        if opt_is(l, "columns", 1) {
            let v = parse_int_opt(&opt)?;
            if !(30..=133).contains(&v) {
                return Err(SessionError::syntax("columns() must be between 30 and 133"));
            }
            columns = v as usize;
        } else if opt_is(l, "lines", 1) {
            let v = parse_int_opt(&opt)?;
            if !(13..=83).contains(&v) {
                return Err(SessionError::syntax("lines() must be between 13 and 83"));
            }
            lines = v as usize;
        } else if opt_is(l, "hlines", 2) {
            let v = parse_int_opt(&opt)?;
            if v < 0 {
                return Err(SessionError::syntax("hlines() invalid"));
            }
            hlines = Some(v as usize);
        } else if opt_is(l, "vlines", 2) {
            let v = parse_int_opt(&opt)?;
            if v < 0 {
                return Err(SessionError::syntax("vlines() invalid"));
            }
            vlines = Some(v as usize);
        } else if opt_is(l, "encode", 1) {
            if opt.arg.is_some() {
                return Err(SessionError::syntax(
                    "option encode does not take an argument",
                ));
            }
            encode = true;
        } else {
            return Err(SessionError::option_not_allowed(&opt.raw_name));
        }
    }
    let max_hlines = lines.saturating_sub(3);
    if let Some(h) = hlines
        && h > max_hlines
    {
        return Err(SessionError::syntax(format!(
            "hlines() must be between 0 and {max_hlines}"
        )));
    }
    if let Some(v) = vlines
        && v > columns
    {
        return Err(SessionError::syntax(format!(
            "vlines() must be between 0 and {columns}"
        )));
    }

    let mask = eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    let x_name = &vars[vars.len() - 1];
    let y_names = &vars[..vars.len() - 1];
    let extract_num = |name: &str| -> Vec<Option<f64>> {
        let Some(var) = session.dataset().variable(name) else {
            return vec![None; mask.len()];
        };
        if var.storage_type().is_string() {
            return vec![None; mask.len()];
        }
        (0..mask.len())
            .map(|r| match var.data().get_num(r) {
                Some(StataNum::Finite(v)) => Some(v),
                _ => None,
            })
            .collect()
    };
    let xcol = extract_num(x_name);
    let ycols: Vec<Vec<Option<f64>>> = y_names.iter().map(|n| extract_num(n)).collect();
    let (mut xmin, mut xmax) = (f64::INFINITY, f64::NEG_INFINITY);
    let (mut ymin, mut ymax) = (f64::INFINITY, f64::NEG_INFINITY);
    let mut plotted: Vec<(usize, f64, f64)> = Vec::new();
    for (r, &on) in mask.iter().enumerate() {
        if !on {
            continue;
        }
        let Some(xv) = xcol[r] else {
            continue;
        };
        for (si, ycol) in ycols.iter().enumerate() {
            if let Some(yv) = ycol[r] {
                xmin = xmin.min(xv);
                xmax = xmax.max(xv);
                ymin = ymin.min(yv);
                ymax = ymax.max(yv);
                plotted.push((si, xv, yv));
            }
        }
    }
    let plot_h = lines.saturating_sub(4).max(1);
    let plot_w = columns.saturating_sub(14).max(10);
    let mut grid = vec![vec![' '; plot_w]; plot_h];
    let markers = if encode {
        ['a', 'b', 'c']
    } else if y_names.len() == 1 {
        ['*', '*', '*']
    } else {
        ['*', '+', 'o']
    };
    if !plotted.is_empty() {
        let xspan = xmax - xmin;
        let yspan = ymax - ymin;
        for &(si, xv, yv) in &plotted {
            let cx = if xspan > 0.0 {
                (((xv - xmin) / xspan) * (plot_w - 1) as f64).round() as usize
            } else {
                plot_w / 2
            }
            .min(plot_w - 1);
            let cy = if yspan > 0.0 {
                (((ymax - yv) / yspan) * (plot_h - 1) as f64).round() as usize
            } else {
                plot_h / 2
            }
            .min(plot_h - 1);
            grid[cy][cx] = markers[si.min(2)];
        }
    }
    let fmt_axis = |v: f64| -> String {
        let s = crate::session::format_macro_number(v);
        if s.len() > 10 { format!("{v:.4}") } else { s }
    };
    let y_header = y_names.join(", ");
    session.write_output_line(&format!("   {y_header} vs {x_name}"));
    for (row_idx, row) in grid.iter().enumerate() {
        let prefix = if row_idx == 0 && ymax.is_finite() {
            format!("{:>10} |", fmt_axis(ymax))
        } else if row_idx + 1 == plot_h && ymin.is_finite() {
            format!("{:>10} |", fmt_axis(ymin))
        } else {
            "           |".to_string()
        };
        let line: String = row.iter().collect();
        session.write_output_line(&format!("{prefix}{line}"));
    }
    session.write_output_line(&format!("           +{}", "-".repeat(plot_w)));
    if xmin.is_finite() && xmax.is_finite() {
        session.write_output_line(&format!(
            "            {:<10}{}{:>10}",
            fmt_axis(xmin),
            " ".repeat(plot_w.saturating_sub(20)),
            fmt_axis(xmax),
        ));
    }
    Ok(())
}

// =============================================================================================
// Shared parsing helpers
// =============================================================================================

fn split_first_word(s: &str) -> (&str, &str) {
    let s = s.trim_start();
    match s.find(char::is_whitespace) {
        Some(i) => (&s[..i], &s[i..]),
        None => (s, ""),
    }
}

fn opt_is(name: &str, full: &str, min: usize) -> bool {
    name.len() >= min && full.starts_with(name)
}

/// Quote-aware scanner state over Stata command text.
struct Scan<'a> {
    b: &'a [u8],
    i: usize,
    in_quotes: bool,
    compound: usize,
}

impl<'a> Scan<'a> {
    fn new(s: &'a str, start: usize) -> Self {
        Self {
            b: s.as_bytes(),
            i: start,
            in_quotes: false,
            compound: 0,
        }
    }

    /// Advance past one byte (or a two-byte compound quote); returns whether the byte at the
    /// old position was outside every quote.
    fn step(&mut self) -> bool {
        let b = self.b;
        let i = self.i;
        if b[i] == b'`' && i + 1 < b.len() && b[i + 1] == b'"' {
            self.compound += 1;
            self.i += 2;
            return false;
        }
        if self.compound > 0 && b[i] == b'"' && i + 1 < b.len() && b[i + 1] == b'\'' {
            self.compound -= 1;
            self.i += 2;
            return false;
        }
        if self.compound == 0 && b[i] == b'"' {
            self.in_quotes = !self.in_quotes;
            self.i += 1;
            return false;
        }
        self.i += 1;
        !self.in_quotes && self.compound == 0
    }
}

/// Index of the `)` closing the `(` at `open`.
fn matching_paren(s: &str, open: usize) -> Result<usize, SessionError> {
    let mut scan = Scan::new(s, open);
    let mut depth = 0usize;
    while scan.i < scan.b.len() {
        let at = scan.i;
        if scan.step() {
            match scan.b[at] {
                b'(' => depth += 1,
                b')' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        return Ok(at);
                    }
                }
                _ => {}
            }
        }
    }
    Err(SessionError::syntax("unmatched parenthesis"))
}

/// Index of the next top-level `||` at or after `from`.
fn find_pipes(s: &str, from: usize) -> Option<usize> {
    let mut scan = Scan::new(s, from);
    let mut depth = 0usize;
    while scan.i < scan.b.len() {
        let at = scan.i;
        if scan.step() {
            match scan.b[at] {
                b'(' => depth += 1,
                b')' => depth = depth.saturating_sub(1),
                b'|' if depth == 0 && scan.b.get(at + 1) == Some(&b'|') => return Some(at),
                _ => {}
            }
        }
    }
    None
}

/// Canonicalize a case-sensitive Stata weight keyword abbreviation (`w..weight`, `aw..aweight`,
/// `fw..fweight`, `pw..pweight`, `iw..iweight`).
fn canonical_weight_kind(raw: &str) -> Option<&'static str> {
    if !raw.is_empty() && "weight".starts_with(raw) {
        Some("weight")
    } else if raw.len() >= 2 && "aweight".starts_with(raw) {
        Some("aweight")
    } else if raw.len() >= 2 && "fweight".starts_with(raw) {
        Some("fweight")
    } else if raw.len() >= 2 && "pweight".starts_with(raw) {
        Some("pweight")
    } else if raw.len() >= 2 && "iweight".starts_with(raw) {
        Some("iweight")
    } else {
        None
    }
}

/// Find the matching `]` for `[` at `open`, respecting nested `[...]` and Stata quotes.
fn find_matching_bracket(s: &str, open: usize) -> Option<usize> {
    let mut scan = Scan::new(s, open + 1);
    let mut bdepth = 1usize;
    while scan.i < scan.b.len() {
        let at = scan.i;
        if scan.step() {
            match scan.b[at] {
                b'[' => bdepth += 1,
                b']' => {
                    bdepth -= 1;
                    if bdepth == 0 {
                        return Some(at);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Split `inner` on the first top-level single `=` (not `==`, `!=`, `~=`, `<=`, `>=`, outside
/// quotes, parens, and nested brackets).
fn split_weight_assignment(inner: &str) -> Option<(&str, &str)> {
    let mut scan = Scan::new(inner, 0);
    let mut pdepth = 0usize;
    let mut bdepth = 0usize;
    while scan.i < scan.b.len() {
        let at = scan.i;
        if scan.step() {
            match scan.b[at] {
                b'(' => pdepth += 1,
                b')' => pdepth = pdepth.saturating_sub(1),
                b'[' => bdepth += 1,
                b']' => bdepth = bdepth.saturating_sub(1),
                b'=' if pdepth == 0 && bdepth == 0 => {
                    let prev = at.checked_sub(1).map(|i| scan.b[i]);
                    let next = scan.b.get(at + 1).copied();
                    if !matches!(prev, Some(b'=' | b'!' | b'~' | b'<' | b'>')) && next != Some(b'=')
                    {
                        return Some((&inner[..at], &inner[at + 1..]));
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// Split a weight clause (`[fwei=pop]`) off a command body: `(body, Some((canonical_kind, exp)))`.
/// Preserves observation subscripts and `[...]` grouping brackets inside `if` expressions (e.g.
/// `if x[grp~=0] > 0`, `if [x > 3]`, `if ![x <= 3] [aw=wv]`), ignores empty `[]` (spaced or
/// glued), and rejects malformed/duplicate weight clauses with `r(198)` (black-box Stata 19.5).
pub(crate) fn split_weight(main: &str) -> Result<(String, Option<(String, String)>), SessionError> {
    split_weight_with_mode(main, true)
}

/// Strip/reject weight clauses for unweighted standalone graphics commands (`plot`, `lowess`):
/// empty `[]` is ignored and `if`-expression subscripts/grouping brackets are preserved, while
/// any non-empty weight clause (valid, abbreviated, malformed, unclosed, or duplicate) returns
/// `r(101)` ("weights not allowed"), matching StataNow/SE 19.5.
pub(crate) fn split_weight_disallowed(main: &str) -> Result<String, SessionError> {
    let (body, weight) = split_weight_with_mode(main, false)?;
    if weight.is_some() {
        return Err(SessionError::runtime(101, "weights not allowed"));
    }
    Ok(body)
}

/// Lenient weight extractor for immediate `twoway scatteri` / `twoway pci` bodies: strips empty
/// `[]` and syntactically valid canonical weight clauses (`[w/aw/fw/pw/iw=exp]`), while leaving
/// non-weight bracket tokens (e.g. `[bogus]`, `[1]`, `[AW=wv]`) intact as trailing label tokens
/// matching StataNow/SE 19.5.
fn split_weight_immediate(main: &str) -> Result<(String, Option<(String, String)>), SessionError> {
    let mut body = String::with_capacity(main.len());
    let mut last_copied = 0usize;
    let mut found: Option<(String, String)> = None;
    let mut scan = Scan::new(main, 0);
    let mut depth = 0usize;
    while scan.i < scan.b.len() {
        let at = scan.i;
        if !scan.step() {
            continue;
        }
        match main.as_bytes()[at] {
            b'(' => depth += 1,
            b')' => depth = depth.saturating_sub(1),
            b'[' if depth == 0 => {
                let Some(close) = find_matching_bracket(main, at) else {
                    continue;
                };
                let inner = &main[at + 1..close];
                if inner.trim().is_empty() {
                    body.push_str(&main[last_copied..at]);
                    body.push(' ');
                    last_copied = close + 1;
                    scan.i = close + 1;
                } else if let Some((lhs, rhs)) = split_weight_assignment(inner)
                    && let Some(canon) = canonical_weight_kind(lhs.trim())
                    && !rhs.trim().is_empty()
                {
                    if found.is_some() {
                        return Err(SessionError::syntax(
                            "weights may not be specified more than once",
                        ));
                    }
                    found = Some((canon.to_string(), rhs.trim().to_string()));
                    body.push_str(&main[last_copied..at]);
                    body.push(' ');
                    last_copied = close + 1;
                    scan.i = close + 1;
                } else {
                    scan.i = close + 1;
                }
            }
            _ => {}
        }
    }
    if last_copied == 0 {
        return Ok((main.to_string(), found));
    }
    body.push_str(&main[last_copied..]);
    Ok((body, found))
}

fn split_weight_with_mode(
    main: &str,
    allow_weights: bool,
) -> Result<(String, Option<(String, String)>), SessionError> {
    let bytes = main.as_bytes();
    let is_ident_byte = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || !b.is_ascii();
    let mut body = String::with_capacity(main.len());
    let mut last_copied = 0usize;
    let mut found: Option<(String, String)> = None;
    let mut scan = Scan::new(main, 0);
    let mut depth = 0usize;
    let mut in_if = false;
    let mut expect_if_operand = false;
    while scan.i < scan.b.len() {
        let at = scan.i;
        let stepped = scan.step();
        if !stepped {
            // Quoted string literal (`"..."` or `` `"..."' ``) is an operand in `if`.
            if depth == 0 && in_if {
                expect_if_operand = false;
            }
            continue;
        }
        let b = bytes[at];
        if depth > 0 {
            if b == b'(' {
                depth += 1;
            } else if b == b')' {
                depth -= 1;
                if depth == 0 && in_if {
                    expect_if_operand = false;
                }
            }
            continue;
        }
        match b {
            b'(' => {
                depth += 1;
            }
            b'[' => {
                // Inside `if`, `[` is a weight delimiter terminating `if` ONLY when it follows a
                // complete operand AND is preceded by whitespace (`if x > 3 [aw=wv]`,
                // `if [x > 3] [aw=wv]`). Any `[` in operand-expected position (`if [x > 3]`,
                // `if ![x <= 3]`) or glued without whitespace (`if x[_n-1] > 0`, `if x[grp~=0] > 0`,
                // `if x[] > 0`, `if x[w=1] > 0`, `if(x>3)[aw=wv]`, `if[x>3][aw=wv]`) stays inside
                // the `if` expression so valid subscripts/grouping brackets work and invalid forms
                // fail closed in `parse_expr` (black-box Stata 19.5).
                let prev_ws = at > 0 && bytes[at - 1].is_ascii_whitespace();
                if in_if && (expect_if_operand || !prev_ws) {
                    let Some(close) = find_matching_bracket(main, at) else {
                        return Err(SessionError::syntax("unmatched ["));
                    };
                    scan.i = close + 1;
                    expect_if_operand = false;
                    continue;
                }
                let Some(close) = find_matching_bracket(main, at) else {
                    if !allow_weights {
                        return Err(SessionError::runtime(101, "weights not allowed"));
                    }
                    return Err(SessionError::syntax("unmatched ["));
                };
                let inner = &main[at + 1..close];
                // Outside `if`, or terminating `if` after a complete operand + whitespace.
                in_if = false;
                expect_if_operand = false;
                if inner.trim().is_empty() {
                    // Black-box Stata 19.5: empty `[]` (spaced or glued `x[]`) is ignored.
                    body.push_str(&main[last_copied..at]);
                    body.push(' ');
                    last_copied = close + 1;
                    scan.i = close + 1;
                    continue;
                }
                if let Some((lhs, rhs)) = split_weight_assignment(inner) {
                    if !allow_weights {
                        return Err(SessionError::runtime(101, "weights not allowed"));
                    }
                    let kind_raw = lhs.trim();
                    let exp = rhs.trim();
                    let Some(canon) = canonical_weight_kind(kind_raw) else {
                        return Err(SessionError::syntax(format!("invalid weight [{inner}]")));
                    };
                    if exp.is_empty() {
                        return Err(SessionError::syntax(format!("invalid weight [{inner}]")));
                    }
                    if found.is_some() {
                        return Err(SessionError::syntax(
                            "weights may not be specified more than once",
                        ));
                    }
                    found = Some((canon.to_string(), exp.to_string()));
                    body.push_str(&main[last_copied..at]);
                    body.push(' ');
                    last_copied = close + 1;
                    scan.i = close + 1;
                    continue;
                }
                if !allow_weights {
                    return Err(SessionError::runtime(101, "weights not allowed"));
                }
                return Err(SessionError::syntax(format!("invalid weight [{inner}]")));
            }
            _ => {
                let prev_is_ident = at > 0 && is_ident_byte(bytes[at - 1]);
                if !in_if
                    && !prev_is_ident
                    && bytes[at..].starts_with(b"if")
                    && bytes.get(at + 2).is_some_and(|next| {
                        next.is_ascii_whitespace()
                            || matches!(next, b'(' | b'[' | b'!' | b'-' | b'+' | b'"' | b'`')
                    })
                {
                    in_if = true;
                    expect_if_operand = true;
                    scan.i = at + 2;
                } else if in_if
                    && !expect_if_operand
                    && !prev_is_ident
                    && bytes[at..].starts_with(b"in")
                    && bytes.get(at + 2).is_some_and(|next| {
                        next.is_ascii_whitespace() || matches!(next, b'/' | b'-')
                    })
                {
                    in_if = false;
                    expect_if_operand = false;
                    scan.i = at + 2;
                } else if in_if && !b.is_ascii_whitespace() {
                    expect_if_operand = matches!(
                        b,
                        b'!' | b'~'
                            | b'+'
                            | b'-'
                            | b'*'
                            | b'/'
                            | b'^'
                            | b'&'
                            | b'|'
                            | b'='
                            | b'<'
                            | b'>'
                            | b','
                    );
                }
            }
        }
    }
    if last_copied == 0 {
        return Ok((main.to_string(), found));
    }
    body.push_str(&main[last_copied..]);
    Ok((body, found))
}

/// Text lines of a `title()`-style argument: each quoted string is a line; unquoted text is one
/// line; suboptions after a top-level comma are ignored.
fn text_lines(arg: Option<&str>) -> Result<Vec<String>, SessionError> {
    let (main, _) = split_options(arg.unwrap_or(""));
    let main = main.trim();
    if main.is_empty() {
        return Ok(Vec::new());
    }
    let quoted = |t: &str| t.starts_with('"') || t.starts_with("`\"");
    let tokens = split_quoted_tokens(main)?;
    if !tokens.first().is_some_and(|t| quoted(t)) {
        return Ok(vec![main.to_string()]);
    }
    let mut lines: Vec<String> = Vec::new();
    for tok in tokens {
        if quoted(&tok) {
            lines.push(unquote_stata_string(&tok)?);
        } else if let Some(last) = lines.last_mut() {
            last.push(' ');
            last.push_str(&tok);
        }
    }
    if lines.iter().all(String::is_empty) {
        return Ok(Vec::new());
    }
    Ok(lines)
}

/// The lines of a title option. Black-box Stata 19.5: `ytitle(, size(small))` has none and leaves
/// the title as it is, `ytitle("")` removes it.
fn title_lines(arg: Option<&str>) -> Result<Option<Vec<String>>, SessionError> {
    let has_text = !split_options(arg.unwrap_or("")).0.trim().is_empty();
    has_text.then(|| text_lines(arg)).transpose()
}

fn parse_number(opt: &ParsedOption) -> Result<f64, SessionError> {
    let text = opt.arg.as_deref().unwrap_or("").trim();
    text.parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .ok_or_else(|| SessionError::runtime(198, format!("option {}() invalid", opt.name)))
}

fn numlist_arg(arg: Option<&str>) -> Result<Vec<f64>, SessionError> {
    let (main, _) = split_options(arg.unwrap_or(""));
    let main = main.trim();
    if main.is_empty() {
        return Ok(Vec::new());
    }
    crate::runtime::control_flow::expand_numlist(main)
}

/// Graph-level options shared by every graph command.
#[derive(Debug, Default)]
struct GraphOptions {
    /// `Some(empty)` = explicitly suppressed (`title("")`).
    title: Option<Vec<String>>,
    subtitle: Option<Vec<String>>,
    note: Option<Vec<String>>,
    caption: Option<Vec<String>>,
    x_title: Option<Vec<String>>,
    /// `ttitle()`, which wins over `xtitle()`.
    t_title: Option<Vec<String>>,
    y_title: Option<Vec<String>>,
    x_lines: Vec<f64>,
    /// The arguments of `tline()`, for [`time_lines`].
    t_lines: Vec<String>,
    y_lines: Vec<f64>,
    /// The colors of lines: whether a line is one of `y_lines`, its place, and the color.
    line_colors: Vec<(bool, f64, String)>,
    /// The axes from 2 on that options of `addplot` name: whether it is a y axis, its number, and
    /// whether the option is a title with a text.
    other_axes: Vec<(bool, u8, bool)>,
    /// `xlabel()` with `tlabel()` for axis 0, and `ylabel()` for the y axes from 1 on; and the
    /// variables on these axes, whose formats the labels have; none if the first plot there
    /// computes its numbers.
    labels: BTreeMap<u8, AxisLabels>,
    axis_vars: BTreeMap<u8, Option<String>>,
    /// The numbers of `xscale(range())` for axis 0, and of `yscale(range())` for the y axes; and
    /// the arguments of `tscale(range())`, for [`time_range`], with whether they may hold dates.
    ranges: BTreeMap<u8, Vec<f64>>,
    t_ranges: Vec<(u8, String, bool)>,
    /// The switches of `xscale()` and the like, by the same axes; those of `tscale()` apart.
    scales: BTreeMap<(u8, bool), Switches>,
    /// For `graph matrix`, which has axes per variable: 0, or the variable that options are for.
    matrix: Option<u8>,
    /// Whether the x and the y axes of the panels are to have scales of their own.
    rescale: [bool; 2],
    legend: LegendOptions,
    by: Option<ByOptions>,
    name: Option<(String, bool)>,
    /// `saving(filename[, replace])`.
    saving: Option<(String, bool)>,
    /// Whether there was a `saving()`, even an empty one.
    saving_seen: bool,
    /// `ytitle(..., axis(#))` of an axis on the right.
    right_titles: BTreeMap<u8, Vec<String>>,
    /// `zlabel()` and `ztitle()` of a contour plot.
    /// The arguments of every `zlabel()`.
    z_labels: Vec<String>,
    z_title: Option<Vec<String>>,
    /// `xsize(#)` / `ysize(#)` in inches (used to preserve aspect ratio on SVG export).
    xsize: Option<f64>,
    ysize: Option<f64>,
    /// `addplot()` of a command that draws its own graph, and whether `below` was specified.
    /// The arguments of `plot()` and `addplot()`.
    add_plots: [Option<String>; 2],
    added: Option<PlotSpec>,
    below: bool,
    nodraw: bool,
    /// Of the command `addplot` only: whether `rescaling` or `norescaling` was given, and the
    /// display formats of the axes that are there.
    rescaling: Option<Option<bool>>,
    axis_formats: BTreeMap<u8, String>,
    ignored: Vec<String>,
}

/// The labels that a graph command asks for on an axis.
#[derive(Debug, Default)]
struct AxisLabels {
    /// The last list of `xlabel()` or `ylabel()` and those that `add` put behind it, and the same of
    /// `tlabel()`, which wins.
    lists: [Vec<String>; 2],
    /// Those that the command gives the axis itself, whose texts numbers of the lists have too.
    own: Vec<AxisTick>,
    format: Option<String>,
    /// `valuelabel` or `novaluelabel`.
    has_names: Option<bool>,
    is_hidden: bool,
}

impl AxisLabels {
    /// Whether the list in `arg` counts. Not yet done: `minmax`, like `#1` and `#0`, the ends of
    /// the data. A list that starts with one of these leaves the labels of any graph.
    fn take(&mut self, arg: &str, is_time: bool) -> Result<bool, SessionError> {
        let (list, options) = split_options(arg);
        let (mut is_more, mut has_names, mut is_shown) = (false, None, None);
        for opt in parse_options(options)? {
            let n = opt.name.as_str();
            match opt.arg {
                Some(format) if opt_is(n, "format", 3) => {
                    // Black-box Stata 19.5: numbers ignore a format for texts.
                    let format = match strip_enclosing_quotes(format.trim()) {
                        "" => continue,
                        format => format,
                    };
                    let width = (format.strip_prefix('%')).and_then(|text| text.strip_suffix('s'));
                    let width = width.map(|text| text.trim_start_matches(['-', '~']).parse());
                    let format = match width {
                        Some(Ok(1..=2045_u16)) => "%9.0g",
                        Some(_) => "",
                        None => format,
                    };
                    crate::runtime::expr_ext::format_display(StataNum::Finite(0.0), format)
                        .ok_or_else(|| SessionError::syntax(format!("invalid format {format}")))?;
                    self.format = Some(format.to_string());
                }
                None if n == "add" => is_more = true,
                None if is_switch(n, "val.uelabels") => {
                    has_names = Some(has_names == Some(true) || !n.starts_with("no"));
                }
                None if is_switch(n, "lab.els") => {
                    is_shown = Some(is_shown == Some(true) || !n.starts_with("no"));
                }
                // `xlabel(0, 5, 10)`
                None if n.starts_with(|c: char| c.is_ascii_digit()) => {
                    return Err(SessionError::option_not_allowed(n));
                }
                _ => {}
            }
        }
        self.has_names = has_names.or(self.has_names);
        self.is_hidden = is_shown.map_or(self.is_hidden, |is_shown: bool| !is_shown);
        let mut list = list.trim().to_string();
        // Black-box Stata 19.5: after a list, `""` and `.` are none, also with `by()`.
        let is_bare = |list: &str| list == "." || list.starts_with("\"\"");
        let is_list = |old: &String| !is_bare(old) && !old.starts_with('#');
        if is_bare(&list) && !is_more && self.lists.iter().flatten().any(is_list) {
            list = "none".to_string();
        }
        if let Some(count) = list.strip_prefix('#') {
            let count = count.trim_start();
            let number = count.split_whitespace().next().unwrap_or("");
            list = match number.parse::<i64>() {
                Ok(..2) => "minmax".to_string(),
                Ok(_) => format!("#{count}"),
                Err(_) => {
                    return Err(SessionError::syntax(format!("axis labels {list} invalid")));
                }
            };
        }
        let words = crate::commands::split_tokens(&list, true).0;
        let first = words.first().map(|word| unquote_stata_string(word));
        let is_read = !matches!(first, Some(Ok(word)) if word == "minmax");
        if !list.is_empty() {
            let lists = &mut self.lists[usize::from(is_time)];
            if !is_more {
                lists.clear();
            } else if lists.is_empty() && is_read {
                lists.push("#".to_string());
            }
            lists.extend(Some(list).filter(|_| is_read));
        }
        Ok(is_read)
    }

    /// The labels, and how [`labelled_axis`] draws them if that is not as in any graph.
    /// Black-box Stata 19.5: a text stands for the number before it, `none` is no label, and `#5`
    /// are round ones. A list may start with one of these or with a range, which takes the place
    /// of the one before, also after `add`; `.` leaves it. Labels have the display format of the
    /// variable on the axis.
    fn read(
        &self,
        session: &StataSession,
        var: Option<&StataVariable>,
        of_var: &str,
    ) -> Result<(Vec<AxisTick>, serde_json::Value), SessionError> {
        // `tlabel()` wins, but if all have `add`, they go behind `xlabel()`.
        let [others, times] = &self.lists;
        let is_behind = !others.is_empty() && times.first().is_none_or(|list| list == "#");
        let others = others.iter().filter(|_| is_behind).map(|list| (list, ""));
        let times = times.iter().skip(usize::from(is_behind));
        let lists: Vec<_> = others.chain(times.map(|list| (list, of_var))).collect();
        let text_of = |tick: &AxisTick| (tick.value.to_string(), tick.label.clone());
        // The dates of `marginsplot` are no names: `format()` counts for them.
        let is_name = |tick: &&AxisTick| {
            let shown =
                crate::runtime::expr_ext::format_display(StataNum::Finite(tick.value), of_var);
            self.has_names != Some(false)
                && (self.format.is_none() || shown.is_none_or(|text| text.trim() != tick.label))
        };
        let own = self.own.iter().filter(is_name);
        let mut names: BTreeMap<String, String> = own.map(text_of).collect();
        if let Some(var) = var.filter(|_| self.has_names == Some(true)) {
            let texts = value_label_map(session, &var.name).into_iter().flatten();
            names.extend(texts.map(|(code, text)| (code.to_string(), text.clone())));
        }
        let is_usual = names.len() == self.own.len() && self.format.is_none() && !self.is_hidden;
        if lists.is_empty() && is_usual {
            return Ok((self.own.clone(), json!(null)));
        }
        let invalid = |list: &str| SessionError::syntax(format!("axis labels {list} invalid"));
        let format = self.format.as_deref().unwrap_or(of_var);
        let put = |ticks: &mut Vec<AxisTick>, value: f64| {
            let shown = crate::runtime::expr_ext::format_display(StataNum::Finite(value), format);
            let name = names.get(&value.to_string()).cloned();
            let label = name.or_else(|| Some(shown?.trim().to_string()));
            let label = label.ok_or_else(|| invalid(format))?;
            ticks.retain(|tick| tick.value != value);
            ticks.push(AxisTick { value, label });
            Ok::<_, SessionError>(())
        };
        let has_lists = !lists.is_empty();
        let is_new = lists.first().is_some_and(|(list, _)| *list != "#");
        let mut ticks = Vec::new();
        for tick in self.own.iter().filter(|_| !is_new) {
            put(&mut ticks, tick.value)?;
        }
        // The number of round labels, `null` for the usual one, or these labels.
        let mut count = json!((is_new || !ticks.is_empty()).then_some(0));
        let mut round = Vec::new();
        for (list, dates) in lists {
            // Black-box Stata 19.5: `15/3/2005` is a date at the ends of a range, but not alone.
            let read = |numbers: &str| {
                let mut numbers = numbers.to_string();
                if !dates.is_empty() {
                    let around = [(" (", "("), ("( ", "("), (" )", ")"), (") ", ")")];
                    for (blank, none) in around {
                        numbers = numbers.replace(blank, none);
                    }
                    let mut words = numbers.split_whitespace();
                    let is_alone = words.any(|word| word.contains('/') && !word.contains('('));
                    let read = time_numbers(&numbers, dates).filter(|_| !is_alone);
                    numbers = read.ok_or_else(|| invalid(list))?;
                }
                Ok::<_, SessionError>(year_periods(&numbers, of_var, dates.is_empty()))
            };
            // Numbers, whether the list starts with them, and the text of the last one.
            let mut groups: Vec<(String, bool, Option<String>)> = Vec::new();
            let (mut numbers, mut is_first, mut has_text) = (String::new(), true, false);
            for word in crate::commands::split_tokens(list, true).0 {
                let text = unquote_stata_string(&word)?;
                let is_quoted = text != word;
                // Only the first word is `none` or the like.
                let number = text.strip_prefix('#').filter(|_| !is_quoted);
                let is_none = text == "none";
                if (is_none || number.is_some() || text == ".") && is_first && numbers.is_empty() {
                    is_first = false;
                    if is_none || number.is_some_and(|n| !n.is_empty()) {
                        round.clear();
                        count = json!(number.map_or(Some(0), |n| n.parse::<usize>().ok()));
                    }
                    continue;
                }
                // The numbers of `0(10)40` at the start have no text.
                let first = (is_quoted && is_first)
                    .then(|| read(&numbers))
                    .transpose()?;
                if first_range(&first.unwrap_or_default()).is_some_and(|(_, rest)| is_blank(rest)) {
                    groups.push((std::mem::take(&mut numbers), true, None));
                    is_first = false;
                }
                // Where numbers are due, quotes count for nothing, and `""` ends the list.
                if is_quoted && !numbers.is_empty() {
                    groups.push((std::mem::take(&mut numbers), is_first, Some(text)));
                    (is_first, has_text) = (false, true);
                } else if text.is_empty() && !has_text {
                    break;
                } else {
                    let text = Some(text.replace(',', " ")).filter(|text| !is_blank(text));
                    numbers += &(text.ok_or_else(|| invalid(list))? + " ");
                    is_first &= !is_quoted;
                }
            }
            groups.push((numbers, is_first, None));
            let expand = |numbers: &str| {
                let values = crate::runtime::control_flow::expand_numlist(numbers);
                values.map_err(|_| invalid(list))
            };
            for (numbers, is_first, text) in groups {
                let numbers = read(&numbers)?;
                let range = first_range(&numbers).filter(|_| is_first);
                let rest = range.as_ref().map_or(numbers.as_str(), |(_, rest)| rest);
                if let Some((range, _)) = &range {
                    (count, round) = (json!(0), Vec::new());
                    for value in expand(range)? {
                        put(&mut round, value)?;
                    }
                }
                for value in expand(rest)? {
                    put(&mut ticks, value)?;
                }
                if let Some(mut text) = text {
                    // `"a" "b"` are two lines, and `"a"` alone keeps its quotes.
                    if text.trim_start().starts_with(['"', '`']) {
                        let lines = text_lines(Some(&text))?;
                        if lines.len() > 1 {
                            text = lines.join(" ");
                        }
                    }
                    let last = ticks.last_mut().ok_or_else(|| invalid(list))?;
                    if !text.is_empty() {
                        last.label = text;
                    }
                }
            }
        }
        round.retain(|tick| ticks.iter().all(|other| other.value != tick.value));
        let of_range: Vec<f64> = round.iter().map(|tick| tick.value).collect();
        ticks.extend(round);
        if self.is_hidden {
            ticks.iter_mut().for_each(|tick| tick.label.clear());
        }
        ticks.sort_by(|a, b| a.value.total_cmp(&b.value));
        let format = (self.format.as_deref()).or_else(|| has_lists.then_some(of_var));
        let rule = json!({
            "count": count, "format": format, "hidden": self.is_hidden, "names": names,
            "round": of_range,
        });
        Ok((ticks, rule))
    }
}

#[derive(Debug, Default, PartialEq)]
struct LegendOptions {
    off: bool,
    on: bool,
    /// 1-based keys of `order()`.
    order: Option<Vec<usize>>,
    /// The texts in `order()`: they win over those of `label()`, and the next `order()` drops
    /// them (black-box Stata 19.5).
    order_texts: BTreeMap<usize, String>,
    /// 1-based key -> label (`label(# "text")`).
    labels: BTreeMap<usize, String>,
    position: Option<i64>,
    rows: Option<u32>,
    cols: Option<u32>,
}

#[derive(Debug, Default, Clone)]
struct ByOptions {
    /// The variables of the last `by()` with any, and the lists of all.
    vars: Vec<String>,
    lists: Vec<String>,
    has_options: bool,
    total: bool,
    missing: bool,
}

/// Refuse `by()` with an argument for a graph without panels.
fn refuse_by(opt: &ParsedOption) -> Result<(), SessionError> {
    if opt.name == "by" && opt.is_given() {
        return Err(SessionError::runtime(191, "option by() not allowed"));
    }
    Ok(())
}

impl ByOptions {
    /// Black-box Stata 19.5: `by(, options)` needs the variables of another `by()`, and every
    /// `by()` holds nothing but names of variables.
    fn check(&self, session: &StataSession) -> Result<(), SessionError> {
        for list in &self.lists {
            let is_other = |word: &str| {
                matches!(word, "if" | "in" | "using") || word.contains(['=', '[', '.'])
            };
            let names: Vec<_> = (list.split_whitespace())
                .take_while(|w| !is_other(w))
                .collect();
            if !names.is_empty() {
                resolve_varlist(session.dataset(), &names.join(" "), false)?;
            }
            if names.len() < list.split_whitespace().count() {
                return Err(SessionError::runtime(101, "by(): varlist expected"));
            }
        }
        let rc = if self.has_options { 100 } else { 198 };
        let has_vars = (!self.vars.is_empty()).then_some(());
        has_vars.ok_or_else(|| SessionError::runtime(rc, "by(): varlist required"))
    }
}

/// Graph options that only change styling, accepted and ignored.
const COSMETIC_GRAPH_OPTIONS: &str = "\
    sch.eme bgc.olor graphr.egion plotr.egion xtic.ks ytic.ks \
    xml.abels yml.abels xmt.icks ymt.icks ttic.ks tmt.icks \
    tml.abels tin capt.ion aspect.ratio xsiz.e ysiz.e fxsiz.e fysiz.e play pcyc.le scale \
    text ttext t1.title t2.title b.1title b2.title l.1title l2.title r.1title r2.title \
    zsc.ale ztic.ks zmt.icks zml.abels cleg.end pleg.end";

/// `name(gname[, replace])` / `saving(filename[, replace])`: the word and its `replace` flag.
fn parse_target_arg(what: &str, arg: Option<&str>) -> Result<(String, bool), SessionError> {
    let (main, sub) = split_options(arg.unwrap_or(""));
    let main = main.trim();
    let word = if main.starts_with('"') || main.starts_with("`\"") {
        unquote_stata_string(main)?
    } else {
        main.to_string()
    };
    if word.is_empty() {
        return Err(SessionError::syntax(format!("{what}() requires a name")));
    }
    let mut replace = false;
    for o in parse_options(sub)? {
        match o.name.as_str() {
            "replace" => replace = true,
            "asis" | "live" => {}
            other => {
                return Err(SessionError::runtime(
                    198,
                    format!("{what}(): option {other} not allowed"),
                ));
            }
        }
    }
    Ok((word, replace))
}

/// The `axis(#)` of a `ytitle()`-style argument.
fn axis_of(arg: Option<&str>) -> Result<u8, SessionError> {
    let (_, sub) = split_options(arg.unwrap_or(""));
    axis_in(&parse_options(sub)?)
}

/// The `axis(#)` among `options`. Black-box Stata 19.5: anything but one whole number is axis 1,
/// also `axis(2 1)`; a number that no axis can have, `axis` alone and `axis()` twice are r(198).
fn axis_in(options: &[ParsedOption]) -> Result<u8, SessionError> {
    let mut axes = options.iter().filter(|o| opt_is(&o.name, "axis", 2));
    let number = axes.next().map_or(Some(1), |o| {
        Some(o.arg.as_deref()?.trim().parse::<i64>().unwrap_or(1))
    });
    let number = number.unwrap_or(0);
    let axis = u8::try_from(number)
        .ok()
        .filter(|axis| (1..=9).contains(axis));
    (axis.filter(|_| axes.next().is_none()))
        .ok_or_else(|| SessionError::syntax("option axis() invalid"))
}

/// The words of a `range()`, without the quotes around them. Black-box Stata 19.5: quotes within a
/// word are r(121).
fn range_words(list: &str) -> Result<Vec<String>, SessionError> {
    let words = crate::commands::split_tokens(list, false).0;
    let words = words.iter().map(|word| unquote_stata_string(word).ok());
    let words: Option<Vec<String>> = words
        .map(|word| word.filter(|word| !word.contains('"')))
        .collect();
    words.ok_or_else(|| SessionError::runtime(121, "option range() invalid"))
}

/// The numbers of `yscale(range(list))`. Black-box Stata 19.5: at most 100, in which commas count
/// for nothing and missing values only for the limit.
fn range_numbers(list: &str) -> Result<Vec<f64>, SessionError> {
    let list = range_words(list)?.join(" ").replace(',', " ");
    let mut numbers = Vec::new();
    visit_numlist(&list, 100, &mut |item| {
        if let NumlistItem::Num(number) = item {
            numbers.push(number);
        }
        Ok(())
    })?;
    Ok(numbers)
}

/// Take the switch `name`, or its opposite with `no`, after those in `seen`; `None` if it may not
/// stand there. Black-box Stata 19.5: at most two of such a pair, and only one without `no`.
fn take_switch<'a>(seen: &mut Vec<(&'a str, bool)>, name: &'a str, is_on: bool) -> Option<()> {
    let count = seen.iter().filter(|of| of.0 == name).count();
    if count > 1 || is_on && seen.contains(&(name, true)) {
        return None;
    }
    seen.push((name, is_on));
    Some(())
}

/// Whether `word` is a missing value: `.` or `.a` to `.z`.
fn is_missing_word(word: &str) -> bool {
    matches!(word.as_bytes(), [b'.'] | [b'.', b'a'..=b'z'])
}

/// The options of a graph command. Black-box Stata 19.5: their names are lower case, else `r(198)`.
fn graph_options(text: &str) -> Result<Vec<ParsedOption>, SessionError> {
    let options = parse_options(text)?;
    match options.iter().find(|opt| opt.raw_name != opt.name) {
        Some(opt) => Err(SessionError::option_not_allowed(&opt.raw_name)),
        None => Ok(options),
    }
}

impl GraphOptions {
    fn target(&self) -> GraphTarget {
        GraphTarget {
            name: self.name.clone(),
            saving: self.saving.clone(),
            nodraw: self.nodraw,
        }
    }

    /// The lines of `note()` and, below them, those of `caption()`.
    fn texts_below(&self) -> Option<String> {
        let lines: Vec<&str> = [&self.note, &self.caption]
            .into_iter()
            .flatten()
            .flatten()
            .map(String::as_str)
            .collect();
        (!lines.is_empty()).then(|| lines.join("\n"))
    }

    /// Consume `opt` when it is a graph-level option (`Ok(false)` otherwise).
    fn take(&mut self, opt: &ParsedOption, allow_by: bool) -> Result<bool, SessionError> {
        let n = opt.name.as_str();
        let arg = opt.arg.as_deref();
        if arg.is_none() {
            // Black-box Stata 19.5: only these need no parentheses, and `no` may precede them.
            self.nodraw |= n == "nodraw";
            if let (Some(None), "rescaling" | "norescaling") = (self.rescaling, &*opt.raw_name) {
                self.rescaling = Some(Some(n == "rescaling"));
                return Ok(true);
            }
            return Ok(is_switch(n, "draw xoverhang.s yoverhang.s xcommon ycommon"));
        }
        if self.rescaling.is_some() {
            self.note_axis(n, arg.unwrap_or(""))?;
        }
        let invalid = || SessionError::syntax(format!("option {n}() invalid"));
        if opt_is(n, "title", 1) {
            self.title = title_lines(arg)?.or(self.title.take());
        } else if opt_is(n, "subtitle", 3) || n == "s" {
            self.subtitle = title_lines(arg)?.or(self.subtitle.take());
        } else if n == "note" {
            self.note = title_lines(arg)?.or(self.note.take());
        } else if opt_is(n, "caption", 3) {
            self.caption = title_lines(arg)?.or(self.caption.take());
        } else if opt_is(n, "xtitle", 2) || opt_is(n, "ttitle", 2) {
            if axis_of(arg)? != 1 && self.rescaling.is_some() {
                return Ok(true);
            }
            let title = match n.starts_with('x') {
                true => &mut self.x_title,
                false => &mut self.t_title,
            };
            *title = title_lines(arg)?.or(title.take());
        } else if opt_is(n, "ytitle", 2) {
            match axis_of(arg)? {
                1 => self.y_title = title_lines(arg)?.or(self.y_title.take()),
                axis => (self.right_titles).extend(title_lines(arg)?.map(|lines| (axis, lines))),
            }
        } else if is_in("xl.abels yl.abels tl.abels", n) {
            let Some(axis) = self.axis_key(n, axis_of(arg)?) else {
                return Ok(true);
            };
            let labels = self.labels.entry(axis).or_default();
            if !labels.take(arg.unwrap_or(""), n.starts_with('t'))? {
                self.ignored.push(n.to_string());
            }
        } else if opt_is(n, "zlabels", 2) {
            self.z_labels.extend(arg.map(str::to_string));
        } else if opt_is(n, "ztitle", 2) {
            self.z_title = title_lines(arg)?.or(self.z_title.take());
        } else if opt_is(n, "saving", 3) {
            if std::mem::replace(&mut self.saving_seen, true) {
                return Err(SessionError::runtime(
                    198,
                    "option saving() specified more than once",
                ));
            }
            // Black-box Stata 19.5: `saving()` saves nothing, but `saving( )` does.
            if opt.raw_arg.as_deref() != Some("") {
                self.saving = Some(parse_saving_spec(arg.unwrap_or(""), true, true)?);
            }
        } else if is_in("xsc.ale ysc.ale tsc.ale", n) {
            self.take_scale(n, arg.unwrap_or(""))?;
        } else if opt_is(n, "xlines", 3) {
            axis_of(arg)?;
            self.take_lines(
                false,
                numlist_arg(arg).map_err(|_| invalid())?,
                arg.unwrap_or(""),
            )?;
        } else if opt_is(n, "tlines", 3) {
            axis_of(arg)?;
            self.t_lines.extend(arg.map(str::to_string));
        } else if opt_is(n, "ylines", 3) {
            axis_of(arg)?;
            self.take_lines(
                true,
                numlist_arg(arg).map_err(|_| invalid())?,
                arg.unwrap_or(""),
            )?;
        } else if opt_is(n, "legend", 3) {
            parse_legend(arg.unwrap_or(""), &mut self.legend, false)?;
        } else if n == "name" {
            let Some(raw_name) = arg else {
                return Err(SessionError::runtime(198, "option name() invalid"));
            };
            if self.name.is_some() {
                return Err(SessionError::runtime(
                    198,
                    "option name() specified more than once",
                ));
            }
            self.name = Some(parse_name_spec(raw_name)?);
        } else if opt_is(n, "xsize", 4) {
            if let Some(v) = arg
                .map(str::trim)
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
            {
                self.xsize = Some(v);
            }
        } else if opt_is(n, "ysize", 4) {
            if let Some(v) = arg
                .map(str::trim)
                .and_then(|s| s.parse::<f64>().ok())
                .filter(|v| v.is_finite() && *v > 0.0)
            {
                self.ysize = Some(v);
            }
        } else if allow_by && n == "by" {
            self.merge_by(arg.unwrap_or(""))?;
        } else if is_in(COSMETIC_GRAPH_OPTIONS, n) {
            self.ignored.push(opt.name.clone());
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    /// The key in the maps of axis number `axis` of option `n`; none for the second x axis, which is
    /// not drawn.
    fn axis_key(&self, n: &str, axis: u8) -> Option<u8> {
        let axis = self.matrix.filter(|only| *only > 0).unwrap_or(axis);
        match (n.starts_with('y'), self.matrix) {
            (true, _) => Some(axis),
            (false, Some(_)) => Some(matrix::X_AXES + axis),
            (false, None) => (axis == 1).then_some(0),
        }
    }

    /// Take `xscale()`, `yscale()` or `tscale()` (`n`). Black-box Stata 19.5: every `range()` adds to
    /// those before it, and a switch counts until another one of these options changes it. In a
    /// `tscale()`, only the first `range()` may hold dates. The look of the axis is ignored.
    fn take_scale(&mut self, n: &str, arg: &str) -> Result<(), SessionError> {
        let (arg, rest) = split_options(arg);
        if !is_blank(rest) {
            return Err(SessionError::syntax(format!("option {n}() invalid")));
        }
        let options = graph_options(arg)?;
        let key = self.axis_key(n, axis_in(&options)?);
        let mut scale = Switches::default();
        let (mut is_first, mut has_looks, mut seen) = (true, false, Vec::new());
        for opt in &options {
            let name = opt.name.as_str();
            let refused = || SessionError::option_not_allowed(name);
            match (opt.arg.as_deref(), key) {
                (Some(list), key) if opt_is(name, "range", 1) => {
                    if let Some(key) = key.filter(|_| !n.starts_with('t')) {
                        let numbers = range_numbers(list)?;
                        self.ranges.entry(key).or_default().extend(numbers);
                    } else if let Some(key) = key {
                        self.t_ranges.push((key, list.to_string(), is_first));
                        is_first = false;
                    }
                }
                (Some(_), _) if opt_is(name, "axis", 2) => {}
                (Some(_), _) => {
                    let looks = "titleg.ap outerg.ap lst.yle lc.olor lp.attern lw.idth";
                    let look = looks.split(' ').find(|look| is_in(look, name));
                    take_switch(&mut seen, look.ok_or_else(refused)?, true).ok_or_else(refused)?;
                    has_looks = true;
                }
                (None, _) => {
                    let names = "log rev.erse off on alt li.ne ex.tend fex.tend fill";
                    let switch = |name: &str| names.split(' ').find(|switch| is_in(switch, name));
                    let no = || name.strip_prefix("no").and_then(switch);
                    let (found, is_on) = (switch(name).map(|found| (found, true)))
                        .or_else(|| no().map(|found| (found, false)))
                        .ok_or_else(refused)?;
                    // Not all of them can be repeated, also with and without `no`.
                    let is_seen = seen.iter().any(|(name, _)| *name == found);
                    if matches!(found, "alt" | "off" | "on") && is_seen
                        || found == "log" && seen.contains(&(found, !is_on))
                    {
                        return Err(refused());
                    }
                    take_switch(&mut seen, found, is_on).ok_or_else(refused)?;
                    match found {
                        "log" => scale.log = Some(is_on),
                        "rev.erse" => scale.reverse = Some(seen.contains(&(found, true))),
                        "off" | "on" if is_on => scale.off = Some(seen.contains(&("off", true))),
                        "off" | "on" => {}
                        _ => has_looks = true,
                    }
                }
            }
        }
        if let Some(key) = key {
            let old = self.scales.entry((key, n.starts_with('t'))).or_default();
            *old = scale.or(*old);
        }
        if has_looks && !self.ignored.iter().any(|name| name == n) {
            self.ignored.push(n.to_string());
        }
        Ok(())
    }

    /// Take the lines of `xline(arg)` or `yline(arg)`, with their color.
    fn take_lines(&mut self, is_y: bool, at: Vec<f64>, arg: &str) -> Result<(), SessionError> {
        if let Some(color) = colors::line_color(arg)? {
            let lines = at.iter().map(|&at| (is_y, at, color.clone()));
            self.line_colors.extend(lines);
        }
        let lines = [&mut self.x_lines, &mut self.y_lines];
        lines[usize::from(is_y)].extend(at);
        Ok(())
    }

    /// Note the axis from 2 on that an option of `addplot` names.
    fn note_axis(&mut self, n: &str, arg: &str) -> Result<(), SessionError> {
        let is_title = is_in("xt.itle yt.itle tt.itle", n);
        let is_scale = is_in("xsc.ale ysc.ale tsc.ale", n);
        let others = "xl.abels yl.abels tl.abels xli.nes yli.nes tli.nes xtic.ks ytic.ks ttic.ks \
            xmt.icks ymt.icks tmt.icks xml.abels yml.abels tml.abels";
        if !is_title && !is_scale && !is_in(others, n) {
            return Ok(());
        }
        let (main, sub) = split_options(arg);
        let axis = axis_in(&parse_options(if is_scale { main } else { sub })?)?;
        if axis > 1 {
            let title =
                title_lines(Some(arg))?.filter(|t| t.iter().any(|line| !line.trim().is_empty()));
            let has_text = is_title && title.is_some();
            self.other_axes.push((n.starts_with('y'), axis, has_text));
        }
        Ok(())
    }

    /// Take `addplot()`, or `plot()` for plots before those; twice, or shorter, it is r(198).
    fn take_addplot(&mut self, opt: &ParsedOption) -> Result<bool, SessionError> {
        let slot = usize::from(opt.name != "plot");
        if slot == 1 && !opt_is(&opt.name, "addplot", 4) {
            return Ok(false);
        }
        let is_short = slot == 1 && opt.name != "addplot";
        if is_short || self.add_plots[slot].is_some() || opt.arg.is_none() {
            return Err(SessionError::option_not_allowed(&opt.name));
        }
        self.add_plots[slot] = opt.arg.clone();
        Ok(true)
    }

    /// Black-box Stata 19.5: `by()` alone is no `by()`, and its graphs ignore `nolabels`.
    fn settle_by(&mut self, session: &StataSession) -> Result<(), SessionError> {
        self.by = (self.by.take()).filter(|by| by.has_options || !by.vars.is_empty());
        self.settle_labels();
        self.by.as_ref().map_or(Ok(()), |by| by.check(session))
    }

    /// Black-box Stata 19.5: with `by()`, `nolabels` and `xlabel("")` change nothing.
    fn settle_labels(&mut self) {
        for labels in self.labels.values_mut().filter(|_| self.by.is_some()) {
            labels.is_hidden = false;
            for list in labels
                .lists
                .iter_mut()
                .filter_map(|lists| lists.first_mut())
            {
                if list.starts_with("\"\"") || list.starts_with("`\"\"'") || list == "." {
                    *list = "#".to_string();
                }
            }
        }
    }

    fn axis_var(&self, axis: u8) -> Option<&str> {
        self.axis_vars.get(&axis)?.as_deref()
    }

    fn has_added(&self) -> bool {
        self.add_plots.iter().any(Option::is_some)
    }

    /// Take the options in `text`, which are all for the graph.
    fn take_all(&mut self, text: &str) -> Result<(), SessionError> {
        for opt in graph_options(text)? {
            if !self.take_below(&opt)? && !self.take(&opt, true)? {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
        Ok(())
    }

    /// Take `below`; twice, with an argument, or abbreviated/uppercased (`bel`/`belo`/`BELOW`),
    /// it is r(198). Black-box Stata 19.5: `below` may appear at most once across all plot and
    /// graph options, reversing the drawing order of all plots while keeping palette slots and
    /// legend key order.
    fn take_below(&mut self, opt: &ParsedOption) -> Result<bool, SessionError> {
        if !opt_is(&opt.name, "below", 3) {
            return Ok(false);
        }
        if opt.raw_name != "below" || self.below || opt.arg.is_some() {
            return Err(SessionError::option_not_allowed(&opt.raw_name));
        }
        self.below = true;
        Ok(true)
    }

    /// Draw the plots of `addplot()` from palette slot `slot` on, unless that is done. A command
    /// that changes the data or `r()` calls this first: a wrong plot leaves both as they were.
    /// Black-box Stata 19.5: the options in `addplot()` apply on top of those of the command.
    fn draw_added(&mut self, session: &StataSession, slot: usize) -> Result<(), SessionError> {
        if self.has_added() {
            let plots = std::mem::take(&mut self.add_plots).map(Option::unwrap_or_default);
            let plots = plots.join(" || ");
            // Without the columns of lags, a lag in `addplot()` is r(111).
            let (plots, _) = read_twoway(session, &plots)?;
            let is_command = self.rescaling.is_some();
            for axis in if is_command { 2..2 } else { 0..2 } {
                self.axis_vars.entry(axis).or_default();
            }
            let plots = parse_twoway_plots(session, plots, self)?;
            if is_command {
                self.axis_vars.extend([(0, None), (1, None)]);
            }
            let rows = RowGroups::from_single((0..session.dataset().n_obs()).collect());
            let view = TwowayView::new(session, &plots, &rows, None, None)?.0;
            self.added = Some(build_twoway_plots(session, &[view], "", self, slot)?);
        }
        if self.added.is_some() && self.by.is_some() {
            return Err(not_yet("graph", "by() addplot()"));
        }
        Ok(())
    }

    /// Note `rescale`, `xrescale` and `yrescale` among the options of `by()`, in which `r(1)` is
    /// `rows(1)`.
    fn take_rescale(&mut self, opt: &ParsedOption) {
        if opt.arg.is_some() {
            return;
        }
        self.rescale[0] |= is_in("r.escale xr.escale", &opt.name);
        self.rescale[1] |= is_in("r.escale yr.escale", &opt.name);
    }

    fn merge_by(&mut self, arg: &str) -> Result<(), SessionError> {
        refuse_post_option_qualifiers(arg, 101)?;
        let (vars, sub) = split_options_relocated(arg)?;
        let mut by = self.by.take().unwrap_or_default();
        by.lists.push(vars.to_string());
        let vars: Vec<String> = vars.split_whitespace().map(str::to_string).collect();
        if !vars.is_empty() {
            by.vars = vars;
        }
        by.has_options |= !sub.trim().is_empty();
        // Black-box Stata 19.5: these are all sub-options that there are.
        for opt in graph_options(&sub)? {
            let n = opt.name.as_str();
            let is_style = match &opt.arg {
                None if is_switch(n, "tot.al") => {
                    by.total = !n.starts_with("no");
                    continue;
                }
                None if is_switch(n, "miss.ing") => {
                    by.missing = !n.starts_with("no");
                    continue;
                }
                None => {
                    self.take_rescale(&opt);
                    is_switch(n, BY_FLAGS)
                }
                Some(arg) if opt_is(n, "legend", 3) => {
                    parse_legend(arg, &mut self.legend, true).map(|()| true)?
                }
                // `by(g, title(...))` sets the graph's own title.
                Some(_) => {
                    is_in("t.itle sub.title note cap.tion", n) && self.take(&opt, false)?
                        || is_in(BY_STYLES, n)
                }
            };
            if !is_style {
                return Err(SessionError::option_not_allowed(n));
            }
        }
        self.by = Some(by);
        Ok(())
    }
}

/// The clock hour of `legend(position(arg))`, `None` for the scheme's own place.
///
/// Black-box Stata 19.5: the whole text is an hour from `0` to `12`, or one of its words
/// abbreviates `center` (0), `top` (12), `bottom` (6), `left` (9) or `right` (3), the first of
/// these that is there. Any other text (`13`, `06`, `1.5`, `ne`, `Left`) is twelve o'clock. A
/// comma or a parenthesis is r(198).
fn clock_position(arg: &str) -> Result<Option<i64>, SessionError> {
    if arg.contains([',', '(']) || arg.trim_start().starts_with('=') {
        return Err(SessionError::syntax("legend(position()) invalid"));
    }
    let text = strip_enclosing_quotes(arg.trim()).trim();
    if text.is_empty() {
        return Ok(None);
    }
    let hour = (0..=12).find(|hour| text == hour.to_string());
    let place = [
        ("center", 0),
        ("top", 12),
        ("bottom", 6),
        ("left", 9),
        ("right", 3),
    ]
    .into_iter()
    .find(|(name, _)| text.split_whitespace().any(|word| opt_is(word, name, 1)))
    .map(|(_, hour)| hour);
    Ok(Some(hour.or(place).unwrap_or(12)))
}

/// Black-box Stata 19.5: in one `legend()`, `position` twice or without an argument is r(198), but
/// inside `by()` the first one with an argument counts.
fn parse_legend(arg: &str, legend: &mut LegendOptions, in_by: bool) -> Result<(), SessionError> {
    let mut is_placed = false;
    for opt in parse_options(arg)? {
        let n = opt.name.as_str();
        let a = opt.arg.as_deref().unwrap_or("");
        if n == "off" {
            legend.off = true;
            legend.on = false;
        } else if n == "on" {
            legend.on = true;
            legend.off = false;
        } else if opt_is(n, "order", 3) {
            let mut order = Vec::new();
            legend.order_texts.clear();
            let mut last: Option<usize> = None;
            for tok in split_quoted_tokens(a)? {
                if tok.starts_with('"') || tok.starts_with("`\"") {
                    if let Some(k) = last {
                        let text = unquote_stata_string(&tok)?;
                        legend
                            .order_texts
                            .entry(k)
                            .and_modify(|l| {
                                l.push(' ');
                                l.push_str(&text);
                            })
                            .or_insert(text);
                    }
                } else if let Ok(k) = tok.parse::<usize>() {
                    order.push(k);
                    last = Some(k);
                } else {
                    last = None;
                }
            }
            legend.order = Some(order);
        } else if opt_is(n, "label", 3) {
            let tokens = split_quoted_tokens(a)?;
            let key = tokens
                .first()
                .and_then(|t| t.parse::<usize>().ok())
                .ok_or_else(|| SessionError::syntax("legend(label()) requires a key number"))?;
            // Quotes inside a word are text: `label(1 "Share of "x" firms")`. An empty first word
            // leaves the label empty.
            let mut text: Vec<String> = tokens[1..]
                .iter()
                .map(|t| unquote_stata_string(t).unwrap_or_else(|_| t.clone()))
                .collect();
            if text.first().is_some_and(String::is_empty) {
                text.clear();
            }
            legend.labels.insert(key, text.join(" "));
        } else if opt_is(n, "position", 3) {
            if !in_by && (is_placed || opt.arg.is_none()) {
                return Err(SessionError::syntax("legend(position()) invalid"));
            }
            if !is_placed && opt.arg.is_some() {
                legend.position = clock_position(a)?;
                is_placed = true;
            }
        } else if opt_is(n, "rows", 3) || n == "r" {
            legend.rows = a.trim().parse::<u32>().ok();
        } else if opt_is(n, "cols", 3) || n == "c" {
            legend.cols = a.trim().parse::<u32>().ok();
        }
        // Every other legend suboption (ring, span, size, region, ...) only changes styling.
    }
    Ok(())
}

/// Resolve the legend of a graph whose entries (series in key order) carry `defaults`.
fn resolve_legend(opts: &LegendOptions, defaults: &[String]) -> (LegendSpec, Vec<usize>) {
    let labels: Vec<String> = defaults
        .iter()
        .enumerate()
        .map(|(i, d)| {
            opts.order_texts
                .get(&(i + 1))
                .or_else(|| opts.labels.get(&(i + 1)))
                .cloned()
                .unwrap_or_else(|| d.clone())
        })
        .collect();
    let order: Vec<usize> = match &opts.order {
        Some(keys) => keys
            .iter()
            .filter(|&&k| k >= 1 && k <= defaults.len())
            .map(|k| k - 1)
            .collect(),
        None => (0..defaults.len()).collect(),
    };
    // Black-box Stata 19.5: two plots have a legend, also if `order()` keeps one key.
    let show = !opts.off && !order.is_empty() && (opts.on || defaults.len() >= 2);
    let position = match opts.position {
        Some(5..=7) => LegendPosition::Bottom,
        Some(2..=4) => LegendPosition::Right,
        Some(8..=10) => LegendPosition::Left,
        Some(0) => LegendPosition::Inside,
        _ => LegendPosition::Top,
    };
    (
        LegendSpec {
            show,
            labels,
            position,
            rows: opts.rows,
            cols: opts.cols,
        },
        order,
    )
}

/// The palette slot of a plot that is added to `spec`. Black-box Stata 19.5: `pstyle()` does not
/// change it.
fn next_slot(spec: &PlotSpec) -> usize {
    let usual = spec.metadata.get(USUAL_SLOTS);
    let slot = |(i, layer): (usize, &PlotLayer)| {
        let usual = usual.and_then(|slots| slots.get(i.to_string())?.as_u64());
        usual.or(layer.palette_slot().map(u64::from))
    };
    let slots = spec.layers.iter().enumerate().filter_map(slot);
    slots.max().map_or(0, |slot| slot as usize + 1)
}

/// Add the plots of `addplot()` to the graph `spec` of a command and make its legend. Black-box
/// Stata 19.5: the plots are those of `twoway`, of every observation, and the titles stay those of
/// the command. In the legend the plots of the command (`labels`; by default those `shown`, or
/// none when `quiet`) come first, also when the others are drawn `below` them. With `below`,
/// added plots are drawn before the command's own plots in reverse order; commands built on a
/// single `twoway` (`histogram`, `kdensity`, `lowess`, `lpoly`) also reverse their own layers
/// (`reverse_own`), while `marginsplot` keeps its own layers in forward order.
fn finish_layers(
    session: &StataSession,
    spec: &mut PlotSpec,
    gopts: &mut GraphOptions,
    mut labels: Vec<String>,
    mut shown: Vec<usize>,
    quiet: bool,
    reverse_own: bool,
) -> Result<(), SessionError> {
    let own = spec.layers.len();
    let mut below = 0;
    gopts.draw_added(session, next_slot(spec))?;
    if let Some(added) = gopts.added.take() {
        if !spec.panels.is_empty() {
            return Err(not_yet("graph", "by() addplot()"));
        }
        below = added.layers.len() * usize::from(gopts.below);
        let first = labels.len() + 1;
        // `added.layers` is already in draw order (reversed when `gopts.below` is true), so
        // append logical legend-key labels in command order.
        if gopts.below {
            labels.extend(added.layers.iter().rev().map(marginsplot::layer_label));
        } else {
            labels.extend(added.layers.iter().map(marginsplot::layer_label));
        }
        shown.extend(first..=labels.len());
        // With `below`, the added layers are first.
        let own_layer = |i| {
            if below > 0 && reverse_own {
                own - 1 - i
            } else {
                i
            }
        };
        let own_layers = (0..own).map(|i| (false, own_layer(i), None));
        let mut order: Vec<_> = (0..added.layers.len()).map(|i| (true, i, None)).collect();
        order.splice(below..below, own_layers);
        addplot::merge_layers(spec, added, &order);
    } else if quiet {
        if !gopts.legend.off && !gopts.legend.on {
            spec.metadata.insert(LEGEND_OFF.into(), json!(false));
        }
        gopts.legend.off = gopts.legend.off || !gopts.legend.on;
    }
    if gopts.legend.order.is_none() {
        gopts.legend.order = Some(shown);
    }
    let (mut legend, mut order) = resolve_legend(&gopts.legend, &labels);
    if below > 0 {
        let pos = |k: usize| {
            if k < own {
                if reverse_own {
                    below + (own - 1 - k)
                } else {
                    below + k
                }
            } else {
                below - 1 - (k - own)
            }
        };
        let mut drawn_labels = vec![String::new(); legend.labels.len()];
        for (k, text) in legend.labels.into_iter().enumerate() {
            drawn_labels[pos(k)] = text;
        }
        legend.labels = drawn_labels;
        for key in &mut order {
            *key = pos(*key);
        }
    }
    spec.legend = legend;
    spec.metadata.insert("legend_order".into(), json!(order));
    spec.metadata
        .insert("series_count".into(), json!(labels.len()));
    Ok(())
}

/// Apply the shared options for titles, axis labels and reference lines to `spec`.
fn apply_graph_options(
    session: &StataSession,
    spec: &mut PlotSpec,
    opts: &GraphOptions,
    default_x: Option<String>,
    default_y: Option<String>,
) -> Result<(), SessionError> {
    let var = |axis: u8| axis_variable(session, opts.axis_var(axis));
    let format_of = |axis: u8| {
        (opts.axis_formats.get(&axis).cloned()).or_else(|| Some(var(axis)?.display_format.clone()))
    };
    let formats = (opts.axis_vars.keys()).filter_map(|&axis| Some((axis, format_of(axis)?)));
    (spec.metadata).extend(formats.map(|(axis, of)| (format!("format_{axis}"), json!(of))));
    for (&axis, labels) in &opts.labels {
        let format = format_of(axis).unwrap_or_else(|| "%9.0g".into());
        let (ticks, mut rule) = labels.read(session, var(axis), &format)?;
        match axis {
            _ if ticks.is_empty() => {}
            0 => spec.x_ticks = ticks,
            1 => spec.y_ticks = ticks,
            _ => rule["ticks"] = json!(ticks),
        }
        if !rule.is_null() {
            spec.metadata.insert(format!("labels_{axis}"), rule);
        }
    }
    if let Some(format) = axis_format(session, opts.axis_var(0)) {
        spec.metadata.insert("x_format".into(), json!(format));
    }
    let joined = |lines: &Vec<String>| (!lines.is_empty()).then(|| lines.join("\n"));
    spec.title = opts.title.as_ref().and_then(joined);
    spec.subtitle = opts.subtitle.as_ref().and_then(joined);
    spec.note = opts.texts_below();
    spec.x_title = match opts.t_title.as_ref().or(opts.x_title.as_ref()) {
        Some(lines) => joined(lines),
        None => default_x,
    };
    spec.y_title = match &opts.y_title {
        Some(lines) => joined(lines),
        None => default_y,
    };
    spec.x_lines = opts.x_lines.clone();
    let mut line_colors = opts.line_colors.clone();
    let format = format_of(0).unwrap_or_default();
    for list in &opts.t_lines {
        let lines = time_lines(list, &format)?;
        if let Some(color) = colors::line_color(list)? {
            line_colors.extend(lines.iter().map(|&at| (false, at, color.clone())));
        }
        spec.x_lines.extend(lines);
    }
    spec.y_lines = opts.y_lines.clone();
    if !line_colors.is_empty() {
        spec.metadata.insert(LINE_COLORS.into(), json!(line_colors));
        spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
    }
    let mut ranges = opts.ranges.clone();
    for (axis, list, may_hold_dates) in &opts.t_ranges {
        let format = format_of(*axis).filter(|_| *may_hold_dates);
        let numbers = time_range(list, &format.unwrap_or_default())?;
        ranges.entry(*axis).or_default().extend(numbers);
    }
    // Black-box Stata 19.5: panels with scales of their own ignore the range, except those of
    // `graph bar` and `graph box`.
    let is_kept = |axis: u8| spec.kind == PlotKind::Graph || !opts.rescale[usize::from(axis > 0)];
    ranges.retain(|axis, numbers| !numbers.is_empty() && is_kept(*axis));
    for (axis, numbers) in ranges {
        let key = format!("range_{axis}");
        spec.metadata.insert(key, json!(numbers));
    }
    // Black-box Stata 19.5: a `tscale()` wins over every `xscale()`, also over later ones.
    for ((axis, _), scale) in &opts.scales {
        scale.put(spec, *axis);
        if Scale::of(spec, *axis) != Scale::default() {
            spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
        }
    }
    if opts.legend.off {
        let is_off = spec.metadata.entry(LEGEND_OFF.to_string());
        is_off.or_insert(json!(true));
    }
    if opts.xsize.is_some() || opts.ysize.is_some() {
        let aspect = opts.xsize.unwrap_or(7.5) / opts.ysize.unwrap_or(4.5);
        spec.metadata.insert("aspect_ratio".into(), json!(aspect));
    }
    if !opts.ignored.is_empty() {
        spec.metadata
            .insert("ignored_options".into(), json!(opts.ignored.clone()));
    }
    Ok(())
}

// =============================================================================================
// Dataset helpers
// =============================================================================================

/// Numeric values of `name` (`None` = missing); `r(109)` for a string variable.
fn numeric_column(session: &StataSession, name: &str) -> Result<Vec<Option<f64>>, SessionError> {
    let var = session
        .dataset()
        .variable(name)
        .ok_or_else(|| SessionError::runtime(111, format!("variable {name} not found")))?;
    if var.storage_type().is_string() {
        return Err(SessionError::runtime(109, "type mismatch"));
    }
    fn numbers<T: PackedNum>(cells: &[T]) -> Vec<Option<f64>> {
        cells.iter().map(|x| x.to_stata_num().finite()).collect()
    }
    Ok(match var.data() {
        ColumnData::Byte(cells) => numbers(cells),
        ColumnData::Int(cells) => numbers(cells),
        ColumnData::Long(cells) => numbers(cells),
        ColumnData::Float(cells) => numbers(cells),
        ColumnData::Double(cells) => numbers(cells),
        texts @ (ColumnData::Str(_) | ColumnData::StrL(_)) => vec![None; texts.len()],
    })
}

/// Variable label of `name`, or the name itself.
fn var_label(session: &StataSession, name: &str) -> String {
    session
        .dataset()
        .variable(name)
        .and_then(|v| v.label.clone())
        .filter(|l| !l.trim().is_empty())
        .unwrap_or_else(|| name.to_string())
}

/// A grouping value (`by()`, `absorb()`).
#[derive(Debug, Clone, PartialEq)]
enum KeyAtom {
    Num(StataNum),
    Str(String),
}

impl KeyAtom {
    fn cmp_key(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Num(a), Self::Num(b)) => a.cmp_stata(*b),
            (Self::Str(a), Self::Str(b)) => a.cmp(b),
            (Self::Num(_), Self::Str(_)) => Ordering::Less,
            (Self::Str(_), Self::Num(_)) => Ordering::Greater,
        }
    }

    fn is_missing(&self) -> bool {
        match self {
            Self::Num(n) => n.is_missing(),
            Self::Str(s) => s.is_empty(),
        }
    }
}

fn cmp_keys(a: &[KeyAtom], b: &[KeyAtom]) -> Ordering {
    a.iter()
        .zip(b)
        .map(|(x, y)| x.cmp_key(y))
        .find(|o| *o != Ordering::Equal)
        .unwrap_or(Ordering::Equal)
}

fn key_atom(value: Option<StataValue>) -> KeyAtom {
    match value {
        Some(StataValue::Numeric(n)) => KeyAtom::Num(n),
        Some(StataValue::Str(s)) => KeyAtom::Str(s),
        Some(StataValue::StrBytes(b)) => KeyAtom::Str(String::from_utf8_lossy(&b).into_owned()),
        Some(StataValue::StrL(v)) => {
            KeyAtom::Str(String::from_utf8_lossy(v.as_bytes()).into_owned())
        }
        None => KeyAtom::Num(StataNum::Missing(crate::session::StataMissing::Dot)),
    }
}

fn key_column(session: &StataSession, name: &str) -> Result<Vec<KeyAtom>, SessionError> {
    let var = session
        .dataset()
        .variable(name)
        .ok_or_else(|| SessionError::runtime(111, format!("variable {name} not found")))?;
    let data = var.data();
    Ok((0..data.len()).map(|row| key_atom(data.get(row))).collect())
}

/// The value labels of `var`.
fn value_label_map<'a>(session: &'a StataSession, var: &str) -> Option<&'a BTreeMap<i32, String>> {
    let name = session.dataset().variable(var)?.value_label_name.as_ref()?;
    session.dataset().value_labels().get(name)
}

/// `(raw value text, value label)` of one grouping value of `var`.
fn atom_text(session: &StataSession, var: &str, atom: &KeyAtom) -> (String, Option<String>) {
    match atom {
        KeyAtom::Str(s) => (s.clone(), None),
        KeyAtom::Num(value) => {
            let variable = session.dataset().variable(var);
            let raw = variable
                .and_then(|x| crate::runtime::expr_ext::format_display(*value, &x.display_format))
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| fmt_plain(value.finite().unwrap_or(f64::NAN)));
            let code = match value {
                StataNum::Missing(tag) => Some(crate::LONG_MISSING_BASE + *tag as i32),
                StataNum::Finite(v) => {
                    (v.fract() == 0.0 && v.abs() < 2_147_483_648.0).then_some(*v as i32)
                }
            };
            // Black-box Stata 19.5: an empty label is none.
            let label = (value_label_map(session, var).zip(code))
                .and_then(|(map, code)| map.get(&code))
                .filter(|label| !label.is_empty())
                .cloned();
            (raw, label)
        }
    }
}

/// Facet / group label: the value label or the text, else `var = value`.
fn group_label(session: &StataSession, vars: &[String], key: &[KeyAtom]) -> (String, Vec<String>) {
    let mut parts = Vec::new();
    let mut raws = Vec::new();
    for (var, atom) in vars.iter().zip(key) {
        let (raw, label) = atom_text(session, var, atom);
        let is_text = matches!(atom, KeyAtom::Str(text) if !text.trim().is_empty());
        let label = label.or_else(|| is_text.then(|| raw.clone()));
        parts.push(label.unwrap_or_else(|| format!("{var} = {raw}")));
        raws.push(raw);
    }
    (parts.join(", "), raws)
}

/// A group key and its member rows.
type Group = (Vec<KeyAtom>, Vec<usize>);

/// Rows of each group of `vars` among the rows where `eligible` is true, groups in sorted order.
fn group_rows(
    session: &StataSession,
    vars: &[String],
    eligible: &[bool],
    keep_missing: bool,
) -> Result<Vec<Group>, SessionError> {
    let ds = session.dataset();
    let find = |name: &String| {
        ds.variable_index(name)
            .ok_or_else(|| SessionError::runtime(111, format!("variable {name} not found")))
    };
    let columns: Vec<usize> = vars.iter().map(find).collect::<Result<_, _>>()?;
    let rows: Vec<usize> = (0..eligible.len()).filter(|&r| eligible[r]).collect();
    let mut groups: Vec<Group> = ds
        .group_rows_sorted(&columns, &rows)
        .iter()
        .map(|members| {
            let atom = |&c: &usize| key_atom(ds.variables()[c].data().get(members[0]));
            (columns.iter().map(atom).collect(), members)
        })
        .filter(|(key, _): &(Vec<KeyAtom>, _)| keep_missing || !key.iter().any(KeyAtom::is_missing))
        .map(|(key, members)| (key, members.to_vec()))
        .collect();
    // Strings that differ only in invalid bytes show the same text: they are one group.
    groups.sort_by(|a, b| cmp_keys(&a.0, &b.0).then(a.1[0].cmp(&b.1[0])));
    let n_groups = groups.len();
    groups.dedup_by(|next, group| {
        let same = cmp_keys(&group.0, &next.0) == Ordering::Equal;
        if same {
            group.1.append(&mut next.1);
        }
        same
    });
    if groups.len() < n_groups {
        for (_, members) in &mut groups {
            members.sort_unstable();
        }
    }
    Ok(groups)
}

/// Facets of a `by()` graph: `(panel, rows)` restricted to `eligible`.
fn by_panels(
    session: &StataSession,
    by: &ByOptions,
    eligible: &[bool],
) -> Result<Vec<(PlotPanel, Vec<usize>)>, SessionError> {
    by_and_total_panels(session, by, eligible, eligible)
}

/// [`by_panels`] with the rows `in_total` in the panel of `total`, which is not there without any.
fn by_and_total_panels(
    session: &StataSession,
    by: &ByOptions,
    eligible: &[bool],
    in_total: &[bool],
) -> Result<Vec<(PlotPanel, Vec<usize>)>, SessionError> {
    let vars = resolve_varlist(session.dataset(), &by.vars.join(" "), false)?;
    let groups = group_rows(session, &vars, eligible, by.missing)?;
    let mut all: Vec<usize> = Vec::new();
    if by.total {
        let groups = group_rows(session, &vars, in_total, by.missing)?;
        all = groups.into_iter().flat_map(|(_, rows)| rows).collect();
        all.sort_unstable();
    }
    if groups.is_empty() && all.is_empty() {
        return Err(SessionError::runtime(198, "by(): no groups to plot"));
    }
    let mut panels: Vec<(PlotPanel, Vec<usize>)> = groups
        .iter()
        .enumerate()
        .map(|(i, (key, rows))| {
            let (label, by_values) = group_label(session, &vars, key);
            (
                PlotPanel {
                    id: format!("by-{}", i + 1),
                    label,
                    by_values,
                },
                rows.clone(),
            )
        })
        .collect();
    if !all.is_empty() {
        panels.push((
            PlotPanel {
                id: format!("by-{}", panels.len() + 1),
                label: "Total".to_string(),
                by_values: Vec::new(),
            },
            all,
        ));
    }
    Ok(panels)
}

// =============================================================================================
// Least squares
// =============================================================================================

/// OLS `y = intercept + slope * x` (centred sums); a constant x gives slope 0 and the mean.
fn ols_line(points: impl ExactSizeIterator<Item = (f64, f64)> + Clone) -> (f64, f64) {
    let n = points.len() as f64;
    if points.len() == 0 {
        return (0.0, 0.0);
    }
    let (mut mx, mut my) = (-0.0, -0.0);
    for (x, y) in points.clone() {
        mx += x;
        my += y;
    }
    let (mx, my) = (mx / n, my / n);
    let (mut sxx, mut sxy) = (0.0, 0.0);
    for (x, y) in points {
        sxx += (x - mx) * (x - mx);
        sxy += (x - mx) * (y - my);
    }
    let slope = if sxx > 0.0 { sxy / sxx } else { 0.0 };
    (slope, my - slope * mx)
}

/// Cross-medians `(median(x), median(y))` in equal-width x-bands (`twoway mband` / `mspline`).
///
/// Black-box Stata 19.5 missing-value rules:
/// - `effective_n` is the count of `if`/`in` rows in the current `by()` group minus each
///   all-missing row whose immediately preceding sample row is also all missing, where
///   "all missing" spans every variable of all overlaid plots sharing the same `if`/`in`.
/// - `x_bounds` spans all non-missing `x` values in the `if`/`in` sample (including rows where
///   `y` is missing), both for default bands and explicit `bands()`.
/// - Band cross-medians are computed from complete `(x, y)` pairs only.
fn compute_mband_medians(
    sample: &[(f64, f64)],
    x_bounds: Option<(f64, f64)>,
    effective_n: usize,
    bands: Option<usize>,
) -> Vec<(f64, f64)> {
    if sample.is_empty() {
        return Vec::new();
    }
    let median = |vals: &mut [f64]| -> f64 {
        vals.sort_by(f64::total_cmp);
        let m = vals.len();
        if m % 2 == 1 {
            vals[m / 2]
        } else {
            0.5 * (vals[m / 2 - 1] + vals[m / 2])
        }
    };
    let (xmin, xmax) = x_bounds.unwrap_or_else(|| {
        (
            sample.iter().map(|p| p.0).fold(f64::INFINITY, f64::min),
            sample.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max),
        )
    });
    if (xmax - xmin) <= 0.0 {
        let mut ys: Vec<f64> = sample.iter().map(|p| p.1).collect();
        return vec![(xmin, median(&mut ys))];
    }
    let k = bands
        .unwrap_or_else(|| {
            let n = effective_n.max(1) as f64;
            n.sqrt().min(10.0 * n.log10()).round().clamp(1.0, 200.0) as usize
        })
        .clamp(1, 200);
    let width = (xmax - xmin) / k as f64;
    let mut bx: Vec<Vec<f64>> = vec![Vec::new(); k];
    let mut by: Vec<Vec<f64>> = vec![Vec::new(); k];
    for &(x, y) in sample {
        let idx = (((x - xmin) / width).floor() as isize).clamp(0, k as isize - 1) as usize;
        bx[idx].push(x);
        by[idx].push(y);
    }
    let mut out = Vec::new();
    for i in 0..k {
        if !bx[i].is_empty() {
            out.push((median(&mut bx[i]), median(&mut by[i])));
        }
    }
    out
}

/// Evaluate a natural cubic spline through sorted `(x, y)` knots with `n_per_seg` steps per span.
fn natural_cubic_spline(knots: &[(f64, f64)], n_per_seg: usize) -> Vec<(f64, f64)> {
    if knots.len() <= 1 {
        return knots.to_vec();
    }
    // Deduplicate identical x coordinates by averaging y so every interval h_i > 0.
    let mut pts: Vec<(f64, f64)> = Vec::with_capacity(knots.len());
    let mut i = 0;
    while i < knots.len() {
        let x = knots[i].0;
        let mut sum_y = knots[i].1;
        let mut cnt = 1usize;
        while i + cnt < knots.len() && (knots[i + cnt].0 - x).abs() <= 1e-12 {
            sum_y += knots[i + cnt].1;
            cnt += 1;
        }
        pts.push((x, sum_y / cnt as f64));
        i += cnt;
    }
    let m = pts.len();
    // Black-box Stata 19.5: `mspline, n(#)` places `#` interior points per band interval,
    // drawing `n + 1` sub-intervals between each consecutive pair of cross-median knots.
    let steps = n_per_seg.saturating_add(1);
    if m <= 1 {
        return pts;
    }
    if m == 2 {
        let (x0, y0) = pts[0];
        let (x1, y1) = pts[1];
        return (0..=steps)
            .map(|k| {
                let t = k as f64 / steps as f64;
                (x0 + t * (x1 - x0), y0 + t * (y1 - y0))
            })
            .collect();
    }
    // Natural cubic spline second derivatives M_0 = M_{m-1} = 0 via Thomas algorithm.
    let mut h = vec![0.0; m - 1];
    for j in 0..(m - 1) {
        h[j] = pts[j + 1].0 - pts[j].0;
    }
    let inner = m - 2;
    let mut diag = vec![0.0; inner];
    let mut lower = vec![0.0; inner];
    let mut upper = vec![0.0; inner];
    let mut rhs = vec![0.0; inner];
    for j in 0..inner {
        let hm = h[j];
        let hp = h[j + 1];
        lower[j] = hm;
        diag[j] = 2.0 * (hm + hp);
        upper[j] = hp;
        rhs[j] = 6.0 * ((pts[j + 2].1 - pts[j + 1].1) / hp - (pts[j + 1].1 - pts[j].1) / hm);
    }
    for j in 1..inner {
        let factor = lower[j] / diag[j - 1];
        diag[j] -= factor * upper[j - 1];
        rhs[j] -= factor * rhs[j - 1];
    }
    let mut sec = vec![0.0; m];
    sec[inner] = rhs[inner - 1] / diag[inner - 1];
    for j in (0..(inner - 1)).rev() {
        sec[j + 1] = (rhs[j] - upper[j] * sec[j + 2]) / diag[j];
    }
    let mut out = Vec::with_capacity((m - 1) * steps + 1);
    for j in 0..(m - 1) {
        let hj = h[j];
        let (xj, yj) = pts[j];
        let (_, yj1) = pts[j + 1];
        let mj = sec[j];
        let mj1 = sec[j + 1];
        let end = if j + 2 == m { steps } else { steps - 1 };
        for s in 0..=end {
            let t = s as f64 / steps as f64;
            let dx = t * hj;
            let b_dx = hj - dx;
            let y = (mj * b_dx.powi(3) + mj1 * dx.powi(3)) / (6.0 * hj)
                + (yj / hj - mj * hj / 6.0) * b_dx
                + (yj1 / hj - mj1 * hj / 6.0) * dx;
            out.push((xj + dx, y));
        }
    }
    out
}

/// Iteration cap of the fixed-effect solver; reaching it is `r(430)`, never a published fit.
const FE_MAX_ITERATIONS: usize = 16_000;
/// Convergence criterion of the fixed-effect solver: every group mean of the residual, for
/// every absorbed effect, within this fraction of the RMS of the column demeaned on the first
/// effect.
const FE_TOLERANCE: f64 = 1e-13;
/// Floating-point noise scale of a residualized column: residuals whose RMS is at most this
/// fraction of the shift-invariant post-best-FE-demean RMS (`R^2 >= 1 - 1e-22`) are rounding
/// noise from a column explained by the absorbed effects and controls, so they are zeroed.
const COLLINEAR_NOISE: f64 = 1e-11;

/// One absorbed effect: a dense group code per row and the group sizes.
struct FixedEffect {
    codes: Vec<usize>,
    counts: Vec<f64>,
}

impl FixedEffect {
    fn new(codes: &[usize]) -> Self {
        let groups = codes.iter().copied().max().map_or(0, |m| m + 1);
        let mut counts = vec![0.0; groups];
        for &g in codes {
            counts[g] += 1.0;
        }
        Self {
            codes: codes.to_vec(),
            counts,
        }
    }

    fn means(&self, v: &[f64]) -> Vec<f64> {
        let mut sums = vec![0.0; self.counts.len()];
        for (x, &g) in v.iter().zip(&self.codes) {
            sums[g] += x;
        }
        for (s, c) in sums.iter_mut().zip(&self.counts) {
            *s /= c.max(1.0);
        }
        sums
    }

    /// Subtract the group means (the projection off this effect's dummies).
    fn sweep(&self, v: &mut [f64]) {
        let means = self.means(v);
        for (x, &g) in v.iter_mut().zip(&self.codes) {
            *x -= means[g];
        }
    }

    /// [`Self::sweep`] in two passes: the group means of the first residuals (exact
    /// differences of nearby values) correct the rounding of the first means, so `1e10 + 1`
    /// and `1e10` demean to exactly `+0.5` and `-0.5`. Any group whose values are identical
    /// is set to exact `0.0` so absorbed constants leave zero rounding noise.
    fn sweep_compensated(&self, v: &mut [f64]) {
        let mut first = vec![None::<f64>; self.counts.len()];
        let mut constant = vec![true; self.counts.len()];
        for (&x, &g) in v.iter().zip(&self.codes) {
            match first[g] {
                None => first[g] = Some(x),
                Some(f) if f != x => constant[g] = false,
                Some(_) => {}
            }
        }
        self.sweep(v);
        self.sweep(v);
        for (x, &g) in v.iter_mut().zip(&self.codes) {
            if constant[g] {
                *x = 0.0;
            }
        }
    }

    /// Largest absolute group mean of `v` (zero exactly when `v` is orthogonal to the dummies).
    fn max_abs_mean(&self, v: &[f64]) -> f64 {
        self.means(v).iter().fold(0.0_f64, |a, m| a.max(m.abs()))
    }
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// Residualize every column on the fixed effects `fes` (each a group code per row); with none,
/// subtract the overall mean. Means are subtracted in two compensated passes, so one effect
/// is exact group demeaning. Several start from that exact demeaning on the first effect and
/// run conjugate gradient on the symmetric Kaczmarz projection (the `reghdfe` 6 default
/// transform) until every group mean of the residual, for every effect, is within
/// [`FE_TOLERANCE`] of the RMS of that start. That is the exact orthogonality condition of a
/// fixed-effect residual, relative to what the first effect leaves (not to offsets it
/// absorbs). Reaching [`FE_MAX_ITERATIONS`] first is `r(430)`: unconverged residuals are never
/// published.
fn demean_fixed_effects(
    columns: &mut [Vec<f64>],
    fes: &[Vec<usize>],
) -> Result<Vec<f64>, SessionError> {
    demean_fixed_effects_capped(columns, fes, FE_MAX_ITERATIONS).map(|(_, scales)| scales)
}

/// [`demean_fixed_effects`] with an explicit iteration cap; returns the largest number of
/// iterations any column needed and the shift-invariant RMS scale of each column right after
/// exact overall-mean or first-effect demeaning.
fn demean_fixed_effects_capped(
    columns: &mut [Vec<f64>],
    fes: &[Vec<usize>],
    max_iterations: usize,
) -> Result<(usize, Vec<f64>), SessionError> {
    let mut scales = Vec::with_capacity(columns.len());
    if fes.is_empty() {
        for col in columns.iter_mut() {
            let constant = col.first().is_none_or(|&f| col.iter().all(|&x| x == f));
            if constant {
                col.fill(0.0);
            } else {
                for _ in 0..2 {
                    let mean = col.iter().sum::<f64>() / col.len().max(1) as f64;
                    for v in col.iter_mut() {
                        *v -= mean;
                    }
                }
            }
            scales.push((dot(col, col) / col.len().max(1) as f64).sqrt());
        }
        return Ok((0, scales));
    }
    let effects: Vec<FixedEffect> = fes.iter().map(|codes| FixedEffect::new(codes)).collect();
    if let [only] = effects.as_slice() {
        for col in columns.iter_mut() {
            only.sweep_compensated(col);
            scales.push((dot(col, col) / col.len().max(1) as f64).sqrt());
        }
        return Ok((1, scales));
    }
    // `(I - T) v` for the symmetric Kaczmarz sweep `T` (effects 1..G, then G-1..1).
    let transform = |v: &[f64]| -> Vec<f64> {
        let mut t = v.to_vec();
        for fe in &effects {
            fe.sweep(&mut t);
        }
        for fe in effects[..effects.len() - 1].iter().rev() {
            fe.sweep(&mut t);
        }
        v.iter().zip(&t).map(|(a, b)| a - b).collect()
    };
    let not_converged = || {
        SessionError::runtime(
            430,
            format!(
                "convergence not achieved: fixed effects not absorbed within {max_iterations} \
                 iterations"
            ),
        )
    };
    let mut most = 0usize;
    for col in columns.iter_mut() {
        let n = col.len();
        if n == 0 {
            scales.push(0.0);
            continue;
        }
        // Start with the exact compensated projection off `effects[0]`, and switch the initial
        // projection to another effect if it cuts the residual RMS by at least 1000x (for
        // example when a later absorbed effect carries a 1e10 offset or absorbs the column
        // exactly). Every effect's means lie in the span of the absorbed dummies, so this
        // preserves the orthogonal residual while keeping order-invariant accuracy on large
        // offsets and deterministic CG paths on balanced scales.
        let mut best_col = col.clone();
        effects[0].sweep_compensated(&mut best_col);
        let scale0 = (dot(&best_col, &best_col) / n as f64).sqrt();
        let mut scale = scale0;
        if scale > 0.0 {
            for fe in &effects[1..] {
                let mut candidate = col.clone();
                fe.sweep_compensated(&mut candidate);
                let cand_scale = (dot(&candidate, &candidate) / n as f64).sqrt();
                if cand_scale < scale && cand_scale <= 1e-3 * scale0 {
                    scale = cand_scale;
                    best_col = candidate;
                    if scale == 0.0 {
                        break;
                    }
                }
            }
        }
        *col = best_col;
        scales.push(scale);
        if scale == 0.0 {
            continue;
        }
        let tol = FE_TOLERANCE * scale;
        let converged = |e: &[f64]| effects.iter().all(|fe| fe.max_abs_mean(e) <= tol);
        let mut e = col.clone();
        let mut iterations = 0usize;
        // No periodic restarts: on chained designs conjugate gradient needs about one
        // iteration per level of the chain, and restarting discards exactly that progress. A
        // breakdown restarts from the true residual; one right after a restart (the rounding
        // floor of a fresh direction) first takes a plain sweep.
        let mut r = transform(&e);
        let mut u = r.clone();
        let mut ssr = dot(&r, &r);
        let mut fresh = true;
        while !converged(&e) {
            if iterations >= max_iterations {
                return Err(not_converged());
            }
            iterations += 1;
            let w = transform(&u);
            let uw = dot(&u, &w);
            if ssr > 0.0 && uw > 0.0 {
                let alpha = ssr / uw;
                for ((ei, ri), (ui, wi)) in e.iter_mut().zip(r.iter_mut()).zip(u.iter().zip(&w)) {
                    *ei -= alpha * ui;
                    *ri -= alpha * wi;
                }
                let ssr_new = dot(&r, &r);
                let beta = ssr_new / ssr;
                for (ui, ri) in u.iter_mut().zip(&r) {
                    *ui = ri + beta * *ui;
                }
                ssr = ssr_new;
                fresh = false;
            } else {
                if fresh {
                    let step = transform(&e);
                    for (ei, si) in e.iter_mut().zip(&step) {
                        *ei -= si;
                    }
                }
                r = transform(&e);
                u.clone_from(&r);
                ssr = dot(&r, &r);
                fresh = true;
            }
        }
        most = most.max(iterations);
        *col = e;
    }
    Ok((most, scales))
}

/// Zero every target whose residual RMS is at most [`COLLINEAR_NOISE`] of `scales` (the
/// shift-invariant RMS of the column right after exact overall-mean or first-effect demeaning):
/// such a column is exactly explained by the absorbed effects and controls, and what is left
/// is rounding noise. Returns which targets were zeroed.
fn zero_collinear(targets: &mut [Vec<f64>], scales: &[f64]) -> Vec<bool> {
    targets
        .iter_mut()
        .zip(scales)
        .map(|(t, &scale)| {
            let rms = (dot(t, t) / t.len().max(1) as f64).sqrt();
            let collinear = rms <= COLLINEAR_NOISE * scale;
            if collinear {
                t.iter_mut().for_each(|v| *v = 0.0);
            }
            collinear
        })
        .collect()
}

/// Largest absolute value of `v` (0 when empty).
#[cfg(test)]
fn max_abs(v: &[f64]) -> f64 {
    v.iter().fold(0.0_f64, |m, x| m.max(x.abs()))
}

/// Residuals of each target on the columns of `controls` (no constant: callers demean first),
/// through a modified Gram-Schmidt basis that drops collinear controls.
fn project_out(targets: &mut [Vec<f64>], controls: &[Vec<f64>]) {
    let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f64>();
    let mut basis: Vec<Vec<f64>> = Vec::new();
    for c in controls {
        let norm0 = dot(c, c).sqrt();
        if norm0 == 0.0 {
            continue;
        }
        let mut q = c.clone();
        for _ in 0..2 {
            for b in &basis {
                let r = dot(b, &q);
                for (qi, bi) in q.iter_mut().zip(b) {
                    *qi -= r * bi;
                }
            }
        }
        let norm = dot(&q, &q).sqrt();
        if norm <= 1e-9 * norm0 {
            continue;
        }
        for v in &mut q {
            *v /= norm;
        }
        basis.push(q);
    }
    for t in targets.iter_mut() {
        for _ in 0..2 {
            for b in &basis {
                let r = dot(b, t);
                for (ti, bi) in t.iter_mut().zip(b) {
                    *ti -= r * bi;
                }
            }
        }
    }
}

// =============================================================================================
// twoway
// =============================================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TwKind {
    Scatter,
    Dot,
    Line,
    Connected,
    Bar,
    Spike,
    Dropline,
    Rbar,
    Rcap,
    Rarea,
    Rline,
    Area,
    Lfit,
    Lfitci,
    Function,
    Rcapsym,
    Qfit,
    Qfitci,
    Lowess,
    Mspline,
    Mband,
    Lpoly,
    Lpolyci,
    Kdensity,
    Histogram,
    Rspike,
    Scatteri,
    Pc,
    Pcscatter,
    Pci,
    Rscatter,
    Rconnected,
    Fpfit,
    Fpfitci,
    Contour,
    Contourline,
}

/// The twoway plot types that may be shortened, with the length of the shortest form. Every other
/// type is typed in full, and all of them in lower case (black-box Stata 19.5, the same in
/// `twoway`, `graph twoway`, `||`, `( )` and `addplot()`).
const SHORT_PLOT_TYPES: [(&str, usize); 8] = [
    ("scatter", 2),
    ("line", 2),
    ("connected", 3),
    ("function", 3),
    ("histogram", 4),
    ("rline", 2),
    ("rscatter", 3),
    ("rconnected", 4),
];

/// The full name of the plot type that `word` abbreviates, or `word` itself.
fn plot_type_name(word: &str) -> &str {
    SHORT_PLOT_TYPES
        .iter()
        .find(|(name, min)| opt_is(word, name, *min))
        .map_or(word, |(name, _)| name)
}

impl TwKind {
    fn parse(word: &str) -> Result<Self, SessionError> {
        Ok(match plot_type_name(word) {
            "scatter" => Self::Scatter,
            "scatteri" => Self::Scatteri,
            "line" | "tsline" => Self::Line,
            "tsrline" => Self::Rline,
            "connected" => Self::Connected,
            "bar" => Self::Bar,
            "spike" => Self::Spike,
            "dropline" => Self::Dropline,
            "dot" => Self::Dot,
            "mspline" => Self::Mspline,
            "mband" => Self::Mband,
            "rbar" => Self::Rbar,
            "rcap" => Self::Rcap,
            "rarea" => Self::Rarea,
            "rline" => Self::Rline,
            "rspike" => Self::Rspike,
            "area" => Self::Area,
            "lfit" => Self::Lfit,
            "lfitci" => Self::Lfitci,
            "function" => Self::Function,
            "rcapsym" => Self::Rcapsym,
            "qfit" => Self::Qfit,
            "qfitci" => Self::Qfitci,
            "lowess" => Self::Lowess,
            "lpoly" => Self::Lpoly,
            "lpolyci" => Self::Lpolyci,
            "kdensity" => Self::Kdensity,
            "histogram" => Self::Histogram,
            "pcarrow" | "pcbarrow" | "pcspike" | "pccapsym" => Self::Pc,
            "pcscatter" => Self::Pcscatter,
            "pci" | "pcarrowi" => Self::Pci,
            "rscatter" => Self::Rscatter,
            "rconnected" => Self::Rconnected,
            "fpfit" => Self::Fpfit,
            "fpfitci" => Self::Fpfitci,
            "contour" => Self::Contour,
            "contourline" => Self::Contourline,
            _ => {
                return Err(SessionError::runtime(
                    198,
                    format!("{word} is not a twoway plot type"),
                ));
            }
        })
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Scatter => "scatter",
            Self::Dot => "dot",
            Self::Line => "line",
            Self::Connected => "connected",
            Self::Bar => "bar",
            Self::Spike => "spike",
            Self::Dropline => "dropline",
            Self::Rbar => "rbar",
            Self::Rcap => "rcap",
            Self::Rarea => "rarea",
            Self::Rline => "rline",
            Self::Rspike => "rspike",
            Self::Area => "area",
            Self::Lfit => "lfit",
            Self::Lfitci => "lfitci",
            Self::Function => "function",
            Self::Rcapsym => "rcapsym",
            Self::Qfit => "qfit",
            Self::Qfitci => "qfitci",
            Self::Lowess => "lowess",
            Self::Mspline => "mspline",
            Self::Mband => "mband",
            Self::Lpoly => "lpoly",
            Self::Lpolyci => "lpolyci",
            Self::Kdensity => "kdensity",
            Self::Histogram => "histogram",
            Self::Scatteri => "scatteri",
            Self::Pc => "pcarrow",
            Self::Pcscatter => "pcscatter",
            Self::Pci => "pci",
            Self::Rscatter => "rscatter",
            Self::Rconnected => "rconnected",
            Self::Fpfit => "fpfit",
            Self::Fpfitci => "fpfitci",
            Self::Contour => "contour",
            Self::Contourline => "contourline",
        }
    }

    /// Range plots: `y1 y2 x`.
    const fn is_range(self) -> bool {
        matches!(
            self,
            Self::Rbar | Self::Rcap | Self::Rarea | Self::Rline | Self::Rcapsym | Self::Rspike
        ) || self.is_paired()
    }

    /// `rscatter` and `rconnected`: the two y values of each x as points.
    const fn is_paired(self) -> bool {
        matches!(self, Self::Rscatter | Self::Rconnected)
    }

    /// Contour plots: `z y x`.
    const fn is_contour(self) -> bool {
        matches!(self, Self::Contour | Self::Contourline)
    }

    const fn is_fp(self) -> bool {
        matches!(self, Self::Fpfit | Self::Fpfitci)
    }

    /// Fit plots (`lfit`, `lfitci`, `qfit`, `qfitci`, `lowess`, `mspline`, `mband`, `lpoly`,
    /// `lpolyci`): `y x`, a paired colour, never an own axis title.
    const fn is_fit(self) -> bool {
        matches!(
            self,
            Self::Lfit
                | Self::Lfitci
                | Self::Qfit
                | Self::Qfitci
                | Self::Lowess
                | Self::Mspline
                | Self::Mband
                | Self::Lpoly
                | Self::Lpolyci
        ) || self.is_fp()
    }

    /// Plot types that compute with their weights. The others size their markers by them.
    const fn computes_with_weights(self) -> bool {
        matches!(self, Self::Histogram | Self::Kdensity)
            || self.is_fit() && !matches!(self, Self::Mspline | Self::Mband)
    }

    /// Fit plots that draw a confidence band.
    const fn is_ci(self) -> bool {
        matches!(
            self,
            Self::Lfitci | Self::Qfitci | Self::Lpolyci | Self::Fpfitci
        )
    }

    /// The line of a fit plot with a band (`lfitci` -> `lfit`, ...).
    const fn fit_line(self) -> Self {
        match self {
            Self::Lfitci => Self::Lfit,
            Self::Qfitci => Self::Qfit,
            Self::Lpolyci => Self::Lpoly,
            Self::Fpfitci => Self::Fpfit,
            other => other,
        }
    }

    /// Plots of computed points that `recast()` redraws (never changing the points).
    const fn computed(self) -> bool {
        matches!(
            self,
            Self::Lfit
                | Self::Function
                | Self::Qfit
                | Self::Lowess
                | Self::Mspline
                | Self::Mband
                | Self::Lpoly
                | Self::Kdensity
                | Self::Histogram
                | Self::Fpfit
        )
    }

    /// Plots of the data themselves, which `sort` / `sort(varlist)` reorders.
    const fn sortable(self) -> bool {
        let immediate = matches!(self, Self::Scatteri | Self::Pci);
        !(immediate || self.computed() || self.is_fit() || self.is_contour())
    }
}

/// Line, area, marker and axis-choice styling options of a plot (`(name, minimum
/// abbreviation)`): accepted and ignored. Black-box Stata 19.5: every plot type takes these, and
/// another option that is neither one of its own nor one of the graph is `r(198)`.
const PLOT_STYLE_OPTIONS: &str = "\
    col.or psty.le lc.olor lw.idth lp.attern ls.tyle la.lign fc.olor fi.ntensity bc.olor \
    bfc.olor bl.color blw.idth blp.attern bls.tyle bla.lign bs.tyle ac.olor ast.yle al.color \
    alw.idth alp.attern als.tyle ala.lign afc.olor afi.ntensity bfi.ntensity clc.olor clw.idth \
    clp.attern cls.tyle cla.lign c.onnect cmi.ssing mc.olor mfc.olor mlc.olor mlw.idth mla.lign \
    mls.tyle m.symbol sy.mbol ms.ize mst.yle msa.ngle man.gle ml.abels mlabp.osition \
    mlabv.position mlabs.ize mlabc.olor mlabg.ap mlaba.ngle mlabf.ormat mlabjust.ification \
    mlabalign mlabs.tyle mlabt.extstyle jit.ter jitters.eed ms.ym sort xax.is yax.is d.color \
    dfc.olor dl.color dlw.idth dlp.attern dls.tyle dla.lign ds.ize dsy.mbol dst.yle ndot.s \
    dotex.tend barg.ap yvarl.abel xvarl.abel zvarl.abel yvarf.ormat xvarf.ormat zvarf.ormat \
    barbs.ize";

/// Sub-options of `by()` for the look of the panels: words, and options with an argument.
const BY_FLAGS: &str = "\
    colf.irst com.pact xt.itle yt.itle r.escale xr.escale yr.escale ix.axes iy.axes ix.ticks \
    iy.ticks ix.labels iy.labels ix.titles iy.titles edge.label";
const BY_STYLES: &str = "\
    c.ols r.ows hol.es iscale im.argin style plotr.egion graphr.egion bgc.olor cleg.end pleg.end \
    scale t1.title t2.title b.1title b2.title l.1title l2.title r1.title r2.title";

/// Whether `n` is one of `names`, whose shortest forms end at the dots.
fn is_in(names: &str, n: &str) -> bool {
    names.split_whitespace().any(|name| {
        let (least, rest) = name.split_once('.').unwrap_or((name, ""));
        (n.strip_prefix(least)).is_some_and(|more| rest.starts_with(more))
    })
}

/// Whether `n` is one of `names`, or one of them after `no`.
fn is_switch(n: &str, names: &str) -> bool {
    is_in(names, n) || n.strip_prefix("no").is_some_and(|n| is_in(names, n))
}

/// Whether `n` is an option for the look of a plot.
fn is_style_name(n: &str) -> bool {
    is_in(PLOT_STYLE_OPTIONS, n)
}

/// Whether `n` is a word among the options of a plot that changes little. Black-box Stata 19.5:
/// `no` before an option without an argument changes nothing, not even after the option.
fn is_plot_flag(n: &str) -> bool {
    let is_undone = |n: &str| smooth::Kernel::parse(n).is_some() || is_in(PLOT_FLAGS, n);
    matches!(n, "below" | "sort" | "log")
        || is_switch(n, "dropb.ase")
        || n.strip_prefix("no").is_some_and(is_undone)
}

/// Words that `no` may precede among the options of a plot.
const PLOT_FLAGS: &str = "\
    below so.rt log add.labels hor.izontal vert.ical d.iscrete den.sity frac.tion freq.uency \
    percent kden.sity norm.al m.ean lo.git a.djust ci";

/// Whether `opt` is for the look of a plot, with its argument.
fn is_plot_style(opt: &ParsedOption) -> bool {
    opt.arg.is_some() && is_style_name(&opt.name)
}

/// `regress` options inside `estopts()` that only change the regression table, never the fit.
const REGRESS_DISPLAY_OPTIONS: &[(&str, usize)] = &[
    ("level", 1),
    ("beta", 4),
    ("eform", 5),
    ("depname", 3),
    ("noheader", 5),
    ("notable", 5),
    ("plus", 4),
    ("nofvlabel", 7),
    ("fvwrap", 6),
    ("fvwrapon", 8),
    ("cformat", 2),
    ("pformat", 2),
    ("sformat", 2),
    ("nolstretch", 5),
    ("coeflegend", 5),
    ("noomitted", 5),
    ("vsquish", 2),
    ("noemptycells", 5),
    ("baselevels", 4),
    ("allbaselevels", 4),
    ("nocnsreport", 6),
];

/// `regress` variance options inside `estopts()`: they leave the fitted line unchanged but
/// change an `lfitci` band.
const REGRESS_VCE_OPTIONS: &[(&str, usize)] = &[
    ("vce", 3),
    ("robust", 1),
    ("cluster", 2),
    ("hc2", 3),
    ("hc3", 3),
    ("mse1", 4),
];

/// `sort` (on the plot's x variable) or `sort(varlist)` of a connected plot.
#[derive(Debug, Clone, PartialEq)]
enum SortSpec {
    X,
    Vars(Vec<String>),
}

/// Standard error behind an `lfitci` band (`stdp`, `stdf`, `stdr`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FitSe {
    Stdp,
    Stdf,
    Stdr,
}

impl FitSe {
    const fn name(self) -> &'static str {
        match self {
            Self::Stdp => "stdp",
            Self::Stdf => "stdf",
            Self::Stdr => "stdr",
        }
    }
}

/// How an `lfitci` band is drawn (`ciplot()`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CiPlot {
    Rarea,
    Rline,
    Rcap,
    Rbar,
    Rspike,
    Rcapsym,
}

/// Model options of `lfit` / `lfitci`.
#[derive(Debug, Clone)]
struct FitOptions {
    /// `estopts(noconstant)`.
    noconstant: bool,
    /// `range(# #)` (ordered).
    range: Option<(f64, f64)>,
    /// `n(#)` evaluation points.
    n: Option<usize>,
    /// `atobs`: evaluate at the observed x values.
    atobs: bool,
    level: f64,
    se: Option<FitSe>,
    ciplot: CiPlot,
    /// `nofit`: draw the band without the fitted line.
    nofit: bool,
    /// `fitplot()`: how the fitted line is drawn.
    fitplot: Option<TwKind>,
    /// Whether `regress` makes the fit, for its weights, its variance or its polynomial.
    by_regress: bool,
    /// `estopts(degree(#) powers(numlist))` of a fractional polynomial.
    degree: usize,
    powers: Vec<f64>,
    /// The variance type of `estopts()` (`vce(...)`, `robust`, `cluster()`, `hc2`, ...):
    /// `None` or `Some("ols")` is the classical one.
    vce: Option<String>,
    /// Cluster variables of `estopts(vce(cluster ...))` / `cluster()` / `vce(hc2 ...)`: an
    /// observation with a missing one is outside the estimation sample.
    cluster_vars: Vec<String>,
}

impl FitOptions {
    /// A variance type other than the classical OLS one.
    fn nonclassical_vce(&self) -> bool {
        self.vce.as_deref().is_some_and(|v| v != "ols")
    }

    /// Cluster-level HC2 or HC3 (`vce(hc2 clustvar)` / `vce(hc3 clustvar)`).
    fn cluster_hc(&self) -> Option<smooth::ClusterHc> {
        if self.cluster_vars.is_empty() {
            return None;
        }
        match self.vce.as_deref() {
            Some("hc2") => Some(smooth::ClusterHc::Hc2),
            Some("hc3") => Some(smooth::ClusterHc::Hc3),
            _ => None,
        }
    }
}

impl Default for FitOptions {
    fn default() -> Self {
        Self {
            noconstant: false,
            range: None,
            n: None,
            atobs: false,
            level: crate::estimation::result::DEFAULT_CONFIDENCE_LEVEL,
            se: None,
            ciplot: CiPlot::Rarea,
            nofit: false,
            fitplot: None,
            by_regress: false,
            degree: 2,
            powers: vec![-2.0, -1.0, -0.5, 0.0, 0.5, 1.0, 2.0, 3.0],
            vce: None,
            cluster_vars: Vec::new(),
        }
    }
}

/// x range of a `twoway function`.
#[derive(Debug, Clone, PartialEq)]
enum FunctionRange {
    Bounds(f64, f64),
    /// `range(varname)`: the variable's observed minimum and maximum.
    Var(String),
}

/// `twoway function [[name] =] exp [, range(# #|varname) n(#)]`.
#[derive(Debug, Clone)]
struct FunctionSpec {
    /// The function's name (`y` by default): its legend label and y-axis title.
    name: String,
    expr: Expr,
    range: FunctionRange,
    n: usize,
}

/// Default `n()` of `twoway function` (black-box Stata 19.5).
const FUNCTION_DEFAULT_N: usize = 300;
/// Default `n()` of `twoway lfitci` (black-box Stata 19.5).
const LFITCI_DEFAULT_N: usize = 100;
/// Default `n()` of `twoway lfit`: the minimum, midpoint and maximum (black-box Stata 19.5).
const LFIT_DEFAULT_N: usize = 3;
/// Default `n()` of `twoway qfit` and `twoway qfitci` (black-box Stata 19.5).
const QFIT_DEFAULT_N: usize = 100;
/// Default `n()` of `twoway kdensity` (black-box Stata 19.5).
const KDENSITY_TWOWAY_DEFAULT_N: usize = 300;
/// `lpoly` evaluates at `min(_N, 50)` grid points (black-box Stata 19.5).
const LPOLY_GRID_MAX: usize = 50;

/// A confidence band drawn as `ciplot()`.
fn ci_layer(
    ciplot: CiPlot,
    intervals: Vec<(f64, f64, f64)>,
    label: Option<String>,
    panel: Option<String>,
    mut style: LayerStyle,
    palette_slot: Option<u8>,
) -> PlotLayer {
    style.marker = match ciplot {
        CiPlot::Rbar => Some("rbar:0".to_string()),
        CiPlot::Rspike => Some("rspike".to_string()),
        CiPlot::Rcapsym => Some("capsym".to_string()),
        _ => style.marker,
    };
    match ciplot {
        CiPlot::Rarea => PlotLayer::Rarea {
            label,
            intervals,
            panel,
            style,
            palette_slot,
        },
        CiPlot::Rline => PlotLayer::Rline {
            label,
            intervals,
            panel,
            style,
            palette_slot,
        },
        _ => PlotLayer::Rcap {
            label,
            intervals,
            panel,
            style,
            palette_slot,
        },
    }
}

/// `ciplot()` of a plot of type `kind`.
fn parse_ciplot(kind: TwKind, arg: Option<&str>) -> Result<CiPlot, SessionError> {
    let plot = arg.unwrap_or("").trim().to_ascii_lowercase();
    Ok(match plot.as_str() {
        "" | "rarea" => CiPlot::Rarea,
        "rline" => CiPlot::Rline,
        "rcap" => CiPlot::Rcap,
        "rbar" => CiPlot::Rbar,
        "rspike" => CiPlot::Rspike,
        "rcapsym" => CiPlot::Rcapsym,
        other => {
            TwKind::parse(other)?;
            return Err(not_yet(kind.name(), &format!("ciplot({other})")));
        }
    })
}

/// `fitplot()` of a plot of type `kind`; `None` for the usual line.
fn parse_fitplot(kind: TwKind, arg: Option<&str>) -> Result<Option<TwKind>, SessionError> {
    let plot = arg.unwrap_or("").trim().to_ascii_lowercase();
    match plot.as_str() {
        "" | "line" => Ok(None),
        "scatter" => Ok(Some(TwKind::Scatter)),
        "connected" => Ok(Some(TwKind::Connected)),
        other => {
            TwKind::parse(other)?;
            Err(not_yet(kind.name(), &format!("fitplot({other})")))
        }
    }
}

/// One parsed plot of a `twoway` command.
#[derive(Debug, Clone)]
struct PlotCmd {
    kind: TwKind,
    vars: Vec<String>,
    if_expr: Option<String>,
    in_range: Option<InRange>,
    /// Plot-local `[weight]` clause.
    weight: Option<(String, String)>,
    markers: MarkerOptions,
    /// `tsline` and `tsrline`, which check their weights.
    is_ts: bool,
    /// Normalised `if`/`in` text (an `lfit` pairs with a `scatter` of the same qualifiers).
    qualifier: String,
    sort_by: Option<SortSpec>,
    bar_width: Option<f64>,
    /// `bartype(spanning)`: each bar goes to the next x, and the last value has none.
    is_spanning: bool,
    base: f64,
    has_base: bool,
    fit: FitOptions,
    function: Option<FunctionSpec>,
    /// Immediate `(x, y)` points for `twoway scatteri y1 x1 y2 x2 ...`, and their labels.
    scatteri_points: Vec<(f64, f64)>,
    scatteri_labels: Vec<(String, Option<f64>)>,
    /// `recast()` of an `lfit` or `function`: how its computed points are drawn (`Scatter`,
    /// `Line`, `Connected`, `Area` or `Bar`); the points themselves never change.
    view: Option<TwKind>,
    /// Options of `lowess`, `lpoly`, `lpolyci` and `kdensity`.
    smooth: SmoothOptions,
    /// `yaxis(# [#])`: the y axes the plot is drawn against (`[1]` by default).
    yaxis: Vec<u8>,
    /// `xaxis(# [#])`: the x axes the plot is drawn against (`[1]` by default).
    xaxis: Vec<u8>,
    /// `horizontal`: draw sideways (a range plot's `(y, low, high)` intervals, a function's
    /// `x = f(y)`, or a horizontal `area` dropping to `x = base()`).
    horizontal: bool,
    /// `vertical`: explicit vertical orientation (mutually exclusive with `horizontal`).
    vertical: bool,
    /// `nodropbase`: close `twoway area` polygons directly without dropping to `base()`.
    nodropbase: bool,
    /// Optional explicit stroke overrides parsed from style options.
    line_width: Option<f64>,
    line_pattern: Option<String>,
}

/// Options of the smoother plots (`lowess`, `lpoly`, `lpolyci`, `kdensity`).
#[derive(Debug, Clone)]
struct SmoothOptions {
    lowess: smooth::LowessOptions,
    kernel: smooth::Kernel,
    /// `bwidth(#)` of `lpoly` / `kdensity` (`None` = the rule-of-thumb width).
    bwidth: Option<f64>,
    degree: usize,
    /// `pwidth(#)`: the pilot bandwidth of an `lpolyci` band (`1.5 * bwidth` by default).
    pwidth: Option<f64>,
    /// `kdensity`: `n(#)` evaluation points and `range(# #)`.
    n: Option<usize>,
    /// `mband` / `mspline`: `bands(#)` number of equal-width x bands.
    bands: Option<usize>,
    range: Option<(f64, f64)>,
    /// `kdensity, area(#)`: the density scaled to this area.
    area: f64,
    histogram: HistogramOptions,
    /// `twoway histogram, gap(#)`: the share of the bin width left empty, in percent.
    gap: Option<f64>,
    contour: contour::ContourOptions,
}

impl Default for SmoothOptions {
    fn default() -> Self {
        Self {
            lowess: smooth::LowessOptions::default(),
            kernel: smooth::Kernel::Epanechnikov,
            bwidth: None,
            degree: 0,
            pwidth: None,
            n: None,
            bands: None,
            range: None,
            area: 1.0,
            histogram: HistogramOptions::default(),
            gap: None,
            contour: contour::ContourOptions::default(),
        }
    }
}

/// A positive finite `opt` value (`r(198)` otherwise).
fn parse_positive(opt: &ParsedOption) -> Result<f64, SessionError> {
    let v = parse_number(opt)?;
    if v > 0.0 {
        Ok(v)
    } else {
        Err(SessionError::runtime(
            198,
            format!("{}() must be positive", opt.name),
        ))
    }
}

/// `kernel(name)` (`r(198)` for an unknown kernel).
fn parse_kernel(opt: &ParsedOption) -> Result<smooth::Kernel, SessionError> {
    let word = opt.arg.as_deref().unwrap_or("").trim();
    smooth::Kernel::parse(word)
        .ok_or_else(|| SessionError::runtime(198, format!("kernel({word}) invalid")))
}

/// `degree(#)` of `lpoly` (a non-negative integer up to [`smooth::LPOLY_MAX_DEGREE`]).
fn parse_degree(opt: &ParsedOption) -> Result<usize, SessionError> {
    let v = parse_number(opt)?;
    if v.fract() != 0.0 || v < 0.0 {
        return Err(SessionError::runtime(198, "degree() invalid"));
    }
    if v > smooth::LPOLY_MAX_DEGREE as f64 {
        return Err(not_yet("lpoly", &format!("degree({v})")));
    }
    Ok(v as usize)
}

/// Consume an option of a smoother plot (`Ok(false)` when `opt` is not one).
fn take_smooth_option(
    sm: &mut SmoothOptions,
    fit: &mut FitOptions,
    kind: TwKind,
    opt: &ParsedOption,
) -> Result<bool, SessionError> {
    let n = opt.name.as_str();
    let arg = opt.arg.as_deref();
    match kind {
        TwKind::Lowess => {
            if opt_is(n, "bwidth", 2) {
                let text = opt.arg.as_deref().unwrap_or("").trim();
                if text.is_empty() {
                    return Err(SessionError::runtime(198, "option bwidth() invalid"));
                }
                // Black-box Stata 19.5: `bwidth()` outside (0, 1) defaults to 0.8.
                sm.lowess.bwidth = text
                    .parse::<f64>()
                    .ok()
                    .map_or(0.8, smooth::normalize_lowess_bwidth);
            } else if n == "mean" {
                sm.lowess.mean = true;
            } else if n == "noweight" {
                sm.lowess.noweight = true;
            } else if n == "logit" {
                sm.lowess.logit = true;
            } else if n == "adjust" {
                sm.lowess.adjust = true;
            } else {
                return Ok(false);
            }
        }
        TwKind::Mband | TwKind::Mspline => {
            if opt_is(n, "bands", 1) {
                let b = parse_count(opt)?;
                if b == 0 || b > 200 {
                    return Err(SessionError::runtime(
                        198,
                        "bands() must be between 1 and 200",
                    ));
                }
                sm.bands = Some(b);
            } else if n == "n" {
                if kind == TwKind::Mspline || parse_number(opt)? != 0.0 {
                    sm.n = Some(parse_count(opt)?);
                }
            } else {
                return Ok(false);
            }
        }
        TwKind::Lpoly | TwKind::Lpolyci => {
            if opt_is(n, "kernel", 1) {
                sm.kernel = parse_kernel(opt)?;
            } else if let Some(kernel) = smooth::Kernel::parse(n).filter(|_| arg.is_none()) {
                sm.kernel = kernel;
            } else if opt_is(n, "bwidth", 2) {
                sm.bwidth = Some(parse_positive(opt)?);
            } else if opt_is(n, "degree", 3) {
                sm.degree = parse_degree(opt)?;
            } else if n == "n" {
                // Black-box Stata 19.5: twoway lpoly evaluates on its default grid regardless.
                parse_count(opt)?;
            } else if n == "at" {
                return Err(SessionError::runtime(198, "option at() not allowed"));
            } else if kind == TwKind::Lpolyci && opt_is(n, "pwidth", 2) {
                sm.pwidth = Some(parse_positive(opt)?);
            } else if kind == TwKind::Lpolyci && crate::estimation::result::is_level_option(n) {
                fit.level = crate::estimation::result::parse_level_option(arg)?;
            } else if kind == TwKind::Lpolyci && opt_is(n, "ciplot", 3) {
                fit.ciplot = parse_ciplot(kind, arg)?;
            } else if kind == TwKind::Lpolyci && n == "nofit" {
                fit.nofit = true;
            } else if kind == TwKind::Lpolyci && opt_is(n, "fitplot", 4) {
                fit.fitplot = parse_fitplot(kind, arg)?;
            } else {
                return Ok(false);
            }
        }
        TwKind::Kdensity => {
            if opt_is(n, "kernel", 1) {
                sm.kernel = parse_kernel(opt)?;
            } else if let Some(kernel) = smooth::Kernel::parse(n).filter(|_| arg.is_none()) {
                sm.kernel = kernel;
            } else if opt_is(n, "bwidth", 2) || n == "width" {
                sm.bwidth = Some(parse_positive(opt)?);
            } else if n == "n" {
                sm.n = Some(parse_count(opt)?);
            } else if opt_is(n, "range", 1) {
                sm.range = Some(parse_range_pair(arg)?);
            } else if n == "area" {
                sm.area = parse_number(opt)?;
            } else {
                return Ok(false);
            }
        }
        TwKind::Histogram => {
            if opt_is(n, "gap", 3) {
                let gap = parse_number(opt)?;
                if !(0.0..100.0).contains(&gap) {
                    return Err(SessionError::runtime(198, "gap() must be in [0, 100)"));
                }
                sm.gap = Some(gap);
            } else {
                return sm.histogram.take(opt);
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// The plots of `(scatter y x || lfit y x)` or `((scatter y x) (lfit y x))`. Black-box Stata 19.5:
/// parentheses around the whole command may hold several plots, with options after the last one.
fn plots_in_parentheses(command: &str) -> Option<&str> {
    let inner = command.strip_prefix('(')?.strip_suffix(')')?.trim();
    let (plots, options) = split_options(inner);
    let several = find_pipes(plots, 0).is_some() && find_pipes(options, 0).is_none();
    let whole = matching_paren(command, 0).ok()? + 1 == command.len();
    (whole && (several || inner.starts_with('('))).then_some(inner)
}

/// Split `twoway` text into its plots and what holds for all of them.
/// Black-box Stata 19.5: the text up to the next `||` is a plot too, also right after a plot in
/// parentheses, unless it starts with a comma, `if` or `in`: `(p1) if a, options || p2, options`.
/// A comma right after these options ends them, as `||` does.
fn split_twoway(rest: &str) -> Result<(Vec<String>, TwowayTail), SessionError> {
    let s = plots_in_parentheses(rest.trim()).unwrap_or(rest.trim());
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut segments = Vec::new();
    let (mut conditions, mut options) = (String::new(), Vec::new());
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
        } else if b[i..].starts_with(b"||") {
            i += 2;
        } else if b[i] == b'(' {
            let close = matching_paren(s, i)?;
            // Stata ignores empty parentheses.
            if !s[i + 1..close].trim().is_empty() {
                segments.push(s[i + 1..close].to_string());
            }
            i = close + 1;
        } else {
            let end = find_pipes(s, i).unwrap_or(b.len());
            let text = &s[i..end];
            i = end;
            // No type of a plot begins with `if` or `in`.
            if !matches!(text.as_bytes()[0], b',' | b'i') {
                segments.push(text.to_string());
                continue;
            }
            let condition = split_options(text).0;
            conditions += &format!("{condition} ");
            let Some(text) = text[condition.len()..].strip_prefix(',') else {
                continue;
            };
            let own = split_options(text).0;
            options.push((segments.len(), own.to_string()));
            if own.len() < text.len() {
                if own.ends_with(char::is_whitespace) {
                    return Err(SessionError::option_not_allowed(","));
                }
                i = end - text.len() + own.len() + 1;
            }
        }
    }
    options.push((segments.len(), String::new()));
    Ok((segments, (conditions, options)))
}

/// Whether `s` is a plain Stata name (`_x1`, `price`, `región`) with no wildcards or operators.
fn is_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars.next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && chars.all(|c| {
            c.is_alphanumeric()
                || c == '_'
                || (!c.is_ascii() && !c.is_whitespace() && !c.is_control())
        })
}

/// The variable `name` (exact, else a unique abbreviation).
fn lookup_variable(session: &StataSession, name: &str) -> Option<String> {
    let dataset = session.dataset();
    if dataset.variable(name).is_some() {
        return Some(name.to_string());
    }
    if !crate::commands::varabbrev_enabled() {
        return None;
    }
    let mut matches = dataset
        .variables()
        .iter()
        .filter(|v| v.name.starts_with(name) && ts_ops::may_stand_for(name, &v.name));
    let first = matches.next()?;
    matches.next().is_none().then(|| first.name.clone())
}

/// `sort(varlist)` keys: plain (possibly abbreviated) variable names only. Ranges, wildcards,
/// expressions and unknown names are `r(198)` (black-box Stata 19.5); repeated keys are kept.
fn parse_sort_keys(session: &StataSession, arg: &str) -> Result<Vec<String>, SessionError> {
    let invalid = || SessionError::runtime(198, format!("sort({}) invalid", arg.trim()));
    arg.split_whitespace()
        .map(|tok| {
            if is_name(tok) {
                lookup_variable(session, tok).ok_or_else(invalid)
            } else {
                Err(invalid())
            }
        })
        .collect()
}

/// Stable lexicographic sort of `rows` on the key columns (Stata order: numbers ascending
/// with missing values last, `.` < `.a` < ... < `.z`; strings in byte order).
fn sort_rows(rows: &mut [usize], keys: &[&[KeyAtom]]) {
    rows.sort_by(|&a, &b| {
        keys.iter()
            .map(|k| match (k.get(a), k.get(b)) {
                (Some(x), Some(y)) => x.cmp_key(y),
                _ => Ordering::Equal,
            })
            .find(|o| o.is_ne())
            .unwrap_or(Ordering::Equal)
    });
}

/// A plot varlist resolved token by token, keeping repeated operands (`scatter x x`,
/// `rarea x x x`).
fn resolve_operands(session: &StataSession, raw: &str) -> Result<Vec<String>, SessionError> {
    if raw.contains('"') {
        return Err(SessionError::runtime(198, "invalid syntax"));
    }
    let normalized = crate::commands::join_range_spacing(&raw.replace(['(', ')'], " "));
    let mut out = Vec::new();
    for tok in normalized.split_whitespace() {
        out.extend(resolve_varlist(session.dataset(), tok, false)?);
    }
    Ok(out)
}

/// `range(# #)`: exactly two numbers, ordered (`r(122)` too few, `r(123)` too many).
fn parse_range_pair(arg: Option<&str>) -> Result<(f64, f64), SessionError> {
    let values = numlist_arg(arg)?;
    match values.as_slice() {
        [a, b] if a.is_finite() && b.is_finite() => Ok((a.min(*b), a.max(*b))),
        [_, _] => Err(SessionError::runtime(198, "range() invalid")),
        v if v.len() < 2 => Err(SessionError::runtime(122, "range(): too few numbers")),
        _ => Err(SessionError::runtime(123, "range(): too many numbers")),
    }
}

/// `n(#)`: a positive integer (`r(198)` otherwise, as Stata).
fn parse_count(opt: &ParsedOption) -> Result<usize, SessionError> {
    let v = parse_number(opt)?;
    if v.fract() != 0.0 || !(1.0..=1e7).contains(&v) {
        return Err(SessionError::runtime(
            198,
            format!("{}() invalid", opt.name),
        ));
    }
    Ok(v as usize)
}

/// `vce(...)` inside `estopts()`: the variance type and its cluster variables, validated like
/// `regress` in Stata 19.5. `vce()` and `vce(ols)` are classical; `robust`, `hc2` / `hc3`
/// (optionally with cluster variables), `cluster varlist` (`r(198)` without one, `r(111)` for
/// an unknown one), `bootstrap` and `jackknife` are accepted; anything else
/// (`vce(conventional)`, `vce(oim)`, `vce(unknown)`, `vce(robust g)`) is `r(198)`.
fn parse_vce(session: &StataSession, arg: &str, fit: &mut FitOptions) -> Result<(), SessionError> {
    let (head, sub_options) = match arg.split_once(',') {
        Some((h, o)) => (h, Some(o)),
        None => (arg, None),
    };
    let mut words = head.split_whitespace();
    let Some(first) = words.next() else {
        fit.vce = Some("ols".into());
        return Ok(());
    };
    let rest: Vec<&str> = words.collect();
    let t = first.to_ascii_lowercase();
    let invalid = || SessionError::runtime(198, format!("vce({}) invalid", arg.trim()));
    let resampling = (opt_is(&t, "bootstrap", 4) || t == "bs")
        .then_some("bootstrap")
        .or_else(|| (opt_is(&t, "jackknife", 4) || t == "jknife").then_some("jackknife"));
    let name = if let Some(name) = resampling {
        if !rest.is_empty() {
            return Err(invalid());
        }
        // Replication options that redefine the sample are not implemented.
        if let Some(o) = sub_options {
            for so in parse_options(o)? {
                let n = so.name.as_str();
                if opt_is(n, "cluster", 2) || opt_is(n, "strata", 3) || opt_is(n, "idcluster", 2) {
                    return Err(not_yet("twoway", &format!("lfit, estopts(vce({arg}))")));
                }
            }
        }
        name
    } else {
        match t.as_str() {
            "ols" if rest.is_empty() && sub_options.is_none() => "ols",
            r if opt_is(r, "robust", 1) && rest.is_empty() && sub_options.is_none() => "robust",
            c if opt_is(c, "cluster", 2) && sub_options.is_none() => {
                if rest.is_empty() {
                    return Err(SessionError::runtime(198, "vce(cluster): varlist required"));
                }
                "cluster"
            }
            // Stata 19.5 accepts `vce(hc)` with no cluster variable or suboptions.
            "hc" if rest.is_empty() && sub_options.is_none() => "hc2",
            // Stata 19.5 accepts `vce(hc2 [clustvar] [, dfadjust])` and
            // `vce(hc3 [clustvar] [, dfadjust hansen])`.
            "hc2" | "hc3" if rest.len() <= 1 => {
                let allow_hansen = t == "hc3";
                if let Some(o) = sub_options {
                    let mut seen_dfadjust = false;
                    let mut seen_hansen = false;
                    for so in parse_options(o)? {
                        if so.arg.is_some() {
                            return Err(invalid());
                        }
                        match so.name.as_str() {
                            "dfadjust" if !seen_dfadjust => seen_dfadjust = true,
                            "hansen" if allow_hansen && !seen_hansen => seen_hansen = true,
                            _ => return Err(invalid()),
                        }
                    }
                }
                if t == "hc3" { "hc3" } else { "hc2" }
            }
            _ => return Err(invalid()),
        }
    };
    if !rest.is_empty() {
        for tok in &rest {
            if !is_name(tok) {
                return Err(invalid());
            }
            let Some(var) = lookup_variable(session, tok) else {
                return Err(SessionError::runtime(
                    111,
                    format!("variable {tok} not found"),
                ));
            };
            fit.cluster_vars.push(var);
        }
    }
    fit.vce = Some(name.into());
    Ok(())
}

/// `estopts(...)` of `lfit` / `lfitci`: `noconstant` changes the fit; display-only `regress`
/// options are accepted; one variance type (`vce()`, `robust`, `cluster()`, `hc2`, `hc3`,
/// `mse1`; a second one is `r(198)`) leaves the fitted line unchanged, but its cluster
/// variables restrict the estimation sample. A non-classical band is not implemented for
/// `lfitci` (checked by the caller, `r(199)`). `hascons` / `tsscons` are not implemented
/// (`r(199)`); anything else is `r(198)` like `regress`.
fn parse_estopts(
    session: &StataSession,
    arg: &str,
    kind: TwKind,
    fit: &mut FitOptions,
) -> Result<(), SessionError> {
    for o in parse_options(arg)? {
        let n = o.name.as_str();
        let any = |list: &[(&str, usize)]| list.iter().any(|(full, min)| opt_is(n, full, *min));
        if kind.is_fp() && opt_is(n, "degree", 3) {
            fit.degree = parse_count(&o)?;
        } else if kind.is_fp() && opt_is(n, "powers", 1) {
            // The straight line is always among the choices.
            fit.powers = numlist_arg(o.arg.as_deref())?;
            fit.powers.push(1.0);
            fit.powers.sort_by(f64::total_cmp);
            fit.powers.dedup();
        } else if kind.is_fp() && opt_is(n, "noconstant", 3) {
            return Err(not_yet("twoway fpfit,", "estopts(noconstant)"));
        } else if opt_is(n, "noconstant", 3) {
            fit.noconstant = true;
        } else if any(REGRESS_DISPLAY_OPTIONS) {
            // Changes only the regression table.
        } else if any(REGRESS_VCE_OPTIONS) {
            if fit.vce.is_some() {
                return Err(SessionError::runtime(
                    198,
                    "only one variance type may be specified",
                ));
            }
            let arg = o.arg.as_deref().unwrap_or("");
            if opt_is(n, "vce", 3) {
                parse_vce(session, arg, fit)?;
            } else if opt_is(n, "cluster", 2) {
                // `cluster(nosuch)` is r(198) in Stata 19.5 (`vce(cluster nosuch)` is r(111)).
                let vars = resolve_varlist(session.dataset(), arg, false)
                    .map_err(|_| SessionError::runtime(198, format!("cluster({arg}) invalid")))?;
                if vars.is_empty() {
                    return Err(SessionError::runtime(198, "cluster() invalid"));
                }
                fit.cluster_vars.extend(vars);
                fit.vce = Some("cluster".into());
            } else {
                let name = REGRESS_VCE_OPTIONS
                    .iter()
                    .find(|(full, min)| opt_is(n, full, *min))
                    .map_or(n, |(full, _)| *full);
                fit.vce = Some(name.to_string());
            }
        } else if opt_is(n, "hascons", 3) || opt_is(n, "tsscons", 3) {
            return Err(not_yet(
                "twoway",
                &format!("{}, estopts({})", kind.name(), arg.trim()),
            ));
        } else {
            return Err(SessionError::option_not_allowed(n));
        }
    }
    Ok(())
}

/// Consume an `lfit` / `lfitci` model option (`Ok(false)` when `opt` is not one).
fn take_fit_option(
    session: &StataSession,
    fit: &mut FitOptions,
    kind: TwKind,
    opt: &ParsedOption,
) -> Result<bool, SessionError> {
    let n = opt.name.as_str();
    let arg = opt.arg.as_deref();
    let ci = kind.is_ci();
    if opt_is(n, "estopts", 3) {
        parse_estopts(session, arg.unwrap_or(""), kind, fit)?;
    } else if kind.is_fp() && n == "estcmd" {
        if !opt_is(arg.unwrap_or("").trim(), "regress", 3) {
            return Err(not_yet("twoway fpfit,", "estcmd()"));
        }
    } else if kind.is_fp()
        && (opt_is(n, "range", 1)
            || opt_is(n, "predopts", 4)
            || matches!(n, "n" | "atobs" | "stdf" | "stdr"))
    {
        return Ok(false);
    } else if opt_is(n, "predopts", 4) {
        let words: Vec<String> = arg
            .unwrap_or("")
            .split_whitespace()
            .map(str::to_ascii_lowercase)
            .collect();
        if !words.iter().all(|w| w == "xb") {
            return Err(not_yet(
                "twoway",
                &format!("{}, predopts({})", kind.name(), arg.unwrap_or("").trim()),
            ));
        }
    } else if opt_is(n, "range", 1) {
        fit.range = Some(parse_range_pair(arg)?);
    } else if n == "n" {
        fit.n = Some(parse_count(opt)?);
    } else if n == "atobs" {
        fit.atobs = true;
    } else if ci && crate::estimation::result::is_level_option(n) {
        fit.level = crate::estimation::result::parse_level_option(arg)?;
    } else if ci && matches!(n, "stdp" | "stdf" | "stdr") {
        let se = match n {
            "stdp" => FitSe::Stdp,
            "stdf" => FitSe::Stdf,
            _ => FitSe::Stdr,
        };
        if fit.se.is_some_and(|old| old != se) {
            return Err(SessionError::runtime(
                198,
                "only one of stdp, stdf, and stdr is allowed",
            ));
        }
        fit.se = Some(se);
    } else if ci && opt_is(n, "ciplot", 3) {
        fit.ciplot = parse_ciplot(kind, arg)?;
    } else if ci && opt_is(n, "fitplot", 4) {
        fit.fitplot = parse_fitplot(kind, arg)?;
    } else if ci && n == "nofit" {
        fit.nofit = true;
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// Consume a `twoway function` option (`Ok(false)` when `opt` is not one).
fn take_function_option(
    session: &StataSession,
    f: &mut FunctionSpec,
    opt: &ParsedOption,
) -> Result<bool, SessionError> {
    let n = opt.name.as_str();
    let arg = opt.arg.as_deref();
    if opt_is(n, "range", 1) {
        let text = arg.unwrap_or("").trim();
        f.range = if is_name(text) {
            let var = lookup_variable(session, text)
                .ok_or_else(|| SessionError::runtime(111, format!("variable {text} not found")))?;
            FunctionRange::Var(var)
        } else {
            let (a, b) = parse_range_pair(arg)?;
            FunctionRange::Bounds(a, b)
        };
    } else if n == "n" {
        f.n = parse_count(opt)?;
    } else if opt_is(n, "droplines", 5) {
        return Err(not_yet("twoway", &format!("function, {n}()")));
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// Split `[name] = exp` of a `twoway function` (`None` name = plain `exp` or `= exp`).
fn split_function_body(body: &str) -> (Option<&str>, &str) {
    let b = body.as_bytes();
    let mut scan = Scan::new(body, 0);
    let mut depth = 0usize;
    while scan.i < b.len() {
        let at = scan.i;
        if scan.step() {
            match b[at] {
                b'(' | b'[' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b'=' if depth == 0 => {
                    let prev = at.checked_sub(1).map(|p| b[p]);
                    let next = b.get(at + 1).copied();
                    if next != Some(b'=') && !matches!(prev, Some(b'=' | b'!' | b'<' | b'>' | b'~'))
                    {
                        let lhs = body[..at].trim();
                        if lhs.is_empty() {
                            return (None, &body[at + 1..]);
                        }
                        if is_name(lhs) {
                            return (Some(lhs), &body[at + 1..]);
                        }
                        return (None, body);
                    }
                    if next == Some(b'=') {
                        scan.i += 1;
                    }
                }
                _ => {}
            }
        }
    }
    (None, body)
}

/// `expr` with every reference to the function argument `x` replaced by the number `x`.
fn substitute_x(expr: &Expr, x: f64) -> Expr {
    match expr {
        Expr::Ident(name) if name == "x" => Expr::Num(StataNum::from_f64(x)),
        Expr::Subscript { name, index } => Expr::Subscript {
            name: name.clone(),
            index: Box::new(substitute_x(index, x)),
        },
        Expr::Call { name, args } => Expr::Call {
            name: name.clone(),
            args: args.iter().map(|a| substitute_x(a, x)).collect(),
        },
        Expr::Unary { op, expr } => Expr::Unary {
            op: *op,
            expr: Box::new(substitute_x(expr, x)),
        },
        Expr::Binary { op, left, right } => Expr::Binary {
            op: *op,
            left: Box::new(substitute_x(left, x)),
            right: Box::new(substitute_x(right, x)),
        },
        other => other.clone(),
    }
}

/// `n` evenly spaced points on `[lo, hi]` (`[lo]` for `n = 1`).
fn linspace(lo: f64, hi: f64, n: usize) -> Vec<f64> {
    match n {
        0 => Vec::new(),
        1 => vec![lo],
        _ => (0..n)
            .map(|i| {
                if i + 1 == n {
                    hi
                } else {
                    lo + (hi - lo) * i as f64 / (n - 1) as f64
                }
            })
            .collect(),
    }
}

/// `f(x)` at every grid point (`None` = missing); a string result is `r(109)`. Like Stata
/// 19.5, grid point `i` is evaluated at observation `i` of the data, extended to `n`
/// observations when it has fewer (new observations are missing, `_N` is then `n`): variable
/// references, `_n` and `_N` follow the observation, so `y = x + g` adds `g[i]`.
fn eval_function_grid(
    session: &StataSession,
    expr: &Expr,
    xs: &[f64],
) -> Result<Vec<Option<f64>>, SessionError> {
    let extended;
    let session = if xs.len() > session.dataset().n_obs() {
        let mut copy = session.clone();
        copy.dataset_mut().set_obs(xs.len())?;
        extended = copy;
        &extended
    } else {
        session
    };
    xs.iter()
        .enumerate()
        .map(
            |(i, &x)| match eval_expr(&substitute_x(expr, x), session, Some(i))? {
                StataValue::Numeric(StataNum::Finite(v)) if v.is_finite() => Ok(Some(v)),
                StataValue::Numeric(_) => Ok(None),
                _ => Err(SessionError::runtime(109, "type mismatch")),
            },
        )
        .collect()
}

/// The exact OLS line of an `lfit` / `lfitci` sample, with what its bands need.
#[derive(Debug, Clone)]
struct LinearFit {
    slope: f64,
    intercept: f64,
    n: usize,
    /// Residual degrees of freedom (`n - k`, `k` the identified coefficients).
    df: f64,
    /// Residual variance `SSR / df` (NaN without residual degrees of freedom).
    s2: f64,
    xbar: f64,
    /// `sum (x - xbar)^2`, or `sum x^2` under `noconstant` (0 = x omitted).
    sxx: f64,
    noconstant: bool,
}

impl LinearFit {
    fn new(sample: &[(f64, f64)], noconstant: bool) -> Self {
        let n = sample.len();
        let nf = n as f64;
        let (slope, intercept, xbar, sxx, k) = if noconstant {
            let sxx: f64 = sample.iter().map(|(x, _)| x * x).sum();
            let sxy: f64 = sample.iter().map(|(x, y)| x * y).sum();
            if sxx > 0.0 {
                (sxy / sxx, 0.0, 0.0, sxx, 1.0)
            } else {
                (0.0, 0.0, 0.0, 0.0, 0.0)
            }
        } else {
            let (slope, intercept) = ols_line(sample.iter().copied());
            let xbar = if n > 0 {
                sample.iter().map(|p| p.0).sum::<f64>() / nf
            } else {
                0.0
            };
            let sxx: f64 = sample.iter().map(|p| (p.0 - xbar) * (p.0 - xbar)).sum();
            (
                slope,
                intercept,
                xbar,
                sxx,
                if sxx > 0.0 { 2.0 } else { 1.0 },
            )
        };
        let ssr: f64 = sample
            .iter()
            .map(|(x, y)| {
                let e = y - intercept - slope * x;
                e * e
            })
            .sum();
        let df = nf - k;
        Self {
            slope,
            intercept,
            n,
            df,
            s2: if df > 0.0 { ssr / df } else { f64::NAN },
            xbar,
            sxx,
            noconstant,
        }
    }

    fn predict(&self, x: f64) -> f64 {
        self.intercept + self.slope * x
    }

    /// Standard error of the linear prediction at `x` (`predict, stdp`).
    fn stdp(&self, x: f64) -> f64 {
        let leverage = if self.noconstant {
            if self.sxx > 0.0 {
                x * x / self.sxx
            } else {
                0.0
            }
        } else if self.sxx > 0.0 {
            1.0 / self.n as f64 + (x - self.xbar) * (x - self.xbar) / self.sxx
        } else {
            1.0 / self.n as f64
        };
        (self.s2 * leverage).sqrt()
    }

    /// `stdp`, `stdf` (`sqrt(stdp^2 + s^2)`) or `stdr` (`sqrt(s^2 - stdp^2)`) at `x`.
    fn se(&self, x: f64, kind: FitSe) -> f64 {
        let p = self.stdp(x);
        match kind {
            FitSe::Stdp => p,
            FitSe::Stdf => (p * p + self.s2).sqrt(),
            FitSe::Stdr => (self.s2 - p * p).sqrt(),
        }
    }
}

/// The points of a straight or quadratic fit.
struct FitSample {
    points: Vec<(f64, f64)>,
    /// With `estopts(vce(... c))`: the number of the cluster of each point, and how many there are.
    clusters: Option<(Vec<usize>, usize)>,
}

impl FitSample {
    /// Those of `rows` with an x and a y. `estopts(vce(cluster c))`, `estopts(vce(hc2 c))`:
    /// `regress` drops observations with a missing cluster variable.
    fn new(
        fit: &FitOptions,
        cluster_keys: &BTreeMap<String, Vec<KeyAtom>>,
        rows: &[usize],
        x: &[Option<f64>],
        y: &[Option<f64>],
    ) -> Result<Self, SessionError> {
        let keys = fit.cluster_vars.iter().map(|v| {
            (cluster_keys.get(v))
                .ok_or_else(|| SessionError::runtime(111, format!("variable {v} not found")))
        });
        let keys = keys.collect::<Result<Vec<_>, _>>()?;
        let mut points = Vec::with_capacity(rows.len());
        let Some(first) = keys.first() else {
            points.extend(rows.iter().filter_map(|&r| Some((x[r]?, y[r]?))));
            let clusters = None;
            return Ok(Self { points, clusters });
        };
        let mut atoms: Vec<&KeyAtom> = Vec::with_capacity(rows.len());
        for &r in rows {
            if let (Some(x), Some(y)) = (x[r], y[r])
                && keys.iter().all(|key| !key[r].is_missing())
            {
                points.push((x, y));
                atoms.push(&first[r]);
            }
        }
        let clusters = Some(dense_cluster_ids(&atoms));
        Ok(Self { points, clusters })
    }

    fn xs(&self) -> impl Iterator<Item = f64> + Clone + '_ {
        self.points.iter().map(|p| p.0)
    }

    /// The variances of the coefficients by `vce(hc2 c)` or `vce(hc3 c)`, and the degrees of
    /// freedom of a band.
    fn clustered(
        &self,
        kind: Option<smooth::ClusterHc>,
        design: impl Fn(f64) -> Vec<f64>,
        predict: impl Fn(f64) -> f64,
    ) -> Option<(Vec<f64>, f64)> {
        let (ids, count) = self.clusters.as_ref()?;
        let design: Vec<Vec<f64>> = self.xs().map(design).collect();
        let errors = self.points.iter().map(|&(x, y)| y - predict(x));
        let errors: Vec<f64> = errors.collect();
        let v = smooth::cluster_hc_vce(&design, &errors, ids, *count, kind?)?;
        Some((v, count.saturating_sub(1) as f64))
    }
}

/// A straight or quadratic fit of one plot in one panel, with the points where it is drawn.
struct SampleFit<F> {
    n: usize,
    grid: Vec<f64>,
    fit: F,
    /// See [`FitSample::clustered`].
    clustered: Option<(Vec<f64>, f64)>,
}

/// The weights of the smoothers of a graph. A variable is read once.
#[derive(Default)]
struct SmootherWeights {
    known: RefCell<BTreeMap<String, Rc<standalone::LpolyWeights>>>,
}

impl SmootherWeights {
    fn of(
        &self,
        session: &StataSession,
        weight: Option<&(String, String)>,
    ) -> Result<Rc<standalone::LpolyWeights>, SessionError> {
        let read = || standalone::LpolyWeights::new(session, weight).map(Rc::new);
        let Some((kind, exp)) = weight.filter(|w| session.dataset().variable(&w.1).is_some())
        else {
            return read();
        };
        let name = format!("{kind} {exp}");
        if let Some(known) = self.known.borrow().get(&name) {
            return Ok(Rc::clone(known));
        }
        let new = read()?;
        self.known.borrow_mut().insert(name, Rc::clone(&new));
        Ok(new)
    }
}

/// A local polynomial of one plot in one panel, with its band if it has one.
struct LocalFit {
    /// `r(N)`: with frequency weights their sum.
    n: f64,
    h: f64,
    pwidth: f64,
    grid: Vec<f64>,
    /// The value and its standard error at each point of the grid.
    values: Vec<(Option<f64>, Option<f64>)>,
}

impl LocalFit {
    fn new(
        session: &StataSession,
        (rows, n): standalone::WeightedLpolySample,
        options: &SmoothOptions,
        band: bool,
    ) -> Self {
        let sample: Vec<(f64, f64, f64)> = rows.iter().map(|&(_, x, y, w)| (x, y, w)).collect();
        let (degree, kernel) = (options.degree, options.kernel);
        let (mut h, mut pwidth) = (f64::NAN, f64::NAN);
        let mut grid = Vec::new();
        if sample.len() >= 2 {
            let rule_of_thumb =
                LazyCell::new(|| smooth::lpoly_rot_bandwidth_weighted(&sample, degree, kernel));
            h = (options.bwidth).unwrap_or_else(|| rule_of_thumb.unwrap_or(f64::NAN));
            if band {
                let default = || rule_of_thumb.map_or(f64::NAN, smooth::default_pilot_width);
                pwidth = options.pwidth.unwrap_or_else(default);
            }
            let xs = sample.iter().map(|p| p.0);
            let (lo, hi) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            });
            grid = linspace(lo, hi, session.dataset().n_obs().min(LPOLY_GRID_MAX));
        }
        let widths = (h, band.then_some(pwidth));
        let threads = session.processors();
        let values = smooth::lpoly_at_all(&sample, &grid, widths, degree, kernel, threads);
        Self {
            n,
            h,
            pwidth,
            grid,
            values,
        }
    }
}

/// Map a slice of cluster keys to dense 0-based cluster IDs `(ids, n_clusters)`.
fn dense_cluster_ids(keys: &[&KeyAtom]) -> (Vec<usize>, usize) {
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by(|&a, &b| keys[a].cmp_key(keys[b]));
    let mut ids = vec![0usize; keys.len()];
    let mut count = 0usize;
    let mut prev: Option<&KeyAtom> = None;
    for idx in order {
        let k = keys[idx];
        if prev.is_none_or(|p| p.cmp_key(k) != Ordering::Equal) {
            count += 1;
            prev = Some(k);
        }
        ids[idx] = count - 1;
    }
    (ids, count)
}

/// Quadratic form `z' V z` for a row-major `k x k` matrix `v` and length-`k` vector `z`.
fn quad_form_mat(v: &[f64], z: &[f64]) -> f64 {
    let k = z.len();
    let mut total = 0.0;
    for i in 0..k {
        for j in 0..k {
            total += z[i] * v[i * k + j] * z[j];
        }
    }
    total
}

/// A fit by `regress`, for weights, a robust or clustered band, or a fractional polynomial.
/// Empty where `regress` has no sample.
#[derive(Debug, Clone, Default)]
struct RegressFit {
    /// The estimation sample and its x.
    rows: Vec<usize>,
    xs: Vec<f64>,
    /// The terms are powers of `(x + shift) / scale`, some times `ln x`, less their means: a band
    /// at an x far from 0 would otherwise be the small difference of large numbers.
    powers: Vec<(f64, i32)>,
    shift: f64,
    scale: f64,
    means: Vec<f64>,
    b: Vec<f64>,
    v: Vec<f64>,
    df: f64,
    rss: f64,
}

impl RegressFit {
    /// The fit of `cmd` on `rows`. Black-box Stata 19.5: a fractional polynomial has the powers
    /// with the smallest residual sum of squares, for an x moved above 0 by its smallest gap.
    fn new(
        session: &StataSession,
        cmd: &PlotCmd,
        rows: &[usize],
        x: &[Option<f64>],
    ) -> Result<Self, SessionError> {
        let mut copy = session.clone();
        copy.set_output_enabled(false);
        let quadratic = matches!(cmd.kind, TwKind::Qfit | TwKind::Qfitci);
        let mut line = Self {
            powers: vec![(1.0, 0)],
            scale: 1.0,
            ..Self::default()
        };
        line.run(&mut copy, cmd, rows, x)?;
        // Again on the sample alone: the x of the other rows must not move the means.
        let rows = line.rows.clone();
        line.powers.extend(quadratic.then_some((2.0, 0)));
        if !rows.is_empty() {
            line.run(&mut copy, cmd, &rows, x)?;
        }
        let mut sorted = line.xs.clone();
        sorted.sort_by(f64::total_cmp);
        sorted.dedup();
        if !cmd.kind.is_fp() || sorted.len() < 2 {
            return Ok(line);
        }
        let (lo, hi) = (sorted[0], sorted[sorted.len() - 1]);
        if lo <= 0.0 {
            let gaps = sorted.windows(2).map(|pair| pair[1] - pair[0]);
            line.shift = gaps.fold(f64::INFINITY, f64::min) - lo;
        }
        line.scale = 10f64.powi((hi - lo).log10() as i32);
        let powers = &cmd.fit.powers;
        if cmd.fit.degree > 4 || powers.len() > 9 {
            return Err(not_yet("twoway fpfit,", "estopts() with many powers"));
        }
        let mut best: Option<Self> = None;
        // Every choice of `degree` powers, a power more than once included.
        let mut choice = vec![0; cmd.fit.degree];
        loop {
            let mut fit = line.clone();
            let logs = |k: usize| choice[..k].iter().filter(|&&i| i == choice[k]).count() as i32;
            fit.powers = (0..choice.len())
                .map(|k| (powers[choice[k]], logs(k)))
                .collect();
            fit.run(&mut copy, cmd, &rows, x)?;
            if best.as_ref().is_none_or(|best| fit.rss < best.rss) {
                best = Some(fit);
            }
            let Some(k) = choice.iter().rposition(|&i| i + 1 < powers.len()) else {
                return Ok(best.unwrap_or(line));
            };
            let next = choice[k] + 1;
            choice[k..].fill(next);
        }
    }

    /// Estimate the model with `self.powers`. Black-box Stata 19.5: the term that varies most
    /// comes first, and a term is left out if at most 1e-9 of its sum of squares is its own.
    fn run(
        &mut self,
        copy: &mut StataSession,
        cmd: &PlotCmd,
        rows: &[usize],
        x: &[Option<f64>],
    ) -> Result<(), SessionError> {
        let at: Vec<(usize, f64)> = rows.iter().filter_map(|&r| Some((r, x[r]?))).collect();
        self.means = vec![0.0; self.powers.len()];
        let mut terms = vec![Vec::with_capacity(at.len()); self.powers.len()];
        for &(_, x) in &at {
            terms
                .iter_mut()
                .zip(self.terms(x))
                .for_each(|(t, v)| t.push(v));
        }
        let dot = |a: &[f64], b: &[f64]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f64>();
        let center = |(&power, mut column): (&(f64, i32), Vec<f64>)| {
            let mean = column.iter().sum::<f64>() / column.len() as f64;
            let mean = if cmd.fit.noconstant { 0.0 } else { mean };
            column.iter_mut().for_each(|v| *v -= mean);
            (dot(&column, &column), power, mean, column)
        };
        let mut terms: Vec<_> = self.powers.iter().zip(terms).map(center).collect();
        terms.sort_by(|a, b| b.0.total_cmp(&a.0));
        let (mut columns, mut own, mut kept) = (Vec::new(), Vec::<Vec<f64>>::new(), Vec::new());
        for (size, power, mean, column) in terms {
            let mut rest = column.clone();
            for other in &own {
                let slope = dot(&rest, other) / dot(other, other);
                let pairs = rest.iter_mut().zip(other);
                pairs.for_each(|(v, o)| *v -= slope * o);
            }
            if own.is_empty() || dot(&rest, &rest) > 1e-9 * size {
                kept.push((power, mean));
                columns.push(column);
                own.push(rest);
            }
        }
        (self.powers, self.means) = kept.into_iter().unzip();
        let mut call = cmd.vars[0].clone();
        for (k, column) in columns.into_iter().enumerate() {
            let name = format!("__twoway_term{k}");
            call += &format!(" {name}");
            if copy.dataset().variable(&name).is_some() {
                copy.dataset_mut().remove_variable(&name)?;
            }
            let mut cells = vec![PackedDouble::from_f64_lossy(f64::NAN); x.len()];
            for (&(row, _), value) in at.iter().zip(column) {
                cells[row] = PackedDouble::from_f64_lossy(value);
            }
            let data = ColumnData::Double(cells.into_iter().collect());
            copy.dataset_mut()
                .add_variable(StataVariable::new(name, data))?;
        }
        if let Some((kind, exp)) = &cmd.weight {
            call += &format!(" [{kind}={exp}]");
        }
        call += [",", ", noconstant"][usize::from(cmd.fit.noconstant)];
        if let Some(vce @ ("robust" | "cluster" | "hc2" | "hc3")) = cmd.fit.vce.as_deref() {
            call += &format!(" vce({vce} {})", cmd.fit.cluster_vars.join(" "));
        }
        if let Err(err) = crate::estimation::ols_direct::exec_regress(copy, &call) {
            // Black-box Stata 19.5: the plot is then empty.
            let empty = matches!(err.rc(), 402 | 2000 | 2001);
            return if empty { Ok(()) } else { Err(err) };
        }
        let store = copy.e_returns();
        if let Some((b, v, df)) = estimation_matrices(store, None) {
            [self.b, self.v] = [Some(b), v].map(|matrix| {
                let cell = |m: &StataMatrix, i| cell_value(m, 0, i).unwrap_or(f64::NAN);
                let cells = matrix.map(|m| (0..m.values.len()).map(|i| cell(&m, i)).collect());
                cells.unwrap_or_default()
            });
            self.df = df.unwrap_or(f64::NAN);
        }
        self.rss = match store.get_scalar("rss") {
            Some(StataScalar::Float(rss)) => *rss,
            _ => f64::NAN,
        };
        let sample = copy.e_sample().unwrap_or_default();
        let used = |row: &&usize| sample.get(**row).copied().unwrap_or(false);
        self.rows = rows.iter().filter(used).copied().collect();
        self.xs = self.rows.iter().filter_map(|&r| x[r]).collect();
        Ok(())
    }

    /// Black-box Stata 19.5: the power 0 is `ln x`, and a repeated power has another factor
    /// `ln x` each time.
    fn terms(&self, x: f64) -> Vec<f64> {
        let x = (x + self.shift) / self.scale;
        let term = |&(power, logs): &(f64, i32)| {
            let term = if power == 0.0 { x.ln() } else { x.powf(power) };
            term * x.ln().powi(logs)
        };
        let terms = self.powers.iter().map(term);
        terms.zip(&self.means).map(|(v, mean)| v - mean).collect()
    }

    /// The fitted value at `x`, and its standard error of type `se`.
    fn at(&self, x: f64, se: FitSe) -> (f64, f64) {
        let mut z = self.terms(x);
        z.resize(self.b.len(), 1.0);
        let var = quad_form_mat(&self.v, &z);
        let s2 = self.rss / self.df;
        let var = match se {
            FitSe::Stdp => var,
            FitSe::Stdf => s2 + var,
            FitSe::Stdr => s2 - var,
        };
        let value = z.iter().zip(&self.b).map(|(z, b)| z * b).sum();
        (value, var.sqrt())
    }
}

/// Evaluation points of an `lfit` / `lfitci`: the sorted observed x (`atobs`), else `n()`
/// evenly spaced points over `range()` or the sample's x extent. `lfit` defaults to
/// [`LFIT_DEFAULT_N`] and `lfitci` to [`LFITCI_DEFAULT_N`] points; `n(1)` plots nothing
/// (Stata 19.5).
fn fit_grid(
    fit: &FitOptions,
    default_n: usize,
    mut xs: impl Iterator<Item = f64> + Clone,
) -> Vec<f64> {
    if xs.clone().next().is_none() {
        return Vec::new();
    }
    if fit.atobs {
        let mut v: Vec<f64> = xs.collect();
        sort_numbers(&mut v);
        return v;
    }
    let (lo, hi) = fit.range.unwrap_or_else(|| {
        xs.by_ref()
            .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
                (lo.min(x), hi.max(x))
            })
    });
    match fit.n.unwrap_or(default_n) {
        0 | 1 => Vec::new(),
        n => linspace(lo, hi, n),
    }
}

/// `95`, `99.5`: a confidence level as Stata prints it in a legend.
fn fmt_level(level: f64) -> String {
    if level.fract() == 0.0 {
        format!("{level:.0}")
    } else {
        let s = format!("{level:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// Clause kind inside a `twoway` plot segment after comma splitting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum OptClauseKind {
    /// Plot-level options (accepts plot options and graph options).
    PlotOpts,
    /// Twoway-level tail clause started by a whitespace-preceded comma while in options
    /// (accepts plot-local `if`/`in`/`[weight]` and graph-level options only).
    GraphTail,
}

/// Split a `twoway` plot segment across top-level commas using Stata 19.5's 2-bit comma grammar:
///
/// Black-box Stata 19.5 (identical for regular and immediate plots, standalone, `||`, and `(...)`):
/// - Starts in `Main` (`in_opts = false`, `on_graph_tail = false`).
/// - On a top-level comma at byte `c`:
///   - When `!in_opts`, transitions to `in_opts = true` (entering `PlotOpts` or `GraphTail`
///     according to `on_graph_tail`).
///   - When `in_opts` and the comma is preceded by space or tab (` ,`), flips
///     `on_graph_tail = !on_graph_tail` while staying in options (`opts , graph_opts` enters
///     `GraphTail`; a second spaced comma ` , plot_opts` returns to `PlotOpts`).
///   - When `in_opts` and the comma is attached (`opts, more_main` or `,, more_main`), sets
///     `in_opts = false` to resume the main clause (varlist / coordinates / `if` / `in` / weight).
fn split_plot_segment_clauses(segment: &str) -> (String, Vec<(OptClauseKind, String)>) {
    let b = segment.as_bytes();
    let mut commas = Vec::new();
    let mut paren = 0usize;
    let mut bracket = 0usize;
    let mut in_q = false;
    let mut cdepth = 0usize;
    let mut i = 0usize;
    while i < b.len() {
        if !in_q && b[i] == b'`' && i + 1 < b.len() && b[i + 1] == b'"' {
            cdepth += 1;
            i += 2;
            continue;
        }
        if cdepth > 0 && b[i] == b'"' && i + 1 < b.len() && b[i + 1] == b'\'' {
            cdepth -= 1;
            i += 2;
            continue;
        }
        if cdepth == 0 && b[i] == b'"' {
            in_q = !in_q;
            i += 1;
            continue;
        }
        if !in_q && cdepth == 0 {
            match b[i] {
                b'(' => paren += 1,
                b')' => paren = paren.saturating_sub(1),
                b'[' => bracket += 1,
                b']' => bracket = bracket.saturating_sub(1),
                b',' if paren == 0 && bracket == 0 => commas.push(i),
                _ => {}
            }
        }
        i += 1;
    }
    if commas.is_empty() {
        return (segment.to_string(), Vec::new());
    }

    let mut main_parts: Vec<&str> = Vec::new();
    let mut opt_clauses: Vec<(OptClauseKind, String)> = Vec::new();
    let mut in_opts = false;
    let mut on_graph_tail = false;
    let mut prev = 0usize;
    fn push_slice<'a>(
        slice: &'a str,
        in_opts: bool,
        on_graph_tail: bool,
        main_parts: &mut Vec<&'a str>,
        opt_clauses: &mut Vec<(OptClauseKind, String)>,
    ) {
        let trimmed = slice.trim();
        if trimmed.is_empty() {
            return;
        }
        if !in_opts {
            main_parts.push(trimmed);
        } else if on_graph_tail {
            opt_clauses.push((OptClauseKind::GraphTail, trimmed.to_string()));
        } else {
            opt_clauses.push((OptClauseKind::PlotOpts, trimmed.to_string()));
        }
    }
    for &c in &commas {
        push_slice(
            &segment[prev..c],
            in_opts,
            on_graph_tail,
            &mut main_parts,
            &mut opt_clauses,
        );
        let is_spaced = c > 0 && matches!(b[c - 1], b' ' | b'\t');
        if !in_opts {
            in_opts = true;
        } else if is_spaced {
            on_graph_tail = !on_graph_tail;
        } else {
            in_opts = false;
        }
        prev = c + 1;
    }
    push_slice(
        &segment[prev..],
        in_opts,
        on_graph_tail,
        &mut main_parts,
        &mut opt_clauses,
    );
    (main_parts.join(" "), opt_clauses)
}

/// Split a `GraphTail` clause into top-level whitespace-separated tokens, keeping quoted strings,
/// parenthesized groups, and bracketed subscripts intact.
fn split_top_level_tokens(s: &str) -> Result<Vec<&str>, SessionError> {
    let b = s.as_bytes();
    let mut tokens = Vec::new();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        let mut paren = 0usize;
        let mut bracket = 0usize;
        let mut in_q = false;
        let mut cdepth = 0usize;
        while i < b.len() {
            if !in_q && b[i] == b'`' && i + 1 < b.len() && b[i + 1] == b'"' {
                cdepth += 1;
                i += 2;
                continue;
            }
            if cdepth > 0 && b[i] == b'"' && i + 1 < b.len() && b[i + 1] == b'\'' {
                cdepth -= 1;
                i += 2;
                continue;
            }
            if cdepth == 0 && b[i] == b'"' {
                in_q = !in_q;
                i += 1;
                continue;
            }
            if !in_q && cdepth == 0 {
                match b[i] {
                    b'(' => paren += 1,
                    b')' => {
                        if paren == 0 {
                            return Err(SessionError::runtime(198, "unmatched )"));
                        }
                        paren -= 1;
                    }
                    b'[' => bracket += 1,
                    b']' => {
                        if bracket == 0 {
                            return Err(SessionError::runtime(198, "unmatched ]"));
                        }
                        bracket -= 1;
                    }
                    c if c.is_ascii_whitespace() && paren == 0 && bracket == 0 => break,
                    _ => {}
                }
            }
            i += 1;
        }
        if in_q || cdepth > 0 || paren > 0 || bracket > 0 {
            return Err(SessionError::runtime(198, "invalid syntax"));
        }
        tokens.push(&s[start..i]);
    }
    Ok(tokens)
}

fn graph_tail_token_ends_with_op(tok: &str) -> bool {
    tok.as_bytes().last().is_some_and(|&c| {
        matches!(
            c,
            b'=' | b'!' | b'~' | b'<' | b'>' | b'&' | b'|' | b'+' | b'-' | b'*' | b'/' | b'^'
        )
    })
}

fn graph_tail_token_starts_with_binop(tok: &str, next: Option<&str>) -> bool {
    if matches!(tok, "!" | "~") {
        return next.is_some_and(|n| n.starts_with('='));
    }
    tok.as_bytes().first().is_some_and(|&c| {
        matches!(
            c,
            b'=' | b'<' | b'>' | b'&' | b'|' | b'+' | b'-' | b'*' | b'/' | b'^'
        )
    }) || tok.starts_with("!=")
        || tok.starts_with("~=")
}

/// Parse a `GraphTail` clause (from a whitespace-preceded comma inside a plot segment):
/// accepts plot-local `if`/`in`/`[weight]` and graph-level options (`gopts.take`) in any order,
/// rejecting duplicate qualifiers, varnames, and plot-only options with `r(198)`.
fn parse_graph_tail_clause(
    clause: &str,
    gopts: &mut GraphOptions,
    if_expr: &mut Option<String>,
    in_range: &mut Option<InRange>,
    weight: &mut Option<(String, String)>,
) -> Result<(), SessionError> {
    let (body, tail_weight) = split_weight(clause)?;
    if let Some(w) = tail_weight {
        if weight.is_some() {
            return Err(SessionError::runtime(
                198,
                "weights may not be specified more than once",
            ));
        }
        *weight = Some(w);
    }
    let tokens = split_top_level_tokens(&body)?;
    let mut i = 0usize;
    let mut opt_buf: Vec<&str> = Vec::new();
    while i < tokens.len() {
        let tok = tokens[i];
        let attached_if = tok
            .strip_prefix("if")
            .filter(|rest| rest.starts_with(['(', '!', '~', '-', '+', '"', '`']));
        if tok == "if" || attached_if.is_some() {
            gopts.take_all(&std::mem::take(&mut opt_buf).join(" "))?;
            if if_expr.is_some() {
                return Err(SessionError::runtime(
                    198,
                    "if may not be specified more than once",
                ));
            }
            let mut parts: Vec<&str> = Vec::new();
            let mut need_operand = true;
            if let Some(rest) = attached_if {
                parts.push(rest);
                need_operand = graph_tail_token_ends_with_op(rest);
                i += 1;
            } else {
                i += 1;
            }
            while i < tokens.len() {
                let t = tokens[i];
                if need_operand || graph_tail_token_starts_with_binop(t, tokens.get(i + 1).copied())
                {
                    parts.push(t);
                    need_operand = graph_tail_token_ends_with_op(t);
                    i += 1;
                } else {
                    break;
                }
            }
            if parts.is_empty() {
                return Err(SessionError::runtime(198, "if: expression required"));
            }
            *if_expr = Some(parts.join(" "));
        } else if tok == "in" {
            gopts.take_all(&std::mem::take(&mut opt_buf).join(" "))?;
            if in_range.is_some() {
                return Err(SessionError::runtime(
                    198,
                    "in may not be specified more than once",
                ));
            }
            i += 1;
            if i >= tokens.len() {
                return Err(SessionError::runtime(198, "in: range required"));
            }
            let mut range_parts = vec![tokens[i]];
            i += 1;
            if range_parts[0].ends_with('/') && i < tokens.len() {
                range_parts.push(tokens[i]);
                i += 1;
            } else if i < tokens.len() && tokens[i].starts_with('/') {
                range_parts.push(tokens[i]);
                i += 1;
                if range_parts.last().is_some_and(|p| p.ends_with('/')) && i < tokens.len() {
                    range_parts.push(tokens[i]);
                    i += 1;
                }
            }
            let range_cmd = format!("in {}", range_parts.join(""));
            let (leftover, _, parsed_in) = extract_if_in(&range_cmd)?;
            if !leftover.trim().is_empty() || parsed_in.is_none() {
                return Err(SessionError::runtime(198, "in: invalid range"));
            }
            *in_range = parsed_in;
        } else {
            opt_buf.push(tok);
            i += 1;
        }
    }
    gopts.take_all(&opt_buf.join(" "))
}

/// Evaluate one coordinate token for `twoway scatteri` / `twoway pci`.
fn eval_immediate_coord(session: &StataSession, tok: &str) -> Result<f64, SessionError> {
    if tok == "." {
        return Ok(f64::NAN);
    }
    match crate::runtime::expr::eval_scalar_expr(session, tok)? {
        crate::session::StataScalar::Float(v) => Ok(v),
        crate::session::StataScalar::Missing(_) => Ok(f64::NAN),
        _ => Err(SessionError::syntax(format!(
            "invalid immediate coordinate `{tok}`"
        ))),
    }
}

/// A plot of `twoway`, cut into its parts.
struct PlotParts {
    /// The whole plot, for messages.
    segment: String,
    kind: TwKind,
    word: String,
    /// The variables, the function or the coordinates.
    list: String,
    if_expr: Option<String>,
    in_range: Option<InRange>,
    weight: Option<(String, String)>,
    options: Vec<(OptClauseKind, String)>,
}

/// The conditions for all plots of `twoway`, and the options with the number of plots before them.
type TwowayTail = (String, Vec<(usize, String)>);
type TwowayParts = (Vec<Result<PlotParts, SessionError>>, TwowayTail);

/// Cut `rest` into plots and each plot into its parts. The time-series operators in the lists of
/// variables become the names of temporary columns, which are returned too. Conditions, weights
/// and options stay as they are: `L.x-x` is a difference there, and a list here.
fn read_twoway(
    session: &StataSession,
    rest: &str,
) -> Result<(TwowayParts, Vec<String>), SessionError> {
    let (segments, tail) = split_twoway(rest)?;
    let mut columns = Vec::new();
    let mut plots = Vec::with_capacity(segments.len());
    for segment in &segments {
        // A plot that cannot be read is an error in its turn, after those before it.
        let mut plot = split_plot(segment);
        if let Ok(plot) = &mut plot
            && !matches!(plot.kind, TwKind::Function | TwKind::Scatteri | TwKind::Pci)
        {
            let (list, new) = ts_ops::rewrite_ts_list(session.dataset(), &plot.list)?;
            if !new.is_empty() && matches!(plot.kind, TwKind::Histogram | TwKind::Kdensity) {
                let message = "time-series operators not allowed";
                plots.push(Err(SessionError::runtime(101, message)));
                continue;
            }
            plot.list = list;
            columns.extend(new);
        }
        plots.push(plot);
    }
    Ok(((plots, tail), columns))
}

fn split_plot(segment: &str) -> Result<PlotParts, SessionError> {
    let (raw_main, _) = split_options(segment);
    let (word_peek, _) = split_first_word(raw_main);
    if word_peek.is_empty() {
        return Err(SessionError::syntax("twoway: plot type required"));
    }
    if find_pipes(segment, 0).is_some() {
        return Err(SessionError::syntax("twoway: || within a plot"));
    }
    let kind = TwKind::parse(word_peek)?;
    let (reloc_main, options) = split_plot_segment_clauses(segment);
    let (word, body) = split_first_word(&reloc_main);
    let (body, weight) = if matches!(kind, TwKind::Function | TwKind::Scatteri | TwKind::Pci) {
        // Immediate coordinate plots strip empty `[]` and detect canonical `[weight]` clauses
        // (rejected post-`opt_clauses` alongside `GraphTail` weights), while leaving trailing
        // non-weight bracket tokens (`[bogus]`, `[1]`, `[AW=wv]`) as trailing label tokens.
        split_weight_immediate(body)?
    } else {
        // Black-box Stata 19.5: `twoway` validates `[weight]` clause syntax first (`r(198)` on
        // malformed/duplicate/unclosed brackets, including on `twoway lowess`), then rejects
        // syntactically valid weights on `lowess` with `r(101)` (while ignoring empty `[]`).
        split_weight(body)?
    };
    let (list, if_expr, in_range) = extract_if_in(&body)?;
    Ok(PlotParts {
        segment: segment.to_string(),
        kind,
        word: word.to_string(),
        list,
        if_expr,
        in_range,
        weight,
        options,
    })
}

fn parse_plot(
    session: &StataSession,
    plot: PlotParts,
    gopts: &mut GraphOptions,
) -> Result<PlotCmd, SessionError> {
    let PlotParts {
        segment,
        mut kind,
        word,
        list: varlist,
        mut if_expr,
        mut in_range,
        mut weight,
        options: opt_clauses,
    } = plot;
    let (segment, declared) = (segment.as_str(), kind);
    let mut function = None;
    let mut scatteri_points: Vec<(f64, f64)> = Vec::new();
    let mut scatteri_labels = Vec::new();
    let vars = if matches!(kind, TwKind::Scatteri | TwKind::Pci) {
        // `twoway scatteri y1 x1 ...` / `twoway pci y1 x1 y2 x2 ...`
        // Black-box Stata 19.5:
        // - `scatteri` requires >= 1 complete (y, x) pair; a single leftover trailing token after
        //   >= 1 pair (e.g. `1 2 4 6 foo` or attached `, mcolor(red), recast(line)`) is accepted.
        // - `pci` requires >= 1 complete (y1, x1, y2, x2) quadruple; trailing leftover tokens
        //   after >= 1 complete quadruple are ignored.
        let raw_tokens = super::split_closed_tokens(varlist.trim())?;
        let tokens: Vec<&str> = raw_tokens
            .iter()
            .map(|t| t.trim())
            .filter(|t| {
                let is_quoted = (t.starts_with('"') && t.ends_with('"'))
                    || (t.starts_with("`\"") && t.ends_with("\"'"));
                let is_clockpos = t.starts_with('(') && t.ends_with(')');
                !(t.is_empty() || is_quoted || is_clockpos)
            })
            .collect();
        let mut nums: Vec<f64> = Vec::new();
        if kind == TwKind::Scatteri {
            for (idx, &t) in tokens.iter().enumerate() {
                if nums.len().is_multiple_of(2) && idx + 1 == tokens.len() && nums.len() >= 2 {
                    break;
                }
                let val = eval_immediate_coord(session, t).map_err(|_| {
                    SessionError::syntax(format!("twoway scatteri: invalid coordinate `{t}`"))
                })?;
                nums.push(val);
            }
            if nums.len() < 2 || !nums.len().is_multiple_of(2) {
                return Err(SessionError::syntax(
                    "twoway scatteri requires y x coordinate pairs",
                ));
            }
        } else {
            for &t in &tokens {
                match eval_immediate_coord(session, t) {
                    Ok(val) => nums.push(val),
                    Err(_) if nums.len() >= 4 => break,
                    Err(_) => {
                        return Err(SessionError::syntax(format!(
                            "twoway pci: invalid coordinate `{t}`"
                        )));
                    }
                }
            }
            if nums.len() < 4 {
                return Err(SessionError::syntax(
                    "twoway pci requires y1 x1 y2 x2 coordinate quadruples",
                ));
            }
            nums.truncate((nums.len() / 4) * 4);
        }
        // After the two numbers of a point: `(hour)` and `"text"`.
        let mut labels = vec![(String::new(), None); nums.len() / 2];
        let mut read = 0;
        for token in raw_tokens
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
        {
            let of_point = (read / 2_usize).checked_sub(1);
            let label = of_point.and_then(|k| labels.get_mut(k));
            match (
                label,
                token.strip_prefix('(').and_then(|t| t.strip_suffix(')')),
            ) {
                (Some(label), Some(hour)) => {
                    let hour = hour.trim().parse().ok();
                    // Black-box Stata 19.5: a number from 0 to 12, of which 6.5 is twelve o'clock.
                    label.1 = hour.filter(|hour| (0.0..=12.0).contains(hour));
                    if label.1.is_none() {
                        return Err(SessionError::syntax(
                            "twoway scatteri: invalid clock position",
                        ));
                    }
                }
                (Some(label), None) if token.starts_with(['"', '`']) => {
                    label.0 = strip_enclosing_quotes(token).to_string();
                }
                _ => read += 1,
            }
        }
        for (pair, label) in nums.chunks_exact(2).zip(labels) {
            let (y, x) = (pair[0], pair[1]);
            if x.is_finite() && y.is_finite() {
                scatteri_points.push((x, y));
                scatteri_labels.push(label);
            }
        }
        Vec::new()
    } else if kind == TwKind::Function {
        let text = varlist.trim();
        // Black-box Stata 19.5: `= exp` (no name) is r(198); `name =` with nothing after it,
        // like an expression cut off after an operator (`x +`), is r(111).
        if text.starts_with('=') {
            return Err(SessionError::syntax("twoway function: invalid syntax"));
        }
        let (name, expr_text) = split_function_body(text);
        let expr_text = expr_text.trim();
        if expr_text.is_empty() {
            return Err(SessionError::runtime(
                if name.is_some() { 111 } else { 100 },
                "twoway function: expression required",
            ));
        }
        let expr = parse_expr(expr_text).map_err(|err| {
            if expr_text.ends_with(['+', '-', '*', '/', '^', '&', '|', '<', '>', '=', '!', '~']) {
                SessionError::runtime(111, "twoway function: incomplete expression")
            } else {
                err
            }
        })?;
        function = Some(FunctionSpec {
            name: name.unwrap_or("y").to_string(),
            expr,
            range: FunctionRange::Bounds(0.0, 1.0),
            n: FUNCTION_DEFAULT_N,
        });
        Vec::new()
    } else {
        let mut vars = resolve_operands(session, &varlist)?;
        if word.eq_ignore_ascii_case("tsline") || word.eq_ignore_ascii_case("tsrline") {
            let tvar = session
                .dataset()
                .characteristics()
                .get(&("_dta".to_string(), "_TStvar".to_string()))
                .cloned()
                .ok_or_else(|| SessionError::runtime(111, "time variable not set; use tsset"))?;
            vars.push(tvar);
        }
        vars
    };
    let mut cmd = PlotCmd {
        kind,
        vars,
        qualifier: String::new(),
        if_expr: None,
        in_range: None,
        weight: None,
        markers: MarkerOptions::default(),
        is_ts: ["tsline", "tsrline"].contains(&word.to_ascii_lowercase().as_str()),
        sort_by: None,
        bar_width: None,
        is_spanning: false,
        base: 0.0,
        has_base: false,
        fit: FitOptions::default(),
        function,
        scatteri_points,
        scatteri_labels,
        view: None,
        smooth: SmoothOptions::default(),
        yaxis: vec![1],
        xaxis: vec![1],
        horizontal: false,
        vertical: false,
        nodropbase: false,
        line_width: None,
        line_pattern: None,
    };
    if word == "pccapsym" {
        cmd.view = Some(TwKind::Connected);
    }
    let mut recast: Option<String> = None;
    let (mut has_barwidth, mut has_bartype) = (false, false);
    for (clause_kind, clause_text) in &opt_clauses {
        if *clause_kind == OptClauseKind::GraphTail {
            parse_graph_tail_clause(clause_text, gopts, &mut if_expr, &mut in_range, &mut weight)?;
            continue;
        }
        for opt in graph_options(clause_text)? {
            let names = !matches!(
                declared,
                TwKind::Histogram | TwKind::Function | TwKind::Scatteri | TwKind::Pci
            );
            if cmd.markers.take(session, &opt, names)? || gopts.take(&opt, true)? {
                continue;
            }
            let n = opt.name.as_str();
            if n == "sort" {
                cmd.sort_by = match opt.arg.as_deref().map(str::trim) {
                    None => Some(SortSpec::X),
                    // `sort()` sorts nothing (black-box Stata 19.5).
                    Some("") => None,
                    Some(list) => Some(SortSpec::Vars(parse_sort_keys(session, list)?)),
                };
            } else if n == "recast" {
                if opt.raw_name != "recast" || opt.arg.is_none() {
                    return Err(SessionError::option_not_allowed(&opt.raw_name));
                }
                // `recast()` changes nothing, `recast( )` undoes an earlier one (black-box Stata 19.5).
                if opt.is_given() {
                    let word = opt.arg.as_deref().unwrap_or("").trim();
                    let word = strip_enclosing_quotes(word).trim();
                    recast = (!word.is_empty()).then(|| word.to_string());
                }
            } else if opt_is(n, "barwidth", 4) {
                cmd.bar_width = Some(parse_number(&opt)?);
                has_barwidth = true;
            } else if opt_is(&opt.raw_name, "bartype", 4) && opt.arg.is_some() {
                // Black-box Stata 19.5: the first word counts, also `span`. `bartype()` changes
                // nothing, `bartype( )` and other words are normal bars.
                if opt.is_given() {
                    let words = split_quoted_tokens(opt.arg.as_deref().unwrap_or(""));
                    let first = words.unwrap_or_default().into_iter().next();
                    let first = first.unwrap_or_default();
                    let word = strip_enclosing_quotes(&first).split_whitespace().next();
                    cmd.is_spanning = word.is_some_and(|word| "spanning".starts_with(word));
                }
                has_bartype = true;
            } else if n == "base" {
                cmd.base = parse_number(&opt)?;
                cmd.has_base = true;
            } else if opt_is(n, "horizontal", 3) && opt.arg.is_none() {
                cmd.horizontal = true;
            } else if opt_is(n, "vertical", 4) && opt.arg.is_none() {
                cmd.vertical = true;
            } else if opt_is(n, "nodropbase", 6) && opt.arg.is_none() {
                cmd.nodropbase = true;
            } else if opt.arg.is_none() && is_style_name(n) {
                return Err(SessionError::option_not_allowed(n));
            } else if cmd.markers.colors.take(&opt) {
            } else if opt_is(n, "lwidth", 2) || opt_is(n, "alwidth", 3) || opt_is(n, "clwidth", 3) {
                if let Some(a) = opt.arg.as_deref()
                    && let Some(w) = parse_stata_width(a)
                {
                    cmd.line_width = Some(w);
                }
            } else if opt_is(n, "lpattern", 2)
                || opt_is(n, "alpattern", 3)
                || opt_is(n, "clpattern", 3)
            {
                if let Some(a) = opt.arg.as_deref() {
                    let p = a.trim().to_ascii_lowercase();
                    if p.contains("dash") {
                        cmd.line_pattern = Some("dash".to_string());
                    } else if p == "solid" {
                        cmd.line_pattern = Some("solid".to_string());
                    }
                }
            } else if opt_is(n, "yaxis", 3) {
                let Some(raw_arg) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(198, "option yaxis() invalid"));
                };
                let trimmed = raw_arg.trim();
                if trimmed.is_empty() {
                    // Black-box Stata 19.5: empty `yaxis()` defaults to axis 1.
                    cmd.yaxis = vec![1];
                } else {
                    let axes = crate::runtime::control_flow::expand_numlist(trimmed)?;
                    let mut list: Vec<u8> = Vec::new();
                    for a in axes {
                        if a.fract() == 0.0 && (1.0..=9.0).contains(&a) {
                            list.push(a as u8);
                        } else {
                            return Err(SessionError::runtime(198, "yaxis() invalid"));
                        }
                    }
                    list.sort_unstable();
                    list.dedup();
                    cmd.yaxis = list;
                }
            } else if opt_is(n, "xaxis", 3) {
                let Some(raw_arg) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(198, "option xaxis() invalid"));
                };
                let trimmed = raw_arg.trim();
                if !trimmed.is_empty() {
                    let axes = crate::runtime::control_flow::expand_numlist(trimmed)?;
                    cmd.xaxis = axes.iter().map(|&a| a as u8).collect();
                    if axes
                        .iter()
                        .any(|&a| a.fract() != 0.0 || !(1.0..=9.0).contains(&a))
                    {
                        return Err(SessionError::runtime(198, "xaxis() invalid"));
                    }
                }
            } else if declared.is_contour()
                && cmd
                    .smooth
                    .contour
                    .take(declared == TwKind::Contourline, &opt)?
            {
                // An option of `contour` / `contourline`.
            } else if (matches!(
                declared,
                TwKind::Lfit | TwKind::Lfitci | TwKind::Qfit | TwKind::Qfitci
            ) || declared.is_fp())
                && take_fit_option(session, &mut cmd.fit, declared, &opt)?
            {
                // A model option of `lfit` / `lfitci` / `qfit` / `qfitci` / `fpfit` / `fpfitci`.
            } else if take_smooth_option(&mut cmd.smooth, &mut cmd.fit, declared, &opt)? {
                // An option of `lowess` / `lpoly` / `lpolyci` / `kdensity`.
            } else if let Some(f) = cmd.function.as_mut()
                && take_function_option(session, f, &opt)?
            {
                // A `twoway function` option.
            } else if gopts.take_below(&opt)? {
                // `below` reverses the drawing order of the graph.
            } else if opt_is(n, "colorvar", 6) {
                return Err(not_yet("twoway", segment));
            } else if !(is_plot_style(&opt)
                || opt.arg.is_none() && is_plot_flag(n)
                || opt_is(n, "headlabel", 5)
                || opt_is(n, "dropbase", 5))
            {
                return Err(SessionError::runtime(
                    198,
                    format!("option {n}() not allowed"),
                ));
            }
            // Marker, line, colour and label options only change styling.
        }
    }
    cmd.qualifier = format!(
        "if:{}|in:{}",
        if_expr.as_deref().unwrap_or("").trim(),
        in_range
            .as_ref()
            .map(|r| format!("{r:?}"))
            .unwrap_or_default()
    );
    cmd.if_expr = if_expr;
    cmd.in_range = in_range;
    // `recast()` changes how a plot is drawn, never what it plots (black-box Stata 19.5): an
    // `lfit` still draws its fitted values, a `scatter` recast as `lfit` its observed ones.
    if let Some(word) = recast.as_deref() {
        if declared.is_ci() || declared.is_contour() {
            return Err(SessionError::runtime(
                198,
                format!("{}: option recast() not allowed", declared.name()),
            ));
        }
        if declared.is_range() {
            kind = match word {
                "rarea" => TwKind::Rarea,
                _ if opt_is(word, "rline", 3) => TwKind::Rline,
                "rcap" => TwKind::Rcap,
                "rbar" => TwKind::Rbar,
                "rcapsym" => TwKind::Rcapsym,
                "rspike" => TwKind::Rspike,
                _ if opt_is(word, "rscatter", 3) => TwKind::Rscatter,
                _ if opt_is(word, "rconnected", 4) => TwKind::Rconnected,
                _ => return Err(not_yet("twoway", segment)),
            };
        } else if declared == TwKind::Pci {
            // Black-box Stata 19.5: `pci` keeps paired-coordinate line segments for pc* recasts
            // and ignores non-pc recasts (`line`, `bar`, `rarea`, etc.); only `pcscatter` renders
            // markers.
            if word == "pcscatter" {
                cmd.view = Some(TwKind::Scatter);
            }
        } else if declared == TwKind::Histogram {
            // Black-box Stata 19.5: `twoway histogram` builds a `(height, 0, midpoint)` serset, so
            // `recast()` accepts exact lowercase y-vs-x names, range names (`rline`/`rscatter`/
            // `rconnected` also abbreviated), and turns any other word into spikes from 0.
            cmd.view = Some(match word {
                "scatter" => TwKind::Scatter,
                "line" => TwKind::Line,
                "connected" => TwKind::Connected,
                "area" => TwKind::Area,
                "rarea" => TwKind::Rarea,
                "bar" => TwKind::Bar,
                "rbar" => TwKind::Rbar,
                "dropline" => TwKind::Dropline,
                "dot" => TwKind::Dot,
                "rcap" => TwKind::Rcap,
                "rcapsym" => TwKind::Rcapsym,
                "rspike" => TwKind::Rspike,
                _ if opt_is(word, "rline", 3) => TwKind::Rline,
                _ if opt_is(word, "rscatter", 3) => TwKind::Rscatter,
                _ if opt_is(word, "rconnected", 4) => TwKind::Rconnected,
                _ => TwKind::Spike,
            });
        } else if declared == TwKind::Scatteri && word == "scatteri" {
            cmd.view = Some(TwKind::Scatteri);
        } else {
            let mut view = recast_yx_view(word, segment)?;
            // An unknown word leaves a function a line.
            if declared == TwKind::Function
                && view == TwKind::Scatter
                && !opt_is(word, "scatter", 2)
            {
                view = TwKind::Line;
            }
            if declared.computed() || declared == TwKind::Scatteri {
                cmd.view = Some(view);
            } else {
                kind = view;
            }
        }
    }
    if declared == TwKind::Histogram {
        if cmd.has_base
            && !matches!(
                recast.as_deref(),
                Some("bar" | "area" | "spike" | "dropline" | "dot")
            )
        {
            return Err(SessionError::option_not_allowed("base"));
        }
        if has_barwidth
            && !matches!(
                recast.as_deref(),
                None | Some("bar" | "rbar" | "area" | "spike" | "dropline" | "dot")
            )
        {
            return Err(SessionError::option_not_allowed("barwidth"));
        }
    }
    if matches!(declared, TwKind::Histogram | TwKind::Kdensity) {
        cmd.markers.refuse_label(varlist.trim())?;
        cmd.markers.label.clear();
    }
    let has_label = !is_blank(&cmd.markers.label);
    let has_hours = cmd.markers.hour_var.is_some()
        && (declared.is_range() || declared.is_fit() || declared == TwKind::Kdensity);
    if has_hours || matches!(declared, TwKind::Mband | TwKind::Mspline) && has_label {
        return Err(too_many_variables());
    }
    if declared.is_fit() {
        cmd.view = cmd.view.or(cmd.fit.fitplot);
        // A fractional polynomial is drawn at the observations.
        cmd.fit.atobs |= declared.is_fp();
        cmd.fit.by_regress = declared.is_fp();
        // Black-box Stata 19.5: `atobs` with `range()` is r(198) for `lfit` and `lfitci`.
        if cmd.fit.atobs && cmd.fit.range.is_some() {
            return Err(SessionError::runtime(
                198,
                "options atobs and range() may not be combined",
            ));
        }
        if declared.is_ci() && cmd.fit.nonclassical_vce() && cmd.fit.cluster_hc().is_none() {
            // Stata 19.5 refuses `stdf` / `stdr` with a robust, cluster, unclustered HC or
            // replication variance (r(198)). Cluster-level `vce(hc2 clustvar)` / `vce(hc3
            // clustvar)` allow `stdp`, `stdf` and `stdr` alike and are computed directly below.
            let vce = cmd.fit.vce.as_deref();
            if vce != Some("mse1") && matches!(cmd.fit.se, Some(FitSe::Stdf | FitSe::Stdr)) {
                return Err(SessionError::runtime(
                    198,
                    "options stdf and stdr may not be combined with vce()",
                ));
            }
            if matches!(vce, Some("mse1" | "bootstrap" | "jackknife")) {
                return Err(not_yet("twoway", segment));
            }
            cmd.fit.by_regress = true;
        }
    }
    if cmd.horizontal && cmd.vertical {
        return Err(SessionError::runtime(
            198,
            "options horizontal and vertical may not be combined",
        ));
    }
    // `function`, `kdensity`, and `pci` always accept `horizontal` regardless of `recast()`;
    // `rbar`, `rcap`, `rspike`, `rarea`, `rline`, `area`, `bar`, `spike`, `dropline`, `dot`,
    // and `scatteri, recast(scatteri)` accept `horizontal` based on their effective view.
    let effective_kind = cmd.view.unwrap_or(kind);
    use TwKind::{Area, Bar, Dot, Dropline, Spike};
    if has_bartype && !matches!(effective_kind, Bar | Area | Spike | Dropline | Dot) {
        return Err(SessionError::option_not_allowed("bartype"));
    }
    let of_points = kind.computed() || matches!(kind, TwKind::Scatteri | TwKind::Pci);
    let is_drawn = !of_points && !cmd.horizontal && cmd.markers.label.is_empty();
    if cmd.is_spanning && effective_kind == Bar && !is_drawn {
        return Err(not_yet("twoway", "bartype(spanning) here"));
    }
    let declared_allows_horizontal =
        matches!(declared, TwKind::Function | TwKind::Kdensity | TwKind::Pci)
            || (declared == TwKind::Histogram && cmd.view != Some(TwKind::Rcapsym));
    let recast_scatteri_h = declared == TwKind::Scatteri && cmd.view == Some(TwKind::Scatteri);
    if cmd.horizontal
        && !declared_allows_horizontal
        && !recast_scatteri_h
        && !matches!(
            effective_kind,
            TwKind::Rbar
                | TwKind::Rcap
                | TwKind::Rspike
                | TwKind::Rarea
                | TwKind::Rline
                | TwKind::Area
                | TwKind::Bar
                | TwKind::Spike
                | TwKind::Dropline
                | TwKind::Dot
                | TwKind::Rscatter
                | TwKind::Rconnected
        )
    {
        if matches!(
            effective_kind,
            TwKind::Scatter | TwKind::Scatteri | TwKind::Line | TwKind::Connected
        ) {
            return Err(SessionError::runtime(198, "option horizontal not allowed"));
        }
        return Err(not_yet("twoway", segment));
    }
    cmd.kind = kind;
    let nv = cmd.vars.len();
    match kind {
        // Black-box Stata 19.5: a function has no use for its weights, but reads them.
        TwKind::Function => match weight.take() {
            Some((kind, _)) if matches!(kind.as_str(), "iw" | "iweight") => {
                return Err(SessionError::runtime(101, "iweights not allowed"));
            }
            Some((_, exp)) => drop(standalone::eval_weight_column(session, &exp)?),
            None => {}
        },
        TwKind::Scatteri | TwKind::Pci => {}
        TwKind::Pc | TwKind::Pcscatter if nv < 4 => return Err(too_few_variables()),
        TwKind::Pc | TwKind::Pcscatter if nv > 4 => return Err(too_many_variables()),
        TwKind::Pc | TwKind::Pcscatter => {}
        k if (k.is_range() || k.is_contour()) && nv < 3 => return Err(too_few_variables()),
        k if (k.is_range() || k.is_contour()) && nv > 3 => return Err(too_many_variables()),
        k if k.is_fit() && nv > 2 => return Err(too_many_variables()),
        TwKind::Kdensity | TwKind::Histogram if nv < 1 => return Err(too_few_variables()),
        TwKind::Kdensity | TwKind::Histogram if nv > 1 => return Err(too_many_variables()),
        TwKind::Kdensity | TwKind::Histogram => {}
        _ if nv < 2 => return Err(too_few_variables()),
        _ => {}
    }
    if let Some((ref wkind, _)) = weight {
        match kind {
            TwKind::Lowess | TwKind::Contour | TwKind::Contourline => {
                return Err(SessionError::runtime(101, "weights not allowed"));
            }
            TwKind::Scatteri | TwKind::Pci => match wkind.as_str() {
                "iw" | "iweight" => {
                    return Err(SessionError::runtime(101, "iweights not allowed"));
                }
                _ => {
                    return Err(SessionError::syntax("weights not allowed"));
                }
            },
            TwKind::Lpoly | TwKind::Lpolyci => match wkind.as_str() {
                "aw" | "aweight" | "fw" | "fweight" | "w" | "weight" => {
                    cmd.weight = weight;
                }
                "pw" | "pweight" => {
                    return Err(SessionError::runtime(101, "pweights not allowed"));
                }
                "iw" | "iweight" => {
                    return Err(SessionError::runtime(101, "iweights not allowed"));
                }
                _ => {
                    return Err(SessionError::runtime(101, "weights not allowed"));
                }
            },
            TwKind::Histogram => cmd.weight = weight,
            _ if !kind.computes_with_weights() => {
                if matches!(wkind.as_str(), "iw" | "iweight") {
                    return Err(SessionError::runtime(101, "iweights not allowed"));
                }
                cmd.weight = weight;
            }
            _ if cmd.fit.cluster_hc().is_some() => return Err(not_yet("twoway", segment)),
            _ => {
                let (wtype, exp) = weight.unwrap_or_default();
                let wtype = match wtype.as_str() {
                    "fw" | "fweight" => "fweight",
                    "pw" | "pweight" if kind != TwKind::Kdensity => "pweight",
                    "aw" | "aweight" | "w" | "weight" => "aweight",
                    _ => return Err(SessionError::runtime(101, "weights not allowed")),
                };
                if matches!(cmd.fit.se, Some(FitSe::Stdf | FitSe::Stdr)) && wtype != "fweight" {
                    let rc = if wtype == "aweight" { 135 } else { 198 };
                    let message = "options stdf and stdr not possible with weights";
                    return Err(SessionError::runtime(rc, message));
                }
                cmd.weight = Some((wtype.to_string(), exp));
                cmd.fit.by_regress = true;
            }
        }
    }
    Ok(cmd)
}

/// How a y-versus-x plot is drawn under `recast(word)`. Black-box Stata 19.5: the names are lower
/// case, `scatter`, `line` and `connected` may be cut to two letters, and any other word draws
/// markers.
fn recast_yx_view(word: &str, _segment: &str) -> Result<TwKind, SessionError> {
    Ok(match word {
        _ if opt_is(word, "scatter", 2) => TwKind::Scatter,
        _ if opt_is(word, "line", 2) => TwKind::Line,
        _ if opt_is(word, "connected", 2) => TwKind::Connected,
        "area" => TwKind::Area,
        "bar" => TwKind::Bar,
        "spike" => TwKind::Spike,
        "dropline" => TwKind::Dropline,
        "dot" => TwKind::Dot,
        // Neither bars nor markers in Stata.
        "b" | "ba" => return Err(not_yet("twoway", &format!("recast({word})"))),
        _ => TwKind::Scatter,
    })
}

/// A y-versus-x layer drawing `points` as `view` (`Scatter`, `Line`, `Connected`, `Bar`, `Spike`,
/// `Dropline`, or `Area`).
fn yx_layer(
    view: TwKind,
    cmd: &PlotCmd,
    points: Vec<(f64, f64)>,
    label: Option<String>,
    panel: Option<String>,
    mut style: LayerStyle,
    palette_slot: Option<u8>,
) -> PlotLayer {
    match view {
        TwKind::Line => PlotLayer::Line {
            label,
            points,
            panel,
            style,
            palette_slot,
        },
        TwKind::Connected => PlotLayer::Connected {
            label,
            points,
            panel,
            style,
            palette_slot,
        },
        TwKind::Bar => {
            if cmd.base != 0.0 || cmd.horizontal {
                let bw = cmd.bar_width.unwrap_or(0.0);
                style.marker = Some(if cmd.horizontal {
                    format!("rbar-h:{bw}")
                } else {
                    format!("rbar:{bw}")
                });
                let intervals = points
                    .into_iter()
                    .map(|(x, y)| (x, cmd.base.min(y), cmd.base.max(y)))
                    .collect();
                PlotLayer::Rcap {
                    label,
                    intervals,
                    panel,
                    style,
                    palette_slot,
                }
            } else {
                PlotLayer::Bar {
                    label,
                    bars: points,
                    bar_width: cmd.bar_width,
                    panel,
                    style,
                    palette_slot,
                }
            }
        }
        TwKind::Spike => {
            style.marker = Some(if cmd.horizontal {
                "rspike-h".into()
            } else {
                "rspike".into()
            });
            let intervals = points
                .into_iter()
                .map(|(x, y)| (x, cmd.base.min(y), cmd.base.max(y)))
                .collect();
            PlotLayer::Rcap {
                label,
                intervals,
                panel,
                style,
                palette_slot,
            }
        }
        TwKind::Dropline => {
            style.marker = Some(if cmd.horizontal {
                "dropline-h".into()
            } else {
                "dropline".into()
            });
            let intervals = points.into_iter().map(|(x, y)| (x, cmd.base, y)).collect();
            PlotLayer::Rcap {
                label,
                intervals,
                panel,
                style,
                palette_slot,
            }
        }
        TwKind::Area => PlotLayer::Area {
            label,
            points,
            baseline: cmd.base,
            panel,
            style,
            palette_slot,
        },
        _ => PlotLayer::Scatter {
            label,
            points,
            panel,
            style,
            palette_slot,
        },
    }
}

/// One drawn series of a `twoway` graph (one legend key): one y variable of one plot, the
/// band and the line of an `lfitci` (kinds [`TwKind::Lfitci`] and [`TwKind::Lfit`]), or a
/// `function`.
#[derive(Debug)]
struct Series {
    kind: TwKind,
    cmd: usize,
    /// `[y]`, `[y1, y2]` for range plots, the function's name for `function`.
    ys: Vec<String>,
    /// The x variable (`x` for `function`).
    x: String,
    /// Default x-axis title of the series.
    x_title: String,
    label: String,
    slot: u8,
    style: LayerStyle,
}

/// The next palette slot (`style` turns hollow and dashed once the palette wraps).
fn take_slot(next_slot: &mut usize, style: &mut LayerStyle) -> u8 {
    let s = (*next_slot % SERIES_PALETTE.len()) as u8;
    if *next_slot >= SERIES_PALETTE.len() {
        style.marker = Some("hollow".into());
        style.line_pattern = Some("dash".into());
    }
    *next_slot += 1;
    s
}

/// `(points, subpath starts)` of `(x, y)` rows: a missing coordinate ends the current subpath.
fn gapped_pairs<I>(rows: I) -> (Vec<(f64, f64)>, Vec<usize>)
where
    I: IntoIterator<Item = Option<(f64, f64)>>,
{
    let mut pairs = Vec::new();
    let mut starts = Vec::new();
    let mut gap = false;
    for row in rows {
        match row {
            Some(p) => {
                if gap && !pairs.is_empty() {
                    starts.push(pairs.len());
                }
                gap = false;
                pairs.push(p);
            }
            None => gap = true,
        }
    }
    (pairs, starts)
}

/// The tops of the bars of `bartype(spanning)`, each from left to right, and where the second and
/// later ones start. Black-box Stata 19.5: the bar of a row goes to the x of the next row, wherever
/// that is; the last row has none, nor has a row without y or next to a missing x.
fn spanning_bars(
    rows: &[usize],
    x: &[Option<f64>],
    y: &[Option<f64>],
) -> (Vec<(f64, f64)>, Vec<usize>) {
    // A row without a bar still counts for the axes.
    let bars = rows.iter().enumerate().filter_map(|(i, &row)| {
        let (from, top) = (x[row]?, y[row]?);
        let to = rows.get(i + 1).and_then(|&next| x[next]).unwrap_or(from);
        Some([(from.min(to), top), (from.max(to), top)])
    });
    let tops: Vec<(f64, f64)> = bars.flatten().collect();
    let starts = (2..tops.len()).step_by(2).collect();
    (tops, starts)
}

/// [`gapped_pairs`] for `(x, y1, y2)` rows.
fn gapped_triples<I>(rows: I) -> (Vec<(f64, f64, f64)>, Vec<usize>)
where
    I: IntoIterator<Item = Option<(f64, f64, f64)>>,
{
    let mut out = Vec::new();
    let mut starts = Vec::new();
    let mut gap = false;
    for row in rows {
        match row {
            Some(t) => {
                if gap && !out.is_empty() {
                    starts.push(out.len());
                }
                gap = false;
                out.push(t);
            }
            None => gap = true,
        }
    }
    (out, starts)
}

#[allow(clippy::too_many_lines)]
/// Validate a single `twoway` subplot inside `sts graph, addplot(...)` without mutating session
/// state or surfacing standalone renderer `r(199)` gaps (e.g. `bar, horizontal`, `recast(dropline)`,
/// `yaxis(3)`, `lfit [aw=fw]`, `histogram, bin(8)`, `kdensity, epanechnikov`, `fpfit, estcmd()`).
/// Validates plot type, `[weight]`, `if`/`in`, varlist arity, and subplot options strictly so
/// invalid plot types, missing variables (`r(111)`), too few variables (`r(102)`), and unknown
/// options (`r(198)`) still fail closed.
pub(crate) fn validate_twoway_addplot_segment(
    session: &StataSession,
    segment: &str,
) -> Result<(), SessionError> {
    let (main, opts_raw) = split_options(segment);
    let (word, body) = split_first_word(main);
    if word.is_empty() {
        return Err(SessionError::syntax("addplot: plot type required"));
    }
    let w = plot_type_name(word);
    if w == "twoway" || w == "tw" {
        return Err(SessionError::runtime(
            198,
            format!("invalid addplot({segment})"),
        ));
    }
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum AddplotFamily {
        Function,
        Immediate,
        Histogram,
        Kdensity,
        FitLinearQuad,
        Smooth,
        Dot,
        Pc,
        Contour,
        BarArea,
        ScatterLine,
    }
    let is_tsline = matches!(w, "tsline" | "tsrline");
    let (family, min_vars, max_vars): (AddplotFamily, usize, Option<usize>) = if w == "function" {
        (AddplotFamily::Function, 0, None)
    } else if matches!(w, "scatteri" | "pci" | "pcarrowi") {
        (AddplotFamily::Immediate, 0, None)
    } else if w == "histogram" {
        (AddplotFamily::Histogram, 1, Some(1))
    } else if w == "kdensity" {
        (AddplotFamily::Kdensity, 1, Some(1))
    } else if is_tsline {
        (AddplotFamily::ScatterLine, 1, None)
    } else if matches!(
        w,
        "lfit" | "lfitci" | "qfit" | "qfitci" | "fpfit" | "fpfitci"
    ) {
        (AddplotFamily::FitLinearQuad, 2, Some(2))
    } else if matches!(w, "lowess" | "lpoly" | "lpolyci" | "mspline" | "mband") {
        (AddplotFamily::Smooth, 2, Some(2))
    } else if w == "dot" {
        (AddplotFamily::Dot, 2, None)
    } else if matches!(w, "scatter" | "line" | "connected") {
        (AddplotFamily::ScatterLine, 2, None)
    } else if matches!(w, "area" | "bar" | "spike" | "dropline") {
        (AddplotFamily::BarArea, 2, None)
    } else if matches!(w, "rscatter" | "rline" | "rconnected") {
        (AddplotFamily::ScatterLine, 3, Some(3))
    } else if matches!(w, "rarea" | "rbar" | "rspike" | "rcap" | "rcapsym") {
        (AddplotFamily::BarArea, 3, Some(3))
    } else if matches!(w, "contour" | "contourline") {
        (AddplotFamily::Contour, 3, Some(3))
    } else if matches!(
        w,
        "pcspike" | "pccapsym" | "pcarrow" | "pcbarrow" | "pcscatter"
    ) {
        (AddplotFamily::Pc, 4, Some(4))
    } else {
        return Err(SessionError::runtime(
            198,
            format!("invalid addplot({segment})"),
        ));
    };

    let mut addplot_vars: Vec<String> = Vec::new();
    let mut addplot_row_mask: Option<Vec<bool>> = None;
    match family {
        AddplotFamily::Function => {
            let text = body.trim();
            if text.is_empty() || text.starts_with('=') {
                return Err(SessionError::runtime(
                    198,
                    format!("invalid addplot({segment})"),
                ));
            }
            let (name, expr_text) = split_function_body(text);
            let expr_text = expr_text.trim();
            if expr_text.is_empty() {
                return Err(SessionError::runtime(
                    if name.is_some() { 111 } else { 100 },
                    "twoway function: expression required",
                ));
            }
            let expr = parse_expr(expr_text)?;
            let probe_row = if session.dataset().n_obs() > 0 {
                Some(0)
            } else {
                None
            };
            match eval_expr(&substitute_x(&expr, 1.0), session, probe_row)? {
                StataValue::Numeric(_) => {}
                _ => return Err(SessionError::runtime(109, "type mismatch")),
            }
        }
        AddplotFamily::Immediate => {
            let trimmed = body.trim();
            if trimmed.is_empty() {
                return Err(SessionError::runtime(
                    198,
                    format!("invalid addplot({segment})"),
                ));
            }
            // Split preserving quotes/parens so we distinguish quoted labels (`"note"`) from
            // bare invalid tokens (`bogus`) and count numeric coordinates accurately.
            let mut raw_toks: Vec<String> = Vec::new();
            let mut cur = String::new();
            let mut in_q = false;
            let mut pdepth = 0usize;
            for ch in trimmed.chars() {
                if ch == '"' && pdepth == 0 {
                    in_q = !in_q;
                    cur.push(ch);
                } else if !in_q && ch == '(' {
                    pdepth += 1;
                    cur.push(ch);
                } else if !in_q && ch == ')' {
                    pdepth = pdepth.saturating_sub(1);
                    cur.push(ch);
                } else if !in_q && pdepth == 0 && ch.is_ascii_whitespace() {
                    if !cur.is_empty() {
                        raw_toks.push(std::mem::take(&mut cur));
                    }
                } else {
                    cur.push(ch);
                }
            }
            if !cur.is_empty() {
                raw_toks.push(cur);
            }
            if in_q || pdepth != 0 || raw_toks.is_empty() {
                return Err(SessionError::runtime(
                    198,
                    format!("invalid addplot({segment})"),
                ));
            }
            let mut num_count = 0usize;
            for tok in &raw_toks {
                if tok.starts_with('"') || tok.starts_with("`\"") {
                    continue;
                }
                if tok.starts_with('(') {
                    let inner = tok
                        .strip_prefix('(')
                        .and_then(|s| s.strip_suffix(')'))
                        .map(str::trim)
                        .unwrap_or("");
                    let pos: f64 = inner.parse().map_err(|_| {
                        SessionError::runtime(
                            198,
                            format!("invalid clock position `{tok}` in addplot({segment})"),
                        )
                    })?;
                    if !pos.is_finite() || !(0.0..=12.0).contains(&pos) {
                        return Err(SessionError::runtime(
                            198,
                            format!("invalid clock position `{tok}` in addplot({segment})"),
                        ));
                    }
                    continue;
                }
                if tok.parse::<f64>().is_ok_and(f64::is_finite) {
                    num_count += 1;
                } else {
                    return Err(SessionError::runtime(
                        198,
                        format!("invalid immediate argument `{tok}` in addplot({segment})"),
                    ));
                }
            }
            if w == "scatteri" {
                if num_count < 2 {
                    return Err(SessionError::runtime(
                        198,
                        format!(
                            "scatteri requires at least (y x) coordinates in addplot({segment})"
                        ),
                    ));
                }
            } else if num_count < 4 || !num_count.is_multiple_of(4) {
                return Err(SessionError::runtime(
                    198,
                    format!(
                        "{w} requires multiples of 4 numeric coordinates in addplot({segment})"
                    ),
                ));
            }
        }
        _ => {
            if is_tsline
                && session
                    .dataset()
                    .characteristic("_dta", "_TStvar")
                    .is_none()
            {
                return Err(SessionError::runtime(111, "time variable not set"));
            }
            let (rest_noweight, weight_spec) = split_weight(body)?;
            let (var_part, if_expr, in_range) = extract_if_in(&rest_noweight)?;
            let var_part = var_part.trim();
            let resolved = if var_part.is_empty() {
                Vec::new()
            } else {
                resolve_varlist(session.dataset(), var_part, false)?
            };
            if resolved.len() < min_vars {
                return Err(SessionError::runtime(102, "too few variables specified"));
            }
            if let Some(max_v) = max_vars
                && resolved.len() > max_v
            {
                return Err(SessionError::runtime(103, "too many variables specified"));
            }
            for vname in &resolved {
                if let Some(v) = session.dataset().variable(vname)
                    && !v.storage_type().is_numeric()
                {
                    return Err(SessionError::runtime(
                        109,
                        format!("{vname}: type mismatch"),
                    ));
                }
            }
            let row_mask = if if_expr.is_some() || in_range.is_some() {
                Some(eval_row_mask(
                    session,
                    if_expr.as_deref(),
                    in_range.as_ref(),
                )?)
            } else {
                None
            };
            let mut pos_weight_rows = 0usize;
            if let Some((wkind, wexp)) = weight_spec {
                if w == "lowess" {
                    return Err(SessionError::runtime(101, "weights not allowed"));
                }
                if matches!(wkind.as_str(), "iw" | "iweight") {
                    return Err(SessionError::runtime(101, "iweight not allowed"));
                }
                let is_fw = matches!(wkind.as_str(), "fw" | "fweight");
                let is_aw = matches!(wkind.as_str(), "aw" | "aweight");
                let is_pw = matches!(wkind.as_str(), "pw" | "pweight");
                if family == AddplotFamily::Histogram && !is_fw {
                    return Err(SessionError::runtime(
                        101,
                        format!("{wkind} not allowed with histogram"),
                    ));
                }
                if (family == AddplotFamily::Kdensity || matches!(w, "lpoly" | "lpolyci")) && is_pw
                {
                    return Err(SessionError::runtime(101, "pweight not allowed"));
                }
                if wexp.trim().is_empty() {
                    return Err(SessionError::runtime(198, "invalid weight expression"));
                }
                let wexpr = parse_expr(&wexp)?;
                let n_obs = session.dataset().n_obs();
                let strict_neg_402 =
                    matches!(family, AddplotFamily::Histogram | AddplotFamily::Kdensity)
                        || matches!(w, "lpoly" | "lpolyci");
                let strict_int_401 = strict_neg_402 || matches!(w, "lfit" | "lfitci");
                for row in 0..n_obs {
                    if row_mask.as_ref().is_some_and(|m| !m[row]) {
                        continue;
                    }
                    match eval_expr(&wexpr, session, Some(row))? {
                        StataValue::Numeric(StataNum::Finite(v)) => {
                            if (is_fw || is_aw) && strict_neg_402 && v < 0.0 {
                                return Err(SessionError::runtime(
                                    402,
                                    "negative weights encountered",
                                ));
                            }
                            if is_fw && strict_int_401 && (!v.is_finite() || v.fract() != 0.0) {
                                return Err(SessionError::runtime(
                                    401,
                                    "may not use noninteger frequency weights",
                                ));
                            }
                            if v > 0.0 {
                                let all_finite = resolved.iter().all(|vn| {
                                    session
                                        .dataset()
                                        .variable(vn)
                                        .and_then(|var| var.data().get_num(row))
                                        .is_some_and(|n| matches!(n, StataNum::Finite(_)))
                                });
                                if all_finite {
                                    pos_weight_rows += 1;
                                }
                            }
                        }
                        StataValue::Numeric(_) => {}
                        _ => return Err(SessionError::runtime(109, "type mismatch")),
                    }
                }
                if matches!(w, "lpoly" | "lpolyci") && pos_weight_rows == 0 {
                    return Err(SessionError::runtime(2000, "no observations"));
                }
            }
            addplot_vars = resolved;
            addplot_row_mask = row_mask;
        }
    }

    let is_stata_missing_tok = |tok: &str| -> bool {
        tok == "."
            || (tok.starts_with('.') && tok.len() == 2 && tok.as_bytes()[1].is_ascii_lowercase())
    };
    let expand_range_numlist = |raw: &str,
                                allow_missing: bool,
                                allow_comma: bool|
     -> Result<Vec<Option<f64>>, SessionError> {
        let trimmed = raw.trim();
        // Leading comma or empty comma slots (e.g. `,1,2`, `1,,2`, `1, ,2`, `1 2,,`) are r(121);
        // a single trailing comma (`1 2,`) is accepted in Stata numlists.
        let without_trailing = trimmed.strip_suffix(',').unwrap_or(trimmed).trim_end();
        if trimmed.starts_with(',')
            || without_trailing.ends_with(',')
            || without_trailing.split(',').any(|p| p.trim().is_empty())
        {
            return Err(SessionError::runtime(
                121,
                format!("invalid numlist `{raw}`"),
            ));
        }
        let normalized = if allow_comma {
            without_trailing.replace(',', " ")
        } else {
            without_trailing.to_string()
        };
        // Collapse whitespace around `(`, `)`, and `/` so Stata numlist forms such as
        // `1 (1)2`, `1(1) 2`, `1 ( 1 ) 2`, and `1 / 2` expand cleanly.
        let mut collapsed = String::with_capacity(normalized.len());
        let chars: Vec<char> = normalized.chars().collect();
        let mut ci = 0usize;
        while ci < chars.len() {
            let ch = chars[ci];
            if ch.is_ascii_whitespace() {
                let prev = collapsed.chars().last();
                let mut next_i = ci + 1;
                while next_i < chars.len() && chars[next_i].is_ascii_whitespace() {
                    next_i += 1;
                }
                let next = chars.get(next_i).copied();
                if matches!(prev, Some('(' | ')' | '/')) || matches!(next, Some('(' | ')' | '/')) {
                    ci = next_i;
                    continue;
                }
                collapsed.push(' ');
                ci = next_i;
            } else {
                collapsed.push(ch);
                ci += 1;
            }
        }
        let mut out: Vec<Option<f64>> = Vec::new();
        for tok in collapsed.split_whitespace() {
            if is_stata_missing_tok(tok) {
                if !allow_missing {
                    return Err(SessionError::runtime(
                        127,
                        "missing value not allowed in numlist",
                    ));
                }
                out.push(None);
            } else {
                let expanded = crate::runtime::ado_loader::expand_numlist(tok)
                    .map_err(|_| SessionError::runtime(121, format!("invalid numlist `{raw}`")))?;
                for v in expanded {
                    if !v.is_finite() {
                        return Err(SessionError::runtime(
                            121,
                            format!("invalid numlist `{raw}`"),
                        ));
                    }
                    out.push(Some(v));
                }
            }
        }
        Ok(out)
    };

    if !opts_raw.trim().is_empty() {
        let mut gopts = GraphOptions::default();
        let mut hist_seen_bin = false;
        let mut hist_seen_width = false;
        let mut hist_seen_discrete = false;
        let mut hist_scale: Option<&'static str> = None;
        let mut fit_seen_atobs = false;
        let mut fit_seen_range = false;
        let mut fit_seen_nofit = false;
        let mut smooth_seen_n = false;
        let mut smooth_seen_at = false;
        let mut smooth_seen_pwidth = false;
        let mut smooth_seen_bwidth = false;
        let mut smooth_seen_degree = false;
        let mut smooth_seen_kernel = false;
        let mut smooth_seen_var = false;
        let mut smooth_seen_nofit = false;
        let mut lowess_seen_bwidth = false;
        let mut lowess_seen_mean = false;
        let mut lowess_seen_logit = false;
        let mut lowess_seen_noweight = false;
        let mut lowess_seen_adjust = false;
        let mut kden_seen_kernel = false;
        let mut kden_seen_bwidth = false;
        let mut kden_seen_n = false;
        let mut kden_seen_at = false;
        let mut kden_seen_range = false;
        let options = parse_options(opts_raw)?;
        // Only the last `range( )` or `n( )` counts.
        let is_blank = |opt: &ParsedOption| {
            let last = options.iter().rfind(|o| o.raw_name == opt.raw_name);
            opt.is_blank() && last.is_some_and(|last| std::ptr::eq(last, opt))
        };
        for opt in &options {
            let n = opt.name.as_str();
            // Handle `yaxis()` / `xaxis()` directly so axes 3..=9 never trigger `GraphOptions::take`'s
            // renderer-level `r(199)` while still rejecting invalid axis numbers with `r(198)`.
            if opt_is(n, "yaxis", 3) || opt_is(n, "xaxis", 3) {
                let Some(raw_arg) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() invalid", opt.raw_name),
                    ));
                };
                let trimmed = raw_arg.trim();
                if !trimmed.is_empty() {
                    let axes = crate::runtime::control_flow::expand_numlist(trimmed)?;
                    if axes
                        .iter()
                        .any(|&a| a.fract() != 0.0 || !(1.0..=9.0).contains(&a))
                    {
                        return Err(SessionError::runtime(
                            198,
                            format!("{}() invalid", opt.raw_name),
                        ));
                    }
                }
                continue;
            }
            if gopts.take(opt, true)? {
                continue;
            }
            // Validate marker-label variable references:
            // - bare `mlabel` without parentheses is r(198) in Stata 19.5.
            // - `mlabel()` / `mlabels()` / `ml()` with parentheses: empty is valid; non-empty validates varlist.
            // - `mlabvposition(var)`: requires exactly 1 existing variable (>1 is r(103)).
            if opt_is(n, "mlabel", 2) || opt_is(n, "mlabels", 2) {
                let Some(raw_arg) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() requires parentheses", opt.raw_name),
                    ));
                };
                let varg = raw_arg.trim();
                if !varg.is_empty() {
                    resolve_varlist(session.dataset(), varg, false)?;
                }
                continue;
            }
            if opt_is(n, "mlabvposition", 5) {
                let varg = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if varg.is_empty() {
                    return Err(SessionError::runtime(
                        198,
                        format!("option {}() requires a variable name", opt.raw_name),
                    ));
                }
                let vars = resolve_varlist(session.dataset(), varg, false)?;
                if vars.len() > 1 {
                    return Err(SessionError::runtime(103, "too many variables specified"));
                }
                continue;
            }
            // Validate `bin(#)` on `histogram` (empty `bin()` is valid default; `.` is r(127);
            // numlist > 1 element is r(123); `<= 0` is r(125); positive non-integer is r(126);
            // mutually exclusive with `width()` and `discrete`).
            if opt_is(n, "bin", 3) {
                if family != AddplotFamily::Histogram {
                    return Err(SessionError::option_not_allowed(&opt.raw_name));
                }
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(198, "option bin() requires argument"));
                };
                let raw_b = raw_opt.trim();
                if raw_b.is_empty() {
                    continue;
                }
                let vals = expand_range_numlist(raw_b, false, false)?;
                if vals.len() > 1 {
                    return Err(SessionError::runtime(
                        123,
                        "invalid numlist has too many elements",
                    ));
                }
                let v = vals[0].unwrap_or(f64::NAN);
                if !v.is_finite() || v <= 0.0 {
                    return Err(SessionError::runtime(
                        125,
                        "bin() must be a positive integer",
                    ));
                }
                if v.fract() != 0.0 {
                    return Err(SessionError::runtime(126, "bin() must be an integer"));
                }
                hist_seen_bin = true;
                if hist_seen_width {
                    return Err(SessionError::runtime(
                        198,
                        "options bin() and width() may not be combined",
                    ));
                }
                if hist_seen_discrete {
                    return Err(SessionError::runtime(
                        198,
                        "options discrete and bin() may not be combined",
                    ));
                }
                continue;
            }
            if family == AddplotFamily::Histogram && opt_is(n, "width", 1) {
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        "option width() requires argument",
                    ));
                };
                let raw_w = raw_opt.trim();
                if raw_w.is_empty() {
                    continue;
                }
                let vals = expand_range_numlist(raw_w, false, false)?;
                if vals.len() > 1 {
                    return Err(SessionError::runtime(
                        123,
                        "invalid numlist has too many elements",
                    ));
                }
                let v = vals[0].unwrap_or(f64::NAN);
                if !v.is_finite() || v <= 0.0 {
                    return Err(SessionError::runtime(125, "width() must be positive"));
                }
                hist_seen_width = true;
                if hist_seen_bin {
                    return Err(SessionError::runtime(
                        198,
                        "options bin() and width() may not be combined",
                    ));
                }
                continue;
            }
            if family == AddplotFamily::Histogram && opt_is(n, "start", 5) {
                let Some(raw_s) = opt.arg.as_deref().map(str::trim) else {
                    return Err(SessionError::runtime(
                        198,
                        "option start() requires argument",
                    ));
                };
                if !raw_s.is_empty() {
                    let vals = expand_range_numlist(raw_s, false, false)?;
                    if vals.len() > 1 {
                        return Err(SessionError::runtime(
                            123,
                            "invalid numlist has too many elements",
                        ));
                    }
                    let v = vals[0].unwrap_or(f64::NAN);
                    if !v.is_finite() {
                        return Err(SessionError::runtime(
                            121,
                            format!("invalid start({raw_s})"),
                        ));
                    }
                    if let Some(vn) = addplot_vars.first()
                        && let Some(var) = session.dataset().variable(vn)
                    {
                        let mut min_val: Option<f64> = None;
                        for row in 0..session.dataset().n_obs() {
                            if addplot_row_mask.as_ref().is_some_and(|m| !m[row]) {
                                continue;
                            }
                            if let Some(StataNum::Finite(x)) = var.data().get_num(row) {
                                min_val = Some(min_val.map_or(x, |m| m.min(x)));
                            }
                        }
                        if let Some(mn) = min_val
                            && is_start_above(v, mn)
                        {
                            return Err(SessionError::runtime(
                                198,
                                "start() may not exceed minimum of variable",
                            ));
                        }
                    }
                }
                continue;
            }
            if family == AddplotFamily::Histogram && opt_is(n, "discrete", 4) {
                if opt.arg.is_some() || hist_seen_discrete {
                    return Err(SessionError::runtime(198, "option discrete invalid"));
                }
                hist_seen_discrete = true;
                if hist_seen_bin {
                    return Err(SessionError::runtime(
                        198,
                        "options discrete and bin() may not be combined",
                    ));
                }
                continue;
            }
            if family == AddplotFamily::Histogram
                && (opt_is(n, "frequency", 4)
                    || opt_is(n, "percent", 4)
                    || opt_is(n, "fraction", 4)
                    || opt_is(n, "density", 4))
            {
                opt.no_arg()?;
                let kind = if opt_is(n, "frequency", 4) {
                    "frequency"
                } else if opt_is(n, "percent", 4) {
                    "percent"
                } else if opt_is(n, "fraction", 4) {
                    "fraction"
                } else {
                    "density"
                };
                if hist_scale.is_some() {
                    return Err(SessionError::runtime(
                        198,
                        "histogram scale options may not be combined",
                    ));
                }
                hist_scale = Some(kind);
                continue;
            }
            if family == AddplotFamily::Function && n == "range" {
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        "option range() requires argument",
                    ));
                };
                let rarg = raw_opt.trim();
                if rarg.is_empty() {
                    if is_blank(opt) {
                        return Err(SessionError::runtime(198, "option range() invalid"));
                    }
                    continue;
                }
                let rarg_no_trail = rarg.strip_suffix(',').unwrap_or(rarg).trim_end();
                if rarg.starts_with(',')
                    || rarg_no_trail.ends_with(',')
                    || rarg_no_trail.split(',').any(|p| p.trim().is_empty())
                {
                    return Err(SessionError::runtime(121, format!("range({rarg}) invalid")));
                }
                if rarg_no_trail.contains(',') {
                    return Err(SessionError::runtime(198, format!("range({rarg}) invalid")));
                }
                let rtoks: Vec<&str> = rarg_no_trail.split_whitespace().collect();
                if rtoks.iter().any(|t| is_stata_missing_tok(t)) {
                    let rc = if rarg_no_trail.contains('(') {
                        121
                    } else {
                        127
                    };
                    return Err(SessionError::runtime(
                        rc,
                        "missing value not allowed in range()",
                    ));
                }
                match expand_range_numlist(rarg, false, false) {
                    Ok(vals) => {
                        if vals.len() < 2 {
                            return Err(SessionError::runtime(
                                122,
                                "invalid numlist has too few elements",
                            ));
                        }
                        if vals.len() > 2 {
                            return Err(SessionError::runtime(
                                123,
                                "invalid numlist has too many elements",
                            ));
                        }
                        // Black-box Stata 19.5: whitespace inside `( 1 )` -> r(132); missing space
                        // adjacent to `(` or `)` (`1 (1)2`, `1(1) 2`, `1(2)3`) -> r(133);
                        // spaced `0 (1) 1` -> rc 0; `1 2/2` (2 tokens) -> rc 0 while `0/1` or
                        // `1 / 2` -> r(198).
                        if rarg_no_trail.contains('(') {
                            let has_inner_ws = rarg_no_trail.split('(').skip(1).any(|after| {
                                after
                                    .split(')')
                                    .next()
                                    .is_some_and(|inside| inside.chars().any(char::is_whitespace))
                            });
                            if has_inner_ws {
                                return Err(SessionError::runtime(
                                    132,
                                    format!("range({rarg}) invalid"),
                                ));
                            }
                            let bytes = rarg_no_trail.as_bytes();
                            let unspaced_paren = bytes.iter().enumerate().any(|(idx, &b)| {
                                (b == b'(' && idx > 0 && !bytes[idx - 1].is_ascii_whitespace())
                                    || (b == b')'
                                        && idx + 1 < bytes.len()
                                        && !bytes[idx + 1].is_ascii_whitespace())
                            });
                            if unspaced_paren {
                                return Err(SessionError::runtime(
                                    133,
                                    format!("range({rarg}) invalid"),
                                ));
                            }
                        }
                        if rarg_no_trail.contains('/') {
                            let valid_two_tok_ratio = rtoks.len() == 2
                                && !rtoks.contains(&"/")
                                && rtoks
                                    .iter()
                                    .all(|t| !t.starts_with('/') && !t.ends_with('/'));
                            if !valid_two_tok_ratio {
                                return Err(SessionError::runtime(
                                    198,
                                    format!("range({rarg}) invalid"),
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        let any_num = rtoks
                            .iter()
                            .any(|t| t.parse::<f64>().is_ok_and(f64::is_finite));
                        if any_num
                            || rarg.contains('(')
                            || rarg.contains('/')
                            || rtoks.iter().any(|t| t.contains('-') || t.contains('*'))
                        {
                            return Err(e);
                        }
                        let mut any_numeric = false;
                        for vtok in &rtoks {
                            let vars = resolve_varlist(session.dataset(), vtok, false)?;
                            for vn in &vars {
                                if !session
                                    .dataset()
                                    .variable(vn)
                                    .is_some_and(|v| v.storage_type().is_numeric())
                                {
                                    return Err(SessionError::runtime(2000, "no observations"));
                                }
                                any_numeric = true;
                            }
                        }
                        if !any_numeric {
                            return Err(SessionError::runtime(2000, "no observations"));
                        }
                    }
                }
                continue;
            }
            if family == AddplotFamily::FitLinearQuad && n == "atobs" {
                if opt.arg.is_some() || fit_seen_atobs {
                    return Err(SessionError::runtime(198, "option atobs invalid"));
                }
                fit_seen_atobs = true;
                if fit_seen_range {
                    return Err(SessionError::runtime(
                        198,
                        "options atobs and range() may not be combined",
                    ));
                }
                continue;
            }
            if family == AddplotFamily::FitLinearQuad && n == "range" {
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        "option range() requires argument",
                    ));
                };
                let rarg = raw_opt.trim();
                if rarg.is_empty() {
                    continue;
                }
                let vals = expand_range_numlist(rarg, true, true)?;
                if vals.len() < 2 {
                    return Err(SessionError::runtime(
                        122,
                        "invalid numlist has too few elements",
                    ));
                }
                if vals.len() > 2 {
                    return Err(SessionError::runtime(
                        123,
                        "invalid numlist has too many elements",
                    ));
                }
                fit_seen_range = true;
                if fit_seen_atobs {
                    return Err(SessionError::runtime(
                        198,
                        "options atobs and range() may not be combined",
                    ));
                }
                continue;
            }
            if family == AddplotFamily::FitLinearQuad && w.ends_with("ci") && n == "nofit" {
                if opt.arg.is_some() || fit_seen_nofit {
                    return Err(SessionError::runtime(198, "option nofit invalid"));
                }
                fit_seen_nofit = true;
                continue;
            }
            if family == AddplotFamily::Kdensity && n == "range" {
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        "option range() requires argument",
                    ));
                };
                kden_seen_range = true;
                if kden_seen_at {
                    return Err(SessionError::runtime(
                        198,
                        "options at() and range() may not be combined",
                    ));
                }
                let rarg = raw_opt.trim();
                if rarg.is_empty() {
                    if is_blank(opt) {
                        return Err(SessionError::runtime(198, "option range() invalid"));
                    }
                    continue;
                }
                let rarg_no_trail = rarg.strip_suffix(',').unwrap_or(rarg).trim_end();
                if rarg.starts_with(',')
                    || rarg_no_trail.ends_with(',')
                    || rarg_no_trail.split(',').any(|p| p.trim().is_empty())
                {
                    return Err(SessionError::runtime(121, format!("range({rarg}) invalid")));
                }
                if rarg_no_trail.contains(',') {
                    return Err(SessionError::runtime(198, format!("range({rarg}) invalid")));
                }
                let rtoks: Vec<&str> = rarg_no_trail.split_whitespace().collect();
                if rtoks.iter().any(|t| is_stata_missing_tok(t)) {
                    let rc = if rarg_no_trail.contains('(') {
                        121
                    } else {
                        127
                    };
                    return Err(SessionError::runtime(
                        rc,
                        "missing value not allowed in range()",
                    ));
                }
                match expand_range_numlist(rarg, false, false) {
                    Ok(vals) => {
                        if vals.len() < 2 {
                            return Err(SessionError::runtime(
                                122,
                                "invalid numlist has too few elements",
                            ));
                        }
                        if vals.len() > 2 {
                            return Err(SessionError::runtime(
                                123,
                                "invalid numlist has too many elements",
                            ));
                        }
                        if rarg_no_trail.contains('(') {
                            let has_inner_ws = rarg_no_trail.split('(').skip(1).any(|after| {
                                after
                                    .split(')')
                                    .next()
                                    .is_some_and(|inside| inside.chars().any(char::is_whitespace))
                            });
                            if has_inner_ws {
                                return Err(SessionError::runtime(
                                    132,
                                    format!("range({rarg}) invalid"),
                                ));
                            }
                            let bytes = rarg_no_trail.as_bytes();
                            let unspaced_paren = bytes.iter().enumerate().any(|(idx, &b)| {
                                (b == b'(' && idx > 0 && !bytes[idx - 1].is_ascii_whitespace())
                                    || (b == b')'
                                        && idx + 1 < bytes.len()
                                        && !bytes[idx + 1].is_ascii_whitespace())
                            });
                            if unspaced_paren {
                                return Err(SessionError::runtime(
                                    133,
                                    format!("range({rarg}) invalid"),
                                ));
                            }
                        }
                        if rarg_no_trail.contains('/') {
                            let valid_two_tok_ratio = rtoks.len() == 2
                                && !rtoks.contains(&"/")
                                && rtoks
                                    .iter()
                                    .all(|t| !t.starts_with('/') && !t.ends_with('/'));
                            if !valid_two_tok_ratio {
                                return Err(SessionError::runtime(
                                    198,
                                    format!("range({rarg}) invalid"),
                                ));
                            }
                        }
                    }
                    Err(e) => {
                        let any_num = rtoks
                            .iter()
                            .any(|t| t.parse::<f64>().is_ok_and(f64::is_finite));
                        if any_num
                            || rarg.contains('/')
                            || rarg.contains('(')
                            || rtoks.iter().any(|t| t.contains('-') || t.contains('*'))
                        {
                            return Err(e);
                        }
                        // Black-box Stata 19.5: `kdensity, range(varlist)` accepts plain variable
                        // names when at least one variable is numeric (`range(x z)`, `range(x s)`).
                        let mut any_numeric = false;
                        for vtok in &rtoks {
                            let vars =
                                resolve_varlist(session.dataset(), vtok, false).map_err(|_| {
                                    SessionError::runtime(121, format!("invalid range({rarg})"))
                                })?;
                            for vn in &vars {
                                if session
                                    .dataset()
                                    .variable(vn)
                                    .is_some_and(|v| v.storage_type().is_numeric())
                                {
                                    any_numeric = true;
                                }
                            }
                        }
                        if !any_numeric {
                            return Err(SessionError::runtime(
                                121,
                                format!("invalid range({rarg})"),
                            ));
                        }
                    }
                }
                continue;
            }
            if family == AddplotFamily::Kdensity && n == "at" {
                let varg = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if varg.is_empty() || kden_seen_at {
                    return Err(SessionError::runtime(
                        198,
                        "option at() invalid or specified more than once",
                    ));
                }
                let vars = resolve_varlist(session.dataset(), varg, false)
                    .map_err(|_| SessionError::runtime(198, format!("invalid at({varg})")))?;
                if vars.len() != 1
                    || !session
                        .dataset()
                        .variable(&vars[0])
                        .is_some_and(|v| v.storage_type().is_numeric())
                {
                    return Err(SessionError::runtime(198, format!("invalid at({varg})")));
                }
                kden_seen_at = true;
                if kden_seen_n {
                    return Err(SessionError::runtime(
                        198,
                        "options at() and n() may not be combined",
                    ));
                }
                if kden_seen_range {
                    return Err(SessionError::runtime(
                        198,
                        "options at() and range() may not be combined",
                    ));
                }
                continue;
            }
            if family == AddplotFamily::Smooth && matches!(w, "lpoly" | "lpolyci") && n == "at" {
                let varg = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if varg.is_empty() || smooth_seen_at {
                    return Err(SessionError::runtime(
                        198,
                        "option at() invalid or specified more than once",
                    ));
                }
                let vars = resolve_varlist(session.dataset(), varg, false)
                    .map_err(|_| SessionError::runtime(198, format!("invalid at({varg})")))?;
                if vars.len() != 1
                    || !session
                        .dataset()
                        .variable(&vars[0])
                        .is_some_and(|v| v.storage_type().is_numeric())
                {
                    return Err(SessionError::runtime(198, format!("invalid at({varg})")));
                }
                smooth_seen_at = true;
                if smooth_seen_n {
                    return Err(SessionError::runtime(
                        198,
                        "options at() and n() may not be combined",
                    ));
                }
                continue;
            }
            if family == AddplotFamily::Smooth
                && matches!(w, "lpoly" | "lpolyci")
                && opt_is(n, "degree", 3)
            {
                if smooth_seen_degree {
                    return Err(SessionError::runtime(
                        198,
                        "option degree() specified more than once",
                    ));
                }
                let raw_d = opt.arg.as_deref().map(str::trim).unwrap_or("");
                let dv: f64 = raw_d
                    .parse()
                    .map_err(|_| SessionError::runtime(198, format!("degree({raw_d}) invalid")))?;
                if !dv.is_finite() || dv < 0.0 || dv.fract() != 0.0 {
                    return Err(SessionError::runtime(
                        198,
                        format!("degree({raw_d}) must be a nonnegative integer"),
                    ));
                }
                smooth_seen_degree = true;
                continue;
            }
            if family == AddplotFamily::Smooth
                && matches!(w, "lpoly" | "lpolyci")
                && (n == "bw" || opt_is(n, "bwidth", 2))
            {
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        "option bwidth() requires argument",
                    ));
                };
                if smooth_seen_bwidth {
                    return Err(SessionError::runtime(
                        198,
                        "option bwidth() specified more than once",
                    ));
                }
                smooth_seen_bwidth = true;
                let raw_bw = raw_opt.trim();
                if raw_bw.is_empty() {
                    continue;
                }
                let bw: f64 = raw_bw
                    .parse()
                    .map_err(|_| SessionError::runtime(198, format!("bwidth({raw_bw}) invalid")))?;
                if !bw.is_finite() || bw <= 0.0 {
                    return Err(SessionError::runtime(198, "bwidth() must be positive"));
                }
                continue;
            }
            if w == "lpolyci" && opt_is(n, "var", 3) {
                if smooth_seen_var {
                    return Err(SessionError::runtime(
                        198,
                        "option var() specified more than once",
                    ));
                }
                let raw_v = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if raw_v.is_empty() || is_stata_missing_tok(raw_v) {
                    return Err(SessionError::runtime(198, format!("var({raw_v}) invalid")));
                }
                let vv: f64 = raw_v
                    .parse()
                    .map_err(|_| SessionError::runtime(7, format!("var({raw_v}) invalid")))?;
                if !vv.is_finite() || vv <= 0.0 {
                    return Err(SessionError::runtime(198, "var() must be positive"));
                }
                smooth_seen_var = true;
                continue;
            }
            if w == "lpolyci" && opt_is(n, "level", 1) {
                let raw_lv = opt.arg.as_deref().map(str::trim).unwrap_or("");
                let lv: f64 = raw_lv
                    .parse()
                    .map_err(|_| SessionError::runtime(198, format!("level({raw_lv}) invalid")))?;
                if !lv.is_finite() || !(10.0..100.0).contains(&lv) {
                    return Err(SessionError::runtime(
                        198,
                        "level() must be between 10 and 99.99 inclusive",
                    ));
                }
                continue;
            }
            if w == "lpolyci" && n == "nofit" {
                if opt.arg.is_some() || smooth_seen_nofit {
                    return Err(SessionError::runtime(198, "option nofit invalid"));
                }
                smooth_seen_nofit = true;
                continue;
            }
            if w == "lowess" && (n == "bw" || opt_is(n, "bwidth", 2)) {
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        "option bwidth() requires argument",
                    ));
                };
                if lowess_seen_bwidth {
                    return Err(SessionError::runtime(
                        198,
                        "option bwidth() specified more than once",
                    ));
                }
                let raw_bw = raw_opt.trim();
                if raw_bw.is_empty() {
                    return Err(SessionError::runtime(
                        198,
                        "option bwidth() requires argument",
                    ));
                }
                if raw_bw == "." {
                    return Err(SessionError::runtime(199, "lowess bwidth(.) invalid"));
                }
                let bw: f64 = raw_bw
                    .parse()
                    .map_err(|_| SessionError::runtime(198, format!("bwidth({raw_bw}) invalid")))?;
                if !bw.is_finite() {
                    return Err(SessionError::runtime(198, "bwidth() invalid"));
                }
                lowess_seen_bwidth = true;
                continue;
            }
            if w == "lowess" && n == "mean" {
                if opt.arg.is_some() || lowess_seen_mean {
                    return Err(SessionError::runtime(198, "option mean invalid"));
                }
                lowess_seen_mean = true;
                continue;
            }
            if w == "lowess" && n == "logit" {
                if opt.arg.is_some() || lowess_seen_logit {
                    return Err(SessionError::runtime(198, "option logit invalid"));
                }
                lowess_seen_logit = true;
                continue;
            }
            if w == "lowess" && opt_is(n, "noweight", 5) {
                if opt.arg.is_some() || lowess_seen_noweight {
                    return Err(SessionError::runtime(198, "option noweight invalid"));
                }
                lowess_seen_noweight = true;
                continue;
            }
            if w == "lowess" && opt_is(n, "adjust", 3) {
                if opt.arg.is_some() || lowess_seen_adjust {
                    return Err(SessionError::runtime(198, "option adjust invalid"));
                }
                lowess_seen_adjust = true;
                continue;
            }
            if n == "n"
                && (matches!(
                    family,
                    AddplotFamily::FitLinearQuad
                        | AddplotFamily::Kdensity
                        | AddplotFamily::Function
                ) || (family == AddplotFamily::Smooth && matches!(w, "lpoly" | "lpolyci")))
            {
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(198, "option n() requires argument"));
                };
                let raw_n = raw_opt.trim();
                if raw_n.is_empty() {
                    if family == AddplotFamily::Kdensity {
                        if is_blank(opt) {
                            return Err(SessionError::runtime(198, "option n() invalid"));
                        }
                        kden_seen_n = true;
                        if kden_seen_at {
                            return Err(SessionError::runtime(
                                198,
                                "options at() and n() may not be combined",
                            ));
                        }
                        continue;
                    }
                    if matches!(
                        family,
                        AddplotFamily::FitLinearQuad | AddplotFamily::Function
                    ) {
                        if is_blank(opt) {
                            return Err(SessionError::runtime(198, "option n() invalid"));
                        }
                        continue;
                    }
                }
                let nv: f64 = raw_n
                    .parse()
                    .map_err(|_| SessionError::runtime(198, format!("n({raw_n}) invalid")))?;
                if !nv.is_finite() || nv < 1.0 || nv.fract() != 0.0 {
                    return Err(SessionError::runtime(
                        198,
                        format!("n({raw_n}) must be a positive integer"),
                    ));
                }
                if family == AddplotFamily::Kdensity {
                    kden_seen_n = true;
                    if kden_seen_at {
                        return Err(SessionError::runtime(
                            198,
                            "options at() and n() may not be combined",
                        ));
                    }
                } else if family == AddplotFamily::Smooth {
                    if smooth_seen_n {
                        return Err(SessionError::runtime(
                            198,
                            "option n() specified more than once",
                        ));
                    }
                    smooth_seen_n = true;
                    if smooth_seen_at {
                        return Err(SessionError::runtime(
                            198,
                            "options at() and n() may not be combined",
                        ));
                    }
                }
                continue;
            }
            if (family == AddplotFamily::Kdensity
                || (family == AddplotFamily::Smooth && matches!(w, "lpoly" | "lpolyci")))
                && opt_is(n, "kernel", 4)
            {
                if (family == AddplotFamily::Kdensity && kden_seen_kernel)
                    || (family == AddplotFamily::Smooth && smooth_seen_kernel)
                {
                    return Err(SessionError::runtime(
                        198,
                        "only one kernel may be specified",
                    ));
                }
                // Black-box Stata 19.5: empty `kernel()` / `kernel( )` selects the default
                // epanechnikov kernel; non-empty names are case-sensitive lowercase.
                let k = opt.arg.as_deref().map(str::trim).unwrap_or("");
                if opt.arg.is_none() {
                    return Err(SessionError::runtime(198, "option kernel() invalid"));
                }
                let valid_k = k.is_empty()
                    || opt_is(k, "epanechnikov", 2)
                    || k == "epan2"
                    || opt_is(k, "biweight", 2)
                    || opt_is(k, "cosine", 3)
                    || opt_is(k, "gaussian", 3)
                    || opt_is(k, "parzen", 3)
                    || opt_is(k, "rectangle", 3)
                    || opt_is(k, "triangle", 3);
                if !valid_k {
                    return Err(SessionError::runtime(198, format!("kernel({k}) invalid")));
                }
                if family == AddplotFamily::Kdensity {
                    kden_seen_kernel = true;
                } else {
                    smooth_seen_kernel = true;
                }
                continue;
            }
            if family == AddplotFamily::Kdensity
                && (opt_is(n, "epanechnikov", 2)
                    || opt_is(n, "epan2", 5)
                    || opt_is(n, "biweight", 2)
                    || opt_is(n, "cosine", 3)
                    || opt_is(n, "gaussian", 3)
                    || opt_is(n, "parzen", 3)
                    || opt_is(n, "rectangle", 3)
                    || opt_is(n, "triangle", 3))
            {
                if kden_seen_kernel {
                    return Err(SessionError::runtime(
                        198,
                        "only one kernel may be specified",
                    ));
                }
                kden_seen_kernel = true;
                continue;
            }
            if w == "lpolyci" && opt_is(n, "pwidth", 2) {
                if smooth_seen_pwidth {
                    return Err(SessionError::runtime(
                        198,
                        "option pwidth() specified more than once",
                    ));
                }
                let raw_pw = opt.arg.as_deref().map(str::trim).unwrap_or("");
                let pw: f64 = raw_pw
                    .parse()
                    .map_err(|_| SessionError::runtime(198, format!("pwidth({raw_pw}) invalid")))?;
                if !pw.is_finite() || pw <= 0.0 {
                    return Err(SessionError::runtime(198, "pwidth() must be positive"));
                }
                smooth_seen_pwidth = true;
                continue;
            }
            if family == AddplotFamily::Kdensity && (n == "bw" || opt_is(n, "bwidth", 2)) {
                let Some(raw_opt) = opt.arg.as_deref() else {
                    return Err(SessionError::runtime(
                        198,
                        "option bwidth() requires argument",
                    ));
                };
                if kden_seen_bwidth {
                    return Err(SessionError::runtime(
                        198,
                        "option bwidth() specified more than once",
                    ));
                }
                let raw_bw = raw_opt.trim();
                if raw_bw.is_empty() {
                    return Err(SessionError::runtime(
                        198,
                        "option bwidth() requires argument",
                    ));
                }
                kden_seen_bwidth = true;
                // Black-box Stata 19.5: `kdensity, bwidth(.)` and `bwidth(0)` select the default
                // bandwidth; only negative or non-numeric values return `r(198)`.
                if is_stata_missing_tok(raw_bw) {
                    continue;
                }
                let bw: f64 = raw_bw
                    .parse()
                    .map_err(|_| SessionError::runtime(198, format!("bwidth({raw_bw}) invalid")))?;
                if !bw.is_finite() || bw < 0.0 {
                    return Err(SessionError::runtime(198, "bwidth() must be nonnegative"));
                }
                continue;
            }
            let allowed = match family {
                AddplotFamily::Histogram => {
                    opt_is(n, "gap", 3)
                        || opt_is(n, "addlabels", 6)
                        || opt_is(n, "addlabopts", 7)
                        || opt_is(n, "normal", 4)
                        || opt_is(n, "normopts", 5)
                        || opt_is(n, "kdensity", 5)
                        || opt_is(n, "kdenopts", 5)
                        || opt_is(n, "barwidth", 4)
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::Kdensity => {
                    opt_is(n, "normal", 4)
                        || opt_is(n, "normopts", 5)
                        || opt_is(n, "student", 4)
                        || opt_is(n, "stopts", 4)
                        || opt_is(n, "boundary", 5)
                        || opt_is(n, "area", 4)
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::FitLinearQuad => {
                    let is_ci = w.ends_with("ci");
                    (is_ci
                        && (n == "ci"
                            || n == "stdp"
                            || n == "stdf"
                            || n == "stdr"
                            || n == "nofit"
                            || opt_is(n, "level", 1)
                            || opt_is(n, "fitplot", 4)
                            || opt_is(n, "ciplot", 6)
                            || opt_is(n, "alpattern", 3)
                            || opt_is(n, "alwidth", 3)
                            || opt_is(n, "astyle", 3)
                            || opt_is(n, "acolor", 3)
                            || opt_is(n, "awidth", 3)))
                        || opt_is(n, "estopts", 4)
                        || opt_is(n, "estcmd", 4)
                        || opt_is(n, "predopts", 5)
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::Smooth => {
                    let is_lpoly = matches!(w, "lpoly" | "lpolyci");
                    let is_lpolyci = w == "lpolyci";
                    let is_lowess = w == "lowess";
                    let is_mspline = matches!(w, "mspline" | "mband");
                    (is_mspline && (n == "bands" || n == "range"))
                        || (is_lowess
                            && (n == "bw"
                                || opt_is(n, "bwidth", 2)
                                || n == "mean"
                                || n == "logit"
                                || opt_is(n, "noweight", 5)
                                || opt_is(n, "adjust", 3)))
                        || (is_lpoly && (opt_is(n, "nograph", 4) || opt_is(n, "noscat", 4)))
                        || (is_lpolyci
                            && (opt_is(n, "ciplot", 6)
                                || opt_is(n, "fitplot", 4)
                                || opt_is(n, "var", 3)
                                || opt_is(n, "alpattern", 3)
                                || opt_is(n, "alwidth", 3)
                                || opt_is(n, "astyle", 3)
                                || opt_is(n, "acolor", 3)
                                || opt_is(n, "awidth", 3)))
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::Function => {
                    n == "base" || opt_is(n, "droplines", 4) || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::Dot => {
                    opt_is(n, "ndots", 4)
                        || opt_is(n, "dotextend", 4)
                        || opt_is(n, "dcolor", 4)
                        || opt_is(n, "dsize", 4)
                        || opt_is(n, "dstyle", 4)
                        || opt_is(n, "dfcolor", 4)
                        || opt_is(n, "dlcolor", 4)
                        || opt_is(n, "dlwidth", 4)
                        || opt_is(n, "dlpattern", 4)
                        || opt_is(n, "dlstyle", 4)
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::Pc => {
                    opt_is(n, "barbsize", 4)
                        || opt_is(n, "headlabel", 5)
                        || opt_is(n, "headpos", 5)
                        || opt_is(n, "mheadlabel", 6)
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::Contour => {
                    n == "minmax"
                        || opt_is(n, "levels", 3)
                        || opt_is(n, "ccuts", 3)
                        || opt_is(n, "ccolors", 3)
                        || opt_is(n, "crule", 3)
                        || opt_is(n, "scolor", 3)
                        || opt_is(n, "ecolor", 3)
                        || opt_is(n, "interp", 4)
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::BarArea => {
                    let allows_barwidth =
                        matches!(w, "bar" | "rbar" | "area" | "spike" | "dropline");
                    n == "base"
                        || (allows_barwidth && opt_is(n, "barwidth", 4))
                        || opt_is(n, "nodropbase", 6)
                        || opt_is(n, "dropbase", 8)
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::ScatterLine => {
                    opt_is(n, "jitter", 3)
                        || opt_is(n, "jitterseed", 7)
                        || is_shared_twoway_addplot_opt(n)
                }
                AddplotFamily::Immediate => {
                    let is_pc_imm = w == "pcarrowi";
                    n == "base"
                        || opt_is(n, "jitter", 3)
                        || opt_is(n, "jitterseed", 7)
                        || (is_pc_imm
                            && (opt_is(n, "barbsize", 4)
                                || opt_is(n, "headlabel", 5)
                                || opt_is(n, "headpos", 5)
                                || opt_is(n, "mheadlabel", 6)))
                        || is_shared_twoway_addplot_opt(n)
                }
            };
            if !allowed {
                return Err(SessionError::option_not_allowed(&opt.raw_name));
            }
        }
    }
    Ok(())
}

/// Check whether a lowercased option name `n` is a shared Stata twoway styling/layout option.
fn is_shared_twoway_addplot_opt(n: &str) -> bool {
    n == "sort"
        || n == "below"
        || n == "recast"
        || n == "fix"
        || opt_is(n, "horizontal", 3)
        || opt_is(n, "vertical", 4)
        || opt_is(n, "cmissing", 3)
        || opt_is(n, "missing", 4)
        || is_style_name(n)
}

/// The plots of a `twoway` command and the conditions after them.
struct TwowayPlots {
    cmds: Vec<PlotCmd>,
    if_expr: Option<String>,
    in_range: Option<InRange>,
}

/// What the panels of a `twoway` graph read from the data.
struct TwowayView {
    /// The plots. An expression in the weights of a fit is the name of a new column here.
    cmds: Vec<PlotCmd>,
    /// The rows of the graph, and those of each plot.
    all: Vec<bool>,
    rows: Vec<Vec<bool>>,
    /// The weights of each plot that sizes its markers by them.
    weights: Vec<Option<Vec<Option<f64>>>>,
}

/// New columns with the weights of fits.
type WeightColumns = Vec<(String, Vec<PackedDouble>)>;

impl TwowayView {
    /// Read the data in memory, where row `k` is the `k`-th one of `groups`, and give everything
    /// by the numbers in `groups`. The names of new columns begin with `names`, if there may be any.
    /// Rows without `levels` are in no panel.
    ///
    /// Black-box Stata 19.5: the weights of markers are read in all rows. A fit reads the rows that
    /// it uses only, and `sum()` begins anew in each panel.
    fn new(
        session: &StataSession,
        plots: &TwowayPlots,
        groups: &RowGroups,
        names: Option<&str>,
        levels: Option<String>,
    ) -> Result<(Self, WeightColumns), SessionError> {
        let mask = |if_expr: &Option<String>, in_range: &Option<InRange>| {
            let read = eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
            let mut mask = vec![false; read.len()];
            for (&row, on) in groups.iter().flatten().zip(read) {
                mask[row] = on;
            }
            Ok::<_, SessionError>(mask)
        };
        let mut all = mask(&plots.if_expr, &plots.in_range)?;
        if levels.is_some() {
            let has_levels = mask(&levels, &None)?;
            all.iter_mut()
                .zip(has_levels)
                .for_each(|(all, on)| *all &= on);
        }
        let read = |cmd: &PlotCmd| mask(&cmd.if_expr, &cmd.in_range);
        let rows: Vec<Vec<bool>> = plots.cmds.iter().map(read).collect::<Result<_, _>>()?;
        let (mut cmds, mut weights, mut columns) = (plots.cmds.clone(), Vec::new(), Vec::new());
        for (k, cmd) in cmds.iter_mut().enumerate() {
            let fits = cmd.kind.computes_with_weights();
            let has_name = |exp: &str| is_name(exp) && !exp.starts_with('_');
            let Some((kind, exp)) = &mut cmd.weight else {
                weights.push(None);
                continue;
            };
            let used: Vec<bool> = all.iter().zip(&rows[k]).map(|(a, b)| *a && *b).collect();
            let is_known = match cmd.kind {
                TwKind::Histogram => true,
                TwKind::Kdensity => false,
                kind => !kind.is_ci() && (names.is_some() || !used.contains(&false)),
            };
            if fits && !is_known && exp.replace(' ', "").contains("sum(") {
                let what = format!("{} with sum() weights", cmd.kind.name());
                return Err(not_yet("twoway", &what));
            }
            if fits && (names.is_none() || has_name(exp.trim())) {
                weights.push(None);
                continue;
            }
            let expr = parse_expr(exp)?;
            let mut cells = vec![None; all.len()];
            let mut at = 0;
            reset_running_sums();
            for group in groups {
                if fits {
                    reset_running_sums();
                }
                for &row in group {
                    if !fits || used[row] {
                        cells[row] = weight_cell(session, &expr, at)?;
                    }
                    at += 1;
                }
            }
            if let (true, Some(names)) = (fits, names) {
                *exp = format!("{names}{k}");
                while session.dataset().variable(exp).is_some() {
                    exp.push('_');
                }
                let cells = cells.iter().map(|w| w.unwrap_or(f64::NAN));
                let cells = cells.map(PackedDouble::from_f64_lossy).collect();
                columns.push((exp.clone(), cells));
                weights.push(None);
                continue;
            }
            if cmd.is_ts {
                refuse_weights(kind, &cells, &rows[k])?;
            }
            weights.push(Some(cells));
        }
        let view = Self {
            cmds,
            all,
            rows,
            weights,
        };
        Ok((view, columns))
    }
}

/// The value of a weight in `row`.
fn weight_cell(
    session: &StataSession,
    exp: &Expr,
    row: usize,
) -> Result<Option<f64>, SessionError> {
    match eval_expr(exp, session, Some(row))? {
        StataValue::Numeric(value) => Ok(value.finite()),
        _ => Err(SessionError::runtime(109, "type mismatch")),
    }
}

/// `r(402)` for a negative weight and `r(401)` for a fractional frequency weight in `mask`.
fn refuse_weights(kind: &str, weights: &[Option<f64>], mask: &[bool]) -> Result<(), SessionError> {
    let whole = matches!(kind, "fw" | "fweight");
    for weight in weights
        .iter()
        .zip(mask)
        .filter_map(|(w, on)| w.filter(|_| *on))
    {
        if weight < 0.0 {
            return Err(SessionError::runtime(402, "negative weights encountered"));
        }
        if whole && weight.fract() != 0.0 {
            let message = "may not use noninteger frequency weights";
            return Err(SessionError::runtime(401, message));
        }
    }
    Ok(())
}

/// Run `f` with `data` in place of the data in memory.
fn on_dataset<T>(
    session: &mut StataSession,
    mut data: StataDataset,
    f: impl FnOnce(&mut StataSession) -> Result<T, SessionError>,
) -> Result<T, SessionError> {
    std::mem::swap(session.dataset_mut(), &mut data);
    let done = f(session);
    std::mem::swap(session.dataset_mut(), &mut data);
    done
}

/// What the panels of `plots` read, and the panel of `by(, total)` after them if there is one.
///
/// Black-box Stata 19.5: with `by()`, conditions and weights read the data in the order of the
/// `by()` variables, so `in 3/8`, `_n` and `w[_n-1]` count in it. The panel of `total` reads them in
/// the order in memory. A lag (`lags`: there is one in a list of variables) is `r(5)` when one of
/// these orders does not begin with panel and time.
fn twoway_views(
    session: &mut StataSession,
    plots: &TwowayPlots,
    by: Option<(ByOptions, bool)>,
    lags: bool,
) -> Result<(Vec<TwowayView>, WeightColumns), SessionError> {
    let rows: Vec<usize> = (0..session.dataset().n_obs()).collect();
    let (mut views, mut columns, mut levels) = (Vec::new(), Vec::new(), None);
    if let Some((by, _)) = (by.as_ref()).filter(|(by, sorts)| *sorts && !by.vars.is_empty()) {
        let data = session.dataset();
        let vars = resolve_varlist(data, &by.vars.join(" "), false)?;
        let keys = vars.iter().filter_map(|name| data.variable_index(name));
        let groups = data.group_rows_sorted(&keys.collect::<Vec<_>>(), &rows);
        let has_order = ts_ops::resolve_layout(data).is_ok();
        let mut data = data.select_rows_when_read(groups.iter().flatten().copied().collect())?;
        levels = (!by.missing).then(|| format!("!missing({})", vars.join(", ")));
        if has_order {
            data.set_sort_keys(vars);
        }
        if lags {
            ts_ops::resolve_layout(&data)?;
        }
        let read = |session: &mut StataSession| {
            TwowayView::new(session, plots, &groups, Some("__twoway_weight"), None)
        };
        let (view, new) = on_dataset(session, data, read)?;
        views.push(view);
        columns.extend(new);
    }
    if by.as_ref().is_none_or(|(by, sorts)| by.total || !sorts) {
        let groups = RowGroups::from_single(rows);
        let names = Some("__twoway_total");
        let (view, new) = TwowayView::new(session, plots, &groups, names, levels)?;
        views.push(view);
        columns.extend(new);
    }
    // Black-box Stata 19.5: the conditions of an only plot are those of the graph if that has none,
    // and a panel without any row for `lpoly` is never there.
    if by.is_some()
        && let [cmd] = &plots.cmds[..]
        && (plots.if_expr.is_none() && plots.in_range.is_none()
            || matches!(cmd.kind, TwKind::Lpoly | TwKind::Lpolyci))
    {
        for view in &mut views {
            let rows = view.all.iter_mut().zip(&view.rows[0]);
            rows.for_each(|(all, on)| *all &= on);
        }
    }
    Ok((views, columns))
}

/// How many times larger than a normal marker the markers of one plot are in one panel, for each
/// of `drawn` (`None`: there is no marker). `sample` are all rows of the plot in the panel, also
/// those that are not drawn.
///
/// Black-box Stata 19.5: the area of a marker is proportional to its weight. The smallest weight has
/// 1.5 times the normal width, unless the largest one then had more than 10 times: that one has 10
/// times. A weight of 0 or missing leaves a dot, a negative one no marker. `r(198)` when no weight
/// is above 0.
fn marker_sizes(
    weights: &[Option<f64>],
    sample: &[usize],
    drawn: &[usize],
    scale: f64,
) -> Result<Vec<Option<f64>>, SessionError> {
    let values = || sample.iter().filter_map(|&row| weights[row]);
    let low = values().fold(f64::INFINITY, f64::min);
    let high = values().fold(f64::NEG_INFINITY, f64::max);
    if high.is_nan() || high <= 0.0 {
        return Err(SessionError::runtime(198, "no positive weights"));
    }
    let (width, unit) = if low > 0.0 && 1.5 * (high / low).sqrt() <= 10.0 {
        (1.5, low)
    } else {
        (10.0, high)
    };
    let size = |&row: &usize| {
        let weight = weights[row].unwrap_or(0.0);
        let size = scale * width * (weight / unit).sqrt();
        (weight >= 0.0).then(|| (size * 1e4).round() / 1e4)
    };
    Ok(drawn.iter().map(size).collect())
}

/// The options of the markers of a plot: the last list of each, with a word for each variable.
#[derive(Debug, Clone, Default)]
struct MarkerOptions {
    size: String,
    symbol: String,
    colors: colors::ColorOptions,
    style: String,
    /// The list of `pstyle()`.
    plot: String,
    connect: String,
    missing: String,
    /// Names of variables; the hours of `mlabposition()`, and the variable of `mlabvposition()`.
    label: String,
    hour: String,
    hour_var: Option<String>,
    format: String,
}

impl MarkerOptions {
    /// Take `opt` if it is one of these. `mlabel()` holds `names` of variables, or any text.
    fn take(
        &mut self,
        session: &StataSession,
        opt: &ParsedOption,
        names: bool,
    ) -> Result<bool, SessionError> {
        let n = opt.name.as_str();
        if opt_is(n, "mcolor", 2) && self.colors.take(opt) {
            return Ok(true);
        }
        if opt_is(n, "mstyle", 3) {
            self.colors.take(opt);
        }
        let list = match n {
            _ if opt_is(n, "msize", 3) => &mut self.size,
            _ if opt_is(n, "msymbol", 1) || opt_is(n, "symbol", 2) || n == "s" => &mut self.symbol,
            _ if opt_is(n, "mstyle", 3) => &mut self.style,
            _ if opt_is(n, "pstyle", 4) => &mut self.plot,
            _ if opt_is(n, "connect", 1) => &mut self.connect,
            _ if opt_is(n, "cmissing", 3) => &mut self.missing,
            _ if opt_is(n, "mlabels", 2) => &mut self.label,
            _ if opt_is(n, "mlabposition", 5) => &mut self.hour,
            _ if opt_is(n, "mlabformat", 5) => &mut self.format,
            _ if opt_is(n, "mlabvposition", 5) && opt.is_given() && !opt.is_blank() => {
                let list = opt.arg.as_deref().unwrap_or("");
                let mut names = resolve_varlist(session.dataset(), list, false)?;
                if names.len() > 1 {
                    return Err(too_many_variables());
                }
                self.hour_var = names.pop();
                return Ok(true);
            }
            _ => return Ok(false),
        };
        let Some(text) = opt.arg.as_deref() else {
            return Err(SessionError::option_not_allowed(n));
        };
        // Black-box Stata 19.5: `msize()` keeps an earlier list, `msize( )` and `msize("")` do not.
        if opt.is_given() {
            *list = text.to_string();
            if opt_is(n, "mlabels", 2) {
                *list = marker_labels(session, text, names)?;
            }
        }
        Ok(true)
    }

    /// The palette slot that `pstyle()` names for the `k`-th variable.
    fn slot(&self, k: usize) -> Option<usize> {
        symbols::plot_style(&list_word(&self.plot, k), "line bar box area arrow dot pie")
    }

    /// The palette slot and the style of the next layer of `spec`, which has the slot `usual`
    /// without `pstyle()`.
    fn look(&self, spec: &mut PlotSpec, usual: usize) -> (u8, LayerStyle) {
        let mut style = LayerStyle::default();
        if self.slot(0).is_some() {
            let slots = spec.metadata.entry(USUAL_SLOTS.to_string());
            slots.or_insert_with(|| json!({}))[spec.layers.len().to_string()] = json!(usual);
        }
        let mut slot = self.slot(0).unwrap_or(usual);
        (take_slot(&mut slot, &mut style), style)
    }

    /// Whether the plot of the `k`-th variable has no markers. Black-box Stata 19.5: only these
    /// words hide them, and a symbol shows those of `mstyle(none)`.
    fn are_hidden(&self, k: usize) -> bool {
        match list_word(&self.symbol, k).as_str() {
            "none" | "i" => true,
            "." if list_word(&self.style, k) == "none" => true,
            _ => self.colors.hide_markers(k),
        }
    }

    /// Take the options of `lineopts()`, which are those of one line.
    fn read_line(
        &mut self,
        session: &StataSession,
        opt: &ParsedOption,
    ) -> Result<(), SessionError> {
        for opt in graph_options(opt.arg.as_deref().unwrap_or(""))? {
            if !self.take(session, &opt, true)? {
                self.colors.take(&opt);
            }
        }
        Ok(())
    }

    /// Give the line that is the last layer of `spec` the look that these options name.
    fn paint_line(&self, spec: &mut PlotSpec) {
        let Some(mut layer) = spec.layers.pop() else {
            return;
        };
        if self.slot(0).is_some()
            && let PlotLayer::Line {
                palette_slot,
                style,
                ..
            } = &mut layer
        {
            let (slot, own) = self.look(spec, usize::from(palette_slot.unwrap_or(0)));
            (*palette_slot, *style) = (Some(slot), own);
        }
        self.colors.paint(0, &mut layer, "", false, 1.0);
        spec.layers.push(layer);
    }

    /// Whether the line of the `k`-th variable has gaps at missing values. Black-box Stata 19.5:
    /// only with `cmissing(n)`.
    fn has_gaps(&self, k: usize) -> bool {
        matches!(list_word(&self.missing, k).as_str(), "n" | "no")
    }

    /// `r(100)` when `mlabel()` has the plotted variable `name` of a plot of computed points.
    fn refuse_label(&self, name: &str) -> Result<(), SessionError> {
        if self.label.split_whitespace().any(|word| word == name) {
            return Err(SessionError::runtime(100, "varlist required"));
        }
        Ok(())
    }

    /// Paint and label the markers of `rows`, which are those of `layer`, or hide them.
    fn mark(
        &self,
        session: &StataSession,
        spec: &mut PlotSpec,
        layer: usize,
        rows: impl Iterator<Item = usize>,
    ) -> Result<(), SessionError> {
        let symbol = list_word(&self.symbol, 0);
        (self.colors).paint(0, &mut spec.layers[layer], &symbol, false, 1.0);
        set_symbol(spec, layer, &symbol);
        if self.are_hidden(0) {
            set_of_layer(spec, MARKER_SIZES, layer, json!([]));
        }
        if let Some(labels) = self.labels(session, 0, rows, 3.0)? {
            set_of_layer(spec, MARKER_LABELS, layer, labels);
        }
        Ok(())
    }

    /// The hour of `mlabposition()` for the `k`-th variable, by the rule of `legend(position())`.
    fn hour(&self, k: usize, default: f64) -> Result<f64, SessionError> {
        let hour = match list_word(&self.hour, k).as_str() {
            "." => None,
            word => clock_position(word)?,
        };
        Ok(hour.map_or(default, |hour| hour as f64))
    }

    /// The texts and hours of the labels at the markers of `rows` for the `k`-th variable, if it
    /// has labels. Black-box Stata 19.5: a value label, or the value in the format of its variable.
    /// Another hour than `0` to `12` is twelve o'clock, none is `default`.
    fn labels(
        &self,
        session: &StataSession,
        k: usize,
        rows: impl Iterator<Item = usize>,
        default: f64,
    ) -> Result<Option<serde_json::Value>, SessionError> {
        let name = list_word(&self.label, k);
        let Some(variable) = session.dataset().variable(&name) else {
            return Ok(None);
        };
        let hours = match &self.hour_var {
            // A string variable has no hours.
            Some(name) => numeric_column(session, name).unwrap_or_default(),
            None => Vec::new(),
        };
        let hour = self.hour(k, default)?;
        let format = list_word(&self.format, k);
        let has_value_labels = value_label_map(session, &name).is_some();
        let label = |row: usize| {
            let atom = key_atom(variable.data().get(row));
            let (mut text, label) = atom_text(session, &name, &atom);
            // Black-box Stata 19.5: no format changes a number without a label among those with.
            if let (KeyAtom::Num(StataNum::Finite(v)), true) = (&atom, has_value_labels) {
                text = crate::session::format_macro_number(*v);
            } else if let (KeyAtom::Num(value), true) = (&atom, format.starts_with('%')) {
                let shown = crate::runtime::expr_ext::format_display(*value, &format);
                text = shown.map_or(text, |shown| shown.trim().to_string());
            }
            let hour = hours.get(row).copied().flatten().unwrap_or(hour);
            let is_hour = (0.0..=12.0).contains(&hour) && hour.fract() == 0.0;
            json!([label.unwrap_or(text), if is_hour { hour } else { 12.0 }])
        };
        Ok(Some(rows.map(label).collect()))
    }
}

/// The `k`-th word of `msize(list)` or `mlabel(list)`, `.` when there is none. `=` repeats the word
/// before it, and a last `..` does so for all that follow.
fn list_word(list: &str, k: usize) -> String {
    let tokens = split_quoted_tokens(list).unwrap_or_default();
    let last = tokens.last().filter(|token| *token == "..");
    let mut word = ".";
    for i in 0..=k {
        let token = tokens.get(i).or(last);
        match token.map_or(".", |t| strip_enclosing_quotes(t).trim()) {
            ".." | "=" => {}
            "" => word = ".",
            other => word = other,
        }
    }
    word.to_string()
}

/// `points` as `connect(word)` joins them: with the corners of steps, where lines begin, and which
/// points are corners. The lines already begin anew at `starts`. Black-box Stata 19.5: any other
/// word is a straight line.
fn connect_points(
    word: &str,
    points: &[(f64, f64)],
    starts: &[usize],
) -> (Vec<(f64, f64)>, Vec<usize>, Vec<bool>) {
    let is_flat_first = word == "J" || opt_is(word, "stairstep", 1);
    let has_steps = is_flat_first || opt_is(word, "stepstair", 4);
    let is_apart = word == "i" || opt_is(word, "none", 1);
    let is_ascending = word == "L" || opt_is(word, "ascending", 1);
    let (mut joined, mut lines, mut is_corner) = (Vec::new(), Vec::new(), Vec::new());
    for (k, &(x, y)) in points.iter().enumerate() {
        if let Some(&(x0, y0)) = points[..k].last() {
            if starts.binary_search(&k).is_ok() || is_apart || is_ascending && x < x0 {
                lines.push(joined.len());
            } else if has_steps {
                joined.push(if is_flat_first { (x, y0) } else { (x0, y) });
                is_corner.push(true);
            }
        }
        joined.push((x, y));
        is_corner.push(false);
    }
    (joined, lines, is_corner)
}

/// `values` of the points of a line, with `null` for its corners.
fn without_corners(values: &serde_json::Value, is_corner: &[bool]) -> serde_json::Value {
    let mut values = values.as_array().into_iter().flatten();
    let value = |&is_corner: &bool| (!is_corner).then(|| values.next()).flatten().cloned();
    is_corner.iter().map(value).collect()
}

/// The words of `mlabel(list)`: `.` or a variable, else `r(111)`, or any if there need be no
/// `names`. Black-box Stata 19.5: quotes do not count here, so `"" s` is `s`.
fn marker_labels(session: &StataSession, list: &str, names: bool) -> Result<String, SessionError> {
    let bare = |word: &String| strip_enclosing_quotes(word).to_string();
    let words: Vec<String> = split_quoted_tokens(list)?.iter().map(bare).collect();
    let words = words.join(" ");
    if !names || is_blank(&words) {
        return Ok(words.trim().to_string());
    }
    if words.contains('=') {
        return Err(SessionError::runtime(101, "= not allowed in mlabel()"));
    }
    let is_unnamed = |word: &str| matches!(word, "." | "..");
    if words.split_whitespace().all(is_unnamed) {
        return Err(too_few_variables());
    }
    let mut labels = Vec::new();
    for word in words.split_whitespace() {
        match word {
            "." => labels.push(word.to_string()),
            ".." => return Err(SessionError::syntax(".. invalid name")),
            // A pattern of several variables labels nothing.
            _ => match resolve_varlist(session.dataset(), word, false)?.as_slice() {
                [name] => labels.push(name.clone()),
                _ => labels.push(".".to_string()),
            },
        }
    }
    Ok(labels.join(" "))
}

fn is_blank(list: &str) -> bool {
    list.trim().is_empty()
}

/// The size of the markers of the `k`-th variable under `msize(list)`, relative to a normal one,
/// which has the size `normal`. Only markers with weights read it. Black-box Stata 19.5: another
/// word is `medium`.
fn marker_scale(list: &str, k: usize, normal: f64) -> f64 {
    let word = list_word(list, k);
    let parse = |word: &str| word.parse().ok().filter(|v: &f64| v.is_finite());
    let number = |unit: &str| parse(word.strip_suffix(unit)?);
    let size = match word.as_str() {
        "." => normal,
        "small" => 1.0,
        "zero" => 0.0,
        "vtiny" => 0.1,
        "tiny" => 1.0 / 3.0,
        "vsmall" => 0.5,
        "medsmall" => 1.2,
        "medlarge" => 1.8736,
        "large" => 2.3335,
        "vlarge" => 3.0004,
        "huge" => 4.674,
        "vhuge" => 5.334,
        "ehuge" => 10.675,
        _ => (word.strip_prefix('*').and_then(parse))
            .map(|times| times * normal)
            .or_else(|| Some(0.96 * number("").or_else(|| number("rs"))?))
            .or_else(|| Some(0.2963 * number("pt")?))
            .or_else(|| Some(21.333 * number("in")?))
            .or_else(|| Some(8.399 * number("cm")?))
            .unwrap_or(MEDIUM_MARKER),
    };
    (size / normal).clamp(0.0, 1e6)
}

/// The size of `medium` markers in [`marker_scale`].
const MEDIUM_MARKER: f64 = 1.4733;

/// The default title for two variables. Black-box Stata 19.5: one text if both have the same.
fn pair_title(session: &StataSession, first: &str, second: &str) -> String {
    let (first, second) = (var_label(session, first), var_label(session, second));
    if first == second {
        return first;
    }
    format!("{first}/{second}")
}

/// Read the options of `plots`; their graph options go to `gopts`.
fn parse_twoway_plots(
    session: &StataSession,
    (plots, (conditions, options)): TwowayParts,
    gopts: &mut GraphOptions,
) -> Result<TwowayPlots, SessionError> {
    let (mut cmds, mut plots, mut taken) = (Vec::new(), plots.into_iter(), Ok(()));
    // Black-box Stata 19.5: the last option in the text counts, but errors of plots come first.
    for (before, text) in options {
        for plot in plots.by_ref().take(before - cmds.len()) {
            cmds.push(parse_plot(session, plot?, gopts)?);
        }
        taken = taken.and(gopts.take_all(&text));
    }
    let (prefix, g_if, g_in) = extract_if_in(&conditions)?;
    if !prefix.trim().is_empty() {
        let message = format!("{} invalid", prefix.trim());
        return Err(SessionError::syntax(message));
    }
    taken?;
    gopts.settle_by(session)?;
    for cmd in &cmds {
        // Black-box Stata 19.5: which axes of each plot show a variable, with its format. The x
        // axis has that of the first plot on the last y axis.
        use TwKind as K;
        let (x, y) = match cmd.kind {
            K::Lfit | K::Lfitci | K::Qfit | K::Qfitci | K::Lpoly | K::Lpolyci => (None, None),
            K::Kdensity | K::Function | K::Scatteri | K::Pci => (None, None),
            K::Histogram | K::Lowess | K::Fpfit | K::Fpfitci => (cmd.vars.last(), None),
            K::Pc | K::Pcscatter => (cmd.vars.get(1), cmd.vars.first()),
            K::Contour | K::Contourline => (cmd.vars.last(), cmd.vars.get(1)),
            _ => (cmd.vars.last(), cmd.vars.first()),
        };
        let (x, y) = if cmd.horizontal { (y, x) } else { (x, y) };
        for &axis in &cmd.yaxis {
            if let std::collections::btree_map::Entry::Vacant(free) = gopts.axis_vars.entry(axis) {
                free.insert(y.cloned());
                gopts.axis_vars.insert(0, x.cloned());
            }
        }
    }
    Ok(TwowayPlots {
        cmds,
        if_expr: g_if,
        in_range: g_in,
    })
}

/// `tq` for the display format `%tq` or `%q`.
fn time_unit(format: &str) -> String {
    let unit = format.trim_start_matches(['%', '-']);
    let unit = unit.strip_prefix('t').unwrap_or(unit);
    format!("t{}", unit.get(..1).unwrap_or(""))
}

/// The labels in `list`, where `1990.2` is the second week, month, quarter or half-year of 1990 if
/// `format` counts these (black-box Stata 19.5). `xlabel()` reads `1990.10` as the number `1990.1`.
fn year_periods(list: &str, format: &str, is_number: bool) -> String {
    let unit = time_unit(format);
    let ends_word = |c: char| c.is_whitespace() || "()/:[]".contains(c);
    let mut numbers = String::new();
    for part in list.split_inclusive(ends_word) {
        let word = part.trim_end_matches(ends_word);
        let value = word.parse::<f64>().ok().filter(|_| is_number);
        let period = value.map_or(word.to_string(), |value| value.to_string());
        let date = period.split_once('.').and_then(|(year, number)| {
            let date = format!("{year}{}{number}", &unit[1..]);
            crate::expr::date_literal_value(&unit, &date)
        });
        let is_counted = matches!(unit.as_str(), "tw" | "tm" | "tq" | "th");
        let date = date.filter(|_| is_counted);
        numbers += &date.map_or(word.to_string(), |date| date.to_string());
        numbers += &part[word.len()..];
    }
    numbers
}

/// The date `word`, read by the display format of the variable on the x axis, which may not be one
/// for times of day. Black-box Stata 19.5: `1990-1` and `1990jan` are months, like `1990m1`.
fn time_date(word: &str, format: &str) -> Option<f64> {
    let unit = time_unit(format);
    let month = || {
        let date = crate::runtime::expr_ext::parse_date_with_mask(word.as_bytes(), b"YM", None);
        let day = date.filter(|_| unit == "tm")?;
        let (year, month, _) = crate::runtime::expr_ext::civil_from_days(day);
        Some((year - 1960) * 12 + i64::from(month) - 1)
    };
    let period = || {
        let (year, rest) = word.split_at_checked(4)?;
        let rest = rest.trim_start_matches(|c: char| !c.is_alphanumeric());
        let number = rest.strip_prefix(char::is_alphabetic).unwrap_or(rest);
        crate::expr::date_literal_value(&unit, &format!("{year}{}{number}", &unit[1..]))
    };
    let date = crate::expr::date_literal_value(&unit, word);
    let date = date.or_else(month).or_else(period)?;
    Some(date as f64).filter(|_| !unit.eq_ignore_ascii_case("tc"))
}

/// `list` with numbers for its dates. Black-box Stata 19.5: it holds numbers, dates, and `a(d)b`
/// with either at both ends, but neither `a/b` nor `to`: `15/3/2005` is one date.
fn time_numbers(list: &str, format: &str) -> Option<String> {
    let ends_word = |c: char| c.is_whitespace() || "()".contains(c);
    let mut numbers = String::new();
    for part in list.split_inclusive(ends_word) {
        let word = part.trim_end_matches(ends_word);
        let is_step = numbers.ends_with('(');
        if word.is_empty() || word.parse().is_ok_and(f64::is_finite) {
            numbers += word;
        } else {
            numbers += &time_date(word, format).filter(|_| !is_step)?.to_string();
        }
        numbers += &part[word.len()..];
    }
    Some(numbers)
}

/// The numbers of `tscale(range(list))`. Black-box Stata 19.5: if the x variable has one of the
/// formats below, up to 100 numbers and dates, also `1990.1`; parentheses only part them, so that
/// the step of `a(d)b` is a number of the range too. Else, also with `%tc`, `%tg` or `%-tq`, it is a
/// list of numbers. Neither holds `a/b` or `to`, and the list no `a[d]b` or `a b : c`. Numbers in
/// quotes are not supported.
fn time_range(list: &str, format: &str) -> Result<Vec<f64>, SessionError> {
    let invalid = || SessionError::runtime(121, "option tscale(range()) invalid");
    if list.contains(['/', ',', '"']) || list.split_whitespace().any(|word| word == "to") {
        return Err(invalid());
    }
    let of_dates = ["%d", "%td", "%tw", "%tm", "%tq", "%th", "%ty"];
    if !of_dates.iter().any(|start| format.starts_with(start)) {
        if list.contains(['[', ':']) {
            return Err(invalid());
        }
        return range_numbers(list);
    }
    let is_step = |text: &str| {
        let mut words = text.split(')').next().unwrap_or("").split_whitespace();
        words.next().is_some_and(|step| !is_missing_word(step)) && words.next().is_none()
    };
    if !list.split('(').skip(1).all(is_step) {
        return Err(invalid());
    }
    let list = list.replace(['(', ')'], " ");
    let words: Vec<&str> = list.split_whitespace().collect();
    if words.len() > 100 {
        return Err(invalid());
    }
    let words = words.iter().filter(|word| !is_missing_word(word));
    let number = |word: &&str| {
        let number = time_numbers(word, format)?;
        year_periods(&number, format, false).parse().ok()
    };
    let numbers: Option<Vec<f64>> = words.map(number).collect();
    numbers.ok_or_else(invalid)
}

/// The lines of `tline(arg)`. Black-box Stata 19.5: a list of numbers, or else words of which each
/// is a number, a date or a range, in which `1990.1` is a date too, and texts in quotes: each one
/// number or date, in which blanks and commas count for nothing.
fn time_lines(arg: &str, format: &str) -> Result<Vec<f64>, SessionError> {
    if let Ok(lines) = numlist_arg(Some(arg)) {
        return Ok(lines);
    }
    let invalid = || SessionError::syntax("option tline() invalid");
    let mut lines = Vec::new();
    for word in crate::commands::split_tokens(split_options(arg).0, true).0 {
        let text = unquote_stata_string(&word)?;
        let date = text.replace(|c: char| c.is_whitespace() || c == ',', "");
        let is_number = date.parse::<f64>().is_ok();
        let is_list = date.contains('(') || is_number && date != text.trim();
        // A step that stands alone is a number like any other.
        let alone = date.strip_prefix('(').map(|word| word.replace(')', " "));
        let numbers = time_numbers(&alone.unwrap_or(date), format);
        let numbers = numbers.filter(|list| !is_blank(list) && (text == word || !is_list));
        let numbers = numbers.ok_or_else(invalid)?;
        let is_plain = numbers == text.trim() && !numbers.contains('(');
        let dates = year_periods(&numbers, format, false);
        let numbers = if is_plain { numbers } else { dates };
        let numbers = crate::runtime::control_flow::expand_numlist(&numbers);
        lines.extend(numbers.map_err(|_| invalid())?);
    }
    Ok(lines)
}

/// The range that `list` starts with, with an end that lets labels go on, and what follows it.
/// Black-box Stata 19.5: the last label may be up to 0.48 steps past the end, as in `1980(5)2018`,
/// and `0(0)40` has none. Descending ranges are those of any list of numbers.
fn first_range(list: &str) -> Option<(String, &str)> {
    let (first, rest) = list.split_once('(')?;
    let (step, rest) = rest.split_once(')')?;
    let (end, rest) = rest.trim_start().split_once(' ')?;
    let number = |text: &str| text.trim().parse::<f64>().ok().filter(|n| n.is_finite());
    let (from, by, to) = (number(first)?, number(step)?, number(end)?);
    let range = match by > 0.0 {
        true => format!("{first}({step}){} ", to + 0.48 * by),
        false => String::new(),
    };
    Some((range, rest)).filter(|_| to > from)
}

/// The graph of the plots in `views`, coloured from palette slot `next_slot` on. The last one is
/// that of the panel of `by(, total)` if there is one, the first one that of the other panels.
fn build_twoway_plots(
    session: &StataSession,
    views: &[TwowayView],
    command: &str,
    gopts: &mut GraphOptions,
    mut next_slot: usize,
) -> Result<PlotSpec, SessionError> {
    let (cmds, global_mask) = (&views[0].cmds, &views[0].all);

    // The cuts of each contour plot. Black-box Stata 19.5: with `by()`, those of its first panel.
    let mut cuts: BTreeMap<usize, Vec<f64>> = BTreeMap::new();
    // Series and palette slots (visual spec 2.2).
    let mut series: Vec<Series> = Vec::new();
    let mut usual_slots = BTreeMap::new();
    for (ci, cmd) in cmds.iter().enumerate() {
        match (cmd.kind, &cmd.function, cmd.vars.as_slice()) {
            (TwKind::Scatteri | TwKind::Pci, _, _) => {
                let mut style = LayerStyle::default();
                let slot = take_slot(&mut next_slot, &mut style);
                series.push(Series {
                    kind: cmd.kind,
                    cmd: ci,
                    ys: vec!["y".to_string()],
                    x: "x".to_string(),
                    x_title: String::new(),
                    label: String::new(),
                    slot,
                    style,
                });
            }
            (TwKind::Pc | TwKind::Pcscatter, _, [y1, x1, y2, x2]) => {
                let mut style = LayerStyle::default();
                let slot = take_slot(&mut next_slot, &mut style);
                series.push(Series {
                    kind: cmd.kind,
                    cmd: ci,
                    ys: vec![y1.clone(), x1.clone(), y2.clone(), x2.clone()],
                    x: x1.clone(),
                    x_title: pair_title(session, x1, x2),
                    label: pair_title(session, y1, y2),
                    slot,
                    style,
                });
            }
            (TwKind::Function, Some(f), _) => {
                let mut style = LayerStyle::default();
                let slot = take_slot(&mut next_slot, &mut style);
                series.push(Series {
                    kind: TwKind::Function,
                    cmd: ci,
                    ys: vec![f.name.clone()],
                    x: "x".to_string(),
                    x_title: "x".to_string(),
                    label: f.name.clone(),
                    slot,
                    style,
                });
            }
            (TwKind::Kdensity, _, [x]) => {
                let mut style = LayerStyle::default();
                let slot = take_slot(&mut next_slot, &mut style);
                series.push(Series {
                    kind: TwKind::Kdensity,
                    cmd: ci,
                    ys: vec![x.clone()],
                    x: x.clone(),
                    x_title: var_label(session, x),
                    label: format!("kdensity {x}"),
                    slot,
                    style,
                });
            }
            (TwKind::Histogram, _, [x]) => {
                let mut style = LayerStyle::default();
                let slot = take_slot(&mut next_slot, &mut style);
                let scale = cmd.smooth.histogram.scale.unwrap_or_default();
                series.push(Series {
                    kind: TwKind::Histogram,
                    cmd: ci,
                    ys: vec![x.clone()],
                    x: x.clone(),
                    x_title: var_label(session, x),
                    label: scale.title().into(),
                    slot,
                    style,
                });
            }
            (kind, _, [y, x]) if kind.is_fit() => {
                let ys = vec![y.clone()];
                let paired = series
                    .iter()
                    .rev()
                    .find(|s| s.kind == TwKind::Scatter)
                    .filter(|s| s.ys == ys && s.x == *x && cmds[s.cmd].qualifier == cmd.qualifier);
                let (slot, style) = match paired {
                    Some(p) => (p.slot, p.style.clone()),
                    None => {
                        let mut style = LayerStyle::default();
                        (take_slot(&mut next_slot, &mut style), style)
                    }
                };
                let x_title = var_label(session, x);
                if kind.is_ci() {
                    series.push(Series {
                        kind,
                        cmd: ci,
                        ys: ys.clone(),
                        x: x.clone(),
                        x_title: x_title.clone(),
                        label: format!("{}% CI", fmt_level(cmd.fit.level)),
                        slot,
                        style: style.clone(),
                    });
                }
                if !kind.is_ci() || !cmd.fit.nofit {
                    let line = kind.fit_line();
                    let label = match line {
                        TwKind::Lowess => format!("lowess {y} {x}"),
                        TwKind::Mspline => format!("mspline {y} {x}"),
                        TwKind::Mband => format!("mband {y} {x}"),
                        TwKind::Lpoly => "lpoly smooth".to_string(),
                        _ => "Fitted values".to_string(),
                    };
                    series.push(Series {
                        kind: line,
                        cmd: ci,
                        ys,
                        x: x.clone(),
                        x_title,
                        label,
                        slot,
                        style,
                    });
                }
            }
            (kind, _, [z, y, x]) if kind.is_contour() => {
                let [xs, ys, zs] = [x, y, z].map(|name| numeric_column(session, name));
                let (xs, ys, zs) = (xs?, ys?, zs?);
                let used = |view: &TwowayView| -> Vec<bool> {
                    let has_point = |r: usize| xs[r].and(ys[r]).is_some();
                    let used = |r: usize| view.all[r] && view.rows[ci][r] && has_point(r);
                    (0..xs.len()).map(used).collect()
                };
                let (used, in_total) = (used(&views[0]), used(&views[views.len() - 1]));
                let rows = match &gopts.by {
                    Some(by) => by_and_total_panels(session, by, &used, &in_total)
                        .map_or_else(|_| Vec::new(), |mut panels| panels.remove(0).1),
                    None => (0..xs.len()).filter(|&r| used[r]).collect(),
                };
                let values: Vec<f64> = rows.iter().filter_map(|&r| zs[r]).collect();
                let plot_cuts = cmd.smooth.contour.cuts(&gopts.z_labels, &values)?;
                let slot = take_slot(&mut next_slot, &mut LayerStyle::default());
                let lines = kind == TwKind::Contourline;
                let count = plot_cuts.len() + usize::from(!lines);
                let z_name = (gopts.z_title.as_ref()).map_or_else(|| z.clone(), |t| t.join(" "));
                let rounded = |k: usize| format!("{:.5e}", plot_cuts[k]).parse();
                let shown = |k: usize| fmt_plain(rounded(k).unwrap_or(0.0));
                for level in (0..count).rev() {
                    let label = match level {
                        k if lines => format!("{z_name} = {}", shown(k)),
                        _ if count == 1 => z_name.clone(),
                        0 => format!("{z_name} \u{2264} {}", shown(0)),
                        k if k + 1 == count => format!("{z_name} > {}", shown(k - 1)),
                        k => format!("{} \u{2013} {}", shown(k - 1), shown(k)),
                    };
                    series.push(Series {
                        kind,
                        cmd: ci,
                        ys: vec![z.clone(), y.clone()],
                        x: x.clone(),
                        x_title: var_label(session, x),
                        label,
                        slot,
                        style: LayerStyle {
                            color: (cmd.smooth.contour.color(lines, level, count))
                                .or_else(|| cmd.markers.colors.line(0, color(slot))),
                            line_width: (cmd.smooth.contour.line_widths.get(level))
                                .map_or(cmd.line_width, |width| *width)
                                .or((!lines).then_some(0.5)),
                            line_pattern: cmd.line_pattern.clone(),
                            fill_opacity: Some(1.0),
                            ..LayerStyle::default()
                        },
                    });
                }
                cuts.insert(ci, plot_cuts);
            }
            (kind, _, [y1, y2, x]) if kind.is_range() => {
                let mut style = LayerStyle::default();
                let slot = if matches!(kind, TwKind::Rcap | TwKind::Rcapsym) {
                    match series.last() {
                        Some(prev)
                            if matches!(
                                prev.kind,
                                TwKind::Scatter | TwKind::Connected | TwKind::Line
                            ) =>
                        {
                            style = prev.style.clone();
                            prev.slot
                        }
                        _ => RCAP_NEUTRAL_SLOT,
                    }
                } else {
                    take_slot(&mut next_slot, &mut style)
                };
                series.push(Series {
                    kind,
                    cmd: ci,
                    ys: vec![y1.clone(), y2.clone()],
                    x: x.clone(),
                    x_title: var_label(session, x),
                    label: pair_title(session, y1, y2),
                    slot,
                    style,
                });
            }
            (kind, _, [ys @ .., x]) if !ys.is_empty() && !kind.is_range() && !kind.is_fit() => {
                for y in ys {
                    let mut style = LayerStyle::default();
                    let slot = take_slot(&mut next_slot, &mut style);
                    series.push(Series {
                        kind,
                        cmd: ci,
                        ys: vec![y.clone()],
                        x: x.clone(),
                        x_title: var_label(session, x),
                        label: var_label(session, y),
                        slot,
                        style,
                    });
                }
            }
            _ => return Err(too_few_variables()),
        }
    }
    // Black-box Stata 19.5: `pstyle()` changes no other plot, so each has its usual color first.
    for i in 0..series.len() {
        let first = series.partition_point(|s| s.cmd < series[i].cmd);
        let s = &mut series[i];
        let is_one = s.kind.is_fit() || s.kind.is_ci();
        let given = (cmds[s.cmd].markers).slot(if is_one { 0 } else { i - first });
        if let Some(mut slot) = given.filter(|_| !s.kind.is_contour()) {
            s.style = LayerStyle::default();
            usual_slots.insert(i, s.slot);
            s.slot = take_slot(&mut slot, &mut s.style);
        }
    }

    // Column caches: plotted variables, `sort()` keys, `function` `range(varname)`.
    let mut columns: BTreeMap<String, Vec<Option<f64>>> = BTreeMap::new();
    let mut sort_keys: BTreeMap<String, Vec<KeyAtom>> = BTreeMap::new();
    let sort_names = |s: &Series| -> Vec<String> {
        match (&cmds[s.cmd].sort_by, s.kind.sortable()) {
            // Paired coordinates (`y1 x1 y2 x2`) are sorted by the second x.
            (Some(SortSpec::X), true) => vec![s.ys.get(3).unwrap_or(&s.x).clone()],
            (Some(SortSpec::Vars(v)), true) => v.clone(),
            _ => Vec::new(),
        }
    };
    for s in &series {
        let mut needed: Vec<&String> = Vec::new();
        if matches!(s.kind, TwKind::Scatteri | TwKind::Pci) {
            // Immediate points need no dataset variables.
        } else if s.kind == TwKind::Function {
            if let Some(FunctionSpec {
                range: FunctionRange::Var(v),
                ..
            }) = &cmds[s.cmd].function
            {
                needed.push(v);
            }
        } else {
            needed.extend(s.ys.iter().chain(std::iter::once(&s.x)));
        }
        for v in needed {
            if !columns.contains_key(v) {
                columns.insert(v.clone(), numeric_column(session, v)?);
            }
        }
        for name in sort_names(s) {
            if let std::collections::btree_map::Entry::Vacant(slot) = sort_keys.entry(name) {
                let col = key_column(session, slot.key())?;
                slot.insert(col);
            }
        }
    }
    let mut cluster_keys: BTreeMap<String, Vec<KeyAtom>> = BTreeMap::new();
    for cmd in cmds {
        for v in &cmd.fit.cluster_vars {
            if !cluster_keys.contains_key(v) {
                cluster_keys.insert(v.clone(), key_column(session, v)?);
            }
        }
    }
    let column = |name: &str| -> Result<&Vec<Option<f64>>, SessionError> {
        columns
            .get(name)
            .ok_or_else(|| SessionError::runtime(111, format!("variable {name} not found")))
    };

    let is_total = |panel: &PlotPanel| panel.by_values.is_empty();
    let mut panels: Vec<(Option<PlotPanel>, Vec<usize>, &TwowayView)> = match &gopts.by {
        Some(by) => by_and_total_panels(session, by, global_mask, &views[views.len() - 1].all)?
            .into_iter()
            .map(|(p, rows)| {
                let view = if is_total(&p) { views.last() } else { None };
                (Some(p), rows, view.unwrap_or(&views[0]))
            })
            .collect(),
        None => vec![(
            None,
            (0..global_mask.len()).filter(|&r| global_mask[r]).collect(),
            &views[0],
        )],
    };

    if let Some(by) = &gopts.by {
        session.inner_sort_by_names(&by.vars);
    }
    for (k, s) in series.iter().enumerate() {
        // Several variables of one plot are sorted together.
        if k > 0 && series[k - 1].cmd == s.cmd {
            continue;
        }
        let names = sort_names(s);
        let keys: Vec<&Vec<KeyAtom>> = names.iter().map(|name| &sort_keys[name]).collect();
        for (_, rows, view) in &panels {
            let rows: Vec<usize> = (rows.iter().copied())
                .filter(|&row| view.rows[s.cmd][row])
                .collect();
            let compare = |a: &usize, b: &usize| {
                let by_key = keys.iter().map(|key| key[*a].cmp_key(&key[*b]));
                by_key.fold(Ordering::Equal, Ordering::then)
            };
            let run = Run::by(rows.iter().copied(), compare);
            if !run.rises && !run.falls {
                session.skip_sort((run.count - 1) / 2);
            }
            let x = columns.get(&s.x);
            let values = || rows.iter().filter_map(|&row| x?[row]);
            match s.kind {
                TwKind::Kdensity => session.inner_value_sort(values()),
                TwKind::Lpoly | TwKind::Lpolyci => {
                    let y = s.ys.first().and_then(|y| columns.get(y));
                    let has_both = |row: &&usize| {
                        x.is_some_and(|x| x[**row].is_some())
                            && y.is_none_or(|y| y[**row].is_some())
                    };
                    let mut kept = vec![false; global_mask.len()];
                    rows.iter()
                        .filter(has_both)
                        .for_each(|&row| kept[row] = true);
                    session.count_lpoly_sorts(&kept, &s.x);
                }
                _ => {}
            }
        }
    }

    let legend_defaults: Vec<String> = series.iter().map(|s| s.label.clone()).collect();
    // `finish_layers` chooses the labels of added plots, with those of the whole graph.
    let own = LegendOptions::default();
    let options = [&gopts.legend, &own][usize::from(command.is_empty())];
    let (mut legend, mut legend_order) = resolve_legend(options, &legend_defaults);

    let mut spec = PlotSpec::new("", PlotKind::Twoway);
    spec.command = Some(command.to_string());
    let mut subpaths = serde_json::Map::new();
    let mut area_opts = serde_json::Map::new();
    let (mut sized, mut labelled) = (serde_json::Map::new(), serde_json::Map::new());
    let mut fits_meta: Vec<serde_json::Value> = Vec::new();
    let mut layer_axes: Vec<Vec<u8>> = Vec::new();
    // Black-box Stata 19.5: a fit that has too few rows takes its panel away, also beside other
    // plots, and is an error without `by()`: one row for `lfit`, `lfitci` and `kdensity` (they draw
    // nothing without any), and fewer than two for `lpoly`. Others need a row in each panel that is
    // still there, `fpfit` one with a value of x: `mband` and `mspline` after all other plots.
    let is_late = |s: &&Series| matches!(s.kind, TwKind::Mband | TwKind::Mspline);
    let late = series.iter().filter(is_late);
    for s in series.iter().filter(|s| !is_late(s)).chain(late) {
        let needs_rows = match s.kind {
            TwKind::Lfit | TwKind::Lfitci | TwKind::Kdensity => false,
            TwKind::Lpoly | TwKind::Lpolyci => true,
            TwKind::Fpfit | TwKind::Fpfitci | TwKind::Mband | TwKind::Mspline => {
                let x = column(&s.x)?;
                for (_, rows, view) in &panels {
                    let mask = &view.rows[s.cmd];
                    let is_used = |&row: &usize| mask[row] && (!s.kind.is_fp() || x[row].is_some());
                    if !rows.iter().any(is_used) {
                        return Err(SessionError::syntax("no observations"));
                    }
                }
                continue;
            }
            _ => continue,
        };
        let count = |rows: &[usize], view: &TwowayView| -> Result<usize, SessionError> {
            let (x, y) = (column(&s.x)?, column(&s.ys[0])?);
            let weights = match &view.cmds[s.cmd].weight {
                Some((_, exp)) => Some(standalone::eval_weight_column(session, exp)?),
                None => None,
            };
            let has_weight = |row: usize| weights.as_ref().is_none_or(|w| w[row] > Some(0.0));
            let mask = &view.rows[s.cmd];
            let used = |row: usize| mask[row] && x[row].and(y[row]).is_some() && has_weight(row);
            Ok(rows.iter().filter(|&&row| used(row)).count())
        };
        let mut kept = Vec::with_capacity(panels.len());
        for (panel, rows, view) in panels {
            match count(&rows, view)? {
                0 if needs_rows && panel.is_none() => {
                    return Err(SessionError::runtime(2000, "no observations"));
                }
                1 if panel.is_none() => {
                    return Err(SessionError::runtime(2001, "insufficient observations"));
                }
                n if n == 1 || n == 0 && needs_rows => {}
                _ => kept.push((panel, rows, view)),
            }
        }
        if kept.is_empty() {
            return Err(SessionError::syntax("no panel has enough observations"));
        }
        panels = kept;
    }
    let mask_of = |rows: &[usize], mask: &[bool]| {
        let mut both = vec![false; mask.len()];
        rows.iter().for_each(|&row| both[row] = mask[row]);
        both
    };
    let weights = SmootherWeights::default();
    let draw_order: Vec<usize> = if gopts.below {
        (0..series.len()).rev().collect()
    } else {
        (0..series.len()).collect()
    };
    for (panel, rows, view) in &panels {
        let panel_id = panel.as_ref().map(|p| p.id.clone());
        let mut surfaces: BTreeMap<usize, contour::Surface> = BTreeMap::new();
        // The line and the band of one plot are two layers of the same fit.
        let mut regress_fits: BTreeMap<usize, RegressFit> = BTreeMap::new();
        let mut line_fits: BTreeMap<usize, SampleFit<LinearFit>> = BTreeMap::new();
        let mut quadratic_fits: BTreeMap<usize, SampleFit<Option<smooth::PolyFit>>> =
            BTreeMap::new();
        let mut local_fits: BTreeMap<usize, LocalFit> = BTreeMap::new();
        for &si in &draw_order {
            let s = &series[si];
            let cmd = &view.cmds[s.cmd];
            let mask = &view.rows[s.cmd];
            let mut sel: Vec<usize> = rows
                .iter()
                .copied()
                .filter(|&r| mask.get(r).copied().unwrap_or(false))
                .collect();
            let names = sort_names(s);
            if !names.is_empty() {
                let keys: Vec<&[KeyAtom]> = names
                    .iter()
                    .filter_map(|n| sort_keys.get(n).map(Vec::as_slice))
                    .collect();
                sort_rows(&mut sel, &keys);
            }
            // The plot of the `k`-th variable of the command.
            let k = si - series.partition_point(|other| other.cmd < s.cmd);
            let layer_index = spec.layers.len();
            let label = legend.labels.get(si).cloned();
            if label.as_ref().is_some_and(|label| *label != s.label) {
                let names = spec.metadata.entry(OWN_NAMES.to_string());
                names.or_insert_with(|| json!({}))[layer_index.to_string()] = json!(s.label);
            }
            let palette_slot = Some(s.slot);
            if let Some(slot) = usual_slots.get(&si) {
                let slots = spec.metadata.entry(USUAL_SLOTS.to_string());
                slots.or_insert_with(|| json!({}))[layer_index.to_string()] = json!(slot);
            }
            let style = s.style.clone();
            let panel = panel_id.clone();
            let mut layer = match s.kind {
                TwKind::Scatter
                | TwKind::Dot
                | TwKind::Line
                | TwKind::Connected
                | TwKind::Bar
                | TwKind::Spike
                | TwKind::Dropline
                | TwKind::Area => {
                    let (xcol, ycol) = (column(&s.x)?, column(&s.ys[0])?);
                    let spans = cmd.is_spanning && s.kind == TwKind::Bar;
                    let kind = if spans { TwKind::Area } else { s.kind };
                    let swap_dot = kind == TwKind::Dot && cmd.horizontal;
                    let (pairs, starts) = if spans {
                        spanning_bars(&sel, xcol, ycol)
                    } else {
                        gapped_pairs(sel.iter().map(|&r| {
                            let (xv, yv) = (xcol[r]?, ycol[r]?);
                            Some(if swap_dot { (yv, xv) } else { (xv, yv) })
                        }))
                    };
                    let is_line = matches!(
                        kind,
                        TwKind::Scatter | TwKind::Line | TwKind::Connected | TwKind::Area
                    );
                    if is_line && !starts.is_empty() {
                        subpaths.insert(layer_index.to_string(), json!(starts));
                    }
                    let mut style = style;
                    if let Some(w) = cmd.line_width {
                        style.line_width = Some(w);
                    }
                    if let Some(p) = &cmd.line_pattern {
                        style.line_pattern = Some(p.clone());
                    }
                    let nodropbase = cmd.nodropbase && !spans;
                    if kind == TwKind::Area && (cmd.horizontal || nodropbase) {
                        let mut entry = serde_json::Map::new();
                        if cmd.horizontal {
                            entry.insert("horizontal".into(), json!(true));
                        }
                        if nodropbase {
                            entry.insert("nodropbase".into(), json!(true));
                        }
                        area_opts.insert(layer_index.to_string(), serde_json::Value::Object(entry));
                    }
                    yx_layer(kind, cmd, pairs, label, panel, style, palette_slot)
                }
                TwKind::Rbar | TwKind::Rcap | TwKind::Rcapsym | TwKind::Rspike => {
                    let (y1, y2, xcol) = (column(&s.ys[0])?, column(&s.ys[1])?, column(&s.x)?);
                    let intervals = sel
                        .iter()
                        .filter_map(|&r| {
                            // Black-box Stata 19.5: `rcapsym` also draws the only end of a row.
                            let only = y1[r].or(y2[r]).filter(|_| s.kind == TwKind::Rcapsym);
                            let (x, a, b) = (xcol[r]?, y1[r].or(only)?, y2[r].or(only)?);
                            Some((x, a.min(b), a.max(b)))
                        })
                        .collect();
                    let mut style = style;
                    if s.kind == TwKind::Rbar {
                        let bw = cmd.bar_width.unwrap_or(0.0);
                        style.marker = Some(if cmd.horizontal {
                            format!("rbar-h:{bw}")
                        } else {
                            format!("rbar:{bw}")
                        });
                    } else if s.kind == TwKind::Rspike {
                        style.marker = Some(if cmd.horizontal {
                            "rspike-h".into()
                        } else {
                            "rspike".into()
                        });
                    } else if cmd.horizontal {
                        // `(y, low, high)`: the renderer draws the interval along x.
                        style.marker = Some("horizontal".into());
                    }
                    if s.kind == TwKind::Rcapsym {
                        // Markers at both ends instead of caps (`hollow` once the palette wraps).
                        style.marker = Some(if hollow(&style) {
                            "capsym-hollow".into()
                        } else {
                            "capsym".into()
                        });
                    }
                    PlotLayer::Rcap {
                        label,
                        intervals,
                        panel,
                        style,
                        palette_slot,
                    }
                }
                TwKind::Rarea | TwKind::Rline => {
                    let (y1, y2, xcol) = (column(&s.ys[0])?, column(&s.ys[1])?, column(&s.x)?);
                    let (intervals, starts) =
                        gapped_triples(sel.iter().map(|&r| Some((xcol[r]?, y1[r]?, y2[r]?))));
                    if !starts.is_empty() {
                        subpaths.insert(layer_index.to_string(), json!(starts));
                    }
                    if s.kind == TwKind::Rarea {
                        PlotLayer::Rarea {
                            label,
                            intervals,
                            panel,
                            style,
                            palette_slot,
                        }
                    } else {
                        PlotLayer::Rline {
                            label,
                            intervals,
                            panel,
                            style,
                            palette_slot,
                        }
                    }
                }
                TwKind::Contour | TwKind::Contourline => {
                    let (xcol, ycol) = (column(&s.x)?, column(&s.ys[1])?);
                    let zcol = column(&s.ys[0])?;
                    let point = |&r: &usize| Some((xcol[r]?, ycol[r]?, zcol[r]));
                    let options = &cmd.smooth.contour;
                    let lines = s.kind == TwKind::Contourline;
                    if let Entry::Vacant(slot) = surfaces.entry(s.cmd) {
                        let points: Vec<_> = sel.iter().filter_map(point).collect();
                        slot.insert(contour::Surface::new(&points, options, lines)?);
                    }
                    let surface = &surfaces[&s.cmd];
                    let first = series.partition_point(|other| other.cmd < s.cmd);
                    let cuts = &cuts[&s.cmd];
                    let level = first + cuts.len() - si;
                    let (view, (points, starts)) = if lines {
                        (TwKind::Line, surface.line(cuts[level - 1]))
                    } else {
                        area_opts.insert(layer_index.to_string(), json!({"nodropbase": true}));
                        (TwKind::Area, surface.region(cuts, level, options.heatmap))
                    };
                    subpaths.insert(layer_index.to_string(), json!(starts));
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
                TwKind::Rscatter | TwKind::Rconnected => {
                    let xcol = column(&s.x)?;
                    let has_gaps = cmd.markers.has_gaps(k);
                    let mut rows: Vec<Option<(f64, f64)>> = Vec::new();
                    for y in &s.ys {
                        let ycol = column(y)?;
                        let points = sel.iter().map(|&r| {
                            let (x, y) = (xcol[r]?, ycol[r]?);
                            Some(if cmd.horizontal { (y, x) } else { (x, y) })
                        });
                        rows.extend(points.filter(|point| has_gaps || point.is_some()));
                        // The second line starts after the first one.
                        rows.push(None);
                    }
                    let (points, starts) = gapped_pairs(rows);
                    subpaths.insert(layer_index.to_string(), json!(starts));
                    let joined = s.kind == TwKind::Rconnected;
                    let view = [TwKind::Scatter, TwKind::Connected][usize::from(joined)];
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
                _ if cmd.fit.by_regress && s.kind.is_fit() => {
                    let xcol = column(&s.x)?;
                    if let Entry::Vacant(slot) = regress_fits.entry(s.cmd) {
                        slot.insert(RegressFit::new(session, cmd, &sel, xcol)?);
                    }
                    let fit = &regress_fits[&s.cmd];
                    let n = [QFIT_DEFAULT_N, LFIT_DEFAULT_N][usize::from(cmd.kind == TwKind::Lfit)];
                    let mut grid = fit_grid(&cmd.fit, n, fit.xs.iter().copied());
                    grid.dedup();
                    let se = cmd.fit.se.unwrap_or(FitSe::Stdp);
                    fits_meta.push(json!({
                        "layer": layer_index, "plot": cmd.kind.name(), "y": s.ys[0], "x": s.x,
                        "N": fit.xs.len(), "df_r": fit.df, "powers": fit.powers,
                    }));
                    if s.kind.is_ci() {
                        let crit = smooth::t_critical(cmd.fit.level, fit.df);
                        let (intervals, starts) = gapped_triples(grid.iter().map(|&x| {
                            let (value, se) = fit.at(x, se);
                            let (lo, hi) = (value - crit * se, value + crit * se);
                            (lo.is_finite() && hi.is_finite()).then_some((x, lo, hi))
                        }));
                        subpaths.insert(layer_index.to_string(), json!(starts));
                        ci_layer(cmd.fit.ciplot, intervals, label, panel, style, palette_slot)
                    } else {
                        let points = grid.iter().map(|&x| (x, fit.at(x, se).0)).collect();
                        let view = cmd.view.unwrap_or(TwKind::Line);
                        yx_layer(view, cmd, points, label, panel, style, palette_slot)
                    }
                }
                TwKind::Fpfit | TwKind::Fpfitci | TwKind::Lfit | TwKind::Lfitci => {
                    let ci_plot = cmd.kind == TwKind::Lfitci;
                    let fitted = match line_fits.entry(s.cmd) {
                        Entry::Occupied(known) => known.into_mut(),
                        Entry::Vacant(slot) => {
                            let (x, y) = (column(&s.x)?, column(&s.ys[0])?);
                            let sample = FitSample::new(&cmd.fit, &cluster_keys, &sel, x, y)?;
                            let fit = LinearFit::new(&sample.points, cmd.fit.noconstant);
                            let clustered = sample.clustered(
                                cmd.fit.cluster_hc().filter(|_| ci_plot),
                                |x| {
                                    if fit.noconstant {
                                        vec![x]
                                    } else {
                                        vec![x, 1.0]
                                    }
                                },
                                |x| fit.predict(x),
                            );
                            let n = [LFIT_DEFAULT_N, LFITCI_DEFAULT_N][usize::from(ci_plot)];
                            let grid = fit_grid(&cmd.fit, n, sample.xs());
                            slot.insert(SampleFit {
                                n: sample.points.len(),
                                grid,
                                fit,
                                clustered,
                            })
                        }
                    };
                    let (fit, grid, hc_vce) = (&fitted.fit, &fitted.grid, &fitted.clustered);
                    let se_kind = cmd.fit.se.unwrap_or(FitSe::Stdp);
                    let df_r = hc_vce.as_ref().map_or(fit.df, |&(_, df)| df);
                    let crit = smooth::t_critical(cmd.fit.level, df_r);
                    let mut meta = json!({
                        "layer": layer_index,
                        "plot": cmd.kind.name(),
                        "part": if s.kind == TwKind::Lfit { "fit" } else { "ci" },
                        "y": s.ys[0],
                        "x": s.x,
                        "panel": panel.as_deref(),
                        "slope": fit.slope,
                        "intercept": fit.intercept,
                        "N": fit.n,
                        "df_r": df_r,
                        "rmse": fit.s2.sqrt(),
                        "noconstant": fit.noconstant,
                        "points": grid.len(),
                    });
                    if ci_plot {
                        meta["level"] = json!(cmd.fit.level);
                        meta["se"] = json!(se_kind.name());
                        meta["critical_value"] = json!(crit);
                    }
                    fits_meta.push(meta);
                    if s.kind == TwKind::Lfit {
                        let points: Vec<(f64, f64)> =
                            grid.iter().map(|&x| (x, fit.predict(x))).collect();
                        match cmd.view {
                            // `recast()`: the fitted values drawn another way.
                            Some(view) => {
                                yx_layer(view, cmd, points, label, panel, style, palette_slot)
                            }
                            None => PlotLayer::Lfit {
                                label,
                                points,
                                slope: fit.slope,
                                intercept: fit.intercept,
                                panel,
                                style,
                                palette_slot,
                            },
                        }
                    } else {
                        let (intervals, starts) = gapped_triples(grid.iter().map(|&x| {
                            let se = if let Some((v, _)) = &hc_vce {
                                let z: &[f64] = if fit.noconstant { &[x] } else { &[x, 1.0] };
                                let var_p = quad_form_mat(v, z);
                                match se_kind {
                                    FitSe::Stdp => var_p.sqrt(),
                                    FitSe::Stdf => (var_p + fit.s2).sqrt(),
                                    FitSe::Stdr => (fit.s2 - var_p).sqrt(),
                                }
                            } else {
                                fit.se(x, se_kind)
                            };
                            let (yhat, half) = (fit.predict(x), crit * se);
                            let (lo, hi) = (yhat - half, yhat + half);
                            (lo.is_finite() && hi.is_finite()).then_some((x, lo, hi))
                        }));
                        if !starts.is_empty() && cmd.fit.ciplot != CiPlot::Rcap {
                            subpaths.insert(layer_index.to_string(), json!(starts));
                        }
                        ci_layer(cmd.fit.ciplot, intervals, label, panel, style, palette_slot)
                    }
                }
                TwKind::Qfit | TwKind::Qfitci => {
                    let fitted = match quadratic_fits.entry(s.cmd) {
                        Entry::Occupied(known) => known.into_mut(),
                        Entry::Vacant(slot) => {
                            let (x, y) = (column(&s.x)?, column(&s.ys[0])?);
                            let sample = FitSample::new(&cmd.fit, &cluster_keys, &sel, x, y)?;
                            let fit = smooth::PolyFit::new(&sample.points, 2, !cmd.fit.noconstant);
                            let clustered = fit.as_ref().and_then(|f| {
                                let hc = cmd.fit.cluster_hc();
                                let hc = hc.filter(|_| cmd.kind == TwKind::Qfitci);
                                sample.clustered(hc, |x| f.design(x), |x| f.predict(x))
                            });
                            slot.insert(SampleFit {
                                n: sample.points.len(),
                                grid: fit_grid(&cmd.fit, QFIT_DEFAULT_N, sample.xs()),
                                fit,
                                clustered,
                            })
                        }
                    };
                    let (fit, grid, hc_vce) = (&fitted.fit, &fitted.grid, &fitted.clustered);
                    let se_kind = cmd.fit.se.unwrap_or(FitSe::Stdp);
                    let (base_df, s2) = fit.as_ref().map_or((f64::NAN, f64::NAN), |f| (f.df, f.s2));
                    let df = hc_vce.as_ref().map_or(base_df, |&(_, df)| df);
                    let crit = smooth::t_critical(cmd.fit.level, df);
                    let mut meta = json!({
                        "layer": layer_index,
                        "plot": cmd.kind.name(),
                        "part": if s.kind == TwKind::Qfit { "fit" } else { "ci" },
                        "y": s.ys[0],
                        "x": s.x,
                        "panel": panel.as_deref(),
                        "N": fitted.n,
                        "df_r": df,
                        "rmse": s2.sqrt(),
                        "noconstant": cmd.fit.noconstant,
                        "points": grid.len(),
                    });
                    if s.kind == TwKind::Qfitci {
                        meta["level"] = json!(cmd.fit.level);
                        meta["se"] = json!(se_kind.name());
                        meta["critical_value"] = json!(crit);
                    }
                    fits_meta.push(meta);
                    if s.kind == TwKind::Qfit {
                        let points: Vec<(f64, f64)> = fit
                            .as_ref()
                            .map(|f| grid.iter().map(|&x| (x, f.predict(x))).collect())
                            .unwrap_or_default();
                        let view = cmd.view.unwrap_or(TwKind::Line);
                        yx_layer(view, cmd, points, label, panel, style, palette_slot)
                    } else {
                        let (intervals, starts) = gapped_triples(grid.iter().map(|&x| {
                            let f = fit.as_ref()?;
                            let var_p = if let Some((v, _)) = &hc_vce {
                                quad_form_mat(v, &f.design(x))
                            } else {
                                let p = f.stdp(x);
                                p * p
                            };
                            let se = match se_kind {
                                FitSe::Stdp => var_p.sqrt(),
                                FitSe::Stdf => (var_p + s2).sqrt(),
                                FitSe::Stdr => (s2 - var_p).sqrt(),
                            };
                            let (yhat, half) = (f.predict(x), crit * se);
                            let (lo, hi) = (yhat - half, yhat + half);
                            (lo.is_finite() && hi.is_finite()).then_some((x, lo, hi))
                        }));
                        if !starts.is_empty() && cmd.fit.ciplot != CiPlot::Rcap {
                            subpaths.insert(layer_index.to_string(), json!(starts));
                        }
                        ci_layer(cmd.fit.ciplot, intervals, label, panel, style, palette_slot)
                    }
                }
                TwKind::Lowess => {
                    let (xcol, ycol) = (column(&s.x)?, column(&s.ys[0])?);
                    let mut sample: Vec<(f64, f64)> = sel
                        .iter()
                        .filter_map(|&r| Some((xcol[r]?, ycol[r]?)))
                        .collect();
                    sample.sort_by(|a, b| a.0.total_cmp(&b.0));
                    let smoothed = smooth::lowess(&sample, cmd.smooth.lowess, session.processors());
                    let (points, starts) = gapped_pairs(
                        sample
                            .iter()
                            .zip(&smoothed)
                            .map(|(p, v)| v.is_finite().then_some((p.0, *v))),
                    );
                    let view = cmd.view.unwrap_or(TwKind::Line);
                    if !starts.is_empty()
                        && matches!(view, TwKind::Line | TwKind::Connected | TwKind::Area)
                    {
                        subpaths.insert(layer_index.to_string(), json!(starts));
                    }
                    fits_meta.push(json!({
                        "layer": layer_index,
                        "plot": "lowess",
                        "part": "fit",
                        "y": s.ys[0],
                        "x": s.x,
                        "panel": panel.as_deref(),
                        "N": sample.len(),
                        "bwidth": cmd.smooth.lowess.bwidth,
                    }));
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
                TwKind::Mband | TwKind::Mspline => {
                    let (xcol, ycol) = (column(&s.x)?, column(&s.ys[0])?);
                    let mut overlay_cols: Vec<&[Option<f64>]> = Vec::new();
                    let mut seen_vars: Vec<String> = vec![s.x.clone(), s.ys[0].clone()];
                    for other in cmds {
                        if other.qualifier == cmd.qualifier {
                            for v in &other.vars {
                                if !seen_vars.iter().any(|u| u == v) {
                                    seen_vars.push(v.clone());
                                    if let Ok(col) = column(v) {
                                        overlay_cols.push(col.as_slice());
                                    }
                                }
                            }
                        }
                    }
                    let mut sample: Vec<(f64, f64)> = Vec::new();
                    let mut xmin = f64::INFINITY;
                    let mut xmax = f64::NEG_INFINITY;
                    let mut effective_n = 0usize;
                    let mut prev_all_missing = false;
                    for &r in &sel {
                        if let Some(xv) = xcol[r] {
                            xmin = xmin.min(xv);
                            xmax = xmax.max(xv);
                            if let Some(yv) = ycol[r] {
                                sample.push((xv, yv));
                            }
                        }
                        let all_missing = xcol[r].is_none()
                            && ycol[r].is_none()
                            && overlay_cols.iter().all(|c| c[r].is_none());
                        if all_missing {
                            if !prev_all_missing {
                                effective_n += 1;
                                prev_all_missing = true;
                            }
                        } else {
                            effective_n += 1;
                            prev_all_missing = false;
                        }
                    }
                    let x_bounds = (xmin.is_finite() && xmax.is_finite()).then_some((xmin, xmax));
                    let knots =
                        compute_mband_medians(&sample, x_bounds, effective_n, cmd.smooth.bands);
                    let points = if s.kind == TwKind::Mspline {
                        natural_cubic_spline(&knots, cmd.smooth.n.unwrap_or(10).max(1))
                    } else {
                        knots.clone()
                    };
                    let view = cmd.view.unwrap_or(TwKind::Line);
                    fits_meta.push(json!({
                        "layer": layer_index,
                        "plot": s.kind.name(),
                        "part": "fit",
                        "y": s.ys[0],
                        "x": s.x,
                        "panel": panel.as_deref(),
                        "N": sample.len(),
                        "bands": cmd.smooth.bands.unwrap_or(knots.len()),
                    }));
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
                TwKind::Lpoly | TwKind::Lpolyci => {
                    let sm = &cmd.smooth;
                    let local = match local_fits.entry(s.cmd) {
                        Entry::Occupied(known) => known.into_mut(),
                        Entry::Vacant(slot) => {
                            sel.sort_unstable();
                            let weights = weights.of(session, cmd.weight.as_ref())?;
                            weights.check(sel.iter().copied())?;
                            let (x, y) = (column(&s.x)?, column(&s.ys[0])?);
                            let sample = weights.sample(x, y, sel.iter().copied());
                            let band = cmd.kind == TwKind::Lpolyci;
                            slot.insert(LocalFit::new(session, sample, sm, band))
                        }
                    };
                    let (h, pwidth) = (local.h, local.pwidth);
                    let mut meta = json!({
                        "layer": layer_index,
                        "plot": cmd.kind.name(),
                        "part": if s.kind == TwKind::Lpoly { "fit" } else { "ci" },
                        "y": s.ys[0],
                        "x": s.x,
                        "panel": panel.as_deref(),
                        "N": local.n,
                        "degree": sm.degree,
                        "kernel": sm.kernel.name(),
                        "points": local.grid.len(),
                    });
                    if h.is_finite() {
                        meta["bwidth"] = json!(h);
                    }
                    if s.kind == TwKind::Lpolyci && pwidth.is_finite() {
                        meta["pwidth"] = json!(pwidth);
                        meta["level"] = json!(cmd.fit.level);
                    }
                    fits_meta.push(meta);
                    let fits = local.grid.iter().zip(&local.values);
                    if s.kind == TwKind::Lpoly {
                        let (points, starts) =
                            gapped_pairs(fits.map(|(&x0, &(est, _))| Some((x0, est?))));
                        let view = cmd.view.unwrap_or(TwKind::Line);
                        if !starts.is_empty()
                            && matches!(view, TwKind::Line | TwKind::Connected | TwKind::Area)
                        {
                            subpaths.insert(layer_index.to_string(), json!(starts));
                        }
                        yx_layer(view, cmd, points, label, panel, style, palette_slot)
                    } else {
                        let z = smooth::z_critical(cmd.fit.level);
                        let (intervals, starts) = gapped_triples(fits.map(|(&x0, &(est, se))| {
                            let (est, se) = (est?, se?);
                            let (lo, hi) = (est - z * se, est + z * se);
                            (lo.is_finite() && hi.is_finite()).then_some((x0, lo, hi))
                        }));
                        if !starts.is_empty() && cmd.fit.ciplot != CiPlot::Rcap {
                            subpaths.insert(layer_index.to_string(), json!(starts));
                        }
                        ci_layer(cmd.fit.ciplot, intervals, label, panel, style, palette_slot)
                    }
                }
                TwKind::Kdensity => {
                    let xcol = column(&s.x)?;
                    let mut values: Vec<f64> = sel.iter().filter_map(|&r| xcol[r]).collect();
                    let mut weighted: Vec<(f64, f64)> = Vec::new();
                    if let weight @ Some(_) = cmd.weight.as_ref() {
                        sel.sort_unstable();
                        let weights = weights.of(session, weight)?;
                        weights.check(sel.iter().copied())?;
                        let (rows, _) = weights.sample(xcol, xcol, sel.iter().copied());
                        weighted = rows.iter().map(|&(_, x, _, w)| (x, w)).collect();
                        values = weighted.iter().map(|p| p.0).collect();
                    }
                    let sm = &cmd.smooth;
                    let mut points = Vec::new();
                    let mut h = f64::NAN;
                    if !values.is_empty() {
                        h = sm.bwidth.unwrap_or_else(|| match &cmd.weight {
                            Some((kind, _)) => smooth::kdensity_default_bandwidth_weighted(
                                &weighted,
                                kind == "fweight",
                            ),
                            None => smooth::kdensity_default_bandwidth(&values),
                        });
                        let (lo, hi) = sm.range.unwrap_or_else(|| {
                            (
                                values.iter().copied().fold(f64::INFINITY, f64::min),
                                values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                            )
                        });
                        let view = cmd.view.unwrap_or(TwKind::Line);
                        let swap_kd = cmd.horizontal
                            && !matches!(view, TwKind::Bar | TwKind::Spike | TwKind::Dropline);
                        let grid = linspace(lo, hi, sm.n.unwrap_or(KDENSITY_TWOWAY_DEFAULT_N));
                        let (kernel, threads) = (sm.kernel, session.processors());
                        let density: Vec<f64> = if cmd.weight.is_some() {
                            let sum = weighted.iter().map(|p| p.1).sum();
                            smooth::kdensity_eval_grid_weighted(
                                &weighted, sum, &grid, h, kernel, threads,
                            )
                        } else {
                            smooth::kdensity_in_data_order(&values, &grid, h, kernel, threads)
                        };
                        points = grid
                            .into_iter()
                            .zip(density)
                            .map(|(x, d)| {
                                let d = sm.area * d;
                                if swap_kd { (d, x) } else { (x, d) }
                            })
                            .filter(|p| p.0.is_finite() && p.1.is_finite())
                            .collect();
                    }
                    let mut meta = json!({
                        "layer": layer_index,
                        "plot": "kdensity",
                        "x": s.x,
                        "panel": panel.as_deref(),
                        "N": values.len(),
                        "kernel": sm.kernel.name(),
                        "points": points.len(),
                    });
                    if h.is_finite() {
                        meta["bwidth"] = json!(h);
                    }
                    fits_meta.push(meta);
                    let view = cmd.view.unwrap_or(TwKind::Line);
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
                TwKind::Histogram => {
                    let xcol = column(&s.x)?;
                    // Rows whose by() value is missing are in no panel, and their weights are not
                    // checked.
                    let sample: Vec<(f64, f64)> = match cmd.weight.as_ref() {
                        None => sel.iter().filter_map(|&r| Some((xcol[r]?, 1.0))).collect(),
                        weight => {
                            let weights = histogram_weights(session, weight, &mask_of(rows, mask))?;
                            let pair = |&r: &usize| Some((xcol[r]?, weights[r]));
                            let pairs = sel.iter().filter_map(pair);
                            pairs.filter(|&(_, w)| w > 0.0).collect()
                        }
                    };
                    let view = cmd.view.unwrap_or(TwKind::Bar);
                    let plain_bars = matches!(view, TwKind::Bar | TwKind::Rbar)
                        && !cmd.horizontal
                        && (view == TwKind::Rbar || cmd.base == 0.0);
                    let mut bins = Vec::new();
                    let mut bw_out = cmd.bar_width;
                    // A plot without observations draws nothing (black-box Stata 19.5).
                    if !sample.is_empty() {
                        let opts = &cmd.smooth.histogram;
                        let grid = HistogramGrid::new(&sample, opts)?;
                        let scale = opts.scale.unwrap_or_default();
                        // Black-box Stata 19.5: `twoway histogram` omits empty bins from its
                        // serset (so non-bar recasts, horizontal bars, and non-zero `base()`
                        // never draw markers/vertices/bars at height 0). Plain vertical 0-base
                        // bars keep zero-height bins so `data_extent_for` preserves exact bin
                        // spacing on gapped/bimodal histograms.
                        bins = grid
                            .bins(&sample)
                            .iter()
                            .filter_map(|b| {
                                let h = bin_height(b, scale);
                                (plain_bars || h > 0.0).then_some((0.5 * (b.start + b.end), h))
                            })
                            .collect();
                        let gap = cmd.smooth.gap.unwrap_or(5.0);
                        bw_out = bw_out.or(Some(grid.width * (1.0 - gap / 100.0)));
                    }
                    let mut style = style;
                    if let Some(w) = cmd.line_width {
                        style.line_width = Some(w);
                    }
                    if let Some(p) = &cmd.line_pattern {
                        style.line_pattern = Some(p.clone());
                    }
                    match view {
                        TwKind::Bar | TwKind::Rbar => {
                            let mut bar_cmd = cmd.clone();
                            bar_cmd.bar_width = bw_out;
                            if view == TwKind::Rbar {
                                bar_cmd.base = 0.0;
                            }
                            yx_layer(
                                TwKind::Bar,
                                &bar_cmd,
                                bins,
                                label,
                                panel,
                                style,
                                palette_slot,
                            )
                        }
                        TwKind::Area | TwKind::Rarea => {
                            if cmd.horizontal || cmd.nodropbase {
                                let mut entry = serde_json::Map::new();
                                if cmd.horizontal {
                                    entry.insert("horizontal".into(), json!(true));
                                }
                                if cmd.nodropbase {
                                    entry.insert("nodropbase".into(), json!(true));
                                }
                                area_opts.insert(
                                    layer_index.to_string(),
                                    serde_json::Value::Object(entry),
                                );
                            }
                            let points = if cmd.horizontal {
                                bins.into_iter().map(|(x, h)| (h, x)).collect()
                            } else {
                                bins
                            };
                            PlotLayer::Area {
                                label,
                                points,
                                baseline: if view == TwKind::Rarea { 0.0 } else { cmd.base },
                                panel,
                                style,
                                palette_slot,
                            }
                        }
                        TwKind::Spike | TwKind::Rspike | TwKind::Dropline => {
                            let mut spike_cmd = cmd.clone();
                            if view == TwKind::Rspike {
                                spike_cmd.base = 0.0;
                            }
                            let target = if view == TwKind::Rspike {
                                TwKind::Spike
                            } else {
                                view
                            };
                            yx_layer(target, &spike_cmd, bins, label, panel, style, palette_slot)
                        }
                        TwKind::Rline => {
                            if cmd.horizontal {
                                let n = bins.len();
                                let mut points = Vec::with_capacity(2 * n);
                                for &(x, h) in &bins {
                                    points.push((h, x));
                                }
                                for &(x, _) in &bins {
                                    points.push((0.0, x));
                                }
                                if n > 0 {
                                    subpaths.insert(layer_index.to_string(), json!([n]));
                                }
                                PlotLayer::Line {
                                    label,
                                    points,
                                    panel,
                                    style,
                                    palette_slot,
                                }
                            } else {
                                let intervals = bins
                                    .into_iter()
                                    .map(|(x, h)| (x, 0.0_f64.min(h), 0.0_f64.max(h)))
                                    .collect();
                                PlotLayer::Rline {
                                    label,
                                    intervals,
                                    panel,
                                    style,
                                    palette_slot,
                                }
                            }
                        }
                        TwKind::Rcap | TwKind::Rcapsym => {
                            let intervals = bins
                                .into_iter()
                                .map(|(x, h)| (x, 0.0_f64.min(h), 0.0_f64.max(h)))
                                .collect();
                            if view == TwKind::Rcapsym {
                                style.marker = Some(if hollow(&style) {
                                    "capsym-hollow".into()
                                } else {
                                    "capsym".into()
                                });
                            } else if cmd.horizontal {
                                style.marker = Some("horizontal".into());
                            }
                            PlotLayer::Rcap {
                                label,
                                intervals,
                                panel,
                                style,
                                palette_slot,
                            }
                        }
                        TwKind::Rscatter | TwKind::Rconnected => {
                            let n = bins.len();
                            let mut points = Vec::with_capacity(2 * n);
                            for &(x, h) in &bins {
                                points.push(if cmd.horizontal { (h, x) } else { (x, h) });
                            }
                            for &(x, _) in &bins {
                                points.push(if cmd.horizontal { (0.0, x) } else { (x, 0.0) });
                            }
                            if n > 0 {
                                subpaths.insert(layer_index.to_string(), json!([n]));
                            }
                            let target = if view == TwKind::Rconnected {
                                TwKind::Connected
                            } else {
                                TwKind::Scatter
                            };
                            yx_layer(target, cmd, points, label, panel, style, palette_slot)
                        }
                        _ => {
                            let points = if cmd.horizontal {
                                bins.into_iter().map(|(x, h)| (h, x)).collect()
                            } else {
                                bins
                            };
                            yx_layer(view, cmd, points, label, panel, style, palette_slot)
                        }
                    }
                }
                TwKind::Scatteri => {
                    let view = cmd.view.unwrap_or(TwKind::Scatter);
                    let swap_pts = cmd.horizontal
                        && matches!(view, TwKind::Dot | TwKind::Scatteri | TwKind::Area);
                    let points: Vec<(f64, f64)> = if swap_pts {
                        cmd.scatteri_points.iter().map(|&(x, y)| (y, x)).collect()
                    } else {
                        cmd.scatteri_points.clone()
                    };
                    let mut style = style;
                    if let Some(w) = cmd.line_width {
                        style.line_width = Some(w);
                    }
                    if let Some(p) = &cmd.line_pattern {
                        style.line_pattern = Some(p.clone());
                    }
                    if view == TwKind::Area && (cmd.horizontal || cmd.nodropbase) {
                        let mut entry = serde_json::Map::new();
                        if cmd.horizontal {
                            entry.insert("horizontal".into(), json!(true));
                        }
                        if cmd.nodropbase {
                            entry.insert("nodropbase".into(), json!(true));
                        }
                        area_opts.insert(layer_index.to_string(), serde_json::Value::Object(entry));
                    }
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
                TwKind::Pci => {
                    let points: Vec<(f64, f64)> = if cmd.horizontal {
                        cmd.scatteri_points.iter().map(|&(x, y)| (y, x)).collect()
                    } else {
                        cmd.scatteri_points.clone()
                    };
                    let view = cmd.view.unwrap_or(TwKind::Line);
                    if points.len() > 2
                        && matches!(view, TwKind::Line | TwKind::Connected | TwKind::Area)
                    {
                        let starts: Vec<usize> = (2..points.len()).step_by(2).collect();
                        subpaths.insert(layer_index.to_string(), json!(starts));
                    }
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
                TwKind::Pc | TwKind::Pcscatter => {
                    let (y1c, x1c, y2c, x2c) = (
                        column(&s.ys[0])?,
                        column(&s.ys[1])?,
                        column(&s.ys[2])?,
                        column(&s.ys[3])?,
                    );
                    let default_view = if s.kind == TwKind::Pcscatter {
                        TwKind::Scatter
                    } else {
                        TwKind::Line
                    };
                    let view = cmd.view.unwrap_or(default_view);
                    let (mut points, mut starts) = (Vec::new(), Vec::new());
                    for &r in &sel {
                        let ends = [(x1c[r], y1c[r]), (x2c[r], y2c[r])];
                        let ends = ends.into_iter().filter_map(|(x, y)| Some((x?, y?)));
                        let ends: Vec<(f64, f64)> = ends.collect();
                        // Black-box Stata 19.5: markers also show the only end of a row.
                        let has_markers = matches!(view, TwKind::Scatter | TwKind::Connected);
                        if ends.len() == 2 || !ends.is_empty() && has_markers {
                            starts.push(points.len());
                            points.extend(ends);
                        }
                    }
                    if starts.len() > 1
                        && matches!(view, TwKind::Line | TwKind::Connected | TwKind::Area)
                    {
                        subpaths.insert(layer_index.to_string(), json!(starts[1..]));
                    }
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
                TwKind::Function => {
                    let f = cmd
                        .function
                        .as_ref()
                        .ok_or_else(|| SessionError::syntax("twoway function: expression"))?;
                    let (lo, hi) = match &f.range {
                        FunctionRange::Bounds(a, b) => (*a, *b),
                        FunctionRange::Var(v) => {
                            let col = column(v)?;
                            let vals: Vec<f64> = sel.iter().filter_map(|&r| col[r]).collect();
                            match (
                                vals.iter().copied().reduce(f64::min),
                                vals.iter().copied().reduce(f64::max),
                            ) {
                                (Some(a), Some(b)) => (a, b),
                                _ => return Err(SessionError::runtime(2000, "no observations")),
                            }
                        }
                    };
                    let xs = linspace(lo, hi, f.n);
                    let ys = eval_function_grid(session, &f.expr, &xs)?;
                    // `horizontal` interchanges the roles of y and x: x = f(y) over range().
                    let view = cmd.view.unwrap_or(TwKind::Line);
                    let swap_fn = cmd.horizontal
                        && !matches!(view, TwKind::Bar | TwKind::Spike | TwKind::Dropline);
                    let (points, starts) = gapped_pairs(
                        xs.iter()
                            .zip(&ys)
                            .map(|(&x, y)| y.map(|y| if swap_fn { (y, x) } else { (x, y) })),
                    );
                    if !starts.is_empty()
                        && matches!(view, TwKind::Line | TwKind::Connected | TwKind::Area)
                    {
                        subpaths.insert(layer_index.to_string(), json!(starts));
                    }
                    yx_layer(view, cmd, points, label, panel, style, palette_slot)
                }
            };
            if !s.kind.is_contour() {
                let usually = match cmd.kind {
                    TwKind::Histogram => 0.9,
                    _ if s.kind.is_ci() => 1.0,
                    _ => 0.8,
                };
                // The line and the band of a fit have the same variable.
                let is_fit = s.kind.is_fit() || s.kind.is_ci();
                let k = if is_fit { 0 } else { k };
                let symbol = list_word(&cmd.markers.symbol, k);
                (cmd.markers.colors).paint(k, &mut layer, &symbol, s.kind.is_ci(), usually);
            }
            // Two lines, or one for each pair of points, never go on into the next one.
            let is_paired = matches!(s.kind, TwKind::Pc | TwKind::Pcscatter);
            let has_pieces = is_paired
                || matches!(s.kind, TwKind::Rscatter | TwKind::Rconnected | TwKind::Pci)
                || s.kind.is_contour()
                || cmd.is_spanning && s.kind == TwKind::Bar;
            if !has_pieces && !cmd.markers.has_gaps(k) {
                subpaths.remove(&layer_index.to_string());
            }
            // Black-box Stata 19.5: markers with labels are normal ones, but of `pcscatter` only those
            // at the first end have labels.
            let has_labels = list_word(&cmd.markers.label, k) != ".";
            let (has_markers, hidden) = (draws_markers(&layer), cmd.markers.are_hidden(k));
            if has_markers && hidden {
                sized.insert(layer_index.to_string(), json!([]));
            } else if has_markers {
                let k = if s.kind.is_fit() { 0 } else { k };
                set_symbol(&mut spec, layer_index, &list_word(&cmd.markers.symbol, k));
            }
            if has_markers && s.kind == TwKind::Scatteri {
                if cmd.scatteri_labels.iter().any(|(text, _)| !text.is_empty()) {
                    let other = cmd.markers.hour(k, 3.0)?;
                    let label = |(text, hour): &(String, Option<f64>)| {
                        let hour = hour.unwrap_or(other);
                        json!([text, if hour.fract() == 0.0 { hour } else { 12.0 }])
                    };
                    let labels = cmd.scatteri_labels.iter().map(label).collect();
                    labelled.insert(layer_index.to_string(), labels);
                }
            } else if !s.kind.computed()
                && !cmd.vars.is_empty()
                && (has_markers || matches!(layer, PlotLayer::Bar { .. }))
                && (has_labels || view.weights[s.cmd].is_some())
            {
                let columns = s.ys.iter().chain([&s.x]).map(|name| column(name));
                let columns: Vec<_> = columns.collect::<Result<_, _>>()?;
                let has =
                    |row: usize, read: [usize; 2]| read.iter().all(|&k| columns[k][row].is_some());
                // The row of each marker, and whether it is at the first end of a pair.
                let drawn: Vec<(usize, bool)> = match s.kind {
                    // Two series of markers, one for each y.
                    TwKind::Rscatter | TwKind::Rconnected => (0..2)
                        .flat_map(|y| sel.iter().filter(move |row| has(**row, [y, 2])))
                        .map(|&row| (row, true))
                        .collect(),
                    _ if is_paired => (sel.iter())
                        .flat_map(|&row| [(row, true), (row, false)])
                        .filter(|&(row, is_first)| {
                            has(row, [[2, 3], [0, 1]][usize::from(is_first)])
                        })
                        .collect(),
                    // `rcapsym` draws two markers at each row.
                    kind => (sel.iter())
                        .filter(|&&row| {
                            let has_other = kind == TwKind::Rcapsym && has(row, [1, 2]);
                            has(row, [0, s.ys.len()]) || has_other
                        })
                        .map(|&row| (row, true))
                        .collect(),
                };
                if let Some(weights) = &view.weights[s.cmd]
                    && has_markers
                    && !hidden
                    && (is_paired || !has_labels)
                {
                    let scale = marker_scale(&cmd.markers.size, k, 1.0);
                    let rows: Vec<usize> = drawn.iter().map(|&(row, _)| row).collect();
                    let mut sizes = marker_sizes(weights, &sel, &rows, scale)?;
                    for (size, &(_, is_first)) in sizes.iter_mut().zip(&drawn) {
                        if has_labels && is_first {
                            *size = Some(1.0);
                        }
                    }
                    sized.insert(layer_index.to_string(), json!(sizes));
                }
                // The label of a bar stands on it.
                let hour = if has_markers { 3.0 } else { 12.0 };
                let rows = drawn.iter().map(|&(row, _)| row);
                if let Some(mut labels) = cmd.markers.labels(session, k, rows, hour)? {
                    let all = labels.as_array_mut().into_iter().flatten();
                    for (label, _) in all.zip(&drawn).filter(|(_, (_, is_first))| !is_first) {
                        *label = json!(null);
                    }
                    labelled.insert(layer_index.to_string(), labels);
                }
            }
            let word = list_word(&cmd.markers.connect, k);
            let is_joined = !matches!(word.as_str(), "." | "i") && !opt_is(&word, "none", 1);
            let can_join = !matches!(s.kind, TwKind::Dot | TwKind::Rscatter) && !is_paired;
            let mut layer = match layer {
                PlotLayer::Scatter {
                    label,
                    points,
                    panel,
                    style,
                    palette_slot,
                } if is_joined && can_join => PlotLayer::Connected {
                    label,
                    points,
                    panel,
                    style,
                    palette_slot,
                },
                layer => layer,
            };
            if let PlotLayer::Line { points, .. } | PlotLayer::Connected { points, .. } = &mut layer
                && word != "."
            {
                let index = layer_index.to_string();
                let starts = subpaths.get(&index).and_then(|starts| starts.as_array());
                let starts = starts.into_iter().flatten().filter_map(|k| k.as_u64());
                let starts: Vec<usize> = starts.map(|k| k as usize).collect();
                let (joined, starts, is_corner) = connect_points(&word, points, &starts);
                *points = joined;
                subpaths.insert(index.clone(), json!(starts));
                if has_markers && !hidden && is_corner.contains(&true) {
                    // Corners have neither markers nor labels.
                    let sizes = sized.remove(&index);
                    let sizes = sizes.unwrap_or_else(|| json!(vec![1.0; is_corner.len()]));
                    sized.insert(index.clone(), without_corners(&sizes, &is_corner));
                }
                if let Some(labels) = labelled.remove(&index) {
                    labelled.insert(index, without_corners(&labels, &is_corner));
                }
            }
            let view = cmd.view.unwrap_or(s.kind);
            if s.kind != TwKind::Histogram && !cmd.has_base {
                mark_loose(&mut spec, layer_index, view);
            }
            spec.layers.push(layer);
            layer_axes.push(cmd.yaxis.clone());
        }
        if let Some(p) = panel {
            spec.panels.push(p.clone());
        }
    }
    if let Some(by) = &gopts.by {
        spec.by_groups = resolve_varlist(session.dataset(), &by.vars.join(" "), false)?;
    }

    // Default axis titles: the x of the first plot; the y shared by every non-fit series of
    // the axis.
    let has_x = |s: &&Series| {
        let is_computed = matches!(s.kind, TwKind::Function | TwKind::Scatteri | TwKind::Pci);
        !is_computed && cmds[s.cmd].xaxis.contains(&1)
    };
    let mut titles = series.iter().filter(has_x).map(|s| &s.x_title);
    let default_x = match titles.next() {
        Some(first) => titles.all(|title| title == first).then(|| first.clone()),
        None => series.first().map(|s| s.x_title.clone()),
    };
    let axis_default = |axis: u8| -> Option<String> {
        let on_axis: Vec<&Series> = series
            .iter()
            .filter(|s| cmds[s.cmd].yaxis.contains(&axis))
            .collect();
        let non_fit: Vec<&&Series> = on_axis.iter().filter(|s| !s.kind.is_fit()).collect();
        match non_fit.first() {
            None if on_axis.is_empty() => None,
            None => Some("Fitted values".to_string()),
            Some(first) if non_fit.iter().any(|s| s.ys != first.ys) => None,
            Some(first) if first.kind.is_contour() => Some(var_label(session, &first.ys[1])),
            Some(first) => Some(first.label.clone()),
        }
    };
    let mut default_y = axis_default(1);
    // A sideways first plot puts its position variable on y and its range on x.
    let mut default_x = default_x;
    if series.first().is_some_and(|s| cmds[s.cmd].horizontal) {
        std::mem::swap(&mut default_x, &mut default_y);
    }
    let right_axes: Vec<u8> = (2..=9)
        .filter(|axis| layer_axes.iter().any(|a| a.contains(axis)))
        .collect();
    if !right_axes.is_empty() {
        spec.metadata
            .insert("layer_yaxis".into(), json!(layer_axes));
    }
    apply_graph_options(session, &mut spec, gopts, default_x, default_y)?;
    for axis in &right_axes {
        let title = match gopts.right_titles.get(axis) {
            Some(lines) => (!lines.is_empty()).then(|| lines.join("\n")),
            None => axis_default(*axis),
        };
        if let Some(t) = title {
            spec.metadata.insert(format!("y{axis}_title"), json!(t));
        }
    }
    if !right_axes.is_empty() || !cuts.is_empty() {
        spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
    }
    for (key, layers) in [(MARKER_SIZES, sized), (MARKER_LABELS, labelled)] {
        if !layers.is_empty() {
            spec.metadata.insert(key.into(), layers.into());
            spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
        }
    }
    let x_axes: BTreeSet<u8> = cmds.iter().flat_map(|cmd| cmd.xaxis.clone()).collect();
    if x_axes.iter().any(|axis| *axis > 1) {
        spec.metadata.insert(OTHER_X.into(), json!(x_axes));
    }
    if gopts.below {
        let n = series.len();
        legend.labels.reverse();
        for key in &mut legend_order {
            *key = n - 1 - *key;
        }
    }
    spec.legend = legend;
    spec.metadata
        .insert("legend_order".into(), json!(legend_order));
    spec.metadata
        .insert("series_count".into(), json!(series.len()));
    if !subpaths.is_empty() {
        spec.metadata
            .insert("subpath_starts".into(), serde_json::Value::Object(subpaths));
    }
    if !area_opts.is_empty() {
        spec.metadata
            .insert("area_opts".into(), serde_json::Value::Object(area_opts));
    }
    if !fits_meta.is_empty() {
        spec.metadata.insert("fits".into(), json!(fits_meta));
    }
    spec.metadata.insert(
        "series".into(),
        json!(
            series
                .iter()
                .map(|s| {
                    let cmd = &cmds[s.cmd];
                    let mut entry = json!({
                        "type": s.kind.name(),
                        "plot": cmd.kind.name(),
                        "y": s.ys,
                        "x": s.x,
                        "palette_slot": s.slot,
                    });
                    if let Some(view) = cmd.view {
                        entry["recast"] = json!(view.name());
                    }
                    if let Some(f) = &cmd.function {
                        let (lo, hi) = match &f.range {
                            FunctionRange::Bounds(a, b) => (json!(a), json!(b)),
                            FunctionRange::Var(v) => (json!(v), json!(v)),
                        };
                        entry["range"] = json!([lo, hi]);
                        entry["n"] = json!(f.n);
                    }
                    entry
                })
                .collect::<Vec<_>>()
        ),
    );
    Ok(spec)
}

/// The variable `name` of an axis. Black-box Stata 19.5: `L.x`, `D.x` and the like are shown as `x`.
fn axis_variable<'a>(session: &'a StataSession, name: Option<&str>) -> Option<&'a StataVariable> {
    session.dataset().variable(name?.rsplit('.').next()?)
}

/// The display format of `var` when it is a date/time format (tick labels then use it).
fn axis_format(session: &StataSession, var: Option<&str>) -> Option<String> {
    let fmt = &axis_variable(session, var)?.display_format;
    is_time(fmt).then(|| fmt.clone())
}

/// Whether `format` is one for dates or times.
fn is_time(format: &str) -> bool {
    let body = format.trim_start_matches('%').trim_start_matches('-');
    body.starts_with('t') || body.starts_with('d')
}

// =============================================================================================
// histogram
// =============================================================================================

/// `v` after the text round trip Stata 19.5's `histogram` applies to its start and to a given
/// or `discrete` width: fixed notation with 13 significant digits and at most 13 decimals for
/// `1e-4 <= |v| < 1e13`, else 9 significant digits in exponential notation (8 with a
/// three-digit exponent), rounding half away from zero on the exact binary value. Black-box
/// Stata 19.5: bin boundaries at decimal grids, and centres such as `-5e-14` for the bar of
/// `0` in `histogram v, discrete` on `0, .3, 1`.
fn histogram_text_round(v: f64) -> f64 {
    if v == 0.0 || !v.is_finite() {
        return v;
    }
    // The exact decimal expansion: significant digits and the exponent of the first one.
    let text = format!("{:.80e}", v.abs());
    let Some((mantissa, exponent)) = text.split_once('e') else {
        return v;
    };
    let Ok(mut exponent) = exponent.parse::<i32>() else {
        return v;
    };
    let digits: Vec<u8> = mantissa
        .bytes()
        .filter(u8::is_ascii_digit)
        .map(|b| b - b'0')
        .collect();
    let keep = match exponent {
        0..=12 => 13,
        // 13 decimals: `.0001234567890` keeps 10 significant digits.
        -4..=-1 => usize::try_from(14 + exponent).unwrap_or(13),
        e if e.abs() < 100 => 9,
        _ => 8,
    };
    let mut kept = digits[..keep].to_vec();
    if digits.get(keep).is_some_and(|d| *d >= 5) {
        match kept.iter().rposition(|d| *d != 9) {
            Some(i) => {
                kept[i] += 1;
                kept[i + 1..].iter_mut().for_each(|d| *d = 0);
            }
            None => {
                kept.iter_mut().for_each(|d| *d = 0);
                kept[0] = 1;
                exponent += 1;
            }
        }
    }
    let digits: String = kept.iter().map(|d| char::from(b'0' + d)).collect();
    format!("0.{digits}e{}", exponent + 1)
        .parse::<f64>()
        .map_or(v, |r| r.copysign(v))
}

fn default_bin_count(n: f64) -> usize {
    let k = n.sqrt().min(10.0 * n.ln() / 10f64.ln());
    if k.is_finite() && k >= 1.0 {
        k.floor() as usize
    } else {
        1
    }
}

/// Bin and scale options shared by `histogram` and `twoway histogram`.
#[derive(Debug, Clone, Default)]
struct HistogramOptions {
    bins: Option<usize>,
    width: Option<f64>,
    start: Option<f64>,
    scale: Option<HistogramScale>,
    discrete: bool,
}

impl HistogramOptions {
    /// Consume `opt` (`Ok(false)` when it is not a bin or scale option).
    fn take(&mut self, opt: &ParsedOption) -> Result<bool, SessionError> {
        let n = opt.name.as_str();
        let scale = if n == "bin" || n == "bins" {
            let v = parse_number(opt)?;
            if v < 1.0 {
                return Err(SessionError::runtime(
                    125,
                    "bin() must be a positive integer",
                ));
            }
            if v.fract() != 0.0 {
                return Err(SessionError::runtime(126, "bin() must be an integer"));
            }
            self.bins = Some(v as usize);
            return Ok(true);
        } else if opt_is(n, "width", 1) {
            let v = parse_number(opt)?;
            if v <= 0.0 {
                return Err(SessionError::runtime(125, "width() must be positive"));
            }
            self.width = Some(v);
            return Ok(true);
        } else if opt_is(n, "start", 2) {
            self.start = Some(parse_number(opt)?);
            return Ok(true);
        } else if opt_is(n, "discrete", 4) {
            self.discrete = true;
            return Ok(true);
        } else if opt_is(n, "density", 3) {
            HistogramScale::Density
        } else if opt_is(n, "fraction", 4) {
            HistogramScale::Fraction
        } else if opt_is(n, "frequency", 4) {
            HistogramScale::Frequency
        } else if opt_is(n, "percent", 4) {
            HistogramScale::Percent
        } else {
            return Ok(false);
        };
        if self.scale.replace(scale).is_some() {
            return Err(SessionError::runtime(
                198,
                "only one of density, fraction, frequency, and percent can be specified",
            ));
        }
        Ok(true)
    }
}

/// The frequency weight of each row (`1` without weights), `0` outside `mask` and where the
/// weight is missing.
pub(crate) fn histogram_weights(
    session: &StataSession,
    weight: Option<&(String, String)>,
    mask: &[bool],
) -> Result<Vec<f64>, SessionError> {
    let Some((kind, exp)) = weight else {
        return Ok(mask.iter().map(|&on| f64::from(u8::from(on))).collect());
    };
    if !matches!(kind.as_str(), "fw" | "fweight") {
        return Err(SessionError::runtime(101, format!("{kind} not allowed")));
    }
    let expr = parse_expr(exp)?;
    mask.iter()
        .enumerate()
        .map(|(row, &on)| {
            if !on {
                return Ok(0.0);
            }
            match eval_expr(&expr, session, Some(row))? {
                StataValue::Numeric(StataNum::Finite(w)) if w < 0.0 => {
                    Err(SessionError::runtime(402, "negative weights encountered"))
                }
                StataValue::Numeric(StataNum::Finite(w)) if w.fract() != 0.0 => Err(
                    SessionError::runtime(401, "may not use noninteger frequency weights"),
                ),
                StataValue::Numeric(StataNum::Finite(w)) => Ok(w),
                StataValue::Numeric(_) => Ok(0.0),
                _ => Err(SessionError::runtime(109, "type mismatch")),
            }
        })
        .collect()
}

/// Whether `start(start)` of a histogram is refused for data that begin at `min`: black-box Stata
/// 19.5 tolerates `reldif(min, start) <= 1e-5` for every storage type, so `start(-0.1)` fits a
/// float `-0.1`. The values below the start count in the first bar.
fn is_start_above(start: f64, min: f64) -> bool {
    start > min && (start - min) / (start.abs() + 1.0) > 1e-5
}

/// The bins of a histogram: `[start + j width, start + (j + 1) width)` for each `j` of `slots`,
/// the last one closed.
struct HistogramGrid {
    start: f64,
    width: f64,
    slots: Vec<usize>,
    last: usize,
    /// How many bins a `normal` or `kdensity` curve covers. Black-box Stata 19.5: one less than
    /// there are when the last value of a discrete variable is in the first half of its bin.
    curve_bins: usize,
}

impl HistogramGrid {
    /// Bins for the `(value, weight)` pairs of `sample` (not empty). `discrete` bins like
    /// `width()`, from `start = min - w / 2` (`w` = width() or the smallest gap between the
    /// distinct values rounded to float, 1 for a single value; `start()` is only validated), so
    /// bin `j` is centred on `min + j w`, and keeps only the occupied bins. The start and a
    /// given or discrete width are first rounded by [`histogram_text_round`]; a `bin(k)` width
    /// `(max - start) / k` is not (black-box Stata 19.5: `0.15, ..., 0.20` with
    /// `discrete width(.02)` is three bars of two).
    fn new(sample: &[(f64, f64)], opts: &HistogramOptions) -> Result<Self, SessionError> {
        if opts.bins.is_some() && opts.width.is_some() {
            return Err(SessionError::runtime(
                198,
                "options bin() and width() may not be combined",
            ));
        }
        if opts.discrete && opts.bins.is_some() {
            return Err(SessionError::runtime(
                198,
                "options bin() and discrete may not be combined",
            ));
        }
        let min = sample.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
        let max = sample.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
        if opts.start.is_some_and(|s| is_start_above(s, min)) {
            return Err(SessionError::runtime(
                198,
                "start() must be less than or equal to the minimum",
            ));
        }
        let bins_of = |start: f64, width: f64| ((max - start) / width).ceil().max(1.0) as usize;
        let given_width = opts.width.map(histogram_text_round);
        if opts.discrete {
            let mut distinct: Vec<f64> = sample.iter().map(|p| f64::from(p.0 as f32)).collect();
            distinct.sort_by(f64::total_cmp);
            distinct.dedup();
            let gap = distinct
                .windows(2)
                .map(|w| w[1] - w[0])
                .filter(|g| *g > 0.0)
                .fold(f64::INFINITY, f64::min);
            let gap = if gap.is_finite() { gap } else { 1.0 };
            let start = histogram_text_round(min - given_width.unwrap_or(gap) / 2.0);
            let width = given_width.unwrap_or_else(|| histogram_text_round(gap));
            // This count takes the width before it is rounded.
            let w = opts.width.unwrap_or(f64::from(gap as f32));
            let mut grid = Self {
                start,
                width,
                slots: Vec::new(),
                last: bins_of(start, width) - 1,
                curve_bins: ((max - (min - w / 2.0)) / w + 0.5).floor() as usize,
            };
            grid.slots = sample.iter().map(|p| grid.slot(p.0)).collect();
            grid.slots.sort_unstable();
            grid.slots.dedup();
            return Ok(grid);
        }
        let given_start = opts.start.unwrap_or(min);
        let start = histogram_text_round(given_start);
        let (k, width) = match given_width {
            Some(w) => (bins_of(start, w), w),
            // A zero range is one bin of width 1 (black-box Stata 19.5).
            None if max <= given_start => (1, 1.0),
            None => {
                let n = sample.iter().map(|p| p.1).sum();
                let k = opts.bins.unwrap_or_else(|| default_bin_count(n));
                let w = (max - start) / k as f64;
                (k, if w > 0.0 { w } else { 1.0 })
            }
        };
        Ok(Self {
            start,
            width,
            slots: (0..k).collect(),
            last: k - 1,
            curve_bins: k,
        })
    }

    fn slot(&self, v: f64) -> usize {
        (((v - self.start) / self.width).floor().max(0.0) as usize).min(self.last)
    }

    /// The bins with the counts, fractions and densities of `sample` (part of the grid's own).
    fn bins(&self, sample: &[(f64, f64)]) -> Vec<HistogramBin> {
        let mut counts = vec![0.0_f64; self.slots.len()];
        let mut total = 0.0;
        for &(v, w) in sample {
            if let Ok(i) = self.slots.binary_search(&self.slot(v)) {
                counts[i] += w;
            }
            total += w;
        }
        let share = |c: f64| if total > 0.0 { c / total } else { 0.0 };
        self.slots
            .iter()
            .zip(counts)
            .map(|(&j, c)| HistogramBin {
                start: self.start + j as f64 * self.width,
                end: self.start + (j + 1) as f64 * self.width,
                count: c as u64,
                density: if total > 0.0 {
                    c / (total * self.width)
                } else {
                    0.0
                },
                fraction: share(c),
            })
            .collect()
    }
}

fn build_histogram(
    session: &StataSession,
    rest: &str,
    command: &str,
) -> Result<(PlotSpec, GraphTarget), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let (main, weight) = split_weight(main)?;
    let (varlist, if_expr, in_range) = extract_if_in(&main)?;
    if varlist.trim().is_empty() {
        return Err(SessionError::runtime(100, "varlist required"));
    }
    // Validate the expansion before using it: `histogram *` on an empty dataset is r(111).
    let var = match resolve_varlist(session.dataset(), &varlist, false)?.as_slice() {
        [one] => one.clone(),
        [] => return Err(SessionError::runtime(111, "no variables defined")),
        _ => return Err(too_many_variables()),
    };
    let x = numeric_column(session, &var)?;

    let mut gopts = GraphOptions::default();
    let mut hist = HistogramOptions::default();
    let mut recast = "bar".to_string();
    let mut markers = MarkerOptions::default();
    // The labels of `addlabels`, and the options of `addlabopts()`.
    let (mut has_labels, mut label_options) = (false, String::new());
    // `kdensity` and `normal` with their options.
    let mut curves: [Option<SmoothOptions>; 2] = [None, None];
    let mut curve_colors = [
        colors::ColorOptions::default(),
        colors::ColorOptions::default(),
    ];
    for opt in graph_options(opts_raw)? {
        if gopts.take_addplot(&opt)?
            || markers.take(session, &opt, false)?
            || gopts.take(&opt, true)?
            || hist.take(&opt)?
            || markers.colors.take(&opt)
        {
            continue;
        }
        let n = opt.name.as_str();
        let curve = match n {
            // Black-box Stata 19.5: shorter than in `twoway histogram`.
            "d" | "di" | "dis" if opt.arg.is_none() => {
                hist.discrete = true;
                continue;
            }
            _ if opt_is(n, "kdenopts", 6) => 0,
            _ if opt_is(n, "normopts", 6) => 1,
            _ if opt.arg.is_none() && opt_is(n, "kdensity", 4) => 0,
            _ if opt.arg.is_none() && opt_is(n, "normal", 4) => 1,
            _ if opt_is(n, "kdensity", 4) || opt_is(n, "normal", 4) => {
                return Err(SessionError::option_not_allowed(&format!("{n}()")));
            }
            _ if opt_is(n, "horizontal", 3) => return Err(not_yet("histogram", rest)),
            _ if n == "recast" && opt.arg.is_some() => {
                // `recast()` changes nothing, `recast( )` undoes an earlier one.
                if opt.is_given() {
                    let word = opt.arg.as_deref().unwrap_or("").trim();
                    recast = strip_enclosing_quotes(word).trim().to_string();
                }
                continue;
            }
            _ if opt_is(n, "addlabels", 4) && opt.arg.is_none() => {
                has_labels = true;
                continue;
            }
            _ if opt_is(n, "addlabopts", 7) && opt.arg.is_some() => {
                has_labels |= opt.is_given();
                label_options = opt.arg.unwrap_or_default();
                continue;
            }
            _ if is_plot_style(&opt)
                || opt.arg.is_some() && (opt_is(n, "gap", 3) || opt_is(n, "barwidth", 4))
                || opt.arg.is_none() && (is_plot_flag(n) || opt_is(n, "vertical", 4)) =>
            {
                gopts.ignored.push(opt.name.clone());
                continue;
            }
            _ => return Err(SessionError::option_not_allowed(n)),
        };
        // `area()` replaces the area of the bars.
        let of_the_bars = || SmoothOptions {
            area: f64::NAN,
            ..Default::default()
        };
        let sm = curves[curve].get_or_insert_with(of_the_bars);
        for opt in parse_options(opt.arg.as_deref().unwrap_or(""))? {
            curve_colors[curve].take(&opt);
            let taken = take_smooth_option(sm, &mut FitOptions::default(), TwKind::Kdensity, &opt)?;
            // A normal curve has no kernel.
            let kernel = sm.bwidth.is_some() || sm.kernel != smooth::Kernel::Epanechnikov;
            if !taken && !is_shared_twoway_addplot_opt(&opt.name) || curve == 1 && kernel {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
    }
    markers.refuse_label(&var)?;
    // Black-box Stata 19.5: options for the graph are of use here too, over those of the graph.
    let (mut bar_labels, mut height_format) = (MarkerOptions::default(), String::new());
    for opt in graph_options(&label_options)? {
        if opt_is(&opt.name, "yvarformat", 5) {
            height_format = opt.arg.unwrap_or_default();
        } else if !bar_labels.take(session, &opt, false)?
            && !gopts.take(&opt, false)?
            && !is_plot_style(&opt)
            && (opt.arg.is_some() || !is_plot_flag(&opt.name))
        {
            return Err(SessionError::option_not_allowed(&opt.name));
        }
    }
    let label_hour = bar_labels.hour(0, 12.0)?;
    let label_format = [bar_labels.format, height_format]
        .map(|format| list_word(&format, 0))
        .into_iter()
        .find(|format| format.starts_with('%'))
        .unwrap_or_else(|| "%6.4g".to_string());
    // Black-box Stata 19.5: only these words, in lower case and in full.
    let recast = match recast.as_str() {
        "" | "bar" | "rbar" => None,
        "area" => Some(TwKind::Area),
        "spike" => Some(TwKind::Spike),
        "dropline" => Some(TwKind::Dropline),
        "dot" => Some(TwKind::Dot),
        word => return Err(SessionError::option_not_allowed(&format!("recast({word})"))),
    };
    gopts.settle_by(session)?;
    let is_frequency = matches!(hist.scale, Some(HistogramScale::Frequency));
    if gopts.by.is_some() && is_frequency && curves.iter().any(Option::is_some) {
        let msg = "frequency may not be combined with kdensity or normal under by()";
        return Err(SessionError::runtime(191, msg));
    }
    let scale = hist.scale.unwrap_or_default();
    let mask = eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    let weights = histogram_weights(session, weight.as_ref(), &mask)?;
    let eligible: Vec<bool> = x
        .iter()
        .zip(&weights)
        .map(|(v, &w)| v.is_some() && w > 0.0)
        .collect();
    let sample_of = |rows: &[usize]| -> Vec<(f64, f64)> {
        rows.iter()
            .filter_map(|&r| Some((x[r]?, weights[r])))
            .collect()
    };
    let rows: Vec<usize> = (0..eligible.len()).filter(|&r| eligible[r]).collect();
    let sample = sample_of(&rows);
    if sample.is_empty() {
        return Err(SessionError::runtime(2000, "no observations"));
    }
    let n_total: f64 = sample.iter().map(|p| p.1).sum();
    let min = sample.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let max = sample.iter().map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
    let grid = HistogramGrid::new(&sample, &hist)?;
    if let Some(by) = &gopts.by {
        session.inner_sort_by_names(&by.vars);
    }
    if hist.discrete {
        session.inner_sort_by_names(std::slice::from_ref(&var));
        session.inner_sort_by_names(std::slice::from_ref(&var));
    }

    let panels: Vec<(Option<PlotPanel>, Vec<usize>)> = match &gopts.by {
        Some(by) => {
            // Black-box Stata 19.5: a panel stays without values, but not with a density of one.
            let mut panels = by_panels(session, by, &mask)?;
            for (_, rows) in &mut panels {
                rows.retain(|&row| eligible[row]);
            }
            panels.retain(|(_, rows)| curves[0].is_none() || rows.len() != 1);
            if panels.is_empty() {
                return Err(SessionError::syntax("no panel has enough observations"));
            }
            panels.into_iter().map(|(p, r)| (Some(p), r)).collect()
        }
        None if curves[0].is_some() && rows.len() == 1 => {
            return Err(SessionError::runtime(2001, "insufficient observations"));
        }
        None => vec![(None, rows.clone())],
    };
    let label = var_label(session, &var);
    let mut spec = PlotSpec::new("", PlotKind::Histogram);
    spec.command = Some(command.to_string());
    for (panel, prow) in &panels {
        let panel_id = panel.as_ref().map(|p| p.id.clone());
        let bins = grid.bins(&sample_of(prow));
        let (slot, style) = markers.look(&mut spec, 0);
        if has_labels {
            let label = |bin: &HistogramBin| {
                let height = Some(bin_height(bin, scale)).filter(|height| *height > 0.0);
                let text = height.and_then(|h| {
                    crate::runtime::expr_ext::format_display(StataNum::Finite(h), &label_format)
                });
                json!([text.unwrap_or_default().trim(), label_hour])
            };
            let bars = bins
                .iter()
                .map(label)
                .filter(|label| recast.is_none() || label[0] != "");
            let (layer, bars) = (spec.layers.len(), bars.collect());
            set_of_layer(&mut spec, MARKER_LABELS, layer, bars);
        }
        if let Some(view) = recast {
            let points: Vec<(f64, f64)> = bins
                .iter()
                .filter_map(|b| {
                    let h = bin_height(b, scale);
                    (h > 0.0).then_some((0.5 * (b.start + b.end), h))
                })
                .collect();
            let dummy = PlotCmd {
                kind: view,
                vars: Vec::new(),
                if_expr: None,
                in_range: None,
                weight: None,
                markers: MarkerOptions::default(),
                is_ts: false,
                qualifier: String::new(),
                sort_by: None,
                bar_width: None,
                is_spanning: false,
                base: 0.0,
                has_base: false,
                fit: FitOptions::default(),
                function: None,
                scatteri_points: Vec::new(),
                scatteri_labels: Vec::new(),
                view: None,
                smooth: SmoothOptions::default(),
                yaxis: vec![1],
                xaxis: vec![1],
                horizontal: false,
                vertical: false,
                nodropbase: false,
                line_width: None,
                line_pattern: None,
            };
            spec.layers.push(yx_layer(
                view,
                &dummy,
                points,
                Some(label.clone()),
                panel_id.clone(),
                style,
                Some(slot),
            ));
            spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
        } else {
            spec.layers.push(PlotLayer::Histogram {
                label: Some(label.clone()),
                bins,
                scale,
                panel: panel_id.clone(),
                style,
                palette_slot: Some(slot),
            });
        }
        let symbol = list_word(&markers.symbol, 0);
        if let Some(bars) = spec.layers.last_mut() {
            markers.colors.paint(0, bars, &symbol, false, 0.9);
        }
        if recast == Some(TwKind::Dropline) {
            let layer = spec.layers.len() - 1;
            set_symbol(&mut spec, layer, &symbol);
        }
        let sample = sample_of(prow);
        let area = grid.width
            * match scale {
                HistogramScale::Density => 1.0 / grid.width,
                HistogramScale::Fraction => 1.0,
                HistogramScale::Frequency => sample.iter().map(|p| p.1).sum(),
                HistogramScale::Percent => 100.0,
            };
        let ends = (grid.start, grid.start + grid.width * grid.curve_bins as f64);
        for ((slot, sm), colors) in (1..).zip(&curves).zip(&curve_colors) {
            // A panel without values has no curve.
            let Some(sm) = sm.as_ref().filter(|_| !sample.is_empty()) else {
                continue;
            };
            let points = density_curve(
                sm,
                slot == 2,
                &sample,
                weight.is_some(),
                ends,
                session.processors(),
            );
            let area = if sm.area.is_nan() { area } else { sm.area };
            spec.layers.push(PlotLayer::Line {
                label: None,
                points: points.into_iter().map(|(x, d)| (x, area * d)).collect(),
                panel: panel.as_ref().map(|p| p.id.clone()),
                style: LayerStyle {
                    color: colors.curve(color(slot)),
                    ..LayerStyle::default()
                },
                palette_slot: Some(slot),
            });
        }
        if let Some(p) = panel {
            spec.panels.push(p.clone());
        }
    }
    if let Some(by) = &gopts.by {
        spec.by_groups = resolve_varlist(session.dataset(), &by.vars.join(" "), false)?;
    }
    let y_default = scale.title();
    // For `addplot`.
    let is_own = |i: &usize| matches!(spec.layers[*i], PlotLayer::Histogram { .. });
    let own = (0..spec.layers.len()).filter(is_own);
    let names: serde_json::Map<_, _> = own.map(|i| (i.to_string(), json!(y_default))).collect();
    spec.metadata.insert(OWN_NAMES.into(), names.into());
    let mut labels = vec![y_default.to_string()];
    let names = ["kdensity", "normal"].into_iter().zip(&curves);
    labels.extend(names.filter_map(|(name, sm)| sm.as_ref().map(|_| format!("{name} {var}"))));
    if labels.len() > 1 {
        spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
    }
    let shown = (1..=labels.len()).collect();
    gopts.axis_vars.insert(0, Some(var.clone()));
    finish_layers(session, &mut spec, &mut gopts, labels, shown, true, true)?;
    let y_title = Some(y_default.to_string());
    apply_graph_options(session, &mut spec, &gopts, Some(label), y_title)?;
    spec.metadata.insert("variable".into(), json!(var));
    spec.metadata.insert("N".into(), json!(n_total));
    spec.metadata
        .insert("bin_count".into(), json!(grid.slots.len()));
    spec.metadata.insert("start".into(), json!(grid.start));
    spec.metadata.insert("width".into(), json!(grid.width));
    spec.metadata.insert("min".into(), json!(min));
    spec.metadata.insert("max".into(), json!(max));
    spec.metadata
        .insert("discrete".into(), json!(hist.discrete));
    Ok((spec, gopts.target()))
}

/// The kernel density of `sample` of `(value, weight)`, or the `normal` density with its mean and
/// standard deviation, over `ends`. Its area is 1.
fn density_curve(
    sm: &SmoothOptions,
    normal: bool,
    sample: &[(f64, f64)],
    weighted: bool,
    ends: (f64, f64),
    threads: usize,
) -> Vec<(f64, f64)> {
    let (lo, hi) = sm.range.unwrap_or(ends);
    let grid = linspace(lo, hi, sm.n.unwrap_or(KDENSITY_TWOWAY_DEFAULT_N));
    let density = if normal {
        let (mean, sd) = smooth::mean_sd_weighted(sample, weighted);
        let at = |x: f64| (-0.5 * ((x - mean) / sd).powi(2)).exp();
        let scale = sd * (2.0 * std::f64::consts::PI).sqrt();
        grid.iter().map(|&x| at(x) / scale).collect()
    } else {
        let default = || smooth::kdensity_default_bandwidth_weighted(sample, weighted);
        let sum = sample.iter().map(|p| p.1).sum();
        let h = sm.bwidth.unwrap_or_else(default);
        smooth::kdensity_eval_grid_weighted(sample, sum, &grid, h, sm.kernel, threads)
    };
    let points = grid.into_iter().zip(density);
    points.filter(|p| p.1.is_finite()).collect()
}

impl HistogramScale {
    const fn title(self) -> &'static str {
        match self {
            Self::Density => "Density",
            Self::Fraction => "Fraction",
            Self::Frequency => "Frequency",
            Self::Percent => "Percent",
        }
    }
}

/// Height of a histogram bin on `scale`.
fn bin_height(bin: &HistogramBin, scale: HistogramScale) -> f64 {
    match scale {
        HistogramScale::Density => bin.density,
        HistogramScale::Fraction => bin.fraction,
        HistogramScale::Frequency => bin.count as f64,
        HistogramScale::Percent => 100.0 * bin.fraction,
    }
}

// =============================================================================================
// binscatter
// =============================================================================================

/// A `binscatter` group: `(label, rows, rank among every group of the dataset)`.
type BinGroup = (Option<String>, Vec<usize>, usize);

/// One effect of `absorb()`: the group of every row of the dataset.
struct AbsorbedGroups {
    /// `None` where a variable of the effect is missing.
    codes: Vec<Option<usize>>,
    /// Scratch space, one number per group: the new number of the group, or `UNSEEN`.
    renumbered: Vec<usize>,
}

impl AbsorbedGroups {
    const UNSEEN: usize = usize::MAX;

    /// Rows belong together if they agree in all of `names`.
    fn new(session: &StataSession, names: &[String]) -> Result<Self, SessionError> {
        let n_obs = session.dataset().n_obs();
        let groups = group_rows(session, names, &vec![true; n_obs], false)?;
        let mut codes = vec![None; n_obs];
        for (code, (_, rows)) in groups.iter().enumerate() {
            for &row in rows {
                codes[row] = Some(code);
            }
        }
        Ok(Self {
            codes,
            renumbered: vec![Self::UNSEEN; groups.len()],
        })
    }

    /// The groups of `rows`, numbered from 0 without gaps. None of the rows may be missing.
    fn of_rows(&mut self, rows: &[usize]) -> Vec<usize> {
        let (codes, renumbered) = (&self.codes, &mut self.renumbered);
        let group = |row: usize| codes[row].expect("eligible");
        let mut found = 0;
        let numbers = (rows.iter())
            .map(|&row| {
                let number = &mut renumbered[group(row)];
                if *number == Self::UNSEEN {
                    *number = found;
                    found += 1;
                }
                *number
            })
            .collect();
        for &row in rows {
            renumbered[group(row)] = Self::UNSEEN;
        }
        numbers
    }
}

/// Stata `xtile` categories (0-based) of `values` into `nq` quantile groups.
fn xtile(values: &[f64], nq: usize) -> Vec<usize> {
    let n = values.len();
    if n == 0 || nq <= 1 {
        return vec![0; n];
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let cuts: Vec<f64> = (1..nq)
        .map(|k| {
            let num = n * k;
            let p = num / nq;
            if num.is_multiple_of(nq) {
                if p == 0 {
                    sorted[0]
                } else if p >= n {
                    sorted[n - 1]
                } else {
                    (sorted[p - 1] + sorted[p]) / 2.0
                }
            } else {
                sorted[p.min(n - 1)]
            }
        })
        .collect();
    values
        .iter()
        .map(|&v| cuts.partition_point(|&c| v > c))
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineType {
    Lfit,
    Connect,
    None,
}

fn build_binscatter(
    session: &StataSession,
    rest: &str,
    command: &str,
) -> Result<(PlotSpec, GraphTarget), SessionError> {
    let (main, opts_raw) = split_options(rest);
    let (main, weight) = split_weight(main)?;
    if weight.is_some() {
        return Err(not_yet("binscatter", rest));
    }
    let (varlist, if_expr, in_range) = extract_if_in(&main)?;
    let vars = resolve_varlist(session.dataset(), &varlist, false)?;
    if vars.len() < 2 {
        return Err(too_few_variables());
    }
    let (xvar, yvars) = vars.split_last().expect("two variables");
    let mut gopts = GraphOptions::default();
    let mut nq = 20usize;
    let mut controls: Vec<String> = Vec::new();
    let mut absorb: Vec<String> = Vec::new();
    let mut by_var: Option<String> = None;
    let mut linetype = LineType::Lfit;
    let mut discrete = false;
    let mut add_mean = true;
    for opt in parse_options(opts_raw)? {
        if gopts.take(&opt, false)? {
            continue;
        }
        let n = opt.name.as_str();
        let arg = opt.arg.as_deref().unwrap_or("").trim();
        if n == "nq" || opt_is(n, "nquantiles", 2) {
            let v = parse_number(&opt)?;
            if v.fract() != 0.0 || v < 1.0 {
                return Err(SessionError::runtime(198, "nquantiles() invalid"));
            }
            nq = v as usize;
        } else if opt_is(n, "controls", 4) {
            controls = resolve_varlist(session.dataset(), arg, false)?;
        } else if opt_is(n, "absorb", 2) {
            absorb = arg.split_whitespace().map(str::to_string).collect();
        } else if n == "by" {
            let v = resolve_varlist(session.dataset(), arg, false)?;
            if v.len() != 1 {
                return Err(SessionError::runtime(103, "by(): one variable allowed"));
            }
            by_var = v.into_iter().next();
        } else if opt_is(n, "linetype", 4) {
            linetype = match arg.to_ascii_lowercase().as_str() {
                "lfit" => LineType::Lfit,
                "connect" => LineType::Connect,
                "none" => LineType::None,
                "qfit" => return Err(not_yet("binscatter", rest)),
                other => {
                    return Err(SessionError::runtime(
                        198,
                        format!("linetype({other}) invalid"),
                    ));
                }
            };
        } else if opt_is(n, "discrete", 4) {
            discrete = true;
        } else if n == "noaddmean" {
            add_mean = false;
        } else if matches!(
            n,
            "medians" | "xq" | "genxq" | "savegraph" | "savedata" | "replace" | "rd"
        ) {
            return Err(not_yet("binscatter", rest));
        } else {
            // reportreg, colors(), mcolors(), lcolors(), msymbols(), ...
            gopts.ignored.push(opt.name.clone());
        }
    }

    // Columns: y's, x, controls (numeric); absorb and by keys.
    let ycols: Vec<Vec<Option<f64>>> = yvars
        .iter()
        .map(|y| numeric_column(session, y))
        .collect::<Result<_, _>>()?;
    let xcol = numeric_column(session, xvar)?;
    let ccols: Vec<Vec<Option<f64>>> = controls
        .iter()
        .map(|c| numeric_column(session, c))
        .collect::<Result<_, _>>()?;
    // `absorb(a b#c i.d)`: one effect each, grouped by all its `#` parts.
    let mut absorbed: Vec<AbsorbedGroups> = Vec::new();
    for spec in &absorb {
        let mut parts: Vec<String> = Vec::new();
        for part in spec.split('#') {
            let part = part.strip_prefix("i.").unwrap_or(part);
            if part.starts_with("c.") {
                return Err(not_yet("binscatter", rest));
            }
            parts.extend(resolve_varlist(session.dataset(), part, false)?);
        }
        absorbed.push(AbsorbedGroups::new(session, &parts)?);
    }

    let mask = eval_row_mask(session, if_expr.as_deref(), in_range.as_ref())?;
    let by_col = by_var
        .as_ref()
        .map(|b| key_column(session, b))
        .transpose()?;
    let eligible: Vec<bool> = (0..mask.len())
        .map(|r| {
            mask[r]
                && xcol[r].is_some()
                && ycols.iter().all(|c| c[r].is_some())
                && ccols.iter().all(|c| c[r].is_some())
                && absorbed.iter().all(|effect| effect.codes[r].is_some())
                && by_col.as_ref().is_none_or(|c| !c[r].is_missing())
        })
        .collect();
    // Colour follows the entity: a group's slot is its rank among every group of the dataset,
    // so filtering one group out with `if` does not recolour the others (visual spec 2.2).
    let (groups, n_all_groups): (Vec<BinGroup>, usize) = match &by_var {
        Some(b) => {
            let vars = std::slice::from_ref(b);
            let all = group_rows(session, vars, &vec![true; eligible.len()], false)?;
            let groups = group_rows(session, vars, &eligible, false)?
                .into_iter()
                .map(|(key, rows)| {
                    let (label, _) = group_label(session, vars, &key);
                    let rank = all
                        .iter()
                        .position(|(k, _)| cmp_keys(k, &key) == Ordering::Equal)
                        .unwrap_or(0);
                    (Some(label), rows, rank)
                })
                .collect();
            (groups, all.len().max(1))
        }
        None => (
            vec![(
                None,
                (0..eligible.len()).filter(|&r| eligible[r]).collect(),
                0,
            )],
            1,
        ),
    };
    if groups.iter().all(|(_, rows, _)| rows.is_empty()) {
        return Err(SessionError::runtime(2000, "no observations"));
    }

    struct BinSeries {
        y: usize,
        label: String,
        bins: Vec<(f64, f64)>,
        fit: Option<Vec<(f64, f64)>>,
        /// `None` when x is collinear with the controls and absorbed effects (no slope).
        slope: Option<f64>,
        intercept: Option<f64>,
        n: usize,
        group: Option<String>,
        slot_index: usize,
    }
    let mut out: Vec<BinSeries> = Vec::new();
    /// The absorbed groups of some rows, and the controls without their means in these.
    struct Absorbed {
        fes: Vec<Vec<usize>>,
        ctrl: Vec<Vec<f64>>,
    }
    // The same for every y.
    let mut prepared: Vec<Option<Absorbed>> = groups.iter().map(|_| None).collect();
    for (yi, yvar) in yvars.iter().enumerate() {
        for ((group, rows, rank), prepared) in groups.iter().zip(&mut prepared) {
            if rows.is_empty() {
                continue;
            }
            let mut targets: Vec<Vec<f64>> = vec![
                rows.iter().map(|&r| xcol[r].expect("eligible")).collect(),
                rows.iter()
                    .map(|&r| ycols[yi][r].expect("eligible"))
                    .collect(),
            ];
            let mut x_collinear = false;
            if !controls.is_empty() || !absorb.is_empty() {
                let means: Vec<f64> = targets
                    .iter()
                    .map(|t| t.iter().sum::<f64>() / t.len() as f64)
                    .collect();
                let Absorbed { fes, ctrl } = match prepared {
                    Some(prepared) => prepared,
                    None => {
                        let fes: Vec<Vec<usize>> =
                            absorbed.iter_mut().map(|e| e.of_rows(rows)).collect();
                        let mut ctrl: Vec<Vec<f64>> = ccols
                            .iter()
                            .map(|c| rows.iter().map(|&r| c[r].expect("eligible")).collect())
                            .collect();
                        demean_fixed_effects(&mut ctrl, &fes)?;
                        prepared.insert(Absorbed { fes, ctrl })
                    }
                };
                let scales = demean_fixed_effects(&mut targets, fes)?;
                project_out(&mut targets, ctrl);
                // A target exactly explained by the effects and controls has zero residuals
                // (not rounding noise); an x like that has no within variation, so no slope.
                x_collinear = zero_collinear(&mut targets, &scales)[0];
                if add_mean {
                    for (t, m) in targets.iter_mut().zip(&means) {
                        for v in t.iter_mut() {
                            *v += m;
                        }
                    }
                }
            }
            let (xr, yr) = (&targets[0], &targets[1]);
            let cats: Vec<usize> = if discrete {
                let mut distinct = xr.clone();
                distinct.sort_by(f64::total_cmp);
                distinct.dedup();
                xr.iter()
                    .map(|v| distinct.partition_point(|d| d < v))
                    .collect()
            } else {
                xtile(xr, nq)
            };
            let n_cats = cats.iter().copied().max().map_or(0, |m| m + 1);
            let mut sums = vec![(0.0_f64, 0.0_f64, 0usize); n_cats];
            for ((&c, &xv), &yv) in cats.iter().zip(xr).zip(yr) {
                sums[c].0 += xv;
                sums[c].1 += yv;
                sums[c].2 += 1;
            }
            let bins: Vec<(f64, f64)> = sums
                .iter()
                .filter(|s| s.2 > 0)
                .map(|&(sx, sy, k)| (sx / k as f64, sy / k as f64))
                .collect();
            let (slope, intercept) = if x_collinear {
                (None, None)
            } else {
                let (b, a) = ols_line(xr.iter().copied().zip(yr.iter().copied()));
                (Some(b), Some(a))
            };
            let fit = match (linetype, slope, intercept) {
                (LineType::None, ..) => None,
                (LineType::Connect, ..) => Some(bins.clone()),
                (LineType::Lfit, Some(slope), Some(intercept)) => {
                    let lo = bins.iter().map(|b| b.0).fold(f64::INFINITY, f64::min);
                    let hi = bins.iter().map(|b| b.0).fold(f64::NEG_INFINITY, f64::max);
                    Some(vec![
                        (lo, intercept + slope * lo),
                        (hi, intercept + slope * hi),
                    ])
                }
                (LineType::Lfit, ..) => None,
            };
            let ylab = var_label(session, yvar);
            let label = match (group, yvars.len()) {
                (Some(g), 1) => g.clone(),
                (Some(g), _) => format!("{ylab}, {g}"),
                (None, _) => ylab,
            };
            out.push(BinSeries {
                y: yi,
                label,
                bins,
                fit,
                slope,
                intercept,
                n: rows.len(),
                group: group.clone(),
                slot_index: yi * n_all_groups + rank,
            });
        }
    }

    let defaults: Vec<String> = out.iter().map(|s| s.label.clone()).collect();
    let (legend, legend_order) = resolve_legend(&gopts.legend, &defaults);
    let mut spec = PlotSpec::new("", PlotKind::Binscatter);
    spec.command = Some(command.to_string());
    let mut fits = Vec::new();
    for (i, s) in out.iter().enumerate() {
        let mut style = LayerStyle::default();
        if s.slot_index >= SERIES_PALETTE.len() {
            style.marker = Some("hollow".into());
            style.line_pattern = Some("dash".into());
        }
        spec.layers.push(PlotLayer::Binscatter {
            label: Some(legend.labels[i].clone()),
            bins: s.bins.clone(),
            fit_line: s.fit.clone(),
            n_quantiles: u32::try_from(nq).unwrap_or(u32::MAX),
            controls: controls.clone(),
            absorb: absorb.clone(),
            panel: None,
            style,
            palette_slot: Some((s.slot_index % SERIES_PALETTE.len()) as u8),
        });
        if linetype == LineType::Lfit {
            fits.push(json!({
                "series": i,
                "y": yvars[s.y],
                "x": xvar,
                "group": s.group,
                "slope": s.slope,
                "intercept": s.intercept,
                "x_collinear": s.slope.is_none(),
                "N": s.n,
            }));
        }
    }
    let default_y = (yvars.len() == 1).then(|| var_label(session, &yvars[0]));
    let default_x = Some(var_label(session, xvar));
    apply_graph_options(session, &mut spec, &gopts, default_x, default_y)?;
    spec.legend = legend;
    spec.metadata
        .insert("legend_order".into(), json!(legend_order));
    spec.metadata.insert("fits".into(), json!(fits));
    spec.metadata.insert("nquantiles".into(), json!(nq));
    if let Some(b) = &by_var {
        spec.metadata.insert("by".into(), json!(b));
    }
    Ok((spec, gopts.target()))
}

// =============================================================================================
// coefplot
// =============================================================================================

/// Confidence-interval transformation method (`citype(...)`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum CoefCiType {
    #[default]
    Normal,
    Logit,
    Probit,
    Atanh,
    Log,
}

impl CoefCiType {
    fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Logit => "logit",
            Self::Probit => "probit",
            Self::Atanh => "atanh",
            Self::Log => "log",
        }
    }
}

/// One `rescale(pat1 [pat2 ...] = factor)` rule (first match wins).
#[derive(Debug, Clone)]
struct CoefRescaleRule {
    patterns: Vec<String>,
    factor: f64,
}

/// One `transform(pat1 [pat2 ...] = expr)` rule (first match wins).
#[derive(Debug, Clone)]
struct CoefTransformRule {
    patterns: Vec<String>,
    expr: String,
}

/// Degrees-of-freedom override (`df(# | . | matname | mat[slice] | )`).
#[derive(Debug, Clone)]
enum CoefDfSpec {
    /// Empty-paren `df()`: keep default `e(df_r)` / Normal.
    Default,
    /// `df(.)`: force Normal distribution (`df = .`).
    Missing,
    /// `df(#)`: constant numeric degrees of freedom.
    Const(f64),
    /// `df(matname)` or `df(mat[slice])`.
    MatrixOrE(String),
}

/// Options that may stand only once in a scope, with their shortest forms. Black-box `coefplot` 1.8:
/// `noeform`, `noomitted` and `nobaselevels` have no effect, also not on the option of a scope
/// around them, but may not stand next to it.
const COEF_ONCE: [(&str, usize); 11] = [
    ("label", 3),
    ("eform", 5),
    ("noeform", 7),
    ("omitted", 4),
    ("noomitted", 6),
    ("baselevels", 4),
    ("nobaselevels", 6),
    ("keep", 4),
    ("drop", 4),
    ("noci", 4),
    ("swapnames", 4),
];

/// Options shared across model `(m, ...)`, subgraph `|| sub, ...`, and global scopes.
#[derive(Debug, Clone, Default)]
struct CoefScopeOpts {
    label: Option<String>,
    bylabel: Option<String>,
    seen_bylabel: bool,
    keep: Vec<String>,
    drop: Vec<String>,
    /// `eform` (no patterns: every coefficient) or `eform(patterns)`.
    eform: Option<Vec<String>>,
    /// Those of [`COEF_ONCE`] that are here.
    seen: Vec<&'static str>,
    omitted: bool,
    baselevels: bool,
    noci: bool,
    levels: Option<Vec<f64>>,
    b_opt: Option<String>,
    se_opt: Option<String>,
    v_opt: Option<String>,
    ci_opt: Option<String>,
    asequation: Option<String>,
    swapnames: bool,
    rescale: Option<Vec<CoefRescaleRule>>,
    transform: Option<Vec<CoefTransformRule>>,
    df: Option<CoefDfSpec>,
    citype: Option<CoefCiType>,
    /// Bare `cismooth` flag (no parentheses; defaults to `n = 50`).
    cismooth_flag: bool,
    /// Parenthesized `cismooth(...)`: `None` = unseen, `Some(None)` = empty `cismooth()` no-op,
    /// `Some(Some(n))` = explicit smooth CI ribbon with `n` levels.
    cismooth_arg: Option<Option<usize>>,
    aux: Vec<String>,
    seen_aux: bool,
    offset: Option<f64>,
    seen_offset: bool,
}

impl CoefScopeOpts {
    /// Note one of [`COEF_ONCE`], which may be neither here already nor next to its opposite. Its
    /// name, or nothing for another option.
    fn note(&mut self, option: &ParsedOption) -> Result<&'static str, SessionError> {
        let is_it = |&(name, min): &(&'static str, usize)| {
            opt_is(&option.raw_name, name, min).then_some(name)
        };
        let name = match COEF_ONCE.iter().find_map(is_it) {
            // These are two options.
            Some("eform") if option.arg.is_some() => "eform()",
            Some(name) => name,
            None => return Ok(""),
        };
        let is_opposite = |other: &str| {
            other.strip_prefix("no") == Some(name) || name.strip_prefix("no") == Some(other)
        };
        let clashes = |other: &&str| *other == name || is_opposite(other);
        if self.seen.iter().any(clashes) || name.starts_with("no") && option.arg.is_some() {
            return Err(SessionError::syntax(format!("option {name} invalid")));
        }
        self.seen.push(name);
        Ok(name)
    }

    /// Take from the scope around this one what this one does not say. Black-box `coefplot` 1.8: the
    /// innermost scope with an option counts, also for `keep()` and `drop()`. `cismooth` and `offset()`
    /// have an order of their own.
    fn fill_from(&mut self, outer: &Self) {
        fn fill<T: Clone>(own: &mut Option<T>, outer: &Option<T>) {
            if own.is_none() {
                own.clone_from(outer);
            }
        }
        for (own, outer) in [
            (&mut self.keep, &outer.keep),
            (&mut self.drop, &outer.drop),
            (&mut self.aux, &outer.aux),
        ] {
            if own.is_empty() {
                own.clone_from(outer);
            }
        }
        // `se()` and `v()` are one choice.
        if self.se_opt.is_none() && self.v_opt.is_none() {
            (self.se_opt, self.v_opt) = (outer.se_opt.clone(), outer.v_opt.clone());
        }
        fill(&mut self.eform, &outer.eform);
        fill(&mut self.levels, &outer.levels);
        fill(&mut self.b_opt, &outer.b_opt);
        fill(&mut self.ci_opt, &outer.ci_opt);
        fill(&mut self.asequation, &outer.asequation);
        fill(&mut self.rescale, &outer.rescale);
        fill(&mut self.transform, &outer.transform);
        fill(&mut self.df, &outer.df);
        fill(&mut self.citype, &outer.citype);
        self.omitted |= outer.omitted;
        self.baselevels |= outer.baselevels;
        self.noci |= outer.noci;
        self.swapnames |= outer.swapnames;
    }

    fn effective_cismooth(&self) -> Option<usize> {
        self.cismooth_arg
            .flatten()
            .or_else(|| self.cismooth_flag.then_some(50))
    }
}

/// One model requested by `coefplot`, with its model options (`(name, options)`); a model
/// option overrides the enclosing subgraph / global one of the same name.
#[derive(Debug, Clone, Default)]
struct ModelRequest {
    /// Stored estimate name (`.` = the active estimates) or `matrix(...)`.
    name: String,
    scope: CoefScopeOpts,
    /// True for subsequent models joined by `\` inside `(...)` (`(m1, opt1 \ m2, opt2)`),
    /// which merge into the preceding plot slot (`plot_idx`).
    merge_with_prev: bool,
}

/// One `||` subgraph of `coefplot`.
#[derive(Debug, Clone, Default)]
struct CoefSubgraph {
    models: Vec<ModelRequest>,
    scope: CoefScopeOpts,
}

/// One generated dataset row emitted by `coefplot, generate[(prefix)]`.
#[derive(Debug, Clone)]
struct GeneratedCoefRow {
    by: f64,
    plot: f64,
    at: f64,
    mlbl: String,
    b: Option<f64>,
    v: Option<f64>,
    se: Option<f64>,
    t: Option<f64>,
    df: Option<f64>,
    pval: Option<f64>,
    cis: Vec<(Option<f64>, Option<f64>)>,
    aux: Vec<Option<f64>>,
}

/// Side effects applied by `exec_coefplot` after `record_plot` succeeds: `generate[(prefix)]`
/// dataset columns and `r()` return scalars/macros.
#[derive(Debug, Clone, Default)]
struct CoefplotSideEffects {
    generate_prefix: Option<String>,
    replace: bool,
    rows: Vec<GeneratedCoefRow>,
    n_plots: usize,
    n_subgr: usize,
    n_ci: usize,
    n_aux: usize,
    r_legend: String,
    r_labels: String,
    r_graph: String,
}

fn is_valid_stata_varname(name: &str) -> bool {
    let b = name.as_bytes();
    !b.is_empty()
        && b.len() <= 32
        && (b[0].is_ascii_alphabetic() || b[0] == b'_')
        && b.iter().all(|c| c.is_ascii_alphanumeric() || *c == b'_')
}

impl CoefplotSideEffects {
    fn generated_var_names(&self, pfx: &str) -> Vec<String> {
        let mut names = vec![
            format!("{pfx}by"),
            format!("{pfx}plot"),
            format!("{pfx}at"),
            format!("{pfx}mlbl"),
            format!("{pfx}mlpos"),
            format!("{pfx}b"),
            format!("{pfx}V"),
            format!("{pfx}se"),
            format!("{pfx}t"),
            format!("{pfx}df"),
            format!("{pfx}pval"),
        ];
        for k in 1..=self.n_ci {
            names.push(format!("{pfx}ll{k}"));
            names.push(format!("{pfx}ul{k}"));
        }
        for m in 1..=self.n_aux {
            names.push(format!("{pfx}aux{m}"));
        }
        names
    }

    fn validate_generate(&self, session: &StataSession) -> Result<(), SessionError> {
        let Some(pfx) = self.generate_prefix.as_deref() else {
            return Ok(());
        };
        if pfx.is_empty() || pfx.bytes().any(|b| b.is_ascii_whitespace()) {
            return Err(SessionError::runtime(
                198,
                format!("invalid generate prefix '{pfx}'"),
            ));
        }
        let names = self.generated_var_names(pfx);
        for name in &names {
            if !is_valid_stata_varname(name) {
                return Err(SessionError::runtime(
                    198,
                    format!("invalid generated variable name '{name}'"),
                ));
            }
        }
        if !self.rows.is_empty() && !self.replace {
            for name in &names {
                if session.dataset().variable(name).is_some() {
                    return Err(SessionError::runtime(
                        110,
                        format!("variable {name} already defined"),
                    ));
                }
            }
        }
        Ok(())
    }

    fn apply(self, session: &mut StataSession) -> Result<(), SessionError> {
        if let Some(pfx) = self.generate_prefix.as_deref()
            && !self.rows.is_empty()
        {
            let n_rows = self.rows.len();
            if session.dataset().n_obs() < n_rows {
                session.dataset_mut().set_obs(n_rows)?;
            }
            let total_n = session.dataset().n_obs();
            let pad_opt = |vals: Vec<Option<f64>>| -> ColumnData {
                let mut out = Vec::with_capacity(total_n);
                for v in vals {
                    out.push(v.filter(|x| x.is_finite()).unwrap_or(f64::NAN));
                }
                out.resize(total_n, f64::NAN);
                ColumnData::from_finite_doubles(out)
            };
            let mut cols: Vec<(String, ColumnData)> = Vec::new();
            cols.push((
                format!("{pfx}by"),
                pad_opt(self.rows.iter().map(|r| Some(r.by)).collect()),
            ));
            cols.push((
                format!("{pfx}plot"),
                pad_opt(self.rows.iter().map(|r| Some(r.plot)).collect()),
            ));
            cols.push((
                format!("{pfx}at"),
                pad_opt(self.rows.iter().map(|r| Some(r.at)).collect()),
            ));
            let mut mlbl_vals: Vec<String> = self.rows.iter().map(|r| r.mlbl.clone()).collect();
            mlbl_vals.resize(total_n, String::new());
            let mlbl_w = mlbl_vals
                .iter()
                .map(String::len)
                .max()
                .unwrap_or(1)
                .clamp(1, 2045) as u16;
            cols.push((
                format!("{pfx}mlbl"),
                ColumnData::fixed_strings(mlbl_w, mlbl_vals),
            ));
            cols.push((format!("{pfx}mlpos"), pad_opt(vec![None; n_rows])));
            cols.push((
                format!("{pfx}b"),
                pad_opt(self.rows.iter().map(|r| r.b).collect()),
            ));
            cols.push((
                format!("{pfx}V"),
                pad_opt(self.rows.iter().map(|r| r.v).collect()),
            ));
            cols.push((
                format!("{pfx}se"),
                pad_opt(self.rows.iter().map(|r| r.se).collect()),
            ));
            cols.push((
                format!("{pfx}t"),
                pad_opt(self.rows.iter().map(|r| r.t).collect()),
            ));
            cols.push((
                format!("{pfx}df"),
                pad_opt(self.rows.iter().map(|r| r.df).collect()),
            ));
            cols.push((
                format!("{pfx}pval"),
                pad_opt(self.rows.iter().map(|r| r.pval).collect()),
            ));
            for k in 0..self.n_ci {
                let lls = self
                    .rows
                    .iter()
                    .map(|r| r.cis.get(k).and_then(|(lo, _)| *lo))
                    .collect();
                let uls = self
                    .rows
                    .iter()
                    .map(|r| r.cis.get(k).and_then(|(_, hi)| *hi))
                    .collect();
                cols.push((format!("{pfx}ll{}", k + 1), pad_opt(lls)));
                cols.push((format!("{pfx}ul{}", k + 1), pad_opt(uls)));
            }
            for m in 0..self.n_aux {
                let vals = self
                    .rows
                    .iter()
                    .map(|r| r.aux.get(m).copied().flatten())
                    .collect();
                cols.push((format!("{pfx}aux{}", m + 1), pad_opt(vals)));
            }
            let ds = session.dataset_mut();
            for (name, col) in cols {
                if self.replace && ds.variable(&name).is_some() {
                    let _ = ds.remove_variable(&name);
                }
                ds.add_variable(StataVariable::new(name, col))?;
            }
        }
        let r = session.r_returns_mut();
        r.clear();
        if !self.rows.is_empty() {
            r.set_scalar("n_plots", StataScalar::Float(self.n_plots as f64));
            r.set_scalar("n_subgr", StataScalar::Float(self.n_subgr as f64));
            r.set_scalar("n_ci", StataScalar::Float(self.n_ci as f64));
            r.set_macro("legend", self.r_legend);
            r.set_macro("labels", self.r_labels);
            r.set_macro("graph", self.r_graph);
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum CoefRuleTok {
    Eq,
    Word(String),
}

fn tokenize_coef_rules(raw: &str) -> Result<Vec<CoefRuleTok>, SessionError> {
    let b = raw.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        if b[i] == b'=' {
            out.push(CoefRuleTok::Eq);
            i += 1;
            continue;
        }
        // Compound string `"..."'
        if b[i] == b'`' && i + 1 < b.len() && b[i + 1] == b'"' {
            i += 2;
            let start = i;
            let mut depth = 1usize;
            while i < b.len() && depth > 0 {
                if b[i] == b'`' && i + 1 < b.len() && b[i + 1] == b'"' {
                    depth += 1;
                    i += 2;
                } else if b[i] == b'"' && i + 1 < b.len() && b[i + 1] == b'\'' {
                    depth -= 1;
                    if depth == 0 {
                        out.push(CoefRuleTok::Word(raw[start..i].to_string()));
                        i += 2;
                        break;
                    }
                    i += 2;
                } else {
                    i += 1;
                }
            }
            if depth > 0 {
                return Err(SessionError::runtime(198, "unclosed compound quote"));
            }
            continue;
        }
        // Plain double-quoted string "..."
        if b[i] == b'"' {
            i += 1;
            let start = i;
            while i < b.len() && b[i] != b'"' {
                i += 1;
            }
            if i >= b.len() {
                return Err(SessionError::runtime(198, "unclosed quote"));
            }
            out.push(CoefRuleTok::Word(raw[start..i].to_string()));
            i += 1;
            continue;
        }
        // Unquoted word: stops on top-level whitespace or `=` (keeps `=` inside parens).
        let start = i;
        let mut pdepth = 0usize;
        while i < b.len() {
            match b[i] {
                b'(' => pdepth += 1,
                b')' => pdepth = pdepth.saturating_sub(1),
                b'=' if pdepth == 0 => break,
                c if c.is_ascii_whitespace() && pdepth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        out.push(CoefRuleTok::Word(raw[start..i].to_string()));
    }
    Ok(out)
}

fn parse_coef_rescale(arg: Option<&str>) -> Result<Vec<CoefRescaleRule>, SessionError> {
    let raw = arg.unwrap_or("").trim();
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let toks = tokenize_coef_rules(raw)?;
    if toks.is_empty() {
        return Ok(Vec::new());
    }
    let has_eq = toks.iter().any(|t| matches!(t, CoefRuleTok::Eq));
    if !has_eq {
        if toks.len() == 1
            && let CoefRuleTok::Word(w) = &toks[0]
            && let Ok(v) = w.trim().parse::<f64>()
            && v.is_finite()
        {
            return Ok(vec![CoefRescaleRule {
                patterns: vec!["*".to_string()],
                factor: v,
            }]);
        }
        return Err(SessionError::runtime(
            198,
            format!("invalid rescale() argument '{raw}'"),
        ));
    }
    let mut rules = Vec::new();
    let mut i = 0usize;
    while i < toks.len() {
        let mut pats = Vec::new();
        while i < toks.len() {
            match &toks[i] {
                CoefRuleTok::Word(w) => {
                    pats.push(w.clone());
                    i += 1;
                }
                CoefRuleTok::Eq => break,
            }
        }
        if pats.is_empty() || i >= toks.len() {
            return Err(SessionError::runtime(
                198,
                format!("invalid rescale() rule in '{raw}'"),
            ));
        }
        i += 1; // consume '='
        let Some(CoefRuleTok::Word(val_tok)) = toks.get(i) else {
            return Err(SessionError::runtime(
                198,
                format!("missing numeric factor in rescale('{raw}')"),
            ));
        };
        let factor = val_tok
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .ok_or_else(|| {
                SessionError::runtime(
                    198,
                    format!("invalid numeric factor '{val_tok}' in rescale()"),
                )
            })?;
        rules.push(CoefRescaleRule {
            patterns: pats,
            factor,
        });
        i += 1;
    }
    Ok(rules)
}

fn parse_coef_transform(arg: Option<&str>) -> Result<Vec<CoefTransformRule>, SessionError> {
    let raw = arg.unwrap_or("").trim();
    if raw.is_empty() {
        return Ok(Vec::new());
    }
    let toks = tokenize_coef_rules(raw)?;
    if toks.is_empty() {
        return Ok(Vec::new());
    }
    if !toks.iter().any(|t| matches!(t, CoefRuleTok::Eq)) {
        return Err(SessionError::runtime(
            198,
            format!("transform() requires 'pattern = expr' syntax: '{raw}'"),
        ));
    }
    let mut rules = Vec::new();
    let mut i = 0usize;
    while i < toks.len() {
        let mut pats = Vec::new();
        while i < toks.len() {
            match &toks[i] {
                CoefRuleTok::Word(w) => {
                    pats.push(w.clone());
                    i += 1;
                }
                CoefRuleTok::Eq => break,
            }
        }
        if pats.is_empty() || i >= toks.len() {
            return Err(SessionError::runtime(
                198,
                format!("invalid transform() rule in '{raw}'"),
            ));
        }
        i += 1; // consume '='
        let Some(CoefRuleTok::Word(expr)) = toks.get(i) else {
            return Err(SessionError::runtime(
                198,
                format!("missing expression in transform('{raw}')"),
            ));
        };
        if expr.trim().is_empty() {
            return Err(SessionError::runtime(
                198,
                "empty expression in transform()",
            ));
        }
        rules.push(CoefTransformRule {
            patterns: pats,
            expr: expr.clone(),
        });
        i += 1;
    }
    Ok(rules)
}

fn parse_coef_citype(arg: Option<&str>) -> Result<CoefCiType, SessionError> {
    let Some(raw) = arg else {
        return Err(SessionError::runtime(198, "citype() requires parentheses"));
    };
    match raw.trim() {
        "" | "norm" | "norma" | "normal" => Ok(CoefCiType::Normal),
        "logit" => Ok(CoefCiType::Logit),
        "probit" => Ok(CoefCiType::Probit),
        "atanh" => Ok(CoefCiType::Atanh),
        "log" => Ok(CoefCiType::Log),
        other => Err(SessionError::runtime(
            198,
            format!("citype({other}) not allowed"),
        )),
    }
}

/// Parse a numeric row/column index inside a `coefplot` matrix slice (`[idx,]`, `[,idx]`, `[idx]`):
/// positive finite floats are truncated toward zero (`1.5 -> 1`), `<= 0` returns `r(3301)`,
/// and non-numeric selectors return `r(198)`.
fn parse_coef_slice_index(sel: &str) -> Result<usize, SessionError> {
    let t = sel.trim();
    let v = t
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or_else(|| {
            SessionError::runtime(198, format!("invalid matrix slice selector '{t}'"))
        })?;
    let trunc = v.trunc();
    if trunc < 1.0 {
        return Err(SessionError::runtime(
            3301,
            format!("invalid matrix slice index '{t}'"),
        ));
    }
    if trunc > usize::MAX as f64 {
        return Err(SessionError::runtime(503, "conformability error"));
    }
    Ok(trunc as usize)
}

/// Format a `bylabel(...)` argument matching Stata `coefplot`: empty `bylabel()` is `None`;
/// a single outer pair of matching quotes wrapping a non-empty string is stripped, whereas
/// empty quotes `""` or multi-part / comma-suboption text is kept verbatim.
fn parse_coef_bylabel(raw: &str) -> Option<String> {
    let t = raw.trim();
    if t.is_empty() {
        return None;
    }
    if t.starts_with("`\"") && t.ends_with("\"'") && t.len() > 4 {
        let mut depth = 0usize;
        let b = t.as_bytes();
        let mut wraps_all = true;
        let mut i = 0usize;
        while i < b.len() {
            if b[i] == b'`' && i + 1 < b.len() && b[i + 1] == b'"' {
                depth += 1;
                i += 2;
            } else if b[i] == b'"' && i + 1 < b.len() && b[i + 1] == b'\'' {
                depth = depth.saturating_sub(1);
                i += 2;
                if depth == 0 && i < b.len() {
                    wraps_all = false;
                    break;
                }
            } else {
                i += 1;
            }
        }
        if wraps_all && depth == 0 {
            return Some(t[2..t.len() - 2].to_string());
        }
    }
    if t.len() > 2 && t.starts_with('"') && t.ends_with('"') && !t[1..t.len() - 1].contains('"') {
        return Some(t[1..t.len() - 1].to_string());
    }
    Some(t.to_string())
}

/// Strip a single outer Stata string wrapper (`"..."` or balanced `` `"..."' ``) from a
/// `coefplot` option token (`df(...)` / `aux(...)`), leaving multi-token quoted lists untouched.
fn strip_one_stata_quote(raw_in: &str) -> &str {
    let t = raw_in.trim();
    if t.len() >= 4 && t.starts_with("`\"") && t.ends_with("\"'") {
        let bytes = t.as_bytes();
        let mut depth = 0usize;
        let mut i = 0usize;
        let mut wraps_all = true;
        while i < bytes.len() {
            if i + 1 < bytes.len() && bytes[i] == b'`' && bytes[i + 1] == b'"' {
                depth += 1;
                i += 2;
            } else if i + 1 < bytes.len() && bytes[i] == b'"' && bytes[i + 1] == b'\'' {
                if depth == 0 {
                    wraps_all = false;
                    break;
                }
                depth -= 1;
                i += 2;
                if depth == 0 && i < bytes.len() {
                    wraps_all = false;
                    break;
                }
            } else {
                i += 1;
            }
        }
        if wraps_all && depth == 0 {
            return t[2..t.len() - 2].trim();
        }
    }
    if t.len() >= 2 && t.starts_with('"') && t.ends_with('"') && !t[1..t.len() - 1].contains('"') {
        return t[1..t.len() - 1].trim();
    }
    t
}

fn parse_coef_df(arg: Option<&str>) -> Result<CoefDfSpec, SessionError> {
    let Some(raw_in) = arg else {
        return Err(SessionError::runtime(198, "df() requires parentheses"));
    };
    let raw = strip_one_stata_quote(raw_in);
    if raw.is_empty() {
        return Ok(CoefDfSpec::Default);
    }
    if raw == "." {
        return Ok(CoefDfSpec::Missing);
    }
    if let Ok(v) = raw.parse::<f64>()
        && v.is_finite()
    {
        return Ok(CoefDfSpec::Const(v));
    }
    if raw.contains('(') || raw.contains(')') {
        return Err(SessionError::runtime(
            198,
            format!("invalid df({raw}) argument"),
        ));
    }
    if raw.contains('[') || raw.contains(']') {
        let slice = parse_coef_matrix_slice(raw)
            .ok_or_else(|| SessionError::runtime(198, format!("invalid df({raw}) matrix slice")))?;
        if !is_valid_stata_varname(&slice.name) {
            return Err(SessionError::runtime(
                198,
                format!("invalid df({raw}) matrix slice"),
            ));
        }
        // Validate numeric syntax eagerly (`r(198)` on non-numeric selectors like `M[row,]`),
        // deferring `<= 0` (`r(3301)`) until after matrix existence is checked so `df(nosuch[0,])`
        // returns missing `.` with `rc = 0` matching live Stata.
        if !slice
            .selector
            .trim()
            .parse::<f64>()
            .ok()
            .is_some_and(f64::is_finite)
        {
            return Err(SessionError::runtime(
                198,
                format!("invalid df({raw}) matrix slice"),
            ));
        }
        return Ok(CoefDfSpec::MatrixOrE(raw.to_string()));
    }
    if !is_valid_stata_varname(raw) {
        return Err(SessionError::runtime(
            198,
            format!("invalid df({raw}) argument"),
        ));
    }
    Ok(CoefDfSpec::MatrixOrE(raw.to_string()))
}

fn parse_coef_cismooth_arg(raw_in: &str) -> Result<Option<usize>, SessionError> {
    let raw = raw_in.trim();
    if raw.is_empty() {
        // Empty-paren `cismooth()` is a no-op (does not override enclosing scope).
        return Ok(None);
    }
    let mut n = 50usize;
    for sub in parse_options(raw)? {
        let sn = sub.name.as_str();
        let sarg = sub.arg.as_deref().unwrap_or("").trim();
        if sn == "n" {
            let v = sarg
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite() && x.fract() == 0.0 && *x >= 4.0 && *x <= 10_000.0)
                .ok_or_else(|| {
                    SessionError::runtime(
                        198,
                        format!("cismooth(n({sarg})) invalid: n must be an integer >= 4"),
                    )
                })?;
            n = v as usize;
        } else if opt_is(sn, "color", 3)
            || opt_is(sn, "lwidth", 2)
            || opt_is(sn, "intensity", 3)
            || opt_is(sn, "pstyle", 2)
            || opt_is(sn, "lpattern", 2)
        {
            // Cosmetic smooth-CI ribbon styling options.
        } else {
            return Err(SessionError::runtime(
                198,
                format!("option {} not allowed in cismooth()", sub.name),
            ));
        }
    }
    Ok(Some(n))
}

/// Exact outside-in interleaved confidence levels for `cismooth(n(#))` matching Stata `coefplot`:
/// `levels_desc[i] = 100 * (2*(n - i) - 1) / (2*n)` interleaved `0, n-1, 1, n-2, ...`.
fn cismooth_levels(n: usize) -> Vec<f64> {
    let desc: Vec<f64> = (0..n)
        .map(|i| 100.0 * (2 * (n - i) - 1) as f64 / (2 * n) as f64)
        .collect();
    let mut out = Vec::with_capacity(n);
    let mut lo = 0usize;
    let mut hi = n.saturating_sub(1);
    while lo <= hi && out.len() < n {
        out.push(desc[lo]);
        if lo < hi {
            out.push(desc[hi]);
        }
        lo += 1;
        if hi == 0 {
            break;
        }
        hi -= 1;
    }
    out
}

fn parse_coef_levels(arg: Option<&str>) -> Result<Vec<f64>, SessionError> {
    let Some(raw_in) = arg else {
        return Err(SessionError::runtime(198, "levels() requires parentheses"));
    };
    let raw = raw_in.trim();
    if raw.is_empty() {
        return Ok(vec![crate::estimation::result::DEFAULT_CONFIDENCE_LEVEL]);
    }
    let nums = crate::runtime::control_flow::expand_numlist(raw)
        .map_err(|_| SessionError::runtime(198, format!("invalid levels({raw}) numlist")))?;
    if nums.is_empty() {
        return Ok(vec![crate::estimation::result::DEFAULT_CONFIDENCE_LEVEL]);
    }
    let mut out = Vec::with_capacity(nums.len());
    for v in nums {
        let s = format!("{v}");
        out.push(crate::estimation::result::parse_level_option(Some(&s))?);
    }
    Ok(out)
}

/// A matrix or level list option of `coefplot` (an empty one is not given).
fn matrix_option(arg: Option<&str>) -> Option<String> {
    arg.map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn apply_coef_scope_opt(
    scope: &mut CoefScopeOpts,
    opt: &ParsedOption,
    allow_bylabel: bool,
) -> Result<bool, SessionError> {
    let n = opt.name.as_str();
    let rn = opt.raw_name.as_str();
    let a = opt.arg.as_deref();
    let once = scope.note(opt)?;
    if opt_is(n, "label", 3) {
        scope.label = Some(text_lines(a)?.join(" "));
    } else if allow_bylabel && opt_is(rn, "bylabel", 5) {
        let Some(raw) = a else {
            return Err(SessionError::runtime(198, "bylabel() requires parentheses"));
        };
        if scope.seen_bylabel {
            return Err(SessionError::runtime(198, "option bylabel() repeated"));
        }
        scope.seen_bylabel = true;
        if let Some(parsed) = parse_coef_bylabel(raw) {
            scope.bylabel = Some(parsed);
        }
    } else if n == "keep" {
        scope
            .keep
            .extend(a.unwrap_or("").split_whitespace().map(str::to_string));
    } else if n == "drop" {
        scope
            .drop
            .extend(a.unwrap_or("").split_whitespace().map(str::to_string));
    } else if n == "eform" && (a.is_none() || opt.is_given()) {
        let patterns = a.unwrap_or("").split_whitespace().map(str::to_string);
        let all = scope.eform.get_or_insert_default();
        all.extend(patterns);
        if opt.is_blank() {
            // Black-box `coefplot` 1.8: `eform( )` names no coefficient, `eform()` is not there.
            all.push(String::new());
        }
    } else if matches!(once, "eform()" | "noeform" | "noomitted" | "nobaselevels") {
        // As without it.
    } else if opt_is(n, "omitted", 4) {
        if a.is_some() {
            return Err(SessionError::runtime(
                198,
                "option omitted takes no argument",
            ));
        }
        scope.omitted = true;
    } else if opt_is(n, "baselevels", 4) {
        if a.is_some() {
            return Err(SessionError::runtime(
                198,
                "option baselevels takes no argument",
            ));
        }
        scope.baselevels = true;
    } else if n == "noci" {
        if a.is_some() {
            return Err(SessionError::runtime(198, "option noci takes no argument"));
        }
        scope.noci = true;
    } else if n == "b" {
        scope.b_opt = matrix_option(a);
    } else if n == "se" {
        scope.se_opt = matrix_option(a);
    } else if n == "v" {
        scope.v_opt = matrix_option(a);
    } else if n == "ci" {
        scope.ci_opt = matrix_option(a);
    } else if opt_is(n, "at", 2) {
        // Coordinate option accepted cleanly.
    } else if opt_is(n, "asequation", 4) {
        scope.asequation = Some(a.unwrap_or("").trim().trim_matches('"').to_string());
    } else if opt_is(n, "swapnames", 4) {
        if a.is_some() {
            return Err(SessionError::runtime(
                198,
                "option swapnames takes no argument",
            ));
        }
        scope.swapnames = true;
    } else if opt_is(rn, "levels", 5) || crate::estimation::result::is_level_option(rn) {
        if scope.levels.is_some() {
            return Err(SessionError::runtime(198, "option levels() repeated"));
        }
        scope.levels = Some(parse_coef_levels(a)?);
    } else if rn == "rescale" {
        if a.is_none() {
            return Err(SessionError::runtime(198, "rescale() requires parentheses"));
        }
        if scope.rescale.is_some() {
            return Err(SessionError::runtime(198, "option rescale() repeated"));
        }
        scope.rescale = Some(parse_coef_rescale(a)?);
    } else if opt_is(rn, "transform", 5) {
        if a.is_none() {
            return Err(SessionError::runtime(
                198,
                "transform() requires parentheses",
            ));
        }
        if scope.transform.is_some() {
            return Err(SessionError::runtime(198, "option transform() repeated"));
        }
        scope.transform = Some(parse_coef_transform(a)?);
    } else if rn == "df" {
        if scope.df.is_some() {
            return Err(SessionError::runtime(198, "option df() repeated"));
        }
        scope.df = Some(parse_coef_df(a)?);
    } else if rn == "citype" {
        if scope.citype.is_some() {
            return Err(SessionError::runtime(198, "option citype() repeated"));
        }
        scope.citype = Some(parse_coef_citype(a)?);
    } else if opt_is(rn, "cismooth", 3) {
        match a {
            None => {
                if scope.cismooth_flag {
                    return Err(SessionError::runtime(198, "option cismooth repeated"));
                }
                scope.cismooth_flag = true;
            }
            Some(raw_in) => {
                if scope.cismooth_arg.is_some() {
                    return Err(SessionError::runtime(198, "option cismooth() repeated"));
                }
                scope.cismooth_arg = Some(parse_coef_cismooth_arg(raw_in)?);
            }
        }
    } else if rn == "aux" {
        let Some(raw) = a else {
            return Err(SessionError::runtime(198, "aux() requires parentheses"));
        };
        if scope.seen_aux {
            return Err(SessionError::runtime(198, "option aux() repeated"));
        }
        scope.seen_aux = true;
        // Strip a single outer Stata quote wrapper before splitting so `aux("b[1,] V[1,]")`,
        // Matrix `aux("2 3")`, `aux("b [1,]")`, `aux("b" "V")`, and `aux("")` / `` aux(`""') ``
        // all match live Stata `coefplot`.
        let outer = strip_one_stata_quote(raw);
        for tok in split_coefplot_names(outer) {
            let clean = strip_one_stata_quote(&tok);
            if !clean.is_empty() {
                scope.aux.push(clean.to_string());
            }
        }
    } else if opt_is(rn, "offset", 3) {
        let Some(raw) = a else {
            return Err(SessionError::runtime(198, "offset() requires parentheses"));
        };
        if scope.seen_offset {
            return Err(SessionError::runtime(198, "option offset() repeated"));
        }
        scope.seen_offset = true;
        let raw = raw.trim();
        if !raw.is_empty() {
            let v = raw
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or_else(|| {
                    SessionError::runtime(198, format!("invalid offset({raw}) argument"))
                })?;
            scope.offset = Some(v);
        }
    } else {
        return Ok(false);
    }
    Ok(true)
}

fn is_coefplot_cosmetic_option(n: &str) -> bool {
    is_style_name(n) || is_in(COEF_OF_PLOT, n) || is_in(COEF_OF_GRAPH, n)
}

const COEF_OF_PLOT: &str = "\
    ciop.ts cirec.ast rec.ast citop barw.idth ren.ame nokey key base xli.ne yli.ne cm.issing";

/// Black-box `coefplot` 1.8: r(198) among the options of a model or in `p1()`.
const COEF_OF_GRAPH: &str = "\
    grid nogrid nooff.sets head.ings gro.ups ord.er eqla.bels noeqla.bels eqstr.ict byop.ts \
    norec.ycle for.mat nolab.els addp.lot nores.ize relo.cate plotl.abels noplotl.abels \
    mylab.els nogra.ph noreg.raph subo.pts hor.izontal vert.ical";

fn split_top_level_backslash(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut pdepth = 0usize;
    let mut bdepth = 0usize;
    let mut in_quotes = false;
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'"' => in_quotes = !in_quotes,
            b'(' if !in_quotes => pdepth += 1,
            b')' if !in_quotes => pdepth = pdepth.saturating_sub(1),
            b'[' if !in_quotes => bdepth += 1,
            b']' if !in_quotes => bdepth = bdepth.saturating_sub(1),
            b'\\' if !in_quotes && pdepth == 0 && bdepth == 0 => {
                out.push(s[start..i].trim());
                i += 1;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(s[start..].trim());
    out
}

/// The number in `p1`, `p2` and so on.
fn plot_number(name: &str) -> Option<usize> {
    let digits = name.strip_prefix('p')?;
    let is_number = digits.bytes().all(|b| b.is_ascii_digit()) && !digits.starts_with('0');
    digits.parse().ok().filter(|_| is_number)
}

fn parse_coef_model_opts(opts: &str) -> Result<CoefScopeOpts, SessionError> {
    let mut scope = CoefScopeOpts::default();
    let mut m_gopts = GraphOptions::default();
    for opt in parse_options(opts.trim().trim_end_matches(','))? {
        if opt.raw_name == "at" || is_in(COEF_OF_GRAPH, &opt.raw_name) {
            return Err(SessionError::option_not_allowed(&opt.raw_name));
        }
        if opt.name != "b" && m_gopts.take(&opt, false)? {
            continue;
        }
        if apply_coef_scope_opt(&mut scope, &opt, false)? {
            continue;
        }
        if !is_coefplot_cosmetic_option(opt.name.as_str()) {
            return Err(SessionError::option_not_allowed(&opt.raw_name));
        }
    }
    Ok(scope)
}

fn substitute_coef_at(expr: &str, val: f64) -> String {
    let repl = format!("({val:.17e})");
    let mut out = String::with_capacity(expr.len() + 24);
    let mut in_q = false;
    for ch in expr.chars() {
        match ch {
            '"' => {
                in_q = !in_q;
                out.push('"');
            }
            '@' if !in_q => out.push_str(&repl),
            _ => out.push(ch),
        }
    }
    out
}

fn eval_coef_transform(
    session: &StataSession,
    expr: &str,
    val: f64,
) -> Result<Option<f64>, SessionError> {
    if !val.is_finite() {
        return Ok(None);
    }
    let sub = substitute_coef_at(expr, val);
    match crate::runtime::expr::eval_scalar_expr(session, &sub) {
        Ok(StataScalar::Float(v)) if v.is_finite() => Ok(Some(v)),
        Ok(StataScalar::Float(_) | StataScalar::Missing(_)) => Ok(None),
        Ok(StataScalar::String(_)) => Err(SessionError::runtime(
            109,
            format!("type mismatch in transform({expr})"),
        )),
        Err(e) => Err(e),
    }
}

fn coef_crit_value(level: f64, df: Option<f64>) -> Result<Option<f64>, SessionError> {
    let half_alpha = (1.0 - level / 100.0) * 0.5;
    match df {
        None => Normal::new(0.0, 1.0)
            .map_err(|_| SessionError::runtime(198, "normal distribution"))
            .map(|d| Some(d.inverse_cdf(1.0 - half_alpha))),
        Some(d) if !d.is_finite() || d <= 0.0 => Ok(None),
        Some(d) => Ok(crate::runtime::expr_ext::eval_inv_t_tail_pub(d, half_alpha)),
    }
}

/// Stata `ttail(df, t)` returns missing when `df > 2^54` (`18_014_398_509_481_984`).
const STATA_MAX_TTAIL_DF: f64 = 18_014_398_509_481_984.0;

fn coef_p_value(t_abs: f64, df: Option<f64>) -> Option<f64> {
    if !t_abs.is_finite() {
        return None;
    }
    match df {
        None => Normal::new(0.0, 1.0).ok().map(|d| 2.0 * d.sf(t_abs)),
        Some(d) if !d.is_finite() || d <= 0.0 || d > STATA_MAX_TTAIL_DF => None,
        Some(d) if d >= 1e8 => Normal::new(0.0, 1.0).ok().map(|n| 2.0 * n.sf(t_abs)),
        Some(d) => StudentsT::new(0.0, 1.0, d).ok().map(|s| 2.0 * s.sf(t_abs)),
    }
}

fn compute_coef_ci(b: f64, se: f64, crit: f64, citype: CoefCiType) -> (Option<f64>, Option<f64>) {
    if !b.is_finite() || !se.is_finite() || se < 0.0 || !crit.is_finite() {
        return (None, None);
    }
    let clean = |x: f64| x.is_finite().then_some(x);
    match citype {
        CoefCiType::Normal => (clean(b - crit * se), clean(b + crit * se)),
        CoefCiType::Logit => {
            if b > 0.0 && b < 1.0 {
                let l = (b / (1.0 - b)).ln();
                let s = se / (b * (1.0 - b));
                let invlogit = |x: f64| {
                    if x >= 0.0 {
                        1.0 / (1.0 + (-x).exp())
                    } else {
                        let e = x.exp();
                        e / (1.0 + e)
                    }
                };
                (clean(invlogit(l - crit * s)), clean(invlogit(l + crit * s)))
            } else {
                (None, None)
            }
        }
        CoefCiType::Probit => {
            if b > 0.0
                && b < 1.0
                && let Ok(norm) = Normal::new(0.0, 1.0)
            {
                let z = norm.inverse_cdf(b);
                let pdf = (-0.5 * z * z).exp() / (2.0 * std::f64::consts::PI).sqrt();
                if pdf > 0.0 && pdf.is_finite() {
                    let s = se / pdf;
                    return (clean(norm.cdf(z - crit * s)), clean(norm.cdf(z + crit * s)));
                }
            }
            (None, None)
        }
        CoefCiType::Atanh => {
            if b > -1.0 && b < 1.0 {
                let a = b.atanh();
                let s = se / (1.0 - b * b);
                (clean((a - crit * s).tanh()), clean((a + crit * s).tanh()))
            } else {
                (None, None)
            }
        }
        CoefCiType::Log => {
            if b > 0.0 {
                let l = b.ln();
                let s = se / b;
                (clean((l - crit * s).exp()), clean((l + crit * s).exp()))
            } else {
                (None, None)
            }
        }
    }
}

/// Purely positional matrix lookup matching Stata `coefplot` semantics for `df(mat)` and
/// `aux(mat)` across both `Estimates` (`e(mat)`) and `Matrix` (`matrix(M)`) modes:
/// - Unsliced `mat` (or `"mat"`): reads row 1 positionally `0..expected_len` **iff**
///   `m.cols == expected_len`.
/// - Row slice `mat[r,]` / `mat[r, .]` / `mat[r]`: reads row `r` (truncating positive floats;
///   `<= 0` -> `r(3301)`, `r > m.rows` -> `r(503)`), returning `Ok(None)` if `m.cols != expected_len`.
/// - Column slice `mat[,c]` / `mat[., c]`: reads col `c` (`<= 0` -> `r(3301)`, `c > m.cols` -> `r(503)`),
///   returning `Ok(None)` if `m.rows != expected_len`.
///
/// Rejects invalid slices (`mat[,]`, `mat[1,2]`, non-numeric selectors `mat[rowname,]`) with
/// `r(198)`, and returns `Ok(None)` (missing `.`) when absent or length-mismatched.
fn lookup_positional_matrix_vec(
    get_mat: impl FnOnce(&str) -> Option<StataMatrix>,
    expected_len: usize,
    spec: &str,
) -> Result<Option<Vec<Option<f64>>>, SessionError> {
    let raw = strip_one_stata_quote(spec);
    if raw.is_empty() {
        return Ok(None);
    }
    if raw.contains('[') || raw.contains(']') {
        let slice = parse_coef_matrix_slice(raw).ok_or_else(|| {
            SessionError::runtime(198, format!("invalid matrix specification '{raw}'"))
        })?;
        // Validate numeric selector syntax (`r(198)`) before existence check, then check matrix
        // existence BEFORE `<= 0` (`r(3301)`) so `nosuch[0,]` returns `Ok(None)` matching Stata.
        let sel_t = slice.selector.trim();
        if !sel_t.parse::<f64>().ok().is_some_and(f64::is_finite) {
            return Err(SessionError::runtime(
                198,
                format!("invalid matrix slice selector '{sel_t}'"),
            ));
        }
        let Some(m) = get_mat(&slice.name) else {
            return Ok(None);
        };
        let idx = parse_coef_slice_index(sel_t)?;
        let vals = match slice.axis {
            CoefMatAxis::Row => {
                if idx > m.rows {
                    return Err(SessionError::runtime(503, "conformability error"));
                }
                if m.cols != expected_len {
                    return Ok(None);
                }
                (0..expected_len)
                    .map(|j| cell_value(&m, idx - 1, j))
                    .collect()
            }
            CoefMatAxis::Col => {
                if idx > m.cols {
                    return Err(SessionError::runtime(503, "conformability error"));
                }
                if m.rows != expected_len {
                    return Ok(None);
                }
                (0..expected_len)
                    .map(|i| cell_value(&m, i, idx - 1))
                    .collect()
            }
        };
        Ok(Some(vals))
    } else {
        let Some(m) = get_mat(raw) else {
            return Ok(None);
        };
        if m.cols != expected_len || m.rows == 0 {
            return Ok(None);
        }
        let vals = (0..expected_len).map(|j| cell_value(&m, 0, j)).collect();
        Ok(Some(vals))
    }
}

fn split_coefplot_names(raw: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let s = raw.trim();
    let b = s.as_bytes();
    let mut i = 0usize;
    while i < b.len() {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if i >= b.len() {
            break;
        }
        let start = i;
        let mut pdepth = 0usize;
        let mut bdepth = 0usize;
        let mut in_quotes = false;
        while i < b.len() {
            match b[i] {
                b'"' => in_quotes = !in_quotes,
                b'(' if !in_quotes => pdepth += 1,
                b')' if !in_quotes => pdepth = pdepth.saturating_sub(1),
                b'[' if !in_quotes => bdepth += 1,
                b']' if !in_quotes => bdepth = bdepth.saturating_sub(1),
                c if c.is_ascii_whitespace() && !in_quotes && pdepth == 0 && bdepth == 0 => break,
                _ => {}
            }
            i += 1;
        }
        let tok = &s[start..i];
        // Attach a detached slice suffix (`aux(m2r [2,])`) onto the preceding matrix name.
        if tok.starts_with('[')
            && let Some(prev) = out.last_mut()
            && !prev.contains('[')
            && !prev.contains(']')
        {
            prev.push_str(tok);
        } else {
            out.push(tok.to_string());
        }
    }
    out
}

fn parse_coefplot_models(main: &str) -> Result<Vec<ModelRequest>, SessionError> {
    let s = main.trim();
    let b = s.as_bytes();
    let mut i = 0usize;
    let mut out = Vec::new();
    while i < b.len() {
        if b[i].is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b[i] == b'|' {
            i += 1;
            continue;
        }
        if b[i] == b'\\' {
            // Standalone top-level `\` outside `(...)` inserts an implicit active-estimates (`.`)
            // plot slot (`coefplot m1 \ m2` -> 3 plots: `m1`, `.`, `m2`, matching Stata).
            out.push(ModelRequest {
                name: ".".to_string(),
                scope: CoefScopeOpts {
                    label: Some(".".to_string()),
                    ..CoefScopeOpts::default()
                },
                merge_with_prev: false,
            });
            i += 1;
            continue;
        }
        if b[i] == b'(' {
            let close = matching_paren(s, i)?;
            let inner = &s[i + 1..close];
            let bs_parts: Vec<&str> = split_top_level_backslash(inner)
                .into_iter()
                .filter(|p| !p.is_empty())
                .collect();
            if bs_parts.len() <= 1 {
                let (names, opts) = split_options(inner);
                let scope = parse_coef_model_opts(opts)?;
                let names: Vec<String> = split_coefplot_names(names)
                    .into_iter()
                    .filter(|n| n != "||" && !n.is_empty())
                    .collect();
                let names = if names.is_empty() {
                    vec![".".to_string()]
                } else {
                    names
                };
                for n in names {
                    out.push(ModelRequest {
                        name: n,
                        scope: scope.clone(),
                        merge_with_prev: false,
                    });
                }
            } else {
                // `(m1, opts1 \ m2, opts2)` merges sub-models into one plot slot. When no
                // preceding `\`-part has its own comma options (e.g. `(m1 \ m2, rescale(10))`),
                // the final part's options apply to every sub-model in the group.
                let split_parts: Vec<(&str, &str)> =
                    bs_parts.iter().map(|p| split_options(p)).collect();
                let earlier_have_opts = split_parts[..split_parts.len() - 1]
                    .iter()
                    .any(|(_, o)| !o.trim().is_empty());
                let shared_scope = if earlier_have_opts {
                    None
                } else {
                    Some(parse_coef_model_opts(split_parts.last().unwrap().1)?)
                };
                let mut first_in_group = true;
                let last_part_idx = split_parts.len() - 1;
                for (part_idx, (names_raw, opts_raw)) in split_parts.into_iter().enumerate() {
                    let scope = match &shared_scope {
                        Some(sc) => sc.clone(),
                        None => {
                            let sc = parse_coef_model_opts(opts_raw)?;
                            // Live Stata rejects `cismooth` on non-final `\`-merged segments.
                            if part_idx < last_part_idx
                                && (sc.cismooth_flag || sc.cismooth_arg.is_some())
                            {
                                return Err(SessionError::runtime(
                                    198,
                                    "option cismooth not allowed on merged model",
                                ));
                            }
                            sc
                        }
                    };
                    let names: Vec<String> = split_coefplot_names(names_raw)
                        .into_iter()
                        .filter(|n| n != "||" && !n.is_empty())
                        .collect();
                    let names = if names.is_empty() {
                        vec![".".to_string()]
                    } else {
                        names
                    };
                    for n in names {
                        out.push(ModelRequest {
                            name: n,
                            scope: scope.clone(),
                            merge_with_prev: !first_in_group,
                        });
                        first_in_group = false;
                    }
                }
            }
            i = close + 1;
            continue;
        }
        // Bare `matrix(...)` / `mat(...)` token: whitespace always terminates an unparenthesized
        // top-level token (matching Stata `tokenize`: `coefplot matrix(M[1, ])` -> `r(198)` while
        // `coefplot (matrix(M[1, ]))` -> `rc = 0`), and the matching `)` closes `matrix(...)`
        // immediately even if `[` inside is unclosed (`coefplot matrix(M[1), nodraw` -> `r(198)`).
        let start = i;
        let mut pdepth = 0usize;
        while i < b.len() {
            match b[i] {
                b'(' if pdepth == 0 => {
                    let word = s[start..i].trim();
                    if opt_is(word, "matrix", 3) {
                        pdepth += 1;
                    } else {
                        break;
                    }
                }
                b'(' => pdepth += 1,
                b')' if pdepth > 0 => {
                    pdepth -= 1;
                    if pdepth == 0 {
                        i += 1;
                        break;
                    }
                }
                c if c.is_ascii_whitespace() => break,
                _ => {}
            }
            i += 1;
        }
        out.push(ModelRequest {
            name: s[start..i].to_string(),
            scope: CoefScopeOpts::default(),
            merge_with_prev: false,
        });
    }
    Ok(out)
}

/// `(b, V, df_r)` of a set of estimation results.
fn estimation_matrices(
    store: &ReturnStore,
    fallback: Option<&crate::estimation::EstimationResult>,
) -> Option<(StataMatrix, Option<StataMatrix>, Option<f64>)> {
    let df_of = |s: Option<&StataScalar>| match s {
        Some(StataScalar::Float(v)) if v.is_finite() && *v > 0.0 => Some(*v),
        _ => None,
    };
    if let Some(b) = store.get_matrix("b") {
        return Some((
            b.clone(),
            store.get_matrix("V").cloned(),
            df_of(store.get_scalar("df_r")),
        ));
    }
    let est = fallback?;
    Some((
        est.b_matrix(),
        Some(est.v_matrix()),
        df_of(store.get_scalar("df_r")),
    ))
}

fn cell_value(m: &StataMatrix, row: usize, col: usize) -> Option<f64> {
    match m.values.get(row * m.cols + col)? {
        MatrixCell::Finite(v) => Some(*v),
        MatrixCell::Missing(_) => None,
    }
}

/// The number and the letters before the point in `1b.g` or `co.x`. Black-box `coefplot` 1.8: in
/// `oL.x` and `3oL.g` it finds no marks.
fn mark_letters(prefix: &str) -> Option<&str> {
    let letters = prefix.trim_start_matches(|c: char| c.is_ascii_digit());
    letters
        .bytes()
        .all(|b| b"bcno".contains(&b))
        .then_some(letters)
}

/// `(base, omitted)` flags of a coefficient stripe (`1b.g`, `o.x`, `1b.g#co.x`; `1bn.g` is
/// neither).
fn term_flags(term: &str) -> (bool, bool) {
    let mut base = false;
    let mut omitted = false;
    for part in term.split('#') {
        if let Some(letters) = part.rsplit_once('.').and_then(|(p, _)| mark_letters(p)) {
            if letters.contains('o') {
                omitted = true;
            }
            if letters.contains('b') && !letters.contains("bn") {
                base = true;
            }
        }
    }
    (base, omitted)
}

/// `2o.g#co.x` as `2.g#c.x`, and `o.x` as `x`.
fn unmarked_term(term: &str) -> String {
    let unmarked = |part: &str| match part.rsplit_once('.') {
        Some((prefix, name)) if mark_letters(prefix).is_some() => {
            let prefix = prefix.replace(['b', 'n', 'o'], "");
            let dot = if prefix.is_empty() { "" } else { "." };
            format!("{prefix}{dot}{name}")
        }
        _ => part.to_string(),
    };
    let parts: Vec<String> = term.split('#').map(unmarked).collect();
    parts.join("#")
}

fn coef_pattern_matches(pattern: &str, eq: &str, term: &str) -> bool {
    match pattern.split_once(':') {
        Some((pe, pt)) => {
            (pe.is_empty() || crate::commands::wildcard_match(pe, eq))
                && (pt.is_empty() || crate::commands::wildcard_match(pt, term))
        }
        None => crate::commands::wildcard_match(pattern, term),
    }
}

fn parse_coeflabels(arg: &str) -> Result<BTreeMap<String, String>, SessionError> {
    let mut out = BTreeMap::new();
    let tokens = split_quoted_tokens(&arg.replace('=', " = "))?;
    let mut i = 0usize;
    while i + 2 < tokens.len() {
        if tokens.get(i + 1).map(String::as_str) == Some("=") {
            if let Some(text) = tokens.get(i + 2) {
                out.insert(tokens[i].clone(), unquote_stata_string(text)?);
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    Ok(out)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CoefMatAxis {
    Row,
    Col,
}

#[derive(Debug, Clone)]
struct CoefMatSlice {
    name: String,
    axis: CoefMatAxis,
    selector: String,
}

fn parse_coef_matrix_arg(raw: &str) -> Option<Result<CoefMatSlice, SessionError>> {
    let trimmed = raw.trim();
    let open = trimmed.find('(')?;
    let head = trimmed[..open].trim();
    if !opt_is(head, "matrix", 3) {
        return None;
    }
    if !trimmed.ends_with(')') {
        return Some(Err(SessionError::runtime(
            198,
            format!("invalid matrix specification '{trimmed}'"),
        )));
    }
    let inner = trimmed[open + 1..trimmed.len() - 1].trim();
    if inner.is_empty() {
        return Some(Err(SessionError::runtime(111, "matrix not found")));
    }
    let mut slice = match parse_coef_matrix_slice(inner) {
        Some(s) => s,
        None => {
            return Some(Err(SessionError::runtime(
                198,
                format!("invalid matrix specification '{trimmed}'"),
            )));
        }
    };
    if inner.contains('[') || inner.contains(']') {
        let sel = slice.selector.trim();
        if sel.starts_with('"') || sel.starts_with("`\"") {
            return Some(Err(SessionError::runtime(
                101,
                format!("invalid matrix slice selector '{sel}'"),
            )));
        }
        match parse_coef_slice_index(sel) {
            Ok(idx) => slice.selector = idx.to_string(),
            Err(err) => return Some(Err(err)),
        }
    }
    Some(Ok(slice))
}

fn parse_coef_matrix_slice(raw: &str) -> Option<CoefMatSlice> {
    let s = raw.trim();
    if s.is_empty() {
        return None;
    }
    if s.contains('[') || s.contains(']') {
        let open = s.find('[')?;
        if !s.ends_with(']') {
            return None;
        }
        let name = s[..open].trim();
        if name.is_empty() || name.contains('[') || name.contains(']') {
            return None;
        }
        let inner = s[open + 1..s.len() - 1].trim();
        if inner.is_empty() || inner.contains('[') || inner.contains(']') {
            return None;
        }
        if let Some((r_part, c_part)) = inner.split_once(',') {
            if c_part.contains(',') {
                return None;
            }
            let r = r_part.trim();
            let c = c_part.trim();
            let r_all = r.is_empty() || r == ".";
            let c_all = c.is_empty() || c == ".";
            if !r_all && c_all {
                return Some(CoefMatSlice {
                    name: name.to_string(),
                    axis: CoefMatAxis::Row,
                    selector: r.to_string(),
                });
            }
            if r_all && !c_all {
                return Some(CoefMatSlice {
                    name: name.to_string(),
                    axis: CoefMatAxis::Col,
                    selector: c.to_string(),
                });
            }
            return None;
        }
        if inner == "." {
            return None;
        }
        return Some(CoefMatSlice {
            name: name.to_string(),
            axis: CoefMatAxis::Row,
            selector: inner.to_string(),
        });
    }
    Some(CoefMatSlice {
        name: s.to_string(),
        axis: CoefMatAxis::Row,
        selector: "1".to_string(),
    })
}

fn lookup_coef_matrix(session: &StataSession, raw_name: &str) -> Option<StataMatrix> {
    let name = raw_name.trim();
    if let Some(inner) = name.strip_prefix("r(").and_then(|s| s.strip_suffix(')')) {
        return session.r_returns().get_matrix(inner.trim()).cloned();
    }
    if let Some(inner) = name.strip_prefix("e(").and_then(|s| s.strip_suffix(')')) {
        return session.e_returns().get_matrix(inner.trim()).cloned();
    }
    session.matrix(name).cloned()
}

fn resolve_stripe_selector(stripes: &[(String, String)], sel: &str) -> Option<usize> {
    let clean = sel.trim().trim_matches('"');
    if let Ok(idx) = clean.parse::<usize>()
        && idx >= 1
        && idx <= stripes.len()
    {
        return Some(idx - 1);
    }
    stripes
        .iter()
        .position(|(eq, name)| name == clean || (!eq.is_empty() && format!("{eq}:{name}") == clean))
}

type MatrixStripeVector = (Vec<(String, String)>, Vec<Option<f64>>);

fn extract_matrix_vector(
    mat: &StataMatrix,
    axis: CoefMatAxis,
    selector: &str,
) -> Option<MatrixStripeVector> {
    match axis {
        CoefMatAxis::Row => {
            let r = resolve_stripe_selector(&mat.row_stripes, selector)?;
            let vals = (0..mat.cols).map(|c| cell_value(mat, r, c)).collect();
            Some((mat.col_stripes.clone(), vals))
        }
        CoefMatAxis::Col => {
            let c = resolve_stripe_selector(&mat.col_stripes, selector)?;
            let vals = (0..mat.rows).map(|r| cell_value(mat, r, c)).collect();
            Some((mat.row_stripes.clone(), vals))
        }
    }
}

fn resolve_aux_vector(
    session: &StataSession,
    base_mat: &StataMatrix,
    base_axis: CoefMatAxis,
    spec: &str,
) -> Option<Vec<Option<f64>>> {
    let s = spec.trim();
    if s.is_empty() {
        return None;
    }
    // Try selector within `base_mat` first (`2`, `"se"`, `"ll"`).
    if let Some((_, vals)) = extract_matrix_vector(base_mat, base_axis, s) {
        return Some(vals);
    }
    // Otherwise parse as an external matrix slice (`M[2,]`, `SE`, `r(table)[5,]`).
    let slice = parse_coef_matrix_slice(s)?;
    let mat = lookup_coef_matrix(session, &slice.name)?;
    extract_matrix_vector(&mat, slice.axis, &slice.selector).map(|(_, v)| v)
}

/// One confidence interval of a `coefplot` model.
enum CoefCi {
    /// Computed at a confidence level.
    Level(f64),
    /// Given lower and upper limits.
    Limits(Vec<Option<f64>>, Vec<Option<f64>>),
}

/// `ci(spec [spec ...])`: each `spec` is a confidence level, `(lower upper)`, or a matrix with
/// the limits in its first two rows. `vector` reads one vector.
fn parse_coef_ci(
    raw: &str,
    vector: impl Fn(&str) -> Result<Vec<Option<f64>>, SessionError>,
) -> Result<Vec<CoefCi>, SessionError> {
    split_coefplot_names(raw)
        .iter()
        .map(|token| {
            if let Some(pair) = token.strip_prefix('(').and_then(|t| t.strip_suffix(')')) {
                return match split_coefplot_names(pair).as_slice() {
                    [lower, upper] => Ok(CoefCi::Limits(vector(lower)?, vector(upper)?)),
                    [] | [_] => Err(SessionError::runtime(503, "ci(): upper limit missing")),
                    _ => Err(SessionError::runtime(198, "ci(): too many limits")),
                };
            }
            if let Ok(level) = token.parse::<f64>() {
                return if level > 0.0 && level < 100.0 {
                    Ok(CoefCi::Level(level))
                } else {
                    Err(SessionError::runtime(125, "ci(): invalid level"))
                };
            }
            let name = strip_one_stata_quote(token);
            if !is_valid_stata_varname(name) {
                return Err(SessionError::runtime(198, format!("ci({name}) invalid")));
            }
            Ok(CoefCi::Limits(
                vector(&format!("{name}[1,]"))?,
                vector(&format!("{name}[2,]"))?,
            ))
        })
        .collect()
}

fn split_top_level_double_pipe(s: &str) -> Vec<&str> {
    let b = s.as_bytes();
    let mut out = Vec::new();
    let mut start = 0usize;
    let mut depth = 0usize;
    let mut in_quotes = false;
    let mut i = 0usize;
    while i < b.len() {
        match b[i] {
            b'"' => in_quotes = !in_quotes,
            b'(' if !in_quotes => depth += 1,
            b')' if !in_quotes => depth = depth.saturating_sub(1),
            b'|' if !in_quotes && depth == 0 && i + 1 < b.len() && b[i + 1] == b'|' => {
                out.push(s[start..i].trim());
                i += 2;
                start = i;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    out.push(s[start..].trim());
    out
}

#[allow(clippy::too_many_lines)]
fn build_coefplot(
    session: &StataSession,
    rest: &str,
    command: &str,
) -> Result<(PlotSpec, GraphTarget, CoefplotSideEffects), SessionError> {
    // Support `coefplot sub1 [, subopts] || sub2 [, subopts] || , global_opts`,
    // `coefplot sub1 || sub2, sub2_opts ||` (trailing empty `||` keeps `sub2_opts` scoped to
    // `sub2`), `coefplot || m2` / `coefplot m1 || || m2` (leading/middle empty `||` inserts
    // implicit active-estimates `.` subgraph), and `coefplot sub1 || sub2, global_opts`.
    let raw_pipe_parts: Vec<&str> = split_top_level_double_pipe(rest);
    let mut subgraphs: Vec<CoefSubgraph> = Vec::new();
    let mut global_opts_chunks: Vec<String> = Vec::new();
    let parse_sg_opts = |o_part: &str| -> Result<CoefScopeOpts, SessionError> {
        let mut sg_scope = CoefScopeOpts::default();
        if !o_part.trim().is_empty() {
            let mut sg_gopts = GraphOptions::default();
            for opt in parse_options(o_part)? {
                if opt.name != "b" && sg_gopts.take(&opt, false)? {
                    continue;
                }
                if apply_coef_scope_opt(&mut sg_scope, &opt, true)? {
                    continue;
                }
                if !is_coefplot_cosmetic_option(opt.name.as_str()) {
                    return Err(SessionError::option_not_allowed(&opt.raw_name));
                }
            }
        }
        Ok(sg_scope)
    };
    if raw_pipe_parts.len() > 1 {
        let last_idx = raw_pipe_parts.len() - 1;
        for (idx, part) in raw_pipe_parts.into_iter().enumerate() {
            if idx == last_idx {
                if part.is_empty() {
                    // Trailing `||` with no global options: preceding segment kept its own opts.
                    continue;
                }
                let (m_part, o_part) = split_options(part);
                if m_part.trim().is_empty() {
                    if !o_part.trim().is_empty() {
                        global_opts_chunks.push(o_part.trim().to_string());
                    }
                } else {
                    let models = parse_coefplot_models(m_part)?;
                    if !o_part.trim().is_empty() {
                        global_opts_chunks.push(o_part.trim().to_string());
                    }
                    subgraphs.push(CoefSubgraph {
                        models,
                        scope: CoefScopeOpts::default(),
                    });
                }
            } else if part.is_empty() {
                // Leading or intermediate empty `||` segment: implicit active-estimates (`.`).
                subgraphs.push(CoefSubgraph {
                    models: vec![ModelRequest {
                        name: ".".into(),
                        ..ModelRequest::default()
                    }],
                    scope: CoefScopeOpts::default(),
                });
            } else {
                let (m_part, o_part) = split_options(part);
                let models = if m_part.trim().is_empty() {
                    vec![ModelRequest {
                        name: ".".into(),
                        ..ModelRequest::default()
                    }]
                } else {
                    parse_coefplot_models(m_part)?
                };
                let sg_scope = parse_sg_opts(o_part)?;
                subgraphs.push(CoefSubgraph {
                    models,
                    scope: sg_scope,
                });
            }
        }
    } else {
        let (m, o) = split_options(rest);
        let models = parse_coefplot_models(m)?;
        subgraphs.push(CoefSubgraph {
            models,
            scope: CoefScopeOpts::default(),
        });
        if !o.trim().is_empty() {
            global_opts_chunks.push(o.trim().to_string());
        }
    }
    if subgraphs.is_empty() {
        subgraphs.push(CoefSubgraph {
            models: vec![ModelRequest {
                name: ".".into(),
                ..ModelRequest::default()
            }],
            scope: CoefScopeOpts::default(),
        });
    } else if subgraphs.len() == 1 && subgraphs[0].models.is_empty() {
        subgraphs[0].models.push(ModelRequest {
            name: ".".into(),
            ..ModelRequest::default()
        });
    }

    let opts_owned = global_opts_chunks.join(" ");
    let mut gopts = GraphOptions::default();
    let mut global_scope = CoefScopeOpts::default();
    let mut horizontal = true;
    let mut bycoefs = false;
    let mut nooffsets = false;
    let mut generate_flag = false;
    let mut generate_arg: Option<Option<String>> = None;
    let mut replace_gen = false;
    let mut coeflabels: BTreeMap<String, String> = BTreeMap::new();
    let mut bylabels: Option<Vec<String>> = None;
    let mut unknown_global_opt: Option<String> = None;
    // `p#(options)`: the options of the `#`-th plot, between those of its models and of `||`.
    let mut plot_opts: Vec<(usize, String)> = Vec::new();
    for opt in parse_options(&opts_owned)? {
        // `b` is not short for `b1title` here.
        if opt.name != "b" && gopts.take(&opt, false)? {
            continue;
        }
        if apply_coef_scope_opt(&mut global_scope, &opt, true)? {
            continue;
        }
        let n = opt.name.as_str();
        let rn = opt.raw_name.as_str();
        let arg = opt.arg.as_deref();
        if opt_is(n, "vertical", 4) {
            if arg.is_some() {
                return Err(SessionError::runtime(
                    198,
                    "option vertical takes no argument",
                ));
            }
            horizontal = false;
        } else if opt_is(n, "horizontal", 3) {
            if arg.is_some() {
                return Err(SessionError::runtime(
                    198,
                    "option horizontal takes no argument",
                ));
            }
            horizontal = true;
        } else if opt_is(rn, "bycoefs", 3) {
            if arg.is_some() {
                return Err(SessionError::runtime(
                    198,
                    "option bycoefs takes no argument",
                ));
            }
            bycoefs = true;
        } else if opt_is(n, "nooffsets", 5) {
            if arg.is_some() {
                return Err(SessionError::runtime(
                    198,
                    "option nooffsets takes no argument",
                ));
            }
            nooffsets = true;
        } else if opt_is(rn, "generate", 3) {
            match arg {
                None => {
                    if generate_flag {
                        return Err(SessionError::runtime(198, "option generate repeated"));
                    }
                    generate_flag = true;
                }
                Some(raw) => {
                    if generate_arg.is_some() {
                        return Err(SessionError::runtime(198, "option generate() repeated"));
                    }
                    let trimmed = raw.trim();
                    generate_arg = Some((!trimmed.is_empty()).then(|| trimmed.to_string()));
                }
            }
        } else if rn == "replace" && arg.is_none() {
            replace_gen = true;
        } else if let (Some(k), Some(list)) = (plot_number(rn), arg) {
            if k > 20 {
                return Err(too_many_variables());
            }
            plot_opts.push((k - 1, list.to_string()));
        } else if opt_is(n, "coeflabels", 5) {
            coeflabels = parse_coeflabels(arg.unwrap_or(""))?;
        } else if rn == "bylabels" {
            let Some(raw) = arg else {
                return Err(SessionError::runtime(
                    198,
                    "bylabels() requires parentheses",
                ));
            };
            if bylabels.is_some() {
                return Err(SessionError::runtime(198, "option bylabels() repeated"));
            }
            let (main_lbls, sub_opts) = split_options(raw);
            if !sub_opts.trim().is_empty() {
                return Err(SessionError::runtime(
                    198,
                    format!("option {} not allowed in bylabels()", sub_opts.trim()),
                ));
            }
            let toks = split_quoted_tokens(main_lbls)?;
            let mut parsed = Vec::with_capacity(toks.len());
            for tok in toks {
                parsed.push(unquote_stata_string(&tok)?);
            }
            bylabels = Some(parsed);
        } else if is_coefplot_cosmetic_option(n) {
            gopts.ignored.push(opt.name.clone());
        } else if unknown_global_opt.is_none() {
            unknown_global_opt = Some(opt.raw_name.clone());
        }
    }
    let generate_prefix: Option<String> = generate_arg
        .flatten()
        .or_else(|| generate_flag.then(|| "__".to_string()));
    // Stata `coefplot` checks `generate` duplicate variables (`r(110)`) before forwarding unknown
    // trailing options to `twoway` (`r(198)`). Validate prefix + core var duplicates first when an
    // unknown trailing option is present alongside `generate(...)`.
    if let Some(bad_opt) = unknown_global_opt {
        if let Some(pfx) = generate_prefix.as_deref() {
            let probe = CoefplotSideEffects {
                generate_prefix: Some(pfx.to_string()),
                replace: replace_gen,
                // Check core variable names (`by`, `plot`, ..., `pval`) for `r(198)` / `r(110)`.
                rows: vec![GeneratedCoefRow {
                    by: 1.0,
                    plot: 1.0,
                    at: 1.0,
                    mlbl: String::new(),
                    b: None,
                    v: None,
                    se: None,
                    t: None,
                    df: None,
                    pval: None,
                    cis: Vec::new(),
                    aux: Vec::new(),
                }],
                ..CoefplotSideEffects::default()
            };
            probe.validate_generate(session)?;
        }
        return Err(SessionError::option_not_allowed(&bad_opt));
    }

    enum ResolvedModelSource {
        Estimates(
            ReturnStore,
            Box<Option<crate::estimation::EstimationResult>>,
        ),
        Matrix(CoefMatSlice, StataMatrix),
    }

    struct ResolvedModel {
        subgr_idx: usize,
        plot_idx: usize,
        req: ModelRequest,
        subgr_scope: CoefScopeOpts,
        source: ResolvedModelSource,
    }

    // Expand stored-estimate wildcards and resolve each subgraph's models.
    let subgr_bylabels: Vec<Option<String>> = subgraphs
        .iter()
        .map(|sg| sg.scope.bylabel.clone())
        .collect();
    let mut resolved: Vec<ResolvedModel> = Vec::new();
    let mut subgr_plot_counts: Vec<usize> = vec![0; subgraphs.len()];
    let alloc_plot_idx = |counts: &mut [usize], sg: usize, merge: bool| -> usize {
        if merge && counts[sg] > 0 {
            counts[sg] - 1
        } else {
            let idx = counts[sg];
            counts[sg] += 1;
            idx
        }
    };
    for (subgr_idx, sg) in subgraphs.into_iter().enumerate() {
        let sg_models = if sg.models.is_empty() {
            vec![ModelRequest {
                name: ".".into(),
                ..ModelRequest::default()
            }]
        } else {
            sg.models
        };
        for req in sg_models {
            if let Some(slice_res) = parse_coef_matrix_arg(&req.name) {
                let slice = slice_res?;
                let mat = lookup_coef_matrix(session, &slice.name).ok_or_else(|| {
                    SessionError::runtime(111, format!("matrix {} not found", slice.name))
                })?;
                let plot_idx =
                    alloc_plot_idx(&mut subgr_plot_counts, subgr_idx, req.merge_with_prev);
                resolved.push(ResolvedModel {
                    subgr_idx,
                    plot_idx,
                    req,
                    subgr_scope: sg.scope.clone(),
                    source: ResolvedModelSource::Matrix(slice, mat),
                });
                continue;
            }
            if req.name == "." {
                let store = session.e_returns().clone();
                if store.get_matrix("b").is_none() && session.active_estimation().is_none() {
                    return Err(SessionError::runtime(301, "last estimates not found"));
                }
                let est = session.active_estimation().cloned();
                let plot_idx =
                    alloc_plot_idx(&mut subgr_plot_counts, subgr_idx, req.merge_with_prev);
                resolved.push(ResolvedModel {
                    subgr_idx,
                    plot_idx,
                    req,
                    subgr_scope: sg.scope.clone(),
                    source: ResolvedModelSource::Estimates(store, Box::new(est)),
                });
                continue;
            }
            let names: Vec<String> = if req.name.contains('*') || req.name.contains('?') {
                session
                    .stored_estimate_names()
                    .iter()
                    .filter(|n| crate::commands::wildcard_match(&req.name, n))
                    .cloned()
                    .collect()
            } else {
                vec![req.name.clone()]
            };
            if names.is_empty() {
                return Err(SessionError::runtime(
                    111,
                    format!("estimation result {} not found", req.name),
                ));
            }
            for (ni, name) in names.into_iter().enumerate() {
                let slot = session.stored_estimates().get(&name).ok_or_else(|| {
                    SessionError::runtime(111, format!("estimation result {name} not found"))
                })?;
                let mut r = req.clone();
                r.name = name;
                let plot_idx = alloc_plot_idx(
                    &mut subgr_plot_counts,
                    subgr_idx,
                    req.merge_with_prev && ni == 0,
                );
                resolved.push(ResolvedModel {
                    subgr_idx,
                    plot_idx,
                    req: r,
                    subgr_scope: sg.scope.clone(),
                    source: ResolvedModelSource::Estimates(
                        slot.e_returns.clone(),
                        Box::new(slot.estimation.clone()),
                    ),
                });
            }
        }
    }

    let global_primary_level = global_scope
        .levels
        .as_ref()
        .and_then(|v| v.first().copied())
        .unwrap_or(crate::estimation::result::DEFAULT_CONFIDENCE_LEVEL);

    let mut spec = PlotSpec::new("", PlotKind::Coefplot);
    spec.command = Some(command.to_string());
    spec.orientation = if horizontal {
        Orientation::Horizontal
    } else {
        Orientation::Vertical
    };
    let mut rows: Vec<(Option<String>, String)> = Vec::new();
    let mut model_meta = Vec::new();
    let mut labels = Vec::new();

    struct PendingRow {
        term_pos: usize,
        subgr_idx: usize,
        plot_idx: usize,
        explicit_offset: Option<f64>,
        b: Option<f64>,
        v: Option<f64>,
        se: Option<f64>,
        t: Option<f64>,
        df: Option<f64>,
        pval: Option<f64>,
        cis: Vec<(Option<f64>, Option<f64>)>,
        aux: Vec<Option<f64>>,
    }
    let mut pending_rows: Vec<PendingRow> = Vec::new();
    let mut max_n_ci = 0usize;
    let mut max_n_aux = 0usize;
    let r_n_plots = subgr_plot_counts.iter().copied().max().unwrap_or(0);
    // Plot-wide 3-tier last-wins `cismooth` pre-pass matching live Stata `coefplot`:
    //   1. Plot-level explicit `cismooth` on `plot_idx` across all subgraphs (last wins).
    //   2. Subgraph-level explicit `cismooth` across all subgraphs (last wins, shared fallback).
    //   3. Global `cismooth`.
    // Black-box `coefplot` 1.8: those of plots that are not there are not read, and a second `p1()`
    // may only have options for the look.
    let mut plot_scopes: BTreeMap<usize, CoefScopeOpts> = BTreeMap::new();
    for (k, list) in plot_opts.iter().filter(|(k, _)| *k < r_n_plots) {
        let scope = parse_coef_model_opts(list)?;
        let is_plain = format!("{scope:?}") == format!("{:?}", CoefScopeOpts::default());
        if !plot_scopes.contains_key(k) {
            plot_scopes.insert(*k, scope);
        } else if !is_plain {
            return Err(SessionError::option_not_allowed(&format!("p{}", k + 1)));
        }
    }
    let of_plot = |k| plot_scopes.get(&k);
    let mut plot_explicit_cs: Vec<Option<usize>> = (0..r_n_plots)
        .map(|k| of_plot(k)?.effective_cismooth())
        .collect();
    let mut sg_explicit_cs: Option<usize> = None;
    for item in &resolved {
        if let Some(cs_n) = item.req.scope.effective_cismooth()
            && let Some(slot) = plot_explicit_cs.get_mut(item.plot_idx)
        {
            *slot = Some(cs_n);
        }
        if let Some(cs_n) = item.subgr_scope.effective_cismooth() {
            sg_explicit_cs = Some(cs_n);
        }
    }
    let fallback_cs = sg_explicit_cs.or_else(|| global_scope.effective_cismooth());
    let plot_cismooth: Vec<Option<usize>> = plot_explicit_cs
        .into_iter()
        .map(|p| p.or(fallback_cs))
        .collect();
    // Black-box `coefplot` 1.8: a plot has the same `offset()` in all subgraphs, the last one, and
    // that of a subgraph goes on to the next ones.
    let mut own_offsets: Vec<Option<f64>> = (0..r_n_plots).map(|k| of_plot(k)?.offset).collect();
    let mut outer_offsets = vec![global_scope.offset; r_n_plots];
    let mut carried = None;
    for item in &resolved {
        carried = item.subgr_scope.offset.or(carried);
        let k = item.plot_idx;
        own_offsets[k] = item.req.scope.offset.or(own_offsets[k]);
        outer_offsets[k] = carried.or(outer_offsets[k]);
    }

    for (k, item) in resolved.iter().enumerate() {
        let req = &item.req;
        let inner = [
            Some(&req.scope),
            of_plot(item.plot_idx),
            Some(&item.subgr_scope),
        ];
        let own_label = inner
            .into_iter()
            .flatten()
            .find_map(|scope| scope.label.clone());
        let mut scope = req.scope.clone();
        for outer in [
            of_plot(item.plot_idx),
            Some(&item.subgr_scope),
            Some(&global_scope),
        ] {
            outer.into_iter().for_each(|outer| scope.fill_from(outer));
        }

        let eff_levels: Vec<f64> = (scope.levels.clone())
            .unwrap_or_else(|| vec![crate::estimation::result::DEFAULT_CONFIDENCE_LEVEL]);
        let (with_omitted, with_base, no_ci) = (scope.omitted, scope.baselevels, scope.noci);
        let eform = scope.eform.clone();
        let eff_rescale = scope.rescale.as_deref();
        let eff_transform = scope.transform.as_deref();
        let eff_df = scope.df.as_ref();
        let eff_citype = scope.citype.unwrap_or(CoefCiType::Normal);
        let eff_cismooth = plot_cismooth.get(item.plot_idx).copied().flatten();
        let eff_aux: &[String] = &scope.aux;
        let eff_offset = own_offsets[item.plot_idx].or(outer_offsets[item.plot_idx]);
        let b_opt = scope.b_opt.as_deref();
        let (se_opt, v_opt) = (scope.se_opt.as_deref(), scope.v_opt.as_deref());
        if se_opt.is_some() && v_opt.is_some() {
            return Err(SessionError::runtime(
                198,
                "options se() and v() may not be combined",
            ));
        }
        let ci_opt = scope.ci_opt.as_deref();

        let (stripes, b_vals, se_vals, given_cis, df_vals, aux_vecs, default_label) = match &item
            .source
        {
            ResolvedModelSource::Estimates(store, est) => {
                let (b, v, base_df_r) = estimation_matrices(store, est.as_ref().as_ref())
                    .ok_or_else(|| {
                        SessionError::runtime(
                            301,
                            format!("estimation result {} has no e(b)", req.name),
                        )
                    })?;
                let (stripes, b_vals) = match b_opt {
                    None => {
                        let vals = (0..b.cols).map(|j| cell_value(&b, 0, j)).collect();
                        (b.col_stripes, vals)
                    }
                    Some(spec) => {
                        let slice = parse_coef_matrix_slice(strip_one_stata_quote(spec))
                            .filter(|slice| is_valid_stata_varname(&slice.name))
                            .ok_or_else(|| {
                                SessionError::runtime(198, format!("b({spec}) invalid"))
                            })?;
                        let row = parse_coef_slice_index(&slice.selector)?;
                        match store.get_matrix(&slice.name) {
                            // A model without coefficients (black-box coefplot).
                            None => (Vec::new(), Vec::new()),
                            Some(m) => extract_matrix_vector(m, slice.axis, &row.to_string())
                                .ok_or_else(|| {
                                    SessionError::runtime(503, "conformability error")
                                })?,
                        }
                    }
                };
                let n = b_vals.len();
                // A vector of `e()`, matched to the coefficients by position (missing
                // when there is no such matrix or it has another length).
                let e_vector = |spec: &str| -> Result<Vec<Option<f64>>, SessionError> {
                    let clean = strip_one_stata_quote(spec);
                    if !clean.contains(['[', ']'])
                        && !clean.is_empty()
                        && !is_valid_stata_varname(clean)
                    {
                        return Err(SessionError::runtime(
                            198,
                            format!("invalid matrix name {spec}"),
                        ));
                    }
                    Ok(lookup_positional_matrix_vec(
                        |name| store.get_matrix(name).cloned(),
                        n,
                        clean,
                    )?
                    .unwrap_or_else(|| vec![None; n]))
                };
                let se_vals = if let Some(spec) = se_opt {
                    e_vector(spec)?
                } else {
                    let v = match v_opt.map(strip_one_stata_quote) {
                        Some(spec) if spec.contains('[') => {
                            return Err(SessionError::runtime(
                                3300,
                                format!("v({spec}): a square matrix is required"),
                            ));
                        }
                        Some(name) => store.get_matrix(name).cloned(),
                        None => v,
                    };
                    (0..n)
                        .map(|j| {
                            v.as_ref()
                                .filter(|m| m.rows == n && m.cols == n)
                                .and_then(|m| cell_value(m, j, j))
                                .filter(|var| var.is_finite() && *var >= 0.0)
                                .map(f64::sqrt)
                        })
                        .collect()
                };
                let given_cis = ci_opt.map(|raw| parse_coef_ci(raw, e_vector)).transpose()?;
                let df_vals = match eff_df {
                    None | Some(CoefDfSpec::Default) => vec![base_df_r; n],
                    Some(CoefDfSpec::Missing) => vec![None; n],
                    Some(CoefDfSpec::Const(val)) => vec![Some(*val); n],
                    Some(CoefDfSpec::MatrixOrE(name)) => lookup_positional_matrix_vec(
                        |mat_name| store.get_matrix(mat_name).cloned(),
                        n,
                        name,
                    )?
                    .unwrap_or_else(|| vec![None; n]),
                };
                let aux_vecs = eff_aux
                    .iter()
                    .map(|spec| e_vector(spec))
                    .collect::<Result<Vec<_>, _>>()?;
                let def_lab = if req.name == "." {
                    store
                        .get_macro("cmd")
                        .filter(|c| !c.is_empty())
                        .unwrap_or("Active estimates")
                        .to_string()
                } else {
                    req.name.clone()
                };
                (
                    stripes, b_vals, se_vals, given_cis, df_vals, aux_vecs, def_lab,
                )
            }
            ResolvedModelSource::Matrix(slice, mat) => {
                let b_sel = b_opt.unwrap_or(&slice.selector);
                if let Ok(idx) = b_sel.trim().parse::<usize>() {
                    let axis_len = match slice.axis {
                        CoefMatAxis::Row => mat.rows,
                        CoefMatAxis::Col => mat.cols,
                    };
                    if idx == 0 {
                        return Err(SessionError::runtime(
                            3301,
                            format!("invalid matrix {} index `{b_sel}`", slice.name),
                        ));
                    }
                    if idx > axis_len {
                        return Err(SessionError::runtime(503, "conformability error"));
                    }
                }
                let (stripes, b_vals) =
                    extract_matrix_vector(mat, slice.axis, b_sel).ok_or_else(|| {
                        SessionError::runtime(
                            111,
                            format!("matrix {} selector `{b_sel}` not found", slice.name),
                        )
                    })?;
                let n = b_vals.len();
                let se_vals = if let Some(se_spec) = se_opt {
                    resolve_aux_vector(session, mat, slice.axis, se_spec)
                        .unwrap_or_else(|| vec![None; n])
                } else if let Some(v_spec) = v_opt {
                    resolve_aux_vector(session, mat, slice.axis, v_spec)
                        .map(|vs| {
                            vs.into_iter()
                                .map(|v| v.filter(|x| x.is_finite() && *x >= 0.0).map(f64::sqrt))
                                .collect()
                        })
                        .unwrap_or_else(|| vec![None; n])
                } else {
                    vec![None; n]
                };
                let given_cis = ci_opt
                    .map(|raw| {
                        parse_coef_ci(raw, |spec| {
                            Ok(resolve_aux_vector(session, mat, slice.axis, spec)
                                .unwrap_or_else(|| vec![None; n]))
                        })
                    })
                    .transpose()?;
                let df_vals = match eff_df {
                    None | Some(CoefDfSpec::Default) | Some(CoefDfSpec::Missing) => {
                        vec![None; n]
                    }
                    Some(CoefDfSpec::Const(val)) => vec![Some(*val); n],
                    Some(CoefDfSpec::MatrixOrE(name)) => lookup_positional_matrix_vec(
                        |mat_name| lookup_coef_matrix(session, mat_name),
                        n,
                        name,
                    )?
                    .unwrap_or_else(|| vec![None; n]),
                };
                let mut aux_vecs: Vec<Vec<Option<f64>>> = Vec::with_capacity(eff_aux.len());
                for spec in eff_aux {
                    let clean = strip_one_stata_quote(spec);
                    let v = if !clean.contains('[') && !clean.contains(']') {
                        // In Matrix mode, `aux(#)` / `aux("#")` selects a row/col of `base_mat`
                        // strictly when `#` is a positive integer; non-positive / fractional
                        // numbers error with `r(198)`, OOB indices error with `r(503)`, and
                        // all identifier names (`aux(D)`, `aux("D")`, `aux(se)`) resolve
                        // exclusively as external matrices (never `base_mat` stripes).
                        if let Some(fv) = clean.parse::<f64>().ok().filter(|v| v.is_finite()) {
                            if fv < 1.0 || fv.fract() != 0.0 || fv > usize::MAX as f64 {
                                return Err(SessionError::runtime(
                                    198,
                                    format!("invalid aux({spec}) index"),
                                ));
                            }
                            let idx = fv as usize;
                            let axis_len = match slice.axis {
                                CoefMatAxis::Row => mat.rows,
                                CoefMatAxis::Col => mat.cols,
                            };
                            if idx > axis_len {
                                return Err(SessionError::runtime(503, "conformability error"));
                            }
                            extract_matrix_vector(mat, slice.axis, &idx.to_string())
                                .map(|(_, vals)| vals)
                                .unwrap_or_else(|| vec![None; n])
                        } else {
                            lookup_positional_matrix_vec(
                                |mat_name| lookup_coef_matrix(session, mat_name),
                                n,
                                clean,
                            )?
                            .unwrap_or_else(|| vec![None; n])
                        }
                    } else {
                        lookup_positional_matrix_vec(
                            |mat_name| lookup_coef_matrix(session, mat_name),
                            n,
                            clean,
                        )?
                        .unwrap_or_else(|| vec![None; n])
                    };
                    aux_vecs.push(v);
                }
                (
                    stripes,
                    b_vals,
                    se_vals,
                    given_cis,
                    df_vals,
                    aux_vecs,
                    slice.name.clone(),
                )
            }
        };

        // Build active CI level sequence: `cismooth` levels FIRST, then explicit/default levels
        // (unless `noci` suppresses default levels). When `cismooth` is active without explicit
        // `levels(...)` and `!no_ci`, only `cismooth` levels are produced (matching Stata `coefplot`).
        let explicit_levels_set = scope.levels.is_some();
        let explicit = explicit_levels_set || given_cis.is_some();
        let listed =
            given_cis.unwrap_or_else(|| eff_levels.iter().copied().map(CoefCi::Level).collect());
        let primary_level = match listed.first() {
            Some(CoefCi::Level(level)) => *level,
            _ => eff_levels[0],
        };
        let mut active_cis: Vec<CoefCi> = Vec::new();
        if let Some(cs_n) = eff_cismooth {
            active_cis.extend(cismooth_levels(cs_n).into_iter().map(CoefCi::Level));
            if explicit {
                active_cis.extend(listed);
            }
        } else if !no_ci {
            active_cis.extend(listed);
        }

        // Model-level summary df/crit for `spec.metadata["models"]` compatibility.
        let summary_df = df_vals.first().copied().flatten();
        let summary_crit = coef_crit_value(primary_level, summary_df)?;

        let eqs: Vec<&str> = stripes
            .iter()
            .map(|(e, _)| e.as_str())
            .filter(|e| !e.is_empty())
            .fold(Vec::new(), |mut acc, e| {
                if !acc.contains(&e) {
                    acc.push(e);
                }
                acc
            });
        let multi_eq = eqs.len() >= 2;
        let mut entries = Vec::new();
        for (j, (eq, term)) in stripes.iter().enumerate() {
            let Some(raw_estimate) = b_vals.get(j).copied().flatten() else {
                continue;
            };
            // Black-box `coefplot` 1.8: first these terms go, whatever `keep()` names, then the
            // others lose their marks.
            let (is_base, is_omitted) = term_flags(term);
            if is_base && !with_base || is_omitted && !with_omitted {
                continue;
            }
            let term = &unmarked_term(term);
            let (keeps, drops) = (&scope.keep, &scope.drop);
            if !keeps.is_empty() && !keeps.iter().any(|p| coef_pattern_matches(p, eq, term)) {
                continue;
            }
            if drops.iter().any(|p| coef_pattern_matches(p, eq, term)) {
                continue;
            }
            let raw_se = se_vals.get(j).copied().flatten();
            let raw_v = raw_se.map(|s| s * s);
            let term_df = df_vals.get(j).copied().flatten();
            let raw_t = raw_se
                .filter(|s| *s > 0.0)
                .map(|s| raw_estimate / s)
                .filter(|t| t.is_finite());
            let raw_pval = raw_t.and_then(|t| coef_p_value(t.abs(), term_df));

            // 1. The raw CIs: computed at a level, or given.
            let mut cis: Vec<(Option<f64>, Option<f64>)> = Vec::with_capacity(active_cis.len());
            for ci in &active_cis {
                cis.push(match ci {
                    CoefCi::Level(level) => match (raw_se, coef_crit_value(*level, term_df)?) {
                        (Some(se), Some(crit)) => {
                            compute_coef_ci(raw_estimate, se, crit, eff_citype)
                        }
                        _ => (None, None),
                    },
                    CoefCi::Limits(lower, upper) => (
                        lower.get(j).copied().flatten(),
                        upper.get(j).copied().flatten(),
                    ),
                });
            }

            // 2. Pipeline order verified against live StataNow/SE 19.5:
            //    `citype` (above) -> `eform` -> `rescale` -> `transform`.
            let mut cur_b: Option<f64> = Some(raw_estimate);
            let mut plot_se = raw_se;
            if eform.as_ref().is_some_and(|p| {
                p.is_empty() || p.iter().any(|pat| coef_pattern_matches(pat, eq, term))
            }) {
                // `CoefEntry.se` retains Stata's delta-method `exp(b) * se` for plotted spec
                // compatibility; `generate` stores untransformed `raw_se` / `raw_v`.
                if let Some(b_val) = cur_b {
                    let point = b_val.exp();
                    plot_se = plot_se.map(|se| point * se);
                    cur_b = point.is_finite().then_some(point);
                }
                for (lo, hi) in &mut cis {
                    *lo = lo.map(f64::exp).filter(|x| x.is_finite());
                    *hi = hi.map(f64::exp).filter(|x| x.is_finite());
                }
            }

            if let Some(rules) = eff_rescale
                && let Some(rule) = rules.iter().find(|r| {
                    r.patterns
                        .iter()
                        .any(|pat| coef_pattern_matches(pat, eq, term))
                })
            {
                let f = rule.factor;
                cur_b = cur_b.map(|v| v * f).filter(|x| x.is_finite());
                for (lo, hi) in &mut cis {
                    *lo = lo.map(|v| v * f).filter(|x| x.is_finite());
                    *hi = hi.map(|v| v * f).filter(|x| x.is_finite());
                }
            }

            if let Some(rules) = eff_transform
                && let Some(rule) = rules.iter().find(|r| {
                    r.patterns
                        .iter()
                        .any(|pat| coef_pattern_matches(pat, eq, term))
                })
            {
                cur_b = match cur_b {
                    Some(v) => eval_coef_transform(session, &rule.expr, v)?,
                    None => None,
                };
                for (lo, hi) in &mut cis {
                    *lo = match *lo {
                        Some(v) => eval_coef_transform(session, &rule.expr, v)?,
                        None => None,
                    };
                    *hi = match *hi {
                        Some(v) => eval_coef_transform(session, &rule.expr, v)?,
                        None => None,
                    };
                }
            }

            let (aseq_override, swap) = (scope.asequation.as_deref(), scope.swapnames);
            let raw_eq = match aseq_override {
                Some("") => Some(default_label.clone()),
                Some(custom) => Some(custom.to_string()),
                None => (multi_eq && !eq.is_empty()).then(|| eq.clone()),
            };
            let (equation, plot_term) = if swap {
                let new_term = raw_eq.clone().unwrap_or_else(|| default_label.clone());
                (Some(term.clone()), new_term)
            } else {
                (raw_eq, term.clone())
            };
            let key = (equation.clone(), plot_term.clone());
            let term_pos = if let Some(pos) = rows.iter().position(|r| r == &key) {
                pos
            } else {
                rows.push(key);
                rows.len() - 1
            };

            let term_aux: Vec<Option<f64>> = aux_vecs
                .iter()
                .map(|v| v.get(j).copied().flatten())
                .collect();
            max_n_ci = max_n_ci.max(cis.len());
            max_n_aux = max_n_aux.max(term_aux.len());

            if let Some(est_val) = cur_b {
                let (ci_low, ci_high) = cis.first().copied().unwrap_or((None, None));
                entries.push(CoefEntry {
                    equation,
                    term: plot_term,
                    estimate: est_val,
                    se: plot_se,
                    ci_low,
                    ci_high,
                });
            }
            pending_rows.push(PendingRow {
                term_pos,
                subgr_idx: item.subgr_idx,
                plot_idx: item.plot_idx,
                explicit_offset: eff_offset,
                b: cur_b,
                v: raw_v,
                se: raw_se,
                t: raw_t,
                df: term_df,
                pval: raw_pval,
                cis,
                aux: term_aux,
            });
        }
        let label = own_label.unwrap_or(default_label);
        labels.push(label);
        model_meta.push(json!({
            "model": req.name,
            "df_r": summary_df,
            "critical_value": summary_crit,
            "distribution": if summary_df.is_some() { "t" } else { "normal" },
            "level": primary_level,
            "levels": eff_levels,
            "eform": eform,
            "citype": eff_citype.as_str(),
        }));
        let mut style = LayerStyle::default();
        if k >= SERIES_PALETTE.len() {
            style.marker = Some("hollow".into());
            style.line_pattern = Some("dash".into());
        }
        spec.layers.push(PlotLayer::Coefplot {
            model: req.name.clone(),
            horizontal,
            level: primary_level,
            entries,
            label: None,
            panel: None,
            style,
            palette_slot: Some((k % SERIES_PALETTE.len()) as u8),
        });
    }

    // Within each equation group, place `_cons` after non-constant terms (matching Stata
    // `coefplot` multi-model term merging, e.g. `m1(x,z,_cons)` + `m2(x,w,_cons)` -> `x,z,w,_cons`).
    let mut eq_order: Vec<Option<String>> = Vec::new();
    for (eq, _) in &rows {
        if !eq_order.contains(eq) {
            eq_order.push(eq.clone());
        }
    }
    let mut row_perm: Vec<usize> = (0..rows.len()).collect();
    row_perm.sort_by_key(|&idx| {
        let (eq, term) = &rows[idx];
        let eq_rank = eq_order.iter().position(|e| e == eq).unwrap_or(0);
        let is_cons = usize::from(term == "_cons");
        (eq_rank, is_cons, idx)
    });
    let mut inv_perm = vec![0usize; rows.len()];
    for (new_pos, &old_pos) in row_perm.iter().enumerate() {
        inv_perm[old_pos] = new_pos;
    }
    rows = row_perm.iter().map(|&i| rows[i].clone()).collect();
    for pr in &mut pending_rows {
        pr.term_pos = inv_perm[pr.term_pos];
    }

    // Track overlap across subgraphs: Stata enables automatic dodging graph-wide whenever ANY
    // `(subgraph, coefficient)` cell contains 2+ plotted rows (including `\`-merged duplicate
    // terms), using the global plot count `r_n_plots` across every subgraph.
    let mut cell_counts: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for r in &pending_rows {
        *cell_counts.entry((r.subgr_idx, r.term_pos)).or_insert(0) += 1;
    }
    let graph_has_overlap = cell_counts.values().any(|&c| c >= 2);

    // Order generated rows matching Stata `coefplot`:
    // - normal mode: `(term_pos, subgr_idx, plot_idx)`
    // - `bycoefs` mode: `(subgr_idx, term_pos, plot_idx)`
    if bycoefs {
        pending_rows.sort_by_key(|r| (r.subgr_idx, r.term_pos, r.plot_idx));
    } else {
        pending_rows.sort_by_key(|r| (r.term_pos, r.subgr_idx, r.plot_idx));
    }
    // Black-box `coefplot` 1.8: with `offset()` on one plot the others stay in the middle, also if
    // that plot has no rows.
    let nooffsets = nooffsets
        || own_offsets
            .iter()
            .chain(&outer_offsets)
            .any(Option::is_some);
    let gen_rows: Vec<GeneratedCoefRow> = pending_rows
        .into_iter()
        .map(|r| {
            let plot_val = (r.plot_idx + 1) as f64;
            let (by_val, base_pos) = if bycoefs {
                ((r.term_pos + 1) as f64, (r.subgr_idx + 1) as f64)
            } else {
                ((r.subgr_idx + 1) as f64, (r.term_pos + 1) as f64)
            };
            let at = if let Some(off) = r.explicit_offset {
                base_pos + if horizontal { -off } else { off }
            } else if nooffsets || r_n_plots <= 1 || !graph_has_overlap {
                base_pos
            } else {
                base_pos + (plot_val - (r_n_plots as f64 + 1.0) / 2.0) / (r_n_plots as f64 + 1.0)
            };
            GeneratedCoefRow {
                by: by_val,
                plot: plot_val,
                at,
                mlbl: String::new(),
                b: r.b,
                v: r.v,
                se: r.se,
                t: r.t,
                df: r.df,
                pval: r.pval,
                cis: r.cis,
                aux: r.aux,
            }
        })
        .collect();

    let (legend, legend_order) = resolve_legend(&gopts.legend, &labels);
    for (layer, label) in spec.layers.iter_mut().zip(&legend.labels) {
        if let PlotLayer::Coefplot { label: l, .. } = layer {
            *l = Some(label.clone());
        }
    }
    apply_graph_options(session, &mut spec, &gopts, None, None)?;
    spec.legend = legend;
    let row_meta: Vec<serde_json::Value> = coef_rows(&rows, horizontal)
        .iter()
        .map(|r| match r {
            CoefRow::Header(eq) => json!({"kind": "header", "equation": eq}),
            CoefRow::Term(eq, term) => json!({
                "kind": "term",
                "equation": eq,
                "term": term,
                "label": coef_term_label(&coeflabels, eq.as_deref(), term, horizontal),
            }),
        })
        .collect();
    spec.metadata.insert("rows".into(), json!(row_meta));
    spec.metadata.insert("models".into(), json!(model_meta));
    spec.metadata
        .insert("legend_order".into(), json!(legend_order));
    spec.metadata
        .insert("level".into(), json!(global_primary_level));
    if let Some(patterns) = &global_scope.eform {
        spec.metadata.insert("eform".into(), json!(patterns));
    }
    if bycoefs {
        spec.metadata.insert("bycoefs".into(), json!(true));
    }
    if !coeflabels.is_empty() {
        spec.metadata
            .insert("coeflabels".into(), json!(coeflabels.clone()));
    }

    let r_n_subgr = if bycoefs {
        rows.len()
    } else {
        subgr_plot_counts.len()
    };
    // First raw model spec name per original subgraph (fallback for `bycoefs` `r(labels)`,
    // ignoring model-level `label(...)`).
    let mut subgr_raw_first_names: Vec<Option<String>> = vec![None; subgr_plot_counts.len()];
    // First model label per distinct plot slot `0..r_n_plots` (used by `r(legend)`).
    let mut plot_slot_labels: Vec<Option<String>> = vec![None; r_n_plots];
    for (item, lbl) in resolved.iter().zip(&labels) {
        if let Some(slot) = subgr_raw_first_names.get_mut(item.subgr_idx)
            && slot.is_none()
        {
            let raw_name = match &item.source {
                ResolvedModelSource::Matrix(slice, _) => slice.name.clone(),
                ResolvedModelSource::Estimates(..) => item.req.name.clone(),
            };
            *slot = Some(raw_name);
        }
        if let Some(slot) = plot_slot_labels.get_mut(item.plot_idx)
            && slot.is_none()
        {
            *slot = Some(lbl.clone());
        }
    }
    let bylabels_vec = bylabels.as_deref().unwrap_or(&[]);
    let r_labels = if bycoefs {
        (0..subgr_plot_counts.len())
            .map(|i| {
                let lbl = bylabels_vec
                    .get(i)
                    .map(String::as_str)
                    .or_else(|| subgr_bylabels.get(i).and_then(|o| o.as_deref()))
                    .or(global_scope.bylabel.as_deref())
                    .or_else(|| subgr_raw_first_names.get(i).and_then(|o| o.as_deref()))
                    .unwrap_or("");
                format!("{} `\"{lbl}\"'", i + 1)
            })
            .collect::<Vec<_>>()
            .join(" ")
    } else {
        rows.iter()
            .enumerate()
            .map(|(i, (eq, term))| {
                let lbl = coef_term_label(&coeflabels, eq.as_deref(), term, horizontal);
                format!("{} `\"{lbl}\"'", i + 1)
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut plot_n_ci: Vec<usize> = vec![0; r_n_plots];
    let mut plot_has_rows: Vec<bool> = vec![false; r_n_plots];
    for r in &gen_rows {
        let pidx = (r.plot as usize).saturating_sub(1);
        if let Some(slot) = plot_n_ci.get_mut(pidx) {
            *slot = (*slot).max(r.cis.len());
        }
        if let Some(has) = plot_has_rows.get_mut(pidx) {
            *has = true;
        }
    }
    if !gen_rows.is_empty()
        && (0..r_n_plots).any(|i| plot_cismooth[i].is_some() && !plot_has_rows[i])
    {
        return Err(SessionError::runtime(102, "too few variables specified"));
    }
    let r_legend = {
        let mut parts = Vec::new();
        let mut order_idx = Vec::new();
        let mut cum = 0usize;
        for (i, l) in plot_slot_labels.iter().enumerate() {
            let fallback_num = (i + 1).to_string();
            let lbl = if plot_has_rows.get(i).copied().unwrap_or(false) {
                l.as_deref().unwrap_or(fallback_num.as_str())
            } else {
                fallback_num.as_str()
            };
            cum += plot_n_ci.get(i).copied().unwrap_or(0) + 1;
            parts.push(format!("label({cum} `\"{lbl}\"')"));
            order_idx.push(cum.to_string());
        }
        parts.push("all".to_string());
        parts.push(format!("order({})", order_idx.join(" ")));
        if r_n_plots <= 1 && r_n_subgr <= 1 {
            parts.push("off".to_string());
        }
        parts.join(" ")
    };
    let effects = CoefplotSideEffects {
        generate_prefix,
        replace: replace_gen,
        rows: gen_rows,
        n_plots: r_n_plots,
        n_subgr: r_n_subgr,
        n_ci: max_n_ci,
        n_aux: max_n_aux,
        r_legend,
        r_labels,
        r_graph: format!("twoway ({command})"),
    };
    Ok((spec, gopts.target(), effects))
}

/// A row (horizontal) or column (vertical) of the `coefplot` category axis.
#[derive(Debug, Clone, PartialEq)]
enum CoefRow {
    Header(String),
    Term(Option<String>, String),
}

fn coef_rows(terms: &[(Option<String>, String)], horizontal: bool) -> Vec<CoefRow> {
    let mut out = Vec::new();
    let mut current: Option<&Option<String>> = None;
    for (eq, term) in terms {
        if horizontal
            && let Some(e) = eq
            && current != Some(eq)
        {
            out.push(CoefRow::Header(e.clone()));
        }
        current = Some(eq);
        out.push(CoefRow::Term(eq.clone(), term.clone()));
    }
    out
}

fn coef_term_label(
    labels: &BTreeMap<String, String>,
    eq: Option<&str>,
    term: &str,
    horizontal: bool,
) -> String {
    let base = labels
        .get(term)
        .cloned()
        .unwrap_or_else(|| term.to_string());
    match eq {
        Some(e) if !horizontal => format!("{e}:{base}"),
        _ => base,
    }
}

// =============================================================================================
// Axes: tick chooser and labels (visual spec 4.4)
// =============================================================================================

#[derive(Debug, Clone, Copy, PartialEq)]
struct TickSet {
    m: i64,
    p: i32,
    first: i64,
    last: i64,
}

impl TickSet {
    fn step(&self) -> f64 {
        self.m as f64 * 10f64.powi(self.p)
    }

    fn value(&self, i: i64) -> f64 {
        let units = (i * self.m) as f64;
        if self.p >= 0 {
            units * 10f64.powi(self.p)
        } else {
            units / 10f64.powi(-self.p)
        }
    }

    fn values(&self) -> Vec<f64> {
        (self.first..=self.last).map(|i| self.value(i)).collect()
    }

    fn decimals(&self) -> usize {
        usize::try_from(-self.p).unwrap_or(0)
    }
}

fn tick_set_for(lo: f64, hi: f64, m: i64, p: i32) -> Option<TickSet> {
    let step = m as f64 * 10f64.powi(p);
    if step.is_nan() || step <= 0.0 {
        return None;
    }
    let first = (lo / step - 1e-9).ceil();
    let last = (hi / step + 1e-9).floor();
    if !first.is_finite() || !last.is_finite() || last - first + 1.0 < 2.0 {
        return None;
    }
    Some(TickSet {
        m,
        p,
        first: first as i64,
        last: last as i64,
    })
}

fn choose_ticks(lo: f64, hi: f64, target: usize) -> Option<TickSet> {
    let span = hi - lo;
    if span.is_nan() || span <= 0.0 || !span.is_finite() {
        return None;
    }
    let p0 = (span / target as f64).log10().floor() as i32;
    let mut best: Option<(usize, TickSet)> = None;
    for p in [p0 - 1, p0, p0 + 1] {
        for m in [1, 2, 5] {
            let Some(ts) = tick_set_for(lo, hi, m, p) else {
                continue;
            };
            let n = usize::try_from(ts.last - ts.first + 1).unwrap_or(0);
            let score = n.abs_diff(target);
            let better = match &best {
                None => true,
                Some((s, b)) => score < *s || (score == *s && ts.step() > b.step()),
            };
            if better {
                best = Some((score, ts));
            }
        }
    }
    best.map(|(_, ts)| ts)
}

fn next_step(m: i64, p: i32) -> (i64, i32) {
    match m {
        1 => (2, p),
        2 => (5, p),
        _ => (1, p + 1),
    }
}

/// Format a tick value with `decimals` decimals, thousands grouping, and U+2212 minus.
fn format_tick(v: f64, decimals: usize, group: bool) -> String {
    let text = format!("{:.*}", decimals, v.abs());
    let is_zero = text.chars().all(|c| c == '0' || c == '.');
    let text = if group {
        let (int, frac) = match text.split_once('.') {
            Some((i, f)) => (i.to_string(), Some(f.to_string())),
            None => (text.clone(), None),
        };
        let mut grouped = String::new();
        for (i, c) in int.chars().enumerate() {
            if i > 0 && (int.len() - i) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(c);
        }
        match frac {
            Some(f) => format!("{grouped}.{f}"),
            None => grouped,
        }
    } else {
        text
    };
    if v < 0.0 && !is_zero {
        format!("{MINUS}{text}")
    } else {
        text
    }
}

/// Compact text of a number (`3`, `2.5`, `1e+20`).
fn fmt_plain(v: f64) -> String {
    if v.fract() == 0.0 && v.abs() < 1e15 {
        format!("{v:.0}")
    } else {
        let s = format!("{v}");
        s.trim_end_matches('0').trim_end_matches('.').to_string()
    }
}

/// A numeric axis resolved from a data domain.
#[derive(Debug, Clone)]
struct NumAxis {
    lo: f64,
    hi: f64,
    ticks: Vec<(f64, String)>,
    scale: Scale,
}

/// The `log`, `reverse` and `off` that a `yscale()` turns on or off.
#[derive(Debug, Default, Clone, Copy, Serialize, Deserialize)]
struct Switches {
    log: Option<bool>,
    reverse: Option<bool>,
    off: Option<bool>,
}

impl Switches {
    /// These switches, and those of `old` that they leave alone.
    fn or(self, old: Self) -> Self {
        Self {
            log: self.log.or(old.log),
            reverse: self.reverse.or(old.reverse),
            off: self.off.or(old.off),
        }
    }

    fn of(spec: &PlotSpec, axis: u8) -> Self {
        let given = spec.metadata.get(&format!("scale_{axis}")).cloned();
        let given = given.and_then(|scale| serde_json::from_value(scale).ok());
        given.unwrap_or_default()
    }

    /// Turn these on or off for `axis`.
    fn put(self, spec: &mut PlotSpec, axis: u8) {
        let scale = self.or(Self::of(spec, axis));
        spec.metadata.insert(format!("scale_{axis}"), json!(scale));
    }
}

/// The scale of an axis.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
struct Scale {
    is_log: bool,
    is_reversed: bool,
    is_off: bool,
}

impl Scale {
    /// The scale of `axis`. Black-box Stata 19.5: `by()` ignores `yscale(off)`.
    fn of(spec: &PlotSpec, axis: u8) -> Self {
        let Switches { log, reverse, off } = Switches::of(spec, axis);
        let may_be_off = spec.panels.is_empty() || matrix::is_matrix(spec);
        Self {
            is_log: log == Some(true),
            is_reversed: reverse == Some(true),
            is_off: off == Some(true) && may_be_off,
        }
    }

    /// Whether `value` has a place on the axis. Stata 19.5 draws the label and the line of a 0 on a
    /// log scale at the place of the 1 or outside of the plot; here they are left out.
    fn has(self, value: f64) -> bool {
        !self.is_log || value > 0.0
    }

    /// The place of `value` in units of the axis. Black-box Stata 19.5: on a log scale all numbers
    /// up to 0 are where the smallest positive number is.
    fn place(self, value: f64) -> f64 {
        match self.is_log {
            true => value.max(f64::from_bits(1)).ln(),
            false => value,
        }
    }
}

impl NumAxis {
    /// Where `value` is between the left or lower (0) and the other (1) end of the plot.
    fn share(&self, value: f64) -> f64 {
        let Self { lo, hi, scale, .. } = *self;
        let (start, end) = (scale.place(lo), scale.place(hi));
        let share = match scale.is_log {
            // Bars start at the end of an axis without numbers up to 0.
            true if value <= 0.0 && lo > 0.0 => 0.0,
            true if start == end => 0.5,
            _ => (scale.place(value) - start) / (end - start),
        };
        if scale.is_reversed {
            1.0 - share
        } else {
            share
        }
    }

    /// Whether a line at `value` is drawn.
    fn has(&self, value: f64) -> bool {
        value >= self.lo && value <= self.hi && self.scale.has(value)
    }

    fn spec(&self) -> AxisSpec {
        AxisSpec {
            domain: [self.lo, self.hi],
            ticks: self
                .ticks
                .iter()
                .map(|(v, l)| AxisTick {
                    value: *v,
                    label: l.clone(),
                })
                .collect(),
        }
    }
}

/// The ends of an axis for data from `lo` to `hi`. A single number has room on both sides, which on a
/// log scale does not reach 0.
fn tight_domain(lo: f64, hi: f64, scale: Scale) -> (f64, f64) {
    if !lo.is_finite() || !hi.is_finite() {
        (0.0, 1.0)
    } else if lo == hi && (!scale.is_log || lo > 1.0) {
        (lo - 0.5, hi + 0.5)
    } else if lo == hi && lo > 0.0 {
        (lo * 0.5, lo * 1.5)
    } else {
        (lo, hi)
    }
}

fn num_axis_from(lo: f64, hi: f64, ts: Option<TickSet>, date_format: Option<&str>) -> NumAxis {
    let Some(ts) = ts else {
        return NumAxis {
            lo,
            hi,
            ticks: Vec::new(),
            scale: Scale::default(),
        };
    };
    let values = ts.values();
    let decimals = ts.decimals();
    let group = values.iter().any(|v| v.abs() >= 10_000.0);
    let ticks: Vec<(f64, String)> = values
        .iter()
        .map(|&v| {
            let label = date_format
                .and_then(|f| crate::runtime::expr_ext::format_display(StataNum::Finite(v), f))
                .map(|s| s.trim().to_string())
                .unwrap_or_else(|| format_tick(v, decimals, group));
            (if v == 0.0 { 0.0 } else { v }, label)
        })
        .collect();
    // The 1e-9 tolerance of the chooser may place an end tick a hair outside the data extent.
    let lo = ticks.first().map_or(lo, |t| lo.min(t.0));
    let hi = ticks.last().map_or(hi, |t| hi.max(t.0));
    NumAxis {
        lo,
        hi,
        ticks,
        scale: Scale::default(),
    }
}

// =============================================================================================
// Text measurement (visual spec 3.4, Appendix C)
// =============================================================================================

fn advance(c: char) -> f64 {
    let cp = c as u32;
    f64::from(match cp {
        32..=126 => ADV_ASCII[(cp - 32) as usize],
        0x2212 | 0xD7 | 0xB1 => 584,
        0x2013 => 556,
        0x2014 | 0x2026 => 1000,
        0xB0 => 400,
        0xC0..=0xFF => 611,
        _ if cp < 0x2E80 => 556,
        _ => 1000,
    })
}

/// Reserved width of `s` at `px` (never used for alignment).
fn text_width(s: &str, px: f64, bold: bool) -> f64 {
    let units: f64 = s.chars().map(advance).sum();
    (units / 1000.0 * px * if bold { 1.08 } else { 1.0 } * 1.04).ceil()
}

/// `text` in lines of at most the width `most` in the letters of notes. A word may be wider.
fn wrap_text(text: &str, most: f64) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let line = lines.last_mut().expect("there is a line");
        let longer = format!("{line} {word}");
        if line.is_empty() {
            *line = word.to_string();
        } else if text_width(&longer, LEGEND_PX, false) <= most {
            *line = longer;
        } else {
            lines.push(word.to_string());
        }
    }
    lines
}

/// Truncate `s` to at most `max_chars` characters, ending in U+2026 when shortened.
fn truncate_chars(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max_chars.saturating_sub(1)).collect();
        out.push('\u{2026}');
        out
    }
}

/// Truncate `s` so its width at `px` stays within `max_w`, ending in U+2026 when shortened.
fn truncate_width(s: &str, px: f64, bold: bool, max_w: f64) -> String {
    if text_width(s, px, bold) <= max_w {
        return s.to_string();
    }
    let chars: Vec<char> = s.chars().collect();
    for n in (0..chars.len()).rev() {
        let mut candidate: String = chars[..n].iter().collect();
        candidate.push('\u{2026}');
        if text_width(&candidate, px, bold) <= max_w {
            return candidate;
        }
    }
    "\u{2026}".to_string()
}

// =============================================================================================
// Layout (visual spec 4)
// =============================================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Cartesian,
    CoefHorizontal,
    CoefVertical,
}

/// Legend key shape (visual spec 5.10).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum KeyShape {
    Marker,
    Line,
    Connected,
    Bar,
    Area,
    /// A confidence ribbon (`rarea`, the `lfitci` band): the wash without a top line.
    Ribbon,
    Rcap,
    Coef,
    /// Hidden markers.
    Nothing,
}

impl KeyShape {
    const fn width(self) -> f64 {
        match self {
            Self::Marker | Self::Bar | Self::Nothing => 10.0,
            Self::Area | Self::Ribbon => 12.0,
            Self::Line | Self::Connected | Self::Rcap | Self::Coef => 18.0,
        }
    }
}

#[derive(Debug, Clone)]
struct LegendItem {
    x: f64,
    row: usize,
    shape: KeyShape,
    slot: u8,
    style: LayerStyle,
    label: String,
    symbol: Symbol,
    /// `+N more` overflow marker (no key).
    more: bool,
}

/// One plot rectangle.
#[derive(Debug, Clone)]
struct Frame {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    x_labels: bool,
    y_labels: bool,
    facet: Option<String>,
    /// The axes that this panel does not share with the others.
    own_x: Option<NumAxis>,
    own_y: Option<NumAxis>,
    /// What belongs to a cell of `graph matrix`.
    cell: Option<matrix::Cell>,
}

impl Frame {
    /// Whether the x axis has its usual line at the bottom.
    fn has_x(&self, layout: &Layout) -> bool {
        let is_off = layout.mode != Mode::CoefVertical && layout.x_of(self).scale.is_off;
        self.cell.is_none() && !is_off
    }

    /// Whether the y axis has its usual line on the left.
    fn has_y(&self, layout: &Layout) -> bool {
        let is_off = layout.mode != Mode::CoefHorizontal && layout.y_of(self).scale.is_off;
        self.cell.is_none() && !is_off
    }
}

#[derive(Debug, Clone)]
struct Layout {
    mode: Mode,
    height: f64,
    titles: Vec<(f64, String)>,
    subtitles: Vec<(f64, String)>,
    /// `note()` and `caption()`, below all else.
    notes: Vec<(f64, String)>,
    legend: Vec<LegendItem>,
    legend_top: f64,
    frames: Vec<Frame>,
    /// Panel id -> frame index.
    panel_frames: BTreeMap<String, usize>,
    x: NumAxis,
    y: NumAxis,
    x_axis: AxisSpec,
    y_axis: AxisSpec,
    /// `y` baseline inset is 0 (a baseline layer sits on the bottom spine).
    flush_bottom: bool,
    x_title: Option<(f64, f64, String)>,
    y_title: Option<(f64, f64, String)>,
    /// Category rows/columns of a `coefplot`: `(center, label, is_header)`.
    categories: Vec<(f64, String, bool)>,
    /// `coefplot` band (row height or column width).
    band: f64,
    rotate_terms: bool,
    /// Smallest positive gap between distinct bar x values.
    bar_gap: f64,
    /// The y axes of `yaxis(2)` to `yaxis(9)` plots, on the right.
    right: Vec<RightAxis>,
}

/// A y axis on the right of the plots.
#[derive(Debug, Clone)]
struct RightAxis {
    id: u8,
    axis: NumAxis,
    /// The room of the axes between this one and the plot.
    offset: f64,
    title: Option<(f64, f64, String)>,
}

struct DataExtent {
    x: Option<(f64, f64)>,
    y: Option<(f64, f64)>,
    baseline: bool,
    /// Whether layers of [`LOOSE_START`] start on the x and on the y axis.
    loose: [bool; 2],
    bar_gap: f64,
}

/// Data extent of the layers on each axis (`None` = no data) and whether a baseline layer is
/// present.
fn data_extent(spec: &PlotSpec) -> DataExtent {
    data_extent_for(spec, &|_| true)
}

/// The y axes (`1` to `9`) layer `i` is drawn against (`[1]` unless `metadata.layer_yaxis`).
fn layer_axes(spec: &PlotSpec, i: usize) -> Vec<u8> {
    spec.metadata
        .get("layer_yaxis")
        .and_then(|m| m.get(i))
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().and_then(|u| u8::try_from(u).ok()))
                .collect()
        })
        .unwrap_or_else(|| vec![1])
}

/// [`data_extent`] of the layers `keep` accepts.
#[allow(clippy::too_many_lines)]
fn data_extent_for(spec: &PlotSpec, keep: &dyn Fn(usize) -> bool) -> DataExtent {
    let mut xs: Vec<f64> = Vec::new();
    let mut ys: Vec<f64> = Vec::new();
    let mut baseline = false;
    let mut loose = [false; 2];
    let mut bar_x: Vec<f64> = Vec::new();
    let is_log = Scale::of(spec, 0).is_log;
    let horizontal_bars =
        spec.kind == PlotKind::Graph && spec.orientation == Orientation::Horizontal;
    for (i, layer) in spec.layers.iter().enumerate() {
        let unscaled = spec.metadata.get(UNSCALED);
        if !keep(i) || unscaled.is_some_and(|layers| layers.get(i.to_string()).is_some()) {
            continue;
        }
        let is_loose = starts_loose(spec, i);
        match layer {
            PlotLayer::Bar { bars, .. } if horizontal_bars => {
                baseline = true;
                xs.push(0.0);
                xs.extend(bars.iter().map(|b| b.1));
            }
            PlotLayer::Scatter { points, .. }
            | PlotLayer::Line { points, .. }
            | PlotLayer::Connected { points, .. }
            | PlotLayer::Lfit { points, .. } => {
                for &(x, y) in points {
                    xs.push(x);
                    ys.push(y);
                }
            }
            PlotLayer::Bar {
                bars, bar_width, ..
            } => {
                baseline = true;
                loose[1] |= is_loose;
                ys.extend((!is_loose).then_some(0.0));
                for &(x, y) in bars {
                    // Black-box Stata 19.5: bars are 1 wide, which on a log scale is their size.
                    let half = bar_width.unwrap_or(1.0) / 2.0;
                    match is_log {
                        true => xs.extend([x - half, x + half]),
                        false => bar_x.push(x),
                    }
                    ys.push(y);
                }
            }
            PlotLayer::Area {
                points,
                baseline: b,
                ..
            } => {
                if !area_nodropbase(spec, i) {
                    let is_x = area_horizontal(spec, i);
                    baseline |= !is_x;
                    loose[usize::from(!is_x)] |= is_loose;
                    let ends = if is_x { &mut xs } else { &mut ys };
                    ends.extend((!is_loose).then_some(*b));
                }
                for &(x, y) in points {
                    xs.push(x);
                    ys.push(y);
                }
            }
            PlotLayer::Rcap {
                intervals, style, ..
            } => {
                let marker = style.marker.as_deref().unwrap_or("");
                // Bars that start at 0 have it as one of their ends; the other one is the data.
                let ends = |&(v, a, b): &(f64, f64, f64)| match is_loose {
                    true => (v, a + b, a + b),
                    false => (v, a, b),
                };
                let is_x = is_sideways(marker);
                loose[usize::from(!is_x)] |= is_loose;
                if let Some(bw_s) = marker.strip_prefix("rbar-h:") {
                    let bw = bw_s
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .unwrap_or(0.0);
                    let half = 0.5 * bw;
                    for (v, a, b) in intervals.iter().map(ends) {
                        xs.push(a);
                        xs.push(b);
                        if half > 0.0 && (v - half).is_finite() && (v + half).is_finite() {
                            ys.push(v - half);
                            ys.push(v + half);
                        } else {
                            ys.push(v);
                        }
                    }
                } else if let Some(bw_s) = marker.strip_prefix("rbar:") {
                    let bw = bw_s
                        .parse::<f64>()
                        .ok()
                        .filter(|v| v.is_finite() && *v > 0.0)
                        .unwrap_or(0.0);
                    let half = 0.5 * bw;
                    for (v, a, b) in intervals.iter().map(ends) {
                        if half > 0.0 && (v - half).is_finite() && (v + half).is_finite() {
                            xs.push(v - half);
                            xs.push(v + half);
                        } else {
                            xs.push(v);
                        }
                        ys.push(a);
                        ys.push(b);
                    }
                } else if matches!(marker, "horizontal" | "rspike-h" | "dropline-h") {
                    for (v, a, b) in intervals.iter().map(ends) {
                        xs.push(a);
                        xs.push(b);
                        ys.push(v);
                    }
                } else {
                    for (x, a, b) in intervals.iter().map(ends) {
                        xs.push(x);
                        ys.push(a);
                        ys.push(b);
                    }
                }
            }
            PlotLayer::Rarea { intervals, .. } | PlotLayer::Rline { intervals, .. } => {
                for &(x, a, b) in intervals {
                    xs.push(x);
                    ys.push(a);
                    ys.push(b);
                }
            }
            PlotLayer::Histogram { bins, scale, .. } => {
                baseline = true;
                ys.push(0.0);
                for bin in bins {
                    xs.push(bin.start);
                    xs.push(bin.end);
                    ys.push(bin_height(bin, *scale));
                }
            }
            PlotLayer::Binscatter { bins, fit_line, .. } => {
                for &(x, y) in bins.iter().chain(fit_line.iter().flatten()) {
                    xs.push(x);
                    ys.push(y);
                }
            }
            PlotLayer::Coefplot { entries, .. } => {
                for e in entries {
                    xs.extend(e.ci_low);
                    xs.extend(e.ci_high);
                    xs.push(e.estimate);
                }
            }
        }
    }
    let mut gap = 1.0;
    if !bar_x.is_empty() {
        let mut d = bar_x.clone();
        d.sort_by(f64::total_cmp);
        d.dedup();
        let g = d
            .windows(2)
            .map(|w| w[1] - w[0])
            .filter(|g| *g > 0.0)
            .fold(f64::INFINITY, f64::min);
        gap = if g.is_finite() { g } else { 1.0 };
        let bw = spec
            .layers
            .iter()
            .filter_map(|l| match l {
                PlotLayer::Bar { bar_width, .. } => *bar_width,
                _ => None,
            })
            .fold(gap, f64::max);
        xs.push(d[0] - bw / 2.0);
        xs.push(d[d.len() - 1] + bw / 2.0);
    }
    let extent = |v: &[f64]| -> Option<(f64, f64)> {
        let lo = v.iter().copied().fold(f64::INFINITY, f64::min);
        let hi = v.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
    };
    DataExtent {
        x: extent(&xs),
        y: extent(&ys),
        baseline,
        loose,
        bar_gap: gap,
    }
}

/// Put layer `i`, drawn as `view`, among those of [`LOOSE_START`] if it starts at 0.
fn mark_loose(spec: &mut PlotSpec, i: usize, view: TwKind) {
    if matches!(
        view,
        TwKind::Bar | TwKind::Spike | TwKind::Dropline | TwKind::Area
    ) {
        let layers = spec.metadata.entry(LOOSE_START.to_string());
        layers.or_insert_with(|| json!({}))[i.to_string()] = json!(true);
    }
}

/// Whether layer `i` is one of [`LOOSE_START`].
fn starts_loose(spec: &PlotSpec, i: usize) -> bool {
    let layers = spec.metadata.get(LOOSE_START);
    layers.is_some_and(|layers| layers.get(i.to_string()).is_some())
}

/// Whether intervals with this marker lie along the x axis.
fn is_sideways(marker: &str) -> bool {
    marker.starts_with("rbar-h:") || matches!(marker, "horizontal" | "rspike-h" | "dropline-h")
}

/// Layer `i` of [`LOOSE_START`] with its start at the end of the axis if the 0 is outside of it.
fn cut_start(spec: &PlotSpec, i: usize, layout: &Layout, f: &Frame) -> PlotLayer {
    let mut layer = spec.layers[i].clone();
    let is_x = match &layer {
        PlotLayer::Rcap { style, .. } => is_sideways(style.marker.as_deref().unwrap_or("")),
        _ => area_horizontal(spec, i),
    };
    let axis = if is_x { layout.x_of(f) } else { layout.y_of(f) };
    let cut = |v: &mut f64| *v = v.max(axis.lo).min(axis.hi);
    match &mut layer {
        PlotLayer::Area { baseline, .. } => cut(baseline),
        PlotLayer::Rcap { intervals, .. } => intervals.iter_mut().for_each(|(_, a, b)| {
            cut(a);
            cut(b);
        }),
        _ => {}
    }
    layer
}

/// The ends `lo` and `hi` of the data on `axis`, or those of its `range()` if they are further out.
fn with_range(spec: &PlotSpec, axis: u8, (lo, hi): (f64, f64)) -> (f64, f64) {
    let range = spec.metadata.get(&format!("range_{axis}"));
    let range = range.and_then(serde_json::Value::as_array).into_iter();
    let ends = range.flatten().filter_map(serde_json::Value::as_f64);
    ends.fold((lo, hi), |(lo, hi), end| (lo.min(end), hi.max(end)))
}

/// Whether the automatic labels on `axis` are those of the whole axis with its `range()`, not only
/// those of the data. Black-box Stata 19.5: with `by()` or `ylabel(#5)`.
fn labels_whole_axis(spec: &PlotSpec, axis: u8) -> bool {
    let rule = spec.metadata.get(&format!("labels_{axis}"));
    let has_panels = !spec.panels.is_empty() && !matrix::is_matrix(spec);
    has_panels || rule.is_some_and(|rule| rule["count"].is_u64())
}

/// The ends `extent` of the data on `axis`, with the 0 at which bars start if they are `is_loose`.
/// Black-box Stata 19.5: the 0 is there if the labels reach it, and else the axis goes from the
/// first to the last label. These are `#5`, or `#4` with `by()`, unless the command names others.
fn hold_start(
    spec: &PlotSpec,
    axis: u8,
    extent: Option<(f64, f64)>,
    is_loose: bool,
) -> Option<(f64, f64)> {
    // On a log scale they start at the end of the axis, which is that of the data.
    let is_held = is_loose && !Scale::of(spec, axis).is_log;
    let Some((mut lo, mut hi)) = extent.filter(|_| is_held) else {
        return extent;
    };
    if labels_whole_axis(spec, axis) {
        (lo, hi) = with_range(spec, axis, (lo, hi));
    }
    let rule = spec.metadata.get(&format!("labels_{axis}"));
    let usual = if spec.panels.is_empty() { 5 } else { 4 };
    let count = rule.map_or(Some(usual), |rule| match rule["count"].as_u64() {
        Some(count) => i32::try_from(count).ok().filter(|count| *count > 0),
        None => Some(usual),
    });
    let labels = count.map_or(Vec::new(), |count| contour::axis_labels(lo, hi, count));
    let start = labels.iter().copied().fold(lo, f64::min);
    let end = labels.iter().copied().fold(hi, f64::max);
    if start <= 0.0 && end >= 0.0 {
        return Some((lo.min(0.0), hi.max(0.0)));
    }
    Some((start, end))
}

fn legend_shape(layer: &PlotLayer) -> KeyShape {
    match layer {
        PlotLayer::Scatter { .. } | PlotLayer::Binscatter { .. } => KeyShape::Marker,
        PlotLayer::Line { .. } | PlotLayer::Lfit { .. } | PlotLayer::Rline { .. } => KeyShape::Line,
        PlotLayer::Rarea { .. } => KeyShape::Ribbon,
        PlotLayer::Connected { .. } => KeyShape::Connected,
        PlotLayer::Bar { .. } | PlotLayer::Histogram { .. } => KeyShape::Bar,
        PlotLayer::Area { .. } => KeyShape::Area,
        PlotLayer::Rcap { .. } => KeyShape::Rcap,
        PlotLayer::Coefplot { .. } => KeyShape::Coef,
    }
}

fn layer_style(layer: &PlotLayer) -> &LayerStyle {
    match layer {
        PlotLayer::Scatter { style, .. }
        | PlotLayer::Line { style, .. }
        | PlotLayer::Connected { style, .. }
        | PlotLayer::Bar { style, .. }
        | PlotLayer::Rcap { style, .. }
        | PlotLayer::Rarea { style, .. }
        | PlotLayer::Rline { style, .. }
        | PlotLayer::Area { style, .. }
        | PlotLayer::Lfit { style, .. }
        | PlotLayer::Histogram { style, .. }
        | PlotLayer::Binscatter { style, .. }
        | PlotLayer::Coefplot { style, .. } => style,
    }
}

fn layer_style_mut(layer: &mut PlotLayer) -> &mut LayerStyle {
    match layer {
        PlotLayer::Scatter { style, .. }
        | PlotLayer::Line { style, .. }
        | PlotLayer::Connected { style, .. }
        | PlotLayer::Bar { style, .. }
        | PlotLayer::Rcap { style, .. }
        | PlotLayer::Rarea { style, .. }
        | PlotLayer::Rline { style, .. }
        | PlotLayer::Area { style, .. }
        | PlotLayer::Lfit { style, .. }
        | PlotLayer::Histogram { style, .. }
        | PlotLayer::Binscatter { style, .. }
        | PlotLayer::Coefplot { style, .. } => style,
    }
}

/// Legend entry `(shape, slot, style, label, symbol of the marker)`.
type LegendEntry = (KeyShape, u8, LayerStyle, String, Symbol);

/// Legend entries in display order.
fn legend_entries(spec: &PlotSpec) -> Vec<LegendEntry> {
    if !spec.legend.show {
        return Vec::new();
    }
    // One entry per series: the layers of the first panel (panel-major order).
    let first_panel = spec
        .layers
        .first()
        .and_then(|l| l.panel().map(str::to_string));
    let series: Vec<&PlotLayer> = spec
        .layers
        .iter()
        .filter(|l| l.panel().map(str::to_string) == first_panel)
        .collect();
    let order: Vec<usize> = spec
        .metadata
        .get("legend_order")
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().and_then(|u| usize::try_from(u).ok()))
                .collect()
        })
        .unwrap_or_else(|| (0..series.len()).collect());
    let has_marker = |i: usize| {
        let mut layers = spec.layers.iter().enumerate().skip(i).step_by(series.len());
        layers.all(|(k, layer)| match layer {
            PlotLayer::Scatter { points, .. } | PlotLayer::Connected { points, .. } => {
                let sizes = spec
                    .metadata
                    .get(MARKER_SIZES)
                    .and_then(|sizes| sizes.get(k.to_string()));
                points.is_empty() || sizes != Some(&json!([]))
            }
            _ => true,
        })
    };
    if let Some(pie) = pie::Chart::of(spec) {
        let keys: Vec<LayerStyle> = pie.keys().collect();
        let key = |i: usize| {
            let label = spec.legend.labels.get(i).cloned().unwrap_or_default();
            Some((
                KeyShape::Bar,
                0,
                keys.get(i)?.clone(),
                label,
                Symbol::CIRCLE,
            ))
        };
        return order.into_iter().filter_map(key).collect();
    }
    order
        .into_iter()
        .filter(|&i| i < series.len())
        .map(|i| {
            let layer = series[i];
            let shape = match legend_shape(layer) {
                KeyShape::Marker if !has_marker(i) => KeyShape::Nothing,
                KeyShape::Connected if !has_marker(i) => KeyShape::Line,
                shape => shape,
            };
            let label = spec.legend.labels.get(i).cloned().unwrap_or_default();
            let slot = layer.palette_slot().unwrap_or(0) % 8;
            let style = layer_style(layer).clone();
            (shape, slot, style, label, Symbol::of(spec, i))
        })
        .collect()
}

/// Place legend items in wrapping rows of at most [`LEG_MAX_ROWS`].
fn place_legend(entries: &[LegendEntry]) -> Vec<LegendItem> {
    let limit = CANVAS_W - PAD_L - PAD_R;
    let mut items: Vec<LegendItem> = Vec::new();
    let (mut x, mut row) = (PAD_L, 0usize);
    for (i, (shape, slot, style, label, symbol)) in entries.iter().enumerate() {
        let label = truncate_chars(label, 28);
        let lw = text_width(&label, LEGEND_PX, false);
        let kw = shape.width();
        if x > PAD_L && x + kw + LEG_KEY_GAP + lw > limit {
            row += 1;
            x = PAD_L;
        }
        if row >= LEG_MAX_ROWS {
            // Replace the last placed item with "+N more".
            let remaining = entries.len() - i + 1;
            if let Some(last) = items.last_mut() {
                last.more = true;
                last.label = format!("+{remaining} more");
            }
            break;
        }
        items.push(LegendItem {
            x,
            row,
            shape: *shape,
            slot: *slot,
            style: style.clone(),
            label,
            symbol: *symbol,
            more: false,
        });
        x += kw + LEG_KEY_GAP + lw + LEG_ITEM_GAP;
    }
    items
}

fn legend_rows(items: &[LegendItem]) -> usize {
    items.iter().map(|i| i.row + 1).max().unwrap_or(0)
}

fn legend_height(rows: usize) -> f64 {
    if rows == 0 {
        0.0
    } else {
        rows as f64 * LEG_ROW + (rows - 1) as f64 * LEG_ROW_GAP
    }
}

impl Layout {
    #[allow(clippy::too_many_lines)]
    fn compute(spec: &PlotSpec) -> Self {
        let mode = match (spec.kind, spec.orientation) {
            (PlotKind::Coefplot, Orientation::Horizontal) => Mode::CoefHorizontal,
            (PlotKind::Graph, Orientation::Horizontal) if spec.panels.is_empty() => {
                Mode::CoefHorizontal
            }
            (PlotKind::Coefplot, Orientation::Vertical) => Mode::CoefVertical,
            _ => Mode::Cartesian,
        };
        let split = |t: &Option<String>| -> Vec<String> {
            t.as_deref()
                .map(|s| s.split('\n').map(str::to_string).collect())
                .unwrap_or_default()
        };

        // Header block (4.3).
        let mut y = PAD_T;
        let mut titles = Vec::new();
        for line in split(&spec.title) {
            titles.push((y + 15.0, line));
            y += TITLE_LH;
        }
        let mut subtitles = Vec::new();
        for (i, line) in split(&spec.subtitle).into_iter().enumerate() {
            if i == 0 && !titles.is_empty() {
                y += SUB_GAP;
            }
            subtitles.push((y + 12.0, line));
            y += SUB_LH;
        }
        let legend = place_legend(&legend_entries(spec));
        let rows = legend_rows(&legend);
        let bottom_legend = spec.legend.position == LegendPosition::Bottom && rows > 0;
        let mut legend_top = 0.0;
        if rows > 0 && !bottom_legend {
            if y > PAD_T {
                y += LEG_GAP;
            }
            legend_top = y;
            y += legend_height(rows);
        }
        let m_top = if y > PAD_T { y + HEAD_GAP } else { PAD_T };
        let legend_extra = if bottom_legend {
            10.0 + legend_height(rows)
        } else {
            0.0
        };

        let DataExtent {
            x: ext_x,
            y: ext_y,
            baseline: has_baseline,
            loose: [is_loose_x, is_loose_y],
            bar_gap,
        } = data_extent(spec);
        let [x_scale, y_scale] = [0, 1].map(|axis| Scale::of(spec, axis));
        let ext_x = hold_start(spec, 0, ext_x, is_loose_x);
        // Several y axes: each spans the layers drawn against it.
        let on_axis = |axis: u8| data_extent_for(spec, &|i| layer_axes(spec, i).contains(&axis));
        let mut right_extents: Vec<(u8, (f64, f64))> = Vec::new();
        let mut ext_y = hold_start(spec, 1, ext_y, is_loose_y);
        let mut has_baseline = has_baseline;
        if spec.metadata.contains_key("layer_yaxis") {
            let ends = |axis: u8, on: &DataExtent| hold_start(spec, axis, on.y, on.loose[1]);
            let left = on_axis(1);
            (ext_y, has_baseline) = (ends(1, &left), left.baseline);
            right_extents
                .extend((2..=9).filter_map(|axis| Some((axis, ends(axis, &on_axis(axis))?))));
        }
        // Explicit ranges (`xcommon` / `ycommon`) and labelled ticks widen the extents.
        let widen = |e: Option<(f64, f64)>, extra: Vec<f64>| -> Option<(f64, f64)> {
            extra
                .into_iter()
                .filter(|v| v.is_finite())
                .fold(e, |acc, v| match acc {
                    Some((a, b)) => Some((a.min(v), b.max(v))),
                    None => Some((v, v)),
                })
        };
        // The labels of the terms of a vertical `coefplot` are not on the axis of the estimates.
        let x_ticks = (spec.x_ticks.iter())
            .filter(|tick| mode != Mode::CoefVertical && x_scale.has(tick.value));
        let y_ticks = (spec.y_ticks.iter()).filter(|tick| y_scale.has(tick.value));
        let ext_x = widen(
            ext_x,
            spec.x_range
                .iter()
                .flat_map(|&(a, b)| [a, b])
                .chain(x_ticks.map(|t| t.value))
                .collect(),
        );
        let ext_y = widen(
            ext_y,
            spec.y_range
                .iter()
                .flat_map(|&(a, b)| [a, b])
                .chain(y_ticks.map(|t| t.value))
                .collect(),
        );
        let n_panels = spec.panels.len().max(1);
        let by = !spec.panels.is_empty();
        let x_target = if by { TICK_TARGET_BY_X } else { TICK_TARGET };
        let y_target = if by { TICK_TARGET_BY_Y } else { TICK_TARGET };
        // Black-box Stata 19.5: `yscale(off)` takes the title away too, but not the grid lines.
        let is_x_off = x_scale.is_off && mode != Mode::CoefVertical;
        let x_title = spec.x_title.as_ref().filter(|_| !is_x_off);
        let y_title = spec.y_title.as_ref().filter(|_| !y_scale.is_off);
        let has_xtitle = x_title.is_some();
        let has_ytitle = y_title.is_some();

        // Category axis of a coefplot.
        let coef_rows: Vec<(String, bool)> = spec
            .metadata
            .get("rows")
            .and_then(|v| v.as_array())
            .map(|rows| {
                rows.iter()
                    .map(|r| {
                        let header = r.get("kind").and_then(|k| k.as_str()) == Some("header");
                        let text = if header {
                            r.get("equation").and_then(|e| e.as_str()).unwrap_or("")
                        } else {
                            r.get("label").and_then(|e| e.as_str()).unwrap_or("")
                        };
                        (text.to_string(), header)
                    })
                    .collect()
            })
            .unwrap_or_default();
        let n_models = spec.layers.len().max(1) as f64;

        // Estimate / value axes.
        let value_scale = match mode {
            Mode::CoefVertical => y_scale,
            _ => x_scale,
        };
        let (vx_lo, vx_hi) = ext_x.map_or((0.0, 1.0), |(a, b)| tight_domain(a, b, value_scale));
        let (vy_lo, vy_hi) = ext_y.map_or((0.0, 1.0), |(a, b)| tight_domain(a, b, y_scale));
        let x_room = match is_x_off {
            true => 0.0,
            false => TICK + TICK_GAP + XLAB_LH,
        };
        let m_bottom_base = 1.0 + x_room + PAD_B + legend_extra;
        let xt_extra = if has_xtitle {
            XTITLE_GAP + XTITLE_LH
        } else {
            0.0
        };

        let mut layout = Self {
            mode,
            height: CANVAS_H,
            titles,
            subtitles,
            notes: Vec::new(),
            legend,
            legend_top,
            frames: Vec::new(),
            panel_frames: BTreeMap::new(),
            x: NumAxis {
                lo: 0.0,
                hi: 1.0,
                ticks: Vec::new(),
                scale: Scale::default(),
            },
            y: NumAxis {
                lo: 0.0,
                hi: 1.0,
                ticks: Vec::new(),
                scale: Scale::default(),
            },
            x_axis: AxisSpec {
                domain: [0.0, 1.0],
                ticks: Vec::new(),
            },
            y_axis: AxisSpec {
                domain: [0.0, 1.0],
                ticks: Vec::new(),
            },
            flush_bottom: false,
            x_title: None,
            y_title: None,
            categories: Vec::new(),
            band: 0.0,
            rotate_terms: false,
            bar_gap,
            right: Vec::new(),
        };

        let is_pie = spec.metadata.contains_key(pie::PIE);
        match mode {
            Mode::Cartesian if (is_flag(spec, "map_mode") || is_pie) && !by => {
                // Geographic choropleth map canvas: no numeric axes/gridlines, aspect-ratio
                // preserving coordinate projection inside the plot rectangle.
                let m_left = PAD_L;
                let m_right = PAD_R;
                let m_bottom = PAD_B + legend_extra;
                let mut height = CANVAS_H;
                if height - m_bottom - m_top < MIN_PLOT_H {
                    height = m_top + MIN_PLOT_H + m_bottom;
                }
                let frame = Frame {
                    x0: m_left,
                    x1: CANVAS_W - m_right,
                    y0: m_top,
                    y1: height - m_bottom,
                    x_labels: false,
                    y_labels: false,
                    facet: None,
                    own_x: None,
                    own_y: None,
                    cell: None,
                };
                let pw = (frame.x1 - frame.x0).max(1.0);
                let ph = (frame.y1 - frame.y0).max(1.0);
                let (mut x_lo, mut x_hi) = ext_x.unwrap_or((0.0, 1.0));
                let (mut y_lo, mut y_hi) = ext_y.unwrap_or((0.0, 1.0));
                let mut dx = (x_hi - x_lo).abs();
                let mut dy = (y_hi - y_lo).abs();
                if dx < 1e-12 {
                    dx = 1.0;
                    x_lo -= 0.5;
                    x_hi += 0.5;
                }
                if dy < 1e-12 {
                    dy = 1.0;
                    y_lo -= 0.5;
                    y_hi += 0.5;
                }
                // 3% geographic padding on both axes, then equalize units-per-pixel.
                let pad_x = dx * 0.03;
                let pad_y = dy * 0.03;
                x_lo -= pad_x;
                x_hi += pad_x;
                y_lo -= pad_y;
                y_hi += pad_y;
                let span_x = x_hi - x_lo;
                let span_y = y_hi - y_lo;
                let scale = (span_x / pw).max(span_y / ph);
                let cx = 0.5 * (x_lo + x_hi);
                let cy = 0.5 * (y_lo + y_hi);
                let half_x = 0.5 * scale * pw;
                let half_y = 0.5 * scale * ph;
                layout.x = NumAxis {
                    lo: cx - half_x,
                    hi: cx + half_x,
                    ticks: Vec::new(),
                    scale: Scale::default(),
                };
                layout.y = NumAxis {
                    lo: cy - half_y,
                    hi: cy + half_y,
                    ticks: Vec::new(),
                    scale: Scale::default(),
                };
                layout.height = height;
                layout.frames.push(frame);
                layout.x_axis = layout.x.spec();
                layout.y_axis = layout.y.spec();
            }
            Mode::Cartesian if matrix::is_matrix(spec) => {
                layout.place_matrix(spec, m_top, legend_extra);
            }
            Mode::Cartesian => {
                let y_axis = labelled_axis(spec, 1, 0.0, (vy_lo, vy_hi), y_target);
                let mut right_width = 0.0;
                for (id, (a, b)) in right_extents {
                    let (lo, hi) = tight_domain(a, b, Scale::of(spec, id));
                    let axis = labelled_axis(spec, id, 0.0, (lo, hi), y_target);
                    if axis.scale.is_off {
                        let (offset, title) = (right_width, None);
                        layout.right.push(RightAxis {
                            id,
                            axis,
                            offset,
                            title,
                        });
                        continue;
                    }
                    let w = axis
                        .ticks
                        .iter()
                        .map(|(_, l)| text_width(l, TICK_PX, false))
                        .fold(0.0, f64::max)
                        .clamp(12.0, 96.0);
                    let title = spec.metadata.get(&format!("y{id}_title"));
                    let title = title.and_then(|v| v.as_str()).map(str::to_string);
                    let offset = right_width;
                    right_width += 1.0 + TICK + TICK_GAP + w;
                    if title.is_some() {
                        right_width += YTITLE_GAP + YTITLE_BOX;
                    }
                    layout.right.push(RightAxis {
                        id,
                        axis,
                        offset,
                        title: title.map(|title| (right_width - 4.0, 0.0, title)),
                    });
                }
                let own = spec.metadata.get(PANEL_TICKS).cloned();
                let own: Option<(char, Vec<Vec<AxisTick>>)> =
                    own.and_then(|own| serde_json::from_value(own).ok());
                let (own_axis, own_ticks) = own.unwrap_or_default();
                let (own_x, own_y) = (own_axis == 'x', own_axis == 'y');
                let own_labels = own_ticks.iter().flatten().map(|t| t.label.as_str());
                let mut cols = (n_panels as f64).sqrt().ceil();
                let mut widest = 96.0;
                if own_y {
                    // Each panel needs room for its texts and at least 72 px for its bars.
                    cols = cols.min(4.0);
                    widest = ((CANVAS_W - right_width) / cols - 118.0).clamp(12.0, widest);
                }
                let cols = cols as usize;
                let w_y = (y_axis.ticks.iter().map(|(_, l)| l.as_str()))
                    .chain(own_labels.filter(|_| own_y))
                    .map(|l| text_width(l, TICK_PX, false))
                    .fold(0.0, f64::max)
                    .clamp(12.0, widest);
                let m_left = PAD_L
                    + if has_ytitle {
                        YTITLE_BOX + YTITLE_GAP
                    } else {
                        0.0
                    }
                    + match y_axis.scale.is_off {
                        true => 1.0,
                        false => w_y + TICK_GAP + TICK + 1.0,
                    };
                let m_bottom = m_bottom_base + xt_extra;
                let flush = has_baseline && y_axis.lo == 0.0 && !y_axis.scale.is_reversed;
                if by {
                    let rows_n = n_panels.div_ceil(cols);
                    let (mut gap_x, mut gap_y) = (BY_GAP_X, BY_GAP_Y);
                    if own_x {
                        gap_y += TICK + TICK_GAP + XLAB_LH;
                    }
                    if own_y {
                        gap_x += w_y + TICK_GAP + TICK;
                    }
                    let gaps = (cols - 1) as f64 * gap_x;
                    let pw =
                        ((CANVAS_W - m_left - PAD_R - right_width - gaps) / cols as f64).floor();
                    let most = own_ticks.iter().map(Vec::len).max().filter(|_| own_y);
                    let ph = (BY_ASPECT * pw).round().clamp(120.0, 300.0);
                    let ph = ph.max(XLAB_LH * most.unwrap_or(0) as f64);
                    let height = m_top
                        + rows_n as f64 * (BY_FACET_H + ph)
                        + (rows_n - 1) as f64 * gap_y
                        + m_bottom;
                    let x_axis = labelled_axis(spec, 0, pw, (vx_lo, vx_hi), x_target);
                    for (i, panel) in spec.panels.iter().enumerate() {
                        let (c, r) = (i % cols, i / cols);
                        let x0 = m_left + c as f64 * (pw + gap_x);
                        let y0 = m_top + r as f64 * (BY_FACET_H + ph + gap_y) + BY_FACET_H;
                        layout.panel_frames.insert(panel.id.clone(), i);
                        let own = own_ticks.get(i).map(|ticks| {
                            let mut axis = fixed_axis(0.5, ticks.len().max(1) as f64 + 0.5, ticks);
                            axis.scale = Scale::of(spec, u8::from(own_y));
                            for (_, label) in axis.ticks.iter_mut().filter(|_| own_y) {
                                *label = truncate_width(label, TICK_PX, false, w_y);
                            }
                            axis
                        });
                        layout.frames.push(Frame {
                            x0,
                            x1: x0 + pw,
                            y0,
                            y1: y0 + ph,
                            x_labels: own_x || i + cols >= n_panels,
                            y_labels: own_y || c == 0,
                            facet: Some(panel.label.clone()),
                            own_x: own.clone().filter(|_| own_x),
                            own_y: own.filter(|_| own_y),
                            cell: None,
                        });
                    }
                    let grid_x1 = m_left + cols as f64 * pw + gaps;
                    layout.height = height;
                    if let Some(t) = x_title {
                        layout.x_title = Some((
                            (m_left + grid_x1) / 2.0,
                            height - m_bottom + 41.0,
                            truncate_width(t, AXIS_TITLE_PX, false, grid_x1 - m_left),
                        ));
                    }
                    if let Some(t) = y_title {
                        let yc = (m_top + height - m_bottom) / 2.0;
                        layout.y_title = Some((
                            PAD_L + 12.0,
                            yc,
                            truncate_width(t, AXIS_TITLE_PX, false, height - m_bottom - m_top),
                        ));
                    }
                    layout.x = x_axis;
                } else {
                    let mut m_right = PAD_R + right_width;
                    let axis_for = |m_right: f64| {
                        let width = CANVAS_W - m_left - m_right;
                        labelled_axis(spec, 0, width, (vx_lo, vx_hi), x_target)
                    };
                    let mut x_axis = axis_for(m_right);
                    for _ in 0..2 {
                        let w_last = x_axis
                            .ticks
                            .last()
                            .map_or(0.0, |(_, l)| text_width(l, TICK_PX, false));
                        m_right = (PAD_R + right_width).max((w_last / 2.0).ceil() + 4.0);
                        x_axis = axis_for(m_right);
                    }
                    let mut height = CANVAS_H;
                    if height - m_bottom - m_top < MIN_PLOT_H {
                        height = m_top + MIN_PLOT_H + m_bottom;
                    }
                    let frame = Frame {
                        x0: m_left,
                        x1: CANVAS_W - m_right,
                        y0: m_top,
                        y1: height - m_bottom,
                        x_labels: true,
                        y_labels: true,
                        facet: None,
                        own_x: None,
                        own_y: None,
                        cell: None,
                    };
                    if let Some(t) = x_title {
                        layout.x_title = Some((
                            (frame.x0 + frame.x1) / 2.0,
                            frame.y1 + 41.0,
                            truncate_width(t, AXIS_TITLE_PX, false, frame.x1 - frame.x0),
                        ));
                    }
                    if let Some(t) = y_title {
                        layout.y_title = Some((
                            PAD_L + 12.0,
                            (frame.y0 + frame.y1) / 2.0,
                            truncate_width(t, AXIS_TITLE_PX, false, frame.y1 - frame.y0),
                        ));
                    }
                    layout.height = height;
                    layout.frames.push(frame);
                    layout.x = x_axis;
                }
                let height = layout.height - m_bottom - m_top;
                let left = CANVAS_W - PAD_R - right_width;
                for (x, y, title) in layout.right.iter_mut().filter_map(|r| r.title.as_mut()) {
                    (*x, *y) = (left + *x, m_top + height / 2.0);
                    *title = truncate_width(title, AXIS_TITLE_PX, false, height);
                }
                layout.flush_bottom = flush;
                layout.y = y_axis;
                layout.x_axis = layout.x.spec();
                layout.y_axis = layout.y.spec();
                if is_pie {
                    layout.x.ticks.clear();
                    layout.y.ticks.clear();
                }
            }
            Mode::CoefHorizontal => {
                let w_term = coef_rows
                    .iter()
                    .map(|(t, h)| text_width(t, TICK_PX, *h))
                    .fold(0.0, f64::max)
                    .min(COEF_TERM_MAX_W);
                let m_left = PAD_L + w_term + TICK_GAP + TICK + 1.0;
                let band = (7.0 * n_models + 12.0).max(30.0);
                let rows_h: f64 = coef_rows
                    .iter()
                    .map(|(_, h)| if *h { COEF_HEADER_H } else { band })
                    .sum();
                let m_bottom = m_bottom_base + xt_extra;
                let mut height = m_top + rows_h + m_bottom;
                if height - m_bottom - m_top < MIN_PLOT_H {
                    height = m_top + MIN_PLOT_H + m_bottom;
                }
                let mut m_right = PAD_R;
                let axis_for = |m_right: f64| {
                    let width = CANVAS_W - m_left - m_right;
                    labelled_axis(spec, 0, width, (vx_lo, vx_hi), TICK_TARGET)
                };
                let mut x_axis = axis_for(m_right);
                for _ in 0..2 {
                    let w_last = x_axis
                        .ticks
                        .last()
                        .map_or(0.0, |(_, l)| text_width(l, TICK_PX, false));
                    m_right = PAD_R.max((w_last / 2.0).ceil() + 4.0);
                    x_axis = axis_for(m_right);
                }
                let frame = Frame {
                    x0: m_left,
                    x1: CANVAS_W - m_right,
                    y0: m_top,
                    y1: height - m_bottom,
                    x_labels: true,
                    y_labels: true,
                    facet: None,
                    own_x: None,
                    own_y: None,
                    cell: None,
                };
                let mut yc = frame.y0;
                for (text, header) in &coef_rows {
                    let h = if *header { COEF_HEADER_H } else { band };
                    layout.categories.push((
                        yc + h / 2.0,
                        truncate_width(text, TICK_PX, *header, COEF_TERM_MAX_W),
                        *header,
                    ));
                    yc += h;
                }
                if let Some(t) = x_title {
                    layout.x_title = Some((
                        (frame.x0 + frame.x1) / 2.0,
                        frame.y1 + 41.0,
                        truncate_width(t, AXIS_TITLE_PX, false, frame.x1 - frame.x0),
                    ));
                }
                if spec.kind == PlotKind::Graph && y_scale.is_reversed {
                    let ends = frame.y0 + yc;
                    let rows = layout.categories.iter_mut();
                    rows.for_each(|(at, _, _)| *at = ends - *at);
                }
                layout.band = band;
                layout.height = height;
                layout.frames.push(frame);
                layout.x = x_axis;
                layout.x_axis = layout.x.spec();
                layout.y_axis = category_axis(&coef_rows);
            }
            Mode::CoefVertical => {
                let (lo, hi) = (vx_lo, vx_hi);
                let y_axis = labelled_axis(spec, 1, 0.0, (lo, hi), TICK_TARGET);
                let w_y = y_axis
                    .ticks
                    .iter()
                    .map(|(_, l)| text_width(l, TICK_PX, false))
                    .fold(0.0, f64::max)
                    .clamp(12.0, 96.0);
                let m_left = PAD_L
                    + if has_ytitle {
                        YTITLE_BOX + YTITLE_GAP
                    } else {
                        0.0
                    }
                    + match y_axis.scale.is_off {
                        true => 1.0,
                        false => w_y + TICK_GAP + TICK + 1.0,
                    };
                let x0 = m_left;
                let x1 = CANVAS_W - PAD_R;
                let n_terms = coef_rows.len().max(1);
                let band = (x1 - x0) / n_terms as f64;
                let w_term = coef_rows
                    .iter()
                    .map(|(t, _)| text_width(t, TICK_PX, false))
                    .fold(0.0, f64::max)
                    .min(COEF_TERM_MAX_W);
                let rotate = coef_rows
                    .iter()
                    .any(|(t, _)| text_width(t, TICK_PX, false) > band - 8.0);
                let rot_extra = if rotate {
                    (0.643 * w_term).ceil().add(4.0).min(96.0)
                } else {
                    0.0
                };
                let m_bottom = m_bottom_base + xt_extra + rot_extra;
                let mut height = CANVAS_H;
                if height - m_bottom - m_top < MIN_PLOT_H {
                    height = m_top + MIN_PLOT_H + m_bottom;
                }
                let frame = Frame {
                    x0,
                    x1,
                    y0: m_top,
                    y1: height - m_bottom,
                    x_labels: true,
                    y_labels: true,
                    facet: None,
                    own_x: None,
                    own_y: None,
                    cell: None,
                };
                for (i, (text, _)) in coef_rows.iter().enumerate() {
                    layout.categories.push((
                        x0 + band * (i as f64 + 0.5),
                        truncate_width(text, TICK_PX, false, COEF_TERM_MAX_W),
                        false,
                    ));
                }
                if let Some(t) = x_title {
                    layout.x_title = Some((
                        (frame.x0 + frame.x1) / 2.0,
                        frame.y1 + 41.0 + rot_extra,
                        truncate_width(t, AXIS_TITLE_PX, false, frame.x1 - frame.x0),
                    ));
                }
                if let Some(t) = y_title {
                    layout.y_title = Some((
                        PAD_L + 12.0,
                        (frame.y0 + frame.y1) / 2.0,
                        truncate_width(t, AXIS_TITLE_PX, false, frame.y1 - frame.y0),
                    ));
                }
                layout.rotate_terms = rotate;
                layout.band = band;
                layout.height = height;
                layout.frames.push(frame);
                layout.y = y_axis;
                layout.x_axis = category_axis(&coef_rows);
                layout.y_axis = layout.y.spec();
            }
        }
        if bottom_legend {
            layout.legend_top = layout.height - PAD_B - legend_height(rows);
        }
        let mut lines = Vec::new();
        for line in split(&spec.note) {
            lines.extend(wrap_text(&line, CANVAS_W - PAD_L - PAD_R));
        }
        if !lines.is_empty() {
            let top = layout.height - PAD_B + 6.0;
            let place = |(i, line)| (top + 14.0 * i as f64 + 11.0, line);
            layout.height = top + 14.0 * lines.len() as f64 + PAD_B;
            layout.notes = lines.into_iter().enumerate().map(place).collect();
        }
        layout
    }

    /// This layout with an axis on the right as its y axis (to draw the layers on it).
    fn with_y(&self, axis: &NumAxis) -> Self {
        let mut out = self.clone();
        out.y = axis.clone();
        out
    }

    /// The axes on the right of frame `f`: those of the last plot of each row.
    fn right_of(&self, f: &Frame) -> impl Iterator<Item = (&RightAxis, Self)> {
        let is_last = !(self.frames.iter()).any(|other| other.y0 == f.y0 && other.x0 > f.x0);
        let is_shown = move |right: &&RightAxis| is_last && !right.axis.scale.is_off;
        let axes = self.right.iter().filter(is_shown);
        axes.map(|right| (right, self.with_y(&right.axis)))
    }

    fn x_of<'a>(&'a self, f: &'a Frame) -> &'a NumAxis {
        f.own_x.as_ref().unwrap_or(&self.x)
    }

    fn y_of<'a>(&'a self, f: &'a Frame) -> &'a NumAxis {
        f.own_y.as_ref().unwrap_or(&self.y)
    }

    fn xs(&self, v: f64, f: &Frame) -> f64 {
        f.x0 + INSET + self.x_of(f).share(v) * (f.x1 - f.x0 - 2.0 * INSET)
    }

    fn ys(&self, v: f64, f: &Frame) -> f64 {
        let inset_b = if self.flush_bottom { 0.0 } else { INSET };
        f.y1 - inset_b - self.y_of(f).share(v) * (f.y1 - f.y0 - inset_b - INSET)
    }

    /// Pixel position along the estimate axis of a coefplot.
    fn est(&self, v: f64, f: &Frame) -> f64 {
        match self.mode {
            Mode::CoefVertical => self.ys(v, f),
            _ => self.xs(v, f),
        }
    }

    fn frame_of(&self, layer: &PlotLayer) -> usize {
        layer
            .panel()
            .and_then(|p| self.panel_frames.get(p).copied())
            .unwrap_or(0)
    }
}

trait AddF64 {
    fn add(self, other: f64) -> f64;
}

impl AddF64 for f64 {
    fn add(self, other: f64) -> f64 {
        self + other
    }
}

/// An x axis with the label-collision guard: when two adjacent labels would sit closer than
/// 8 px over `width` pixels, step up the 1-2-5 ladder.
fn x_axis_with_guard(
    lo: f64,
    hi: f64,
    target: usize,
    width: f64,
    date_format: Option<&str>,
) -> NumAxis {
    let mut ts = choose_ticks(lo, hi, target);
    let mut axis = num_axis_from(lo, hi, ts, date_format);
    for _ in 0..24 {
        let Some(current) = ts else { break };
        let usable = (width - 2.0 * INSET).max(1.0);
        let px = |v: f64| (v - axis.lo) / (axis.hi - axis.lo) * usable;
        let collides = axis.ticks.windows(2).any(|w| {
            let gap = px(w[1].0)
                - px(w[0].0)
                - (text_width(&w[0].1, TICK_PX, false) + text_width(&w[1].1, TICK_PX, false)) / 2.0;
            gap < 8.0
        });
        if !collides {
            break;
        }
        let (m, p) = next_step(current.m, current.p);
        let Some(next) = tick_set_for(lo, hi, m, p) else {
            break;
        };
        ts = Some(next);
        axis = num_axis_from(lo, hi, ts, date_format);
    }
    axis
}

/// An axis with the given labelled ticks (`x_ticks` / `y_ticks`), widened to hold them.
fn fixed_axis(lo: f64, hi: f64, ticks: &[AxisTick]) -> NumAxis {
    let ticks: Vec<(f64, String)> = ticks
        .iter()
        .filter(|t| t.value.is_finite())
        .map(|t| (t.value, t.label.clone()))
        .collect();
    let lo = ticks.iter().map(|t| t.0).fold(lo, f64::min);
    let hi = ticks.iter().map(|t| t.0).fold(hi, f64::max);
    NumAxis {
        lo,
        hi,
        ticks,
        scale: Scale::default(),
    }
}

/// The x axis (0) of a graph with room for `width`, or one of its y axes, from `lo` to `hi`: with
/// about `target` round labels or those of [`AxisLabels::read`]. Labels of the x axis that would
/// touch are left out. Black-box Stata 19.5: `yscale(range())` makes the axis longer, and its labels
/// stay those of the data, except with `by()` or `ylabel(#5)`.
fn labelled_axis(
    spec: &PlotSpec,
    axis: u8,
    width: f64,
    (lo, hi): (f64, f64),
    target: usize,
) -> NumAxis {
    let is_x = axis == 0 || axis > matrix::X_AXES;
    let scale = Scale::of(spec, axis);
    let rule = spec.metadata.get(&format!("labels_{axis}"));
    let of_right = rule.and_then(|rule| serde_json::from_value(rule["ticks"].clone()).ok());
    let of_right: Vec<AxisTick> = of_right.unwrap_or_default();
    let ticks = match axis {
        0 => &spec.x_ticks,
        1 => &spec.y_ticks,
        _ => &of_right,
    };
    let ticks = ticks.iter().filter(|tick| scale.has(tick.value));
    let ticks: &[AxisTick] = &ticks.cloned().collect::<Vec<_>>();
    let (start, end) = with_range(spec, axis, (lo, hi));
    if rule.is_none() && !ticks.is_empty() {
        let axis = fixed_axis(start, end, ticks);
        return NumAxis { scale, ..axis };
    }
    let rule = rule.unwrap_or(&serde_json::Value::Null);
    let asked = rule["count"].as_u64().map(|count| count as usize);
    let (lo, hi) = if labels_whole_axis(spec, axis) {
        (start, end)
    } else {
        (lo, hi)
    };
    // The labels of the data have only their part of the axis.
    let (share, room) = if (start, end) == (lo, hi) {
        (1.0, width)
    } else {
        let share = (hi - lo) / (end - start);
        (share, 2.0 * INSET + (width - 2.0 * INSET) * share)
    };
    let count = match asked {
        Some(count) => count,
        None if share < 1.0 => target.min(3.max((target as f64 * share).ceil() as usize)),
        None => target,
    };
    let own_format = match matrix::is_matrix(spec) {
        true => spec.metadata.get(&format!("format_{axis}")),
        false => spec.metadata.get("x_format").filter(|_| is_x),
    };
    let own_format = own_format.filter(|format| format.as_str().is_some_and(is_time));
    let format = (rule["format"].as_str()).or_else(|| own_format?.as_str());
    let mut axis = match count {
        0 => fixed_axis(lo, hi, &[]),
        _ if scale.is_log => {
            let mut axis = num_axis_from(lo, hi, choose_ticks(lo, hi, count), format);
            axis.ticks.retain(|(value, _)| scale.has(*value));
            axis.lo = axis.ticks.first().map_or(lo, |tick| lo.min(tick.0));
            axis
        }
        _ if is_x => x_axis_with_guard(lo, hi, count, room, format),
        _ => num_axis_from(lo, hi, choose_ticks(lo, hi, count), format),
    };
    for (value, label) in &mut axis.ticks {
        if rule["hidden"] == true {
            label.clear();
        } else if let Some(name) = rule["names"][value.to_string()].as_str() {
            *label = name.to_string();
        }
    }
    let given = fixed_axis(axis.lo.min(start), axis.hi.max(end), ticks);
    axis.ticks
        .retain(|(value, _)| given.ticks.iter().all(|(other, _)| other != value));
    axis = NumAxis {
        ticks: [axis.ticks, given.ticks].concat(),
        scale,
        ..given
    };
    axis.ticks.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut end = f64::NEG_INFINITY;
    let length = scale.place(axis.hi) - scale.place(axis.lo);
    let sign = if scale.is_reversed { -1.0 } else { 1.0 };
    let mut ticks: Vec<_> = axis.ticks.iter_mut().collect();
    if scale.is_reversed {
        ticks.reverse();
    }
    for (value, label) in ticks {
        if !is_x {
            *label = truncate_width(label, TICK_PX, false, 96.0);
            continue;
        }
        let at = sign * scale.place(*value) * (width - 2.0 * INSET).max(1.0) / length;
        let half = text_width(label, TICK_PX, false) / 2.0;
        if is_blank(label) {
            continue;
        }
        if at - half < end + 4.0 {
            label.clear();
        } else {
            end = at + half;
        }
    }
    axis
}

/// The value axis of a chart whose bars run across is the x axis.
fn turn_value_axis(spec: &mut PlotSpec) {
    spec.x_lines = std::mem::take(&mut spec.y_lines);
    spec.x_ticks = std::mem::take(&mut spec.y_ticks);
    if let Some(lines) = spec.metadata.get_mut(LINE_COLORS) {
        let lines = lines.as_array_mut().into_iter().flatten();
        lines.for_each(|line| line[0] = json!(false));
    }
    for key in ["labels", "range"] {
        if let Some(value) = spec.metadata.remove(&format!("{key}_1")) {
            spec.metadata.insert(format!("{key}_0"), value);
        }
    }
    // Black-box Stata 19.5: `yscale(off)` hides the value axis, but `yscale(reverse)` turns the
    // categories around. With `yscale(log)` the bars stay as long as they are and lie on top of each
    // other; here it is ignored.
    let Switches { log, reverse, off } = Switches::of(spec, 1);
    if spec.metadata.remove("scale_1").is_some() {
        let (log, reverse, other) = (log == Some(true), reverse, None);
        let value_axis = Switches {
            off,
            ..Switches::default()
        };
        value_axis.put(spec, 0);
        let categories = Switches {
            log: other,
            reverse,
            off: other,
        };
        categories.put(spec, 1);
        if log {
            let ignored = spec.metadata.entry("ignored_options".to_string());
            let ignored = ignored.or_insert_with(|| json!([])).as_array_mut();
            ignored
                .into_iter()
                .for_each(|list| list.push(json!("yscale(log)")));
        }
    }
}

/// The category axis of a coefplot: one tick per term row at `row index + 0.5`.
fn category_axis(rows: &[(String, bool)]) -> AxisSpec {
    AxisSpec {
        domain: [0.0, rows.len().max(1) as f64],
        ticks: rows
            .iter()
            .enumerate()
            .filter(|(_, (_, header))| !header)
            .map(|(i, (label, _))| AxisTick {
                value: i as f64 + 0.5,
                label: label.clone(),
            })
            .collect(),
    }
}

// =============================================================================================
// SVG writer (visual spec 5)
// =============================================================================================

/// Coordinate text: at most 2 decimals, trailing zeros trimmed, `-0` written as `0`.
fn c(v: f64) -> String {
    let r = (v * 100.0).round() / 100.0;
    if r == 0.0 || !r.is_finite() {
        return "0".to_string();
    }
    let s = format!("{r:.2}");
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

/// XML-escape text (and drop characters XML 1.0 forbids).
fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\t' | '\n' | '\r' => out.push(' '),
            c if (c as u32) < 0x20 || c == '\u{FFFE}' || c == '\u{FFFF}' => {}
            c => out.push(c),
        }
    }
    out
}

fn half(v: f64) -> f64 {
    v.floor() + 0.5
}

fn color(slot: u8) -> &'static str {
    SERIES_PALETTE[usize::from(slot) % SERIES_PALETTE.len()]
}

fn tint(slot: u8) -> &'static str {
    SERIES_TINT[usize::from(slot) % SERIES_TINT.len()]
}

fn render_with_layout(spec: &PlotSpec, layout: &Layout) -> String {
    let h = c(layout.height);
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let aspect_attr = spec
        .metadata
        .get("aspect_ratio")
        .and_then(serde_json::Value::as_f64)
        .filter(|a| a.is_finite() && *a > 0.0)
        .map(|a| format!(" data-aspect=\"{a:.6}\""))
        .unwrap_or_default();
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"720\" height=\"{h}\" \
         viewBox=\"0 0 720 {h}\"{aspect_attr} role=\"img\" font-family=\"{FONT_SANS}\" font-size=\"11\" \
         style=\"font-variant-numeric: tabular-nums\">"
    );
    let title = spec
        .title
        .as_deref()
        .map(|t| t.replace('\n', " "))
        .unwrap_or_else(|| describe(spec));
    let _ = writeln!(out, "<title>{}</title>", esc(&title));
    if let Some(cmd) = &spec.command {
        let _ = writeln!(out, "<desc>{}</desc>", esc(cmd));
    }
    let _ = writeln!(
        out,
        "<rect class=\"rs-canvas\" width=\"720\" height=\"{h}\" fill=\"{CANVAS}\"/>"
    );
    let has_axes = !is_flag(spec, "map_mode") && !spec.metadata.contains_key(pie::PIE);
    if has_axes {
        write_grid(&mut out, layout);
    }
    write_refs(&mut out, spec, layout);
    write_marks(&mut out, spec, layout);
    if has_axes {
        write_axes(&mut out, layout);
    }
    write_text(&mut out, spec, layout);
    gr_edit::write_gr_edit_annotations(&mut out, spec, layout);
    write_legend(&mut out, layout);
    out.push_str("</svg>\n");
    out
}

/// Generated `<title>` of an untitled graph.
fn describe(spec: &PlotSpec) -> String {
    let x = spec.x_title.clone().unwrap_or_else(|| "x".into());
    match spec.kind {
        _ if spec.metadata.contains_key(pie::PIE) => "Pie chart".into(),
        _ if matrix::is_matrix(spec) => "Scatterplot matrix".into(),
        PlotKind::Histogram => format!("Histogram of {x}"),
        PlotKind::Binscatter => format!(
            "Binned scatter of {} against {x}",
            spec.y_title.clone().unwrap_or_else(|| "y".into())
        ),
        PlotKind::Coefplot => "Coefficient plot".into(),
        _ => match &spec.y_title {
            Some(y) => format!("{y} against {x}"),
            None => format!("Twoway plot against {x}"),
        },
    }
}

fn write_grid(out: &mut String, layout: &Layout) {
    for f in &layout.frames {
        let mut lines = String::new();
        match layout.mode {
            _ if f.cell.as_ref().is_some_and(matrix::Cell::has_name) => {}
            mode if mode == Mode::CoefHorizontal || f.cell.is_none() && f.own_y.is_some() => {
                for (v, _) in &layout.x.ticks {
                    let x = c(half(layout.xs(*v, f)));
                    let _ = write!(
                        lines,
                        "<line x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\"/>",
                        c(f.y0),
                        c(f.y1)
                    );
                }
            }
            _ => {
                for (v, _) in &layout.y_of(f).ticks {
                    let y = c(half(layout.ys(*v, f)));
                    let _ = write!(
                        lines,
                        "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\"/>",
                        c(f.x0),
                        c(f.x1)
                    );
                }
            }
        }
        if !lines.is_empty() {
            let _ = writeln!(
                out,
                "<g class=\"rs-grid\" stroke=\"{GRID}\" stroke-width=\"1\" \
                 shape-rendering=\"crispEdges\">{lines}</g>"
            );
        }
    }
}

fn write_refs(out: &mut String, spec: &PlotSpec, layout: &Layout) {
    let mut lines = String::new();
    let given = spec.metadata.get(LINE_COLORS).cloned().unwrap_or_default();
    let given: Vec<(bool, f64, String)> = serde_json::from_value(given).unwrap_or_default();
    let style = |is_y: bool, at: f64| {
        let line = given.iter().rfind(|line| line.0 == is_y && line.1 == at);
        let stroke = colors::paint_attr("stroke", line.map_or(REFLINE, |line| &line.2));
        format!(
            "{stroke} stroke-width=\"1\" stroke-dasharray=\"{REFLINE_DASH}\" \
             shape-rendering=\"crispEdges\""
        )
    };
    let x_numeric = layout.mode != Mode::CoefVertical;
    let y_numeric = layout.mode != Mode::CoefHorizontal;
    for f in &layout.frames {
        if x_numeric {
            for &v in &spec.x_lines {
                if !layout.x.has(v) {
                    continue;
                }
                let x = c(half(layout.xs(v, f)));
                let _ = write!(
                    lines,
                    "<line class=\"rs-refline\" x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\" {}/>",
                    c(f.y0),
                    c(f.y1),
                    style(false, v)
                );
            }
        }
        if y_numeric {
            for &v in &spec.y_lines {
                if !layout.y.has(v) {
                    continue;
                }
                let y = c(half(layout.ys(v, f)));
                let _ = write!(
                    lines,
                    "<line class=\"rs-refline\" x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\" {}/>",
                    c(f.x0),
                    c(f.x1),
                    style(true, v)
                );
            }
        }
    }
    if !lines.is_empty() {
        let _ = writeln!(out, "<g class=\"rs-refs\">{lines}</g>");
    }
}

/// `M x y L x y ...` through `points`.
fn path_d(points: &[(f64, f64)]) -> String {
    path_d_from(points, &[])
}

/// `M x y L x y ...` through `points`, starting a new subpath at each index of `starts`.
fn path_d_from(points: &[(f64, f64)], starts: &[usize]) -> String {
    let mut d = String::new();
    for (i, (x, y)) in points.iter().enumerate() {
        let cmd = if i == 0 || starts.contains(&i) {
            "M"
        } else {
            "L"
        };
        let _ = write!(d, "{cmd}{} {}", c(*x), c(*y));
    }
    d
}

/// `items` split at the subpath `starts` (each segment non-empty).
fn subpath_segments<'a, T>(items: &'a [T], starts: &[usize]) -> Vec<&'a [T]> {
    let mut bounds: Vec<usize> = std::iter::once(0)
        .chain(starts.iter().copied().filter(|&k| k > 0 && k < items.len()))
        .collect();
    bounds.push(items.len());
    bounds.dedup();
    bounds
        .windows(2)
        .filter(|w| w[0] < w[1])
        .map(|w| &items[w[0]..w[1]])
        .collect()
}

/// Per-layer area metadata lookup (`horizontal`, `nodropbase`, `line_color`).
fn area_opt<'a>(spec: &'a PlotSpec, i: usize, key: &str) -> Option<&'a serde_json::Value> {
    spec.metadata
        .get("area_opts")
        .and_then(|m| m.get(i.to_string()))
        .and_then(|o| o.get(key))
}

fn area_horizontal(spec: &PlotSpec, i: usize) -> bool {
    area_opt(spec, i, "horizontal")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn area_nodropbase(spec: &PlotSpec, i: usize) -> bool {
    area_opt(spec, i, "nodropbase")
        .and_then(serde_json::Value::as_bool)
        .unwrap_or(false)
}

fn area_line_color(spec: &PlotSpec, i: usize) -> Option<&str> {
    area_opt(spec, i, "line_color").and_then(serde_json::Value::as_str)
}

/// Point indices where a missing value starts a new subpath of layer `i`.
fn subpath_starts(spec: &PlotSpec, i: usize) -> Vec<usize> {
    spec.metadata
        .get("subpath_starts")
        .and_then(|m| m.get(i.to_string()))
        .and_then(|v| v.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_u64().and_then(|u| usize::try_from(u).ok()))
                .collect()
        })
        .unwrap_or_default()
}

/// Whether `layer` draws a marker for each of its points.
fn draws_markers(layer: &PlotLayer) -> bool {
    match layer {
        PlotLayer::Scatter { .. } | PlotLayer::Connected { .. } => true,
        PlotLayer::Rcap { style, .. } => (style.marker.as_deref())
            .is_some_and(|m| m.starts_with("capsym") || m.starts_with("dropline")),
        _ => false,
    }
}

/// Keep `value` for layer `layer` under `key`, which only the kernel draws.
fn set_of_layer(spec: &mut PlotSpec, key: &str, layer: usize, value: serde_json::Value) {
    let layers = spec.metadata.entry(key.to_string());
    layers.or_insert_with(|| json!({}))[layer.to_string()] = value;
    spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
}

/// Give the markers of layer `layer` the symbol `word`, unless that is a normal circle.
fn set_symbol(spec: &mut PlotSpec, layer: usize, word: &str) {
    if matches!(word, "i" | "none") {
        set_of_layer(spec, MARKER_SIZES, layer, json!([]));
    } else if Symbol::read(word) != Symbol::CIRCLE {
        set_of_layer(spec, MARKER_SYMBOLS, layer, json!(word));
    }
}

/// Marker `k` of layer `i` at `(x, y)`, with the radius `r` unless weights size it, and its label.
fn write_marker(
    out: &mut String,
    (spec, symbol): (&PlotSpec, Symbol),
    i: usize,
    k: usize,
    at: (f64, f64),
    r: &str,
) {
    let mut r = r.to_string();
    let sizes = spec.metadata.get(MARKER_SIZES);
    if let Some(sizes) = sizes.and_then(|sizes| sizes.get(i.to_string())) {
        let Some(size) = sizes.get(k).and_then(serde_json::Value::as_f64) else {
            return write_marker_label(out, spec, i, k, at, 0.0);
        };
        // A quarter of the radius of a normal marker is its outline, which has the same width at
        // every size.
        r = c(r.parse().unwrap_or(3.0) * (0.25 + 0.75 * size));
    }
    symbol.draw(out, at, &r, "");
    write_marker_label(out, spec, i, k, at, r.parse().unwrap_or(3.0));
}

/// The label of marker `k` of layer `i` with the radius `r` at `(x, y)`, on its side of the marker.
fn write_marker_label(
    out: &mut String,
    spec: &PlotSpec,
    i: usize,
    k: usize,
    (x, y): (f64, f64),
    r: f64,
) {
    let labels = spec.metadata.get(MARKER_LABELS);
    let label = labels.and_then(|labels| labels.get(i.to_string())?.get(k));
    let label = label.and_then(|label| Some((label.get(0)?.as_str()?, label.get(1)?.as_f64()?)));
    let Some((text, hour)) = label.filter(|(text, _)| !text.is_empty()) else {
        return;
    };
    let gap = if hour == 0.0 { 0.0 } else { r + 3.0 };
    let (dx, dy) = (hour * std::f64::consts::PI / 6.0).sin_cos();
    let anchor = match hour {
        1.0..=5.0 => "start",
        7.0..=11.0 => "end",
        _ => "middle",
    };
    // The letters are 8 pixels high: they stand on the point, hang from it or have it in the middle.
    let down = match hour {
        4.0..=8.0 => 8.0,
        0.0 | 3.0 | 9.0 => 4.0,
        _ => 0.0,
    };
    let style = layer_style(&spec.layers[i]);
    let col = style.fill.as_deref().or(style.color.as_deref());
    let col = col
        .filter(|col| *col != "none")
        .map(|col| &col[..col.len().min(7)]);
    let col = col.unwrap_or_else(|| color(spec.layers[i].palette_slot().unwrap_or(0)));
    let _ = write!(
        out,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\" font-size=\"11\" fill=\"{col}\" \
         fill-opacity=\"1\" stroke=\"none\">{}</text>",
        c(x + gap * dx),
        c(y - gap * dy + down),
        esc(text)
    );
}

fn dash_attr(style: &LayerStyle) -> &'static str {
    if style.line_pattern.as_deref() == Some("dash") {
        " stroke-dasharray=\"5 3\""
    } else {
        ""
    }
}

fn hollow(style: &LayerStyle) -> bool {
    style.marker.as_deref() == Some("hollow")
}

#[allow(clippy::too_many_lines)]
fn write_marks(out: &mut String, spec: &PlotSpec, layout: &Layout) {
    out.push_str("<g class=\"rs-marks\">");
    let n_models = spec.layers.len().max(1);
    let stacked = is_flag(spec, "stacked");
    let bar_layers: Vec<usize> = spec
        .layers
        .iter()
        .enumerate()
        .filter(|(_, l)| matches!(l, PlotLayer::Bar { .. }))
        .map(|(i, _)| i)
        .collect();
    let pie = pie::Chart::of(spec);
    for (i, layer) in spec.layers.iter().enumerate() {
        let alt;
        let axis = layer_axes(spec, i).first().copied();
        let layout = match layout.right.iter().find(|right| Some(right.id) == axis) {
            Some(right) => {
                alt = layout.with_y(&right.axis);
                &alt
            }
            None => layout,
        };
        let f = &layout.frames[layout.frame_of(layer).min(layout.frames.len() - 1)];
        let cut = starts_loose(spec, i).then(|| cut_start(spec, i, layout, f));
        let layer = cut.as_ref().unwrap_or(layer);
        let slot = layer.palette_slot().unwrap_or(0);
        let style = layer_style(layer);
        let col = style.color.as_deref().unwrap_or_else(|| color(slot));
        // Bars and areas may have a color for the fill and another for the outline.
        let edge = style.outline.as_deref().unwrap_or(col);
        let stroke = colors::paint_attr("stroke", col);
        let symbol = Symbol::of(spec, i);
        let markers = |opacity, ring| colors::marker_attrs(style, col, opacity, ring, symbol.look);
        let fill = |usual| colors::paint_attr("fill", style.fill.as_deref().unwrap_or(usual));
        let to_px = |&(x, y): &(f64, f64)| (layout.xs(x, f), layout.ys(y, f));
        if let (Some(pie), PlotLayer::Bar { bars, .. }) = (&pie, layer) {
            pie.draw(out, i, bars, f);
            continue;
        }
        match layer {
            PlotLayer::Scatter { points, .. } => {
                let n = points.len();
                let (_, r, op, ring) = SCATTER_TIERS
                    .iter()
                    .copied()
                    .find(|t| n <= t.0)
                    .unwrap_or(SCATTER_TIERS[2]);
                let paint = markers(Some(op), ring);
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-scatter\" data-layer=\"{i}\" {paint}>"
                );
                for (k, p) in points.iter().enumerate() {
                    write_marker(out, (spec, symbol), i, k, to_px(p), r);
                }
                out.push_str("</g>");
            }
            PlotLayer::Line { points, .. } | PlotLayer::Lfit { points, .. } => {
                let kind = if matches!(layer, PlotLayer::Line { .. }) {
                    "line"
                } else {
                    "lfit"
                };
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-{kind}\" data-layer=\"{i}\" fill=\"none\" \
                     {stroke} stroke-width=\"{LINE_W}\" stroke-linejoin=\"round\" \
                     stroke-linecap=\"round\"{}>",
                    dash_attr(style)
                );
                if !points.is_empty() {
                    let px: Vec<(f64, f64)> = points.iter().map(to_px).collect();
                    let d = path_d_from(&px, &subpath_starts(spec, i));
                    let _ = write!(out, "<path d=\"{d}\"/>");
                }
                out.push_str("</g>");
            }
            PlotLayer::Connected { points, .. } => {
                let px: Vec<(f64, f64)> = points.iter().map(to_px).collect();
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-connected\" data-layer=\"{i}\" fill=\"none\" \
                     {stroke} stroke-width=\"{LINE_W}\" stroke-linejoin=\"round\" \
                     stroke-linecap=\"round\"{}>",
                    dash_attr(style)
                );
                if !px.is_empty() {
                    let d = path_d_from(&px, &subpath_starts(spec, i));
                    let _ = write!(out, "<path d=\"{d}\"/>");
                }
                out.push_str("</g>");
                let paint = markers(None, Some("1"));
                let _ = write!(
                    out,
                    "<g class=\"rs-connected-markers\" data-layer=\"{i}\" {paint}>"
                );
                for (k, &at) in px.iter().enumerate() {
                    write_marker(out, (spec, symbol), i, k, at, CONNECTED_R);
                }
                out.push_str("</g>");
            }
            PlotLayer::Bar { bars, .. } if layout.mode == Mode::CoefHorizontal => {
                // Horizontal bars (`graph hbar`): row `k` spans `k` to `k + 1`.
                let nser = if stacked { 1 } else { bar_layers.len().max(1) } as f64;
                let thick = (0.7 * layout.band / nser).floor().max(2.0);
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-bar\" data-layer=\"{i}\" {} {} \
                     stroke-width=\"1\" shape-rendering=\"crispEdges\">",
                    fill(tint(slot)),
                    colors::paint_attr("stroke", edge)
                );
                for &(pos, v) in bars {
                    let Some((cy, _, _)) = layout.categories.get(pos.max(0.0) as usize) else {
                        continue;
                    };
                    let place = (pos.fract() * nser).floor();
                    let off = thick * (place + 0.5) - thick * nser / 2.0;
                    let is_reversed = Scale::of(spec, 1).is_reversed;
                    let yc = if is_reversed { cy - off } else { cy + off };
                    let (xa, xb) = (layout.xs(0.0, f), layout.xs(v, f));
                    let _ = write!(
                        out,
                        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                        c(xa.min(xb).round() + 0.5),
                        c((yc - thick / 2.0).round() + 0.5),
                        c((xb.round() - xa.round()).abs()),
                        c(thick - 1.0)
                    );
                }
                out.push_str("</g>");
            }
            PlotLayer::Bar {
                bars, bar_width, ..
            } => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-bar\" data-layer=\"{i}\" {} {} \
                     stroke-width=\"1\" shape-rendering=\"crispEdges\">",
                    fill(tint(slot)),
                    colors::paint_attr("stroke", edge)
                );
                // `graph hbar, by()` draws them on their side.
                let on_side = spec.orientation == Orientation::Horizontal;
                let along = |v| {
                    if on_side {
                        layout.ys(v, f)
                    } else {
                        layout.xs(v, f)
                    }
                };
                let across = |v| {
                    if on_side {
                        layout.xs(v, f)
                    } else {
                        layout.ys(v, f)
                    }
                };
                for (k, &(v, height)) in bars.iter().enumerate() {
                    let side = if on_side {
                        layout.y_of(f)
                    } else {
                        layout.x_of(f)
                    };
                    let is_log = side.scale.is_log;
                    let width = match bar_width {
                        None if is_log => Some(layout.bar_gap),
                        width => *width,
                    };
                    let bw = match width {
                        Some(w) => along(v + w / 2.0) - along(v - w / 2.0),
                        None => {
                            let step = along(v + layout.bar_gap) - along(v);
                            BAR_WIDTH_RATIO * step
                        }
                    };
                    // On a log scale a number is not in the middle of its bar.
                    let middle = match width.filter(|_| is_log) {
                        Some(w) => (along(v + w / 2.0) + along(v - w / 2.0)) / 2.0,
                        None => along(v),
                    };
                    let bw = bw.abs().round().max(2.0);
                    let NumAxis { lo, hi, .. } = if on_side {
                        layout.x_of(f)
                    } else {
                        layout.y_of(f)
                    };
                    let (yv, y0) = (across(height), across(lo.max(0.0).min(*hi)));
                    let at = ((middle - bw / 2.0).round() + 0.5, bw - 1.0);
                    let bar = (yv.min(y0).round() + 0.5, (y0.round() - yv.round()).abs());
                    let [(x, width), (y, height)] = if on_side { [bar, at] } else { [at, bar] };
                    let _ = write!(
                        out,
                        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                        c(x),
                        c(y),
                        c(width),
                        c(height)
                    );
                    write_marker_label(out, spec, i, k, (along(v), yv), 0.0);
                }
                out.push_str("</g>");
            }
            PlotLayer::Rcap { intervals, .. }
                if style
                    .marker
                    .as_deref()
                    .is_some_and(|m| m.starts_with("rbar")) =>
            {
                let m = style.marker.as_deref().unwrap_or("rbar:0");
                let horiz = m.starts_with("rbar-h:");
                let bw_data = m
                    .split_once(':')
                    .and_then(|(_, v)| v.parse::<f64>().ok())
                    .unwrap_or(0.0);
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-rbar\" data-layer=\"{i}\" {} {} \
                     stroke-width=\"1\">",
                    fill(col),
                    colors::paint_attr("stroke", edge)
                );
                if horiz {
                    for &(v, lo, hi) in intervals {
                        let (top, h_px) = if bw_data > 0.0 {
                            let y1 = layout.ys(v - 0.5 * bw_data, f);
                            let y2 = layout.ys(v + 0.5 * bw_data, f);
                            let h = (y2 - y1).abs().max(1.5);
                            let ym = 0.5 * (y1 + y2);
                            (ym - 0.5 * h, h)
                        } else {
                            let yc = layout.ys(v, f);
                            (yc - 4.0, 8.0)
                        };
                        let (x1, x2) = (layout.xs(lo, f), layout.xs(hi, f));
                        let (left, w) = (x1.min(x2), (x2 - x1).abs().max(1.0));
                        let _ = write!(
                            out,
                            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                            c(left),
                            c(top),
                            c(w),
                            c(h_px)
                        );
                    }
                } else {
                    for &(v, lo, hi) in intervals {
                        let (left, w_px) = if bw_data > 0.0 {
                            let x1 = layout.xs(v - 0.5 * bw_data, f);
                            let x2 = layout.xs(v + 0.5 * bw_data, f);
                            let w = (x2 - x1).abs().max(1.5);
                            let xm = 0.5 * (x1 + x2);
                            (xm - 0.5 * w, w)
                        } else {
                            let xc = layout.xs(v, f);
                            (xc - 4.0, 8.0)
                        };
                        let (y1, y2) = (layout.ys(lo, f), layout.ys(hi, f));
                        let (top, h) = (y1.min(y2), (y2 - y1).abs().max(1.0));
                        let _ = write!(
                            out,
                            "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                            c(left),
                            c(top),
                            c(w_px),
                            c(h)
                        );
                    }
                }
                out.push_str("</g>");
            }
            PlotLayer::Rcap { intervals, .. } if style.marker.as_deref() == Some("rspike") => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-rspike\" data-layer=\"{i}\" {stroke} \
                     stroke-width=\"{RCAP_W}\" stroke-linecap=\"butt\"{}>",
                    dash_attr(style)
                );
                for &(v, lo, hi) in intervals {
                    let x = c(layout.xs(v, f));
                    let _ = write!(
                        out,
                        "<line x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\"/>",
                        c(layout.ys(lo, f)),
                        c(layout.ys(hi, f))
                    );
                }
                out.push_str("</g>");
            }
            PlotLayer::Rcap { intervals, .. } if style.marker.as_deref() == Some("rspike-h") => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-rspike\" data-layer=\"{i}\" {stroke} \
                     stroke-width=\"{RCAP_W}\" stroke-linecap=\"butt\"{}>",
                    dash_attr(style)
                );
                for &(v, lo, hi) in intervals {
                    let y = c(layout.ys(v, f));
                    let _ = write!(
                        out,
                        "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\"/>",
                        c(layout.xs(lo, f)),
                        c(layout.xs(hi, f))
                    );
                }
                out.push_str("</g>");
            }
            PlotLayer::Rcap { intervals, .. } if style.marker.as_deref() == Some("dropline") => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-dropline\" data-layer=\"{i}\"><g {stroke} \
                     stroke-width=\"{RCAP_W}\" stroke-linecap=\"butt\"{}>",
                    dash_attr(style)
                );
                for &(v, base, yval) in intervals {
                    let x = c(layout.xs(v, f));
                    let _ = write!(
                        out,
                        "<line x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\"/>",
                        c(layout.ys(base, f)),
                        c(layout.ys(yval, f))
                    );
                }
                let _ = write!(out, "</g><g {}>", markers(None, Some("1")));
                for (k, &(v, _base, yval)) in intervals.iter().enumerate() {
                    write_marker(out, (spec, symbol), i, k, to_px(&(v, yval)), CONNECTED_R);
                }
                out.push_str("</g></g>");
            }
            PlotLayer::Rcap { intervals, .. } if style.marker.as_deref() == Some("dropline-h") => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-dropline\" data-layer=\"{i}\"><g {stroke} \
                     stroke-width=\"{RCAP_W}\" stroke-linecap=\"butt\"{}>",
                    dash_attr(style)
                );
                for &(v, base, xval) in intervals {
                    let y = c(layout.ys(v, f));
                    let _ = write!(
                        out,
                        "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\"/>",
                        c(layout.xs(base, f)),
                        c(layout.xs(xval, f))
                    );
                }
                let _ = write!(out, "</g><g {}>", markers(None, Some("1")));
                for (k, &(v, _base, xval)) in intervals.iter().enumerate() {
                    write_marker(out, (spec, symbol), i, k, to_px(&(xval, v)), CONNECTED_R);
                }
                out.push_str("</g></g>");
            }
            PlotLayer::Rcap { intervals, .. } if style.marker.as_deref() == Some("horizontal") => {
                // A horizontal interval `(y, low, high)` (horizontal `marginsplot`).
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-rcap\" data-layer=\"{i}\" {stroke} \
                     stroke-width=\"{RCAP_W}\" stroke-linecap=\"butt\"{}>",
                    dash_attr(style)
                );
                for &(v, lo, hi) in intervals {
                    let y = layout.ys(v, f);
                    let (xlo, xhi) = (layout.xs(lo, f), layout.xs(hi, f));
                    let _ = write!(
                        out,
                        "<line x1=\"{a}\" y1=\"{y}\" x2=\"{b}\" y2=\"{y}\"/>\
                         <line x1=\"{a}\" y1=\"{t}\" x2=\"{a}\" y2=\"{u}\"/>\
                         <line x1=\"{b}\" y1=\"{t}\" x2=\"{b}\" y2=\"{u}\"/>",
                        y = c(y),
                        a = c(xlo),
                        b = c(xhi),
                        t = c(y - RCAP_HALF_CAP),
                        u = c(y + RCAP_HALF_CAP)
                    );
                }
                out.push_str("</g>");
            }
            PlotLayer::Rcap { intervals, .. }
                if style
                    .marker
                    .as_deref()
                    .is_some_and(|m| m.starts_with("capsym")) =>
            {
                // `rcapsym`: a spike with a marker at each end.
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-rcapsym\" data-layer=\"{i}\"><g {stroke} \
                     stroke-width=\"{RCAP_W}\" stroke-linecap=\"butt\"{}>",
                    dash_attr(style)
                );
                for &(v, lo, hi) in intervals {
                    let x = c(layout.xs(v, f));
                    let _ = write!(
                        out,
                        "<line x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\"/>",
                        c(layout.ys(lo, f)),
                        c(layout.ys(hi, f))
                    );
                }
                let paint = markers(None, Some("1"));
                let _ = write!(out, "</g><g {paint}>");
                for (k, &(v, lo, hi)) in intervals.iter().enumerate() {
                    for end in &[lo, hi][usize::from(lo == hi)..] {
                        write_marker(out, (spec, symbol), i, k, to_px(&(v, *end)), CONNECTED_R);
                    }
                }
                out.push_str("</g></g>");
            }
            PlotLayer::Rcap { intervals, .. } => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-rcap\" data-layer=\"{i}\" {stroke} \
                     stroke-width=\"{RCAP_W}\" stroke-linecap=\"butt\"{}>",
                    dash_attr(style)
                );
                for &(v, lo, hi) in intervals {
                    let x = layout.xs(v, f);
                    let (ylo, yhi) = (layout.ys(lo, f), layout.ys(hi, f));
                    let _ = write!(
                        out,
                        "<line x1=\"{x}\" y1=\"{a}\" x2=\"{x}\" y2=\"{b}\"/>\
                         <line x1=\"{l}\" y1=\"{a}\" x2=\"{r}\" y2=\"{a}\"/>\
                         <line x1=\"{l}\" y1=\"{b}\" x2=\"{r}\" y2=\"{b}\"/>",
                        x = c(x),
                        a = c(ylo),
                        b = c(yhi),
                        l = c(x - RCAP_HALF_CAP),
                        r = c(x + RCAP_HALF_CAP)
                    );
                }
                out.push_str("</g>");
            }
            PlotLayer::Rarea { intervals, .. } => {
                let _ = write!(out, "<g class=\"rs-layer rs-rarea\" data-layer=\"{i}\">");
                if !intervals.is_empty() {
                    // One closed polygon per subpath: along y1, back along y2.
                    let mut d = String::new();
                    for seg in subpath_segments(intervals, &subpath_starts(spec, i)) {
                        let upper: Vec<(f64, f64)> =
                            seg.iter().map(|&(x, a, _)| to_px(&(x, a))).collect();
                        let lower: Vec<(f64, f64)> =
                            seg.iter().rev().map(|&(x, _, b)| to_px(&(x, b))).collect();
                        let _ = write!(d, "{}", path_d(&upper));
                        for (x, y) in &lower {
                            let _ = write!(d, "L{} {}", c(*x), c(*y));
                        }
                        d.push('Z');
                    }
                    let band = match &style.fill {
                        Some(_) => fill(col),
                        None => format!("fill=\"{col}\" fill-opacity=\"{RIBBON_FILL_OPACITY}\""),
                    };
                    let line = style.outline.as_deref().filter(|line| *line != "none");
                    let line = line.map_or(String::new(), |line| {
                        format!(" {} stroke-width=\"1\"", colors::paint_attr("stroke", line))
                    });
                    let _ = write!(
                        out,
                        "<path class=\"rs-rarea-fill\" d=\"{d}\" {band}{line}/>"
                    );
                }
                out.push_str("</g>");
            }
            PlotLayer::Rline { intervals, .. } => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-rline\" data-layer=\"{i}\" fill=\"none\" \
                     {stroke} stroke-width=\"{AREA_LINE_W}\" stroke-linejoin=\"round\" \
                     stroke-linecap=\"round\"{}>",
                    dash_attr(style)
                );
                if !intervals.is_empty() {
                    let starts = subpath_starts(spec, i);
                    for pick in [
                        |t: &(f64, f64, f64)| (t.0, t.1),
                        |t: &(f64, f64, f64)| (t.0, t.2),
                    ] {
                        let px: Vec<(f64, f64)> =
                            intervals.iter().map(|t| to_px(&pick(t))).collect();
                        let _ = write!(out, "<path d=\"{}\"/>", path_d_from(&px, &starts));
                    }
                }
                out.push_str("</g>");
            }
            PlotLayer::Area {
                points, baseline, ..
            } => {
                let px: Vec<(f64, f64)> = points.iter().map(to_px).collect();
                let _ = write!(out, "<g class=\"rs-layer rs-area\" data-layer=\"{i}\">");
                if !px.is_empty() {
                    let starts = subpath_starts(spec, i);
                    let nodrop = area_nodropbase(spec, i);
                    let horiz = area_horizontal(spec, i);
                    let stroke_col = area_line_color(spec, i).unwrap_or(edge);
                    let stroke_w = style
                        .line_width
                        .unwrap_or_else(|| AREA_LINE_W.parse::<f64>().unwrap_or(1.5));
                    let fill_op_buf;
                    let fill_op: &str = match style.fill_opacity {
                        Some(op) => {
                            fill_op_buf = c(op);
                            &fill_op_buf
                        }
                        None => AREA_FILL_OPACITY,
                    };
                    // One closed polygon per subpath (a missing value splits the wash).
                    let mut bounds: Vec<usize> = std::iter::once(0)
                        .chain(starts.iter().copied().filter(|&k| k > 0 && k < px.len()))
                        .collect();
                    bounds.push(px.len());
                    let mut fill_d = String::new();
                    if nodrop {
                        for w in bounds.windows(2) {
                            let seg = &px[w[0]..w[1]];
                            if !seg.is_empty() {
                                let _ = write!(fill_d, "{}Z", path_d(seg));
                            }
                        }
                    } else if horiz {
                        let xb = c(layout.xs(*baseline, f));
                        for w in bounds.windows(2) {
                            let seg = &px[w[0]..w[1]];
                            if let (Some(first), Some(last)) = (seg.first(), seg.last()) {
                                let _ = write!(
                                    fill_d,
                                    "{}L{xb} {}L{xb} {}Z",
                                    path_d(seg),
                                    c(last.1),
                                    c(first.1)
                                );
                            }
                        }
                    } else {
                        let yb = c(layout.ys(*baseline, f));
                        for w in bounds.windows(2) {
                            let seg = &px[w[0]..w[1]];
                            if let (Some(first), Some(last)) = (seg.first(), seg.last()) {
                                let _ = write!(
                                    fill_d,
                                    "{}L{} {yb}L{} {yb}Z",
                                    path_d(seg),
                                    c(last.0),
                                    c(first.0)
                                );
                            }
                        }
                    }
                    if style.fill.as_deref().unwrap_or(col) != "none" {
                        let fill_rule = if nodrop { " fill-rule=\"evenodd\"" } else { "" };
                        let _ = write!(
                            out,
                            "<path class=\"rs-area-fill\" d=\"{fill_d}\" {}{fill_rule}/>",
                            match &style.fill {
                                Some(_) => fill(col),
                                None => format!("fill=\"{col}\" fill-opacity=\"{fill_op}\""),
                            }
                        );
                    }
                    if stroke_col != "none" && stroke_w > 0.0 {
                        let line_d = if nodrop {
                            fill_d
                        } else {
                            path_d_from(&px, &starts)
                        };
                        let _ = write!(
                            out,
                            "<path class=\"rs-area-line\" d=\"{line_d}\" fill=\"none\" \
                             {} stroke-width=\"{}\" \
                             stroke-linejoin=\"round\"{}/>",
                            colors::paint_attr("stroke", stroke_col),
                            c(stroke_w),
                            dash_attr(style)
                        );
                    }
                }
                out.push_str("</g>");
            }
            PlotLayer::Histogram { bins, scale, .. } => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-histogram\" data-layer=\"{i}\" {} {} \
                     stroke-width=\"1\" shape-rendering=\"crispEdges\">",
                    fill(tint(slot)),
                    colors::paint_attr("stroke", style.outline.as_deref().unwrap_or(HIST_STROKE))
                );
                for (k, bin) in bins.iter().enumerate() {
                    let (xa, xb) = (layout.xs(bin.start, f), layout.xs(bin.end, f));
                    let yh = layout.ys(bin_height(bin, *scale), f);
                    let start = match layout.y_of(f).scale.is_reversed {
                        true => layout.ys(0.0, f),
                        false => f.y1,
                    };
                    let _ = write!(
                        out,
                        "<rect x=\"{}\" y=\"{}\" width=\"{}\" height=\"{}\"/>",
                        c(xa.min(xb)),
                        c(yh.min(start)),
                        c((xb - xa).abs()),
                        c((start - yh).abs())
                    );
                    write_marker_label(out, spec, i, k, (0.5 * (xa + xb), yh), 0.0);
                }
                out.push_str("</g>");
            }
            PlotLayer::Binscatter { bins, fit_line, .. } => {
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-binscatter\" data-layer=\"{i}\">"
                );
                if let Some(fit) = fit_line
                    && !fit.is_empty()
                {
                    let px: Vec<(f64, f64)> = fit.iter().map(to_px).collect();
                    let _ = write!(
                        out,
                        "<path class=\"rs-binscatter-fit\" d=\"{}\" fill=\"none\" {stroke} \
                         stroke-width=\"{LINE_W}\" stroke-linejoin=\"round\" \
                         stroke-linecap=\"round\"{}/>",
                        path_d(&px),
                        dash_attr(style)
                    );
                }
                let paint = markers(None, Some("1"));
                let _ = write!(out, "<g class=\"rs-binscatter-bins\" {paint}>");
                for p in bins {
                    let (x, y) = to_px(p);
                    let _ = write!(
                        out,
                        "<circle cx=\"{}\" cy=\"{}\" r=\"{BINSCATTER_R}\"/>",
                        c(x),
                        c(y)
                    );
                }
                out.push_str("</g></g>");
            }
            PlotLayer::Coefplot { model, entries, .. } => {
                let k = i as f64;
                let kk = n_models as f64;
                let d = (0.62 * layout.band / kk).clamp(5.0, 9.0);
                let offset = if n_models == 1 {
                    0.0
                } else {
                    (k - (kk - 1.0) / 2.0) * d
                };
                let center = |e: &CoefEntry| -> Option<f64> {
                    let idx = row_index(spec, e)?;
                    layout.categories.get(idx).map(|(cpos, _, _)| cpos + offset)
                };
                let _ = write!(
                    out,
                    "<g class=\"rs-layer rs-coef\" data-layer=\"{i}\" data-model=\"{}\">",
                    esc(model)
                );
                let _ = write!(
                    out,
                    "<g {stroke} stroke-width=\"{COEF_CI_W}\" stroke-linecap=\"butt\"{}>",
                    dash_attr(style)
                );
                for e in entries {
                    let Some(pos) = center(e) else { continue };
                    let (Some(lo), Some(hi)) = (e.ci_low, e.ci_high) else {
                        continue;
                    };
                    let (a, b) = (layout.est(lo, f), layout.est(hi, f));
                    if layout.mode == Mode::CoefVertical {
                        let _ = write!(
                            out,
                            "<line x1=\"{p}\" y1=\"{}\" x2=\"{p}\" y2=\"{}\"/>",
                            c(a),
                            c(b),
                            p = c(pos)
                        );
                    } else {
                        let _ = write!(
                            out,
                            "<line x1=\"{}\" y1=\"{p}\" x2=\"{}\" y2=\"{p}\"/>",
                            c(a),
                            c(b),
                            p = c(pos)
                        );
                    }
                }
                out.push_str("</g>");
                let paint = markers(None, Some("1"));
                let _ = write!(out, "<g {paint}>");
                for e in entries {
                    let Some(pos) = center(e) else { continue };
                    let v = layout.est(e.estimate, f);
                    let (cx, cy) = if layout.mode == Mode::CoefVertical {
                        (pos, v)
                    } else {
                        (v, pos)
                    };
                    let _ = write!(
                        out,
                        "<circle cx=\"{}\" cy=\"{}\" r=\"{COEF_R}\"/>",
                        c(cx),
                        c(cy)
                    );
                }
                out.push_str("</g></g>");
            }
        }
    }
    out.push_str("</g>\n");
}

/// Category row of a coefplot entry (index into the `rows` metadata).
fn row_index(spec: &PlotSpec, e: &CoefEntry) -> Option<usize> {
    spec.metadata.get("rows")?.as_array()?.iter().position(|r| {
        r.get("kind").and_then(|k| k.as_str()) == Some("term")
            && r.get("term").and_then(|t| t.as_str()) == Some(e.term.as_str())
            && r.get("equation").and_then(|q| q.as_str()) == e.equation.as_deref()
    })
}

fn write_axes(out: &mut String, layout: &Layout) {
    for f in &layout.frames {
        let mut s = String::new();
        if let Some(cell) = &f.cell {
            cell.write_axes(&mut s, layout, f);
        }
        let has_x = f.has_x(layout);
        let has_y = f.has_y(layout);
        if has_y {
            let _ = write!(
                s,
                "<line x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\"/>",
                c(f.y0),
                c(f.y1 + 1.0),
                x = c(f.x0 - 0.5)
            );
        }
        if has_x {
            let _ = write!(
                s,
                "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\"/>",
                c(f.x0 - 1.0),
                c(f.x1),
                y = c(f.y1 + 0.5)
            );
        }
        if has_x && layout.mode != Mode::CoefVertical {
            for (v, _) in &layout.x_of(f).ticks {
                let x = c(half(layout.xs(*v, f)));
                let _ = write!(
                    s,
                    "<line x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\"/>",
                    c(f.y1 + 1.0),
                    c(f.y1 + 5.0)
                );
            }
        }
        if has_y && layout.mode != Mode::CoefHorizontal {
            for (v, _) in &layout.y_of(f).ticks {
                let y = c(half(layout.ys(*v, f)));
                let _ = write!(
                    s,
                    "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\"/>",
                    c(f.x0 - 5.0),
                    c(f.x0 - 1.0)
                );
            }
        }
        for (right, on_right) in layout.right_of(f) {
            // A spine with outward ticks.
            let x1 = f.x1 + right.offset;
            let _ = write!(
                s,
                "<line x1=\"{x}\" y1=\"{}\" x2=\"{x}\" y2=\"{}\"/>",
                c(f.y0),
                c(f.y1 + 1.0),
                x = c(x1 + 0.5)
            );
            for (v, _) in &right.axis.ticks {
                let y = c(half(on_right.ys(*v, f)));
                let _ = write!(
                    s,
                    "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\"/>",
                    c(x1 + 1.0),
                    c(x1 + 5.0)
                );
            }
        }
        let _ = writeln!(
            out,
            "<g class=\"rs-axes\" stroke=\"{SPINE}\" stroke-width=\"1\" \
             shape-rendering=\"crispEdges\">{s}</g>"
        );
    }
}

#[allow(clippy::too_many_lines)]
fn write_text(out: &mut String, spec: &PlotSpec, layout: &Layout) {
    let mut s = String::new();
    for (y, t) in &layout.titles {
        let _ = write!(
            s,
            "<text x=\"16\" y=\"{}\" font-size=\"15\" font-weight=\"700\" fill=\"{INK}\" \
             class=\"rs-title\">{}</text>",
            c(*y),
            esc(t)
        );
    }
    for (y, t) in &layout.subtitles {
        let _ = write!(
            s,
            "<text x=\"16\" y=\"{}\" font-size=\"12\" fill=\"{INK_2}\" \
             class=\"rs-subtitle\">{}</text>",
            c(*y),
            esc(t)
        );
    }
    for (y, t) in &layout.notes {
        let _ = write!(
            s,
            "<text x=\"16\" y=\"{}\" font-size=\"11\" fill=\"{INK_3}\" \
             class=\"rs-note\">{}</text>",
            c(*y),
            esc(t)
        );
    }
    for f in &layout.frames {
        if let Some(facet) = &f.facet {
            let _ = write!(
                s,
                "<text x=\"{}\" y=\"{}\" font-size=\"11\" font-weight=\"700\" fill=\"{INK}\" \
                 class=\"rs-facet\">{}</text>",
                c(f.x0),
                c(f.y0 - 7.0),
                esc(facet)
            );
        }
    }
    for f in &layout.frames {
        if let Some(cell) = &f.cell {
            cell.write_text(&mut s, layout, f);
        }
        if f.x_labels && f.has_x(layout) && layout.mode != Mode::CoefVertical {
            for (v, label) in &layout.x_of(f).ticks {
                let _ = write!(
                    s,
                    "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"11\" \
                     fill=\"{INK_2}\" class=\"rs-tick\">{}</text>",
                    c(half(layout.xs(*v, f))),
                    c(f.y1 + 19.0),
                    esc(label)
                );
            }
        }
        if f.y_labels && f.has_y(layout) && layout.mode != Mode::CoefHorizontal {
            for (v, label) in &layout.y_of(f).ticks {
                let _ = write!(
                    s,
                    "<text x=\"{}\" y=\"{}\" text-anchor=\"end\" font-size=\"11\" \
                     fill=\"{INK_2}\" class=\"rs-tick\">{}</text>",
                    c(f.x0 - 9.0),
                    c(layout.ys(*v, f).floor() + 4.0),
                    esc(label)
                );
            }
        }
        for (right, on_right) in layout.right_of(f) {
            for (v, label) in &right.axis.ticks {
                let _ = write!(
                    s,
                    "<text x=\"{}\" y=\"{}\" text-anchor=\"start\" font-size=\"11\" \
                     fill=\"{INK_2}\" class=\"rs-tick rs-tick-y2\">{}</text>",
                    c(f.x1 + right.offset + 9.0),
                    c(on_right.ys(*v, f).floor() + 4.0),
                    esc(label)
                );
            }
        }
        match layout.mode {
            Mode::CoefHorizontal => {
                for (yc, label, header) in &layout.categories {
                    let weight = if *header { " font-weight=\"700\"" } else { "" };
                    let class = if *header { "rs-equation" } else { "rs-term" };
                    let _ = write!(
                        s,
                        "<text x=\"{}\" y=\"{}\" text-anchor=\"end\" font-size=\"11\"{weight} \
                         fill=\"{INK}\" class=\"{class}\">{}</text>",
                        c(f.x0 - 9.0),
                        c(yc.floor() + 4.0),
                        esc(label)
                    );
                }
            }
            Mode::CoefVertical => {
                for (xc, label, _) in &layout.categories {
                    let y = c(f.y1 + 19.0);
                    if layout.rotate_terms {
                        let _ = write!(
                            s,
                            "<text x=\"{x}\" y=\"{y}\" text-anchor=\"end\" font-size=\"11\" \
                             fill=\"{INK}\" transform=\"rotate(-40 {x} {y})\" \
                             class=\"rs-term\">{}</text>",
                            esc(label),
                            x = c(*xc)
                        );
                    } else {
                        let _ = write!(
                            s,
                            "<text x=\"{}\" y=\"{y}\" text-anchor=\"middle\" font-size=\"11\" \
                             fill=\"{INK}\" class=\"rs-term\">{}</text>",
                            c(*xc),
                            esc(label)
                        );
                    }
                }
            }
            Mode::Cartesian => {}
        }
    }
    if let Some((x, y, t)) = &layout.x_title {
        let _ = write!(
            s,
            "<text x=\"{}\" y=\"{}\" text-anchor=\"middle\" font-size=\"12\" fill=\"{INK}\" \
             class=\"rs-xtitle\">{}</text>",
            c(*x),
            c(*y),
            esc(&t.replace('\n', " "))
        );
    }
    if let Some((x, y, t)) = &layout.y_title {
        let (x, y) = (c(*x), c(*y));
        let _ = write!(
            s,
            "<text x=\"{x}\" y=\"{y}\" text-anchor=\"middle\" font-size=\"12\" fill=\"{INK}\" \
             transform=\"rotate(-90 {x} {y})\" class=\"rs-ytitle\">{}</text>",
            esc(&t.replace('\n', " "))
        );
    }
    for (x, y, t) in layout.right.iter().filter_map(|r| r.title.as_ref()) {
        let (x, y) = (c(*x), c(*y));
        let _ = write!(
            s,
            "<text x=\"{x}\" y=\"{y}\" text-anchor=\"middle\" font-size=\"12\" fill=\"{INK}\" \
             transform=\"rotate(-90 {x} {y})\" class=\"rs-ytitle rs-y2title\">{}</text>",
            esc(&t.replace('\n', " "))
        );
    }
    let _ = spec;
    let _ = writeln!(out, "<g class=\"rs-text\">{s}</g>");
}

fn write_legend(out: &mut String, layout: &Layout) {
    write_legend_items(out, &layout.legend, layout.legend_top, 0.0);
}

/// Legend items placed by [`place_legend`], their first row at `top`, shifted right by `dx`.
fn write_legend_items(out: &mut String, items: &[LegendItem], legend_top: f64, dx: f64) {
    if items.is_empty() {
        return;
    }
    let mut s = String::new();
    for item in items {
        let top = legend_top + item.row as f64 * (LEG_ROW + LEG_ROW_GAP);
        let ym = top + 8.0;
        let x = item.x + dx;
        s.push_str("<g class=\"rs-legend-item\">");
        if item.more {
            let _ = write!(
                s,
                "<text x=\"{}\" y=\"{}\" font-size=\"11\" fill=\"{INK_3}\" \
                 class=\"rs-legend-label\">{}</text></g>",
                c(x),
                c(top + 12.0),
                esc(&item.label)
            );
            continue;
        }
        let style = &item.style;
        let col = style.color.as_deref().unwrap_or_else(|| color(item.slot));
        let edge = colors::paint_attr("stroke", style.outline.as_deref().unwrap_or(col));
        let stroke = colors::paint_attr("stroke", col);
        let fill = |usual| colors::paint_attr("fill", style.fill.as_deref().unwrap_or(usual));
        let dash = dash_attr(style);
        match item.shape {
            KeyShape::Nothing => {}
            KeyShape::Marker => {
                let paint = colors::marker_attrs(style, col, None, None, item.symbol.look);
                (item.symbol).draw(&mut s, (x + 5.0, ym), "4", &format!(" {paint}"));
            }
            KeyShape::Line => {
                let _ = write!(
                    s,
                    "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\" {stroke} \
                     stroke-width=\"2\" stroke-linecap=\"round\"{dash}/>",
                    c(x),
                    c(x + 18.0),
                    y = c(ym)
                );
            }
            KeyShape::Connected => {
                let y = c(ym);
                let _ = write!(
                    s,
                    "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\" {stroke} \
                     stroke-width=\"2\"{dash}/>",
                    c(x),
                    c(x + 18.0)
                );
                let edge = style.outline.as_deref().unwrap_or("none");
                if edge != "none" || style.fill.as_deref() != Some("none") {
                    let look = item.symbol.look;
                    let paint = colors::marker_attrs(style, col, None, Some("1"), look);
                    (item.symbol).draw(&mut s, (x + 9.0, ym), "3", &format!(" {paint}"));
                }
            }
            KeyShape::Bar => {
                let _ = write!(
                    s,
                    "<rect x=\"{}\" y=\"{}\" width=\"10\" height=\"10\" {} {edge} \
                     stroke-width=\"1\"/>",
                    c(x),
                    c(ym - 5.0),
                    fill(tint(item.slot))
                );
            }
            KeyShape::Area => {
                let op_buf;
                let op: &str = match style.fill_opacity {
                    Some(v) => {
                        op_buf = c(v);
                        &op_buf
                    }
                    None => AREA_FILL_OPACITY,
                };
                if style.fill.is_some() {
                    let _ = write!(
                        s,
                        "<rect x=\"{}\" y=\"{}\" width=\"12\" height=\"10\" {} {edge} \
                         stroke-width=\"0.75\"/>",
                        c(x),
                        c(ym - 5.0),
                        fill(col)
                    );
                } else if style.fill_opacity.is_some_and(|v| v >= 0.99) {
                    let edge = match style.outline {
                        Some(_) => edge,
                        None => format!("stroke=\"{SPINE}\""),
                    };
                    let _ = write!(
                        s,
                        "<rect x=\"{}\" y=\"{y}\" width=\"12\" height=\"10\" fill=\"{col}\" \
                         {edge} stroke-width=\"0.75\"/>",
                        c(x),
                        y = c(ym - 5.0)
                    );
                } else {
                    let _ = write!(
                        s,
                        "<rect x=\"{}\" y=\"{y}\" width=\"12\" height=\"10\" fill=\"{col}\" \
                         fill-opacity=\"{op}\"/><line x1=\"{}\" y1=\"{y}\" \
                         x2=\"{}\" y2=\"{y}\" {edge} stroke-width=\"1.5\"/>",
                        c(x),
                        c(x),
                        c(x + 12.0),
                        y = c(ym - 5.0)
                    );
                }
            }
            KeyShape::Ribbon => {
                let _ = write!(
                    s,
                    "<rect x=\"{}\" y=\"{}\" width=\"12\" height=\"10\" {}/>",
                    c(x),
                    c(ym - 5.0),
                    match (&style.fill, &style.outline) {
                        (Some(_), None) => fill(col),
                        (Some(_), Some(_)) => format!("{} {edge} stroke-width=\"0.75\"", fill(col)),
                        (None, given) => {
                            let line = given.as_ref().map_or("", |_| edge.as_str());
                            format!("fill=\"{col}\" fill-opacity=\"{RIBBON_FILL_OPACITY}\" {line}")
                                .trim_end()
                                .to_string()
                        }
                    }
                );
            }
            KeyShape::Rcap => {
                // Bars have the colors of areas, the other ranges that of a line or of their markers.
                let is_bar = style.marker.as_deref().unwrap_or("").starts_with("rbar");
                let own = [style.outline.as_deref(), style.fill.as_deref()];
                let line = Some(col).filter(|_| !is_bar);
                let usual = Some(col).filter(|_| style.fill.is_none());
                let all = [line, own[0], own[1], usual].into_iter().flatten();
                let mut seen = all.filter(|color| *color != "none");
                let edge = colors::paint_attr("stroke", seen.next().unwrap_or("none"));
                let _ = write!(
                    s,
                    "<line x1=\"{a}\" y1=\"{y}\" x2=\"{b}\" y2=\"{y}\" {edge} \
                     stroke-width=\"1.25\"/><line x1=\"{a}\" y1=\"{t}\" x2=\"{a}\" y2=\"{u}\" \
                     {edge} stroke-width=\"1.25\"/><line x1=\"{b}\" y1=\"{t}\" \
                     x2=\"{b}\" y2=\"{u}\" {edge} stroke-width=\"1.25\"/>",
                    a = c(x),
                    b = c(x + 18.0),
                    y = c(ym),
                    t = c(ym - 3.0),
                    u = c(ym + 3.0)
                );
            }
            KeyShape::Coef => {
                let _ = write!(
                    s,
                    "<line x1=\"{}\" y1=\"{y}\" x2=\"{}\" y2=\"{y}\" {stroke} \
                     stroke-width=\"1.5\"{dash}/><circle cx=\"{}\" cy=\"{y}\" r=\"3.5\" \
                     {} stroke=\"{CANVAS}\" stroke-width=\"1\"/>",
                    c(x),
                    c(x + 18.0),
                    c(x + 9.0),
                    fill(col),
                    y = c(ym)
                );
            }
        }
        let _ = write!(
            s,
            "<text x=\"{}\" y=\"{}\" font-size=\"11\" fill=\"{INK_2}\" \
             class=\"rs-legend-label\">{}</text></g>",
            c(x + item.shape.width() + LEG_KEY_GAP),
            c(top + 12.0),
            esc(&item.label)
        );
    }
    let _ = writeln!(out, "<g class=\"rs-legend\">{s}</g>");
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A panel of `by()` fits its own rows, for the line and for the band: the numbers are those of
    /// a graph of this group alone.
    #[test]
    fn a_panel_has_the_fits_of_its_group_alone() {
        let mut session = StataSession::new(std::env::temp_dir());
        let data = "quietly set obs 900
gen g = 1 + mod(_n * 7, 3)
gen double x = mod(_n * 7919, 1009) / 100
gen double y = cond(mod(_n, 11), g * x + mod(_n * 104729, 997) / 100, .)
gen w = 1 + mod(_n, 4)
";
        session.run_script(data).unwrap();
        let mut numbers = |command: &str| -> Vec<Vec<String>> {
            session.run_script(command).unwrap();
            let plot = serde_json::to_value(session.displayed_plot().unwrap()).unwrap();
            let layers = plot["layers"].as_array().unwrap();
            let points = layers.iter().map(|layer| {
                let mut found = Vec::new();
                all_numbers(layer, &mut found);
                found
            });
            points.collect()
        };
        for plot in [
            "lpolyci y x [aw=w]",
            "lpolyci y x, degree(1)",
            "lfitci y x",
            "qfitci y x",
            "qfitci y x, estopts(vce(hc2 w))",
            "kdensity x",
        ] {
            let comma = if plot.contains(',') { "" } else { "," };
            let panels = numbers(&format!("twoway {plot}{comma} by(g)"));
            for g in 1..=3 {
                let (command, options) = plot.split_once(',').unwrap_or((plot, ""));
                let (command, weight) = command.split_once(" [").unwrap_or((command, ""));
                let weight = if weight.is_empty() { "" } else { "[aw=w]" };
                let alone = format!("twoway {command} if g == {g} {weight}, {options}");
                for layer in numbers(&alone) {
                    assert!(!layer.is_empty(), "{alone}");
                    assert!(panels.contains(&layer), "{plot}: group {g}");
                }
            }
        }
    }

    /// The numbers with digits behind the point in a part of a drawing, as they are written.
    fn all_numbers(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::Number(number) if !number.is_i64() => found.push(number.to_string()),
            serde_json::Value::Array(values) => values.iter().for_each(|v| all_numbers(v, found)),
            serde_json::Value::Object(parts) => parts.values().for_each(|v| all_numbers(v, found)),
            _ => {}
        }
    }

    #[test]
    fn rows_are_grouped_by_the_values_that_a_graph_shows() {
        let mut session = StataSession::new(std::env::temp_dir());
        session
            .run_script(
                "quietly set obs 240
gen g = cond(mod(_n, 9) == 0, .b, cond(mod(_n, 5) == 0, ., mod(_n * 7, 4) / 2 - 1))
gen s = cond(mod(_n, 2), char(200), char(201)) + string(mod(_n, 3))
quietly replace s = \"\" if mod(_n, 7) == 0
gen strL t = s
",
            )
            .unwrap();
        let eligible: Vec<bool> = (0..240).map(|r| r % 11 != 3).collect();
        for names in [vec!["g"], vec!["s"], vec!["t"], vec!["g", "s"], vec![]] {
            let vars: Vec<String> = names.iter().map(ToString::to_string).collect();
            let columns: Vec<Vec<KeyAtom>> = (vars.iter())
                .map(|v| key_column(&session, v).unwrap())
                .collect();
            for keep_missing in [false, true] {
                let mut expected: Vec<Group> = Vec::new();
                for r in (0..240).filter(|&r| eligible[r]) {
                    let key: Vec<KeyAtom> = columns.iter().map(|c| c[r].clone()).collect();
                    if !keep_missing && key.iter().any(KeyAtom::is_missing) {
                        continue;
                    }
                    match expected.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, rows)) => rows.push(r),
                        None => expected.push((key, vec![r])),
                    }
                }
                expected.sort_by(|a, b| cmp_keys(&a.0, &b.0));
                let groups = group_rows(&session, &vars, &eligible, keep_missing).unwrap();
                assert_eq!(groups, expected, "{names:?}, missing {keep_missing}");
            }
        }
        let texts = group_rows(&session, &["s".to_string()], &eligible, false).unwrap();
        assert_eq!(texts.len(), 3, "char(200) and char(201) show the same text");

        // The groups of `absorb()`: one number per group of the rows asked for, without gaps.
        for names in [vec!["g"], vec!["s"], vec!["g", "s"], vec![]] {
            let vars: Vec<String> = names.iter().map(ToString::to_string).collect();
            let mut absorbed = AbsorbedGroups::new(&session, &vars).unwrap();
            for step in [1, 3, 40] {
                let rows: Vec<usize> = (0..240)
                    .filter(|r| r % step == 0 && absorbed.codes[*r].is_some())
                    .collect();
                let chosen: Vec<bool> = (0..240).map(|r| r % step == 0).collect();
                let mut expected = vec![usize::MAX; 240];
                let groups = group_rows(&session, &vars, &chosen, false).unwrap();
                for (_, members) in &groups {
                    members.iter().for_each(|&r| expected[r] = members[0]);
                }
                let numbers = absorbed.of_rows(&rows);
                assert_eq!(numbers.iter().max(), Some(&(groups.len() - 1)), "{names:?}");
                assert_eq!(
                    rows.len(),
                    groups.iter().map(|(_, m)| m.len()).sum::<usize>()
                );
                for (&row, &number) in rows.iter().zip(&numbers) {
                    let first = numbers.iter().position(|n| *n == number).unwrap();
                    assert_eq!(rows[first], expected[row], "{names:?} {row}");
                }
            }
        }
        let err = group_rows(&session, &["nosuch".to_string()], &eligible, false).unwrap_err();
        assert_eq!(err.rc(), 111);
    }

    #[test]
    fn unimplemented_graph_families_keep_the_distinct_graphics_diagnostic() {
        let mut session = StataSession::new(std::env::temp_dir());
        let (rest, shown) = ("describe", "graph describe");
        let err = exec_graph(&mut session, rest).unwrap_err();
        assert_eq!(err.rc(), GRAPHICS_STUB_RC);
        assert!(
            err.to_string()
                .starts_with(&format!("{GRAPHICS_STUB_MESSAGE}: {shown}")),
            "{err}"
        );
    }

    #[test]
    fn a_leading_tilde_is_the_home_folder() {
        let home = Some(std::ffi::OsStr::new("/home/u/"));
        for (raw, unix, windows) in [
            ("~", "/home/u/", "/home/u/"),
            ("~/", "/home/u/", "/home/u/"),
            ("~/sub/a.dta", "/home/u/sub/a.dta", "/home/u/sub/a.dta"),
            ("~\\sub\\a.dta", "~\\sub\\a.dta", "/home/u\\sub\\a.dta"),
            ("~other/a.dta", "~other/a.dta", "~other/a.dta"),
            ("./~/a.dta", "./~/a.dta", "./~/a.dta"),
            ("a~b", "a~b", "a~b"),
            ("", "", ""),
        ] {
            assert_eq!(expand_tilde(raw, home, false), unix, "{raw}");
            assert_eq!(expand_tilde(raw, home, true), windows, "{raw}");
            for none in [None, Some(std::ffi::OsStr::new(""))] {
                assert_eq!(expand_tilde(raw, none, true), raw);
            }
        }
    }

    #[test]
    fn export_path_infers_svg_and_respects_confinement() {
        let root = tempfile::tempdir().unwrap();
        let mut session = StataSession::new(root.path());
        assert!(
            graph_export_path(&session, "fig")
                .unwrap()
                .ends_with("fig.svg")
        );
        assert!(
            graph_export_path(&session, ".svg")
                .unwrap()
                .ends_with(".svg")
                && !graph_export_path(&session, ".svg")
                    .unwrap()
                    .ends_with(".svg.svg")
        );
        assert!(
            graph_export_path(&session, "sub/.svg")
                .unwrap()
                .ends_with("sub/.svg")
        );
        session.set_workspace_policy(
            crate::session::WorkspaceRootPolicy::confined(root.path()).unwrap(),
        );
        assert!(
            graph_export_path(&session, "out/fig.png")
                .unwrap()
                .ends_with("out/fig.png")
        );
        let err = graph_export_path(&session, "../escape").unwrap_err();
        assert_eq!(err.rc(), crate::session::WORKSPACE_DENIED_RC);
        assert!(
            err.to_string()
                .contains(crate::session::WORKSPACE_DENIED_PREFIX)
        );
    }

    #[test]
    fn tick_chooser_follows_the_one_two_five_ladder() {
        let ts = choose_ticks(1760.0, 4840.0, 6).unwrap();
        assert_eq!(
            ts.values(),
            vec![2000.0, 2500.0, 3000.0, 3500.0, 4000.0, 4500.0]
        );
        let ts = choose_ticks(-0.43, 0.61, 6).unwrap();
        assert_eq!(ts.decimals(), 1);
        let axis = num_axis_from(-0.43, 0.61, Some(ts), None);
        let labels: Vec<&str> = axis.ticks.iter().map(|(_, l)| l.as_str()).collect();
        assert_eq!(
            labels,
            ["\u{2212}0.4", "\u{2212}0.2", "0.0", "0.2", "0.4", "0.6"]
        );
        assert_eq!(format_tick(12_500.0, 0, true), "12,500");
        assert_eq!(format_tick(-0.0, 1, false), "0.0");
        assert_eq!(next_step(5, -1), (1, 0));
    }

    #[test]
    fn text_width_uses_the_helvetica_advance_table() {
        assert_eq!(text_width("30", 11.0, false), 13.0);
        assert_eq!(text_width("Domestic", 11.0, false), 48.0);
        assert_eq!(c(-0.001), "0");
        assert_eq!(c(12.3456), "12.35");
        assert_eq!(c(7.0), "7");
    }

    #[test]
    fn xtile_matches_the_stata_percentile_rule() {
        // n = 10, 4 groups: cut 1 at P = 2.5 -> x(3); cut 2 at P = 5 -> mean of x(5), x(6).
        let v: Vec<f64> = (1..=10).map(f64::from).collect();
        assert_eq!(xtile(&v, 4), vec![0, 0, 0, 1, 1, 2, 2, 2, 3, 3]);
        assert_eq!(default_bin_count(1000.0), 29);
        assert_eq!(default_bin_count(50.0), 7);
    }

    /// The `binscatter` review design: `a = ceil(_n/2)`, `b = floor(_n/2)` chain all 400 rows
    /// into one connected two-way component (the slowest case for alternating projections).
    fn chained_design() -> (Vec<usize>, Vec<usize>, Vec<f64>) {
        let a: Vec<usize> = (1..=400usize).map(|i| i.div_ceil(2) - 1).collect();
        let b: Vec<usize> = (1..=400usize).map(|i| i / 2).collect();
        let x: Vec<f64> = b.iter().map(|&v| v as f64).collect();
        (a, b, x)
    }

    /// RMS deviation of `v` from its mean.
    fn rms_deviation(v: &[f64]) -> f64 {
        let mean = v.iter().sum::<f64>() / v.len() as f64;
        (v.iter().map(|x| (x - mean) * (x - mean)).sum::<f64>() / v.len() as f64).sqrt()
    }

    #[test]
    fn fixed_effect_solver_converges_on_a_chained_two_way_design() {
        let (a, b, x) = chained_design();
        // x = b and y = 2 b lie in the span of the b dummies: the true residuals are zero.
        let mut cols = vec![x.clone(), x.iter().map(|v| 2.0 * v).collect()];
        let (iterations, scales) =
            demean_fixed_effects_capped(&mut cols, &[a.clone(), b.clone()], FE_MAX_ITERATIONS)
                .unwrap();
        assert!(iterations < FE_MAX_ITERATIONS, "{iterations}");
        // Rounding noise, far below the floating-point noise scale of the columns (max 400).
        let worst = cols.iter().flatten().fold(0.0_f64, |m, v| m.max(v.abs()));
        assert!(
            worst < COLLINEAR_NOISE * 200.0,
            "residual {worst:e} after {iterations} iterations"
        );
        assert_eq!(zero_collinear(&mut cols, &scales), [true, true]);
        assert!(cols.iter().flatten().all(|v| *v == 0.0));

        // Capped below what the design needs: r(430), never unconverged residuals.
        // Use `a + b` so neither single effect alone absorbs the column.
        let ab: Vec<f64> = a
            .iter()
            .zip(&b)
            .map(|(&ai, &bi)| (ai + bi) as f64)
            .collect();
        let mut capped = vec![ab];
        let err = demean_fixed_effects_capped(&mut capped, &[a, b], 5).unwrap_err();
        assert_eq!(err.rc(), 430, "{err}");
    }

    #[test]
    fn fixed_effect_solver_converges_on_large_unbalanced_designs() {
        // 200k rows, large groups and a big mean: the rounding floor of a group mean is far
        // above machine epsilon, which must not turn a converged solve into r(430).
        let n = 200_000usize;
        let mut state = 99_u64;
        let mut draw = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let a: Vec<usize> = (0..n).map(|_| (draw() * draw() * 40.0) as usize).collect();
        let b: Vec<usize> = (0..n).map(|i| (i * 7919) % 31).collect();
        let c: Vec<usize> = (0..n).map(|_| (draw() * 5.0) as usize).collect();
        let y: Vec<f64> = (0..n)
            .map(|i| 1e7 + 3.0 * a[i] as f64 - b[i] as f64 + 0.5 * c[i] as f64 + draw())
            .collect();
        let scale = rms_deviation(&y);
        let mut cols = vec![y];
        let fes = [a, b, c];
        let (iterations, _) = demean_fixed_effects_capped(&mut cols, &fes, FE_MAX_ITERATIONS)
            .unwrap_or_else(|e| panic!("{e}"));
        for codes in &fes {
            let fe = FixedEffect::new(codes);
            assert!(
                fe.max_abs_mean(&cols[0]) <= FE_TOLERANCE * scale,
                "after {iterations} iterations"
            );
        }
    }

    #[test]
    fn fixed_effect_solver_needs_about_one_iteration_per_chain_level() {
        // Blocks of 4 rows chained by a half-block offset: a 1000-level chain. Conjugate
        // gradient without restarts terminates after about one iteration per level; restarting
        // it every few dozen iterations exhausted the 16,000-iteration cap on such designs.
        let n = 4000usize;
        let c: Vec<usize> = (0..n).map(|i| i / 4).collect();
        let d: Vec<usize> = (0..n).map(|i| (i + 2) / 4).collect();
        let y: Vec<f64> = (0..n)
            .map(|i| 1e6 + ((i * 7) % 11) as f64 + (d[i] as f64).sqrt())
            .collect();
        let scale = rms_deviation(&y);
        let mut cols = vec![y];
        let (iterations, _) =
            demean_fixed_effects_capped(&mut cols, &[c.clone(), d.clone()], FE_MAX_ITERATIONS)
                .unwrap_or_else(|e| panic!("{e}"));
        assert!(iterations < 1_500, "{iterations} iterations");
        for codes in [&c, &d] {
            assert!(FixedEffect::new(codes).max_abs_mean(&cols[0]) <= FE_TOLERANCE * scale);
        }
    }

    #[test]
    fn fixed_effect_solver_matches_the_exact_dummy_projection() {
        // Two crossed effects (17 and 11 levels, unbalanced) on 300 rows; the exact residual is
        // the projection off every dummy column (Gram-Schmidt, which drops the redundant one).
        let mut state = 12_345_u64;
        let mut draw = || {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            (state >> 11) as f64 / (1u64 << 53) as f64
        };
        let n = 300;
        let a: Vec<usize> = (0..n).map(|_| (draw() * 17.0) as usize).collect();
        let b: Vec<usize> = (0..n).map(|_| (draw() * draw() * 11.0) as usize).collect();
        let y: Vec<f64> = (0..n)
            .map(|i| 1e3 + 5.0 * a[i] as f64 - 3.0 * b[i] as f64 + draw())
            .collect();
        let mut dummies: Vec<Vec<f64>> = Vec::new();
        for (codes, levels) in [(&a, 17), (&b, 11)] {
            for g in 0..levels {
                dummies.push(codes.iter().map(|&c| f64::from(u8::from(c == g))).collect());
            }
        }
        let mut exact = vec![y.clone()];
        project_out(&mut exact, &dummies);
        let mut solved = vec![y];
        demean_fixed_effects(&mut solved, &[a, b]).unwrap();
        for (s, e) in solved[0].iter().zip(&exact[0]) {
            assert!((s - e).abs() < 1e-9, "{s} vs {e}");
        }
    }

    #[test]
    fn fixed_effect_residuals_do_not_depend_on_absorbed_offsets() {
        // x = 1e10 a + mod(_n, 2) with a = (_n > 2) keeps residuals of +-0.5.
        let a = vec![0, 0, 1, 1];
        let x: Vec<f64> = (1..=4u8)
            .map(|n| 1e10 * f64::from(u8::from(n > 2)) + f64::from(n % 2))
            .collect();
        let mut cols = vec![x.clone()];
        let scales = demean_fixed_effects(&mut cols, std::slice::from_ref(&a)).unwrap();
        assert_eq!(cols[0], [0.5, -0.5, 0.5, -0.5]);
        assert_eq!(zero_collinear(&mut cols, &scales), [false]);

        // Adding a 1e12 constant to sparse indicator u must keep within variation.
        let n = 512usize;
        let a512: Vec<usize> = (1..=n).map(|i| usize::from(i > 256)).collect();
        let x512: Vec<f64> = (1..=n)
            .map(|i| 1e12 + f64::from(u8::from(i % 256 == 0)))
            .collect();
        let mut cols512 = vec![x512];
        let scales512 = demean_fixed_effects(&mut cols512, std::slice::from_ref(&a512)).unwrap();
        assert_eq!(zero_collinear(&mut cols512, &scales512), [false]);

        // Two crossed effects: the residual of 1e10 a + u is the residual of u.
        let a: Vec<usize> = (0..12).map(|i| i / 4).collect();
        let b: Vec<usize> = (0..12).map(|i| i % 3).collect();
        let u: Vec<f64> = (0..12).map(|i| ((i * 7) % 5) as f64).collect();
        let x: Vec<f64> = a
            .iter()
            .zip(&u)
            .map(|(&g, v)| 1e10 * g as f64 + v)
            .collect();
        let mut exact = vec![u];
        demean_fixed_effects(&mut exact, &[a.clone(), b.clone()]).unwrap();
        let mut solved = vec![x.clone()];
        let solved_scales = demean_fixed_effects(&mut solved, &[a, b]).unwrap();
        assert!(max_abs(&exact[0]) > 0.1);
        for (s, e) in solved[0].iter().zip(&exact[0]) {
            assert!((s - e).abs() < 1e-9, "{s} vs {e}");
        }
        assert_eq!(zero_collinear(&mut solved, &solved_scales), [false]);
    }

    #[test]
    fn clock_position_reads_hours_and_place_names() {
        for (text, hour) in [
            ("0", Some(0)),
            (" 6 ", Some(6)),
            ("12", Some(12)),
            ("\" 6 \"", Some(6)),
            ("", None),
            (" ", None),
            ("c", Some(0)),
            ("cent", Some(0)),
            ("bot", Some(6)),
            ("l", Some(9)),
            ("right", Some(3)),
            ("\"left bottom\"", Some(6)),
            ("right left", Some(9)),
            ("left center", Some(0)),
            ("top left", Some(12)),
            ("3 left", Some(9)),
            ("b x", Some(6)),
            ("13", Some(12)),
            ("06", Some(12)),
            ("6.", Some(12)),
            ("3 6", Some(12)),
            ("s", Some(12)),
            ("ne", Some(12)),
            ("Left", Some(12)),
            ("bottoms", Some(12)),
        ] {
            assert_eq!(clock_position(text).unwrap(), hour, "{text:?}");
        }
        for text in ["3,", "3, 6", "(3)", "6(3)"] {
            assert!(clock_position(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn recast_words_are_lower_case_and_fall_back_to_markers() {
        for (word, view) in [
            ("sc", TwKind::Scatter),
            ("li", TwKind::Line),
            ("co", TwKind::Connected),
            ("conn", TwKind::Connected),
            ("bar", TwKind::Bar),
            ("LINE", TwKind::Scatter),
            ("l", TwKind::Scatter),
            ("ar", TwKind::Scatter),
            ("rarea", TwKind::Scatter),
        ] {
            assert!(recast_yx_view(word, "").unwrap() == view, "{word}");
        }
    }

    /// Bars of `twoway__histogram_gen` in Stata 19.5 when `start()` is just above the minimum.
    #[test]
    fn histogram_start_just_above_the_minimum() {
        let bars = |values: &[f64], opts: HistogramOptions| {
            let sample: Vec<(f64, f64)> = values.iter().map(|v| (*v, 1.0)).collect();
            let grid = HistogramGrid::new(&sample, &opts).ok()?;
            let bars = grid.bins(&sample);
            Some(bars.iter().map(|b| (b.start, b.count)).collect::<Vec<_>>())
        };
        let start = |start: f64| HistogramOptions {
            start: Some(start),
            ..HistogramOptions::default()
        };
        let halves = [0.0, 0.0, 0.0, 0.5, 1.0, 1.5];
        let wide = HistogramOptions {
            width: Some(0.5),
            ..start(5e-6)
        };
        let expected = vec![(5e-6, 4), (0.5 + 5e-6, 1), (1.0 + 5e-6, 1)];
        assert_eq!(bars(&halves, wide), Some(expected));
        let two = HistogramOptions {
            bins: Some(2),
            ..start(5.00001)
        };
        assert_eq!(bars(&[5.0; 4], two), Some(vec![(5.00001, 4)]));
        assert_eq!(bars(&[5.0; 4], start(5.0001)), None);
    }

    #[test]
    fn histogram_text_round_keeps_13_digits_or_9_in_exponential_notation() {
        for (v, rounded) in [
            (0.15 - 0.01, 0.14),
            (-0.150_000_005_960_464_48, -0.150_000_005_960_5),
            (0.100_000_001_490_116_12, 0.100_000_001_490_1),
            (1.234_567_890_123_456_7, 1.234_567_890_123),
            (123.456_787_109_375, 123.456_787_109_4),
            (0.000_123_456_789_012_345_67, 0.000_123_456_789),
            (6_172_839_450_617.283, 6_172_839_450_617.0),
            (12_345_678_901_234.566, 1.234_567_89e13),
            (1.234_567_890_123_456_8e-5, 1.234_567_89e-5),
            // An exact tie rounds away from zero.
            (-4_938_271_605_000_000.0, -4.938_271_61e15),
            (0.999_999_999_999_999_9, 1.0),
            (0.0, 0.0),
        ] {
            assert_eq!(histogram_text_round(v), rounded, "{v:e}");
        }
    }

    #[test]
    fn term_flags_detect_base_and_omitted_stripes() {
        assert_eq!(term_flags("1b.g"), (true, false));
        assert_eq!(term_flags("1bn.g"), (false, false));
        assert_eq!(term_flags("o.x"), (false, true));
        assert_eq!(term_flags("1b.g#co.x"), (true, true));
        assert_eq!(term_flags("2.g#c.x"), (false, false));
        assert!(coef_pattern_matches("*.g", "", "2.g"));
        assert!(coef_pattern_matches("_cons", "", "_cons"));
        assert!(!coef_pattern_matches("x", "", "x2"));
    }

    #[test]
    fn wave2b_p1_13_graphics_structure_and_svg_checks() {
        let mut s = StataSession::new(".");
        s.run_script(
            r#"
clear
set obs 20
gen double x = _n
gen double y = x * x - 8 * x + 20
gen double z = 2 * x + 1
gen double y2 = y + 3
gen double x2 = x + 1
gen int g = cond(_n <= 5, 1, cond(_n <= 10, 2, cond(_n <= 15, 10, 11)))
label define gl 1 "One" 2 "Two" 10 "Ten" 11 "Eleven"
label values g gl
"#,
        )
        .unwrap();

        // 1. mband / mspline default bands round(min(sqrt(N), 10*log10(N))) and n(#) -> n+1 intervals.
        s.run_script("twoway mband y x, nodraw\n").unwrap();
        let mband_def = s.plots().last().unwrap().clone();
        let PlotLayer::Line {
            points: def_pts, ..
        } = &mband_def.layers[0]
        else {
            panic!("mband should produce Line layer");
        };
        assert_eq!(
            def_pts.len(),
            4,
            "mband default at N=20 is round(sqrt(20))=4"
        );
        s.run_script("twoway mband y x, bands(4) nodraw\n").unwrap();
        let mband_spec = s.plots().last().unwrap().clone();
        let PlotLayer::Line { points: mb_pts, .. } = &mband_spec.layers[0] else {
            panic!("mband should produce Line layer");
        };
        assert_eq!(mb_pts.len(), 4, "mband(4) should produce 4 band medians");
        s.run_script("twoway mspline y x, bands(4) n(5) nodraw\n")
            .unwrap();
        let msp_spec = s.plots().last().unwrap().clone();
        let PlotLayer::Line {
            points: msp_pts, ..
        } = &msp_spec.layers[0]
        else {
            panic!("mspline should produce Line layer");
        };
        assert_eq!(
            msp_pts.len(),
            3 * (5 + 1) + 1,
            "mspline(4, n=5) draws 5+1=6 intervals per segment -> 19 points"
        );

        // 2. pci and pcarrow emit disconnected subpaths (multiple SVG 'M ' commands).
        s.run_script("twoway pci 1 1 2 2 5 5 6 6, nodraw\n")
            .unwrap();
        let pci_spec = s.plots().last().unwrap().clone();
        let pci_svg = render_svg(&pci_spec);
        assert!(
            pci_spec
                .metadata
                .get("subpath_starts")
                .and_then(|v| v.get("0"))
                .and_then(|v| v.as_array())
                .is_some_and(|a| a.len() == 1 && a[0] == 2),
            "pci must split separate segment pairs via subpath_starts"
        );
        let path_d = pci_svg
            .split("<path d=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .unwrap_or("");
        assert_eq!(
            path_d.matches('M').count(),
            2,
            "pci SVG path must contain two disconnected M subpaths: {path_d}"
        );

        s.run_script("twoway pcarrow y x y2 x2 in 1/3, nodraw\n")
            .unwrap();
        let pc_spec = s.plots().last().unwrap().clone();
        assert!(
            pc_spec
                .metadata
                .get("subpath_starts")
                .and_then(|v| v.get("0"))
                .and_then(|v| v.as_array())
                .is_some_and(|a| a.len() == 2),
            "pcarrow with 3 rows must have 2 subpath splits [2, 4]"
        );

        // 3. graph matrix draws all off-diagonal pairs (6 full, 3 half).
        s.run_script("graph matrix y x z, nodraw\n").unwrap();
        let mat_full = drawable(s.plots().last().unwrap());
        assert_eq!(mat_full.panels.len(), 6);
        assert_eq!(mat_full.layers.len(), 6);
        s.run_script("graph matrix y x z, half nodraw\n").unwrap();
        let mat_half = drawable(s.plots().last().unwrap());
        assert_eq!(mat_half.panels.len(), 3);
        assert_eq!(mat_half.layers.len(), 3);

        // 4. base(#) on bar, spike, dropline uses baseline 5.0 and distinct layer classes.
        s.run_script("twoway bar y x in 1/4, base(5) nodraw\n")
            .unwrap();
        let bar_spec = s.plots().last().unwrap().clone();
        let PlotLayer::Rcap {
            intervals: bar_iv,
            style: bar_st,
            ..
        } = &bar_spec.layers[0]
        else {
            panic!("twoway bar, base(5) should emit Rcap rbar layer");
        };
        assert!(bar_st.marker.as_deref().unwrap_or("").starts_with("rbar:"));
        assert!(bar_iv.iter().any(|&(_, lo, hi)| lo == 5.0 || hi == 5.0));

        s.run_script("twoway spike y x in 1/4, base(5) nodraw\n")
            .unwrap();
        let spike_svg = render_svg(s.plots().last().unwrap());
        assert!(spike_svg.contains("rs-rspike"));

        s.run_script("twoway dropline y x in 1/4, base(5) nodraw\n")
            .unwrap();
        let drop_svg = render_svg(s.plots().last().unwrap());
        assert!(drop_svg.contains("rs-dropline"));

        // 5. graph pie, over() sorts numerically (1, 2, 10, 11) and applies value labels.
        s.run_script("graph pie y, over(g) nodraw\n").unwrap();
        let pie_spec = s.plots().last().unwrap().clone();
        let labels: Vec<&str> = pie_spec.x_ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(labels, vec!["One", "Two", "Ten", "Eleven"]);

        // 6. graph bar weighted sum/rawsum/count, asyvars percent, and graph pie by() + cw.
        s.run_script(
            r#"
clear
set obs 20
gen int g = cond(_n <= 8, 1, 2)
gen double y = _n * 1.5
gen double w = 1 + mod(_n, 4)
"#,
        )
        .unwrap();
        s.run_script("graph bar (sum) y [aw=w], over(g) nodraw\n")
            .unwrap();
        let PlotLayer::Bar { bars: aw_sum, .. } = &s.plots().last().unwrap().layers[0] else {
            panic!("expected bar layer");
        };
        assert!((aw_sum[0].1 - 52.8).abs() < 1e-9, "got {:?}", aw_sum);
        assert!((aw_sum[1].1 - 259.2).abs() < 1e-9, "got {:?}", aw_sum);

        s.run_script("graph bar (rawsum) y [fw=w], over(g) nodraw\n")
            .unwrap();
        let PlotLayer::Bar {
            bars: fw_rawsum, ..
        } = &s.plots().last().unwrap().layers[0]
        else {
            panic!("expected bar layer");
        };
        assert!((fw_rawsum[0].1 - 54.0).abs() < 1e-9, "got {:?}", fw_rawsum);
        assert!((fw_rawsum[1].1 - 261.0).abs() < 1e-9, "got {:?}", fw_rawsum);

        s.run_script("graph bar (count) y [pw=w], over(g) nodraw\n")
            .unwrap();
        let PlotLayer::Bar { bars: pw_cnt, .. } = &s.plots().last().unwrap().layers[0] else {
            panic!("expected bar layer");
        };
        assert!((pw_cnt[0].1 - 20.0).abs() < 1e-9, "got {:?}", pw_cnt);
        assert!((pw_cnt[1].1 - 30.0).abs() < 1e-9, "got {:?}", pw_cnt);

        // asyvars percent: 3 equal groups -> 33.33% each, 3x2 equal -> 16.67% each.
        s.run_script(
            r#"
clear
set obs 24
gen int g3 = 1 + mod(_n - 1, 3)
gen int g2 = 1 + mod(floor((_n - 1) / 3), 2)
gen double x24 = _n
gen double y24 = x24 * x24
"#,
        )
        .unwrap();
        s.run_script("twoway mband y24 x24, nodraw\n").unwrap();
        let PlotLayer::Line { points: mb24, .. } = &s.plots().last().unwrap().layers[0] else {
            panic!("expected line layer");
        };
        assert_eq!(mb24.len(), 5, "mband default at N=24 is round(sqrt(24))=5");

        s.run_script("graph bar, over(g3) asyvars nodraw\n")
            .unwrap();
        let asy1 = s.plots().last().unwrap().clone();
        assert_eq!(asy1.layers.len(), 3);
        for layer in &asy1.layers {
            let PlotLayer::Bar { bars, .. } = layer else {
                panic!("expected bar layer");
            };
            assert!(
                (bars[0].1 - 100.0 / 3.0).abs() < 1e-6,
                "asyvars 1-over bar should be 33.33%, got {:?}",
                bars
            );
        }
        s.run_script("graph bar, over(g3) over(g2) asyvars nodraw\n")
            .unwrap();
        let asy2 = s.plots().last().unwrap().clone();
        assert_eq!(asy2.layers.len(), 3);
        for layer in &asy2.layers {
            let PlotLayer::Bar { bars, .. } = layer else {
                panic!("expected bar layer");
            };
            for &(_, h) in bars {
                assert!(
                    (h - 100.0 / 6.0).abs() < 1e-6,
                    "asyvars 2-over bar should be 16.67%, got {:?}",
                    bars
                );
            }
        }

        // graph pie by() produces per-group panels, and cw excludes rows missing any yvar.
        s.run_script(
            r#"
clear
set obs 6
gen int h = cond(_n <= 3, 1, 2)
gen double a = _n * 10
gen double b = _n * 5
replace a = . in 1
"#,
        )
        .unwrap();
        s.run_script("graph pie a b, by(h) nodraw\n").unwrap();
        let pie_by = drawable(s.plots().last().unwrap());
        assert_eq!(
            pie_by.panels.len(),
            2,
            "graph pie, by(h) must have 2 panels"
        );
        assert_eq!(
            pie_by.layers.len(),
            2,
            "graph pie, by(h) must have 2 layers"
        );

        s.run_script("graph pie a b, cw nodraw\n").unwrap();
        let pie_cw = s.plots().last().unwrap().clone();
        let b_val = pie_cw.metadata["pie"]["slices"][1]["value"]
            .as_f64()
            .unwrap();
        // Rows 2..=6: b = 10+15+20+25+30 = 100 (row 1 with b=5 dropped by cw since a[1] is missing).
        assert!((b_val - 100.0).abs() < 1e-9, "cw b slice got {b_val}");

        // 7. graph pie, over(k) by(h) aligns missing categories across panels with shared x_ticks.
        s.run_script(
            r#"
clear
set obs 4
gen int h = cond(_n <= 2, 1, 2)
gen int k = cond(_n == 1, 1, cond(_n <= 3, 2, 3))
gen double val = cond(_n == 1, 5, cond(_n == 2, 7, cond(_n == 3, 9, 8)))
label define kl 1 "One" 2 "Two" 3 "Three"
label values k kl
"#,
        )
        .unwrap();
        s.run_script("graph pie val, over(k) by(h) nodraw\n")
            .unwrap();
        let pie_ov_by = drawable(s.plots().last().unwrap());
        let tick_lbls: Vec<&str> = pie_ov_by.x_ticks.iter().map(|t| t.label.as_str()).collect();
        assert_eq!(tick_lbls, vec!["One", "Two", "Three"]);
        assert_eq!(pie_ov_by.layers.len(), 2);
        let PlotLayer::Bar { bars: p2_bars, .. } = &pie_ov_by.layers[1] else {
            panic!("expected panel 2 bar layer");
        };
        assert_eq!(
            p2_bars.len(),
            3,
            "panel 2 must keep all 3 shared category slots"
        );
        assert!(p2_bars[0].1.abs() < 1e-9, "One absent in panel 2 -> 0%");
        assert!(
            (p2_bars[1].1 - 100.0 * 9.0 / 17.0).abs() < 1e-6,
            "Two in panel 2 -> 9/17, got {:?}",
            p2_bars
        );
        assert!(
            (p2_bars[2].1 - 100.0 * 8.0 / 17.0).abs() < 1e-6,
            "Three in panel 2 -> 8/17, got {:?}",
            p2_bars
        );

        // graph pie varlist, by(h) sort descending keeps identical slice order across panels.
        s.run_script(
            r#"
clear
set obs 4
gen int h = cond(_n <= 2, 1, 2)
gen double py = cond(h == 1, 10, 5)
gen double pz = cond(h == 1, 20, 2)
gen double pw = cond(h == 1, 3, 30)
"#,
        )
        .unwrap();
        s.run_script("graph pie py pz pw, by(h) sort descending nodraw\n")
            .unwrap();
        let pie_sort_by = s.plots().last().unwrap().clone();
        // Pooled totals: pw = 66, pz = 44, py = 30 -> shared descending order: pw, pz, py.
        let sort_lbls: Vec<&str> = pie_sort_by
            .x_ticks
            .iter()
            .map(|t| t.label.as_str())
            .collect();
        assert_eq!(sort_lbls, vec!["pw", "pz", "py"]);
        let p2_slices = &pie_sort_by.metadata["pie"]["panels"][1]["slices"];
        assert_eq!(p2_slices[0]["label"], "pw");
        assert_eq!(p2_slices[1]["label"], "pz");
        assert_eq!(p2_slices[2]["label"], "py");

        // 8. mband with missing values: consecutive all-missing collapse, scattered missing, and overlays.
        s.run_script(
            r#"
clear
set obs 400
gen double xm = _n
gen double ym = mod(_n * _n, 97)
replace xm = . if mod(_n, 3) == 0
replace ym = . if mod(_n, 3) == 0
"#,
        )
        .unwrap();
        s.run_script("twoway mband ym xm, nodraw\n").unwrap();
        let PlotLayer::Line { points: mb400, .. } = &s.plots().last().unwrap().layers[0] else {
            panic!("expected line layer");
        };
        assert_eq!(
            mb400.len(),
            20,
            "mband with N=400 and scattered both-missing rows (mod 3) collapses no consecutive runs -> 20 bands"
        );

        // Consecutive all-missing pairs collapse by 1 each, unless an overlaid plot's variable is non-missing.
        s.run_script(
            r#"
clear
set obs 100
gen double xm = _n
gen double ym = mod(_n * 7, 19)
gen double zm = _n * 2
replace xm = . if mod(_n, 4) == 1 | mod(_n, 4) == 2
replace ym = . if mod(_n, 4) == 1 | mod(_n, 4) == 2
"#,
        )
        .unwrap();
        // 25 runs of 2 consecutive all-missing rows -> effective_n = 100 - 25 = 75 -> round(sqrt(75)) = 9 bands.
        s.run_script("twoway mband ym xm, nodraw\n").unwrap();
        let PlotLayer::Line {
            points: mb_runs, ..
        } = &s.plots().last().unwrap().layers[0]
        else {
            panic!("expected line layer");
        };
        assert_eq!(
            mb_runs.len(),
            9,
            "25 consecutive all-missing pairs in N=100 -> effective_n=75 -> round(sqrt(75))=9 bands"
        );
        // Overlaid with (scatter zm xm) where zm is non-missing everywhere -> effective_n = 100 -> 10 bands.
        s.run_script("twoway (scatter zm xm) (mband ym xm), nodraw\n")
            .unwrap();
        let PlotLayer::Line { points: mb_ov, .. } = &s.plots().last().unwrap().layers[1] else {
            panic!("expected mband line layer");
        };
        assert_eq!(
            mb_ov.len(),
            10,
            "overlay with non-missing zm prevents all-missing collapse -> effective_n=100 -> 10 bands"
        );

        s.run_script(
            r#"
clear
set obs 100
gen double xm = _n
gen double ym = cond(_n > 70, ., xm)
"#,
        )
        .unwrap();
        s.run_script("twoway mband ym xm, bands(5) nodraw\n")
            .unwrap();
        let PlotLayer::Line { points: mb100, .. } = &s.plots().last().unwrap().layers[0] else {
            panic!("expected line layer");
        };
        assert_eq!(
            mb100.len(),
            4,
            "mband bands(5) with last 30% y missing spans full x=[1,100] -> band 5 empty -> 4 points"
        );
    }
}
