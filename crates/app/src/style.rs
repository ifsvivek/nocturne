//! Style functions for containers, scrollables, text inputs, svgs and tooltips. Only theme tokens
//! go in; no colour literals here.
use crate::theme as t;
use iced::widget::{container, scrollable, svg, text_input};
use iced::{Background, Border, Color, Shadow, Vector};

pub fn border(color: Color, width: f32, radius: f32) -> Border {
    Border {
        color,
        width,
        radius: radius.into(),
    }
}

/// Soft focus glow; the GPUI app replaced the token's alpha with `a`.
pub fn glow_shadow(a: f32) -> Shadow {
    Shadow {
        color: Color { a, ..t::glow() },
        offset: Vector::ZERO,
        blur_radius: 24.0,
    }
}

/// Flat fill.
pub fn fill(c: Color) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| container::Style {
        background: Some(Background::Color(c)),
        ..Default::default()
    }
}

/// The window background.
pub fn page(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(t::frame().into()),
        ..Default::default()
    }
}

/// The background of a glass sheet (`theme::glass_sheet`): the sheen runs from top to bottom.
pub fn sheet([top, bottom]: [Color; 2]) -> Background {
    if top == bottom {
        top.into()
    } else {
        gradient(180.0, &[(0.0, top), (1.0, bottom)])
    }
}

/// A small control or label that floats over a picture (docs/BRAND.md, `.glass`): dark in both modes, translucent with glass on, solid with it off.
pub fn on_picture(radius: f32) -> impl Fn(&iced::Theme) -> container::Style {
    move |_| {
        let p = t::on_picture();
        container::Style {
            background: Some(sheet(t::glass_sheet(&p, None))),
            text_color: Some(p.glass.text),
            border: border(p.glass.edge, 1.0, radius),
            ..Default::default()
        }
    }
}

/// Menus, dialogs and toasts: a glass sheet over an opaque base, so text on it always reads; plain solid with glass off.
fn overlay(base: Color) -> container::Style {
    let p = t::colors();
    container::Style {
        background: Some(sheet(t::glass_sheet(&p, Some(base)))),
        text_color: Some(p.text),
        border: border(t::hairline_strong(), 1.0, t::R_PANEL),
        shadow: t::shadow_overlay(),
        ..Default::default()
    }
}

/// Overlay level: a panel with the strong hairline and the deep shadow (dialogs, menus, account panel).
pub fn panel(_: &iced::Theme) -> container::Style {
    overlay(t::surface())
}

/// Raised level: a card that groups content on the page (Settings groups, Gateway status).
pub fn card(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(t::surface().into()),
        border: border(t::hairline(), 1.0, t::R_PANEL),
        shadow: t::shadow_raised(),
        ..Default::default()
    }
}

/// Overlay level on the raised colour: toasts, the offline banner.
pub fn raised_card(_: &iced::Theme) -> container::Style {
    overlay(t::raised())
}

pub fn scrim(theme: &iced::Theme) -> container::Style {
    fill(t::scrim())(theme)
}

/// Tooltip bubble for icon-only buttons.
pub fn tip(_: &iced::Theme) -> container::Style {
    container::Style {
        background: Some(t::raised().into()),
        border: border(t::hairline_strong(), 1.0, t::R_XS),
        text_color: Some(t::text()),
        shadow: t::shadow_raised(),
        ..Default::default()
    }
}

/// One hairline rule (1 px).
pub fn rule(theme: &iced::Theme) -> container::Style {
    fill(t::hairline())(theme)
}

/// Tint an icon.
pub fn icon(color: Color) -> impl Fn(&iced::Theme, svg::Status) -> svg::Style {
    move |_, _| svg::Style { color: Some(color) }
}

/// Thin, quiet scrollbar: transparent rail, edge-coloured thumb.
pub fn scroll(_: &iced::Theme, status: scrollable::Status) -> scrollable::Style {
    let hot = matches!(
        status,
        scrollable::Status::Hovered { .. } | scrollable::Status::Dragged { .. }
    );
    let rail = scrollable::Rail {
        background: None,
        border: Border::default(),
        scroller: scrollable::Scroller {
            background: Background::Color(if hot { t::edge() } else { t::hairline_strong() }),
            border: border(t::NONE, 0.0, 3.0),
        },
    };
    scrollable::Style {
        container: container::Style::default(),
        vertical_rail: rail,
        horizontal_rail: rail,
        gap: None,
        auto_scroll: scrollable::AutoScroll {
            background: t::raised().into(),
            border: border(t::hairline_strong(), 1.0, 12.0),
            shadow: Shadow::default(),
            icon: t::text(),
        },
    }
}

/// Hairline-outlined input, accent ring while focused (used from step 4b on).
pub fn input(_: &iced::Theme, status: text_input::Status) -> text_input::Style {
    let ring = match status {
        text_input::Status::Focused { .. } => t::ring(),
        text_input::Status::Hovered => t::text_secondary(),
        _ => t::edge(),
    };
    text_input::Style {
        background: Background::Color(t::NONE),
        border: border(ring, 1.0, t::R_CTL),
        icon: t::text_secondary(),
        placeholder: t::text_tertiary(),
        value: t::text(),
        selection: t::accent_tint(),
    }
}

/// Linear gradient fill; `deg` as in CSS (90 = left to right, 180 = top to bottom).
pub fn gradient(deg: f32, stops: &[(f32, Color)]) -> Background {
    let mut g = iced::gradient::Linear::new(iced::Radians(deg.to_radians()));
    for (at, c) in stops {
        g = g.add_stop(*at, *c);
    }
    Background::Gradient(iced::Gradient::Linear(g))
}

/// Like [`scroll`], but the thumb only shows while the pointer is over the strip (poster rows).
pub fn scroll_quiet(theme: &iced::Theme, status: scrollable::Status) -> scrollable::Style {
    let mut s = scroll(theme, status);
    if matches!(status, scrollable::Status::Active { .. }) {
        s.horizontal_rail.scroller.background = Background::Color(t::NONE);
        s.vertical_rail.scroller.background = Background::Color(t::NONE);
    }
    s
}
