(() => {
  "use strict";
  const el = id => document.getElementById(id);
  const translations = document.querySelectorAll("[data-ko]");
  for (const node of translations) node.dataset.en = node.textContent;
  let ko = navigator.language.toLowerCase().startsWith("ko");
  let lamp = true, started, interval, elapsed, outcome;
  const t = (en, kr) => ko ? kr : en;
  const pad = n => String(n).padStart(2, "0");
  function format(ms) {
    const seconds = Math.floor(ms / 1000);
    return pad(Math.floor(seconds / 60)) + ":" + pad(seconds % 60);
  }
  function translate() {
    document.documentElement.lang = ko ? "ko" : "en";
    document.title = t("Rhino beta test", "Rhino 베타 테스트") + " · MantisCAD Review";
    for (const node of translations) node.textContent = ko ? node.dataset.ko : node.dataset.en;
    el("lang").textContent = t("한국어", "English");
    el("lang").lang = t("ko", "en");
    el("walk").href = "https://github.com/tomeido/mantis-cad/blob/main/docs/review/" + t("README.md", "ko.md");
    el("help").hash = t("english", "한국어");
    choose(lamp);
    if (outcome) preview();
  }
  function choose(isLamp) {
    lamp = isLamp;
    el("lamp").setAttribute("aria-pressed", lamp);
    el("facade").setAttribute("aria-pressed", !lamp);
    el("rhino").hidden = !lamp;
    el("gh").hidden = lamp;
    el("sample").src = lamp ? "rhino-lamp.png" : "rhino-facade.png";
    el("a").textContent = lamp ? "A   240 mm" : t("A   6 bays", "A   6칸");
    el("b").textContent = lamp ? "B   320 mm" : t("B   9 bays", "B   9칸");
  }
  function tick() {
    elapsed = Math.max(0, Date.now() - started);
    el("time").textContent = format(elapsed);
  }
  function start() {
    started = Date.now();
    tick();
    interval = setInterval(tick, 250);
    el("start").hidden = true;
    el("finish").hidden = el("stuck").hidden = el("download").hidden = false;
    el("download").focus({preventScroll:true});
    el("download").scrollIntoView({block:"center"});
  }
  function stop(complete) {
    clearInterval(interval);
    tick();
    outcome = complete ? "finish" : "stuck";
    el("finish").hidden = el("stuck").hidden = el("steps").hidden = true;
    el("results").hidden = el("reset").hidden = false;
    preview();
    el("summary").focus({preventScroll:true});
    el("clock").scrollIntoView({block:"start"});
  }
  function preview() {
    const report = el("summary").textContent = outcome === "finish"
      ? t("Comparison complete", "비교 완료") : t("Stopped before comparison", "비교 전 중단");
    const answer = id => el(id).value ? el(id).selectedOptions[0].textContent : "—";
    const build = el("version").validity.valid ? el("version").value : "—";
    const lines = ["MantisCAD Review 0.1.0-beta.1 · " + report,
      "Rhino " + build + " · " + el(lamp ? "lamp" : "facade").textContent,
      t("Elapsed ", "경과 시간 ") + format(elapsed) + "." + String(elapsed % 1000).padStart(3, "0") + " (mm:ss.SSS)",
      t("Help from others · ", "다른 사람의 도움 · ") + answer("assistance")];
    if (el("step").value) lines.push(t("Hardest step · ", "가장 어려운 단계 · ") + answer("step"));
    el("preview").value = lines.join("\n");
    el("status").textContent = "";
  }
  async function copy() {
    for (const id of ["version","assistance"]) {
      if (!el(id).reportValidity()) return;
    }
    try {
      await navigator.clipboard.writeText(el("preview").value);
      el("status").textContent = t("Copied. Paste your feedback in the GitHub thread.", "복사했습니다. GitHub 모집 글에 댓글로 붙여 넣으세요.");
    } catch {
      el("preview").select();
      el("status").textContent = t("Copy the selected text manually.", "선택한 내용을 직접 복사하세요.");
    }
  }
  el("lang").onclick = () => { ko = !ko; translate(); };
  el("lamp").onclick = () => choose(true);
  el("facade").onclick = () => choose(false);
  el("start").onclick = start;
  el("finish").onclick = () => stop(true);
  el("stuck").onclick = () => stop(false);
  el("copy").onclick = copy;
  el("reset").onclick = () => {
    if (!confirm(t("Clear the timer and answers?", "시간과 입력한 답변을 지울까요?"))) return;
    el("version").value = el("assistance").value = el("step").value = el("preview").value = "";
    el("results").hidden = el("reset").hidden = el("download").hidden = true;
    el("steps").hidden = el("start").hidden = false;
    el("time").textContent = "00:00";
    outcome = started = elapsed = undefined;
    el("start").focus();
    window.scrollTo(0, 0);
  };
  for (const id of ["version","assistance","step"]) el(id).oninput = preview;
  translate();
})();
