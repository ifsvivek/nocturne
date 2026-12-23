<script>
  import { ANDROID, ANDROID_RELEASE, ANDROID_VERSION, androidApk, androidAsset } from "#lib/site.js";
  // table: show the file list too (the home card only gets the button). Nothing here links anywhere until ANDROID_VERSION is set (site.config.json).
  let { table = false } = $props();
  // [file part, who needs it, size] sizes of the unsigned build, about.
  const apks = [
    ["universal", "Any device. Works everywhere, a little larger", "2.6 MB"],
    ["arm64-v8a", "64-bit ARM: most current phones, tablets and TV boxes", "2.5 MB"],
    ["armeabi-v7a", "32-bit ARM: older phones and TV boxes", "2.5 MB"],
    ["x86_64", "64-bit Intel or AMD: emulators and some Chromebooks", "2.5 MB"],
    ["x86", "32-bit Intel: old emulators", "2.5 MB"],
  ];
</script>

{#if ANDROID}
  <p class="m-0 flex flex-wrap items-center gap-3"><a class="btn btn-light" href={ANDROID_RELEASE} rel="noopener">Download for Android</a><span class="text-sm text-ink-2">Version {ANDROID_VERSION}, about 2.5 MB</span></p>
  {#if table}
    <div class="mt-8 overflow-x-auto">
      <table class="w-full border-collapse text-left text-[0.95rem]">
        <caption class="sr-only">APK files of version {ANDROID_VERSION}</caption>
        <thead class="sr-only"><tr><th scope="col">File</th><th scope="col">For</th><th scope="col">Size</th></tr></thead>
        <tbody>
          {#each apks as [abi, who, size]}
            <tr class="border-t border-line">
              <th scope="row" class="py-3 pr-3 text-left align-top font-medium"><a class="break-all" href={androidAsset(androidApk(abi))} rel="noopener">{androidApk(abi)}</a></th>
              <td class="py-3 pr-3 align-top text-ink-2">{who}</td>
              <td class="py-3 text-ink-2 whitespace-nowrap">{size}</td>
            </tr>
          {/each}
          <tr class="border-t border-line"><th scope="row" class="py-3 pr-3 text-left align-top font-medium"><a href={androidAsset("SHA256SUMS")} rel="noopener">SHA256SUMS</a></th><td class="py-3 pr-4 text-ink-2" colspan="2">Checksums of every file above</td></tr>
        </tbody>
      </table>
    </div>
  {/if}
{:else}
  <p class="m-0"><span class="soon ml-0">Coming soon</span></p>
{/if}
