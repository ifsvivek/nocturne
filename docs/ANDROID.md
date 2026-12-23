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
- **Lists are read page by page**, because the gateway sends 500 entries at most whatever is asked for (`paged` in `Client.kt`).
- **Addresses.** An address that redirects from http to https is stored as the https one, https is never left for http, and a certificate that Android does not trust is refused; there is no switch to accept one.
- **State.** The open pages, the place in a film and whether it ran survive the end of the process. In the background there is no connection to the server. Back on screen, or when the network returns, the pages load again.
- **Tokens** are sealed with an AES-GCM key of the Android Keystore and stored in DataStore; backups are off. They travel only in the `Authorization` header and only to the server's own origin, never in a URL.
- **Cleartext HTTP is allowed** (`res/xml/network_security.xml`), because home servers on a local network rarely have a certificate. Android cannot say "every private address": a `domain-config` matches names or one exact IP, never a range, so the base config permits cleartext for all hosts. The risk is that a typed `http://` address to a public host travels unencrypted; the app limits it by trying `https` first for an address typed without a scheme and never downgrading a typed `https://`. Only system certificates are trusted.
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
- `scripts/android-e2e.sh` starts a throwaway `nocturne-server` on loopback (ports 18099 and 18100, own directories, no keyring), boots an emulator without a window (the adb key is created before the first boot, otherwise the television image, a user build, asks "Allow USB debugging?") and drives the app from outside with UiAutomator. The phone runs API 35, the television API 34 (there is no TV image for 35).
- `android/qa` and `scripts/android-qa.sh` are the thorough pass: some 50 flows on phone, tablet and television against the minified release, with a failing network, random input and measurements. What it found and how to repeat it: [ANDROID_TESTING.md](ANDROID_TESTING.md).
- `.github/workflows/android.yml` builds, runs the JVM tests, lint (every warning is an error; `android/app/lint.xml` has the exceptions with their reasons) and the licence check by hand. It never signs or publishes.
- `-Pnocturne.testBuildType=releaseTest` plus `NOCTURNE_E2E_VARIANT=releaseTest scripts/android-e2e.sh phone|tv` runs the same end-to-end flows against the minified code (see Release below). The JVM tests are `:core:test :app:testDebugUnitTest`.
- `scripts/remote-ci.sh scripts/test-android-sign.sh` checks `scripts/android-sign.sh` with a throwaway key.

To try it: `adb install app-debug.apk`. The debug build has the id `io.github.ifsvivek.nocturne.debug` and lives beside a release.

## Release

`scripts/remote-ci.sh 'scripts/android-gradle.sh :app:assembleRelease'` builds R8-minified (full mode, names obfuscated) and resource-shrunk APKs, **unsigned**: a universal one and one per ABI, in `app/outputs/apk/release/` of the build output. `app/outputs/mapping/release/mapping.txt` decodes crash traces (`retrace`); keep it with every published version. The app has no key: signing is the maintainer's, on their own machine.

- **Version codes**: `versionCode = 3 * 10 + abi` (the base, 3 for 0.2.0, is `BASE_VERSION_CODE` in `android/app/build.gradle.kts`; 2 was a build of 0.2.0 that was never published): universal 30, armeabi-v7a 31, arm64-v8a 32, x86 33, x86_64 34. They differ so the APKs of one release coexist on a release page and in F-Droid, and a device that runs several ABIs takes the most specific (highest). Raise the base for the next release (4 gives 40 to 44).
- **Signing**: copy the APKs from the build server (`scripts/remote-ci.sh --pull`), then on the maintainer's machine `NOCTURNE_ANDROID_SIGNING_PROPS=<file outside the repo> scripts/android-sign.sh <unsigned dir> <out dir>`. The properties file has `storeFile`, `storePassword`, `keyAlias`, `keyPassword`; the script refuses a file inside the repository, passes the passwords only through the environment, zipaligns (4 bytes, 16 KiB pages for native libraries), signs with v2 and v3 (minSdk 26 needs no v1), verifies, prints the certificate SHA-256, and writes `nocturne-android-<version>-<abi>.apk` and `SHA256SUMS`. A build that finds `NOCTURNE_ANDROID_KEYSTORE`, `..._KEYSTORE_PASSWORD`, `..._KEY_ALIAS` and `..._KEY_PASSWORD` in the environment or as Gradle properties signs by itself; without them the output stays unsigned. Never put the key on the build server.
- **Testing the minified code**: R8 breaks things silently, so the `releaseTest` build type is the release code under the throwaway debug key (id `io.github.ifsvivek.nocturne.releasetest`); the end-to-end test runs against it as above. It differs from the release in three ways: another id and key, no `kotlin.**`, `kotlinx.coroutines.**`, `androidx.tracing.**` shrinking, and the client classes the test calls by name are kept (`proguard-releasetest.pro`), because the test APK borrows those classes from the app. Everything else, including the serialization models the screens use, is shrunk and renamed as in the release; `scripts/android-smoke.sh` covers the real APK. The APKs of other ABIs than the emulator's can only be inspected (`aapt2 dump badging`), not run.
- **Permissions**: `INTERNET` and `ACCESS_NETWORK_STATE`, nothing else (no location, contacts, wake lock or foreground service; the package also lists `DYNAMIC_RECEIVER_NOT_EXPORTED_PERMISSION`, which androidx.core defines for the app itself and nobody else can hold). Only the launcher's activity is open to other apps. `scripts/android-inspect.sh` checks this, the absence of tracking libraries and the sizes; `allowBackup` is false and the data extraction rules exclude everything. A release is not debuggable.
- **Smoke test of the real APK**: `scripts/android-smoke.sh <signed APK>` installs it on the phone emulator and drives sign-in, Home, 6 seconds of playback, a library and a detail page with plain adb input (no instrumentation), and fails on any crash.
- **Size** (bytes, unsigned; the 0.1.0 release was 3,096,779): universal 2,620,614, arm64-v8a 2,522,678, armeabi-v7a 2,519,986, x86_64 2,521,784, x86 2,520,702 (x86 is only for the television emulator image and tests). R8 and resource shrinking were already on. English-only resources (`androidResources.localeFilters`; the libraries bring dozens of translated string tables) and excluding Kotlin metadata, licence and version files of the libraries took the universal APK from 3,096,779 to 2,604,494 bytes at the time. Native code is only two tiny library files (the Compose path library and DataStore's counter, 60 KB over four ABIs), so the ABI split saves about 100 KB per APK; the rest is Compose (1.3 MB of dex), Media3 and OkHttp. Larger savings need code changes, not settings: a Media3 extractor list limited to MP4, Matroska and TS, or an own player view instead of `PlayerView` (it brings RecyclerView).
- **F-Droid**: no Google Play services, no proprietary library, no analytics, and `dependenciesInfo` is off so no dependency blob encrypted for Google is in the APK. All dependencies come from Google's Maven and Maven Central at pinned versions (`android/gradle/libs.versions.toml`). For a reproducible build keep the toolchain fixed (JDK 21, Gradle 8.14.3 from the wrapper, AGP 8.13.2, build-tools 35.0.0 as in `scripts/android-env.sh`), build from a clean checkout and compare the unsigned APKs; F-Droid's `Binaries:` mechanism can then copy the maintainer's signature onto its own build. Metadata (`io.github.ifsvivek.nocturne`, GPL-3.0-or-later, `AutoUpdateMode`/`UpdateCheckMode: Tags`) belongs in the F-Droid data repository, not here.

## Not there yet

Milestone 2: requests (the server's `/api/v1/requests` has its own sign-in on port 8100), watch together (SyncPlay).

Later: scrub previews (trickplay), music and photos, picture-in-picture, casting, downloads, several servers in one Home, other languages than English.
