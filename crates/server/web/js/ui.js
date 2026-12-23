// DOM and formatting helpers. Everything is built with createElement and textContent: server data never reaches innerHTML.
import { picture } from "./api.js";
import { icon } from "./icons.js";

/** h("div.card#id", {attrs, on: {click}}, ...children). Children: nodes, strings, numbers, arrays, null/false (skipped). */
export function h(spec, attrs, ...kids) {
  if (attrs === null || typeof attrs !== "object" || attrs instanceof Node || Array.isArray(attrs)) {
    kids.unshift(attrs);
    attrs = {};
  }
  // "tag#id.class1.class2", id and classes in any order.
  const parts = spec.match(/^[^.#]*|[.#][^.#]*/g);
  const el = document.createElement(parts[0] || "div");
  const classes = [];
  for (const p of parts.slice(1)) {
    if (p[0] === "#") el.id = p.slice(1);
    else classes.push(p.slice(1));
  }
  if (classes.length) el.className = classes.join(" ");
  for (const [k, v] of Object.entries(attrs)) {
    if (v === undefined || v === null || v === false) continue;
    if (k === "on") for (const [ev, fn] of Object.entries(v)) el.addEventListener(ev, fn);
    else if (k === "class") el.className = [el.className, v].filter(Boolean).join(" ");
    else if (k === "value") el.value = v;
    else if (k === "checked" || k === "selected" || k === "disabled" || k === "required") el[k] = !!v;
    else el.setAttribute(k, v === true ? "" : String(v));
  }
  append(el, kids);
  return el;
}

function append(el, kids) {
  for (const k of kids) {
    if (k === null || k === undefined || k === false) continue;
    if (Array.isArray(k)) append(el, k);
    else el.append(k instanceof Node ? k : String(k));
  }
}

export function clear(el, ...kids) {
  el.replaceChildren();
  append(el, kids);
  return el;
}

export const KINDS = [
  ["movie", "Movies", "Movie"],
  ["series", "Shows", "Show"],
  ["music", "Music", "Artist"],
  ["book", "Books", "Author"],
];
export const kindLabel = (k) => (KINDS.find((x) => x[0] === k) || [k, k, k])[2];

// Contract order is worst to best within each family.
export const QUALITIES = {
  video: ["unknown", "cam", "telesync", "telecine", "dvd", "sdtv", "web_rip480", "web_dl480", "bluray480", "bluray576", "hdtv720", "web_rip720", "web_dl720", "bluray720", "hdtv1080", "web_rip1080", "web_dl1080", "bluray1080", "remux1080", "hdtv2160", "web_rip2160", "web_dl2160", "bluray2160", "remux2160"],
  music: ["unknown", "mp3_low", "mp3_192", "mp3_vbr", "mp3_256", "mp3_320", "aac", "ogg", "alac", "flac", "flac24"],
  book: ["unknown", "pdf", "mobi", "azw3", "epub", "audiobook_mp3", "audiobook_m4b"],
};
export const qualitiesFor = (kind) => (kind === "music" ? QUALITIES.music : kind === "book" ? QUALITIES.book : QUALITIES.video);

const QNAMES = {
  unknown: "Unknown", cam: "CAM", telesync: "TELESYNC", telecine: "TELECINE", dvd: "DVD", sdtv: "SDTV",
  remux1080: "Remux-1080p", remux2160: "Remux-2160p", mp3_low: "MP3 (low)", mp3_192: "MP3-192", mp3_vbr: "MP3-VBR",
  mp3_256: "MP3-256", mp3_320: "MP3-320", aac: "AAC", ogg: "OGG Vorbis", alac: "ALAC", flac: "FLAC", flac24: "FLAC 24bit",
  pdf: "PDF", mobi: "MOBI", azw3: "AZW3", epub: "EPUB", audiobook_mp3: "MP3 audiobook", audiobook_m4b: "M4B audiobook",
};
export function qualityName(q) {
  if (!q) return "";
  if (QNAMES[q]) return QNAMES[q];
  const m = /^(web_rip|web_dl|bluray|hdtv)(\d+)$/.exec(q);
  if (!m) return q;
  const src = { web_rip: "WEBRip", web_dl: "WEBDL", bluray: "Bluray", hdtv: "HDTV" }[m[1]];
  return `${src}-${m[2]}p`;
}

// Binary units, like the desktop app (nocturne_core::download::bytes).
export function bytes(n) {
  if (n === null || n === undefined) return "";
  const u = ["B", "KiB", "MiB", "GiB", "TiB"];
  let i = 0;
  let v = Number(n);
  while (v >= 1024 && i < u.length - 1) { v /= 1024; i++; }
  return `${v.toFixed(i && v < 10 ? 1 : 0)} ${u[i]}`;
}
export const rate = (n) => (n ? `${bytes(n)}/s` : "0 B/s");

export function duration(secs) {
  if (secs === null || secs === undefined) return "";
  secs = Math.max(0, Math.round(secs));
  const d = Math.floor(secs / 86400), hh = Math.floor((secs % 86400) / 3600), m = Math.floor((secs % 3600) / 60);
  if (d) return `${d}d ${hh}h`;
  if (hh) return `${hh}h ${m}m`;
  if (m) return `${m}m`;
  return `${secs}s`;
}

export function when(ts) {
  if (!ts) return "never";
  const diff = Date.now() / 1000 - ts;
  const abs = Math.abs(diff);
  const s = abs < 60 ? "moments" : duration(abs);
  return diff >= 0 ? `${s} ago` : `in ${s}`;
}
export const dateTime = (ts) => (ts ? new Date(ts * 1000).toLocaleString() : "");
export const dateOnly = (ts) => (ts ? new Date(ts * 1000).toLocaleDateString() : "");

export function toast(msg, error = false) {
  const t = h("div.toast.glass-strong", { class: error ? "error" : "" }, msg);
  document.getElementById("toasts").append(t);
  setTimeout(() => t.remove(), error ? 8000 : 4000);
}

/** One line for the summary of a finished scan: "3 files gone, 2 found". */
export function scanResult(s) {
  if (s.unavailable) return "The folder cannot be read (not mounted?): nothing was changed";
  const n = (v, one, many) => (v ? `${v} ${v === 1 ? one : many}` : null);
  const bits = [n(s.gone, "file gone", "files gone"), n(s.recorded, "found", "found"), n(s.titles_added, "new title", "new titles"), n(s.unmatched, "unmatched", "unmatched")].filter(Boolean);
  return bits.length ? bits.join(", ") : "Nothing changed";
}

/** Run an async action from a button: disables it meanwhile, toasts errors. */
export async function act(btn, fn, okMsg) {
  if (btn) btn.disabled = true;
  try {
    const r = await fn();
    if (okMsg) toast(okMsg);
    return r;
  } catch (e) {
    toast(e.message || String(e), true);
  } finally {
    if (btn) btn.disabled = false;
  }
}

/** A modal <dialog>. `body` nodes; `buttons`: [{label, primary, danger, value}] ; resolves to the clicked value or null. */
export function dialog(title, body, buttons, { wide = false, onSubmit } = {}) {
  return new Promise((resolve) => {
    const d = h("dialog.sheet.glass-strong", { class: wide ? "wide" : "", "aria-labelledby": "dlg-title" });
    const form = h("form", { method: "dialog" });
    let result = null;
    const foot = h("footer",
      buttons.map((b) => h("button.btn", {
        type: b.value === "cancel" ? "button" : "submit",
        class: b.primary ? "primary" : b.danger ? "danger" : "",
        value: b.value,
        on: b.value === "cancel" ? { click: () => d.close() } : {},
      }, b.label)));
    form.append(h("header", h("h2#dlg-title", title)), h("div.body", body), foot);
    form.addEventListener("submit", async (ev) => {
      const v = ev.submitter ? ev.submitter.value : "ok";
      if (onSubmit) {
        ev.preventDefault();
        const btn = ev.submitter;
        if (btn) btn.disabled = true;
        try {
          const r = await onSubmit(v, form);
          if (r !== false) { result = r === undefined ? v : r; d.close(); }
        } catch (e) {
          toast(e.message || String(e), true);
        } finally {
          if (btn) btn.disabled = false;
        }
      } else {
        result = v;
      }
    });
    d.append(form);
    d.addEventListener("close", () => { d.remove(); resolve(result); });
    document.body.append(d);
    d.showModal();
    const first = form.querySelector("input, select, textarea");
    if (first) first.focus();
  });
}

export const confirm = (title, text, label = "Confirm", danger = true) =>
  dialog(title, [h("p", text)], [
    { label: "Cancel", value: "cancel" },
    { label, value: "yes", primary: !danger, danger },
  ]).then((v) => v === "yes");

export function field(label, input, hint) {
  return h("label.field", h("span", label), input, hint ? h("small", hint) : null);
}

export function sw(name, checked, label) {
  const input = h("input", { type: "checkbox", name, checked, role: "switch" });
  const word = h("span", checked ? "ON" : "OFF");
  input.addEventListener("change", () => { word.textContent = input.checked ? "ON" : "OFF"; });
  return h("label.switch", input, word, label ? h("span.muted", label) : null);
}

export function select(name, options, value) {
  return h("select", { name }, options.map(([v, l]) => h("option", { value: v, selected: String(v) === String(value) }, l)));
}

export function tabs(items, current, onPick) {
  const bar = h("div.tabs", { role: "tablist" });
  for (const [key, label] of items) {
    bar.append(h("button", {
      type: "button", role: "tab", "aria-selected": key === current ? "true" : "false",
      on: { click: () => onPick(key) },
    }, label));
  }
  return bar;
}

export function table(headers, rows, none = "Nothing here yet.") {
  if (!rows.length) return none instanceof Node ? none : empty(none);
  // On a phone a row becomes a small card; each cell then names its column (app.css).
  const names = headers.map((x) => (Array.isArray(x) ? x[0] : x));
  for (const r of rows) [...r.cells].forEach((c, i) => names[i] && c.setAttribute("data-label", names[i]));
  return h("div.table-wrap", h("table",
    h("thead", h("tr", headers.map((x) => (Array.isArray(x) ? h("th", { class: x[1], scope: "col" }, x[0]) : h("th", { scope: "col" }, x))))),
    h("tbody", rows)));
}

export function initial(name) {
  const m = /[\p{L}\p{N}]/u.exec((name || "").replace(/^(the|a|an)\s+/i, ""));
  return m ? m[0].toUpperCase() : "?";
}

/** A poster box: the first letter until the picture of a title (`kind` "poster" or "backdrop") has loaded, fetched once the box is near the viewport. A title without a picture keeps its letter. */
const seen = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver((list) => {
  for (const e of list) {
    if (!e.isIntersecting) continue;
    seen.unobserve(e.target);
    e.target.load();
  }
}, { rootMargin: "300px" });

// A picture that has scrolled far away is let go (a wall of 20,000 posters must not hold them all); it is fetched again when it comes back near.
const far = typeof IntersectionObserver === "undefined" ? null : new IntersectionObserver((list) => {
  for (const e of list) {
    if (e.isIntersecting) continue;
    far.unobserve(e.target);
    if (!e.target.isConnected) continue;
    e.target.querySelector("img")?.remove();
    e.target.classList.remove("has-img");
    seen.observe(e.target);
  }
}, { rootMargin: "2500px" });

export function art(titleId, name, cls = "", kind = "poster", fallback = null) {
  const box = h("div.art", { class: cls, "aria-hidden": "true" }, h("span", initial(name)));
  box.load = async () => {
    let src = await picture(`/library/titles/${titleId}/${kind}`);
    if (!src && fallback) {
      src = await picture(`/library/titles/${titleId}/${fallback}`);
      if (src) box.classList.add("is-fallback");
    }
    if (!src) return void box.classList.add("no-img");
    const img = h("img", { src, alt: "", decoding: "async" });
    await img.decode().catch(() => {});
    box.append(img);
    box.classList.add("has-img");
    far?.observe(box);
  };
  if (seen) seen.observe(box); else box.load();
  return box;
}

/** A poster with its name below, for walls and shelves. `t`: a title of GET /library/titles. */
export function posterCard(t, sub, extra) {
  return h("a.tile", { href: `/library/${t.id}`, "data-link": true, class: t.kind === "music" ? "square" : "" },
    art(t.id, t.name),
    h("span.name", t.name),
    sub ? h("span.sub", sub) : null, extra);
}

/** A 16:9 card. `picture`: the kind of picture (a title's `backdrop`, or `units/{id}/thumb`); falls back to the poster. */
export function wideCard({ id, name, label, sub, picture: kind = "backdrop", progress, tag = "a", href = `/library/${id}` }) {
  const box = id ? art(id, name, "", kind, kind === "backdrop" ? "poster" : "backdrop") : h("div.art", { "aria-hidden": "true" }, h("span", initial(name)));
  if (progress !== undefined) box.append(h("progress", { max: "1", value: String(progress), "aria-label": `${name} progress` }));
  return h(`${tag}.tile.wide`, tag === "a" ? { href, "data-link": true } : {}, box, h("span.name", label || name), sub ? h("span.sub", sub) : null);
}

/** A titled row of cards that scrolls sideways: wheel, touch, the two buttons, or the arrow keys between cards. */
export function shelf(title, cards, { href, more = "See all", wide = false } = {}) {
  const row = h("ul.shelf-row", { class: wide ? "wide" : "" }, cards.map((c) => h("li", c)));
  const by = (d) => row.scrollBy({ left: d * row.clientWidth * 0.85, behavior: calm.matches ? "auto" : "smooth" });
  const prev = h("button.round", { type: "button", "aria-label": `${title}: back`, on: { click: () => by(-1) } }, icon("left"));
  const next = h("button.round", { type: "button", "aria-label": `${title}: forward`, on: { click: () => by(1) } }, icon("right"));
  const sync = () => {
    prev.disabled = row.scrollLeft < 4;
    next.disabled = row.scrollLeft + row.clientWidth > row.scrollWidth - 4;
    nav.hidden = prev.disabled && next.disabled;
  };
  const nav = h("span.shelf-nav", prev, next);
  row.addEventListener("scroll", sync, { passive: true });
  new ResizeObserver(sync).observe(row);
  row.addEventListener("keydown", (ev) => {
    const d = { ArrowRight: 1, ArrowLeft: -1 }[ev.key];
    if (!d || ev.target.matches("input, select, textarea")) return;
    const all = [...row.querySelectorAll("a, button")];
    const to = all[all.indexOf(document.activeElement) + d];
    if (to) { ev.preventDefault(); to.focus(); }
  });
  return h("section.shelf", { "aria-label": title },
    h("div.shelf-head", h("h2.rail-title", title), href ? h("a.quiet", { href, "data-link": true }, more) : null, h("span.spacer"), nav),
    row);
}
const calm = matchMedia("(prefers-reduced-motion: reduce)");

/** The full-bleed picture at the top of a page, dark in both modes, with the words on it. `heading` is "h1" or "h2". */
export function hero({ id, name, heading = "h2", kicker, meta, plot, actions, foot, scene = false }) {
  return h("section.hero", { class: scene ? "scene" : "", "aria-label": name },
    id ? art(id, name, "backdrop", "backdrop", "poster") : null,
    h("div.hero-text",
      kicker ? h("p.kicker", kicker) : null,
      h(`${heading}.hero-title`, { class: name.length > 26 ? "long" : "" }, name),
      meta && meta.length ? h("p.hero-meta", meta.map((m, i) => [i && !(m instanceof Node) ? h("span.sep", { "aria-hidden": "true" }, "·") : null, h("span", m)])) : null,
      plot ? h("p.hero-plot", plot) : null,
      actions && actions.length ? h("div.hero-actions", actions) : null,
      foot));
}

/** "Nothing here" with one clear next step (a node: button or link). */
export function empty(text, action, title) {
  return h("div.empty", h("span.phase", { "aria-hidden": "true" }), title ? h("h2", title) : null, h("p", text), action || null);
}

/** A button that opens a small menu. `items`: nodes. Closes on Escape, on a click outside and on a choice (main.js). */
export function menu(label, items, { cls = "", button = "btn", name } = {}) {
  return h("details.menu", { class: cls }, h("summary", { class: button, "aria-label": name }, label), h("div.menu-list.glass-strong", items));
}

/** A row of filter chips, one pressed. `items`: [value, label]. */
export function chips(name, items, current, onPick) {
  const bar = h("div.chips", { role: "group", "aria-label": name });
  for (const [v, l] of items) {
    bar.append(h("button.chip", { type: "button", "aria-pressed": String(v === current), on: { click: (ev) => {
      for (const b of bar.children) b.setAttribute("aria-pressed", String(b === ev.currentTarget));
      onPick(v);
    } } }, l));
  }
  return bar;
}

// Validation messages stand under their field instead of in the browser's bubble. Every form gets this.
document.addEventListener("invalid", (ev) => {
  const i = ev.target;
  const box = i.closest(".field");
  if (!box) return;
  ev.preventDefault();
  let m = box.querySelector(".field-error");
  if (!m) box.append(m = h("small.field-error", { id: `e${++errs}`, role: "alert" }));
  m.textContent = i.validationMessage;
  i.setAttribute("aria-invalid", "true");
  i.setAttribute("aria-describedby", m.id);
  if (!i.form || i.form.querySelector(":invalid:not(fieldset)") === i) i.focus();
}, true);
document.addEventListener("input", (ev) => {
  const i = ev.target;
  if (!i.hasAttribute || !i.hasAttribute("aria-invalid")) return;
  i.removeAttribute("aria-invalid");
  i.closest(".field")?.querySelector(".field-error")?.remove();
});
let errs = 0;

/** `again` must repeat `first`: said at the field, before the form is sent. */
export function mustMatch(first, again) {
  const check = () => again.setCustomValidity(first.value === again.value ? "" : "The passwords do not match.");
  first.addEventListener("input", check);
  again.addEventListener("input", check);
}

export function lines(text) {
  return (text || "").split("\n").map((s) => s.trim()).filter(Boolean);
}
