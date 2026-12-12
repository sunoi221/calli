# adb backend (Android, no app required)

**English** | [日本語](ja/backend-adb.md)

`phone serve --backend adb` drives an Android device using **only adb shell
commands**. No app needs to be installed. It works over USB or over the network
(`adb connect` / wireless debugging).

**Status: experimental.** Outgoing calls, state detection and hang-up were
verified on an Android 10 device (see the record table below).
**Incoming calls and answering are unverified.** Key events and `dumpsys` output
vary by model and Android version, so only devices that have actually been
tested are described as supported.

## How it works

| Operation | Command run on the device |
|---|---|
| Dial | `am start -a android.intent.action.CALL -d tel:<number>` |
| Answer | `input keyevent KEYCODE_CALL` |
| Hang up | `input keyevent KEYCODE_ENDCALL` |
| State | poll `dumpsys telephony.registry` every 700 ms |
| Device list | `adb devices -l` |

- State is derived from `mCallState` (0: idle / 1: ringing / 2: off-hook) and,
  when present, `mForegroundCallState` / `mPreciseCallState`
  ("Foreground call state": 3 dialing / 4 alerting / 1 active). Older devices
  without the precise state treat off-hook as `active`.
- The incoming number is read from `mCallIncomingNumber` (often empty on
  Android 12 and newer).
- On dual SIM, the first `Phone Id=N` block that has a call is used.
- Numbers may contain `0-9 * # +` only (to prevent shell injection).

### Relation to Shizuku

Shizuku grants an app the same permissions as the adb `shell` user. The same
command set can therefore be reused later by an on-device agent that runs under
Shizuku (`backend-android`). For now the PC drives adb directly, which keeps the
setup app-free and minimal.

### What it cannot do

- **It cannot handle call audio.** adb cannot capture call audio; use the `hfp`
  backend (Bluetooth) or wait for a future Android app.
- Dialing may stall while the screen is locked or when a SIM-selection dialog
  appears.
- Some devices cannot answer with `KEYCODE_CALL` (you get `answer_failed`).
- **DTMF (`phone dtmf`) is not supported** (`not_supported`). The
  `input keyevent` number keys only arrive while the in-call dial pad is open,
  which is not reliable. Use the `hfp` backend for DTMF.

## Usage

```sh
# enable USB debugging on the device and authorize the PC
adb devices

./target/debug/phone serve --backend adb
# with several devices connected
./target/debug/phone serve --backend adb --adb-serial 0123456789ABCDEF
# point at a specific adb binary
CALLI_ADB=/opt/platform-tools/adb ./target/debug/phone serve --backend adb

# in another terminal
./target/debug/phone devices
./target/debug/phone watch
./target/debug/phone dial 117      # asks for confirmation
./target/debug/phone hangup
```

### Using a phone attached to Windows, controlled from Debian over SSH

You can keep the phone connected by USB to Windows (Android Studio's adb) and
still use `calli` from Debian. Use SSH reverse port forwarding so the adb server
is never exposed to the LAN.

```powershell
# Windows: confirm the phone is visible (the adb server listens on 127.0.0.1:5037)
& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" devices
# forward Debian's 15037 to the Windows adb server and open the SSH connection
ssh -R 15037:127.0.0.1:5037 <user>@<debian>
```

```sh
# Debian
export ANDROID_ADB_SERVER_PORT=15037
adb devices                                  # the phone attached to Windows is visible
./target/debug/phone serve --backend adb
```

- Port 15037 avoids colliding with Debian's own adb (5037).
- Running `adb kill-server` with this variable set stops the Windows adb server.
- Closing SSH closes the forward.
- If another daemon (for example HFP) is already using the default socket, set
  `CALLI_SOCKET=$XDG_RUNTIME_DIR/calli/adb.sock` for both `phone serve` and each
  `phone` command.

For use over the network, enable wireless debugging on the device, or run
`adb tcpip 5555` and `adb connect <device-ip>:5555`, then start the same way.
adb traffic has weak encryption and authentication, so restrict it to a trusted
LAN or VPN.

## Trying it with a fake adb (no device)

```sh
export CALLI_ADB=$PWD/scripts/fake-adb/adb
./target/debug/phone serve --backend adb &
./target/debug/phone dial --yes +81312345678   # becomes active after 1.5 s
./target/debug/phone hangup
scripts/fake-adb/adb ring 09011112222          # simulate an incoming call
./target/debug/phone answer
```

Automated tests: `cargo test -p calli-backend-adb` (requires python3, no device).

## Real-device verification record

| Date | Device / Android | Dial | Hang up | Incoming detection | Answer | Notes |
|---|---|---|---|---|---|---|
| 2026-12-11 | Android 10 device (USB on Windows, controlled from Debian via reverse SSH) | OK (`dial` opens the dialer and places the call) | Probably OK (`ended` after `hangup`; mostly checked on calls the other side did not answer) | unverified | unverified | Detected `ringing` (alerting) → `active` → `ended` for outgoing calls. `dialing` is shorter than the 0.7 s polling interval and was not observed. Fixed a bug where a hand-dialed call was reported as `incoming` |
