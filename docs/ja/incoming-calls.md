[English](../incoming-calls.md) | **日本語**

# 着信の設計と実機テスト手順

> 状態: **設計のみ**。制御フローは偽 D-Bus サービスで確認済みだが、
> 実機の着信は未検証（2台目の電話番号が必要）。
> この文書は「テストできる日になったら何をするか」を残すためのもの。

## 1. スコープ

- スマートフォンへの着信を `calli` で検知する
- `phone answer` で応答する
- `phone hangup` で拒否する / 通話を切る
- 応答後に HFP 音声を PC（ブラウザ）へ引き込み、そのまま通話する
- 自動応答・複数同時着信（キャッチホン）・転送は対象外

## 2. 現在の実装状況

| 機能 | 状態 |
|---|---|
| 着信検知（`GetCalls` の `incoming` → `Ringing`） | 実装済み（偽サービスで確認） |
| `Direction::Incoming` の判定 | 実装済み（状態名から推定） |
| `phone watch` への `call_updated` イベント | 実装済み |
| `phone answer`（`VoiceCall.Answer`） | 実装済み（偽サービスで確認） |
| `phone hangup` で ringing を拒否 | 実装済み（`Hangup` を呼ぶ。実機未確認） |
| 応答後の HFP 音声 `Activate` | 実装済み（発信で実機確認済み） |
| `phone audio` の自動ブリッジ開始 | 実装済み（発信で実機確認済み） |
| **実機での着信・応答** | **未検証** |

偽サービスでの確認方法:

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

## 3. 着信の流れ

```text
相手が発信
  ▼
Android (AG) が RING / +CLIP を受信
  ▼
PipeWire Telephony が call オブジェクトを作る
  state = "incoming"
  ▼
phoned: 500ms ごとの Refresh で GetCalls
  state "incoming" → CallState::Ringing
  Direction::Incoming
  ▼
イベント call_updated を watch 購読者へ
  ▼
phone answer → VoiceCall.Answer
  ▼
state "active" → CallState::Active
  ▼
phoned --audio: AudioGatewayTransport1.Activate（invalid_state は再試行）
  ▼
PipeWire に bluez_input / bluez_output が出現
  ▼
phone audio: ノードを検出して pw-cat を起動（bridge started）
  ▼
ブラウザ: "in call with +81... (audio active)"
```

### 状態の対応表

| PipeWire Telephony | calli | 意味 |
|---|---|---|
| `incoming`, `waiting` | `ringing` | 着信中（`waiting` は保留/割り込み） |
| `alerting` | `ringing` | 発信先を呼び出し中 |
| `dialing` | `dialing` | 発信処理中 |
| `active`, `held` | `active` | 通話中 |
| `disconnected` | `ended` | 終了 |

`incoming` / `waiting` は `Direction::Incoming`、それ以外は `Outgoing` と推定する。

## 4. 設計判断

### 4.1 自動応答はしない

着信は必ず `phone answer` で応答する。`calli` は汎用 CLI/API なので、
勝手に通話を成立させるのは危険（なりすまし・誤応答）。自動応答が欲しい
ユースケースは `adapters/` 側で `watch` → `answer` を組む。

### 4.2 `answer` に確認プロンプトは付けない

`dial` は誤発信のコストが大きいので `--yes` を要求するが、`answer` は
「今鳴っている電話に出る」という意図が明確で、`hangup` で戻せる。
プロンプトを挟むと着信を取り逃すため、現状どおり即応答とする。

### 4.3 拒否は `hangup` を使う

`VoiceCall.Hangup` は ringing 中の call にも有効で、電話側の着信を止める。
CLI を増やさず `phone hangup` で「拒否」も「切断」も表現する。
将来、意図を明示したい場合に備えて `reject` をエイリアスとして足す余地を残す
（同じ `Hangup` を呼ぶだけ）。

### 4.4 単一通話のみ

`calls` は 1 本だけ追跡する。キャッチホン（`waiting`）が来た場合は
`Ringing` として見えるが、複数通話の切替（`SwapCalls`）は実装しない。
`hangup` は現状すべての call に対して `Hangup` を呼ぶ。

### 4.5 音声の引き込みは `--audio` のときだけ

`phoned --backend hfp --audio` のとき、**active になった通話は発信/着信を
問わず** SCO を `Activate` する。つまり電話機側で応答しても PC に音声が来る。
これは「PC の前で電話に出る」用途では便利だが、電話を耳に当てて出た場合は
音声が PC に移る。将来 `--audio=auto|manual` を追加し、`manual` では
`phone answer` / `phone dial` 経由のときだけ Activate する。

### 4.6 着信音・通知はコアの外

`calli` はイベントを出すだけ。デスクトップ通知、Slack/Telegram 通知、
ブラウザの着信音はアダプタ側の責務とする（calli 本体はイベントを出すだけ）。

### 4.7 応答後の状態遷移は楽観的

`answer` は最大 3 秒 `active` を待ち、来なければ楽観的に `active` を返す
（現状の実装）。実機で `Answer` が返っても `active` にならないケースが
あれば、ここを厳密化する。

## 5. テストできる日までにやっておくこと（任意）

必須ではない。実機テストを止めないために、余裕があれば。

- [ ] `phone reject` を `hangup` のエイリアスとして追加（意図が読みやすい）
- [ ] `--audio=auto|manual` の追加（4.5）
- [ ] `phoned` のログに着信を 1 行出す（現在は音声側だけ）
      `hfp: incoming call from +81...`
- [ ] `docs/ja/hfp-verification.md` の着信節に、この文書へのリンクを追加
- [ ] 偽サービスの着信テストを CI に含めるか検討（実番号は使わない）

## 6. 実機テスト手順（2台目の番号が用意できたら）

### 6.0 前提

- Android と HFP で接続済み（`phone devices` に `ag1` が出る）
- `phoned` と `phone audio` を起動済み
- Windows ブラウザで `http://127.0.0.1:8765/` を開き「接続」済み

```sh
# ターミナル 1
./target/release/phoned --backend hfp --audio

# ターミナル 2
./target/release/phone audio

# ターミナル 3（イベント監視）
./target/release/phone watch
```

### 6.1 着信の検知

別の番号からスマートフォンへ発信する。

期待:

```text
# phone watch
{"seq":1,"event":"call_updated","data":{"id":"...","number":"+81...","direction":"incoming","state":"ringing",...}}

# phone status
ag1/call1 ringing +81... (incoming)
```

確認ポイント:

- 発信から **0.5 秒以内**に `ringing` が出る（ポーリング間隔）
- `number` に相手の番号が入る（非通知なら空 or 非通知表示）
- `phoned --audio` はまだ何もしない（ringing では Activate しない）

### 6.2 応答と音声

```sh
./target/release/phone answer
./target/release/phone status   # active になる
```

期待ログ:

```text
# phoned
hfp: activated HFP call audio        （または "already active"）

# phone audio
audio: call state=active number=+81...
audio: recording from bluez_input...
audio: playing to     bluez_output...
audio: bridge started
audio: detached N local audio link(s); ...
```

ブラウザの表示が `in call with +81... (audio active)` になり、
双方向に会話できること。PC のスピーカーからは鳴らないこと（分離の確認）。

### 6.3 切断

```sh
./target/release/phone hangup
```

期待: `call_ended` イベント、`bridge stopped`、ブラウザが
`waiting for an active call` に戻る。

### 6.4 拒否（ringing のまま hangup）

着信させ、応答せずに:

```sh
./target/release/phone hangup
```

期待: スマートフォンの着信が止まり、相手側は通話にならない。
`call_ended` が出る。

### 6.5 電話機側で応答した場合

着信させ、スマートフォンの画面で応答する（`phone answer` は使わない）。

期待: `phoned` が `active` を検出し、`--audio` により音声が PC に移る。
`phone audio` が `bridge started` になる。

注意: 音声が PC に移るため、スマートフォンを耳に当てていると聞こえない。
これは 4.5 の既知の挙動。`--audio` なしで起動している場合は電話側のまま。

### 6.6 不在着信

着信を放置して相手が切る、または応答せずに相手が切る。

期待: `call_updated` の後 `call_ended`（または `ended`）が出て、
`phone calls` が空になる。

### 6.7 記録すること

`docs/ja/hfp-verification.md` の検証記録表と、この文書の §8 に追記する。

- 端末名 / Android バージョン / PipeWire・WirePlumber のバージョン
- 着信検知までの時間
- `answer` から `active` までの時間
- `Activate` が一発で通ったか、`invalid_state` を何回 retry したか
- 音声の品質（相手の聞こえ方）
- 拒否が相手側からどう見えたか（話中 / 呼び出し継続 など）

## 7. 切り分け

### `ringing` が出ない

```sh
busctl --user call org.pipewire.Telephony /org/pipewire/Telephony/ag1 \
  org.ofono.VoiceCallManager GetCalls
```

- ここに call が出ない → 電話側 or PipeWire の問題（HFP 接続を確認）
- 出るのに calli が見ない → `phone watch` と `phone status` を比較

### `answer` が `no_incoming_call`

- `ringing` の間だけ有効。すでに終了/応答済みでないか確認
- キャッチホン（`waiting`）は `ringing` として見えるが、複数 call の
  選択は未対応

### 応答したのに音声が来ない

- `phoned` に `hfp: activated HFP call audio` が出ているか
- `invalid_state` が続く場合、SCO がまだ用意できていない。
  数秒待っても続くなら `busctl --user get-property ... State` を確認
- `phone audio` に `bridge started` が出ているか
- ノードが見つからない場合は `docs/ja/network-audio.md` の切り分けへ

### 相手に自分の声が届かない / 雑音

`docs/ja/network-audio.md` の「音質とマイク感度」「ローカル音声との分離」を確認。
特に `alsa_*` リンクが残っていないか（`pw-link -l`）。

## 8. 検証記録（実機テスト時に追記）

| 日付 | 端末 / OS | PipeWire | 着信検知 | answer | 音声 | 拒否 | 備考 |
|---|---|---|---|---|---|---|---|
| 未実施 | | | | | | | |
