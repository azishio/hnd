# Linux bridge の方向別測定

ここには、配布した初期化スクリプトを Linux ネットワーク名前空間で実行したときの記録を収めています。Rust の `hnd compare --reports` で、機器に接続せずに再検証できます。判定対象は **指定した ICMPv4 Echo Request が宛先スイッチポートから送出されたか** です。相手の OS への到達やすべての通信方式については判定しません。

## 測定結果

各行は両方向を別々に測定し、同じ結果になった組です。各方向の試行回数は1回です。

| 端末の組 | 変更前の要求送出 | 変更後の要求送出 | 固定要件との関係 |
|---|---|---|---|
| h1 ↔ h2 | 両方向あり | 両方向あり | 許可を維持 |
| h1 ↔ h3 | 両方向なし | 両方向あり | 分離の新規違反が2方向 |
| h2 ↔ h3 | 両方向なし | 両方向あり | 要件にない到達性の増加が2方向 |

上表は `static/` の実測値です。ここでの static は、各端末に相手の IP と MAC の対応を静的に登録することを指します。設計だけを調べる `hnd compare --static` の結果とは区別します。

`dynamic/` は通常の ARP に任せた対照実験です。変更前の h3 関連4方向では、各方向でスイッチへの入力が3件増えましたが、対象の ARP 要求が3件、ICMP 要求が0件でした。ICMP の送出は未判定です。変更後は h1 ↔ h3 の両方向で要求を観測して分離違反を確認できますが、比較元が未判定のため新規違反とは数えません。

## 保存した記録の照合

配布物のルートで次を実行します。承認する要件ファイルの SHA-256 は独立に保持します。下記の値は配布した `lab/checks.json` 専用です。

```sh
pin=8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
mise run hnd -- compare lab/before.cue lab/after.cue \
  --baseline lab/checks.json --pin "$pin" --candidate lab/candidate.json \
  --reports measurement/static/before.json measurement/static/after.json
mise run hnd -- compare lab/before.cue lab/after.cue \
  --baseline lab/checks.json --pin "$pin" --candidate lab/candidate.json \
  --reports measurement/dynamic/before.json measurement/dynamic/after.json
```

両コマンドとも変更後の違反により終了値は 1 です。自動実行では1件目の結果を記録してから2件目へ進んでください。

## 取得時の条件と照合範囲

現行の CLI は保存した証拠の検証と比較を行います。管理者権限で新たにパケットを収集する機能は含みません。収集時の処理と手順は [当時の実装](https://github.com/azishio/hnd/tree/00600198255a8b33ebfb8ba981e28281415eaeec/measurement) で確認できます。

- 設計と近隣登録方式の組ごとに、新規の 4 名前空間と 3 対の veth を用意し、`lab/out/<版>/init/` のスクリプトで初期化しました。
- leaf の 3 ポートで送受信アドレス、ICMP ID、シーケンス番号を照合し、送信元側への入力と宛先側への送出を別々に記録しました。ping の応答は往復の参考値です。
- 再生時は設計・基準・収集器・初期化スクリプトのハッシュと環境、前後の VLAN 表、近隣情報、フレーム要約、カウンターなどを検証します。記録の矛盾や欠落で比較できない場合は終了値 2 です。
- h1 ↔ h2 を正常系の対照とします。両方向の対照が正常で VLAN が異なる場合に限り、対象要求の入力 1・送出 0 をこの試行での非送出と扱います。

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
