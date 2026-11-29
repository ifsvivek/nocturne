// The activity log with filters: kind, user, period, text.
import { h, clear, select } from "../ui.js";
import { get } from "../api.js";
import { activityTable, activityKinds } from "./user.js";

export async function render(view) {
  view.title("Activity");
  const kind = select("kind", [["", "Everything"], ["signin,signin_failed", "Sign-ins"], ["signin_failed", "Failed sign-ins"], ["playback_start,playback_stop", "Playback"], ["download", "Downloads"], ["request", "Requests"], ["settings,user,role,device,invite,notification,backup,task", "Changes"], ...Object.entries(activityKinds)], "");
  const actor = h("input", { type: "search", placeholder: "User", "aria-label": "User" });
  const q = h("input", { type: "search", placeholder: "Search text", "aria-label": "Search text" });
  const since = select("since", [["", "Any time"], [86400, "Last 24 hours"], [604800, "Last 7 days"], [2592000, "Last 30 days"]], "");
  const refresh = h("button.btn", { type: "button" }, "Refresh");
  view.actions.append(refresh);
  const box = h("div");
  async function load() {
    const p = new URLSearchParams({ limit: "300" });
    if (kind.value) p.set("kind", kind.value);
    if (actor.value.trim()) p.set("actor", actor.value.trim());
    if (q.value.trim()) p.set("q", q.value.trim());
    if (since.value) p.set("since", String(Math.floor(Date.now() / 1000) - Number(since.value)));
    clear(box, activityTable(await get(`/activity?${p}`), true, "Nothing matches. Sign-ins, playback, downloads, requests and changes appear here as they happen."));
  }
  let t = null;
  const later = () => { clearTimeout(t); t = setTimeout(load, 300); };
  for (const el of [kind, since]) el.addEventListener("change", load);
  for (const el of [actor, q]) el.addEventListener("input", later);
  refresh.addEventListener("click", load);
  clear(view.body, h("div.toolbar", kind, since, actor, q), box);
  await load();
  return () => clearTimeout(t);
}
