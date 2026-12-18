# containerlab 構成の検証

Rust の `hnd build` は Linux ブリッジと 3 端末の構成を生成します。配備、パケットの収集、ラボの破棄は行いません。保存済みの [実測記録の再生](../measurement/README.md) は Docker や containerlab を導入せずに実行できます。

## 生成した構成を検査する

Linux 上で [準備](../README.md) を済ませ、リポジトリ直下で実行します。出力先は既存のディレクトリと重ならないようにします。

```sh
mise --env lab install
mise run hnd -- build lab/before.cue --case before --out build/before
mise run hnd -- build lab/after.cue --case after --out build/after
mise --env lab exec -- containerlab validate -t build/before/lab.clab.yml
mise --env lab exec -- containerlab validate -t build/after/lab.clab.yml
```

両方の出力に `nodes=4 links=3` と表示されれば、containerlab が構成を読み取れています。同梱の `lab/out/` を検査する場合は `mise --env lab run clab` だけで両版を確認できます。構成の検査だけでは実際の起動や転送は確認できません。

任意で [containerlab 0.83.0 の公式 JSON Schema](https://github.com/srl-labs/containerlab/blob/v0.83.0/schemas/clab.schema.json) を保存すると、同梱の両版をオフラインで照合できます。スキーマの SHA-256 を先に確認し、必須の `name` を取り除いた対照例が不合格になることも確認します。

```sh
mise --env lab run clab-schema -- /path/to/clab.schema.json
```

## ファイルを読む

- `lab.clab.yml` は管理ネットワークを無効にし、各ノードに対応する `init/*.sh` を読み取り専用でマウントします。イメージは `hnd-lab:0.5` で、自動取得を無効にしています。
- [Dockerfile](Dockerfile) は Debian ベースのノードに `ip`、`bridge`、`ping` を用意するためのものです。Docker イメージのビルドと実配備は未検証です。
- `init/leaf.sh` は VLAN filtering を有効にし、各アクセスポートに PVID とタグなし送出を設定します。変更前後で `eth3` の VID が 20 から 10 に変わります。
- `mapping.json` にはホストとポートの対応、アドレス、VID、設計ハッシュが入ります。`coverage.json` の `runtime` は `not_run_by_build` です。

以前の特権付き収集処理は現行版に含めていません。記録形式を調べる際は [当時の実装](https://github.com/azishio/hnd/tree/00600198255a8b33ebfb8ba981e28281415eaeec/lab) を参照してください。同梱の測定値は Linux ネットワーク名前空間で取得したものです。
