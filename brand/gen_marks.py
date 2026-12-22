#!/usr/bin/env python3
"""Draws every NOCTURNE mark, lockup, tile and card from numbers, and renders the PNG / ICO files and the copies used by the app, the server and the site.

  python3 brand/gen_marks.py         write brand/svg/ and the SVG copies; needs fontTools and Inter (SIL OFL 1.1; set INTER_TTC if it is elsewhere) for the wordmark outlines
  python3 brand/gen_marks.py --png   render the PNG and ICO files from brand/svg/ and copy them; needs rsvg-convert and Pillow"""
import io, json, math, os, random, shutil, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
SVG, PNG = os.path.join(HERE, "svg"), os.path.join(HERE, "png")
T = json.load(open(os.path.join(HERE, "tokens.json")))
RED, INK, PAPER, BLACK, WHITE = T["accents"]["red"]["dark"]["accent"], T["modes"]["light"]["text"], T["modes"]["dark"]["text"], "#000000", "#ffffff"
GREY, GREY_L = T["modes"]["dark"]["text_secondary"], T["modes"]["light"]["text_secondary"]

# The construction, in units of a 64-unit field.
C, R = 32, 28          # centre and radius of the disc
H = 12                 # stem edges at x = C -+ H
A = 6                  # notch apexes at y = C +- A
K = 1.5                # slope of the diagonal, 3 down for 2 across
SEAM, SEAM_SMALL = 3, 2  # gap around the beam; the small mark (under 24 px) has less air and a bigger beam

n = lambda v: f"{v:.2f}".rstrip("0").rstrip(".")


def geometry(seam=SEAM):
    """The N (a disc with two notches) and the beam (what the upper notch took out, less the seam), as two paths."""
    L = math.hypot(1, K)
    def hit(x, y):  # up the diagonal from (x, y) to the circle
        ox, oy, dx, dy = x - C, y - C, 1 / L, K / L
        b = ox * dx + oy * dy
        t = -b - math.sqrt(b * b - (ox * ox + oy * oy - R * R))
        return x + t * dx, y + t * dy
    xl, xr, y0 = C - H, C + H, C - math.sqrt(R * R - H * H)
    a = hit(xr, C + A)
    N = f"M{n(a[0])} {n(a[1])}L{xr} {C + A}V{n(y0)}A{R} {R} 0 0 1 {n(2 * C - a[0])} {n(2 * C - a[1])}L{xl} {C - A}V{n(2 * C - y0)}A{R} {R} 0 0 1 {n(a[0])} {n(a[1])}Z"
    gap, xg = seam * L / K, xr - seam
    e = hit(xr + gap, C + A)
    beam = f"M{n(e[0])} {n(e[1])}A{R} {R} 0 0 1 {n(xg)} {n(C - math.sqrt(R * R - (xg - C) ** 2))}V{n(C + A + K * (xg - xr - gap))}Z"
    return N, beam


def mark(ink, beam=RED, server=False, seam=SEAM):
    """The mark as SVG content in the 64 field. The server mark is the same drawing turned half a turn: the N stays an N and the light comes from below."""
    N, b = geometry(seam)
    s = f'<path fill="{ink}" d="{N}"/>' + (f'<path fill="{beam}" d="{b}"/>' if beam else "")
    return f'<g transform="rotate(180 {C} {C})">{s}</g>' if server else s


# ---- wordmark: Inter Display ExtraBold, outlined ----
_font = None
def outline(text, size, x=0.0, y=0.0, track=0.0, fill=PAPER, name="InterDisplay-ExtraBold", anchor="start"):
    """`text` as one path, baseline at (x, y). Returns (svg, width)."""
    global _font
    from fontTools.pens.svgPathPen import SVGPathPen
    from fontTools.pens.transformPen import TransformPen
    from fontTools.ttLib import TTCollection
    if _font is None:
        p = os.environ.get("INTER_TTC", "/usr/share/fonts/inter/Inter.ttc")
        _font = {f["name"].getDebugName(6): f for f in TTCollection(p).fonts}
    f = _font[name]
    gs, cmap, k = f.getGlyphSet(), f.getBestCmap(), size / f["head"].unitsPerEm
    w = sum(gs[cmap[ord(ch)]].width * k + track * size for ch in text) - track * size
    x -= {"start": 0, "middle": w / 2, "end": w}[anchor]
    pen = SVGPathPen(gs, ntos=n)
    for ch in text:
        g = gs[cmap[ord(ch)]]
        g.draw(TransformPen(pen, (k, 0, 0, -k, x, y)))
        x += g.width * k + track * size
    return f'<path fill="{fill}" d="{pen.getCommands()}"/>', w


CAP = 1490 / 2048  # Inter's cap height
WORD_TRACK = 0.02


def doc(w, h, body, title=""):
    t = f"<title>{title}</title>" if title else ""
    return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {n(w)} {n(h)}" width="{n(w)}" height="{n(h)}">{t}{body}</svg>\n'


def horizontal(ink, beam=RED, server=False, sub=GREY):
    """Disc 56, cap height 32 (4/7 of the disc), gap 16; the name is centred on the disc. Box: the 64 field plus the word."""
    size = 32 / CAP
    word, w = outline("NOCTURNE", size, 76, 48, WORD_TRACK, ink)
    x = 76 + w
    if server:
        s, sw = outline("SERVER", size, x + 14, 48, WORD_TRACK, sub, "InterDisplay-Medium")
        word, x = word + s, x + 14 + sw
    return doc(x + 4, 64, mark(ink, beam, server) , "NOCTURNE Server" if server else "NOCTURNE").replace("</svg>", word + "</svg>")


def stacked(ink, beam=RED, tag=GREY):
    size = 28 / CAP
    word, w = outline("NOCTURNE", size, 0, 0, WORD_TRACK, ink)
    W = w + 8
    word, _ = outline("NOCTURNE", size, W / 2, 156, WORD_TRACK, ink, anchor="middle")
    line, _ = outline("YOUR MEDIA. YOUR NIGHT.", 9.5, W / 2, 178, 0.13, tag, "Inter-Medium", "middle")
    s = 112 / 56
    return doc(W, 182, f'<g transform="translate({n(W / 2 - 32 * s)} -8) scale({n(s)})">{mark(ink, beam)}</g>{word}{line}', "NOCTURNE. Your media. Your night.")


def squircle(x, y, s, e=5.0, steps=24):
    """The tile outline, a superellipse (|x|^5 + |y|^5 = 1)."""
    pts = []
    for i in range(steps * 4):
        t = 2 * math.pi * i / (steps * 4)
        c, d = math.cos(t), math.sin(t)
        pts.append((x + s / 2 + math.copysign(abs(c) ** (2 / e), c) * s / 2, y + s / 2 + math.copysign(abs(d) ** (2 / e), d) * s / 2))
    # Catmull-Rom through the points, written as cubics: smooth at any size.
    m, o = len(pts), f"M{n(pts[0][0])} {n(pts[0][1])}"
    for i in range(m):
        p0, p1, p2, p3 = pts[i - 1], pts[i], pts[(i + 1) % m], pts[(i + 2) % m]
        o += "C" + " ".join(n(v) for v in (p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6, p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6, p2[0], p2[1]))
    return o + "Z"


def tile(server=False):
    """App icon, 512 field: a 480 squircle of black glass, 16 px margin, the disc at 60 % of the tile."""
    d = squircle(16, 16, 480)
    s = 288 / 56
    return doc(512, 512, f'''<defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#26282d"/><stop offset=".5" stop-color="#101113"/><stop offset="1" stop-color="#000000"/></linearGradient><linearGradient id="e" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".28"/><stop offset=".4" stop-color="#fff" stop-opacity=".06"/><stop offset="1" stop-color="#fff" stop-opacity=".1"/></linearGradient></defs><path fill="url(#g)" d="{d}"/><path fill="none" stroke="url(#e)" stroke-width="4" d="{squircle(18, 18, 476)}"/><g transform="translate({n(256 - 32 * s)} {n(256 - 32 * s)}) scale({n(s)})">{mark(PAPER, RED, server)}</g>''', "NOCTURNE Server" if server else "NOCTURNE")


def small_tile(server=False):
    """16 to 32 px: no gradient or edge, no margin around the tile, the disc at 81 %, the small seam."""
    s = 52 / 56
    return doc(64, 64, f'<path fill="{BLACK}" d="{squircle(0, 0, 64)}"/><g transform="translate({n(32 - 32 * s)} {n(32 - 32 * s)}) scale({n(s)})">{mark(PAPER, RED, server, SEAM_SMALL)}</g>', "NOCTURNE")


def phase(x, y, r, shift, ink, cut):
    """One disc of the motif, split by the mark's diagonal at `shift` (-1..1) of its radius: `ink` left of the cut, `cut` right."""
    L = math.hypot(1, K)
    ux, uy, vx, vy = K / L, -1 / L, 1 / L, K / L  # across and along the diagonal
    g = r * SEAM / R / 2
    def piece(d, side):
        if abs(d) >= r: return ""
        h = math.sqrt(r * r - d * d)
        ax, ay, bx, by = x + ux * d - vx * h, y + uy * d - vy * h, x + ux * d + vx * h, y + uy * d + vy * h
        big = 1 if d * side < 0 else 0
        return f"M{n(ax)} {n(ay)}A{n(r)} {n(r)} 0 {big} {1 if side > 0 else 0} {n(bx)} {n(by)}Z"
    d = shift * r
    out = ""
    if ink and piece(d - g, -1): out += f'<path fill="{ink}" d="{piece(d - g, -1)}"/>'
    if cut and piece(d + g, 1): out += f'<path fill="{cut}" d="{piece(d + g, 1)}"/>'
    return out


def phases(w, h, cols, rows, ink, dim, red_at):
    """The motif: discs on a square grid, the cut travelling across them like a moon through its phases. One disc carries the beam."""
    c, r = w / cols, w / cols * 0.36
    o = ""
    for j in range(rows):
        for i in range(cols):
            s = -0.8 + 1.6 * ((i + j * 2) % cols) / max(cols - 1, 1)
            o += phase(c * (i + .5), h / rows * (j + .5), r, s, ink, RED if (i, j) == red_at else dim)
    return o


def card(w, h, word, disc, cx, cy, x, base, url=True):
    """Black, one oversized mark leaving the frame, the beam lighting the dark behind it."""
    s = disc / 56
    size = word / CAP
    name, _ = outline("NOCTURNE", size, x, base, WORD_TRACK, PAPER)
    line, _ = outline("YOUR MEDIA. YOUR NIGHT.", word * .36, x + word * .04, base + word * .92, .13, GREY, "Inter-Medium")
    rail = f'<rect x="{n(x + word * .04)}" y="{n(base - word * 1.72)}" width="{n(word * .5)}" height="{n(max(4, word * .06))}" rx="{n(max(2, word * .03))}" fill="{RED}"/>'
    foot, _ = outline("nocturne.ifsvivek.in", word * .26, x + word * .04, h - word * .62, .01, GREY, "Inter-Medium") if url else ("", 0)
    glow = f'<defs><radialGradient id="r" gradientUnits="userSpaceOnUse" cx="{n(cx + 4 * s)}" cy="{n(cy - 30 * s)}" r="{n(42 * s)}"><stop offset="0" stop-color="{RED}" stop-opacity=".42"/><stop offset=".45" stop-color="{RED}" stop-opacity=".12"/><stop offset="1" stop-color="{RED}" stop-opacity="0"/></radialGradient></defs>'
    return doc(w, h, f'{glow}<rect width="{w}" height="{h}" fill="{BLACK}"/><rect width="{w}" height="{h}" fill="url(#r)"/><g transform="translate({n(cx - 32 * s)} {n(cy - 32 * s)}) scale({n(s)})">{mark(PAPER)}</g>{rail}{name}{line}{foot}', "NOCTURNE. Your media. Your night.")


def render(svg, w, h=None):
    out = subprocess.run(["rsvg-convert", "-w", str(w), *(["-h", str(h)] if h else [])], input=svg.encode(), capture_output=True, check=True).stdout
    from PIL import Image
    return Image.open(io.BytesIO(out)).convert("RGBA")


def grain(im, amount=7, seed=7):
    """Film grain for the raster cards: monochrome noise, never baked into an SVG."""
    from PIL import Image, ImageChops
    rnd = random.Random(seed)
    noise = Image.frombytes("L", im.size, bytes(rnd.randrange(amount * 2) for _ in range(im.width * im.height)))
    return ImageChops.add(im.convert("RGB"), Image.merge("RGB", [noise] * 3), offset=-amount // 2)


def draw():
    f = {}
    for name, server in (("mark", False), ("server-mark", True)):
        f[f"{name}-positive"] = doc(64, 64, mark(INK, RED, server))
        f[f"{name}-negative"] = doc(64, 64, mark(PAPER, RED, server))
    f["mark-mono-black"], f["mark-mono-white"] = doc(64, 64, mark(BLACK, None)), doc(64, 64, mark(WHITE, None))
    f["mark-accent"] = doc(64, 64, mark(RED, None))
    f["mark-small-positive"], f["mark-small-negative"] = doc(64, 64, mark(INK, seam=SEAM_SMALL)), doc(64, 64, mark(PAPER, seam=SEAM_SMALL))
    f["lockup-horizontal-positive"], f["lockup-horizontal-negative"] = horizontal(INK, sub=GREY_L), horizontal(PAPER)
    f["lockup-stacked-positive"], f["lockup-stacked-negative"] = stacked(INK, tag=GREY_L), stacked(PAPER)
    f["server-lockup-positive"], f["server-lockup-negative"] = horizontal(INK, server=True, sub=GREY_L), horizontal(PAPER, server=True)
    f["app-icon"], f["app-icon-small"] = tile(), small_tile()
    f["server-icon"], f["server-icon-small"] = tile(True), small_tile(True)
    for name, mode, ink in (("motif-phases", "dark", PAPER), ("motif-phases-light", "light", INK)):
        m = T["modes"][mode]
        f[name] = doc(1600, 800, f'<rect width="1600" height="800" fill="{m["frame"]}"/>' + phases(1600, 800, 8, 4, ink, m["hairline"], (2, 1)))
    f["social-card"] = card(1200, 630, 66, 640, 1010, 330, 76, 318)
    f["banner"] = card(1600, 400, 80, 620, 1300, 220, 90, 212, url=False)
    os.makedirs(SVG, exist_ok=True)
    for k, v in f.items(): open(os.path.join(SVG, k + ".svg"), "w").write(v)
    def put(text, *paths):
        for p in paths: open(os.path.join(ROOT, p), "w").write(text)
    put(f["app-icon-small"], "brand/favicon.svg", "website/static/favicon.svg")
    put(f["app-icon"], "packaging/nocturne.svg", "website/static/icon.svg")
    put(f["server-icon-small"], "crates/server/web/favicon.svg")
    # In a UI the disc takes the text colour and the beam the accent, so there the two parts are masks (dashboard, site) or tinted pictures (app).
    N, beam = geometry()
    part = lambda d, turn="": doc(64, 64, f'<path {turn}d="{d}"/>')
    half = 'transform="rotate(180 32 32)" '
    put(part(N), "website/static/mark-disc.svg", "crates/app/assets/icons/mark_disc.svg")
    put(part(beam), "website/static/mark-beam.svg", "crates/app/assets/icons/mark_beam.svg")
    put(part(N, half), "crates/server/web/mark-disc.svg")
    put(part(beam, half), "crates/server/web/mark-beam.svg")
    print(len(f), "SVGs")


def raster():
    svg = lambda k: open(os.path.join(SVG, k + ".svg")).read()
    os.makedirs(PNG, exist_ok=True)
    icons = {}
    for px in (16, 24, 32, 48, 64, 128, 256, 512, 1024):
        icons[px] = render(svg("app-icon-small" if px <= 32 else "app-icon"), px)
        icons[px].save(os.path.join(PNG, f"nocturne-{px}.png"), optimize=True)
    icons[48].save(os.path.join(HERE, "favicon.ico"), sizes=[(s, s) for s in (16, 32, 48)], append_images=[icons[16], icons[32]])
    # 256 colours keep the grain and stay well under the 300 kB some link previews allow.
    grain(render(svg("social-card"), 1200, 630)).quantize(256).save(os.path.join(HERE, "social-card-1200x630.png"), optimize=True)
    grain(render(svg("social-card"), 1200, 630)).save(os.path.join(ROOT, "website/static/og.jpg"), quality=86, optimize=True, progressive=True, subsampling=0)
    grain(render(svg("banner"), 1600, 400)).quantize(256).save(os.path.join(HERE, "banner-1600x400.png"), optimize=True)
    for px in (48, 128, 256, 512): shutil.copy(os.path.join(PNG, f"nocturne-{px}.png"), os.path.join(ROOT, f"packaging/icons/nocturne-{px}.png"))
    for src, dst in (("png/nocturne-256.png", "icon-256.png"), ("png/nocturne-48.png", "favicon-48.png"), ("favicon.ico", "favicon.ico")): shutil.copy(os.path.join(HERE, src), os.path.join(ROOT, "website/static", dst))
    print(len(icons), "icons")


if __name__ == "__main__":
    raster() if "--png" in sys.argv else draw()
