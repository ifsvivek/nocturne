<script>
  import { RELEASED, REPO, UI, V2 } from "#lib/site.js";
  // End credits: role on the left of the gutter, name on the right.
  const credits = [
    ["Media server", "Jellyfin", "https://jellyfin.org"],
    ["Interface", ...UI],
    ["Playback", "mpv and libmpv", "https://mpv.io"],
    ["Language", "Rust", "https://www.rust-lang.org"],
    ["Typeface", "Inter", ""],
    ["License", "GPL-3.0-or-later", ""],
  ];
  const link = "text-ink no-underline hover:text-accent-ink";
</script>

<footer class="rule bg-frame pt-[clamp(96px,12vw,180px)] pb-14">
  <div class="wrap text-center">
    <p class="role">End credits</p>
    <dl class="stagger mx-auto mt-12 grid max-w-[640px] gap-y-5">
      {#each credits as [role, name, href]}
        <div class="grid grid-cols-2 gap-6">
          <dt class="text-right text-[0.94rem] leading-7 text-ink-3">{role}</dt>
          <dd class="m-0 text-left text-[1.02rem] leading-7 font-semibold">{#if href}<a class={link} {href} rel="noopener">{name}</a>{:else}{name}{/if}</dd>
        </div>
      {/each}
    </dl>

    <p class="m-0 mt-[clamp(72px,9vw,120px)] flex items-center justify-center gap-4 text-[clamp(1.6rem,1.2rem+1.8vw,2.6rem)] font-extrabold tracking-[0.02em]"><span class="mark mark-lg" aria-hidden="true"></span>NOCTURNE</p>
    <p class="m-0 mt-3 text-[0.72rem] font-medium tracking-[0.13em] text-ink-2">YOUR MEDIA. YOUR NIGHT.</p>

    <nav class="mt-12 flex flex-wrap justify-center gap-x-8 gap-y-3 text-[0.94rem] font-medium" aria-label="Footer">
      {#if RELEASED}
        <a class="text-ink-2 no-underline hover:text-accent-ink" href="/repo">Download</a>
        <a class="text-ink-2 no-underline hover:text-accent-ink" href="/repo">Package repository</a>
        <a class="text-ink-2 no-underline hover:text-accent-ink" href={REPO} rel="noopener">Source</a>
        <a class="text-ink-2 no-underline hover:text-accent-ink" href="{REPO}/tree/main/docs" rel="noopener">Documentation</a>
      {/if}
      <a class="text-ink-2 no-underline hover:text-accent-ink" href="/features">Features</a>
      {#if V2}<a class="text-ink-2 no-underline hover:text-accent-ink" href="/features#android">Android</a>{/if}
      <a class="text-ink-2 no-underline hover:text-accent-ink" href="/#faq">FAQ</a>
      <a class="text-ink-2 no-underline hover:text-accent-ink" href="/features#limits">Limitations</a>
      <a class="text-ink-2 no-underline hover:text-accent-ink" href="/privacy">Privacy</a>
    </nav>

    <!-- Works with /look.js; without it the site follows the system and this stays hidden. -->
    <div class="look mx-auto mt-12 w-[204px] text-left">
      <div class="look-modes" role="group" aria-label="Mode">{#each ["System", "Light", "Dark"] as m}<button type="button" data-look="theme" value={m.toLowerCase()}>{m}</button>{/each}</div>
      <div class="look-accents" role="group" aria-label="Accent colour">{#each ["Red", "Blue", "Violet", "Teal", "Green", "Amber", "Rose", "Graphite"] as a}<button type="button" data-look="accent" value={a.toLowerCase()} data-accent={a.toLowerCase()} aria-label={a} title={a}></button>{/each}</div>
      <button type="button" class="look-glass" data-look="glass">Glass</button>
    </div>

    <div class="mx-auto mt-12 grid max-w-[72ch] gap-2 text-[0.8rem] text-ink-3">
      <p class="m-0">NOCTURNE is an independent, unofficial project, not affiliated with or endorsed by Jellyfin. Other names belong to their owners. The films and shows here are invented: screenshots show a generated demo library, posters are drawn in code.</p>
      <p class="m-0">This product uses the TMDB API but is not endorsed or certified by TMDB. TV data from TVmaze.com, licensed CC BY-SA 4.0. Trakt is a trademark of Trakt, Inc. NOCTURNE uses the Trakt API but is not affiliated with or endorsed by Trakt.</p>
      <p class="m-0">Free software under the GNU General Public License, version 3 or (at your option) any later version (GPL-3.0-or-later), with no warranty. Inter is under the SIL Open Font License.</p>
      <p class="m-0">Copyright (C) 2026 ifsvivek</p>
    </div>
  </div>
</footer>
