# NOCTURNE for Android

The Android app for phones, tablets and Android TV: one APK, written in Kotlin with Jetpack Compose and Media3. It plays from a NOCTURNE server (the gateway of `nocturne-server`, port 8099). GPL-3.0-or-later, no Google Play services, no analytics.

| Path | What it is |
|---|---|
| `core/` | The client library: API client, models, playback rules. Plain Kotlin, no Android, tested on the JVM |
| `app/` | The app: screens, player, settings |
| `qa/` | The QA tests, an app of its own that is never shipped |
| `scripts/` | Generators for the brand tokens, the icons and the font, and the licence check |

Build with `./gradlew :app:assembleDebug` (JDK 21, Android SDK 35); the release build and its signing are described in [docs/ANDROID.md](../docs/ANDROID.md). How it works, how it is tested and what is still missing: [docs/ANDROID.md](../docs/ANDROID.md).
