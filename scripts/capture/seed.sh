#!/usr/bin/env bash
# After scripts/capture/server.sh: create the first user, add the demo libraries and titles, scan, and queue a few downloads (fake engine).
#   seed.sh WORKDIR MEDIA_DIR  -> writes WORKDIR/token and WORKDIR/password (throwaway, mode 600).
set -euo pipefail
D=$1 M=$2 U=http://127.0.0.1:18760/api/v1
for i in $(seq 30); do curl -fsS $U/status >/dev/null 2>&1 && break; sleep 1; done
PW=demo-$(head -c9 /dev/urandom | base64 | tr -dc a-z0-9)x9; umask 077
CODE=$(cat "$D/data/nocturne/server/setup-code")
TOK=$(curl -fsS -X POST $U/setup -H 'content-type: application/json' -d "{\"username\":\"demo\",\"password\":\"$PW\",\"code\":\"$CODE\"}" | jq -r .token)
echo "$TOK" > "$D/token"; echo "$PW" > "$D/password"
api() { curl -fsS -X "$1" -H "authorization: Bearer $TOK" -H 'content-type: application/json' ${3:+-d "$3"} "$U$2"; }
# The libraries start on empty folders so no scan guesses names before the titles exist; the real roots are set afterwards.
mkdir -p "$D/empty1" "$D/empty2"
for x in "Films movie 1" "Series series 2"; do set -- $x
  api POST /library/libraries "{\"name\":\"$1\",\"kind\":\"$2\",\"root\":\"$D/empty$3\",\"mode\":\"existing\"}" >/dev/null
done
# Titles first (the scan matches folders to monitored titles), named and dated like their folders.
for kind in movie series; do
  [ $kind = movie ] && { lib=1 sub=Movies mon='"all"'; } || { lib=2; sub=Shows mon='"none"'; }  # shows are not searched: the fake engine cannot import their episodes
  prof=$(api GET /library/profiles | jq "[.[]|select(.kind==\"$kind\")][0].id")
  for f in "$M/$sub"/*/; do n=$(basename "$f"); case "$n" in "Paper Lanterns"*|"Echo Parade"*) continue;; esac; name=${n% (*}; yr=$(echo "$n" | sed -n 's/.*(\([0-9]\{4\}\)).*/\1/p')
    api POST /library/titles "$(jq -nc --arg k $kind --arg n "$name" --argjson y "${yr:-null}" --argjson p "$prof" --argjson l $lib --argjson m "$mon" '{kind:$k,name:$n,year:$y,ids:{},profile:$p,library:$l,monitor:$m,search:false}')" >/dev/null || true
  done
done
for x in "1 Movies" "2 Shows"; do set -- $x
  api PUT /library/libraries/$1 "$(api GET /library/libraries | jq -c --argjson i $1 --arg r "$M/$2" '[.[]|select(.id==$i)][0]|.root=$r')" >/dev/null
done
api POST /library/indexers '{"def":{"name":"Demo indexer","protocol":"torrent","url":"http://127.0.0.1:9/torznab/","kinds":["movie","series"],"enabled":true}}' >/dev/null
# Two requests: their folders (artwork, no file) exist but no title does yet, so the request creates it and the scan matches the folder.
for x in "movie|Paper Lanterns|2025" "movie|Echo Parade|2026"; do IFS='|' read k n y <<<"$x"
  api POST /requests "$(jq -nc --arg k $k --arg n "$n" --argjson y $y '{kind:$k,name:$n,year:$y}')" >/dev/null || true
done
for i in 1 2; do api POST /library/libraries/$i/scan >/dev/null; done
# Invented people for the Users page (random throwaway passwords).
for x in "mara|admin|" "jonas|member|" "ilka|library_manager|" "teo|restricted|10" "wren|guest|" "odessa|member|"; do IFS='|' read n r a <<<"$x"
  api POST /users "$(jq -nc --arg n "$n" --arg r "$r" --arg a "$a" --arg p "$(head -c12 /dev/urandom | base64 | tr -dc a-z0-9)x9x9x9" '{name:$n,password:$p,roles:[$r]} + (if $a=="" then {} else {max_age:($a|tonumber)} end)')" >/dev/null || true
done
sleep 15; echo seeded
