#!/usr/bin/env bash
# Build ONE component's Arch package in a clean container and add it to the signed pacman repository under
# website/static/repo/ (generated, git-ignored; shipped by deploying the website). The other component's newest packages stay in the
# repository: it is updated in place, so keep website/static/repo/ between releases.   usage: scripts/publish-repo.sh app|server [VERSION]
#   app    -> nocturne     (packaging/arch/nocturne/PKGBUILD, source = the app-v<VERSION> tag archive)
#   server -> nocturne-server (packaging/arch/nocturne-server/PKGBUILD, source = the server-v<VERSION> tag archive)
# VERSION (default: scripts/version.sh <component>) must match the PKGBUILD's pkgver, and its sha256sums must be the tag archive's (not SKIP).
# Needs docker, gpg, repo-add. Then builds the apt and dnf repositories for the same component (scripts/publish-repo-deb-rpm.sh; SKIP_DEB_RPM=1 skips).
# PREBUILT=<file>: sign and publish a package already built elsewhere (a DRY_RUN=1 build of the same tag on another machine; the secret key never leaves this one).
# DRY_RUN=1: build the package from the working tree (no tag, no checksum) into dist/arch/ and stop; nothing is signed or published.
set -euo pipefail
cd "$(dirname "$0")/.."
comp="${1:-}"
case "$comp" in app) name=nocturne ;; server) name=nocturne-server ;; *) echo "usage: $0 app|server [VERSION]" >&2; exit 2 ;; esac
pkgbuild="packaging/arch/$name/PKGBUILD"
scripts/cache-budget.sh --quiet || true
FPR=5204B42AF768DE210D4979E397FA02EFCF1A4E3B
ver=${2:-$(scripts/version.sh "$comp")}
pkgver=$(sed -n 's/^pkgver=//p' "$pkgbuild")
[ "$ver" = "$pkgver" ] || { echo "VERSION $ver != $pkgbuild pkgver $pkgver: update the PKGBUILD (version + sha256) first" >&2; exit 1; }

work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
cp "$pkgbuild" "$work/"
if [ -n "${DRY_RUN:-}" ]; then
  # The working tree as the source file makepkg would download (a file already present is not fetched again).
  tar -C . --exclude=./target --exclude=./dist --exclude=./website --exclude=./.git --exclude=./.claude --exclude=./keys \
    --transform "s,^\.,nocturne-dry-run," -czf "$work/$name-$ver.tar.gz" .
  mkflags=--skipchecksums
else
  grep -q "^sha256sums=('SKIP')" "$pkgbuild" && { echo "$pkgbuild: set sha256sums to the tag archive's sha256 first" >&2; exit 1; }
  gpg --list-secret-keys "$FPR" >/dev/null 2>&1 || { echo "signing key $FPR not in this keyring" >&2; exit 1; }
  mkflags=
fi
if [ -z "${PREBUILT:-}" ]; then
chmod 777 "$work"
# The image's default mirror is often slow: use this machine's ranked Arch mirror list when it has one (MIRRORLIST overrides).
ml=${MIRRORLIST:-/etc/pacman.d/mirrorlist}
mirror=(); [ -r "$ml" ] && mirror=(-v "$ml:/etc/pacman.d/mirrorlist:ro")
# Packages are kept between runs (a slow or broken download never starts over) and fetched 16 at a time.
pkgcache=${PKGCACHE:-$HOME/.cache/nocturne-pacman-pkg}; mkdir -p "$pkgcache"
docker run --rm "${mirror[@]}" -v "$pkgcache:/var/cache/pacman/pkg" -v "$work:/build" -e MKFLAGS="$mkflags" archlinux:base-devel bash -euxc '
  sed -i "s/^#\?ParallelDownloads.*/ParallelDownloads = 16/" /etc/pacman.conf
  pacman -Syu --noconfirm
  cd /build
  # build deps as root; the run-time deps are not needed to build (the app needs nocturne-server only when installed)
  deps=$(bash -c "source PKGBUILD; printf \"%s\n\" \"\${makedepends[@]}\"")
  pacman -S --noconfirm --needed $deps
  useradd -m builder
  su builder -c "cd /build && makepkg --noconfirm --nocheck --nodeps $MKFLAGS"
'
fi
pkg=${PREBUILT:-$(ls "$work/$name-$ver"-*-x86_64.pkg.tar.zst)}
if [ -n "${DRY_RUN:-}" ]; then
  mkdir -p dist/arch && cp "$pkg" dist/arch/
  echo "DRY_RUN: dist/arch/$(basename "$pkg") ($(du -h "$pkg" | cut -f1)); nothing signed or published"
  exit 0
fi

repo=website/static/repo/arch/x86_64
mkdir -p "$repo"
cp "$pkg" "$repo/"
cd "$repo"
p=$(basename "$pkg")
gpg --batch --yes --use-agent -u "$FPR" --detach-sign --no-armor "$p"
repo-add --sign --key "$FPR" --remove nocturne.db.tar.gz "$p"
# keep the newest two versions of this package; the other component's files are left alone
ls -1 "$name"-[0-9]*.pkg.tar.zst | sort -V | head -n -2 | while read -r old; do rm -f "$old" "$old.sig"; done
# static hosting cannot serve symlinks
for n in db files; do rm -f "nocturne.$n" "nocturne.$n.sig"; cp "nocturne.$n.tar.gz" "nocturne.$n"; cp "nocturne.$n.tar.gz.sig" "nocturne.$n.sig"; done
cd - >/dev/null
cp packaging/repo/ARCH-GPG-KEY website/static/repo/ARCH-GPG-KEY
cat > website/static/repo/index.txt <<EOT
NOCTURNE pacman repository (Arch Linux, x86_64)
Signing key fingerprint: $FPR

curl -fsSL https://nocturne.ifsvivek.in/repo/ARCH-GPG-KEY | sudo pacman-key --add -
sudo pacman-key --lsign-key $FPR

Add to /etc/pacman.conf:
[nocturne]
SigLevel = Required TrustedOnly
Server = https://nocturne.ifsvivek.in/repo/arch/\$arch

Then: sudo pacman -Syu nocturne   (the desktop app; pulls in nocturne-server)
  or: sudo pacman -Syu nocturne-server   (the headless server alone)
EOT

# apt (deb/) and dnf (rpm/) repositories from the same key; SKIP_DEB_RPM=1 leaves them out
[ -n "${SKIP_DEB_RPM:-}" ] || scripts/publish-repo-deb-rpm.sh "$comp"

# verify
cd "$repo"
for f in nocturne-*.pkg.tar.zst nocturne.db.tar.gz nocturne.files.tar.gz nocturne.db nocturne.files; do
  gpg --verify "$f.sig" "$f" 2>&1 | grep -q "Good signature" || { echo "BAD signature: $f" >&2; exit 1; }
  gpg --verify --status-fd 1 "$f.sig" "$f" 2>/dev/null | grep -q "VALIDSIG $FPR" || { echo "wrong key: $f" >&2; exit 1; }
done
tar -tzf nocturne.db | grep -q "^$name-$ver-" || { echo "db lacks $name-$ver" >&2; exit 1; }
other=$([ "$name" = nocturne ] && echo nocturne-server || echo nocturne)
tar -tzf nocturne.db | grep -q "^$other-[0-9]" || echo "note: the repository has no $other package yet; publish that component too" >&2
du -h nocturne-*.pkg.tar.zst
echo "OK. Next: deploy the website (website/README.md) to publish https://nocturne.ifsvivek.in/repo/arch/x86_64/"
