# HND リポジトリの作業規約

このリポジトリ全体に適用する。仕様の基準は [HND v0.5](specification.md)。

## 必須のコミット規約

すべてのコミットは [Conventional Commits 1.0.0](https://www.conventionalcommits.org/ja/v1.0.0/) に従うこと。マージ、リバート、スカッシュ後のメッセージにも適用する。PR のタイトルも同じ形式にする。

- 先頭行を `type(scope)!: description` の形式にする。scope と `!` は任意。コロンの後は半角スペースを1つ置き、変更内容を日本語または英語で具体的に書く。
- type は小文字の `build`、`chore`、`ci`、`docs`、`feat`、`fix`、`perf`、`refactor`、`revert`、`style`、`test` に限定する。scope は空白と括弧を含まない空でない名前にする。
- 本文とフッターの前には空行を置く。互換性を壊す場合は `!` または `BREAKING CHANGE: 説明` を付け、移行方法を明記する。
- 例は `feat(cli): add directional comparison`、`fix(lab): ARP だけの試行を未判定にする`、`docs: 検証の手順を更新する`。
- 最初に `mise run setup` でローカルフックを有効にする。`--no-verify` やフックの無効化で検査を回避しない。失敗時は原因を修正する。コミット後は `mise run commits` で履歴を確認する。

## 開発と検証

1. 作業前に既存の変更を確認し、利用者の編集を保持する。ツールの版は `mise.toml`、Rust の依存関係はワークスペースの `Cargo.toml` と `Cargo.lock` で管理する。`mise trust`、`mise install`、`mise run setup` の順で準備する。
2. 挙動の変更には回帰テストを追加する。変更した領域を個別に検証し、完了前に `mise run check` を実行する。Linux のラボ生成に関わる変更では `mise --env lab install` と `mise --env lab run clab` も実行する。
3. 基準要件と候補要件を独立して扱う。観測不足と分離の成功を区別する。期待値を変更するときは理由を残す。計測記録を手で書き換えない。配備や特権を伴う計測は隔離環境で明示的な依頼がある場合に限る。
4. 公開リポジトリに認証情報・個人情報・非公開のリンクや構成を含めない。GitHub Pages に配信するのは `docs/` の説明用ファイルだけ。実測の生データやプログラム本体をサイトに含めない。CLI の変更には README と公開手順の更新を含める。

## Rust の実装方針

- HND の実装は Rust に統一する。CLI は `src/main.rs`、解析と検証はライブラリ、開発用のコミット検査・公開ページ生成は別クレートの `xtask/` に置く。CLI とデモで同じ比較処理を使う。
- [IR の設計](IR.md) に従い、入力構文の解決はコンパイラに集約する。転送解析は解決済みの `Topology` を使い、要件評価では `Reachability` の返す証拠を使う。
- `mise run rust-check` で rustfmt、Clippy、単体・結合テストを確認する。依存関係の変更時は `Cargo.lock` を含める。
