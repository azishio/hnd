# HND · Hierarchical Network Description

CUE で記述したネットワーク設計を比較し、変更で生じる転送と基準要件への違反を方向ごとに報告する v0.5 の参照実装です。1 ポートの VLAN を変更する例では、転送が増える 4 方向のうち 2 方向が分離違反、残る 2 方向は要件の対象外です。

[仕様書](specification.md) ・ [検証サンプルの記録](validation.md) ・ [実測方法](measurement/README.md) ・ [開発規約](AGENTS.md)

## 使い方を試す

- [ブラウザーで変更を試す](https://azishio.github.io/hnd/)　3 台の端末の VLAN を切り替えます。設定の差分と 6 方向の転送予測を確認し、選んだ設計を CUE で保存できます。
- [実践ガイド](https://azishio.github.io/hnd/guide.html)　変更案を作成し、違反を見つけて修正し、実測記録で検算します。
- [仕組みと階層](https://azishio.github.io/hnd/architecture.html)　端末とポート、公開端点と VLAN タグの関係をたどります。
- [CLI 早見表](https://azishio.github.io/hnd/reference.html)　4 コマンドの入力と出力、要件を追加する例、終了値と制約を確認できます。

## 最初の検証

Git と [mise](https://mise.jdx.dev/getting-started.html) を用意し、リポジトリ直下で実行します。Linux / macOS のシェルを想定しています。初回は設定内容を確認してから trust してください。

```sh
mise trust
mise install
mise run setup
mise run test
```

Python、CUE、uv の版は [mise.toml](mise.toml) で指定します。setup は uv.lock に従って .venv を作成し、このチェックアウトの Git フックを有効にします。検算には Docker や管理者権限は不要です。テストは既知の違反を正しく検出した場合も成功します。

## CLI

```sh
mise run hnd -- --help
mise run hnd -- validate model/examples.json
mise run hnd -- expand hierarchy/after.cue
mise run hnd -- build lab/before.cue --case before --out build/before
```

| コマンド | 入力 | 確認すること |
|---|---|---|
| validate | [正規化レコード](model/README.md) の JSON 単体か配列 | 45 型のいずれかの形、必須値、識別子の重複 |
| expand | [公開契約](hierarchy/README.md) を含む CUE | 再公開の経路、タグの保証、対応のない共通タグ |
| build | [ラボ用 CUE](lab/README.md) 1 版 | containerlab 構成、初期設定、対応表を新しいディレクトリへ書き出す |
| compare | ラボ用 CUE 2 版、固定した要件、比較方法 | 全 6 方向の変化、要件別の判定、証拠の不足 |

次の例の期待終了値は **1** です。候補要件では変更後に合格しても、承認済みの基準に対する違反は残ります。以下の SHA-256 は同梱の例専用です。運用時は変更候補から独立した場所で承認済みの要件とハッシュを管理してください。

```sh
pin=8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
mise run hnd -- compare lab/before.cue lab/after.cue \
  --baseline lab/checks.json --pin "$pin" --candidate lab/candidate.json --static
```

`--static` を `--reports measurement/static/before.json measurement/static/after.json` に置き換えると近隣情報を固定した実測を再生できます。両方のパスの `static` を `dynamic` にすると ARP の対照実験です。CLI の結果は JSON で、終了値は 0 が正常または警告のみ、1 が確認済み違反、2 が入力エラーまたは未判定です。

## 対象と制約

- 入力は `package lab` または `package hierarchy` に JSON の具体値を持つ `topology` を 1 つ置く CUE です。任意の CUE 式や import、複数ファイルの統合には対応していません。変更前と変更後は別々に評価します。
- 階層トランクの検査と、1 ブリッジ・3 端末・2 VLAN のラボは独立した例です。45 型の構造検査と [180 例の検算](model/coverage.md) は機器の全挙動を保証しません。
- CLI は配備を行いません。Linux 上で生成物の構文を検証するには次を実行します。実測には [隔離した VM](measurement/README.md) を使いました。[Docker での配備手順](lab/DOCKER.md) は未検証です。

```sh
mise --env lab install
mise --env lab run clab
```

## 開発

すべてのコミットに Conventional Commits を必須とします。[AGENTS.md](AGENTS.md) に書式と検証手順を定めています。`mise run commits` で履歴を確認できます。


コード、説明ページ、コミット履歴の一括検査は `mise run check`、説明ページのローカル確認は `mise run serve`（http://127.0.0.1:3000/）を使用します。GitHub Actions は push と PR ごとに Conventional Commits、検算と回帰テスト、containerlab の構成、公開ファイルを検査します。main の検査が成功したら [docs/](docs/) を GitHub Pages に配信します。

対話例の 8 構成は `lab/compare.py` と同じ比較処理で計算します。例や CSS・JavaScript・画像を変更したら `mise run docs-update` を実行し、更新された HTML も一緒にコミットしてください。デモの結果を再生成し、各ファイルの内容に応じて URL の `?v=` を更新します。これにより、再訪時に新しいページで古いスタイルやスクリプトを読み込むのを防ぎます。`mise run docs` でリンク、配信対象、URL の版、比較結果の一致を検査できます。
