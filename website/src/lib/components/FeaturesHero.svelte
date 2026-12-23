<script>
  import { UI, V2, shot } from "#lib/site.js";
  import Next from "./Next.svelte";
  const s = shot("app-player");
</script>

<!-- The features page opens on the app playing a film, between two black letterbox bars. -->
<section class="grid min-h-[100svh] grid-rows-[auto_minmax(52svh,1fr)_auto] bg-frame">
  <div class="h-[clamp(64px,11vh,104px)]"></div>
  <div class="screen always-dark relative overflow-hidden">
    <img class="absolute inset-0 size-full object-cover object-[50%_78%]" src={s.src} srcset={s.srcset} sizes="100vw" alt={s.alt} width={s.width} height={s.height} fetchpriority="high" loading="eager" decoding="async">
    <div class="absolute inset-0 hero-scrim" aria-hidden="true"></div>
    <div class="relative grid h-full place-items-center px-5 py-16 text-center">
      <div>
        <h1 class="title-in display m-0 text-ink">Every feature, scene by scene</h1>
        <p class="fade-in m-0 mt-6 text-[1.1rem] text-ink">Real captures of a generated demo library, and what each version brought.</p>
      </div>
    </div>
  </div>
  <div class="wrap fade-in py-[clamp(20px,4vh,40px)]">
    <p class="m-0 max-w-[60ch] text-ink-2">{V2 ? "A native media center for Linux, the server behind it and an app for Android. Local folders and servers in one cinematic library, read-only until you allow it." : "A native media center for Linux. Local folders and Jellyfin servers in one cinematic library, read-only until you allow it."} <Next /></p>
  </div>
</section>

<!-- Opening credits: what it plays, what it is made of, one card at a time. -->
<section class="py-[clamp(110px,16vw,240px)] text-center" aria-label="Credits">
  <ul class="stagger m-0 grid list-none gap-[clamp(48px,7vw,88px)] p-0">
    <li><span class="role">Featuring</span><span class="name">Your folders</span><Next class="mt-4 ml-0" /></li>
    <li><span class="role">And</span><span class="name">Jellyfin servers</span></li>
    <li><span class="role">Written in</span><span class="name">Rust</span></li>
    <li><span class="role">Drawn by</span><span class="name">{UI[0].split(",")[0]}</span></li>
    <li><span class="role">Played by</span><span class="name">libmpv</span></li>
    <li><span class="role">Made for</span><span class="name">Linux</span></li>
    {#if V2}<li><span class="role">And</span><span class="name">Android</span></li>{/if}
  </ul>
</section>
