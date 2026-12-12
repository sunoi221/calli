# Incoming calls: design and real-device test plan

**English** | [日本語](ja/incoming-calls.md)

> Status: **design only**. The control flow has been verified with a fake D-Bus
> service, but incoming calls on real hardware are unverified (a second phone
> number is required). This document records what to do once testing is
> possible.

## 1. Scope

- detect an incoming call on the phone with `calli`
- answer it with `calli answer`
- reject it / hang up with `calli hangup`
- after answering, pull HFP audio to the PC (browser) and hold the conversation
- out of scope: auto-answer, multiple simultaneous calls (call waiting) and
  forwarding

## 2. Current implementation status

| Feature | Status |
|---|---|
| Incoming detection (`GetCalls` `incoming` → `Ringing`) | implemented (verified with the fake service) |
| `Direction::Incoming` detection | implemented (inferred from the state name) |
| `call_updated` event for `calli watch` | implemented |
| `calli answer` (`VoiceCall.Answer`) | implemented (verified with the fake service) |
| `calli hangup` rejects a ringing call | implemented (calls `Hangup`; unverified on hardware) |
| HFP audio `Activate` after answering | implemented (verified on hardware for outgoing calls) |
| automatic bridge start in `calli audio` | implemented (verified on hardware for outgoing calls) |
| **incoming calls and answering on hardware** | **unverified** |

How to check with the fake service:

```sh
CALLI_FAKE_INCOMING_SECONDS=5 dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py &
  ./target/debug/phoned --backend hfp &
  sleep 6
  ./target/debug/calli status
  ./target/debug/calli answer
  ./target/debug/calli hangup
'
```

## 3. Flow of an incoming call

```text
the other party calls
  ▼
Android (AG) receives RING / +CLIP
  ▼
PipeWire Telephony creates a call object
  state = "incoming"
  ▼
phoned: GetCalls on each 500 ms Refresh
  state "incoming" → CallState::Ringing
  Direction::Incoming
  ▼
call_updated event to watch subscribers
  ▼
calli answer → VoiceCall.Answer
  ▼
state "active" → CallState::Active
  ▼
phoned --audio: AudioGatewayTransport1.Activate (retried on invalid_state)
  ▼
bluez_input / bluez_output appear in PipeWire
  ▼
calli audio: detects the nodes and starts pw-cat (bridge started)
  ▼
browser: "in call with +81... (audio active)"
```

### State mapping

| PipeWire Telephony | calli | Meaning |
|---|---|---|
| `incoming`, `waiting` | `ringing` | incoming (`waiting` is held / call waiting) |
| `alerting` | `ringing` | alerting the callee |
| `dialing` | `dialing` | dialing |
| `active`, `held` | `active` | in a call |
| `disconnected` | `ended` | finished |

`incoming` / `waiting` imply `Direction::Incoming`; everything else is assumed
to be `Outgoing`.

## 4. Design decisions

### 4.1 Never answer automatically

Incoming calls are always answered with `calli answer`. `calli` is a general
CLI / API, so answering on its own is dangerous (spoofing, accidental answers).
Use cases that want auto-answer should build `watch` → `answer` in an adapter.

### 4.2 No confirmation prompt for `answer`

`dial` requires `--yes` because a wrong call is expensive, but `answer` has a
clear intent ("pick up the ringing phone") and can be undone with `hangup`.
A prompt would cause missed calls, so `answer` stays immediate.

### 4.3 Reject with `hangup`

`VoiceCall.Hangup` also works on a ringing call and stops the incoming call on
the phone. Instead of adding a command, `calli hangup` expresses both "reject"
and "hang up". A `reject` alias (calling the same `Hangup`) can be added later
if an explicit intent is wanted.

### 4.4 One call only

`calls` tracks a single call. A call-waiting call (`waiting`) shows as
`Ringing`, but switching between calls (`SwapCalls`) is not implemented.
`hangup` currently calls `Hangup` on every call.

### 4.5 Audio is pulled in only with `--audio`

With `phoned --backend hfp --audio`, **every call that becomes active** has SCO
activated, regardless of direction. So answering on the handset also moves audio
to the PC. That is convenient when sitting at the PC, but if you answer with the
phone to your ear the audio moves to the PC. A future
`--audio=auto|manual` option could activate only for `calli answer` /
`calli dial`.

### 4.6 Ring tones and notifications are outside the core

`calli` only emits events. Desktop notifications, Slack/Telegram notifications
and browser ring tones are adapter responsibilities.

### 4.7 Post-answer state transition is optimistic

`answer` waits up to 3 seconds for `active` and otherwise optimistically reports
`active` (current implementation). If hardware shows cases where `Answer`
returns but the call never becomes `active`, this should be made strict.

## 5. Optional preparation before test day

Not required. Only if there is spare time, so hardware testing is not blocked.

- [ ] add `calli reject` as an alias of `hangup` (clearer intent)
- [ ] add `--audio=auto|manual` (4.5)
- [ ] log incoming calls in `phoned` (currently only the audio side logs):
      `hfp: incoming call from +81...`
- [ ] link this document from the incoming-call section of
      `docs/hfp-verification.md`
- [ ] decide whether the fake-service incoming test belongs in CI (never use
      real numbers)

## 6. Real-device test procedure (once a second number is available)

### 6.0 Prerequisites

- connected over Android + HFP (`calli devices` lists `ag1`)
- `phoned` and `calli audio` are running
- the Windows browser has `http://127.0.0.1:8765/` open and connected

```sh
# terminal 1
./target/release/phoned --backend hfp --audio

# terminal 2
./target/release/calli audio

# terminal 3 (event monitor)
./target/release/calli watch
```

### 6.1 Detect the incoming call

Call the phone from another number.

Expected:

```text
# calli watch
{"seq":1,"event":"call_updated","data":{"id":"...","number":"+81...","direction":"incoming","state":"ringing",...}}

# calli status
ag1/call1 ringing +81... (incoming)
```

Checks:

- `ringing` appears within **0.5 s** of the call (the polling interval)
- `number` contains the caller's number (empty or hidden when withheld)
- `phoned --audio` does nothing yet (no `Activate` while ringing)

### 6.2 Answer and audio

```sh
./target/release/calli answer
./target/release/calli status   # becomes active
```

Expected logs:

```text
# phoned
hfp: activated HFP call audio        (or "already active")

# calli audio
audio: call state=active number=+81...
audio: recording from bluez_input...
audio: playing to     bluez_output...
audio: bridge started
audio: detached N local audio link(s); ...
```

The browser should show `in call with +81... (audio active)`, two-way
conversation should work, and nothing should come out of the PC speakers
(verifying separation).

### 6.3 Hang up

```sh
./target/release/calli hangup
```

Expected: a `call_ended` event, `bridge stopped`, and the browser returns to
`waiting for an active call`.

### 6.4 Reject (hang up while ringing)

Receive a call, then without answering:

```sh
./target/release/calli hangup
```

Expected: the phone stops ringing and the caller does not get a call.
`call_ended` appears.

### 6.5 Answering on the phone itself

Receive a call and answer on the phone screen (do not use `calli answer`).

Expected: `phoned` detects `active` and `--audio` moves audio to the PC.
`calli audio` logs `bridge started`.

Note: because audio moves to the PC, holding the phone to your ear gives no
sound. This is the known behavior from 4.5. Without `--audio`, audio stays on
the phone.

### 6.6 Missed call

Let the call ring out, or have the caller hang up before answering.

Expected: `call_updated` then `call_ended` (or `ended`), and `calli calls`
becomes empty.

### 6.7 What to record

Add to the record table in `docs/hfp-verification.md` and to §8 here:

- device / Android version / PipeWire and WirePlumber versions (no MAC
  addresses or serial numbers)
- time from calling to detecting `ringing`
- time from `answer` to `active`
- whether `Activate` succeeded on the first try, or how many `invalid_state`
  retries were needed
- audio quality (how the other party sounded)
- how the rejection looked to the caller (busy / continued ringing, and so on)

## 7. Diagnosis

### `ringing` does not appear

```sh
busctl --user call org.pipewire.Telephony /org/pipewire/Telephony/ag1 \
  org.ofono.VoiceCallManager GetCalls
```

- no call here → a problem on the phone or in PipeWire (check the HFP connection)
- a call appears but `calli` does not see it → compare `calli watch` and
  `calli status`

### `answer` returns `no_incoming_call`

- only valid while `ringing`. Check whether the call already ended or was
  answered
- call waiting (`waiting`) appears as `ringing`, but selecting among several
  calls is not supported

### Answered, but no audio

- does `phoned` log `hfp: activated HFP call audio`?
- if `invalid_state` keeps appearing, SCO is not ready yet. If it persists for
  several seconds, check `busctl --user get-property ... State`
- does `calli audio` log `bridge started`?
- if nodes are missing, see the diagnosis section of `docs/network-audio.md`

### The other party cannot hear us / noise

Follow "Quality and microphone gain" and "Separating from local audio" in
`docs/network-audio.md`. In particular, check that no `alsa_*` links remain
(`pw-link -l`).

## 8. Verification record (add to when testing on hardware)

| Date | Device / OS | PipeWire | Incoming detected | answer | Audio | Reject | Notes |
|---|---|---|---|---|---|---|---|
| not yet | | | | | | | |
