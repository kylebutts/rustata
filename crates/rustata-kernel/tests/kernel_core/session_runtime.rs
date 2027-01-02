use std::fs;
use std::thread;

use rustata_kernel::session::transcript::{
    TranscriptEntry, TranscriptOrigin, append_transcript_entries, load_transcript,
    reserve_session_sequence, save_transcript, validate_session_id,
};
use rustata_kernel::{SessionError, StataMissing, StataScalar, StataSession};
use tempfile::tempdir;

#[test]
fn eval_run_script_run_do_file_and_nested_program_share_unified_executor() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    // 1. eval
    session.eval("global greeting hello").unwrap();
    session.eval("local caller_local stays_in_caller").unwrap();
    session.eval("scalar base = 10").unwrap();

    // 2. run_script defines and invokes nested rclass + eclass programs
    session
        .run_script(
            r#"
            program define inner_add, rclass
                scalar res = base + `1'
                return scalar val = res
                display "inner=" res
            end

            program define outer_call, eclass
                local local_only should_not_leak
                inner_add `1'
                ereturn scalar total = r(val) * 2
            end

            outer_call 5
            "#,
        )
        .unwrap();

    assert_eq!(session.scalar("res"), Some(&StataScalar::Float(15.0)));
    assert_eq!(
        session.r_returns().get_scalar("val"),
        Some(&StataScalar::Float(15.0))
    );
    assert_eq!(
        session.e_returns().get_scalar("total"),
        Some(&StataScalar::Float(30.0))
    );
    assert_eq!(session.output(), "inner=15\n");

    // 3. run_do_file runs in its own isolated local frame while sharing globals/scalars/returns
    let do_path = dir.path().join("step.do");
    fs::write(
        &do_path,
        "local caller_local overwritten_inside_do\nlocal tag ${greeting}_world\nscalar final = e(total) + 1\ndisplay \"`tag'=\" final\n",
    )
    .unwrap();
    let outcome = session.run_do_file(&do_path).unwrap();
    assert_eq!(outcome.rc, 0);
    assert_eq!(outcome.output, "hello_world=31\n");
    assert_eq!(session.scalar("final"), Some(&StataScalar::Float(31.0)));
    assert_eq!(
        session.local_macro("caller_local"),
        Some("stays_in_caller"),
        "do-file locals must not overwrite caller locals"
    );
}

#[test]
fn return_and_ereturn_enforce_stata_program_class_rc_151() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    // Top-level `return` fails with rc = 151 and `ereturn` with rc = 152 (black-box Stata 19).
    let err_top_r = session.eval("return scalar x = 1").unwrap_err();
    assert_eq!(err_top_r.rc(), 151);
    let err_top_e = session.eval("ereturn local tag foo").unwrap_err();
    assert_eq!(err_top_e.rc(), 152);

    // Top-level `return clear` and `ereturn clear` succeed.
    session.eval("return clear").unwrap();
    session.eval("ereturn clear").unwrap();

    // Non-rclass program cannot emit `return scalar`.
    session
        .run_script(
            r#"
            program define bad_r
                return scalar nope = 1
            end
            capture bad_r
            local bad_rc = _rc
            "#,
        )
        .unwrap();
    assert_eq!(session.local_macro("bad_rc"), Some("151"));
}

#[test]
fn macro_expansion_runs_per_line_with_continuations_delimit_and_compound_quotes() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    session
        .run_script(
            r#"
            local a = 2 + 3
            local b = `a' * 4
            global gval "quoted"
            scalar sum = ///
                `a' + ///
                `b'
            local cq `"hello `a' $gval"'
            display "`cq'"
            display `"hello "world""'
            #delimit ;
            local semi_a = 7;
            local semi_b = `semi_a' + 1;
            program define semi_prog, rclass;
                return scalar v = 99;
            end;
            semi_prog;
            #delimit cr
            scalar from_semi = `semi_b' + r(v)
            "#,
        )
        .unwrap();

    assert_eq!(session.local_macro("a"), Some("5"));
    assert_eq!(session.local_macro("b"), Some("20"));
    assert_eq!(session.scalar("sum"), Some(&StataScalar::Float(25.0)));
    assert_eq!(
        session.scalar("from_semi"),
        Some(&StataScalar::Float(107.0))
    );
    assert_eq!(session.output(), "hello 5 quoted\nhello \"world\"\n");
}

#[test]
fn earlier_state_mutations_survive_runtime_and_later_syntax_errors() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    // 1. Runtime failure mid-script
    let err = session
        .run_script(
            r#"
            local kept_local before_fail
            global kept_global global_before_fail
            scalar kept_scalar = 42
            display "line1"
            definitely_unimplemented_cmd arg1
            scalar never_reached = 99
            "#,
        )
        .expect_err("unimplemented command must fail");

    assert_eq!(err.rc(), 199);
    assert_eq!(session.last_rc(), 199);
    assert!(err.to_string().contains("not implemented"));
    assert_eq!(session.local_macro("kept_local"), Some("before_fail"));
    assert_eq!(
        session.global_macro("kept_global"),
        Some("global_before_fail")
    );
    assert_eq!(
        session.scalar("kept_scalar"),
        Some(&StataScalar::Float(42.0))
    );
    assert_eq!(session.output(), "line1\n");
    assert_eq!(session.scalar("never_reached"), None);

    // 2. Later unterminated program syntax error MUST still preserve earlier mutations!
    let err_syntax = session
        .run_script(
            r#"
            scalar before_unterminated = 77
            program define broken_prog
                display "never closed"
            "#,
        )
        .expect_err("unterminated program must fail");
    assert_eq!(err_syntax.rc(), 198);
    assert_eq!(
        session.scalar("before_unterminated"),
        Some(&StataScalar::Float(77.0))
    );
}

#[test]
fn capture_sets_nonzero_rc_and_prefix_order_matches_stata() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    let outcome = session
        .run_script(
            r#"
            capture bogus_missing_cmd foo bar
            local seen_rc = _rc
            scalar recorded_rc = _rc
            display "after_capture=" _rc
            noisily capture display "suppressed_by_capture"
            capture noisily display "printed_by_noisily"
            local reset_rc = _rc
            "#,
        )
        .unwrap();

    assert_eq!(session.local_macro("seen_rc"), Some("199"));
    assert_eq!(
        session.scalar("recorded_rc"),
        Some(&StataScalar::Float(199.0))
    );
    assert_eq!(session.local_macro("reset_rc"), Some("0"));
    assert_eq!(session.last_rc(), 0);
    assert_eq!(outcome.rc, 0);
    assert_eq!(session.output(), "after_capture=199\nprinted_by_noisily\n");
}

#[test]
fn unimplemented_command_returns_rc_199_without_yaml_or_support_root() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    let err = session
        .eval("gsem y x")
        .expect_err("gsem should return not implemented");
    assert_eq!(err.rc(), 199);
    assert!(matches!(err, SessionError::NotImplemented { rc: 199, .. }));
    assert!(err.to_string().contains("not implemented: gsem"));
}

#[test]
fn quietly_suppresses_output_while_mutating_and_noisily_inside_quietly_restores_output() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    session
        .run_script(
            r#"
            program define noisy_helper
                display "hidden_in_quietly"
                noisily display "visible_via_noisily"
                scalar helper_ran = 1
            end

            quietly display "suppressed_direct"
            quietly scalar quiet_mutation = 7
            quietly noisily display "direct_noisily"
            quietly noisy_helper
            display "after_quietly"
            "#,
        )
        .unwrap();

    assert_eq!(
        session.scalar("quiet_mutation"),
        Some(&StataScalar::Float(7.0))
    );
    assert_eq!(session.scalar("helper_ran"), Some(&StataScalar::Float(1.0)));
    assert_eq!(
        session.output(),
        "direct_noisily\nvisible_via_noisily\nafter_quietly\n"
    );
}

#[test]
fn program_define_and_nested_calls_isolate_local_frames_while_sharing_globals_scalars_returns() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    session
        .run_script(
            r#"
            local x outer_x
            global g outer_g
            scalar s_val = 1

            program define child_prog, rclass
                local seen_outer "`x'"
                local x inner_x
                global g updated_g
                scalar s_val = s_val + 9
                return local child_saw "`seen_outer'"
                return local child_x "`x'"
            end

            child_prog
            "#,
        )
        .unwrap();

    // Black-box Stata 19.5: `return local` without a text stores nothing.
    assert_eq!(session.r_returns().get_macro("child_saw"), None);
    assert_eq!(session.r_returns().get_macro("child_x"), Some("inner_x"));
    assert_eq!(session.local_macro("x"), Some("outer_x"));
    assert_eq!(session.local_frame_depth(), 1);
    assert_eq!(session.global_macro("g"), Some("updated_g"));
    assert_eq!(session.scalar("s_val"), Some(&StataScalar::Float(10.0)));
}

#[test]
fn failing_nested_program_still_pops_local_frame_and_class_stack_cleanly() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    session
        .run_script(
            r#"
            local caller kept
            program define boom, rclass
                local caller leaked
                unknown_inner_cmd
            end
            capture boom
            "#,
        )
        .unwrap();

    assert_eq!(session.last_rc(), 199);
    assert_eq!(session.local_frame_depth(), 1);
    assert_eq!(session.local_macro("caller"), Some("kept"));
    assert_eq!(session.active_program_class(), None);
}

#[test]
fn scalar_expr_matches_stata_precedence_missing_negation_and_zero_equality() {
    let dir = tempdir().unwrap();
    let mut session = StataSession::new(dir.path());

    session
        .run_script(
            r#"
            scalar lt_miss = 1000 < .
            scalar miss_ord = . < .a
            scalar miss_ord2 = .a < .z
            scalar prop = 5 + .a
            scalar div0 = 1 / 0
            scalar pow_left = 2^3^2
            scalar neg_pow = -2^2
            scalar pow_neg_exp = 2^-3
            scalar neg_a = -.a
            scalar neg_zero_eq = (-0 == 0)
            capture scalar bad = "abc" + 1
            local bad_rc = _rc
            "#,
        )
        .unwrap();

    assert_eq!(session.scalar("lt_miss"), Some(&StataScalar::Float(1.0)));
    assert_eq!(session.scalar("miss_ord"), Some(&StataScalar::Float(1.0)));
    assert_eq!(session.scalar("miss_ord2"), Some(&StataScalar::Float(1.0)));
    assert_eq!(
        session.scalar("prop"),
        Some(&StataScalar::Missing(StataMissing::Dot))
    );
    assert_eq!(
        session.scalar("div0"),
        Some(&StataScalar::Missing(StataMissing::Dot))
    );
    assert_eq!(session.scalar("pow_left"), Some(&StataScalar::Float(64.0)));
    assert_eq!(session.scalar("neg_pow"), Some(&StataScalar::Float(-4.0)));
    assert_eq!(
        session.scalar("pow_neg_exp"),
        Some(&StataScalar::Float(0.125))
    );
    assert_eq!(
        session.scalar("neg_a"),
        Some(&StataScalar::Missing(StataMissing::Dot))
    );
    assert_eq!(
        session.scalar("neg_zero_eq"),
        Some(&StataScalar::Float(1.0))
    );
    assert_eq!(session.local_macro("bad_rc"), Some("109"));
}

#[test]
fn transcript_persistence_validates_ids_records_programs_and_handles_concurrency() {
    let state_root = tempdir().unwrap();
    let work_dir = tempdir().unwrap();

    // Path traversal session IDs must be rejected.
    assert!(validate_session_id("../escape").is_err());
    assert!(validate_session_id("a/b").is_err());
    assert!(validate_session_id("").is_err());

    // Legacy v1 transcript still loads cleanly.
    let sessions_dir = state_root.path().join("sessions");
    fs::create_dir_all(&sessions_dir).unwrap();
    fs::write(
        sessions_dir.join("session-legacy.json"),
        r#"{
            "session_id": "session-legacy",
            "working_directory": ".",
            "entries": [
                {"sequence": 1, "origin": "cli", "command_text": "local a 1"}
            ]
        }"#,
    )
    .unwrap();
    let legacy = load_transcript(state_root.path(), "session-legacy")
        .unwrap()
        .expect("legacy v1 transcript should load");
    assert_eq!(legacy.schema_version, "1");
    assert_eq!(legacy.cleaned_script_text(), "local a 1\n");

    // Program definitions are captured in transcript so cleaned_script_text replays cleanly!
    let mut session = StataSession::with_id("session-2", work_dir.path());
    session
        .run_script("program define my_f, rclass\n    return scalar z = 7\nend\nmy_f\n")
        .unwrap();
    save_transcript(state_root.path(), &session.to_persisted_transcript()).unwrap();
    let loaded = load_transcript(state_root.path(), "session-2")
        .unwrap()
        .unwrap();
    let replay_script = loaded.cleaned_script_text();
    let mut fresh = StataSession::new(work_dir.path());
    fresh.run_script(&replay_script).unwrap();
    assert_eq!(
        fresh.r_returns().get_scalar("z"),
        Some(&StataScalar::Float(7.0))
    );

    // Concurrent appends under exclusive file lock lose zero entries.
    let root_path = state_root.path().to_path_buf();
    let work_path = work_dir.path().to_path_buf();
    let handles: Vec<_> = (0..8)
        .map(|i| {
            let rp = root_path.clone();
            let wp = work_path.clone();
            thread::spawn(move || {
                let entry = TranscriptEntry {
                    sequence: 1,
                    origin: TranscriptOrigin::Cli,
                    command_text: format!("scalar t{i} = {i}"),
                };
                append_transcript_entries(&rp, "session-concurrent", "inc", &wp, &[entry]).unwrap();
            })
        })
        .collect();
    for h in handles {
        h.join().unwrap();
    }
    let conc = load_transcript(state_root.path(), "session-concurrent")
        .unwrap()
        .unwrap();
    assert_eq!(conc.entries.len(), 8);
}

/// Every run gets a session number of its own, without listing the past sessions.
#[test]
fn session_numbers_are_reserved_and_remembered() {
    let state = tempdir().unwrap();
    let sessions = state.path().join("sessions");
    let reserve = || reserve_session_sequence(state.path());
    assert_eq!([reserve(), reserve(), reserve()], [1, 2, 3]);

    // A listing would find session 900, whose user chose that number.
    fs::write(sessions.join("session-900.json"), "{}").unwrap();
    assert_eq!(reserve(), 4);
    // An older Rustata counts transcripts only, and leaves the remembered number behind.
    for n in 5..=8 {
        fs::write(sessions.join(format!("session-{n}.json")), "{}").unwrap();
    }
    assert_eq!(reserve(), 9);
    for n in 10..=300 {
        fs::write(sessions.join(format!("session-{n}.json")), "{}").unwrap();
    }
    assert_eq!(reserve(), 901, "far behind: the folder is listed again");

    // Without a usable remembered number the folder is listed.
    for lost in [Some(""), Some("many"), None] {
        let next = sessions.join("next-session");
        match lost {
            Some(text) => fs::write(&next, text).unwrap(),
            None => fs::remove_file(&next).unwrap(),
        }
        let highest = reserve();
        assert_eq!(reserve(), highest + 1);
        assert!(highest > 901);
    }

    // The last number of all is given again rather than wrapped.
    fs::write(sessions.join("next-session"), usize::MAX.to_string()).unwrap();
    assert_eq!([reserve(), reserve()], [usize::MAX; 2]);

    // Nothing can be written there: a number all the same, and the transcript reports the reason.
    let file = state.path().join("file");
    fs::write(&file, "").unwrap();
    assert_eq!(reserve_session_sequence(&file), 1);
}

#[test]
fn sessions_that_start_together_get_different_numbers() {
    let state = tempdir().unwrap();
    let start = std::sync::Barrier::new(8);
    let mut numbers: Vec<usize> = thread::scope(|scope| {
        let runs: Vec<_> = (0..8)
            .map(|_| {
                scope.spawn(|| {
                    start.wait();
                    (0..40)
                        .map(|_| reserve_session_sequence(state.path()))
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        runs.into_iter().flat_map(|r| r.join().unwrap()).collect()
    });
    numbers.sort_unstable();
    numbers.dedup();
    assert_eq!(numbers.len(), 8 * 40);
}
