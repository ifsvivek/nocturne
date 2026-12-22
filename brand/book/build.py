#!/usr/bin/env python3
"""Builds brand/NOCTURNE-Brand-Book.pdf: writes index.html next to this file (git-ignored, like grain.png) and prints it with headless Chromium.
Needs Pillow and google-chrome or chromium. `--html` stops after the HTML."""
import json, os, random, shutil, subprocess, sys, tempfile
HERE = os.path.dirname(os.path.abspath(__file__))
BRAND = os.path.dirname(HERE)
sys.path[:0] = [HERE, BRAND]
import scenes as S
from gen_marks import geometry, mark, C, R, H, A

T = json.load(open(f"{BRAND}/tokens.json"))
ROWS = json.load(open(f"{BRAND}/contrast.json"))
D, L = T["modes"]["dark"], T["modes"]["light"]
img = lambda f, st="": f'<img src="../svg/{f}.svg" alt=""{f" style={chr(34)}{st}{chr(34)}" if st else ""}>'
hx = lambda c: c if isinstance(c, str) else f"{c[0]} {round(c[1] * 100)}%"
pages, toc = [], []


def page(title, body, cls="", name=None, foot=True):
    no = len(pages) + 1
    if name: toc.append((no, name))
    f = f'<div class="foot"><span>NOCTURNE brand book</span><span>{no:02}</span></div>' if foot else ""
    pages.append(f'<section class="page {cls}">{body}{f}</section>')


def head(kick, h1, lead=""):
    return f'<span class="kick">{kick}</span><h1>{h1}</h1>' + (f'<p class="lead">{lead}</p>' if lead else "")


# 1 cover
page("cover", f'<div class="grain" style="position:absolute;left:860px;top:0;right:0;bottom:0">{S.projection(1060, 1080)}</div><div style="position:absolute;left:760px;top:0;width:420px;bottom:0;background:linear-gradient(90deg,#000 24%,transparent)"></div>'
     f'<div style="position:relative;height:100%">{img("mark-negative", "width:148px;margin:-9px")}<div style="position:absolute;top:372px"><span class="kick">Brand book, version 1</span>{img("lockup-horizontal-negative", "display:none")}<h1 class="film" style="font-size:138px">Nocturne</h1><p class="lead" style="max-width:640px;font-size:30px">Your media. Your night.<br>How it looks, sounds and shows up, in the dark and in the light.</p></div><p class="mono" style="position:absolute;bottom:64px">December 2026, nocturne.ifsvivek.in</p></div>', foot=False)
# 2 contents (filled at the end)
page("contents", "@@TOC@@")
# 3 idea
page("idea", f'''<div style="position:absolute;left:125px;top:250px;width:760px">{head("Brand idea", "The room goes dark. Your library lights up.")}
<p class="lead" style="max-width:720px">NOCTURNE puts everything you own on one screen: folders, servers, films, series. Then it gets out of the way.</p><p class="lead" style="max-width:720px">The look follows the room you watch in. Black walls, one beam of red light, and controls made of glass so the picture stays the brightest thing there.</p>
<div class="pills" style="margin-top:44px"><span class="chip">Quiet</span><span class="chip">Cinematic</span><span class="chip">Exact</span><span class="chip">Yours</span></div></div>
<div class="card grain" style="position:absolute;left:1010px;top:106px;right:125px;bottom:106px">{S.moonrise(785, 868, cx=.5, cy=.42, r=.24)}</div>''', name="Brand idea")
# 4 the mark
cell = lambda cap, bg, body, col, extra="": f'<div class="card mid {extra}" style="background:{bg}"><span class="mono cap" style="color:{col}">{cap}</span>{body}</div>'
page("mark", head("The mark", "A moon, an N, a beam of light.", "Two straight cuts turn a full disc into the letter. What the upper cut takes out comes back as red light, falling into the room the way a projector does.") +
     f'<div class="grid" style="top:404px;bottom:106px;grid-template-columns:repeat(4,1fr)">' +
     cell("Ink on paper", "#fff", img("mark-positive", "width:280px"), "#555a62") + cell("Negative", "#101113", img("mark-negative", "width:280px"), "#969aa1") +
     cell("On red, one colour", "#dc2626", img("mark-mono-white", "width:280px"), "#fff") + cell("On imagery", "#000", S.projection(420, 570) + img("mark-negative", "width:280px;position:relative;z-index:1"), "#f1f2f4", "grain") + "</div>", name="The mark")
# 5 construction
N, B = geometry()
g = "".join(f'<path d="M{i} -8V72M-8 {i}H72" stroke="var(--hairline)" stroke-width=".18"/>' for i in range(-8, 73, 4))
con = f'''<svg viewBox="-10 -10 84 84" style="width:100%;height:100%;display:block"><g>{g}</g>
<g fill="var(--text)" fill-opacity=".92"><path d="{N}"/></g><path d="{B}" fill="var(--accent)"/>
<g fill="none" stroke="var(--accent-text)" stroke-width=".28"><circle cx="{C}" cy="{C}" r="{R}"/><path d="M{C - H} -4V68M{C + H} -4V68M{C + H + 6} {C + A + 9}L{C + H - 30} {C + A - 45}M{C - H - 6} {C - A - 9}L{C - H + 30} {C - A + 45}" stroke-dasharray="1 .8"/><rect x="-3" y="-3" width="70" height="70" stroke-dasharray="1.4 1"/></g>
<g fill="var(--accent-text)"><circle cx="{C}" cy="{C}" r=".7"/><circle cx="{C + H}" cy="{C + A}" r=".8"/><circle cx="{C - H}" cy="{C - A}" r=".8"/></g>
<g font-family="JetBrains Mono" font-size="1.75" fill="var(--accent-text)"><text x="{C + H + 1.4}" y="{C + A + 3}" fill="#101113">44, 38</text><text x="{C - H - 8.8}" y="{C - A - 1.6}" fill="#101113">20, 26</text><text x="{C + 1.4}" y="{C + .6}" fill="#101113">32, 32</text><text x="-2" y="69.6">clear space 7</text><text x="{C - H - 1}" y="-5">x 20</text><text x="{C + H - 1}" y="-5">x 44</text></g></svg>'''
fact = lambda t, d: f'<div class="card pad" style="padding:20px 30px"><h2>{t}</h2><p style="margin-top:6px">{d}</p></div>'
page("construction", f'''<div style="position:absolute;left:125px;top:106px;width:690px">{head("Construction", "One disc, two cuts, whole numbers.", "A 64-unit field. The drawing is point-symmetric about its centre, so the N reads the same turned half way round.")}
<div style="display:grid;gap:14px;margin-top:28px">{fact("Disc", "Centre 32, 32. Radius 28.")}{fact("Cuts", "Vertical at x 20 and x 44, 12 units either side of centre. The diagonal falls 3 for every 2 across.")}{fact("Seam", "3 units of ground around the beam. 2 in the small mark.")}{fact("Clear space", "7 units on every side, a quarter of the radius.")}</div></div>
<div class="card" style="position:absolute;left:885px;top:106px;right:125px;bottom:106px">{con}</div>''', name="Construction")
# 6 sketches
CON = {
    "Disc cut into an N": None,
    "Split half moons": ('<path fill="F" d="M30 2V50A24 24 0 0 1 30 2Z"/><path fill="R" d="M34 14V62A24 24 0 0 0 34 14Z"/>', "Bold and simple, but it says nothing about film or the name."),
    "Moon and seats": ('<circle cx="32" cy="29" r="25" fill="F"/><path fill="B" d="M4 64V46a9 9 0 0 1 18-2a10 10 0 0 1 20 0a9 9 0 0 1 18 2V64Z"/><path fill="F" d="M6 60V48a6 6 0 0 1 14 0V60ZM44 60V48a6 6 0 0 1 14 0V60Z"/><path fill="R" d="M24 60V46a8 8 0 0 1 16 0V60Z"/>', "The best story. At 16 px it turns into a jellyfish."),
    "Cone out of the moon": ('<path fill="F" d="M40 5A28 28 0 1 0 59 40L30 32Z"/><path fill="R" d="M35 30L60 12V37Z"/>', "Reads as a pie chart, or a mouth."),
    "Wedge in a night disc": ('<circle cx="32" cy="32" r="28" fill="F"/><path fill="B" d="M22 14L64 38V-2Z"/><path fill="R" d="M22 50V24L44 37Z"/>', "A play button again, with an odd bite."),
    "Letterboxed moon": ('<path fill="F" d="M12.4 18A24 24 0 0 1 51.6 18ZM12.4 46A24 24 0 0 0 51.6 46Z"/><rect x="4" y="22" width="56" height="20" fill="R"/>', "A transit sign."),
    "Moon in a frame": ('<path fill="F" fill-rule="evenodd" d="M4 12H60V52H4ZM10 18V46H54V18Z"/><path fill="F" d="M35 20A13 13 0 1 0 44 38A11 11 0 0 1 35 20Z"/><rect x="26" y="55" width="12" height="4" fill="R"/>', "Literal, and gone below 32 px."),
    "Horizon bands": ('<path fill="F" d="M32 4A28 28 0 0 1 60 30H4A28 28 0 0 1 32 4Z"/><rect x="5" y="34" width="54" height="7" fill="F"/><rect x="12" y="45" width="40" height="5" fill="R"/><rect x="22" y="54" width="20" height="3" fill="F"/>', "A sunset from the eighties. Bands blur when small."),
    "Shutter ring": ('<path fill="F" d="M32 4A28 28 0 1 0 60 32H46A14 14 0 1 1 32 18Z"/><path fill="R" d="M36 4A28 28 0 0 1 60 28H36Z"/>', "Sharp at every size, but it belongs to a chart library."),
    "Bar and arc": ('<rect x="6" y="6" width="13" height="52" fill="F"/><path fill="F" d="M23 6A35 35 0 0 1 58 41V58H45V41A22 22 0 0 0 23 19Z"/><circle cx="29" cy="51" r="7" fill="R"/>', "A friendly h. Wrong letter, wrong mood."),
}
def sk(name):
    if CON[name] is None: return mark("#f1f2f4"), "Chosen. The letter, the moon and the light in one shape, still clear at 16 px."
    b, why = CON[name]
    return b.replace('"F"', '"#f1f2f4"').replace('"R"', '"#dc2626"').replace('"B"', '"#101113"'), why
page("sketches", head("How we got here", "Ten sketches. One survived 16 pixels.") + '<div class="grid" style="top:276px;bottom:106px;grid-template-columns:repeat(5,1fr);grid-template-rows:1fr 1fr">' +
     "".join(f'<div class="card pad" style="padding:26px 28px;{"border-color:#dc2626;border-width:2px" if CON[k] is None else ""}"><div style="display:flex;align-items:flex-end;gap:26px"><svg viewBox="0 0 64 64" width="132">{sk(k)[0]}</svg><svg viewBox="0 0 64 64" width="32">{sk(k)[0]}</svg><svg viewBox="0 0 64 64" width="16">{sk(k)[0]}</svg></div><h2 style="font-size:22px;margin-top:26px">{k}</h2><p style="font-size:18px;margin-top:6px">{sk(k)[1]}</p></div>' for k in CON) + "</div>", name="Sketches")
# 7 lockups
page("lockups", head("Lockups and sizes", "The name stands beside the moon.") + f'''<div class="grid" style="top:276px;height:330px;grid-template-columns:1fr 1fr">
<div class="card mid" style="background:#fff;border-color:#e0e2e6"><span class="mono cap" style="color:#555a62">Horizontal, positive</span>{img("lockup-horizontal-positive", "width:640px")}</div><div class="card mid" style="background:#000"><span class="mono cap">Horizontal, negative</span>{img("lockup-horizontal-negative", "width:640px")}</div></div>
<div class="grid" style="top:616px;bottom:106px;grid-template-columns:1fr 1.05fr 1.35fr">
<div class="card mid" style="background:#000">{img("lockup-stacked-negative", "height:240px")}</div>
<div class="card pad"><h2>Rules</h2><p style="margin-top:12px">The word is Inter Display ExtraBold in capitals, outlined, tracked 2 %. Its cap height is 4/7 of the disc and it is centred on it. The gap is a quarter of the disc. The stacked version is for posters and splash screens; its tagline needs 160 px of width.</p></div>
<div class="card pad" style="display:flex;align-items:flex-end;gap:44px">{"".join(f'<div style="text-align:center"><img src="../svg/{f}.svg" style="width:{px}px;height:{px}px" alt=""><p class="mono" style="margin-top:16px">{px}{t}</p></div>' for px, f, t in ((96, "mark-negative", ""), (48, "mark-negative", ""), (24, "mark-negative", ""), (16, "mark-small-negative", " small")))}<p style="font-size:18px;flex:1">Under 24 px use the small mark: the seam closes to 2 units so the red keeps its weight. Lockup minimum: 96 px wide.</p></div></div>''', name="Lockups and sizes")
# 8 products
page("products", head("Two products, one family", "The app catches the light. The server sends it.", "The server's mark is the same drawing turned half a turn. The N stays an N, the beam rises from below. Nothing else changes, so the two always look related.") + f'''
<div class="grid" style="top:430px;bottom:106px;grid-template-columns:1fr 1fr"><div class="card" style="display:flex;align-items:center;gap:50px;padding:0 54px"><img src="../svg/app-icon.svg" width="220" alt=""><div>{img("lockup-horizontal-negative", "height:46px")}<p style="margin-top:30px">The desktop app. Icon: black glass, a fine lit edge, the disc at 60 % of the tile. The tile is the only place the brand has depth.</p></div></div>
<div class="card" style="display:flex;align-items:center;gap:50px;padding:0 54px"><img src="../svg/server-icon.svg" width="220" alt=""><div>{img("server-lockup-negative", "height:46px")}<p style="margin-top:30px">The headless server and its dashboard. SERVER is set in Medium and in grey: a role, not a second name.</p></div></div></div>''', name="App and server")
# 9 misuse
Nn, Bn = N, B
bad = [("Do: ink, plus one red beam", "do", mark("#101113")),
       ("No gradients", "dont", f'<defs><linearGradient id="mg" x2="1" y2="1"><stop stop-color="#ff7a59"/><stop offset="1" stop-color="#7c2be0"/></linearGradient></defs><path fill="url(#mg)" d="{N}{B}"/>'),
       ("No outlines", "dont", f'<path fill="none" stroke="#101113" stroke-width="1.6" d="{N}{B}"/>'),
       ("No free rotation", "dont", f'<g transform="rotate(28 32 32)">{mark("#101113")}</g>'),
       ("No other colour in the beam", "dont", mark("#101113", "#2f6fed")),
       ("No closed seam", "dont", f'<path fill="#101113" d="{N}"/><path fill="#dc2626" d="M22.45 5.68L44 38V6.7A28 28 0 0 0 22.45 5.68Z"/>')]
page("misuse", head("Logo misuse", "Leave the moon alone.") + '<div class="grid" style="top:276px;height:590px;grid-template-columns:repeat(6,1fr)">' + "".join(f'<div class="card" style="display:flex;flex-direction:column;align-items:center;justify-content:center;gap:44px"><svg viewBox="0 0 64 64" width="170">{b}</svg><b class="{c}" style="font-size:20px;text-align:center;padding:0 20px;height:52px">{t}</b></div>' for t, c, b in bad) +
     '</div><p style="position:absolute;left:125px;top:898px;max-width:1560px">Also avoid glows and drop shadows, a badge drawn around the disc, and busy pictures without a dark patch behind the mark. The half turn belongs to the server. On red, or where only one ink exists, use the one-colour mark: the upper cut stays open. Inside the products the beam may follow the accent the user picked.</p>', "light", "Logo misuse")
# 10, 11 colour
def swatches(mode, items):
    m = T["modes"][mode]
    o = ""
    for key, label, use, fr in items:
        c = T["accents"]["red"][mode]["accent"] if key == "accent" else m[key]
        t = "#ffffff" if key == "accent" else ("#101113" if sum(int(c[i:i + 2], 16) for i in (1, 3, 5)) > 380 else "#f1f2f4")
        o += f'<div class="sw" style="flex:{fr};background:{c};color:{t}"><b>{label}</b><i>{c}</i><small>{use}</small></div>'
    return o
items = lambda a, b: [("frame", a, "The canvas. 80 % or more of a layout.", 2.5), ("surface", "Surface", "Panels, cards.", 1), ("raised", "Raised", "Menus, hovers.", 1), ("text_secondary", "Grey", "Second lines, metadata.", 1.15), ("text", b, "Titles, body, the main button.", 1.3), ("accent", "Beam red", "Rails, progress, focus, the one thing that matters.", 1.7)]
page("dark", head("Colour, dark", "Mostly black. Red is the light.", "Dark is the default. Pictures bring the colour; the interface brings black, two greys and one red. If more than a tenth of a screen is red, take some out.") + f'<div class="grid" style="top:404px;bottom:106px;display:flex;gap:18px">{swatches("dark", items("Black", "White light"))}</div>', name="Colour, dark and light")
page("light", head("Colour, light", "The same room with the lights on.", "Light mode keeps every token name and every layout. The canvas is a cool near-white, never cream. The red stays; as text it darkens to hold its contrast.") + f'<div class="grid" style="top:404px;bottom:106px;display:flex;gap:18px">{swatches("light", items("Near-white", "Ink"))}</div>', "light")
# 12 accents
def acc_rows(mode):
    o = ""
    for a, v in T["accents"].items():
        c = v[mode]
        r = {x["pair"].split(": ")[1]: x["min"] for x in ROWS if x["group"] == "accent" and x["mode"] == mode and x["pair"].startswith(a + ":")}
        o += f'''<tr><td><span style="display:inline-flex;align-items:center;justify-content:center;width:112px;height:38px;border-radius:999px;background:{c["accent"]};color:{c["on"]};font-weight:600;font-size:17px;margin-right:14px">{v["label"]}</span></td><td class="r">{c["accent"]}</td><td class="r">{c["hover"]}</td><td style="color:{c["text"]};font-weight:600">{c["text"]}</td><td class="r">{r["label on fill"]:.1f}</td><td class="r">{r["accent as text"]:.1f}</td><td class="r">{r["fill against surfaces"]:.1f}</td><td class="r">{r["focus ring"]:.1f}</td></tr>'''
    return f'<table><tr><th>Accent</th><th>Fill</th><th>Hover</th><th>As text</th><th>Label</th><th>Text</th><th>Fill</th><th>Ring</th></tr>{o}</table>'
page("accents", head("Accent colours", "Red by default. Seven others for the user.", "The accent is the one thing people can change. Each is worked out for both modes by a script; hover, pressed, tint, glow and text all follow from the fill. The logo in marketing and the app icon stay red.") +
     f'<div class="grid" style="top:404px;bottom:106px;grid-template-columns:1fr 1fr"><div class="card pad dark" style="background:#101113;color:#f1f2f4"><h2 style="font-size:22px;margin-bottom:18px">Dark</h2>{acc_rows("dark")}</div><div class="card pad light" style="background:#fff;color:#101113"><h2 style="font-size:22px;margin-bottom:18px">Light</h2>{acc_rows("light")}</div></div>', name="Accent colours")
# 13 contrast
NAMES = {"text": "Text", "text_secondary": "Grey text", "text_tertiary": "Tertiary text", "ok": "Success", "warn": "Warning", "danger": "Danger", "on_primary": "Label on the main button", "edge": "Control outline"}
def con_rows(mode):
    o = ""
    for r in ROWS:
        if r["mode"] != mode or r["group"] == "accent" or r["pair"] == "text_tertiary": continue
        nm = NAMES[r["pair"]] + (" on glass" if r["group"] == "glass" else "")
        o += f'<tr><td><span class="dotc" style="background:{r["fg"]}"></span>{nm}</td><td class="r">{r["fg"]}</td><td class="r"><b>{r["min"]:.1f}</b></td><td class="r">{r["max"]:.1f}</td><td class="r">{r["need"]}</td></tr>'
    return f'<table><tr><th>Pair</th><th>Colour</th><th>Worst</th><th>Best</th><th>Needs</th></tr>{o}</table>'
page("contrast", head("Contrast", "Every pair passes AA, measured at its worst.", "Each colour is tested on every surface it can sit on: canvas, card and menu, bare, hovered, selected and tinted. Glass is tested over pure black and over a white poster. The build stops if a pair falls short of 4.5 for text or 3 for outlines.") +
     f'<div class="grid" style="top:404px;bottom:106px;grid-template-columns:1fr 1fr"><div class="card pad dark" style="background:#101113;color:#f1f2f4">{con_rows("dark")}</div><div class="card pad light" style="background:#fff;color:#101113">{con_rows("light")}</div></div>', name="Contrast")
# 14 glass
ICON = '<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round"><circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/></svg>'
nav = f'<div class="nav glass"><span class="on">Home</span><span>Films</span><span>Series</span><u></u>{ICON}</div>'
play = '<svg viewBox="0 0 24 24" width="20" fill="currentColor"><path d="M6 3v18l15-9z"/></svg>'
btns = f'<div style="display:flex;gap:16px;margin-top:30px"><span class="btn first">{play}Play</span><span class="btn glass">Details</span></div>'
def gl(mode, state):
    bright = '<div class="scene" style="background:linear-gradient(100deg,#ffffff 0 34%,#dc2626 34% 58%,#101113 58%)"></div>'
    return f'<div class="card {mode}" data-glass="{state}" style="color:var(--text)">{bright}<span class="mono cap" style="color:#101113">{mode.title()}, glass {state}</span><div style="position:absolute;left:50px;right:50px;bottom:44px"><div style="margin-bottom:20px">{nav}</div><div style="display:flex;gap:16px"><span class="btn glass">Details</span><span class="btn glass">Add to list</span></div></div></div>'
page("glass", head("Glass", "Controls you can see the film through.") + f'<div class="grid" style="top:276px;height:560px;grid-template-columns:1fr 1fr;grid-template-rows:1fr 1fr">{gl("dark", "on")}{gl("dark", "off")}{gl("light", "on")}{gl("light", "off")}</div>'
     '<p style="position:absolute;left:125px;top:866px;max-width:1660px">On: a sheet at 82 %, a sheen that fades from the top, a lit upper edge, a soft low shadow, and a 20 px backdrop blur where the surface can draw one. Off: the same box as a plain solid surface with a hairline. Nothing moves when it is switched. It starts off for people who ask their system for less transparency or less motion. Use glass for controls that float over a picture: navigation, player bars, the second button. Never for text panels, and never glass on glass.</p>', name="Glass")
# 15 type
page("type", head("Typography", "One family, loud once.") + f'''<div class="grid" style="top:276px;bottom:106px;grid-template-columns:1.5fr 1fr 1fr">
<div class="card pad"><p class="mono">Titles: Inter Display ExtraBold</p><div class="film" style="font-size:138px;margin-top:120px">Paper<br>Moon</div><p style="position:absolute;left:34px;right:34px;bottom:34px">Film titles and the hero are uppercase at -3 % tracking and 95 % line height. One per screen. Headlines on pages like this one are sentence case at -3.5 %.</p></div>
<div class="card pad"><p class="mono">Interface: Inter</p><div style="margin-top:112px;display:grid;gap:20px"><span class="rail" style="font-size:30px;font-weight:600">Continue watching</span><b style="font-size:22px">Night Ferry</b><p>Season 2, episode 4<br>41 minutes left</p></div><p style="position:absolute;left:34px;right:34px;bottom:34px">Semibold 24 px for section titles, regular 15 px for text. Noto Sans steps in for scripts Inter does not draw, and wherever Inter is missing.</p></div>
<div class="card pad"><p class="mono">Data: JetBrains Mono</p><div style="font:400 32px/1.6 'JetBrains Mono';margin-top:112px">2160p HEVC<br>01:52:08<br>127.0.0.1</div><p style="position:absolute;left:34px;right:34px;bottom:34px">Codecs, addresses, times, logs: things you could copy. Never for sentences.</p></div></div>''', name="Typography")
# 16 motif
page("motif", head("Motif: phases", "A month of nights, one of them yours.", "Discs on a square grid, cut by the mark's own diagonal. The cut moves across them like a moon through its phases, and one piece in the whole field is red. For headers, dividers, wallpapers and empty backgrounds.") +
     f'<div class="grid" style="top:404px;bottom:106px;grid-template-columns:1.6fr 1fr"><div class="card" style="background:#000"><img src="../svg/motif-phases.svg" alt="" style="position:absolute;inset:0;width:100%;height:100%;object-fit:cover"></div><div class="card"><img src="../svg/motif-phases-light.svg" alt="" style="position:absolute;inset:0;width:100%;height:100%;object-fit:cover;object-position:0 40%"></div></div>', name="Motif: phases")
# 17 mood
sc = lambda s, st="": f'<div class="card grain" style="{st}">{s}</div>'
page("mood", head("Mood board", "Dark rooms, and one thing glowing.") + '<div class="grid" style="top:276px;bottom:106px;grid-template-columns:1.5fr 1fr 1.2fr;grid-template-rows:1.15fr 1fr">' +
     sc(S.projection(900, 560)) + sc(S.red_seat(620, 1000), "grid-row:1/3;grid-column:2") + sc(S.moonrise(760, 560, cx=.4, cy=.4, r=.3)) + sc(S.facade(900, 480)) + sc(S.dish(760, 480)) + "</div>", name="Mood board")
# 18 imagery
rule = lambda k, t: f'<div class="card pad" style="padding:28px 32px"><h2 class="{k}">{"Do" if k == "do" else "Don&#39;t"}</h2><p style="margin-top:8px">{t}</p></div>'
page("imagery", head("Imagery rules", "Draw the room, not the gadget.") + '<div class="grid" style="top:276px;bottom:106px;right:760px;grid-template-columns:1fr 1fr;grid-auto-rows:1fr;gap:18px">' +
     rule("do", "Start from black. Leave at least half of the frame empty.") + rule("do", "One light source, one red thing. Let it do the work.") + rule("do", "Build from the mark: disc, beam, horizon, seat.") + rule("do", "Add fine film grain to pictures, never to interface surfaces.") +
     rule("dont", "Neon, purple gradients, lens flares, glowing grids.") + rule("dont", "Stock photos of popcorn, remotes or happy couples.") + rule("dont", "Real film posters or a personal library. Use the generated demo titles.") + rule("dont", "Penguins, jellyfish, or another project's logo.") +
     f'</div><div class="card grain" style="position:absolute;left:1190px;right:125px;top:276px;bottom:106px">{S.red_seat(605, 724)}</div>', name="Imagery rules")
# 19 in use
def ui(mode):
    ps = "".join(f"<div>{S.poster(i)}</div>" for i in (0, 3, 2, 4, 6))
    return f'''<div class="card {mode}" style="background:var(--frame);color:var(--text)"><div style="position:absolute;inset:0 0 auto 0;height:392px;overflow:hidden">{S.moonrise(820, 392, cx=.79, cy=.46, r=.32)}<div style="position:absolute;inset:0;background:linear-gradient(90deg,rgba(0,0,0,.72),transparent 70%){",linear-gradient(180deg,transparent 55%,#000)" if mode == "dark" else ""}"></div></div>
<div style="position:absolute;left:0;right:0;top:24px;text-align:center">{nav}</div><div class="dark" style="position:absolute;left:44px;top:140px;color:#fff"><div class="film" style="font-size:64px">Night Ferry</div>{btns}</div>
<div style="position:absolute;left:44px;right:44px;top:414px"><span class="rail" style="font-size:26px;font-weight:600">Continue watching</span><div class="posters" style="grid-template-columns:repeat(5,1fr);margin-top:18px">{ps}</div></div></div>'''
page("use", head("In use", "Picture first, glass over it, red at the edge.") + f'<div class="grid" style="top:276px;bottom:106px;grid-template-columns:1fr 1fr">{ui("dark")}{ui("light")}</div>', name="In use")
# 20 voice
v = lambda k, t, d: f'<div class="card pad"><p class="mono" style="color:var(--accent-text)">{k}</p><h2 style="font-size:32px;margin-top:20px">{t}</h2><p style="margin-top:12px">{d}</p></div>'
page("voice", head("Voice and messaging", "Say it once, then dim the lights.") + '<div class="grid" style="top:276px;height:290px;grid-template-columns:repeat(4,1fr)">' +
     v("One library", "All of it, on one screen.", "Folders and servers in a single library, without copies.") + v("Playback", "Press play. That&#39;s it.", "Films play inside the window, as good as the file is.") + v("Private", "No account. No tracking.", "The app works without signing up to anything. Your keys stay in your keyring.") + v("Server", "Your own night shift.", "Finds, sorts and serves while you sleep.") + '</div>'
     '''<div class="grid" style="top:616px;grid-template-columns:1fr 1fr;gap:80px"><div><h2>We sound like</h2><p style="margin-top:12px">A projectionist: calm, exact, a little dry. Short sentences and plain verbs. We name what works, and what does not yet.</p><p class="mono" style="margin-top:26px;font-size:20px;line-height:1.8"><span class="do">yes</span> Your changes stay on this computer.<br><span class="dont">no</span>&nbsp; Unlock a next-generation media experience.</p></div>
<div><h2>Words we keep</h2><p style="margin-top:12px">NOCTURNE in capitals. Library, source, server, night. &ldquo;Your&rdquo; more than &ldquo;our&rdquo;. Errors say what happened and what to do next, and they never apologise.</p><p class="mono" style="margin-top:26px;font-size:20px;line-height:1.8">The tagline is always: YOUR MEDIA. YOUR NIGHT.<br>In a sentence: a native cinematic media experience for Linux.</p></div></div>''', name="Voice and messaging")
# 21 social
def post(h, p, s): return f'<div class="post grain">{s}<div style="position:absolute;inset:0;background:linear-gradient(180deg,#000 22%,transparent 62%,rgba(0,0,0,.7))"></div><div class="txt"><h2>{h}</h2><p>{p}</p></div><div class="sig">{img("lockup-horizontal-negative")}<span class="mono" style="font-size:14px">nocturne.ifsvivek.in</span></div></div>'
page("social", head("Social posts", "Words up top, one light below.") + '<div class="grid" style="top:276px;height:464px;grid-template-columns:repeat(4,1fr)">' +
     post("All of it, on one screen.", "Local folders and servers, one library.", S.moonrise(400, 500, cx=.6, cy=.62, r=.2)) + post("Press play. That&#39;s it.", "Video inside the window, no browser.", S.projection(400, 500)) + post("No account. No tracking.", "It runs at home, for you.", S.facade(400, 500)) + post("Your own night shift.", "The server sorts it while you sleep.", S.dish(400, 500)) +
     f'</div><div class="grid" style="top:764px;height:210px;grid-template-columns:400px 840px 1fr"><div class="card"><img src="../social-card-1200x630.png" style="width:100%;display:block" alt=""></div><div class="card"><img src="../banner-1600x400.png" style="width:100%;display:block" alt=""></div><div style="align-self:center"><h2>Formats</h2><p style="margin-top:8px;font-size:19px">Posts 1080 by 1350. Link preview 1200 by 630. Banner 1600 by 400. The picture may fade to black, never to a colour.</p></div></div>', name="Social posts")
# 22 X
tw = lambda t: f'<div class="card tweet"><div class="who"><img src="../svg/app-icon.svg" alt=""><span><b>NOCTURNE</b></span></div><p>{t}</p><span class="mono">nocturne.ifsvivek.in</span></div>'
page("x", head("X / Twitter copy", "it&#39;s late. what are we watching?") + '<div class="grid" style="top:276px;grid-template-columns:repeat(3,1fr)">' + "".join(tw(t) for t in (
    "you own 400 films and still open a browser to pick one. why", "a media center that is an actual app. rust, gpu, no web view. opens before you sit down.", "three servers and a folder of old dvds walk into one library. nobody asks where the film came from.",
    "read-only until you say otherwise. it won&#39;t touch your server. it won&#39;t touch your files.", "the server is one binary. it finds, sorts and serves. you sleep.", "dark mode was the whole idea. light mode exists because some of you watch films at noon.")) + "</div>", "light", "X / Twitter copy")

body = "".join(pages).replace("@@TOC@@", head("Contents", "Everything you need to make NOCTURNE look like NOCTURNE.") + '<div class="toc">' + "".join(f"<div><span>{n:02}</span>{t}</div>" for n, t in toc) + '</div><div style="position:absolute;left:0;right:0;top:744px;height:240px;overflow:hidden"><img src="../svg/motif-phases.svg" style="width:1920px;margin-top:-240px" alt=""></div>')
open(f"{HERE}/index.html", "w").write(f'<!doctype html><html lang="en" data-theme="dark" data-glass="on"><meta charset="utf-8"><title>NOCTURNE brand book</title><link rel="stylesheet" href="../tokens.css"><link rel="stylesheet" href="book.css"><body>{body}')
if "--html" not in sys.argv:
    from PIL import Image
    rnd = random.Random(1)
    a = bytes(b for _ in range(256 * 256) for b in ((255, rnd.randrange(22)) if rnd.random() < .5 else (0, rnd.randrange(30))))
    Image.frombytes("LA", (256, 256), a).save(f"{HERE}/grain.png")
    exe = next(filter(None, map(shutil.which, ("google-chrome-stable", "google-chrome", "chromium"))))
    out = f"{BRAND}/NOCTURNE-Brand-Book.pdf"
    with tempfile.TemporaryDirectory() as prof: subprocess.run([exe, f"--user-data-dir={prof}", "--headless=new", "--disable-gpu", "--no-pdf-header-footer", "--allow-file-access-from-files", "--virtual-time-budget=5000", f"--print-to-pdf={out}", f"file://{HERE}/index.html"], check=True, capture_output=True)
    print(len(pages), "pages,", os.path.getsize(out) // 1024, "kB")
