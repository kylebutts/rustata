//! Worker-side method dispatch: everything here runs on the session's worker thread.

use std::path::{Path, PathBuf};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use rustata_kernel::{ExecutionOutcome, PlotSpec, SessionError, StataSession, WindowRequest};
use serde_json::{Value, json};

use crate::card::{EstimationCard, ExportFormat};
use crate::events::EventKind;
use crate::rpc::{Params, RpcError, RpcRequest};
use crate::worker::Shared;
use crate::{codes, dataset_view, files, inspect, paths};

/// Methods executed (serially) on the worker thread.
pub(crate) const WORKER_METHODS: [&str; 18] = [
    "session.eval",
    "session.run_file",
    "session.inspect",
    "dataset.meta",
    "dataset.page",
    "dataset.summary",
    "dataset.merge_counts",
    "dataset.first_panel_gap",
    "estimation.card",
    "estimation.export",
    "plots.list",
    "plots.get",
    "files.list",
    "files.read_do",
    "files.write_do",
    "files.open_dta",
    "files.import_data",
    "files.save_dta",
];

/// Methods answered immediately on the caller's thread (never queued behind running work).
pub(crate) const OUT_OF_BAND_METHODS: [&str; 3] = ["session.cancel", "session.info", "events.poll"];

/// Observable session state compared before and after each job.
pub(crate) struct StateMark {
    dataset_revision: u64,
    structural_revision: u64,
    estimation_generation: u64,
    working_directory: std::path::PathBuf,
    plot_ids: Vec<String>,
}

impl StateMark {
    pub(crate) fn take(session: &StataSession) -> Self {
        Self {
            dataset_revision: session.dataset_revision(),
            structural_revision: session.structural_revision(),
            estimation_generation: session.estimation_generation(),
            working_directory: session.working_directory().to_path_buf(),
            plot_ids: session.plots().iter().map(|plot| plot.id.clone()).collect(),
        }
    }

    fn new_plots<'a>(&self, session: &'a StataSession) -> Vec<&'a PlotSpec> {
        session
            .plots()
            .iter()
            .filter(|plot| !self.plot_ids.contains(&plot.id))
            .collect()
    }

    /// Push `plot_added` and `state_changed` events for what changed since `self`.
    pub(crate) fn publish_changes(&self, session: &StataSession, shared: &Shared, id: &Value) {
        for plot in self.new_plots(session) {
            shared
                .events
                .push(EventKind::PlotAdded, id.clone(), json!({ "plot": plot }));
        }
        let mut changes = Vec::new();
        if session.dataset_revision() != self.dataset_revision {
            changes.push("dataset");
        }
        if session.structural_revision() != self.structural_revision {
            changes.push("structure");
        }
        if session.estimation_generation() != self.estimation_generation {
            changes.push("estimation");
        }
        if session.working_directory() != self.working_directory {
            changes.push("working_directory");
        }
        if !changes.is_empty() {
            shared.events.push(
                EventKind::StateChanged,
                id.clone(),
                json!({
                    "changes": changes,
                    "dataset_revision": session.dataset_revision(),
                    "structural_revision": session.structural_revision(),
                    "n_obs": session.dataset().n_obs(),
                    "n_vars": session.dataset().n_vars(),
                    "estimation_generation": session.estimation_generation(),
                    "working_directory": working_directory_display(session, shared),
                }),
            );
        }
    }
}

fn working_directory_display(session: &StataSession, shared: &Shared) -> String {
    path_display(session, shared, session.working_directory())
}

/// `path` as the `files.*` methods write it and take it.
fn path_display(session: &StataSession, shared: &Shared, path: &Path) -> String {
    if let Some(root) = shared.open_root() {
        return paths::display(root, &paths::locate(root, path));
    }
    let relative = match session.memory_fs() {
        Some(mem_fs) => mem_fs.display_relative(path),
        None => session.workspace_policy().display_relative(path),
    };
    relative.unwrap_or_else(|| path.display().to_string())
}

/// What `browse`, `edit` and `doedit` ask the workbench to bring into view.
fn window_json(session: &StataSession, shared: &Shared, request: WindowRequest) -> Value {
    match request {
        WindowRequest::Data {
            variable,
            observation,
            value_labels,
        } => json!({
            "window": "data",
            "variable": variable,
            "observation": observation,
            "value_labels": value_labels,
        }),
        WindowRequest::Editor { path } => json!({
            "window": "editor",
            "path": path.map(|path| path_display(session, shared, &path)),
        }),
    }
}

/// The diagnostic text of a kernel error, without the `(r(#))` suffix.
pub(crate) fn error_text(err: &SessionError) -> String {
    match err {
        SessionError::NotImplemented { command, .. } => format!("not implemented: {command}"),
        SessionError::SyntaxError { message, .. }
        | SessionError::TypeMismatch { message, .. }
        | SessionError::MacroError { message, .. }
        | SessionError::ProgramError { message, .. }
        | SessionError::IoError { message, .. }
        | SessionError::RuntimeError { message, .. } => message.clone(),
    }
}

/// Truncate `text` to at most `max` bytes on a character boundary.
fn truncate_output(mut text: String, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text, false);
    }
    let mut cut = max;
    while cut > 0 && !text.is_char_boundary(cut) {
        cut -= 1;
    }
    text.truncate(cut);
    (text, true)
}

/// Execute code through `run` and build the `session.eval` / `session.run_file` result.
fn execute(
    session: &mut StataSession,
    shared: &Shared,
    id: &Value,
    run: impl FnOnce(&mut StataSession) -> Result<ExecutionOutcome, SessionError>,
) -> Value {
    let generation_before = session.estimation_generation();
    let plots_before: Vec<String> = session.plots().iter().map(|p| p.id.clone()).collect();
    session.take_failed_command();
    let started = Instant::now();
    let result = run(session);
    let duration_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let (output, output_truncated) =
        truncate_output(session.take_output(), shared.max_output_bytes);
    // `Ok` means the code ran to completion (`capture` may have left `_rc` non-zero, which is
    // not a failure of the request); `exit #` with a non-zero code and errors arrive as `Err`.
    let (rc, error) = match &result {
        Ok(_) => (0, None),
        Err(err) => (err.rc(), Some(err)),
    };
    let cancelled = error.is_some_and(SessionError::is_interrupted);
    let command = session.take_failed_command();
    let error_json = error.map(|err| {
        let raw_message = error_text(err);
        let mut obj = json!({ "rc": err.rc(), "message": raw_message, "command": command });
        if let Some(diag) = rustata_kernel::commands::pkg_mirror::parse_binary_package_diagnostic(
            err.rc(),
            &raw_message,
        ) {
            if !raw_message.contains("\nWhy: ") {
                obj["message"] = json!(diag.format_cli_message());
            }
            if let Ok(val) = serde_json::to_value(diag) {
                obj["diagnostic"] = val;
            }
        }
        obj
    });
    if cancelled {
        shared.events.push(
            EventKind::Cancelled,
            id.clone(),
            json!({ "rc": rc, "message": rustata_kernel::session::INTERRUPTED_MESSAGE }),
        );
    } else if rc != 0 {
        shared.events.push(
            EventKind::Error,
            id.clone(),
            error_json
                .clone()
                .unwrap_or_else(|| json!({ "rc": rc, "message": "", "command": command })),
        );
    }
    let estimation_changed = session.estimation_generation() != generation_before;
    let estimation_card = if estimation_changed {
        EstimationCard::from_session(session, None)
            .and_then(|card| serde_json::to_value(card).ok())
            .unwrap_or(Value::Null)
    } else {
        Value::Null
    };
    let plots_added: Vec<String> = session
        .plots()
        .iter()
        .filter(|plot| !plots_before.contains(&plot.id))
        .map(|plot| plot.id.clone())
        .collect();
    let windows: Vec<Value> = session
        .take_window_requests()
        .into_iter()
        .map(|request| window_json(session, shared, request))
        .collect();
    json!({
        "rc": rc,
        "ok": rc == 0,
        "cancelled": cancelled,
        "output": output,
        "output_truncated": output_truncated,
        "error": error_json,
        "dataset_revision": session.dataset_revision(),
        "structural_revision": session.structural_revision(),
        "n_obs": session.dataset().n_obs(),
        "n_vars": session.dataset().n_vars(),
        "estimation_changed": estimation_changed,
        "estimation_card": estimation_card,
        "plots_added": plots_added,
        "windows": windows,
        "duration_ms": duration_ms,
    })
}

fn level_param(params: &Params<'_>) -> Result<Option<f64>, RpcError> {
    let level = params.u64_or("level", 0)?;
    match level {
        0 => Ok(None),
        10..=99 => Ok(Some(level as f64)),
        _ => Err(RpcError::invalid_params(
            "params.level must be an integer between 10 and 99",
        )),
    }
}

fn card(session: &StataSession, params: &Params<'_>) -> Result<EstimationCard, RpcError> {
    EstimationCard::from_session(session, level_param(params)?).ok_or_else(|| {
        RpcError::new(
            codes::NO_ESTIMATES,
            "no estimation results with e(b) are active",
        )
        .with_data(json!({ "rc": 301 }))
    })
}

/// Run one worker method.
pub(crate) fn dispatch(
    session: &mut StataSession,
    shared: &Shared,
    request: &RpcRequest,
) -> Result<Value, RpcError> {
    let id = &request.id;
    let raw_params = &request.params;
    let params = Params::new(raw_params);
    match request.method.as_str() {
        "session.eval" => {
            let code = params.required_str("code")?.to_string();
            // Lines from an editor, where several commands restore what they preserve.
            let selection = params.bool_or("selection", false)?;
            Ok(execute(session, shared, id, |session| match selection {
                true => session.eval_selection(&code),
                false => session.eval(&code),
            }))
        }
        "session.run_file" => {
            let raw = params.required_str("path")?;
            let resolved = files_run_path(session, shared.open_root(), raw)?;
            Ok(execute(session, shared, id, |session| {
                session.run_do_file(&resolved)
            }))
        }
        "session.inspect" => Ok(inspect::inspect(
            session,
            &working_directory_display(session, shared),
        )),
        "dataset.meta" => dataset_view::meta(session, raw_params),
        "dataset.page" => dataset_view::page(session, raw_params),
        "dataset.summary" => dataset_view::summary(session, raw_params),
        "dataset.merge_counts" => dataset_view::merge_counts(session, raw_params),
        "dataset.first_panel_gap" => dataset_view::first_panel_gap_rpc(session),
        "estimation.card" => {
            let card = card(session, &params)?;
            serde_json::to_value(card).map_err(|err| RpcError::internal(err.to_string()))
        }
        "estimation.export" => {
            let format_name = params.required_str("format")?;
            let format = ExportFormat::parse(format_name).ok_or_else(|| {
                RpcError::invalid_params(
                    "params.format must be one of \"latex\", \"markdown\", \"csv\"",
                )
            })?;
            let card = card(session, &params)?;
            Ok(json!({ "format": format, "content": card.export(format) }))
        }
        "plots.list" => Ok(json!({ "plots": session.plots() })),
        "plots.get" => {
            let plot_id = params.optional_str("id")?;
            let plot = match plot_id {
                Some(plot_id) => session.plots().iter().find(|plot| plot.id == plot_id),
                None => session.latest_plot(),
            };
            plot.map(|plot| json!({ "plot": plot })).ok_or_else(|| {
                RpcError::invalid_params(format!(
                    "plot {} not found",
                    plot_id.unwrap_or("(latest)")
                ))
            })
        }
        "files.list" => files::list(session, shared.open_root(), raw_params),
        "files.read_do" => files::read_do(session, shared.open_root(), raw_params),
        "files.write_do" => files::write_do(session, shared.open_root(), raw_params),
        "files.open_dta" => files::open_dta(session, shared.open_root(), raw_params),
        "files.import_data" => files::import_data(session, shared.open_root(), raw_params),
        "files.save_dta" => files::save_dta(session, shared.open_root(), raw_params),
        other => Err(RpcError::new(
            codes::METHOD_NOT_FOUND,
            format!("method not found: {other}"),
        )),
    }
}

/// `session.run_file` path: a workspace do-file (missing extension means `.do`).
fn files_run_path(
    session: &StataSession,
    open_root: Option<&Path>,
    raw: &str,
) -> Result<PathBuf, RpcError> {
    let value = json!({ "path": raw });
    let read = files::read_do_path(session, open_root, &value)?;
    Ok(read)
}
