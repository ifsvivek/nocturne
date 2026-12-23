import { h, clear, art, empty, chips, KINDS, kindLabel, when, act, confirm, dialog, field, select } from "../ui.js";
import { getOr, post, del, onEvent, can } from "../api.js";
import { offBanner } from "../metabanner.js";

const STATUS = { pending: ["Pending", "warn"], approved: ["Approved", "ok"], downloading: ["Downloading", "accent"], available: ["Available", "ok"], declined: ["Declined", "danger"] };

async function newRequest() {
  const kind = select("kind", KINDS.map(([k, , one]) => [k, one]), "movie");
  const name = h("input", { type: "text", name: "name", required: true });
  const year = h("input", { type: "number", name: "year", min: "1800", max: "2100" });
  const imdb = h("input", { type: "text", name: "imdb", placeholder: "tt0133093" });
  const tmdb = h("input", { type: "number", name: "tmdb" });
  const tvdb = h("input", { type: "number", name: "tvdb" });
  const seasons = h("input", { type: "text", name: "seasons", placeholder: "1, 2 (empty = all)" });
  return dialog("New request", [h("div.form-grid",
    field("Kind", kind), field("Name", name), field("Year", year),
    field("IMDb id", imdb), field("TMDB id", tmdb), field("TVDB id", tvdb),
    field("Seasons", seasons, "Shows only"))],
  [{ label: "Cancel", value: "cancel" }, { label: "Request", value: "ok", primary: true }], {
    onSubmit: async () => {
      const num = (v) => (v === "" ? null : Number(v));
      await post("/requests", {
        kind: kind.value, name: name.value.trim(), year: num(year.value),
        ids: { imdb: imdb.value.trim() || null, tmdb: num(tmdb.value), tvdb: num(tvdb.value) },
        seasons: seasons.value.split(/[\s,]+/).filter(Boolean).map(Number).filter((n) => Number.isInteger(n)),
      });
    },
  });
}

export async function render(view) {
  view.title("Requests");
  const add = h("button.btn.primary", { type: "button" }, "New request");
  view.actions.append(add);
  add.addEventListener("click", async () => { if (await newRequest()) load(); });

  let show = "";
  const box = h("div");
  /** The page, then the note while finding media is switched off. */
  async function load() {
    await draw();
    const note = await offBanner();
    if (note) view.body.prepend(note);
  }
  async function draw() {
    const list = await getOr("/requests", null);
    if (list === null) {
      clear(view.body, empty("The requests module is switched off.", can("server.settings") ? h("a.btn.primary", { href: "/settings", "data-link": true }, "Open Settings") : null));
      add.disabled = true;
      return;
    }
    list.sort((a, b) => b.created - a.created);
    const rows = list.map((r) => {
      const [label, cls] = STATUS[r.status] || [r.status, ""];
      const approve = r.status === "pending" && can("requests.approve") ? h("button.btn.small.primary", { type: "button" }, "Approve") : null;
      if (approve) approve.addEventListener("click", () => act(approve, () => post(`/requests/${r.id}/approve`), "Approved").then(load));
      const cancel = h("button.btn.small", { type: "button" }, "Cancel");
      cancel.addEventListener("click", async () => {
        if (!(await confirm("Cancel request", `Cancel the request for “${r.name}”? A title it created stays monitored.`, "Cancel request"))) return;
        await act(cancel, () => del(`/requests/${r.id}`), "Request cancelled");
        load();
      });
      return h("li.media", r.title ? art(r.title, r.name) : h("div.art", { "aria-hidden": "true" }, h("span", r.name[0] || "?")),
        h("div.what",
          h("div.row", r.title ? h("a.title", { href: `/library/${r.title}`, "data-link": true }, r.name) : h("span.title", r.name), h("span.badge", { class: cls }, label)),
          h("div.muted.small", [kindLabel(r.kind), r.year, r.seasons && r.seasons.length ? `Seasons ${r.seasons.join(", ")}` : null].filter(Boolean).join(" · ")),
          h("div.muted.small", `Asked by ${r.requested_by}, ${when(r.created)}`)),
        h("div.do", approve, cancel));
    });
    const pick = () => { const part = rows.filter((_, i) => !show || list[i].status === show); clear(box, part.length ? h("ul.media-list", part) : empty("No request has this status.")); };
    if (!list.length) { clear(view.body, empty("Ask for a film, a show, an album or a book. It lands here, and in the library once it is approved.", h("button.btn.primary", { type: "button", on: { click: () => add.click() } }, "New request"), "No requests yet")); return; }
    clear(view.body, h("div.toolbar", chips("Status", [["", "All"], ...Object.entries(STATUS).filter(([k]) => list.some((r) => r.status === k)).map(([k, v]) => [k, v[0]])], show, (v) => { show = v; pick(); })), box);
    pick();
  }
  await load();
  return onEvent("request", () => load().catch(() => {}));
}
