# HND v0.5　検証用サンプルと実測結果

Rust の CLI で、[設計仕様](specification.md) に沿った階層展開、通信への影響分析、保存済みの観測記録の再生を試す。以下の手順では実機への接続も配備も行わない。Docker や管理者権限は不要。

## 1. サンプルを検算する

リポジトリ直下で [mise](https://mise.jdx.dev/getting-started.html) を使う。初回は Rust と CUE、ライブラリの取得にインターネット接続が必要になる。

```sh
mise trust
mise install
mise run setup
mise run test
mise run hnd -- validate model/examples.json
```

`mise run test` はサンプルで意図した違反と未判定も含め、期待値と一致すれば成功する。`validate` は正規化レコードの構造と識別子を検査する。配布例では `valid` が true、`records` が 45 になる。

| 確認したいこと | 入力 | コマンド |
|---|---|---|
| 45 型の正規化レコードがスキーマに適合するか | [model/](model/README.md) | `validate` |
| テンプレート 1 行の変更がどの拠点に及ぶか | [examples/branches/](examples/branches/) | `compile`、`impact` |
| 親が公開サービスの対応を消すと何が残るか | [hierarchy/](hierarchy/README.md) | `expand` |
| 3 端末のラボで予測と実測が一致するか | [lab/](lab/README.md)、[measurement/](measurement/README.md) | `build`、`compare` |

各コマンドの終了値は 0 が合格または警告のみ、1 が確認済みの違反、2 が入力エラーまたは未判定。以下の例で指定する SHA-256 はそれぞれの配布用基準に対応する。運用時は変更候補から独立した場所に保管した承認済みの値を `--pin` に渡す。

## 2. 共通テンプレートを変更して拠点間の影響を調べる

東京と大阪が同じラックのテンプレートを使う。[変更案](examples/branches/after.cue) では来客端末を接続する `leaf.eth2` の VLAN を 20 から 10 に変える。拠点間トランクは VLAN 10 を通す。

```sh
mise run hnd -- compile examples/branches/before.cue
mise run hnd -- impact examples/branches/before.cue examples/branches/after.cue \
  --baseline examples/branches/checks.json \
  --pin ac6ea1c294249b626fce24cb7683bb7cb2a02dd78f2f703374f0ed6635ca30c8
```

`compile` の出力では `topology.links["/:fabric:link:wan"]` を探す。両端の公開名は `via` にあり、実体のポートは `from` と `to` にある。`impact` は両版を同じ [IR](IR.md) に展開して全 12 方向を比較する。

**2 番目のコマンドの期待終了値は 1。** テンプレート 1 行の変更が両拠点に反映され、`portChanges` は 2 件、`linkChanges` は空になる。新たに通る 10 方向のうち、拠点をまたぐ社員と来客の間の 4 方向が分離違反。残る 6 方向は基準要件の対象外で、`communication.uncoveredChanges` に出る。

東京の来客から大阪の社員への行を見ると、`communication.directions[].after.path` には会議室のケーブル、拠点間の回線、社員席のケーブルの順で 3 本が並ぶ。公開名の再公開は経路の本数を増やさない。変更前後のファイルを入れ替えて再実行すると 10 方向が消失し、違反が解消して終了値 0 になる。

## 3. 公開サービスの対応だけを削除する

```sh
mise run hnd -- expand hierarchy/before.cue
mise run hnd -- expand hierarchy/after.cue
```

この例では両拠点のラックを結ぶリンクは 1 本。変更前の `records` には `management` と `admin` の対応がある。変更後は `services` が空になり、`findings` に VID 120 の `unmapped-common-tag` が 1 件出る。警告のみなので終了値は 0。[変更前の結果](results/parent-before.json) と [変更後の結果](results/parent-after.json) を照合できる。

## 4. 3 端末のラボで静的予測と実測を比較する

[変更前](lab/before.cue) と [変更後](lab/after.cue) は `leaf.eth3.sw.access` の 1 か所だけが異なる。来客端末 h3 を guest 20 から staff 10 に移す。h1 と h2 は staff 10 のまま、配線の変更は 0 件。

### 検証用の構成を生成する

```sh
mkdir -p build
demo=$(mktemp -d build/validation.XXXXXX)
mise run hnd -- build lab/before.cue --case before --out "${demo:?}/before"
mise run hnd -- build lab/after.cue --case after --out "${demo:?}/after"
```

`build` は各版の新しいディレクトリに containerlab 構成、初期設定、対応表などを生成する。既存の出力先は上書きしない。`mapping.json` の `accessVids` で eth3 だけが変わることを確認できる。以下の比較は CUE を直接読むので、この生成手順は省略できる。

### 静的予測を確認する

[基準要件](lab/checks.json) は h1 ↔ h2 を許可し、h1 ↔ h3 を分離する。[候補要件](lab/candidate.json) は後者を許可に緩める提案である。以下は同じシェルで実行する。

```sh
pin=8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
mise run hnd -- compare lab/before.cue lab/after.cue \
  --baseline lab/checks.json --pin "$pin" --static --candidate lab/candidate.json
```

**期待終了値は 1。** `newViolations` は 2、`added` は 4、`uncoveredChanges` は h2 → h3 と h3 → h2 になる。`candidate.afterStatus` は `pass` だが、基準側の `decision` は `fail` のままになる。

### 保存した実測を再生する

```sh
mise run hnd -- compare lab/before.cue lab/after.cue \
  --baseline lab/checks.json --pin "$pin" \
  --reports measurement/static/before.json measurement/static/after.json
```

`--static` は VLAN 所属から転送を予測するオプション。`measurement/static/` は近隣情報を固定して ICMP を送った実験の記録である。`--reports` の 2 ファイルを両方とも `measurement/dynamic/` に切り替えると動的 ARP の結果を確認できる。いずれも変更後の違反を検出し、終了値は 1。

| 比較の根拠 | 新規違反 | 変更後の違反 | 変化を確定できない方向 |
|---|---:|---:|---:|
| VLAN 所属の予測 | 2 | 2 | 0 |
| 近隣固定の実測 | 2 | 2 | 0 |
| 動的 ARP の実測 | 0 | 2 | 4 |

動的 ARP の変更前では、h3 に関係する各方向で ARP 要求が 3 件、対象の Echo Request は 0 件だった。試験したいフレームがスイッチに入力されていないため、分離の成否は未判定。変更後は両方向の違反を確認できるが、発生時期は確定できない。

## 5. 自動テストと実測の範囲

- [型検査](tests/model.rs) では 45 型の正常例、必須項目を 1 つずつ省いた入力、未知フィールド、配列 87 か所の順序規則を検査する。[検算表](model/coverage.md) の 45 型 × 4 件は各型につき 1 条件を扱う。機器の全挙動への適合までは保証しない。
- [コンパイラのテスト](src/compile/tests.rs) は契約のずれ、公開名の入れ替え、非公開端点、参照切れ、再帰を検査する。[展開結果のテスト](src/expand.rs) は両版の正規化レコードを保存例と照合する。
- [拠点間のテスト](tests/pipeline.rs) は契約と通信の判定を区別する。親のサービス対応だけを削除した例では通信の消失が 0 方向、拠点間ケーブルを削除した例では 2 方向になる。非公開の境界では、観測できない方向を分離の成功として扱わない。
- [ラボ生成のテスト](tests/build.rs) は配線、VLAN 所属、双方向リンクの端点表記を変えた 384 構成・2,304 方向で、生成した対応表と IR による転送予測を照合する。
- [保存した実測記録](measurement/README.md) は外部 NIC のない QEMU 上の Debian Linux 6.12.117 で収集した。2 方式 × 2 版 × 6 方向の計 24 試行で各方向につき 1 回送信を試み、捕捉時のドロップは全件 0。今回のテストはこの記録を再生する。Docker 上の配備や実機での転送は検証範囲に含めない。
