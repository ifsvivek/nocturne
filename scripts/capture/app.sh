#!/usr/bin/env bash
# App screenshots on a build server, from a synced tree with a debug build (scripts/remote-ci.sh cargo build -p nocturne-app):
#   MEDIA=/tmp/media BIN=<target>/debug/nocturne scripts/capture/app.sh NAME MODE ACCENT GLASS KEYS DELAYS
# MODE dark|light|system, ACCENT red|blue|..., GLASS true|false, KEYS a NOCTURNE_KEYS list (crates/app/src/snap.rs), DELAYS the NOCTURNE_SNAP_AFTER_MS list.
# Private D-Bus session, private runtime dir and a virtual kwin_wayland; throwaway XDG dirs and keyring service, no server configured.
# Window captures (NOCTURNE_SNAP) land in OUT (default $PWD/dist/shots) as NAME.png, NAME-2.png, ...; set PRE to a shell snippet run once the
# compositor is up (for the player: a background `kshot.py` call, because libmpv's video is a subsurface that window captures do not contain).
# EXTRA adds lines to settings.toml; ENVX adds `export` lines for the app (NOCTURNE_SEERR_URL, NOCTURNE_TMDB_URL, ...).
set -u
OUT=${OUT:-$PWD/dist/shots}; N=$1; D=/tmp/nocturne-shots-$N; rm -rf "$D"; mkdir -p "$D"/{config/nocturne,data,cache,state,rt,work} "$OUT"; chmod 700 "$D/rt"
printf 'version = 4\nonboarding = 2\nmode = "%s"\naccent = "%s"\nglass = %s\n%s\n' "$2" "$3" "$4" "${EXTRA:-}" > "$D/config/nocturne/settings.toml"
printf 'version = 2\nnext_id = 2\n[[profile]]\nid = 1\nlabel = "Films"\nkind = "local"\nroots = ["%s/Movies", "%s/Shows"]\n' "$MEDIA" "$MEDIA" > "$D/config/nocturne/sources.toml"
# Every window maximised and undecorated: captures are the full 1600x900 app, no title bar.
printf '[General]\ncount=1\nrules=1\n\n[1]\nDescription=shots\nmaximizehoriz=true\nmaximizehorizrule=2\nmaximizevert=true\nmaximizevertrule=2\nnoborder=true\nnoborderrule=2\nwmclassmatch=0\n' > "$D/config/kwinrulesrc"
cat > "$D/in.sh" <<I
KWIN_SCREENSHOT_NO_PERMISSION_CHECKS=1 kwin_wayland --virtual --width 1600 --height 900 --no-lockscreen --no-global-shortcuts --socket nb-shot > $D/kwin.log 2>&1 & K=\$!
for i in \$(seq 40); do [ -S $D/rt/nb-shot ] && break; sleep .25; done; sleep 1; cd $D/work
export WAYLAND_DISPLAY=nb-shot DISPLAY=
# A private Secret Service for the keyring (throwaway data dir): sign-ins need somewhere to keep the token.
echo -n x | gnome-keyring-daemon --unlock --components=secrets > /dev/null 2>&1
${ENVX:-:}
${PRE:-:}
timeout ${TMO:-45} ${BIN} > $D/app.log 2>&1
kill \$K
I
env -u WAYLAND_DISPLAY -u DISPLAY XDG_CONFIG_HOME=$D/config XDG_DATA_HOME=$D/data XDG_CACHE_HOME=$D/cache XDG_STATE_HOME=$D/state XDG_RUNTIME_DIR=$D/rt NOCTURNE_KEYRING_SERVICE=nocturne-test-shots NOCTURNE_JF_URL= NOCTURNE_JF_TOKEN= NOCTURNE_KEYS="$5" NOCTURNE_SNAP=$OUT/$N.png NOCTURNE_SNAP_AFTER_MS=$6 QT_QPA_PLATFORM= GVFS_DISABLE_FUSE=1 dbus-run-session -- bash "$D/in.sh" > "$D/bus.log" 2>&1
grep -v xkb "$D/app.log" | tail -${LOG:-3}; rm -rf "$D"
