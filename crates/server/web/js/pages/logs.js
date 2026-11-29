// The server log, live (polled every 2 s), already redacted by the server.
import { h, clear, dateTime } from "../ui.js";
import { get } from "../api.js";

export async function render(view) {
  view.title("Logs");
  const pause = h("button.btn", { type: "button", "aria-pressed": "false" }, "Pause");
  const filter = h("input", { type: "search", placeholder: "Filter lines", "aria-label": "Filter lines" });
  const pre = h("pre.log", { tabindex: "0", "aria-label": "Server log", "aria-live": "off" });
  let lines = [];
  let paused = false;
  pause.addEventListener("click", () => {
    paused = !paused;
    pause.textContent = paused ? "Resume" : "Pause";
    pause.setAttribute("aria-pressed", String(paused));
  });
  function draw() {
    const f = filter.value.trim().toLowerCase();
    const atBottom = pre.scrollTop + pre.clientHeight >= pre.scrollHeight - 8;
    const shown = lines.filter((l) => !f || l.line.toLowerCase().includes(f));
    pre.textContent = shown.length ? shown.map((l) => `${dateTime(l.at)}  ${l.line}`).join("\n") : (f ? "No line matches." : "The log is empty.");
    if (atBottom) pre.scrollTop = pre.scrollHeight;
  }
  filter.addEventListener("input", draw);
  async function poll() {
    if (paused) return;
    lines = await get("/logs?lines=1000");
    draw();
  }
  view.actions.append(pause);
  clear(view.body, h("div.toolbar", filter, h("span.muted.small", "Secrets are removed before lines are written.")), pre);
  await poll();
  pre.scrollTop = pre.scrollHeight;
  const timer = setInterval(() => poll().catch(() => {}), 2000);
  return () => clearInterval(timer);
}
