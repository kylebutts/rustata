//! Colors given in a do-file. They win over the house palette, which draws all other plots.
//!
//! The names, the numbers and the rules here are those of black-box Stata 19.5, read from the
//! graphs that it exports. A color is `#rrggbb`, `#rrggbbaa` with an opacity, or `none`.

use super::symbols::{Look, Symbol, plot_style};
use super::*;

/// The colors with a name.
const NAMES: &str = "\
    black 000000 blue 0000ff bluishgray d9e6eb bluishgray8 d2d7e4 brown 9c8847 chocolate 804000 \
    cranberry c10534 cyan 00ffff dimgray e8e8e8 dkgreen 006000 dknavy 1e2d53 dkorange e37e00 \
    ebblue 008bbc ebg c6d3df edkbg b2bfcb edkblue 3e647d eggshell fffbf0 eltblue 82c0e9 \
    eltgreen 97b6b0 emerald 2d6d66 emidblue 7b92a8 erose bfa19c forest_green 55752f gold ffd200 \
    gray 808080 green 008000 khaki cac27e lavender 938dd2 lime 00ff00 ltblue add8e6 \
    ltbluishgray eaf2f3 ltbluishgray8 e1e6f0 ltkhaki e5daa5 magenta ff00ff maroon 90353b \
    midblue 0080ff midgreen 00b000 mint 00ff80 navy 1a476f navy8 273f6f olive 5c4717 \
    olive_teal c0dcc0 orange ff7f00 orange_red ff4500 pink ff0080 purple 800080 red ff0000 \
    sand d9c263 sandb ffe474 sienna a0522d stblue 1a85ff stc1 1a85ff stc2 d41159 stc3 00bf7f \
    stc4 ffd400 stc5 4f2c99 stc6 ff6333 stc7 4db7ff stc8 7c0015 stc9 0fefaf stc10 faa307 \
    stc11 758bfd stc12 fed9b7 stc13 08234c stc14 f88dad stc15 0f5156 stgreen 00bf7f stone d7d29e \
    stred d41159 styellow ffd400 sunflowerlime eaffaa teal 6e8e84 white ffffff yellow ffff00 \
    foreground 000000 fg 000000 background ffffff bg ffffff";

/// The color of a name, or of three or four numbers.
fn rgb(text: &str) -> Option<[u8; 3]> {
    let of_hex = |hex: &str| {
        let number = u32::from_str_radix(hex, 16).ok().filter(|_| hex.len() == 6);
        number.map(|v| [(v >> 16) as u8, (v >> 8) as u8, v as u8])
    };
    if let Some(hex) = text.strip_prefix('#') {
        return of_hex(hex);
    }
    let mut names = NAMES.split_whitespace();
    while let (Some(name), Some(hex)) = (names.next(), names.next()) {
        if name == text {
            return of_hex(hex);
        }
    }
    if let Some(number) = text.strip_prefix("gs") {
        let level = number.parse::<u8>().ok().filter(|n| *n <= 16)?;
        return (level.to_string() == number).then(|| [level.saturating_mul(16); 3]);
    }
    let (is_hsv, list) = match text.strip_prefix("hsv ") {
        Some(list) => (true, list),
        None => (false, text),
    };
    let numbers = list.split_whitespace().map(|word| word.parse::<f64>().ok());
    let numbers: Vec<f64> = numbers.collect::<Option<_>>()?;
    let is_byte = |v: &f64| v.fract() == 0.0 && (0.0..=255.0).contains(v);
    match numbers[..] {
        [h, s, v] if is_hsv && [s, v].iter().all(|v| (0.0..=1.0).contains(v)) => {
            let channel = |n: f64| {
                let k = (n + h / 60.0).rem_euclid(6.0);
                (255.0 * v * (1.0 - s * k.min(4.0 - k).clamp(0.0, 1.0))) as u8
            };
            Some([channel(5.0), channel(3.0), channel(1.0)])
        }
        _ if is_hsv => None,
        [r, g, b] if numbers.iter().all(is_byte) => Some([r as u8, g as u8, b as u8]),
        [_, _, _, black] => {
            let is_share = numbers.iter().all(|v| (0.0..=1.0).contains(v));
            if !is_share && !numbers.iter().all(is_byte) {
                return None;
            }
            let unit = if is_share { 255.0 } else { 1.0 };
            let byte = |v: f64| (unit * v).floor();
            let channel = |k: usize| (255.0 - byte(numbers[k]) - byte(black)).max(0.0) as u8;
            Some([channel(0), channel(1), channel(2)])
        }
        _ => None,
    }
}

/// `v` at the intensity `by`: below 1 it is nearer to white, above 1 nearer to black.
fn intense(color: [u8; 3], by: f64) -> [u8; 3] {
    color.map(|v| {
        let v = f64::from(v);
        let v = if by > 1.0 {
            v / by
        } else {
            v * by + 255.0 * (1.0 - by)
        };
        (v + 0.5).floor() as u8
    })
}

/// The color that `text` names, with its `*#` and `%#`, which may also stand alone and then change
/// the color `usual`. None for no color, as `.`, or one that Stata does not take.
fn read(text: &str, usual: &str) -> Option<String> {
    let text = strip_enclosing_quotes(text).trim();
    let end = text.find(['%', '*']).unwrap_or(text.len());
    let (name, mut rest) = text.split_at(end);
    let name = name.trim();
    if matches!(text, "" | "." | ".." | "=") {
        return None;
    }
    if name == "none" || name.is_empty() && usual == "none" {
        return Some("none".into());
    }
    let mut color = match name {
        "" => rgb(usual.get(..7)?)?,
        _ if name.starts_with('#') => rgb(name)?,
        _ => rgb(name).unwrap_or_default(),
    };
    let mut opacity = 100.0;
    while let Some(mark) = rest.chars().next() {
        let end = rest[1..].find(['%', '*']).map_or(rest.len(), |at| at + 1);
        let number = rest[1..end].trim();
        rest = &rest[end..];
        // One of each is all that Stata takes.
        if rest.contains(mark) {
            return None;
        }
        if number.is_empty() {
            continue;
        }
        let number: f64 = number.parse().ok().filter(|v| *v >= 0.0)?;
        if mark == '*' {
            color = intense(color, number);
        } else if number <= 100.0 {
            opacity = number;
        } else {
            return None;
        }
    }
    let [r, g, b] = color;
    let mut color = format!("#{r:02x}{g:02x}{b:02x}");
    if opacity < 100.0 {
        let _ = write!(color, "{:02x}", (opacity * 2.55).round() as u8);
    }
    Some(color)
}

/// The color that `raw` names, without its opacity; None if there is no such color.
pub(crate) fn resolve_stata_color(raw: &str) -> Option<String> {
    let text = strip_enclosing_quotes(raw.trim()).to_ascii_lowercase();
    rgb(text.split(['%', '*']).next()?.trim())?;
    Some(read(&text, "")?[..7].to_string())
}

/// The attribute `name` with `color`, and that of its opacity if it has one.
pub(super) fn paint_attr(name: &str, color: &str) -> String {
    let opacity = color.get(7..9).and_then(|v| u8::from_str_radix(v, 16).ok());
    match opacity {
        Some(v) => {
            let (color, opacity) = (&color[..7], f64::from(v) / 255.0);
            format!("{name}=\"{color}\" {name}-opacity=\"{opacity:.2}\"")
        }
        None => format!("{name}=\"{color}\""),
    }
}

/// The attributes of the markers of a layer with the color `usual` and, unless a do-file gives
/// their color, this `opacity` and a `ring` around them.
pub(super) fn marker_attrs(
    style: &LayerStyle,
    usual: &str,
    opacity: Option<&str>,
    ring: Option<&str>,
    look: Look,
) -> String {
    if matches!(look, Look::Hollow | Look::Lines) {
        // The fill of a hollow symbol says nothing about its outline.
        let fill = style.fill.as_deref();
        let fill = fill.filter(|fill| look == Look::Lines || *fill != "none");
        let col = style.outline.as_deref().or(fill).unwrap_or(usual);
        let fill = match look {
            Look::Lines => paint_attr("fill", col),
            _ => "fill=\"none\"".into(),
        };
        return format!("{fill} {} stroke-width=\"1.5\"", paint_attr("stroke", col));
    }
    let ring = ring.filter(|_| look != Look::Point);
    let opacity = opacity.map_or(String::new(), |v| format!(" fill-opacity=\"{v}\""));
    let is_hollow = hollow(style) || style.marker.as_deref() == Some("capsym-hollow");
    if is_hollow && style.fill.is_none() {
        let stroke = paint_attr("stroke", style.outline.as_deref().unwrap_or(usual));
        return format!("fill=\"{CANVAS}\"{opacity} {stroke} stroke-width=\"1.5\"");
    }
    let fill = match &style.fill {
        Some(fill) => paint_attr("fill", fill),
        None => format!("fill=\"{usual}\"{opacity}"),
    };
    // Markers without a fill have no ring.
    let ring = ring.filter(|_| style.fill.as_deref() != Some("none"));
    match (&style.outline, ring) {
        (Some(line), _) => format!("{fill} {} stroke-width=\"1\"", paint_attr("stroke", line)),
        (None, Some(w)) => format!("{fill} stroke=\"{CANVAS}\" stroke-width=\"{w}\""),
        (None, None) => fill,
    }
}

/// The color options of a plot, the last of each that is not empty, with a word for each variable;
/// for `bar(1, )` and the like (then `true`) those of each, which win over all of those before.
#[derive(Debug, Clone, Default)]
pub(super) struct ColorOptions(Vec<BTreeMap<&'static str, String>>, bool);

/// The options, and their shortest forms.
const OPTIONS: [(&str, usize); 25] = [
    ("color", 3),
    ("fcolor", 2),
    ("lcolor", 2),
    ("mcolor", 2),
    ("mfcolor", 3),
    ("mlcolor", 3),
    ("bcolor", 2),
    ("acolor", 2),
    ("bfcolor", 3),
    ("afcolor", 3),
    ("blcolor", 3),
    ("alcolor", 3),
    ("clcolor", 3),
    ("fintensity", 2),
    ("bfintensity", 3),
    ("afintensity", 3),
    ("lstyle", 2),
    ("bstyle", 3),
    ("astyle", 3),
    ("mstyle", 3),
    ("mlstyle", 3),
    ("blstyle", 3),
    ("alstyle", 3),
    ("clstyle", 3),
    ("msymbol", 1),
];
/// The options of each part of a plot, the strongest last (black-box Stata 19.5); and, if that is
/// another order, those in `bar(1, )` and the like, where every color wins over every style.
const LINE: &str = "color lstyle lcolor clstyle clcolor";
const EDGE: [&str; 2] = [
    "color lstyle lcolor astyle acolor alstyle alcolor bstyle bcolor blstyle blcolor",
    "bstyle lstyle blstyle bcolor color blcolor lcolor",
];
const FILL: [&str; 2] = [
    "color astyle acolor afcolor bstyle bcolor bfcolor fcolor",
    "bstyle bcolor color bfcolor fcolor",
];
const MARKER: &str = "color mstyle mcolor";
const MARKER_FILL: [&str; 2] = ["color mstyle mcolor mfcolor", "color mstyle mfcolor mcolor"];
const MARKER_LINE: [&str; 2] = [
    "color mstyle mcolor mlstyle mlcolor",
    "color mstyle mlstyle mcolor mlcolor",
];

/// The color of the style `word` that the option `name` gives, such as `p3` or `p3line`.
fn style_color(name: &str, word: &str) -> Option<String> {
    let parts = match name {
        "mstyle" => "box arrow dot",
        "bstyle" | "astyle" => "bar box area pie",
        _ => "line mark bar box area arrow boxmark solid",
    };
    let slot = plot_style(word, parts)?;
    Some(color((slot % SERIES_PALETTE.len()) as u8).to_string())
}

/// The number of `fintensity(text)`, as a share. Black-box Stata 19.5: any other word is 100.
pub(super) fn intensity(text: &str) -> f64 {
    let text = text.trim().trim_start_matches("inten");
    let number = text.parse::<f64>().ok().filter(|v| *v >= 0.0);
    number.map_or(1.0, |v| v / 100.0)
}

impl ColorOptions {
    /// Take `opt` if it is one of these.
    pub(super) fn take(&mut self, opt: &ParsedOption) -> bool {
        let is_it = |of: &&(&str, usize)| opt.arg.is_some() && opt_is(&opt.name, of.0, of.1);
        let Some((name, _)) = OPTIONS.iter().find(is_it) else {
            return false;
        };
        if opt.is_given() {
            // `red..` is `red ..`.
            let text = opt.arg.as_deref().unwrap_or("").replace("..", " ..");
            if self.0.is_empty() {
                self.0.push(BTreeMap::new());
            }
            self.0[0].insert(name, text);
        }
        true
    }

    /// The options in the text of `bar(#, text)` and the like, where a list is no color.
    pub(super) fn read(text: &str) -> Result<Self, SessionError> {
        let mut colors = Self(Vec::new(), true);
        for opt in graph_options(text)? {
            let known = colors.0.iter().map(BTreeMap::len).sum::<usize>();
            let is_new = |colors: &Self| colors.0.iter().map(BTreeMap::len).sum::<usize>() > known;
            // Black-box Stata 19.5: the same one twice is r(198).
            if colors.take(&opt) && opt.is_given() && !is_new(&colors) {
                return Err(SessionError::option_not_allowed(&opt.name));
            }
        }
        for text in colors.0.iter_mut().flat_map(BTreeMap::values_mut) {
            *text = format!("\"{}\"", strip_enclosing_quotes(text.trim()));
        }
        Ok(colors)
    }

    /// Those of the `options` that hold here.
    fn of<'a>(&self, options: [&'a str; 2]) -> &'a str {
        options[usize::from(self.1)]
    }

    /// The color that `options` give the `k`-th variable, which without them has the color `usual`.
    fn pick(&self, k: usize, options: &str, usual: &str) -> Option<String> {
        let given = |of| {
            let names = options.split(' ');
            names.filter_map(move |name| Some((name, BTreeMap::get(of, name)?)))
        };
        let words = self.0.iter().flat_map(given);
        // Black-box Stata 19.5: the opacity stays that of the weaker option, also with `none` in
        // between, unless a style follows; the intensity does not stay.
        let mut opacity = usual.get(7..9).unwrap_or("").to_string();
        words.fold(None, |color: Option<String>, (name, list)| {
            let word = list_word(list, k);
            let mut own = match name.ends_with("style") {
                true => style_color(name, &word).inspect(|_| opacity.clear()),
                false => read(&word, color.as_deref().unwrap_or(usual)),
            };
            if let Some(own) = own.as_mut().filter(|own| *own != "none") {
                if word.contains('%') {
                    opacity = own[7..].to_string();
                } else {
                    own.truncate(7);
                    own.push_str(&opacity);
                }
            }
            own.or(color)
        })
    }

    /// The fill and the outline of a slice of a pie, whose fill has the intensity `by`. Black-box
    /// Stata 19.5: the outline has no opacity.
    pub(super) fn slice(&self, usual: &str, by: f64) -> [String; 2] {
        let color = self.pick(0, "color", usual);
        let color = color.unwrap_or_else(|| usual.to_string());
        let fill = match color.get(..7).and_then(rgb) {
            Some(rgb) => {
                let [r, g, b] = intense(rgb, by);
                format!("#{r:02x}{g:02x}{b:02x}{}", &color[7..])
            }
            None => color.clone(),
        };
        [fill, color.get(..7).unwrap_or(&color).to_string()]
    }

    /// The color of a line of the `k`-th variable.
    pub(super) fn line(&self, k: usize, usual: &str) -> Option<String> {
        self.pick(k, LINE, usual)
    }

    /// The color of the curve of `normopts()` and the like, which take no `color()`.
    pub(super) fn curve(&self, usual: &str) -> Option<String> {
        self.pick(0, "lcolor clcolor", usual)
    }

    /// The word of the last `msymbol()`.
    pub(super) fn symbol(&self) -> String {
        let text = self.0.iter().rev().find_map(|of| of.get("msymbol"));
        text.map_or(".".into(), |text| list_word(text, 0))
    }

    /// Whether the markers of the `k`-th variable have neither a fill nor an outline.
    pub(super) fn hide_markers(&self, k: usize) -> bool {
        let is_none = |options| self.pick(k, self.of(options), INK).as_deref() == Some("none");
        is_none(MARKER_FILL) && is_none(MARKER_LINE)
    }

    fn intensity(&self) -> Option<f64> {
        let names = ["fintensity", "afintensity", "bfintensity"];
        let text = |of| names.iter().find_map(|name| BTreeMap::get(of, name));
        let text = self.0.iter().rev().find_map(text);
        text.map(|text| intensity(&list_word(text, 0)))
    }

    /// The fill and the outline of an area or a bar of the `k`-th variable; the fill has the
    /// intensity `usually` without `fintensity()`.
    pub(super) fn area(&self, k: usize, usual: &str, usually: f64) -> [Option<String>; 2] {
        let by = self.intensity().unwrap_or(usually);
        let fill = self.pick(k, self.of(FILL), usual).map(|fill| match by {
            0.0 => "none".to_string(),
            _ if fill == "none" => fill,
            _ => match rgb(&fill[..7]) {
                Some(color) => {
                    let [r, g, b] = intense(color, by);
                    format!("#{r:02x}{g:02x}{b:02x}{}", &fill[7..])
                }
                None => fill,
            },
        });
        [fill, self.pick(k, self.of(EDGE), usual)]
    }

    /// The fill and the outline of the bar that stands for the dots of `graph dot`.
    pub(super) fn dot(&self, usual: &str) -> [Option<String>; 2] {
        [MARKER_FILL, MARKER_LINE].map(|options| self.pick(0, self.of(options), usual))
    }

    /// Give `layer`, which draws the `k`-th variable with the marker `symbol`, its colors. A
    /// confidence band `is_band`. The fill of areas has the intensity `usually`.
    pub(super) fn paint(
        &self,
        k: usize,
        layer: &mut PlotLayer,
        symbol: &str,
        is_band: bool,
        usually: f64,
    ) {
        if self.0.is_empty() {
            return;
        }
        let usual = color(layer.palette_slot().unwrap_or(0));
        let marker = layer_style(layer).marker.clone().unwrap_or_default();
        let is_range = matches!(layer, PlotLayer::Rcap { .. });
        let has_markers = draws_markers(layer);
        let is_filled = match layer {
            PlotLayer::Bar { .. }
            | PlotLayer::Area { .. }
            | PlotLayer::Rarea { .. }
            | PlotLayer::Histogram { .. } => true,
            _ => is_range && marker.starts_with("rbar"),
        };
        let is_area = matches!(layer, PlotLayer::Area { .. });
        let is_scatter = matches!(layer, PlotLayer::Scatter { .. });
        let style = layer_style_mut(layer);
        if is_filled {
            [style.fill, style.outline] = self.area(k, usual, usually);
            if style.fill.as_deref() == Some("none") {
                // An outline is then all that there is to see.
                style.outline.get_or_insert_with(|| usual.to_string());
            }
            if is_area && let Some(by) = self.intensity() {
                style.fill_opacity = Some(by.min(1.0));
            }
            return;
        }
        if !is_scatter {
            let options = if is_band || is_range {
                self.of(EDGE)
            } else {
                LINE
            };
            style.color = self.pick(k, options, usual).or(style.color.take());
        }
        if has_markers {
            let whole = self.pick(k, MARKER, usual).filter(|color| color != "none");
            let mut fill = self.pick(k, self.of(MARKER_FILL), usual);
            let mut line = self.pick(k, self.of(MARKER_LINE), usual);
            // Black-box Stata 19.5: hollow symbols have no fill, crosses are only lines, and points
            // have no outline.
            let look = Symbol::read(symbol).look;
            match look {
                Look::Hollow => fill = line.as_ref().map(|_| "none".to_string()),
                Look::Lines => fill.clone_from(&line),
                Look::Point => line.clone_from(&fill),
                Look::Filled => {}
            }
            if fill != line || look == Look::Hollow && line.is_some() {
                style.outline = Some(line.unwrap_or_else(|| usual.to_string()));
            }
            // A line with a color of its own leaves the markers theirs.
            let own = (!is_scatter && style.color.is_some()).then(|| usual.to_string());
            if fill.is_none() && marker.ends_with("hollow") {
                style.outline = style.outline.take().or(own);
            } else {
                style.fill = fill.or(own);
            }
            if is_scatter {
                style.color = whole.or(style.color.take());
            }
        }
    }
}

/// The colors that options such as `bar(#, options)` give, in their order: the numbers that one
/// names, or all, and its options.
#[derive(Default)]
pub(super) struct NumberedColors(Vec<(Option<Vec<f64>>, ColorOptions)>);

/// The number in front of the options in `opt`, or, if it `takes_list`, the list; `None` for all.
pub(super) fn numbers(
    opt: &ParsedOption,
    takes_list: bool,
) -> Result<Option<Vec<f64>>, SessionError> {
    let list = split_options(opt.arg.as_deref().unwrap_or("")).0;
    let invalid = || SessionError::syntax(format!("option {}() invalid", opt.name));
    let numbers = match list.trim() {
        "_all" if takes_list => return Ok(None),
        "" => return Err(SessionError::runtime(100, "a number is required")),
        list if takes_list => crate::runtime::control_flow::expand_numlist(list)?,
        one => vec![one.parse().map_err(|_| invalid())?],
    };
    let is_number = |n: &f64| n.fract() == 0.0 && *n >= 1.0;
    if !numbers.iter().all(is_number) {
        return Err(invalid());
    }
    Ok(Some(numbers))
}

impl NumberedColors {
    /// Take the option `opt`, which names one number.
    pub(super) fn take(&mut self, opt: &ParsedOption) -> Result<(), SessionError> {
        let text = split_options(opt.arg.as_deref().unwrap_or("")).1;
        self.add(numbers(opt, false)?, text)
    }

    /// Take the options `text` for these `numbers`.
    pub(super) fn add(
        &mut self,
        numbers: Option<Vec<f64>>,
        text: &str,
    ) -> Result<(), SessionError> {
        self.0.push((numbers, ColorOptions::read(text)?));
        Ok(())
    }

    /// The options for number `n`.
    pub(super) fn of(&self, n: usize) -> ColorOptions {
        let names = |of: &&(Option<Vec<f64>>, ColorOptions)| {
            of.0.as_ref()
                .is_none_or(|numbers| numbers.contains(&(n as f64)))
        };
        let options = self.0.iter().filter(names);
        let options = options.flat_map(|(_, colors)| colors.0.clone());
        ColorOptions(options.collect(), true)
    }
}

/// The color of a text with `color(text)`.
pub(super) fn text_color(text: &str) -> Option<String> {
    read(text, INK)
}

/// Whether white text is easier to read on `color` than black text.
pub(super) fn is_dark(color: &str) -> bool {
    // An opacity below a half lets the white behind it through.
    let is_pale = color.get(7..9).is_some_and(|opacity| opacity < "80");
    let rgb = color.get(..7).and_then(rgb).filter(|_| !is_pale);
    rgb.is_some_and(|[r, g, b]| {
        0.299 * f64::from(r) + 0.587 * f64::from(g) + 0.114 * f64::from(b) < 140.0
    })
}

/// The color in the options of `xline()` or `yline()`, whose text is `arg`.
pub(super) fn line_color(arg: &str) -> Result<Option<String>, SessionError> {
    let colors = ColorOptions::read(split_options(arg).1)?;
    Ok(colors.pick(0, "lcolor", REFLINE))
}
