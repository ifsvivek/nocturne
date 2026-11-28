import { h, clear, act, duration, confirm, table } from "../ui.js";
import { get, put, post, onEvent } from "../api.js";
import { ROUTES, modules, moduleCard, generic } from "../modules.js";

const BINDING = { local: "This computer only", lan: "Home network (HTTP)", remote: "Internet (HTTPS)" };
export const SOURCE_STATE = { ready: ["Ready", "accent"], signed_out: ["Signed out", "warn"], keyring_locked: ["Keyring locked", "warn"], local: ["Local folders", ""] };

/** The gateway's status (`nocturne_core::gateway::Status`); anything else falls back to the generic view. */
function gatewayView(g) {
  if (!g || typeof g !== "object" || !("address" in g)) return generic(g);
  return h("div.stack",
    g.error ? h("div.error-box", { role: "alert" }, g.error) : null,
    h("p", h("span.secret", g.address)),
    (g.addresses || []).length > 1 ? h("div", h("div.muted.small", "Also reachable at"),
      h("ul.plain", g.addresses.slice(1).map((a) => h("li.url", a)))) : null,
    h("dl.kv",
      h("dt", "Reachable from"), h("dd", BINDING[g.binding] || g.binding),
      h("dt", "Encryption"), h("dd", g.tls ? "HTTPS" : "none (HTTP)"),
      h("dt", "Listening"), h("dd.mono", (g.listening || []).join(", ") || "–"),
      h("dt", "User"), h("dd", g.user_name),
      h("dt", "Signed-in devices"), h("dd", g.devices),
      h("dt", "Uptime"), h("dd", duration(g.uptime_secs))),
    g.password_unseen ? h("p.note", "The first-start password has not been revealed yet: open Settings > Gateway in the desktop app.") : null,
    (g.pending_codes || []).length ? h("div", h("h3", "Quick Connect codes waiting"),
      h("ul.plain", g.pending_codes.map((c) => h("li", h("span.mono", c.code), " · ", c.device)))) : null,
    Array.isArray(g.sources) ? h("div.stack", h("h3", "Sources"), table(["Source", "State"], g.sources.map((s) => {
      const [l, c] = SOURCE_STATE[s.state] || [s.state, ""];
      return h("tr", h("td", s.label), h("td", h("span.badge", { class: c }, l)));
    }), "No sources.")) : null);
}

const TUNNEL_STATE = { connected: ["Connected", "ok-text"], starting: ["Starting", "warn-text"], restarting: ["Restarting", "warn-text"], stopped: ["Stopped", "warn-text"] };
const PROXY_SECTION = { http: "the dashboard and API", gateway: "the gateway" };

/** Behind cloudflared every visitor comes from 127.0.0.1: offer to trust it so sign-in limits count per visitor. */
function proxyHint(missing, reload) {
  if (!missing || !missing.length) return null;
  const apply = h("button.btn.small.primary", { type: "button" }, "Trust cloudflared");
  apply.addEventListener("click", () => act(apply, async () => {
    const cfg = await get("/config");
    for (const s of missing) cfg[s] = { ...(cfg[s] || {}), trusted_proxy: "127.0.0.1" };
    await put("/config", cfg);
    reload();
  }, "cloudflared is now the trusted proxy"));
  return h("div.note.stack",
    h("p", `Every tunnel visitor reaches ${missing.map((s) => PROXY_SECTION[s] || s).join(" and ")} from 127.0.0.1, so they share one sign-in limit: one visitor's wrong guesses can lock everyone out for ten minutes. Set the trusted proxy to 127.0.0.1 so the visitor's own address counts.`),
    h("div.row", apply));
}

function tunnelView(t, reload) {
  if (!t || typeof t !== "object" || !("state" in t)) return generic(t);
  const [label, cls] = TUNNEL_STATE[t.state] || [t.state, ""];
  return h("div.stack",
    h("dl.kv",
      h("dt", "Cloudflare tunnel"), h("dd", h("span", { class: cls }, label)),
      h("dt", "Kind"), h("dd", t.mode === "quick" ? "Quick (a temporary trycloudflare.com address)" : "Your named tunnel"),
      t.url ? [h("dt", "Public address"), h("dd.wrap-any", h("a", { href: t.url, rel: "noreferrer", target: "_blank" }, t.url))] : null,
      t.mode !== "quick" ? [h("dt", "Token"), h("dd", t.token_set ? "Stored in the keyring" : "Not set")] : null,
      (t.targets || []).length && t.mode !== "quick" ? [h("dt", "Point hostnames at"), h("dd", h("ul.plain", t.targets.map((x) => h("li.mono", x))))] : null,
      t.restarts ? [h("dt", "Restarts"), h("dd", t.restarts)] : null,
      t.error ? [h("dt", "Error"), h("dd.danger-text", t.error)] : null),
    proxyHint(t.trusted_proxy_missing, reload));
}

export async function render(view) {
  view.title("Gateway & remote");
  const restart = h("button.btn", { type: "button" }, "Restart gateway");
  view.actions.append(restart);
  restart.addEventListener("click", async () => {
    if (!(await confirm("Restart the gateway", "Connected clients reconnect after a moment.", "Restart", false))) return;
    await act(restart, () => post(ROUTES.gateway.restart), "Gateway restarting");
    setTimeout(() => load().catch(() => {}), 1500);
  });

  async function load() {
    const mods = await modules();
    restart.disabled = !mods.get("gateway")?.running;
    restart.title = restart.disabled ? "The gateway is off" : "";
    const reload = () => load().catch(() => {});
    const [gw, tunnel] = await Promise.all([
      moduleCard(mods, "gateway", "Gateway", ROUTES.gateway.status, gatewayView),
      moduleCard(mods, "tunnel", "Remote access (Cloudflare tunnel)", ROUTES.tunnel.status, (t) => tunnelView(t, reload)),
    ]);
    clear(view.body,
      h("p.muted", "The gateway gives every Jellyfin client one address over all your sources. Remote access publishes it outside your network."),
      h("div.cards", gw, tunnel));
  }
  await load();
  const refresh = (m) => { if (!m || ["gateway", "tunnel"].includes(m.name || m.module)) load().catch(() => {}); };
  const offs = [onEvent("health", refresh), onEvent("module", refresh)];
  return () => offs.forEach((f) => f());
}
