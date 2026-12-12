[English](../backend-modem.md) | **日本語**

# modem バックエンド（AT コマンド）

`calli serve --backend modem` は、USB/シリアル接続の LTE モジュール
（Quectel、SIMCom、Huawei など）を、3GPP TS 27.007 の標準 AT コマンドで操作します。

**状態: 実験的。** プロセス内の偽モデム（単体テスト）と `scripts/fake-modem.py` でのみ
確認済みです。**実機のモデムでは未検証です。**

## 仕組み

| 操作 | コマンド |
|---|---|
| 初期化 | `ATE0`（エコー無効）、`AT+CLIP=1`、`AT+CMEE=2`（後ろ2つは失敗しても続行） |
| 発信 | `ATD<番号>;`（`;` で音声通話） |
| 応答 | `ATA` |
| 切断 | `AT+CHUP`（失敗したら `ATH`） |
| DTMF | `AT+VTS=<トーン>`（1 文字ずつ） |
| 状態 | `AT+CLCC` を 500ms 間隔でポーリング |
| 端末情報 | `ATI` |

- `+CLCC: <idx>,<dir>,<stat>,<mode>,...` の `stat` を
  0/1 → `active`、2 → `dialing`、3/4/5 → `ringing` に対応させます。`mode` が音声 (0)
  以外の通話は無視します。
- `RING` / `+CLIP` / 相手切断時の `NO CARRIER` などの非同期通知は読み捨て、状態は
  `AT+CLCC` のポーリングで拾います。
- コマンドは 1 本ずつ直列に送ります（ポーリングと操作が混ざらないように）。
- シリアルポートは `stty -F <port> <baud> raw -echo -hupcl` で設定してから開きます
  （追加の crate なし）。

### できないこと

- **通話音声は未対応です。** モデムの音声は USB Audio や PCM など機種ごとに別の
  インターフェースで出てくるため、まだ配線していません。

## 使い方

```sh
# AT ポートは機種で異なります（Quectel は多くの場合 /dev/ttyUSB2）
./target/debug/calli serve --backend modem --modem-port /dev/ttyUSB2
# 速度を変える場合
./target/debug/calli serve --backend modem --modem-port /dev/ttyACM0 --modem-baud 9600
# ser2net などで TCP に出したモデム
./target/debug/calli serve --backend modem --modem-port tcp:192.0.2.30:7777
```

`--modem-port` は環境変数 `CALLI_MODEM` でも指定できます。シリアルポートを開くには
多くの環境で `dialout` グループへの所属が必要です。ModemManager が同じポートを
掴んでいる場合は止めるか、そのモデムを無視させてください。

## 偽モデムで試す（ハードウェアなし）

```sh
python3 scripts/fake-modem.py --listen 127.0.0.1:7777
# 別ターミナル
./target/debug/calli serve --backend modem --modem-port tcp:127.0.0.1:7777
# 別ターミナル
./target/debug/calli dial --yes 0312345678
./target/debug/calli hangup
```

偽モデムの標準入力に `ring 09011112222` と打つと着信、`hangup` と打つと
相手側からの切断を再現できます。

## 実機検証の記録

| 日付 | モデム / ファームウェア | 発信 | 切断 | 着信検出 | 応答 | 備考 |
|---|---|---|---|---|---|---|
| — | 未検証 | | | | | |
