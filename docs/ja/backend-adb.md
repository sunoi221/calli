[English](../backend-adb.md) | **日本語**

# adb バックエンド（Android、アプリ不要）

`calli serve --backend adb` は、Android 端末を **adb のシェルコマンドだけ**で操作します。
端末にアプリを入れる必要はありません。USB でも、ネットワーク越し（`adb connect` /
ワイヤレスデバッグ）でも使えます。

**状態: 実験的。** Android 10 端末 で発信・状態検出・切断を確認しました
（下の記録表）。**着信・応答は未検証です。** キーイベントや `dumpsys` の出力は
機種・Android バージョンで変わるため、確認した機種以外を対応とは書きません。

## 仕組み

| 操作 | 端末上で実行するコマンド |
|---|---|
| 発信 | `am start -a android.intent.action.CALL -d tel:<番号>` |
| 応答 | `input keyevent KEYCODE_CALL` |
| 切断 | `input keyevent KEYCODE_ENDCALL` |
| 状態 | `dumpsys telephony.registry` を 700ms 間隔でポーリング |
| 端末一覧 | `adb devices -l` |

- `mCallState` (0: 待機 / 1: 着信 / 2: 通話中) と、あれば
  `mForegroundCallState` / `mPreciseCallState` の `Foreground call state`
  (3: 発信中 / 4: 相手呼び出し中 / 1: 通話中) から状態を決めます。
  後者が無い古い端末では、オフフック = `active` として扱います。
- 着信番号は `mCallIncomingNumber` から読みます（Android 12 以降は空のことがあります）。
- デュアル SIM では `Phone Id=N` ごとのブロックのうち、通話のある最初のものを使います。
- 番号は `0-9 * # +` のみ受け付けます（シェルへの注入を防ぐため）。

### Shizuku との関係

Shizuku がアプリに与える権限は adb の `shell` ユーザーと同じです。このバックエンドの
コマンド一式はそのまま、将来の「端末上で Shizuku を使って動くエージェント
（`backend-android`）」でも使える想定です。まずは PC 側から adb で直接叩く形で、
アプリなしの最小構成にしています。

### できないこと

- **通話音声は扱えません。** adb では通話音声を取得できないため、音声が必要なら
  `hfp` バックエンド（Bluetooth）を使うか、将来の Android アプリを待ってください。
- 画面ロック中や、SIM 選択ダイアログが出る端末では発信が止まることがあります。
- `KEYCODE_CALL` で応答できない機種があります（その場合は `answer_failed`）。
- **DTMF (`calli dtmf`) は非対応**です（`not_supported`）。`input keyevent` の数字キーは
  通話画面のダイヤルパッドが開いているときしか届かず、確実に送れないためです。
  DTMF が必要なら `hfp` バックエンドを使ってください。

## 使い方

```sh
# 端末で「USB デバッグ」を有効にし、PC で許可する
adb devices

./target/debug/calli serve --backend adb
# 複数台つないでいる場合
./target/debug/calli serve --backend adb --adb-serial 0123456789ABCDEF
# adb の場所を指定する場合
CALLI_ADB=/opt/platform-tools/adb ./target/debug/calli serve --backend adb

# 別ターミナルで
./target/debug/calli devices
./target/debug/calli watch
./target/debug/calli dial 117      # 確認プロンプトが出ます
./target/debug/calli hangup
```

### 電話を Windows につなぎ、Debian から SSH で作業する場合

電話を Windows（Android Studio の adb）に USB 接続したまま、Debian 上の calli から
使えます。adb サーバーを LAN に公開せず、SSH の逆方向ポート転送を使います。

```powershell
# Windows: 電話が見えることを確認（adb サーバーが 127.0.0.1:5037 で起動する）
& "$env:LOCALAPPDATA\Android\Sdk\platform-tools\adb.exe" devices
# Debian の 15037 番を Windows の adb サーバーへ転送して SSH 接続
ssh -R 15037:127.0.0.1:5037 <user>@<debian>
```

```sh
# Debian
export ANDROID_ADB_SERVER_PORT=15037
adb devices                                  # Windows につないだ電話が見える
./target/debug/calli serve --backend adb
```

- 15037 番にしているのは、Debian 側の adb（5037 番）と衝突させないためです。
- この環境変数のまま `adb kill-server` すると Windows の adb サーバーが止まります。
- SSH を切ると転送も切れます。
- 別のデーモン（例: HFP）が既定のソケットで動いている場合は、
  `CALLI_SOCKET=$XDG_RUNTIME_DIR/calli/adb.sock` を `calli serve` と各 `calli`
  コマンドの両方に設定してください。

ネットワーク越しに使う場合は、端末のワイヤレスデバッグか `adb tcpip 5555` の後に
`adb connect <端末IP>:5555` してから同じように起動します。adb の通信は暗号化・
認証が弱いので、信頼できる LAN か VPN 内に限定してください。

## 偽 adb で試す（端末なし）

```sh
export CALLI_ADB=$PWD/scripts/fake-adb/adb
./target/debug/calli serve --backend adb &
./target/debug/calli dial --yes +81312345678   # 1.5 秒後に active
./target/debug/calli hangup
scripts/fake-adb/adb ring 09011112222          # 着信を発生させる
./target/debug/calli answer
```

自動テスト: `cargo test -p calli-backend-adb`（python3 が必要。実機不要）。

## 実機検証の記録

| 日付 | 端末 / Android | 発信 | 切断 | 着信検出 | 応答 | 備考 |
|---|---|---|---|---|---|---|
| 2026-12-11 | Android 10 端末（Windows に USB 接続、SSH 逆転送で Debian から操作） | OK（`dial` で発信画面が開き発信） | おそらく OK（`hangup` 後に `ended`。相手が応答していない通話での確認が中心） | 未検証 | 未検証 | 発信は `ringing`（相手呼び出し中）→ `active` → `ended` を検出。`dialing` は 0.7 秒ポーリングより短く表示されない。手での発信が `incoming` と表示される不具合を修正済み |
