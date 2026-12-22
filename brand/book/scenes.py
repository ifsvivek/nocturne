"""The book's pictures, all drawn from the mark's own parts: the disc, the 3:2 beam, the horizon, the seat, one red thing."""
import math, random

RED, PAPER = "#dc2626", "#f1f2f4"
_id = 0


def wrap(w, h, body, defs=""):
    return f'<svg class="scene" viewBox="0 0 {w} {h}" preserveAspectRatio="xMidYMid slice" xmlns="http://www.w3.org/2000/svg"><defs>{defs}</defs>{body}</svg>'


def uid():
    global _id
    _id += 1
    return f"s{_id}"


def lin(i, stops, v="0 0 0 1"):
    a = v.split()
    return f'<linearGradient id="{i}" x1="{a[0]}" y1="{a[1]}" x2="{a[2]}" y2="{a[3]}">' + "".join(f'<stop offset="{o}" stop-color="{c}" stop-opacity="{p}"/>' for o, c, p in stops) + "</linearGradient>"


def rad(i, stops):
    return f'<radialGradient id="{i}">' + "".join(f'<stop offset="{o}" stop-color="{c}" stop-opacity="{p}"/>' for o, c, p in stops) + "</radialGradient>"


def seats(w, y, size, fill, red=None, gap=.22, redfill=RED, off=0.0):
    o, step, i = "", size * (1 + gap), 0
    x = -size * off
    while x < w:
        c = redfill if i == red else fill
        r = size * .3
        o += f'<path fill="{c}" d="M{x:.1f} {y + size * 1.6:.1f}V{y + r:.1f}a{r:.1f} {r:.1f} 0 0 1 {r:.1f} {-r:.1f}h{size - 2 * r:.1f}a{r:.1f} {r:.1f} 0 0 1 {r:.1f} {r:.1f}V{y + size * 1.6:.1f}Z"/>'
        x, i = x + step, i + 1
    return o


def ridge(w, h, y, amp, seed, fill):
    rnd = random.Random(seed)
    ph = [rnd.uniform(0, 6.28) for _ in range(4)]
    pts = []
    for k in range(61):
        t = k / 60
        v = sum(math.sin(t * f * 6.28 + p) * a for f, p, a in zip((1.1, 2.3, 4.7, 9.1), ph, (.55, .3, .12, .05)))
        pts.append(f"{t * w:.1f} {y + v * amp:.1f}")
    return f'<path fill="{fill}" d="M0 {h}L' + "L".join(pts) + f'L{w} {h}Z"/>'


def projection(w=1200, h=900):
    """A red beam at the mark's slope falls across a dark room onto the rows."""
    a, b, c = uid(), uid(), uid()
    x = w * .30
    y1 = h * .80
    body = f'<rect width="{w}" height="{h}" fill="#000"/><path fill="url(#{a})" d="M{x} 0H{x + w * .13}L{x + w * .13 + y1 / 1.5 * .95:.0f} {y1}H{x + y1 / 1.5 * .42:.0f}Z"/><ellipse cx="{x + y1 / 1.5 * .72 + w * .06:.0f}" cy="{y1}" rx="{w * .3}" ry="{h * .11}" fill="url(#{b})"/>'
    for i, (s, col) in enumerate(((54, "#1b1012"), (74, "#120b0d"), (104, "#070607"))):
        body += seats(w, h * (.76 + i * .085), s, col, off=(.4, .1, .65)[i])
    return wrap(w, h, body, lin(a, [(0, "#ff5a4a", .95), (.55, RED, .5), (1, RED, .16)]) + rad(b, [(0, "#ff6a55", .75), (.6, RED, .25), (1, RED, 0)]))


def moonrise(w=1200, h=900, glow=RED, disc=PAPER, cx=.62, cy=.46, r=.27):
    """The disc behind black hills."""
    a, b = uid(), uid()
    R = h * r
    body = f'<rect width="{w}" height="{h}" fill="url(#{b})"/><circle cx="{w * cx}" cy="{h * cy}" r="{R * 2.6}" fill="url(#{a})"/><circle cx="{w * cx}" cy="{h * cy}" r="{R}" fill="{disc}"/>'
    for i, c in enumerate(("#2a1013", "#170a0c", "#070405")): body += ridge(w, h, h * (.62 + .12 * i), h * .12, 5 + i, c)
    return wrap(w, h, body, rad(a, [(0, glow, .55), (.45, glow, .2), (1, glow, 0)]) + lin(b, [(0, "#000", 1), (1, "#1c0a0c", 1)]))


def red_seat(w=900, h=1200):
    """An empty house, one seat taken."""
    a = uid()
    body = f'<rect width="{w}" height="{h}" fill="#000"/><ellipse cx="{w * .5}" cy="0" rx="{w * .9}" ry="{h * .5}" fill="url(#{a})"/>'
    rows = 7
    for i in range(rows):
        s = 62 + i * 17
        g = 20 + i * 5
        body += seats(w, h * .26 + i * (70 + i * 9), s, f"rgb({g},{g + 1},{g + 4})", red=3 if i == 3 else None, off=.35 if i % 2 else .8, gap=.16)
    return wrap(w, h, body, rad(a, [(0, "#cfd2d8", .30), (1, "#cfd2d8", 0)]))


def facade(w=900, h=700):
    """Late: every window dark but one."""
    body, rnd = f'<rect width="{w}" height="{h}" fill="#050506"/>', random.Random(3)
    cw, ch, a = w / 10, h / 7, uid()
    for j in range(8):
        for i in range(11):
            x, y = i * cw + 14, j * ch + 16
            on = (i, j) == (6, 3)
            g = rnd.choice((15, 17, 20, 23))
            if on: body += f'<circle cx="{x + cw * .35}" cy="{y + ch * .35}" r="{cw * 2.4}" fill="url(#{a})"/>'
            body += f'<rect x="{x:.0f}" y="{y:.0f}" width="{cw - 26:.0f}" height="{ch - 34:.0f}" rx="4" fill="{RED if on else f"rgb({g},{g + 1},{g + 4})"}"/>'
    return wrap(w, h, body, rad(a, [(0, RED, .5), (1, RED, 0)]))


def dish(w=900, h=700):
    """Rings of signal leaving a server: the server mark's light, seen from the side."""
    a = uid()
    body = f'<rect width="{w}" height="{h}" fill="#000"/><circle cx="{w * .24}" cy="{h}" r="{h}" fill="url(#{a})"/>'
    for i in range(1, 13): body += f'<circle cx="{w * .24}" cy="{h}" r="{i * h * .1:.0f}" fill="none" stroke="{PAPER if i != 5 else RED}" stroke-opacity="{.5 - i * .034 if i != 5 else 1:.2f}" stroke-width="{3 if i != 5 else 7}"/>'
    return wrap(w, h, body, rad(a, [(0, RED, .4), (1, RED, 0)]))


# Invented films for posters and heroes: one shape each.
def poster(k):
    a, b = uid(), uid()
    w, h = 400, 600
    bg = {0: "#1a0507", 1: "#101a24", 2: "#e9e4da", 3: "#08110e", 4: "#1c1208", 5: "#17111f", 6: "#0c0d10"}[k % 7]
    s = f'<rect width="{w}" height="{h}" fill="{bg}"/>'
    k %= 7
    if k == 0: s += f'<circle cx="200" cy="250" r="140" fill="{RED}"/><path d="M0 330L400 250V600H0Z" fill="#0b0203"/>'
    if k == 1: s += "".join(f'<rect x="{40 + i * 46}" y="{120 + i * 34}" width="30" height="480" fill="#7fa4b8" opacity="{.9 - i * .11}"/>' for i in range(7))
    if k == 2: s += '<path d="M0 600L200 120L400 600Z" fill="#20221f"/><circle cx="200" cy="120" r="46" fill="#d3532a"/>'
    if k == 3: s += "".join(ridge(400, 600, 260 + i * 80, 70, 20 + i, c) for i, c in enumerate(("#1f5a49", "#143c31", "#0a1f19")))
    if k == 4: s += "".join(f'<circle cx="200" cy="600" r="{420 - i * 70}" fill="{c}"/>' for i, c in enumerate(("#5b3413", "#8a4f17", "#c27a1e", "#efb04a", "#1c1208")))
    if k == 5: s += '<path d="M120 0H280L340 600H60Z" fill="#7a5fb0" opacity=".55"/><rect x="180" y="330" width="40" height="150" rx="20" fill="#0d0912"/>'
    if k == 6: s += f'<circle cx="250" cy="200" r="110" fill="{PAPER}"/><circle cx="205" cy="180" r="105" fill="{bg}"/><path d="M0 470H400V600H0Z" fill="#1d1f24"/>'
    return f'<svg viewBox="0 0 {w} {h}" preserveAspectRatio="xMidYMid slice" xmlns="http://www.w3.org/2000/svg">{s}</svg>'
