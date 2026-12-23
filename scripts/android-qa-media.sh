#!/usr/bin/env bash
# SPDX-License-Identifier: GPL-3.0-or-later
# Adds what the Android QA run needs to the generated demo library (scripts/android-test-server.sh calls it once): versions, a film in two parts, extras, specials, a collection, and one clip per codec and track layout. All of it is ffmpeg test pictures and tones.
set -euo pipefail
root=$1 m="$1/Movies" tmp=$(mktemp -d); trap 'rm -rf "$tmp"' EXIT
ff() { ffmpeg -v error -y "$@"; }
v() { echo "testsrc2=s=$1:r=24:d=$2"; }
dir() { mkdir -p "$m/$1"; echo "$m/$1/$1"; }
nfo() { printf '<movie><title>%s</title><year>%s</year><plot>%s</plot><genre>%s</genre>%s</movie>\n' "$2" "$3" "$4" "${5:-Drama}" "${6:-}" >"$1.nfo"; }
h264=(-c:v libx264 -preset veryfast -pix_fmt yuv420p -g 24) aac=(-c:a aac -b:a 64k)
chapters() { printf ';FFMETADATA1\n'; while [ $# -gt 0 ]; do printf '[CHAPTER]\nTIMEBASE=1/1\nSTART=%s\nEND=%s\ntitle=%s\n' "$1" "$2" "$3"; shift 3; done; }
srt() { for i in 0 1 2 3 4 5; do printf '%d\n00:00:%02d,000 --> 00:00:%02d,500\n%s %d\n\n' $((i + 1)) $((i * 10)) $((i * 10 + 9)) "$1" $((i + 1)); done; }

# Two versions of different length, a trailer and a featurette, in a collection with the two-part film.
set='<set><name>Harbour Nights</name></set>'
b=$(dir "Glass Harbour (2020)")
ff -f lavfi -i "$(v 1280x720 60)" -f lavfi -i sine=f=300:d=60 "${h264[@]}" "${aac[@]}" "$b - 720p.mp4"
ff -f lavfi -i "$(v 640x360 45)" -f lavfi -i sine=f=500:d=45 "${h264[@]}" "${aac[@]}" "$b - 360p.mp4"
nfo "$b" "Glass Harbour" 2020 "Two cuts of the same evening." Drama "$set"
ff -f lavfi -i "$(v 640x360 8)" "${h264[@]}" "$b-trailer.mp4"
ff -f lavfi -i "$(v 640x360 8)" "${h264[@]}" "$b-featurette.mp4"
b=$(dir "Split Reel (2012)")
ff -f lavfi -i "$(v 640x360 14)" "${h264[@]}" "$b cd1.mp4"
ff -f lavfi -i "$(v 640x360 16)" "${h264[@]}" "$b cd2.mp4"
nfo "$b cd1" "Split Reel" 2012 "One film on two discs." Drama "$set"

# Two audio tracks, a subtitle inside the file and three beside it.
b=$(dir "Tracks Reel (2011)")
srt Inside >"$tmp/in.srt"
ff -f lavfi -i "$(v 640x360 60)" -f lavfi -i sine=f=250:d=60 -f lavfi -i sine=f=750:d=60 -i "$tmp/in.srt" -map 0:v -map 1:a -map 2:a -map 3:s "${h264[@]}" "${aac[@]}" -c:s srt \
  -metadata:s:a:0 language=eng -metadata:s:a:1 language=deu -metadata:s:s:0 language=spa -disposition:a:0 default "$b.mkv"
srt English >"$b.en.srt"
{ printf 'WEBVTT\n\n'; srt Deutsch | sed '/-->/s/,/./g'; } >"$b.de.vtt"
srt French >"$tmp/fr.srt"; ff -i "$tmp/fr.srt" "$b.fr.ass"
nfo "$b" "Tracks Reel" 2011 "Every track there is."

codec() { local b; b=$(dir "$1 (2010)"); shift; ff "$@" "$b.mkv"; nfo "$b" "$(basename "${b% (*}")" 2010 "One codec test." Documentary; }
codec "Reel Tenbit" -f lavfi -i "$(v 640x360 20)" -f lavfi -i sine=d=20 -c:v libx265 -x265-params log-level=error -pix_fmt yuv420p10le "${aac[@]}"
codec "Reel AVone" -f lavfi -i "$(v 640x360 20)" -f lavfi -i sine=d=20 -c:v libsvtav1 -preset 10 -pix_fmt yuv420p "${aac[@]}"
codec "Reel VPnine" -f lavfi -i "$(v 640x360 20)" -f lavfi -i sine=d=20 -c:v libvpx-vp9 -deadline realtime -cpu-used 8 -b:v 500k -c:a libopus
codec "Reel Surround" -f lavfi -i "$(v 640x360 20)" -f lavfi -i "aevalsrc=0.1*sin(400*t)|0.1*sin(500*t)|0.1*sin(600*t)|0.1*sin(70*t)|0.1*sin(700*t)|0.1*sin(800*t):c=5.1:d=20" "${h264[@]}" -c:a ac3
codec "Reel Voice" -f lavfi -i sine=d=20 "${aac[@]}"
b=$(dir "Reel Endless (2010)")
ff -f lavfi -i testsrc2=s=320x180:r=1:d=10800 -f lavfi -i sine=f=200:r=8000:d=10800 -c:v libx264 -preset ultrafast -g 10 -pix_fmt yuv420p -b:v 8k -c:a aac -b:a 8k -movflags +faststart "$b.mp4"
nfo "$b" "Reel Endless" 2010 "Three hours of the same."
b=$(dir "Reel Cut Off (2010)")
ff -f lavfi -i "$(v 640x360 30)" "${h264[@]}" "$tmp/cut.mkv"; head -c 200000 "$tmp/cut.mkv" >"$b.mkv"
nfo "$b" "Reel Cut Off" 2010 "The copy stopped half way."
b=$(dir "Ünïcode 夜の灯 (2009)")
ff -f lavfi -i "$(v 320x180 10)" "${h264[@]}" "$b.mp4"; nfo "$b" "Ünïcode 夜の灯 مرحبا" 2009 "Übergrößenträger, 夜, مرحبا."
b=$(dir "Verylong (2008)")
ff -f lavfi -i "$(v 320x180 10)" "${h264[@]}" "$b.mp4"
nfo "$b" "Verylong $(printf 'Donaudampfschifffahrtsgesellschaftskapitaen %.0s' 1 2 3 4 5 6)" 2008 "$(printf 'A plot that goes on. %.0s' $(seq 120))"

# A show with an intro and credits, long enough to cancel the countdown, and a special of the demo show.
s="$root/Shows/Night Relay (2019)"; mkdir -p "$s/Season 01"
printf '<tvshow><title>Night Relay</title><year>2019</year><plot>Three shifts, one lamp.</plot><genre>Drama</genre></tvshow>\n' >"$s/tvshow.nfo"
chapters 0 12 Intro 12 32 Watch 32 45 Credits >"$tmp/ch"
for e in 1 2 3; do
  ff -f lavfi -i "$(v 640x360 45)" -f lavfi -i "sine=f=$((e * 200)):d=45" -i "$tmp/ch" -map 0:v -map 1:a -map_metadata 2 -map_chapters 2 "${h264[@]}" "${aac[@]}" "$s/Season 01/Night Relay S01E0$e.mkv"
  printf '<episodedetails><title>Shift %d</title><season>1</season><episode>%d</episode></episodedetails>\n' $e $e >"$s/Season 01/Night Relay S01E0$e.nfo"
done
s="$root/Shows/The Ashen Coast (2020)/Season 00"; mkdir -p "$s"
ff -f lavfi -i "$(v 640x360 10)" "${h264[@]}" "$s/The Ashen Coast S00E01.mkv"
printf '<episodedetails><title>Behind the Lamp</title><season>0</season><episode>1</episode></episodedetails>\n' >"$s/The Ashen Coast S00E01.nfo"
