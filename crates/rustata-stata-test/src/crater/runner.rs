//! Tier B: Mechanical entrypoint discovery, bubblewrap-isolated parallel `stata-se` qualification,
//! baseline failure taxonomy, fail-closed reference caching under `$RUSTATA_STATA_REF_CACHE/crater-v1/`,
//! locked 75/25 Dev / Sealed Hold-Out partition, Dev failure-clustered hardening, and Blind Sealed
//! Hold-Out evaluation.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use rustata_kernel::commands::pkg_mirror::GITHUB_PURE_SOURCE_PINS;
use serde::{Deserialize, Serialize};

use crate::clean_room::sha256_hex;
use crate::compare::{
    ParityMismatch, compare_csv_bytes, compare_docx_bytes, compare_dta_bytes,
    compare_text_table_bytes, compare_xls_bytes, compare_xlsx_bytes,
};
use crate::driver::{BWRAP_NAMESPACE_ARGS, probe_bwrap};
use crate::report::clock::{
    EngineClocks, PaperClocks, PaperTime, TimingBasis, marker_statements, marker_time, paper_time,
};
use crate::schema::{DiffCase, OutputDecoder};

use super::{
    BlindHoldOutCheckpoint, DepositManifest, HoldOutFirewall, LicenseKind, LockedPartition,
    SpeedupSummary, Split, assign_split,
};

// The driver versions below key every cached stata-se capture. The paper-only timing markers
// ([`build_driver_do`]) did NOT bump them: the marker files live outside the staged deposit and
// leave every captured output unchanged, so captures taken before the markers stay valid. Such a
// capture has no [`CraterRefCapture::stata_paper`] and is only ever compared whole process against
// whole process.

/// Fail-closed ref-cache driver version for Cohort `v1` and `v2` (frozen).
pub const CRATER_DRIVER_VERSION: &str = "crater-driver-v11";

/// Fail-closed ref-cache driver version for Cohort `v3` (symmetric mechanical path,
/// case, compound-quote, depth-3 per-member collision-safe nested-zip recovery, primary-over-zip
/// ado/subdir/preload preference, sound `pr`/`de`/continuation/post-block-comment scope tracking,
/// batch GUI no-op short-circuit, verified non-SSC/SJ/academic/`grc1leg`/`clarify` `net install` &
/// offline `adoupdate` short-circuiting, and 1-shot transient `r(692)` / signal-crash retry).
pub const CRATER_DRIVER_VERSION_V3: &str = "crater-driver-v15";

/// Cohort-scoped symmetric mechanical staging profile so Cohort `v1`/`v2` caches remain 100%
/// bit-for-bit reproducible under [`CRATER_DRIVER_VERSION`] while Cohort `v3` runs all M2–M4
/// symmetric upgrades identically on both `stata-se` and `rustata-cli` under
/// [`CRATER_DRIVER_VERSION_V3`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StageProfile {
    /// Frozen Cohort `v1` / `v2` mechanical staging (`crater-driver-v11`).
    V2,
    /// Cohort `v3` mechanical staging (`crater-driver-v15`).
    V3,
}

impl StageProfile {
    #[must_use]
    pub fn for_cohort(cohort_version: &str) -> Self {
        if super::cohort_version_number(cohort_version).is_some_and(|v| v >= 3) {
            Self::V3
        } else {
            Self::V2
        }
    }

    #[must_use]
    pub fn driver_version(self) -> &'static str {
        match self {
            Self::V2 => CRATER_DRIVER_VERSION,
            Self::V3 => CRATER_DRIVER_VERSION_V3,
        }
    }
}

/// Real-world baseline replicability failure category in `stata-se` itself.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StataQualCategory {
    Pass,
    NoEntrypoint,
    HardcodedPath,
    MissingData,
    MissingSscPackage,
    NonStataDependency,
    VersionDrift,
    Timeout,
    InfraError(String),
    OtherStataError(i32),
}

impl StataQualCategory {
    #[must_use]
    pub fn label(&self) -> String {
        match self {
            Self::Pass => "pass".into(),
            Self::NoEntrypoint => "no_entrypoint".into(),
            Self::HardcodedPath => "hardcoded_path".into(),
            Self::MissingData => "missing_data".into(),
            Self::MissingSscPackage => "missing_ssc_package".into(),
            Self::NonStataDependency => "non_stata_dependency".into(),
            Self::VersionDrift => "version_drift".into(),
            Self::Timeout => "timeout".into(),
            Self::InfraError(reason) => format!("infra_error:{reason}"),
            Self::OtherStataError(rc) => format!("other_stata_error_r({rc})"),
        }
    }
}

/// Symmetric, non-semantic mechanical rewrite recorded in per-deposit provenance.
///
/// Every transform runs identically on the staged workspace BEFORE both `stata-se` and
/// `rustata-cli` execute, using deterministic stage-relative provenance targets (`<stage>/...`)
/// so transform drift between qualification and evaluation is detected fail-closed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MechanicalTransform {
    /// Rewrote a hardcoded user-path `cd`/`chdir`/`adopath`/`global`/`local` assignment to a
    /// stage-local target.
    BindRootPath {
        file: String,
        line: usize,
        from: String,
        to: String,
    },
    /// Rebound a missing or hardcoded file path operand to a unique basename inside the staged
    /// deposit.
    RebindUniqueBasename {
        file: String,
        line: usize,
        from: String,
        to: String,
    },
    /// Normalized Windows backslash separators (`\`) to `/` inside a path token.
    NormalizeSeparators {
        file: String,
        line: usize,
        from: String,
        to: String,
    },
    /// Short-circuited an offline `ssc install` / `net install` statement for a package already
    /// staged in the mounted `ssc-plus` overlay.
    ShortCircuitStagedSsc {
        file: String,
        line: usize,
        package: String,
    },
    /// Short-circuited a batch-incompatible interactive GUI viewer/clear no-op (`cls`, `browse`,
    /// `br`, `edit`, `window manage`) symmetrically under Cohort `v3` so Linux console `stata-se`
    /// and `rustata-cli` match macOS/Windows desktop Stata without semantic change.
    ShortCircuitGuiNoop {
        file: String,
        line: usize,
        command: String,
    },
    /// Auto-created referenced missing output subdirectories strictly inside the staged deposit.
    CreateOutputDirs { dirs: Vec<String> },
    /// Prepended `use "<dta>", clear` for a single-`.do` + single-`.dta` deposit containing no
    /// data-loading or data-consuming command.
    AutoPreloadLoneDta { file: String, dta: String },
    /// Bound a top-level `if c(username) == "..."` root-path selector condition to `1` so the
    /// first author's stage-rebound root-path assignment executes inside the sandbox.
    BindUsernameRoot {
        file: String,
        line: usize,
        from: String,
        to: String,
    },
    /// Safely unpacked a nested `.zip`, `.gz`, or `.tar.gz`/`.tgz` archive strictly inside the
    /// disposable staged workspace (zip-slip, symlink, and decompression-bomb guarded).
    UnpackNestedArchive {
        archive: String,
        extracted_files: usize,
    },
}

/// Per-deposit qualification telemetry recorded for ALL sampled deposits (pass OR fail).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualificationRecord {
    pub doi: String,
    pub slug: String,
    pub license: LicenseKind,
    pub entrypoint: Option<String>,
    pub category: StataQualCategory,
    pub stata_rc: i32,
    pub stata_ms: u64,
    pub output_files: usize,
    pub ref_cache_key: Option<String>,
    #[serde(default)]
    pub mechanical_transforms: Vec<MechanicalTransform>,
    /// Sanitized single-token missing command/package hint harvested ONLY from Dev-bucket
    /// `missing_ssc_package` failures (ALWAYS `None` for Hold-Out-bucket DOIs).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_command_hint: Option<String>,
}

/// Tier B qualification ledger + locked 75/25 partition.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QualificationReport {
    pub schema_version: u32,
    pub total_sampled: usize,
    pub qualified_count: usize,
    pub taxonomy_counts: BTreeMap<String, usize>,
    pub licenses: BTreeMap<String, usize>,
    pub partition: LockedPartition,
    pub records: Vec<QualificationRecord>,
}

/// Cached ground-truth reference capture for a single qualified deposit.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CraterRefCapture {
    pub doi: String,
    pub entrypoint: String,
    pub stata_rc: i32,
    /// Whole `stata-se` process (start-up and Java included), host wall time.
    pub stata_ms: u64,
    /// The paper alone (`None` in captures taken before the timing markers existed).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stata_paper: Option<PaperTime>,
    /// Set only by [`retime_dev_stata`]: the `stata_ms` of the qualification record this capture
    /// re-times. It ties the capture to that record, while `stata_ms` stays this run's own time.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub qualified_stata_ms: Option<u64>,
    pub output_files: BTreeMap<String, Vec<u8>>,
    #[serde(default)]
    pub mechanical_transforms: Vec<MechanicalTransform>,
}

impl CraterRefCapture {
    /// Whether this is a passing capture of the qualified workflow `rec`: the qualification run
    /// itself, or a re-timing of it. A re-timed capture that a later `qualify` reused IS that
    /// record's qualification run, so its own `stata_ms` counts as well.
    fn is_capture_of(&self, rec: &QualificationRecord) -> bool {
        super::normalize_doi(&self.doi) == super::normalize_doi(&rec.doi)
            && self.stata_rc == 0
            && rec.entrypoint.as_deref() == Some(self.entrypoint.as_str())
            && (self.stata_ms == rec.stata_ms || self.qualified_stata_ms == Some(rec.stata_ms))
            && self.mechanical_transforms == rec.mechanical_transforms
    }
}

/// Cached non-passing qualification classification (clean-room: zero raw Stata log text,
/// fail-closed under the same `crater-driver-v8` + deposit + `ssc-plus` + `stata-native-plus` digest).
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CraterFailCapture {
    doi: String,
    entrypoint: String,
    category: StataQualCategory,
    stata_rc: i32,
    stata_ms: u64,
    timeout_secs: u64,
    #[serde(default)]
    mechanical_transforms: Vec<MechanicalTransform>,
    /// Populated ONLY for Dev-bucket `missing_ssc_package` failures; ALWAYS `None` for Hold-Out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    missing_command_hint: Option<String>,
}

/// Root-cause failure cluster across the Dev split.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FailureCluster {
    pub signature: String,
    pub count: usize,
    pub sample_dois: Vec<String>,
}

/// Individual Dev-split comparison outcome (never populated for Hold-Out deposits).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevOutcome {
    pub doi: String,
    pub slug: String,
    pub pass: bool,
    pub rustata_rc: i32,
    /// Whole engine process, host wall time (both engines).
    pub rustata_ms: u64,
    pub stata_ms: u64,
    /// The paper alone, when the run (or the cached capture) has timing markers.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rustata_paper: Option<PaperTime>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stata_paper: Option<PaperTime>,
    /// What `speedup` compares: paper-only times when both engines have one, else whole processes.
    #[serde(default)]
    pub timing_basis: TimingBasis,
    pub speedup: f64,
    pub failure_signature: Option<String>,
    pub static_missing_gt_traps: usize,
    pub files_compared: usize,
    #[serde(default)]
    pub deposit_files_compared: usize,
}

/// The recorded clocks of one paper.
fn paper_clocks(
    stata_ms: u64,
    stata_paper: Option<PaperTime>,
    rustata_ms: u64,
    rustata_paper: Option<PaperTime>,
) -> PaperClocks {
    let engine = |process_ms: u64, paper: Option<PaperTime>| EngineClocks {
        process_ms: process_ms as f64,
        paper_ms: paper.map(|p| p.ms),
    };
    PaperClocks {
        stata: engine(stata_ms, stata_paper),
        rustata: engine(rustata_ms, rustata_paper),
    }
}

impl DevOutcome {
    #[must_use]
    pub fn clocks(&self) -> PaperClocks {
        paper_clocks(
            self.stata_ms,
            self.stata_paper,
            self.rustata_ms,
            self.rustata_paper,
        )
    }
}

/// Aggregate Dev-split hardening report (`threads = 1`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevRunReport {
    pub schema_version: u32,
    pub threads: usize,
    pub total_dev: usize,
    pub passed: usize,
    pub pass_rate: f64,
    /// Every passing paper on one basis ([`SpeedupSummary::from_clocks`]).
    pub speedup: SpeedupSummary,
    /// The passing papers that have a paper-only time in both engines, when `speedup` had to fall
    /// back to whole processes because the others do not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speedup_paper_only_subset: Option<SpeedupSummary>,
    pub failure_clusters: Vec<FailureCluster>,
    pub outcomes: Vec<DevOutcome>,
}

/// Internal raw outcome for Hold-Out evaluation (never serialized or logged; consumed strictly by
/// [`HoldOutFirewall::summarize_blind_holdout`]).
#[derive(Debug, Clone)]
pub struct HoldOutRawOutcome {
    pub pass: bool,
    pub rustata_ms: u64,
    pub stata_ms: u64,
    pub rustata_paper: Option<PaperTime>,
    pub stata_paper: Option<PaperTime>,
    pub license: LicenseKind,
    /// Cohort v2 membership flag (`Some(true)` = Cohort v2-fresh, `Some(false)` = Cohort v1,
    /// `None` = unversioned or superseded by `cohort_bucket` on Cohort v3+).
    pub is_v2_fresh: Option<bool>,
    /// Optional explicit multi-cohort bucket (`"v1"`, `"v2_fresh"`, `"v3_fresh"`) for Cohort v3+.
    pub cohort_bucket: Option<String>,
}

impl HoldOutRawOutcome {
    #[must_use]
    pub fn clocks(&self) -> PaperClocks {
        paper_clocks(
            self.stata_ms,
            self.stata_paper,
            self.rustata_ms,
            self.rustata_paper,
        )
    }
}

/// Mechanical, non-semantic entrypoint discovery (`master.do`, `0_runall.do`, `Step00_*.do`,
/// README `.do` hints, `01_*.do`, single top-level `.do`, else shallowest alphabetical `.do`).
#[must_use]
pub fn discover_entrypoint(dep_dir: &Path) -> Option<PathBuf> {
    const PRIORITY_NAMES: &[&str] = &[
        "master.do",
        "00_master.do",
        "0_master.do",
        "01_master.do",
        "step00_master.do",
        "main.do",
        "00_main.do",
        "0_main.do",
        "run.do",
        "run_all.do",
        "runall.do",
        "0_runall.do",
        "00_runall.do",
        "0_run_all.do",
        "00_run_all.do",
        "do_all.do",
        "doall.do",
        "all.do",
        "replication.do",
        "metafile.do",
    ];

    let mut do_files = Vec::new();
    collect_files_with_ext(dep_dir, dep_dir, "do", &mut do_files);
    if do_files.is_empty() {
        return None;
    }

    // Sort by (directory depth, lowercase filename, full path) so shallowest master scripts win.
    do_files.sort_by(|a, b| {
        let da = a.components().count();
        let db = b.components().count();
        da.cmp(&db).then_with(|| a.cmp(b))
    });

    // 1. Exact priority names ranked strictly shallowest-first, then by priority rank (so a root
    //    `main.do` outranks a nested `sub/master.do`).
    if let Some(hit) = do_files
        .iter()
        .filter_map(|p| {
            let fname = p.file_name()?.to_str()?;
            let rank = PRIORITY_NAMES
                .iter()
                .position(|want| fname.eq_ignore_ascii_case(want))?;
            Some((p.components().count(), rank, p))
        })
        .min_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| a.1.cmp(&b.1))
                .then_with(|| a.2.cmp(b.2))
        })
        .map(|(_, _, p)| p.clone())
    {
        return Some(hit);
    }

    // 2. High-confidence master/run-all filename patterns (shallowest first).
    let matches_pattern = |p: &Path, pred: &dyn Fn(&str) -> bool| -> bool {
        p.file_name()
            .and_then(|s| s.to_str())
            .map(str::to_ascii_lowercase)
            .is_some_and(|n| pred(&n))
    };
    for pred in [
        &(|n: &str| {
            n.starts_with("00_master")
                || n.starts_with("0_master")
                || n.starts_with("00_run")
                || n.starts_with("0_run")
                || n.starts_with("step00_")
                || n.starts_with("step0_")
        }) as &dyn Fn(&str) -> bool,
        &(|n: &str| {
            n.contains("master")
                || n.contains("runall")
                || n.contains("run_all")
                || n.contains("do_all")
        }),
        &(|n: &str| n.ends_with(".main.do") || n.ends_with("_main.do") || n.ends_with(" main.do")),
    ] {
        if let Some(hit) = do_files.iter().find(|p| matches_pattern(p, pred)) {
            return Some(hit.clone());
        }
    }

    // 3. Mechanical README hint (if a top-level or wrapper-root README names a `.do` file in this
    //    deposit, prefer one mentioned on an execution-hint line, else first mentioned `.do`).
    if let Some(hint) = discover_readme_entrypoint_hint(dep_dir, &do_files) {
        return Some(hint);
    }

    // 3.5 / 4. Ordered step-1 prefix (`01_*`, `1_*`, `step01_*`, `step1_*`, `part01_*`, `part1_*`)
    //          takes precedence over helper-including later steps (`02_analysis.do`), EXCEPT when
    //          an un-numbered call-graph orchestrator calls >= 2 distinct numbered steps.
    let step1_hit = do_files
        .iter()
        .find(|p| is_step1_entrypoint_name(p))
        .cloned();
    if let Some(step1) = step1_hit {
        if do_files.len() >= 2
            && let Some(orchestrator) = discover_call_graph_driver(dep_dir, &do_files, true)
        {
            return Some(orchestrator);
        }
        return Some(step1);
    }

    // 3.5b. Static `do`/`run`/`include` call-graph orchestrator detection when no step-1 prefix
    //       exists: if a multi-script deposit has a root driver script (`in_degree == 0 &&
    //       out_degree >= 1`) that invokes other `.do` scripts in this deposit, pick the
    //       highest-out-degree shallowest driver.
    if do_files.len() >= 2
        && let Some(driver) = discover_call_graph_driver(dep_dir, &do_files, false)
    {
        return Some(driver);
    }

    // 4.5. Multi-script build-before-analysis detection: when no master/driver/step-1 script
    //      exists, prefer a data-producer script whose written `.dta` is consumed by another
    //      script (and not already shipped on disk), or a build/clean/prep script over an
    //      alphabetically earlier analysis/table/figure script.
    if do_files.len() >= 2
        && let Some(builder) = discover_build_before_analysis(dep_dir, &do_files)
    {
        return Some(builder);
    }

    // 5. Prefer a single top-level `.do` file, else the first shallowest `.do` file.
    let root_dos: Vec<&PathBuf> = do_files
        .iter()
        .filter(|p| p.components().count() == 1)
        .collect();
    if root_dos.len() == 1 {
        return Some(root_dos[0].clone());
    }
    Some(do_files[0].clone())
}

/// Parse a leading pipeline step number (`01_`, `01.`, `01 `, `01-`, `1_`, `1.`, `1 `, `1-`,
/// `step01_`, `step1_`, `part01_`, `part1_`, etc.), rejecting decimal sub-versions like
/// `1.5_appendix.do` and 4-digit years like `2020_survey.do`.
fn extract_pipeline_step_number(p: &Path) -> Option<u32> {
    let n = p.file_name().and_then(|s| s.to_str())?;
    let low = n.to_ascii_lowercase();
    let rest = low
        .strip_prefix("step")
        .or_else(|| low.strip_prefix("part"))
        .unwrap_or(low.as_str());
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 3 {
        return None;
    }
    let sep = *rest.as_bytes().get(digits)?;
    let valid_sep = match sep {
        b'_' | b' ' | b'-' => true,
        b'.' => !rest
            .as_bytes()
            .get(digits + 1)
            .is_some_and(u8::is_ascii_digit),
        _ => false,
    };
    if !valid_sep {
        return None;
    }
    rest[..digits].parse::<u32>().ok()
}

fn is_step1_entrypoint_name(p: &Path) -> bool {
    extract_pipeline_step_number(p) == Some(1)
}

fn is_numbered_step_name(p: &Path) -> bool {
    extract_pipeline_step_number(p).is_some()
}

/// Static call-graph root detector: find a `.do` file that invokes other `.do` files in
/// `do_files` (`do`/`run`/`include`) and is not itself invoked by any other `.do` file.
/// When `require_multi_numbered_targets` is true (a `01_*` script is present), ONLY an un-numbered
/// orchestrator invoking >= 2 distinct numbered pipeline scripts qualifies.
fn discover_call_graph_driver(
    dep_dir: &Path,
    do_files: &[PathBuf],
    require_multi_numbered_targets: bool,
) -> Option<PathBuf> {
    if do_files.len() < 2 || do_files.len() > 64 {
        return None;
    }
    let mut name_to_indices: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (idx, rel) in do_files.iter().enumerate() {
        if let Some(fname) = rel.file_name().and_then(|s| s.to_str()) {
            let low = fname.to_ascii_lowercase();
            name_to_indices.entry(low).or_default().push(idx);
        }
    }

    let mut out_edges: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); do_files.len()];
    let mut in_degree = vec![0usize; do_files.len()];

    for (src_idx, rel) in do_files.iter().enumerate() {
        let full = dep_dir.join(rel);
        let text = read_capped_string(&full, 128 * 1024);
        let mut in_blk = false;
        let mut in_raw = false;
        let mut semi = false;
        for line in text.lines() {
            let t_raw = line.trim();
            if in_raw {
                if t_raw.eq_ignore_ascii_case("end") {
                    in_raw = false;
                }
                continue;
            }
            let cleaned = mask_block_comments_same_len(line, &mut in_blk);
            let t = cleaned.trim();
            if t.is_empty() {
                continue;
            }
            if let Some(m) = parse_delimit_directive_crater(t) {
                semi = m;
                continue;
            }
            if !semi && (t.starts_with('*') || t.starts_with("//")) {
                continue;
            }
            let segs: Vec<&str> = if semi {
                split_top_level_semis(&cleaned)
            } else {
                vec![cleaned.as_str()]
            };
            for seg in segs {
                let s = strip_inline_slash_comment(seg).trim();
                if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
                    continue;
                }
                if opens_raw_end_block_crater(s) {
                    in_raw = true;
                    break;
                }
                let (_, core) = strip_stata_prefixes(s);
                let first = core
                    .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !matches!(first.as_str(), "do" | "run" | "include") {
                    continue;
                }
                if let Some((ts, te, _)) = extract_cmd_path_operand_span(s, &first) {
                    let raw_target = strip_stata_token_quotes(s[ts..te].trim()).trim();
                    let base = raw_target
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or("")
                        .trim()
                        .to_ascii_lowercase();
                    if base.is_empty() || has_stata_macro_ref(&base) {
                        continue;
                    }
                    let lookup = if base.ends_with(".do") {
                        base
                    } else {
                        format!("{base}.do")
                    };
                    if let Some(targets) = name_to_indices.get(&lookup) {
                        for &dst_idx in targets {
                            if dst_idx != src_idx && out_edges[src_idx].insert(dst_idx) {
                                in_degree[dst_idx] += 1;
                            }
                        }
                    }
                }
            }
        }
    }

    let is_test_dir_script = |p: &Path| {
        p.components().any(|c| {
            matches!(
                c.as_os_str()
                    .to_string_lossy()
                    .to_ascii_lowercase()
                    .as_str(),
                "test" | "tests"
            )
        })
    };
    let candidates: Vec<usize> = (0..do_files.len())
        .filter(|&i| {
            if in_degree[i] != 0 || out_edges[i].is_empty() || is_test_dir_script(&do_files[i]) {
                return false;
            }
            if require_multi_numbered_targets {
                if is_numbered_step_name(&do_files[i]) {
                    return false;
                }
                let numbered_targets = out_edges[i]
                    .iter()
                    .filter(|&&dst| is_numbered_step_name(&do_files[dst]))
                    .count();
                numbered_targets >= 2
            } else {
                do_files.len() < 3 || out_edges[i].len() >= 2
            }
        })
        .collect();
    let max_out = candidates
        .iter()
        .map(|&i| out_edges[i].len())
        .max()
        .unwrap_or(0);
    if max_out == 0 {
        return None;
    }
    let top: Vec<usize> = candidates
        .into_iter()
        .filter(|&i| out_edges[i].len() == max_out)
        .collect();
    if top.len() != 1 {
        return None;
    }
    Some(do_files[top[0]].clone())
}

/// Collect lowercase `.dta` basenames read by `use`/`merge`/`append` statements in `raw_bytes`.
fn collect_read_dta_basenames_bytes(raw_bytes: &[u8], out: &mut BTreeSet<String>) {
    let text = decode_raw_path_text(raw_bytes);
    let mut in_blk = false;
    let mut in_raw = false;
    let mut semi = false;
    for line in text.lines() {
        let t_raw = line.trim();
        if in_raw {
            if t_raw.eq_ignore_ascii_case("end") {
                in_raw = false;
            }
            continue;
        }
        let cleaned = mask_block_comments_same_len(line, &mut in_blk);
        let t = cleaned.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(m) = parse_delimit_directive_crater(t) {
            semi = m;
            continue;
        }
        if !semi && (t.starts_with('*') || t.starts_with("//")) {
            continue;
        }
        let segs: Vec<&str> = if semi {
            split_top_level_semis(&cleaned)
        } else {
            vec![cleaned.as_str()]
        };
        for seg in segs {
            let s = strip_inline_slash_comment(seg).trim();
            if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
                continue;
            }
            if opens_raw_end_block_crater(s) {
                in_raw = true;
                break;
            }
            let (_, core) = strip_stata_prefixes(s);
            let first = core
                .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            let canon = super::census::canonicalize_command(&first);
            if !matches!(canon.as_str(), "use" | "merge" | "append") {
                continue;
            }
            if let Some((ts, te, _)) = extract_cmd_path_operand_span(s, &canon) {
                let raw_tok = strip_stata_token_quotes(s[ts..te].trim()).trim();
                let tail = raw_tok.rsplit(['/', '\\']).next().unwrap_or("").trim();
                let base = if has_stata_macro_ref(tail) {
                    tail.rsplit(['}', '\''])
                        .next()
                        .unwrap_or("")
                        .trim_start_matches(['/', '\\'])
                } else {
                    tail
                }
                .to_ascii_lowercase();
                if !base.is_empty() && !has_stata_macro_ref(&base) {
                    if base.ends_with(".dta") {
                        out.insert(base);
                    } else if !base.contains('.') {
                        out.insert(format!("{base}.dta"));
                    }
                }
            }
        }
    }
}

/// Multi-script build-before-analysis entrypoint detection when no `master.do`, README hint,
/// call-graph driver, or `01_*` prefix exists.
fn discover_build_before_analysis(dep_dir: &Path, do_files: &[PathBuf]) -> Option<PathBuf> {
    if do_files.len() < 2 || do_files.len() > 64 {
        return None;
    }
    let mut existing_dtas = Vec::new();
    collect_files_with_ext(dep_dir, dep_dir, "dta", &mut existing_dtas);
    let shipped_dta_names: BTreeSet<String> = existing_dtas
        .iter()
        .filter_map(|p| p.file_name()?.to_str().map(str::to_ascii_lowercase))
        .collect();

    let mut writes_per_script: Vec<BTreeSet<String>> = Vec::with_capacity(do_files.len());
    let mut reads_per_script: Vec<BTreeSet<String>> = Vec::with_capacity(do_files.len());
    for rel in do_files {
        let bytes = std::fs::read(dep_dir.join(rel)).unwrap_or_default();
        let mut w = BTreeSet::new();
        let mut r = BTreeSet::new();
        collect_written_basenames_bytes(&bytes, &mut w);
        collect_read_dta_basenames_bytes(&bytes, &mut r);
        writes_per_script.push(w);
        reads_per_script.push(r);
    }

    // 1. Producer -> consumer dependency: script A writes a `.dta` (not already shipped on disk)
    //    that another script B reads. Prefer the producer with the most downstream consumers
    //    whose own reads do not depend on an unshipped file written by yet another script.
    let mut consumer_counts = vec![0usize; do_files.len()];
    let mut depends_on_other = vec![false; do_files.len()];
    for i in 0..do_files.len() {
        for j in 0..do_files.len() {
            if i == j {
                continue;
            }
            let feeds_j = writes_per_script[i].iter().any(|f| {
                f.ends_with(".dta")
                    && !shipped_dta_names.contains(f)
                    && reads_per_script[j].contains(f)
            });
            if feeds_j {
                consumer_counts[i] += 1;
                depends_on_other[j] = true;
            }
        }
    }
    if let Some(best_producer) = (0..do_files.len())
        .filter(|&i| consumer_counts[i] > 0 && !depends_on_other[i])
        .min_by(|&a, &b| {
            consumer_counts[b]
                .cmp(&consumer_counts[a])
                .then_with(|| {
                    do_files[a]
                        .components()
                        .count()
                        .cmp(&do_files[b].components().count())
                })
                .then_with(|| do_files[a].cmp(&do_files[b]))
        })
    {
        return Some(do_files[best_producer].clone());
    }

    // 2. Filename role tie-breaker: if the shallowest alphabetical script is clearly an analysis /
    //    table / figure / appendix script AND a sibling build / clean / prep script exists at the
    //    same or shallower depth, prefer the build/clean/prep script.
    let is_analysis_name = |p: &Path| -> bool {
        let Some(n) = p.file_name().and_then(|s| s.to_str()) else {
            return false;
        };
        let low = n.to_ascii_lowercase();
        [
            "analy", "table", "tab_", "fig", "appendix", "robust", "reg", "est", "model", "plot",
            "graph", "result",
        ]
        .iter()
        .any(|k| low.starts_with(k) || low.contains(&format!("_{k}")))
    };
    let is_build_name = |p: &Path| -> bool {
        let Some(n) = p.file_name().and_then(|s| s.to_str()) else {
            return false;
        };
        let low = n.to_ascii_lowercase();
        [
            "build",
            "clean",
            "prep",
            "construct",
            "create",
            "make",
            "setup",
            "import",
            "compile",
            "data_build",
            "data_clean",
            "data_prep",
            "dataprep",
            "dataclean",
        ]
        .iter()
        .any(|k| low.starts_with(k) || low.contains(&format!("_{k}")))
    };
    let default_pick = &do_files[0];
    if is_analysis_name(default_pick) && !is_build_name(default_pick) {
        let default_depth = default_pick.components().count();
        if let Some(hit) = do_files
            .iter()
            .filter(|p| {
                p.components().count() <= default_depth && is_build_name(p) && !is_analysis_name(p)
            })
            .min_by(|a, b| {
                a.components()
                    .count()
                    .cmp(&b.components().count())
                    .then_with(|| a.cmp(b))
            })
        {
            return Some(hit.clone());
        }
    }
    None
}

fn discover_readme_entrypoint_hint(dep_dir: &Path, do_files: &[PathBuf]) -> Option<PathBuf> {
    const MAX_README_BYTES: usize = 64 * 1024;
    let mut search_roots = vec![dep_dir.to_path_buf()];
    let unwrapped = unwrap_single_subdir(dep_dir);
    if unwrapped != dep_dir {
        search_roots.push(unwrapped);
    }
    let mut readme_text = String::new();
    for dir in search_roots {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        let mut candidates: Vec<PathBuf> = rd
            .filter_map(Result::ok)
            .filter(|e| e.file_type().is_ok_and(|ft| ft.is_file()))
            .map(|e| e.path())
            .filter(|p| {
                let name = p
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                name.starts_with("readme")
                    && (name == "readme"
                        || name.ends_with(".md")
                        || name.ends_with(".txt")
                        || name.ends_with(".rst"))
            })
            .collect();
        candidates.sort();
        if let Some(path) = candidates.first() {
            let text = read_capped_string(path, MAX_README_BYTES);
            if !text.is_empty() {
                readme_text = text;
                break;
            }
        }
    }
    if readme_text.is_empty() {
        return None;
    }

    // Map lowercase `.do` basename -> shallowest matching PathBuf in `do_files`.
    let mut by_name: Vec<(String, PathBuf)> = do_files
        .iter()
        .filter_map(|p| {
            let name = p.file_name()?.to_str()?.to_ascii_lowercase();
            Some((name, p.clone()))
        })
        .collect();
    // Match longer filenames first so `01_master.do` matches before `master.do`.
    by_name.sort_by(|a, b| b.0.len().cmp(&a.0.len()).then_with(|| a.1.cmp(&b.1)));

    let mut first_any: Option<PathBuf> = None;
    for line in readme_text.lines() {
        let low = line.to_ascii_lowercase();
        if !low.contains(".do") {
            continue;
        }
        let is_exec_hint = low.contains("master")
            || low.contains("main")
            || low.contains("run ")
            || low.contains("execute")
            || low.contains("start")
            || low.contains("replication")
            || low.contains("reproduce")
            || low.contains("all tables")
            || low.contains("all figures");
        for (fname, path) in &by_name {
            if low.contains(fname.as_str()) {
                if is_exec_hint {
                    return Some(path.clone());
                }
                if first_any.is_none() {
                    first_any = Some(path.clone());
                }
            }
        }
    }
    first_any
}

fn collect_files_with_ext(root: &Path, cur: &Path, ext_lower: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(cur) else {
        return;
    };
    for entry in rd.filter_map(Result::ok) {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            let name = entry.file_name();
            if name == ".git" || name == "__MACOSX" {
                continue;
            }
            collect_files_with_ext(root, &p, ext_lower, out);
        } else if ft.is_file()
            && p.extension()
                .and_then(|s| s.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(ext_lower))
            && let Ok(rel) = p.strip_prefix(root)
        {
            out.push(rel.to_path_buf());
        }
    }
}

/// Unwrap single-child top-level wrapper directories (common in Zenodo/GitHub zip archives).
fn unwrap_single_subdir(root: &Path) -> PathBuf {
    let mut cur = root.to_path_buf();
    for _ in 0..3 {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            break;
        };
        let mut dirs = Vec::new();
        let mut files = 0usize;
        for entry in rd.filter_map(Result::ok) {
            let name = entry.file_name();
            let ns = name.to_string_lossy();
            if ns == ".git" || ns == "__MACOSX" || ns == "manifest.json" || ns.starts_with('.') {
                continue;
            }
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                dirs.push(entry.path());
            } else if ft.is_file() {
                files += 1;
            }
        }
        if files == 0 && dirs.len() == 1 {
            cur = dirs.remove(0);
        } else {
            break;
        }
    }
    cur
}

/// Determine the canonical project root directory inside `stage_dir` for binding hardcoded root
/// macros (unwrapping archive wrapper folders and stepping out of `code/`/`scripts/`/`do/`).
fn determine_deposit_root(stage_dir: &Path, entry_rel: &Path) -> PathBuf {
    const CODE_SUBDIRS: &[&str] = &[
        "code", "codes", "scripts", "script", "do", "dofile", "dofiles", "do_files", "do-files",
        "0_code", "00_code", "01_code", "1_code", "prog", "progs", "program", "programs", "stata",
        "src", "analysis",
    ];
    let bundle_root = unwrap_single_subdir(stage_dir);
    let entry_abs = stage_dir.join(entry_rel);
    if let Some(entry_dir) = entry_abs.parent() {
        if let Some(dir_name) = entry_dir.file_name().and_then(|s| s.to_str()) {
            let low = dir_name.to_ascii_lowercase();
            if CODE_SUBDIRS.contains(&low.as_str())
                && let Some(parent) = entry_dir.parent()
                && parent.starts_with(stage_dir)
            {
                return parent.to_path_buf();
            }
        }
        if entry_dir.starts_with(&bundle_root) {
            return bundle_root;
        }
    }
    bundle_root
}

fn contains_hardcoded_user_path(s: &str) -> bool {
    contains_hardcoded_user_path_for_profile(s, StageProfile::V2)
}

fn contains_hardcoded_user_path_for_profile(s: &str, profile: StageProfile) -> bool {
    let trimmed = s.trim().trim_matches('"').trim();
    if trimmed.is_empty() {
        return false;
    }
    let low = trimmed.to_ascii_lowercase();
    // Never rewrite Stata filter expressions or comparisons (`if center == 1`).
    if low.starts_with("if ")
        || low.contains("==")
        || low.contains("!=")
        || low.contains("<=")
        || low.contains(">=")
    {
        return false;
    }
    // Under V3, URLs (`https://...`, `http://...`, `ftp://...`, `mailto:...`) are never local
    // hardcoded user filesystem paths.
    if profile == StageProfile::V3
        && (low.contains("://")
            || low.starts_with("http:")
            || low.starts_with("https:")
            || low.starts_with("ftp:")
            || low.starts_with("mailto:"))
    {
        return false;
    }
    // 1. Windows drive prefix at start of path (`C:\...`, `D:/...`, excluding URLs `://` and
    //    label codes like `"D:East"` that have no path separator).
    let bytes = low.as_bytes();
    let has_drive_prefix = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
        && !low.contains("://");
    if has_drive_prefix {
        return true;
    }
    // 2. Absolute POSIX home/user/volume/cluster mount or home tilde or UNC share prefix.
    if low.starts_with("/users/")
        || low.starts_with("/home/")
        || low.starts_with("/volumes/")
        || low.starts_with("/mnt/")
        || low.starts_with("/data/")
        || low.starts_with("/project/")
        || low.starts_with("/projects/")
        || low.starts_with("/scratch/")
        || low.starts_with("/work/")
        || low.starts_with("/research/")
        || low.starts_with("/dropbox/")
        || low.starts_with("/storage/")
        || low.starts_with("/cluster/")
        || low.starts_with("/shared/")
        || low.starts_with("/export/")
        || low.starts_with("/afs/")
        || low.starts_with("/gpfs/")
        || low.starts_with("/nobackup/")
        || low.starts_with("~/")
        || low.starts_with("\\\\")
        || (profile == StageProfile::V3
            && (low.starts_with("/library/cloudstorage/")
                || low.starts_with("/private/var/")
                || low.starts_with("/opt/")
                || low.starts_with("/srv/")
                || low.starts_with("/media/")
                || low.starts_with("/var/folders/")))
    {
        return true;
    }
    // 3. Explicit path separator (`/` or `\`) combined with a user-machine / cloud-sync path marker
    //    (requires an actual separator so prose like `"Source: Dropbox"` or `"city center"` never matches).
    let has_sep = low.contains('/') || low.contains('\\');
    if has_sep
        && (low.contains("/users/")
            || low.contains("\\users\\")
            || low.contains("/home/")
            || low.contains("/volumes/")
            || low.contains("/mnt/")
            || low.contains("dropbox")
            || low.contains("onedrive")
            || low.contains("googledrive")
            || low.contains("google drive")
            || low.contains("icloud")
            || low.contains("box sync")
            || low.contains("path/to/")
            || low.contains("path\\to\\"))
    {
        return true;
    }
    // 3b. V3-only extra filesystem markers strictly require a rooted absolute/drive/UNC/`~` prefix
    //     and path-segment boundaries so relative project dirs (`data/downloads/p.dta`), URLs, and
    //     prose (`"my driveway w/o parking"`) can NEVER false-match.
    if profile == StageProfile::V3 {
        let has_rooted_prefix = has_drive_prefix
            || low.starts_with('/')
            || low.starts_with("~/")
            || low.starts_with("~\\")
            || low.starts_with("\\\\");
        if has_rooted_prefix {
            let norm = low.replace('\\', "/");
            let has_seg = |seg: &str| {
                norm.contains(&format!("/{seg}/")) || norm.ends_with(&format!("/{seg}"))
            };
            if has_seg("sharepoint")
                || has_seg("box.com")
                || has_seg("cloudstorage")
                || has_seg("my drive")
                || has_seg("shared drives")
                || has_seg("desktop")
                || has_seg("documents")
                || has_seg("downloads")
            {
                return true;
            }
        }
    }
    // 4. Explicit path-specific bracketed/angle author placeholder templates (never generic
    //    non-path prompts like `"[Your name]"`).
    const PATH_PLACEHOLDERS: &[&str] = &[
        "[insert path",
        "[insert dir",
        "[insert folder",
        "[insert working",
        "[please insert path",
        "[please insert dir",
        "[please insert folder",
        "[your path",
        "[your dir",
        "[your folder",
        "[your working",
        "<your path",
        "<your dir",
        "<your folder",
        "<insert path",
        "<insert dir",
        "<insert folder",
    ];
    PATH_PLACEHOLDERS.iter().any(|p| low.starts_with(p))
}

/// Decode raw script path bytes to UTF-8 if valid, else losslessly via Latin-1 (never injecting
/// the `0x1F` ASCII-index sentinel).
fn decode_raw_path_text(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => raw.iter().map(|&b| b as char).collect(),
    }
}

/// Wrap raw bytes inside double quotes `"..."` for byte-preserving script edits.
fn quote_raw_bytes(inner: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(inner.len() + 2);
    out.push(b'"');
    out.extend_from_slice(inner);
    out.push(b'"');
    out
}

/// Wrap a filesystem path inside double quotes `"..."` preserving exact OS path bytes on Unix.
fn quote_path_bytes(path: &Path) -> Vec<u8> {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        quote_raw_bytes(path.as_os_str().as_bytes())
    }
    #[cfg(not(unix))]
    {
        quote_raw_bytes(path.display().to_string().as_bytes())
    }
}

fn join_raw_basename(dir: &Path, raw_base: &[u8]) -> PathBuf {
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        dir.join(std::ffi::OsStr::from_bytes(raw_base))
    }
    #[cfg(not(unix))]
    {
        dir.join(decode_raw_path_text(raw_base))
    }
}

/// Whether `s` contains an actual Stata global (`$name`, `${name}`) or local (`` `name' ``) macro
/// reference — NOT a bare trailing regex anchor like `^\d+$`.
fn has_stata_macro_ref(s: &str) -> bool {
    let bytes = s.as_bytes();
    for i in 0..bytes.len() {
        match bytes[i] {
            b'$' => {
                if i + 1 < bytes.len() {
                    if bytes[i + 1] == b'{' {
                        if i + 2 < bytes.len()
                            && (bytes[i + 2].is_ascii_alphabetic() || bytes[i + 2] == b'_')
                        {
                            return true;
                        }
                    } else if bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_' {
                        return true;
                    }
                }
            }
            b'`' => {
                if i + 1 < bytes.len()
                    && (bytes[i + 1].is_ascii_alphabetic() || bytes[i + 1] == b'_')
                    && bytes[i + 1..].contains(&b'\'')
                {
                    return true;
                }
            }
            _ => {}
        }
    }
    false
}

/// Whether `raw` contains a Stata macro reference immediately followed by a path separator (`\` or `/`).
fn has_macro_path_sep(raw: &[u8]) -> bool {
    let mut i = 0usize;
    while i < raw.len() {
        if raw[i] == b'$' {
            if i + 2 < raw.len()
                && raw[i + 1] == b'{'
                && (raw[i + 2].is_ascii_alphabetic() || raw[i + 2] == b'_')
                && let Some(rel_end) = raw[i + 2..].iter().position(|&b| b == b'}')
            {
                let after = i + 2 + rel_end + 1;
                if after < raw.len() && matches!(raw[after], b'\\' | b'/') {
                    return true;
                }
            } else if i + 1 < raw.len() && (raw[i + 1].is_ascii_alphabetic() || raw[i + 1] == b'_')
            {
                let mut j = i + 2;
                while j < raw.len() && (raw[j].is_ascii_alphanumeric() || raw[j] == b'_') {
                    j += 1;
                }
                if j < raw.len() && matches!(raw[j], b'\\' | b'/') {
                    return true;
                }
            }
        } else if raw[i] == b'`'
            && i + 1 < raw.len()
            && (raw[i + 1].is_ascii_alphabetic() || raw[i + 1] == b'_')
            && let Some(rel_end) = raw[i + 1..].iter().position(|&b| b == b'\'')
        {
            let after = i + 1 + rel_end + 1;
            if after < raw.len() && matches!(raw[after], b'\\' | b'/') {
                return true;
            }
        }
        i += 1;
    }
    false
}

fn opens_raw_end_block_crater(trimmed: &str) -> bool {
    let (_, core) = strip_stata_prefixes(trimmed);
    let first = core
        .split(|c: char| c.is_whitespace() || c == ',' || c == ';')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if first == "input" {
        return true;
    }
    // Single-line `mata: x = 1` / `python: x = 1` is NOT a multi-line raw block; only bare
    // `mata`, `mata:`, `python`, `python:` (optionally followed only by a comment) open a block.
    if matches!(first.as_str(), "mata" | "mata:" | "python" | "python:") {
        let rest = core[first.len()..].trim();
        return rest.is_empty() || rest.starts_with("//") || rest.starts_with("/*");
    }
    false
}

/// Normalize Windows backslash separators inside raw Stata path bytes to forward slashes,
/// preserving non-ASCII bytes verbatim and never rewriting LaTeX or regex patterns (`^\d+$`, `^$prefix\d+$`).
fn normalize_windows_path_separators_bytes(raw_inner: &[u8]) -> Option<Vec<u8>> {
    if !raw_inner.contains(&b'\\') {
        return None;
    }
    let text = decode_raw_path_text(raw_inner);
    // Always reject regex patterns (`^...`, `...$`) even if they interpolate a Stata macro like `^$prefix\d+$`.
    if text.starts_with('^') || text.ends_with('$') {
        return None;
    }
    let looks_like_latex = text.contains("\\\\")
        || text.contains("\\text")
        || text.contains("\\check")
        || text.contains("\\hline")
        || text.contains("\\begin")
        || text.contains("\\end")
        || text.contains("\\multicolumn")
        || text.contains("\\cline")
        || text.contains("\\sym");
    if looks_like_latex {
        return None;
    }
    let starts_with_drive = raw_inner.len() >= 3
        && raw_inner[0].is_ascii_alphabetic()
        && raw_inner[1] == b':'
        && raw_inner[2] == b'\\';
    let starts_with_rel = raw_inner.starts_with(b"..\\") || raw_inner.starts_with(b".\\");
    let macro_sep = has_macro_path_sep(raw_inner);
    let file_like = is_file_like_path(&text);
    if !macro_sep && !starts_with_drive && !starts_with_rel && !file_like {
        return None;
    }
    let mut out = Vec::with_capacity(raw_inner.len());
    let mut changed = false;
    for idx in 0..raw_inner.len() {
        let b = raw_inner[idx];
        if b == b'\\' {
            let next = raw_inner.get(idx + 1).copied();
            // Do not break explicit Stata macro/quote escapes `\$`, `\``, `\"`.
            if matches!(next, Some(b'$' | b'`' | b'"')) {
                out.push(b);
            } else {
                out.push(b'/');
                changed = true;
            }
        } else {
            out.push(b);
        }
    }
    changed.then_some(out)
}

fn is_valid_stata_ident(s: &str) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    (first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn is_known_output_dir_name(seg_lower: &str) -> bool {
    matches!(
        seg_lower,
        "output"
            | "outputs"
            | "out"
            | "table"
            | "tables"
            | "tab"
            | "figure"
            | "figures"
            | "fig"
            | "figs"
            | "graph"
            | "graphs"
            | "chart"
            | "charts"
            | "log"
            | "logs"
            | "temp"
            | "tmp"
            | "result"
            | "results"
            | "intermediate"
            | "derived"
    )
}

fn is_file_like_path(path_str: &str) -> bool {
    let cleaned = path_str.trim().trim_matches(|c| c == '"' || c == '\'');
    let base = cleaned.rsplit(['/', '\\']).next().unwrap_or("");
    let Some((_, ext)) = base.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "dta"
            | "csv"
            | "tsv"
            | "tab"
            | "txt"
            | "xlsx"
            | "xls"
            | "do"
            | "ado"
            | "mata"
            | "log"
            | "smcl"
            | "tex"
            | "pdf"
            | "png"
            | "eps"
            | "svg"
            | "gph"
            | "rtf"
            | "doc"
            | "docx"
            | "xml"
            | "out"
    )
}

fn is_output_file_ext(path_str: &str) -> bool {
    let cleaned = path_str.trim().trim_matches(|c| c == '"' || c == '\'');
    let base = cleaned.rsplit(['/', '\\']).next().unwrap_or("");
    let Some((_, ext)) = base.rsplit_once('.') else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "log"
            | "smcl"
            | "tex"
            | "pdf"
            | "png"
            | "eps"
            | "svg"
            | "gph"
            | "rtf"
            | "doc"
            | "docx"
            | "xml"
            | "out"
            | "csv"
            | "txt"
    )
}

fn is_output_or_work_dir_name(seg_lower: &str) -> bool {
    is_known_output_dir_name(seg_lower)
        || matches!(seg_lower, "work" | "working" | "build" | "scratch")
}

struct StageIndex {
    do_files: Vec<PathBuf>,
    dta_files: Vec<PathBuf>,
    unique_files: BTreeMap<String, PathBuf>,
    unique_two_seg_files: BTreeMap<String, PathBuf>,
    unique_subdirs: BTreeMap<String, PathBuf>,
    unique_two_seg_subdirs: BTreeMap<String, PathBuf>,
    has_any_subdir_in_project_root: bool,
    /// Lowercase basenames written/created by any `.do` script in the deposit (`save`, `export`,
    /// `outsheet`, `postfile`, etc.) — never redirected to a shipped input file during rebinding.
    written_basenames: BTreeSet<String>,
    /// Lowercase leading macro names (e.g. `temp`, `work`, `out`) used as the prefix of ANY write
    /// command operand across the deposit.
    written_macro_prefixes: BTreeSet<String>,
    /// Lowercase leading macro names under which a write command writes a DYNAMIC (macro-named)
    /// filename like `save "$scratch/`id'.dta"` — never rebound on reads regardless of macro name.
    dynamic_written_macro_prefixes: BTreeSet<String>,
    /// Lowercase macro names referenced as a concatenated suffix/fragment right after another
    /// macro, path separator, dot, or identifier (e.g. `"$root$raw/panel.dta"`,
    /// `"${root}${sub}/a.dta"`, `` "`root'`sub'a.dta" ``) — never rebound to an absolute path.
    concatenated_macro_names: BTreeSet<String>,
    /// Lowercase macro names explicitly dereferenced as a leading directory prefix (`$m/`, `$m\`,
    /// `${m}/`, `` `m'/ ``) or direct `cd`/`chdir`/`adopath` operand somewhere in the deposit.
    dir_prefix_macro_names: BTreeSet<String>,
    /// True if any `.do` script in the staged deposit contains a `cd`/`chdir` statement.
    deposit_has_cd: bool,
    /// Lowercased stems of all `.ado` files found in `stage_dir` (used under V3 to avoid
    /// short-circuiting a GUI command name if a deposit defines a custom `<cmd>.ado`).
    ado_basenames: BTreeSet<String>,
    /// Lowercased names of all `program [define] <name>` definitions across all `.do` files in
    /// the deposit (used under V3 to prevent cross-file collision with batch GUI no-ops).
    deposit_defined_programs_lower: BTreeSet<String>,
}

/// Compare two regular files for exact byte-for-byte equality in constant memory (bounded by
/// `MAX_SINGLE_ARCHIVE_MEMBER_BYTES`).
fn files_are_byte_identical(a: &Path, b: &Path) -> bool {
    use std::io::Read;

    let (Ok(ma), Ok(mb)) = (std::fs::metadata(a), std::fs::metadata(b)) else {
        return false;
    };
    if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() {
        return false;
    }
    if ma.len() > MAX_SINGLE_ARCHIVE_MEMBER_BYTES {
        return false;
    }
    let (Ok(mut fa), Ok(mut fb)) = (std::fs::File::open(a), std::fs::File::open(b)) else {
        return false;
    };
    let mut ba = [0u8; 64 * 1024];
    let mut bb = [0u8; 64 * 1024];
    loop {
        let Ok(na) = fa.read(&mut ba) else {
            return false;
        };
        if na == 0 {
            let mut probe = [0u8; 1];
            return matches!(fb.read(&mut probe), Ok(0));
        }
        if fb.read_exact(&mut bb[..na]).is_err() {
            return false;
        }
        if ba[..na] != bb[..na] {
            return false;
        }
    }
}

/// Return `true` if `path` lies inside an isolated `__zip_*` extraction directory under `stage_dir`.
fn is_under_zip_isolation_dir(path: &Path, stage_dir: &Path) -> bool {
    path.strip_prefix(stage_dir).is_ok_and(|rel| {
        rel.components().any(|c| {
            c.as_os_str()
                .to_str()
                .is_some_and(|s| s.starts_with("__zip_"))
        })
    })
}

/// Under `StageProfile::V3`, prefer primary paths outside `__zip_*` isolation folders so isolated
/// older/differing zip members never shadow or make ambiguous primary files that V2 uniquely
/// resolved (falling back to `__zip_*` paths only when no primary path exists), and resolve
/// byte-identical copies deterministically to the shallowest path. Under `StageProfile::V2`,
/// preserves strict `len == 1`.
fn resolve_unique_file_candidates(
    mut paths: Vec<PathBuf>,
    stage_dir: &Path,
    profile: StageProfile,
) -> Option<PathBuf> {
    if profile != StageProfile::V3 {
        return (paths.len() == 1).then(|| paths.remove(0));
    }
    if paths.is_empty() {
        return None;
    }
    let (primary, isolated): (Vec<PathBuf>, Vec<PathBuf>) = paths
        .into_iter()
        .partition(|p| !is_under_zip_isolation_dir(p, stage_dir));
    let mut chosen = if !primary.is_empty() {
        primary
    } else {
        isolated
    };
    if chosen.len() == 1 {
        return Some(chosen.remove(0));
    }
    chosen.sort_by(|a, b| {
        a.components()
            .count()
            .cmp(&b.components().count())
            .then_with(|| a.cmp(b))
    });
    let first = &chosen[0];
    if chosen[1..]
        .iter()
        .all(|p| files_are_byte_identical(first, p))
    {
        Some(chosen.remove(0))
    } else {
        None
    }
}

/// Under `StageProfile::V3`, prefer primary subdirectories outside `__zip_*` isolation folders so
/// isolated zip subtrees never break unique directory lookup (falling back to `__zip_*` only when
/// no primary directory exists). Under `StageProfile::V2`, preserves strict `len == 1`.
fn resolve_unique_dir_candidates(
    mut paths: Vec<PathBuf>,
    stage_dir: &Path,
    profile: StageProfile,
) -> Option<PathBuf> {
    if profile != StageProfile::V3 {
        return (paths.len() == 1).then(|| paths.remove(0));
    }
    let (mut primary, mut isolated): (Vec<PathBuf>, Vec<PathBuf>) = paths
        .into_iter()
        .partition(|p| !is_under_zip_isolation_dir(p, stage_dir));
    if !primary.is_empty() {
        (primary.len() == 1).then(|| primary.remove(0))
    } else {
        (isolated.len() == 1).then(|| isolated.remove(0))
    }
}

fn index_stage_contents_for_profile(
    stage_dir: &Path,
    project_root: &Path,
    profile: StageProfile,
) -> StageIndex {
    let mut do_files = Vec::new();
    let mut dta_files = Vec::new();
    let mut ado_basenames = BTreeSet::new();
    let mut basename_hits: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut two_seg_file_hits: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut subdir_hits: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut two_seg_subdir_hits: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let mut has_any_subdir_in_project_root = false;

    #[allow(clippy::too_many_arguments)]
    fn walk(
        stage_dir: &Path,
        project_root: &Path,
        cur: &Path,
        profile: StageProfile,
        do_files: &mut Vec<PathBuf>,
        dta_files: &mut Vec<PathBuf>,
        ado_basenames: &mut BTreeSet<String>,
        basename_hits: &mut BTreeMap<String, Vec<PathBuf>>,
        two_seg_file_hits: &mut BTreeMap<String, Vec<PathBuf>>,
        subdir_hits: &mut BTreeMap<String, Vec<PathBuf>>,
        two_seg_subdir_hits: &mut BTreeMap<String, Vec<PathBuf>>,
        has_any_subdir_in_project_root: &mut bool,
    ) {
        let Ok(rd) = std::fs::read_dir(cur) else {
            return;
        };
        let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
        entries.sort_by_key(|e| e.file_name());
        for entry in entries {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let ns = name.to_string_lossy();
            if ns == ".git"
                || ns == "__MACOSX"
                || ns == "manifest.json"
                || ns.starts_with("__crater_")
            {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                if p.starts_with(project_root) && p != project_root {
                    // Under V3, isolated `__zip_*` directories do not count as primary author
                    // subdirectories so flattened deposits still bind `cd "data"` to project_root.
                    if profile != StageProfile::V3 || !is_under_zip_isolation_dir(&p, stage_dir) {
                        *has_any_subdir_in_project_root = true;
                    }
                    let seg_low = ns.to_ascii_lowercase();
                    subdir_hits
                        .entry(seg_low.clone())
                        .or_default()
                        .push(p.clone());
                    if let Some(parent) = p.parent()
                        && parent != project_root
                        && parent.starts_with(project_root)
                        && let Some(parent_name) = parent.file_name().and_then(|s| s.to_str())
                    {
                        let key = format!("{}/{seg_low}", parent_name.to_ascii_lowercase());
                        two_seg_subdir_hits.entry(key).or_default().push(p.clone());
                    }
                }
                walk(
                    stage_dir,
                    project_root,
                    &p,
                    profile,
                    do_files,
                    dta_files,
                    ado_basenames,
                    basename_hits,
                    two_seg_file_hits,
                    subdir_hits,
                    two_seg_subdir_hits,
                    has_any_subdir_in_project_root,
                );
            } else if ft.is_file() {
                let low = ns.to_ascii_lowercase();
                if low.ends_with(".do") {
                    do_files.push(p.clone());
                } else if low.ends_with(".dta") {
                    dta_files.push(p.clone());
                } else if let Some(stem) = low.strip_suffix(".ado") {
                    ado_basenames.insert(stem.to_string());
                }
                if let Some(parent) = p.parent()
                    && let Some(parent_name) = parent.file_name().and_then(|s| s.to_str())
                    && parent != project_root
                    && parent.starts_with(project_root)
                {
                    let two_key = format!("{}/{low}", parent_name.to_ascii_lowercase());
                    two_seg_file_hits
                        .entry(two_key)
                        .or_default()
                        .push(p.clone());
                }
                basename_hits.entry(low).or_default().push(p);
            }
        }
    }

    walk(
        stage_dir,
        project_root,
        stage_dir,
        profile,
        &mut do_files,
        &mut dta_files,
        &mut ado_basenames,
        &mut basename_hits,
        &mut two_seg_file_hits,
        &mut subdir_hits,
        &mut two_seg_subdir_hits,
        &mut has_any_subdir_in_project_root,
    );
    do_files.sort();
    dta_files.sort();

    let unique_files = basename_hits
        .into_iter()
        .filter_map(|(k, v)| resolve_unique_file_candidates(v, stage_dir, profile).map(|p| (k, p)))
        .collect();
    let unique_two_seg_files = two_seg_file_hits
        .into_iter()
        .filter_map(|(k, v)| resolve_unique_file_candidates(v, stage_dir, profile).map(|p| (k, p)))
        .collect();
    let unique_subdirs = subdir_hits
        .into_iter()
        .filter_map(|(k, v)| resolve_unique_dir_candidates(v, stage_dir, profile).map(|p| (k, p)))
        .collect();
    let unique_two_seg_subdirs = two_seg_subdir_hits
        .into_iter()
        .filter_map(|(k, v)| resolve_unique_dir_candidates(v, stage_dir, profile).map(|p| (k, p)))
        .collect();
    let mut written_basenames = BTreeSet::new();
    let mut written_macro_prefixes = BTreeSet::new();
    let mut dynamic_written_macro_prefixes = BTreeSet::new();
    let mut concatenated_macro_names = BTreeSet::new();
    let mut dir_prefix_macro_names = BTreeSet::new();
    let mut deposit_has_cd = false;
    let mut deposit_defined_programs_lower = BTreeSet::new();
    for do_path in &do_files {
        if let Ok(bytes) = std::fs::read(do_path) {
            collect_written_basenames_and_prefixes_bytes(
                &bytes,
                &mut written_basenames,
                &mut written_macro_prefixes,
                &mut dynamic_written_macro_prefixes,
            );
            collect_macro_usage_flags_bytes(
                &bytes,
                &mut concatenated_macro_names,
                &mut dir_prefix_macro_names,
            );
            if profile == StageProfile::V3 {
                let view = ascii_index_view(&bytes);
                let mut blk = false;
                let mut masked_all = Vec::new();
                let mut line_meta: Vec<(String, String, bool, bool)> = Vec::new();
                for line in view.lines() {
                    let was_in_block = blk;
                    let masked = mask_block_comments_same_len(line, &mut blk);
                    let ends_in_block = blk;
                    if !deposit_has_cd {
                        for seg in split_top_level_semis(&masked) {
                            let trimmed = seg.trim();
                            if trimmed.is_empty()
                                || trimmed.starts_with('*')
                                || trimmed.starts_with("//")
                            {
                                continue;
                            }
                            let (_, core) = strip_stata_prefixes(trimmed);
                            let low = core.to_ascii_lowercase();
                            if low.starts_with("cd ") || low.starts_with("chdir ") {
                                deposit_has_cd = true;
                                break;
                            }
                            // Also detect single-line `if <cond> cd ...`, `if(<cond>) cd ...`, or `else cd ...`.
                            if (low.starts_with("if ")
                                || low.starts_with("if(")
                                || low.starts_with("else "))
                                && core.split_whitespace().skip(1).any(|tok| {
                                    let tl = tok.trim_end_matches(':').to_ascii_lowercase();
                                    tl == "cd" || tl == "chdir"
                                })
                            {
                                deposit_has_cd = true;
                                break;
                            }
                        }
                    }
                    line_meta.push((
                        line.trim().to_string(),
                        masked.clone(),
                        was_in_block,
                        ends_in_block,
                    ));
                    masked_all.push(masked);
                }
                let (_, tail_at_start) = compute_v3_line_start_flags(&line_meta);
                let mid_stmt_tail: Vec<bool> = line_meta
                    .iter()
                    .zip(&tail_at_start)
                    .map(|((_, m, was_blk, _), &st)| *was_blk && !m.trim().is_empty() && !st)
                    .collect();
                let (defs, _, _) = prescan_v3_programs(&masked_all, &mid_stmt_tail);
                deposit_defined_programs_lower.extend(defs);
            }
        }
    }
    StageIndex {
        do_files,
        dta_files,
        unique_files,
        unique_two_seg_files,
        unique_subdirs,
        unique_two_seg_subdirs,
        has_any_subdir_in_project_root,
        written_basenames,
        written_macro_prefixes,
        dynamic_written_macro_prefixes,
        concatenated_macro_names,
        dir_prefix_macro_names,
        deposit_has_cd,
        ado_basenames,
        deposit_defined_programs_lower,
    }
}

/// Convert raw script bytes into an equal-byte-length ASCII view by mapping any non-ASCII byte
/// (`>= 0x80`) to `0x1F`. Every ASCII byte index `(start..end)` found in this view is guaranteed
/// to be the exact byte index in `raw`, preserving Latin-1 / Windows-1252 / UTF-8 bytes verbatim.
fn ascii_index_view(raw: &[u8]) -> String {
    let mut s = String::with_capacity(raw.len());
    for &b in raw {
        if b < 0x80 {
            s.push(b as char);
        } else {
            s.push('\x1f');
        }
    }
    s
}

/// Format a target path deterministically relative to `stage_dir` (`<stage>` or `<stage>/...`)
/// so provenance never embeds ephemeral `/tmp/.tmpXXXXXX` paths and can be compared across runs.
fn relativize_stage_path(target: &Path, stage_dir: &Path) -> String {
    if target == stage_dir {
        "<stage>".to_string()
    } else if let Ok(rel) = target.strip_prefix(stage_dir) {
        format!("<stage>/{}", rel.display())
    } else {
        target.display().to_string()
    }
}

/// Parse `#delimit ;` / `#delimit cr` and all standard Stata abbreviations (`#d`, `#de`, `#del`,
/// `#deli`, `#delim`, `#delimi`, `#delimit`) with or without whitespace before `;`.
fn parse_delimit_directive_crater(trimmed: &str) -> Option<bool> {
    let low = trimmed.to_ascii_lowercase();
    let after_hash = low.strip_prefix('#')?;
    let kw_end = after_hash
        .find(|c: char| !c.is_ascii_alphabetic())
        .unwrap_or(after_hash.len());
    let kw = &after_hash[..kw_end];
    if kw.is_empty() || !"delimit".starts_with(kw) {
        return None;
    }
    let rest = &after_hash[kw_end..];
    if !rest.is_empty() && !rest.starts_with(char::is_whitespace) && !rest.starts_with(';') {
        return None;
    }
    let arg = rest.trim();
    if arg.starts_with(';') {
        Some(true)
    } else if arg.starts_with("cr") {
        Some(false)
    } else {
        None
    }
}

/// Find the first top-level `;` outside quotes and compound quotes in an ASCII view line.
fn find_top_level_semi(line: &str) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut in_dq = false;
    let mut compound_depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if !in_dq && bytes[i] == b'`' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
            compound_depth += 1;
            i += 2;
            continue;
        }
        if compound_depth > 0 && bytes[i] == b'"' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
            compound_depth -= 1;
            i += 2;
            continue;
        }
        if compound_depth == 0 && bytes[i] == b'"' {
            in_dq = !in_dq;
            i += 1;
            continue;
        }
        if !in_dq && compound_depth == 0 && bytes[i] == b';' {
            return Some(i);
        }
        i += 1;
    }
    None
}

/// Strip outer plain `"..."` or compound `` `"..."' `` quotes from a Stata token.
fn strip_stata_token_quotes(tok: &str) -> &str {
    if let Some(inner) = tok.strip_prefix("`\"").and_then(|s| s.strip_suffix("\"'")) {
        inner
    } else if let Some(inner) = tok.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
        inner
    } else {
        tok
    }
}

/// Replace `/* ... */` block comments outside quotes with ASCII spaces of the exact same byte
/// length so byte offsets stay 1-to-1 with the original line.
fn mask_block_comments_same_len(s: &str, in_block: &mut bool) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0usize;
    let mut in_dq = false;
    let mut comp = 0usize;
    while i < bytes.len() {
        if *in_block {
            if bytes[i] == b'*' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
                *in_block = false;
                out.extend_from_slice(b"  ");
                i += 2;
                continue;
            }
            if bytes[i] == b'\n' || bytes[i] == b'\r' {
                out.push(bytes[i]);
            } else {
                out.push(b' ');
            }
            i += 1;
            continue;
        }
        if !in_dq && bytes[i] == b'`' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
            comp += 1;
            out.extend_from_slice(b"`\"");
            i += 2;
            continue;
        }
        if comp > 0 && bytes[i] == b'"' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
            comp -= 1;
            out.extend_from_slice(b"\"'");
            i += 2;
            continue;
        }
        if comp == 0 && bytes[i] == b'"' {
            in_dq = !in_dq;
            out.push(b'"');
            i += 1;
            continue;
        }
        if !in_dq && comp == 0 && bytes[i] == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'*' {
            *in_block = true;
            out.extend_from_slice(b"  ");
            i += 2;
            continue;
        }
        if bytes[i] == b'\n' {
            in_dq = false;
            comp = 0;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_string())
}

/// Strip trailing inline `//` comment (outside quotes) from a single statement.
fn strip_inline_slash_comment(s: &str) -> &str {
    let bytes = s.as_bytes();
    let mut in_dq = false;
    let mut comp = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if !in_dq && bytes[i] == b'`' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
            comp += 1;
            i += 2;
            continue;
        }
        if comp > 0 && bytes[i] == b'"' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
            comp -= 1;
            i += 2;
            continue;
        }
        if comp == 0 && bytes[i] == b'"' {
            in_dq = !in_dq;
            i += 1;
            continue;
        }
        if !in_dq
            && comp == 0
            && bytes[i] == b'/'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'/'
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
        {
            return &s[..i];
        }
        i += 1;
    }
    s
}

/// Find the byte span `(tok_start, tok_end, is_quoted)` of the primary file-path operand of a
/// Stata input/output command, strictly BEFORE any option `,` or trailing `//` comment.
/// Uses command-specific, quote-aware tokenization (supporting `"..."`, `` `"..."' ``, inline
/// `/* ... */` comments, and embedded quotes such as `if s=="A using latest.dta"`).
fn extract_cmd_path_operand_span(stmt: &str, canonical: &str) -> Option<(usize, usize, bool)> {
    let mut in_blk = false;
    let masked = mask_block_comments_same_len(stmt, &mut in_blk);
    let bytes = masked.as_bytes();
    let lead_ws = masked.len() - masked.trim_start().len();
    let (prefix, core) = strip_stata_prefixes(&masked[lead_ws..]);
    let verb_start = lead_ws + prefix.len();
    let verb_end = verb_start
        + core
            .find(|c: char| c.is_whitespace() || c == ',' || c == '"' || c == '`')
            .unwrap_or(core.len());
    let i = verb_end;

    // Locate the top-level option comma or `//` comment (outside quotes).
    let mut main_end = bytes.len();
    {
        let mut in_dq = false;
        let mut comp = 0usize;
        let mut j = i;
        while j < bytes.len() {
            if !in_dq && bytes[j] == b'`' && j + 1 < bytes.len() && bytes[j + 1] == b'"' {
                comp += 1;
                j += 2;
                continue;
            }
            if comp > 0 && bytes[j] == b'"' && j + 1 < bytes.len() && bytes[j + 1] == b'\'' {
                comp -= 1;
                j += 2;
                continue;
            }
            if comp == 0 && bytes[j] == b'"' {
                in_dq = !in_dq;
                j += 1;
                continue;
            }
            if !in_dq && comp == 0 && bytes[j] == b',' {
                main_end = j;
                break;
            }
            if !in_dq
                && comp == 0
                && j + 1 < bytes.len()
                && bytes[j] == b'/'
                && bytes[j + 1] == b'/'
                && (j == 0 || bytes[j - 1].is_ascii_whitespace())
            {
                main_end = j;
                break;
            }
            j += 1;
        }
    }

    // Quote-aware token reader supporting `"..."`, `` `"..."' ``, and unquoted tokens that may
    // contain embedded quoted substrings (like `s=="A using latest.dta"`).
    let read_token_at = |mut pos: usize, limit: usize| -> Option<(usize, usize, bool)> {
        while pos < limit && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        if pos >= limit {
            return None;
        }
        if bytes[pos] == b'`' && pos + 1 < limit && bytes[pos + 1] == b'"' {
            let start = pos;
            let mut depth = 1usize;
            pos += 2;
            while pos < limit && depth > 0 {
                if bytes[pos] == b'`' && pos + 1 < limit && bytes[pos + 1] == b'"' {
                    depth += 1;
                    pos += 2;
                } else if bytes[pos] == b'"' && pos + 1 < limit && bytes[pos + 1] == b'\'' {
                    depth -= 1;
                    pos += 2;
                } else {
                    pos += 1;
                }
            }
            return (depth == 0).then_some((start, pos, true));
        }
        if bytes[pos] == b'"' {
            let end_rel = masked[pos + 1..limit].find('"')?;
            return Some((pos, pos + 1 + end_rel + 1, true));
        }
        let start = pos;
        let mut in_dq = false;
        let mut comp = 0usize;
        while pos < limit {
            if !in_dq && bytes[pos] == b'`' && pos + 1 < limit && bytes[pos + 1] == b'"' {
                comp += 1;
                pos += 2;
                continue;
            }
            if comp > 0 && bytes[pos] == b'"' && pos + 1 < limit && bytes[pos + 1] == b'\'' {
                comp -= 1;
                pos += 2;
                continue;
            }
            if comp == 0 && bytes[pos] == b'"' {
                in_dq = !in_dq;
                pos += 1;
                continue;
            }
            if !in_dq && comp == 0 && bytes[pos].is_ascii_whitespace() {
                break;
            }
            pos += 1;
        }
        Some((start, pos, false))
    };

    // Scan tokens in `i..main_end` for an unquoted top-level `using` keyword and return the
    // immediately following token span.
    let find_using_operand = || -> Option<(usize, usize, bool)> {
        let mut pos = i;
        while let Some((ts, te, quoted)) = read_token_at(pos, main_end) {
            if !quoted && masked[ts..te].eq_ignore_ascii_case("using") {
                return read_token_at(te, main_end);
            }
            pos = te;
        }
        None
    };

    let requires_using = matches!(
        canonical,
        "merge"
            | "append"
            | "joinby"
            | "insheet"
            | "infile"
            | "infix"
            | "esttab"
            | "estout"
            | "outreg2"
            | "outreg"
            | "log"
            | "file"
            | "tabout"
            | "texsave"
            | "asdoc"
            | "outsheet"
            | "postfile"
    );
    if requires_using {
        return find_using_operand();
    }

    // ONLY commands whose Stata syntax accepts an optional `using` keyword (`use`, `use13`,
    // `import`, `export`) may match `using`; NEVER `do`/`include`/`run` (where `using` is a child
    // script positional argument) or `save`/`saveold`/`graph`/`putexcel`.
    if matches!(canonical, "use" | "use13" | "import" | "export")
        && let Some(u_span) = find_using_operand()
    {
        return Some(u_span);
    }

    // Skip known subcommand words (`import delimited`, `import excel`, `export delimited`,
    // `export excel`, `graph export`, `putexcel set`, `putdocx save`, `putpdf save`).
    let mut pos = i;
    if matches!(
        canonical,
        "import" | "export" | "graph" | "putexcel" | "putdocx" | "putpdf"
    ) {
        let (s1, e1, q1) = read_token_at(pos, main_end)?;
        if q1 {
            return None;
        }
        let sub = masked[s1..e1].to_ascii_lowercase();
        let valid_sub = match canonical {
            "import" | "export" => matches!(
                sub.as_str(),
                "delimited" | "excel" | "sasxport5" | "sasxport8" | "spss" | "dbase"
            ),
            "graph" => sub == "export" || sub == "save",
            "putexcel" => sub == "set",
            "putdocx" | "putpdf" => sub == "save",
            _ => false,
        };
        if !valid_sub {
            return None;
        }
        pos = e1;
    }

    // Read the first positional token after the verb/subcommand; ensure it is NOT `if` or `in`.
    let (ts, te, quoted) = read_token_at(pos, main_end)?;
    if !quoted {
        let low = masked[ts..te].to_ascii_lowercase();
        if matches!(low.as_str(), "if" | "in") {
            return None;
        }
    }
    Some((ts, te, quoted))
}

/// Split a line/statement into top-level `;`-separated segments (never splitting inside quotes).
fn split_top_level_semis(s: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut rest = s;
    while let Some(pos) = find_top_level_semi(rest) {
        parts.push(&rest[..pos]);
        rest = &rest[pos + 1..];
    }
    parts.push(rest);
    parts
}

/// Strip an unquoted `///` continuation marker at the end of a line, returning `(code_before, is_cont)`.
fn split_crater_continuation(line: &str) -> (&str, bool) {
    let bytes = line.as_bytes();
    let mut in_dq = false;
    let mut compound_depth = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if !in_dq && bytes[i] == b'`' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
            compound_depth += 1;
            i += 2;
            continue;
        }
        if compound_depth > 0 && bytes[i] == b'"' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
            compound_depth -= 1;
            i += 2;
            continue;
        }
        if compound_depth == 0 && bytes[i] == b'"' {
            in_dq = !in_dq;
            i += 1;
            continue;
        }
        if !in_dq
            && compound_depth == 0
            && bytes[i] == b'/'
            && i + 1 < bytes.len()
            && bytes[i + 1] == b'/'
            && (i == 0 || bytes[i - 1].is_ascii_whitespace())
        {
            if i + 2 < bytes.len() && bytes[i + 2] == b'/' {
                return (&line[..i], true);
            }
            // Regular `//` end-of-line comment swallows any trailing `///` on the same line.
            return (line, false);
        }
        i += 1;
    }
    (line, false)
}

/// Extract the destination (second) file operand of `copy <src> <dst> [, opts]`.
fn extract_copy_dest_operand_span(stmt: &str) -> Option<(usize, usize, bool)> {
    let bytes = stmt.as_bytes();
    let mut pos = 0usize;
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let (prefix, core) = strip_stata_prefixes(&stmt[pos..]);
    pos += prefix.len();
    let kw_end = core
        .find(|c: char| c.is_whitespace() || c == ',' || c == '"')
        .unwrap_or(core.len());
    if !core[..kw_end].eq_ignore_ascii_case("copy") {
        return None;
    }
    pos += kw_end;
    let mut main_end = bytes.len();
    let mut in_dq = false;
    for (j, &b) in bytes.iter().enumerate().skip(pos) {
        if b == b'"' {
            in_dq = !in_dq;
        } else if !in_dq && b == b',' {
            main_end = j;
            break;
        }
    }
    let read_tok = |mut p: usize| -> Option<(usize, usize, bool)> {
        while p < main_end && bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        if p >= main_end {
            return None;
        }
        if bytes[p] == b'`' && p + 1 < main_end && bytes[p + 1] == b'"' {
            let start = p;
            let mut depth = 1usize;
            p += 2;
            while p < main_end && depth > 0 {
                if bytes[p] == b'`' && p + 1 < main_end && bytes[p + 1] == b'"' {
                    depth += 1;
                    p += 2;
                } else if bytes[p] == b'"' && p + 1 < main_end && bytes[p + 1] == b'\'' {
                    depth -= 1;
                    p += 2;
                } else {
                    p += 1;
                }
            }
            return (depth == 0).then_some((start, p, true));
        }
        if bytes[p] == b'"' {
            let end_rel = stmt[p + 1..main_end].find('"')?;
            return Some((p, p + 1 + end_rel + 1, true));
        }
        let s = p;
        while p < main_end && !bytes[p].is_ascii_whitespace() {
            p += 1;
        }
        Some((s, p, false))
    };
    let (_, src_end, _) = read_tok(pos)?;
    read_tok(src_end)
}

/// Collect basenames written by any `.do` script in the deposit (`save`, `saveold`, `copy`,
/// `export`, `outsheet`, `postfile`, `esttab using`, `outreg2 using`, `log using`, `file open`,
/// `graph export`, `putexcel set`) — stripping `/* ... */` comments, joining `///` line
/// continuations and multiline `#delimit ;` statements, handling compound quotes `` `"..."' `` and
/// macro-prefixed filenames, and skipping raw blocks.
fn extract_leading_macro_name(inner: &str) -> Option<String> {
    let trimmed = inner.trim();
    if let Some(rest) = trimmed.strip_prefix("${") {
        let name = rest.split('}').next()?;
        let low = name.trim().to_ascii_lowercase();
        return (!low.is_empty() && is_valid_stata_ident(&low)).then_some(low);
    }
    if let Some(rest) = trimmed.strip_prefix('$') {
        let end = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let low = rest[..end].to_ascii_lowercase();
        return (!low.is_empty() && is_valid_stata_ident(&low)).then_some(low);
    }
    if let Some(rest) = trimmed.strip_prefix('`') {
        let name = rest.split('\'').next()?;
        let low = name.trim().to_ascii_lowercase();
        return (!low.is_empty() && is_valid_stata_ident(&low)).then_some(low);
    }
    None
}

fn collect_written_basenames_bytes(raw_bytes: &[u8], out: &mut BTreeSet<String>) {
    let mut ignored_prefixes = BTreeSet::new();
    let mut ignored_dyn = BTreeSet::new();
    collect_written_basenames_and_prefixes_bytes(
        raw_bytes,
        out,
        &mut ignored_prefixes,
        &mut ignored_dyn,
    );
}

fn collect_written_basenames_and_prefixes_bytes(
    raw_bytes: &[u8],
    out: &mut BTreeSet<String>,
    written_macro_prefixes: &mut BTreeSet<String>,
    dynamic_written_macro_prefixes: &mut BTreeSet<String>,
) {
    let text = decode_raw_path_text(raw_bytes);
    let mut in_block_comment = false;
    let mut in_raw_block = false;
    let mut semicolon_mode = false;
    let mut statements: Vec<String> = Vec::new();
    let mut cur = String::new();
    let mut continuing = false;

    for raw_line in text.lines() {
        let trimmed_raw = raw_line.trim();
        if in_raw_block {
            if trimmed_raw.eq_ignore_ascii_case("end") {
                in_raw_block = false;
            }
            continue;
        }
        let cleaned = mask_block_comments_same_len(raw_line, &mut in_block_comment);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !continuing
            && cur.trim().is_empty()
            && let Some(new_mode) = parse_delimit_directive_crater(trimmed)
        {
            semicolon_mode = new_mode;
            continue;
        }
        if semicolon_mode {
            if cur.trim().is_empty() && trimmed.starts_with("//") {
                continue;
            }
            let effective = if cur.trim().is_empty() && trimmed.starts_with('*') {
                if let Some(sp) = find_top_level_semi(&cleaned) {
                    &cleaned[sp + 1..]
                } else {
                    continue;
                }
            } else {
                &cleaned
            };
            let code_part = strip_inline_slash_comment(effective).trim();
            if !code_part.is_empty() {
                if !cur.is_empty() {
                    cur.push(' ');
                }
                cur.push_str(code_part);
            }
            while let Some(sp) = find_top_level_semi(&cur) {
                let st = cur[..sp].trim().to_string();
                let rest = cur[sp + 1..].trim_start().to_string();
                cur = rest;
                if !st.is_empty() {
                    if opens_raw_end_block_crater(&st) {
                        in_raw_block = true;
                        cur.clear();
                        break;
                    }
                    statements.push(st);
                }
            }
            continue;
        }
        if !continuing && (trimmed.starts_with('*') || trimmed.starts_with("//")) {
            continue;
        }
        if !continuing && opens_raw_end_block_crater(trimmed) {
            in_raw_block = true;
            continue;
        }
        let (code_before_cont, is_cont) = split_crater_continuation(&cleaned);
        let code_part = strip_inline_slash_comment(code_before_cont).trim();
        if is_cont {
            if !cur.is_empty() && !code_part.is_empty() {
                cur.push(' ');
            }
            cur.push_str(code_part);
            continuing = true;
        } else {
            if !cur.is_empty() {
                if !code_part.is_empty() {
                    cur.push(' ');
                    cur.push_str(code_part);
                }
                statements.push(std::mem::take(&mut cur));
            } else if !code_part.is_empty() {
                statements.push(code_part.to_string());
            }
            continuing = false;
        }
    }
    if !cur.trim().is_empty() {
        statements.push(cur);
    }

    let mut record_written_tok = |tok: &str, default_ext: Option<&str>| {
        let stripped = strip_stata_token_quotes(tok.trim()).trim();
        let tail = stripped.rsplit(['/', '\\']).next().unwrap_or("").trim();
        if let Some(m) = extract_leading_macro_name(stripped) {
            written_macro_prefixes.insert(m.clone());
            if has_stata_macro_ref(tail) {
                dynamic_written_macro_prefixes.insert(m);
            }
        }
        let candidate = if has_stata_macro_ref(tail) {
            // Also handle direct macro-concatenated basenames like `${out}latest.dta` or `` `dir'latest.dta ``.
            let after_macro = tail
                .rsplit(['}', '\''])
                .next()
                .unwrap_or("")
                .trim_start_matches(['/', '\\']);
            if !after_macro.is_empty()
                && !has_stata_macro_ref(after_macro)
                && (after_macro.contains('.') || default_ext.is_some())
            {
                after_macro
            } else {
                ""
            }
        } else {
            tail
        };
        let base = candidate.to_ascii_lowercase();
        if !base.is_empty() && !has_stata_macro_ref(&base) {
            out.insert(base.clone());
            if let Some(ext) = default_ext
                && !base.ends_with(ext)
            {
                out.insert(format!("{base}{ext}"));
            }
        }
    };

    for s in &statements {
        let s = s.trim();
        if s.is_empty() {
            continue;
        }
        let (_, core) = strip_stata_prefixes(s);
        let first = core
            .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let canonical = super::census::canonicalize_command(&first);
        let (default_ext, span) = if canonical == "copy" {
            (None, extract_copy_dest_operand_span(s))
        } else {
            let ext = match canonical.as_str() {
                "save" | "saveold" | "postfile" => Some(".dta"),
                "export" | "outsheet" | "esttab" | "estout" | "outreg2" | "outreg" | "graph"
                | "log" | "file" | "putexcel" | "putdocx" | "putpdf" | "asdoc" | "tabout"
                | "texsave" => None,
                _ => continue,
            };
            (ext, extract_cmd_path_operand_span(s, &canonical))
        };
        if let Some((ts, te, _)) = span {
            record_written_tok(&s[ts..te], default_ext);
        }
    }
}

/// Strip leading inline `/* ... */` comments and Stata command modifiers (`quietly[:]`,
/// `capture[:]`, `noisily[:]` and their standard abbreviations), returning `(prefix_preserved, remainder)`.
fn strip_stata_prefixes(trimmed: &str) -> (&str, &str) {
    let mut rest = trimmed;
    loop {
        rest = rest.trim_start();
        if let Some(after_open) = rest.strip_prefix("/*")
            && let Some(close_rel) = after_open.find("*/")
        {
            rest = after_open[close_rel + 2..].trim_start();
            continue;
        }
        let word_end = rest
            .find(|c: char| c.is_whitespace() || c == ':')
            .unwrap_or(rest.len());
        let first = &rest[..word_end];
        let fl = first.to_ascii_lowercase();
        let is_prefix = matches!(
            fl.as_str(),
            "qui"
                | "quie"
                | "quiet"
                | "quietl"
                | "quietly"
                | "cap"
                | "capt"
                | "captu"
                | "captur"
                | "capture"
                | "noi"
                | "nois"
                | "noisi"
                | "noisil"
                | "noisily"
        );
        if is_prefix && word_end < rest.len() {
            let mut next = &rest[word_end..];
            if let Some(after_colon) = next.strip_prefix(':') {
                next = after_colon;
            }
            let next = next.trim_start();
            if !next.is_empty() {
                rest = next;
                continue;
            }
        }
        let prefix_len = trimmed.len().saturating_sub(rest.len());
        return (&trimmed[..prefix_len], rest);
    }
}

/// Whether a Stata macro name unambiguously designates a directory/path/root macro so placeholder
/// root-path binding (`global root "..."`) never touches ambiguous or non-path macros like
/// `local code "..."`, `local direct "..."`, `local note "..."`, or `local source "..."`.
fn is_path_macro_name(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    if matches!(
        low.as_str(),
        "wd" | "cd"
            | "pwd"
            | "cwd"
            | "dir"
            | "root"
            | "path"
            | "folder"
            | "workdir"
            | "rootdir"
            | "maindir"
            | "basedir"
            | "datadir"
            | "codedir"
            | "filedir"
            | "outdir"
            | "homedir"
            | "projdir"
            | "repdir"
            | "mypath"
            | "mydir"
            | "myfolder"
            | "yourpath"
            | "yourdir"
            | "dropbox"
            | "onedrive"
            | "gdrive"
    ) {
        return true;
    }
    low.ends_with("_dir")
        || low.ends_with("_path")
        || low.ends_with("_root")
        || low.ends_with("_folder")
        || low.starts_with("dir_")
        || low.starts_with("path_")
        || low.starts_with("root_")
        || low.starts_with("folder_")
}

/// Whether `raw` is a clear author template placeholder for a project/data root directory
/// (e.g., `"..."`, `"ENTER PHYSICAL FOLDER HERE"`, `"PATH TO FOLDER CONTAINING DTA FILE"`,
/// `"file_directory\\Chapter 3"`, `"/__/Replication_Package"`, `"My path"`), strictly excluding
/// ordinary metadata/prose strings like `"[Your name]"` or `"Your path to graduation"`.
fn is_placeholder_root_path(raw: &str) -> bool {
    let cleaned = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if cleaned.is_empty()
        || cleaned.len() > 100
        || has_stata_macro_ref(cleaned)
        || cleaned.contains('?')
        || cleaned.contains('!')
        || cleaned.contains(". ")
    {
        return false;
    }
    let low = cleaned.to_ascii_lowercase();
    if matches!(
        low.as_str(),
        "..."
            | "my path"
            | "your path"
            | "your_path"
            | "insert path"
            | "insert path here"
            | "path here"
            | "folder here"
            | "file_directory"
            | "your directory"
            | "your_directory"
            | "working directory"
    ) {
        return true;
    }
    if low.starts_with("file_directory/")
        || low.starts_with("file_directory\\")
        || low.starts_with("/__/")
    {
        return true;
    }
    let has_dir_word = low.contains("folder") || low.contains("directory") || low.contains("path");
    if low.starts_with("path to ")
        && (low.contains("folder")
            || low.contains("directory")
            || low.contains("data")
            || low.contains("file")
            || low.contains("replication")
            || low.contains("project"))
    {
        return true;
    }
    let has_cue = low.contains("enter ")
        || low.contains("insert ")
        || low.contains(" here")
        || low.contains("where data")
        || low.contains("where the data")
        || low.contains("containing ");
    has_dir_word && has_cue
}

/// Strictly require an explicit `http://` or `https://` Boston College RePEc SSC URL
/// (never matching a local directory path whose name happens to contain `fmwww.bc.edu/...`).
fn is_ssc_repec_url(raw: &str) -> bool {
    let low = strip_stata_token_quotes(raw.trim())
        .trim()
        .to_ascii_lowercase();
    let after_scheme = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"));
    let Some(rest) = after_scheme else {
        return false;
    };
    let (host, path) = match rest.split_once('/') {
        Some((h, p)) => (h, p),
        None => return false,
    };
    let host_no_port = host.split(':').next().unwrap_or(host);
    if host_no_port == "fmwww.bc.edu" {
        path == "repec/bocode" || path.starts_with("repec/bocode/")
    } else if host_no_port == "repec.org" || host_no_port == "www.repec.org" {
        path == "bocode" || path.starts_with("bocode/")
    } else {
        false
    }
}

/// Verified canonical upstream GitHub repositories for well-known SSC / native-companion packages
/// (supplementing [`GITHUB_PURE_SOURCE_PINS`]). Arbitrary forks or non-matching commit SHAs are
/// NEVER short-circuited to avoid silently substituting a different implementation.
const CANONICAL_GITHUB_UPSTREAM_REPOS: &[(&str, &str)] = &[
    ("reghdfe", "sergiocorreia/reghdfe"),
    ("ppmlhdfe", "sergiocorreia/ppmlhdfe"),
    ("ivreghdfe", "sergiocorreia/ivreghdfe"),
    ("gtools", "mcaceresb/stata-gtools"),
    ("estout", "benjann/estout"),
    ("coefplot", "benjann/coefplot"),
    ("grstyle", "benjann/grstyle"),
    ("heatplot", "benjann/heatplot"),
    ("rdrobust", "rdpackages/rdrobust"),
    ("rdrobust", "nppackages/rdrobust"),
    ("rddensity", "rdpackages/rddensity"),
    ("rddensity", "nppackages/rddensity"),
    ("rdlocrand", "rdpackages/rdlocrand"),
    ("rdlocrand", "nppackages/rdlocrand"),
    ("rdmulti", "rdpackages/rdmulti"),
    ("rdmulti", "nppackages/rdmulti"),
    ("rdpower", "rdpackages/rdpower"),
    ("rdpower", "nppackages/rdpower"),
    ("binsreg", "nppackages/binsreg"),
    ("binscatter", "michaelstepner/binscatter"),
    ("maptile", "michaelstepner/maptile"),
    ("binscatter2", "mdroste/stata-binscatter2"),
    ("did2s", "kylebutts/did2s"),
    ("synth_runner", "bquistorff/synth_runner"),
    ("schemepack", "asjadnaqvi/stata-schemepack"),
    ("bimap", "asjadnaqvi/stata-bimap"),
    ("joyplot", "asjadnaqvi/stata-joyplot"),
    ("sankey", "asjadnaqvi/stata-sankey"),
    ("alluvial", "asjadnaqvi/stata-alluvial"),
    ("treemap", "asjadnaqvi/stata-treemap"),
];

/// Additional canonical upstream GitHub repositories recognized ONLY under [`StageProfile::V3`]
/// when short-circuiting offline `net install <pkg>, from(...)` for ALREADY-staged packages.
const CANONICAL_GITHUB_UPSTREAM_REPOS_V3: &[(&str, &str)] = &[
    ("ietoolkit", "worldbank/ietoolkit"),
    ("cleanplots", "tdmize/cleanplots"),
    ("estout", "benjann/estout"),
    ("coefplot", "benjann/coefplot"),
    ("texdoc", "benjann/texdoc"),
    ("plausexog", "damiancclarke/plausexog"),
    ("did_imputation", "borusyak/did_imputation"),
    ("csdid", "friosavila/csdid_drdid"),
    ("eventstudyinteract", "lsun20/eventstudyinteract"),
    ("rdmulti", "nppackages/rdmulti"),
    ("rdlocrand", "nppackages/rdlocrand"),
    ("rdrobust", "nppackages/rdrobust"),
    ("gtools", "mcaceresb/stata-gtools"),
    ("reghdfe", "sergiocorreia/reghdfe"),
    ("ftools", "sergiocorreia/ftools"),
    ("ivreghdfe", "sergiocorreia/ivreghdfe"),
    ("ppmlhdfe", "sergiocorreia/ppmlhdfe"),
    ("boottest", "droodman/boottest"),
];

/// Map a verified-URL remote `.pkg` stem to its canonical staged package name under V3
/// (e.g. `gr0002_3` -> `lean`, `gr0059` -> `coefplot`, `st0455` -> `pvar`, `spost13_ado` -> `spost13`).
/// Strictly called ONLY for `net install` AFTER URL verification (never for `ssc install`).
fn resolve_v3_staged_net_pkg_name(pkg: &str, staged_ssc: &BTreeSet<String>) -> Option<String> {
    if staged_ssc.contains(pkg) {
        return Some(pkg.to_string());
    }
    if let Some(extra) = super::ssc_stage::lookup_extra_pure_source_package_by_stem(pkg)
        && staged_ssc.contains(extra.package)
    {
        return Some(extra.package.to_string());
    }
    if pkg.eq_ignore_ascii_case("gr0059") && staged_ssc.contains("coefplot") {
        return Some("coefplot".to_string());
    }
    None
}

/// Resolve whether an install target `(pkg, is_net)` is already staged in `staged_ssc`.
/// For `ssc install`, ALWAYS requires exact membership in `staged_ssc` so invalid SSC names are
/// never masked; for `net install` under V3, also resolves verified remote `.pkg` stems.
fn resolve_staged_install_pkg(
    pkg: &str,
    is_net: bool,
    staged_ssc: &BTreeSet<String>,
    profile: StageProfile,
) -> Option<String> {
    if profile == StageProfile::V3 && is_net {
        resolve_v3_staged_net_pkg_name(pkg, staged_ssc)
    } else {
        staged_ssc.contains(pkg).then(|| pkg.to_string())
    }
}

fn is_git_commit_sha_segment(seg: &str) -> bool {
    seg.len() == 40 && seg.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_canonical_github_pkg_url_for_profile(raw: &str, pkg: &str, profile: StageProfile) -> bool {
    let low = strip_stata_token_quotes(raw.trim())
        .trim()
        .to_ascii_lowercase();
    let after_scheme = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"));
    let Some(rest) = after_scheme else {
        return false;
    };
    let Some((host, path)) = rest.split_once('/') else {
        return false;
    };
    let host_no_port = host.split(':').next().unwrap_or(host);
    if !matches!(
        host_no_port,
        "raw.githubusercontent.com" | "github.com" | "www.github.com"
    ) {
        return false;
    }
    let segs: Vec<&str> = path
        .split('?')
        .next()
        .unwrap_or(path)
        .split('#')
        .next()
        .unwrap_or(path)
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if segs.len() < 2 {
        return false;
    }
    let owner_repo = format!("{}/{}", segs[0], segs[1]);
    let trailing = &segs[2..];
    let commit_sha = trailing
        .iter()
        .copied()
        .find(|s| is_git_commit_sha_segment(s));

    if let Some(pin) = GITHUB_PURE_SOURCE_PINS.iter().find(|pin| {
        pin.package.eq_ignore_ascii_case(pkg) && pin.repo.eq_ignore_ascii_case(&owner_repo)
    }) {
        return commit_sha.is_none_or(|sha| sha.eq_ignore_ascii_case(pin.full_sha));
    }
    if commit_sha.is_some() {
        return false;
    }
    if CANONICAL_GITHUB_UPSTREAM_REPOS
        .iter()
        .any(|(p, repo)| p.eq_ignore_ascii_case(pkg) && repo.eq_ignore_ascii_case(&owner_repo))
    {
        return true;
    }
    profile == StageProfile::V3
        && CANONICAL_GITHUB_UPSTREAM_REPOS_V3
            .iter()
            .any(|(p, repo)| p.eq_ignore_ascii_case(pkg) && repo.eq_ignore_ascii_case(&owner_repo))
}

/// Normalize an HTTP(S) URL to `host/path` (lowercase, trimmed trailing `/`) for verified exact
/// directory matching against [`super::ssc_stage::EXTRA_PURE_SOURCE_PACKAGES`].
fn normalize_http_url_host_path(raw: &str) -> Option<String> {
    let low = strip_stata_token_quotes(raw.trim())
        .trim()
        .to_ascii_lowercase();
    let rest = low
        .strip_prefix("https://")
        .or_else(|| low.strip_prefix("http://"))?;
    let clean = rest
        .split('?')
        .next()
        .unwrap_or(rest)
        .split('#')
        .next()
        .unwrap_or(rest)
        .trim_end_matches('/');
    (!clean.is_empty()).then(|| clean.to_string())
}

/// Under [`StageProfile::V3`], verify whether `raw` targets the exact curated non-SSC official
/// academic or Stata Journal directory matching `pkg` (strictly excluding arbitrary third-party
/// or StataCorp hosts).
fn is_verified_extra_pkg_url_v3(raw: &str, pkg: &str) -> bool {
    let Some(url_norm) = normalize_http_url_host_path(raw) else {
        return false;
    };
    let url_no_www = url_norm.strip_prefix("www.").unwrap_or(&url_norm);
    // Verified SJ alias for Ben Jann's `coefplot` (`gr0059` in SJ14-4).
    if (pkg.eq_ignore_ascii_case("gr0059") || pkg.eq_ignore_ascii_case("coefplot"))
        && url_no_www == "stata-journal.com/software/sj14-4"
    {
        return true;
    }
    // Historical official mirrors for Stanford/IU SPost13 (`spost13_ado`).
    if (pkg.eq_ignore_ascii_case("spost13") || pkg.eq_ignore_ascii_case("spost13_ado"))
        && matches!(
            url_no_www,
            "spost.su.domains" | "jslsoc.sitehost.iu.edu/stata" | "indiana.edu/~jslsoc/stata"
        )
    {
        return true;
    }
    // Historical official UCLA OARC/IDRE/ATS mirrors for `collin`, `xi3`, `fapara`.
    if matches!(
        pkg.to_ascii_lowercase().as_str(),
        "collin" | "xi3" | "fapara"
    ) && matches!(
        url_no_www,
        "stats.oarc.ucla.edu/stat/stata/ado/analysis"
            | "stats.idre.ucla.edu/stat/stata/ado/analysis"
            | "ats.ucla.edu/stat/stata/ado/analysis"
    ) {
        return true;
    }
    // Verified official Vince Wiggins URL for `grc1leg` (natively implemented in Rustata and
    // staged Stata-only in `stata-native-plus`; short-circuits ONLY when `grc1leg` is staged).
    if pkg.eq_ignore_ascii_case("grc1leg") && url_no_www == "stata.com/users/vwiggins" {
        return true;
    }
    // Verified official Gary King URL for `clarify` (pure-source package staged via SSC).
    if pkg.eq_ignore_ascii_case("clarify") && url_no_www == "gking.harvard.edu/clarify" {
        return true;
    }
    if let Some(extra) = super::ssc_stage::lookup_extra_pure_source_package_by_stem(pkg)
        && let Some(expected) = normalize_http_url_host_path(extra.base_url)
    {
        let exp_no_www = expected.strip_prefix("www.").unwrap_or(&expected);
        if url_no_www == exp_no_www {
            return true;
        }
    }
    false
}

/// Under [`StageProfile::V3`], verify that `url` is a canonical upstream package URL matching `pkg`.
fn v3_net_url_matches_pkg(url: &str, pkg: &str) -> bool {
    is_ssc_repec_url(url)
        || is_canonical_github_pkg_url_for_profile(url, pkg, StageProfile::V3)
        || is_verified_extra_pkg_url_v3(url, pkg)
}

/// Detect `net from <source>` and return whether it targets Boston College RePEc SSC (V2 helper).
fn detect_net_from_is_ssc(trimmed: &str) -> Option<bool> {
    if trimmed.starts_with('*') || trimmed.starts_with("//") {
        return None;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let toks: Vec<&str> = core.split_whitespace().collect();
    if toks.len() >= 3
        && toks[0].eq_ignore_ascii_case("net")
        && toks[1].eq_ignore_ascii_case("from")
    {
        return Some(is_ssc_repec_url(toks[2]));
    }
    None
}

/// Detect `net from <source>` and return its unquoted source URL token (empty string if quoted empty
/// so a subsequent `net from ""` still clears prior `net_from_is_ssc`/`net_from_url`).
fn detect_net_from_url(trimmed: &str) -> Option<String> {
    if trimmed.starts_with('*') || trimmed.starts_with("//") {
        return None;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let toks: Vec<&str> = core.split_whitespace().collect();
    if toks.len() >= 3
        && toks[0].eq_ignore_ascii_case("net")
        && toks[1].eq_ignore_ascii_case("from")
    {
        return Some(strip_stata_token_quotes(toks[2]).trim().to_string());
    }
    None
}

/// Whether a script invokes `net install <pkg>` for at least one already-staged SSC package (V2).
fn script_uses_staged_net_install(script: &str, staged_ssc: &BTreeSet<String>) -> bool {
    if staged_ssc.is_empty() {
        return false;
    }
    let mut net_from_is_ssc = false;
    for line in script.lines() {
        for seg in split_top_level_semis(line) {
            let t = seg.trim();
            if let Some(is_ssc) = detect_net_from_is_ssc(t) {
                net_from_is_ssc = is_ssc;
            }
            if let Some(pkg) = detect_install_package_line(t, net_from_is_ssc) {
                let (_, core) = strip_stata_prefixes(t);
                if core.to_ascii_lowercase().starts_with("net ") && staged_ssc.contains(&pkg) {
                    return true;
                }
            }
        }
    }
    false
}

/// Under [`StageProfile::V3`], determine whether a `net from <url>` statement at `start_idx` can be
/// safely short-circuited offline:
/// - Refuses whenever a subsequent `net get`, `net describe`, `net sj`, `net cd`, or `net set`
///   appears before the next `net from`.
/// - For SSC RePEc URLs, requires at least one staged `net install` (matching V2's SSC guarantee).
/// - For non-SSC verified URLs (SJ / academic / canonical GitHub), requires at least one
///   subsequent `net install <pkg>` (without `, from(...)`) that verifies against `url` AND is
///   staged, with zero unstaged or mismatched `net install` statements under this `net from`.
fn v3_net_from_should_short_circuit(
    masked_lines: &[String],
    start_idx: usize,
    trailing_on_start: Option<&str>,
    url: &str,
    staged_ssc: &BTreeSet<String>,
    semicolon_mode_init: bool,
    has_staged_ssc_net_install: bool,
) -> bool {
    if staged_ssc.is_empty() {
        return false;
    }
    let is_ssc = is_ssc_repec_url(url);
    let mut saw_staged = false;
    let mut saw_unstaged = false;
    let mut semi = semicolon_mode_init;
    let mut in_raw = false;

    let mut inspect_stmt = |stmt: &str, in_raw_flag: &mut bool| -> Option<bool> {
        let s = strip_inline_slash_comment(stmt).trim();
        if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
            return None;
        }
        if opens_raw_end_block_crater(s) {
            *in_raw_flag = true;
            return None;
        }
        if detect_net_from_url(s).is_some() {
            return Some(true); // reached next `net from`
        }
        let (prefix, core) = strip_stata_prefixes(s);
        let toks: Vec<&str> = core.split_whitespace().collect();
        if toks.len() >= 2 && toks[0].eq_ignore_ascii_case("net") {
            let sub = toks[1].to_ascii_lowercase();
            if matches!(
                sub.as_str(),
                "get"
                    | "d"
                    | "de"
                    | "des"
                    | "desc"
                    | "descr"
                    | "descri"
                    | "describ"
                    | "describe"
                    | "sj"
                    | "cd"
                    | "set"
                    | "link"
                    | "search"
            ) && !prefix_has_capture(prefix)
            {
                return Some(false); // abort: uncaptured non-install net subcommand depends on `net from`
            }
            if sub == "install" {
                let has_explicit_from = core
                    .split_once(',')
                    .is_some_and(|(_, o)| o.to_ascii_lowercase().contains("from("));
                if !has_explicit_from {
                    if let Some((pkg, true)) = detect_install_package_line_for_profile(
                        s,
                        is_ssc,
                        Some(url),
                        StageProfile::V3,
                    ) && resolve_v3_staged_net_pkg_name(&pkg, staged_ssc).is_some()
                    {
                        saw_staged = true;
                    } else {
                        saw_unstaged = true;
                    }
                }
            }
            return None;
        }
        // Also recognize single-line `if _rc ... net install <pkg>` (and flag unstaged `if ... net`).
        if let Some((pkg, false, true)) = detect_if_rc_install_package_line_for_profile(
            s,
            is_ssc,
            Some(url),
            None,
            StageProfile::V3,
        ) {
            if resolve_v3_staged_net_pkg_name(&pkg, staged_ssc).is_some() {
                saw_staged = true;
            } else {
                saw_unstaged = true;
            }
        } else {
            let core_low = core.to_ascii_lowercase();
            if (core_low.starts_with("if ") || core_low.starts_with("if("))
                && core_low.contains(" net ")
                && !core_low.contains("from(")
            {
                if core_low.contains(" net get")
                    || core_low.contains(" net sj")
                    || core_low.contains(" net describe")
                {
                    return Some(false);
                }
                if core_low.contains(" net install") {
                    saw_unstaged = true;
                }
            }
        }
        None
    };

    if let Some(ts) = trailing_on_start {
        for seg in split_top_level_semis(ts) {
            if let Some(done) = inspect_stmt(seg, &mut in_raw) {
                if !done {
                    return false;
                }
                return if is_ssc {
                    saw_staged || has_staged_ssc_net_install
                } else {
                    saw_staged && !saw_unstaged
                };
            }
        }
    }

    let mut i = start_idx + 1;
    while i < masked_lines.len() {
        let line = &masked_lines[i];
        let trimmed = line.trim();
        if in_raw {
            if trimmed.eq_ignore_ascii_case("end") {
                in_raw = false;
            }
            i += 1;
            continue;
        }
        if let Some(new_mode) = parse_delimit_directive_crater(trimmed) {
            semi = new_mode;
            i += 1;
            continue;
        }
        if semi {
            for seg in split_top_level_semis(line) {
                if let Some(done) = inspect_stmt(seg, &mut in_raw) {
                    if !done {
                        return false;
                    }
                    return if is_ssc {
                        saw_staged || has_staged_ssc_net_install
                    } else {
                        saw_staged && !saw_unstaged
                    };
                }
            }
            i += 1;
            continue;
        }
        // Join `///` continuations in `cr` mode so multi-line `net install` is recognized.
        let mut joined = String::new();
        let (first_part, mut cont) = split_crater_continuation(line);
        joined.push_str(first_part);
        let mut k = i;
        while cont && k + 1 < masked_lines.len() && k < i + 8 {
            k += 1;
            let (part, next_cont) = split_crater_continuation(&masked_lines[k]);
            joined.push(' ');
            joined.push_str(part);
            cont = next_cont;
        }
        if let Some(done) = inspect_stmt(&joined, &mut in_raw) {
            if !done {
                return false;
            }
            break;
        }
        i = k + 1;
    }

    if is_ssc {
        saw_staged || has_staged_ssc_net_install
    } else {
        saw_staged && !saw_unstaged
    }
}

/// Detect `ssc install <pkg>` (always SSC) or `net install <pkg>` (targeting verified SSC /
/// canonical upstream GitHub / [V3] curated SJ & academic URLs), returning `(pkg, is_net_install)`.
/// Never matches lines with `///` continuations or macro interpolation.
fn detect_install_package_line_for_profile(
    trimmed: &str,
    net_from_is_ssc: bool,
    net_from_url: Option<&str>,
    profile: StageProfile,
) -> Option<(String, bool)> {
    if trimmed.starts_with('*') || trimmed.starts_with("//") || trimmed.starts_with("/*") {
        return None;
    }
    // Never short-circuit a line continued via `///` (would orphan trailing options on the next line).
    let (_, is_cont) = split_crater_continuation(trimmed);
    if is_cont {
        return None;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let (main, opts) = match core.split_once(',') {
        Some((m, o)) => (m.trim(), Some(o)),
        None => (core.trim(), None),
    };
    if has_stata_macro_ref(main) {
        return None;
    }
    let toks: Vec<&str> = main.split_whitespace().collect();
    if toks.len() < 3 {
        return None;
    }
    let cmd = toks[0].to_ascii_lowercase();
    let sub = toks[1].to_ascii_lowercase();
    let is_ssc_install =
        cmd == "ssc" && matches!(sub.as_str(), "inst" | "insta" | "instal" | "install");
    let is_net_install = cmd == "net" && sub == "install";
    if !is_ssc_install && !is_net_install {
        return None;
    }
    let pkg = toks[2]
        .trim_matches(|c| c == '"' || c == '\'')
        .to_ascii_lowercase();
    if pkg.is_empty() || !pkg.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    if is_net_install {
        if let Some(opt_str) = opts {
            let opt_low = opt_str.to_ascii_lowercase();
            if let Some(pos) = opt_low.find("from(") {
                let after = &opt_str[pos + 5..];
                let inner = after.split(')').next().unwrap_or("");
                let url_ok = if profile == StageProfile::V3 {
                    v3_net_url_matches_pkg(inner, &pkg)
                } else {
                    is_ssc_repec_url(inner)
                        || is_canonical_github_pkg_url_for_profile(inner, &pkg, profile)
                };
                if !url_ok {
                    return None;
                }
            } else if profile == StageProfile::V3 {
                if !net_from_url.is_some_and(|u| v3_net_url_matches_pkg(u, &pkg)) {
                    return None;
                }
            } else if !net_from_is_ssc {
                return None;
            }
        } else if profile == StageProfile::V3 {
            if !net_from_url.is_some_and(|u| v3_net_url_matches_pkg(u, &pkg)) {
                return None;
            }
        } else if !net_from_is_ssc {
            return None;
        }
    }
    Some((pkg, is_net_install))
}

fn detect_install_package_line(trimmed: &str, net_from_is_ssc: bool) -> Option<String> {
    detect_install_package_line_for_profile(trimmed, net_from_is_ssc, None, StageProfile::V2)
        .map(|(pkg, _)| pkg)
}

fn prefix_has_capture(prefix: &str) -> bool {
    prefix
        .split(|c: char| c.is_whitespace() || c == ':')
        .any(|tok| {
            matches!(
                tok.to_ascii_lowercase().as_str(),
                "cap" | "capt" | "captu" | "captur" | "capture"
            )
        })
}

/// Under [`StageProfile::V3`], detect uncaptured offline network-update checks (`adoupdate`,
/// `update query`, `update all`) that always fail with `r(631)` inside `--unshare-net` and carry
/// zero local semantic effect when packages are pre-staged offline.
fn detect_offline_adoupdate_line(trimmed: &str) -> Option<&'static str> {
    if trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
        || trimmed.contains('{')
        || trimmed.contains('}')
    {
        return None;
    }
    let (code_before, is_cont) = split_crater_continuation(trimmed);
    if is_cont {
        return None;
    }
    let code = strip_inline_slash_comment(code_before).trim();
    let (prefix, core) = strip_stata_prefixes(code);
    if prefix_has_capture(prefix) {
        return None;
    }
    let main = core.split(',').next().unwrap_or(core).trim();
    let toks: Vec<&str> = main.split_whitespace().collect();
    let first = toks.first()?.to_ascii_lowercase();
    if first == "adoupdate" {
        return Some("adoupdate");
    }
    if first == "update"
        && let Some(sub) = toks.get(1)
    {
        let sl = sub.to_ascii_lowercase();
        if matches!(sl.as_str(), "q" | "qu" | "que" | "quer" | "query") {
            return Some("update_query");
        }
        if sl == "all" {
            return Some("update_all");
        }
    }
    None
}

/// Under [`StageProfile::V3`], detect uncaptured interactive GUI-only viewer/clear commands
/// (`cls`, `browse`/`br`, `edit`, `window manage`) that succeed as no-ops on macOS/Windows desktop
/// Stata but fail with `r(199)` on Linux console batch `stata-se -b`. Returns `(canonical_label,
/// first_token_lower)` so callers can verify neither matches a local program or deposit `.ado`.
fn detect_batch_gui_noop_line(trimmed: &str) -> Option<(&'static str, String)> {
    if trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
        || trimmed.contains('{')
        || trimmed.contains('}')
    {
        return None;
    }
    let (code_before, is_cont) = split_crater_continuation(trimmed);
    if is_cont {
        return None;
    }
    let code = strip_inline_slash_comment(code_before).trim();
    let (prefix, core) = strip_stata_prefixes(code);
    if prefix_has_capture(prefix) {
        return None;
    }
    let main = core.split(',').next().unwrap_or(core).trim();
    let toks: Vec<&str> = main.split_whitespace().collect();
    let first = toks.first()?.to_ascii_lowercase();
    if first == "cls" {
        return (toks.len() == 1 && !core.contains(',')).then_some(("cls", first));
    }
    if matches!(first.as_str(), "br" | "bro" | "brow" | "brows" | "browse") {
        if toks.get(1).is_some_and(|t| t.starts_with('=')) {
            return None;
        }
        return Some(("browse", first));
    }
    if first == "edit" {
        if toks.get(1).is_some_and(|t| t.starts_with('=')) {
            return None;
        }
        return Some(("edit", first));
    }
    if matches!(first.as_str(), "win" | "wind" | "windo" | "window")
        && toks.get(1).is_some_and(|t| {
            matches!(
                t.to_ascii_lowercase().as_str(),
                "man" | "mana" | "manag" | "manage"
            )
        })
    {
        return Some(("window_manage", first));
    }
    None
}

fn dir_has_exact_entry(dir: &Path, name: &std::ffi::OsStr) -> bool {
    let dir = if dir.as_os_str().is_empty() {
        Path::new(".")
    } else {
        dir
    };
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries
        .filter_map(Result::ok)
        .any(|entry| entry.file_name() == name)
}

/// Verify that every component of `rel` below `base` matches an on-disk directory entry
/// verbatim, walking `..` step by step without inspecting ancestors above `base` or
/// dereferencing symlinks.
fn exact_spelling_components(base: &Path, rel: &Path) -> bool {
    use std::path::Component;
    let (mut cur, tail): (PathBuf, PathBuf) = if rel.is_absolute() {
        let mut base_comps = base.components();
        let mut rel_comps = rel.components();
        let mut shared = PathBuf::new();
        let mut rest = PathBuf::new();
        loop {
            match (base_comps.next(), rel_comps.next()) {
                (Some(b), Some(r)) if b == r => shared.push(b.as_os_str()),
                (_, Some(r)) => {
                    rest.push(r.as_os_str());
                    rest.extend(rel_comps.map(Component::as_os_str));
                    break;
                }
                (_, None) => break,
            }
        }
        (shared, rest)
    } else {
        let start = if base.as_os_str().is_empty() {
            PathBuf::from(".")
        } else {
            base.to_path_buf()
        };
        (start, rel.to_path_buf())
    };
    for comp in tail.components() {
        match comp {
            Component::CurDir => {
                if !cur.is_dir() {
                    return false;
                }
            }
            Component::ParentDir => {
                if !cur.is_dir() {
                    return false;
                }
                cur.push("..");
            }
            Component::Normal(name) => {
                if !dir_has_exact_entry(&cur, name) {
                    return false;
                }
                cur.push(name);
            }
            Component::RootDir | Component::Prefix(_) => {
                cur.push(comp.as_os_str());
            }
        }
    }
    true
}

/// An existing path can still need case repair when staging on a case-folding volume.
/// Compare the spelling of each component below `base` so staged scripts work on Linux too.
fn exact_spelling_under(base: &Path, rel: &Path) -> bool {
    if !cfg!(target_os = "macos") {
        return true;
    }
    exact_spelling_components(base, rel)
}

fn is_exact_dir_under(base: &Path, rel: &Path) -> bool {
    let candidate = if rel.is_absolute() {
        rel.to_path_buf()
    } else {
        base.join(rel)
    };
    candidate.is_dir() && exact_spelling_under(base, rel)
}

/// Resolve a multi-segment relative directory path case-insensitively starting at `base`,
/// strictly confined inside `stage_dir` (never escaping `stage_dir` via `..` or symlinks).
fn resolve_dir_case_insensitive(base: &Path, stage_dir: &Path, rel: &str) -> Option<PathBuf> {
    let norm = rel.trim().replace('\\', "/");
    let cleaned = norm.trim_matches('/');
    if cleaned.is_empty() {
        return None;
    }
    let mut cur = base.to_path_buf();
    let mut matched_any = false;
    for seg in cleaned.split('/') {
        let s = seg.trim();
        if s.is_empty() || s == "." {
            continue;
        }
        if s == ".." {
            let parent = cur.parent()?;
            if !parent.starts_with(stage_dir) {
                return None;
            }
            cur = parent.to_path_buf();
            matched_any = true;
            continue;
        }
        let exact = cur.join(s);
        if is_exact_dir_under(&cur, Path::new(s))
            && !std::fs::symlink_metadata(&exact)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
        {
            cur = exact;
            matched_any = true;
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&cur) else {
            return None;
        };
        let mut ci_hits = Vec::new();
        for entry in rd.filter_map(Result::ok) {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            if entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(s))
            {
                ci_hits.push(entry.path());
            }
        }
        if ci_hits.len() == 1 {
            cur = ci_hits.remove(0);
            matched_any = true;
        } else {
            return None;
        }
    }
    (matched_any && cur.starts_with(stage_dir) && cur.is_dir()).then_some(cur)
}

/// Resolve a multi-segment relative file path case-insensitively starting at `base`, strictly
/// confined inside `stage_dir` (never escaping `stage_dir` via `..` or symlinks), matching exact
/// case first and falling back to a unique case-insensitive entry at each directory/file segment
/// (also trying `default_ext` on the final filename segment, e.g. `.dta` or `.do`).
fn resolve_file_case_insensitive(
    base: &Path,
    stage_dir: &Path,
    rel: &str,
    default_ext: Option<&str>,
) -> Option<PathBuf> {
    let norm = rel.trim().replace('\\', "/");
    if norm.is_empty() || norm.starts_with('/') || (norm.len() >= 2 && norm.as_bytes()[1] == b':') {
        return None;
    }
    let raw_segs: Vec<&str> = norm
        .split('/')
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    if raw_segs.is_empty() {
        return None;
    }
    let (&file_seg, dir_segs) = raw_segs.split_last()?;
    if file_seg == ".." {
        return None;
    }
    let mut cur = base.to_path_buf();
    for &s in dir_segs {
        if s == ".." {
            let parent = cur.parent()?;
            if !parent.starts_with(stage_dir) {
                return None;
            }
            cur = parent.to_path_buf();
            continue;
        }
        let exact = cur.join(s);
        if is_exact_dir_under(&cur, Path::new(s))
            && !std::fs::symlink_metadata(&exact)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
        {
            cur = exact;
            continue;
        }
        let Ok(rd) = std::fs::read_dir(&cur) else {
            return None;
        };
        let mut ci_hits = Vec::new();
        for entry in rd.filter_map(Result::ok) {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() || !ft.is_dir() {
                continue;
            }
            if entry
                .file_name()
                .to_str()
                .is_some_and(|n| n.eq_ignore_ascii_case(s))
            {
                ci_hits.push(entry.path());
            }
        }
        if ci_hits.len() == 1 {
            cur = ci_hits.remove(0);
        } else {
            return None;
        }
    }
    if !cur.starts_with(stage_dir) || !cur.is_dir() {
        return None;
    }
    let mut candidates = vec![file_seg.to_string()];
    if let Some(ext) = default_ext
        && !file_seg.to_ascii_lowercase().ends_with(ext)
    {
        candidates.push(format!("{file_seg}{ext}"));
    }
    for cand in &candidates {
        let exact = cur.join(cand);
        if exact.is_file()
            && exact_spelling_under(&cur, Path::new(cand))
            && !std::fs::symlink_metadata(&exact)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
        {
            return Some(exact);
        }
    }
    let Ok(rd) = std::fs::read_dir(&cur) else {
        return None;
    };
    let entries: Vec<(String, PathBuf)> = rd
        .filter_map(Result::ok)
        .filter_map(|e| {
            let ft = e.file_type().ok()?;
            if ft.is_symlink() || !ft.is_file() {
                return None;
            }
            let name = e.file_name().to_str()?.to_string();
            Some((name, e.path()))
        })
        .collect();
    for cand in &candidates {
        let hits: Vec<&PathBuf> = entries
            .iter()
            .filter(|(n, _)| n.eq_ignore_ascii_case(cand))
            .map(|(_, p)| p)
            .collect();
        if hits.len() == 1 {
            return Some(hits[0].clone());
        }
    }
    None
}

fn is_flattened_container_subdir(seg_lower: &str) -> bool {
    matches!(
        seg_lower,
        "data"
            | "raw"
            | "rawdata"
            | "raw_data"
            | "raw-data"
            | "clean"
            | "cleandata"
            | "clean_data"
            | "clean-data"
            | "code"
            | "codes"
            | "do"
            | "dofiles"
            | "do_files"
            | "do-files"
            | "scripts"
            | "script"
            | "stata"
            | "analysis"
            | "input"
            | "inputs"
            | "replication"
    )
}

/// Resolve a hardcoded directory path against `project_root` (matching an existing 3-segment [V3],
/// 2-segment, or 1-segment subdirectory case-insensitively, or queueing a standard output subdir).
fn bind_hardcoded_dir_target_for_profile(
    raw_path: &str,
    stage_dir: &Path,
    project_root: &Path,
    unique_subdirs: &BTreeMap<String, PathBuf>,
    unique_two_seg_subdirs: &BTreeMap<String, PathBuf>,
    queued_output_dirs: &mut BTreeSet<String>,
    profile: StageProfile,
) -> PathBuf {
    let cleaned = raw_path
        .trim()
        .trim_matches(|c| c == '"' || c == '\'')
        .trim_end_matches(['/', '\\']);
    let segments: Vec<&str> = cleaned
        .split(['/', '\\'])
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .collect();
    if let Some(&last) = segments.last() {
        let last_low = last.to_ascii_lowercase();
        // V3: check direct 3-segment suffix (e.g. `Analysis/Data/Raw` -> `analysis/data/raw`).
        if profile == StageProfile::V3 && segments.len() >= 3 {
            let s0 = segments[segments.len() - 3];
            let s1 = segments[segments.len() - 2];
            let three_rel = Path::new(s0).join(s1).join(last);
            if is_exact_dir_under(project_root, &three_rel) {
                return project_root.join(three_rel);
            }
            if let Some(ci) =
                resolve_dir_case_insensitive(project_root, stage_dir, &format!("{s0}/{s1}/{last}"))
            {
                return ci;
            }
        }
        // Check direct 2-segment match (exact or case-insensitive, e.g. `Data/Clean` -> `data/clean`).
        if segments.len() >= 2 {
            let prev = segments[segments.len() - 2];
            let two_rel = Path::new(prev).join(last);
            if is_exact_dir_under(project_root, &two_rel) {
                return project_root.join(two_rel);
            }
            if let Some(ci) =
                resolve_dir_case_insensitive(project_root, stage_dir, &format!("{prev}/{last}"))
            {
                return ci;
            }
            let two_key = format!("{}/{last_low}", prev.to_ascii_lowercase());
            if let Some(found) = unique_two_seg_subdirs.get(&two_key) {
                return found.clone();
            }
        }
        let direct = project_root.join(last);
        if is_exact_dir_under(project_root, Path::new(last)) {
            return direct;
        }
        if let Some(ci) = resolve_dir_case_insensitive(project_root, stage_dir, last) {
            return ci;
        }
        if let Some(found) = unique_subdirs.get(&last_low) {
            return found.clone();
        }
        if is_known_output_dir_name(&last_low) {
            queued_output_dirs.insert(last.to_string());
            return project_root.join(last);
        }
    }
    project_root.to_path_buf()
}

fn macro_needs_trailing_slash(script_full: &str, var_clean: &str, orig_path: &str) -> bool {
    if orig_path.ends_with('/') || orig_path.ends_with('\\') {
        return true;
    }
    let braced = format!("${{{var_clean}}}");
    for (pos, _) in script_full.match_indices(&braced) {
        if let Some(next_ch) = script_full[pos + braced.len()..].chars().next()
            && (next_ch.is_ascii_alphanumeric() || next_ch == '_')
        {
            return true;
        }
    }
    false
}

/// Locate the byte span `(start, end)` of the single path argument (quoted `"..."`, compound
/// `` `"..."' `` under `StageProfile::V3`, or unquoted token up to inline `//` comment or end of
/// `stmt`) starting at or after `search_from`.
fn find_path_rhs_span_for_profile(
    stmt: &str,
    search_from: usize,
    profile: StageProfile,
) -> Option<(usize, usize, bool)> {
    let bytes = stmt.as_bytes();
    let mut i = search_from;
    while i < bytes.len() && bytes[i].is_ascii_whitespace() {
        i += 1;
    }
    if i >= bytes.len() {
        return None;
    }
    if profile == StageProfile::V3
        && bytes[i] == b'`'
        && i + 1 < bytes.len()
        && bytes[i + 1] == b'"'
    {
        let start = i;
        let mut depth = 1usize;
        let mut pos = i + 2;
        while pos < bytes.len() && depth > 0 {
            if bytes[pos] == b'`' && pos + 1 < bytes.len() && bytes[pos + 1] == b'"' {
                depth += 1;
                pos += 2;
            } else if bytes[pos] == b'"' && pos + 1 < bytes.len() && bytes[pos + 1] == b'\'' {
                depth -= 1;
                pos += 2;
            } else {
                pos += 1;
            }
        }
        return (depth == 0).then_some((start, pos, true));
    }
    if bytes[i] == b'"' {
        let rel_end = stmt[i + 1..].find('"')?;
        return Some((i, i + 1 + rel_end + 1, true));
    }
    // Unquoted RHS: run until inline `//` comment (preceded by whitespace) or trailing whitespace.
    let mut end = bytes.len();
    let mut j = i;
    while j < bytes.len() {
        if j + 1 < bytes.len()
            && bytes[j] == b'/'
            && bytes[j + 1] == b'/'
            && (j == i || bytes[j - 1].is_ascii_whitespace())
        {
            end = j;
            break;
        }
        j += 1;
    }
    while end > i && bytes[end - 1].is_ascii_whitespace() {
        end -= 1;
    }
    if end > i { Some((i, end, false)) } else { None }
}

fn find_path_rhs_span(stmt: &str, search_from: usize) -> Option<(usize, usize, bool)> {
    find_path_rhs_span_for_profile(stmt, search_from, StageProfile::V2)
}

fn strip_rhs_quotes(raw_tok: &[u8], quoted: bool) -> &[u8] {
    if quoted && raw_tok.starts_with(b"`\"") && raw_tok.ends_with(b"\"'") && raw_tok.len() >= 4 {
        &raw_tok[2..raw_tok.len() - 2]
    } else if quoted && raw_tok.starts_with(b"\"") && raw_tok.ends_with(b"\"") && raw_tok.len() >= 2
    {
        &raw_tok[1..raw_tok.len() - 1]
    } else {
        raw_tok
    }
}

/// Stata macro namespace (`global` vs `local`) used with exact-case names in [`V3ScriptScope`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum V3MacroKind {
    Global,
    Local,
}

/// Extract exact-case leading macro `(kind, name)` from `$name`, `${name}`, or `` `name' ``.
fn extract_leading_macro_ref(inner: &str) -> Option<(V3MacroKind, String)> {
    let trimmed = inner.trim();
    if let Some(rest) = trimmed.strip_prefix("${") {
        let name = rest.split('}').next()?.trim();
        return (!name.is_empty() && is_valid_stata_ident(name))
            .then(|| (V3MacroKind::Global, name.to_string()));
    }
    if let Some(rest) = trimmed.strip_prefix('$') {
        let end = rest
            .bytes()
            .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
            .count();
        let name = &rest[..end];
        return (!name.is_empty() && is_valid_stata_ident(name))
            .then(|| (V3MacroKind::Global, name.to_string()));
    }
    if let Some(rest) = trimmed.strip_prefix('`') {
        let name = rest.split('\'').next()?.trim();
        return (!name.is_empty() && is_valid_stata_ident(name))
            .then(|| (V3MacroKind::Local, name.to_string()));
    }
    None
}

/// Per-script scope state tracked ONLY under [`StageProfile::V3`] so case-insensitive macro and
/// relative-path rewrites never assume `$root == project_root` or ignore prior `cd` commands.
#[derive(Debug, Default)]
struct V3ScriptScope {
    /// Exact directory bindings keyed by `(Global|Local, exact_case_name)` assigned
    /// unconditionally earlier in this script.
    bound_macro_dirs: BTreeMap<(V3MacroKind, String), PathBuf>,
    /// Exact known runtime CWD inside `stage_dir`, or `None` once CWD is unknown (e.g. non-entry
    /// sub-script in a deposit with `cd`, dynamic `cd`, or `cd` inside a conditional/loop block).
    known_cwd: Option<PathBuf>,
    /// Initial CWD where this script started (`entry_abs.parent()`), so we know whether an
    /// explicit `cd` has moved CWD away from the startup folder.
    initial_cwd: Option<PathBuf>,
    /// Whether the current statement executes unconditionally (top-level or inside the single
    /// bound `if 1 { ... }` username selector block, outside `program define` bodies).
    unconditional: bool,
}

/// Detect `program [define] <name>` header (excluding `program drop`/`dir`/`list`).
fn parse_program_define_name(stmt: &str) -> Option<String> {
    let trimmed = stmt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
    {
        return None;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let mut parts = core.split_whitespace();
    let kw = parts.next()?.to_ascii_lowercase();
    if !matches!(
        kw.as_str(),
        "pr" | "pro" | "prog" | "progr" | "progra" | "program"
    ) {
        return None;
    }
    let second = parts.next()?;
    let second_low = second.to_ascii_lowercase();
    if matches!(second_low.as_str(), "drop" | "dir" | "list" | "l") {
        return None;
    }
    let raw_name = if matches!(
        second_low.as_str(),
        "de" | "def" | "defi" | "defin" | "define"
    ) {
        parts.next()?
    } else {
        second
    };
    let clean = raw_name.trim_end_matches([',', ':']);
    is_valid_stata_ident(clean).then(|| clean.to_string())
}

/// Invalidate [`V3ScriptScope`] bindings for loop variables (`foreach`/`forvalues`/`tempvar`/...),
/// single-line `if`/`else` conditional mutations, and calls to locally-defined programs that
/// execute `cd` or mutate globals.
fn invalidate_v3_scope_on_control_stmt(
    stmt: &str,
    scope: &mut V3ScriptScope,
    programs_with_cd: &BTreeSet<String>,
    programs_with_global: &BTreeSet<String>,
) {
    let trimmed = stmt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
    {
        return;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let tokens: Vec<&str> = core.split_whitespace().collect();
    let Some(&first_raw) = tokens.first() else {
        return;
    };
    let first_clean = first_raw.trim_end_matches([',', '{', '(']);
    let first_low = first_clean.to_ascii_lowercase();

    // 1. `foreach <var> ...` / `forvalues <var> ...` binds local macro `<var>`.
    if matches!(
        first_low.as_str(),
        "foreach" | "forv" | "forva" | "forval" | "forvalu" | "forvalue" | "forvalues"
    ) && let Some(&var_tok) = tokens.get(1)
    {
        let var_name = var_tok.trim_end_matches(['=', ':']);
        if is_valid_stata_ident(var_name) {
            scope
                .bound_macro_dirs
                .remove(&(V3MacroKind::Local, var_name.to_string()));
        }
        return;
    }
    // 2. `tempvar`/`tempfile`/`tempname <v1> <v2> ...` binds local macros.
    if matches!(first_low.as_str(), "tempvar" | "tempfile" | "tempname") {
        for &tok in tokens.iter().skip(1) {
            let v = tok.trim_end_matches(',');
            if is_valid_stata_ident(v) {
                scope
                    .bound_macro_dirs
                    .remove(&(V3MacroKind::Local, v.to_string()));
            }
        }
        return;
    }
    // 3. Single-line `if <cond> <cmd>`, `if(<cond>) <cmd>`, or `else <cmd>` (without `{`):
    //    conservatively invalidate any `global`/`local` target, `cd`/`chdir`, or sub-script call.
    if (matches!(first_low.as_str(), "if" | "else") || first_low.starts_with("if("))
        && !core.contains('{')
    {
        let mut i = 1usize;
        while i < tokens.len() {
            let t_clean = tokens[i].trim_end_matches([',', '{', '(', ':', ';']);
            let tl = t_clean.to_ascii_lowercase();
            let tl_clean = tl.as_str();
            if matches!(tl_clean, "global" | "gl" | "glo" | "glob" | "globa") {
                if let Some(&name_tok) = tokens.get(i + 1) {
                    let n = name_tok.trim_end_matches('=');
                    if is_valid_stata_ident(n) {
                        scope
                            .bound_macro_dirs
                            .remove(&(V3MacroKind::Global, n.to_string()));
                    }
                }
            } else if matches!(tl_clean, "local" | "loc" | "loca") {
                if let Some(&name_tok) = tokens.get(i + 1) {
                    let n = name_tok.trim_end_matches('=');
                    if is_valid_stata_ident(n) {
                        scope
                            .bound_macro_dirs
                            .remove(&(V3MacroKind::Local, n.to_string()));
                    }
                }
            } else if matches!(tl_clean, "cd" | "chdir") {
                scope.known_cwd = None;
            } else if matches!(tl_clean, "do" | "run" | "include") {
                scope.known_cwd = None;
                scope.bound_macro_dirs.clear();
            }
            if programs_with_cd.contains(t_clean) {
                scope.known_cwd = None;
            }
            if programs_with_global.contains(t_clean) {
                scope
                    .bound_macro_dirs
                    .retain(|(kind, _), _| *kind != V3MacroKind::Global);
            }
            i += 1;
        }
        return;
    }
    // 4. Invocation of a locally defined program that ran `cd` or mutated globals.
    if programs_with_cd.contains(first_clean) {
        scope.known_cwd = None;
    }
    if programs_with_global.contains(first_clean) {
        scope
            .bound_macro_dirs
            .retain(|(kind, _), _| *kind != V3MacroKind::Global);
    }
}

/// Return `true` if a masked line in `cr` mode continues onto the next physical line via `///`
/// (ignoring `///` inside `//` line comments or unclosed `/*` block comments; matches live Stata
/// on `* don"t ///` and `* a // b ///`, which do not continue).
fn v3_line_ends_cr_continuation(masked: &str, ends_in_block: bool) -> bool {
    !ends_in_block && split_crater_continuation(masked).1
}

/// Return `true` if a trimmed `#delimit ;` segment ends with a real block-closing `}` (negative
/// net brace delta outside quotes) rather than a `${macro}` expansion at end-of-line.
fn v3_ends_with_closing_brace(seg: &str) -> bool {
    seg == "}" || (seg.ends_with('}') && net_brace_delta_outside_quotes(seg) < 0)
}

/// Precompute per-line statement-start flags `(v3_at_stmt_start, v3_tail_at_start)` for
/// [`StageProfile::V3`].
/// - `v3_at_stmt_start[i]` is `true` on non-`was_in_block` lines that begin a fresh statement
///   (never after an open `///`, open `#delimit ;`, or open `;`-mode `*` comment).
/// - `v3_tail_at_start[i]` is `true` on block-comment closing tail lines (`*/ code`) whose code
///   begins a fresh statement (e.g. `/* header\n*/ #delimit ;` or `/* note\n*/ cd work`), and
///   `false` when the tail continues an open statement (e.g. `regress y /*\n*/ program age` or
///   `keep id start /*\n*/ end`).
fn compute_v3_line_start_flags(lines: &[(String, String, bool, bool)]) -> (Vec<bool>, Vec<bool>) {
    let mut flags = vec![false; lines.len()];
    let mut tail_at_start = vec![false; lines.len()];
    let mut sm_semi = false;
    let mut sm_in_raw = false;
    let mut sm_cr_cont = false;
    let mut sm_stmt_code = false;
    let mut sm_semi_open = false;
    let mut sm_semi_star = false;
    for (i, (raw_t, masked, was_in_block, ends_in_block)) in lines.iter().enumerate() {
        let was_in_block = *was_in_block;
        let ends_in_block = *ends_in_block;
        if sm_in_raw {
            if raw_t.eq_ignore_ascii_case("end") {
                sm_in_raw = false;
            }
            sm_cr_cont = false;
            sm_stmt_code = false;
            continue;
        }
        let mt = masked.trim();
        tail_at_start[i] = was_in_block
            && !mt.is_empty()
            && if sm_semi {
                !sm_semi_open && !sm_semi_star
            } else {
                !sm_cr_cont && !sm_stmt_code
            };
        let line_starts_fresh = !was_in_block || tail_at_start[i];
        if line_starts_fresh
            && !sm_cr_cont
            && !sm_semi_open
            && let Some(new_mode) = parse_delimit_directive_crater(mt)
        {
            flags[i] = !was_in_block;
            sm_semi = new_mode;
            sm_cr_cont = false;
            sm_stmt_code = false;
            sm_semi_open = false;
            sm_semi_star = false;
            continue;
        }
        flags[i] = if was_in_block {
            false
        } else if sm_semi {
            !sm_semi_open
        } else {
            !sm_cr_cont
        };
        if sm_semi {
            sm_cr_cont = false;
            sm_stmt_code = false;
            let code = strip_inline_slash_comment(masked);
            let ct = code.trim();
            if ct.is_empty() {
                continue;
            }
            if sm_semi_star || (!sm_semi_open && line_starts_fresh && ct.starts_with('*')) {
                if let Some(semi_pos) = find_top_level_semi(code) {
                    sm_semi_star = false;
                    sm_semi_open = false;
                    let rest = &code[semi_pos + 1..];
                    let rt = rest.trim();
                    if !rt.is_empty() {
                        for seg in split_top_level_semis(rest) {
                            let st = seg.trim();
                            if !st.is_empty()
                                && !st.starts_with('*')
                                && opens_raw_end_block_crater(st)
                            {
                                sm_in_raw = true;
                                break;
                            }
                        }
                        if !sm_in_raw {
                            if find_top_level_semi(rest).is_some() {
                                let last = split_top_level_semis(rest)
                                    .last()
                                    .copied()
                                    .unwrap_or("")
                                    .trim();
                                if !(last.is_empty()
                                    || last.ends_with('{')
                                    || v3_ends_with_closing_brace(last))
                                {
                                    sm_semi_open = true;
                                    sm_semi_star = last.starts_with('*');
                                }
                            } else if !rt.starts_with('*')
                                && (rt.ends_with('{') || v3_ends_with_closing_brace(rt))
                            {
                                sm_semi_open = false;
                            } else {
                                sm_semi_open = true;
                                sm_semi_star = rt.starts_with('*');
                            }
                        }
                    }
                } else {
                    sm_semi_open = true;
                    sm_semi_star = true;
                }
                continue;
            }
            if let Some(first_semi) = find_top_level_semi(code) {
                let scan_slice = if sm_semi_open || (was_in_block && !tail_at_start[i]) {
                    &code[first_semi + 1..]
                } else {
                    code
                };
                for seg in split_top_level_semis(scan_slice) {
                    let st = seg.trim();
                    if !st.is_empty() && !st.starts_with('*') && opens_raw_end_block_crater(st) {
                        sm_in_raw = true;
                        sm_semi_open = false;
                        sm_semi_star = false;
                        break;
                    }
                }
                if !sm_in_raw {
                    let last = split_top_level_semis(code)
                        .last()
                        .copied()
                        .unwrap_or("")
                        .trim();
                    if last.is_empty() || last.ends_with('{') || v3_ends_with_closing_brace(last) {
                        sm_semi_open = false;
                        sm_semi_star = false;
                    } else {
                        sm_semi_open = true;
                        sm_semi_star = last.starts_with('*');
                    }
                }
            } else if !sm_semi_open
                && line_starts_fresh
                && !ct.starts_with('*')
                && opens_raw_end_block_crater(ct)
            {
                sm_in_raw = true;
                sm_semi_open = false;
                sm_semi_star = false;
            } else if !sm_semi_open
                && line_starts_fresh
                && !ct.starts_with('*')
                && (ct.ends_with('{') || v3_ends_with_closing_brace(ct))
            {
                sm_semi_open = false;
            } else {
                sm_semi_open = true;
                if !sm_semi_star && line_starts_fresh && ct.starts_with('*') {
                    sm_semi_star = true;
                }
            }
        } else {
            sm_semi_open = false;
            sm_semi_star = false;
            if line_starts_fresh
                && !sm_cr_cont
                && !mt.is_empty()
                && !mt.starts_with('*')
                && !mt.starts_with("//")
                && opens_raw_end_block_crater(mt)
            {
                sm_in_raw = true;
                sm_cr_cont = false;
                sm_stmt_code = false;
            } else {
                // `sm_stmt_code`: the logical statement already has code, carried across
                // `///` and multi-line block comments (so `//////////`, `/// note`, and
                // `/* c */ ///` banners never mark the following statement as continued).
                sm_stmt_code |=
                    !mt.starts_with("//") && !split_crater_continuation(masked).0.trim().is_empty();
                let cont = v3_line_ends_cr_continuation(masked, ends_in_block);
                sm_cr_cont = cont && sm_stmt_code;
                if !cont && !ends_in_block {
                    sm_stmt_code = false;
                }
            }
        }
    }
    (flags, tail_at_start)
}

/// Pre-scan all `program [define] <name> ... end` blocks in a script (including definitions inside
/// `{ ... }` blocks, respecting raw blocks, `cr` `///` continuations, mid-statement `*/` tails,
/// and `#delimit ;`) to compute the transitive closure of `(defined_programs_lower,
/// programs_with_cd, programs_with_global)` so program-calling-program chains and forward
/// definitions are tracked accurately under [`StageProfile::V3`].
fn prescan_v3_programs(
    masked_lines: &[String],
    mid_stmt_tail: &[bool],
) -> (BTreeSet<String>, BTreeSet<String>, BTreeSet<String>) {
    let mut defined_lower = BTreeSet::new();
    let mut has_cd = BTreeSet::new();
    let mut has_global = BTreeSet::new();
    let mut calls: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();

    // `(program_name, brace_depth_at_definition)` so `program define` inside `quietly { ... }`
    // matches its closing `end` at the same brace depth.
    let mut cur_prog: Option<(String, isize)> = None;
    let mut semi = false;
    let mut in_raw = false;
    let mut cr_prev_cont = false;
    let mut semi_open = false;
    let mut semi_in_star_comment = false;
    let mut depth = 0isize;

    let scan_prog_continuation =
        |pname: &str,
         frag: &str,
         has_cd: &mut BTreeSet<String>,
         has_global: &mut BTreeSet<String>,
         calls: &mut BTreeMap<String, BTreeSet<String>>| {
            let s = strip_inline_slash_comment(frag).trim();
            if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
                return;
            }
            if line_may_change_cwd(s) {
                has_cd.insert(pname.to_string());
            }
            let (_, core) = strip_stata_prefixes(s);
            for tok in core.split_whitespace() {
                let tc = tok.trim_end_matches([',', '{', '(', ':', ';']);
                let tl = tc.to_ascii_lowercase();
                if matches!(tl.as_str(), "cd" | "chdir" | "do" | "run" | "include") {
                    has_cd.insert(pname.to_string());
                } else if matches!(tl.as_str(), "global" | "gl" | "glo" | "glob" | "globa") {
                    has_global.insert(pname.to_string());
                } else if is_valid_stata_ident(tc) {
                    calls
                        .entry(pname.to_string())
                        .or_default()
                        .insert(tc.to_string());
                }
            }
        };

    for (li, line) in masked_lines.iter().enumerate() {
        let trimmed = line.trim();
        if in_raw {
            if trimmed.eq_ignore_ascii_case("end") {
                in_raw = false;
            }
            cr_prev_cont = false;
            continue;
        }
        let is_mid_tail = mid_stmt_tail.get(li).copied().unwrap_or(false);
        if !cr_prev_cont
            && !semi_open
            && !is_mid_tail
            && let Some(new_mode) = parse_delimit_directive_crater(trimmed)
        {
            semi = new_mode;
            cr_prev_cont = false;
            semi_open = false;
            semi_in_star_comment = false;
            continue;
        }
        let line_depth = depth;
        if !trimmed.starts_with('*') && !trimmed.starts_with("//") {
            depth = (depth + net_brace_delta_outside_quotes(line)).max(0);
        }
        let at_start = if semi {
            !semi_open
        } else {
            !cr_prev_cont && !is_mid_tail
        };
        if !semi {
            let cont = v3_line_ends_cr_continuation(line, false);
            cr_prev_cont = cont
                && (cr_prev_cont
                    || (!trimmed.starts_with("//")
                        && !split_crater_continuation(line).0.trim().is_empty()));
            if !at_start {
                if let Some((ref pname, _)) = cur_prog {
                    scan_prog_continuation(
                        pname,
                        split_crater_continuation(line).0,
                        &mut has_cd,
                        &mut has_global,
                        &mut calls,
                    );
                }
                continue;
            }
        }
        let code_semi = if semi {
            strip_inline_slash_comment(line)
        } else {
            line.as_str()
        };
        let segs: Vec<&str> = if semi {
            if semi_in_star_comment {
                if let Some(pos) = find_top_level_semi(code_semi) {
                    semi_in_star_comment = false;
                    semi_open = false;
                    split_top_level_semis(&code_semi[pos + 1..])
                } else {
                    continue;
                }
            } else if semi_open {
                if let Some(pos) = find_top_level_semi(code_semi) {
                    if let Some((ref pname, _)) = cur_prog {
                        scan_prog_continuation(
                            pname,
                            &code_semi[..pos],
                            &mut has_cd,
                            &mut has_global,
                            &mut calls,
                        );
                    }
                    semi_open = false;
                    split_top_level_semis(&code_semi[pos + 1..])
                } else {
                    if let Some((ref pname, _)) = cur_prog {
                        scan_prog_continuation(
                            pname,
                            code_semi,
                            &mut has_cd,
                            &mut has_global,
                            &mut calls,
                        );
                    }
                    continue;
                }
            } else {
                split_top_level_semis(code_semi)
            }
        } else {
            vec![line.as_str()]
        };
        if semi {
            let ct = code_semi.trim();
            if !ct.is_empty() {
                if find_top_level_semi(code_semi).is_some() {
                    let last = split_top_level_semis(code_semi)
                        .last()
                        .copied()
                        .unwrap_or("")
                        .trim();
                    if last.is_empty() || last.ends_with('{') || v3_ends_with_closing_brace(last) {
                        semi_open = false;
                        semi_in_star_comment = false;
                    } else {
                        semi_open = true;
                        semi_in_star_comment = last.starts_with('*');
                    }
                } else if !semi_open
                    && !ct.starts_with('*')
                    && (ct.ends_with('{') || v3_ends_with_closing_brace(ct))
                {
                    semi_open = false;
                } else {
                    semi_open = true;
                    if ct.starts_with('*') {
                        semi_in_star_comment = true;
                    }
                }
            }
        }
        for seg in segs {
            let s = strip_inline_slash_comment(seg).trim();
            if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
                continue;
            }
            if opens_raw_end_block_crater(s) {
                in_raw = true;
                semi_open = false;
                semi_in_star_comment = false;
                break;
            }
            if let Some((ref pname, start_depth)) = cur_prog {
                if line_depth <= start_depth && s.eq_ignore_ascii_case("end") {
                    cur_prog = None;
                    continue;
                }
                if line_may_change_cwd(s) {
                    has_cd.insert(pname.clone());
                }
                let (_, core) = strip_stata_prefixes(s);
                let toks: Vec<&str> = core.split_whitespace().collect();
                if let Some(&first_raw) = toks.first() {
                    let first_clean = first_raw.trim_end_matches([',', '{', '(']);
                    let first_low = first_clean.to_ascii_lowercase();
                    if matches!(
                        first_low.as_str(),
                        "global" | "gl" | "glo" | "glob" | "globa"
                    ) {
                        has_global.insert(pname.clone());
                    } else if matches!(first_low.as_str(), "if" | "else")
                        || first_low.starts_with("if(")
                    {
                        for &t in toks.iter().skip(1) {
                            let tc = t.trim_end_matches([',', '{', '(', ':']);
                            let tl = tc.to_ascii_lowercase();
                            if matches!(tl.as_str(), "cd" | "chdir" | "do" | "run" | "include") {
                                has_cd.insert(pname.clone());
                            } else if matches!(
                                tl.as_str(),
                                "global" | "gl" | "glo" | "glob" | "globa"
                            ) {
                                has_global.insert(pname.clone());
                            } else if is_valid_stata_ident(tc) {
                                calls
                                    .entry(pname.clone())
                                    .or_default()
                                    .insert(tc.to_string());
                            }
                        }
                    } else if is_valid_stata_ident(first_clean) {
                        calls
                            .entry(pname.clone())
                            .or_default()
                            .insert(first_clean.to_string());
                    }
                }
            } else if let Some(pname) = parse_program_define_name(s) {
                defined_lower.insert(pname.to_ascii_lowercase());
                calls.entry(pname.clone()).or_default();
                cur_prog = Some((pname, line_depth));
            }
        }
    }

    // Fixed-point transitive closure: if program A invokes program B and B runs `cd` or sets
    // globals, mark A as doing so as well.
    loop {
        let mut changed = false;
        for (caller, callees) in &calls {
            if !has_cd.contains(caller) && callees.iter().any(|c| has_cd.contains(c)) {
                has_cd.insert(caller.clone());
                changed = true;
            }
            if !has_global.contains(caller) && callees.iter().any(|c| has_global.contains(c)) {
                has_global.insert(caller.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }

    (defined_lower, has_cd, has_global)
}

/// Conservatively invalidate [`V3ScriptScope`] on trailing `;`-separated statements appearing after
/// the first statement on a `#delimit ;` line (where the main statement loop does not rewrite them).
fn invalidate_v3_scope_on_trailing_semi_stmt(
    stmt: &str,
    scope: &mut V3ScriptScope,
    seen_cd_in_script: &mut bool,
    programs_with_cd: &BTreeSet<String>,
    programs_with_global: &BTreeSet<String>,
) {
    let trimmed = strip_inline_slash_comment(stmt).trim();
    if trimmed.is_empty()
        || trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
    {
        return;
    }
    if line_may_change_cwd(trimmed) {
        *seen_cd_in_script = true;
        scope.known_cwd = None;
        if line_calls_subscript(trimmed) {
            scope.bound_macro_dirs.clear();
        }
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let toks: Vec<&str> = core.split_whitespace().collect();
    if let Some(&first_raw) = toks.first() {
        let fl = first_raw.trim_end_matches(':').to_ascii_lowercase();
        if matches!(fl.as_str(), "global" | "gl" | "glo" | "glob" | "globa")
            && let Some(&name_tok) = toks.get(1)
        {
            let n = name_tok.trim_end_matches('=');
            if is_valid_stata_ident(n) {
                scope
                    .bound_macro_dirs
                    .remove(&(V3MacroKind::Global, n.to_string()));
            }
        } else if matches!(fl.as_str(), "local" | "loc" | "loca")
            && let Some(&name_tok) = toks.get(1)
        {
            let n = name_tok.trim_end_matches('=');
            if is_valid_stata_ident(n) {
                scope
                    .bound_macro_dirs
                    .remove(&(V3MacroKind::Local, n.to_string()));
            }
        }
    }
    invalidate_v3_scope_on_control_stmt(trimmed, scope, programs_with_cd, programs_with_global);
}

fn resolve_known_cd_dir(cwd: &Path, stage_dir: &Path, raw: &str) -> Option<PathBuf> {
    let norm = raw.trim().replace('\\', "/");
    if norm.is_empty() || norm.starts_with('/') || (norm.len() >= 2 && norm.as_bytes()[1] == b':') {
        return None;
    }
    let mut cur = cwd.to_path_buf();
    for seg in norm.split('/') {
        let s = seg.trim();
        if s.is_empty() || s == "." {
            continue;
        }
        if s == ".." {
            let parent = cur.parent()?;
            if !parent.starts_with(stage_dir) {
                return None;
            }
            cur = parent.to_path_buf();
            continue;
        }
        let next = cur.join(s);
        if is_exact_dir_under(&cur, Path::new(s))
            && !std::fs::symlink_metadata(&next)
                .map(|m| m.file_type().is_symlink())
                .unwrap_or(true)
        {
            cur = next;
        } else {
            return None;
        }
    }
    (cur.starts_with(stage_dir) && cur.is_dir()).then_some(cur)
}

fn line_calls_subscript(stmt: &str) -> bool {
    let trimmed = stmt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
    {
        return false;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let first = core
        .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(first.as_str(), "do" | "run" | "include")
}

fn is_temp_or_output_macro_prefix(inner: &str) -> bool {
    let low = inner.to_ascii_lowercase();
    let name = if let Some(rest) = low.strip_prefix("${") {
        rest.split('}').next().unwrap_or("")
    } else if let Some(rest) = low.strip_prefix('$') {
        rest.split(['/', '\\']).next().unwrap_or("")
    } else if let Some(rest) = low.strip_prefix('`') {
        rest.split('\'').next().unwrap_or("")
    } else {
        return false;
    };
    name.contains("temp")
        || name.contains("tmp")
        || name.contains("out")
        || name.contains("clean")
        || name.contains("deriv")
        || name.contains("interm")
        || name.contains("work")
        || name.contains("proc")
        || name.contains("build")
        || name.contains("result")
        || name.contains("save")
        || name.contains("scratch")
}

/// Scan a `.do` file for any macro reference (`$name`, `${name}`, `` `name' ``) that appears
/// directly concatenated after another macro (`}` / `'`), path separator (`/` / `\`), dot (`.`),
/// or identifier character (`a-zA-Z0-9_`) — proving that macro holds a relative path fragment
/// (e.g. `global raw "/data/raw"` used in `"$root$raw/panel.dta"`) rather than an absolute root.
fn collect_macro_usage_flags_bytes(
    raw_bytes: &[u8],
    concatenated_out: &mut BTreeSet<String>,
    dir_prefix_out: &mut BTreeSet<String>,
) {
    let view = ascii_index_view(raw_bytes);
    let mut in_blk = false;
    let mut in_raw = false;
    for line in view.lines() {
        let t_raw = line.trim();
        if in_raw {
            if t_raw.eq_ignore_ascii_case("end") {
                in_raw = false;
            }
            continue;
        }
        let cleaned = mask_block_comments_same_len(line, &mut in_blk);
        let t = cleaned.trim();
        if t.is_empty() || t.starts_with('*') || t.starts_with("//") {
            continue;
        }
        if opens_raw_end_block_crater(t) {
            in_raw = true;
            continue;
        }
        let code = strip_inline_slash_comment(&cleaned);
        // Check direct `cd`/`chdir`/`adopath +`/`adopath ++` macro operand (e.g. `cd "$root"`).
        for seg in split_top_level_semis(code) {
            let (_, core) = strip_stata_prefixes(seg.trim());
            let core_low = core.to_ascii_lowercase();
            let rhs_opt = if core_low.starts_with("cd ") || core_low.starts_with("chdir ") {
                core.find(char::is_whitespace).map(|k| core[k..].trim())
            } else if core_low.starts_with("adopath ") {
                core.split_whitespace()
                    .nth(2)
                    .filter(|_| matches!(core.split_whitespace().nth(1), Some("+" | "++")))
            } else {
                None
            };
            if let Some(rhs) = rhs_opt {
                let tok = rhs.trim().trim_matches(|c| c == '"' || c == '\'').trim();
                let direct_name = tok
                    .strip_prefix("${")
                    .and_then(|s| s.strip_suffix('}'))
                    .or_else(|| tok.strip_prefix('$'))
                    .or_else(|| tok.strip_prefix('`').and_then(|s| s.strip_suffix('\'')));
                if let Some(name) = direct_name
                    && is_valid_stata_ident(name)
                {
                    dir_prefix_out.insert(name.to_ascii_lowercase());
                }
            }
        }
        let bytes = code.as_bytes();
        let is_concat_prev = |b: u8| {
            b.is_ascii_alphanumeric() || matches!(b, b'_' | b'}' | b'\'' | b'/' | b'\\' | b'.')
        };
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'$' {
                let prev_concat = i > 0 && is_concat_prev(bytes[i - 1]);
                if i + 1 < bytes.len() && bytes[i + 1] == b'{' {
                    if let Some(rel_end) = code[i + 2..].find('}') {
                        let name = &code[i + 2..i + 2 + rel_end];
                        let after_idx = i + 2 + rel_end + 1;
                        if is_valid_stata_ident(name) {
                            if prev_concat {
                                concatenated_out.insert(name.to_ascii_lowercase());
                            } else if after_idx < bytes.len()
                                && matches!(bytes[after_idx], b'/' | b'\\')
                            {
                                dir_prefix_out.insert(name.to_ascii_lowercase());
                            }
                        }
                        i = after_idx;
                        continue;
                    }
                } else {
                    let start = i + 1;
                    let mut end = start;
                    while end < bytes.len()
                        && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                    {
                        end += 1;
                    }
                    if end > start {
                        let name = &code[start..end];
                        if is_valid_stata_ident(name) {
                            if prev_concat {
                                concatenated_out.insert(name.to_ascii_lowercase());
                            } else if end < bytes.len() && matches!(bytes[end], b'/' | b'\\') {
                                dir_prefix_out.insert(name.to_ascii_lowercase());
                            }
                        }
                        i = end;
                        continue;
                    }
                }
            } else if bytes[i] == b'`' && !(i + 1 < bytes.len() && bytes[i + 1] == b'"') {
                let prev_concat = i > 0 && is_concat_prev(bytes[i - 1]);
                let start = i + 1;
                let mut end = start;
                while end < bytes.len()
                    && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_')
                {
                    end += 1;
                }
                if end > start && end < bytes.len() && bytes[end] == b'\'' {
                    let name = &code[start..end];
                    let after_idx = end + 1;
                    if is_valid_stata_ident(name) {
                        if prev_concat {
                            concatenated_out.insert(name.to_ascii_lowercase());
                        } else if after_idx < bytes.len()
                            && matches!(bytes[after_idx], b'/' | b'\\')
                        {
                            dir_prefix_out.insert(name.to_ascii_lowercase());
                        }
                    }
                    i = after_idx;
                    continue;
                }
            }
            i += 1;
        }
    }
}

/// Collect lowercase relative paths and final directory basenames created by `mkdir` statements in
/// a script, returning `(all_mkdir_targets, uncaptured_mkdir_dirs)`:
/// - `all_mkdir_targets` prevents `cd` recovery from redirecting runtime-created folders;
/// - `uncaptured_mkdir_dirs` prevents `CreateOutputDirs` from pre-creating directories that the
///   script creates with plain (non-`capture`) `mkdir`, which would otherwise fail with `r(693)`.
fn collect_mkdir_targets(script_view: &str) -> (BTreeSet<String>, BTreeSet<String>) {
    let mut all_targets = BTreeSet::new();
    let mut uncaptured_dirs = BTreeSet::new();
    let mut in_blk = false;
    let mut in_raw = false;
    let mut semi = false;
    for line in script_view.lines() {
        let t_raw = line.trim();
        if in_raw {
            if t_raw.eq_ignore_ascii_case("end") {
                in_raw = false;
            }
            continue;
        }
        let cleaned = mask_block_comments_same_len(line, &mut in_blk);
        let t = cleaned.trim();
        if t.is_empty() {
            continue;
        }
        if let Some(m) = parse_delimit_directive_crater(t) {
            semi = m;
            continue;
        }
        if !semi && (t.starts_with('*') || t.starts_with("//")) {
            continue;
        }
        let segs: Vec<&str> = if semi {
            split_top_level_semis(&cleaned)
        } else {
            vec![cleaned.as_str()]
        };
        for seg in segs {
            let s = strip_inline_slash_comment(seg).trim();
            if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
                continue;
            }
            if opens_raw_end_block_crater(s) {
                in_raw = true;
                break;
            }
            let (prefix, core) = strip_stata_prefixes(s);
            let Some((kw, rest)) = core.split_once(char::is_whitespace) else {
                continue;
            };
            if !kw.eq_ignore_ascii_case("mkdir") {
                continue;
            }
            let is_captured = prefix
                .split(|c: char| c.is_whitespace() || c == ':')
                .any(|tok| {
                    matches!(
                        tok.to_ascii_lowercase().as_str(),
                        "cap" | "capt" | "captu" | "captur" | "capture"
                    )
                });
            let main = rest.split(',').next().unwrap_or(rest).trim();
            let norm_raw = strip_stata_token_quotes(main).trim().replace('\\', "/");
            let norm = norm_raw.trim_matches('/').to_ascii_lowercase();
            if !norm.is_empty() {
                all_targets.insert(norm.clone());
                if let Some(last) = norm.rsplit('/').next().filter(|seg| !seg.is_empty()) {
                    all_targets.insert(last.to_string());
                }
                if !is_captured {
                    let rel_candidate = strip_leading_macro_slash(&norm_raw)
                        .unwrap_or(norm_raw.as_str())
                        .trim();
                    let rel_stripped = rel_candidate
                        .strip_prefix("./")
                        .or_else(|| rel_candidate.strip_prefix("../"))
                        .unwrap_or(rel_candidate)
                        .trim_matches('/')
                        .to_ascii_lowercase();
                    if !rel_stripped.is_empty() && !has_stata_macro_ref(&rel_stripped) {
                        uncaptured_dirs.insert(rel_stripped);
                    }
                }
            }
        }
    }
    (all_targets, uncaptured_dirs)
}

/// Whether pre-creating `rel_dir` (and its missing parent directories via `create_dir_all`) would
/// collide with an un-captured `mkdir` target in the deposit (causing `r(693)` at runtime).
fn conflicts_with_uncaptured_mkdir(rel_dir: &str, uncaptured: &BTreeSet<String>) -> bool {
    let low = rel_dir.trim().trim_matches('/').to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    let mut prefix = String::new();
    for seg in low.split('/').filter(|s| !s.is_empty()) {
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(seg);
        if uncaptured.contains(&prefix) {
            return true;
        }
    }
    false
}

/// Whether `stmt` (after stripping comments/prefixes) is a `cd`, `chdir`, `do`, `run`, or
/// `include` command that may change the working directory (either directly or inside a callee).
fn line_may_change_cwd(stmt: &str) -> bool {
    let trimmed = stmt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
    {
        return false;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let first = core
        .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    matches!(first.as_str(), "cd" | "chdir" | "do" | "run" | "include")
}

/// Find a single exact byte-span edit `(span_start, span_end, replacement_bytes)` for `cd`/`chdir`,
/// `adopath +`/`++`, or `global`/`local` hardcoded user-path bindings within `stmt` (preserving
/// all surrounding bytes, non-ASCII bytes verbatim, trailing comments, `;` delimiters, and
/// subsequent statements).
#[allow(clippy::too_many_arguments)]
fn find_macro_or_cd_span_edit(
    stmt: &str,
    raw_body: &[u8],
    line_num: usize,
    script_full: &str,
    file_dir: &Path,
    stage_dir: &Path,
    project_root: &Path,
    index: &StageIndex,
    seen_cd_in_script: bool,
    mkdir_targets: &BTreeSet<String>,
    queued_output_dirs: &mut BTreeSet<String>,
    file_rel: &str,
    transforms: &mut Vec<MechanicalTransform>,
    profile: StageProfile,
    v3_scope: &mut V3ScriptScope,
) -> Option<(usize, usize, Vec<u8>)> {
    let unique_subdirs = &index.unique_subdirs;
    let unique_two_seg_subdirs = &index.unique_two_seg_subdirs;
    let written_basenames = &index.written_basenames;
    let lead_ws = stmt.len() - stmt.trim_start().len();
    let trimmed = stmt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
    {
        return None;
    }
    let (prefix, core) = strip_stata_prefixes(trimmed);
    let core_offset = lead_ws + prefix.len();
    let core_low = core.to_ascii_lowercase();

    // 1. `cd "..."` or `chdir "..."`
    if core_low.starts_with("cd ") || core_low.starts_with("chdir ") {
        let kw_len = core.find(char::is_whitespace)?;
        let (rhs_s, rhs_e, quoted) =
            find_path_rhs_span_for_profile(stmt, core_offset + kw_len, profile)?;
        let raw_inner = strip_rhs_quotes(&raw_body[rhs_s..rhs_e], quoted);
        let inner = decode_raw_path_text(raw_inner);
        if has_stata_macro_ref(&inner) {
            // Under V3, if the leading macro has a known directory binding and `<base>/<suffix>`
            // already exists verbatim, leave `cd` intact and update `known_cwd` directly.
            if profile == StageProfile::V3 {
                let norm_str = inner.replace('\\', "/");
                if let Some(mref) = extract_leading_macro_ref(&norm_str)
                    && let Some(macro_base) = v3_scope.bound_macro_dirs.get(&mref).cloned()
                {
                    if let Some(suffix_raw) = strip_leading_macro_slash(&norm_str) {
                        let suffix = suffix_raw.trim().trim_matches('/');
                        if !suffix.is_empty() && !has_stata_macro_ref(suffix) {
                            if let Some(exact) =
                                resolve_known_cd_dir(&macro_base, stage_dir, suffix)
                            {
                                v3_scope.known_cwd = v3_scope.unconditional.then_some(exact);
                                if let Some(norm) =
                                    normalize_windows_path_separators_bytes(raw_inner)
                                {
                                    transforms.push(MechanicalTransform::NormalizeSeparators {
                                        file: file_rel.to_string(),
                                        line: line_num,
                                        from: inner,
                                        to: decode_raw_path_text(&norm),
                                    });
                                    return Some((rhs_s, rhs_e, quote_raw_bytes(&norm)));
                                }
                                return None;
                            }
                            if let Some(ci) =
                                resolve_dir_case_insensitive(&macro_base, stage_dir, suffix)
                            {
                                v3_scope.known_cwd = v3_scope.unconditional.then(|| ci.clone());
                                transforms.push(MechanicalTransform::BindRootPath {
                                    file: file_rel.to_string(),
                                    line: line_num,
                                    from: inner,
                                    to: relativize_stage_path(&ci, stage_dir),
                                });
                                return Some((rhs_s, rhs_e, quote_path_bytes(&ci)));
                            }
                        }
                    } else {
                        v3_scope.known_cwd = v3_scope.unconditional.then_some(macro_base);
                        return None;
                    }
                }
            }
            // Macro-composed `cd` recovery (e.g. `cd "$root/Data/Clean"` -> `<stage>/data/clean`
            // on case-sensitive Linux or flattened Dataverse deposits). Strictly disabled once an
            // earlier `cd`/`do`/`run`/`include` has run in this script.
            let norm_str = inner.replace('\\', "/");
            if !seen_cd_in_script && let Some(suffix_raw) = strip_leading_macro_slash(&norm_str) {
                let suffix = suffix_raw.trim().trim_matches('/');
                if !suffix.is_empty()
                    && !has_stata_macro_ref(suffix)
                    && !is_exact_dir_under(project_root, Path::new(suffix))
                {
                    let segs: Vec<&str> = suffix
                        .split('/')
                        .filter(|s| !s.is_empty() && *s != ".")
                        .collect();
                    let last_low = segs.last().map(|s| s.to_ascii_lowercase());
                    let suffix_low = suffix.to_ascii_lowercase();
                    let created_by_mkdir = mkdir_targets.contains(&suffix_low)
                        || last_low
                            .as_deref()
                            .is_some_and(|l| mkdir_targets.contains(l));
                    let resolved_macro_cd = if created_by_mkdir {
                        None
                    } else {
                        resolve_dir_case_insensitive(project_root, stage_dir, suffix)
                            .or_else(|| {
                                if segs.len() >= 2 {
                                    let two_key = format!(
                                        "{}/{}",
                                        segs[segs.len() - 2].to_ascii_lowercase(),
                                        segs[segs.len() - 1].to_ascii_lowercase()
                                    );
                                    unique_two_seg_subdirs.get(&two_key).cloned()
                                } else {
                                    None
                                }
                            })
                            .or_else(|| {
                                let last = last_low.as_deref()?;
                                if !is_output_or_work_dir_name(last) {
                                    unique_subdirs.get(last).cloned()
                                } else {
                                    None
                                }
                            })
                            .or_else(|| {
                                if project_root == stage_dir {
                                    return None;
                                }
                                let last = last_low.as_deref()?;
                                if project_root
                                    .file_name()
                                    .and_then(|s| s.to_str())
                                    .is_some_and(|n| n.eq_ignore_ascii_case(last))
                                {
                                    Some(project_root.to_path_buf())
                                } else {
                                    None
                                }
                            })
                            .or_else(|| {
                                let last = last_low.as_deref()?;
                                if !index.has_any_subdir_in_project_root
                                    && is_flattened_container_subdir(last)
                                {
                                    Some(project_root.to_path_buf())
                                } else {
                                    None
                                }
                            })
                    };
                    if let Some(target) = resolved_macro_cd {
                        if profile == StageProfile::V3 {
                            v3_scope.known_cwd = v3_scope.unconditional.then(|| target.clone());
                        }
                        transforms.push(MechanicalTransform::BindRootPath {
                            file: file_rel.to_string(),
                            line: line_num,
                            from: inner,
                            to: relativize_stage_path(&target, stage_dir),
                        });
                        return Some((rhs_s, rhs_e, quote_path_bytes(&target)));
                    }
                }
            }
            if profile == StageProfile::V3 {
                v3_scope.known_cwd = None;
            }
            if let Some(norm) = normalize_windows_path_separators_bytes(raw_inner) {
                transforms.push(MechanicalTransform::NormalizeSeparators {
                    file: file_rel.to_string(),
                    line: line_num,
                    from: inner,
                    to: decode_raw_path_text(&norm),
                });
                return Some((rhs_s, rhs_e, quote_raw_bytes(&norm)));
            }
            return None;
        }
        if contains_hardcoded_user_path_for_profile(&inner, profile)
            || is_placeholder_root_path(&inner)
        {
            let target = bind_hardcoded_dir_target_for_profile(
                &inner,
                stage_dir,
                project_root,
                unique_subdirs,
                unique_two_seg_subdirs,
                queued_output_dirs,
                profile,
            );
            if profile == StageProfile::V3 {
                v3_scope.known_cwd = v3_scope.unconditional.then(|| target.clone());
            }
            transforms.push(MechanicalTransform::BindRootPath {
                file: file_rel.to_string(),
                line: line_num,
                from: inner,
                to: relativize_stage_path(&target, stage_dir),
            });
            return Some((rhs_s, rhs_e, quote_path_bytes(&target)));
        }
        // Multi-segment & single-segment relative `cd` case-insensitive / root-relative recovery
        // on Linux (e.g. `cd "Data/Clean"` -> `data/clean`, `cd "../Data"` -> `<stage>/data`).
        // Strictly disabled once an earlier `cd` has run in this script (since CWD has changed)
        // or when the target directory is created at runtime by `mkdir`.
        let norm_rel = inner.replace('\\', "/");
        let trimmed_rel = norm_rel.trim().trim_end_matches('/');
        let trimmed_rel_low = trimmed_rel.to_ascii_lowercase();
        let rel_segs: Vec<&str> = trimmed_rel
            .split('/')
            .filter(|s| !s.is_empty() && *s != "." && *s != "..")
            .collect();
        let rel_last_low = rel_segs.last().map(|s| s.to_ascii_lowercase());
        let rel_created_by_mkdir = mkdir_targets.contains(&trimmed_rel_low)
            || rel_last_low
                .as_deref()
                .is_some_and(|l| mkdir_targets.contains(l));
        if !seen_cd_in_script
            && !rel_created_by_mkdir
            && !trimmed_rel.is_empty()
            && !trimmed_rel.starts_with('/')
            && trimmed_rel != "."
            && trimmed_rel != ".."
            && !is_exact_dir_under(file_dir, Path::new(trimmed_rel))
            && !is_exact_dir_under(project_root, Path::new(trimmed_rel))
        {
            let segs = rel_segs;
            let recovered = resolve_dir_case_insensitive(file_dir, stage_dir, trimmed_rel)
                .or_else(|| resolve_dir_case_insensitive(project_root, stage_dir, trimmed_rel))
                .or_else(|| {
                    if segs.len() >= 2 {
                        let two_key = format!(
                            "{}/{}",
                            segs[segs.len() - 2].to_ascii_lowercase(),
                            segs[segs.len() - 1].to_ascii_lowercase()
                        );
                        unique_two_seg_subdirs.get(&two_key).cloned()
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    if segs.len() == 1 {
                        let last = segs[0].to_ascii_lowercase();
                        if !is_output_or_work_dir_name(&last) {
                            unique_subdirs.get(&last).cloned()
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                })
                .or_else(|| {
                    if !index.has_any_subdir_in_project_root
                        && segs.len() == 1
                        && is_flattened_container_subdir(&segs[0].to_ascii_lowercase())
                    {
                        Some(project_root.to_path_buf())
                    } else {
                        None
                    }
                });
            if let Some(found) = recovered {
                if profile == StageProfile::V3 {
                    v3_scope.known_cwd = v3_scope.unconditional.then(|| found.clone());
                }
                transforms.push(MechanicalTransform::BindRootPath {
                    file: file_rel.to_string(),
                    line: line_num,
                    from: inner,
                    to: relativize_stage_path(&found, stage_dir),
                });
                return Some((rhs_s, rhs_e, quote_path_bytes(&found)));
            }
        }
        if profile == StageProfile::V3 {
            v3_scope.known_cwd = if v3_scope.unconditional {
                v3_scope
                    .known_cwd
                    .as_deref()
                    .and_then(|cwd| resolve_known_cd_dir(cwd, stage_dir, &inner))
            } else {
                None
            };
        }
        if let Some(norm) = normalize_windows_path_separators_bytes(raw_inner) {
            transforms.push(MechanicalTransform::NormalizeSeparators {
                file: file_rel.to_string(),
                line: line_num,
                from: inner,
                to: decode_raw_path_text(&norm),
            });
            return Some((rhs_s, rhs_e, quote_raw_bytes(&norm)));
        }
        return None;
    }

    // 1b. `adopath ++ "..."` or `adopath + "..."` with hardcoded author path.
    if core_low.starts_with("adopath ") {
        let kw_len = core.find(char::is_whitespace)?;
        let mut pos = core_offset + kw_len;
        let bytes = stmt.as_bytes();
        while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let op_start = pos;
        while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() {
            pos += 1;
        }
        let op = &stmt[op_start..pos];
        if !matches!(op, "+" | "++") {
            return None;
        }
        let (rhs_s, rhs_e, quoted) = find_path_rhs_span_for_profile(stmt, pos, profile)?;
        let raw_inner = strip_rhs_quotes(&raw_body[rhs_s..rhs_e], quoted);
        let inner = decode_raw_path_text(raw_inner);
        if !has_stata_macro_ref(&inner) {
            if contains_hardcoded_user_path_for_profile(&inner, profile)
                || (profile == StageProfile::V3 && is_placeholder_root_path(&inner))
            {
                let target = bind_hardcoded_dir_target_for_profile(
                    &inner,
                    stage_dir,
                    project_root,
                    unique_subdirs,
                    unique_two_seg_subdirs,
                    queued_output_dirs,
                    profile,
                );
                transforms.push(MechanicalTransform::BindRootPath {
                    file: file_rel.to_string(),
                    line: line_num,
                    from: inner,
                    to: relativize_stage_path(&target, stage_dir),
                });
                return Some((rhs_s, rhs_e, quote_path_bytes(&target)));
            }
            if profile == StageProfile::V3
                && let Some(cwd) = v3_scope.known_cwd.as_deref()
            {
                let norm_rel = inner.replace('\\', "/");
                let trimmed_rel = norm_rel.trim().trim_end_matches('/');
                if !trimmed_rel.is_empty()
                    && !trimmed_rel.starts_with('/')
                    && trimmed_rel != "."
                    && trimmed_rel != ".."
                    && !is_exact_dir_under(cwd, Path::new(trimmed_rel))
                    && let Some(found) = resolve_dir_case_insensitive(cwd, stage_dir, trimmed_rel)
                {
                    transforms.push(MechanicalTransform::BindRootPath {
                        file: file_rel.to_string(),
                        line: line_num,
                        from: inner,
                        to: relativize_stage_path(&found, stage_dir),
                    });
                    return Some((rhs_s, rhs_e, quote_path_bytes(&found)));
                }
            }
        }
        return None;
    }

    // 2. `global`/`gl`/`local`/`loc` macro binding a hardcoded/placeholder user path literal,
    //    or normalizing Windows backslashes inside `$root\subdir` directory macros.
    let bytes = stmt.as_bytes();
    let kw_len = core.find(char::is_whitespace)?;
    let kw = core[..kw_len].to_ascii_lowercase();
    let is_global = matches!(kw.as_str(), "global" | "gl" | "glo" | "glob" | "globa");
    let is_local = matches!(kw.as_str(), "local" | "loc" | "loca");
    if !is_global && !is_local {
        return None;
    }
    let mut pos = core_offset + kw_len;
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let var_start = pos;
    while pos < bytes.len() && !bytes[pos].is_ascii_whitespace() && bytes[pos] != b'=' {
        pos += 1;
    }
    let var_clean = &stmt[var_start..pos];
    if !is_valid_stata_ident(var_clean) {
        return None;
    }
    let var_low = var_clean.to_ascii_lowercase();
    let v3_macro_key = (
        if is_global {
            V3MacroKind::Global
        } else {
            V3MacroKind::Local
        },
        var_clean.to_string(),
    );
    // Invalidate any prior V3 directory binding for `(kind, exact_name)` immediately; it will
    // only be re-populated below if this assignment resolves unconditionally to a known stage dir.
    if profile == StageProfile::V3 {
        v3_scope.bound_macro_dirs.remove(&v3_macro_key);
    }
    while pos < bytes.len() && bytes[pos].is_ascii_whitespace() {
        pos += 1;
    }
    let has_eq = pos < bytes.len() && bytes[pos] == b'=';
    if has_eq {
        pos += 1;
    }
    let (rhs_s, rhs_e, quoted) = find_path_rhs_span_for_profile(stmt, pos, profile)?;
    // Require that nothing non-comment follows the RHS literal (so expressions like
    // `local x = strpos(s, "/Users/...")` or `local x = "/Users/a" + b` are never rewritten).
    let after_rhs = stmt[rhs_e..].trim();
    if !after_rhs.is_empty() && !after_rhs.starts_with("//") && !after_rhs.starts_with("/*") {
        return None;
    }
    if has_eq && !quoted {
        return None;
    }
    let raw_inner = strip_rhs_quotes(&raw_body[rhs_s..rhs_e], quoted);
    if raw_inner.is_empty() {
        return None;
    }
    let inner = decode_raw_path_text(raw_inner);
    if !quoted && (inner.contains('(') || inner.contains(')')) {
        return None;
    }

    // Normalize Windows backslashes AND (under V3) case-mismatched literal subdirs inside quoted
    // macro-composed path macros ONLY when the leading macro has a verified directory binding in
    // `v3_scope.bound_macro_dirs` (keyed by exact kind + case; never guessing `$root == project_root`).
    if has_stata_macro_ref(&inner) {
        if profile == StageProfile::V3 && quoted && has_macro_path_sep(raw_inner) {
            let norm_str = inner.replace('\\', "/");
            if let Some(leading_ref) = extract_leading_macro_ref(&norm_str)
                && let Some(macro_base) = v3_scope.bound_macro_dirs.get(&leading_ref).cloned()
                && let Some(suffix_raw) = strip_leading_macro_slash(&norm_str)
            {
                let prefix_len = norm_str.len().saturating_sub(suffix_raw.len());
                let leading_prefix = &norm_str[..prefix_len];
                let trailing_slash = suffix_raw.ends_with('/');
                let suffix = suffix_raw.trim().trim_matches('/');
                let suffix_low = suffix.to_ascii_lowercase();
                if !suffix.is_empty() && !has_stata_macro_ref(suffix) {
                    if let Some(exact_dir) = resolve_known_cd_dir(&macro_base, stage_dir, suffix) {
                        if v3_scope.unconditional {
                            v3_scope
                                .bound_macro_dirs
                                .insert(v3_macro_key.clone(), exact_dir);
                        }
                    } else if !mkdir_targets.contains(&suffix_low)
                        && let Some(found) =
                            resolve_dir_case_insensitive(&macro_base, stage_dir, suffix)
                        && let Ok(rel_found) = found.strip_prefix(&macro_base)
                    {
                        let rel_str = rel_found.to_string_lossy().replace('\\', "/");
                        if rel_str.eq_ignore_ascii_case(suffix) && rel_str != suffix {
                            if v3_scope.unconditional {
                                v3_scope
                                    .bound_macro_dirs
                                    .insert(v3_macro_key.clone(), found);
                            }
                            let mut fixed = format!("{leading_prefix}{rel_str}");
                            if trailing_slash && !fixed.ends_with('/') {
                                fixed.push('/');
                            }
                            transforms.push(MechanicalTransform::BindRootPath {
                                file: file_rel.to_string(),
                                line: line_num,
                                from: inner,
                                to: fixed.clone(),
                            });
                            return Some((rhs_s, rhs_e, quote_raw_bytes(fixed.as_bytes())));
                        }
                    }
                }
            }
        }
        if quoted
            && has_macro_path_sep(raw_inner)
            && let Some(norm) = normalize_windows_path_separators_bytes(raw_inner)
        {
            transforms.push(MechanicalTransform::NormalizeSeparators {
                file: file_rel.to_string(),
                line: line_num,
                from: inner,
                to: decode_raw_path_text(&norm),
            });
            return Some((rhs_s, rhs_e, quote_raw_bytes(&norm)));
        }
        return None;
    }

    let is_bindable_root = contains_hardcoded_user_path_for_profile(&inner, profile)
        || (is_path_macro_name(var_clean)
            && index.dir_prefix_macro_names.contains(&var_low)
            && is_placeholder_root_path(&inner));
    if !is_bindable_root {
        return None;
    }
    // Never rebind a macro that is concatenated after another macro/path segment (e.g.
    // `global raw "/data/raw"` used in `"$root$raw/panel.dta"` or `local sub "/work/stage1/"`
    // used in `"$root`sub'panel.dta"`), since it holds a relative suffix fragment rather than
    // a standalone author root path.
    if index.concatenated_macro_names.contains(&var_low) {
        return None;
    }

    if is_file_like_path(&inner) {
        let base_bytes = raw_inner
            .rsplit(|&b| b == b'/' || b == b'\\')
            .next()
            .unwrap_or(b"");
        let base_str = decode_raw_path_text(base_bytes).trim().to_string();
        let base_low = base_str.to_ascii_lowercase();
        if !written_basenames.contains(&base_low)
            && let Some(found) = lookup_unique_file(&inner, index, None)
        {
            transforms.push(MechanicalTransform::RebindUniqueBasename {
                file: file_rel.to_string(),
                line: line_num,
                from: inner,
                to: relativize_stage_path(&found, stage_dir),
            });
            return Some((rhs_s, rhs_e, quote_path_bytes(&found)));
        }
        if is_output_file_ext(&inner) && !base_bytes.is_empty() {
            let parent_part = inner.rsplit_once(['/', '\\']).map(|(p, _)| p).unwrap_or("");
            let target_dir = bind_hardcoded_dir_target_for_profile(
                parent_part,
                stage_dir,
                project_root,
                unique_subdirs,
                unique_two_seg_subdirs,
                queued_output_dirs,
                profile,
            );
            let target_file = join_raw_basename(&target_dir, base_bytes);
            transforms.push(MechanicalTransform::BindRootPath {
                file: file_rel.to_string(),
                line: line_num,
                from: inner,
                to: relativize_stage_path(&target_file, stage_dir),
            });
            return Some((rhs_s, rhs_e, quote_path_bytes(&target_file)));
        }
        return None;
    }

    let target = bind_hardcoded_dir_target_for_profile(
        &inner,
        stage_dir,
        project_root,
        unique_subdirs,
        unique_two_seg_subdirs,
        queued_output_dirs,
        profile,
    );
    if profile == StageProfile::V3 && v3_scope.unconditional {
        v3_scope
            .bound_macro_dirs
            .insert(v3_macro_key, target.clone());
    }
    let mut rendered_bytes = {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            target.as_os_str().as_bytes().to_vec()
        }
        #[cfg(not(unix))]
        {
            target.display().to_string().into_bytes()
        }
    };
    let mut prov_to = relativize_stage_path(&target, stage_dir);
    if macro_needs_trailing_slash(script_full, var_clean, &inner)
        && rendered_bytes.last() != Some(&b'/')
    {
        rendered_bytes.push(b'/');
        if !prov_to.ends_with('/') {
            prov_to.push('/');
        }
    }
    transforms.push(MechanicalTransform::BindRootPath {
        file: file_rel.to_string(),
        line: line_num,
        from: inner,
        to: prov_to,
    });
    Some((rhs_s, rhs_e, quote_raw_bytes(&rendered_bytes)))
}

fn path_exists_in_dir(raw: &str, base: &Path, default_ext: Option<&str>) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let p = Path::new(&normalized);
    let candidate = if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    };
    if candidate.is_file() && exact_spelling_under(base, p) {
        return Some(candidate);
    }
    if let Some(ext) = default_ext
        && !normalized.to_ascii_lowercase().ends_with(ext)
    {
        let with_ext_raw = format!("{normalized}{ext}");
        let with_ext = PathBuf::from(format!("{}{ext}", candidate.display()));
        if with_ext.is_file() && exact_spelling_under(base, Path::new(&with_ext_raw)) {
            return Some(with_ext);
        }
    }
    None
}

fn path_exists_relative(
    raw: &str,
    file_dir: &Path,
    _project_root: &Path,
    default_ext: Option<&str>,
) -> bool {
    path_exists_in_dir(raw, file_dir, default_ext).is_some()
}

/// Look up a unique shipped file inside `index`, preferring exact 2-segment suffix disambiguation
/// (`raw/data.dta` vs `clean/data.dta`) before falling back to unique 1-segment basename lookup.
fn lookup_unique_file(
    raw_path: &str,
    index: &StageIndex,
    default_ext: Option<&str>,
) -> Option<PathBuf> {
    let segs: Vec<&str> = raw_path
        .trim()
        .split(['/', '\\'])
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != ".")
        .collect();
    let &base = segs.last()?;
    if base.is_empty() || base == "." || base == ".." || has_stata_macro_ref(base) {
        return None;
    }
    let base_low = base.to_ascii_lowercase();
    if segs.len() >= 2 {
        let parent = segs[segs.len() - 2];
        if !parent.is_empty() && parent != ".." && !has_stata_macro_ref(parent) {
            let parent_low = parent.to_ascii_lowercase();
            let two_key = format!("{parent_low}/{base_low}");
            if let Some(hit) = index.unique_two_seg_files.get(&two_key) {
                return Some(hit.clone());
            }
            if let Some(ext) = default_ext
                && !base_low.ends_with(ext)
                && let Some(hit) = index
                    .unique_two_seg_files
                    .get(&format!("{parent_low}/{base_low}{ext}"))
            {
                return Some(hit.clone());
            }
        }
    }
    if let Some(hit) = index.unique_files.get(&base_low) {
        return Some(hit.clone());
    }
    if let Some(ext) = default_ext
        && !base_low.ends_with(ext)
        && let Some(hit) = index.unique_files.get(&format!("{base_low}{ext}"))
    {
        return Some(hit.clone());
    }
    None
}

fn target_basename_is_written(
    raw_path: &str,
    written_basenames: &BTreeSet<String>,
    default_ext: Option<&str>,
) -> bool {
    let base = raw_path
        .trim()
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    if base.is_empty() {
        return false;
    }
    if written_basenames.contains(&base) {
        return true;
    }
    if let Some(ext) = default_ext
        && !base.ends_with(ext)
        && written_basenames.contains(&format!("{base}{ext}"))
    {
        return true;
    }
    false
}

/// Find a single exact byte-span edit `(span_start, span_end, replacement_bytes)` for the primary
/// syntactic file-path operand of an input/output Stata command (preserving non-ASCII bytes
/// verbatim, never touching `if`/`in` filter literals, options, trailing comments, or `;`
/// delimiters, and never redirecting a basename written by a deposit script).
#[allow(clippy::too_many_arguments)]
fn find_file_path_span_edit(
    stmt: &str,
    raw_body: &[u8],
    line_num: usize,
    file_rel: &str,
    file_dir: &Path,
    stage_dir: &Path,
    project_root: &Path,
    index: &StageIndex,
    queued_output_dirs: &mut BTreeSet<String>,
    transforms: &mut Vec<MechanicalTransform>,
    profile: StageProfile,
    v3_scope: &V3ScriptScope,
) -> Option<(usize, usize, Vec<u8>)> {
    let unique_subdirs = &index.unique_subdirs;
    let unique_two_seg_subdirs = &index.unique_two_seg_subdirs;
    let written_basenames = &index.written_basenames;
    let trimmed = stmt.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('*')
        || trimmed.starts_with("//")
        || trimmed.starts_with("/*")
    {
        return None;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let first_word = core
        .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let canonical = super::census::canonicalize_command(&first_word);

    let (is_input_cmd, is_data_read_cmd, default_ext): (bool, bool, Option<&str>) =
        match canonical.as_str() {
            "use" | "merge" | "append" => (true, true, Some(".dta")),
            "use13" | "joinby" if profile == StageProfile::V3 => (true, true, Some(".dta")),
            "do" | "include" | "run" => (true, false, Some(".do")),
            "import" | "insheet" | "infile" | "infix" | "fdause" | "xmluse" => (true, true, None),
            _ => (false, false, None),
        };
    let is_output_cmd = matches!(
        canonical.as_str(),
        "save"
            | "saveold"
            | "export"
            | "outsheet"
            | "esttab"
            | "estout"
            | "outreg2"
            | "outreg"
            | "graph"
            | "log"
            | "file"
            | "putexcel"
            | "putdocx"
            | "putpdf"
            | "asdoc"
            | "tabout"
            | "texsave"
    );

    if !is_input_cmd && !is_output_cmd {
        return None;
    }

    let (ts, te, quoted) = extract_cmd_path_operand_span(stmt, &canonical)?;
    let raw_tok = &raw_body[ts..te];
    let raw_inner = if quoted && raw_tok.starts_with(b"`\"") && raw_tok.ends_with(b"\"'") {
        &raw_tok[2..raw_tok.len() - 2]
    } else if quoted && raw_tok.starts_with(b"\"") && raw_tok.ends_with(b"\"") {
        &raw_tok[1..raw_tok.len() - 1]
    } else {
        raw_tok
    };
    if raw_inner.is_empty() {
        return None;
    }
    let inner = decode_raw_path_text(raw_inner);

    if !has_stata_macro_ref(&inner) {
        if is_input_cmd {
            // For unquoted single-word tokens (no `/` or `\` and no known extension), require a
            // real path signal so bare variable names are never misread as files.
            if !quoted {
                let low = inner.to_ascii_lowercase();
                let looks_like_path = inner.contains('/')
                    || inner.contains('\\')
                    || low.ends_with(".dta")
                    || low.ends_with(".do")
                    || low.ends_with(".csv")
                    || low.ends_with(".txt")
                    || low.ends_with(".tsv")
                    || low.ends_with(".tab")
                    || low.ends_with(".xlsx")
                    || low.ends_with(".xls");
                if !looks_like_path {
                    return None;
                }
            }
            let exists_at_v3_cwd = profile == StageProfile::V3
                && v3_scope
                    .known_cwd
                    .as_deref()
                    .is_some_and(|cwd| path_exists_in_dir(&inner, cwd, default_ext).is_some());
            if !exists_at_v3_cwd
                && !path_exists_relative(&inner, file_dir, project_root, default_ext)
                && !target_basename_is_written(&inner, written_basenames, default_ext)
            {
                // Under V3:
                // - After an explicit `cd` (`cwd != initial_cwd`), resolve CI against `cwd` BEFORE
                //   consulting `project_root`.
                // - Before any `cd` (`cwd == initial_cwd`, e.g. entry in `code/run.do`), check
                //   exact `project_root` FIRST (100% V2 parity), then CI against `cwd`, then CI
                //   against `project_root`, then `lookup_unique_file`.
                // - When CWD is unknown (`None`), skip V3 CI fallback completely.
                let target_opt = if profile == StageProfile::V3 {
                    let moved_cwd =
                        v3_scope.known_cwd.is_some() && v3_scope.known_cwd != v3_scope.initial_cwd;
                    if moved_cwd {
                        v3_scope
                            .known_cwd
                            .as_deref()
                            .and_then(|cwd| {
                                resolve_file_case_insensitive(cwd, stage_dir, &inner, default_ext)
                            })
                            .or_else(|| path_exists_in_dir(&inner, project_root, default_ext))
                            .or_else(|| {
                                resolve_file_case_insensitive(
                                    project_root,
                                    stage_dir,
                                    &inner,
                                    default_ext,
                                )
                            })
                            .or_else(|| lookup_unique_file(&inner, index, default_ext))
                    } else {
                        path_exists_in_dir(&inner, project_root, default_ext)
                            .or_else(|| {
                                v3_scope.known_cwd.as_deref().and_then(|cwd| {
                                    resolve_file_case_insensitive(
                                        cwd,
                                        stage_dir,
                                        &inner,
                                        default_ext,
                                    )
                                })
                            })
                            .or_else(|| {
                                v3_scope.known_cwd.as_deref().and_then(|_| {
                                    resolve_file_case_insensitive(
                                        project_root,
                                        stage_dir,
                                        &inner,
                                        default_ext,
                                    )
                                })
                            })
                            .or_else(|| lookup_unique_file(&inner, index, default_ext))
                    }
                } else {
                    path_exists_in_dir(&inner, project_root, default_ext)
                        .or_else(|| lookup_unique_file(&inner, index, default_ext))
                };
                if let Some(target) = target_opt {
                    transforms.push(MechanicalTransform::RebindUniqueBasename {
                        file: file_rel.to_string(),
                        line: line_num,
                        from: inner,
                        to: relativize_stage_path(&target, stage_dir),
                    });
                    return Some((ts, te, quote_path_bytes(&target)));
                }
            }
        } else if is_output_cmd && contains_hardcoded_user_path_for_profile(&inner, profile) {
            let base_bytes = raw_inner
                .rsplit(|&b| b == b'/' || b == b'\\')
                .next()
                .unwrap_or(b"");
            let base_trimmed = base_bytes.trim_ascii();
            if !base_trimmed.is_empty() && base_trimmed != b"." && base_trimmed != b".." {
                let parent_part = inner.rsplit_once(['/', '\\']).map(|(p, _)| p).unwrap_or("");
                let target_dir = bind_hardcoded_dir_target_for_profile(
                    parent_part,
                    stage_dir,
                    project_root,
                    unique_subdirs,
                    unique_two_seg_subdirs,
                    queued_output_dirs,
                    profile,
                );
                let target_file = join_raw_basename(&target_dir, base_trimmed);
                transforms.push(MechanicalTransform::RebindUniqueBasename {
                    file: file_rel.to_string(),
                    line: line_num,
                    from: inner,
                    to: relativize_stage_path(&target_file, stage_dir),
                });
                return Some((ts, te, quote_path_bytes(&target_file)));
            }
        }
        if let Some(norm) = normalize_windows_path_separators_bytes(raw_inner) {
            transforms.push(MechanicalTransform::NormalizeSeparators {
                file: file_rel.to_string(),
                line: line_num,
                from: inner,
                to: decode_raw_path_text(&norm),
            });
            return Some((ts, te, quote_raw_bytes(&norm)));
        }
        return None;
    }

    // Macro-prefixed path operand (`"$data\FinalData"`, `"${raw}/foo.csv"`, or `"$clean/panel.dta"`).
    // Strictly refuse rebinding whenever the final filename segment contains ANY macro reference
    // (preserving dynamic basenames like `wave_${year}_panel.dta` and `$data/`c'panel.dta`).
    // For data-read commands (`use`/`merge`/`append`/`import`/etc.), relax
    // `is_temp_or_output_macro_prefix` ONLY when NO script in the deposit writes any file under
    // that macro prefix AND the target basename is not written by any script.
    if is_input_cmd {
        let tail = inner.rsplit(['/', '\\']).next().unwrap_or("").trim();
        if !tail.is_empty() && !has_stata_macro_ref(tail) {
            let leading_macro = extract_leading_macro_name(&inner);
            let dynamic_pfx_written = leading_macro
                .as_ref()
                .is_some_and(|m| index.dynamic_written_macro_prefixes.contains(m));
            let prefix_is_written = leading_macro
                .as_ref()
                .is_some_and(|m| index.written_macro_prefixes.contains(m));
            let macro_prefix_ok = !dynamic_pfx_written
                && (!is_temp_or_output_macro_prefix(&inner)
                    || (is_data_read_cmd && !prefix_is_written));
            if macro_prefix_ok && !target_basename_is_written(tail, written_basenames, default_ext)
            {
                // Under V3, if the leading macro has a verified directory binding in
                // `v3_scope.bound_macro_dirs`, check exact existence under THAT base first (so
                // valid `$root/Data/panel.dta` under `analysis/` is never hijacked to `data/`),
                // then case-insensitively under THAT base, before falling back to unique lookup.
                let mut macro_exact_exists = false;
                let mut macro_ci_hit: Option<PathBuf> = None;
                if profile == StageProfile::V3
                    && let Some(mref) = extract_leading_macro_ref(&inner)
                    && let Some(macro_base) = v3_scope.bound_macro_dirs.get(&mref)
                {
                    let norm_str = inner.replace('\\', "/");
                    if let Some(suffix) = strip_leading_macro_slash(&norm_str)
                        && !suffix.is_empty()
                        && !has_stata_macro_ref(suffix)
                    {
                        if path_exists_in_dir(suffix, macro_base, default_ext).is_some() {
                            macro_exact_exists = true;
                        } else {
                            macro_ci_hit = resolve_file_case_insensitive(
                                macro_base,
                                stage_dir,
                                suffix,
                                default_ext,
                            );
                        }
                    }
                }
                let target_opt = if macro_exact_exists {
                    None
                } else {
                    macro_ci_hit.or_else(|| lookup_unique_file(inner.as_str(), index, default_ext))
                };
                if let Some(target) = target_opt {
                    transforms.push(MechanicalTransform::RebindUniqueBasename {
                        file: file_rel.to_string(),
                        line: line_num,
                        from: inner,
                        to: relativize_stage_path(&target, stage_dir),
                    });
                    return Some((ts, te, quote_path_bytes(&target)));
                }
            }
        }
    }
    if let Some(norm) = normalize_windows_path_separators_bytes(raw_inner) {
        transforms.push(MechanicalTransform::NormalizeSeparators {
            file: file_rel.to_string(),
            line: line_num,
            from: inner,
            to: decode_raw_path_text(&norm),
        });
        return Some((ts, te, quote_raw_bytes(&norm)));
    }
    None
}

/// Scan a script for referenced relative output subdirectories ONLY inside actual path operands
/// of directory/output commands (`cd`, `chdir`, `save`, `export`, `outsheet`, `graph`, `log`,
/// `esttab`, `outreg2`, `putexcel`, `putdocx`, `putpdf`, `file open`, `postfile`, or
/// path-separator macro bindings) — never on trailing comments, `file write` text, `direxists()`,
/// or raw/comment blocks.
fn collect_referenced_output_dirs(script: &str, out: &mut BTreeSet<String>) {
    const KNOWN_SUBDIRS: &[&str] = &[
        "output",
        "outputs",
        "tables",
        "table",
        "figures",
        "figure",
        "figs",
        "fig",
        "graphs",
        "graph",
        "logs",
        "log",
        "temp",
        "tmp",
        "results",
        "result",
        "out",
        "charts",
        "output/tables",
        "output/figures",
        "output/logs",
        "output/temp",
        "results/tables",
        "results/figures",
        "data/temp",
        "data/clean",
        "data/derived",
        "data/intermediate",
    ];
    let mut record_operand_dirs = |operand: &str, is_dir_operand: bool| {
        let norm = strip_stata_token_quotes(operand.trim())
            .trim()
            .replace('\\', "/");
        if norm.is_empty() {
            return;
        }
        let low = norm.to_ascii_lowercase();
        for &dir in KNOWN_SUBDIRS {
            let pat_slash = format!("/{dir}/");
            let pat_start = format!("{dir}/");
            let pat_end = format!("/{dir}");
            let matched = low.contains(&pat_slash)
                || low.starts_with(&pat_start)
                || (is_dir_operand && (low == dir || low.ends_with(&pat_end)));
            if matched {
                out.insert(dir.to_string());
            }
        }
        // Extract dynamic relative subdirectories referenced after a root macro
        // (e.g. `cd "$root/output_tables"`, `log using "$root/logfile/a.log"`).
        if let Some(after_macro) = strip_leading_macro_slash(&norm) {
            let candidate = if is_dir_operand {
                after_macro.trim_end_matches('/')
            } else {
                after_macro.rsplit_once('/').map(|(d, _)| d).unwrap_or("")
            };
            if is_safe_relative_output_dir(candidate) {
                out.insert(candidate.to_string());
            }
        } else if !is_dir_operand {
            // Auto-create arbitrary missing relative parent directories referenced by write/log
            // commands outside `KNOWN_SUBDIRS` (e.g. `log using "analysis_logs/run.log"`,
            // `esttab using "Appendix/tab1.tex"`, `save "../work_data/clean.dta"`).
            let stripped = norm
                .strip_prefix("./")
                .or_else(|| norm.strip_prefix("../"))
                .unwrap_or(&norm);
            if !stripped.starts_with('/')
                && !stripped.contains(':')
                && let Some((parent, _)) = stripped.rsplit_once('/')
                && is_safe_relative_output_dir(parent)
            {
                out.insert(parent.to_string());
            }
        }
    };

    let mut in_block_comment = false;
    let mut in_raw_block = false;
    let mut semicolon_mode = false;
    let mut logical_lines: Vec<String> = Vec::new();
    let mut cont_buf = String::new();
    let mut continuing = false;
    for line in script.lines() {
        let trimmed_raw = line.trim();
        if in_raw_block {
            if trimmed_raw.eq_ignore_ascii_case("end") {
                in_raw_block = false;
            }
            continue;
        }
        let cleaned = mask_block_comments_same_len(line, &mut in_block_comment);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        if !continuing
            && cont_buf.is_empty()
            && let Some(new_mode) = parse_delimit_directive_crater(trimmed)
        {
            semicolon_mode = new_mode;
            continue;
        }
        if semicolon_mode {
            if trimmed.starts_with("//") {
                continue;
            }
            for seg in split_top_level_semis(&cleaned) {
                let s = strip_inline_slash_comment(seg).trim();
                if !s.is_empty() && !s.starts_with('*') && !s.starts_with("//") {
                    if opens_raw_end_block_crater(s) {
                        in_raw_block = true;
                        break;
                    }
                    logical_lines.push(s.to_string());
                }
            }
            continue;
        }
        if !continuing && (trimmed.starts_with('*') || trimmed.starts_with("//")) {
            continue;
        }
        if !continuing && opens_raw_end_block_crater(trimmed) {
            in_raw_block = true;
            continue;
        }
        let (before_cont, is_cont) = split_crater_continuation(&cleaned);
        let code_part = strip_inline_slash_comment(before_cont).trim();
        if is_cont {
            if !cont_buf.is_empty() && !code_part.is_empty() {
                cont_buf.push(' ');
            }
            cont_buf.push_str(code_part);
            continuing = true;
        } else {
            if !cont_buf.is_empty() {
                if !code_part.is_empty() {
                    cont_buf.push(' ');
                    cont_buf.push_str(code_part);
                }
                logical_lines.push(std::mem::take(&mut cont_buf));
            } else if !code_part.is_empty() {
                logical_lines.push(code_part.to_string());
            }
            continuing = false;
        }
    }
    if !cont_buf.trim().is_empty() {
        logical_lines.push(cont_buf);
    }

    for s in &logical_lines {
        let s = s.as_str();
        let s_low = s.to_ascii_lowercase();
        if s_low.contains("direxists(")
            || s_low.contains("fileexists(")
            || s_low.contains("confirm ")
        {
            continue;
        }
        let (prefix, core) = strip_stata_prefixes(s);
        let core_offset = prefix.len();
        let first_word = core
            .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        let canonical = super::census::canonicalize_command(&first_word);
        let is_cd = matches!(first_word.as_str(), "cd" | "chdir");
        let is_macro = matches!(
            first_word.as_str(),
            "global" | "gl" | "glo" | "glob" | "globa" | "local" | "loc" | "loca"
        );
        let is_writer = matches!(
            canonical.as_str(),
            "save"
                | "saveold"
                | "export"
                | "outsheet"
                | "graph"
                | "log"
                | "esttab"
                | "estout"
                | "outreg"
                | "outreg2"
                | "putdocx"
                | "putexcel"
                | "putpdf"
                | "file"
                | "asdoc"
                | "tabout"
                | "texsave"
                | "postfile"
        );
        if is_cd {
            if let Some(kw_len) = core.find(char::is_whitespace)
                && let Some((rs, re, _)) = find_path_rhs_span(s, core_offset + kw_len)
            {
                record_operand_dirs(&s[rs..re], true);
            }
        } else if is_macro {
            if let Some(kw_len) = core.find(char::is_whitespace) {
                let bytes = s.as_bytes();
                let mut p = core_offset + kw_len;
                while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                    p += 1;
                }
                while p < bytes.len() && !bytes[p].is_ascii_whitespace() && bytes[p] != b'=' {
                    p += 1;
                }
                while p < bytes.len() && bytes[p].is_ascii_whitespace() {
                    p += 1;
                }
                if p < bytes.len() && bytes[p] == b'=' {
                    p += 1;
                }
                if let Some((rs, re, _)) = find_path_rhs_span(s, p) {
                    let rhs = &s[rs..re];
                    if rhs.contains('/') || rhs.contains('\\') {
                        record_operand_dirs(rhs, true);
                    }
                }
            }
        } else if is_writer {
            // For `file`, ONLY inspect `file open ... using <path>` (never `file write` text).
            if canonical == "file" {
                let sub = core
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if sub != "open" {
                    continue;
                }
            }
            if let Some((ts, te, _)) = extract_cmd_path_operand_span(s, &canonical) {
                record_operand_dirs(&s[ts..te], false);
            }
        }
    }
}

/// Validate a relative directory path candidate for safe auto-creation strictly inside `stage_dir`.
fn is_safe_relative_output_dir(candidate: &str) -> bool {
    let trimmed = candidate.trim().trim_matches('/');
    if trimmed.is_empty()
        || has_stata_macro_ref(trimmed)
        || trimmed.contains("..")
        || trimmed.contains(':')
        || trimmed.contains('\\')
    {
        return false;
    }
    let segs: Vec<&str> = trimmed.split('/').collect();
    if segs.is_empty() || segs.len() > 4 {
        return false;
    }
    segs.iter().all(|seg| {
        !seg.is_empty()
            && *seg != "."
            && *seg != ".."
            && !seg.starts_with('.')
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.'))
    })
}

fn strip_leading_macro_slash(path: &str) -> Option<&str> {
    if let Some(rest) = path.strip_prefix("${") {
        let (_, after) = rest.split_once('}')?;
        return Some(after.trim_start_matches('/'));
    }
    if let Some(rest) = path.strip_prefix('$') {
        let (_, after) = rest.split_once('/')?;
        return Some(after);
    }
    if let Some(rest) = path.strip_prefix('`') {
        let (_, after) = rest.split_once("'/")?;
        return Some(after);
    }
    None
}

/// Whether a script already contains a data-loading, data-consuming, or synthetic-data-generating
/// command (or delegates to a child `.do` script), handling `#delimit ;` multi-statement lines,
/// semicolon-mode `* ...;` comments, `quietly:` prefixes, single-line `mata: expr`, and skipping
/// multi-line `mata`/`python` raw blocks.
fn script_loads_or_generates_data(script: &str) -> bool {
    let mut in_block_comment = false;
    let mut in_raw_block = false;
    let mut semicolon_mode = false;
    for raw in script.lines() {
        let trimmed_raw = raw.trim();
        if in_raw_block {
            if trimmed_raw.eq_ignore_ascii_case("end") {
                in_raw_block = false;
            }
            continue;
        }
        let cleaned = mask_block_comments_same_len(raw, &mut in_block_comment);
        let trimmed = cleaned.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(new_mode) = parse_delimit_directive_crater(trimmed) {
            semicolon_mode = new_mode;
            continue;
        }
        if !semicolon_mode && (trimmed.starts_with('*') || trimmed.starts_with("//")) {
            continue;
        }
        let segments: Vec<&str> = if semicolon_mode {
            split_top_level_semis(&cleaned)
        } else {
            vec![cleaned.as_str()]
        };
        for seg in segments {
            let s = strip_inline_slash_comment(seg).trim();
            if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
                continue;
            }
            let (_, core) = strip_stata_prefixes(s);
            let first = core
                .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase();
            if matches!(first.as_str(), "mata" | "mata:" | "python" | "python:")
                && opens_raw_end_block_crater(s)
            {
                in_raw_block = true;
                break;
            }
            let canon = super::census::canonicalize_command(&first);
            if matches!(
                canon.as_str(),
                "use"
                    | "use13"
                    | "sysuse"
                    | "webuse"
                    | "append"
                    | "merge"
                    | "joinby"
                    | "cross"
                    | "import"
                    | "insheet"
                    | "infile"
                    | "infix"
                    | "fdause"
                    | "xmluse"
                    | "odbc"
                    | "input"
                    | "drawnorm"
                    | "corr2data"
                    | "do"
                    | "include"
                    | "run"
            ) {
                return true;
            }
            if canon == "set" {
                let rest = core
                    .split_once(char::is_whitespace)
                    .map(|(_, r)| r.trim().to_ascii_lowercase())
                    .unwrap_or_default();
                if rest.starts_with("obs ") || rest == "obs" {
                    return true;
                }
            }
        }
    }
    false
}

/// Insert `use "<dta>", clear` into raw script bytes (preserving exact original encoding and
/// CRLF/LF line endings) after leading comments/boilerplate and strictly BEFORE any `#delimit ;`
/// (`#d ;`, `#delim ;`, etc.) directive so the inserted statement is always in `cr` mode.
fn prepend_lone_dta_use_bytes(raw_bytes: &[u8], dta_path: &Path) -> Vec<u8> {
    let mut line_slices: Vec<&[u8]> = Vec::new();
    let mut start = 0usize;
    for (idx, &b) in raw_bytes.iter().enumerate() {
        if b == b'\n' {
            line_slices.push(&raw_bytes[start..=idx]);
            start = idx + 1;
        }
    }
    if start < raw_bytes.len() {
        line_slices.push(&raw_bytes[start..]);
    }

    let mut insert_idx = 0usize;
    let mut in_block_comment = false;
    for (idx, raw_line) in line_slices.iter().enumerate() {
        let view = ascii_index_view(raw_line);
        let trimmed = view.trim();
        if in_block_comment {
            if trimmed.contains("*/") {
                in_block_comment = false;
            }
            insert_idx = idx + 1;
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with("//") {
            insert_idx = idx + 1;
            continue;
        }
        if trimmed.starts_with("/*") {
            if !trimmed.contains("*/") {
                in_block_comment = true;
            }
            insert_idx = idx + 1;
            continue;
        }
        if let Some(semi) = parse_delimit_directive_crater(trimmed) {
            if semi {
                // Stop BEFORE `#delimit ;` so the preloaded `use` runs cleanly in `cr` mode.
                break;
            }
            insert_idx = idx + 1;
            continue;
        }
        let (_, core) = strip_stata_prefixes(trimmed);
        let low = core.to_ascii_lowercase();
        let is_boilerplate = low == "clear"
            || low.starts_with("clear ")
            || low.starts_with("version ")
            || low.starts_with("set ")
            || low.starts_with("log close")
            || low.starts_with("cd ")
            || low.starts_with("chdir ");
        if is_boilerplate {
            insert_idx = idx + 1;
        } else {
            break;
        }
    }

    let mut out = Vec::with_capacity(raw_bytes.len() + 128);
    for slice in &line_slices[..insert_idx] {
        out.extend_from_slice(slice);
        if !slice.ends_with(b"\n") {
            out.push(b'\n');
        }
    }
    let preload = format!(
        "use \"{}\", clear  // [crater: AutoPreloadLoneDta]\n",
        dta_path.display()
    );
    out.extend_from_slice(preload.as_bytes());
    for slice in &line_slices[insert_idx..] {
        out.extend_from_slice(slice);
    }
    out
}

// =============================================================================================
// Safe nested archive unpacking (`.zip`, `.gz`, `.tar.gz`/`.tgz`) during disposable staging
// =============================================================================================

const MAX_STAGE_ARCHIVE_DEPTH: usize = 2;
const MAX_STAGE_ARCHIVE_DEPTH_V3: usize = 3;
const MAX_STAGE_ARCHIVE_FILES: usize = 2_000;
const MAX_STAGE_ARCHIVE_BYTES: u64 = 256 * 1024 * 1024;
const MAX_SINGLE_ARCHIVE_MEMBER_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ARCHIVE_COMPRESSION_RATIO: u64 = 200;
const RATIO_CHECK_MIN_DECOMPRESSED: u64 = 512 * 1024;

struct ArchiveBudget {
    remaining_files: usize,
    remaining_bytes: u64,
}

fn has_symlink_ancestor(stage_dir: &Path, path: &Path) -> bool {
    let Ok(rel) = path.strip_prefix(stage_dir) else {
        return true;
    };
    let mut cur = stage_dir.to_path_buf();
    for comp in rel.components() {
        let std::path::Component::Normal(part) = comp else {
            return true;
        };
        cur.push(part);
        if let Ok(meta) = std::fs::symlink_metadata(&cur)
            && meta.file_type().is_symlink()
        {
            return true;
        }
    }
    false
}

fn sanitize_archive_entry_rel(raw_rel: &Path) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in raw_rel.components() {
        match comp {
            std::path::Component::Normal(part) => {
                let s = part.to_string_lossy();
                if s.is_empty() || s == "__MACOSX" || s.starts_with("._") || s.contains('\0') {
                    return None;
                }
                clean.push(part);
            }
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir
            | std::path::Component::RootDir
            | std::path::Component::Prefix(_) => return None,
        }
    }
    (!clean.as_os_str().is_empty()).then_some(clean)
}

fn exceeds_bomb_ratio(compressed_len: u64, decompressed_len: u64) -> bool {
    decompressed_len > RATIO_CHECK_MIN_DECOMPRESSED
        && compressed_len >= 1024
        && decompressed_len > compressed_len.saturating_mul(MAX_ARCHIVE_COMPRESSION_RATIO)
}

/// Decompress a single-member RFC 1952 `.gz` payload safely in pure Rust using `zip`'s built-in
/// deflate backend (CRC32-verified, strictly bounded by `max_bytes` and compression ratio).
fn decompress_gzip_bounded(gz_bytes: &[u8], max_bytes: u64) -> Option<Vec<u8>> {
    use std::io::Read;

    if gz_bytes.len() < 18 || gz_bytes[0] != 0x1f || gz_bytes[1] != 0x8b || gz_bytes[2] != 0x08 {
        return None;
    }
    let flg = gz_bytes[3];
    // Reject reserved RFC 1952 flag bits.
    if (flg & 0xE0) != 0 {
        return None;
    }
    let trailer_start = gz_bytes.len() - 8;
    let mut pos = 10usize;
    if (flg & 0x04) != 0 {
        if pos + 2 > trailer_start {
            return None;
        }
        let xlen = u16::from_le_bytes([gz_bytes[pos], gz_bytes[pos + 1]]) as usize;
        pos = pos.checked_add(2)?.checked_add(xlen)?;
    }
    if (flg & 0x08) != 0 {
        let nul = gz_bytes
            .get(pos..trailer_start)?
            .iter()
            .position(|&b| b == 0)?;
        pos = pos.checked_add(nul)?.checked_add(1)?;
    }
    if (flg & 0x10) != 0 {
        let nul = gz_bytes
            .get(pos..trailer_start)?
            .iter()
            .position(|&b| b == 0)?;
        pos = pos.checked_add(nul)?.checked_add(1)?;
    }
    if (flg & 0x02) != 0 {
        pos = pos.checked_add(2)?;
    }
    if pos > trailer_start {
        return None;
    }

    let deflate_data = &gz_bytes[pos..trailer_start];
    let crc32 = u32::from_le_bytes(gz_bytes[trailer_start..trailer_start + 4].try_into().ok()?);
    let isize_val = u32::from_le_bytes(gz_bytes[trailer_start + 4..].try_into().ok()?);
    let cap = max_bytes.min(MAX_SINGLE_ARCHIVE_MEMBER_BYTES);
    if (isize_val as u64) > cap || exceeds_bomb_ratio(deflate_data.len() as u64, isize_val as u64) {
        return None;
    }
    let comp_len_u32 = u32::try_from(deflate_data.len()).ok()?;

    // Construct a minimal in-memory 1-entry ZIP wrapping the raw DEFLATE stream so `zip::ZipArchive`
    // inflates it with full CRC32 verification and streaming `.take(cap + 1)` bomb protection.
    const NAME: &[u8] = b"payload";
    let name_len = NAME.len() as u16;
    let lfh_len = 30 + NAME.len();
    let cd_offset = u32::try_from(lfh_len + deflate_data.len()).ok()?;
    let cd_len = (46 + NAME.len()) as u32;
    let mut zip_buf = Vec::with_capacity(lfh_len + deflate_data.len() + cd_len as usize + 22);
    // Local file header
    zip_buf.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
    zip_buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // flags
    zip_buf.extend_from_slice(&8u16.to_le_bytes()); // method = DEFLATE
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // mod date
    zip_buf.extend_from_slice(&crc32.to_le_bytes());
    zip_buf.extend_from_slice(&comp_len_u32.to_le_bytes());
    zip_buf.extend_from_slice(&isize_val.to_le_bytes());
    zip_buf.extend_from_slice(&name_len.to_le_bytes());
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
    zip_buf.extend_from_slice(NAME);
    zip_buf.extend_from_slice(deflate_data);
    // Central directory header
    zip_buf.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
    zip_buf.extend_from_slice(&20u16.to_le_bytes()); // version made by
    zip_buf.extend_from_slice(&20u16.to_le_bytes()); // version needed
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // flags
    zip_buf.extend_from_slice(&8u16.to_le_bytes()); // method = DEFLATE
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // mod time
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // mod date
    zip_buf.extend_from_slice(&crc32.to_le_bytes());
    zip_buf.extend_from_slice(&comp_len_u32.to_le_bytes());
    zip_buf.extend_from_slice(&isize_val.to_le_bytes());
    zip_buf.extend_from_slice(&name_len.to_le_bytes());
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // extra len
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // comment len
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // disk start
    zip_buf.extend_from_slice(&0u16.to_le_bytes()); // internal attr
    zip_buf.extend_from_slice(&0u32.to_le_bytes()); // external attr
    zip_buf.extend_from_slice(&0u32.to_le_bytes()); // lfh offset
    zip_buf.extend_from_slice(NAME);
    // End of central directory
    zip_buf.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
    zip_buf.extend_from_slice(&0u16.to_le_bytes());
    zip_buf.extend_from_slice(&0u16.to_le_bytes());
    zip_buf.extend_from_slice(&1u16.to_le_bytes());
    zip_buf.extend_from_slice(&1u16.to_le_bytes());
    zip_buf.extend_from_slice(&cd_len.to_le_bytes());
    zip_buf.extend_from_slice(&cd_offset.to_le_bytes());
    zip_buf.extend_from_slice(&0u16.to_le_bytes());

    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(zip_buf)).ok()?;
    let entry = archive.by_index(0).ok()?;
    let mut out = Vec::new();
    let mut limited = entry.take(cap.saturating_add(1));
    limited.read_to_end(&mut out).ok()?;
    if out.len() as u64 > cap || exceeds_bomb_ratio(deflate_data.len() as u64, out.len() as u64) {
        return None;
    }
    Some(out)
}

fn parse_tar_octal(field: &[u8]) -> Option<u64> {
    let s = std::str::from_utf8(field)
        .ok()?
        .trim_matches(|c: char| c == '\0' || c.is_ascii_whitespace());
    if s.is_empty() {
        return Some(0);
    }
    u64::from_str_radix(s, 8).ok()
}

fn verify_tar_header_checksum(hdr: &[u8; 512]) -> bool {
    let Some(expected) = parse_tar_octal(&hdr[148..156]) else {
        return false;
    };
    let mut unsigned_sum = 0u64;
    let mut signed_sum = 0i64;
    for (idx, &b) in hdr.iter().enumerate() {
        let v = if (148..156).contains(&idx) { b' ' } else { b };
        unsigned_sum += v as u64;
        signed_sum += (v as i8) as i64;
    }
    unsigned_sum == expected || (signed_sum >= 0 && (signed_sum as u64) == expected)
}

/// Safely extract regular files from a POSIX/ustar TAR byte buffer into `extract_root` strictly
/// inside `stage_dir` (rejecting symlinks, hardlinks, device nodes, and path traversal).
fn extract_tar_bytes_safely(
    tar_bytes: &[u8],
    stage_dir: &Path,
    extract_root: &Path,
    budget: &mut ArchiveBudget,
) -> usize {
    let mut extracted = 0usize;
    let mut pos = 0usize;
    let mut skip_next_regular = false;
    while pos + 512 <= tar_bytes.len() {
        let hdr: &[u8; 512] = tar_bytes[pos..pos + 512].try_into().expect("512 bytes");
        if hdr.iter().all(|&b| b == 0) {
            break;
        }
        if !verify_tar_header_checksum(hdr) {
            break;
        }
        let Some(size_u64) = parse_tar_octal(&hdr[124..136]) else {
            break;
        };
        let Ok(size) = usize::try_from(size_u64) else {
            break;
        };
        let data_start = pos + 512;
        let Some(data_end) = data_start.checked_add(size) else {
            break;
        };
        if data_end > tar_bytes.len() {
            break;
        }
        let padded = size.div_ceil(512).saturating_mul(512);
        let Some(next_pos) = data_start.checked_add(padded) else {
            break;
        };
        pos = next_pos;

        let typeflag = hdr[156];
        // GNU longname (`L`), GNU longlink (`K`), and per-file PAX extended headers (`x`) alter
        // the metadata/path of the immediately following entry; skip that following entry instead
        // of extracting it under a truncated 100-byte header name.
        if matches!(typeflag, b'L' | b'K' | b'x') {
            skip_next_regular = true;
            continue;
        }
        // ONLY extract regular files (`0` or NUL); strictly reject symlinks (`2`), hardlinks (`1`),
        // devices (`3`/`4`), FIFOs (`6`), and skip directories (`5`) / global PAX headers (`g`).
        if typeflag != b'0' && typeflag != 0 {
            if typeflag != b'g' {
                skip_next_regular = false;
            }
            continue;
        }
        if skip_next_regular {
            skip_next_regular = false;
            continue;
        }
        if budget.remaining_files == 0 || budget.remaining_bytes < size_u64 {
            break;
        }
        if size_u64 > MAX_SINGLE_ARCHIVE_MEMBER_BYTES {
            continue;
        }

        let name_end = hdr[..100].iter().position(|&b| b == 0).unwrap_or(100);
        let name_str = String::from_utf8_lossy(&hdr[..name_end]);
        // Only interpret bytes 345..500 as POSIX ustar `prefix` when ustar magic is present.
        let is_ustar = &hdr[257..262] == b"ustar";
        let prefix_str = if is_ustar {
            let prefix_end = hdr[345..500].iter().position(|&b| b == 0).unwrap_or(155);
            String::from_utf8_lossy(&hdr[345..345 + prefix_end])
        } else {
            std::borrow::Cow::Borrowed("")
        };
        let full_rel_str = if prefix_str.is_empty() {
            name_str.into_owned()
        } else {
            format!("{prefix_str}/{name_str}")
        };
        let Some(rel) = sanitize_archive_entry_rel(Path::new(&full_rel_str)) else {
            continue;
        };
        let dest = extract_root.join(&rel);
        if !dest.starts_with(stage_dir) || has_symlink_ancestor(stage_dir, &dest) || dest.exists() {
            continue;
        }
        if let Some(parent) = dest.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            continue;
        }
        if std::fs::write(&dest, &tar_bytes[data_start..data_end]).is_ok() {
            budget.remaining_files = budget.remaining_files.saturating_sub(1);
            budget.remaining_bytes = budget.remaining_bytes.saturating_sub(size_u64);
            extracted += 1;
        }
    }
    extracted
}

/// Stream-compare a zip entry against an existing file on disk in constant memory, bounded by
/// `MAX_SINGLE_ARCHIVE_MEMBER_BYTES` so a lying zip header cannot trigger unbounded decompression.
fn zip_entry_matches_disk_file<R: std::io::Read>(entry: &mut R, disk_path: &Path) -> bool {
    use std::io::Read;

    let Ok(mut disk) = std::fs::File::open(disk_path) else {
        return false;
    };
    let mut limited = entry.take(MAX_SINGLE_ARCHIVE_MEMBER_BYTES.saturating_add(1));
    let mut buf_zip = [0u8; 64 * 1024];
    let mut buf_disk = [0u8; 64 * 1024];
    let mut total = 0u64;
    loop {
        let Ok(nz) = limited.read(&mut buf_zip) else {
            return false;
        };
        if nz == 0 {
            // Confirm disk file has no trailing bytes.
            let mut probe = [0u8; 1];
            return matches!(disk.read(&mut probe), Ok(0));
        }
        total = total.saturating_add(nz as u64);
        if total > MAX_SINGLE_ARCHIVE_MEMBER_BYTES {
            return false;
        }
        if disk.read_exact(&mut buf_disk[..nz]).is_err() {
            return false;
        }
        if buf_zip[..nz] != buf_disk[..nz] {
            return false;
        }
    }
}

/// Return `true` for OS metadata / junk / top-level doc filenames whose collisions across sibling
/// zip archives should never trigger isolation into `__zip_<stem>/` (never matches code/data files
/// or generic `.txt` datasets).
fn is_ignorable_zip_collision_rel(rel: &Path) -> bool {
    let Some(name) = rel.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    let low = name.to_ascii_lowercase();
    if low == ".ds_store"
        || low == "thumbs.db"
        || low == "desktop.ini"
        || low.starts_with("._")
        || low == "manifest.txt"
        || low == "citation.cff"
    {
        return true;
    }
    // Pure documentation files (`README`, `README.txt`, `README.md`, `LICENSE`, `COPYING`, etc.)
    // restricted strictly to extensionless or non-code/non-data doc extensions so `license.dta`
    // and `readme.do` are NEVER treated as ignorable doc junk.
    let ext = rel
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase());
    let is_doc_ext = match ext.as_deref() {
        None => true,
        Some(e) => matches!(
            e,
            "txt"
                | "md"
                | "markdown"
                | "rst"
                | "pdf"
                | "doc"
                | "docx"
                | "rtf"
                | "html"
                | "htm"
                | "org"
        ),
    };
    if !is_doc_ext {
        return false;
    }
    let stem = low.split('.').next().unwrap_or("");
    matches!(
        stem,
        "readme" | "read_me" | "license" | "licence" | "copying" | "notice"
    ) || stem.starts_with("readme_")
        || stem.starts_with("readme-")
        || stem.starts_with("license_")
        || stem.starts_with("license-")
}

fn has_ancestor_file_conflict(base: &Path, rel: &Path) -> bool {
    let Some(parent_rel) = rel.parent() else {
        return false;
    };
    let mut cur = base.to_path_buf();
    for comp in parent_rel.components() {
        cur.push(comp);
        if cur.exists() && !cur.is_dir() {
            return true;
        }
    }
    false
}

/// Check whether `archive` is already unpacked identically inside an existing
/// `extract_root/__zip_<stem>` (or `__zip_<stem>_<k>`) directory (e.g. created by M1 ingest), so
/// stage unpacking never double-isolates into `__zip_<stem>_2/`.
fn zip_already_isolated_in_existing_dir<R: std::io::Read + std::io::Seek>(
    archive: &mut zip::ZipArchive<R>,
    extract_root: &Path,
    base_sub: &str,
) -> bool {
    let mut candidate_dirs = Vec::new();
    let first = extract_root.join(base_sub);
    if first.is_dir() {
        candidate_dirs.push(first);
    }
    for suffix in 2..=16usize {
        let p = extract_root.join(format!("{base_sub}_{suffix}"));
        if p.is_dir() {
            candidate_dirs.push(p);
        } else {
            break;
        }
    }
    if candidate_dirs.is_empty() {
        return false;
    }
    for cand_dir in candidate_dirs {
        let mut checked_non_ignorable = 0usize;
        let mut all_match = true;
        for idx in 0..archive.len() {
            let Ok(mut entry) = archive.by_index(idx) else {
                continue;
            };
            if entry.is_dir()
                || entry.is_symlink()
                || entry
                    .unix_mode()
                    .is_some_and(|m| (m & 0o170000) == 0o120000)
            {
                continue;
            }
            let Some(raw_rel) = entry.enclosed_name() else {
                continue;
            };
            let Some(rel) = sanitize_archive_entry_rel(&raw_rel) else {
                continue;
            };
            if is_ignorable_zip_collision_rel(&rel) {
                continue;
            }
            checked_non_ignorable += 1;
            let dest = cand_dir.join(&rel);
            let same_sz = dest
                .metadata()
                .map(|m| m.is_file() && m.len() == entry.size())
                .unwrap_or(false);
            if !same_sz
                || entry.size() > MAX_SINGLE_ARCHIVE_MEMBER_BYTES
                || !zip_entry_matches_disk_file(&mut entry, &dest)
            {
                all_match = false;
                break;
            }
        }
        if checked_non_ignorable > 0 && all_match {
            return true;
        }
    }
    false
}

/// Safely unpack a nested `.zip` file strictly inside `stage_dir`.
/// Under [`StageProfile::V3`]:
/// - Non-colliding members always extract in place at `extract_root` (exact V2 placement, never
///   displacing dynamic basenames like `wave_`i'.dta`).
/// - Archives already unpacked identically inside an existing `__zip_<stem>` directory are skipped.
/// - Collisions on OS metadata/README junk or byte-identical existing files are skipped cleanly
///   (zero duplicate copies).
/// - ONLY genuinely differing non-junk colliding members are isolated into a lazily-allocated
///   collision-free `__zip_<stem>/` subdirectory strictly inside `stage_dir`.
///
/// Returns number of newly extracted files (0 if all entries already existed or archive invalid).
fn extract_stage_zip_safely_with_profile(
    zip_path: &Path,
    stage_dir: &Path,
    budget: &mut ArchiveBudget,
    profile: StageProfile,
) -> usize {
    use std::io::Read;

    let Ok(file) = std::fs::File::open(zip_path) else {
        return 0;
    };
    let Ok(mut archive) = zip::ZipArchive::new(file) else {
        return 0;
    };
    if archive.len() > MAX_STAGE_ARCHIVE_FILES {
        return 0;
    }
    let extract_root = zip_path.parent().unwrap_or(stage_dir);

    let base_sub = if profile == StageProfile::V3 {
        let stem_raw = zip_path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("archive");
        let clean_stem: String = stem_raw
            .chars()
            .map(|c| {
                if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let sub = if clean_stem.is_empty() {
            "__zip_archive".to_string()
        } else {
            format!("__zip_{clean_stem}")
        };
        if zip_already_isolated_in_existing_dir(&mut archive, extract_root, &sub) {
            return 0;
        }
        Some(sub)
    } else {
        None
    };

    let mut isolated_root: Option<PathBuf> = None;
    let mut extracted = 0usize;

    for idx in 0..archive.len() {
        if budget.remaining_files == 0 || budget.remaining_bytes == 0 {
            break;
        }
        let (rel, dest) = {
            let Ok(mut entry) = archive.by_index(idx) else {
                continue;
            };
            if entry.is_dir() || entry.is_symlink() {
                continue;
            }
            // Defense-in-depth symlink rejection via Unix mode bits (`S_IFLNK == 0o120000`).
            if entry
                .unix_mode()
                .is_some_and(|m| (m & 0o170000) == 0o120000)
            {
                continue;
            }
            let Some(raw_rel) = entry.enclosed_name() else {
                continue;
            };
            let Some(rel) = sanitize_archive_entry_rel(&raw_rel) else {
                continue;
            };
            let direct_dest = extract_root.join(&rel);
            let ancestor_conflict = has_ancestor_file_conflict(extract_root, &rel);
            if !ancestor_conflict && !direct_dest.exists() {
                (rel, direct_dest)
            } else if profile == StageProfile::V3 {
                // Skip junk/README collisions and already-unpacked byte-identical files.
                if is_ignorable_zip_collision_rel(&rel) {
                    continue;
                }
                if !ancestor_conflict && direct_dest.exists() {
                    let same_sz = direct_dest
                        .metadata()
                        .map(|m| m.is_file() && m.len() == entry.size())
                        .unwrap_or(false);
                    if same_sz
                        && entry.size() <= MAX_SINGLE_ARCHIVE_MEMBER_BYTES
                        && zip_entry_matches_disk_file(&mut entry, &direct_dest)
                    {
                        continue;
                    }
                }
                // Genuinely differing non-junk colliding member: isolate ONLY this member into
                // `__zip_<stem>/` strictly inside `stage_dir`.
                let iso_dir = isolated_root.get_or_insert_with(|| {
                    let sub = base_sub.as_deref().unwrap_or("__zip_archive");
                    let mut candidate = extract_root.join(sub);
                    let mut suffix = 2usize;
                    while candidate.exists() {
                        candidate = extract_root.join(format!("{sub}_{suffix}"));
                        suffix += 1;
                    }
                    candidate
                });
                let iso_dest = iso_dir.join(&rel);
                (rel, iso_dest)
            } else {
                continue;
            }
        };
        let _ = &rel;
        if !dest.starts_with(stage_dir) || has_symlink_ancestor(stage_dir, &dest) || dest.exists() {
            continue;
        }
        let Ok(entry) = archive.by_index(idx) else {
            continue;
        };
        let comp_size = entry.compressed_size();
        let cap = budget.remaining_bytes.min(MAX_SINGLE_ARCHIVE_MEMBER_BYTES);
        if entry.size() > cap || exceeds_bomb_ratio(comp_size, entry.size()) {
            continue;
        }
        let mut buf = Vec::new();
        let mut limited = entry.take(cap.saturating_add(1));
        if limited.read_to_end(&mut buf).is_err() {
            budget.remaining_files = budget.remaining_files.saturating_sub(1);
            budget.remaining_bytes = budget.remaining_bytes.saturating_sub(buf.len() as u64);
            continue;
        }
        let len_u64 = buf.len() as u64;
        if len_u64 > cap || exceeds_bomb_ratio(comp_size, len_u64) {
            // Decompression bomb detected — abort unpacking this archive immediately.
            break;
        }
        if let Some(parent) = dest.parent()
            && std::fs::create_dir_all(parent).is_err()
        {
            continue;
        }
        if std::fs::write(&dest, &buf).is_ok() {
            budget.remaining_files = budget.remaining_files.saturating_sub(1);
            budget.remaining_bytes = budget.remaining_bytes.saturating_sub(len_u64);
            extracted += 1;
        }
    }
    extracted
}

/// Safely unpack nested `.zip`, `.gz`, `.tar.gz`, and `.tgz` archives inside `stage_dir` up to
/// [`MAX_STAGE_ARCHIVE_DEPTH`] (`V2`) or [`MAX_STAGE_ARCHIVE_DEPTH_V3`] (`V3`) nesting levels,
/// enforcing zip-slip, symlink, and decompression-bomb limits symmetrically before indexing or
/// rewriting scripts.
fn unpack_nested_archives_in_stage_with_profile(
    stage_dir: &Path,
    transforms: &mut Vec<MechanicalTransform>,
    profile: StageProfile,
) {
    let mut budget = ArchiveBudget {
        remaining_files: MAX_STAGE_ARCHIVE_FILES,
        remaining_bytes: MAX_STAGE_ARCHIVE_BYTES,
    };
    let mut processed: BTreeSet<PathBuf> = BTreeSet::new();
    let max_depth = match profile {
        StageProfile::V2 => MAX_STAGE_ARCHIVE_DEPTH,
        StageProfile::V3 => MAX_STAGE_ARCHIVE_DEPTH_V3,
    };

    for _depth in 0..max_depth {
        if budget.remaining_files == 0 || budget.remaining_bytes == 0 {
            break;
        }
        let mut archives = Vec::new();
        collect_stage_archives(stage_dir, &mut archives);
        archives.sort();
        let mut extracted_this_pass = 0usize;

        for arch_path in archives {
            if !processed.insert(arch_path.clone()) {
                continue;
            }
            if budget.remaining_files == 0 || budget.remaining_bytes == 0 {
                break;
            }
            let Some(name) = arch_path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            let low = name.to_ascii_lowercase();
            let count = if low.ends_with(".zip") {
                extract_stage_zip_safely_with_profile(&arch_path, stage_dir, &mut budget, profile)
            } else if low.ends_with(".tar.gz") || low.ends_with(".tgz") {
                let Ok(meta) = std::fs::metadata(&arch_path) else {
                    continue;
                };
                if meta.len() > MAX_SINGLE_ARCHIVE_MEMBER_BYTES {
                    continue;
                }
                let Ok(gz_bytes) = std::fs::read(&arch_path) else {
                    continue;
                };
                if let Some(tar_bytes) = decompress_gzip_bounded(&gz_bytes, budget.remaining_bytes)
                {
                    let extract_root = arch_path.parent().unwrap_or(stage_dir);
                    extract_tar_bytes_safely(&tar_bytes, stage_dir, extract_root, &mut budget)
                } else {
                    0
                }
            } else if low.ends_with(".gz") {
                let Some(stem) = name.get(..name.len().saturating_sub(3)) else {
                    continue;
                };
                if stem.is_empty() || stem == "." || stem == ".." || stem.starts_with('.') {
                    continue;
                }
                let extract_root = arch_path.parent().unwrap_or(stage_dir);
                let dest = extract_root.join(stem);
                if !dest.starts_with(stage_dir)
                    || has_symlink_ancestor(stage_dir, &dest)
                    || dest.exists()
                {
                    continue;
                }
                let Ok(meta) = std::fs::metadata(&arch_path) else {
                    continue;
                };
                if meta.len() > MAX_SINGLE_ARCHIVE_MEMBER_BYTES {
                    continue;
                }
                let Ok(gz_bytes) = std::fs::read(&arch_path) else {
                    continue;
                };
                if let Some(plain) = decompress_gzip_bounded(&gz_bytes, budget.remaining_bytes)
                    && std::fs::write(&dest, &plain).is_ok()
                {
                    budget.remaining_files = budget.remaining_files.saturating_sub(1);
                    budget.remaining_bytes =
                        budget.remaining_bytes.saturating_sub(plain.len() as u64);
                    1
                } else {
                    0
                }
            } else {
                0
            };

            if count > 0 {
                extracted_this_pass += count;
                transforms.push(MechanicalTransform::UnpackNestedArchive {
                    archive: relativize_stage_path(&arch_path, stage_dir),
                    extracted_files: count,
                });
            }
        }
        if extracted_this_pass == 0 {
            break;
        }
    }
}

fn collect_stage_archives(cur: &Path, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(cur) else {
        return;
    };
    let mut entries: Vec<_> = rd.filter_map(Result::ok).collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        let ns = name.to_string_lossy();
        if ns == ".git" || ns == "__MACOSX" || ns == "manifest.json" {
            continue;
        }
        let p = entry.path();
        if ft.is_dir() {
            collect_stage_archives(&p, out);
        } else if ft.is_file() {
            let low = ns.to_ascii_lowercase();
            if low.ends_with(".zip") || low.ends_with(".gz") || low.ends_with(".tgz") {
                out.push(p);
            }
        }
    }
}

// =============================================================================================
// `if c(username) == "..."`, `if _rc ... ssc install`, and literal `foreach` install recovery
// =============================================================================================

/// Strip balanced outer `(...)` parentheses around an expression without eating the closing `)`
/// of a function call like `inlist(c(username), "alice")`.
fn strip_outer_balanced_parens(mut s: &str) -> &str {
    loop {
        let t = s.trim();
        let bytes = t.as_bytes();
        if bytes.len() < 2 || bytes[0] != b'(' || bytes[bytes.len() - 1] != b')' {
            return t;
        }
        let mut depth = 0usize;
        let mut in_dq = false;
        let mut wraps_entire = true;
        for (i, &b) in bytes.iter().enumerate() {
            if b == b'"' {
                in_dq = !in_dq;
                continue;
            }
            if !in_dq {
                if b == b'(' {
                    depth += 1;
                } else if b == b')' {
                    depth = depth.saturating_sub(1);
                    if depth == 0 && i + 1 < bytes.len() {
                        wraps_entire = false;
                        break;
                    }
                }
            }
        }
        if wraps_entire && depth == 0 && !in_dq {
            s = &t[1..t.len() - 1];
        } else {
            return t;
        }
    }
}

/// Extract quoted literal username string from a Stata token (`"alice"` or `` `"alice"' ``).
fn extract_quoted_username_lit(s: &str) -> Option<String> {
    let st = s.trim();
    let inner = if let Some(rest) = st.strip_prefix("`\"").and_then(|r| r.strip_suffix("\"'")) {
        rest
    } else if let Some(rest) = st.strip_prefix('"').and_then(|r| r.strip_suffix('"')) {
        rest
    } else {
        return None;
    };
    let clean = inner.trim().to_ascii_lowercase();
    (!clean.is_empty() && !has_stata_macro_ref(&clean)).then_some(clean)
}

/// Validate that `expr` is strictly a Stata `c(username)` equality or `inlist` check (or `|`
/// disjunction of them), with NO negation (`!=`/`~=`) and NO extra non-username clauses (`&`),
/// returning the non-empty set of matched lowercase username literals.
fn extract_username_condition_literals(expr: &str) -> Option<BTreeSet<String>> {
    let trimmed = expr.trim();
    if trimmed.is_empty()
        || trimmed.contains('&')
        || trimmed.contains("!=")
        || trimmed.contains("~=")
    {
        return None;
    }
    let clauses: Vec<&str> = trimmed.split('|').map(str::trim).collect();
    if clauses.is_empty() {
        return None;
    }
    let mut literals = BTreeSet::new();
    for clause in clauses {
        let c = strip_outer_balanced_parens(clause);
        let low = c.to_ascii_lowercase();
        // `inlist("`c(username)'", "alice", ...)` or `inlist(c(username), "alice", ...)`
        if let Some(after_inlist) = low.strip_prefix("inlist(")
            && after_inlist.ends_with(')')
        {
            let inner = &c[7..c.len() - 1];
            let mut args = inner.split(',');
            let first_arg = args.next().unwrap_or("").trim().to_ascii_lowercase();
            if !matches!(
                first_arg.as_str(),
                "c(username)" | "\"`c(username)'\"" | "`\"`c(username)'\"'" | "`c(username)'"
            ) {
                return None;
            }
            let mut found_any = false;
            for arg in args {
                let lit = extract_quoted_username_lit(arg)?;
                literals.insert(lit);
                found_any = true;
            }
            if !found_any {
                return None;
            }
            continue;
        }
        // `"`c(username)'" == "alice"` or `c(username) == "alice"` (either operand order).
        let (lhs, rhs) = c.split_once("==")?;
        if rhs.contains("==") {
            return None;
        }
        let is_user_ref = |s: &str| {
            let sl = s.trim().to_ascii_lowercase();
            matches!(
                sl.as_str(),
                "c(username)" | "\"`c(username)'\"" | "`\"`c(username)'\"'" | "`c(username)'"
            )
        };
        if is_user_ref(lhs) {
            literals.insert(extract_quoted_username_lit(rhs)?);
        } else if is_user_ref(rhs) {
            literals.insert(extract_quoted_username_lit(lhs)?);
        } else {
            return None;
        }
    }
    (!literals.is_empty()).then_some(literals)
}

/// Strictly verify that `stmt` is a mechanical path/directory assignment (`cd`/`chdir`, `adopath`,
/// or a `global`/`local` binding whose RHS is clearly a filesystem path — NEVER numeric settings,
/// sample flags, estimation options, or analysis commands).
fn line_is_verified_path_assignment_cmd(stmt: &str) -> bool {
    let trimmed = stmt.trim();
    if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with("//") {
        return false;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let Some(kw_end) = core.find(|c: char| c.is_whitespace() || c == ',' || c == '"') else {
        return false;
    };
    let first = core[..kw_end].to_ascii_lowercase();
    let rest = core[kw_end..].trim();
    if rest.is_empty() {
        return false;
    }
    match first.as_str() {
        "cd" | "chdir" => find_path_rhs_span(core, kw_end).is_some(),
        "adopath" => {
            let mut toks = rest.split_whitespace();
            let sub = toks.next().unwrap_or("").to_ascii_lowercase();
            matches!(sub.as_str(), "+" | "++" | "-" | "set") && toks.next().is_some()
        }
        "global" | "gl" | "glo" | "glob" | "globa" | "local" | "loc" | "loca" => {
            let Some((name, after_name)) = rest.split_once(char::is_whitespace) else {
                return false;
            };
            if !is_valid_stata_ident(name) {
                return false;
            }
            let rhs_raw = after_name.trim_start();
            let (is_eval_assign, rhs_val) = if let Some(after_eq) = rhs_raw.strip_prefix('=') {
                (true, after_eq.trim())
            } else {
                (false, rhs_raw.trim())
            };
            if rhs_val.is_empty() {
                return false;
            }
            let rhs_is_quoted = (rhs_val.starts_with('"')
                && rhs_val.ends_with('"')
                && rhs_val.len() >= 2)
                || (rhs_val.starts_with("`\"") && rhs_val.ends_with("\"'") && rhs_val.len() >= 4);
            // Reject unquoted arithmetic/expression assignments like `local scale = 1/100`.
            if is_eval_assign && !rhs_is_quoted {
                return false;
            }
            let unquoted = strip_stata_token_quotes(rhs_val).trim();
            if unquoted.is_empty() {
                return false;
            }
            // Reject numeric/boolean literals and plain flag strings (`10`, `1`, `"restricted"`).
            if unquoted
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
            {
                return false;
            }
            if contains_hardcoded_user_path(unquoted) || unquoted == "." || unquoted == ".." {
                return true;
            }
            // Relative path strings (`"$root/data"`, `"raw/clean"`) must contain `/` or `\`,
            // contain at least one ASCII letter (rejecting dates `"12/31/2020"` and fractions
            // `"1/100"`), and NOT contain expression operators (`"ln(wage/hours)"`).
            (unquoted.contains('/') || unquoted.contains('\\'))
                && unquoted.bytes().any(|b| b.is_ascii_alphabetic())
                && !unquoted.contains(['(', ')', '+', '*', '<', '>', '='])
        }
        _ => false,
    }
}

/// Count net `{` minus `}` brace delta outside quotes on an ASCII view line (comment-masked).
fn net_brace_delta_outside_quotes(line: &str) -> isize {
    let bytes = line.as_bytes();
    let mut in_dq = false;
    let mut comp = 0usize;
    let mut delta = 0isize;
    let mut i = 0usize;
    while i < bytes.len() {
        if !in_dq && bytes[i] == b'`' && i + 1 < bytes.len() && bytes[i + 1] == b'"' {
            comp += 1;
            i += 2;
            continue;
        }
        if comp > 0 && bytes[i] == b'"' && i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
            comp -= 1;
            i += 2;
            continue;
        }
        if comp == 0 && bytes[i] == b'"' {
            in_dq = !in_dq;
            i += 1;
            continue;
        }
        if !in_dq && comp == 0 {
            if bytes[i] == b'/'
                && i + 1 < bytes.len()
                && bytes[i + 1] == b'/'
                && (i == 0 || bytes[i - 1].is_ascii_whitespace())
            {
                break;
            }
            if bytes[i] == b'{' {
                delta += 1;
            } else if bytes[i] == b'}' {
                delta -= 1;
            }
        }
        i += 1;
    }
    delta
}

/// Scan forward from an opening-brace line `start_idx` to find its matching closing-brace line
/// (bounded to 60 lines) and return `Some(close_idx)`.
fn find_matching_brace_line(masked_lines: &[String], start_idx: usize) -> Option<usize> {
    let mut depth = net_brace_delta_outside_quotes(&masked_lines[start_idx]);
    if depth <= 0 {
        return None;
    }
    let limit = (start_idx + 60).min(masked_lines.len());
    for (idx, line) in masked_lines
        .iter()
        .enumerate()
        .take(limit)
        .skip(start_idx + 1)
    {
        let t = line.trim();
        if t.starts_with('*') || t.starts_with("//") {
            continue;
        }
        depth += net_brace_delta_outside_quotes(line);
        if depth <= 0 {
            return Some(idx);
        }
    }
    None
}

/// Check whether an `if c(username) ...` block/statement (ending at `first_close_idx`) is
/// followed by an `else if ...` / unconditional terminal `else` fallback branch that the sandbox
/// would already take cleanly.
fn username_chain_has_terminal_else(masked_lines: &[String], first_close_idx: usize) -> bool {
    let mut cur_close = first_close_idx;
    for _ in 0..16 {
        // Check inline `} else ...` on the closing-brace line itself first, else scan forward.
        let mut next_stmt: Option<(usize, String)> = None;
        if cur_close < masked_lines.len() {
            let line = strip_inline_slash_comment(&masked_lines[cur_close]);
            if let Some(brace_pos) = line.rfind('}') {
                let after = line[brace_pos + 1..].trim();
                if !after.is_empty() {
                    next_stmt = Some((cur_close, after.to_string()));
                }
            }
        }
        if next_stmt.is_none() {
            for (idx, line) in masked_lines.iter().enumerate().skip(cur_close + 1) {
                let s = strip_inline_slash_comment(line).trim();
                if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
                    continue;
                }
                next_stmt = Some((idx, s.to_string()));
                break;
            }
        }
        let Some((next_idx, stmt)) = next_stmt else {
            return false;
        };
        let low = stmt.to_ascii_lowercase();
        let after_else = if low == "else" {
            ""
        } else if let Some(rest) = low.strip_prefix("else ") {
            rest.trim_start()
        } else if let Some(rest) = low.strip_prefix("else{") {
            rest
        } else {
            return false;
        };
        if after_else.starts_with("if ") || after_else.starts_with("if(") {
            if stmt.trim_end().ends_with('{') {
                let Some(end_idx) = find_matching_brace_line(masked_lines, next_idx) else {
                    return false;
                };
                cur_close = end_idx;
            } else {
                cur_close = next_idx;
            }
            continue;
        }
        // Unconditional `else` / `else {` / `else <cmd>` fallback exists!
        return true;
    }
    false
}

/// Detect a top-level `if <username_cond> {` or single-line `if <username_cond> <path_cmd>`
/// statement and return `Some((cond_start, cond_end, block_close_line_idx, username_literals))`
/// strictly when EVERY executable statement in the controlled body is a verified mechanical path
/// assignment (rejecting mixed bodies, nested control blocks, non-path macro settings, and chains
/// that already provide an unconditional `else` fallback).
fn detect_username_root_selector(
    stmt_view: &str,
    line_idx: usize,
    masked_lines: &[String],
) -> Option<(usize, usize, usize, BTreeSet<String>)> {
    let lead_ws = stmt_view.len() - stmt_view.trim_start().len();
    let trimmed = stmt_view.trim();
    if trimmed.is_empty() || trimmed.starts_with('*') || trimmed.starts_with("//") {
        return None;
    }
    let (prefix, core) = strip_stata_prefixes(trimmed);
    let core_off = lead_ws + prefix.len();
    let core_low = core.to_ascii_lowercase();
    // Never rewrite `else if`!
    if !core_low.starts_with("if ") && !core_low.starts_with("if(") {
        return None;
    }
    let after_if_off = core_off + 2;
    let code_no_comment = strip_inline_slash_comment(stmt_view);
    let after_if = &code_no_comment[after_if_off..];
    let after_if_trimmed = after_if.trim_end();

    // Multi-line block form: `if <cond> {`
    if let Some(before_brace) = after_if_trimmed.strip_suffix('{') {
        let cond_raw = before_brace.trim();
        let literals = extract_username_condition_literals(cond_raw)?;
        let close_idx = find_matching_brace_line(masked_lines, line_idx)?;
        if username_chain_has_terminal_else(masked_lines, close_idx) {
            return None;
        }
        let mut verified_count = 0usize;
        for raw_body_line in &masked_lines[line_idx + 1..close_idx] {
            for seg in split_top_level_semis(raw_body_line) {
                let s = strip_inline_slash_comment(seg).trim();
                if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
                    continue;
                }
                // Reject nested control blocks or any non-path statement inside the body.
                if s.contains('{') || s.contains('}') || !line_is_verified_path_assignment_cmd(s) {
                    return None;
                }
                verified_count += 1;
            }
        }
        if verified_count == 0 {
            return None;
        }
        let rel_start = before_brace.len() - before_brace.trim_start().len();
        let cond_start = after_if_off + rel_start;
        let cond_end = cond_start + cond_raw.len();
        return Some((cond_start, cond_end, close_idx, literals));
    }

    // Single-line form: `if "`c(username)'" == "alice" global root "/Users/alice/paper"`
    if username_chain_has_terminal_else(masked_lines, line_idx) {
        return None;
    }
    let after_lead = after_if.len() - after_if.trim_start().len();
    let rest = after_if[after_lead..].trim_end();
    // Split condition from single-line command: look for the end of `== "..."` or `inlist(...)`.
    let rest_low = rest.to_ascii_lowercase();
    let cond_len = if rest_low.starts_with("inlist(") {
        rest.find(')')? + 1
    } else {
        let eq_pos = rest.find("==")?;
        let rhs_after_eq = &rest[eq_pos + 2..];
        let rhs_ws = rhs_after_eq.len() - rhs_after_eq.trim_start().len();
        let rhs_start = eq_pos + 2 + rhs_ws;
        let rhs = &rest[rhs_start..];
        if let Some(after_cq) = rhs.strip_prefix("`\"") {
            let end_q = after_cq.find("\"'")?;
            rhs_start + 2 + end_q + 2
        } else if let Some(after_q) = rhs.strip_prefix('"') {
            let end_q = after_q.find('"')?;
            rhs_start + 1 + end_q + 1
        } else {
            return None;
        }
    };
    let cond_raw = rest[..cond_len].trim();
    let cmd_tail = rest[cond_len..].trim();
    let literals = extract_username_condition_literals(cond_raw)?;
    if cmd_tail.is_empty()
        || cmd_tail.contains('{')
        || cmd_tail.contains('}')
        || !line_is_verified_path_assignment_cmd(cmd_tail)
    {
        return None;
    }
    let cond_start = after_if_off + after_lead;
    let cond_end = cond_start + cond_raw.len();
    Some((cond_start, cond_end, line_idx, literals))
}

/// Detect single-line `if _rc ... ssc install <pkg>` (or verified `net install <pkg>`)
/// statements without braces or continuations. Returns `(pkg_or_var, is_var, is_net)`.
fn detect_if_rc_install_package_line_for_profile(
    trimmed: &str,
    net_from_is_ssc: bool,
    net_from_url: Option<&str>,
    active_foreach_var: Option<&str>,
    profile: StageProfile,
) -> Option<(String, bool, bool)> {
    if trimmed.starts_with('*') || trimmed.starts_with("//") || trimmed.starts_with("/*") {
        return None;
    }
    let (_, is_cont) = split_crater_continuation(trimmed);
    if is_cont || trimmed.contains('{') {
        return None;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let core_low = core.to_ascii_lowercase();
    if !core_low.starts_with("if ") && !core_low.starts_with("if(") {
        return None;
    }
    let after_if = core[2..].trim_start();
    // Match conservative `_rc` failure predicates followed by an install command.
    const RC_PREFIXES: &[&str] = &[
        "(_rc != 0)",
        "(_rc!=0)",
        "(_rc ~= 0)",
        "(_rc~=0)",
        "(_rc == 111)",
        "(_rc==111)",
        "(_rc > 0)",
        "(_rc>0)",
        "(_rc)",
        "_rc != 0",
        "_rc!=0",
        "_rc ~= 0",
        "_rc~=0",
        "_rc == 111",
        "_rc==111",
        "_rc > 0",
        "_rc>0",
        "_rc",
    ];
    const RC_PREFIXES_V3: &[&str] = &["(_rc == 199)", "(_rc==199)", "_rc == 199", "_rc==199"];
    let after_if_low = after_if.to_ascii_lowercase();
    let mut cmd_rest = None;
    for pfx in RC_PREFIXES {
        if let Some(tail) = after_if_low.strip_prefix(pfx)
            && tail.starts_with(char::is_whitespace)
        {
            cmd_rest = Some(after_if[pfx.len()..].trim_start());
            break;
        }
    }
    if cmd_rest.is_none() && profile == StageProfile::V3 {
        for pfx in RC_PREFIXES_V3 {
            if let Some(tail) = after_if_low.strip_prefix(pfx)
                && tail.starts_with(char::is_whitespace)
            {
                cmd_rest = Some(after_if[pfx.len()..].trim_start());
                break;
            }
        }
    }
    let rest = cmd_rest?;
    if let Some(var) = active_foreach_var
        && detect_install_package_var_line(rest, net_from_is_ssc, var)
    {
        return Some((var.to_string(), true, false));
    }
    detect_install_package_line_for_profile(rest, net_from_is_ssc, net_from_url, profile)
        .map(|(pkg, is_net)| (pkg, false, is_net))
}

fn detect_if_rc_install_package_line(
    trimmed: &str,
    net_from_is_ssc: bool,
    active_foreach_var: Option<&str>,
) -> Option<(String, bool)> {
    detect_if_rc_install_package_line_for_profile(
        trimmed,
        net_from_is_ssc,
        None,
        active_foreach_var,
        StageProfile::V2,
    )
    .map(|(pkg_or_var, is_var, _)| (pkg_or_var, is_var))
}

/// Detect `ssc install `<var>'` or SSC-targeted `net install `<var>'` inside a literal `foreach` loop.
fn detect_install_package_var_line(trimmed: &str, net_from_is_ssc: bool, var_name: &str) -> bool {
    if trimmed.starts_with('*') || trimmed.starts_with("//") || trimmed.starts_with("/*") {
        return false;
    }
    let (_, is_cont) = split_crater_continuation(trimmed);
    if is_cont {
        return false;
    }
    let (_, core) = strip_stata_prefixes(trimmed);
    let (main, opts) = match core.split_once(',') {
        Some((m, o)) => (m.trim(), Some(o)),
        None => (core.trim(), None),
    };
    let toks: Vec<&str> = main.split_whitespace().collect();
    if toks.len() < 3 {
        return false;
    }
    let cmd = toks[0].to_ascii_lowercase();
    let sub = toks[1].to_ascii_lowercase();
    let is_ssc_install =
        cmd == "ssc" && matches!(sub.as_str(), "inst" | "insta" | "instal" | "install");
    let is_net_install = cmd == "net" && sub == "install";
    if !is_ssc_install && !is_net_install {
        return false;
    }
    if is_net_install {
        if let Some(opt_str) = opts {
            let opt_low = opt_str.to_ascii_lowercase();
            if let Some(pos) = opt_low.find("from(") {
                let after = &opt_str[pos + 5..];
                let inner = after.split(')').next().unwrap_or("");
                if !is_ssc_repec_url(inner) {
                    return false;
                }
            } else if !net_from_is_ssc {
                return false;
            }
        } else if !net_from_is_ssc {
            return false;
        }
    }
    let target_tok = strip_stata_token_quotes(toks[2]).trim();
    let want_local = format!("`{var_name}'");
    target_tok == want_local
}

struct ForeachInstallHeader {
    var_name: String,
    items: Vec<String>,
    /// Byte span `(items_start, items_end)` in `stmt_view` ONLY when the items are inline literals
    /// (`foreach p in a b c {` or `foreach p of any a b c {`), allowing partial-list filtering.
    inline_items_span: Option<(usize, usize)>,
}

/// Update the sequential, scope-aware map of unconditional literal `local <name> "pkg1 pkg2"`
/// assignments as the script is scanned in order. Any reassignment inside a nested block or with a
/// non-literal/dynamic expression invalidates the local so an earlier or ambiguous definition is
/// never misapplied to a `foreach ... of local <name>` install loop.
fn update_simple_local_pkg_list_state(
    stmt: &str,
    brace_depth: isize,
    map: &mut BTreeMap<String, Vec<String>>,
) {
    let s = strip_inline_slash_comment(stmt).trim();
    if s.is_empty() || s.starts_with('*') || s.starts_with("//") {
        return;
    }
    let (_, core) = strip_stata_prefixes(s);
    let Some((kw, rest)) = core.split_once(char::is_whitespace) else {
        return;
    };
    if !matches!(kw.to_ascii_lowercase().as_str(), "local" | "loc" | "loca") {
        return;
    }
    let rest = rest.trim_start();
    let sep_pos = rest.find(|c: char| c.is_whitespace() || c == ':');
    let Some(pos) = sep_pos else {
        let bare = rest.trim();
        if is_valid_stata_ident(bare) {
            map.remove(bare);
        }
        return;
    };
    let name = &rest[..pos];
    if !is_valid_stata_ident(name) {
        return;
    }
    // Extended macro function syntax (`local pkgs: list pkgs | extra` or `local pkgs : ...`)
    // always invalidates any prior static literal list.
    if rest.as_bytes()[pos] == b':' {
        map.remove(name);
        return;
    }
    let val = &rest[pos + 1..];
    if brace_depth != 0 {
        map.remove(name);
        return;
    }
    let val = val.trim();
    if val.starts_with('=') || val.starts_with(':') || has_stata_macro_ref(val) {
        map.remove(name);
        return;
    }
    let inner = strip_stata_token_quotes(val).trim();
    let items: Vec<String> = inner
        .split_whitespace()
        .map(|t| strip_stata_token_quotes(t).to_ascii_lowercase())
        .collect();
    if !items.is_empty()
        && items
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    {
        map.insert(name.to_string(), items);
    } else {
        map.remove(name);
    }
}

/// Strictly match a pure `if _rc ... {` block header (with NO trailing command on the same line)
/// inside a `foreach` install body; rejects `if _rc == 0 generate ...` and arbitrary statements.
fn is_pure_if_rc_block_header(core_low: &str) -> bool {
    let Some(before_brace) = core_low.trim_end().strip_suffix('{') else {
        return false;
    };
    let rest = if let Some(r) = before_brace.strip_prefix("if ") {
        r.trim()
    } else if before_brace.starts_with("if(") {
        before_brace[2..].trim()
    } else {
        return false;
    };
    let cond = strip_outer_balanced_parens(rest);
    matches!(
        cond,
        "_rc != 0"
            | "_rc!=0"
            | "_rc ~= 0"
            | "_rc~=0"
            | "_rc == 111"
            | "_rc==111"
            | "_rc > 0"
            | "_rc>0"
            | "_rc"
    )
}

fn parse_foreach_install_header(
    stmt_view: &str,
    simple_locals: &BTreeMap<String, Vec<String>>,
) -> Option<ForeachInstallHeader> {
    let code = strip_inline_slash_comment(stmt_view);
    let trimmed_end = code.trim_end();
    let before_brace = trimmed_end.strip_suffix('{')?;
    let lead_ws = before_brace.len() - before_brace.trim_start().len();
    let (prefix, core) = strip_stata_prefixes(before_brace.trim_start());
    let core_off = lead_ws + prefix.len();
    let kw_len = core.find(char::is_whitespace)?;
    let kw = core[..kw_len].to_ascii_lowercase();
    if !matches!(kw.as_str(), "foreach" | "foreac" | "forea" | "fore") {
        return None;
    }
    let after_kw_off = core_off + kw_len;
    let after_kw = &before_brace[after_kw_off..];
    let ws1 = after_kw.len() - after_kw.trim_start().len();
    let var_off = after_kw_off + ws1;
    let var_rest = &before_brace[var_off..];
    let var_len = var_rest.find(char::is_whitespace)?;
    let var_name = &var_rest[..var_len];
    if !is_valid_stata_ident(var_name) {
        return None;
    }
    let after_var_off = var_off + var_len;
    let after_var = &before_brace[after_var_off..];
    let ws2 = after_var.len() - after_var.trim_start().len();
    let mode_off = after_var_off + ws2;
    let mode_rest = &before_brace[mode_off..];
    let mode_low = mode_rest.to_ascii_lowercase();

    let (items_off, is_local_ref) = if mode_low.starts_with("in ") || mode_low.starts_with("in\t") {
        (mode_off + 2, false)
    } else if mode_low.starts_with("of ") || mode_low.starts_with("of\t") {
        let after_of = &mode_rest[2..];
        let ws3 = after_of.len() - after_of.trim_start().len();
        let kind_off = mode_off + 2 + ws3;
        let kind_rest = &before_brace[kind_off..];
        let kind_low = kind_rest.to_ascii_lowercase();
        if kind_low.starts_with("any ") || kind_low.starts_with("any\t") {
            (kind_off + 3, false)
        } else if kind_low.starts_with("local ") || kind_low.starts_with("local\t") {
            (kind_off + 5, true)
        } else if kind_low.starts_with("loc ") || kind_low.starts_with("loc\t") {
            (kind_off + 3, true)
        } else {
            return None;
        }
    } else {
        return None;
    };

    let raw_items_slice = &before_brace[items_off..];
    let ws_items = raw_items_slice.len() - raw_items_slice.trim_start().len();
    let items_start = items_off + ws_items;
    let items_trimmed = raw_items_slice.trim();
    let items_end = items_start + items_trimmed.len();

    if is_local_ref {
        let lname = items_trimmed.trim();
        let items = simple_locals.get(lname)?.clone();
        return Some(ForeachInstallHeader {
            var_name: var_name.to_string(),
            items,
            inline_items_span: None,
        });
    }

    if items_trimmed.is_empty() || has_stata_macro_ref(items_trimmed) {
        return None;
    }
    let items: Vec<String> = items_trimmed
        .split_whitespace()
        .map(|t| strip_stata_token_quotes(t).to_ascii_lowercase())
        .collect();
    if items.is_empty()
        || !items
            .iter()
            .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
    {
        return None;
    }
    Some(ForeachInstallHeader {
        var_name: var_name.to_string(),
        items,
        inline_items_span: Some((items_start, items_end)),
    })
}

/// Inspect a `foreach` body (`body_lines`) to determine `(has_var_install, is_pure_install_only)`.
fn inspect_foreach_install_body(
    body_lines: &[String],
    var_name: &str,
    net_from_is_ssc: bool,
) -> (bool, bool) {
    let mut has_var_install = false;
    let mut is_pure_install = true;
    let mut nf = net_from_is_ssc;
    let want_local = format!("`{var_name}'");

    for line in body_lines {
        for seg in split_top_level_semis(line) {
            let s = strip_inline_slash_comment(seg).trim();
            if s.is_empty() || s == "{" || s == "}" || s.starts_with('*') || s.starts_with("//") {
                continue;
            }
            if let Some(is_ssc) = detect_net_from_is_ssc(s) {
                nf = is_ssc;
                if !is_ssc {
                    is_pure_install = false;
                }
                continue;
            }
            if detect_install_package_var_line(s, nf, var_name)
                || detect_if_rc_install_package_line(s, nf, Some(var_name))
                    .is_some_and(|(_, is_var)| is_var)
            {
                has_var_install = true;
                continue;
            }
            let (_, core) = strip_stata_prefixes(s);
            let low = core.to_ascii_lowercase();
            let is_benign_check = (low.starts_with("which ") && s.contains(&want_local))
                || (low.starts_with("confirm ") && s.contains(&want_local))
                || is_pure_if_rc_block_header(&low)
                || low.starts_with("di ")
                || low.starts_with("dis ")
                || low.starts_with("disp ")
                || low.starts_with("display ");
            if !is_benign_check {
                is_pure_install = false;
            }
        }
    }
    (has_var_install, has_var_install && is_pure_install)
}

fn line_starts_continuation_path_cmd_for_profile(
    stmt_trimmed: &str,
    profile: StageProfile,
) -> bool {
    let (_, core) = strip_stata_prefixes(stmt_trimmed);
    let first = core
        .split(|c: char| c.is_whitespace() || c == ',' || c == '"')
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    let canon = super::census::canonicalize_command(&first);
    if matches!(
        canon.as_str(),
        "cd" | "chdir"
            | "adopath"
            | "global"
            | "local"
            | "use"
            | "merge"
            | "append"
            | "import"
            | "insheet"
            | "infile"
            | "infix"
            | "do"
            | "include"
            | "run"
            | "save"
            | "saveold"
            | "export"
            | "outsheet"
            | "esttab"
            | "estout"
            | "outreg2"
            | "outreg"
            | "graph"
            | "log"
            | "file"
            | "putexcel"
            | "putdocx"
            | "putpdf"
    ) {
        return true;
    }
    profile == StageProfile::V3 && matches!(canon.as_str(), "ssc" | "net" | "use13" | "joinby")
}

/// Symmetrically stage a deposit into `stage_dir` and apply all mechanical, non-semantic
/// recovery transforms across ALL `.do` files before either `stata-se` or `rustata-cli` executes.
///
/// Rewrites operate byte-preserving on raw `.do` slices (preserving Latin-1/Windows-1252 bytes,
/// CRLF/LF endings, `#delimit ;` terminators, and adjacent statements) and log deterministic
/// stage-relative provenance in the returned `Vec<MechanicalTransform>`.
pub fn prepare_staged_deposit(
    dep_dir: &Path,
    stage_dir: &Path,
    entry_rel: &Path,
    ssc_plus_dir: Option<&Path>,
) -> Result<Vec<MechanicalTransform>, String> {
    prepare_staged_deposit_with_native(dep_dir, stage_dir, entry_rel, ssc_plus_dir, None)
}

/// Same as [`prepare_staged_deposit`], also accepting an optional isolated Stata-only
/// `stata_native_plus_dir` so BOTH `stata-se` and `rustata-cli` short-circuit the exact same
/// deterministic set of staged/native-companion `ssc install` lines symmetrically (using the
/// frozen Cohort `v1`/`v2` [`StageProfile::V2`]).
pub fn prepare_staged_deposit_with_native(
    dep_dir: &Path,
    stage_dir: &Path,
    entry_rel: &Path,
    ssc_plus_dir: Option<&Path>,
    stata_native_plus_dir: Option<&Path>,
) -> Result<Vec<MechanicalTransform>, String> {
    prepare_staged_deposit_with_profile(
        dep_dir,
        stage_dir,
        entry_rel,
        ssc_plus_dir,
        stata_native_plus_dir,
        StageProfile::V2,
    )
}

/// Same as [`prepare_staged_deposit_with_native`], selecting the cohort-scoped symmetric
/// mechanical staging profile (`"v1"`/`"v2"` -> [`StageProfile::V2`], `"v3"` -> [`StageProfile::V3`]).
pub fn prepare_staged_deposit_for_cohort(
    dep_dir: &Path,
    stage_dir: &Path,
    entry_rel: &Path,
    ssc_plus_dir: Option<&Path>,
    stata_native_plus_dir: Option<&Path>,
    cohort_version: &str,
) -> Result<Vec<MechanicalTransform>, String> {
    prepare_staged_deposit_with_profile(
        dep_dir,
        stage_dir,
        entry_rel,
        ssc_plus_dir,
        stata_native_plus_dir,
        StageProfile::for_cohort(cohort_version),
    )
}

fn prepare_staged_deposit_with_profile(
    dep_dir: &Path,
    stage_dir: &Path,
    entry_rel: &Path,
    ssc_plus_dir: Option<&Path>,
    stata_native_plus_dir: Option<&Path>,
    profile: StageProfile,
) -> Result<Vec<MechanicalTransform>, String> {
    copy_stage_dir(dep_dir, stage_dir)
        .map_err(|e| format!("failed to copy deposit into stage: {e}"))?;

    let mut transforms = Vec::new();
    // 0. Safely unpack nested `.zip`/`.gz`/`.tar.gz` archives strictly inside the disposable stage
    //    BEFORE indexing or rewriting so extracted datasets/scripts are immediately visible.
    unpack_nested_archives_in_stage_with_profile(stage_dir, &mut transforms, profile);

    let project_root = determine_deposit_root(stage_dir, entry_rel);
    let stage_index = index_stage_contents_for_profile(stage_dir, &project_root, profile);
    let entry_abs = stage_dir.join(entry_rel);
    // The driver (`build_driver_do`) executes `cd "<entry_abs.parent()>"` before running `entry_rel`,
    // so runtime CWD at script start is `entry_dir` (NOT `project_root` when entry is in `code/`).
    let entry_dir = entry_abs
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_root.clone());
    let mut staged_ssc: BTreeSet<String> = ssc_plus_dir
        .map(super::ssc_stage::list_staged_ssc_packages)
        .unwrap_or_default();
    if let Some(native_dir) = stata_native_plus_dir {
        staged_ssc.extend(super::ssc_stage::list_staged_stata_native_packages(
            native_dir,
            ssc_plus_dir,
        ));
    }

    let mut referenced_output_dirs = BTreeSet::new();
    let mut deposit_uncaptured_mkdirs = BTreeSet::new();
    // Remember the first bound `c(username)` author literal(s) across ALL scripts in this deposit
    // so two scripts in the same deposit never bind different authors.
    let mut bound_username_literals: Option<BTreeSet<String>> = None;

    // 1. Rewrite ALL `.do` files symmetrically & byte-preservingly: SSC short-circuit (including
    //    `if _rc` and literal `foreach` install loops), `if c(username)` root-path selectors,
    //    root/macro/`cd` path binding (including `///` continuations), unique-basename / 2-segment
    //    file rebinding, and referenced output-dir collection.
    for do_path in &stage_index.do_files {
        let bytes = std::fs::read(do_path)
            .map_err(|e| format!("failed to read staged script {}: {e}", do_path.display()))?;
        let full_view = ascii_index_view(&bytes);
        let file_rel = do_path
            .strip_prefix(stage_dir)
            .unwrap_or(do_path)
            .display()
            .to_string();
        let file_dir = do_path.parent().unwrap_or(&project_root);

        collect_referenced_output_dirs(&full_view, &mut referenced_output_dirs);

        // Pre-split raw lines while preserving exact raw byte slices and line endings.
        struct RawLine<'a> {
            raw: &'a [u8],
            body: &'a [u8],
            ending: &'a [u8],
            masked: String,
            was_in_block: bool,
            ends_in_block: bool,
        }
        let mut lines: Vec<RawLine<'_>> = Vec::new();
        {
            let mut ls = 0usize;
            let mut blk = false;
            while ls < bytes.len() {
                let nl = bytes[ls..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(bytes.len(), |rel| ls + rel + 1);
                let raw = &bytes[ls..nl];
                ls = nl;
                let body_end = if raw.ends_with(b"\r\n") {
                    raw.len() - 2
                } else if raw.ends_with(b"\n") {
                    raw.len() - 1
                } else {
                    raw.len()
                };
                let body = &raw[..body_end];
                let ending = &raw[body_end..];
                let view = ascii_index_view(body);
                let was_in_block = blk;
                let masked = mask_block_comments_same_len(&view, &mut blk);
                lines.push(RawLine {
                    raw,
                    body,
                    ending,
                    masked,
                    was_in_block,
                    ends_in_block: blk,
                });
            }
        }
        let masked_lines: Vec<String> = lines.iter().map(|l| l.masked.clone()).collect();
        // Precompute exact statement-start flags for `StageProfile::V3` across ALL lines so
        // continuation lines (`///` on ANY command including >8-line lists and `* comment ///`,
        // `#delimit ;` open statements after `stmt; open`, and `#delimit ;` `*` comments without
        // `;`) are NEVER rewritten as fresh statements, and block-comment tail lines (`*/ code`)
        // distinguish fresh statements (`*/ #delimit ;`, `*/ cd work`) from mid-statement tails
        // (`regress y /*\n*/ program age`, `keep id start /*\n*/ end`).
        let (v3_at_stmt_start, v3_tail_at_start): (Vec<bool>, Vec<bool>) =
            if profile == StageProfile::V3 {
                let meta: Vec<(String, String, bool, bool)> = lines
                    .iter()
                    .map(|ln| {
                        (
                            ascii_index_view(ln.body).trim().to_string(),
                            ln.masked.clone(),
                            ln.was_in_block,
                            ln.ends_in_block,
                        )
                    })
                    .collect();
                compute_v3_line_start_flags(&meta)
            } else {
                (Vec::new(), Vec::new())
            };
        let (mkdir_targets, uncaptured_mkdirs) = collect_mkdir_targets(&full_view);
        deposit_uncaptured_mkdirs.extend(uncaptured_mkdirs);
        let mut simple_local_lists: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut brace_depth = 0isize;
        let mut seen_cd_in_script = false;
        // Precompute in O(N) whether the next non-blank/non-comment line starts with `else` so
        // single-line `if _rc ssc install <pkg>` is never commented out if an `else` clause follows.
        let mut next_is_else = vec![false; lines.len()];
        let mut following_is_else = false;
        for idx in (0..lines.len()).rev() {
            next_is_else[idx] = following_is_else;
            let nt = masked_lines[idx].trim();
            if nt.is_empty() || nt.starts_with('*') || nt.starts_with("//") {
                continue;
            }
            let nl = nt.to_ascii_lowercase();
            following_is_else = nl == "else" || nl.starts_with("else ") || nl.starts_with("else{");
        }

        let mut out_bytes = Vec::with_capacity(bytes.len() + 64);
        let mut modified = false;
        let mut semicolon_mode = false;
        let mut open_semi_stmt = false;
        let mut in_raw_block = false;
        let mut net_from_is_ssc = false;
        let mut net_from_url: Option<String> = None;
        let has_staged_net_install = script_uses_staged_net_install(&full_view, &staged_ssc);
        // Active all-staged `foreach` install loop `(var_name, close_line_idx, pkg_list_label)`.
        let mut active_foreach_install: Option<(String, usize, String)> = None;
        // Track consecutive `if c(username) == ...` blocks so only ONE branch in a chain binds.
        let mut username_chain_close_idx: Option<usize> = None;
        // Track the end of the single actively-bound `if 1 { ... }` username block for V3 scope.
        let mut active_bound_username_close_idx: Option<usize> = None;
        let init_cwd = if profile == StageProfile::V3
            && (!stage_index.deposit_has_cd || do_path == &entry_abs)
        {
            Some(entry_dir.clone())
        } else {
            None
        };
        let mut v3_scope = V3ScriptScope {
            bound_macro_dirs: BTreeMap::new(),
            known_cwd: init_cwd.clone(),
            initial_cwd: init_cwd,
            unconditional: true,
        };
        // Track `program [define] <name> ... end` bodies under V3 so unexecuted `cd`/macro lines
        // inside a program definition never pollute outer script scope, while later invocations of
        // that program (including transitive program-calling-program chains) conservatively
        // invalidate outer `known_cwd`/globals.
        struct V3ProgramBody {
            name: String,
            start_depth: isize,
            has_cd: bool,
            has_global: bool,
        }
        let mut in_v3_program: Option<V3ProgramBody> = None;
        let (defined_programs_lower, mut programs_with_cd, mut programs_with_global) =
            if profile == StageProfile::V3 {
                let mid_stmt_tail: Vec<bool> = lines
                    .iter()
                    .zip(&v3_tail_at_start)
                    .map(|(l, &st)| l.was_in_block && !l.masked.trim().is_empty() && !st)
                    .collect();
                prescan_v3_programs(&masked_lines, &mid_stmt_tail)
            } else {
                (BTreeSet::new(), BTreeSet::new(), BTreeSet::new())
            };

        let mut idx = 0usize;
        while idx < lines.len() {
            let line_num = idx + 1;
            let cur_line = &lines[idx];
            if let Some((_, end_idx, _)) = &active_foreach_install
                && idx > *end_idx
            {
                active_foreach_install = None;
            }

            let raw_line = cur_line.raw;
            let raw_body = cur_line.body;
            let line_ending = cur_line.ending;
            let masked_body = &cur_line.masked;
            let body_view = ascii_index_view(raw_body);
            let trimmed_raw = body_view.trim();

            // Track raw `input`/`mata`/`python` blocks so raw data rows or embedded code are never rewritten.
            if in_raw_block {
                if trimmed_raw.eq_ignore_ascii_case("end") {
                    in_raw_block = false;
                }
                out_bytes.extend_from_slice(raw_line);
                idx += 1;
                continue;
            }

            let trimmed = masked_body.trim();
            if cur_line.was_in_block || trimmed.is_empty() {
                if cur_line.was_in_block && !trimmed.is_empty() {
                    if profile == StageProfile::V3 {
                        // Track state & scope for code resuming after `*/` on the closing line of
                        // a block comment (e.g. `*/ cd work` or `if 1 /*\n*/ cd work`) without
                        // rewriting the line.
                        let cur_depth = brace_depth;
                        if v3_tail_at_start[idx]
                            && let Some(new_mode) = parse_delimit_directive_crater(trimmed)
                        {
                            semicolon_mode = new_mode;
                        } else if !trimmed.starts_with('*') && !trimmed.starts_with("//") {
                            let segs: Vec<&str> = if semicolon_mode {
                                split_top_level_semis(masked_body)
                            } else {
                                vec![split_crater_continuation(masked_body).0]
                            };
                            for (seg_i, seg) in segs.into_iter().enumerate() {
                                let seg_start = seg_i > 0 || v3_tail_at_start[idx];
                                let t = seg.trim();
                                if t.is_empty() || t.starts_with('*') || t.starts_with("//") {
                                    continue;
                                }
                                if seg_start && let Some(url) = detect_net_from_url(t) {
                                    net_from_is_ssc = is_ssc_repec_url(&url);
                                    net_from_url = Some(url);
                                }
                                if seg_start && opens_raw_end_block_crater(t) {
                                    in_raw_block = true;
                                    break;
                                }
                                if let Some(ref mut prog) = in_v3_program {
                                    if seg_start
                                        && cur_depth <= prog.start_depth
                                        && t.eq_ignore_ascii_case("end")
                                    {
                                        let finished = in_v3_program.take().unwrap();
                                        if finished.has_cd {
                                            programs_with_cd.insert(finished.name.clone());
                                        }
                                        if finished.has_global {
                                            programs_with_global.insert(finished.name);
                                        }
                                    } else {
                                        if line_may_change_cwd(t) {
                                            prog.has_cd = true;
                                        }
                                        let (_, pcore) = strip_stata_prefixes(t);
                                        let pfirst = pcore
                                            .split_whitespace()
                                            .next()
                                            .unwrap_or("")
                                            .to_ascii_lowercase();
                                        if matches!(
                                            pfirst.as_str(),
                                            "global" | "gl" | "glo" | "glob" | "globa"
                                        ) {
                                            prog.has_global = true;
                                        }
                                    }
                                } else if seg_start
                                    && let Some(prog_name) = parse_program_define_name(t)
                                {
                                    in_v3_program = Some(V3ProgramBody {
                                        name: prog_name,
                                        start_depth: cur_depth,
                                        has_cd: false,
                                        has_global: false,
                                    });
                                } else {
                                    invalidate_v3_scope_on_trailing_semi_stmt(
                                        t,
                                        &mut v3_scope,
                                        &mut seen_cd_in_script,
                                        &programs_with_cd,
                                        &programs_with_global,
                                    );
                                }
                            }
                            brace_depth =
                                (brace_depth + net_brace_delta_outside_quotes(masked_body)).max(0);
                        }
                    } else if opens_raw_end_block_crater(trimmed) {
                        in_raw_block = true;
                    }
                }
                out_bytes.extend_from_slice(raw_line);
                idx += 1;
                continue;
            }

            let can_parse_delimit = if profile == StageProfile::V3 {
                v3_at_stmt_start[idx]
            } else {
                !open_semi_stmt
            };
            if can_parse_delimit && let Some(new_mode) = parse_delimit_directive_crater(trimmed) {
                semicolon_mode = new_mode;
                out_bytes.extend_from_slice(raw_line);
                idx += 1;
                continue;
            }

            // Handle `///` line continuations on path assignments & file commands in `cr` mode.
            if !semicolon_mode
                && !cur_line.ends_in_block
                && (profile != StageProfile::V3 || v3_at_stmt_start[idx])
                && !trimmed.starts_with('*')
                && !trimmed.starts_with("//")
                && split_crater_continuation(masked_body).1
                && line_starts_continuation_path_cmd_for_profile(trimmed, profile)
            {
                let mut end_idx = idx;
                let mut can_join = true;
                let max_end = (idx + 8).min(lines.len());
                while end_idx + 1 < max_end && split_crater_continuation(&lines[end_idx].masked).1 {
                    end_idx += 1;
                    let next_l = &lines[end_idx];
                    if next_l.was_in_block
                        || next_l.ends_in_block
                        || parse_delimit_directive_crater(next_l.masked.trim()).is_some()
                        || opens_raw_end_block_crater(next_l.masked.trim())
                    {
                        can_join = false;
                        break;
                    }
                }
                if can_join && end_idx > idx {
                    struct ContSeg {
                        joined_start: usize,
                        joined_end: usize,
                        line_idx: usize,
                    }
                    let mut joined_view = String::new();
                    let mut joined_raw = Vec::new();
                    let mut segs: Vec<ContSeg> = Vec::new();
                    for (k, lk) in lines.iter().enumerate().take(end_idx + 1).skip(idx) {
                        if k > idx {
                            joined_view.push(' ');
                            joined_raw.push(b' ');
                        }
                        let (code_before, _) = split_crater_continuation(&lk.masked);
                        let part_len = code_before.len();
                        let js = joined_view.len();
                        joined_view.push_str(code_before);
                        joined_raw.extend_from_slice(&lk.body[..part_len]);
                        segs.push(ContSeg {
                            joined_start: js,
                            joined_end: js + part_len,
                            line_idx: k,
                        });
                    }
                    // V3: handle multi-line `net from ///` and `net install` / `ssc install ///`
                    // continuations when complete (not truncated at 8-line cap), brace-neutral,
                    // and not followed by `else`.
                    if profile == StageProfile::V3
                        && !split_crater_continuation(&lines[end_idx].masked).1
                    {
                        let cont_brace_delta: isize = lines
                            .iter()
                            .take(end_idx + 1)
                            .skip(idx)
                            .map(|lk| net_brace_delta_outside_quotes(&lk.masked))
                            .sum();
                        if cont_brace_delta == 0 && !next_is_else[end_idx] {
                            let jt = joined_view.trim();
                            if let Some(url) = detect_net_from_url(jt) {
                                net_from_is_ssc = is_ssc_repec_url(&url);
                                net_from_url = Some(url.clone());
                                if v3_net_from_should_short_circuit(
                                    &masked_lines,
                                    end_idx,
                                    None,
                                    &url,
                                    &staged_ssc,
                                    semicolon_mode,
                                    has_staged_net_install,
                                ) {
                                    let comment = "quietly display \"\" /* [crater: short-circuited offline SSC net from] */";
                                    let lead_ws =
                                        masked_body.len() - masked_body.trim_start().len();
                                    out_bytes.extend_from_slice(&raw_body[..lead_ws]);
                                    out_bytes.extend_from_slice(comment.as_bytes());
                                    out_bytes.extend_from_slice(lines[end_idx].ending);
                                    if username_chain_close_idx.is_some_and(|c| idx > c) {
                                        username_chain_close_idx = None;
                                    }
                                    transforms.push(MechanicalTransform::ShortCircuitStagedSsc {
                                        file: file_rel.clone(),
                                        line: line_num,
                                        package: "net_from_ssc".into(),
                                    });
                                    modified = true;
                                    idx = end_idx + 1;
                                    continue;
                                }
                            } else if !staged_ssc.is_empty()
                                && let Some((pkg, is_net)) = detect_install_package_line_for_profile(
                                    jt,
                                    net_from_is_ssc,
                                    net_from_url.as_deref(),
                                    StageProfile::V3,
                                )
                                && let Some(canon) = resolve_staged_install_pkg(
                                    &pkg,
                                    is_net,
                                    &staged_ssc,
                                    StageProfile::V3,
                                )
                            {
                                let comment = format!(
                                    "quietly display \"\" /* [crater: short-circuited already-staged SSC package {canon}] */"
                                );
                                let lead_ws = masked_body.len() - masked_body.trim_start().len();
                                out_bytes.extend_from_slice(&raw_body[..lead_ws]);
                                out_bytes.extend_from_slice(comment.as_bytes());
                                out_bytes.extend_from_slice(lines[end_idx].ending);
                                if username_chain_close_idx.is_some_and(|c| idx > c) {
                                    username_chain_close_idx = None;
                                }
                                transforms.push(MechanicalTransform::ShortCircuitStagedSsc {
                                    file: file_rel.clone(),
                                    line: line_num,
                                    package: canon,
                                });
                                modified = true;
                                idx = end_idx + 1;
                                continue;
                            }
                        }
                    }
                    let mut cont_prog_scope = V3ScriptScope::default();
                    let cont_v3_scope = if profile == StageProfile::V3 && in_v3_program.is_some() {
                        if let Some(ref mut prog) = in_v3_program {
                            if line_may_change_cwd(&joined_view) {
                                prog.has_cd = true;
                            }
                            let (_, pcore) = strip_stata_prefixes(joined_view.trim());
                            let pfirst = pcore
                                .split_whitespace()
                                .next()
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            if matches!(pfirst.as_str(), "global" | "gl" | "glo" | "glob" | "globa")
                            {
                                prog.has_global = true;
                            }
                        }
                        cont_prog_scope.unconditional = false;
                        &mut cont_prog_scope
                    } else {
                        if profile == StageProfile::V3 {
                            invalidate_v3_scope_on_control_stmt(
                                &joined_view,
                                &mut v3_scope,
                                &programs_with_cd,
                                &programs_with_global,
                            );
                        }
                        v3_scope.unconditional = brace_depth == 0
                            || active_bound_username_close_idx
                                .is_some_and(|end_u| idx <= end_u && brace_depth == 1);
                        &mut v3_scope
                    };
                    let edit = find_macro_or_cd_span_edit(
                        &joined_view,
                        &joined_raw,
                        line_num,
                        &full_view,
                        file_dir,
                        stage_dir,
                        &project_root,
                        &stage_index,
                        seen_cd_in_script,
                        &mkdir_targets,
                        &mut referenced_output_dirs,
                        &file_rel,
                        &mut transforms,
                        profile,
                        cont_v3_scope,
                    )
                    .or_else(|| {
                        find_file_path_span_edit(
                            &joined_view,
                            &joined_raw,
                            line_num,
                            &file_rel,
                            file_dir,
                            stage_dir,
                            &project_root,
                            &stage_index,
                            &mut referenced_output_dirs,
                            &mut transforms,
                            profile,
                            cont_v3_scope,
                        )
                    });
                    if line_may_change_cwd(&joined_view) {
                        seen_cd_in_script = true;
                        if profile == StageProfile::V3
                            && in_v3_program.is_none()
                            && line_calls_subscript(&joined_view)
                        {
                            v3_scope.bound_macro_dirs.clear();
                            if stage_index.deposit_has_cd {
                                v3_scope.known_cwd = None;
                            }
                        }
                    }
                    update_simple_local_pkg_list_state(
                        &joined_view,
                        brace_depth,
                        &mut simple_local_lists,
                    );
                    for lk in lines.iter().take(end_idx + 1).skip(idx) {
                        brace_depth =
                            (brace_depth + net_brace_delta_outside_quotes(&lk.masked)).max(0);
                    }
                    if let Some((es, ee, rep)) = edit
                        && let Some(seg) = segs
                            .iter()
                            .find(|sg| es >= sg.joined_start && ee <= sg.joined_end)
                    {
                        let phys_s = es - seg.joined_start;
                        let phys_e = ee - seg.joined_start;
                        for (k, lk) in lines.iter().enumerate().take(end_idx + 1).skip(idx) {
                            if k == seg.line_idx {
                                out_bytes.extend_from_slice(&lk.body[..phys_s]);
                                out_bytes.extend_from_slice(&rep);
                                out_bytes.extend_from_slice(&lk.body[phys_e..]);
                                out_bytes.extend_from_slice(lk.ending);
                            } else {
                                out_bytes.extend_from_slice(lk.raw);
                            }
                        }
                        modified = true;
                        idx = end_idx + 1;
                        continue;
                    }
                    for lk in lines.iter().take(end_idx + 1).skip(idx) {
                        out_bytes.extend_from_slice(lk.raw);
                    }
                    idx = end_idx + 1;
                    continue;
                }
            }

            // Determine the exact single-statement byte slice eligible for rewriting on this line.
            let stmt_end_opt: Option<usize> = if semicolon_mode {
                if profile == StageProfile::V3 && !v3_at_stmt_start[idx] {
                    None
                } else if profile != StageProfile::V3 && open_semi_stmt {
                    if find_top_level_semi(masked_body).is_some() {
                        open_semi_stmt = false;
                    }
                    None
                } else if trimmed.starts_with("//") {
                    None
                } else if let Some(semi_pos) = find_top_level_semi(masked_body) {
                    if trimmed.starts_with('*') {
                        None
                    } else {
                        Some(semi_pos)
                    }
                } else {
                    // Block headers (`if ... {`, `foreach ... {`) and closing braces (`}`) in
                    // `#delimit ;` mode terminate without `;` and do not open a multi-line
                    // semicolon statement (so a following `#delimit cr` is recognized cleanly).
                    let no_comment = strip_inline_slash_comment(masked_body).trim();
                    if !trimmed.starts_with('*') && no_comment.ends_with('{') {
                        Some(masked_body.len())
                    } else if !trimmed.starts_with('*')
                        && (no_comment == "}" || no_comment.ends_with('}'))
                    {
                        None
                    } else {
                        if profile != StageProfile::V3 && !trimmed.starts_with('*') {
                            open_semi_stmt = true;
                        }
                        None
                    }
                }
            } else if trimmed.starts_with('*') || trimmed.starts_with("//") {
                None
            } else {
                Some(masked_body.len())
            };

            let update_trailing_state = |slice: &str,
                                         nf: &mut bool,
                                         nf_url: &mut Option<String>,
                                         raw_blk: &mut bool,
                                         v3_sc: &mut V3ScriptScope,
                                         seen_cd: &mut bool,
                                         in_prog: &mut Option<V3ProgramBody>,
                                         prog_cd: &mut BTreeSet<String>,
                                         prog_gl: &mut BTreeSet<String>,
                                         cur_depth: isize| {
                for seg in split_top_level_semis(slice) {
                    let t = seg.trim();
                    if t.is_empty() || t.starts_with('*') || t.starts_with("//") {
                        continue;
                    }
                    if let Some(url) = detect_net_from_url(t) {
                        *nf = is_ssc_repec_url(&url);
                        *nf_url = Some(url);
                    }
                    if opens_raw_end_block_crater(t) {
                        *raw_blk = true;
                        if profile == StageProfile::V3 {
                            break;
                        }
                    }
                    if profile == StageProfile::V3 {
                        if let Some(prog) = in_prog.as_mut() {
                            if cur_depth <= prog.start_depth && t.eq_ignore_ascii_case("end") {
                                let finished = in_prog.take().unwrap();
                                if finished.has_cd {
                                    prog_cd.insert(finished.name.clone());
                                }
                                if finished.has_global {
                                    prog_gl.insert(finished.name);
                                }
                            } else {
                                if line_may_change_cwd(t) {
                                    prog.has_cd = true;
                                }
                                let (_, pcore) = strip_stata_prefixes(t);
                                let pfirst = pcore
                                    .split_whitespace()
                                    .next()
                                    .unwrap_or("")
                                    .to_ascii_lowercase();
                                if matches!(
                                    pfirst.as_str(),
                                    "global" | "gl" | "glo" | "glob" | "globa"
                                ) {
                                    prog.has_global = true;
                                }
                            }
                        } else if let Some(prog_name) = parse_program_define_name(t) {
                            *in_prog = Some(V3ProgramBody {
                                name: prog_name,
                                start_depth: cur_depth,
                                has_cd: false,
                                has_global: false,
                            });
                        } else {
                            invalidate_v3_scope_on_trailing_semi_stmt(
                                t, v3_sc, seen_cd, prog_cd, prog_gl,
                            );
                        }
                    }
                }
            };

            // Under V3, never rewrite a continuation line (either after `///` in `cr` mode or
            // mid-statement / mid-`*`-comment in `#delimit ;` mode) as a fresh statement, while
            // still conservatively invalidating tracked CWD/macro scope when the continued clause
            // invokes `cd`, `do`/`run`/`include`, a local program, or a macro reassignment.
            if profile == StageProfile::V3 && !v3_at_stmt_start[idx] {
                let cur_depth = brace_depth;
                if !trimmed.starts_with('*') && !trimmed.starts_with("//") {
                    let head = find_top_level_semi(masked_body)
                        .filter(|_| semicolon_mode)
                        .map_or(masked_body.as_str(), |p| &masked_body[..p]);
                    let head_clean = split_crater_continuation(head).0.trim();
                    if !head_clean.is_empty() {
                        if let Some(ref mut prog) = in_v3_program {
                            if line_may_change_cwd(head_clean) {
                                prog.has_cd = true;
                            }
                            let (_, pcore) = strip_stata_prefixes(head_clean);
                            let pfirst = pcore
                                .split_whitespace()
                                .next()
                                .unwrap_or("")
                                .to_ascii_lowercase();
                            if matches!(pfirst.as_str(), "global" | "gl" | "glo" | "glob" | "globa")
                            {
                                prog.has_global = true;
                            }
                        } else {
                            invalidate_v3_scope_on_trailing_semi_stmt(
                                head_clean,
                                &mut v3_scope,
                                &mut seen_cd_in_script,
                                &programs_with_cd,
                                &programs_with_global,
                            );
                        }
                    }
                }
                if semicolon_mode
                    && let Some(semi_pos) = find_top_level_semi(masked_body)
                    && semi_pos + 1 < masked_body.len()
                {
                    update_trailing_state(
                        &masked_body[semi_pos + 1..],
                        &mut net_from_is_ssc,
                        &mut net_from_url,
                        &mut in_raw_block,
                        &mut v3_scope,
                        &mut seen_cd_in_script,
                        &mut in_v3_program,
                        &mut programs_with_cd,
                        &mut programs_with_global,
                        cur_depth,
                    );
                }
                if !trimmed.starts_with('*') && !trimmed.starts_with("//") {
                    brace_depth =
                        (brace_depth + net_brace_delta_outside_quotes(masked_body)).max(0);
                }
                out_bytes.extend_from_slice(raw_line);
                idx += 1;
                continue;
            }

            let Some(stmt_end) = stmt_end_opt else {
                let cur_depth = brace_depth;
                if semicolon_mode {
                    update_trailing_state(
                        masked_body,
                        &mut net_from_is_ssc,
                        &mut net_from_url,
                        &mut in_raw_block,
                        &mut v3_scope,
                        &mut seen_cd_in_script,
                        &mut in_v3_program,
                        &mut programs_with_cd,
                        &mut programs_with_global,
                        cur_depth,
                    );
                }
                if !trimmed.starts_with('*') && !trimmed.starts_with("//") {
                    brace_depth =
                        (brace_depth + net_brace_delta_outside_quotes(masked_body)).max(0);
                }
                out_bytes.extend_from_slice(raw_line);
                idx += 1;
                continue;
            };
            let stmt_view = &masked_body[..stmt_end];
            let stmt_trimmed = stmt_view.trim();
            let trailing_semi_slice = if semicolon_mode && stmt_end < masked_body.len() {
                Some(&masked_body[stmt_end + 1..])
            } else {
                None
            };
            let line_brace_depth = brace_depth;
            brace_depth = (brace_depth + net_brace_delta_outside_quotes(masked_body)).max(0);
            update_simple_local_pkg_list_state(
                stmt_view,
                line_brace_depth,
                &mut simple_local_lists,
            );

            if opens_raw_end_block_crater(stmt_trimmed) {
                in_raw_block = true;
                out_bytes.extend_from_slice(raw_line);
                idx += 1;
                continue;
            }
            if profile == StageProfile::V3 {
                if let Some(ref mut prog) = in_v3_program {
                    if line_brace_depth <= prog.start_depth
                        && stmt_trimmed.eq_ignore_ascii_case("end")
                    {
                        let finished = in_v3_program.take().unwrap();
                        if finished.has_cd {
                            programs_with_cd.insert(finished.name.clone());
                        }
                        if finished.has_global {
                            programs_with_global.insert(finished.name);
                        }
                    } else {
                        if line_may_change_cwd(stmt_view) {
                            prog.has_cd = true;
                        }
                        let (_, pcore) = strip_stata_prefixes(stmt_trimmed);
                        let pfirst = pcore
                            .split_whitespace()
                            .next()
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        if matches!(pfirst.as_str(), "global" | "gl" | "glo" | "glob" | "globa") {
                            prog.has_global = true;
                        }
                    }
                } else if let Some(prog_name) = parse_program_define_name(stmt_trimmed) {
                    in_v3_program = Some(V3ProgramBody {
                        name: prog_name,
                        start_depth: line_brace_depth,
                        has_cd: false,
                        has_global: false,
                    });
                }
            }
            if let Some(url) = detect_net_from_url(stmt_trimmed) {
                let is_ssc = is_ssc_repec_url(&url);
                net_from_is_ssc = is_ssc;
                net_from_url = Some(url.clone());
                let should_short_circuit = if profile == StageProfile::V3 {
                    !cur_line.ends_in_block
                        && !next_is_else[idx]
                        && v3_net_from_should_short_circuit(
                            &masked_lines,
                            idx,
                            trailing_semi_slice,
                            &url,
                            &staged_ssc,
                            semicolon_mode,
                            has_staged_net_install,
                        )
                } else {
                    is_ssc && has_staged_net_install
                };
                if should_short_circuit {
                    let comment = if profile == StageProfile::V3 {
                        "quietly display \"\" /* [crater: short-circuited offline SSC net from] */"
                    } else {
                        "/* [crater: short-circuited offline SSC net from] */"
                    };
                    let lead_ws = stmt_view.len() - stmt_view.trim_start().len();
                    out_bytes.extend_from_slice(&raw_body[..lead_ws]);
                    out_bytes.extend_from_slice(comment.as_bytes());
                    // Under V3, `quietly display ""` is a real statement so keep `;` in `#delimit ;` mode.
                    let after_idx = if profile == StageProfile::V3 {
                        stmt_end
                    } else if semicolon_mode && stmt_end < raw_body.len() {
                        stmt_end + 1
                    } else {
                        stmt_end
                    };
                    out_bytes.extend_from_slice(&raw_body[after_idx..]);
                    out_bytes.extend_from_slice(line_ending);
                    if profile == StageProfile::V3
                        && username_chain_close_idx.is_some_and(|c| idx > c)
                    {
                        username_chain_close_idx = None;
                    }
                    if let Some(ts) = trailing_semi_slice {
                        update_trailing_state(
                            ts,
                            &mut net_from_is_ssc,
                            &mut net_from_url,
                            &mut in_raw_block,
                            &mut v3_scope,
                            &mut seen_cd_in_script,
                            &mut in_v3_program,
                            &mut programs_with_cd,
                            &mut programs_with_global,
                            line_brace_depth,
                        );
                    }
                    transforms.push(MechanicalTransform::ShortCircuitStagedSsc {
                        file: file_rel.clone(),
                        line: line_num,
                        package: "net_from_ssc".into(),
                    });
                    modified = true;
                    idx += 1;
                    continue;
                }
            }

            // (a0) Literal `foreach` install loop detection:
            //      - If ALL literal packages are already staged: activate `active_foreach_install`
            //        so inner `ssc install `<var>'` statements short-circuit safely (leaving braces
            //        and any non-install commands untouched).
            //      - If SOME literal packages are staged and loop body is pure-install only:
            //        filter staged packages out of the inline literal list.
            if !staged_ssc.is_empty()
                && active_foreach_install.is_none()
                && let Some(fe) = parse_foreach_install_header(stmt_view, &simple_local_lists)
                && let Some(close_idx) = find_matching_brace_line(&masked_lines, idx)
            {
                let (has_var_install, is_pure_install) = inspect_foreach_install_body(
                    &masked_lines[idx + 1..close_idx],
                    &fe.var_name,
                    net_from_is_ssc,
                );
                if has_var_install {
                    let staged_hits: Vec<String> = fe
                        .items
                        .iter()
                        .filter(|p| staged_ssc.contains(*p))
                        .cloned()
                        .collect();
                    let unstaged_hits: Vec<String> = fe
                        .items
                        .iter()
                        .filter(|p| !staged_ssc.contains(*p))
                        .cloned()
                        .collect();
                    if unstaged_hits.is_empty() {
                        active_foreach_install =
                            Some((fe.var_name, close_idx, staged_hits.join(",")));
                    } else if is_pure_install
                        && !staged_hits.is_empty()
                        && let Some((is, ie)) = fe.inline_items_span
                    {
                        let replacement = unstaged_hits.join(" ");
                        out_bytes.extend_from_slice(&raw_body[..is]);
                        out_bytes.extend_from_slice(replacement.as_bytes());
                        out_bytes.extend_from_slice(&raw_body[ie..]);
                        out_bytes.extend_from_slice(line_ending);
                        for pkg in staged_hits {
                            transforms.push(MechanicalTransform::ShortCircuitStagedSsc {
                                file: file_rel.clone(),
                                line: line_num,
                                package: pkg,
                            });
                        }
                        modified = true;
                        idx += 1;
                        continue;
                    }
                }
            }

            // (a1) Short-circuit `ssc install` / verified `net install` (directly, inside an
            //      all-staged literal `foreach` loop, or via single-line `if _rc ... ssc install`
            //      not followed by `else`), plus [V3] offline `adoupdate`/`update query`, using a
            //      `/* ... */` block comment safe in both `cr` and `#delimit ;` modes.
            let active_fe_var = active_foreach_install.as_ref().map(|(v, _, _)| v.as_str());
            let v3_safe_inline = profile != StageProfile::V3 || !cur_line.ends_in_block;
            let short_circuit_pkg: Option<String> = if !staged_ssc.is_empty() && v3_safe_inline {
                if let Some((pkg, is_net)) = detect_install_package_line_for_profile(
                    stmt_trimmed,
                    net_from_is_ssc,
                    net_from_url.as_deref(),
                    profile,
                ) && let Some(canon) =
                    resolve_staged_install_pkg(&pkg, is_net, &staged_ssc, profile)
                {
                    Some(canon)
                } else if let Some(var) = active_fe_var
                    && detect_install_package_var_line(stmt_trimmed, net_from_is_ssc, var)
                {
                    Some(format!(
                        "foreach({})",
                        active_foreach_install
                            .as_ref()
                            .map_or("", |(_, _, lbl)| lbl.as_str())
                    ))
                } else if !next_is_else[idx]
                    && let Some((pkg_or_var, is_var, is_net)) =
                        detect_if_rc_install_package_line_for_profile(
                            stmt_trimmed,
                            net_from_is_ssc,
                            net_from_url.as_deref(),
                            active_fe_var,
                            profile,
                        )
                {
                    if is_var {
                        Some(format!(
                            "foreach({})",
                            active_foreach_install
                                .as_ref()
                                .map_or("", |(_, _, lbl)| lbl.as_str())
                        ))
                    } else {
                        resolve_staged_install_pkg(&pkg_or_var, is_net, &staged_ssc, profile)
                    }
                } else if profile == StageProfile::V3
                    && !next_is_else[idx]
                    && let Some(upd) = detect_offline_adoupdate_line(stmt_trimmed)
                {
                    Some(upd.to_string())
                } else {
                    None
                }
            } else if profile == StageProfile::V3
                && !cur_line.ends_in_block
                && !next_is_else[idx]
                && let Some(upd) = detect_offline_adoupdate_line(stmt_trimmed)
            {
                Some(upd.to_string())
            } else {
                None
            };
            if let Some(pkg) = short_circuit_pkg {
                let comment = if profile == StageProfile::V3 {
                    format!(
                        "quietly display \"\" /* [crater: short-circuited already-staged SSC package {pkg}] */"
                    )
                } else {
                    format!("/* [crater: short-circuited already-staged SSC package {pkg}] */")
                };
                let lead_ws = stmt_view.len() - stmt_view.trim_start().len();
                out_bytes.extend_from_slice(&raw_body[..lead_ws]);
                out_bytes.extend_from_slice(comment.as_bytes());
                // Under V3, `quietly display ""` is a real statement so keep `;` in `#delimit ;` mode.
                let after_idx = if profile == StageProfile::V3 {
                    stmt_end
                } else if semicolon_mode && stmt_end < raw_body.len() {
                    stmt_end + 1
                } else {
                    stmt_end
                };
                out_bytes.extend_from_slice(&raw_body[after_idx..]);
                out_bytes.extend_from_slice(line_ending);
                if profile == StageProfile::V3 && username_chain_close_idx.is_some_and(|c| idx > c)
                {
                    username_chain_close_idx = None;
                }
                if let Some(ts) = trailing_semi_slice {
                    update_trailing_state(
                        ts,
                        &mut net_from_is_ssc,
                        &mut net_from_url,
                        &mut in_raw_block,
                        &mut v3_scope,
                        &mut seen_cd_in_script,
                        &mut in_v3_program,
                        &mut programs_with_cd,
                        &mut programs_with_global,
                        line_brace_depth,
                    );
                }
                transforms.push(MechanicalTransform::ShortCircuitStagedSsc {
                    file: file_rel.clone(),
                    line: line_num,
                    package: pkg,
                });
                modified = true;
                idx += 1;
                continue;
            }

            // (a1b) Under V3, symmetrically short-circuit uncaptured interactive GUI-only viewer /
            //       clear commands (`cls`, `browse`/`br`, `edit`, `window manage`) that succeed as
            //       no-ops on desktop Stata but fail `r(199)` on Linux batch `stata-se -b`.
            //       Emits `quietly display ""` (preserving `_rc` and keeping single-line programs
            //       non-empty across both `stata-se` and `rustata-cli`).
            if profile == StageProfile::V3
                && !cur_line.ends_in_block
                && !next_is_else[idx]
                && let Some((gui_label, first_tok)) = detect_batch_gui_noop_line(stmt_trimmed)
                && !defined_programs_lower.contains(&first_tok)
                && !defined_programs_lower.contains(gui_label)
                && !stage_index
                    .deposit_defined_programs_lower
                    .contains(&first_tok)
                && !stage_index
                    .deposit_defined_programs_lower
                    .contains(gui_label)
                && !stage_index.ado_basenames.contains(&first_tok)
                && !stage_index.ado_basenames.contains(gui_label)
                && !staged_ssc.contains(&first_tok)
                && !staged_ssc.contains(gui_label)
            {
                let comment = format!(
                    "quietly display \"\" /* [crater: short-circuited batch GUI no-op {gui_label}] */"
                );
                let lead_ws = stmt_view.len() - stmt_view.trim_start().len();
                out_bytes.extend_from_slice(&raw_body[..lead_ws]);
                out_bytes.extend_from_slice(comment.as_bytes());
                // Preserve `;` at `stmt_end` in `#delimit ;` mode because `quietly display ""`
                // is an executable statement.
                let after_idx = stmt_end;
                out_bytes.extend_from_slice(&raw_body[after_idx..]);
                out_bytes.extend_from_slice(line_ending);
                if username_chain_close_idx.is_some_and(|c| idx > c) {
                    username_chain_close_idx = None;
                }
                if let Some(ts) = trailing_semi_slice {
                    update_trailing_state(
                        ts,
                        &mut net_from_is_ssc,
                        &mut net_from_url,
                        &mut in_raw_block,
                        &mut v3_scope,
                        &mut seen_cd_in_script,
                        &mut in_v3_program,
                        &mut programs_with_cd,
                        &mut programs_with_global,
                        line_brace_depth,
                    );
                }
                transforms.push(MechanicalTransform::ShortCircuitGuiNoop {
                    file: file_rel.clone(),
                    line: line_num,
                    command: gui_label.to_string(),
                });
                modified = true;
                idx += 1;
                continue;
            }

            // (a2) Mechanically bind verified `if c(username) == "..."` path-only selector blocks
            //      to `1` consistently for a SINGLE author across the entire script (never mixing
            //      two different authors across separate chains and never activating analysis blocks).
            if let Some(prev_close) = username_chain_close_idx
                && idx > prev_close
                && !trimmed.starts_with('}')
            {
                if let Some((_, _, next_close, _)) =
                    detect_username_root_selector(stmt_view, idx, &masked_lines)
                {
                    username_chain_close_idx = Some(next_close);
                    out_bytes.extend_from_slice(raw_line);
                    idx += 1;
                    continue;
                } else if !trimmed.to_ascii_lowercase().starts_with("else") {
                    username_chain_close_idx = None;
                }
            }
            if username_chain_close_idx.is_none()
                && let Some((cs, ce, close_idx, literals)) =
                    detect_username_root_selector(stmt_view, idx, &masked_lines)
            {
                let author_matches = match &bound_username_literals {
                    None => true,
                    Some(prev_lits) => !prev_lits.is_disjoint(&literals),
                };
                if author_matches {
                    let orig_cond = decode_raw_path_text(&raw_body[cs..ce]);
                    out_bytes.extend_from_slice(&raw_body[..cs]);
                    // Separate tight `if(` spelling with a space so `if(c(username)=="alice") {`
                    // becomes valid `if 1 {` rather than invalid `if1 {`.
                    if cs > 0 && !raw_body[cs - 1].is_ascii_whitespace() {
                        out_bytes.push(b' ');
                    }
                    out_bytes.extend_from_slice(b"1");
                    if ce < raw_body.len()
                        && !raw_body[ce].is_ascii_whitespace()
                        && raw_body[ce] != b'{'
                        && raw_body[ce] != b';'
                    {
                        out_bytes.push(b' ');
                    }
                    // For single-line `if c(username) == "alice" global root "/Users/alice/paper"`,
                    // also bind any hardcoded path assignment on the tail of the SAME line.
                    v3_scope.unconditional = line_brace_depth == 0;
                    if close_idx == idx
                        && ce < stmt_view.len()
                        && let Some((es, ee, rep)) = find_macro_or_cd_span_edit(
                            &stmt_view[ce..],
                            &raw_body[ce..],
                            line_num,
                            &full_view,
                            file_dir,
                            stage_dir,
                            &project_root,
                            &stage_index,
                            seen_cd_in_script,
                            &mkdir_targets,
                            &mut referenced_output_dirs,
                            &file_rel,
                            &mut transforms,
                            profile,
                            &mut v3_scope,
                        )
                    {
                        out_bytes.extend_from_slice(&raw_body[ce..ce + es]);
                        out_bytes.extend_from_slice(&rep);
                        out_bytes.extend_from_slice(&raw_body[ce + ee..]);
                    } else {
                        out_bytes.extend_from_slice(&raw_body[ce..]);
                    }
                    if close_idx == idx
                        && ce < stmt_view.len()
                        && line_may_change_cwd(&stmt_view[ce..])
                    {
                        seen_cd_in_script = true;
                        if profile == StageProfile::V3 && line_calls_subscript(&stmt_view[ce..]) {
                            v3_scope.bound_macro_dirs.clear();
                            if stage_index.deposit_has_cd {
                                v3_scope.known_cwd = None;
                            }
                        }
                    }
                    out_bytes.extend_from_slice(line_ending);
                    if let Some(ts) = trailing_semi_slice {
                        update_trailing_state(
                            ts,
                            &mut net_from_is_ssc,
                            &mut net_from_url,
                            &mut in_raw_block,
                            &mut v3_scope,
                            &mut seen_cd_in_script,
                            &mut in_v3_program,
                            &mut programs_with_cd,
                            &mut programs_with_global,
                            line_brace_depth,
                        );
                    }
                    transforms.push(MechanicalTransform::BindUsernameRoot {
                        file: file_rel.clone(),
                        line: line_num,
                        from: orig_cond,
                        to: "1".into(),
                    });
                    if bound_username_literals.is_none() {
                        bound_username_literals = Some(literals);
                    }
                    username_chain_close_idx = Some(close_idx);
                    if close_idx > idx {
                        active_bound_username_close_idx = Some(close_idx);
                    }
                    modified = true;
                    idx += 1;
                    continue;
                }
            }

            // (b) Exact span edit for `global`/`local`/`cd`/`chdir`/`adopath` hardcoded paths.
            let mut program_isolated_scope = V3ScriptScope::default();
            let active_v3_scope = if profile == StageProfile::V3 && in_v3_program.is_some() {
                program_isolated_scope.unconditional = false;
                &mut program_isolated_scope
            } else {
                if profile == StageProfile::V3 {
                    invalidate_v3_scope_on_control_stmt(
                        stmt_view,
                        &mut v3_scope,
                        &programs_with_cd,
                        &programs_with_global,
                    );
                }
                v3_scope.unconditional = line_brace_depth == 0
                    || active_bound_username_close_idx
                        .is_some_and(|end_u| idx <= end_u && line_brace_depth == 1);
                &mut v3_scope
            };
            let may_change_cwd = line_may_change_cwd(stmt_view);
            if let Some((es, ee, rep)) = find_macro_or_cd_span_edit(
                stmt_view,
                raw_body,
                line_num,
                &full_view,
                file_dir,
                stage_dir,
                &project_root,
                &stage_index,
                seen_cd_in_script,
                &mkdir_targets,
                &mut referenced_output_dirs,
                &file_rel,
                &mut transforms,
                profile,
                active_v3_scope,
            ) {
                if may_change_cwd {
                    seen_cd_in_script = true;
                }
                out_bytes.extend_from_slice(&raw_body[..es]);
                out_bytes.extend_from_slice(&rep);
                out_bytes.extend_from_slice(&raw_body[ee..]);
                out_bytes.extend_from_slice(line_ending);
                if let Some(ts) = trailing_semi_slice {
                    update_trailing_state(
                        ts,
                        &mut net_from_is_ssc,
                        &mut net_from_url,
                        &mut in_raw_block,
                        &mut v3_scope,
                        &mut seen_cd_in_script,
                        &mut in_v3_program,
                        &mut programs_with_cd,
                        &mut programs_with_global,
                        line_brace_depth,
                    );
                }
                modified = true;
                idx += 1;
                continue;
            }
            if may_change_cwd {
                seen_cd_in_script = true;
                if profile == StageProfile::V3
                    && in_v3_program.is_none()
                    && line_calls_subscript(stmt_view)
                {
                    v3_scope.bound_macro_dirs.clear();
                    if stage_index.deposit_has_cd {
                        v3_scope.known_cwd = None;
                    }
                }
            }

            // (c) Exact span edit for primary syntactic file-path operand rebinding.
            let active_v3_scope_ro: &V3ScriptScope =
                if profile == StageProfile::V3 && in_v3_program.is_some() {
                    &program_isolated_scope
                } else {
                    &v3_scope
                };
            if let Some((es, ee, rep)) = find_file_path_span_edit(
                stmt_view,
                raw_body,
                line_num,
                &file_rel,
                file_dir,
                stage_dir,
                &project_root,
                &stage_index,
                &mut referenced_output_dirs,
                &mut transforms,
                profile,
                active_v3_scope_ro,
            ) {
                out_bytes.extend_from_slice(&raw_body[..es]);
                out_bytes.extend_from_slice(&rep);
                out_bytes.extend_from_slice(&raw_body[ee..]);
                out_bytes.extend_from_slice(line_ending);
                if let Some(ts) = trailing_semi_slice {
                    update_trailing_state(
                        ts,
                        &mut net_from_is_ssc,
                        &mut net_from_url,
                        &mut in_raw_block,
                        &mut v3_scope,
                        &mut seen_cd_in_script,
                        &mut in_v3_program,
                        &mut programs_with_cd,
                        &mut programs_with_global,
                        line_brace_depth,
                    );
                }
                modified = true;
                idx += 1;
                continue;
            }

            if let Some(ts) = trailing_semi_slice {
                update_trailing_state(
                    ts,
                    &mut net_from_is_ssc,
                    &mut net_from_url,
                    &mut in_raw_block,
                    &mut v3_scope,
                    &mut seen_cd_in_script,
                    &mut in_v3_program,
                    &mut programs_with_cd,
                    &mut programs_with_global,
                    line_brace_depth,
                );
            }
            out_bytes.extend_from_slice(raw_line);
            idx += 1;
        }

        if modified {
            std::fs::write(do_path, &out_bytes)
                .map_err(|e| format!("failed to write staged script {}: {e}", do_path.display()))?;
        }
    }

    // 2. Auto-create referenced missing output subdirectories strictly inside `stage_dir`.
    let entry_dir = stage_dir
        .join(entry_rel)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_else(|| project_root.clone());
    let mut created_dirs = Vec::new();
    let mut base_targets = vec![project_root.clone()];
    if entry_dir != project_root && entry_dir.starts_with(stage_dir) {
        base_targets.push(entry_dir);
    }
    for rel_dir in &referenced_output_dirs {
        if rel_dir.is_empty()
            || rel_dir.starts_with('/')
            || rel_dir.contains("..")
            || rel_dir.contains('\\')
            || conflicts_with_uncaptured_mkdir(rel_dir, &deposit_uncaptured_mkdirs)
        {
            continue;
        }
        for base in &base_targets {
            let dest = base.join(rel_dir);
            if dest.starts_with(stage_dir) && !dest.exists() {
                std::fs::create_dir_all(&dest).map_err(|e| {
                    format!("failed to create staged output dir {}: {e}", dest.display())
                })?;
                let shown = dest
                    .strip_prefix(stage_dir)
                    .unwrap_or(&dest)
                    .display()
                    .to_string();
                created_dirs.push(shown);
            }
        }
    }
    if !created_dirs.is_empty() {
        created_dirs.sort();
        created_dirs.dedup();
        transforms.push(MechanicalTransform::CreateOutputDirs { dirs: created_dirs });
    }

    // 3. Single-`.dta` Dataverse auto-preload (`AutoPreloadLoneDta`): strictly when a deposit has
    //    exactly 1 `.do` + 1 `.dta` and the `.do` contains no data-loading/consuming command,
    //    prepend `use "<dta>", clear` symmetrically (byte-preserving and before `#delimit ;`).
    //    Under V3, prefer primary files outside `__zip_*` isolation folders when non-empty so an
    //    isolated duplicate `.dta`/`.do` never disables V2's lone-`.dta` preload.
    let (eff_do_files, eff_dta_files): (Vec<&PathBuf>, Vec<&PathBuf>) =
        if profile == StageProfile::V3 {
            let prim_do: Vec<&PathBuf> = stage_index
                .do_files
                .iter()
                .filter(|p| !is_under_zip_isolation_dir(p, stage_dir))
                .collect();
            let prim_dta: Vec<&PathBuf> = stage_index
                .dta_files
                .iter()
                .filter(|p| !is_under_zip_isolation_dir(p, stage_dir))
                .collect();
            (
                if !prim_do.is_empty() {
                    prim_do
                } else {
                    stage_index.do_files.iter().collect()
                },
                if !prim_dta.is_empty() {
                    prim_dta
                } else {
                    stage_index.dta_files.iter().collect()
                },
            )
        } else {
            (
                stage_index.do_files.iter().collect(),
                stage_index.dta_files.iter().collect(),
            )
        };
    if eff_do_files.len() == 1 && eff_dta_files.len() == 1 {
        let lone_do = eff_do_files[0];
        let lone_dta = eff_dta_files[0];
        let bytes = std::fs::read(lone_do)
            .map_err(|e| format!("failed to read staged script {}: {e}", lone_do.display()))?;
        let view = ascii_index_view(&bytes);
        if !script_loads_or_generates_data(&view) {
            let updated = prepend_lone_dta_use_bytes(&bytes, lone_dta);
            std::fs::write(lone_do, &updated).map_err(|e| {
                format!(
                    "failed to write preloaded script {}: {e}",
                    lone_do.display()
                )
            })?;
            transforms.push(MechanicalTransform::AutoPreloadLoneDta {
                file: lone_do
                    .strip_prefix(stage_dir)
                    .unwrap_or(lone_do)
                    .display()
                    .to_string(),
                dta: lone_dta
                    .strip_prefix(stage_dir)
                    .unwrap_or(lone_dta)
                    .display()
                    .to_string(),
            });
        }
    }

    Ok(transforms)
}

/// Classify a `stata-se` qualification run into the empirical replicability failure taxonomy.
#[must_use]
pub fn classify_stata_failure(rc: i32, log: &str, timed_out: bool) -> StataQualCategory {
    if timed_out {
        return StataQualCategory::Timeout;
    }
    if rc == 0 {
        return StataQualCategory::Pass;
    }
    let low = log.to_ascii_lowercase();
    if low.contains("rsource")
        || low.contains("python")
        || low.contains("matlab")
        || low.contains("julia")
        || (low.contains("shell ") && rc != 0)
    {
        return StataQualCategory::NonStataDependency;
    }
    if rc == 170 {
        return StataQualCategory::HardcodedPath;
    }
    if rc == 631 {
        if low.contains("ssc ") || low.contains("net ") || low.contains("ado") {
            return StataQualCategory::MissingSscPackage;
        }
        return StataQualCategory::MissingData;
    }
    if rc == 199 || low.contains("unrecognized command") {
        // Check if an SSC package command caused r(199).
        for line in log.lines() {
            if let Some(cmd) = line.trim().strip_prefix("command ")
                && let Some(first) = cmd.split_whitespace().next()
                && super::census::classify_ssc_command(&first.to_ascii_lowercase()).is_some()
            {
                return StataQualCategory::MissingSscPackage;
            }
        }
        if low.contains("ssc") || low.contains("unrecognized command") {
            return StataQualCategory::MissingSscPackage;
        }
    }
    if rc == 601 || rc == 603 || low.contains("not found") && low.contains("file ") {
        if log_contains_hardcoded_path_prefix(&low) {
            return StataQualCategory::HardcodedPath;
        }
        return StataQualCategory::MissingData;
    }
    if rc == 9 || low.contains("version") && low.contains("not supported") {
        return StataQualCategory::VersionDrift;
    }
    StataQualCategory::OtherStataError(rc)
}

/// Detect whether a lowercase Stata error log references a hardcoded author path (Windows drive,
/// macOS `/users/`/`/volumes/`, Dropbox, or a POSIX absolute root `/home/`, `/data/`, `/project/`,
/// `/projects/`, `/scratch/` anchored at the start of a path token — never matching relative
/// `../data/panel.dta` or disposable stage paths containing `/project/` or `rustata-crater`).
fn log_contains_hardcoded_path_prefix(low: &str) -> bool {
    if low.contains("c:\\")
        || low.contains("d:\\")
        || low.contains("c:/")
        || low.contains("d:/")
        || low.contains("/volumes/")
        || low.contains("dropbox")
    {
        return true;
    }
    const POSIX_PREFIXES: &[&str] = &[
        "/users/",
        "/home/",
        "/data/",
        "/project/",
        "/projects/",
        "/scratch/",
    ];
    let bytes = low.as_bytes();
    for pfx in POSIX_PREFIXES {
        for (idx, _) in low.match_indices(pfx) {
            let anchored = idx == 0
                || matches!(
                    bytes[idx - 1],
                    b' ' | b'\t' | b'\n' | b'\r' | b'"' | b'\'' | b'`' | b'('
                );
            if !anchored {
                continue;
            }
            let tok_end = low[idx..]
                .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ')'))
                .map_or(low.len(), |rel| idx + rel);
            let tok = &low[idx..tok_end];
            if tok.contains("rustata-crater")
                || tok.contains("crater-stage")
                || tok.contains("/.tmp")
            {
                continue;
            }
            return true;
        }
    }
    false
}

/// Extract a sanitized single-token missing command or SSC package identifier from a transient
/// `stata-se` log for `MissingSscPackage` failures (`r(199)` / `r(631)`).
///
/// Strictly returns ONLY a validated lowercase ASCII Stata identifier (`2..=32` chars, never
/// macros, paths, DOIs, or log snippets) and MUST ONLY be retained for Dev-bucket DOIs.
#[must_use]
pub fn extract_missing_command_hint(rc: i32, log: &str) -> Option<String> {
    let clean_ident = |raw: &str| -> Option<String> {
        if has_stata_macro_ref(raw) {
            return None;
        }
        let tok = raw
            .trim()
            .trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_')
            .to_ascii_lowercase();
        if tok.len() < 2
            || tok.len() > 32
            || !tok
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            || !tok.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
        {
            return None;
        }
        Some(tok)
    };

    if rc == 199 {
        for line in log.lines().rev() {
            let t = line.trim();
            let low = t.to_ascii_lowercase();
            // Standard Stata message: `command <name> is unrecognized`
            if let Some(after) = low.strip_prefix("command ")
                && let Some(before) = after.strip_suffix(" is unrecognized")
                && let Some(tok) = clean_ident(before)
            {
                return Some(tok);
            }
            if let Some(after) = low.strip_prefix("unrecognized command:")
                && let Some(first) = after.split_whitespace().next()
                && let Some(tok) = clean_ident(first)
            {
                return Some(tok);
            }
        }
    }
    if rc == 631 {
        for line in log.lines().rev() {
            let t = line.trim().trim_start_matches('.').trim();
            let (_, core) = strip_stata_prefixes(t);
            let main = core.split(',').next().unwrap_or(core);
            let toks: Vec<&str> = main.split_whitespace().collect();
            if toks.len() >= 3 {
                let c0 = toks[0].to_ascii_lowercase();
                let c1 = toks[1].to_ascii_lowercase();
                let is_ssc = c0 == "ssc"
                    && matches!(
                        c1.as_str(),
                        "inst" | "insta" | "instal" | "install" | "desc" | "describe"
                    );
                let is_net = c0 == "net" && matches!(c1.as_str(), "install" | "get");
                if (is_ssc || is_net)
                    && let Some(tok) = clean_ident(toks[2])
                {
                    return Some(tok);
                }
                if c0 == "net"
                    && c1 == "sj"
                    && toks.len() >= 4
                    && let Some(tok) = clean_ident(toks[3])
                {
                    return Some(tok);
                }
            }
        }
    }
    None
}

/// Normalize a Rustata error/diff string into a clusterable root-cause signature.
#[must_use]
pub fn normalize_failure_signature(rc: i32, output: &str, diff_note: Option<&str>) -> String {
    if let Some(note) = diff_note {
        let prefix = note.split(':').next().unwrap_or(note).trim();
        return format!("diff:{prefix}");
    }
    for line in output.lines().rev() {
        let t = line.trim();
        if let Some(idx) = t.find("not implemented:") {
            let tail = t[idx + "not implemented:".len()..].trim();
            // Strip trailing diagnostic parentheticals like `(r(199))` or `(crate::expr)` while
            // preserving multi-word subcommand/function identifiers (`function foo()`, `estat vif`,
            // `standalone margins after logit`). Fall back to first word if a path separator appears.
            let stripped = tail.split(" (").next().unwrap_or(tail).trim();
            let detail = if stripped.is_empty() {
                "unknown"
            } else if stripped.contains('/') || stripped.contains('\\') {
                stripped
                    .split(['(', ' '])
                    .find(|s| !s.is_empty())
                    .unwrap_or("unknown")
            } else {
                stripped
            };
            let short: String = detail.chars().take(48).collect();
            return format!("r(199):not_implemented:{short}");
        }
        if let Some(idx) = t.find("error (r(") {
            let tail = &t[idx..];
            let short: String = tail.chars().take(64).collect();
            return short;
        }
    }
    format!("exit_rc({rc})")
}

fn ref_cache_root_for_namespace(cohort_version: &str) -> PathBuf {
    if let Some(dir) = std::env::var_os("RUSTATA_CRATER_REF_CACHE").filter(|v| !v.is_empty()) {
        return PathBuf::from(dir);
    }
    let ns = if super::is_valid_cohort_version(cohort_version) {
        format!("crater-{cohort_version}")
    } else {
        "crater-v1".to_string()
    };
    configured_ref_cache_base()
        .unwrap_or_else(home_ref_cache_base)
        .join(ns)
}

fn configured_ref_cache_base() -> Option<PathBuf> {
    std::env::var_os("RUSTATA_STATA_REF_CACHE")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
}

fn home_ref_cache_base() -> PathBuf {
    std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".cache/rustata-stata-ref-cache")
}

/// Resolve the active reference cache directory isolated by cohort (`crater-v1`, `crater-v2`, ...).
#[must_use]
pub fn ref_cache_root_for_cohort(explicit: Option<&Path>, cohort_version: &str) -> PathBuf {
    explicit
        .map(Path::to_path_buf)
        .unwrap_or_else(|| ref_cache_root_for_namespace(cohort_version))
}

const MAX_SNAPSHOT_FILE_BYTES: u64 = 64 * 1024 * 1024;
const MAX_SNAPSHOT_TOTAL_BYTES: usize = 256 * 1024 * 1024;

fn snapshot_dir_files(root: &Path) -> BTreeMap<String, Vec<u8>> {
    let mut out = BTreeMap::new();
    let mut total_bytes = 0usize;
    collect_bytes_recursive(root, root, &mut out, &mut total_bytes);
    out
}

fn collect_bytes_recursive(
    root: &Path,
    cur: &Path,
    out: &mut BTreeMap<String, Vec<u8>>,
    total_bytes: &mut usize,
) {
    let Ok(rd) = std::fs::read_dir(cur) else {
        return;
    };
    for entry in rd.filter_map(Result::ok) {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_symlink() {
            continue;
        }
        let p = entry.path();
        let name = entry.file_name();
        let name_s = name.to_string_lossy();
        if name == ".git" || name == "manifest.json" || name_s.starts_with("__crater_driver") {
            continue;
        }
        if ft.is_dir() {
            collect_bytes_recursive(root, &p, out, total_bytes);
        } else if ft.is_file()
            && let Ok(meta) = entry.metadata()
            && meta.len() <= MAX_SNAPSHOT_FILE_BYTES
            && (*total_bytes).saturating_add(meta.len() as usize) <= MAX_SNAPSHOT_TOTAL_BYTES
            && let Ok(rel) = p.strip_prefix(root)
            && let Ok(bytes) = std::fs::read(&p)
        {
            *total_bytes = total_bytes.saturating_add(bytes.len());
            out.insert(rel.to_string_lossy().into_owned(), bytes);
        }
    }
}

fn stream_hash_dir_sorted(
    root: &Path,
    exclude_ssc_telemetry: bool,
) -> Result<Vec<(String, String)>, String> {
    use sha2::{Digest, Sha256};
    use std::io::Read;

    fn collect_entries(
        cur: &Path,
        exclude_ssc_telemetry: bool,
        files: &mut Vec<PathBuf>,
        dirs: &mut Vec<PathBuf>,
    ) -> Result<(), String> {
        let rd = std::fs::read_dir(cur)
            .map_err(|e| format!("failed to read dir {}: {e}", cur.display()))?;
        for entry_res in rd {
            let entry = entry_res
                .map_err(|e| format!("failed to read dir entry in {}: {e}", cur.display()))?;
            let ft = entry
                .file_type()
                .map_err(|e| format!("failed to stat {}: {e}", entry.path().display()))?;
            if ft.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let name_s = name.to_string_lossy();
            if name == ".git" || name == "manifest.json" {
                continue;
            }
            if exclude_ssc_telemetry
                && (name == "stage-ssc-summary.json"
                    || name == "stage-stata-native-summary.json"
                    || name_s.starts_with(".rustata-pkg")
                    || name_s.starts_with(".rustata-bak"))
            {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                dirs.push(p.clone());
                collect_entries(&p, exclude_ssc_telemetry, files, dirs)?;
            } else if ft.is_file() {
                files.push(p);
            }
        }
        Ok(())
    }

    let mut files = Vec::new();
    let mut dirs = Vec::new();
    collect_entries(root, exclude_ssc_telemetry, &mut files, &mut dirs)?;

    let mut out = Vec::with_capacity(files.len() + dirs.len());
    // Include every directory path (including empty directories that `direxists()` can observe).
    let mut dir_rels: Vec<String> = dirs
        .into_iter()
        .map(|p| {
            format!(
                "dir:{}",
                p.strip_prefix(root).unwrap_or(&p).to_string_lossy()
            )
        })
        .collect();
    dir_rels.sort();
    for rel in dir_rels {
        out.push((rel, "dir".to_string()));
    }

    let mut keyed: Vec<(String, PathBuf)> = files
        .into_iter()
        .map(|p| {
            let rel = format!(
                "file:{}",
                p.strip_prefix(root).unwrap_or(&p).to_string_lossy()
            );
            (rel, p)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));

    let mut buf = vec![0u8; 64 * 1024];
    for (rel, path) in keyed {
        let mut f = std::fs::File::open(&path)
            .map_err(|e| format!("failed to open {} for hashing: {e}", path.display()))?;
        let mut hasher = Sha256::new();
        loop {
            let n = f
                .read(&mut buf)
                .map_err(|e| format!("failed to read {} for hashing: {e}", path.display()))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        let digest = hasher.finalize();
        let mut hex = String::with_capacity(64);
        for b in digest {
            use std::fmt::Write;
            let _ = write!(hex, "{b:02x}");
        }
        out.push((rel, hex));
    }
    Ok(out)
}

fn hash_ssc_plus_dir(ssc_plus_dir: Option<&Path>) -> Result<Option<String>, String> {
    let Some(plus) = ssc_plus_dir else {
        return Ok(None);
    };
    let entries = stream_hash_dir_sorted(plus, true)?;
    let mut material = String::new();
    for (rel, hex) in entries {
        material.push_str("plus/");
        material.push_str(&rel);
        material.push(':');
        material.push_str(&hex);
        material.push('\n');
    }
    Ok(Some(sha256_hex(material.as_bytes())))
}

fn compute_ref_cache_key_for_profile(
    doi: &str,
    slug: &str,
    entry_rel: &Path,
    dep_dir: &Path,
    ssc_plus_digest: Option<&str>,
    stata_native_plus_digest: Option<&str>,
    profile: StageProfile,
) -> Result<String, String> {
    let dep_entries = stream_hash_dir_sorted(dep_dir, false)?;
    let mut key_material = format!("{}\n", profile.driver_version());
    key_material.push_str(doi);
    key_material.push('\n');
    key_material.push_str(&entry_rel.display().to_string());
    key_material.push('\n');
    for (rel, hex) in dep_entries {
        key_material.push_str(&rel);
        key_material.push(':');
        key_material.push_str(&hex);
        key_material.push('\n');
    }
    if let Some(digest) = ssc_plus_digest {
        key_material.push_str("plus_digest:");
        key_material.push_str(digest);
        key_material.push('\n');
    }
    if let Some(digest) = stata_native_plus_digest {
        key_material.push_str("stata_native_plus_digest:");
        key_material.push_str(digest);
        key_material.push('\n');
    }
    Ok(format!(
        "{slug}_{}",
        &sha256_hex(key_material.as_bytes())[..16]
    ))
}

fn write_file_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)
        .map_err(|e| format!("failed to create dir {}: {e}", parent.display()))?;
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(
        ".{}.tmp-{}-{seq}",
        path.file_name().and_then(|s| s.to_str()).unwrap_or("cache"),
        std::process::id()
    );
    let tmp_path = parent.join(tmp_name);
    std::fs::write(&tmp_path, bytes)
        .map_err(|e| format!("failed to write temp {}: {e}", tmp_path.display()))?;
    if let Err(e) = std::fs::rename(&tmp_path, path) {
        let _ = std::fs::remove_file(&tmp_path);
        return Err(format!(
            "failed to rename temp into {}: {e}",
            path.display()
        ));
    }
    Ok(())
}

fn copy_stage_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            continue;
        }
        let name = entry.file_name();
        if name == ".git" || name == "manifest.json" {
            continue;
        }
        let sp = entry.path();
        let dp = dst.join(&name);
        if ft.is_dir() {
            copy_stage_dir(&sp, &dp)?;
        } else if ft.is_file() {
            std::fs::copy(&sp, &dp)?;
        }
    }
    Ok(())
}

/// Run a child command with file-backed stdout/stderr (zero pipe deadlock and zero linger-pipe
/// hangs) and enforce a wall-clock timeout.
fn run_with_timeout(mut cmd: Command, timeout: Duration) -> (i32, bool, String) {
    let Ok(io_tmp) = tempfile::tempdir() else {
        return (1, false, "failed to allocate stdio tempdir".into());
    };
    let stdout_path = io_tmp.path().join("stdout.txt");
    let stderr_path = io_tmp.path().join("stderr.txt");
    let (Ok(out_file), Ok(err_file)) = (
        std::fs::File::create(&stdout_path),
        std::fs::File::create(&stderr_path),
    ) else {
        return (1, false, "failed to create stdio capture files".into());
    };
    let Ok(mut child) = cmd
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::from(out_file))
        .stderr(std::process::Stdio::from(err_file))
        .spawn()
    else {
        return (127, false, "failed to spawn process".into());
    };
    let start = Instant::now();
    let (code, timed_out) = loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                #[cfg(unix)]
                let exit_code = {
                    use std::os::unix::process::ExitStatusExt as _;
                    status
                        .code()
                        .or_else(|| status.signal().map(|sig| 128 + sig))
                        .unwrap_or(1)
                };
                #[cfg(not(unix))]
                let exit_code = status.code().unwrap_or(1);
                break (exit_code, false);
            }
            Ok(None) => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    break (124, true);
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            Err(e) => return (1, false, format!("wait error: {e}")),
        }
    };
    if timed_out {
        return (124, true, "timeout".into());
    }
    const MAX_CAPTURE_BYTES: usize = 2 * 1024 * 1024;
    let mut text = read_capped_string(&stdout_path, MAX_CAPTURE_BYTES);
    let err_text = read_capped_string(&stderr_path, MAX_CAPTURE_BYTES);
    if !err_text.is_empty() {
        text.push('\n');
        text.push_str(&err_text);
    }
    (code, false, text)
}

fn read_capped_string(path: &Path, max_bytes: usize) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else {
        return String::new();
    };
    let file_len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let max_u64 = max_bytes as u64;
    if file_len <= max_u64 || max_bytes < 64 {
        let mut buf = Vec::new();
        let _ = f.take(max_u64).read_to_end(&mut buf);
        return String::from_utf8_lossy(&buf).into_owned();
    }
    // Preserve BOTH the head (early errors/context) and tail (done sentinel + final r(N);)
    // so verbose Stata logs exceeding `max_bytes` are never misclassified as failures.
    let half = max_bytes / 2;
    let mut head = vec![0u8; half];
    let head_n = f.read(&mut head).unwrap_or(0);
    head.truncate(head_n);

    let tail_start = file_len.saturating_sub(half as u64);
    let mut tail = Vec::with_capacity(half);
    if f.seek(SeekFrom::Start(tail_start)).is_ok() {
        let _ = f.take(half as u64).read_to_end(&mut tail);
    }

    let mut out = String::from_utf8_lossy(&head).into_owned();
    out.push_str("\n... [crater log truncated] ...\n");
    out.push_str(&String::from_utf8_lossy(&tail));
    out
}

const CRATER_DONE_SENTINEL: &str = "__CRATER_DONE_SENTINEL__";

/// Timing marker files [`build_driver_do`] writes around the paper's `do` line.
const CRATER_START_MARKER: &str = "paper_start.txt";
const CRATER_DONE_MARKER: &str = "paper_done.txt";

/// The whole-process time of a run that did happen: at least one millisecond, like a paper-only time,
/// so that a run with a paper-only time always has a whole-process time to fall back to.
fn process_ms(wall: Duration) -> u64 {
    (wall.as_millis() as u64).max(1)
}

/// The paper-only time of a finished run (`None` when its markers do not give one: the run is then
/// only comparable whole process against whole process).
fn read_paper_time(clock_dir: &Path, exited_at: SystemTime, wall: Duration) -> Option<PaperTime> {
    let start = marker_time(clock_dir, CRATER_START_MARKER).ok()?;
    let done = marker_time(clock_dir, CRATER_DONE_MARKER).ok()?;
    paper_time(start, done, exited_at, wall).ok()
}

fn stata_log_reached_sentinel(log: &str) -> bool {
    log.lines().any(|line| line.trim() == CRATER_DONE_SENTINEL)
}

fn extract_stata_log_rc(log: &str, proc_rc: i32) -> i32 {
    if proc_rc == 0 && stata_log_reached_sentinel(log) {
        return 0;
    }
    for line in log.lines().rev() {
        let t = line.trim();
        if let Some(inner) = t.strip_prefix("r(").and_then(|s| s.strip_suffix(");"))
            && let Ok(code) = inner.parse::<i32>()
        {
            return code;
        }
    }
    if proc_rc != 0 { proc_rc } else { 1 }
}

fn collect_deposit_ado_dirs_for_profile(stage_dir: &Path, profile: StageProfile) -> Vec<PathBuf> {
    let mut dirs = BTreeSet::new();
    fn walk(cur: &Path, out: &mut BTreeSet<PathBuf>) {
        let Ok(rd) = std::fs::read_dir(cur) else {
            return;
        };
        for entry in rd.filter_map(Result::ok) {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                walk(&p, out);
            } else if ft.is_file()
                && p.extension()
                    .and_then(|s| s.to_str())
                    .is_some_and(|e| e.eq_ignore_ascii_case("ado"))
                && let Some(parent) = p.parent()
            {
                out.insert(parent.to_path_buf());
            }
        }
    }
    walk(stage_dir, &mut dirs);
    if profile != StageProfile::V3 {
        return dirs.into_iter().take(32).collect();
    }
    // Under V3, reserve slots for primary directories first and emit `__zip_*` directories BEFORE
    // primary directories so `adopath ++` (which prepends to front) gives primary `.ado` files
    // strictly higher search priority than older isolated archive copies.
    let (primary, isolated): (Vec<PathBuf>, Vec<PathBuf>) = dirs
        .into_iter()
        .partition(|p| !is_under_zip_isolation_dir(p, stage_dir));
    let primary_kept: Vec<PathBuf> = primary.into_iter().take(32).collect();
    let remaining = 32usize.saturating_sub(primary_kept.len());
    let mut ordered: Vec<PathBuf> = isolated.into_iter().take(remaining).collect();
    ordered.extend(primary_kept);
    ordered
}

/// The driver both engines run around the paper's entry script.
///
/// `clear all` comes first, so `stata-se` has started Java before the paper is timed. The timing
/// markers go to `clock_dir`, a directory of their own outside the staged deposit, so a paper that
/// lists its own files sees exactly what it saw when the cached references were captured. The start
/// marker is written without `capture`, which would reset the `_rc` the paper starts with; a done
/// marker that cannot be written never fails a finished paper.
fn build_driver_do(
    stage_dir: &Path,
    entry_rel: &Path,
    ssc_plus_dir: Option<&Path>,
    stata_native_plus_dir: Option<&Path>,
    clock_dir: &Path,
    emit_sentinel: bool,
    profile: StageProfile,
) -> String {
    let marker = |file: &str, word: &str| {
        marker_statements(
            "__crater_ck",
            &clock_dir.join(file).display().to_string(),
            word,
        )
    };
    let mut body = String::from("clear all\nset more off\n");
    if let Some(plus) = ssc_plus_dir {
        let abs = std::fs::canonicalize(plus).unwrap_or_else(|_| plus.to_path_buf());
        body.push_str(&format!("adopath ++ \"{}\"\n", abs.display()));
    }
    // Mounted ONLY for `stata-se` (never passed for `rustata-cli`) ahead of `ssc-plus` so Stata
    // resolves self-consistent `.ado`+`.mlib` pairs for native-companion & pure-source packages.
    if let Some(native_plus) = stata_native_plus_dir {
        let abs = std::fs::canonicalize(native_plus).unwrap_or_else(|_| native_plus.to_path_buf());
        body.push_str(&format!("adopath ++ \"{}\"\n", abs.display()));
    }
    for ado_dir in collect_deposit_ado_dirs_for_profile(stage_dir, profile) {
        body.push_str(&format!("adopath ++ \"{}\"\n", ado_dir.display()));
    }
    // Re-index Mata `.mlib` libraries in `stata-se` AFTER mounting `stata-native-plus` and
    // deposit-local ado directories (Stata caches its `.mlib` index at startup before `adopath ++`,
    // which otherwise causes `r(3000)` / `r(3499)` on `ivreg2`, `gtools`, `moremata`, `boottest`,
    // `csdid`, `rdrobust`, etc.). Strictly emitted for `stata-se` (`emit_sentinel == true`).
    if emit_sentinel {
        body.push_str("capture mata: mata mlib index\n");
    }
    let entry_parent = entry_rel.parent().filter(|p| !p.as_os_str().is_empty());
    let run_target = if let Some(sub) = entry_parent {
        body.push_str(&format!("cd \"{}\"\n", sub.display()));
        entry_rel
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("master.do")
            .to_string()
    } else {
        entry_rel.display().to_string()
    };
    body.push_str(&marker(CRATER_START_MARKER, "start"));
    body.push_str(&format!("do \"{run_target}\"\n"));
    body.push_str(&format!(
        "capture {{\n{}}}\n",
        marker(CRATER_DONE_MARKER, "done")
    ));
    let est_csv = stage_dir.join("__crater_terminal_est.csv");
    body.push_str(&format!(
        "capture {{\n\
         confirm matrix e(b)\n\
         matrix __cb = e(b)\n\
         matrix __cv = e(V)\n\
         file open __cfh using \"{}\" , write replace\n\
         file write __cfh \"metric,value\" _n\n\
         if !missing(e(N)) file write __cfh \"e_N,\" %20.12g (e(N)) _n\n\
         local __ck = colsof(__cb)\n\
         forvalues __ci = 1/`__ck' {{\n\
             file write __cfh \"b_`__ci',\" %20.12g (__cb[1,`__ci']) _n\n\
             if rowsof(__cv) >= `__ci' & colsof(__cv) >= `__ci' {{\n\
                 file write __cfh \"v_`__ci',\" %20.12g (__cv[`__ci',`__ci']) _n\n\
             }}\n\
         }}\n\
         file close __cfh\n\
         }}\n",
        est_csv.display()
    ));
    let state_csv = stage_dir.join("__crater_terminal_state.csv");
    body.push_str(&format!(
        "capture {{\n\
         if _N > 0 | c(k) > 0 {{\n\
             file open __csfh using \"{}\" , write replace\n\
             file write __csfh \"metric,value\" _n\n\
             file write __csfh \"n_obs,\" %20.12g (_N) _n\n\
             file write __csfh \"n_vars,\" %20.12g (c(k)) _n\n\
             if c(k) > 0 {{\n\
                 local __cr_cnt = 0\n\
                 foreach __cv of varlist _all {{\n\
                     capture confirm numeric variable `__cv'\n\
                     if _rc == 0 & `__cr_cnt' < 10 {{\n\
                         quietly summarize `__cv', meanonly\n\
                         if !missing(r(mean)) {{\n\
                             local __cr_cnt = `__cr_cnt' + 1\n\
                             file write __csfh \"var_`__cv'_n,\" %20.12g (r(N)) _n\n\
                             file write __csfh \"var_`__cv'_mean,\" %20.12g (r(mean)) _n\n\
                         }}\n\
                     }}\n\
                 }}\n\
             }}\n\
             file close __csfh\n\
         }}\n\
         }}\n",
        state_csv.display()
    ));
    if emit_sentinel {
        body.push_str(&format!("display \"{CRATER_DONE_SENTINEL}\"\n"));
    }
    body
}

fn build_bwrap_prefix(
    stage_dir: &Path,
    home_dir: &Path,
    clock_dir: &Path,
    ro_binds: &[PathBuf],
    extra_env: &[(&str, String)],
) -> Result<Command, String> {
    if let Err(err) = probe_bwrap() {
        return Err(format!("bwrap sandbox required and unavailable: {err}"));
    }
    let bwrap_bin = std::env::var("RUSTATA_BWRAP_BIN")
        .ok()
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| "bwrap".to_string());
    let mut c = Command::new(bwrap_bin);
    c.args(["--ro-bind", "/", "/"]);
    // Mask host runtime sockets (e.g. /var/run/docker.sock, dbus, systemd), host /tmp,
    // and the host user's HOME before binding the isolated stage_dir and home_dir.
    c.args(["--tmpfs", "/run"]);
    if let Ok(meta) = std::fs::symlink_metadata("/var/run")
        && !meta.file_type().is_symlink()
    {
        c.args(["--tmpfs", "/var/run"]);
    }
    c.args(["--tmpfs", "/tmp"]);
    if let Some(host_home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        let hh = PathBuf::from(host_home);
        c.args(["--tmpfs", &hh.display().to_string()]);
    }
    for p in ro_binds {
        let abs = std::fs::canonicalize(p).unwrap_or_else(|_| p.clone());
        c.args([
            "--ro-bind",
            &abs.display().to_string(),
            &abs.display().to_string(),
        ]);
    }
    c.args([
        "--bind",
        &stage_dir.display().to_string(),
        &stage_dir.display().to_string(),
        "--bind",
        &home_dir.display().to_string(),
        &home_dir.display().to_string(),
        "--bind",
        &clock_dir.display().to_string(),
        &clock_dir.display().to_string(),
        "--dev",
        "/dev",
        "--proc",
        "/proc",
    ]);
    for arg in BWRAP_NAMESPACE_ARGS {
        c.arg(arg);
    }
    // Scrub inherited host environment variables (API keys, credentials, etc.) and pass only
    // an explicit minimal runtime environment into the sandbox.
    let safe_path = std::env::var("PATH")
        .unwrap_or_else(|_| "/usr/local/stata19:/usr/local/bin:/usr/bin:/bin".to_string());
    c.arg("--clearenv")
        .args(["--setenv", "PATH", &safe_path])
        .args(["--setenv", "HOME", &home_dir.display().to_string()])
        .args(["--setenv", "XDG_DATA_HOME", &home_dir.display().to_string()])
        .args(["--setenv", "STATATMP", &stage_dir.display().to_string()])
        .args(["--setenv", "LANG", "C.UTF-8"]);
    for (k, v) in extra_env {
        c.args(["--setenv", k, v]);
    }
    c.args(["--chdir", &stage_dir.display().to_string()]);
    Ok(c)
}

fn allow_unsandboxed_crater() -> bool {
    std::env::var("RUSTATA_CRATER_ALLOW_UNSANDBOXED").as_deref() == Ok("1")
}

/// Decide whether a Cohort `v3` qualification attempt should retry ONCE in a fresh disposable
/// stage:
/// - Retries transient Stata file I/O contention (`r(692)`) OR genuine OS process signal
///   termination (`proc_rc` in `129..=160`, e.g. intermittent `stata-se` Linux `SIGABRT` `134`),
///   including when an earlier `capture` left a Stata `r(N);` line in the log before the crash.
/// - NEVER retries genuine Stata language errors such as `r(132)`, `r(133)`, or `r(134)` where
///   `stata-se -b` exits normally (`proc_rc == 0`), timeouts, or harness infrastructure errors.
#[must_use]
pub fn should_retry_v3_qualify_attempt(
    attempt: u8,
    max_attempts: u8,
    stata_rc: i32,
    proc_rc: i32,
    timed_out: bool,
    has_infra_err: bool,
) -> bool {
    if attempt >= max_attempts || timed_out || has_infra_err {
        return false;
    }
    stata_rc == 692 || (129..=160).contains(&proc_rc)
}

/// One `stata-se` run of a staged deposit.
struct StataRun {
    rc: i32,
    proc_rc: i32,
    ms: u64,
    paper: Option<PaperTime>,
    timed_out: bool,
    infra_err: Option<String>,
    log: String,
}

impl StataRun {
    /// `stata-se` never ran.
    fn not_started(reason: &str, log: String) -> Self {
        Self {
            rc: 126,
            proc_rc: 126,
            ms: 0,
            paper: None,
            timed_out: false,
            infra_err: Some(reason.into()),
            log,
        }
    }
}

fn run_stata_isolated(
    stage_dir: &Path,
    entry_rel: &Path,
    ssc_plus_dir: Option<&Path>,
    stata_native_plus_dir: Option<&Path>,
    timeout: Duration,
    profile: StageProfile,
) -> StataRun {
    let Ok(clock_tmp) = tempfile::tempdir() else {
        return StataRun::not_started(
            "clock_tempdir_failed",
            "failed to create the timing marker directory".into(),
        );
    };
    let clock_dir = clock_tmp.path();
    let driver = stage_dir.join("__crater_driver.do");
    if let Err(e) = std::fs::write(
        &driver,
        build_driver_do(
            stage_dir,
            entry_rel,
            ssc_plus_dir,
            stata_native_plus_dir,
            clock_dir,
            true,
            profile,
        ),
    ) {
        return StataRun::not_started(
            "driver_write_failed",
            format!("failed to write driver: {e}"),
        );
    }
    let Ok(home_tmp) = tempfile::tempdir() else {
        return StataRun::not_started(
            "home_tempdir_failed",
            "failed to create isolated HOME".into(),
        );
    };
    let home_dir = home_tmp.path();

    let mut ro_binds = Vec::new();
    if let Some(plus) = ssc_plus_dir {
        ro_binds.push(plus.to_path_buf());
    }
    if let Some(native_plus) = stata_native_plus_dir {
        ro_binds.push(native_plus.to_path_buf());
    }

    let t0 = Instant::now();
    let mut cmd = match build_bwrap_prefix(stage_dir, home_dir, clock_dir, &ro_binds, &[]) {
        Ok(mut c) => {
            c.args(["stata-se", "-q", "-b", "do", "__crater_driver.do"]);
            c
        }
        Err(msg) if !allow_unsandboxed_crater() => {
            return StataRun::not_started("sandbox_unavailable", msg);
        }
        Err(_) => {
            let mut c = Command::new("stata-se");
            c.args(["-q", "-b", "do", "__crater_driver.do"])
                .current_dir(stage_dir);
            c
        }
    };
    cmd.env("HOME", home_dir)
        .env("XDG_DATA_HOME", home_dir)
        .env("STATATMP", stage_dir);
    let (proc_rc, timed_out, proc_out) = run_with_timeout(cmd, timeout);
    let (wall, exited_at) = (t0.elapsed(), SystemTime::now());
    let ms = process_ms(wall);
    let log_path = stage_dir.join("__crater_driver.log");
    if timed_out {
        let log = if log_path.is_file() {
            read_capped_string(&log_path, 2 * 1024 * 1024)
        } else {
            proc_out
        };
        return StataRun {
            rc: 124,
            proc_rc: 124,
            ms,
            paper: None,
            timed_out: true,
            infra_err: None,
            log,
        };
    }
    if !log_path.is_file() {
        let rc = if proc_rc != 0 { proc_rc } else { 126 };
        return StataRun {
            rc,
            proc_rc,
            ms,
            paper: None,
            timed_out: false,
            infra_err: Some("stata_did_not_start".into()),
            log: proc_out,
        };
    }
    let log = read_capped_string(&log_path, 2 * 1024 * 1024);
    StataRun {
        rc: extract_stata_log_rc(&log, proc_rc),
        proc_rc,
        ms,
        paper: read_paper_time(clock_dir, exited_at, wall),
        timed_out: false,
        infra_err: None,
        log,
    }
}

/// One `rustata-cli` run of a staged deposit.
struct RustataRun {
    rc: i32,
    ms: u64,
    paper: Option<PaperTime>,
    timed_out: bool,
    output: String,
}

impl RustataRun {
    /// `rustata-cli` never ran.
    fn not_started(rc: i32, output: String) -> Self {
        Self {
            rc,
            ms: 0,
            paper: None,
            timed_out: false,
            output,
        }
    }
}

fn run_rustata_serial(
    cli: &Path,
    stage_dir: &Path,
    entry_rel: &Path,
    ssc_plus_dir: Option<&Path>,
    threads: usize,
    timeout: Duration,
    profile: StageProfile,
) -> RustataRun {
    let threads_str = threads.max(1).to_string();
    let Ok(clock_tmp) = tempfile::tempdir() else {
        return RustataRun::not_started(1, "failed to create the timing marker directory".into());
    };
    let clock_dir = clock_tmp.path();
    let driver = stage_dir.join("__crater_driver.do");
    // STRICT CLEAN-ROOM INVARIANT: `rustata-cli` NEVER mounts `stata_native_plus_dir` —
    // it runs strictly on native Rust dispatch + clean-room pure-source `ssc-plus`.
    let _ = std::fs::write(
        &driver,
        build_driver_do(
            stage_dir,
            entry_rel,
            ssc_plus_dir,
            None,
            clock_dir,
            false,
            profile,
        ),
    );
    let abs_cli = std::fs::canonicalize(cli).unwrap_or_else(|_| cli.to_path_buf());
    let Ok(home_tmp) = tempfile::tempdir() else {
        return RustataRun::not_started(1, "failed to create isolated HOME".into());
    };
    let home_dir = home_tmp.path();

    let mut ro_binds = vec![abs_cli.clone()];
    if let Some(plus) = ssc_plus_dir {
        ro_binds.push(plus.to_path_buf());
    }
    let extra_env = [
        ("RUSTATA_THREADS", threads_str.clone()),
        ("RUSTATA_ADO_HOME", home_dir.display().to_string()),
    ];

    let t0 = Instant::now();
    let mut cmd = match build_bwrap_prefix(stage_dir, home_dir, clock_dir, &ro_binds, &extra_env) {
        Ok(mut c) => {
            c.args([
                &abs_cli.display().to_string(),
                "run",
                "--offline",
                "--threads",
                &threads_str,
                "__crater_driver.do",
            ]);
            c
        }
        Err(msg) if !allow_unsandboxed_crater() => return RustataRun::not_started(126, msg),
        Err(_) => {
            let mut c = Command::new(&abs_cli);
            c.args([
                "run",
                "--offline",
                "--threads",
                &threads_str,
                "__crater_driver.do",
            ])
            .current_dir(stage_dir);
            c
        }
    };
    cmd.env("RUSTATA_THREADS", &threads_str)
        .env("HOME", home_dir)
        .env("XDG_DATA_HOME", home_dir)
        .env("RUSTATA_ADO_HOME", home_dir);
    let (rc, timed_out, output) = run_with_timeout(cmd, timeout);
    let (wall, exited_at) = (t0.elapsed(), SystemTime::now());
    RustataRun {
        rc,
        ms: process_ms(wall),
        paper: if timed_out {
            None
        } else {
            read_paper_time(clock_dir, exited_at, wall)
        },
        timed_out,
        output,
    }
}

fn is_harness_terminal_csv(rel: &str) -> bool {
    let base = Path::new(rel)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(rel);
    base == "__crater_terminal_est.csv" || base == "__crater_terminal_state.csv"
}

fn trim_ascii_start(line: &[u8]) -> &[u8] {
    let start = line
        .iter()
        .position(|b| !b.is_ascii_whitespace())
        .unwrap_or(line.len());
    &line[start..]
}

fn trim_ascii_line(line: &[u8]) -> &[u8] {
    let s = trim_ascii_start(line);
    let end = s
        .iter()
        .rposition(|b| !b.is_ascii_whitespace())
        .map_or(0, |p| p + 1);
    &s[..end]
}

fn is_stata_dash_sep(line: &[u8]) -> bool {
    let t = trim_ascii_line(line);
    t.len() >= 40 && t.iter().all(|&b| b == b'-')
}

/// Display-state directives Stata writes on the line after `{smcl}` when it opens or closes an SMCL
/// log: one colour, one face, one underline state (`{txt|com|res|err}{sf|bf|it}{ul off|on}`).
fn strip_smcl_preamble_prefix(line: &[u8]) -> Option<&[u8]> {
    let mut t = trim_ascii_start(line);
    for group in [
        [b"{txt}".as_slice(), b"{com}", b"{res}", b"{err}"].as_slice(),
        [b"{sf}".as_slice(), b"{bf}", b"{it}"].as_slice(),
        [b"{ul off}".as_slice(), b"{ul on}"].as_slice(),
    ] {
        t = group.iter().find_map(|d| t.strip_prefix(*d))?;
    }
    Some(t)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum LogEdge {
    /// `opened on:` / `resumed on:`
    Open,
    /// `closed on:` / `paused on:`
    Close,
}

/// Match a text-log banner (`name:` / `log:` [wrapped `> ` lines] / `log type: text` / timestamp).
fn text_log_banner(lines: &[&[u8]], i: usize) -> Option<(LogEdge, usize)> {
    if !trim_ascii_line(lines[i]).starts_with(b"name:")
        || !trim_ascii_line(lines.get(i + 1)?).starts_with(b"log:")
    {
        return None;
    }
    let mut k = i + 2;
    while lines.get(k).is_some_and(|l| l.starts_with(b"> ")) {
        k += 1;
    }
    let kind = trim_ascii_line(lines.get(k)?).strip_prefix(b"log type:")?;
    if trim_ascii_line(kind) != b"text" {
        return None;
    }
    let ts = trim_ascii_line(lines.get(k + 1)?);
    let edge = if ts.starts_with(b"opened on:") || ts.starts_with(b"resumed on:") {
        LogEdge::Open
    } else if ts.starts_with(b"closed on:") || ts.starts_with(b"paused on:") {
        LogEdge::Close
    } else {
        return None;
    };
    Some((edge, k + 2))
}

/// `lines[i]` ends with `{smcl}` and `lines[i + 1]` starts with a display-state preamble: the marker
/// Stata writes at BOTH ends of every SMCL log segment, with or without a banner. Returns the bytes
/// before `{smcl}` and the bytes after the preamble.
fn smcl_marker<'a>(lines: &[&'a [u8]], i: usize) -> Option<(&'a [u8], &'a [u8])> {
    let line = lines[i];
    let end = line.iter().rposition(|b| !b.is_ascii_whitespace())? + 1;
    let before = line[..end].strip_suffix(b"{smcl}")?;
    Some((before, strip_smcl_preamble_prefix(lines.get(i + 1)?)?))
}

/// Strip canonical Stata session-log segments, returning `(non_log_bytes, stripped_any_log)`.
/// A text segment is stripped ONLY when both of its ends are present: `capture log close` writes no
/// closing banner, so an unclosed text log cannot be told apart from a table appended after it and is
/// kept and compared strictly. An unclosed SMCL log is stripped only at the very start of the file.
fn strip_stata_session_logs(bytes: &[u8]) -> (Vec<u8>, bool) {
    let mut lines: Vec<&[u8]> = bytes.split_inclusive(|&b| b == b'\n').collect();
    let mut kept: Vec<&[u8]> = Vec::with_capacity(lines.len());
    let mut stripped_any = false;
    let mut i = 0usize;
    while i < lines.len() {
        if let Some((LogEdge::Open, body)) = text_log_banner(&lines, i) {
            // The next banner decides: another opening banner first means this log never closed.
            let next = (body..lines.len()).find_map(|j| text_log_banner(&lines, j));
            if let Some((LogEdge::Close, end)) = next {
                if kept.last().is_some_and(|l| is_stata_dash_sep(l)) {
                    kept.pop();
                }
                stripped_any = true;
                i = end + usize::from(lines.get(end).is_some_and(|l| is_stata_dash_sep(l)));
                continue;
            }
        }
        if let Some((before, rest)) = smcl_marker(&lines, i) {
            let rest = trim_ascii_line(rest);
            let is_open = matches!(
                rest,
                b"" | b"{txt}"
                    | b"{com}"
                    | b"{res}"
                    | b"{err}"
                    | b"{.-}"
                    | b"{txt}{.-}"
                    | b"{com}{.-}"
                    | b"{res}{.-}"
                    | b"{err}{.-}"
            );
            let close = (i + 2..lines.len()).find_map(|j| smcl_marker(&lines, j).map(|m| (j, m.1)));
            if is_open && let Some((j, tail)) = close {
                if !before.is_empty() {
                    kept.push(before);
                }
                stripped_any = true;
                // Keep whatever is glued to the closing marker (a table row or the next log).
                lines[j + 1] = tail;
                i = j + 1;
                continue;
            }
            // Stata writes the marker on every SMCL close, even a silent one, so no later marker means
            // the log ran to the end of the session and nothing can follow it.
            if is_open
                && close.is_none()
                && before.is_empty()
                && kept
                    .iter()
                    .all(|l| l.iter().all(|b| b.is_ascii_whitespace()))
            {
                kept.clear();
                stripped_any = true;
                break;
            }
        }
        kept.push(lines[i]);
        i += 1;
    }
    if !stripped_any {
        return (bytes.to_vec(), false);
    }
    (kept.concat(), true)
}

/// A graph that Stata saved, whatever the file is called: `graph save` and `saving()` write their
/// own format under names such as `fig.pdf` too. Black-box Stata 19.5: a line of text, or with
/// `asis` and under `version 7` one of two binary headers.
fn is_stata_gph(bytes: &[u8]) -> bool {
    let header = &bytes[..bytes.len().min(64)];
    header.starts_with(b"StataFile") && header.windows(4).any(|w| w == b"GPH:")
        || header.starts_with(&[0x81, 0x84, 0x24, 0x02, 0x94, 0x20, 0x01, 0x94])
        || header.starts_with(&[0x81, 0x84, 0x08, 0x02, 0x94, 0x20, 0x00, 0x94])
}

/// A whole graph that Rustata saved, one that `graph use` can read.
fn is_rustata_gph(bytes: &[u8]) -> bool {
    let body = bytes.strip_prefix(b"RUSTATA-GPH 1\n");
    let plot = body.map(serde_json::from_slice::<rustata_kernel::PlotSpec>);
    plot.is_some_and(|plot| plot.is_ok_and(|plot| plot.validate().is_ok()))
}

/// Compare freshly written output files between Rustata and cached `stata-se` outputs, returning
/// `(total_compared, deposit_files_compared)` where `deposit_files_compared` excludes the
/// harness's own `__crater_terminal_{est,state}.csv` probes.
pub fn diff_output_files_detailed(
    rustata_outputs: &BTreeMap<String, Vec<u8>>,
    stata_outputs: &BTreeMap<String, Vec<u8>>,
) -> Result<(usize, usize), String> {
    let dummy_case = DiffCase::workflow("crater_diff", "").tolerances(1e-4, 1e-4);
    let mut compared = 0usize;
    let mut deposit_compared = 0usize;
    let mut skipped_non_ext_session_log = false;
    for (rel, s_bytes) in stata_outputs {
        let ext = Path::new(rel)
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if matches!(ext.as_str(), "log" | "smcl" | "gph") {
            continue;
        }
        // Always verify the candidate file actually exists BEFORE skipping any non-`.log` session
        // log so missing output files can never silently pass.
        let Some(r_bytes) = rustata_outputs.get(rel) else {
            return Err(format!("missing_output:{rel}"));
        };
        if is_stata_gph(s_bytes) {
            if !is_rustata_gph(r_bytes) {
                return Err(format!("invalid_gph:{rel}"));
            }
            compared += 1;
            deposit_compared += 1;
            continue;
        }
        // Strip canonical Stata session-log spans ONLY on non-binary/non-structured text files:
        // - If nothing but whitespace remains, it is a pure Stata session log (skipped without
        //   incrementing `deposit_compared`, so log-only deposits still fail with
        //   `no_comparable_outputs`).
        // - If any non-log content remains (before, between, or after log spans), compare ALL of
        //   it strictly (never dropping a short table, trailing table, or sandwiched table!).
        let is_text_log_candidate = !matches!(
            ext.as_str(),
            "dta"
                | "csv"
                | "xlsx"
                | "xls"
                | "doc"
                | "docx"
                | "rtf"
                | "tex"
                | "pdf"
                | "eps"
                | "emf"
                | "png"
                | "svg"
                | "jpg"
                | "jpeg"
                | "tif"
                | "tiff"
                | "ps"
        );
        let stripped_pair = if is_text_log_candidate {
            let (s_rem, s_stripped) = strip_stata_session_logs(s_bytes);
            if s_stripped {
                if s_rem.iter().all(|b| b.is_ascii_whitespace()) {
                    skipped_non_ext_session_log = true;
                    continue;
                }
                let (r_rem, _) = strip_stata_session_logs(r_bytes);
                Some((s_rem, r_rem))
            } else {
                None
            }
        } else {
            None
        };
        let (s_eff, r_eff): (&[u8], &[u8]) = match &stripped_pair {
            Some((sr, rr)) => (sr.as_slice(), rr.as_slice()),
            None => (s_bytes.as_slice(), r_bytes.as_slice()),
        };
        compared += 1;
        if !is_harness_terminal_csv(rel) {
            deposit_compared += 1;
        }
        let mut mismatches: Vec<ParityMismatch> = Vec::new();
        match ext.as_str() {
            "dta" => {
                if let Err(e) =
                    compare_dta_bytes(&dummy_case, rel, s_bytes, r_bytes, &mut mismatches)
                {
                    return Err(format!("dta_decode:{rel}:{e}"));
                }
                if !mismatches.is_empty() {
                    return Err(format!("dta_mismatch:{rel}:{}", mismatches[0].message));
                }
            }
            "csv" => {
                if let Err(e) =
                    compare_csv_bytes(&dummy_case, rel, s_bytes, r_bytes, &mut mismatches)
                {
                    return Err(format!("csv_decode:{rel}:{e}"));
                }
                if !mismatches.is_empty() {
                    return Err(format!("csv_mismatch:{rel}:{}", mismatches[0].message));
                }
            }
            "tex" | "txt" | "tsv" => {
                let dec = if ext == "tex" {
                    OutputDecoder::LatexTable
                } else {
                    OutputDecoder::TextTable
                };
                if let Err(e) =
                    compare_text_table_bytes(&dummy_case, rel, s_eff, r_eff, dec, &mut mismatches)
                {
                    return Err(format!("text_decode:{rel}:{e}"));
                }
                if !mismatches.is_empty() {
                    return Err(format!("text_mismatch:{rel}:{}", mismatches[0].message));
                }
            }
            "xlsx" => {
                if let Err(e) =
                    compare_xlsx_bytes(&dummy_case, rel, s_bytes, r_bytes, &mut mismatches)
                {
                    return Err(format!("xlsx_decode:{rel}:{e}"));
                }
                if !mismatches.is_empty() {
                    return Err(format!("xlsx_mismatch:{rel}:{}", mismatches[0].message));
                }
            }
            "xls" if s_bytes.starts_with(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]) => {
                if let Err(e) =
                    compare_xls_bytes(&dummy_case, rel, s_bytes, r_bytes, &mut mismatches)
                {
                    return Err(format!("xls_decode:{rel}:{e}"));
                }
                if !mismatches.is_empty() {
                    return Err(format!("xls_mismatch:{rel}:{}", mismatches[0].message));
                }
            }
            "docx" => {
                if let Err(e) =
                    compare_docx_bytes(&dummy_case, rel, s_bytes, r_bytes, &mut mismatches)
                {
                    return Err(format!("docx_decode:{rel}:{e}"));
                }
                if !mismatches.is_empty() {
                    return Err(format!("docx_mismatch:{rel}:{}", mismatches[0].message));
                }
            }
            "svg" => {
                let txt = String::from_utf8_lossy(r_bytes);
                if !(r_bytes.len() > 128 && txt.contains("<svg") && txt.contains("</svg>")) {
                    return Err(format!("invalid_svg:{rel}"));
                }
            }
            "pdf" => {
                if !(r_bytes.len() > 256 && r_bytes.starts_with(b"%PDF-")) {
                    return Err(format!("invalid_pdf:{rel}"));
                }
            }
            "png" => {
                if !(r_bytes.len() > 128 && r_bytes.starts_with(&[0x89, b'P', b'N', b'G'])) {
                    return Err(format!("invalid_png:{rel}"));
                }
            }
            "eps" => {
                if !(r_bytes.len() > 128
                    && r_bytes.starts_with(b"%!PS-Adobe")
                    && r_bytes.windows(5).any(|w| w == b"%%EOF"))
                {
                    return Err(format!("invalid_eps:{rel}"));
                }
            }
            "emf" => {
                if !(r_bytes.len() > 128
                    && r_bytes.starts_with(&[0x01, 0x00, 0x00, 0x00])
                    && r_bytes.get(40..44) == Some(b" EMF"))
                {
                    return Err(format!("invalid_emf:{rel}"));
                }
            }
            "jpg" | "jpeg" if s_bytes.starts_with(&[0xFF, 0xD8, 0xFF]) => {
                // A picture that a program only copies can be short, or go on after its end mark.
                if r_bytes != s_bytes
                    && !(r_bytes.len() > 128
                        && r_bytes.starts_with(&[0xFF, 0xD8, 0xFF])
                        && r_bytes.ends_with(&[0xFF, 0xD9]))
                {
                    return Err(format!("invalid_jpg:{rel}"));
                }
            }
            _ => {
                if !s_eff.is_empty() && r_eff.is_empty() {
                    return Err(format!("empty_output:{rel}"));
                }
                let is_text = !s_eff.contains(&0)
                    && !r_eff.contains(&0)
                    && std::str::from_utf8(s_eff).is_ok()
                    && std::str::from_utf8(r_eff).is_ok();
                if is_text {
                    if let Err(e) = compare_text_table_bytes(
                        &dummy_case,
                        rel,
                        s_eff,
                        r_eff,
                        OutputDecoder::TextTable,
                        &mut mismatches,
                    ) {
                        return Err(format!("text_decode:{rel}:{e}"));
                    }
                    if !mismatches.is_empty() {
                        return Err(format!("text_mismatch:{rel}:{}", mismatches[0].message));
                    }
                } else if s_eff != r_eff {
                    return Err(format!("binary_mismatch:{rel}"));
                }
            }
        }
    }
    if compared == 0 || (skipped_non_ext_session_log && deposit_compared == 0) {
        return Err("no_comparable_outputs".into());
    }
    Ok((compared, deposit_compared))
}

/// Compare freshly written output files between Rustata and cached `stata-se` outputs.
pub fn diff_output_files(
    rustata_outputs: &BTreeMap<String, Vec<u8>>,
    stata_outputs: &BTreeMap<String, Vec<u8>>,
) -> Result<usize, String> {
    diff_output_files_detailed(rustata_outputs, stata_outputs).map(|(total, _)| total)
}

fn load_manifests(tier_b_root: &Path) -> std::io::Result<Vec<(PathBuf, DepositManifest)>> {
    let mut out = Vec::new();
    if !tier_b_root.is_dir() {
        return Ok(out);
    }
    let mut entries: Vec<_> = std::fs::read_dir(tier_b_root)?
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir() && !e.file_name().to_string_lossy().starts_with('.'))
        .collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let dep_dir = entry.path();
        let mp = dep_dir.join("manifest.json");
        if mp.is_file()
            && let Ok(raw) = std::fs::read_to_string(&mp)
            && let Ok(m) = serde_json::from_str::<DepositManifest>(&raw)
        {
            out.push((dep_dir, m));
        }
    }
    Ok(out)
}

fn validate_locked_partition(
    part: &LockedPartition,
    expected_salt: &str,
    label: &str,
) -> Result<(), String> {
    if !super::is_valid_cohort_version(&part.cohort_version) {
        return Err(format!(
            "corrupt locked partition {label}: invalid cohort_version `{}`",
            part.cohort_version
        ));
    }
    if part.salt.trim().is_empty() {
        return Err(format!("locked partition {label} has empty salt"));
    }
    if part.salt != expected_salt {
        return Err(format!(
            "locked partition salt mismatch in {label}: it was not built with the configured split salt (values withheld)"
        ));
    }
    if part.holdout_dois.len() != part.holdout_count
        || part.dev_dois.len() + part.holdout_dois.len() != part.qualified_total
    {
        return Err(format!(
            "inconsistent or redacted locked partition in {label}: qualified_total={}, holdout_count={}, lists=({}, {})",
            part.qualified_total,
            part.holdout_count,
            part.dev_dois.len(),
            part.holdout_dois.len()
        ));
    }
    let mut prev_dev: Option<&str> = None;
    for d in &part.dev_dois {
        if *d != super::normalize_doi(d) {
            return Err(format!(
                "corrupt locked partition {label}: non-normalized DOI in Dev list"
            ));
        }
        if let Some(p) = prev_dev
            && p >= d.as_str()
        {
            return Err(format!(
                "corrupt locked partition {label}: Dev list is unsorted or has duplicate DOI"
            ));
        }
        prev_dev = Some(d.as_str());
        if super::assign_split(d, &part.salt) != Split::Dev {
            return Err(format!(
                "corrupt locked partition {label}: Dev list contains Hold-Out-bucket DOI"
            ));
        }
    }
    let mut prev_ho: Option<&str> = None;
    for d in &part.holdout_dois {
        if *d != super::normalize_doi(d) {
            return Err(format!(
                "corrupt locked partition {label}: non-normalized DOI in Hold-Out list"
            ));
        }
        if let Some(p) = prev_ho
            && p >= d.as_str()
        {
            return Err(format!(
                "corrupt locked partition {label}: Hold-Out list is unsorted or has duplicate DOI"
            ));
        }
        prev_ho = Some(d.as_str());
        if super::assign_split(d, &part.salt) != Split::HoldOut {
            return Err(format!(
                "corrupt locked partition {label}: Hold-Out list contains Dev-bucket DOI"
            ));
        }
    }
    // Validate Cohort v1 / v2 / v3 provenance (delegating to LockedPartition's unified verifier
    // so v1, v2, and v3 partitions validate consistently and v4+ fails closed).
    part.validate_cohort_provenance(label)?;
    Ok(())
}

/// Validate `partition.json` against `qualification.json`, enforcing that both were built with
/// `salt`, strict uniqueness/ordering, hash-bucket membership, and exact workflow-denominator
/// agreement with passing qualification records.
pub fn load_and_validate_partition_for_run(
    tier_b_root: &Path,
    qual: &QualificationReport,
    salt: &str,
) -> Result<(), String> {
    let partition_path = tier_b_root.join("partition.json");
    let raw = std::fs::read_to_string(&partition_path).map_err(|e| {
        format!(
            "missing locked partition {} (run qualify first): {e}",
            partition_path.display()
        )
    })?;
    let disk: LockedPartition = serde_json::from_str(&raw)
        .map_err(|e| format!("corrupt locked partition {}: {e}", partition_path.display()))?;
    let label = partition_path.display().to_string();
    validate_locked_partition(&disk, salt, &label)?;
    validate_locked_partition(&qual.partition, salt, "qualification.json")?;
    if disk != qual.partition {
        return Err(format!(
            "inconsistent partition state: {} does not match qualification.json",
            partition_path.display()
        ));
    }
    // Enforce exact workflow-denominator agreement between `partition.json` and passing records.
    let mut pass_dois = BTreeSet::new();
    for rec in &qual.records {
        if rec.category == StataQualCategory::Pass {
            let norm = super::normalize_doi(&rec.doi);
            if !pass_dois.insert(norm) {
                return Err(
                    "inconsistent qualification.json: duplicate passing DOI record".to_string(),
                );
            }
        }
    }
    let mut part_dois = BTreeSet::new();
    for d in &disk.dev_dois {
        part_dois.insert(d.clone());
    }
    for d in &disk.holdout_dois {
        part_dois.insert(d.clone());
    }
    if qual.qualified_count != disk.qualified_total || pass_dois != part_dois {
        return Err(format!(
            "inconsistent workflow denominator: partition has {} DOIs, qualification has {} passing records (count={})",
            part_dois.len(),
            pass_dois.len(),
            qual.qualified_count
        ));
    }
    Ok(())
}

/// Options for versioned Crater v1/v2/v3 qualification, Dev evaluation, and blind Hold-Out runs.
#[derive(Debug, Clone)]
pub struct CraterRunOptions<'a> {
    pub cache_dir: &'a Path,
    pub ssc_plus_dir: Option<&'a Path>,
    /// Isolated Stata-only PLUS mount for packages Rustata implements natively or runs via
    /// Pure-source `.mata` fallback. Mounted ONLY on `stata-se`, NEVER on `rustata-cli`.
    pub stata_native_plus_dir: Option<&'a Path>,
    pub jobs: usize,
    pub threads: usize,
    pub timeout_secs: u64,
    /// Secret split salt from [`super::resolve_split_salt`]; every partition read must match it.
    pub salt: &'a str,
    /// Cohort label recorded in `partition.json` (`"v1"`, `"v2"`, or `"v3"`).
    pub cohort_version: &'a str,
    /// Optional read-only path to Cohort v1's `partition.json` (required for `v2` and `v3`).
    pub v1_partition_path: Option<&'a Path>,
    /// Optional read-only path to Cohort v2's `partition.json` (required for `v3`).
    pub v2_partition_path: Option<&'a Path>,
    /// When `true` for Cohort `v3`, allow prior `v2` baseline papers that do not requalify to be
    /// recorded in `baseline_missing_dev_count` / `baseline_missing_holdout_count` rather than
    /// failing closed with `BASELINE LOSS`.
    pub allow_baseline_drops: bool,
}

/// Tier B Step 2+3: Parallel `stata-se` qualification, failure taxonomy telemetry, ground-truth
/// caching under `cache_dir/crater-v1/`, and locked 75/25 partition generation.
pub fn qualify_tier_b_with_cache(
    tier_b_root: &Path,
    cache_dir: &Path,
    ssc_plus_dir: Option<&Path>,
    jobs: usize,
    timeout_secs: u64,
    salt: &str,
) -> Result<QualificationReport, String> {
    qualify_tier_b_with_options(
        tier_b_root,
        &CraterRunOptions {
            cache_dir,
            ssc_plus_dir,
            stata_native_plus_dir: None,
            jobs,
            threads: 1,
            timeout_secs,
            salt,
            cohort_version: "v1",
            v1_partition_path: None,
            v2_partition_path: None,
            allow_baseline_drops: false,
        },
    )
}

fn paths_refer_to_same_file(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| -> PathBuf {
        if let Ok(c) = std::fs::canonicalize(p) {
            return c;
        }
        let abs = if p.is_absolute() {
            p.to_path_buf()
        } else {
            std::env::current_dir()
                .unwrap_or_else(|_| PathBuf::from("."))
                .join(p)
        };
        if let Some(parent) = abs.parent()
            && let Some(name) = abs.file_name()
            && let Ok(cp) = std::fs::canonicalize(parent)
        {
            return cp.join(name);
        }
        abs
    };
    norm(a) == norm(b)
}

/// Versioned Tier B qualification supporting an isolated Stata-only `stata-native-plus` mount,
/// explicit reference-cache directory, and read-only Cohort v1 provenance comparison.
pub fn qualify_tier_b_with_options(
    tier_b_root: &Path,
    opts: &CraterRunOptions<'_>,
) -> Result<QualificationReport, String> {
    super::ssc_stage::ensure_disjoint_plus_dirs(opts.ssc_plus_dir, opts.stata_native_plus_dir)?;
    let split_salt = opts.salt;
    if split_salt.trim().is_empty() {
        return Err("crater partition salt must be non-empty".into());
    }
    let cohort_trimmed = opts.cohort_version.trim();
    let Some(cohort_num) = super::cohort_version_number(cohort_trimmed) else {
        return Err(format!(
            "invalid crater cohort version `{cohort_trimmed}` (expected `v1`, `v2`, `v3`)"
        ));
    };
    if cohort_num > 3 {
        return Err(format!(
            "unsupported crater cohort version `{cohort_trimmed}` (supported: `v1`, `v2`, `v3`)"
        ));
    }
    let stage_profile = StageProfile::for_cohort(cohort_trimmed);
    let partition_path = tier_b_root.join("partition.json");
    if cohort_num == 1 && (opts.v1_partition_path.is_some() || opts.v2_partition_path.is_some()) {
        return Err("cohort `v1` must not specify prior baseline partitions".into());
    }
    if cohort_num == 2 && opts.v1_partition_path.is_none() {
        return Err(
            "cohort `v2` requires an explicit read-only Cohort v1 baseline (--v1-partition)".into(),
        );
    }
    if cohort_num == 2 && opts.v2_partition_path.is_some() {
        return Err("cohort `v2` must not specify --v2-partition".into());
    }
    if cohort_num != 3 && opts.allow_baseline_drops {
        return Err(format!(
            "--allow-baseline-drops is only supported for cohort `v3` (got `{cohort_trimmed}`)"
        ));
    }
    if cohort_num == 3 && (opts.v1_partition_path.is_none() || opts.v2_partition_path.is_none()) {
        return Err(
            "cohort `v3` requires BOTH read-only baselines (--v1-partition and --v2-partition)"
                .into(),
        );
    }
    let load_baseline = |path: &Path, expected_cohort: &str| -> Result<LockedPartition, String> {
        if paths_refer_to_same_file(path, &partition_path) {
            return Err(format!(
                "ISOLATION VIOLATION: baseline partition ({}) must not coincide with destination partition ({})",
                path.display(),
                partition_path.display()
            ));
        }
        let raw = std::fs::read_to_string(path).map_err(|e| {
            format!(
                "failed to read Cohort {expected_cohort} baseline partition {}: {e}",
                path.display()
            )
        })?;
        let part: LockedPartition = serde_json::from_str(&raw).map_err(|e| {
            format!(
                "corrupt Cohort {expected_cohort} baseline partition {}: {e}",
                path.display()
            )
        })?;
        validate_locked_partition(&part, split_salt, &path.display().to_string())?;
        if part.cohort_version != expected_cohort {
            return Err(format!(
                "Cohort {expected_cohort} baseline {} must have cohort_version == `{expected_cohort}` (got `{}`)",
                path.display(),
                part.cohort_version
            ));
        }
        Ok(part)
    };
    let v1_baseline: Option<LockedPartition> = match opts.v1_partition_path {
        Some(p) => Some(load_baseline(p, "v1")?),
        None => None,
    };
    let v2_baseline: Option<LockedPartition> = match opts.v2_partition_path {
        Some(p) => {
            if let Some(v1_p) = opts.v1_partition_path
                && paths_refer_to_same_file(v1_p, p)
            {
                return Err(format!(
                    "ISOLATION VIOLATION: --v1-partition ({}) and --v2-partition ({}) must be distinct files",
                    v1_p.display(),
                    p.display()
                ));
            }
            Some(load_baseline(p, "v2")?)
        }
        None => None,
    };
    if cohort_num == 3 {
        let v1_b = v1_baseline.as_ref().ok_or("missing v1 baseline")?;
        let v2_b = v2_baseline.as_ref().ok_or("missing v2 baseline")?;
        LockedPartition::validate_v1_v2_baselines(v1_b, v2_b, split_salt)?;
    }

    let deposits =
        load_manifests(tier_b_root).map_err(|e| format!("failed to scan tier-b root: {e}"))?;
    let cache_dir = opts.cache_dir.to_path_buf();
    let _ = std::fs::create_dir_all(&cache_dir);
    let timeout = Duration::from_secs(opts.timeout_secs);
    let workers = opts.jobs.clamp(1, 16);

    let total_deposits = deposits.len();
    let queue = Arc::new(Mutex::new(deposits.into_iter().collect::<Vec<_>>()));
    let results = Arc::new(Mutex::new(Vec::<QualificationRecord>::new()));
    let ssc_owned = opts.ssc_plus_dir.map(Path::to_path_buf);
    let native_owned = opts.stata_native_plus_dir.map(Path::to_path_buf);
    let ssc_digest = Arc::new(hash_ssc_plus_dir(opts.ssc_plus_dir)?);
    let native_digest = Arc::new(hash_ssc_plus_dir(opts.stata_native_plus_dir)?);
    let salt_owned = split_salt.to_string();
    let refresh_cache = std::env::var("RUSTATA_REFRESH_STATA_CACHE").as_deref() == Ok("1");

    // Validate any existing locked partition (and existing qualification.json if present) BEFORE
    // running qualification so corrupt, missing, redacted, or mismatched state fails closed.
    let qual_path = tier_b_root.join("qualification.json");
    if partition_path.exists() {
        let existing_raw = std::fs::read_to_string(&partition_path).map_err(|e| {
            format!(
                "failed to read existing locked partition {}: {e}",
                partition_path.display()
            )
        })?;
        let existing: LockedPartition = serde_json::from_str(&existing_raw).map_err(|e| {
            format!(
                "corrupt existing locked partition {}: {e}",
                partition_path.display()
            )
        })?;
        validate_locked_partition(&existing, split_salt, &partition_path.display().to_string())?;
        if existing.cohort_version != cohort_trimmed {
            return Err(format!(
                "ISOLATION VIOLATION: refusing to overwrite existing `{}` partition at {} with cohort `{cohort_trimmed}`",
                existing.cohort_version,
                partition_path.display()
            ));
        }
        if qual_path.exists() {
            let prev_q_raw = std::fs::read_to_string(&qual_path)
                .map_err(|e| format!("failed to read existing {}: {e}", qual_path.display()))?;
            let prev_q: QualificationReport = serde_json::from_str(&prev_q_raw)
                .map_err(|e| format!("corrupt existing {}: {e}", qual_path.display()))?;
            load_and_validate_partition_for_run(tier_b_root, &prev_q, split_salt)?;
        }
    } else if qual_path.exists() {
        return Err(format!(
            "inconsistent partition state: {} exists without locked {}",
            qual_path.display(),
            partition_path.display()
        ));
    }

    std::thread::scope(|s| {
        for _ in 0..workers {
            let q = Arc::clone(&queue);
            let res = Arc::clone(&results);
            let cdir = cache_dir.clone();
            let ssc = ssc_owned.clone();
            let native = native_owned.clone();
            let digest = Arc::clone(&ssc_digest);
            let ndigest = Arc::clone(&native_digest);
            let salt_ref = salt_owned.clone();
            s.spawn(move || {
                loop {
                    let next = {
                        let mut guard = q.lock().expect("queue lock");
                        guard.pop()
                    };
                    let Some((dep_dir, manifest)) = next else {
                        break;
                    };
                    let rec = qualify_one(
                        &dep_dir,
                        &manifest,
                        ssc.as_deref(),
                        digest.as_deref(),
                        native.as_deref(),
                        ndigest.as_deref(),
                        &salt_ref,
                        &cdir,
                        timeout,
                        refresh_cache,
                        stage_profile,
                    );
                    let mut guard = res.lock().expect("results lock");
                    guard.push(rec);
                    let done = guard.len();
                    if done.is_multiple_of(25) || done == total_deposits {
                        let passed = guard
                            .iter()
                            .filter(|r| r.category == StataQualCategory::Pass)
                            .count();
                        eprintln!(
                            "[crater qualify] {done}/{total_deposits} processed ({passed} qualified)"
                        );
                    }
                }
            });
        }
    });

    let mut records = Arc::try_unwrap(results).unwrap().into_inner().unwrap();
    records.sort_by(|a, b| a.doi.cmp(&b.doi));

    let mut taxonomy_counts = BTreeMap::new();
    let mut licenses = BTreeMap::new();
    let mut qualified_dois = Vec::new();
    for r in &records {
        // Keep infrastructure failures (sandbox/IO errors where Stata did not run) separate from
        // the empirical Stata failure taxonomy.
        if !matches!(r.category, StataQualCategory::InfraError(_)) {
            *taxonomy_counts.entry(r.category.label()).or_insert(0usize) += 1;
        }
        *licenses.entry(r.license.label()).or_insert(0usize) += 1;
        if r.category == StataQualCategory::Pass {
            qualified_dois.push(r.doi.clone());
        }
    }

    let partition = if cohort_num == 3 {
        let v1_b = v1_baseline.as_ref().ok_or("missing v1 baseline")?;
        let v2_b = v2_baseline.as_ref().ok_or("missing v2 baseline")?;
        match LockedPartition::build_v3_with_baselines(
            &qualified_dois,
            split_salt,
            v1_b,
            v2_b,
            opts.allow_baseline_drops,
        ) {
            Ok(p) => p,
            Err(err) if err.starts_with("BASELINE LOSS:") => {
                // Keep `partition.json` and `qualification.json` unwritten (fail-closed), while
                // persisting a firewall-redacted diagnostic artifact (Dev-only records + aggregate
                // taxonomy, ZERO Hold-Out DOIs) so a long qualification run's taxonomy is never lost.
                let dev_records: Vec<&QualificationRecord> = records
                    .iter()
                    .filter(|r| assign_split(&r.doi, split_salt) == Split::Dev)
                    .collect();
                let diag = serde_json::json!({
                    "schema_version": 1,
                    "cohort_version": "v3",
                    "firewall_redacted": true,
                    "error": err,
                    "total_sampled": records.len(),
                    "qualified_count": qualified_dois.len(),
                    "taxonomy_counts": taxonomy_counts,
                    "licenses": licenses,
                    "dev_records": dev_records,
                });
                let diag_path = tier_b_root.join("qualification-failed-baseline.json");
                let diag_status = match write_file_atomic(
                    &diag_path,
                    serde_json::to_string_pretty(&diag).unwrap().as_bytes(),
                ) {
                    Ok(()) => format!("wrote redacted diagnostics to {}", diag_path.display()),
                    Err(we) => format!(
                        "failed to write redacted diagnostics to {}: {we}",
                        diag_path.display()
                    ),
                };
                let tax_summary: Vec<String> = taxonomy_counts
                    .iter()
                    .map(|(k, v)| format!("{k}={v}"))
                    .collect();
                return Err(format!(
                    "{err} (sampled={}, qualified={}, taxonomy=[{}]; {diag_status}; rerun with --allow-baseline-drops to reuse cached captures and lock partition)",
                    records.len(),
                    qualified_dois.len(),
                    tax_summary.join(", "),
                ));
            }
            Err(err) => return Err(err),
        }
    } else {
        LockedPartition::build_with_cohort(
            &qualified_dois,
            split_salt,
            cohort_trimmed,
            v1_baseline.as_ref(),
        )?
    };

    let report = QualificationReport {
        schema_version: 1,
        total_sampled: records.len(),
        qualified_count: qualified_dois.len(),
        taxonomy_counts,
        licenses,
        partition,
        records,
    };

    write_file_atomic(
        &tier_b_root.join("partition.json"),
        serde_json::to_string_pretty(&report.partition)
            .unwrap()
            .as_bytes(),
    )?;
    write_file_atomic(
        &tier_b_root.join("qualification.json"),
        serde_json::to_string_pretty(&report).unwrap().as_bytes(),
    )?;
    Ok(report)
}

fn deposit_contains_nested_archive(dir: &Path) -> bool {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(cur) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&cur) else {
            continue;
        };
        for entry in rd.filter_map(Result::ok) {
            let Ok(ft) = entry.file_type() else {
                continue;
            };
            if ft.is_symlink() {
                continue;
            }
            let p = entry.path();
            if ft.is_dir() {
                let ns = entry.file_name();
                if ns != ".git" && ns != "__MACOSX" {
                    stack.push(p);
                }
            } else if ft.is_file() {
                let low = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if low.ends_with(".zip")
                    || low.ends_with(".tar.gz")
                    || low.ends_with(".tgz")
                    || low.ends_with(".gz")
                {
                    return true;
                }
            }
        }
    }
    false
}

/// Discover entrypoint on `dep_dir`, falling back to a temporary safe nested-archive probe ONLY
/// when `dep_dir` has no directly unpacked `.do` scripts and contains a nested archive.
fn discover_entrypoint_with_nested_archives(
    dep_dir: &Path,
    profile: StageProfile,
) -> Option<PathBuf> {
    if let Some(entry) = discover_entrypoint(dep_dir) {
        return Some(entry);
    }
    if !deposit_contains_nested_archive(dep_dir) {
        return None;
    }
    let tmp = tempfile::tempdir().ok()?;
    copy_stage_dir(dep_dir, tmp.path()).ok()?;
    let mut ignored = Vec::new();
    unpack_nested_archives_in_stage_with_profile(tmp.path(), &mut ignored, profile);
    discover_entrypoint(tmp.path())
}

#[allow(clippy::too_many_arguments)]
fn qualify_one(
    dep_dir: &Path,
    manifest: &DepositManifest,
    ssc_plus_dir: Option<&Path>,
    ssc_plus_digest: Option<&str>,
    stata_native_plus_dir: Option<&Path>,
    stata_native_plus_digest: Option<&str>,
    split_salt: &str,
    cache_dir: &Path,
    timeout: Duration,
    refresh_cache: bool,
    profile: StageProfile,
) -> QualificationRecord {
    let is_dev_bucket = assign_split(&manifest.doi, split_salt) == Split::Dev;
    let Some(entry_rel) = discover_entrypoint_with_nested_archives(dep_dir, profile) else {
        return QualificationRecord {
            doi: manifest.doi.clone(),
            slug: manifest.slug.clone(),
            license: manifest.license.clone(),
            entrypoint: None,
            category: StataQualCategory::NoEntrypoint,
            stata_rc: 601,
            stata_ms: 0,
            output_files: 0,
            ref_cache_key: None,
            mechanical_transforms: Vec::new(),
            missing_command_hint: None,
        };
    };

    let key = match compute_ref_cache_key_for_profile(
        &manifest.doi,
        &manifest.slug,
        &entry_rel,
        dep_dir,
        ssc_plus_digest,
        stata_native_plus_digest,
        profile,
    ) {
        Ok(k) => k,
        Err(_) => {
            return QualificationRecord {
                doi: manifest.doi.clone(),
                slug: manifest.slug.clone(),
                license: manifest.license.clone(),
                entrypoint: Some(entry_rel.display().to_string()),
                category: StataQualCategory::InfraError("input_hash_failed".into()),
                stata_rc: 126,
                stata_ms: 0,
                output_files: 0,
                ref_cache_key: None,
                mechanical_transforms: Vec::new(),
                missing_command_hint: None,
            };
        }
    };
    let pass_path = cache_dir.join(format!("{key}.json"));
    let fail_path = cache_dir.join(format!("{key}.fail.json"));
    if !refresh_cache {
        if let Ok(raw) = std::fs::read_to_string(&pass_path)
            && let Ok(cap) = serde_json::from_str::<CraterRefCapture>(&raw)
            && cap.doi == manifest.doi
            && cap.entrypoint == entry_rel.display().to_string()
            && cap.stata_rc == 0
        {
            return QualificationRecord {
                doi: manifest.doi.clone(),
                slug: manifest.slug.clone(),
                license: manifest.license.clone(),
                entrypoint: Some(cap.entrypoint),
                category: StataQualCategory::Pass,
                stata_rc: 0,
                stata_ms: cap.stata_ms,
                output_files: cap.output_files.len(),
                ref_cache_key: Some(key),
                mechanical_transforms: cap.mechanical_transforms,
                missing_command_hint: None,
            };
        }
        if let Ok(raw) = std::fs::read_to_string(&fail_path)
            && let Ok(fcap) = serde_json::from_str::<CraterFailCapture>(&raw)
            && fcap.doi == manifest.doi
            && fcap.entrypoint == entry_rel.display().to_string()
            && !matches!(fcap.category, StataQualCategory::InfraError(_))
            && !(fcap.category == StataQualCategory::Timeout
                && timeout.as_secs() > fcap.timeout_secs)
        {
            return QualificationRecord {
                doi: manifest.doi.clone(),
                slug: manifest.slug.clone(),
                license: manifest.license.clone(),
                entrypoint: Some(fcap.entrypoint),
                category: fcap.category,
                stata_rc: fcap.stata_rc,
                stata_ms: fcap.stata_ms,
                output_files: 0,
                ref_cache_key: None,
                mechanical_transforms: fcap.mechanical_transforms,
                missing_command_hint: if is_dev_bucket {
                    fcap.missing_command_hint
                } else {
                    None
                },
            };
        }
    }

    // Under V3, retry transient `r(692)` (file I/O error, e.g. fleeting tmpfs contention during
    // multi-hour qualification) or POSIX signal-crash exit codes (`129..=160`, e.g. intermittent
    // `stata-se` Linux `SIGABRT` `rc=134`) ONCE in a fresh disposable stage before classifying or
    // caching.
    let max_attempts = if profile == StageProfile::V3 {
        2u8
    } else {
        1u8
    };
    let mut attempt = 0u8;
    let (tmp, mechanical_transforms, before, before_keys, run) = loop {
        attempt += 1;
        let Ok(tmp) = tempfile::tempdir() else {
            return QualificationRecord {
                doi: manifest.doi.clone(),
                slug: manifest.slug.clone(),
                license: manifest.license.clone(),
                entrypoint: Some(entry_rel.display().to_string()),
                category: StataQualCategory::InfraError("stage_tempdir_failed".into()),
                stata_rc: 126,
                stata_ms: 0,
                output_files: 0,
                ref_cache_key: None,
                mechanical_transforms: Vec::new(),
                missing_command_hint: None,
            };
        };
        let Ok(mechanical_transforms) = prepare_staged_deposit_with_profile(
            dep_dir,
            tmp.path(),
            &entry_rel,
            ssc_plus_dir,
            stata_native_plus_dir,
            profile,
        ) else {
            return QualificationRecord {
                doi: manifest.doi.clone(),
                slug: manifest.slug.clone(),
                license: manifest.license.clone(),
                entrypoint: Some(entry_rel.display().to_string()),
                category: StataQualCategory::InfraError("stage_prepare_failed".into()),
                stata_rc: 126,
                stata_ms: 0,
                output_files: 0,
                ref_cache_key: None,
                mechanical_transforms: Vec::new(),
                missing_command_hint: None,
            };
        };

        let before = snapshot_dir_files(tmp.path());
        let before_keys: BTreeSet<String> = before.keys().cloned().collect();
        let run = run_stata_isolated(
            tmp.path(),
            &entry_rel,
            ssc_plus_dir,
            stata_native_plus_dir,
            timeout,
            profile,
        );
        if should_retry_v3_qualify_attempt(
            attempt,
            max_attempts,
            run.rc,
            run.proc_rc,
            run.timed_out,
            run.infra_err.is_some(),
        ) {
            continue;
        }
        break (tmp, mechanical_transforms, before, before_keys, run);
    };
    let StataRun {
        rc,
        ms,
        paper: stata_paper,
        timed_out,
        infra_err,
        log,
        ..
    } = run;
    if let Some(reason) = infra_err {
        return QualificationRecord {
            doi: manifest.doi.clone(),
            slug: manifest.slug.clone(),
            license: manifest.license.clone(),
            entrypoint: Some(entry_rel.display().to_string()),
            category: StataQualCategory::InfraError(reason),
            stata_rc: rc,
            stata_ms: ms,
            output_files: 0,
            ref_cache_key: None,
            mechanical_transforms,
            missing_command_hint: None,
        };
    }

    let mut category = classify_stata_failure(rc, &log, timed_out);
    // Strict Hold-Out firewall: ONLY harvest missing command hints for Dev-bucket deposits!
    let missing_command_hint = if is_dev_bucket && category == StataQualCategory::MissingSscPackage
    {
        extract_missing_command_hint(rc, &log)
    } else {
        None
    };
    let mut ref_key = None;
    let mut out_count = 0usize;
    if category == StataQualCategory::Pass {
        let after = snapshot_dir_files(tmp.path());
        let mut newly_written = BTreeMap::new();
        for (k, v) in after {
            let changed = !before_keys.contains(&k) || before.get(&k) != Some(&v);
            if changed {
                newly_written.insert(k, v);
            }
        }
        out_count = newly_written.len();
        let capture = CraterRefCapture {
            doi: manifest.doi.clone(),
            entrypoint: entry_rel.display().to_string(),
            stata_rc: rc,
            stata_ms: ms,
            stata_paper,
            qualified_stata_ms: None,
            output_files: newly_written,
            mechanical_transforms: mechanical_transforms.clone(),
        };
        let write_ok = serde_json::to_string(&capture)
            .map_err(|e| e.to_string())
            .and_then(|json| write_file_atomic(&pass_path, json.as_bytes()));
        if write_ok.is_ok() {
            let _ = std::fs::remove_file(&fail_path);
            ref_key = Some(key);
        } else {
            category = StataQualCategory::InfraError("cache_write_failed".into());
            out_count = 0;
        }
    } else {
        if pass_path.exists() && std::fs::remove_file(&pass_path).is_err() {
            category = StataQualCategory::InfraError("cache_evict_failed".into());
        } else {
            let fcap = CraterFailCapture {
                doi: manifest.doi.clone(),
                entrypoint: entry_rel.display().to_string(),
                category: category.clone(),
                stata_rc: rc,
                stata_ms: ms,
                timeout_secs: timeout.as_secs(),
                mechanical_transforms: mechanical_transforms.clone(),
                missing_command_hint: missing_command_hint.clone(),
            };
            if let Ok(json) = serde_json::to_string(&fcap)
                && write_file_atomic(&fail_path, json.as_bytes()).is_err()
            {
                category = StataQualCategory::InfraError("cache_write_failed".into());
            }
        }
    }

    QualificationRecord {
        doi: manifest.doi.clone(),
        slug: manifest.slug.clone(),
        license: manifest.license.clone(),
        entrypoint: Some(entry_rel.display().to_string()),
        category,
        stata_rc: rc,
        stata_ms: ms,
        output_files: out_count,
        ref_cache_key: ref_key,
        mechanical_transforms,
        missing_command_hint,
    }
}

/// The qualified Dev workflows of `qual`, each cleared by [`HoldOutFirewall::assert_dev_allowed`].
/// Fails closed unless they are exactly the locked partition's Dev DOIs.
fn select_dev_work(qual: &QualificationReport) -> Result<Vec<QualificationRecord>, String> {
    let mut dev_work = Vec::new();
    for rec in &qual.records {
        if rec.category != StataQualCategory::Pass
            || qual.partition.split_of(&rec.doi) != Some(Split::Dev)
        {
            continue;
        }
        HoldOutFirewall::assert_dev_allowed(&qual.partition, &rec.doi)?;
        dev_work.push(rec.clone());
    }
    let mut selected: Vec<String> = dev_work
        .iter()
        .map(|r| super::normalize_doi(&r.doi))
        .collect();
    selected.sort();
    if selected != qual.partition.dev_dois {
        return Err(format!(
            "inconsistent Dev work set: {} qualified Dev records do not match the {} Dev DOIs of the locked partition",
            selected.len(),
            qual.partition.dev_dois.len()
        ));
    }
    Ok(dev_work)
}

/// Read and validate `qualification.json` + `partition.json` (never written here) and select the
/// Dev workflows, with the staging profile of their cohort.
fn load_dev_work(
    tier_b_root: &Path,
    salt: &str,
) -> Result<(StageProfile, Vec<QualificationRecord>), String> {
    let qual_raw = std::fs::read_to_string(tier_b_root.join("qualification.json"))
        .map_err(|e| format!("missing qualification.json (run qualify first): {e}"))?;
    let qual: QualificationReport =
        serde_json::from_str(&qual_raw).map_err(|e| format!("invalid qualification.json: {e}"))?;
    load_and_validate_partition_for_run(tier_b_root, &qual, salt)?;
    let profile = StageProfile::for_cohort(&qual.partition.cohort_version);
    Ok((profile, select_dev_work(&qual)?))
}

/// Absolute, symlink-free form of `path`, which need not exist yet. Fails closed when the missing
/// part cannot be resolved (a dangling symlink, or `..` below a directory that does not exist).
fn resolve_unaliased(path: &Path) -> Result<PathBuf, String> {
    let fail = |e: std::io::Error| format!("cannot resolve {}: {e}", path.display());
    let abs = std::path::absolute(path).map_err(fail)?;
    let mut existing = abs.as_path();
    let mut missing = Vec::new();
    loop {
        match std::fs::canonicalize(existing) {
            Ok(real) => return Ok(missing.iter().rev().fold(real, |dir, name| dir.join(name))),
            Err(e) => {
                let absent = e.kind() == std::io::ErrorKind::NotFound
                    && std::fs::symlink_metadata(existing).is_err();
                let (true, Some(name), Some(parent)) =
                    (absent, existing.file_name(), existing.parent())
                else {
                    return Err(fail(e));
                };
                missing.push(name.to_os_string());
                existing = parent;
            }
        }
    }
}

/// Resolve the re-timing output cache, refusing any directory that is, contains or lies inside a
/// reference cache or a corpus input directory. Creates nothing.
fn resolve_retime_cache_dir(
    tier_b_root: &Path,
    out_ref_cache: &Path,
    opts: &CraterRunOptions<'_>,
) -> Result<PathBuf, String> {
    let out = resolve_unaliased(out_ref_cache)?;
    let tier_b = resolve_unaliased(tier_b_root)?;
    let mut protected = vec![
        ("the source --ref-cache", opts.cache_dir.to_path_buf()),
        ("<root>/tier-b", tier_b.clone()),
    ];
    // `tier-b` may be a symlink into another corpus root: protect the root it is named in and the
    // root it really lies in.
    let named_tier_b = std::path::absolute(tier_b_root).map_err(|e| e.to_string())?;
    for root in [named_tier_b.parent(), tier_b.parent()]
        .into_iter()
        .flatten()
    {
        protected.push(("<root>/ref-cache", root.join("ref-cache")));
        protected.push(("<root>/tier-a", root.join("tier-a")));
    }
    for cohort in ["v1", "v2", "v3"] {
        let label = "a default cohort ref-cache";
        protected.push((label, ref_cache_root_for_namespace(cohort)));
        for base in [Some(home_ref_cache_base()), configured_ref_cache_base()] {
            protected.extend(base.map(|b| (label, b.join(format!("crater-{cohort}")))));
        }
    }
    for plus in [opts.ssc_plus_dir, opts.stata_native_plus_dir] {
        protected.extend(plus.map(|p| ("a mounted PLUS directory", p.to_path_buf())));
    }
    for (label, dir) in protected {
        let dir = resolve_unaliased(&dir)?;
        if out.starts_with(&dir) || dir.starts_with(&out) {
            return Err(format!(
                "ISOLATION VIOLATION: --out-ref-cache {} overlaps {label} ({}); give it a directory of its own",
                out.display(),
                dir.display()
            ));
        }
    }
    Ok(out)
}

/// Marks a directory as an output cache of [`retime_dev_stata`].
const RETIME_CACHE_MARKER: &str = ".retime-dev-stata";

/// Create the output cache, or continue one that an earlier re-timing made. Any other directory
/// that is not empty is refused without opening its files: it may be a reference cache that no
/// path check knows of, such as that of another corpus root.
fn claim_retime_cache_dir(out_dir: &Path) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot use {}: {e}", out_dir.display());
    std::fs::create_dir_all(out_dir).map_err(fail)?;
    let marker = out_dir.join(RETIME_CACHE_MARKER);
    if marker.is_file() {
        return Ok(());
    }
    if std::fs::read_dir(out_dir).map_err(fail)?.next().is_some() {
        return Err(format!(
            "ISOLATION VIOLATION: --out-ref-cache {} is not empty and was not made by retime-dev-stata; give it a new directory",
            out_dir.display()
        ));
    }
    std::fs::write(&marker, "paper-only Dev ref-cache\n").map_err(fail)
}

/// A Dev workflow [`retime_dev_stata`] left without a paper-only capture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RetimeGap {
    pub doi: String,
    pub reason: String,
}

/// What [`retime_dev_stata`] did with every qualified Dev workflow.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RetimeDevSummary {
    pub total_dev: usize,
    /// Already in the output cache with a paper-only time (`stata-se` not run).
    pub reused_cached: usize,
    pub retimed_ok: usize,
    /// Passed again, but its timing markers gave no paper-only time.
    pub missing_paper_time: usize,
    /// Did not pass again, or no longer matches its qualification record.
    pub rc_mismatch_or_failed: usize,
    /// The workflows of the last two counts, by DOI.
    pub gaps: Vec<RetimeGap>,
}

impl RetimeDevSummary {
    /// Fails unless every Dev workflow has a paper-only capture, naming at most ten that do not.
    pub fn require_complete(&self) -> Result<(), String> {
        let ready = self.reused_cached + self.retimed_ok;
        if self.total_dev > 0 && ready == self.total_dev && self.gaps.is_empty() {
            return Ok(());
        }
        let sample: Vec<String> = self
            .gaps
            .iter()
            .take(10)
            .map(|g| format!("{} ({})", g.doi, g.reason))
            .collect();
        Err(format!(
            "INCOMPLETE paper-only ref-cache: {ready} of {} Dev workflows are ready, missing_paper_time={}, rc_mismatch_or_failed={}; do not publish from it. Dev sample: [{}]",
            self.total_dev,
            self.missing_paper_time,
            self.rc_mismatch_or_failed,
            sample.join(", ")
        ))
    }
}

enum RetimeOutcome {
    ReusedCached,
    Retimed,
    MissingPaperTime,
}

/// Inputs shared by every workflow of one [`retime_dev_stata`] run.
struct RetimeRun<'a> {
    tier_b_root: &'a Path,
    out_dir: &'a Path,
    opts: &'a CraterRunOptions<'a>,
    ssc_digest: Option<String>,
    native_digest: Option<String>,
    refresh: bool,
    profile: StageProfile,
}

impl RetimeRun<'_> {
    /// Re-time one Dev workflow through [`qualify_one`] in a private cache directory, and publish
    /// the capture only once it is verified: the output cache never holds a workflow that failed,
    /// has no paper-only time, or does not match `rec`. The error is a short failure reason.
    fn retime(&self, rec: &QualificationRecord) -> Result<RetimeOutcome, String> {
        let key = rec
            .ref_cache_key
            .as_deref()
            .ok_or("missing_ref_cache_key")?;
        let entrypoint = rec.entrypoint.as_deref().ok_or("missing_entrypoint")?;
        // The deposit directory must be this DOI's own before anything in it is read.
        let dep_dir = self.tier_b_root.join(&rec.slug);
        if rec.slug != super::doi_slug(&rec.doi)
            || !std::fs::canonicalize(&dep_dir).is_ok_and(|real| real.ends_with(&rec.slug))
        {
            return Err("deposit_identity_mismatch".into());
        }
        let manifest: DepositManifest = std::fs::read_to_string(dep_dir.join("manifest.json"))
            .ok()
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .ok_or("unreadable_manifest")?;
        if manifest.doi != rec.doi || manifest.slug != rec.slug {
            return Err("deposit_identity_mismatch".into());
        }
        let current_key = compute_ref_cache_key_for_profile(
            &rec.doi,
            &rec.slug,
            Path::new(entrypoint),
            &dep_dir,
            self.ssc_digest.as_deref(),
            self.native_digest.as_deref(),
            self.profile,
        )
        .map_err(|_| "input_hash_error")?;
        if current_key != key {
            return Err("stale_ref_cache_key".into());
        }

        let cache_file = format!("{key}.json");
        let read_capture = |dir: &Path| {
            std::fs::read_to_string(dir.join(&cache_file))
                .ok()
                .and_then(|raw| serde_json::from_str::<CraterRefCapture>(&raw).ok())
        };
        // `run-dev` compares only the files a capture has, so a run that lost some of them (a
        // failure under `capture` still exits 0) must not stand in for the qualified one.
        let same_outputs = |cap: &CraterRefCapture| cap.output_files.len() == rec.output_files;
        let timed = |cap: &CraterRefCapture| {
            cap.stata_paper
                .is_some_and(|p| p.ms.is_finite() && p.ms > 0.0)
        };
        let reusable = |c: CraterRefCapture| c.is_capture_of(rec) && same_outputs(&c) && timed(&c);
        if !self.refresh && read_capture(self.out_dir).is_some_and(reusable) {
            return Ok(RetimeOutcome::ReusedCached);
        }
        // Whatever else is cached under this key must not outlive a re-timing that fails.
        let out_path = self.out_dir.join(&cache_file);
        if let Err(e) = std::fs::remove_file(&out_path)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return Err("cache_evict_failed".into());
        }

        let staging = tempfile::tempdir().map_err(|_| "staging_tempdir_failed")?;
        let run = qualify_one(
            &dep_dir,
            &manifest,
            self.opts.ssc_plus_dir,
            self.ssc_digest.as_deref(),
            self.opts.stata_native_plus_dir,
            self.native_digest.as_deref(),
            self.opts.salt,
            staging.path(),
            Duration::from_secs(self.opts.timeout_secs),
            true,
            self.profile,
        );
        if run.category != StataQualCategory::Pass {
            return Err(run.category.label());
        }
        let mut capture = read_capture(staging.path()).ok_or("capture_key_drift")?;
        capture.qualified_stata_ms = Some(rec.stata_ms);
        if !capture.is_capture_of(rec) {
            return Err("capture_drift_from_qualification".into());
        }
        if !same_outputs(&capture) {
            let (now, then) = (capture.output_files.len(), rec.output_files);
            return Err(format!("{now} output files, {then} at qualification"));
        }
        if !timed(&capture) {
            return Ok(RetimeOutcome::MissingPaperTime);
        }
        let json = serde_json::to_string(&capture).map_err(|_| "cache_write_failed")?;
        write_file_atomic(&out_path, json.as_bytes()).map_err(|_| "cache_write_failed")?;
        Ok(RetimeOutcome::Retimed)
    }
}

/// Re-time `stata-se` on the qualified Dev workflows ONLY, with the paper-only clock, into
/// `out_ref_cache`, so that `run-dev --ref-cache <out_ref_cache>` compares paper-only times.
///
/// Same capture path, cache keys and mechanical transforms as qualification. `qualification.json`,
/// `partition.json` and the source reference cache (`opts.cache_dir`, used for the alias check
/// alone) are never written, and no Hold-Out or non-qualified deposit is opened. A workflow already
/// in `out_ref_cache` with a paper-only time is not run again unless
/// `RUSTATA_REFRESH_STATA_CACHE=1`. Callers must check [`RetimeDevSummary::require_complete`].
pub fn retime_dev_stata(
    tier_b_root: &Path,
    out_ref_cache: &Path,
    opts: &CraterRunOptions<'_>,
) -> Result<RetimeDevSummary, String> {
    super::ssc_stage::ensure_disjoint_plus_dirs(opts.ssc_plus_dir, opts.stata_native_plus_dir)?;
    let out_dir = resolve_retime_cache_dir(tier_b_root, out_ref_cache, opts)?;
    let (profile, dev_work) = load_dev_work(tier_b_root, opts.salt)?;
    let run = RetimeRun {
        tier_b_root,
        out_dir: &out_dir,
        opts,
        ssc_digest: hash_ssc_plus_dir(opts.ssc_plus_dir)?,
        native_digest: hash_ssc_plus_dir(opts.stata_native_plus_dir)?,
        refresh: std::env::var("RUSTATA_REFRESH_STATA_CACHE").as_deref() == Ok("1"),
        profile,
    };
    claim_retime_cache_dir(&out_dir)?;

    let total_dev = dev_work.len();
    let queue = Mutex::new(dev_work.iter());
    let summary = Mutex::new(RetimeDevSummary {
        total_dev,
        ..RetimeDevSummary::default()
    });
    std::thread::scope(|s| {
        for _ in 0..opts.jobs.clamp(1, 16) {
            s.spawn(|| {
                loop {
                    let next = queue.lock().expect("queue").next();
                    let Some(rec) = next else { break };
                    let outcome = run.retime(rec);
                    let mut sum = summary.lock().expect("summary");
                    let gap = match outcome {
                        Ok(RetimeOutcome::ReusedCached) => {
                            sum.reused_cached += 1;
                            None
                        }
                        Ok(RetimeOutcome::Retimed) => {
                            sum.retimed_ok += 1;
                            None
                        }
                        Ok(RetimeOutcome::MissingPaperTime) => {
                            sum.missing_paper_time += 1;
                            Some("missing_paper_time".to_string())
                        }
                        Err(reason) => {
                            sum.rc_mismatch_or_failed += 1;
                            Some(reason)
                        }
                    };
                    sum.gaps.extend(gap.map(|reason| RetimeGap {
                        doi: rec.doi.clone(),
                        reason,
                    }));
                    let ready = sum.reused_cached + sum.retimed_ok;
                    let done = ready + sum.gaps.len();
                    if done.is_multiple_of(25) || done == total_dev {
                        eprintln!(
                            "[crater retime-dev-stata] {done}/{total_dev} processed ({ready} paper-only)"
                        );
                    }
                }
            });
        }
    });
    let mut summary = summary.into_inner().expect("summary");
    summary.gaps.sort_by(|a, b| a.doi.cmp(&b.doi));
    Ok(summary)
}

/// Tier B Step 4 (Dev Split Only): Run Rustata (`threads = 1`) over `Split::Dev` deposits ONLY,
/// enforcing [`HoldOutFirewall::assert_dev_allowed`], diffing freshly written files against
/// cached `stata-se` outputs, and clustering failures by root cause.
pub fn run_dev_split_with_cache(
    tier_b_root: &Path,
    cache_dir: &Path,
    cli_path: &Path,
    ssc_plus_dir: Option<&Path>,
    jobs: usize,
    timeout_secs: u64,
    salt: &str,
) -> Result<DevRunReport, String> {
    run_dev_split_with_options(
        tier_b_root,
        cli_path,
        &CraterRunOptions {
            cache_dir,
            ssc_plus_dir,
            stata_native_plus_dir: None,
            jobs,
            threads: 1,
            timeout_secs,
            salt,
            cohort_version: "v1",
            v1_partition_path: None,
            v2_partition_path: None,
            allow_baseline_drops: false,
        },
    )
}

/// Versioned Dev-split evaluation accepting explicit `cache_dir` and `stata_native_plus_dir`
/// (used ONLY for fail-closed ref-cache key validation & symmetric SSC short-circuiting; NEVER
/// mounted on `rustata-cli`).
pub fn run_dev_split_with_options(
    tier_b_root: &Path,
    cli_path: &Path,
    opts: &CraterRunOptions<'_>,
) -> Result<DevRunReport, String> {
    super::ssc_stage::ensure_disjoint_plus_dirs(opts.ssc_plus_dir, opts.stata_native_plus_dir)?;
    if opts.threads != 1 {
        return Err(format!(
            "crater parity evaluation requires threads == 1 (got {})",
            opts.threads
        ));
    }
    let (stage_profile, dev_work) = load_dev_work(tier_b_root, opts.salt)?;
    let cache_dir = opts.cache_dir.to_path_buf();
    let timeout = Duration::from_secs(opts.timeout_secs);
    let workers = opts.jobs.clamp(1, 16);
    let rustata_threads = opts.threads;

    let total_dev_work = dev_work.len();
    let queue = Arc::new(Mutex::new(dev_work));
    let outcomes = Arc::new(Mutex::new(Vec::<DevOutcome>::new()));
    let root_owned = tier_b_root.to_path_buf();
    let cli_owned = cli_path.to_path_buf();
    let ssc_owned = opts.ssc_plus_dir.map(Path::to_path_buf);
    let native_owned = opts.stata_native_plus_dir.map(Path::to_path_buf);
    let ssc_digest = Arc::new(hash_ssc_plus_dir(opts.ssc_plus_dir)?);
    let native_digest = Arc::new(hash_ssc_plus_dir(opts.stata_native_plus_dir)?);

    std::thread::scope(|s| {
        for _ in 0..workers {
            let q = Arc::clone(&queue);
            let out = Arc::clone(&outcomes);
            let rdir = root_owned.clone();
            let cli = cli_owned.clone();
            let cdir = cache_dir.clone();
            let ssc = ssc_owned.clone();
            let native = native_owned.clone();
            let digest = Arc::clone(&ssc_digest);
            let ndigest = Arc::clone(&native_digest);
            s.spawn(move || {
                loop {
                    let next = { q.lock().expect("queue").pop() };
                    let Some(rec) = next else { break };
                    let o = evaluate_single_rustata(
                        &rdir.join(&rec.slug),
                        &rec,
                        &cli,
                        ssc.as_deref(),
                        digest.as_deref(),
                        native.as_deref(),
                        ndigest.as_deref(),
                        &cdir,
                        rustata_threads,
                        timeout,
                        stage_profile,
                    );
                    let mut guard = out.lock().expect("outcomes");
                    guard.push(o);
                    let done = guard.len();
                    if done.is_multiple_of(25) || done == total_dev_work {
                        let passed = guard.iter().filter(|x| x.pass).count();
                        eprintln!(
                            "[crater run-dev] {done}/{total_dev_work} evaluated ({passed} passed)"
                        );
                    }
                }
            });
        }
    });

    let mut outcomes = Arc::try_unwrap(outcomes).unwrap().into_inner().unwrap();
    outcomes.sort_by(|a, b| a.doi.cmp(&b.doi));

    let total_dev = outcomes.len();
    let passed = outcomes.iter().filter(|o| o.pass).count();
    let pass_rate = if total_dev > 0 {
        (passed as f64) / (total_dev as f64)
    } else {
        0.0
    };

    let pass_clocks: Vec<PaperClocks> = outcomes
        .iter()
        .filter(|o| o.pass)
        .map(DevOutcome::clocks)
        .collect();

    let mut clusters_map: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for o in &outcomes {
        if let Some(sig) = &o.failure_signature {
            clusters_map
                .entry(sig.clone())
                .or_default()
                .push(o.doi.clone());
        }
    }
    let mut failure_clusters: Vec<FailureCluster> = clusters_map
        .into_iter()
        .map(|(signature, mut dois)| {
            let count = dois.len();
            dois.truncate(5);
            FailureCluster {
                signature,
                count,
                sample_dois: dois,
            }
        })
        .collect();
    failure_clusters.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.signature.cmp(&b.signature))
    });

    let report = DevRunReport {
        schema_version: 1,
        threads: rustata_threads,
        total_dev,
        passed,
        pass_rate,
        speedup: SpeedupSummary::from_clocks(&pass_clocks),
        speedup_paper_only_subset: SpeedupSummary::paper_only_subset(&pass_clocks),
        failure_clusters,
        outcomes,
    };
    write_file_atomic(
        &tier_b_root.join("dev-report.json"),
        serde_json::to_string_pretty(&report).unwrap().as_bytes(),
    )?;
    Ok(report)
}

/// Tier B Blind Sealed Hold-Out Checkpoint: Evaluates ONLY `Split::HoldOut` deposits blind and
/// passes raw outcomes exclusively through [`HoldOutFirewall::summarize_blind_holdout`] so zero
/// Hold-Out DOIs, scripts, or error logs are ever exposed.
#[allow(clippy::too_many_arguments)]
pub fn eval_blind_holdout_with_cache(
    tier_b_root: &Path,
    cache_dir: &Path,
    cli_path: &Path,
    ssc_plus_dir: Option<&Path>,
    checkpoint_label: &str,
    jobs: usize,
    timeout_secs: u64,
    salt: &str,
) -> Result<BlindHoldOutCheckpoint, String> {
    eval_blind_holdout_with_options(
        tier_b_root,
        cli_path,
        checkpoint_label,
        &CraterRunOptions {
            cache_dir,
            ssc_plus_dir,
            stata_native_plus_dir: None,
            jobs,
            threads: 1,
            timeout_secs,
            salt,
            cohort_version: "v1",
            v1_partition_path: None,
            v2_partition_path: None,
            allow_baseline_drops: false,
        },
    )
}

/// Versioned Blind Sealed Hold-Out evaluation accepting explicit `cache_dir` and
/// `stata_native_plus_dir` (never mounted on `rustata-cli`) and tracking aggregate-only `v1` vs
/// `v2-fresh` vs `v3-fresh` pass rates when cohort provenance is present.
pub fn eval_blind_holdout_with_options(
    tier_b_root: &Path,
    cli_path: &Path,
    checkpoint_label: &str,
    opts: &CraterRunOptions<'_>,
) -> Result<BlindHoldOutCheckpoint, String> {
    super::ssc_stage::ensure_disjoint_plus_dirs(opts.ssc_plus_dir, opts.stata_native_plus_dir)?;
    if opts.threads != 1 {
        return Err(format!(
            "crater blind hold-out evaluation requires threads == 1 (got {})",
            opts.threads
        ));
    }
    let qual_raw = std::fs::read_to_string(tier_b_root.join("qualification.json"))
        .map_err(|e| format!("missing qualification.json (run qualify first): {e}"))?;
    let qual: QualificationReport =
        serde_json::from_str(&qual_raw).map_err(|e| format!("invalid qualification.json: {e}"))?;
    load_and_validate_partition_for_run(tier_b_root, &qual, opts.salt)?;
    let stage_profile = StageProfile::for_cohort(&qual.partition.cohort_version);
    let rustata_threads = opts.threads;

    let lock_path = tier_b_root.join(".holdout-checkpoint.lock");
    let lock_file = std::fs::OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(&lock_path)
        .map_err(|e| format!("failed to open {}: {e}", lock_path.display()))?;
    lock_file
        .lock()
        .map_err(|e| format!("failed to lock {}: {e}", lock_path.display()))?;
    let cp_path = tier_b_root.join("holdout-checkpoint.json");
    let next_eval_count = if cp_path.exists() {
        let prev_raw = std::fs::read_to_string(&cp_path).map_err(|e| {
            format!(
                "failed to read existing holdout checkpoint {} (refusing to reset evaluation_count): {e}",
                cp_path.display()
            )
        })?;
        let prev: BlindHoldOutCheckpoint = serde_json::from_str(&prev_raw).map_err(|e| {
            format!(
                "corrupt existing holdout checkpoint {} (refusing to reset evaluation_count): {e}",
                cp_path.display()
            )
        })?;
        prev.evaluation_count.max(1).saturating_add(1)
    } else {
        1
    };

    let cache_dir = opts.cache_dir.to_path_buf();
    let timeout = Duration::from_secs(opts.timeout_secs);
    let workers = opts.jobs.clamp(1, 16);

    let has_v3_split = super::cohort_version_number(&qual.partition.cohort_version)
        .is_some_and(|v| v >= 3)
        || !qual.partition.v3_fresh_holdout_dois.is_empty();
    let has_cohort_split = has_v3_split
        || !qual.partition.v1_holdout_dois.is_empty()
        || !qual.partition.v2_fresh_holdout_dois.is_empty();
    let v2_fresh_set: Arc<BTreeSet<String>> = Arc::new(
        qual.partition
            .v2_fresh_holdout_dois
            .iter()
            .cloned()
            .collect(),
    );
    let v3_fresh_set: Arc<BTreeSet<String>> = Arc::new(
        qual.partition
            .v3_fresh_holdout_dois
            .iter()
            .cloned()
            .collect(),
    );

    let holdout_work: Vec<QualificationRecord> = qual
        .records
        .iter()
        .filter(|r| {
            r.category == StataQualCategory::Pass
                && qual.partition.split_of(&r.doi) == Some(Split::HoldOut)
        })
        .cloned()
        .collect();

    let queue = Arc::new(Mutex::new(holdout_work));
    let raw_outcomes = Arc::new(Mutex::new(Vec::<HoldOutRawOutcome>::new()));
    let root_owned = tier_b_root.to_path_buf();
    let cli_owned = cli_path.to_path_buf();
    let ssc_owned = opts.ssc_plus_dir.map(Path::to_path_buf);
    let native_owned = opts.stata_native_plus_dir.map(Path::to_path_buf);
    let ssc_digest = Arc::new(hash_ssc_plus_dir(opts.ssc_plus_dir)?);
    let native_digest = Arc::new(hash_ssc_plus_dir(opts.stata_native_plus_dir)?);

    std::thread::scope(|s| {
        for _ in 0..workers {
            let q = Arc::clone(&queue);
            let out = Arc::clone(&raw_outcomes);
            let rdir = root_owned.clone();
            let cli = cli_owned.clone();
            let cdir = cache_dir.clone();
            let ssc = ssc_owned.clone();
            let native = native_owned.clone();
            let digest = Arc::clone(&ssc_digest);
            let ndigest = Arc::clone(&native_digest);
            let v2s = Arc::clone(&v2_fresh_set);
            let v3s = Arc::clone(&v3_fresh_set);
            s.spawn(move || {
                loop {
                    let next = { q.lock().expect("queue").pop() };
                    let Some(rec) = next else { break };
                    let eval = evaluate_single_rustata(
                        &rdir.join(&rec.slug),
                        &rec,
                        &cli,
                        ssc.as_deref(),
                        digest.as_deref(),
                        native.as_deref(),
                        ndigest.as_deref(),
                        &cdir,
                        rustata_threads,
                        timeout,
                        stage_profile,
                    );
                    let norm_doi = super::normalize_doi(&rec.doi);
                    let is_v2_fresh =
                        (!has_v3_split && has_cohort_split).then(|| v2s.contains(&norm_doi));
                    let cohort_bucket = if has_v3_split {
                        if v3s.contains(&norm_doi) {
                            Some("v3_fresh".to_string())
                        } else if v2s.contains(&norm_doi) {
                            Some("v2_fresh".to_string())
                        } else {
                            Some("v1".to_string())
                        }
                    } else {
                        None
                    };
                    out.lock().expect("raw_outcomes").push(HoldOutRawOutcome {
                        pass: eval.pass,
                        rustata_ms: eval.rustata_ms,
                        stata_ms: eval.stata_ms,
                        rustata_paper: eval.rustata_paper,
                        stata_paper: eval.stata_paper,
                        license: rec.license.clone(),
                        is_v2_fresh,
                        cohort_bucket,
                    });
                }
            });
        }
    });

    let raw = Arc::try_unwrap(raw_outcomes).unwrap().into_inner().unwrap();
    let mut summary = HoldOutFirewall::summarize_blind_holdout(checkpoint_label, &raw);
    summary.evaluation_count = next_eval_count;
    write_file_atomic(
        &cp_path,
        serde_json::to_string_pretty(&summary).unwrap().as_bytes(),
    )?;
    drop(lock_file);
    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
fn evaluate_single_rustata(
    dep_dir: &Path,
    rec: &QualificationRecord,
    cli: &Path,
    ssc_plus_dir: Option<&Path>,
    ssc_plus_digest: Option<&str>,
    stata_native_plus_dir: Option<&Path>,
    stata_native_plus_digest: Option<&str>,
    cache_dir: &Path,
    threads: usize,
    timeout: Duration,
    profile: StageProfile,
) -> DevOutcome {
    // A paper Rustata never ran.
    let not_run = |rc: i32, stata_ms: u64, sig: &str| DevOutcome {
        doi: rec.doi.clone(),
        slug: rec.slug.clone(),
        pass: false,
        rustata_rc: rc,
        rustata_ms: 0,
        stata_ms,
        rustata_paper: None,
        stata_paper: None,
        timing_basis: TimingBasis::default(),
        speedup: 0.0,
        failure_signature: Some(sig.to_string()),
        static_missing_gt_traps: 0,
        files_compared: 0,
        deposit_files_compared: 0,
    };
    let Some(ref_key) = &rec.ref_cache_key else {
        return not_run(1, rec.stata_ms, "missing_ref_cache");
    };
    let Ok(ref_raw) = std::fs::read_to_string(cache_dir.join(format!("{ref_key}.json"))) else {
        return not_run(1, rec.stata_ms, "missing_ref_cache_file");
    };
    let Ok(ref_cap) = serde_json::from_str::<CraterRefCapture>(&ref_raw) else {
        return not_run(1, rec.stata_ms, "corrupt_ref_cache");
    };
    if !ref_cap.is_capture_of(rec) {
        return not_run(1, rec.stata_ms, "corrupt_ref_cache");
    }

    let entry_rel = PathBuf::from(&ref_cap.entrypoint);
    let Ok(expected_key) = compute_ref_cache_key_for_profile(
        &rec.doi,
        &rec.slug,
        &entry_rel,
        dep_dir,
        ssc_plus_digest,
        stata_native_plus_digest,
        profile,
    ) else {
        return not_run(1, ref_cap.stata_ms, "input_hash_error");
    };
    if expected_key != *ref_key {
        return not_run(1, ref_cap.stata_ms, "stale_ref_cache_key");
    }

    let Ok(tmp) = tempfile::tempdir() else {
        return not_run(603, ref_cap.stata_ms, "stage_tempdir_error");
    };
    let Ok(rustata_transforms) = prepare_staged_deposit_with_profile(
        dep_dir,
        tmp.path(),
        &entry_rel,
        ssc_plus_dir,
        stata_native_plus_dir,
        profile,
    ) else {
        return not_run(603, ref_cap.stata_ms, "stage_copy_error");
    };
    if rustata_transforms != ref_cap.mechanical_transforms {
        return not_run(1, ref_cap.stata_ms, "transform_drift");
    }
    let staged_entry = tmp.path().join(&entry_rel);
    let mut static_gt_traps = 0usize;
    if let Ok(bytes) = std::fs::read(&staged_entry) {
        let raw = String::from_utf8_lossy(&bytes);
        static_gt_traps = super::census::analyze_script(&ref_cap.entrypoint, &raw)
            .footguns
            .if_gt_missing_trap;
    }

    let before = snapshot_dir_files(tmp.path());
    let before_keys: BTreeSet<String> = before.keys().cloned().collect();
    // STRICT CLEAN-ROOM: `run_rustata_serial` mounts ONLY `ssc_plus_dir`, NEVER `stata_native_plus_dir`.
    let RustataRun {
        rc,
        ms,
        paper: rustata_paper,
        timed_out,
        output,
    } = run_rustata_serial(
        cli,
        tmp.path(),
        &entry_rel,
        ssc_plus_dir,
        threads,
        timeout,
        profile,
    );
    let timing = paper_clocks(ref_cap.stata_ms, ref_cap.stata_paper, ms, rustata_paper).matched();
    let evaluated = DevOutcome {
        rustata_ms: ms,
        rustata_paper,
        stata_paper: ref_cap.stata_paper,
        timing_basis: timing.map_or(TimingBasis::default(), |t| t.basis),
        speedup: timing.and_then(|t| t.speedup()).unwrap_or(0.0),
        static_missing_gt_traps: static_gt_traps,
        ..not_run(rc, ref_cap.stata_ms, "")
    };

    if timed_out || rc != 0 {
        let sig = if timed_out {
            "timeout".to_string()
        } else {
            normalize_failure_signature(rc, &output, None)
        };
        return DevOutcome {
            failure_signature: Some(sig),
            ..evaluated
        };
    }

    let after = snapshot_dir_files(tmp.path());
    let mut newly_written = BTreeMap::new();
    for (k, v) in after {
        let changed = !before_keys.contains(&k) || before.get(&k) != Some(&v);
        if changed {
            newly_written.insert(k, v);
        }
    }

    match diff_output_files_detailed(&newly_written, &ref_cap.output_files) {
        Ok((files_compared, deposit_files_compared)) => DevOutcome {
            pass: true,
            failure_signature: None,
            files_compared,
            deposit_files_compared,
            ..evaluated
        },
        Err(diff_err) => DevOutcome {
            failure_signature: Some(normalize_failure_signature(0, &output, Some(&diff_err))),
            ..evaluated
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn v3_collect_deposit_ado_dirs_prioritizes_primary_over_zip_isolation() {
        let tmp = tempfile::tempdir().unwrap();
        let stage = tmp.path();
        std::fs::create_dir_all(stage.join("Ado")).unwrap();
        std::fs::create_dir_all(stage.join("__zip_a/Ado")).unwrap();
        std::fs::write(stage.join("Ado/mycmd.ado"), b"program define mycmd\nend\n").unwrap();
        std::fs::write(
            stage.join("__zip_a/Ado/mycmd.ado"),
            b"program define mycmd\nend\n",
        )
        .unwrap();

        // Under V3, `__zip_a/Ado` MUST be emitted BEFORE primary `Ado` so `adopath ++` (which
        // prepends each dir) puts primary `Ado` ahead of `__zip_a/Ado`.
        let v3_dirs = collect_deposit_ado_dirs_for_profile(stage, StageProfile::V3);
        let pos_zip = v3_dirs
            .iter()
            .position(|p| p == &stage.join("__zip_a/Ado"))
            .unwrap();
        let pos_prim = v3_dirs
            .iter()
            .position(|p| p == &stage.join("Ado"))
            .unwrap();
        assert!(
            pos_zip < pos_prim,
            "V3 must emit __zip_a/Ado before Ado so adopath ++ gives Ado priority: {v3_dirs:?}"
        );
        let driver_v3 = build_driver_do(
            stage,
            Path::new("master.do"),
            None,
            None,
            Path::new("/clock"),
            false,
            StageProfile::V3,
        );
        let zip_line = driver_v3.find("__zip_a/Ado").unwrap();
        let prim_line = driver_v3.rfind("/Ado\"").unwrap();
        assert!(
            zip_line < prim_line,
            "driver must prepend primary Ado last:\n{driver_v3}"
        );

        // Even with >32 isolated `__zip_*` ado directories, primary `Ado` is NEVER evicted.
        for i in 0..35 {
            let d = stage.join(format!("__zip_many/sub_{i:02}"));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("h.ado"), b"program define h\nend\n").unwrap();
        }
        let capped = collect_deposit_ado_dirs_for_profile(stage, StageProfile::V3);
        assert_eq!(capped.len(), 32);
        assert_eq!(
            capped.last().unwrap(),
            &stage.join("Ado"),
            "primary Ado must stay at the highest-priority end even when >32 zip ado dirs exist"
        );

        // Frozen V2 preserves strict lexicographic ordering.
        let v2_dirs = collect_deposit_ado_dirs_for_profile(stage, StageProfile::V2);
        assert_eq!(v2_dirs.len(), 32);
        assert!(v2_dirs.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn driver_times_only_the_paper_do_line() {
        let tmp = tempfile::tempdir().unwrap();
        let (stage, clock) = (tmp.path().join("stage"), tmp.path().join("clock"));
        std::fs::create_dir_all(stage.join("code")).unwrap();
        for sentinel in [false, true] {
            let driver = build_driver_do(
                &stage,
                Path::new("code/master.do"),
                None,
                None,
                &clock,
                sentinel,
                StageProfile::V3,
            );
            let marker = |file: &str, word: &str| {
                format!(
                    "file open __crater_ck using `\"{}\"', write replace\nfile write __crater_ck \"{word}\" _n\nfile close __crater_ck\n",
                    clock.join(file).display()
                )
            };
            // Nothing but the paper between the markers, and every probe after the done marker.
            let timed = format!(
                "cd \"code\"\n{}do \"master.do\"\ncapture {{\n{}}}\ncapture {{\nconfirm matrix e(b)\n",
                marker(CRATER_START_MARKER, "start"),
                marker(CRATER_DONE_MARKER, "done"),
            );
            assert!(driver.contains(&timed), "{driver}");
            assert!(driver.starts_with("clear all\n"), "Java starts untimed");
            assert_eq!(driver.matches("clear all").count(), 1);
            let index = driver.find("mata mlib index");
            assert_eq!(index.is_some(), sentinel);
            assert!(index.is_none_or(|i| i < driver.find(CRATER_START_MARKER).unwrap()));
        }
    }

    fn passing_record(doi: &str) -> QualificationRecord {
        QualificationRecord {
            doi: doi.into(),
            slug: super::super::doi_slug(doi),
            license: LicenseKind::Cc0,
            entrypoint: Some("master.do".into()),
            category: StataQualCategory::Pass,
            stata_rc: 0,
            stata_ms: 1_500,
            output_files: 1,
            ref_cache_key: None,
            mechanical_transforms: Vec::new(),
            missing_command_hint: None,
        }
    }

    #[test]
    fn retimed_capture_stays_tied_to_its_qualification_record() {
        let rec = passing_record("10.9999/a.1");
        let matches = |stata_rc: i32, stata_ms: u64, qualified_stata_ms: Option<u64>| {
            CraterRefCapture {
                doi: rec.doi.clone(),
                entrypoint: "master.do".into(),
                stata_rc,
                stata_ms,
                stata_paper: None,
                qualified_stata_ms,
                output_files: BTreeMap::new(),
                mechanical_transforms: Vec::new(),
            }
            .is_capture_of(&rec)
        };
        assert!(matches(0, 1_500, None));
        assert!(matches(0, 900, Some(1_500)));
        assert!(!matches(0, 900, None), "a time from an unknown run");
        assert!(!matches(0, 900, Some(901)), "a re-timing of another record");
        assert!(!matches(601, 900, Some(1_500)));
    }

    #[test]
    fn dev_work_is_exactly_the_locked_dev_split() {
        let dois: Vec<String> = (0..40).map(|i| format!("10.9999/w.{i}")).collect();
        let salt = "test-synthetic-split-salt-v0";
        let locked = LockedPartition::build(&dois, salt);
        let mut qual = QualificationReport {
            schema_version: 1,
            total_sampled: 40,
            qualified_count: 40,
            taxonomy_counts: BTreeMap::new(),
            licenses: BTreeMap::new(),
            partition: locked.clone(),
            records: dois.iter().map(|d| passing_record(d)).collect(),
        };
        let work = select_dev_work(&qual).unwrap();
        assert_eq!(work.len(), locked.dev_dois.len());
        assert!(
            work.iter()
                .all(|r| assign_split(&r.doi, salt) == Split::Dev)
        );

        // A Hold-Out DOI listed as Dev, a Dev DOI without a record, and one with two records.
        qual.partition.dev_dois.push(locked.holdout_dois[0].clone());
        qual.partition.dev_dois.sort();
        let err = select_dev_work(&qual).unwrap_err();
        assert!(err.contains("FIREWALL VIOLATION") && !err.contains("10.9999"));
        qual.partition = locked;
        qual.records.retain(|r| r.doi != work[0].doi);
        assert!(select_dev_work(&qual).is_err());
        qual.records.extend([work[0].clone(), work[0].clone()]);
        assert!(select_dev_work(&qual).is_err());
    }

    #[test]
    fn paper_time_of_a_run_needs_its_start_marker() {
        let tmp = tempfile::tempdir().unwrap();
        let wall = Duration::from_secs(60);
        let read = || read_paper_time(tmp.path(), SystemTime::now(), wall);
        assert_eq!(read(), None);
        std::fs::write(tmp.path().join(CRATER_DONE_MARKER), "done\n").unwrap();
        assert_eq!(read(), None, "a done marker alone times nothing");
        std::fs::remove_file(tmp.path().join(CRATER_DONE_MARKER)).unwrap();
        std::fs::write(tmp.path().join(CRATER_START_MARKER), "start\n").unwrap();
        std::thread::sleep(Duration::from_millis(20));
        let early = read().unwrap();
        assert_eq!(early.end, crate::report::PaperEnd::ProcessExit);
        assert!(early.ms >= 15.0, "{early:?}");
        std::fs::write(tmp.path().join(CRATER_DONE_MARKER), "done\n").unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let done = read().unwrap();
        assert_eq!(done.end, crate::report::PaperEnd::DoneMarker);
    }

    #[cfg(unix)]
    #[test]
    fn run_with_timeout_reports_posix_signal_exit_code_128_plus_sig() {
        let mut cmd = Command::new("sh");
        // Not SIGABRT: its core dump waits in a queue that all processes of the host share.
        cmd.args(["-c", "kill -TERM $$"]);
        let (proc_rc, timed_out, _) = run_with_timeout(cmd, Duration::from_secs(30));
        assert!(!timed_out);
        assert_eq!(proc_rc, 143, "SIGTERM (15) must surface as 128 + 15 = 143");
    }

    #[test]
    fn exact_spelling_components_scopes_to_base_and_handles_parent_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let stage = tmp.path().join("Alice/stage");
        let code = stage.join("code");
        std::fs::create_dir_all(stage.join("data/sub")).unwrap();
        std::fs::create_dir_all(&code).unwrap();
        std::fs::write(stage.join("data/panel.dta"), b"x").unwrap();
        std::fs::write(stage.join("data/\u{00e6}.dta"), b"x").unwrap();

        // Exact paths below `stage`, including `..` and `.`, match verbatim.
        assert!(exact_spelling_components(&stage, Path::new("data")));
        assert!(exact_spelling_components(&stage, Path::new("data/sub/..")));
        assert!(exact_spelling_components(
            &stage,
            Path::new("data/sub/../panel.dta")
        ));
        assert!(exact_spelling_components(
            &code,
            Path::new("../data/panel.dta")
        ));
        assert!(exact_spelling_components(
            &stage,
            Path::new("data/\u{00e6}.dta")
        ));
        assert!(exact_spelling_components(
            &stage,
            &stage.join("data/sub/../panel.dta")
        ));

        // Wrong-cased components (with or without `..`, ASCII or non-ASCII) fail.
        assert!(!exact_spelling_components(&stage, Path::new("Data")));
        assert!(!exact_spelling_components(&stage, Path::new("Data/sub/..")));
        assert!(!exact_spelling_components(
            &stage,
            Path::new("Data/sub/../panel.dta")
        ));
        assert!(!exact_spelling_components(
            &stage,
            Path::new("data/Sub/../panel.dta")
        ));
        assert!(!exact_spelling_components(
            &stage,
            Path::new("data/sub/../PANEL.dta")
        ));
        assert!(!exact_spelling_components(
            &code,
            Path::new("../Data/panel.dta")
        ));
        assert!(!exact_spelling_components(
            &stage,
            Path::new("data/\u{00c6}.dta")
        ));
        assert!(!exact_spelling_components(
            &stage,
            Path::new("data/panel.dta/../panel.dta")
        ));

        // Ancestors above `stage` (e.g. a symlinked or case-variant parent) are not checked.
        #[cfg(unix)]
        {
            let link = tmp.path().join("alias_root");
            std::os::unix::fs::symlink(tmp.path().join("Alice"), &link).unwrap();
            let sym_stage = link.join("stage");
            assert!(exact_spelling_components(
                &sym_stage,
                Path::new("data/sub/../panel.dta")
            ));
            assert!(!exact_spelling_components(
                &sym_stage,
                Path::new("Data/sub/../panel.dta")
            ));
        }
        let alias_stage = tmp.path().join("alice/stage");
        if alias_stage.is_dir() {
            assert!(exact_spelling_under(&alias_stage, Path::new("data")));
            assert!(is_exact_dir_under(&alias_stage, Path::new("data")));
            assert!(resolve_known_cd_dir(&alias_stage, &alias_stage, "data").is_some());
            assert!(
                path_exists_in_dir("panel.dta", &alias_stage.join("data"), Some(".dta")).is_some()
            );
        }

        // Wrong-cased `..` paths are rejected so Crater repairs them on both Linux and macOS.
        assert!(!is_exact_dir_under(&stage, Path::new("Data/sub/..")));
        assert!(path_exists_in_dir("Data/sub/../panel.dta", &stage, Some(".dta")).is_none());
        assert!(path_exists_in_dir("data/sub/../panel.dta", &stage, Some(".dta")).is_some());
    }
}
