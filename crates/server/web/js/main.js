// Boot, sign-in/setup gate, shell and client-side router. The server answers index.html for unknown paths outside /api.
import { h, clear, toast, empty, menu, mustMatch } from "./ui.js";
import { icon } from "./icons.js";
import { palette } from "./palette.js";
import { get, post, api, token, setUnauthorizedHandler, connectEvents, disconnectEvents, onSocketState, onEvent, refreshModules, session, can, canAny, loadMe } from "./api.js";

// [href, label, what it needs, icon]: a permission id, a list (any of them), or null (everyone signed in). Pages a user may not use are not listed.
const OVERVIEW = ["server.settings", "library.manage", "downloads.view", "tasks.run"];
// The first group is the bar at the top (the tab bar on a phone); the others are the rail of the management pages.
const NAV = [
  [null, [
    ["/", "Home", OVERVIEW, "home"],
    ["/library", "Library", "library.manage", "library"],
    ["/calendar", "Calendar", "library.manage", "calendar"],
    ["/queue", "Queue", "downloads.view", "queue"],
    ["/requests", "Requests", "requests.create", "requests"],
    ["/history", "History", "downloads.view", "history"],
  ]],
  ["Setup", [
    ["/indexers", "Indexers", "indexers.manage", "indexers"],
    ["/profiles", "Profiles", "profiles.manage", "profiles"],
    ["/storage", "Storage", "storage.manage", "storage"],
    ["/gateway", "Gateway & remote", "gateway.manage", "gateway"],
    ["/servers", "Servers", "sources.manage", "servers"],
  ]],
  ["Users & access", [
    ["/users", "Users", "users.manage", "users"],
    ["/roles", "Roles", "users.manage", "roles"],
    ["/devices", "Devices", "devices.manage_all", "devices"],
    ["/activity", "Activity", "activity.view", "activity"],
  ]],
  ["System", [
    ["/settings", "Settings", "server.settings", "settings"],
    ["/tasks", "Scheduled tasks", "tasks.run", "tasks"],
    ["/backup", "Backup & restore", "server.backup", "backup"],
    ["/logs", "Logs", "logs.view", "logs"],
    ["/notifications", "Notifications", "notifications.manage", "notifications"],
    ["/info", "Server info", "server.settings", "info"],
  ]],
  ["You", [
    ["/profile", "Profile", null, "profile"],
    ["/apikeys", "API keys", "apikeys.own", "apikeys"],
  ]],
];

const mine = () => NAV.map(([group, items]) => [group, items.filter(([, , need]) => allowed(need))]).filter(([, items]) => items.length);
const allowed = (need) => need === null || (Array.isArray(need) ? canAny(need) : can(need));

const ROUTES = [
  [/^\/$/, "dashboard"],
  [/^\/library\/(\d+)$/, "title"],
  [/^\/library$/, "library"],
  [/^\/users\/(\d+)$/, "user"],
  [/^\/roles\/([\w-]+)$/, "role"],
  [/^\/(calendar|queue|requests|history|indexers|profiles|storage|gateway|servers|settings|apikeys|users|roles|devices|activity|tasks|backup|logs|notifications|info|profile)$/, null],
];

const app = document.getElementById("app");
let shell = null;
let cleanup = null;
// Focus moves to the content on navigation, not on the first page load (then Tab reaches the skip link first).
let routed = false;

export function navigate(path, replace = false) {
  if (replace) history.replaceState(null, "", path);
  else history.pushState(null, "", path);
  route();
}

function brand() {
  return h("div.brand", h("span.mark", { "aria-hidden": "true" }), h("span.word", "NOCTURNE ", h("span.role", "SERVER")));
}

// Mode, accent and glass of this browser. js/look.js (loaded in the page head) stores the choice and keeps the pressed states.
const ACCENTS = ["Red", "Blue", "Violet", "Teal", "Green", "Amber", "Rose", "Graphite"];
function lookControls() {
  const b = (kind, label, value, opts = {}) => h("button", { type: "button", "data-look": kind, value, ...opts }, label);
  return h("div.look", { role: "group", "aria-label": "Appearance" },
    h("div.look-modes", { role: "group", "aria-label": "Mode" }, ["System", "Light", "Dark"].map((m) => b("theme", m, m.toLowerCase()))),
    h("div.look-accents", { role: "group", "aria-label": "Accent colour" }, ACCENTS.map((a) => b("accent", "", a.toLowerCase(), { "data-accent": a.toLowerCase(), "aria-label": a, title: a }))),
    b("glass", "Glass", "toggle", { class: "look-glass" }));
}

async function boot() {
  setUnauthorizedHandler(() => {
    token.clear();
    disconnectEvents();
    shell = null;
    authScreen(false);
  });
  if (location.pathname === "/invite") return inviteScreen(new URLSearchParams(location.search).get("token") || "");
  let needed = false;
  try {
    needed = (await get("/setup")).needed;
  } catch (e) {
    clear(app, h("main.auth#main", h("div.card.stack", brand(), h("p.error-box", e.message), h("button.btn", { on: { click: boot } }, "Try again"))));
    return;
  }
  if (needed) return authScreen(true);
  if (!token.get()) return authScreen(false);
  start();
}

function authScreen(setup) {
  document.title = setup ? "Set up NOCTURNE" : "Sign in · NOCTURNE";
  const err = h("p.error-box.hidden", { role: "alert" });
  const user = h("input", { type: "text", name: "username", autocomplete: "username", required: true });
  const fill = `${setup ? "new" : "current"}-password`;
  const pass = h("input", { type: "password", name: "password", autocomplete: fill, required: true, minlength: setup ? 8 : undefined });
  const pass2 = setup ? h("input", { type: "password", name: "password2", autocomplete: "new-password", required: true, minlength: 8 }) : null;
  if (setup) mustMatch(pass, pass2);
  // The one-time setup code: `nocturne-server open` puts it in the link.
  const code = setup ? h("input", { type: "text", name: "code", autocomplete: "off", required: true, spellcheck: "false", value: new URLSearchParams(location.search).get("code") || "" }) : null;
  const btn = h("button.btn.primary", { type: "submit" }, setup ? "Create admin account" : "Sign in");
  const form = h("form", { on: { submit: async (ev) => {
    ev.preventDefault();
    err.classList.add("hidden");
    btn.disabled = true;
    try {
      const body = { username: user.value.trim(), password: pass.value };
      if (setup) body.code = code.value.trim();
      const r = await post(setup ? "/setup" : "/auth/login", body);
      token.set(r.token);
      if (location.pathname === "/login" || location.pathname === "/setup") history.replaceState(null, "", "/");
      start();
    } catch (e) {
      err.textContent = e.status === 401 ? "Wrong name or password." : e.message;
      err.classList.remove("hidden");
    } finally {
      btn.disabled = false;
    }
  } } },
    h("h1", setup ? "Welcome" : "Sign in"),
    setup ? h("p.muted", "Create the administrator account for this server. Passwords need at least 8 characters. The setup code is in the link that nocturne-server open prints on the server.") : null,
    err,
    h("label.field", h("span", "Name"), user),
    h("label.field", h("span", "Password"), pass),
    setup ? h("label.field", h("span", "Repeat password"), pass2) : null,
    setup ? h("label.field", h("span", "Setup code"), code) : null,
    btn,
    setup ? restoreChoice(code, err) : null);
  clear(app, h("main.auth#main", h("div.card", brand(), form)));
  user.focus();
}

/** First run: restore a backup instead of creating an account (needs the same setup code). */
function restoreChoice(code, err) {
  const file = h("input.hidden", { type: "file", accept: "application/json,.json" });
  const btn = h("button.btn", { type: "button" }, "Restore a backup instead");
  btn.addEventListener("click", () => file.click());
  file.addEventListener("change", async () => {
    const f = file.files[0];
    if (!f) return;
    err.classList.add("hidden");
    btn.disabled = true;
    try {
      const doc = JSON.parse(await f.text());
      await api("POST", `/setup/restore?code=${encodeURIComponent(code.value.trim())}`, doc);
      toast("Backup restored. Sign in with an account from it.");
      authScreen(false);
    } catch (e) {
      err.textContent = e instanceof SyntaxError ? "That file is not a NOCTURNE backup." : e.message;
      err.classList.remove("hidden");
    } finally {
      btn.disabled = false;
      file.value = "";
    }
  });
  return h("div.stack", h("p.muted.small", "Moving from another NOCTURNE server? Enter the setup code above, then choose the backup file."), btn, file);
}

/** An invite link: the invitee picks a name and password; no admin ever sees it. */
async function inviteScreen(tok) {
  document.title = "Join · NOCTURNE";
  let info = null;
  try { info = await get(`/invite/${encodeURIComponent(tok)}`); } catch { info = null; }
  if (!info) {
    clear(app, h("main.auth#main", h("div.card", brand(), h("h1", "Invite not valid"),
      h("p.muted", "This invite was used already, has expired or was withdrawn. Ask whoever sent it for a new one."),
      h("a.btn", { href: "/" }, "Go to sign-in"))));
    return;
  }
  const err = h("p.error-box.hidden", { role: "alert" });
  const user = h("input", { type: "text", name: "username", autocomplete: "username", required: true, maxlength: 64 });
  const pass = h("input", { type: "password", name: "password", autocomplete: "new-password", required: true, minlength: 8 });
  const pass2 = h("input", { type: "password", name: "password2", autocomplete: "new-password", required: true, minlength: 8 });
  mustMatch(pass, pass2);
  const btn = h("button.btn.primary", { type: "submit" }, "Create my account");
  const form = h("form", { on: { submit: async (ev) => {
    ev.preventDefault();
    err.classList.add("hidden");
    btn.disabled = true;
    try {
      const r = await post(`/invite/${encodeURIComponent(tok)}`, { username: user.value.trim(), password: pass.value });
      token.set(r.token);
      history.replaceState(null, "", "/");
      start();
    } catch (e) {
      err.textContent = e.message;
      err.classList.remove("hidden");
    } finally {
      btn.disabled = false;
    }
  } } },
  h("h1", "You're invited"),
  h("p.muted", `You will join as ${info.roles.join(", ") || "a user"}. Choose your name and a password of at least 8 characters; only you will know it. The invite expires ${new Date(info.expires * 1000).toLocaleString()}.`),
  err,
  h("label.field", h("span", "Name"), user),
  h("label.field", h("span", "Password"), pass),
  h("label.field", h("span", "Repeat password"), pass2),
  btn);
  clear(app, h("main.auth#main", h("div.card", brand(), form)));
  user.focus();
}

async function start() {
  try {
    await loadMe();
  } catch (e) {
    if (e.status === 401) return;
    throw e;
  }
  connectEvents();
  buildShell();
  // Pages must know which modules run before they ask for module routes.
  await refreshModules().catch(() => {});
  route();
}

function buildShell() {
  const live = h("span.dot", { "aria-hidden": "true" });
  const liveText = h("span", "Connecting");
  const offline = h("span.offline", { role: "status", hidden: true }, h("span.dot.bad", { "aria-hidden": "true" }), "Offline");
  onSocketState((up) => {
    live.className = up ? "dot on" : "dot bad";
    liveText.textContent = up ? "Live" : "Offline, trying again";
    offline.hidden = up;
  });
  const groups = mine();
  const link = ([href, label, , ic], bare) => h("a", { href, "data-link": true, title: bare ? label : undefined }, icon(ic), h("span.label", label));
  const media = groups.find(([g]) => g === null)?.[1] || [];
  const admin = groups.filter(([g]) => g !== null);
  const manage = admin[0][1][0][0];
  const list = (gs, bare) => gs.map(([g, items]) => h("div.rail-group", g ? h("div.group", g) : null, h("ul", items.map((i) => h("li", link(i, bare))))));
  const find = () => palette(groups.flatMap(([, items]) => items.map(([href, label, , ic]) => [href, label, ic])), navigate);
  const mac = /Mac|iP/.test(navigator.platform);

  const home = brand();
  const bar = h("header.bar.glass",
    h("a.brand", { href: "/", "data-link": true, "data-home": true, "aria-label": "NOCTURNE server, home" }, ...home.childNodes),
    h("nav.tabs-main", { "aria-label": "Main" }, media.map(([href, label]) => h("a", { href, "data-link": true }, label)),
      h("a", { href: manage, "data-link": true, "data-manage": true }, admin.length > 1 ? "Manage" : "You")),
    offline,
    h("button.find", { type: "button", "aria-label": "Search", "aria-keyshortcuts": "Control+K Meta+K", on: { click: find } }, icon("search"), h("span.label", "Search"), h("kbd", { "aria-hidden": "true" }, mac ? "⌘ K" : "Ctrl K")),
    menu(h("span.avatar", (session.me.name[0] || "?").toUpperCase()), [
      h("div.who", h("strong", session.me.name), h("div.row.small.muted", live, liveText)),
      h("a", { href: "/profile", "data-link": true }, icon("profile"), "Profile"),
      can("apikeys.own") ? h("a", { href: "/apikeys", "data-link": true }, icon("apikeys"), "API keys") : null,
      h("button", { type: "button", on: { click: signOut } }, icon("signout"), "Sign out"),
      h("hr"), h("div.label-look", "Appearance"), lookControls(),
    ], { cls: "user", button: "plain", name: `${session.me.name}: account and appearance` }));
  const rail = h("nav.rail", { "aria-label": "Management" }, list(admin, true));
  const main = h("main#main", { tabindex: "-1" });

  const more = () => {
    const d = h("dialog.sheet.glass-strong", { "aria-label": "All pages" }, h("div.body.more-list", list(groups, false)));
    d.addEventListener("click", (ev) => { if (ev.target === d || ev.target.closest("a")) d.close(); });
    d.addEventListener("close", () => d.remove());
    document.body.append(d);
    current(d);
    d.showModal();
  };
  const tabbar = h("nav.tabbar.glass", { "aria-label": "Main" }, media.filter(([href]) => href !== "/history").slice(0, 4).map((i) => link(i)),
    h("button", { type: "button", "data-more": true, "aria-haspopup": "dialog", on: { click: more } }, icon("more"), h("span", "More")));

  shell = { el: h("div.shell", bar, h("div.body", rail, main), tabbar), main, find };
  clear(app, shell.el);
  document.dispatchEvent(new Event("look"));
  onEvent("health", (m) => {
    if (m && m.error) toast(`${m.name}: ${m.error}`, true);
  });
}

/** Mark the links to the page that is open, everywhere below `el`; true if it is a page of the bar. */
function current(el) {
  const path = location.pathname.replace(/\/+$/, "") || "/";
  const on = (href) => (href === "/" ? path === "/" : path === href || path.startsWith(`${href}/`));
  const top = NAV[0][1].some(([href]) => on(href));
  for (const a of el.querySelectorAll(".tabs-main a, .rail a, .tabbar a, .tabbar button, .more-list a")) {
    const here = a.hasAttribute("data-manage") ? !top : a.hasAttribute("data-more") ? !el.querySelector(".tabbar a[aria-current]") : on(a.getAttribute("href"));
    if (here) a.setAttribute("aria-current", "page"); else a.removeAttribute("aria-current");
  }
  return top;
}

async function signOut() {
  try { await post("/auth/logout"); } catch { /* the token is dropped either way */ }
  token.clear();
  disconnectEvents();
  shell = null;
  history.replaceState(null, "", "/");
  authScreen(false);
}

// Two quick clicks: only the page asked for last may put its clean-up in place.
let turn = 0;

async function route() {
  if (!shell) return;
  const mineTurn = ++turn;
  if (cleanup) { try { cleanup(); } catch { /* ignore */ } cleanup = null; }
  let path = location.pathname.replace(/\/+$/, "") || "/";
  // Someone with nothing to oversee starts on their profile.
  if (path === "/" && !allowed(OVERVIEW)) {
    history.replaceState(null, "", "/profile");
    path = "/profile";
  }
  let page = null;
  let params = [];
  for (const [re, name] of ROUTES) {
    const m = re.exec(path);
    if (m) { page = name || m[1]; params = m.slice(1); break; }
  }
  shell.el.classList.toggle("with-rail", !current(shell.el));
  shell.el.classList.remove("has-hero");
  const title = h("h1");
  const actions = h("div.row");
  const head = h("header.page-head", title, actions);
  const body = h("div.page-body");
  const top = h("div");
  clear(shell.main, top, head, body);
  if (routed) window.scrollTo(0, 0);
  const view = {
    body, actions,
    title(t) { if (mineTurn !== turn) return; title.textContent = t; document.title = `${t} · NOCTURNE`; },
    /** A full-bleed picture in place of the page's heading; without an h1 of its own the page title stays for screen readers. */
    hero(el) {
      clear(top, el.querySelector("h1") ? null : h("h1.sr-only", title.textContent), el);
      if (mineTurn === turn) shell.el.classList.add("has-hero");
    },
    /** A floating bar at the end of a long form that keeps its Save button in reach. */
    savebar(...buttons) { return h("div.savebar.glass", buttons); },
    navigate,
  };
  if (!page) {
    view.title("Not found");
    body.append(empty("There is no page at this address.", h("a.btn.primary", { href: "/", "data-link": true }, "Go to Home")));
    return;
  }
  view.title("");
  body.append(h("div.loading", { role: "status" }, h("span.spinner", { "aria-hidden": "true" }), h("span.sr-only", "Loading")));
  try {
    const mod = await import(`./pages/${page}.js`);
    clear(body);
    const r = await mod.render(view, ...params);
    if (typeof r === "function") { if (mineTurn === turn) cleanup = r; else r(); }
  } catch (e) {
    if (e.status === 401 || mineTurn !== turn) return;
    if (!title.textContent) view.title(e.status === 403 ? "Not allowed" : e.status === 503 || e.status === 404 ? "Not available" : "Something went wrong");
    const settings = can("server.settings") ? h("a.btn.primary", { href: "/settings", "data-link": true }, "Open Settings") : null;
    if (e.status === 403) clear(body, empty("Your role does not include this page. Ask an administrator if you need it.", h("a.btn.primary", { href: "/profile", "data-link": true }, "Go to your profile")));
    else if (e.status === 503) clear(body, empty("This module is switched off. Turn it on in Settings.", settings));
    else if (e.status === 404) clear(body, empty("This server does not include this module yet, or the item is gone. Modules are listed in Settings.", settings));
    else clear(body, h("div.error-box", { role: "alert" }, e.message || String(e)), h("p"), h("button.btn", { type: "button", on: { click: route } }, "Try again"));
  }
  if (mineTurn !== turn) return;
  if (routed) shell.main.focus({ preventScroll: true });
  routed = true;
}

document.addEventListener("click", (ev) => {
  // Menus close on a click elsewhere and on a choice; the look controls keep theirs open.
  for (const m of document.querySelectorAll("details.menu[open]")) {
    if (!m.contains(ev.target) || ev.target.closest(".menu-list > a, .menu-list > button")) m.open = false;
  }
  const a = ev.target.closest && ev.target.closest("a[data-link]");
  if (!a || ev.ctrlKey || ev.metaKey || ev.shiftKey || ev.button !== 0) return;
  ev.preventDefault();
  navigate(a.getAttribute("href"));
});
window.addEventListener("popstate", route);
document.addEventListener("keydown", (ev) => {
  if ((ev.ctrlKey || ev.metaKey) && !ev.altKey && !ev.shiftKey && ev.key.toLowerCase() === "k" && shell) {
    ev.preventDefault();
    shell.find();
  }
  const m = ev.key === "Escape" && document.querySelector("details.menu[open]");
  if (m) { m.open = false; m.querySelector("summary").focus(); }
});

boot();
