#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Checks android-sign.sh with a throwaway key in a temp directory: argument handling, the in-repo refusal, and a full sign and verify that must not leak the password.
# Run on the build server: scripts/remote-ci.sh scripts/test-android-sign.sh
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
{ command -v keytool >/dev/null && [ -n "${ANDROID_HOME:-}" ]; } || source "$here/android-env.sh"
sign=$here/android-sign.sh
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
fail() { echo "FAIL: $*" >&2; exit 1; }
rc() { local r=0; "$@" >"$t/out" 2>&1 || r=$?; echo "$r"; }

[ "$(rc "$sign")" = 2 ] || fail "no arguments"
mkdir "$t/in"
[ "$(rc env -u NOCTURNE_ANDROID_SIGNING_PROPS "$sign" "$t/in" "$t/out-dir")" = 2 ] || fail "unset properties"
[ "$(rc env NOCTURNE_ANDROID_SIGNING_PROPS="$here/android-sign.sh" "$sign" "$t/in" "$t/o")" = 2 ] && grep -q 'inside the repository' "$t/out" || fail "properties inside the repo"

pw=pw$RANDOM$RANDOM
keytool -genkeypair -keystore "$t/test.jks" -storepass "$pw" -keypass "$pw" -alias k -dname 'CN=test' -keyalg RSA -keysize 2048 -validity 2 >/dev/null 2>&1
printf 'storeFile=test.jks\nstorePassword=%s\nkeyAlias=k\nkeyPassword=%s\n' "$pw" "$pw" >"$t/sign.properties"
export NOCTURNE_ANDROID_SIGNING_PROPS=$t/sign.properties
[ "$(rc "$sign" "$t/in" "$t/o")" = 2 ] && grep -q 'no app-' "$t/out" || fail "empty input directory"

# A bare APK with a version and no code, from the SDK's own tools.
bt=$(ls -d "$ANDROID_HOME"/build-tools/* | sort -V | tail -1)
printf '<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="x.y"><application/></manifest>' >"$t/m.xml"
"$bt/aapt2" link -o "$t/in/app-arm64-v8a-release-unsigned.apk" --manifest "$t/m.xml" -I "$ANDROID_HOME/platforms/android-35/android.jar" --min-sdk-version 26 --version-name 9.9.9 --version-code 1
cp "$t/in/app-arm64-v8a-release-unsigned.apk" "$t/in/app-universal-release-unsigned.apk"

sed '/^keyAlias/d' "$t/sign.properties" >"$t/bad.properties"
[ "$(NOCTURNE_ANDROID_SIGNING_PROPS=$t/bad.properties rc "$sign" "$t/in" "$t/o")" = 2 ] && grep -q 'missing keyAlias' "$t/out" || fail "missing key"

[ "$(rc "$sign" "$t/in" "$t/o")" = 0 ] || { cat "$t/out" >&2; fail "signing"; }
grep -q "$pw" "$t/out" && fail "the password was printed"
for f in nocturne-android-9.9.9-arm64-v8a.apk nocturne-android-9.9.9-universal.apk SHA256SUMS; do [ -f "$t/o/$f" ] || fail "missing $f"; done
(cd "$t/o" && sha256sum -c --quiet SHA256SUMS) || fail "SHA256SUMS"
echo "android-sign.sh: all checks passed"
