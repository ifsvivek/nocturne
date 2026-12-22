# Jellyfin app compatibility

NOCTURNE's server (`nocturne-server`, gateway module, port 8099) answers the Jellyfin API, so Jellyfin's own apps can sign in and play from it with no Jellyfin server installed. This page says which apps were targeted, what is checked and how, what is known not to work, and how to report a problem. NOCTURNE is not affiliated with the Jellyfin project, and the gateway is a compatible implementation of the API (studied for behaviour and API shape only), not Jellyfin.

## How it is checked

- **A conformance rig** (`crates/gateway/tests/parity.rs`) starts a throwaway gateway over a generated local library and compares it with the route list, field list and property types of Jellyfin's published 12.4.0 API document: routes the apps call, the JSON properties they read, and strict typing of the answers. Its ceilings only go down. The numbers, with the method, are in [dev/PARITY.md](dev/PARITY.md).
- **jellyfin-web** (the web client, which the official phone apps load from the gateway's `/web`) was replayed in a headless browser against a gateway over two throwaway Jellyfin servers and a local folder: sign-in, Home, libraries, item pages, search, favourites, playback and resume (`crates/gateway/tests/live_web.rs`, run by hand).
- **Remote control** was exercised with jellyfin-mpv-shim (`live_shim.rs`, run by hand).
- Everything else below was targeted from the clients' public behaviour and the API they use. **None of the native apps was run on a real phone or TV for this release.** "Targeted" means the routes and fields that app is known to use are served and type-checked, not that it was tested.

## Targeted clients

| Client | Status | Notes |
|---|---|---|
| Jellyfin web (browser) | Checked in a headless browser | Needs `jellyfin-web` (distribution package, `web_dir`, or the dashboard's Download jellyfin-web) |
| Jellyfin for Android and the phone apps that wrap the web client | Targeted, not run on a device | Use the web client served from `/web`; add the server at port 8099 |
| Jellyfin for Android TV | Targeted, not run on a TV | Native client; strict decoder |
| Swiftfin (iOS, tvOS) | Targeted, not run on a device | Native client; strict decoder |
| Findroid | Targeted, not run on a device | Native client; strict decoder |
| Infuse-like players that speak the Jellyfin API | Targeted by API shape | Behaviour depends on the player's own rules for what it decodes |
| Kodi with JellyCon | Targeted by API shape | Not tried |
| jellyfin-mpv-shim | Remote control checked | Controlled from the NOCTURNE app or another client |

## What works

- Sign-in with a NOCTURNE account (password, Quick Connect or your own API key), per-user libraries, parental limits, watched state, resume points and favourites.
- Home, Continue Watching, Next Up, Latest, libraries, search, genres, studios, people, years and filtered lists, for local folders and for Jellyfin servers behind the gateway.
- Item pages with the details of your `.nfo` files (cast, directors, studios, tags, collection), artwork resized to the size an app asks for, episode thumbnails and backdrops generated with `ffmpeg` when a video has none, and show, season and episode structure.
- Direct play with seeking, audio track switching done by the client, and text subtitles delivered as files (SRT, ASS, WebVTT).
- Playlists and collections created in an app (kept by the gateway), live updates when a library folder changes, and remote control of your own devices.

- Watch together (SyncPlay) between accounts of the same NOCTURNE server, with Jellyfin apps and the NOCTURNE desktop app in one group: create, join, queue, play, pause, seek, next and previous, repeat and shuffle. Everyone needs an account that may see what is played, and a guest cannot take part. Tested with protocol clients and NOCTURNE's own client, not yet with every official app. A group on a Jellyfin server behind the gateway stays on that server. Details in [syncplay.md](syncplay.md#groups-hosted-by-the-gateway).

## What does not work, by decision

- **Transcoding.** NOCTURNE plays every file directly: no transcoding, no remuxing, no burned-in subtitles. A device that cannot decode a file cannot play it, and the HLS addresses answer 404. This is the most common reason for a failed playback on a phone or TV: re-encode the file or use a player that decodes it. Image-based subtitles (PGS, VobSub, DVB) are shown only by players that decode them from the video.
- **Live TV and DVR, DLNA, plugins, remote administration of a Jellyfin server from an app.** Not part of the gateway.
- Administration screens of the Jellyfin apps (metadata editor, plugin catalog, scheduled tasks and so on) answer 404; use the NOCTURNE dashboard. To keep the apps from showing those entries, the gateway reports every account as a non-administrator (`IsAdministrator: false`) to apps; the trade-off is that an app's own admin-only buttons stay hidden even for an owner, while what the account may do on the NOCTURNE server is unchanged.

## Known gaps (measured)

From the conformance rig at the time of writing (see [dev/PARITY.md](dev/PARITY.md) for the current numbers and the full lists):

- 11 of the 184 operations that real clients use are still not served (lyrics, user images, live streams and a few legacy forms); a few more answer an error for a library that has nothing to show.
- 67 of the 155 fields of an item are never mentioned in the gateway's code, so no item carries them; the list by group is in [dev/PARITY.md](dev/PARITY.md).
- Trickplay thumbnails and chapter pictures are served only for titles that come from a Jellyfin server behind the gateway, not for local files.
- Strict clients (Android, Android TV, Swiftfin, Findroid) fail a whole screen on one wrongly typed field. The rig found none in the answers it can produce, but it cannot produce every answer, so a screen of such an app may still fail where this page says nothing.

## Reporting a problem

Open an issue at [github.com/ifsvivek/nocturne/issues](https://github.com/ifsvivek/nocturne/issues) and say:

- the app and its version, the device and operating system, and the NOCTURNE server version (`nocturne-server --version`);
- what you did, what you expected and what happened (a screenshot of the error helps);
- for a playback failure, the container and codecs of the file (`ffprobe`), because most of them are decided by what the device can decode;
- the lines from `nocturne-server logs` around the time of the problem. Remove addresses, user names and anything personal first.

Do not post API keys, passwords, tokens or the names of your own media. Security problems go through [SECURITY.md](../SECURITY.md), not a public issue.
