//! `addplot [name] [numlist] : plots [, options]`: more plots in a graph that is drawn already.
//!
//! Black-box Stata 19.5 with the community command `addplot`:
//! - The new plots read the data in memory, the others stay as they are. All graphs of `twoway`
//!   take them, also `histogram`, `marginsplot` and the like; the others are r(111).
//! - The numbers name panels of a graph with `by()`, by default all. The plots are the same in each.
//! - Titles, texts and reference lines stay; new titles take the place of the old ones.
//! - The axes are made anew for all plots, without the old `range()` and labels such as `0(10)50`,
//!   but labels that were given one by one stay. `norescaling` leaves the axes.
//! - The legend is made anew too, with the names of the variables, unless it was off. Of a new
//!   `legend()` the texts in `order()` count, but not `label()`.

use super::*;

/// The sub-keys of the metadata that belong to one layer each.
const LAYER_KEYS: [&str; 9] = [
    "subpath_starts",
    "area_opts",
    LOOSE_START,
    MARKER_SIZES,
    MARKER_LABELS,
    MARKER_SYMBOLS,
    UNSCALED,
    OWN_NAMES,
    USUAL_SLOTS,
];

/// Put the layers of `added` among those of `spec`, in the `order` of the new graph: whether each
/// layer is an added one, its number there, and the panel of an added one.
pub(super) fn merge_layers(
    spec: &mut PlotSpec,
    mut added: PlotSpec,
    order: &[(bool, usize, Option<String>)],
) {
    if let Some(serde_json::Value::Array(axes)) = added.metadata.remove(OTHER_X) {
        let all = spec.metadata.entry(OTHER_X.into()).or_insert(json!([]));
        all.as_array_mut().expect("a list").extend(axes);
    }
    for key in LAYER_KEYS {
        let old = [spec.metadata.remove(key), added.metadata.remove(key)];
        let mut merged = serde_json::Map::new();
        for (k, (is_added, i, _)) in order.iter().enumerate() {
            let values = old[usize::from(*is_added)].as_ref();
            if let Some(value) = values.and_then(|values| values.get(i.to_string())) {
                merged.insert(k.to_string(), value.clone());
            }
        }
        if !merged.is_empty() {
            spec.metadata.insert(key.into(), merged.into());
        }
    }
    let axes = |k: &(bool, usize, Option<String>)| layer_axes(if k.0 { &added } else { spec }, k.1);
    let axes: Vec<Vec<u8>> = order.iter().map(axes).collect();
    if axes.iter().flatten().any(|axis| *axis > 1) {
        spec.metadata.insert("layer_yaxis".into(), json!(axes));
    }
    for axis in 2..=9 {
        let key = format!("y{axis}_title");
        if let Some(title) = added.metadata.remove(&key) {
            spec.metadata.insert(key, title);
        }
    }
    let of = |(is_added, i, panel): &(bool, usize, Option<String>)| {
        if !is_added {
            return spec.layers[*i].clone();
        }
        let mut layer = added.layers[*i].clone();
        set_panel(&mut layer, panel.clone());
        layer
    };
    spec.layers = order.iter().map(of).collect();
    spec.metadata.insert(KERNEL_DRAWN.into(), json!(true));
}

fn set_panel(layer: &mut PlotLayer, to: Option<String>) {
    match layer {
        PlotLayer::Scatter { panel, .. }
        | PlotLayer::Line { panel, .. }
        | PlotLayer::Connected { panel, .. }
        | PlotLayer::Bar { panel, .. }
        | PlotLayer::Rcap { panel, .. }
        | PlotLayer::Rarea { panel, .. }
        | PlotLayer::Rline { panel, .. }
        | PlotLayer::Area { panel, .. }
        | PlotLayer::Lfit { panel, .. }
        | PlotLayer::Histogram { panel, .. }
        | PlotLayer::Binscatter { panel, .. }
        | PlotLayer::Coefplot { panel, .. } => *panel = to,
    }
}

/// What stands before the colon: the name of the graph, and the numbers of its panels.
fn read_target(text: &str) -> Result<(Option<String>, Vec<usize>), SessionError> {
    let (first, rest) = split_first_word(text);
    let first = first.trim_matches('"');
    let (name, list) = if is_name(first) {
        (Some(first.to_string()), rest)
    } else {
        (None, text)
    };
    if is_blank(list) {
        return Ok((name, Vec::new()));
    }
    let numbers = crate::runtime::control_flow::expand_numlist(list)
        .map_err(|_| SessionError::runtime(121, "invalid numlist"))?;
    let read = |number: f64| match number {
        n if n.fract() != 0.0 => Err(SessionError::runtime(126, "invalid number of a graph")),
        n if n < 1.0 => Err(SessionError::runtime(125, "invalid number of a graph")),
        n => Ok(n as usize),
    };
    let numbers = numbers.into_iter().map(read).collect::<Result<_, _>>()?;
    Ok((name, numbers))
}

/// The first colon of `text` outside quotes and parentheses.
fn find_colon(text: &str) -> Option<usize> {
    let (mut depth, mut is_quoted) = (0usize, false);
    text.char_indices().find_map(|(i, c)| {
        match c {
            '"' => is_quoted = !is_quoted,
            '(' if !is_quoted => depth += 1,
            ')' if !is_quoted => depth = depth.saturating_sub(1),
            _ => {}
        }
        (c == ':' && !is_quoted && depth == 0).then_some(i)
    })
}

/// `addplot [name] [numlist] : plots [, options]`.
pub fn exec_addplot(session: &mut StataSession, rest: &str) -> Result<(), SessionError> {
    let head = find_colon(rest).filter(|&at| !rest[..at].contains(','));
    let Some(at) = head else {
        return Err(SessionError::syntax("addplot: `:` and plots required"));
    };
    session.r_returns_mut().clear();
    let (name, numbers) = read_target(&rest[..at])?;
    let missing = |what: String| SessionError::runtime(111, format!("{what} not found"));
    let found = find_graph(session, name.as_deref());
    let spec = drawable(found.ok_or_else(|| missing("graph".into()))?);
    if is_flag(&spec, COMPOSITE) {
        return Err(not_yet("addplot", rest));
    }
    if spec.kind == PlotKind::Graph {
        return Err(missing("plot region of twoway".into()));
    }
    if let Some(n) = numbers.iter().find(|&&n| n > spec.panels.len()) {
        return Err(missing(format!("panel {n}")));
    }
    let plots = rest[at + 1..].to_string();
    let (_, columns) = read_twoway(session, &plots)?;
    with_lag_columns(session, &columns, |session| {
        let name = spec.name.clone().unwrap_or_else(|| "Graph".into());
        let mut spec = add_plots(session, spec, plots, &numbers)?;
        spec.id.clear();
        spec.command = Some(format!("addplot {}", rest.trim()));
        let target = GraphTarget {
            name: Some((name, true)),
            ..GraphTarget::default()
        };
        record_plot(session, spec, target)
    })
}

/// `spec` with `plots` and their options, in the panels with these `numbers` or in all.
fn add_plots(
    session: &StataSession,
    mut spec: PlotSpec,
    plots: String,
    numbers: &[usize],
) -> Result<PlotSpec, SessionError> {
    // Black-box Stata 19.5: the axes keep their formats, whatever the new variables have.
    let format_of = |axis: u8| Some((axis, axis_format(&spec, axis)?));
    let mut gopts = GraphOptions {
        add_plots: [Some(plots), None],
        rescaling: Some(None),
        axis_formats: (0..=9).filter_map(format_of).collect(),
        ..GraphOptions::default()
    };
    let drawn = gopts.draw_added(session, next_slot(&spec));
    for (is_given, name) in [
        (gopts.by.is_some(), "by"),
        (gopts.name.is_some(), "name"),
        (gopts.saving_seen, "saving"),
        (gopts.nodraw, "nodraw"),
    ] {
        if is_given {
            return Err(SessionError::option_not_allowed(name));
        }
    }
    drawn?;
    // Black-box Stata 19.5: the text of a title for an axis that is not there is r(133), and any other
    // option for it r(198).
    let graphs = || std::iter::once(&spec).chain(&gopts.added);
    let has_axis = |axis: u8| {
        let mut graphs = graphs();
        graphs.any(|spec| (0..spec.layers.len()).any(|i| layer_axes(spec, i).contains(&axis)))
    };
    for &(is_y, axis, has_text) in &gopts.other_axes {
        let is_there = match is_y {
            true => has_axis(axis),
            false => graphs().any(|spec| {
                let axes = spec
                    .metadata
                    .get(OTHER_X)
                    .and_then(serde_json::Value::as_array);
                axes.is_some_and(|axes| axes.contains(&json!(axis)))
            }),
        };
        if !is_there {
            let code = if has_text { 133 } else { 198 };
            return Err(SessionError::runtime(
                code,
                format!("axis({axis}) not found"),
            ));
        }
        if has_text && !is_y {
            return Err(not_yet("addplot", "with a title of the second x axis"));
        }
    }
    // Black-box Stata 19.5: `below` changes nothing.
    gopts.below = false;
    let Some(mut added) = gopts.added.take() else {
        return Ok(spec);
    };
    if spec.kind == PlotKind::Coefplot && !added.layers.is_empty() {
        return Err(not_yet("addplot", "with plots on a coefplot"));
    }
    // Stata mixes labels without a new list, value labels and `nolabels` with what is there.
    for (axis, labels) in &gopts.labels {
        let rule = spec.metadata.get(&format!("labels_{axis}"));
        let has_ticks = [!spec.x_ticks.is_empty(), !spec.y_ticks.is_empty()];
        let has_own = rule.is_some() || has_ticks.get(usize::from(*axis)) == Some(&true);
        let is_more = (labels.lists.iter()).all(|list| list.first().is_none_or(|of| of == "#"));
        let is_kept = rule.is_some_and(|of| of["hidden"] == true || of["names"] != json!({}));
        if labels.has_names.is_some() || has_own && is_more || is_kept {
            return Err(not_yet("addplot", "with these labels of an axis"));
        }
    }
    let has_panels = !spec.panels.is_empty();
    let has_titles = [&gopts.title, &gopts.subtitle, &gopts.note, &gopts.caption]
        .into_iter()
        .chain([&gopts.x_title, &gopts.t_title, &gopts.y_title])
        .any(Option::is_some)
        || !gopts.right_titles.is_empty();
    let is_partial = !numbers.is_empty() && !(1..=spec.panels.len()).all(|n| numbers.contains(&n));
    let has_axes = !(added.x_lines.is_empty()
        && added.y_lines.is_empty()
        && gopts.labels.is_empty()
        && gopts.ranges.is_empty()
        && gopts.scales.is_empty()
        && gopts.t_ranges.is_empty());
    let legend = &gopts.legend;
    let has_legend = legend.on || legend.order.is_some() || legend.position.is_some();
    if has_panels && (has_titles || has_legend || is_partial && has_axes) {
        // These belong to the panels, not to the whole graph.
        return Err(not_yet("addplot", "with these options for panels"));
    }
    // Black-box Stata 19.5: panels have no legend that this could take away.
    gopts.legend.off &= !has_panels;

    // Black-box Stata 19.5: `xtitle("")` takes the old title away, `title("")` does not.
    for (old, new, is_new) in [
        (&mut spec.title, &added.title, added.title.is_some()),
        (
            &mut spec.subtitle,
            &added.subtitle,
            added.subtitle.is_some(),
        ),
        (&mut spec.note, &added.note, added.note.is_some()),
        (
            &mut spec.x_title,
            &added.x_title,
            gopts.x_title.is_some() || gopts.t_title.is_some(),
        ),
        (&mut spec.y_title, &added.y_title, gopts.y_title.is_some()),
    ] {
        if is_new {
            old.clone_from(new);
        }
    }
    let used = (0..spec.layers.len()).flat_map(|i| layer_axes(&spec, i));
    let used: Vec<u8> = used.collect();
    for axis in 2..=9 {
        let key = format!("y{axis}_title");
        if let Some(lines) = gopts.right_titles.get(&axis) {
            spec.metadata.remove(&key);
            if !lines.is_empty() {
                added.metadata.insert(key, json!(lines.join("\n")));
            }
        } else if used.contains(&axis) {
            added.metadata.remove(&key);
        }
    }
    spec.x_lines.append(&mut added.x_lines);
    spec.y_lines.append(&mut added.y_lines);
    if let Some(serde_json::Value::Array(new)) = added.metadata.remove(LINE_COLORS) {
        let old = spec.metadata.entry(LINE_COLORS.to_string());
        let old = old.or_insert_with(|| json!([])).as_array_mut();
        old.into_iter().for_each(|old| old.extend(new.clone()));
    }
    if gopts.rescaling == Some(Some(false)) {
        let mut axes = (0..added.layers.len()).flat_map(|i| layer_axes(&added, i));
        if axes.any(|axis| !used.contains(&axis)) {
            return Err(not_yet("addplot", "norescaling with a new axis"));
        }
        let all = (0..added.layers.len()).map(|i| (i.to_string(), json!(true)));
        let all: serde_json::Map<_, _> = all.collect();
        added.metadata.insert(UNSCALED.into(), all.into());
    } else {
        spec.metadata.remove(UNSCALED);
        free_axes(&mut spec);
    }
    // The axes that the new options name.
    let ticks = [
        (&mut spec.x_ticks, &mut added.x_ticks),
        (&mut spec.y_ticks, &mut added.y_ticks),
    ];
    for (axis, (old, new)) in (0..).zip(ticks) {
        if gopts.labels.contains_key(&axis) {
            *old = std::mem::take(new);
            spec.metadata.remove(&format!("labels_{axis}"));
        }
    }
    let is_axis = |key: &str| {
        ["labels_", "range_", "format_"]
            .iter()
            .any(|of| key.starts_with(of))
    };
    let axes = added.metadata.iter().filter(|(key, _)| is_axis(key));
    spec.metadata
        .extend(axes.map(|(key, value)| (key.clone(), value.clone())));
    for (axis, _) in gopts.scales.keys() {
        Switches::of(&added, *axis).put(&mut spec, *axis);
    }

    // Black-box Stata 19.5: only `on` brings back a legend that was off, but `kdensity` gets one.
    let is_kdensity = spec
        .command
        .as_deref()
        .is_some_and(|c| c.trim_start().starts_with("kd"));
    let is_off = match spec.metadata.remove(LEGEND_OFF) {
        Some(is_asked) => is_asked == true || !is_kdensity,
        None => spec.kind != PlotKind::Twoway && !spec.legend.show,
    };
    gopts.legend.off |= is_off && !gopts.legend.on;
    gopts.legend.labels.clear();
    if !has_panels {
        let labels = (0..spec.layers.len()).map(|i| own_name(&spec, i)).collect();
        let shown = (1..=spec.layers.len()).collect();
        gopts.added = Some(added);
        finish_layers(session, &mut spec, &mut gopts, labels, shown, false, false)?;
        if gopts.legend.off {
            spec.metadata.insert(LEGEND_OFF.into(), json!(true));
        }
        return Ok(spec);
    }
    let mut order = Vec::new();
    for (n, panel) in (1..).zip(&spec.panels) {
        let is_here = |i: &usize| spec.layers[*i].panel() == Some(panel.id.as_str());
        let own = (0..spec.layers.len()).filter(is_here);
        order.extend(own.map(|i| (false, i, None)));
        if numbers.is_empty() || numbers.contains(&n) {
            let new = 0..added.layers.len();
            order.extend(new.map(|i| (true, i, Some(panel.id.clone()))));
        }
    }
    merge_layers(&mut spec, added, &order);
    if gopts.legend.off {
        spec.metadata.insert(LEGEND_OFF.into(), json!(true));
        spec.legend.show = false;
    }
    // The legend has the plots of the first panel.
    let first = spec.layers.first().and_then(PlotLayer::panel);
    let is_first = |i: &usize| spec.layers[*i].panel() == first;
    let first: Vec<usize> = (0..spec.layers.len()).filter(is_first).collect();
    let labels: Vec<String> = first.iter().map(|&i| own_name(&spec, i)).collect();
    let all: Vec<usize> = (0..labels.len()).collect();
    (spec.metadata).insert("series_count".into(), json!(all.len()));
    (spec.metadata).insert("legend_order".into(), json!(all));
    spec.legend.labels = labels;
    Ok(spec)
}

/// The format of the labels of an axis, or of its variable.
fn axis_format(spec: &PlotSpec, axis: u8) -> Option<String> {
    let given = spec.metadata.get(&format!("labels_{axis}"));
    let given = given.and_then(|rule| rule["format"].as_str());
    let of_var = || spec.metadata.get(&format!("format_{axis}"))?.as_str();
    given.or_else(of_var).map(String::from)
}

/// The name of layer `i` before `legend()` gave it another one.
fn own_name(spec: &PlotSpec, i: usize) -> String {
    let name = spec.metadata.get(OWN_NAMES);
    let name = name.and_then(|names| names.get(i.to_string())?.as_str());
    name.map_or_else(|| marginsplot::layer_label(&spec.layers[i]), String::from)
}

/// Take the ranges and the round labels off the axes, which then have the usual ones for all plots
/// next to the labels given one by one, except on an axis of dates (black-box Stata 19.5).
fn free_axes(spec: &mut PlotSpec) {
    (spec.x_range, spec.y_range) = (None, None);
    spec.metadata.retain(|key, _| !key.starts_with("range_"));
    for axis in 0..=9 {
        let key = format!("labels_{axis}");
        let format = axis_format(spec, axis).unwrap_or_default();
        let mut rule = spec.metadata.remove(&key).unwrap_or(json!({}));
        let of_right = serde_json::from_value(rule["ticks"].take());
        let mut of_right: Vec<AxisTick> = of_right.unwrap_or_default();
        let ticks = match axis {
            0 => &mut spec.x_ticks,
            1 => &mut spec.y_ticks,
            _ => &mut of_right,
        };
        let round: Vec<f64> = serde_json::from_value(rule["round"].take()).unwrap_or_default();
        // Days and weeks, not months and longer.
        let format = format.trim_start_matches(['%', '-']);
        let is_date = ["d", "td", "tw"].iter().any(|of| format.starts_with(of));
        ticks.retain(|tick| !is_date && !round.contains(&tick.value));
        rule["count"] = json!(null);
        if !ticks.is_empty() || !rule["format"].is_null() || rule["hidden"] == true {
            if axis > 1 && !ticks.is_empty() {
                rule["ticks"] = json!(ticks);
            }
            spec.metadata.insert(key, rule);
        }
    }
}
