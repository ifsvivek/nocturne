<script>
  // At a glance: the three NOCTURNE parts next to the official Jellyfin apps used with the NOCTURNE server. From docs/FEATURES.md, ANDROID.md and COMPATIBILITY.md.
  const cols = ["NOCTURNE app", "NOCTURNE server", "NOCTURNE for Android", "Jellyfin apps, with NOCTURNE"];
  const rows = [
    ["What it is", "The desktop app: browse, search and watch", "The headless library manager, dashboard and Jellyfin-compatible gateway", "The phone, tablet and television app", "The official apps, which are not part of NOCTURNE, pointed at its gateway"],
    ["Runs on", "Linux with Wayland. Windows and macOS are previews", "Linux", "Android 8.0 and later, Android TV", "What the Jellyfin project ships"],
    ["Needs a server", "No. Local folders alone work", "It is the server", "Yes, a NOCTURNE server", "Yes, the NOCTURNE server's gateway"],
    ["Playback", "Direct play, mpv in the window", "Sends the file as it is", "Direct play", "Direct play: the device must decode the file"],
    ["Library work", "Reads. Plays", "Scans, names, fetches artwork, downloads, imports", "Reads. Plays", "Reads. Plays"],
    ["Requests", "Yes, to your server", "Keeps the list and acts on it", "Later", "Not part of the apps"],
    ["Watch together", "Yes", "Hosts the groups", "Later", "In the apps that support it. Tried with test clients, not yet with the official apps"],
    ["Tried on", "Linux desktops", "Linux, with a 152,000-file test library", "Emulators, not yet many real devices", "A browser client was replayed. No native app has run on a real device yet"],
    ["Cost", "Free, GPL-3.0-or-later", "Free, GPL-3.0-or-later", "Free, GPL-3.0-or-later", "Their own licences"],
  ];
</script>

<section id="glance" class="section rule" aria-labelledby="glance-h">
  <div class="wrap">
    <header class="reveal intro"><p class="kicker">At a glance</p><h2 id="glance-h" class="display-2">Which part does what.</h2>
      <p class="lede">Three parts of NOCTURNE, and the Jellyfin apps you may already have.</p></header>
    <div class="reveal mt-14 overflow-x-auto">
      <table class="w-full min-w-[860px] border-collapse text-left text-[0.92rem]">
        <caption class="sr-only">The NOCTURNE app, server and Android app next to Jellyfin apps used with NOCTURNE</caption>
        <thead><tr><td class="pb-4"></td>{#each cols as c}<th scope="col" class="pb-4 pr-5 align-bottom font-semibold">{c}</th>{/each}</tr></thead>
        <tbody>
          {#each rows as [k, ...cells]}
            <tr class="border-t border-line">
              <th scope="row" class="w-32 py-4 pr-5 align-top font-medium text-ink-3">{k}</th>
              {#each cells as c}<td class="py-4 pr-5 align-top text-ink-2">{c}</td>{/each}
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </div>
</section>
