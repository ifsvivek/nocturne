<script>
  import { shipped } from "#lib/site.js";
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
</script>

<section id="specs" class="section rule" aria-labelledby="specs-h">
  <div class="wrap">
    <div class="reveal">
      <h2 id="specs-h" class="h2">Technical specifications</h2>
      <table class="mt-8 w-full border-collapse text-left text-[0.95rem]">
        <caption class="sr-only">Requirements and compatibility</caption>
        <thead class="sr-only"><tr><th scope="col">Needs</th><th scope="col">Detail</th><th scope="col">Status</th></tr></thead>
        <tbody>
          {#each specs as [k, d, st, v]}
            <tr class="border-t border-line max-md:grid max-md:gap-1 max-md:py-5">
              <th scope="row" class="text-[0.94rem] font-medium text-ink-3 md:w-44 md:py-5 md:pr-6 md:align-top">{k}</th>
              <td class="text-ink md:py-5 md:pr-6 md:align-top">{d}{#if v} <Next {v} />{/if}</td>
              <td class="text-ink-2 md:w-64 md:py-5 md:align-top">{st}</td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </div>
</section>
