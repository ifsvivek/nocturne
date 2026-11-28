import { h, clear, act, confirm, dialog, field, select, sw, when, dateOnly } from "../ui.js";
import { get, post, put, del, onEvent, moduleState } from "../api.js";
import { ROUTES } from "../modules.js";

// Other Jellyfin and NOCTURNE servers: the sources this server reads from (add, sign in, check, switch, remove), and the ones discovery finds on the network.
const KIND = { jellyfin: "Jellyfin", nocturne: "NOCTURNE" };
const METHOD = { password: "password", quick_connect: "Quick Connect", api_key: "API key", imported: "imported from the app" };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const sameUrl = (a, b) => (a || "").replace(/\/+$/, "").toLowerCase() === (b || "").replace(/\/+$/, "").toLowerCase();

function stateOf(s) {
  const x = s.health || {};
  if (!s.enabled) return ["Off", ""];
  if (!s.signed_in) return ["Signed out", "warn"];
  if (!x.checked) return ["Not checked yet", ""];
  if (!x.reachable) return ["Unreachable", "danger"];
  if (!x.signed_in) return ["Sign-in expired", "warn"];
  return ["Ready", "accent"];
}

/** Add a server (`preset`: a server discovery found), or sign `src` in again. Resolves truthy once saved. */
function signInDialog(src, preset) {
  const again = !!src;
  const kind = select("kind", Object.entries(KIND), src?.kind || preset?.kind || "jellyfin");
  kind.disabled = again;
  const url = h("input", { type: "url", name: "url", required: true, value: src?.url || preset?.address || "", placeholder: "http://192.168.1.10:8096", spellcheck: "false", disabled: again });
  const label = h("input", { type: "text", name: "label", value: preset?.name || "", placeholder: "the server's own name" });
  const userPw = h("input", { type: "text", name: "username", autocomplete: "off", spellcheck: "false", value: src?.user_name || "" });
  const pass = h("input", { type: "password", name: "password", autocomplete: "new-password" });
  const userKey = h("input", { type: "text", name: "key_user", autocomplete: "off", spellcheck: "false", value: src?.user_name || "" });
  const key = h("input", { type: "password", name: "api_key", autocomplete: "off" });
  const code = h("p.qc-code", { "aria-live": "polite" });
  const wait = h("p.muted", "Press Show code. Then approve the code in a Jellyfin app that is already signed in to this server (its Quick Connect page under Settings).");
  const panes = {
    password: h("div.form-grid", field("User name", userPw), field("Password", pass)),
    quick_connect: h("div.stack", wait, code),
    api_key: h("div.form-grid", field("API key", key), field("User name", userKey, "Jellyfin: the user this key acts for")),
  };
  const required = { password: [userPw, pass], quick_connect: [], api_key: [key] };
  const bar = h("div.tabs", { role: "tablist", "aria-label": "Sign-in method" });
  const go = h("span");
  let method = "password";
  function pick(m) {
    method = m;
    for (const [k, p] of Object.entries(panes)) p.classList.toggle("hidden", k !== m);
    for (const b of bar.children) b.setAttribute("aria-selected", b.dataset.m === m ? "true" : "false");
    for (const i of [userPw, pass, key]) i.required = required[m].includes(i);
    go.textContent = m === "quick_connect" ? "Show code" : "Sign in";
  }
  function tabsFor() {
    const qc = kind.value === "jellyfin";
    clear(bar, Object.entries({ password: "Password", quick_connect: "Quick Connect", api_key: "API key" })
      .filter(([m]) => qc || m !== "quick_connect")
      .map(([m, l]) => h("button", { type: "button", role: "tab", "data-m": m, on: { click: () => pick(m) } }, l)));
    pick(!qc && method === "quick_connect" ? "password" : method);
  }
  kind.addEventListener("change", tabsFor);
  tabsFor();
  const body = [h("div.form-grid",
    field("Kind", kind), field("Name shown here", label, "Optional"),
    h("div.full", field("Address", url, again ? null : "With the port, as you open it in a browser"))),
  bar, ...Object.values(panes)];
  return dialog(again ? `Sign in to ${src.label} again` : "Add a server", body,
    [{ label: "Cancel", value: "cancel" }, { label: go, value: "go", primary: true }], {
      onSubmit: async () => {
        const base = { kind: kind.value, url: url.value.trim(), label: label.value.trim() || undefined };
        if (method === "quick_connect") {
          const q = await post(ROUTES.sources.quickconnect, { url: again ? src.url : base.url });
          code.textContent = q.code;
          wait.textContent = "Approve this code in a Jellyfin app signed in to that server. Waiting for approval…";
          // Ask every 3 s until approved, or until the dialog is closed.
          while (code.isConnected) {
            await sleep(3000);
            if (!code.isConnected) return false;
            const r = await post(ROUTES.sources.quickconnectComplete, { url: base.url, secret: q.secret, label: base.label, id: src?.id });
            if (!r || !r.pending) return true;
          }
          return false;
        }
        const b = method === "password"
          ? { ...base, username: userPw.value.trim(), password: pass.value }
          : { ...base, username: userKey.value.trim(), api_key: key.value.trim() };
        await post(again ? ROUTES.sources.signin(src.id) : ROUTES.sources.list, b);
        return true;
      },
    });
}

function sourceRow(s, reload) {
  const [state, cls] = stateOf(s);
  const x = s.health || {};
  const toggle = sw(`source-${s.id}`, s.enabled, s.enabled ? "On" : "Off");
  const input = toggle.querySelector("input");
  input.setAttribute("aria-label", `${s.label} on or off`);
  input.addEventListener("change", () => act(input, async () => {
    await put(ROUTES.sources.one(s.id), { enabled: input.checked });
    reload();
  }));
  const check = h("button.btn.small", { type: "button" }, "Check");
  check.addEventListener("click", () => act(check, async () => {
    await post(ROUTES.sources.check(s.id));
    reload();
  }, "Checked"));
  const again = h("button.btn.small", { type: "button" }, "Sign in again");
  again.addEventListener("click", async () => { if (await signInDialog(s)) reload(); });
  const rm = h("button.btn.small.danger", { type: "button" }, "Remove");
  rm.addEventListener("click", async () => {
    if (!(await confirm("Remove server", `Remove ${s.label}? Its sign-in is forgotten here; nothing changes on the server itself.`, "Remove"))) return;
    await act(rm, () => del(ROUTES.sources.one(s.id)), "Server removed");
    reload();
  });
  const who = [s.user_name, s.sign_in ? `signed in with ${METHOD[s.sign_in] || s.sign_in}` : null,
    s.added ? `added ${dateOnly(s.added)}` : null, x.checked ? `checked ${when(x.checked)}` : null].filter(Boolean).join(" · ");
  return h("li",
    h("div.main",
      h("div.row", h("strong", s.label), h("span.badge", KIND[s.kind] || s.kind), h("span.badge", { class: cls }, state)),
      h("div.url.muted", s.url),
      who ? h("div.muted.small", who) : null,
      x.error ? h("div.danger-text.small", x.error) : null),
    h("div.row", toggle, check, again, rm));
}

function offNote(what) {
  return h("p.muted", `${what} is switched off. Turn it on in `, h("a", { href: "/settings", "data-link": true }, "Settings"), ".");
}

export async function render(view) {
  view.title("Servers");
  const add = h("button.btn.primary", { type: "button" }, "Add server");
  view.actions.append(add);
  const sourcesCard = h("section.card");
  const foundCard = h("section.card");
  let sources = [];
  let found = null;

  async function loadSources() {
    const on = moduleState("sources")?.running;
    add.disabled = !on;
    const head = h("div.row", h("h3", "Sources"), h("span.spacer"));
    if (!on) {
      sources = [];
      clear(sourcesCard, head, offNote("The sources module"));
      return;
    }
    sources = await get(ROUTES.sources.list);
    clear(sourcesCard, head, sources.length
      ? h("ul.list", sources.map((s) => sourceRow(s, () => loadSources().then(paintFound).catch(() => {}))))
      : h("p.muted", "No servers yet. Add one, or pick one found on your network."));
  }

  function paintFound() {
    const scan = h("button.btn.small", { type: "button", disabled: found === null }, "Scan again");
    scan.addEventListener("click", () => scanNetwork().catch(() => {}));
    const head = h("div.row", h("h3", "Found on this network"), h("span.spacer"), moduleState("discovery")?.running ? scan : null);
    if (!moduleState("discovery")?.running) return clear(foundCard, head, offNote("Discovery"));
    if (found === null) return clear(foundCard, head, h("p.muted", { role: "status", "aria-busy": "true" }, h("span.spinner", { "aria-hidden": "true" }), " Scanning the network…"));
    if (!found.length) return clear(foundCard, head, h("p.muted", "No Jellyfin or NOCTURNE server answered. Servers on another network can still be added by address."));
    const canAdd = moduleState("sources")?.running;
    clear(foundCard, head, h("ul.list", found.map((f) => {
      const known = sources.some((s) => sameUrl(s.url, f.address));
      const btn = h("button.btn.small", { type: "button", disabled: known || !canAdd }, known ? "Added" : "Add");
      btn.addEventListener("click", async () => { if (await signInDialog(null, f)) await loadSources().then(paintFound); });
      return h("li",
        h("div.main", h("div.row", h("strong", f.name || f.address), h("span.badge", KIND[f.kind] || f.kind)), h("div.url.muted", f.address)),
        btn);
    })));
  }

  async function scanNetwork() {
    found = null;
    paintFound();
    if (!moduleState("discovery")?.running) return;
    try {
      found = await get(ROUTES.discovery.list);
    } catch {
      found = [];
    }
    paintFound();
  }

  add.addEventListener("click", async () => { if (await signInDialog(null)) await loadSources().then(paintFound); });
  clear(view.body,
    h("p.muted", "Jellyfin servers and other NOCTURNE servers this server reads from, and the ones discovery sees on your network."),
    h("div.stack", sourcesCard, foundCard));
  await loadSources();
  scanNetwork().catch(() => {});

  const refresh = (m) => {
    const name = m && (m.name || m.module);
    if (name === "sources") loadSources().then(paintFound).catch(() => {});
    if (name === "discovery" && m.running !== undefined) scanNetwork().catch(() => {});
  };
  const offs = [onEvent("health", refresh), onEvent("module", refresh)];
  return () => offs.forEach((f) => f());
}
