// Dashboard screenshots: node dash.mjs OUT_DIR   (env: URL, TOKEN_FILE, PW=path to playwright index.mjs, CHROME=headless shell binary)
// Needs a throwaway nocturne-server (scripts/capture/server.sh) that already has a user; the token is read from TOKEN_FILE.
import fs from "fs";
const { chromium } = await import(process.env.PW);
const U = process.env.URL || "http://127.0.0.1:18760", tok = fs.readFileSync(process.env.TOKEN_FILE, "utf8").trim();
const out = process.argv[2]; fs.mkdirSync(out, { recursive: true });
const b = await chromium.launch({ executablePath: process.env.CHROME });
// name, viewport, theme, path, optional action
const SHOTS = [
  ["home", 1440, 1500, "dark", "/"], ["library", 1440, 900, "dark", "/library"], ["title", 1440, 900, "dark", "/library/1"],
  ["queue", 1440, 900, "dark", "/queue"], ["calendar", 1440, 900, "dark", "/calendar"], ["requests", 1440, 900, "dark", "/requests"],
  ["users", 1440, 900, "dark", "/users"], ["roles", 1440, 900, "dark", "/roles"], ["settings", 1440, 900, "dark", "/settings"],
  ["palette", 1440, 900, "dark", "/", async (p) => { await p.keyboard.press("Control+k"); await p.waitForTimeout(300); await p.keyboard.type("lan", { delay: 40 }); await p.waitForTimeout(1800); }],
  ["home-light", 1440, 1500, "light", "/"], ["home-phone", 390, 844, "dark", "/"],
];
// The fake engine finishes a download within a poll or two and has no air dates, so the Queue and Calendar answers are made up here (invented titles, valid shapes).
const ids = Object.fromEntries((await (await fetch(U + "/api/v1/library/titles", { headers: { authorization: "Bearer " + tok } })).json()).map((t) => [t.name, t.id]));
const day = (n) => { const d = new Date(Date.now() + n * 864e5); return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`; };
const grab = (id, name, state, rel, done, size, down, eta, extra = {}) => ({ grab: { id, title: ids[name], state, release: { title: rel }, ...extra }, title_name: name, status: { state: state === "seeding" ? "seeding" : "downloading", done, size, down_rate: down, up_rate: state === "seeding" ? 220000 : 0, eta_secs: eta } });
const FAKE = {
  "/library/queue": [
    grab(1, "Glass Orchard", "downloading", "Glass.Orchard.2026.1080p.WEB-DL.DDP5.1.x264-DEMO", 1.9e9, 3.1e9, 6.4e6, 190),
    grab(2, "Winter Signal", "downloading", "Winter.Signal.2026.2160p.WEB-DL.x265-DEMO", 3.4e9, 11.8e9, 9.1e6, 920),
    grab(3, "The Long Thaw", "seeding", "The.Long.Thaw.2026.1080p.BluRay.x264-DEMO", 4.2e9, 4.2e9, 0, null),
  ],
  "/requests": [
    ["Echo Parade", "movie", 2026, "available", 1], ["Paper Lanterns", "movie", 2025, "available", 2], ["Salt and Sparrow", "movie", 2025, "approved", 3], ["Glass Orchard", "movie", 2026, "pending", 4], ["The Ashen Coast", "series", 2020, "pending", 5],
  ].map(([name, kind, year, status, id]) => ({ id, kind, name, year, ids: {}, seasons: kind === "series" ? [3] : [], requested_by: ["odessa", "jonas", "demo", "teo", "wren"][id - 1], user: id, created: Math.floor(Date.now() / 1000) - id * 5400, status, title: ids[name] })),
  "/library/calendar": [
    ["The Ashen Coast", "series", 2, 5, "Tidewrack", day(-20), true], ["The Ashen Coast", "series", 2, 6, "The Ledger Opens", day(-13), true], ["Signal Garden", "series", 1, 4, "Photosynthesis", day(-19), true], ["Signal Garden", "series", 1, 5, "Harvest Moon", day(-12), true],
    ["Hollow Meridian", "movie", null, null, "Hollow Meridian", day(-16), true], ["Velvet Cartography", "movie", null, null, "Velvet Cartography", day(-9), true], ["Ember Tide", "movie", null, null, "Ember Tide", day(-6), true],
    ["The Ashen Coast", "series", 3, 1, "The Lighthouse Keeps", day(-2), true], ["The Ashen Coast", "series", 3, 2, "Low Water", day(5), false], ["The Ashen Coast", "series", 3, 3, "Salt in the Ledger", day(12), false],
    ["Signal Garden", "series", 2, 1, "Static Bloom", day(1), false], ["Signal Garden", "series", 2, 2, "Receiver", day(8), false],
    ["Glass Orchard", "movie", null, null, "Glass Orchard", day(2), false], ["Winter Signal", "movie", null, null, "Winter Signal", day(6), false], ["Salt and Sparrow", "movie", null, null, "Salt and Sparrow", day(11), false], ["The Long Thaw", "movie", null, null, "The Long Thaw", day(16), false],
  ].map(([n, kind, season, episode, name, air_date, file]) => ({ title: ids[n], title_name: n, kind, unit: { id: 1, name, season, episode, air_date, file: file ? { path: "x" } : null } })),
};
for (const [name, w, h, theme, path, act] of SHOTS) {
  const ctx = await b.newContext({ viewport: { width: w, height: h }, colorScheme: theme, reducedMotion: "reduce" });
  await ctx.addInitScript(([t, m]) => { localStorage.setItem("nocturne.token", t); localStorage.setItem("nocturne.theme", m); localStorage.setItem("nocturne.accent", "red"); localStorage.setItem("nocturne.glass", "on"); }, [tok, theme]);
  const p = await ctx.newPage();
  p.on("console", (m) => { if (m.type() === "error") console.log(name, m.text()); });
  await p.route(/\/api\/v1\/(library\/(queue|calendar)|requests)(\?.*)?$/, (r) => { const k = new URL(r.request().url()).pathname.replace("/api/v1", ""); return FAKE[k] && r.request().method() === "GET" && ["queue", "calendar", "requests"].some((x) => path.includes(x)) ? r.fulfill({ json: FAKE[k] }) : r.continue(); });
  await p.goto(U + path); await p.waitForTimeout(path === "/" || path.startsWith("/library") ? 5000 : 2500);
  if (act) await act(p);
  await p.screenshot({ path: `${out}/${name}.png` });
  await ctx.close();
}
await b.close();
