// Backup & restore: download the whole server as one file; restore one (owners only).
import { h, clear, act, confirm, toast } from "../ui.js";
import { api, download, session } from "../api.js";

export async function render(view) {
  view.title("Backup & restore");
  const save = h("button.btn.primary", { type: "button" }, "Download backup");
  save.addEventListener("click", () => act(save, () => download("/backup", "nocturne-backup.json"), "Backup downloaded"));

  const file = h("input.hidden", { type: "file", accept: "application/json,.json" });
  const restore = h("button.btn.danger", { type: "button", disabled: !session.me.owner }, "Restore from a file…");
  restore.addEventListener("click", () => file.click());
  file.addEventListener("change", async () => {
    const f = file.files[0];
    file.value = "";
    if (!f) return;
    let doc;
    try { doc = JSON.parse(await f.text()); } catch { toast("That file is not a NOCTURNE backup.", true); return; }
    const made = doc.created ? new Date(doc.created * 1000).toLocaleString() : "an unknown date";
    if (!(await confirm("Restore backup", `Replace everything on this server with the backup from ${made} (NOCTURNE ${doc.server_version || "?"})? Users, roles, settings, the library manager and the gateway's data are replaced; everyone, you included, signs in again with the backup's accounts.`, "Restore"))) return;
    if (await act(restore, () => api("POST", "/backup/restore", doc), "Backup restored. Sign in again.")) {
      setTimeout(() => location.assign("/"), 1200);
    }
  });

  clear(view.body,
    h("section.card.stack", h("h3", "Back up"),
      h("p", "One file with the server's settings, users and roles, the library manager (folders, profiles, indexers, titles, history, requests), sources, storage, notifications, the activity log and the gateway's ids and watched state."),
      h("p.muted", "Not in it: sign-in sessions, API keys and invites, and secrets kept in the keyring (source sign-ins, indexer keys, the tunnel token, notification addresses); enter those again after a restore. It does contain the users' password hashes, so keep the file private."),
      h("div.row", save)),
    h("section.card.stack", h("h3", "Restore"),
      h("p", "Restoring replaces this server's state with the file's. To move to a new machine, choose Restore a backup instead on its first-run screen."),
      session.me.owner ? null : h("p.note", "Only an owner can restore."),
      h("div.row", restore), file));
}
