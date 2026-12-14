[English](../protocol.md) | **日本語**

# calli 制御プロトコル v2

`phoned` とクライアント (`calli` CLI など) の間の制御プレーン仕様です。

- トランスポート: Unix ドメインソケット、または TCP (`tcp:HOST:PORT`)
  - Linux のデフォルトは Unix ソケット、Windows のデフォルトは
    `tcp:127.0.0.1:9765`。メッセージ形式は同じです。
- フレーミング: 改行区切り JSON (NDJSON)。1 行 = 1 JSON オブジェクト。
  空行以外で JSON オブジェクトでない行はプロトコルエラーです。デーモンは
  `bad_request` を返して接続を閉じます。
- 文字コード: UTF-8
- バージョン: `PROTOCOL_VERSION = 2`

### 変更履歴

- v2 (2026-12-11): `dtmf` コマンドを追加。エラーコード `invalid_dtmf` / `not_active` /
  `not_supported` を追加。既存のコマンドと形式は v1 と同じ（追加のみ）。
- v1 (2026-12-10): 初版。

> 制御プレーンの WebSocket 化、認証、ペアリングは未実装です (§8 ロードマップ 3)。
> TCP トランスポートには認証も暗号化もないため、ループバックか SSH トンネル /
> VPN に限定してください。詳細は [`windows.md`](windows.md)。

## リクエスト

クライアントが 1 行送るごとに 1 コマンドを実行します。
`id` はクライアントが決める任意の整数で、レスポンスにそのまま返ります。

デーモンは不正な行を読み飛ばしません。空行以外で JSON オブジェクトでない行を
受け取ると、`bad_request` を返して接続を閉じます。これにより、Web ページが
TCP 制御ポートへ POST し、HTTP のリクエスト行とヘッダを無視させたうえで
リクエスト本文のコマンドを実行させる、という攻撃も成立しません。

```json
{"id":1,"cmd":"status"}
```

| `cmd` | 追加フィールド | 内容 |
|---|---|---|
| `ping` | - | 疎通確認 |
| `status` | - | デーモン・バックエンド・現在の通話 |
| `devices` | - | 利用可能なデバイス一覧 |
| `calls` | - | 通話一覧 (現状は最大 1 件) |
| `dial` | `number` | 発信 |
| `answer` | - | 応答 |
| `hangup` | - | 切断 |
| `dtmf` | `digits` | 通話中に DTMF トーンを送る (v2) |
| `watch` | - | イベント購読開始 |

`number` は数字、`+`、`*`、`#`、`-`、空白、`(`、`)` のみ許可されます (最大 32 文字)。

`digits` は `0-9`、`*`、`#`、`A-D`（小文字可、大文字に変換）を 1〜64 文字。
通話が `active` のときだけ送れます。

```json
{"id":7,"cmd":"dtmf","digits":"1#"}
```

## レスポンス

成功:

```json
{"id":1,"ok":true,"data":{...}}
```

失敗:

```json
{"id":2,"ok":false,"error":{"code":"busy","message":"another call is already in progress","hint":"hang up the current call first: `calli hangup`"}}
```

主なエラーコード:

| code | 意味 |
|---|---|
| `bad_request` | JSON が不正、または行が長すぎる |
| `invalid_number` | 発信番号が不正 |
| `busy` | すでに通話中 |
| `no_call` | 通話が存在しない |
| `already_active` | すでに通話中で応答できない |
| `not_implemented` | バックエンドが未実装 |
| `hfp_unavailable` | PipeWire Telephony も oFono も見つからない |
| `no_device` | 接続中のスマートフォンがない |
| `no_incoming_call` | 応答できる着信がない |
| `invalid_state` | 電話機側の状態と操作が矛盾している |
| `dial_timeout` | 発信コマンドは受け付けたが通話が現れない |
| `dbus_error` | D-Bus 呼び出しが失敗した |
| `protocol_error` | Telephony サービスから想定外の応答 |
| `invalid_dtmf` | DTMF の文字列が不正 (v2) |
| `not_active` | 通話がまだ `active` ではない (v2) |
| `not_supported` | このバックエンドはその操作に対応していない (v2。例: adb の DTMF) |
| `internal` | サーバー内部エラー |

デーモンと通信する前後で CLI 自身が検出したエラーも、同じ
`{"ok": false, "error": { ... }}` の形で出力します。そのため `--json` は
常に 1 つの JSON オブジェクトを出力します:

| code | 意味 |
|---|---|
| `connect_failed` | `phoned` に接続できない（終了コード 3） |
| `invalid_endpoint` | `--socket` / `CALLI_SOCKET` が不正なエンドポイント |
| `client_error` | その他のクライアント側の失敗（応答の破損、確認なしの発信など） |

## データ型

### CallInfo

```json
{
  "id": "call-1",
  "number": "+819012345678",
  "direction": "outgoing",
  "state": "dialing",
  "started_at": 1765340000000
}
```

- `direction`: `incoming` | `outgoing`
- `state`: `dialing` | `ringing` | `active` | `ended`
- `started_at`: Unix ミリ秒
- `id`: バックエンドが割り当てる通話 ID。`mock` は `call-1`、`hfp` は D-Bus の
  オブジェクトパス（例: `/org/pipewire/Telephony/ag0/call0`）になる。クライアントは
  不透明な文字列として扱うこと。

### status の `data`

```json
{
  "daemon_version": "0.1.0-alpha",
  "protocol_version": 2,
  "backend": "mock",
  "call": null
}
```

### devices の `data`

```json
{"devices":[{"id":"mock-0","name":"Mock phone (simulated)","backend":"mock","state":"mock"}]}
```

### calls の `data`

```json
{"calls":[]}
```

### dial / answer / hangup の `data`

```json
{"call":{ ... CallInfo ... }}
```

### dtmf の `data`

```json
{"call":{ ... CallInfo ... },"digits":"1#"}
```

## イベント (`watch`)

`watch` を送ると、まず通常の成功レスポンスが返り、その後同じ接続にイベントが流れます。
イベントは `seq` (デーモン起動ごとの連番) を持ちます。

```json
{"seq":1,"event":"call_updated","data":{"id":"call-1", ...}}
{"seq":2,"event":"call_ended","data":{"id":"call-1","state":"ended", ...}}
```

- `call_updated`: 通話の作成・状態変化
- `call_ended`: 通話終了。以降その通話はアクティブではない
- 切断や遅延でイベントを取りこぼす可能性があるため、クライアントは再接続時に `status` で
  スナップショットを取り直すこと。

## 未決事項

- WebSocket / gRPC の採用
- 認証・ペアリング方式
- 通話音声 (Opus 16 kHz mono / 20 ms) の転送方式と `AudioTransport`
