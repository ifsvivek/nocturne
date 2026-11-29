#!/usr/bin/env bash
# Build the .rpm of one component INSIDE a fedora container, packaging the binaries scripts/build-linux-bin.sh built on debian:stable (older glibc, runs on Fedora). Nothing is compiled in the fedora container.
#   usage: [PROFILE=release|fast-release] [IMG=fedora:latest] scripts/package-rpm.sh app|server
#   app    -> dist/nocturne-<app ver>-1.<dist>.x86_64.rpm (packaging/nocturne.spec)
#   server -> dist/nocturne-server-<server ver>-1.<dist>.x86_64.rpm (packaging/nocturne-server.spec)
# Sources are the working tree (mounted read-only, tarred without target/dist/website).
set -euo pipefail
cd "$(dirname "$0")/.."
comp="${1:-}"
case "$comp" in app) name=nocturne ;; server) name=nocturne-server ;; *) echo "usage: $0 app|server" >&2; exit 2 ;; esac
IMG="${IMG:-fedora:latest}"; PROFILE="${PROFILE:-release}"; export PROFILE
ver=$(scripts/version.sh "$comp")
COMPONENT="$comp" scripts/build-linux-bin.sh
# rpm-build lives in a small local image (built once; dnf downloads are slow on some networks).
RIMG="nocturne-build:$(echo "$IMG" | tr ':/' '--')"
docker image inspect "$RIMG" >/dev/null 2>&1 || docker build -q -t "$RIMG" - >/dev/null <<DOCKERFILE
FROM $IMG
RUN dnf install -y -q rpm-build tar gzip && dnf clean all
DOCKERFILE
mkdir -p dist

docker run --rm -v "$PWD":/src:ro -v "$PWD/dist":/out -e NAME="$name" -e PROFILE="$PROFILE" -e VER="$ver" -e HOST_UID="$(id -u)" "$RIMG" bash -euc '
mkdir -p ~/rpmbuild/SOURCES
tar -C /src --exclude=./target --exclude=./dist --exclude=./website --exclude=./.git --exclude=./.claude \
  --transform "s,^\.,$NAME-$VER," -czf ~/rpmbuild/SOURCES/$NAME-$VER.tar.gz .
rpmbuild -bb --define "pkgver $VER" --define "binpath /src/dist/bin/nocturne-$PROFILE" --define "gwpath /src/dist/bin/nocturne-gateway-$PROFILE" --define "srvpath /src/dist/bin/nocturne-server-$PROFILE" /src/packaging/$NAME.spec
cp ~/rpmbuild/RPMS/*/$NAME-$VER-*.rpm /out/
chown $HOST_UID /out/$NAME-$VER-*.rpm
'
ls -l dist/"$name-$ver"-*.rpm
