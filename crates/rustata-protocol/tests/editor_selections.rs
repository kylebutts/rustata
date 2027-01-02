//! `session.eval` with `selection`: the lines that a user runs from the editor. Several commands
//! restore at their end what they preserved themselves, as Stata's Do-file Editor does.
//!
//! The expected rows are those of Stata 19.5 for the same lines run as a do-file
//! (`a_do_file_restores_only_what_it_preserved`), except where a test says otherwise.

use std::time::Duration;

use rustata_kernel::session::AdoSysdirs;
use rustata_protocol::{ProtocolConfig, ProtocolSession};
use serde_json::{Value, json};

struct Editor {
    session: ProtocolSession,
    _workspace: tempfile::TempDir,
}

impl Editor {
    /// Ten rows, `x` from 1 to 10.
    fn new() -> Self {
        let workspace = tempfile::tempdir().unwrap();
        let mut config = ProtocolConfig::new(workspace.path().canonicalize().unwrap());
        config.ado_sysdirs = Some(AdoSysdirs::default());
        let editor = Self {
            session: ProtocolSession::start(config).unwrap(),
            _workspace: workspace,
        };
        editor.console("set obs 10\ngenerate x = _n");
        editor
    }

    fn call(&self, method: &str, params: Value) -> Value {
        let request = json!({"jsonrpc": "2.0", "id": 7, "method": method, "params": params});
        let response = self.session.handle_value(request);
        assert!(response["error"].is_null(), "{response}");
        response["result"].clone()
    }

    fn console(&self, code: &str) -> Value {
        self.call("session.eval", json!({ "code": code }))
    }

    /// The return code and the number of rows afterwards.
    #[track_caller]
    fn select(&self, code: &str, rc: i64, rows: i64) -> Value {
        let result = self.call("session.eval", json!({ "code": code, "selection": true }));
        assert_eq!(
            (&result["rc"], &result["n_obs"]),
            (&json!(rc), &json!(rows)),
            "{code}: {result}"
        );
        // What the data grid reads next.
        let meta = self.call("dataset.meta", json!({}));
        for field in ["n_obs", "n_vars", "dataset_revision", "structural_revision"] {
            assert_eq!(meta[field], result[field], "{code}: {field}");
        }
        result
    }

    #[track_caller]
    fn says(&self, expression: &str, text: &str) {
        let result = self.console(&format!("display {expression}"));
        assert_eq!(
            result["output"].as_str().unwrap().trim_end().lines().last(),
            Some(text),
            "{result}"
        );
    }
}

#[test]
fn a_selection_restores_what_it_preserved_and_can_run_again() {
    let editor = Editor::new();
    for _ in 0..2 {
        let before = editor.call("dataset.meta", json!({}));
        let result = editor.select(
            "preserve\nkeep if x < 4\ngenerate y = 1\nsummarize x",
            0,
            10,
        );
        assert_eq!(result["n_vars"], 1);
        for field in ["dataset_revision", "structural_revision"] {
            assert!(result[field].as_u64() > before[field].as_u64(), "{field}");
        }
        editor.says("r(N)", "3");
    }
    // `exit` ends it early, and `restore, preserve` leaves the data preserved.
    editor.select("preserve\nkeep if x < 4\nexit\ndrop _all", 0, 10);
    editor.select(
        "preserve\nkeep if x < 4\nrestore, preserve\nkeep if x < 3",
        0,
        10,
    );
    editor.select("preserve, changed\nkeep if x < 9", 0, 8);
    editor.select("restore", 622, 8);
}

#[test]
fn a_selection_that_fails_restores_too_and_reports_its_own_error() {
    let editor = Editor::new();
    for _ in 0..2 {
        let result = editor.select(
            "preserve\nkeep if x < 4\nsummarize nosuch\nrestore",
            111,
            10,
        );
        assert_eq!(result["error"]["command"], "summarize", "{result}");
        assert_eq!(result["error"]["message"], "variable nosuch not found");
        editor.says("_rc", "111");
    }
    // The end of the lines comes before that of the block.
    editor.select(
        "preserve\nkeep if x < 4\nforeach k in 1 {\ndisplay 1",
        612,
        10,
    );
    editor.select("preserve\nkeep if x < 4\nexit 9", 9, 10);
}

#[test]
fn a_selection_that_is_stopped_restores() {
    let editor = Editor::new();
    let code = "preserve\nkeep if x < 4\nsleep 60000\nrestore";
    let request = json!({
        "jsonrpc": "2.0", "id": "long", "method": "session.eval",
        "params": { "code": code, "selection": true },
    });
    let result = std::thread::scope(|scope| {
        let run = scope.spawn(|| editor.session.handle_value(request)["result"].clone());
        // Until the run has started, there is nothing to stop.
        while !run.is_finished() {
            let stop = json!({"jsonrpc": "2.0", "id": 1, "method": "session.cancel"});
            let _ = editor.session.handle_value(stop);
            std::thread::sleep(Duration::from_millis(300));
        }
        run.join().unwrap()
    });
    assert_eq!(
        (&result["rc"], &result["n_obs"]),
        (&json!(1), &json!(10)),
        "{result}"
    );
    assert_eq!(result["cancelled"], true);
    editor.select("restore", 622, 10);
}

#[test]
fn restore_and_restore_not_in_the_selection() {
    let editor = Editor::new();
    editor.select("preserve\nkeep if x < 4\nrestore\ndrop in 1", 0, 9);
    editor.select("preserve\nkeep if x < 4\nrestore, not", 0, 2);
    editor.select("restore", 622, 2);
}

/// What is run line by line works as it always has: each of these is a single command.
#[test]
fn a_single_command_opens_no_scope() {
    for preserve in [
        "preserve",
        "// a note\n* another one\n\npreserve // and one behind it\n/* and\none below */",
        "preserve ///\n  , ///\n  changed",
        "#delimit ;\npreserve\n;",
        "quietly {\npreserve\n}",
        "if 1 {\npreserve\n}",
        "foreach k in 1 {\n* a note\nif `k' {\npreserve\n}\n}",
        "capture noisily preserve",
    ] {
        let editor = Editor::new();
        editor.select(preserve, 0, 10);
        editor.select("keep if x < 4", 0, 3);
        editor.select("preserve", 621, 3);
        let rows = if preserve.contains("changed") { 3 } else { 10 };
        editor.select("restore", 0, rows);
        editor.select("restore", 622, rows);
    }
}

/// What counts is what is written, not how often it runs.
#[test]
fn a_loop_around_a_single_command_is_a_single_command() {
    let editor = Editor::new();
    editor.select("forvalues i = 1/3 {\npreserve\n}", 621, 10);
    editor.select("drop in 1", 0, 9);
    editor.select("restore", 0, 10);
    // Two commands, none of which runs: what is preserved stays so.
    editor.select("preserve", 0, 10);
    editor.select("if 0 {\npreserve\nkeep if x < 4\n}", 0, 10);
    editor.select("drop in 1", 0, 9);
    editor.select("if 0 {\ndisplay 1\n}\nelse {\nrestore\n}", 0, 10);
    editor.select("restore", 622, 10);
}

/// Nobody can step through a block, so its commands count one by one.
#[test]
fn a_block_of_several_commands_is_a_selection_of_several() {
    for (code, rc) in [
        (
            "foreach k in 4 5 {\npreserve\nkeep if x < `k'\nsummarize nosuch\nrestore\n}",
            111,
        ),
        ("quietly {\npreserve\nkeep if x < 4\n}", 0),
        ("if 1 {\npreserve\n}\nelse {\ndisplay 1\n}", 0),
        ("#delimit ;\npreserve; keep if\nx < 4;", 0),
        ("program define mine\ndisplay 1\nend\npreserve", 0),
        ("mata:\n1\nend\npreserve", 0),
    ] {
        let editor = Editor::new();
        editor.select(code, rc, 10);
        editor.select("restore", 622, 10);
    }
    // Blocks without a command, and a `}` that closes nothing.
    for (rest, rc) in [
        ("}", 199),
        ("if 0 {\n}", 0),
        ("if 1 {\n* nothing yet\n}", 0),
        ("foreach v of varlist nosuch {\n}", 111),
        ("if nosuch == 1 {\n}", 111),
        ("frame nosuch {\n}", 111),
    ] {
        let editor = Editor::new();
        for _ in 0..2 {
            editor.select(&format!("preserve\n{rest}"), rc, 10);
        }
        editor.select("restore", 622, 10);
    }
    let editor = Editor::new();
    editor.select("if 1 {\npreserve\n}\n}", 199, 10);
    editor.select("restore", 622, 10);
    // A definition is one command, whatever is in it, and the program restores by itself.
    let editor = Editor::new();
    editor.select("preserve", 0, 10);
    editor.select("program define mine\npreserve\nkeep if x < 4\nend", 0, 10);
    editor.select("mine", 0, 10);
    editor.select("restore", 0, 10);
}

/// Not as in Stata, where a `restore` in a do-file stops with r(622) if only data preserved before
/// could come back: `preserve` run alone, then the lines up to `restore` in one go.
#[test]
fn a_selection_finds_data_preserved_before_it() {
    for (restore, rows) in [("restore", 10), ("restore, not", 3)] {
        let editor = Editor::new();
        editor.select("preserve", 0, 10);
        editor.select(&format!("keep if x < 4\n{restore}"), 0, rows);
        editor.select("restore", 622, rows);
    }
    let editor = Editor::new();
    editor.select("preserve", 0, 10);
    // The data stay preserved over several selections.
    editor.select("keep if x < 4\nrestore, preserve\nkeep if x < 6", 0, 5);
    editor.select(
        "foreach k in 2 3 {\nkeep if x < `k'\nrestore, preserve\n}",
        0,
        10,
    );
    // An error before the `restore`: the data stay as they are, and can come back.
    editor.select("keep if x < 4\nsummarize nosuch\nrestore", 111, 3);
    // Once they are back, the selection preserves data of its own.
    editor.select("restore\npreserve\nkeep if x < 2", 0, 10);
    editor.select("restore", 622, 10);
}

#[test]
fn a_selection_that_preserves_beside_data_preserved_before_it() {
    let editor = Editor::new();
    editor.select("preserve", 0, 10);
    editor.select("drop in 10", 0, 9);
    editor.select("preserve\nkeep if x < 4\nrestore", 0, 9);
    editor.select("preserve\nkeep if x < 4", 0, 9);
    editor.select("preserve\nkeep if x < 4\nsummarize nosuch", 111, 9);
    editor.select("preserve\nkeep if x < 4\nrestore\nrestore", 622, 9);
    editor.select("preserve\nkeep if x < 4\nrestore, not", 0, 3);
    editor.select("preserve\npreserve", 621, 3);
    editor.select("restore", 0, 10);
}

#[test]
fn every_data_frame_gets_its_own_data_back() {
    let editor = Editor::new();
    editor.console("frame create b\nframe b: set obs 5\nframe b: generate y = _n");
    let result = editor.select(
        "preserve\nkeep if x < 4\nframe change b\npreserve\nkeep if y < 2",
        0,
        5,
    );
    assert_eq!(result["n_vars"], 1);
    editor.select("frame change default", 0, 10);
    // One that is gone comes back.
    editor.select(
        "frame change b\npreserve\nframe change default\nframe drop b",
        0,
        10,
    );
    editor.select("frame change b", 0, 5);
    // The data of `b` were preserved before, those of `default` are not.
    editor.select("preserve", 0, 5);
    editor.select(
        "drop in 1\nframe change default\npreserve\ndrop in 1\nframe change b\nrestore",
        0,
        5,
    );
    editor.select("restore", 622, 5);
    editor.select("frame change default", 0, 10);
    // A temporary one lives on like its name.
    editor.select(
        "tempname t\nframe create `t'\nframe change `t'\nset obs 4\npreserve\ndrop in 1",
        0,
        4,
    );
    editor.select("frame change `t'", 0, 4);
}

#[test]
fn macros_and_temporary_names_live_on() {
    let editor = Editor::new();
    let code = "local a one\ntempvar v\ntempname s\ntempfile f\npreserve\nscalar `s' = 5\n\
                generate `v' = 2\nkeep if x < 4\nsave `f'\nlocal b two";
    editor.select(code, 0, 10);
    editor.says("\"`a' `b'\" `s'", "one two5");
    editor.select("generate `v' = 3\nappend using `f'", 0, 13);
    // A name is not given out again while data preserved before have a variable of that name.
    editor.select("tempvar w", 0, 13);
    editor.select("generate `w' = 1", 0, 13);
    editor.select("local w1 `w'", 0, 13);
    editor.select("preserve", 0, 13);
    editor.select(
        "drop `w'\ntempvar w\nassert \"`w'\" != \"`w1'\"\nrestore",
        0,
        13,
    );
}

/// The command line, and clients that know nothing of selections.
#[test]
fn without_the_flag_nothing_changes() {
    let editor = Editor::new();
    for flag in [
        json!({}),
        json!({ "selection": false }),
        json!({ "selection": null }),
    ] {
        let mut params = json!({ "code": "preserve\nkeep if x < 4" });
        params
            .as_object_mut()
            .unwrap()
            .extend(flag.as_object().unwrap().clone());
        assert_eq!(editor.call("session.eval", params)["n_obs"], 3);
        assert_eq!(editor.console("restore")["n_obs"], 10);
    }
    let request = json!({
        "jsonrpc": "2.0", "id": 1, "method": "session.eval",
        "params": { "code": "display 1", "selection": "yes" },
    });
    assert_eq!(
        editor.session.handle_value(request)["error"]["code"],
        -32602
    );
}
