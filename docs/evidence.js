"use strict";

// Summary of the h1 → h3 measurements, separate from the static design explorer.
const panel = document.querySelector(".measure");
function inspectTrial() {
  const dynamic = panel.querySelector("[name=mode]:checked").value === "dynamic";
  const after = panel.querySelector("[name=rev]:checked").value === "after";
  const entered = !dynamic || after;
  document.getElementById("echo-in").textContent = entered ? "1 件" : "0 件";
  document.getElementById("echo-out").textContent = after ? "1 件" : "0 件";
  const title = document.getElementById("reading");
  title.className = after ? "fail" : entered ? "pass" : "unknown";
  title.textContent = after ? (dynamic ? "分離違反・発生時期は不明" : "分離の新規違反")
    : entered ? "この試行では分離を確認" : "分離の成否は未判定";
  document.getElementById("reason").textContent = after
    ? "h3 側から ICMP 要求が 1 件出ています。" + (dynamic
      ? "変更前に要求の入力がなく、いつから通るようになったかは分かりません。"
      : "変更前には出なかった要求が、変更後は通りました。")
    : entered
      ? "要求を 1 件受け取り、宛先には送出しませんでした。異なる VLAN と正常な対照試験も確認しています。"
      : "ARP の要求は 3 件ありましたが、ICMP の要求がスイッチに入っていません。";
}
panel.addEventListener("change", inspectTrial);
inspectTrial();
