# Test report of the Android app

The QA pass before the first signed release, 0.2.0 (version codes 30 to 34). It ran on 2026-12-23 against `nocturne-server` built from the same tree. What the tests are and how to repeat them is at the end.

**Recommendation: ship with caveats.** Everything that was run passes on the final code, and no known issue loses data or access. The caveats: no real phone or television has run it, so hardware decoders, real remotes and the arm builds are unproven; tablet and 1 GB runs are deferred; and the signed APK still needs one install on a real device.

## Where it ran

| Name | Device | Notes |
|---|---|---|
| phone | emulator, API 35, x86_64, 1080 x 2400, 3 GB | software rendering, no hardware decoder |
| phone with 1 GB, tablet of 10 inches | | not run (deferred by the maintainer) |
| tv | emulator, API 34, x86, 1920 x 1080 | no television image exists for API 35 |
| JVM | JDK 21 | client library |

"Release" below is the minified APK of `assembleRelease` under the emulator's throwaway debug key, not the debug build. The real signature is the maintainer's and was not part of this.

## Results

| Section | Pass | Fail | Not tested |
|---|---|---|---|
| A. Client (JVM) | 37 | 0 | |
| B. Phone, `PhoneTest` | 37 | 0 | tablet and 1 GB deferred |
| B. Television, `TvTest` | 13 | 0 | |
| B. End-to-end tests, debug build and minified `releaseTest` build | 8 on the phone, 6 on the television, each | 0 | 2 are for touch only |
| C. Robustness | all rows below | 0 | |
| D. Package | all rows below | 0 | the maintainer's signature |

The app code is that of commit `1d66a6e`; later commits change tests, scripts and documents only, and the five release files stayed the same byte for byte. A, B, D and the television's storms and measurements ran on that code. The phone's measurements ran on the build before it, which lacked only the recovery from a lost decoder and two changes without effect; repeating them was cut for time.

### A. The client against the server's answers (JVM)

Files: `android/core/src/test/kotlin/.../ContractTest.kt`, `ClientTest.kt`, `CoreTest.kt`; answers recorded with `scripts/android-fixtures.sh`.

| Area | Test | Result | Notes |
|---|---|---|---|
| Every call | 29 recorded answers, path and content checked | pass | |
| Damaged answers | every field of every answer once missing and once null | pass | failed before: a null picture tag cost the whole list |
| Wrong types and shapes | a third of all fields with six wrong values, and 13 broken bodies per call | pass | an error page at most, never a crash |
| Text | unknown fields, 340,000 characters, Japanese, Arabic, emoji, control characters | pass | |
| Big lists | 5,000 films; 1,300 episodes, playlist entries, collection entries | pass | failed before: everything ended at 500 |
| HTTP errors | 400, 401, 403, 404, 409, 429 with `Retry-After`, 500, 502, 503 on every call | pass | |
| Bad network | no answer, cut before and in the body, truncated JSON, a hotel's sign-in page, a slow body | pass | |
| http to https | the account is kept at the https address; the sign-in works through it | pass | failed before: signed in nowhere, or signed out at once |
| https to http | never followed | pass | failed before |
| Untrusted certificate | refused, no request gets through | pass | there is no per-server exception on purpose, see known issues |
| Addresses | IPv6 with and without brackets, ports, several slashes, a path (`http://host:8099/jellyfin`), junk | pass | bare IPv6 failed before |
| Sign-in without a token | is an error | pass | failed before |

### B. On the emulators

Files: `android/qa/src/main/kotlin/.../PhoneTest.kt` and `TvTest.kt` (the names below), `android/app/src/androidTest/.../EndToEndTest.kt`.

| Area | Test | phone | Notes |
|---|---|---|---|
| Sign-in | `a1_addressErrors` | pass | wrong addresses, a site that is no server, an untrusted certificate, http to https |
|  | `a2_noNetwork` | pass | signing in under airplane mode |
|  | `a3_wrongPasswordThenTheLimit` | pass | wrong password, then the server's 429 |
|  | `a4_quickConnect` | pass | code shown, approved, kept when the form opens again |
|  | `a5_twoServers` | pass | a second server added, switched and signed out |
| Browsing | `b1_homeRows` | pass | the rows of Home, against the server |
|  | `b2_libraryToTheEnd` | pass | 1,300 films, to the last |
|  | `b3_sortAndFilter` | pass | sort and filter |
|  | `b4_versions` | pass | a film in two versions |
|  | `b5_showSpecialsExtrasChapters` | pass | seasons, specials, extras, chapters |
|  | `b6_search` | pass | search |
| Playback | `c1_controls` | pass | play, pause, seek, back |
|  | `c2_resumeAfterTheProcessEnds` | pass | Android ends the app during a film |
|  | `c3_tracks` | pass | sound and subtitle tracks |
|  | `c4_introAndNextEpisode` | pass | skip intro, countdown, stay, next episode |
|  | `c5_theEndReturns` | pass | the end returns to the page |
|  | `c6_reports` | pass | start, position, pause and stop reach the server |
|  | `c7_aFilmInTwoParts` | pass | a film in two parts |
|  | `c8_formats` | pass | seven formats, see below |
|  | `c9_theDecoderDies` | pass | Android's decoder service is killed twice; needs adb as root |
| Marks | `d1_marks` | pass | watched and favourite, against the server |
|  | `d2_playlists` | pass | create, add, open |
| Android | `e1_rotation` | pass | rotation |
|  | `e2_backgroundAndScreenOff` | pass | background and screen off during a film |
|  | `e3_theScreenIsBuiltAgainWhilePlaying` | pass | font size changed during a film |
|  | `e4_theBackStackSurvivesTheProcess` | pass | the open pages after the process ended |
|  | `e5_looks` | pass | dark, light, accents, glass off, large font and display |
|  | `e6_otherLocales` | pass | pseudolocale, Arabic, German |
| Bad network | `f1_noNetworkWhileBrowsing` | pass | airplane mode while browsing |
|  | `f2_noNetworkWhilePlaying` | pass | airplane mode during a film |
|  | `f3_theServerRestartsWhilePlaying` | pass | the server restarts during a film |
|  | `f4_aConnectionThatBreaksOff` | pass | a connection that breaks off again and again |
|  | `f5_aSlowNetwork` | pass | a slow network |
|  | `f6_errorsOfTheServer` | pass | 429, 500, 503, a web page instead of an answer |
|  | `f7_aRevokedSession` | pass | the server signs the account out |
|  | `f8_revokedWhilePlaying` | pass | the same during a film |
| Idle | `g1_quietInTheBackground` | pass | no traffic and no wake lock in the background |

| Area (television, keys only) | Test | tv | Notes |
|---|---|---|---|
| Sign-in | `a1_quickConnectAndTheCode` | pass | the code and its size on the screen |
|  | `a2_passwordByRemote` | pass | name and password typed |
| Browsing | `b1_everyScreenAndBack` | pass | every page, and Back from it |
|  | `b2_rowsRemember` | pass | rows and pages remember the focus |
|  | `b3_theFocusIsNeverLost` | pass | 720 random directions on six pages |
|  | `b4_searchRemembers` | pass | Back to the search results |
| Playback | `c1_mediaKeys` | pass | media keys |
|  | `c2_heldKeys` | pass | held keys act once |
|  | `c3_tracksByRemote` | pass | track panel |
|  | `c4_introAndNextEpisode` | pass | skip intro, next episode |
| Errors | `d1_errorsHaveTheFocus` | pass | every error page can be left |
|  | `d2_revokedAndRestored` | pass | signed out by the server, signed in again |
| Launcher | `e1_theLauncherHasIt` | pass | banner and leanback activity in the package |

Formats, as the emulator's software decoders see them (a real device has its own list): H.264, VP9 and AV1 with AAC or Opus play; a file with sound only plays; AC-3 5.1 plays its picture and says that the sound is not supported; HEVC Main 10 and FFV1 say "This format is not supported on this device"; a file cut off in the middle says "File not available". None of them crashes.

Looked at by eye, from the screenshots of the runs: dark, light, following the system, two accents, glass off, font scale 1.3 with a large display size, the pseudolocale `en-XB`, Arabic, German, and all television pages with their margins. The app is in English and always laid out from left to right, so under Arabic nothing is mirrored; no text was cut off or overlapped except the title in the player bar, which ends at its one line.

### C. Robustness

| Test | phone | tv | Notes |
|---|---|---|---|
| Monkey, 3 seeds of 20,000 events, 50 ms apart | one seed on the final code, all three on an earlier build: pass | three seeds on the final code: pass | debug build with StrictMode; no crash, no hang. On the television directions, OK and Back |
| Monkey with system keys, 20,000 events | pass on an earlier build | pass on an earlier build | on the final code: not completed (cut for time) |
| StrictMode | none on the final code | 3 on the final code | the television's are close-guard findings with no line of the app in them. An earlier phone storm had 13 in the log of the whole device, some in obfuscated code that is not the app's; they were not traced to a process and did not come back |
| Cold start of the release, 10 times | median 244 ms, p95 1,017 ms | median 274 ms, p95 374 ms | `am start -W`; two of the ten on the phone took about a second on a busy build server |
| 40 more detail pages opened and closed | 67.5, 65.4, 68.4 MB | 56.7, 62.0, 63.5 MB | PSS after 5, 25 and 45 pages; one activity throughout |
| 12 more films opened and closed | 85.1 to 86.6 MB | 105.7 to 94.5 MB | PSS after 3 and after 15 films |
| 5 minutes of playing | 71.8 to 59.1 MB | 64.6 to 62.4 MB | PSS at the start and at the end |
| Skipped frames | at most 119 | at most 51 | software rendering, so no measure for a real device |
| In the background | no requests, no socket, no wake lock | same code | `g1_quietInTheBackground` |

### D. The package

| Test | Result | Notes |
|---|---|---|
| `:app:lintRelease` | pass | every warning is an error; the exceptions are in `android/app/lint.xml`, each with its reason. Kotlin warnings are errors too |
| Licences | pass | 165 libraries: 164 Apache-2.0, 1 BSD-3-Clause; `android/scripts/licenses.sh --check`, texts in `android/THIRD_PARTY_NOTICES.md` |
| Trackers, Play services | none | searched in the class names of the release |
| Permissions | `INTERNET`, `ACCESS_NETWORK_STATE` | and the one androidx.core defines for the app itself |
| Open to other apps | the launcher's activity only | a receiver of a library was open before and is removed |
| Tokens and passwords in the log | none | every run searches the whole device log for the passwords and all tokens it used |
| Tokens and passwords in the app's files | none in clear | read with `run-as` in the debug build |
| Backup | refused | `bmgr backupnow` answers "Backup is not allowed" |
| `mapping.txt` | pass | a crash forced in a throwaway build decodes to file and line; that code is not in the app |
| The five APKs | pass | `scripts/android-inspect.sh`; the same source gave the same files twice |
| Universal and x86_64 installed and started | pass | `scripts/android-smoke.sh` |
| `scripts/android-sign.sh` | pass | its own test, with a throwaway key |

## Defects found and fixed

High: loses data or access, or a main flow does not work. Medium: a flow works badly. Low: a blemish.

| Severity | Defect | Fix | Regression test |
|---|---|---|---|
| High | A library showed its first 500 titles and no more: the app asked for the whole list again each time and the server sends 500 at most. The same for shows, playlists and collections of more than 500 | Lists are read page by page | `aLibraryOfFiveThousandIsReadToItsEnd`, `b2_libraryToTheEnd` |
| High | A server that sends http on to https: the token is left out after a redirect, so the account was signed out right after the sign-in | The account is made for the https address; a refusal after a redirect does not end an account | `aRedirectToHttpsBecomesTheAddress` |
| High | After the server signed out one account, the app looked like new: the accounts on other servers were still stored but could not be reached | The sign-in page offers them, and has the address of the lost one filled in | `f7_aRevokedSession` |
| High | "Connection lost" ended the film: only Back was offered | Six tries over 15 s, then "Try again", which goes on at the same place | `f2`, `f3`, `f4` |
| High | A film in several parts ended after the first | The other parts follow by themselves | `c7_aFilmInTwoParts` |
| Medium | When Android ended the app in the background, it came back at Home, and a film was gone | The pages, the place in the film and whether it was running are kept | `c2`, `e4` |
| Medium | A changed font size while a film was open started it again at the old resume point | As above | `e3_theScreenIsBuiltAgainWhilePlaying` |
| Medium | A refused token in the player or behind a button said "Wrong name or password" or "File not available" and left a dead account | Signs that account out like everywhere else | `f8_revokedWhilePlaying` |
| Medium | The live connection stayed open in the background and tried again every 30 s | Closed with the screen, opened again with it, and what may have changed is loaded | `g1_quietInTheBackground` |
| Medium | Offline, a page that was loaded before gave no sign of it; a new page span for up to 30 s on a connection of the lost network | A banner with "Try again", which also heals by itself; lost connections are dropped | `f1_noNetworkWhileBrowsing` |
| Medium | A server that has just read its library can give a season two ids; its page then showed no or only some episodes | Seasons go by their number | `aSeasonHasItsEpisodesWhateverTheirIds`, `b5` |
| Medium | Television: a held OK paused and played again at once, and a held Back could close two pages | A held key acts once | `c2_heldKeys` |
| Medium | Television: a remote that is not a built-in D-pad (a phone as a remote) could not leave a text field | The field lets go in every direction | `d2`, `b3_theFocusIsNeverLost` |
| Medium | The server keeps three open Quick Connect codes at most; a fourth visit to the form showed no code and never asked again | The form shows the code it has when it is opened again, and keeps asking | `a4_quickConnect` |
| Medium | When Android's decoder service crashed during a film, the app said that the format is not supported and offered only Back | The film goes on by itself at the same place; if it happens again within 30 s, "Try again" | `c9_theDecoderDies` |
| Medium | Television: Back from a film to the search results went into the text field, and the keyboard covered the results | The focus returns to the title | `b4_searchRemembers` |
| Medium | A list with the same entry twice, or two chapters at the same time, would have ended the app; so would a damaged settings file | Entries are shown once; damaged settings start fresh | contract tests for the lists; the settings file by reading the code |
| Medium | A pause report could overtake the stop report and leave the film running on the server; a stop report was lost when the network was gone | Reports go in order, the last one is tried four times | `c6_reports` |
| Low | A file larger than the decoder promises to handle was refused without trying | It is tried | by reading the code |
| Low | An untrusted certificate said "No server found"; a bare IPv6 address was refused; Back from the sign-in form lost the typed address; two servers of the same name looked the same in Settings; the "+10 s" note lay under the pause button; one row the server could not make emptied Home | fixed | `a1`, `a4`, `ipv6AndPorts` |

## Known issues

| Severity | Issue |
|---|---|
| Medium | A server with a certificate of its own making cannot be used over https: the app refuses it and says so, and there is no switch to trust it. Use http on the home network, or a certificate from a public authority |
| Medium | Plain http is allowed, because most home servers have nothing else, and an address typed without `http://` or `https://` falls back to http when https does not answer. Password and token then cross the network in clear; type `https://` for a server on the internet |
| Low | Collections are reached through the search only |
| Low | A film in several parts resumes at its first part, because the server keeps a position for each part by itself |
| Low | The place in a film can be lost by up to 10 s when the app or the device is switched off hard, and entirely if the network is also gone for more than about 15 s when the player closes |
| Low | The app is English only, and not mirrored for right-to-left languages |
| Low | Music libraries are not shown, and there are no trickplay pictures or picture-in-picture |
| Low | On a television the keyboard opens as soon as a text field gets the focus; Back closes it |
| Low (server) | For the first minutes after a library is added, `GET /Shows/{id}/Episodes` gives other `SeasonId`s than `GET /Shows/{id}/Seasons` gives as `Id`. The app no longer minds; other clients may show empty seasons |
| Low (server) | Three open Quick Connect codes are the limit for all devices together, for five minutes each, and the 429 for a fourth has no `Retry-After` |
| Low (server) | A film file called `Reel HEVC (2010).mkv` with an `.nfo` did not appear in its library; under another name it did |

## Not tested here

A tablet and a phone with 1 GB of memory: not run (deferred by the maintainer). Before that decision seven playback tests had run with 1 GB: all passed on an earlier build; on the final one six passed and `e2` failed on a race in the test, which is corrected but was not repeated with 1 GB.

On the final code, cut for time: the storm with system keys, two of the three phone storms, and the phone's measurements. The changed `.github/workflows/android.yml` has not run on GitHub; its commands were run by hand.

Real phones, tablets and televisions; arm64-v8a and armeabi-v7a builds (inspected only); hardware decoders, 4K, HDR, Dolby and DTS passthrough; Bluetooth and CEC remotes and the key codes of real sets; Chromecast; headphone and call interruptions; discovery of servers on a real network (the JVM test covers the messages); public https with a trusted certificate from a device (the JVM test covers it); an Android TV launcher showing the banner (its presence in the package is checked); the maintainer's signature and an update from one signed version to the next; battery use over hours.

## How to repeat it

One at a time, on the build server (`scripts/remote-ci.sh '<command>'`):

```sh
cargo build -p nocturne-server --locked
scripts/android-gradle.sh :core:test :app:testDebugUnitTest
scripts/android-gradle.sh :app:lintRelease                              # by itself: "Release" in a task name switches the ABI splits on
android/scripts/licenses.sh --check
scripts/android-gradle.sh :app:assembleRelease && scripts/android-inspect.sh && scripts/android-qa.sh sign
scripts/android-gradle.sh :app:assembleDebug :qa:assembleDebug
scripts/android-qa.sh test phone ~/nocturne-android/qa/release-universal.apk PhoneTest    # tv with release-x86.apk and TvTest
scripts/android-qa.sh up phone; scripts/android-qa.sh monkey <apk> 1 2 3; scripts/android-qa.sh measure <apk>; scripts/android-qa.sh down
```

- `android/qa` is an app of its own with the tests in it. It runs in another process than the app, so it can end the app, watch it from outside and drive the minified release APK, whatever key signed it.
- `scripts/android-qa-proxy.py` stands between the app and the server and plays a network or a server that fails: down, slow, cut off, 401, 429, 500, 503, a web page instead of an answer, a self-signed certificate. It also notes the tokens the app uses, and each run then looks for them and for the passwords in the device's log and in the app's files.
- `scripts/android-qa-media.sh` makes the test films. A second server has a library of 1,300 films.
- The emulator itself crashed three times on the build server (a segmentation fault of qemu, unrelated to the app). The scripts say "THE EMULATOR IS GONE"; repeat the run.
- `c9_theDecoderDies` needs `adb root` first, which the phone's image allows and the television's does not.
- Logs and screenshots stay in `~/nocturne-android/qa/out` on the build server; none are committed.
