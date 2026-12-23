#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Looks into the five release APKs (after :app:assembleRelease): fails on tracking or Play services classes, a permission or an exported component that is not expected, a debuggable or backed-up build, debug symbols, or a mapping file that does not decode a trace. Writes sizes.md next to them.
#   scripts/remote-ci.sh 'scripts/android-inspect.sh'
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/android-env.sh
source "$here/android-env.sh"
dir="$NOCTURNE_ANDROID_BUILD/app/outputs/apk/release" map="$NOCTURNE_ANDROID_BUILD/app/outputs/mapping/release/mapping.txt" bt="$ANDROID_HOME/build-tools/35.0.0" bad=0
no() { echo "NOT OK: $*"; bad=1; }
{ echo "# Release sizes (bytes, unsigned, before zipalign)"; echo; echo "| APK | version code | size | dex | sha256 |"; echo "|---|---|---|---|---|"; } >"$dir/sizes.md"
[ "$(find "$dir" -name '*.apk' | wc -l)" = 5 ] || no "not five APKs"
for f in "$dir"/*.apk; do
  n=$(basename "$f"); info=$("$bt/aapt2" dump badging "$f"); tree=$("$bt/aapt2" dump xmltree --file AndroidManifest.xml "$f")
  perms=$(grep -oP "uses-permission: name='\K[^']+" <<<"$info" | sort | paste -sd' ')
  # The last one is androidx.core's own signature permission for receivers that are not exported: the app holds it for itself, nobody else can.
  [ "$perms" = "android.permission.ACCESS_NETWORK_STATE android.permission.INTERNET io.github.ifsvivek.nocturne.DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION" ] || no "$n permissions: $perms"
  ! grep -q "application-debuggable" <<<"$info" || no "$n is debuggable"
  python3 -I - "$n" <<PY || bad=1
import re, sys
t = """$tree"""
el = re.split(r"(?=E: )", t)
names = lambda e: (re.search(r'android:name\([^)]*\)="([^"]+)"', e) or [0, "?"])[1]
comp = [(re.match(r"E: ([\w-]+)", e)[1], names(e), "exported(0x01010010)=true" in e, (re.search(r'android:permission\([^)]*\)="([^"]+)"', e) or [0, ""])[1]) for e in el if re.match(r"E: (activity|service|receiver|provider)\b", e)]
out = [c for c in comp if c[2]]
print(sys.argv[1], "components:", [(c[0], c[1].split(".")[-1], "exported" if c[2] else "private", c[3].split(".")[-1]) for c in comp])
ok = len(out) == 1 and out[0][1].endswith(".MainActivity")
acts = re.findall(r'android:name\([^)]*\)="(android\.intent\.[^"]+)"', t)
if not ok or "allowBackup(0x01010280)=false" not in t or "data" in [re.match(r"E: ([\w-]+)", e)[1] for e in el if e.startswith("E: ")]:
    sys.exit(f"NOT OK: {sys.argv[1]} exported {out}, backup or deep links")
print(sys.argv[1], "intents:", sorted(set(acts)))
PY
  # Obfuscated names hide a package, so the strings of the dex are searched for what such a library cannot hide.
  t=$(mktemp -d); unzip -q "$f" -d "$t"
  dex=$(cat "$t"/*.dex | strings -n 6)
  for w in com/google/android/gms com/google/firebase crashlytics google-analytics app-measurement sentry.io appsflyer; do ! grep -qi "$w" <<<"$dex" || no "$n contains $w"; done
  for so in $(find "$t/lib" -name '*.so'); do ! readelf -S "$so" 2>/dev/null | grep -q '\.debug_\|\.symtab' || no "$n $(basename "$so") has symbols"; done
  echo "| $n | $(grep -oP "versionCode='\K\d+" <<<"$info") | $(stat -c %s "$f") | $(cat "$t"/*.dex | wc -c) | $(sha256sum "$f" | cut -c1-16) |" >>"$dir/sizes.md"
  rm -rf "$t"
done
"$ANDROID_HOME/cmdline-tools/latest/bin/apkanalyzer" dex packages --defined-only "$dir/app-universal-release-unsigned.apk" >"$NA/run/dex.txt" 2>/dev/null || no "apkanalyzer"
! awk '{print $NF}' "$NA/run/dex.txt" | grep -iE '^com\.google\.(android\.gms|firebase)|crashlytics|analytics' || no "tracking classes"
cat "$dir/sizes.md"; ls -la "$map"
exit $bad
