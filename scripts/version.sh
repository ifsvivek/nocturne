#!/bin/sh
# Print a component's release version: app = the workspace version (Cargo.toml), server = crates/server/Cargo.toml (docs/PACKAGING.md "Versions").
#   usage: scripts/version.sh app|server
set -eu
cd "$(dirname "$0")/.."
case "${1:-}" in
app) f=Cargo.toml ;;
server) f=crates/server/Cargo.toml ;;
*) echo "usage: $0 app|server" >&2; exit 2 ;;
esac
sed -n 's/^version = "\(.*\)"/\1/p' "$f" | head -1
