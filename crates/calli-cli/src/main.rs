// `calli`: the calli command-line client.
//
// Every command is a thin JSON request to `phoned` over the Unix socket.
//
// This file is also included by `src/bin/phone.rs`, the deprecated `phone`
// alias, so keep it free of inner doc comments (`//!`).

use std::io::{self, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use calli_audio::AudioConfig;
use calli_core::{
    default_socket_path, CallInfo, CallState, Command, Direction, Request, Response, ServerEvent,
};
use clap::{Parser, Subcommand};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::UnixStream;

const EXIT_ERROR: u8 = 1;
const EXIT_CONNECT: u8 = 3;

/// Failure with a process exit code.
struct CliError {
    message: String,
    exit_code: u8,
}

impl CliError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            exit_code: EXIT_ERROR,
        }
    }

    fn connect(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            exit_code: EXIT_CONNECT,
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
                  The socket can be overridden with --socket or CALLI_SOCKET."
)]
struct Cli {
    /// Unix socket of the daemon.
    #[arg(long, global = true, env = "CALLI_SOCKET")]
    socket: Option<PathBuf>,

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
    let socket = cli.socket.clone().unwrap_or_else(default_socket_path);

    match run(cli, socket).await {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{}", error.message);
            ExitCode::from(error.exit_code)
        }
    }
}

async fn run(cli: Cli, socket: PathBuf) -> Result<ExitCode, CliError> {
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
        phoned::serve(socket, backend)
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
            socket,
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
            authorize_dial(&socket, number, cli.json).await?;
        }
    }

    if matches!(cli.command, Cmd::Watch) {
        return watch(&socket, cli.json).await;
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

    let response = request(&socket, command).await?;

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
async fn authorize_dial(socket: &Path, number: &str, json: bool) -> Result<(), CliError> {
    // Reachability first: do not ask for confirmation if we cannot dial anyway.
    let response = request(socket, Command::Status).await?;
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

async fn watch(socket: &Path, json: bool) -> Result<ExitCode, CliError> {
    let mut stream = connect(socket).await?;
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
                return Err(CliError::new(format!(
                    "error[{}]: {}",
                    error.code, error.message
                )));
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

async fn request(socket: &Path, command: Command) -> Result<Response, CliError> {
    let mut stream = connect(socket).await?;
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

async fn connect(socket: &Path) -> Result<UnixStream, CliError> {
    UnixStream::connect(socket).await.map_err(|err| {
        CliError::connect(format!(
            "cannot reach phoned on {}\n  {err}\n  start the daemon with `calli serve` or `phoned`",
            socket.display()
        ))
    })
}

async fn read_line(
    lines: &mut tokio::io::Lines<BufReader<UnixStream>>,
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
