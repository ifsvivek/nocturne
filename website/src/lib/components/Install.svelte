<script>
  import { RELEASED, SITE, REPO, RELEASES, VERSION, SERVER_VERSION, SEPARATE, APP_TAG, SERVER_RELEASE, SPLIT, DEB_SERVER, RPM_SERVER, serverAsset, V2 } from "#lib/site.js";
  import Next from "./Next.svelte";
  import AndroidGet from "./AndroidGet.svelte";
  const ways = [["arch", "Arch"], ["deb", "Debian, Ubuntu, Fedora"], ...(SPLIT ? [["server", "Server only"]] : []), ...(V2 ? [["android", "Android"]] : []), ["tar", "Tarball"], ["source", "Source"]];
  const docs = [["Features", "FEATURES"], ["Architecture", "ARCHITECTURE"], ["Writes", "WRITES"], ["Packaging", "PACKAGING"], ["QA report", "QA_REPORT"], ["Roadmap", "ROADMAP"]];
</script>

<section id="install" class="section rule" aria-labelledby="install-h">
  <div class="wrap">
    <header class="reveal intro">
      <p class="kicker">{RELEASED ? (SEPARATE ? `App ${VERSION} · Server ${SERVER_VERSION}` : `Version ${VERSION}`) : "Install"}</p>
      <h2 id="install-h" class="display-2">{RELEASED ? "One line, and the lights go down." : "Coming soon to Linux"}</h2>
      <p class="lede">{#if RELEASED}A friendly installer that asks what you want: the desktop app, the server, or both. It shows every command before it runs, and uses sudo only for the system steps. <code>--dry-run</code> prints and changes nothing; <a href="/install.sh">read it first</a>.{:else}Install commands and download links appear here with the first release.{/if}</p>
    </header>

    {#if RELEASED}
      <div class="oneline reveal">
        <pre id="one-line"><code>curl -fsSL {SITE}/install.sh | sh</code></pre>
        <button class="btn btn-light" type="button" data-copy="one-line" aria-live="polite" hidden>Copy</button>
      </div>
      <p class="reveal fine text-center">It sets up the signed repository for Arch, Debian, Ubuntu or Fedora, or uses the release tarballs anywhere else. Rather do it by hand? Pick your system.</p>
    {/if}

    <!-- Tabs without a script: radio buttons, and :has() shows the panel of the checked one. -->
    <fieldset class="picker reveal">
      <legend class="sr-only">Your system</legend>
      <div class="picker-tabs">
        {#each ways as [id, name], i}<label><input type="radio" name="system" value={id} checked={i === 0}><span>{name}</span></label>{/each}
      </div>
      <div class="panel" id="p-arch">
        <h3 class="panel-h">Arch Linux</h3>
        {#if RELEASED}
          <p class="m-0 mt-3 text-ink-2">A signed pacman repository: add it once, and NOCTURNE updates with the rest of your system. <a href="/repo">Set up the repository</a>.</p>
          <pre class="code"><code>sudo pacman -Syu nocturne</code></pre>
          {#if SEPARATE}
            <p class="m-0 mt-6 text-sm text-ink-2">Or build the PKGBUILDs from the {APP_TAG} release, the server first (the app depends on it; its mpv dependency brings playback):</p>
            <pre class="code"><code>git clone --branch {APP_TAG} --depth 1 {REPO}.git
cd nocturne/packaging/arch/nocturne-server && makepkg -si
cd ../nocturne && makepkg -si</code></pre>
          {:else}
            <p class="m-0 mt-6 text-sm text-ink-2">Or build the PKGBUILD from the v{VERSION} release, which pulls in mpv for playback:</p>
            <pre class="code"><code>git clone --branch v{VERSION} --depth 1 {REPO}.git
cd nocturne/packaging
makepkg -si</code></pre>
          {/if}
        {:else}
          <p class="m-0 mt-3 text-ink-2">A signed pacman repository and a PKGBUILD that builds from the release tag's source archive and pulls in mpv for playback.</p>
        {/if}
      </div>
      <div class="panel" id="p-deb">
        <h3 class="panel-h">Debian, Ubuntu, Fedora</h3>
        <p class="m-0 mt-3 text-ink-2">Signed apt and dnf repositories for Debian 13 and Ubuntu 24.04 or newer, and for Fedora, which needs RPM Fusion for mpv-libs: add one once, and NOCTURNE updates with the rest of your system. <a href={RELEASED ? "/repo#deb" : "/repo"}>Set up the repository</a>. <Next v="0.4.0" /></p>
        {#if RELEASED}<pre class="code"><code>sudo apt install nocturne
sudo dnf install nocturne</code></pre>{/if}
      </div>
      {#if SPLIT}
      <div class="panel" id="p-server">
          <h3 class="panel-h">Headless server</h3>
          <p class="m-0 mt-3 text-ink-2">The desktop app package brings <code>nocturne-server</code> with it. On a machine without a screen, install only <code>nocturne-server</code> from the same repositories{#if RELEASED}, or the single files <a class="break-all" href={serverAsset(DEB_SERVER)}>{DEB_SERVER}</a> and <a class="break-all" href={serverAsset(RPM_SERVER)}>{RPM_SERVER}</a>{#if SEPARATE} or the tarball <a class="break-all" href={serverAsset(`nocturne-server-${SERVER_VERSION}-x86_64-linux.tar.gz`)}>nocturne-server-{SERVER_VERSION}-x86_64-linux.tar.gz</a>{/if}{/if}, then start it as a user service; it prints the web dashboard's address.</p>
          {#if RELEASED}<pre class="code"><code>sudo pacman -Syu nocturne-server   # or apt / dnf install nocturne-server
nocturne-server install</code></pre>{/if}
          {#if RELEASED && SEPARATE}<p class="m-0 mt-4 text-sm text-ink-2">The server is released apart from the app, with its own version and <a href={SERVER_RELEASE} rel="noopener">release notes</a>. Any app version works with any server version that speaks its API; the app says when one of them needs an update.</p>{/if}
      </div>
      {/if}
      {#if V2}
      <div class="panel" id="p-android">
        <h3 class="panel-h">Android</h3>
        <p class="m-0 mt-3 mb-5 text-ink-2">One APK for phones, tablets and Android TV (Android 8.0 and later), for your NOCTURNE server. It is a first release. Checksums, adb and the server setting are on the <a href="/features#android">Features page</a>.</p>
        <AndroidGet table />
      </div>
      {/if}
      <div class="panel" id="p-tar">
        <h3 class="panel-h">Tarball</h3>
        <p class="m-0 mt-3 text-ink-2">A generic x86_64 build with an install script. Installs to <code>/usr/local</code>, and the same script uninstalls. It also installs the runtime packages, mpv included. <Next /> Installed with <code>PREFIX=~/.local</code> instead, it updates itself from inside the app. <Next v="0.5.0" /></p>
        {#if RELEASED}<pre class="code"><code>tar xf nocturne-{VERSION}-x86_64-linux.tar.gz
cd nocturne-{VERSION}-x86_64-linux
sudo ./install.sh</code></pre>
          <p class="mt-4 text-sm text-ink-2">Get it from <a href={RELEASES} rel="noopener">the latest release</a>.</p>{/if}
      </div>
      <div class="panel" id="p-source">
        <h3 class="panel-h">From source</h3>
        <p class="m-0 mt-3 text-ink-2">Stable Rust 1.89 or newer, and mpv installed to play video. A clean build takes several minutes.</p>
        {#if RELEASED}<pre class="code"><code>git clone --branch {APP_TAG} --depth 1 {REPO}.git
cd nocturne
cargo build --release --locked
./target/release/nocturne</code></pre>{/if}
      </div>
    </fieldset>

    {#if RELEASED}
      <p class="reveal mt-12 flex flex-wrap justify-center gap-x-7 gap-y-3">
        <span class="role">Documentation</span>
        {#each docs as [name, f]}<a class="text-sm no-underline" href="{REPO}/blob/main/docs/{f}.md" rel="noopener">{name}</a>{/each}
      </p>
    {/if}
  </div>
</section>
