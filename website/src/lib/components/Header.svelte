<script>
  import { RELEASED, shipped } from "#lib/site.js";
  const links = [["App", "/#app"], ...(shipped("0.7.5") ? [["Server", "/#server"]] : []), ["Privacy", "/#privacy"], ["Features", "/features"], ["FAQ", "/#faq"]];
</script>

<!-- One glass bar over every page; solid when glass is off. -->
<header class="bar glass">
  <a class="bar-brand" href="/" aria-label="NOCTURNE home"><span class="mark" aria-hidden="true"></span><span>NOCTURNE</span></a>
  <nav aria-label="Primary">{#each links as [name, href]}<a {href}>{name}</a>{/each}</nav>
  {#if RELEASED}<a class="bar-get" href="/repo">Download</a>{:else}<span class="bar-soon">Coming soon</span>{/if}
</header>
