[English](../releases.md) | **日本語**

# リリース

ビルド済みバイナリは
[GitHub Releases](https://github.com/sunoi221/calli/releases) で公開します。
`v0.1.0-alpha` のようなバージョンタグを push すると `Release` ワークフロー
(`.github/workflows/release.yml`) が動きます。タグ（先頭の `v` を除いた部分）と
`Cargo.toml` の workspace バージョンが一致しない場合は、ビルドを中止します。

これらのビルドは **alpha** 版です。実機の電話番号で使う前に README の注意事項を
確認してください。

## 成果物

| ターゲット | アーカイブ |
|---|---|
| Linux x86_64、静的 musl | `calli-<version>-x86_64-unknown-linux-musl.tar.gz` |
| Linux aarch64、静的 musl | `calli-<version>-aarch64-unknown-linux-musl.tar.gz` |
| Windows x86_64、MSVC | `calli-<version>-x86_64-pc-windows-msvc.zip` |

各アーカイブには `calli`、デーモン `phoned`、非推奨の `phone` エイリアス、
`README.md`、`LICENSE`、`THIRD_PARTY_NOTICES.md` が入ります。

各リリースには次も含まれます。

- `SHA256SUMS`: すべてのアーカイブの SHA-256 チェックサム
- Sigstore による署名付き SLSA ビルド来歴証明
  （[`actions/attest@v4`](https://github.com/actions/attest) で生成し、
  リポジトリの GitHub attestations に保存）

## ダウンロードの検証

まずチェックサムを確認します。

```sh
sha256sum --check SHA256SUMS     # Linux
shasum -a 256 --check SHA256SUMS # macOS
```

Windows の場合:

```powershell
Get-FileHash .\calli-<version>-x86_64-pc-windows-msvc.zip -Algorithm SHA256
```

次に GitHub CLI 2.49 以降でビルド来歴を検証します。

```sh
gh attestation verify calli-<version>-x86_64-unknown-linux-musl.tar.gz \
  --repo sunoi221/calli
```

成功すれば、そのアーカイブがタグ付きコミットからこのリポジトリの `Release`
ワークフローで生成されたことが確認できます。

## インストール

Linux:

```sh
tar -xzf calli-<version>-x86_64-unknown-linux-musl.tar.gz
sudo install -m 755 calli-<version>-x86_64-unknown-linux-musl/{calli,phoned} /usr/local/bin/
```

Linux 版は musl に静的リンクされているため、ほとんどのディストリビューションで
動きます。ただし HFP バックエンドと `calli audio` は実行時に PipeWire 1.4+
（または oFono）と `pw-cat` が必要です。

Windows: zip を展開して `calli.exe` / `phoned.exe` を実行してください。
MSVC ランタイムが必要です（通常はインストール済み）。`hfp` と `calli audio` は
Linux 専用です。

> 最初のリリース `v0.1.0-alpha` の Windows zip だけ、`dist\` ディレクトリが
> もう 1 階層余分に入っています。展開後は
> `dist\calli-0.1.0-alpha-x86_64-pc-windows-msvc\calli.exe` を実行してください。
> 次のリリースからは `calli-<version>-x86_64-pc-windows-msvc\` が最上位に
> なります。

## リリースの公開（メンテナー向け）

1. `Cargo.toml` の `[workspace.package]` にある `version` を更新し、
   `cargo check --workspace` を実行して `Cargo.lock` を更新します。
2. バージョン更新を `main` にマージします。
3. 注釈付きタグを作成して push します。

   ```sh
   git tag -a v0.1.0-alpha -m "calli v0.1.0-alpha"
   git push origin v0.1.0-alpha
   ```

4. ワークフローが 3 ターゲットをビルドし、`SHA256SUMS` と attestation を生成して
   GitHub リリースを作成します。`-alpha`、`-beta`、`-rc` などのプレリリース
   接尾辞が付いたタグはプレリリースとして扱われます。
