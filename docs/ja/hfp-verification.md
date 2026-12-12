[English](../hfp-verification.md) | **日本語**

# Bluetooth HFP 実機検証手順

`hfp` バックエンドを実際のスマートフォンで確認する手順です。
**この手順は手動で行ってください。実際の電話番号への発信テストは自動テストや CI に含めません。**

## 0. 前提

- Linux PC に Bluetooth アダプタがある
- スマートフォンと PC を Bluetooth でペアリングできる
- スマートフォン側で PC の「通話 / Calls」プロファイルを有効にしている
- 以下のどちらかが動作している
  - **PipeWire 1.4 以降** + WirePlumber の Telephony サービス
    （`org.pipewire.Telephony`、session bus）
  - oFono（`org.ofono`、system bus）

`hfp` バックエンドは、まず session bus の PipeWire Telephony を探し、
見つからなければ system bus の oFono にフォールバックします。
どちらも oFono 互換の `VoiceCallManager` / `VoiceCall` インターフェースを使います。

> 既定は制御のみです。`--audio` を付けると、通話音声を PipeWire の
> SCO トランスポート経由で PC のスピーカー/マイクへ回します
> （実機での音声ルーティングは検証中）。

### Debian 13 (trixie) での準備

Debian 13 の PipeWire は 1.4.2 で Telephony に対応しています。PulseAudio を
残したまま制御だけ試す場合:

```sh
sudo apt install --no-install-recommends pipewire wireplumber libspa-0.2-bluetooth
systemctl --user daemon-reload
systemctl --user enable --now pipewire.socket wireplumber.service
```

音声も PipeWire に任せる場合は `sudo apt install pipewire-audio`
（PulseAudio と置き換わります）。

Debian 12 (bookworm) 以前の PipeWire は Telephony 非対応です。その場合は
PipeWire 1.4 以降へ更新するか、oFono を使ってください。

## 1. Bluetooth の状態確認

```sh
rfkill list bluetooth
bluetoothctl show
systemctl status bluetooth --no-pager
```

アダプタが `Powered: yes` になっていることを確認します。

## 2. ペアリングと接続

先に、スマートフォンから見える PC の名前（Alias）を分かりやすくしておきます。
`system-alias` は Bluetooth の表示名だけを変え、ホスト名は変えません:

```sh
bluetoothctl system-alias "Debian Calli"
bluetoothctl show | grep -E '^\s*(Name|Alias):'
```

`Name` はコントローラの名前、`Alias` が実際にスマートフォンへ通知される名前です。
元に戻すときは `bluetoothctl reset-alias`（または `system-alias <元の名前>`）。

```sh
bluetoothctl
```

対話モードで:

```
power on
agent on
default-agent
scan on
pair AA:BB:CC:DD:EE:FF
trust AA:BB:CC:DD:EE:FF
connect AA:BB:CC:DD:EE:FF
info AA:BB:CC:DD:EE:FF
```

`info` の `UUID` に Hands-Free（HFP）関連の項目が出ていることを確認します。
スマートフォン側では、ペアリングした PC の設定で **「通話 / Calls」をオン**にします
（Android の例: 設定 → Bluetooth → 接続済みデバイス → 歯車 → 通話）。

#### iPhone の場合

HFP は標準プロファイルなので、iPhone でも PC をハンズフリー機器として接続し、
`dial` / `answer` / `hangup` を試せます。実際に iPhone と PipeWire Telephony を
組み合わせたコミュニティ実装（例: `omarchy-iphone-connect`、`kaller`）も存在します。
iPhone 側に専用アプリは不要です。

- iPhone には Android の「通話」トグルに相当する設定はありません。
  HFP で接続されれば通話制御は有効になります。
- 連絡先名や着信履歴も使う場合は、iPhone の
  「設定 → Bluetooth → PC 名の (i) → 連絡先を同期」をオンにします。
  `calli` の現在の実装は番号のみを表示するため、必須ではありません。
- Apple は Linux を公式サポートしていないため、動作保証はありません。
  実機で確認した結果を §10 に追記してください。
- iPhone 上で動くサードパーティ製アプリから cellular 通話を発信・応答・切断する
  ことはできません（CallKit は VoIP 用で、通常の電話には使えません）。
  つまり **iOS ネイティブのバックエンドアプリは作れません**。
  現在の HFP 方式はアプリを必要としないため、この制限には当たりません。

#### 別のスマートフォンに切り替える

以前のスマートフォンが接続されたままだと、`calli` は最初の Audio Gateway を
使うため、意図しない端末を操作することがあります。切り替える前に、古い端末を
切断し、ペアリングも解除しておきます:

```sh
bluetoothctl disconnect AA:BB:CC:DD:EE:FF
bluetoothctl remove AA:BB:CC:DD:EE:FF
```

スマートフォン側でも PC のペアリングを削除してください。その後、目的の端末を
ペアリングします。`GetModems` が 1 件だけ返ることを確認してから `calli` を
起動すると確実です。

## 3. Telephony サービスが見えるか確認

### PipeWire の場合

```sh
pipewire --version
wpctl status
busctl --user tree org.pipewire.Telephony
busctl --user call org.pipewire.Telephony \
  /org/pipewire/Telephony org.ofono.Manager GetModems
```

`GetModems` が 1 件以上返れば、スマートフォンが Audio Gateway として見えています。
戻り値の形式は PipeWire が `a{oa{sv}}`（辞書）、oFono が `a(oa{sv})`（配列）です。
`calli` はどちらも受け付けます。

何も返らない場合は、スマートフォン側の「通話」プロファイルと Bluetooth 接続を
確認してください。

サービス自体が見つからない場合（`The name org.pipewire.Telephony was not provided`
など）は、まず PipeWire と WirePlumber が動いているか確認します:

```sh
pipewire --version          # 1.4 以上が必要
systemctl --user status pipewire.service wireplumber.service --no-pager
journalctl --user -u wireplumber -b --no-pager | grep -i -E 'telephony|bluez'
```

`pipewire: command not found` の場合は PipeWire 自体が未インストールです。
`PipeWire 1.4` 未満の場合、Telephony サービスは存在しません。
`bluez5.telephony-dbus-service = false` や `bluez5.hfphsp-backend = "ofono"`
が設定されている場合もサービスは出ません。設定を確認してください:

```sh
grep -R "hfphsp-backend\|telephony-dbus-service" \
  /etc/wireplumber /usr/share/wireplumber 2>/dev/null
```

#### サービスは動いているのに `org.pipewire.Telephony` が出ない（TTY / SSH セッション）

PipeWire と WirePlumber が `active` なのにサービス名だけ見つからない場合、
WirePlumber の Bluetooth モニタが停止している可能性があります。
`monitor.bluez.seat-monitoring` は logind のシートが `active` であることを
要求しますが、TTY や SSH だけのセッションではシートが `online` のままで、
Bluetooth モニタ（= Telephony サービス）が起動しません。

次の設定を追加して WirePlumber を再起動します:

```sh
mkdir -p ~/.config/wireplumber/wireplumber.conf.d
cat > ~/.config/wireplumber/wireplumber.conf.d/50-bluez-no-seat.conf <<'EOF'
wireplumber.profiles = {
  main = {
    monitor.bluez.seat-monitoring = disabled
  }
}
EOF
systemctl --user restart wireplumber.service
```

```sh
busctl --user tree org.pipewire.Telephony
busctl --user call org.pipewire.Telephony \
  /org/pipewire/Telephony org.ofono.Manager GetModems
```

デスクトップ（グラフィカルログイン）では通常この設定は不要です。

### oFono の場合

```sh
systemctl status ofono --no-pager
busctl tree org.ofono
busctl call org.ofono / org.ofono.Manager GetModems
```

`ofono` が HFP の Handsfree 機能を提供している必要があります。

## 4. 起動

```sh
cargo build --release

# 制御のみ
./target/release/phoned --backend hfp

# PC のスピーカー/マイクでも通話する場合
./target/release/phoned --backend hfp --audio
```

`--audio` は PipeWire のときだけ有効です。起動時に
`hfp: HFP call audio activation enabled` と表示されれば有効になっています。

別ターミナルで:

```sh
./target/release/phone status
./target/release/phone devices
./target/release/phone watch
```

`devices` にスマートフォンが出ること、`status` で `backend: hfp` になることを確認します。

## 5. 制御の確認

### 発信

```sh
./target/release/phone dial +819012345678 --yes
```

`phone watch` 側で次のような遷移が見えるはずです:

```
dialing +819012345678 (outgoing)
active  +819012345678 (outgoing)
```

実際に発信されるため、**テスト用の番号か自分の2台目の端末**を使ってください。

> 2026-12-10: Android 10 端末 + PipeWire 1.4.2 で `dial` → `active` → `hangup` → `ended`
> まで確認済みです。着信・応答はまだ確認していません。

### 切断

```sh
./target/release/phone hangup
```

`call_ended` イベントが出て、`phone calls` が空になります。

### 着信・応答

スマートフォンに着信させ、`phone watch` に `ringing` が出ることを確認します。

```sh
./target/release/phone status
./target/release/phone answer
./target/release/phone status
```

`answer` 後は `active` になります。確認後は `phone hangup` で切断します。

着信の設計・期待ログ・切り分け・検証項目は `docs/ja/incoming-calls.md` にまとめて
あります。音声まで含めた通し確認はそちらの手順に従ってください。

## 6. 音声を PC のスピーカー/マイクで聞く

`--audio` を付けると、通話が `active` になったときに
`org.pipewire.Telephony.AudioGatewayTransport1.Activate` を呼び、SCO 音声を
PipeWire のノードとして開きます。

通話開始直後は、電話側が `active` を返してから SCO トランスポートが
受け付け可能になるまで少し時間がかかります。この間の `invalid_state` は
正常な過渡エラーで、バックエンドは 500ms ごとに静かに再試行します。
`hfp: failed to activate HFP call audio` が何度も出続ける場合だけ、
§8 のトラブルシューティングを確認してください。

音声を PC のスピーカー/マイクではなく、SSH トンネル経由の Windows ブラウザで
聞き話す場合は `docs/ja/network-audio.md` を参照してください。`phone audio` は
SCO ノードを `pw-cat` で直接使うため、`pipewire-audio` なしでも試せます。

### 6.1 PipeWire に音声を寄せる

PulseAudio が ALSA を持っていると、PipeWire 側にスピーカー/マイクの
ノードができません。先に PipeWire の音声スタックへ切り替えます。

```sh
sudo apt install pipewire-audio
systemctl --user disable --now pulseaudio.service pulseaudio.socket
systemctl --user enable --now pipewire-pulse.socket pipewire-pulse.service
systemctl --user restart wireplumber
```

`pipewire-audio` は `pulseaudio` と競合するため PulseAudio は削除されますが、
`pipewire-pulse` が PulseAudio 互換サーバーになるので、PulseAudio 対応の
アプリはそのまま動きます。

確認:

```sh
LANG=C pactl info | grep 'Server Name'
wpctl status
```

サーバー名が `PulseAudio (on PipeWire ...)` になり、`Sinks` / `Sources` が
見えればOKです。

### 6.2 通話中の確認

通話を開始して `active` になったら、別ターミナルで:

```sh
wpctl status
pw-link -l
```

`bluez_output...` と `bluez_input...` のノードが現れ、WirePlumber が
デフォルトのスピーカー/マイクへ自動接続します。自動で繋がらない場合は
出力ポートと入力ポートを明示的にリンクします:

```sh
pw-link -o   # 出力ポート一覧
pw-link -i   # 入力ポート一覧
pw-link <出力ポート> <入力ポート>
```

ノード名は環境によって変わるため、`pw-link -l` の表示を確認してください。

- スピーカーで聞くとエコーが発生しやすいので、テストにはヘッドセット推奨です。
- 通話音声は HFP の帯域（CVSD 8kHz / mSBC 16kHz）で、音楽用の高音質ではありません。

## 7. 期待される結果

| 操作 | 期待 |
|---|---|
| `phone status` | `backend: hfp`、通話がなければ `call: none` |
| `phone devices` | 接続中のスマートフォンが 1 件 |
| `phone dial <num> --yes` | 実発信し、`dialing` → `active`（または `ringing`） |
| 着信 | `watch` に `ringing`（incoming）が出る |
| `phone answer` | `active` になる |
| `phone hangup` | `ended` になり、`calls` が空になる |

## 8. トラブルシューティング

| 症状 | 確認すること |
|---|---|
| `hfp_unavailable` | PipeWire Telephony も oFono も見えていない。§0 と §3 を確認 |
| `pipewire: command not found` | PipeWire 未インストール。§0 の Debian 手順を実行 |
| `no_device` | `GetModems` が空。スマホの「通話」プロファイル、Bluetooth 接続を確認 |
| `dbus_error` / `invalid_state` | スマホ側の通話状態と競合している。スマホ画面を確認 |
| `dial_timeout` | Dial は受け付けたが通話が見えない。スマホ画面と `phone status` を確認 |
| 番号が `unknown` | ネットワークが発信者番号を返していない。仕様上の制限 |
| 音声が PC から出ない | `--audio` を付けたか、`wpctl status` に Sinks/Sources があるか確認。§6 を参照 |
| `failed to activate HFP call audio` | 通話が `active` か、PipeWire 1.4 以降か確認。`journalctl --user -u wireplumber -b` を見る |
| PulseAudio が残っている | `LANG=C pactl info` のサーバー名を確認し、§6.1 の切り替えを実行 |
| 応答が遅い | 状態取得は 500ms 間隔のポーリング |

既知の制限:

- 同時通話は 1 本のみ（最初の Audio Gateway / 通話のみ扱う）
- 保留（held）は `active` として表示する
- 複数のスマートフォンが接続されている場合、最初の 1 台のみ使う
- 状態通知は D-Bus シグナルではなくポーリング
- `--audio` の音声ルーティングは PipeWire + WirePlumber 前提（oFono では無効）
- 音声のサンプルレート・コーデックは HFP 側の交渉に依存する

## 9. ソフトウェアだけで確認する

実機なしでバックエンドの配線を確認するには、偽の Telephony サービスを使います。
既定では PipeWire と同じ辞書形式 (`a{oa{sv}}`) を返します。

```sh
dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py &
  ./target/debug/phoned --backend hfp &
  sleep 1
  ./target/debug/phone status
  ./target/debug/phone dial +819012345678 --yes
  sleep 1
  ./target/debug/phone status
  ./target/debug/phone hangup
'
```

oFono 形式 (`a(oa{sv})`) も試す場合:

```sh
CALLI_FAKE_OFONO_COMPAT=1 dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py &
  ./target/debug/phoned --backend hfp &
  sleep 1
  ./target/debug/phone devices
  ./target/debug/phone dial +819012345678 --yes
'
```

着信も試す場合:

```sh
CALLI_FAKE_INCOMING_SECONDS=5 dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py &
  ./target/debug/phoned --backend hfp &
  sleep 6
  ./target/debug/phone status
  ./target/debug/phone answer
  ./target/debug/phone hangup
'
```

`--audio` の配線も偽サービスで確認できます。偽サービスのログに
`fake: transport activated` が出れば、バックエンドが
`AudioGatewayTransport1.Activate` を呼べています:

```sh
dbus-run-session -- bash -c '
  python3 scripts/fake-telephony.py > fake.log 2>&1 &
  ./target/debug/phoned --backend hfp --audio > phoned.log 2>&1 &
  sleep 1
  ./target/debug/phone dial +819012345678 --yes
  sleep 3
  ./target/debug/phone hangup
  cat fake.log
'
```

必要なもの: `python3-dbus`、`python3-gi`（PyGObject）。

## 10. 検証記録

実機で確認したら、環境と結果をここに追記してください。

| 日付 | PC / distro | PipeWire or oFono | スマホ | 結果 |
|---|---|---|---|---|
| 2026-12-10 | Linux (x86_64) | 偽 D-Bus サービス（PipeWire 辞書形式） | なし | 制御フロー OK（実機未検証） |
| 2026-12-10 | Linux (x86_64) | 偽 D-Bus サービス（oFono 配列形式） | なし | 制御フロー OK（実機未検証） |
| 2026-12-10 | Debian 13 (x86_64) | 未インストール | 未ペアリング | `org.pipewire.Telephony` なしを確認 |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire 1.4.2 + WirePlumber 0.5.8（TTY、seat-monitoring 無効化） | 未ペアリング | Telephony サービスと空の `GetModems` を確認 |
| 2026-12-10 | Debian 13 (x86_64) | PipeWire 1.4.2 + WirePlumber 0.5.8 | Android 10 端末 | `phone devices` / `status` で `ag1` を検出。発信 (`dial` → `active` → `hangup` → `ended`) は OK。`--audio` は `invalid_state` の後に Activate 成功。着信・応答・音声ルーティングは未テスト |
| 2026-12-10 | Linux (x86_64) | 偽 PipeWire Telephony + `--audio` | なし | `AudioGatewayTransport1.Activate` の呼び出しを確認（実音声なし） |
