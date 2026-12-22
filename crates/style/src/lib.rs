//! The renderer behind the element-tree screens: an element tree per screen, the cascade of the built-in stylesheet (`themes/default.css`, compiled into the app), Taffy layout, transitions, focus order and spatial navigation. It never reads a stylesheet from a file, a server or the user. UI-free like `nocturne-core`; the Iced widget that paints a [`Scene`] lives in the app crate (`widget/styled.rs`).
pub mod anim;
pub mod calc;
pub mod cascade;
pub mod doc;
pub mod engine;
pub mod fonts;
pub mod layout;
pub mod nav;
pub mod paint;
pub mod props;
mod reader;
pub mod select;
pub mod sheet;
pub mod text;
pub mod value;
pub mod virt;
pub mod warn;

pub use taffy;

pub use anim::Eff;
pub use cascade::{Budget, Failure, Interaction, flags};
pub use doc::{Doc, Gen, Id, ImageRef};
pub use engine::Engine;
pub use fonts::FontChoice;
pub use layout::{Scene, Update};
pub use nav::Dir;
pub use sheet::Sheet;
pub use text::{Block, MeasureCache, TextStyle, approx};
pub use value::Color;
pub use virt::{Builders, Grid, VirtBuilder};
pub use warn::{Kind, Report};

#[cfg(test)]
mod tests;
