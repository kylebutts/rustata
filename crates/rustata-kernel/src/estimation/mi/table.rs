//! What `mi estimate` prints: the header, the table of coefficients and the notes below it.
//!
//! Every width, break and word is that of black-box StataNow/SE 19.5 at a line size of 80.

use super::{Options, floats, scalar};
use crate::commands::result_tables::show;
use crate::dataset::StataDataset;
use crate::estimation::coefficient_table::{Bases, LINE, Line, MEANS, Printed};
use crate::session::{MatrixCell, ReturnStore, StataMatrix};

/// The options for ratios: how the ratios and those of the constant are called, and the commands.
pub(in crate::estimation) const RATIOS: [(&str, &str, &str, &str, &str); 5] = [
    (
        "or",
        "Odds ratio",
        "odds ratios",
        "odds",
        "logit logistic ologit clogit xtlogit fracreg meglm melogit meologit xtologit meqrlogit \
         xtmelogit",
    ),
    (
        "irr",
        "IRR",
        "incidence-rate ratios",
        "incidence rate",
        "poisson nbreg gnbreg xtpoisson xtnbreg zip zinb mepoisson menbreg meqrpoisson \
         xtmepoisson cpoisson tpoisson ztp tnbreg ztnb etpoisson",
    ),
    (
        "hr",
        "Haz. ratio",
        "hazard ratios",
        "hazard",
        "stcox streg mestreg",
    ),
    ("shr", "SHR", "subhazard ratios", "", "stcrreg"),
    ("rrr", "RRR", "relative-risk ratios", "", "mlogit"),
];

/// The counts of a fit, and what the note calls those that vary between imputations.
pub(super) const COUNTS: [(&str, &str); 10] = [
    ("N_g", "Number of groups"),
    ("g_min", ""),
    ("g_avg", ""),
    ("g_max", "Number of observations per group"),
    ("N_clust", "Number of clusters"),
    ("N_strata", "Number of strata"),
    ("N_psu", "Number of primary clusters"),
    ("N_pop", "Population size"),
    ("N_subpop", "Subpopulation size"),
    ("N_sub", "Number of observations in a subpopulation"),
];

/// The parameters that have rows below the table for `exp(power * x)`: the name of the parameter,
/// that of the row, the power and the commands.
const DERIVED: [(&str, &str, f64, &str); 9] = [
    ("lnalpha", "alpha", 1.0, "nbreg tnbreg zinb xtpoisson"),
    ("lndelta", "delta", 1.0, "nbreg"),
    ("ln_r", "r", 1.0, "xtnbreg"),
    ("ln_s", "s", 1.0, "xtnbreg"),
    (
        "lnsig2u",
        "sigma_u",
        0.5,
        "xtlogit xtprobit xtcloglog xtpoisson",
    ),
    ("lnsigma", "sigma", 1.0, "streg intreg"),
    ("ln_p", "p", 1.0, "streg"),
    ("ln_p", "1/p", -1.0, "streg"),
    ("lngamma", "gamma", 1.0, "streg"),
];

pub(super) struct Report<'a> {
    pub(super) e: &'a ReturnStore,
    pub(super) data: &'a StataDataset,
    /// `r(table)`, also where Stata does not leave it.
    pub(super) table: &'a StataMatrix,
    pub(super) level: f64,
    pub(super) options: &'a Options,
    /// How the ratios are called, if the table has them.
    pub(super) eform: Option<&'a str>,
}

impl Report<'_> {
    fn text(&self, name: &str) -> &str {
        self.e.get_macro(name).unwrap_or_default()
    }

    fn is(&self, commands: &[&str]) -> bool {
        commands.contains(&self.text("cmd_mi"))
    }

    pub(super) fn lines(&self) -> Vec<String> {
        let hidden = ["nocoef", "notable", "nocitable"];
        let table = !hidden.iter().any(|name| self.options.has(name));
        let header = !self.options.has("noheader");
        let mut lines = if header { self.header() } else { Vec::new() };
        if table {
            let table = self.table();
            let width = table[0].len();
            lines.push(String::new());
            if let Some(clusters) = scalar(self.e, "N_clust_mi") {
                let (clusters, name) = (show(clusters, "%9.0g"), self.text("clustvar"));
                let clusters = clusters.trim();
                let text = format!("(Within VCE adjusted for {clusters} clusters in {name})");
                lines.push(format!("{text:>width$}"));
            }
            lines.extend(table);
        }
        lines
    }

    /// The numbers of observations, groups and imputations, the degrees of freedom and the test.
    fn header(&self) -> Vec<String> {
        let get = |name: &str| scalar(self.e, name);
        let narrow = self.is(&MEANS);
        let (left, name) = if narrow { (34, 16) } else { (48, 18) };
        let row = |text: &str, title: &str, value: String| {
            format!("{text:<left$}{title:<name$}= {value}")
        };
        let count = |x: f64| show(x, "%10.0fc");
        let title = self.title();
        let own = title.len() > left - 2;
        let mut lines = vec![String::new()];
        if own {
            lines.extend([
                self.text("title_mi").to_string(),
                title.clone(),
                String::new(),
            ]);
        }
        let texts = if own {
            ["", ""]
        } else {
            [self.text("title_mi"), &title]
        };
        let sizes = [("Imputations", "M_mi"), ("Number of obs", "N_mi")];
        for (text, (title, value)) in texts.iter().zip(sizes) {
            lines.push(row(text, title, count(get(value).unwrap_or(f64::NAN))));
        }
        // `mixed` has matrices, with a column for each level.
        let mixed = self.is(&["mixed", "xtmixed"]);
        let get = |name: &str| match self.e.get_matrix(name).map(floats).as_deref() {
            Some([only]) if mixed => Some(*only),
            _ => get(name),
        };
        if let Some(groups) = get("N_g_mi").filter(|_| !self.options.has("nogroup")) {
            let variable = self.text(if mixed { "ivars" } else { "ivar" });
            let variable = format!("Group variable: {variable}");
            let effects = match (
                self.text("distrib"),
                self.text("cmd_mi"),
                self.text("model"),
            ) {
                ("", "xtlogit" | "xtprobit" | "xtcloglog", "re") => "Gaussian",
                ("", "xtnbreg", "re") => "Beta",
                (distribution, ..) => distribution,
            };
            let effects = match effects {
                "" => String::new(),
                distribution => format!("Random effects u_i ~ {distribution}"),
            };
            let points = get("n_quad").map(|n| format!("Integration points = {n}"));
            let points = points.unwrap_or_default();
            lines.push(String::new());
            lines.push(row(&variable, "Number of groups", count(groups)));
            lines.push(format!("{effects:<48}Obs per group:"));
            for (text, title) in [("", "min"), (&*points, "avg"), ("", "max")] {
                let format = if title == "avg" { "%10.1fc" } else { "%10.0fc" };
                let value = show(get(&format!("g_{title}_mi")).unwrap_or(f64::NAN), format);
                lines.push(format!("{text:<62}{title} = {value}"));
            }
        }
        if get("N_strata_mi").is_some() && get("N_psu_mi").is_some() {
            let whole = |name: &str| show(get(name).unwrap_or(f64::NAN), "%9.0fc");
            let strata = format!("Number of strata  = {}", whole("N_strata_mi"));
            let units = format!("Number of PSUs    = {}", whole("N_psu_mi"));
            let size = |name: &str| get(name).map(|x| show(x, "%10.0gc"));
            lines.push(String::new());
            lines.push(row(
                &strata,
                "Population size",
                size("N_pop_mi").unwrap_or_default(),
            ));
            match (size("N_sub_mi"), size("N_subpop_mi")) {
                (Some(rows), Some(population)) => {
                    lines.push(row(&units, "Subpop. no. obs", rows));
                    lines.push(row("", "Subpop. size", population));
                }
                _ => lines.push(units),
            }
        }
        let fraction = |name: &str| show(get(name).unwrap_or(f64::NAN), "%10.4f");
        lines.push(row("", "Average RVI", fraction("rvi_avg_mi")));
        lines.push(row("", "Largest FMI", fraction("fmi_max_mi")));
        lines.extend(get("df_c_mi").map(|df| row("", "Complete DF", count(df))));

        let adjust = format!("DF adjustment:   {}", self.text("dfadjust_mi"));
        let vce = self.vce();
        let model = get("df_m_mi").filter(|_| !narrow);
        // Without a test the names on the left move down.
        let tested = get("F_mi").is_some();
        let sides = match model {
            Some(_) if tested => [&*adjust, "", ""],
            Some(_) => ["", "", &adjust],
            None => [&*adjust, "", &vce],
        };
        let names = ["DF:     min", "        avg", "        max"];
        let values = ["df_min_mi", "df_avg_mi", "df_max_mi"];
        for ((side, name), value) in sides.iter().zip(names).zip(values) {
            let value = show(get(value).unwrap_or(f64::NAN), "%10.2fc");
            lines.push(row(side, name, value));
        }
        if let Some(model) = model {
            let (df, value) = (get("df_r_mi"), get("F_mi").unwrap_or(f64::NAN));
            let df = show(df.filter(|_| tested).unwrap_or(f64::NAN), "%7.1f");
            let test = format!("F({model:>4},{df})");
            let side = if tested {
                "Model F test:       Equal FMI"
            } else {
                ""
            };
            lines.push(row(side, &test, show(value, "%10.2f")));
            lines.push(row(&vce, "Prob > F", fraction("p_mi")));
        }
        lines
    }

    fn title(&self) -> String {
        let title = self.text("title").to_string();
        let own = match (self.text("cmd_mi"), self.text("model")) {
            _ if !title.is_empty() => &title,
            ("xtreg", "fe") => "Fixed-effects (within) regression",
            ("xtreg", "re") => "Random-effects GLS regression",
            ("xtreg", "be") => "Between regression (regression on group means)",
            ("xtreg", "ml") => "Random-effects ML regression",
            ("clogit", _) => "Conditional (fixed-effects) logistic regression",
            ("stcox", _) => match (self.text("strata"), self.text("ties")) {
                ("", "efron") => "Cox regression: Efron method for ties",
                ("", _) => "Cox regression: Breslow method for ties",
                (_, "efron") => "Stratified Cox regr.: Efron method for ties",
                _ => "Stratified Cox regr.: Breslow method for ties",
            },
            ("qreg", _) => match scalar(self.e, "q") {
                Some(0.5) => "Median regression",
                Some(q) => return format!("{} Quantile regression", show(q, "%9.0g").trim()),
                None => "",
            },
            _ => "",
        };
        own.to_string()
    }

    fn vce(&self) -> String {
        let name = match self.text("wvce_mi") {
            "" => return String::new(),
            name @ ("ols" | "oim" | "opg" | "eim" | "iid") => name.to_uppercase(),
            _ if !self.text("vcetype").is_empty() => self.text("vcetype").to_string(),
            name => {
                let first = name.chars().take(1).flat_map(char::to_uppercase);
                first.chain(name.chars().skip(1)).collect()
            }
        };
        format!("Within VCE type: {name:>12}")
    }

    /// The titles above the numbers.
    fn titles(&self) -> Vec<String> {
        let narrow = self.is(&MEANS);
        let command = self.text("cmd_mi");
        let title = match (narrow, self.eform) {
            (true, _) => command[..1].to_uppercase() + &command[1..],
            (_, title) => title.unwrap_or("Coefficient").to_string(),
        };
        let mut first = format!("{title:>11}   Std. err.");
        if title == "Coefficient" {
            first = format!(" {title}  Std. err.");
        }
        let limits = format!("[{}% conf. interval]", self.level);
        let mut titles = Vec::new();
        if command == "proportion" {
            titles.push(format!("{:35}Normal", ""));
        }
        titles.push(match narrow {
            true => format!("{first}{limits:>25}"),
            false => format!("{first}      t    P>|t|{limits:>25}"),
        });
        titles
    }

    fn table(&self) -> Vec<String> {
        let k = self.table.cols;
        let v = self.e.get_matrix("V_mi").map(floats).unwrap_or_default();
        let offset = [self.text("offset"), self.text("offset1")].into_iter();
        let offset = offset.clone().find(|name| !name.is_empty());
        let base = scalar(self.e, "ibaseout").or_else(|| scalar(self.e, "i_base"));
        let printed = Printed {
            data: self.data,
            table: self.table,
            command: self.text("cmd_mi"),
            depvar: self.text("depvar"),
            titles: self.titles(),
            percent: false,
            legend: false,
            errors: None,
            offsets: [offset.unwrap_or_default(), self.text("offset2")],
            base_outcome: base,
            variances: (0..k).filter_map(|j| v.get(j * (k + 1)).copied()).collect(),
            empty: None,
            bases: Bases::None,
        };
        let mut lines = printed.lines(self.derived());
        let width = LINE.min(lines[0].len() + 1);
        lines.extend(self.notes(self.is(&MEANS), width));
        lines
    }

    /// The means of the standard deviations of `xtreg, fe` and `xtreg, re`.
    fn deviations(&self) -> Option<(f64, f64)> {
        let known = ["fe", "re"].contains(&self.text("model"));
        let get = |name| scalar(self.e, name).filter(|_| known);
        Some((get("sigma_u_mi")?, get("sigma_e_mi")?))
    }

    /// The rows below the coefficients.
    fn derived(&self) -> Vec<Line> {
        let row = |name: &str, numbers| Line::Row((name.to_string(), " "), numbers);
        let mut lines = Vec::new();
        if let Some((u, e)) = self.deviations() {
            let shown = |x: f64| format!("{:>11}", show(x, "%10.0g"));
            let share = shown(u * u / (u * u + e * e)) + "   (fraction of variance due to u_i)";
            lines.extend([
                row("sigma_u", shown(u)),
                row("sigma_e", shown(e)),
                row("rho", share),
            ]);
        }
        let command = self.text("cmd_mi");
        let (k, values) = (self.table.cols, floats(self.table));
        let stripes = &self.table.col_stripes;
        let own = |j: usize| {
            let (equation, name) = &stripes[j];
            let bare = name.trim_start_matches('/');
            (equation == "/" || bare != name).then_some(bare)
        };
        if k > 1 && [own(k - 2), own(k - 1)] == [Some("sigma_u"), Some("sigma_e")] {
            let v = self.e.get_matrix("V_mi").map(floats).unwrap_or_default();
            let v = |i: usize, j: usize| v[(k - i) * k + k - j];
            let (u, e) = (values[k - 2], values[k - 1]);
            let total = u * u + e * e;
            let (by_u, by_e) = (
                2.0 * u * e * e / total.powi(2),
                2.0 * u * u * e / total.powi(2),
            );
            let variance =
                by_u * by_u * v(2, 2) + by_e * by_e * v(1, 1) - 2.0 * by_u * by_e * v(2, 1);
            let [share, se] = [u * u / total, variance.sqrt()].map(|x| show(x, "%9.0g"));
            lines.push(row(
                "rho",
                match u == 0.0 {
                    true => format!("{share:>11}  (omitted)"),
                    false => format!("{share:>11}{se:>11}"),
                },
            ));
        }
        for (j, own) in (0..k).filter_map(|j| Some((j, own(j)?))) {
            let [b, se, low, high] = [0, 1, 4, 5].map(|row| values[row * k + j]);
            // `slope` is the size of the derivative of `f`.
            let mut push = |name: &str, f: &dyn Fn(f64) -> f64, slope: f64| {
                let limits = [f(low), f(high)];
                let [low, high] = [limits[0].min(limits[1]), limits[0].max(limits[1])];
                let cells = [(f(b), 11), (slope * se, 11), (low, 30), (high, 12)];
                let cells = cells.map(|(x, width)| format!("{:>width$}", show(x, "%9.0g")));
                lines.push(row(name, cells.concat()));
            };
            for (parameter, name, power, commands) in DERIVED {
                if parameter == own && commands.split(' ').any(|name| name == command) {
                    let f = |x: f64| (power * x).exp();
                    push(name, &f, f(b) * power.abs());
                }
            }
            let noise = match command {
                _ if own != "lnsig2u" => continue,
                "xtlogit" => std::f64::consts::PI.powi(2) / 3.0,
                "xtprobit" => 1.0,
                "xtcloglog" => std::f64::consts::PI.powi(2) / 6.0,
                _ => continue,
            };
            let share = |x: f64| 1.0 / (1.0 + noise * (-x).exp());
            push("rho", &share, share(b) * (1.0 - share(b)));
        }
        // `xtreg, mle` has the share right below the deviations.
        if !lines.is_empty() && (command != "xtreg" || self.deviations().is_some()) {
            lines.insert(0, Line::Divider);
        }
        lines
    }

    fn notes(&self, narrow: bool, width: usize) -> Vec<String> {
        let mut notes = Vec::new();
        let stripes = &self.table.col_stripes;
        let first = |name: &str| stripes.iter().any(|s| s.0 == stripes[0].0 && s.1 == name);
        let mut ratios = RATIOS.iter();
        if self.eform.is_some() {
            let ratio = ratios.clone().find(|r| self.options.ratio == Some(r.0));
            // Commands that do not store how many equations they have get no note.
            let counted = ["k_eq", "k_aux"]
                .iter()
                .any(|name| scalar(self.e, name).is_some());
            let first_only =
                self.table.values[8 * stripes.len()..].contains(&MatrixCell::Finite(0.0));
            if counted && first_only {
                let to = ratio.map(|ratio| format!(" to {}", ratio.2));
                let to = to.unwrap_or_default();
                let text = "Note: Estimates are transformed only in the first equation";
                notes.push(format!("{text}{to}."));
            }
            let usual = ratios.any(|r| r.4.split(' ').any(|name| self.is(&[name])));
            let usual = usual && first("_cons");
            if let Some(ratio) = ratio.filter(|ratio| !ratio.3.is_empty() && usual) {
                notes.push(format!("Note: _cons estimates baseline {}.", ratio.3));
            }
        } else if self.options.ratio == Some("hr") && !narrow {
            let text = "Note: Option hr is ignored with the accelerated failure-time form.";
            notes.push(text.to_string());
        }
        if self.e.get_scalar("sigma_u_mi").is_some() {
            let text = "Note: sigma_u and sigma_e are combined in the original metric.";
            notes.push(text.to_string());
        }
        if scalar(self.e, "esampvary_mi") == Some(1.0) {
            let size = |name: &str| show(scalar(self.e, name).unwrap_or(f64::NAN), "%12.0gc");
            let [least, most] = ["N_min_mi", "N_max_mi"].map(size);
            let sizes = match least == most {
                true => "are constant but observations vary".to_string(),
                false => format!("vary between {} and {}", least.trim(), most.trim()),
            };
            let text = "Warning: estimation sample varies across imputations; results may be";
            notes.push(format!("{text} biased.  Sample sizes {sizes}."));
        }
        let known = |name: &str| {
            let counts = self.e.get_matrix(name).map(floats).unwrap_or_default();
            scalar(self.e, name).is_some() || counts.last().is_some_and(|x| x.is_finite())
        };
        let varies = |name: &str| known(&format!("{name}_mi")) && !known(name);
        // Some survey commands do not store `e(_N)`.
        let rows = match self.e.get_matrix("_N") {
            Some(_) => !known("_N"),
            None => narrow && (varies("N") || varies("N_sub")),
        };
        if rows {
            let text = "Note: Numbers of observations in e(_N) vary among imputations.";
            notes.push(text.to_string());
        }
        for (name, what) in COUNTS.iter().filter(|count| !count.1.is_empty()) {
            if varies(name) {
                notes.push(format!("Note: {what} varies among imputations."));
            }
        }
        let indent = |text: &str| if text.starts_with("Note") { 6 } else { 9 };
        let lines = notes
            .iter()
            .flat_map(|text| wrapped(text, width, indent(text)));
        lines.collect()
    }
}

/// `text` in lines of at most `width` characters; all but the first are indented.
fn wrapped(text: &str, width: usize, indent: usize) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split_inclusive(' ') {
        let line = lines.last_mut().expect("a first line");
        if line.len() + word.trim_end().len() > width {
            line.truncate(line.trim_end().len());
            lines.push(" ".repeat(indent) + word);
        } else if !(line.trim().is_empty() && word == " ") {
            line.push_str(word);
        }
    }
    lines
}
