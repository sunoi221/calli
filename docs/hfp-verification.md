# Bluetooth HFP real-device verification

**English** | [日本語](ja/hfp-verification.md)

How to verify the `hfp` backend with a real smartphone.
**This procedure is manual. Never put tests that dial real phone numbers into
automated tests or CI.**

## 0. Prerequisites

- the Linux PC has a Bluetooth adapter
- the phone and the PC can be paired over Bluetooth
- the phone has the PC's "Calls" profile enabled
- one of the following is running:
  - **PipeWire 1.4 or newer** + WirePlumber's Telephony service
    (`org.pipewire.Telephony`, session bus)
  - oFono (`org.ofono`, system bus)

The `hfp` backend looks for PipeWire Telephony on the session bus first, then
falls back to oFono on the system bus. Both expose the oFono-compatible
`VoiceCallManager` / `VoiceCall` interfaces.

> Audio is off by default. With `--audio`, call audio is routed to the PC
> speakers/microphone through the PipeWire SCO transport (real-device routing is
> still under verification).

### Preparing Debian 13 (trixie)

Debian 13 ships PipeWire 1.4.2, which supports Telephony. To try control only
while keeping PulseAudio:

```sh
sudo apt install --no-install-recommends pipewire wireplumber libspa-0.2-bluetooth
systemctl --user daemon-reload
systemctl --user enable --now pipewire.socket wireplumber.service
```

To also hand audio to PipeWire, install `pipewire-audio`
(this replaces PulseAudio).

PipeWire before Debian 12 (bookworm) does not support Telephony. In that case,
upgrade to PipeWire 1.4+ or use oFono.

## 1. Check Bluetooth

```sh
rfkill list bluetooth
bluetoothctl show
systemctl status bluetooth --no-pager
```

Make sure the adapter reports `Powered: yes`.

## 2. Pair and connect

First give the PC a recognizable name as seen from the phone. `system-alias`
changes only the Bluetooth display name, not the hostname:

```sh
bluetoothctl system-alias "Debian Calli"
bluetoothctl show | grep -E '^\s*(Name|Alias):'
```

`Name` is the controller name; `Alias` is what the phone is actually shown.
Revert with `bluetoothctl reset-alias` (or `system-alias <original name>`).

```sh
bluetoothctl
```

In the interactive shell:

```
power on
agent on
default-agent
scan on
pair AA:BB:CC:DD:EE:FF
trust AA:BB:CC:DD:EE:FF
connect AA:BB:CC:DD:EE:FF
info AA:BB:CC:DD:EE:FF
```

Confirm that `info` lists Hands-Free (HFP) UUIDs. On the phone, enable
**"Calls"** for the paired PC (Android example: Settings → Bluetooth →
Connected devices → gear icon → Calls).

#### iPhone

HFP is a standard profile, so an iPhone can also connect to the PC as a
hands-free device and use `dial` / `answer` / `hangup`. Community
implementations combine an iPhone with PipeWire Telephony (for example
`omarchy-iphone-connect`, `kaller`). No app is needed on the iPhone.

- The iPhone has no "Calls" toggle equivalent to Android's. Once connected over
  HFP, call control works.
- To use contact names and call history, enable
  "Settings → Bluetooth → (i) next to the PC → Sync Contacts". The current
  implementation only shows numbers, so this is optional.
- Apple does not officially support Linux, so nothing is guaranteed. Record
  real-device results in §10.
- A third-party app on iOS cannot place, answer or end cellular calls (CallKit
  is for VoIP, not ordinary phone calls). In other words, **a native iOS
  backend app is impossible**. The HFP approach does not need an app, so it is
  not affected by this limitation.

#### Switching to another phone

If a previously paired phone is still connected, `calli` uses the first Audio
Gateway and may operate the wrong device. Disconnect and unpair the old device
first:

```sh
bluetoothctl disconnect AA:BB:CC:DD:EE:FF
bluetoothctl remove AA:BB:CC:DD:EE:FF
```

Also delete the PC pairing on the phone. Then pair the intended device.
Confirm that `GetModems` returns exactly one entry before starting `calli`.

## 3. Check that the Telephony service is visible

### PipeWire

```sh
pipewire --version
wpctl status
busctl --user tree org.pipewire.Telephony
busctl --user call org.pipewire.Telephony \
  /org/pipewire/Telephony org.ofono.Manager GetModems
```

If `GetModems` returns one or more entries, the phone is visible as an Audio
Gateway. PipeWire returns `a{oa{sv}}` (dictionary) and oFono returns `a(oa{sv})`
(array); `calli` accepts both.

If nothing is returned, check the phone's "Calls" profile and the Bluetooth
connection.

If the service itself is missing (`The name org.pipewire.Telephony was not
provided`, and so on), first check that PipeWire and WirePlumber are running:

```sh
pipewire --version          # 1.4 or newer is required
systemctl --user status pipewire.service wireplumber.service --no-pager
journalctl --user -u wireplumber -b --no-pager | grep -i -E 'telephony|bluez'
```

If you get `pipewire: command not found`, PipeWire is not installed. With
PipeWire older than 1.4 there is no Telephony service. The service is also
absent when `bluez5.telephony-dbus-service = false` or
`bluez5.hfphsp-backend = "ofono"` is configured. Check the configuration:

```sh
grep -R "hfphsp-backend\|telephony-dbus-service" \
  /etc/wireplumber /usr/share/wireplumber 2>/dev/null
```

#### PipeWire runs, but `org.pipewire.Telephony` is missing (TTY / SSH session)

If PipeWire and WirePlumber are `active` but the service name is missing, the
WirePlumber Bluetooth monitor is probably stopped.
`monitor.bluez.seat-monitoring` requires the logind seat to be `active`, but in
a TTY or SSH-only session the seat stays `online`, so the Bluetooth monitor
(and therefore the Telephony service) never starts.

Add the following and restart WirePlumber:

```sh
mkdir -p ~/.config/wireplumber/wireplumber.conf.d
cat > ~/.config/wireplumber/wireplumber.conf.d/50-bluez-no-seat.conf <<'EOF'
wireplumber.profiles = {
  main = {
    monitor.bluez.seat-monitoring = disabled
  }
}
EOF
systemctl --user restart wireplumber.service
```

```sh
busctl --user tree org.pipewire.Telephony
busctl --user call org.pipewire.Telephony \
  /org/pipewire/Telephony org.ofono.Manager GetModems
```

This setting is normally unnecessary on a graphical desktop login.

### oFono

```sh
systemctl status ofono --no-pager
busctl tree org.ofono
busctl call org.ofono / org.ofono.Manager GetModems
```

`ofono` must provide the HFP Handsfree functionality.

## 4. Start

```sh
cargo build --release

# control only
./target/release/phoned --backend hfp

# also use the PC speakers/microphone for the call
./target/release/phoned --backend hfp --audio
```

`--audio` only works with PipeWire. When it is enabled, startup logs
`hfp: HFP call audio activation enabled`.

In another terminal:

```sh
./target/release/phone status
./target/release/phone devices
./target/release/phone watch
```

Confirm that `devices` lists the phone and `status` reports `backend: hfp`.

## 5. Verify control

### Dialing

```sh
./target/release/phone dial +819012345678 --yes
```

`phone watch` should show a transition like:

```
dialing +819012345678 (outgoing)
active  +819012345678 (outgoing)
```

This places a real call, so use a test number or a second device of your own.

> 2026-12-10: verified on an Android 10 device + PipeWire 1.4.2 through
> `dial` → `active` → `hangup` → `ended`. Incoming calls and answering are not
> verified yet.

### Hanging up

```sh
./target/release/phone hangup
```

A `call_ended` event appears and `phone calls` becomes empty.

### Incoming calls and answering

Call the phone and confirm that `phone watch` shows `ringing`.

```sh
./target/release/phone status
./target/release/phone answer
./target/release/phone status
```

After `answer` the call becomes `active`. Hang up with `phone hangup` when done.

The design, expected logs, diagnosis steps and test items for incoming calls are
in `docs/incoming-calls.md`. Follow that procedure for an end-to-end test that
includes audio.

## 6. Listening to audio on the PC speakers/microphone

With `--audio`, when a call becomes `active`, `calli` calls
`org.pipewire.Telephony.AudioGatewayTransport1.Activate` and opens the SCO audio
as PipeWire nodes.

Right after a call starts, the phone may report `active` a little before the SCO
transport accepts activation. `invalid_state` during this window is a normal
transient error; the backend silently retries every 500 ms. Only investigate
with §8 if `hfp: failed to activate HFP call audio` keeps appearing.

To listen and speak through a Windows browser over an SSH tunnel instead of the
PC speakers/microphone, see `docs/network-audio.md`. `phone audio` uses the SCO
nodes directly with `pw-cat`, so it works without `pipewire-audio`.

### 6.1 Moving audio into PipeWire

If PulseAudio owns ALSA, PipeWire never sees the speaker/microphone nodes.
Switch to the PipeWire audio stack first.

```sh
sudo apt install pipewire-audio
systemctl --user disable --now pulseaudio.service pulseaudio.socket
systemctl --user enable --now pipewire-pulse.socket pipewire-pulse.service
systemctl --user restart wireplumber
```

`pipewire-audio` conflicts with `pulseaudio`, so PulseAudio is removed, but
`pipewire-pulse` provides a PulseAudio-compatible server and PulseAudio clients
keep working.

Check:

```sh
LANG=C pactl info | grep 'Server Name'
wpctl status
```

The server name should be `PulseAudio (on PipeWire ...)` and `Sinks` / `Sources`
should be visible.

### 6.2 While a call is active

Start a call, and once it is `active`, in another terminal:

```sh
wpctl status
pw-link -l
```

`bluez_output...` and `bluez_input...` nodes appear and WirePlumber connects
them to the default speaker/microphone. If that does not happen, link the ports
explicitly:

```sh
pw-link -o   # output ports
pw-link -i   # input ports
pw-link <output port> <input port>
```

Node names vary by environment, so check the `pw-link -l` output.

- Speakers cause echo easily; a headset is recommended for testing.
- Call audio is limited to the HFP band (CVSD 8 kHz / mSBC 16 kHz), not music
  quality.

## 7. Expected results

| Action | Expectation |
|---|---|
| `phone status` | `backend: hfp`, `call: none` when idle |
| `phone devices` | exactly one connected phone |
| `phone dial <num> --yes` | a real call, `dialing` → `active` (or `ringing`) |
| incoming call | `ringing` (incoming) in `watch` |
| `phone answer` | becomes `active` |
| `phone hangup` | becomes `ended`, and `calls` is empty |

## 8. Troubleshooting

| Symptom | Check |
|---|---|
| `hfp_unavailable` | Neither PipeWire Telephony nor oFono is visible. See §0 and §3 |
| `pipewire: command not found` | PipeWire is not installed. Run the Debian steps in §0 |
| `no_device` | `GetModems` is empty. Check the phone's "Calls" profile and Bluetooth connection |
| `dbus_error` / `invalid_state` | Conflicting state on the phone. Look at the phone screen |
| `dial_timeout` | `Dial` was accepted but no call appeared. Check the phone screen and `phone status` |
| number is `unknown` | The network did not provide the caller ID. A limitation of the network |
| no audio from the PC | Did you pass `--audio`? Does `wpctl status` list sinks/sources? See §6 |
| `failed to activate HFP call audio` | Is the call `active`? Is PipeWire 1.4+ in use? Check `journalctl --user -u wireplumber -b` |
| PulseAudio is still running | Check the server name with `LANG=C pactl info` and follow §6.1 |
| slow responses | State is polled every 500 ms |

Known limitations:

- only one call at a time (only the first Audio Gateway / call is used)
- held calls are reported as `active`
- with several phones connected, only the first one is used
- state updates use polling, not D-Bus signals
- `--audio` routing assumes PipeWire + WirePlumber (inactive with oFono)
- the sample rate and codec depend on HFP negotiation

## 9. Verifying with software only

To check the backend wiring without hardware, use the fake Telephony service.
By default it replies in PipeWire's dictionary shape (`a{oa{sv}}`).

```sh
dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py &
  ./target/debug/phoned --backend hfp &
  sleep 1
  ./target/debug/phone status
  ./target/debug/phone dial +819012345678 --yes
  sleep 1
  ./target/debug/phone status
  ./target/debug/phone hangup
'
```

To also try the oFono shape (`a(oa{sv})`):

```sh
CALLI_FAKE_OFONO_COMPAT=1 dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py &
  ./target/debug/phoned --backend hfp &
  sleep 1
  ./target/debug/phone devices
  ./target/debug/phone dial +819012345678 --yes
'
```

To simulate an incoming call:

```sh
CALLI_FAKE_INCOMING_SECONDS=5 dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py &
  ./target/debug/phoned --backend hfp &
  sleep 6
  ./target/debug/phone status
  ./target/debug/phone answer
  ./target/debug/phone hangup
'
```

The `--audio` wiring can also be checked with the fake service. If the fake
service logs `fake: transport activated`, the backend successfully called
`AudioGatewayTransport1.Activate`:

```sh
dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py > fake.log 2>&1 &
  ./target/debug/phoned --backend hfp --audio > phoned.log 2>&1 &
  sleep 1
  ./target/debug/phone dial +819012345678 --yes
  sleep 3
  ./target/debug/phone hangup
  cat fake.log
'
```

Requirements: `python3-dbus` and `python3-gi` (PyGObject).

## 10. Verification record

When you verify on real hardware, add the environment and result here. Do not
include MAC addresses, serial numbers or other identifying details.

| Date | PC / distro | PipeWire or oFono | Phone | Result |
|---|---|---|---|---|
| 2026-12-10 | Linux (x86_64) | Fake D-Bus service (PipeWire dictionary shape) | none | control flow OK (no hardware) |
| 2026-12-10 | Linux (x86_64) | Fake D-Bus service (oFono array shape) | none | control flow OK (no hardware) |
| 2026-12-10 | Debian 13 (x86_64) | not installed | not paired | confirmed `org.pipewire.Telephony` is absent |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire 1.4.2 + WirePlumber 0.5.8 (TTY, seat-monitoring disabled) | not paired | Telephony service visible; `GetModems` empty |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire 1.4.2 + WirePlumber 0.5.8 | Android 10 device | `phone devices` / `status` detect `ag1`. Dial (`dial` → `active` → `hangup` → `ended`) OK. `--audio` succeeds after `invalid_state`. Incoming calls, answering and audio routing untested |
| 2026-12-10 | Linux (x86_64) | Fake PipeWire Telephony + `--audio` | none | confirmed `AudioGatewayTransport1.Activate` is called (no real audio) |
