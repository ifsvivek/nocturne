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
| Search filter chips | type chips (All, Movies, Shows, ...), plus genre and decade chips (second pass): the years come with the hits, the genres from one batched `Items?ids=&fields=Genres` read per source after the hits land (`Backend::genres_of`, epoch-guarded, never blocks the list); only values that split the list are offered. |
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
| Live refresh on the gateway's `LibraryChanged` | done (second pass): `app/live.rs` runs one Iced subscription per signed-in source over the existing `syncplay::ws` client (keep-alive, backoff, header auth); `core/live.rs` batches `LibraryChanged`, `UserDataChanged` and `RefreshProgress` (2 s), the app refreshes Home's rows in place, a library page at its top and the detail page, never while a dialog or video is open, and the header shows the scan percentage. A separate socket from remote control's (that one exists only with the opt-in setting). |
| Show detail "Next up" strip | already existed (`Sec::Next`, `series_next_up`; the audit row was stale). The real gap was Home: an episode in Continue watching could also sit in Next up; `merge::drop_resumed` now removes it. |
| Add to playlist from a card (not only from detail) | done: a third card chip, a "+" on episode rows (detail page) and the `p` key open one picker (`app/playlists.rs`) that writes through `detail::perform_playlist` with the client of the item's own server. The hand-written list rows of the library page and the hand-written card widgets (`widget/cell.rs`) have no chip; the key covers them. |
| Add to collection (administrators) | not done: no collection write exists in `jellyfin-admin` or the gateway client, and it must go through an `Act` and the confirmation dialog (`on_confirm`) to mint `Confirmed`. A task for the admin module, not for a card button. |

## Retiring the old fallbacks (not done: needs a decision)

Looked at in the second pass and left alone on purpose.

- **The app's gateway helper** (`app/gateway.rs`, 1.3k lines; `core/gateway.rs`). Settings > Gateway is not only the helper: when this computer's server answers and runs its gateway module the same panel edits the server's `[gateway]` section, its QR code, certificates and devices (`Served`, `gw_served`, `settings_rows`, `Settings::gateway_own`). Removing it means choosing where those server controls live (the Server > Gateway tab has devices, Quick Connect codes and keys but no on/off, port, binding or QR). `core/gateway.rs` types (`Binding`, `GatewaySettings`, `Request`, `Response`, `TokenInfo`, `PendingCode`) are used by `server_client.rs` and `server.rs`, so only the process management goes (`locate`, `gateway_spawn`, `stop_child`, the helper unit, `Settings::gateway_*` rows and their `rows()` / `cycle()` indices with a settings version bump, the `qrcode` dependency if the QR moves, then `gen-notices.py`).
- **Hand-written pages next to the element-tree pages** still hold live code: the list view and name tabs of the library page, the pop-overs and the slots are drawn by them, and `theme-engine` is an optional feature that the hand-written pages serve when it is off. Remove them only page by page, with `NOCTURNE_ENGINE_UI` and the feature gone first, and only what the dead-code lint proves unreachable.
- Packaging files that still ship `nocturne-gateway`: `packaging/nocturne.spec`, `packaging/install.sh`, `packaging/arch/nocturne/PKGBUILD`, `scripts/build-linux-bin.sh`, `scripts/package.sh`, `scripts/package-deb.sh`, `scripts/package-rpm.sh`, `scripts/package-appimage.sh`, `scripts/get-nocturne.sh`, `scripts/gen-notices.py`, `.github/workflows/platforms.yml`, and the docs `docs/PACKAGING.md`, `PLATFORMS.md`, `SOURCES.md`, `ARCHITECTURE.md`, `FEATURES.md`, `ROADMAP.md`.

---

## QA pass 4: light mode, accents, admin and server pages, dialogs, small and large windows

Captures live in `~/.cache/nocturne-build/ui4` (never committed), made on the build server in a private kwin_wayland with the debug app: `NOCTURNE_KEYS` for the main app, the `NOCTURNE_PREVIEW=onboarding|admin` launchers, and compositor frames (KWin ScreenShot2) for the player. Debug builds now take `NOCTURNE_LOOK=light,blue,solid` (mode, accent, glass) so the previews, which never read the settings file, can be captured in any look, and `toast-<text>` as a debug key.

### Checked (dark and light, red accent; graphite and blue for a sample; glass off for Appearance, search, the Smart menu and a toast)
- Home, empty first-run screen, search with results, Collections, Calendar, Smart menu, account menu, Seerr dialog, Settings sections 1 to 12, update banner, toast.
- First-run walkthrough: Welcome, Where, Set up (demo and network worlds), Behave, Ready, and the two upgrade steps.
- Jellyfin admin screen (against an unreachable fake server: sidebar, error state, the Create user confirmation dialog).
- Player over a white and over a black clip: controls, subtitle, audio and settings menus, queue, help, stats, resume prompt, next-episode panel.
- 900x600 and 2560x1440 windows (kwin virtual output size).

### Defects found and fixed
- Onboarding Behave and Ready steps at 1280x800: the content filled the window and the wordmark touched the top edge. Windows under 860 px high now use the scrolling layout with padding.
- Onboarding Behave cards at 900 px wide: fixed card height cut the copy ("...where your", "renames or deletes"). The height now grows with the narrower card.
- New regression test `theme::tests::no_raw_colours_outside_the_theme`: no hex colour literal or `Color::from_rgb*` outside `theme.rs` / `palette.rs`. The existing 32-look contrast tests still pass; no colour role was added.

### Found and not fixed
- Header at 900 px wide: the nav strip's last visible link ("Favourites") shows a few pixels of its label next to the scroll chevron, under the Search button. A stronger fade stop did not change it, so the cause is the strip's clip, not the gradient (`widget/styled.rs` `paint_chevrons` and the strip width in `header_tree.rs`).
- Server pages (Downloads, Library, Requests, Storage, Sources, Gateway) were captured only in their Connecting / Loading / empty states: the throwaway `nocturne-server` with fakes did not answer in most runs of the headless session (keyring setup), so populated pages and the Server tab bar were not judged. One dark capture of the empty Library page was fine.
- Jellyfin admin pages with data: no Jellyfin server on the build machine; only the shell and error state were checked.
- Not captured: loading skeletons (the snapshot hook waits for the first complete draw), Requests/Discover (need a Seerr mock), hover, focus and tooltip states (no pointer in the harness), the Add to playlist picker and context menus in light mode, scale factors 1.5 and 2.0.
