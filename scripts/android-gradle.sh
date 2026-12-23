#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Gradle for android/ on the build server, with caches and output below ~/nocturne-android: scripts/android-gradle.sh :core:test :app:testDebugUnitTest :app:assembleDebug
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/android-env.sh
source "$here/android-env.sh"
cd "$here/../android"
exec ./gradlew --project-cache-dir "$NA/project-cache" --console=plain --no-daemon "$@" </dev/null
