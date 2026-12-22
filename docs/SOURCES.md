# Media sources: local library, several Jellyfin servers, one catalog

NOCTURNE must be useful with no server at all, with one or several Jellyfin servers, with a NOCTURNE server, or with any mix. Server media is never copied, moved or modified; local files are never renamed, moved, modified or deleted.

## Background

Each server is a `Source` wrapping one Jellyfin client and user. Every `Media` carries the id of the source it came from. Credentials are keyring entries per (server URL, user id) (`crates/session`); settings are versioned TOML and images live in a disk LRU (`imgcache.rs`). There is no database.

## Model

```
Catalog (core)                      one per process, owned by the UI root
 ├─ Slot { id: SourceId, profile: Profile, backend: Backend, status: Status }
 │    Backend = Jellyfin(jellyfin::Source)   per server, own client, token, request gate, cache scope
 │            | Local(local::Library)        the on-disk index of the user's folders (crates/local)
 ├─ fan-out queries (libraries, latest, resume, next up, browse, search) -> per-slot results, merged
 └─ grouping: Entry { primary: Media, alternates: Vec<Media> } for detected duplicates
```

- **Enum dispatch, not a trait object.** Two backends exist; `Backend` is an enum with the methods the UI uses. A third provider later is one more variant. No plugin framework.
- **`SourceId`**: small stable id (`u32`) assigned when a profile is created, persisted in `sources.toml`. Every `Media` gains `origin: SourceId`; the pair `(origin, id)` is the item's identity everywhere (navigation, caches, image keys, playback, writes). Opening or playing an item always resolves through its own slot.
- **`Profile`** (persisted in `$XDG_CONFIG_HOME/nocturne/sources.toml`, versioned, atomic write, no secrets): `Jellyfin { url, user_id, user_name, label }` (token stays in the keyring under the existing (url, user id) key) or `Local { label, roots: Vec<PathBuf> }`; plus `enabled` and a priority order used to pick the preferred copy of a duplicate. Installs from before multi-source support migrate `servers.toml`, `accounts.toml` and the keyring login to one Jellyfin profile on first run; the old files are left in place.
- **`Status`** per slot: `Connecting`, `Online`, `Offline { retry_at }` (backoff, as today), `SignedOut` (401 / missing token -> sign in again for that server only), `Indexing { done, total }` (local). One slot failing never blocks others; fan-out results arrive per slot and render as they come, with per-source failure noted quietly.
- **Isolation**: each Jellyfin slot keeps its own `Client`, token, semaphore and image-cache scope. Writes (played, favourite, progress) go only to the item's origin server, through that server's user client, still gated by `allow_server_writes`. Admin and SyncPlay act on one chosen server.

## Duplicates

- Merge only on strong identity, never on title alone: movies by a shared provider id (IMDb / TMDB / TVDB); episodes by the series' provider id + season + episode number; series by provider id. Jellyfin supplies `ProviderIds` (requested as an extra field, GET only); local items get them from `.nfo` files or `[imdbid-tt…]` / `{tmdb-…}` tags in names (Jellyfin naming convention).
- Title + year matches without ids are *possible* duplicates: shown separately, never merged automatically.
- Server-side versions of one item (Jellyfin `MediaSources`, e.g. 4K and 1080p) and cross-source copies share one "Versions and sources" picker on the detail page.
- A merged `Entry` shows the preferred copy (first by profile priority among available slots, overridable per item and remembered locally) and lists the others as alternate sources on the detail page (source, quality, availability).
- Metadata conflicts: the entry displays the preferred copy's metadata; nothing is written back anywhere.

## Local library (`crates/local`, no UI deps)

- **Scan**: recursive walk of each root; follows symlinks (also ones pointing outside the root) with a visited (dev, inode) set so loops end; unreadable entries are reported, not fatal; video, audio and image extensions; skips hidden dirs and dirs marked with `.nomedia` / `.ignore`. Runs on a blocking thread with progress events; cancellable; re-scan is incremental (size + mtime unchanged -> skip).
- **Identity**: each file gets a stable `LocalId` at first sight. A file that disappears and reappears elsewhere with the same (dev, inode) or the same (size, partial content hash) keeps its id, so resume points and manual edits survive moves and renames. Deleted files are marked missing (kept with their edits until the user removes them or for 30 days), never silently dropped while their root is unmounted.
- **Naming**: movies `Title (Year)` / `Title.Year.…`; TV `Show/Season 01/… S01E02 …`, `1x02`, `S01E02-E03`, specials as season 0; provider tags `[imdbid-tt…]` `{tmdb-…}`; daily shows by date `Show - 2024-03-18` (season = year, episode number = month and day, `318`); versions `Title (Year) - 4K` and `{edition-…}` in one folder are one title, `cd1`/`part1` files its parts (`Library::versions`); extras folders and suffixes (`-trailer`, …) are attached to their title (`Library::extras`, `Library::series_extras`); samples, system folders and folders with `.nocturneignore`, `.ignore` or `.nomedia` are skipped. Unparsed files land in "Unmatched" for manual sorting.
- **Metadata, in order**: user overrides > `.nfo` (Kodi format) > sidecar art (`poster.jpg`, `folder.jpg`, `fanart.jpg`, `<name>-poster.jpg`, …) > embedded tags (`ffprobe` if installed: runtime, streams) > filename. Online metadata is optional and off by default; users supply their own TMDB key. Sources, licences, limits and attribution: [METADATA.md](METADATA.md). The app is fully usable without it.
- **Persistence**: `$XDG_DATA_HOME/nocturne/local/index.json` (versioned schema with in-code migrations, atomic write) and `overrides.json` (user edits keyed by `LocalId`, never touched by scans); resume positions and played state for local items in `state.json`. ponytail: JSON in memory is fine to ~50k files; move to SQLite if libraries outgrow that.
- **Playback**: the file path goes to the same player seam (`video.rs`) as a stream URL; no headers. Missing or unreadable files give a clear error on the detail page instead of starting the player.

## Request services are not sources

A Seerr server (also Jellyseerr or Overseerr) is a request service, not a source. It has no library in the catalog, adds nothing to Home, search results or duplicates, and has no slot in `Catalog`. It is configured in Settings > Requests, signs in with your own server account (the session cookie lives in the keyring), and is used only to ask for titles that no source has: the Request group in Search, the Request dialog and the Requests page. A request goes to the Seerr server alone, never to a media server, behind its own setting ([WRITES.md](WRITES.md)). Once Seerr's own stack has added the title to a server, it appears through that server like any other item.

## The gateway is a front for the catalog, not a source

`nocturne-gateway` (Settings > Gateway, [dev/GATEWAY_PLAN.md](dev/GATEWAY_PLAN.md)) serves the merged catalog of all sources as one Jellyfin-compatible address for other apps. Signing in to it by hand as a Jellyfin server is refused (the app learns its `ServerId` from the running gateway). The one way in is the NOCTURNE server in use (Settings > NOCTURNE Servers): the app asks it for a gateway key of its own (`POST /api/v1/gateway/client-key`, one per device, kept in the keyring like any source token) and adds the server's catalog as a Jellyfin source named "Media from <server>", reached on loopback for this computer's server and on the server's host with the gateway port otherwise. Loop rule: when the app also connects directly to servers the gateway merges (same `ServerId`, or same address when the id is unknown; `server_client::duplicates`), titles would show twice, so the catalog is added only after the user chooses "Browse through the server (recommended)", which switches those direct sources off until the choice is undone, or "Keep direct connections", which leaves the catalog out. Without duplicates it is added at once.
**Standalone, without Jellyfin** (server 0.8.0, app 0.7.6). A NOCTURNE server does not need a Jellyfin server behind it: its library manager scans its library folders into its own index, and the gateway serves each library folder as a local source with details, artwork and probed streams, played directly as the files are (no transcoding). Missing episode thumbnails and backdrops are cut from the video with the system ffmpeg when it is installed. For the app that changes nothing in the model above: "Media from <server>" is still one Jellyfin-protocol source, whose items now come from the server's folders (and from any Jellyfin servers the NOCTURNE server has). The official Jellyfin phone and TV apps use the same gateway, each person with their own server account, and see only the libraries their user may see.

Without a Seerr server the same rule holds for the native request list (`wishlist.json`, Settings > Requests > "Requests without a Seerr server") and for an optional Radarr and Sonarr: they are request services, not sources, and have no slot in `Catalog`. Whether a title is "on your servers" is decided from the catalog by TMDB, IMDb and TVDB ids (`crates/core/src/discover.rs`, the same strong-identity rule as `merge.rs`; title and year only for an item that has no ids at all). The Discover view reads titles from the Seerr server, your own TMDB key or Trakt and never contacts a media server except to look a title up in the catalog.

## UI

- First run (no profiles): "Where is your media?" with local folders, a Jellyfin server and a NOCTURNE server. A NOCTURNE server on this computer is one click (the local socket, no password); servers found by its discovery are listed; any address can be typed, and a Jellyfin address that turns out to be a NOCTURNE server (or this computer's gateway) is offered as one. The server becomes the active one and its catalog is added as "Media from <server>", with the same browse-through or keep-direct choice when direct duplicates exist.
- With no source at all, Home and the library pages offer to add a NOCTURNE server, a Jellyfin server or a local folder.
- Home and browse show the unified catalog by default; a source filter (All / each source) lives in the toolbar, and each server's or local folder's libraries are reachable on their own. A small source mark on cells and the detail page tells local from remote and shows availability; nothing else server-specific clutters browsing. With several sources the header lists the unified kinds (Movies, Shows, Music, Photos as available) and one **Libraries** menu grouping each source's libraries under its mark; with one source it lists that source's libraries inline. Unified lists merge duplicates into one cell marked "2 SOURCES".
- **Server UI** (per server, Settings > Sources > "UI:"): the default is NOCTURNE's layout; an explicit choice is stored and always wins. With that server alone selected in the source filter, Home follows the server's own layout: its home sections in its order (`homesection0..9` of the user's display preferences, jellyfin-web defaults when unset), a My media row of its libraries in the user's `OrderedViews` order without `MyMediaExcludes`, and Latest rows without `LatestItemsExcludes`. With the filter on All the unified NOCTURNE rows are always used. Colours and shapes are always NOCTURNE's own. Live TV rows and the audio and book continue rows are skipped without an error. Details: [dev/SERVER_UI_PLAN.md](dev/SERVER_UI_PLAN.md).
- Settings gains **Sources**: list of profiles with status, add / edit / remove / enable / reorder, sign in again, and the local folders screen (add / remove roots, rescan, indexing progress, unmatched items with manual edit).
