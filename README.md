# calli

**English** | [日本語](README.ja.md)

![Static Badge](https://img.shields.io/badge/github-repo-blue?logo=github)
[![CI](https://github.com/sunoi221/calli/actions/workflows/ci.yml/badge.svg)](https://github.com/sunoi221/calli/actions/workflows/ci.yml)
![Static Badge](https://img.shields.io/badge/license-Apache--2.0-blue)

Control **real phone calls over a mobile number** from a PC: a CLI, a local API,
and any other app or AI agent.

> **Status: early development (MVP)**
> There is a `mock` backend and a Bluetooth HFP control backend (`hfp`).
> `hfp` dials, answers, hangs up and watches call state through PipeWire
> Telephony (or oFono).
> Call audio can be streamed by `calli audio` to a local WebSocket server and
> listened to / spoken into from a browser over an SSH tunnel (16 kHz mono PCM
> MVP; Opus is not implemented).
> `hfp` has been verified on a real Android device for outgoing calls and
> hang-up. Incoming calls, answering and real audio routing are still unverified.
> See `docs/hfp-verification.md` and `docs/network-audio.md` for the procedure.

## Architecture

```
calli CLI ──JSON/Unix socket or TCP──▶ phoned (daemon) ──▶ CallBackend
                                                    ├─ mock    (implemented)
                                                    ├─ hfp     (Bluetooth, experimental)
                                                    ├─ adb     (Android over adb, control only, experimental)
                                                    ├─ modem   (AT-command modem, control only, experimental)
                                                    └─ android (on-device app, not implemented)

browser ──WebSocket/SSH tunnel──▶ calli audio ──pw-cat──▶ HFP SCO nodes
```

- `crates/core`: control protocol types, the `CallBackend` trait, the mock backend
- `crates/backend-hfp`: Bluetooth HFP backend (PipeWire Telephony / oFono, D-Bus)
- `crates/backend-adb`: drives Android with `adb` shell commands (no app required)
- `crates/backend-modem`: drives LTE modules with AT commands
- `crates/audio`: network audio bridge (WebSocket + PCM, `pw-cat`)
- `crates/phoned`: hub daemon (`phoned`)
- `crates/calli-cli`: CLI (`calli`)
- `docs/protocol.md`: control protocol specification
- `docs/hfp-verification.md`: manual HFP verification procedure
- `docs/network-audio.md`: network audio usage and design
- `docs/backend-adb.md` / `docs/backend-modem.md`: adb / modem backends
- `docs/windows.md`: Windows CLI / daemon and TCP control endpoint
- `docs/releases.md`: prebuilt binaries, checksums and build provenance
- `docs/PROGRESS.md`: progress and next steps

## Install (prebuilt binaries)

Alpha binaries are published on
[GitHub Releases](https://github.com/sunoi221/calli/releases) for Linux
(x86_64 / aarch64, static musl) and Windows (x86_64, MSVC). Download the archive
for your platform, verify `SHA256SUMS` and the build provenance, then put
`calli` and `phoned` on your `PATH`:

```sh
tar -xzf calli-*-x86_64-unknown-linux-musl.tar.gz
sudo install -m 755 calli-*-x86_64-unknown-linux-musl/{calli,phoned} /usr/local/bin/
```

See [`docs/releases.md`](docs/releases.md) for the target list, verification
steps and the release process.

## Build

```sh
cargo build
```

## Windows

The control commands work on Windows. The CLI and daemon use the same NDJSON
protocol; on Windows the control endpoint defaults to `tcp:127.0.0.1:9765`
instead of a Unix socket.

```powershell
cargo build --release
.\target\release\phoned.exe --backend adb
.\target\release\calli.exe status
.\target\release\calli.exe dial +819012345678 --yes
```

> Building on Windows needs the MSVC C++ build tools (`link.exe`). If
> `cargo build` reports `linker link.exe not found`, install Visual Studio
> Build Tools with "Desktop development with C++" and reopen the terminal.
> See [`docs/windows.md`](docs/windows.md#building-and-checking).

- `mock` and `adb` (with `adb.exe` in `PATH`) work locally on Windows.
- `modem` works over `tcp:HOST:PORT`; Windows COM ports are not supported yet.
- `hfp` and `calli audio` are Linux-only (D-Bus, PipeWire, `pw-cat`). To use
  them from Windows, run `phoned` on Linux with `--socket tcp:127.0.0.1:9765`
  and forward the port over SSH:

  ```powershell
  ssh -L 9765:127.0.0.1:9765 user@debian-host
  $env:CALLI_SOCKET = "tcp:127.0.0.1:9765"
  .\target\release\calli.exe status
  ```

The control protocol has no authentication yet, so keep TCP on loopback or use a
VPN/SSH tunnel. Details, security notes and verification status:
[`docs/windows.md`](docs/windows.md).

## Quick start (mock)

Start the daemon in terminal 1:

```sh
cargo run -p phoned
# or
cargo run -p calli-cli -- serve
```

Operate it from terminal 2:

```sh
calli status
calli devices
calli dial +819012345678 --yes   # mock auto-answers after 1.5 s
calli watch                      # subscribe to state events
calli dtmf 1#                    # send DTMF during a call (hfp / modem / mock)
calli hangup
calli calls --json
```

With `--json` the output is always one JSON object, including failures:
`{"ok": false, "error": {"code": "connect_failed", ...}}` with exit code 3
when the daemon is not running.

Using the binaries directly:

```sh
./target/debug/phoned
./target/debug/calli status
```

`calli` is the command name. `phone` is still built as a deprecated alias so
existing scripts and adapters keep working.

## Quick start (Bluetooth HFP)

Prerequisites:

- the Linux PC has a Bluetooth adapter
- the phone and the PC are already paired over Bluetooth
- the phone has the PC's "Calls" profile enabled
- **PipeWire 1.4 or newer** + WirePlumber, or oFono, is running

Debian 13 (trixie) ships PipeWire 1.4.2. To try control only while keeping
PulseAudio:

```sh
sudo apt install --no-install-recommends pipewire wireplumber libspa-0.2-bluetooth
systemctl --user daemon-reload
systemctl --user enable --now pipewire.socket wireplumber.service
```

To also hand audio to PipeWire, install `pipewire-audio`
(this replaces PulseAudio; `pipewire-pulse` provides the PulseAudio-compatible
server).

The full procedure is in `docs/hfp-verification.md`. First check that the
service is visible:

```sh
busctl --user tree org.pipewire.Telephony
busctl --user call org.pipewire.Telephony \
  /org/pipewire/Telephony org.ofono.Manager GetModems
```

If it is not there, fall back to oFono (system bus):

```sh
busctl tree org.ofono
```

Start and operate:

```sh
# control only
./target/debug/phoned --backend hfp

# also route call audio to the PC speakers/microphone (requires PipeWire audio)
./target/debug/phoned --backend hfp --audio

./target/debug/calli status
./target/debug/calli devices
./target/debug/calli watch
./target/debug/calli dial +819012345678 --yes
./target/debug/calli hangup
```

Incoming calls on the phone show up in `calli watch`, and `calli answer`
answers them.

> Audio is off by default. With `--audio`, `phoned` opens the PipeWire SCO
> transport when a call becomes `active` and routes audio to the PC
> speakers/microphone (real-device routing is still under verification).
> Outgoing calls and hang-up have been verified on a real Android device.
> Incoming calls and answering have not.

## Network audio (Windows / SSH)

Build in release mode first (otherwise `target/release/...` does not exist):

```sh
cargo build --release
```

On the Debian side, start the daemon with HFP audio enabled and the audio
server:

```sh
# terminal 1: activate the SCO transport
./target/release/phoned --backend hfp --audio

# terminal 2: audio server for the browser
./target/release/calli audio
# to change the address: ./target/release/calli audio --listen 127.0.0.1:8765
```

`calli audio` listens on `127.0.0.1:8765` by default. From Windows, open an SSH
tunnel and load the page in a browser:

```powershell
ssh -L 8765:127.0.0.1:8765 user@debian-host
```

Open the `http://127.0.0.1:8765/#token=...` URL printed by `calli audio`
(the token changes on every start).

Press "Connect", allow the microphone, then dial with
`calli dial ... --yes`. The audio bridge starts automatically when the call
becomes `active`.

- audio format: 16 kHz mono s16le, 20 ms frames, WebSocket binary frames
- the Linux side uses `pw-cat` directly against the HFP `bluez_input` /
  `bluez_output` nodes
- node names are auto-detected from `pw-dump`; if that fails, pass
  `--capture-node` / `--playback-node`
- one client only. Connections require the per-start token, and mismatched
  `Origin` headers are rejected. Traffic is not encrypted, so bind to
  `127.0.0.1` and use an SSH tunnel
- details and troubleshooting: `docs/network-audio.md`

For incoming calls, run `calli answer` when `calli watch` shows `ringing`
(the same audio path is used after answering). Real-device incoming-call
testing needs a second phone number and has not been done yet. Design and
procedure: `docs/incoming-calls.md`.

## Trying HFP without a phone

A fake D-Bus service can exercise the HFP backend without a smartphone
(requires python-dbus and PyGObject):

```sh
dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py &
  ./target/debug/phoned --backend hfp &
  sleep 1
  ./target/debug/calli status
  ./target/debug/calli dial +819012345678 --yes
  sleep 1
  ./target/debug/calli status
  ./target/debug/calli hangup
'
```

Set `CALLI_FAKE_OFONO_COMPAT=1` to emulate oFono's array-shaped replies.
The default is PipeWire's dictionary shape.

## Other backends (adb / modem)

If Bluetooth is not an option, two more backends exist. Both are **control
only** (dial, answer, hang up, watch) and do not carry call audio.
**Neither has been verified on real hardware yet.**

```sh
# drive Android over USB / wireless debugging adb (no app on the device)
./target/debug/calli serve --backend adb [--adb-serial <serial>]

# drive a USB/serial LTE module with AT commands
./target/debug/calli serve --backend modem --modem-port /dev/ttyUSB2
```

A fake `adb` (`scripts/fake-adb/adb`) and a fake modem
(`scripts/fake-modem.py`) let you try both without hardware. See
`docs/backend-adb.md` and `docs/backend-modem.md`.

## Control endpoint

In priority order:

1. `--socket <endpoint>` or the `CALLI_SOCKET` environment variable
2. On Windows: `tcp:127.0.0.1:9765`
3. On Unix: `$XDG_RUNTIME_DIR/calli/phoned.sock`, then
   `/tmp/calli-<uid>/phoned.sock`

A Unix socket path is still the Linux default. `tcp:HOST:PORT` is accepted on
every platform. On Unix the socket directory is created with mode `0700` and the
socket with `0600`.

## Caveats

- `calli dial` can place a real, billable call, so it asks for confirmation by
  default. Non-interactive use requires `--yes`. `mock` never dials for real;
  `hfp` does.
- Call audio (`calli audio`) is a 16 kHz mono PCM MVP. Connections are protected
  by a per-start token and an `Origin` check. Opus, pairing, multiple clients
  and automatic reconnection are not implemented.
- `hfp` has been verified on a real Android device for outgoing calls and
  hang-up. Incoming calls and answering are still unverified. Local audio
  routing with `--audio` is also under verification. See `docs/PROGRESS.md`
  and `docs/hfp-verification.md`.
- On Windows, `hfp` and `calli audio` are not available; use `adb`/`modem` or
  connect to a `phoned` running on Linux. See `docs/windows.md`.

## Adapters (separate projects)

`calli` itself is a general-purpose call CLI / API. Integrations such as MCP,
Telegram, Discord or SIP are not part of the core; they live in separate
projects as examples of using the CLI / API.

- [`calli-mcp`](https://github.com/sunoi221/calli-mcp): a minimal example that
  exposes `calli --json` as MCP tools over stdio
  (`status` / `devices` / `calls` / `dial` / `answer` / `hangup`).
- [`calli-bridge`](https://github.com/sunoi221/calli-bridge): an example that
  bridges `calli audio` into Telegram / Discord voice calls.

Keeping MCP and the CLI in a single project may happen in the future, but it is
**undecided** for now. The core stays a general-purpose CLI and integrations
stay separate.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Contributions in any language are
welcome; issues and pull requests can be written in English or Japanese.

## License

[Apache License 2.0](LICENSE).
