# HND の共通中間表現 `hnd.l2/v1`

6 つの CLI コマンドは 1 つの Rust ライブラリを使う。入力のバージョンは HND 0.5、展開済みモデルの形式は `hnd.l2/v1`。対象は Ethernet の L2 転送で、機器への接続やパケットの送信は行わない。

## 東京と大阪で同じラックを使う例

[変更前](examples/branches/before.cue) と [変更後](examples/branches/after.cue) の差は、テンプレート内の 1 行。会議室の端末 `visitor` がつながる `leaf.eth2` を、来客用の VLAN 20 から社員用の VLAN 10 に変更する。

```diff
- "eth2": {"sw": {"access": "guest"}},
+ "eth2": {"sw": {"access": "staff"}},
```

両拠点は同じ `site` と `rack` を使う。拠点間のトランクは VLAN 10 だけを運ぶ。初期状態では両拠点の社員 PC 同士だけが通信できる。

```text
東京 /tokyo/rack                                      大阪 /osaka/rack
      pc ── eth1 ┐                                  ┌ eth1 ── pc
                 leaf.eth3 ═══ wan (VID 10) ═══ leaf.eth3
 visitor ── eth2 ┘                                  └ eth2 ── visitor
```

[セットアップ](README.md#最初の検証) の後、リポジトリ直下で次の 2 コマンドを実行する。2 番目は違反を検出するため終了値 1 が正しい。ハッシュは[この例の要件](examples/branches/checks.json)専用。

```sh
mise run hnd -- compile examples/branches/before.cue
mise run hnd -- impact examples/branches/before.cue examples/branches/after.cue \
  --baseline examples/branches/checks.json \
  --pin ac6ea1c294249b626fce24cb7683bb7cb2a02dd78f2f703374f0ed6635ca30c8
```

| 出力 | 結果 | 読み方 |
|---|---|---|
| `portChanges` | 2 件 | テンプレートを使う両拠点の eth2 が変わる |
| `linkChanges`、`bindingChanges` | ともに空 | 配線、サービス対応、公開端点は変わらない |
| `communication.directions` | 12 方向 | 4 台から自分以外の 3 台に向けて評価 |
| `communication.added` | 10 方向 | 全 12 方向が到達可能になり、既存の社員間 2 方向を除く 10 方向が増える |
| `communication.newViolations` | 4 方向 | 各拠点の来客端末と相手拠点の社員端末の間で分離が崩れる |
| `communication.uncoveredChanges` | 6 方向 | 同じ拠点の社員と来客の間が計 4 方向、来客同士が 2 方向。要件に追加するか検討する |
| `after.decision` / `decision` | pass / fail | トランクの契約は成立。通信要件を含む総合判定は違反 |

東京の来客から大阪の社員へ新たに通る方向の `after.path` は以下の 3 本。経路はリンク ID で表し、`compile` の `topology.links` から両端の物理ポートを引ける。

```json
["/tokyo/rack:lan:link:room", "/:fabric:link:wan", "/osaka/rack:lan:link:desk"]
```

変更前後を逆にして実行すると 10 方向が消失し、4 方向の違反が解消されて終了値 0 になる。

## 処理の境界

```mermaid
flowchart TD
    A["現行の CUE"] --> C["Snapshot::compile"]
    B["変更案の CUE"] --> D["Snapshot::compile"]
    C --> E["現行の Topology"]
    D --> F["変更案の Topology"]
    E & F --> G["ポート・リンク・公開端点の差分"]
    E & F --> H["各版の StaticL2"]
    H --> I["Reachability::probe_from"]
    I --> J["影響分析と要件評価"]
    K["基準要件と SHA-256"] --> J
    L["候補要件（任意）"] --> J
    G & J --> M["Review"]
    E & F --> N["契約の検査結果"]
    N --> M
```

| Rust の型・モジュール | 責務 |
|---|---|
| [Document](src/source.rs) | 取得したバイト列を一度だけ保持し、SHA-256 と解析に共用する。重複キーを拒否し、設計ごとに CUE の出力を照合する |
| [Compiler](src/compile.rs) | 子から順にテンプレートを展開し、直接の子の公開端点を解決する。循環、二重配線、未定義の参照はエラー |
| [Topology](src/ir.rs) | 解決済みのポート、リンク、公開契約、診断を決まった順序で保持する。外部からは読み取り専用 |
| [StaticL2 / Reachability](src/forwarding.rs) | 1 送信元につき 1 回の幅優先探索で宛先ごとの証拠を返す。解析側はトレイト経由で証拠を受け取る |
| [Impact](src/impact.rs) | 両版の端末の和集合から全方向を比較し、同じ証拠に基準と候補を別々に適用する |
| [expand](src/expand.rs) / [model](src/model.rs) | IR のリンクと公開契約を正規化レコードに変換し、`validate` と同じスキーマと重複検査を適用する |
| [AccessLab](src/lab.rs) | 3 端末ラボに制約した IR とホストのアドレスから、比較と構成生成に共通の対応表を作る |
| [Measured](src/compare.rs) / [replay](src/replay.rs) | 設計・実験条件・証拠を照合し、実測値から `Reachability` を提供する。判定は静的予測と同じ `impact::compare` を通る |
| [Snapshot / Review](src/review.rs) | IR、入力のハッシュ、構造差分、契約の診断、通信判定をまとめる |

`compile` は検査用にスナップショットを JSON へ出力する。`impact` は両方の CUE を同じ処理でコンパイルしてメモリー上の IR を利用する。保存した JSON の判定値を信頼して再入力する機能はない。Rust で組み込む場合は `Snapshot::topology()` から同じ IR を参照できる。

## IR が守る条件

- **実体の識別**　ノードは `/モジュールのパス:ネットワーク:ノード`、ポートは末尾に `.ポート` を付ける。ルートは `/`。ローカルのラボにある h1 は `/:lan:h1` となる。要件の短縮名は両版を合わせて一意な場合だけ使える。改名や移転を推測で同一視しない。
- **転送と契約**　`PortMode` は端末、アクセス、タグ付きトランク、非公開のいずれか。`Vid` は 1〜4094。ブリッジはスイッチノード単位で、同じタグ番号だけでは別のスイッチにつながらない。実際の配線があり、両側で共通するタグだけをトランクで転送する。
- **階層と公開**　`Binding.trace` は再公開を含む解決経路。`Link.via` は参照した公開端点の組。`Link.from/to` は解決済みの両端。再公開はリンク数に含めない。公開名ごとの保証タグと実体のタグを区別する。非公開なら `actual` 全体が null、既知のタグ欠落なら該当サービスの値だけが null になる。
- **接続の宣言**　親のリンクでは `services` が必須。空の対応表に変えても両端に同じタグが残れば `unmapped-common-tag` を警告し、転送可能性を残す。`linkChanges` は公開端点やサービス対応の変更も含むので、物理的な配線変更だけを知るときは両端の ID を比較する。
- **証拠**　`Evidence` は到達経路、経路なし、実測による送出の有無、非公開、端末欠落、証拠欠落を区別する。複数の経路があれば、リンク ID 順の探索で最短の一例を返す。非公開端点を含む配線がある場合、見える経路で到達を示せなかった方向は全体で保守的に未判定とする。
- **判定**　変更後の契約違反か基準要件違反があれば終了値 1。違反が確定せず比較が不完全なら 2。警告だけなら 0。候補が合格しても基準違反は残る。基準ハッシュ不一致や入力エラーは 2 で停止し、不完全な展開を削除差分として扱わない。

## 対応範囲とテスト

- 形式は `package hierarchy` または `package lab` の単一の具体的な JSON 値を持つ `topology`。最大 32 階層、ルートを含む 1,024 モジュール。比較は両版の和集合で 2〜256 端末。端末のない既存の `hierarchy/before.cue` は `compile` で検査する。
- ローカル配線は単一ポート端末とアクセス、またはトランク同士。親から接続できるのは直接の子の公開トランク同士。双方向・タグ変換なし。片方向の要件は `direction: "forward"` で表現できる。
- 静的判定は定常時の ICMPv4 Echo Request 相当のフレームが L2 で届き得るかを見る。IP アドレスや経路制御、ARP、ACL、STP、輻輳、実機の状態、返信の有無は検査しない。実測の再生は従来の 3 端末ラボの `compare --reports` が対象。
- `mise run rust-check` で整形、Clippy、単体・結合テストを実行。 [パイプラインのテスト](tests/pipeline.rs) は上の例、サービス削除とケーブル切断の差、契約の不一致、非公開境界、ブラウザー例の 8 構成 × 6 方向を検査する。
