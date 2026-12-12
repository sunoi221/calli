[English](../network-audio.md) | **日本語**

# ネットワーク音声 (Windows / SSH)

通話音声を、Debian マシンのスピーカー/マイクではなく、SSH トンネル経由の
Windows ブラウザで聞き話すための MVP です。

> **状態: MVP。** 16 kHz mono PCM を WebSocket で送る最小実装です。
> 実通話（Android 10 端末 + Windows ブラウザ、SSH トンネル）で双方向の送受話と
> 明瞭な音質を確認済みです。接続は起動ごとのトークンと Origin 検査で保護します。
> Opus 圧縮、ペアリング、複数クライアント、自動再接続は未実装です。

## 構成

```
Windows ブラウザ
  │  http://127.0.0.1:8765/  (HTML + WebSocket)
  │  SSH トンネル -L 8765:127.0.0.1:8765
  ▼
Debian: calli audio
  │  phoned の watch で通話状態を監視
  │  active の間だけ pw-cat を起動
  ├─ pw-cat --record ... --target bluez_input.*  ──▶ ブラウザへ PCM
  └─ pw-cat --playback ... --target bluez_output.* ◀── ブラウザのマイク PCM
  ▼
PipeWire の HFP SCO ノード（phoned --backend hfp --audio が Activate）
```

`phoned` が HFP の SCO トランスポートを `Activate` し、PipeWire が
`bluez_input.*` / `bluez_output.*` ノードを作ります。`calli audio` は
そのノードを `pw-cat` で直接読み書きするため、PC の既定スピーカー/マイクに
依存しません。

`pw-cat` には `--raw` を付けて起動します。これがないと、playback 側は
stdin のファイルヘッダを読もうとしてブロックし、最初の PCM が届くまで
PipeWire にストリームを作りません（＝電話側が無音のまま）。さらに
`calli audio` はブラウザからフレームが来ない間も 20 ms ごとに無音を
書き込み、ストリームとリンクを維持します。

## 前提

- Debian 側で PipeWire が動作している
- `pw-cat` と `pw-dump` が使える（`pipewire-bin` に含まれる）
- スマートフォンが HFP で接続され、PipeWire Telephony が見えている
- `phoned --backend hfp --audio` で起動している
- Windows 側に OpenSSH クライアント（Windows 10/11 標準）と
  Chrome / Edge / Firefox のいずれかがある

`pipewire-audio` は、PC のローカルスピーカー/マイクも使う場合に必要です。
ネットワーク音声だけなら、HFP の SCO ノードが存在すれば試せます。

## 起動

### 0. ビルド

```sh
cargo build --release
```

以降の例は `target/release/` のバイナリを使います。debug ビルドしかない場合は
`target/release/phoned` が見つからないため、この手順を先に実行してください。

### 1. Debian: デーモン

```sh
./target/release/phoned --backend hfp --audio
```

起動ログに次のような表示が出ることを確認します:

```text
hfp: using org.pipewire.Telephony on the session bus (1 audio gateway(s))
hfp: HFP call audio activation enabled
```

`calli serve --backend hfp --audio` でも同じです。

### 2. Debian: 音声サーバ

別ターミナルで:

```sh
./target/release/calli audio
```

既定では `127.0.0.1:8765` を待ち受けます。変更する場合:

```sh
./target/release/calli audio --listen 127.0.0.1:9000
```

起動ログ:

```text
audio: serving http://127.0.0.1:8765
audio: open http://127.0.0.1:8765/#token=3f9c0d...
audio: from another machine, open the same URL through an SSH tunnel
```

`#token=` 以降は起動ごとに変わるアクセストークンです。ブラウザではこの URL を
そのまま開いてください。固定したい場合は `--token` または環境変数
`CALLI_AUDIO_TOKEN` で指定できます。

### 3. Windows: SSH トンネル

PowerShell またはコマンドプロンプトで:

```powershell
ssh -L 8765:127.0.0.1:8765 user@debian-host
```

`-L` の左側が Windows のポート、右側が Debian 側のアドレスです。
`calli audio --listen` を変えた場合は両方合わせてください。

### 4. Windows: ブラウザ

`calli audio` が表示した URL（`#token=...` 付き）を開きます:

```text
http://127.0.0.1:8765/#token=3f9c0d...
```

1. 「接続」を押す
2. マイクの使用を許可する
3. Debian 側で発信する

```sh
./target/release/calli dial +819012345678 --yes
```

通話が `active` になると、`calli audio` 側に次のようなログが出ます:

```text
audio: recording from bluez_input.AA_BB_CC_DD_EE_FF.headset-audio-gateway
audio: playing to     bluez_output.AA_BB_CC_DD_EE_FF.headset-audio-gateway
audio: bridge started
```

ブラウザの状態表示が「in call (audio bridge connected)」に変わります。
通話を終了すると自動でブリッジが止まります。

## ローカル音声との分離

通話中、WirePlumber は SCO ノードを PC の既定スピーカー/マイクに自動接続します:

```text
bluez_input（相手の声） → PC のスピーカー
PC のマイク → bluez_output（相手へ）
```

ブラウザで送受話する場合、この2本があると

- 相手の声が PC のスピーカーから鳴り、PC のマイクがそれを拾って相手に戻る（ハウリング）
- 部屋の雑音がそのまま相手に届く

という状態になり、「駅の中にいるみたい」と形容される騒音になります。

`calli audio` は通話中、SCO ノードと `alsa_*` デバイスのリンクを自動的に外します
（2秒ごとに再確認）。ログには次が出ます:

```text
audio: detached 2 local audio link(s); use --local-audio to keep them
```

PC のスピーカー/マイクでも同時に通話したい場合は `--local-audio` を付けます:

```sh
./target/release/calli audio --local-audio
```

## 音声形式

| 項目 | 値 |
|---|---|
| サンプルレート | 16 kHz |
| チャンネル | 1 (mono) |
| サンプル形式 | signed 16-bit little-endian |
| フレーム長 | 20 ms = 320 samples = 640 bytes |
| 転送 | WebSocket binary frame |
| 帯域の目安 | 片方向 約 256 kbit/s（PCM、ヘッダ除く） |

ブラウザ側は AudioWorklet でマイクを 16 kHz に変換し、受信 PCM を
AudioContext のレートに戻して再生します。SSH トンネルは圧縮しないため、
WAN 経由の SSH では帯域に注意してください。

### 音質とマイク感度

- 48 kHz などの環境から 16 kHz へ落とすときは、7 kHz のローパス
  （15 タップの窓関数付き sinc）を通してから間引きます。これがないと
  8 kHz 以上の成分が折り返し、シャリシャリした雑音になります。
- ブラウザの `autoGainControl` と `noiseSuppression` は無効にしています
  （自動ゲインは音割れとポンピングの原因、ノイズ抑制は声をこもらせます）。
- ページの「マイク感度」スライダーで入力ゲインを調整できます。
  目安は、話しているときの表示が **-18〜-12 dBFS** 程度。
  `0 dBFS` や「⚠️ 音割れ」が出るなら感度を下げてください。
- 送信側は 200 ms のジッタバッファを持ち、届いたフレームを順番に
  20 ms 間隔で送ります。ネットワークの揺らぎで音が途切れる場合は
  `crates/audio/src/bridge.rs` の `MAX_QUEUED` を増やせます（遅延と
  引き換え）。

## ノードの自動検出

`calli audio` は `pw-dump` から HFP の SCO ノードを探します。
ノード名の `bluez_input` / `bluez_output` を最優先で向きを決めます:

- `bluez_input...` → 電話のマイク（capture）
- `bluez_output...` → 電話への再生（playback）

`media.class` は環境によって `Audio/Source` / `Audio/Sink` だったり
`Stream/Output/Audio` / `Stream/Input/Audio` だったりするため、名前が
`bluez_*` でない場合のフォールバックとして使います。
`headset-audio-gateway` を含むノードを優先し、A2DP の `bluez_input` /
`bluez_output` は低い優先度で扱います。

通話中にノードが見つからない場合、`calli audio` のログにはその時点の
Bluetooth 音声ノードが一覧表示されます:

```text
audio: waiting for HFP audio nodes: no HFP call audio source found; ...
(Bluetooth audio nodes: bluez_input....0 [Stream/Output/Audio])
```

複数のスマートフォンが接続されている場合や、名前が想定と違う場合は
明示的に指定できます（名前は環境によって異なります）:

```sh
# ノード名は通話中に pw-dump で確認する
./target/release/calli audio \
  --capture-node bluez_input.AA_BB_CC_DD_EE_FF.0 \
  --playback-node bluez_output.AA_BB_CC_DD_EE_FF.1
```

```sh
pw-dump | grep -E 'node.name|media.class' | grep -iE 'bluez|headset|hfp|sco'
```

## セキュリティ

- 既定のバインドは `127.0.0.1` です。SSH トンネル経由でのみ到達できます。
- `/ws` は起動ごとに生成される 128 bit のトークン（`?token=`）がないと接続できません（401）。
  ページにはトークンを URL のフラグメント（`#token=`）で渡すので、サーバのログや Referer には残りません。
- `/ws` は `Origin` ヘッダが配信元ホストと一致しない接続を拒否します（403）。
  同じブラウザで開いた他の Web サイトから `ws://127.0.0.1:8765/ws` に接続して、
  通話音声を盗聴・注入されること（クロスサイト WebSocket ハイジャック）を防ぎます。
- 通信は暗号化されません。`--listen 0.0.0.0:8765` などで LAN に直接公開しないでください
  （ループバック以外を指定すると起動時に警告を出します）。
- ブラウザとサーバ間は SSH トンネルの中でだけ流れます。SSH 自体の認証・暗号化に依存します。
- マイクを許可するのは、自分が開いた `http://127.0.0.1:8765/` だけにしてください。

## トラブルシューティング

### `no HFP call audio source found`

- 通話が `active` になっているか確認する
- `phoned` を `--backend hfp --audio` で起動したか確認する
- `calli audio` のログに `waiting for HFP audio nodes` が出続ける場合:

```sh
wpctl status | sed -n '1,45p'
pw-dump | grep -E 'node.name|media.class' | grep -i bluez
```

SCO ノードは `Activate` の直後にはまだ存在しないことがあります。
`calli audio` は 500ms ごとに再試行します。

### `failed to start pw-cat`

```sh
which pw-cat
pw-cat --version
```

`pipewire-bin` が入っているか確認してください。

### 音が聞こえない / マイクが届かない

- ブラウザのタブがミュートされていないか
- ページの「ミュート」がオンになっていないか
- 音量スライダーが 0 になっていないか
- 通話が `active` か（`calli status`）
- `calli audio` に `bridge started` が出ているか

通話中に `pw-link -l | grep -A2 pw-cat` を実行し、playback 用 `pw-cat` が
`bluez_output...` に入力リンクされているか確認してください。リンクが無い、
または `pw-cli ls Client` に playback の `pw-cat` が出てこない場合は、
古い `calli audio` が動いています。`--raw` 対応のバイナリで起動し直してください。

### 電話側にだけ音が届かない

`pw-cat --playback` に `--raw` が付いているか確認してください。`--raw` が無いと
pw-cat は stdin のヘッダを待ってブロックし、ストリームを作りません。

### Debian 側のスピーカーからも通話音が出る

`calli audio` は通話中に SCO ノードと `alsa_*` のリンクを外すため、通常は
PC からは鳴りません。`--local-audio` を付けた場合だけローカルにも流れます。
逆に、PC でも鳴らしたいのに鳴らない場合は `--local-audio` を確認してください。

### ハウリングする

PC のスピーカーとマイクを同時に使うとハウリングします。ヘッドセットを使ってください。
ブラウザ側では `echoCancellation` を有効にしていますが、根本的な対策はヘッドセットです。

### `busy: another audio client is already connected`

MVP は 1 クライアントのみです。他のタブやブラウザを閉じてから再接続してください。

### 遅延が大きい

- `pw-cat` は `--latency 20ms` で起動しています
- ブラウザの AudioContext とリングバッファに多少の遅延があります
- SSH の RTT が大きい場合は、それ以上に遅くなります
- 必要なら `crates/audio/src/bridge.rs` の `--latency` を調整してください

### ブラウザがマイクを許可しない

`http://127.0.0.1` は secure context として扱われるため、通常は許可できます。
`localhost` でも可。HTTPS や別ホスト名にしていないか確認してください。

## 制限

- PCM 非圧縮のため、Opus より帯域を使う
- 同時接続は 1 クライアント
- 認証は起動ごとのトークンのみ（ペアリングなし）
- ブラウザの自動再接続なし（ページの「接続」を押し直す）
- 録音・文字起こし・DTMF は未実装
- 長時間（数十分以上）の安定性は未検証
- 遅延は SSH の RTT と 200ms のジッタバッファに依存する

## 実機なしで試す

`scripts/fake-audio/` に、偽の `pw-dump` / `pw-cat` と最小の WebSocket クライアントが
あります。実機や PipeWire の SCO ノードなしで、次の配線を確認できます:

- `calli audio` の HTML 配信と `/ws` upgrade
- `active` でブリッジが始まり、640 バイトの PCM が流れる
- ブラウザ相当のクライアントからのマイク PCM が `pw-cat` playback に届く
- 通話終了でブリッジが止まる

```sh
chmod +x scripts/fake-audio/pw-cat scripts/fake-audio/pw-dump scripts/fake-audio/ws_client.py
export PATH="$PWD/scripts/fake-audio:$PATH"
export CALLI_SOCKET=/tmp/calli-fake-audio.sock
export CALLI_FAKE_PLAYBACK=/tmp/calli-fake-audio.pcm
export CALLI_AUDIO_TOKEN=test-token   # 固定トークン (省略時は起動ごとにランダム)
rm -f "$CALLI_SOCKET" "$CALLI_FAKE_PLAYBACK"

./target/debug/phoned --backend mock &
./target/debug/calli audio --listen 127.0.0.1:18765 &
sleep 1
./target/debug/calli dial +819012345678 --yes
sleep 2
python3 scripts/fake-audio/ws_client.py 18765 2
./target/debug/calli hangup
```

詳細は `scripts/fake-audio/README.md` を参照してください。
実音声・実機の確認は下のチェックリストで行います。

## 手動確認チェックリスト

実機で確認するときは、以下を `docs/ja/PROGRESS.md` の記録表に追記してください。

- [ ] `calli audio` が起動し、`http://127.0.0.1:8765/` が開ける
- [ ] ブラウザで「接続」でき、マイク権限を許可できる
- [ ] 発信して `active` になると `bridge started` が出る
- [ ] 相手の声が Windows のスピーカー/ヘッドセットから聞こえる
- [ ] Windows のマイク音声が相手に届く
- [ ] 切断すると `bridge stopped` が出て、次の通話でも再び動く
- [ ] 着信 (`answer`) でも同じように動く（別の電話番号が必要）

## 検証記録

| 日付 | 環境 | 内容 | 結果 |
|---|---|---|---|
| 2026-12-10 | Linux (x86_64) | mock + `scripts/fake-audio` (偽 `pw-dump` / `pw-cat`) + WebSocket クライアント | 640 バイトの PCM フレームを双方向に確認。HTML と upgrade も OK（実音声なし） |
| 2026-12-10 | Debian 13 + Android 10 端末 (HFP) | 実通話で SCO ノード検出 | `bluez_input....0` / `bluez_output....1` を検出し `bridge started` まで確認 |
| 2026-12-10 | Debian + Android 10 端末 + Windows ブラウザ（SSH） | 実通話で双方向送受話 | 相手の声がブラウザで聞こえ、こちらの声も明瞭に届くことを確認。`detached 4 local audio link(s)` でローカル経路を分離 |
