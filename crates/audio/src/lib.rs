//! Network call audio for calli.
//!
//! `calli audio` starts a small HTTP/WebSocket server on localhost. A browser
//! on another machine (for example Windows over an SSH tunnel) captures the
//! microphone and plays the remote side of a call as raw 16 kHz mono PCM.
//!
//! The audio itself is moved by `pw-cat`: PipeWire exposes the HFP SCO
//! transport as `bluez_input.*` / `bluez_output.*` nodes once
//! `phoned --backend hfp --audio` has activated it.

mod bridge;
mod client;
mod isolate;
mod nodes;
mod server;

pub use nodes::NodeSelection;
pub use server::{run, AudioConfig};

/// Audio sample rate used on the wire.
pub const SAMPLE_RATE: u32 = 16_000;

/// Duration of one PCM frame.
pub const FRAME_MS: u32 = 20;

/// Samples in one frame.
pub const SAMPLES_PER_FRAME: usize = (SAMPLE_RATE as usize * FRAME_MS as usize) / 1000;

/// Bytes in one frame (mono, signed 16-bit little-endian).
pub const BYTES_PER_FRAME: usize = SAMPLES_PER_FRAME * 2;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_is_twenty_milliseconds() {
        assert_eq!(SAMPLES_PER_FRAME, 320);
        assert_eq!(BYTES_PER_FRAME, 640);
    }
}
