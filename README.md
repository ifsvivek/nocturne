<h1 align="center"><picture><source media="(prefers-color-scheme: dark)" srcset="brand/svg/lockup-horizontal-negative.svg"><img src="brand/svg/lockup-horizontal-positive.svg" alt="NOCTURNE" width="360"></picture></h1>

<p align="center"><strong>YOUR MEDIA. YOUR NIGHT.</strong></p>

<p align="center">A native media center written in Rust, in two parts: a desktop app where local folders and any number of Jellyfin and NOCTURNE servers appear as one library, with video inside the app window, and a headless server that manages, downloads and serves your library.</p>

<p align="center">
<a href="https://nocturne.ifsvivek.in">Website</a> ·
<a href="https://github.com/ifsvivek/nocturne/releases/latest">Download</a> ·
<a href="docs/README.md">Docs</a> ·
<a href="CHANGELOG.md">Changelog</a>
</p>

<p align="center">
<a href="https://github.com/ifsvivek/nocturne/releases/latest"><img src="https://img.shields.io/github/v/release/ifsvivek/nocturne?include_prereleases&label=release" alt="Latest release"></a>
<a href="LICENSE"><img src="https://img.shields.io/github/license/ifsvivek/nocturne" alt="License: GPL-3.0-or-later"></a>
<img src="https://img.shields.io/badge/platform-Linux%20%7C%20Windows%20%7C%20macOS-informational" alt="Platforms: Linux, with Windows and macOS previews">
</p>

![Home: continue watching and latest rows over local and server media](docs/screenshots/home.webp)

<!--
Screenshots to capture for each release, from the generated demo library (scripts/make-demo-library.sh):
docs/screenshots/home.webp       Home with the hero, Continue Watching and a latest row
docs/screenshots/detail.webp     A movie page with the versions and sources picker open
docs/screenshots/player.webp     In-window playback with the controls shown
docs/screenshots/calendar.webp   Calendar, week view, with entries marked On your server, Airing soon and Not on your servers (make-demo-library.sh build --upcoming)
docs/screenshots/requests.webp   The Requests page (throwaway Seerr, scripts/test-seerr.sh)
docs/screenshots/gateway.webp    Settings > Gateway with the gateway on (loopback address, demo data)
docs/screenshots/discover.webp   Requests > Discover (scripts/mock-requests.py)
docs/screenshots/dashboard.webp  The server's web dashboard, Dashboard page (debug nocturne-server with NOCTURNE_SERVER_FAKE=1, temp XDG dirs, headless Chromium)
docs/screenshots/queue.webp      The dashboard's Queue with a download in progress (same run)
docs/screenshots/app-servers.webp  The app's Settings > NOCTURNE Servers with this computer's server (scripts/run-isolated.sh, headless sway)
docs/screenshots/app-downloads.webp  The app's Server > Downloads page (same run)
docs/screenshots/users.webp      The dashboard's Users page with invented users and roles (debug nocturne-server, NOCTURNE_SERVER_FAKE=1, temp XDG dirs, headless Chrome)
docs/screenshots/roles.webp      The dashboard's role editor of a custom role (same run)
docs/screenshots/server-library.webp  The dashboard's Library after a scan of the demo folders (same run)
docs/screenshots/web-play.webp   jellyfin-web playing a demo film through the server's gateway, no Jellyfin server (same run)
docs/screenshots/app-home-server.webp  The app's Home browsing that server (scripts/headless-session.sh)
docs/screenshots/first-run-server.webp  First run, Where is your media? with A NOCTURNE server focused
-->

| | |
|---|---|
| ![Movie page with the versions and sources picker](docs/screenshots/detail.webp) | ![Playback inside the app window](docs/screenshots/player.webp) |
| ![Settings > Gateway with the address, QR code and devices](docs/screenshots/gateway.webp) | ![Requests > Discover with trending titles](docs/screenshots/discover.webp) |
| ![The server's web dashboard](docs/screenshots/dashboard.webp) | ![The dashboard's download queue](docs/screenshots/queue.webp) |
| ![Settings > NOCTURNE Servers in the app](docs/screenshots/app-servers.webp) | ![The Jellyfin web client playing from the NOCTURNE server, no Jellyfin installed](docs/screenshots/web-play.webp) |
| ![The app's Home browsing a NOCTURNE server](docs/screenshots/app-home-server.webp) | ![The dashboard's Users page with roles and age limits](docs/screenshots/users.webp) |
| ![The dashboard's role editor](docs/screenshots/roles.webp) | ![The dashboard's Library after a scan of existing folders](docs/screenshots/server-library.webp) |
| ![First run: Where is your media? with A NOCTURNE server](docs/screenshots/first-run-server.webp) | |

Screenshots show a generated demo library, not personal media.

## Highlights

- **The app**: one library over local folders, Jellyfin servers and NOCTURNE servers, with in-window playback. It works on its own; a server is optional.
- **The server** (`nocturne-server`, Linux): one headless program and one user service with modules you switch on one by one: a library manager for movies, shows, music and books, downloads with a built-in torrent engine (off by default, and only through indexers you add), requests, the gateway for Jellyfin apps, other servers as sources, storage on local disks, network shares and remote machines, and a web dashboard. It is also a media server of its own: it scans your folders for artwork and details, plays every file directly (no transcoding), and serves the official Jellyfin phone apps with no Jellyfin installed, with users, roles and parental limits for everyone in the house. The app browses it as `Media from <server name>` and manages it from Settings > NOCTURNE Servers.
- One library over local folders and any number of Jellyfin servers, each with its own account. A title found in several places appears once, with the other copies offered as versions and sources.
- Local folders are scanned for names, `.nfo` files and sidecar artwork. Files are never modified, moved or deleted.
- Video plays inside the app window through libmpv with hardware decoding, or in VLC or an mpv window if you prefer. HDR video is tone-mapped to SDR, with an optional HDR pop-out window.
- One built-in look, black with one red accent: pick System, Light or Dark, one of eight accent colours and the glass effect on or off. There are no custom themes, no Theme Studio and no custom CSS since 2.0 (see the [changelog](CHANGELOG.md)).
- A Calendar of upcoming episodes from your servers and Trakt, and optional requests to a Seerr server for titles you do not have yet.
- A gateway for your phone and TV: one Jellyfin-compatible address over all your servers and folders, so Jellyfin apps and the Jellyfin web client can browse and play from it. Files are played directly, never transcoded. Off by default, part of the server since 0.7.5. What is known to work and what is not: [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md).
- A Requests button with a Discover view of trending, popular and upcoming titles, and requests through Seerr, or kept on your computer with optional Radarr and Sonarr.
- Read-only by default: nothing on a server changes until you switch on server changes in Settings.
- Signed pacman, apt and dnf repositories, and in-app updates for per-user installs.
- Trakt scrobbling and history import, SyncPlay for watching together, and playlists, a music queue and offline copies.
- An admin area for server owners: users, libraries, tasks, devices, logs, plugins and more, each change behind a confirmation dialog.

The complete list is in [docs/FEATURES.md](docs/FEATURES.md).

## Two ways to use it

### With Jellyfin

You already run a Jellyfin server and want a better desktop client.

1. Install the desktop app, `nocturne` (commands for your distribution under [Install](#install)).
2. Start it. At "Where is your media?" pick **A Jellyfin server**, enter its address and sign in with a password or Quick Connect. Add more servers or local folders later in Settings > Sources.
3. Browse, search with Ctrl+K or `/`, press `?` for the keyboard shortcuts.

Nothing on the Jellyfin server changes until you switch on server changes in Settings. The `nocturne-server` package comes along as a dependency but stays idle until you install its service.

### Standalone (no Jellyfin)

NOCTURNE is the media server: it scans your folders, fetches artwork and details, sends every file as it is (direct play, no transcoding) and serves the official Jellyfin phone and TV apps. A device that cannot decode a file cannot play it; which clients were tried is in [docs/COMPATIBILITY.md](docs/COMPATIBILITY.md).

On the machine that holds your media (a desktop, a NAS, a home server):

```sh
sudo pacman -Syu nocturne-server ffmpeg jellyfin-web   # or apt / dnf install; ffmpeg and jellyfin-web are optional
nocturne-server install                                # starts the user service, prints the dashboard link with a one-time setup code
```

Open the link (`http://127.0.0.1:8100`) and create the owner account. Under Settings > Modules switch on the library manager, storage and the gateway, then add your media folders under Storage (Add library folder). The folder is scanned read-only: titles are matched by `.nfo` ids or by name and year, with posters, backdrops, logos, cast and episode stills. `ffmpeg` is optional and never used to play: the server uses it for thumbnails and previews cut from your videos, stream details (with `ffprobe`) and subtitle conversion; `jellyfin-web` is the web client the official phone apps load (Debian, Ubuntu and Fedora get it from Jellyfin's repository, or press Download jellyfin-web on the dashboard's Gateway page).

**Family and friends.** Under Users, invite people with a one-time link or add them yourself, and give each a role: Owner, Administrator, Library manager, Member, Restricted / Kids, Guest, or one of your own. Each person sees only the libraries you allow, within their own parental limit, and has their own watched state and resume points.

**Phones and TVs.** In a Jellyfin app, add the server at port 8099 of that machine (switch the gateway to local network first) and sign in with your own NOCTURNE account. **This desktop**: install `nocturne` and pick **A NOCTURNE server** at "Where is your media?"; the server on the same computer is found by itself, others by address or on the network.

## Install

Linux on x86_64 under Wayland is the supported platform. Arch is the primary test target.

There are two packages with their own versions: `nocturne`, the desktop app, and `nocturne-server`, the headless server. Installing the app brings the server package; a machine without a screen installs only `nocturne-server` (`sudo pacman -Syu nocturne-server`, `sudo apt install nocturne-server`, `sudo dnf install nocturne-server`). Any app works with any server that speaks its API generation; Settings > NOCTURNE Servers says when one of them needs an update.

**The simplest way** is one script that asks whether you want the desktop app, the server or both, and picks the right route for your distribution (the signed repositories on Arch, Debian, Ubuntu and Fedora, the release tarballs anywhere else). It prints every command before it runs, uses `sudo` only for the system steps, and starts the server's service and shows the dashboard link when you install the server:

```sh
curl -fsSL https://nocturne.ifsvivek.in/install.sh | sh
```

Read it first at [nocturne.ifsvivek.in/install.sh](https://nocturne.ifsvivek.in/install.sh) (it is `scripts/get-nocturne.sh` in this repository). Options: `--app`, `--server` or `--both` to skip the menu, `--yes`, `--dry-run` (print only), `--prefix DIR` and `--tarball` (release tarballs; per user in `~/.local` by default), `--no-deps`, `--uninstall`. To pass them through the pipe: `curl -fsSL https://nocturne.ifsvivek.in/install.sh | sh -s -- --both --dry-run`. The manual steps for each distribution follow.

<details>
<summary><strong>Arch Linux and derivatives</strong> (package repository, recommended)</summary>

Signed packages; NOCTURNE then updates with the rest of your system. pacman installs `mpv` and every other runtime library. Step-by-step page: [nocturne.ifsvivek.in/repo](https://nocturne.ifsvivek.in/repo).

```sh
# 1. Trust the NOCTURNE signing key
curl -fsSL https://nocturne.ifsvivek.in/repo/ARCH-GPG-KEY | sudo pacman-key --add -
sudo pacman-key --lsign-key 5204B42AF768DE210D4979E397FA02EFCF1A4E3B

# 2. Add the repository (one line; works in bash, zsh and fish)
printf '%s\n' '' '[nocturne]' 'SigLevel = Required TrustedOnly' 'Server = https://nocturne.ifsvivek.in/repo/arch/$arch' | sudo tee -a /etc/pacman.conf

# 3. Install
sudo pacman -Syu nocturne
```

The key fingerprint is `5204 B42A F768 DE21 0D49 79E3 97FA 02EF CF1A 4E3B`. To build the packages yourself, run `makepkg -si` in `packaging/arch/nocturne-server/`, then in `packaging/arch/nocturne/`, after cloning the repository.

</details>

<details>
<summary><strong>Debian 13, Ubuntu 24.04 and newer</strong> (apt repository)</summary>

```sh
curl -fsSL https://nocturne.ifsvivek.in/repo/NOCTURNE-GPG-KEY.gpg | sudo tee /usr/share/keyrings/nocturne.gpg >/dev/null
echo 'deb [signed-by=/usr/share/keyrings/nocturne.gpg] https://nocturne.ifsvivek.in/repo/deb stable main' | sudo tee /etc/apt/sources.list.d/nocturne.list
sudo apt update && sudo apt install nocturne
```

Check the key with `gpg --show-keys /usr/share/keyrings/nocturne.gpg`; the fingerprint is the one above. On Ubuntu 24.04 (libmpv 0.37) video plays in a separate mpv window.

</details>

<details>
<summary><strong>Fedora</strong> (dnf repository)</summary>

mpv's library comes from RPM Fusion (free), so enable it first.

```sh
sudo dnf install https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-$(rpm -E %fedora).noarch.rpm
sudo dnf config-manager addrepo --from-repofile=https://nocturne.ifsvivek.in/repo/rpm/nocturne.repo
sudo dnf install nocturne
```

`dnf` asks once to import the signing key; compare the fingerprint above and answer `y`. The `addrepo` form is dnf5 (Fedora 41 and newer). On dnf4 use `sudo dnf config-manager --add-repo https://nocturne.ifsvivek.in/repo/rpm/nocturne.repo`.

</details>

<details>
<summary><strong>Other distributions</strong> (release tarball)</summary>

```sh
# the desktop app
curl -LO https://github.com/ifsvivek/nocturne/releases/download/app-v0.7.6/nocturne-0.7.6-x86_64-linux.tar.gz
curl -LO https://github.com/ifsvivek/nocturne/releases/download/app-v0.7.6/nocturne-0.7.6-x86_64-linux.tar.gz.sha256
sha256sum -c nocturne-0.7.6-x86_64-linux.tar.gz.sha256
tar xf nocturne-0.7.6-x86_64-linux.tar.gz && cd nocturne-0.7.6-x86_64-linux
# the server works the same way: nocturne-server-0.8.0-x86_64-linux.tar.gz from the server-v0.8.0 release
sudo ./install.sh              # installs to /usr/local (PREFIX changes it); `sudo ./install.sh uninstall` removes it
```

The installer checks the runtime libraries and installs missing ones with your package manager (it prints the command first; `--no-deps` skips this). The binary is built on current Arch and needs a recent glibc.

</details>

<details>
<summary><strong>Windows and macOS</strong> (unsigned previews)</summary>

Both are attached to the [GitHub release](https://github.com/ifsvivek/nocturne/releases/latest) and are unsigned, so the system warns on first start. Video plays in mpv's own window on macOS. Details: [docs/PLATFORMS.md](docs/PLATFORMS.md).

</details>

<details>
<summary><strong>Build from source</strong></summary>

libmpv is loaded at run time, so no development files are needed.

```sh
# Arch: sudo pacman -S rust pkgconf mpv vulkan-icd-loader libxkbcommon
# Debian/Ubuntu (names may differ): pkg-config libvulkan1 libxkbcommon0 libwayland-client0 libdbus-1-dev libmpv2
git clone https://github.com/ifsvivek/nocturne && cd nocturne
cargo build --release --locked      # stable Rust 1.89+; a clean release build takes several minutes (fat LTO)
./target/release/nocturne
```

</details>

Optional: VLC, if you want to play in it (Settings > Video player > Player). NOCTURNE detects it and never bundles it.

Runtime needs: a Wayland session, a Vulkan driver, EGL, libmpv (or the `mpv` program), and a Secret Service provider (gnome-keyring, KWallet or KeePassXC) to remember sign-ins. Problems starting the app are covered in [docs/README.md](docs/README.md#troubleshooting).

## The server

`nocturne-server` runs on the computer with the app or on its own on a NAS or home server. Every module is off until you switch it on.

```sh
nocturne-server install     # install and start the user service; prints the dashboard address with a one-time setup code
nocturne-server open        # print the dashboard link again (with the setup code until setup is done)
nocturne-server status      # modules, queue and jobs
nocturne-server logs -f
nocturne-server update      # replaces a per-user install, or names the package manager's command
```

- **Dashboard**: open `http://127.0.0.1:8100` (or the link from `install`) and create the owner with the setup code. It has the library, calendar, queue, history, requests, indexers, quality profiles, storage, servers and gateway, and for administrators users, roles, devices, activity, scheduled tasks, backup and restore, logs, notifications and server info; everyone has a Profile page for their password, API keys and devices. The app shows the same server under Settings > NOCTURNE Servers and in its Server pages; on the same computer it is the owner through a local socket, without a password.
- **Library**: folders are scanned read-only and watched while the service runs (`[library] watch`), so a new file shows up shortly after the folder settles, without a manual scan. Missing artwork is cut from the video with `ffmpeg` (episode thumbnails, backdrops; `generate_thumbnails`), and Refresh artwork and a TMDB key (Settings > Metadata) fill in posters and details. Cast, studios, tags, collections and other details of your `.nfo` files reach the Jellyfin apps, which also get playlists and collections of their own and pictures resized to the size they ask for.
- **Downloads** are off by default. NOCTURNE ships no indexers or trackers: add your own Torznab or Newznab addresses, or import them from your Prowlarr (Prowlarr and Jackett provide them). What happens after an import is a setting: keep seeding, stop, or remove the torrent. Season packs and anime named by absolute number are imported too. The torrent engine can be bound to a network interface such as a VPN. Usenet results are not grabbed yet. Imports go only into library folders you choose, by hardlink or copy, and never overwrite or delete a file NOCTURNE did not import.
- **Gateway for Jellyfin apps**: switch on the gateway module and point a Jellyfin app or a browser at port 8099. It shows your library folders and every server you added as one library; each person signs in with their own NOCTURNE account (password, Quick Connect or their own API key). A phone needs "local network" binding; for anywhere else use your own HTTPS certificate, a private overlay such as Tailscale, or your own `cloudflared` tunnel. The official phone apps load the Jellyfin web client from the gateway's `/web`: without a Jellyfin server as a source, install `jellyfin-web`, set `web_dir` under `[gateway]`, or press Download jellyfin-web on the dashboard's Gateway page. Playback is direct play only: files are sent as they are with seeking, never transcoded or burned in; text subtitles go out as files.
- **Backups**: Backup & restore saves the whole server as one file (no tokens or keyring secrets, but user password hashes), so keep it private.
- **Exposure**: both ports bind to this computer only by default. To use the dashboard from another machine, set `http.binding` (`nocturne-server config set http.binding lan`, then `nocturne-server restart`).

On a headless machine, `nocturne-server install --linger` keeps the service running without a login, but the keyring unlocks only at login. Details: [docs/FEATURES.md](docs/FEATURES.md#server) and [docs/dev/SERVER_PLAN.md](docs/dev/SERVER_PLAN.md).

## Privacy and safety

NOCTURNE changes nothing on a media server unless you turn on `allow_server_writes` in Settings. Sign-in tokens and indexer keys live only in the system keyring. The app never modifies files in your media folders; the server's library import adds files only to library folders you chose and never deletes a file it did not import. Downloads are off by default. Which actions write to a server, and when, is listed in [docs/WRITES.md](docs/WRITES.md).

## Documentation

See [docs/README.md](docs/README.md) for the full index: [Features](docs/FEATURES.md), [Jellyfin app compatibility](docs/COMPATIBILITY.md), [Sources](docs/SOURCES.md), [Platforms](docs/PLATFORMS.md), [Roadmap](docs/ROADMAP.md), [Architecture](docs/ARCHITECTURE.md) and the [brand](docs/BRAND.md) (brand book: [brand/NOCTURNE-Brand-Book.pdf](brand/NOCTURNE-Brand-Book.pdf)).

## Contributing

Pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) covers setup, the throwaway-server test workflow and the ground rules. Coding agents should also read [CLAUDE.md](CLAUDE.md) and [AGENTS.md](AGENTS.md). Report security problems as described in [SECURITY.md](SECURITY.md).

## License

GPL-3.0-or-later. See [LICENSE](LICENSE); third-party licences are listed in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).

NOCTURNE is not affiliated with, endorsed by or sponsored by the Jellyfin project.

## Acknowledgements

- [Jellyfin](https://jellyfin.org/) is the media server NOCTURNE works with. "Jellyfin" and its logo are trademarks of the Jellyfin project, used here only to say which server this client talks to.
- [Iced](https://iced.rs/) is the UI framework (MIT).
- [mpv](https://mpv.io/) and libmpv provide playback and hardware decoding.
- [Rust](https://www.rust-lang.org/) and the crates NOCTURNE builds on, including tokio, reqwest, rustls, serde, zbus, keyring, wayland-client and image. Licences are in [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
