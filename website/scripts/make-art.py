#!/usr/bin/env python3
"""Draws the site's demo film art: invented titles, one shape and one light each (docs/BRAND.md, Pictures). No real film, no photo.
python3 website/scripts/make-art.py            writes website/static/art/<slug>.svg (posters, 2:3) and hero.svg
python3 website/scripts/make-art.py --wide DIR writes every scene as 2:3 and 16:9 into DIR (for a throwaway demo library)"""
import math, random, sys
from pathlib import Path

RED, PAPER = "#dc2626", "#f1f2f4"


class Scene:
    def __init__(self, w, h):
        self.w, self.h, self.defs, self.body = w, h, [], []

    def add(self, s): self.body.append(s)

    def grad(self, stops, kind="linear", at="0 0 0 1"):
        i = f"g{len(self.defs)}"
        s = "".join(f'<stop offset="{o}" stop-color="{c}"' + (f' stop-opacity="{a}"' if a != 1 else "") + "/>" for o, c, a in stops)
        if kind == "linear":
            a = at.split()
            self.defs.append(f'<linearGradient id="{i}" x1="{a[0]}" y1="{a[1]}" x2="{a[2]}" y2="{a[3]}">{s}</linearGradient>')
        else: self.defs.append(f'<radialGradient id="{i}">{s}</radialGradient>')
        return f"url(#{i})"

    def fill(self, c): self.add(f'<path fill="{c}" d="M0 0H{self.w}V{self.h}H0Z"/>')
    def sky(self, *stops): self.fill(self.grad([(o, c, 1) for o, c in stops]))
    def disc(self, x, y, r, c): self.add(f'<circle cx="{x:.0f}" cy="{y:.0f}" r="{r:.0f}" fill="{c}"/>')
    def glow(self, x, y, r, c, a=.6): self.disc(x, y, r, self.grad([(0, c, a), (.4, c, a * .4), (1, c, 0)], "radial"))
    def rect(self, x, y, w, h, c, r=0): self.add(f'<rect x="{x:.0f}" y="{y:.0f}" width="{w:.0f}" height="{h:.0f}"' + (f' rx="{r}"' if r else "") + f' fill="{c}"/>')
    def path(self, d, c, extra=""): self.add(f'<path fill="{c}" d="{d}"{extra}/>')

    def ridge(self, y, amp, seed, c, rough=1.0):
        w, h, rnd = self.w, self.h, random.Random(seed)
        ph = [rnd.uniform(0, 6.28) for _ in range(4)]
        k = w / 900
        pts = []
        for n in range(41):
            t = n / 40
            v = sum(math.sin(t * k * f * 6.28 + p) * a for f, p, a in zip((1.3, 2.9, 5.7, 11.3), ph, (.55, .3, .12 * rough, .06 * rough)))
            pts.append(f"{t * w:.0f} {y + v * amp:.0f}")
        self.path(f"M0 {h}L" + "L".join(pts) + f"L{w} {h}Z", c)

    def svg(self):
        return f'<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {self.w} {self.h}" width="{self.w}" height="{self.h}"><defs>{"".join(self.defs)}</defs>{"".join(self.body)}</svg>\n'


# x is the picture's subject: the middle of a poster, the right third of a wide still (the title sits on the left).
def at(s): return s.w * (.5 if s.h > s.w else .69)


def night_ferry(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.sky((0, "#050304"), (.62, "#1c0709"), (.63, "#0b0506"), (1, "#020101"))
    sea = h * .63
    s.glow(x, h * .4, m * .85, RED, .6)
    s.disc(x, h * .4, m * .27, PAPER)
    s.rect(0, sea, s.w, h - sea, s.grad([(0, "#170709", 1), (1, "#020101", 1)]))
    for i in range(9):  # the moon on the water
        ww = m * (.5 - i * .035) * (1 if i % 2 else .7)
        s.rect(x - ww / 2, sea + m * (.03 + i * .042), ww, m * .011, "#f1f2f4" if i < 2 else "#7c2a2a", 3)
    u, y = m / 600, sea + 6 * m / 600
    s.path(f"M{x - 210 * u:.0f} {y - 44 * u:.0f}H{x + 200 * u:.0f}L{x + 170 * u:.0f} {y:.0f}H{x - 180 * u:.0f}Z", "#070304")
    s.path(f"M{x - 140 * u:.0f} {y - 44 * u:.0f}v{-34 * u:.0f}h{250 * u:.0f}l{26 * u:.0f} {34 * u:.0f}ZM{x - 70 * u:.0f} {y - 78 * u:.0f}v{-28 * u:.0f}h{130 * u:.0f}v{28 * u:.0f}ZM{x + 0 * u:.0f} {y - 106 * u:.0f}v{-40 * u:.0f}h{26 * u:.0f}v{40 * u:.0f}Z", "#070304")
    for i in range(9): s.rect(x + (-122 + i * 25) * u, y - 66 * u, 11 * u, 9 * u, RED if i == 6 else "#e8b98a", 1)


def red_meridian(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.sky((0, "#120304"), (1, "#2a0608"))
    s.disc(x, h * .42, m * .36, RED)
    s.path(f"M0 {h * .6:.0f}L{s.w} {h * .36:.0f}V{h}H0Z", "#0d0203")
    s.path(f"M0 {h * .74:.0f}L{s.w} {h * .56:.0f}V{h}H0Z", "#060102")


def salt_road(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    hz = h * .46
    s.sky((0, "#d9d2c4"), (.46, "#efe8da"), (.47, "#c9c0ae"), (1, "#8f8677"))
    s.disc(x, hz - m * .1, m * .13, "#d3452a")
    s.rect(0, hz, s.w, h - hz, s.grad([(0, "#d5ccba", 1), (1, "#a49a88", 1)]))
    s.path(f"M{x - 5:.0f} {hz:.0f}H{x + 5:.0f}L{x + m * .52:.0f} {h}H{x - m * .52:.0f}Z", "#23221f")
    for i in range(6):
        a, b = (i / 6) ** 2, ((i + .5) / 6) ** 2
        ya, yb = hz + (h - hz) * a, hz + (h - hz) * b
        s.path(f"M{x - 1 - 9 * a:.0f} {ya:.0f}H{x + 1 + 9 * a:.0f}L{x + 1 + 9 * b:.0f} {yb:.0f}H{x - 1 - 9 * b:.0f}Z", "#efe8da")


def echo_valley(s):
    h, m = s.h, min(s.w, s.h)
    s.sky((0, "#0b1512"), (.5, "#24463b"), (1, "#0a1310"))
    s.disc(at(s) + m * .12, h * .24, m * .08, "#e7efe6")
    for i, c in enumerate(("#3f7564", "#2a5a4b", "#1a4136", "#0f2a23", "#071511")): s.ridge(h * (.38 + i * .125), m * .12, 21 + i, c)


def lumen_gate(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.sky((0, "#120b04"), (1, "#2a1807"))
    for i, c in enumerate(("#3b210b", "#6a3c10", "#a26016", "#d88e24", "#f4c464", "#1a0f05")):
        r = m * (.5 - i * .075)
        s.path(f"M{x - r:.0f} {h}V{h * .46:.0f}A{r:.0f} {r:.0f} 0 0 1 {x + r:.0f} {h * .46:.0f}V{h}Z", c)
    s.disc(x, h - m * .16, m * .018, "#f4c464"); s.rect(x - m * .015, h - m * .14, m * .03, m * .14, "#f4c464", 4)


def cinder_hill(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.sky((0, "#08070a"), (.7, "#2b1210"), (1, "#5a1f12"))
    s.glow(x, h * .72, m * .8, "#f2683a", .6)
    s.path(f"M{x - m * 1.3:.0f} {h}Q{x:.0f} {h * .36:.0f} {x + m * 1.3:.0f} {h}Z", "#0b0607")
    u, y = m / 600, h * .69
    s.path(f"M{x - 38 * u:.0f} {y:.0f}v{-44 * u:.0f}l{38 * u:.0f} {-34 * u:.0f}l{38 * u:.0f} {34 * u:.0f}v{44 * u:.0f}Z", "#0b0607")
    s.rect(x - 9 * u, y - 36 * u, 18 * u, 18 * u, "#ffb56b")
    rnd = random.Random(4)
    for _ in range(26): s.disc(x + rnd.uniform(-1, 1) * m * .45, h * rnd.uniform(.08, .6), rnd.uniform(1.2, 3.2) * u, "#f2683a")


def tin_harbor(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.sky((0, "#c5cfcb"), (.66, "#8fa39e"), (1, "#5c716c"))
    u = m / 600
    for dx, k, c in ((-170, .72, "#6d827d"), (150, .8, "#516762"), (-30, 1.15, "#1d2b28")):
        b, X = h * .72, x + dx * u
        s.path(f"M{X:.0f} {b:.0f}l{34 * u * k:.0f} {-300 * u * k:.0f}h{14 * u * k:.0f}l{34 * u * k:.0f} {300 * u * k:.0f}h{-16 * u * k:.0f}l{-25 * u * k:.0f} {-240 * u * k:.0f}l{-25 * u * k:.0f} {240 * u * k:.0f}ZM{X - 110 * u * k:.0f} {b - 330 * u * k:.0f}l{330 * u * k:.0f} {-60 * u * k:.0f}v{16 * u * k:.0f}l{-330 * u * k:.0f} {60 * u * k:.0f}ZM{X + 196 * u * k:.0f} {b - 380 * u * k:.0f}h{4 * u * k:.0f}v{130 * u * k:.0f}h{-4 * u * k:.0f}Z", c)
    s.rect(x + (-30 + 176) * u, h * .72 - 290 * u, 62 * u, 40 * u, RED)
    s.rect(0, h * .72, s.w, h * .28, "#1d2b28")
    for i in range(7): s.rect(x + math.sin(i * 2.1) * m * .3 - m * .1, h * (.755 + i * .033), m * (.12 + .06 * (i % 3)), 3, "#5c716c", 1)


def opal_sky(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.sky((0, "#2a1a24"), (.4, "#7a4450"), (.72, "#e09a7e"), (1, "#f6d9b8"))
    r = m * .16
    s.path(f"M{x:.0f} {h * .16:.0f}a{r:.0f} {r:.0f} 0 1 1 {-r:.0f} {r * 1.5:.0f}a{r * .92:.0f} {r * .92:.0f} 0 0 0 {r:.0f} {-r * 1.5:.0f}Z", "#fbf1e4")
    for i, c in enumerate(("#8b4a4d", "#5c2f38", "#2a1a24")): s.ridge(h * (.74 + i * .08), m * .05, 40 + i, c, .3)


def quiet_storm(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.sky((0, "#14171b"), (.75, "#3b4249"), (1, "#1a1d21"))
    rnd, d = random.Random(9), ""
    for _ in range(int(130 * s.w / m)):
        a, b, l = rnd.uniform(0, s.w), rnd.uniform(-20, h * .86), rnd.uniform(20, 70) * m / 600
        d += f"M{a:.0f} {b:.0f}l{-l * .32:.0f} {l:.0f}"
    s.add(f'<path d="{d}" stroke="#aab2ba" stroke-opacity=".4" stroke-width="2"/>')
    u, y = m / 600, h * .86
    s.rect(0, y, s.w, h - y, "#0c0d0f")
    s.glow(x, y - 120 * u, 260 * u, RED, .35)
    s.path(f"M{x - 110 * u:.0f} {y - 150 * u:.0f}a{110 * u:.0f} {96 * u:.0f} 0 0 1 {220 * u:.0f} 0Z", RED)
    s.path(f"M{x - 2 * u:.0f} {y - 150 * u:.0f}h{4 * u:.0f}v{60 * u:.0f}h{-4 * u:.0f}ZM{x - 24 * u:.0f} {y:.0f}l{8 * u:.0f} {-104 * u:.0f}h{32 * u:.0f}l{8 * u:.0f} {104 * u:.0f}Z", "#08090a")
    s.disc(x, y - 122 * u, 15 * u, "#08090a")


def deep_orbit(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.fill("#040405")
    rnd = random.Random(12)
    for _ in range(int(70 * s.w / m)): s.disc(rnd.uniform(0, s.w), rnd.uniform(0, h), rnd.choice((1, 1, 2)), "#9a9ea6")
    r, y = m * .29, h * .45
    s.disc(x, y, r, s.grad([(0, "#e9d3b4", 1), (.5, "#9c6a43", 1), (1, "#21110b", 1)], at="0 0 1 1"))
    for k, c in ((1.72, "#caa37a"), (1.5, "#7c5a3f")):
        s.add(f'<path d="M{x - r * k:.0f} {y:.0f}a{r * k:.0f} {r * k * .24:.0f} 0 0 0 {2 * r * k:.0f} 0" fill="none" stroke="{c}" stroke-width="{m * .02:.0f}" transform="rotate(-18 {x:.0f} {y:.0f})"/>')
    s.disc(x - r * 1.3, y + r * 1.5, m * .022, RED)


def vesper(s):
    w, h, m = s.w, s.h, min(s.w, s.h)
    s.fill("#08080a")
    c, rnd = m / 6, random.Random(3)
    n, k = round(w / c), round(h / (c * 1.15))
    cw, ch = w / n, h / k
    lit = (round(at(s) / cw - .5) + (1 if h > w else 0), round(k * .4))
    lx, ly = (lit[0] + .5) * cw, (lit[1] + .5) * ch
    for j in range(k):
        for i in range(n):
            if (i, j) != lit:
                g = rnd.choice((20, 24, 28, 34)); s.rect(i * cw + cw * .2, j * ch + ch * .18, cw * .6, ch * .64, f"rgb({g},{g},{g + 4})", 3)
    s.glow(lx, ly, m * .55, RED, .55)
    s.rect(lx - cw * .3, ly - ch * .32, cw * .6, ch * .64, "#ff8a5c", 3)
    s.disc(lx, ly + ch * .06, cw * .09, "#2a0808"); s.path(f"M{lx - cw * .17:.0f} {ly + ch * .32:.0f}a{cw * .17:.0f} {cw * .19:.0f} 0 0 1 {cw * .34:.0f} 0Z", "#2a0808")


def iron_tide(s):
    x, h, m = at(s), s.h, min(s.w, s.h)
    s.sky((0, "#e4dfd6"), (.6, "#c2b9ac"), (1, "#8d857a"))
    s.disc(x, h * .34, m * .2, "#c43a22")
    for i, c in enumerate(("#8f8d88", "#62645f", "#454844", "#2b2e2b", "#141614")):
        step, amp, y, d = m * (.2 + i * .035), m * (.045 + i * .012), h * (.48 + i * .11), ""
        X = -step * (.3 * i % 1) - step
        d = f"M{X:.0f} {y:.0f}"
        while X < s.w: d += f"q{step / 2:.0f} {-amp * 2:.0f} {step:.0f} 0"; X += step
        s.path(d + f"V{h}H0Z", c)


SCENES = {f.__name__.replace("_", "-"): f for f in (night_ferry, red_meridian, salt_road, echo_valley, lumen_gate, cinder_hill, tin_harbor, opal_sky, quiet_storm, deep_orbit, vesper, iron_tide)}


def draw(f, w, h):
    s = Scene(w, h); f(s); return s.svg()


if __name__ == "__main__":
    wide = sys.argv[1:2] == ["--wide"]
    out = Path(sys.argv[2]) if wide else Path(__file__).resolve().parents[1] / "static/art"
    out.mkdir(parents=True, exist_ok=True)
    for name, f in SCENES.items():
        (out / f"{name}.svg").write_text(draw(f, 400, 600))
        if wide: (out / f"{name}-wide.svg").write_text(draw(f, 1600, 900))
    if not wide: (out / "hero.svg").write_text(draw(night_ferry, 1920, 1080))
