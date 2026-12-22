import { readFileSync } from "node:fs";
import cfg from "../../site.config.json";

// Read at build time (prerender). RELEASED env overrides the file so tests can build both variants.
const env = typeof process !== "undefined" ? process.env.NOCTURNE_RELEASED : undefined;
export const RELEASED = env !== undefined ? env === "true" : cfg.RELEASED === true;
// VERSION is the desktop app's. The server is released apart from app 0.7.6 on, with its own SERVER_VERSION (the same as VERSION before that).
export const VERSION = String(process.env.NOCTURNE_VERSION ?? cfg.VERSION ?? "0.1.0");
export const SERVER_VERSION = String(process.env.NOCTURNE_SERVER_VERSION ?? cfg.SERVER_VERSION ?? VERSION);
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

// Width/height from the WebP header (VP8, VP8L, VP8X) so every <img> reserves its space.
function webpSize(b) {
  const t = b.toString("latin1", 12, 16);
  if (t === "VP8X") return { width: 1 + b.readUIntLE(24, 3), height: 1 + b.readUIntLE(27, 3) };
  if (t === "VP8L") { const v = b.readUInt32LE(21); return { width: (v & 0x3fff) + 1, height: ((v >> 14) & 0x3fff) + 1 }; }
  return { width: b.readUInt16LE(26) & 0x3fff, height: b.readUInt16LE(28) & 0x3fff };
}
// Only the derived, size-suffixed files are bundled (scripts/make-assets.py); the 3840 captures stay out of the build.
const shots = import.meta.glob("/src/lib/screens/sized/*.webp", { eager: true, query: "?url", import: "default" });
// key ("home", "playback", "picker", ...) -> every width variant. NN-name-W.webp -> name.
const bySize = {};
for (const [path, url] of Object.entries(shots)) {
  const { width, height } = webpSize(readFileSync(process.cwd() + path));
  const key = path.split("/").pop().replace(/\.webp$/, "").replace(/^\d+-/, "").replace(/-\d+$/, "");
  (bySize[key] ??= []).push({ url, width, height });
}
const ALT = {
  home: "NOCTURNE home screen: a hero banner, the All sources filter, and Continue watching with a source mark on every card",
  library: "A movie library grid with sort, filters, an A-Z rail and a source mark on every poster: Local, Living room or 2 sources",
  "series-episodes": "A series page with season tabs and an episode card grid",
  playback: "In-window playback with the player controls drawn over the video",
  loading: "The loading overlay: the film's backdrop, its title half filled with light and a thin line showing the buffer",
  settings: "Settings: Sources, Run setup again, the switch that allows changes to the server (off), then playback options",
  "settings-dropdown": "Settings with the audio language drop-down open, the current choice ticked",
  "picker-crop": "The Who's watching? profile picker: two round profile tiles, an Add profile tile and a Use as default profile box",
  "account-menu": "The account menu with Settings, Sources, Admin, Watch together, Add another account, Switch server and Sign out",
  "admin-dashboard": "The administrator dashboard of one server, view-only while changes are off",
  "search-crop": "The search palette over the Movies library: a query with matching movies, people and genres, each with a thumbnail and a source mark",
  "settings-crop": "The setting Allow NOCTURNE to change data on the server, switched off and described as off by default",
  "video-crop": "The video picture on its own, without the player controls",
  "controls-crop": "The player control bar: seek, play, chapters, audio, subtitles and volume",
  "alternates-crop": "Versions and sources: one film on three sources, Living room, Local and Study, with quality, and Always prefer this source",
  "first-run": "Setup, step 2 of 5: Where is your media? Local folders, A Jellyfin server, or Both",
  sources: "Settings, Sources: This computer with one folder, and the servers Living room and Study, all online",
  "local-folders": "Local folders: one indexed folder, Online details switched on for TVmaze and MusicBrainz with TMDB off, and the providers' credits",
  couch: "Couch mode: Home in a larger layout with a thick focus ring on Play and a hint bar for the gamepad buttons",
  smart: "The smart collection Added this week: a poster grid over every source, each card marked Local, Living room or Study",
  "smart-menu-crop": "The Smart menu in the header: Unwatched 4K movies, Added this week, Unwatched shows, Continue watching, Top rated not watched, Manage smart collections",
  "downloads-crop": "The Downloads panel: Northbound Lights downloading, 50 MB of 417 MB, with Pause and Cancel",
  "hdr-crop": "The HDR question in the player: Play here in SDR, or Open in HDR pop-out window, with Remember my choice",
  "trakt-crop": "The Trakt dialog: what is sent to Trakt, then Connect Trakt and Advanced: use your own Client ID",
  themes: "Settings, Themes: the two built-in themes listed apart, NOCTURNE then Glass, example themes, the saved theme Glass marked active, a theme per server, and its stylesheet in the editor",
  studio: "Theme Studio beside Home with a Continue watching card picked: its selector, This element only or All like this, and colour, size, spacing, shape, effect, typography and layout controls",
  glass: "Home in the Glass theme: a black canvas, a glass header pill with the server name, a full-bleed hero with light pill buttons and red accent rails before the section titles",
  marquee: "Home with the Marquee theme: a full-bleed billboard under a see-through header, a red accent and wide thumbnails without captions",
  feed: "Home with the Feed theme: no billboard, Continue watching as a grid of thumbnails with the title and details below",
  "server-ui": "Home in a server's own look (Study, with its branding stylesheet) with only that server in the source filter: its My media tiles, Continue Watching, Next Up and Recently Added rows",
  calendar: "The Calendar in week view: Night Shift Radio episodes marked On your server and Airing soon, and other shows marked Not on your servers, each with season, episode and air time",
  requests: "The Requests page: three requested films, each with a poster, year, request date and an Approved tag, under tabs All, Pending, Approved, Available and Declined",
  gallery: "Settings, Themes, Gallery view, Official tab: a grid of theme cards with previews, NOCTURNE applied and Classic, Daylight, Feed, Glass, High contrast, Marquee and Spotlight with Install buttons",
  gateway: "Settings, Gateway: the gateway switched on, its status Online at a loopback address, a QR code, and the sign-in with Regenerate password",
  discover: "Requests, Discover: search, All, Movies and Shows filters, Trending, Popular and Upcoming, genre buttons and a grid of poster cards marked Available on your servers, Pending or Not requested",
  dashboard: "The server's web dashboard: counters for titles, missing, downloading and speeds, module health with Downloads, Library manager, Requests, Storage, Sources and Gateway running, one download in progress, disk space, scheduled jobs and recent activity",
  queue: "The dashboard's Queue: one film seeding at 100 percent and another downloading at 80 percent, with Pause and Remove",
  "web-library": "The dashboard's Library: films, shows, an artist and an author as cards with All, Movies, Shows, Music and Books tabs and an Add title button",
  "web-servers": "The dashboard's Servers page with the Add a server dialog: kind Jellyfin, address, and sign-in by password, Quick Connect or API key",
  "app-servers": "The app's Settings, NOCTURNE Servers: this computer's server online at version 0.7.5 with its modules, Use this server, Open dashboard and Install, and a field to add another server by address",
  "app-downloads": "The app's Server pages, Downloads: two films downloading with progress, Pause and Remove, and the DHT, local peer discovery and UPnP switches",
  users: "The server dashboard's Users page: seven people with the roles Administrator, Guest, Teenagers, Member, Owner, Library manager and Restricted / Kids, their library access and parental limits, devices and last sign-in, with Add user and Invite",
  role: "The dashboard's role editor for a custom role, Teenagers: permission switches by area with Risky marks, play, history and requests switched on, and a Can do and Cannot do summary",
  "server-library": "The dashboard's Library after a scan of existing folders: twelve films and two shows, each with how many of its files are on disk, and Unmatched (0), Scan folders and Add title",
  "web-play": "The Jellyfin web client playing a film from the NOCTURNE server's own library folder through its gateway, with the player controls shown",
  "home-server": "The app's Home browsing a NOCTURNE server: a billboard of one of its films and the Latest in Movies row with posters from the server's scan",
  "first-run-server": "Setup, step 2 of 5: Where is your media? Local folders, A Jellyfin server, A NOCTURNE server (chosen) or Both",
  "sections-crop": "Home of Living room: the server's home sections, each with On or Off and up and down arrows, view-only until server changes are on",
};
// Image props for one screenshot: src (largest), srcset, intrinsic size and alt, so layout never shifts.
export function shot(key) {
  const v = (bySize[key] ?? []).sort((a, b) => a.width - b.width);
  if (!v.length) throw new Error(`missing screenshot: ${key}`);
  const big = v[v.length - 1];
  return { src: big.url, srcset: v.map((x) => `${x.url} ${x.width}w`).join(", "), width: big.width, height: big.height, alt: ALT[key] ?? key };
}
