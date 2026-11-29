// Your profile, for everyone: who you are and what your roles allow, your password, your devices (dashboard sessions, Jellyfin apps, API keys), Quick Connect for a Jellyfin app, your recent activity.
import { h, clear, act, field, toast, dateTime } from "../ui.js";
import { get, put, post, can, session } from "../api.js";
import { deviceTable, activityTable } from "./user.js";

export async function render(view) {
  view.title("Profile");
  const me = session.me;
  const [roles, cat] = await Promise.all([can("users.manage") ? get("/roles") : null, get("/permissions")]);
  const BUILTIN = { owner: "Owner", admin: "Administrator", library_manager: "Library manager", member: "Member", restricted: "Restricted / Kids", guest: "Guest" };
  const roleName = (k) => (roles ? (roles.find((r) => r.key === k) || { name: k }).name : BUILTIN[k] || k);
  const groups = cat.groups
    .map((g) => [g, cat.permissions.filter((p) => p.group === g && me.permissions.includes(p.id))])
    .filter(([, ps]) => ps.length);

  // Password.
  const current = h("input", { type: "password", autocomplete: "current-password", required: true });
  const next = h("input", { type: "password", autocomplete: "new-password", required: true, minlength: 8 });
  const again = h("input", { type: "password", autocomplete: "new-password", required: true, minlength: 8 });
  const change = h("button.btn.primary", { type: "submit" }, "Change password");
  const pwForm = h("form.form-grid", { on: { submit: (ev) => {
    ev.preventDefault();
    if (next.value !== again.value) { toast("The new passwords do not match.", true); return; }
    act(change, async () => {
      await put("/auth/password", { current: current.value, new: next.value });
      pwForm.reset();
      loadDevices();
    }, "Password changed. Your other sessions and Jellyfin apps were signed out.");
  } } },
  field("Current password", current), field("New password", next, "At least 8 characters"), field("Repeat", again),
  h("div.field.full", h("div.row", change)));

  // Quick Connect: approve the code a Jellyfin app shows.
  const code = h("input.code-input", { type: "text", inputmode: "numeric", maxlength: 6, placeholder: "123456", autocomplete: "off", "aria-label": "Quick Connect code" });
  const approve = h("button.btn", { type: "submit" }, "Approve");
  const qc = h("form.row", { on: { submit: (ev) => {
    ev.preventDefault();
    act(approve, async () => {
      await post(`/gateway/quickconnect/${encodeURIComponent(code.value.trim())}`);
      code.value = "";
      setTimeout(loadDevices, 1500);
    }, "Approved: the app signs in as you");
  } } }, code, approve);

  const devices = h("div");
  async function loadDevices() {
    const list = await get("/devices");
    clear(devices, deviceTable(list, loadDevices, false));
  }
  const activity = h("div");

  clear(view.body,
    h("section.card.stack", h("h3", "You"),
      h("dl.kv",
        h("dt", "Name"), h("dd", me.name),
        h("dt", "Roles"), h("dd", h("div.row", me.roles.map((r) => h("span.badge", { class: r === "owner" ? "accent" : "" }, roleName(r))))),
        h("dt", "Member since"), h("dd", me.local ? "–" : dateTime(me.created))),
      h("details", h("summary", `What your roles allow (${me.permissions.length})`),
        groups.length ? h("dl.kv.small", groups.map(([g, ps]) => [h("dt", g), h("dd", ps.map((p) => p.description).join("; "))])) : h("p.muted", "Nothing yet. Ask an administrator for a role."))),
    me.local ? h("p.note", "You are using the server's own socket (the local owner); there is no password to change here.") : h("section.card.stack", h("h3", "Password"), pwForm),
    can("media.play") ? h("section.card.stack", h("h3", "Jellyfin apps"),
      h("p.muted", `Sign in to Jellyfin apps on your phone or TV with the gateway's address, the name ${me.name} and your password. Or start Quick Connect in the app and enter its code here.`),
      qc) : null,
    h("section.card.stack", h("h3", "Your devices"), devices,
      can("apikeys.own") ? h("p.small", h("a", { href: "/apikeys", "data-link": true }, "Manage your API keys")) : null),
    h("section.card.stack", h("h3", "Your recent activity"), activity));
  await loadDevices().catch((e) => clear(devices, h("p.danger-text", e.message)));
  get("/activity?limit=10").then((l) => clear(activity, activityTable(l, false, "Nothing yet."))).catch((e) => clear(activity, h("p.danger-text", e.message)));
}
