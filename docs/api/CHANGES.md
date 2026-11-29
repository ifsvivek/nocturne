# Server API changes

One line per change to `docs/api/openapi.yaml` after its first commit (bf51f3f), newest first.

- Roles and permissions: every operation has `x-permission` (`public`, `signed_in`, or a permission id); a caller without it gets 403. Users have roles (`owner`, `admin`, `library_manager`, `member`, `restricted`, `guest`, custom); users from before roles are migrated (the admin becomes Owner). The unix-socket local admin is an owner.
- New: `GET /api/v1/permissions`; `GET`/`POST /api/v1/roles`, `PUT`/`DELETE /api/v1/roles/{key}`; `GET`/`POST /api/v1/users`, `GET /api/v1/users/access`, `GET`/`PUT`/`DELETE /api/v1/users/{id}`, `POST /api/v1/users/{id}/password`, `POST /api/v1/users/{id}/signout`; `GET`/`POST /api/v1/invites`, `DELETE /api/v1/invites/{id}`, public `GET`/`POST /api/v1/invite/{token}`; `GET /api/v1/devices`, `DELETE /api/v1/devices/{id}`; `GET /api/v1/activity`; `GET /api/v1/tasks`, `POST /api/v1/tasks/{id}/run`; `GET /api/v1/backup`, `POST /api/v1/backup/restore`, public `POST /api/v1/setup/restore`; `GET`/`POST /api/v1/notifications`, `PUT`/`DELETE /api/v1/notifications/{id}`, `POST /api/v1/notifications/{id}/test`; `GET /api/v1/info`.
- `User` (`/auth/me`, sign-in results): `owner`, `roles`, `permissions`; `admin` now means "may manage users".
- Scoped to the caller: `/auth/sessions` and `DELETE /auth/sessions/{id}`, `/apikeys` and `DELETE /apikeys/{id}` (were every user's), `GET /requests` and `DELETE /requests/{id}` without `requests.manage_all` (or `requests.approve` for the list). `PUT /auth/password` signs out the user's other sessions and Jellyfin apps only (was every session of every user, the caller's included).
- `MediaRequest.user`: the server user who asked. `POST /api/v1/requests` answers 403 past the user's `request_quota`; requests of a user with `requests.auto_approve` are approved at once.
- `GET /api/v1/status`: `disk` only with `server.settings`, `jobs` only with `tasks.run`. `/api/v1/events` sends each client only events of data it may read.
- `PUT /api/v1/config`: changing `http`, `tunnel` or the gateway's address settings needs `server.network`.
- `POST /api/v1/gateway/client-key` needs `media.play` and makes a key of the caller's own account (the app then sees that user's libraries within their limits).
- Gateway: `POST /api/v1/gateway/quickconnect/{code}` approves for the caller's own account (`?user=` with `gateway.manage`); `POST /api/v1/gateway/apikeys` makes a key of the caller's account; `POST /api/v1/gateway/password` sets a new passphrase for the account moved over from 0.7; `POST /api/v1/gateway/password/reveal` answers 400 (apps sign in with server accounts).
- New `POST /api/v1/gateway/web/install` (admin): downloads a pinned jellyfin-web into the server's data dir for the gateway's `/web`. `GET /api/v1/gateway/status` carries `web` (`GatewayWeb`: `source` `local`, `downloaded`, `passthrough` or `none`, `path`, `version`). New `[gateway] web_dir`.
- New `POST /api/v1/gateway/client-key` `{device}` (any signed-in caller): a gateway API key named `NOCTURNE app (<device>)` for the desktop app, replaced on each call, with the gateway's `server_id`, `port`, `tls`, `binding` and the `upstreams` it merges (`url`, `server_id`).
- Library scan: `POST /api/v1/library/libraries/{id}/scan` (also started by adding a library or changing its root, and by the new `library_scan` job every 6 hours); `GET /api/v1/library/unmatched` and `POST /api/v1/library/unmatched/{id}/match` (a `LookupHit`); `Library.monitor_found` (default true); `FileRecord.found` (a file the scan found: never replaced, moved or deleted); `GET /api/v1/library/titles` rows carry `units` and `on_disk`; module events `library` / `scan` with `{library, phase, done, total}` and a final `{phase: "done", summary}`.

- `POST /api/v1/sources/quickconnect/complete`: 202 `{"pending": true}` while the code is not approved (was 409, which a polling browser logs as an error); optional `id` signs that Jellyfin source in again.

- `ServerConfig.downloads`: `listen_port`, `bind_interface`, `dht` (default on), `lsd` (default off), `upnp` (default off), `max_active_downloads`, `max_active_seeds`; a change of a start-time setting restarts the torrent engine.
- `TunnelStatus.trusted_proxy_missing`: the sections (`http`, `gateway`) still without `trusted_proxy = "127.0.0.1"`; `error` is cleared when the module is switched off.
- `GET /api/v1/gateway/status`: `addresses`, every URL clients can use (LAN addresses, a quick tunnel's address that exposes the gateway); `address` is its first entry.
- `PUT /api/v1/storage/roots/{id}`: `key` gives an agent root a new agent key (400 for other roots or when the agent refuses it).

- `POST /api/v1/setup` over TCP needs `code`, the one-time setup code in `<data>/setup-code` (403 without it); the unix socket needs none. `POST /api/v1/auth/login` answers 429 with `Retry-After` after 5 failures per address and name in 10 minutes.
- Module `discovery`: `GET /api/v1/discovery/servers` (a two-second LAN scan; the dashboard's guessed path).
- Module `tunnel`: `GET /api/v1/tunnel/status`, `POST /api/v1/tunnel/restart`, `PUT` and `DELETE /api/v1/tunnel/token`.
- Module `gateway`: `GET /api/v1/gateway/status`, `POST /api/v1/gateway/restart`, `GET /api/v1/gateway/devices`, `DELETE /api/v1/gateway/devices/{id}`, `POST /api/v1/gateway/quickconnect/{code}`, `POST /api/v1/gateway/password`, `POST /api/v1/gateway/password/reveal`, `POST /api/v1/gateway/apikeys`.
- Module `sources`: `GET` and `POST /api/v1/sources` (the dashboard's guess), `POST /api/v1/sources/quickconnect` and `/quickconnect/complete`, `GET`, `PUT` and `DELETE /api/v1/sources/{id}`, `POST /api/v1/sources/{id}/signin` and `/check`.

- New `GET /api/v1/logs?lines=` (admin): recent server log lines, redacted.
- New `GET /api/v1/library/calendar?from=&to=`: dated units of monitored titles (`CalendarEntry`).
- New `GET /api/v1/library/lookup?kind=&q=`: metadata search for adding a title (`LookupHit`).
- `Status.disk`: free and total bytes per file system the server writes to.
- Dashboard responses carry a strict Content-Security-Policy, `X-Frame-Options: DENY` and `Referrer-Policy: no-referrer`.
- New module `storage`: `/api/v1/storage/roots` (GET, POST), `/roots/{id}` (GET, PUT, DELETE), `/roots/{id}/mount`, `/roots/{id}/browse`, `/mounts`; module events `mount_lost` and `mount_back`. The storage agent (`nocturne-server agent`, a separate process) serves `/agent/v1/roots...` with its own key.
- Library-manager routes moved under the module prefix: `/api/v1/library/{libraries,profiles,indexers,titles,queue,history,blocklist,jobs}...` (was `/api/v1/<name>...`). Every module's routes live under `/api/v1/<module>/`.
- `/api/v1/gateway` and `/api/v1/gateway/restart` removed: the gateway is an in-process module now and its worker documents its routes.
- `ServerConfig`: the `gateway` section is no longer a fixed field; any module's section is an additional property with at least `enabled`.
- New event `{"type":"module","data":{"module","kind","data"}}` for module-specific events.
- `PUT /api/v1/auth/password`: `current` is optional for the local admin, who may reset another user's password with `user`.
- Default port 8100 instead of 8098 (8098 is the second throwaway Jellyfin of `scripts/test-jellyfin.sh start 2`).
