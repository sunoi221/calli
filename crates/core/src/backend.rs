//! Pluggable call backends.
//!
//! A backend hides *how* calls are actually made: the mock backend used for
//! development, a Bluetooth HFP backend on Linux, or the Android app. The
//! daemon only talks to the [`CallBackend`] trait.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use tokio::sync::{broadcast, Mutex};

use crate::protocol::{CallInfo, CallState, Direction};

/// A backend failure with a stable code.
#[derive(Debug, Clone)]
pub struct BackendError {
    /// Machine-readable error code.
    pub code: &'static str,
    /// Human-readable explanation.
    pub message: String,
    /// What the caller could do next.
    pub hint: Option<&'static str>,
}

impl BackendError {
    /// Create a backend error.
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            hint: None,
        }
    }

    /// Attach a hint.
    pub fn with_hint(mut self, hint: &'static str) -> Self {
        self.hint = Some(hint);
        self
    }

    fn not_implemented(what: &str) -> Self {
        Self::new("not_implemented", format!("{what} is not implemented yet"))
            .with_hint("only the `mock` backend is available in this build")
    }
}

impl std::fmt::Display for BackendError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for BackendError {}

/// A device (phone) known to a backend.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceInfo {
    /// Backend-specific identifier.
    pub id: String,
    /// Human-readable name.
    pub name: String,
    /// Backend that provides this device.
    pub backend: String,
    /// Connection state, for example `connected` or `mock`.
    pub state: String,
}

/// Something that happened in the backend.
#[derive(Debug, Clone)]
pub enum BackendEvent {
    /// A call was created or changed state.
    CallUpdated(CallInfo),
    /// A call ended and is no longer active.
    CallEnded(CallInfo),
}

/// Abstracts the phone that actually places calls.
#[async_trait]
pub trait CallBackend: Send + Sync {
    /// Stable backend name (`mock`, `hfp`, `android`, ...).
    fn name(&self) -> &'static str;
    /// List devices this backend can use.
    async fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError>;
    /// Return the current call, if any.
    async fn status(&self) -> Result<Option<CallInfo>, BackendError>;
    /// Place a call and return its initial snapshot.
    async fn dial(&self, number: &str) -> Result<CallInfo, BackendError>;
    /// Answer the ringing call.
    async fn answer(&self) -> Result<CallInfo, BackendError>;
    /// Hang up the current call.
    async fn hangup(&self) -> Result<CallInfo, BackendError>;
    /// Send DTMF tones on the active call and return the call.
    ///
    /// `digits` has already been checked with [`check_dtmf`]. Backends that
    /// cannot send tones keep this default, which reports `not_supported`.
    async fn send_dtmf(&self, digits: &str) -> Result<CallInfo, BackendError> {
        let _ = digits;
        Err(BackendError::new(
            "not_supported",
            format!("the `{}` backend cannot send DTMF tones", self.name()),
        )
        .with_hint("use the hfp or modem backend for DTMF"))
    }
    /// Subscribe to backend events.
    fn subscribe(&self) -> broadcast::Receiver<BackendEvent>;
}

/// A backend that simulates a phone. Useful for development and tests.
pub struct MockBackend {
    inner: Arc<MockInner>,
}

struct MockInner {
    call: Mutex<Option<CallInfo>>,
    events: broadcast::Sender<BackendEvent>,
    next_id: AtomicU64,
}

impl Default for MockBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl MockBackend {
    /// Create a mock backend with no active call.
    pub fn new() -> Self {
        let (events, _) = broadcast::channel(64);
        Self {
            inner: Arc::new(MockInner {
                call: Mutex::new(None),
                events,
                next_id: AtomicU64::new(1),
            }),
        }
    }

    fn emit(&self, event: BackendEvent) {
        // Ignore the error: no watchers is a valid state.
        let _ = self.inner.events.send(event);
    }

    fn error_busy() -> BackendError {
        BackendError::new("busy", "another call is already in progress")
            .with_hint("hang up the current call first: `calli hangup`")
    }

    fn error_no_call() -> BackendError {
        BackendError::new("no_call", "there is no active call")
            .with_hint("place a call with `calli dial <number>`")
    }
}

#[async_trait]
impl CallBackend for MockBackend {
    fn name(&self) -> &'static str {
        "mock"
    }

    async fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError> {
        Ok(vec![DeviceInfo {
            id: "mock-0".to_string(),
            name: "Mock phone (simulated)".to_string(),
            backend: self.name().to_string(),
            state: "mock".to_string(),
        }])
    }

    async fn status(&self) -> Result<Option<CallInfo>, BackendError> {
        Ok(self.inner.call.lock().await.clone())
    }

    async fn dial(&self, number: &str) -> Result<CallInfo, BackendError> {
        let mut slot = self.inner.call.lock().await;
        if slot
            .as_ref()
            .is_some_and(|call| call.state != CallState::Ended)
        {
            return Err(Self::error_busy());
        }

        let id = self.inner.next_id.fetch_add(1, Ordering::Relaxed);
        let call = CallInfo {
            id: format!("call-{id}"),
            number: number.to_string(),
            direction: Direction::Outgoing,
            state: CallState::Dialing,
            started_at: unix_millis(),
        };
        *slot = Some(call.clone());
        drop(slot);
        self.emit(BackendEvent::CallUpdated(call.clone()));

        // Simulate the far end picking up so `calli watch` shows a useful
        // sequence without real hardware.
        let this = Arc::clone(&self.inner);
        let call_id = call.id.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(1500)).await;
            let mut slot = this.call.lock().await;
            if let Some(current) = slot.as_mut() {
                if current.id == call_id && current.state == CallState::Dialing {
                    current.state = CallState::Active;
                    let updated = current.clone();
                    drop(slot);
                    let _ = this.events.send(BackendEvent::CallUpdated(updated));
                }
            }
        });

        Ok(call)
    }

    async fn answer(&self) -> Result<CallInfo, BackendError> {
        let mut slot = self.inner.call.lock().await;
        let Some(call) = slot.as_mut() else {
            return Err(Self::error_no_call());
        };
        match call.state {
            CallState::Ringing | CallState::Dialing => {
                call.state = CallState::Active;
                let updated = call.clone();
                drop(slot);
                self.emit(BackendEvent::CallUpdated(updated.clone()));
                Ok(updated)
            }
            CallState::Active => Err(BackendError::new(
                "already_active",
                "the call is already active",
            )),
            CallState::Ended => Err(Self::error_no_call()),
        }
    }

    async fn hangup(&self) -> Result<CallInfo, BackendError> {
        let mut slot = self.inner.call.lock().await;
        let Some(mut call) = slot.take() else {
            return Err(Self::error_no_call());
        };
        call.state = CallState::Ended;
        drop(slot);
        self.emit(BackendEvent::CallEnded(call.clone()));
        Ok(call)
    }

    async fn send_dtmf(&self, _digits: &str) -> Result<CallInfo, BackendError> {
        require_active(self.inner.call.lock().await.clone())
    }

    fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        self.inner.events.subscribe()
    }
}

/// Check that `number` only contains characters a phone can dial.
///
/// Accepts digits, `*`, `#` and one leading `+`. Backends that pass the number
/// to a shell or modem must call this first, so it can never be used to inject
/// commands.
pub fn check_dial_number(number: &str) -> Result<(), BackendError> {
    let digits = number.strip_prefix('+').unwrap_or(number);
    if digits.is_empty()
        || !digits
            .chars()
            .all(|c| c.is_ascii_digit() || c == '*' || c == '#')
    {
        return Err(BackendError::new(
            "invalid_number",
            format!("`{number}` is not a dialable number"),
        )
        .with_hint("use digits, `*`, `#` and an optional leading `+`, without spaces"));
    }
    Ok(())
}

/// Longest DTMF string accepted in one request.
pub const MAX_DTMF_DIGITS: usize = 64;

/// Check DTMF digits and return them upper-cased.
///
/// Accepts `0-9`, `*`, `#` and `A-D` (also lower case), up to
/// [`MAX_DTMF_DIGITS`].
pub fn check_dtmf(digits: &str) -> Result<String, BackendError> {
    let digits = digits.trim().to_ascii_uppercase();
    let valid = !digits.is_empty()
        && digits.len() <= MAX_DTMF_DIGITS
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '*' | '#' | 'A'..='D'));
    if !valid {
        return Err(BackendError::new(
            "invalid_dtmf",
            format!("`{digits}` is not a valid DTMF string"),
        )
        .with_hint("use 1 to 64 of `0-9`, `*`, `#`, `A-D`, for example `calli dtmf 1#`"));
    }
    Ok(digits)
}

/// Return the current call if it is active, or the matching error.
///
/// Shared by backends to validate `send_dtmf`.
pub fn require_active(call: Option<CallInfo>) -> Result<CallInfo, BackendError> {
    match call {
        Some(call) if call.state == CallState::Active => Ok(call),
        Some(call) => Err(BackendError::new(
            "not_active",
            format!("the call is {}, not active", call.state.label()),
        )
        .with_hint("DTMF can only be sent once the call is answered")),
        None => Err(BackendError::new("no_call", "there is no active call")
            .with_hint("place a call with `calli dial <number>`")),
    }
}

/// Remove common separators (spaces, `-`, `(`, `)`) and check the result
/// with [`check_dial_number`].
///
/// `calli dial 090-1234-5678` is accepted by the daemon, so backends that send
/// the number to the phone use this to get the plain dialable form.
pub fn dialable_number(number: &str) -> Result<String, BackendError> {
    let plain: String = number
        .trim()
        .chars()
        .filter(|c| !matches!(c, ' ' | '-' | '(' | ')'))
        .collect();
    check_dial_number(&plain)?;
    Ok(plain)
}

/// Current time as Unix milliseconds.
pub fn unix_millis() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Placeholder for future real backends.
pub struct UnimplementedBackend {
    name: &'static str,
}

impl UnimplementedBackend {
    /// Create a backend that reports itself as not implemented.
    pub fn new(name: &'static str) -> Self {
        Self { name }
    }
}

#[async_trait]
impl CallBackend for UnimplementedBackend {
    fn name(&self) -> &'static str {
        self.name
    }

    async fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError> {
        Err(BackendError::not_implemented("device discovery"))
    }

    async fn status(&self) -> Result<Option<CallInfo>, BackendError> {
        Err(BackendError::not_implemented("call status"))
    }

    async fn dial(&self, _number: &str) -> Result<CallInfo, BackendError> {
        Err(BackendError::not_implemented("dialing"))
    }

    async fn answer(&self) -> Result<CallInfo, BackendError> {
        Err(BackendError::not_implemented("answering"))
    }

    async fn hangup(&self) -> Result<CallInfo, BackendError> {
        Err(BackendError::not_implemented("hanging up"))
    }

    fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        let (_, rx) = broadcast::channel(1);
        rx
    }
}

#[cfg(test)]
mod tests {
    use super::{check_dial_number, check_dtmf, dialable_number};

    #[test]
    fn dtmf_validation() {
        assert_eq!(check_dtmf(" 12*#ab ").unwrap(), "12*#AB");
        for bad in ["", "1 2", "E", "1;ATH", &"1".repeat(65)] {
            assert!(check_dtmf(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn strips_separators() {
        assert_eq!(
            dialable_number("+81 90-1234-5678").unwrap(),
            "+819012345678"
        );
        assert_eq!(dialable_number("(03) 1234-5678").unwrap(), "0312345678");
        assert!(dialable_number("117;ATH").is_err());
    }

    #[test]
    fn dial_number_validation() {
        for ok in ["117", "+819012345678", "*67#", "#31#0312345678"] {
            assert!(check_dial_number(ok).is_ok(), "{ok}");
        }
        for bad in ["", "+", "090 1234", "117;reboot", "++1", "12a", "1$(id)"] {
            assert!(check_dial_number(bad).is_err(), "{bad}");
        }
    }
}
