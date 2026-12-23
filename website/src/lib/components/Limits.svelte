<script>
  import { DIRECT, V2, VERSION, shipped, serverShipped } from "#lib/site.js";
  // From docs/ROADMAP.md and FEATURES.md: what 0.5.x does not do, and where it is still rough. Revisit at every release.
  const missing = [
    shipped("0.6.0")
      ? "A supported AppImage: the GitHub release has only an experimental one (about 107 MB, it bundles its own libraries; use the repositories where you can). Flatpak is not available: it was evaluated, and would not offer VLC from inside its sandbox"
      : "A supported AppImage: the GitHub release has only an experimental one (about 107 MB, it bundles its own libraries; use the repositories where you can). Flatpak is being evaluated",
    ...(shipped("0.6.0") ? [
      "Other external players: VLC and mpv only for now; MPC-HC for the Windows preview and IINA for the macOS preview are not supported yet",
      "Requests for 4K versions, and Seerr's server, profile and folder choices",
    ] : []),
    ...(shipped("0.7.0") ? ["The gateway is Linux only for now: it is not in the Windows and macOS previews"] : []),
    ...(shipped("0.7.5") ? [
      "The server is Linux only for now: it is not in the Windows and macOS previews",
      "No built-in Usenet downloader: Newznab results are found but not grabbed",
      ...(serverShipped("0.8.0") ? [] : ["Several users with their own rights: the server has one administrator account for now"]),
    ] : []),
    ...(DIRECT ? ["Converting files for a device that cannot play them: the server sends every file as it is"] : []),
    ...(serverShipped("0.8.0") && !DIRECT ? [
      "Hardware decoding for transcodes: only encoding can use the graphics card, and that is opt-in",
      "Text subtitles burned into the picture: they are always sent as separate files, which every app tried shows",
      "Converting music: songs play as they are",
    ] : []),
    "X11 sessions: from 0.5, Linux needs Wayland",
    "Servers other than Jellyfin",
    "Book reading and audiobook playback",
    "Admin: HTTPS and proxy editing, access schedules",
    ...(V2 ? [
      "Live TV and DVR, DLNA, being a cast target and Jellyfin plugins: not planned for these versions",
      "Gapless music",
      "On Android: requests and watch together (SyncPlay) in the app, scrub previews, music and photos, picture-in-picture, casting and several servers in one Home",
    ] : ["Live TV, DVR, DLNA, casting and gapless music (planned for a later release)"]),
  ];
  // 0.5.2 rows replace the 0.5 ones they outdate only once VERSION reaches 0.5.2.
  const rough = [
    "HDR in the pop-out window needs an HDR display and mpv 0.42 or newer; it has been tried on a Linux, a Windows and a macOS HDR setup. In the window, HDR is tone-mapped to SDR.",
    ...(shipped("0.5.2") ? [
      "Windows (x64) and macOS (Apple Silicon) are previews on the GitHub release: built on GitHub's machines and tried by the maintainer on a real PC and Mac, but unsigned, so the system warns on first start. The Windows preview brings its own fonts, no longer freezes when playback starts and plays video inside the app window, with the picture making room for the controls bar rather than under it (not yet tried on a real PC); the macOS preview still plays it in mpv's own window, and now updates itself in the app, as the Windows preview does.",
      "In-app updates have been tested against a local server, not yet from a published release, and the update of the macOS preview has not run on a Mac yet. Update now needs PackageKit; without it the banner shows the command.",
    ] : [
      "Windows (x64) and macOS (Apple Silicon) are previews on the GitHub release: built on GitHub's machines and tried by the maintainer on a real PC and Mac, but unsigned, so the system warns on first start. Video plays in mpv's own window there.",
      "Server UI has not been tried with several servers at once. Live TV and the audio and book continue rows are not shown.",
      "In-app updates have been tested against a local server, not yet from a published release. In-app update on macOS is planned; the macOS preview shows Download instead.",
    ]),
    ...(shipped("0.6.0") ? [
      "Seerr requests, the Calendar and the player choice were tried against throwaway servers and a demo library, not against a long-running setup.",
    ] : []),
    ...(shipped("0.7.0") ? [
      "The gateway was tried with a Jellyfin client library and a command-line player, not yet with the official phone and TV apps. Transcoding of local files is not offered, so they must direct play.",
      "A change made directly on a server reaches apps connected to the gateway after a short delay, not at once.",
    ] : []),
    ...(shipped("0.7.5") ? [
      "The torrent engine always uses peer exchange (PEX): the library it is built on has no switch for it.",
      "The library manager was tested end to end with stand-ins for indexers and torrents, not yet against a long-running real setup.",
    ] : []),
    ...(serverShipped("0.8.0") ? [
      ...(DIRECT ? [] : ["Dolby Vision profile 5 files are converted as if they were HDR10, so their colours come out wrong."]),
      V2 ? "The official Jellyfin phone and TV apps were targeted from their public behaviour and the Jellyfin web client they load was replayed in a browser. No native app has been run against the server on a real phone or TV. 11 of the 184 operations real clients use are not served." : "The official phone apps were tried through the Jellyfin web client they load, in a browser, not yet on every phone and TV.",
      "Pictures are public by id, as on a Jellyfin server, and search hints and Next Up of a user with an age limit are not filtered yet.",
    ] : []),
    "Couch mode has not been tried with a real gamepad or on a TV. Remote control was tried through the server, not yet from a phone app.",
    "The .deb and .rpm install from the apt and dnf repositories in clean containers, not yet on a full desktop install. On Ubuntu 24.04, video plays in an external mpv window.",
    "Copies without an IMDb, TMDB or TVDB id are not merged, so the same film can show twice rather than one being hidden by mistake.",
    V2 ? "The local index is held in memory, about 4 KB a file: 584 MiB for 152,000 files. That size was measured with empty test files on a fast disk; a spinning disk or a network share was not." : "The local index is held in memory, which is fine for tens of thousands of files. Larger libraries are untested.",
    ...(V2 ? ["The Android app was tried on emulators for phone and television, not yet on many real devices."] : []),
    "Screen readers get little from the interface yet.",
    "The photo viewer and music have only been tried on a generated demo library.",
  ];
</script>

<section id="limits" class="section rule" aria-labelledby="limits-h">
  <div class="wrap">
    <header class="reveal"><h2 id="limits-h" class="h2">Not in this cut</h2><p class="lede mt-4">{shipped("0.5.0") ? `Early software, version ${VERSION}.` : "Version 0.5 is being finished."} Here is the honest list.</p></header>
    <div class="mt-12 grid gap-12 md:grid-cols-[minmax(0,5fr)_minmax(0,7fr)] md:gap-16">
      <div><h3 class="role">Not implemented</h3><ul class="tick stagger mt-5">{#each missing as m}<li>{m}</li>{/each}</ul></div>
      <div><h3 class="role">Rough edges</h3><ul class="tick stagger mt-5">{#each rough as m}<li>{m}</li>{/each}</ul></div>
    </div>
  </div>
</section>
