//! Backend selection shared by `phoned` and `calli serve`.

use std::sync::Arc;

use calli_backend_adb::{AdbBackend, AdbOptions};
use calli_backend_hfp::HfpBackend;
use calli_backend_modem::{ModemBackend, DEFAULT_BAUD};
use calli_core::{BackendError, CallBackend, MockBackend};

/// Backend names accepted by `--backend`.
pub const BACKEND_NAMES: &str = "mock, hfp, adb, modem";

/// Options for [`create_backend`]. Each option only applies to some backends.
#[derive(Debug, Clone, Default)]
pub struct BackendOptions {
    /// Backend name: `mock`, `hfp`, `adb` or `modem`.
    pub name: String,
    /// `hfp`: activate call audio on the PC.
    pub audio: bool,
    /// `adb`: device serial, as listed by `adb devices`.
    pub adb_serial: Option<String>,
    /// `modem`: AT port, `/dev/ttyUSB2` or `tcp:HOST:PORT`.
    pub modem_port: Option<String>,
    /// `modem`: serial speed (default 115200).
    pub modem_baud: Option<u32>,
}

/// Create the backend described by `options`.
pub async fn create_backend(
    options: &BackendOptions,
) -> Result<Arc<dyn CallBackend>, BackendError> {
    if options.audio && options.name != "hfp" {
        return Err(BackendError::new(
            "invalid_option",
            "--audio is only supported by the hfp backend",
        ));
    }
    if options.adb_serial.is_some() && options.name != "adb" {
        return Err(BackendError::new(
            "invalid_option",
            "--adb-serial is only used by the adb backend",
        ));
    }
    if options.modem_port.is_some() && options.name != "modem" {
        return Err(BackendError::new(
            "invalid_option",
            "--modem-port is only used by the modem backend",
        ));
    }

    let backend: Arc<dyn CallBackend> = match options.name.as_str() {
        "mock" => Arc::new(MockBackend::new()),
        "hfp" => HfpBackend::create_with_audio(options.audio).await?,
        "adb" => {
            AdbBackend::create(AdbOptions {
                serial: options.adb_serial.clone(),
                ..AdbOptions::default()
            })
            .await?
        }
        "modem" => {
            let Some(port) = options.modem_port.as_deref() else {
                return Err(BackendError::new(
                    "invalid_option",
                    "the modem backend needs --modem-port",
                )
                .with_hint(
                    "for example --modem-port /dev/ttyUSB2 or --modem-port tcp:127.0.0.1:7777",
                ));
            };
            ModemBackend::open(port, options.modem_baud.unwrap_or(DEFAULT_BAUD)).await?
        }
        other => {
            return Err(BackendError::new(
                "unknown_backend",
                format!("unknown backend `{other}`; available: {BACKEND_NAMES}"),
            ))
        }
    };
    Ok(backend)
}
