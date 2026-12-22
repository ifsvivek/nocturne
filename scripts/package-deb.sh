#!/usr/bin/env bash
# Build the .deb of one component from the binaries scripts/build-linux-bin.sh makes in a debian:stable container (that glibc,
# so it also runs on Ubuntu LTS releases that are not older than it). No sudo (docker), no hosted CI.
#   usage: [PROFILE=release|fast-release] [IMG=debian:stable] scripts/package-deb.sh app|server
#   app    -> dist/nocturne_<app ver>_amd64.deb (the desktop app; depends on nocturne-server of any version, the API generation check handles skew)
#   server -> dist/nocturne-server_<server ver>_amd64.deb (the headless server)
# Packaging runs in the local nocturne-build image (build-essential brings dpkg-dev; no apt at run time), so it takes seconds once the binary exists.
set -euo pipefail
cd "$(dirname "$0")/.."
comp="${1:-}"
case "$comp" in app|server) ;; *) echo "usage: $0 app|server" >&2; exit 2 ;; esac
IMG="${IMG:-debian:stable}"; PROFILE="${PROFILE:-release}"; export IMG PROFILE
ver=$(scripts/version.sh "$comp")
COMPONENT="$comp" scripts/build-linux-bin.sh
mkdir -p dist

docker run --rm -v "$PWD":/src:ro -v "$PWD/dist":/out -e COMP="$comp" -e PROFILE="$PROFILE" -e VER="$ver" -e HOST_UID="$(id -u)" "nocturne-build:$(echo "$IMG" | tr ':/' '--')" bash -euc '
cd /src
# Linked libraries (libc6, libdbus-1-3, libgcc-s1, ...) get versioned deps from dpkg-shlibdeps; everything dlopen()ed at run
# time is listed by hand (see docs/PACKAGING.md).
shlibs() {
  w=$(mktemp -d); mkdir -p $w/debian; touch $w/debian/control; cp "$1" $w/$2
  d=$(cd $w && dpkg-shlibdeps -O -e$2 2>/dev/null | sed "s/^shlibs:Depends=//")
  [ -n "$d" ] || { echo "dpkg-shlibdeps found no dependencies for $2 (a linked library is not installed in this container?)" >&2; exit 1; }
  echo "$d"
}
r=$(mktemp -d)/root
if [ "$COMP" = app ]; then
  bin=dist/bin/nocturne-$PROFILE
  shl=$(shlibs $bin nocturne)
  install -Dm755 $bin $r/usr/bin/nocturne
  install -Dm755 dist/bin/nocturne-gateway-$PROFILE $r/usr/bin/nocturne-gateway
  install -Dm644 packaging/io.github.ifsvivek.nocturne.desktop -t $r/usr/share/applications
  for s in 48 128 256 512; do install -Dm644 packaging/icons/nocturne-$s.png $r/usr/share/icons/hicolor/${s}x${s}/apps/nocturne.png; done
  install -Dm644 packaging/nocturne.svg -t $r/usr/share/icons/hicolor/scalable/apps
  install -Dm644 packaging/*.metainfo.xml -t $r/usr/share/metainfo
  install -Dm644 THIRD_PARTY_NOTICES.md -t $r/usr/share/doc/nocturne
  install -Dm644 LICENSE $r/usr/share/doc/nocturne/copyright
  mkdir -p $r/DEBIAN
  cat > $r/DEBIAN/control <<CTL
Package: nocturne
Version: $VER
Architecture: amd64
Maintainer: ifsvivek <noreply@users.noreply.github.com>
Installed-Size: $(du -ks $r/usr | cut -f1)
Section: video
Priority: optional
Homepage: https://nocturne.ifsvivek.in
Depends: $shl, nocturne-server, libmpv2, libvulkan1, mesa-vulkan-drivers | vulkan-icd, libwayland-client0, libwayland-egl1, libxkbcommon0
Recommends: mpv, gnome-keyring | kwalletmanager | keepassxc, xdg-desktop-portal, fonts-noto-core
Description: Native media center for local folders, Jellyfin and NOCTURNE servers
 One cinematic, searchable library over local media, any number of
 Jellyfin and NOCTURNE servers, playing video inside the app window through libmpv.
 Not affiliated with the Jellyfin project.
CTL
  out=/out/nocturne_${VER}_amd64.deb
else
  # The server: only its linked libraries (nothing is dlopen()ed), no GUI stack.
  bin=dist/bin/nocturne-server-$PROFILE
  shl=$(shlibs $bin nocturne-server)
  install -Dm755 $bin $r/usr/bin/nocturne-server
  install -Dm644 THIRD_PARTY_NOTICES.md -t $r/usr/share/doc/nocturne-server
  install -Dm644 LICENSE $r/usr/share/doc/nocturne-server/copyright
  mkdir -p $r/DEBIAN
  cat > $r/DEBIAN/control <<CTL
Package: nocturne-server
Version: $VER
Architecture: amd64
Maintainer: ifsvivek <noreply@users.noreply.github.com>
Installed-Size: $(du -ks $r/usr | cut -f1)
Section: video
Priority: optional
Homepage: https://nocturne.ifsvivek.in
Depends: $shl
Recommends: gnome-keyring | kwalletmanager | keepassxc
Suggests: cloudflared, gvfs-backends, nfs-common, ffmpeg, jellyfin-web
Description: NOCTURNE headless media server
 Library manager, downloads, requests, gateway and storage modules behind
 one REST and WebSocket API, with a web dashboard. Used by the NOCTURNE
 desktop app; runs alone on a headless machine.
CTL
  out=/out/nocturne-server_${VER}_amd64.deb
fi
dpkg-deb --root-owner-group -Zxz -b $r $out
chown $HOST_UID $out
'
if [ "$comp" = app ]; then ls -l "dist/nocturne_${ver}_amd64.deb"; else ls -l "dist/nocturne-server_${ver}_amd64.deb"; fi
