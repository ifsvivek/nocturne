#!/bin/sh
# NOCTURNE installer: the desktop app, the headless server, or both.
#   curl -fsSL https://nocturne.ifsvivek.in/install.sh | sh
#   scripts/get-nocturne.sh [--app | --server | --both] [--yes] [--prefix DIR] [--tarball] [--no-deps] [--dry-run] [--uninstall]
# Arch, Debian/Ubuntu and Fedora: adds the signed NOCTURNE package repository (same steps as https://nocturne.ifsvivek.in/repo)
# and installs the packages with the distribution's package manager. Anything else, or --tarball / --prefix: the release tarballs,
# checked against the published sha256 and the ed25519 update signature, installed per user (~/.local) unless --prefix says otherwise.
# Every command is printed before it runs; sudo is used only for the system steps; --dry-run prints and changes nothing.
# Test hooks (scripts/test-get-nocturne.sh): OS_RELEASE, NOCTURNE_SITE, NOCTURNE_UPDATE_PUBKEY, NOCTURNE_FRESH, NOCTURNE_UID.
# The whole script is one function called on the last line, so a half-downloaded copy runs nothing.
# Package lists are space-separated words on purpose.
# shellcheck disable=SC2086
set -eu

SITE="${NOCTURNE_SITE:-https://nocturne.ifsvivek.in}"
KEY_ID=5204B42AF768DE210D4979E397FA02EFCF1A4E3B
# The public half of the update signing key (packaging/update/nocturne-update-key.pub), raw ed25519, base64.
UPDATE_PUBKEY="${NOCTURNE_UPDATE_PUBKEY:-L/hNtS+3IeUZKuzkvZCkqR4ARj7wFS8bUD97eAODPls=}"

say() { printf '%s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

# Interactive input comes from the terminal, because stdin is the script itself under `curl | sh`.
have_tty() { (: </dev/tty) 2>/dev/null; }

# ask "question" default(y|n) -> 0 for yes. --yes answers every question with yes, except those with a "no" default
# for optional things (extras, removing data), which --yes leaves alone.
ask() {
  if [ -n "$YES" ]; then [ "$2" = y ]; return; fi
  have_tty || { [ "$2" = y ]; return; }
  if [ "$2" = y ]; then hint="[Y/n]"; else hint="[y/N]"; fi
  printf '%s %s ' "$1" "$hint" >/dev/tty
  read -r a </dev/tty || a=""
  case "$a" in [yY]*) return 0 ;; [nN]*) return 1 ;; *) [ "$2" = y ] ;; esac
}

# run "command line": shown first, then run (not under --dry-run). Children get the terminal as stdin, never the script.
run() {
  say "  + $1"
  [ -n "$DRY" ] && return 0
  if have_tty; then sh -c "$1" </dev/tty; else sh -c "$1" </dev/null; fi
}

# present CMD...: true when the check passes; always false under NOCTURNE_FRESH (tests), so every step is printed.
present() { [ -z "${NOCTURNE_FRESH:-}" ] && "$@" >/dev/null 2>&1; }

distro_family() {
  f="${OS_RELEASE:-/etc/os-release}"
  [ -r "$f" ] || return 0
  ids=$(sed -n 's/^ID=//p;s/^ID_LIKE=//p' "$f" | tr -d "\"'" | tr '\n' ' ')
  for w in $ids; do
    case $w in
    arch | manjaro | cachyos | endeavouros) echo arch; return ;;
    debian | ubuntu) echo debian; return ;;
    fedora | rhel | centos) echo fedora; return ;;
    opensuse* | suse | sles) echo suse; return ;;
    esac
  done
}

# ---- choices -------------------------------------------------------------------------------------------------------
choose() {
  [ -z "$WANT" ] || return 0
  have_tty || die "nothing chosen and no terminal to ask on: pass --app, --server or --both"
  cat >/dev/tty <<'EOF'

NOCTURNE: what would you like to install?

  1) The desktop app (client): browse and play your media
  2) The server (headless): library manager, downloads, gateway, dashboard; runs without a screen
  3) Both

EOF
  while :; do
    printf 'Choose 1, 2 or 3: ' >/dev/tty
    read -r a </dev/tty || die "no answer"
    case $a in 1) WANT=app ;; 2) WANT=server ;; 3) WANT=both ;; *) continue ;; esac
    break
  done
}
want_app() { [ "$WANT" = app ] || [ "$WANT" = both ]; }
want_server() { [ "$WANT" = server ] || [ "$WANT" = both ]; }

# ---- package route (Arch, Debian/Ubuntu, Fedora) --------------------------------------------------------------------
repo_setup() {
  case $FAM in
  arch)
    present pacman-key --list-keys "$KEY_ID" || {
      run "curl -fsSL $SITE/repo/ARCH-GPG-KEY | ${S}pacman-key --add -"
      run "${S}pacman-key --lsign-key $KEY_ID"
    }
    present grep -q '^\[nocturne\]' /etc/pacman.conf ||
      run "printf '%s\\n' '' '[nocturne]' 'SigLevel = Required TrustedOnly' 'Server = $SITE/repo/arch/\$arch' | ${S}tee -a /etc/pacman.conf"
    ;;
  debian)
    present test -f /usr/share/keyrings/nocturne.gpg ||
      run "curl -fsSL $SITE/repo/NOCTURNE-GPG-KEY.gpg | ${S}tee /usr/share/keyrings/nocturne.gpg >/dev/null"
    present test -f /etc/apt/sources.list.d/nocturne.list ||
      run "echo 'deb [signed-by=/usr/share/keyrings/nocturne.gpg] $SITE/repo/deb stable main' | ${S}tee /etc/apt/sources.list.d/nocturne.list"
    ;;
  fedora)
    # mpv-libs (the app's video library) comes from RPM Fusion free.
    if want_app; then
      present rpm -q rpmfusion-free-release ||
        run "${S}dnf install${Y_DNF} https://mirrors.rpmfusion.org/free/fedora/rpmfusion-free-release-\$(rpm -E %fedora).noarch.rpm"
    fi
    present test -f /etc/yum.repos.d/nocturne.repo ||
      run "${S}dnf config-manager addrepo --from-repofile=$SITE/repo/rpm/nocturne.repo || ${S}dnf config-manager --add-repo $SITE/repo/rpm/nocturne.repo"
    ;;
  esac
}

pm_install() { # packages...
  case $FAM in
  arch) run "${S}pacman -Syu${Y_PAC} $*" ;;
  debian) run "${S}apt update && ${S}apt install${Y_APT} $*" ;;
  fedora) run "${S}dnf install${Y_DNF} $*" ;;
  suse) run "${S}zypper${Y_ZYP} install $*" ;;
  esac
}

pm_remove() {
  case $FAM in
  arch) run "${S}pacman -Rns${Y_PAC} $*" ;;
  debian) run "${S}apt remove${Y_APT} $*" ;;
  fedora) run "${S}dnf remove${Y_DNF} $*" ;;
  esac
}

pkg_installed() {
  case $FAM in
  arch) pacman -Qq "$1" ;;
  debian) dpkg -s "$1" 2>/dev/null | grep -q '^Status: install ok installed' ;;
  fedora) rpm -q "$1" ;;
  *) return 1 ;;
  esac >/dev/null 2>&1
}

install_repo() {
  say "Installing from the NOCTURNE package repository ($SITE/repo). Steps that need administrator rights use sudo."
  ask "Run these commands?" y || die "stopped, nothing changed"
  repo_setup
  pkgs=""
  want_app && pkgs="nocturne"
  want_server && pkgs="$pkgs nocturne-server"
  pm_install $pkgs
}

# ---- tarball route -------------------------------------------------------------------------------------------------
fetch() { curl -fsSL "$1" -o "$2" || die "could not download $1"; } # url file

# field of the linux-x86_64 entry of an update manifest
mfield() { # file field
  awk -v f="$2" '/"linux-x86_64"/ { on = 1 } on && index($0, "\"" f "\"") { sub(/^[^:]*: *"/, ""); sub(/".*/, ""); print; exit }' "$1"
}

sha256_of() { if command -v sha256sum >/dev/null 2>&1; then sha256sum "$1"; else shasum -a 256 "$1"; fi | cut -d' ' -f1; }

verify_sig() { # file base64-signature workdir
  if ! command -v openssl >/dev/null 2>&1 || ! openssl pkeyutl -help 2>&1 | grep -q rawin; then
    warn "openssl 3 is not available: the signature was not checked, only the sha256 from the manifest."
    return 0
  fi
  # raw 32-byte key wrapped in the fixed ed25519 SubjectPublicKeyInfo header
  { printf '\060\052\060\005\006\003\053\145\160\003\041\000'; printf '%s' "$UPDATE_PUBKEY" | base64 -d; } >"$3/key.der"
  printf '%s' "$2" | base64 -d >"$3/sig.bin"
  openssl pkeyutl -verify -rawin -pubin -keyform DER -inkey "$3/key.der" -in "$1" -sigfile "$3/sig.bin" >/dev/null 2>&1
}

tarball_install() { # app|server
  what=$1
  if [ "$what" = app ]; then manifest=stable.json; else manifest=server-stable.json; fi
  if [ -n "$DRY" ]; then
    say "  + (download $SITE/update/$manifest, fetch the linux-x86_64 tarball it names, check sha256 and the ed25519 signature)"
    say "  + ${S}env PREFIX=$PREFIX${YES:+ NOCTURNE_YES=1} ./install.sh${NODEPS:+ --no-deps}   (in the unpacked tarball; $what)"
    return 0
  fi
  [ "$(uname -m)" = x86_64 ] || die "the release tarballs are for x86_64 only (this is $(uname -m))"
  command -v curl >/dev/null 2>&1 || die "curl is required"
  say "  + curl -fsSL $SITE/update/$manifest"
  fetch "$SITE/update/$manifest" "$WORK/$manifest"
  url=$(mfield "$WORK/$manifest" url)
  sha=$(mfield "$WORK/$manifest" sha256)
  sig=$(mfield "$WORK/$manifest" signature)
  [ -n "$url" ] && [ -n "$sha" ] && [ -n "$sig" ] || die "$manifest has no linux-x86_64 release with a sha256 and a signature"
  case $url in https://*) ;; *) [ -n "${NOCTURNE_SITE:-}" ] || die "refusing a non-https download address: $url" ;; esac
  d="$WORK/$what"
  mkdir -p "$d"
  say "  + curl -fsSL $url"
  fetch "$url" "$d/release.tar.gz"
  [ "$(sha256_of "$d/release.tar.gz")" = "$sha" ] || die "sha256 mismatch for $url: not installing"
  verify_sig "$d/release.tar.gz" "$sig" "$d" || die "signature check failed for $url: not installing"
  say "  sha256 and signature verified"
  tar -xzf "$d/release.tar.gz" -C "$d" || die "could not unpack the tarball"
  dir=$(find "$d" -mindepth 1 -maxdepth 1 -type d | head -n 1)
  [ -f "$dir/install.sh" ] || die "the tarball has no install.sh"
  flags=""
  [ "$what" = app ] && flags="${NODEPS:+ --no-deps}"
  # The installer runs from the unpacked tarball; ${S} (sudo) only for a system-wide prefix.
  run "cd '$dir' && ${S}env PREFIX='$PREFIX'${YES:+ NOCTURNE_YES=1} ./install.sh$flags"
}

install_tarball() {
  say "Installing from the release tarballs into $PREFIX."
  ask "Go ahead?" y || die "stopped, nothing changed"
  WORK=$(mktemp -d)
  trap 'rm -rf "$WORK"' EXIT
  want_app && tarball_install app
  want_server && tarball_install server
  case ":$PATH:" in *":$PREFIX/bin:"*) ;; *) say "Note: $PREFIX/bin is not in your PATH; add it to start NOCTURNE by name." ;; esac
}

# ---- extras (server) -----------------------------------------------------------------------------------------------
extra_pkg() { # name -> package for $FAM, empty if none
  case $1:$FAM in
  ffmpeg:arch | ffmpeg:debian | ffmpeg:suse) echo ffmpeg ;;
  ffmpeg:fedora) echo ffmpeg-free ;;
  jellyfin-web:arch) echo jellyfin-web ;;
  cloudflared:arch) echo cloudflared ;;
  gvfs:arch | gvfs:fedora) echo gvfs-smb ;;
  gvfs:debian | gvfs:suse) echo gvfs-backends ;;
  esac
}

extras() {
  case $FAM in arch | debian | fedora | suse) ;; *) return 0 ;; esac
  [ -z "$YES" ] || return 0 # extras are never added without being asked for
  have_tty || return 0
  say ""
  say "Optional extras for the server (each is installed with your package manager, after you agree):"
  list=""
  for e in "ffmpeg|ffmpeg, for thumbnails and previews" "jellyfin-web|jellyfin-web, so Jellyfin phone apps work without a Jellyfin server" \
    "cloudflared|cloudflared, for the tunnel module" "gvfs|SMB share support (gvfs), to mount network shares without root"; do
    n=${e%%|*}
    p=$(extra_pkg "$n")
    if [ -z "$p" ]; then
      say "  $n: not packaged for your distribution; see docs/FEATURES.md#server for other ways."
      continue
    fi
    ask "  Install ${e#*|}?" n && list="$list $p"
  done
  [ -z "$list" ] || pm_install_only $list
}
pm_install_only() { # no repository set-up: the same installer, without -u on Arch
  case $FAM in
  arch) run "${S}pacman -S --needed${Y_PAC} $*" ;;
  *) pm_install "$@" ;;
  esac
}

# ---- after the install ---------------------------------------------------------------------------------------------
after() {
  say ""
  if want_server; then
    srv=nocturne-server
    [ -z "$TARBALL" ] || srv="$PREFIX/bin/nocturne-server"
    say "Server: start it as a service of your user, then open the dashboard (the link carries the one-time setup code)."
    if ask "Start the server now?" y; then
      run "$srv install"
      run "$srv open"
    else
      say "Later: $srv install && $srv open"
    fi
    say "Next: create the owner in the dashboard (http://127.0.0.1:8100), add a library folder, switch on the modules you want."
    say "On a machine without a screen: $srv install --linger keeps it running when you are logged out."
  fi
  if want_app; then
    say ""
    if [ -n "$TARBALL" ]; then say "App: start it from your launcher, or run $PREFIX/bin/nocturne (needs a Wayland session)."
    else say "App: start it from your launcher, or run: nocturne (needs a Wayland session)."; fi
    if want_server; then say "It finds the server on this computer by itself: Settings > NOCTURNE Servers."; fi
  fi
}

# ---- uninstall -----------------------------------------------------------------------------------------------------
uninstall() {
  [ -n "$WANT" ] || WANT=both
  say "Removing what this installer installs (${WANT})."
  pk=""
  # app first: its package depends on the server's
  if [ -n "$TARBALL" ]; then :; else
    want_app && pkg_installed nocturne && pk="nocturne"
    want_server && pkg_installed nocturne-server && pk="$pk nocturne-server"
  fi
  if [ -n "$pk" ]; then
    say "Installed packages: $pk"
    if want_server && pkg_installed nocturne-server; then run "nocturne-server uninstall || true"; fi
    ask "Remove them?" y && pm_remove $pk
  fi
  p=$PREFIX
  RS=$PM_S # sudo for a prefix outside $HOME, none for a per-user one
  case $p in "$HOME"/*) RS="" ;; esac
  if want_server && [ -x "$p/bin/nocturne-server" ]; then
    say "Server files under $p:"
    run "$p/bin/nocturne-server uninstall || true"
    ask "Remove them?" y && run "${RS}rm -rf '$p/bin/nocturne-server' '$p/share/licenses/nocturne-server'"
  fi
  if want_app && [ -x "$p/bin/nocturne" ]; then
    say "App files under $p:"
    ask "Remove them?" y && run "${RS}rm -rf '$p/bin/nocturne' '$p/bin/nocturne-gateway' '$p/share/applications/io.github.ifsvivek.nocturne.desktop' '$p/share/icons/hicolor/scalable/apps/nocturne.svg' '$p/share/icons/hicolor/48x48/apps/nocturne.png' '$p/share/icons/hicolor/128x128/apps/nocturne.png' '$p/share/icons/hicolor/256x256/apps/nocturne.png' '$p/share/icons/hicolor/512x512/apps/nocturne.png' '$p/share/metainfo/io.github.ifsvivek.nocturne.metainfo.xml' '$p/share/licenses/nocturne'"
  fi
  cfg="${XDG_CONFIG_HOME:-$HOME/.config}/nocturne"
  dat="${XDG_DATA_HOME:-$HOME/.local/share}/nocturne"
  if [ -d "$cfg" ] || [ -d "$dat" ]; then
    say "Your settings and data are still there: $cfg  $dat (library index, server database, downloads state). Signed-in server tokens stay in the system keyring."
    ask "Delete that settings folder and data too?" n && run "rm -rf '$cfg' '$dat'"
  fi
  case $FAM in
  arch) say "The [nocturne] section in /etc/pacman.conf and the signing key stay; remove them by hand if you want (pacman-key --delete $KEY_ID)." ;;
  debian) say "The repository entry stays: sudo rm /etc/apt/sources.list.d/nocturne.list /usr/share/keyrings/nocturne.gpg" ;;
  fedora) say "The repository entry stays: sudo rm /etc/yum.repos.d/nocturne.repo" ;;
  esac
  say "Done."
}

usage() {
  cat <<'EOF'
NOCTURNE installer.
  --app | --server | --both   what to install (asked when omitted)
  --yes, -y                   answer yes to the questions (optional extras are never added this way)
  --prefix DIR                install the release tarballs into DIR (system-wide, e.g. /usr/local, uses sudo; default per user: ~/.local)
  --tarball                   use the release tarballs even on Arch, Debian, Ubuntu and Fedora
  --no-deps                   tarball route: do not install the app's runtime libraries
  --dry-run                   print every command, change nothing
  --uninstall                 remove what this installer installed (asks before deleting your data)
  --help
EOF
}

main() {
  WANT="" YES="" DRY="" PREFIX="" TARBALL="" NODEPS="" UNINST="" PFX_GIVEN=""
  while [ $# -gt 0 ]; do
    case $1 in
    --app) WANT=app ;;
    --server) WANT=server ;;
    --both) WANT=both ;;
    --yes | -y) YES=1 ;;
    --dry-run) DRY=1 ;;
    --uninstall) UNINST=1 ;;
    --no-deps) NODEPS=1 ;;
    --tarball) TARBALL=1 ;;
    --prefix) [ $# -ge 2 ] || die "--prefix needs a directory"; PREFIX=$2; shift ;;
    --prefix=*) PREFIX=${1#--prefix=} ;;
    --help | -h) usage; exit 0 ;;
    *) usage >&2; die "unknown option: $1" ;;
    esac
    shift
  done
  [ -z "$PREFIX" ] || { PFX_GIVEN=1; TARBALL=1; }
  [ -n "$PREFIX" ] || PREFIX="${HOME:?}/.local"

  # Root is refused unless a system prefix was asked for: a user-level install as root would leave root-owned files in $HOME.
  uid="${NOCTURNE_UID:-$(id -u)}"
  if [ "$uid" = 0 ] && [ -z "$PFX_GIVEN" ]; then
    die "do not run this as root: it uses sudo itself for the system steps. For a system-wide tarball install as root, pass --prefix /usr/local."
  fi
  FAM=$(distro_family)
  # Package routes only for the families that have a repository; --tarball and --prefix choose the tarballs.
  case $FAM:$TARBALL in arch: | debian: | fedora:) ;; *) TARBALL=1 ;; esac

  # sudo only where the step is system-wide: the package manager, or a prefix outside $HOME. Root needs none.
  S="sudo "
  if [ "$uid" = 0 ]; then S=""; elif [ -n "$TARBALL" ]; then case $PREFIX in "$HOME"/*) S="" ;; esac; fi
  # Tarball route and the extras: sudo for the package manager regardless of the prefix.
  PM_S="sudo "; [ "$uid" != 0 ] || PM_S=""
  if [ -n "$YES" ]; then Y_PAC=" --noconfirm" Y_APT=" -y" Y_DNF=" -y" Y_ZYP=" --non-interactive"; else Y_PAC="" Y_APT="" Y_DNF="" Y_ZYP=""; fi

  if [ -z "$DRY" ] && { [ -n "$S" ] || [ -z "$TARBALL" ]; } && ! command -v sudo >/dev/null 2>&1; then die "sudo is needed for the system steps and was not found"; fi

  say "NOCTURNE installer${DRY:+ (dry run: nothing will be changed)}"
  if [ -n "$UNINST" ]; then uninstall; exit 0; fi
  choose
  [ "${WANT}" != "" ] || die "nothing chosen"
  if [ -n "$TARBALL" ]; then install_tarball; else install_repo; fi
  # Extras use the package manager: always sudo.
  S_SAVE=$S; S=$PM_S
  extras
  S=$S_SAVE
  after
}

main "$@"
