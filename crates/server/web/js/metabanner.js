import { h } from "./ui.js";
import { getOr } from "./api.js";

// "Titles have no artwork and no TMDB key is set": null when there is nothing to say.
export async function artBanner() {
  const m = await getOr("/library/metadata", null);
  if (!m || m.tmdb_configured || !m.missing_art) return null;
  return h("p.note", `${m.missing_art} ${m.missing_art === 1 ? "title has" : "titles have"} no poster or backdrop. Add a free TMDB key to fetch artwork and details for movies. `,
    h("a", { href: "/settings", "data-link": true }, "Open Settings > Metadata"));
}

// "Finding media is switched off": null when searching and downloading are on. For the Queue and Requests pages.
export async function offBanner() {
  const st = await getOr("/status", null);
  if (!st || (st.auto_search !== false && st.modules?.find((m) => m.name === "downloads")?.enabled !== false)) return null;
  return h("p.note", "Downloads are off: the server is not searching indexers or downloading, and requests are not approved by themselves. Your files and library are never touched. ",
    h("a", { href: "/settings", "data-link": true }, "Open Settings"));
}
