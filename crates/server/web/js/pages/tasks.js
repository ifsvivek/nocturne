// Scheduled tasks: the library manager's jobs and the server's housekeeping, with last run, next run, last result and Run now.
import { h, clear, table, when, act, toast } from "../ui.js";
import { get, post, onEvent } from "../api.js";

export async function render(view) {
  view.title("Scheduled tasks");
  async function load() {
    const list = await get("/tasks");
    const rows = (group) => list.filter((t) => t.group === group).map((t) => {
      const run = h("button.btn.small", { type: "button", disabled: t.running || !t.available }, t.running ? "Running" : "Run now");
      run.addEventListener("click", async () => {
        const r = await act(run, () => post(`/tasks/${encodeURIComponent(t.id)}/run`));
        if (r) toast(r.result ? `${t.name}: ${r.result}` : `${t.name} started`);
        setTimeout(load, 800);
      });
      return h("tr",
        h("td", h("strong", t.name), h("br"), h("span.muted.small", t.description)),
        h("td.muted", t.running ? (t.progress ? `${t.progress[0]} of ${t.progress[1]}` : "now") : when(t.last_run)),
        h("td.muted.hide-narrow", t.next_run ? when(t.next_run) : "on demand"),
        h("td.wrap-any", t.last_result ? h("span", { class: /fail|error|cannot/i.test(t.last_result) ? "danger-text" : "muted" }, t.last_result) : h("span.faint", "–")),
        h("td.actions", run));
    });
    const lib = rows("Library manager");
    const libOn = list.some((t) => t.group === "Library manager" && t.available);
    clear(view.body,
      h("section.card.stack", h("h3", "Library manager"),
        libOn ? null : h("p.note", "The library manager is off, so its jobs do not run. Turn it on in Settings."),
        table(["Task", "Last run", ["Next run", "hide-narrow"], "Last result", ""], lib)),
      h("section.card.stack", h("h3", "Server"),
        table(["Task", "Last run", ["Next run", "hide-narrow"], "Last result", ""], rows("Server"))));
  }
  await load();
  let wait = null; // progress events come per file: refresh at most every 2 s
  const stop = [onEvent("job", () => load().catch(() => {})), onEvent("module", (m) => { if ((m?.kind === "thumbnails" || m?.kind === "trickplay") && !wait) wait = setTimeout(() => { wait = null; load().catch(() => {}); }, 2000); })];
  return () => stop.forEach((f) => f && f());
}
