<script>
  import Next from "./Next.svelte";
  import { DIRECT, V2, shipped, serverShipped } from "#lib/site.js";
  // 0.5.2 answers replace the 0.5 ones only once VERSION reaches 0.5.2 (no mark ahead of time).
  const v052 = shipped("0.5.2");
  const v060 = shipped("0.6.0");
  const v070 = shipped("0.7.0");
  const v075 = shipped("0.7.5");
  const v076 = shipped("0.7.6");
  const s080 = serverShipped("0.8.0");
  // [question, answer, version that ships it (marked until VERSION reaches it)]
  const flatpak = shipped("0.6.0") ? "Flatpak is not available yet" : "Flatpak is being evaluated";
  const items = [
    s080
      ? ["Do I need a Jellyfin server?", `No. The app works with local folders alone, and the NOCTURNE server is a media server of its own: it scans your folders, fetches artwork${DIRECT ? "" : ", converts what a device cannot play"} and serves the Jellyfin phone and TV apps. If you already run Jellyfin, NOCTURNE works with it, with one server or several.`]
      : ["Do I need a Jellyfin server?", "No. NOCTURNE works with local folders alone, with one or several Jellyfin servers, or with both. The first run asks which, and Settings, Sources changes it later.", "0.3.0"],
    ["Can I use several servers?", "Yes, each with its own account. Their libraries join one catalog, a source filter shows one at a time, and when one server is offline the others keep working.", "0.3.0"],
    ["What if the same film is on two sources?", "It shows once. Copies are merged only when they share an IMDb, TMDB or TVDB id, and the others are listed as alternate sources on the detail page. Titles that merely look alike stay separate.", "0.3.0"],
    ["Does it change my files?", "Never. Local folders are read in place: nothing is renamed, moved, modified or deleted. The index, resume points and your edits live in NOCTURNE's own data folder.", "0.3.0"],
    ["Is this an official Jellyfin app?", "No. NOCTURNE is an independent, unofficial project. It is not affiliated with, endorsed by or sponsored by the Jellyfin project, and uses the name only to say which server it works with."],
    ["Which systems does it run on?", "Linux: signed repositories for Arch, Debian 13 and Ubuntu 24.04 or newer, and Fedora, and a tarball. Windows (x64) and macOS (Apple Silicon) have preview builds on the GitHub release, unsigned, tried on a real PC and Mac, " + (v052 ? "with video inside the app window in the Windows preview and in mpv's own window in the macOS preview" : "with video in mpv's own window") + "; there is an experimental AppImage on the GitHub release, and " + flatpak + ". Linux needs a Wayland session: X11 sessions are not supported." + (V2 ? " The server runs on Linux. For Android phones, tablets and Android TV there is a separate app, for Android 8.0 and later." : ""), "0.4.0"],
    ["What needs permission to change my servers?", "Playback progress sync, watched and favourite flags, your own password, your home sections on a server and every admin action. All of them sit behind one setting, Allow NOCTURNE to change data on the server, which is off by default."],
    ["Where are my credentials stored?", "Server sign-in tokens go into the system keyring (Secret Service), never into a file. Settings and remembered servers (URLs only) are plain files under your config directory. Without a running Secret Service, NOCTURNE cannot remember a sign-in."],
    ["Does it send data anywhere?", "Only to the servers you add and to the online services you turn on (details, subtitles, Trakt)" + (v052 ? ", in version 0.7.8 and older the addresses a theme you added loads its files from" : "") + ", plus one daily request to this site asking for the newest version, which Settings, Updates turns off. There is no telemetry, usage statistics or crash reporting.", "0.4.0"],
    ...(v052 ? [
      ["How does it update?", "Installed from a repository, with your system's updates: NOCTURNE shows the pacman, apt or dnf command when a new version is out, and where PackageKit runs (most desktops), Update now updates only NOCTURNE after your desktop's usual password prompt. A per-user install updates itself in the app after checking the download's signature."],
    ] : [
      ["How does it update?", "Installed from a repository, with your system's updates; NOCTURNE shows the pacman, apt or dnf command when a new version is out. A per-user install updates itself in the app after checking the download's signature.", "0.5.0"],
    ]),
    ...(v060 ? [
      ["Can I request movies?", "Yes, if you run a Seerr server (Jellyseerr and Overseerr work too). Sign in to it in Settings, turn on Allow requests, and a title that is not in your library gets a Request button. The request goes to the Seerr server, not to a media server, and what happens next is up to Seerr. 4K requests are not offered yet."],
      ["Can I use VLC?", "Yes. If VLC is installed, Settings offers it as the player, next to the in-window player and an mpv window. NOCTURNE controls VLC over a local, password-protected interface, so your place, progress sync, Trakt and Stop keep working. VLC's own menus handle subtitles and audio."],
    ] : []),
    ...(v070 ? [
      ["Can my phone or TV app use NOCTURNE?", "It may. Switch on the gateway in Settings, Gateway and NOCTURNE answers as a Jellyfin server of its own, with all your servers and local folders as one library. Add that address in a Jellyfin app and sign in as nocturne or with Quick Connect. By default it listens on this computer only; the local network is opt-in. The project has not yet tried the official phone and TV apps, so expect rough edges."],
      ["Can NOCTURNE send requests to Radarr or Sonarr?", "Yes, if you connect your own in Settings, Requests and turn on adding requests there. Each request asks first, goes to the service you chose and shows its status afterwards. Without Seerr, requests can also stay in a list on your computer that marks a title Available once a source has it."],
    ] : []),
    ...(v075 ? [
      ["Is there a web interface?", "Yes, for the server. nocturne-server has a dashboard on port 8100 for the library, downloads, requests, storage, servers and settings. Watching stays in the app, or in a Jellyfin app or the Jellyfin web client through the gateway."],
      ["Can it download?", "Yes, with the server's downloads switched on, which they are not by default. Its built-in torrent engine fetches what the library manager chose and imports it into your library folders. Usenet results are found but not downloaded yet."],
      ["Which indexers does it use?", "Only the ones you add: any Torznab or Newznab address, such as the ones Prowlarr or Jackett give you. NOCTURNE ships no indexers, trackers or site definitions, and keeps your indexer keys in the keyring."],
      ["Does my phone app still work?", "Yes. A Jellyfin app keeps talking to your Jellyfin server as before, and with the server's gateway on it can also use NOCTURNE's address on port 8099, which shows every server and folder as one library. The Jellyfin web client works through it too."],
      ["How do I run it on a NAS?", "Install only the nocturne-server package (pacman, apt or dnf) on a Linux NAS or home server, run nocturne-server install, and open the printed link with its setup code. To reach the dashboard from other computers, allow the local network in its settings. NAS systems that are not a regular Linux distribution are not supported yet."],
    ] : []),
    ...(s080 ? [
      ["Can my kids have their own accounts?", "Yes. Add them on the server's Users page or send an invite, give them the Restricted / Kids role, choose the libraries they see and the highest age rating, and they sign in with their own name. Their watched list is their own, and titles above their limit do not show in any app."],
      ["Will my phone app work without Jellyfin?", "Yes. The official Jellyfin apps load the Jellyfin web client from the server they are given, and the NOCTURNE server serves it from your distribution's jellyfin-web package or a copy it downloads when you press the button on its Gateway page. Then add the server's address in the app and sign in with your own account."],
      ["Does it convert files my TV can't play?", DIRECT ? "No. NOCTURNE plays directly only: every device gets the file as it is, and one that cannot decode it cannot play it. The app plays what mpv plays, which is nearly everything." : "Yes, when ffmpeg is installed. The server asks each device what it plays and converts only what it must: another video codec, HDR to SDR, a different audio track or picture subtitles burned in. Hardware encoding is off until you switch it on."],
    ] : []),
    ...(v076 && !s080 ? [
      ["Do the Jellyfin phone apps work without a Jellyfin server?", "Yes, once the server has the Jellyfin web client, which the phone apps load from the address they are given. Install your distribution's jellyfin-web package (it is an optional dependency of nocturne-server), or press Download jellyfin-web on the dashboard's Gateway page. With a Jellyfin server among your sources, its web client is used when there is no local copy."],
    ] : []),
    ...(V2 ? [
      ["Does it replace Jellyfin?", "It can, for what most households use: it scans your folders, fetches artwork, serves the Jellyfin apps and keeps users, playlists and watched state. It does not do everything Jellyfin does: no transcoding, no Live TV, no plugins, no DLNA. If you need those, keep Jellyfin and add it to NOCTURNE as a source."],
      ["Do the official Jellyfin apps work?", "They are meant to. The server answers 173 of the 184 operations that real Jellyfin clients use, checked by a test against Jellyfin's published API, and the Jellyfin web client was replayed in a browser. No native phone or TV app has been run against it on a real device yet, so expect rough edges and tell us about them."],
      ["Why direct play only?", "Converting video needs a lot of processor or graphics power and can lose quality. NOCTURNE sends the file as it is: nothing to tune, nothing lost. The price is that the device must decode the file. If it cannot, re-encode the file once, or watch in the desktop app."],
      ["Is it free?", "Yes. GPL-3.0-or-later, with no account, no ads and no telemetry. The online services you may turn on (TMDB, OpenSubtitles) use your own keys."],
      ["Is there an Android app?", "Yes. One APK for phones, tablets and Android TV, for a NOCTURNE server. It is a first release, tried on emulators and not yet on many real devices. Requests, watch together, scrub previews, music, picture-in-picture and casting come later. Download it from the Android part of the Features page; on the server, set the gateway to Home network (HTTP) so the phone can reach it."],
    ] : []),
    ["Does it work with other media servers?", "Not yet. Jellyfin is the first server type; local folders need no server at all."],
  ];
</script>

<!-- Native disclosure: the questions read as a list, find-in-page still opens an answer, no script. -->
<section id="faq" class="section rule" aria-labelledby="faq-h">
  <div class="wrap faq">
    <h2 id="faq-h" class="display-2 reveal">Questions, answered.</h2>
    <div class="reveal">
      {#each items as [q, a, v]}
        <details><summary>{q}</summary><p>{a}{#if v} <Next {v} />{/if}</p></details>
      {/each}
    </div>
  </div>
</section>
