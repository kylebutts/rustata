//! The colors that do-files give, against the SVG files of Stata 19.5. Without such an option each
//! program has colors of its own, which are not compared.

use super::placement_and_overlays::{lines, rc, recorded_text, session};
use rustata_kernel::StataSession;
use std::collections::BTreeSet;
use tempfile::TempDir;

/// Names and spellings of colors.
const NAMES: &str = r##"
black blue bluishgray bluishgray8 brown chocolate cranberry cyan dimgray dkgreen dknavy dkorange ebblue ebg edkbg
edkblue eggshell eltblue eltgreen emerald emidblue erose forest_green gold gray green gs0 gs1 gs10 gs11 gs12 gs13
gs14 gs15 gs16 gs2 gs3 gs4 gs5 gs6 gs7 gs8 gs9 khaki lavender lime ltblue ltbluishgray ltbluishgray8 ltkhaki
magenta maroon midblue midgreen mint navy navy8 olive olive_teal orange orange_red pink purple red sand sandb
sienna stblue stc1 stc10 stc11 stc12 stc13 stc14 stc15 stc2 stc3 stc4 stc5 stc6 stc7 stc8 stc9 stgreen stone
stred styellow sunflowerlime teal white yellow
red%50 red*.5 red*1.5 red*0 red*.1 red*2 navy*.5 navy*1.5 navy*.2%50 navy%50*.2 "255 0 0" "255 0 0%30"
"10 20 30*.5" "10 20 30*2" "#ff8000" "#ff8000%40" "0 255 255 0" "cmyk 0 100 100 0" ".1 .2 .3 0" "hsv 120 1 1"
"hsv 210 .5 .5" "hsv 300 .3 1" "1 0 0 0" "0 0 0 1" "2 0 0 0" "1 1 1" "0 0 .5 0" "0 0 0 128" notacolor
"300 0 0" "255 0" ".5 .2 .1 .3" ".5 .5 .5 .5" "hsv 120 1 1 0" "hsv 120 1.5 1" "hsv 400 1 1" red%100 red%33.3 RED Navy nav "1 2 3 4 5" "-1 0 0" gs17 gs05
"##;

const DATA: &str = "\
set obs 12
gen x = _n
gen y = mod(x*5, 7) + 1
gen y2 = y + 2
gen lo = y - 1
gen hi = y + 1
gen byte g = 1 + (x > 6)
gen z = cond(_n == 12, 60, _n)";

const CASES: &str = r#"
scatter y x, mfcolor(gold) mlcolor(purple)
scatter y x, mfcolor(gold) mcolor(red)
scatter y x, mlcolor(blue) mcolor(red) color(green)
scatter y x, msymbol(Oh) mcolor(red)
scatter y x, msymbol(Oh) mfcolor(gold) mlcolor(red)
scatter y x, msymbol(X) mcolor(red) mlcolor(blue)
scatter y x, msymbol(+) mfcolor(gold) mcolor(red)
scatter y x, msymbol(p) mcolor(red) mlcolor(blue)
scatter y y2 x, mcolor(. blue)
scatter y x, color(none) mlcolor(red)
scatter y x, mcolor(none) mfcolor(red)
scatter y x, mfcolor(none) mlcolor(none)
scatter y y2 x, mcolor(none blue) mlcolor(red .)
twoway connected y x, mcolor(none) mlcolor(red) lcolor(blue)
scatter y y2 x, mcolor(red ..)
scatter y x, mcolor(red) mcolor()
scatter y x, mcolor(red) by(g)
scatter y x, mcolor(green) yline(3, lcolor(red)) xline(3, lcolor(blue))
scatter y x, xline(3 5, lcolor(red%50)) xline(6, lcolor("255 128 0"))
scatter y x, recast(bar) color(red)
twoway scatteri 1 1 2 2, mcolor(red)
line y y2 x, lcolor(red blue)
line y x, clcolor(blue) lcolor(red)
line y x, lcolor(red) color(blue)
line y x, mcolor(red) fcolor(red) blcolor(red)
twoway connected y x, mcolor(red) lcolor(blue)
twoway connected y x, lcolor(red)
twoway connected y x, color(red)
twoway bar y x, color(red)
twoway bar y x, fcolor(blue) color(red%50)
twoway bar y x, fcolor(blue%100) color(red%50)
scatter y x, mcolor(red%50) mlcolor(blue)
line y x, color(red%50) lcolor(blue*.5)
twoway bar y x, lcolor(red)
twoway bar y x, blcolor(red) bfcolor(blue)
twoway bar y x, bfcolor(blue) fcolor(red)
twoway bar y x, color(red) bcolor(blue)
twoway bar y x, bfcolor(gold) bl(red)
twoway bar y x, color(red) fcolor(none)
twoway bar y x, color(navy) fintensity(inten30)
twoway bar y x, color(red) fintensity(150)
twoway area y x, color(red)
twoway rarea lo hi x, color(red%20)
twoway rarea lo hi x, fcolor(red) lcolor(blue)
twoway rarea lo hi x, color(red) fintensity(20)
twoway rcap lo hi x, lcolor(red)
twoway rcap lo hi x, color(red)
twoway rcap lo hi x, blcolor(blue) lcolor(red)
twoway rspike lo hi x, color(red)
twoway rbar lo hi x, color(red)
twoway rcapsym lo hi x, mcolor(red) lcolor(blue)
twoway rline lo hi x, lcolor(red)
twoway spike y x, lcolor(red)
twoway dropline y x, mcolor(red) lcolor(blue)
twoway pcspike lo x hi x, lcolor(red)
twoway lfit y x, lcolor(red)
twoway lowess y x, color(red)
twoway lfitci y x, color(red)
twoway lfitci y x, clcolor(red) fcolor(blue) alcolor(green)
twoway qfitci y x, clcolor(red) ciplot(rline)
twoway kdensity y, lcolor(red)
twoway function y = x, range(0 3) lcolor(red)
twoway histogram y, fcolor(red) lcolor(blue)
twoway (scatter y x, mcolor(red)) (lfit y x, lcolor(blue)) (rcap lo hi x, lcolor(green)), legend(on)
histogram y, color(red)
histogram y, fcolor(red) lcolor(blue)
histogram y, color(red) fintensity(100)
histogram y, normal normopts(lcolor(red))
histogram y, kdensity kdenopts(lcolor(red))
kdensity y, lcolor(red)
kdensity y, normal lcolor(red) normopts(lcolor(blue))
graph bar y y2, bar(1, color(red%50)) bar(2, color(blue))
graph bar y y2, bar(2, fcolor(red) lcolor(blue))
graph bar y y2, bar(1, color(red)) intensity(50)
graph bar y y2, bar(1, color(red blue))
graph bar y, over(g) asyvars bar(2, color(red))
graph bar y y2, bar(1, fcolor(gold) lcolor(green)) bar(1, color(red))
graph bar y y2, bar(1, color(red%50) fintensity(50)) bar(1, lcolor(blue))
graph hbar y, over(g) bar(1, color(red)) yline(2, lcolor(blue))
graph bar y y2, bar(1 2, color(red))
graph bar y y2, bar(0, color(red))
graph bar y y2, bar(, color(red))
graph dot y y2, marker(1, mcolor(red)) bar(1, color(blue))
graph dot y y2, marker(1, mfcolor(gold)) marker(1, mcolor(red))
graph dot y y2, marker(1, mcolor(red) mlcolor(blue))
graph dot y, over(g) marker(1, mcolor(red%50))
graph box z y, marker(1, mcolor(blue))
graph box z y, box(1, fcolor(none) lcolor(red))
graph box z y, box(1, fcolor(none))
graph box z y, box(1 2, color(red))
graph pie y y2, pie(1, color(red)) pie(2, color(blue))
graph pie y y2, pie(1 2, color(red))
graph pie y y2, pie(1 2, color(red)) intensity(50)
graph pie y y2, pie(1, color(blue)) pie(_all, color(red))
graph pie y y2 x, sort descending pie(1, color(red))
graph pie, over(g) pie(2, color("255 0 0"))
graph pie y y2, pie(, color(red))
graph matrix y y2 x, mcolor(red)
graph matrix y y2, color(red)
graph bar y y2, bar(1, color(red%50)) bar(1, color(none)) bar(1, fcolor(blue))
graph bar y y2, bar(1, color(red%50)) bar(1, color(none)) bar(1, color(green))
scatter y x, mcolor(red%50) mfcolor(none) mfcolor(blue)
graph bar y y2, bar(1, color(red) color(blue))
graph box z y, box(1, fcolor(red) fcolor(blue))
graph dot y y2, marker(1, mcolor(red) mcolor(blue))
scatter y x, xline(3, lcolor(red) lcolor(blue))
graph pie y y2, pie(1, color(red%50)) pie(1, color(none)) pie(1, color(green))
graph pie y y2, pie(1, color(red%50)) pie(1, color(blue%20)) pie(1, color(green))
graph pie y y2, pie(1, color(none))
graph pie y y2, pie(1, color(red) color(blue))
graph pie y y2, pie(1, color(red)) intensity()
graph pie y y2, pie(1, color(red)) intensity(-10)
graph pie y y2, pie(1, color(red)) i(0)
graph pie y y2, pie(1, color(red)) intensity(100)
graph pie y y2, pie(1 2, color(red)) intensity(150)
graph pie y y2, pie(1 2, color(red)) intensity(*0.5)
graph pie y y2, pie(1, color(red)) intensity(foo)
graph pie y y2, line(lcolor(red))
graph pie y y2, pie(1, color(blue)) line(lcolor(red%50) lwidth(1))
graph pie y y2, line(lcolor(none))
graph pie y y2 x, pcycle(2) pie(1, color(red))
"#;

/// The marks of Stata's file with a color, each different one once if `once`: `f` for the fill or `s`
/// for the stroke, the color, and its opacity.
fn marks_of_stata(i: usize, tags: &str, once: &str) -> String {
    format!(
        "if c{i} == \"0\" {{
  quietly graph export g.svg, replace
  file open svg using g.svg, read text
  file read svg line
  while r(eof) == 0 {{
    if regexm(`\"`macval(line)'\"', \"<({tags}) \") {{
      foreach k in fill stroke {{
        if regexm(`\"`macval(line)'\"', \"`k':(#[0-9A-F]+)(;`k'-opacity:([0-9.]+))?\") {{
          local mark = substr(\"`k'\", 1, 1) + regexs(1) + \"@\" + regexs(3)
          if !{once} | strpos(c{i}, \"`mark' \") == 0 scalar c{i} = c{i} + \" `mark' \"
        }}
      }}
    }}
    file read svg line
  }}
  file close svg
}}
"
    )
}

/// A color as in `ff0000@0.50`.
fn color(text: &str, opacity: &str) -> String {
    let opacity = opacity.parse().unwrap_or(1.0);
    let color = text.trim_start_matches('#').to_lowercase();
    format!("{color}@{opacity:.2}")
}

/// The words of [`marks_of_stata`] that are fills or strokes.
fn stata_colors(text: &str, part: char) -> Vec<String> {
    let words = text.split_whitespace().skip(1);
    let marks = words.filter_map(|word| word.strip_prefix(part)?.split_once('@'));
    marks.map(|(name, opacity)| color(name, opacity)).collect()
}

/// The same of the file that the kernel draws, in the elements whose text has `within`.
fn kernel_colors(svg: &str, part: &str, within: &str) -> Vec<String> {
    let tags = svg.split('<').filter_map(|tag| tag.split('>').next());
    let tags = tags.filter(|tag| !tag.starts_with("text") && tag.contains(within));
    let value = |tag: &str, name: &str| {
        let at = tag.split_once(&format!(" {name}=\""))?.1;
        Some(at.split('"').next()?.to_string())
    };
    let colors = tags.filter_map(|tag| {
        let name = value(tag, part)?;
        let opacity = value(tag, &format!("{part}-opacity"));
        name.starts_with('#')
            .then(|| color(&name, &opacity.unwrap_or_default()))
    });
    colors.collect()
}

fn svg((dir, session): &mut (TempDir, StataSession)) -> String {
    session.eval("graph export g.svg, replace").unwrap();
    std::fs::read_to_string(dir.path().join("g.svg")).unwrap()
}

/// The words of a list, some of them in quotes.
fn words(list: &str) -> Vec<String> {
    let pieces = list.split('"').enumerate();
    let words = pieces.flat_map(|(k, piece)| match k % 2 {
        0 => piece.split_whitespace().map(String::from).collect(),
        _ => vec![format!("\"{piece}\"")],
    });
    words.collect()
}

#[test]
fn names_of_colors_are_those_of_stata() {
    let names = words(NAMES);
    let count = 15;
    let command = |names: &[String]| {
        let colors = names.join(" ");
        format!(
            "scatter y1-y{} x, legend(off) mcolor({colors})",
            names.len()
        )
    };
    let commands: Vec<String> = names.chunks(count).map(command).collect();
    let data = format!("set obs 1\ngen x = 1\nforvalues k = 1/{count} {{\n  gen y`k' = `k'\n}}");
    let stata = recorded_text("graph_color_names", &data, &commands, |i| {
        marks_of_stata(i, "circle", "0")
    });
    let mut ours = session(&data);
    for ((names, command), stata) in names.chunks(count).zip(&commands).zip(&stata) {
        assert_eq!(rc(&mut ours.1, command), 0, "{command}");
        let found = kernel_colors(&svg(&mut ours), "fill", "rs-scatter");
        let expected = stata_colors(stata, 'f');
        assert_eq!([found.len(), expected.len()], [names.len(); 2]);
        for ((name, found), expected) in names.iter().zip(&found).zip(&expected) {
            assert_eq!(found, expected, "{name}");
        }
    }
}

/// Every part of a plot that a do-file gives a color has it, and no other part.
#[test]
fn plots_have_the_colors_that_are_given() {
    let commands: Vec<String> = lines(CASES).map(String::from).collect();
    let stata = recorded_text("graph_plot_colors", DATA, &commands, |i| {
        marks_of_stata(i, "circle|rect|line|path|use", "1")
    });
    let mut ours = session(DATA);
    // The colors that each program uses by itself.
    let mut usual = [BTreeSet::new(), BTreeSet::new()];
    for command in [
        "scatter y y2 x, xline(3)",
        "twoway bar y x",
        "twoway (bar y x) (bar y2 x)",
        "twoway lfitci y x || rarea lo hi x",
        "histogram y",
        "graph bar y y2",
        "graph box z y",
        "graph pie y y2 x",
    ] {
        assert_eq!(rc(&mut ours.1, command), 0, "{command}");
        let svg = svg(&mut ours);
        for part in ["fill", "stroke"] {
            usual[0].extend(kernel_colors(&svg, part, ""));
        }
    }
    for name in [
        "000000", "ffffff", "f0f0f0", "e8e8e8", "1a85ff", "489dff", "d41159", "d8296a", "3191ff",
        "5faaff", "8dc2ff", "ea88ac", "e0e0e0", "00bf7f", "19c58c", "ffd400", "dd4179",
    ] {
        usual[1].insert(color(name, ""));
    }
    // The color of an unknown name.
    for usual in &mut usual {
        usual.insert(color("000000", ""));
    }
    // An outline with the color of a fill is not seen.
    let given = |fills: Vec<String>, strokes: Vec<String>, usual: &BTreeSet<String>| {
        let own = |colors: Vec<String>| -> BTreeSet<String> {
            // Nothing is seen of what is wholly transparent.
            let is_seen = |color: &String| !color.ends_with("@0.00");
            let is_own = |color: &String| is_seen(color) && !usual.contains(color);
            colors.into_iter().filter(is_own).collect()
        };
        let (fills, strokes) = (own(fills), own(strokes));
        let strokes: BTreeSet<String> = strokes.difference(&fills).cloned().collect();
        (fills, strokes)
    };
    let mut unlike = Vec::new();
    for (command, stata) in commands.iter().zip(&stata) {
        let code = rc(&mut ours.1, command);
        let mut found = (BTreeSet::new(), BTreeSet::new());
        if code == 0 {
            let svg = svg(&mut ours);
            let [fills, strokes] = ["fill", "stroke"].map(|part| kernel_colors(&svg, part, ""));
            found = given(fills, strokes, &usual[0]);
            // The kernel gives crosses a fill too, and its boxes have no outline.
            if ["(X)", "(+)", "box(1, "]
                .iter()
                .any(|word| command.contains(word))
            {
                found.1.append(&mut found.0);
            }
        }
        let [fills, strokes] = ['f', 's'].map(|part| stata_colors(stata, part));
        let expected = given(fills, strokes, &usual[1]);
        let stata_rc: i32 = stata.split_whitespace().next().unwrap().parse().unwrap();
        if (code, &found) != (stata_rc, &expected) {
            unlike.push((command, (code, found), (stata_rc, expected)));
        }
    }
    assert!(
        unlike.is_empty(),
        "command, kernel, Stata: {unlike:#?}, {} graphs",
        unlike.len()
    );
}

/// The swatches of a legend show the colors of the plots, also those of outlines alone.
#[test]
fn legends_show_the_colors_that_are_given() {
    let mut ours = session(DATA);
    for (command, expected) in [
        ("lfitci y x, fcolor(none) alcolor(red)", &["ff0000"][..]),
        ("rarea lo hi x, fcolor(none) lcolor(red)", &["ff0000"]),
        (
            "connected y x, msymbol(Oh) mcolor(red) lcolor(green)",
            &["008000", "ff0000"],
        ),
        (
            "connected y x, mfcolor(gold) mlcolor(purple) lcolor(green)",
            &["008000", "800080"],
        ),
        ("dropline y x, mlcolor(purple) lcolor(blue)", &["0000ff"]),
        ("rbar lo hi x, color(red)", &["ff0000"]),
        ("rbar lo hi x, lcolor(none)", &["2953b4"]),
        ("dropline y x, lcolor(none) mcolor(red)", &["ff0000"]),
        ("rarea lo hi x, fcolor(none)", &["2953b4"]),
        ("scatter y x, mcolor(none) mlcolor(red)", &["ff0000"]),
        ("area y x, fintensity(100) lcolor(red)", &["ff0000"]),
    ] {
        let command = format!("twoway {command} legend(on)");
        assert_eq!(rc(&mut ours.1, &command), 0, "{command}");
        let svg = svg(&mut ours);
        let legend = svg.split("rs-legend\"").nth(1).unwrap();
        let strokes = kernel_colors(legend, "stroke", "");
        for name in expected {
            assert!(strokes.contains(&color(name, "")), "{command}: {strokes:?}");
        }
    }
    // The marker of a line with markers is hollow, or not there, as in the plot.
    for (options, expected) in [
        (
            "msymbol(Oh) mcolor(red)",
            Some("fill=\"none\" stroke=\"#ff0000\""),
        ),
        ("msymbol(Oh) mlcolor(none)", None),
        ("mcolor(red)", Some("fill=\"#ff0000\"")),
    ] {
        let command = format!("twoway connected y x, lcolor(green) {options} legend(on)");
        assert_eq!(rc(&mut ours.1, &command), 0, "{command}");
        let svg = svg(&mut ours);
        let legend = svg.split("rs-legend\"").nth(1).unwrap();
        assert_eq!(legend.contains("<circle"), expected.is_some(), "{command}");
        assert!(
            expected.is_none_or(|text| legend.contains(text)),
            "{legend}"
        );
    }
    // A box without a fill keeps its lines, and one without lines the color of its fill.
    for (options, expected) in [
        ("fcolor(none)", None),
        ("lcolor(none)", None),
        ("fcolor(red) lcolor(none)", Some("ff0000")),
    ] {
        let command = format!("graph box z y, box(1, {options})");
        assert_eq!(rc(&mut ours.1, &command), 0);
        let svg = svg(&mut ours);
        assert!(!svg.contains("stroke=\"none\""), "{command}");
        let strokes = kernel_colors(&svg, "stroke", "");
        assert!(expected.is_none_or(|name| strokes.contains(&color(name, ""))));
    }
}
