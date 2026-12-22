// Boot, sign-in/setup gate, shell and client-side router. The server answers index.html for unknown paths outside /api.
import { h, clear, toast } from "./ui.js";
import { get, post, api, token, setUnauthorizedHandler, connectEvents, disconnectEvents, onSocketState, onEvent, refreshModules, session, can, canAny, loadMe } from "./api.js";

// [href, label, what it needs]: a permission id, a list (any of them), or null (everyone signed in). Pages a user may not use are not listed.
const OVERVIEW = ["server.settings", "library.manage", "downloads.view", "tasks.run"];
const NAV = [
  [null, [
    ["/", "Dashboard", OVERVIEW],
    ["/library", "Library", "library.manage"],
    ["/calendar", "Calendar", "library.manage"],
    ["/queue", "Queue", "downloads.view"],
    ["/requests", "Requests", "requests.create"],
    ["/history", "History", "downloads.view"],
  ]],
  ["Setup", [
    ["/indexers", "Indexers", "indexers.manage"],
    ["/profiles", "Profiles", "profiles.manage"],
    ["/storage", "Storage", "storage.manage"],
    ["/gateway", "Gateway & remote", "gateway.manage"],
    ["/servers", "Servers", "sources.manage"],
  ]],
  ["Users & access", [
    ["/users", "Users", "users.manage"],
    ["/roles", "Roles", "users.manage"],
    ["/devices", "Devices", "devices.manage_all"],
    ["/activity", "Activity", "activity.view"],
  ]],
  ["System", [
    ["/settings", "Settings", "server.settings"],
    ["/tasks", "Scheduled tasks", "tasks.run"],
    ["/backup", "Backup & restore", "server.backup"],
    ["/logs", "Logs", "logs.view"],
    ["/notifications", "Notifications", "notifications.manage"],
    ["/info", "Server info", "server.settings"],
  ]],
  ["You", [
    ["/profile", "Profile", null],
    ["/apikeys", "API keys", "apikeys.own"],
  ]],
];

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
  return h("div.brand", h("span.mark", { "aria-hidden": "true" }), h("span", "NOCTURNE ", h("span.role", "SERVER")));
}

// Mode, accent and glass of this browser. js/look.js (loaded in the page head) stores the choice and keeps the pressed states.
const ACCENTS = ["Red", "Blue", "Violet", "Teal", "Green", "Amber", "Rose", "Graphite"];
function lookControls() {
  const b = (kind, label, value, opts = {}) => h("button", { type: "button", "data-look": kind, value, ...opts }, label);
  return h("details", h("summary", "Appearance"), h("div.look",
    h("div.look-modes", { role: "group", "aria-label": "Mode" }, ["System", "Light", "Dark"].map((m) => b("theme", m, m.toLowerCase()))),
    h("div.look-accents", { role: "group", "aria-label": "Accent colour" }, ACCENTS.map((a) => b("accent", "", a.toLowerCase(), { "data-accent": a.toLowerCase(), "aria-label": a, title: a }))),
    b("glass", "Glass", "toggle", { class: "look-glass" })));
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
    clear(app, h("div.auth", h("div.card", brand(), h("p.error-box", e.message), h("button.btn", { on: { click: boot } }, "Try again"))));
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
  // The one-time setup code: `nocturne-server open` puts it in the link.
  const code = setup ? h("input", { type: "text", name: "code", autocomplete: "off", required: true, spellcheck: "false", value: new URLSearchParams(location.search).get("code") || "" }) : null;
  const btn = h("button.btn.primary", { type: "submit" }, setup ? "Create admin account" : "Sign in");
  const form = h("form", { on: { submit: async (ev) => {
    ev.preventDefault();
    err.classList.add("hidden");
    if (setup && pass.value !== pass2.value) {
      err.textContent = "The passwords do not match.";
      err.classList.remove("hidden");
      return;
    }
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
  const btn = h("button.btn.primary", { type: "submit" }, "Create my account");
  const form = h("form", { on: { submit: async (ev) => {
    ev.preventDefault();
    err.classList.add("hidden");
    if (pass.value !== pass2.value) {
      err.textContent = "The passwords do not match.";
      err.classList.remove("hidden");
      return;
    }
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
  onSocketState((up) => {
    live.className = up ? "dot on" : "dot bad";
    liveText.textContent = up ? "Live" : "Offline";
  });
  const nav = h("nav.nav", { "aria-label": "Main" },
    brand(),
    NAV.map(([group, items]) => {
      const mine = items.filter(([, , need]) => allowed(need));
      if (!mine.length) return null;
      return [
        group ? h("div.group", group) : null,
        h("ul", mine.map(([href, label]) => h("li", h("a", { href, "data-link": true }, label)))),
      ];
    }),
    h("div.foot", lookControls(), live, liveText, h("span.spacer"),
      h("a.small.wrap-any", { href: "/profile", "data-link": true, title: "Your profile" }, session.me.name),
      h("button.btn.small", { type: "button", on: { click: signOut } }, "Sign out")));
  const main = h("main#main", { tabindex: "-1" });
  shell = { el: h("div.shell", nav, main), nav, main };
  shell.el.addEventListener("click", (ev) => {
    if (ev.target === shell.el && shell.el.classList.contains("nav-open")) shell.el.classList.remove("nav-open");
  });
  clear(app, shell.el);
  document.dispatchEvent(new Event("look"));
  onEvent("health", (m) => {
    if (m && m.error) toast(`${m.name}: ${m.error}`, true);
  });
}

async function signOut() {
  try { await post("/auth/logout"); } catch { /* the token is dropped either way */ }
  token.clear();
  disconnectEvents();
  shell = null;
  history.replaceState(null, "", "/");
  authScreen(false);
}

function menuButton() {
  return h("button.btn.icon.menu-btn", {
    type: "button", "aria-label": "Menu",
    on: { click: () => shell.el.classList.toggle("nav-open") },
  }, "☰");
}

async function route() {
  if (!shell) return;
  if (cleanup) { try { cleanup(); } catch { /* ignore */ } cleanup = null; }
  shell.el.classList.remove("nav-open");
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
  for (const a of shell.nav.querySelectorAll("a[data-link]")) {
    const href = a.getAttribute("href");
    const on = href === "/" ? path === "/" : path === href || path.startsWith(`${href}/`);
    if (on) a.setAttribute("aria-current", "page");
    else a.removeAttribute("aria-current");
  }
  const title = h("h1");
  const actions = h("div.row");
  const head = h("header.page-head", menuButton(), title, h("span.spacer"), actions);
  const body = h("div.page-body");
  clear(shell.main, head, body);
  const view = {
    body, actions,
    title(t) { title.textContent = t; document.title = `${t} · NOCTURNE`; },
    navigate,
  };
  if (!page) {
    view.title("Not found");
    body.append(h("div.empty", "There is no page here. ", h("a", { href: "/", "data-link": true }, "Go to the dashboard")));
    return;
  }
  view.title("");
  body.append(h("p.muted", "Loading…"));
  try {
    const mod = await import(`./pages/${page}.js`);
    clear(body);
    const r = await mod.render(view, ...params);
    if (typeof r === "function") cleanup = r;
  } catch (e) {
    if (e.status === 401) return;
    const settings = h("a", { href: "/settings", "data-link": true }, "Settings");
    if (e.status === 403) clear(body, h("div.empty", "Your role does not include this page. Ask an administrator if you need it. ", h("a", { href: "/profile", "data-link": true }, "Go to your profile")));
    else if (e.status === 503) clear(body, h("div.empty", "This module is switched off. Turn it on in ", settings, "."));
    else if (e.status === 404) clear(body, h("div.empty", "Not available: this server does not include this module yet, or the item is gone. Modules are listed in ", settings, "."));
    else clear(body, h("div.error-box", { role: "alert" }, e.message || String(e)));
  }
  if (routed) shell.main.focus({ preventScroll: true });
  routed = true;
}

document.addEventListener("click", (ev) => {
  const a = ev.target.closest && ev.target.closest("a[data-link]");
  if (!a || ev.ctrlKey || ev.metaKey || ev.shiftKey || ev.button !== 0) return;
  ev.preventDefault();
  navigate(a.getAttribute("href"));
});
window.addEventListener("popstate", route);
document.addEventListener("keydown", (ev) => {
  if (ev.key === "Escape" && shell && shell.el.classList.contains("nav-open")) shell.el.classList.remove("nav-open");
});

boot();
