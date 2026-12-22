// Mode, accent and glass: read from localStorage before the first paint, set as data attributes on <html> (tokens.css does the rest).
// Loaded as a plain script in <head>. Buttons with data-look="theme|accent|glass" work wherever they are; a page that adds them later fires "look" on document.
// Copies in crates/server/web/js/ and website/static/ are written by brand/gen_tokens.py.
(() => {
  const root = document.documentElement;
  const OK = {
    theme: ["system", "light", "dark"],
    accent: ["red", "blue", "violet", "teal", "green", "amber", "rose", "graphite"],
    glass: ["on", "off"],
  };
  const read = (k) => { try { const v = localStorage.getItem("nocturne." + k); return OK[k].includes(v) ? v : null; } catch { return null; } };
  const less = matchMedia("(prefers-reduced-transparency: reduce), (prefers-reduced-motion: reduce)");
  const now = (k) => read(k) || { theme: "system", accent: "red", glass: less.matches ? "off" : "on" }[k];
  function apply() {
    for (const k of Object.keys(OK)) {
      const v = read(k);
      if (v && v !== "system") root.dataset[k] = v; else delete root.dataset[k];
    }
  }
  function sync() {
    for (const b of document.querySelectorAll("[data-look]")) {
      const k = b.dataset.look;
      b.setAttribute("aria-pressed", String(k === "glass" ? now(k) === "on" : now(k) === b.value));
    }
  }
  apply();
  root.dataset.lookReady = "";
  document.addEventListener("click", (ev) => {
    const b = ev.target.closest?.("[data-look]");
    if (!b) return;
    const k = b.dataset.look, v = k === "glass" ? (now(k) === "on" ? "off" : "on") : b.value;
    if (!OK[k]?.includes(v)) return;
    try { localStorage.setItem("nocturne." + k, v); } catch { root.dataset[k] = v; }
    apply();
    sync();
  });
  document.addEventListener("look", sync);
  document.addEventListener("DOMContentLoaded", sync);
  less.addEventListener?.("change", sync);
  addEventListener("storage", () => { apply(); sync(); });
})();
