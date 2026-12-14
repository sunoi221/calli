//! `phoned` binary entry point.

use anyhow::Result;
use calli_core::{default_endpoint, Endpoint};
use clap::Parser;
use phoned::BackendOptions;

#[derive(Debug, Parser)]
#[command(
    name = "phoned",
    version,
    about = "calli call hub daemon (real phone calls over a local API)"
)]
struct Args {
    /// Control endpoint to listen on: a Unix socket path, or tcp:HOST:PORT.
    #[arg(long, env = "CALLI_SOCKET")]
    socket: Option<String>,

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
}

#[tokio::main]
async fn main() -> Result<()> {
    let args = Args::parse();

    let backend = phoned::create_backend(&BackendOptions {
        name: args.backend,
        audio: args.audio,
        adb_serial: args.adb_serial,
        modem_port: args.modem_port,
        modem_baud: args.modem_baud,
    })
    .await
    .map_err(|err| {
        anyhow::anyhow!(
            "{err}{}",
            err.hint
                .map(|hint| format!(" (hint: {hint})"))
                .unwrap_or_default()
        )
    })?;

    let endpoint = match args.socket.as_deref() {
        Some(value) => Endpoint::parse(value)?,
        None => default_endpoint()?,
    };
    phoned::serve(endpoint, backend).await
}
