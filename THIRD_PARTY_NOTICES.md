# Third-party notices

`calli` itself is licensed under Apache-2.0 (see `LICENSE`).
It depends on the following open-source Rust crates. All are permissively
licensed and compatible with Apache-2.0.

| Crate | License | Used for |
|---|---|---|
| `anyhow` | MIT OR Apache-2.0 | Error context in the daemon and audio bridge |
| `async-trait` | MIT OR Apache-2.0 | `CallBackend` trait |
| `axum` | MIT | Local HTTP/WebSocket audio server |
| `bytes` | MIT | Binary WebSocket payloads (transitive via axum) |
| `clap` | MIT OR Apache-2.0 | `phone` / `phoned` command line |
| `futures-util` | MIT OR Apache-2.0 | WebSocket test client (dev dependency) |
| `serde` | MIT OR Apache-2.0 | Protocol serialization |
| `serde_json` | MIT OR Apache-2.0 | NDJSON protocol and `pw-dump` parsing |
| `tokio` | MIT | Async runtime and subprocesses |
| `tokio-tungstenite` | MIT | WebSocket test client (dev dependency) |
| `zbus` | MIT | D-Bus access for the HFP backend |

Transitive dependencies are pinned in `Cargo.lock`. Their license metadata can
be inspected with:

```sh
cargo metadata --format-version 1
```

No GPL-only code is linked into the core. GPL-licensed integrations must remain
separate adapters, as required by the project's licensing policy (see `LICENSE`).
