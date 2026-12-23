#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# The Android toolchain of the build server, all of it below ~/nocturne-android (JDK, SDK, Gradle caches, emulators, build output).
#   scripts/android-env.sh setup     download what is missing (safe to repeat)
#   source scripts/android-env.sh    environment for gradle, adb and the emulator
# adb talks to its own server on port 5039 and HOME points into that directory, so a developer's own adb (port 5037), ~/.android and ~/.gradle are never used.
NA="${NOCTURNE_ANDROID_DIR:-$(getent passwd "$(id -u)" | cut -d: -f6)/nocturne-android}"
JDK_URL="https://github.com/adoptium/temurin21-binaries/releases/download/jdk-21.0.13.1%2B2/OpenJDK21U-jdk_x64_linux_hotspot_21.0.13.1_2.tar.gz"
JDK_SHA256=bb8a93f9ae6e7a693b2b721e85dbeff26ae1a77447985a8d7afcdd9c7cf6222e
CLI_URL="https://dl.google.com/android/repository/commandlinetools-linux-17093898_latest.zip"
CLI_SHA1=004febf4fc1c08a429c3a8bb9811ce5b48c69652
PHONE_IMAGE="system-images;android-35;google_apis;x86_64"
# There is no Android TV image for API 35.
TV_IMAGE="system-images;android-34;android-tv;x86"

export HOME="$NA/home" JAVA_HOME="$NA/jdk" ANDROID_HOME="$NA/sdk" ANDROID_USER_HOME="$NA/user" ANDROID_AVD_HOME="$NA/avd"
export GRADLE_USER_HOME="$NA/gradle" ANDROID_ADB_SERVER_PORT=5039 NOCTURNE_ANDROID_BUILD="$NA/build"
export PATH="$JAVA_HOME/bin:$ANDROID_HOME/platform-tools:$ANDROID_HOME/emulator:$ANDROID_HOME/cmdline-tools/latest/bin:$PATH"

na_setup() (
  set -euo pipefail
  mkdir -p "$HOME" "$ANDROID_HOME" "$ANDROID_USER_HOME" "$ANDROID_AVD_HOME" "$GRADLE_USER_HOME" "$NA/run"
  # Google's tools report usage data by default: opt out before the first run of sdkmanager or the emulator.
  for d in "$ANDROID_USER_HOME" "$HOME/.android"; do mkdir -p "$d"; [ -f "$d/analytics.settings" ] || echo '{"hasOptedIn":false}' >"$d/analytics.settings"; done
  if [ ! -x "$JAVA_HOME/bin/java" ]; then
    d=$(mktemp -d "$NA/dl.XXXX")
    curl -fsSL -o "$d/jdk.tgz" "$JDK_URL"
    echo "$JDK_SHA256  $d/jdk.tgz" | sha256sum -c --quiet
    mkdir "$d/x"; tar -xzf "$d/jdk.tgz" -C "$d/x" --strip-components=1; mv "$d/x" "$JAVA_HOME"; rm -rf "$d"
  fi
  if [ ! -x "$ANDROID_HOME/cmdline-tools/latest/bin/sdkmanager" ]; then
    d=$(mktemp -d "$NA/dl.XXXX")
    curl -fsSL -o "$d/cli.zip" "$CLI_URL"
    echo "$CLI_SHA1  $d/cli.zip" | sha1sum -c --quiet
    unzip -q "$d/cli.zip" -d "$d/x"; mkdir -p "$ANDROID_HOME/cmdline-tools"
    mv "$d/x/cmdline-tools" "$ANDROID_HOME/cmdline-tools/latest"; rm -rf "$d"
  fi
  (yes || true) | sdkmanager --licenses >/dev/null
  sdkmanager --install platform-tools emulator "platforms;android-35" "build-tools;35.0.0" "$PHONE_IMAGE" "$TV_IMAGE" >"$NA/run/sdkmanager.log"
  # The images are mostly zeros: as sparse files they take a third of the space.
  find "$ANDROID_HOME/system-images" -name '*.img' -exec fallocate --dig-holes {} \;
  avds=$(emulator -list-avds)
  grep -qx phone <<<"$avds" || echo no | avdmanager create avd -n phone -k "$PHONE_IMAGE" -d pixel_6 >/dev/null
  grep -qx tablet <<<"$avds" || echo no | avdmanager create avd -n tablet -k "$PHONE_IMAGE" -d pixel_tablet >/dev/null
  grep -qx tv <<<"$avds" || echo no | avdmanager create avd -n tv -k "$TV_IMAGE" -d tv_1080p >/dev/null
  du -sh "$NA"
)
if [ "${BASH_SOURCE[0]}" = "$0" ]; then
  case "${1:-}" in setup) na_setup ;; *) echo "usage: $0 setup   (or source it)" >&2; exit 2 ;; esac
fi
