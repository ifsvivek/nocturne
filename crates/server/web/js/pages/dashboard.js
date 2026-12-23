// Home: a picture of what you were watching or what came in last, shelves (continue, recently added, missing, downloading, requests), then how the server is doing.
import { h, clear, duration, rate, when, table, act, bytes, hero, shelf, posterCard, wideCard, art, kindLabel } from "../ui.js";
import { get, getOr, post, onEvent, session, can, picture } from "../api.js";
import { icon } from "../icons.js";
import { historyRow } from "./history.js";
import { artBanner } from "../metabanner.js";

export const JOBS = { rss_sync: "RSS sync", missing_search: "Search missing", upgrade_search: "Search upgrades", refresh_metadata: "Refresh metadata", library_scan: "Scan library folders", generate_thumbnails: "Generate thumbnails", generate_trickplay: "Generate trickplay", download_missing_subtitles: "Download missing subtitles" };
const MODULES = { library: "Library manager", downloads: "Downloads", requests: "Requests", gateway: "Gateway", tunnel: "Remote access", discovery: "Discovery", sources: "Sources", storage: "Storage" };
const SKIP_KEY = "nocturne.setup.hidden";
const pad = (n) => String(n).padStart(2, "0");
const day = (offset) => { const d = new Date(Date.now() + offset * 864e5); return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`; };
export const episodeCode = (u) => (u.season === null || u.season === undefined ? "" : `S${pad(u.season)}E${pad(u.episode ?? 0)}`);
export const runtime = (min) => (min ? (min >= 60 ? `${Math.floor(min / 60)}h ${min % 60}m` : `${min}m`) : null);

/** The words under a title: year, genres, runtime, rating. `d`: GET /library/titles/{id}. */
export function facts(d) {
  const a = d.about || {};
  return [d.title.year, (a.genres || []).slice(0, 3).join(", "), runtime(a.runtime_min), a.rating ? `${a.rating.toFixed(1)} of 10` : null].filter(Boolean);
}

/** Titles this person started through the gateway, newest first, with the episode. */
async function watching(titles) {
  const mine = await getOr(`/activity?kind=playback_start&limit=60&actor=${encodeURIComponent(session.me.name)}`, []);
  // ponytail: the log holds "started Name" or "started Show: Episode", so this matches by name; two titles of one name share the newest entry. Give the log a title id when that matters.
  const byName = new Map(titles.map((t) => [t.name, t]));
  const out = new Map();
  for (const a of mine) {
    const what = a.text.replace(/^started /, "");
    let t = byName.get(what);
    let episode = "";
    for (let i = what.indexOf(": "); !t && i > 0; i = what.indexOf(": ", i + 1)) { t = byName.get(what.slice(0, i)); episode = what.slice(i + 2); }
    if (t && !out.has(t.id)) out.set(t.id, { t, episode, at: a.at });
  }
  return [...out.values()];
}

/** The first steps, until they are done or hidden. */
async function firstSteps(libs) {
  if (!can("library.manage")) return null;
  const [indexers, meta] = await Promise.all([can("indexers.manage") ? getOr("/library/indexers", null) : null, getOr("/library/metadata", null)]);
  if (libs.length && (!indexers || indexers.length || localStorage.getItem(SKIP_KEY))) return null;
  const step = (done, title, text, href, label, main) => h("li", { class: done ? "done" : "" },
    h("span.tick", done ? icon("check") : h("span", { "aria-hidden": "true" }, String(++n))),
    h("div.grow", h("strong", title), done ? h("span.sr-only", " (done)") : null, h("div.muted.small", text)),
    done ? null : h("a.btn.small", { href, "data-link": true, class: main ? "primary" : "" }, label));
  let n = 0;
  const hide = libs.length ? h("button.btn.small", { type: "button" }, "Hide") : null;
  const card = h("section.card", { "aria-label": "First steps" }, h("div.row", h("h2", "Set up your server"), h("span.spacer"), hide),
    h("ol.steps",
      step(libs.length > 0, "Add a library folder", "The films and shows you already have. NOCTURNE reads them where they are.", "/storage", "Add folder", true),
      step(!!meta?.tmdb_configured, "Get posters for films", "A free TMDB key brings artwork and plots. Shows work without one.", "/settings", "Add key"),
      indexers ? step(indexers.length > 0, "Connect an indexer", "Only if you want missing titles found. You bring your own; none are built in.", "/indexers", "Connect") : null,
      can("users.manage") ? step(false, "Invite someone", "Everyone gets their own name, roles and history.", "/users", "Invite") : null));
  if (hide) hide.addEventListener("click", () => { localStorage.setItem(SKIP_KEY, "1"); card.remove(); });
  return card;
}

export async function render(view) {
  view.title("Home");
  // Never the whole list: the newest titles and the ones that lack something are what the shelves show, and the names (id, kind, name, year) are what the activity lines look up.
  const fetchTitles = async () => {
    const [newest, lacking, all] = await Promise.all([getOr("/library/titles?sort=added&limit=120", []), getOr("/library/titles?show=missing&sort=added&limit=60", []), getOr("/library/titles?compact=true", [])]);
    return { titles: [...new Map([...newest, ...lacking].map((t) => [t.id, t])).values()], all };
  };
  const [first, libs] = await Promise.all([fetchTitles(), getOr("/library/libraries", [])]);
  const titles = first.titles;
  let every = first.all;
  const steps = h("div");
  const shelves = h("div");
  const server = h("div");
  const recent = () => titles.filter((t) => t.on_disk).sort((a, b) => b.added - a.added || b.id - a.id);
  let seen = await watching(every).catch(() => []);

  // The picture: up to five titles that have one; the first is what you watched last, else the newest.
  const [now] = seen;
  const pool = [...(now ? [{ t: now.t, kicker: now.episode ? `Continue with ${now.episode}` : "Continue" }] : []),
    ...recent().filter((t) => t.id !== now?.t.id).slice(0, 12).map((t) => ({ t, kicker: "Recently added" }))];
  const stage = [];
  for (const x of pool) {
    if (stage.length === 5) break;
    if (await picture(`/library/titles/${x.t.id}/backdrop`)) stage.push(x);
  }
  if (!stage.length && pool.length) stage.push(pool[0]);

  async function show(i, focus) {
    const { t, kicker } = stage[i];
    const d = await get(`/library/titles/${t.id}`).catch(() => ({ title: t, units: [] }));
    const missing = d.title.monitored === false ? 0 : d.units.filter((u) => u.monitored && !u.file && !u.owned_elsewhere).length;
    const find = missing ? h("button.btn.big.glass", { type: "button" }, `Find ${missing} missing`) : null;
    if (find) find.addEventListener("click", () => act(find, () => post(`/library/titles/${t.id}/search`, { units: [] }), "Search started"));
    const dots = stage.length > 1 ? h("div.hero-foot", { role: "group", "aria-label": "Featured titles" }, stage.map((x, n) => h("button.pager", { type: "button", "aria-pressed": String(n === i), "aria-label": x.t.name, on: { click: () => n !== i && show(n, true) } }))) : null;
    view.hero(hero({
      id: t.id, name: t.name, kicker, meta: facts(d), plot: d.about?.plot,
      actions: [h("a.btn.big.primary", { href: `/library/${t.id}`, "data-link": true }, t.kind === "series" ? "See episodes" : "See details"), find], foot: dots,
    }));
    if (focus) document.querySelector('.pager[aria-pressed="true"]')?.focus();
  }
  if (stage.length) await show(0);
  else {
    view.hero(hero({
      name: libs.length ? "Nothing here yet" : "Your own night shift", scene: true,
      kicker: libs.length ? null : `Good to have you, ${session.me.name}`,
      plot: libs.length ? "Your folders are connected. Titles appear here as soon as a scan finds them, or when you add one." : "NOCTURNE finds, sorts and serves while you sleep. Show it where your films are, and this page fills itself.",
      actions: can("library.manage") ? [h("a.btn.big.primary", { href: libs.length ? "/library" : "/storage", "data-link": true }, libs.length ? "Open Library" : "Add a library folder")] : [],
    }));
  }
  clear(view.body, steps, shelves, server);
  firstSteps(libs).then((c) => c && clear(steps, c, h("p"))).catch(() => {});

  async function load(again) {
    const [banner, status, queue, hist, asks, due] = await Promise.all([
      artBanner(), get("/status"), getOr("/library/queue", []), getOr("/library/history?limit=6", []), getOr("/requests", []),
      getOr(`/library/calendar?from=${day(-365)}&to=${day(0)}`, []),
    ]);
    if (again) {
      const fresh = await fetchTitles();
      titles.splice(0, Infinity, ...fresh.titles);
      every = fresh.all;
      seen = await watching(every).catch(() => seen);
    }
    const names = new Map(every.map((t) => [t.id, t.name]));
    const missing = due.filter((e) => e.unit.monitored && !e.unit.file && !e.unit.owned_elsewhere).reverse().slice(0, 24);
    const loading = queue.filter((q) => q.grab.state === "downloading").slice(0, 24);
    const waiting = asks.filter((r) => r.status === "pending");
    const added = recent().slice(0, 24);
    // Then the monitored titles that lack something without a date of the last year (films, older episodes).
    const wanted = titles.filter((t) => t.monitored && t.on_disk + (t.owned || 0) < Math.max(t.units, 1) && !missing.some((e) => e.title === t.id)).slice(0, 24 - missing.length);

    clear(shelves,
      seen.length ? shelf("Continue", seen.slice(0, 12).map(({ t, episode, at }) => wideCard({ id: t.id, name: t.name, sub: [episode, when(at)].filter(Boolean).join(" · ") })), { wide: true }) : null,
      loading.length ? shelf("Downloading now", loading.map((q) => {
        const s = q.status;
        const pct = s && s.size ? s.done / s.size : 0;
        return wideCard({ id: q.grab.title, name: q.title_name, href: "/queue", progress: pct, sub: s ? `${Math.floor(pct * 100)} % · ${rate(s.down_rate)}${s.eta_secs ? ` · ${duration(s.eta_secs)} left` : ""}` : "Waiting for the torrent" });
      }), { wide: true, href: "/queue", more: "Queue" }) : null,
      added.length ? shelf("Recently added", added.map((t) => posterCard(t, [t.year, t.kind === "movie" ? null : kindLabel(t.kind)].filter(Boolean).join(" · "))), { href: "/library" }) : null,
      waiting.length ? shelf("Requests waiting", waiting.map((r) => {
        const ok = can("requests.approve") ? h("button.btn.small", { type: "button" }, "Approve") : null;
        if (ok) ok.addEventListener("click", () => act(ok, () => post(`/requests/${r.id}/approve`), `${r.name} approved`).then(soon));
        return h("div.tile.wide", h("div.art", { "aria-hidden": "true" }, r.title ? art(r.title, r.name, "", "backdrop", "poster") : h("span", r.name[0])),
          h("span.name", r.name, r.year ? h("span.muted", ` ${r.year}`) : null), h("div.row.nowrap", h("span.sub.grow", `${r.requested_by} · ${when(r.created)}`), ok));
      }), { wide: true, href: "/requests", more: "Requests" }) : null,
      missing.length || wanted.length ? shelf("Missing", [
        ...missing.map((e) => wideCard({ id: e.title, name: e.title_name, sub: [episodeCode(e.unit), e.unit.name, e.unit.air_date].filter(Boolean).join(" · ") })),
        ...wanted.map((t) => wideCard({ id: t.id, name: t.name, sub: t.on_disk ? `${t.on_disk} / ${t.units} on disk` : [kindLabel(t.kind), t.year].filter(Boolean).join(" · ") })),
      ], { wide: true, href: "/library?show=missing" }) : null);

    const stat = (v, k) => h("div.stat", h("div.v", v), h("div.k", k));
    const modules = status.modules.map((m) => {
      const state = !m.enabled ? ["", "Off"] : m.error ? ["bad", "Error"] : m.running ? ["on", "Running"] : ["warn", "Starting"];
      return h("li.row", h("span.dot", { class: state[0], "aria-hidden": "true" }), h("span", MODULES[m.name] || m.name), h("span.spacer"), h("span", { class: m.error ? "danger-text" : "muted" }, m.error || state[1]));
    });
    const jobs = status.jobs.map((j) => {
      const run = h("button.btn.small", { type: "button", disabled: j.running }, j.running ? "Running" : "Run now");
      run.addEventListener("click", () => act(run, () => post(`/library/jobs/${j.job}/run`), `${JOBS[j.job] || j.job} started`));
      return h("li", h("div.main", h("div", JOBS[j.job] || j.job), h("div.muted.small", j.running ? (j.progress ? `${j.progress[0]} of ${j.progress[1]}` : "Running now") : `Last ${when(j.last_run)}, next ${when(j.next_run)}`)), run);
    });
    clear(server, h("section.server-line", { "aria-label": "Server" },
      h("div.shelf-head", h("h2.rail-title", "Server"), can("server.settings") ? h("a.quiet", { href: "/info", "data-link": true }, "Server info") : null), h("p"),
      banner,
      h("div.stats", stat(status.titles, "Titles"), stat(status.missing, "Missing"), stat(status.downloading, "Downloading"), stat(rate(status.down_rate), "Down"), stat(rate(status.up_rate), "Up"), stat(duration(status.uptime_secs), `Uptime, version ${status.version}`)),
      h("div.cards",
        h("div.card", h("h3", "Health"), modules.length ? h("ul.plain", modules) : h("p.muted", "No modules in this server build.")),
        status.jobs.length ? h("div.card", h("h3", "Scheduled jobs"), h("ul.list", jobs)) : null,
        Array.isArray(status.disk) && status.disk.length ? h("div.card", h("h3", "Disk space"), h("ul.plain", status.disk.map((d) => h("li",
          h("div.url", d.path), h("p.muted.small", `${bytes(d.free)} free of ${bytes(d.total)}`),
          h("progress", { max: String(d.total || 1), value: String((d.total || 0) - (d.free || 0)), "aria-label": `${d.path} used` }))))) : null),
      hist.length ? h("div.card", h("div.row", h("h3", "Recent activity"), h("span.spacer"), h("a.quiet", { href: "/history", "data-link": true }, "All history")),
        table(["When", "Title", "Event", ["Quality", "hide-narrow"]], hist.map((e) => historyRow(e, names)))) : null));
  }

  // Events only schedule a reload; queue progress arrives every 2 s, so reloads are at most every 5 s. The picture stays, and so does the focus.
  let pending = null;
  let last = Date.now();
  function soon() {
    if (pending) return;
    pending = setTimeout(() => {
      pending = null;
      last = Date.now();
      if (view.body.contains(document.activeElement)) { soon(); return; }
      load(true).catch(() => {});
    }, Math.max(500, 5000 - (Date.now() - last)));
  }
  await load();
  const offs = ["job", "health", "history", "queue", "request", "title"].map((e) => onEvent(e, soon));
  return () => { clearTimeout(pending); offs.forEach((f) => f()); };
}
