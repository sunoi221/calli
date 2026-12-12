//! Unix socket path helpers.
//!
//! The daemon and CLI must agree on where the control socket lives:
//! - `CALLI_SOCKET` wins when set.
//! - otherwise `$XDG_RUNTIME_DIR/calli/phoned.sock`
//! - otherwise `/tmp/calli-<uid>/phoned.sock`

use std::env;
use std::path::PathBuf;

/// Environment variable that overrides the socket path.
pub const SOCKET_ENV: &str = "CALLI_SOCKET";

/// Resolve the control socket path.
pub fn default_socket_path() -> PathBuf {
    if let Some(path) = env::var_os(SOCKET_ENV) {
        if !path.is_empty() {
            return PathBuf::from(path);
        }
    }
    if let Some(runtime) = env::var_os("XDG_RUNTIME_DIR") {
        if !runtime.is_empty() {
            return PathBuf::from(runtime).join("calli").join("phoned.sock");
        }
    }
    PathBuf::from(format!("/tmp/calli-{}/phoned.sock", current_uid()))
}

/// Best-effort current user id on Linux, without pulling in libc.
fn current_uid() -> u32 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status.lines().find_map(|line| {
                line.strip_prefix("Uid:")
                    .and_then(|rest| rest.split_whitespace().next())
                    .and_then(|uid| uid.parse().ok())
            })
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uid() {
        // Smoke test: uid lookup should not panic.
        let _ = current_uid();
    }
}
