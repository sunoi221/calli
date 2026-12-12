//! The local HTTP/WebSocket server used by the browser audio client.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Query, State as AxumState};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use axum::Router;
use calli_core::Endpoint;
use tokio::net::TcpListener;
use tokio::sync::{broadcast, mpsc, watch, Mutex};

use crate::bridge::Bridge;
use crate::client;
use crate::BYTES_PER_FRAME;

/// Configuration for the network audio server.
#[derive(Debug, Clone)]
pub struct AudioConfig {
    /// Address to listen on. Keep this on localhost and use an SSH tunnel.
    pub listen: SocketAddr,
    /// Control endpoint of the running `phoned`.
    pub endpoint: Endpoint,
    /// Override the PipeWire source node name.
    pub capture_node: Option<String>,
    /// Override the PipeWire sink node name.
    pub playback_node: Option<String>,
    /// Keep WirePlumber's links to the PC speakers/microphone.
    ///
    /// When false (the default), `calli audio` detaches the call stream from
    /// local ALSA devices so only the browser hears and speaks.
    pub local_audio: bool,
    /// Access token the browser must present on `/ws`.
    ///
    /// `None` generates a random token at startup. The token is printed in the
    /// URL to open, so only someone who can see the `calli audio` output can
    /// connect.
    pub token: Option<String>,
}

/// Shared state between WebSocket clients, the call watcher, and the bridge.
pub struct State {
    capture_tx: broadcast::Sender<Vec<u8>>,
    status_tx: broadcast::Sender<String>,
    status: Mutex<String>,
    playback: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    client_busy: AtomicBool,
    token: String,
}

impl State {
    fn new(token: String) -> Self {
        let (capture_tx, _) = broadcast::channel(64);
        let (status_tx, _) = broadcast::channel(16);
        Self {
            capture_tx,
            status_tx,
            status: Mutex::new("waiting for an active call".to_string()),
            playback: Mutex::new(None),
            client_busy: AtomicBool::new(false),
            token,
        }
    }

    /// Update the human-readable state shown in the browser.
    pub(crate) async fn set_status(&self, status: impl Into<String>) {
        let status = status.into();
        let changed = {
            let mut current = self.status.lock().await;
            if *current == status {
                false
            } else {
                *current = status.clone();
                true
            }
        };
        if changed {
            let _ = self.status_tx.send(status);
        }
    }

    async fn status(&self) -> String {
        self.status.lock().await.clone()
    }

    /// Sender for PCM captured from the phone.
    pub(crate) fn capture_sender(&self) -> broadcast::Sender<Vec<u8>> {
        self.capture_tx.clone()
    }

    /// Install or remove the sink for microphone frames from the browser.
    pub(crate) async fn set_playback(&self, playback: Option<mpsc::Sender<Vec<u8>>>) {
        *self.playback.lock().await = playback;
    }
}

/// Run the audio server until the process is stopped.
pub async fn run(config: AudioConfig) -> Result<()> {
    let token = match config.token.clone() {
        Some(token) if !token.is_empty() => token,
        Some(_) => anyhow::bail!("the audio token must not be empty"),
        None => random_token().context("failed to generate an audio access token")?,
    };
    let state = Arc::new(State::new(token.clone()));

    let (active_tx, active_rx) = watch::channel(false);
    tokio::spawn(client::watch_calls(
        config.endpoint.clone(),
        active_tx,
        Arc::clone(&state),
    ));
    tokio::spawn(supervise(Arc::clone(&state), active_rx, config.clone()));

    let app = Router::new()
        .route("/", get(index))
        .route("/ws", get(websocket))
        .with_state(state);

    let listener = TcpListener::bind(config.listen)
        .await
        .with_context(|| format!("failed to bind {}", config.listen))?;
    let port = config.listen.port();
    eprintln!("audio: serving http://{}", config.listen);
    eprintln!("audio: open http://127.0.0.1:{port}/#token={token}");
    eprintln!("audio: from another machine, open the same URL through an SSH tunnel");
    if !config.listen.ip().is_loopback() {
        eprintln!(
            "audio: warning: listening on {} exposes call audio beyond this machine; \
             traffic is unencrypted, keep it on 127.0.0.1 and use an SSH tunnel",
            config.listen
        );
    }
    axum::serve(listener, app)
        .await
        .context("audio server failed")?;
    Ok(())
}

async fn index() -> Html<&'static str> {
    Html(include_str!("../web/index.html"))
}

/// Generate a 128-bit random token, hex encoded.
fn random_token() -> std::io::Result<String> {
    #[cfg(unix)]
    {
        use std::io::Read as _;

        let mut bytes = [0u8; 16];
        std::fs::File::open("/dev/urandom")?.read_exact(&mut bytes)?;
        Ok(bytes.iter().map(|byte| format!("{byte:02x}")).collect())
    }
    #[cfg(not(unix))]
    {
        Err(std::io::Error::new(
            std::io::ErrorKind::Unsupported,
            "generating an audio token requires /dev/urandom; \
             the audio server is only supported on Linux",
        ))
    }
}

/// Compare two strings without returning early on the first mismatch.
fn token_matches(given: &str, expected: &str) -> bool {
    let (given, expected) = (given.as_bytes(), expected.as_bytes());
    given.len() == expected.len()
        && given
            .iter()
            .zip(expected)
            .fold(0u8, |diff, (a, b)| diff | (a ^ b))
            == 0
}

/// Reject cross-site WebSocket requests.
///
/// Browsers always send `Origin` on WebSocket handshakes. It must name the same
/// host the page was served from, so another web page open in the same browser
/// cannot connect to the local audio server. Non-browser clients that send no
/// `Origin` are allowed; they still need the token.
fn origin_allowed(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN) else {
        return true;
    };
    let (Ok(origin), Some(Ok(host))) = (
        origin.to_str(),
        headers.get(header::HOST).map(|host| host.to_str()),
    ) else {
        return false;
    };
    let origin_host = origin
        .strip_prefix("http://")
        .or_else(|| origin.strip_prefix("https://"));
    origin_host == Some(host)
}

async fn websocket(
    upgrade: WebSocketUpgrade,
    headers: HeaderMap,
    Query(query): Query<HashMap<String, String>>,
    AxumState(state): AxumState<Arc<State>>,
) -> Response {
    if !origin_allowed(&headers) {
        eprintln!("audio: rejected a WebSocket request from another origin");
        return (StatusCode::FORBIDDEN, "cross-origin request rejected\n").into_response();
    }
    let authorized = query
        .get("token")
        .is_some_and(|token| token_matches(token, &state.token));
    if !authorized {
        eprintln!("audio: rejected a WebSocket request with a missing or wrong token");
        return (
            StatusCode::UNAUTHORIZED,
            "missing or wrong token: open the URL printed by `calli audio`\n",
        )
            .into_response();
    }
    upgrade
        .on_upgrade(move |socket| handle_socket(socket, state))
        .into_response()
}

async fn handle_socket(mut socket: WebSocket, state: Arc<State>) {
    if state.client_busy.swap(true, Ordering::AcqRel) {
        let _ = socket
            .send(Message::Text(
                "busy: another audio client is already connected"
                    .to_string()
                    .into(),
            ))
            .await;
        let _ = socket.send(Message::Close(None)).await;
        return;
    }
    let _busy = BusyGuard {
        state: Arc::clone(&state),
    };
    let mut mic_frames: u64 = 0;
    let mut mic_peak: u16 = 0;
    let mut mic_reported: u64 = 0;
    let mut warned_bad_frame = false;
    eprintln!("audio: client connected");

    let mut capture = state.capture_tx.subscribe();
    let mut status = state.status_tx.subscribe();
    let mut meter = tokio::time::interval(Duration::from_secs(1));
    meter.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    if socket
        .send(Message::Text(state.status().await.into()))
        .await
        .is_err()
    {
        return;
    }

    loop {
        tokio::select! {
            frame = capture.recv() => {
                match frame {
                    Ok(frame) => {
                        if socket.send(Message::Binary(frame.into())).await.is_err() {
                            break;
                        }
                    }
                    Err(broadcast::error::RecvError::Lagged(skipped)) => {
                        eprintln!("audio: client lagged, skipped {skipped} frames");
                    }
                    Err(broadcast::error::RecvError::Closed) => break,
                }
            }
            status = status.recv() => {
                if let Ok(status) = status {
                    if socket.send(Message::Text(status.into())).await.is_err() {
                        break;
                    }
                }
            }
            _ = meter.tick() => {
                if mic_frames > mic_reported {
                    let frames = mic_frames - mic_reported;
                    mic_reported = mic_frames;
                    if mic_peak == 0 {
                        eprintln!("audio: microphone frames are silent ({frames}/s)");
                    } else {
                        let db = 20.0 * (f64::from(mic_peak) / 32768.0).log10();
                        eprintln!(
                            "audio: microphone {frames} frames/s peak {db:.0} dBFS"
                        );
                    }
                    mic_peak = 0;
                }
            }
            incoming = socket.recv() => {
                match incoming {
                    Some(Ok(Message::Binary(frame))) => {
                        if frame.len() == BYTES_PER_FRAME {
                            mic_frames += 1;
                            let peak = frame
                                .as_chunks::<2>()
                                .0
                                .iter()
                                .map(|pair| i16::from_le_bytes(*pair).unsigned_abs())
                                .max()
                                .unwrap_or(0);
                            if peak > mic_peak {
                                mic_peak = peak;
                            }
                            if mic_frames == 1 {
                                eprintln!("audio: receiving microphone audio");
                            }
                            if let Some(tx) = state.playback.lock().await.as_ref() {
                                // Drop instead of queueing forever if the call
                                // audio sink is not keeping up.
                                let _ = tx.try_send(frame.to_vec());
                            }
                        } else if !warned_bad_frame {
                            warned_bad_frame = true;
                            eprintln!(
                                "audio: ignoring microphone frame of {} bytes (expected {})",
                                frame.len(),
                                BYTES_PER_FRAME
                            );
                        }
                    }
                    Some(Ok(Message::Close(_))) | None => break,
                    Some(Err(error)) => {
                        eprintln!("audio: client disconnected: {error}");
                        break;
                    }
                    _ => {}
                }
            }
        }
    }

    if mic_frames > 0 {
        eprintln!("audio: client sent {mic_frames} microphone frames");
    }
    eprintln!("audio: client disconnected");
}

/// Release the single-client slot when a WebSocket handler leaves.
struct BusyGuard {
    state: Arc<State>,
}

impl Drop for BusyGuard {
    fn drop(&mut self) {
        self.state.client_busy.store(false, Ordering::Release);
    }
}

/// Start the bridge when a call becomes active and stop it afterwards.
async fn supervise(state: Arc<State>, mut active: watch::Receiver<bool>, config: AudioConfig) {
    let mut bridge: Option<Bridge> = None;
    let mut warned = false;
    let mut is_active = *active.borrow();
    let mut ticker = tokio::time::interval(Duration::from_millis(500));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        tokio::select! {
            changed = active.changed() => {
                if changed.is_err() {
                    break;
                }
                is_active = *active.borrow();
                if !is_active {
                    warned = false;
                }
            }
            _ = ticker.tick() => {
                if !is_active || bridge.is_some() {
                    continue;
                }
                match Bridge::start(&config, Arc::clone(&state)).await {
                    Ok(started) => {
                        bridge = Some(started);
                        warned = false;
                        state.set_status("in call (audio bridge connected)").await;
                        eprintln!("audio: bridge started");
                    }
                    Err(error) => {
                        // The SCO nodes can appear a moment after the call goes
                        // active, so keep retrying without spamming the log.
                        if !warned {
                            eprintln!("audio: waiting for HFP audio nodes: {error:#}");
                            state
                                .set_status(format!("in call; waiting for audio: {error}"))
                                .await;
                            warned = true;
                        }
                    }
                }
            }
        }

        if !is_active {
            if let Some(started) = bridge.take() {
                started.stop().await;
                state.set_playback(None).await;
                state.set_status("waiting for an active call").await;
                eprintln!("audio: bridge stopped");
            }
        }
    }

    if let Some(started) = bridge.take() {
        started.stop().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;
    use tokio_tungstenite::tungstenite::Message as ClientMessage;

    use tokio_tungstenite::tungstenite::client::IntoClientRequest;
    use tokio_tungstenite::tungstenite::Error as WsError;

    async fn spawn_server() -> SocketAddr {
        let app = Router::new()
            .route("/ws", get(websocket))
            .with_state(Arc::new(State::new("secret".to_string())));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        addr
    }

    async fn rejected_status(url: String, origin: Option<&str>) -> u16 {
        let mut request = url.into_client_request().unwrap();
        if let Some(origin) = origin {
            request
                .headers_mut()
                .insert("origin", origin.parse().unwrap());
        }
        match tokio_tungstenite::connect_async(request).await {
            Err(WsError::Http(response)) => response.status().as_u16(),
            other => panic!("expected an HTTP rejection, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn websocket_rejects_missing_or_wrong_token() {
        let addr = spawn_server().await;
        assert_eq!(rejected_status(format!("ws://{addr}/ws"), None).await, 401);
        assert_eq!(
            rejected_status(format!("ws://{addr}/ws?token=wrong"), None).await,
            401
        );
    }

    #[tokio::test]
    async fn websocket_rejects_other_origins() {
        let addr = spawn_server().await;
        let url = format!("ws://{addr}/ws?token=secret");
        assert_eq!(
            rejected_status(url.clone(), Some("https://evil.example")).await,
            403
        );
        assert_eq!(rejected_status(url, Some("null")).await, 403);
    }

    #[tokio::test]
    async fn websocket_accepts_same_origin() {
        let addr = spawn_server().await;
        let mut request = format!("ws://{addr}/ws?token=secret")
            .into_client_request()
            .unwrap();
        request
            .headers_mut()
            .insert("origin", format!("http://{addr}").parse().unwrap());
        tokio_tungstenite::connect_async(request).await.unwrap();
    }

    #[test]
    fn token_comparison() {
        assert!(token_matches("abc", "abc"));
        assert!(!token_matches("abd", "abc"));
        assert!(!token_matches("ab", "abc"));
        assert!(!token_matches("", "abc"));
        #[cfg(unix)]
        assert_eq!(random_token().unwrap().len(), 32);
        #[cfg(not(unix))]
        assert!(random_token().is_err());
    }

    #[tokio::test]
    async fn websocket_sends_initial_status() {
        let addr = spawn_server().await;
        let (mut client, _) =
            tokio_tungstenite::connect_async(format!("ws://{addr}/ws?token=secret"))
                .await
                .unwrap();
        let message = client.next().await.unwrap().unwrap();
        let text = match message {
            ClientMessage::Text(text) => text.to_string(),
            other => panic!("unexpected message: {other:?}"),
        };
        assert!(text.contains("waiting"), "{text}");
    }
}
