//! One persistent, serialized Rustata session per Jupyter kernel process.

use std::time::Duration;

use rustata_protocol::{EventKind, ProtocolConfig, ProtocolSession, RpcRequest};
use serde_json::json;

#[derive(Debug)]
pub enum Output {
    Text(String),
    Svg(String),
}

#[derive(Debug)]
pub struct ExecutionError {
    pub name: String,
    pub message: String,
    pub traceback: Vec<String>,
}

impl ExecutionError {
    fn new(name: &str, message: &str, command: Option<&str>) -> Self {
        let mut traceback = Vec::new();
        if let Some(command) = command {
            traceback.push(format!(". {command}"));
        }
        traceback.push(format!("{name}: {message}"));
        Self {
            name: name.into(),
            message: message.into(),
            traceback,
        }
    }
}

pub struct Session(ProtocolSession);

impl Session {
    pub fn new() -> std::io::Result<Self> {
        let config = ProtocolConfig::new(std::env::current_dir()?);
        ProtocolSession::start(config).map(Self)
    }

    pub fn cancel(&self) {
        self.0.cancel();
    }

    /// The shell dispatches one cell at a time. Submit the entire cell as interactive
    /// input so locals persist and the Rustata parser handles multiline constructs.
    pub fn execute(&self, code: &str, mut emit: impl FnMut(Output)) -> Result<(), ExecutionError> {
        let events = self.0.events();
        let mut cursor = events.last_seq();
        let request = RpcRequest::new(cursor + 1, "session.eval", json!({ "code": code }));
        let mut pending = self.0.submit(request);
        let response = loop {
            // The worker publishes all events before replying. Drain once more after
            // receiving the reply, including any coalesced output at the tail.
            let response = pending.wait_timeout(Duration::from_millis(16));
            let batch = events.since(cursor, usize::MAX);
            cursor = batch.next_after;
            for event in batch.events {
                match event.kind {
                    EventKind::Output => {
                        if let Some(text) = event.data["text"].as_str() {
                            emit(Output::Text(text.to_owned()));
                        }
                    }
                    EventKind::PlotAdded => {
                        if let Some(svg) = event.data["plot"]["svg"].as_str() {
                            emit(Output::Svg(svg.to_owned()));
                        }
                    }
                    _ => {}
                }
            }
            if let Some(response) = response {
                break response;
            }
        };

        let Some(result) = response.result else {
            let message = response
                .error
                .map_or_else(|| "Missing execution result".into(), |e| e.message);
            return Err(ExecutionError::new("ProtocolError", &message, None));
        };
        // A captured Stata error can leave _rc nonzero while the cell succeeds.
        if result["ok"] == true {
            return Ok(());
        }
        let error = &result["error"];
        let name = if result["cancelled"] == true {
            "KeyboardInterrupt".into()
        } else {
            format!("r({})", result["rc"])
        };
        Err(ExecutionError::new(
            &name,
            error["message"].as_str().unwrap_or("Execution failed"),
            error["command"].as_str(),
        ))
    }

    /// Jupyter cursor offsets count Unicode code points, not UTF-8 bytes.
    pub fn complete(&self, code: &str, cursor: usize) -> (usize, Vec<String>) {
        let before: String = code.chars().take(cursor).collect();
        let prefix = before
            .rsplit(|ch: char| ch != '_' && !ch.is_alphanumeric())
            .next()
            .unwrap_or_default();
        let start = before.len() - prefix.len();
        let sigil = before[..start].chars().next_back();
        let start = before[..start].chars().count();
        let prefix = prefix.to_owned();
        let matches = self
            .0
            .run_on_session(move |session| match sigil {
                Some('`') => session
                    .local_macro_names()
                    .into_iter()
                    .filter(|name| name.starts_with(&prefix))
                    .collect(),
                Some('$') => session
                    .globals()
                    .keys()
                    .filter(|name| name.starts_with(&prefix))
                    .cloned()
                    .collect(),
                _ => session
                    .dataset()
                    .variables()
                    .iter()
                    .filter(|var| var.name.starts_with(&prefix))
                    .map(|var| var.name.clone())
                    .collect(),
            })
            .unwrap_or_default();
        (start, matches)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_share_locals_variables_and_estimates() {
        let session = Session::new().unwrap();
        session
            .execute(
                "set obs 12\ngen x = _n\ngen wage = x + mod(x,3)\nlocal y wage",
                |_| {},
            )
            .unwrap();
        session.execute("regress `y' x", |_| {}).unwrap();
        let mut text = String::new();
        session
            .execute("display e(N)", |out| {
                if let Output::Text(chunk) = out {
                    text.push_str(&chunk);
                }
            })
            .unwrap();
        assert_eq!(text.trim(), "12");
        assert_eq!(
            session.complete("* é\nlist wa", 11),
            (9, vec!["wage".into()])
        );
        assert_eq!(session.complete("list `y", 7), (6, vec!["y".into()]));
    }

    #[test]
    fn capture_and_recovery_after_an_error() {
        let session = Session::new().unwrap();
        let mut text = String::new();
        let err = session
            .execute("display 42\nconfirm variable absent\ndisplay 123", |out| {
                if let Output::Text(chunk) = out {
                    text.push_str(&chunk);
                }
            })
            .unwrap_err();
        assert_eq!(text.trim(), "42");
        assert_eq!(err.name, "r(111)");
        assert!(err.traceback.join("\n").contains("absent"));
        session
            .execute("capture confirm variable absent", |_| {})
            .unwrap();
        text.clear();
        session
            .execute("display _rc", |out| {
                if let Output::Text(chunk) = out {
                    text.push_str(&chunk);
                }
            })
            .unwrap();
        assert_eq!(text.trim(), "111");
    }

    #[test]
    fn each_visible_fit_survives_loops_quiet_fits_and_later_errors() {
        let session = Session::new().unwrap();
        let mut text = String::new();
        let error = session
            .execute(
                "quietly set obs 12\ngen x = _n\ngen y = x + mod(x,3)\n\
             foreach n in 8 12 {\nregress y x if x <= `n'\n}\n\
             quietly regress y x if x <= 6\nconfirm variable missingvar",
                |out| {
                    if let Output::Text(chunk) = out {
                        text.push_str(&chunk)
                    }
                },
            )
            .unwrap_err();
        assert_eq!(error.name, "r(111)");
        let counts: Vec<_> = text
            .lines()
            .filter_map(|line| {
                let (_, count) = line.split_once("Number of obs")?;
                Some(count.trim_start_matches([' ', '=']))
            })
            .collect();
        assert_eq!(counts, ["8", "12"]);
        session.execute("assert e(N) == 6", |_| {}).unwrap();
    }

    #[test]
    fn only_new_plots_are_displayed() {
        let session = Session::new().unwrap();
        let mut plots = vec![];
        let mut collect = |output| {
            if let Output::Svg(svg) = output {
                plots.push(svg);
            }
        };
        session
            .execute(
                "set obs 10\ngen x = _n\ngen y = x^2\nscatter y x\nscatter x y",
                &mut collect,
            )
            .unwrap();
        session.execute("display 1", collect).unwrap();
        assert_eq!(plots.len(), 2);
        assert!(plots.iter().all(|svg| svg.contains("<svg")));
    }
}
