<script>
  import Shot from "./Shot.svelte";
  import Next from "./Next.svelte";
  import { shipped, serverShipped } from "#lib/site.js";
  // [title, text, version that ships it (marked until VERSION reaches it)]
  const facts = [
    ["Your files", "Indexed where they are. NOCTURNE never renames, moves, modifies or deletes a local file; its index, resume points and your edits live in its own data folder.", "0.3.0"],
    ["Server writes", "One setting, off by default, gates every change: playback progress, watched and favourite flags, your own password, your home sections on a server and all admin actions."],
    ...(shipped("0.6.0") ? [["Requests", "A request goes only to your Seerr server, after a confirmation and only with Allow requests on, which is off by default. It is not a change to a media server and does not use the server-changes setting."]] : []),
    ...(shipped("0.7.0") ? [["Gateway", "Off by default. When on, it listens on this computer only until you choose the local network, and over the internet only with your own HTTPS certificate. No server token, address or file path ever reaches an app, apps get their own revocable sign-in, and with server changes off a request that would change a server is refused. Remote control is a separate switch, also off. Radarr and Sonarr keys stay in the keyring and every request to them asks first."]] : []),
    ...(shipped("0.7.5") ? [
      ["Server downloads", "Off by default. NOCTURNE ships no indexers or trackers: it searches only the Torznab and Newznab addresses you add, and with downloads off nothing is downloaded or shared and no peer is contacted."],
      ["Library imports", "Files go only below a library folder you chose, by hardlink or copy. An import never overwrites or deletes a file it did not put there itself, and an upgrade removes its own old file only after the new one is in place."],
      ...(serverShipped("0.8.0") ? [
        ["Roles and permissions", "Every action on the server checks the person's role first. Nobody can hand out a right they do not have, only an owner manages owners, the last owner cannot be removed, and a disabled account is signed out of every app at once. Each person sees only their own devices, keys and requests."],
        ["Backups", "A backup holds the whole server but no sign-in tokens or keyring secrets. It does hold every user's password hash, so keep the file as private as the server itself."],
      ] : []),
      ["Server access", "The server listens on two ports, 8100 for the dashboard and 8099 for the gateway, both on this computer only until you allow more. Creating the administrator over the network needs a one-time code from the machine, sign-in is rate-limited, and every session and API key can be revoked."],
    ] : []),
    ["Several servers", "Each server keeps its own sign-in, and a change goes only to the server the item came from.", "0.3.0"],
    ["Admin actions", "Also need an administrator account and a confirmation dialog."],
    ["Sign-in", "Every server token lives in the system keyring (Secret Service), never in a file."],
    ["Online services", "Online details, subtitle search, Trakt and remote control are each off until you turn them on. For details only the title, year and ids are sent, never file names or paths; your keys stay in the keyring.", "0.4.0"],
    ["Downloads", "An offline copy is fetched with plain reads from its server, resumes after an interruption and never overwrites a file.", "0.4.0"],
    shipped("0.5.2")
      ? ["Themes", "Nothing in a stylesheet runs. The files it names (imports, fonts, pictures) are fetched over https from public addresses only, or from your own server, with no cookies or sign-in and with size, time and count limits, and again only when you ask. One switch turns all downloading off; Ctrl+Shift+0 brings back the built-in look."]
      : ["Themes", "A stylesheet is only read: nothing in it runs or loads. A theme from an https address is fetched once, and again only when you ask.", "0.5.0"],
    ["Updates", "A per-user install replaces itself only after the download matches its announced size, sha256 and ed25519 signature; if any step fails, the current version stays. " + (shipped("0.5.2")
      ? "A package install changes only through your package manager: Update now asks PackageKit, your desktop asks for your password, and NOCTURNE never runs sudo or sees it."
      : "Package installs never update themselves."), "0.5.0"],
    ["Telemetry", "None. No analytics, no crash reports. Besides the servers you add and the services you turn on, the app asks this site once a day whether a newer version exists, sending only its version; Settings, Updates turns that off."],
  ];
</script>

<!-- Safety as a film rating card. -->
<section id="safety" class="section rule" aria-labelledby="safety-h">
  <div class="wrap">
    <div class="reveal mx-auto max-w-[760px]">
      <p class="role text-center">This application is rated</p>
      <div class="mt-6 border-2 border-ink p-1">
        <div class="grid grid-cols-[auto_minmax(0,1fr)] border border-ink">
          <span class="grid place-items-center border-r-2 border-ink px-[clamp(14px,3vw,30px)] text-[clamp(2.6rem,1.6rem+4vw,5rem)] leading-none font-bold tracking-[-0.03em]" aria-hidden="true">RO</span>
          <div class="p-[clamp(16px,3vw,28px)]">
            <h2 id="safety-h" class="m-0 text-[clamp(1.5rem,1.1rem+1.8vw,2.6rem)] leading-none font-bold tracking-[0.12em] uppercase">Read-only</h2>
            <p class="m-0 mt-3 text-balance text-[clamp(0.72rem,0.68rem+0.2vw,0.85rem)] font-medium tracking-[0.16em] text-ink-2 uppercase">{shipped("0.7.5") ? "Your files are never changed or deleted. Nothing on a server changes until you allow it." : "Your files are never touched. Nothing on a server changes until you allow it."}</p>
          </div>
        </div>
        <p class="m-0 mt-1 border-t-2 border-ink py-2 text-center text-[0.68rem] font-medium tracking-[0.3em] uppercase">One switch. Off by default.</p>
      </div>
    </div>

    <dl class="stagger mx-auto mt-[clamp(56px,7vw,96px)] grid max-w-[1000px] gap-x-14 gap-y-10 md:grid-cols-2">
      {#each facts as [t, d, v]}
        <div class="rule pt-5"><dt class="role">{t}{#if v} <Next {v} />{/if}</dt><dd class="m-0 mt-3 text-ink-2">{d}</dd></div>
      {/each}
    </dl>

    <div class="reveal mx-auto mt-[clamp(56px,7vw,96px)] max-w-[1000px]">
      <Shot name="settings-crop" sizes="(min-width: 1040px) 1000px, 100vw">
        <span class="reticle" aria-hidden="true"></span>
      </Shot>
      <p class="mt-5 text-center text-sm text-ink-3">The browsing and playback crate only sends GET requests, and a test in the repository fails if a write call appears. The capture shows a fresh install's default: off. Setup shows the same switch, with what it allows in plain words, before you start.</p>
    </div>
  </div>
</section>
