#!/usr/bin/env bash
# Build release artifacts of one component into dist/.   usage: scripts/package.sh tarball|deb|rpm|appimage app|server
# The app and the server are released apart (docs/PACKAGING.md "Versions"): app = nocturne (+ nocturne-gateway), server = nocturne-server. appimage is app only.
# deb, rpm and appimage build inside a distro container (docker, no sudo) via scripts/package-<format>.sh.
# tarball, deb and rpm share the binaries built in a debian:stable container (scripts/build-linux-bin.sh); LOCAL=1 builds the tarball on the host instead.
# PROFILE=fast-release (thin LTO, quick) for QA and package tests; the default `release` is for published artifacts.
set -euo pipefail
cd "$(dirname "$0")/.."

fmt="${1:-}"; comp="${2:-}"
case "$comp" in app|server) ;; *) echo "usage: $0 tarball|deb|rpm|appimage app|server" >&2; exit 2 ;; esac
case "$fmt" in
  tarball) ;;
  deb|rpm) exec "scripts/package-$fmt.sh" "$comp" ;;
  appimage) [ "$comp" = app ] || { echo "the AppImage is the desktop app only" >&2; exit 2; }; exec scripts/package-appimage.sh ;;
  *) echo "usage: $0 tarball|deb|rpm|appimage app|server" >&2; exit 2 ;;
esac
# The one place that names the app package (crates/app, binary `nocturne`; installed name is always `nocturne`).
PKG="${PKG:-nocturne-app}"; BIN="${BIN:-nocturne}"; PROFILE="${PROFILE:-release}"; export PROFILE
ver=$(scripts/version.sh "$comp")
if [ "$comp" = app ]; then
  name="nocturne-$ver-$(uname -m)-linux"; bins="nocturne nocturne-gateway"; cargo_pkgs=(-p "$PKG" -p nocturne-gateway)
else
  name="nocturne-server-$ver-$(uname -m)-linux"; bins="nocturne-server"; cargo_pkgs=(-p nocturne-server)
fi
if [ -n "${LOCAL:-}" ]; then
  # shellcheck source=scripts/build-env.sh
  source scripts/build-env.sh
  dir="${CARGO_TARGET_DIR:-target}/$PROFILE"; suffix=
  # Keep build-machine paths (home directory, checkout) out of the shipped binary.
  export RUSTFLAGS="${RUSTFLAGS:-} --remap-path-prefix=$HOME=/home/build --remap-path-prefix=$PWD=/src"
  scripts/cache-budget.sh --quiet || true
  cargo build --profile "$PROFILE" --locked "${cargo_pkgs[@]}"
else
  PKG="$PKG" COMPONENT="$comp" scripts/build-linux-bin.sh
  dir=dist/bin; suffix="-$PROFILE"
fi
rm -rf "dist/$name" && mkdir -p "dist/$name"
for b in $bins; do
  src="$dir/$b$suffix"; [ "$b" != nocturne ] || [ -z "${LOCAL:-}" ] || src="$dir/$BIN"
  install -m755 "$src" "dist/$name/$b"
done
install -m644 LICENSE THIRD_PARTY_NOTICES.md "dist/$name/"
if [ "$comp" = app ]; then
  mkdir -p "dist/$name/icons"
  install -m644 packaging/io.github.ifsvivek.nocturne.desktop packaging/nocturne.svg packaging/*.metainfo.xml "dist/$name/"
  install -m644 packaging/icons/*.png "dist/$name/icons/"
  install -m755 packaging/install.sh "dist/$name/"
else
  install -m755 packaging/install-server.sh "dist/$name/install.sh"
fi
# Fixed owner/mtime-independent-ish ordering so rebuilds of the same binary hash the same.
tar -C dist --sort=name --owner=0 --group=0 --numeric-owner -czf "dist/$name.tar.gz" "$name"
(cd dist && sha256sum "$name.tar.gz" > "$name.tar.gz.sha256")
echo "dist/$name.tar.gz"; cat "dist/$name.tar.gz.sha256"
