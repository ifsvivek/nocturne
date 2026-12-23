// Builds the site (RELEASED false and true) with vite and checks the emitted files.
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, readdirSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { before, test } from "node:test";
import { fileURLToPath } from "node:url";
import { createHash } from "node:crypto";
import { gzipSync } from "node:zlib";

const ROOT = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const ALLOWED = new Set(["nocturne.ifsvivek.in", "jellyfin.org", "www.gpui.rs", "iced.rs", "www.themoviedb.org", "www.tvmaze.com", "mirrors.rpmfusion.org", "github.com", "mpv.io", "www.rust-lang.org", "www.w3.org", "www.sitemaps.org"]);

// android: the Android version of the build, pinned here ("" = not published) so no test depends on site.config.json.
function build(released, version, server, android = "") {
  const out = join(mkdtempSync(join(tmpdir(), "nocturne-site-")), "site");
  const r = spawnSync(process.execPath, [join(ROOT, "node_modules/vite/bin/vite.js"), "build"], {
    cwd: ROOT, encoding: "utf8", env: { ...process.env, SITE_OUT: out, NOCTURNE_RELEASED: String(released), NOCTURNE_ANDROID_VERSION: android, ...(version ? { NOCTURNE_VERSION: version } : {}), ...(server ?? version ? { NOCTURNE_SERVER_VERSION: server ?? version } : {}) },
  });
  assert.equal(r.status, 0, r.stdout + r.stderr);
  return out;
}
const files = (d) => readdirSync(d).flatMap((f) => (statSync(join(d, f)).isDirectory() ? files(join(d, f)) : [join(d, f)]));
// "index.html" is the whole product copy: the short home page and the features page it leads to. "home.html" is the home page alone.
const read = (dir, f) => f === "index.html" ? raw(dir, f) + raw(dir, "features.html") : raw(dir, f === "home.html" ? "index.html" : f);
const raw = (dir, f) => readFileSync(join(dir, f), "utf8");
// Site files only: repo/ holds the generated, signed package repositories (checksums, upstream XML namespaces), not site copy.
const own = (d) => files(d).filter((f) => !f.startsWith(join(d, "repo/")));
let off, on, prev, v03, v04, v051, v052, v060, v070, v075, v076, droid, droidOff;
// prev: the same site while VERSION was 0.2.0, when every new-in-0.3 claim must carry its "Coming in 0.3" mark.
// v03 / v04: the page just before and just after 0.4.0 ships, for the 0.4 marks.
before(() => { off = build(false); on = build(true); prev = build(true, "0.2.0"); v03 = build(true, "0.3.0"); v04 = build(true, "0.4.0"); v051 = build(true, "0.5.1"); v052 = build(true, "0.5.2"); v060 = build(true, "0.6.0"); v070 = build(true, "0.7.0"); v075 = build(true, "0.7.5"); v076 = build(true, "0.7.6", "0.8.0"); droid = build(true, undefined, undefined, "0.2.0"); droidOff = build(false, undefined, undefined, "0.2.0"); });

test("RELEASED=false: no repo or release links, coming soon", () => {
  for (const d of [off, droidOff]) for (const f of ["index.html", "features.html", "privacy.html", "404.html", "repo.html"]) {
    const h = read(d, f);
    assert.doesNotMatch(h, /github\.com\/ifsvivek/i, f);
    assert.doesNotMatch(h, /releases/i, f);
    assert.doesNotMatch(h, /android-v|\.apk|nocturne-android-/, `${f}: no Android download before release`);
  }
  assert.match(read(off, "index.html"), /Coming soon/);
  // Full product content shows while unreleased; only links and download buttons are gated.
  const h = read(off, "index.html");
  for (const s of ["Scene 1", "Behind the scenes", "One library", "alternate sources", "Do I need a Jellyfin server?", "Coming soon to Linux", "Technical specifications", "Questions", "srcset=", "Scene 4", "Who's watching?", "Use as default profile", "Default profile", "Scene 6"]) assert.ok(h.includes(s), s);
  assert.ok(h.includes("Your files are never changed or deleted. Nothing on a server changes until you allow it.") || h.includes("Your files are never touched. Nothing on a server changes until you allow it."), "safety sentence");
  assert.doesNotMatch(h, /makepkg|install\.sh|cargo build/);
  assert.doesNotMatch(read(off, "repo.html"), /pacman-key|pacman -S|5204/, "repository steps only once released");
});

test("package repository page: exact pacman, apt and dnf steps, signing key, other formats planned", () => {
  const h = read(on, "repo.html").replace(/&#39;/g, "'").replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&");
  for (const s of [
    "curl -fsSL https://nocturne.ifsvivek.in/repo/ARCH-GPG-KEY | sudo pacman-key --add -",
    "sudo pacman-key --lsign-key 5204B42AF768DE210D4979E397FA02EFCF1A4E3B",
    "printf '%s\\n' '' '[nocturne]' 'SigLevel = Required TrustedOnly' 'Server = https://nocturne.ifsvivek.in/repo/arch/$arch' | sudo tee -a /etc/pacman.conf",
    "sudo pacman -Syu nocturne", "sudo pacman -Syu",
    "5204 B42A F768 DE21 0D49 79E3 97FA 02EF CF1A 4E3B", "ed25519, valid until 2029-11-15",
    "CachyOS, EndeavourOS and Manjaro", 'rel="canonical" href="https://nocturne.ifsvivek.in/repo"', "Windows (x64) and macOS (Apple Silicon) are previews on the",
    // apt and dnf, exactly as in the root README's Install section.
    "curl -fsSL https://nocturne.ifsvivek.in/repo/NOCTURNE-GPG-KEY.gpg | sudo tee /usr/share/keyrings/nocturne.gpg >/dev/null",
    "echo 'deb [signed-by=/usr/share/keyrings/nocturne.gpg] https://nocturne.ifsvivek.in/repo/deb stable main' | sudo tee /etc/apt/sources.list.d/nocturne.list",
    "sudo apt update && sudo apt install nocturne", "gpg --show-keys /usr/share/keyrings/nocturne.gpg",
    "sudo dnf config-manager addrepo --from-repofile=https://nocturne.ifsvivek.in/repo/rpm/nocturne.repo",
    "sudo dnf install nocturne", "sudo dnf config-manager --add-repo https://nocturne.ifsvivek.in/repo/rpm/nocturne.repo", "dnf-plugins-core",
    "https://nocturne.ifsvivek.in/repo/NOCTURNE-GPG-KEY",
  ]) assert.ok(h.includes(s), s);
  assert.equal((h.match(/5204 B42A F768 DE21 0D49 79E3 97FA 02EF CF1A 4E3B/g) || []).length, 1, "one fingerprint for all three repositories");
  // One-file alternative: download from the release, install with the distribution's tool; the file names follow the version.
  for (const [d, ver] of [[v03, "0.4.0"], [v04, "0.4.0"], [v051, "0.5.1"]]) {
    const t = read(d, "repo.html").replace(/&#39;/g, "'").replace(/&amp;/g, "&");
    const rel = `https://github.com/ifsvivek/nocturne/releases/download/v${ver}`;
    for (const x of [`href="${rel}/nocturne_${ver}_amd64.deb"`, `sudo apt install ./nocturne_${ver}_amd64.deb`,
      "sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm",
      `href="${rel}/nocturne-${ver}-1.fc45.x86_64.rpm"`, `sudo dnf install ./nocturne-${ver}-1.fc45.x86_64.rpm`, "Debian 13, Ubuntu 24.04 and newer"]) assert.ok(t.includes(x), x);
  }
  assert.doesNotMatch(h, /\.exe|\.msi|\.dmg/, "no Windows or macOS build offered");
  assert.ok(read(on, "index.html").includes('href="/repo"'), "Install and footer link the page");
  assert.ok(read(on, "sitemap.xml").includes("https://nocturne.ifsvivek.in/repo"));
});

test("RELEASED=true: download, repo and version", () => {
  const h = read(on, "index.html");
  // Up to 0.7.5 one release ("latest"); from app 0.7.6 each component links its own release.
  assert.ok(h.includes("https://github.com/ifsvivek/nocturne/releases/latest") || h.includes("https://github.com/ifsvivek/nocturne/releases/tag/app-v"), "tarball link in Install");
  assert.match(h, /href="\/repo"[^>]*>Download</, "Download opens the package repository page");
  assert.doesNotMatch(h, /releases\/latest"[^>]*>Download</, "no Download button points at GitHub");
  assert.ok(h.includes('href="https://github.com/ifsvivek/nocturne"'));
  assert.ok(h.includes(JSON.parse(readFileSync(join(ROOT, "site.config.json"), "utf8")).VERSION), "version from site.config.json");
  assert.ok(h.includes("makepkg -si") && h.includes("install.sh") && h.includes("cargo build --release --locked"));
  assert.ok(h.includes("https://github.com/ifsvivek/nocturne/blob/main/docs/WRITES.md"));
  assert.doesNotMatch(read(off, "index.html"), /Documentation/);
});

test("0.3 copy is marked while VERSION is older, and unmarked once it ships", () => {
  const h = read(prev, "index.html"), n = read(v03, "index.html");
  // Each new-in-0.3 claim carries its mark: hero, scene, details, playback items, safety facts, specs, FAQ.
  assert.ok((h.match(/Coming in 0\.3/g) || []).length >= 12, "marks in the 0.2.0 build");
  assert.ok(h.includes("GPUI") && !h.includes(">Iced<"), "credits name the toolkit of the downloadable version");
  assert.doesNotMatch(n, /Coming in 0\.3|GPUI/);
  assert.ok(n.includes(">Iced<") && n.includes("Version 0.3.0"));
  assert.doesNotMatch(read(v03, "privacy.html"), /Coming in 0\.3/);
  assert.match(read(prev, "privacy.html"), /Coming in 0\.3/);
});

test("0.4 copy is marked before 0.4.0 and unmarked from it; credits wherever a service is named", () => {
  const h = read(v03, "index.html"), n = read(v04, "index.html");
  assert.ok((h.match(/Coming in 0\.4/g) || []).length >= 15, "marks in the 0.3.0 build");
  for (const s of ["Living room", "Across services", "HDR pop-out window", "mpv 0.42 or newer", "Smart collections", "second source", "Included in".toLowerCase()]) assert.ok(h.toLowerCase().includes(s.toLowerCase()), s);
  for (const f of ["index.html", "repo.html", "privacy.html"]) assert.doesNotMatch(read(v04, f), /Coming in 0\.4/, f);
  assert.ok(n.includes("Version 0.4.0"));
  for (const d of [v03, v04, on]) for (const f of files(d).filter((f) => f.endsWith(".html"))) {
    const t = readFileSync(f, "utf8").replace(/<head>[\s\S]*<\/head>/, "");
    if (/TMDB/.test(t)) assert.ok(t.includes("This product uses the TMDB API but is not endorsed or certified by TMDB."), `${f}: TMDB notice`);
    if (/TVmaze/.test(t)) assert.ok(t.includes("TV data from TVmaze.com, licensed CC BY-SA 4.0."), `${f}: TVmaze credit`);
    if (/Trakt/.test(t)) assert.ok(t.includes("Trakt is a trademark of Trakt, Inc. NOCTURNE uses the Trakt API but is not affiliated with or endorsed by Trakt."), `${f}: Trakt credit`);
  }
});

test("0.5 copy is marked before 0.5.0 and unmarked from it; Wayland only", () => {
  const h = read(v04, "index.html"), n = read(v051, "index.html");
  assert.ok((h.match(/Coming in 0\.5/g) || []).length >= 6, "marks in the 0.4.0 build");
  assert.match(read(v04, "privacy.html"), /Coming in 0\.5/);
  for (const f of ["index.html", "repo.html", "privacy.html"]) assert.doesNotMatch(read(v051, f), /Coming in/, f);
  assert.ok(n.includes("Version 0.5.1") && n.includes("Early software, version 0.5.1."));
  for (const s of ["Your server's Home", "Server UI", "login disclaimer",
    "Settings, Sources, Sections", "Every text field edits like any other", "Connect Trakt", "Download and install, then Restart to update", "PREFIX=~/.local", "ed25519 signature",
    "X11 sessions are not supported", "In-app update on macOS is planned", "Server UI has not been tried with several servers"]) assert.ok(n.includes(s), s);
  // Linux is Wayland-only from 0.5: X11 is named only as unsupported.
  for (const f of ["index.html", "repo.html", "privacy.html"]) for (const m of read(v051, f).matchAll(/X11/g)) assert.match(read(v051, f).slice(m.index - 40, m.index + 60), /not supported|needs Wayland/, f);
  assert.match(read(v051, "privacy.html"), /Once a day it asks this site/, "privacy names the update check");
});

test("0.5.2 copy appears only from 0.5.2, without a mark, and replaces the 0.5 copy it outdates", () => {
  const text = (d, f) => read(d, f).replace(/&#39;/g, "'").replace(/&amp;/g, "&");
  const NEW = {
    "index.html": ["One server's UI over another",
      "Update now", "PackageKit", "video inside the app window in the Windows preview", "no longer freezes when playback starts", "has not run on a Mac yet", "now updates itself in the app, as the Windows preview does"],
    "privacy.html": ["In version 0.7.8 and older, a theme you added", "turns all theme downloads off"],
  };
  const OLD = ["In-app update on macOS is planned", "Server UI has not been tried with several servers",
    "Package installs never update themselves", "with video in mpv's own window;"];
  for (const [f, list] of Object.entries(NEW)) for (const s of list) {
    assert.ok(text(v052, f).includes(s), `0.5.2: ${s}`);
    assert.ok(!text(v051, f).includes(s), `0.5.1 must not show: ${s}`);
  }
  for (const s of OLD) { assert.ok(text(v051, "index.html").includes(s), `0.5.1: ${s}`); assert.ok(!text(v052, "index.html").includes(s), `0.5.2 drops: ${s}`); }
  for (const f of ["index.html", "repo.html", "privacy.html"]) assert.doesNotMatch(read(v052, f), /Coming in/, f);
  assert.ok(read(v052, "index.html").includes("Early software, version 0.5.2."));
});

test("0.6.0 copy appears only from 0.6.0, without a mark", () => {
  const text = (d, f) => read(d, f).replace(/&#39;/g, "'").replace(/&amp;/g, "&");
  const NEW = ["Calendar and requests", "Requests with Seerr", "Choose where video plays", "Can I request movies?", "Can I use VLC?",
    "Flatpak is not available", "MPC-HC for the Windows preview and IINA for the macOS preview are not supported yet", "Requests for 4K versions", "A request goes only to your Seerr server"];
  for (const s of NEW) {
    assert.ok(text(v060, "index.html").includes(s), `0.6.0: ${s}`);
    assert.ok(!text(v052, "index.html").includes(s), `0.5.2 must not show: ${s}`);
  }
  assert.ok(text(v052, "index.html").includes("Flatpak is being evaluated"));
  assert.ok(!text(v060, "index.html").includes("Flatpak is being evaluated"));
  assert.ok(!/Coming in/.test(read(v060, "index.html")));
  assert.ok(read(v060, "index.html").includes("Early software, version 0.6.0."));
});

test("0.7.0 copy appears only from 0.7.0, without a mark", () => {
  const text = (d, f) => read(d, f).replace(/&#39;/g, "'").replace(/&amp;/g, "&");
  const NEW = ["The gateway and Discover", "One address for your apps", "Requests without Seerr", "Can my phone or TV app use NOCTURNE?", "Can NOCTURNE send requests to Radarr or Sonarr?",
    "The gateway is Linux only for now", "not yet with the official phone and TV apps", "reaches apps connected to the gateway after a short delay", "No server token, address or file path ever reaches an app"];
  for (const s of NEW) {
    assert.ok(text(v070, "index.html").includes(s), `0.7.0: ${s}`);
    assert.ok(!text(v060, "index.html").includes(s), `0.6.0 must not show: ${s}`);
  }
  assert.ok(!/Coming in/.test(read(v070, "index.html")));
  assert.ok(read(v070, "index.html").includes("Early software, version 0.7.0."));
});

test("0.7.5: the split packages (nocturne needs nocturne-server; headless takes only the server) appear only from 0.7.5", () => {
  const NEW = ["Headless server", "nocturne-server install", "nocturne-server_0.7.5_amd64.deb", "nocturne-server-0.7.5-1.fc45.x86_64.rpm", "releases/download/v0.7.5/nocturne-server_0.7.5_amd64.deb"];
  for (const s of NEW) {
    assert.ok(read(v075, "index.html").includes(s), `0.7.5 index: ${s}`);
    assert.ok(!read(v070, "index.html").includes(s), `0.7.0 must not show: ${s}`);
  }
  for (const s of ["sudo apt install ./nocturne-server_0.7.5_amd64.deb ./nocturne_0.7.5_amd64.deb", "sudo dnf install ./nocturne-server-0.7.5-1.fc45.x86_64.rpm ./nocturne-0.7.5-1.fc45.x86_64.rpm", "brings <code>nocturne-server</code>"]) {
    assert.ok(read(v075, "repo.html").includes(s), `0.7.5 repo: ${s}`);
    assert.ok(!read(v070, "repo.html").includes(s), `0.7.0 repo must not show: ${s}`);
  }
});

test("0.7.5 copy (the server, library manager, downloads) appears only from 0.7.5, without a mark", () => {
  const text = (d, f) => read(d, f).replace(/&#39;/g, "'").replace(/&amp;/g, "&");
  const NEW = ["The server", "Library manager and downloads", "Only your own indexers", "Is there a web interface?", "Can it download?", "Which indexers does it use?", "Does my phone app still work?", "How do I run it on a NAS?",
    "The server is Linux only for now", "No built-in Usenet downloader", "peer exchange (PEX)", "Several users with their own rights", "Server downloads", "Library imports", "one-time code from the machine", "Your files are never changed or deleted."];
  for (const s of NEW) {
    assert.ok(text(v075, "index.html").includes(s), `0.7.5: ${s}`);
    assert.ok(!text(v070, "index.html").includes(s), `0.7.0 must not show: ${s}`);
  }
  assert.ok(text(v070, "index.html").includes("Your files are never touched."));
  for (const k of ["dash-home", "dash-queue", "dash-library", "dash-settings", "app-server-library", "app-server-queue"]) {
    assert.ok(read(v075, "index.html").includes(k), `0.7.5 still: ${k}`);
  }
  assert.ok(!/Coming in/.test(read(v075, "index.html")));
  assert.ok(read(v075, "index.html").includes("Early software, version 0.7.5."));
});

test("0.7.6: app and server are released apart, each download points at its own release", () => {
  const idx = read(v076, "index.html"), repo = read(v076, "repo.html");
  for (const s of ["App 0.7.6 · Server 0.8.0", "--branch app-v0.7.6", "packaging/arch/nocturne-server", "releases/tag/app-v0.7.6", "releases/tag/server-v0.8.0",
    "releases/download/server-v0.8.0/nocturne-server_0.8.0_amd64.deb", "releases/download/server-v0.8.0/nocturne-server-0.8.0-x86_64-linux.tar.gz", "nocturne-0.7.6-x86_64-linux.tar.gz"]) {
    assert.ok(idx.includes(s), `0.7.6 index: ${s}`);
  }
  for (const s of ["releases/download/app-v0.7.6/nocturne_0.7.6_amd64.deb", "releases/download/server-v0.8.0/nocturne-server_0.8.0_amd64.deb", "releases/download/app-v0.7.6/nocturne-0.7.6-1.fc45.x86_64.rpm", "releases/download/server-v0.8.0/nocturne-server-0.8.0-1.fc45.x86_64.rpm"]) {
    assert.ok(repo.includes(s), `0.7.6 repo: ${s}`);
  }
  // Before the split every download still points at the one vX.Y.Z release.
  for (const s of ["app-v", "server-v", "Server 0.7.5"]) assert.ok(!read(v075, "index.html").includes(s) && !read(v075, "repo.html").includes(s), `0.7.5 must not show: ${s}`);
});

test("server 0.8.0 copy (standalone media server, users and roles) appears only with SERVER_VERSION 0.8.0, without a mark", () => {
  const text = (d, f) => read(d, f).replace(/&#39;/g, "'").replace(/&amp;/g, "&");
  const NEW = ["Your own media server", "Family: users and roles", "No Jellyfin needed", "Can my kids have their own accounts?", "Will my phone app work without Jellyfin?", "Does it convert files my TV can't play?",
    "Dolby Vision profile 5", "Hardware decoding for transcodes", "Text subtitles burned into the picture", "Roles and permissions", "every user's password hash"];
  for (const s of NEW) {
    assert.ok(text(v076, "index.html").includes(s), `server 0.8.0: ${s}`);
    assert.ok(!text(v075, "index.html").includes(s), `0.7.5 must not show: ${s}`);
  }
  for (const s of ["Several users with their own rights", "Do the Jellyfin phone apps work without a Jellyfin server?"]) assert.ok(!text(v076, "index.html").includes(s), `server 0.8.0 must not show: ${s}`);
  for (const k of ["dash-users", "dash-roles", "dash-title"]) {
    assert.ok(read(v076, "index.html").includes(k), `server 0.8.0 still: ${k}`);
  }
  assert.ok(!/Coming in/.test(read(v076, "index.html")));
});

test("2.0 copy (app 2.0.0 with server 1.0.0, and the Android scene) appears only from there, without a mark", () => {
  const text = (d, f) => read(d, f).replace(/&#39;/g, "'").replace(/&amp;/g, "&");
  const NEW = ["At a glance", "Which part does what.", "Scene 17", "The app, version 2", "Scene 18", "The server, version 1", "Scene 19", "One built-in look", "My stuff", "Search with chips",
    "Prowlarr import", "Season packs", "Tag blocking and parental limits", "173 of the 184", "152,000 files", "24-thread build server", "What it will not do.", "Hardware transcoding",
    "Does it replace Jellyfin?", "Do the official Jellyfin apps work?", "Why direct play only?", "Is it free?", "Is there an Android app?", "Gateway & remote", "Home network (HTTP)",
    "About 2.5 MB per APK", "no Google Play services", "first release", "not yet on many real devices", "Requests and watch together (SyncPlay) in the app"];
  for (const s of NEW) {
    assert.ok(text(on, "index.html").includes(s), `2.0: ${s}`);
    assert.ok(!text(v076, "index.html").includes(s), `0.7.6 must not show: ${s}`);
  }
  assert.ok(!/Coming in/.test(read(on, "index.html")));
  // The features page keeps its heading order: one h1, scenes are h2, cards h3.
  assert.equal((read(on, "features.html").match(/<h1\b/g) || []).length, 1);
  assert.ok(!/<h3[^>]*>[^<]*<\/h3>\s*<h2/.test(read(on, "features.html")));
  for (const id of ["glance", "app2", "server1", "android", "not-included"]) assert.ok(read(on, "features.html").includes(`<section id="${id}"`), id);
  assert.ok(!read(v076, "features.html").includes('id="android"') && !read(v076, "home.html").includes('id="android"'));
  assert.ok(read(on, "home.html").includes('<section id="android"'));
  for (const k of ["Transcoding", "Live TV and DVR", "Plugins", "DLNA"]) assert.ok(read(on, "features.html").includes(`<strong class="text-ink">${k}.</strong>`), k);
});

test("Android downloads follow ANDROID_VERSION: Coming soon and no link while it is empty, files and checksums once it is set", () => {
  // The build pins "" (no Android release yet), so this holds whatever site.config.json says.
  for (const f of ["home.html", "features.html", "repo.html"]) assert.doesNotMatch(read(on, f), /android-v|\.apk|nocturne-android-|Download for Android/, f);
  assert.match(read(on, "home.html"), /<span class="soon[^"]*">Coming soon<\/span>/);
  assert.match(read(on, "features.html"), /<span class="soon[^"]*">Coming soon<\/span>/);
  assert.doesNotMatch(read(on, "features.html"), /sha256sum -c/);
  const rel = "https://github.com/ifsvivek/nocturne/releases";
  for (const f of ["home.html", "features.html"]) {
    const h = read(droid, f);
    assert.ok(h.includes(`href="${rel}/tag/android-v0.2.0"`) && h.includes("Download for Android"), `${f}: release page`);
  }
  const h = read(droid, "features.html").replace(/&#39;/g, "'").replace(/&amp;/g, "&");
  for (const abi of ["universal", "arm64-v8a", "armeabi-v7a", "x86_64", "x86"]) assert.ok(h.includes(`href="${rel}/download/android-v0.2.0/nocturne-android-0.2.0-${abi}.apk"`), abi);
  for (const x of [`href="${rel}/download/android-v0.2.0/SHA256SUMS"`, "sha256sum -c SHA256SUMS --ignore-missing", "adb install", "Install unknown apps", "Gateway & remote", "Home network (HTTP)"]) assert.ok(h.includes(x), x);
  assert.doesNotMatch(read(droid, "features.html"), /Coming soon<\/span>/, "no Coming soon once the Android version is set");
  assert.ok(read(droid, "repo.html") && read(droid, "index.html").includes('id="p-android"'), "Install offers an Android tab");
  // The home page stays drawings only.
  assert.doesNotMatch(read(droid, "home.html"), /\.webp/);
});

test("content hygiene: no em dashes, no GPU model or compositor advice, every img has alt and size", () => {
  for (const d of [off, on, prev, v04, v052, v060, v070, v075, v076, droid]) for (const f of files(d).filter((f) => f.endsWith(".html"))) {
    const h = readFileSync(f, "utf8");
    assert.doesNotMatch(h, /\u2014|\u2013/, f);
    assert.doesNotMatch(h, /nvidia|nvdec|hyprland|geforce|radeon|\bRTX\b/i, f);
    for (const m of h.matchAll(/<img\b[^>]*>/g)) { assert.match(m[0], /\balt=/); assert.match(m[0], /width=/); assert.match(m[0], /height=/); }
  }
  const h = read(off, "home.html");
  assert.equal((h.match(/<h1\b/g) || []).length, 1);
  assert.ok(h.includes('href="#main"'));
  for (const f of ["manifest.webmanifest", "sitemap.xml", "robots.txt", "og.jpg"]) assert.ok(statSync(join(off, f)).size > 0, f);
});

test("required copy, only the look and copy scripts, no inline style", () => {
  const h = read(off, "index.html");
  for (const s of ["YOUR MEDIA. YOUR NIGHT.", "not affiliated with or endorsed by Jellyfin", "GPL-3.0-or-later", "Copyright (C) 2026 ifsvivek", 'rel="canonical" href="https://nocturne.ifsvivek.in/"', "og:image", "og.jpg", "twitter:card"])
    assert.ok(h.includes(s), s);
  for (const d of [off, on, prev, v04, v052, v060, v070, v075, v076, droid]) for (const f of files(d).filter((f) => f.endsWith(".html"))) {
    const t = readFileSync(f, "utf8");
    assert.deepEqual(t.match(/<script\b[^>]*>[^<]*/gi), ['<script src="/look.js">', '<script src="/copy.js" defer>'], f);
    assert.doesNotMatch(t, /<style\b|\sstyle=/i, f);
  }
  // Other platforms may only be named as previews or planned, never as finished (0.4 ships unsigned Windows and macOS previews on the GitHub release).
  for (const t of [h, read(on, "index.html"), read(on, "repo.html"), read(on, "privacy.html"), read(v04, "index.html"), read(v052, "index.html"), read(v052, "privacy.html")]) for (const m of t.matchAll(/\b(Windows|macOS)\b/g)) assert.match(t.slice(m.index, m.index + 160), /planned|preview/, `${m[0]} named without "preview" or "planned"`);
  // One self-hosted font, preloaded, and the stylesheet points at the same hashed file.
  const font = h.match(/<link rel="preload" href="([^"]+\.woff2)" as="font"/)?.[1];
  assert.ok(font && existsSync(join(off, font)), "preloaded font file");
  assert.ok(files(off).filter((f) => f.endsWith(".css") && !f.startsWith(join(off, "themes/"))).some((f) => readFileSync(f, "utf8").includes(font)), "css uses the preloaded font");
});

test("no external origins except upstream credit links", () => {
  for (const d of [off, on, prev, v04, v052, v060, v070, v075, v076, droid]) for (const f of own(d).filter((f) => /\.(html|css|svg|xml|txt)$/.test(f))) {
    for (const m of readFileSync(f, "utf8").replace(/\/\*![\s\S]*?\*\//g, "").matchAll(/https?:\/\/([^\s"'<>)\\/]+)/g)) assert.ok(ALLOWED.has(m[1]), `${f}: ${m[1]}`);
  }
});

test("no personal data patterns", () => {
  const bad = /\/home\/|\/Users\/|[\w.+-]+@[\w-]+\.[a-z]{2,}|(?:api[_-]?key|secret|token|password)\s*[=:]\s*\S{8,}|\b[a-f0-9]{32,}\b|account_id/i;
  // The repository signing key id is public by design.
  for (const f of own(on).filter((f) => /\.(html|css|svg|xml|txt)$/.test(f))) assert.doesNotMatch(readFileSync(f, "utf8").replaceAll("5204B42AF768DE210D4979E397FA02EFCF1A4E3B", ""), bad, f);
});

test("_headers carries the strict CSP and no-transform", () => {
  const h = read(off, "_headers");
  assert.match(h, /Content-Security-Policy: default-src 'none'; style-src 'self'; manifest-src 'self'; img-src 'self' data:; font-src 'self'; script-src 'self';/);
  assert.match(h, /frame-ancestors 'none'/);
  assert.doesNotMatch(h, /unsafe-eval|unsafe-inline/);
  for (const k of ["Strict-Transport-Security", "Referrer-Policy: no-referrer", "X-Content-Type-Options: nosniff", "Permissions-Policy", "no-transform"]) assert.ok(h.includes(k), k);
  // Repository files: each rule comes after the global block, detaches its Cache-Control and sets one value.
  const rule = (path) => h.match(new RegExp(`^${path.replace(/[.*]/g, (c) => "\\" + c)}\\n  ! Cache-Control\\n  Cache-Control: ([^\\n]+)`, "m"))?.[1];
  for (const p of ["/repo/ARCH-GPG-KEY", "/repo/*.db", "/repo/*.db.sig", "/repo/*.files", "/repo/*.files.sig"]) assert.equal(rule(p), "no-cache, no-transform", p);
  for (const p of ["/repo/*.pkg.tar.zst", "/repo/*.pkg.tar.zst.sig"]) assert.equal(rule(p), "public, max-age=31536000, immutable, no-transform", p);
  for (const p of ["/repo/NOCTURNE-GPG-KEY*", "/repo/deb/dists/*", "/repo/rpm/nocturne.repo"]) assert.equal(rule(p), "no-cache, no-transform", p);
  for (const p of ["/repo/deb/pool/*", "/repo/rpm/*.rpm"]) assert.equal(rule(p), "public, max-age=31536000, immutable, no-transform", p);
  assert.ok(h.lastIndexOf("/repo/rpm/repodata/repomd.xml*") > h.indexOf("/repo/rpm/repodata/*\n"), "repomd.xml (no-cache) overrides the immutable repodata rule");
  assert.ok(h.indexOf("/repo/") > h.indexOf("/*\n"), "repo rules follow the global rule");
});

test("size budget", () => {
  const css = files(off).filter((f) => f.endsWith(".css") && !f.startsWith(join(off, "themes/")));
  assert.equal(css.length, 1, "one stylesheet");
  const total = [join(off, "features.html"), ...css].reduce((n, f) => n + gzipSync(readFileSync(f)).length, 0);
  assert.ok(total <= 60 * 1024, `features html+css gzip ${total}`);
  assert.ok(statSync(join(off, "og.jpg")).size <= 250 * 1024, "og.jpg stays under the 300 kB some scrapers allow");
  // Hero requests: eager images only; everything else lazy.
  for (const f of ["home.html", "features.html"]) {
    const imgs = [...read(off, f).matchAll(/<img\b[^>]*>/g)].map((m) => m[0]);
    assert.equal(imgs.filter((i) => /loading="eager"/.test(i)).length, 1, `${f}: only the opening picture loads eagerly`);
  }
});

test("images: every srcset file exists, 800 and 1600 px variants, sizes everywhere", () => {
  const h = read(off, "index.html");
  const imgs = [...h.matchAll(/<img\b[^>]*>/g)].map((m) => m[0]).filter((i) => i.includes("srcset="));
  assert.ok(imgs.length >= 14, `images ${imgs.length}`);
  let top = 0;
  for (const i of imgs) {
    const w = +i.match(/\bwidth="(\d+)"/)[1], ht = +i.match(/\bheight="(\d+)"/)[1];
    const set = [...i.match(/srcset="([^"]+)"/)[1].matchAll(/(\S+) (\d+)w/g)].map((m) => ({ url: m[1], w: +m[2] }));
    assert.ok(set.length >= 2 && /\bsizes="/.test(i), i);
    for (const c of set) {
      const f = join(off, c.url.replace(/^\//, ""));
      assert.ok(existsSync(f), f);
      const b = readFileSync(f);
      const pw = b.toString("latin1", 12, 16) === "VP8 " ? b.readUInt16LE(26) & 0x3fff : 0;
      assert.equal(pw, c.w, `${c.url} declared ${c.w}w`);
      assert.ok(c.w <= 1600);
      top = Math.max(top, c.w);
    }
    assert.equal(Math.max(...set.map((c) => c.w)), w, "width attribute is the largest variant");
    assert.ok(ht > 0);
  }
  assert.equal(top, 1600, "the 1600 variant is the largest served");
  // Screenshots are served at 800 and 1600 px wide (static/screens, scripts/capture/publish.sh); the opening is the one fetchpriority=high image.
  assert.equal(imgs.filter((i) => /fetchpriority="high"/.test(i)).length, 1);
  assert.equal(imgs.filter((i) => /loading="lazy"/.test(i)).length, imgs.length - 1);
  for (const f of ["app-home", "app-movies", "app-detail", "app-player", "app-appearance", "dash-home", "dash-queue", "dash-users", "android-home", "android-show", "android-tv"]) assert.ok(imgs.some((i) => new RegExp(`${f}-\\d+\\.`).test(i)), f);
});

test("themes gallery of app 0.7.8 and older: the index is valid and every file is served and matches its checksum", () => {
  const idx = JSON.parse(read(on, "themes/index.json"));
  assert.equal(idx.version, 1);
  assert.ok(idx.themes.length >= 7);
  const ids = new Set();
  for (const t of idx.themes) {
    assert.match(t.id, /^[a-z0-9][a-z0-9-]{0,39}$/);
    assert.ok(!ids.has(t.id), `duplicate ${t.id}`); ids.add(t.id);
    for (const k of ["name", "description", "author", "licence", "min_version"]) assert.ok(t[k] && typeof t[k] === "string", `${t.id} ${k}`);
    assert.ok(["official", "community"].includes(t.kind), t.id);
    // Relative addresses on the site's own host: the app refuses anything else.
    assert.equal(t.css, `${t.id}/theme.css`); assert.equal(t.preview, `${t.id}/preview.webp`);
    const css = readFileSync(join(on, "themes", t.css));
    assert.equal(createHash("sha256").update(css).digest("hex"), t.sha256, t.id);
    assert.equal(css.length, t.size); assert.ok(css.length <= 256 * 1024);
    const prev = readFileSync(join(on, "themes", t.preview));
    assert.ok(prev.length < 150 * 1024, `${t.id} preview is ${prev.length} bytes`);
    assert.equal(prev.subarray(0, 4).toString(), "RIFF"); assert.equal(prev.subarray(8, 12).toString(), "WEBP");
  }
  assert.ok(idx.themes.filter((t) => t.kind === "official").length >= 7);
});

test("the home page: its sections, drawn art only, and the version gates of the parts", () => {
  const h = read(on, "home.html");
  for (const id of ["app", "server", "gateway", "direct", "requests", "privacy", "install", "faq"]) assert.ok(h.includes(`<section id="${id}"`), id);
  assert.ok(h.includes("The room goes dark. Your library lights up."));
  assert.doesNotMatch(h, /\.webp/, "no screenshots on the home page");
  for (const m of h.matchAll(/<img\b[^>]*src="([^"]+)"/g)) { assert.match(m[1], /^\/art\/[a-z-]+\.svg$/); assert.ok(existsSync(join(on, m[1])), m[1]); }
  assert.ok(!read(v060, "home.html").includes('id="gateway"') && read(v070, "home.html").includes('id="gateway"'));
  assert.ok(!read(v070, "home.html").includes('id="server"') && read(v075, "home.html").includes('id="server"') && !read(v075, "home.html").includes('id="direct"'));
  assert.match(h, /<button[^>]*data-copy="one-line"[^>]*hidden/, "the copy button waits for its script");
  assert.doesNotMatch(read(off, "home.html"), /data-copy/);
});

test("direct play only is a promise of the server after 0.8.2, and marked until then", () => {
  assert.ok(read(v076, "home.html").includes("Next server release") && read(v076, "home.html").includes("still converts with ffmpeg"));
  const next = build(true, "0.7.9", "0.8.3");
  const t = read(next, "index.html");
  assert.doesNotMatch(t, /Next server release|still converts|converts only what it must|converted on the fly|transcode fallback/);
  for (const s of ["As good as the file is.", "NOCTURNE plays directly only", "Plays the original", "the server sends every file as it is"]) assert.ok(t.includes(s), s);
});

test("install.sh is the installer script, byte for byte, and the released Install section offers it", () => {
  const script = readFileSync(join(ROOT, "../scripts/get-nocturne.sh"), "utf8");
  assert.equal(read(on, "install.sh"), script, "website/static/install.sh must equal scripts/get-nocturne.sh (cp scripts/get-nocturne.sh website/static/install.sh)");
  assert.ok(script.startsWith("#!/bin/sh\n"));
  assert.ok(read(on, "_headers").includes("/install.sh"));
  const h = read(on, "index.html");
  assert.ok(h.includes("curl -fsSL https://nocturne.ifsvivek.in/install.sh | sh"), "one-line installer in Install");
  assert.ok(h.includes("desktop app, the server, or both"));
  assert.doesNotMatch(read(off, "index.html"), /install\.sh/, "the installer command is gated like the other install commands");
});

test("the brand files are the generated ones, and no blue is left", () => {
  const same = (a, b) => assert.equal(readFileSync(join(ROOT, a), "utf8"), readFileSync(join(ROOT, "..", b), "utf8"), `${a}: run python3 brand/gen_tokens.py or gen_marks.py`);
  same("src/tokens.css", "brand/tokens.css");
  same("static/look.js", "brand/look.js");
  same("static/favicon.svg", "brand/favicon.svg");
  same("static/icon.svg", "brand/svg/app-icon.svg");
  assert.doesNotMatch(readFileSync(join(ROOT, "src/app.css"), "utf8"), /#[0-9a-f]{3,8}\b|76 141 255/i, "colours come from tokens.css");
});
