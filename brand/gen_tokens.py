#!/usr/bin/env python3
"""The NOCTURNE design tokens: base values below, everything else (accent derivatives, contrast table) computed. Standard library only.

  python3 brand/gen_tokens.py           write tokens.json, tokens.css (with components.css), contrast.json, the copies for the dashboard and the site, and crates/app/src/palette.rs
  python3 brand/gen_tokens.py --check   exit 1 if a generated file differs from what this script produces

It refuses to write when a pair misses WCAG 2.x AA: 4.5:1 for text, 3:1 for control outlines, focus rings and accent fills."""
import json, os, subprocess, sys

HERE = os.path.dirname(os.path.abspath(__file__))
ROOT = os.path.dirname(HERE)
CSS_COPIES = ("crates/server/web/tokens.css", "website/src/tokens.css")
JS_COPIES = ("crates/server/web/js/look.js", "website/static/look.js")
PALETTE_RS = "crates/app/src/palette.rs"

# #rrggbb, or [#rrggbb, alpha]. Same names in both modes.
MODES = {
    "dark": {
        "frame": "#000000", "surface": "#101113", "raised": "#1a1c20",
        "control": "#1a1c20", "control_hover": "#24272c",
        "hairline": "#26292e", "hairline_strong": ["#f1f2f4", 0.22], "edge": "#757a83",
        "text": "#f1f2f4", "text_secondary": "#969aa1", "text_tertiary": "#969aa1",
        "primary": "#f1f2f4", "primary_hover": "#ffffff", "on_primary": "#05070a",
        "ok": "#5cc98a", "warn": "#e3b341", "danger": "#f87171", "danger_tint": ["#f87171", 0.12],
        "hover": ["#ffffff", 0.07], "selected": ["#ffffff", 0.12], "track": ["#969aa1", 0.28], "scrim": ["#000000", 0.72],
    },
    "light": {
        "frame": "#f7f7f8", "surface": "#ffffff", "raised": "#eeeff1",
        "control": "#ffffff", "control_hover": "#eeeff1",
        "hairline": "#e0e2e6", "hairline_strong": ["#101113", 0.22], "edge": "#747981",
        "text": "#101113", "text_secondary": "#555a62", "text_tertiary": "#555a62",
        "primary": "#101113", "primary_hover": "#2a2d32", "on_primary": "#ffffff",
        "ok": "#17693e", "warn": "#7a5200", "danger": "#b0201f", "danger_tint": ["#b0201f", 0.10],
        "hover": ["#101113", 0.05], "selected": ["#101113", 0.09], "track": ["#555a62", 0.24], "scrim": ["#101113", 0.45],
    },
}
# Glass on: a translucent sheet. Glass off: the same box as a plain solid surface, so nothing moves when the flag flips.
GLASS = {
    "dark": {
        "on": {"fill": ["#161618", 0.82], "sheen_top": ["#ffffff", 0.055], "sheen_bottom": ["#ffffff", 0.012], "edge": ["#ffffff", 0.07], "highlight": ["#ffffff", 0.08], "shadow": ["#000000", 0.55]},
        "off": {"fill": ["#1a1c20", 1], "sheen_top": ["#ffffff", 0], "sheen_bottom": ["#ffffff", 0], "edge": ["#26292e", 1], "highlight": ["#ffffff", 0], "shadow": ["#000000", 0.4]},
        "text": "#f1f2f4", "text_secondary": "#c9cbd0",
    },
    "light": {
        "on": {"fill": ["#ffffff", 0.82], "sheen_top": ["#ffffff", 0.6], "sheen_bottom": ["#ffffff", 0.1], "edge": ["#101113", 0.10], "highlight": ["#ffffff", 0.9], "shadow": ["#101113", 0.22]},
        "off": {"fill": ["#ffffff", 1], "sheen_top": ["#ffffff", 0], "sheen_bottom": ["#ffffff", 0], "edge": ["#e0e2e6", 1], "highlight": ["#ffffff", 0], "shadow": ["#101113", 0.12]},
        "text": "#101113", "text_secondary": "#44484f",
    },
}
GLASS_GEOMETRY = {
    "on": {"blur": 20, "shadow_y": 6, "shadow_blur": 14, "shadow_spread": -6},
    "off": {"blur": 0, "shadow_y": 1, "shadow_blur": 2, "shadow_spread": 0},
}
# id: (label, dark fill, light fill, first try for accent-as-text dark, light, hover override). The rest is derived.
ACCENTS = {
    "red": ("Red", "#dc2626", "#dc2626", "#ef4444", "#b91c1c", "#b42318"),
    "blue": ("Blue", "#2f6fed", "#2563eb", "#6c9cff", "#1d4fc4", None),
    "violet": ("Violet", "#7c5cf0", "#6d4be0", "#a08bff", "#5a39c9", None),
    "teal": ("Teal", "#0f847b", "#0f766e", "#2fbfb2", "#0b5f58", None),
    "green": ("Green", "#1a8743", "#15803d", "#46c274", "#116532", None),
    "amber": ("Amber", "#f0a41c", "#c27a06", "#f0a41c", "#855300", None),
    "rose": ("Rose", "#dd2476", "#d01c6b", "#f4629f", "#ae1257", None),
    "graphite": ("Graphite", "#8d939c", "#565b63", "#b6bac1", "#44484f", None),
}
DEFAULT_ACCENT = "red"
SCALE = {
    "space": {"1": 4, "2": 8, "3": 12, "4": 16, "6": 24, "8": 32, "12": 48, "24": 96},
    "radius": {"xs": 4, "control": 8, "card": 10, "panel": 12, "pill": 999},
    "page_pad": {"0": 24, "768": 48, "1024": 80, "1280": 96},
    "type": {
        "family_display": ["Inter Display", "Inter", "Noto Sans", "sans-serif"],
        "family_ui": ["Inter", "Noto Sans", "sans-serif"],
        "family_mono": ["JetBrains Mono", "monospace"],
        "size": {"micro": 11, "caption": 12, "control": 13, "body": 15, "body_lg": 16, "heading": 24, "title": 28, "display": 56},
        "display": {"weight": 800, "tracking_em": -0.03, "line_height": 0.95, "case": "upper"},
    },
    "motion_ms": {"hover": 140, "base": 220, "slow": 300, "image": 550},
    "easing": {"glass": [0.22, 1, 0.36, 1]},
    "elevation": {
        "page": None,
        "raised": {"y": 4, "blur": 18, "dark": ["#000000", 0.45], "light": ["#101113", 0.08]},
        "overlay": {"y": 20, "blur": 56, "dark": ["#000000", 0.65], "light": ["#101113", 0.22]},
    },
    "focus": {"width": 2, "offset": 2, "halo": 4},
}


# ---- colour maths (WCAG 2.x) ----
def rgb(h): return tuple(int(h[i:i + 2], 16) for i in (1, 3, 5))
def hexa(c): return "#%02x%02x%02x" % tuple(round(v) for v in c)
def split(c): return (rgb(c), 1.0) if isinstance(c, str) else (rgb(c[0]), c[1])
def over(fg, bg):
    c, a = split(fg)
    return tuple(c[i] * a + bg[i] * (1 - a) for i in range(3))
def lum(c):
    f = lambda v: v / 12.92 if v <= 0.03928 else ((v + 0.055) / 1.055) ** 2.4
    r, g, b = (f(v / 255) for v in c)
    return 0.2126 * r + 0.7152 * g + 0.0722 * b
def ratio(a, b):
    x, y = sorted((lum(a), lum(b)), reverse=True)
    return (x + 0.05) / (y + 0.05)
def mix(a, b, t): return hexa([x + (y - x) * t for x, y in zip(rgb(a), rgb(b))])
def push(c, to, ok):
    """Move `c` towards `to` in 1 % steps until `ok`."""
    for i in range(101):
        m = mix(c, to, i / 100)
        if ok(m): return m
    raise SystemExit(f"no AA value for {c}")


def grounds(mode, tints=()):
    """Every opaque surface a label can sit on: the three bases, bare, hovered, selected and tinted, plus the control fills."""
    m, g = MODES[mode], {}
    for n in ("frame", "surface", "raised"):
        b = rgb(m[n])
        g[n] = b
        for t in ("hover", "danger_tint"): g[f"{n}+{t}"] = over(m[t], b)
        for t in tints: g[f"{n}+accent_tint"] = over(t, b)
    g["control"], g["control_hover"] = rgb(m["control"]), rgb(m["control_hover"])
    return g


def accent_grounds(mode, tint=None):
    """Where the accent itself goes: the bases and the control fills, and for accent text (`tint`) hovered and selected rows on the page or a card. On a raised overlay a hovered label uses `text`."""
    m = MODES[mode]
    g = {n: rgb(m[n]) for n in ("frame", "surface", "raised")}
    if tint is None: g.update(control=rgb(m["control"]), control_hover=rgb(m["control_hover"]))
    else:
        for n in ("frame", "surface"): g[f"{n}+hover"], g[f"{n}+accent_tint"] = over(m["hover"], rgb(m[n])), over(tint, rgb(m[n]))
    return g


def glass_grounds(mode, active):
    """Glass over the two worst backdrops, black and a white poster, at both ends of the sheen; and glass off. `active` adds the selected item, whose label always uses the full text colour."""
    out = {}
    for state in ("on", "off"):
        s = GLASS[mode][state]
        for n, b in (("black", (0, 0, 0)), ("white", (255, 255, 255))):
            for e in ("sheen_top", "sheen_bottom"):
                sheet = over(s[e], over(s["fill"], b))
                out[f"{state} over {n}, {e}"] = sheet
                if active: out[f"{state} over {n}, {e}, active"] = over(MODES[mode]["selected"], sheet)
    return out


def accent(aid, mode):
    label, dark, light, tdark, tlight, hover = ACCENTS[aid]
    far = "#ffffff" if mode == "dark" else "#000000"  # away from the ground
    fill = push(dark if mode == "dark" else light, far, lambda c: min(ratio(rgb(c), g) for g in accent_grounds(mode).values()) >= 3)
    on = "#ffffff" if ratio((255, 255, 255), rgb(fill)) >= 4.5 else "#0a0a0b"
    step = "#000000" if on == "#ffffff" else "#ffffff"  # away from the label
    tint = [fill, 0.12]
    gs = accent_grounds(mode, tint)
    return {
        "accent": fill, "hover": hover or mix(fill, step, 0.18), "pressed": mix(hover or mix(fill, step, 0.18), step, 0.18),
        "text": push(tdark if mode == "dark" else tlight, far, lambda c: min(ratio(rgb(c), g) for g in gs.values()) >= 4.5),
        "tint": tint, "glow": [fill, 0.35], "on": on,
        "ring": push(fill, far, lambda c: min(ratio(rgb(c), g) for g in gs.values()) >= 3),
    }


def audit(accents):
    rows = []
    def row(group, mode, name, fg, gs, need):
        rs = {n: ratio(rgb(fg) if isinstance(fg, str) else over(fg, g), g) for n, g in gs.items()}
        w = min(rs, key=rs.get)
        rows.append({"group": group, "mode": mode, "pair": name, "fg": fg, "min": round(rs[w], 2), "max": round(max(rs.values()), 2), "worst": w, "need": need})
    for mode, m in MODES.items():
        gs = grounds(mode, [accents[a][mode]["tint"] for a in accents][:1])
        for t in ("text", "text_secondary", "text_tertiary", "ok", "warn", "danger"): row("text", mode, t, m[t], gs, 4.5)
        row("text", mode, "on_primary", m["on_primary"], {k: rgb(m[k]) for k in ("primary", "primary_hover")}, 4.5)
        row("outline", mode, "edge", m["edge"], gs, 3)
        for t in ("text", "text_secondary"): row("glass", mode, t, GLASS[mode][t], glass_grounds(mode, t == "text"), 4.5)
        for aid in accents:
            a = accents[aid][mode]
            ags = accent_grounds(mode, a["tint"])
            row("accent", mode, f"{aid}: label on fill", a["on"], {k: rgb(a[k]) for k in ("accent", "hover", "pressed")}, 4.5)
            row("accent", mode, f"{aid}: accent as text", a["text"], ags, 4.5)
            row("accent", mode, f"{aid}: fill against surfaces", a["accent"], accent_grounds(mode), 3)
            row("accent", mode, f"{aid}: focus ring", a["ring"], ags, 3)
    return rows


# ---- writers ----
def css_c(c):
    if isinstance(c, str): return c
    r, g, b = rgb(c[0])
    return f"rgba({r}, {g}, {b}, {c[1]:g})"


def css(accents):
    kebab = lambda k: {"text_secondary": "text-2", "text_tertiary": "text-3"}.get(k, k.replace("_", "-"))
    ld = lambda l, d: css_c(d) if l == d else f"light-dark({css_c(l)}, {css_c(d)})"
    D, L = MODES["dark"], MODES["light"]
    o = ["/* Generated by brand/gen_tokens.py; edit the values there. Each colour is light-dark(LIGHT, DARK): the mode follows the system until <html data-theme=\"light|dark\"> fixes it. */",
         ":root {", "  color-scheme: light dark;"]
    o += [f"  --{kebab(k)}: {ld(L[k], D[k])};" for k in D]
    def acc(a):
        d, l = accents[a]["dark"], accents[a]["light"]
        n = {"accent": "accent", "hover": "accent-hover", "pressed": "accent-pressed", "text": "accent-text", "tint": "accent-tint", "glow": "glow", "on": "on-accent", "ring": "ring"}
        return [f"  --{n[k]}: {ld(l[k], d[k])};" for k in n]
    o += acc(DEFAULT_ACCENT)
    def glass(st):
        d, l, g = GLASS["dark"][st], GLASS["light"][st], GLASS_GEOMETRY[st]
        c = {k: ld(l[k], d[k]) for k in d}
        return [f"  --glass-fill: {c['fill']};",
                f"  --glass-sheen: linear-gradient(180deg, {c['sheen_top']} 0%, {c['sheen_bottom']} 100%);" if st == "on" else "  --glass-sheen: none;",
                f"  --glass-edge: {c['edge']};",
                (f"  --glass-shadow: inset 0 1px {c['highlight']}, " if st == "on" else "  --glass-shadow: ") + f"0 {g['shadow_y']}px {g['shadow_blur']}px {g['shadow_spread']}px {c['shadow']};",
                f"  --glass-blur: {g['blur']}px;"]
    o += glass("on")
    o += [f"  --glass-text: {ld(GLASS['light']['text'], GLASS['dark']['text'])};", f"  --glass-text-2: {ld(GLASS['light']['text_secondary'], GLASS['dark']['text_secondary'])};"]
    for n in ("raised", "overlay"):
        e = SCALE["elevation"][n]
        o.append(f"  --shadow-{n}: 0 {e['y']}px {e['blur']}px {ld(e['light'], e['dark'])};")
    o += [f"  --s{k}: {v}px;" for k, v in SCALE["space"].items()]
    o += [f"  --r-{k}: {v}px;" for k, v in SCALE["radius"].items()]
    o += [f"  --t-{k}: {v}ms;" for k, v in SCALE["motion_ms"].items()]
    o += [f"  --ease-glass: cubic-bezier({', '.join(f'{v:g}' for v in SCALE['easing']['glass'])});"]
    fam = lambda l: ", ".join(f'"{f}"' if " " in f or f == "Inter" else f for f in l)
    t = SCALE["type"]
    o += [f"  --display: {fam(t['family_display'])};", f"  --sans: {fam(t['family_ui'])};", f"  --mono: {fam(t['family_mono'])};", "}"]
    o += [':root[data-theme="light"] { color-scheme: light; }', ':root[data-theme="dark"] { color-scheme: dark; }']
    o += [f'[data-accent="{a}"] {{\n' + "\n".join(acc(a)) + "\n}" for a in accents]
    off = "\n".join(glass("off"))
    o.append(f'[data-glass="off"] {{\n{off}\n}}')
    o.append("/* Without a choice of its own the sheet turns solid for people who ask for less transparency or motion. */")
    o.append("@media (prefers-reduced-transparency: reduce), (prefers-reduced-motion: reduce) {\n  :root:not([data-glass=\"on\"]) {\n" + "\n".join("  " + x for x in off.splitlines()) + "\n  }\n}")
    return "\n".join(o) + "\n"


def rust(accents):
    def c(v):
        (r, g, b), a = split(v)
        return f"rgba(0x{r:02x}{g:02x}{b:02x}{round(a * 255):02x})"
    cap = lambda s: s[0].upper() + s[1:]
    base = list(MODES["dark"])
    acc = ["accent", "hover", "pressed", "text", "tint", "glow", "on", "ring"]
    gl = list(GLASS["dark"]["on"])
    o = ["//! Generated by `brand/gen_tokens.py` from the design tokens; edit the values there, not here.",
         "//! The two modes (`Palette::dark` / `Palette::light`), the eight accents and the glass flag. `theme::tests` compares every value with `brand/tokens.json`.",
         "use super::rgba;", "use iced::Color;", "",
         "/// The one colour a user picks. `as_str` is the name in `tokens.json` and in the settings file.",
         "#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]", "pub enum Accent {"]
    for a in accents:
        if a == DEFAULT_ACCENT: o.append("    #[default]")
        o.append(f"    {cap(a)},")
    o += ["}", "", "impl Accent {", f"    pub const ALL: [Accent; {len(accents)}] = [", *[f"        Accent::{cap(a)}," for a in accents], "    ];", "",
          "    pub const fn as_str(self) -> &'static str {", "        match self {", *[f'            Accent::{cap(a)} => "{a}",' for a in accents], "        }", "    }", "}", "",
          "/// Translucent sheets with a sheen, or the same boxes as plain solid surfaces. Never a layout difference.",
          "#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]", "pub enum Glass {", "    #[default]", "    On,", "    Off,", "}", "",
          "#[derive(Clone, Copy, Debug, PartialEq)]", "pub struct AccentSet {", *[f"    pub {k}: Color," for k in acc], "}", "",
          "#[derive(Clone, Copy, Debug, PartialEq)]", "pub struct GlassSet {", *[f"    pub {k}: Color," for k in gl],
          "    pub text: Color,", "    pub text_secondary: Color,", "    /// Backdrop blur radius and the drop shadow, px.", "    pub blur: f32,", "    pub shadow_y: f32,", "    pub shadow_blur: f32,", "}", "",
          "#[derive(Clone, Copy, Debug, PartialEq)]", "pub struct Palette {", *[f"    pub {k}: Color," for k in base], "    pub accent: AccentSet,", "    pub glass: GlassSet,", "}", "",
          "impl Palette {"]
    for mode, m in MODES.items():
        o += [f"    pub const fn {mode}(accent: Accent, glass: Glass) -> Palette {{", "        Palette {", *[f"            {k}: {c(m[k])}," for k in base], "            accent: match accent {"]
        for a in accents:
            o += [f"                Accent::{cap(a)} => AccentSet {{", *[f"                    {k}: {c(accents[a][mode][k])}," for k in acc], "                },"]
        o += ["            },", "            glass: match glass {"]
        for st in ("on", "off"):
            g = GLASS_GEOMETRY[st]
            o += [f"                Glass::{cap(st)} => GlassSet {{", *[f"                    {k}: {c(GLASS[mode][st][k])}," for k in gl],
                  *[f"                    {k}: {c(GLASS[mode][k])}," for k in ("text", "text_secondary")],
                  *[f"                    {k}: {g[k]:.1f}," for k in ("blur", "shadow_y", "shadow_blur")], "                },"]
        o += ["            },", "        }", "    }", ""]
    o[-1:] = ["}"]
    src = "\n".join(o) + "\n"
    return subprocess.run(["rustfmt", "--edition", "2024"], input=src, capture_output=True, text=True, check=True).stdout


def main():
    accents = {a: {m: accent(a, m) for m in MODES} for a in ACCENTS}
    rows = audit(accents)
    bad = [r for r in rows if r["min"] < r["need"]]
    for r in bad: print("below AA:", r)
    if bad: sys.exit(1)
    tokens = {"version": 1, "default": {"mode": "system", "accent": DEFAULT_ACCENT, "glass": True},
              "modes": MODES, "accents": {a: {"label": ACCENTS[a][0], **accents[a]} for a in accents},
              "glass": {**GLASS, "geometry": GLASS_GEOMETRY}, **SCALE}
    sheet = css(accents) + open(os.path.join(HERE, "components.css"), encoding="utf-8").read()
    look = open(os.path.join(HERE, "look.js"), encoding="utf-8").read()
    out = {"brand/tokens.json": json.dumps(tokens, indent=2) + "\n", "brand/contrast.json": json.dumps(rows, indent=1) + "\n", "brand/tokens.css": sheet, PALETTE_RS: rust(accents), **{p: sheet for p in CSS_COPIES}, **{p: look for p in JS_COPIES}}
    stale = []
    for p, text in out.items():
        path = os.path.join(ROOT, p)
        if (open(path, encoding="utf-8").read() if os.path.exists(path) else None) != text:
            stale.append(p)
            if "--check" not in sys.argv: open(path, "w", encoding="utf-8").write(text)
    if "--check" in sys.argv and stale: sys.exit("stale, run brand/gen_tokens.py: " + ", ".join(stale))
    print(f"{len(rows)} pairs meet AA; " + ("updated " + ", ".join(stale) if stale else "nothing to update"))


if __name__ == "__main__":
    main()
