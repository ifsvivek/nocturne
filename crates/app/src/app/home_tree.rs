//! Home as an element tree for the element-tree renderer (`nocturne-style`). The builders emit classes (`.hero`, `.hero-title`, `.row`, `.row-title`, `.row-arrows`, `.card`, `.card-image`, `.card-title`, `.card-meta`, `.card-badge`, `.card-progress`, `.button`, scopes `.page-home` and `.section-resume`, `.section-next-up`, `.section-latest`) with data attributes (`data-kind`, `data-watched`, `data-source`). The geometry of each strip (the same numbers the hand-written Home uses) becomes inline styles; the built-in sheet (`crates/style/themes/default.css`) draws everything else from the `--nocturne-*` tokens.
use super::cells::{badge, mark_for};
use super::header_tree::{Tree, dims, px};
use super::home::{BAND_PAD, Geo, HRow, Home, SECTION_H, hero_h};
use super::message::{At, CellAct, Message};
use super::{App, Load};
use crate::theme as t;
use crate::widget::cell::{CAPTION_H, META_H, PAD, Pic, TITLE_H, cell_h};
use crate::widget::text::tracked;
use nocturne_core::expand;
use nocturne_core::region::{self, Region};
use nocturne_core::source::{Art, Kind, Media};
use nocturne_style::{Doc, Id};

pub(super) fn kind_attr(k: Kind) -> &'static str {
    match k {
        Kind::Movie => "movie",
        Kind::Series => "series",
        Kind::Season => "season",
        Kind::Episode => "episode",
        Kind::Photo => "photo",
        Kind::Book => "book",
        Kind::Folder => "folder",
        Kind::Person => "person",
        _ => "other",
    }
}

/// `data-shape` of a card from the art box: what Jellyfin calls portrait, backdrop and square cards.
fn shape_name((w, h): (f32, f32)) -> &'static str {
    if (w - h).abs() <= 0.1 * w.max(h) {
        "square"
    } else if h > w {
        "portrait"
    } else {
        "backdrop"
    }
}

fn section_class(k: HRow) -> &'static str {
    match k {
        HRow::Resume => "section-resume",
        HRow::NextUp => "section-next-up",
        HRow::Coming => "section-coming.section-next-up",
        HRow::Tiles => "section-tiles",
        _ => "section-latest",
    }
}

/// The stand-in fill of art a title does not have: a dark gradient tinted by a hue from its name.
fn tint_fill(title: &str) -> String {
    let hue = nocturne_core::source::title_hue(title) as f32;
    let rgb = |l: f32| {
        // HSL to RGB at saturation 0.45.
        let (s, h) = (0.45_f32, hue / 60.0);
        let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
        let x = c * (1.0 - (h % 2.0 - 1.0).abs());
        let (r, g, b) = match h as u32 {
            0 => (c, x, 0.0),
            1 => (x, c, 0.0),
            2 => (0.0, c, x),
            3 => (0.0, x, c),
            4 => (x, 0.0, c),
            _ => (c, 0.0, x),
        };
        let m = l - c / 2.0;
        t::css_color(iced::Color {
            r: r + m,
            g: g + m,
            b: b + m,
            a: 1.0,
        })
    };
    format!("linear-gradient(162deg, {}, {})", rgb(0.3), rgb(0.1))
}

impl App {
    /// The whole Home page (hero, strips, notes) and, when `with_header`, the header as one tree. `None` when Home shows its failure panel.
    pub(super) fn home_tree(&self, with_header: bool) -> Option<Tree> {
        let p = self.stack.last()?;
        if matches!(p.libs, Load::Failed) {
            return None;
        }
        let h = p.home.as_deref()?;
        let mut tree = Tree::new();
        if with_header {
            self.header_nodes(&mut tree, 0, true);
        }
        let lay = h.layout();
        let hgt = hero_h(self.win.width, self.win.height);
        let b = tree.doc.add(0, "div.band");
        let hero = tree.doc.add(b, "section.hero");
        match h.hero() {
            Some(m) => self.hero_nodes(&mut tree, hero, h, m, hgt),
            None => {
                tree.doc.inline(
                    hero,
                    &format!(
                        "height: {}; padding-top: {}",
                        px(420f32.min(hgt)),
                        px(t::HEADER_H)
                    ),
                );
                tree.doc.attr(
                    hero,
                    "data-region",
                    region_name(Region::of(h.loading(), false, 0)),
                );
                let n = tree.doc.add(hero, "div.row-note");
                tree.doc.text(
                    n,
                    if h.loading() {
                        "Loading your library"
                    } else {
                        "Nothing to show yet."
                    },
                );
            }
        }
        tree.doc.add(b, "div.band-rule");
        let gs = self.geos();
        let several = self.several_sources();
        for (ri, k) in lay.iter().enumerate() {
            if matches!(k, HRow::Nav | HRow::Hero) {
                continue;
            }
            self.strip_nodes(&mut tree, h, ri, *k, gs.of(*k), several);
        }
        let down: Vec<String> = self
            .catalog
            .slots
            .iter()
            .filter(|s| s.profile.enabled && !(s.backend.is_some() && s.status.usable()))
            .map(|s| {
                format!(
                    "{}: {}",
                    s.profile.label,
                    nocturne_core::sources::status_text(&s.status, self.now).to_lowercase()
                )
            })
            .collect();
        if !down.is_empty() {
            let n = tree.doc.add(0, "div.row-down");
            tree.doc
                .text(n, &format!("Not showing {}", down.join("  \u{b7}  ")));
        }
        let end = tree.doc.add(0, "div.page-end");
        tree.doc
            .inline(end, &format!("height: {}", px(t::S8 * 2.0)));
        tree.doc.nodes[0].classes.push("page-home".into());
        Some(tree)
    }

    /// A picture node under `parent` (always present, so an image that arrives later only needs its handle and size set): the cache keys let `Hosted::image_arrived` find it.
    fn pic_node(
        tree: &mut Tree,
        parent: Id,
        class: &str,
        pic: &Pic,
        key: (String, Option<String>),
    ) -> Id {
        let id = tree.pic(Some(key), pic);
        let n = tree.doc.add(parent, class);
        let (w, h) = match pic {
            Pic::Ready(h) | Pic::Blur(h) => dims(h),
            _ => (1, 1),
        };
        tree.doc.image(n, id, w, h);
        n
    }

    fn hero_nodes(&self, tree: &mut Tree, hero: Id, h: &Home, m: &Media, hgt: f32) {
        let w = self.win.width;
        let art = if m.backdrop_tag.is_none() && m.kind == Kind::Episode {
            Art::Landscape
        } else {
            Art::Backdrop
        };
        tree.doc.inline(hero, &format!("height: {}", px(hgt)));
        tree.doc.attr(hero, "data-kind", kind_attr(m.kind));
        tree.doc.attr(hero, "data-region", "ready");
        let a = tree.doc.add(hero, "div.hero-art");
        let fill = tree.doc.add(a, "div.hero-fill");
        let pic = self.pic(m, art, w as u32);
        if matches!(pic, Pic::Missing) {
            tree.doc
                .inline(fill, &format!("background: {}", tint_fill(&m.title)));
        }
        Self::pic_node(
            tree,
            a,
            "img.hero-img",
            &pic,
            self.pic_keys(m, art, w as u32),
        );
        // The slide that is leaving, over the new picture: built opaque, faded out by an in-place edit (`hero_settle`).
        if let Some(prev) = Self::hero_fading(h).filter(|p| (p.origin, &p.id) != (m.origin, &m.id))
        {
            let prev_art = if prev.backdrop_tag.is_none() && prev.kind == Kind::Episode {
                Art::Landscape
            } else {
                Art::Backdrop
            };
            let f = tree.doc.add(hero, "div.hero-fade");
            tree.doc.attr(f, "data-phase", "a");
            Self::pic_node(
                tree,
                f,
                "img.hero-img",
                &self.pic(prev, prev_art, w as u32),
                self.pic_keys(prev, prev_art, w as u32),
            );
            tree.hero_fade = Some(f);
        }
        tree.doc.add(hero, "div.hero-scrim-side");
        tree.doc.add(hero, "div.hero-scrim-foot");
        let body = tree.doc.add(hero, "div.hero-body");
        let col = tree.doc.add(body, "div.hero-col");
        let d = &mut tree.doc;
        let tag = d.add(col, "div.hero-tag");
        d.text(tag, &h.hero_tag(m));
        let chips = d.add(col, "div.hero-chips");
        let chip = |d: &mut Doc, s: &str, kind: &str, accent: bool| {
            let c = d.add(
                chips,
                &format!(
                    "div.chip.chip-{kind}{}",
                    if accent { ".accent" } else { "" }
                ),
            );
            let t = d.add(c, "span.chip-text");
            d.text(t, &tracked(s));
        };
        chip(d, &m.kind_label(), "kind", true);
        if let Some(y) = m.year {
            chip(d, &y.to_string(), "year", false);
        }
        if let Some(r) = m.runtime_min {
            chip(d, &nocturne_core::source::fmt_runtime(r), "runtime", false);
        }
        for g in m.genres.iter().take(3) {
            chip(d, g, "genre", false);
        }
        let size = (w / 26.0).clamp(40.0, 72.0);
        if m.logo.is_some() {
            let pic = self.pic(m, Art::Logo, 460);
            Self::pic_node(
                tree,
                col,
                "img.hero-logo",
                &pic,
                self.pic_keys(m, Art::Logo, 460),
            );
        } else {
            let n = tree.doc.add(col, "div.hero-title");
            tree.doc.text(n, &m.title);
            tree.doc.inline(n, &format!("font-size: {}", px(size)));
        }
        let d = &mut tree.doc;
        if m.logo.is_some() && matches!(m.kind, Kind::Season | Kind::Episode) {
            let n = d.add(col, "div.hero-season");
            d.text(n, &m.title);
        }
        let text = m.overview.clone().unwrap_or_else(|| m.meta_line());
        let key = super::hero_ui::hero_key(m);
        let open = h.expanded.is_open(&key);
        // Three lines, then an ellipsis; a click opens the rest.
        let cols = ((560f32.min(w) / (t::BODY_LG * 0.5)).floor().max(10.0)) as usize;
        let (clamped, cut) = expand::clamp(&text, cols, 3);
        let meta = d.add(col, "div.hero-meta");
        d.text(meta, if cut && !open { &clamped } else { &text });
        d.attr(meta, "data-expanded", if open { "true" } else { "false" });
        if !open {
            d.inline(meta, &format!("max-height: {}", px(t::BODY_LG * 1.6 * 3.0)));
        }
        if cut {
            d.attr(meta, "title", "Click to expand");
        }
        let acts = d.add(col, "div.hero-actions");
        if !matches!(
            m.kind,
            Kind::Book | Kind::Folder | Kind::Person | Kind::Other
        ) {
            let b = d.add(acts, "a.button.primary");
            let i = d.add(b, "span.button-icon");
            d.text(i, "\u{25B6}");
            let l = d.add(b, "span.button-label");
            d.text(
                l,
                if m.kind == Kind::Photo {
                    "View"
                } else {
                    "Play"
                },
            );
            tree.act(b, Message::Cell(At::Hero, CellAct::Play));
            tree.cell(b, (1, 0));
        }
        let d = &mut tree.doc;
        let b = d.add(acts, "a.button");
        let l = d.add(b, "span.button-label");
        d.text(l, "More info");
        tree.act(b, Message::Cell(At::Hero, CellAct::Open));
        tree.cell(b, (1, 1));
        if cut {
            tree.act(meta, Message::HeroToggle);
        }
    }

    fn strip_nodes(&self, tree: &mut Tree, h: &Home, ri: usize, k: HRow, g: &Geo, several: bool) {
        let items = h.items(k);
        let n = items.len();
        let (title, text_, meta, play, loading) = match k {
            HRow::Resume => (
                "Continue watching".to_string(),
                "Pick up where you left off.".to_string(),
                format!("{n} in progress"),
                true,
                false,
            ),
            HRow::NextUp => (
                "Next up".to_string(),
                "The next episode of what you're following.".to_string(),
                format!("{n} up next"),
                true,
                false,
            ),
            HRow::Coming => (
                "Coming this week".to_string(),
                "Episodes airing in the next seven days.".to_string(),
                format!("{n} coming"),
                false,
                false,
            ),
            HRow::Tiles => (
                "My media".to_string(),
                "Your libraries.".to_string(),
                format!("{n} {}", if n == 1 { "library" } else { "libraries" }),
                false,
                false,
            ),
            HRow::Latest(i) => {
                let r = &h.latest[i];
                let mut title = format!("Latest in {}", r.lib.title);
                if several && let Some(s) = self.catalog.slot(r.origin) {
                    title = format!("{title}  \u{b7}  {}", crate::widget::source::mark_text(s));
                }
                (
                    title,
                    "Recently added, newest first.".to_string(),
                    match &r.items {
                        Load::Ready(v) => {
                            format!("{} \u{b7} {} titles", r.lib.kind_label(), v.len())
                        }
                        _ => r.lib.kind_label(),
                    },
                    false,
                    matches!(r.items, Load::Loading),
                )
            }
            _ => return,
        };
        let d = &mut tree.doc;
        let band = d.add(0, "div.band");
        let row = d.add(band, &format!("section.row.{}", section_class(k)));
        d.inline(row, &format!("padding: {} 0", px(BAND_PAD)));
        tree.bands.insert(ri, row);
        tree.doc.attr(
            row,
            "data-region",
            region_name(Region::of(loading, false, n)),
        );
        Self::head_nodes(tree, row, &title, &text_, &meta);
        let d = &mut tree.doc;
        let body = d.add(row, "div.row-body");
        d.inline(body, &format!("padding: 0 {}", px(t::PAGE_PAD)));
        let panel = d.add(body, "div.row-panel");
        let cells = d.add(panel, "div.row-cards");
        tree.strips.insert(ri, cells);
        // The quiet 4 px bar of the hand-written strips, shown while the pointer is over the strip.
        tree.doc.attr(cells, "data-scrollbar", "hover-x");
        tree.doc.add(panel, "div.row-fade");
        // The hairline frame is drawn over the cards and takes no room (as the hand-written panel's border).
        tree.doc.add(panel, "div.row-frame");
        tree.doc.add(band, "div.band-rule");
        let writes = self.hooks.can_write();
        let ((cw, _), art) = (g.dims, g.art);
        if items.is_empty() {
            // Placeholders: as many as fit the width while the strip loads, the usual eight otherwise.
            let fit =
                region::skeleton_cells(self.win.width - 2.0 * t::PAGE_PAD, g.cell_w(), 0.0, 8);
            for i in 0..if loading { fit } else { 8 } {
                let pic = if loading { Pic::Loading } else { Pic::Missing };
                Self::card_nodes(
                    tree,
                    cells,
                    g,
                    CardIn {
                        pic,
                        pic_id: 0,
                        key: None,
                        title: String::new(),
                        meta: String::new(),
                        index: i,
                        progress: None,
                        badge: None,
                        mark: None,
                        fav: false,
                        played: false,
                        writes,
                        at: None,
                        play,
                        kind: "other",
                        source: 0,
                    },
                );
            }
        }
        for (ci, (m, copies)) in items.iter().enumerate() {
            let episode = art == Art::Landscape && m.kind == Kind::Episode;
            let (title, meta) = if episode {
                (
                    m.series_name.clone().unwrap_or_else(|| m.title.clone()),
                    if k == HRow::Coming {
                        super::cells::coming_line(m)
                    } else {
                        super::cells::episode_line(m)
                    },
                )
            } else if matches!(k, HRow::Latest(_)) {
                (m.title.clone(), super::cells::latest_caption(m))
            } else {
                (m.title.clone(), super::cells::caption(m))
            };
            Self::card_nodes(
                tree,
                cells,
                g,
                CardIn {
                    pic: self.pic(m, art, cw as u32),
                    pic_id: 0,
                    key: Some(self.pic_keys(m, art, cw as u32)),
                    title,
                    meta,
                    index: ci,
                    progress: m.progress(),
                    badge: badge(m),
                    mark: several
                        .then(|| mark_for(&self.catalog, m, *copies))
                        .flatten(),
                    fav: m.favorite,
                    played: m.played,
                    writes,
                    at: Some((ri, ci)),
                    play,
                    kind: kind_attr(m.kind),
                    source: m.origin.0 as usize,
                },
            );
        }
    }

    fn head_nodes(tree: &mut Tree, row: Id, title: &str, text_: &str, meta: &str) {
        let d = &mut tree.doc;
        let head = d.add(row, "div.row-head");
        d.inline(
            head,
            &format!("height: {}; padding: 0 {}", px(SECTION_H), px(t::PAGE_PAD)),
        );
        let titles = d.add(head, "div.row-titles");
        let ttl = d.add(titles, "div.row-title");
        let tt = d.add(ttl, "span.row-title-text");
        d.text(tt, title);
        let b = d.add(titles, "div.row-text");
        d.text(b, text_);
        let m = d.add(head, "div.row-meta");
        d.text(m, meta);
    }

    /// A card of Home's strips: the card nodes from [`card_doc`], its picture registered for a later arrival, its clicks and its focus cell.
    fn card_nodes(tree: &mut Tree, parent: Id, g: &Geo, mut c: CardIn) {
        c.pic_id = tree.pic(c.key.take(), &c.pic);
        let n = card_doc(&mut tree.doc, parent, g, &c);
        if let Some((ri, ci)) = c.at {
            for (chip, act) in
                n.chips
                    .into_iter()
                    .zip([CellAct::Fav, CellAct::Played, CellAct::List])
            {
                tree.act(chip, Message::Cell(At::Home(ri, ci), act));
            }
            tree.act(
                n.card,
                Message::Cell(
                    At::Home(ri, ci),
                    if c.play { CellAct::Play } else { CellAct::Open },
                ),
            );
            tree.cell(n.card, (ri, ci));
        }
    }
}

/// The nodes of a card an action can be bound to.
pub(super) struct CardNodes {
    pub card: Id,
    /// The favourite, the played and the add-to-playlist chip.
    pub chips: [Id; 3],
}

/// One card as a subtree of `d` under `parent`: from the strip's `Geo` and the card's data. Used by Home's strips and the library grid's virtual items (which have only a `Doc` to build into).
pub(super) fn card_doc(d: &mut Doc, parent: Id, g: &Geo, c: &CardIn) -> CardNodes {
    {
        let (cw, ch) = g.dims;
        let card = d.add(parent, "a.card");
        d.attr(card, "data-kind", c.kind);
        d.attr(card, "data-shape", shape_name(g.dims));
        d.attr(card, "data-source", &c.source.to_string());
        d.attr(
            card,
            "data-watched",
            if c.played { "true" } else { "false" },
        );
        d.inline(
            card,
            &format!(
                "width: {}; height: {}; padding: {}",
                px(g.cell_w()),
                px(cell_h(ch)),
                px(PAD)
            ),
        );
        let img = d.add(card, "div.card-image");
        d.inline(img, &format!("width: {}; height: {}", px(cw), px(ch)));
        match &c.pic {
            // The node stays while the picture loads (it draws nothing until its handle is in the widget's table), so an arriving image is filled in without rebuilding the scene.
            Pic::Ready(_) | Pic::Blur(_) | Pic::Loading => {
                let n = d.add(img, "img.card-img");
                let (w, h) = match &c.pic {
                    Pic::Ready(h) | Pic::Blur(h) => dims(h),
                    _ => (1, 1),
                };
                d.image(n, c.pic_id, w, h);
            }
            Pic::Missing => {
                let i = crate::widget::text::initial(&c.title);
                let n = d.add(img, "div.card-initial");
                d.inline(n, &format!("background: {}", tint_fill(&c.title)));
                if !i.is_empty() {
                    let g = d.add(n, "span.card-initial-glyph");
                    d.text(g, &i);
                }
            }
        }
        d.add(img, "div.card-dim");
        let n = d.add(img, "div.card-index");
        d.text(n, &format!("0x{:02x}", c.index + 1));
        if let Some(mk) = &c.mark {
            let n = d.add(
                img,
                if c.progress.is_some() {
                    "div.card-mark.lifted"
                } else {
                    "div.card-mark"
                },
            );
            d.text(n, mk);
        }
        if let Some(b) = &c.badge {
            let n = d.add(img, "div.card-badge");
            d.text(n, b);
        }
        if let Some(p) = c.progress {
            let n = d.add(img, "div.card-progress");
            let f = d.add(n, "div.card-progress-fill");
            d.inline(
                f,
                &format!("width: {}%", (p.clamp(0.0, 1.0) * 1000.0).round() / 10.0),
            );
        }
        let chips = d.add(
            img,
            if c.fav || c.played {
                "div.card-chips.keep"
            } else {
                "div.card-chips"
            },
        );
        let mut chip_nodes = [0; 3];
        for (k, (glyph, on)) in [
            (if c.fav { "\u{2665}" } else { "\u{2661}" }, c.fav),
            ("\u{2713}", c.played),
            ("+", false),
        ]
        .into_iter()
        .enumerate()
        {
            let b = d.add(
                chips,
                match (on, c.writes) {
                    (true, true) => "a.card-chip.on",
                    (true, false) => "a.card-chip.on.dim",
                    (false, true) => "a.card-chip",
                    (false, false) => "a.card-chip.dim",
                },
            );
            d.attr(b, "data-act", ["fav", "played", "list"][k]);
            d.attr(
                b,
                "data-action",
                ["favourite", "watched", "add to playlist"][k],
            );
            let gl = d.add(b, "span.card-chip-glyph");
            d.text(gl, glyph);
            chip_nodes[k] = b;
        }
        let cap = d.add(card, "div.card-caption");
        d.inline(
            cap,
            &format!("width: {}; height: {}", px(cw), px(CAPTION_H - t::S3)),
        );
        let n = d.add(cap, "div.card-title");
        d.text(n, &c.title);
        d.inline(n, &format!("height: {}", px(TITLE_H)));
        let n = d.add(cap, "div.card-meta");
        d.text(n, &c.meta);
        d.inline(n, &format!("height: {}", px(META_H)));
        // Last child, so the focus ring and tint lie over everything in the cell.
        d.add(card, "div.card-ring");
        CardNodes {
            card,
            chips: chip_nodes,
        }
    }
}

fn region_name(r: Region) -> &'static str {
    match r {
        Region::Loading => "loading",
        Region::Ready => "ready",
        Region::Empty => "empty",
        Region::Error => "error",
    }
}

pub(crate) struct CardIn {
    pub pic: Pic,
    /// The picture node's id in the widget's image table, and the cache keys it waits for.
    pub pic_id: u32,
    pub key: Option<(String, Option<String>)>,
    pub title: String,
    pub meta: String,
    pub index: usize,
    pub progress: Option<f32>,
    pub badge: Option<String>,
    pub mark: Option<String>,
    pub fav: bool,
    pub played: bool,
    pub writes: bool,
    pub at: Option<(usize, usize)>,
    pub play: bool,
    pub kind: &'static str,
    pub source: usize,
}

#[cfg(test)]
mod tests {
    //! The existing geometry (`cell_h`, `band_h`, row dims) holds through the engine: the default sheet and the inline sizes of the tree builders lay out to the numbers the hand-written Home computes.
    use super::*;
    use crate::app::engine_ui::sheet_css;
    use crate::app::home::{geo_for, row_dims};
    use nocturne_style::{Builders, Engine, Interaction, Scene, approx};

    fn scene(tree: &Tree, w: f32) -> Scene {
        Engine::new(&sheet_css()).build(
            &tree.doc,
            (w, 900.0),
            Interaction::default(),
            &Builders::new(),
            &mut approx,
        )
    }

    fn find(s: &Scene, class: &str) -> Vec<Id> {
        (0..s.doc.len())
            .filter(|&i| s.doc.nodes[i].classes.iter().any(|c| c == class))
            .collect()
    }

    fn card(i: usize) -> CardIn {
        CardIn {
            pic: Pic::Loading,
            pic_id: 0,
            key: None,
            title: "A title".into(),
            meta: "movie".into(),
            index: i,
            progress: None,
            badge: None,
            mark: None,
            fav: false,
            played: false,
            writes: false,
            at: None,
            play: false,
            kind: "movie",
            source: 0,
        }
    }

    #[test]
    fn a_card_is_as_big_as_the_hand_written_cell() {
        for k in [HRow::Latest(0), HRow::Resume] {
            let g = geo_for(1280.0, 176.0, k);
            let mut tree = Tree::new();
            let strip = tree.doc.add(0, "div.row-cards");
            App::card_nodes(&mut tree, strip, &g, card(0));
            let s = scene(&tree, 1280.0);
            let c = s.rects[find(&s, "card")[0]];
            let img = s.rects[find(&s, "card-image")[0]];
            assert_eq!((c[2], c[3]), (g.cell_w(), cell_h(g.dims.1)), "{k:?}");
            assert_eq!((img[2], img[3]), g.dims, "{k:?}");
            assert_eq!(img[0] - c[0], PAD, "the image starts after the padding");
        }
        // Same numbers as the oracle the hand-written tests use.
        assert_eq!(
            geo_for(1280.0, 176.0, HRow::Latest(0)).dims,
            row_dims(1280.0, 190.0, 1.5)
        );
    }

    #[test]
    fn a_band_is_as_tall_as_the_hand_written_band() {
        let g = geo_for(1280.0, 176.0, HRow::Latest(0));
        let mut tree = Tree::new();
        let band = tree.doc.add(0, "div.band");
        let row = tree.doc.add(band, "section.row.section-latest");
        tree.doc
            .inline(row, &format!("padding: {} 0", px(BAND_PAD)));
        App::head_nodes(&mut tree, row, "Latest", "Recently added.", "movies");
        let body = tree.doc.add(row, "div.row-body");
        tree.doc
            .inline(body, &format!("padding: 0 {}", px(t::PAGE_PAD)));
        let panel = tree.doc.add(body, "div.row-panel");
        let cells = tree.doc.add(panel, "div.row-cards");
        for i in 0..6 {
            App::card_nodes(&mut tree, cells, &g, card(i));
        }
        tree.doc.add(band, "div.band-rule");
        let s = scene(&tree, 1280.0);
        let b = s.rects[find(&s, "band")[0]];
        // `Geo::band` counts 2 px for the frame and the rule; the frame takes no room in either page (headless captures put the rules of the two pages at the same distance), so the real band is 1 px shorter than the estimate the hand-written page scrolls by.
        assert_eq!(b[3], g.band() - 1.0);
        let head = s.rects[find(&s, "row-head")[0]];
        assert_eq!(head[3], SECTION_H);
    }
}
