# 公開サービスの対応だけを削除する例

親のリンク `interArea` は、areaA の公開サービス `management` と areaB の `admin` を結ぶ。両端とも VID 120 を保証し、配下のトランクにも 120 が残っている。親の対応 `mgmt` だけを消すと、意図した接続の宣言は消えてもフレームが通り得る。HND はこの状況を警告する。

## 再現方法

[開発環境の準備](../README.md) を済ませ、リポジトリ直下で実行する。Rust の CLI が各版の CUE を別々に読み、`cue export` との一致を確認してから、[共通 IR](../IR.md) に展開する。

```sh
mise run hnd -- compile hierarchy/after.cue
mise run hnd -- expand hierarchy/before.cue
mise run hnd -- expand hierarchy/after.cue
```

最初の `compile` では、`topology.links["/:fabric:link:interArea"]` の `via` に両拠点の公開端点、`from` と `to` に最終的なポートが出る。`expand` は同じ IR から v0.5 の正規化レコードを作り、[共通スキーマ](../model/record.schema.json) で検査する。結果を [変更前](../results/parent-before.json) と [変更後](../results/parent-after.json) の保存例と比較できる。

| 観点 | before.cue | after.cue |
|---|---|---|
| リンクと展開後の端点 | 1 本、下記の 2 端点 | 同一 |
| 公開または再公開した端点 | 4 件 | 同一 |
| 親の対応 | mgmt が management と admin を結ぶ | 空集合 |
| 静的な指摘 | 0 件 | `unmapped-common-tag` が VID 120 に 1 件 |

```text
@areaA.uplink → @rack.up → /areaA/rack:lan:leaf.eth2
@areaB.uplink → @rack.up → /areaB/rack:lan:leaf.eth2
```

## 入力と展開の規則

- `before.cue` と `after.cue` はそれぞれ独立した `package hierarchy` の入力。`topology` に JSON の具体値を 1 つ記述する。CUE の一般式、複数ファイルの統合、import、既定値の由来の追跡は対象外。
- `root` を起点に、`modules.<id>.body` で子の内容を、または `modules.<id>.template` で同じ入力内の `templates` の定義名を指定する。この例では 1 定義を 2 回展開する。深さの上限は子を 32 段、総モジュール数は root を含めて 1,024 とする。
- 実体のタグは指定した Network の `vlans` と `nodes` から決める。`exports.<id>.services` が公開名から内部 VLAN または直接の子のサービスへの対応を表す。再公開では全サービスを一対一に対応させる。公開名だけでは機器や配線を増やさない。
- 公開保証は `contract.services.<公開名>.vid` と `contract.trunk.tagged` に明記する。各タグを 1 サービスに割り当て、保証タグの集合と一致させる。サービスごとに実体と照合するので、同じ 2 タグを入れ替えた場合も違反が残る。親のリンクは両端の保証を照合し、実体が両方見えるときは実際のタグも比較する。
- 公開端点間のリンクでは `services` が必須。対応を全て削除したときは入力と IR に空オブジェクト `{}` を保持し、`expand` の正規化レコードでは空配列 `[]` に変換する。フィールド自体を省略すると入力エラーになる。
- 子が契約しか示さない場合は `endpoint` を null にし、内部対応の `services` を省く。公開保証どうしの不一致は検査できる。実体の一致は `unknown` になる。未定義の参照は入力エラーとして扱う。

## 出力の読み方

`expand` の `records` に公開契約を表す `responsibility` とリンクを表す `topology`、`bindings` に再公開の連鎖と公開名の対応、`links` に最終端点、`findings` に指摘が出る。非公開時は公開端点自体の識別子を終端とし、`actual` を null にする。ここでの `actual` は内部の設計宣言から導いたタグで、機器から観測した値は含まない。

この例の 3 コマンドはすべて終了値 0。警告のみなら 0、違反ありなら 1、違反がなく未判定を含むときや入力エラーでは 2 になる。

## 通信への影響まで確認する

この例に端末は含まれない。共通タグの警告から通信の成否までは確定できない。実際に端末を配置した [東京・大阪の例](../validation.md#2-共通テンプレートを変更して拠点間の影響を調べる) では、`impact` でアクセス VLAN とトランクをたどり、転送経路の予測と要件違反を調べられる。タグ変換、native VLAN、PVLAN、片方向リンク、複数タグの積み重ね、L3 経路やフィルターは対象外。

`mise run test` は、[階層展開](../src/compile/tests.rs)、[正規化レコードの互換性](../src/expand.rs)、[端末間の影響分析](../tests/pipeline.rs) を検査する。親のサービス対応を消した場合と物理リンクを切った場合で、失われる通信が違うことも確認する。
