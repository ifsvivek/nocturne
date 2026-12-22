# NOCTURNE server (0.7.5)

Status: in progress on the 0.7.5 branch. Maintainer decisions of 2026-11-28 (in order): a native *arr stack in Rust with an integrated torrent client (movies, shows, music, books); then a client + server architecture; then one binary and one service with in-process modules. Research and the first decision: [REQUESTS_NATIVE.md](REQUESTS_NATIVE.md). API contract: [docs/api/openapi.yaml](../api/openapi.yaml), its changes: [docs/api/CHANGES.md](../api/CHANGES.md).

## 1. Process model

One headless binary, `nocturne-server` (`crates/server`), run by one systemd user unit, `nocturne-server.service`. No child daemons: every feature is a module inside the process. The same binary is the CLI. The desktop app, the web dashboard and the CLI are clients of one API.

| Piece | Where | Owner |
|---|---|---|
| API, auth, listeners, module framework, config, store, CLI | `crates/server/src/{api,auth,http,module,state,db,cli,web,tls}.rs` | worker A |
| Library manager (titles, profiles, indexers, search, queue, import, jobs) | `crates/server/src/{library,decide,import,naming,meta}.rs`, `modules/library.rs` | worker A |
| Downloads (torrent engine) | `modules/downloads.rs` over `crates/torrent` (`nocturne-torrent`, librqbit) | A (module), B (engine) |
| Indexers | `real.rs` over `crates/indexer` (`nocturne-indexer`: Torznab / Newznab, release parser) | A (adapter), C (client) |
| Requests (native list) | `modules/requests.rs` | worker A |
| Gateway, tunnel (cloudflared), discovery, sources | `modules/{gateway,tunnel,discovery,sources}.rs` | gateway worker |
| Storage (local dirs, SMB/NFS mounts, remote agents) | `modules/storage.rs` | storage worker |
| Dashboard files | `crates/server/web/**` (embedded by `build.rs`, served at `/`) | dashboard worker |
| Desktop client | `crates/app` | app worker |

`crates/arr-types` (`nocturne-arr-types`) is the contract between the library manager, the torrent engine and the indexer client: the `Downloader` and `Indexer` traits and the release / quality model. `dl.rs` makes them object-safe; `real.rs` adapts `nocturne-torrent` and `nocturne-indexer` to them; `fake.rs` has in-memory versions for tests and for `NOCTURNE_SERVER_FAKE=1` debug runs.

Idle cost: modules start only when enabled. The queue loop polls the torrent engine every 2 s only while a grab is active, else sleeps until a grab wakes it; the job loop sleeps until the next job is due (at most 15 min). The torrent engine and its network traffic exist only while `[downloads] enabled = true`.

## 2. Modules

A module implements `module::Module` (`name`, `routes`, `start`, `stop`, `reload`, `health`) and is listed in `modules::all()`. Its name is its `server.toml` section and its route prefix `/api/v1/<name>/`. `Registry::apply` starts newly enabled modules, stops disabled ones and reloads running ones whose section changed; it runs at startup and after `PUT /api/v1/config`, and publishes a `health` event per change. While a module is not running its routes answer 503. Cross-module state goes through `sh.ext::<T>()` slots: `DlSlot` (the running torrent engine, set by downloads), `LibSlot` (the library engine, used by requests), `CatalogSlot` (what the sources already hold, set by the sources module), `JobSlot` and `Counters` (for `/status`). The how-to is at the top of `module.rs`.

## 3. API and auth

REST JSON under `/api/v1/`, the WebSocket `/api/v1/events` (queue progress at most every 2 s while downloading, history, title, job, request, health and module events), and the dashboard's static files at `/`. Every registered route must be in `openapi.yaml`: `tests/openapi.rs` fails otherwise.

- Who may do what: roles and permissions (section 10). Every route declares the permission it needs when it is registered; the local admin is an owner.
- First-run setup (`POST /api/v1/setup`, only while no user exists) creates the first owner (Argon2id, the gateway's parameters) and signs in; `POST /api/v1/setup/restore` restores a backup instead. Over TCP it needs the one-time code the server keeps in `<data>/setup-code` (0600, removed once an admin exists; `nocturne-server open` and `install` print the link with it); the unix-socket local admin needs none.
- Session tokens (`nst_…`) from setup and login, named API keys (`nsk_…`) from `/apikeys`; 256 random bits, only the SHA-256 stored, each revocable; `Authorization: Bearer` or `X-Api-Key`, `?token=` on the WebSocket only. Sign-in failures: 5 per (address, name) in 10 minutes, then 429 with back-off, plus a global ceiling (the gateway's limiter), each attempt counted before Argon2 runs; `X-Forwarded-For` counts only from `http.trusted_proxy`. A session unused for 30 days expires. A password change signs out that user's other sessions and Jellyfin apps (API keys stay).
- The unix socket `$XDG_RUNTIME_DIR/nocturne/server.sock` (0600 in a 0700 directory) serves the same API; a peer with the server's uid is the local admin without a credential (the CLI).
- Listeners like the gateway's: `local` (loopback, default), `lan` (private-range peers only), `remote` (any peer, HTTPS with the user's certificate and key, or `local` behind a reverse proxy named in `trusted_proxy`). 64 connections per address, 256 in all. Default port 8100.

## 4. Configuration and state

- `$XDG_CONFIG_HOME/nocturne/server.toml` (`nocturne_core::server::ServerConfig`, version 1, atomic writes): typed sections `http`, `library`, `downloads`, `requests`; every other module's section is kept verbatim (`sections`, read with `section::<T>()`, written with `set_section`). Every module is off by default.
- `$XDG_DATA_HOME/nocturne/server/state.redb`: one redb file (pure Rust, MIT/Apache; 3.1 keeps MSRV 1.89) with one table per record type (JSON values under `u64` ids, ids never reused) and a `meta` table (schema version, counters, job runs). A file from a newer schema is refused. Modules add tables with `rec!`.
- Secrets only in the keyring (`server:` prefix): indexer API keys (`server:indexer:<id>`), the sources' tokens, the Prowlarr address and key (`server:prowlarr:url`, `server:prowlarr:key`). Never in `server.toml`, the store or a response.
- Torrent engine state: `$XDG_DATA_HOME/nocturne/server/torrent/`; downloads: `[downloads] dir` (default `$XDG_DATA_HOME/nocturne/server/downloads`, put it on the libraries' file system so imports are hardlinks).

## 5. Library manager

Data model (`core/server.rs`): `Library` (kind, mode, root, folder and file templates), `Profile`, `IndexerDef` (user-added Torznab / Newznab URLs only, no shipped definitions), `Title` (movie, series, artist, author), `Unit` (the wanted leaf: the movie, an episode, an album, a book; `FileRecord` when NOCTURNE imported its file), `Grab` (queue), `HistoryEntry`, `BlockEntry`. Unit lists come from TVmaze (episodes), MusicBrainz (albums) and Open Library (books) without keys; movies need no lookup (the client sends title, year and ids from Discover).

Decision rules (`decide.rs`, pure, unit-tested):

- Wanted: monitored, released (an episode without a date is not), and no file or (upgrades on) a file below the profile's cutoff. Units a source already holds are not wanted.
- A release maps to units by ids (IMDb, TVDB, TMDB) or normalised name (movies: year within one), season and episodes; a full-season pack maps to the season's monitored episodes; albums and books by title.
- Prowlarr (`prowlarr.rs`): not an indexer of its own but a way to fill the list. `GET /library/prowlarr/detect` probes only `127.0.0.1`, `localhost`, `prowlarr` (port 9696) and the saved address, through the public `/ping` and `/initialize.json` (whose key is never read); connecting needs the user's API key, checked against `/api/v1/system/status`, and a loopback, private or single-label host unless `allow_public` is confirmed; no redirects. Import creates one indexer per ticked Prowlarr indexer (`{prowlarr}/{id}/api`, kinds from its Newznab categories, Prowlarr's key copied to that indexer's own keyring entry), skips duplicates, and never runs on its own. `sync` only disables imported indexers Prowlarr dropped; a scheduled sync was left out. Tests: `tests/prowlarr.rs` with an in-process fake.
- Rejections: Usenet (no Usenet client), blocklisted (same indexer entry, info hash, or name for the title), already downloading, quality not allowed, a unit not monitored / not out / not improved, required / ignored terms, size per unit outside min / max, too few seeders, language not wanted, and (automatic search) units not asked for.
- Upgrade: a better allowed quality while below the cutoff, or a PROPER / REPACK of the same quality.
- Ranking: quality rank, then revision, preferred-term score, seeders; ties go to the release filling more units (season pack over single episodes). The chosen set never grabs a unit twice.
- Searches: one per movie, album or book; per season when two or more episodes of it are wanted, else per episode.
- Downloads: a torrent error, a vanished torrent, or six hours without progress (not paused) fails the grab: blocklist, remove with its data, search again. Seeding ends at `seed_ratio` or `seed_hours` (default 1.0 or a week), then the torrent and its download data are removed.

Import (`import.rs`): movie and book take the largest matching file (samples skipped), episodes match by `SxxEyy` (a single episode with one unnamed video takes it), albums take every audio file (disc folders kept apart). Names come from the library's templates (`{Movie Title}`, `{Release Year}`, `{Series Title}`, `{season:00}`, `{episode:00}`, `{Episode Title}`, `{Artist Name}`, `{Album Title}`, `{Author Name}`, `{Book Title}`, `{Quality Full}`, `{Release Group}`, `{Original Name}`, `{ImdbId}`); every value is sanitised so no component can be `..`, hidden or contain a separator.

Safety of the import (CLAUDE.md rule 3):

- It writes only below the library root (checked again for every file) through a temporary name and a rename.
- A hardlink when download and library share a file system, else a copy; the download keeps seeding.
- It never overwrites or deletes a file it did not import: an existing file at the target that is not in the unit's `FileRecord` stops that unit's import (`import_blocked`, retry after fixing).
- An upgrade replaces only files NOCTURNE imported, and removes the old file only after the new one is in place.
- Managed mode: a folder NOCTURNE owns (created by it; the app adds it as a local source). Existing mode: the user's folder, same rules.

Jobs: RSS sync every 15 min; missing search and upgrade search daily (the first ones 15 min after the first start); refresh metadata every 12 h; each also on demand (`POST /library/jobs/{job}/run`).

## 6. Requests

`POST /api/v1/requests` records a request (kind, name, year, ids, seasons, requester). With `auto_approve` (default) and the library module running it becomes a monitored title in the first library and profile of its kind (or the ones given) and is searched at once; otherwise an admin approves it. Its status follows the title: downloading while a grab is active, available once every monitored, released unit has a file or is on a source. Seerr and the external Radarr / Sonarr connections stay in the app until their move to the server later in 0.7.5.

## 7. CLI and service

`nocturne-server install [--linger] | uninstall | start | stop | restart | status | logs [-f] | update | open | config get [key] | config set <key> <value> | apikey create|list|revoke | user add|password | serve` (no argument: serve). `install` writes `nocturne-server.service` through `core/user_unit.rs` (`SERVER`: `ProtectSystem=full`, `RuntimeDirectory=nocturne` with `RuntimeDirectoryPreserve=yes`, no home confinement because library folders can be anywhere), enables and starts it, optionally turns on lingering (the keyring stays locked until login, so stored keys are unavailable before it), and prints the dashboard address and the first-run setup link. `update` only reports a newer version for now; installing stays with the package manager or the app.

Upgrade from 0.7.0: the `nocturne-gateway.service` user unit keeps working until the server's gateway module has imported its data (settings, users, tokens, id map; the gateway worker's import writes `$XDG_DATA_HOME/nocturne/server/gateway-imported`). `install` then disables and removes the old unit; before that it says so and leaves it.

## 8. Tests

- Unit: decision rules, import planning and placing (hardlink, refusal of foreign files, upgrade order, escapes), naming, store, config sections, unit file text (and `systemd-analyze verify`), parser adapters, CLI key handling.
- `tests/api.rs`: setup, login, sessions, API keys, the local admin over the socket and through the CLI client, module gating and config sections over real sockets.
- `tests/flow.rs`: through the REST API with fakes: indexer, libraries, profiles; a movie, an episode, an album and a book from search to import; a failed download (blocklist, next release); a request; a title already on a source.
- `tests/openapi.rs`: every registered route is documented.
- Live: none against real indexers or trackers in CI (no shipped definitions); the torrent engine has its own loopback tests in `crates/torrent`.

## 9. Security review 2026-11-28

Adversarial review of the server's auth and of the in-process gateway, as an attacker on the LAN, through the Cloudflare tunnel (cloudflared connects from 127.0.0.1) and as another local user. Every fixed finding has a test that failed before the fix: `crates/server/tests/security.rs` (S) or `crates/gateway/tests/security.rs` (G).

| # | Severity | Finding | Impact | Fix | Test |
|---|---|---|---|---|---|
| 1 | critical | `POST /api/v1/setup` was public until an admin existed, and an owner who uses only the desktop app (unix socket, local admin) never runs it | whoever reached the port first became the admin: a LAN peer, any visitor of a tunnel address (loopback, so even `local` binding is reachable), another local user, a web page through DNS rebinding (no Host check) | setup over TCP needs the one-time code in `<data>/setup-code` (0600, kept across restarts, deleted on setup); `open`/`install` print the link with it; the dashboard reads `?code=`; the unix socket needs none | S `setup_over_tcp_needs_the_code_only_the_owner_can_read`, `the_local_admin_sets_up_without_a_code` |
| 2 | high | server sign-in: failures were delayed one at a time only after Argon2 had run; a right guess answered at once | guesses limited only by CPU through parallel requests | the gateway's `LoginLimiter` (5 per address and name per 10 min, back-off, global ceiling of 100) with each attempt counted before the password check; `trusted_proxy` (documented, unused) now picks the client address from `X-Forwarded-For` | S `parallel_guesses_cannot_outrun_the_login_limit`, `forwarded_for_counts_only_from_the_trusted_proxy` |
| 3 | high | gateway sign-in: the limit was checked before and counted after the password check | parallel bursts were all checked: 16 parallel guesses went through where 5 were allowed | `LoginLimiter::begin` checks and counts in one step; success takes the attempt back | G `parallel_guesses_cannot_outrun_the_login_limit` |
| 4 | medium | `PUT /api/v1/config` let any admin session set `tunnel.cloudflared` and `storage.gio`, programs the server runs | a stolen session token (through the tunnel) became a shell on the machine | only the local admin (socket, CLI, or `server.toml`) may change them | S `a_remote_session_cannot_choose_a_program_to_run` |
| 5 | medium | no connection limit on the server listener | one peer could hold every socket and file descriptor | 64 per address, 256 in all (the gateway's `ConnLimits`) | S `one_peer_cannot_hold_every_connection` |
| 6 | medium | `state.redb` was created with the umask (0644) | other local users read Argon2 hashes and the library wherever the home directory is not private (older Debian and Ubuntu defaults) | the file is 0600 | S `the_store_is_private_to_its_owner` |
| 7 | low | session tokens never expired | a token left in a forgotten browser worked for ever | a session unused for 30 days is deleted at lookup; API keys stay until revoked | S `an_idle_session_expires_and_an_api_key_does_not` |
| 8 | low | the gateway's public `/web/...` pass-through fetched any path under `/web` with the source account's token | anonymous access to the server's non-file routes there (`/web/ConfigurationPages`) | only paths whose last segment is a file name are fetched | G `the_web_pass_through_fetches_only_files` |
| 9 | low | the storage agent client followed redirects; reqwest keeps `X-Api-Key` (unlike `Authorization`) across hosts | an agent address that redirects hands the agent key to the host it names | no redirects | S `the_agent_key_never_follows_a_redirect` |

Open, not fixed (with the reason):

| Severity | Item | Note |
|---|---|---|
| medium (operational) | Behind cloudflared every visitor is 127.0.0.1 | without `trusted_proxy = "127.0.0.1"` (server `[http]`, gateway `[gateway]`) all tunnel visitors share one login-limit key and one per-IP request bucket, so an attacker can lock the owner out of password sign-in from loopback and the tunnel for up to 10 minutes (the socket, the app and existing sessions keep working); with it, the 64-per-address connection cap applies to all tunnel traffic together (cloudflared keeps up to 100 origin connections by default). Done: `GET /tunnel/status` lists the sections still missing it (`trusted_proxy_missing`) and the dashboard's tunnel card applies it in one click; the trusted proxy gets only the global connection cap (server and gateway, `ConnLimits::try_acquire`). It stays a setting, not a default, because a non-tunnel reverse proxy on loopback may not send `X-Forwarded-For` |
| ~~low (latent)~~ fixed in 0.7.6 | No per-user scoping or admin check on core routes | Fixed with roles (section 10): every route declares its permission and one route layer checks it; sessions, API keys, devices, requests, activity and password changes are scoped to the caller. Tests: `tests/users.rs` (`every_route_checks_its_permission_for_every_built_in_role`, `a_member_sees_and_changes_only_their_own_things`, `guard_rails_around_owners_and_administrators`), `tests/openapi.rs` (every route's `x-permission`) |
| low | Admin equals the account | an admin can still point `downloads.dir` or a library root at any folder the user can write (an autostart folder, say); treat admin tokens and API keys like the account's password |
| low | `/api/v1/events` takes axum's default 64 MiB message cap | authenticated only; the pump ignores client messages |
| low | No HSTS in the server's `remote` mode | the gateway sends it; add when `remote` is used in practice |
| low | Quick tunnels expose the dashboard by default (`expose = "dashboard"`) | with findings 1 and 2 fixed the API is behind the login limit; `gateway` is the safer default |
| info | Agent key over cleartext HTTP on the LAN | by design (the agent refuses `remote`); documented |
| info | Gateway images are public by id and by person, genre, studio and artist name | parity with Jellyfin (plain `<img>` links); a name probe tells whether the library has that person |

Checked and fine: tokens are 256 random bits, only their SHA-256 is stored, lookup is by hash, logout and revocation delete the record; a TCP request can never be `Caller::Local` (the `Peer` extension is set per connection in `serve_conn`, never from headers); the socket is 0600 in a 0700 directory with a peer-uid check; every `/api/` path except health, setup and login goes through the auth layer, and no spelling of a protected path (`//api`, `%61pi`, `/x/../api`, case, trailing slash) reaches a handler without it (S `no_spelling_of_a_route_skips_authentication`); the WebSocket takes `?token=` only on `/api/v1/events`, nothing logs request URIs, and with no cookies there is no cross-site WebSocket hijack (origin unchecked on purpose); the dashboard keeps its token in `localStorage` with `script-src 'self'`, no `innerHTML`, `frame-ancestors 'none'`, `X-Frame-Options: DENY` and `Referrer-Policy: no-referrer`; no CORS headers anywhere, and `Json` bodies need `application/json` so a cross-site form cannot post; static files are embedded (no file-system path); storage browse and the agent resolve paths under the root canonically and refuse `..` and outward links; source, indexer and agent URLs are admin-only, sources follow no redirect and indexers only on the same host; the tunnel token, indexer keys and source tokens live in the keyring and are never returned (`token_set` only); the configuration holds no secret; log lines are redacted; the agent key is stored as its SHA-256 and the agent refuses `remote` binding; JSON bodies are capped at 2 MiB and headers must arrive within 20 s.

## 10. Users, roles and permissions (0.7.6)

Model: permissions -> roles -> users. A permission is a stable string id (`src/perm.rs`, `GET /api/v1/permissions`, never renamed); a role is a named set of permissions; a user has one or more roles, and what they may do is the union. Library access (which library-manager folders, Jellyfin sources and gateway folders they see in Jellyfin apps), the parental limit (highest age rating), "Allow unrated items" (`allow_unrated`: movies and series without a known rating; unset, it is off for Restricted / Kids and anyone with a parental limit, on otherwise) and the request quota (requests per 7 days) stay per user, not per role. Library-folder titles get their rating (`OfficialRating`) from the `.nfo` (`<mpaa>`, `<certification>`) or TMDB (`release_dates` / `content_ratings`, US first); TVmaze has none.

Permissions, by group: Server `server.settings`, `server.network` (risky: how the server, gateway and tunnel are reached), `server.backup` (risky), `logs.view`, `activity.view`, `tasks.run`, `notifications.manage`; Users & access `users.manage`, `users.manage_admins` (risky), `roles.manage` (risky), `devices.manage_all`, `apikeys.own`; Library `library.manage`, `library.scan`, `indexers.manage`, `profiles.manage`, `storage.manage`, `sources.manage`; Downloads `downloads.view`, `downloads.manage`; Requests `requests.create`, `requests.auto_approve`, `requests.approve`, `requests.manage_all`; Gateway & devices `gateway.manage`, `gateway.remote_control_all`; Media `media.play` (sign in to Jellyfin apps at all), `media.download`, `media.history` (keep watched, resume, favourites), `media.shared_history` (read and write the sources' own watched state and the local libraries' `state.json`, which every holder shares; without it a user's history is their own gateway record).

Built-in roles (seeded at start, never deletable): Owner (every permission and the only role that manages owners; not editable; there is always one enabled owner; the first-run account, the unix-socket local admin and every admin from before roles are owners), Administrator (every permission; cannot touch owners), Library manager (library manager, downloads, indexers, profiles, storage, scans, request approval, tasks; no users, no server or network settings), Member (play, history, requests, own API keys), Restricted / Kids (play and history only; the parental limit is per user), Guest (play only, nothing remembered). Built-ins other than Owner are editable; custom roles (`custom-<n>`) are created, edited and deleted from permissions (`/api/v1/roles`), and a role in use cannot be deleted.

Enforcement: one place. Every route is registered with what it needs (`ApiRouter::get(path, need, handler)`: `Need::Public`, `Need::SignedIn` for routes that work on the caller's own data, or a `Perm`); a route layer answers 401 without a caller and 403 without the permission before the handler runs; the auth layer derives the public routes from the same registrations. `tests/users.rs` calls every route as every built-in role and checks 403 exactly where the role lacks the permission; `tests/openapi.rs` checks each route's documented `x-permission`. Handlers scope `signed_in` routes and lists to the caller (sessions, API keys, devices, activity, requests).

Guard rails (`admin.rs`): only an owner grants, edits or removes owners; managing a user who can manage users needs `users.manage_admins`; nobody grants a role (or writes a role) with permissions they do not have (owners excepted); nobody removes their own `users.manage` or `roles.manage`, disables or deletes themselves; the last enabled owner cannot be disabled, demoted or deleted. Disabling a user ends their sessions, API keys and Jellyfin apps at once. Every user, role, invite, device, settings, task and backup change is in the activity log with who and when.

Invites: an admin creates a one-time link (`/invite?token=`, role preset, optional library access, limits, expiry 1 to 720 hours); the invitee chooses name and password, so no admin ever sees it.

Gateway: Jellyfin apps sign in with server accounts (password, Quick Connect approved by that user in an app or on the dashboard, or a gateway API key of their own). The gateway asks the server's directory per request (`nocturne_gateway::policy::Directory`), so a disabled user or a lost `media.play` takes effect at once; the request runs with the user's account in a task-local (`policy::scope`), so `State::upstreams` shows only their sources (every list, item, image and stream route), item DTOs above their parental limit are dropped (`items::finish`) and their media refused (`policy::media_denied`), the watched overlay is per account (`userdata.json` version 2), and remote control reaches only their own devices without `gateway.remote_control_all`. Migration: on the first start of the gateway module in 0.7.6, the 0.7 gateway account (`nocturne` in `users.toml`) becomes a server user with the same Jellyfin user id and password hash and the custom role "Jellyfin apps (from 0.7)" (play, download, history, shared history, remote control of every session), so its devices stay signed in with their old tokens and keep their watched state; a gateway started fresh has nothing to migrate. Open: images stay public by id (as before); search hints and next-up of a limited user are not filtered by rating; display preferences are shared.

Admin pages (dashboard): Users, Roles, Devices, Activity, Scheduled tasks, Backup & restore, Logs, Notifications, Server info, and a Profile page for everyone (password, own API keys, own devices). Backup is one JSON document (`server.toml`, every table but tokens and invites, the gateway's id map, overlay and display files); keyring secrets are not in it and are entered again after a restore; user password hashes are, so the file is private. Restore on a fresh server goes through `POST /api/v1/setup/restore` with the setup code. Notifications (webhook, ntfy, Discord) keep their address in the keyring.
