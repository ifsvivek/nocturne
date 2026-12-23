import { readFileSync, readdirSync } from "node:fs";
import cfg from "../../site.config.json";

// Read at build time (prerender). RELEASED env overrides the file so tests can build both variants.
const env = typeof process !== "undefined" ? process.env.NOCTURNE_RELEASED : undefined;
export const RELEASED = env !== undefined ? env === "true" : cfg.RELEASED === true;
// VERSION is the desktop app's. The server is released apart from app 0.7.6 on, with its own SERVER_VERSION (the same as VERSION before that).
export const VERSION = String(process.env.NOCTURNE_VERSION ?? cfg.VERSION ?? "0.1.0");
export const SERVER_VERSION = String(process.env.NOCTURNE_SERVER_VERSION ?? cfg.SERVER_VERSION ?? VERSION);
// The Android app has its own release (tag android-vX.Y.Z). Empty until it is published: the copy says "Coming soon" and no link or file name appears.
export const ANDROID_VERSION = String(process.env.NOCTURNE_ANDROID_VERSION ?? cfg.ANDROID_VERSION ?? "");
// Copy for features that ship in a later version carries a "Coming in X" mark until VERSION reaches it, so the site
// can describe the next release without claiming it is the one you download. No extra config: bumping VERSION at
// release retires every mark for that version.
const num = (v) => v.split(".").map(Number);
const atLeast = (have, v) => {
  const [a, b] = [num(have), num(v)];
  for (let i = 0; i < 3; i++) if ((a[i] ?? 0) !== (b[i] ?? 0)) return (a[i] ?? 0) > (b[i] ?? 0);
  return true;
};
export const shipped = (v) => atLeast(VERSION, v);
// The same gate for server features, against SERVER_VERSION (server 0.8.0 is the first released apart from the app).
export const serverShipped = (v) => atLeast(SERVER_VERSION, v);
// Direct play only starts with the first release of each after these: until then the copy says what the version you can install does.
export const DIRECT = !atLeast("0.8.2", SERVER_VERSION);
export const APP_DIRECT = !atLeast("0.7.8", VERSION);
// The invented films of the site's drawings: static/art/<slug>.svg, written by scripts/make-art.py.
export const FILMS = ["Night Ferry", "Red Meridian", "Salt Road", "Deep Orbit", "Lumen Gate", "Echo Valley", "Quiet Storm", "Iron Tide", "Vesper", "Opal Sky", "Cinder Hill", "Tin Harbor"].map((n) => [n.toLowerCase().replace(" ", "-"), n]);
// .deb and .rpm assets on the GitHub release (names from scripts/package.sh: confirm them at each release; fc45 is the
// Fedora release the .rpm is built on). Before 0.4.0 ships they name 0.4.0 and the copy around them is marked.
const PKG_VER = shipped("0.4.0") ? VERSION : "0.4.0";
export const DEB = `nocturne_${PKG_VER}_amd64.deb`;
export const RPM = `nocturne-${PKG_VER}-1.fc45.x86_64.rpm`;
// From 0.7.5 the server is its own package (the app depends on it; a headless machine installs only it).
export const SPLIT = shipped("0.7.5");
// From app 0.7.6 the app and the server have their own GitHub releases, tagged app-vX.Y.Z and server-vX.Y.Z.
export const SEPARATE = shipped("0.7.6");
const SRV_VER = SEPARATE ? SERVER_VERSION : PKG_VER;
export const DEB_SERVER = `nocturne-server_${SRV_VER}_amd64.deb`;
export const RPM_SERVER = `nocturne-server-${SRV_VER}-1.fc45.x86_64.rpm`;
export const APP_TAG = SEPARATE ? `app-v${VERSION}` : `v${PKG_VER}`;
export const SERVER_TAG = SEPARATE ? `server-v${SERVER_VERSION}` : `v${PKG_VER}`;
export const asset = (file) => `${REPO}/releases/download/${APP_TAG}/${file}`;
export const serverAsset = (file) => `${REPO}/releases/download/${SERVER_TAG}/${file}`;
// The interface toolkit changed in 0.3 (GPUI -> Iced); credits name the one in the version you can download.
export const UI = shipped("0.3.0") ? ["Iced", "https://iced.rs"] : ["GPUI, from Zed", "https://www.gpui.rs"];
export const SITE = "https://nocturne.ifsvivek.in";
export const REPO = "https://github.com/ifsvivek/nocturne";
// "Latest" on GitHub is whichever of the app and server releases came last, so link the app's own release.
export const RELEASES = SEPARATE ? `${REPO}/releases/tag/${APP_TAG}` : `${REPO}/releases/latest`;
export const SERVER_RELEASE = `${REPO}/releases/tag/${SERVER_TAG}`;
// Android downloads show only for a released site that names an Android version.
export const ANDROID = RELEASED && ANDROID_VERSION !== "";
export const ANDROID_RELEASE = `${REPO}/releases/tag/android-v${ANDROID_VERSION}`;
export const androidApk = (abi) => `nocturne-android-${ANDROID_VERSION}-${abi}.apk`;
export const androidAsset = (file) => `${REPO}/releases/download/android-v${ANDROID_VERSION}/${file}`;
// 2.0 copy (app 2.0.0 and server 1.0.0, with the Android app that came the same day) shows only once both are the version you can download.
export const V2 = shipped("2.0.0") && serverShipped("1.0.0");

// Width/height from the WebP header (VP8, VP8L, VP8X) so every <img> reserves its space.
function webpSize(b) {
  const t = b.toString("latin1", 12, 16);
  if (t === "VP8X") return { width: 1 + b.readUIntLE(24, 3), height: 1 + b.readUIntLE(27, 3) };
  if (t === "VP8L") { const v = b.readUInt32LE(21); return { width: (v & 0x3fff) + 1, height: ((v >> 14) & 0x3fff) + 1 }; }
  return { width: b.readUInt16LE(26) & 0x3fff, height: b.readUInt16LE(28) & 0x3fff };
}
// Screenshots live in static/screens as <area>-<scene>-<width>.webp (scripts/capture/publish.sh); the key is <area>-<scene>.
const SHOT_DIR = process.cwd() + "/static/screens";
const bySize = {};
for (const f of readdirSync(SHOT_DIR).filter((f) => /-\d+\.webp$/.test(f))) {
  const { width, height } = webpSize(readFileSync(`${SHOT_DIR}/${f}`));
  (bySize[f.replace(/-\d+\.webp$/, "")] ??= []).push({ url: `/screens/${f}`, width, height });
}
const ALT = {
  "app-home": "NOCTURNE Home: a full-width hero for a film with Play and More info, then a Latest in Movies row of posters",
  "app-home-light": "NOCTURNE Home in light mode: the same hero and rows on a light page",
  "app-movies": "The Movies library as a poster grid with sort, filters, an A to Z rail and Poster, Thumb and List views",
  "app-shows": "The Shows library as a poster grid with season count badges",
  "app-detail": "A film page with its backdrop, title, Play, Mark watched and Favourite buttons, rating, genres and the added date",
  "app-show": "A show page with a season tab and a grid of episode thumbnails, each with its title, rating and short summary",
  "app-search": "Search over the Movies library: a query with Shows and Episodes chips and a list of matching titles",
  "app-player": "Playback inside the app window: the film fills the window and the player controls are drawn over it with seek bar, play, skip and volume",
  "app-player-video": "The video picture on its own, without the player controls",
  "app-player-controls": "The player control bar: seek, play, skip, audio, subtitles and volume",
  "app-discover": "Requests, Discover: search, filters for All, Movies and Shows, Trending, Popular and Upcoming, genre buttons and a grid of poster cards",
  "app-server-library": "The app's server pages, Library: the titles a NOCTURNE server follows, each with a Search now button, a release list and a monitored switch",
  "app-server-queue": "The app's server pages, Downloads: transfers in progress with their progress and speed",
  "app-appearance": "Settings, Appearance: Mode, Accent colour with its eight colours, the Glass effect switch, grid density and reduce motion",
  "app-general": "Settings, Sources: the Server changes group with the switch Allow NOCTURNE to change data on the server, off by default",
  "app-mystuff": "The My stuff menu in the header: Collections, Playlists, Favourites, Calendar and the smart collections",
  "dash-home": "The server dashboard: a hero for a recently added title and shelves of recently added titles and missing ones",
  "dash-home-light": "The server dashboard in light mode",
  "dash-home-phone": "The server dashboard on a phone: hero, navigation bar at the bottom and a Recently added shelf",
  "dash-library": "The dashboard's Library: a poster wall of films and shows with filters for All, Movies, Shows, Music and Books",
  "dash-title": "A title page on the dashboard: hero, file on disk with its quality, and a button to search for new copies",
  "dash-queue": "The dashboard's Queue: two films downloading and one seeding, each with progress, speed and Pause or Remove",
  "dash-calendar": "The dashboard's Calendar for the month with episodes and film premieres on their days",
  "dash-requests": "The dashboard's Requests: films and a show with the status Available, Approved or Pending and who asked",
  "dash-users": "The dashboard's Users: seven people with their roles, access, devices and last sign-in",
  "dash-roles": "The dashboard's Roles: Owner, Administrator, Library manager, Member, Restricted / Kids and Guest with their permission counts",
  "dash-settings": "The dashboard's Settings: the server's modules with Running and Off states and switches",
  "android-home": "NOCTURNE on a phone: a hero for a film with Play and More info, then rows of posters for Movies and Shows and a bottom bar with Home, Search, Libraries and Settings",
  "android-show": "A show page on a phone: backdrop, title, Play S1 E1, watched and favourite buttons, the plot, season chips and the first episodes with their thumbnails",
  "android-tv": "NOCTURNE on Android TV: a rail of icons at the left and the Movies library as a poster grid with sort and filter chips, the focus ring on the first chip",
  "dash-palette": "The dashboard's command palette over Home: a search for pages and titles with matching films",
};
// Image props for one screenshot: src (largest), srcset, intrinsic size and alt, so layout never shifts.
export function shot(key) {
  const v = (bySize[key] ?? []).sort((a, b) => a.width - b.width);
  if (!v.length) throw new Error(`missing screenshot: ${key}`);
  const big = v[v.length - 1];
  return { src: big.url, srcset: v.map((x) => `${x.url} ${x.width}w`).join(", "), width: big.width, height: big.height, alt: ALT[key] ?? key };
}
