//! Drive the adb backend against `scripts/fake-adb/adb` (needs python3, no phone).
//!
//! The fake `adb` is an extension-less Python script. Windows cannot execute
//! it (CreateProcess needs a real PE binary or a `.cmd` launcher), so these
//! cases are marked ignored there. On Windows the backend is exercised against
//! a real device instead; see `docs/windows.md`.

use std::path::PathBuf;

use calli_backend_adb::{AdbBackend, AdbOptions};
use calli_core::{CallBackend, CallState, Direction};

fn fake_adb() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../scripts/fake-adb/adb")
}

#[tokio::test]
#[cfg_attr(
    windows,
    ignore = "scripts/fake-adb/adb is a Python script; Windows cannot execute it"
)]
async fn call_lifecycle_with_fake_adb() {
    if std::process::Command::new("python3")
        .arg("--version")
        .output()
        .is_err()
    {
        eprintln!("python3 not found; skipping");
        return;
    }
    let state = std::env::temp_dir().join(format!("calli-fake-adb-{}.json", std::process::id()));
    let _ = std::fs::remove_file(&state);
    // The backend spawns `adb`, which inherits our environment.
    std::env::set_var("FAKE_ADB_STATE", &state);

    let backend = AdbBackend::create(AdbOptions {
        adb: fake_adb(),
        serial: Some("FAKE0001".into()),
    })
    .await
    .expect("fake adb is reachable");

    let devices = backend.devices().await.unwrap();
    assert_eq!(devices.len(), 1);
    assert_eq!(devices[0].name, "Fake Phone");

    let call = backend.dial("+81312345678").await.unwrap();
    assert_eq!(call.direction, Direction::Outgoing);
    assert_eq!(call.number, "+81312345678");

    let ended = backend.hangup().await.unwrap();
    assert_eq!(ended.state, CallState::Ended);
    assert!(backend.status().await.unwrap().is_none());

    let status = std::process::Command::new(fake_adb())
        .args(["ring", "09011112222"])
        .status()
        .unwrap();
    assert!(status.success());
    let ringing = backend.status().await.unwrap().unwrap();
    assert_eq!(ringing.state, CallState::Ringing);
    assert_eq!(ringing.direction, Direction::Incoming);
    assert_eq!(ringing.number, "09011112222");

    let active = backend.answer().await.unwrap();
    assert_eq!(active.state, CallState::Active);
    backend.hangup().await.unwrap();

    let _ = std::fs::remove_file(&state);
}

#[tokio::test]
#[cfg_attr(
    windows,
    ignore = "scripts/fake-adb/adb is a Python script; Windows cannot execute it"
)]
async fn unknown_serial_is_reported() {
    let error = AdbBackend::create(AdbOptions {
        adb: fake_adb(),
        serial: Some("NOPE".into()),
    })
    .await
    .err()
    .expect("unknown serial must fail");
    assert_eq!(error.code, "adb_failed");
}
