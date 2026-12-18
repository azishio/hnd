# HND · Hierarchical Network Description

ネットワークの設計変更が、どの端末間の通信に影響するかを調べる CLI です。Rust で CUE の階層設計を[共通 IR](IR.md) に展開し、実際の配線と VLAN から転送経路を予測します。東京と大阪でラックのテンプレートを共用する例では、1 行の変更が両拠点のポートに反映され、4 方向の分離違反が発生します。

[仕様書](specification.md) ・ [検証サンプルの記録](validation.md) ・ [実測記録の再生](measurement/README.md) ・ [開発規約](AGENTS.md)

## 使い方を試す

- [ブラウザーで変更を試す](https://azishio.github.io/hnd/)　3 台の端末の VLAN を切り替えます。設定の差分と 6 方向の転送予測を確認し、選んだ設計を CUE で保存できます。
- [実践ガイド](https://azishio.github.io/hnd/guide.html)　変更案を作成し、違反を見つけて修正し、実測記録で検算します。
- [仕組みと階層](https://azishio.github.io/hnd/architecture.html)　端末とポート、公開端点と VLAN タグの関係をたどります。
- [CLI 早見表](https://azishio.github.io/hnd/reference.html)　6 コマンドの入力と出力、要件を追加する例、終了値と制約を確認できます。

## 最初の検証

Git と [mise](https://mise.jdx.dev/getting-started.html) を用意し、リポジトリ直下で実行します。Linux / macOS のシェルを想定しています。初回は設定内容を確認してから trust してください。

```sh
mise trust
mise install
mise run setup
mise run test
```

Rust と CUE の版は [mise.toml](mise.toml) で指定します。Rust のビルドにはシステムのリンカーが必要です。`setup` は Cargo.lock に従って依存関係を取得し、このチェックアウトの Git フックを有効にします。検算には Docker や管理者権限は不要です。テストは既知の違反を正しく検出した場合も成功します。

## 2 拠点の変更を Rust で検査する

[変更前](examples/branches/before.cue) と [変更後](examples/branches/after.cue) を比べます。東京と大阪に同じ名前の端末があり、[基準要件](examples/branches/checks.json) では拠点を含むパスで区別しています。

```sh
mise run hnd -- compile examples/branches/before.cue
mise run hnd -- impact examples/branches/before.cue examples/branches/after.cue \
  --baseline examples/branches/checks.json \
  --pin ac6ea1c294249b626fce24cb7683bb7cb2a02dd78f2f703374f0ed6635ca30c8
```

2 番目は違反を検出するので **終了値 1** が期待値です。`portChanges` に 2 ポート、`communication.added` に 10 方向、`communication.newViolations` に 4 方向、`communication.uncoveredChanges` に要件のない 6 方向が出ます。端末間でどのリンクを通るかは `communication.directions[].after.path` で追えます。[IR の設計と結果の読み方](IR.md) に詳しい説明があります。

## CLI

```sh
mise run hnd -- --help
mise run hnd -- validate model/examples.json
mise run hnd -- expand hierarchy/after.cue
mise run hnd -- build lab/before.cue --case before --out build/before
```

| コマンド | 入力 | 確認すること |
|---|---|---|
| compile | 階層またはラボの CUE 1 版 | 型付き IR、公開名の解決経路、契約違反や警告 |
| impact | CUE 2 版、基準要件、固定ハッシュ、任意の候補要件 | 構造の差分、L2 到達経路、全方向の通信影響と違反 |
| validate | [正規化レコード](model/README.md) の JSON 単体か配列 | 45 型のいずれかの形、必須値、識別子の重複 |
| expand | [公開契約](hierarchy/README.md) を含む CUE | 再公開の経路、タグの保証、対応のない共通タグ |
| build | [ラボ用 CUE](lab/README.md) 1 版 | containerlab 構成、初期設定、対応表を新しいディレクトリへ書き出す |
| compare | ラボ用 CUE 2 版、固定した要件、比較方法 | 全 6 方向の変化、要件別の判定、証拠の不足 |

6 コマンドを 1 つの Rust バイナリにまとめています。`mise exec -- cargo build --locked --release` でビルドできます。設計を読み込むときは `cue` も使うので、手元のバイナリを直接試す場合は `mise exec -- target/release/hnd compile examples/branches/before.cue` と実行します。

次の 3 端末ラボの例の期待終了値は **1** です。候補要件では変更後に合格しても、承認済みの基準に対する違反は残ります。以下の SHA-256 は同梱の例専用です。運用時は変更候補から独立した場所で承認済みの要件とハッシュを管理してください。

```sh
pin=8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
mise run hnd -- compare lab/before.cue lab/after.cue \
  --baseline lab/checks.json --pin "$pin" --candidate lab/candidate.json --static
```

`--static` を `--reports measurement/static/before.json measurement/static/after.json` に置き換えると近隣情報を固定した実測を再生できます。両方のパスの `static` を `dynamic` にすると ARP の対照実験です。CLI の結果は JSON で、終了値は 0 が正常または警告のみ、1 が確認済み違反、2 が入力エラーまたは未判定です。

## 対象と制約

- 入力は `package lab` または `package hierarchy` に JSON の具体値を持つ `topology` を 1 つ置く CUE です。任意の CUE 式や import、複数ファイルの統合には対応していません。変更前と変更後は別々に評価します。
- `impact` は階層とラボを同じ L2 モデルで解析します。両版を合わせて 2〜256 端末が対象です。実測記録の再生とラボ構成の生成は 1 ブリッジ・3 端末・2 VLAN に限ります。45 型の構造検査と [180 例の検算](model/coverage.md) は機器の全挙動を保証しません。
- CLI は配備を行いません。Linux 上で生成物の構文を検証するには次を実行します。[containerlab 構成の検証](lab/DOCKER.md) と [保存済みの実測記録の再生](measurement/README.md) に対応しています。特権が必要な新規計測ツールは現行版に含みません。

```sh
mise --env lab install
mise --env lab run clab
```

## 開発

すべてのコミットに Conventional Commits を必須とします。[AGENTS.md](AGENTS.md) に書式と検証手順を定めています。`mise run commits` で履歴を確認できます。

Rust の整形・Clippy・テストは `mise run rust-check`、コード、説明ページ、コミット履歴の一括検査は `mise run check`、説明ページのローカル確認は `mise run serve`（http://127.0.0.1:3000/）を使用します。ローカル確認の初回だけ mise が miniserve を取得します。GitHub Actions は push と PR ごとに Conventional Commits、検算と回帰テスト、containerlab の構成、公開ファイルを検査します。main の検査が成功したら [docs/](docs/) を GitHub Pages に配信します。

開発用の [xtask](xtask/src/main.rs) は、対話例の 8 構成を [CLI と共通の比較処理](src/compare.rs) で計算します。例や CSS・JavaScript・画像を変更したら `mise run docs-update` を実行し、更新された HTML も一緒にコミットしてください。デモの結果を再生成し、各ファイルの内容に応じて URL の `?v=` を更新します。これにより、再訪時に新しいページで古いスタイルやスクリプトを読み込むのを防ぎます。`mise run docs` でリンク、配信対象、URL の版、比較結果の一致を検査できます。
