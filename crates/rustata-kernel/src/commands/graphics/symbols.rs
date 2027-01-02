//! The symbols of markers that `msymbol()` names, and the numbers of styles such as `p3`.
//!
//! The words and the outlines are those of black-box Stata 19.5, read from the graphs that it
//! exports. Any other word is a circle there too.

use super::*;

/// How a symbol takes its color.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Look {
    Filled,
    /// Only an outline, without a fill.
    Hollow,
    /// Lines, which have one color, as does the filled head of an arrow.
    Lines,
    /// A dot without an outline.
    Point,
}

/// A symbol: the SVG path of its outline, where 1 is the radius of a normal circle, or `None` for
/// a circle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Symbol {
    outline: Option<&'static str>,
    size: f64,
    pub(super) look: Look,
}

const DIAMOND: &str = "M 0 -1.41 L 1.41 0 L 0 1.41 L -1.41 0 Z";
const TRIANGLE: &str = "M 0 -1.48 L 1.28 .74 L -1.28 .74 Z";
const SQUARE: &str = "M -1 -1 L 1 -1 L 1 1 L -1 1 Z";
/// The sizes of filled and of hollow symbols, the normal ones first.
const SIZES: [[f64; 2]; 2] = [[1.0, 0.775], [0.776, 0.551]];
const TRIANGLE_SIZES: [[f64; 2]; 2] = [[1.0, 0.827], [0.698, 0.525]];
/// A point of this size is still there in an image.
const POINT: f64 = 0.25;

impl Symbol {
    pub(super) const CIRCLE: Self = Self {
        outline: None,
        size: 1.0,
        look: Look::Filled,
    };

    /// The symbol `word`.
    pub(super) fn read(word: &str) -> Self {
        // Hollow symbols have an `h`, or `_hollow` after the long name.
        let hollow = word.strip_suffix("_hollow").filter(|name| name.len() > 1);
        let hollow = hollow.or_else(|| word.strip_suffix('h').filter(|name| name.len() == 1));
        let (outline, is_small) = match hollow.unwrap_or(word) {
            "O" | "circle" => (None, false),
            "o" | "smcircle" => (None, true),
            "D" | "diamond" => (Some(DIAMOND), false),
            "d" | "smdiamond" => (Some(DIAMOND), true),
            "T" | "triangle" => (Some(TRIANGLE), false),
            "t" | "smtriangle" => (Some(TRIANGLE), true),
            "S" | "square" => (Some(SQUARE), false),
            "s" | "smsquare" => (Some(SQUARE), true),
            _ if hollow.is_some() => return Self::CIRCLE,
            "p" | "point" => {
                return Self {
                    size: POINT,
                    look: Look::Point,
                    ..Self::CIRCLE
                };
            }
            _ => return Self::lines(word).unwrap_or(Self::CIRCLE),
        };
        let sizes = match outline {
            Some(TRIANGLE) => TRIANGLE_SIZES,
            _ => SIZES,
        };
        Self {
            outline,
            size: sizes[usize::from(hollow.is_some())][usize::from(is_small)],
            look: match hollow {
                Some(_) => Look::Hollow,
                None => Look::Filled,
            },
        }
    }

    /// The symbol `word` if that is one of lines.
    fn lines(word: &str) -> Option<Self> {
        let plus = "M -.776 0 L .776 0 M 0 -.776 L 0 .776";
        let cross = "M -.55 -.55 L .55 .55 M -.55 .55 L .55 -.55";
        let hook = "M -.894 -1.033 L 0 .516 M .894 -1.033 L 0 .516";
        let (outline, size) = match word {
            "+" | "plus" => (plus, 1.0),
            "smplus" => (plus, 0.71),
            "X" => (cross, 1.0),
            "x" | "smx" => (cross, 0.71),
            "lgx" => (cross, 1.41),
            "|" | "pipe" => ("M 0 -.776 L 0 .776", 1.0),
            "V" => (hook, 1.0),
            "v" | "smv" => (hook, 0.752),
            "a" | "arrow" => (
                "M -.518 0 L 0 -.776 M .518 0 L 0 -.776 M 0 -.776 L 0 .776",
                1.0,
            ),
            "A" | "arrowf" => ("M -.388 0 L 0 -.776 L .388 0 Z M 0 0 L 0 .776", 1.0),
            _ => return None,
        };
        Some(Self {
            outline: Some(outline),
            size,
            look: Look::Lines,
        })
    }

    /// The symbol of the markers of layer `i`.
    pub(super) fn of(spec: &PlotSpec, i: usize) -> Self {
        let words = spec.metadata.get(MARKER_SYMBOLS);
        let word = words.and_then(|words| words.get(i.to_string())?.as_str());
        word.map_or(Self::CIRCLE, Self::read)
    }

    /// Draw it at `(x, y)` with the radius `r` and these `attrs`.
    pub(super) fn draw(self, out: &mut String, (x, y): (f64, f64), r: &str, attrs: &str) {
        let size = self.size * r.parse().unwrap_or(3.0);
        let Some(outline) = self.outline else {
            let r = match self.look {
                Look::Filled if self.size == 1.0 => r.to_string(),
                Look::Point => c(size.max(0.5)),
                _ => c(size),
            };
            let _ = write!(
                out,
                "<circle cx=\"{}\" cy=\"{}\" r=\"{r}\"{attrs}/>",
                c(x),
                c(y)
            );
            return;
        };
        out.push_str("<path d=\"");
        let mut is_y = false;
        for word in outline.split(' ') {
            match word.parse::<f64>() {
                Ok(by) if is_y => out.push_str(&c(y + size * by)),
                Ok(by) => {
                    let _ = write!(out, "{} ", c(x + size * by));
                }
                Err(_) => out.push_str(word),
            }
            is_y = !is_y && word.ends_with(|c: char| c.is_ascii_digit());
        }
        let _ = write!(out, "\"{attrs}/>");
    }
}

/// The number, from 0, of the plot that has the look `word`, as 2 for `p3`, also with one of these
/// `parts` after it. Black-box Stata 19.5: `p1` to `p15`, in lower case.
pub(super) fn plot_style(word: &str, parts: &str) -> Option<usize> {
    let word = word.strip_prefix('p')?;
    let end = word.find(|c: char| !c.is_ascii_digit());
    let (digits, part) = word.split_at(end.unwrap_or(word.len()));
    let number: usize = digits.parse().ok()?;
    let is_one = (1..=15).contains(&number) && number.to_string() == digits;
    (is_one && (part.is_empty() || parts.split(' ').any(|of| of == part))).then(|| number - 1)
}
