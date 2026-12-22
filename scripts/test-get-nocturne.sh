#!/bin/sh
# Offline test of scripts/get-nocturne.sh: --dry-run per distro and choice with fake os-release files, and the real tarball path
# (manifest, sha256, ed25519 signature, install, uninstall) against release files served from a loopback HTTP server into a temp HOME.
# Needs sh, openssl 3, python3, tar, curl. Touches nothing outside a temp directory.
# shellcheck disable=SC2015,SC2016
set -eu
here=$(cd "$(dirname "$0")" && pwd)
root=$(dirname "$here")
G="$here/get-nocturne.sh"
T=$(mktemp -d)
SRV=""
trap '[ -z "$SRV" ] || kill "$SRV" 2>/dev/null || true; rm -rf "$T"' EXIT
fail=0
ok() { printf 'ok   %s\n' "$1"; }
bad() { printf 'FAIL %s\n' "$1"; fail=1; }
has() { # name text pattern
  if printf '%s\n' "$2" | grep -qF -- "$3"; then ok "$1: $3"; else bad "$1: missing: $3"; fi
}
hasnt() { if printf '%s\n' "$2" | grep -qF -- "$3"; then bad "$1: unexpected: $3"; else ok "$1: no $3"; fi; }

export HOME="$T/home"; mkdir -p "$HOME"
os() { printf 'ID=%s\n%s\n' "$1" "${2:+ID_LIKE=$2}" >"$T/os-$1"; echo "$T/os-$1"; }
dry() { f_=$1; shift; OS_RELEASE=$f_ NOCTURNE_FRESH=1 sh "$G" --dry-run "$@" </dev/null 2>&1; }

for d in arch ubuntu fedora; do
  f=$(os "$d" "$([ "$d" = ubuntu ] && echo debian)")
  for c in --app --server --both; do
    out=$(dry "$f" "$c")
    n="$d $c"
    case $d in
    arch)
      has "$n" "$out" "pacman-key --add -"; has "$n" "$out" "pacman-key --lsign-key 5204B42AF768DE210D4979E397FA02EFCF1A4E3B"
      has "$n" "$out" "'SigLevel = Required TrustedOnly' 'Server = https://nocturne.ifsvivek.in/repo/arch/\$arch'"
      case $c in --app) has "$n" "$out" "pacman -Syu nocturne";; --server) has "$n" "$out" "pacman -Syu nocturne-server";; *) has "$n" "$out" "pacman -Syu nocturne nocturne-server";; esac ;;
    ubuntu)
      has "$n" "$out" "NOCTURNE-GPG-KEY.gpg | sudo tee /usr/share/keyrings/nocturne.gpg"
      has "$n" "$out" "deb [signed-by=/usr/share/keyrings/nocturne.gpg] https://nocturne.ifsvivek.in/repo/deb stable main"
      case $c in --app) has "$n" "$out" "sudo apt install nocturne";; --server) has "$n" "$out" "sudo apt install nocturne-server";; *) has "$n" "$out" "sudo apt install nocturne nocturne-server";; esac ;;
    fedora)
      has "$n" "$out" "--from-repofile=https://nocturne.ifsvivek.in/repo/rpm/nocturne.repo"
      case $c in --app) has "$n" "$out" "rpmfusion-free-release"; has "$n" "$out" "sudo dnf install nocturne";;
        --server) hasnt "$n" "$out" "rpmfusion"; has "$n" "$out" "sudo dnf install nocturne-server";;
        *) has "$n" "$out" "rpmfusion-free-release"; has "$n" "$out" "sudo dnf install nocturne nocturne-server";; esac ;;
    esac
    case $c in --app) hasnt "$n" "$out" "nocturne-server install";; *) has "$n" "$out" "nocturne-server install"; has "$n" "$out" "nocturne-server open";; esac
    case $c in --server) hasnt "$n" "$out" "finds the server";; --both) has "$n" "$out" "Settings > NOCTURNE Servers";; esac
  done
done

# Unknown distribution, and --tarball / --prefix: the tarball plan; a system prefix uses sudo, the per-user default does not.
f=$(os plan9)
out=$(dry "$f" --both); has tarball "$out" "update/stable.json"; has tarball "$out" "PREFIX=$HOME/.local"; hasnt tarball "$out" "sudo env"
out=$(OS_RELEASE=$f sh "$G" --dry-run --app --prefix /usr/local </dev/null 2>&1); has system-prefix "$out" "sudo env PREFIX=/usr/local"
out=$(dry "$(os arch)" --tarball --app); has forced-tarball "$out" "stable.json"
# no choice and no terminal: refuse; root: refuse unless --prefix
setsid sh "$G" --dry-run </dev/null >/dev/null 2>&1 && bad "no choice accepted" || ok "no choice and no terminal: refused"
out=$(NOCTURNE_UID=0 sh "$G" --dry-run --app 2>&1 </dev/null || true); has root "$out" "do not run this as root"
out=$(NOCTURNE_UID=0 OS_RELEASE=$f sh "$G" --dry-run --app --prefix /usr/local 2>&1 </dev/null); hasnt root-prefix "$out" "sudo"
out=$(sh "$G" --bogus 2>&1 </dev/null || true); has option "$out" "unknown option"

# ---- real tarball path ----
site="$T/site"; rel="$T/rel"; mkdir -p "$site/update" "$rel"
openssl genpkey -algorithm ed25519 -out "$T/k.pem" 2>/dev/null
openssl pkey -in "$T/k.pem" -pubout -outform DER 2>/dev/null | tail -c 32 | base64 -w0 >"$T/pub"
mk() { # app|server version
  name="nocturne-$2-x86_64-linux"; [ "$1" = app ] || name="nocturne-server-$2-x86_64-linux"
  d="$T/pack/$name"; mkdir -p "$d"
  if [ "$1" = app ]; then
    printf '#!/bin/sh\nPREFIX=${PREFIX:-/usr/local}\ninstall -Dm755 nocturne "$PREFIX/bin/nocturne"\necho "fake app install, args: $*"\n' >"$d/install.sh"
    printf '#!/bin/sh\necho app\n' >"$d/nocturne"
  else
    cp "$root/packaging/install-server.sh" "$d/install.sh"
    printf '#!/bin/sh\necho "fake nocturne-server $*"\n' >"$d/nocturne-server"
    echo lic >"$d/LICENSE"; echo notices >"$d/THIRD_PARTY_NOTICES.md"
  fi
  chmod +x "$d"/*
  tar -czf "$rel/$name.tar.gz" -C "$T/pack" "$name"
  f="$rel/$name.tar.gz"
  sig=$(openssl pkeyutl -sign -rawin -inkey "$T/k.pem" -in "$f" | base64 -w0)
  sha=$(sha256sum "$f" | cut -d' ' -f1)
  m=stable.json; [ "$1" = app ] || m=server-stable.json
  printf '{\n  "version": "%s",\n  "platforms": {\n    "linux-x86_64": {\n      "url": "%s/rel/%s.tar.gz",\n      "size": 1,\n      "sha256": "%s",\n      "signature": "%s"\n    }\n  }\n}\n' "$2" "http://127.0.0.1:$PORT" "$name" "$sha" "$sig" >"$site/update/$m"
}
PORT=$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1",0)); print(s.getsockname()[1])')
mkdir -p "$T/www"; ln -s "$site/update" "$T/www/update"; ln -s "$rel" "$T/www/rel"
mk app 9.9.9; mk server 9.9.8
python3 -I -m http.server "$PORT" --bind 127.0.0.1 --directory "$T/www" >/dev/null 2>&1 &
SRV=$!
sleep 1
run() { NOCTURNE_SITE="http://127.0.0.1:$PORT" NOCTURNE_UPDATE_PUBKEY=$(cat "$T/pub") OS_RELEASE=$f sh "$G" "$@" </dev/null 2>&1; }
out=$(run --both --yes) || { printf '%s\n' "$out"; bad "tarball install failed"; }
has install "$out" "sha256 and signature verified"
[ -x "$HOME/.local/bin/nocturne" ] && ok "app installed" || bad "app missing"
[ -x "$HOME/.local/bin/nocturne-server" ] && ok "server installed" || bad "server missing"
has install "$out" "fake nocturne-server install"
out=$(run --both --yes) && ok "idempotent rerun" || bad "rerun failed"
# a wrong key and a tampered file are refused
out=$(NOCTURNE_SITE="http://127.0.0.1:$PORT" NOCTURNE_UPDATE_PUBKEY="L/hNtS+3IeUZKuzkvZCkqR4ARj7wFS8bUD97eAODPls=" OS_RELEASE=$f sh "$G" --server --yes --prefix "$T/other" </dev/null 2>&1) && bad "wrong key accepted" || has wrong-key "$out" "signature check failed"
printf 'x' >>"$rel/nocturne-server-9.9.8-x86_64-linux.tar.gz"
out=$(run --server --yes --prefix "$T/other") && bad "tampered file accepted" || has tampered "$out" "sha256 mismatch"
[ ! -e "$T/other/bin" ] && ok "nothing installed after a failed check" || bad "files left after a failed check"
out=$(run --uninstall --both --yes) || bad "uninstall failed"
[ ! -e "$HOME/.local/bin/nocturne" ] && [ ! -e "$HOME/.local/bin/nocturne-server" ] && ok "uninstalled" || bad "files left after uninstall"

[ "$fail" = 0 ] && echo "all passed" || { echo "FAILED"; exit 1; }
