# modem backend (AT commands)

**English** | [日本語](ja/backend-modem.md)

`phone serve --backend modem` drives a USB/serial LTE module (Quectel, SIMCom,
Huawei and similar) with standard 3GPP TS 27.007 AT commands.

**Status: experimental.** Verified only against the in-process fake modem (unit
tests) and `scripts/fake-modem.py`. **Not verified on real modem hardware.**

## How it works

| Operation | Command |
|---|---|
| Initialize | `ATE0` (echo off), `AT+CLIP=1`, `AT+CMEE=2` (the last two are best-effort) |
| Dial | `ATD<number>;` (`;` selects a voice call) |
| Answer | `ATA` |
| Hang up | `AT+CHUP` (falls back to `ATH`) |
| DTMF | `AT+VTS=<tone>` (one character at a time) |
| State | poll `AT+CLCC` every 500 ms |
| Device info | `ATI` |

- The `stat` field of `+CLCC: <idx>,<dir>,<stat>,<mode>,...` maps as:
  0/1 → `active`, 2 → `dialing`, 3/4/5 → `ringing`. Calls whose `mode` is not
  voice (0) are ignored.
- Asynchronous notifications such as `RING`, `+CLIP` and `NO CARRIER` when the
  other side hangs up are discarded; state comes from polling `AT+CLCC`.
- Commands are sent one at a time (no interleaving of polling and actions).
- The serial port is configured with
  `stty -F <port> <baud> raw -echo -hupcl` before opening (no extra crate).

### What it cannot do

- **Call audio is not supported.** Modem audio appears over USB Audio or PCM
  depending on the module, and that is not wired up yet.

## Usage

```sh
# the AT port depends on the module (often /dev/ttyUSB2 on Quectel)
./target/debug/phone serve --backend modem --modem-port /dev/ttyUSB2
# change the baud rate
./target/debug/phone serve --backend modem --modem-port /dev/ttyACM0 --modem-baud 9600
# a modem exposed over TCP by ser2net and similar
./target/debug/phone serve --backend modem --modem-port tcp:192.0.2.30:7777
```

`--modem-port` can also be set with the `CALLI_MODEM` environment variable.
Opening a serial port usually requires membership in the `dialout` group. If
ModemManager has claimed the port, stop it or make it ignore that modem.

## Trying it with a fake modem (no hardware)

```sh
python3 scripts/fake-modem.py --listen 127.0.0.1:7777
# another terminal
./target/debug/phone serve --backend modem --modem-port tcp:127.0.0.1:7777
# another terminal
./target/debug/phone dial --yes 0312345678
./target/debug/phone hangup
```

Type `ring 09011112222` into the fake modem's stdin to simulate an incoming
call, and `hangup` to simulate the other side hanging up.

## Real-device verification record

| Date | Modem / firmware | Dial | Hang up | Incoming detection | Answer | Notes |
|---|---|---|---|---|---|---|
| — | not verified | | | | | |
