// The command palette (Ctrl or Cmd + K, or the search button): every page you may open, and the titles of the library.
import { h, clear, art, kindLabel } from "./ui.js";
import { getOr, can } from "./api.js";
import { icon } from "./icons.js";

let open = null;

/** `pages`: [href, label, icon] of the navigation, already filtered by permission. */
export function palette(pages, go) {
  if (open) { open.close(); return; }
  if (document.querySelector("dialog[open]")) return;
  const titlesOn = can("library.manage");
  const ask = h("input#palette-ask", { type: "text", role: "combobox", "aria-expanded": "true", "aria-controls": "palette-list", "aria-autocomplete": "list", "aria-label": titlesOn ? "Search pages and titles" : "Search pages", placeholder: titlesOn ? "Search pages and titles" : "Search pages", autocomplete: "off", spellcheck: "false" });
  const list = h("ul#palette-list", { role: "listbox", "aria-label": "Results" });
  const none = h("p.none", { role: "status", hidden: true }, "Nothing matches.");
  const d = open = h("dialog.palette.glass-strong", { "aria-label": "Search" }, h("div.ask", icon("search"), ask, h("kbd", "Esc")), list, none);
  let hits = [];
  let at = 0;
  let titles = [];

  const pick = (href) => { d.close(); go(href); };
  function mark(i) {
    at = i;
    [...list.children].forEach((li, n) => li.setAttribute("aria-selected", String(n === at)));
    const li = list.children[at];
    if (li) { ask.setAttribute("aria-activedescendant", li.id); li.scrollIntoView({ block: "nearest" }); } else ask.removeAttribute("aria-activedescendant");
  }
  function draw() {
    const q = ask.value.trim().toLowerCase();
    // Names that start with the words come first.
    const rank = (s) => (s.toLowerCase().startsWith(q) ? 0 : 1);
    const found = (all, name) => all.filter((x) => name(x).toLowerCase().includes(q)).sort((a, b) => rank(name(a)) - rank(name(b)));
    hits = [
      ...found(pages, (p) => p[1]).map(([href, label, ic]) => ({ href, el: [icon(ic), h("span.grow", label)] })),
      ...(q ? found(titles, (t) => t.name).slice(0, 12) : []).map((t) => ({ href: `/library/${t.id}`, el: [art(t.id, t.name), h("span.grow", t.name), h("span.muted.small", [kindLabel(t.kind), t.year].filter(Boolean).join(" · "))] })),
    ];
    clear(list, hits.map((x, i) => h("li", { role: "option", id: `hit-${i}`, on: { click: () => pick(x.href), pointermove: () => i !== at && mark(i) } }, x.el)));
    none.hidden = hits.length > 0;
    mark(0);
  }
  ask.addEventListener("input", draw);
  ask.addEventListener("keydown", (ev) => {
    const step = { ArrowDown: 1, ArrowUp: -1 }[ev.key];
    if (step && hits.length) { ev.preventDefault(); mark((at + step + hits.length) % hits.length); }
    if (ev.key === "Enter" && hits[at]) { ev.preventDefault(); pick(hits[at].href); }
  });
  d.addEventListener("click", (ev) => { if (ev.target === d) d.close(); });
  d.addEventListener("close", () => { open = null; d.remove(); });
  document.body.append(d);
  d.showModal();
  draw();
  if (titlesOn) getOr("/library/titles?compact=true", []).then((t) => { titles = t; if (ask.value) draw(); }).catch(() => {});
}
