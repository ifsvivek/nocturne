// REST client for /api/v1 (docs/api/openapi.yaml) and the events WebSocket.

const KEY = "nocturne.token";
export const token = {
  get: () => localStorage.getItem(KEY),
  set: (t) => localStorage.setItem(KEY, t),
  clear: () => localStorage.removeItem(KEY),
};

export class ApiError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
}

let onUnauthorized = () => {};
export function setUnauthorizedHandler(fn) { onUnauthorized = fn; }

// Module states from /status, kept current by health events: a route of a module that is not running answers 503 here, without a request (and without a console error).
const mods = new Map();
export function setModules(list) {
  for (const m of list || []) mods.set(m.name, m);
}
export const moduleState = (name) => mods.get(name);
export async function refreshModules() {
  const s = await api("GET", "/status");
  setModules(s.modules);
  return s;
}

export async function api(method, path, body, meta) {
  const mod = mods.get(path.split(/[/?]/)[1]);
  if (mod && !mod.running) throw new ApiError(503, "That module is switched off.");
  const headers = { Accept: "application/json" };
  const t = token.get();
  if (t) headers.Authorization = `Bearer ${t}`;
  if (body !== undefined) headers["Content-Type"] = "application/json";
  let r;
  try {
    r = await fetch(`/api/v1${path}`, { method, headers, body: body === undefined ? undefined : JSON.stringify(body) });
  } catch {
    throw new ApiError(0, "The server cannot be reached.");
  }
  const text = await r.text();
  let data = null;
  if (text) {
    try { data = JSON.parse(text); } catch { data = text; }
  }
  if (!r.ok) {
    const msg = (data && data.error) || {
      401: "Please sign in again.",
      403: "Not allowed.",
      404: "Not found.",
      503: "That module is switched off.",
    }[r.status] || `Request failed (${r.status}).`;
    if (r.status === 401 && !path.startsWith("/auth/login") && !path.startsWith("/setup")) onUnauthorized();
    throw new ApiError(r.status, msg);
  }
  if (meta) meta.total = Number(r.headers.get("x-total-count")) || undefined;
  if (path === "/status" && data && data.modules) setModules(data.modules);
  // Modules start and stop during PUT /config; know their states before the next page asks.
  if (method === "PUT" && path === "/config") await refreshModules().catch(() => {});
  return data;
}

// A picture needs the bearer token, which an <img src> cannot send: fetch it and hand back a data: URL (the CSP allows img-src data:). Misses are remembered too.
const pics = new Map();
const PICS_MAX = 400;
export function picture(path) {
  // A poster wall of thousands must not keep every picture as a data: URL in memory: the oldest answers are dropped (asked again if they are needed).
  if (pics.size > PICS_MAX) for (const k of [...pics.keys()].slice(0, PICS_MAX / 4)) pics.delete(k);
  if (!pics.has(path)) {
    const t = token.get();
    pics.set(path, fetch(`/api/v1${path}`, { headers: t ? { Authorization: `Bearer ${t}` } : {} })
      .then((r) => (r.ok ? r.blob() : null))
      .then((b) => b && new Promise((ok, no) => {
        const f = new FileReader();
        f.onload = () => ok(f.result);
        f.onerror = no;
        f.readAsDataURL(b);
      }))
      .catch(() => null));
  }
  return pics.get(path);
}

export const get = (p) => api("GET", p);
/** GET of a list that is cut into pages: the items and how many there are in all (the `x-total-count` header). */
export async function getPage(p) {
  const meta = {};
  const items = await api("GET", p, undefined, meta);
  return { items, total: meta.total ?? items.length };
}
export const post = (p, b) => api("POST", p, b);
export const put = (p, b) => api("PUT", p, b);
export const del = (p) => api("DELETE", p);

/** GET that resolves to `fallback` instead of failing when a module is off (503), a route is missing (404) or the user may not read it (403). */
export async function getOr(p, fallback) {
  try { return await get(p); } catch (e) {
    if (e.status === 503 || e.status === 404 || e.status === 403) return fallback;
    throw e;
  }
}

// The signed-in user (GET /auth/me): name, roles, permissions. Pages and the navigation ask `can("users.manage")`.
export const session = { me: null };
export const can = (perm) => !!session.me && session.me.permissions.includes(perm);
export const canAny = (perms) => perms.some(can);
export async function loadMe() {
  session.me = await get("/auth/me");
  return session.me;
}

/** Download a GET response as a file (the backup). */
export async function download(path, fallbackName) {
  const t = token.get();
  const r = await fetch(`/api/v1${path}`, { headers: t ? { Authorization: `Bearer ${t}` } : {} });
  if (!r.ok) {
    let msg = `Request failed (${r.status}).`;
    try { msg = (await r.json()).error || msg; } catch { /* not JSON */ }
    throw new ApiError(r.status, msg);
  }
  const cd = r.headers.get("content-disposition") || "";
  const name = (/filename="([^"]+)"/.exec(cd) || [])[1] || fallbackName;
  const url = URL.createObjectURL(await r.blob());
  const a = document.createElement("a");
  a.href = url;
  a.download = name;
  document.body.append(a);
  a.click();
  a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

/** GET that never throws for 404/503: `{state: "ok"|"off"|"missing", data}`. For module routes that may not exist in this server version. */
export async function probe(p) {
  try { return { state: "ok", data: await get(p) }; } catch (e) {
    if (e.status === 503) return { state: "off", data: null };
    if (e.status === 404) return { state: "missing", data: null };
    throw e;
  }
}

// Events: one socket for the whole app, reconnecting with backoff; listeners by event type ("*" for all).
const listeners = new Map();
let socket = null;
let retry = 1000;
let stateCb = () => {};
export function onEvent(type, fn) {
  if (!listeners.has(type)) listeners.set(type, new Set());
  listeners.get(type).add(fn);
  return () => listeners.get(type).delete(fn);
}
export function onSocketState(fn) { stateCb = fn; }

export function connectEvents() {
  const t = token.get();
  if (!t || socket) return;
  const proto = location.protocol === "https:" ? "wss:" : "ws:";
  const ws = new WebSocket(`${proto}//${location.host}/api/v1/events?token=${encodeURIComponent(t)}`);
  socket = ws;
  ws.addEventListener("open", () => { retry = 1000; stateCb(true); });
  ws.addEventListener("message", (m) => {
    let ev;
    try { ev = JSON.parse(m.data); } catch { return; }
    for (const key of [ev.type, "*"]) for (const fn of listeners.get(key) || []) fn(ev.data, ev);
  });
  ws.addEventListener("close", () => {
    stateCb(false);
    if (socket !== ws) return;
    socket = null;
    if (token.get()) setTimeout(connectEvents, retry);
    retry = Math.min(retry * 2, 30000);
  });
}
export function disconnectEvents() {
  const s = socket;
  socket = null;
  if (s) s.close();
}

onEvent("health", (m) => m && setModules([m]));
