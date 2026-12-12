//! Cellular modem call backend (3GPP AT commands).
//!
//! Talks to a USB/serial LTE module (Quectel, SIMCom, Huawei, ...) or any
//! device that speaks the standard voice-call AT commands from 3GPP TS 27.007:
//!
//! | action | command |
//! |---|---|
//! | dial | `ATD<number>;` |
//! | answer | `ATA` |
//! | hang up | `AT+CHUP` (falls back to `ATH`) |
//! | DTMF | `AT+VTS=<tone>` (one per tone) |
//! | state | `AT+CLCC` (polled) |
//! | device | `ATI` |
//!
//! The port is either a serial device (`/dev/ttyUSB2`) or `tcp:HOST:PORT`
//! (for example a modem exposed with `ser2net`, or `scripts/fake-modem.py`).
//!
//! Only call *control* is handled. Voice on modems travels over a separate
//! USB audio / PCM interface that differs per vendor; it is not wired yet.
//!
//! **Status: experimental.** Tested only against an in-process fake modem and
//! `scripts/fake-modem.py`, not real hardware. See `docs/backend-modem.md`.

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use calli_core::backend::{dialable_number, require_active};
use calli_core::{
    BackendError, BackendEvent, CallBackend, CallInfo, CallState, CallTracker, DeviceInfo,
    Direction, ObservedCall,
};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::{broadcast, mpsc, oneshot, Mutex};
use tokio::time::Instant;

/// How often `AT+CLCC` is polled.
const POLL_INTERVAL: Duration = Duration::from_millis(500);
/// Limit for one AT command.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(10);
/// How long `dial` waits for the call to appear in `AT+CLCC`.
const DIAL_TIMEOUT: Duration = Duration::from_secs(8);
/// How long `answer` / `hangup` wait for the state change.
const STATE_TIMEOUT: Duration = Duration::from_secs(4);
/// Default serial speed.
pub const DEFAULT_BAUD: u32 = 115_200;

/// A request to the I/O task: an AT command and where to send its result.
struct AtRequest {
    command: String,
    reply: oneshot::Sender<Result<Vec<String>, BackendError>>,
}

/// Cellular modem controlled with AT commands.
pub struct ModemBackend {
    port: String,
    commands: mpsc::Sender<AtRequest>,
    tracker: CallTracker,
    /// Serializes polls so concurrent commands cannot emit duplicate events.
    refresh_lock: Mutex<()>,
}

impl ModemBackend {
    /// Open `port` (`/dev/ttyUSB2` or `tcp:HOST:PORT`) and start polling.
    pub async fn open(port: &str, baud: u32) -> Result<Arc<Self>, BackendError> {
        if let Some(address) = port.strip_prefix("tcp:") {
            let stream = tokio::net::TcpStream::connect(address)
                .await
                .map_err(|error| {
                    BackendError::new(
                        "modem_unavailable",
                        format!("cannot connect to modem at {address}: {error}"),
                    )
                    .with_hint("check that the modem server (ser2net, fake-modem.py) is running")
                })?;
            return Self::from_stream(stream, port).await;
        }

        #[cfg(not(unix))]
        {
            let _ = baud;
            Err(BackendError::new(
                "modem_unavailable",
                format!("serial modem ports are not supported on this platform: {port}"),
            )
            .with_hint(
                "on Windows, expose the modem over TCP (for example with ser2net) \
                 and use --modem-port tcp:HOST:PORT",
            ))
        }

        #[cfg(unix)]
        {
            configure_serial(port, baud).await?;
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(port)
                .and_then(|file| Ok((file.try_clone()?, file)))
                .map_err(|error| {
                    BackendError::new("modem_unavailable", format!("cannot open {port}: {error}"))
                        .with_hint(
                            "pass the modem's AT port with --modem-port; you may need to join \
                             the `dialout` group",
                        )
                })?;
            let (reader, writer) = file;

            // Reading a tty blocks, so it gets its own thread; writes stay async.
            let (line_tx, line_rx) = mpsc::channel(64);
            std::thread::spawn(move || {
                use std::io::BufRead;
                for line in std::io::BufReader::new(reader).lines() {
                    let Ok(line) = line else { break };
                    if line_tx.blocking_send(line).is_err() {
                        break;
                    }
                }
            });
            Self::start(line_rx, tokio::fs::File::from_std(writer), port).await
        }
    }

    /// Use an already-open byte stream that speaks AT commands.
    pub async fn from_stream<S>(stream: S, label: &str) -> Result<Arc<Self>, BackendError>
    where
        S: AsyncRead + AsyncWrite + Send + 'static,
    {
        let (reader, writer) = tokio::io::split(stream);
        let (line_tx, line_rx) = mpsc::channel(64);
        tokio::spawn(async move {
            let mut lines = BufReader::new(reader).lines();
            while let Ok(Some(line)) = lines.next_line().await {
                if line_tx.send(line).await.is_err() {
                    break;
                }
            }
        });
        Self::start(line_rx, writer, label).await
    }

    async fn start<W>(
        lines: mpsc::Receiver<String>,
        writer: W,
        label: &str,
    ) -> Result<Arc<Self>, BackendError>
    where
        W: AsyncWrite + Unpin + Send + 'static,
    {
        let (commands, requests) = mpsc::channel(16);
        tokio::spawn(io_task(lines, writer, requests));

        let backend = Arc::new(Self {
            port: label.to_string(),
            commands,
            tracker: CallTracker::new("modem"),
            refresh_lock: Mutex::new(()),
        });

        // Turn off echo; it is required for the rest to work.
        backend.at("ATE0").await.map_err(|error| {
            BackendError::new(
                "modem_unavailable",
                format!("{label} does not answer AT commands: {error}"),
            )
            .with_hint("make sure this is the modem's AT port (often the 3rd ttyUSB)")
        })?;
        // Optional niceties: caller id and verbose errors.
        let _ = backend.at("AT+CLIP=1").await;
        let _ = backend.at("AT+CMEE=2").await;

        backend.refresh().await?;
        backend.spawn_poller();
        Ok(backend)
    }

    fn spawn_poller(self: &Arc<Self>) {
        let weak = Arc::downgrade(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(POLL_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut reported_error = false;
            loop {
                ticker.tick().await;
                let Some(backend) = weak.upgrade() else { break };
                match backend.refresh().await {
                    Ok(_) => reported_error = false,
                    Err(error) => {
                        if !reported_error {
                            eprintln!("modem: polling failed: {error}");
                            reported_error = true;
                        }
                    }
                }
            }
        });
    }

    /// Send one AT command and return its information lines.
    async fn at(&self, command: &str) -> Result<Vec<String>, BackendError> {
        let (reply, response) = oneshot::channel();
        self.commands
            .send(AtRequest {
                command: command.to_string(),
                reply,
            })
            .await
            .map_err(|_| closed_error())?;
        response.await.map_err(|_| closed_error())?
    }

    async fn refresh(&self) -> Result<Option<CallInfo>, BackendError> {
        let _guard = self.refresh_lock.lock().await;
        let lines = self.at("AT+CLCC").await?;
        Ok(self.tracker.observe(parse_clcc(&lines)).await)
    }

    async fn wait_for(
        &self,
        timeout: Duration,
        done: impl Fn(&Option<CallInfo>) -> bool,
    ) -> Option<Option<CallInfo>> {
        let deadline = Instant::now() + timeout;
        loop {
            let current = match self.refresh().await {
                Ok(call) => call,
                Err(error) => {
                    eprintln!("modem: refresh failed: {error}");
                    self.tracker.current().await
                }
            };
            if done(&current) {
                return Some(current);
            }
            if Instant::now() >= deadline {
                return None;
            }
            tokio::time::sleep(Duration::from_millis(200)).await;
        }
    }
}

#[async_trait]
impl CallBackend for ModemBackend {
    fn name(&self) -> &'static str {
        "modem"
    }

    async fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError> {
        let info = self.at("ATI").await.unwrap_or_default();
        let name = info
            .iter()
            .map(|line| line.trim())
            .filter(|line| !line.is_empty())
            .take(2)
            .collect::<Vec<_>>()
            .join(" ");
        Ok(vec![DeviceInfo {
            id: self.port.clone(),
            name: if name.is_empty() {
                "AT modem".to_string()
            } else {
                name
            },
            backend: self.name().to_string(),
            state: "connected".to_string(),
        }])
    }

    async fn status(&self) -> Result<Option<CallInfo>, BackendError> {
        self.refresh().await
    }

    async fn dial(&self, number: &str) -> Result<CallInfo, BackendError> {
        let number = dialable_number(number)?;
        let number = number.as_str();
        if self.refresh().await?.is_some() {
            return Err(
                BackendError::new("busy", "another call is already in progress")
                    .with_hint("hang up the current call first: `calli hangup`"),
            );
        }

        self.tracker.expect_outgoing(number).await;
        // The trailing `;` makes it a voice call instead of a data call.
        if let Err(error) = self.at(&format!("ATD{number};")).await {
            self.tracker.clear_pending().await;
            return Err(error);
        }
        match self.wait_for(DIAL_TIMEOUT, |call| call.is_some()).await {
            Some(Some(call)) => Ok(call),
            _ => {
                self.tracker.clear_pending().await;
                Err(BackendError::new(
                    "dial_timeout",
                    "the modem accepted ATD but no call appeared in AT+CLCC",
                )
                .with_hint("check the SIM and network registration (`AT+CREG?`)"))
            }
        }
    }

    async fn answer(&self) -> Result<CallInfo, BackendError> {
        match self.refresh().await? {
            Some(call) if call.state == CallState::Ringing => {}
            Some(_) => {
                return Err(BackendError::new(
                    "no_ringing_call",
                    "the current call is not ringing",
                ))
            }
            None => {
                return Err(BackendError::new("no_call", "there is no ringing call")
                    .with_hint("wait for `calli watch` to show a ringing call"))
            }
        }
        self.at("ATA").await?;
        match self
            .wait_for(STATE_TIMEOUT, |call| {
                call.as_ref().is_some_and(|c| c.state == CallState::Active)
            })
            .await
        {
            Some(Some(call)) => Ok(call),
            _ => Err(BackendError::new(
                "answer_failed",
                "the call did not become active after ATA",
            )),
        }
    }

    async fn hangup(&self) -> Result<CallInfo, BackendError> {
        let Some(call) = self.refresh().await? else {
            return Err(BackendError::new("no_call", "there is no active call")
                .with_hint("place a call with `calli dial <number>`"));
        };
        if self.at("AT+CHUP").await.is_err() {
            self.at("ATH").await?;
        }
        match self.wait_for(STATE_TIMEOUT, |call| call.is_none()).await {
            Some(_) => Ok(CallInfo {
                state: CallState::Ended,
                ..call
            }),
            None => Err(BackendError::new(
                "hangup_failed",
                "the call is still listed in AT+CLCC after hanging up",
            )),
        }
    }

    async fn send_dtmf(&self, digits: &str) -> Result<CallInfo, BackendError> {
        let call = require_active(self.refresh().await?)?;
        // One tone per command is the most widely supported form of AT+VTS.
        for digit in digits.chars() {
            self.at(&format!("AT+VTS={digit}")).await?;
        }
        Ok(call)
    }

    fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        self.tracker.subscribe()
    }
}

fn closed_error() -> BackendError {
    BackendError::new("modem_closed", "the connection to the modem was closed")
        .with_hint("check the cable / modem server and restart `calli serve`")
}

/// Set the serial line to raw mode at `baud` with `stty` (no extra crates).
#[cfg(unix)]
async fn configure_serial(port: &str, baud: u32) -> Result<(), BackendError> {
    let status = tokio::process::Command::new("stty")
        .args(["-F", port, &baud.to_string(), "raw", "-echo", "-hupcl"])
        .status()
        .await;
    match status {
        Ok(status) if status.success() => Ok(()),
        Ok(_) | Err(_) => Err(BackendError::new(
            "modem_unavailable",
            format!("cannot configure serial port {port}"),
        )
        .with_hint("check the path and permissions (`dialout` group) of the modem port")),
    }
}

/// Final result codes that end an AT command.
fn final_result(line: &str) -> Option<Result<(), String>> {
    match line {
        "OK" => Some(Ok(())),
        "ERROR" | "NO CARRIER" | "BUSY" | "NO ANSWER" | "NO DIALTONE" => {
            Some(Err(line.to_string()))
        }
        _ if line.starts_with("+CME ERROR") || line.starts_with("+CMS ERROR") => {
            Some(Err(line.to_string()))
        }
        _ => None,
    }
}

/// Own the modem connection: write one command at a time and collect its reply.
///
/// Lines that arrive while no command is pending (`RING`, `+CLIP`, an
/// unsolicited `NO CARRIER`, ...) are dropped before the next command; the
/// `AT+CLCC` poll picks up the state change instead.
async fn io_task<W>(
    mut lines: mpsc::Receiver<String>,
    mut writer: W,
    mut requests: mpsc::Receiver<AtRequest>,
) where
    W: AsyncWrite + Unpin + Send + 'static,
{
    while let Some(request) = requests.recv().await {
        while lines.try_recv().is_ok() {}

        let sent = async {
            writer.write_all(request.command.as_bytes()).await?;
            writer.write_all(b"\r").await?;
            writer.flush().await
        };
        if sent.await.is_err() {
            let _ = request.reply.send(Err(closed_error()));
            return;
        }

        let deadline = Instant::now() + COMMAND_TIMEOUT;
        let mut info = Vec::new();
        let result = loop {
            let line = match tokio::time::timeout_at(deadline, lines.recv()).await {
                Err(_) => {
                    break Err(BackendError::new(
                        "modem_timeout",
                        format!("no reply to `{}`", request.command),
                    ))
                }
                Ok(None) => {
                    let _ = request.reply.send(Err(closed_error()));
                    return;
                }
                Ok(Some(line)) => line,
            };
            let line = line.trim();
            if line.is_empty() || line == request.command {
                continue; // blank separator or command echo
            }
            match final_result(line) {
                Some(Ok(())) => break Ok(std::mem::take(&mut info)),
                Some(Err(code)) => {
                    break Err(BackendError::new(
                        "modem_error",
                        format!("`{}` failed: {code}", request.command),
                    ))
                }
                None if is_unsolicited(line) => continue,
                None => info.push(line.to_string()),
            }
        };
        let _ = request.reply.send(result);
    }
}

/// Unsolicited result codes that may interleave with a command's reply.
fn is_unsolicited(line: &str) -> bool {
    line == "RING" || line.starts_with("+CLIP:") || line.starts_with("+CRING:")
}

/// Turn `AT+CLCC` lines into the current voice call, if any.
///
/// Format: `+CLCC: <idx>,<dir>,<stat>,<mode>,<mpty>[,"<number>",<type>]`.
fn parse_clcc(lines: &[String]) -> Option<ObservedCall> {
    let calls: Vec<ObservedCall> = lines
        .iter()
        .filter_map(|line| line.strip_prefix("+CLCC:"))
        .filter_map(|fields| {
            let fields: Vec<&str> = fields.split(',').map(str::trim).collect();
            let dir: u32 = fields.get(1)?.parse().ok()?;
            let stat: u32 = fields.get(2)?.parse().ok()?;
            let mode: u32 = fields.get(3)?.parse().ok()?;
            if mode != 0 {
                return None; // data / fax
            }
            let state = match stat {
                0 | 1 => CallState::Active, // active, held
                2 => CallState::Dialing,
                3..=5 => CallState::Ringing, // alerting, incoming, waiting
                _ => return None,
            };
            Some(ObservedCall {
                number: fields
                    .get(5)
                    .map(|number| number.trim_matches('"').to_string())
                    .filter(|number| !number.is_empty()),
                direction: Some(if dir == 0 {
                    Direction::Outgoing
                } else {
                    Direction::Incoming
                }),
                state,
            })
        })
        .collect();
    // Only one call is tracked; prefer one that is not merely waiting.
    calls
        .iter()
        .find(|call| call.state != CallState::Ringing || calls.len() == 1)
        .or(calls.first())
        .cloned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncReadExt;

    fn lines(text: &[&str]) -> Vec<String> {
        text.iter().map(|line| line.to_string()).collect()
    }

    #[test]
    fn parses_clcc() {
        assert_eq!(parse_clcc(&[]), None);

        let call = parse_clcc(&lines(&["+CLCC: 1,0,2,0,0,\"+819012345678\",145"])).unwrap();
        assert_eq!(call.state, CallState::Dialing);
        assert_eq!(call.direction, Some(Direction::Outgoing));
        assert_eq!(call.number.as_deref(), Some("+819012345678"));

        let call = parse_clcc(&lines(&["+CLCC: 1,1,4,0,0,\"0312345678\",129"])).unwrap();
        assert_eq!(call.state, CallState::Ringing);
        assert_eq!(call.direction, Some(Direction::Incoming));

        // Data calls are ignored.
        assert_eq!(parse_clcc(&lines(&["+CLCC: 1,0,0,1,0"])), None);

        // Active call plus a waiting call: report the active one.
        let call = parse_clcc(&lines(&[
            "+CLCC: 2,1,5,0,0,\"111\",129",
            "+CLCC: 1,0,0,0,0,\"222\",129",
        ]))
        .unwrap();
        assert_eq!(call.number.as_deref(), Some("222"));
    }

    /// A tiny modem: understands the commands the backend sends.
    async fn fake_modem(stream: tokio::io::DuplexStream) {
        let (mut reader, mut writer) = tokio::io::split(stream);
        // stat per 3GPP; None = no call.
        let mut call: Option<(u32, u32, String)> = None;
        let mut buffer = Vec::new();
        let mut byte = [0u8; 1];
        while reader.read_exact(&mut byte).await.is_ok() {
            if byte[0] != b'\r' {
                buffer.push(byte[0]);
                continue;
            }
            let command = String::from_utf8_lossy(&buffer).to_string();
            buffer.clear();
            let reply = if command == "AT+CLCC" {
                let mut out = String::new();
                if let Some((dir, stat, number)) = &call {
                    out.push_str(&format!(
                        "\r\n+CLCC: 1,{dir},{stat},0,0,\"{number}\",129\r\n"
                    ));
                }
                // Promote a dialing call to active on the next poll.
                if let Some((0, stat, _)) = call.as_mut() {
                    *stat = 0;
                }
                out + "\r\nOK\r\n"
            } else if let Some(number) = command
                .strip_prefix("ATD")
                .and_then(|n| n.strip_suffix(';'))
            {
                call = Some((0, 2, number.to_string()));
                "\r\nOK\r\n".to_string()
            } else if command == "AT+CHUP" {
                call = None;
                "\r\nOK\r\n".to_string()
            } else if command == "ATA" {
                if let Some((_, stat, _)) = call.as_mut() {
                    *stat = 0;
                }
                "\r\nOK\r\n".to_string()
            } else if command == "ATI" {
                "\r\nFake\r\nModem 1.0\r\n\r\nOK\r\n".to_string()
            } else if command == "RING!" {
                // Test hook: not a real AT command.
                call = Some((1, 4, "0312345678".to_string()));
                "\r\nRING\r\n\r\n+CLIP: \"0312345678\",129\r\n\r\nOK\r\n".to_string()
            } else {
                "\r\nOK\r\n".to_string()
            };
            if writer.write_all(reply.as_bytes()).await.is_err() {
                break;
            }
        }
    }

    #[tokio::test]
    async fn dial_and_hangup_against_fake_modem() {
        let (client, server) = tokio::io::duplex(4096);
        tokio::spawn(fake_modem(server));
        let backend = ModemBackend::from_stream(client, "fake").await.unwrap();
        let mut events = backend.subscribe();

        assert!(backend.status().await.unwrap().is_none());
        let devices = backend.devices().await.unwrap();
        assert_eq!(devices[0].name, "Fake Modem 1.0");

        assert_eq!(
            backend.dial("117;ATH").await.unwrap_err().code,
            "invalid_number"
        );

        let call = backend.dial("+81312345678").await.unwrap();
        assert_eq!(call.number, "+81312345678");
        assert_eq!(call.direction, Direction::Outgoing);

        let active = backend.status().await.unwrap().unwrap();
        assert_eq!(active.state, CallState::Active);
        assert_eq!(active.id, call.id);

        assert_eq!(backend.dial("117").await.unwrap_err().code, "busy");
        assert_eq!(backend.send_dtmf("1#").await.unwrap().id, call.id);

        let ended = backend.hangup().await.unwrap();
        assert_eq!(ended.state, CallState::Ended);
        assert!(backend.status().await.unwrap().is_none());

        let mut saw_ended = false;
        while let Ok(event) = events.try_recv() {
            saw_ended |= matches!(event, BackendEvent::CallEnded(_));
        }
        assert!(saw_ended);
    }

    #[tokio::test]
    async fn answers_incoming_call_from_fake_modem() {
        let (client, server) = tokio::io::duplex(4096);
        tokio::spawn(fake_modem(server));
        let backend = ModemBackend::from_stream(client, "fake").await.unwrap();

        assert_eq!(backend.answer().await.unwrap_err().code, "no_call");
        backend.at("RING!").await.unwrap();
        let ringing = backend.status().await.unwrap().unwrap();
        assert_eq!(ringing.state, CallState::Ringing);
        assert_eq!(ringing.direction, Direction::Incoming);

        let call = backend.answer().await.unwrap();
        assert_eq!(call.state, CallState::Active);
        assert_eq!(call.number, "0312345678");
    }
}
