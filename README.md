<p align="center"><img src="packaging/nocturne.svg" alt="NOCTURNE" width="96"></p>

<h1 align="center">NOCTURNE</h1>

<p align="center"><strong>Your media. Your night.</strong></p>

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
docs/screenshots/themes.webp     Settings > Themes with the built-in themes
docs/screenshots/studio.webp     Theme Studio with an element picked on Home
docs/screenshots/server-look.webp  Home drawn in a server's own look (Jellyfin layout mode)
docs/screenshots/calendar.webp   Calendar, week view, with entries marked On your server, Airing soon and Not on your servers (make-demo-library.sh build --upcoming)
docs/screenshots/requests.webp   The Requests page (throwaway Seerr, scripts/test-seerr.sh)
docs/screenshots/gallery.webp    Settings > Themes, Gallery view with the Official cards
docs/screenshots/gateway.webp    Settings > Gateway with the gateway on (loopback address, demo data)
docs/screenshots/discover.webp   Requests > Discover (scripts/mock-requests.py)
docs/screenshots/dashboard.webp  The server's web dashboard, Dashboard page (debug nocturne-server with NOCTURNE_SERVER_FAKE=1, temp XDG dirs, headless Chromium)
docs/screenshots/queue.webp      The dashboard's Queue with a download in progress (same run)
docs/screenshots/app-servers.webp  The app's Settings > NOCTURNE Servers with this computer's server (scripts/run-isolated.sh, headless sway)
docs/screenshots/app-downloads.webp  The app's Server > Downloads page (same run)
-->

| | |
|---|---|
| ![Movie page with the versions and sources picker](docs/screenshots/detail.webp) | ![Playback inside the app window](docs/screenshots/player.webp) |
| ![Settings > Themes with the built-in themes](docs/screenshots/themes.webp) | ![Theme Studio editing an element of Home](docs/screenshots/studio.webp) |
| ![Home in a Jellyfin server's own look](docs/screenshots/server-look.webp) | ![Settings > Gateway with the address, QR code and devices](docs/screenshots/gateway.webp) |
| ![Requests > Discover with trending titles](docs/screenshots/discover.webp) | ![The server's web dashboard](docs/screenshots/dashboard.webp) |
| ![The dashboard's download queue](docs/screenshots/queue.webp) | ![Settings > NOCTURNE Servers in the app](docs/screenshots/app-servers.webp) |

Screenshots show a generated demo library, not personal media.

## Highlights

- **The app**: one library over local folders, Jellyfin servers and NOCTURNE servers, with in-window playback. It works on its own; a server is optional.
- **The server** (`nocturne-server`, Linux): one headless program and one user service with modules you switch on one by one: a library manager for movies, shows, music and books, downloads with a built-in torrent engine (off by default, and only through indexers you add), requests, the gateway for Jellyfin apps, other servers as sources, storage on local disks, network shares and remote machines, and a web dashboard. The app manages it from Settings > NOCTURNE Servers.
- One library over local folders and any number of Jellyfin servers, each with its own account. A title found in several places appears once, with the other copies offered as versions and sources.
- Local folders are scanned for names, `.nfo` files and sidecar artwork. Files are never modified, moved or deleted.
- Video plays inside the app window through libmpv with hardware decoding, or in VLC or an mpv window if you prefer. HDR video is tone-mapped to SDR, with an optional HDR pop-out window.
- Themes are CSS, drawn by a native engine with no browser inside. A gallery installs the official ones in a click, Theme Studio edits any element of the live screens, and each server can use its own look.
- A Calendar of upcoming episodes from your servers and Trakt, and optional requests to a Seerr server for titles you do not have yet.
- A gateway for your phone and TV: one Jellyfin-compatible address over all your servers and folders, so Jellyfin apps and the Jellyfin web client can browse and play from it. Off by default, part of the server since 0.7.5.
- A Requests button with a Discover view of trending, popular and upcoming titles, and requests through Seerr, or kept on your computer with optional Radarr and Sonarr.
- Read-only by default: nothing on a server changes until you switch on server changes in Settings.
- Signed pacman, apt and dnf repositories, and in-app updates for per-user installs.
- Trakt scrobbling and history import, SyncPlay for watching together, and playlists, a music queue and offline copies.
- An admin area for server owners: users, libraries, tasks, devices, logs, plugins and more, each change behind a confirmation dialog.

The complete list is in [docs/FEATURES.md](docs/FEATURES.md).

## Install

Linux on x86_64 under Wayland is the supported platform. Arch is the primary test target.

From 0.7.5 there are two Linux packages: `nocturne`, the desktop app, depends on `nocturne-server`, the headless server (library manager, downloads, gateway, web dashboard), so installing the app brings both. A headless machine (a NAS, a home server) installs only `nocturne-server` from the same repositories (`sudo pacman -Syu nocturne-server`, `sudo apt install nocturne-server`, `sudo dnf install nocturne-server`), then runs `nocturne-server install` to start it as a user service and print the dashboard address.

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
curl -LO https://github.com/ifsvivek/nocturne/releases/download/v0.7.5/nocturne-0.7.5-x86_64-linux.tar.gz
curl -LO https://github.com/ifsvivek/nocturne/releases/download/v0.7.5/nocturne-0.7.5-x86_64-linux.tar.gz.sha256
sha256sum -c nocturne-0.7.5-x86_64-linux.tar.gz.sha256
tar xf nocturne-0.7.5-x86_64-linux.tar.gz && cd nocturne-0.7.5-x86_64-linux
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

## Getting started

1. Start NOCTURNE. The first-run setup asks whether you want a local library, a server, or both.
2. For a local library, add a folder. For a server, enter its address and sign in with a password or Quick Connect.
3. Browse, search with Ctrl+K or `/`, and press `?` for the keyboard shortcuts.
4. Everything else is in Settings: sources, themes, playback, updates and the opt-in features.

## The server

`nocturne-server` runs on the computer with the app or on its own on a NAS or home server. Every module is off until you switch it on.

```sh
nocturne-server install     # install and start the user service; prints the dashboard address with a one-time setup code
nocturne-server open        # print the dashboard link again (with the setup code until setup is done)
nocturne-server status      # modules, queue and jobs
nocturne-server logs -f
```

- **Dashboard**: open `http://127.0.0.1:8100` (or the link from `install`) and create the administrator with the setup code. It has the library, calendar, queue, history, requests, indexers, quality profiles, storage, servers, gateway, API keys and settings. The app shows the same server under Settings > NOCTURNE Servers and in its Server pages; on the same computer it is the administrator through a local socket, without a password.
- **Downloads** are off by default. NOCTURNE ships no indexers or trackers: add your own Torznab or Newznab addresses (Prowlarr and Jackett provide them). The torrent engine can be bound to a network interface such as a VPN. Usenet results are not grabbed yet. Imports go only into library folders you choose, by hardlink or copy, and never overwrite or delete a file NOCTURNE did not import.
- **Gateway for Jellyfin apps**: switch on the gateway module and point a Jellyfin app or a browser at port 8099. It shows all your servers and folders as one library; sign in with the gateway's password, Quick Connect, or an API key. A phone needs "local network" binding; for anywhere else use your own HTTPS certificate, a private overlay such as Tailscale, or your own `cloudflared` tunnel. The official Jellyfin phone apps load the Jellyfin web client from the gateway's `/web`: without a Jellyfin server as a source, install the `jellyfin-web` package (an optional dependency of `nocturne-server`; Arch `pacman -S jellyfin-web`, Debian/Ubuntu/Fedora from Jellyfin's repository), set `web_dir` under `[gateway]`, or press Download jellyfin-web on the dashboard's Gateway page.
- **Exposure**: both ports bind to this computer only by default. To use the dashboard from another machine, set `http.binding` (`nocturne-server config set http.binding lan`, then `nocturne-server restart`).

On a headless machine, `nocturne-server install --linger` keeps the service running without a login, but the keyring unlocks only at login. Details: [docs/FEATURES.md](docs/FEATURES.md#server-075) and [docs/dev/SERVER_PLAN.md](docs/dev/SERVER_PLAN.md).

## Privacy and safety

NOCTURNE changes nothing on a media server unless you turn on `allow_server_writes` in Settings. Sign-in tokens and indexer keys live only in the system keyring. The app never modifies files in your media folders; the server's library import adds files only to library folders you chose and never deletes a file it did not import. Downloads are off by default. Which actions write to a server, and when, is listed in [docs/WRITES.md](docs/WRITES.md).

## Documentation

See [docs/README.md](docs/README.md) for the full index: [Features](docs/FEATURES.md), [Sources](docs/SOURCES.md), [Platforms](docs/PLATFORMS.md), [Roadmap](docs/ROADMAP.md) and [Architecture](docs/ARCHITECTURE.md).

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
