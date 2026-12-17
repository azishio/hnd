"use strict";

const demo = document.querySelector(".demo");
const byId = (id) => document.getElementById(id);

function displayMeasurement() {
  const before = demo.querySelector("[name=rev]:checked").value === "before";
  const arp = demo.querySelector("[name=mode]:checked").value === "dynamic";
  demo.dataset.revision = before ? "before" : "after";
  byId("diagram-desc").textContent = before
    ? "h1、h2 は VLAN 10、h3 は VLAN 20 に所属。"
    : "h1、h2、h3 の全端末が VLAN 10 に所属。";
  byId("vid").textContent = before ? "VLAN 20" : "VLAN 10";
  const delivery = before ? (arp ? "未判定" : "なし") : "あり";
  byId("f13").textContent = delivery;
  byId("f23").textContent = delivery;
  const isolation = byId("s13");
  isolation.className = before ? (arp ? "unknown" : "pass") : "fail";
  isolation.textContent = before ? (arp ? "未判定" : "分離を確認") : "分離違反";
  let headline;
  let explanation;
  if (before && arp) {
    headline = "h3 に関わる 4 方向が未判定";
    explanation = "各方向で ARP 要求を 3 件観測し、ICMP 要求は 0 件でした。試験対象の要求が届いていないため、分離を確認できません。";
  } else if (before) {
    headline = "4 方向の要件すべてに合格";
    explanation = "h3 は別の VLAN に属します。h1 と h3 の間では両方向で ICMP 要求の入力を確認し、宛先への送出はありません。";
  } else if (arp) {
    headline = "2 方向で違反、発生時期は不明";
    explanation = "変更後の h1 と h3 の間で両方向の送出を確認しました。変更前が未判定のため、新規違反として数えるのは 0 方向です。";
  } else {
    headline = "4 方向で転送が増え、2 方向で違反";
    explanation = "h3 が h1、h2 と同じ VLAN に入ります。h2 と h3 の間で増える 2 方向には、分離を求める要件がありません。";
  }
  byId("headline").textContent = headline;
  byId("explanation").textContent = explanation;
}

demo.addEventListener("change", displayMeasurement);
displayMeasurement();

for (const block of document.querySelectorAll("pre:not(.trace)")) {
  if (!navigator.clipboard) break;
  const button = document.createElement("button");
  button.className = "copy";
  button.textContent = "コピー";
  button.type = "button";
  button.setAttribute("aria-live", "polite");
  let timer;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(block.querySelector("code").textContent);
      button.textContent = "コピー済み";
    } catch {
      const range = document.createRange();
      range.selectNodeContents(block.querySelector("code"));
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      button.textContent = "選択済み";
    }
    clearTimeout(timer);
    timer = setTimeout(() => {button.textContent = "コピー";}, 2200);
  });
  const wrap = document.createElement("div");
  wrap.className = "command";
  block.replaceWith(wrap);
  wrap.append(block, button);
}
