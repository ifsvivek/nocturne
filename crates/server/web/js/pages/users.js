// Users: search and filter, add a user, invite someone, open invites. One user's details are on users/{id} (user.js).
import { h, clear, table, when, act, confirm, dialog, field, select, toast, tabs, dateTime } from "../ui.js";
import { get, post, del, can } from "../api.js";
import { accessEditor, AGES, ageLabel } from "./user.js";

export const roleNames = (roles) => new Map(roles.map((r) => [r.key, r.name]));

function roleChecks(roles, chosen) {
  return h("div.checks.roles-pick", roles.map((r) => h("label", { title: r.description },
    h("input", { type: "checkbox", name: "role", value: r.key, checked: chosen.includes(r.key) }), r.name)));
}
const pickedRoles = (form) => [...form.querySelectorAll("input[name=role]:checked")].map((i) => i.value);

async function addUser(roles, done) {
  const name = h("input", { type: "text", name: "name", required: true, maxlength: 64, autocomplete: "off" });
  const pw = h("input", { type: "password", name: "password", required: true, minlength: 8, autocomplete: "new-password" });
  const r = await dialog("Add user", [
    field("Name", name),
    field("Password", pw, "At least 8 characters. Tell them, or send an invite instead so they choose their own."),
    h("div.field", h("span", "Roles"), roleChecks(roles, ["member"])),
  ], [{ label: "Cancel", value: "cancel" }, { label: "Add user", value: "ok", primary: true }], {
    wide: true,
    onSubmit: (_, form) => {
      const picked = pickedRoles(form);
      if (!picked.length) { toast("Pick at least one role.", true); return false; }
      return post("/users", { name: name.value.trim(), password: pw.value, roles: picked });
    },
  });
  if (r) { toast("User added"); done(r.id); }
}

async function invite(roles, options, done) {
  const hours = select("hours", [[24, "1 day"], [72, "3 days"], [168, "1 week"], [720, "30 days"]], 72);
  const age = select("max_age", AGES, "");
  const note = h("input", { type: "text", name: "note", maxlength: 100, placeholder: "Who is it for? (only you see this)" });
  const access = accessEditor(options, { all: true, libraries: [], sources: [], folders: [] });
  const r = await dialog("Invite someone", [
    h("p.muted", "They get a one-time link and choose their own name and password. Nobody else ever sees the password."),
    h("div.field", h("span", "Roles"), roleChecks(roles, ["member"])),
    h("div.form-grid", field("Expires after", hours), field("Parental limit", age)),
    h("div.field", h("span", "Library access"), access.el),
    field("Note", note),
  ], [{ label: "Cancel", value: "cancel" }, { label: "Create invite", value: "ok", primary: true }], {
    wide: true,
    onSubmit: (_, form) => {
      const picked = pickedRoles(form);
      if (!picked.length) { toast("Pick at least one role.", true); return false; }
      return post("/invites", { roles: picked, hours: Number(hours.value), max_age: age.value === "" ? null : Number(age.value), note: note.value.trim(), access: access.value() });
    },
  });
  if (!r) return;
  const link = `${location.origin}${r.path}`;
  const copy = h("button.btn", { type: "button" }, "Copy link");
  copy.addEventListener("click", async () => {
    try { await navigator.clipboard.writeText(link); toast("Copied"); } catch { toast("Select the link and copy it.", true); }
  });
  await dialog("Invite ready", [
    h("p", "Send this link. It works once and expires ", dateTime(r.expires), ". It is shown only now."),
    h("div.secret", { tabindex: "0", "aria-label": "Invite link" }, link),
    h("p"), copy,
  ], [{ label: "Done", value: "cancel" }]);
  done();
}

export async function render(view, _p, tab = new URLSearchParams(location.search).get("tab") || "users") {
  view.title("Users");
  const [roles, options] = await Promise.all([get("/roles"), get("/users/access")]);
  const names = roleNames(roles);
  const add = h("button.btn", { type: "button" }, "Add user");
  const inv = h("button.btn.primary", { type: "button" }, "Invite");
  add.addEventListener("click", () => addUser(roles, (id) => view.navigate(`/users/${id}`)));
  inv.addEventListener("click", () => invite(roles, options, () => show("invites")));
  view.actions.append(add, inv);

  const q = h("input", { type: "search", placeholder: "Search by name", "aria-label": "Search users" });
  const roleSel = select("role", [["", "Every role"], ...roles.map((r) => [r.key, r.name])], "");
  const stateSel = select("state", [["", "Active and disabled"], ["active", "Active"], ["disabled", "Disabled"]], "");
  const list = h("div");
  let users = [];

  function draw() {
    const term = q.value.trim().toLowerCase();
    const rows = users
      .filter((u) => !term || u.name.toLowerCase().includes(term))
      .filter((u) => !roleSel.value || u.roles.includes(roleSel.value))
      .filter((u) => !stateSel.value || (stateSel.value === "disabled") === u.disabled)
      .map((u) => h("tr",
        h("td", h("a", { href: `/users/${u.id}`, "data-link": true }, u.name), u.disabled ? [" ", h("span.badge.danger", "Disabled")] : null),
        h("td", h("div.row", u.roles.map((r) => h("span.badge", { class: r === "owner" ? "accent" : "" }, names.get(r) || r)))),
        h("td.muted.hide-narrow", u.access.all ? "Everything" : "Chosen libraries", u.max_age !== null ? ` · ${ageLabel(u.max_age)}` : ""),
        h("td.muted.hide-narrow.num", String(u.devices)),
        h("td.muted", u.last_login ? when(u.last_login) : "never")));
    clear(list, table(["Name", "Roles", ["Access", "hide-narrow"], ["Devices", "hide-narrow num"], "Last sign-in"], rows,
      users.length ? "Nobody matches. Clear the search or the filters." : "No users yet."));
  }
  for (const el of [q, roleSel, stateSel]) el.addEventListener("input", draw);

  async function loadUsers() {
    users = await get("/users");
    draw();
  }

  async function invitesView(box) {
    const open = await get("/invites");
    clear(box, h("p.muted", "Open invites. Each works once; the link itself was shown only when it was made."),
      table(["Roles", ["Note", "hide-narrow"], "Made by", "Expires", ""], open.map((i) => {
        const rm = h("button.btn.small.danger", { type: "button" }, "Withdraw");
        rm.addEventListener("click", async () => {
          if (!(await confirm("Withdraw invite", "The link stops working at once.", "Withdraw"))) return;
          await act(rm, () => del(`/invites/${i.id}`), "Invite withdrawn");
          invitesView(box);
        });
        return h("tr", h("td", i.roles.map((r) => names.get(r) || r).join(", ")), h("td.muted.hide-narrow", i.note || "–"),
          h("td.muted", i.created_by), h("td.muted", when(i.expires)), h("td.actions", rm));
      }), "No open invites. Use Invite to let someone join with their own password."));
  }

  const content = h("div");
  function show(t) {
    tab = t;
    clear(view.body, tabs([["users", "Users"], ["invites", "Invites"]], t, show), content);
    if (t === "users") {
      clear(content, h("div.toolbar", q, roleSel, stateSel), list);
      loadUsers().catch((e) => clear(list, h("div.error-box", e.message)));
    } else {
      invitesView(content).catch((e) => clear(content, h("div.error-box", e.message)));
    }
  }
  show(tab);
  if (!can("users.manage_admins")) {
    view.body.append(h("p.note", "You can manage users without user-management rights. People who manage users are managed by someone with users.manage_admins."));
  }
}
