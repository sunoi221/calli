//! Shared call bookkeeping for polling backends.
//!
//! Backends such as `adb` and `modem` can only *observe* the phone's call
//! state (by polling). [`CallTracker`] turns those observations into stable
//! [`CallInfo`] snapshots (ids, start times, direction) and emits
//! [`BackendEvent`]s when something changes, so every backend reports calls the
//! same way.

use std::time::{Duration, Instant};

use tokio::sync::{broadcast, Mutex};

use crate::backend::{unix_millis, BackendEvent};
use crate::protocol::{CallInfo, CallState, Direction};

/// How long a `dial` stays "pending" while waiting for the phone to report it.
const PENDING_DIAL_TTL: Duration = Duration::from_secs(30);

/// What a backend saw on the phone during one poll.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObservedCall {
    /// Remote number, if the phone reported one.
    pub number: Option<String>,
    /// Direction, if the phone reported one.
    pub direction: Option<Direction>,
    /// Observed state. `Ended` is treated like "no call".
    pub state: CallState,
}

/// Tracks the single current call of a backend and emits events on change.
pub struct CallTracker {
    prefix: &'static str,
    state: Mutex<TrackerState>,
    events: broadcast::Sender<BackendEvent>,
}

struct TrackerState {
    call: Option<CallInfo>,
    next_id: u64,
    /// Number passed to the last `dial`, until the call shows up.
    pending_dial: Option<(String, Instant)>,
}

impl CallTracker {
    /// Create a tracker. Call ids look like `<prefix>-1`, `<prefix>-2`, ...
    pub fn new(prefix: &'static str) -> Self {
        let (events, _) = broadcast::channel(64);
        Self {
            prefix,
            state: Mutex::new(TrackerState {
                call: None,
                next_id: 1,
                pending_dial: None,
            }),
            events,
        }
    }

    /// Subscribe to call events.
    pub fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        self.events.subscribe()
    }

    /// The current call, if any.
    pub async fn current(&self) -> Option<CallInfo> {
        self.state.lock().await.call.clone()
    }

    /// Remember that we are about to dial `number`, so the next new call is
    /// reported as outgoing to that number even if the phone does not say so.
    pub async fn expect_outgoing(&self, number: &str) {
        self.state.lock().await.pending_dial = Some((number.to_string(), Instant::now()));
    }

    /// Forget a pending dial (for example when the dial command failed).
    pub async fn clear_pending(&self) {
        self.state.lock().await.pending_dial = None;
    }

    /// Apply one observation and return the resulting current call.
    ///
    /// `None` (or an observation in state `Ended`) means the phone has no call.
    pub async fn observe(&self, observed: Option<ObservedCall>) -> Option<CallInfo> {
        let mut state = self.state.lock().await;
        let observed = observed.filter(|call| call.state != CallState::Ended);

        let Some(observed) = observed else {
            if let Some(mut ended) = state.call.take() {
                ended.state = CallState::Ended;
                let _ = self.events.send(BackendEvent::CallEnded(ended));
            }
            return None;
        };

        if let Some(current) = state.call.as_mut() {
            let mut changed = false;
            if current.state != observed.state {
                current.state = observed.state;
                changed = true;
            }
            if let Some(number) = observed.number.filter(|n| !n.is_empty()) {
                if current.number.is_empty() {
                    current.number = number;
                    changed = true;
                }
            }
            let snapshot = current.clone();
            if changed {
                let _ = self
                    .events
                    .send(BackendEvent::CallUpdated(snapshot.clone()));
            }
            return Some(snapshot);
        }

        // A new call appeared.
        let pending = state
            .pending_dial
            .take()
            .filter(|(_, at)| at.elapsed() < PENDING_DIAL_TTL);
        let direction = observed.direction.unwrap_or(if pending.is_some() {
            Direction::Outgoing
        } else {
            Direction::Incoming
        });
        let number = observed
            .number
            .filter(|n| !n.is_empty())
            .or_else(|| {
                pending
                    .filter(|_| direction == Direction::Outgoing)
                    .map(|(number, _)| number)
            })
            .unwrap_or_default();
        let id = state.next_id;
        state.next_id += 1;
        let call = CallInfo {
            id: format!("{}-{id}", self.prefix),
            number,
            direction,
            state: observed.state,
            started_at: unix_millis(),
        };
        state.call = Some(call.clone());
        let _ = self.events.send(BackendEvent::CallUpdated(call.clone()));
        Some(call)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(state: CallState) -> Option<ObservedCall> {
        Some(ObservedCall {
            number: None,
            direction: None,
            state,
        })
    }

    #[tokio::test]
    async fn outgoing_call_lifecycle() {
        let tracker = CallTracker::new("t");
        let mut events = tracker.subscribe();
        tracker.expect_outgoing("117").await;

        let call = tracker.observe(seen(CallState::Dialing)).await.unwrap();
        assert_eq!(call.id, "t-1");
        assert_eq!(call.number, "117");
        assert_eq!(call.direction, Direction::Outgoing);

        // Same state again: no new event.
        tracker.observe(seen(CallState::Dialing)).await;
        tracker.observe(seen(CallState::Active)).await;
        assert!(tracker.observe(None).await.is_none());

        let states: Vec<_> = std::iter::from_fn(|| events.try_recv().ok())
            .map(|event| match event {
                BackendEvent::CallUpdated(call) => call.state,
                BackendEvent::CallEnded(call) => call.state,
            })
            .collect();
        assert_eq!(
            states,
            vec![CallState::Dialing, CallState::Active, CallState::Ended]
        );
    }

    #[tokio::test]
    async fn ringing_without_dial_is_incoming() {
        let tracker = CallTracker::new("t");
        let call = tracker
            .observe(Some(ObservedCall {
                number: Some("0312345678".into()),
                direction: None,
                state: CallState::Ringing,
            }))
            .await
            .unwrap();
        assert_eq!(call.direction, Direction::Incoming);
        assert_eq!(call.number, "0312345678");
    }
}
