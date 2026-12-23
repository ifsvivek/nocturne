<script>
  import Seo from "#lib/components/Seo.svelte";
  import FeaturesHero from "#lib/components/FeaturesHero.svelte";
  import Tour from "#lib/components/Tour.svelte";
  import How from "#lib/components/How.svelte";
  import Safety from "#lib/components/Safety.svelte";
  import Specs from "#lib/components/Specs.svelte";
  import Limits from "#lib/components/Limits.svelte";
  import Glance from "#lib/components/Glance.svelte";
  import Release from "#lib/components/Release.svelte";
  import Android from "#lib/components/Android.svelte";
  import NotIncluded from "#lib/components/NotIncluded.svelte";
  import Faq from "#lib/components/Faq.svelte";
  import { V2 } from "#lib/site.js";
</script>

<Seo title="Features: NOCTURNE" description="Every feature of NOCTURNE scene by scene, how it works, what it may change, technical specifications, the Android app and what it does not do." path="/features" />
<FeaturesHero />
{#if V2}<Glance />{/if}
<Tour />
{#if V2}<Release /><Android />{/if}
<How />
<Safety />
<Specs />
{#if V2}<NotIncluded />{/if}
<Limits />
{#if V2}<Faq />{/if}
