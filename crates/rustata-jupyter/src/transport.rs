//! Jupyter wire protocol. Keep control and heartbeat responsive during long evaluations.
use std::{collections::VecDeque, path::Path, sync::Arc};

use anyhow::{Context, Result, ensure};
use jupyter_protocol::{
    CommInfoReply, CompleteReply, ConnectionInfo, DisplayData, ErrorOutput, ExecuteInput,
    ExecuteReply, ExecuteRequest, HistoryReply, InspectReply, InterruptReply, IsCompleteReply,
    IsCompleteReplyStatus, JupyterMessage, JupyterMessageContent as Request, KernelInfoReply,
    LanguageInfo, MediaType, ReplyError, ReplyStatus, ShutdownReply, Status, StreamContent,
};
use jupyter_zmq_client::{
    KernelIoPubConnection, KernelShellConnection, create_kernel_control_connection,
    create_kernel_heartbeat_connection, create_kernel_iopub_connection,
    create_kernel_shell_connection, create_kernel_stdin_connection,
};
use tokio::sync::mpsc;
use zeromq::{SocketRecv, SocketSend};

use crate::session::{Output, Session};

pub async fn run(path: &Path) -> Result<()> {
    let info: ConnectionInfo = serde_json::from_reader(std::fs::File::open(path)?)
        .context("invalid Jupyter connection file")?;
    ensure!(
        info.signature_scheme == "hmac-sha256",
        "unsupported Jupyter signature scheme"
    );
    let id = JupyterMessage::new(Status::idle(), None).header.session;
    let session = Arc::new(Session::new()?);
    let mut heartbeat = create_kernel_heartbeat_connection(&info).await?;
    let mut control = create_kernel_control_connection(&info, &id).await?;
    let shell = create_kernel_shell_connection(&info, &id).await?;
    let _stdin = create_kernel_stdin_connection(&info, &id).await?;
    let publish = create_kernel_iopub_connection(&info, &id).await?;

    let controls = async {
        loop {
            let parent = read_request(&mut control).await?;
            match &parent.content {
                Request::InterruptRequest(_) => {
                    session.cancel();
                    control
                        .send(InterruptReply::new().as_child_of(&parent))
                        .await?;
                }
                Request::ShutdownRequest(req) => {
                    session.cancel();
                    control
                        .send(shutdown(req.restart).as_child_of(&parent))
                        .await?;
                    return Ok(());
                }
                Request::KernelInfoRequest(_) => {
                    control.send(kernel_info().as_child_of(&parent)).await?
                }
                _ => {}
            }
        }
    };
    let beats = async {
        loop {
            let ping = heartbeat.socket.recv().await?;
            heartbeat.socket.send(ping).await?;
        }
    };
    tokio::select! {
        result = beats => result,
        result = controls => result,
        result = serve(shell, publish, &session) => result,
    }
}

// Both shell and control are ROUTER sockets. A malformed or unauthenticated
// packet should be dropped without terminating the user's live session.
async fn read_request(socket: &mut KernelShellConnection) -> Result<JupyterMessage> {
    use jupyter_zmq_client::RuntimeError::*;
    loop {
        match socket.read().await {
            Ok(message) => return Ok(message),
            Err(
                DecodeError(_)
                | InsufficientMessageParts(_)
                | MissingDelimiter
                | MissingHmac
                | ParseError { .. }
                | VerifyError(_)
                | SerdeError(_),
            ) => continue,
            Err(err) => return Err(err.into()),
        }
    }
}

fn shutdown(restart: bool) -> ShutdownReply {
    ShutdownReply {
        restart,
        status: ReplyStatus::Ok,
        error: None,
    }
}

async fn serve(
    mut shell: KernelShellConnection,
    mut publish: KernelIoPubConnection,
    session: &Arc<Session>,
) -> Result<()> {
    let mut count = 0;
    let mut aborted = VecDeque::new();
    loop {
        let (parent, queued_at_error) = match aborted.pop_front() {
            Some(message) => (message, true),
            None => (read_request(&mut shell).await?, false),
        };
        publish.send(Status::busy().as_child_of(&parent)).await?;
        let reply = match &parent.content {
            Request::ExecuteRequest(_) if queued_at_error => ExecuteReply {
                status: ReplyStatus::Aborted,
                execution_count: count.into(),
                ..Default::default()
            }
            .as_child_of(&parent),
            Request::ExecuteRequest(req) => {
                if !req.silent && req.store_history {
                    count += 1;
                }
                let response = execute(session, &mut publish, &parent, req, count).await?;
                if req.stop_on_error && matches!(response.status, ReplyStatus::Error) {
                    // Snapshot only messages already waiting before we send the error
                    // reply. Newly submitted cells must be allowed to recover. Retain
                    // other requests in order, answering them normally.
                    loop {
                        tokio::select! {
                            biased;
                            message = read_request(&mut shell) => aborted.push_back(message?),
                            _ = std::future::ready(()) => break,
                        }
                    }
                }
                response.as_child_of(&parent)
            }
            Request::CompleteRequest(req) => {
                let (start, matches) = session.complete(&req.code, req.cursor_pos);
                CompleteReply {
                    matches,
                    cursor_start: start,
                    cursor_end: req.cursor_pos,
                    status: ReplyStatus::Ok,
                    metadata: Default::default(),
                    error: None,
                }
                .as_child_of(&parent)
            }
            Request::KernelInfoRequest(_) => kernel_info().as_child_of(&parent),
            Request::CommInfoRequest(_) => CommInfoReply::default().as_child_of(&parent),
            Request::HistoryRequest(_) => HistoryReply::default().as_child_of(&parent),
            Request::InspectRequest(_) => InspectReply::default().as_child_of(&parent),
            Request::IsCompleteRequest(_) => IsCompleteReply {
                status: IsCompleteReplyStatus::Unknown,
                indent: String::new(),
            }
            .as_child_of(&parent),
            Request::ShutdownRequest(req) => shutdown(req.restart).as_child_of(&parent),
            _ => {
                publish.send(Status::idle().as_child_of(&parent)).await?;
                continue;
            }
        };
        shell.send(reply).await?;
        publish.send(Status::idle().as_child_of(&parent)).await?;
        if matches!(parent.content, Request::ShutdownRequest(_)) {
            return Ok(());
        }
    }
}

async fn execute(
    session: &Arc<Session>,
    publish: &mut KernelIoPubConnection,
    parent: &JupyterMessage,
    req: &ExecuteRequest,
    count: usize,
) -> Result<ExecuteReply> {
    if !req.silent {
        publish
            .send(
                ExecuteInput {
                    code: req.code.clone(),
                    execution_count: count.into(),
                }
                .as_child_of(parent),
            )
            .await?;
    }

    // Bound buffering between the synchronous session and the asynchronous publisher.
    let (tx, mut rx) = mpsc::channel(32);
    let code = req.code.clone();
    let session = Arc::clone(session);
    let silent = req.silent;
    let work = tokio::task::spawn_blocking(move || {
        session.execute(&code, |output| {
            if !silent {
                let _ = tx.blocking_send(output);
            }
        })
    });
    while let Some(output) = rx.recv().await {
        let message = match output {
            Output::Text(text) => StreamContent::stdout(&text).as_child_of(parent),
            Output::Svg(svg) => DisplayData::from(MediaType::Svg(svg)).as_child_of(parent),
        };
        publish.send(message).await?;
    }

    let mut reply = ExecuteReply {
        execution_count: count.into(),
        user_expressions: Some(Default::default()),
        ..Default::default()
    };
    if let Err(err) = work.await? {
        if !silent {
            publish
                .send(
                    ErrorOutput {
                        ename: err.name.clone(),
                        evalue: err.message.clone(),
                        traceback: err.traceback.clone(),
                    }
                    .as_child_of(parent),
                )
                .await?;
        }
        reply.status = ReplyStatus::Error;
        reply.error = Some(Box::new(ReplyError {
            ename: err.name,
            evalue: err.message,
            traceback: err.traceback,
        }));
    }
    Ok(reply)
}

fn kernel_info() -> KernelInfoReply {
    let version = env!("CARGO_PKG_VERSION");
    KernelInfoReply {
        status: ReplyStatus::Ok,
        protocol_version: "5.3".into(),
        implementation: "rustata".into(),
        implementation_version: version.into(),
        language_info: LanguageInfo {
            name: "stata".into(),
            version: version.into(),
            mimetype: Some("text/x-stata".into()),
            file_extension: Some(".do".into()),
            pygments_lexer: Some("stata".into()),
            codemirror_mode: None,
            nbconvert_exporter: None,
        },
        banner: format!("Rustata {version}"),
        help_links: vec![],
        debugger: false,
        error: None,
    }
}
