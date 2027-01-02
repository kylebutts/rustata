//! Styles such as `pstyle(p3)`, the symbols of markers, and the texts of `note()` and `caption()`,
//! against the SVG files of Stata 19.5.
//!
//! Each program has a palette of its own, so what is compared is the place of a color in it.

use super::placement_and_overlays::{lines, rc, recorded_text, session};
use rustata_kernel::StataSession;
use rustata_kernel::commands::graphics::{SERIES_PALETTE, SERIES_TINT};
use tempfile::TempDir;

const DATA: &str = "\
set obs 6
gen x = _n
gen y = mod(x*3, 7)
gen z = y + 2
gen w = y + 4
gen byte g = 1 + (x > 3)";

/// The colors of Stata's palette.
const STATA_PALETTE: &str = "1a85ff d41159 00bf7f ffd400 4f2c99 ff6333 4db7ff 7c0015 0fefaf faa307 758bfd \
                             fed9b7 08234c f88dad 0f5156";

const STYLES: &str = r#"
scatter y x, pstyle(p3)
scatter y z w x, pstyle(p3 p2)
scatter y z w x, pstyle(p3 ..)
scatter y z w x, pstyle(. p3 .)
scatter y z w x, pstyle(= p4 =)
twoway (scatter y x, pstyle(p3)) (line z x)
twoway (line y x) (line z x, pstyle(p1)) (line w x)
twoway (line y x, pstyle(p2)) (connected z x, pstyle(p2)) (rcap y z x, pstyle(p2))
line y x, pstyle(p9)
line y x, pstyle(p15)
line y x, pstyle(p16)
line y x, pstyle(p0)
line y x, pstyle(p03)
line y x, pstyle(P3)
line y x, pstyle(bogus)
line y x, pstyle(p3line)
line y x, pstyle(p3mark)
line y x, pstyle("p3")
line y x, pstyle(p3) pstyle(p4)
line y x, pstyle(p3) pstyle(.)
line y x, pstyle(p3) pstyle()
line y x, psty(p3)
line y x, pst(p3)
line y x, ps(p3)
line y x, pstyle
line y x, ast(p3)
line y x, as(p3)
twoway bar y x, pstyle(p4bar)
twoway area y x, pstyle(p4area)
twoway spike y x, pstyle(p4)
twoway dropline y x, pstyle(p4)
twoway rarea y z x, pstyle(p4)
twoway rspike y z x, pstyle(p4)
twoway rcapsym y z x, pstyle(p4)
twoway rconnected y z x, pstyle(p4)
twoway pcspike y x z x, pstyle(p4)
twoway scatteri 1 1 2 2, pstyle(p4)
twoway function y = x, range(0 3) pstyle(p4)
twoway lfit y x, pstyle(p4)
twoway lowess y x, pstyle(p4)
twoway kdensity y, pstyle(p4)
twoway histogram y, pstyle(p4)
scatter y x, recast(line) pstyle(p4)
scatter y x, by(g) pstyle(p4)
histogram y, pstyle(p4)
histogram y, normal normopts(lcolor(red)) pstyle(p4)
kdensity y, pstyle(p4)
lowess y x, pstyle(p4)
lowess y x, lineopts(pstyle(p4))
lowess y x, lineopts(lcolor(red)) mcolor(red)
lowess y x, mlcolor(red) lineopts(lstyle(p4))
lpoly y x, pstyle(p4)
lpoly y x, lineopts(pstyle(p4))
lpoly y x, color(red) lineopts(color(red))
graph matrix y z x, pstyle(p4)
graph bar y z, pstyle(p4)
graph bar y, bar(1, bstyle(p4))
line y x, lstyle(p4)
line y x, lstyle(p4) color(red)
line y x, lstyle(p4) lcolor(red)
line y x, clstyle(p4) lcolor(red)
line y x, clstyle(p4) clcolor(red)
line y x, lstyle(p4) pstyle(p3)
scatter y x, mstyle(p4)
scatter y x, mstyle(p4) color(red)
scatter y x, mstyle(p4) mcolor(red)
scatter y x, mlstyle(p4) mcolor(red)
scatter y x, mlstyle(p4) mlcolor(red)
scatter y z x, mstyle(p4 p2)
twoway connected y x, mstyle(p4)
twoway connected y x, lstyle(p4)
twoway bar y x, bstyle(p4)
twoway bar y x, astyle(p4) lcolor(red)
twoway bar y x, alstyle(p4) acolor(red)
twoway bar y x, blstyle(p4) bcolor(red)
twoway bar y x, blstyle(p4) blcolor(red)
twoway bar y x, bstyle(p4) lstyle(p3)
twoway bar y x, bstyle(p4) bcolor(red)
twoway bar y x, bstyle(p4) bcolor(.)
twoway bar y z x, bstyle(p4 p3) bcolor(red)
twoway bar y z x, bstyle(p4 p3) bcolor(. red) fintensity(100)
twoway bar y x, bstyle(p4) acolor(red) fintensity(100)
twoway bar y x, astyle(p4) bcolor(red)
twoway bar y x, lstyle(p4) bcolor(red)
twoway bar y x, lcolor(blue) bcolor(red)
twoway bar y x, bs(p4)
twoway bar y x, bst(p4)
graph bar y z, bar(1, bstyle(p4) color(red))
graph bar y z, bar(1, blstyle(p4) bcolor(red))
graph bar y z, bar(1, bcolor(blue) color(red))
histogram y, pstyle(p4) addplot(line z x)
histogram y, pstyle(p8) addplot(line z x || line w x)
lowess y x, pstyle(p4) addplot(line z x)
"#;

fn svg((dir, session): &mut (TempDir, StataSession)) -> String {
    session.eval("graph export g.svg, replace").unwrap();
    std::fs::read_to_string(dir.path().join("g.svg")).unwrap()
}

/// Add to `c{i}` what `found` makes of each line of Stata's file, which is then in `line`.
fn of_each_line(i: usize, found: &str) -> String {
    format!(
        "if c{i} == \"0\" {{
  quietly graph export g.svg, replace
  file open svg using g.svg, read text
  file read svg line
  while r(eof) == 0 {{
    {}
    file read svg line
  }}
  file close svg
}}
",
        found.replace("CASE", &format!("c{i}"))
    )
}

/// The places of `colors` in `palette`, each one once, in the order of the graph; 99 for red.
fn places<'a>(colors: impl Iterator<Item = &'a str>, palette: &[String]) -> Vec<usize> {
    let mut places = Vec::new();
    for color in colors {
        let color = color.get(..6).unwrap_or("").to_lowercase();
        let place = palette.iter().position(|of| *of == color);
        let place = place.map(|place| place % 8);
        if let Some(place) = place.or((color == "ff0000").then_some(99))
            && !places.contains(&place)
        {
            places.push(place);
        }
    }
    places
}

/// Every plot takes the color of the style that is named for it, and no other plot does.
#[test]
fn styles_name_the_color_of_their_plot() {
    let commands: Vec<String> = lines(STYLES).map(String::from).collect();
    let stata = recorded_text("graph_plot_styles", DATA, &commands, |i| {
        let found = "foreach k in fill stroke {
      if regexm(`\"`macval(line)'\"', \"`k':#([0-9A-F]+)\") & strpos(CASE, regexs(1)) == 0 {
        scalar CASE = CASE + \" \" + regexs(1)
      }
    }";
        of_each_line(i, found)
    });
    let mut ours = session(DATA);
    let own = |colors: &[&str]| -> Vec<String> {
        let plain = |color: &&str| color[1..].to_lowercase();
        colors.iter().map(plain).collect()
    };
    let tints = [own(&SERIES_TINT), own(&SERIES_PALETTE)].concat();
    let own = own(&SERIES_PALETTE);
    let of_stata: Vec<String> = STATA_PALETTE.split(' ').map(String::from).collect();
    let mut unlike = Vec::new();
    for (command, stata) in commands.iter().zip(&stata) {
        let code = rc(&mut ours.1, command).to_string();
        // Histograms have no outline in the color of their plot.
        let own = match command.contains("histogram") {
            true => &tints,
            false => &own,
        };
        let found = match code.as_str() {
            "0" => places(svg(&mut ours).split("=\"#").skip(1), own),
            _ => Vec::new(),
        };
        let mut words = stata.split(' ');
        let expected = (words.next().unwrap(), places(words, &of_stata));
        if (code.as_str(), &found) != (expected.0, &expected.1) {
            unlike.push(format!(
                "{command}: kernel {code} {found:?}, Stata {expected:?}"
            ));
        }
    }
    assert!(unlike.is_empty(), "{unlike:#?}");
}

/// Two plots of one series have one color, also in the legend.
#[test]
fn the_parts_of_a_series_have_one_color() {
    let mut ours = session(DATA);
    let command = "twoway (line y x, pstyle(p2)) (scatter y x, pstyle(p2) msymbol(D)) \
                   (line z x, pstyle(p1)) (scatter z x, pstyle(p1) msymbol(Th)), legend(on)";
    assert_eq!(rc(&mut ours.1, command), 0);
    let svg = svg(&mut ours);
    let keys: Vec<&str> = svg.split("rs-legend-item").skip(1).collect();
    assert_eq!(keys.len(), 4);
    for (key, slot) in keys.iter().zip([1, 1, 0, 0]) {
        assert!(key.contains(SERIES_PALETTE[slot]), "{key}");
    }
    // The keys have the symbols of the plots.
    assert!(keys[1].contains("<path") && !keys[1].contains("fill=\"none\""));
    assert!(keys[3].contains("<path") && keys[3].contains("fill=\"none\""));
    // Fits, whiskers and added plots do not change with the plot before them.
    for (plot, other) in [
        ("scatter y x, pstyle(p9)", "lfit y x"),
        ("line y x, pstyle(p4)", "rcap y z x"),
    ] {
        assert_eq!(rc(&mut ours.1, &format!("twoway {plot} || {other}")), 0);
        assert_eq!(rc(&mut ours.1, "addplot: line w x"), 0);
        let svg = self::svg(&mut ours);
        let has = |color| svg.contains(&format!("stroke=\"{color}\" stroke-w"));
        assert!(has(SERIES_PALETTE[0]) && has(SERIES_PALETTE[1]), "{other}");
        assert!(!svg.contains("dasharray"), "{other}");
    }
}

/// The words of `msymbol()`.
const SYMBOLS: &str = "\
    O circle o smcircle D diamond d smdiamond T triangle t smtriangle S square s smsquare \
    Oh circle_hollow oh smcircle_hollow Dh diamond_hollow dh smdiamond_hollow Th triangle_hollow \
    th smtriangle_hollow Sh square_hollow sh smsquare_hollow + plus smplus X x smx lgx | pipe V v \
    smv A arrowf a arrow p point i none . smO Xh +h ph smX plus_hollow x_hollow smpipe lgcircle \
    lgplus arrow_hollow smarrow OH v_hollow bogus Triangle";

/// The width and height of the marks in `text`, and whether one of them is filled.
fn shape(elements: &[(String, bool)], unit: f64) -> Option<([f64; 2], bool)> {
    let mut size = [0.0_f64; 2];
    for (element, _) in elements {
        let is_number = |c: char| c.is_ascii_digit() || c == '.' || c == '-';
        let numbers = element.split(|c| !is_number(c));
        let numbers: Vec<f64> = numbers.filter_map(|word| word.parse().ok()).collect();
        for (k, size) in size.iter_mut().enumerate() {
            let along = numbers.iter().skip(k).step_by(2);
            let ends = along.fold((f64::MAX, f64::MIN), |(a, b), &v| (a.min(v), b.max(v)));
            let own = match element.starts_with("circle") {
                true => 2.0 * numbers[2],
                false if element.starts_with("rect") => numbers[2 + k],
                false => ends.1 - ends.0,
            };
            *size = size.max(own / unit);
        }
    }
    (!elements.is_empty()).then(|| (size, elements.iter().any(|(_, is_filled)| *is_filled)))
}

/// Every word of `msymbol()` draws the shape that it draws in Stata, in the same proportions.
#[test]
fn symbols_have_the_shapes_of_stata() {
    let words: Vec<&str> = SYMBOLS.split_whitespace().collect();
    let command = |word: &&str| format!("scatter y x in 1/1, mcolor(red) msymbol({word})");
    let commands: Vec<String> = words.iter().map(command).collect();
    let stata = recorded_text("graph_marker_symbols", DATA, &commands, |i| {
        let found = "if strpos(`\"`macval(line)'\"', \"#FF0000\") scalar CASE = CASE + \
                     subinstr(`\"`macval(line)'\"', char(34), \"\", .)";
        of_each_line(i, found)
    });
    let mut ours = session(DATA);
    let mut unlike = Vec::new();
    for ((word, command), stata) in words.iter().zip(&commands).zip(&stata) {
        assert_eq!(rc(&mut ours.1, command), 0, "{word}");
        let marks = stata.split('<').skip(1).map(|mark| {
            // The corners stand before the style, in lines as x1, y1, x2 and y2.
            let place = mark.split(" style=").next().unwrap();
            let place = place.split(" stroke-").next().unwrap();
            let place = ["x1=", "y1=", "x2=", "y2="]
                .iter()
                .fold(place.to_string(), |text, name| text.replace(name, ""));
            (place, mark.contains("fill:#FF0000"))
        });
        let marks: Vec<(String, bool)> = marks.collect();
        let svg = svg(&mut ours);
        let group = svg.split("rs-scatter\"").nth(1).unwrap();
        let (head, group) = group.split_once('>').unwrap();
        let group = group.split("</g>").next().unwrap();
        let is_filled = head.contains("fill=\"#ff0000\"");
        let own = group
            .split('<')
            .skip(1)
            .map(|mark| (mark.into(), is_filled));
        let own: Vec<(String, bool)> = own.collect();
        let (own, stata) = (shape(&own, 3.0), shape(&marks, 21.74));
        let (Some((own, is_filled)), Some((stata, was_filled))) = (own, stata) else {
            assert_eq!(own.is_some(), stata.is_some(), "{word}");
            continue;
        };
        if matches!(*word, "p" | "point") {
            // A point has no size in Stata, and here the smallest that an image shows.
            assert!(own[0] < 0.6 && stata[0] < 0.1);
            continue;
        }
        let is_near = (0..2).all(|k| (own[k] - stata[k]).abs() < 0.03 + 0.03 * stata[k]);
        // Lines are filled here too, but have no area. Only the arrow has a head.
        let is_line = group.contains("<path") && !group.contains('Z');
        if !is_near || (is_filled && !is_line) != was_filled {
            unlike.push(format!("{word}: {own:?}, Stata {stata:?}"));
        }
    }
    assert!(unlike.is_empty(), "{unlike:#?}");
}

/// The symbols of all plots with markers, those of a list, and those of labels and sizes.
#[test]
fn every_plot_with_markers_has_its_symbol() {
    let mut ours = session(DATA);
    for (command, paths, circles) in [
        ("scatter y z x, msymbol(D)", 6, 6),
        ("scatter y z x, msymbol(D ..)", 12, 0),
        ("scatter y z x, msymbol(. S)", 6, 6),
        ("scatter y z x, msymbol(\"D\" i)", 6, 0),
        ("scatter y x, msymbol(D) msymbol()", 6, 0),
        ("scatter y x, msymbol(D) msymbol(O)", 0, 6),
        ("scatter y x, mstyle(none)", 0, 0),
        ("scatter y x, mstyle(none) msymbol(D)", 6, 0),
        ("scatter y x, msymbol(D) mlabel(x)", 6, 0),
        ("scatter y x [aw=x], msymbol(D)", 6, 0),
        ("scatter y x, by(g) msymbol(D)", 6, 0),
        ("twoway connected y x, msymbol(D)", 7, 0),
        ("line y x, msymbol(D)", 1, 0),
        ("twoway dropline y x, msymbol(D)", 6, 0),
        ("twoway rcapsym y z x, msymbol(D)", 12, 0),
        ("twoway scatteri 1 1 2 2, msymbol(D)", 2, 0),
        ("lowess y x, msymbol(D)", 7, 0),
        ("lpoly y x, msymbol(D)", 7, 0),
        ("graph matrix y x, msymbol(D)", 12, 0),
        ("graph matrix y x, msymbol(i)", 0, 0),
    ] {
        assert_eq!(rc(&mut ours.1, command), 0, "{command}");
        let svg = svg(&mut ours);
        let marks = svg.split("rs-marks").nth(1).unwrap();
        let marks = marks.split("rs-axes").next().unwrap();
        let count = |tag: &str| marks.matches(tag).count();
        assert_eq!(
            (count("<path"), count("<circle")),
            (paths, circles),
            "{command}"
        );
    }
    // The values outside of a box.
    let data = "set obs 20\ngen x = _n\nreplace x = 200 if _n == 20";
    let mut ours = session(data);
    for (options, paths) in [("", 0), ("marker(1, msymbol(D))", 1)] {
        assert_eq!(rc(&mut ours.1, &format!("graph box x, {options}")), 0);
        assert_eq!(svg(&mut ours).matches("<path").count(), paths);
    }
    assert_eq!(rc(&mut ours.1, "graph box x, marker(1, msymbol(i))"), 0);
    let without = svg(&mut ours).matches("<circle").count();
    assert_eq!(rc(&mut ours.1, "graph box x"), 0);
    assert_eq!(svg(&mut ours).matches("<circle").count(), without + 1);
}

/// Black-box Stata 19.5: crosses without a color are not seen, and styles have no opacity.
#[test]
fn styles_keep_none_and_opacity() {
    let mut ours = session(DATA);
    for command in ["scatter y x", "twoway dropline y x", "lowess y x"] {
        let marks = "msymbol(X) mlcolor(none) legend(on)";
        assert_eq!(rc(&mut ours.1, &format!("{command}, {marks}")), 0);
        let svg = svg(&mut ours);
        assert!(!svg.contains(&format!("fill=\"{}\"", SERIES_PALETTE[0])));
    }
    for (command, is_half) in [
        ("scatter y x, mcolor(red%50) mlstyle(p4)", false),
        ("line y x, color(red%50) lstyle(p4)", false),
        ("line y x, lstyle(p4) lcolor(%50)", true),
        ("twoway bar y x, bstyle(p4) bcolor(%50)", true),
    ] {
        assert_eq!(rc(&mut ours.1, command), 0, "{command}");
        let svg = svg(&mut ours).replace("#b49100", "#B49100");
        let has = |next| svg.contains(&format!("stroke=\"#B49100\" {next}"));
        let found = (has("stroke-opacity=\"0.50"), has("stroke-width"));
        assert_eq!(found, (is_half, !is_half), "{command}");
    }
}

const TEXTS: &str = r#"
scatter y x
scatter y x, note("Note 1")
scatter y x, caption("Caption 1")
scatter y x, caption("Caption 1") note("Note 1")
scatter y x, note("Note 1" "Note 2") caption("Caption 1" "Caption 2")
scatter y x, note("Note 1") note("Note 2")
scatter y x, note("Note 1") note("")
scatter y x, note()
scatter y x, note(Note 1)
scatter y x, note("Note & <1>", size(small))
scatter y x, cap("Caption 1")
scatter y x, ca("Caption 1")
scatter y x, not("Note 1")
scatter y x, by(g, note("Note 1") caption("Caption 1"))
scatter y x, legend(on) note("Note 1")
twoway (scatter y x) (line z x), note("Note 1")
histogram y, note("Note 1") caption("Caption 1")
kdensity y, note("Note 1")
kdensity y, note("") caption("Caption 1")
graph bar y, over(g) note("Note 1")
graph hbar y, over(g) note("Note 1")
graph box y, note("Note 1")
graph dot y, over(g) note("Note 1")
graph pie y z, note("Note 1")
graph matrix y z, note("Note 1")
lowess y x, bwidth(.5)
lowess y x, bwidth(.5) caption("Caption 1")
"#;

/// The texts below a graph are those of Stata, note above caption, and none lies on another part.
#[test]
fn notes_and_captions_are_drawn() {
    let commands: Vec<String> = lines(TEXTS).map(String::from).collect();
    let stata = recorded_text("graph_notes", DATA, &commands, |i| {
        let found = "if regexm(`\"`macval(line)'\"', \">([^<]*(Note|Caption|bandwidth)[^<]*)</text>\") \
                     scalar CASE = CASE + \"|\" + regexs(1)";
        of_each_line(i, found)
    });
    let mut ours = session(DATA);
    for (command, stata) in commands.iter().zip(&stata) {
        let code = rc(&mut ours.1, command);
        let mut found = code.to_string();
        if code == 0 {
            let svg = svg(&mut ours);
            let attr = |tag: &str, name: &str| -> f64 {
                let at = tag.split(&format!(" {name}=\"")).nth(1).unwrap();
                at.split('"').next().unwrap().parse().unwrap()
            };
            let height = attr(&svg, "height");
            let mut last = 0.0;
            for tag in svg.split("<text").skip(1) {
                let y = attr(tag, "y");
                if tag.contains("rs-note") {
                    assert!(y >= last + 11.0 && y < height - 2.0, "{command}");
                    found += "|";
                    found += tag.split(['>', '<']).nth(1).unwrap();
                }
                last = y.max(last);
            }
        }
        assert_eq!(&found, stata, "{command}");
    }
}

/// A long note goes on in the next line.
#[test]
fn long_notes_take_more_lines() {
    let mut ours = session(DATA);
    let note = "Notes: the sample has all of the firms with data for each of the years. ".repeat(4);
    let command = format!("scatter y x, note(\"{}\")", note.trim());
    assert_eq!(rc(&mut ours.1, &command), 0);
    let svg = svg(&mut ours);
    let lines: Vec<&str> = (svg.split("class=\"rs-note\">").skip(1))
        .map(|text| text.split('<').next().unwrap())
        .collect();
    assert!(lines.len() > 2);
    assert_eq!(lines.join(" "), note.trim());
}
