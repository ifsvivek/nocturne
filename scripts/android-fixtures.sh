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
import json, os, re, urllib.error, urllib.request
B, who = os.environ["B"], 'MediaBrowser Client="fixtures", Device="x", DeviceId="fixtures", Version="1"'
def call(path, body=None, tok=None):
    h = {"Authorization": who + (f', Token="{tok}"' if tok else ""), "Content-Type": "application/json"}
    r = urllib.request.Request(B + path, None if body is None else json.dumps(body).encode(), h)
    b = urllib.request.urlopen(r, timeout=60).read()
    return json.loads(b) if b else None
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
def cut(v, n=2):
    v["Items"] = v["Items"][:n]
    return v
whole = lambda v: {**v, "TotalRecordCount": len(v["Items"])}
lst = lambda q: get("/Items?Recursive=true&" + q)
views = get("/UserViews")
films, shows = (next(v["Id"] for v in views["Items"] if v["CollectionType"] == k) for k in ("movies", "tvshows"))
find = lambda name: next(m["Id"] for m in lst("IncludeItemTypes=Movie")["Items"] if m["Name"] == name)
hs, glass, split, tracks = map(find, ("Harbour Signal", "Glass Harbour", "Split Reel", "Tracks Reel"))
show = next(s["Id"] for s in lst("IncludeItemTypes=Series")["Items"] if s["Name"] == "The Ashen Coast")
save("auth", {**a, "AccessToken": t})
save("public", call("/System/Info/Public"))
qc = call("/QuickConnect/Initiate", {})
save("quickconnect", {**qc, "Code": "123456"})
save("views", views)
save("movies", cut(lst(f"IncludeItemTypes=Movie&ParentId={films}&SortBy=SortName"), 4))
save("movie", get(f"/Items/{hs}"))
save("versions", get(f"/Items/{glass}"))
save("parts", get(f"/Videos/{split}/AdditionalParts"))
save("latest", get(f"/Items/Latest?ParentId={films}&Limit=2"))
save("series", get(f"/Items/{show}"))
save("seasons", get(f"/Shows/{show}/Seasons"))
eps = get(f"/Shows/{show}/Episodes")
call("/Sessions/Playing", {"ItemId": eps["Items"][2]["Id"], "PositionTicks": 0}, t)
call("/Sessions/Playing/Stopped", {"ItemId": eps["Items"][2]["Id"], "PositionTicks": 40_000_000}, t)
call(f"/UserPlayedItems/{eps['Items'][1]['Id']}", {}, t)
save("episodes", whole(cut(eps, 3)))
save("resume", get("/UserItems/Resume?MediaTypes=Video&Limit=20"))
save("nextup", get("/Shows/NextUp?Limit=20&EnableResumable=false"))
save("genres", get(f"/Genres?ParentId={films}"))
save("similar", cut(get(f"/Items/{hs}/Similar?Limit=12")))
save("extras", get(f"/Items/{glass}/SpecialFeatures"))
save("trailers", get(f"/Items/{glass}/LocalTrailers"))
save("search", cut(lst("SearchTerm=reel&IncludeItemTypes=Movie,Series,Episode,BoxSet&Limit=60")))
person = next(p for p in get(f"/Items/{show}")["People"])["Id"]
save("person", cut(lst(f"PersonIds={person}&IncludeItemTypes=Movie,Series")))
box = lst("IncludeItemTypes=BoxSet")
save("boxsets", box)
save("boxset", get(f"/Items?ParentId={box['Items'][0]['Id']}&Limit=500"))
made = call("/Playlists", {"Name": "Fixture list", "UserId": u, "Ids": [hs]}, t)
save("created", made)
save("playlists", lst("IncludeItemTypes=Playlist"))
save("playlist", get(f"/Playlists/{made['Id']}/Items"))
ask = lambda i: call(f"/Items/{i}/PlaybackInfo?UserId={u}", {"UserId": u, "EnableTranscoding": False, "DeviceProfile": {"SubtitleProfiles": [{"Format": f, "Method": "External"} for f in ("srt", "vtt", "ass")]}}, t)
save("playback", ask(hs))
save("playback-tracks", ask(tracks))
save("segments", get(f"/MediaSegments/{hs}"))
# What a refusal looks like, with the headers that matter to a client.
errors = {}
def refused(name, path, body=None, tok=None):
    try:
        call(path, body, tok)
        errors[name] = {"code": 200}
    except urllib.error.HTTPError as e:
        errors[name] = {"code": e.code, "retry": e.headers.get("Retry-After") is not None, "type": e.headers.get("Content-Type"), "body": e.read().decode()[:300]}
refused("no token", "/UserViews")
refused("bad token", "/UserViews", tok="no")
refused("unknown item", "/Items/" + "0" * 32, tok=t)
for _ in range(7):
    refused("login", "/Users/AuthenticateByName", {"Username": "fixture-nobody", "Pw": "x"})
    if errors["login"]["code"] == 429: break
save("errors", errors)
PY
ls -la "$out"
