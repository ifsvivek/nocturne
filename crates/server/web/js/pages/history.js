import { h, clear, table, art, empty, chips, when, dateTime, qualityName, tabs, act, confirm } from "../ui.js";
import { get, getOr, del, onEvent } from "../api.js";

const EVENTS = {
  grabbed: ["Grabbed", "accent"],
  imported: ["Imported", "ok"],
  upgraded: ["Upgraded", "ok"],
  import_failed: ["Import failed", "danger"],
  download_failed: ["Download failed", "danger"],
  removed: ["Removed", ""],
};

/** One entry as a table row, for Home. */
export function historyRow(e, names) {
  const [label, cls] = EVENTS[e.event] || [e.event, ""];
  const name = names.get(e.title) || `#${e.title}`;
  return h("tr",
    h("td.nowrap", h("time", { datetime: new Date(e.at * 1000).toISOString(), title: dateTime(e.at) }, when(e.at))),
    h("td", h("a", { href: `/library/${e.title}`, "data-link": true }, name)),
    h("td", h("span.badge", { class: cls }, label)),
    h("td.hide-narrow", qualityName(e.quality)));
}

export async function render(view) {
  view.title("History");
  let tab = "history";
  let filter = "";
  const box = h("div");
  view.body.append(box);

  async function load() {
    const titles = await getOr("/library/titles?compact=true", []);
    const names = new Map(titles.map((t) => [t.id, t.name]));
    const bar = tabs([["history", "History"], ["blocklist", "Blocklist"]], tab, (k) => { tab = k; load(); });
    if (tab === "history") {
      const list = await get("/library/history?limit=500");
      const out = h("div");
      const draw = () => {
        const days = new Map();
        for (const e of list.filter((x) => !filter || x.event === filter)) {
          const d = new Date(e.at * 1000).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" });
          if (!days.has(d)) days.set(d, []);
          days.get(d).push(e);
        }
        clear(out, days.size ? [...days].map(([d, es]) => [h("h2.day-head", d), h("ul.media-list", es.map((e) => {
          const [label, cls] = EVENTS[e.event] || [e.event, ""];
          const name = names.get(e.title) || `#${e.title}`;
          return h("li.media", art(e.title, name),
            h("div.what", h("div.row", h("a.title", { href: `/library/${e.title}`, "data-link": true }, name), h("span.badge", { class: cls }, label)),
              h("div.release-title.faint", e.release),
              h("div.muted.small", [qualityName(e.quality), e.indexer].filter(Boolean).join(" · ")),
              e.message ? h("div.small", { class: /fail/.test(e.event) ? "danger-text" : "muted" }, e.message) : null),
            h("time.muted.small.do", { datetime: new Date(e.at * 1000).toISOString(), title: dateTime(e.at) }, when(e.at)));
        }))]) : empty(filter ? "Nothing like that has happened yet." : "Every grab, import and upgrade is written down here.", null, filter ? null : "No history yet"));
      };
      clear(box, bar, list.length ? h("div.toolbar", chips("Event", [["", "All events"], ...Object.entries(EVENTS).filter(([k]) => list.some((e) => e.event === k)).map(([k, v]) => [k, v[0]])], filter, (v) => { filter = v; draw(); })) : null, out);
      draw();
    } else {
      const list = await get("/library/blocklist");
      const rows = list.map((b) => {
        const rm = h("button.btn.small", { type: "button" }, "Remove");
        rm.addEventListener("click", async () => {
          if (!(await confirm("Remove from blocklist", `“${b.release}” can be grabbed again.`, "Remove", false))) return;
          await act(rm, () => del(`/library/blocklist/${b.id}`), "Removed from the blocklist");
          load();
        });
        return h("tr",
          h("td.nowrap", when(b.at)),
          h("td", h("a", { href: `/library/${b.title}`, "data-link": true }, names.get(b.title) || `#${b.title}`)),
          h("td.release-title", b.release),
          h("td.muted.hide-narrow", b.reason),
          h("td.actions", rm));
      });
      clear(box, bar, table(["When", "Title", "Release", ["Reason", "hide-narrow"], ""], rows, "The blocklist is empty."));
    }
  }
  await load();
  return onEvent("history", () => { if (tab === "history") load().catch(() => {}); });
}
