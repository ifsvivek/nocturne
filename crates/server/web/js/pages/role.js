// One role: permissions grouped by area as switches with what each allows and a Risky mark on powerful ones, a live "can do / cannot do" summary, its members, duplicate and delete. "new" makes a role (from a copy with ?from=).
import { h, clear, act, confirm, field, select, toast, tabs } from "../ui.js";
import { get, post, put, del, can } from "../api.js";

export async function render(view, key) {
  const [roles, cat, users] = await Promise.all([get("/roles"), get("/permissions"), can("users.manage") ? get("/users") : []]);
  const creating = key === "new";
  const from = new URLSearchParams(location.search).get("from");
  const base = creating ? roles.find((r) => r.key === from) : roles.find((r) => r.key === key);
  if (!creating && !base) {
    view.title("No such role");
    view.body.append(h("div.empty", "This role does not exist (any more). ", h("a", { href: "/roles", "data-link": true }, "All roles")));
    return;
  }
  const editable = can("roles.manage") && (creating || base.editable);
  view.title(creating ? (base ? `Copy of ${base.name}` : "New role") : base.name);
  const name = h("input", { type: "text", name: "name", required: true, maxlength: 48, value: creating ? (base ? `${base.name} (copy)` : "") : base.name, disabled: !editable });
  const desc = h("input", { type: "text", name: "description", maxlength: 300, value: base ? base.description : "", disabled: !editable, placeholder: "Who is it for?" });
  const have = new Set(base ? base.permissions : []);

  const switches = new Map();
  const summary = h("div.cando");
  function drawSummary() {
    const on = cat.permissions.filter((p) => switches.get(p.id).checked);
    const off = cat.permissions.filter((p) => !switches.get(p.id).checked);
    clear(summary,
      h("div", h("h3", `Can do (${on.length})`), on.length ? h("ul.small", on.map((p) => h("li", p.description, p.risky ? [" ", h("span.badge.warn", "Risky")] : null))) : h("p.faint.small", "Nothing yet: switch permissions on.")),
      h("div", h("h3", `Cannot do (${off.length})`), off.length ? h("ul.small.muted", off.map((p) => h("li", p.description))) : h("p.faint.small", "Nothing: this role can do everything.")));
  }
  const groups = cat.groups.map((g) => h("section.card.stack.perm-group",
    h("div.row", h("h3", g), h("span.spacer"),
      editable ? h("button.btn.small", { type: "button", on: { click: () => { const ps = cat.permissions.filter((p) => p.group === g); const all = ps.every((p) => switches.get(p.id).checked); for (const p of ps) switches.get(p.id).checked = !all; drawSummary(); } } }, "All / none") : null),
    h("ul.plain.stack", cat.permissions.filter((p) => p.group === g).map((p) => {
      const input = h("input", { type: "checkbox", role: "switch", name: p.id, checked: have.has(p.id) || (!creating && base.key === "owner"), disabled: !editable, "aria-describedby": `d-${p.id}` });
      switches.set(p.id, input);
      input.addEventListener("change", drawSummary);
      return h("li.perm", h("label.switch", input, h("span", h("strong.mono", p.id), p.risky ? [" ", h("span.badge.warn", { title: "Powerful: give it only to people you trust with the server" }, "Risky")] : null)),
        h("p.muted.small", { id: `d-${p.id}` }, p.description));
    }))));
  drawSummary();

  const save = h("button.btn.primary", { type: "submit", form: "role-form", disabled: !editable }, creating ? "Create role" : "Save");
  if (editable) view.actions.append(save);
  if (!creating && can("roles.manage")) view.actions.append(h("a.btn", { href: `/roles/new?from=${encodeURIComponent(base.key)}`, "data-link": true }, "Duplicate"));
  if (!creating && !base.builtin && can("roles.manage")) {
    const rm = h("button.btn.danger", { type: "button" }, "Delete");
    rm.addEventListener("click", async () => {
      if (base.members) { toast(`${base.members} user(s) have this role; give them another role first.`, true); return; }
      if (!(await confirm("Delete role", `Delete the role ${base.name}?`, "Delete"))) return;
      if (await act(rm, () => del(`/roles/${encodeURIComponent(base.key)}`), "Role deleted")) view.navigate("/roles");
    });
    view.actions.append(rm);
  }
  const risky = (perms) => cat.permissions.filter((p) => p.risky && perms.includes(p.id) && !have.has(p.id));
  const form = h("form#role-form.stack", { on: { submit: async (ev) => {
    ev.preventDefault();
    const permissions = cat.permissions.map((p) => p.id).filter((id) => switches.get(id).checked);
    const added = risky(permissions);
    if (added.length && !(await confirm("Give powerful permissions", `This role gets ${added.map((p) => p.id).join(", ")}. Everyone with it can then ${added.map((p) => p.description.toLowerCase()).join("; ")}.`, "Give them", false))) return;
    const body = { name: name.value.trim(), description: desc.value.trim(), permissions };
    await act(save, async () => {
      if (creating) {
        const r = await post("/roles", body);
        view.navigate(`/roles/${r.key}`, true);
      } else {
        await put(`/roles/${encodeURIComponent(base.key)}`, body);
        view.navigate(`/roles/${base.key}`, true);
      }
    }, creating ? "Role created" : "Role saved");
  } } },
  h("section.card.stack",
    h("div.form-grid", field("Name", name), field("Description", desc)),
    !creating && base.key === "owner" ? h("p.note", "Owner always has every permission and is the only role that manages owners. It cannot be changed.") : null,
    !editable && base && base.key !== "owner" ? h("p.note", "You can look at this role; changing roles needs roles.manage.") : null),
  h("div.role-layout", h("div.stack", groups), h("aside.card.sticky", summary)));

  // Members.
  function members() {
    if (creating) return h("div.empty", "Create the role first, then give it to people.");
    const inRole = users.filter((u) => u.roles.includes(base.key));
    const others = users.filter((u) => !u.roles.includes(base.key));
    const pick = select("user", [["", "Choose a user"], ...others.map((u) => [u.id, u.name])], "");
    const add = h("button.btn", { type: "button" }, "Add to role");
    add.addEventListener("click", async () => {
      const u = others.find((x) => String(x.id) === pick.value);
      if (!u) return;
      if (await act(add, () => put(`/users/${u.id}`, { roles: [...u.roles, base.key] }), `${u.name} added`)) view.navigate(`/roles/${base.key}`, true);
    });
    return h("div.stack",
      can("users.manage") ? h("div.toolbar", pick, add) : null,
      inRole.length ? h("ul.list", inRole.map((u) => {
        const rm = h("button.btn.small", { type: "button" }, "Remove");
        rm.addEventListener("click", async () => {
          const rest = u.roles.filter((r) => r !== base.key);
          if (!rest.length) { toast(`${u.name} has no other role. Give them another role first.`, true); return; }
          if (!(await confirm("Remove from role", `${u.name} loses what ${base.name} allows.`, "Remove"))) return;
          if (await act(rm, () => put(`/users/${u.id}`, { roles: rest }), `${u.name} removed`)) view.navigate(`/roles/${base.key}`, true);
        });
        return h("li", h("div.main", h("a", { href: `/users/${u.id}`, "data-link": true }, u.name), u.disabled ? [" ", h("span.badge.danger", "Disabled")] : null), can("users.manage") ? rm : null);
      })) : h("div.empty", "Nobody has this role yet."));
  }
  function show(t) {
    clear(view.body, tabs([["perms", "Permissions"], ["members", `Members${base && !creating ? ` (${base.members})` : ""}`]], t, show), t === "perms" ? form : members());
  }
  show("perms");
}
