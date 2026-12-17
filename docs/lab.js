"use strict";

// The eight examples use selected fields from precomputed CLI results.
// Only the presentation and a copy of the chosen CUE input are built here.
const el = id => document.getElementById(id);
const hosts = [...document.querySelectorAll(".hosts select")];
const presets = [...document.querySelectorAll("button[data-key]")];
const vlanName = vid => Number(vid) === 10 ? "staff" : "guest";
const direction = value => value ? "通る" : "通らない";
const labels = {added: "追加", removed: "消失", unchanged: "変化なし"};

function showRows(report) {
  el("directions").replaceChildren();
  el("pairs").replaceChildren();
  for (const row of report.directions) {
    const check = report.requirements.find(r => r.from === row.from && r.to === row.to);
    const status = check ? check.after : "none";
    const detail = [row.from + " → " + row.to, direction(row.before.delivered),
                    direction(row.after.delivered), labels[row.change]];
    appendRow("directions", detail, status);
    if (row.from < row.to) {
      const rule = !check ? "未定義" : check.expect === "allow" ? "許可" : "分離";
      appendRow("pairs", [row.from + " ↔ " + row.to, rule, direction(row.after.delivered)], status);
    }
  }
}

function appendRow(target, fields, status) {
  const row = el(target).insertRow();
  for (const [i, value] of fields.entries()) {
    const cell = document.createElement(i === 0 ? "th" : "td");
    if (i === 0) cell.scope = "row";
    cell.textContent = value;
    row.append(cell);
  }
  const end = row.insertCell();
  end.className = status;
  end.textContent = {fail: "違反", pass: "合格", none: "対象外"}[status];
}

function explain(report, key) {
  const fail = report.decision === "fail";
  const same = key === "10-10-20";
  const all = report.added === 4;
  const blocked = report.removed === 2;
  const headline = !fail ? (same ? "現行の条件をすべて満たす" : "VLAN が逆でも通信要件は合格")
    : all ? "来客 PC と社員 PC が通信可能に"
    : report.newViolations === 4 ? "社内通信と来客の分離が両方崩れる"
    : "社内端末どうしが通信できない";
  const notes = [];
  if (blocked) notes.push("h1 と h2 が別々の VLAN に入り、必要な社内通信が失われます。");
  if (fail && (!blocked || report.newViolations === 4)) {
    notes.push("h1 と h3 が同じ VLAN に入り、来客 PC との分離が崩れます。");
  }
  if (report.uncoveredChanges.length) notes.push("新たに通る h2 ↔ h3 の 2 方向には要件がありません。来客 PC から社内端末への通信を認めるか確認します。");
  if (!fail) notes.push(same ? "現行と同じ設定です。h1 と h2 が通信でき、h3 は分離されています。"
    : "どの端末が同じ VLAN にいるかは現行と同じです。社員 PC が VLAN 10 にいることまで保証するには、割り当ての検査が別途必要です。");
  const advice = same ? "「h3 を社内へ」を選び、予測と判定がどこで変わるか確認してみましょう。"
    : !fail ? "端末の所属先はすべて変わりました。通信の可否だけを調べると、VLAN 番号の取り違えを見落とします。"
    : key === "10-10-10" ? "h3 を来客 20 に戻してみましょう。h1 との分離が回復し、h2 への通信も止まります。"
    : key === "10-20-20" ? "h2 を社内 10 に戻しましょう。h1 との通信が回復し、来客 PC との通信も止まります。"
    : "h1 と h2 を社内 10、h3 を来客 20 にすると、通信の許可と分離を両立できます。";
  const alternative = report.candidate.afterStatus === "pass"
    ? "この候補なら合格しますが、承認済みの基準では分離違反です。"
    : blocked ? "h1 と h2 が通信できないため、候補でも違反です。"
    : "h1 と h3 が分離されているため、候補では違反です。";
  el("headline").textContent = headline;
  el("advice").textContent = advice;
  el("review-note").textContent = notes.join("");
  el("candidate-note").textContent = "要件の変更案では、h1 ↔ h2 に加えて h1 ↔ h3 の通信も許可します。" + alternative;
}

function render() {
  const key = hosts.map(s => s.value).join("-");
  const report = HND_CASES[key];
  for (const preset of presets) preset.setAttribute("aria-pressed", String(key === preset.dataset.key));
  hosts.forEach((select, i) => {
    const guest = select.value === "20";
    select.parentElement.classList.toggle("guest", guest);
    document.querySelector('[data-wire="' + (i + 1) + '"]').classList.toggle("guest", guest);
  });
  el("status").textContent = report.decision.toUpperCase();
  el("status").className = "badge " + report.decision;
  el("added").textContent = report.added;
  el("removed").textContent = report.removed;
  el("violations").textContent = report.newViolations;
  explain(report, key);
  showRows(report);

  const changes = report.accessPortChanges;
  const diff = el("cue-diff").querySelector("code");
  diff.replaceChildren();
  if (!changes.length) diff.textContent = "変更なし（現行と同じ）";
  for (const change of changes) {
    for (const when of ["before", "after"]) {
      const line = document.createElement("span");
      line.className = when;
      line.textContent = (when === "before" ? "- " : "+ ") + '"' + change.port.split(".")[1]
        + '": {"sw": {"access": "' + vlanName(change[when]) + '"}}';
      diff.append(line);
    }
  }
  el("diff-caption").textContent = "ポートの設定変更 " + changes.length + " 件。配線の変更 0 件。";
  const {decision, added, removed, newViolations, uncoveredChanges} = report;
  el("excerpt").textContent = JSON.stringify({decision, added, removed, newViolations}, null, 2).slice(0,-2)
    + ',\n  "uncoveredChanges": ' + JSON.stringify(uncoveredChanges) + '\n}';
  const file = "hnd-" + key + ".cue";
  el("save").textContent = file + " を保存 ↓";
  el("save").dataset.file = file;
  el("rerun").textContent = "mise run hnd -- compare lab/before.cue build/" + file + " \\\n"
    + "  --baseline lab/checks.json --candidate lab/candidate.json --static \\\n"
    + "  --pin 8a66352700b77dd667c31e062eb8d2a44e6c86101c37f6700f70e35a2d6d9269";
  el("expected-exit").textContent = "この例の期待終了値は " + (decision === "pass" ? "0（合格）" : "1（違反）")
    + " です。上のハッシュは同梱した基準要件専用です。";
}

function choose(key) {
  key.split("-").forEach((vid, i) => { hosts[i].value = vid; });
  render();
}

for (const host of hosts) host.addEventListener("change", render);
for (const preset of presets) preset.addEventListener("click", () => choose(preset.dataset.key));
el("reset").addEventListener("click", () => choose("10-10-20"));
el("swap").addEventListener("click", () => choose("20-20-10"));
el("save").addEventListener("click", () => {
  const design = structuredClone(HND_TEMPLATE);
  const ports = design.networks.lan.nodes.leaf.ports;
  hosts.forEach((s, i) => { ports["eth" + (i + 1)].sw.access = vlanName(s.value); });
  const cue = "package lab\n\ntopology: " + JSON.stringify(design, null, 2) + "\n";
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([cue], { type: "text/plain;charset=utf-8" }));
  link.download = el("save").dataset.file;
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
});
render();
