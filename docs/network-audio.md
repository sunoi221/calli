# Network audio (Windows / SSH)

**English** | [日本語](ja/network-audio.md)

An MVP that lets you hear and speak a phone call from a Windows browser over an
SSH tunnel instead of the Debian machine's speakers/microphone.

> **Status: MVP.** A minimal implementation that sends 16 kHz mono PCM over a
> WebSocket. Two-way audio with clear quality has been verified on a real call
> (Android 10 device + Windows browser over an SSH tunnel). Connections are
> protected by a per-start token and an `Origin` check. Opus compression,
> pairing, multiple clients and automatic reconnection are not implemented.

## Architecture

```
Windows browser
  │  http://127.0.0.1:8765/  (HTML + WebSocket)
  │  SSH tunnel -L 8765:127.0.0.1:8765
  ▼
Debian: calli audio
  │  watches call state through phoned's watch
  │  runs pw-cat only while the call is active
  ├─ pw-cat --record ... --target bluez_input.*  ──▶ PCM to the browser
  └─ pw-cat --playback ... --target bluez_output.* ◀── browser microphone PCM
  ▼
PipeWire HFP SCO nodes (activated by phoned --backend hfp --audio)
```

`phoned` activates the HFP SCO transport, and PipeWire creates the
`bluez_input.*` / `bluez_output.*` nodes. `calli audio` reads and writes those
nodes directly with `pw-cat`, so it does not depend on the PC's default
speaker/microphone.

`pw-cat` is started with `--raw`. Without it, the playback side tries to read a
file header from stdin and blocks, never creating the PipeWire stream until the
first PCM arrives (leaving the phone side silent). `calli audio` also writes
silence every 20 ms while no frames arrive from the browser, keeping the stream
and links alive.

## Prerequisites

- PipeWire is running on the Debian side
- `pw-cat` and `pw-dump` are available (they come with `pipewire-bin`)
- the phone is connected over HFP and PipeWire Telephony is visible
- `phoned --backend hfp --audio` is running
- Windows has an OpenSSH client (standard on Windows 10/11) and Chrome, Edge or
  Firefox

`pipewire-audio` is only needed if you also want the PC's local
speakers/microphone. For network audio alone, the HFP SCO nodes are enough.

## Starting

### 0. Build

```sh
cargo build --release
```

The examples below use `target/release/`. If you only have a debug build,
`target/release/phoned` does not exist yet, so do this first.

### 1. Debian: daemon

```sh
./target/release/phoned --backend hfp --audio
```

Confirm the startup log shows something like:

```text
hfp: using org.pipewire.Telephony on the session bus (1 audio gateway(s))
hfp: HFP call audio activation enabled
```

`calli serve --backend hfp --audio` behaves the same way.

### 2. Debian: audio server

In another terminal:

```sh
./target/release/calli audio
```

It listens on `127.0.0.1:8765` by default. To change it:

```sh
./target/release/calli audio --listen 127.0.0.1:9000
```

Startup log:

```text
audio: serving http://127.0.0.1:8765
audio: open http://127.0.0.1:8765/#token=3f9c0d...
audio: from another machine, open the same URL through an SSH tunnel
```

Everything after `#token=` is an access token that changes on every start. Open
that URL in the browser as-is. To pin it, use `--token` or the
`CALLI_AUDIO_TOKEN` environment variable.

### 3. Windows: SSH tunnel

In PowerShell or cmd:

```powershell
ssh -L 8765:127.0.0.1:8765 user@debian-host
```

The left side of `-L` is the Windows port, the right side is the Debian address.
If you changed `calli audio --listen`, change both.

### 4. Windows: browser

Open the URL printed by `calli audio` (including `#token=...`):

```text
http://127.0.0.1:8765/#token=3f9c0d...
```

1. Press "Connect"
2. Allow microphone access
3. Dial from the Debian side

```sh
./target/release/calli dial +819012345678 --yes
```

When the call becomes `active`, `calli audio` logs something like:

```text
audio: recording from bluez_input.AA_BB_CC_DD_EE_FF.headset-audio-gateway
audio: playing to     bluez_output.AA_BB_CC_DD_EE_FF.headset-audio-gateway
audio: bridge started
```

The browser status becomes "in call (audio bridge connected)". The bridge stops
automatically when the call ends.

## Separating from local audio

During a call, WirePlumber automatically connects the SCO nodes to the PC's
default speaker/microphone:

```text
bluez_input (the other party) → PC speakers
PC microphone → bluez_output (to the other party)
```

When using the browser, these two links cause:

- the other party's voice to play on the PC speakers, be picked up by the PC
  microphone and echo back (howling)
- room noise to reach the other party unchanged

The result is noise often described as "standing in a station".
While a call is active, `calli audio` automatically removes links between the
SCO nodes and `alsa_*` devices (re-checking every 2 seconds). The log shows:

```text
audio: detached 2 local audio link(s); use --local-audio to keep them
```

Pass `--local-audio` to also use the PC speakers/microphone at the same time:

```sh
./target/release/calli audio --local-audio
```

## Audio format

| Item | Value |
|---|---|
| Sample rate | 16 kHz |
| Channels | 1 (mono) |
| Sample format | signed 16-bit little-endian |
| Frame length | 20 ms = 320 samples = 640 bytes |
| Transport | WebSocket binary frame |
| Bandwidth (approx.) | about 256 kbit/s per direction (PCM, excluding headers) |

The browser uses an AudioWorklet to convert the microphone to 16 kHz and to
convert received PCM back to the AudioContext rate. The SSH tunnel does not
compress, so watch bandwidth on WAN links.

### Quality and microphone gain

- When downsampling from 48 kHz and similar rates, a 7 kHz low-pass
  (15-tap windowed sinc) is applied first. Without it, content above 8 kHz
  aliases into audible hiss.
- The browser disables `autoGainControl` and `noiseSuppression` (auto gain
  causes clipping and pumping; noise suppression muffles the voice).
- The "mic gain" slider on the page adjusts input gain. Aim for about
  **-18 to -12 dBFS** while speaking. If you see `0 dBFS` or a clipping warning,
  lower the gain.
- The sender keeps a 200 ms jitter buffer and sends received frames in order
  every 20 ms. If network jitter causes dropouts, increase `MAX_QUEUED` in
  `crates/audio/src/bridge.rs` (at the cost of latency).

## Automatic node detection

`calli audio` finds the HFP SCO nodes with `pw-dump`. Node names
`bluez_input` / `bluez_output` decide the direction first:

- `bluez_input...` → the phone's microphone (capture)
- `bluez_output...` → playback to the phone (playback)

`media.class` varies by environment (`Audio/Source` / `Audio/Sink` or
`Stream/Output/Audio` / `Stream/Input/Audio`), so it is only a fallback when the
name is not `bluez_*`. Nodes containing `headset-audio-gateway` are preferred;
A2DP `bluez_input` / `bluez_output` nodes are deprioritized.

If nodes cannot be found during a call, `calli audio` lists the Bluetooth audio
nodes it can see:

```text
audio: waiting for HFP audio nodes: no HFP call audio source found; ...
(Bluetooth audio nodes: bluez_input....0 [Stream/Output/Audio])
```

With several phones connected, or unexpected names, specify the nodes manually
(names vary by environment):

```sh
# check node names with pw-dump during a call
./target/release/calli audio \
  --capture-node bluez_input.AA_BB_CC_DD_EE_FF.0 \
  --playback-node bluez_output.AA_BB_CC_DD_EE_FF.1
```

```sh
pw-dump | grep -E 'node.name|media.class' | grep -iE 'bluez|headset|hfp|sco'
```

## Security

- The default bind address is `127.0.0.1`. It is reachable only through an SSH
  tunnel.
- `/ws` requires a 128-bit token generated at startup (`?token=`) and returns
  401 without it. The page receives the token in the URL fragment
  (`#token=`), so it does not appear in server logs or `Referer` headers.
- `/ws` rejects connections whose `Origin` header does not match the serving
  host (403). This prevents other web sites open in the same browser from
  connecting to `ws://127.0.0.1:8765/ws` to eavesdrop on or inject call audio
  (cross-site WebSocket hijacking).
- Traffic is not encrypted. Do not expose it directly to a LAN with
  `--listen 0.0.0.0:8765` (a warning is printed when binding to anything other
  than loopback).
- Browser-server traffic stays inside the SSH tunnel and relies on SSH's own
  authentication and encryption.
- Only grant microphone access to the `http://127.0.0.1:8765/` page you opened
  yourself.

## Troubleshooting

### `no HFP call audio source found`

- Check that the call is `active`
- Check that `phoned` was started with `--backend hfp --audio`
- If `waiting for HFP audio nodes` keeps appearing:

```sh
wpctl status | sed -n '1,45p'
pw-dump | grep -E 'node.name|media.class' | grep -i bluez
```

SCO nodes may not exist immediately after `Activate`. `calli audio` retries
every 500 ms.

### `failed to start pw-cat`

```sh
which pw-cat
pw-cat --version
```

Check that `pipewire-bin` is installed.

### No sound / microphone does not reach the phone

- Is the browser tab muted?
- Is the page's "mute" enabled?
- Is the volume slider at 0?
- Is the call `active` (`calli status`)?
- Did `calli audio` log `bridge started`?

During a call, run `pw-link -l | grep -A2 pw-cat` and check that the playback
`pw-cat` has an input link to `bluez_output...`. If there is no link, or the
playback `pw-cat` does not appear in `pw-cli ls Client`, an old `calli audio` is
running. Restart it with a binary that supports `--raw`.

### Audio only does not reach the phone

Check that `pw-cat --playback` has `--raw`. Without it, `pw-cat` blocks waiting
for a stdin header and never creates the stream.

### Call audio also comes out of the Debian speakers

`calli audio` removes links between the SCO nodes and `alsa_*` during a call, so
normally the PC stays silent. Audio is only local when `--local-audio` is set.
If you want local audio but hear nothing, check `--local-audio`.

### Howling

Using the PC speakers and microphone at the same time causes howling. Use a
headset. The browser enables `echoCancellation`, but a headset is the real fix.

### `busy: another audio client is already connected`

The MVP supports one client only. Close other tabs or browsers and reconnect.

### High latency

- `pw-cat` is started with `--latency 20ms`
- the browser AudioContext and ring buffers add some latency
- a high SSH RTT adds more
- adjust `--latency` in `crates/audio/src/bridge.rs` if needed

### The browser refuses microphone access

`http://127.0.0.1` is treated as a secure context, so access is normally
allowed. `localhost` also works. Check that you are not using HTTPS or another
hostname.

## Limitations

- PCM is uncompressed, so it uses more bandwidth than Opus
- one client at a time
- authentication is only a per-start token (no pairing)
- no automatic reconnection (press "Connect" again)
- recording, transcription and DTMF are not implemented here
- stability over long sessions (tens of minutes or more) is unverified
- latency depends on SSH RTT and the 200 ms jitter buffer

## Trying without hardware

`scripts/fake-audio/` contains fake `pw-dump` / `pw-cat` scripts and a minimal
WebSocket client. Without hardware or PipeWire SCO nodes you can verify:

- `calli audio` serves the HTML page and upgrades `/ws`
- the bridge starts on `active` and 640-byte PCM frames flow
- browser-equivalent microphone PCM reaches the `pw-cat` playback side
- the bridge stops when the call ends

```sh
chmod +x scripts/fake-audio/pw-cat scripts/fake-audio/pw-dump scripts/fake-audio/ws_client.py
export PATH="$PWD/scripts/fake-audio:$PATH"
export CALLI_SOCKET=/tmp/calli-fake-audio.sock
export CALLI_FAKE_PLAYBACK=/tmp/calli-fake-audio.pcm
export CALLI_AUDIO_TOKEN=test-token   # fixed token (random per start if unset)
rm -f "$CALLI_SOCKET" "$CALLI_FAKE_PLAYBACK"

./target/debug/phoned --backend mock &
./target/debug/calli audio --listen 127.0.0.1:18765 &
sleep 1
./target/debug/calli dial +819012345678 --yes
sleep 2
python3 scripts/fake-audio/ws_client.py 18765 2
./target/debug/calli hangup
```

See `scripts/fake-audio/README.md` for details. Real audio and hardware are
checked with the checklist below.

## Manual checklist

When verifying on real hardware, add the result to the record table in
`docs/PROGRESS.md`.

- [ ] `calli audio` starts and `http://127.0.0.1:8765/` opens
- [ ] the browser can "Connect" and can be granted microphone permission
- [ ] dialing until `active` logs `bridge started`
- [ ] the other party's voice is heard on the Windows speakers/headset
- [ ] Windows microphone audio reaches the other party
- [ ] hanging up logs `bridge stopped` and the next call works again
- [ ] incoming calls (`answer`) work the same way (needs another phone number)

## Verification record

| Date | Environment | What | Result |
|---|---|---|---|
| 2026-12-10 | Linux (x86_64) | mock + `scripts/fake-audio` (fake `pw-dump` / `pw-cat`) + WebSocket client | 640-byte PCM frames flow both ways. HTML and upgrade OK (no real audio) |
| 2026-12-10 | Debian 13 + Android 10 device (HFP) | SCO node detection on a real call | detected `bluez_input....0` / `bluez_output....1` and saw `bridge started` |
| 2026-12-10 | Debian + Android 10 device + Windows browser (SSH) | two-way audio on a real call | the other party's voice was heard in the browser and our voice arrived clearly. `detached 4 local audio link(s)` separated the local path |
