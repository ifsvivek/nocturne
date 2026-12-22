// Notifications: webhook, ntfy or Discord targets for approved requests, finished downloads and failures. Addresses go to the keyring and never come back.
import { h, clear, table, empty, when, act, confirm, dialog, field, select, toast, sw } from "../ui.js";
import { get, post, put, del } from "../api.js";

const KINDS = [["ntfy", "ntfy topic"], ["discord", "Discord webhook"], ["webhook", "Webhook (JSON POST)"]];
const HINT = {
  ntfy: "The topic's address, for example https://ntfy.sh/your-secret-topic.",
  discord: "Server Settings > Integrations > Webhooks > Copy Webhook URL.",
  webhook: "Receives {\"event\", \"text\", \"at\", \"server\"} as JSON.",
};

export async function render(view) {
  view.title("Notifications");
  const add = h("button.btn.primary", { type: "button" }, "Add target");
  view.actions.append(add);
  let events = [];

  async function edit(t) {
    const name = h("input", { type: "text", required: true, maxlength: 64, value: t ? t.name : "" });
    const kind = select("kind", KINDS, t ? t.kind : "ntfy");
    const hint = h("small", HINT[kind.value]);
    kind.addEventListener("change", () => { hint.textContent = HINT[kind.value]; });
    const url = h("input", { type: "password", autocomplete: "off", spellcheck: "false", required: !t, placeholder: t && t.url_set ? "Stored in the keyring; leave empty to keep it" : "https://…" });
    const enabled = sw("enabled", t ? t.enabled : true, "Send notifications");
    const evs = h("div.checks", events.map((e) => h("label", h("input", { type: "checkbox", value: e.id, checked: t ? t.events.includes(e.id) : true }), e.description)));
    const ok = await dialog(t ? `Edit ${t.name}` : "Add notification target", [
      field("Name", name), field("Kind", kind),
      h("label.field", h("span", "Address"), url, hint),
      h("div.field", h("span", "Tell me when"), evs),
      enabled,
    ], [{ label: "Cancel", value: "cancel" }, { label: t ? "Save" : "Add", value: "ok", primary: true }], {
      wide: true,
      onSubmit: () => {
        const body = {
          name: name.value.trim(), kind: kind.value, url: url.value.trim() || undefined,
          events: [...evs.querySelectorAll("input:checked")].map((i) => i.value),
          enabled: enabled.querySelector("input").checked,
        };
        return t ? put(`/notifications/${t.id}`, body) : post("/notifications", body);
      },
    });
    if (ok) { toast(t ? "Saved" : "Target added"); load(); }
  }
  add.addEventListener("click", () => edit(null));

  async function load() {
    const r = await get("/notifications");
    events = r.events;
    clear(view.body,
      h("p.lead", "Get a message on your phone or in a chat when a request is approved, a download finishes or something fails. Addresses are kept in the system keyring and never shown again."),
      table(["Name", "Kind", ["Events", "hide-narrow"], "Last sent", ""], r.targets.map((t) => {
        const test = h("button.btn.small", { type: "button" }, "Send test");
        test.addEventListener("click", async () => { await act(test, () => post(`/notifications/${t.id}/test`), "Test sent"); load(); });
        const ed = h("button.btn.small", { type: "button" }, "Edit");
        ed.addEventListener("click", () => edit(t));
        const rm = h("button.btn.small.danger", { type: "button" }, "Remove");
        rm.addEventListener("click", async () => {
          if (!(await confirm("Remove target", `Stop notifying ${t.name} and forget its address?`, "Remove"))) return;
          await act(rm, () => del(`/notifications/${t.id}`), "Removed");
          load();
        });
        return h("tr",
          h("td", t.name, t.enabled ? null : [" ", h("span.badge", "Off")], t.url_set ? null : [" ", h("span.badge.danger", "No address")]),
          h("td.muted", (KINDS.find((k) => k[0] === t.kind) || [t.kind, t.kind])[1]),
          h("td.muted.small.hide-narrow", t.events.map((e) => (events.find((x) => x.id === e) || { description: e }).description).join("; ") || "–"),
          h("td", t.last_sent ? when(t.last_sent) : h("span.faint", "never"), t.last_error ? [h("br"), h("span.danger-text.small", t.last_error)] : null),
          h("td.actions", h("div.row.end", test, ed, rm)));
      }), empty("Add an ntfy topic, a Discord webhook or any webhook.", h("button.btn.primary", { type: "button", on: { click: () => add.click() } }, "Add target"), "No targets yet")));
  }
  await load();
}
