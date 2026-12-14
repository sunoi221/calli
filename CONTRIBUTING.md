# Contributing to calli

**English** | [日本語](CONTRIBUTING.ja.md)

Thanks for taking a look at calli. This document explains how to get set up, how
changes are reviewed, and the policies that keep the project safe to use with a
real phone.

Issues and pull requests are welcome in **English or Japanese**. English is the
primary language for code, commit messages and documentation; Japanese
translations are maintained alongside.

## Before you start

- Read the [design principles](README.md#architecture) and the
  [protocol specification](docs/protocol.md).
- For larger changes (a new backend, a protocol change, a new dependency, or
  anything that touches call audio), open an issue and describe the plan first.
  A short design note avoids a lot of rework.
- Be explicit about what you have verified on real hardware and what you have
  only tested with mocks. Do not claim support for a device or feature you have
  not run.

## Pull requests

`main` is maintained by the project maintainer. **Please do not push to `main`
directly; open a pull request instead.**

1. Fork the repository (or, if you have write access, create a topic branch from
   `main`): `git switch -c <type>/<short-description>`.
2. Keep the branch focused on one purpose and commit in small steps.
3. Run the checks locally: `cargo fmt --check`,
   `cargo clippy -- -D warnings`, `cargo test --workspace`. CI runs the same
   checks on Linux and Windows for every pull request.
4. Push the branch and open a pull request against `main`:
   `gh pr create --fill` (or use the web UI).
5. In the PR description, include:
   - what you changed and why
   - what you verified, and what you could not verify (especially real hardware)
   - the linked issue, if any
   - any protocol, migration, privacy or licensing impact
6. A maintainer reviews and merges. Please do not merge your own PR; update the
   branch if review asks for changes.
7. After merge, delete the branch and refresh `main`.

Small PRs are much easier to review. If a change spans several repositories
(`calli` and an adapter), open one PR per repository and cross-link them.

## Development setup

### PC daemon and CLI (Rust)

Requirements: Rust 1.8x or newer (stable), and for HFP work PipeWire 1.4+ with
WirePlumber, or oFono.

```sh
git clone https://github.com/sunoi221/calli
cd calli
cargo build
cargo test
```

Run the daemon with the mock backend while developing:

```sh
cargo run -p phoned
cargo run -p calli-cli -- status
```

Fake services let you work without hardware:

- `scripts/fake-telephony.py`: fake D-Bus Telephony service (python-dbus, PyGObject)
- `scripts/fake-adb/adb`: fake `adb` for the adb backend
- `scripts/fake-modem.py`: fake AT modem
- `scripts/fake-audio/`: fake `pw-dump` / `pw-cat` for the audio bridge

### Adapters (Python)

`calli-mcp` and `calli-bridge` are separate repositories. See their own
CONTRIBUTING notes and READMEs.

## Code style

- Rust: `cargo fmt` and `cargo clippy -- -D warnings` must pass.
  Avoid `unwrap()` outside tests and initialization.
- Public APIs and protocol types need doc comments.
- Keep each commit focused on one purpose, with a message that explains why.
- Comments and identifiers in code are in English.

## Tests

- Unit tests must run without a real phone; backends should be mockable.
- Tests that need real hardware belong in `docs/`, as manual procedures, and
  must not be mixed into the automated suite.
- **Never place a real phone number in a test, and never run tests that dial
  real numbers in CI.** Use reserved/fictional numbers such as `+819012345678`.
- When you touch the protocol, update both `PROTOCOL_VERSION` and
  `docs/protocol.md` (and its Japanese translation) in the same change.

## Documentation

- English is the primary language. Each English document has a Japanese
  counterpart (`*.ja.md` or `docs/ja/*.md`); keep both in sync.
- When you record a real-device verification result, describe the platform and
  version, not personally identifying details. Do **not** commit MAC addresses,
  device serial numbers, IMEIs, phone numbers, Bluetooth addresses or other
  identifying information. Use placeholders such as `AA:BB:CC:DD:EE:FF`.
- Prefer reproducible commands and expected output over screenshots.

## Licensing

- The project is licensed under Apache-2.0. By contributing you agree that your
  contribution is provided under the same license.
- Do not copy code with an unclear license. If you bring in third-party code,
  check license compatibility and record it in `THIRD_PARTY_NOTICES.md`.
- GPL-only dependencies must stay in separate adapters, never in the core.

## Safety

`calli` controls a real phone line. Please:

- never commit credentials, session files, tokens or personal data;
- keep the default bind addresses loopback-only;
- treat dialing, recording and auto-answering as operations that need explicit
  user consent.
