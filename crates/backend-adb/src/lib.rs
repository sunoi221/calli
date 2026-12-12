//! Android call backend over adb.
//!
//! Drives an Android phone with the same shell commands a developer would type
//! after `adb shell`, so **no app has to be installed on the phone**:
//!
//! | action | command on the phone |
//! |---|---|
//! | dial | `am start -a android.intent.action.CALL -d tel:<number>` |
//! | answer | `input keyevent KEYCODE_CALL` |
//! | hang up | `input keyevent KEYCODE_ENDCALL` |
//! | state | `dumpsys telephony.registry` (polled) |
//!
//! adb works over USB or over the network (`adb connect`, wireless
//! debugging), which fits calli's "phone somewhere on the LAN/VPN" use case.
//! These are the same privileges Shizuku grants to apps (the `shell` user), so
//! a future on-phone agent using Shizuku can reuse this command set.
//!
//! Only call *control* is handled. Call audio is not available through adb;
//! use the `hfp` backend (Bluetooth) or a future Android app for audio.
//!
//! **Status: experimental.** Tested only against a fake `adb`
//! (`scripts/fake-adb/adb`). Key events and the `dumpsys` format vary between
//! vendors and Android versions; see `docs/backend-adb.md`.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use calli_core::backend::dialable_number;
use calli_core::{
    BackendError, BackendEvent, CallBackend, CallInfo, CallState, CallTracker, DeviceInfo,
    Direction, ObservedCall,
};
use tokio::process::Command;
use tokio::sync::{broadcast, Mutex};
use tokio::time::Instant;

/// How often the phone's call state is polled.
const POLL_INTERVAL: Duration = Duration::from_millis(700);
/// Limit for a single adb invocation.
const ADB_TIMEOUT: Duration = Duration::from_secs(8);
/// How long `dial` waits for the call to show up.
const DIAL_TIMEOUT: Duration = Duration::from_secs(8);
/// How long `answer` / `hangup` wait for the state change.
const STATE_TIMEOUT: Duration = Duration::from_secs(4);

/// How to reach the phone.
#[derive(Debug, Clone)]
pub struct AdbOptions {
    /// Path of the `adb` executable.
    pub adb: PathBuf,
    /// Device serial (`adb -s`). `None` lets adb pick the only device.
    pub serial: Option<String>,
}

impl Default for AdbOptions {
    /// `adb` from `$CALLI_ADB` or `PATH`, serial from `$ANDROID_SERIAL` (read by adb).
    fn default() -> Self {
        Self {
            adb: std::env::var_os("CALLI_ADB")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("adb")),
            serial: None,
        }
    }
}

/// Android phone controlled over adb.
pub struct AdbBackend {
    options: AdbOptions,
    tracker: CallTracker,
    /// Serializes polls so concurrent commands cannot emit duplicate events.
    refresh_lock: Mutex<()>,
}

impl AdbBackend {
    /// Check that a phone is reachable and start polling its call state.
    pub async fn create(options: AdbOptions) -> Result<Arc<Self>, BackendError> {
        let backend = Arc::new(Self {
            options,
            tracker: CallTracker::new("adb"),
            refresh_lock: Mutex::new(()),
        });

        let state = backend.adb(&["get-state"]).await?;
        if state.trim() != "device" {
            return Err(BackendError::new(
                "adb_not_ready",
                format!("adb reports the phone as `{}`", state.trim()),
            )
            .with_hint("unlock the phone and accept the USB debugging prompt"));
        }
        backend.refresh().await?;
        backend.spawn_poller();
        Ok(backend)
    }

    fn spawn_poller(self: &Arc<Self>) {
        // Hold only a weak reference so the poller stops with the backend.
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
                            eprintln!("adb: polling failed: {error}");
                            reported_error = true;
                        }
                    }
                }
            }
        });
    }

    /// Read the phone's call state once and update the tracker.
    async fn refresh(&self) -> Result<Option<CallInfo>, BackendError> {
        let _guard = self.refresh_lock.lock().await;
        let dump = self.shell(&["dumpsys", "telephony.registry"]).await?;
        Ok(self.tracker.observe(parse_registry(&dump)).await)
    }

    /// Run `adb [-s serial] <args>` and return stdout.
    async fn adb(&self, args: &[&str]) -> Result<String, BackendError> {
        let mut command = Command::new(&self.options.adb);
        if let Some(serial) = &self.options.serial {
            command.arg("-s").arg(serial);
        }
        command.args(args).kill_on_drop(true);

        let output = tokio::time::timeout(ADB_TIMEOUT, command.output())
            .await
            .map_err(|_| {
                BackendError::new("adb_timeout", format!("`adb {}` timed out", args.join(" ")))
                    .with_hint("check the cable or `adb connect`, then `adb devices`")
            })?
            .map_err(|error| {
                BackendError::new(
                    "adb_unavailable",
                    format!("cannot run `{}`: {error}", self.options.adb.display()),
                )
                .with_hint("install Android platform-tools (`adb`) or set CALLI_ADB to its path")
            })?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(BackendError::new(
                "adb_failed",
                format!("`adb {}` failed: {}", args.join(" "), stderr.trim()),
            )
            .with_hint(
                "check `adb devices`; with several phones pass --adb-serial (or ANDROID_SERIAL)",
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).into_owned())
    }

    /// Run a command in `adb shell`. Arguments must not need shell quoting.
    async fn shell(&self, args: &[&str]) -> Result<String, BackendError> {
        let mut full = vec!["shell"];
        full.extend_from_slice(args);
        self.adb(&full).await
    }

    async fn keyevent(&self, key: &str) -> Result<(), BackendError> {
        self.shell(&["input", "keyevent", key]).await.map(|_| ())
    }

    /// Poll until `done` accepts the current call, or time out.
    async fn wait_for(
        &self,
        timeout: Duration,
        done: impl Fn(&Option<CallInfo>) -> bool,
    ) -> Result<Option<CallInfo>, Option<CallInfo>> {
        let deadline = Instant::now() + timeout;
        loop {
            let current = match self.refresh().await {
                Ok(call) => call,
                Err(error) => {
                    eprintln!("adb: refresh failed: {error}");
                    self.tracker.current().await
                }
            };
            if done(&current) {
                return Ok(current);
            }
            if Instant::now() >= deadline {
                return Err(current);
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }
}

#[async_trait]
impl CallBackend for AdbBackend {
    fn name(&self) -> &'static str {
        "adb"
    }

    async fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError> {
        let listing = self.adb(&["devices", "-l"]).await?;
        let devices = parse_devices(&listing)
            .into_iter()
            .filter(|device| {
                self.options
                    .serial
                    .as_ref()
                    .is_none_or(|serial| *serial == device.id)
            })
            .map(|mut device| {
                device.backend = self.name().to_string();
                device
            })
            .collect();
        Ok(devices)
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
                    .with_hint("hang up the current call first: `phone hangup`"),
            );
        }

        self.tracker.expect_outgoing(number).await;
        let uri = format!("tel:{}", number.replace('#', "%23"));
        let output = match self
            .shell(&[
                "am",
                "start",
                "-a",
                "android.intent.action.CALL",
                "-d",
                &uri,
            ])
            .await
        {
            Ok(output) => output,
            Err(error) => {
                self.tracker.clear_pending().await;
                return Err(error);
            }
        };
        if output.contains("Error") || output.contains("Exception") {
            self.tracker.clear_pending().await;
            return Err(BackendError::new(
                "dial_rejected",
                format!("the phone refused the call intent: {}", output.trim()),
            )
            .with_hint("make sure the phone has a default dialer app and a SIM"));
        }

        match self.wait_for(DIAL_TIMEOUT, |call| call.is_some()).await {
            Ok(Some(call)) => Ok(call),
            _ => {
                self.tracker.clear_pending().await;
                Err(BackendError::new(
                    "dial_timeout",
                    "the phone accepted the call intent but no call appeared",
                )
                .with_hint("unlock the phone; some phones show a SIM picker or confirmation first"))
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
                    .with_hint("wait for `phone watch` to show a ringing call"))
            }
        }

        self.keyevent("KEYCODE_CALL").await?;
        match self
            .wait_for(STATE_TIMEOUT, |call| {
                call.as_ref().is_some_and(|c| c.state == CallState::Active)
            })
            .await
        {
            Ok(Some(call)) => Ok(call),
            _ => Err(BackendError::new(
                "answer_failed",
                "the phone did not pick up after KEYCODE_CALL",
            )
            .with_hint("some phones ignore this key; answer on the phone or use the hfp backend")),
        }
    }

    async fn hangup(&self) -> Result<CallInfo, BackendError> {
        let Some(call) = self.refresh().await? else {
            return Err(BackendError::new("no_call", "there is no active call")
                .with_hint("place a call with `phone dial <number>`"));
        };

        self.keyevent("KEYCODE_ENDCALL").await?;
        match self.wait_for(STATE_TIMEOUT, |call| call.is_none()).await {
            Ok(_) => Ok(CallInfo {
                state: CallState::Ended,
                ..call
            }),
            Err(_) => Err(BackendError::new(
                "hangup_failed",
                "the call is still up after KEYCODE_ENDCALL",
            )
            .with_hint("hang up on the phone; some vendors ignore KEYCODE_ENDCALL")),
        }
    }

    async fn send_dtmf(&self, _digits: &str) -> Result<CallInfo, BackendError> {
        // `input keyevent KEYCODE_1` only reaches the in-call dialpad when it
        // is open on screen, so it cannot be relied on.
        Err(BackendError::new(
            "not_supported",
            "the adb backend cannot send DTMF tones reliably",
        )
        .with_hint("open the dialpad on the phone, or use the hfp backend (Bluetooth) for DTMF"))
    }

    fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        self.tracker.subscribe()
    }
}

/// `TelephonyManager.CALL_STATE_*`.
const CALL_STATE_RINGING: u32 = 1;
const CALL_STATE_OFFHOOK: u32 = 2;

/// `PreciseCallState.PRECISE_CALL_STATE_*` for the foreground call.
const PRECISE_ACTIVE: u32 = 1;
const PRECISE_HOLDING: u32 = 2;
const PRECISE_DIALING: u32 = 3;
const PRECISE_ALERTING: u32 = 4;

#[derive(Debug, Default)]
struct PhoneSection {
    call_state: Option<u32>,
    foreground: Option<u32>,
    incoming_number: Option<String>,
}

/// Turn `dumpsys telephony.registry` into the call the phone is in, if any.
///
/// The dump has one block per SIM (`Phone Id=N`) on recent Android versions
/// and a single block on old ones. The first block with a call wins.
fn parse_registry(dump: &str) -> Option<ObservedCall> {
    let mut sections = vec![PhoneSection::default()];
    for line in dump.lines().map(str::trim) {
        if line.starts_with("Phone Id=") {
            sections.push(PhoneSection::default());
            continue;
        }
        let section = sections.last_mut()?;
        if let Some(value) = line.strip_prefix("mCallState=") {
            section.call_state = value.trim().parse().ok();
        } else if let Some(value) = line.strip_prefix("mForegroundCallState=") {
            section.foreground = value.trim().parse().ok();
        } else if let Some(value) = line.strip_prefix("mPreciseCallState=") {
            if section.foreground.is_none() {
                section.foreground = precise_foreground(value);
            }
        } else if let Some(value) = line.strip_prefix("mCallIncomingNumber=") {
            section.incoming_number = Some(value.trim().to_string());
        }
    }

    sections.into_iter().find_map(|section| {
        let state = match section.call_state? {
            CALL_STATE_RINGING => CallState::Ringing,
            CALL_STATE_OFFHOOK => match section.foreground {
                Some(PRECISE_DIALING) => CallState::Dialing,
                Some(PRECISE_ALERTING) => CallState::Ringing,
                Some(PRECISE_ACTIVE | PRECISE_HOLDING) => CallState::Active,
                // Unknown (old Android, or the field is hidden): off-hook.
                _ => CallState::Active,
            },
            _ => return None,
        };
        // Ringing at our end is incoming. Off-hook while dialing / alerting
        // can only be a call this phone placed (by `dial` or by hand).
        let direction = match (section.call_state, section.foreground) {
            (Some(CALL_STATE_RINGING), _) => Some(Direction::Incoming),
            (Some(CALL_STATE_OFFHOOK), Some(PRECISE_DIALING | PRECISE_ALERTING)) => {
                Some(Direction::Outgoing)
            }
            _ => None,
        };
        Some(ObservedCall {
            number: section
                .incoming_number
                .filter(|_| direction == Some(Direction::Incoming)),
            direction,
            state,
        })
    })
}

/// Extract `Foreground call state: N` from `mPreciseCallState=`.
fn precise_foreground(value: &str) -> Option<u32> {
    let rest = value.split("Foreground call state:").nth(1)?;
    rest.trim_start()
        .split(|c: char| !c.is_ascii_digit())
        .next()?
        .parse()
        .ok()
}

/// Parse `adb devices -l`.
fn parse_devices(listing: &str) -> Vec<DeviceInfo> {
    listing
        .lines()
        .skip_while(|line| !line.starts_with("List of devices"))
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let serial = fields.next()?;
            let state = fields.next()?;
            let model = fields
                .find_map(|field| field.strip_prefix("model:"))
                .map(|model| model.replace('_', " "));
            Some(DeviceInfo {
                id: serial.to_string(),
                name: model.unwrap_or_else(|| serial.to_string()),
                backend: "adb".to_string(),
                state: state.to_string(),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANDROID_10_IDLE: &str = "\
last known state:
  Phone Id=0
    mCallState=0
    mRingingCallState=0
    mForegroundCallState=0
    mBackgroundCallState=0
    mPreciseCallState=Ringing call state: 0, Foreground call state: 0, Background call state: 0, Disconnect cause: -1, Precise disconnect cause: -1
    mCallIncomingNumber=
  Phone Id=1
    mCallState=0
    mCallIncomingNumber=
";

    #[test]
    fn idle_has_no_call() {
        assert_eq!(parse_registry(ANDROID_10_IDLE), None);
    }

    #[test]
    fn ringing_on_second_sim() {
        let dump = ANDROID_10_IDLE.replace(
            "  Phone Id=1\n    mCallState=0\n    mCallIncomingNumber=",
            "  Phone Id=1\n    mCallState=1\n    mCallIncomingNumber=0312345678",
        );
        let call = parse_registry(&dump).unwrap();
        assert_eq!(call.state, CallState::Ringing);
        assert_eq!(call.direction, Some(Direction::Incoming));
        assert_eq!(call.number.as_deref(), Some("0312345678"));
    }

    #[test]
    fn offhook_uses_precise_state() {
        let dialing = "mCallState=2\nmPreciseCallState=Ringing call state: 0, Foreground call state: 3, Background call state: 0";
        assert_eq!(parse_registry(dialing).unwrap().state, CallState::Dialing);

        // Far end ringing: reported as `ringing`, but it is our outgoing call.
        let alerting = parse_registry("mCallState=2\nmForegroundCallState=4").unwrap();
        assert_eq!(alerting.state, CallState::Ringing);
        assert_eq!(alerting.direction, Some(Direction::Outgoing));

        let active = "mCallState=2\nmForegroundCallState=1";
        let call = parse_registry(active).unwrap();
        assert_eq!(call.state, CallState::Active);
        assert_eq!(call.direction, None);

        // Old Android without precise state: off-hook means a call is up.
        assert_eq!(
            parse_registry("mCallState=2\nmCallIncomingNumber=")
                .unwrap()
                .state,
            CallState::Active
        );
    }

    /// Real output from an Android 10 device, idle.
    const ANDROID10_IDLE: &str = "\
  Phone Id=0
    mCallState=0
    mForegroundCallState=0
    mPreciseCallState=Ringing call state: 0, Foreground call state: 0, Background call state: 0, Disconnect cause: -1, Precise disconnect cause: -1
    mCallIncomingNumber=
    mCallAttributes=mPreciseCallState=Ringing call state: 0, Foreground call state: 0, Background call state: 0, Disconnect cause: -1, Precise disconnect cause: -1 mNetworkType=0 mCallQuality=CallQuality: {downlinkCallQualityLevel=0 uplinkCallQualityLevel=0 callDuration=0 numRtpPacketsTransmitted=0 numRtpPacketsReceived=0 numRtpPacketsTransmittedLost=0 numRtpPacketsNotReceived=0 averageRelativeJitter=0 maxRelativeJitter=0 averageRoundTripTime=0 codecType=0}
";

    #[test]
    fn android10_dump_format() {
        assert_eq!(parse_registry(ANDROID10_IDLE), None);
        let dialing = ANDROID10_IDLE
            .replacen("mCallState=0", "mCallState=2", 1)
            .replacen("mForegroundCallState=0", "mForegroundCallState=3", 1);
        assert_eq!(parse_registry(&dialing).unwrap().state, CallState::Dialing);
        let active = ANDROID10_IDLE
            .replacen("mCallState=0", "mCallState=2", 1)
            .replacen("mForegroundCallState=0", "mForegroundCallState=1", 1);
        assert_eq!(parse_registry(&active).unwrap().state, CallState::Active);
    }

    #[test]
    fn parses_device_list() {
        let listing = "* daemon started successfully\n\
List of devices attached\n\
0123456789ABCDEF       device usb:1-1 product:AndroidDevice model:AndroidDevice device:AndroidDevice transport_id:1\n\
192.0.2.20:5555      unauthorized transport_id:2\n\n";
        let devices = parse_devices(listing);
        assert_eq!(devices.len(), 2);
        assert_eq!(devices[0].id, "0123456789ABCDEF");
        assert_eq!(devices[0].name, "AndroidDevice");
        assert_eq!(devices[0].state, "device");
        assert_eq!(devices[1].state, "unauthorized");
    }
}
