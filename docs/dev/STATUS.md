# NOCTURNE: development status

Maintainer working notes for the public tree. User-facing status is in
[FEATURES.md](../FEATURES.md) and [QA_REPORT.md](../QA_REPORT.md); plans are in [ROADMAP.md](../ROADMAP.md).

## Release state

**0.7.0 is the latest release (2026-11-27)**: the gateway (one Jellyfin-compatible address for Jellyfin apps, Linux only) and the Requests hub (Discover, requests without Seerr, Radarr and Sonarr). Before it 0.6.0 (2026-11-21; player choice, Calendar, Seerr requests, the themes gallery), then 0.5.2 (2026-11-20; theme engine on by default, servers in their own look, Theme Studio, Glass, Update now), 0.5.1 and 0.5.0 (2026-11-19), 0.4.0 (2026-11-18) and 0.3.0. Published: GitHub release (tarball, .deb, .rpm, Windows setup.exe and zip, macOS .dmg and `.tar.gz`, best-effort AppImage), signed pacman, apt and dnf repositories at `https://nocturne.ifsvivek.in/repo`, the website, and the signed update manifest. Contents: [CHANGELOG.md](../../CHANGELOG.md); per-feature status in [FEATURES.md](../FEATURES.md). Release flow: [PACKAGING.md](../PACKAGING.md#releasing) (CI builds and drafts, the maintainer signs repositories and update artifacts locally). Gate: `scripts/ci-checks.sh` (fmt, clippy `-D warnings`, tests, `cargo deny`, secret scan of the tree and history).

What 0.5 added: native CSS themes with layout on named parts (`crates/core/src/customize/`, Themes page in `crates/app/src/app/themes.rs`, Marquee and Feed examples, a theme per server); Server UI per server (`core/server_ui.rs`, `app/server_ui.rs`; home-sections editor behind `allow_server_writes`); in-app updates (`core/update.rs`, `core/update_install.rs`, signed with a separate ed25519 key); Linux Wayland-only; apt and dnf repositories; Windows and macOS previews; real text editing in every field; built-in Trakt client id; headless test-session scripts. 0.5.1: the macOS update tarball, theme import creating a new theme (`customize::import_name`), a steadier `scripts/headless-input-check.sh`.

## Unreleased: Settings redesign and elevation

Settings is a sidebar of sections beside the section's cards (`app/settings.rs`); the row to section mapping, the cross-section search and the list navigation are pure in `core/settings.rs` (`Section`, `order`, `search`, `nav_row`, `summary`) with unit tests. New sections are a `Section` variant with its rows (every row must be in exactly one, tested) and an icon in `sec_icon`; a section may have no rows and draw its own cards (About, Gateway's panels). Elevation tokens (`SHADOW_RAISED`, `SHADOW_OVERLAY`, `style::card` / `style::panel`), the opaque header and `widget::empty_state` are shared by every screen (docs/DESIGN.md).

## 0.7.5 (in progress): NOCTURNE server

Plan: [SERVER_PLAN.md](SERVER_PLAN.md), API: [docs/api/openapi.yaml](../api/openapi.yaml). Built (worker A): `crates/server` with the module framework, auth (setup, sessions, API keys, local admin over the unix socket), listeners, config sections, redb store, dashboard embedding, CLI and `install`; the library manager (decision rules, import, naming, queue, jobs), the downloads module on `nocturne-torrent`, the indexer adapter over `nocturne-indexer`, native requests; `crates/arr-types`. Tests: unit, `tests/api.rs`, `tests/flow.rs` (movie, episode, album, book end to end with fakes), `tests/openapi.rs`. Security review 2026-11-28: [SERVER_PLAN.md](SERVER_PLAN.md) section 9 (nine findings fixed with tests in `crates/server/tests/security.rs` and `crates/gateway/tests/security.rs`, open items listed). Open: gateway, tunnel, discovery and sources modules (gateway worker), storage (storage worker), dashboard files, desktop client; moving Seerr and the external Radarr / Sonarr connections into the server; a real-indexer manual test by the maintainer; `update` only reports.

Desktop client (app worker): `core/server_client.rs` (server list `nocturne-servers.toml`, tokens in the keyring as `nocturne-server|<url>`, typed REST over the unix socket or HTTP through the bridge, `/api/v1/events` over a reqwest upgrade with backoff, unit tests including calls over a unix socket); `app/servers.rs` (Settings > NOCTURNE Servers, a `Section` without rows, and the event subscription, which exists only while an active server answered) and `app/server_pages.rs` (Downloads, Library, Requests, Storage, Sources (check, on / off), Gateway (address, Quick Connect approval, API keys, devices), each only while its module runs; header button "Server" in both headers). Debug QA keys: `settings-sec-<n>`, `server-<page>`, `server-fill` / `-check` / `-signin`, `server-use-local`, `server-releases-<id>`. Debug captures (`NOCTURNE_SNAP`) wait until the newest view is drawn: a screenshot renders the last draw's layers, and a rebuild in between had dropped the text they point to. Settings > NOCTURNE Servers asks a server with the discovery module for NOCTURNE servers on its network ("Found on your network", Add fills the add card). Not yet: a tunnel page, adding sources from the app (the dashboard does it), sending Discover requests to the server's requests module.

QA fixes after the 0.7.5 package QA (2026-11-28): torrent engine settings in `[downloads]` (port, interface, DHT on, LSD and UPnP off, limits, active counts; a start-time change restarts the engine) in the dashboard Settings and, for DHT/LSD/UPnP, the app's Downloads page; the dashboard keeps module states from `/status` and health events and never calls a stopped module's routes (checked in headless Chromium with modules off, on and a failed tunnel: no console errors); full Servers page with Quick Connect (step 2 answers 202 while pending); gateway status `addresses` (every LAN address); tunnel `trusted_proxy_missing` with a one-click fix, and the trusted proxy gets only the global connection cap; storage agent re-key over `PUT /storage/roots/{id}`; binary size units everywhere. PEX cannot be switched off: librqbit 9.1 has no option for it.

## 0.7.0: Requests hub (Discover, native requests, Radarr and Sonarr)

Built: the header's Requests entry (top right, `app/header.rs` and `header_tree.rs`), the Discover view (`core/discover.rs` pure, `core/discover_fetch.rs` reads from Seerr, TMDB with the user's key, Trakt and Radarr / Sonarr lookup; `app/discover.rs` and `discover_view.rs`), the native request list (`core/wishlist.rs`, `$XDG_DATA_HOME/nocturne/wishlist.json`) and the optional Radarr and Sonarr connection (`crates/arr`, keys in the keyring, `ArrConfirmed` minted only in `nat_confirm`). Verified with headless screenshots against `scripts/mock-requests.py` (mock TMDB, Seerr, Radarr, Sonarr). Not yet run against real throwaway services: Docker was not running, so `scripts/test-arr.sh` and the new live tests (`crates/arr/tests/live.rs`, `discover_lists_and_filters_read_through_seerr`) are untested; Sonarr's season-monitoring body (no `monitor` preset, the `seasons` flags decide) needs confirming against a real Sonarr 4.

## 0.5.2 in progress: the theme engine

Glass (built-in theme, `crates/style/themes/glass.css`) and its app features are in: the Home hero carousel (`app/hero_ui.rs`, slides from `Home::compute_slides`, timer from the root tick, leaving slide faded by an in-place scene edit), expandable hero description, skeleton hooks, `data-scrolled` header scrim. Known limits: strips use one fixed gutter (stage-1 `.row padding`, no `@media`), slides do not fade in (only the leaving one fades out), favourites are not a hero source on Home.

On the branch `theme-engine` (cargo feature `theme-engine`, a default feature since 0.5.2; `--no-default-features` and `NOCTURNE_ENGINE_UI=0` give the hand-written screens): the engine (`crates/style`, step B) and Home plus the shared header as element trees (`app/home_tree.rs`, `app/header_tree.rs`, `app/engine_ui.rs`, `crates/style/themes/default.css`, step D) with pixel parity to the hand-written pages, numbers and what differs in [THEME_ENGINE_PLAN.md](THEME_ENGINE_PLAN.md) section 10. Step E adds the library grid (virtual container, targeted picture updates, 5,000 items) and the search overlay (`app/browse_tree.rs`, `app/search_tree.rs`; section 11), plus Page Up/Down/Home/End on grids. `scripts/headless-parity.sh` repeats the comparison. Step F2 adds the Detail page and the player's controls bar as trees (`detail/detail_tree.rs`, `detail/engine.rs`, `player/bar_tree.rs`) and the Spotlight starter (`crates/style/themes/spotlight.css`): section 12. Step F3 is the Theme Studio (`app/studio.rs`, `app/studio_view.rs`, `crates/style/src/{inspect,css_edit}.rs`): pick mode over the live engine screens, an edit panel with grouped controls, "this element only" or "all like this", undo/redo, a raw CSS tab in sync both ways, starters, save/apply/export; [CUSTOMIZATION_PLAN.md](CUSTOMIZATION_PLAN.md) section 17.

Jellyfin layout mode is built (THEME_ENGINE_PLAN section 14; `app/jf`, `detail/jf_detail.rs`, `core/webcss.rs`); `scripts/theme-conformance.sh --default` renders every listed theme side by side with jellyfin-web.

## Still open after 0.5.2

- The updater end to end from a published release (tested with unit and integration tests and a local server); the macOS update path has never run on a Mac.
- Windows and macOS previews on real hardware (build, keyring, mpv IPC, paths, SmartScreen / Gatekeeper behaviour); signing certificates. Unreleased: Windows fixes from the first real-PC (VM) test: bundled fonts, non-blocking mpv IPC with a property cache, in-window video through a child window (all written and cross-checked, to be run on Windows).
- Pointer-only theme actions (Keep, Reset, assigning a per-server theme by click), hover zoom with a real pointer; Server UI against a server with real branding CSS and with several servers; a theme from the Jellyfin web.
- Carried from 0.4: HDR on an HDR display, couch mode with a real gamepad and on a TV, remote control from a phone app, the .deb and .rpm on full desktop installs; Flatpak is undecided.
- Calendar (unreleased): verified on a throwaway demo server and a fake Trakt reply, not against a real Trakt account; in a server's own layout it shows the plain list page, not exercised against a live web client.
- Live Trakt scrobble and import were verified in 0.4 against a real account; one-click connect with the built-in id is verified.

## 0.7.0: the gateway

Plan and decisions: [GATEWAY_PLAN.md](GATEWAY_PLAN.md). Done on the branch: the foundation (router, sign-in, ids, control socket, TLS, discovery), the merged session table with remote control and the `/socket` WebSocket (`crates/gateway/src/{sessions,ws}.rs`, tested in process with two native clients and with a mock server; live forwarding test in `crates/gateway/tests/live.rs`, throwaway server only), Settings > Gateway (`app/gateway.rs`, headless screenshots checked), the systemd user unit writer and the installer change that ships `nocturne-gateway` with updates. Hardening pass (2026-11-27): security review table in [GATEWAY_PLAN.md](GATEWAY_PLAN.md) section 10 with new tests in `crates/gateway/tests/security.rs`; jellyfin-mpv-shim 3.3.0 was driven end to end through the gateway (`tests/live_shim.rs`, throwaway servers, headless session): sign-in, Play of a merged movie and of a local film, Pause, Seek, Unpause, Stop all worked. Open: a real phone or TV client.

## Next: 0.8

Add-ons (see [ROADMAP.md](../ROADMAP.md)); order and scope are the maintainer's call, nothing starts without a go-ahead. Small compatibility fixes listed in [ROADMAP.md](../ROADMAP.md) can go first.

## Debug hooks for QA

Themes: `NOCTURNE_KEYS=open-themes@ms,theme-safe@ms,layout-all@ms,layout-2@ms (cycle whose UI),theme-path@ms,theme-import@ms,theme-preview@ms,theme-apply@ms` with `NOCTURNE_THEME_FILE=/path/x.css`. Themes gallery (0.6): `gallery-official@ms,gallery-community@ms,gallery-mine@ms,gallery-refresh@ms,gallery-install-<id>@ms,gallery-apply-<id>@ms` with `NOCTURNE_THEMES_URL=http://127.0.0.1:<port>/themes/index.json` (debug builds, loopback only) serving `website/static` after `scripts/themes-index.py`. Server UI: `NOCTURNE_KEYS=cycle-filter@ms,layout-1@ms,sections-1@ms,sec-down-0@ms,sec-save@ms`. Real keyboard input: `scripts/headless-session.sh` and `scripts/headless-input-check.sh`.

## Decisions

- Linux first, Wayland only (Arch is the primary tested platform; .deb and .rpm are install-tested in containers). macOS and Windows are unsigned previews built and smoke-tested in CI but never run on real hardware, so neither is claimed as supported ([PLATFORMS.md](../PLATFORMS.md)). Platform-specific code stays inside the seams listed there.
- Iced replaced GPUI; the reasons are in [DECISIONS.md](../DECISIONS.md). `vendor/xattr` and the `[patch]` that only GPUI needed are gone.
- Sources are a two-variant enum (Jellyfin, Local) behind one catalog ([SOURCES.md](../SOURCES.md)); Jellyfin is the first media source, not the last; UI copy avoids hard-coding the product name where practical.
- Planned for 0.9 (ROADMAP): Live TV/DVR, DLNA, acting as a cast target, gapless music.
- Read-only by default: every server change sits behind one master setting (`allow_server_writes`, default off), routed to the item's origin server. Local files are never modified. See [WRITES.md](../WRITES.md).
- `crates/jellyfin` is GET-only (enforced by `crates/jellyfin/tests/readonly.rs`); admin writes live in `crates/jellyfin-admin` behind a `Confirmed` token; user-scope writes in `crates/jellyfin-user`.
- Tests that write run only against a throwaway Jellyfin (`scripts/test-jellyfin.sh`) and must use isolated `XDG_CONFIG_HOME`/`XDG_DATA_HOME` (`scripts/run-isolated.sh` does this) and an explicit `NOCTURNE_JF_URL`. Never type real credentials into a test window.
- Package and install tests run locally in containers; release artifacts are built by `release.yml` on GitHub runners and the repositories and update artifacts are signed locally ([PACKAGING.md](../PACKAGING.md#releasing)). No history rewrite or force-push.

## Known follow-ups

- Not verified live: several newer player features (resume prompt, A-B loop, audio device list, external subtitles, subtitle presets), 401 mid-session and offline banner on a real server, multi-season data.
- Linux packages are built from one binary compiled in a `debian:stable` container (glibc 2.41); older distributions may refuse to start it.
- In-window video is SDR; the HDR pop-out window is in 0.4 but unverified on an HDR display ([HDR.md](../HDR.md)).
- Screen-reader support is limited by Iced; re-evaluate when it improves.
- 0.4 online details / subtitles: built and unit-tested against a loopback mock; needs a real TMDB key and OpenSubtitles key to verify live; the player loads `LocalBackend::subtitles_of` and offers the finder in its Subtitles menu (checked live with a mock-downloaded file).
- 0.4 offline copies (`core/download`, `app/downloads.rs`): verified live on a throwaway server (movie, episode batch, interrupted download resumed with Range, copy merges as "2 sources", local copy plays). Not checked: a server that really denies downloads (mapped from 403, unit-tested), exFAT/FAT targets (no hard links: falls back to a checked rename), very large files.
- Local scans hold the local library's write lock, so reads of that source wait during a scan (note in `core/folders.rs`).
- `scripts/test-jellyfin.sh`: reject any `..` in `NOCTURNE_JF_TEST_DIR` before `reset` removes the directory.
- Player: mpv's own window key bindings stay active in the external-mpv fallback.
- `crates/jellyfin-user` live test `playback_reporting_sets_resume_then_played` assumes the first movie is a 2 s clip.
- Gaps in the admin section and other media types: see [ROADMAP.md](../ROADMAP.md).
