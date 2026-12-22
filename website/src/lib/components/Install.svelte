<script>
  import { RELEASED, SITE, REPO, RELEASES, VERSION, SERVER_VERSION, SEPARATE, APP_TAG, SERVER_RELEASE, shipped, SPLIT, DEB_SERVER, RPM_SERVER, serverAsset } from "#lib/site.js";
  import Next from "./Next.svelte";
  // [needs, detail, status, version that ships the detail (marked until VERSION reaches it)]
  const flatpak = shipped("0.6.0") ? "Flatpak is not available yet" : "Flatpak is being evaluated";
  const specs = [
    ["Platform", "Linux, x86_64: signed repositories for Arch Linux (pacman), Debian 13 and Ubuntu 24.04 or newer (apt) and Fedora (dnf, with RPM Fusion for mpv-libs), and the tarball. An experimental AppImage is on the GitHub release; " + flatpak + ". Windows (x64) and macOS (Apple Silicon) are unsigned previews on the GitHub release.", "Linux only today", "0.4.0"],
    ["libmpv", "Comes with the package: the Arch package depends on mpv, and the tarball installer installs it with your distribution's package manager. NOCTURNE also starts without it and tells you what to install.", "mpv 0.41 tested; 0.42's certificate check needs no change", "0.3.0"],
    ["Display", "A Wayland session (GNOME, KDE Plasma, Sway and others). X11 sessions are not supported: NOCTURNE says so and exits. Video plays in the window; NOCTURNE_VIDEO=external opens it in an external mpv window instead.", "Wayland only"],
    ["Graphics", "A Vulkan driver for the UI, OpenGL/EGL for video.", "Other GPU setups not yet tested"],
    ["Media", "Local folders you can read, a Jellyfin server, several servers, or any mix. None of them is required on its own.", "Jellyfin developed against 12.x", "0.3.0"],
    ["Updates", (shipped("0.5.2")
      ? "Package installs update with pacman, apt or dnf. When a new version is out NOCTURNE shows the command, and where PackageKit runs, Update now updates only NOCTURNE after your desktop's password prompt, then offers Restart."
      : "Package installs update with pacman, apt or dnf, and NOCTURNE shows the command when a new version is out.") + " A per-user install, such as the tarball under ~/.local, updates itself: Download and install, then Restart to update, after a signature check. At most one check a day.", "Off in Settings, Updates", "0.5.0"],
    ["Keyring", "A Secret Service provider (gnome-keyring, KWallet or KeePassXC) to remember server sign-ins.", "Required to stay signed in to a server"],
    ["Distribution", "The Arch package is tested on Arch. The .deb and .rpm are built in Debian and Fedora containers and install-tested in clean ones, not yet on a full desktop install. The tarball is built on current Arch, so it needs a current glibc.", "Ubuntu 24.04: video in an external mpv window (libmpv 0.37); openSUSE untested", "0.4.0"],
  ];
  const docs = [["Features", "FEATURES"], ["Architecture", "ARCHITECTURE"], ["Writes", "WRITES"], ["Packaging", "PACKAGING"], ["QA report", "QA_REPORT"], ["Roadmap", "ROADMAP"]];
</script>

<section id="install" class="section rule" aria-labelledby="install-h">
  <div class="wrap">
    <header class="reveal text-center">
      <span class="role">{RELEASED ? (SEPARATE ? `App ${VERSION} · Server ${SERVER_VERSION}` : `Version ${VERSION}`) : "Install"}</span>
      <h2 id="install-h" class="scene-title">{RELEASED ? "Now showing on Linux" : "Coming soon to Linux"}</h2>
      {#if !RELEASED}<p class="lede mx-auto mt-6">Install commands and download links appear here with the first release.</p>{/if}
    </header>

    {#if RELEASED}
      <div class="reveal mx-auto mt-[clamp(40px,5vw,72px)] max-w-[760px] text-center">
        <h3 class="role text-ink">One command</h3>
        <p class="m-0 mt-3 text-ink-2">A friendly installer that asks what you want: the desktop app, the server, or both. It sets up the signed repository for Arch, Debian, Ubuntu or Fedora (or uses the release tarballs anywhere else), shows every command before it runs, and uses sudo only for the system steps. <code>--dry-run</code> prints and changes nothing; <a href="/install.sh">read it first</a>.</p>
        <pre class="code text-left"><code>curl -fsSL {SITE}/install.sh | sh</code></pre>
      </div>
    {/if}

    <!-- Two by two: the packaged routes first (Arch, then Debian/Ubuntu/Fedora), then the tarball and the source build. -->
    <div class="stagger mt-[clamp(56px,7vw,96px)] grid gap-x-16 gap-y-14 *:min-w-0 *:border-t *:border-line *:pt-8 lg:grid-cols-2">
      <div>
        <h3 class="role text-ink">Arch Linux</h3>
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
      <div>
        <h3 class="role text-ink">Debian, Ubuntu, Fedora</h3>
        <p class="m-0 mt-3 text-ink-2">Signed apt and dnf repositories for Debian 13 and Ubuntu 24.04 or newer, and for Fedora, which needs RPM Fusion for mpv-libs: add one once, and NOCTURNE updates with the rest of your system. <a href={RELEASED ? "/repo#deb" : "/repo"}>Set up the repository</a>. <Next v="0.4.0" /></p>
        {#if RELEASED}<pre class="code"><code>sudo apt install nocturne
sudo dnf install nocturne</code></pre>{/if}
      </div>
      {#if SPLIT}
        <div class="lg:col-span-2">
          <h3 class="role text-ink">Headless server</h3>
          <p class="m-0 mt-3 text-ink-2">The desktop app package brings <code>nocturne-server</code> with it. On a machine without a screen, install only <code>nocturne-server</code> from the same repositories{#if RELEASED}, or the single files <a class="break-all" href={serverAsset(DEB_SERVER)}>{DEB_SERVER}</a> and <a class="break-all" href={serverAsset(RPM_SERVER)}>{RPM_SERVER}</a>{#if SEPARATE} or the tarball <a class="break-all" href={serverAsset(`nocturne-server-${SERVER_VERSION}-x86_64-linux.tar.gz`)}>nocturne-server-{SERVER_VERSION}-x86_64-linux.tar.gz</a>{/if}{/if}, then start it as a user service; it prints the web dashboard's address.</p>
          {#if RELEASED}<pre class="code"><code>sudo pacman -Syu nocturne-server   # or apt / dnf install nocturne-server
nocturne-server install</code></pre>{/if}
          {#if RELEASED && SEPARATE}<p class="m-0 mt-4 text-sm text-ink-2">The server is released apart from the app, with its own version and <a href={SERVER_RELEASE} rel="noopener">release notes</a>. Any app version works with any server version that speaks its API; the app says when one of them needs an update.</p>{/if}
        </div>
      {/if}
      <div>
        <h3 class="role text-ink">Tarball</h3>
        <p class="m-0 mt-3 text-ink-2">A generic x86_64 build with an install script. Installs to <code>/usr/local</code>, and the same script uninstalls. It also installs the runtime packages, mpv included. <Next /> Installed with <code>PREFIX=~/.local</code> instead, it updates itself from inside the app. <Next v="0.5.0" /></p>
        {#if RELEASED}<pre class="code"><code>tar xf nocturne-{VERSION}-x86_64-linux.tar.gz
cd nocturne-{VERSION}-x86_64-linux
sudo ./install.sh</code></pre>
          <p class="mt-4 text-sm text-ink-2">Get it from <a href={RELEASES} rel="noopener">the latest release</a>.</p>{/if}
      </div>
      <div>
        <h3 class="role text-ink">From source</h3>
        <p class="m-0 mt-3 text-ink-2">Stable Rust 1.89 or newer, and mpv installed to play video. A clean build takes several minutes.</p>
        {#if RELEASED}<pre class="code"><code>git clone --branch {APP_TAG} --depth 1 {REPO}.git
cd nocturne
cargo build --release --locked
./target/release/nocturne</code></pre>{/if}
      </div>
    </div>

    <div class="reveal mt-[clamp(72px,9vw,128px)]">
      <h3 class="role text-center">Technical specifications</h3>
      <table class="mt-8 w-full border-collapse text-left text-[0.95rem]">
        <caption class="sr-only">Requirements and compatibility</caption>
        <thead class="sr-only"><tr><th scope="col">Needs</th><th scope="col">Detail</th><th scope="col">Status</th></tr></thead>
        <tbody>
          {#each specs as [k, d, st, v]}
            <tr class="border-t border-line max-md:grid max-md:gap-1 max-md:py-5">
              <th scope="row" class="text-[0.72rem] font-medium tracking-[0.26em] text-ink-3 uppercase md:w-44 md:py-5 md:pr-6 md:align-top">{k}</th>
              <td class="text-ink md:py-5 md:pr-6 md:align-top">{d}{#if v} <Next {v} />{/if}</td>
              <td class="text-ink-2 md:w-64 md:py-5 md:align-top">{st}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>

    {#if RELEASED}
      <p class="reveal mt-12 flex flex-wrap justify-center gap-x-7 gap-y-3">
        <span class="role">Documentation</span>
        {#each docs as [name, f]}<a class="text-sm no-underline" href="{REPO}/blob/main/docs/{f}.md" rel="noopener">{name}</a>{/each}
      </p>
    {/if}
  </div>
</section>
