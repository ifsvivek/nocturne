//! Design tokens: black base, hairline structure, one red accent, monochrome chrome (library art is the only rich colour). The colours come from `palette.rs`, which `brand/gen_tokens.py` generates with `brand/tokens.json`; other raw hex lives here and nowhere else.
use iced::Font;
use iced::font::{Family, Weight};
use iced::{Color, Shadow, Vector};
use std::sync::{OnceLock, RwLock};
use std::time::Duration;

#[path = "palette.rs"]
mod palette;
pub use palette::{Accent, Glass, Palette};

/// Faces embedded in the binary (loaded in `main`): the UI must not depend on what the OS has
/// installed. Without them Windows has neither family, and text falls back to mismatched glyphs.
pub const BUNDLED_FONTS: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/NotoSans-Regular.ttf"),
    include_bytes!("../assets/fonts/NotoSans-Medium.ttf"),
    include_bytes!("../assets/fonts/NotoSans-Bold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
];
pub const MONO: Font = Font::with_name("JetBrains Mono");
const FAMILY_BUNDLED: &str = "Noto Sans";
/// The brand's interface face (docs/BRAND.md): used when it is installed, never bundled.
const FAMILY_BRAND: &str = "Inter";
static FAMILY: OnceLock<&'static str> = OnceLock::new();

/// Choose Inter or the bundled Noto Sans, once, before the window opens (the system fonts are read here instead of a moment later).
pub fn pick_family() {
    let found = iced::advanced::graphics::text::font_system()
        .write()
        .is_ok_and(|mut fs| {
            let q = iced::advanced::graphics::text::cosmic_text::fontdb::Query {
                families: &[
                    iced::advanced::graphics::text::cosmic_text::fontdb::Family::Name(FAMILY_BRAND),
                ],
                ..Default::default()
            };
            fs.raw().db().query(&q).is_some()
        });
    if found {
        let _ = FAMILY.set(FAMILY_BRAND);
    }
}

fn family() -> &'static str {
    FAMILY.get().copied().unwrap_or(FAMILY_BUNDLED)
}

/// The body font at `weight` (Inter if installed, else Noto Sans).
pub fn font(weight: Weight) -> Font {
    Font {
        family: Family::Name(family()),
        weight,
        ..Font::DEFAULT
    }
}
pub fn base() -> Font {
    font(Weight::Normal)
}
pub fn medium() -> Font {
    font(Weight::Medium)
}
pub fn semibold() -> Font {
    font(Weight::Semibold)
}
pub fn bold() -> Font {
    font(Weight::Bold)
}

const fn rgba(hex: u32) -> Color {
    Color {
        r: ((hex >> 24) & 0xff) as f32 / 255.0,
        g: ((hex >> 16) & 0xff) as f32 / 255.0,
        b: ((hex >> 8) & 0xff) as f32 / 255.0,
        a: (hex & 0xff) as f32 / 255.0,
    }
}

/// Fully transparent (the GPUI `rgba(0)`).
pub const NONE: Color = Color::TRANSPARENT;
/// Over a poster that is not focused, and the index tag in its corner: pictures look the same in both modes.
pub const POSTER_DIM: Color = rgba(0x00000040);
pub const INDEX_TAG: Color = rgba(0xffffffb0);

// Type scale (px). Only mono micro-annotations may use MICRO; everything else >= 12.
pub const MICRO: f32 = 11.0;
pub const CAPTION: f32 = 12.0;
pub const BODY: f32 = 15.0;
pub const BODY_LG: f32 = 16.0;
pub const HEADING: f32 = 24.0;
/// Page and section titles (Settings sections, Requests, Calendar).
pub const TITLE: f32 = 28.0;
pub const DISPLAY: f32 = 56.0;

// Spacing (4px scale) and radii.
pub const S1: f32 = 4.0;
pub const S2: f32 = 8.0;
pub const S3: f32 = 12.0;
pub const S4: f32 = 16.0;
pub const S6: f32 = 24.0;
pub const S8: f32 = 32.0;
pub const R_XS: f32 = 4.0;
/// Controls (buttons, chips, inputs, sidebar items).
pub const R_CTL: f32 = 8.0;
/// Posters and stills.
pub const R_CARD: f32 = 10.0;
pub const R_PANEL: f32 = 12.0;
pub const PAGE_PAD: f32 = 48.0;
pub const HEADER_H: f32 = 56.0;

/// Couch mode grows the whole UI by this factor (a 10-foot layout from the same tokens).
pub const COUCH_SCALE: f32 = 1.35;

// Motion: short, ease-out, never gratuitous.
pub const HOVER: Duration = Duration::from_millis(140);
pub const BASE: Duration = Duration::from_millis(220);
pub const SLOW: Duration = Duration::from_millis(300);

/// Type size of control values (Settings chips) and the minimum control height.
pub const CONTROL_TEXT: f32 = 13.0;
pub const CONTROL_H: f32 = 32.0;

/// The look on screen: the user's mode, accent and glass (`settings.rs`), resolved to colours once per change, never while drawing.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Look {
    light: bool,
    colors: Palette,
    /// What sits on a picture or a video stays dark in both modes (docs/BRAND.md): the dark palette with the same accent and glass.
    pic: Palette,
}

impl Look {
    const fn new(light: bool, accent: Accent, glass: Glass) -> Self {
        let pic = Palette::dark(accent, glass);
        Self {
            light,
            colors: if light {
                Palette::light(accent, glass)
            } else {
                pic
            },
            pic,
        }
    }
}

static ACTIVE: RwLock<Look> = RwLock::new(Look::new(false, Accent::Red, Glass::On));

fn look() -> Look {
    *ACTIVE.read().unwrap_or_else(|e| e.into_inner())
}

/// Make these three choices the look of the whole app; `true` when that changed anything. An unknown accent name is the default one.
pub fn apply(light: bool, accent: &str, glass: bool) -> bool {
    let accent = Accent::ALL
        .into_iter()
        .find(|a| a.as_str() == accent)
        .unwrap_or_default();
    let new = Look::new(light, accent, if glass { Glass::On } else { Glass::Off });
    let mut now = ACTIVE.write().unwrap_or_else(|e| e.into_inner());
    let changed = *now != new;
    *now = new;
    changed
}

pub fn light() -> bool {
    look().light
}

/// Every colour of the current look.
pub fn colors() -> Palette {
    look().colors
}

/// The colours for what sits on a picture (a hero, a poster's badges): dark in both modes.
pub fn on_picture() -> Palette {
    look().pic
}

/// The fill colour of an accent in the current mode (the swatches of Settings > Appearance).
pub fn swatch(i: usize) -> Color {
    let l = look();
    let a = Accent::ALL[i % Accent::ALL.len()];
    if l.light {
        Palette::light(a, Glass::On).accent.accent
    } else {
        Palette::dark(a, Glass::On).accent.accent
    }
}

macro_rules! getters {
    ($($f:ident),* $(,)?) => {$(
        pub fn $f() -> Color {
            look().colors.$f
        }
    )*};
}
getters!(
    frame,
    surface,
    raised,
    text,
    text_secondary,
    text_tertiary,
    edge,
    hairline,
    hairline_strong,
    control,
    control_hover,
    danger,
    danger_tint,
    warn,
    ok,
    hover,
    track,
    scrim,
);

pub fn accent() -> Color {
    look().colors.accent.accent
}
pub fn accent_hover() -> Color {
    look().colors.accent.hover
}
/// The accent as text.
pub fn accent_text() -> Color {
    look().colors.accent.text
}
pub fn accent_tint() -> Color {
    look().colors.accent.tint
}
pub fn on_accent() -> Color {
    look().colors.accent.on
}
/// The focus ring: the accent, darkened where the fill alone would miss 3:1.
pub fn ring() -> Color {
    look().colors.accent.ring
}
pub fn glow() -> Color {
    look().colors.accent.glow
}

/// The first letter that stands in for missing art.
pub fn initial_tint() -> Color {
    Color { a: 0.18, ..text() }
}

/// Elevation, one light source straight above. Three levels: the page (`frame`, flat), a raised card (`surface` fill, `hairline` outline, the first shadow) and an overlay (dialogs, menus, popovers, toasts: the second). The ink is the mode's.
const fn elevation(light: bool) -> [Shadow; 2] {
    let (raised, overlay) = if light {
        (rgba(0x10111314), rgba(0x10111338))
    } else {
        (rgba(0x00000073), rgba(0x000000a6))
    };
    [
        Shadow {
            color: raised,
            offset: Vector::new(0.0, 4.0),
            blur_radius: 18.0,
        },
        Shadow {
            color: overlay,
            offset: Vector::new(0.0, 20.0),
            blur_radius: 56.0,
        },
    ]
}
pub fn shadow_raised() -> Shadow {
    elevation(light())[0]
}
pub fn shadow_overlay() -> Shadow {
    elevation(light())[1]
}

/// `fg` over `bg`, both possibly translucent.
fn over(fg: Color, bg: Color) -> Color {
    let a = fg.a + bg.a * (1.0 - fg.a);
    let c = |f: f32, b: f32| (f * fg.a + b * bg.a * (1.0 - fg.a)) / a.max(f32::EPSILON);
    Color {
        r: c(fg.r, bg.r),
        g: c(fg.g, bg.g),
        b: c(fg.b, bg.b),
        a,
    }
}

/// A glass sheet from top to bottom: the fill with its sheen. With glass off both ends are the solid fill. `base`: an opaque colour under the sheet, for menus and dialogs that carry text (`.glass-strong` of docs/BRAND.md); without one the sheet is translucent, for controls that float over a picture. With a base the sheen is a third as strong: at full strength it lifts the ground so far that secondary and accent text on a hovered or selected row miss 4.5:1.
pub fn glass_sheet(p: &Palette, base: Option<Color>) -> [Color; 2] {
    let fill = match base {
        // Glass off: the plain base.
        Some(b) if p.glass.fill.a >= 1.0 => b,
        Some(b) => over(p.glass.fill, b),
        None => p.glass.fill,
    };
    let sheen = |c: Color| c.scale_alpha(if base.is_some() { 1.0 / 3.0 } else { 1.0 });
    [
        over(sheen(p.glass.sheen_top), fill),
        over(sheen(p.glass.sheen_bottom), fill),
    ]
}

/// A colour as a CSS `rgba()` (for the element-tree sheets).
pub fn css_color(c: Color) -> String {
    let b = |v: f32| (v * 255.0).round() as u8;
    format!("rgba({}, {}, {}, {:.3})", b(c.r), b(c.g), b(c.b), c.a)
}

#[cfg(test)]
mod tests {
    //! WCAG 2.x contrast audit of what the app draws, in both modes, for every accent, with glass on and off: text >= 4.5:1 on every surface it can sit on, control edges and focus rings >= 3:1. Semi-transparent fills are composited over the real surfaces. `brand/gen_tokens.py` audits the token pairs; this covers the grounds of the app. Values only: the global look is never touched here (tests run in parallel).
    use super::*;

    fn lum(c: Color) -> f32 {
        let l = |v: f32| {
            if v <= 0.03928 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };
        0.2126 * l(c.r) + 0.7152 * l(c.g) + 0.0722 * l(c.b)
    }
    fn ratio(a: Color, b: Color) -> f32 {
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    /// Every look the three settings can make.
    fn looks() -> Vec<(String, Palette)> {
        let mut v = vec![];
        for a in Accent::ALL {
            for g in [Glass::On, Glass::Off] {
                v.push((format!("dark {} {g:?}", a.as_str()), Palette::dark(a, g)));
                v.push((format!("light {} {g:?}", a.as_str()), Palette::light(a, g)));
            }
        }
        v
    }

    /// Every surface a label can sit on: each base, bare, hovered, tinted (selected) and danger-tinted, the control fills, and both ends of a menu's or dialog's glass sheet.
    fn grounds(p: &Palette) -> Vec<(String, Color)> {
        let mut v = vec![];
        for (n, b) in [
            ("frame", p.frame),
            ("surface", p.surface),
            ("raised", p.raised),
        ] {
            v.push((n.to_string(), b));
            v.push((format!("{n}+hover"), over(p.hover, b)));
            v.push((format!("{n}+tint"), over(p.accent.tint, b)));
            v.push((format!("{n}+danger"), over(p.danger_tint, b)));
        }
        v.push(("control".into(), p.control));
        v.push(("control-hover".into(), p.control_hover));
        // Menus and dialogs, with their hovered and selected rows; toasts and banners are the raised sheet and have no rows.
        for (i, c) in glass_sheet(p, Some(p.surface)).into_iter().enumerate() {
            assert_eq!(c.a, 1.0, "a sheet with a base is opaque");
            v.push((format!("glass{i}"), c));
            v.push((format!("glass{i}+hover"), over(p.hover, c)));
            v.push((format!("glass{i}+tint"), over(p.accent.tint, c)));
        }
        for (i, c) in glass_sheet(p, Some(p.raised)).into_iter().enumerate() {
            v.push((format!("raised-glass{i}"), c));
        }
        v
    }

    /// The accent as text goes on every base, and on hovered or selected rows of the page and of cards; on a raised overlay, and on a hovered row of a menu or dialog, the label uses the text colour.
    fn accent_grounds(p: &Palette) -> Vec<(String, Color)> {
        grounds(p)
            .into_iter()
            .filter(|(n, _)| {
                !n.contains("control")
                    && !n.contains("danger")
                    && !n.starts_with("raised+")
                    && !(n.starts_with("glass") && n.ends_with("hover"))
            })
            .collect()
    }

    fn below(min: f32, look: &str, names: &[(&str, Color)], on: &[(String, Color)]) -> Vec<String> {
        let mut bad = vec![];
        for (tn, c) in names {
            for (gn, g) in on {
                let r = ratio(*c, *g);
                if r < min {
                    bad.push(format!("{look}: {tn} on {gn}: {r:.2}"));
                }
            }
        }
        bad
    }

    #[test]
    fn text_reaches_4_5_on_every_surface_in_every_look() {
        let mut bad = vec![];
        for (n, p) in looks() {
            let text = [
                ("text", p.text),
                ("secondary", p.text_secondary),
                ("tertiary", p.text_tertiary),
                ("danger", p.danger),
                ("warn", p.warn),
                ("ok", p.ok),
            ];
            bad.extend(below(4.5, &n, &text, &grounds(&p)));
            bad.extend(below(
                4.5,
                &n,
                &[("accent text", p.accent.text)],
                &accent_grounds(&p),
            ));
            for fill in [p.accent.accent, p.accent.hover] {
                bad.extend(below(
                    4.5,
                    &n,
                    &[("on accent", p.accent.on)],
                    &[("accent fill".into(), fill)],
                ));
            }
        }
        assert_eq!(bad, Vec::<String>::new());
    }

    #[test]
    fn control_edges_and_focus_rings_reach_3_in_every_look() {
        let mut bad = vec![];
        for (n, p) in looks() {
            bad.extend(below(3.0, &n, &[("edge", p.edge)], &grounds(&p)));
            bad.extend(below(
                3.0,
                &n,
                &[("ring", p.accent.ring)],
                &accent_grounds(&p),
            ));
        }
        assert_eq!(bad, Vec::<String>::new());
    }

    /// Text of a control that floats over a picture reads on its translucent sheet whatever the picture is.
    #[test]
    fn glass_over_a_black_or_white_picture_stays_readable() {
        for (n, p) in looks() {
            // Pictures always carry the dark palette.
            if n.starts_with("light") {
                continue;
            }
            for picture in [Color::BLACK, Color::WHITE] {
                for c in glass_sheet(&p, None) {
                    let r = ratio(p.glass.text, over(c, picture));
                    assert!(r >= 4.5, "{n} on {picture:?}: {r:.2}");
                }
            }
        }
    }

    #[test]
    fn glass_off_is_the_plain_solid_fill() {
        for p in [
            Palette::dark(Accent::Red, Glass::Off),
            Palette::light(Accent::Red, Glass::Off),
        ] {
            assert_eq!(glass_sheet(&p, None), [p.glass.fill; 2]);
            assert_eq!(p.glass.fill.a, 1.0);
        }
    }

    /// The settings file, the Settings rows and the palettes agree on the accents, and the pictures stay dark in light mode.
    #[test]
    fn the_accents_are_the_settings_ones() {
        let names: Vec<&str> = Accent::ALL.iter().map(|a| a.as_str()).collect();
        let settings: Vec<&str> = nocturne_core::settings::ACCENTS
            .iter()
            .map(|(n, _)| *n)
            .collect();
        assert_eq!(names, settings);
        let l = Look::new(true, Accent::Blue, Glass::On);
        assert_eq!(l.colors, Palette::light(Accent::Blue, Glass::On));
        assert_eq!(l.pic, Palette::dark(Accent::Blue, Glass::On));
    }

    /// The generated palettes hold exactly what `brand/tokens.json` says, in both modes, for every accent, with glass on and off.
    #[test]
    fn palettes_equal_the_design_tokens() {
        let j: serde_json::Value =
            serde_json::from_str(include_str!("../../../brand/tokens.json")).unwrap();
        let color = |v: &serde_json::Value| -> Color {
            let (hex, a) = match v {
                serde_json::Value::Array(p) => (p[0].as_str().unwrap(), p[1].as_f64().unwrap()),
                v => (v.as_str().unwrap(), 1.0),
            };
            let n = u32::from_str_radix(&hex[1..], 16).unwrap();
            rgba((n << 8) | (a * 255.0).round() as u32)
        };
        let accents: Vec<&str> = Accent::ALL.iter().map(|a| a.as_str()).collect();
        assert_eq!(accents.len(), j["accents"].as_object().unwrap().len());
        assert_eq!(j["default"]["accent"], Accent::default().as_str());
        for (mode, make) in [
            ("dark", Palette::dark as fn(Accent, Glass) -> Palette),
            ("light", Palette::light),
        ] {
            for accent in Accent::ALL {
                for (state, glass) in [("on", Glass::On), ("off", Glass::Off)] {
                    let p = make(accent, glass);
                    macro_rules! same {
                        ($from:expr, $have:expr, $($f:ident),*) => {$(
                            assert_eq!(color(&$from[stringify!($f)]), $have.$f, "{mode} {} {state} {}", accent.as_str(), stringify!($f));
                        )*};
                    }
                    let m = &j["modes"][mode];
                    same!(
                        m,
                        p,
                        frame,
                        surface,
                        raised,
                        control,
                        control_hover,
                        hairline,
                        hairline_strong,
                        edge,
                        text,
                        text_secondary,
                        text_tertiary,
                        primary,
                        primary_hover,
                        on_primary,
                        ok,
                        warn,
                        danger,
                        danger_tint,
                        hover,
                        selected,
                        track,
                        scrim
                    );
                    let a = &j["accents"][accent.as_str()][mode];
                    same!(
                        a, p.accent, accent, hover, pressed, text, tint, glow, on, ring
                    );
                    let g = &j["glass"][mode];
                    same!(
                        g[state],
                        p.glass,
                        fill,
                        sheen_top,
                        sheen_bottom,
                        edge,
                        highlight,
                        shadow
                    );
                    same!(g, p.glass, text, text_secondary);
                    assert_eq!(j["glass"]["geometry"][state]["blur"], p.glass.blur as f64);
                }
            }
        }
        for (mode, light) in [("dark", false), ("light", true)] {
            for (name, s) in ["raised", "overlay"].iter().zip(elevation(light)) {
                let e = &j["elevation"][name];
                assert_eq!(color(&e[mode]), s.color, "{mode} {name}");
                assert_eq!(e["y"], s.offset.y as f64);
                assert_eq!(e["blur"], s.blur_radius as f64);
            }
        }
        for (name, v) in [
            ("xs", R_XS),
            ("control", R_CTL),
            ("card", R_CARD),
            ("panel", R_PANEL),
        ] {
            assert_eq!(j["radius"][name], v as f64, "radius {name}");
        }
        for (name, v) in [
            ("micro", MICRO),
            ("caption", CAPTION),
            ("control", CONTROL_TEXT),
            ("body", BODY),
            ("body_lg", BODY_LG),
            ("heading", HEADING),
            ("title", TITLE),
            ("display", DISPLAY),
        ] {
            assert_eq!(j["type"]["size"][name], v as f64, "type {name}");
        }
        for (name, v) in [("hover", HOVER), ("base", BASE), ("slow", SLOW)] {
            assert_eq!(j["motion_ms"][name], v.as_millis() as u64, "motion {name}");
        }
    }

    /// No raw colour outside `theme.rs` / `palette.rs` (docs/DESIGN.md): a hex literal or `Color::from_rgb*` elsewhere would ignore the mode.
    #[test]
    fn no_raw_colours_outside_the_theme() {
        fn walk(dir: &std::path::Path, hits: &mut Vec<String>) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let p = e.path();
                if p.is_dir() {
                    walk(&p, hits);
                    continue;
                }
                let name = p.file_name().unwrap().to_string_lossy().to_string();
                if !name.ends_with(".rs")
                    || ["theme.rs", "palette.rs", "snap.rs"].contains(&name.as_str())
                {
                    continue;
                }
                let src = std::fs::read_to_string(&p).unwrap();
                for (i, l) in src.lines().enumerate() {
                    let hex = l.contains("Color")
                        && l.match_indices("0x").any(|(at, _)| {
                            let n = l[at + 2..]
                                .chars()
                                .take_while(char::is_ascii_hexdigit)
                                .count();
                            n == 6 || n == 8
                        });
                    if hex || l.contains("Color::from_rgb") {
                        hits.push(format!("{}:{}", p.display(), i + 1));
                    }
                }
            }
        }
        let mut hits = vec![];
        walk(
            &std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut hits,
        );
        assert!(hits.is_empty(), "raw colours: {hits:?}");
    }
}
