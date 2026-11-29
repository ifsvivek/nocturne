#!/bin/sh
# Maintainer-only release step: write the update manifest (docs/dev/UPDATER_PLAN.md) for signed artifacts of one component.
#   scripts/make-update-manifest.sh [app|server] <version> <notes_url> <artifact>...
#   app (the default):  -> stable.json, read by the app's updater (0.7.x apps included); URLs under the app-v<version> release
#   server:             -> server-stable.json, read by `nocturne-server update`; URLs under the server-v<version> release
#   OUT=path overrides the output file, RELEASE_BASE the download base.
# Each artifact needs its <artifact>.sig from scripts/sign-update.sh. The platform comes from the file name:
#   *-x86_64-linux.tar.gz        linux-x86_64     (the tarball from scripts/package.sh; nocturne-<ver>-... for the app, nocturne-server-<ver>-... for the server)
#   *-x86_64-windows.zip         windows-x86_64   (app: the portable zip, holds nocturne.exe)
#   *-aarch64-macos.tar.gz       macos-aarch64    (app: tar.gz of NOCTURNE.app; also *-x86_64-macos.tar.gz)
# Other files, and the other component's tarball, are rejected.
set -eu
comp=app
case "${1:-}" in app | server) comp=$1; shift ;; esac
[ $# -ge 3 ] || { echo "usage: $0 [app|server] <version> <notes_url> <artifact>..." >&2; exit 2; }
ver=$1 notes=$2; shift 2
base="${RELEASE_BASE:-https://github.com/ifsvivek/nocturne/releases/download/$comp-v$ver}"
if [ "$comp" = app ]; then out="${OUT:-stable.json}"; else out="${OUT:-server-stable.json}"; fi
plat='{}'
for a in "$@"; do
  n=$(basename "$a")
  case "$comp:$n" in
  app:nocturne-server-*) echo "error: $n is a server artifact; use: $0 server ..." >&2; exit 1 ;;
  server:nocturne-server-*-x86_64-linux.tar.gz) k=linux-x86_64 ;;
  server:*) echo "error: the server manifest takes only nocturne-server-<ver>-x86_64-linux.tar.gz, not $n" >&2; exit 1 ;;
  *-x86_64-linux.tar.gz) k=linux-x86_64 ;;
  *-x86_64-windows.zip) k=windows-x86_64 ;;
  *-aarch64-macos.tar.gz) k=macos-aarch64 ;;
  *-x86_64-macos.tar.gz) k=macos-x86_64 ;;
  *) echo "error: cannot tell the platform of $n" >&2; exit 1 ;;
  esac
  [ -f "$a.sig" ] || { echo "error: missing $a.sig (run scripts/sign-update.sh)" >&2; exit 1; }
  plat=$(printf '%s' "$plat" | jq --arg k "$k" --arg url "$base/$n" --argjson size "$(stat -c%s "$a")" \
    --arg sha "$(sha256sum "$a" | cut -d' ' -f1)" --arg sig "$(cat "$a.sig")" \
    '.[$k] = {url: $url, size: $size, sha256: $sha, signature: $sig}')
done
jq -n --arg v "$ver" --arg d "$(date +%F)" --arg notes "$notes" --argjson p "$plat" \
  '{version: $v, date: $d, notes_url: $notes, platforms: $p}' > "$out"
echo "wrote $out"
