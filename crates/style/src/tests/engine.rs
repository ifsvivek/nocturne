use super::*;

fn doc() -> Doc {
    let mut d = Doc::new("page");
    d.add(0, "div.x");
    d
}

fn build(e: &Engine, d: &Doc) -> Scene {
    e.build(
        d,
        (800.0, 600.0),
        Interaction::default(),
        &Builders::new(),
        &mut approx,
    )
}

#[test]
fn the_sheet_styles_the_scene() {
    let e = Engine::new(".x { width: 40px; height: 10px }");
    assert_eq!(build(&e, &doc()).rects[1][2], 40.0);
}

#[test]
fn fonts_are_the_apps_own_faces() {
    let e = Engine::new(".x { font-family: monospace }");
    let mut d = doc();
    d.text(1, "x");
    let s = build(&e, &d);
    assert_eq!(s.text_style(1).font, FontChoice::Monospace);
    assert_eq!(s.text_style(0).font, FontChoice::Default);
}
