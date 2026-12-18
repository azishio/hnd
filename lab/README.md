# HND v0.5　3 端末の転送差分を比較する

[変更前](before.cue) と [変更後](after.cue) の差は、`leaf.eth3` の接続先 VLAN だけです。h3 を guest から staff に移すと、h1 だけでなく h2 とも通信できるようになります。基準に違反する通信と、基準の対象外で変化した通信を分けて確認できます。

[リポジトリ直下での準備](../README.md) を済ませ、以下はすべてリポジトリ直下で実行します。設計の解析と実測記録の再生には Docker や管理者権限は不要です。

| 端末 | IPv4 | 接続先 | 変更前 | 変更後 |
|---|---|---|---|---|
| h1 | 192.0.2.11/24 | leaf.eth1 | staff 10 | staff 10 |
| h2 | 192.0.2.12/24 | leaf.eth2 | staff 10 | staff 10 |
| h3 | 192.0.2.13/24 | leaf.eth3 | guest 20 | staff 10 |

## 設計から転送を予測する

```sh
pin=8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
mise run hnd -- compare lab/before.cue lab/after.cue \
  --baseline lab/checks.json --pin "$pin" --candidate lab/candidate.json --static
```

`--static` では各設計を個別に [共通 IR](../IR.md) に展開し、配線とアクセスポートの VLAN から全 6 方向の転送を予測します。この例の期待終了値は **1** です。mise が `ERROR task failed` と表示したら、標準出力の JSON で次の判定を確認してください。

- [基準要件](checks.json) は h1 ↔ h2 の許可と h1 ↔ h3 の分離です。変更後は h1 → h3 と h3 → h1 が分離に違反し、`newViolations` は 2 になります。
- h2 ↔ h3 は要件がないため、2 方向の変化が `uncoveredChanges` に出ます。新たに通信できる 4 方向の合計が `added` です。
- [候補要件](candidate.json) は h1 ↔ h3 を許可する提案です。`candidate.decision` は `pass` でも、基準に対する `decision` は `fail` のままです。

上記の SHA-256 は配布例専用です。CI では変更候補から独立した場所で承認済みのファイルとハッシュを管理し、信頼できる比較器を使います。`--pin` が基準ファイルのバイト列と一致しない場合は終了値 2 です。

## 実測記録で確かめる

同じシェルで `--static` を `--reports` と 2 つの記録に置き換えます。

```sh
mise run hnd -- compare lab/before.cue lab/after.cue \
  --baseline lab/checks.json --pin "$pin" --candidate lab/candidate.json \
  --reports measurement/static/before.json measurement/static/after.json
```

`measurement/static/` は IP と MAC の対応を固定して **実測した** 記録です。両パスを `measurement/dynamic/` に変えると、動的 ARP の試行を再生できます。いずれも変更後の違反で終了値は 1 です。[実測記録の読み方](../measurement/README.md) と比較結果の例（[固定時](../results/static.json)・[動的 ARP 時](../results/dynamic.json)）を参照してください。

| 欄 | 読み方 |
|---|---|
| `scope`, `requirements` | 対象はインスタンス `/`、Network `lan`、通常時の ICMPv4 Echo Request。要件を送信元と宛先ごとに判定 |
| `accessPortChanges`, `linkChanges` | アクセスポートの VID と配線の変更。この例の配線変更は 0 件 |
| `directions` | 6 方向の根拠。`delivered` が `null` なら `reason` を確認 |
| `newViolations` | 基準で `pass` から `fail` に変わった方向の数。変更前が未判定なら加算しない |
| `decision` | 確認済みの違反で `fail`、必要な証拠が不足していれば `unknown`、要件を満たせば `pass` |

## ラボ構成を生成する

```sh
mise run hnd -- build lab/before.cue --case before --out build/before
mise run hnd -- build lab/after.cue --case after --out build/after
mise exec -- cargo test --locked --test build
```

`build` は新しいディレクトリに [containerlab 構成](DOCKER.md)、4 ノードの初期化スクリプト、対応表 `mapping.json`、検証範囲 `coverage.json` を出力します。既存のディレクトリは上書きしません。テストでは同梱の [out/](out/) と全ファイルをバイト単位で照合します。

対象は 1 台の Linux ブリッジ、固定 IPv4 アドレスの 3 端末、3 本の双方向リンク、2 VLAN のタグなし access に限ります。未対応の属性、未定義の参照、ポートの二重使用、VID の重複はエラーです。階層やトランクの解析には [impact](../IR.md) を使います。

`modelSha256` は入力順を保った topology の JSON 表現（UTF-8、2 字下げ、末尾に改行）のハッシュです。キーの順序が変わるだけでも値が変わります。変更した設計に既存の実測記録を流用しないでください。
