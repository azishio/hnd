# containerlab で実測する場合

このオプションでは `verify.py` が各版の観測値を保存し、`compare.py` が両版に同じ要件を適用する。オフラインの再生には Docker も管理者権限も不要。

## 専用の Linux ホストを用意する

- テスト用の隔離環境だけで実行する。Docker はローカルの `/var/run/docker.sock`、containerlab は v0.83.0 を使用する。両方が同じローカルデーモンを参照することを確認する。Linux bridge の VLAN filtering、veth、コンテナ内でのネットワーク設定とパケット採取が必要。
- `lab/` で次を順に実行し、各コマンドの成否を確認する。`hnd05-before`、`hnd05-after`、対象コンテナ、イメージタグ、同名の出力ファイルが既に存在する場合は中止する。ラボの再利用や一括削除は行わない。
- イメージ作成時は Debian とパッケージ配布元へのアクセスが必要。ビルドごとの厳密な再現にはベースイメージとパッケージの版を固定する。比較する2版には同じビルドのイメージを使う。

```sh
containerlab version
docker version
containerlab inspect --all
docker ps -a --filter name=clab-hnd05-
docker image ls hnd-lab:0.5
python3 -B build.py
containerlab validate -t out/before/lab.clab.yml
containerlab validate -t out/after/lab.clab.yml
```

```sh
docker build -t hnd-lab:0.5 - < Dockerfile
docker image inspect hnd-lab:0.5 --format '{{.Id}}'
RUN_ID=$(python3 -c 'import uuid; print(uuid.uuid4())')
RESULTS=$(mktemp -d)
printf '%s\n' "$RUN_ID" "$RESULTS"
```

## 変更前と変更後を個別に配備する

同じシェルで実施する。まず変更前の配備成功を確認する。生成された4ノードと3本の配線が対象であることを確認する。

```sh
containerlab deploy -t out/before/lab.clab.yml
containerlab inspect -t out/before/lab.clab.yml
python3 -B verify.py before --mode static --run-id "$RUN_ID" > "$RESULTS/before.json"
cat "$RESULTS/before.json"
```

自分の試験で作成した対象と確認できたラボのみ、結果を保存した後で破棄する。途中で失敗した場合もエラー記録を残し、そのラボの後片付けを行う。対象を確認できないときは破棄しない。

```sh
containerlab destroy -t out/before/lab.clab.yml
```

変更後を独立に配備し、同様に測定・保存する。

```sh
containerlab deploy -t out/after/lab.clab.yml
containerlab inspect -t out/after/lab.clab.yml
python3 -B verify.py after --mode static --run-id "$RUN_ID" > "$RESULTS/after.json"
cat "$RESULTS/after.json"
```

```sh
containerlab destroy -t out/after/lab.clab.yml
```

`verify.py` の終了値は収集完了が 0、収集失敗が 2。変更後の違反は次の比較で判定する。下記のハッシュは配布例専用。運用では承認時に変更候補の外へ保管した SHA-256 を用いる。

```sh
python3 -B compare.py --reports "$RESULTS/before.json" "$RESULTS/after.json" \
  --pin 8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269
```

静的近隣の例では新規違反 2 方向、要件外の追加 2 方向、終了値 1 を期待する。

## 観測の範囲

- `static` は各端末にほかの2端末の近隣情報を一時登録し、測定後に自分で追加した項目を削除する。途中で失敗した場合は再利用を避ける。`dynamic` は空の近隣表から ARP 解決を試みる。別の試行 ID と新規の配備を使い、前後で同じモードを指定する。
- 配備の照合には名前、ラベル、イメージ ID、実行状態、管理ネットワークの無効化、読み取り専用 bind の実パスを使う。これらの一致だけで所有権は保証できない。専用の実行環境を使う。
- 各方向で1回だけ ping を送る。`capture_echo.py` は leaf 内で対象 IPv4 の送受信アドレス、Echo Request の識別子とシーケンス番号を照合し、送信元側の入力と宛先側の送出を集計する。パケット内容の保存は行わない。採取損失やコマンド失敗は未判定にする。
- 受信増分があっても ARP のみなら Echo Request の未到達は立証できない。往復応答と宛先ポートへの送出を別々に保存する。パケット1個の結果を全プロトコルや全時間帯に一般化しない。
- 配布時に Linux 名前空間で測定本体を試験し、Docker の照合と異常系をモックで検査した。Docker でのイメージ作成、containerlab からの実配備・破棄は未確認。
