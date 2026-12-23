#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The headless emulators of the Android tests (console port 5584, adb server port 5039); only a process this script started is ever ended.
#   scripts/android-emu.sh start phone|tablet|tv     boots it and waits; NOCTURNE_EMU_MEMORY=1024 for a small device
#   scripts/android-emu.sh stop
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/android-env.sh
source "$here/android-env.sh"
pidfile="$NA/run/emulator.pid"
export ANDROID_SERIAL=emulator-5584
stop() {
  if [ -f "$pidfile" ]; then
    pid=$(cat "$pidfile")
    if grep -qa -- '-avd' "/proc/$pid/cmdline" 2>/dev/null; then
      kill "$pid"
      timeout 60 tail --pid="$pid" -f /dev/null || kill -9 "$pid"
    fi
    rm -f "$pidfile"
  fi
  # The adb server on our own port; the one on 5037 is somebody else's.
  [ "$ANDROID_ADB_SERVER_PORT" = 5039 ] && adb kill-server 2>/dev/null || true
}
case "${1:-}" in
  stop) stop ;;
  start)
    stop
    # The adb key must exist before the emulator boots: it hands the public key to the image, and a user-build image (the television) otherwise asks to allow debugging.
    [ -f "$HOME/.android/adbkey" ] || { mkdir -p "$HOME/.android"; adb keygen "$HOME/.android/adbkey"; }
    setsid nohup emulator -avd "$2" -no-window -no-audio -no-boot-anim -no-snapshot -no-metrics -gpu swiftshader_indirect -memory "${NOCTURNE_EMU_MEMORY:-3072}" -cores 4 -partition-size 3072 -port 5584 </dev/null >"$NA/run/emulator.log" 2>&1 &
    echo $! >"$pidfile"
    timeout 300 bash -c 'until [ "$(adb shell getprop sys.boot_completed </dev/null 2>/dev/null | tr -d "\r")" = 1 ]; do sleep 2; done' || { tail -20 "$NA/run/emulator.log" >&2; stop; exit 1; }
    for s in window_animation_scale transition_animation_scale animator_duration_scale; do adb shell settings put global $s 0 </dev/null; done
    adb shell settings put secure immersive_mode_confirmations confirmed </dev/null
    # A notice of the system over the page would take the taps.
    adb shell settings put global heads_up_notifications_enabled 0 </dev/null
    adb shell input keyevent 82 </dev/null
    echo "$2 is up"
    ;;
  *) echo "usage: $0 start phone|tablet|tv | stop" >&2; exit 2 ;;
esac
