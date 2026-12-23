#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# A smoke run of a real (signed) release APK on the phone emulator, with plain adb input and no instrumentation: sign in, Home, play for a few seconds, library, detail. Shots land in android-shots/smoke-*.png of the tree.
#   scripts/android-smoke.sh <apk of the emulator's ABI, signed with any key>
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); tree=$(dirname "$here")
apk=$(realpath "$1")
"$here/android-test-server.sh" start
trap '"$here/android-emu.sh" stop; "$here/android-test-server.sh" stop' EXIT
"$here/android-emu.sh" start phone
# shellcheck source=scripts/android-env.sh
source "$here/android-env.sh"
# shellcheck source=/dev/null
source "$NA/run/server.env"
export ANDROID_SERIAL=emulator-5584
app=io.github.ifsvivek.nocturne
mkdir -p "$tree/android-shots"
a() { adb "$@" </dev/null; }
adb uninstall $app </dev/null >/dev/null 2>&1 || true
a install -g "$apk" >/dev/null
a logcat -c
# Centre of the node with this resource id, content description or text (the first match), or nothing.
at() {
  a shell uiautomator dump /sdcard/ui.xml >/dev/null 2>&1; a pull /sdcard/ui.xml "$NA/run/ui.xml" >/dev/null
  python3 -I - "$NA/run/ui.xml" "$1" <<'PY'
import re, sys, xml.etree.ElementTree as E
for n in E.parse(sys.argv[1]).iter("node"):
    if sys.argv[2] in (n.get("resource-id"), n.get("content-desc"), n.get("text")):
        x1, y1, x2, y2 = map(int, re.findall(r"\d+", n.get("bounds")))
        print((x1 + x2) // 2, (y1 + y2) // 2); break
PY
}
see() { for _ in $(seq "${2:-20}"); do p=$(at "$1"); [ -z "$p" ] || { echo "$p"; return 0; }; sleep 1; done; echo "not on screen: $1" >&2; a exec-out screencap -p >"$tree/android-shots/smoke-failure.png"; return 1; }
tap() { local p; p=$(see "$1" "${2:-20}"); a shell input tap $p; sleep 1; }
shot() { sleep 1; a exec-out screencap -p >"$tree/android-shots/smoke-$1.png"; }
a shell monkey -p $app -c android.intent.category.LAUNCHER 1 >/dev/null 2>&1
tap address; a shell input text "$NOCTURNE_TEST_URL"; shot 01-address
tap connect; tap user; a shell input text "$NOCTURNE_TEST_USER"
tap pass; a shell input text "$NOCTURNE_TEST_PASS"; a shell input keyevent 111
tap signin
see home 30 >/dev/null; sleep 3; shot 02-home
tap Play; see player 20 >/dev/null; sleep 6; shot 03-playing
a shell input keyevent 4; sleep 1; see home 10 >/dev/null
tap Libraries; tap Movies; tap "Harbour Signal"; see detail 15 >/dev/null; shot 04-detail
if a logcat -d -b crash | grep -q .; then a logcat -d -b crash | tail -30; echo "CRASH" >&2; exit 1; fi
echo "smoke OK: $apk"
