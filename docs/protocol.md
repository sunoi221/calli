# calli control protocol v2

**English** | [日本語](ja/protocol.md)

Specification of the control plane between `phoned` and clients such as the
`calli` CLI.

- Transport: Unix domain socket, or TCP (`tcp:HOST:PORT`)
  - Unix is the default on Linux; `tcp:127.0.0.1:9765` is the default on
    Windows. The message format is identical.
- Framing: newline-delimited JSON (NDJSON). One line = one JSON object. A
  non-empty line that is not a JSON object is a protocol error: the daemon
  replies with `bad_request` and closes the connection.
- Encoding: UTF-8
- Version: `PROTOCOL_VERSION = 2`

### Changelog

- v2 (2026-12-11): added the `dtmf` command and the error codes `invalid_dtmf`,
  `not_active` and `not_supported`. Existing commands and shapes are unchanged
  from v1 (additive only).
- v1 (2026-12-10): initial version.

> A WebSocket control plane, authentication and pairing are not implemented yet
> (see the roadmap). The TCP transport has no authentication or encryption, so
> keep it on loopback or use an SSH tunnel/VPN. See
> [`windows.md`](windows.md).

## Requests

Each line the client sends executes one command. `id` is an arbitrary integer
chosen by the client and is echoed back in the response.

The daemon never skips a malformed line. If a non-empty line is not a JSON
object, it sends a `bad_request` response and closes the connection. This also
keeps a web page from POSTing to the TCP control port and smuggling a command
in the HTTP request body after the HTTP request line and headers are rejected.

```json
{"id":1,"cmd":"status"}
```

| `cmd` | Extra field | Meaning |
|---|---|---|
| `ping` | - | Liveness check |
| `status` | - | Daemon, backend and current call |
| `devices` | - | Available devices |
| `calls` | - | Call list (at most one today) |
| `dial` | `number` | Place a call |
| `answer` | - | Answer a call |
| `hangup` | - | Hang up |
| `dtmf` | `digits` | Send DTMF tones during a call (v2) |
| `watch` | - | Subscribe to events |

`number` may contain digits, `+`, `*`, `#`, `-`, spaces, `(` and `)` only
(at most 32 characters).

`digits` may contain `0-9`, `*`, `#` and `A-D` (lowercase is accepted and
upper-cased), 1 to 64 characters. It can only be sent while a call is `active`.

```json
{"id":7,"cmd":"dtmf","digits":"1#"}
```

## Responses

Success:

```json
{"id":1,"ok":true,"data":{...}}
```

Failure:

```json
{"id":2,"ok":false,"error":{"code":"busy","message":"another call is already in progress","hint":"hang up the current call first: `calli hangup`"}}
```

Main error codes:

| code | Meaning |
|---|---|
| `bad_request` | Malformed JSON, or the line is too long |
| `invalid_number` | Invalid destination number |
| `busy` | A call is already in progress |
| `no_call` | There is no call |
| `already_active` | The call is already active and cannot be answered |
| `not_implemented` | The backend does not implement this |
| `hfp_unavailable` | Neither PipeWire Telephony nor oFono was found |
| `no_device` | No smartphone is connected |
| `no_incoming_call` | There is no incoming call to answer |
| `invalid_state` | The operation contradicts the phone's state |
| `dial_timeout` | The dial command was accepted but no call appeared |
| `dbus_error` | A D-Bus call failed |
| `protocol_error` | Unexpected reply from the Telephony service |
| `invalid_dtmf` | The DTMF string is invalid (v2) |
| `not_active` | The call is not `active` yet (v2) |
| `not_supported` | The backend does not support this operation (v2, e.g. adb DTMF) |
| `internal` | Internal server error |

Errors detected by the CLI itself (before or after talking to the daemon) use
the same `{"ok": false, "error": { ... }}` envelope, so `--json` always prints
one JSON object:

| code | Meaning |
|---|---|
| `connect_failed` | `phoned` is not reachable (exit code 3) |
| `invalid_endpoint` | `--socket` / `CALLI_SOCKET` is not a valid endpoint |
| `client_error` | Other client-side failure (broken reply, missing confirmation) |

## Data types

### CallInfo

```json
{
  "id": "call-1",
  "number": "+819012345678",
  "direction": "outgoing",
  "state": "dialing",
  "started_at": 1765340000000
}
```

- `direction`: `incoming` | `outgoing`
- `state`: `dialing` | `ringing` | `active` | `ended`
- `started_at`: Unix milliseconds
- `id`: call ID assigned by the backend. `mock` uses `call-1`; `hfp` uses the
  D-Bus object path (for example `/org/pipewire/Telephony/ag0/call0`). Clients
  must treat it as an opaque string.

### `status` data

```json
{
  "daemon_version": "0.1.0-alpha",
  "protocol_version": 2,
  "backend": "mock",
  "call": null
}
```

### `devices` data

```json
{"devices":[{"id":"mock-0","name":"Mock phone (simulated)","backend":"mock","state":"mock"}]}
```

### `calls` data

```json
{"calls":[]}
```

### `dial` / `answer` / `hangup` data

```json
{"call":{ ... CallInfo ... }}
```

### `dtmf` data

```json
{"call":{ ... CallInfo ... },"digits":"1#"}
```

## Events (`watch`)

After sending `watch`, the usual success response is returned first, and then
events stream over the same connection. Events carry a `seq` (a counter that
restarts when the daemon restarts).

```json
{"seq":1,"event":"call_updated","data":{"id":"call-1", ...}}
{"seq":2,"event":"call_ended","data":{"id":"call-1","state":"ended", ...}}
```

- `call_updated`: a call was created or changed state
- `call_ended`: the call ended; it is no longer active afterwards
- Events can be lost on disconnect or delay, so clients must re-fetch a snapshot
  with `status` when they reconnect.

## Open questions

- Whether to use WebSocket / gRPC
- Authentication and pairing scheme
- How to carry call audio (Opus 16 kHz mono / 20 ms) and the `AudioTransport`
