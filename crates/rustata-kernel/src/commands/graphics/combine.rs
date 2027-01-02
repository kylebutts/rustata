//! Graph files and composite graphs: `graph save`, `graph use`, the `saving()` option of every
//! graph command, `graph combine`, and `grc1leg`.
//!
//! A `.gph` file is Rustata's own format: the line [`GPH_MAGIC`] followed by the graph's
//! [`PlotSpec`] as JSON (its layers, metadata and kernel-drawn SVG), so `graph use` restores the
//! graph exactly. Black-box Stata 19.5 return codes: an existing file without `replace` is
//! `r(602)`; `graph save` of an unknown graph is `r(111)`; `graph use` of a missing file is
//! `r(601)`; `graph use ..., name(g)` over an existing `g` without `replace` is `r(110)`;
//! `graph combine` with no graph, or a name that is neither a graph in memory nor a `.gph` file
//! name, is `r(198)`.
//!
//! A composite graph draws each member's SVG scaled into a cell of a `rows() x cols()` grid
//! (`colfirst`, `holes()`), under the composite's own title and subtitle and above its note.
//! `xcommon` / `ycommon` re-lay every member on the union of their x / y domains. `grc1leg`
//! draws the members without their legends and adds one shared legend taken from
//! `legendfrom()` (the first member by default).

use super::*;

/// First line of a Rustata `.gph` file.
pub(super) const GPH_MAGIC: &str = "RUSTATA-GPH 1";

/// Gap between composite cells.
const CELL_GAP: f64 = 8.0;

/// `raw` with leading `~/` expanded via `$HOME` and `.gph` appended when it has no extension.
fn gph_lexical(session: &StataSession, raw: &str) -> PathBuf {
    let expanded = super::expand_tilde_path(raw);
    let mut path = session.lexical_path(&expanded);
    if path.extension().is_none() {
        path.set_extension("gph");
    }
    path
}

/// Write `spec` as a `.gph` file (`saving()`, `graph save`).
pub(super) fn save_gph(
    session: &mut StataSession,
    spec: &PlotSpec,
    raw: &str,
    replace: bool,
) -> Result<(), SessionError> {
    let path = session.authorize_path(&gph_lexical(session, raw), PathAccess::Write)?;
    if !replace
        && (if session.is_virtual_fs() {
            session.fs_exists(&path)
        } else {
            std::fs::symlink_metadata(&path).is_ok()
        })
    {
        return Err(SessionError::runtime(
            602,
            format!("file {} already exists", path.display()),
        ));
    }
    let parent_ok = path
        .parent()
        .is_none_or(|p| p.as_os_str().is_empty() || session.fs_is_dir(p));
    if !parent_ok {
        return Err(SessionError::IoError {
            message: format!("file {} could not be opened", path.display()),
            rc: 603,
        });
    }
    let body = serde_json::to_string(spec)
        .map_err(|err| SessionError::runtime(459, format!("graph save: {err}")))?;
    let bytes = format!("{GPH_MAGIC}\n{body}\n");
    crate::commands::io::write_session_bytes_atomically(session, &path, bytes.as_bytes(), replace)?;
    let shown = path
        .file_name()
        .map_or_else(|| raw.to_string(), |n| n.to_string_lossy().into_owned());
    session.write_output_line(&format!("file {shown} saved"));
    Ok(())
}

/// Read a `.gph` file written by [`save_gph`].
pub(super) fn read_gph(session: &StataSession, raw: &str) -> Result<PlotSpec, SessionError> {
    let path = session.authorize_path(&gph_lexical(session, raw), PathAccess::Read)?;
    let text = session
        .fs_read_to_string(&path)
        .map_err(|_| SessionError::runtime(601, format!("file {} not found", path.display())))?;
    let not_gph = || {
        SessionError::runtime(
            610,
            format!("file {} is not a Rustata graph file", path.display()),
        )
    };
    let body = text
        .strip_prefix(GPH_MAGIC)
        .and_then(|r| r.strip_prefix('\n').or_else(|| r.strip_prefix("\r\n")))
        .ok_or_else(not_gph)?;
    serde_json::from_str::<PlotSpec>(body.trim()).map_err(|_| not_gph())
}

/// The unquoted words of `text`.
fn words(text: &str) -> Result<Vec<String>, SessionError> {
    split_quoted_tokens(text.trim())?
        .iter()
        .map(|t| unquote_stata_string(t))
        .collect()
}

/// `graph save [graphname] filename [, replace asis live]`. A named graph that is not the
/// current one is first displayed (made current, `r()` cleared) once the options parse, so a
/// later `r(602)` / `r(603)` file error still leaves it current with `r()` empty (black-box
/// verified against Stata/SE 19.5); the caller clears `r()` after a successful save.
pub(super) fn exec_graph_save(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts) = split_options(rest);
    let (gname, file) = match words(main)?.as_slice() {
        [file] => (None, file.clone()),
        [g, file] => (Some(g.clone()), file.clone()),
        [] => return Err(SessionError::syntax("graph save: filename required")),
        _ => return Err(SessionError::syntax("graph save: invalid syntax")),
    };
    let mut replace = false;
    let mut seen_asis = false;
    let mut seen_live = false;
    for o in parse_options(opts)? {
        match o.name.as_str() {
            "replace" => {
                if o.arg.is_some() || replace {
                    return Err(SessionError::runtime(
                        198,
                        "option replace specified more than once or invalid",
                    ));
                }
                replace = true;
            }
            "asis" => {
                if o.arg.is_some() || seen_asis {
                    return Err(SessionError::runtime(
                        198,
                        "option asis specified more than once or invalid",
                    ));
                }
                seen_asis = true;
            }
            "live" => {
                if o.arg.is_some() || seen_live {
                    return Err(SessionError::runtime(
                        198,
                        "option live specified more than once or invalid",
                    ));
                }
                seen_live = true;
            }
            other => {
                return Err(SessionError::option_not_allowed(other));
            }
        }
    }
    if let Some(g) = &gname
        && session.latest_plot().and_then(|p| p.name.as_deref()) != Some(g.as_str())
    {
        super::exec_graph_display(session, g)?;
        session.r_returns_mut().clear();
    }
    let spec = match &gname {
        Some(g) => find_graph(session, Some(g))
            .cloned()
            .ok_or_else(|| SessionError::runtime(111, format!("graph {g} not found")))?,
        None => session
            .latest_plot()
            .cloned()
            .ok_or_else(|| SessionError::runtime(111, "no graph in memory"))?,
    };
    save_gph(session, &spec, &file, replace)
}

/// `graph use filename [, name(graphname[, replace]) nodraw scheme() play()]`.
pub(super) fn exec_graph_use(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let (main, opts) = split_options(rest);
    let file = match words(main)?.as_slice() {
        [file] => file.clone(),
        [] => return Err(SessionError::syntax("graph use: filename required")),
        _ => return Err(SessionError::syntax("graph use: invalid syntax")),
    };
    let mut target = ("Graph".to_string(), true);
    let mut nodraw = false;
    for o in parse_options(opts)? {
        match o.name.as_str() {
            "name" => target = parse_target_arg("name", o.arg.as_deref())?,
            "nodraw" => nodraw = true,
            "scheme" | "play" => {}
            other => {
                return Err(SessionError::option_not_allowed(other));
            }
        }
    }
    let mut spec = read_gph(session, &file)?;
    check_graph_name(session, &target.0, target.1)?;
    spec.id = String::new();
    if spec.svg.is_none() {
        finalize_plot(&mut spec);
    }
    install_plot_with_display(session, spec, &target.0, !nodraw)?;
    Ok(())
}

/// A member of a composite graph: a graph in memory, a `.gph` file (`name.gph`), or a quoted
/// filename (`"name"` -> `name.gph`, matching black-box Stata 19.5 where bare unquoted names
/// without `.gph` only resolve memory graphs).
fn resolve_member(session: &StataSession, token: &str) -> Result<PlotSpec, SessionError> {
    let trimmed = token.trim();
    let was_quoted = trimmed.starts_with('"') || trimmed.starts_with("`\"");
    let word = unquote_stata_string(trimmed)?;
    let is_file = std::path::Path::new(&word)
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("gph"));
    if is_file || was_quoted {
        return read_gph(session, &word);
    }
    if let Some(spec) = find_graph(session, Some(&word)) {
        return Ok(spec.clone());
    }
    Err(SessionError::runtime(
        198,
        format!("graph {word} not found"),
    ))
}

/// Grid options shared by `graph combine` and `grc1leg`.
#[derive(Debug, Default)]
struct GridOptions {
    rows: Option<usize>,
    cols: Option<usize>,
    colfirst: bool,
    holes: Vec<usize>,
    xcommon: bool,
    ycommon: bool,
}

/// Graph-region options of a composite that only change styling.
const COMBINE_COSMETIC: &[(&str, usize)] = &[
    ("iscale", 2),
    ("imargin", 3),
    ("altshrink", 3),
    ("commonscheme", 7),
    ("nocopies", 5),
    ("xsize", 5),
    ("ysize", 5),
    ("graphregion", 6),
    ("plotregion", 5),
    ("scheme", 3),
    ("scale", 5),
    ("ring", 4),
    ("span", 4),
];

/// Consume a grid option (`Ok(false)` when `opt` is not one).
fn take_grid_option(grid: &mut GridOptions, opt: &ParsedOption) -> Result<bool, SessionError> {
    let n = opt.name.as_str();
    let count = |opt: &ParsedOption| -> Result<usize, SessionError> {
        let v = parse_number(opt)?;
        if v.fract() != 0.0 || !(1.0..=100.0).contains(&v) {
            return Err(SessionError::runtime(
                198,
                format!("{}() invalid", opt.name),
            ));
        }
        Ok(v as usize)
    };
    if opt_is(n, "rows", 1) {
        grid.rows = Some(count(opt)?);
        grid.cols = None;
    } else if opt_is(n, "cols", 1) {
        grid.cols = Some(count(opt)?);
        grid.rows = None;
    } else if opt_is(n, "colfirst", 4) {
        grid.colfirst = true;
    } else if opt_is(n, "holes", 4) {
        for v in numlist_arg(opt.arg.as_deref())? {
            if v.fract() != 0.0 || v < 1.0 {
                return Err(SessionError::runtime(198, "holes() invalid"));
            }
            grid.holes.push(v as usize);
        }
    } else if opt_is(n, "xcommon", 2) {
        grid.xcommon = true;
    } else if opt_is(n, "ycommon", 2) {
        grid.ycommon = true;
    } else if COMBINE_COSMETIC
        .iter()
        .any(|(full, min)| opt_is(n, full, *min))
    {
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// `(row, col)` of each member, and the grid's `(rows, cols)`.
fn grid_cells(n: usize, grid: &GridOptions) -> (Vec<(usize, usize)>, usize, usize) {
    let mut holes = grid.holes.clone();
    holes.sort_unstable();
    holes.dedup();
    // A hole only counts when a member follows it.
    let mut slots = n;
    for &h in &holes {
        if h <= slots {
            slots += 1;
        }
    }
    let slots = slots.max(1);
    let (rows, cols) = match (grid.rows, grid.cols) {
        (Some(r), _) => (r, slots.div_ceil(r)),
        (None, Some(c)) => (slots.div_ceil(c), c),
        (None, None) => {
            let cols = (slots as f64).sqrt().ceil() as usize;
            (slots.div_ceil(cols), cols)
        }
    };
    let mut cells = Vec::with_capacity(n);
    let mut position = 0usize;
    while cells.len() < n {
        position += 1;
        if holes.contains(&position) {
            continue;
        }
        let p = position - 1;
        let cell = if grid.colfirst {
            (p % rows, p / rows)
        } else {
            (p / cols, p % cols)
        };
        cells.push(cell);
    }
    let rows = rows.max(cells.iter().map(|c| c.0 + 1).max().unwrap_or(1));
    let cols = cols.max(cells.iter().map(|c| c.1 + 1).max().unwrap_or(1));
    (cells, rows, cols)
}

/// The members re-laid out for `xcommon` / `ycommon` (and without legends for `grc1leg`).
fn prepare_members(members: &[PlotSpec], grid: &GridOptions, no_legend: bool) -> Vec<PlotSpec> {
    let union = |pick: &dyn Fn(&PlotSpec) -> Option<[f64; 2]>| -> Option<(f64, f64)> {
        members
            .iter()
            .filter(|m| !is_flag(m, COMPOSITE))
            .filter_map(pick)
            .fold(None, |acc, [a, b]| match acc {
                None => Some((a, b)),
                Some((lo, hi)) => Some((lo.min(a), hi.max(b))),
            })
    };
    let x_common = grid
        .xcommon
        .then(|| union(&|m| m.x_axis.as_ref().map(|a| a.domain)))
        .flatten();
    let y_common = grid
        .ycommon
        .then(|| union(&|m| m.y_axis.as_ref().map(|a| a.domain)))
        .flatten();
    members
        .iter()
        .map(|m| {
            if is_flag(m, COMPOSITE) || (x_common.is_none() && y_common.is_none() && !no_legend) {
                return m.clone();
            }
            let mut d = drawable(m);
            if let Some(r) = x_common {
                d.x_range = Some(r);
            }
            if let Some(r) = y_common {
                d.y_range = Some(r);
            }
            if no_legend {
                d.legend.show = false;
            }
            finalize_plot(&mut d);
            d
        })
        .collect()
}

/// `(width, height)` of a standalone SVG (its root `width` / `height` attributes).
fn svg_size(svg: &str) -> (f64, f64) {
    let root = svg
        .find("<svg")
        .and_then(|i| svg[i..].find('>').map(|j| &svg[i..i + j]))
        .unwrap_or("");
    let attr = |name: &str| -> Option<f64> {
        let key = format!(" {name}=\"");
        let at = root.find(&key)? + key.len();
        let end = root[at..].find('"')? + at;
        root[at..end].parse().ok()
    };
    (
        attr("width").unwrap_or(CANVAS_W),
        attr("height").unwrap_or(CANVAS_H),
    )
}

/// The drawing inside a standalone SVG's root element, without its `<title>` and `<desc>`.
fn svg_body(svg: &str) -> String {
    let start = svg
        .find("<svg")
        .and_then(|i| svg[i..].find('>').map(|j| i + j + 1))
        .unwrap_or(0);
    let end = svg.rfind("</svg>").unwrap_or(svg.len()).max(start);
    let mut body = svg[start..end].to_string();
    for tag in ["title", "desc"] {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        if let Some(a) = body.find(&open)
            && let Some(b) = body[a..].find(&close)
        {
            body.replace_range(a..a + b + close.len(), "");
        }
    }
    body
}

/// Legend of a composite (`grc1leg`): its placed items and position.
struct SharedLegend {
    items: Vec<LegendItem>,
    top: bool,
}

/// Draw a composite graph and its spec.
fn compose(
    command: &str,
    members: &[PlotSpec],
    names: &[String],
    grid: &GridOptions,
    gopts: &GraphOptions,
    legend: Option<SharedLegend>,
) -> PlotSpec {
    let (cells, rows, cols) = grid_cells(members.len(), grid);
    let joined = |lines: &Option<Vec<String>>| {
        lines
            .as_ref()
            .filter(|l| !l.is_empty())
            .map(|l| l.join("\n"))
    };
    let title = joined(&gopts.title);
    let subtitle = joined(&gopts.subtitle);
    let note = gopts.texts_below();

    // Header (title, subtitle, a top legend).
    let mut text = String::new();
    let mut y = PAD_T;
    for line in title.iter().flat_map(|t| t.split('\n')) {
        let _ = write!(
            text,
            "<text x=\"16\" y=\"{}\" font-size=\"15\" font-weight=\"700\" fill=\"{INK}\" \
             class=\"rs-title\">{}</text>",
            c(y + 15.0),
            esc(line)
        );
        y += TITLE_LH;
    }
    for (i, line) in subtitle.iter().flat_map(|t| t.split('\n')).enumerate() {
        if i == 0 && y > PAD_T {
            y += SUB_GAP;
        }
        let _ = write!(
            text,
            "<text x=\"16\" y=\"{}\" font-size=\"12\" fill=\"{INK_2}\" \
             class=\"rs-subtitle\">{}</text>",
            c(y + 12.0),
            esc(line)
        );
        y += SUB_LH;
    }
    let legend_rows = legend.as_ref().map_or(0, |l| legend_rows(&l.items));
    let legend_h = legend_height(legend_rows);
    let legend_dx = legend.as_ref().map_or(0.0, |l| {
        let right = l
            .items
            .iter()
            .filter(|i| i.row == 0)
            .map(|i| i.x + i.shape.width() + LEG_KEY_GAP + text_width(&i.label, LEGEND_PX, false))
            .fold(PAD_L, f64::max);
        ((CANVAS_W - (right - PAD_L)) / 2.0 - PAD_L).max(0.0)
    });
    let mut legend_top = None;
    if let Some(l) = &legend
        && l.top
        && legend_rows > 0
    {
        if y > PAD_T {
            y += LEG_GAP;
        }
        legend_top = Some(y);
        y += legend_h;
    }
    let top = if y > PAD_T { y + CELL_GAP } else { PAD_T / 2.0 };

    // Cells.
    let cell_w = (CANVAS_W - (cols as f64 + 1.0) * CELL_GAP) / cols as f64;
    let scale = cell_w / CANVAS_W;
    let mut row_h = vec![0.0f64; rows];
    let sizes: Vec<(f64, f64)> = members
        .iter()
        .map(|m| svg_size(m.svg.as_deref().unwrap_or("")))
        .collect();
    for (&(r, _), &(_, h)) in cells.iter().zip(&sizes) {
        row_h[r] = row_h[r].max(h * scale);
    }
    for h in &mut row_h {
        if *h == 0.0 {
            *h = CANVAS_H * scale;
        }
    }
    let row_top: Vec<f64> = row_h
        .iter()
        .scan(top, |acc, h| {
            let t = *acc;
            *acc += h + CELL_GAP;
            Some(t)
        })
        .collect();
    let mut marks = String::new();
    for (i, (member, &(r, col))) in members.iter().zip(&cells).enumerate() {
        let svg = member.svg.clone().unwrap_or_else(|| render_svg(member));
        let tx = CELL_GAP + col as f64 * (cell_w + CELL_GAP);
        let _ = writeln!(
            marks,
            "<g class=\"rs-combine-cell\" data-graph=\"{i}\" transform=\"translate({} {}) \
             scale({})\">{}</g>",
            c(tx),
            c(row_top[r]),
            fmt_scale(scale),
            svg_body(&svg)
        );
    }
    let mut bottom = row_top.last().copied().unwrap_or(top) + row_h.last().copied().unwrap_or(0.0);
    if let Some(l) = &legend
        && !l.top
        && legend_rows > 0
    {
        legend_top = Some(bottom + LEG_GAP);
        bottom += LEG_GAP + legend_h;
    }
    for line in note.iter().flat_map(|t| t.split('\n')) {
        let _ = write!(
            text,
            "<text x=\"16\" y=\"{}\" font-size=\"11\" fill=\"{INK_3}\" \
             class=\"rs-note\">{}</text>",
            c(bottom + 14.0),
            esc(line)
        );
        bottom += 15.0;
    }
    let height = (bottom + PAD_B).ceil();

    let h = c(height);
    let mut out = String::new();
    out.push_str("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    let _ = writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"720\" height=\"{h}\" \
         viewBox=\"0 0 720 {h}\" role=\"img\" font-family=\"{FONT_SANS}\" font-size=\"11\" \
         style=\"font-variant-numeric: tabular-nums\">"
    );
    let shown = title
        .as_deref()
        .map(|t| t.replace('\n', " "))
        .unwrap_or_else(|| format!("Combined graph of {}", names.join(", ")));
    let _ = writeln!(out, "<title>{}</title>", esc(&shown));
    let _ = writeln!(out, "<desc>{}</desc>", esc(command));
    let _ = writeln!(
        out,
        "<rect class=\"rs-canvas\" width=\"720\" height=\"{h}\" fill=\"{CANVAS}\"/>"
    );
    out.push_str(&marks);
    let _ = writeln!(out, "<g class=\"rs-text\">{text}</g>");
    if let (Some(l), Some(t)) = (&legend, legend_top) {
        write_legend_items(&mut out, &l.items, t, legend_dx);
    }
    out.push_str("</svg>\n");

    let mut spec = PlotSpec::new("", PlotKind::Graph);
    spec.command = Some(command.to_string());
    spec.title = title;
    spec.subtitle = subtitle;
    spec.note = note;
    spec.legend.show = legend.is_some();
    spec.svg = Some(out);
    spec.metadata.insert(COMPOSITE.into(), json!(true));
    spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
    spec.metadata.insert(
        "combine".into(),
        json!({
            "graphs": names,
            "rows": rows,
            "cols": cols,
            "cells": cells.iter().map(|&(r, c)| json!([r, c])).collect::<Vec<_>>(),
            "colfirst": grid.colfirst,
            "holes": grid.holes,
            "xcommon": grid.xcommon,
            "ycommon": grid.ycommon,
        }),
    );
    let stripped: Vec<serde_json::Value> = members
        .iter()
        .map(|m| {
            let mut m = m.clone();
            m.svg = None;
            serde_json::to_value(m).unwrap_or_default()
        })
        .collect();
    spec.metadata.insert("graphs".into(), json!(stripped));
    if !gopts.ignored.is_empty() {
        spec.metadata
            .insert("ignored_options".into(), json!(gopts.ignored.clone()));
    }
    spec
}

/// A cell scale factor as SVG text (up to 6 significant decimals).
fn fmt_scale(v: f64) -> String {
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Members of a composite command: graph names and `.gph` files.
fn parse_members(
    session: &StataSession,
    main: &str,
    command: &str,
) -> Result<(Vec<PlotSpec>, Vec<String>), SessionError> {
    let tokens = split_quoted_tokens(main.trim())?;
    if tokens.is_empty() {
        return Err(SessionError::runtime(
            198,
            format!("{command}: graph names required"),
        ));
    }
    let mut members = Vec::new();
    let mut names = Vec::new();
    for t in &tokens {
        members.push(resolve_member(session, t)?);
        names.push(unquote_stata_string(t)?);
    }
    Ok((members, names))
}

/// `graph combine name ... [, rows(#) cols(#) colfirst holes(numlist) xcommon ycommon
/// title() subtitle() note() caption() saving() name() ...]`.
pub(super) fn exec_graph_combine(
    session: &mut StataSession,
    rest: &str,
) -> Result<(), SessionError> {
    let command = format!("graph combine {}", rest.trim());
    let (main, opts) = split_options(rest);
    let (members, names) = parse_members(session, main, "graph combine")?;
    let mut grid = GridOptions::default();
    let mut gopts = GraphOptions::default();
    for opt in graph_options(opts)? {
        if take_grid_option(&mut grid, &opt)? || gopts.take(&opt, false)? {
            continue;
        }
        return Err(SessionError::runtime(
            198,
            format!("option {}() not allowed", opt.name),
        ));
    }
    let prepared = prepare_members(&members, &grid, false);
    let spec = compose(&command, &prepared, &names, &grid, &gopts, None);
    record_plot(session, spec, gopts.target())
}

/// `grc1leg name ... [, legendfrom(name) position(#) ring(#) span rows(#) cols(#) holes()
/// xcommon ycommon title() ... saving() name()]`: a combined graph with one shared legend.
/// `grc1leg2` (`cmd`) is the same command with more options.
pub fn exec_grc1leg(session: &mut StataSession, cmd: &str, rest: &str) -> Result<(), SessionError> {
    // Options of `grc1leg2` that are recorded with the graph and do not change the drawing. The
    // capitals are the shortest spelling.
    const RECORDED: &str = "AUTOsize NOAUTOsize LCols LRows LHoles LTitle LSubtitle LTSize LABsize LMsize \
        LXoffset LYoffset SYMXsize SYMYsize MTSize XTOB1title XTITLEFrom XTSize YTOL1title \
        YTITLEFrom YTSize Y2TOR1TITLE Y2TITLEFROM Y2TSIZE GRAPHon DOTS";
    session.r_returns_mut().clear();
    let more = cmd == "grc1leg2";
    let command = format!("{cmd} {}", rest.trim());
    let (main, opts) = split_options(rest);
    let (mut members, names) = parse_members(session, main, cmd)?;
    let member = |option: &str, name: &str| {
        names.iter().position(|n| n == name).ok_or_else(|| {
            SessionError::runtime(198, format!("{option}({name}): graph not in the list"))
        })
    };
    let mut grid = GridOptions::default();
    let mut gopts = GraphOptions::default();
    let mut source = 0;
    let (mut hide_legend, mut hide_source) = (false, false);
    let mut position = 6i64;
    for opt in graph_options(opts)? {
        let n = opt.name.as_str();
        if opt_is(n, "legendfrom", if more { 1 } else { 7 }) {
            let name = unquote_stata_string(opt.arg.as_deref().unwrap_or("").trim())?;
            if !(more && name.is_empty()) {
                source = member("legendfrom", &name)?;
            }
        } else if more && opt_is(n, "loff", 4) {
            hide_legend = true;
        } else if more && opt_is(n, "hidelegendfrom", 4) {
            hide_source = true;
        } else if more && opt_is(n, "maintotoptitle", 6) {
            gopts.title = (members[0].title.take()).map(|t| vec![t]);
        } else if more && opt_is(n, "notefrom", 5) {
            let from = member("notefrom", opt.arg.as_deref().unwrap_or("").trim())?;
            gopts.note = members[from].note.clone().map(|t| vec![t]);
        } else if more
            && RECORDED.split(' ').any(|word| {
                let short = word.rfind(|c: char| c.is_ascii_uppercase()).unwrap_or(0) + 1;
                opt_is(n, &word.to_ascii_lowercase(), short)
            })
        {
            gopts.ignored.push(opt.name.clone());
        } else if opt_is(n, "position", 3) {
            position = opt
                .arg
                .as_deref()
                .unwrap_or("")
                .trim()
                .parse::<i64>()
                .ok()
                .filter(|p| (0..=12).contains(p))
                .ok_or_else(|| SessionError::runtime(198, "position() invalid"))?;
        } else if !(more && matches!(n, "draw" | "nodraw"))
            && (take_grid_option(&mut grid, &opt)? || gopts.take(&opt, false)?)
        {
        } else {
            return Err(SessionError::runtime(
                198,
                format!("option {n}() not allowed"),
            ));
        }
    }
    let mut from = drawable(&members[source]);
    from.legend.show = true;
    let entries = legend_entries(&from);
    let legend = SharedLegend {
        items: place_legend(&entries),
        top: matches!(position, 11 | 12 | 1),
    };
    let mut prepared = prepare_members(&members, &grid, true);
    if hide_source {
        // The graph keeps its place in the grid.
        let height = svg_size(prepared[source].svg.as_deref().unwrap_or("")).1;
        prepared[source].svg = Some(format!("<svg height=\"{height}\"></svg>"));
    }
    let legend = (!hide_legend).then_some(legend);
    let mut spec = compose(&command, &prepared, &names, &grid, &gopts, legend);
    spec.legend.labels = entries.iter().map(|e| e.3.clone()).collect();
    spec.metadata.insert(
        "legend_from".into(),
        json!({ "graph": names[source], "position": position }),
    );
    record_plot(session, spec, gopts.target())
}
