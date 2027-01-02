//! `egen …, concat()`: the values of several variables in one text.

use super::*;
use crate::runtime::expr_ext::{DisplayFormat, format_parsed, parse_display_format};

/// How `concat()` writes a number.
struct NumberStyle<'a> {
    data: &'a StataDataset,
    decode: bool,
    /// The most bytes of a label.
    max_length: Option<usize>,
    /// `None` for a format that no number can have.
    format: Option<DisplayFormat>,
}

impl NumberStyle<'_> {
    fn write(&self, number: StataNum, label: Option<&str>, out: &mut Vec<u8>) {
        if self.decode
            && let Some(name) = label
            && let Some(code) = label_key(number)
            && let Some(text) = self.data.value_label_entry_bytes(name, code)
        {
            let text = first_bytes_of_label(text, self.max_length.unwrap_or(text.len()));
            // Black-box Stata 19.5: the value stands in where no whole letter fits.
            if !text.is_empty() {
                out.extend_from_slice(text);
                return;
            }
        }
        let format = self.format.as_ref();
        let text = format
            .and_then(|format| format_parsed(number, format))
            .unwrap_or_else(|| match number {
                StataNum::Finite(value) => format_stata_number(value),
                StataNum::Missing(code) => code.as_str().to_string(),
            });
        out.extend_from_slice(text.trim().as_bytes());
    }
}

/// The texts of one variable. Those of numbers are kept: a year or a number of a person comes back
/// in many rows.
struct Pieces<'a> {
    column: &'a ColumnData,
    label: Option<&'a str>,
    /// The part of `kept` that has the text of a number.
    places: HashMap<u64, (usize, usize), FxBuildHasher>,
    kept: Vec<u8>,
}

/// The texts of so many different numbers are kept.
const MOST_KEPT: usize = 4096;

impl<'a> Pieces<'a> {
    fn new(var: &'a StataVariable) -> Self {
        Self {
            column: var.data(),
            label: var.value_label_name.as_deref(),
            places: HashMap::default(),
            kept: Vec::new(),
        }
    }

    fn write(&mut self, row: usize, style: &NumberStyle<'_>, out: &mut Vec<u8>) {
        if let Some(text) = self.column.str_bytes_at(row) {
            out.extend_from_slice(text);
            return;
        }
        let Some(number) = self.column.get_num(row) else {
            return;
        };
        let key = number.to_packed_double().raw().to_bits();
        if let Some(&(start, end)) = self.places.get(&key) {
            out.extend_from_slice(&self.kept[start..end]);
            return;
        }
        let from = out.len();
        style.write(number, self.label, out);
        if self.places.len() < MOST_KEPT {
            let start = self.kept.len();
            self.kept.extend_from_slice(&out[from..]);
            self.places.insert(key, (start, self.kept.len()));
        }
    }
}

/// `text` without the blanks at both ends.
fn without_blanks(text: &[u8]) -> &[u8] {
    let end = text.iter().rposition(|b| *b != b' ').map_or(0, |i| i + 1);
    let start = text[..end].iter().position(|b| *b != b' ').unwrap_or(0);
    &text[start..end]
}

pub(super) fn egen_concat(session: &mut StataSession, call: &EgenCall) -> Result<(), SessionError> {
    if !call.by_vars.is_empty() {
        return Err(SessionError::runtime(190, "by() not allowed with concat()"));
    }
    let decode = call.flag("decode", 1);
    let punct = unquote_stata_string(call.arg("punct", 1).unwrap_or_default())?;
    let format = match call.arg("format", 1).map(str::trim) {
        Some("") | None => None,
        Some(raw) => Some(unquote_stata_string(raw)?),
    };
    let max_length = match call.arg("maxlength", 4).map(str::trim) {
        Some("") | None => None,
        Some(raw) => match raw.parse::<usize>() {
            Ok(n) if n >= 1 => Some(n),
            _ => {
                return Err(SessionError::syntax(format!("maxlength({raw}) invalid")));
            }
        },
    };
    let data = session.dataset();
    // A variable may be named more than once (`egen c = concat(s s)`).
    let mut pieces = Vec::new();
    for name in resolve_varlist_repeats(data, &call.args)? {
        let var = data
            .variable(&name)
            .ok_or_else(|| SessionError::runtime(111, format!("variable {name} not found")))?;
        pieces.push(Pieces::new(var));
    }
    let style = NumberStyle {
        data,
        decode,
        max_length,
        format: parse_display_format(format.as_deref().unwrap_or("%9.0g")),
    };
    let punct = text_to_bytes(&punct);
    // The texts of all rows, one behind the other, and where each one ends.
    let mut texts = Vec::new();
    let mut ends = Vec::with_capacity(call.mask.len());
    for (row, &on) in call.mask.iter().enumerate() {
        if on {
            for (place, piece) in pieces.iter_mut().enumerate() {
                if place > 0 {
                    texts.extend_from_slice(&punct);
                }
                piece.write(row, &style, &mut texts);
            }
        }
        ends.push(texts.len());
    }
    // Black-box Stata 19.5: `egen concat(..., punct(p))` allocates `max_len + p.len()` width
    // (because it appends `p` after each item and trims the final `p` without recasting), and
    // the finished text loses its leading and trailing blanks, again without recasting.
    let mut longest = 0;
    let mut start = 0;
    let mut out = Vec::with_capacity(ends.len());
    for end in ends {
        longest = longest.max(end - start);
        out.push(without_blanks(&texts[start..end]));
        start = end;
    }
    let column = ColumnData::of_texts(&out, longest + punct.len());
    let width = match &column {
        ColumnData::Str(column) => usize::from(column.width()),
        _ => 9,
    };
    let mut var = StataVariable::new(&call.newvar, column);
    var.display_format = string_format_for_width(width);
    session.dataset_mut().add_variable(var)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kept_and_new_texts_are_the_same() {
        const ROWS: usize = 3 * MOST_KEPT;
        let mut s = StataSession::new(".");
        // More different numbers in `x` than are kept; a label for some values of `d`.
        s.run_script(&format!(
            "set obs {ROWS}\ngen double x = _n / 7\nreplace x = .b if mod(_n, 100) == 3\n\
             gen int d = mod(_n, 5) - 1\nlabel define L 0 \" no \" 1 \"yes\"\nlabel values d L\n\
             gen str6 s = \" t\" + string(mod(_n, 9))\n\
             egen a = concat(x d s d)\negen b = concat(d s x) if d != 2, decode punct(\"; \")\n\
             egen c = concat(x d), format(%8.3f)\n",
        ))
        .unwrap();
        let data = s.dataset();
        let cell = |name: &str, row| data.variable(name).unwrap().data().get_num(row).unwrap();
        let text = |name: &str, row| {
            let column = data.variable(name).expect(name).data();
            String::from_utf8(column.str_bytes_at(row).unwrap().to_vec()).unwrap()
        };
        let number = |value, format| {
            let text = crate::runtime::expr_ext::format_display(value, format).unwrap();
            text.trim().to_string()
        };
        for row in 0..ROWS {
            let (x, d) = (cell("x", row), cell("d", row));
            let (x9, d9) = (number(x, "%9.0g"), number(d, "%9.0g"));
            let label = match d9.as_str() {
                "0" => " no ",
                "1" => "yes",
                other => other,
            };
            let t = text("s", row);
            assert_eq!(text("a", row), format!("{x9}{d9}{t}{d9}").trim_matches(' '));
            let b = format!("{label}; {t}; {x9}");
            let b = if d9 == "2" { "" } else { b.trim_matches(' ') };
            assert_eq!(text("b", row), b);
            let c = format!("{}{}", number(x, "%8.3f"), number(d, "%8.3f"));
            assert_eq!(text("c", row), c);
        }
    }
}
