# Capturing the screenshots

Every picture in `docs/screenshots/` (README) and `website/static/screens/` (site) comes from a generated demo library: invented titles, art drawn in code, no real posters, people or personal paths. Nothing is captured from a real library, server or desktop. The scripts are in `scripts/capture/`.

## 1. Demo library

`python3 -I scripts/demo_assets.py /tmp/lib` writes 12 films, 2 shows (17 episodes with thumbnails), music and photos under `/tmp/lib/media`, with `.nfo` files (cast, genres, runtimes), posters, backdrops and short clips. It needs Pillow, numpy and ffmpeg and takes about two minutes. `python3 -I scripts/capture/extra-art.py /tmp/lib/media` adds six more films (artwork, an upcoming premiere date and a two second clip) for the dashboard shots.

For the player shot, replace the clip of the first film (Ember Tide) with a longer one drawn from its backdrop: `ffmpeg -loop 1 -framerate 24 -i backdrop.jpg -f lavfi -i sine=frequency=110:sample_rate=48000 -vf "scale=2400:1350,zoompan=z='1.0+0.0004*on':d=1:x='iw/2-(iw/zoom/2)':y='ih/2-(ih/zoom/2)':s=1600x900:fps=24,noise=alls=2:allf=t,format=yuv420p" -t 45 -c:v libx264 -crf 18 -c:a aac -shortest out.mkv`.

## 2. The app (build server, nothing on your desktop)

The app is captured in a private `kwin_wayland --virtual` session with its own D-Bus, runtime directory, XDG directories and Secret Service, so it never touches your session, keyring or settings.

1. `scripts/remote-ci.sh cargo build -p nocturne-app -p nocturne-server --locked` builds the debug binaries (the debug hooks `NOCTURNE_SNAP` and `NOCTURNE_KEYS` exist only there).
2. Copy the demo media to the build server (for example `/tmp/media` with `Movies` and `Shows`).
3. `scripts/remote-ci.sh 'MEDIA=/tmp/media BIN=$CARGO_TARGET_DIR/debug/nocturne bash scripts/capture/scenes.sh [scene ...]'` captures the scenes into `dist/shots/`; `scripts/remote-ci.sh --pull dist/shots <dir>` brings them back. `scripts/capture/app.sh` is the single-scene driver (read its header for the variables). Windows are maximised and undecorated by a kwin rule, so a capture is the 1600x900 app without a title bar.
4. A debug build on a software renderer shows blurred placeholders until the artwork has decoded, so the scenes wait 20 to 30 seconds. Look at every capture; redo a scene whose delays were too short.
5. The video is a Wayland subsurface that the app's own window capture does not contain: the player scene takes compositor frames with `kshot.py` (KWin's screenshot interface) while the video is paused with the controls shown.
6. The Requests and Discover scenes need `python3 scripts/mock-requests.py` (invented TMDB and Seerr data on loopback 5871-5874). The server scenes need the throwaway server below.

## 3. The dashboard (and the app's server pages)

1. `scripts/capture/server.sh <debug nocturne-server> <work dir> <media dir>` starts a debug server on loopback 18760 with `NOCTURNE_SERVER_FAKE=1` (in-memory torrent engine, indexer and metadata, nothing leaves the machine; never 8099 or 8100). Use a copy of the media: the fake engine imports its "downloads" into the library folder. `scripts/capture/seed.sh <work dir> <media dir>` creates the first user, the libraries, the titles, the requests and invented users, and writes the token to `<work dir>/token`.
2. Reach it from the machine with the browser: `ssh -N -L 18760:127.0.0.1:18760 <build server>`.
3. `PW=<playwright index.mjs> CHROME=<headless chromium shell> TOKEN_FILE=<token file> node scripts/capture/dash.mjs <out dir>` renders the dashboard pages in a local headless Chromium (1440 px wide, dark, red accent, glass on; a light Home, a 390 px phone Home and the command palette too). The fake engine has no air dates and finishes a download within a poll, so the Queue, Calendar and Requests answers are replaced in the browser with invented ones (`FAKE` in `dash.mjs`). Never use a browser on the build server.

## 4. Website

Build with `cd website && npm ci && npm run build`, serve `website/build` on a loopback port and render the pages the same way (hero, `/features`, the install selector).

## 5. Publishing

`scripts/capture/publish.sh RAW.png <area>-<scene> docs/screenshots website/static/screens [site]` writes `docs/screenshots/<area>-<scene>.webp` (at most 1600 px wide, lowered in quality until it is at most 250 KB) and, with `site`, `website/static/screens/<area>-<scene>-800.webp` and `-1600.webp`. Areas: `app`, `dash`, `site`. Alt text for the site's images is in `website/src/lib/site.js`; the README table is in `README.md`.
