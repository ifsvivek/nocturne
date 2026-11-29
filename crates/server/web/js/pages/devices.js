// Every signed-in device of every user: dashboard sessions, API keys and Jellyfin apps, filterable, each one revocable.
import { h, clear, select } from "../ui.js";
import { get } from "../api.js";
import { deviceTable } from "./user.js";

export async function render(view) {
  view.title("Devices");
  const users = await get("/users").catch(() => []);
  const who = select("user", [["", "Every user"], ...users.map((u) => [u.id, u.name])], "");
  const kind = select("kind", [["", "Every kind"], ["session", "Dashboard / API sessions"], ["api_key", "API keys"], ["jellyfin", "Jellyfin apps"], ["jellyfin_key", "Jellyfin API keys"]], "");
  const box = h("div");
  async function load() {
    const list = await get(`/devices${who.value ? `?user=${who.value}` : ""}`);
    clear(box, deviceTable(list.filter((d) => !kind.value || d.kind === kind.value), load, true));
  }
  who.addEventListener("change", load);
  kind.addEventListener("change", load);
  clear(view.body,
    h("p.muted", "Everything signed in to this server. Signing out a Jellyfin app ends it at once; it can sign in again with its user's password or Quick Connect."),
    h("div.toolbar", who, kind), box);
  await load();
}
