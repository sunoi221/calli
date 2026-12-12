//! Control-plane protocol types.
//!
//! The wire format is newline-delimited JSON (one object per line) over a Unix
//! socket. Requests carry a client-chosen `id`, responses echo it, and events
//! are pushed asynchronously to clients that issued `watch`.
//!
//! See `docs/protocol.md` for the full specification.

use serde::{Deserialize, Serialize};

/// Version of the wire protocol. Bump this whenever the shape changes.
pub const PROTOCOL_VERSION: u32 = 2;

/// A request sent by a client to `phoned`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Request {
    /// Client-chosen identifier, echoed back in the [`Response`].
    pub id: u64,
    /// The command to execute.
    #[serde(flatten)]
    pub command: Command,
}

/// A command a client can ask the daemon to perform.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Command {
    /// Liveness check.
    Ping,
    /// Daemon and backend status.
    Status,
    /// List known devices / paired phones.
    Devices,
    /// List calls. Only one call is tracked at a time for now.
    Calls,
    /// Place an outgoing call.
    Dial { number: String },
    /// Answer the current incoming call.
    Answer,
    /// Hang up the current call.
    Hangup,
    /// Send DTMF tones (`0-9`, `*`, `#`, `A-D`) on the active call.
    /// Added in protocol version 2.
    Dtmf { digits: String },
    /// Subscribe to call events on this connection after the OK response.
    Watch,
}

/// The result of a [`Request`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Response {
    /// Echo of the request id.
    pub id: u64,
    /// Whether the command succeeded.
    pub ok: bool,
    /// Command-specific payload when `ok` is true.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<serde_json::Value>,
    /// Failure details when `ok` is false.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<ErrorInfo>,
}

impl Response {
    /// Build a successful response.
    pub fn ok(id: u64, data: serde_json::Value) -> Self {
        Self {
            id,
            ok: true,
            data: Some(data),
            error: None,
        }
    }

    /// Build a failed response.
    pub fn error(id: u64, error: ErrorInfo) -> Self {
        Self {
            id,
            ok: false,
            data: None,
            error: Some(error),
        }
    }
}

/// Machine-readable failure information.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorInfo {
    /// Stable error code, for example `busy` or `no_call`.
    pub code: String,
    /// What went wrong.
    pub message: String,
    /// Suggested next step for the user, when known.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

impl ErrorInfo {
    /// Create a new error payload.
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            hint: None,
        }
    }

    /// Attach a hint describing what to do next.
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hint = Some(hint.into());
        self
    }
}

/// An asynchronously pushed event.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServerEvent {
    /// Monotonic per-daemon sequence number.
    pub seq: u64,
    /// The event payload, tagged with an `event` name.
    #[serde(flatten)]
    pub event: Event,
}

/// Kinds of events pushed to watchers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "snake_case")]
pub enum Event {
    /// The current call changed state or metadata.
    CallUpdated(CallInfo),
    /// The current call ended. The call is no longer active afterwards.
    CallEnded(CallInfo),
}

/// Direction of a call relative to the phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Call created by `dial`.
    Outgoing,
    /// Call created by the phone.
    Incoming,
}

/// Lifecycle of a call.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CallState {
    /// Outgoing call is being placed.
    Dialing,
    /// Incoming call is ringing, or an outgoing call is ringing at the far end.
    Ringing,
    /// Audio path is established.
    Active,
    /// Call is over.
    Ended,
}

impl CallState {
    /// Short human-readable label.
    pub fn label(self) -> &'static str {
        match self {
            CallState::Dialing => "dialing",
            CallState::Ringing => "ringing",
            CallState::Active => "active",
            CallState::Ended => "ended",
        }
    }
}

/// A snapshot of a call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CallInfo {
    /// Backend-assigned call identifier, for example `call-1`.
    pub id: String,
    /// The remote party number as dialed / as reported by the network.
    pub number: String,
    /// Whether the call is incoming or outgoing.
    pub direction: Direction,
    /// Current lifecycle state.
    pub state: CallState,
    /// Creation time as Unix milliseconds.
    pub started_at: i64,
}

/// Response payload for `status`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusInfo {
    /// Daemon version.
    pub daemon_version: String,
    /// Wire protocol version.
    pub protocol_version: u32,
    /// Active backend name, for example `mock`.
    pub backend: String,
    /// Current call, if any.
    pub call: Option<CallInfo>,
}
