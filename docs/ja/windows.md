[English](../windows.md) | **日本語**

# Windows

calli の制御コマンドは Windows でも使えます。`phoned` と `calli` CLI は Linux と
同じ NDJSON 制御プロトコルを使い、変わるのはトランスポートだけです。Windows では
Unix ドメインソケットの代わりに、デフォルトで `tcp:127.0.0.1:9765` を使います。

> **検証状況**
> Windows 10 + Rust 1.100.1 で確認済み: ビルド、`cargo test --workspace`、
> mock バックエンドの一連の操作（`dtmf` / `watch` を含む）、`--json`、
> `--socket` / `CALLI_SOCKET`、ループバック限定の待ち受け、Ctrl-C 後の再起動、
> エラー系、`calli serve`、`phone` エイリアス。`adb` は実機の端末で確認済み。
> 未確認: SSH 経由で Linux の `phoned` を操作する構成、TCP 経由の modem
> バックエンド、着信と HFP 音声（実機依存）。`PROGRESS.md` の検証記録も参照。

## Windows で動くもの

| 機能 | Windows |
|---|---|
| `calli status` / `devices` / `calls` / `dial` / `answer` / `hangup` / `dtmf` / `watch` | 可 |
| `phoned --backend mock` | 可 |
| `phoned --backend adb` | 可（`adb.exe` が `PATH` にある場合） |
| `phoned --backend modem --modem-port tcp:HOST:PORT` | 可（Linux と同じコード経路。Windows での実行は未確認） |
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

`calli` と `phoned` の両方が `CALLI_SOCKET` を読むので、一度設定すれば
同じエンドポイントを使います:

```powershell
# PowerShell
$env:CALLI_SOCKET = "tcp:127.0.0.1:9765"
phoned --backend mock      # 9765 で待ち受け
calli status               # 9765 に接続
```

```bat
:: cmd.exe
set CALLI_SOCKET=tcp:127.0.0.1:9765
phoned --backend mock
calli status
```

デーモンが表示したポートと CLI が接続するポートが違う場合は、まずこの環境変数を
確認してください。優先順位は `--socket` > `CALLI_SOCKET` > デフォルトです。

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

Linux 側で `calli audio` も動かす場合は、同じエンドポイントを指定して
デーモンを監視できるようにします:

```sh
CALLI_SOCKET=tcp:127.0.0.1:9765 ./target/release/calli audio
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

NDJSON パーサは fail closed です。JSON でない行を受け取ると `bad_request` を
返して接続を閉じます。これにより、Web ページが TCP ポートへクロスオリジン
POST し、HTTP のリクエスト行とヘッダを無視させたうえでリクエスト本文の JSON
コマンドを実行させる、という攻撃は成立しません。ただしこれは認証の代わりには
なりません。プロトコルを直接話せるプロセスは、引き続き通話を操作できます。

ペアリング、認証、暗号化された遠隔制御は今後の課題です（README のロードマップ参照）。

## ビルドと確認

### 前提: MSVC ビルドツール

Rust の Windows デフォルトターゲット (`x86_64-pc-windows-msvc`) には Microsoft
C++ ビルドツールが必要です。Rust や VS Code を入れただけでは足りません。
[Visual Studio 2022 Build Tools](https://visualstudio.microsoft.com/visual-cpp-build-tools/)
をインストールし、**C++ によるデスクトップ開発**（Windows 10/11 SDK を含む）を
選択してください。

winget を使う場合:

```powershell
winget install --id Microsoft.VisualStudio.2022.BuildTools --exact --override "--wait --passive --add Microsoft.VisualStudio.Workload.VCTools --includeRecommended"
```

インストール後は**新しい** PowerShell を開いて確認します:

```powershell
rustup show          # x86_64-pc-windows-msvc と表示される
cargo build --release
cargo test --workspace
```

`cargo test` で Windows 特有の結果がいくつか出ますが、すべて想定どおりです:

- `fake_adb` のテストは **ignored** になります。`scripts/fake-adb/adb` は
  拡張子なしの Python スクリプトで、Windows からは実行できないためです。
  adb バックエンドは実機の端末で確認してください（`--backend adb`）。
- audio サーバのトークン生成テストは、Unix 以外では「非対応」を返すことを
  確認します。`calli audio` は PipeWire が必要なためです。

### `error: linker link.exe not found`

MSVC ビルドツールがないか、現在のターミナルからまだ見えていません。上記の
Build Tools を入れてターミナルを開き直してください。この後に
`phoned.exe` が見つからないと表示される場合も、ビルドが失敗した結果なので、
まずリンカーを直してください。

### パイプ経由の出力が文字化けする

`calli` は UTF-8 で出力します。Windows PowerShell 5.1 はネイティブプログラムの
出力をコンソールのコードページ（例: CP932）で解釈するため、
「対象のコンピューターによって拒否されたため…」のような OS のエラーメッセージが
パイプ経由で文字化けします:

```powershell
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
calli status --json | ConvertFrom-Json
```

PowerShell 7 や `chcp 65001` でも同じです。JSON 自体は壊れておらず、
人間向けの OS メッセージだけが化けます。

### `cannot bind tcp:127.0.0.1:9765: the address is already in use`

他の何かがポートを保持しています。持ち主を調べて、残った `phoned` なのか
無関係なプログラムなのかを判断してください:

```powershell
Get-NetTCPConnection -LocalPort 9765 -State Listen |
  Select-Object LocalAddress, @{n='PID';e={$_.OwningProcess}},
    @{n='Process';e={(Get-Process -Id $_.OwningProcess).ProcessName}}
```

`powershell` と表示された場合は、テストで作った `TcpListener` が残っています。
それを作ったウィンドウで `$listener.Stop()` を実行するか、ウィンドウを閉じて
ください。それ以外なら、そのプログラムを止めるか
`--socket tcp:127.0.0.1:9766` で別のポートを使ってください。

推奨は MSVC ターゲットです。意図的に GNU ターゲットを使う場合は、MinGW-w64 を
入れて `stable-x86_64-pc-windows-gnu` を選択してください。

別のプラットフォームから Windows 向けの型チェックだけ行う場合:

```sh
rustup target add x86_64-pc-windows-gnu
cargo check --workspace --target x86_64-pc-windows-gnu
```
