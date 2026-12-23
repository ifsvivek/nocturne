# NOCTURNE for Android

One APK for phones, tablets and Android TV, in `android/`. It is a client of a NOCTURNE server: it speaks the gateway's Jellyfin-compatible API (port 8099) like the desktop app does. Android 8.0 (API 26) and later. Not published yet; signing and publishing are the maintainer's.

## How it is built up

| Part | What it does |
|---|---|
| `android/core` | Plain Kotlin, no Android: the API client (`Client.kt`), lenient models (`Models.kt`), address guessing and UDP discovery (`Address.kt`), playback rules such as resume, next episode and the countdown (`Playback.kt`), blurhash |
| `android/app` | `Model.kt` (accounts, navigation, loading, live refresh), one file per group of screens (`SignIn`, `Browse`, `Detail`, `SettingsScreen`, `Player`), `Components.kt`, `Theme.kt`, `Store.kt` |
| `android/scripts` | `gen-tokens.py` (`brand/tokens.json` to `Tokens.kt`), `gen-icons.py` (`brand/svg` to the launcher icon, TV banner and mark), `gen-font.sh` (Inter as TrueType). The first two take `--check` |

- **Phone and TV share the screens.** `UiModeManager` decides once at the start. `Tap` in `Components.kt` is the one pressable surface: `androidx.tv:tv-material` with a ring and scaling on a television, a plain click on a phone. A television also gets a rail instead of the bottom bar, wider margins and its own seek bar.
- **Own client, not `jellyfin-sdk-kotlin`.** The SDK (1.9.4, MPL-2.0, compatible) is 4.6 MB of jars before shrinking (model 3.4 MB, API 1.1 MB) for some 1,000 operations, of which the app needs about 35; ours is one file. Its models are also strict: a missing required field or a wrong type fails a whole answer, while ours ignore unknown fields and give every field a default. The SDK was measured by size and read, not run against the gateway.
- **Direct play only.** The device profile has no transcoding profiles, `EnableTranscoding` is false and the model has no field for a transcoding address, so the app cannot follow one. What the device cannot decode shows "This format is not supported on this device". Subtitles inside a file are read by Media3, files beside it come from the gateway's subtitle route.
- **Tokens** are sealed with an AES-GCM key of the Android Keystore and stored in DataStore; backups are off. They travel only in the `Authorization` header and only to the server's own origin, never in a URL.
- **Cleartext HTTP is allowed**, because home servers on a local network rarely have a certificate.
- **Glass** blurs what is behind the bottom bar on Android 12 and later; earlier versions draw a solid surface. Material You is not used.
- **Little text.** The interface shows pictures and icons before words: posters have no captions, controls are icons with a spoken label. Keep it that way.

## Build and test

Everything runs on the build server through `scripts/remote-ci.sh`; the toolchain, caches, emulators and build output live below `~/nocturne-android` there (about 10 GB). Run one of these at a time: each run replaces the tree on the server. adb uses its own server port 5039 and its own `HOME`, so a developer's adb is not touched.

```sh
scripts/remote-ci.sh 'scripts/android-env.sh setup'                                  # once: JDK 21, SDK, emulators
scripts/remote-ci.sh 'scripts/android-gradle.sh :core:test :app:testDebugUnitTest'   # JVM tests
scripts/remote-ci.sh 'scripts/android-gradle.sh :app:assembleDebug :app:assembleDebugAndroidTest'
scripts/remote-ci.sh 'cargo build -p nocturne-server --locked'                       # for the end-to-end test
scripts/remote-ci.sh 'scripts/android-e2e.sh phone'                                  # or tv; screenshots land in android-shots/
scripts/remote-ci.sh --pull android-shots/ ~/.cache/nocturne-build/android/shots     # before the next run, which deletes them
```

- The client tests run against answers recorded from a throwaway gateway over the generated demo library (`scripts/android-fixtures.sh`), with ids and keys replaced.
- `scripts/android-e2e.sh` starts a throwaway `nocturne-server` on loopback (ports 18099 and 18100, own directories, no keyring), boots an emulator without a window and drives the app from outside with UiAutomator. The phone runs API 35, the television API 34 (there is no TV image for 35).
- `.github/workflows/android.yml` builds and runs the JVM tests by hand. It never signs or publishes.
- Release: `:app:assembleRelease` writes an **unsigned** APK. No key is known to the build.

To try it: `adb install app-debug.apk`. The debug build has the id `io.github.ifsvivek.nocturne.debug` and lives beside a release.

## Not there yet

Milestone 2: requests (the server's `/api/v1/requests` has its own sign-in on port 8100), watch together (SyncPlay).

Later: scrub previews (trickplay), music and photos, picture-in-picture, casting, downloads, several servers in one Home, other languages than English.
