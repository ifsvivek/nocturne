<script>
  import { RELEASED, FILMS, shipped } from "#lib/site.js";
  import Next from "./Next.svelte";
  const server = shipped("0.7.5");
</script>

<!-- The room goes dark: one drawn picture, one headline, one main button. Dark in both modes. -->
<section class="opening always-dark" aria-labelledby="hero-h">
  <img class="opening-art" src="/art/hero.svg" alt="" width="1920" height="1080" fetchpriority="high" loading="eager" decoding="async">
  <div class="opening-text wrap">
    <p class="fade-in tagline">YOUR MEDIA. YOUR NIGHT.</p>
    <h1 id="hero-h" class="title-in display">The room goes dark. Your library lights up.</h1>
    <p class="fade-in opening-lede">NOCTURNE is a native cinematic media center for Linux{#if server}, and the media server to go with it{/if}. Folders, servers, films, series: all of it on one screen. Then it gets out of the way. <Next /></p>
    <div class="fade-in mt-8 flex flex-wrap items-center gap-3">
      {#if RELEASED}
        <a class="btn btn-light" href="#install">Install NOCTURNE</a>
        <a class="btn btn-glass" href="/features">See every feature</a>
      {:else}
        <a class="btn btn-light" href="/features">Watch the tour</a>
        <span class="text-ink-2">Coming soon</span>
      {/if}
    </div>
  </div>
</section>

<!-- Two shelves of invented films, drawn in code (scripts/make-art.py). They drift as the page scrolls. -->
<section class="shelves always-dark" aria-label="Demo films">
  {#each [FILMS.slice(0, 6), FILMS.slice(6)] as row, n}
    <ul class="film-row {n ? 'film-row-2' : ''}">
      {#each [...row, ...row] as [slug, name], i}
        <li class="film" aria-hidden={i >= row.length ? "true" : undefined}>
          <img src="/art/{slug}.svg" alt="" width="400" height="600" loading="lazy" decoding="async"><span>{name}</span>
        </li>
      {/each}
    </ul>
  {/each}
</section>
