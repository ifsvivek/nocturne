# Changelog of the Android app

## [Unreleased]

Not published yet.

## [0.2.0]

- Release build: R8 full mode with obfuscation (the mapping file is kept for crash traces), shrunk resources, English-only resources and no library licence or Kotlin metadata files: the universal APK is 16 percent smaller (3.10 to 2.60 MB).
- One APK per ABI (armeabi-v7a, arm64-v8a, x86, x86_64) next to a universal one, with their own version codes (30 to 34). Signing is done outside the build with `scripts/android-sign.sh`.
- Cleartext HTTP goes through an explicit network security config, system certificates only.
- A `releaseTest` build type runs the end-to-end test against the minified code.
- Libraries, shows, playlists and collections with more than 500 entries are complete.
- A film in several parts plays all of them.
- When the connection breaks during a film, the player keeps trying for a while and then offers to go on at the same place. Elsewhere a notice says that the server cannot be reached, and goes away by itself.
- When Android loses its video decoder during a film, the film goes on by itself.
- The app comes back to the same page, and to the same place in a film, after Android ended it in the background.
- When a server signs an account out, the accounts on other servers stay in reach.
- An address that leads from http to https works; a certificate that is not trusted is named as the reason; IPv6 addresses can be typed without brackets.
- Nothing is sent or received while the app is in the background.
- Television: holding OK or Back acts once, every remote can leave a text field, and Back to the search results returns to the title.
- The licences of all libraries are in `THIRD_PARTY_NOTICES.md`.

## [0.1.0]

First version, not published.

- One app for phones, tablets and Android TV, with its own layout and D-pad focus on a television.
- Add a NOCTURNE server by address (scheme and port are found by trying) or from the list of servers that announce themselves on the network. Sign in with a password or with Quick Connect; several servers and accounts, one in use at a time. Tokens are encrypted with a key of the Android Keystore.
- Home with a featured title, Continue watching, Next up and the latest titles of each library; libraries with sorting and filters; pages with versions, seasons and episodes, chapters, cast, trailers and extras, and similar titles; search; playlists.
- Direct play with Media3: resume, audio and subtitle choice, subtitle files, skip intro and credits, the next episode by itself, double tap to seek, swipes for brightness and volume. A file the device cannot decode says "This format is not supported on this device"; nothing is ever transcoded.
- Watched marks, favourites and the position are kept on the server, and screens refresh when something changes there.
- Settings: Dark, Light or System, eight accents, glass, preferred languages, and approving the Quick Connect code of another device.
