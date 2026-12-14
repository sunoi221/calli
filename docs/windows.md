# Windows

**English** | [日本語](ja/windows.md)

The calli control commands work on Windows. `phoned` and the `calli` CLI use
the same NDJSON control protocol as on Linux; only the transport differs. On
Windows the default control endpoint is `tcp:127.0.0.1:9765` instead of a Unix
domain socket.

> **Verification status**
> Verified on Windows 10 with Rust 1.100.1: build, `cargo test --workspace`,
> the mock backend end to end (including `dtmf` and `watch`), `--json`,
> `--socket` / `CALLI_SOCKET`, a loopback-only listener, Ctrl-C restart, the
> error paths, `calli serve`, and the `phone` alias. `adb` control was verified
> on a real phone. Still unverified: driving a Linux `phoned` over SSH, the
> modem backend over TCP, and incoming calls / HFP audio (hardware). See the
> verification table in `PROGRESS.md`.

## What works on Windows

| Feature | Windows |
|---|---|
| `calli status` / `devices` / `calls` / `dial` / `answer` / `hangup` / `dtmf` / `watch` | yes |
| `phoned` with `--backend mock` | yes |
| `phoned` with `--backend adb` | yes, with `adb.exe` in `PATH` |
| `phoned` with `--backend modem --modem-port tcp:HOST:PORT` | yes (same code path as Linux; not yet exercised on Windows) |
| `phoned` with `--backend modem --modem-port COM3` | not yet (serial `stty` setup is POSIX only) |
| `phoned` with `--backend hfp` | no (needs Linux D-Bus + PipeWire/oFono) |
| `calli audio` | no (uses `pw-cat` and PipeWire; run it on Linux) |

The Windows browser can still listen to a call: run `calli audio` on Linux and
open the printed URL through an SSH tunnel, as described in
[network-audio.md](network-audio.md).

## Endpoint

In priority order:

1. `--socket <endpoint>` or the `CALLI_SOCKET` environment variable
2. On Windows: `tcp:127.0.0.1:9765`
3. On Unix: `$XDG_RUNTIME_DIR/calli/phoned.sock`, then
   `/tmp/calli-<uid>/phoned.sock`

`tcp:HOST:PORT` is accepted on every platform. A Unix socket path remains the
default on Linux.

Both `calli` and `phoned` read `CALLI_SOCKET`, so set it once and they agree:

```powershell
# PowerShell
$env:CALLI_SOCKET = "tcp:127.0.0.1:9765"
phoned --backend mock      # listens on 9765
calli status               # connects to 9765
```

```bat
:: cmd.exe
set CALLI_SOCKET=tcp:127.0.0.1:9765
phoned --backend mock
calli status
```

If the daemon logs a different port than the CLI tries, check this variable
first: `--socket` beats `CALLI_SOCKET`, and `CALLI_SOCKET` beats the default.

## Run everything on Windows

`adb` is the most useful backend here: control works over USB or wireless
debugging without installing an app on the phone, and `adb.exe` already runs on
Windows.

```powershell
cargo build --release

# terminal 1
.\target\release\phoned.exe --backend adb

# terminal 2
.\target\release\calli.exe status
.\target\release\calli.exe devices
.\target\release\calli.exe dial +819012345678 --yes
.\target\release\calli.exe hangup
```

Use `--adb-serial <serial>` (or `CALLI_ADB`) to select a phone when several are
connected. The modem backend also works if the modem is reachable over TCP:

```powershell
.\target\release\phoned.exe --backend modem --modem-port tcp:127.0.0.1:7777
```

## Use a Linux `phoned` from Windows

This is the way to keep the `hfp` backend (Bluetooth) and `calli audio` while
operating them from Windows.

On Linux, make `phoned` listen on a loopback TCP port:

```sh
./target/release/phoned --backend hfp --audio --socket tcp:127.0.0.1:9765
# or
./target/release/calli serve --backend hfp --audio --socket tcp:127.0.0.1:9765
```

On Windows, forward that port over SSH (OpenSSH is standard on Windows 10/11):

```powershell
ssh -L 9765:127.0.0.1:9765 user@debian-host
```

If you also run `calli audio` on the Linux side, give it the same endpoint so it
can watch the daemon:

```sh
CALLI_SOCKET=tcp:127.0.0.1:9765 ./target/release/calli audio
```

Then point the CLI at the forwarded port:

```powershell
$env:CALLI_SOCKET = "tcp:127.0.0.1:9765"
.\target\release\calli.exe status
.\target\release\calli.exe watch
```

On a VPN or trusted LAN you can skip SSH and bind `phoned` to the VPN address,
for example `--socket tcp:192.0.2.10:9765`, then use
`calli --socket tcp:192.0.2.10:9765 status` from Windows.

## Security

The control protocol has **no authentication and no encryption yet**. Anyone
who can reach the TCP port can dial, answer, and hang up. Therefore:

- the Windows default binds to `127.0.0.1` only;
- `phoned` prints a warning when the TCP endpoint is not loopback;
- prefer loopback plus an SSH tunnel, or a VPN with a firewall;
- do not expose port 9765 to the internet.

The NDJSON parser fails closed: a non-JSON line gets a `bad_request` response
and the connection is closed. In particular, a web page cannot make a
cross-origin POST to the TCP port and have a JSON command in the HTTP body
executed after the HTTP request line and headers are rejected. This does not
replace authentication; a process that can speak the protocol directly can
still control calls.

Pairing, authentication, and an encrypted remote control plane are future work
(see the roadmap in the README).

## Building and checking

### Prerequisites: MSVC build tools

Rust's default Windows target (`x86_64-pc-windows-msvc`) needs the Microsoft
C++ build tools. Installing Rust or VS Code alone is not enough. Install
[Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
and select **Desktop development with C++** (including the Windows 10/11 SDK).

Or install it with winget:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

Then open a **new** PowerShell window and run:

```powershell
rustup show          # should show x86_64-pc-windows-msvc
cargo build --release
cargo test --workspace
```

`cargo test` reports a few Windows-specific results, all expected:

- The `fake_adb` cases are **ignored**: `scripts/fake-adb/adb` is a Python
  script without an extension, which Windows cannot execute. Test the adb
  backend against a real phone instead (`--backend adb`).
- The audio server's token test asserts that token generation is unsupported
  off Unix, because `calli audio` needs PipeWire.

### `error: linker link.exe not found`

This means the MSVC build tools are missing, or the current terminal cannot see
them yet. Install Build Tools as described above and reopen the terminal. If
`phoned.exe` is then reported as not found, that is only because the earlier
build failed; fix the linker first.

The MSVC target is the recommended setup. If you intentionally use the GNU
target, install MinGW-w64 and select `stable-x86_64-pc-windows-gnu` instead.

### Mojibake in piped output

`calli` writes UTF-8. Windows PowerShell 5.1 decodes a native program's output
with the console code page (for example CP932), so a localized Windows error
such as "対象のコンピューターによって拒否されたため…" shows up as garbage when
you pipe the output:

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
calli status --json | ConvertFrom-Json
```

PowerShell 7 and `chcp 65001` behave the same way. Error fields themselves are
still valid JSON; only the human-readable OS message is affected.

### `cannot bind tcp:127.0.0.1:9765: the address is already in use`

Something else holds the port. Find it and decide whether it is a leftover
`phoned` or an unrelated program:

```powershell
Get-NetTCPConnection -LocalPort 9765 -State Listen |
  Select-Object LocalAddress, @{n='PID';e={$_.OwningProcess}},
    @{n='Process';e={(Get-Process -Id $_.OwningProcess).ProcessName}}
```

A `powershell` process means a `TcpListener` left over from a test: run
`$listener.Stop()` in the window that created it, or close that window. For
anything else, stop the program or pick another port with
`--socket tcp:127.0.0.1:9766`.

From another platform, the Windows build can be type-checked with:

```sh
rustup target add x86_64-pc-windows-gnu
cargo check --workspace --target x86_64-pc-windows-gnu
```
