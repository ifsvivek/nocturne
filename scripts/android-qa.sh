#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The QA run of the Android app on the build server (docs/ANDROID_TESTING.md has the results). Needs `cargo build -p nocturne-server --locked` and `scripts/android-gradle.sh :qa:assembleDebug` and an APK of the app.
#   scripts/android-qa.sh up phone|tablet|tv     two throwaway servers, the faulty network in front of the first, one emulator
#   scripts/android-qa.sh run <apk> [filter]     the tests of android/qa against that APK, whatever signed it; filter: PhoneTest, PhoneTest#c1_controls,PhoneTest#c3_tracks, ...
#   scripts/android-qa.sh down
#   scripts/android-qa.sh test phone|tablet|tv <apk> [filter]     all three
#   scripts/android-qa.sh sign                                    the release APKs (:app:assembleRelease) under the throwaway debug key, as ~/nocturne-android/qa/release-<abi>.apk: what the runs should use in the end
#   scripts/android-qa.sh monkey <apk> <seed>... [--system]       20,000 random events per seed on the emulator that is up
#   scripts/android-qa.sh measure <apk>                           start-up time, memory over 20 pages, playback, wake locks
# Logs and screenshots go to ~/nocturne-android/qa/out, outside the tree.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/android-env.sh
source "$here/android-env.sh"
export ANDROID_SERIAL=emulator-5584
qa="$NA/qa" out="$NA/qa/out" bt="$ANDROID_HOME/build-tools/35.0.0"; mkdir -p "$out"
a() { adb "$@" </dev/null; }
proxy_stop() {
  [ -f "$qa/proxy.pid" ] || return 0
  pid=$(cat "$qa/proxy.pid"); ! grep -qa android-qa-proxy "/proc/$pid/cmdline" 2>/dev/null || kill "$pid"; rm -f "$qa/proxy.pid"
}
down() { "$here/android-emu.sh" stop; proxy_stop; "$here/android-test-server.sh" stop; NOCTURNE_TEST_INSTANCE=2 "$here/android-test-server.sh" stop; }
up() {
  proxy_stop
  "$here/android-test-server.sh" start; NOCTURNE_TEST_INSTANCE=2 "$here/android-test-server.sh" start
  [ -f "$qa/cert.pem" ] || openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj /CN=10.0.2.2 -addext subjectAltName=IP:10.0.2.2 -keyout "$qa/key.pem" -out "$qa/cert.pem" 2>/dev/null
  setsid nohup python3 "$here/android-qa-proxy.py" "$qa/cert.pem" "$qa/key.pem" </dev/null >"$out/proxy.log" 2>&1 &
  echo $! >"$qa/proxy.pid"
  (umask 077; : >"$qa/tokens")
  "$here/android-emu.sh" start "$1"
  a logcat -G 16M
  a shell cmd uimode night yes >/dev/null
}
install() {
  app=$("$bt/aapt2" dump packagename "$1")
  a uninstall "$app" >/dev/null 2>&1 || true
  a install -r -g "$1" >/dev/null; echo "$app from $(sha256sum "$1" | cut -c1-12)"
}
pw() { sed -n 's/^NOCTURNE_TEST_PASS=//p' "$NA/run/server$1.env"; }
# What the log of a run gives away: crashes, hangs, blocked main threads, and any password or token (there must be none), also in the app's own files where they can be read.
scan() {
  local app=$1 bad=0
  { pw ""; pw 2; cat "$qa/tokens"; } | sort -u | grep . >"$qa/secrets"; chmod 600 "$qa/secrets"
  if grep -vE "NOCTURNE-QA|AndroidJUnitRunner|TestRunner|UiObject2" "$2" | grep -qFf "$qa/secrets"; then echo "SECRET IN THE LOG:"; grep -vE "NOCTURNE-QA|UiObject2" "$2" | grep -Ff "$qa/secrets" | sed 's/[A-Za-z0-9]\{12,\}/<...>/g' | head -5; bad=1; fi
  a push "$qa/secrets" /data/local/tmp/secrets >/dev/null; a shell chmod 644 /data/local/tmp/secrets
  if a shell run-as "$app" true 2>/dev/null; then
    a shell "run-as $app sh -c 'find . -type f | wc -l; cat /data/local/tmp/secrets >/dev/null && grep -rlFf /data/local/tmp/secrets . && echo SECRET IN A FILE || echo no secret in the files'"
  fi
  a shell rm -f /data/local/tmp/secrets
  echo "secrets looked for: $(wc -l <"$qa/secrets"), crashes: $(grep -c "FATAL EXCEPTION" "$2" || true), hangs: $(grep -c "ANR in $app" "$2" || true), strict mode: $(grep -c "StrictMode policy violation" "$2" || true)"
  grep "NOCTURNE-QA: \(measure\|format\)" "$2" | sed 's/.*NOCTURNE-QA: //' || true
  grep "$app\|Choreographer" "$2" | grep -oE "Skipped [0-9]+ frames" | awk '{n++; if ($2>m) m=$2} END {if (n) print "skipped frames:", n, "times, at most", m}'
  python3 -I - "$2" <<'PY'
import re, sys, collections
n, cur = collections.Counter(), None
for l in open(sys.argv[1], errors="replace"):
    if "StrictMode" not in l: cur = None; continue
    m = re.search(r"StrictMode policy violation.*?: (\S+?):?\s", l)
    if m: cur = [m[1].split(".")[-1], None]; continue
    f = re.search(r"\sat (\S+)\(", l)
    if cur and f and not cur[1] and not re.match(r"(android\.|java\.|libcore\.|dalvik\.|com\.android\.internal)", f[1]): cur[1] = f[1]; n[tuple(cur)] += 1
for (k, at), c in n.most_common(12): print(f"  strict: {c} x {k} at {at}")
PY
  return $bad
}
sign() {
  for abi in universal x86_64 x86; do
    "$bt/zipalign" -f -P 16 4 "$NOCTURNE_ANDROID_BUILD/app/outputs/apk/release/app-$abi-release-unsigned.apk" "$qa/release-$abi.apk"
    "$bt/apksigner" sign --ks "$ANDROID_USER_HOME/debug.keystore" --ks-pass pass:android "$qa/release-$abi.apk"
    echo "$qa/release-$abi.apk"
  done
}
SIGN_IN=MeasureTest#signIn
# The monkey can leave a finger on the glass, which spoils the first taps after it.
sign_in() { local i; for i in 1 2 3; do a shell input swipe 500 900 500 600; a shell input keyevent HOME; sleep 3; run "$1" $SIGN_IN | grep '^{.*PASS' && return 0; done; echo "cannot sign in again"; return 1; }
monkey() {
  rm -f "$out/monkey-logcat.txt"
  local apk=$1 sys=(--pct-syskeys 0 --pct-appswitch 0) kind=(--pct-touch 45 --pct-motion 20 --pct-nav 5 --pct-majornav 5) bad=0; shift
  [ "${*: -1}" != --system ] || { sys=(--pct-syskeys 8 --pct-appswitch 4); set -- "${@:1:$#-1}"; }
  if a shell pm has-feature android.software.leanback | grep -q true; then kind=(--pct-touch 0 --pct-motion 0 --pct-trackball 0 --pct-pinchzoom 0 --pct-rotation 0 --pct-nav 50 --pct-majornav 30); fi
  app=$("$bt/aapt2" dump packagename "$apk")
  run "$apk" $SIGN_IN | tail -2
  a shell cmd statusbar send-disable-flag statusbar-expansion >/dev/null 2>&1 || true
  a logcat -c
  for seed in "$@"; do
    for part in 1 2 3 4; do
      a shell monkey -p "$app" -s "$seed$part" --throttle 50 "${kind[@]}" "${sys[@]}" --pct-anyevent 0 -v 5000 >"$out/monkey-$seed$part.txt" 2>&1 || true
      if ! grep -q "Monkey finished" "$out/monkey-$seed$part.txt"; then echo "seed $seed part $part: STOPPED"; grep -A12 "CRASH\|NOT RESPONDING" "$out/monkey-$seed$part.txt" | head -30 || true; bad=1; fi
      a logcat -d >>"$out/monkey-logcat.txt"; a logcat -c
      # It may have signed itself out, which would leave the rest of the run on one page.
      a shell am start -n "$app/io.github.ifsvivek.nocturne.MainActivity" >/dev/null 2>&1; sleep 4
      state=$(a shell "uiautomator dump /sdcard/m.xml >/dev/null 2>&1; grep -c 'resource-id=.address' /sdcard/m.xml; true" | tr -d '\r')
      echo "seed $seed part $part: $(grep -c "^:Sending\|^    //" "$out/monkey-$seed$part.txt" || true) lines, $(grep "Events injected" "$out/monkey-$seed$part.txt" || true)$([ "$state" = 0 ] || echo ", signed out: signing in again")"
      if [ "$state" != 0 ]; then a shell cmd statusbar send-disable-flag none >/dev/null 2>&1 || true; sign_in "$apk"; a shell cmd statusbar send-disable-flag statusbar-expansion >/dev/null 2>&1 || true; a logcat -c; fi
    done
  done
  a shell cmd statusbar send-disable-flag none >/dev/null 2>&1 || true
  scan "$app" "$out/monkey-logcat.txt" || bad=1
  ! grep -q "FATAL EXCEPTION\|ANR in $app" "$out/monkey-logcat.txt" || { grep -A14 "FATAL EXCEPTION\|ANR in $app" "$out/monkey-logcat.txt" | head -60; bad=1; }
  return $bad
}
measure() {
  app=$("$bt/aapt2" dump packagename "$1")
  run "$1" $SIGN_IN | tail -2
  for i in $(seq 10); do a shell am force-stop "$app"; sleep 2; a shell am start -W -n "$app/io.github.ifsvivek.nocturne.MainActivity" | sed -n 's/TotalTime: //p' | tr -d '\r'; sleep 2; done | sort -n >"$out/start.txt"
  echo "cold start ms: median $(sed -n 5p "$out/start.txt"), p95 $(tail -1 "$out/start.txt") ($(paste -sd' ' "$out/start.txt"))"
  run "$1" MeasureTest#pages,MeasureTest#players,MeasureTest#fiveMinutes
}
run() {
  install "$1"
  a install -r -g "$NOCTURNE_ANDROID_BUILD/qa/outputs/apk/debug/qa-debug.apk" >/dev/null
  local f=() c=""; [ -z "${2:-}" ] || { for x in ${2//,/ }; do c+="${c:+,}io.github.ifsvivek.nocturne.qa.$x"; done; f=(-e class "$c"); }
  a shell rm -rf /sdcard/Android/data/io.github.ifsvivek.nocturne.qa/files/shots
  a logcat -c
  a shell am instrument -w -r "${f[@]}" -e app "$app" -e pass "$(pw "")" -e pass2 "$(pw 2)" io.github.ifsvivek.nocturne.qa/androidx.test.runner.AndroidJUnitRunner >"$out/run.raw" || true
  timeout 60 adb logcat -d </dev/null >"$out/logcat.txt" || { echo "THE EMULATOR IS GONE"; return 2; }
  rm -rf "$out/shots"; mkdir -p "$out/shots"
  a pull /sdcard/Android/data/io.github.ifsvivek.nocturne.qa/files/shots/. "$out/shots/" >/dev/null 2>&1 || true
  local bad=0; scan "$app" "$out/logcat.txt" || bad=1
  python3 -I - "$out/run.raw" <<'PY' && return $bad
import re, sys
text = open(sys.argv[1], errors="replace").read()
n = {}
for m in re.finditer(r"((?:INSTRUMENTATION_STATUS: (?s:.*?)\n)+?)INSTRUMENTATION_STATUS_CODE: (-?\d)", text):
    if m[2] == "1": continue
    t = re.search(r"test=(\S+)", m[1]); c = re.search(r"class=\S*\.(\S+)", m[1])
    r = {"0": "PASS", "-2": "FAIL", "-1": "ERROR", "-3": "ignored", "-4": "skipped"}[m[2]]
    n[r] = n.get(r, 0) + 1
    if r != "skipped": print(r, c and c[1], t and t[1])
    s = re.search(r"stack=((?s:.*))", m[1])
    if s and r in ("FAIL", "ERROR"): print("   ", "\n    ".join([l for l in s[1].splitlines() if ("nocturne.qa." in l and "Qa." not in l and "INSTR" not in l) or l.startswith("java.lang")][:4]))
print(n or text[-1500:])
sys.exit(0 if n and not (n.get("FAIL") or n.get("ERROR")) else 1)
PY
}
case "${1:-}" in
  up) up "$2" ;;
  down) down ;;
  run) run "$2" "${3:-}" ;;
  sign) sign ;;
  monkey) shift; monkey "$@" ;;
  measure) measure "$2" ;;
  test) trap down EXIT; up "$2"; run "$3" "${4:-}" ;;
  *) sed -n 3,13p "$0"; exit 2 ;;
esac
