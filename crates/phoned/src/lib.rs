//! `phoned`: the calli hub daemon.
//!
//! Listens on the control endpoint (a Unix socket, or TCP on Windows), accepts
//! newline-delimited JSON requests, and broadcasts call events to clients that
//! issued `watch`. Call control is delegated to a
//! [`calli_core::CallBackend`].

pub mod backends;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use calli_core::{
    BackendError, BackendEvent, BoxStream, CallBackend, Command, Endpoint, ErrorInfo, Event,
    Listener, Request, Response, ServerEvent, StatusInfo, PROTOCOL_VERSION,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;

pub use backends::{create_backend, BackendOptions, BACKEND_NAMES};

/// Maximum accepted request line length, in bytes.
const MAX_LINE_BYTES: usize = 64 * 1024;

/// Start the daemon and serve until Ctrl-C.
///
/// Removes the Unix socket file on a clean shutdown.
pub async fn serve(endpoint: Endpoint, backend: Arc<dyn CallBackend>) -> Result<()> {
    prepare_endpoint(&endpoint)?;
    let listener = match Listener::bind(&endpoint).await {
        Ok(listener) => listener,
        Err(err) if err.kind() == std::io::ErrorKind::AddrInUse => {
            let backend = calli_core::connect_blocking(&endpoint, Duration::from_millis(500))
                .ok()
                .and_then(running_backend);
            match backend {
                Some(name) => bail!(
                    "another phoned is already running on {endpoint} (backend: {name})\n\
                     hint: stop it, or run this one on its own endpoint, for example\n  \
                     phoned --socket tcp:127.0.0.1:9766 ...\n\
                     (then pass the same --socket or CALLI_SOCKET to the `calli` commands)"
                ),
                None => bail!(
                    "cannot bind {endpoint}: the address is already in use\n\
                     hint: another service is using the port; choose another one, for example\n  \
                     phoned --socket tcp:127.0.0.1:9766 ...\n\
                     (then pass the same --socket or CALLI_SOCKET to the `calli` commands)"
                ),
            }
        }
        Err(err) => {
            return Err(err).with_context(|| format!("failed to bind {endpoint}"));
        }
    };
    restrict_socket_permissions(&endpoint)?;
    if let Some(address) = endpoint.tcp_addr() {
        if !address.ip().is_loopback() {
            eprintln!(
                "warning: the control endpoint {} is reachable beyond this machine and \
                 has no authentication; keep it on 127.0.0.1 and use an SSH tunnel or VPN",
                endpoint
            );
        }
    }

    let (events_tx, _) = broadcast::channel::<ServerEvent>(256);
    spawn_event_pump(Arc::clone(&backend), events_tx.clone());

    eprintln!(
        "phoned {} listening on {} (backend: {})",
        env!("CARGO_PKG_VERSION"),
        endpoint,
        backend.name()
    );

    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);

    loop {
        tokio::select! {
            _ = &mut shutdown => {
                eprintln!("shutting down");
                break;
            }
            accepted = listener.accept() => {
                match accepted {
                    Ok(stream) => {
                        let backend = Arc::clone(&backend);
                        let events = events_tx.clone();
                        tokio::spawn(async move {
                            if let Err(err) = handle_client(stream, backend, events).await {
                                eprintln!("client error: {err:#}");
                            }
                        });
                    }
                    Err(err) => eprintln!("accept failed: {err}"),
                }
            }
        }
    }

    if let Some(socket) = endpoint.unix_path() {
        let _ = std::fs::remove_file(socket);
    }
    Ok(())
}

/// Create the Unix socket directory with user-only permissions and remove a
/// stale socket file left by a crashed daemon. TCP endpoints need no
/// preparation.
fn prepare_endpoint(endpoint: &Endpoint) -> Result<()> {
    let Some(socket) = endpoint.unix_path() else {
        return Ok(());
    };

    if let Some(parent) = socket.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700))
                .with_context(|| format!("failed to restrict {}", parent.display()))?;
        }
    }

    if socket.exists() {
        // A live daemon means we must not steal the socket.
        if let Ok(stream) = calli_core::connect_blocking(endpoint, Duration::from_millis(500)) {
            let backend = running_backend(stream)
                .map(|name| format!(" (backend: {name})"))
                .unwrap_or_default();
            bail!(
                "another phoned is already running on {}{backend}\n\
                 hint: stop it, or run this one on its own socket, for example\n  \
                 CALLI_SOCKET=$XDG_RUNTIME_DIR/calli/other.sock calli serve ...\n\
                 (then set the same CALLI_SOCKET for the `calli` commands)",
                socket.display()
            );
        }
        std::fs::remove_file(socket)
            .with_context(|| format!("failed to remove stale socket {}", socket.display()))?;
    }
    Ok(())
}

/// Ask a running daemon which backend it uses. Best effort, short timeouts.
fn running_backend<S>(mut stream: S) -> Option<String>
where
    S: std::io::Read + std::io::Write,
{
    use std::io::BufRead;

    let request = Request {
        id: 1,
        command: Command::Status,
    };
    writeln!(stream, "{}", serde_json::to_string(&request).ok()?).ok()?;
    let mut line = String::new();
    std::io::BufReader::new(stream).read_line(&mut line).ok()?;
    let response: Response = serde_json::from_str(line.trim()).ok()?;
    response.data?.get("backend")?.as_str().map(str::to_string)
}

fn restrict_socket_permissions(endpoint: &Endpoint) -> Result<()> {
    #[cfg(unix)]
    if let Some(socket) = endpoint.unix_path() {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o600))
            .with_context(|| format!("failed to restrict {}", socket.display()))?;
    }
    #[cfg(not(unix))]
    let _ = endpoint;
    Ok(())
}

/// Forward backend events to control-plane watchers with sequence numbers.
fn spawn_event_pump(backend: Arc<dyn CallBackend>, events: broadcast::Sender<ServerEvent>) {
    let mut backend_events = backend.subscribe();
    tokio::spawn(async move {
        let seq = AtomicU64::new(1);
        loop {
            let event = match backend_events.recv().await {
                Ok(BackendEvent::CallUpdated(call)) => Event::CallUpdated(call),
                Ok(BackendEvent::CallEnded(call)) => Event::CallEnded(call),
                Err(broadcast::error::RecvError::Lagged(skipped)) => {
                    eprintln!("event pump lagged, skipped {skipped} events");
                    continue;
                }
                Err(broadcast::error::RecvError::Closed) => break,
            };
            let event = ServerEvent {
                seq: seq.fetch_add(1, Ordering::Relaxed),
                event,
            };
            // No watchers is fine.
            let _ = events.send(event);
        }
    });
}

async fn handle_client(
    stream: BoxStream,
    backend: Arc<dyn CallBackend>,
    events: broadcast::Sender<ServerEvent>,
) -> Result<()> {
    let (read_half, write_half) = tokio::io::split(stream);
    let mut lines = BufReader::new(read_half).lines();
    let (out_tx, mut out_rx) = mpsc::channel::<String>(256);

    let writer = tokio::spawn(async move {
        let mut write_half = write_half;
        while let Some(line) = out_rx.recv().await {
            if write_half.write_all(line.as_bytes()).await.is_err()
                || write_half.write_all(b"\n").await.is_err()
                || write_half.flush().await.is_err()
            {
                break;
            }
        }
    });

    let mut forwarders: Vec<JoinHandle<()>> = Vec::new();

    while let Some(line) = lines.next_line().await? {
        if line.len() > MAX_LINE_BYTES {
            let error = ErrorInfo::new("bad_request", "request line is too long");
            send_to(&out_tx, &Response::error(0, error)).await?;
            break;
        }
        let line = line.trim();
        if line.is_empty() {
            continue;
        }

        let request: Request = match serde_json::from_str(line) {
            Ok(request) => request,
            Err(err) => {
                let error = ErrorInfo::new("bad_request", format!("invalid request JSON: {err}"))
                    .with_hint(
                        "send one JSON object per line, for example {\"id\":1,\"cmd\":\"status\"}",
                    );
                send_to(&out_tx, &Response::error(0, error)).await?;
                // Fail closed. Skipping bad lines would let an HTTP request
                // (whose body a browser can control) smuggle a JSON command
                // past the HTTP request line and headers.
                break;
            }
        };

        if matches!(request.command, Command::Watch) {
            let response = Response::ok(request.id, serde_json::json!({ "watching": true }));
            send_to(&out_tx, &response).await?;

            let mut rx = events.subscribe();
            let tx = out_tx.clone();
            forwarders.push(tokio::spawn(async move {
                while let Ok(event) = rx.recv().await {
                    match serde_json::to_string(&event) {
                        Ok(line) => {
                            if tx.send(line).await.is_err() {
                                break;
                            }
                        }
                        Err(err) => eprintln!("failed to serialize event: {err}"),
                    }
                }
            }));
            continue;
        }

        let response = execute(request.id, request.command, &backend).await;
        send_to(&out_tx, &response).await?;
    }

    for forwarder in forwarders {
        forwarder.abort();
    }
    drop(out_tx);
    let _ = writer.await;
    Ok(())
}

async fn send_to(out: &mpsc::Sender<String>, response: &Response) -> Result<()> {
    let line = serde_json::to_string(response).context("failed to serialize response")?;
    out.send(line)
        .await
        .map_err(|_| anyhow::anyhow!("client disconnected"))
}

async fn execute(id: u64, command: Command, backend: &Arc<dyn CallBackend>) -> Response {
    match command {
        Command::Ping => Response::ok(id, serde_json::json!({ "pong": true })),
        Command::Status => match backend.status().await {
            Ok(call) => {
                let status = StatusInfo {
                    daemon_version: env!("CARGO_PKG_VERSION").to_string(),
                    protocol_version: PROTOCOL_VERSION,
                    backend: backend.name().to_string(),
                    call,
                };
                to_response(id, &status)
            }
            Err(err) => backend_error(id, err),
        },
        Command::Devices => match backend.devices().await {
            Ok(devices) => to_response(id, &serde_json::json!({ "devices": devices })),
            Err(err) => backend_error(id, err),
        },
        Command::Calls => match backend.status().await {
            Ok(Some(call)) => to_response(id, &serde_json::json!({ "calls": [call] })),
            Ok(None) => to_response(id, &serde_json::json!({ "calls": [] })),
            Err(err) => backend_error(id, err),
        },
        Command::Dial { number } => {
            if let Err(error) = validate_number(&number) {
                return Response::error(id, error);
            }
            match backend.dial(number.trim()).await {
                Ok(call) => to_response(id, &serde_json::json!({ "call": call })),
                Err(err) => backend_error(id, err),
            }
        }
        Command::Answer => match backend.answer().await {
            Ok(call) => to_response(id, &serde_json::json!({ "call": call })),
            Err(err) => backend_error(id, err),
        },
        Command::Hangup => match backend.hangup().await {
            Ok(call) => to_response(id, &serde_json::json!({ "call": call })),
            Err(err) => backend_error(id, err),
        },
        Command::Dtmf { digits } => {
            let digits = match calli_core::backend::check_dtmf(&digits) {
                Ok(digits) => digits,
                Err(err) => return backend_error(id, err),
            };
            match backend.send_dtmf(&digits).await {
                Ok(call) => to_response(id, &serde_json::json!({ "call": call, "digits": digits })),
                Err(err) => backend_error(id, err),
            }
        }
        Command::Watch => {
            // Handled by the caller: watch needs the event subscription.
            Response::error(id, ErrorInfo::new("internal", "unexpected watch handling"))
        }
    }
}

fn to_response(id: u64, value: &impl serde::Serialize) -> Response {
    match serde_json::to_value(value) {
        Ok(value) => Response::ok(id, value),
        Err(err) => Response::error(
            id,
            ErrorInfo::new("internal", format!("failed to serialize response: {err}")),
        ),
    }
}

fn backend_error(id: u64, error: BackendError) -> Response {
    let mut info = ErrorInfo::new(error.code, error.message);
    if let Some(hint) = error.hint {
        info = info.with_hint(hint);
    }
    Response::error(id, info)
}

/// Accept only characters that can plausibly be dialed.
fn validate_number(number: &str) -> Result<(), ErrorInfo> {
    let trimmed = number.trim();
    if trimmed.is_empty() {
        return Err(ErrorInfo::new("invalid_number", "the number is empty"));
    }
    if trimmed.chars().count() > 32 {
        return Err(ErrorInfo::new(
            "invalid_number",
            "the number is longer than 32 characters",
        ));
    }
    let allowed =
        |c: char| c.is_ascii_digit() || matches!(c, '+' | '*' | '#' | '-' | ' ' | '(' | ')');
    if let Some(bad) = trimmed.chars().find(|c| !allowed(*c)) {
        return Err(ErrorInfo::new(
            "invalid_number",
            format!("the number contains an unsupported character: {bad:?}"),
        ));
    }
    if !trimmed
        .chars()
        .any(|c| c.is_ascii_digit() || c == '*' || c == '#')
    {
        return Err(ErrorInfo::new(
            "invalid_number",
            "the number must contain at least one digit, `*` or `#`",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::validate_number;

    #[test]
    fn accepts_common_numbers() {
        assert!(validate_number("+81 90-1234-5678").is_ok());
        assert!(validate_number("0312345678").is_ok());
        assert!(validate_number("*123#").is_ok());
    }

    #[test]
    fn rejects_bad_numbers() {
        assert!(validate_number("").is_err());
        assert!(validate_number("abc").is_err());
        assert!(validate_number("123456789012345678901234567890123").is_err());
        assert!(validate_number("+").is_err());
    }
}
