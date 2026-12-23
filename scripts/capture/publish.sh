#!/usr/bin/env bash
# Turn raw captures into the published WebP files.  publish.sh RAW_PNG OUT_BASENAME_WITHOUT_EXT README_DIR SITE_DIR [site]
#   README_DIR/OUT.webp   at most 1600 px wide, quality lowered until it is at most 250 KB (never below 60)
#   SITE_DIR/OUT-800.webp and OUT-1600.webp   only when the fifth argument is "site" (responsive images of the website)
set -euo pipefail
raw=$1 out=$2 readme=$3 site=$4 w=$(magick identify -format %w "$1")
enc() { # width quality dest
  magick "$raw" -resize "$1x>" -define webp:method=6 -define webp:use-sharp-yuv=1 -quality "$2" "$3"
}
q=88; enc 1600 $q "$readme/$out.webp"
while [ "$(stat -c %s "$readme/$out.webp")" -gt 256000 ] && [ $q -gt 60 ]; do q=$((q-6)); enc 1600 $q "$readme/$out.webp"; done
if [ "${5:-}" = site ]; then enc 800 86 "$site/$out-800.webp"; enc 1600 $q "$site/$out-1600.webp"; fi
echo "$out $(stat -c %s "$readme/$out.webp") q$q"
