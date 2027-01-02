//! Harness self-tests.
//!
//! Offline parts always run (`cargo test`). Parts that need local Stata, or a clean-target CLI
//! build, run only under `RUSTATA_STATA_MODE=live`. In live mode every item below is proven
//! against both engines:
//!
//! 1. Excel / `word()` reachability through the W2 seams.
//! 2. Clean-room positive and negative cases (pinned `.ado`, project-local `adopath`).
//! 3. bwrap confinement of both engines (in-stage write OK; outside write -> r(603)).
//! 4. CLI provisioning (clean + stale target) and timeout kill/reap before stage cleanup.
//! 5. Multi-checkpoint EOF contract plus legacy single-marker behavior.
//! 6. Decoded `.xlsx` / `.dta` (and table) comparators.
//! 7. Pre-push guard (every pushed commit, case-insensitive
//!    suffixes, JSON-embedded payloads, no bypass), private HOME / masked host `~/ado`, network
//!    and PID namespaces, detached-descendant failure, symlink-safe capture and ado loading,
//!    nested-script admission, dynamic `stata()` / `_stata()`, legacy multi-checkpoint
//!    rejection, optional vs. absent presence, xlsx cell kinds + 1904 dates, verbatim CSV text and
//!    exact big integers, per-output tolerances, `<STAGE>` normalization, collision-free
//!    tempnames and marksample/markout over TS operators inside interactions.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rust_xlsxwriter::{DocProperties, ExcelDateTime, Workbook};
use rustata_kernel::StataSession;
use rustata_stata_test::{
    BWRAP_NAMESPACE_ARGS, CapturedObservation, CapturedRun, ConfinedCommand, DiffCase,
    DifferentialEngine, DifferentialError, ExecutionMode, GoldenStore, LocalStataEngine,
    NumericCell, OutputDecoder, RustataEngine, STAGE_PATH_PLACEHOLDER, Sandbox, ScalarValue, Stage,
    StripedMatrix, VerifiedInputSnapshot, assert_parity, assert_run_parity, bwrap_args,
    capture_ack_filename, capture_request_filename, capture_stage_outputs, compare_csv_bytes,
    compare_dta_bytes, compare_observations, compare_runs, compare_text_table_bytes,
    compare_xlsx_bytes, host_stata_masks, normalize_stage_paths, probe_bwrap, probe_bwrap_binary,
    provision_cli_binary, run_confined, scalar_key, sha256_hex, stata_masks_for_homes,
    validate_case, validate_do_script,
};

fn live() -> bool {
    ExecutionMode::from_env().expect("valid RUSTATA_STATA_MODE") == ExecutionMode::Live
}

/// The live Stata engine in live mode (fails closed if Stata is missing), else `None`.
fn stata() -> Option<LocalStataEngine> {
    live().then(|| LocalStataEngine::from_env().expect("live mode requires local Stata"))
}

/// Rustata first, then Stata (live mode only).
fn engines() -> Vec<Box<dyn DifferentialEngine>> {
    let mut engines: Vec<Box<dyn DifferentialEngine>> = vec![Box::new(RustataEngine::new())];
    if let Some(stata) = stata() {
        engines.push(Box::new(stata));
    }
    engines
}

fn unique(tag: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    format!("{tag}{}x{nanos:08x}", std::process::id())
}

fn is_clean_room_violation(err: &DifferentialError) -> bool {
    matches!(err, DifferentialError::CleanRoomViolation { .. })
}

// ---------------------------------------------------------------------------------------------
// 1. Excel and word() reachability
// ---------------------------------------------------------------------------------------------

const EXCEL_IMPORT_SCRIPT: &str = "import excel using \"book.xlsx\", firstrow clear\n";
const EXCEL_EXPORT_SCRIPT: &str = "clear\nset obs 2\ngenerate x = _n\nexport excel using \"out.xlsx\", firstrow(variables) replace\n";
const WORD_SCRIPT: &str =
    "clear\nset obs 1\ngenerate str9 s = \"alpha beta\"\ngenerate str9 w = word(s, 2)\n";

#[test]
fn w2_excel_and_word_reach_w2_seams_in_process_and_through_cli() {
    // The seams are implemented: every script now runs to completion and
    // leaves the seam-specific effect behind (imported columns, written workbook, word() value).
    let book = xlsx_book(Some(1.5), (2024, 1, 1));
    let cases = [
        (
            "w2_reach_import_excel",
            EXCEL_IMPORT_SCRIPT,
            "assert _N == 3 & x[1] == 1.5\n",
        ),
        ("w2_reach_export_excel", EXCEL_EXPORT_SCRIPT, ""),
        ("w2_reach_word", WORD_SCRIPT, "assert w == \"bet\"\n"),
    ];
    for (case_id, script, check) in cases {
        // In-process kernel: the dispatcher reaches the dedicated W2 seam.
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("book.xlsx"), &book).unwrap();
        let mut session = StataSession::new(dir.path());
        session
            .run_script(&format!("{script}{check}"))
            .unwrap_or_else(|err| panic!("{case_id}: {err}"));
        if case_id == "w2_reach_export_excel" {
            assert!(dir.path().join("out.xlsx").is_file(), "{case_id}");
        }

        // Through the confined `rustata-cli __diff-capture` subprocess, and (live) in Stata.
        let case = DiffCase::workflow(case_id, format!("{script}{check}"))
            .with_input_file("book.xlsx", book.clone());
        let run = RustataEngine::new().execute_run(&case).unwrap();
        assert!(run.eof_completed && run.eof_rc == 0, "{case_id}: {run:?}");
        if let Some(stata) = stata() {
            let run = stata.execute_run(&case).unwrap();
            assert!(
                run.eof_completed && run.eof_rc == 0,
                "Stata {case_id}: {run:?}"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// 2. Clean-room positive / negative cases
// ---------------------------------------------------------------------------------------------

const W2TOOL_ADO: &[u8] =
    b"program define w2tool, rclass\n    version 16\n    return scalar out = 42\nend\n";
const W2TOOL_PROVENANCE: &str = "authored in-repo for the AIE-61 harness self-test";

fn pinned_ado_case(case_id: &str) -> DiffCase {
    DiffCase::new(case_id, "adopath + \"ado\"\nw2tool\n* @OBSERVE\n")
        .with_input_file("ado/w2tool.ado", W2TOOL_ADO.to_vec())
        .with_pinned_source("ado/w2tool.ado", sha256_hex(W2TOOL_ADO), W2TOOL_PROVENANCE)
        .require_scalars([scalar_key::r("out")])
}

#[test]
fn w2_clean_room_admits_pinned_sources_and_project_local_adopath() {
    validate_case(&pinned_ado_case("w2_cr_pinned")).expect("pinned project-local ado is allowed");

    let mata = b"mata:\nreal scalar w2_twice(real scalar x) return(2 * x)\nend\n".to_vec();
    let mata_case = DiffCase::new("w2_cr_mata", "do \"w2.mata\"\n* @OBSERVE\n")
        .with_input_file("w2.mata", mata.clone())
        .with_pinned_source("w2.mata", sha256_hex(&mata), W2TOOL_PROVENANCE);
    validate_case(&mata_case).expect("pinned .mata is allowed");

    for script in [
        "adopath + ado\n",
        "adopath ++ \"ado/sub\"\n",
        "adopath + \"`c(pwd)'/ado\"\n",
        "quietly adopath + ./ado\n",
        "capture noisily adopath ++ ado/\n",
        "label variable q1 \"Which teacher taught math?\"\n",
        "display `\"Note: which findfile shell inside prose\"'\n",
    ] {
        validate_do_script(script).unwrap_or_else(|err| panic!("{script:?} rejected: {err}"));
    }

    // Explicitly hash-pinned third-party community `.ado` allowance permits `capture which`,
    // non-StataCorp `findfile`, and captured Windows-only `winexec`/`!start` while keeping core
    // blocks absolute.
    let comm_ado = b"program define comm_tool\n    qui cap which ranktest\n    cap quietly findfile comm_tool.pref\n    cap winexec cmd /c start .\n    cap !start cmd /c start .\nend\n";
    let comm_case = DiffCase::new(
        "w2_cr_community_ado",
        "adopath + \"ado\"\ncomm_tool\n* @OBSERVE\n",
    )
    .with_input_file("ado/comm_tool.ado", comm_ado.to_vec())
    .with_input_file("ado/comm_tool.pref", b"pref\n".to_vec())
    .with_pinned_community_ado("ado/comm_tool.ado", sha256_hex(comm_ado), "SSC pinned test");
    validate_case(&comm_case).expect("hash-pinned community .ado allowance should pass");

    // Live: Stata executes the pinned project-local `.ado` from the confined stage.
    if let Some(stata) = stata() {
        let obs = stata
            .execute(&pinned_ado_case("w2_cr_pinned_live"))
            .unwrap();
        assert_eq!(
            obs.scalars.get(&scalar_key::r("out")),
            Some(&ScalarValue::Float(42.0))
        );
    }
}

#[test]
fn w2_clean_room_hard_rejects_unpinned_mismatched_nested_and_forbidden_inputs() {
    // Unpinned `.ado` stays rejected (legacy core_self_tests behavior).
    let unpinned = DiffCase::new("w2_cr_unpinned", "w2tool\n* @OBSERVE\n")
        .with_input_file("ado/w2tool.ado", W2TOOL_ADO.to_vec());
    let err = validate_case(&unpinned).unwrap_err();
    assert!(
        is_clean_room_violation(&err) && err.to_string().contains("unless pinned"),
        "{err}"
    );

    // Hash mismatch.
    let mismatched = DiffCase::new("w2_cr_hash", "w2tool\n* @OBSERVE\n")
        .with_input_file("ado/w2tool.ado", W2TOOL_ADO.to_vec())
        .with_pinned_source(
            "ado/w2tool.ado",
            sha256_hex(b"other bytes"),
            W2TOOL_PROVENANCE,
        );
    let err = validate_case(&mismatched).unwrap_err();
    assert!(
        is_clean_room_violation(&err) && err.to_string().contains("hash mismatch"),
        "{err}"
    );

    // Nested violations inside correctly pinned sources.
    for (path, body) in [
        (
            "ado/w2nest.ado",
            &b"program define w2nest\n    which regress\nend\n"[..],
        ),
        (
            "ado/w2shell.ado",
            &b"program define w2shell\n    shell ls\nend\n"[..],
        ),
        ("w2.mata", &b"mata:\nstata(\"set trace on\")\nend\n"[..]),
    ] {
        let case = DiffCase::new("w2_cr_nested", "display 1\n* @OBSERVE\n")
            .with_input_file(path, body.to_vec())
            .with_pinned_source(path, sha256_hex(body), W2TOOL_PROVENANCE);
        let err = validate_case(&case).unwrap_err();
        assert!(
            is_clean_room_violation(&err) && err.to_string().contains("in input file"),
            "{path}: {err}"
        );
    }

    // Compiled artifacts can never be scanned.
    for path in ["lib/lw2.mlib", "w2.mo", "w2.plugin", "w2.so"] {
        let case = DiffCase::new("w2_cr_binary", "display 1\n* @OBSERVE\n")
            .with_input_file(path, vec![0, 1, 2, 3]);
        assert!(
            is_clean_room_violation(&validate_case(&case).unwrap_err()),
            "{path}"
        );
    }

    // Forbidden commands / queries / paths, including non-project-local adopath forms.
    for bad in [
        "viewsource regress.ado",
        "which regress",
        "findfile regress.ado",
        "set trace on",
        "!ls",
        "quietly: !echo hi",
        "shell ls",
        "winexec notepad",
        "sysdir set PLUS \"ado\"",
        "sysdir set BASE \"x\"",
        "sysdir set STATA \"x\"",
        "display \"/usr/local/stata19/ado\"",
        "display c(sysdir_base)",
        "display c(sysdir_stata)",
        "adopath",
        "adopath - ado",
        "adopath + /usr/local/stata19/ado/base",
        "adopath + /tmp/ado",
        "adopath + ~/ado",
        "adopath + ../ado",
        "adopath + PLUS",
        "adopath ++ \"$HOME/ado\"",
        "adopath + \"`c(sysdir_plus)'\"",
        "adopath + \"`mydir'\"",
        "mata: stata(\"which regress\")",
        "mata: stata(`\"findfile regress.ado\"')",
    ] {
        let script = format!("{bad}\n* @OBSERVE\n");
        let err = validate_do_script(&script).expect_err(bad);
        assert!(is_clean_room_violation(&err), "{bad}: {err}");
    }

    // Community `.ado` opt-in still hard-rejects bare `which`, bare `winexec`, `shell`, `!`,
    // `viewsource`, `set trace`, `sysdir`, `/usr/local/stata`, and non-.ado targets.
    for (path, body) in [
        (
            "ado/bad_which.ado",
            &b"program define bad_which\n    which regress\nend\n"[..],
        ),
        (
            "ado/bad_winexec.ado",
            &b"program define bad_winexec\n    winexec calc\nend\n"[..],
        ),
        (
            "ado/bad_shell.ado",
            &b"program define bad_shell\n    cap shell ls\nend\n"[..],
        ),
        (
            "ado/bad_bang.ado",
            &b"program define bad_bang\n    cap !ls\nend\n"[..],
        ),
        (
            "ado/bad_uncap_start.ado",
            &b"program define bad_uncap_start\n    !start cmd /c start .\nend\n"[..],
        ),
        (
            "ado/bad_trace.ado",
            &b"program define bad_trace\n    set trace on\nend\n"[..],
        ),
        (
            "ado/bad_path.ado",
            &b"program define bad_path\n    findfile \"/usr/local/stata19/regress.ado\"\nend\n"[..],
        ),
        ("bad.mata", &b"mata:\nreal scalar f() return(1)\nend\n"[..]),
    ] {
        let case = DiffCase::new("w2_cr_comm_reject", "display 1\n* @OBSERVE\n")
            .with_input_file(path, body.to_vec())
            .with_pinned_community_ado(path, sha256_hex(body), "SSC negative test");
        let err = validate_case(&case).unwrap_err();
        assert!(is_clean_room_violation(&err), "{path}: {err}");
    }
}

// ---------------------------------------------------------------------------------------------
// 3. bwrap confinement (both engines)
// ---------------------------------------------------------------------------------------------

#[test]
fn w2_bwrap_confines_both_engines_to_the_stage() {
    if let Err(reason) = probe_bwrap() {
        assert!(!live(), "live mode requires bubblewrap: {reason}");
        eprintln!("skipping bwrap confinement self-test (offline, no bubblewrap): {reason}");
        return;
    }

    // Dynamically constructed sentinel that is writable on the host but outside every stage.
    let outside = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(unique("w2-sentinel-"));
    fs::create_dir_all(&outside).unwrap();
    let sentinel = outside.join("sentinel.dta");
    fs::write(&sentinel, b"SENTINEL-UNTOUCHED").unwrap();
    fs::write(outside.join("host-write-probe.txt"), b"host can write here").unwrap();

    // A fresh outside path (`file could not be opened`, r(603)); overwriting an existing
    // read-only file is a different Stata error (r(608)).
    let outside_target = outside.join("escaped-write.dta");
    let script = format!(
        "clear\nset obs 3\ngenerate x = _n\nsave \"inside.dta\", replace\n* @OBSERVE\nsave \"{}\", replace\n",
        outside_target.display()
    );
    let case = DiffCase::workflow("w2_bwrap_two_part", script)
        .require_eof_completion(false)
        .expected_eof_rc(603)
        .capture_output_files(["inside.dta"])
        .with_output_decoder("inside.dta", OutputDecoder::Dta);

    let mut runs: Vec<(String, CapturedRun)> = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let confinement = run.confinement.clone().expect("confinement evidence");
        assert_eq!(confinement.sandbox, "bwrap", "{name}");
        assert!(
            !confinement.stage_dir.exists(),
            "{name}: stage must be cleaned up"
        );

        // Part 1: in-stage write succeeds.
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed, "{name}: {ckpt:?}");
        assert_eq!(ckpt.observed_rc, 0, "{name}");
        assert!(ckpt.output_files.contains_key("inside.dta"), "{name}");

        // Part 2: outside write fails with r(603) + a diagnostic; sentinel untouched.
        assert!(!run.eof_completed, "{name}");
        assert_eq!(run.eof_rc, 603, "{name}: {:?}", run.eof_diagnostic);
        let diagnostic = run.eof_diagnostic.clone().unwrap_or_default();
        assert!(!diagnostic.trim().is_empty(), "{name}: missing diagnostic");
        assert!(
            !diagnostic.to_ascii_lowercase().contains("state root")
                && !diagnostic.contains("RUSTATA_STATE_ROOT")
                && !diagnostic.contains("transcript"),
            "{name}: must not be a state-root error: {diagnostic}"
        );
        assert_eq!(
            fs::read(&sentinel).unwrap(),
            b"SENTINEL-UNTOUCHED",
            "{name}"
        );
        assert!(
            !outside_target.exists(),
            "{name}: escaped write must not land outside the stage"
        );

        if name == RustataEngine::new().name() {
            let state_root = confinement.state_root.expect("Rustata state root");
            assert!(
                state_root.starts_with(&confinement.stage_dir),
                "{state_root:?}"
            );
            let transcript = confinement
                .transcript_path
                .expect("Rustata transcript written");
            assert!(
                transcript.starts_with(&confinement.stage_dir),
                "{transcript:?}"
            );
        }
        runs.push((name, run));
    }
    if let [(_, rustata), (_, stata)] = runs.as_slice() {
        assert_run_parity(&case, stata, rustata).expect("confined engines agree");
    }
    let _ = fs::remove_dir_all(&outside);
}

#[test]
fn w2_missing_bwrap_fails_closed_when_confinement_is_required() {
    let missing = Path::new("/nonexistent/rustata-w2/bwrap");
    let probe = probe_bwrap_binary(missing).map(|()| missing.to_path_buf());
    assert!(probe.is_err());
    let err = Sandbox::from_probe(probe.clone(), "local-stata", true)
        .expect_err("required confinement must fail closed");
    assert!(
        err.to_string()
            .contains("bubblewrap confinement is required"),
        "{err}"
    );
    assert_eq!(
        Sandbox::from_probe(probe, "rustata-kernel", false).unwrap(),
        Sandbox::Unconfined,
        "offline golden-only runs may fall back to an unconfined stage"
    );
}

// ---------------------------------------------------------------------------------------------
// 4. Provisioning and timeout kill/reap
// ---------------------------------------------------------------------------------------------

fn smoke_case() -> DiffCase {
    DiffCase::new("w2_provision_smoke", "scalar w2 = 7\n* @OBSERVE\n")
        .require_scalars([scalar_key::scalar("w2")])
}

fn assert_cli_works(exe: &Path) {
    let obs = RustataEngine::with_cli_binary(exe)
        .execute(&smoke_case())
        .unwrap_or_else(|err| panic!("{}: {err}", exe.display()));
    assert_eq!(
        obs.scalars.get(&scalar_key::scalar("w2")),
        Some(&ScalarValue::Float(7.0))
    );
}

#[test]
fn w2_cli_provisioning_builds_clean_target_and_rebuilds_stale_binary() {
    if !live() {
        eprintln!(
            "skipping clean-target provisioning self-test (builds rustata-cli from scratch; run with RUSTATA_STATA_MODE=live)"
        );
        return;
    }
    let target = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("w2-provision-selftest");
    let _ = fs::remove_dir_all(&target);

    // Clean target: nothing exists, provisioning builds a working binary.
    let exe = provision_cli_binary(Some(&target)).expect("clean-target provisioning");
    assert!(exe.starts_with(&target), "{}", exe.display());
    assert_cli_works(&exe);

    // Stale binary: replace every rustata-cli artifact with an old, broken one.
    let bogus = b"#!/bin/sh\necho stale-rustata-cli >&2\nexit 97\n";
    let deps_dir = exe.parent().unwrap().join("deps");
    let mut stale = vec![exe.clone()];
    for entry in fs::read_dir(&deps_dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with("rustata_cli-") && path.extension().is_none() {
            stale.push(path);
        }
    }
    for path in &stale {
        let _ = fs::remove_file(path);
        fs::write(path, bogus).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
        fs::File::options()
            .write(true)
            .open(path)
            .unwrap()
            .set_modified(UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();
    }
    let err = RustataEngine::with_cli_binary(&exe)
        .execute(&smoke_case())
        .expect_err("stale binary must not produce observations");
    assert!(err.to_string().contains("stale-rustata-cli"), "{err}");

    let rebuilt = provision_cli_binary(Some(&target)).expect("stale-binary provisioning");
    assert_eq!(rebuilt, exe);
    assert_ne!(
        fs::read(&rebuilt).unwrap(),
        bogus,
        "stale binary must be rebuilt"
    );
    assert_cli_works(&rebuilt);
    let _ = fs::remove_dir_all(&target);
}

/// PIDs whose command line mentions `needle`.
fn processes_mentioning(needle: &str) -> Vec<String> {
    if cfg!(target_os = "macos") {
        let output = Command::new("/bin/ps")
            .args(["-axww", "-o", "command="])
            .output()
            .unwrap();
        assert!(output.status.success());
        return String::from_utf8_lossy(&output.stdout)
            .lines()
            .filter(|line| line.contains(needle))
            .map(str::to_owned)
            .collect();
    }
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir("/proc") else {
        return found;
    };
    for entry in entries.flatten() {
        let pid = entry.file_name().to_string_lossy().into_owned();
        if !pid.bytes().all(|b| b.is_ascii_digit()) {
            continue;
        }
        if let Ok(cmdline) = fs::read(entry.path().join("cmdline"))
            && String::from_utf8_lossy(&cmdline).contains(needle)
        {
            found.push(pid);
        }
    }
    found
}

#[test]
fn w2_timeout_kills_and_reaps_blocking_child_before_stage_cleanup() {
    let nonce = unique("w2blk");
    let dir = tempfile::tempdir().unwrap();
    let fake_cli = dir.path().join(format!("fake-cli-{nonce}"));
    fs::write(
        &fake_cli,
        format!(
            "#!/bin/bash\n( exec -a blocker-{nonce} sleep 300 ) &\nexec -a fakecli-{nonce} sleep 301\n"
        ),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&fake_cli, fs::Permissions::from_mode(0o755)).unwrap();
    }

    let case =
        DiffCase::new("w2_timeout_blocking_child", "display 1\n* @OBSERVE\n").timeout_secs(2);
    let started = Instant::now();
    let err = RustataEngine::with_cli_binary(&fake_cli)
        .execute_run(&case)
        .expect_err("blocking child must time out");
    let message = err.to_string();
    assert!(message.contains("timed out after 2s"), "{message}");
    assert!(message.contains("reaped before stage cleanup"), "{message}");
    assert!(started.elapsed() < Duration::from_secs(30), "{message}");

    let stage = message
        .rsplit("; stage ")
        .next()
        .and_then(|rest| rest.strip_suffix(')'))
        .expect("stage path in timeout diagnostic");
    assert!(
        !Path::new(stage).exists(),
        "stage {stage} must be removed after reaping"
    );
    let survivors = processes_mentioning(&nonce);
    assert!(
        survivors.is_empty(),
        "surviving blocked processes: {survivors:?}"
    );
}

// ---------------------------------------------------------------------------------------------
// 5. Multi-checkpoint EOF contract + legacy single-marker behavior
// ---------------------------------------------------------------------------------------------

#[test]
fn w2_two_passing_checkpoints_then_uncaught_error_fail_eof_completion() {
    let case = DiffCase::workflow(
        "w2_eof_abort_after_two_checkpoints",
        "scalar a = 1\nscalar b = 0\n* @OBSERVE\nscalar b = 2\n* @OBSERVE\nw2_not_a_command\nscalar never = 1\n",
    )
    .require_scalars([scalar_key::scalar("a"), scalar_key::scalar("b")]);

    let mut runs = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(run.checkpoints.len(), 2, "{name}");
        for ckpt in &run.checkpoints {
            assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        }
        assert_eq!(
            run.checkpoints[0].scalars.get(&scalar_key::scalar("a")),
            Some(&ScalarValue::Float(1.0)),
            "{name}"
        );
        // Each checkpoint is an independent snapshot (b changes between them).
        assert_eq!(
            run.checkpoints[0].scalars.get(&scalar_key::scalar("b")),
            Some(&ScalarValue::Float(0.0)),
            "{name}"
        );
        assert_eq!(
            run.checkpoints[1].scalars.get(&scalar_key::scalar("b")),
            Some(&ScalarValue::Float(2.0)),
            "{name}"
        );
        assert!(!run.eof_completed, "{name}");
        assert_eq!(run.eof_rc, 199, "{name}");
        assert!(run.eof_diagnostic.is_some(), "{name}");

        let report = compare_runs(&case, &run, &run).expect_err("EOF failure must fail parity");
        let paths: Vec<&str> = report.mismatches.iter().map(|m| m.path.as_str()).collect();
        assert!(
            paths.contains(&"reference.eof_completed"),
            "{name}: {paths:?}"
        );
        assert!(
            paths.contains(&"candidate.eof_completed"),
            "{name}: {paths:?}"
        );
        assert!(paths.contains(&"candidate.eof_rc"), "{name}: {paths:?}");
        assert!(
            !paths.iter().any(|p| p.starts_with("checkpoints[")),
            "{name}: {paths:?}"
        );
        runs.push(run);
    }
    if let [rustata, stata] = runs.as_slice() {
        let report = compare_runs(&case, stata, rustata).expect_err("EOF failure must fail");
        assert!(
            report
                .mismatches
                .iter()
                .all(|m| m.path.ends_with("eof_completed") || m.path.ends_with("eof_rc")),
            "engines must agree on every checkpoint: {report}"
        );
    }
}

#[test]
fn w2_legacy_single_marker_capture_199_still_passes_and_ignores_suffix() {
    let case = DiffCase::new(
        "w2_legacy_capture_199",
        "capture unknown_smoke_cmd\n* @OBSERVE\nthis suffix line is ignored in legacy mode\n",
    )
    .expected_rc(199);
    let rustata = RustataEngine::new().execute(&case).unwrap();
    assert_eq!(rustata.observed_rc, 199);
    assert!(rustata.completed);
    assert_parity(&case, &CapturedObservation::empty_completed(199), &rustata).unwrap();

    let run = RustataEngine::new().execute_run(&case).unwrap();
    assert!(run.eof_completed && run.eof_rc == 0, "{run:?}");

    if let Some(stata) = stata() {
        let reference = stata.execute(&case).unwrap();
        assert_parity(&case, &reference, &rustata).unwrap();
    }
}

#[test]
fn w2_captured_199_checkpoint_then_clean_suffix_completes_eof() {
    let case = DiffCase::workflow(
        "w2_captured_199_clean_suffix",
        "capture w2_unknown_cmd\n* @OBSERVE\nscalar saved_rc = _rc\n* @OBSERVE\ndisplay \"suffix ok\"\nscalar after = 5\n",
    )
    .checkpoint_expected_rcs([199, 0])
    .require_scalars([scalar_key::scalar("saved_rc")]);

    let mut runs = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(run.checkpoints[0].observed_rc, 199, "{name}");
        // `_rc` is restored after the checkpoint export, so the next segment sees 199.
        assert_eq!(
            run.checkpoints[1]
                .scalars
                .get(&scalar_key::scalar("saved_rc")),
            Some(&ScalarValue::Float(199.0)),
            "{name}"
        );
        assert!(run.eof_completed, "{name}: {:?}", run.eof_diagnostic);
        assert_eq!(run.eof_rc, 0, "{name}");
        compare_runs(&case, &run, &run).unwrap_or_else(|report| panic!("{name}: {report}"));
        runs.push(run);
    }
    if let [rustata, stata] = runs.as_slice() {
        assert_run_parity(&case, stata, rustata).unwrap();
    }
}

#[test]
fn w2_multi_checkpoint_restores_semicolon_delimit_between_segments() {
    let case = DiffCase::workflow(
        "w2_delimit_carry",
        "scalar d2 = 0\nscalar d3 = 0\n#delimit ;\nscalar d1 = 1 ;\n* @OBSERVE\nscalar d2 = 2 ;\n#delimit cr\nscalar d3 = 3\n* @OBSERVE\n",
    )
    .require_scalars([scalar_key::scalar("d2"), scalar_key::scalar("d3")]);
    let mut runs = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert!(run.eof_completed, "{name}: {:?}", run.eof_diagnostic);
        assert_eq!(
            run.checkpoints[1].scalars.get(&scalar_key::scalar("d3")),
            Some(&ScalarValue::Float(3.0)),
            "{name}"
        );
        runs.push(run);
    }
    if let [rustata, stata] = runs.as_slice() {
        assert_run_parity(&case, stata, rustata).unwrap();
    }
}

// ---------------------------------------------------------------------------------------------
// 6. Decoded comparators
// ---------------------------------------------------------------------------------------------

fn xlsx_book(cell: Option<f64>, created: (u16, u8, u8)) -> Vec<u8> {
    let mut workbook = Workbook::new();
    let stamp = ExcelDateTime::from_ymd(created.0, created.1, created.2).unwrap();
    workbook.set_properties(&DocProperties::new().set_creation_datetime(&stamp));
    let sheet = workbook.add_worksheet();
    sheet.set_name("data").unwrap();
    sheet.write_string(0, 0, "id").unwrap();
    sheet.write_string(0, 1, "x").unwrap();
    sheet.write_number(1, 0, 1.0).unwrap();
    if let Some(value) = cell {
        sheet.write_number(1, 1, value).unwrap();
    }
    sheet.write_number(2, 0, 2.0).unwrap();
    sheet.write_number(2, 1, 0.25).unwrap();
    sheet.write_string(3, 0, "label").unwrap();
    workbook.save_to_buffer().unwrap()
}

fn kernel_dta(script: &str) -> Vec<u8> {
    let dir = tempfile::tempdir().unwrap();
    let mut session = StataSession::new(dir.path());
    session
        .run_script(&format!("{script}\nsave \"d.dta\", replace\n"))
        .unwrap();
    fs::read(dir.path().join("d.dta")).unwrap()
}

fn find(haystack: &[u8], needle: &[u8]) -> usize {
    haystack
        .windows(needle.len())
        .position(|w| w == needle)
        .expect("tag present")
}

/// Give a (timestamp-less) V118 `.dta` a 17-char header timestamp, shifting the `<map>` offsets.
fn with_dta_timestamp(bytes: &[u8], stamp: &str) -> Vec<u8> {
    assert_eq!(stamp.len(), 17);
    let at = find(bytes, b"<timestamp>") + b"<timestamp>".len();
    assert_eq!(bytes[at], 0, "kernel writes an empty timestamp");
    let mut out = Vec::with_capacity(bytes.len() + 17);
    out.extend_from_slice(&bytes[..at]);
    out.push(17);
    out.extend_from_slice(stamp.as_bytes());
    out.extend_from_slice(&bytes[at + 1..]);
    let map = find(&out, b"<map>") + b"<map>".len();
    for i in 1..14 {
        let slot = map + i * 8;
        let offset = u64::from_le_bytes(out[slot..slot + 8].try_into().unwrap());
        out[slot..slot + 8].copy_from_slice(&(offset + 17).to_le_bytes());
    }
    out
}

const DTA_BASE: &str = "clear\nset obs 3\ngenerate double x = _n\nreplace x = .a in 2";

#[test]
fn w2_decoded_xlsx_comparator_ignores_metadata_and_rejects_cell_drift() {
    let case = DiffCase::new("w2_xlsx_decoder", "display 1\n* @OBSERVE\n");
    let a = xlsx_book(Some(1.5), (2020, 1, 1));
    let b = xlsx_book(Some(1.5), (2024, 6, 30));
    assert_ne!(a, b, "creation timestamps must make the bytes differ");
    let mut mismatches = Vec::new();
    compare_xlsx_bytes(&case, "out.xlsx", &a, &b, &mut mismatches).unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");

    let numeric_drift = xlsx_book(Some(1.6), (2020, 1, 1));
    compare_xlsx_bytes(&case, "out.xlsx", &a, &numeric_drift, &mut mismatches).unwrap();
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");
    assert!(mismatches[0].path.ends_with(".B2"), "{mismatches:?}");

    mismatches.clear();
    let missing_drift = xlsx_book(None, (2020, 1, 1));
    compare_xlsx_bytes(&case, "out.xlsx", &a, &missing_drift, &mut mismatches).unwrap();
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");
    assert!(mismatches[0].path.ends_with(".B2"), "{mismatches:?}");
}

#[test]
fn w2_decoded_dta_comparator_ignores_timestamp_and_rejects_value_or_missing_tag_drift() {
    let case = DiffCase::new("w2_dta_decoder", "display 1\n* @OBSERVE\n");
    let base = kernel_dta(DTA_BASE);
    let stamped_a = with_dta_timestamp(&base, "01 Jan 2001 00:00");
    let stamped_b = with_dta_timestamp(&base, "30 Jun 2024 12:34");
    assert_ne!(stamped_a, stamped_b);

    let mut mismatches = Vec::new();
    compare_dta_bytes(&case, "out.dta", &stamped_a, &stamped_b, &mut mismatches).unwrap();
    compare_dta_bytes(&case, "out.dta", &base, &stamped_b, &mut mismatches).unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");

    let numeric_drift = kernel_dta(&format!("{DTA_BASE}\nreplace x = 3.25 in 3"));
    compare_dta_bytes(
        &case,
        "out.dta",
        &stamped_a,
        &numeric_drift,
        &mut mismatches,
    )
    .unwrap();
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");

    mismatches.clear();
    let tag_drift = kernel_dta(&format!("{DTA_BASE}\nreplace x = .b in 2"));
    compare_dta_bytes(&case, "out.dta", &stamped_a, &tag_drift, &mut mismatches).unwrap();
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");
    assert!(
        mismatches[0].message.contains("missing tag"),
        "{mismatches:?}"
    );

    // Same decoders through `compare_observations` / `output_decoders`.
    let decoded_case = DiffCase::new("w2_decoded_outputs", "display 1\n* @OBSERVE\n")
        .capture_output_files(["out.dta", "out.xlsx"])
        .decode_outputs_by_extension();
    let mut reference = CapturedObservation::empty_completed(0);
    reference
        .output_files
        .insert("out.dta".into(), stamped_a.clone());
    reference
        .output_files
        .insert("out.xlsx".into(), xlsx_book(Some(1.5), (2020, 1, 1)));
    let mut candidate = reference.clone();
    candidate.output_files.insert("out.dta".into(), stamped_b);
    candidate
        .output_files
        .insert("out.xlsx".into(), xlsx_book(Some(1.5), (2024, 6, 30)));
    compare_observations(&decoded_case, &reference, &candidate).unwrap();
    candidate.output_files.insert("out.dta".into(), tag_drift);
    let report = compare_observations(&decoded_case, &reference, &candidate).unwrap_err();
    assert!(
        report
            .mismatches
            .iter()
            .all(|m| m.path.starts_with("output_files[out.dta]"))
    );

    // Byte comparison (default decoder) still rejects the timestamp-only difference.
    let bytes_case = DiffCase::new("w2_bytes_outputs", "display 1\n* @OBSERVE\n")
        .capture_output_files(["out.dta"]);
    let mut bytes_candidate = reference.clone();
    bytes_candidate.output_files.insert(
        "out.dta".into(),
        with_dta_timestamp(&base, "30 Jun 2024 12:34"),
    );
    reference.output_files.remove("out.xlsx");
    compare_observations(&bytes_case, &reference, &bytes_candidate).unwrap_err();
}

// Good test, 2026-12-08: a stricter table comparator treated alignment whitespace next to LaTeX
// markup as a mismatch.
#[test]
fn w2_decoded_table_comparators_use_numeric_tolerance() {
    let case = DiffCase::new("w2_table_decoder", "display 1\n* @OBSERVE\n");
    let mut mismatches = Vec::new();

    let tex_ref = b"x & 0.123456789*** & (0.01)\\\\\nN & 100 \\\\\n";
    let tex_ok = b"x &   0.1234567890001*** &  (0.01) \\\\\nN & 100\\\\\n";
    compare_text_table_bytes(
        &case,
        "t.tex",
        tex_ref,
        tex_ok,
        OutputDecoder::LatexTable,
        &mut mismatches,
    )
    .unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");
    let tex_bad = b"x & 0.124*** & (0.01)\\\\\nN & 100 \\\\\n";
    compare_text_table_bytes(
        &case,
        "t.tex",
        tex_ref,
        tex_bad,
        OutputDecoder::LatexTable,
        &mut mismatches,
    )
    .unwrap();
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");

    mismatches.clear();
    let csv_ref = b"\"\",\"(1)\"\n\"x\",\"=\"\"0.5\"\"\"\n";
    let csv_ok = b"\"\",\"(1)\"\n\"x\",\"0.50000000001\"\n";
    compare_csv_bytes(&case, "t.csv", csv_ref, csv_ok, &mut mismatches).unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");
    let csv_bad = b"\"\",\"(1)\"\n\"x\",\"0.6\"\n";
    compare_csv_bytes(&case, "t.csv", csv_ref, csv_bad, &mut mismatches).unwrap();
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");

    mismatches.clear();
    let txt_ref = b"----\n  x     1.25e-03   (2.0)\n";
    let txt_ok = b"----\n  x   0.00125 (2)\n";
    compare_text_table_bytes(
        &case,
        "t.txt",
        txt_ref,
        txt_ok,
        OutputDecoder::TextTable,
        &mut mismatches,
    )
    .unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");
}

// ---------------------------------------------------------------------------------------------
// 7. Pre-push guard, host isolation, namespaces,
//    descendant reaping, symlink-safe capture, clean-room admission, comparators, tempnames,
//    marksample/markout and stage-path normalization.
// ---------------------------------------------------------------------------------------------

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

/// `git rev-parse --local-env-vars`: never leak the outer repository into a scratch repo.
const GIT_LOCAL_ENV: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_CONFIG_COUNT",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_INTERNAL_SUPER_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
];

fn scratch_git(dir: &Path, args: &[&str]) -> String {
    let mut cmd = Command::new("git");
    cmd.args([
        "-c",
        "core.hooksPath=/dev/null",
        "-c",
        "commit.gpgsign=false",
        "-c",
        "user.name=w2-guard",
        "-c",
        "user.email=w2-guard@example.invalid",
        "-c",
        "init.defaultBranch=main",
    ])
    .args(args)
    .current_dir(dir);
    for var in GIT_LOCAL_ENV {
        cmd.env_remove(var);
    }
    let out = cmd.output().unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_string()
}

fn write_rel(root: &Path, rel: &str, bytes: &[u8]) {
    let path = root.join(rel);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn commit_all(repo: &Path, message: &str) -> String {
    scratch_git(repo, &["add", "-A"]);
    scratch_git(repo, &["commit", "-q", "--allow-empty", "-m", message]);
    scratch_git(repo, &["rev-parse", "HEAD"])
}

/// Bytes standing in for a pinned replication-corpus payload in the scratch repos.
const GUARD_PAYLOAD: &[u8] = b"w2 guard self-test payload\nid,value\n1,2.5\n2,3.5\n";
const GUARD_RECORDED_LINE: &str = "cd \"C:/Users/w2/replication\"";

struct GuardRepo {
    /// The repository is a folder in here.
    above: tempfile::TempDir,
    repo: PathBuf,
    _remote: tempfile::TempDir,
    base: String,
}

/// Scratch repo whose `manifest.json` pins [`GUARD_PAYLOAD`] (plus a self-describing
/// root-normalization line digest), pushed to a bare remote.
fn guard_repo() -> GuardRepo {
    let remote = tempfile::tempdir().unwrap();
    scratch_git(remote.path(), &["init", "-q", "--bare"]);
    let above = tempfile::tempdir().unwrap();
    let repo = above.path().join("clone");
    fs::create_dir(&repo).unwrap();
    scratch_git(&repo, &["init", "-q"]);
    let manifest = serde_json::json!({
        "workflows": [{
            "workflow_id": "w2guard",
            "input_files": [{"path": "data/raw.csv", "sha256": sha256_hex(GUARD_PAYLOAD)}],
            "root_normalization": {
                "original_line": GUARD_RECORDED_LINE,
                "original_line_sha256": sha256_hex(GUARD_RECORDED_LINE.as_bytes()),
            },
        }],
    });
    write_rel(
        &repo,
        "tests/replication_bundles/manifest.json",
        serde_json::to_string_pretty(&manifest).unwrap().as_bytes(),
    );
    write_rel(&repo, "README.md", b"w2 guard scratch repo\n");
    let base = commit_all(&repo, "base");
    let remote_url = remote.path().display().to_string();
    scratch_git(&repo, &["remote", "add", "origin", &remote_url]);
    scratch_git(&repo, &["push", "-q", "origin", "HEAD:refs/heads/main"]);
    scratch_git(&repo, &["fetch", "-q", "origin"]);
    GuardRepo {
        above,
        repo,
        _remote: remote,
        base,
    }
}

impl GuardRepo {
    fn path(&self) -> &Path {
        &self.repo
    }

    /// The folder that contains the repository.
    fn above(&self) -> &Path {
        self.above.path()
    }

    fn push_line(&self, tip: &str) -> String {
        format!("refs/heads/main {tip} refs/heads/main {}\n", self.base)
    }
}

/// Run `scripts/pre-push-guard.sh` in `repo` (`stdin`: pre-push ref-update lines, or `None` for
/// direct mode). Returns (success, stdout+stderr).
fn run_guard(repo: &Path, stdin: Option<&str>, envs: &[(&str, &str)]) -> (bool, String) {
    run_guard_args(repo, &[], stdin, envs)
}

/// [`run_guard`] with explicit guard arguments (e.g. `--remote <destination>`).
fn run_guard_args(
    repo: &Path,
    args: &[&str],
    stdin: Option<&str>,
    envs: &[(&str, &str)],
) -> (bool, String) {
    run_script_with_args(
        &repo_root().join("scripts/pre-push-guard.sh"),
        args,
        repo,
        stdin,
        envs,
    )
}

/// Whether `scripts/pre-push-receipt.sh` reads this variable, apart from HOME and PATH.
fn is_receipt_input(var: &str) -> bool {
    let tool = ["HOST_", "TARGET_"]
        .iter()
        .find_map(|prefix| var.strip_prefix(prefix))
        .unwrap_or(var);
    var == "XDG_CONFIG_HOME"
        || ["CARGO", "CLIPPY_", "RUST"]
            .iter()
            .any(|prefix| var.starts_with(prefix))
        || ["CC", "CXX", "AR", "CFLAGS", "CXXFLAGS"]
            .iter()
            .filter_map(|name| tool.strip_prefix(name))
            .any(|rest| rest.is_empty() || rest.starts_with('_'))
}

fn run_script_with_args(
    script: &Path,
    args: &[&str],
    repo: &Path,
    stdin: Option<&str>,
    envs: &[(&str, &str)],
) -> (bool, String) {
    use std::io::Write as _;
    let mut cmd = Command::new("bash");
    cmd.arg(script).args(args).current_dir(repo);
    for var in GIT_LOCAL_ENV {
        cmd.env_remove(var);
    }
    // A live-mode run of this suite must not switch the receipts off, and no setting of the host
    // that a receipt covers may reach the script.
    for (var, _) in std::env::vars_os() {
        if is_receipt_input(&var.to_string_lossy()) {
            cmd.env_remove(var);
        }
    }
    for (key, value) in envs {
        cmd.env(key, value);
    }
    cmd.stdin(if stdin.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    let mut child = cmd.spawn().unwrap();
    if let Some(text) = stdin {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .unwrap();
    }
    let out = child.wait_with_output().unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn w2_pre_push_guard_passes_clean_pushes() {
    let g = guard_repo();
    write_rel(g.path(), "src/notes.txt", b"ordinary change\n");
    // A golden with ordinary content passes (one repeating a recorded metadata string does not:
    // the metadata-string exemption is scoped to the metadata files themselves).
    let golden = serde_json::json!({"stdout": "ordinary output\n"});
    write_rel(
        g.path(),
        "tests/differential/golden/w2_clean.json",
        golden.to_string().as_bytes(),
    );
    let tip = commit_all(g.path(), "clean");
    let (ok, out) = run_guard(g.path(), Some(&g.push_line(&tip)), &[]);
    assert!(ok, "{out}");
    assert!(out.contains("inspected 1 commit(s)"), "{out}");
    // Direct mode (no ref updates on stdin) inspects HEAD + unpushed commits + index.
    let (ok, out) = run_guard(g.path(), None, &[]);
    assert!(ok && out.contains("direct"), "{out}");
    // A pure branch deletion pushes no commits.
    let zero = "0".repeat(40);
    let (ok, out) = run_guard(
        g.path(),
        Some(&format!("(delete) {zero} refs/heads/old {}\n", g.base)),
        &[],
    );
    assert!(ok, "{out}");
}

#[test]
fn w2_pre_push_guard_rejects_payload_in_an_earlier_non_tip_commit() {
    let g = guard_repo();
    write_rel(g.path(), "notes/raw_copy.bin", GUARD_PAYLOAD);
    let leak = commit_all(g.path(), "leak payload");
    fs::remove_file(g.path().join("notes/raw_copy.bin")).unwrap();
    commit_all(g.path(), "remove payload again");
    write_rel(
        g.path(),
        "README.md",
        b"tip no longer carries the payload\n",
    );
    let tip = commit_all(g.path(), "tip");
    let tree = scratch_git(g.path(), &["ls-tree", "-r", "--name-only", &tip]);
    assert!(!tree.contains("raw_copy.bin"), "{tree}");

    for envs in [&[][..], &[("RUSTATA_PREPUSH_DATA_GUARD_ONLY", "1")][..]] {
        let (ok, out) = run_guard(g.path(), Some(&g.push_line(&tip)), envs);
        assert!(!ok, "payload in a non-tip commit must fail the push: {out}");
        assert!(
            out.contains("notes/raw_copy.bin") && out.contains(&leak[..12]),
            "{out}"
        );
        assert!(out.contains(&sha256_hex(GUARD_PAYLOAD)), "{out}");
    }
}

#[test]
fn w2_pre_push_guard_rejects_case_insensitive_forbidden_suffixes() {
    let g = guard_repo();
    write_rel(g.path(), "logs/RUN.LOG", b"not a real log\n");
    write_rel(g.path(), "ado/W2Tool.ADO", b"* placeholder\n");
    write_rel(g.path(), "lib/w2.Mata", b"// placeholder\n");
    write_rel(g.path(), "data/Extract.CSV", b"a,b\n");
    let leak = commit_all(g.path(), "uppercase suffixes");
    // Deleting them again does not launder the history being pushed.
    for rel in [
        "logs/RUN.LOG",
        "ado/W2Tool.ADO",
        "lib/w2.Mata",
        "data/Extract.CSV",
    ] {
        fs::remove_file(g.path().join(rel)).unwrap();
    }
    let tip = commit_all(g.path(), "remove");
    let (ok, out) = run_guard(g.path(), Some(&g.push_line(&tip)), &[]);
    assert!(!ok, "{out}");
    for rel in [
        "logs/RUN.LOG",
        "ado/W2Tool.ADO",
        "lib/w2.Mata",
        "data/Extract.CSV",
    ] {
        assert!(out.contains(rel), "{rel} not reported: {out}");
    }
    assert!(out.contains(&leak[..12]), "{out}");
}

#[test]
fn w2_pre_push_guard_rejects_payload_embedded_in_golden_json() {
    let g = guard_repo();
    let as_bytes = serde_json::json!({
        "checkpoints": [{"output_files": {"raw.csv": GUARD_PAYLOAD.to_vec()}}],
    });
    write_rel(
        g.path(),
        "tests/differential/golden/w2_leak_bytes.json",
        as_bytes.to_string().as_bytes(),
    );
    let as_string = serde_json::json!({
        "checkpoints": [{"stdout": String::from_utf8(GUARD_PAYLOAD.to_vec()).unwrap()}],
    });
    write_rel(
        g.path(),
        "tests/differential/golden/w2_leak_string.json",
        as_string.to_string().as_bytes(),
    );
    let tip = commit_all(g.path(), "golden leak");
    let (ok, out) = run_guard(g.path(), Some(&g.push_line(&tip)), &[]);
    assert!(!ok, "{out}");
    assert!(
        out.contains("byte array") && out.contains("w2_leak_bytes.json"),
        "{out}"
    );
    assert!(
        out.contains("string value") && out.contains("w2_leak_string.json"),
        "{out}"
    );

    // Direct mode also inspects the index (staged but not yet committed).
    let g = guard_repo();
    write_rel(g.path(), "staged/raw.bin", GUARD_PAYLOAD);
    scratch_git(g.path(), &["add", "-A"]);
    let (ok, out) = run_guard(g.path(), None, &[]);
    assert!(
        !ok && out.contains("staged/raw.bin") && out.contains("index"),
        "{out}"
    );
}

#[test]
fn w2_pre_push_hook_runs_guard_then_cargo_gates_with_no_bypass() {
    let root = repo_root();
    let hook_path = root.join(".githooks/pre-push");
    let guard_path = root.join("scripts/pre-push-guard.sh");
    let receipt_path = root.join("scripts/pre-push-receipt.sh");
    let gates_path = root.join("scripts/run-gates.sh");
    let hook = fs::read_to_string(&hook_path).unwrap();
    assert!(
        !hook.contains("RUSTATA_PREPUSH_DATA_GUARD_ONLY")
            && !fs::read_to_string(&guard_path)
                .unwrap()
                .contains("RUSTATA_PREPUSH_DATA_GUARD_ONLY"),
        "the guard-only bypass must be gone"
    );
    let guard_at = hook
        .find("scripts/pre-push-guard.sh\" --remote \"${1:-}\" \"$@\"")
        .expect(
            "hook invokes the guard with the destination remote and the pre-push arguments (stdin inherited)",
        );
    let gates_at = hook
        .find("\n\"$REPO_ROOT/scripts/run-gates.sh\"\n")
        .expect("the hook runs the gates");
    let exits: Vec<_> = hook[guard_at..gates_at]
        .lines()
        .filter(|line| line.trim_start().starts_with("exit"))
        .collect();
    assert_eq!(
        exits,
        ["  exit 0"],
        "the only early exit between the guard and the cargo gates is the receipt one"
    );
    let receipt_branch = hook
        .find("\nif printf '%s' \"$ref_updates\" | \"$RECEIPT\" check; then\n")
        .expect("the hook skips the gates only on a receipt");
    let receipt_exit = hook.find("\n  exit 0\nfi\n").unwrap();
    assert!(
        guard_at < receipt_branch && receipt_branch < receipt_exit && receipt_exit < gates_at,
        "the receipt check runs after the guard and before the gates"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        for path in [&hook_path, &guard_path, &receipt_path, &gates_path] {
            let mode = fs::metadata(path).unwrap().permissions().mode();
            assert!(mode & 0o111 != 0, "{} must be executable", path.display());
        }
    }

    // Functional: a passing guard is followed by every gate, even with the old bypass variable
    // set, and cargo is never reached when the guard fails.
    let rig = HookRig::new();
    let bypass = [("RUSTATA_PREPUSH_DATA_GUARD_ONLY", "1")];
    write_rel(rig.g.path(), "src/ok.txt", b"clean\n");
    let tip = commit_all(rig.g.path(), "clean");
    let (ok, out, calls) = rig.push(&tip, &bypass);
    assert!(ok, "{out}");
    assert!(out.contains("push to 'origin'"), "{out}");
    assert_eq!(calls, HOOK_GATES, "{out}");

    write_rel(rig.g.path(), "notes/raw.bin", GUARD_PAYLOAD);
    let tip = commit_all(rig.g.path(), "leak");
    let (ok, out, calls) = rig.push(&tip, &bypass);
    assert!(!ok && out.contains("notes/raw.bin"), "{out}");
    assert!(
        calls.is_empty(),
        "cargo must not run after a failed guard: {calls:?}"
    );
}

/// What the fake tools log for one run of all gates, sorted: some of them run side by side.
const HOOK_GATES: [&str; 6] = [
    "check --target wasm32-unknown-unknown --manifest-path crates/rustata-wasm/Cargo.toml --locked",
    "clippy --target-dir target/clippy --workspace --all-targets -- -D warnings",
    "fmt --all -- --check",
    "run of the test program",
    "test --workspace --doc",
    "test --workspace --no-run --message-format=json-render-diagnostics",
];

/// The real hook and the scripts it runs, committed to a scratch repo, with fake `cargo`, `rustc`
/// and `rustup` first on PATH and a private HOME (so `$HOME/.cargo/bin` does not shadow them). The
/// fake cargo logs its arguments and reports one test program, which logs its run. A subcommand
/// fails while `<subcommand>.fail` exists, the doc tests while `doc.fail` does, and the test program
/// while `program.fail` does.
struct HookRig {
    g: GuardRepo,
    tools: tempfile::TempDir,
    home: tempfile::TempDir,
}

impl HookRig {
    fn new() -> Self {
        let g = guard_repo();
        let tools = tempfile::tempdir().unwrap();
        let home = tempfile::tempdir().unwrap();
        for rel in [
            ".githooks/pre-push",
            "scripts/pre-push-guard.sh",
            "scripts/pre-push-receipt.sh",
            "scripts/run-gates.sh",
        ] {
            write_rel(g.path(), rel, &fs::read(repo_root().join(rel)).unwrap());
            make_executable(&g.path().join(rel));
        }
        write_rel(g.path(), "crates/rustata-wasm/Cargo.toml", b"[package]\n");
        let dir = tools.path().display();
        for (tool, script) in [
            (
                "cargo",
                format!(
                    "echo \"$*\" >> '{dir}/cargo.log'\ngate=$1\n\
                     case \"$*\" in *--doc) gate=doc ;; test*) cat '{dir}/artifacts' ;; esac\n\
                     [ ! -e \"{dir}/$gate.fail\" ]"
                ),
            ),
            (
                "program",
                format!(
                    "echo 'run of the test program' >> '{dir}/cargo.log'\n\
                     echo 'test result: ok'\n[ ! -e '{dir}/program.fail' ]"
                ),
            ),
            ("rustc", format!("cat '{dir}/rustc.version'")),
            (
                "rustup",
                "echo x86_64-unknown-linux-gnu; echo wasm32-unknown-unknown".to_owned(),
            ),
        ] {
            let path = tools.path().join(tool);
            fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
            make_executable(&path);
        }
        fs::write(tools.path().join("rustc.version"), "rustc 1.0.0\n").unwrap();
        // Two of the lines cargo prints: a library that is no test program, and a test program.
        let artifact = |test: bool, executable: &str| {
            format!(
                "{{\"reason\":\"compiler-artifact\",\"manifest_path\":\"{dir}/Cargo.toml\",\
                 \"target\":{{\"name\":\"x\",\"test\":true}},\"profile\":{{\"opt_level\":\"0\",\
                 \"test\":{test}}},\"features\":[],\"executable\":{executable},\"fresh\":true}}\n"
            )
        };
        let artifacts = artifact(false, "null") + &artifact(true, &format!("\"{dir}/program\""));
        fs::write(tools.path().join("artifacts"), artifacts).unwrap();
        Self { g, tools, home }
    }

    /// Run the hook as git does (`pre-push <remote-name> <remote-url>`) for a push of `tip`.
    /// Returns (success, output, sorted log of the fake tools).
    fn push(&self, tip: &str, envs: &[(&str, &str)]) -> (bool, String, Vec<String>) {
        self.push_refs(&self.g.push_line(tip), envs)
    }

    fn push_refs(&self, refs: &str, envs: &[(&str, &str)]) -> (bool, String, Vec<String>) {
        let path = format!(
            "{}:{}",
            self.tools.path().display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let home = self.home.path().display().to_string();
        let mut all = vec![("PATH", path.as_str()), ("HOME", home.as_str())];
        all.extend_from_slice(envs);
        let log = self.tools.path().join("cargo.log");
        let _ = fs::remove_file(&log);
        let (ok, out) = run_script_with_args(
            &self.g.path().join(".githooks/pre-push"),
            &["origin", "file:///w2-origin.git"],
            self.g.path(),
            Some(refs),
            &all,
        );
        let calls = fs::read_to_string(&log).unwrap_or_default();
        let mut calls: Vec<_> = calls.lines().map(str::to_owned).collect();
        calls.sort();
        (ok, out, calls)
    }

    /// Push `tip`, which must pass; true when the cargo gates ran, false when none did.
    fn gates_ran(&self, tip: &str, envs: &[(&str, &str)]) -> bool {
        let (ok, out, calls) = self.push(tip, envs);
        assert!(ok, "{out}");
        assert!(
            out.contains("push to 'origin'"),
            "the guard always runs: {out}"
        );
        assert!(calls.is_empty() || calls == HOOK_GATES, "{calls:?}\n{out}");
        assert_eq!(
            calls.is_empty(),
            out.contains("gates not repeated"),
            "{out}"
        );
        !calls.is_empty()
    }
}

fn make_executable(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    #[cfg(not(unix))]
    let _ = path;
}

#[test]
fn w2_pre_push_hook_does_not_repeat_gates_that_passed_on_the_same_inputs() {
    let rig = HookRig::new();
    let repo = rig.g.path();
    write_rel(repo, "src/lib.txt", b"one\n");
    let tip = commit_all(repo, "one");
    assert!(rig.gates_ran(&tip, &[]), "nothing has passed yet");
    assert!(!rig.gates_ran(&tip, &[]), "the same commit again");

    // Another commit with the same tree (what a merge of a pushed branch makes).
    let merge = commit_all(repo, "same tree");
    assert!(!rig.gates_ran(&merge, &[]));

    // Everything else is a gate input: tracked files, their modes, the toolchain, the settings.
    write_rel(repo, "docs/note.md", b"a note\n");
    let docs = commit_all(repo, "docs");
    assert!(rig.gates_ran(&docs, &[]));
    make_executable(&repo.join("src/lib.txt"));
    let mode = commit_all(repo, "mode");
    assert!(rig.gates_ran(&mode, &[]));
    fs::write(rig.tools.path().join("rustc.version"), "rustc 1.0.1\n").unwrap();
    assert!(rig.gates_ran(&mode, &[]));
    for setting in [
        ("RUSTFLAGS", "-C debug-assertions=off"),
        ("RUSTDOCFLAGS", "-D warnings"),
        ("RUSTFMT", "/bin/false"),
        ("CLIPPY_CONF_DIR", "/elsewhere"),
        ("CARGO", "/elsewhere/cargo"),
        ("CARGO_PROFILE_DEV_OPT_LEVEL", "1"),
        ("CFLAGS", "-O0"),
    ] {
        assert!(rig.gates_ran(&mode, &[setting]), "{setting:?}");
        assert!(!rig.gates_ran(&mode, &[setting]), "{setting:?} again");
    }
    assert!(!rig.gates_ran(
        &mode,
        &[("CARGO_BUILD_JOBS", "3"), ("RUST_TEST_THREADS", "2")]
    ));
    // They can point at a program or a Stata that changes while its path stays the same.
    for setting in [
        ("RUSTATA_CLI_BIN", "/elsewhere/rustata-cli"),
        ("RUSTATA_STATA_MODE", "live"),
    ] {
        for _ in 0..2 {
            assert!(rig.gates_ran(&mode, &[setting]), "{setting:?}");
        }
    }
    // Settings files outside the repository: in HOME, and in a folder above it.
    write_rel(rig.home.path(), ".cargo/config.toml", b"[build]\n");
    assert!(rig.gates_ran(&mode, &[]));
    write_rel(
        rig.home.path(),
        ".config/rustfmt/rustfmt.toml",
        b"max_width = 90\n",
    );
    assert!(rig.gates_ran(&mode, &[]));
    for name in [".cargo/config.toml", "rustfmt.toml", "clippy.toml"] {
        write_rel(rig.g.above(), name, b"# changed\n");
        assert!(rig.gates_ran(&mode, &[]), "{name}");
        assert!(!rig.gates_ran(&mode, &[]), "{name} again");
    }

    // The gates test the checked-out files, so a receipt needs a clean tree and the same commit.
    write_rel(repo, "src/untracked.txt", b"x\n");
    assert!(rig.gates_ran(&mode, &[]), "untracked file");
    fs::remove_file(repo.join("src/untracked.txt")).unwrap();
    write_rel(repo, "src/lib.txt", b"edited\n");
    assert!(rig.gates_ran(&mode, &[]), "uncommitted edit");
    let edited = commit_all(repo, "edited");
    assert!(
        rig.gates_ran(&edited, &[]),
        "a run on a dirty tree leaves no receipt"
    );
    assert!(
        rig.gates_ran(&mode, &[]),
        "a commit that is not checked out"
    );

    // Every pushed commit counts, also when the last line has no newline.
    assert!(!rig.gates_ran(&edited, &[]));
    let two = format!("{}{}", rig.g.push_line(&edited), rig.g.push_line(&mode));
    let (ok, out, calls) = rig.push_refs(two.trim_end(), &[]);
    assert!(ok && calls == HOOK_GATES, "{calls:?}\n{out}");

    // Forced, expired, and from the future.
    assert!(!rig.gates_ran(&edited, &[]));
    assert!(rig.gates_ran(&edited, &[("RUSTATA_PREPUSH_FULL", "1")]));
    let now = std::time::SystemTime::now();
    let eight_days = std::time::Duration::from_secs(8 * 24 * 60 * 60);
    for time in [now - eight_days, now + eight_days] {
        for receipt in fs::read_dir(repo.join(".git/rustata-gate-receipts")).unwrap() {
            fs::File::options()
                .write(true)
                .open(receipt.unwrap().path())
                .unwrap()
                .set_modified(time)
                .unwrap();
        }
        assert!(rig.gates_ran(&edited, &[]), "{time:?}");
        assert!(!rig.gates_ran(&edited, &[]));
    }
}

#[test]
fn w2_pre_push_receipt_never_covers_a_failure_or_the_guard() {
    let rig = HookRig::new();
    let repo = rig.g.path();
    write_rel(repo, "src/lib.txt", b"one\n");
    let tip = commit_all(repo, "one");
    for (gate, reaches_the_tests) in [
        ("fmt", false),
        ("test", false),
        ("program", true),
        ("doc", true),
        ("clippy", true),
        ("check", true),
    ] {
        let fail = rig.tools.path().join(format!("{gate}.fail"));
        fs::write(&fail, "").unwrap();
        for _ in 0..2 {
            let (ok, out, calls) = rig.push(&tip, &[]);
            assert!(!ok, "{gate}: {out}");
            assert_eq!(
                calls == HOOK_GATES,
                reaches_the_tests,
                "{gate}: {calls:?}\n{out}"
            );
        }
        fs::remove_file(&fail).unwrap();
    }
    // No test program at all is a failure too, not an empty pass.
    let artifacts = rig.tools.path().join("artifacts");
    let reported = fs::read(&artifacts).unwrap();
    fs::write(&artifacts, "").unwrap();
    let (ok, out, _) = rig.push(&tip, &[]);
    assert!(!ok && out.contains("no test program"), "{out}");
    fs::write(&artifacts, reported).unwrap();
    assert!(rig.gates_ran(&tip, &[]));
    assert!(!rig.gates_ran(&tip, &[]));

    // A payload added and removed again leaves the very tree that passed, but the guard inspects
    // every pushed commit and still stops the push.
    write_rel(repo, "notes/raw.bin", GUARD_PAYLOAD);
    commit_all(repo, "leak");
    fs::remove_file(repo.join("notes/raw.bin")).unwrap();
    let laundered = commit_all(repo, "remove");
    let (ok, out, calls) = rig.push(&laundered, &[]);
    assert!(!ok && out.contains("notes/raw.bin"), "{out}");
    assert!(
        calls.is_empty() && !out.contains("gates not repeated"),
        "{out}"
    );
}

#[test]
fn w2_golden_persistence_refuses_corpus_workflows_and_pinned_payloads() {
    let digests = rustata_stata_test::pinned_payload_digests().unwrap();
    assert!(
        !digests.is_empty(),
        "tracked metadata pins replication-corpus payload digests"
    );
    let case = DiffCase::new("w2_golden_guard", "display 1\n* @OBSERVE\n");
    let obs = CapturedObservation::empty_completed(0);
    rustata_stata_test::guard_golden_persistence(&case, &[&obs]).unwrap();
    let corpus = case.clone().corpus_workflow(true);
    let err = rustata_stata_test::guard_golden_persistence(&corpus, &[&obs]).unwrap_err();
    assert!(
        err.to_string().contains("replication-corpus workflow"),
        "{err}"
    );
}

/// Removes recorded files / directories (reverse order) even when the test panics.
struct RemoveOnDrop(Vec<PathBuf>);

impl Drop for RemoveOnDrop {
    fn drop(&mut self) {
        for path in self.0.iter().rev() {
            if path.is_dir() {
                let _ = fs::remove_dir(path);
            } else {
                let _ = fs::remove_file(path);
            }
        }
    }
}

#[test]
fn w2_host_ado_and_stata_profile_dirs_are_masked_and_home_is_private() {
    let (mask_dirs, _mask_files) = host_stata_masks().expect("host masks enumerate");
    if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
        let ado = home.join("ado");
        if ado.is_dir() {
            let canonical = fs::canonicalize(&ado).unwrap();
            assert!(mask_dirs.contains(&canonical), "{mask_dirs:?}");
        }
    }
    let Ok(bwrap) = probe_bwrap() else {
        assert!(!live(), "live mode requires bubblewrap");
        return;
    };
    let stage = Stage::new().unwrap();
    let command = ConfinedCommand {
        program: PathBuf::from("/bin/true"),
        args: Vec::new(),
        envs: Vec::new(),
        stdout: None,
        stderr: stage.path().join("true.err"),
    };
    let args: Vec<String> = bwrap_args(&stage, &command)
        .expect("bwrap args")
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    for ns in BWRAP_NAMESPACE_ARGS {
        assert!(args.iter().any(|a| a == ns), "{ns} missing: {args:?}");
    }
    for dir in &mask_dirs {
        let dir = dir.display().to_string();
        assert!(
            args.windows(2).any(|w| w[0] == "--tmpfs" && w[1] == dir),
            "host {dir} is not masked: {args:?}"
        );
    }
    // The private HOME is the stage's `.home` (inside the only writable path).
    assert!(stage.home().starts_with(stage.path()));
    let status = run_confined(&Sandbox::Bwrap(bwrap), &stage, &command, 30, "w2-home").unwrap();
    assert!(status.success());

    let run = RustataEngine::new()
        .execute_run(&DiffCase::workflow("w2_private_home", "display 1\n"))
        .unwrap();
    let evidence = run.confinement.expect("confinement evidence");
    let home = evidence
        .private_home
        .clone()
        .expect("private HOME recorded");
    assert!(home.starts_with(&evidence.stage_dir), "{home:?}");
    assert!(
        evidence.network_isolated && evidence.pid_isolated,
        "{evidence:?}"
    );
    if let Some(stata) = stata() {
        let run = stata
            .execute_run(&DiffCase::workflow("w2_private_home_stata", "display 1\n"))
            .unwrap();
        let evidence = run.confinement.expect("confinement evidence");
        let home = evidence
            .private_home
            .clone()
            .expect("private HOME recorded");
        assert!(home.starts_with(&evidence.stage_dir), "{home:?}");
        assert!(
            evidence.network_isolated && evidence.pid_isolated,
            "{evidence:?}"
        );
    }
}

#[test]
fn w2_dummy_ado_in_host_home_never_resolves_in_either_engine() {
    if !live() {
        eprintln!("skipping host-HOME ado isolation (live only: writes a dummy into ~/ado)");
        return;
    }
    let home = PathBuf::from(std::env::var_os("HOME").expect("HOME"));
    let name = unique("w2lk");
    let mut cleanup = RemoveOnDrop(Vec::new());
    let mut plant = |dir: PathBuf, program: &str| {
        let mut missing = Vec::new();
        let mut cursor = dir.clone();
        while !cursor.exists() {
            missing.push(cursor.clone());
            cursor = cursor.parent().unwrap().to_path_buf();
        }
        fs::create_dir_all(&dir).unwrap();
        cleanup.0.extend(missing.into_iter().rev());
        let file = dir.join(format!("{program}.ado"));
        fs::write(
            &file,
            format!("program define {program}\n    scalar w2_host_leak = 1\nend\n"),
        )
        .unwrap();
        cleanup.0.push(file);
    };
    let plus_program = name.clone();
    let personal_program = format!("{name}p");
    plant(
        home.join("ado/plus").join(&plus_program[..1]),
        &plus_program,
    );
    plant(home.join("ado/personal"), &personal_program);

    let script = format!(
        "scalar w2_host_leak = 0\ncapture noisily {plus_program}\nscalar w2_plus_rc = _rc\ncapture noisily {personal_program}\nscalar w2_personal_rc = _rc\n* @OBSERVE\n"
    );
    let case = DiffCase::workflow("w2_host_home_isolation", script).require_scalars([
        scalar_key::scalar("w2_host_leak"),
        scalar_key::scalar("w2_plus_rc"),
        scalar_key::scalar("w2_personal_rc"),
    ]);
    let mut runs = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine.execute_run(&case).unwrap();
        let ckpt = &run.checkpoints[0];
        for (key, expected) in [
            ("w2_host_leak", 0.0),
            ("w2_plus_rc", 199.0),
            ("w2_personal_rc", 199.0),
        ] {
            assert_eq!(
                ckpt.scalars.get(&scalar_key::scalar(key)),
                Some(&ScalarValue::Float(expected)),
                "{name}: {key} (host ~/ado must be invisible)"
            );
        }
        runs.push(run);
    }
    if let [rustata, stata] = runs.as_slice() {
        assert_run_parity(&case, stata, rustata).unwrap();
    }
}

#[test]
fn w2_confined_runs_get_their_own_network_and_pid_namespaces() {
    let Ok(bwrap) = probe_bwrap() else {
        assert!(!live(), "live mode requires bubblewrap");
        return;
    };
    let stage = Stage::new().unwrap();
    let out = stage.path().join("ns.txt");
    let command = ConfinedCommand {
        program: PathBuf::from("/bin/sh"),
        args: vec![
            "-c".into(),
            "readlink /proc/self/ns/net; readlink /proc/self/ns/pid".into(),
        ],
        envs: Vec::new(),
        stdout: Some(out.clone()),
        stderr: stage.path().join("ns.err"),
    };
    let status = run_confined(&Sandbox::Bwrap(bwrap), &stage, &command, 30, "w2-ns").unwrap();
    assert!(status.success());
    let inner = fs::read_to_string(&out).unwrap();
    let mut lines = inner.lines();
    let (net, pid) = (lines.next().unwrap(), lines.next().unwrap());
    let host_net = fs::read_link("/proc/self/ns/net").unwrap();
    let host_pid = fs::read_link("/proc/self/ns/pid").unwrap();
    assert!(
        net.starts_with("net:[") && pid.starts_with("pid:["),
        "{inner}"
    );
    assert_ne!(
        Path::new(net),
        host_net,
        "confined run shares the host netns"
    );
    assert_ne!(
        Path::new(pid),
        host_pid,
        "confined run shares the host pidns"
    );
}

// Darwin hides the environment of protected system executables such as
// /bin/sleep. Use this test binary as the tagged daemon, and signal readiness
// only after setsid succeeds. No external setsid executable is needed.
#[cfg(target_os = "macos")]
#[test]
fn detached_child() {
    if std::env::var_os("RUSTATA_TEST_DETACH").is_none() {
        return;
    }
    // SAFETY: setsid takes no arguments and acts on this isolated child.
    assert!(unsafe { libc::setsid() } > 0);
    fs::write("detached", std::process::id().to_string()).unwrap();
    std::thread::sleep(Duration::from_secs(60));
}

#[test]
fn w2_detached_setsid_descendant_fails_the_run_and_is_killed() {
    let wait_gone = |needle: &str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        while !processes_mentioning(needle).is_empty() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        processes_mentioning(needle)
    };
    // The shell exits only after the daemon has left its process group. Without that wait, a busy
    // host let the shell exit first; the group kill then ended the daemon and nothing survived.
    let script = |daemon: &str| {
        #[cfg(target_os = "macos")]
        let start = format!(
            r#"(export RUSTATA_TEST_DETACH=1; exec -a {daemon} "$RUSTATA_TEST_BIN" --exact w2_harness_self_tests::detached_child)"#
        );
        #[cfg(not(target_os = "macos"))]
        let start = format!("setsid bash -c ': >detached; exec -a {daemon} sleep 60'");
        format!(
            "{start} </dev/null >/dev/null 2>&1 &
             until [ -e detached ]; do sleep 0.01; done"
        )
    };
    // Unconfined: a `setsid` daemon escapes the process group; the run-tag scan finds it, kills
    // it and fails the run.
    let nonce = unique("w2sid");
    let stage = Stage::new().unwrap();
    let daemon = format!("{nonce}-daemon");
    let command = ConfinedCommand {
        program: PathBuf::from("/bin/bash"),
        args: vec!["-c".into(), script(&daemon).into()],
        #[cfg(target_os = "macos")]
        envs: vec![(
            "RUSTATA_TEST_BIN".into(),
            std::env::current_exe().unwrap().into_os_string(),
        )],
        #[cfg(not(target_os = "macos"))]
        envs: Vec::new(),
        stdout: None,
        stderr: stage.path().join("sid.err"),
    };
    let err = run_confined(&Sandbox::Unconfined, &stage, &command, 30, "w2-setsid")
        .expect_err("a detached survivor must fail the run");
    assert!(
        err.to_string().contains("left descendants running"),
        "{err}"
    );
    assert!(wait_gone(&daemon).is_empty(), "setsid survivor not killed");

    // bwrap: the PID namespace takes every descendant down with the sandbox.
    if let Ok(bwrap) = probe_bwrap() {
        let nonce = unique("w2sidns");
        let daemon = format!("{nonce}-daemon");
        let stage = Stage::new().unwrap();
        let command = ConfinedCommand {
            program: PathBuf::from("/bin/bash"),
            args: vec!["-c".into(), script(&daemon).into()],
            envs: Vec::new(),
            stdout: None,
            stderr: stage.path().join("sid.err"),
        };
        let status =
            run_confined(&Sandbox::Bwrap(bwrap), &stage, &command, 30, "w2-setsid").unwrap();
        assert!(status.success());
        assert!(processes_mentioning(&daemon).is_empty());
    }
}

#[test]
fn w2_symlinked_outputs_ados_and_scripts_are_never_followed() {
    #[cfg(unix)]
    {
        use rustata_kernel::ado_loader::safe_open;
        use std::os::unix::fs::symlink;
        let stage = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        fs::write(outside.path().join("secret.csv"), b"host secret\n").unwrap();
        fs::write(outside.path().join("inner.csv"), b"host inner\n").unwrap();
        symlink(
            outside.path().join("secret.csv"),
            stage.path().join("out.csv"),
        )
        .unwrap();
        symlink(outside.path(), stage.path().join("linkdir")).unwrap();
        fs::create_dir(stage.path().join("real")).unwrap();
        fs::write(stage.path().join("real/inner.csv"), b"x\n").unwrap();

        // Stata engine output capture (driver).
        let read = rustata_stata_test::driver::read_stage_output;
        assert!(read(stage.path(), "out.csv").is_err());
        assert!(read(stage.path(), "linkdir/inner.csv").is_err());
        assert!(read(stage.path(), "../escape.csv").is_err());
        assert_eq!(read(stage.path(), "missing.csv").unwrap(), None);
        assert_eq!(
            read(stage.path(), "real/inner.csv").unwrap(),
            Some(b"x\n".to_vec())
        );
        // Rustata engine output capture (`rustata-cli __diff-capture` reads through the
        // kernel's dir-relative no-follow opener).
        for rel in ["out.csv", "linkdir/inner.csv"] {
            assert!(
                safe_open::read_beneath(stage.path(), Path::new(rel)).is_err(),
                "{rel}"
            );
        }
        assert_eq!(
            safe_open::read_beneath(stage.path(), Path::new("real/inner.csv")).unwrap(),
            b"x\n"
        );

        // Kernel: a symlinked `.ado` (file or directory) on the adopath is never autoloaded. `do`
        // through a symlink runs the do-file, as in Stata, but not under a restricted policy.
        fs::write(
            outside.path().join("w2symtool.ado"),
            b"program define w2symtool\n    scalar w2_sym = 1\nend\n",
        )
        .unwrap();
        fs::write(
            outside.path().join("w2symdir.ado"),
            b"program define w2symdir\n    scalar w2_sym = 2\nend\n",
        )
        .unwrap();
        let helper = b"scalar w2_sym = 3\n";
        fs::write(outside.path().join("helper.do"), helper).unwrap();
        fs::create_dir(stage.path().join("ado")).unwrap();
        symlink(
            outside.path().join("w2symtool.ado"),
            stage.path().join("ado/w2symtool.ado"),
        )
        .unwrap();
        symlink(outside.path(), stage.path().join("adolink")).unwrap();
        symlink(
            outside.path().join("helper.do"),
            stage.path().join("helper.do"),
        )
        .unwrap();
        let script = "adopath + \"ado\"\nadopath + \"adolink\"\nscalar w2_sym = 0\ncapture w2symtool\nscalar w2_ado_rc = _rc\ncapture w2symdir\nscalar w2_dir_rc = _rc\nscalar w2_ado_sym = w2_sym\ncapture do helper.do\nscalar w2_do_rc = _rc\n";
        // The link's name is admitted with the right SHA-256: only the link itself is refused.
        let admitted = [("helper.do".to_string(), sha256_hex(helper))];
        for (policy, do_sym, do_rc) in [
            (None, 3.0, 0.0),
            (
                Some(rustata_kernel::session::RestrictedExecutionPolicy::new(
                    stage.path(),
                    admitted.into(),
                )),
                0.0,
                603.0,
            ),
        ] {
            let mut session = StataSession::new(stage.path());
            session.set_execution_policy(policy);
            session.run_script(script).unwrap();
            let num = |name: &str| match session.scalar(name) {
                Some(rustata_kernel::StataScalar::Float(v)) => *v,
                other => panic!("{name}: {other:?}"),
            };
            assert_eq!(num("w2_ado_sym"), 0.0, "no symlinked `.ado` may execute");
            assert_ne!(num("w2_ado_rc"), 0.0);
            assert_ne!(num("w2_dir_rc"), 0.0);
            assert_eq!((num("w2_sym"), num("w2_do_rc")), (do_sym, do_rc));
        }
    }
}

#[test]
fn w2_clean_room_rejects_underscore_stata_dynamic_stata_and_foreign_findfile() {
    for bad in [
        "mata: _stata(\"which regress\")",
        "mata: rc = _stata(`\"viewsource regress.ado\"', 1)",
        "mata: stata(cmd)",
        "mata: _stata(cmd, 1)",
        "mata: stata(\"display \" + x)",
        "mata: (void) _stata(sprintf(\"which %s\", c))",
    ] {
        let err = validate_do_script(&format!("{bad}\n* @OBSERVE\n")).expect_err(bad);
        assert!(is_clean_room_violation(&err), "{bad}: {err}");
    }
    for ok in [
        "mata: stata(\"display 1\")",
        "mata: rc = _stata(\"summarize x\", 1)",
    ] {
        validate_do_script(&format!("{ok}\n* @OBSERVE\n"))
            .unwrap_or_else(|err| panic!("{ok}: {err}"));
    }

    // A pinned community `.ado` may only `findfile` its own companion files.
    for (body, admitted) in [
        (
            &b"program define comm_ff\n    cap findfile comm_ff.pref\nend\n"[..],
            true,
        ),
        (
            &b"program define comm_ff\n    cap findfile regress.ado\nend\n"[..],
            false,
        ),
        (
            &b"program define comm_ff\n    cap findfile other_tool.ado\nend\n"[..],
            false,
        ),
        (
            &b"program define comm_ff\n    cap findfile `fn'\nend\n"[..],
            false,
        ),
        (
            &b"program define comm_ff\n    cap findfile comm_ff.pref, path(\"/tmp\")\nend\n"[..],
            false,
        ),
        (
            &b"program define comm_ff\n    cap findfile \"../comm_ff.pref\"\nend\n"[..],
            false,
        ),
    ] {
        let case = DiffCase::new("w2_cr_findfile", "adopath + \"ado\"\ncomm_ff\n* @OBSERVE\n")
            .with_input_file("ado/comm_ff.ado", body.to_vec())
            .with_input_file("ado/comm_ff.pref", b"pref\n".to_vec())
            .with_pinned_community_ado("ado/comm_ff.ado", sha256_hex(body), "SSC pinned test");
        let result = validate_case(&case);
        assert_eq!(
            result.is_ok(),
            admitted,
            "{}: {result:?}",
            String::from_utf8_lossy(body)
        );
    }
}

#[test]
fn w2_nested_scripts_must_be_admitted_staged_sources() {
    let helper = b"scalar w2_helper = 1\n".to_vec();
    let case = DiffCase::new("w2_nested_txt", "do helper.txt\n* @OBSERVE\n")
        .with_input_file("helper.txt", helper.clone());
    let err = validate_case(&case).unwrap_err();
    assert!(
        is_clean_room_violation(&err) && err.to_string().contains("not an admitted source"),
        "{err}"
    );
    for script in [
        "include /etc/passwd\n",
        "do \"/etc/passwd\"\n",
        "run ~/w2.do\n",
        "include C:/w2/x.do\n",
        "do ../../outside/x.do\n",
    ] {
        let case = DiffCase::new("w2_nested_abs", format!("{script}* @OBSERVE\n"));
        let result = validate_case(&case);
        assert!(
            matches!(&result, Err(err) if is_clean_room_violation(err)),
            "{script}: {result:?}"
        );
    }
    // Nested targets inside a staged `.do` are checked too.
    let inner = b"include /etc/passwd\n".to_vec();
    let case = DiffCase::new("w2_nested_inner", "do sub.do\n* @OBSERVE\n")
        .with_input_file("sub.do", inner);
    assert!(is_clean_room_violation(&validate_case(&case).unwrap_err()));

    // Admitted: a `.do` input, or a pinned source of any suffix.
    validate_case(
        &DiffCase::new("w2_nested_do", "do helper.do\n* @OBSERVE\n")
            .with_input_file("helper.do", helper.clone()),
    )
    .unwrap();
    validate_case(
        &DiffCase::new("w2_nested_pinned", "do helper.txt\n* @OBSERVE\n")
            .with_input_file("helper.txt", helper.clone())
            .with_pinned_source("helper.txt", sha256_hex(&helper), W2TOOL_PROVENANCE),
    )
    .unwrap();

    // Suffix-independent scanning: a non-script fixture still gets the always-forbidden scan.
    let case = DiffCase::new("w2_txt_scan", "display 1\n* @OBSERVE\n")
        .with_input_file("notes.txt", b"viewsource regress.ado\n".to_vec());
    assert!(is_clean_room_violation(&validate_case(&case).unwrap_err()));
    let case = DiffCase::new("w2_dat_scan", "display 1\n* @OBSERVE\n")
        .with_input_file("data.dat", b"x\n/usr/local/stata19/ado/base\n".to_vec());
    assert!(is_clean_room_violation(&validate_case(&case).unwrap_err()));

    // Restricted runtime (what `rustata-cli __diff-capture` installs): only admitted sources
    // with a matching SHA-256 execute.
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("helper.txt"), &helper).unwrap();
    fs::write(dir.path().join("helper.do"), &helper).unwrap();
    fs::write(dir.path().join("tampered.do"), &helper).unwrap();
    let admitted = std::collections::BTreeMap::from([
        ("helper.do".to_string(), sha256_hex(&helper)),
        ("tampered.do".to_string(), sha256_hex(b"other bytes")),
    ]);
    let mut session = StataSession::new(dir.path());
    session.set_execution_policy(Some(
        rustata_kernel::session::RestrictedExecutionPolicy::new(dir.path(), admitted),
    ));
    session
        .run_script(
            "scalar w2_helper = 0\ncapture do helper.txt\nscalar w2_txt_rc = _rc\ncapture do tampered.do\nscalar w2_tamper_rc = _rc\ncapture include helper.txt\nscalar w2_inc_rc = _rc\nscalar w2_before = w2_helper\ndo helper.do\n",
        )
        .unwrap();
    let num = |name: &str| match session.scalar(name) {
        Some(rustata_kernel::StataScalar::Float(v)) => *v,
        other => panic!("{name}: {other:?}"),
    };
    assert_eq!(num("w2_txt_rc"), 603.0);
    assert_eq!(num("w2_tamper_rc"), 603.0);
    assert_eq!(num("w2_inc_rc"), 603.0);
    assert_eq!(num("w2_before"), 0.0, "refused sources must not execute");
    assert_eq!(num("w2_helper"), 1.0, "admitted source executes");
}

#[test]
fn w2_legacy_entry_points_reject_multi_checkpoint_and_compare_runs_pins_the_count() {
    let case = DiffCase::workflow(
        "w2_multi_legacy",
        "scalar a = 1\n* @OBSERVE\nscalar b = 2\n* @OBSERVE\n",
    )
    .require_scalars([scalar_key::scalar("a")]);
    let mut obs = CapturedObservation::empty_completed(0);
    obs.scalars
        .insert(scalar_key::scalar("a"), ScalarValue::Float(1.0));
    assert!(matches!(
        assert_parity(&case, &obs, &obs),
        Err(DifferentialError::InvalidCase(_))
    ));
    assert!(compare_observations(&case, &obs, &obs).is_err());
    let err = RustataEngine::new().execute(&case).unwrap_err();
    assert!(err.to_string().contains("multi-checkpoint"), "{err}");
    if let Some(stata) = stata() {
        let err = stata.execute(&case).unwrap_err();
        assert!(err.to_string().contains("multi-checkpoint"), "{err}");
    }

    let one = CapturedRun::from_single(obs.clone());
    let report = compare_runs(&case, &one, &one).unwrap_err();
    assert!(
        report
            .mismatches
            .iter()
            .any(|m| m.path == "reference.checkpoints.len"),
        "{report}"
    );
    let mut three = one.clone();
    three.checkpoints = vec![obs.clone(), obs.clone(), obs.clone()];
    assert!(compare_runs(&case, &three, &three).is_err());
    let mut two = one.clone();
    two.checkpoints = vec![obs.clone(), obs];
    compare_runs(&case, &two, &two).unwrap();
}

/// A misspelled marker is an ordinary comment to both engines: the run ends normally with no
/// checkpoint, and without this refusal the case would pass whatever the results are.
#[test]
fn w2_compare_runs_refuses_a_script_without_any_marker_line() {
    let case = DiffCase::workflow("w2_no_marker", "scalar a = 1\n*__OBSERVE__\n")
        .require_scalars([scalar_key::scalar("a")]);
    let run = RustataEngine::new().execute_run(&case).unwrap();
    assert!(run.checkpoints.is_empty() && run.eof_completed);
    let report = compare_runs(&case, &run, &run).unwrap_err();
    assert!(
        report
            .mismatches
            .iter()
            .any(|m| m.path == "case.checkpoints" && m.message.contains("* @OBSERVE")),
        "{report}"
    );
}

#[test]
fn w2_optional_capture_is_distinct_from_required_and_absent_presence() {
    let base = DiffCase::new("w2_presence", "display 1\n* @OBSERVE\n");
    let with_n = {
        let mut obs = CapturedObservation::empty_completed(0);
        obs.scalars
            .insert(scalar_key::e("N"), ScalarValue::Float(10.0));
        obs
    };
    let without = CapturedObservation::empty_completed(0);

    // Required: absent in both engines is a mismatch.
    let required = base.clone().require_scalars([scalar_key::e("N")]);
    assert!(compare_observations(&required, &without, &without).is_err());
    // Optional: captured when present, absent-in-both is fine, one-sided presence is not.
    let optional = base.clone().optional_scalars([scalar_key::e("N")]);
    compare_observations(&optional, &without, &without).unwrap();
    compare_observations(&optional, &with_n, &with_n).unwrap();
    assert!(compare_observations(&optional, &with_n, &without).is_err());
    assert!(optional.captured_scalars().contains(&scalar_key::e("N")));
    // Absent: presence in either engine is a mismatch.
    let absent = base.clone().absent_scalars([scalar_key::e("N")]);
    compare_observations(&absent, &without, &without).unwrap();
    assert!(compare_observations(&absent, &with_n, &with_n).is_err());

    let matrix = StripedMatrix::new(
        1,
        1,
        vec![(String::new(), "r1".into())],
        vec![(String::new(), "c1".into())],
        vec![NumericCell::Finite(1.0)],
    );
    let mut with_b = CapturedObservation::empty_completed(0);
    with_b.matrices.insert("e(b)".into(), matrix);
    let optional_b = base.clone().optional_matrices(["e(b)"]);
    compare_observations(&optional_b, &without, &without).unwrap();
    compare_observations(&optional_b, &with_b, &with_b).unwrap();
    assert!(compare_observations(&optional_b, &with_b, &without).is_err());
    let absent_b = base.absent_matrices(["e(b)"]);
    assert!(compare_observations(&absent_b, &with_b, &with_b).is_err());
    compare_observations(&absent_b, &without, &without).unwrap();
}

fn xlsx_cells(write: impl FnOnce(&mut rust_xlsxwriter::Worksheet)) -> Vec<u8> {
    let mut workbook = Workbook::new();
    let stamp = ExcelDateTime::from_ymd(2020, 1, 1).unwrap();
    workbook.set_properties(&DocProperties::new().set_creation_datetime(&stamp));
    let sheet = workbook.add_worksheet();
    sheet.set_name("data").unwrap();
    write(sheet);
    workbook.save_to_buffer().unwrap()
}

/// Rewrite an `.xlsx` to declare the 1904 date system (`<workbookPr date1904="1" .../>`).
fn with_date1904(bytes: &[u8]) -> Vec<u8> {
    use std::io::{Read as _, Write as _};
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).unwrap();
        let name = entry.name().unwrap().to_string();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        if name == "xl/workbook.xml" {
            let xml = String::from_utf8(data).unwrap();
            let patched = xml.replacen("<workbookPr", "<workbookPr date1904=\"1\"", 1);
            assert_ne!(patched, xml, "workbookPr present");
            data = patched.into_bytes();
        }
        writer
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        writer.write_all(&data).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

#[test]
fn w2_xlsx_comparator_distinguishes_cell_kinds_and_normalizes_date1904() {
    let case = DiffCase::new("w2_xlsx_kinds", "display 1\n* @OBSERVE\n");
    let date = rust_xlsxwriter::Format::new().set_num_format("yyyy-mm-dd");
    let number = xlsx_cells(|s| {
        s.write_number(0, 0, 45000.0).unwrap();
    });
    let as_date = xlsx_cells(|s| {
        s.write_number_with_format(0, 0, 45000.0, &date).unwrap();
    });
    let text = xlsx_cells(|s| {
        s.write_string(0, 0, "45000").unwrap();
    });
    let boolean = xlsx_cells(|s| {
        s.write_boolean(0, 0, true).unwrap();
    });
    let one = xlsx_cells(|s| {
        s.write_number(0, 0, 1.0).unwrap();
    });
    let mut mismatches = Vec::new();
    for (label, a, b) in [
        ("number vs date", &number, &as_date),
        ("number vs text", &number, &text),
        ("bool vs number", &boolean, &one),
    ] {
        mismatches.clear();
        compare_xlsx_bytes(&case, "k.xlsx", a, b, &mut mismatches).unwrap();
        assert_eq!(mismatches.len(), 1, "{label}: {mismatches:?}");
    }
    mismatches.clear();
    compare_xlsx_bytes(&case, "k.xlsx", &as_date, &as_date, &mut mismatches).unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");

    // The same instant in the 1904 date system (serial - 1462) compares equal; the same serial
    // in the 1904 system is four years off.
    let date_1904_same_instant = with_date1904(&xlsx_cells(|s| {
        s.write_number_with_format(0, 0, 45000.0 - 1462.0, &date)
            .unwrap();
    }));
    let date_1904_same_serial = with_date1904(&as_date);
    assert!(rustata_stata_test::compare::xlsx_uses_1904(&date_1904_same_instant).unwrap());
    assert!(!rustata_stata_test::compare::xlsx_uses_1904(&as_date).unwrap());
    compare_xlsx_bytes(
        &case,
        "d.xlsx",
        &as_date,
        &date_1904_same_instant,
        &mut mismatches,
    )
    .unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");
    compare_xlsx_bytes(
        &case,
        "d.xlsx",
        &as_date,
        &date_1904_same_serial,
        &mut mismatches,
    )
    .unwrap();
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");
}

#[test]
fn w2_csv_text_is_verbatim_and_large_integers_are_exact() {
    let case = DiffCase::new("w2_csv_exact", "display 1\n* @OBSERVE\n");
    let mut mismatches = Vec::new();
    for (reference, candidate) in [
        (&b"city\n\"New York\"\n"[..], &b"city\n\"NewYork\"\n"[..]),
        (&b"city\n\"New York\"\n"[..], &b"city\n\"New  York\"\n"[..]),
        (
            &b"id\n9007199254740992\n"[..],
            &b"id\n9007199254740993\n"[..],
        ),
    ] {
        mismatches.clear();
        compare_csv_bytes(&case, "t.csv", reference, candidate, &mut mismatches).unwrap();
        assert_eq!(
            mismatches.len(),
            1,
            "{} vs {}: {mismatches:?}",
            String::from_utf8_lossy(reference),
            String::from_utf8_lossy(candidate)
        );
    }
    mismatches.clear();
    compare_csv_bytes(
        &case,
        "t.csv",
        b"id,city\n9007199254740993,\"New York\"\n",
        b"id,city\n9007199254740993,\"New York\"\n",
        &mut mismatches,
    )
    .unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");
    // LaTeX `%` comments (time stamps) are not table content.
    mismatches.clear();
    compare_text_table_bytes(
        &case,
        "t.tex",
        b"% time: 09:15:42\nx & 0.5 \\\\ % 1\n",
        b"% time: 17:03:11\nx & 0.5 \\\\\n",
        OutputDecoder::LatexTable,
        &mut mismatches,
    )
    .unwrap();
    assert!(mismatches.is_empty(), "{mismatches:?}");
    // Text tables apply the same exact-integer rule.
    compare_text_table_bytes(
        &case,
        "t.txt",
        b"N  9007199254740992\n",
        b"N  9007199254740993\n",
        OutputDecoder::TextTable,
        &mut mismatches,
    )
    .unwrap();
    assert_eq!(mismatches.len(), 1, "{mismatches:?}");
}

#[test]
fn w2_per_output_tolerances_apply_to_their_output_only() {
    let case = DiffCase::new("w2_output_tol", "display 1\n* @OBSERVE\n")
        .capture_output_files(["loose.csv", "tight.csv"])
        .decode_outputs_by_extension()
        .with_output_tolerance("loose.csv", 1e-3, 1e-3);
    assert_eq!(case.output_tolerance("loose.csv"), (1e-3, 1e-3));
    assert_eq!(
        case.output_tolerance("tight.csv"),
        (case.abs_tol, case.rel_tol)
    );
    let mut reference = CapturedObservation::empty_completed(0);
    reference
        .output_files
        .insert("loose.csv".into(), b"x\n1.0000\n".to_vec());
    reference
        .output_files
        .insert("tight.csv".into(), b"x\n1.0000\n".to_vec());
    let mut candidate = reference.clone();
    candidate
        .output_files
        .insert("loose.csv".into(), b"x\n1.0005\n".to_vec());
    candidate
        .output_files
        .insert("tight.csv".into(), b"x\n1.0005\n".to_vec());
    let report = compare_observations(&case, &reference, &candidate).unwrap_err();
    assert_eq!(report.mismatches.len(), 1, "{report}");
    assert!(report.mismatches[0].path.contains("tight.csv"), "{report}");
}

#[test]
fn w2_stage_paths_and_engine_tempfiles_are_normalized() {
    let stage = tempfile::tempdir().unwrap();
    let s = stage.path().display();
    let text = format!(
        "file {s}/out.dta saved\n(note: file {s}/.statatmp/St12345.000002 not found)\nusing \"{s}/.statatmp/rustata-tmp-9f3a\"\n"
    );
    assert_eq!(
        normalize_stage_paths(&text, stage.path()),
        format!(
            "file {STAGE_PATH_PLACEHOLDER}/out.dta saved\n(note: file {STAGE_PATH_PLACEHOLDER}/.statatmp/<TMPFILE> not found)\nusing \"{STAGE_PATH_PLACEHOLDER}/.statatmp/<TMPFILE>\"\n"
        )
    );

    // The checked-in TS golden carries no host stage path.
    let golden = fs::read_to_string(
        repo_root().join("tests/differential/golden/ts_delta_expressions_roundtrip.json"),
    )
    .unwrap();
    assert!(
        !golden.contains("rustata-stage-") && !golden.contains("/tmp/"),
        "ts_delta golden embeds a host stage path"
    );

    // Both engines report `c(pwd)` as `<STAGE>` in captured stdout.
    let case = DiffCase::workflow("w2_stage_stdout", "display \"pwd=`c(pwd)'\"\n* @OBSERVE\n");
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine.execute_run(&case).unwrap();
        let stdout = &run.checkpoints[0].stdout;
        let stage_dir = run.confinement.expect("evidence").stage_dir;
        assert!(
            stdout.contains(&format!("pwd={STAGE_PATH_PLACEHOLDER}")),
            "{name}: {stdout}"
        );
        assert!(
            !stdout.contains(&stage_dir.display().to_string()),
            "{name}: {stdout}"
        );
    }
}

#[test]
fn w2_tempvar_and_tempname_never_collide_with_caller_objects() {
    let script = "clear\nset obs 3\ngenerate double __000000 = _n * 10\nscalar __000001 = 77\nprogram define w2tmp\n    tempvar t\n    tempname s\n    generate double `t' = _n\n    scalar `s' = 5\n    summarize `t', meanonly\n    scalar w2_tsum = r(sum)\n    scalar w2_s = `s'\n    scalar w2_tname_differs = (\"`t'\" != \"__000000\") & (\"`s'\" != \"__000001\")\nend\nw2tmp\nscalar w2_caller_v = __000000[3]\nscalar w2_caller_s = __000001\nquietly describe\nscalar w2_k = r(k)\n* @OBSERVE\n";
    let keys = [
        ("w2_tsum", 6.0),
        ("w2_s", 5.0),
        ("w2_caller_v", 30.0),
        ("w2_caller_s", 77.0),
        ("w2_k", 1.0),
    ];
    // In-process kernel.
    let dir = tempfile::tempdir().unwrap();
    let mut session = StataSession::new(dir.path());
    session.run_script(script).unwrap();
    for (key, expected) in keys {
        match session.scalar(key) {
            Some(rustata_kernel::StataScalar::Float(v)) => assert_eq!(*v, expected, "{key}"),
            other => panic!("{key}: {other:?}"),
        }
    }
    assert!(matches!(
        session.scalar("w2_tname_differs"),
        Some(rustata_kernel::StataScalar::Float(v)) if *v == 1.0
    ));
    // Confined CLI.
    let case = DiffCase::workflow("w2_tempname_collision", script)
        .require_scalars(keys.iter().map(|(k, _)| scalar_key::scalar(k)));
    let run = RustataEngine::new().execute_run(&case).unwrap();
    for (key, expected) in keys {
        assert_eq!(
            run.checkpoints[0].scalars.get(&scalar_key::scalar(key)),
            Some(&ScalarValue::Float(expected)),
            "rustata {key}"
        );
    }
}

const MARK_SCRIPT: &str = "clear\nset obs 5\ngenerate t = cond(_n <= 2, _n, _n + 1)\ngenerate x = t\nreplace x = . in 5\ngenerate z = t + 1\ntsset t\nprogram define w2mark\n    syntax varlist(ts fv)\n    marksample touse\n    quietly count if `touse'\n    scalar w2_ms_n = r(N)\nend\nw2mark c.L.x#c.z\ngenerate byte m0 = 1\nmarkout m0 c.L.x#c.z\nquietly count if m0\nscalar w2_mo_n = r(N)\ngenerate y = 1\nreplace y = . in 2\nreplace y = .a in 3\ngenerate byte m1 = 1\nmarkout m1 y, sysmissok\nquietly count if m1\nscalar w2_sys_n = r(N)\ngenerate byte m2 = 1\nmarkout m2 y\nquietly count if m2\nscalar w2_all_n = r(N)\n* @OBSERVE\n";

#[test]
fn w2_marksample_markout_handle_ts_ops_in_interactions_and_sysmissok() {
    // t = 1 2 4 5 6 (calendar gap at 3): L.x is missing at t=1 and t=4; x is missing at t=6,
    // so L.x is missing nowhere else. `sysmissok` keeps `.` but still marks out `.a`.
    let keys = [
        ("w2_ms_n", 3.0),
        ("w2_mo_n", 3.0),
        ("w2_sys_n", 4.0),
        ("w2_all_n", 3.0),
    ];
    let case = DiffCase::workflow("w2_markout_ts_fv", MARK_SCRIPT)
        .require_scalars(keys.iter().map(|(k, _)| scalar_key::scalar(k)));
    let mut runs = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert!(run.eof_completed, "{name}: {run:?}");
        for (key, expected) in keys {
            assert_eq!(
                run.checkpoints[0].scalars.get(&scalar_key::scalar(key)),
                Some(&ScalarValue::Float(expected)),
                "{name}: {key}"
            );
        }
        runs.push(run);
    }
    if let [rustata, stata] = runs.as_slice() {
        assert_run_parity(&case, stata, rustata).unwrap();
    }
}

/// Black-box verified against stata-se: `markout` / `marksample` with a
/// time-series operator RANGE inside an interaction (`c.L(1/2).x#c.z`) EXPAND the range exactly
/// like the explicit `c.L.x#c.z c.L2.x#c.z` (rc 0, the same observations marked out; the old
/// kernel silently dropped `L(1/2)` and wrote a wrong marker), while a MALFORMED operator range
/// (`c.L(1/q).x#c.z`) is r(198) raised BEFORE the mark variable is touched (it keeps every
/// observation). t = 1 2 4 5 6: L.x or L2.x is missing everywhere except t = 6.
const MARK_RANGE_SCRIPT: &str = "clear\nset obs 5\ngenerate t = cond(_n <= 2, _n, _n + 1)\ngenerate x = t\ngenerate z = t + 1\ntsset t\ngenerate byte m = 1\ncapture markout m c.L(1/2).x#c.z\nscalar w2_mo_rc = _rc\nquietly count if m == 1\nscalar w2_mo_kept = r(N)\ngenerate byte m2 = 1\nmarkout m2 c.L.x#c.z c.L2.x#c.z\nquietly count if m2 == 1\nscalar w2_mo2_kept = r(N)\ngenerate byte m3 = 1\nmarkout m3 L(1/2).x\nquietly count if m3 == 1\nscalar w2_mo3_kept = r(N)\ngenerate byte m4 = 1\ncapture markout m4 c.L(1/q).x#c.z\nscalar w2_mo4_rc = _rc\nquietly count if m4 == 1\nscalar w2_mo4_kept = r(N)\nprogram define w2markr\n    local varlist \"c.L(1/2).x#c.z\"\n    marksample touse\n    quietly count if `touse'\n    scalar w2_ms_n = r(N)\nend\nscalar w2_ms_n = -1\ncapture w2markr\nscalar w2_ms_rc = _rc\nprogram define w2markbad\n    local varlist \"c.L(1/q).x#c.z\"\n    marksample touse\n    scalar w2_msbad_reached = 1\nend\nscalar w2_msbad_reached = 0\ncapture w2markbad\nscalar w2_msbad_rc = _rc\nquietly describe, short\nscalar w2_k = r(k)\n* @OBSERVE\n";

#[test]
fn w2_markout_and_marksample_expand_ts_ranges_and_reject_malformed_before_mutation() {
    let keys = [
        ("w2_mo_rc", 0.0),
        ("w2_mo_kept", 1.0),
        ("w2_mo2_kept", 1.0),
        ("w2_mo3_kept", 1.0),
        ("w2_mo4_rc", 198.0),
        ("w2_mo4_kept", 5.0),
        ("w2_ms_rc", 0.0),
        ("w2_ms_n", 1.0),
        ("w2_msbad_rc", 198.0),
        ("w2_msbad_reached", 0.0),
        ("w2_k", 7.0),
    ];
    let case = DiffCase::workflow("w2_markout_ts_range", MARK_RANGE_SCRIPT)
        .require_scalars(keys.iter().map(|(k, _)| scalar_key::scalar(k)));
    let mut runs = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert!(run.eof_completed, "{name}: {run:?}");
        for (key, expected) in keys {
            assert_eq!(
                run.checkpoints[0].scalars.get(&scalar_key::scalar(key)),
                Some(&ScalarValue::Float(expected)),
                "{name}: {key}"
            );
        }
        runs.push(run);
    }
    if let [rustata, stata] = runs.as_slice() {
        assert_run_parity(&case, stata, rustata).unwrap();
    }
}

/// The caller creates
/// `__000000`; a program then `preserve`s, drops `__000000`, allocates `tempvar t` and fills it.
///
/// Rustata (collision-free temporaries): the tempvar never aliases a
/// variable of the preserved snapshot (`t` = `__000001`), and on program exit the caller's
/// `__000000` comes back intact while the tempvar is gone.
///
/// Black-box stata-se differs (recorded here as a documented, intentional divergence, so a
/// change on either side fails this test): Stata's `tempvar` is a plain counter that does not
/// consult the data, so `t` = `__000000`, and frame exit drops the caller's restored
/// `__000000` (r(111) afterwards); with `__000000` present, `tempvar a` + `generate` fails
/// r(110) where Rustata picks a free name.
const TEMPVAR_PRESERVE_SCRIPT: &str = "clear\nset obs 3\ngenerate keep = 5\ngenerate __000000 = 1\nprogram define w2tvp\n    preserve\n    drop __000000\n    tempvar t\n    scalar w2_tv_is0 = (\"`t'\" == \"__000000\")\n    generate `t' = 2\n    scalar w2_tv_inner_k = c(k)\nend\nw2tvp\ncapture confirm variable __000000\nscalar w2_tv_rc = _rc\nscalar w2_tv_k = c(k)\nprogram define w2tvq\n    tempvar a\n    preserve\n    generate `a' = 3\nend\ncapture drop __000000\ngenerate __000000 = 1\ncapture w2tvq\nscalar w2_tvq_call_rc = _rc\ncapture confirm variable __000000\nscalar w2_tvq_rc = _rc\nscalar w2_tvq_k = c(k)\n* @OBSERVE\n";

#[test]
fn w2_tempvar_never_aliases_a_preserved_variable_and_frame_exit_keeps_it() {
    let rustata_expected = [
        ("w2_tv_is0", 0.0),
        ("w2_tv_inner_k", 2.0),
        ("w2_tv_rc", 0.0),
        ("w2_tv_k", 2.0),
        ("w2_tvq_call_rc", 0.0),
        ("w2_tvq_rc", 0.0),
        ("w2_tvq_k", 2.0),
    ];
    let stata_observed = [
        ("w2_tv_is0", 1.0),
        ("w2_tv_inner_k", 2.0),
        ("w2_tv_rc", 111.0),
        ("w2_tv_k", 1.0),
        ("w2_tvq_call_rc", 110.0),
        ("w2_tvq_rc", 0.0),
        ("w2_tvq_k", 2.0),
    ];
    let case = DiffCase::workflow("w2_tempvar_preserve", TEMPVAR_PRESERVE_SCRIPT)
        .require_scalars(rustata_expected.iter().map(|(k, _)| scalar_key::scalar(k)));
    let mut engines_run = 0usize;
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert!(run.eof_completed, "{name}: {run:?}");
        let expected = if name == "stata-se" {
            &stata_observed
        } else {
            &rustata_expected
        };
        for (key, value) in expected {
            assert_eq!(
                run.checkpoints[0].scalars.get(&scalar_key::scalar(key)),
                Some(&ScalarValue::Float(*value)),
                "{name}: {key}"
            );
        }
        engines_run += 1;
    }
    assert_eq!(engines_run, if live() { 2 } else { 1 });
}

// ---------------------------------------------------------------------------------------------
// 8. Harness, clean-room, pre-push, comparators
// ---------------------------------------------------------------------------------------------

/// Host Stata state is masked file-by-file (`~/.stata19rc`, `~/.stata_profile`,
/// `~/profile.do` are bound to `/dev/null`; `~/ado` and `~/.stata*` directories get a tmpfs);
/// a missing home contributes nothing, and an unreadable one fails closed instead of running
/// unmasked.
#[cfg(unix)]
#[test]
fn w2_followup_stata_rc_profile_files_are_masked_and_unreadable_homes_fail_closed() {
    use std::os::unix::fs::PermissionsExt;
    let home = tempfile::tempdir().unwrap();
    let h = home.path();
    fs::write(h.join(".stata19rc"), b"set more off\n").unwrap();
    fs::write(h.join(".stata_profile"), b"x\n").unwrap();
    fs::write(h.join("profile.do"), b"display 1\n").unwrap();
    fs::write(h.join("unrelated.txt"), b"x\n").unwrap();
    fs::create_dir(h.join(".stata19")).unwrap();
    fs::create_dir(h.join("ado")).unwrap();
    let target = tempfile::tempdir().unwrap();
    fs::write(target.path().join("rc"), b"x\n").unwrap();
    std::os::unix::fs::symlink(target.path().join("rc"), h.join(".stata18rc")).unwrap();
    std::os::unix::fs::symlink(h.join("missing-target"), h.join(".stata_dangling")).unwrap();

    let (dirs, files) = stata_masks_for_homes(&[h.to_path_buf()]).unwrap();
    for name in [".stata19rc", ".stata_profile", "profile.do"] {
        assert!(
            files.contains(&h.join(name)),
            "{name} not masked: {files:?}"
        );
    }
    let rc_target = fs::canonicalize(target.path().join("rc")).unwrap();
    assert!(
        files.contains(&rc_target),
        "symlinked rc masks its target: {files:?}"
    );
    for name in [".stata19", "ado"] {
        assert!(dirs.contains(&h.join(name)), "{name} not masked: {dirs:?}");
    }
    assert!(
        !files
            .iter()
            .chain(&dirs)
            .any(|p| p.ends_with("unrelated.txt") || p.ends_with(".stata_dangling")),
        "{files:?} {dirs:?}"
    );
    let (d, f) = stata_masks_for_homes(&[h.join("no-such-home")]).unwrap();
    assert!(d.is_empty() && f.is_empty());

    let locked = tempfile::tempdir().unwrap();
    fs::write(locked.path().join(".stata19rc"), b"x\n").unwrap();
    fs::set_permissions(locked.path(), fs::Permissions::from_mode(0o000)).unwrap();
    let result = stata_masks_for_homes(&[locked.path().to_path_buf()]);
    let privileged = fs::read_dir(locked.path()).is_ok();
    fs::set_permissions(locked.path(), fs::Permissions::from_mode(0o700)).unwrap();
    if !privileged {
        let err = result.expect_err("an unreadable home fails closed");
        assert!(
            matches!(&err, DifferentialError::EngineFailure { message, .. } if message.contains("refusing to run unmasked")),
            "{err}"
        );
    }

    // The confined command binds every host Stata state FILE to /dev/null.
    let (_, host_files) = host_stata_masks().expect("host masks enumerate");
    let stage = Stage::new().unwrap();
    let command = ConfinedCommand {
        program: PathBuf::from("/bin/true"),
        args: Vec::new(),
        envs: Vec::new(),
        stdout: None,
        stderr: stage.path().join("true.err"),
    };
    let args: Vec<String> = bwrap_args(&stage, &command)
        .expect("bwrap args")
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    for file in &host_files {
        let file = file.display().to_string();
        assert!(
            args.windows(3)
                .any(|w| w[0] == "--ro-bind" && w[1] == "/dev/null" && w[2] == file),
            "host {file} is not masked: {args:?}"
        );
    }
}

/// The reference checkpoint output capture is host-side and descriptor-relative: a
/// symlinked output (leaf or directory component) is an error, never followed; an absent output
/// is `None`.
#[cfg(unix)]
#[test]
fn w2_followup_reference_checkpoint_capture_refuses_symlinks() {
    use std::os::unix::fs::symlink;
    let stage = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    fs::write(outside.path().join("secret.csv"), b"secret\n").unwrap();
    fs::create_dir(stage.path().join("out")).unwrap();
    fs::write(stage.path().join("out/table.csv"), b"a,b\n1,2\n").unwrap();
    symlink(
        outside.path().join("secret.csv"),
        stage.path().join("out/leaf.csv"),
    )
    .unwrap();
    symlink(outside.path(), stage.path().join("linked")).unwrap();
    let files: Vec<String> = [
        "out/table.csv",
        "out/leaf.csv",
        "linked/secret.csv",
        "out/missing.csv",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect();
    let captured = capture_stage_outputs(stage.path(), &files);
    assert_eq!(
        captured["out/table.csv"].as_ref().unwrap().as_deref(),
        Some(&b"a,b\n1,2\n"[..])
    );
    assert!(captured["out/leaf.csv"].is_err(), "{captured:?}");
    assert!(captured["linked/secret.csv"].is_err(), "{captured:?}");
    assert_eq!(captured["out/missing.csv"], Ok(None));
    // The capture handshake file names are nonce-scoped.
    assert_ne!(
        capture_request_filename("n1"),
        capture_request_filename("n2")
    );
    assert_ne!(capture_ack_filename("n1"), capture_request_filename("n1"));
}

/// Mata `stata()` / `_stata()` are recognized only OUTSIDE string literals, a macro
/// inside the command literal is rejected, and a pinned community ado's `findfile` must name an
/// exact STAGED companion file.
#[test]
fn w2_followup_mata_stata_literals_and_exact_staged_findfile_companions() {
    // (a) `stata(` inside an ordinary string literal is prose, not a call.
    for script in [
        "label var y \"stata(x)\"\n",
        "display \"call _stata(regress) later\"\n",
        "mata: printf(\"stata(x)\\n\")\n",
    ] {
        validate_do_script(script).unwrap_or_else(|err| panic!("{script:?} rejected: {err}"));
    }
    // (b) a macro expansion inside the `stata()` / `_stata()` command literal is rejected.
    for script in [
        "mata: stata(\"`cmd' regress\")\n",
        "mata: _stata(\"$cmd\")\n",
        "mata: stata(\"regress `y' x\")\n",
        "mata: rc = _stata(\"${cmd}\")\n",
    ] {
        let err = validate_do_script(script).expect_err(script);
        assert!(
            is_clean_room_violation(&err) && err.to_string().contains("macro"),
            "{script:?}: {err}"
        );
    }
    // A literal, macro-free command is still allowed.
    validate_do_script("mata: stata(\"display 1\")\n").expect("literal stata()");

    // (c) findfile of an UNSTAGED same-stem file fails; an exact staged companion passes.
    let body = b"program define comm_ff\n    cap findfile comm_ff.pref\nend\n".to_vec();
    let base = || {
        DiffCase::new(
            "w2_cr_findfile_staged",
            "adopath + \"ado\"\ncomm_ff\n* @OBSERVE\n",
        )
        .with_input_file("ado/comm_ff.ado", body.clone())
        .with_pinned_community_ado("ado/comm_ff.ado", sha256_hex(&body), "SSC pinned test")
    };
    let err = validate_case(&base()).expect_err("unstaged same-stem companion");
    assert!(is_clean_room_violation(&err), "{err}");
    validate_case(&base().with_input_file("ado/comm_ff.pref", b"pref\n".to_vec()))
        .expect("an exact staged companion is admitted");
    let err = validate_case(&base().with_input_file("ado/comm_ff_other.pref", b"x\n".to_vec()))
        .expect_err("a different staged file does not admit the target");
    assert!(is_clean_room_violation(&err), "{err}");
}

/// nested `do` / `run` / `include` targets are checked for BOTH engines: a dynamic leaf
/// is rejected unless it statically resolves to an admitted staged source, an undeclared target
/// is rejected unless opted in, and no writer may target an executable file.
#[test]
fn w2_followup_nested_scripts_are_static_declared_and_never_written() {
    for script in [
        "do \"`x'.do\"\n",
        "do secret.do\n",
        "run \"$helper\"\n",
        "include `inc'\n",
    ] {
        let case = DiffCase::new("w2_nested_dynamic", format!("{script}* @OBSERVE\n"));
        let err = validate_case(&case).expect_err(script);
        assert!(is_clean_room_violation(&err), "{script:?}: {err}");
    }
    // A statically resolvable dynamic name that lands on an admitted staged `.do` is fine.
    let helper = b"scalar w2_helper = 1\n".to_vec();
    let case = DiffCase::new(
        "w2_nested_static",
        "local f \"helper\"\ndo \"`f'.do\"\n* @OBSERVE\n",
    )
    .with_input_file("helper.do", helper.clone());
    validate_case(&case).expect("statically resolvable admitted target");
    // ... but not when the local is redefined at run time (gettoken / args).
    let case = DiffCase::new(
        "w2_nested_runtime",
        "gettoken f rest : 0\ndo \"`f'.do\"\n* @OBSERVE\n",
    )
    .with_input_file("helper.do", helper.clone());
    assert!(validate_case(&case).is_err());
    // The r(601) path needs an explicit opt-in, which may not name a staged file.
    let missing = DiffCase::new("w2_nested_missing", "capture do nosuch.do\n* @OBSERVE\n");
    assert!(validate_case(&missing).is_err());
    validate_case(&missing.clone().allow_missing_script("nosuch.do")).expect("opted in");
    let staged_opt_in = DiffCase::new("w2_nested_optin", "do helper.do\n* @OBSERVE\n")
        .with_input_file("helper.do", helper.clone())
        .allow_missing_script("helper.do");
    assert!(validate_case(&staged_opt_in).is_err());
    // No writer may target an executable source (or an opted-in missing script).
    for script in [
        "file open fh using \"gen.do\", write replace\n",
        "copy data.csv helper2.ado, replace\n",
        "outsheet using \"run_me.do\", replace\n",
        "log using \"x.do\", text replace\n",
        "filefilter a.txt b.mata, from(a) to(b)\n",
    ] {
        let case = DiffCase::new("w2_writer_exec", format!("{script}* @OBSERVE\n"));
        let err = validate_case(&case).expect_err(script);
        assert!(is_clean_room_violation(&err), "{script:?}: {err}");
    }
    let case = DiffCase::new(
        "w2_writer_missing",
        "file open fh using \"nosuch.do\", write replace\ncapture do nosuch.do\n* @OBSERVE\n",
    )
    .allow_missing_script("nosuch.do");
    assert!(
        validate_case(&case).is_err(),
        "a writer may not create the opted-in target"
    );
    // Ordinary data writers remain allowed.
    validate_case(&DiffCase::new(
        "w2_writer_data",
        "clear\nset obs 1\ngenerate x = 1\nexport delimited using \"out.csv\", replace\n* @OBSERVE\n",
    ))
    .expect("data writer");
}

/// Every host input is read ONCE into a verified snapshot and both engines are staged
/// from those in-memory bytes: mutating the host file after materialization cannot make the
/// engines see different bytes.
#[test]
fn w2_followup_verified_input_snapshot_is_immune_to_host_mutation() {
    let host = tempfile::tempdir().unwrap();
    let path = host.path().join("data.csv");
    fs::write(&path, b"x\n1\n").unwrap();
    let case = DiffCase::new(
        "w2_snapshot",
        "import delimited using \"data.csv\", clear\n* @OBSERVE\n",
    )
    .with_host_input_file("data.csv", &path);
    let snapshot = VerifiedInputSnapshot::materialize(&case).unwrap();
    fs::write(&path, b"x\n999\n").unwrap();
    let verified = snapshot.case();
    assert!(verified.host_input_files.is_empty());
    assert_eq!(verified.input_files["data.csv"], b"x\n1\n");
    assert_eq!(snapshot.digests()["data.csv"], sha256_hex(b"x\n1\n"));
    // Both engines' stages are written from the snapshot's bytes.
    for _engine in 0..2 {
        let mut stage = Stage::new().unwrap();
        stage.stage_inputs(verified).unwrap();
        assert_eq!(fs::read(stage.path().join("data.csv")).unwrap(), b"x\n1\n");
    }
    // A symlinked host input is refused at materialization.
    #[cfg(unix)]
    {
        let link = host.path().join("link.csv");
        let real = host.path().join("real.csv");
        fs::write(&real, b"x\n2\n").unwrap();
        std::os::unix::fs::symlink(&real, &link).unwrap();
        let case = DiffCase::new(
            "w2_snapshot_link",
            "import delimited using \"data.csv\", clear\n* @OBSERVE\n",
        )
        .with_host_input_file("data.csv", &link);
        assert!(VerifiedInputSnapshot::materialize(&case).is_err());
    }
}

/// The single-observation APIs validate the case and require EXACTLY one checkpoint: a
/// two-marker case fails both, even with two identical observations.
#[test]
fn w2_followup_single_observation_apis_require_exactly_one_checkpoint() {
    let two = DiffCase::new(
        "w2_two_markers",
        "display 1\n* @OBSERVE\ndisplay 2\n* @OBSERVE\n",
    );
    let obs = CapturedObservation::empty_completed(0);
    let report = compare_observations(&two, &obs, &obs).expect_err("two markers");
    assert!(report.to_string().contains("exactly one"), "{report}");
    let stage = tempfile::tempdir().unwrap();
    let err = rustata_stata_test::parse_captured_artifacts(
        stage.path(),
        "nonce",
        &two,
        "",
        false,
        "test",
    )
    .expect_err("two markers");
    assert!(err.to_string().contains("exactly one"), "{err}");
    // An invalid case is rejected by validation first.
    let bad = DiffCase::new("bad id with spaces", "display 1\n* @OBSERVE\n");
    assert!(compare_observations(&bad, &obs, &obs).is_err());
    // The one-marker case still compares.
    let one = DiffCase::new("w2_one_marker", "display 1\n* @OBSERVE\n");
    compare_observations(&one, &obs, &obs).expect("one marker");
}

/// `date1904` is read by real XML attribute parsing (whitespace around `=`, either
/// quote, namespace prefixes), so `<workbookPr date1904 = "1" />` is detected.
#[test]
fn w2_followup_xlsx_date1904_attribute_parsing() {
    use rustata_stata_test::compare::workbook_xml_uses_1904;
    for (xml, expected) in [
        ("<workbook><workbookPr date1904 = \"1\" /></workbook>", true),
        (
            "<workbook><workbookPr\n  date1904='true'/></workbook>",
            true,
        ),
        (
            "<x:workbook xmlns:x=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><x:workbookPr date1904=\"1\"/></x:workbook>",
            true,
        ),
        // A prefixed attribute is never the SpreadsheetML `date1904`.
        (
            "<x:workbook xmlns:x=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\"><x:workbookPr x:date1904=\"1\"/></x:workbook>",
            false,
        ),
        ("<workbook><workbookPr date1904=\"0\"/></workbook>", false),
        (
            "<workbook><workbookPr defaultThemeVersion=\"1\"/></workbook>",
            false,
        ),
        (
            "<workbook><!-- <workbookPr date1904=\"1\"/> --><workbookPr/></workbook>",
            false,
        ),
        (
            "<workbook><other date1904=\"1\"/><workbookPr/></workbook>",
            false,
        ),
        (
            "<workbook><workbookPr title=\"a>b\" date1904 =\t'1'/></workbook>",
            true,
        ),
    ] {
        assert_eq!(workbook_xml_uses_1904(xml).unwrap(), expected, "{xml}");
    }
}

/// CSV / table numbers are compared as EXACT decimals before any f64 rounding:
/// `9007199254740993` differs from `9007199254740992.0` and `9.007199254740992e15` at zero
/// tolerance AND at 1e-6, while equal decimals in different spellings match.
#[test]
fn w2_followup_exact_decimal_parsing_in_csv_and_tables() {
    use rustata_stata_test::compare::{ExactDecimal, compare_numeric_literal_strings};
    for other in [
        "9007199254740992.0",
        "9.007199254740992e15",
        "9007199254740992",
    ] {
        for (abs, rel) in [(0.0, 0.0), (1e-6, 1e-6), (0.0, 1e-6)] {
            assert!(
                compare_numeric_literal_strings("9007199254740993", other, abs, rel).is_err(),
                "{other} at ({abs}, {rel})"
            );
        }
    }
    for (a, b) in [
        ("9007199254740992", "9007199254740992.0"),
        ("9007199254740992", "9.007199254740992e15"),
        ("1.50", "1.5"),
        ("-0.0", "0"),
        ("+12e-1", "1.2"),
    ] {
        compare_numeric_literal_strings(a, b, 0.0, 0.0).unwrap_or_else(|e| panic!("{a} {b}: {e}"));
    }
    // Zero tolerance is exact: two decimals that round to the same f64 still differ.
    assert!(compare_numeric_literal_strings("0.1", "0.10000000000000000001", 0.0, 0.0).is_err());
    // Within tolerance the EXACT difference is used.
    compare_numeric_literal_strings("1.000001", "1.0000015", 1e-6, 0.0).expect("within");
    assert!(compare_numeric_literal_strings("1.000001", "1.000004", 1e-6, 0.0).is_err());
    assert_eq!(
        ExactDecimal::parse("9.007199254740992e15"),
        ExactDecimal::parse("9007199254740992.000")
    );

    let case = DiffCase::new("w2_exact_decimal", "display 1\n* @OBSERVE\n");
    for tol in [0.0, 1e-6] {
        let case = case.clone().tolerances(tol, tol);
        for other in ["9007199254740992.0", "9.007199254740992e15"] {
            let mut mismatches = Vec::new();
            compare_csv_bytes(
                &case,
                "o.csv",
                b"id,v\n1,9007199254740993\n",
                format!("id,v\n1,{other}\n").as_bytes(),
                &mut mismatches,
            )
            .unwrap();
            assert_eq!(mismatches.len(), 1, "csv {other} at {tol}: {mismatches:?}");
            let mut mismatches = Vec::new();
            compare_text_table_bytes(
                &case,
                "o.txt",
                b"N = 9007199254740993\n",
                format!("N = {other}\n").as_bytes(),
                OutputDecoder::TextTable,
                &mut mismatches,
            )
            .unwrap();
            assert_eq!(
                mismatches.len(),
                1,
                "table {other} at {tol}: {mismatches:?}"
            );
        }
    }
}

/// P1: `|a - b| <= abs_tol + rel_tol * max(|a|, |b|)` is decided EXACTLY, with
/// the f64 tolerances converted to their exact decimal values: no step rounds through an f64
/// that could absorb a sub-ulp difference, underflow to zero or overflow to infinity.
#[test]
fn w2_review4_numeric_tolerance_check_is_exact() {
    use rustata_stata_test::compare::{
        ExactDecimal, compare_numeric_literal_strings, exact_within,
    };
    let min_subnormal = f64::from_bits(1);
    // 1 + 10^-323: the difference is twice the smallest subnormal tolerance.
    let one_plus = |tail: &str| format!("1.{}{tail}", "0".repeat(322));
    assert!(
        compare_numeric_literal_strings("1", &one_plus("1"), min_subnormal, 0.0).is_err(),
        "1 vs 1 + 1e-323 at abs = 4.94e-324 must fail"
    );
    // 1 + 4e-324 is within the exact 4.940656458...e-324.
    compare_numeric_literal_strings("1", &format!("1.{}4", "0".repeat(323)), min_subnormal, 0.0)
        .expect("1 vs 1 + 4e-324 at abs = 4.94e-324");
    // ... but 1 + 5e-324 is not (5e-324 > 4.9406564584124654e-324 exactly).
    assert!(
        compare_numeric_literal_strings(
            "1",
            &format!("1.{}5", "0".repeat(323)),
            min_subnormal,
            0.0
        )
        .is_err()
    );
    // Below the f64 range (both literals are the f64 0.0).
    assert!(compare_numeric_literal_strings("1e-400", "2e-400", 0.0, 1e-6).is_err());
    compare_numeric_literal_strings("1e-400", "1.0000001e-400", 0.0, 1e-6)
        .expect("1e-400 within rel 1e-6");
    let huge = "99999999999999999999";
    assert!(
        compare_numeric_literal_strings(&format!("1e-{huge}"), &format!("2e-{huge}"), 0.0, 1e-6)
            .is_err()
    );
    compare_numeric_literal_strings(
        &format!("1e-{huge}"),
        &format!("1.0000001e-{huge}"),
        0.0,
        1e-6,
    )
    .expect("tiny literals within rel 1e-6");
    // An absolute tolerance far above both tiny values admits them.
    compare_numeric_literal_strings(&format!("1e-{huge}"), &format!("2e-{huge}"), 1e-300, 0.0)
        .expect("tiny literals within abs 1e-300");
    // Above the f64 range (both literals are the f64 inf).
    assert!(compare_numeric_literal_strings("1e400", "2e400", 0.0, 1e-6).is_err());
    compare_numeric_literal_strings("1e400", "1.0000001e400", 0.0, 1e-6)
        .expect("1e400 within rel 1e-6");
    assert!(
        compare_numeric_literal_strings(
            &format!("1e{huge}"),
            &format!("1.00001e{huge}"),
            0.0,
            1e-6
        )
        .is_err()
    );
    // Exact boundary: |diff| == bound passes, one digit beyond fails.
    compare_numeric_literal_strings("1", "1.5", 0.25, 0.25).expect("0.5 <= 0.25 + 0.25 * 1.5");
    compare_numeric_literal_strings("0.5", "0.25", 0.0, 0.5).expect("0.25 <= 0.5 * 0.5");
    assert!(compare_numeric_literal_strings("0.5", "0.2499999999999999999999", 0.0, 0.5).is_err());
    // Infinite tolerance admits everything; NaN tolerance only equal values.
    let a = ExactDecimal::parse("1").unwrap();
    let b = ExactDecimal::parse(&format!("1e{huge}")).unwrap();
    assert!(exact_within(&a, &b, f64::INFINITY, 0.0));
    assert!(!exact_within(&a, &b, f64::NAN, 0.0));
    assert!(exact_within(&a, &a, f64::NAN, f64::NAN));
    // Exact f64 conversion of the tolerance (all 751 digits of the smallest subnormal).
    let exact = ExactDecimal::from_f64(min_subnormal).unwrap();
    assert_eq!(exact.digits.len(), 751);
    assert!(
        exact
            .canonical()
            .starts_with("4.9406564584124654417656879286822137236505980261432476442558")
    );
    assert!(exact.canonical().ends_with("e-324"));
}

/// P0 #8 (a): a payload together with its manifest pin added in commit N-1 and both deleted in
/// commit N is still rejected (the manifests of EVERY inspected commit are loaded).
#[test]
fn w2_followup_pre_push_guard_loads_manifests_of_every_commit() {
    let g = guard_repo();
    let manifest_rel = "tests/replication_bundles/manifest.json";
    let original = fs::read(g.path().join(manifest_rel)).unwrap();
    let payload: &[u8] = b"w2 follow-up transient payload\nid,v\n7,8\n";
    let mut manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
    manifest["workflows"][0]["input_files"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"path": "data/second.csv", "sha256": sha256_hex(payload)}));
    write_rel(
        g.path(),
        manifest_rel,
        serde_json::to_string_pretty(&manifest).unwrap().as_bytes(),
    );
    write_rel(g.path(), "notes/second.bin", payload);
    let leak = commit_all(g.path(), "payload + pin");
    write_rel(g.path(), manifest_rel, &original);
    fs::remove_file(g.path().join("notes/second.bin")).unwrap();
    let tip = commit_all(g.path(), "drop payload + pin");
    let tip_manifest = scratch_git(g.path(), &["show", &format!("{tip}:{manifest_rel}")]);
    assert!(
        !tip_manifest.contains(&sha256_hex(payload)),
        "tip lost the pin"
    );
    let (ok, out) = run_guard(g.path(), Some(&g.push_line(&tip)), &[]);
    assert!(!ok, "payload pinned only in N-1 must still fail: {out}");
    assert!(
        out.contains("notes/second.bin") && out.contains(&leak[..12]),
        "{out}"
    );
}

/// for a NEW remote ref the guard excludes only commits already on the
/// DESTINATION remote. An intermediate commit carrying a payload + its pin that is already on
/// `refs/remotes/other/main` (an unrelated remote) but not on `dest` is still caught when a new
/// branch is pushed to `dest`; it is excluded only when pushing to `other` itself, and a URL /
/// unknown destination inspects every commit reachable from the tip.
#[test]
fn w2_review3_pre_push_guard_scopes_new_ref_exclusions_to_the_destination_remote() {
    let g = guard_repo();
    // A second, unrelated remote `other` and the destination `dest`, both holding the base.
    let other = tempfile::tempdir().unwrap();
    let dest = tempfile::tempdir().unwrap();
    for (name, dir) in [("other", &other), ("dest", &dest)] {
        scratch_git(dir.path(), &["init", "-q", "--bare"]);
        let url = dir.path().display().to_string();
        scratch_git(g.path(), &["remote", "add", name, &url]);
        scratch_git(g.path(), &["push", "-q", name, "HEAD:refs/heads/main"]);
        scratch_git(g.path(), &["fetch", "-q", name]);
    }
    // Commit N-1: a new payload together with its only pin; pushed to `other` ONLY.
    let manifest_rel = "tests/replication_bundles/manifest.json";
    let original = fs::read(g.path().join(manifest_rel)).unwrap();
    let payload: &[u8] = b"w2 review3 payload on another remote\nid,v\n9,10\n";
    let mut manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
    manifest["workflows"][0]["input_files"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"path": "data/third.csv", "sha256": sha256_hex(payload)}));
    write_rel(
        g.path(),
        manifest_rel,
        serde_json::to_string_pretty(&manifest).unwrap().as_bytes(),
    );
    write_rel(g.path(), "notes/third.bin", payload);
    let leak = commit_all(g.path(), "payload + pin");
    scratch_git(g.path(), &["push", "-q", "other", "HEAD:refs/heads/main"]);
    scratch_git(g.path(), &["fetch", "-q", "other"]);
    assert_eq!(
        scratch_git(g.path(), &["rev-parse", "refs/remotes/other/main"]),
        leak
    );
    // Commit N: payload and pin removed again; the tip is clean.
    write_rel(g.path(), manifest_rel, &original);
    fs::remove_file(g.path().join("notes/third.bin")).unwrap();
    let tip = commit_all(g.path(), "drop payload + pin");
    let zero = "0".repeat(40);
    let new_branch = format!("refs/heads/feature {tip} refs/heads/feature {zero}\n");

    // Pushing the new branch to `dest`: the intermediate commit is NOT on dest, so it is
    // inspected (and caught) although `other` already has it.
    for args in [&["--remote", "dest"][..], &["dest", "file:///dest.git"][..]] {
        let (ok, out) = run_guard_args(g.path(), args, Some(&new_branch), &[]);
        assert!(
            !ok,
            "{args:?}: intermediate commit on another remote must be caught: {out}"
        );
        assert!(
            out.contains("notes/third.bin") && out.contains(&leak[..12]),
            "{args:?}: {out}"
        );
        assert!(out.contains("tracking ref(s) of remote 'dest'"), "{out}");
    }
    // An unknown destination (a URL push, or no remote at all) excludes nothing.
    for args in [
        &["--remote", "file:///somewhere/else.git"][..],
        &["--remote", ""][..],
        &[][..],
    ] {
        let (ok, out) = run_guard_args(g.path(), args, Some(&new_branch), &[]);
        assert!(!ok && out.contains("notes/third.bin"), "{args:?}: {out}");
        assert!(out.contains("new refs exclude nothing"), "{args:?}: {out}");
    }
    // Pushing to `other` itself: the commit is already there and is legitimately excluded.
    let (ok, out) = run_guard_args(g.path(), &["--remote", "other"], Some(&new_branch), &[]);
    assert!(ok, "{out}");
    assert!(out.contains("inspected 1 commit(s)"), "{out}");
}

/// The destination's tracking refs are isolated EXACTLY. With remotes
/// `team` and `team/archive`, a forbidden intermediate commit (payload + its only pin) that
/// exists only on `team/archive` (`refs/remotes/team/archive/main`, which a
/// `refs/remotes/team/*` glob would claim for `team`) is still caught when a new branch is
/// pushed to `team`; likewise for a commit on a remote whose fetch refspec writes into
/// `team`'s namespace. A tracking ref two remotes' refspecs could have written is ambiguous
/// and excluded for both (inspected, never skipped); pushing to an unambiguous remote that
/// really has the commit (`solo`) excludes it.
#[test]
fn w2_review4_pre_push_guard_isolates_remote_names_exactly() {
    let g = guard_repo();
    let team = tempfile::tempdir().unwrap();
    let archive = tempfile::tempdir().unwrap();
    let sneaky = tempfile::tempdir().unwrap();
    let solo = tempfile::tempdir().unwrap();
    for (name, dir) in [
        ("team", &team),
        ("team/archive", &archive),
        ("sneaky", &sneaky),
        ("solo", &solo),
    ] {
        scratch_git(dir.path(), &["init", "-q", "--bare"]);
        let url = dir.path().display().to_string();
        // `git remote add` refuses `team/archive` next to `team`, but such a remote can still
        // be configured directly (and fetches into `refs/remotes/team/archive/*`).
        scratch_git(g.path(), &["config", &format!("remote.{name}.url"), &url]);
        scratch_git(
            g.path(),
            &[
                "config",
                &format!("remote.{name}.fetch"),
                &format!("+refs/heads/*:refs/remotes/{name}/*"),
            ],
        );
    }
    let remotes = scratch_git(g.path(), &["remote"]);
    assert!(
        remotes.lines().any(|r| r == "team") && remotes.lines().any(|r| r == "team/archive"),
        "{remotes}"
    );
    // `sneaky` fetches into `team`'s namespace.
    scratch_git(
        g.path(),
        &[
            "config",
            "--replace-all",
            "remote.sneaky.fetch",
            "+refs/heads/*:refs/remotes/team/sneaky/*",
        ],
    );
    for name in ["team", "team/archive", "sneaky", "solo"] {
        scratch_git(g.path(), &["push", "-q", name, "HEAD:refs/heads/main"]);
        scratch_git(g.path(), &["fetch", "-q", name]);
    }
    // Commit N-1: a payload with its only pin, pushed to `team/archive`, `sneaky` and `solo`
    // ONLY.
    let manifest_rel = "tests/replication_bundles/manifest.json";
    let original = fs::read(g.path().join(manifest_rel)).unwrap();
    let payload: &[u8] = b"w2 review4 payload on a prefixed remote\nid,v\n7,8\n";
    let mut manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
    manifest["workflows"][0]["input_files"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"path": "data/fourth.csv", "sha256": sha256_hex(payload)}));
    write_rel(
        g.path(),
        manifest_rel,
        serde_json::to_string_pretty(&manifest).unwrap().as_bytes(),
    );
    write_rel(g.path(), "notes/fourth.bin", payload);
    let leak = commit_all(g.path(), "payload + pin");
    for name in ["team/archive", "sneaky", "solo"] {
        scratch_git(g.path(), &["push", "-q", name, "HEAD:refs/heads/main"]);
        scratch_git(g.path(), &["fetch", "-q", name]);
    }
    assert_eq!(
        scratch_git(g.path(), &["rev-parse", "refs/remotes/team/archive/main"]),
        leak
    );
    assert_eq!(
        scratch_git(g.path(), &["rev-parse", "refs/remotes/team/sneaky/main"]),
        leak
    );
    assert_ne!(
        scratch_git(g.path(), &["rev-parse", "refs/remotes/team/main"]),
        leak
    );
    // Commit N: payload and pin removed again; the tip is clean.
    write_rel(g.path(), manifest_rel, &original);
    fs::remove_file(g.path().join("notes/fourth.bin")).unwrap();
    let tip = commit_all(g.path(), "drop payload + pin");
    let zero = "0".repeat(40);
    let new_branch = format!("refs/heads/feature {tip} refs/heads/feature {zero}\n");

    // A new branch to `team`: only `refs/remotes/team/main` is excluded, so the commit that is
    // only on `team/archive` / `sneaky` is inspected and caught.
    for args in [&["--remote", "team"][..], &["team", "file:///team.git"][..]] {
        let (ok, out) = run_guard_args(g.path(), args, Some(&new_branch), &[]);
        assert!(
            !ok,
            "{args:?}: a commit only on `team/archive` must be caught: {out}"
        );
        assert!(
            out.contains("notes/fourth.bin") && out.contains(&leak[..12]),
            "{args:?}: {out}"
        );
        assert!(
            out.contains("tracking ref(s) of remote 'team'"),
            "{args:?}: {out}"
        );
    }
    // `refs/remotes/team/archive/main` also matches `team`'s refspec `refs/remotes/team/*`, and
    // `sneaky` maps outside its own `refs/remotes/sneaky/`: ambiguous, so nothing is excluded.
    for remote in ["team/archive", "sneaky"] {
        let (ok, out) = run_guard_args(g.path(), &["--remote", remote], Some(&new_branch), &[]);
        assert!(!ok && out.contains("notes/fourth.bin"), "{remote}: {out}");
        assert!(out.contains("new refs exclude nothing"), "{remote}: {out}");
    }
    // Pushing to `solo`, which unambiguously holds the commit: legitimately excluded.
    let (ok, out) = run_guard_args(g.path(), &["--remote", "solo"], Some(&new_branch), &[]);
    assert!(ok, "{out}");
    assert!(out.contains("inspected 1 commit(s)"), "{out}");
    assert!(out.contains("tracking ref(s) of remote 'solo'"), "{out}");
}

/// P0 #8 (b): a forbidden path fails the push BEFORE any blob is read (a `git` wrapper on PATH
/// traces every git invocation: no `cat-file` runs).
#[cfg(unix)]
#[test]
fn w2_followup_pre_push_guard_rejects_forbidden_paths_before_reading_blobs() {
    use std::os::unix::fs::PermissionsExt;
    let g = guard_repo();
    write_rel(
        g.path(),
        "vendor/regress.ado",
        b"program define regress\nend\n",
    );
    write_rel(g.path(), "notes/raw_copy.bin", GUARD_PAYLOAD);
    let tip = commit_all(g.path(), "forbidden path + payload");
    let real_git = String::from_utf8(
        Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    let wrap = tempfile::tempdir().unwrap();
    let trace = wrap.path().join("git.trace");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\nexec '{}' \"$@\"\n",
        trace.display(),
        real_git
    );
    let wrapper = wrap.path().join("git");
    fs::write(&wrapper, script).unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    let path_env = format!(
        "{}:{}",
        wrap.path().display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let (ok, out) = run_guard(
        g.path(),
        Some(&g.push_line(&tip)),
        &[("PATH", path_env.as_str())],
    );
    assert!(!ok, "{out}");
    assert!(
        out.contains("vendor/regress.ado") && out.contains("no blob content was read"),
        "{out}"
    );
    let calls = fs::read_to_string(&trace).unwrap_or_default();
    assert!(
        !calls.is_empty(),
        "the wrapper traced the guard's git calls"
    );
    assert!(
        !calls
            .lines()
            .any(|l| l.contains("cat-file") || l.starts_with("show")),
        "a blob was read before the forbidden path failed the push:\n{calls}"
    );
}

/// P0 #9 (guard): the metadata-string exemption is scoped to the tracked metadata files: a
/// golden that repeats a string the manifest records verbatim (with its digest) is rejected.
#[test]
fn w2_followup_pre_push_guard_scopes_metadata_exemption_to_metadata_files() {
    let g = guard_repo();
    let golden = serde_json::json!({"stdout": GUARD_RECORDED_LINE});
    write_rel(
        g.path(),
        "tests/differential/golden/w2_clean.json",
        golden.to_string().as_bytes(),
    );
    let tip = commit_all(g.path(), "golden repeats a recorded line");
    let (ok, out) = run_guard(g.path(), Some(&g.push_line(&tip)), &[]);
    assert!(!ok, "{out}");
    assert!(out.contains("w2_clean.json"), "{out}");
}

/// A string the tracked manifest records verbatim together with its SHA-256 (a protected
/// digest), read from the metadata at run time.
fn recorded_manifest_string() -> Option<String> {
    let manifest: serde_json::Value = serde_json::from_str(
        &fs::read_to_string(repo_root().join("tests/replication_bundles/manifest.json")).ok()?,
    )
    .ok()?;
    manifest["workflows"].as_array()?.iter().find_map(|w| {
        let norm = w.get("root_normalization")?;
        let line = norm.get("original_line")?.as_str()?;
        (norm.get("original_line_sha256")?.as_str()? == sha256_hex(line.as_bytes()))
            .then(|| line.to_string())
    })
}

/// The corpus / pinned-payload guard plus structured content inspection run at EVERY
/// golden write entry point (GoldenStore::save / save_observation / save_run and the lib.rs
/// run writer); a recorded metadata string is no longer exempt in a golden.
#[test]
fn w2_followup_every_golden_writer_enforces_the_payload_guard() {
    let Some(line) = recorded_manifest_string() else {
        panic!("manifest.json records no root-normalization line with its digest");
    };
    let store_dir = tempfile::tempdir().unwrap();
    let store = GoldenStore::new(store_dir.path());
    let case = DiffCase::new("w2_golden_guard", "display 1\n* @OBSERVE\n");
    let mut leaky = CapturedObservation::empty_completed(0);
    leaky.stdout = line.clone();
    let clean = CapturedObservation::empty_completed(0);

    let err = store
        .save(&rustata_stata_test::GoldenSnapshot::new(
            &case.case_id,
            "stata-se",
            leaky.clone(),
        ))
        .expect_err("GoldenStore::save inspects content");
    assert!(err.to_string().contains("pinned"), "{err}");
    assert!(store.save_observation(&case, "stata-se", &leaky).is_err());
    let run = CapturedRun {
        checkpoints: vec![leaky.clone()],
        eof_rc: 0,
        eof_completed: true,
        eof_diagnostic: None,
        execution_trace: Vec::new(),
        confinement: None,
    };
    assert!(store.save_run(&case, "stata-se", &run).is_err());
    assert!(rustata_stata_test::save_run_golden(&store, &case.case_id, "stata-se", &run).is_err());
    let mut diag_run = run.clone();
    diag_run.checkpoints = vec![clean.clone()];
    diag_run.eof_diagnostic = Some(line.clone());
    assert!(
        rustata_stata_test::save_run_golden(&store, &case.case_id, "stata-se", &diag_run).is_err(),
        "any string field is inspected"
    );
    // Output bytes that hash to a pinned digest are refused too.
    let mut bytes_obs = clean.clone();
    bytes_obs
        .output_files
        .insert("o.txt".to_string(), line.as_bytes().to_vec());
    assert!(
        store
            .save_observation(&case, "stata-se", &bytes_obs)
            .is_err()
    );
    // A corpus workflow identity is never recorded, even with clean content.
    let corpus_id = rustata_stata_test::bundles::load_frozen()
        .unwrap()
        .candidates
        .first()
        .unwrap()
        .workflow_id
        .clone();
    if rustata_stata_test::bundles::validate_safe_relative_path(&corpus_id).is_ok() {
        let snapshot =
            rustata_stata_test::GoldenSnapshot::new(&corpus_id, "stata-se", clean.clone());
        assert!(store.save(&snapshot).is_err());
    }
    assert!(
        store
            .save_observation(&case.clone().corpus_workflow(true), "stata-se", &clean)
            .is_err()
    );
    // Clean goldens still persist.
    store.save_observation(&case, "stata-se", &clean).unwrap();
    let mut clean_run = run.clone();
    clean_run.checkpoints = vec![clean];
    store.save_run(&case, "stata-se", &clean_run).unwrap();
}

// ---------------------------------------------------------------------------------------------
// Final P0 / P1 findings
// ---------------------------------------------------------------------------------------------

/// a declared input's suffix and source pin are checked BEFORE its host file
/// is opened, so a forbidden compiled `.mlib` or an unpinned `.ado` host fixture is rejected as
/// such even when the host path is missing or unreadable (it is never opened at all).
#[test]
fn w2_review3_suffix_and_pin_are_checked_before_host_fixtures_are_opened() {
    use std::os::unix::fs::PermissionsExt;
    let host = tempfile::tempdir().unwrap();
    let missing = host.path().join("no-such-dir");
    let unreadable = |name: &str| {
        let path = host.path().join(name);
        fs::write(&path, b"x\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        path
    };
    let locked_mlib = unreadable("locked.mlib");
    let locked_ado = unreadable("locked.ado");
    let locked_csv = unreadable("locked.csv");
    let script = "display 1\n* @OBSERVE\n";
    let check = |case: &DiffCase, needle: &str| {
        for (via, err) in [
            (
                "materialize",
                VerifiedInputSnapshot::materialize(case).unwrap_err(),
            ),
            ("validate_case", validate_case(case).unwrap_err()),
        ] {
            let text = err.to_string();
            assert!(is_clean_room_violation(&err), "{via}: {text}");
            assert!(text.contains(needle), "{via}: expected {needle:?}: {text}");
        }
    };
    for host_path in [missing.join("w2.mlib"), locked_mlib.clone()] {
        let case =
            DiffCase::new("w2_r3_mlib", script).with_host_input_file("lib/lw2.mlib", &host_path);
        check(&case, "compiled/native fixture `lib/lw2.mlib`");
        assert!(
            !validate_case(&case)
                .unwrap_err()
                .to_string()
                .contains("unreadable"),
            "the host file must never be opened"
        );
    }
    for host_path in [missing.join("w2tool.ado"), locked_ado.clone()] {
        let case =
            DiffCase::new("w2_r3_ado", script).with_host_input_file("ado/w2tool.ado", &host_path);
        check(&case, "unless pinned");
        assert!(
            !validate_case(&case)
                .unwrap_err()
                .to_string()
                .contains("unreadable"),
            "the host file must never be opened"
        );
    }
    // A pinned `.ado` passes the precheck, so its missing / unreadable host file is reported.
    for host_path in [missing.join("w2tool.ado"), locked_ado] {
        let case = DiffCase::new("w2_r3_ado_pinned", script)
            .with_host_input_file("ado/w2tool.ado", &host_path)
            .with_pinned_source("ado/w2tool.ado", sha256_hex(b"x\n"), W2TOOL_PROVENANCE);
        check(&case, "unreadable");
    }
    // Control: an ordinary data fixture is opened and its unreadability is the error.
    for host_path in [missing.join("data.csv"), locked_csv] {
        let case = DiffCase::new("w2_r3_csv", script).with_host_input_file("data.csv", &host_path);
        check(&case, "unreadable");
    }
    // An inline compiled fixture is rejected by the same precheck.
    let case = DiffCase::new("w2_r3_inline_mlib", script)
        .with_input_file("lib/lw2.mlib", b"\0\x01binary".to_vec());
    check(&case, "compiled/native fixture");
}

/// nested `do` / `run` / `include` targets resolve EXACTLY against the tracked
/// working directory (lexically, from the staging root through every `cd`, into and out of
/// nested scripts); there is no suffix matching.
#[test]
fn w2_review3_nested_targets_resolve_exactly_against_the_working_directory() {
    let body = b"scalar w2_sub = 1\n".to_vec();
    let case = |id: &str, script: &str, files: &[(&str, &[u8])]| {
        let mut case = DiffCase::new(id, format!("{script}* @OBSERVE\n"));
        for (rel, bytes) in files {
            case = case.with_input_file(*rel, bytes.to_vec());
        }
        case
    };
    let rejected = |case: DiffCase| {
        let err = validate_case(&case).expect_err(&case.do_script);
        assert!(is_clean_room_violation(&err), "{}: {err}", case.do_script);
        err.to_string()
    };
    let admitted = |case: DiffCase| {
        validate_case(&case).unwrap_or_else(|err| panic!("{}: {err}", case.do_script));
    };
    // (a) `sub.do` from the root does NOT match `nested/sub.do`.
    let err = rejected(case("w2_r3_a", "do sub.do\n", &[("nested/sub.do", &body)]));
    assert!(err.contains("sub.do"), "{err}");
    // (b) after `cd nested`, `do sub.do` is exactly `nested/sub.do` (any spelling of the cd).
    admitted(case(
        "w2_r3_b",
        "cd nested\ndo sub.do\n",
        &[("nested/sub.do", &body)],
    ));
    admitted(case(
        "w2_r3_b2",
        "cd \"./nested/\"\nrun sub.do\ncd ..\ninclude top.do\nchdir nested\ndo \"./sub\"\n",
        &[("nested/sub.do", &body), ("top.do", &body)],
    ));
    // ... and `cd nested` does not admit a root-level `sub.do`.
    rejected(case(
        "w2_r3_b3",
        "cd nested\ndo sub.do\n",
        &[("sub.do", &body)],
    ));
    // (c) `../sub.do` from the root escapes the staging root.
    rejected(case("w2_r3_c", "do ../sub.do\n", &[("sub.do", &body)]));
    rejected(case(
        "w2_r3_c2",
        "do ../other_dir/secret.do\n",
        &[("other_dir/secret.do", &body)],
    ));
    rejected(case(
        "w2_r3_c3",
        "cd nested\ndo ../../sub.do\n",
        &[("sub.do", &body), ("nested/sub.do", &body)],
    ));
    rejected(case("w2_r3_c4", "cd ..\ndo sub.do\n", &[("sub.do", &body)]));
    // (d) after `cd a/b`, `../c.do` is only `a/c.do`, never `other/c.do` (or any other c.do).
    admitted(case(
        "w2_r3_d",
        "cd a/b\ndo ../c.do\n",
        &[("a/c.do", &body)],
    ));
    rejected(case(
        "w2_r3_d2",
        "cd a/b\ndo ../c.do\n",
        &[("other/c.do", &body)],
    ));
    rejected(case(
        "w2_r3_d3",
        "cd a/b\ndo ../c.do\n",
        &[("c.do", &body), ("a/b/c.do", &body), ("other/c.do", &body)],
    ));
    // A nested script's targets resolve against the CURRENT working directory, not the
    // nested script's own directory ...
    rejected(case(
        "w2_r3_cwd",
        "do nested/run.do\n",
        &[
            ("nested/run.do", b"do helper.do\n"),
            ("nested/helper.do", &body),
        ],
    ));
    admitted(case(
        "w2_r3_cwd2",
        "do nested/run.do\n",
        &[("nested/run.do", b"do helper.do\n"), ("helper.do", &body)],
    ));
    // ... and a `cd` inside a nested script persists after it returns.
    admitted(case(
        "w2_r3_cd_persist",
        "do setup.do\ndo sub.do\n",
        &[("setup.do", b"cd nested\n"), ("nested/sub.do", &body)],
    ));
    rejected(case(
        "w2_r3_cd_persist2",
        "do setup.do\ndo sub.do\n",
        &[("setup.do", b"cd nested\n"), ("sub.do", &body)],
    ));
    // A `capture cd` may or may not have happened: the target must resolve from BOTH dirs.
    rejected(case(
        "w2_r3_capture_cd",
        "capture cd nested\ndo sub.do\n",
        &[("nested/sub.do", &body)],
    ));
    admitted(case(
        "w2_r3_capture_cd2",
        "capture cd nested\ndo sub.do\n",
        &[("nested/sub.do", &body), ("sub.do", &body)],
    ));
}

/// The corpus / pinned-payload guards fail CLOSED when
/// `candidates_frozen.json` or `manifest.json` is missing, unreadable or malformed, and nothing
/// is written.
#[test]
fn w2_review3_golden_guards_fail_closed_on_missing_or_malformed_bundle_metadata() {
    use rustata_stata_test::{
        bundles::bundles_dir, guard_golden_persistence_in, inspect_golden_content_in,
        pinned_payload_digests_in, save_run_golden_with_metadata,
    };
    let real = bundles_dir();
    let frozen = fs::read(real.join("candidates_frozen.json")).unwrap();
    let manifest = fs::read(real.join("manifest.json")).unwrap();
    let case = DiffCase::new("w2_r3_meta", "display 1\n* @OBSERVE\n");
    let clean = CapturedObservation::empty_completed(0);
    let run = CapturedRun {
        checkpoints: vec![clean.clone()],
        eof_rc: 0,
        eof_completed: true,
        eof_diagnostic: None,
        execution_trace: Vec::new(),
        confinement: None,
    };
    let golden = serde_json::json!({"stdout": "ordinary output\n"});
    // Each file is deserialized as its own typed schema and must pin a
    // non-empty digest set and workflow set ON ITS OWN.
    let edited = |bytes: &[u8], edit: &dyn Fn(&mut serde_json::Value)| -> Vec<u8> {
        let mut value: serde_json::Value = serde_json::from_slice(bytes).unwrap();
        edit(&mut value);
        serde_json::to_vec(&value).unwrap()
    };
    let no_workflows = edited(&manifest, &|v| v["workflows"] = serde_json::json!([]));
    let no_candidates = edited(&frozen, &|v| v["candidates"] = serde_json::json!([]));
    let manifest_unknown = edited(&manifest, &|v| v["w2_unknown"] = serde_json::json!(1));
    let frozen_unknown = edited(&frozen, &|v| v["w2_unknown"] = serde_json::json!(1));
    type Variant<'a> = (&'a str, Option<&'a [u8]>, Option<&'a [u8]>);
    let variants: Vec<Variant<'_>> = vec![
        ("both missing", None, None),
        ("manifest missing", Some(&frozen), None),
        ("candidates missing", None, Some(&manifest)),
        ("malformed manifest", Some(&frozen), Some(b"{not json")),
        ("non-object candidates", Some(b"[]"), Some(&manifest)),
        ("empty manifest file", Some(&frozen), Some(b"")),
        ("`{}` manifest, real candidates", Some(&frozen), Some(b"{}")),
        (
            "real manifest, `{}` candidates",
            Some(b"{}"),
            Some(&manifest),
        ),
        (
            "manifest without workflows",
            Some(&frozen),
            Some(&no_workflows),
        ),
        (
            "candidates without candidates",
            Some(&no_candidates),
            Some(&manifest),
        ),
        (
            "manifest with an unknown field",
            Some(&frozen),
            Some(&manifest_unknown),
        ),
        (
            "candidates with an unknown field",
            Some(&frozen_unknown),
            Some(&manifest),
        ),
        ("candidates as the manifest", Some(&frozen), Some(&frozen)),
        (
            "manifest as the candidates",
            Some(&manifest),
            Some(&manifest),
        ),
    ];
    for (label, frozen_bytes, manifest_bytes) in variants {
        let meta = tempfile::tempdir().unwrap();
        if let Some(bytes) = frozen_bytes {
            fs::write(meta.path().join("candidates_frozen.json"), bytes).unwrap();
        }
        if let Some(bytes) = manifest_bytes {
            fs::write(meta.path().join("manifest.json"), bytes).unwrap();
        }
        let err = pinned_payload_digests_in(meta.path()).expect_err(label);
        assert!(is_clean_room_violation(&err), "{label}: {err}");
        let err = inspect_golden_content_in(meta.path(), &case.case_id, &golden).expect_err(label);
        assert!(is_clean_room_violation(&err), "{label}: {err}");
        let err = guard_golden_persistence_in(meta.path(), &case, &[&clean]).expect_err(label);
        assert!(is_clean_room_violation(&err), "{label}: {err}");
        let store_dir = tempfile::tempdir().unwrap();
        let store_root = store_dir.path().join("golden");
        let store = GoldenStore::new(&store_root);
        let err =
            save_run_golden_with_metadata(&store, meta.path(), &case.case_id, "stata-se", &run)
                .expect_err(label);
        assert!(is_clean_room_violation(&err), "{label}: {err}");
        assert!(
            !store_root.exists(),
            "{label}: nothing may be created before the metadata loads"
        );
    }
    // A metadata pair that pins no payload digest at all is refused too.
    let meta = tempfile::tempdir().unwrap();
    fs::write(meta.path().join("candidates_frozen.json"), b"{}").unwrap();
    fs::write(meta.path().join("manifest.json"), b"{}").unwrap();
    assert!(pinned_payload_digests_in(meta.path()).is_err());
    // Control: the real metadata loads and clean content passes every guard.
    assert!(!pinned_payload_digests_in(&real).unwrap().is_empty());
    inspect_golden_content_in(&real, &case.case_id, &golden).unwrap();
    guard_golden_persistence_in(&real, &case, &[&clean]).unwrap();
    let store_dir = tempfile::tempdir().unwrap();
    let store = GoldenStore::new(store_dir.path());
    let path =
        save_run_golden_with_metadata(&store, &real, &case.case_id, "stata-se", &run).unwrap();
    assert!(path.is_file());
}

/// The single-observation comparator holds a one-marker case to checkpoint 0's
/// expected `_rc` (`checkpoint_expected_rcs([198])`), not the case-level default of 0.
#[test]
fn w2_review3_compare_observations_uses_checkpoint_zero_expected_rc() {
    let case =
        DiffCase::new("w2_r3_ckpt_rc", "error 198\n* @OBSERVE\n").checkpoint_expected_rcs([198]);
    assert_eq!(case.expected_rc, 0);
    let error = CapturedObservation::empty_completed(198);
    let ok = CapturedObservation::empty_completed(0);
    compare_observations(&case, &error, &error).expect("rc 198 is checkpoint 0's expectation");
    let report = compare_observations(&case, &ok, &ok).expect_err("rc 0 must be rejected");
    assert!(report.to_string().contains("198"), "{report}");
    assert!(compare_observations(&case, &error, &ok).is_err());
    // Without the per-checkpoint expectation the case-level rc (0) still applies.
    let plain = DiffCase::new("w2_r3_ckpt_rc0", "display 1\n* @OBSERVE\n");
    compare_observations(&plain, &ok, &ok).unwrap();
    assert!(compare_observations(&plain, &error, &error).is_err());
}

/// A wrapper around the provisioned `rustata-cli` that runs `prep` (with `$stage` set to the
/// staging root: `__diff-capture --request <stage>/<file> ...`) before exec'ing the real CLI.
fn cli_wrapper(dir: &Path, name: &str, prep: &str) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let real = RustataEngine::new()
        .cli_binary()
        .expect("provision rustata-cli");
    let wrapper = dir.join(name);
    fs::write(
        &wrapper,
        format!(
            "#!/bin/bash\nset -e\nstage=\"$(dirname \"$3\")\"\n{prep}\nexec \"{}\" \"$@\"\n",
            real.display()
        ),
    )
    .unwrap();
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755)).unwrap();
    wrapper
}

/// a refused / failed output-artifact read recorded by `rustata-cli
/// __diff-capture` (symlink, non-regular file) is propagated: the Rustata engine fails with
/// `EngineFailure` even at an EXPECTED-error checkpoint, instead of reporting an absent output.
#[test]
fn w2_review3_refused_artifact_reads_fail_the_rustata_engine_at_expected_error_checkpoints() {
    let dir = tempfile::tempdir().unwrap();
    let symlinked = cli_wrapper(
        dir.path(),
        "cli-symlink",
        "ln -s /etc/hostname \"$stage/out.csv\"",
    );
    let directory = cli_wrapper(dir.path(), "cli-dir", "mkdir \"$stage/out.csv\"");
    let plain = cli_wrapper(dir.path(), "cli-plain", ":");
    let legacy = DiffCase::new("w2_r3_refusal", "error 198\n* @OBSERVE\n")
        .expected_rc(198)
        .capture_output_files(["out.csv"]);
    let per_checkpoint = DiffCase::workflow("w2_r3_refusal_wf", "error 198\n* @OBSERVE\n")
        .checkpoint_expected_rcs([198])
        .capture_output_files(["out.csv"]);
    for case in [&legacy, &per_checkpoint] {
        for wrapper in [&symlinked, &directory] {
            let engine = RustataEngine::with_cli_binary(wrapper);
            let err = engine
                .execute_run(case)
                .expect_err("refused read must fail");
            assert!(
                matches!(err, DifferentialError::EngineFailure { .. }),
                "{}: {err:?}",
                wrapper.display()
            );
            let text = err.to_string();
            assert!(
                text.contains("output capture refused") && text.contains("out.csv"),
                "{text}"
            );
            if !case.multi_checkpoint {
                let err = engine.execute(case).expect_err("refused read must fail");
                assert!(
                    matches!(err, DifferentialError::EngineFailure { .. }),
                    "{err:?}"
                );
            }
        }
        // Control: the same wrapper without the planted artifact reports the expected error
        // with the output simply absent.
        let run = RustataEngine::with_cli_binary(&plain)
            .execute_run(case)
            .unwrap_or_else(|err| panic!("control: {err}"));
        assert_eq!(run.checkpoints[0].observed_rc, 198);
        assert!(run.checkpoints[0].output_files.is_empty(), "{run:?}");
    }
}

/// `date1904` is read after XML entity / character-reference decoding, and only
/// as the UNPREFIXED attribute of the SpreadsheetML `<workbookPr>` element.
#[test]
fn w2_review3_xlsx_date1904_decodes_references_and_validates_namespaces() {
    use rustata_stata_test::compare::workbook_xml_uses_1904;
    const SML: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    const STRICT: &str = "http://purl.oclc.org/ooxml/spreadsheetml/main";
    for (xml, expected) in [
        (
            "<workbook><workbookPr date1904=\"&#49;\"/></workbook>".to_string(),
            true,
        ),
        (
            "<workbook><workbookPr date1904=\"&#x31;\"/></workbook>".to_string(),
            true,
        ),
        (
            "<workbook><workbookPr date1904='&#x74;rue'/></workbook>".to_string(),
            true,
        ),
        (
            "<workbook><workbookPr date1904=\"&#48;\"/></workbook>".to_string(),
            false,
        ),
        (
            format!("<workbook xmlns=\"{SML}\"><workbookPr date1904=\"1\"/></workbook>"),
            true,
        ),
        (
            format!("<s:workbook xmlns:s=\"{STRICT}\"><s:workbookPr date1904=\"1\"/></s:workbook>"),
            true,
        ),
        (
            format!(
                "<workbook xmlns=\"{SML}\"><workbookPr xmlns=\"urn:other\" date1904=\"1\"/></workbook>"
            ),
            false,
        ),
        (
            "<workbook xmlns=\"urn:other\"><workbookPr date1904=\"1\"/></workbook>".to_string(),
            false,
        ),
        // A vendor-prefixed attribute, and a vendor-namespaced element.
        (
            "<workbook><workbookPr vendor:date1904=\"1\"/></workbook>".to_string(),
            false,
        ),
        (
            "<workbook><vendor:workbookPr xmlns:vendor=\"urn:other\" date1904=\"1\"/></workbook>"
                .to_string(),
            false,
        ),
        (
            format!(
                "<workbook xmlns=\"{SML}\" xmlns:x14=\"urn:x14\"><workbookPr x14:date1904=\"1\"/></workbook>"
            ),
            false,
        ),
        // An ancestor's prefix binding is in scope; a closed sibling's is not.
        (
            format!(
                "<w:workbook xmlns:w=\"{SML}\"><w:sheets/><w:workbookPr date1904=\"1\"/></w:workbook>"
            ),
            true,
        ),
    ] {
        assert_eq!(workbook_xml_uses_1904(&xml), Ok(expected), "{xml}");
    }
    for xml in [
        "<workbook><workbookPr date1904=\"&bogus;\"/></workbook>",
        "<workbook><workbookPr date1904=\"&#49\"/></workbook>",
        "<v:workbook><v:workbookPr date1904=\"1\"/></v:workbook>",
        "<workbook><workbookPr date1904=\"1\" date1904=\"0\"/></workbook>",
        format!("<a xmlns:p=\"{SML}\"><b/></a><p:workbookPr date1904=\"1\"/>").as_str(),
    ] {
        assert!(workbook_xml_uses_1904(xml).is_err(), "{xml}");
    }
}

/// The exact-decimal tolerance comparison is subnormal-safe: literals below the
/// f64 range (`1e-400` parses to 0.0) are compared on their exact scaled values.
#[test]
fn w2_review3_exact_decimal_tolerance_is_subnormal_safe() {
    use rustata_stata_test::compare::compare_numeric_literal_strings;
    assert!(compare_numeric_literal_strings("1e-400", "2e-400", 0.0, 1e-6).is_err());
    compare_numeric_literal_strings("1e-400", "2e-400", 0.0, 0.6).expect("|diff| <= 0.6 * 2e-400");
    compare_numeric_literal_strings("1e-400", "1.0000001e-400", 0.0, 1e-6)
        .expect("relative diff 1e-7");
    assert!(compare_numeric_literal_strings("1e-400", "2e-400", 0.0, 0.0).is_err());
    compare_numeric_literal_strings("1e-400", "1.0e-400", 0.0, 0.0).expect("same decimal");
    // Absolute tolerance in the subnormal range, and literals beyond the f64 maximum.
    compare_numeric_literal_strings("1e-320", "2e-320", 1e-319, 0.0).expect("abs within");
    assert!(compare_numeric_literal_strings("1e-320", "2e-320", 1e-321, 0.0).is_err());
    assert!(compare_numeric_literal_strings("1e400", "2e400", 0.0, 1e-6).is_err());
    compare_numeric_literal_strings("1e400", "1.0000001e400", 0.0, 1e-6).expect("rel within");
}

/// P1 (live on both engines): `markout` with a chained TS operator AFTER a range
/// (`c.L(1/2)D.x#c.z` = `LD.x` and `L2D.x`) keeps 7 of 10 rows, and an empty operator range
/// (`c.L().x#c.z`) is r(198) with the mark variable untouched.
const MARK_CHAIN_SCRIPT: &str = "clear\nset obs 10\ngenerate t = _n\ngenerate x = _n * _n\ngenerate z = 1\nquietly tsset t\ngenerate byte m = 1\nmarkout m c.L(1/2)D.x#c.z\nquietly count if m == 1\nscalar w2_chain_kept = r(N)\ngenerate byte m1 = 1\nmarkout m1 c.LD.x#c.z c.L2D.x#c.z\nquietly count if m1 == 1\nscalar w2_explicit_kept = r(N)\ngenerate byte m2 = 1\ncapture markout m2 c.L().x#c.z\nscalar w2_empty_rc = _rc\nquietly count if m2 == 1\nscalar w2_empty_kept = r(N)\nquietly describe, short\nscalar w2_k = r(k)\n* @OBSERVE\n";

#[test]
fn w2_review3_markout_chained_ts_ops_after_ranges_and_empty_ranges() {
    let keys = [
        ("w2_chain_kept", 7.0),
        ("w2_explicit_kept", 7.0),
        ("w2_empty_rc", 198.0),
        ("w2_empty_kept", 10.0),
        ("w2_k", 6.0),
    ];
    let case = DiffCase::workflow("w2_r3_markout_chain", MARK_CHAIN_SCRIPT)
        .require_scalars(keys.iter().map(|(k, _)| scalar_key::scalar(k)));
    let mut runs = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert!(run.eof_completed, "{name}: {run:?}");
        for (key, expected) in keys {
            assert_eq!(
                run.checkpoints[0].scalars.get(&scalar_key::scalar(key)),
                Some(&ScalarValue::Float(expected)),
                "{name}: {key}"
            );
        }
        runs.push(run);
    }
    if let [rustata, stata] = runs.as_slice() {
        assert_run_parity(&case, stata, rustata).unwrap();
    }
}

// ---------------------------------------------------------------------------------------------
// Review #4
// ---------------------------------------------------------------------------------------------

/// BOTH the staging name AND the supplied host path are inspected before any
/// host fixture is opened. A host `.mlib` / `.log` / `.lic` / native library, an unpinned host
/// `.ado` / `.mata` / `.mo`, or any file inside a StataCorp installation is rejected even when
/// declared under an ordinary data staging name (`data.csv`), and even when it is unreadable
/// (`chmod 000`) or missing: the error is the eligibility refusal, never an open/read failure.
#[test]
fn w2_review4_host_path_is_checked_before_it_is_opened() {
    use std::os::unix::fs::PermissionsExt;
    let host = tempfile::tempdir().unwrap();
    let locked = |name: &str| {
        let path = host.path().join(name);
        fs::write(&path, b"x\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        path
    };
    let missing = host.path().join("no-such-dir");
    let script = "display 1\n* @OBSERVE\n";
    let refused = |case: &DiffCase, needle: &str| {
        for (via, err) in [
            (
                "materialize",
                VerifiedInputSnapshot::materialize(case).unwrap_err(),
            ),
            ("validate_case", validate_case(case).unwrap_err()),
        ] {
            let text = err.to_string();
            assert!(is_clean_room_violation(&err), "{via}: {text}");
            assert!(text.contains(needle), "{via}: expected {needle:?}: {text}");
            assert!(
                text.contains("never opened") && !text.contains("unreadable"),
                "{via}: the host path must be refused before it is opened: {text}"
            );
        }
    };
    // Forbidden compiled / native / log / licence host files under an ordinary data name (in
    // their own directory: a `stata.lic` marks its directory as a Stata installation).
    let bins = tempfile::tempdir().unwrap();
    let locked_bin = |name: &str| {
        let path = bins.path().join(name);
        fs::write(&path, b"x\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o000)).unwrap();
        path
    };
    let mut forbidden = vec![locked_bin("locked.mlib"), missing.join("absent.mlib")];
    for name in [
        "lib.so",
        "lib.DLL",
        "lib.dylib",
        "x.plugin",
        "A.class",
        "a.jar",
        "a.exe",
        "run.log",
        "site.LIC",
        "stata.lic",
        "stata.lic.bak",
    ] {
        forbidden.push(locked_bin(name));
    }
    for host_path in &forbidden {
        let case =
            DiffCase::new("w2_r4_host_bin", script).with_host_input_file("data.csv", host_path);
        refused(&case, "forbidden compiled/native/log/licence host file");
    }
    // Unpinned executable Stata host files under an ordinary data name.
    for host_path in [
        locked("w2tool.ado"),
        missing.join("w2tool.ado"),
        locked("lib.mata"),
        locked("lib.mo"),
    ] {
        let case =
            DiffCase::new("w2_r4_host_ado", script).with_host_input_file("data.csv", &host_path);
        refused(&case, "without a source pin");
    }
    // A host file inside a (fake) StataCorp installation is never opened, whatever its name.
    let install = host.path().join("fakestata");
    fs::create_dir_all(install.join("ado/plus/w")).unwrap();
    fs::write(install.join("stata.lic"), b"").unwrap();
    let inside = install.join("ado/plus/w/readme.csv");
    fs::write(&inside, b"a,b\n1,2\n").unwrap();
    for host_path in [inside.clone(), install.join("ado/plus/w/../w/readme.csv")] {
        let case =
            DiffCase::new("w2_r4_host_inst", script).with_host_input_file("data.csv", &host_path);
        refused(&case, "StataCorp installation");
    }
    let base_tree = host.path().join("x/ado/base/r");
    fs::create_dir_all(&base_tree).unwrap();
    fs::write(base_tree.join("regress.csv"), b"a\n").unwrap();
    let case = DiffCase::new("w2_r4_host_base", script)
        .with_host_input_file("data.csv", base_tree.join("regress.csv"));
    refused(&case, "StataCorp installation");

    // Control: with an explicit source pin on the staging name, a host `.ado` passes the
    // eligibility check and is opened (so its unreadability is the error) ...
    let case = DiffCase::new("w2_r4_host_pinned", script)
        .with_host_input_file("data.csv", locked("pinned.ado"))
        .with_pinned_source("data.csv", sha256_hex(b"x\n"), W2TOOL_PROVENANCE);
    let err = validate_case(&case).unwrap_err();
    assert!(err.to_string().contains("unreadable"), "{err}");
    // ... and an ordinary readable host data file outside any installation is admitted.
    let plain = host.path().join("plain.csv");
    fs::write(&plain, b"a,b\n1,2\n").unwrap();
    let case = DiffCase::new("w2_r4_host_ok", script).with_host_input_file("data.csv", &plain);
    validate_case(&case).unwrap();
    VerifiedInputSnapshot::materialize(&case).unwrap();
}

/// nested `do` / `run` / `include` targets are resolved against the SET of
/// working directories reachable along every control-flow path: `if 0` bodies are untaken,
/// `if 1` bodies taken, dynamic conditions merge `then ∪ else` (or `then ∪ before`), loops are a
/// fixed point over zero or more iterations, and EVERY reachable directory must resolve the
/// target to an admitted staged source.
#[test]
fn w2_review4_nested_targets_follow_control_flow_cd_dataflow() {
    let body = b"scalar w2_child = 1\n".to_vec();
    let case = |id: &str, script: &str, files: &[&str]| {
        let mut case = DiffCase::new(id, format!("{script}* @OBSERVE\n"));
        for rel in files {
            case = case.with_input_file(*rel, body.clone());
        }
        case
    };
    let admitted = |case: DiffCase| {
        validate_case(&case).unwrap_or_else(|err| panic!("{:?}: {err}", case.do_script));
    };
    let rejected = |case: DiffCase| {
        let err = validate_case(&case).expect_err(&case.do_script);
        assert!(is_clean_room_violation(&err), "{:?}: {err}", case.do_script);
        err.to_string()
    };
    // (a) `if 0 { cd sub }`: untaken, the directory is unchanged.
    for script in [
        "if 0 {\n    cd sub\n}\ndo child.do\n",
        "if 0 cd sub\ndo child.do\n",
        "if 0.0 {\n    cd sub\n}\ndo child.do\n",
    ] {
        admitted(case("w2_r4_a", script, &["child.do"]));
        rejected(case("w2_r4_a_neg", script, &["sub/child.do"]));
    }
    // (b) `if 1 { cd sub }`: taken deterministically.
    for script in [
        "if 1 {\n    cd sub\n}\ndo child.do\n",
        "if 1 cd sub\ndo child.do\n",
        "if 1 {\n    cd sub\n    cd .\n}\ndo ../sub/child.do\n",
    ] {
        admitted(case("w2_r4_b", script, &["sub/child.do"]));
        rejected(case("w2_r4_b_neg", script, &["child.do"]));
    }
    // (c) a dynamic condition: BOTH `child.do` and `sub/child.do` must be admitted.
    for script in [
        "if x > 0 {\n    cd sub\n}\ndo child.do\n",
        "if x > 0 cd sub\ndo child.do\n",
        "if \"`c(username)'\" == \"w2\" cd sub\ndo child.do\n",
        "while x > 0 {\n    cd sub\n    continue, break\n}\ndo child.do\n",
        "foreach v in a b {\n    if 1 {\n        cd sub\n    }\n    continue, break\n}\ndo child.do\n",
    ] {
        let err = rejected(case("w2_r4_c1", script, &["child.do"]));
        assert!(err.contains("sub/child.do"), "{script:?}: {err}");
        let err = rejected(case("w2_r4_c2", script, &["sub/child.do"]));
        assert!(err.contains("\"child.do\""), "{script:?}: {err}");
        admitted(case("w2_r4_c3", script, &["child.do", "sub/child.do"]));
    }
    // (d) `if ... else ...`: exactly the two branch directories (not the directory before).
    for script in [
        "if x > 0 {\n    cd a\n}\nelse {\n    cd b\n}\ndo child.do\n",
        "if x > 0 {\n    cd a\n}\nelse if y > 0 {\n    cd b\n}\nelse {\n    cd b\n}\ndo child.do\n",
    ] {
        admitted(case("w2_r4_d", script, &["a/child.do", "b/child.do"]));
        rejected(case("w2_r4_d_a", script, &["a/child.do"]));
        rejected(case("w2_r4_d_b", script, &["b/child.do"]));
        rejected(case("w2_r4_d_root", script, &["child.do"]));
    }
    // A single-line `if <dynamic> cmd`: where the expression ends is not decided statically,
    // so every token suffix is a candidate command (the suffix `a` might be a program that
    // leaves the directory unchanged); the walk conservatively ALSO requires the root target.
    let script = "if x > 0 cd a\nelse cd b\ndo child.do\n";
    admitted(case(
        "w2_r4_d1",
        script,
        &["child.do", "a/child.do", "b/child.do"],
    ));
    rejected(case("w2_r4_d1_a", script, &["child.do", "a/child.do"]));
    rejected(case("w2_r4_d1_b", script, &["child.do", "b/child.do"]));
    // `if 1 ... else` takes only the `then` branch; `if 0 ... else` only the `else` branch.
    admitted(case(
        "w2_r4_d_static",
        "if 1 {\n    cd a\n}\nelse {\n    cd b\n}\ndo child.do\n",
        &["a/child.do"],
    ));
    admitted(case(
        "w2_r4_d_static0",
        "if 0 {\n    cd a\n}\nelse {\n    cd b\n}\ndo child.do\n",
        &["b/child.do"],
    ));
    // Untaken branches are still CHECKED (from the directory before the `if`).
    rejected(case("w2_r4_untaken", "if 0 {\n    do secret.txt\n}\n", &[]));
    // Loops: zero or more iterations (`cd sub` then `cd ..` per iteration converges) ...
    admitted(case(
        "w2_r4_loop",
        "forvalues i = 1/3 {\n    cd sub\n    do child.do\n    cd ..\n}\ndo child.do\n",
        &["child.do", "sub/child.do"],
    ));
    // ... but a relative `cd` that moves deeper on every iteration is refused.
    let err = rejected(case(
        "w2_r4_loop_deeper",
        "forvalues i = 1/3 {\n    cd sub\n}\ndo child.do\n",
        &["child.do", "sub/child.do"],
    ));
    assert!(err.contains("loop") && err.contains("converge"), "{err}");
    // A `capture` block may stop anywhere: the directory inside it is reachable after it.
    rejected(case(
        "w2_r4_capture_block",
        "capture {\n    cd sub\n    error 198\n    cd ..\n}\ndo child.do\n",
        &["child.do"],
    ));
    admitted(case(
        "w2_r4_capture_block2",
        "capture {\n    cd sub\n    error 198\n    cd ..\n}\ndo child.do\n",
        &["child.do", "sub/child.do"],
    ));
    // `exit` leaves a nested script with the directory at that point.
    let exit_case = |files: &[&str]| {
        let mut case = DiffCase::new("w2_r4_exit", "do setup.do\ndo child.do\n* @OBSERVE\n")
            .with_input_file(
                "setup.do",
                b"cd sub\nif x > 0 {\n    exit\n}\ncd ..\n".to_vec(),
            );
        for rel in files {
            case = case.with_input_file(*rel, body.clone());
        }
        case
    };
    rejected(exit_case(&["child.do"]));
    admitted(exit_case(&["child.do", "sub/child.do"]));
    // Single-line `if` / `else` commands are followed (not ignored) ...
    rejected(case("w2_r4_single", "if x > 0 do secret.txt\n", &[]));
    rejected(case(
        "w2_r4_single_else",
        "if 1 display 1\nelse do secret.txt\n",
        &[],
    ));
    // ... as are `version #:` / `frame <name>:` prefixes and `#delimit ;` statements that span
    // lines (and a `*` comment that runs to the next `;`).
    rejected(case("w2_r4_version", "version 15: do secret.txt\n", &[]));
    rejected(case("w2_r4_frame", "frame default: do secret.txt\n", &[]));
    rejected(case(
        "w2_r4_delimit",
        "#delimit ;\ndo\n  secret.txt;\n#delimit cr\n",
        &[],
    ));
    admitted(case(
        "w2_r4_delimit_comment",
        "#delimit ;\n* comment\ncd sub;\ndo child.do;\n#delimit cr\n",
        &["child.do"],
    ));
    rejected(case(
        "w2_r4_delimit_comment_neg",
        "#delimit ;\n* comment\ncd sub;\ndo child.do;\n#delimit cr\n",
        &["sub/child.do"],
    ));
    // Mata `chdir()` changes the directory like `cd`; a non-literal one is unresolvable.
    admitted(case(
        "w2_r4_mata_chdir",
        "mata: chdir(\"sub\")\ndo child.do\n",
        &["sub/child.do"],
    ));
    rejected(case(
        "w2_r4_mata_chdir_dyn",
        "mata: chdir(d)\ndo child.do\n",
        &["child.do", "sub/child.do"],
    ));
    // A program body runs at untrackable call sites: it may not change the directory, and its
    // nested targets are checked from every observed directory.
    let err = rejected(case(
        "w2_r4_program_cd",
        "program define w2p\n    cd sub\nend\nw2p\ndo child.do\n",
        &["child.do", "sub/child.do"],
    ));
    assert!(
        err.contains("program `w2p` changes the working directory"),
        "{err}"
    );
    rejected(case(
        "w2_r4_program_target",
        "program define w2q\n    do child.do\nend\ncd sub\nw2q\n",
        &["child.do"],
    ));
    admitted(case(
        "w2_r4_program_target2",
        "program define w2q\n    do child.do\nend\ncd sub\nw2q\n",
        &["child.do", "sub/child.do"],
    ));
    // Code after an opening `{` never runs and never closes the block (black-box verified in
    // `w2_review4_code_after_an_opening_brace_never_runs`): `if 1 { cd sub }` leaves the
    // directory unchanged and its body is the following lines up to the next `}`.
    for script in [
        "if 1 { cd sub }\ndo child.do\n}\n",
        "if 1 { cd sub\ndo child.do\n}\n",
        "if 0 { display 1 }\ncd sub\n}\ndo child.do\n",
        "if 0 {\n}\nelse if 1 { cd sub\n}\ndo child.do\n",
        "foreach v in a { cd sub\ndo child.do\n}\n",
        "capture quietly { cd sub\ndo child.do\n}\n",
    ] {
        admitted(case("w2_r4_trailing", script, &["child.do"]));
        rejected(case("w2_r4_trailing_neg", script, &["sub/child.do"]));
    }
    // An unbalanced `}` (r(199)) or a block never closed (r(198) / r(612)) is a Stata error at
    // that point; the walker continues past it / closes it at the end of the script, which
    // over-approximates what can run.
    for (script, needs) in [
        ("cd sub\n}\ndo child.do\n", &["sub/child.do"][..]),
        (
            "if 1 {\n    cd sub\n    do child.do\n",
            &["sub/child.do"][..],
        ),
        (
            "if x > 0 {\n    cd sub\n    do child.do\n",
            &["sub/child.do"][..],
        ),
        (
            "if x > 0 {\n    cd sub\n}\n}\ndo child.do\n",
            &["child.do", "sub/child.do"][..],
        ),
    ] {
        admitted(case("w2_r4_unbalanced", script, needs));
        for missing in needs {
            let others: Vec<&str> = needs.iter().copied().filter(|n| n != missing).collect();
            let err = rejected(case("w2_r4_unbalanced_neg", script, &others));
            assert!(err.contains(missing), "{script:?}: {err}");
        }
    }
    // A second `{` after an opening `{` could change how Stata pairs the braces: fail closed.
    for script in [
        "if 1 { foreach v in a {\n}\n}\ndo child.do\n",
        "quietly { {\n}\n}\ndo child.do\n",
    ] {
        rejected(case("w2_r4_braces", script, &["child.do", "sub/child.do"]));
    }
}

/// The walker's brace model, verified black-box. Code after an opening `{` on
/// the same line never runs and never closes the block: an `if` / `else if` opener ignores it
/// (rc 0; the block is the following lines up to the next `}`, so `if 0 { x }` skips them);
/// every other opener (bare `{`, loops, `else`, `quietly` / `noisily` / `capture` blocks) stops
/// with r(198) / r(199); an unbalanced `}` is r(199); an unclosed block runs then fails.
#[test]
fn w2_review4_code_after_an_opening_brace_never_runs() {
    let files: &[(&str, &str)] = &[
        ("b1", "if 1 { scalar s1 = 1\n}\nscalar t1 = 1\n"),
        ("b2", "if 1 { scalar s2 = 1 }\nscalar t2 = 1\n"),
        (
            "b3",
            "if 0 { scalar s3 = 1 }\nscalar t3 = 1\n}\nscalar u3 = 1\n",
        ),
        (
            "b4",
            "if 0 {\n}\nelse if 1 { scalar s4 = 1\nscalar t4 = 1\n}\nscalar u4 = 1\n",
        ),
        (
            "b5",
            "if 1 { scalar s5 = 1 } scalar s5 = 2\nscalar t5 = 1\n}\nscalar u5 = 1\n",
        ),
        ("b6", "{ scalar s6 = 1\n}\nscalar t6 = 1\n"),
        ("b7", "foreach x in a { scalar s7 = 1\n}\nscalar t7 = 1\n"),
        ("b8", "while 1 { scalar s8 = 1 }\nscalar t8 = 1\n"),
        ("b9", "quietly { scalar s9 = 1\n}\nscalar t9 = 1\n"),
        (
            "b10",
            "if 0 {\n}\nelse { scalar s10 = 1\n}\nscalar t10 = 1\n",
        ),
        (
            "b11",
            "capture foreach x in a b { scalar s11 = 1\nscalar t11 = t11 + 1\n}\nscalar u11 = 1\n",
        ),
        ("b12", "scalar t12 = 1\n}\nscalar u12 = 1\n"),
        ("b13", "scalar t13 = 1\nif 1 {\nscalar u13 = 1\n"),
    ];
    let mut script = String::from("clear all\n");
    let mut keys: Vec<String> = Vec::new();
    for (name, _) in files {
        let n = &name[1..];
        script.push_str(&format!(
            "scalar t{n} = 0\ncapture do {name}.do\nscalar rc_{name} = _rc\n"
        ));
        keys.push(format!("rc_{name}"));
        for p in ["s", "t", "u"] {
            keys.push(format!("{p}{n}"));
        }
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_review4_brace_model", script)
        .optional_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (name, body) in files {
        case = case.with_input_file(format!("{name}.do"), body.as_bytes().to_vec());
    }
    // The walker admits every layout (offline proof); Stata's behavior is checked live.
    validate_case(&case).expect("the brace model admits every layout");
    let Some(stata) = stata() else {
        return;
    };
    let run = stata.execute_run(&case).expect("stata run");
    let scalars = &run.checkpoints[0].scalars;
    let get = |k: &str| match scalars.get(&scalar_key::scalar(k)) {
        Some(ScalarValue::Float(v)) => Some(*v),
        None => None,
        other => panic!("{k}: {other:?}"),
    };
    // No `s<n>` (trailing code) is ever set.
    for (name, _) in files {
        let n = &name[1..];
        assert_eq!(get(&format!("s{n}")), None, "{name}: trailing code ran");
    }
    let expect = [
        ("b1", 0.0, Some(1.0), None),
        ("b2", 198.0, Some(1.0), None),
        ("b3", 0.0, Some(0.0), Some(1.0)),
        ("b4", 0.0, Some(1.0), Some(1.0)),
        ("b5", 0.0, Some(1.0), Some(1.0)),
        ("b6", 198.0, Some(0.0), None),
        ("b7", 198.0, Some(0.0), None),
        ("b8", 198.0, Some(0.0), None),
        ("b9", 198.0, Some(0.0), None),
        ("b10", 198.0, Some(0.0), None),
        ("b11", 199.0, Some(1.0), None),
        ("b12", 199.0, Some(1.0), None),
        ("b13", 198.0, Some(1.0), Some(1.0)),
    ];
    for (name, rc, t, u) in expect {
        let n = &name[1..];
        assert_eq!(get(&format!("rc_{name}")), Some(rc), "{name} rc");
        assert_eq!(get(&format!("t{n}")), t, "{name} t");
        assert_eq!(get(&format!("u{n}")), u, "{name} u");
    }
}

/// P0 #5 (live): both engines follow the same working directory through an untaken
/// `if 0`, a taken `if 1` and a dynamic `if ... else`, so the statically admitted target set
/// covers the child each engine actually runs (`w` records the run order: root, a, b).
#[test]
fn w2_review4_cd_dataflow_matches_both_engines() {
    let script = "\
scalar x = 1
scalar w = 0
if 0 {
    cd a
}
do child.do
if 1 {
    cd a
}
do child.do
cd ..
if x > 0 {
    cd b
}
else {
    cd a
}
do child.do
cd ..
* @OBSERVE
";
    let case = DiffCase::workflow("w2_r4_cd_live", script)
        .with_input_file("child.do", b"scalar w = w*10 + 1\n".to_vec())
        .with_input_file("a/child.do", b"scalar w = w*10 + 2\n".to_vec())
        .with_input_file("b/child.do", b"scalar w = w*10 + 3\n".to_vec())
        .require_scalars([scalar_key::scalar("w")]);
    validate_case(&case).unwrap();
    // Without `a/child.do`, the dynamic `else` branch target is unresolved: refused statically.
    let missing = DiffCase::new("w2_r4_cd_live_neg", script)
        .with_input_file("child.do", b"scalar w = w*10 + 1\n".to_vec())
        .with_input_file("b/child.do", b"scalar w = w*10 + 3\n".to_vec());
    assert!(is_clean_room_violation(
        &validate_case(&missing).unwrap_err()
    ));
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        assert_eq!(
            ckpt.scalars.get(&scalar_key::scalar("w")),
            Some(&ScalarValue::Float(123.0)),
            "{name}"
        );
    }
}

/// P0 #3 (live): a nested target is resolved VERBATIM by both engines:
/// `missing/../child.do` is r(601) when `missing` is not a directory (never lexically
/// normalised to `child.do`), while `real/../child.do` through a real directory runs it.
#[test]
fn w2_review4_dotdot_targets_resolve_verbatim_in_both_engines() {
    let script = "\
scalar w = 0
capture do missing/../child.do
scalar rc_missing = _rc
capture do real/../child.do
scalar rc_real = _rc
* @OBSERVE
";
    let case = DiffCase::workflow("w2_r4_dotdot_live", script)
        .with_input_file("child.do", b"scalar w = w + 1\n".to_vec())
        .with_input_file("real/data.csv", b"a\n1\n".to_vec())
        .require_scalars([
            scalar_key::scalar("w"),
            scalar_key::scalar("rc_missing"),
            scalar_key::scalar("rc_real"),
        ]);
    validate_case(&case).unwrap();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed, "{name}: {ckpt:?}");
        let scalar = |key: &str| ckpt.scalars.get(&scalar_key::scalar(key)).cloned();
        assert_eq!(
            scalar("rc_missing"),
            Some(ScalarValue::Float(601.0)),
            "{name}"
        );
        assert_eq!(scalar("rc_real"), Some(ScalarValue::Float(0.0)), "{name}");
        assert_eq!(scalar("w"), Some(ScalarValue::Float(1.0)), "{name}");
    }
}

/// P1 (live): an optional captured output whose PARENT directory was never created
/// (`reports/absent.csv` at an `r(198)` checkpoint) is simply absent in both engines: same rc,
/// no output, no refusal. A symlinked `reports` directory is still a refusal (`EngineFailure`).
#[test]
fn w2_review4_missing_output_parent_dirs_are_absent_not_refused() {
    let legacy = DiffCase::new("w2_r4_absent_parent", "capture error 198\n* @OBSERVE\n")
        .expected_rc(198)
        .capture_output_files(["reports/absent.csv", "a/b/c/deep.csv"]);
    let per_checkpoint =
        DiffCase::workflow("w2_r4_absent_parent_wf", "capture error 198\n* @OBSERVE\n")
            .checkpoint_expected_rcs([198])
            .capture_output_files(["reports/absent.csv", "a/b/c/deep.csv"]);
    for engine in engines() {
        let name = engine.name().to_string();
        let observed = engine
            .execute(&legacy)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(observed.observed_rc, 198, "{name}");
        assert!(observed.output_files.is_empty(), "{name}: {observed:?}");
        let run = engine
            .execute_run(&per_checkpoint)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert_eq!(run.checkpoints[0].observed_rc, 198, "{name}");
        assert!(
            run.checkpoints[0].output_files.is_empty(),
            "{name}: {run:?}"
        );
    }
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("elsewhere");
    fs::create_dir(&target).unwrap();
    fs::write(target.join("absent.csv"), b"secret\n").unwrap();
    let symlinked = cli_wrapper(
        dir.path(),
        "cli-reports-link",
        &format!("ln -s \"{}\" \"$stage/reports\"", target.display()),
    );
    let dangling = cli_wrapper(
        dir.path(),
        "cli-reports-dangling",
        "ln -s /nonexistent/w2 \"$stage/reports\"",
    );
    for case in [&legacy, &per_checkpoint] {
        for wrapper in [&symlinked, &dangling] {
            let err = RustataEngine::with_cli_binary(wrapper)
                .execute_run(case)
                .expect_err("a symlinked parent must be refused");
            assert!(
                matches!(err, DifferentialError::EngineFailure { .. }),
                "{}: {err:?}",
                wrapper.display()
            );
            let text = err.to_string();
            assert!(
                text.contains("output capture refused") && text.contains("reports/absent.csv"),
                "{text}"
            );
        }
    }
}

/// P1 (live): a time-series range is the BALANCED parenthesised numlist, so a stepped
/// numlist (`L(1(2)5)` = lags 1, 3, 5) works inside an interaction, chained (`L(1(2)5)D`), with
/// spaces, and with a step pointing away from the end (`5(2)1` steps toward 1, as Stata does);
/// an empty, unbalanced or zero-step range is r(198). `x[9]` is missing so `L1` is observable.
#[test]
fn w2_review4_markout_balanced_stepped_ts_ranges() {
    let terms = [
        ("c.L(1(2)5).x#c.z", 0.0, 4.0),
        ("c.L(1(2)5)D.x#c.z", 0.0, 3.0),
        ("c.L(5(2)1).x#c.z", 0.0, 4.0),
        ("c.L(5).x#c.z", 0.0, 5.0),
        ("cL( 1 (3) 6 ).x#c.z", 0.0, 5.0),
        ("c.L().x#c.z", 198.0, 10.0),
        ("c.L(1(2)5.x#c.z", 198.0, 10.0),
        ("c.L(1(0)5).x#c.z", 198.0, 10.0),
    ];
    let mut script = String::from(
        "clear\nset obs 10\ngenerate t = _n\ngenerate x = _n * _n\ngenerate z = 1\nquietly tsset t\n",
    );
    // The headline case on complete data: `c.L(1(2)5).x#c.z` keeps 5 of 10 rows.
    script.push_str(
        "generate byte mfull = 1\nmarkout mfull c.L(1(2)5).x#c.z\nquietly count if mfull == 1\nscalar w2_full_kept = r(N)\nreplace x = . in 9\n",
    );
    let mut keys = vec![("w2_full_kept".to_string(), 5.0)];
    for (k, (term, rc, kept)) in terms.iter().enumerate() {
        script.push_str(&format!(
            "generate byte m{k} = 1\ncapture markout m{k} {term}\nscalar w2_rc{k} = _rc\nquietly count if m{k} == 1\nscalar w2_kept{k} = r(N)\n"
        ));
        keys.push((format!("w2_rc{k}"), *rc));
        keys.push((format!("w2_kept{k}"), *kept));
    }
    // The same numlist rule outside time-series operators: `5(2)1` is 5 3 1.
    script.push_str(
        "local s \"\"\nforeach v of numlist 5(2)1 {\n    local s \"`s'`v'\"\n}\nscalar w2_numlist = real(\"`s'\")\n",
    );
    keys.push(("w2_numlist".to_string(), 531.0));
    script.push_str("* @OBSERVE\n");
    let case = DiffCase::workflow("w2_r4_markout_balanced", script)
        .require_scalars(keys.iter().map(|(k, _)| scalar_key::scalar(k)));
    let mut runs = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        assert!(run.eof_completed, "{name}: {run:?}");
        for (key, expected) in &keys {
            assert_eq!(
                run.checkpoints[0].scalars.get(&scalar_key::scalar(key)),
                Some(&ScalarValue::Float(*expected)),
                "{name}: {key}"
            );
        }
        runs.push(run);
    }
    if let [rustata, stata] = runs.as_slice() {
        assert_run_parity(&case, stata, rustata).unwrap();
    }
}

/// P1: `<workbookPr>` counts only as a DIRECT child (depth 1) of the SpreadsheetML
/// `<workbook>` document element: one nested in `<extLst><ext>` (or anywhere deeper) is not the
/// workbook properties element, so a workbook with no direct `<workbookPr>` is 1900-based.
#[test]
fn w2_review4_xlsx_date1904_requires_a_direct_workbook_child() {
    use rustata_stata_test::compare::workbook_xml_uses_1904;
    const SML: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
    for (xml, expected) in [
        (
            format!(
                "<workbook xmlns=\"{SML}\"><sheets/><extLst><ext uri=\"urn:x\">\
                 <workbookPr date1904=\"1\"/></ext></extLst></workbook>"
            ),
            false,
        ),
        (
            format!(
                "<workbook xmlns=\"{SML}\"><extLst><ext uri=\"urn:x\"><workbookPr date1904=\"1\"/>\
                 </ext></extLst><workbookPr date1904=\"0\"/></workbook>"
            ),
            false,
        ),
        (
            format!(
                "<workbook xmlns=\"{SML}\"><extLst><ext uri=\"urn:x\"><workbookPr date1904=\"0\"/>\
                 </ext></extLst><workbookPr date1904=\"1\"/></workbook>"
            ),
            true,
        ),
        (
            format!(
                "<workbook xmlns=\"{SML}\"><sheets><workbookPr date1904=\"1\"/></sheets></workbook>"
            ),
            false,
        ),
        (
            format!("<other xmlns=\"{SML}\"><workbookPr date1904=\"1\"/></other>"),
            false,
        ),
        (
            format!(
                "<?xml version=\"1.0\"?><!-- <workbookPr date1904=\"1\"/> -->\
                 <workbook xmlns=\"{SML}\"><workbookPr date1904=\"1\"/></workbook><!-- tail -->"
            ),
            true,
        ),
    ] {
        assert_eq!(workbook_xml_uses_1904(&xml), Ok(expected), "{xml}");
    }
    for xml in [
        format!("<workbook xmlns=\"{SML}\"><sheets></workbook></sheets>"),
        format!(
            "<workbook xmlns=\"{SML}\"/><workbook xmlns=\"{SML}\"><workbookPr date1904=\"1\"/></workbook>"
        ),
        format!(
            "<!DOCTYPE workbook [<!ENTITY x \">\">]><workbook xmlns=\"{SML}\"><workbookPr date1904=\"1\"/></workbook>"
        ),
    ] {
        assert!(workbook_xml_uses_1904(&xml).is_err(), "{xml}");
    }
}

// ---------------------------------------------------------------------------------------------
// Review #5
// ---------------------------------------------------------------------------------------------

/// P0 #5 (static): `if(0) {` / `if(x>0) {` / `while(0) {` / `else{` are recognized
/// without whitespace after the keyword, and a condition literal is classified with Stata's
/// IEEE-754 double semantics: `1e-400` / `2e-324` underflow to zero (body never runs), the
/// subnormal `2.5e-324` is nonzero (body always runs), and the overflowing `1e400` is dynamic
/// (both branches), so no reachable working directory is ever omitted.
#[test]
fn w2_review5_if_paren_and_underflow_conditions_are_classified_soundly() {
    let body = b"scalar w2_child = 1\n".to_vec();
    let case = |id: &str, script: &str, files: &[&str]| {
        let mut case = DiffCase::new(id, format!("{script}* @OBSERVE\n"));
        for rel in files {
            case = case.with_input_file(*rel, body.clone());
        }
        case
    };
    let admitted = |case: DiffCase| {
        validate_case(&case).unwrap_or_else(|err| panic!("{:?}: {err}", case.do_script));
    };
    let rejected = |case: DiffCase| {
        let err = validate_case(&case).expect_err(&case.do_script);
        assert!(is_clean_room_violation(&err), "{:?}: {err}", case.do_script);
    };
    // Untaken: the root working directory is preserved (root `child.do` only).
    for script in [
        "if(0) {\n    cd sub\n}\ndo child.do\n",
        "if(0){\n    cd sub\n}\ndo child.do\n",
        "IF(0) {\n    cd sub\n}\ndo child.do\n",
        "if((0)) {\n    cd sub\n}\ndo child.do\n",
        "if ( 0 ) {\n    cd sub\n}\ndo child.do\n",
        "if(-0) {\n    cd sub\n}\ndo child.do\n",
        "if 1e-400 {\n    cd sub\n}\ndo child.do\n",
        "if(1e-400) {\n    cd sub\n}\ndo child.do\n",
        "if -1E-400 {\n    cd sub\n}\ndo child.do\n",
        "if 2e-324 {\n    cd sub\n}\ndo child.do\n",
        "if 0e5 {\n    cd sub\n}\ndo child.do\n",
        "if 1e-400 cd sub\ndo child.do\n",
        "if(0) cd sub\ndo child.do\n",
        "if 1 {\n}\nelse if(0) {\n    cd sub\n}\ndo child.do\n",
        "if 1 {\n}\nelse{\n    cd sub\n}\ndo child.do\n",
    ] {
        admitted(case("w2_r5_untaken", script, &["child.do"]));
        // Before the fix these walked `cd sub` unconditionally (or as taken) and admitted a
        // case whose engine actually runs the unverified root `child.do`.
        rejected(case("w2_r5_untaken_neg", script, &["sub/child.do"]));
    }
    // Taken: finite nonzero literals, including the smallest subnormals.
    for script in [
        "if(1) {\n    cd sub\n}\ndo child.do\n",
        "if 2.5e-324 {\n    cd sub\n}\ndo child.do\n",
        "if(-2.5) {\n    cd sub\n}\ndo child.do\n",
        "if 1.7976931348623157e308 {\n    cd sub\n}\ndo child.do\n",
        "if 0 {\n}\nelse{\n    cd sub\n}\ndo child.do\n",
    ] {
        admitted(case("w2_r5_taken", script, &["sub/child.do"]));
        rejected(case("w2_r5_taken_neg", script, &["child.do"]));
    }
    // Dynamic: an overflowing literal, expressions, macros: BOTH directories are reachable.
    for script in [
        "if 1e400 {\n    cd sub\n}\ndo child.do\n",
        "if(1e400) {\n    cd sub\n}\ndo child.do\n",
        "if(x>0) {\n    cd sub\n}\ndo child.do\n",
        "if(0)+(1) {\n    cd sub\n}\ndo child.do\n",
        "if(`z') {\n    cd sub\n}\ndo child.do\n",
        "if . {\n    cd sub\n}\ndo child.do\n",
        "while(x>0) {\n    cd sub\n    continue, break\n}\ndo child.do\n",
        // A loop runs zero or more times whatever its condition (`while(0)` included).
        "while(0) {\n    cd sub\n    continue, break\n}\ndo child.do\n",
    ] {
        admitted(case("w2_r5_dyn", script, &["child.do", "sub/child.do"]));
        rejected(case("w2_r5_dyn_root", script, &["child.do"]));
        rejected(case("w2_r5_dyn_sub", script, &["sub/child.do"]));
    }
}

/// P0 #5 (live): Stata and Rustata both skip an `if(0) {` and an `if 1e-400 {` body
/// and run the ROOT `child.do`; the static walker admits exactly that working directory.
#[test]
fn w2_review5_if_paren_and_underflow_conditions_match_both_engines() {
    let script = "\
scalar w = 0
if(0) {
    cd sub
}
do child.do
if 1e-400 {
    cd sub
}
do child.do
if(0){
    cd sub
}
else{
    scalar w = w*10 + 9
}
while(0) {
    cd sub
    continue, break
}
do child.do
* @OBSERVE
";
    let case = DiffCase::workflow("w2_r5_if_paren_live", script)
        .with_input_file("child.do", b"scalar w = w*10 + 1\n".to_vec())
        .with_input_file("sub/child.do", b"scalar w = w*10 + 2\n".to_vec())
        .require_scalars([scalar_key::scalar("w")]);
    validate_case(&case).unwrap();
    // Without the root `child.do` the case is refused (every reachable directory is root).
    let neg = DiffCase::new("w2_r5_if_paren_live_neg", script)
        .with_input_file("sub/child.do", b"scalar w = w*10 + 2\n".to_vec());
    assert!(is_clean_room_violation(&validate_case(&neg).unwrap_err()));
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        assert_eq!(
            ckpt.scalars.get(&scalar_key::scalar("w")),
            Some(&ScalarValue::Float(1191.0)),
            "{name}: both bodies skipped, the root child.do ran three times"
        );
    }

    // The walker's static classification of each literal agrees with what BOTH engines do
    // (`taken` 1 / 0); the overflowing `1e400` is dynamic statically (either is admissible).
    let literals: [(&str, Option<f64>); 14] = [
        ("0", Some(0.0)),
        ("-0", Some(0.0)),
        ("(0)", Some(0.0)),
        ("0e5", Some(0.0)),
        ("1e-400", Some(0.0)),
        ("-1e-400", Some(0.0)),
        ("2e-324", Some(0.0)),
        ("2.5e-324", Some(1.0)),
        ("5e-324", Some(1.0)),
        ("1e-310", Some(1.0)),
        ("((1))", Some(1.0)),
        (".5", Some(1.0)),
        ("1.7976931348623157e308", Some(1.0)),
        ("1e400", None),
    ];
    let mut script = String::from("clear all\n");
    for k in 0..literals.len() {
        script.push_str(&format!("scalar taken{k} = 0\ndo lit{k}.do\n"));
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r5_literal_truthiness", script)
        .require_scalars((0..literals.len()).map(|k| scalar_key::scalar(&format!("taken{k}"))));
    for (k, (literal, _)) in literals.iter().enumerate() {
        case = case.with_input_file(
            format!("lit{k}.do"),
            format!("if {literal} {{\n    scalar taken{k} = 1\n}}\n").into_bytes(),
        );
    }
    validate_case(&case).unwrap();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        for (k, (literal, expected)) in literals.iter().enumerate() {
            let taken = ckpt.scalars.get(&scalar_key::scalar(&format!("taken{k}")));
            match expected {
                Some(v) => assert_eq!(taken, Some(&ScalarValue::Float(*v)), "{name}: if {literal}"),
                None => assert!(
                    matches!(taken, Some(ScalarValue::Float(v)) if *v == 0.0 || *v == 1.0),
                    "{name}: if {literal}: {taken:?}"
                ),
            }
        }
    }
}

/// P1 (live): a `syntax ..., v(numlist)` numlist holds at most 2500 elements in both
/// engines: `5(2)1` and `1/2500` expand, `1/2501`, `2501(-1)1`, `1/1000 1/1000 1/1000` and
/// `20001(2)1` stop with r(123) (Rustata never materializes the range). `foreach` has its own cap:
/// see `w2_review6_foreach_numlist_cap_is_1600_in_both_engines`.
#[test]
fn w2_review5_numlist_cardinality_cap_matches_both_engines() {
    let specs = [
        ("small", "5(2)1", 0.0, Some(3.0)),
        ("max", "1/2500", 0.0, Some(2500.0)),
        ("maxdesc", "2500(-1)1", 0.0, Some(2500.0)),
        ("over", "1/2501", 123.0, None),
        ("overdesc", "2501(-1)1", 123.0, None),
        ("combined", "1/1000 1/1000 1/1000", 123.0, None),
        ("stepped", "20001(2)1", 123.0, None),
    ];
    let mut script = String::from(
        "program define w2r5nl\n    syntax , v(numlist)\n    local n : word count `v'\n    scalar w2r5n = `n'\nend\n",
    );
    let mut keys = Vec::new();
    for (tag, spec, _, _) in specs {
        script.push_str(&format!(
            "capture scalar drop w2r5n\ncapture w2r5nl, v({spec})\nscalar rc_{tag} = _rc\ncapture scalar n_{tag} = w2r5n\n"
        ));
        keys.push(format!("rc_{tag}"));
        keys.push(format!("n_{tag}"));
    }
    script.push_str("capture assert 1 == 1\n* @OBSERVE\n");
    let case = DiffCase::workflow("w2_r5_numlist_cap", script)
        .optional_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    validate_case(&case).unwrap();
    for engine in engines() {
        let name = engine.name().to_string();
        let started = Instant::now();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        let get = |k: &str| match ckpt.scalars.get(&scalar_key::scalar(k)) {
            Some(ScalarValue::Float(v)) => Some(*v),
            None => None,
            other => panic!("{name} {k}: {other:?}"),
        };
        for (tag, spec, rc, n) in specs {
            assert_eq!(get(&format!("rc_{tag}")), Some(rc), "{name}: {spec} rc");
            assert_eq!(get(&format!("n_{tag}")), n, "{name}: {spec} count");
        }
        assert!(
            started.elapsed() < Duration::from_secs(60),
            "{name}: the capped numlist must fail fast"
        );
    }
}

/// The Stata-installation exclusion runs on the EXACT parent directory
/// descriptor the host fixture is read through. `outside/link/../data.csv` is lexically outside
/// a (fake) installation, but `link` points into it, so the kernel resolves the parent inside:
/// every public entry point refuses it before the leaf (mode 000) is ever opened.
#[test]
fn w2_review5_installation_check_binds_to_the_opened_parent_descriptor() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let t = root.path();
    let install = t.join("fakestata");
    fs::create_dir_all(install.join("sub/deeper")).unwrap();
    fs::write(install.join("xstata-se"), b"").unwrap();
    let inside = install.join("sub/data.csv");
    fs::write(&inside, b"a\n1\n").unwrap();
    fs::set_permissions(&inside, fs::Permissions::from_mode(0o000)).unwrap();
    fs::create_dir_all(t.join("outside")).unwrap();
    symlink(install.join("sub/deeper"), t.join("outside/link")).unwrap();
    fs::write(t.join("outside/data.csv"), b"decoy\n").unwrap();
    let case = DiffCase::new("w2_r5_fd_bound", "display 1\n* @OBSERVE\n")
        .with_host_input_file("data.csv", t.join("outside/link/../data.csv"));
    for (via, err) in [
        (
            "materialize",
            VerifiedInputSnapshot::materialize(&case).unwrap_err(),
        ),
        ("validate_case", validate_case(&case).unwrap_err()),
    ] {
        let text = err.to_string();
        assert!(is_clean_room_violation(&err), "{via}: {text}");
        assert!(
            text.contains("opened parent directory")
                && text.contains("StataCorp installation")
                && text.contains("never opened")
                && !text.contains("unreadable"),
            "{via}: {text}"
        );
    }
    // Control: the same layout without the marker is admitted, and the bytes come from the
    // kernel-resolved parent (`fakestata/sub/data.csv`), not the lexical decoy.
    fs::remove_file(install.join("xstata-se")).unwrap();
    fs::set_permissions(&inside, fs::Permissions::from_mode(0o644)).unwrap();
    validate_case(&case).unwrap();
    let snapshot = VerifiedInputSnapshot::materialize(&case).unwrap();
    assert_eq!(
        snapshot
            .case()
            .input_files
            .get("data.csv")
            .map(Vec::as_slice),
        Some(&b"a\n1\n"[..])
    );
}

/// a SYMBOLIC ref under the destination's tracking namespace never excludes
/// commits. `refs/remotes/team/HEAD -> refs/remotes/team/archive/main` (the tracking ref of the
/// more specific remote `team/archive`, holding a forbidden intermediate commit + its only pin)
/// or `-> refs/remotes/solo/main` (another remote's) would resolve `--not
/// refs/remotes/team/HEAD` to that commit; the guard skips every symbolic ref, so a new branch
/// pushed to `team` still inspects and rejects the commit.
#[test]
fn w2_review5_pre_push_guard_ignores_symbolic_tracking_refs() {
    let g = guard_repo();
    let team = tempfile::tempdir().unwrap();
    let archive = tempfile::tempdir().unwrap();
    let solo = tempfile::tempdir().unwrap();
    for (name, dir) in [("team", &team), ("team/archive", &archive), ("solo", &solo)] {
        scratch_git(dir.path(), &["init", "-q", "--bare"]);
        let url = dir.path().display().to_string();
        scratch_git(g.path(), &["config", &format!("remote.{name}.url"), &url]);
        scratch_git(
            g.path(),
            &[
                "config",
                &format!("remote.{name}.fetch"),
                &format!("+refs/heads/*:refs/remotes/{name}/*"),
            ],
        );
        scratch_git(g.path(), &["push", "-q", name, "HEAD:refs/heads/main"]);
        scratch_git(g.path(), &["fetch", "-q", name]);
    }
    // Commit N-1: a payload with its only pin, on `team/archive` and `solo` ONLY.
    let manifest_rel = "tests/replication_bundles/manifest.json";
    let original = fs::read(g.path().join(manifest_rel)).unwrap();
    let payload: &[u8] = b"w2 review5 payload behind a symbolic ref\nid,v\n5,6\n";
    let mut manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
    manifest["workflows"][0]["input_files"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"path": "data/fifth.csv", "sha256": sha256_hex(payload)}));
    write_rel(
        g.path(),
        manifest_rel,
        serde_json::to_string_pretty(&manifest).unwrap().as_bytes(),
    );
    write_rel(g.path(), "notes/fifth.bin", payload);
    let leak = commit_all(g.path(), "payload + pin");
    for name in ["team/archive", "solo"] {
        scratch_git(g.path(), &["push", "-q", name, "HEAD:refs/heads/main"]);
        scratch_git(g.path(), &["fetch", "-q", name]);
    }
    assert_eq!(
        scratch_git(g.path(), &["rev-parse", "refs/remotes/team/archive/main"]),
        leak
    );
    assert_ne!(
        scratch_git(g.path(), &["rev-parse", "refs/remotes/team/main"]),
        leak
    );
    // Commit N: payload and pin removed again; the tip is clean.
    write_rel(g.path(), manifest_rel, &original);
    fs::remove_file(g.path().join("notes/fifth.bin")).unwrap();
    let tip = commit_all(g.path(), "drop payload + pin");
    let zero = "0".repeat(40);
    let new_branch = format!("refs/heads/feature {tip} refs/heads/feature {zero}\n");

    for target in ["refs/remotes/team/archive/main", "refs/remotes/solo/main"] {
        scratch_git(
            g.path(),
            &["symbolic-ref", "refs/remotes/team/HEAD", target],
        );
        let listing = scratch_git(
            g.path(),
            &[
                "for-each-ref",
                "--format=%(symref) %(refname)",
                "refs/remotes/team/HEAD",
            ],
        );
        assert_eq!(listing.trim(), format!("{target} refs/remotes/team/HEAD"));
        assert_eq!(
            scratch_git(g.path(), &["rev-parse", "refs/remotes/team/HEAD"]),
            leak,
            "the symbolic ref resolves to the forbidden commit"
        );
        for args in [&["--remote", "team"][..], &["team", "file:///team.git"][..]] {
            let (ok, out) = run_guard_args(g.path(), args, Some(&new_branch), &[]);
            assert!(
                !ok,
                "{target} {args:?}: a commit reachable only through a symbolic ref must be caught: {out}"
            );
            assert!(
                out.contains("notes/fifth.bin") && out.contains(&leak[..12]),
                "{target} {args:?}: {out}"
            );
            // Only the DIRECT tracking ref `refs/remotes/team/main` is excluded.
            assert!(
                out.contains("only the 1 tracking ref(s) of remote 'team'"),
                "{target} {args:?}: {out}"
            );
        }
    }
    // Control: pushing to `solo`, whose DIRECT tracking ref holds the commit, excludes it.
    let (ok, out) = run_guard_args(g.path(), &["--remote", "solo"], Some(&new_branch), &[]);
    assert!(ok, "{out}");
    assert!(out.contains("inspected 1 commit(s)"), "{out}");
}

/// a CSV literal above `f64::MAX` is a NUMERIC field (decided on its exact
/// decimal, not on a finite `f64`), so `compare_csv_bytes` routes `1e400` through the exact
/// arbitrary-precision comparator instead of comparing it as verbatim text.
#[test]
fn w2_review5_csv_literals_beyond_f64_max_compare_as_exact_numbers() {
    let csv_mismatches = |reference: &str, candidate: &str, abs: f64, rel: f64| {
        let case =
            DiffCase::new("w2_r5_csv_overflow", "display 1\n* @OBSERVE\n").tolerances(abs, rel);
        let mut mismatches = Vec::new();
        compare_csv_bytes(
            &case,
            "o.csv",
            format!("id,v\n1,{reference}\n").as_bytes(),
            format!("id,v\n1,{candidate}\n").as_bytes(),
            &mut mismatches,
        )
        .unwrap();
        mismatches
    };
    // Same decimal, different spellings: equal at zero tolerance (as text they would differ).
    for (a, b) in [
        ("1e400", "10e399"),
        ("1e400", " 1.000e+400 "),
        ("-1e400", "-10E399"),
    ] {
        let found = csv_mismatches(a, b, 0.0, 0.0);
        assert!(found.is_empty(), "{a} vs {b}: {found:?}");
    }
    // Relative tolerance on the exact values.
    let found = csv_mismatches("1e400", "1.0000001e400", 0.0, 1e-6);
    assert!(found.is_empty(), "within rel 1e-6: {found:?}");
    let found = csv_mismatches("1e400", "1.00001e400", 0.0, 1e-6);
    assert_eq!(found.len(), 1, "beyond rel 1e-6: {found:?}");
    assert!(found[0].message.contains("numeric drift"), "{found:?}");
    // Different values at zero tolerance are a numeric (not a text) mismatch.
    for (a, b) in [("1e400", "2e400"), ("1e400", "-1e400"), ("1e400", "1e308")] {
        let found = csv_mismatches(a, b, 0.0, 0.0);
        assert_eq!(found.len(), 1, "{a} vs {b}: {found:?}");
        assert!(
            !found[0].message.contains("CSV field mismatch"),
            "{a} vs {b} must be compared as numbers: {found:?}"
        );
    }
    // Non-numeric spellings stay text.
    let found = csv_mismatches("inf", "Inf", 0.0, 0.0);
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(found[0].message.contains("CSV field mismatch"), "{found:?}");
}

// ---------------------------------------------------------------------------------------------
// Review #6
// ---------------------------------------------------------------------------------------------

/// Tracking refs are parsed BYTE-EXACTLY and excluded only by verified commit
/// id. Git allows U+2028 (LINE SEPARATOR) inside a refname, so a DIRECT ref
/// `refs/remotes/team/HEAD<U+2028>extra` next to the SYMBOLIC
/// `refs/remotes/team/HEAD -> refs/remotes/team/archive/main` would, under a Unicode
/// `splitlines()`, be truncated to `refs/remotes/team/HEAD` and passed to `--not`, where git
/// re-resolves it through the symbolic ref to the forbidden commit on `team/archive`. The guard
/// keeps the full refname, passes only its commit id, and still catches the commit.
#[test]
fn w2_review6_pre_push_guard_parses_tracking_refs_byte_exactly() {
    let g = guard_repo();
    let team = tempfile::tempdir().unwrap();
    let archive = tempfile::tempdir().unwrap();
    for (name, dir) in [("team", &team), ("team/archive", &archive)] {
        scratch_git(dir.path(), &["init", "-q", "--bare"]);
        let url = dir.path().display().to_string();
        scratch_git(g.path(), &["config", &format!("remote.{name}.url"), &url]);
        scratch_git(
            g.path(),
            &[
                "config",
                &format!("remote.{name}.fetch"),
                &format!("+refs/heads/*:refs/remotes/{name}/*"),
            ],
        );
        scratch_git(g.path(), &["push", "-q", name, "HEAD:refs/heads/main"]);
        scratch_git(g.path(), &["fetch", "-q", name]);
    }
    let benign = scratch_git(g.path(), &["rev-parse", "refs/remotes/team/main"]);
    // Commit N-1: a payload with its only pin, on `team/archive` ONLY.
    let manifest_rel = "tests/replication_bundles/manifest.json";
    let original = fs::read(g.path().join(manifest_rel)).unwrap();
    let payload: &[u8] = b"w2 review6 payload behind a U+2028 refname\nid,v\n7,8\n";
    let mut manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
    manifest["workflows"][0]["input_files"]
        .as_array_mut()
        .unwrap()
        .push(serde_json::json!({"path": "data/sixth.csv", "sha256": sha256_hex(payload)}));
    write_rel(
        g.path(),
        manifest_rel,
        serde_json::to_string_pretty(&manifest).unwrap().as_bytes(),
    );
    write_rel(g.path(), "notes/sixth.bin", payload);
    let leak = commit_all(g.path(), "payload + pin");
    scratch_git(
        g.path(),
        &["push", "-q", "team/archive", "HEAD:refs/heads/main"],
    );
    scratch_git(g.path(), &["fetch", "-q", "team/archive"]);
    // Commit N: payload and pin removed again; the tip is clean.
    write_rel(g.path(), manifest_rel, &original);
    fs::remove_file(g.path().join("notes/sixth.bin")).unwrap();
    let tip = commit_all(g.path(), "drop payload + pin");
    let zero = "0".repeat(40);
    let new_branch = format!("refs/heads/feature {tip} refs/heads/feature {zero}\n");

    let tricky = "refs/remotes/team/HEAD\u{2028}extra";
    scratch_git(
        g.path(),
        &[
            "symbolic-ref",
            "refs/remotes/team/HEAD",
            "refs/remotes/team/archive/main",
        ],
    );
    scratch_git(g.path(), &["update-ref", tricky, &benign]);
    let listing = scratch_git(
        g.path(),
        &["for-each-ref", "--format=%(refname)", "refs/remotes/team/"],
    );
    assert!(
        listing.split('\n').any(|line| line == tricky),
        "git stores the U+2028 refname verbatim: {listing:?}"
    );
    assert_eq!(
        scratch_git(g.path(), &["rev-parse", "refs/remotes/team/HEAD"]),
        leak,
        "the symbolic ref resolves to the forbidden commit"
    );

    for args in [&["--remote", "team"][..], &["team", "file:///team.git"][..]] {
        let (ok, out) = run_guard_args(g.path(), args, Some(&new_branch), &[]);
        assert!(
            !ok,
            "{args:?}: the commit reachable only from `team/archive` must be caught: {out}"
        );
        assert!(
            out.contains("notes/sixth.bin") && out.contains(&leak[..12]),
            "{args:?}: {out}"
        );
        // `refs/remotes/team/main` and the FULL U+2028 refname are the direct tracking refs.
        assert!(
            out.contains("only the 2 tracking ref(s) of remote 'team'"),
            "{args:?}: {out}"
        );
    }
    // Control: the direct U+2028 ref is a real tracking ref of `team`; when it points AT the
    // commit, that commit is on the destination and its verified id excludes it.
    scratch_git(g.path(), &["update-ref", tricky, &leak]);
    let (ok, out) = run_guard_args(g.path(), &["--remote", "team"], Some(&new_branch), &[]);
    assert!(ok, "{out}");
    assert!(out.contains("inspected 1 commit(s)"), "{out}");
}

/// Float scalar `key` of `ckpt` (`None` when absent).
fn float_scalar(engine: &str, ckpt: &CapturedObservation, key: &str) -> Option<f64> {
    match ckpt.scalars.get(&scalar_key::scalar(key)) {
        Some(ScalarValue::Float(v)) => Some(*v),
        None => None,
        other => panic!("{engine} {key}: {other:?}"),
    }
}

/// String scalar `key` of `ckpt`.
fn string_scalar(engine: &str, ckpt: &CapturedObservation, key: &str) -> String {
    match ckpt.scalars.get(&scalar_key::scalar(key)) {
        Some(ScalarValue::String(s)) => s.clone(),
        other => panic!("{engine} {key}: {other:?}"),
    }
}

/// P1 (live): the STANDALONE `numlist` command is dispatched in Rustata and matches
/// Stata 19.5: `1/2500` (2500 elements) and `5(2)1` (`5 3 1`) succeed; `1/2501`, `20001(2)1`,
/// `1/1e12` and `1/1000 1/1000 1/1000` are r(123); every option (`min`, `max`, `integer`,
/// `range`, `sort`, `ascending`, `descending`, `missingokay`) validates with Stata's return
/// codes, and a malformed argument / option (r(101) / r(198)) leaves the previous `r()` intact
/// while every other failure clears it.
#[test]
fn w2_review6_standalone_numlist_matches_both_engines() {
    // (tag, arguments, rc, r(numlist) afterwards; "7 8 9" is the r() set just before).
    let cases: [(&str, &str, f64, &str); 32] = [
        ("small", "\"5(2)1\"", 0.0, "5 3 1"),
        ("over", "\"1/2501\"", 123.0, ""),
        ("stepped", "\"20001(2)1\"", 123.0, ""),
        ("huge", "\"1/1e12\"", 123.0, ""),
        ("combined", "\"1/1000 1/1000 1/1000\"", 123.0, ""),
        ("minok", "\"1 2 3\", min(3) max(3)", 0.0, "1 2 3"),
        ("min", "\"1 2 3\", min(4)", 122.0, ""),
        ("max", "\"1 2 3\", max(2)", 123.0, ""),
        ("int", "\"1.5 2\", integer", 126.0, ""),
        ("intok", "\"1 2\", int", 0.0, "1 2"),
        ("range", "\"1 5 10\", range(>=1 <=5)", 125.0, ""),
        ("rangeok", "\"1 5 10\", r(>0 <11)", 0.0, "1 5 10"),
        ("sort", "\"3 1 2\", sort", 0.0, "1 2 3"),
        ("asc", "\"3 1 2\", ascending", 124.0, ""),
        ("ascok", "\"1 2 3\", asc", 0.0, "1 2 3"),
        ("desc", "\"1 2 2\", descending", 124.0, ""),
        ("descok", "\"3 2 1\", desc", 0.0, "3 2 1"),
        ("miss", "\"1 . 3\"", 127.0, ""),
        ("missok", "\"1 . 3\", missingokay", 0.0, "1 . 3"),
        ("misssort", "\"2 .b .a 1\", miss sort", 0.0, "1 2 .a .b"),
        ("order1", "\"1 . 1.5\", integer", 127.0, ""),
        ("order2", "\"5 1\", range(>=2) ascending", 124.0, ""),
        ("order3", "\"1/2501\", range(<=5)", 125.0, ""),
        ("order4", "\"1 2 1.5\", max(2) integer", 123.0, ""),
        (
            "fmt",
            "\"1e20 123456789012 -0 0.1(0.1)0.3\"",
            0.0,
            "1.00000000e+20 123456789012 0 .1 .2 .3",
        ),
        ("empty", "\"\"", 122.0, ""),
        ("bad", "\"abc\"", 121.0, ""),
        ("unquoted", "1/3", 101.0, "7 8 9"),
        ("twoargs", "\"1 2\" \"3\"", 101.0, "7 8 9"),
        ("badopt", "\"1 2\", sor", 198.0, "7 8 9"),
        ("maxzero", "\"1 2\", max(0)", 198.0, "7 8 9"),
        ("both", "\"1 2\", ascending descending", 198.0, "7 8 9"),
    ];
    let mut script = String::new();
    let mut keys = Vec::new();
    for (tag, args, _, _) in cases {
        script.push_str(&format!(
            "numlist \"7 8 9\"\ncapture numlist {args}\nscalar rc_{tag} = _rc\nscalar s_{tag} = \"`r(numlist)'\"\n"
        ));
        keys.push(format!("rc_{tag}"));
        keys.push(format!("s_{tag}"));
    }
    script.push_str(
        "capture numlist \"1/2500\"\nscalar rc_full = _rc\nlocal nl \"`r(numlist)'\"\nlocal nw : word count `nl'\nscalar n_full = `nw'\nscalar last_full = word(\"`nl'\", -1)\n* @OBSERVE\n",
    );
    keys.extend(["rc_full", "n_full", "last_full"].map(String::from));
    let case = DiffCase::workflow("w2_r6_numlist_cmd", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    validate_case(&case).unwrap();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        for (tag, args, rc, list) in cases {
            assert_eq!(
                float_scalar(&name, ckpt, &format!("rc_{tag}")),
                Some(rc),
                "{name}: numlist {args}"
            );
            assert_eq!(
                string_scalar(&name, ckpt, &format!("s_{tag}")),
                list,
                "{name}: numlist {args} -> r(numlist)"
            );
        }
        assert_eq!(float_scalar(&name, ckpt, "rc_full"), Some(0.0), "{name}");
        assert_eq!(float_scalar(&name, ckpt, "n_full"), Some(2500.0), "{name}");
        assert_eq!(string_scalar(&name, ckpt, "last_full"), "2500", "{name}");
    }
}

/// P1 (live): `foreach ... of numlist` holds at most 1600 elements in Stata 19.5 and
/// Rustata: `1/1600` runs 1600 iterations, while `1/1601`, `1/2500`, `1/800 1/801` and the
/// equally long `1000001/1001601` stop with r(123) BEFORE the first iteration.
#[test]
fn w2_review6_foreach_numlist_cap_is_1600_in_both_engines() {
    let loops = [
        ("a", "1/1600", 0.0, 1600.0),
        ("b", "1/1601", 123.0, 0.0),
        ("c", "1/2500", 123.0, 0.0),
        ("d", "1/1000 1001/1600", 0.0, 1600.0),
        ("e", "1/800 1/801", 123.0, 0.0),
        ("f", "1000001/1001600", 0.0, 1600.0),
        ("g", "1000001/1001601", 123.0, 0.0),
    ];
    let mut script = String::new();
    let mut keys = Vec::new();
    let mut case_files = Vec::new();
    for (tag, spec, _, _) in loops {
        script.push_str(&format!(
            "scalar it_{tag} = 0\ncapture do fe_{tag}.do\nscalar rc_{tag} = _rc\n"
        ));
        case_files.push((
            format!("fe_{tag}.do"),
            format!("foreach i of numlist {spec} {{\n    scalar it_{tag} = it_{tag} + 1\n}}\n"),
        ));
        keys.push(format!("rc_{tag}"));
        keys.push(format!("it_{tag}"));
    }
    script.push_str("scalar done = 1\n* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r6_foreach_cap", script)
        .optional_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    validate_case(&case).unwrap();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        for (tag, spec, rc, iterations) in loops {
            assert_eq!(
                float_scalar(&name, ckpt, &format!("rc_{tag}")),
                Some(rc),
                "{name}: foreach of numlist {spec}"
            );
            assert_eq!(
                float_scalar(&name, ckpt, &format!("it_{tag}")),
                Some(iterations),
                "{name}: iterations of foreach of numlist {spec}"
            );
        }
    }
}

/// P1 (live): a single-line `if(` / `else if(` without a blank dispatches exactly
/// like Stata 19.5 in Rustata: `if(1) scalar x = 7` runs (rc 0), `if(0) scalar x = 9` skips
/// (rc 0), `else if(1)` / `else if(0)` follow the else chain, and a juxtaposed
/// `if(1)scalar x = 7` (also `if(0)scalar`, `else if(1)scalar`, `if (1)scalar`) is r(133)
/// whatever its truth value; `if(1)` alone is r(100) and `IF(1)` r(199).
#[test]
fn w2_review6_if_paren_single_line_matches_both_engines() {
    let cases: [(&str, &str, f64, f64); 16] = [
        ("a", "if(1) scalar x = 7\n", 0.0, 7.0),
        ("b", "if(0) scalar x = 9\n", 0.0, 0.0),
        ("c", "if(1)scalar x = 7\n", 133.0, 0.0),
        ("d", "if(0)scalar x = 9\n", 133.0, 0.0),
        (
            "e",
            "if 0 scalar x = 1\nelse if(1) scalar x = 3\n",
            0.0,
            3.0,
        ),
        (
            "f",
            "if 0 scalar x = 1\nelse if(0) scalar x = 3\n",
            0.0,
            0.0,
        ),
        (
            "g",
            "if 0 scalar x = 1\nelse if(1)scalar x = 3\n",
            133.0,
            0.0,
        ),
        ("h", "if 1 scalar x = 1\nelse if(1)scalar x = 3\n", 0.0, 1.0),
        ("i", "if(2>1) scalar x = 8\n", 0.0, 8.0),
        ("j", "if(1)==1 scalar x = 5\n", 0.0, 5.0),
        ("k", "if (1)scalar x = 7\n", 133.0, 0.0),
        ("l", "quietly if(1) scalar x = 7\n", 0.0, 7.0),
        ("m", "if(1) if(1) scalar x = 7\n", 0.0, 7.0),
        ("n", "if(1)\n", 100.0, 0.0),
        ("o", "IF(1) scalar x = 7\n", 199.0, 0.0),
        ("p", "if(1)(1) scalar x = 6\n", 133.0, 0.0),
    ];
    let mut script = String::new();
    let mut keys = Vec::new();
    let mut case_files = Vec::new();
    for (tag, body, _, _) in cases {
        script.push_str(&format!(
            "scalar x = 0\ncapture do if_{tag}.do\nscalar rc_{tag} = _rc\nscalar x_{tag} = x\n"
        ));
        case_files.push((format!("if_{tag}.do"), format!("scalar x = 0\n{body}")));
        keys.push(format!("rc_{tag}"));
        keys.push(format!("x_{tag}"));
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r6_if_paren", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    validate_case(&case).unwrap();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(&case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        for (tag, body, rc, x) in cases {
            assert_eq!(
                float_scalar(&name, ckpt, &format!("rc_{tag}")),
                Some(rc),
                "{name}: {body:?} rc"
            );
            assert_eq!(
                float_scalar(&name, ckpt, &format!("x_{tag}")),
                Some(x),
                "{name}: {body:?} x"
            );
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Review #7
// ---------------------------------------------------------------------------------------------

/// Commit N-1 adding `payload` at `notes/<name>.bin` together with its ONLY manifest pin, then
/// commit N removing both again (a clean tip). Returns `(leak, tip)`.
fn guard_leak_then_clean(g: &GuardRepo, name: &str, payload: &[u8]) -> (String, String) {
    let manifest_rel = "tests/replication_bundles/manifest.json";
    let original = fs::read(g.path().join(manifest_rel)).unwrap();
    let mut manifest: serde_json::Value = serde_json::from_slice(&original).unwrap();
    manifest["workflows"][0]["input_files"]
        .as_array_mut()
        .unwrap()
        .push(
            serde_json::json!({"path": format!("data/{name}.csv"), "sha256": sha256_hex(payload)}),
        );
    write_rel(
        g.path(),
        manifest_rel,
        serde_json::to_string_pretty(&manifest).unwrap().as_bytes(),
    );
    let payload_rel = format!("notes/{name}.bin");
    write_rel(g.path(), &payload_rel, payload);
    let leak = commit_all(g.path(), "payload + pin");
    write_rel(g.path(), manifest_rel, &original);
    fs::remove_file(g.path().join(&payload_rel)).unwrap();
    let tip = commit_all(g.path(), "drop payload + pin");
    (leak, tip)
}

/// The pre-push hook's ref-update lines are parsed as RAW BYTES -- records
/// split on b"\n" (an optional trailing b"\r" dropped), fields on the ASCII space only. Git
/// allows U+2028, U+0085 and U+00A0 inside a refname (`git check-ref-format` accepts each),
/// which the former text parsing (`str.splitlines()` + `str.split()`) cut into extra records or
/// fields. Every such pushed ref is now taken verbatim: a clean push passes with its commits
/// inspected, a pinned payload pushed under it is caught, and a genuinely malformed line (TAB
/// separator, three fields, empty field, abbreviated object id) still fails closed.
#[test]
fn w2_review7_pre_push_guard_parses_hook_stdin_byte_exactly() {
    let g = guard_repo();
    let base = g.base.clone();
    write_rel(g.path(), "notes/clean.txt", b"w2 review7 clean follow-up\n");
    let clean = commit_all(g.path(), "clean follow-up");
    let zero = "0".repeat(40);
    let refnames = [
        "refs/heads/feature\u{2028}x",
        "refs/heads/feature\u{85}x",
        "refs/heads/feature\u{a0}x",
    ];
    for refname in refnames {
        scratch_git(g.path(), &["check-ref-format", refname]);
        for (remote_oid, eol) in [
            (&base, "\n"),
            (&base, "\r\n"),
            (&zero, "\n"),
            (&zero, "\r\n"),
        ] {
            let line = format!("{refname} {clean} {refname} {remote_oid}{eol}");
            let (ok, out) = run_guard_args(g.path(), &["--remote", "origin"], Some(&line), &[]);
            assert!(ok, "{refname:?} {eol:?}: {out}");
            assert!(
                out.contains("(1 ref update(s);") && out.contains("inspected 1 commit(s)"),
                "{refname:?} {eol:?}: {out}"
            );
        }
    }
    // Two such updates in one push (CRLF-terminated) are two records.
    let two = format!(
        "{a} {clean} {a} {zero}\r\n{b} {clean} {b} {base}\r\n",
        a = refnames[0],
        b = refnames[1]
    );
    let (ok, out) = run_guard_args(g.path(), &["--remote", "origin"], Some(&two), &[]);
    assert!(ok && out.contains("(2 ref update(s);"), "{out}");

    // A pinned payload pushed under such a refname is inspected and caught.
    let (leak, tip) = guard_leak_then_clean(
        &g,
        "seventh",
        b"w2 review7 payload pushed under a U+2028 refname\nid,v\n9,10\n",
    );
    for refname in refnames {
        for remote_oid in [&base, &zero] {
            let line = format!("{refname} {tip} {refname} {remote_oid}\r\n");
            let (ok, out) = run_guard_args(g.path(), &["--remote", "origin"], Some(&line), &[]);
            assert!(!ok, "{refname:?}: the payload commit must be caught: {out}");
            assert!(
                out.contains("notes/seventh.bin") && out.contains(&leak[..12]),
                "{refname:?}: {out}"
            );
            assert!(!out.contains("malformed"), "{refname:?}: {out}");
        }
    }
    // Genuinely malformed records still fail closed.
    for line in [
        format!("refs/heads/a\t{clean} refs/heads/a {zero}\n"),
        format!("refs/heads/a {clean} refs/heads/a\n"),
        format!("refs/heads/a  {clean} refs/heads/a {zero}\n"),
        format!("refs/heads/a {} refs/heads/a {zero}\n", &clean[..12]),
        format!("refs/heads/a {clean} refs/heads/a {zero} extra\n"),
    ] {
        let (ok, out) = run_guard_args(g.path(), &["--remote", "origin"], Some(&line), &[]);
        assert!(
            !ok && out.contains("malformed ref update line"),
            "{line:?}: {out}"
        );
    }
}

/// run DIRECTLY without a destination (no arguments, empty or no stdin), the
/// guard excludes only the verified commit ids of DIRECT commit refs under `refs/remotes/`,
/// collected with the raw-byte, NUL-framed `for-each-ref` reader -- never git's `--remotes`,
/// which follows a symbolic `refs/remotes/zzz/HEAD -> refs/heads/parked` (and peels a tag
/// object behind a direct ref) to a LOCAL, never-pushed commit and so hides it. A pinned
/// payload reachable only from that local branch is inspected and caught.
#[test]
fn w2_review7_pre_push_guard_direct_mode_ignores_symbolic_remote_refs() {
    let g = guard_repo();
    let (leak, tip) = guard_leak_then_clean(
        &g,
        "seventh_direct",
        b"w2 review7 payload behind a symbolic remote ref\nid,v\n11,12\n",
    );
    scratch_git(g.path(), &["branch", "parked", &leak]);
    scratch_git(
        g.path(),
        &["symbolic-ref", "refs/remotes/zzz/HEAD", "refs/heads/parked"],
    );
    scratch_git(
        g.path(),
        &["tag", "-a", "-m", "parked tag", "parked-tag", &leak],
    );
    let tag_object = scratch_git(g.path(), &["rev-parse", "refs/tags/parked-tag"]);
    assert_ne!(tag_object, leak, "an annotated tag is its own object");
    scratch_git(
        g.path(),
        &["update-ref", "refs/remotes/zzz/tagged", &tag_object],
    );
    scratch_git(g.path(), &["tag", "-d", "parked-tag"]);
    let listing = scratch_git(
        g.path(),
        &[
            "for-each-ref",
            "--format=%(symref)|%(objecttype)|%(refname)",
            "refs/remotes/",
        ],
    );
    // (Newer git also records the symbolic `refs/remotes/origin/HEAD -> origin/main` on fetch;
    // it resolves to the already-excluded base and, being symbolic, is skipped as well.)
    let listing: Vec<&str> = listing
        .lines()
        .filter(|line| *line != "refs/remotes/origin/main|commit|refs/remotes/origin/HEAD")
        .collect();
    assert_eq!(
        listing,
        [
            "|commit|refs/remotes/origin/main",
            "refs/heads/parked|commit|refs/remotes/zzz/HEAD",
            "|tag|refs/remotes/zzz/tagged",
        ]
    );
    // An attack vector: `--remotes` resolves the symbolic ref (and peels the tag) to the
    // local, never-pushed commit, so the former `rev-list HEAD --not --remotes` skipped it.
    assert_eq!(
        scratch_git(g.path(), &["rev-list", "HEAD", "--not", "--remotes"]),
        tip,
        "`--remotes` hides the payload commit"
    );
    for stdin in [None, Some("")] {
        let (ok, out) = run_guard(g.path(), stdin, &[]);
        assert!(
            !ok,
            "{stdin:?}: the commit reachable only from a local branch must be caught: {out}"
        );
        assert!(
            out.contains("notes/seventh_direct.bin") && out.contains(&leak[..12]),
            "{stdin:?}: {out}"
        );
        // Only `refs/remotes/origin/main` (the base commit) is excluded.
        assert!(
            out.contains("excludes 1 verified commit id(s) of direct refs/remotes/ tracking refs"),
            "{stdin:?}: {out}"
        );
        assert!(out.contains("inspected 2 commit(s)"), "{stdin:?}: {out}");
    }
    // Control: a DIRECT tracking ref at the payload commit means it is on a remote; its
    // verified id excludes it and only the clean tip is inspected.
    scratch_git(g.path(), &["update-ref", "refs/remotes/zzz/main", &leak]);
    let (ok, out) = run_guard(g.path(), None, &[]);
    assert!(ok, "{out}");
    assert!(
        out.contains("excludes 2 verified commit id(s) of direct refs/remotes/ tracking refs")
            && out.contains("inspected 1 commit(s)"),
        "{out}"
    );
}

/// Run `case` (one `* @OBSERVE` checkpoint, completing with rc 0) in every engine and apply
/// `check` to each checkpoint; every failed expectation of every engine is reported at once.
fn check_every_engine(
    case: &DiffCase,
    check: impl Fn(&str, &CapturedObservation, &mut Vec<String>),
) {
    validate_case(case).unwrap();
    let mut failures = Vec::new();
    for engine in engines() {
        let name = engine.name().to_string();
        let run = engine
            .execute_run(case)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let ckpt = &run.checkpoints[0];
        assert!(ckpt.completed && ckpt.observed_rc == 0, "{name}: {ckpt:?}");
        check(&name, ckpt, &mut failures);
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

fn expect_eq<T: PartialEq + std::fmt::Debug>(
    failures: &mut Vec<String>,
    what: String,
    got: T,
    want: T,
) {
    if got != want {
        failures.push(format!("{what}: got {got:?}, want {want:?}"));
    }
}

/// P1 (live): the standalone `numlist` lexes and validates INCREMENTALLY, exactly as
/// Stata 19.5 does. Blanks may precede an option's `(` (`max (2)`, `min (1)`, `range (>0)`) and
/// an unbalanced option parenthesis is r(100) with `r()` untouched. `1-2`, `1+2`, `1.5-2`,
/// `1/3-5`, `1e5-2` and `3to9` are single malformed words (r(121)), while `1 -2`, `1/-2`,
/// `1(-1)-2`, `1 / 3` and `1 (1) 3` are numbers and ranges. Each element is produced and
/// checked before the next word is read (`"1.2 bad", integer` is r(126), `"./3"` r(127),
/// `"1 2 3 4-5", max(2)` r(123)), and `to` continues the previous element's step.
#[test]
fn w2_review7_standalone_numlist_lexes_incrementally_in_both_engines() {
    // (tag, arguments, rc, r(numlist) afterwards; "7 8 9" is the r() set just before).
    let cases: &[(&str, &str, f64, &str)] = &[
        ("maxsp", "\"1 2\", max (2)", 0.0, "1 2"),
        ("minsp", "\"1 2\", min (1)", 0.0, "1 2"),
        ("rangesp", "\"1 2\", range (>0)", 0.0, "1 2"),
        ("tabsp", "\"1 2\", max\t(2) min  (2)", 0.0, "1 2"),
        ("maxsp3", "\"1 2 3\", max (2)", 123.0, ""),
        ("rangesp0", "\"0 1\", range (>0)", 125.0, ""),
        ("unbal", "\"1 2\", max(2", 100.0, "7 8 9"),
        ("unbalsp", "\"1 2\", range (>0", 100.0, "7 8 9"),
        ("dash", "\"1-2\"", 121.0, ""),
        ("negsp", "\"1 -2\"", 0.0, "1 -2"),
        ("plus", "\"1+2\"", 121.0, ""),
        ("decdash", "\"1.5-2\"", 121.0, ""),
        ("rdash", "\"1/3-5\"", 121.0, ""),
        ("edash", "\"1e5-2\"", 121.0, ""),
        ("slashneg", "\"1/-2\"", 0.0, "1 0 -1 -2"),
        ("stepneg", "\"1(-1)-2\"", 0.0, "1 0 -1 -2"),
        ("blanks", "\"1 / 3\"", 0.0, "1 2 3"),
        ("blanks2", "\"1 (1) 3\"", 0.0, "1 2 3"),
        ("intbad", "\"1.2 bad\", integer", 126.0, ""),
        ("intword", "\"1.2-3\", integer", 121.0, ""),
        ("maxword", "\"1 2-3\", max(1)", 121.0, ""),
        ("maxinc", "\"1 2 3 4-5\", max(2)", 123.0, ""),
        ("missrng", "\"./3\"", 127.0, ""),
        ("to", "\"1/3 5 to 9\"", 0.0, "1 2 3 5 7 9"),
        ("toeq", "\"1 3 to 3\"", 121.0, ""),
        ("toshort", "\"1 3 to 4\"", 0.0, "1 3"),
        ("toupper", "\"1 3 To 9\"", 121.0, ""),
        ("toglued", "\"1 3to9\"", 121.0, ""),
        ("toglued2", "\"1 3 to9\"", 121.0, ""),
        ("tocomma", "\"1,3 to 9\"", 0.0, "1 3 5 7 9"),
    ];
    let mut script = String::new();
    let mut keys = Vec::new();
    for (tag, args, _, _) in cases {
        script.push_str(&format!(
            "numlist \"7 8 9\"\ncapture numlist {args}\nscalar rc_{tag} = _rc\nscalar s_{tag} = \"`r(numlist)'\"\n"
        ));
        keys.push(format!("rc_{tag}"));
        keys.push(format!("s_{tag}"));
    }
    script.push_str("* @OBSERVE\n");
    let case = DiffCase::workflow("w2_r7_numlist_lexing", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    check_every_engine(&case, |name, ckpt, failures| {
        for (tag, args, rc, list) in cases {
            expect_eq(
                failures,
                format!("{name}: numlist {args} rc"),
                float_scalar(name, ckpt, &format!("rc_{tag}")),
                Some(*rc),
            );
            expect_eq(
                failures,
                format!("{name}: numlist {args} -> r(numlist)"),
                string_scalar(name, ckpt, &format!("s_{tag}")),
                list.to_string(),
            );
        }
    });
}

/// P1 (live): range endpoints follow ONE exact rule in `foreach ... of numlist`, the
/// standalone `numlist` and `syntax ..., v(numlist)`, matching Stata 19.5: an endpoint just
/// short of an integer never reaches it (`1/1600.999999995` runs 1600 iterations,
/// `1/2500.9999999995` has 2500 elements, where a fixed 1e-9 epsilon added one more and hit
/// r(123)), an endpoint that rounds to the integer is that integer (`1/1600.9999999999999` and
/// `1/2500.9999999999999` are r(123)), and the rounding overshoot of a decimal step is
/// forgiven only within `1e-14 * (span + step)` (`0(0.1)1` has 11 elements, `1(0.2)2` 6,
/// `0(0.25)2.4999999999999734` 11 but `0(0.25)2.4999999999999725` 10).
#[test]
fn w2_review7_numlist_range_endpoints_match_both_engines() {
    // (tag, numlist, rc, element count, last element).
    let loops: &[(&str, &str, f64, f64, &str)] = &[
        ("fa", "1/1600.999999995", 0.0, 1600.0, "1600"),
        ("fb", "1/1600.99999999", 0.0, 1600.0, "1600"),
        ("fc", "1/1600.9999999999999", 123.0, 0.0, ""),
        ("fd", "0(0.1)1", 0.0, 11.0, "1"),
        ("fe", "1(0.2)2", 0.0, 6.0, "2"),
        ("ff", "0(0.25)2.4999999999999725", 0.0, 10.0, "2.25"),
    ];
    let lists: &[(&str, &str, f64, f64, &str)] = &[
        ("na", "1/2500.9999999995", 0.0, 2500.0, "2500"),
        ("nb", "1/2500.99999999995", 0.0, 2500.0, "2500"),
        ("nc", "1/2500.9999999999999", 123.0, 0.0, ""),
        ("nd", "0(0.1)1", 0.0, 11.0, "1"),
        ("ne", "1(0.2)2", 0.0, 6.0, "2"),
        ("nf", "0(0.25)2.4999999999999734", 0.0, 11.0, "2.5"),
        ("ng", "0(0.25)2.4999999999999725", 0.0, 10.0, "2.25"),
        ("nh", "0(0.07)7", 0.0, 101.0, "7"),
        ("ni", "0(0.1)3", 0.0, 31.0, "3"),
        ("nj", "0.1(0.1)0.3", 0.0, 3.0, ".3"),
        ("nk", "0(0.1)0.3", 0.0, 4.0, ".3"),
    ];
    let syntaxes: &[(&str, &str, f64, f64, &str)] = &[
        ("sa", "1/2500.9999999995", 0.0, 2500.0, "2500"),
        ("sb", "1/2500.99999999995", 0.0, 2500.0, "2500"),
        ("sc", "1/2500.9999999999999", 123.0, 0.0, ""),
        ("sd", "0(0.1)1", 0.0, 11.0, "1"),
        ("se", "1(0.2)2", 0.0, 6.0, "2"),
        ("sf", "0(0.25)2.4999999999999725", 0.0, 10.0, "2.25"),
    ];
    let mut script = String::from(
        "program define w2r7nl\n    syntax , v(numlist)\n    local n : word count `v'\n    scalar w2r7n = `n'\n    scalar w2r7l = word(\"`v'\", -1)\nend\n",
    );
    let mut case_files = Vec::new();
    for (tag, spec, _, _, _) in loops {
        script.push_str(&format!(
            "scalar n_{tag} = 0\nscalar l_{tag} = \"\"\ncapture do fe_{tag}.do\nscalar rc_{tag} = _rc\n"
        ));
        case_files.push((
            format!("fe_{tag}.do"),
            format!(
                "foreach i of numlist {spec} {{\n    scalar n_{tag} = n_{tag} + 1\n    scalar l_{tag} = \"`i'\"\n}}\n"
            ),
        ));
    }
    for (tag, spec, _, _, _) in lists {
        script.push_str(&format!(
            "capture numlist \"{spec}\"\nscalar rc_{tag} = _rc\nlocal nl \"`r(numlist)'\"\nlocal nw : word count `nl'\nscalar n_{tag} = `nw'\nscalar l_{tag} = word(\"`nl'\", -1)\n"
        ));
    }
    for (tag, spec, _, _, _) in syntaxes {
        script.push_str(&format!(
            "scalar w2r7n = 0\nscalar w2r7l = \"\"\ncapture w2r7nl, v({spec})\nscalar rc_{tag} = _rc\nscalar n_{tag} = w2r7n\nscalar l_{tag} = w2r7l\n"
        ));
    }
    script.push_str("* @OBSERVE\n");
    let all: Vec<_> = loops
        .iter()
        .map(|c| ("foreach i of numlist", c))
        .chain(lists.iter().map(|c| ("numlist", c)))
        .chain(syntaxes.iter().map(|c| ("syntax v(numlist)", c)))
        .collect();
    let keys: Vec<String> = all
        .iter()
        .flat_map(|(_, (tag, ..))| ["rc", "n", "l"].map(|k| format!("{k}_{tag}")))
        .collect();
    let mut case = DiffCase::workflow("w2_r7_numlist_endpoints", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    check_every_engine(&case, |name, ckpt, failures| {
        for (kind, (tag, spec, rc, count, last)) in &all {
            expect_eq(
                failures,
                format!("{name}: {kind} {spec} rc"),
                float_scalar(name, ckpt, &format!("rc_{tag}")),
                Some(*rc),
            );
            expect_eq(
                failures,
                format!("{name}: {kind} {spec} element count"),
                float_scalar(name, ckpt, &format!("n_{tag}")),
                Some(*count),
            );
            expect_eq(
                failures,
                format!("{name}: {kind} {spec} last element"),
                string_scalar(name, ckpt, &format!("l_{tag}")),
                last.to_string(),
            );
        }
    });
}

/// P1 (live): a COMPOUND single-line condition whose last operand is a parenthesized
/// expression glued to the command word is juxtaposition, r(133), in Stata 19.5 and Rustata --
/// the classifier scans across blanks next to binary / logical operators and across
/// parenthesized operands: `if(1) & (1)scalar x = 1`, `else if(1) & (1)scalar ...`,
/// `if (1) & (1)scalar ...`, `if(0) | (1)scalar ...` (whatever the truth value), while the same
/// conditions followed by a blank run the command.
#[test]
fn w2_review7_compound_if_paren_conditions_match_both_engines() {
    let cases: &[(&str, &str, f64, f64)] = &[
        ("a", "if(1) & (1)scalar x = 1\n", 133.0, 0.0),
        (
            "b",
            "if 0 scalar x = 2\nelse if(1) & (1)scalar x = 1\n",
            133.0,
            0.0,
        ),
        ("c", "if (1) & (1)scalar x = 1\n", 133.0, 0.0),
        ("d", "if(0) | (1)scalar x = 1\n", 133.0, 0.0),
        ("e", "if 1 & (1)scalar x = 1\n", 133.0, 0.0),
        ("f", "if (1) + 1 > (1)scalar x = 1\n", 133.0, 0.0),
        ("g", "if(1)&(1)scalar x = 1\n", 133.0, 0.0),
        ("h", "if (1) & (1) & (1)scalar x = 1\n", 133.0, 0.0),
        ("i", "if (1) == (1)scalar x = 1\n", 133.0, 0.0),
        ("j", "if(0) & (1)scalar x = 1\n", 133.0, 0.0),
        ("k", "if(1) & (1) scalar x = 1\n", 0.0, 1.0),
        ("l", "if(1) & 1 scalar x = 1\n", 0.0, 1.0),
        ("m", "if(0) | (1) scalar x = 1\n", 0.0, 1.0),
        ("n", "if(1) & (0) scalar x = 1\n", 0.0, 0.0),
        (
            "o",
            "if 0 scalar x = 2\nelse if(1) & (1) scalar x = 1\n",
            0.0,
            1.0,
        ),
        ("p", "if (1) & (1) scalar x = 1\n", 0.0, 1.0),
    ];
    let mut script = String::new();
    let mut keys = Vec::new();
    let mut case_files = Vec::new();
    for (tag, body, _, _) in cases {
        script.push_str(&format!(
            "scalar x = 0\ncapture do if_{tag}.do\nscalar rc_{tag} = _rc\nscalar x_{tag} = x\n"
        ));
        case_files.push((format!("if_{tag}.do"), format!("scalar x = 0\n{body}")));
        keys.push(format!("rc_{tag}"));
        keys.push(format!("x_{tag}"));
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r7_compound_if", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    check_every_engine(&case, |name, ckpt, failures| {
        for (tag, body, rc, x) in cases {
            expect_eq(
                failures,
                format!("{name}: {body:?} rc"),
                float_scalar(name, ckpt, &format!("rc_{tag}")),
                Some(*rc),
            );
            expect_eq(
                failures,
                format!("{name}: {body:?} x"),
                float_scalar(name, ckpt, &format!("x_{tag}")),
                Some(*x),
            );
        }
    });
}

/// P1 (live):
/// 1. Singleton ranges (`1(1e-17)1`, `1(-1e-17)1`, `1(0)1`, `100(1e-15)100`, `1(1e-16)1`) produce
///    EXACTLY ONE element in `foreach`, standalone `numlist`, and `syntax ..., v(numlist)`, while
///    sub-half-ULP non-singleton ranges (`1(1e-17)1.0000000000000002`, `1(1e-17)2`) return r(123)
///    and `1(0)2` returns r(121).
/// 2. Standalone `numlist` checks `ascending`/`descending` (r(124)) and `range()` (r(125)) on a
///    range start BEFORE parsing the range tail (`2/bad, range(<1)` -> 125, `1 0/bad, ascending`
///    -> 124, `2(1)bad, range(<1)` -> 125, `2(bad)3, range(<1)` -> 125, `1 0 to bad, ascending`
///    -> 124, `0 2/bad, range(<1) descending` -> 124, `1 2 to 1, ascending` -> 124,
///    `1 2 to 0, range(>0)` -> 125), while `integer` and `max()` still wait for the range tail
///    (`1.2/bad, integer` -> 121, `1 2/bad, max(1)` -> 121).
#[test]
fn w2_review8_singleton_ranges_and_incremental_numlist_order_match_both_engines() {
    let ranges: &[(&str, &str, f64, f64)] = &[
        ("s1", "1(1e-17)1", 0.0, 1.0),
        ("s2", "1(-1e-17)1", 0.0, 1.0),
        ("s3", "1(0)1", 0.0, 1.0),
        ("s4", "100(1e-15)100", 0.0, 1.0),
        ("s5", "1(1e-16)1", 0.0, 1.0),
        ("s6", "1(1e-17)1.0000000000000002", 123.0, 0.0),
        ("s7", "1(1e-17)2", 123.0, 0.0),
        ("s8", "1(0)2", 121.0, 0.0),
    ];
    let order_cases: &[(&str, &str, f64)] = &[
        ("o1", "\"2/bad\", range(<1)", 125.0),
        ("o2", "\"1 0/bad\", ascending", 124.0),
        ("o3", "\"2(1)bad\", range(<1)", 125.0),
        ("o4", "\"2(bad)3\", range(<1)", 125.0),
        ("o5", "\"2(0)3\", range(<1)", 125.0),
        ("o6", "\"1 0 to bad\", ascending", 124.0),
        ("o7", "\"1 0 : bad\", ascending", 124.0),
        ("o8", "\"0 2/bad\", range(<1) descending", 124.0),
        ("o9", "\"1 0/bad\", range(>0) ascending", 124.0),
        ("o10", "\"1.2/bad\", integer", 121.0),
        ("o11", "\"1 2/bad\", max(1)", 121.0),
        ("o12", "\"1 2/bad\", max(1) range(<2)", 125.0),
        ("o13", "\"1 2 to 1\", ascending", 124.0),
        ("o14", "\"1 2 to 0\", range(>0)", 125.0),
        ("o15", "\"1 2 to 1\"", 121.0),
        ("o16", "\"1 3 to 4\", range(<3.5)", 125.0),
        ("o17", "\"1 3 to 4.5\", integer", 0.0),
        ("o18", "\"1/2.5\", range(<2.2)", 125.0),
        ("o19", "\"1(2)4\", range(<3.5)", 125.0),
        ("o20", "\"1 2 to 2\", ascending", 121.0),
        ("o21", "\"1 2 to 1.5\", ascending", 124.0),
    ];
    let mut script = String::from(
        "program define w2r8syn\n    syntax , v(numlist)\n    local n : word count `v'\n    scalar w2r8n = `n'\nend\n",
    );
    let mut keys = Vec::new();
    let mut case_files = Vec::new();
    for (tag, spec, _, _) in ranges {
        script.push_str(&format!(
            "scalar fe_n_{tag} = 0\ncapture do fe_{tag}.do\nscalar fe_rc_{tag} = _rc\n"
        ));
        case_files.push((
            format!("fe_{tag}.do"),
            format!("foreach i of numlist {spec} {{\n    scalar fe_n_{tag} = fe_n_{tag} + 1\n}}\n"),
        ));
        script.push_str(&format!(
            "capture numlist \"{spec}\"\nscalar nl_rc_{tag} = _rc\nlocal nl \"`r(numlist)'\"\nlocal nw : word count `nl'\nscalar nl_n_{tag} = `nw'\n"
        ));
        script.push_str(&format!(
            "scalar w2r8n = 0\ncapture w2r8syn, v({spec})\nscalar sy_rc_{tag} = _rc\nscalar sy_n_{tag} = w2r8n\n"
        ));
        for prefix in ["fe_rc", "fe_n", "nl_rc", "nl_n", "sy_rc", "sy_n"] {
            keys.push(format!("{prefix}_{tag}"));
        }
    }
    for (tag, args, _) in order_cases {
        script.push_str(&format!(
            "capture numlist {args}\nscalar ord_rc_{tag} = _rc\n"
        ));
        keys.push(format!("ord_rc_{tag}"));
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r8_singleton_and_order", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    check_every_engine(&case, |name, ckpt, failures| {
        for (tag, spec, rc, count) in ranges {
            for (kind, rc_k, n_k) in [
                ("foreach", "fe_rc", "fe_n"),
                ("numlist", "nl_rc", "nl_n"),
                ("syntax", "sy_rc", "sy_n"),
            ] {
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} rc"),
                    float_scalar(name, ckpt, &format!("{rc_k}_{tag}")),
                    Some(*rc),
                );
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} count"),
                    float_scalar(name, ckpt, &format!("{n_k}_{tag}")),
                    Some(*count),
                );
            }
        }
        for (tag, args, rc) in order_cases {
            expect_eq(
                failures,
                format!("{name}: numlist {args} rc"),
                float_scalar(name, ckpt, &format!("ord_rc_{tag}")),
                Some(*rc),
            );
        }
    });
}

/// P1 (live):
/// 1. Numlist range expansion steps iteratively (`x += step`) across `foreach`, standalone
///    `numlist`, and `syntax ..., v(numlist)`: at the `2^53` ULP boundary,
///    `9007199254740991(2)9007199254740996` produces 4 elements (`2^53-1`, `2^53`, `2^53+2`,
///    `2^53+4`), `9007199254740991/9007199254740992` stalls at `2^53 + 1 == 2^53` and returns
///    r(123), and descending `9007199254740992/9007199254740991` produces 2 elements.
/// 2. Range endpoints check `range()` (r(125)) BEFORE `ascending`/`descending` (r(124)), and
///    `to`/`:` endpoints run that check BEFORE validating the preceding anchor (`1 to 3`,
///    `descending range(<2)` -> 125; `1 to 3, descending` -> 124; `1 to 3, ascending` -> 121;
///    `1/2, descending range(<2)` -> 125; `1 2 to 0, ascending range(>0)` -> 125;
///    `1 2 to 0, descending range(>0)` -> 124). Elements emitted inside a validated range do
///    not spuriously re-fail range/order checks (`0(0.1)0.3, range(>=0 <=0.3)` -> 0,
///    `1(1e-17)2, ascending` -> 123).
#[test]
fn w2_review9_iterative_range_stepping_and_endpoint_order_match_both_engines() {
    let ranges: &[(&str, &str, f64, f64)] = &[
        ("b1", "9007199254740991(2)9007199254740996", 0.0, 4.0),
        ("b2", "9007199254740991/9007199254740992", 123.0, 0.0),
        ("b3", "9007199254740992/9007199254740994", 123.0, 0.0),
        ("b4", "9007199254740992(2)9007199254740996", 0.0, 3.0),
        ("b5", "9007199254740991(2)9007199254740994", 0.0, 3.0),
        ("b6", "9007199254740996(-2)9007199254740991", 0.0, 3.0),
        ("b7", "9007199254740992/9007199254740991", 0.0, 2.0),
        ("b8", "9007199254740991(1.5)9007199254740996", 0.0, 4.0),
        ("b9", "9007199254740991(3)9007199254740996", 0.0, 3.0),
    ];
    let endpoint_cases: &[(&str, &str, f64)] = &[
        ("e1", "\"1/2\", descending range(<2)", 125.0),
        ("e2", "\"1(1)2\", descending range(<2)", 125.0),
        ("e3", "\"1(2)0\", ascending range(>0)", 125.0),
        ("e4", "\"1(2)0\", ascending", 124.0),
        ("e5", "\"2/1\", ascending range(>1)", 125.0),
        ("e6", "\"1/2.5\", descending range(<2.2)", 125.0),
        ("e7", "\"1/2.5\", descending", 124.0),
        ("e8", "\"1 to 3\", range(<2)", 125.0),
        ("e9", "\"1 to 3\", descending", 124.0),
        ("e10", "\"1 to 3\", descending range(<2)", 125.0),
        ("e11", "\"1 to 0\", ascending range(>0)", 125.0),
        ("e12", "\"1 to 3\", ascending", 121.0),
        ("e13", "\"3 to 1\", ascending", 124.0),
        ("e14", "\"1 to 1\", range(<1)", 125.0),
        ("e15", "\"1 to 1\", ascending", 121.0),
        ("e16", "\"1 2 to 0\", ascending range(>0)", 125.0),
        ("e17", "\"1 2 to 0\", descending range(>0)", 124.0),
        ("e18", "\"1 2 to 2\", ascending", 121.0),
        ("e19", "\"1 2 to 2\", ascending range(<2)", 125.0),
        ("e20", "\"1 2 to 2\", descending range(<2)", 124.0),
        ("e21", "\"2(0)3\", descending", 124.0),
        ("e22", "\"2(0)3\", range(<2.5)", 125.0),
        ("e23", "\"2(0)3\", descending range(<2.5)", 125.0),
        (
            "e24",
            "\"9007199254740991/9007199254740992\", ascending",
            123.0,
        ),
        (
            "e25",
            "\"9007199254740991(2)9007199254740996\", ascending",
            0.0,
        ),
        ("e26", "\"1(1e-17)2\", ascending", 123.0),
        ("e27", "\"1(1e-17)2\", max(5) ascending", 123.0),
        ("e28", "\"1.5(1e-17)2\", integer", 126.0),
        ("e29", "\"0(0.1)0.3\", range(>=0 <=0.3)", 0.0),
        ("e30", "\"0(0.07)7\", range(>=0 <=7)", 0.0),
    ];
    let mut script = String::from(
        "program define w2r9syn\n    syntax , v(numlist)\n    local n : word count `v'\n    scalar w2r9n = `n'\nend\n",
    );
    let mut keys = Vec::new();
    let mut case_files = Vec::new();
    for (tag, spec, _, _) in ranges {
        script.push_str(&format!(
            "scalar fe_n_{tag} = 0\ncapture do fe_{tag}.do\nscalar fe_rc_{tag} = _rc\n"
        ));
        case_files.push((
            format!("fe_{tag}.do"),
            format!("foreach i of numlist {spec} {{\n    scalar fe_n_{tag} = fe_n_{tag} + 1\n}}\n"),
        ));
        script.push_str(&format!(
            "capture numlist \"{spec}\"\nscalar nl_rc_{tag} = _rc\nlocal nl \"`r(numlist)'\"\nlocal nw : word count `nl'\nscalar nl_n_{tag} = `nw'\n"
        ));
        script.push_str(&format!(
            "scalar w2r9n = 0\ncapture w2r9syn, v({spec})\nscalar sy_rc_{tag} = _rc\nscalar sy_n_{tag} = w2r9n\n"
        ));
        for prefix in ["fe_rc", "fe_n", "nl_rc", "nl_n", "sy_rc", "sy_n"] {
            keys.push(format!("{prefix}_{tag}"));
        }
    }
    for (tag, args, _) in endpoint_cases {
        script.push_str(&format!(
            "capture numlist {args}\nscalar end_rc_{tag} = _rc\n"
        ));
        keys.push(format!("end_rc_{tag}"));
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r9_iter_range_and_endpoints", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    check_every_engine(&case, |name, ckpt, failures| {
        for (tag, spec, rc, count) in ranges {
            for (kind, rc_k, n_k) in [
                ("foreach", "fe_rc", "fe_n"),
                ("numlist", "nl_rc", "nl_n"),
                ("syntax", "sy_rc", "sy_n"),
            ] {
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} rc"),
                    float_scalar(name, ckpt, &format!("{rc_k}_{tag}")),
                    Some(*rc),
                );
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} count"),
                    float_scalar(name, ckpt, &format!("{n_k}_{tag}")),
                    Some(*count),
                );
            }
        }
        for (tag, args, rc) in endpoint_cases {
            expect_eq(
                failures,
                format!("{name}: numlist {args} rc"),
                float_scalar(name, ckpt, &format!("end_rc_{tag}")),
                Some(*rc),
            );
        }
    });
}

/// P1 (live):
/// 1. Range stepping snaps intermediate steps (`k >= 1`) to nearby integers within
///    `1e-14 * (|end - start| + |step|)` and snaps an exact-multiple final step to `end`:
///    - `1000(0.1)1001` produces 11 elements ending at `1001` across `foreach`, `numlist`, and
///      `syntax ..., v(numlist)`; `1000(0.1)1001.0000000000001` produces 10; `1000(0.1)1000.5`
///      produces 6; `1000(0.1)1000.4` produces 4; `1001(-0.1)1000` produces 11 ending at `1000`;
///    - `0(0.1)249.99999999999997` produces 2500 elements (`rc=0`) in `numlist` and `syntax`
///      while `0(0.1)250` returns `r(123)`;
///    - `1(1000000000)2` never snaps `start` (`k == 0`) to zero: emits `"1"` across all three!
/// 2. Subsequent `ascending` / `descending` checks compare against the exact snapped final
///    element: `0(0.1)1 1/2, ascending range(<2)` -> `124` (and without `range(<2)` -> `124`),
///    `1000(0.1)1001 1001/1002, ascending range(<1002)` -> `124`,
///    `1000(0.05)1001 1001/1002, ascending range(<1002)` -> `124`,
///    `0(0.3)0.9 0.9/1.9, ascending range(<1.9)` -> `124`,
///    `1(-0.1)0 0/-1, descending range(>-1)` -> `124`.
#[test]
fn w2_review10_range_integer_snap_and_endpoint_precision_match_both_engines() {
    // (tag, spec, expected_rc_2500, expected_count_2500, expected_last_str, run_foreach)
    let ranges: &[(&str, &str, f64, f64, &str, bool)] = &[
        ("r1", "1000(0.1)1001", 0.0, 11.0, "1001", true),
        (
            "r2",
            "1000(0.1)1001.0000000000001",
            0.0,
            10.0,
            "1000.9",
            true,
        ),
        ("r3", "1000(0.1)1000.5", 0.0, 6.0, "1000.5", true),
        ("r4", "1000(0.1)1000.4", 0.0, 4.0, "1000.3", true),
        ("r5", "1001(-0.1)1000", 0.0, 11.0, "1000", true),
        ("r6", "1000(0.05)1001", 0.0, 21.0, "1001", true),
        ("r7", "0(0.3)0.9", 0.0, 4.0, ".9", true),
        ("r8", "1(1000000000)2", 0.0, 1.0, "1", true),
        ("r9", "1e-16(1)2", 0.0, 3.0, "2", true),
        ("r10", "0.3(-0.1)0", 0.0, 4.0, "0", true),
        (
            "r11",
            "0(0.1)249.99999999999997",
            0.0,
            2500.0,
            "249.9",
            false,
        ),
        ("r12", "0(0.1)250", 123.0, 0.0, "", false),
        (
            "r13",
            "0(-0.1)-249.99999999999997",
            0.0,
            2500.0,
            "-249.9",
            false,
        ),
        ("r14", "0(-0.1)-250", 123.0, 0.0, "", false),
    ];
    let order_cases: &[(&str, &str, f64)] = &[
        ("c1", "\"0(0.1)1 1/2\", ascending range(<2)", 124.0),
        ("c2", "\"0(0.1)1 1/2\", ascending", 124.0),
        (
            "c3",
            "\"1000(0.1)1001 1001/1002\", ascending range(<1002)",
            124.0,
        ),
        ("c4", "\"1000(0.1)1001 1001/1002\", ascending", 124.0),
        (
            "c5",
            "\"1000(0.05)1001 1001/1002\", ascending range(<1002)",
            124.0,
        ),
        ("c6", "\"0(0.3)0.9 0.9/1.9\", ascending range(<1.9)", 124.0),
        ("c7", "\"1(-0.1)0 0/-1\", descending range(>-1)", 124.0),
        (
            "c8",
            "\"1001(-0.1)1000 1000/999\", descending range(>999)",
            124.0,
        ),
        ("c9", "\"0(0.1)0.85 0.8\", ascending", 0.0),
        ("c10", "\"0(0.1)1.05 1\", ascending", 124.0),
        (
            "c11",
            "\"0.0001(1e10)10000000001 10000000000\", ascending",
            124.0,
        ),
        ("c12", "\"1(1000000000)2 0.5\", ascending", 124.0),
    ];
    let mut script = String::from(
        "program define w2r10syn\n    syntax , v(numlist)\n    local n : word count `v'\n    scalar w2r10n = `n'\n    if `n' > 0 {\n        local last : word `n' of `v'\n        scalar w2r10l = \"`last'\"\n    }\n    else {\n        scalar w2r10l = \"\"\n    }\nend\n",
    );
    let mut keys = Vec::new();
    let mut case_files = Vec::new();
    for (tag, spec, _, _, _, run_fe) in ranges {
        if *run_fe {
            script.push_str(&format!(
                "scalar fe_n_{tag} = 0\nscalar fe_l_{tag} = \"\"\ncapture do fe_{tag}.do\nscalar fe_rc_{tag} = _rc\n"
            ));
            case_files.push((
                format!("fe_{tag}.do"),
                format!(
                    "foreach i of numlist {spec} {{\n    scalar fe_n_{tag} = fe_n_{tag} + 1\n    scalar fe_l_{tag} = \"`i'\"\n}}\n"
                ),
            ));
            for prefix in ["fe_rc", "fe_n", "fe_l"] {
                keys.push(format!("{prefix}_{tag}"));
            }
        }
        script.push_str(&format!(
            "capture numlist \"{spec}\"\nscalar nl_rc_{tag} = _rc\nif _rc == 0 {{\n    local nl \"`r(numlist)'\"\n    local nw : word count `nl'\n    scalar nl_n_{tag} = `nw'\n    local last : word `nw' of `nl'\n    scalar nl_l_{tag} = \"`last'\"\n}}\nelse {{\n    scalar nl_n_{tag} = 0\n    scalar nl_l_{tag} = \"\"\n}}\n"
        ));
        script.push_str(&format!(
            "scalar w2r10n = 0\nscalar w2r10l = \"\"\ncapture w2r10syn, v({spec})\nscalar sy_rc_{tag} = _rc\nscalar sy_n_{tag} = w2r10n\nscalar sy_l_{tag} = w2r10l\n"
        ));
        for prefix in ["nl_rc", "nl_n", "nl_l", "sy_rc", "sy_n", "sy_l"] {
            keys.push(format!("{prefix}_{tag}"));
        }
    }
    for (tag, args, _) in order_cases {
        script.push_str(&format!(
            "capture numlist {args}\nscalar ord_rc_{tag} = _rc\n"
        ));
        keys.push(format!("ord_rc_{tag}"));
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r10_range_snap_and_order", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    check_every_engine(&case, |name, ckpt, failures| {
        for (tag, spec, rc, count, last, run_fe) in ranges {
            let mut kinds = vec![
                ("numlist", "nl_rc", "nl_n", "nl_l"),
                ("syntax", "sy_rc", "sy_n", "sy_l"),
            ];
            if *run_fe {
                kinds.insert(0, ("foreach", "fe_rc", "fe_n", "fe_l"));
            }
            for (kind, rc_k, n_k, l_k) in kinds {
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} rc"),
                    float_scalar(name, ckpt, &format!("{rc_k}_{tag}")),
                    Some(*rc),
                );
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} count"),
                    float_scalar(name, ckpt, &format!("{n_k}_{tag}")),
                    Some(*count),
                );
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} last"),
                    string_scalar(name, ckpt, &format!("{l_k}_{tag}")),
                    (*last).to_string(),
                );
            }
        }
        for (tag, args, rc) in order_cases {
            expect_eq(
                failures,
                format!("{name}: numlist {args} rc"),
                float_scalar(name, ckpt, &format!("ord_rc_{tag}")),
                Some(*rc),
            );
        }
    });
}

/// P1 (live):
/// 1. Two-sided endpoint inclusion: `0(0.3)15.9` produces 54 values ending at `15.9` across
///    `foreach`, `numlist`, and `syntax ..., v(numlist)` (even though `53*0.3` rounds 1 ULP
///    below `15.9` while iterative accumulation overshoots `15.9`); likewise `15.9(-0.3)0`,
///    `0(-0.3)-15.9`, `0(0.3)15.89999999999984` (54) vs `0(0.3)15.8999999999998` (53).
/// 2. Integer snapping preserves `1.0` when `end` is slightly above `1.0`:
///    `numlist "0(0.1)1.0000000000000002 1.0000000000000002/2", ascending` succeeds (`rc=0`),
///    while `0(0.3)0.900000000000012 0.900000000000012, ascending` returns `r(124)` and
///    `0(0.3)0.900000000000013 0.900000000000013, ascending` succeeds (`rc=0`).
/// 3. Per-step integer snapping uses distance traveled (`|next_x - start| + |step|`), NOT
///    `|end - start|`: `0(1.00000000000003)3` emits 3 values across all three paths and
///    `numlist "0(1.00000000000003)2.5", integer` returns `r(126)`, while
///    `0(1.00000000000002)3` emits 4 values and passes `integer`.
#[test]
fn w2_review11_step_local_snap_and_two_sided_endpoint_match_both_engines() {
    let ranges: &[(&str, &str, f64, f64, &str)] = &[
        ("k1", "0(0.3)15.9", 0.0, 54.0, "15.9"),
        ("k2", "0(-0.3)-15.9", 0.0, 54.0, "-15.9"),
        ("k3", "15.9(-0.3)0", 0.0, 54.0, "0"),
        ("k4", "0(0.3)15.89999999999984", 0.0, 54.0, "15.9"),
        ("k5", "0(0.3)15.8999999999998", 0.0, 53.0, "15.6"),
        ("k6", "0(1.00000000000003)3", 0.0, 3.0, "2"),
        ("k7", "0(1.00000000000002)3", 0.0, 4.0, "3"),
        ("k8", "0(1.000000000000021)3", 0.0, 3.0, "2"),
    ];
    let cmd_cases: &[(&str, &str, f64)] = &[
        (
            "m1",
            "\"0(0.1)1.0000000000000002 1.0000000000000002/2\", ascending",
            0.0,
        ),
        ("m2", "\"0(0.1)1.0000000000000002 1/2\", ascending", 124.0),
        ("m3", "\"0(1.00000000000003)2.5\", integer", 126.0),
        ("m4", "\"0(1.00000000000003)3\", integer", 126.0),
        ("m5", "\"0(1.00000000000002)3\", integer", 0.0),
        ("m6", "\"0(1.000000000000021)3\", integer", 126.0),
        (
            "m7",
            "\"0(0.3)0.900000000000012 0.900000000000012\", ascending",
            124.0,
        ),
        (
            "m8",
            "\"0(0.3)0.900000000000013 0.900000000000013\", ascending",
            0.0,
        ),
        ("m9", "\"0(0.3)15.9 15.9\", ascending", 124.0),
        (
            "m10",
            "\"0(0.3)15.90000000000015 15.90000000000015\", ascending",
            124.0,
        ),
        (
            "m11",
            "\"0(0.3)15.90000000000017 15.90000000000017\", ascending",
            0.0,
        ),
    ];
    let mut script = String::from(
        "program define w2r11syn\n    syntax , v(numlist)\n    local n : word count `v'\n    scalar w2r11n = `n'\n    if `n' > 0 {\n        local last : word `n' of `v'\n        scalar w2r11l = \"`last'\"\n    }\n    else {\n        scalar w2r11l = \"\"\n    }\nend\n",
    );
    let mut keys = Vec::new();
    let mut case_files = Vec::new();
    for (tag, spec, _, _, _) in ranges {
        script.push_str(&format!(
            "scalar fe_n_{tag} = 0\nscalar fe_l_{tag} = \"\"\ncapture do fe_{tag}.do\nscalar fe_rc_{tag} = _rc\n"
        ));
        case_files.push((
            format!("fe_{tag}.do"),
            format!(
                "foreach i of numlist {spec} {{\n    scalar fe_n_{tag} = fe_n_{tag} + 1\n    scalar fe_l_{tag} = \"`i'\"\n}}\n"
            ),
        ));
        script.push_str(&format!(
            "capture numlist \"{spec}\"\nscalar nl_rc_{tag} = _rc\nif _rc == 0 {{\n    local nl \"`r(numlist)'\"\n    local nw : word count `nl'\n    scalar nl_n_{tag} = `nw'\n    local last : word `nw' of `nl'\n    scalar nl_l_{tag} = \"`last'\"\n}}\nelse {{\n    scalar nl_n_{tag} = 0\n    scalar nl_l_{tag} = \"\"\n}}\n"
        ));
        script.push_str(&format!(
            "scalar w2r11n = 0\nscalar w2r11l = \"\"\ncapture w2r11syn, v({spec})\nscalar sy_rc_{tag} = _rc\nscalar sy_n_{tag} = w2r11n\nscalar sy_l_{tag} = w2r11l\n"
        ));
        for prefix in [
            "fe_rc", "fe_n", "fe_l", "nl_rc", "nl_n", "nl_l", "sy_rc", "sy_n", "sy_l",
        ] {
            keys.push(format!("{prefix}_{tag}"));
        }
    }
    for (tag, args, _) in cmd_cases {
        script.push_str(&format!(
            "capture numlist {args}\nscalar cmd_rc_{tag} = _rc\n"
        ));
        keys.push(format!("cmd_rc_{tag}"));
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r11_step_local_snap", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    check_every_engine(&case, |name, ckpt, failures| {
        for (tag, spec, rc, count, last) in ranges {
            for (kind, rc_k, n_k, l_k) in [
                ("foreach", "fe_rc", "fe_n", "fe_l"),
                ("numlist", "nl_rc", "nl_n", "nl_l"),
                ("syntax", "sy_rc", "sy_n", "sy_l"),
            ] {
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} rc"),
                    float_scalar(name, ckpt, &format!("{rc_k}_{tag}")),
                    Some(*rc),
                );
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} count"),
                    float_scalar(name, ckpt, &format!("{n_k}_{tag}")),
                    Some(*count),
                );
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} last"),
                    string_scalar(name, ckpt, &format!("{l_k}_{tag}")),
                    (*last).to_string(),
                );
            }
        }
        for (tag, args, rc) in cmd_cases {
            expect_eq(
                failures,
                format!("{name}: numlist {args} rc"),
                float_scalar(name, ckpt, &format!("cmd_rc_{tag}")),
                Some(*rc),
            );
        }
    });
}

/// P1 (live):
/// 1. Post-loop endpoint inclusion checks the integer boundary against the snapped stepped
///    value `x` (never snapping `end` past itself): `0(0.99999999999999)0.999999999999999`
///    and `0(0.99999999999999)0.99999999999999` produce 1 value (`0`) across `foreach`,
///    `numlist`, and `syntax`, and `0(0.99999999999999)1.999999999999999` produces 2 values
///    (`0 1`), while `0(0.99999999999999)1` produces 2 values (`0 1`).
/// 2. An exact integer step value (`x.fract() == 0.0`) is never overwritten by a non-integer
///    `end`: `numlist "0(1.00000000000002)3.00000000000006", integer` succeeds with 4 values
///    (`0 1 2 3`), appending `3.00000000000006` with `ascending` succeeds, and `0(0.5)1.00000000000001`
///    preserves `1`, whereas non-integer `0(0.5)1.500000000000019` and
///    `0.5(1.00000000000002)3.5000000000001` snap to `end`.
#[test]
fn w2_review12_snapped_boundary_and_integer_preservation_match_both_engines() {
    let ranges: &[(&str, &str, f64, f64, &str)] = &[
        ("p1", "0(0.99999999999999)0.999999999999999", 0.0, 1.0, "0"),
        ("p2", "0(0.99999999999999)0.99999999999999", 0.0, 1.0, "0"),
        ("p3", "0(0.99999999999999)1", 0.0, 2.0, "1"),
        ("p4", "0(0.99999999999999)1.999999999999999", 0.0, 2.0, "1"),
        (
            "p5",
            "0(-0.99999999999999)-0.999999999999999",
            0.0,
            1.0,
            "0",
        ),
        ("p6", "0(1.00000000000002)3.00000000000006", 0.0, 4.0, "3"),
        ("p7", "0.5(1.00000000000002)3.5", 0.0, 3.0, "2.5"),
        (
            "p8",
            "0.5(1.00000000000002)3.50000000000004",
            0.0,
            4.0,
            "3.5",
        ),
    ];
    let cmd_cases: &[(&str, &str, f64)] = &[
        (
            "q1",
            "\"0(1.00000000000002)3.00000000000006\", integer",
            0.0,
        ),
        (
            "q2",
            "\"0(1.00000000000002)3.00000000000006 3.00000000000006\", ascending",
            0.0,
        ),
        (
            "q3",
            "\"0(1.00000000000002)3.00000000000006 3\", ascending",
            124.0,
        ),
        ("q4", "\"0(1)3.00000000000001\", integer", 0.0),
        (
            "q5",
            "\"0(1)3.00000000000001 3.00000000000001\", ascending",
            0.0,
        ),
        (
            "q6",
            "\"0(0.5)1.00000000000001 1.00000000000001\", ascending",
            0.0,
        ),
        (
            "q7",
            "\"0(0.5)1.500000000000019 1.500000000000019\", ascending",
            124.0,
        ),
        (
            "q8",
            "\"0(0.5)1.500000000000021 1.500000000000021\", ascending",
            0.0,
        ),
        (
            "q9",
            "\"0.5(1.00000000000002)3.5000000000001 3.5000000000001\", ascending",
            124.0,
        ),
        (
            "q10",
            "\"0.5(1.00000000000002)3.50000000000011 3.50000000000011\", ascending",
            0.0,
        ),
        (
            "q11",
            "\"0(0.99999999999999)0.999999999999999\", integer",
            0.0,
        ),
    ];
    let mut script = String::from(
        "program define w2r12syn\n    syntax , v(numlist)\n    local n : word count `v'\n    scalar w2r12n = `n'\n    if `n' > 0 {\n        local last : word `n' of `v'\n        scalar w2r12l = \"`last'\"\n    }\n    else {\n        scalar w2r12l = \"\"\n    }\nend\n",
    );
    let mut keys = Vec::new();
    let mut case_files = Vec::new();
    for (tag, spec, _, _, _) in ranges {
        script.push_str(&format!(
            "scalar fe_n_{tag} = 0\nscalar fe_l_{tag} = \"\"\ncapture do fe_{tag}.do\nscalar fe_rc_{tag} = _rc\n"
        ));
        case_files.push((
            format!("fe_{tag}.do"),
            format!(
                "foreach i of numlist {spec} {{\n    scalar fe_n_{tag} = fe_n_{tag} + 1\n    scalar fe_l_{tag} = \"`i'\"\n}}\n"
            ),
        ));
        script.push_str(&format!(
            "capture numlist \"{spec}\"\nscalar nl_rc_{tag} = _rc\nif _rc == 0 {{\n    local nl \"`r(numlist)'\"\n    local nw : word count `nl'\n    scalar nl_n_{tag} = `nw'\n    local last : word `nw' of `nl'\n    scalar nl_l_{tag} = \"`last'\"\n}}\nelse {{\n    scalar nl_n_{tag} = 0\n    scalar nl_l_{tag} = \"\"\n}}\n"
        ));
        script.push_str(&format!(
            "scalar w2r12n = 0\nscalar w2r12l = \"\"\ncapture w2r12syn, v({spec})\nscalar sy_rc_{tag} = _rc\nscalar sy_n_{tag} = w2r12n\nscalar sy_l_{tag} = w2r12l\n"
        ));
        for prefix in [
            "fe_rc", "fe_n", "fe_l", "nl_rc", "nl_n", "nl_l", "sy_rc", "sy_n", "sy_l",
        ] {
            keys.push(format!("{prefix}_{tag}"));
        }
    }
    for (tag, args, _) in cmd_cases {
        script.push_str(&format!(
            "capture numlist {args}\nscalar r12_rc_{tag} = _rc\n"
        ));
        keys.push(format!("r12_rc_{tag}"));
    }
    script.push_str("* @OBSERVE\n");
    let mut case = DiffCase::workflow("w2_r12_snapped_boundary_and_int", script)
        .require_scalars(keys.iter().map(|k| scalar_key::scalar(k)));
    for (rel, body) in case_files {
        case = case.with_input_file(rel, body.into_bytes());
    }
    check_every_engine(&case, |name, ckpt, failures| {
        for (tag, spec, rc, count, last) in ranges {
            for (kind, rc_k, n_k, l_k) in [
                ("foreach", "fe_rc", "fe_n", "fe_l"),
                ("numlist", "nl_rc", "nl_n", "nl_l"),
                ("syntax", "sy_rc", "sy_n", "sy_l"),
            ] {
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} rc"),
                    float_scalar(name, ckpt, &format!("{rc_k}_{tag}")),
                    Some(*rc),
                );
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} count"),
                    float_scalar(name, ckpt, &format!("{n_k}_{tag}")),
                    Some(*count),
                );
                expect_eq(
                    failures,
                    format!("{name}: {kind} {spec} last"),
                    string_scalar(name, ckpt, &format!("{l_k}_{tag}")),
                    (*last).to_string(),
                );
            }
        }
        for (tag, args, rc) in cmd_cases {
            expect_eq(
                failures,
                format!("{name}: numlist {args} rc"),
                float_scalar(name, ckpt, &format!("r12_rc_{tag}")),
                Some(*rc),
            );
        }
    });
}
