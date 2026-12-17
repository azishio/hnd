# HND v0.5　検証用サンプルと実測結果

[HND Draft v0.5](https://chatgpt.com/space/page_d3d9054bee7c8191b45e6ca1a6e2d82b) の比較規則を手元で検算する。**最初に `python3 -B run.py` を実行する。** 保存した観測記録を使うため、Docker・実機・管理者権限は不要。正常に完了すると終了値は 0 になる。

## 1. ZIP を展開して検算する

Python 3.10 以上、`jsonschema` 4.18 以上の 4 系、`sh` を使う。以下は Linux または macOS の例。ZIP を展開したディレクトリから実行する。依存パッケージを取得する場合は初回にネットワーク接続が必要になる。

```sh
cd hnd-v05
python3 -m venv .venv
. .venv/bin/activate
python3 -m pip install -r requirements.txt
python3 -B run.py
```

付属のテストは、違反や未判定も含めて期待結果に一致するかを確かめる。`run.py` は配備を行わず、配布済みの生成物を上書きしない。CUE CLI がある場合は4ファイルの具体値と構文も照合する。ない場合は JSON 形式の具体値で検算する。

| ディレクトリ | 収録内容 | 確認できること |
|---|---|---|
| `model/` | 45型のスキーマ、対応表、検算表 | 条件別の認可、タグ、DNAT、経路の候補、障害の扱い |
| `hierarchy/` | 3階層の CUE 2版と展開器 | 親のサービス対応の削除とタグの残存 |
| `lab/` | CUE 2版、基準と候補要件、生成物、比較器 | 変更したポートと全6方向の影響、要件別の判定 |
| `measurement/` | 収集器と実測 JSON 4件 | 近隣情報の固定と動的 ARP の違い |
| `results/` | 親リンクの展開結果と比較結果 | 期待値、観測の根拠、未判定の理由 |

## 2. 1ポートの変更で増える通信を確認する

`lab/before.cue` と `lab/after.cue` は `leaf.eth3.sw.access` の1か所だけが異なる。guest 20 から staff 10 に変更する。h1 と h2 はどちらも staff 10 のまま、配線の変更は0件である。

基準要件 `lab/checks.json` は h1 ↔ h2 を許可し、h1 ↔ h3 を分離する。`lab/candidate.json` は後者を許可に緩める提案である。以下は配布した基準要件の SHA-256 を使う。同じシェルで実行する。

```sh
pin=8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
python3 -B lab/compare.py --static --pin "$pin" --candidate lab/candidate.json
```

**終了値 1 が期待結果。** `newViolations` は2、`added` は4、`uncoveredChanges` は h2 → h3 と h3 → h2 となる。`candidate.afterStatus` は `pass` だが、基準側の `decision` は `fail` のままになる。CI では変更候補から独立した承認済みの値を `--pin` に渡す。

### 保存した実測を再生する

```sh
python3 -B lab/compare.py --pin "$pin" --reports measurement/static/before.json measurement/static/after.json
```

`--static` は設計上の VLAN 所属を比較するオプションである。`measurement/static/` は近隣情報を固定して ICMP を送った実験の記録を指す。別の試験として `measurement/dynamic/` の2ファイルに置き換えると、ARP 解決に任せた結果を確認できる。

| 比較の根拠 | 新規違反 | 変更後の違反 | 変化を確定できない方向 |
|---|---:|---:|---:|
| VLAN 所属の予測 | 2 | 2 | 0 |
| 近隣固定の実測 | 2 | 2 | 0 |
| 動的 ARP の実測 | 0 | 2 | 4 |

動的 ARP の変更前では、h3 に関係する各方向で ARP 要求が3件、対象の Echo Request は0件だった。受信数だけで分離を合格にすると、試験したいフレームが入力されなかった事実を見落とす。変更後は両方向の違反を確認できるが、変更前が未判定なので発生時期は確定しない。

## 3. 公開サービスの対応だけを削除する

```sh
python3 -B hierarchy/expand.py hierarchy/before.cue
python3 -B hierarchy/expand.py hierarchy/after.cue
```

どちらもリンクは1本で、両拠点の rack は独立している。変更前の `records` には `management` と `admin` の対応が残る。変更後は `services` が空になり、`findings` に VID 120 の `unmapped-common-tag` が1件出る。警告だけなので終了値は 0。契約違反、非公開、再公開の循環、同じタグ集合内でのサービスの入れ替えは `hierarchy/check.py` でも検査できる。

## 4. 誤判定を防ぐテスト

| 変更・欠測 | 期待結果 |
|---|---|
| 基準ファイルを候補にすり替え、承認済みハッシュは維持 | 比較停止、終了値 2 |
| VLAN 表を削除、または観測 VID だけを変更 | 比較停止、終了値 2 |
| プローブの欠落・重複、受信数が真偽値、捕捉時のドロップ | 比較停止、終了値 2 |
| 復路だけが途絶え、対象の要求は宛先ポートから送出 | 禁止方向なら違反 |
| 別 Network に同名のポートと主体がある | 認可結果を別々に保持 |
| 障害集合を省略 | 残存数は未判定。空集合なら故障なし |
| 同じ宛先の候補が2経路から1経路に減少 | 宛先の件数は維持、経路 ID の減少を検出 |

`model/coverage.md` に45型のテスト条件を一覧化した。たとえば回線の MTU を 9000 以上とする例では、9100 と 9200 は合格、1500 は違反、MTU 欄の省略は未判定。各型の4件は一つの条件を検査し、機器の全挙動への適合を表すものではない。

## 5. 配布時の確認範囲

- 45型の正常例を受理し、必須項目を1つずつ欠いた151件と未知フィールドを追加した45件を拒否した。配列87か所の順序規則を検査し、45型 × 4件の固定条件を検算した。
- 階層の15テスト、ラボの19テストが成功した。後者には配線、VLAN 所属、双方向リンクの端点表記を変えた384構成・2,304方向の照合を含む。
- CUE v0.18.1 で4ファイルを個別に評価した。両版の生成物について、[containerlab v0.83.0 の公式スキーマ](https://github.com/srl-labs/containerlab/blob/v0.83.0/schemas/clab.schema.json) と CLI の `validate` が成功した。
- 外部 NIC のない QEMU 上の Debian Linux 6.12.117 で、2方式 × 2版 × 6方向の24試行を行った。各試行で1回送信を試み、キャプチャのドロップは全件0。実測の範囲はこの構成と試行に限る。

専用 Linux VM での再測定は `measurement/README.md`、containerlab を使う手順は `lab/DOCKER.md` を参照する。Docker イメージのビルドと containerlab の配備・破棄は未検証。収集器のテストには隔離した名前空間と模擬応答を利用した。
