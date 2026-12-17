# HND v0.5　転送の差分を比較する

この節の作業ディレクトリは lab/。[リポジトリ直下での準備](../README.md) を済ませ、mise を使う。compare.py は機器に接続しない。実際に収集する場合は [専用 Linux VM](../measurement/README.md) または [containerlab](DOCKER.md) の手順を参照する。

## 設計と基準要件

before.cue と after.cue を独立して読む。単一 L2 Network、1台の Linux ブリッジ、固定 IPv4 アドレスの3台、3本の双方向リンク、2つの VLAN のタグなし access に限定する。一般の CUE 式、PVLAN、片方向接続、sourceGuard、未定義の参照、ポートの二重使用、VID 重複、未対応属性は変換できない。階層のトランク検査は別の例である。

- h1 と h2 は 192.0.2.11、192.0.2.12。leaf.eth1 と eth2 の VLAN は両方とも staff 10。
- h3 は 192.0.2.13。leaf.eth3 は guest 20 から staff 10 へ変わる。全端末 /24 で、ルーターと管理用リンクは置かない。
- checks.json の staff は h1 ↔ h2 を許可、isolation は h1 ↔ h3 を分離する。candidate.json は後者を許可に緩和する提案。h2 ↔ h3 には基準要件がない。

比較器は基準ファイルのバイト列を一度読み、外部の固定値と照合する。配布例の固定値を以下に示す。CI では保護された変更元から基準ファイルと承認済みの固定値を供給する。候補ブランチ内の checks.sha256 や run.py の値を承認の根拠にしない。比較器と実行環境も信頼できる版を使用する。署名や承認フロー自体は実装していない。

~~~sh
pin=8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
mise exec -- uv run --locked python -B compare.py --pin "$pin" --static --candidate candidate.json
~~~

期待終了値は 1。標準出力は JSON。既定の基準は checks.json。外部の基準を渡すときは --baseline と --pin を組み合わせる。--pin の省略や不一致は 2。--static では VLAN 所属だけで直接転送を予測する。

## 観測値の照合

~~~sh
mise exec -- uv run --locked python -B compare.py --pin "$pin" --reports ../measurement/static/before.json ../measurement/static/after.json --candidate candidate.json
~~~

static は近隣情報を固定した実測。dynamic に変えると動的 ARP の試行を再生できる。両コマンドとも変更後に確認された違反があるため終了値 1。全結果は [固定時](../results/static.json) と [動的 ARP 時](../results/dynamic.json) に収録。入力 JSON と出力 JSON の役割は異なる。

| 欄 | 読み方 |
|---|---|
| scope, requirements | インスタンス /、Network lan、steady、icmp4、echo-request の条件下で ID と送受を比較。both は2方向、forward は1方向 |
| accessPortChanges, linkChanges | VID と配線の変更。配線不変でも設定が変化し得る |
| directions | 全6方向の観測と根拠。delivered が null の場合は reason を確認する |
| added, removed, uncoveredChanges | 確認できた変化と基準要件に含まれない変化 |
| newViolations | pass から fail に変わった方向だけを数える |
| candidate | 候補のハッシュ、要件の変更、両版の参考判定。基準側の結果を保持する |
| decision | 比較の結論。変更後に違反ありで fail、証拠の不足は unknown、必要な比較が成立し違反がなければ pass |

判定キーは同一の scope 内で一意になる。方向の重複や競合、条件が異なるファイルは拒否する。h1 ↔ h2 は実験で固定した正の対照。要求の送出は応答の有無と分離し、正常な対照と異なる VID がそろった場合だけ、入力1・送出0をこの試行での非送出と扱う。対照の失敗、同一 VLAN 内での損失、ARP 要求しか届かない場合は分離の証明にならない。

比較器は設計ハッシュ、基準要件、環境、前後の VLAN 表、健全性、捕捉の成否、全6方向の集計を照合する。Linux 名前空間の保存記録では audit.py が元のフレーム要約、インターフェース、近隣表、カウンター、収集器のハッシュも再照合する。Docker 版では収集時に識別した集計値を使う。証拠一式に不整合がある場合は error を返し比較を中止する。

## 生成物と自動テスト

~~~sh
mise exec -- uv run --locked python -B -m unittest discover -v
mise exec -- uv run --locked python -B build.py
~~~

テストは生成予定のファイルと配布済みファイルの一致を検査する。build.py は out/ の同名ファイルを更新するため、再生成が必要なときだけ実行する。CUE CLI があると両版を個別に export して Python で読んだ値と照合する。modelSha256 は入力順を保った JSON の UTF-8 表現（build.dumps）に対するもので、意味上の等価性を表すハッシュではない。変更した設計に既存の観測記録を使い回さない。
