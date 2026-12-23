#!/usr/bin/env python3
"""Dashboard shots: movie folders that are with artwork, a .nfo and a 2 second clip (Calendar, Queue and Requests need titles that have posters), so Missing, the Calendar,
the Queue and Requests show posters instead of letters. Uses the generators of scripts/demo_assets.py. Usage: extra-art.py MEDIA_DIR   (adds MEDIA_DIR/Movies/<title> (<year>)/)"""
import datetime, os, subprocess, sys
sys.path.insert(0, os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
import demo_assets as d
from PIL import Image

TITLES = [  # title, year, palette, kind, days until the premiere, plot
    ("Glass Orchard", 2026, "teal", "sea", 2, "An orchard keeper finds every tree glassed over in a single night, and one door in the middle of the rows."),
    ("Winter Signal", 2026, "steel", "mountains", 6, "A relay station at the end of the line receives a message from a train that has not left yet."),
    ("Salt and Sparrow", 2025, "dusk", "sea", 11, "Two rival ferrymen split a river and one very large secret."),
    ("The Long Thaw", 2026, "navy", "mountains", 16, "Spring arrives in a valley that has been frozen for thirty years, and so does everything it kept."),
    ("Paper Lanterns", 2025, "ember", "city", 22, "A festival, a missing lantern maker and a city that agrees not to ask."),
    ("Echo Parade", 2026, "violet", "city", 28, "A marching band wakes at midnight and plays tomorrow's news."),
]
root = os.path.join(sys.argv[1], "Movies")
for i, (t, y, pal, kind, days, plot) in enumerate(TITLES):
    folder = os.path.join(root, f"{t} ({y})")
    os.makedirs(folder, exist_ok=True)
    sc = d.scene(1920, 1080, 700 + i, pal, kind)
    d.save_jpg(sc, os.path.join(folder, "backdrop.jpg"))
    d.save_jpg(d.poster(sc, t, f"{y}  ·  UPCOMING", 90 + i), os.path.join(folder, "poster.jpg"))
    when = datetime.date.today() + datetime.timedelta(days=days)
    d.write(os.path.join(folder, f"{t} ({y}).nfo"), "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<movie>\n" + d.tag("title", t) + d.tag("year", y)
            + d.tag("premiered", when.isoformat()) + d.tag("plot", plot) + d.tag("genre", "Drama") + "</movie>\n")
    # A tiny clip so the server's scan gives the title its artwork (folders without a file get none).
    clip = os.path.join(folder, f"{t} ({y}).mkv")
    if not os.path.exists(clip):
        subprocess.run(["ffmpeg", "-v", "error", "-y", "-f", "lavfi", "-i", "color=c=0x101020:s=320x180:d=2:r=10", "-c:v", "libx264", "-preset", "ultrafast", clip], check=True)
print("ok")
