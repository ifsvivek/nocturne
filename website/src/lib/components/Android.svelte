<script>
  import Shot from "./Shot.svelte";
  import AndroidGet from "./AndroidGet.svelte";
  import { ANDROID, androidApk } from "#lib/site.js";
  const cards = [
    ["One APK for every screen", "Phones, tablets and Android TV, Android 8.0 and later. A rail and a focus ring on a television, a bottom bar on a phone."],
    ["Direct play", "The file plays as it is. A format the device cannot decode says so: \"This format is not supported on this device\"."],
    ["Sign in your way", "Type the address or let it look on your home network, then sign in with a password or Quick Connect."],
    ["Pick up where you left off", "Continue watching, Next up, resume points and a countdown into the next episode."],
    ["The player", "Subtitle and audio menus, chapters, Skip intro and Skip credits, and your place kept."],
    ["Yours to sort", "Mark watched, favourite, and add to your playlists from the title page."],
    ["The NOCTURNE look", "Black with one red accent, light or dark, and a glass bottom bar on Android 12 and later."],
    ["Small and private", "About 2.5 MB per APK, split per CPU type, no Google Play services, no analytics, no crash reports. GPL-3.0-or-later."],
  ];
  const later = "Requests and watch together (SyncPlay) in the app, scrub previews, music and photos, picture-in-picture and casting come later.";
  const steps = [
    "Download the APK for your CPU type, or the universal one, and SHA256SUMS.",
    "Check it in the same folder: sha256sum -c SHA256SUMS --ignore-missing",
    "Install it. With a cable or over the network: adb install followed by the file name. Without: open the file on the device and allow Install unknown apps for the app you opened it from.",
  ];
</script>

<section id="android" class="pb-[clamp(110px,14vw,220px)]" aria-labelledby="s18">
  <header class="reveal wrap mb-[clamp(32px,4vw,56px)] text-center"><span class="role">Scene 19</span><h2 id="s18" class="scene-title">Android</h2></header>
  <p class="subtitle">NOCTURNE in your pocket and on the television: one small app for your NOCTURNE server.</p>
  <div class="stagger wrap mt-14 grid items-end gap-x-4 gap-y-8 sm:gap-x-6 lg:grid-cols-[minmax(0,2fr)_minmax(0,3fr)]">
    <div class="mx-auto grid w-full max-w-[520px] grid-cols-2 gap-3 sm:gap-6">
      <Shot name="android-home" sizes="(min-width: 1240px) 250px, (min-width: 540px) 250px, 45vw" />
      <Shot name="android-show" sizes="(min-width: 1240px) 250px, (min-width: 540px) 250px, 45vw" />
    </div>
    <Shot name="android-tv" sizes="(min-width: 1240px) 700px, (min-width: 768px) 55vw, calc(100vw - 40px)" />
  </div>
  <p class="wrap m-0 mt-4 text-center text-sm text-ink-3">Captures from an emulator over the generated demo library.</p>
  <div class="wrap mt-14">
    <ul class="points stagger !mt-0">{#each cards as [t, d]}<li><h3>{t}</h3><p>{d}</p></li>{/each}</ul>
  </div>
  <div class="ledger stagger wrap">
    <div>
      <h3>Get it</h3>
      <div class="mt-5"><AndroidGet table /></div>
      {#if ANDROID}
        <ol class="mt-8 grid list-decimal gap-3 pl-5 text-ink-2">{#each steps as s}<li>{s}</li>{/each}</ol>
        <p class="m-0 mt-6 text-sm text-ink-3">Files are named like {androidApk("arm64-v8a")}.</p>
      {:else}
        <p class="m-0 mt-5 text-ink-2">Each file will have a checksum to compare, and installs with adb or from the device with Install unknown apps allowed.</p>
      {/if}
    </div>
    <div>
      <h3>Let the phone reach your server</h3>
      <p class="m-0 mt-5 text-ink-2">The app talks to the server's gateway on port 8099, which listens on the server computer only until you say otherwise. On the dashboard open Gateway &amp; remote and set Reachable from to Home network (HTTP). Then add the server's address in the app.</p>
      <p class="m-0 mt-5 text-ink-2">Plain HTTP at home is allowed, because home servers rarely have a certificate. The sign-in token is kept sealed with a key of the Android Keystore and goes only to your server.</p>
    </div>
  </div>
  <div class="wrap mt-10">
    <p class="m-0 mx-auto max-w-[68ch] rounded-2xl bg-surface px-6 py-5 text-ink-2 ring-1 ring-line ring-inset"><strong class="text-ink">Honest limits.</strong> This is a first release. {later} It was tried on emulators for phone and television, not yet on many real devices.</p>
  </div>
</section>
