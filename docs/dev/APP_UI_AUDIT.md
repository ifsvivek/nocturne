# App UI audit

What the desktop app shows, what is redundant, what was changed and what is left. Method: read every `Settings::rows()` row and section, the header, Home, Settings, Admin, Requests, Smart and the first-run code, and checked the "missing features" list against the code. Safety switches (`allow_server_writes`, confirmation dialogs, the Jellyfin admin pages) are kept as they are. A removed setting row bumps the settings version (now 4); old files still load because unknown keys are ignored.

## Navigation (header)

| Item | Verdict | Reason |
|---|---|---|
| Home, libraries (or Movies / Shows / Music and a Libraries menu with several sources) | keep | The main way in. |
| Collections, Playlists, Favourites, Calendar, Smart menu (five links) | merged | One "My stuff" menu; the smart collections are a group in it. Fewer links means no scrolling strip on a normal window. |
| Search | keep | Header button, `/` and Ctrl+K. |
| Requests (pill) | keep | Already shown only when Seerr, "Requests without Seerr" or the server's requests module exists. |
| Server (pill) | keep | Only with a NOCTURNE server; it is the way to its pages. |
| Source filter chip | keep | Only with more than one online source. |
| Admin | keep | Only for administrators of a Jellyfin source. |

## Settings

| Item | Verdict | Reason |
|---|---|---|
| Refill below, Max RAM buffer | removed | Expert knobs nobody can judge; the refill mark is now 2/5 of "Buffer ahead" and the cap is 1.5 GiB. |
| Section "Privacy & Data" (one row) and "Updates" (one row) | merged into General | Sections with one row are navigation noise. |
| "Sources & Servers" | renamed "Sources" | Next to "NOCTURNE Servers" the old name read as the same list twice. |
| Banner interval | keep | A real preference; removing it needs a better fixed value than 10 s. |
| Requests without a Seerr server, Radarr, Sonarr | keep for now | They serve a user with no NOCTURNE server; overlap with the server's library manager is for the 2.0 decision below. |
| Gateway section (helper binary or the server's gateway) | keep, recommend retiring the helper | `app/gateway.rs` (1.3k lines) drives the 0.7 helper that the server's gateway module replaced. A decision for the maintainer: it is a live fallback today. |
| Sync & Trakt | keep | Small, opt-in, no better home. |
| Audio / subtitle language, Subtitles, Skip intros, Play next episode | keep | They are the "remembered language preference" and auto-play asks. |

## Screens and first run

| Item | Verdict | Reason |
|---|---|---|
| No source yet (Home and library pages) | changed | Three buttons became one, "Add a server or a folder", which opens the setup walkthrough where the kind of source is chosen. |
| First-run welcome and "Where is your media?" | reworded | "A media server" and "your folders and your servers" instead of Jellyfin-only copy. The NOCTURNE server choice was already there. |
| Hand-written Home, library, header, search and calendar pages next to their element-tree twins (5k+ lines) | keep, recommend retiring | The tree pages are the default; the old ones are the fallback (`NOCTURNE_ENGINE_UI=0`, non-engine builds). Every change here had to be made twice. Not removed: the fallback is live. |
| Jellyfin admin dashboard in the app | keep | Jellyfin users need it; do not extend. |
| Couch mode, Photos, Calendar | keep | Partial, documented in FEATURES.md. |
| Debug leftovers | none found | The debug-only keys (`NOCTURNE_KEYS`, `NOCTURNE_SNAP`) are build-gated. |

## Missing features checked in code

| Feature | State |
|---|---|
| Search across all sources | exists (`app/search.rs`: every online source, merged). |
| Search filter chips | type chips added (All, Movies, Shows, ...). Genre and year chips are not done: search hits carry no genre list, they need a second query per source. |
| Mark watched and favourite from cards and detail | exists (`app/actions.rs` `toggle_played`, detail "Mark as watched", gated by `allow_server_writes`; gateway sources use their own write path). |
| Audio and subtitle picker, remembered language | exists (player menus, Settings > Playback, remembered per show). |
| Next-episode auto-play with countdown and Cancel | exists (`core/player_logic.rs` `countdown_left`, the "Next episode" card). |
| Resume / Start over | exists (`player/popovers.rs`, detail "Play from beginning"). |
| Episode list with thumbnails, season tabs | exists (detail page). |
| Sort and filter on library pages, A-Z jump | exists (`app/browse.rs`). |
| Keyboard shortcut overlay | exists (`?`, `app/help.rs`). |
| Playlists: create and add | exists for the user's own playlists (detail "More" menu, `detail/playlist.rs`). |
| BoxSets as cards, "Latest" grouped by series | exists (FEATURES.md, Browsing). |
| Loading skeletons, error banners with retry | exist (hero and row skeletons; source banner with backoff and Retry). |
| Live refresh on the gateway's `LibraryChanged` | not done: the app has no Jellyfin WebSocket client (only the NOCTURNE server's `/api/v1/events`). Needs a socket in `crates/jellyfin-user`; a task of its own. |
| Show detail "Next up" strip | not done: Play on a show starts the next unwatched episode, but the page does not say which. |
| Add to playlist from a card (not only from detail) | not done. |
