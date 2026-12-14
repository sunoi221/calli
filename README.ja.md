# calli

[English](README.md) | **日本語**

スマートフォンの**実際の電話番号による通話**を、PC の CLI・他アプリ・AI エージェントから操作するためのツールです。

> **現在の状態: 開発初期 (MVP)**
> `mock` バックエンドと、Bluetooth HFP の制御バックエンド (`hfp`) があります。
> `hfp` は PipeWire Telephony（または oFono）経由で発信・応答・切断・状態監視を行います。
> 通話音声は `calli audio` でローカルの WebSocket サーバに流し、SSH トンネル経由の
> ブラウザ（Windows など）で聞き話せます（16 kHz mono PCM の MVP、Opus は未対応）。
> `hfp` は Android 実機で発信・切断まで確認済みで、着信・応答・実音声はまだ検証していません。
> 手順は `docs/ja/hfp-verification.md` と `docs/ja/network-audio.md` を参照してください。

## 構成

```
calli CLI ──JSON/Unix socket または TCP──▶ phoned (デーモン) ──▶ CallBackend
                                                      ├─ mock (実装済み)
                                                      ├─ hfp  (Bluetooth・実験的)
                                                      ├─ adb  (Android を adb で操作・制御のみ・実験的)
                                                      ├─ modem (AT コマンドのモデム・制御のみ・実験的)
                                                      └─ android (アプリ方式・未実装)

ブラウザ ──WebSocket/SSHトンネル──▶ calli audio ──pw-cat──▶ HFP SCOノード
```

- `crates/core`: 制御プロトコル型、`CallBackend` トレイト、モックバックエンド
- `crates/backend-hfp`: Bluetooth HFP バックエンド（PipeWire Telephony / oFono、D-Bus）
- `crates/backend-adb`: Android を adb のシェルコマンドで操作するバックエンド（アプリ不要）
- `crates/backend-modem`: LTE モジュール等を AT コマンドで操作するバックエンド
- `crates/audio`: ネットワーク音声ブリッジ（WebSocket + PCM、`pw-cat`）
- `crates/phoned`: ハブデーモン (`phoned`)
- `crates/calli-cli`: CLI (`calli`)
- `docs/protocol.md`: 制御プロトコル仕様
- `docs/hfp-verification.md`: HFP の実機検証手順
- `docs/network-audio.md`: ネットワーク音声の使い方と設計
- `docs/backend-adb.md` / `docs/backend-modem.md`: adb / modem バックエンド
- `docs/windows.md`: Windows の CLI / デーモンと TCP 制御エンドポイント
- `docs/releases.md`: ビルド済みバイナリ、チェックサム、ビルド来歴
- `docs/PROGRESS.md`: 進捗と次の作業

## インストール（ビルド済みバイナリ）

alpha 版のバイナリを
[GitHub Releases](https://github.com/sunoi221/calli/releases) で公開しています。
Linux（x86_64 / aarch64、静的 musl）と Windows（x86_64、MSVC）があります。
自分の環境のアーカイブをダウンロードし、`SHA256SUMS` とビルド来歴を検証してから
`calli` と `phoned` を `PATH` に置いてください。

```sh
tar -xzf calli-*-x86_64-unknown-linux-musl.tar.gz
sudo install -m 755 calli-*-x86_64-unknown-linux-musl/{calli,phoned} /usr/local/bin/
```

ターゲット一覧、検証手順、リリース手順は
[`docs/ja/releases.md`](docs/ja/releases.md) を参照してください。

## ビルド

```sh
cargo build
```

## Windows

制御コマンドは Windows でも使えます。CLI とデーモンは同じ NDJSON プロトコルを
使い、Windows では制御エンドポイントのデフォルトが Unix ソケットではなく
`tcp:127.0.0.1:9765` になります。

```powershell
cargo build --release
.\target\release\phoned.exe --backend adb
.\target\release\calli.exe status
.\target\release\calli.exe dial +819012345678 --yes
```

> Windows のビルドには MSVC の C++ ビルドツール (`link.exe`) が必要です。
> `cargo build` で `linker link.exe not found` と出る場合は、Visual Studio
> Build Tools の「C++ によるデスクトップ開発」をインストールし、ターミナルを
> 開き直してください。詳細は
> [`docs/ja/windows.md`](docs/ja/windows.md#ビルドと確認)。

- `mock` と `adb`（`adb.exe` が `PATH` にある場合）は Windows 単体で動きます。
- `modem` は `tcp:HOST:PORT` 経由で使えます。Windows の COM ポートは未対応です。
- `hfp` と `calli audio` は Linux 専用です（D-Bus、PipeWire、`pw-cat`）。
  Windows から使う場合は Linux 側で `phoned` を
  `--socket tcp:127.0.0.1:9765` で起動し、SSH でポート転送します:

  ```powershell
  ssh -L 9765:127.0.0.1:9765 user@debian-host
  $env:CALLI_SOCKET = "tcp:127.0.0.1:9765"
  .\target\release\calli.exe status
  ```

制御プロトコルにはまだ認証がないため、TCP はループバックか VPN / SSH トンネルに
限定してください。詳細・セキュリティ・検証状況は
[`docs/ja/windows.md`](docs/ja/windows.md) を参照してください。

## クイックスタート (モック)

ターミナル 1 でデーモンを起動:

```sh
cargo run -p phoned
# または
cargo run -p calli-cli -- serve
```

ターミナル 2 で操作:

```sh
calli status
calli devices
calli dial +819012345678 --yes   # mock では 1.5 秒後に自動応答
calli watch                      # 状態イベントを購読
calli dtmf 1#                    # 通話中に DTMF を送る (hfp / modem / mock)
calli hangup
calli calls --json
```

`--json` の出力は常に 1 つの JSON オブジェクトです。デーモンが起動していない
場合も `{"ok": false, "error": {"code": "connect_failed", ...}}` を出力し、
終了コードは 3 になります。

バイナリを直接使う場合:

```sh
./target/debug/phoned
./target/debug/calli status
```

コマンド名は `calli` です。`phone` は既存のスクリプトやアダプタを壊さない
ための非推奨エイリアスとして引き続きビルドされます。

## クイックスタート (Bluetooth HFP)

前提:

- Linux PC に Bluetooth アダプタがある
- スマートフォンと PC を Bluetooth でペアリング済み
- スマートフォン側で PC の「通話 / Calls」プロファイルが有効
- **PipeWire 1.4 以降** + WirePlumber、または oFono が動作している

Debian 13 (trixie) では PipeWire 1.4.2 が使えます。PulseAudio を残したまま
制御だけ試す場合:

```sh
sudo apt install --no-install-recommends pipewire wireplumber libspa-0.2-bluetooth
systemctl --user daemon-reload
systemctl --user enable --now pipewire.socket wireplumber.service
```

音声も PipeWire に任せる場合は `sudo apt install pipewire-audio`
（PulseAudio と置き換わります。`pipewire-pulse` が PulseAudio 互換を提供します）。

詳細な確認手順は `docs/ja/hfp-verification.md` にあります。まずサービスが見えているか確認:

```sh
busctl --user tree org.pipewire.Telephony
busctl --user call org.pipewire.Telephony \
  /org/pipewire/Telephony org.ofono.Manager GetModems
```

見えない場合は oFono（system bus）にフォールバックします:

```sh
busctl tree org.ofono
```

起動と操作:

```sh
# 制御のみ
./target/debug/phoned --backend hfp

# PC のスピーカー/マイクでも通話する場合（PipeWire 音声が必要）
./target/debug/phoned --backend hfp --audio

./target/debug/calli status
./target/debug/calli devices
./target/debug/calli watch
./target/debug/calli dial +819012345678 --yes
./target/debug/calli hangup
```

スマホ側の着信は `calli watch` で表示され、`calli answer` で応答できます。

> 既定は制御のみです。`--audio` を付けると、通話が `active` になったときに
> PipeWire の SCO トランスポートを開き、PC のスピーカー/マイクへ音声を回します
> （実機での音声ルーティングは検証中）。
> Android 実機で発信・切断までは確認済みです。着信・応答はまだ検証していません。

## ネットワーク音声 (Windows / SSH)

先にリリースビルドを作成します（未作成だと `target/release/...` がありません）:

```sh
cargo build --release
```

Debian 側で、HFP 音声を有効にしたデーモンと音声サーバを起動します:

```sh
# ターミナル 1: SCO トランスポートを Activate する
./target/release/phoned --backend hfp --audio

# ターミナル 2: ブラウザ向けの音声サーバ
./target/release/calli audio
# 変更する場合: ./target/release/calli audio --listen 127.0.0.1:8765
```

`calli audio` は既定で `127.0.0.1:8765` を待ち受けます。
Windows から SSH トンネルを張り、ブラウザで開きます:

```powershell
ssh -L 8765:127.0.0.1:8765 user@debian-host
```

`calli audio` が表示する `http://127.0.0.1:8765/#token=...` を開きます
（トークンは起動ごとに変わります）。

「接続」を押してマイクを許可し、`calli dial ... --yes` で発信します。
通話が `active` になると自動で音声ブリッジが始まります。

- 音声形式: 16 kHz mono s16le、20 ms フレーム、WebSocket のバイナリフレーム
- Linux 側は `pw-cat` で HFP の `bluez_input` / `bluez_output` ノードを直接使います
- ノード名は `pw-dump` から自動検出します。うまくいかない場合は
  `--capture-node` / `--playback-node` で指定できます
- 1 クライアントのみ。接続には起動ごとのトークンが必要で、他サイトからの接続（Origin 不一致）は拒否します。
  通信は暗号化されないので、`127.0.0.1` バインド + SSH トンネル前提です
- 詳細とトラブルシューティングは `docs/ja/network-audio.md`

着信は `calli watch` に `ringing` が出たら `calli answer` で応答します
（応答後は同じ音声経路に自動で切り替わります）。実機での着信テストは
2台目の番号が必要なため未実施です。手順と設計は `docs/ja/incoming-calls.md`。

## HFP を使わずに試す

D-Bus の偽サービスを使って、スマホなしで HFP バックエンドの動作を確認できます
（python-dbus と PyGObject が必要）:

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

`CALLI_FAKE_OFONO_COMPAT=1` を付けると、oFono 形式（配列）の応答も試せます。
既定は PipeWire 形式（辞書）です。

## ほかのバックエンド (adb / modem)

Bluetooth を使わない方法として、次の 2 つを用意しています。どちらも**制御のみ**
（発信・応答・切断・状態監視）で、通話音声は扱いません。**実機では未検証です。**

```sh
# Android を USB / ワイヤレスデバッグの adb で操作（端末にアプリ不要）
./target/debug/calli serve --backend adb [--adb-serial <serial>]

# USB/シリアルの LTE モジュールを AT コマンドで操作
./target/debug/calli serve --backend modem --modem-port /dev/ttyUSB2
```

偽の `adb` (`scripts/fake-adb/adb`) と偽モデム (`scripts/fake-modem.py`) で、
端末なしに試せます。詳細は `docs/ja/backend-adb.md` と
`docs/ja/backend-modem.md`。

## 制御エンドポイント

優先順位:

1. `--socket <endpoint>` または環境変数 `CALLI_SOCKET`
2. Windows: `tcp:127.0.0.1:9765`
3. Unix: `$XDG_RUNTIME_DIR/calli/phoned.sock`、なければ
   `/tmp/calli-<uid>/phoned.sock`

Linux のデフォルトは引き続き Unix ソケットです。`tcp:HOST:PORT` はどの
プラットフォームでも使えます。Unix ではソケットのディレクトリを `0700`、
ソケットを `0600` に設定します。

## 注意

- `calli dial` は課金・実発信につながる操作のため、デフォルトで確認プロンプトを出します。
  非対話環境では `--yes` が必要です。`mock` は実際には発信しませんが、`hfp` は実発信します。
- 通話音声の転送 (`calli audio`) は、まず 16 kHz mono PCM の MVP です。
  接続は起動ごとのトークンと Origin 検査で保護します。Opus 圧縮、ペアリング、
  複数クライアント、自動再接続は未対応です。
- `hfp` は Android 実機で発信・切断まで確認済みです。着信・応答はまだ検証していません。
  `--audio` のローカル音声ルーティングも実機検証中です。
  詳細は `docs/ja/PROGRESS.md` と `docs/ja/hfp-verification.md` を参照してください。
- Windows では `hfp` と `calli audio` は使えません。`adb` / `modem` を使うか、
  Linux で動く `phoned` に接続してください。詳細は `docs/ja/windows.md`。

## 連携アダプタ（別プロジェクト）

calli 本体は汎用的な通話 CLI / API で、MCP・Telegram・Discord・SIP などの連携は
本体に含めていません。CLI / API の利用例として、別プロジェクトで管理しています。

- [`calli-mcp`](https://github.com/sunoi221/calli-mcp): `calli --json` を MCP ツール（stdio）
  として公開する最小構成の例。`status` / `devices` / `calls` / `dial` / `answer` /
  `hangup` を提供します。
- [`calli-bridge`](https://github.com/sunoi221/calli-bridge): `calli audio` を
  Telegram / Discord の通話へ中継する例。

将来、MCP と CLI を同じプロジェクトへ統合する可能性はありますが、現時点では
**未定**です。本体は汎用 CLI のまま保ち、連携は切り離しています。

## コントリビューション

[CONTRIBUTING.ja.md](CONTRIBUTING.ja.md) を参照してください。日本語・英語どちらの
issue / pull request も歓迎します。

## ライセンス

[Apache License 2.0](LICENSE) です。
