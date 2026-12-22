import { h, clear, table, empty, KINDS, kindLabel, act, confirm, dialog, field, select, sw, toast } from "../ui.js";
import { get, post, put, del } from "../api.js";

async function editDialog(def) {
  const isNew = !def;
  def = def || { name: "", protocol: "torrent", url: "", categories: [], kinds: ["movie", "series"], enabled: true, priority: 25 };
  const name = h("input", { type: "text", name: "name", required: true, value: def.name });
  const protocol = select("protocol", [["torrent", "Torznab (torrent)"], ["usenet", "Newznab (Usenet)"]], def.protocol);
  const url = h("input", { type: "url", name: "url", required: true, value: def.url, placeholder: "http://127.0.0.1:9696/1/" });
  const key = h("input", { type: "password", name: "api_key", autocomplete: "off", required: isNew, placeholder: isNew ? "" : "Stored; leave empty to keep it" });
  const cats = h("input", { type: "text", name: "categories", value: (def.categories || []).join(", "), placeholder: "2000, 5000 (empty = standard for each kind)" });
  const prio = h("input", { type: "number", name: "priority", min: "1", max: "50", value: def.priority ?? 25 });
  const enabled = sw("enabled", def.enabled);
  const kinds = KINDS.map(([k, many]) => h("label", h("input", { type: "checkbox", name: "kind", value: k, checked: def.kinds.includes(k) }), many));
  return dialog(isNew ? "Add indexer" : `Edit ${def.name}`, [
    h("p.muted", "A Torznab or Newznab feed you run or subscribe to, for example from Prowlarr or Jackett. NOCTURNE ships no site definitions."),
    h("div.form-grid",
      field("Name", name), field("Protocol", protocol),
      h("div.full", field("Feed URL", url)),
      field("API key", key, "Kept in the system keyring, never shown again"),
      field("Categories", cats), field("Priority", prio, "Lower wins among equal releases"),
      h("div.field", h("span", "Enabled"), enabled),
      h("div.field.full", h("span", "Search for"), h("div.checks", kinds))),
  ], [{ label: "Cancel", value: "cancel" }, { label: "Save", value: "save", primary: true }], {
    onSubmit: async () => {
      const body = {
        def: {
          ...def,
          name: name.value.trim(),
          protocol: protocol.value,
          url: url.value.trim(),
          categories: cats.value.split(/[\s,]+/).filter(Boolean).map(Number).filter(Number.isInteger),
          kinds: kinds.map((l) => l.querySelector("input")).filter((i) => i.checked).map((i) => i.value),
          enabled: enabled.querySelector("input").checked,
          priority: Number(prio.value) || 25,
        },
        api_key: key.value === "" ? (isNew ? "" : null) : key.value,
      };
      if (isNew) await post("/library/indexers", body);
      else await put(`/library/indexers/${def.id}`, body);
    },
  });
}

function capsView(c) {
  const modes = [["search", "Search"], ["movie", "Movies"], ["tv", "TV"], ["music", "Music"], ["book", "Books"]];
  return [
    h("dl.kv", modes.map(([k, l]) => [h("dt", l), h("dd", c[k] ? c[k].join(", ") : h("span.faint", "not offered"))]),
      h("dt", "Page limit"), h("dd", c.limit_max ?? "–")),
    h("h3", "Categories"),
    h("p.muted.mono", (c.categories || []).map((x) => `${x.id} ${x.name}`).join(" · ") || "none"),
  ];
}

// Prowlarr: find it, connect with its API key, tick the indexers to take over. Nothing is imported without a click.
async function prowlarrCard(onImported) {
  const card = h("section.card.stack", h("h3", "Prowlarr"), h("p.muted", "Looking for Prowlarr…"));
  const draw = async () => {
    const st = await get("/library/prowlarr").catch(() => ({ connected: false }));
    if (st.connected) return drawConnected(st);
    const found = st.url ? [] : (await get("/library/prowlarr/detect").catch(() => ({ found: [] }))).found;
    const url = h("input", { type: "url", name: "prowlarr-url", value: st.url || (found[0] && found[0].url) || "", placeholder: "http://127.0.0.1:9696" });
    const key = h("input", { type: "password", name: "prowlarr-key", autocomplete: "off", placeholder: "API key" });
    const go = h("button.btn.primary", { type: "button" }, "Connect");
    const connect = async (allow_public) => {
      try {
        await post("/library/prowlarr", { url: url.value.trim(), api_key: key.value, allow_public });
        draw();
      } catch (e) {
        if (!allow_public && /public address/.test(e.message) && (await confirm("Public address", `${url.value.trim()} is not on your network. Send Prowlarr's API key there?`, "Connect", false))) return connect(true);
        throw e;
      }
    };
    go.addEventListener("click", () => act(go, () => connect(false)));
    clear(card, h("h3", "Prowlarr"),
      found.length ? h("p", `Found Prowlarr${found[0].version ? " " + found[0].version : ""} at `, h("strong", found[0].url), ".") : null,
      st.error ? h("p.note", `Prowlarr at ${st.url}: ${st.error}`) : null,
      found.length || st.url ? null : h("p.muted", "Prowlarr was not found on this machine. Enter its address (a container name such as http://prowlarr:9696 works on a shared network)."),
      h("div.form-grid", field("Address", url), field("API key", key, "Prowlarr > Settings > General > API key; kept in the system keyring")),
      h("div", go));
  };
  const drawConnected = async (st) => {
    let list = [];
    try { list = await get("/library/prowlarr/indexers"); } catch (e) { toast(e.message, true); }
    const boxes = list.filter((e) => e.present).map((e) => {
      const usable = e.kinds.length > 0;
      const cb = h("input", { type: "checkbox", value: e.id, disabled: e.imported || !usable });
      const meta = e.imported ? "Imported" : usable ? e.kinds.map(kindLabel).join(", ") : "No movie, TV, music or book category";
      return h("li", h("label.main", cb, " ", e.name, " ", h("span.badge", e.protocol === "usenet" ? "Newznab" : "Torznab")), h("span.faint", meta));
    });
    const lost = list.filter((e) => !e.present);
    const imp = h("button.btn.primary", { type: "button" }, "Import selected");
    const sync = h("button.btn", { type: "button" }, "Sync");
    const off = h("button.btn.danger", { type: "button" }, "Disconnect");
    const run = (btn, body, label) => act(btn, async () => {
      const r = await post("/library/prowlarr/import", body);
      toast(`${label}: ${r.added.length} added, ${r.skipped.length} skipped, ${r.disabled.length} disabled`);
      await onImported();
      draw();
    });
    imp.addEventListener("click", () => {
      const ids = [...card.querySelectorAll("input[type=checkbox]:checked")].map((i) => Number(i.value));
      if (ids.length) run(imp, { ids }, "Imported"); else toast("Tick the indexers to import");
    });
    sync.addEventListener("click", () => run(sync, { sync: true }, "Synced"));
    off.addEventListener("click", async () => {
      if (!(await confirm("Disconnect Prowlarr", "Forget the address and key? Indexers already imported stay.", "Disconnect"))) return;
      await act(off, () => del("/library/prowlarr"), "Disconnected");
      draw();
    });
    clear(card, h("h3", "Prowlarr"),
      h("p", `Connected to ${st.url}${st.version ? " (" + st.version + ")" : ""}. ${list.filter((e) => e.imported && e.present).length} of ${list.filter((e) => e.present).length} indexers imported.`),
      lost.length ? h("p.note", `No longer in Prowlarr: ${lost.map((e) => e.name).join(", ")}. Sync turns them off.`) : null,
      boxes.length ? h("ul.list", boxes) : h("p.muted", "Prowlarr has no indexers yet."),
      h("div.row", imp, " ", sync, " ", off));
  };
  draw(); // not awaited: probing the usual addresses must not hold up the table
  return card;
}

export async function render(view) {
  view.title("Indexers");
  const add = h("button.btn.primary", { type: "button" }, "Add indexer");
  view.actions.append(add);
  add.addEventListener("click", async () => { if (await editDialog(null)) load(); });

  let prowlarr = null;
  async function load() {
    prowlarr = prowlarr || (await prowlarrCard(load));
    const list = await get("/library/indexers");
    list.sort((a, b) => (a.priority - b.priority) || a.name.localeCompare(b.name));
    const rows = list.map((d) => {
      const test = h("button.btn.small", { type: "button" }, "Test");
      test.addEventListener("click", async () => {
        const caps = await act(test, () => post(`/library/indexers/${d.id}/test`));
        if (caps) dialog(`${d.name}: capabilities`, capsView(caps), [{ label: "Close", value: "cancel" }]);
      });
      const edit = h("button.btn.small", { type: "button" }, "Edit");
      edit.addEventListener("click", async () => { if (await editDialog(d)) load(); });
      const rm = h("button.btn.small.danger", { type: "button" }, "Delete");
      rm.addEventListener("click", async () => {
        if (!(await confirm("Delete indexer", `Delete “${d.name}” and its stored key?`, "Delete"))) return;
        await act(rm, () => del(`/library/indexers/${d.id}`), "Indexer deleted");
        load();
      });
      return h("tr",
        h("td", h("div", d.name), h("div.faint.wrap-any.hide-narrow", d.url)),
        h("td", h("span.badge", d.protocol === "usenet" ? "Newznab" : "Torznab")),
        h("td.hide-narrow", d.kinds.map(kindLabel).join(", ")),
        h("td.num.hide-narrow", d.priority),
        h("td", d.enabled ? h("span.badge.ok", "On") : h("span.badge", "Off")),
        h("td.actions", test, " ", edit, " ", rm));
    });
    clear(view.body, h("div.stack",
      prowlarr,
      list.some((d) => d.protocol === "usenet") ? h("p.note", "Usenet results are shown but can only be grabbed through a Usenet download client.") : null,
      table(["Name", "Type", ["Kinds", "hide-narrow"], ["Priority", "num hide-narrow"], "Enabled", ""], rows,
        empty("NOCTURNE searches only the indexers you add. Connect Prowlarr above, or add one Torznab or Newznab feed.", h("button.btn.primary", { type: "button", on: { click: () => add.click() } }, "Add indexer"), "No indexers yet"))));
  }
  await load();
}
