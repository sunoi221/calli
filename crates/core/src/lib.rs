//! Shared types for calli.
//!
//! This crate defines the control-plane protocol spoken between `phoned` and
//! its clients, the [`CallBackend`] abstraction that hides the phone hardware
//! (Android app, Bluetooth HFP, ...), and the control endpoint helpers (Unix
//! domain socket, or TCP on Windows).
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
pub use socket::{
    connect, connect_blocking, default_endpoint, BoxStream, Endpoint, Listener, DEFAULT_TCP_PORT,
    SOCKET_ENV,
};
pub use tracker::{CallTracker, ObservedCall};
