# Packaging

Built and checked on Arch Linux, x86_64, Wayland (Hyprland), mpv 0.41.0, Rust 1.99. The dependency list below is the Iced build's (derived 2026-11-16 from `target/release/nocturne`). Other distributions and architectures: package names were checked to exist in the default repos of Debian stable, Fedora and openSUSE Tumbleweed (containers), nothing more. Debian/Fedora/openSUSE builds are UNVERIFIED.

**One variable names the app package.** `scripts/package.sh`, `scripts/perf.sh` and `packaging/PKGBUILD` default to package `nocturne-app` (`crates/app`) / binary `nocturne`; `scripts/gen-notices.py` and `scripts/test-playback.sh` take the same `PKG`/`BIN`). The installed name is always `nocturne`.

Linux formats: Arch package, tarball, **.deb** and **.rpm** (0.4, built in distro containers, see below). Since 0.5.0 an AppImage is built by the release workflow and shipped as **experimental** (about 107 MB, bundles its own libraries; the repositories are the recommended way). The Windows installer is built (wine-tested; first native run is the manual CI workflow) and the macOS script is written, first run also via that workflow (below). Per-platform libmpv handling and the footprint budget are in [PLATFORMS.md](PLATFORMS.md).

**Two packages from one build (0.7.5).** `nocturne-server` is the headless server alone: `/usr/bin/nocturne-server` and its licence files. It links only glibc, `libgcc_s` and `libdbus-1` (keyring) and opens nothing with `dlopen`, so it pulls in no mpv, Vulkan, Wayland or fonts and fits a headless machine; optional: a Secret Service provider (indexer keys, source tokens), `cloudflared` (tunnel module), SMB/NFS tools (storage mounts), `jellyfin-web` (Arch `optdepends`, deb and rpm `Suggests`: the web client the official Jellyfin phone apps load from the gateway's `/web` when no Jellyfin server is a source; the gateway serves `[gateway] web_dir`, then `/usr/share/jellyfin-web`, `/usr/share/jellyfin/web`, `/usr/lib/jellyfin/bin/jellyfin-web`, then a copy the dashboard downloaded, then a Jellyfin source's. NOCTURNE does not ship jellyfin-web, so it is not in THIRD_PARTY_NOTICES). No systemd unit is shipped: `nocturne-server install` writes the user unit with the real binary path (`core/user_unit.rs`). `nocturne` is the desktop app plus `nocturne-gateway` and depends on the same version of `nocturne-server`, so the local server the app manages is always there. Arch: one split PKGBUILD (`pkgbase=nocturne`, `pkgname=(nocturne nocturne-server)`); Debian: two .deb from `scripts/package-deb.sh`; Fedora: the spec's `server` subpackage. The tarball and the in-app updater keep shipping all three binaries side by side. Installing the app from a downloaded file (not the repositories) needs both files: `apt install ./nocturne-server_<ver>_amd64.deb ./nocturne_<ver>_amd64.deb`.

**libmpv version the app really needs: mpv 0.40 or newer.** The embedded player sets `background=color` (`crates/player/src/embedded.rs`), which mpv 0.35 and 0.37 reject (`mpv_set_option_string` returns -7, verified on Debian 12's 0.35.1 and Ubuntu 24.04's 0.37.0; accepted by Debian 13's 0.40.0 and Arch's 0.41). With an older libmpv the app does not crash: it logs `embedded unavailable (mpv: init: error setting option), using the external player` and plays through the external `mpv` binary (hence `mpv` is a Recommends in the .deb). A code change (set that option after init and ignore the error, or drop it when unsupported) would make in-window video work on Ubuntu 24.04; it is not part of the packaging.

## Install paths

| File | Path under `PREFIX` |
|---|---|
| binary | `bin/nocturne` |
| desktop entry | `share/applications/io.github.ifsvivek.nocturne.desktop` (`StartupWMClass=nocturne`, matching the window `app_id`) |
| AppStream | `share/metainfo/io.github.ifsvivek.nocturne.metainfo.xml` |
| icons | `share/icons/hicolor/{48x48,128x128,256x256,512x512}/apps/nocturne.png`, `scalable/apps/nocturne.svg` |
| licenses | `share/licenses/nocturne/{LICENSE,THIRD_PARTY_NOTICES.md}` |

## Runtime dependencies

How this was derived (all from the release binary, not from memory): `readelf -d` NEEDED shows only `libdbus-1.so.3`, `libEGL.so.1` (player's EGL glue), `libudev.so.1` (gamepad input, `gilrs`, since 0.4), `libgcc_s.so.1`, `libm.so.6`, `libc.so.6`; these three are load-time requirements (missing = loader error). Everything else is opened with `dlopen` (invisible to `readelf`/namcap): the names are visible in the binary (`libEGL.so.1`, `libwayland-client.so.0`, `libwayland-egl.so.1`, `libxkbcommon.so.0`) or are assembled from immediates by the compiler (`libvulkan.so.1` from `ash::Entry::load`; found as the `libvulka`+`kan.so.1` byte pair) and confirmed in the crate sources under `~/.cargo/registry` (`ash-0.38 entry.rs`, `xkbcommon-dl`, `wayland-sys`, winit `wayland-dlopen`). libmpv: `crates/player/src/mpv_ffi.rs` (`SONAME = "libmpv.so.2"`, `libloading`), verified at run time in the container (`scripts/test-playback.sh`).

**Dropped with GPUI** (not in NEEDED, no string in the binary): `libfontconfig`, `libfreetype` (the Iced text stack, cosmic-text/fontdb, parses `fonts.conf` in pure Rust; `fontconfig-parser`), `libxcb`. **0.5 dropped X11 entirely:** Iced is built without its x11 feature, so `libX11`, `libX11-xcb`, `libXcursor`, `libXi`, `libxcb` and `libxkbcommon-x11` are no longer dependencies of any package (libmpv or Mesa may still pull some of them through the distro's own dependencies). The folder picker (`rfd`, `xdg-portal` feature, pure-Rust zbus) needs no GTK; it talks to `xdg-desktop-portal` at run time (optional). `libwayland-cursor` is not used (client-side decorations are drawn by sctk-adwaita).

A Vulkan driver (Mesa `vulkan-*` or NVIDIA) is also required (wgpu; `libEGL` is the GL fallback and the video path); it depends on the GPU, so the installer does not pick one. libmpv pulls in about 200 more libraries (ffmpeg, libass, ...) that the distribution's mpv package resolves. A Secret Service provider (gnome-keyring, KWallet, KeePassXC) stores the login. The UI font is "Noto Sans" by name (not bundled; any sans is the fallback).

Because libmpv is not linked, a missing `libmpv.so.2` does not stop the app from starting. `nocturne_player::libmpv_available()` reports it, and the app can fall back to the external `mpv` child-process player (needs the `mpv` binary, see `mpv_binary_available()`) or show `install_hint()`, a distro-specific command from `/etc/os-release`. libmpv is not needed at build time, so `mpv` is not a makedepend.

| Distribution | Packages (all needed at run time) | Status |
|---|---|---|
| Arch / CachyOS / Manjaro | `systemd-libs mpv libglvnd vulkan-icd-loader wayland libxkbcommon dbus gcc-libs glibc` + `vulkan-driver`; optional `xdg-desktop-portal noto-fonts gnome-keyring` (PKGBUILD) | VERIFIED names (`pacman -Qo` on every soname); package built and launched in a clean container |
| Debian / Ubuntu | `libudev1 libmpv2 libegl1 libvulkan1 libwayland-client0 libwayland-egl1 libxkbcommon0 libdbus-1-3` + `mesa-vulkan-drivers \| vulkan-icd`; Recommends `mpv`; optional `xdg-desktop-portal fonts-noto-core` | VERIFIED: the .deb installs with `apt install ./nocturne_*.deb` in clean debian:stable (13), ubuntu:24.04 and ubuntu:latest (26.04); see "Linux packages" |
| Fedora | `systemd-libs mpv-libs libglvnd-egl vulkan-loader libwayland-client libwayland-egl libxkbcommon dbus-libs`; Recommends `mesa-vulkan-drivers mpv`; optional `xdg-desktop-portal google-noto-sans-fonts` | VERIFIED: the .rpm installs with `dnf install ./nocturne-*.rpm` in clean fedora:latest (45) with RPM Fusion free enabled (mpv-libs lives there) |
| openSUSE | `libudev1 libmpv2 mpv libglvnd libvulkan1 libwayland-client0 libwayland-egl1 libxkbcommon0 libdbus-1-3` + `libvulkan_intel`/`libvulkan_radeon`; optional `xdg-desktop-portal google-noto-sans-fonts` | names exist in Tumbleweed (zypper info); `libEGL.so.1` is provided by `libglvnd` (the old `libEGL1` name does not exist) |

How each artifact handles them:

- **Arch package (PKGBUILD)**: `package_nocturne`'s `depends` lists all of the above, including `mpv` for the dlopen'd libmpv, plus `nocturne-server`; `package_nocturne-server` depends on `dbus gcc-libs glibc` only.
- **Tarball `install.sh`**: on `install` it checks each soname with `ldconfig -p` and the `mpv` binary, installs the missing packages with the distro's package manager (via `sudo` unless root; the exact command is printed first), then runs `ldd` on the installed binary and warns about anything "not found". The soname-to-package table is the `pkg_for` function at the top of the script, the single place to edit. `--no-deps` skips this; `NOCTURNE_YES=1` makes the package manager non-interactive; an unrecognised distribution fails with the list of what is missing; `DESTDIR` (staging) skips dependency handling.
- **.deb / .rpm**: `Depends`/`Requires` list the dlopen()ed libraries by hand (the package tools only see the linked ones); libmpv comes from the distribution (`libmpv2` / `mpv-libs`). See "Linux packages".
- **AppImage**: experimental since 0.5.0, built by `release.yml` (best effort; a failed build only drops it from the release).

The tarball binary is built on a rolling distribution and is not an "any Linux" artifact.

## Build

```sh
# Release tarball -> dist/nocturne-<version>-x86_64-linux.tar.gz (+ .sha256)
scripts/package.sh tarball

# Install from the extracted tarball (PREFIX default /usr/local, DESTDIR optional)
sudo ./install.sh            # installs missing runtime libraries first (--no-deps to skip); or: DESTDIR=/tmp/root PREFIX=/usr ./install.sh
sudo ./install.sh uninstall

# .deb (debian:stable container), .rpm (fedora:latest container), AppImage (debian:bookworm container, evaluation only):
scripts/package.sh deb        # -> dist/nocturne_<ver>_amd64.deb and dist/nocturne-server_<ver>_amd64.deb
scripts/package.sh rpm        # -> dist/nocturne-<ver>-1.fc<N>.x86_64.rpm and dist/nocturne-server-<ver>-1.fc<N>.x86_64.rpm
scripts/package.sh appimage   # -> dist/NOCTURNE-<ver>-x86_64.AppImage (experimental release artifact since 0.5.0)

# Arch packages nocturne and nocturne-server (split PKGBUILD; set the real sha256 first; builds from the GitHub source archive of the v<version> tag)
cd packaging && makepkg -si
```

`packaging/PKGBUILD` sets `options=(!lto)`: makepkg's default C `-flto` breaks linking of aws-lc-sys's C objects. Release profile: fat LTO, one codegen unit, stripped, `panic = "unwind"` (a panic in a worker thread must not abort the UI). Clean build on 16 cores: about 4.5 minutes, about 24 MB binary (thin LTO: 2.3 minutes, 31 MB).

## Releasing

1. Bump the version in `Cargo.toml`, finish the `CHANGELOG.md` section for it (`## [x.y.z] - date`), commit, tag `vX.Y.Z` and push the tag.
2. `.github/workflows/release.yml` runs on the tag push (it is the only automatic workflow; `ci.yml` and `platforms.yml` stay manual). `linux` builds the binary once in `debian:stable` (release profile) and packages the tarball, .deb and .rpm from it; `appimage` is best effort (`continue-on-error`, the size goes into the job summary, and the release notes say when it is missing); `platforms` calls `platforms.yml` for the Windows installer and zip and the macOS .dmg; `publish` collects everything, writes a combined `SHA256SUMS`, takes the release notes from the matching CHANGELOG section (`scripts/changelog-section.sh x.y.z`) and creates a **draft** release. A draft left by an earlier run of the same tag is replaced; nothing is ever published by CI.
3. The maintainer downloads and checks the draft's artifacts, then runs `scripts/publish-repo.sh` locally (builds and signs the pacman, apt and dnf repositories; signing keys never go to CI) and deploys the website. Only the package repositories live on the website; Windows, macOS, AppImage and tarball are hosted on the GitHub release.
4. Sign the update artifacts and write the manifest (maintainer only, the private update key never goes to CI): download the draft's `nocturne-<ver>-x86_64-linux.tar.gz`, `nocturne-<ver>-x86_64-windows.zip` and a tar.gz of the macOS bundle named `nocturne-<ver>-aarch64-macos.tar.gz` into one directory, run `scripts/sign-update.sh <files>` (writes `<file>.sig`, key from `keys/nocturne-update-key.pem` or `UPDATE_KEY`), then `scripts/make-update-manifest.sh <ver> https://github.com/ifsvivek/nocturne/releases/tag/v<ver> <files>` (writes `stable.json` with url, size, sha256 and signature per platform). Put `stable.json` at `website/static/update/stable.json` and deploy the website after the release is published, so the manifest never points at a draft. The signed files are the same ones attached to the release.
5. Publish the draft in the GitHub UI.

To rebuild a tag (a failed job, a flaky runner): Actions > Release > Run workflow with the `tag` input, started from `main`. Caches are scoped to the ref that saved them, and a tag can only read caches saved from the default branch, so a dispatch from `main` is what warms the Linux/Windows/macOS cargo caches for the next tag; a tag-triggered run saves a cache nothing else can read. Expect a cold build on a first tag: about 6 minutes of Linux compile with fat LTO, the Windows and macOS jobs 10 to 25 minutes each including smoke tests and `cargo test`, the AppImage about 10, so roughly 55 to 75 runner minutes per release (the repository is public, so standard runners are free; macOS minutes would otherwise bill 10x).

## Pacman repository

Served from the website at `https://nocturne.ifsvivek.in/repo/arch/x86_64/` (`nocturne.db`, `nocturne.files`, the two newest `nocturne-*.pkg.tar.zst` and `nocturne-server-*.pkg.tar.zst`, each with a `.sig`); `repo/ARCH-GPG-KEY` is the public key, `repo/index.txt` the instructions. The directory `website/static/repo/` is generated and git-ignored; it ships when the website is deployed. Package, database and files database are all signed, so users set `SigLevel = Required TrustedOnly` (setup commands in the README). Static hosting cannot serve symlinks, so `nocturne.db`/`nocturne.files` are real copies.

Signing key: "NOCTURNE Package Signing", fingerprint `5204B42AF768DE210D4979E397FA02EFCF1A4E3B`, ed25519, no passphrase. The public key is committed at `packaging/repo/ARCH-GPG-KEY`. The secret key exists only in the maintainer's GPG keyring: back it up offline (`gpg --export-secret-keys` to encrypted removable storage, never to the repository or the website), and keep the revocation certificate from `~/.gnupg/openpgp-revocs.d/` offline too. Rotating the key means a new fingerprint, a new `ARCH-GPG-KEY`, and users re-running the two `pacman-key` commands.

Release procedure:

1. Tag `vX.Y.Z`, set `pkgver` and the real `sha256sums` in `packaging/PKGBUILD` (sha256 of the GitHub tag archive).
2. `scripts/publish-repo.sh` builds the package in a clean `archlinux:base-devel` container (deps installed as root, `makepkg --nocheck` as a normal user, so it targets current Arch rather than the host), then on the host signs it, runs `repo-add --sign --remove`, prunes to the newest two versions and verifies every signature.
3. Deploy the website. The server never holds the key.

## apt and dnf repositories

`scripts/publish-repo-deb-rpm.sh` (called at the end of `scripts/publish-repo.sh`; `SKIP_DEB_RPM=1` skips it, `OUT=dir SKIP_BUILD=1` writes elsewhere from the packages already in `dist/`, which is how it is tested) builds `scripts/package.sh deb` and `rpm` (release profile) and generates, under the same git-ignored `website/static/repo/`:

- `NOCTURNE-GPG-KEY` (armored, for dnf `gpgkey=`) and `NOCTURNE-GPG-KEY.gpg` (binary, for apt `signed-by=`): the public key; `ARCH-GPG-KEY` stays for pacman.
- `deb/`: `pool/main/n/nocturne/*.deb` (newest two) and `dists/stable/main/binary-amd64/{Packages,Packages.gz}` from `apt-ftparchive` in a debian container, `dists/stable/Release` plus `InRelease` (clearsigned) and `Release.gpg`. A `dists/` layout, not a flat one, so users write `deb [signed-by=...] URL stable main`; apt warns about nothing. Debian and Ubuntu read the same suite.
- `rpm/`: the two newest `nocturne-*.rpm`, each signed with `rpmsign`, `repodata/` from `createrepo_c` (gzip metadata), a detached `repodata/repomd.xml.asc`, and `nocturne.repo` (`gpgcheck=1`, `repo_gpgcheck=1`, `gpgkey=` the public key URL).

Signing never exposes the secret key: the apt and repomd signatures run on the host gpg, and the rpm signing container reaches the host gpg-agent through its restricted extra socket (only the public key is imported in the container). Tools live in two local images, `nocturne-build:debian-repo` and `nocturne-build:fedora-repo` (made on first use). The script verifies every signature, that `Packages` lists the .deb, `rpm -K` on the .rpm, and fails if any file exceeds the Worker's 25 MiB per-file limit. `website/static/_headers` makes metadata, keys and `nocturne.repo` `no-cache` and the versioned files immutable. Tested locally (2026-11-19, repo served by `python3 -m http.server` on loopback, signature checks on): `apt update`/`install`/`upgrade` on debian:stable and ubuntu:24.04, `dnf makecache`/`install`/`upgrade` on Fedora 45; the headless binary prints its no-graphical-session message and exits 1.

## Linux packages (.deb, .rpm)

Compiling happens **once**: `scripts/build-linux-bin.sh` builds the binary inside a `debian:stable` container (glibc 2.41, the oldest we ship against) into `dist/bin/nocturne-<profile>`, and `scripts/package.sh tarball`, `package-deb.sh` and `package-rpm.sh` all package that same binary (`LOCAL=1 scripts/package.sh tarball` builds on the host instead). The newer-glibc Fedora container only runs `rpmbuild` on the prebuilt binary (`%{binpath}` in `packaging/nocturne.spec`). The AppImage stays a separate build on `debian:bookworm` (older glibc, `libmpv.so.2`). The working tree is mounted read-only. `PROFILE=fast-release` (thin LTO, 16 codegen units) is for QA and package tests; the default `release` (fat LTO, one codegen unit) is for published artifacts. Build dependencies live in a local image `nocturne-build:debian-stable` (made on first use); rustup, the cargo registry and the target dir live in one persistent named volume per base image (`nocturne-cache-debian-stable`, `nocturne-cache-debian-bookworm`), so a second run is incremental. `JOBS=6` limits cargo and the container to 6 CPUs (prefix `nice -n 19 ionice -c3` too when the machine is in use). After each build the volume is trimmed to `CACHE_CAP_GB` (default 15). Build dependencies: a C toolchain, `pkg-config`, `libdbus-1-dev`, `libudev-dev` (the gamepad library `gilrs` links libudev) and `libegl-dev` (the player links `libEGL` at build time, `#[link(name = "EGL")]`, so it is a linked dependency, not only a dlopen one; libmpv is not needed to build).

## Build profiles, shared cache and disk budget

- `dev`: line tables only for our crates, no debuginfo for dependencies (a clean debug build is about 2.4x faster and the target half the size; see `docs/dev/PERF.md`).
- `release`: fat LTO, one codegen unit, stripped. Published artifacts only.
- `fast-release`: inherits `release` with thin LTO and 16 codegen units. QA and package-test builds (`PROFILE=fast-release`, `cargo build --profile fast-release`). Clean host builds of `nocturne-app` without sccache (2026-11-18, 16 cores, Wayland-only iced; the `release` run started while another build was finishing, load 6.5 falling to 1.7): `release` 6 min 0 s, 33.0 MB binary; `fast-release` 2 min 52 s, 46.6 MB binary. Package run (`PROFILE=fast-release`, `JOBS=8`, shared sccache): tarball including the container build 1 min 33 s, deb 24 s, rpm 20 s.
- `scripts/build-env.sh` (sourced by the package scripts; agents source it before a manual cargo build) turns on `sccache` when it is installed (`cargo install --locked sccache`; optional, nothing changes without it) with a cache shared by every worktree at `~/.cache/nocturne/sccache` (30 GB cap, `SCCACHE_CACHE_SIZE`). Every worktree is listed in `SCCACHE_BASEDIRS` (otherwise the working directory is part of the key and Rust hits drop to 0 %). Measured: a second worktree compiled 92 % from cache (67 s to 41 s, then 32 s with a fully warm cache); only workspace crates, build scripts and links run again. It is opt-in per shell because a `rustc-wrapper` in `.cargo/config.toml` would make cargo fail where sccache is missing.
- `scripts/cache-budget.sh` prints every target dir, the sccache dir, this project's `nocturne-*` docker volumes and images, and the checkouts against the limits (build cache 70 GB, whole project 100 GB). `--enforce` trims in order: stale worktree targets, unused profiles and incremental dirs, old sccache entries, `nocturne-*` volumes (`--prune-images` also removes our images and the base images our scripts pull). It never touches other docker objects, `website/static/repo` or `keys/`. The package scripts call it first and enforce when over.

| | `scripts/package-deb.sh` | `scripts/package-rpm.sh` (`packaging/nocturne.spec`) |
|---|---|---|
| Packaging image | `debian:stable` (13 "trixie", glibc 2.41) | `fedora:latest` (45), runs rpmbuild only |
| Artifact | `dist/nocturne_<ver>_amd64.deb`, 9.4 MB, installed 31.7 MB | `dist/nocturne-<ver>-1.fc45.x86_64.rpm`, 10.0 MB |
| glibc floor | `libc6 (>= 2.39)` from `dpkg-shlibdeps`: Debian 13, Ubuntu 24.04 and newer. Debian 12 / Ubuntu 22.04 are not supported by this build | the Fedora release it was built on or newer (rpm adds the `libc.so.6(GLIBC_x)` requires itself) |
| Linked libs (automatic) | `libc6 libdbus-1-3 libgcc-s1 libudev1 libegl1` via `dpkg-shlibdeps` | rpm's soname requires |
| dlopen()ed libs (by hand) | `libmpv2 libvulkan1 libwayland-client0 libwayland-egl1 libxkbcommon0`, `mesa-vulkan-drivers \| vulkan-icd` | `mpv-libs vulkan-loader libwayland-client libwayland-egl libxkbcommon libglvnd-egl dbus-libs` |
| Recommends | `mpv` (external fallback), `gnome-keyring \| kwalletmanager \| keepassxc`, `xdg-desktop-portal`, `fonts-noto-core` | `mesa-vulkan-drivers mpv xdg-desktop-portal google-noto-sans-fonts gnome-keyring` |
| libmpv | distribution `libmpv2` (Debian 13: 0.40, Ubuntu 24.04: 0.37, Ubuntu 26.04: newer) | `mpv-libs` from RPM Fusion free (0.41 on Fedora 45); Fedora's own repositories have no mpv |

Contents of both: `/usr/bin/nocturne`, the desktop file, icons (48, 128, 256, 512 PNG and the SVG), AppStream metainfo, `LICENSE` and `THIRD_PARTY_NOTICES.md` (deb: `/usr/share/doc/nocturne/`, `copyright` is the GPL text; rpm: `/usr/share/licenses/nocturne/`). No maintainer scripts. The rpm builds no debuginfo package (the binary is already stripped by the release profile).

The GPU driver is a distribution choice, so it is soft: the .deb accepts any `vulkan-icd` provider, the .rpm only Recommends `mesa-vulkan-drivers` (Fedora has no virtual name), so NVIDIA users are not forced to pull Mesa.

Tested (2026-11-17, clean images, packages installed with `apt install ./x.deb` / `dnf install ./x.rpm`, nothing else added): the dependencies resolve; `ldd /usr/bin/nocturne` reports no missing library; every dlopen()ed soname is in `ldconfig -p`; started without a display, the app reaches the windowing stage and stops with winit's "neither WAYLAND_DISPLAY nor WAYLAND_SOCKET nor DISPLAY is set" panic, not a loader error (a panic instead of a friendly message is the known polish item).

| Image | Package | Result |
|---|---|---|
| debian:stable (13, glibc 2.41) | deb | installs, ldd clean, reaches the no-display stage |
| ubuntu:latest (26.04, glibc 2.43) | deb | same |
| ubuntu:24.04 (glibc 2.39) | deb | same; its libmpv2 is 0.37, so video uses the external `mpv` (see the 0.40 note above) |
| fedora:latest (45, glibc 2.44) + RPM Fusion free | rpm | installs, ldd clean, reaches the no-display stage |

Not tested: a window or playback inside these containers (the Arch gate `scripts/test-playback.sh` does that for the Arch package), other Fedora releases, RHEL/Alma (no RPM Fusion mpv), openSUSE.

## Windows installer (0.4, built; wine-tested only)

`scripts/package-windows.sh` (Docker only) cross-compiles `x86_64-pc-windows-gnu`, downloads the pinned mpv, and runs `makensis` (`packaging/windows/nocturne.nsi`). Output: `dist/nocturne-<ver>-x86_64-setup.exe` (about 40 MiB) and `nocturne-<ver>-x86_64-windows.zip` (portable, about 56 MiB; unzip anywhere and run `nocturne.exe`). `nocturne.exe` alone is 26 MiB.

- **Installer**: per-user (no administrator prompt) into `%LOCALAPPDATA%\Programs\NOCTURNE`, Start menu shortcut, uninstaller (Apps and Features entry under HKCU), licence page (GPL-3.0 text followed by the bundled-library notice), app icon (`nocturne.ico` made from `packaging/icons/nocturne-256.png` with ImageMagick). The uninstaller leaves settings, the library index and the stored login (Credential Manager) alone. Silent: `setup.exe /S`, `/D=<dir>` to choose the directory; `uninstall.exe /S`.
- **Bundles `nocturne.exe`, `mpv.exe`, notices, no `libmpv-2.dll`.** The in-window video path is Linux (Wayland) only, so on Windows playback always runs the external `mpv.exe` (`crates/player/src/deps.rs` looks next to the exe first). The libmpv DLL would be 120 MB of dead weight; when Windows in-window video exists, take `libmpv-2.dll` from the `mpv-dev-*` archive of the same pinned release (its hash is already in the pin file).
- **mpv provenance**: `packaging/windows/mpv.pin` pins shinchiro/mpv-winbuild-cmake release `20261111` (`mpv-x86_64-20261111-git-bcde6b93cc.7z`, mpv v0.42.0-38-gbcde6b93c, FFmpeg N-128766-gcd4e96eb3), the Windows build mpv.io's installation page points to. The script refuses to continue unless the archive's SHA256 is `f259b5fd4b5c395617c948a4fadcdf55bba1c5282fb7c13e88626b3f71072baf` (equal to the digest GitHub shows for the asset). The generic x86-64 build is used, not the `-v3` one. Upstream may prune old releases: keep a copy of the archive with the release artifacts, because the source offer below names that exact build.
- **Licence**: the build contains libx264 (so FFmpeg is `--enable-gpl`) and is distributed under the GNU GPL; NOCTURNE is GPL-3.0-or-later and starts `mpv.exe` as a separate process, so there is no licence conflict. Distributing the binary obliges us to offer the corresponding source: `THIRD_PARTY_NOTICES.md` (section "Bundled native libraries", generated by `scripts/gen-notices.py` from the pin file) and the installer's licence page name the mpv and FFmpeg commits and the build recipe repository (which pins every other library). Before a release, also host or link the matching source tarballs if the maintainer wants a durable offer.
- **Unsigned.** SmartScreen shows "unknown publisher" until a code-signing certificate is bought; signing is not scripted.
- **Tested** (`docs/QA_REPORT.md`, section "0.4 Windows installer"): built; installed, launched and uninstalled under **wine in a container, which is not Windows**. Never run on real Windows: SmartScreen, the shortcut, the Credential Manager login, the GPU (wgpu DX12/Vulkan), mpv.exe playback and the real uninstall are untested.
- The version in the file name is the workspace version (`Cargo.toml`, still 0.3.0 at the time of writing).

## macOS .dmg (0.4, written, not built)

`scripts/package-macos.sh` + `packaging/macos/{Info.plist,entitlements.plist}`. It exits at once on anything but macOS and has **never run**: there was no Mac, and the macOS app cannot even be cross-checked on Linux (`aws-lc-sys`, see PLATFORMS.md). Expect to fix small things on the first run. It builds one `.dmg` per architecture:

- `NOCTURNE.app` with `Contents/MacOS/nocturne` and the Homebrew `mpv`, `Contents/Frameworks/libmpv.2.dylib` plus every dylib they need (copied and re-pointed to `@executable_path/../Frameworks` by `dylibbundler`; the script fails if any `/opt/homebrew` or `/usr/local` path remains), an `.icns` made with `sips` + `iconutil`, bundle id `io.github.ifsvivek.nocturne`. The player's search order already looks in `Contents/Frameworks` and next to the exe.
- **Licence**: Homebrew's mpv is GPL-2.0-or-later as built, with many differently licensed dylibs. The same source-offer duty as Windows applies; the script writes `BUNDLED_LIBRARIES.txt` into the bundle, but the exact versions and a notices section for macOS still have to be added to `gen-notices.py` from a real build.
- **Optional, needs the maintainer's Apple Developer ID** (not scripted away): `SIGN_ID="Developer ID Application: ..."` signs dylibs, mpv, the bundle (hardened runtime) and the dmg; `NOTARY_PROFILE=<notarytool profile>` notarises and staples. Without them the bundle is ad-hoc signed and Gatekeeper requires right-click > Open.
- Homebrew dylibs target the Homebrew machine's macOS version; `LSMinimumSystemVersion` is 12.0 as a guess, to be set from `otool -l` (`minos`) of the bundled dylibs.

## CI build of the Windows and macOS packages

`.github/workflows/platforms.yml` can be run manually for a preview build (`workflow_dispatch`) and is called by `release.yml` on a version tag (`workflow_call`, see "Releasing"); `ci.yml` is the separate manual Linux check. No secrets, no publishing: artifacts (`windows`: setup.exe, portable zip, `.sha256` files; `macos`: .dmg and `.sha256`) are kept 7 days and the maintainer attaches them to a release by hand.

- **windows** (`windows-latest`): native `x86_64-pc-windows-msvc` release build (the Docker script cross-compiles `-gnu`; CI uses MSVC because the runner has it), pinned mpv fetched and SHA256-verified from `mpv.pin`, `makensis` installer and portable zip with the same layout as `scripts/package-windows.sh` (icon via Pillow instead of ImageMagick), then a smoke test: silent install, `mpv.exe --version`, launch `nocturne.exe` (a GPU/window exit is fine, a loader error code is not), silent uninstall with file and registry checks. Unsigned.
- **macos** (`macos-latest`, arm64 only): Homebrew `mpv` + `dylibbundler`, `scripts/package-macos.sh` (ad-hoc signed, plain `hdiutil` dmg because `create-dmg` needs Finder), then `otool -L` over the bundle (no `/opt/homebrew` or `/usr/local`), bundled `mpv --version`, libmpv `dlopen`, brief launch (dyld errors fail, GPU errors do not).
- `cargo test --workspace --locked` runs last in each job so a test failure cannot hide the packaging result.

## AppImage: evaluated, not shipped

`scripts/package-appimage.sh` builds it (debian:bookworm container, hand-assembled AppDir plus `appimagetool`, which is downloaded unverified at build time) so the experiment is reproducible. It bundles the app and the `libmpv.so.2` closure (201 libraries: ffmpeg, libass, libplacebo, ...) and leaves glibc, libstdc++, the libGL/libEGL/libvulkan loaders, every GPU driver, libdrm/libgbm, libwayland-*, libX11, libxcb, libva/libvdpau and libxkbcommon to the host. `PROFILE=debug` makes a debug-binary variant (the player preview exists only in debug builds; testing only).

Measured (2026-11-17): **107 MB** release AppImage (squashfs), 263 MB unpacked, against 9.4 MB for the .deb, which uses the distribution's libmpv. It starts on the Arch host.

Findings:

1. **No base is both glibc-old and libmpv-new.** The app needs libmpv >= 0.40 for in-window video (see above). Bookworm (glibc 2.36) ships 0.35: the bookworm AppImage on the Arch host logs `embedded unavailable (mpv: init: error setting option), using the external player` and uses the host `mpv` instead of its bundled libmpv. A base with mpv 0.40 is trixie (glibc 2.41); its AppImage would run only on glibc >= 2.41 hosts, the ones that already have native packages. The portability argument disappears.
2. **Decoder hardware acceleration through the bundled libmpv works**: on the host (NVIDIA RTX 3060 + AMD Vega) the bundled mpv 0.35.1 reports `hwdec-current = vaapi-copy` and `nvdec-copy` for a 1080p H.264 clip with `vo=null`, like the host libmpv 0.41 (host libva and NVDEC are found). In-window rendering (render API + EGL, the app's real path) was tested with a trixie-based debug AppImage (bundled libmpv 0.40, `IMG=debian:stable PROFILE=debug`, player preview on a 1080p clip, `scripts/run-isolated.sh`): it logs `hwdec-current nvdec` on the NVIDIA GPU. The AMD iGPU path was not run.
3. **The "from the host" libraries are a real requirement.** In a clean ubuntu:24.04 image the bundled libmpv has about 20 unresolved libraries (`libva*`, `libvdpau`, `libXv`, `libXrandr`, `libXss`, `libXinerama`, `libXpresent`, `libwayland-cursor`, `libxcb-shape`, `libGL`, `libdrm`, `libgbm`); the app itself needs `libEGL` before it starts at all. A desktop install has them, a minimal one does not, and libmpv then fails to load. The script bundles the X11 extension libraries after this finding and keeps libva/libvdpau on the host on purpose (a bundled old libva can reject a newer host VA-API driver).
4. **`LD_LIBRARY_PATH` leaks.** `AppRun` has to put the bundled libraries on `LD_LIBRARY_PATH` because the app opens `libmpv.so.2` by soname; the external `mpv` fallback and any child process inherit it and may load the bundled ffmpeg instead of the host's. A code change (an explicit libmpv path, e.g. `NOCTURNE_LIBMPV`) would avoid it.
5. The bundled `libfontconfig` (Debian 12) warns about the host's newer `fonts.conf` (`invalid constant used : math`): harmless, typical of mixing bundled and host data.

**Recommendation: do not ship an AppImage in 0.4.** Cost: about 100 MB per release plus a downloaded build tool; benefit: nothing the .deb, .rpm, Arch package and tarball do not give, because the app needs a libmpv newer than any glibc-old distribution carries and the GPU stack must come from the host anyway. Revisit if the libmpv requirement is relaxed and the maintainer wants a one-file download for distributions without a native package; a Flatpak (the runtime supplies mpv-compatible ffmpeg and the GL/Vulkan stack) is the better "any distribution" format and is the one to evaluate next.

## Checks

`scripts/test-playback.sh` is the clean-container release gate (package build, install, run on the host Wayland session with software rendering, headless libmpv clip); what it does and does not prove is in its header and in
[QA_REPORT.md](QA_REPORT.md). `scripts/ci-checks.sh` runs fmt, clippy `-D warnings`, tests, `cargo deny` (`deny.toml`, if installed) and a secret
scan of tracked files and history. `scripts/gen-notices.py > THIRD_PARTY_NOTICES.md` regenerates the notices after a dependency change. Replace the `SKIP` checksum in the PKGBUILD before a release.
