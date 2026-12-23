<script>
  import { RELEASED, DIRECT, FILMS, SERVER_VERSION, V2, shipped, serverShipped } from "#lib/site.js";
  import Next from "./Next.svelte";
  import AndroidGet from "./AndroidGet.svelte";
  // Each part shows once the version it describes is out (see lib/site.js); nothing here runs ahead of the download.
  const v070 = shipped("0.7.0");
  const v075 = shipped("0.7.5");
  const s080 = serverShipped("0.8.0");
  const night = [
    ["23:41", "New files in Films", "Scanned, nothing moved", "deep-orbit"],
    ["00:12", "Salt Road, season 2", "Episode 5 found and imported", "salt-road"],
    ["01:30", "Artwork fetched", "Poster and backdrop for Opal Sky", "opal-sky"],
    ["03:05", "Looked again for what is missing", "Tin Harbor, one episode to go", "tin-harbor"],
    ["07:20", "Nothing left to do", "Good morning", "echo-valley"],
  ];
  const asks = [["Quiet Storm", "Asked by Robin", "Pending", "quiet-storm", "wait"], ["Tin Harbor", "Season 1", "Downloading", "tin-harbor", "run"], ["Lumen Gate", "In your library", "Available", "lumen-gate", "good"]];
  const promises = [
    ["Local first", "The app works without signing up to anything. Your library, your history and your settings stay on your machines."],
    ["Read-only media", v075 ? "Your files are read where they are and never renamed, moved, changed or deleted. The library manager only adds and upgrades files it imported itself, in the folders you gave it." : "Your files are read where they are and never renamed, moved, changed or deleted."],
    ["Off until you say so", "Nothing on a server changes until you turn on one switch. It is off by default."],
    ["Keys in the keyring", "Sign-ins live in the system keyring, never in a file. No telemetry, no analytics, no crash reports."],
  ];
</script>

<section id="app" class="section" aria-labelledby="app-h">
  <div class="wrap">
    <header class="reveal intro"><p class="kicker">The app</p><h2 id="app-h" class="display-2">All of it, on one screen.</h2>
      <p class="lede">Local folders and Jellyfin servers in a single library, without copies. Search everything at once, press play, and the film runs inside the window, as good as the file is. <Next /></p></header>
    <!-- A drawing of the app with invented films, not a capture; the captures are on /features. -->
    <div class="window reveal always-dark" role="img" aria-label="A drawing of the app: a large film picture with the title Night Ferry, a glass bar above it and a row of posters below">
      <img class="window-art" src="/art/hero.svg" alt="" width="1920" height="1080" loading="lazy" decoding="async">
      <div class="window-bar glass"><span class="on">Home</span><span>Films</span><span>Series</span></div>
      <div class="window-body">
        <p class="window-title">Night Ferry</p>
        <p class="window-meta">2024, Mystery, 1h 52m</p>
        <div class="flex gap-2"><span class="fake-btn main">Play</span><span class="fake-btn glass">Details</span></div>
        <p class="rail-title window-row">Continue watching</p>
        <div class="window-shelf">{#each FILMS.slice(1, 8) as [slug]}<img src="/art/{slug}.svg" alt="" width="400" height="600" loading="lazy" decoding="async">{/each}</div>
      </div>
    </div>
    <ul class="points stagger">
      <li><h3>Written in Rust</h3><p>Drawn on the GPU, with no browser inside. It opens before you sit down.</p></li>
      <li><h3>Played by mpv</h3><p>Video inside the app window, with chapters, subtitles, audio tracks and your place kept.</p></li>
      <li><h3>Made for the sofa too</h3><p>Living room mode: a larger layout you can drive with a gamepad. <Next v="0.4.0" /></p></li>
    </ul>
    <p class="reveal more"><a href="/features">Every feature, scene by scene</a></p>
  </div>
</section>

{#if v075}
  <section id="server" class="section rule" aria-labelledby="server-h">
    <div class="wrap split">
      <header class="reveal intro left"><p class="kicker">The server</p><h2 id="server-h" class="display-2">Your own night shift.</h2>
        <p class="lede">One binary for a machine without a screen. It finds, sorts and serves while you sleep{#if s080}, with a name and rights of their own for everyone at home{/if}.</p>
        <ul class="tick mt-8">
          <li>A dashboard in your browser, with a poster wall, a calendar and a queue</li>
          <li>Follows your shows, notices what is missing, files new episodes where they belong</li>
          {#if s080}<li>Accounts, roles, parental limits and backups</li>{/if}
          <li>Runs with a Jellyfin server or entirely on its own</li>
        </ul></header>
      <ol class="night reveal always-dark" aria-label="An example night of the server">
        {#each night as [time, what, more, art]}
          <li><time>{time}</time><img src="/art/{art}.svg" alt="" width="400" height="600" loading="lazy" decoding="async"><div><strong>{what}</strong><span>{more}</span></div></li>
        {/each}
      </ol>
    </div>
  </section>
{/if}

{#if v070}
  <section id="gateway" class="gateway always-dark" aria-labelledby="gateway-h">
    <svg class="rings" viewBox="0 0 1200 700" preserveAspectRatio="xMidYMax slice" aria-hidden="true">
      {#each [90, 170, 250, 330, 410, 490, 570, 650] as r}<circle cx="600" cy="700" {r} class={r === 170 ? "hot" : ""} />{/each}
    </svg>
    <div class="wrap text-center">
      <header class="reveal intro"><p class="kicker">The gateway</p><h2 id="gateway-h" class="display-2">Your apps already know the way.</h2>
        <p class="lede">NOCTURNE answers as a Jellyfin-compatible server of its own. {s080 ? "The official Jellyfin apps on your phone, your TV and in the browser sign in to it" : "Jellyfin apps connect to it"} and see every folder and every server as one library.</p></header>
      <ul class="devices reveal"><li>Phone</li><li>Television</li><li>Browser</li><li>Tablet</li></ul>
      <p class="reveal fine">Off until you switch it on, and on this computer only until you open it to your network. An independent project, not affiliated with Jellyfin.</p>
    </div>
  </section>
{/if}

{#if s080}
  <section id="direct" class="section" aria-labelledby="direct-h">
    <div class="wrap">
      <header class="reveal intro"><p class="kicker">Direct play only{#if !DIRECT} <span class="soon">Next server release</span>{/if}</p><h2 id="direct-h" class="display-2">As good as the file is.</h2>
        <p class="lede">The server hands your device the file itself. No re-encoding, no lost detail, no fan noise at midnight. It also means there is one thing it will not do, and you should know it first.</p></header>
      <div class="ledger stagger">
        <div><h3>It does</h3><ul><li>Send the original file, bit for bit</li><li>Seek anywhere, at once</li><li>Offer every audio track in the file</li><li>Deliver text subtitles as separate files</li></ul></div>
        <div class="wont"><h3>It does not</h3><ul><li>Convert video or sound for a device that cannot decode it</li><li>Shrink a film for a slow connection</li><li>Burn subtitles into the picture</li></ul></div>
      </div>
      <p class="reveal fine text-center">If a television cannot play a format, it cannot play that file. On such a screen use the app, which plays what mpv plays.{#if !DIRECT}{" "}Server {SERVER_VERSION}, the one you can install today, still converts with ffmpeg where it must.{/if}</p>
    </div>
  </section>
{/if}

{#if v075}
  <section id="requests" class="section rule" aria-labelledby="requests-h">
    <div class="wrap split">
      <ul class="asks reveal order-last lg:order-first" aria-label="Example requests">
        {#each asks as [name, sub, state, art, cls]}
          <li><img src="/art/{art}.svg" alt="" width="400" height="600" loading="lazy" decoding="async"><div><strong>{name}</strong><span>{sub}</span></div><em class={cls}>{state}</em></li>
        {/each}
      </ul>
      <header class="reveal intro left"><p class="kicker">Requests and downloads</p><h2 id="requests-h" class="display-2">Ask for it. Then forget about it.</h2>
        <p class="lede">Anyone at home can ask for a film or a show. You approve it, or let the server approve it for them, and it turns up in the library when it is there.</p>
        <p class="lede mt-5">Downloads are off by default. NOCTURNE ships no indexers and no trackers: it searches only the ones you bring, and with downloads off it contacts nobody.</p></header>
    </div>
  </section>
{/if}

{#if V2}
  <section id="android" class="section rule" aria-labelledby="android-h">
    <div class="wrap">
      <header class="reveal intro"><p class="kicker">Android</p><h2 id="android-h" class="display-2">In your pocket, and on the big screen.</h2>
        <p class="lede">One small app for phones, tablets and Android TV. It plays the file as it is, signs in with a password or Quick Connect, and keeps your place. About 2.5 MB, no Google Play services, no analytics. A first release, tried on emulators so far.</p></header>
      <div class="reveal mt-10 flex justify-center"><AndroidGet /></div>
      <p class="reveal more"><a href="/features#android">What the Android app does</a></p>
    </div>
  </section>
{/if}

<section id="privacy" class="section rule" aria-labelledby="privacy-h">
  <div class="wrap">
    <header class="reveal intro"><p class="kicker">Privacy</p><h2 id="privacy-h" class="display-2">No account. No tracking.</h2><p class="lede">It runs at home, for you.</p></header>
    <dl class="promises stagger">{#each promises as [t, d]}<div><dt>{t}</dt><dd>{d}</dd></div>{/each}</dl>
    <p class="reveal more"><a href="/privacy">The privacy page</a><a href="/features#safety">What can change, and when</a></p>
  </div>
</section>
