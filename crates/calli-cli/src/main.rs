// `calli`: the calli command-line client.
//
// Every command is a thin JSON request to `phoned` over the control endpoint
// (a Unix socket, or TCP on Windows).
//
// This file is also included by `src/bin/phone.rs`, the deprecated `phone`
// alias, so keep it free of inner doc comments (`//!`).

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;

use calli_audio::AudioConfig;
use calli_core::{
    connect as connect_endpoint, default_endpoint, BoxStream, CallInfo, CallState, Command,
    Direction, Endpoint, Request, Response, ServerEvent,
};
use clap::{Parser, Subcommand};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

const EXIT_ERROR: u8 = 1;
const EXIT_CONNECT: u8 = 3;

/// Failure with a process exit code and an error code for `--json`.
///
/// Codes mirror the daemon's `ErrorInfo` so a script sees the same shape
/// whether the failure happened on the client or in `phoned`.
struct CliError {
    code: String,
    message: String,
    exit_code: u8,
}

impl CliError {
    /// Client-side failure (bad arguments, broken connection, unparsable reply).
    fn new(message: impl Into<String>) -> Self {
        Self::with_code("client_error", message)
    }

    fn with_code(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            exit_code: EXIT_ERROR,
        }
    }

    fn connect(message: impl Into<String>) -> Self {
        Self {
            code: "connect_failed".to_string(),
            message: message.into(),
            exit_code: EXIT_CONNECT,
        }
    }

    /// Print the failure: JSON on stdout for `--json`, text on stderr otherwise.
    fn report(&self, json: bool) {
        if json {
            let error = calli_core::ErrorInfo::new(self.code.clone(), self.message.clone());
            println!("{}", serde_json::json!({ "ok": false, "error": error }));
        } else {
            eprintln!("{}", self.message);
        }
    }
}

impl From<String> for CliError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for CliError {
    fn from(message: &str) -> Self {
        Self::new(message)
    }
}

#[derive(Debug, Parser)]
#[command(
    name = "calli",
    version,
    about = "Control real phone calls from the command line",
    after_help = "The daemon must be running: `calli serve` (or `phoned`).\n\
                  The endpoint can be overridden with --socket or CALLI_SOCKET.\n\
                  On Windows the default is tcp:127.0.0.1:9765."
)]
struct Cli {
    /// Control endpoint of the daemon: a Unix socket path, or tcp:HOST:PORT.
    #[arg(long, global = true, env = "CALLI_SOCKET")]
    socket: Option<String>,

    /// Print machine-readable JSON instead of text.
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Run the daemon in the foreground.
    Serve {
        /// Call backend to use: mock, hfp, adb or modem.
        #[arg(long, default_value = "mock")]
        backend: String,
        /// Activate HFP call audio on the PC (hfp backend, PipeWire only).
        #[arg(long)]
        audio: bool,
        /// Phone serial for the adb backend (see `adb devices`).
        #[arg(long)]
        adb_serial: Option<String>,
        /// AT port for the modem backend: /dev/ttyUSB2 or tcp:HOST:PORT.
        #[arg(long, env = "CALLI_MODEM")]
        modem_port: Option<String>,
        /// Serial speed for the modem backend.
        #[arg(long)]
        modem_baud: Option<u32>,
    },
    /// Show daemon and backend status.
    Status,
    /// List known devices / phones.
    Devices,
    /// List calls.
    Calls,
    /// Place a call. Asks for confirmation unless --yes is given.
    Dial {
        /// Number to dial.
        number: String,
        /// Skip the confirmation prompt.
        #[arg(long)]
        yes: bool,
    },
    /// Answer the ringing call.
    Answer,
    /// Hang up the current call.
    Hangup,
    /// Send DTMF tones (0-9 * # A-D) on the active call, e.g. `calli dtmf 1#`.
    Dtmf {
        /// Tones to send.
        digits: String,
    },
    /// Serve call audio to a browser over a local WebSocket.
    Audio {
        /// Address for the browser audio server.
        #[arg(long, default_value = "127.0.0.1:8765")]
        listen: String,
        /// PipeWire source node name or id (default: auto-detect HFP SCO input).
        #[arg(long)]
        capture_node: Option<String>,
        /// PipeWire sink node name or id (default: auto-detect HFP SCO output).
        #[arg(long)]
        playback_node: Option<String>,
        /// Keep the call audio on the PC's speakers and microphone as well.
        #[arg(long)]
        local_audio: bool,
        /// Access token for the browser (default: a new random token each start).
        #[arg(long, env = "CALLI_AUDIO_TOKEN", hide_env_values = true)]
        token: Option<String>,
    },
    /// Stream call events as they happen.
    Watch,
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    let json = cli.json;
    let endpoint = match resolve_endpoint(cli.socket.as_deref()) {
        Ok(endpoint) => endpoint,
        Err(error) => {
            error.report(json);
            return ExitCode::from(error.exit_code);
        }
    };

    match run(cli, endpoint).await {
        Ok(code) => code,
        Err(error) => {
            error.report(json);
            ExitCode::from(error.exit_code)
        }
    }
}

fn resolve_endpoint(value: Option<&str>) -> Result<Endpoint, CliError> {
    match value {
        Some(value) => Endpoint::parse(value).map_err(|err| {
            CliError::with_code(
                "invalid_endpoint",
                format!("invalid --socket endpoint `{value}`: {err}"),
            )
        }),
        None => default_endpoint().map_err(|err| {
            CliError::with_code(
                "invalid_endpoint",
                format!("cannot resolve the control endpoint: {err}"),
            )
        }),
    }
}

async fn run(cli: Cli, endpoint: Endpoint) -> Result<ExitCode, CliError> {
    if let Cmd::Serve {
        backend,
        audio,
        adb_serial,
        modem_port,
        modem_baud,
    } = cli.command
    {
        let backend = phoned::create_backend(&phoned::BackendOptions {
            name: backend.clone(),
            audio,
            adb_serial,
            modem_port,
            modem_baud,
        })
        .await
        .map_err(|err| {
            CliError::new(format!(
                "backend `{backend}` is unavailable: {err}{}",
                err.hint
                    .map(|hint| format!("\nhint: {hint}"))
                    .unwrap_or_default()
            ))
        })?;
        phoned::serve(endpoint, backend)
            .await
            .map_err(|err| CliError::new(format!("daemon failed: {err:#}")))?;
        return Ok(ExitCode::SUCCESS);
    }

    if let Cmd::Audio {
        listen,
        capture_node,
        playback_node,
        local_audio,
        token,
    } = cli.command
    {
        let listen = listen
            .parse::<std::net::SocketAddr>()
            .map_err(|err| CliError::new(format!("invalid --listen address `{listen}`: {err}")))?;
        calli_audio::run(AudioConfig {
            listen,
            endpoint,
            capture_node,
            playback_node,
            local_audio,
            token,
        })
        .await
        .map_err(|err| CliError::new(format!("audio server failed: {err:#}")))?;
        return Ok(ExitCode::SUCCESS);
    }

    if let Cmd::Dial { number, yes } = &cli.command {
        if !yes {
            authorize_dial(&endpoint, number, cli.json).await?;
        }
    }

    if matches!(cli.command, Cmd::Watch) {
        return watch(&endpoint, cli.json).await;
    }

    let command = match cli.command {
        Cmd::Status => Command::Status,
        Cmd::Devices => Command::Devices,
        Cmd::Calls => Command::Calls,
        Cmd::Dial { number, .. } => Command::Dial { number },
        Cmd::Answer => Command::Answer,
        Cmd::Hangup => Command::Hangup,
        Cmd::Dtmf { digits } => Command::Dtmf { digits },
        Cmd::Watch | Cmd::Serve { .. } | Cmd::Audio { .. } => unreachable!("handled above"),
    };

    let response = request(&endpoint, command).await?;

    if !response.ok {
        let error = response
            .error
            .unwrap_or_else(|| calli_core::ErrorInfo::new("unknown", "no error details"));
        if cli.json {
            println!("{}", serde_json::json!({ "ok": false, "error": error }));
        } else {
            eprintln!("error[{}]: {}", error.code, error.message);
            if let Some(hint) = error.hint {
                eprintln!("hint: {hint}");
            }
        }
        return Ok(ExitCode::from(EXIT_ERROR));
    }

    let data = response.data.unwrap_or(serde_json::Value::Null);
    if cli.json {
        println!("{data}");
    } else {
        print_human(&data);
    }
    Ok(ExitCode::SUCCESS)
}

/// Explain the (potentially billable) action and ask for confirmation.
async fn authorize_dial(endpoint: &Endpoint, number: &str, json: bool) -> Result<(), CliError> {
    // Reachability first: do not ask for confirmation if we cannot dial anyway.
    let response = request(endpoint, Command::Status).await?;
    let backend = response
        .data
        .and_then(|data| {
            data.get("backend")
                .and_then(|b| b.as_str())
                .map(str::to_string)
        })
        .unwrap_or_else(|| "unknown".to_string());

    if json || !io::stdin().is_terminal() {
        return Err(CliError::new(format!(
            "refusing to dial {number} without confirmation; re-run with --yes"
        )));
    }

    eprint!("Dial {number} through the `{backend}` backend? This may place a real call. [y/N] ");
    io::stderr().flush().ok();
    let mut answer = String::new();
    io::stdin()
        .read_line(&mut answer)
        .map_err(|err| CliError::new(format!("failed to read confirmation: {err}")))?;
    if matches!(answer.trim().to_ascii_lowercase().as_str(), "y" | "yes") {
        Ok(())
    } else {
        eprintln!("aborted");
        Err(CliError::new("call was not placed"))
    }
}

async fn watch(endpoint: &Endpoint, json: bool) -> Result<ExitCode, CliError> {
    let mut stream = connect(endpoint).await?;
    let request = Request {
        id: 1,
        command: Command::Watch,
    };
    let line = serde_json::to_string(&request).map_err(|err| CliError::new(err.to_string()))?;
    stream
        .write_all(format!("{line}\n").as_bytes())
        .await
        .map_err(|err| CliError::new(format!("failed to send request: {err}")))?;
    stream.flush().await.ok();

    let mut lines = BufReader::new(stream).lines();
    let ack = read_line(&mut lines).await?;
    match ack {
        Some(line) => {
            let response: Response = serde_json::from_str(&line)
                .map_err(|err| CliError::new(format!("invalid response from daemon: {err}")))?;
            if !response.ok {
                let error = response
                    .error
                    .unwrap_or_else(|| calli_core::ErrorInfo::new("unknown", "no error details"));
                let message = format!("error[{}]: {}", error.code, error.message);
                return Err(CliError::with_code(error.code, message));
            }
        }
        None => return Err(CliError::new("daemon closed the connection")),
    }

    if !json {
        eprintln!("watching for call events (Ctrl-C to stop)");
    }

    loop {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => break,
            line = lines.next_line() => {
                match line {
                    Ok(Some(line)) if !line.trim().is_empty() => {
                        if json {
                            println!("{line}");
                        } else {
                            match serde_json::from_str::<ServerEvent>(&line) {
                                Ok(event) => print_event(&event),
                                Err(_) => println!("{line}"),
                            }
                        }
                    }
                    Ok(Some(_)) => continue,
                    Ok(None) => {
                        eprintln!("daemon closed the connection");
                        break;
                    }
                    Err(err) => return Err(CliError::new(format!("failed to read event: {err}"))),
                }
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

async fn request(endpoint: &Endpoint, command: Command) -> Result<Response, CliError> {
    let mut stream = connect(endpoint).await?;
    let request = Request { id: 1, command };
    let line = serde_json::to_string(&request).map_err(|err| CliError::new(err.to_string()))?;
    stream
        .write_all(format!("{line}\n").as_bytes())
        .await
        .map_err(|err| CliError::new(format!("failed to send request: {err}")))?;
    stream.flush().await.ok();

    let mut lines = BufReader::new(stream).lines();
    let line = read_line(&mut lines).await?;
    let line = line.ok_or_else(|| CliError::new("daemon closed the connection"))?;
    serde_json::from_str(&line)
        .map_err(|err| CliError::new(format!("invalid response from daemon: {err}")))
}

async fn connect(endpoint: &Endpoint) -> Result<BoxStream, CliError> {
    connect_endpoint(endpoint).await.map_err(|err| {
        CliError::connect(format!(
            "cannot reach phoned on {endpoint}\n  {err}\n  start the daemon with `calli serve` or `phoned`"
        ))
    })
}

async fn read_line(
    lines: &mut tokio::io::Lines<BufReader<BoxStream>>,
) -> Result<Option<String>, CliError> {
    lines
        .next_line()
        .await
        .map_err(|err| CliError::new(format!("failed to read from daemon: {err}")))
}

fn print_human(data: &serde_json::Value) {
    if let Some(devices) = data.get("devices").and_then(|v| v.as_array()) {
        if devices.is_empty() {
            println!("no devices");
            return;
        }
        println!("{:<12} {:<8} {:<10} NAME", "ID", "BACKEND", "STATE");
        for device in devices {
            let field = |key: &str| device.get(key).and_then(|v| v.as_str()).unwrap_or("-");
            println!(
                "{:<12} {:<8} {:<10} {}",
                shorten_id(field("id")),
                field("backend"),
                field("state"),
                field("name")
            );
        }
        return;
    }

    if let Some(digits) = data.get("digits").and_then(|v| v.as_str()) {
        let call = data
            .get("call")
            .and_then(|c| c.get("id"))
            .and_then(|v| v.as_str());
        println!("sent DTMF {digits} on {}", call.unwrap_or("the call"));
        return;
    }

    if let Some(calls) = data.get("calls").and_then(|v| v.as_array()) {
        if calls.is_empty() {
            println!("no active call");
            return;
        }
        for call in calls {
            if let Ok(call) = serde_json::from_value::<CallInfo>(call.clone()) {
                println!("{}", format_call(&call));
            }
        }
        return;
    }

    if let Some(call) = data.get("call") {
        if let Ok(call) = serde_json::from_value::<CallInfo>(call.clone()) {
            println!("{}", format_call(&call));
            return;
        }
    }

    if data.get("daemon_version").is_some() {
        let field = |key: &str| data.get(key).and_then(|v| v.as_str()).unwrap_or("-");
        println!(
            "phoned {} (protocol {})",
            field("daemon_version"),
            data.get("protocol_version")
                .and_then(|v| v.as_u64())
                .unwrap_or(0)
        );
        println!("backend: {}", field("backend"));
        match data.get("call") {
            Some(call) if !call.is_null() => {
                if let Ok(call) = serde_json::from_value::<CallInfo>(call.clone()) {
                    println!("call: {}", format_call(&call));
                }
            }
            _ => println!("call: none"),
        }
        return;
    }

    println!("{data}");
}

fn print_event(event: &ServerEvent) {
    let call = match &event.event {
        calli_core::Event::CallUpdated(call) => call,
        calli_core::Event::CallEnded(call) => call,
    };
    println!("{:<14} {}", call.state.label(), format_call(call));
}

fn format_call(call: &CallInfo) -> String {
    let direction = match call.direction {
        Direction::Incoming => "incoming",
        Direction::Outgoing => "outgoing",
    };
    let state = if call.state == CallState::Ended {
        "ended"
    } else {
        call.state.label()
    };
    format!(
        "{} {} {} ({direction})",
        shorten_id(&call.id),
        state,
        call.number
    )
}

/// Trim the PipeWire object path prefix in human-readable output.
fn shorten_id(id: &str) -> &str {
    id.strip_prefix("/org/pipewire/Telephony/").unwrap_or(id)
}
