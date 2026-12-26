(() => {
  "use strict";
  const toggle = document.getElementById("language");
  const text = [...document.querySelectorAll("[data-ko]")];
  for (const el of text) el.dataset.en = el.textContent;
  for (const img of document.images) img.dataset.altEn = img.alt;
  function translate(ko) {
    const lang = ko ? "ko" : "en";
    document.documentElement.lang = lang;
    const studio = document.querySelector("a[data-studio]");
    if (studio) studio.href = "studio/?lang=" + lang;
    for (const link of document.querySelectorAll("a[data-models], a[data-compare], a[data-materials]")) link.search = "?lang=" + lang;
    const bridges = document.getElementById("bridges");
    if (bridges) bridges.src = ko ? "studio/models.png" : "studio/models-en.png";
    for (const el of text) el.textContent = el.dataset[lang];
    for (const img of document.images) img.alt = ko ? img.dataset.altKo : img.dataset.altEn;
    toggle.lang = ko ? "en" : "ko";
    toggle.textContent = ko ? "English" : "KO";
  }
  const lang = new URLSearchParams(location.search).get("lang");
  translate(lang === "ko" || (lang !== "en" && navigator.language.toLowerCase().startsWith("ko")));
  toggle.addEventListener("click", () => translate(toggle.lang === "ko"));
})();

(() => {
  "use strict";
  const modal = document.getElementById("player");
  if (!modal || !modal.showModal) return;
  const video = modal.querySelector("video");
  for (const link of document.querySelectorAll("a[data-play]")) {
    link.addEventListener("click", event => {
      if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
      event.preventDefault();
      document.getElementById("clipName").textContent = link.querySelector("span").textContent;
      document.getElementById("saveClip").href = link.href;
      video.replaceChildren();
      for (const [lang, label] of [["ko", "한국어"], ["en", "English"]]) {
        const track = document.createElement("track");
        track.kind = "captions";
        track.srclang = lang;
        track.label = label;
        track.src = link.href.replace(/\.mp4$/, "." + lang + ".vtt");
        video.append(track);
      }
      video.src = link.href;
      modal.showModal();
      video.play().catch(() => video.focus());
    });
  }
  document.getElementById("dismiss").addEventListener("click", () => modal.close());
  modal.addEventListener("close", () => {
    video.pause();
    video.removeAttribute("src");
    video.load();
  });
})();
