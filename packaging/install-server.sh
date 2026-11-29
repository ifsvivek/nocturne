#!/bin/sh
# Install or uninstall the NOCTURNE server from its unpacked release tarball (shipped there as install.sh).
#   ./install.sh [install|uninstall]
#   env: PREFIX (default /usr/local), DESTDIR (default empty; staging)
# The server links only glibc, libgcc_s and libdbus-1 and opens nothing with dlopen, so there are no packages to add.
# Installed with PREFIX=~/.local, `nocturne-server update` replaces it in place; then `nocturne-server install` runs it as a user service.
set -eu
cd "$(dirname "$0")"
P="${DESTDIR:-}${PREFIX:-/usr/local}"
case "${1:-install}" in
install)
  install -Dm755 nocturne-server "$P/bin/nocturne-server"
  install -Dm644 LICENSE "$P/share/licenses/nocturne-server/LICENSE"
  install -Dm644 THIRD_PARTY_NOTICES.md "$P/share/licenses/nocturne-server/THIRD_PARTY_NOTICES.md"
  echo "installed to $P"
  echo "Next: nocturne-server install   (starts it as a service of your user and prints the dashboard address)"
  ;;
uninstall)
  rm -f "$P/bin/nocturne-server"
  rm -rf "$P/share/licenses/nocturne-server"
  echo "removed from $P (run nocturne-server uninstall first to remove the service; data and settings stay)"
  ;;
*) echo "usage: $0 [install|uninstall]" >&2; exit 2 ;;
esac
