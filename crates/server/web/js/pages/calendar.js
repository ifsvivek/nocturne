import { h, clear, art, empty, toast } from "../ui.js";
import { get } from "../api.js";
import { icon } from "../icons.js";

const pad = (n) => String(n).padStart(2, "0");
const ymd = (d) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;

function label(u) {
  if (u.kind === "series" && u.season !== null && u.season !== undefined) {
    return `${u.titleName} ${u.season}x${pad(u.episode ?? 0)}`;
  }
  return u.name === u.titleName ? u.name : `${u.titleName}: ${u.name}`;
}

export async function render(view) {
  view.title("Calendar");
  const now = new Date();
  let month = new Date(now.getFullYear(), now.getMonth(), 1);
  const heading = h("h2", { "aria-live": "polite" });
  const prev = h("button.round", { type: "button", "aria-label": "Previous month" }, icon("left"));
  const next = h("button.round", { type: "button", "aria-label": "Next month" }, icon("right"));
  const today = h("button.btn", { type: "button" }, "Today");
  const grid = h("div.cal");
  const agenda = h("div.agenda");
  prev.addEventListener("click", () => { month = new Date(month.getFullYear(), month.getMonth() - 1, 1); });
  next.addEventListener("click", () => { month = new Date(month.getFullYear(), month.getMonth() + 1, 1); });
  today.addEventListener("click", () => { month = new Date(now.getFullYear(), now.getMonth(), 1); });
  view.actions.append(prev, today, next);
  clear(view.body, h("div.toolbar", heading), grid, agenda);

  const ev = (u) => h("a.ev", {
    href: `/library/${u.title}`, "data-link": true, class: u.file ? "has" : "",
    title: `${label(u)}${u.file ? " (downloaded)" : ""}`,
  }, art(u.title, u.titleName), h("span.clip", label(u)), u.file ? h("span.sr-only", "downloaded") : null);

  let asked = 0;
  async function draw() {
    const mine = ++asked;
    heading.textContent = month.toLocaleDateString(undefined, { month: "long", year: "numeric" });
    const start = new Date(month);
    start.setDate(1 - ((month.getDay() + 6) % 7)); // weeks start on Monday
    const days = [];
    for (let i = 0; i < 42; i++) days.push(new Date(start.getFullYear(), start.getMonth(), start.getDate() + i));
    const byDay = new Map();
    for (const e of await get(`/library/calendar?from=${ymd(days[0])}&to=${ymd(days[41])}`)) {
      const u = { ...e.unit, titleName: e.title_name, kind: e.kind };
      if (!byDay.has(u.air_date)) byDay.set(u.air_date, []);
      byDay.get(u.air_date).push(u);
    }
    if (mine !== asked) return;
    const names = days.slice(0, 7).map((d) => h("div.dow", d.toLocaleDateString(undefined, { weekday: "short" })));
    const todayKey = ymd(now);
    clear(grid, names, days.map((d) => {
      const key = ymd(d);
      const items = byDay.get(key) || [];
      return h("div.day", { class: [d.getMonth() !== month.getMonth() ? "out" : "", key === todayKey ? "today" : ""].join(" ").trim() },
        h("span.n", d.getDate()), items.map(ev));
    }));
    // Narrow screens: a list of this month's days that have something.
    const inMonth = days.filter((d) => d.getMonth() === month.getMonth() && byDay.has(ymd(d)));
    clear(agenda, inMonth.length
      ? inMonth.map((d) => h("div.card.stack", { class: ymd(d) === todayKey ? "today" : "" }, h("h3", d.toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long" })), (byDay.get(ymd(d)) || []).map(ev)))
      : empty("Nothing airs or releases this month."));
  }
  for (const b of [prev, next, today]) b.addEventListener("click", () => draw().catch((e) => toast(e.message, true)));
  await draw();
}
