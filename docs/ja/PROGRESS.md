[English](../PROGRESS.md) | **日本語**

# 進捗メモ

最終更新: 2026-12-15

複数エージェントで作業するため、現状と次の作業をここに記録します。
作業を進めたらこのファイルを更新してください。

## 現在のフェーズ

現在のフェーズは **2 (MVP)**。
`phoned` + `calli` CLI + `MockBackend` + `backend-hfp`（制御のみ）まで実装済み。
**HFP は Android 実機で発信・切断まで確認済み**（着信・応答は未検証）。
ローカル音声の `Activate` を実装済み（実機ルーティングは未検証）。
ネットワーク音声の MVP (`calli audio` + WebSocket + ブラウザ + `pw-cat`) を実装済み
（疑似サービスでE2E確認、後に実通話でも確認）。
HFP 以外のバックエンドとして `adb`（Android をアプリなしで操作）と `modem`
（AT コマンド）を追加（どちらも制御のみ、偽 adb / 偽モデムで確認、実機未検証）。
Android アプリ方式のバックエンドは未着手。
iOS ネイティブのバックエンドは OS の API 制限により実装できない（HFP 経由のみ）。

## できていること

- [x] Cargo workspace 構成 (`core`, `backend-hfp`, `backend-adb`, `backend-modem`, `audio`, `phoned`, `calli-cli`)
- [x] 制御プロトコル v2 (NDJSON over Unix socket / TCP) と型定義
- [x] `phoned` デーモン
  - [x] Unix ソケット待ち受け (ディレクトリ 0700 / ソケット 0600) と TCP 待ち受け
  - [x] 複数クライアント、1 接続 1 タスク
  - [x] `watch` によるイベント配信 (`seq` 付き)
  - [x] 二重起動・古いソケットの検出
  - [x] Ctrl-C でソケットを削除
- [x] `CallBackend` トレイト (差し替え可能)
- [x] `MockBackend` (発信 → 1.5 秒後に自動応答、切断、1 通話制限)
- [x] `backend-hfp` (Bluetooth HFP、制御のみ)
  - [x] PipeWire Telephony (`org.pipewire.Telephony`、session bus) を優先
  - [x] oFono (`org.ofono`、system bus) へフォールバック
  - [x] `GetModems` / `GetCalls` / `Dial` / `Answer` / `Hangup` / `HangupAll`
  - [x] PipeWire の辞書形式 (`a{oa{sv}}`) と oFono の配列形式 (`a(oa{sv})`) の両対応
  - [x] 500ms 間隔のポーリングで状態変化をイベント化
  - [x] 発信方向・着信方向の推定、通話 ID の安定化
  - [x] 複数クライアントからの同時操作に対する再取得の直列化
- [x] `backend-adb` (Android を adb で操作、アプリ不要、制御のみ) — `docs/ja/backend-adb.md`
  - [x] 発信 `am start -a android.intent.action.CALL`、応答/切断 `input keyevent`
  - [x] `dumpsys telephony.registry` のポーリング（デュアル SIM、precise state 対応）
  - [x] `--adb-serial`、`CALLI_ADB`
  - [x] 偽 adb (`scripts/fake-adb/adb`) と自動テスト
- [x] `backend-modem` (3GPP AT コマンド、制御のみ) — `docs/ja/backend-modem.md`
  - [x] `ATD;` / `ATA` / `AT+CHUP` (→`ATH`) / `AT+CLCC` ポーリング / `ATI`
  - [x] シリアル (`stty` で設定) と `tcp:HOST:PORT`
  - [x] 偽モデム (`scripts/fake-modem.py`) とプロセス内偽モデムの自動テスト
- [x] 共通部品: `CallTracker`（ID 採番・差分イベント）、`check_dial_number`（注入防止）、
  `phoned::create_backend`（`phoned` と `calli serve` のバックエンド選択を共通化）
- [x] DTMF 送信 `calli dtmf <digits>`（プロトコル v2 の `dtmf` コマンド）
  - [x] hfp: `VoiceCallManager.SendTones`（PipeWire 1.4.2 が公開していることを確認）
  - [x] modem: `AT+VTS=<tone>`、mock: active 時のみ成功、adb: `not_supported`
- [x] `calli` CLI
  - [x] `serve --backend mock|hfp|adb|modem` / `status` / `devices` / `calls` / `dial` / `answer` / `hangup` / `watch` / `audio`
  - [x] `--json` 出力
  - [x] 発信前の確認プロンプト (非対話時は `--yes` 必須)
- [x] 制御プレーンの Windows 対応 (`docs/ja/windows.md`)
  - [x] `calli` / `phoned` が `x86_64-pc-windows-gnu` で型チェックと clippy を通過
  - [x] 全プラットフォームで `tcp:HOST:PORT` の制御エンドポイントに対応。
    Windows のデフォルトは `tcp:127.0.0.1:9765`
  - [x] `--socket` / `CALLI_SOCKET` で TCP エンドポイントを指定可能
  - [x] mock と adb は Windows 実機で確認済み。TCP 経由の modem は Linux と
    同じコード経路だが Windows では未実行。hfp / `calli audio` は Linux 専用のまま
- [x] `calli-audio` (ネットワーク音声 MVP)
  - [x] `calli audio` が `127.0.0.1:8765` で HTML + WebSocket を配信
  - [x] 16 kHz mono s16le / 20ms フレームの双方向 PCM
  - [x] ブラウザ側 AudioWorklet（マイク取り込み・再生・簡易リサンプリング）
  - [x] `phoned` の `watch` で `active` の間だけブリッジ
  - [x] `pw-dump` から HFP の `bluez_input` / `bluez_output` を自動検出
  - [x] `pw-cat` を子プロセスとして起動し、SCO ノードを直接読み書き
  - [x] `--capture-node` / `--playback-node` で手動指定
- [x] 実機なしで HFP を試す偽 D-Bus サービス (`scripts/fake-telephony.py`)
- [x] 実機なしでネットワーク音声を試す偽 `pw-dump` / `pw-cat` (`scripts/fake-audio/`)
- [x] E2E テスト (`crates/phoned/tests/e2e.rs`, モックのみ・実機不要)
- [x] ドキュメント (`docs/ja/protocol.md`, `docs/ja/hfp-verification.md`, `docs/ja/network-audio.md`)
- [x] Apache-2.0 ライセンス (`LICENSE`, `Cargo.toml`)

## リリース

- [x] workspace バージョン `0.1.0-alpha`（タグ `v0.1.0-alpha`）
- [x] タグ push で動くリリースワークフロー (`.github/workflows/release.yml`)
  - [x] Linux x86_64 / aarch64、静的 musl (`.tar.gz`)
  - [x] Windows x86_64、MSVC (`.zip`)
  - [x] `SHA256SUMS` と署名付き SLSA ビルド来歴 (`actions/attest`)
  - [x] タグと `Cargo.toml` のバージョン一致チェック
- [x] リリース手順: `docs/ja/releases.md`

## スコープ

`calli` 本体は汎用的な通話 CLI / API です。Telegram・Discord・MCP・SIP などの
連携はコアに含めず、別プロジェクトまたは `adapters/` の利用例として扱います。

現在ある別プロジェクトの応用例:

- `calli-mcp`: `calli --json` を MCP ツール（stdio）として公開する最小構成。
  calli のクレートや制御プロトコルには依存せず、CLI だけを呼ぶ。
- `calli-bridge`: `calli audio` の WebSocket を Telegram / Discord の通話へ中継する。

MCP と CLI を同じプロジェクトへ統合するかは**未定**です。現時点では、本体は
汎用 CLI のままにし、MCP はその応用例として切り離しておきます。

## まだできていないこと

- [x] **HFP の実機接続・発信・切断** — Android (Android 10 端末) + PipeWire 1.4.2 で確認
- [ ] **HFP の実機着信・応答** — 別の電話番号が必要
- [ ] `backend-android` (Kotlin アプリ、InCallService、Shizuku、通話音声)
- [x] `backend-adb` の実機での発信・状態検出（Android 10 端末）
- [ ] `backend-adb` の実機での切断の確実な確認（相手が応答した通話を CLI から切る）
- [ ] `backend-adb` の実機での着信検出・応答（2 台目の番号が必要）
- [ ] `backend-modem` の実機確認と通話音声（USB Audio / PCM）
- [x] Windows 実機での `calli.exe` / `phoned.exe` の実行確認
      （`adb` の制御を実機で確認。詳細は検証記録の表）
- [ ] `backend-modem` の Windows シリアル `COM` ポート対応（TCP は可）
- [ ] Windows から SSH トンネル経由で Linux の `phoned` を操作（mock、次に hfp）
- [ ] Windows 実機での `backend-modem` の TCP (`tcp:HOST:PORT`) 経由の実行
- [ ] ループバック以外の TCP 制御エンドポイント向けの認証
- [x] HFP 音声トランスポートの `Activate` (`--audio`) 実装
- [ ] HFP 音声の実機ルーティング確認（PC のスピーカー/マイク）
- [x] 通話音声のネットワーク転送 MVP (WebSocket + 16 kHz mono PCM + `pw-cat`)
- [ ] ネットワーク音声の実通話確認（Windows ブラウザから送受話）
- [ ] 音声の Opus 化と `AudioTransport` トレイト化
- [x] WebSocket のトークン認証と Origin 検査（クロスサイト WebSocket ハイジャック対策）
- [ ] WebSocket のペアリング・複数クライアント
- [ ] D-Bus シグナル購読（現在は 500ms ポーリング）
- [ ] PipeWire 仮想オーディオデバイス
- [ ] 録音・文字起こし
- [ ] MCP アダプタの本体取り込み
  （応用例 `calli-mcp` は別プロジェクトで実装済み。stdio、status/devices/calls/dial/answer/hangup）
- [ ] SIP アダプタ
- [ ] Telegram / Discord アダプタの本体取り込み
  （応用例 `calli-bridge` は別プロジェクトで実装済み）
- [ ] モックでの着信シミュレーション

## 動作確認の記録

| 日付 | 環境 | 内容 | 結果 |
|---|---|---|---|
| 2026-12-10 | Linux (x86_64), Rust 1.100.1 | `cargo test` / モックで CLI 操作 | OK (実機なし) |
| 2026-12-10 | Linux (x86_64) | 偽 PipeWire Telephony（辞書形式）で `dial` / `hangup` / 着信 / `answer` / `watch` | OK (疑似サービス) |
| 2026-12-10 | Linux (x86_64) | 偽 PipeWire Telephony（oFono 配列形式）で同じ操作 | OK (疑似サービス) |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire/WirePlumber 未インストール、Bluetooth アダプタのみ | `org.pipewire.Telephony` なし |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire 1.4.2 + WirePlumber 0.5.8、TTY セッション | `seat-monitoring` 無効化で Telephony サービスを確認。`GetModems` は空（未ペアリング） |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire 1.4.2 + Android 10 端末（HFP） | `calli devices` / `status` で `ag1` を検出。発信 (`dial` → `active` → `hangup` → `ended`) は OK。着信・応答は未テスト |
| 2026-12-10 | Linux (x86_64) | 偽 PipeWire Telephony + `--audio` | `AudioGatewayTransport1.Activate` の呼び出しを確認（疑似サービス、実音声なし）。`invalid_state` の再試行も確認 |
| 2026-12-10 | Debian 13 (x86_64) | Android 10 端末 + PipeWire 1.4.2、`--audio` | 通話開始直後の `invalid_state` の後に `Activate` 成功を確認。音声ルーティングは未確認 |
| 2026-12-10 | Debian 13 (x86_64) | Android 10 端末、`calli audio` | 通話中に `bluez_input....0` / `bluez_output....1` を検出し `bridge started`。ブラウザからの送受話は未確認 |
| 2026-12-10 | Debian 13 (x86_64) | `pw-cat --raw --playback` | データ無しでも即座にストリームが作られリンクされることを確認（`--raw` 無しでは stdin 待ちでブロック） |
| 2026-12-10 | Debian 13 + Android 10 端末、`calli audio` | 実通話 | ブラウザの声が相手に届くことを確認。音質は「トランシーバーのよう」との指摘（音割れ・折り返し雑音・フレーム欠落が原因） |
| 2026-12-10 | Debian 13 + Android 10 端末、`calli audio` | 実通話 | 声は届くが「駅の構内のような騒音」と指摘。SCO ↔ ALSA の自動リンクによるハウリング/環境音の混入が原因と判断し、`calli audio` で自動切断するようにした |
| 2026-12-10 | Debian 13 + Android 10 端末 + Windows ブラウザ | 実通話 | `detached 4 local audio link(s)` の後、双方向とも明瞭に聞こえることを確認。ネットワーク音声 MVP の実機検証完了 |
| 2026-12-10 | Linux (x86_64) | null sink + `parec` + WebSocket トーン | 660 Hz が sink にフルレベルで順序どおり届くことを確認（`playback fed 192 client frames / 4.0s`） |
| 2026-12-10 | Linux (x86_64) | AudioWorklet のオフライン検証 (Node) | 48k/44.1k/16k の入力から 50 フレーム/秒、1 kHz を維持、12 kHz は 1.2% まで減衰、ゲイン 4 倍でも int16 飽和しないことを確認 |
| 2026-12-10 | Linux (x86_64) | mock + `scripts/fake-audio` (偽 `pw-dump` / `pw-cat`) + WebSocket クライアント | `calli audio` が 640 バイト (20ms) の PCM を双方向に転送。HTML と WebSocket upgrade も確認（実音声なし） |
| 2026-12-10 | Linux (x86_64) | 別プロジェクト `calli-mcp` + mock daemon | MCP stdio で `calli_status` / `calli_dial` / `calli_hangup` が動作。mock の通話が `dialing` → `active` → `ended` になることを確認（実機なし） |
| 2026-12-11 | Linux (x86_64) | `calli serve --backend adb` + 偽 adb | `devices` / `dial` → `dialing` → `active` / `hangup` / 着信 `ring` → `answer` / `watch` が動作。`117;reboot` は拒否（実機なし） |
| 2026-12-11 | Linux (x86_64) | `calli serve --backend modem` + `scripts/fake-modem.py` (TCP) | `devices` / 発信 / 切断 / 着信 → 応答 / 相手切断 (`NO CARRIER`) → `ended` が動作（実機なし） |
| 2026-12-11 | Debian 13 + Android 10 端末（Windows に USB、`ssh -R 15037:127.0.0.1:5037` で adb を転送） | `calli serve --backend adb` 実機 | `devices` で Android 10 端末 を検出。`dumpsys` の形式が想定どおり（テストに追加）。`dial` で発信、`ringing` → `active` → `ended` を検出。切断は「おそらく OK」。手で発信した通話が `incoming` と出る不具合を修正。着信は未テスト |
| 2026-12-11 | Linux (x86_64) | `calli dtmf` を mock / 偽モデム / 偽 adb / 偽 PipeWire Telephony で | mock・modem (`AT+VTS` 1/2/#)・hfp (`SendTones 5#`) で送信を確認、adb は `not_supported`、不正文字と未応答時はエラー（実機なし） |
| 2026-12-12 | Linux (x86_64), Rust 1.100.1 | Windows ターゲット `x86_64-pc-windows-gnu` で `cargo check --workspace`、`cargo clippy --workspace --all-targets -- -D warnings` | OK（型チェックのみ。Windows 実機では未実行） |
| 2026-12-12 | Linux (x86_64) | `phoned --socket tcp:127.0.0.1:19765` + TCP 経由の `calli`（mock バックエンド） | `status` / `dial` → `dialing` / `hangup` → `ended` が動作。二重起動プローブが稼働中バックエンドを表示（実機なし） |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 + Android 端末（adb） | Windows 実機での `phoned.exe` / `calli.exe` | MSVC ビルドツール導入後にビルド成功。既定の `tcp:127.0.0.1:9765` 経由で `status` / `devices` / `dial` / `hangup` が実機で動作 |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 | Windows 実機での `cargo test --workspace` | プラットフォーム依存の不具合を 2 件発見し修正: audio のトークン生成が `/dev/urandom` 前提だった点、`fake_adb` が POSIX の Python スクリプトを実行しようとしていた点（Windows では ignored） |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 | mock バックエンド: 既定エンドポイント、`watch`、`dtmf`、`--json`、`CALLI_SOCKET` / `--socket`、ループバック限定、Ctrl-C 再起動 | `status` / `calls` / `devices` / `dial` / `dtmf` / `hangup` / `watch` が動作。`--socket` が `CALLI_SOCKET` より優先。待ち受けは `127.0.0.1:9765` のみ。Ctrl-C で正常終了し同じポートを再使用できる。停止中のデーモンには終了コード 3、`--json` は `{"ok": false, "error": {"code": "connect_failed", ...}}` を返す。 |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 | `calli serve` と非推奨の `phone` エイリアス | `calli.exe serve --backend mock --socket tcp:127.0.0.1:9766` でデーモンが起動し、`calli.exe --socket ... status` と `phone.exe --socket ... status` の両方が `phoned 0.1.0 (protocol 2)` / `backend: mock` を返した |
| 2026-12-13 | Windows 10 (x86_64-pc-windows-msvc), Rust 1.100.1 | 同じエンドポイントの bind 競合 | 2 つ目の `phoned` は `another phoned is already running on tcp:127.0.0.1:9765 (backend: mock)`、他プログラムがポートを保持している場合は `cannot bind tcp:127.0.0.1:9765: the address is already in use` を返し、両者を区別できる |
| 2026-12-14 | GitHub Actions (ubuntu-latest, windows-latest) | `v0.1.0-alpha` タグ: `release.yml` | 3 ターゲットすべてをビルド・公開。ダウンロードした `SHA256SUMS` が全アーカイブと一致し、`gh attestation verify` が全アーカイブと `SHA256SUMS` で成功。最初の Windows zip だけ `dist/` ディレクトリが余分に 1 階層入っている（後のリリースで修正） |
| 2026-12-15 | Debian (x86_64) + Android 10 端末（HFP） | 別プロジェクト `calli-mcp` を Claude Code から使用 | `calli_dial` でテスト用番号への実発信が成功。MCP 経由の着信・応答・通話音声は未テスト |


**実機は Android (Android 10 端末) との HFP 接続と発信・切断まで確認済みです。着信・応答はまだ確認していません。**
着信を確認したら `docs/ja/hfp-verification.md` の記録表も更新してください。

## 次のおすすめ作業

1. ~~Debian 13 に PipeWire/WirePlumber を入れて `org.pipewire.Telephony` を出す~~（済み。TTY では `seat-monitoring` の無効化が必要）
2. ~~スマートフォンをペアリングし、`GetModems` に Audio Gateway が出ることを確認する~~（済み）
3. ~~ネットワーク音声 MVP (`calli audio` + WebSocket + `pw-cat`) を実装する~~（済み。疑似環境でE2E確認）
4. ~~実機で `phoned --backend hfp --audio` + `calli audio` を起動し、
   Windows ブラウザ（SSH トンネル）から送受話を確認する~~（済み。双方向・明瞭）
5. `docs/ja/incoming-calls.md` の手順で実機の着信・応答・音声を確認する（2台目の番号が必要）
6. 実機で見つかった差異を `backend-hfp` / `audio` に反映する
7. 必要ならポーリングを D-Bus シグナル購読へ置き換える
8. 音声の Opus 化、ペアリング、複数クライアント、WebRTC を検討する
9. 実機 HFP で `calli dtmf` を確認する（自動音声の窓口などに発信して番号を押す。
   release ビルドの `phoned` を作り直して再起動が必要）
10. adb バックエンドの残り: 相手が応答した通話を `calli hangup` で切る確認と、
   着信・`calli answer` の確認（2 台目の番号が必要）
11. 別プロジェクト `calli-mcp` のフィードバックを見て、MCP のイベント通知・音声・
   本体への取り込み要否を検討する（統合は未定）

## 既知の制約

- 同時通話は 1 本（方針）。
- 既定は制御のみ。`--audio` で HFP 音声の `Activate` まで実装したが、実機の音声ルーティングは検証中。
- `calli audio` は `phoned --backend hfp --audio` が有効にした SCO ノードに依存する。
  通話が `active` になるまで音声は流れない。
- `calli audio` は 1 クライアントのみ、認証は起動ごとのトークンのみ、PCM 非圧縮（片方向 約 256 kbit/s）。
  `127.0.0.1` バインド + SSH トンネル前提。
- ネットワーク音声の実通話（Windows ブラウザからの送受話）はまだ検証していない。
- Windows では制御コマンドは動くが、`hfp` と `calli audio` は使えない。
  `adb` の制御は Windows 実機で確認済み。残りの確認項目は
  `docs/ja/windows.md` を参照。
- HFP の保留 (`held`) は `active` として表示する。
- 複数のスマートフォンが接続されている場合、最初の Audio Gateway のみ使う。
- HFP の状態更新は 500ms 間隔のポーリング。
- `seq` はデーモン再起動で 1 に戻る。
- `watch` 中にイベントを取りこぼした場合の再同期はクライアント責任 (`status` を取り直す)。
- `scripts/fake-telephony.py` は開発用で、`python3-dbus` と PyGObject が必要。
