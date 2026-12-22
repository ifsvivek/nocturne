//! Text helpers: tracked caps labels, wordmark, mono annotations.
use crate::theme as t;
use iced::widget::{Text, row, text, text::Shaping};
use iced::{Alignment, Element};

/// No letter-spacing in the text engine, so tracked caps are faked with hair spaces. Those glyphs
/// are missing from some faces (JetBrains Mono): every text that shows `tracked` output must use
/// `Shaping::Advanced` so the engine falls back to a face that has them (else: tofu boxes).
pub fn tracked(s: &str) -> String {
    let mut out = String::new();
    for (i, c) in s.to_uppercase().chars().enumerate() {
        if c == ' ' {
            out.push('\u{2003}'); // em space: visible word gap between tracked letters
            continue;
        }
        if i > 0 && !out.ends_with('\u{2003}') {
            out.push('\u{200A}');
            out.push('\u{200A}');
        }
        out.push(c);
    }
    out
}

/// Tracked uppercase label (tagline, eyebrows).
pub fn label<'a>(s: &str) -> Text<'a> {
    text(tracked(s))
        .shaping(Shaping::Advanced)
        .size(t::CAPTION)
        .font(t::medium())
        .color(t::text_tertiary())
}

/// The mark: the disc in the text colour, the beam in the accent (`brand/gen_marks.py` draws both on one 64 field).
pub fn mark<'a, M: 'a>(size: f32) -> Element<'a, M> {
    iced::widget::stack![
        super::icon("mark_disc", size, t::text()),
        super::icon("mark_beam", size, t::accent()),
    ]
    .into()
}

/// Mark and name side by side, `size` being the type size of the name (proportions of the horizontal lockup, docs/BRAND.md).
pub fn wordmark<'a, M: 'a>(size: f32) -> Element<'a, M> {
    row![
        mark((size * 1.46).round()),
        text("NOCTURNE").size(size).font(t::bold()).color(t::text()),
    ]
    .spacing(size * 0.22)
    .align_y(Alignment::Center)
    .into()
}

/// Tiny monospace annotation (the only text allowed below 12 px).
pub fn mono<'a>(s: impl iced::widget::text::IntoFragment<'a>) -> Text<'a> {
    text(s)
        .shaping(Shaping::Advanced)
        .font(t::MONO)
        .size(t::MICRO)
        .color(t::text_tertiary())
}

pub fn initial(title: &str) -> String {
    title
        .chars()
        .find(|c| c.is_alphanumeric())
        .map(|c| c.to_uppercase().to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracking_uppercases_and_spaces() {
        assert_eq!(tracked("ab"), "A\u{200A}\u{200A}B");
        assert_eq!(tracked("a b"), "A\u{2003}B");
    }

    #[test]
    fn initial_skips_punctuation() {
        assert_eq!(initial("  \"the end"), "T");
        assert_eq!(initial("..."), "");
    }
}
