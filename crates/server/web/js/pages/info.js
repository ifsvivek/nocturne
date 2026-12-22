// Server info: version, uptime, system, paths, ffmpeg and ffprobe, disks, users, modules.
import { h, clear, duration, bytes, dateTime } from "../ui.js";
import { get } from "../api.js";
import { moduleBadge } from "../modules.js";

export async function render(view) {
  view.title("Server info");
  const i = await get("/info");
  const tool = (t) => (t.available ? h("span", h("span.badge.accent", "Found"), " ", h("span.muted.small", t.version)) : h("span", h("span.badge.warn", "Not found"), " ", h("span.muted.small", "Install it for media information and embedded subtitles.")));
  const kv = (pairs) => h("dl.kv", pairs.map(([k, v]) => [h("dt", k), h("dd", v)]));
  clear(view.body,
    h("div.stats",
      h("div.stat", h("div.v", i.version), h("div.k", "NOCTURNE server")),
      h("div.stat", h("div.v", duration(i.uptime_secs)), h("div.k", `Up since ${dateTime(i.started)}`)),
      h("div.stat", h("div.v", String(i.users)), h("div.k", i.users_disabled ? `Users (${i.users_disabled} disabled)` : "Users"))),
    h("div.cards",
      h("section.card.stack", h("h3", "System"), kv([["System", `${i.os} ${i.arch}`], ["ffmpeg", tool(i.ffmpeg)], ["ffprobe", tool(i.ffprobe)]])),
      h("section.card.stack", h("h3", "Paths"), kv([
        ["Configuration", h("span.url", i.paths.config)], ["Data", h("span.url", i.paths.data)], ["Database", h("span.url", i.paths.database)],
        ["Gateway data", h("span.url", i.paths.gateway_data)], ["Socket folder", h("span.url", i.paths.runtime || "none")]]))),
    h("section.card.stack", h("h3", "Disks"),
      i.disk.length ? h("ul.list", i.disk.map((d) => h("li",
        h("div.main", h("div.url", d.path), h("progress", { max: String(d.total), value: String(d.total - d.free), "aria-label": `${d.path} used` })),
        h("span.muted.nowrap", `${bytes(d.free)} free of ${bytes(d.total)}`)))) : h("p.muted", "No disk information on this system.")),
    h("section.card.stack", h("h3", "Modules"),
      h("ul.list", i.modules.map((m) => h("li", h("div.main", h("strong", m.name), m.error ? h("div.danger-text.small", m.error) : null), moduleBadge(m))))));
}
