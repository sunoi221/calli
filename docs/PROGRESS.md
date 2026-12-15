# Progress

**English** | [日本語](ja/PROGRESS.md)

Last updated: 2026-12-15

Several agents work on this project in parallel, so the current state and the
next tasks are recorded here. Update this file as work progresses.

## Current phase

Phase **2 (MVP)**.
`phoned` + the `calli` CLI + `MockBackend` + `backend-hfp` (control only) are
implemented. **HFP has been verified on a real Android device for outgoing
calls and hang-up** (incoming calls and answering are unverified). Local audio
`Activate` is implemented (real-device routing is unverified). The network audio
MVP (`calli audio` + WebSocket + browser + `pw-cat`) is implemented (E2E-checked
with fake services, and later on a real call).
Besides HFP, the `adb` backend (Android without an app) and the `modem` backend
(AT commands) exist (both control only, checked with a fake adb / fake modem,
not verified on hardware). The Android app backend has not been started.
A native iOS backend is impossible due to OS API restrictions (HFP only).

## What works

- [x] Cargo workspace layout (`core`, `backend-hfp`, `backend-adb`, `backend-modem`, `audio`, `phoned`, `calli-cli`)
- [x] Control protocol v2 (NDJSON over Unix socket / TCP) and type definitions
- [x] `phoned` daemon
  - [x] Unix socket listener (directory 0700 / socket 0600) and TCP listener
  - [x] multiple clients, one task per connection
  - [x] event delivery via `watch` (with `seq`)
  - [x] detection of double starts and stale sockets
  - [x] remove the socket on Ctrl-C
- [x] `CallBackend` trait (replaceable)
- [x] `MockBackend` (dial → auto-answer after 1.5 s, hang up, one call at a time)
- [x] `backend-hfp` (Bluetooth HFP, control only)
  - [x] prefer PipeWire Telephony (`org.pipewire.Telephony`, session bus)
  - [x] fall back to oFono (`org.ofono`, system bus)
  - [x] `GetModems` / `GetCalls` / `Dial` / `Answer` / `Hangup` / `HangupAll`
  - [x] support both PipeWire's dictionary (`a{oa{sv}}`) and oFono's array (`a(oa{sv})`) shapes
  - [x] 500 ms polling turns state changes into events
  - [x] infer call direction, keep call IDs stable
  - [x] serialize re-fetches against concurrent clients
- [x] `backend-adb` (Android over adb, no app, control only) — `docs/backend-adb.md`
  - [x] dial with `am start -a android.intent.action.CALL`, answer/hang up with `input keyevent`
  - [x] poll `dumpsys telephony.registry` (dual SIM, precise state)
  - [x] `--adb-serial`, `CALLI_ADB`
  - [x] fake adb (`scripts/fake-adb/adb`) and automated tests
- [x] `backend-modem` (3GPP AT commands, control only) — `docs/backend-modem.md`
  - [x] `ATD;` / `ATA` / `AT+CHUP` (→`ATH`) / `AT+CLCC` polling / `ATI`
  - [x] serial (configured with `stty`) and `tcp:HOST:PORT`
  - [x] fake modem (`scripts/fake-modem.py`) and in-process fake-modem tests
- [x] shared parts: `CallTracker` (ID allocation, diffing into events),
  `check_dial_number` (injection prevention), `phoned::create_backend`
  (shared backend selection between `phoned` and `calli serve`)
- [x] DTMF with `calli dtmf <digits>` (`dtmf` command in protocol v2)
  - [x] hfp: `VoiceCallManager.SendTones` (confirmed exposed by PipeWire 1.4.2)
  - [x] modem: `AT+VTS=<tone>`, mock: succeeds only while active, adb: `not_supported`
- [x] `calli` CLI
  - [x] `serve --backend mock|hfp|adb|modem` / `status` / `devices` / `calls` / `dial` / `answer` / `hangup` / `watch` / `audio`
  - [x] `--json` output
  - [x] confirmation prompt before dialing (`--yes` required when non-interactive)
- [x] Windows support for the control plane (`docs/windows.md`)
  - [x] `calli` / `phoned` type-check and pass clippy for
    `x86_64-pc-windows-gnu`
  - [x] `tcp:HOST:PORT` control endpoint on every platform; the Windows
    default is `tcp:127.0.0.1:9765`
  - [x] `--socket` / `CALLI_SOCKET` accept a TCP endpoint
  - [x] the mock and adb backends are verified on Windows; modem-over-TCP
    shares the Linux code path but has not been run on Windows yet; hfp /
    `calli audio` remain Linux-only
- [x] `calli-audio` (network audio MVP)
  - [x] `calli audio` serves HTML + WebSocket on `127.0.0.1:8765`
  - [x] two-way 16 kHz mono s16le / 20 ms PCM
  - [x] browser AudioWorklet (microphone capture, playback, simple resampling)
  - [x] `phoned`'s `watch` drives the bridge only while `active`
  - [x] auto-detect HFP `bluez_input` / `bluez_output` from `pw-dump`
  - [x] start `pw-cat` as a child process and read/write the SCO nodes directly
  - [x] manual `--capture-node` / `--playback-node`
- [x] fake D-Bus service for HFP without hardware (`scripts/fake-telephony.py`)
- [x] fake `pw-dump` / `pw-cat` for network audio without hardware (`scripts/fake-audio/`)
- [x] E2E tests (`crates/phoned/tests/e2e.rs`, mock only, no hardware)
- [x] documentation (`docs/protocol.md`, `docs/hfp-verification.md`, `docs/network-audio.md`)
- [x] Apache-2.0 license (`LICENSE`, `Cargo.toml`)

## Releases

- [x] workspace version `0.1.0-alpha` (tag `v0.1.0-alpha`)
- [x] tag-triggered release workflow (`.github/workflows/release.yml`)
  - [x] Linux x86_64 / aarch64, static musl (`.tar.gz`)
  - [x] Windows x86_64, MSVC (`.zip`)
  - [x] `SHA256SUMS` and signed SLSA build provenance (`actions/attest`)
  - [x] tag / `Cargo.toml` version check
- [x] release notes: `docs/releases.md`

## Scope

`calli` itself is a general-purpose call CLI / API. Integrations such as
Telegram, Discord, MCP or SIP are not part of the core; they are separate
projects or examples under `adapters/`.

Existing separate example projects:

- `calli-mcp`: a minimal server that exposes `calli --json` as MCP tools over
  stdio. It does not depend on calli's crates or control protocol; it only
  invokes the CLI.
- `calli-bridge`: bridges `calli audio`'s WebSocket into Telegram / Discord
  voice calls.

Whether MCP and the CLI will be merged into one project is **undecided**. For
now the core stays a general-purpose CLI and MCP stays separate.

## Not done yet

- [x] **HFP connection, dialing and hang-up on hardware** — verified with an Android 10 device + PipeWire 1.4.2
- [ ] **HFP incoming calls and answering on hardware** — needs another phone number
- [ ] `backend-android` (Kotlin app, InCallService, Shizuku, call audio)
- [x] `backend-adb` dialing and state detection on hardware (Android 10)
- [ ] `backend-adb` reliable hang-up on hardware (ending an answered call from the CLI)
- [ ] `backend-adb` incoming detection and answering on hardware (needs a second number)
- [ ] `backend-modem` hardware verification and call audio (USB Audio / PCM)
- [x] run the Windows binaries (`calli.exe` / `phoned.exe`) on a real Windows
      machine; `adb` control was verified there (see the verification table)
- [ ] Windows serial `COM` ports for `backend-modem` (TCP works)
- [ ] drive a Linux `phoned` from Windows over an SSH tunnel (mock, then hfp)
- [ ] run `backend-modem` over TCP (`tcp:HOST:PORT`) on Windows itself
- [ ] authentication for a non-loopback TCP control endpoint
- [x] HFP audio transport `Activate` (`--audio`)
- [ ] HFP audio routing on hardware (PC speakers/microphone)
- [x] network audio MVP (WebSocket + 16 kHz mono PCM + `pw-cat`)
- [ ] real-call network audio (send and receive from a Windows browser)
- [ ] Opus and the `AudioTransport` trait
- [x] WebSocket token authentication and `Origin` check (cross-site WebSocket hijacking protection)
- [ ] WebSocket pairing and multiple clients
- [ ] D-Bus signal subscription (currently 500 ms polling)
- [ ] PipeWire virtual audio device
- [ ] recording and transcription
- [ ] merge the MCP adapter into the core
      (the `calli-mcp` example is implemented separately: stdio, status/devices/calls/dial/answer/hangup)
- [ ] SIP adapter
- [ ] merge the Telegram / Discord adapters into the core
      (the `calli-bridge` example is implemented separately)
- [ ] simulate incoming calls with the mock backend

## Verification record

| Date | Environment | What | Result |
|---|---|---|---|
| 2026-12-10 | Linux (x86_64), Rust 1.100.1 | `cargo test` / CLI against mock | OK (no hardware) |
| 2026-12-10 | Linux (x86_64) | fake PipeWire Telephony (dictionary) with `dial` / `hangup` / incoming / `answer` / `watch` | OK (fake service) |
| 2026-12-10 | Linux (x86_64) | fake PipeWire Telephony (oFono array shape), same operations | OK (fake service) |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire/WirePlumber not installed, Bluetooth adapter only | no `org.pipewire.Telephony` |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire 1.4.2 + WirePlumber 0.5.8, TTY session | Telephony service visible after disabling `seat-monitoring`. `GetModems` empty (not paired) |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire 1.4.2 + Android 10 device (HFP) | `calli devices` / `status` detect `ag1`. Dial (`dial` → `active` → `hangup` → `ended`) OK. Incoming calls and answering untested |
| 2026-12-10 | Linux (x86_64) | fake PipeWire Telephony + `--audio` | confirmed `AudioGatewayTransport1.Activate` is called (fake service, no real audio). Also confirmed `invalid_state` retry |
| 2026-12-10 | Debian 13 (x86_64) | Android 10 device + PipeWire 1.4.2, `--audio` | `Activate` succeeded after the initial `invalid_state`. Audio routing unverified |
| 2026-12-10 | Debian 13 (x86_64) | Android 10 device, `calli audio` | detected `bluez_input....0` / `bluez_output....1` during a call and logged `bridge started`. Browser send/receive unverified |
| 2026-12-10 | Debian 13 (x86_64) | `pw-cat --raw --playback` | confirmed the stream is created and linked immediately even without data (without `--raw` it blocks waiting on stdin) |
| 2026-12-10 | Debian 13 + Android 10 device, `calli audio` | real call | browser voice reached the other party. Quality was described as "like a walkie-talkie" (clipping, aliasing noise, dropped frames) |
| 2026-12-10 | Debian 13 + Android 10 device, `calli audio` | real call | voice arrived but was described as "noise like standing in a station". Diagnosed as howling/room noise from automatic SCO ↔ ALSA links; `calli audio` now detaches them |
| 2026-12-10 | Debian 13 + Android 10 device + Windows browser | real call | after `detached 4 local audio link(s)`, both directions were clear. Network audio MVP verified on hardware |
| 2026-12-10 | Linux (x86_64) | null sink + `parec` + WebSocket tone | 660 Hz reached the sink at full level and in order (`playback fed 192 client frames / 4.0s`) |
| 2026-12-10 | Linux (x86_64) | AudioWorklet offline check (Node) | from 48k/44.1k/16k input, produced 50 frames/s, preserved 1 kHz, attenuated 12 kHz to 1.2%, and did not saturate int16 at 4x gain |
| 2026-12-10 | Linux (x86_64) | mock + `scripts/fake-audio` (fake `pw-dump` / `pw-cat`) + WebSocket client | `calli audio` forwarded 640-byte (20 ms) PCM both ways. HTML and WebSocket upgrade OK (no real audio) |
| 2026-12-10 | Linux (x86_64) | separate `calli-mcp` project + mock daemon | `calli_status` / `calli_dial` / `calli_hangup` worked over MCP stdio. The mock call went `dialing` → `active` → `ended` (no hardware) |
| 2026-12-11 | Linux (x86_64) | `calli serve --backend adb` + fake adb | `devices` / `dial` → `dialing` → `active` / `hangup` / incoming `ring` → `answer` / `watch` worked. `117;reboot` was rejected (no hardware) |
| 2026-12-11 | Linux (x86_64) | `calli serve --backend modem` + `scripts/fake-modem.py` (TCP) | `devices` / dial / hang up / incoming → answer / remote hang-up (`NO CARRIER`) → `ended` worked (no hardware) |
| 2026-12-11 | Debian 13 + Android 10 device (USB on Windows, adb forwarded with `ssh -R 15037:127.0.0.1:5037`) | `calli serve --backend adb` on hardware | `devices` detected the phone. `dumpsys` output matched expectations (added to tests). `dial` placed a call and `ringing` → `active` → `ended` was detected. Hang-up is "probably OK". Fixed a bug where a hand-dialed call was reported as `incoming`. Incoming untested |
| 2026-12-11 | Linux (x86_64) | `calli dtmf` with mock / fake modem / fake adb / fake PipeWire Telephony | mock, modem (`AT+VTS` 1/2/#) and hfp (`SendTones 5#`) sent tones; adb returned `not_supported`; invalid characters and inactive calls returned errors (no hardware) |
| 2026-12-12 | Linux (x86_64), Rust 1.100.1 | Windows target `x86_64-pc-windows-gnu`: `cargo check --workspace`, `cargo clippy --workspace --all-targets -- -D warnings` | OK (type-check only, not run on Windows) |
| 2026-12-12 | Linux (x86_64) | `phoned --socket tcp:127.0.0.1:19765` + `calli` over TCP with the mock backend | `status` / `dial` → `dialing` / `hangup` → `ended` worked; the duplicate-daemon probe reported the running backend (no hardware) |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 + Android device over adb | `phoned.exe` / `calli.exe` on real Windows | build OK after installing the MSVC build tools. `status` / `devices` / `dial` / `hangup` over the default `tcp:127.0.0.1:9765` endpoint worked against a real phone |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 | `cargo test --workspace` on real Windows | found two platform bugs, both fixed: audio token generation assumed `/dev/urandom`, and the `fake_adb` cases tried to execute a POSIX Python script (now ignored on Windows) |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 | mock backend: default endpoint, `watch`, `dtmf`, `--json`, `CALLI_SOCKET` / `--socket`, loopback-only listen, Ctrl-C restart | `status` / `calls` / `devices` / `dial` / `dtmf` / `hangup` / `watch` OK. `--socket` beats `CALLI_SOCKET`. The listener is `127.0.0.1:9765` only. Ctrl-C shuts down cleanly and the port can be reused. A stopped daemon exits with code 3, and `--json` prints `{"ok": false, "error": {"code": "connect_failed", ...}}`. |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 | `calli serve` and the deprecated `phone` alias | `calli.exe serve --backend mock --socket tcp:127.0.0.1:9766` served the daemon on its own port, and both `calli.exe --socket ... status` and `phone.exe --socket ... status` reported `phoned 0.1.0 (protocol 2)` / `backend: mock` |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 | bind conflicts on the same endpoint | a second `phoned` reports `another phoned is already running on tcp:127.0.0.1:9765 (backend: mock)`, and a port held by another program reports `cannot bind tcp:127.0.0.1:9765: the address is already in use`, so the two cases are told apart |
| 2026-12-14 | GitHub Actions (ubuntu-latest, windows-latest) | `v0.1.0-alpha` tag: `release.yml` | all three targets built and published. Downloaded `SHA256SUMS` matched every archive, and `gh attestation verify` succeeded for every archive and `SHA256SUMS`. The first Windows zip has an extra `dist/` directory level (packaging fixed for later releases) |
| 2026-12-15 | Debian (x86_64) + Android 10 device (HFP) | separate `calli-mcp` project from Claude Code | `calli_dial` placed a real call to a test number. Incoming calls, answering and call audio through MCP are untested |

**HFP connection, outgoing calls and hang-up have been verified on a real
Android 10 device. Incoming calls and answering have not been verified yet.**
After verifying incoming calls, update the record table in
`docs/hfp-verification.md` as well.

## Suggested next steps

1. ~~Install PipeWire/WirePlumber on Debian 13 and make `org.pipewire.Telephony` appear~~ (done; TTY sessions need `seat-monitoring` disabled)
2. ~~Pair a smartphone and confirm the Audio Gateway appears in `GetModems`~~ (done)
3. ~~Implement the network audio MVP (`calli audio` + WebSocket + `pw-cat`)~~ (done; E2E-checked with fakes)
4. ~~Run `phoned --backend hfp --audio` + `calli audio` on hardware and verify
   send/receive from a Windows browser (SSH tunnel)~~ (done; clear two-way audio)
5. Verify incoming calls, answering and audio on hardware with
   `docs/incoming-calls.md` (needs a second phone number)
6. Apply differences found on hardware to `backend-hfp` / `audio`
7. Replace polling with D-Bus signal subscription if needed
8. Consider Opus, pairing, multiple clients and WebRTC
9. Verify `calli dtmf` on real HFP hardware (call an automated switchboard and
   press digits; rebuild the release `phoned` and restart it)
10. Remaining adb backend work: confirm `calli hangup` ends an answered call,
    and verify incoming calls / `calli answer` (needs a second phone number)
11. Review feedback from the separate `calli-mcp` project and decide on event
    notifications, audio, and whether to merge it into the core (undecided)

## Known limitations

- one call at a time (by design)
- control only by default. `--audio` implements HFP audio `Activate`, but
  real-device routing is under verification
- `calli audio` depends on the SCO nodes activated by
  `phoned --backend hfp --audio`; no audio flows until the call is `active`
- `calli audio` supports one client only, authentication is a per-start token
  only, and PCM is uncompressed (about 256 kbit/s per direction). It assumes
  binding to `127.0.0.1` plus an SSH tunnel
- real-call network audio (send/receive from a Windows browser) is still
  unverified
- on Windows the control commands work, but `hfp` and `calli audio` do not.
  `adb` control is verified on real Windows; the remaining checks are listed in
  `docs/windows.md`
- HFP "held" calls are shown as `active`
- with several phones connected, only the first Audio Gateway is used
- HFP state updates poll every 500 ms
- `seq` restarts at 1 when the daemon restarts
- clients are responsible for re-syncing (`status`) when they miss events
- `scripts/fake-telephony.py` is a development tool and needs
  `python3-dbus` and PyGObject
