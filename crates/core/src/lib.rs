//! Shared types for calli.
//!
//! This crate defines the control-plane protocol spoken between `phoned` and
//! its clients, the [`CallBackend`] abstraction that hides the phone hardware
//! (Android app, Bluetooth HFP, ...), and small Unix-socket helpers.
//!
//! The protocol is documented in `docs/protocol.md`.

pub mod backend;
pub mod protocol;
pub mod socket;
pub mod tracker;

pub use backend::{BackendError, BackendEvent, CallBackend, DeviceInfo, MockBackend};
pub use protocol::{
    CallInfo, CallState, Command, Direction, ErrorInfo, Event, Request, Response, ServerEvent,
    StatusInfo, PROTOCOL_VERSION,
};
pub use socket::default_socket_path;
pub use tracker::{CallTracker, ObservedCall};
