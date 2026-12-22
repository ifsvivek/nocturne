//! CSS value forms the element-tree renderer understands: colours and numbers. Every function returns `Err(message)` for anything else; the caller turns that into
//! a warning. Pure string work, never panics.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
    /// Channels as 0..=1 floats, the shape Iced's `Color` wants.
    pub fn to_f32(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a].map(|c| c as f32 / 255.0)
    }
}

/// Split at `sep` (or at whitespace when `None`) outside parentheses and quotes.
pub fn split_top(s: &str, sep: Option<char>) -> Vec<&str> {
    let (mut out, mut depth, mut quote, mut start) = (vec![], 0i32, None::<char>, 0);
    for (i, ch) in s.char_indices() {
        match (quote, ch) {
            (Some(q), c) if c == q => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(ch),
            (None, '(' | '[') => depth += 1,
            (None, ')' | ']') => depth = (depth - 1).max(0),
            (None, c) if depth == 0 && sep.map_or(c.is_whitespace(), |s| s == c) => {
                out.push(&s[start..i]);
                start = i + c.len_utf8();
            }
            _ => {}
        }
    }
    out.push(&s[start..]);
    out.into_iter()
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .collect()
}

fn num(s: &str) -> Option<f32> {
    let s = s.trim();
    let ok = s.starts_with(|c: char| c.is_ascii_digit() || matches!(c, '.' | '+' | '-'));
    s.parse::<f32>().ok().filter(|v| ok && v.is_finite())
}

fn hex(h: &str) -> Option<Color> {
    if !h.is_ascii() {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    let nib = |i: usize| {
        u8::from_str_radix(h.get(i..i + 1)?, 16)
            .ok()
            .map(|n| n * 17)
    };
    Some(match h.len() {
        3 => Color::rgba(nib(0)?, nib(1)?, nib(2)?, 255),
        4 => Color::rgba(nib(0)?, nib(1)?, nib(2)?, nib(3)?),
        6 => Color::rgba(byte(0)?, byte(2)?, byte(4)?, 255),
        8 => Color::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?),
        _ => return None,
    })
}

const NAMED: &[(&str, [u8; 3])] = &[
    ("black", [0, 0, 0]),
    ("white", [255, 255, 255]),
    ("red", [255, 0, 0]),
    ("green", [0, 128, 0]),
    ("blue", [0, 0, 255]),
    ("yellow", [255, 255, 0]),
    ("orange", [255, 165, 0]),
    ("purple", [128, 0, 128]),
    ("pink", [255, 192, 203]),
    ("gray", [128, 128, 128]),
    ("grey", [128, 128, 128]),
    ("silver", [192, 192, 192]),
    ("lightgray", [211, 211, 211]),
    ("lightgrey", [211, 211, 211]),
    ("darkgray", [169, 169, 169]),
    ("darkgrey", [169, 169, 169]),
    ("dimgray", [105, 105, 105]),
    ("dimgrey", [105, 105, 105]),
    ("whitesmoke", [245, 245, 245]),
    ("cyan", [0, 255, 255]),
    ("aqua", [0, 255, 255]),
    ("magenta", [255, 0, 255]),
    ("fuchsia", [255, 0, 255]),
    ("lime", [0, 255, 0]),
    ("navy", [0, 0, 128]),
    ("teal", [0, 128, 128]),
    ("maroon", [128, 0, 0]),
    ("olive", [128, 128, 0]),
    ("crimson", [220, 20, 60]),
    ("gold", [255, 215, 0]),
    ("indigo", [75, 0, 130]),
    ("violet", [238, 130, 238]),
    ("brown", [165, 42, 42]),
    ("coral", [255, 127, 80]),
    ("tomato", [255, 99, 71]),
];

fn hsl_to_rgb(h: f32, s: f32, l: f32) -> [f32; 3] {
    let k = |n: f32| (n + h / 30.0).rem_euclid(12.0);
    let a = s * l.min(1.0 - l);
    let f = |n: f32| l - a * (k(n) - 3.0).min(9.0 - k(n)).clamp(-1.0, 1.0);
    [f(0.0), f(8.0), f(4.0)]
}

pub fn color(s: &str) -> Result<Color, String> {
    let bad = || format!("`{}` is not a supported colour", s.trim());
    let s = s.trim().to_ascii_lowercase();
    if let Some(h) = s.strip_prefix('#') {
        return hex(h).ok_or_else(bad);
    }
    if s == "transparent" {
        return Ok(Color::rgba(0, 0, 0, 0));
    }
    if let Some((_, rgb)) = NAMED.iter().find(|(n, _)| *n == s) {
        return Ok(Color::rgba(rgb[0], rgb[1], rgb[2], 255));
    }
    let Some((name, args)) = s.strip_suffix(')').and_then(|x| x.split_once('(')) else {
        return Err(bad());
    };
    // NOCTURNE extensions so a sheet can derive colours from its tokens: `alpha(<colour>, <alpha>)` sets the alpha (`alpha(var(--nocturne-frame), 0.8)`), `mix(<colour>, <colour>, <0..1>)` blends towards the second.
    if name == "alpha" || name == "mix" {
        let p = split_top(args, Some(','));
        let frac = |v: &str| match v.trim().strip_suffix('%') {
            Some(x) => num(x).map(|v| v / 100.0),
            None => num(v),
        };
        return match (name, p.as_slice()) {
            ("alpha", [c, a]) => {
                let c = color(c)?;
                let a = frac(a).ok_or_else(bad)?.clamp(0.0, 1.0);
                Ok(Color::rgba(c.r, c.g, c.b, (a * 255.0).round() as u8))
            }
            ("mix", [a, b, t]) => {
                let (a, b) = (color(a)?, color(b)?);
                let t = frac(t).ok_or_else(bad)?.clamp(0.0, 1.0);
                let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
                Ok(Color::rgba(m(a.r, b.r), m(a.g, b.g), m(a.b, b.b), a.a))
            }
            _ => Err(bad()),
        };
    }
    let parts: Vec<&str> = if args.contains(',') {
        args.split(',').map(str::trim).collect()
    } else {
        args.split(|c: char| c.is_whitespace() || c == '/')
            .filter(|p| !p.is_empty())
            .collect()
    };
    if !(3..=4).contains(&parts.len()) {
        return Err(bad());
    }
    let alpha = match parts.get(3) {
        None => 255,
        Some(p) => {
            let a = match p.strip_suffix('%') {
                Some(x) => num(x).map(|v| v / 100.0),
                None => num(p),
            };
            (a.ok_or_else(bad)?.clamp(0.0, 1.0) * 255.0).round() as u8
        }
    };
    let pct = |p: &str| -> Option<f32> { num(p.strip_suffix('%')?) };
    match name {
        "rgb" | "rgba" => {
            let chan = |p: &str| -> Option<u8> {
                let v = match pct(p) {
                    Some(v) => v * 2.55,
                    None => num(p)?,
                };
                Some(v.clamp(0.0, 255.0).round() as u8)
            };
            Ok(Color::rgba(
                chan(parts[0]).ok_or_else(bad)?,
                chan(parts[1]).ok_or_else(bad)?,
                chan(parts[2]).ok_or_else(bad)?,
                alpha,
            ))
        }
        "hsl" | "hsla" => {
            let h = match (parts[0].strip_suffix("deg"), parts[0].strip_suffix("turn")) {
                (Some(d), _) => num(d),
                (_, Some(t)) => num(t).map(|t| t * 360.0),
                _ => num(parts[0]),
            };
            let (h, sat, lig) = (
                h.ok_or_else(bad)?,
                pct(parts[1]).ok_or_else(bad)? / 100.0,
                pct(parts[2]).ok_or_else(bad)? / 100.0,
            );
            let [r, g, b] = hsl_to_rgb(h, sat.clamp(0.0, 1.0), lig.clamp(0.0, 1.0))
                .map(|c| (c * 255.0).round() as u8);
            Ok(Color::rgba(r, g, b, alpha))
        }
        _ => Err(bad()),
    }
}

/// A plain number or a percentage as a fraction (`50%` is 0.5).
pub fn number(s: &str) -> Result<f32, String> {
    let t = s.trim();
    match t.strip_suffix('%') {
        Some(p) => num(p).map(|v| v / 100.0),
        None => num(t),
    }
    .ok_or_else(|| format!("`{t}` is not a number"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_colour_functions() {
        assert_eq!(
            color("alpha(#ff0000, 0.5)"),
            Ok(Color::rgba(255, 0, 0, 128))
        );
        assert_eq!(
            color("alpha(rgb(1, 2, 3), 50%)"),
            Ok(Color::rgba(1, 2, 3, 128))
        );
        assert_eq!(
            color("mix(#000, rgb(100, 200, 50), 0.5)"),
            Ok(Color::rgba(50, 100, 25, 255))
        );
        assert!(color("alpha(#fff)").is_err() && color("mix(#fff, #000)").is_err());
    }

    #[test]
    fn hex_forms() {
        assert_eq!(color("#fff"), Ok(Color::rgba(255, 255, 255, 255)));
        assert_eq!(color("#1234"), Ok(Color::rgba(17, 34, 51, 68)));
        assert_eq!(color("#5d55e7"), Ok(Color::rgba(0x5d, 0x55, 0xe7, 255)));
        assert_eq!(color("#5D55E780"), Ok(Color::rgba(0x5d, 0x55, 0xe7, 0x80)));
        assert!(color("#12345").is_err() && color("#ggg").is_err() && color("#é12").is_err());
    }

    #[test]
    fn functional_forms() {
        assert_eq!(color("rgb(1, 2, 3)"), Ok(Color::rgba(1, 2, 3, 255)));
        assert_eq!(
            color("rgba(17,24,39,.85)"),
            Ok(Color::rgba(17, 24, 39, 217))
        );
        assert_eq!(color("rgb(1 2 3 / 50%)"), Ok(Color::rgba(1, 2, 3, 128)));
        assert_eq!(
            color("rgb(8.627% 2.353% 18.431%)"),
            Ok(Color::rgba(22, 6, 47, 255))
        );
        assert_eq!(
            color("hsla(0,0%,100%,.2)"),
            Ok(Color::rgba(255, 255, 255, 51))
        );
        assert_eq!(
            color("hsl(120deg 100% 25%)"),
            Ok(Color::rgba(0, 128, 0, 255))
        );
        assert_eq!(
            color("hsl(0.5turn, 100%, 50%)"),
            Ok(Color::rgba(0, 255, 255, 255))
        );
        assert_eq!(color("Transparent"), Ok(Color::rgba(0, 0, 0, 0)));
        assert_eq!(color("WHITE"), Ok(Color::rgba(255, 255, 255, 255)));
        assert!(color("rgb(1,2)").is_err());
        assert!(color("currentcolor").is_err());
        assert!(color("lab(1 2 3)").is_err());
    }

    #[test]
    fn numbers() {
        assert_eq!(number("0.5"), Ok(0.5));
        assert_eq!(number("25%"), Ok(0.25));
        assert!(number("nan").is_err());
        assert!(number("inf").is_err());
        assert!(number("abc").is_err());
    }

    #[test]
    fn splitting_respects_parens_and_quotes() {
        assert_eq!(
            split_top("a, rgb(1,2,3), 'x,y'", Some(',')),
            ["a", "rgb(1,2,3)", "'x,y'"]
        );
        assert_eq!(
            split_top("1px  rgb(1 2 3) x", None),
            ["1px", "rgb(1 2 3)", "x"]
        );
    }
}
