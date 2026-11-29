#!/usr/bin/env bash
# Print the body of the `## [x.y.z]` section of a component's changelog (without the heading), for the release notes.
#   usage: scripts/changelog-section.sh app|server 0.8.0
#   app = CHANGELOG.md, server = crates/server/CHANGELOG.md. A lone version (the pre-split form) reads CHANGELOG.md.
set -euo pipefail
cd "$(dirname "$0")/.."
[ $# -eq 1 ] && set -- app "$1"
case "${1:-}" in
  app) file=CHANGELOG.md ;;
  server) file=crates/server/CHANGELOG.md ;;
  *) echo "usage: $0 app|server <version>" >&2; exit 2 ;;
esac
ver="${2:?usage: $0 app|server <version>}"
out=$(awk -v v="$ver" '
  /^## \[/ { if (on) exit; on = index($0, "## [" v "]") == 1; next }
  on { print }
' "$file")
# Trim leading and trailing blank lines.
out=$(printf '%s' "$out" | sed '/./,$!d')
[ -n "$out" ] || { echo "no $file section for $ver" >&2; exit 1; }
printf '%s\n' "$out"
