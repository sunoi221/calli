//! Control-plane endpoint and stream helpers.
//!
//! The daemon and CLI must agree on how to reach the control socket:
//!
//! - Unix: `CALLI_SOCKET` wins when set, then
//!   `$XDG_RUNTIME_DIR/calli/phoned.sock`, then `/tmp/calli-<uid>/phoned.sock`.
//! - Windows: `tcp:127.0.0.1:9765` by default (or `CALLI_SOCKET`).
//!
//! An endpoint written as `tcp:HOST:PORT` is accepted on every platform, so a
//! Windows client can reach a Linux `phoned` through an SSH tunnel or VPN. The
//! protocol (NDJSON over the connection) does not change.
//!
//! On Unix the default stays a Unix domain socket. A TCP endpoint is only used
//! when it is requested explicitly, or on non-Unix platforms where Unix sockets
//! are unavailable.

use std::env;
use std::fmt;
use std::io;
use std::net::SocketAddr;
use std::path::Path;
#[cfg(unix)]
use std::path::PathBuf;
use std::time::Duration;

#[cfg(unix)]
use std::os::unix::net::UnixStream as StdUnixStream;

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::{TcpListener, TcpStream};
#[cfg(unix)]
use tokio::net::{UnixListener, UnixStream};

/// Environment variable that overrides the control endpoint.
pub const SOCKET_ENV: &str = "CALLI_SOCKET";

/// Loopback port used when a Windows host has no `CALLI_SOCKET` override.
pub const DEFAULT_TCP_PORT: u16 = 9765;

/// Where `phoned` listens and clients connect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Endpoint {
    /// Unix domain socket (Unix only).
    #[cfg(unix)]
    Unix(PathBuf),
    /// TCP socket, such as `tcp:127.0.0.1:9765`.
    Tcp(SocketAddr),
}

impl Endpoint {
    /// Parse an endpoint string.
    ///
    /// `tcp:HOST:PORT` selects TCP on every platform. Any other value is a
    /// Unix domain socket path; on Windows that is rejected with a hint.
    pub fn parse(value: &str) -> io::Result<Self> {
        if let Some(rest) = value.strip_prefix("tcp:") {
            let address = rest.parse::<SocketAddr>().map_err(|err| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    format!("invalid TCP endpoint `{value}`: {err} (expected tcp:HOST:PORT)"),
                )
            })?;
            return Ok(Endpoint::Tcp(address));
        }

        #[cfg(unix)]
        {
            if value.is_empty() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "the socket path is empty",
                ));
            }
            Ok(Endpoint::Unix(PathBuf::from(value)))
        }
        #[cfg(not(unix))]
        {
            Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!(
                    "`{value}` is not a TCP endpoint; on Windows use tcp:HOST:PORT \
                     (for example tcp:127.0.0.1:{DEFAULT_TCP_PORT})"
                ),
            ))
        }
    }

    /// The TCP address, if this is a TCP endpoint.
    pub fn tcp_addr(&self) -> Option<SocketAddr> {
        match self {
            #[cfg(unix)]
            Endpoint::Unix(_) => None,
            Endpoint::Tcp(address) => Some(*address),
        }
    }

    /// The Unix socket path, if this is a Unix endpoint.
    pub fn unix_path(&self) -> Option<&Path> {
        #[cfg(unix)]
        {
            match self {
                Endpoint::Unix(path) => Some(path),
                Endpoint::Tcp(_) => None,
            }
        }
        #[cfg(not(unix))]
        {
            let _ = self;
            None
        }
    }
}

impl fmt::Display for Endpoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            #[cfg(unix)]
            Endpoint::Unix(path) => write!(f, "{}", path.display()),
            Endpoint::Tcp(address) => write!(f, "tcp:{address}"),
        }
    }
}

/// Resolve the control endpoint from the environment or platform default.
pub fn default_endpoint() -> io::Result<Endpoint> {
    if let Some(value) = env::var_os(SOCKET_ENV) {
        if !value.is_empty() {
            return endpoint_from_os_str(&value);
        }
    }

    #[cfg(unix)]
    {
        if let Some(runtime) = env::var_os("XDG_RUNTIME_DIR") {
            if !runtime.is_empty() {
                return Ok(Endpoint::Unix(
                    PathBuf::from(runtime).join("calli").join("phoned.sock"),
                ));
            }
        }
        Ok(Endpoint::Unix(PathBuf::from(format!(
            "/tmp/calli-{}/phoned.sock",
            current_uid()
        ))))
    }
    #[cfg(not(unix))]
    {
        Ok(Endpoint::Tcp(SocketAddr::from((
            [127, 0, 0, 1],
            DEFAULT_TCP_PORT,
        ))))
    }
}

fn endpoint_from_os_str(value: &std::ffi::OsStr) -> io::Result<Endpoint> {
    #[cfg(unix)]
    {
        // Preserve non-UTF-8 Unix paths instead of lossily converting them.
        if value.to_str().is_none() {
            return Ok(Endpoint::Unix(PathBuf::from(value)));
        }
    }
    Endpoint::parse(&value.to_string_lossy())
}

/// Best-effort current user id on Linux, without pulling in libc.
#[cfg(unix)]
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

/// An async, bidirectional control connection.
pub trait Stream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Stream for T {}

/// Boxed control connection used by the server and clients.
pub type BoxStream = Box<dyn Stream>;

/// Connect to `endpoint`.
pub async fn connect(endpoint: &Endpoint) -> io::Result<BoxStream> {
    match endpoint {
        #[cfg(unix)]
        Endpoint::Unix(path) => Ok(Box::new(UnixStream::connect(path).await?)),
        Endpoint::Tcp(address) => Ok(Box::new(TcpStream::connect(address).await?)),
    }
}

/// A synchronous connection, used only for the "already running" probe.
pub trait BlockingStream: io::Read + io::Write {}
impl<T: io::Read + io::Write> BlockingStream for T {}

/// Connect to `endpoint` with a short timeout, for best-effort duplicate
/// detection before the daemon starts listening.
pub fn connect_blocking(
    endpoint: &Endpoint,
    timeout: Duration,
) -> io::Result<Box<dyn BlockingStream>> {
    match endpoint {
        #[cfg(unix)]
        Endpoint::Unix(path) => {
            let stream = StdUnixStream::connect(path)?;
            stream.set_read_timeout(Some(timeout))?;
            stream.set_write_timeout(Some(timeout))?;
            Ok(Box::new(stream))
        }
        Endpoint::Tcp(address) => {
            let stream = std::net::TcpStream::connect_timeout(address, timeout)?;
            stream.set_read_timeout(Some(timeout))?;
            stream.set_write_timeout(Some(timeout))?;
            Ok(Box::new(stream))
        }
    }
}

/// Listener for the control endpoint.
pub enum Listener {
    #[cfg(unix)]
    Unix(UnixListener),
    Tcp(TcpListener),
}

impl Listener {
    /// Bind to `endpoint`.
    pub async fn bind(endpoint: &Endpoint) -> io::Result<Self> {
        match endpoint {
            #[cfg(unix)]
            Endpoint::Unix(path) => Ok(Listener::Unix(UnixListener::bind(path)?)),
            Endpoint::Tcp(address) => Ok(Listener::Tcp(TcpListener::bind(address).await?)),
        }
    }

    /// Accept the next client.
    pub async fn accept(&self) -> io::Result<BoxStream> {
        match self {
            #[cfg(unix)]
            Listener::Unix(listener) => {
                let (stream, _) = listener.accept().await?;
                Ok(Box::new(stream))
            }
            Listener::Tcp(listener) => {
                let (stream, _) = listener.accept().await?;
                Ok(Box::new(stream))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_tcp_endpoints() {
        let endpoint = Endpoint::parse("tcp:127.0.0.1:9765").unwrap();
        assert_eq!(
            endpoint,
            Endpoint::Tcp(SocketAddr::from(([127, 0, 0, 1], 9765)))
        );
    }

    #[test]
    fn rejects_bad_tcp_endpoints() {
        assert!(Endpoint::parse("tcp:127.0.0.1").is_err());
        assert!(Endpoint::parse("tcp:nope").is_err());
    }

    #[cfg(unix)]
    #[test]
    fn parses_unix_paths() {
        assert_eq!(
            Endpoint::parse("/tmp/calli.sock").unwrap(),
            Endpoint::Unix(PathBuf::from("/tmp/calli.sock"))
        );
    }

    #[cfg(unix)]
    #[test]
    fn parses_uid() {
        // Smoke test: uid lookup should not panic.
        let _ = current_uid();
    }
}
