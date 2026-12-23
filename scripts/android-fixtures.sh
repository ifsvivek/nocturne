#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Records the gateway answers the Android client tests read (android/core/src/test/resources) from the throwaway server of scripts/android-test-server.sh; keys are removed. Writes them to the directory given.
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd); out=$(mkdir -p "$1" && cd "$1" && pwd)
# shellcheck source=scripts/android-env.sh
source "$here/android-env.sh"
# shellcheck source=/dev/null
source "$NA/run/server.env"
B=http://127.0.0.1:${NOCTURNE_TEST_URL##*:} OUT=$out NAME=$NOCTURNE_TEST_USER PW=$NOCTURNE_TEST_PASS python3 -I - <<'PY'
import json, os, re, urllib.request
B, who = os.environ["B"], 'MediaBrowser Client="fixtures", Device="x", DeviceId="fixtures", Version="1"'
def call(path, body=None, tok=None):
    h = {"Authorization": who + (f', Token="{tok}"' if tok else ""), "Content-Type": "application/json"}
    r = urllib.request.Request(B + path, None if body is None else json.dumps(body).encode(), h)
    return json.load(urllib.request.urlopen(r, timeout=60))
a = call("/Users/AuthenticateByName", {"Username": os.environ["NAME"], "Pw": os.environ["PW"]})
t, u = a["AccessToken"], a["User"]["Id"]
get = lambda p: call(p, tok=t)
def save(name, v):
    s = json.dumps(v, indent=1, ensure_ascii=False).replace(t, "KEY")
    # Ids are random per server and look like keys to the repository's secret scan.
    seen = {}
    s = re.sub(r"[0-9a-f]{32}", lambda m: seen.setdefault(m[0], f"id-{len(seen) + 1}"), s)
    assert "/home/" not in s, name
    open(os.path.join(os.environ["OUT"], name + ".json"), "w").write(s + "\n")
views = get("/UserViews")
films = next(v["Id"] for v in views["Items"] if v["CollectionType"] == "movies")
movies = get(f"/Items?Recursive=true&IncludeItemTypes=Movie&ParentId={films}&SortBy=SortName")
hs = next(m["Id"] for m in movies["Items"] if m["Name"] == "Harbour Signal")
show = get("/Items?Recursive=true&IncludeItemTypes=Series&SortBy=SortName")["Items"][0]["Id"]
save("views", views)
movies["Items"] = movies["Items"][:4]
save("movies", movies)
save("movie", get(f"/Items/{hs}"))
save("latest", get(f"/Items/Latest?ParentId={films}&Limit=2"))
ep = get(f"/Shows/{show}/Episodes"); ep["Items"] = ep["Items"][:3]
save("episodes", ep)
save("playback", call(f"/Items/{hs}/PlaybackInfo?UserId={u}", {"UserId": u, "EnableTranscoding": False, "DeviceProfile": {"SubtitleProfiles": [{"Format": "srt", "Method": "External"}]}}, t))
save("segments", get(f"/MediaSegments/{hs}"))
PY
ls -la "$out"
