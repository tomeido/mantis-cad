(() => {
  "use strict";
  const toggle = document.getElementById("language");
  const text = [...document.querySelectorAll("[data-ko]")];
  for (const el of text) el.dataset.en = el.textContent;
  for (const img of document.images) img.dataset.altEn = img.alt;
  function translate(ko) {
    const lang = ko ? "ko" : "en";
    document.documentElement.lang = lang;
    for (const el of text) el.textContent = el.dataset[lang];
    for (const img of document.images) img.alt = ko ? img.dataset.altKo : img.dataset.altEn;
    toggle.lang = ko ? "en" : "ko";
    toggle.textContent = ko ? "English" : "KO";
  }
  translate(navigator.language.toLowerCase().startsWith("ko"));
  toggle.addEventListener("click", () => translate(toggle.lang === "ko"));
})();
