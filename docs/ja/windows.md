[English](../windows.md) | **日本語**

# Windows

calli の制御コマンドは Windows でも使えます。`phoned` と `calli` CLI は Linux と
同じ NDJSON 制御プロトコルを使い、変わるのはトランスポートだけです。Windows では
Unix ドメインソケットの代わりに、デフォルトで `tcp:127.0.0.1:9765` を使います。

> **検証状況**
> ワークスペースは `x86_64-pc-windows-gnu` ターゲットで型チェックと clippy を
> 通過し、TCP トランスポートは E2E テストで確認しています。実機の Windows で
> バイナリを実行した記録はまだありません。動作結果を共有してもらえると助かります。

## Windows で動くもの

| 機能 | Windows |
|---|---|
| `calli status` / `devices` / `calls` / `dial` / `answer` / `hangup` / `dtmf` / `watch` | 可 |
| `phoned --backend mock` | 可 |
| `phoned --backend adb` | 可（`adb.exe` が `PATH` にある場合） |
| `phoned --backend modem --modem-port tcp:HOST:PORT` | 可 |
| `phoned --backend modem --modem-port COM3` | 未対応（シリアルの `stty` 設定が POSIX 依存） |
| `phoned --backend hfp` | 不可（Linux の D-Bus + PipeWire/oFono が必要） |
| `calli audio` | 不可（`pw-cat` と PipeWire を使用。Linux 側で動かす） |

通話音声はこれまでどおり、Linux 側で `calli audio` を起動し、SSH トンネル経由で
Windows のブラウザから開けます。手順は
[network-audio.md](network-audio.md) を参照してください。

## エンドポイント

優先順位:

1. `--socket <endpoint>` または環境変数 `CALLI_SOCKET`
2. Windows: `tcp:127.0.0.1:9765`
3. Unix: `$XDG_RUNTIME_DIR/calli/phoned.sock`、なければ
   `/tmp/calli-<uid>/phoned.sock`

`tcp:HOST:PORT` はどのプラットフォームでも使えます。Linux のデフォルトは
引き続き Unix ソケットです。

```powershell
# PowerShell
$env:CALLI_SOCKET = "tcp:127.0.0.1:9765"
calli status
```

```bat
:: cmd.exe
set CALLI_SOCKET=tcp:127.0.0.1:9765
calli status
```

## Windows だけで動かす

ここでは `adb` バックエンドが一番実用的です。端末にアプリを入れず、USB または
ワイヤレスデバッグ経由で制御でき、`adb.exe` は Windows でも動きます。

```powershell
cargo build --release

# ターミナル 1
.\target\release\phoned.exe --backend adb

# ターミナル 2
.\target\release\calli.exe status
.\target\release\calli.exe devices
.\target\release\calli.exe dial +819012345678 --yes
.\target\release\calli.exe hangup
```

複数の端末がある場合は `--adb-serial <serial>`（または `CALLI_ADB`）で選びます。
モデムを TCP で公開できる場合は、モデムバックエンドも使えます:

```powershell
.\target\release\phoned.exe --backend modem --modem-port tcp:127.0.0.1:7777
```

## Linux の `phoned` を Windows から使う

Bluetooth の `hfp` バックエンドや `calli audio` を残したまま、Windows から操作する
方法です。

Linux 側で `phoned` をループバックの TCP ポートで待ち受けます:

```sh
./target/release/phoned --backend hfp --audio --socket tcp:127.0.0.1:9765
# または
./target/release/calli serve --backend hfp --audio --socket tcp:127.0.0.1:9765
```

Windows 側で SSH ポート転送を張ります（Windows 10/11 は OpenSSH 標準搭載）:

```powershell
ssh -L 9765:127.0.0.1:9765 user@debian-host
```

CLI を転送先に向けます:

```powershell
$env:CALLI_SOCKET = "tcp:127.0.0.1:9765"
.\target\release\calli.exe status
.\target\release\calli.exe watch
```

VPN や信頼できる LAN なら SSH を省き、`phoned` を VPN アドレスで待ち受けられます。
例: `--socket tcp:192.0.2.10:9765`、Windows からは
`calli --socket tcp:192.0.2.10:9765 status`。

## セキュリティ

制御プロトコルには**認証も暗号化もまだありません**。TCP ポートに到達できる相手は
誰でも発信・応答・切断できます。そのため:

- Windows のデフォルトは `127.0.0.1` のみにバインドします;
- TCP エンドポイントがループバックでない場合、`phoned` は警告を表示します;
- ループバック + SSH トンネル、またはファイアウォール付き VPN を推奨します;
- ポート 9765 をインターネットに公開しないでください。

ペアリング、認証、暗号化された遠隔制御は今後の課題です（README のロードマップ参照）。

## ビルドと確認

MSVC ツールチェーンの Rust を入れて実行します:

```powershell
cargo build --release
cargo test --workspace
```

別のプラットフォームから Windows 向けの型チェックだけ行う場合:

```sh
rustup target add x86_64-pc-windows-gnu
cargo check --workspace --target x86_64-pc-windows-gnu
```
