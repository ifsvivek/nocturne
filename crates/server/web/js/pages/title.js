import { h, clear, kindLabel, art, table, act, confirm, dialog, qualityName, bytes, when, dateTime, toast, hero, shelf, wideCard, menu, empty } from "../ui.js";
import { get, getOr, post, put, del, onEvent } from "../api.js";
import { facts, episodeCode } from "./dashboard.js";

const seasonName = (s) => (s === 0 ? "Specials" : s < 0 ? "Other" : `Season ${s}`);

/** Interactive search: every release with its decision, and a grab button. */
async function releasesDialog(title, units) {
  const body = h("div", h("p.muted", "Searching every enabled indexer…"));
  const show = dialog(`Releases · ${title.name}`, [body], [{ label: "Close", value: "cancel" }], { wide: true });
  let list;
  try {
    list = await post(`/library/titles/${title.id}/releases`, { units });
  } catch (e) {
    clear(body, h("div.error-box", { role: "alert" }, e.message));
    return show;
  }
  list.sort((a, b) => (a.rejections.length - b.rejections.length) || ((b.release.seeders ?? -1) - (a.release.seeders ?? -1)));
  const rows = list.map((c) => {
    const r = c.release;
    const ok = !c.rejections.length;
    const usenet = r.protocol === "usenet";
    const grab = h("button.btn.small", { type: "button", class: ok ? "primary" : "" }, "Grab");
    grab.addEventListener("click", async () => {
      if (!ok && !(await confirm("Grab anyway?", `Rejected: ${c.rejections.join("; ")}`, "Grab anyway", false))) return;
      const res = await act(grab, () => post(`/library/titles/${title.id}/grab`, r));
      if (res !== undefined) { grab.textContent = "Grabbed"; grab.disabled = true; toast(`Grabbed ${r.title}`); }
    });
    if (usenet) { grab.disabled = true; grab.title = "Usenet releases need a Usenet download client"; }
    return h("tr",
      h("td", h("div.release-title", r.title),
        ok ? null : h("div.danger-text", c.rejections.join(" · "))),
      h("td", h("span.badge", { class: ok ? "ok" : "danger" }, qualityName(r.parsed?.quality))),
      h("td.num.nowrap", bytes(r.size)),
      h("td.num.hide-narrow", r.seeders ?? "–"),
      h("td.muted.hide-narrow", r.indexer),
      h("td.muted.hide-narrow.nowrap", r.published ? when(r.published) : ""),
      h("td.actions", grab));
  });
  clear(body, h("p.muted", `${list.length} releases, ${list.filter((c) => !c.rejections.length).length} acceptable.`),
    table(["Release", "Quality", ["Size", "num"], ["Seeders", "num hide-narrow"], ["Indexer", "hide-narrow"], ["Age", "hide-narrow"], ""], rows, "No releases found."));
  return show;
}

export async function render(view, id) {
  let season = null;

  async function load() {
    const [detail, profiles, libraries] = await Promise.all([get(`/library/titles/${id}`), getOr("/library/profiles", []), getOr("/library/libraries", [])]);
    const t = detail.title;
    view.title(t.name);
    const profile = profiles.find((p) => p.id === t.profile);
    const library = libraries.find((l) => l.id === t.library);
    const have = detail.units.filter((u) => u.file).length;
    const wanted = detail.units.filter((u) => u.monitored && !u.file).length;
    const size = detail.units.reduce((n, u) => n + (u.file ? u.file.size : 0), 0);

    const btn = (label, fn, spec = "button") => {
      const b = h(spec, { type: "button" }, label);
      b.addEventListener("click", () => fn(b));
      return b;
    };
    // One main button: what this title needs next.
    const releases = (cls) => btn("Search releases", () => releasesDialog(t, []), `button.btn.big${cls}`);
    const missing = (cls) => btn(wanted === 1 && t.kind !== "series" ? "Find it" : `Find ${wanted} missing`, (b) => act(b, () => post(`/library/titles/${id}/search`, { units: [] }), "Search started"), `button.btn.big${cls}`);
    const actions = [
      wanted ? [missing(".primary"), releases(".glass")] : releases(".primary"),
      menu("More", [
        wanted ? null : btn("Search wanted", (b) => act(b, () => post(`/library/titles/${id}/search`, { units: [] }), "Search started")),
        btn("Refresh", (b) => act(b, async () => { await post(`/library/titles/${id}/refresh`); await load(); }, "Refreshed")),
        btn("Refresh artwork", (b) => act(b, () => post(`/library/refresh?library=${t.library}`), "Refreshing artwork in the background")),
        btn(t.monitored ? "Stop monitoring" : "Monitor", (b) => act(b, async () => { await put(`/library/titles/${id}/monitor`, { monitored: !t.monitored, units: [] }); await load(); })),
        btn("Remove", async (b) => {
          if (!(await confirm("Stop managing this title?", "Its downloads are removed. Imported files stay where they are.", "Remove"))) return;
          if (await act(b, () => del(`/library/titles/${id}`), "Removed") !== undefined) view.navigate("/library");
        }, "button.danger"),
      ], { button: "btn big glass" }),
    ];
    const chipsRow = h("div.row", h("span.badge", { class: have === detail.units.length && have ? "ok" : "" }, t.kind === "movie" ? (have ? "On disk" : "Not on disk") : `${have} of ${detail.units.length} on disk`), t.monitored ? h("span.badge.ok", "Monitored") : h("span.badge", "Not monitored"));
    view.hero(hero({ id, name: t.name, heading: "h1", kicker: kindLabel(t.kind), meta: [...facts(detail), chipsRow], plot: detail.about?.plot, actions }));

    /** One episode, film, album or book as a row: picture, name, state, search, monitor. */
    const row = (u) => {
      const mon = h("input", { type: "checkbox", role: "switch", checked: u.monitored, "aria-label": `Monitor ${u.name}` });
      mon.addEventListener("change", () => act(null, () => put(`/library/titles/${id}/monitor`, { monitored: mon.checked, units: [u.id] })));
      const f = u.file;
      const label = t.kind === "series" ? `${u.episode ?? ""}. ${u.name}` : u.name;
      const search = btn("Search", () => releasesDialog(t, [u.id]), "button.btn.small");
      search.setAttribute("aria-label", `Search releases of ${u.name}`);
      return h("li.media.episode",
        t.kind === "music" || t.kind === "book" ? h("span") : art(id, u.name, "", t.kind === "series" ? `units/${u.id}/thumb` : "backdrop", "backdrop"),
        h("div.what",
          h("div.title", label),
          h("div.muted.small", [t.kind === "series" ? episodeCode(u) : u.year, u.air_date, f ? bytes(f.size) : null].filter(Boolean).join(" · ")),
          f ? h("div.release-title.faint.clip.hide-narrow", { title: f.paths.join("\n") }, f.paths[0] || f.release) : null,
          h("div.row", f ? h("span.badge.ok", { title: f.found ? "Found in the library folder (never replaced or deleted)" : "Imported by NOCTURNE" }, `${f.found ? "On disk" : "Imported"}${f.quality && f.quality !== "unknown" ? ` · ${qualityName(f.quality)}` : ""}`) : h("span.badge", { class: u.monitored ? "warn" : "" }, u.monitored ? "Missing" : "Not wanted"))),
        // Only a missing episode needs them: one that is on disk has nothing to search for or to monitor.
        f ? null : h("div.do", search, h("label.switch", { title: "Monitor: search for it while it is missing" }, mon)));
    };

    let units;
    if (t.kind === "series" && detail.units.length) {
      const seasons = new Map();
      for (const u of detail.units) {
        const s = u.season ?? -1;
        if (!seasons.has(s)) seasons.set(s, []);
        seasons.get(s).push(u);
      }
      const order = [...seasons.keys()].sort((a, b) => b - a);
      if (!seasons.has(season)) season = order[0];
      const list = h("section", { "aria-live": "polite" });
      const draw = () => clear(list, h("div.shelf-head", h("h2.rail-title", seasonName(season)), h("span.muted.small", `${seasons.get(season).filter((u) => u.file).length} of ${seasons.get(season).length} on disk`)), h("p"),
        h("ul.media-list", seasons.get(season).sort((a, b) => (a.episode ?? 0) - (b.episode ?? 0)).map(row)));
      const cards = order.map((s) => {
        const us = seasons.get(s);
        const pic = us.find((u) => u.file) || us[0];
        const c = wideCard({ id, name: seasonName(s), tag: "button", picture: `units/${pic.id}/thumb`, sub: `${us.filter((u) => u.file).length} of ${us.length} on disk` });
        c.type = "button";
        c.addEventListener("click", () => { season = s; mark(); draw(); });
        return [s, c];
      });
      const mark = () => cards.forEach(([s, c]) => c.setAttribute("aria-pressed", String(s === season)));
      mark();
      draw();
      units = [order.length > 1 ? shelf("Seasons", cards.map(([, c]) => c), { wide: true }) : null, list];
    } else {
      const what = { movie: "File", music: "Albums", book: "Books", series: "Episodes" }[t.kind];
      const again = btn("Refresh", (b) => act(b, async () => { await post(`/library/titles/${id}/refresh`); await load(); }, "Refreshed"), "button.btn.primary");
      units = [h("h2.rail-title", what), h("p"), detail.units.length ? h("ul.media-list", detail.units.map(row)) : empty("Nothing is listed yet. Refresh asks the metadata provider again.", again)];
    }
    const ids = Object.entries(t.ids || {}).filter(([, v]) => v !== null && v !== undefined && v !== "");
    clear(view.body, units, h("section.card.server-line", h("h3", "About this title"), h("dl.kv",
      h("dt", "Quality profile"), h("dd", profile ? profile.name : `#${t.profile}`),
      h("dt", "Library"), h("dd", library ? [library.name, " ", h("span.url.muted", library.root)] : `#${t.library}`),
      h("dt", "Files"), h("dd", `${have} of ${detail.units.length}, ${bytes(size)}`),
      h("dt", "Added"), h("dd", dateTime(t.added)),
      ids.length ? [h("dt", "Ids"), h("dd.mono", ids.map(([k, v]) => `${k} ${v}`).join(" · "))] : null)));
  }
  await load();
  return onEvent("title", (tid) => { if (String(tid) === String(id)) load().catch(() => {}); });
}
