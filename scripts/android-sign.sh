#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Zipaligns and signs the unsigned release APKs of the Android build, on the maintainer's machine (the key never goes to the build server):
#   NOCTURNE_ANDROID_SIGNING_PROPS=/path/outside/the/repo/signing.properties scripts/android-sign.sh <dir-with-unsigned-apks> <out-dir>
# The properties file (java-properties format) has storeFile (absolute, or relative to the file), storePassword, keyAlias and keyPassword (optional when it equals the store password).
# Passwords reach apksigner only through environment variables of a subshell, never a command line or the output. The alias and the keystore path are on the command line (apksigner has no other way) and are not secrets.
# Writes <out-dir>/nocturne-android-<version>-<abi>.apk (abi: universal, arm64-v8a, ...) and SHA256SUMS. Properties are read as plain key=value lines: no escapes, no continuation lines.
set -euo pipefail
set +x
[ $# -eq 2 ] || { echo "usage: NOCTURNE_ANDROID_SIGNING_PROPS=<file> $0 <dir-with-unsigned-apks> <out-dir>" >&2; exit 2; }
in=$1 out=$2
[ -d "$in" ] || { echo "not a directory: $in" >&2; exit 2; }
props=${NOCTURNE_ANDROID_SIGNING_PROPS:-}
[ -n "$props" ] || { echo "set NOCTURNE_ANDROID_SIGNING_PROPS to the signing properties file" >&2; exit 2; }
[ -f "$props" ] || { echo "no such properties file: $props" >&2; exit 2; }

repo=$(cd "$(dirname "$0")/.." && pwd -P)
props=$(cd "$(dirname "$props")" && pwd -P)/$(basename "$props")
case "$props" in "$repo"/*) echo "refusing: the properties file is inside the repository tree" >&2; exit 2 ;; esac

# The newest build-tools that has what is needed.
tools=
for d in $(ls -d "${ANDROID_HOME:-/nonexistent}"/build-tools/* "$HOME"/Android/Sdk/build-tools/* 2>/dev/null | sort -V -r); do
  [ -x "$d/zipalign" ] && [ -x "$d/apksigner" ] && [ -x "$d/aapt2" ] && { tools=$d; break; }
done
[ -n "$tools" ] || { echo "no build-tools with zipalign, apksigner and aapt2 (set ANDROID_HOME or install ~/Android/Sdk)" >&2; exit 2; }

prop() { { grep -E "^[[:space:]]*$1[[:space:]]*[=:]" "$props" || true; } | tail -1 | sed -E 's/^[^=:]*[=:][[:space:]]*//'; }
for k in storeFile storePassword keyAlias; do
  [ -n "$(prop $k)" ] || { echo "missing $k in the properties file" >&2; exit 2; }
done
store=$(prop storeFile)
case "$store" in /*) ;; *) store=$(dirname "$props")/$store ;; esac
[ -f "$store" ] || { echo "keystore file not found" >&2; exit 2; }
alias_=$(prop keyAlias)

shopt -s nullglob
apks=("$in"/app-*-release*.apk)
[ ${#apks[@]} -gt 0 ] || { echo "no app-<abi>-release*.apk in $in" >&2; exit 2; }
mkdir -p "$out"; out=$(cd "$out" && pwd -P)
work=$(mktemp -d "$out/.sign.XXXXXX"); trap 'rm -rf "$work"' EXIT

# Run in a subshell so the secrets live only in its environment.
sign() (
  set +x
  export NOCTURNE_KS_PASS NOCTURNE_KEY_PASS
  NOCTURNE_KS_PASS=$(prop storePassword); NOCTURNE_KEY_PASS=$(prop keyPassword)
  args=(--ks "$store" --ks-key-alias "$alias_" --ks-pass env:NOCTURNE_KS_PASS --v1-signing-enabled false --v2-signing-enabled true --v3-signing-enabled true)
  [ -z "$NOCTURNE_KEY_PASS" ] || args+=(--key-pass env:NOCTURNE_KEY_PASS)
  "$tools/apksigner" sign "${args[@]}" --out "$2" "$1"
)

for apk in "${apks[@]}"; do
  b=$(basename "$apk" .apk); abi=${b#app-}; abi=${abi%%-release*}
  ver=$("$tools/aapt2" dump badging "$apk" | sed -nE "s/^package:.* versionName='([^']*)'.*/\1/p")
  [ -n "$ver" ] || { echo "no versionName in $apk" >&2; exit 1; }
  name=nocturne-android-$ver-$abi.apk
  # 4 bytes for everything, 16 KiB pages for stored native libraries.
  "$tools/zipalign" -f -P 16 4 "$apk" "$work/aligned.apk"
  sign "$work/aligned.apk" "$out/$name" >/dev/null
  rm -f "$out/$name.idsig" "$work/aligned.apk"
  "$tools/zipalign" -c -P 16 4 "$out/$name"
  res=$("$tools/apksigner" verify --verbose --print-certs "$out/$name")
  grep -q 'Verified using v2 scheme (APK Signature Scheme v2): true' <<<"$res" || { echo "$name: v2 signature not verified" >&2; exit 1; }
  echo "$name  certificate $(grep -m1 'certificate SHA-256 digest' <<<"$res" | sed 's/.*: //')"
done
(cd "$out" && sha256sum nocturne-android-*.apk >SHA256SUMS)
echo "wrote ${#apks[@]} APKs and SHA256SUMS to $out"
