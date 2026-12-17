# Linux bridge の方向別測定

このディレクトリには、配布した初期化スクリプトを Linux ネットワーク名前空間で実行した記録と、同じ条件で再測定する `collect.py` を収めています。判定対象は **指定した ICMPv4 Echo Request が宛先スイッチポートから送出されたか** です。相手の OS への到達やすべての通信方式については判定しません。

## 測定結果

各行は両方向を別々に測定し、同じ結果になった組です。各方向の試行回数は1回です。

| 端末の組 | 変更前の要求送出 | 変更後の要求送出 | 固定要件との関係 |
|---|---|---|---|
| h1 ↔ h2 | 両方向あり | 両方向あり | 許可を維持 |
| h1 ↔ h3 | 両方向なし | 両方向あり | 分離の新規違反が2方向 |
| h2 ↔ h3 | 両方向なし | 両方向あり | 要件にない到達性の増加が2方向 |

上表は `static/` の実測値です。ここでの static は、各端末に相手の IP と MAC の対応を静的に登録することを指します。設計だけを調べる `compare.py --static` の結果とは区別します。

`dynamic/` は通常の ARP に任せた対照実験です。変更前の h3 関連4方向では、各方向でスイッチへの入力が3件増えましたが、対象の ARP 要求が3件、ICMP 要求が0件でした。ICMP の送出は未判定です。変更後は h1 ↔ h3 の両方向で要求を観測して分離違反を確認できますが、比較元が未判定のため新規違反とは数えません。

## 保存した記録の照合

配布物のルートで次を実行します。承認する要件ファイルの SHA-256 は独立に保持します。下記の値は配布した `lab/checks.json` 専用です。

```sh
pin=8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
python3 -B lab/compare.py --pin "$pin" --reports measurement/static/before.json measurement/static/after.json
python3 -B lab/compare.py --pin "$pin" --reports measurement/dynamic/before.json measurement/dynamic/after.json
```

両コマンドとも変更後の違反により終了値は 1 です。自動実行では1件目の結果を記録してから2件目へ進んでください。

## 再測定

外部 NIC のない使い捨ての Linux VM で、管理者として実行します。Python 3.12 以上、iproute2 の ip と bridge、iputils の ping（`-e` 対応）、sh、mount、rm、touch が必要です。カーネル側では名前空間、veth、ブリッジの VLAN filtering、AF_PACKET を有効にしてください。VM にすでに配布物を置いた状態で、ルートディレクトリから実行します。

```sh
python3 -B measurement/collect.py --isolated-vm --output new-measurement
```

出力先には存在しないディレクトリ名を指定します。比較時は上記コマンドの `measurement/` を `new-measurement/` に置き換えます。収集の終了値 0 は測定完了を表し、要件の判定は比較器が行います。

- 実行元に lo 以外のインターフェースがあると停止します。配布例専用に両版の設計ハッシュ、配線、IP、初期化スクリプトのハッシュを照合します。
- 版と近隣登録方式の組ごとに新しい4名前空間と3対の veth を作成します。初期化には `lab/out/<版>/init/` を使用します。各ノードの完了マーカーは専用の一時ディレクトリに置きます。終了処理は今回作成した名前空間を対象にします。
- 1回の測定で方向を順に切り替え、ICMP ID とシーケンス番号、送信元と宛先アドレスで要求を照合します。監視するのは leaf の3ポートです。入力と宛先ポートへの送出を個別に記録し、ping の応答は往復の参考値として保存します。
- 途中で失敗した場合は生成途中の記録を比較に使わず、原因を確認した後、新しい VM と新しい出力先でやり直してください。

## 証拠の読み方と範囲

ファイルは `<近隣登録方式>/<版>.json` です。保存した実験は QEMU のソフトウェアエミュレーション、外部 NIC なし、Debian Linux 6.12.117、IPv6 無効の条件で行いました。観測時刻は VM の UTC 時計です。実機、Docker イメージ、containerlab の配備や後片付けの証明には使えません。

| フィールド | 観測内容 |
|---|---|
| `runId`, `observedAt`, `finishedAt`, `kernel`, `tools` | 実験の識別子、測定時刻、実行環境 |
| `modelSha256`, `checksSha256`, `collectorSha256`, `initSha256` | 対象設計、要件、収集器、初期化スクリプトの照合情報 |
| `interfacesBefore/After`, `bridgeVlans/After` | 測定前後のリンク、アドレス、ブリッジ、各ポートの PVID とタグなし送出 |
| `neighboursBefore`, `probes[].route` | 近隣表と、送信元から相手へ向かう直結経路 |
| `ingressDelta`, `echoIn`, `echoOut`, `reply` | 送信側ポートの全受信数の増分、対象要求の入力数、宛先ポートへの要求送出数、ping 応答 |
| `frames`, `captureStatistics`, `ping` | ポート別の ARP と ICMP のヘッダー要約、Linux ソケットの受信数とドロップ数、ping の標準出力 |

`captureComplete` は収集処理が完了して各ソケットのドロップ数が 0 だったことを表します。記録は対象フレームの識別に必要な項目に絞っています。パケット全体や物理線上の信号は保存していません。ハッシュはファイルの取り違えを検出するためのもので、測定主体の署名は含みません。
