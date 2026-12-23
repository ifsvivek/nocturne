# Features

What NOCTURNE does today. Items marked (partial) work with the limits stated; items under Not implemented do not exist yet. How each feature was checked is in [QA_REPORT.md](QA_REPORT.md), planned work is in [ROADMAP.md](ROADMAP.md), and which features change data on a server is in [WRITES.md](WRITES.md).

## Sources

- First-run setup: local folders, a Jellyfin server, a NOCTURNE server, or a mix. A NOCTURNE server on this computer is used with one click (no password over its local socket), servers found on the network are listed, and any address can be typed; a Jellyfin address that is really a NOCTURNE server or its gateway is recognised and offered as such. It can be repeated from Settings > Run setup again.
- With nothing to browse, Home and the library pages show one button, "Add a server or a folder", which opens the setup walkthrough, instead of loading placeholders.
- One window: starting NOCTURNE again raises the running one.
- Several Jellyfin servers at once, each with its own account. A source that is signed out or offline never blocks the others; a quiet banner shows it and the app retries with backoff.
- Settings > Sources: status, sign in again, rescan, enable or disable, priority order, remove (it says what is deleted).
- One catalog: Home, browsing and search merge all sources. A header filter narrows to one source, and small marks show where an item lives.
- Duplicates appear once when provider ids (IMDb, TMDB, TVDB) agree, or when series id, season and episode agree. Title alone never merges.
- A versions and sources picker on the detail page lists a server's own versions and the copies in other sources, with "Always prefer this source".
- Server UI per server (Settings > Sources > UI): Home in that server's own section order with its My media row, library order and hidden libraries, in NOCTURNE's own look. A home sections editor can reorder and switch sections; it writes back only the home section entries and needs server changes on. Live TV and recordings rows, audio and book continue rows and plugin pages of the web client are not shown.
- An optional extra HTTP header per server, stored in the keyring.

## Local library

- Add folders with the portal chooser or a typed path. Scans show progress and can be cancelled; unplugged drives show as unavailable.
- Metadata comes from file names, `.nfo` files (cast with roles, directors, writers, studios, tags, collection, dates and ratings), sidecar artwork, and `ffprobe` when it is installed. Unmatched files are listed and can be matched by hand.
- Online details are opt-in per source: TMDB (your own key), TVmaze, and MusicBrainz with Cover Art Archive. Unclear matches are listed, never guessed ([METADATA.md](METADATA.md)).
- Subtitle download from OpenSubtitles (your own key, opt-in), stored in NOCTURNE's folder.
- Offline copies: download a server movie, episode, season or show to this computer. Downloads are resumable and appear as a second local source.
- Smart collections: saved rules over every source (watched state, genres, years, rating, added within N days, resolution, runtime, sources). Resolution rules apply to servers only.
- Resume position and watched state for local files are kept in NOCTURNE's own data. Your files are never modified, moved or deleted.
- Optional shared watched state across sources, matched by provider ids only and write-gated.

## Browsing

- Home with a hero carousel, Continue Watching, Next Up and latest rows per library. Latest rows include new episodes of existing shows, and Play on a show card starts the next unwatched episode.
- Library views with a paged grid, sort, filters, A-Z jump and poster, thumb or list layout.
- Genres, Studios, Years and Tags tabs; Collections, Playlists and Favourites pages, all under the header's "My stuff" menu together with the Calendar and your smart collections.
- Search with Ctrl+K or `/`: grouped results, type chips (All, Movies, Shows, ...) to narrow them, and recent searches.
- Calendar ("My stuff" menu, or `c`): month, week and agenda views of upcoming episodes from every signed-in server and, when Trakt is connected, your Trakt calendar. Each entry has a poster, season and episode, title and the air time in your time zone; it is marked on your server (playable now), airing soon (a server has the show) or not on your servers (Trakt only), and Enter or a click plays it or opens the show. Weeks start on Monday. Servers only know the date for most episodes (shown without a time); a server lists upcoming episodes from yesterday on, so earlier days of the current month are empty. An optional Home row "Coming this week" (Settings, off by default) lists the next seven days from your servers. A server's own layout (Jellyfin layout mode) shows a plain list version of the page. Read only; a request button for shows you do not have comes with Seerr.
- Detail pages for movies, series (logo hero, season tabs, episode grid), episodes and people, with cast, similar items, extras, media info, ratings, chapters and "Included in" collections.
- Images use blurhash placeholders and a size-capped disk cache.
- Breadcrumbs, back and forward, Esc and Backspace.
- Photos (partial): viewer with previous, next and zoom; folders open as grids.
- Music (partial): browsable, with a queue (Play next, Add to queue, reorder, remove, shuffle, repeat). There is no album-art queue view.

## Playback

- Video plays inside the app window through libmpv with hardware decoding on Wayland. An external mpv window is the fallback. Settings > Video player > Player can send video to VLC or to mpv's own window instead (each only when installed); VLC is controlled over a loopback interface with a random password, keeps resume, progress and Trakt, and has no subtitle or audio menus of its own in the app.
- libmpv is loaded at run time. Without it the app still starts, falls back to the `mpv` program, or says what to install.
- A loading overlay fills as the stream buffers.
- HDR video is tone-mapped to SDR in the window. An HDR pop-out window (mpv `gpu-next`, fullscreen) has an Ask, SDR or Pop-out setting. It needs HDR hardware and has not been tested on an HDR display ([HDR.md](HDR.md)).
- Seek bar with chapters and trickplay thumbnails, volume, fullscreen and a mini player (a 640x360 window with only the picture; a tiling compositor keeps its own window size, so there only the controls hide).
- Audio and subtitle menus with delay and styling, a secondary subtitle, speed, aspect and picture controls. Audio and subtitle language are remembered per show. Menus open from the keyboard (T, V, O). Every file plays directly, never as a transcode: a subtitle or audio track the player cannot decode is reported ("This subtitle version is not supported on this device", "This audio format is not supported on this device").
- Skip intro and credits, next-episode autoplay, a queue panel, a playback info overlay, a key help overlay, a context menu and screenshots.
- MPRIS media controls and idle inhibit on Linux.
- Resume position, and progress, watched and favourite sync (needs server changes on).
- Playback reports state the real play method and media source, show a notice on failure, and retry the final "stopped" once.
- Network buffering watermarks ([buffering.md](buffering.md)).
- Seerr requests (opt-in): sign in to your Seerr server, request movies and shows that are not in your library from Search (seasons for shows), follow and cancel them on the Requests page; see [WRITES.md](WRITES.md).
- Requests in the header (top right, next to Search) when a Seerr server is signed in or "Requests without a Seerr server" is on. The Requests page has My requests and Discover: browse trending, popular and upcoming movies and shows, search, filter by movies or shows, genre and year, with a poster card per title showing its year, rating and status (Available on your servers, Pending, Requested, Queued, Downloading, Not requested) and a Request button that opens the usual confirmation dialog (with the season choice for a show). A title any source has (matched by TMDB, IMDb and TVDB ids) shows Available and opens its page. Discover reads from your Seerr server, else your own TMDB key, else Trakt; Radarr or Sonarr alone can search by name. With nothing connected it says what to connect.
- Requests without Seerr (opt-in, Settings > Requests): a list kept on this computer. A request turns Available by itself when its title (or the requested seasons) appears on any source, with a small notice. Optionally connect your own Radarr and Sonarr (address plus API key in the keyring, quality profile and root folder chosen from what the service lists) and a request is also added there, after the confirmation dialog; its status follows the service. See [WRITES.md](WRITES.md).
- Trakt (opt-in): one-click connect, scrobbling and watched-history import ([TRAKT.md](TRAKT.md)).
- Remote control from other Jellyfin apps (partial): opt-in, needs server changes on. Checked against a throwaway server, not from a phone app.
- Couch mode (partial): a 10-foot layout with keyboard, remote-key and gamepad navigation. It has not been tried with a real gamepad or TV.

## Accounts

- Sign in with username and password or Quick Connect; sign out; change your own password.
- Authorize another device with Quick Connect; a read-only list of this account's devices.
- Tokens are stored in the system keyring, one per server account, and restored on launch.
- Switch between remembered accounts of a server without a password. A "Who's watching?" picker appears at launch when a server has two or more, and a default profile can skip it.
- Own profile image, display language, add account, forget account.
- Watch together (SyncPlay): create, join and leave groups; play, pause, seek, stop and next stay in step across members. Press `g`. Needs server changes on ([syncplay.md](syncplay.md)). A NOCTURNE server hosts such groups too, for its own accounts and for Jellyfin apps signed in to its gateway.
- Playlists you own: create, add items or albums, remove, reorder, rename and delete; "Add to playlist" is also on every card (the "+" chip), on episode rows and on the `p` key. Collections are read only.
- Live refresh: a server's library, watched-state and scan messages (a WebSocket per signed-in server, listen only) refresh Home, the library page at its top and the detail page in place; the header shows "Scanning 42 %" while a server scans.
- Search narrows by type, genre and decade.
- A developer API-key mode through environment variables adds a transient source that is never saved and refuses all writes.

## Appearance and settings

- One built-in look, black with one red accent ([DESIGN.md](DESIGN.md), [BRAND.md](BRAND.md)). Settings > Appearance picks the mode (System, Light or Dark), one of eight accent colours and the glass effect on or off. Since 2.0 there are no custom themes, no Theme Studio, no themes gallery and no custom CSS; a server's own web look (branding CSS, Jellyfin layout mode) is not drawn either.
- Settings is a two-pane page (0.7.5): a sidebar of sections with icons and a search field (or `/`) that filters rows across all sections, and the selected section's rows in cards; Tab and Shift+Tab move between sections, and narrow windows drill into one section.
- Settings cover server changes, progress sync, buffering, grid density, home sections, home banner, language preferences, and reduce motion (follows the desktop).
- Real text editing in every field: selection with mouse and keyboard, copy, cut and paste.

## Admin

Administrator accounts only. The admin screens are view-only while server changes are off, and every write goes through a confirmation dialog.

- Dashboard, activity, devices, sessions, logs, backups (list) and plugins (view).
- Users: create, disable, delete, admin flag, password reset. Access and limits per user: library access, feature switches, parental rating, tags, bitrate and session limits, sign-in lockout, profile image.
- Libraries: add, rename, remove, scan, folders, real-time monitor, trickplay and chapter images, NFO saving, embedded titles, providers (order and on or off per library and item type), refresh interval.
- Scheduled tasks: run, stop, and edit triggers.
- Trickplay, General, Metadata, Resume and Streaming settings of a Jellyfin server. Its transcoding settings are shown and three fields can be edited; NOCTURNE itself never transcodes.
- Branding: login message, custom CSS, splash screen.
- Networking (safe subset): ports, bind addresses, LAN networks, remote access, UPnP, discovery, IPv4 and IPv6, with typed confirmation and a lock-out warning. Base URL, HTTPS and certificates, proxies and IP filters are view only.
- Plugins: enable, disable, uninstall, install from the catalog; takes effect after a restart. Plugin repositories: add, enable, disable, remove.
- API keys: create and delete. Server restart.

## Updates

- At most one check a day (setting `check_updates`, on by default).
- Package-managed installs (pacman, apt, dnf) show the update command. Where PackageKit is running, the banner also offers Update now, which updates only the `nocturne` package through the desktop's own password prompt, then offers Restart. NOCTURNE never runs sudo or sees a password.
- Per-user installs (the tarball in a directory you can write, the Windows installer, the macOS app in a writable folder) download, verify and replace themselves, then ask for a restart. The download is checked against its announced size, sha256 and an ed25519 signature before anything is replaced; if any step fails, the current version stays.

## Platform and accessibility

- Responsive full-window layout, keyboard-first navigation, and loading, empty and error states. `?` shows the shortcuts.
- Settings are TOML under `$XDG_CONFIG_HOME/nocturne/` with no secrets on disk.
- Linux is Wayland-only. On an X11-only session NOCTURNE says so and exits.
- Packages: pacman, apt and dnf repositories, a tarball and an Arch PKGBUILD. Windows and macOS are unsigned previews. See [PLATFORMS.md](PLATFORMS.md).
- Accessibility (partial): keyboard navigation and visible focus work; screen-reader support is limited by what Iced exposes.

## Gateway (0.7)

From 0.7.5 the gateway is a module of the server (above); the 0.7 helper below is still built for Settings > Gateway.

- Settings > Gateway starts and stops the optional `nocturne-gateway` helper, shows its status and address (Copy, QR code), the sign-in (a generated password shown once, Quick Connect approval) and the signed-in devices with Revoke. Off by default; with it off nothing runs. Modes: this computer only, local network (plain HTTP, private addresses only) or remote over HTTPS with your own certificate. "Keep running when NOCTURNE is closed" installs a systemd user service (Linux).
- Remote control through the gateway (off by default): apps list the players of every signed-in server and of other gateway clients and send play, pause, seek, next, volume, track and message commands. Commands to a device on a real server also need server changes on. Checked in process, against throwaway servers and with jellyfin-mpv-shim, not yet from the official phone and TV apps.
- One address over everything: your servers and local folders as one library for Jellyfin apps, merged by provider id with one media source per server; streams are proxied (with Range) so no server token, address or file path reaches a client. Everything is played directly, never transcoded; text subtitles are sent as files (see Server below). Watched and resume state is kept in the gateway and forwarded to the item's own server only with the write switches on. A change made directly on a server reaches connected apps after a short delay. Linux only for now: not in the Windows and macOS previews. Details and the security review: [dev/GATEWAY_PLAN.md](dev/GATEWAY_PLAN.md).

## Server

`nocturne-server` is one headless program and one systemd user service, with its own version and releases since server 0.8.0 (the app is released apart). Every module is off until you switch it on, and each can be switched on and off on its own. Linux only for now. Design and API: [dev/SERVER_PLAN.md](dev/SERVER_PLAN.md), [api/openapi.yaml](api/openapi.yaml).

- **Setup and access**: `nocturne-server install` starts the service and prints the dashboard address with a one-time setup code; first-run setup over the network needs that code, so nobody else can claim the admin account. The dashboard and API listen on port 8100, on this computer only by default (local network or HTTPS with your own certificate on request). Sign-in with a password (5 failures per address and name in 10 minutes), session tokens that expire after 30 days unused, and named API keys, each revocable. On the same computer the app and the CLI are the administrator over a private socket, without a password.
- **Web dashboard** (port 8100): Dashboard (module states, queue, disk space), Library, Calendar, Queue, History, Requests, Indexers, Profiles, Storage, Servers, Gateway, API keys and Settings; for administrators (server 0.8.0) Users, Roles, Devices, Activity, Scheduled tasks, Backup & restore, Logs, Notifications and Server info; for everyone a Profile page (own password, API keys and devices).
- **Users and roles** (server 0.8.0): built-in roles Owner, Administrator, Library manager, Member, Restricted / Kids and Guest, plus custom roles made from permissions. Each user has their own library access, parental limit (library folders are rated from their `.nfo` or TMDB), "Allow unrated items" (off by default for Restricted / Kids and anyone with a parental limit) and request quota; users can be disabled, signed out, reset or deleted, and invited with a one-time link where they choose their own password. Every route checks a permission, and a user reaches only their own sessions, API keys, devices, requests and activity. Activity log of sign-ins, failed sign-ins, playback, downloads, requests and every settings, user and role change.
- **Backup & restore** (server 0.8.0): the whole server as one file, restorable on a fresh server instead of first-run setup. It holds no tokens or keyring secrets but does hold user password hashes, so keep it private. **Notifications** by webhook, ntfy or Discord (address in the keyring).
- **Media server of its own** (server 0.8.0): library folders are scanned read-only when added, on demand and every 6 hours; titles are matched by `.nfo` ids or by name and year, files found on disk are recorded (never replaced, moved or deleted), and unmatched folders are listed under Library > Unmatched. The gateway serves them to Jellyfin apps with details, posters, backdrops, logos, cast with photos and episode stills (TMDB with your key, TVmaze, MusicBrainz; cached in the server's data folder, never next to your media) and stream details from ffprobe. A title on a Jellyfin server and in a library folder is one item with two versions. Two copies of one episode are one episode (the largest or highest-resolution copy plays).
- **Direct play only**: a file is always sent as it is, with seeking (`Range`), and never transcoded or remuxed, also when it comes from a Jellyfin server behind the gateway. A device that cannot decode a file cannot play it. Text subtitles (SRT, ASS / SSA, WebVTT, and text `.sub` files) inside the video or next to it (`Movie.en.forced.srt`: language, `forced`, `default`, `sdh`) are sent as SRT, ASS or WebVTT; reading them out of a video and converting ASS or `.sub` needs the system `ffmpeg` (optional, never bundled). `ffmpeg` and `ffprobe` are used for thumbnails, stream details and subtitle conversion, never to play a file. Bitmap subtitles (PGS, VobSub, DVB) are never burned in: a player that decodes them shows them from the video, for any other the track is named "Not supported on this device".
- **Artwork and live updates** (server 1.0.0): when a video has no picture of its own the server cuts one with `ffmpeg` (an episode thumbnail, a backdrop; `[library] generate_thumbnails`, on by default, at the lowest CPU and disk priority, kept in the server's data folder only). Refresh artwork asks the providers again, and a TMDB key can be saved in Settings > Metadata (kept in the keyring). A change in a library folder starts one scan once the folder has settled (`[library] watch`), and connected Jellyfin apps and the dashboard are told. Details of a title's `.nfo` (cast, studios, tags, taglines, dates, collection) reach Jellyfin apps; pictures are resized to the size an app asks for (a size-capped cache); playlists and collections made in a Jellyfin app are kept by the gateway.
- **Library manager** for movies, shows, music and books: monitored titles, quality profiles (four defaults), automatic and interactive search, a download queue, import into the library folder under naming templates, failed-download handling (blocklist and search again), RSS sync, missing and upgrade searches. A library is either a folder NOCTURNE manages or one of your existing folders. The import writes only below a library root you chose, by hardlink or copy through a temporary name, and never overwrites or deletes a file it did not import; an upgrade replaces only its own files, after the new one is in place.
- **Indexers**: only Torznab and Newznab addresses you add (Prowlarr and Jackett expose them; the Indexers page can also import them from a Prowlarr you run); their keys stay in the keyring. NOCTURNE ships no indexer, tracker or site definition. Usenet releases are found but not grabbed: there is no Usenet download client yet.
- **Downloads** (off by default): a built-in torrent engine with an incoming port, a network interface to bind to (a VPN lock), DHT, local peer discovery and UPnP switches, speed limits, active download and seed counts, and seeding goals (ratio or time); `[downloads] after_download` says what happens once a download is imported (`seed`, `stop` or `remove`). Season packs and releases numbered only by episode (absolute numbering) are imported too. With the module off nothing is downloaded or seeded and no peer is contacted. PEX cannot be switched off.
- **Requests**: a request list on the server (requests made in the app go to it when a server is in use); a request becomes a monitored title and is searched at once (or waits for an administrator's approval), and its status follows the title until it is available.
- **Gateway**: the 0.7 gateway runs inside the server (port 8099). Since server 0.8.0 each person signs in to Jellyfin apps with their own server account (password, Quick Connect or their own API key) and sees only their libraries within their parental limit, with their own watched, resume and favourites; remote control reaches only their own devices unless their role allows everyone's. The 0.7 gateway account becomes a user of its own and its devices stay signed in. The official phone apps work with no Jellyfin anywhere: the gateway serves the Jellyfin web client they load from `/web` out of `web_dir`, the distribution's `jellyfin-web` package, or a copy downloaded from the dashboard. The Jellyfin web client and the official phone apps that wrap it work through it: sign-in by password or Quick Connect, Home, libraries, item pages, search, favourites, direct playback of what the browser can decode, track changes, resume, and the client's own settings (kept by the gateway, never written to a server). On first start the server takes over the 0.7 gateway's settings, devices and ids.
- **Sources**: Jellyfin servers (password, Quick Connect or API key) and other NOCTURNE servers, tokens in the keyring; the app's Jellyfin accounts are taken over on first start without changing the app's own files.
- **Storage**: local folders, SMB and NFS shares (detected, or mounted in user space through GVfs, no root) and remote storage agents (`nocturne-server agent` on another machine), with free space and health.
- **Remote access** (optional): through your own installed `cloudflared`, a tunnel you made in the Cloudflare dashboard or a quick test address; the card suggests trusting cloudflared as a proxy and applies it in one click.
- **Discovery**: a scan of the local network for Jellyfin and NOCTURNE servers.
- **CLI**: `nocturne-server install | uninstall | start | stop | restart | status | logs [-f] | update | open | config get|set | apikey create|list|revoke | user add|password | agent | serve`. Since server 0.8.0 `update` replaces a per-user install itself (signature checked, running service restarted) and prints the package manager's command for a package install. `--version`, `/api/v1/health` and `/api/v1/status` report the version and the API generation (`api_version`).
- **Quality profiles**: a required term can list alternatives with `|` (for example `dual|multi audio|eng`); a release needs only one of them.

## The app as a server client

- Settings > NOCTURNE Servers lists this computer's server (found by its local socket, where you are the administrator) and servers added by address (user and password, or an API key), with status, version and modules; it opens a server's dashboard, links to first-run setup when a server has no administrator yet, installs, starts or stops this computer's service, and offers NOCTURNE servers found on the network. Tokens stay in the keyring.
- A Server button in the header opens the active server's pages, each only while its module runs: Downloads (live progress, pause, resume, retry, remove; DHT, LSD and UPnP), Library (titles per kind, monitor, search now, releases with grab), Requests (approve, cancel), Storage (roots, health, free space), Sources (check, switch on or off) and Gateway (address, Quick Connect approval, API keys, signed-in devices).
- **Browse through the server** (app 0.7.6): with a server in use, its merged catalog is a source named "Media from <server>", with playback, artwork, resume and played / favourite (under the usual write settings) going through the server's gateway with a gateway key the app gets for itself. If the app also connects directly to servers the NOCTURNE server has, it asks once: browse through the server (those direct connections switch off) or keep direct connections.
- Settings > Gateway drives the server's gateway when this computer's server runs it (app 0.7.6), instead of starting the old standalone gateway next to it; a leftover 0.7 gateway service is offered for removal.
- Settings > NOCTURNE Servers has Update for this computer's server, and says when a server speaks an API generation the app does not (Settings > About lists the ones it speaks).
- Without a server the app works as before: local folders and Jellyfin servers need no server.

## Not implemented

- Live TV and DVR, DLNA, being a cast target, gapless music: planned for 0.9 ([ROADMAP.md](ROADMAP.md)).
- Playable books and audiobooks (detail page only).
- An HDR filter (servers expose none) and subtitle appearance presets.
