#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Android needs Inter as TrueType: unpacks the Latin variable font the dashboard serves (crates/server/web/inter.woff2, SIL OFL 1.1, website/src/lib/fonts/OFL.txt). Needs Python with fonttools and brotli.
#   android/scripts/gen-font.sh <output.ttf>     (the checked-in copy is app/src/main/res/font/inter.ttf)
set -euo pipefail
"${PYTHON:-python3}" -c 'import sys
from fontTools.ttLib import TTFont
f = TTFont(sys.argv[1]); f.flavor = None; f.save(sys.argv[2])' "$(dirname "$0")/../../crates/server/web/inter.woff2" "$1"
