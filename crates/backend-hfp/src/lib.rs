//! Bluetooth HFP call backend.
//!
//! The PC acts as a Hands-Free unit and the phone as the Audio Gateway. Call
//! control is done over D-Bus, using the telephony service that PipeWire /
//! WirePlumber exposes on the session bus (`org.pipewire.Telephony`).
//!
//! If that service is not available, the backend falls back to oFono on the
//! system bus (`org.ofono`). Both expose the same oFono-compatible
//! `VoiceCallManager` / `VoiceCall` interfaces, which keeps this implementation
//! small. PipeWire returns object lists as dictionaries (`a{oa{sv}}`), while
//! oFono returns arrays of structures (`a(oa{sv})`); both forms are accepted.
//!
//! Call audio can optionally be activated on the PC with
//! [`HfpBackend::create_with_audio`]. PipeWire then exposes the SCO audio as
//! normal PipeWire nodes; routing them to speakers/microphones is left to
//! WirePlumber. Without that option the backend only controls calls.
//!
//! **Status: experimental.** Control is verified against an Android phone;
//! audio routing still needs real-device verification. See
//! `docs/hfp-verification.md`.
//!
//! **Linux only.** HFP relies on D-Bus and PipeWire/oFono. On Windows, use the
//! `adb` backend or connect to a `phoned` running on Linux (see
//! `docs/windows.md`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use calli_core::backend::unix_millis;
use calli_core::{
    BackendError, BackendEvent, CallBackend, CallInfo, CallState, DeviceInfo, Direction,
};
use tokio::sync::{broadcast, Mutex};
use tokio::time::Instant;
use zbus::{Connection, OwnedObjectPath, OwnedVariant};

/// PipeWire Telephony service on the session bus.
const PW_SERVICE: &str = "org.pipewire.Telephony";
/// PipeWire Telephony manager object path.
const PW_MANAGER: &str = "/org/pipewire/Telephony";
/// oFono service on the system bus.
const OFONO_SERVICE: &str = "org.ofono";
/// oFono manager object path.
const OFONO_MANAGER: &str = "/";

/// oFono-compatible manager interface (implemented by PipeWire too).
const MANAGER_IFACE: &str = "org.ofono.Manager";
/// oFono-compatible call manager interface.
const CALL_MANAGER_IFACE: &str = "org.ofono.VoiceCallManager";
/// oFono-compatible call interface.
const CALL_IFACE: &str = "org.ofono.VoiceCall";
/// PipeWire audio gateway interface, used for its `Address` property.
const PW_AG_IFACE: &str = "org.pipewire.Telephony.AudioGateway1";
/// PipeWire interface that opens the HFP SCO audio transport.
const PW_TRANSPORT_IFACE: &str = "org.pipewire.Telephony.AudioGatewayTransport1";

/// How often the backend polls the telephony service for call state.
const POLL_INTERVAL: Duration = Duration::from_millis(500);
/// How long `dial` waits for the new call to show up.
const DIAL_TIMEOUT: Duration = Duration::from_secs(5);
/// How long `answer` / `hangup` wait for the expected state change.
const STATE_TIMEOUT: Duration = Duration::from_secs(3);

/// Bluetooth HFP backend.
pub struct HfpBackend {
    inner: Arc<Inner>,
}

struct Inner {
    connection: Connection,
    service: &'static str,
    manager: OwnedObjectPath,
    /// Calls as of the last poll, without disconnected calls.
    calls: Mutex<Vec<CallInfo>>,
    /// Call ids placed through [`HfpBackend::dial`], used to infer direction.
    outgoing: Mutex<HashSet<String>>,
    /// First-seen timestamp per call id, so snapshots stay stable.
    started: Mutex<HashMap<String, i64>>,
    /// Serializes refetches so concurrent commands cannot emit duplicate events.
    refresh_lock: Mutex<()>,
    /// Whether to activate HFP call audio on the PC.
    audio: bool,
    /// Whether the transport for the current active call was activated.
    audio_active: Mutex<bool>,
    /// Avoid repeating the same audio activation error on every poll.
    audio_warned: Mutex<bool>,
    /// Consecutive `invalid_state` replies while the SCO transport becomes ready.
    audio_retries: Mutex<u32>,
    events: broadcast::Sender<BackendEvent>,
}

/// Which D-Bus the telephony service was found on.
#[derive(Debug, Clone, Copy)]
enum Bus {
    Session,
    System,
}

impl HfpBackend {
    /// Connect to PipeWire Telephony (preferred) or oFono and start polling.
    ///
    /// The returned backend is ready to be used; a background task emits
    /// [`BackendEvent`]s when call state changes. Call audio is not activated.
    pub async fn create() -> Result<Arc<Self>, BackendError> {
        Self::create_with_audio(false).await
    }

    /// Like [`Self::create`], but optionally activates HFP call audio on the
    /// PC once a call becomes active.
    ///
    /// This uses PipeWire's `AudioGatewayTransport1.Activate`. It has no effect
    /// with oFono, which does not expose that interface.
    pub async fn create_with_audio(audio: bool) -> Result<Arc<Self>, BackendError> {
        let mut failures = Vec::new();

        match Self::connect(Bus::Session, audio).await {
            Ok(inner) => return Ok(Self::spawn(inner)),
            Err(error) => failures.push(format!("PipeWire Telephony: {error}")),
        }
        match Self::connect(Bus::System, false).await {
            Ok(inner) => {
                if audio {
                    eprintln!(
                        "hfp: --audio requires PipeWire Telephony; oFono does not expose call audio"
                    );
                }
                return Ok(Self::spawn(inner));
            }
            Err(error) => failures.push(format!("oFono: {error}")),
        }

        Err(BackendError::new(
            "hfp_unavailable",
            format!(
                "no Bluetooth telephony service found ({})",
                failures.join("; ")
            ),
        )
        .with_hint(
            "pair the phone over Bluetooth, enable its `Calls` profile, and \
             run PipeWire/WirePlumber (or oFono). The hfp backend is only \
             available on Linux; on Windows use --backend adb, or run phoned on \
             Linux and set CALLI_SOCKET=tcp:HOST:PORT (see docs/windows.md)",
        ))
    }

    async fn connect(bus: Bus, audio: bool) -> Result<Inner, BackendError> {
        let connection = match bus {
            Bus::Session => Connection::session().await,
            Bus::System => Connection::system().await,
        }
        .map_err(|err| {
            BackendError::new(
                "dbus_unavailable",
                format!("cannot connect to the {} bus: {err}", bus.label()),
            )
        })?;

        let (service, manager) = match bus {
            Bus::Session => (PW_SERVICE, PW_MANAGER),
            Bus::System => (OFONO_SERVICE, OFONO_MANAGER),
        };

        // Presence check: get_modems fails if the service is not running.
        let modems = get_modems(&connection, service, manager).await?;
        eprintln!(
            "hfp: using {} on the {} bus ({} audio gateway(s))",
            service,
            bus.label(),
            modems.len()
        );
        // oFono has no AudioGatewayTransport1, so audio is PipeWire-only.
        let audio = audio && matches!(bus, Bus::Session);
        if audio {
            eprintln!("hfp: HFP call audio activation enabled");
        }

        let (events, _) = broadcast::channel(64);
        Ok(Inner {
            connection,
            service,
            manager: OwnedObjectPath::try_from(manager)
                .map_err(|err| BackendError::new("internal", format!("bad manager path: {err}")))?,
            calls: Mutex::new(Vec::new()),
            outgoing: Mutex::new(HashSet::new()),
            started: Mutex::new(HashMap::new()),
            refresh_lock: Mutex::new(()),
            audio,
            audio_active: Mutex::new(false),
            audio_warned: Mutex::new(false),
            audio_retries: Mutex::new(0),
            events,
        })
    }

    fn spawn(inner: Inner) -> Arc<Self> {
        let backend = Arc::new(Self {
            inner: Arc::new(inner),
        });
        backend.spawn_poller();
        backend
    }

    /// Poll the telephony service and turn differences into events.
    fn spawn_poller(self: &Arc<Self>) {
        let backend = Arc::clone(self);
        tokio::spawn(async move {
            let mut ticker = tokio::time::interval(POLL_INTERVAL);
            ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            let mut reported_error = false;
            loop {
                ticker.tick().await;
                match backend.refresh().await {
                    Ok(()) => reported_error = false,
                    Err(error) => {
                        if !reported_error {
                            eprintln!("hfp: polling failed: {error}");
                            reported_error = true;
                        }
                    }
                }
            }
        });
    }

    async fn refresh(&self) -> Result<(), BackendError> {
        let _guard = self.inner.refresh_lock.lock().await;
        let fresh = self.fetch_calls().await?;
        let current = self.inner.calls.lock().await;

        for call in &fresh {
            match current.iter().find(|c| c.id == call.id) {
                Some(previous) if previous == call => {}
                _ => send_event(&self.inner.events, BackendEvent::CallUpdated(call.clone())),
            }
        }
        for previous in current.iter() {
            if !fresh.iter().any(|call| call.id == previous.id) {
                let mut ended = previous.clone();
                ended.state = CallState::Ended;
                send_event(&self.inner.events, BackendEvent::CallEnded(ended));
            }
        }

        let ids: HashSet<&str> = fresh.iter().map(|call| call.id.as_str()).collect();
        self.inner
            .outgoing
            .lock()
            .await
            .retain(|id| ids.contains(id.as_str()));
        drop(current);
        self.inner
            .started
            .lock()
            .await
            .retain(|id, _| ids.contains(id.as_str()));

        let any_active = fresh.iter().any(|call| call.state == CallState::Active);
        *self.inner.calls.lock().await = fresh;
        self.ensure_audio(any_active).await;
        Ok(())
    }

    /// Activate the SCO audio transport once per active call.
    ///
    /// PipeWire creates regular PipeWire nodes for the call audio after this
    /// succeeds; WirePlumber is responsible for linking them to the default
    /// speakers/microphone.
    async fn ensure_audio(&self, any_active: bool) {
        if !self.inner.audio {
            return;
        }

        if !any_active {
            *self.inner.audio_active.lock().await = false;
            *self.inner.audio_warned.lock().await = false;
            *self.inner.audio_retries.lock().await = 0;
            return;
        }
        if *self.inner.audio_active.lock().await {
            return;
        }

        let gateway = match self.first_gateway().await {
            Ok(gateway) => gateway,
            Err(error) => {
                self.warn_audio_once(format!("cannot find a phone for call audio: {error}"))
                    .await;
                return;
            }
        };

        match self
            .call_method(gateway.as_str(), PW_TRANSPORT_IFACE, "Activate", &())
            .await
        {
            Ok(_) => {
                *self.inner.audio_active.lock().await = true;
                *self.inner.audio_warned.lock().await = false;
                *self.inner.audio_retries.lock().await = 0;
                eprintln!("hfp: activated HFP call audio");
            }
            Err(error) if error.code == "invalid_state" => {
                // `invalid_state` means either that the SCO link is already up
                // (the phone opened it on its own), or that the transport is
                // not ready yet. `State` tells the two apart.
                if self.transport_state(gateway.as_str()).await.as_deref() == Some("active") {
                    *self.inner.audio_active.lock().await = true;
                    *self.inner.audio_warned.lock().await = false;
                    *self.inner.audio_retries.lock().await = 0;
                    eprintln!("hfp: HFP call audio is already active");
                } else {
                    // The phone can report `active` a moment before the SCO
                    // transport accepts Activate. Retry on the next poll
                    // without showing this expected transient error.
                    let mut retries = self.inner.audio_retries.lock().await;
                    *retries += 1;
                    if *retries == 10 {
                        eprintln!("hfp: HFP call audio is not ready yet; still retrying");
                    }
                }
            }
            Err(error) => {
                self.warn_audio_once(format!("failed to activate HFP call audio: {error}"))
                    .await;
            }
        }
    }

    async fn warn_audio_once(&self, message: String) {
        let mut warned = self.inner.audio_warned.lock().await;
        if !*warned {
            eprintln!("hfp: {message}");
            *warned = true;
        }
    }

    async fn fetch_calls(&self) -> Result<Vec<CallInfo>, BackendError> {
        let modems = get_modems(
            &self.inner.connection,
            self.inner.service,
            self.inner.manager.as_str(),
        )
        .await?;

        let mut calls = Vec::new();
        for (gateway, _properties) in modems {
            let reply = self
                .call_method(gateway.as_str(), CALL_MANAGER_IFACE, "GetCalls", &())
                .await?;
            let raw_calls = deserialize_objects(&reply, "GetCalls")?;

            for (path, properties) in raw_calls {
                let state = property_string(&properties, "State").unwrap_or_default();
                if state == "disconnected" {
                    continue;
                }
                let mapped = map_state(&state);
                if mapped == CallState::Ended {
                    continue;
                }

                let id = path.as_str().to_string();
                let number = property_string(&properties, "LineIdentification")
                    .filter(|number| !number.is_empty())
                    .unwrap_or_else(|| "unknown".to_string());
                let outgoing = self.inner.outgoing.lock().await;
                let direction = infer_direction(&state, outgoing.contains(&id));
                drop(outgoing);

                let started_at = {
                    let mut started = self.inner.started.lock().await;
                    *started.entry(id.clone()).or_insert_with(unix_millis)
                };

                calls.push(CallInfo {
                    id,
                    number,
                    direction,
                    state: mapped,
                    started_at,
                });
            }
        }
        Ok(calls)
    }

    async fn call_method(
        &self,
        path: &str,
        interface: &str,
        method: &str,
        body: &(impl serde::Serialize + zbus::DynamicType),
    ) -> Result<zbus::Message, BackendError> {
        self.inner
            .connection
            .call_method(
                Some(self.inner.service),
                path,
                Some(interface),
                method,
                body,
            )
            .await
            .map_err(|err| map_dbus_error(method, err))
    }

    async fn current_calls(&self) -> Vec<CallInfo> {
        self.inner.calls.lock().await.clone()
    }

    async fn current_call(&self) -> Option<CallInfo> {
        self.current_calls().await.into_iter().next()
    }

    /// Current state of the SCO transport (`idle`, `pending`, `active`, ...).
    async fn transport_state(&self, gateway: &str) -> Option<String> {
        let reply = self
            .inner
            .connection
            .call_method(
                Some(self.inner.service),
                gateway,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(PW_TRANSPORT_IFACE, "State"),
            )
            .await
            .ok()?;
        let (value,): (OwnedVariant,) = reply.body().deserialize().ok()?;
        String::try_from(value).ok()
    }

    /// Best-effort friendly name for a PipeWire audio gateway.
    async fn gateway_address(&self, path: &str) -> Option<String> {
        let reply = self
            .inner
            .connection
            .call_method(
                Some(self.inner.service),
                path,
                Some("org.freedesktop.DBus.Properties"),
                "Get",
                &(PW_AG_IFACE, "Address"),
            )
            .await
            .ok()?;
        let (value,): (OwnedVariant,) = reply.body().deserialize().ok()?;
        String::try_from(value).ok()
    }

    async fn first_gateway(&self) -> Result<OwnedObjectPath, BackendError> {
        get_modems(
            &self.inner.connection,
            self.inner.service,
            self.inner.manager.as_str(),
        )
        .await?
        .into_iter()
        .next()
        .map(|(path, _)| path)
        .ok_or_else(|| {
            BackendError::new("no_device", "no phone is connected over Bluetooth HFP").with_hint(
                "pair the phone, enable its `Calls` profile, and check the Bluetooth connection",
            )
        })
    }
}

#[async_trait]
impl CallBackend for HfpBackend {
    fn name(&self) -> &'static str {
        "hfp"
    }

    async fn devices(&self) -> Result<Vec<DeviceInfo>, BackendError> {
        let modems = get_modems(
            &self.inner.connection,
            self.inner.service,
            self.inner.manager.as_str(),
        )
        .await?;
        let mut devices = Vec::new();
        for (path, properties) in modems {
            let id = path.as_str().to_string();
            let mut name = property_string(&properties, "Name")
                .or_else(|| property_string(&properties, "Address"));
            if name.is_none() {
                // PipeWire's oFono-compatible GetModems returns empty
                // properties; the address is on the AudioGateway object.
                name = self.gateway_address(path.as_str()).await;
            }
            devices.push(DeviceInfo {
                id: id.clone(),
                name: name.unwrap_or(id),
                backend: "hfp".to_string(),
                state: "connected".to_string(),
            });
        }
        Ok(devices)
    }

    async fn status(&self) -> Result<Option<CallInfo>, BackendError> {
        self.refresh().await?;
        Ok(self.current_call().await)
    }

    async fn dial(&self, number: &str) -> Result<CallInfo, BackendError> {
        self.refresh().await?;
        if let Some(call) = self.current_call().await {
            if call.state != CallState::Ended {
                return Err(
                    BackendError::new("busy", "another call is already in progress")
                        .with_hint("hang up the current call first: `calli hangup`"),
                );
            }
        }

        let gateway = self.first_gateway().await?;
        let before: HashSet<String> = self
            .current_calls()
            .await
            .into_iter()
            .map(|call| call.id)
            .collect();

        self.call_method(
            gateway.as_str(),
            CALL_MANAGER_IFACE,
            "Dial",
            &(number.to_string(),),
        )
        .await?;

        let deadline = Instant::now() + DIAL_TIMEOUT;
        loop {
            if let Err(error) = self.refresh().await {
                eprintln!("hfp: refresh after dial failed: {error}");
            }
            if let Some(call) = self
                .current_calls()
                .await
                .into_iter()
                .find(|call| !before.contains(&call.id))
            {
                self.inner.outgoing.lock().await.insert(call.id.clone());
                let mut call = call;
                call.direction = Direction::Outgoing;
                return Ok(call);
            }
            if Instant::now() >= deadline {
                return Err(BackendError::new(
                    "dial_timeout",
                    "the phone accepted the dial command but no call appeared",
                )
                .with_hint("check the phone screen and `calli status`"));
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn answer(&self) -> Result<CallInfo, BackendError> {
        self.refresh().await?;
        let ringing = self
            .current_calls()
            .await
            .into_iter()
            .find(|call| call.state == CallState::Ringing)
            .ok_or_else(|| {
                BackendError::new("no_incoming_call", "there is no ringing call").with_hint(
                    "wait for the phone to ring; incoming calls appear via `calli watch`",
                )
            })?;

        self.call_method(ringing.id.as_str(), CALL_IFACE, "Answer", &())
            .await?;

        let deadline = Instant::now() + STATE_TIMEOUT;
        loop {
            if let Err(error) = self.refresh().await {
                eprintln!("hfp: refresh after answer failed: {error}");
            }
            if let Some(call) = self
                .current_calls()
                .await
                .into_iter()
                .find(|call| call.id == ringing.id)
            {
                if call.state == CallState::Active {
                    return Ok(call);
                }
            }
            if Instant::now() >= deadline {
                let mut call = ringing;
                call.state = CallState::Active;
                return Ok(call);
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    async fn hangup(&self) -> Result<CallInfo, BackendError> {
        self.refresh().await?;
        let calls = self.current_calls().await;
        let Some(last) = calls.last().cloned() else {
            return Err(BackendError::new("no_call", "there is no active call")
                .with_hint("place a call with `calli dial <number>`"));
        };

        for call in &calls {
            self.call_method(call.id.as_str(), CALL_IFACE, "Hangup", &())
                .await?;
        }

        let deadline = Instant::now() + STATE_TIMEOUT;
        loop {
            if let Err(error) = self.refresh().await {
                eprintln!("hfp: refresh after hangup failed: {error}");
            }
            if self.current_calls().await.is_empty() {
                break;
            }
            if Instant::now() >= deadline {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }

        let mut call = last;
        call.state = CallState::Ended;
        Ok(call)
    }

    async fn send_dtmf(&self, digits: &str) -> Result<CallInfo, BackendError> {
        self.refresh().await?;
        let call = calli_core::backend::require_active(
            self.current_calls()
                .await
                .into_iter()
                .find(|call| call.state == CallState::Active),
        )?;
        let gateway = self.first_gateway().await?;
        self.call_method(
            gateway.as_str(),
            CALL_MANAGER_IFACE,
            "SendTones",
            &(digits.to_string(),),
        )
        .await?;
        Ok(call)
    }

    fn subscribe(&self) -> broadcast::Receiver<BackendEvent> {
        self.inner.events.subscribe()
    }
}

impl Bus {
    fn label(self) -> &'static str {
        match self {
            Bus::Session => "session",
            Bus::System => "system",
        }
    }
}

/// Properties attached to an audio gateway or a call.
type Properties = HashMap<String, OwnedVariant>;
/// Audio gateways or calls, as `(object path, properties)` pairs.
type Objects = Vec<(OwnedObjectPath, Properties)>;

/// Fetch audio gateways (phones) from the manager.
async fn get_modems(
    connection: &Connection,
    service: &str,
    manager: &str,
) -> Result<Objects, BackendError> {
    let reply = connection
        .call_method(
            Some(service),
            manager,
            Some(MANAGER_IFACE),
            "GetModems",
            &(),
        )
        .await
        .map_err(|err| map_dbus_error("GetModems", err))?;
    deserialize_objects(&reply, "GetModems")
}

/// Read an oFono-compatible object list.
///
/// PipeWire returns a dictionary (`a{oa{sv}}`) while oFono returns an array of
/// structures (`a(oa{sv})`). Both encode the same object path / properties
/// pairs, so accept either form.
fn deserialize_objects(reply: &zbus::Message, method: &str) -> Result<Objects, BackendError> {
    let body = reply.body();
    let dict_error = match body.deserialize::<(HashMap<OwnedObjectPath, Properties>,)>() {
        Ok((objects,)) => return Ok(objects.into_iter().collect()),
        Err(err) => err,
    };
    match body.deserialize::<(Vec<(OwnedObjectPath, Properties)>,)>() {
        Ok((objects,)) => Ok(objects),
        Err(array_error) => Err(protocol_error(
            method,
            format!("dict form: {dict_error}; array form: {array_error}"),
        )),
    }
}

/// Map a telephony service call state to the calli state.
fn map_state(state: &str) -> CallState {
    match state {
        "dialing" => CallState::Dialing,
        "alerting" | "incoming" | "waiting" => CallState::Ringing,
        "active" | "held" => CallState::Active,
        "disconnected" => CallState::Ended,
        // Unknown states are still calls; treat them as active rather than
        // dropping them.
        _ => CallState::Active,
    }
}

/// Infer call direction from the state and whether we placed the call.
fn infer_direction(state: &str, placed_by_us: bool) -> Direction {
    if matches!(state, "incoming" | "waiting") {
        Direction::Incoming
    } else if placed_by_us || matches!(state, "dialing" | "alerting") {
        Direction::Outgoing
    } else {
        Direction::Incoming
    }
}

fn property_string(properties: &HashMap<String, OwnedVariant>, key: &str) -> Option<String> {
    properties
        .get(key)
        .and_then(|value| String::try_from(value.clone()).ok())
}

fn send_event(events: &broadcast::Sender<BackendEvent>, event: BackendEvent) {
    // No watchers is a valid state.
    let _ = events.send(event);
}

fn map_dbus_error(method: &str, error: zbus::Error) -> BackendError {
    if let zbus::Error::MethodError(name, detail, _) = &error {
        let name = name.as_str();
        let code = if name.ends_with(".InvalidState") {
            "invalid_state"
        } else if name.ends_with(".InvalidArgs") {
            "invalid_args"
        } else {
            "dbus_error"
        };
        let message = detail
            .clone()
            .filter(|detail| !detail.is_empty())
            .unwrap_or_else(|| error.to_string());
        return BackendError::new(code, format!("{method}: {message}"))
            .with_hint("check the phone state and the Bluetooth connection");
    }
    BackendError::new("dbus_error", format!("{method}: {error}"))
        .with_hint("check that PipeWire telephony or oFono is running")
}

fn protocol_error(method: &str, error: impl std::fmt::Display) -> BackendError {
    BackendError::new(
        "protocol_error",
        format!("unexpected response from {method}: {error}"),
    )
    .with_hint("the telephony service may be an unsupported version")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_telephony_states() {
        assert_eq!(map_state("dialing"), CallState::Dialing);
        assert_eq!(map_state("alerting"), CallState::Ringing);
        assert_eq!(map_state("incoming"), CallState::Ringing);
        assert_eq!(map_state("waiting"), CallState::Ringing);
        assert_eq!(map_state("active"), CallState::Active);
        assert_eq!(map_state("held"), CallState::Active);
        assert_eq!(map_state("disconnected"), CallState::Ended);
    }

    #[test]
    fn infers_direction() {
        assert_eq!(infer_direction("incoming", false), Direction::Incoming);
        assert_eq!(infer_direction("active", false), Direction::Incoming);
        assert_eq!(infer_direction("active", true), Direction::Outgoing);
        assert_eq!(infer_direction("dialing", false), Direction::Outgoing);
        assert_eq!(infer_direction("alerting", false), Direction::Outgoing);
    }
}
