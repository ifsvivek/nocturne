<script>
  // Scenes 17 and 18: what app 2.0.0 and server 1.0.0 brought. Short cards, one line each; facts from CHANGELOG.md, crates/server/CHANGELOG.md and docs/COMPATIBILITY.md.
  const app = [
    ["One built-in look", "Mode: System, Light or Dark. Eight accent colours. Glass on or off. Changes show in the open window."],
    ["A new mark", "A moon cut into an N by a beam of red light, on black with one red accent."],
    ["Direct play only", "The file as it is. No transcoding, no quality menu, no burned-in subtitles. A format the device cannot decode shows a message."],
    ["My stuff", "One menu for Collections, Playlists, Favourites, the Calendar and your smart collections."],
    ["Search with chips", "Narrow the results by type, genre and decade."],
    ["Live refresh", "Home and the open page update in place when a server's library or watched state changes. The header shows Scanning 42 %."],
    ["Add to playlist", "A + on every card, on episode rows and on the P key."],
    ["Continue and Next up", "Next up leaves out what Continue watching already shows, so a show has one place."],
    ["Films in parts", "cd1 and cd2 play one after the other, as Part 2 of 3, with one resume point."],
    ["Skip intro and credits", "Also for local folders, read from chapter names such as Intro and Credits."],
    ["Subtitle and audio pickers", "Pick a track, with a delay. If one cannot be decoded, the player says so."],
    ["Requests to your server", "A request made in the app goes to the NOCTURNE server's library manager."],
  ];
  const server = [
    ["Finds and groups your library", "Daily shows by date, versions of a film (4K, Director's Cut), films in parts, extras, ignore files, folder collections and shows of one name kept apart by year."],
    ["Artwork it makes itself", "When a video has no picture, the server cuts an episode thumbnail or a backdrop from a frame with ffmpeg, at the lowest priority."],
    ["Chapters and previews", "Chapters from the scan. Seek-bar previews are optional and off until you switch them on."],
    ["Watches your folders", "A change starts one scan once the folder has settled, so a whole season is one scan. Apps and the dashboard are told."],
    ["Prowlarr import", "Take your indexers from a Prowlarr you run instead of copying addresses."],
    ["Season packs", "A season pack is imported, and so are downloads numbered only by episode."],
    ["After a download", "Choose what happens once a download is imported: keep seeding, stop, or remove."],
    ["Subtitles", "Search and download with your own OpenSubtitles key, for administrators. A job for missing ones is off by default."],
    ["Tag blocking and parental limits", "Hide titles with a blocked tag from a person, on top of their age rating."],
    ["Display preferences", "Language, subtitle and next-episode settings are kept per account instead of for everyone."],
    ["Playlists and collections", "Made in a Jellyfin app, kept by the server, over every source."],
    ["Watch together", "SyncPlay groups for Jellyfin apps and the NOCTURNE app on one server."],
    ["Picture resizing", "Pictures arrive at the size an app asks for, and are kept so the next ask is quick."],
    ["A new dashboard", "A glass bar, a poster wall that loads as you scroll and a command palette on Ctrl K. It works from 360 px, by keyboard, light or dark."],
    ["Signed repositories", "pacman, apt and dnf packages are signed, and a one-line installer asks what you want before it runs anything."],
  ];
  // Plain words for docs/dev/PERFORMANCE.md: [what, before, after].
  const gateway = [
    ["A page of 100 films", "1.9 s", "3 ms"],
    ["The Latest row", "2.3 s", "1 ms"],
    ["The list of genres", "2.0 s", "0.7 ms"],
    ["Continue watching", "1.9 s", "1.2 ms"],
  ];
  const local = [
    ["First scan", "5.9 s", "3.9 s"],
    ["Opening the saved index", "1.7 s", "0.6 s"],
    ["Searching for \"the\"", "5.4 s", "0.28 s"],
    ["Memory at its peak", "1,347 MiB", "500 MiB"],
  ];
</script>

<section id="app2" class="pb-[clamp(110px,14vw,220px)]" aria-labelledby="s16">
  <header class="reveal wrap mb-[clamp(32px,4vw,56px)] text-center"><span class="role">Scene 17</span><h2 id="s16" class="scene-title">The app, version 2</h2></header>
  <p class="subtitle">One look, one way to play, a shorter header and a lot less in the way.</p>
  <div class="wrap mt-14"><ul class="points stagger !mt-0">{#each app as [t, d]}<li><h3>{t}</h3><p>{d}</p></li>{/each}</ul></div>
</section>

<section id="server1" class="pb-[clamp(110px,14vw,220px)]" aria-labelledby="s17">
  <header class="reveal wrap mb-[clamp(32px,4vw,56px)] text-center"><span class="role">Scene 18</span><h2 id="s17" class="scene-title">The server, version 1</h2></header>
  <p class="subtitle">It looks after the library the way people expect, and answers the Jellyfin apps you already have.</p>
  <div class="wrap mt-14"><ul class="points stagger !mt-0">{#each server as [t, d]}<li><h3>{t}</h3><p>{d}</p></li>{/each}</ul></div>

  <div class="wrap mt-[clamp(72px,9vw,120px)]">
    <h3 class="m-0 text-center text-[1.5rem] font-bold tracking-[-0.02em]">Jellyfin apps</h3>
    <p class="mx-auto mt-4 max-w-[62ch] text-center text-ink-2">The gateway serves 173 of the 184 operations that real Jellyfin clients use, measured by a test that compares it with Jellyfin's published 12.4.0 API. The 11 left are lyrics, user pictures, live streams and a few legacy forms. Jellyfin's web client was replayed in a browser against it. No native phone or TV app has been run on a real device yet.</p>
  </div>

  <div class="wrap mt-[clamp(56px,7vw,96px)]">
    <h3 class="m-0 text-center text-[1.5rem] font-bold tracking-[-0.02em]">Big libraries</h3>
    <p class="mx-auto mt-4 max-w-[62ch] text-center text-ink-2">Measured on 152,000 files: 8,000 films, and 1,500 shows of 8 seasons with 12 episodes each. The files were empty, with realistic names. The machine was a 24-thread build server, a release build, a warm cache and the files on disk. A NAS or a spinning disk is slower wherever the disk is touched, and nobody has measured that.</p>
    <div class="mt-10 grid gap-10 md:grid-cols-2">
      {#each [["The server's gateway, eight apps asking at once, median", gateway], ["The app's own local library, one run", local]] as [title, rows]}
        <div class="overflow-x-auto">
          <table class="w-full border-collapse text-left text-[0.95rem]">
            <caption class="pb-3 text-left font-medium text-ink-3">{title}</caption>
            <thead class="sr-only"><tr><th scope="col">What</th><th scope="col">Before</th><th scope="col">Now</th></tr></thead>
            <tbody>{#each rows as [w, b, a]}<tr class="border-t border-line"><th scope="row" class="py-3 pr-4 text-left font-medium">{w}</th><td class="py-3 pr-4 text-ink-2 whitespace-nowrap">{b}</td><td class="py-3 whitespace-nowrap font-semibold">{a}</td></tr>{/each}</tbody>
          </table>
        </div>
      {/each}
    </div>
    <p class="mx-auto mt-8 max-w-[62ch] text-center text-sm text-ink-3">The server's first import of the whole fixture took 84 to 110 s for the films and 27 to 33 s for the shows, once. Re-checking after 50 new films took about 1.7 s. The dashboard's figures were computed from the size of its answers; its page was not timed in a browser.</p>
  </div>
</section>
