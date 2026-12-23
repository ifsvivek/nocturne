#!/usr/bin/env bash
# Throwaway debug nocturne-server for dashboard shots: scripts/capture/server.sh BIN WORKDIR MEDIA_DIR  (port 18760, never 8099/8100).
# Fake downloads/requests (NOCTURNE_SERVER_FAKE=1, debug builds only). Prints the PID; kill that PID when done.
set -euo pipefail
BIN=$1 D=$2 M=$3
mkdir -p "$D"/{config/nocturne,data,state,cache,run,work,dl}; chmod 700 "$D/run"; cd "$D/work"
export XDG_CONFIG_HOME=$D/config XDG_DATA_HOME=$D/data XDG_STATE_HOME=$D/state XDG_CACHE_HOME=$D/cache XDG_RUNTIME_DIR=$D/run NOCTURNE_KEYRING_SERVICE=nocturne-test-shots NOCTURNE_SERVER_FAKE=1 NOCTURNE_JF_URL= NOCTURNE_JF_TOKEN=
unset DBUS_SESSION_BUS_ADDRESS
printf '[http]\nport = 18760\n[library]\nenabled = true\n[downloads]\nenabled = true\ndir = "%s/dl"\n[requests]\nenabled = true\n' "$D" > "$D/config/nocturne/server.toml"
setsid nohup "$BIN" serve > "$D/server.log" 2>&1 < /dev/null &
echo $!
