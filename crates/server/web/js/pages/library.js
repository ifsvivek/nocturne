import { artBanner } from "../metabanner.js";
import { h, clear, KINDS, kindLabel, table, art, dialog, field, select, sw, dateOnly, act, toast, posterCard, chips, menu, empty } from "../ui.js";
import { get, post, onEvent } from "../api.js";
import { icon } from "../icons.js";

const VIEW_KEY = "nocturne.library.view";

const SIZE_KEY = "nocturne.library.size";
const SORT_KEY = "nocturne.library.sort";
const SORTS = { name: ["Name", (a, b) => a.name.localeCompare(b.name)], added: ["Newest first", (a, b) => b.added - a.added || b.id - a.id], year: ["Year", (a, b) => (b.year || 0) - (a.year || 0) || a.name.localeCompare(b.name)] };

/** What is missing of a title of GET /library/titles, or nothing when it is complete. */
const lack = (t) => (!t.monitored ? "not monitored" : !t.on_disk ? "missing" : t.on_disk < t.units ? `${t.on_disk} of ${t.units}` : null);

/** Pick the right title for an unmatched folder: search the provider, pick a hit, or give name and year by hand. Resolves to the title id or null. */
async function matchDialog(u, kind) {
  const q = h("input", { type: "search", name: "q", value: u.name, "aria-label": "Search for the title" });
  const go = h("button.btn", { type: "button" }, "Search");
  const year = h("input", { type: "number", name: "year", min: "1800", max: "2100", value: u.year || "" });
  const hits = h("div.stack");
  let picked = null;
  go.addEventListener("click", async () => {
    clear(hits, h("p.muted", "Searching…"));
    const list = await act(go, () => get(`/library/lookup?kind=${kind}&q=${encodeURIComponent(q.value.trim())}`));
    if (!list) { clear(hits); return; }
    clear(hits, list.length ? list.slice(0, 8).map((x) => {
      const b = h("button.btn.small", { type: "submit", value: "pick" }, "Pick");
      b.addEventListener("click", () => { picked = x; });
      return h("div.row", h("span", `${x.name}${x.year ? ` (${x.year})` : ""}`), h("span.spacer"), b);
    }) : h("p.muted", "No hits. Give the name and year by hand."));
  });
  return dialog(`Match ${u.path.split("/").pop()}`, [
    h("p.muted.mono.wrap-any", u.path),
    h("p.note", `${u.files.length} file(s). Not matched: ${u.reason}`),
    h("div.toolbar", q, go), hits,
    h("div.form-grid", field("Year", year, "Used when you match by name")),
  ], [{ label: "Cancel", value: "cancel" }, { label: "Match by name", value: "name", primary: true }], {
    wide: true,
    onSubmit: async (v) => {
      const hit = v === "pick" && picked ? picked
        : { kind, name: q.value.trim(), year: year.value === "" ? null : Number(year.value), overview: "", ids: {} };
      if (!hit.name) throw new Error("Give a name.");
      const r = await post(`/library/unmatched/${u.id}/match`, hit);
      return r.id;
    },
  });
}

/** The folders the scans could not match, each with a Match button. */
async function unmatchedDialog() {
  const [list, libs] = await Promise.all([get("/library/unmatched"), get("/library/libraries")]);
  const kindOf = (id) => libs.find((l) => l.id === id)?.kind || "movie";
  const libName = (id) => libs.find((l) => l.id === id)?.name || "";
  const body = h("div");
  const draw = (items) => clear(body, table(["Folder", ["Library", "hide-narrow"], "Why", ""], items.map((u) => {
    const b = h("button.btn.small", { type: "button" }, "Match");
    b.addEventListener("click", async () => {
      if (await matchDialog(u, kindOf(u.library))) {
        toast("Matched");
        draw(items.filter((x) => x.id !== u.id));
      }
    });
    return h("tr",
      h("td.mono.wrap-any", u.path),
      h("td.hide-narrow", libName(u.library)),
      h("td.muted", u.reason),
      h("td.actions", b));
  }), "Every folder is matched."));
  draw(list);
  await dialog("Unmatched folders", [body], [{ label: "Close", value: "cancel" }], { wide: true });
}

/** The add-title dialog; resolves to the new title id or null. */
export async function addTitleDialog(kind, preset = {}) {
  const [profiles, libraries] = await Promise.all([get("/library/profiles"), get("/library/libraries")]);
  const kindSel = select("kind", KINDS.map(([k, , one]) => [k, one]), preset.kind || kind || "movie");
  const name = h("input", { type: "text", name: "name", required: true, value: preset.name || "" });
  const year = h("input", { type: "number", name: "year", min: "1800", max: "2100", value: preset.year || "" });
  const ids = {
    imdb: h("input", { type: "text", name: "imdb", placeholder: "tt0133093", value: preset.ids?.imdb || "" }),
    tmdb: h("input", { type: "number", name: "tmdb", value: preset.ids?.tmdb || "" }),
    tvdb: h("input", { type: "number", name: "tvdb", value: preset.ids?.tvdb || "" }),
    tvmaze: h("input", { type: "number", name: "tvmaze", value: preset.ids?.tvmaze || "" }),
    musicbrainz: h("input", { type: "text", name: "musicbrainz", value: preset.ids?.musicbrainz || "" }),
    openlibrary: h("input", { type: "text", name: "openlibrary", placeholder: "OL23919A", value: preset.ids?.openlibrary || "" }),
  };
  const prof = h("select", { name: "profile", required: true });
  const lib = h("select", { name: "library", required: true });
  const monitor = select("monitor", [["all", "All"], ["future", "Future only"], ["none", "None"]], "all");
  const search = sw("search", true, "Search now");
  const idFields = h("div.form-grid.full");
  const fill = () => {
    const k = kindSel.value;
    const fam = (x) => (x === "series" ? "series" : x);
    clear(prof, profiles.filter((p) => fam(p.kind) === fam(k)).map((p) => h("option", { value: p.id }, p.name)));
    clear(lib, libraries.filter((l) => l.kind === k).map((l) => h("option", { value: l.id }, `${l.name} (${l.root})`)));
    const want = { movie: ["imdb", "tmdb"], series: ["tvdb", "tvmaze", "imdb"], music: ["musicbrainz"], book: ["openlibrary"] }[k];
    clear(idFields, want.map((w) => field(w === "musicbrainz" ? "MusicBrainz id" : w === "openlibrary" ? "Open Library id" : `${w.toUpperCase()} id`, ids[w])));
  };
  kindSel.addEventListener("change", fill);
  fill();
  const note = h("p.note", "Units (episodes, albums, books) come from TVmaze, MusicBrainz or Open Library; give the id you know so the right work is matched.");
  return dialog("Add title", [
    h("div.form-grid",
      field("Kind", kindSel), field("Name", name), field("Year", year),
      idFields,
      field("Quality profile", prof, profiles.length ? null : "Add a profile first"),
      field("Library folder", lib, libraries.length ? null : "Add a library folder under Storage first"),
      field("Monitor", monitor), h("div.field", h("span", "Search"), search)),
    note,
  ], [{ label: "Cancel", value: "cancel" }, { label: "Add", value: "add", primary: true }], {
    onSubmit: async () => {
      const num = (v) => (v === "" ? null : Number(v));
      const body = {
        kind: kindSel.value,
        name: name.value.trim(),
        year: num(year.value),
        ids: {
          imdb: ids.imdb.value.trim() || null, tmdb: num(ids.tmdb.value), tvdb: num(ids.tvdb.value),
          tvmaze: num(ids.tvmaze.value), musicbrainz: ids.musicbrainz.value.trim() || null,
          openlibrary: ids.openlibrary.value.trim() || null,
        },
        profile: Number(prof.value),
        library: Number(lib.value),
        monitor: monitor.value,
        search: search.querySelector("input").checked,
      };
      if (!prof.value || !lib.value) throw new Error("Choose a profile and a library folder.");
      const r = await post("/library/titles", body);
      return r.id;
    },
  });
}

export async function render(view) {
  view.title("Library");
  const params = new URLSearchParams(location.search);
  let kind = params.get("kind") || "";
  let show = params.get("show") || "";
  let mode = localStorage.getItem(VIEW_KEY) || "grid";
  let sort = SORTS[localStorage.getItem(SORT_KEY)] ? localStorage.getItem(SORT_KEY) : "name";
  let query = "";
  let titles = [];
  let libs = [];

  const add = h("button.btn.primary", { type: "button" }, "Add title");
  const scan = h("button", { type: "button", title: "Look for files already in the library folders" }, "Scan folders");
  const refreshArt = h("button", { type: "button", title: "Fetch posters and details again, including for titles that found nothing before" }, "Refresh artwork");
  const unmatchedBtn = h("button.btn", { type: "button", hidden: true });
  view.actions.append(unmatchedBtn, menu("More", [scan, refreshArt]), add);
  refreshArt.addEventListener("click", () => act(refreshArt, () => post("/library/refresh"), "Refreshing artwork in the background"));
  scan.addEventListener("click", () => act(scan, () => post("/library/jobs/library_scan/run"), "Scanning the library folders"));
  unmatchedBtn.addEventListener("click", async () => { await unmatchedDialog(); load(); });
  add.addEventListener("click", async () => {
    const id = await addTitleDialog(kind || "movie");
    if (id) view.navigate(`/library/${id}`);
  });

  const url = () => {
    const p = new URLSearchParams();
    if (kind) p.set("kind", kind);
    if (show) p.set("show", show);
    history.replaceState(null, "", p.size ? `/library?${p}` : "/library");
  };
  const search = h("input", { type: "search", placeholder: "Filter by name", "aria-label": "Filter titles" });
  search.addEventListener("input", () => { query = search.value.trim().toLowerCase(); draw(); });
  const state = select("show", [["", "Everything"], ["missing", "Missing something"], ["complete", "Complete"], ["unmonitored", "Not monitored"]], show);
  state.setAttribute("aria-label", "Show");
  state.addEventListener("change", () => { show = state.value; url(); draw(); });
  const order = select("sort", Object.entries(SORTS).map(([k, [l]]) => [k, l]), sort);
  order.setAttribute("aria-label", "Sort by");
  order.addEventListener("change", () => { sort = order.value; localStorage.setItem(SORT_KEY, sort); draw(); });
  const results = h("div");
  const size = h("input", { type: "range", min: "110", max: "300", step: "10", value: localStorage.getItem(SIZE_KEY) || "172", "aria-label": "Poster size" });
  const applySize = () => results.style.setProperty("--poster-w", `${Number(size.value) || 172}px`);
  size.addEventListener("input", () => { applySize(); localStorage.setItem(SIZE_KEY, size.value); });
  applySize();
  const sizeBox = h("label.size", icon("grid"), size);
  const modeBtn = h("button.round", { type: "button" });
  modeBtn.addEventListener("click", () => { mode = mode === "grid" ? "list" : "grid"; localStorage.setItem(VIEW_KEY, mode); draw(); });
  const count = h("span.muted.small", { role: "status" });
  const kinds = chips("Kind", [["", "All"], ...KINDS.map(([k, many]) => [k, many])], kind, (k) => { kind = k; url(); draw(); });
  const bar = h("div", h("div.toolbar", kinds, h("span.spacer"), sizeBox, modeBtn), h("div.toolbar", search, state, order, count));
  clear(view.body, bar, results);
  artBanner().then((b) => b && results.before(b, h("p"))).catch(() => {});

  function draw() {
    clear(modeBtn, icon(mode === "grid" ? "list" : "grid"));
    modeBtn.setAttribute("aria-label", mode === "grid" ? "Show as a list" : "Show as posters");
    modeBtn.title = modeBtn.getAttribute("aria-label");
    sizeBox.hidden = mode !== "grid";
    bar.hidden = !titles.length;
    if (!titles.length) {
      const go = libs.length ? h("button.btn.primary", { type: "button", on: { click: () => add.click() } }, "Add title") : h("a.btn.primary", { href: "/storage", "data-link": true }, "Add a library folder");
      clear(results, empty(libs.length ? "Nothing is monitored yet. Add a title, or approve a request." : "Show NOCTURNE where your films and shows are. It reads them in place and never changes them.", go, "Your library is empty"));
      return;
    }
    const list = titles.filter((t) => (!kind || t.kind === kind) && (!query || t.name.toLowerCase().includes(query))
      && (show === "missing" ? t.monitored && t.on_disk < Math.max(t.units, 1) : show === "complete" ? t.units && t.on_disk === t.units : show === "unmonitored" ? !t.monitored : true)).sort(SORTS[sort][1]);
    count.textContent = `${list.length} ${list.length === 1 ? "title" : "titles"}`;
    if (!list.length) {
      const reset = h("button.btn", { type: "button" }, "Clear the filters");
      reset.addEventListener("click", () => { search.value = query = ""; state.value = show = ""; url(); kinds.firstChild.click(); });
      clear(results, empty("No title matches.", reset));
    } else if (mode === "grid") {
      clear(results, h("div.wall", list.map((t) => posterCard(t, [kind ? null : kindLabel(t.kind), t.year, lack(t)].filter(Boolean).join(" · ")))));
    } else {
      clear(results, table(["Name", "Kind", ["Year", "num"], "On disk", ["Added", "hide-narrow"], "Monitored"], list.map((t) => h("tr",
        h("td", h("a.row.nowrap", { href: `/library/${t.id}`, "data-link": true }, art(t.id, t.name, "thumb"), t.name)),
        h("td", kindLabel(t.kind)),
        h("td.num", t.year || ""),
        h("td", t.units ? h("span.badge", { class: t.on_disk === t.units ? "ok" : "" }, `${t.on_disk} of ${t.units}`) : ""),
        h("td.muted.hide-narrow", dateOnly(t.added)),
        h("td", t.monitored ? h("span.badge.ok", "Yes") : h("span.badge", "No"))))));
    }
  }

  async function load() {
    const [list, unmatched, folders] = await Promise.all([get("/library/titles"), get("/library/unmatched").catch(() => []), get("/library/libraries").catch(() => [])]);
    titles = list;
    libs = folders;
    unmatchedBtn.hidden = !unmatched.length;
    unmatchedBtn.textContent = `${unmatched.length} unmatched`;
    draw();
  }
  await load();
  const offTitle = onEvent("title", () => load().catch(() => {}));
  const offScan = onEvent("module", (m) => {
    // The folder watcher found files come or go: the list is the new one without pressing Scan.
    if (m?.module === "library" && m.kind === "library.changed") load().catch(() => {});
    if (m?.module !== "library" || m.kind !== "scan" || m.data?.phase !== "done" || !m.data.summary) return;
    const s = m.data.summary;
    toast(`Scan: ${s.files} files, ${s.titles_added} new titles, ${s.unmatched} unmatched`);
    load().catch(() => {});
  });
  return () => { offTitle(); offScan(); };
}
