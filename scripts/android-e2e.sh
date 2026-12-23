#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The end-to-end test on one emulator: scripts/android-e2e.sh phone|tv. Needs a debug server build (cargo build -p nocturne-server --locked) and both debug APKs (:app:assembleDebug :app:assembleDebugAndroidTest). Leaves the screenshots in android-shots/ of the tree.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); tree=$(dirname "$here")
"$here/android-test-server.sh" start
trap '"$here/android-emu.sh" stop; "$here/android-test-server.sh" stop' EXIT
"$here/android-emu.sh" start "$1"
# shellcheck source=scripts/android-env.sh
source "$here/android-env.sh"
# shellcheck source=/dev/null
source "$NA/run/server.env"
export ANDROID_SERIAL=emulator-5584
apk="$NOCTURNE_ANDROID_BUILD/app/outputs/apk"
# NOCTURNE_E2E_VARIANT=releaseTest runs the same flows against the minified release code (-Pnocturne.testBuildType=releaseTest :app:assembleReleaseTest :app:assembleReleaseTestAndroidTest); the APK of the emulator's ABI is used.
if [ "${NOCTURNE_E2E_VARIANT:-debug}" = releaseTest ]; then
  app=io.github.ifsvivek.nocturne.releasetest
  main="$apk/releaseTest/app-$(adb shell getprop ro.product.cpu.abi </dev/null | tr -d '\r')-releaseTest.apk" tests="$apk/androidTest/releaseTest/app-releaseTest-androidTest.apk"
else
  app=io.github.ifsvivek.nocturne.debug main="$apk/debug/app-debug.apk" tests="$apk/androidTest/debug/app-debug-androidTest.apk"
fi
adb install -r -g "$main" </dev/null >/dev/null
adb install -r -g "$tests" </dev/null >/dev/null
adb shell pm clear $app </dev/null >/dev/null
adb shell cmd uimode night yes </dev/null >/dev/null
adb logcat -c </dev/null
timeout 1200 adb shell am instrument -w ${2:+-e class "io.github.ifsvivek.nocturne.EndToEndTest#$2"} -e url "$NOCTURNE_TEST_URL" -e user "$NOCTURNE_TEST_USER" -e pass "$NOCTURNE_TEST_PASS" $app.test/androidx.test.runner.AndroidJUnitRunner </dev/null | tee "$NA/run/e2e.log" || true
mkdir -p "$tree/android-shots"
timeout 60 adb pull "/sdcard/Android/data/$app/files/shots/." "$tree/android-shots/" </dev/null >/dev/null || true
timeout 60 adb logcat -d -b crash </dev/null | tail -40
grep -q '^OK (' "$NA/run/e2e.log"
