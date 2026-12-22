//! `font-family` resolution: the built-in stylesheet only names generic families, which map to the app's own faces.

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum FontChoice {
    /// The app's own interface font.
    #[default]
    Default,
    Monospace,
}

/// The face a CSS `font-family` list asks for.
pub fn resolve(list: &[String]) -> FontChoice {
    if list
        .iter()
        .any(|f| f.trim().eq_ignore_ascii_case("monospace"))
    {
        FontChoice::Monospace
    } else {
        FontChoice::Default
    }
}
