# 公開サービスの対応だけを削除する例

親のリンク `interArea` は、areaA の公開サービス `management` と areaB の `admin` を結ぶ。両端とも VID 120 を保証し、配下のトランクにも 120 が残っている。親の対応 `mgmt` だけを消すと、意図した接続の宣言は消えてもフレームが通り得る。展開器はこの状況を警告する。

## 再現方法

リポジトリ直下で [開発環境の準備](../README.md) を済ませ、mise で固定した Python と jsonschemaを使用する。CUE CLI が PATH 上にあれば、テストは各版を個別に `cue export` して Python が読んだ具体値と照合する。

```sh
mise exec -- uv run --locked python -B hierarchy/check.py
mise exec -- uv run --locked python -B hierarchy/expand.py hierarchy/before.cue
mise exec -- uv run --locked python -B hierarchy/expand.py hierarchy/after.cue
```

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

テストは 15 件。警告の内容のほか、同じテンプレートから作った 2 インスタンスの識別、片側だけのずれ、公開名を保った内部ポートの改名、タグ集合が変わらない 2 サービスの入れ替え、非公開の子、参照切れ、再帰循環などを検査する。両版の正規化レコードは共通の `model/check.py` の `validate_record` に通し、JSON 往復後の違いがリンクのサービス対応だけであることを照合する。

## 入力と展開の規則

- `before.cue` と `after.cue` はそれぞれ独立した `package hierarchy` の入力。例の読取器は `topology` の値に JSON の具体値を使う。CUE の一般式、複数ファイルの統合、import、既定値の由来の追跡は対象外。
- `root` を起点に、`modules.<id>.body` で子の内容を、または `modules.<id>.template` で同じ入力内の `templates` の定義名を指定する。この例では 1 定義を 2 回展開する。深さの上限は子を 32 段、総モジュール数は root を含めて 1,024 とする。
- 実体のタグは指定した Network の `vlans` と `nodes` から決める。`exports.<id>.services` が公開名から内部 VLAN または直接の子のサービスへの対応を表す。再公開では全サービスを一対一に対応させる。公開名だけでは機器や配線を増やさない。
- 公開保証は `contract.services.<公開名>.vid` と `contract.trunk.tagged` に明記する。この例では各タグを 1 サービスに割り当て、保証タグの集合と一致させる。サービスごとに実体と照合するので、同じ 2 タグを入れ替えた場合も違反が残る。親のリンクは両端の保証を照合し、実体が両方見えるときは実際のタグも比較する。
- 親リンクの services は必須。対応を全て削除したときは入力の空オブジェクト `{}` を正規化後の空配列 `[]` に変換する。フィールド自体の省略は入力エラーで、比較を停止する。
- 子が契約しか示さない場合は `endpoint` を null にし、内部対応の `services` を省く。公開保証どうしの不一致は検査できる。実体の一致は `unknown` になる。未定義の参照は入力エラーとして扱う。

## 出力の読み方

`records` に共通スキーマ用の `responsibility` と `topology`、`bindings` に再公開の連鎖と公開名の対応、`links` に最終端点、`findings` に指摘を出す。非公開時は公開端点自体の識別子を終端とし、`actual` を null にする。ここでの `actual` は内部の設計宣言から導いたタグで、機器から観測した値は含まない。

`expand.py` の終了値は、指摘なしまたは警告のみで 0、違反ありで 1、違反がなく未判定を含むときは 2。入力エラーは標準エラーに理由を出して 2 で終了する。`check.py` は想定した反例も含めて全テストが期待どおりなら 0 を返す。

この例は 1 つの L2 Ethernet Network を 1 ブリッジとして扱い、双方向で同じ単一タグを通すトランクと、直接の子の公開端点間のリンクを対象にする。タグ変換・native VLAN・PVLAN・片方向リンク・複数タグの積み重ね・経路やフィルターによる到達性は評価しない。警告が示すのは共通タグによる意図しない接続の候補であり、実際に通信が成立した証拠は含まない。
