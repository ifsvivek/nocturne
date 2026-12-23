#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# A throwaway nocturne-server for the Android tests: loopback only, its own directories, no keyring, a generated demo library. The emulator reaches it at 10.0.2.2.
#   scripts/android-test-server.sh start     needs `cargo build -p nocturne-server --locked`; prints the gateway's address
#   scripts/android-test-server.sh stop      ends it by its PID (the media stays for the next start)
#   scripts/android-test-server.sh restart   the same server again, with its data: accounts and watched state stay
# The user `demo` and a random password are written to ~/nocturne-android/run/server.env (mode 600).
# NOCTURNE_TEST_INSTANCE=2 is a second server beside it (ports 18199 and 18200, run/server2.env) with one library of 1,300 films, for paging and for switching servers.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
bin=${NOCTURNE_SERVER_BIN:-${CARGO_TARGET_DIR:-$here/../target}/debug/nocturne-server}
# shellcheck source=scripts/android-env.sh
source "$here/android-env.sh"
n=${NOCTURNE_TEST_INSTANCE:-}
port=18099 api=18100 run="$NA/run" media="$NA/media"
[ -z "$n" ] || port=18199 api=18200
d="$run/server$n"
stop() {
  [ -f "$run/server$n.pid" ] || return 0
  pid=$(cat "$run/server$n.pid")
  if grep -qa nocturne-server "/proc/$pid/cmdline" 2>/dev/null; then kill "$pid"; timeout 20 tail --pid="$pid" -f /dev/null || kill -9 "$pid"; fi
  rm -f "$run/server$n.pid"
}
[ "${1:-}" = stop ] && { stop; exit 0; }
up() { for _ in $(seq 60); do curl -fsS -m 2 "$1" >/dev/null 2>&1 && return 0; sleep 0.5; done; echo "no answer from $1" >&2; tail -20 "$run/server$n.log" >&2; exit 1; }
serve() {
  cd "$d/work"
  env -u DISPLAY -u WAYLAND_DISPLAY XDG_CONFIG_HOME="$d/config" XDG_DATA_HOME="$d/data" XDG_CACHE_HOME="$d/cache" XDG_RUNTIME_DIR="$d/runtime" DBUS_SESSION_BUS_ADDRESS=disabled: \
    NOCTURNE_KEYRING_SERVICE=nocturne-android-test NOCTURNE_JF_URL= NOCTURNE_JF_TOKEN= setsid nohup "$bin" serve </dev/null >>"$run/server$n.log" 2>&1 &
  echo $! >"$run/server$n.pid"
  up "http://127.0.0.1:$api/api/v1/health"
}
if [ "${1:-}" = restart ]; then
  stop; serve; up "http://127.0.0.1:$port/System/Info/Public"; echo "restarted"; exit 0
fi
[ "${1:-}" = start ] || { echo "usage: $0 start|stop|restart" >&2; exit 2; }
stop
for p in $port $api; do ! ss -ltnH "sport = :$p" | grep -q . || { echo "port $p is taken" >&2; exit 1; }; done

if [ ! -f "$media/done" ]; then
  [ -x "$NA/venv/bin/python" ] || { python3 -m venv "$NA/venv"; "$NA/venv/bin/pip" -q install numpy pillow; }
  mkdir -p "$media"
  "$NA/venv/bin/python" "$here/demo_assets.py" "$media"
  m="$media/media/Movies"
  # A longer H.264/AAC film with an intro chapter and a subtitle file beside it.
  t="$m/Harbour Signal (2025)"; mkdir -p "$t"
  printf ';FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1\nSTART=0\nEND=30\ntitle=Intro\n[CHAPTER]\nTIMEBASE=1/1\nSTART=30\nEND=100\ntitle=The Pier\n[CHAPTER]\nTIMEBASE=1/1\nSTART=100\nEND=120\ntitle=Credits\n' >"$run/chapters"
  ffmpeg -v error -y -f lavfi -i testsrc2=s=1280x720:r=24:d=120 -f lavfi -i sine=f=220:d=120 -i "$run/chapters" -map 0:v -map 1:a -map_metadata 2 -map_chapters 2 \
    -c:v libx264 -preset veryfast -pix_fmt yuv420p -g 48 -c:a aac -metadata:s:a:0 language=eng -movflags +faststart "$t/Harbour Signal (2025).mp4"
  for i in $(seq 0 11); do printf '%d\n00:%02d:%02d,000 --> 00:%02d:%02d,500\nSubtitle line %d\n\n' $((i + 1)) $((i * 10 / 60)) $((i * 10 % 60)) $((i * 10 / 60)) $((i * 10 % 60 + 9)) $((i + 1)); done >"$t/Harbour Signal (2025).en.srt"
  printf '<movie><title>Harbour Signal</title><year>2025</year><plot>A lamp on the pier answers questions nobody asked.</plot><genre>Drama</genre></movie>\n' >"$t/Harbour Signal (2025).nfo"
  # A codec no Android device decodes.
  t="$m/Unplayable Reel (2013)"; mkdir -p "$t"
  ffmpeg -v error -y -f lavfi -i testsrc2=s=640x360:r=24:d=10 -c:v ffv1 "$t/Unplayable Reel (2013).mkv"
  printf '<movie><title>Unplayable Reel</title><year>2013</year><plot>A reel in a format of its own.</plot><genre>Documentary</genre></movie>\n' >"$t/Unplayable Reel (2013).nfo"
  touch "$media/done"
fi
[ -f "$media/done-qa" ] || { "$here/android-qa-media.sh" "$media/media"; touch "$media/done-qa"; }
if [ -n "$n" ] && [ ! -f "$NA/media-big/done" ]; then
  # One tiny clip under 1,300 names.
  m="$NA/media-big/media/Archive"; mkdir -p "$m"
  ffmpeg -v error -y -f lavfi -i testsrc2=s=160x90:r=5:d=2 -c:v libx264 -pix_fmt yuv420p "$NA/media-big/clip.mp4"
  for i in $(seq -w 1 1300); do ln -f "$NA/media-big/clip.mp4" "$m/Reel $i (2001).mp4"; done
  touch "$NA/media-big/done"
fi

rm -rf "$d"; mkdir -p "$d"/{config/nocturne,data,cache,runtime,work}; chmod 700 "$d/runtime"
printf 'version = 1\n[http]\nbinding = "local"\nport = %d\n[library]\nenabled = true\ngenerate_thumbnails = %s\n[requests]\nenabled = true\n[gateway]\nenabled = true\nbinding = "local"\nport = %d\nannounce = false\nremote_control = true\n' $api "$([ -z "$n" ] && echo true || echo false)" $port >"$d/config/nocturne/server.toml"
pw=$(head -c 12 /dev/urandom | base64 | tr -dc A-Za-z0-9)
: >"$run/server$n.log"
serve
tok=$(curl -fsS "http://127.0.0.1:$api/api/v1/setup" -H 'Content-Type: application/json' \
  -d "{\"username\":\"demo\",\"password\":\"$pw\",\"code\":\"$(cat "$d/data/nocturne/server/setup-code")\"}" | python3 -Ic 'import json,sys; print(json.load(sys.stdin)["token"])')
libs="Movies:movie Shows:series"; [ -z "$n" ] || { libs=Archive:movie; media="$NA/media-big"; }
for l in $libs; do
  curl -fsS "http://127.0.0.1:$api/api/v1/library/libraries" -H "Authorization: Bearer $tok" -H 'Content-Type: application/json' \
    -d "{\"name\":\"${l%:*}\",\"kind\":\"${l#*:}\",\"mode\":\"existing\",\"root\":\"$media/media/${l%:*}\"}" >/dev/null
done
up "http://127.0.0.1:$port/System/Info/Public"
(umask 077; printf 'NOCTURNE_TEST_URL=http://10.0.2.2:%d\nNOCTURNE_TEST_USER=demo\nNOCTURNE_TEST_PASS=%s\n' $port "$pw" >"$run/server$n.env")
echo "gateway on 127.0.0.1:$port"
