// Roles: the list (built-in marked, members, what each is for) and the matrix of roles by permission. Editing is on roles/{key} (role.js).
import { h, clear, table, tabs } from "../ui.js";
import { get, can } from "../api.js";

export async function render(view) {
  view.title("Roles");
  const [roles, cat] = await Promise.all([get("/roles"), get("/permissions")]);
  if (can("roles.manage")) view.actions.append(h("a.btn.primary", { href: "/roles/new", "data-link": true }, "New role"));

  const list = () => h("div.stack",
    h("p.muted", "A role is a set of permissions; a user can have several, and may do what any of them allows. Library access and the parental limit are set per user."),
    table(["Role", ["What it is for", "hide-narrow"], "Permissions", "Members", ""], roles.map((r) => h("tr",
      h("td", h("a", { href: `/roles/${r.key}`, "data-link": true }, h("strong", r.name)), " ", r.builtin ? h("span.badge", "Built-in") : h("span.badge.accent", "Custom")),
      h("td.muted.small.hide-narrow", r.description || "–"),
      h("td.num", String(r.permissions.length), h("span.faint", ` / ${cat.permissions.length}`)),
      h("td.num", String(r.members)),
      h("td.actions", can("roles.manage") ? h("a.btn.small", { href: `/roles/new?from=${encodeURIComponent(r.key)}`, "data-link": true }, "Duplicate") : null)))));

  const matrix = () => h("div.table-wrap", h("table.matrix",
    h("thead", h("tr", h("th", { scope: "col" }, "Permission"), roles.map((r) => h("th.num", { scope: "col" }, r.name)))),
    h("tbody", cat.groups.map((g) => [
      h("tr.group-row", h("th", { scope: "rowgroup", colspan: String(roles.length + 1) }, g)),
      cat.permissions.filter((p) => p.group === g).map((p) => h("tr",
        h("th", { scope: "row" }, h("span.mono", p.id), p.risky ? [" ", h("span.badge.warn", "Risky")] : null, h("br"), h("span.muted.small", p.description)),
        roles.map((r) => h("td.num", r.permissions.includes(p.id) ? h("span.ok-text", { "aria-label": "yes" }, "✓") : h("span.faint", { "aria-label": "no" }, "–"))))),
    ]))));

  function show(t) {
    clear(view.body, tabs([["list", "Roles"], ["matrix", "Permission matrix"]], t, show), t === "list" ? list() : matrix());
  }
  show("list");
}
