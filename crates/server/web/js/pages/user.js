// One user: roles, library access, parental limit, request quota; their devices and recent activity; reset password, sign out everywhere, disable, delete.
import { h, clear, table, when, act, confirm, dialog, field, select, toast, sw, dateTime } from "../ui.js";
import { get, put, post, del, can, session } from "../api.js";

/** Parental limits as ages, Jellyfin style. */
export const AGES = [["", "No limit"], [0, "All ages (G, U, TV-Y)"], [7, "7+ (TV-Y7)"], [10, "10+ (PG, TV-PG)"], [12, "12+"], [14, "14+ (PG-13, TV-14)"], [16, "16+"], [17, "17+ (R, TV-MA)"], [18, "18+ (NC-17)"]];
export const ageLabel = (a) => (AGES.find(([v]) => String(v) === String(a)) || [a, `${a}+`])[1];

/** A checkbox tree for library access: everything, or chosen library folders, Jellyfin sources and gateway folders. `el` to show, `value()` to read. */
export function accessEditor(options, access) {
  const all = sw("all", access.all, "Every library, now and later");
  const allInput = all.querySelector("input");
  const group = (title, key, items, chosen, empty) => h("fieldset.tree",
    h("legend", title),
    items.length
      ? h("div.checks", items.map((i) => h("label", h("input", { type: "checkbox", "data-group": key, value: i.id, checked: chosen.includes(i.id) }), i.name)))
      : h("p.faint.small", empty));
  const tree = h("div.stack",
    group("Library folders", "libraries", options.libraries, access.libraries, "No library-manager folders yet."),
    group("Jellyfin sources", "sources", options.sources, access.sources, "No other servers added (Servers page)."),
    group("Gateway folders", "folders", options.folders, access.folders, "No local folders shared through the gateway."));
  const sync = () => tree.classList.toggle("hidden", allInput.checked);
  allInput.addEventListener("change", sync);
  sync();
  return {
    el: h("div.stack", all, tree),
    value() {
      const pick = (k) => [...tree.querySelectorAll(`input[data-group=${k}]:checked`)].map((i) => Number(i.value));
      return { all: allInput.checked, libraries: pick("libraries"), sources: pick("sources"), folders: pick("folders") };
    },
  };
}

export async function render(view, id) {
  const [u, roles, options] = await Promise.all([get(`/users/${id}`), get("/roles"), get("/users/access")]);
  const mine = session.me && session.me.id === u.id;
  view.title(u.name);
  const names = new Map(roles.map((r) => [r.key, r.name]));

  // Roles, access, limits.
  const roleBox = h("ul.list.roles-pick", roles.map((r) => h("li", h("label.inline-check.role-choice",
    h("input", { type: "checkbox", name: "role", value: r.key, checked: u.roles.includes(r.key) }),
    h("span", h("strong", r.name), r.builtin ? null : [" ", h("span.badge", "Custom")], h("br"), h("span.muted.small", r.description || `${r.permissions.length} permissions`))))));
  const access = accessEditor(options, u.access);
  const age = select("max_age", AGES, u.max_age ?? "");
  const unrated = sw("allow_unrated", u.allow_unrated, "Allow unrated items");
  const unratedInput = unrated.querySelector("input");
  const tagList = (v) => v.split(",").map((t) => t.trim()).filter(Boolean);
  const blocked = h("input", { type: "text", name: "blocked_tags", value: (u.blocked_tags || []).join(", "), placeholder: "None", spellcheck: "false" });
  const onlyTags = h("input", { type: "text", name: "allowed_tags", value: (u.allowed_tags || []).join(", "), placeholder: "Everything", spellcheck: "false" });
  const quota = h("input", { type: "number", min: "0", name: "quota", value: u.request_quota ?? "", placeholder: "No limit" });
  const name = h("input", { type: "text", name: "name", value: u.name, maxlength: 64 });
  const save = h("button.btn.primary", { type: "submit", form: "user-form" }, "Save");
  view.actions.append(save);
  const form = h("form#user-form.stack", { on: { submit: async (ev) => {
    ev.preventDefault();
    const picked = [...roleBox.querySelectorAll("input:checked")].map((i) => i.value);
    if (!picked.length) { toast("Give the user at least one role.", true); return; }
    const lose = u.roles.filter((r) => !picked.includes(r)).map((r) => names.get(r) || r);
    if (lose.length && !(await confirm("Change roles", `${u.name} loses ${lose.join(", ")}. What they can do changes at once, in the dashboard and in Jellyfin apps.`, "Change roles", false))) return;
    await act(save, async () => {
      await put(`/users/${u.id}`, {
        name: name.value.trim(), roles: picked, access: access.value(),
        max_age: age.value === "" ? null : Number(age.value),
        // Sent only when changed: otherwise the default (off for Restricted / Kids and with a parental limit) keeps following roles and limit.
        allow_unrated: unratedInput.checked === u.allow_unrated ? undefined : unratedInput.checked,
        blocked_tags: tagList(blocked.value), allowed_tags: tagList(onlyTags.value),
        request_quota: quota.value === "" ? null : Number(quota.value),
      });
      view.navigate(`/users/${u.id}`, true);
    }, "Saved");
  } } },
  h("section.card.stack", h("h3", "Account"),
    h("div.form-grid", field("Name", name), h("div.field", h("span", "Status"), h("div", u.disabled ? h("span.badge.danger", "Disabled") : h("span.badge.ok", "Active")))),
    h("dl.kv", h("dt", "Created"), h("dd", dateTime(u.created)), h("dt", "Last sign-in"), h("dd", u.last_login ? when(u.last_login) : "never"),
      h("dt", "Jellyfin user id"), h("dd.mono", u.jellyfin_id))),
  h("section.card.stack", h("h3", "Roles"),
    h("p.muted.small", "What they may do is everything their roles allow together. ", h("a", { href: "/roles", "data-link": true }, "See roles")),
    roleBox),
  h("section.card.stack", h("h3", "Library access"),
    h("p.muted.small", "What they see in Jellyfin apps through the gateway."),
    access.el),
  h("section.card.stack", h("h3", "Limits"),
    h("div.form-grid", field("Parental limit", age, "Titles rated above it are hidden in Jellyfin apps"),
      field("Requests per week", quota, "Empty: no limit")),
    h("div.form-grid", field("Blocked tags", blocked, "Titles with one of these tags (the .nfo tags of local items, comma separated) are hidden in Jellyfin apps. A show's tags cover its episodes."),
      field("Only these tags", onlyTags, "When filled, movies and shows without one of these tags are hidden too.")),
    field("Unrated movies and series", unrated, "Titles without a known age rating. Off by default for Restricted / Kids and anyone with a parental limit.")));

  // Actions.
  const reset = h("button.btn", { type: "button" }, "Reset password");
  reset.addEventListener("click", async () => {
    const pw = h("input", { type: "password", required: true, minlength: 8, autocomplete: "new-password" });
    const ok = await dialog(`New password for ${u.name}`, [field("New password", pw, "At least 8 characters. They are signed out everywhere; API keys keep working.")],
      [{ label: "Cancel", value: "cancel" }, { label: "Set password", value: "ok", danger: true }],
      { onSubmit: () => post(`/users/${u.id}/password`, { password: pw.value }) });
    if (ok) toast("Password set; they were signed out everywhere");
  });
  const out = h("button.btn", { type: "button" }, "Sign out everywhere");
  out.addEventListener("click", async () => {
    if (!(await confirm("Sign out everywhere", `End every session and Jellyfin app of ${u.name}? API keys keep working.`, "Sign out"))) return;
    await act(out, () => post(`/users/${u.id}/signout`), "Signed out everywhere");
    loadDevices();
  });
  const toggle = h("button.btn", { type: "button", class: u.disabled ? "" : "danger", disabled: mine }, u.disabled ? "Enable" : "Disable");
  toggle.addEventListener("click", async () => {
    if (!u.disabled && !(await confirm("Disable user", `${u.name} is signed out everywhere and cannot sign in until enabled again. Nothing of theirs is deleted.`, "Disable"))) return;
    await act(toggle, () => put(`/users/${u.id}`, { disabled: !u.disabled }), u.disabled ? "Enabled" : "Disabled");
    view.navigate(`/users/${u.id}`, true);
  });
  const rm = h("button.btn.danger", { type: "button", disabled: mine }, "Delete");
  rm.addEventListener("click", async () => {
    if (!(await confirm("Delete user", `Delete ${u.name}? Their sessions, API keys and Jellyfin sign-ins end. This cannot be undone.`, "Delete"))) return;
    if (await act(rm, () => del(`/users/${u.id}`), "User deleted")) view.navigate("/users");
  });

  const devices = h("div");
  async function loadDevices() {
    if (!can("devices.manage_all")) { clear(devices, h("p.muted", "Seeing other people's devices needs devices.manage_all.")); return; }
    const list = await get(`/devices?user=${u.id}`);
    clear(devices, deviceTable(list, loadDevices, false));
  }
  const activity = h("div");
  async function loadActivity() {
    if (!can("activity.view")) { clear(activity, h("p.muted", "Reading the activity log needs activity.view.")); return; }
    const list = await get(`/activity?actor=${encodeURIComponent(u.name)}&limit=15`);
    clear(activity, activityTable(list, false, "Nothing yet."));
  }

  clear(view.body, form,
    h("section.card.stack", h("h3", "Devices"), devices),
    h("section.card.stack", h("h3", "Recent activity"), activity),
    h("section.card.stack", h("h3", "Account actions"),
      mine ? h("p.muted.small", "You cannot disable or delete your own account.") : null,
      h("div.row", reset, out, toggle, rm)));
  loadDevices().catch((e) => clear(devices, h("p.danger-text", e.message)));
  loadActivity().catch((e) => clear(activity, h("p.danger-text", e.message)));
}

const KIND = { session: "Dashboard / API session", api_key: "API key", jellyfin: "Jellyfin app", jellyfin_key: "Jellyfin API key" };

/** Devices as a table with a sign-out button each. */
export function deviceTable(list, reload, withUser) {
  return table([withUser ? "User" : null, "Device", "Kind", ["Signed in", "hide-narrow"], "Last used", ""].filter(Boolean), list.map((d) => {
    const rm = h("button.btn.small.danger", { type: "button", disabled: d.current }, d.current ? "This session" : "Sign out");
    rm.addEventListener("click", async () => {
      if (!(await confirm("Sign out device", `Sign out ${d.device || d.client || "this device"}?`, "Sign out"))) return;
      await act(rm, () => del(`/devices/${encodeURIComponent(d.id)}`), "Signed out");
      reload();
    });
    return h("tr",
      withUser ? h("td", d.user_name || "–") : null,
      h("td.wrap-any", d.device ? [h("strong", d.device), h("br"), h("span.muted.small", d.client)] : (d.client || "unknown")),
      h("td.muted", KIND[d.kind] || d.kind),
      h("td.muted.hide-narrow", when(d.created)),
      h("td.muted", when(d.last_used)),
      h("td.actions", rm));
  }), "No devices are signed in.");
}

const ACT = { signin: "Sign-in", signin_failed: "Failed sign-in", playback_start: "Playback started", playback_stop: "Playback stopped", download: "Download", request: "Request", settings: "Settings", user: "User", role: "Role", device: "Device", invite: "Invite", backup: "Backup", task: "Task", notification: "Notification" };
export const activityKinds = ACT;

/** Activity entries as a table. */
export function activityTable(list, withActor, empty) {
  return table(["When", withActor ? "Who" : null, "Kind", "What", ["Address", "hide-narrow"]].filter((x) => x !== null), list.map((a) => h("tr",
    h("td.muted.nowrap", { title: dateTime(a.at) }, when(a.at)),
    withActor ? h("td", a.actor || h("span.faint", "server")) : null,
    h("td", h("span.badge", { class: a.kind === "signin_failed" ? "danger" : "" }, ACT[a.kind] || a.kind)),
    h("td.wrap-any", a.text),
    h("td.muted.hide-narrow.mono", a.ip || ""))), empty);
}
