# App UI audit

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
