#!/usr/bin/env bash
# The app scenes without a server: scripts/remote-ci.sh 'MEDIA=/tmp/media BIN=$CARGO_TARGET_DIR/debug/nocturne bash scripts/capture/scenes.sh [scene...]'
# Output: dist/shots/<scene>*.png (pull with scripts/remote-ci.sh --pull dist/shots <dir>). Dark, red accent, glass on unless the scene says otherwise.
# The debug build on a software renderer shows blurred placeholders until the artwork has loaded (about 12 s), so every capture waits.
A=scripts/capture/app.sh; K=$PWD/scripts/capture/kshot.py
want() { [ -z "$WANT" ] && return 0; for w in $WANT; do [ "$w" = "$S" ] && return 0; done; return 1; }
WANT="$*"
S=home;     want && TMO=50 $A home dark red true "" 30000
S=home-rows; want && TMO=50 $A home-rows dark red true "down@26000,down@26300,down@26600" 30000
S=movies;   want && $A movies dark red true "open-movies@9000" 15000
S=shows;    want && $A shows dark red true "open-shows@9000" 15000
S=detail;   want && TMO=50 $A detail dark red true "open-movies@9000,enter@12000" 30000
S=show;     want && TMO=50 $A show dark red true "open-shows@9000,enter@12000,down@18000,down@18300,down@18600" 26000
S=search;   want && TMO=45 $A search dark red true "open-movies@9000,open-search@12000,search-ash@13000" 30000
S=mystuff;  want && TMO=50 $A mystuff dark red true "smart-menu@26000" 30000
S=appearance; want && $A appearance dark red true "open-settings@9000,settings-sec-1@10000" 13000
S=sources; want && $A sources dark red true "open-settings@9000,settings-sec-4@10000" 13000
S=general; want && $A general dark red true "open-settings@9000,settings-sec-0@10000" 13000
S=home-light; want && TMO=50 $A home-light light red true "" 30000
# The video is a subsurface that window captures do not contain: take compositor frames (the whole 1600x900 screen, the window is maximised).
S=player;   want && PRE="(sleep 27; for t in 1 2 3 4; do python3 $K $PWD/dist/shots/player-k\$t.png; sleep 2; done) > /tmp/ws-kshot.log 2>&1 &" TMO=45 $A player dark red true "open-movies@9000,enter@12000,enter@15000,space@25500" 20000
# Requests and Discover against scripts/mock-requests.py (invented TMDB and Seerr data on loopback 5871-5874), started beforehand.
SE="export NOCTURNE_SEERR_URL=http://127.0.0.1:5872 NOCTURNE_SEERR_USER=demo NOCTURNE_SEERR_PASS=demo NOCTURNE_TMDB_URL=http://127.0.0.1:5871 NOCTURNE_TMDB_IMG_URL=http://127.0.0.1:5871/img/"
S=requests; want && EXTRA="seerr_requests = true" ENVX="$SE" TMO=55 $A requests dark red true "open-seerr@9000,seerr-fill@10000,seerr-signin@11000,seerr-close@13500,open-requests@14500,seerr-ask-movie-9105@16000,seerr-confirm@17500,request-close@19000,seerr-ask-movie-9104@20000,seerr-confirm@21500,request-close@23000,seerr-ask-movie-9107@24000,seerr-confirm@25500,request-close@27000" 33000
S=discover; want && EXTRA="seerr_requests = true" ENVX="$SE" TMO=55 $A discover dark red true "open-seerr@9000,seerr-fill@10000,seerr-signin@11000,seerr-close@13500,open-requests@14500,discover@16000" 30000,40000
# The app's server pages against the throwaway server of scripts/capture/server.sh on 127.0.0.1:18760 (user demo, password in /tmp/ws-srv-d/password).
SV="export NOCTURNE_SERVER_URL=http://127.0.0.1:18760 NOCTURNE_SERVER_USER=demo NOCTURNE_SERVER_PASS=$(cat /tmp/ws-srv-d/password 2>/dev/null)"
S=server-library; want && ENVX="$SV" $A server-library dark red true "open-settings@9000,settings-sec-8@10000,server-fill@11000,server-check@12000,server-signin@14000,server-library@17000" 22000
# Two missing titles are searched while the page opens, so the Downloads page shows transfers under way (the fake engine finishes one in a few polls).
ADD='for n in "Harbour Lantern" "Cold Meridian"; do curl -s -X POST -H "authorization: Bearer $(cat /tmp/ws-srv-d/token)" -H content-type:application/json http://127.0.0.1:18760/api/v1/library/titles -d "{\"kind\":\"movie\",\"name\":\"$n\",\"year\":2026,\"ids\":{},\"profile\":1,\"library\":1,\"monitor\":\"all\",\"search\":true}" > /dev/null; done'
S=server-queue; want && PRE="(sleep 17; $ADD) &" ENVX="$SV" TMO=45 $A server-queue dark red true "open-settings@9000,settings-sec-8@10000,server-fill@11000,server-check@12000,server-signin@14000,server-downloads@16500" 20000,22000
