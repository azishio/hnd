"use strict";

for (const block of document.querySelectorAll("pre.shell")) {
  const button = document.createElement("button");
  button.className = "copy";
  button.textContent = "コピー";
  button.type = "button";
  button.setAttribute("aria-live", "polite");
  let timer;
  button.addEventListener("click", async () => {
    const code = block.querySelector("code");
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = "コピー済み";
    } catch {
      const range = document.createRange();
      range.selectNodeContents(code);
      const selection = window.getSelection();
      selection.removeAllRanges();
      selection.addRange(range);
      button.textContent = "選択済み";
    }
    clearTimeout(timer);
    timer = setTimeout(() => { button.textContent = "コピー"; }, 2200);
  });
  const frame = document.createElement("div");
  frame.className = "command";
  const title = document.createElement("div");
  title.textContent = "SHELL";
  title.append(button);
  block.replaceWith(frame);
  frame.append(title, block);
}

const anchors = [...document.querySelectorAll(".toc a[href^='#']")];
if (anchors.length) {
  const parts = anchors.map(a => document.getElementById(a.hash.slice(1)));
  function highlight() {
    let index = 0;
    parts.forEach((part, i) => { if (part.getBoundingClientRect().top < 160) index = i; });
    if (window.scrollY + window.innerHeight >= document.documentElement.scrollHeight - 2) index = parts.length - 1;
    anchors.forEach((a,i) => {
      if (i === index) a.setAttribute("aria-current","location");
      else a.removeAttribute("aria-current");
    });
  }
  window.addEventListener("scroll", highlight, {passive:true});
  window.addEventListener("resize", highlight);
  highlight();
}
