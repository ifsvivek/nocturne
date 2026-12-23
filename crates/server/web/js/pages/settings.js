import { h, clear, field, select, sw, act, table, when, confirm, toast, mustMatch } from "../ui.js";
import { get, put, del, post, getOr } from "../api.js";
import { moduleBadge } from "../modules.js";

const MODULES = {
  library: ["Library manager", "Monitors titles, searches indexers, grabs and imports."],
  downloads: ["Downloads", "The built-in torrent engine."],
  requests: ["Requests", "Lets people ask for titles; approved requests become monitored titles."],
  gateway: ["Gateway", "One Jellyfin-compatible address over every source."],
  tunnel: ["Remote access", "A Cloudflare tunnel to the gateway."],
  discovery: ["Discovery", "Finds Jellyfin and NOCTURNE servers on this network."],
  sources: ["Sources", "Other Jellyfin and NOCTURNE servers this server reads from."],
  storage: ["Storage", "Network mounts and remote agents."],
};

function accountSection() {
  const current = h("input", { type: "password", name: "current", autocomplete: "current-password", required: true });
  const next = h("input", { type: "password", name: "new", autocomplete: "new-password", required: true, minlength: 8 });
  const again = h("input", { type: "password", name: "again", autocomplete: "new-password", required: true, minlength: 8 });
  mustMatch(next, again);
  const save = h("button.btn", { type: "submit" }, "Change password");
  const form = h("form.form-grid", { on: { submit: (ev) => {
    ev.preventDefault();
    act(save, async () => {
      await put("/auth/password", { current: current.value, new: next.value });
      form.reset();
    }, "Password changed: every other session was signed out.");
  } } }, field("Current password", current), field("New password", next, "At least 8 characters"), field("Repeat", again), h("div.field.full", h("div.row", save)));

  const sessions = h("div");
  async function loadSessions() {
    const list = await get("/auth/sessions");
    clear(sessions, table(["Client", ["Signed in", "hide-narrow"], "Last used", ""], list.map((s) => {
      const rm = h("button.btn.small.danger", { type: "button", disabled: s.current }, s.current ? "This session" : "Sign out");
      rm.addEventListener("click", async () => {
        if (!(await confirm("Sign out session", `Sign out ${s.client || "this session"}?`, "Sign out"))) return;
        await act(rm, () => del(`/auth/sessions/${encodeURIComponent(s.id)}`), "Signed out");
        loadSessions();
      });
      return h("tr", h("td.wrap-any", s.client || "unknown"), h("td.muted.hide-narrow", when(s.created)), h("td.muted", when(s.last_used)), h("td.actions", rm));
    }), "No sessions."));
  }
  loadSessions().catch((e) => clear(sessions, h("p.danger-text", e.message)));
  return h("section.card.stack", h("h3", "Account"), form, h("h3", "Signed-in sessions"), sessions);
}

// The TMDB key: write-only (the server never returns it), tested against TMDB before it is saved.
async function metadataSection(view) {
  const st = await getOr("/library/metadata", null);
  if (!st) return null;
  const key = h("input", { type: "password", name: "tmdb_key", autocomplete: "off", spellcheck: "false", placeholder: st.tmdb_configured ? "A key is saved (type a new one to replace it)" : "Paste your TMDB API key" });
  const test = h("button.btn", { type: "button" }, "Test");
  const save = h("button.btn.primary", { type: "button" }, "Save");
  const remove = h("button.btn.danger", { type: "button", hidden: !st.tmdb_configured }, "Remove key");
  test.addEventListener("click", () => act(test, () => post("/library/metadata/test", key.value.trim() ? { tmdb_key: key.value.trim() } : {}), "TMDB accepted the key"));
  save.addEventListener("click", () => {
    if (!key.value.trim()) { toast("Paste a key first.", true); return; }
    act(save, async () => { await put("/library/metadata", { tmdb_key: key.value.trim() }); view.navigate("/settings", true); }, "Key saved: the libraries are being scanned for artwork");
  });
  remove.addEventListener("click", async () => {
    if (!(await confirm("Remove the TMDB key", "Movies without artwork of their own will show a placeholder again.", "Remove"))) return;
    await act(remove, () => put("/library/metadata", { tmdb_key: "" }), "Key removed");
    view.navigate("/settings", true);
  });
  return h("section.card.stack#metadata", h("h3", "Metadata"),
    h("p.muted", "Posters, backdrops and details for movies come from TMDB, which needs your own free key: create an account at themoviedb.org, then Settings > API. Shows work without a key (TVmaze). The key is kept in the system keyring and never shown again."),
    h("p", h("strong", "TMDB key: "), st.tmdb_configured ? "set" : "not set"),
    h("div.form-grid", h("div.full", field("API key or read access token", key))),
    h("div.row", test, save, remove),
    h("p.note", "This product uses the TMDB API but is not endorsed or certified by TMDB."));
}

// OpenSubtitles with the user's own key and login: write-only (the server never returns them), tested before use. Jellyfin apps search and download through it; the job can fetch missing subtitles.
async function subtitlesSection(view) {
  const st = await getOr("/library/subtitles", null);
  if (!st) return null;
  const key = h("input", { type: "password", name: "os_key", autocomplete: "off", spellcheck: "false", placeholder: st.configured ? "A key is saved (type a new one to replace it)" : "Paste your OpenSubtitles API key" });
  const user = h("input", { type: "text", name: "os_user", autocomplete: "off", spellcheck: "false", placeholder: st.login_configured ? "A login is saved" : "Username (needed to download)" });
  const pass = h("input", { type: "password", name: "os_pass", autocomplete: "new-password", placeholder: st.login_configured ? "Password" : "Password" });
  const auto = sw("auto_subtitles", st.auto, "Download missing subtitles automatically (one request a second, in the background)");
  const langs = h("input", { type: "text", name: "subtitle_languages", value: (st.languages || []).join(", "), placeholder: "en, fr" });
  const perDay = h("input", { type: "number", min: "0", name: "subtitles_per_day", value: st.per_day ?? 20 });
  const given = () => {
    const b = {};
    if (key.value.trim()) b.api_key = key.value.trim();
    if (user.value.trim()) { b.username = user.value.trim(); b.password = pass.value; }
    return b;
  };
  const test = h("button.btn", { type: "button" }, "Test");
  const save = h("button.btn.primary", { type: "button" }, "Save");
  const remove = h("button.btn.danger", { type: "button", hidden: !st.configured && !st.login_configured }, "Remove key and login");
  test.addEventListener("click", () => act(test, () => post("/library/subtitles/test", given()), "OpenSubtitles accepted them"));
  save.addEventListener("click", () => act(save, async () => {
    const b = given();
    if (Object.keys(b).length) await put("/library/subtitles", b);
    const cfg = await get("/config");
    cfg.library = { ...cfg.library, auto_subtitles: auto.querySelector("input").checked,
      subtitle_languages: langs.value.split(",").map((l) => l.trim()).filter(Boolean), subtitles_per_day: Math.max(0, Number(perDay.value) || 0) };
    await put("/config", cfg);
    view.navigate("/settings", true);
  }, "Saved"));
  remove.addEventListener("click", async () => {
    if (!(await confirm("Remove the OpenSubtitles key", "Subtitle search and automatic downloads stop. Subtitles already downloaded stay.", "Remove"))) return;
    await act(remove, () => put("/library/subtitles", { api_key: "", username: "" }), "Removed");
    view.navigate("/settings", true);
  });
  return h("section.card.stack#subtitles", h("h3", "Subtitles"),
    h("p.muted", "Jellyfin apps can search and download subtitles from OpenSubtitles, and the server can fetch missing ones. It needs your own free key at opensubtitles.com (account, then API consumers); downloads also need your username and password. They are kept in the system keyring and never shown again. Downloaded files stay in the server's data folder, never next to your media."),
    h("p", h("strong", "Key: "), st.configured ? "set" : "not set", " · ", h("strong", "Login: "), st.login_configured ? "set" : "not set", st.used_today ? ` · ${st.used_today} downloaded today` : ""),
    h("div.form-grid", h("div.full", field("API key", key, "Free key at opensubtitles.com")), field("Username", user), field("Password", pass)),
    h("ul.plain.stack", h("li", auto)),
    h("div.form-grid", field("Languages", langs, "Comma separated, for the automatic download"), field("At most per day", perDay, "OpenSubtitles limits downloads per day; 0 stops the job")),
    h("div.row", test, save, remove));
}

// One switch for finding and downloading media: the downloads module and the automatic search together. Requests keep their own "approve automatically" value, which counts again once it is back on.
function findSection(view, config) {
  const dl = config.downloads?.enabled === true;
  const searching = config.library?.auto_search !== false;
  const input = sw("find_media", dl && searching, null);
  input.querySelector("input").addEventListener("change", (ev) => {
    const on = ev.currentTarget.checked;
    act(null, async () => {
      const next = await get("/config");
      next.downloads = { ...next.downloads, enabled: on };
      next.library = { ...next.library, auto_search: on };
      await put("/config", next);
      view.navigate("/settings", true);
    }, on ? "Finding and downloading media is on" : "Finding and downloading media is off");
  });
  return h("section.card.stack#find", h("h3", "Find and download media"), input,
    h("p.muted", "The server stops searching indexers and downloading torrents; your files and library are never touched."),
    dl !== searching ? h("p.note", `Half on: the torrent engine is ${dl ? "on" : "off"} and the automatic search is ${searching ? "on" : "off"}. Use the switch to set both.`) : null);
}

export async function render(view) {
  view.title("Settings");
  const [config, status] = await Promise.all([get("/config"), get("/status")]);
  const mods = new Map(status.modules.map((m) => [m.name, m]));
  const save = h("button.btn.primary", { type: "submit", form: "settings-form" }, "Save changes");

  // Every section with `enabled` is a module, known or not.
  const names = [...new Set([...Object.keys(MODULES), ...Object.keys(config).filter((k) => config[k] && typeof config[k] === "object" && "enabled" in config[k])])]
    .filter((k) => k in config || mods.has(k));
  const switches = new Map();
  const moduleRows = names.map((name) => {
    const [label, desc] = MODULES[name] || [name, ""];
    const s = sw(`module-${name}`, !!config[name]?.enabled);
    switches.set(name, s.querySelector("input"));
    const m = mods.get(name);
    return h("li",
      h("div.main", h("div.row", h("strong", label), moduleBadge(m)), desc ? h("div.muted.small", desc) : null,
        m?.error ? h("div.danger-text", m.error) : null),
      s);
  });

  const http = config.http || {};
  const binding = select("binding", [["local", "This computer only"], ["lan", "Home network (HTTP)"], ["remote", "Internet (HTTPS, your certificate)"]], http.binding || "local");
  const port = h("input", { type: "number", min: "1", max: "65535", name: "port", value: http.port ?? 8100 });
  const cert = h("input", { type: "text", name: "cert_path", value: http.cert_path || "" });
  const key = h("input", { type: "text", name: "key_path", value: http.key_path || "" });
  const proxy = h("input", { type: "text", name: "trusted_proxy", value: http.trusted_proxy || "", placeholder: "127.0.0.1" });

  const dl = config.downloads || {};
  const dir = h("input", { type: "text", name: "dir", value: dl.dir || "", placeholder: "default: the server's data folder" });
  const ratio = h("input", { type: "number", min: "0", step: "0.1", name: "seed_ratio", value: dl.seed_ratio ?? 1 });
  const hours = h("input", { type: "number", min: "0", name: "seed_hours", value: dl.seed_hours ?? 168 });
  const after = select("after_download", [["seed", "Keep seeding (until the ratio or hours above)"], ["stop", "Stop seeding, keep it listed"], ["remove", "Stop seeding and remove it from the list"]], dl.after_download || "seed");
  const delCopy = sw("delete_files_after_import", !!dl.delete_files_after_import, "Also delete the downloaded file when the import copied it");
  const lim = dl.limits || {};
  const kib = (v) => (v ? Math.round(v / 1024) : 0);
  const down = h("input", { type: "number", min: "0", name: "down_kib", value: kib(lim.down_bps) });
  const up = h("input", { type: "number", min: "0", name: "up_kib", value: kib(lim.up_bps) });
  const listen = h("input", { type: "number", min: "1", max: "65535", name: "listen_port", value: dl.listen_port ?? "", placeholder: "6881–6889" });
  const iface = h("input", { type: "text", name: "bind_interface", value: dl.bind_interface || "", placeholder: "any", spellcheck: "false" });
  const maxDl = h("input", { type: "number", min: "0", name: "max_active_downloads", value: dl.max_active_downloads ?? 0 });
  const maxSeed = h("input", { type: "number", min: "0", name: "max_active_seeds", value: dl.max_active_seeds ?? 0 });
  const dht = sw("dht", dl.dht !== false, "DHT: find peers without a tracker");
  const lsd = sw("lsd", !!dl.lsd, "Local peer discovery: announce torrents on this network");
  const upnp = sw("upnp", !!dl.upnp, "UPnP: open the port on the router");
  const on = (s) => s.querySelector("input").checked;
  const lib = config.library || {};
  const thumbs = sw("generate_thumbnails", lib.generate_thumbnails !== false, "Generate thumbnails (uses CPU)");
  const thumbJobs = h("input", { type: "number", min: "1", max: "8", name: "thumbnail_jobs", value: lib.thumbnail_jobs ?? 1 });
  const thumbMb = h("input", { type: "number", min: "0", name: "thumbnail_budget_mb", value: lib.thumbnail_budget_mb ?? 2048 });
  const trick = sw("trickplay", !!lib.trickplay, "Generate trickplay (uses a lot of CPU and disk)");
  const trickMb = h("input", { type: "number", min: "0", name: "trickplay_budget_mb", value: lib.trickplay_budget_mb ?? 4096 });
  const auto = sw("auto_approve", config.requests?.auto_approve !== false, "Approve requests automatically");

  const form = h("form#settings-form.stack", { on: { submit: (ev) => {
    ev.preventDefault();
    const next = structuredClone(config);
    for (const [name, input] of switches) next[name] = { ...(next[name] || {}), enabled: input.checked };
    next.http = { ...http, binding: binding.value, port: Number(port.value) || 8100, cert_path: cert.value.trim() || null, key_path: key.value.trim() || null, trusted_proxy: proxy.value.trim() || null };
    const bps = (i) => (Number(i.value) > 0 ? Math.round(Number(i.value) * 1024) : null);
    next.downloads = {
      ...next.downloads, dir: dir.value.trim() || null, seed_ratio: Number(ratio.value), seed_hours: Number(hours.value),
      after_download: after.value, delete_files_after_import: on(delCopy),
      limits: { down_bps: bps(down), up_bps: bps(up) },
      listen_port: Number(listen.value) || null, bind_interface: iface.value.trim() || null,
      dht: on(dht), lsd: on(lsd), upnp: on(upnp),
      max_active_downloads: Number(maxDl.value) || 0, max_active_seeds: Number(maxSeed.value) || 0,
    };
    next.library = { ...next.library, generate_thumbnails: on(thumbs), thumbnail_jobs: Math.max(1, Number(thumbJobs.value) || 1), thumbnail_budget_mb: Math.max(0, Number(thumbMb.value) || 0), trickplay: on(trick), trickplay_budget_mb: Math.max(0, Number(trickMb.value) || 0) };
    next.requests = { ...next.requests, auto_approve: auto.querySelector("input").checked };
    act(save, async () => {
      await put("/config", next);
      view.navigate("/settings", true);
    }, "Settings saved");
  } } },
  h("section.card", h("h3", "Modules"), h("ul.list", moduleRows)),
  h("section.card.stack", h("h3", "Web and API address"),
    h("div.form-grid", field("Reachable from", binding), field("Port", port), field("Certificate (PEM)", cert, "Needed for Internet"), field("Private key (PEM)", key), field("Trusted proxy", proxy, "X-Forwarded-For is believed only from this address")),
    h("p.note", "Address changes take effect when the server restarts.")),
  h("section.card.stack", h("h3", "Downloads"),
    h("div.form-grid", h("div.full", field("Download folder", dir)), field("Seed until ratio", ratio, "0 = no ratio limit"), field("or hours", hours, "0 = no time limit"),
      h("div.full", field("When a download is finished and imported", after, "Stop and remove wait for the import, so it never loses its file. A torrent whose import is blocked is kept, and removed from the list only after a successful import. Removing never deletes the downloaded files.")),
      h("div.full", delCopy),
      field("Download limit (KiB/s)", down, "0 = unlimited"), field("Upload limit (KiB/s)", up, "0 = unlimited"),
      field("Active downloads", maxDl, "0 = no limit; the rest wait"), field("Active seeds", maxSeed, "0 = no limit")),
    h("h3", "Network"),
    h("div.form-grid", field("Incoming port", listen, "Empty = the first free one of 6881–6889"),
      field("Network interface", iface, "A VPN's interface (wg0, tun0): torrents use only it and pause while it is down")),
    h("ul.plain.stack", h("li", dht), h("li", lsd), h("li", upnp)),
    h("p.note", "Port, interface and these switches restart the torrent engine when saved; limits apply at once.")),
  h("section.card.stack", h("h3", "Library pictures"),
    h("ul.plain.stack", h("li", thumbs)),
    h("div.form-grid", field("At once", thumbJobs, "ffmpeg runs one file at a time by default, at the lowest priority"), field("Disk budget (MB)", thumbMb, "0 = no limit")),
    h("p.note", "Videos with no picture of their own get a frame cut from them: episode thumbnails and, for movies and shows, a backdrop. Nothing is written next to your media. Chapters get a small picture each. Run it now under Scheduled tasks."),
    h("ul.plain.stack", h("li", trick)),
    h("div.form-grid", field("Trickplay disk budget (MB)", trickMb, "0 = no limit")),
    h("p.note", "Trickplay cuts a small frame every 10 seconds from every video, so players show a preview while you drag the seek bar. It reads each whole file, one at a time at the lowest priority, which takes hours on a big library, and the sheets take roughly 1 to 3 MB per film hour. Off by default; sheets stay in the server's data folder, never next to your media.")),
  h("section.card.stack", h("h3", "Requests"), auto),
  view.savebar(save));

  clear(view.body, findSection(view, config), form, await metadataSection(view), await subtitlesSection(view), accountSection(),
    h("p"), h("p.faint.small", `NOCTURNE server ${status.version}`));
}
