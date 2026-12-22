//! The element-tree renderer inside the app (feature `theme-engine`): Home, the shared header, the library page and the search overlay are element trees (`home_tree.rs`, `header_tree.rs`, `browse_tree.rs`, `search_tree.rs`) styled by the built-in sheet and laid out by `nocturne-style`, painted by `widget/styled.rs`. This file owns the engine, the scenes and their interaction state (hover, focus, scroll), builds a scene when the data changes (never per frame, never per arriving picture), maps pointer and keyboard events to the same messages the hand-written screens send, and chooses what to show: the engine when the feature is on, the hand-written page otherwise (also with `NOCTURNE_ENGINE_UI=0`).
use super::header_tree::{Slot, Tree, dims};
use super::message::{At, CellAct, Message, Which};
use super::{App, Phase, View};
use crate::theme as t;
use crate::widget::cell::Pic;
use crate::widget::styled::{Nav, Styled, StyledEvent, shape};
use iced::widget::image::Handle;
use iced::widget::{column, container, space};
use iced::{Element, Length, Task};
use nocturne_style::{Dir, Engine, Id, Interaction, MeasureCache, Scene};
use std::time::Instant;

const DEFAULT_CSS: &str = include_str!("../../../style/themes/default.css");

/// One scene with the tree it was built from and its interaction state.
pub struct Hosted {
    pub scene: Scene,
    pub tree: Tree,
    pub it: Interaction,
    /// The hero item of the build: the scene is rebuilt when the focus makes it change.
    hero: Option<String>,
    /// The sheet generation the scene was built with (a new look means a new scene).
    sheet_gen: u32,
    /// The library page: which list it shows (page id, epoch) and the selection already applied to the scene.
    page: (u64, u64),
    sel: usize,
}

impl Hosted {
    fn new(scene: Scene, tree: Tree, it: Interaction, sheet_gen: u32) -> Self {
        Self {
            scene,
            tree,
            it,
            hero: None,
            sheet_gen,
            page: (0, 0),
            sel: 0,
        }
    }

    /// A decoded picture arrived under cache key `key`: set its handle and size on the node that waits for it. No rebuild, no relayout (a picture's box never depends on its pixels).
    fn image_arrived(&mut self, key: &str, h: &Handle) {
        let mut ids: Vec<u32> = vec![];
        for s in &self.tree.pics {
            if s.key == key || (s.blur.as_deref() == Some(key) && !self.tree.done.contains(&s.id)) {
                ids.push(s.id);
            }
        }
        for &id in &ids {
            if self.tree.pics.iter().any(|s| s.id == id && s.key == key) {
                self.tree.done.insert(id);
            }
        }
        if let Some(g) = &self.tree.grid {
            let mut d = g.data.borrow_mut();
            if let Some(idxs) = d.waiting.get(key).cloned() {
                let mut real = false;
                for idx in idxs {
                    let Some(Some(c)) = d.cards.get(idx) else {
                        continue;
                    };
                    let id = c.pic_id;
                    if c.key.as_ref().is_some_and(|k| k.0 == key) {
                        real = true;
                        self.tree.done.insert(id);
                        d.set_pic(idx, Pic::Ready(h.clone()));
                        ids.push(id);
                    } else if !self.tree.done.contains(&id) {
                        d.set_pic(idx, Pic::Blur(h.clone()));
                        ids.push(id);
                    }
                }
                if real {
                    d.waiting.remove(key);
                }
            }
        }
        if ids.is_empty() {
            return;
        }
        let (w, ht) = dims(h);
        for &id in &ids {
            self.tree.images.insert(id, h.clone());
        }
        for n in &mut self.scene.doc.nodes {
            if let Some(img) = &mut n.image
                && ids.contains(&img.id)
            {
                (img.w, img.h) = (w, ht);
            }
        }
    }
}

pub struct EngineUi {
    pub enabled: bool,
    engine: Engine,
    css: String,
    cache: MeasureCache,
    pub home: Option<Hosted>,
    pub hdr: Option<Hosted>,
    /// The body of the library page, and the search overlay.
    pub page: Option<Hosted>,
    pub search: Option<Hosted>,
    /// Bumped whenever the sheet changes: older scenes are stale.
    sheet_gen: u32,
    /// Home's scroll while another page is in view.
    saved: Option<nocturne_style::layout::Scroll>,
    pub dirty: bool,
    pub stats: bool,
    warmed: bool,
}

impl EngineUi {
    /// The scene an event belongs to, and the shared measure cache.
    fn host(&mut self, w: Which) -> (Option<&mut Hosted>, &mut MeasureCache) {
        let Self {
            home,
            hdr,
            page,
            search,
            cache,
            ..
        } = self;
        let h = match w {
            Which::Home => home,
            Which::Header => hdr,
            Which::Page => page,
            Which::Search => search,
        };
        (h.as_mut(), cache)
    }
}

impl Default for EngineUi {
    fn default() -> Self {
        Self {
            enabled: std::env::var("NOCTURNE_ENGINE_UI").map_or(true, |v| v != "0"),
            engine: Engine::new(""),
            css: String::new(),
            cache: MeasureCache::new(),
            home: None,
            hdr: None,
            page: None,
            search: None,
            sheet_gen: 0,
            saved: None,
            dirty: true,
            stats: std::env::var("NOCTURNE_ENGINE_STATS").is_ok(),
            warmed: false,
        }
    }
}

/// What sits on a picture: these elements see the dark tokens in both modes (docs/BRAND.md), and everything in them inherits those.
const ON_PICTURE: &str = ".hero, .detail, .card-dim, .card-index, .card-mark, .card-badge, .card-chips, .card-progress, .poster-dim, .poster-index, .progress, .episode-play, .episode-check";

/// The colour tokens of `p` as CSS custom properties.
fn tokens(p: &t::Palette) -> String {
    let c = t::css_color;
    let mut s = String::new();
    for (name, v) in [
        ("frame", p.frame),
        ("surface", p.surface),
        ("raised", p.raised),
        ("text", p.text),
        ("text-secondary", p.text_secondary),
        ("text-tertiary", p.text_tertiary),
        ("accent", p.accent.accent),
        ("accent-hover", p.accent.hover),
        ("accent-text", p.accent.text),
        ("accent-tint", p.accent.tint),
        ("on-accent", p.accent.on),
        ("ring", p.accent.ring),
        ("edge", p.edge),
        ("hairline", p.hairline),
        ("hairline-strong", p.hairline_strong),
        ("hover", p.hover),
        ("track", p.track),
        ("scrim", p.scrim),
        ("glass-edge", p.glass.edge),
        ("glass-text", p.glass.text),
        ("glass-text-secondary", p.glass.text_secondary),
        ("glass-highlight", p.glass.highlight),
    ] {
        s += &format!(" --nocturne-{name}: {};", c(v));
    }
    for (name, base) in [("glass", None), ("glass-strong", Some(p.surface))] {
        let [top, bottom] = t::glass_sheet(p, base);
        s += &format!(
            " --nocturne-{name}: linear-gradient(180deg, {}, {});",
            c(top),
            c(bottom)
        );
    }
    s
}

/// The tokens of the current look as CSS, in front of the built-in sheet.
pub(crate) fn sheet_css() -> String {
    sheet_of(&t::colors(), &t::on_picture())
}

fn sheet_of(page: &t::Palette, picture: &t::Palette) -> String {
    let mut s = format!(":root {{{}", tokens(page));
    for (name, sh) in [
        ("raised", t::shadow_raised()),
        ("overlay", t::shadow_overlay()),
    ] {
        s += &format!(
            " --nocturne-shadow-{name}: 0 {}px {}px {};",
            sh.offset.y,
            sh.blur_radius,
            t::css_color(sh.color)
        );
    }
    s += &format!(
        " --nocturne-r-card: {}px; --nocturne-r-panel: {}px; --nocturne-page-pad: {}px; }}\n",
        t::R_CARD,
        t::R_PANEL,
        t::PAGE_PAD
    );
    s += &format!(
        "{ON_PICTURE} {{{} color: var(--nocturne-text); }}\n",
        tokens(picture)
    );
    s += DEFAULT_CSS;
    // The focus ring's width and glow follow couch mode (the hand-written cells' `glow_shadow` and `couch::ring`).
    s += &format!(
        ".card-ring {{ border-width: {}px; box-shadow: 0 0 24px alpha(var(--nocturne-accent), {}); }}\n",
        crate::couch::ring(),
        if crate::couch::on() { 1.0 } else { 0.5 }
    );
    s
}

impl App {
    /// Is Home on the engine right now (the feature is on and a scene exists)?
    pub(super) fn eng_home_active(&self) -> bool {
        self.eng.enabled
            && matches!(self.phase, Phase::Ready)
            && self.eng_overlay_free()
            && self.stack.len() == 1
            && self.stack.last().is_some_and(|p| p.view == View::Home)
            && self.eng.home.is_some()
    }

    /// Is the library page's body (or the Calendar) on the engine right now?
    pub(super) fn eng_page_active(&self) -> bool {
        self.eng.enabled
            && matches!(self.phase, Phase::Ready)
            && self.eng_overlay_free()
            && self
                .stack
                .last()
                .is_some_and(|p| matches!(p.view, View::Grid | View::Calendar))
            && self.eng.page.is_some()
    }

    /// No full-screen page (settings, sources...) covers the main view.
    fn eng_overlay_free(&self) -> bool {
        !self.nothing_to_browse()
            && self.folders.is_none()
            && !self.src_open
            && !self.settings_open
            && !self.rq.page_open()
            && self.ns.page.is_none()
            && self.adm.is_none()
            && self.player.is_none()
            && self.ob.is_none()
    }

    /// The header runs on the engine whenever the page below can be drawn with it (every page but Home has its own header scene).
    pub(super) fn eng_header_active(&self) -> bool {
        self.eng.enabled
            && matches!(self.phase, Phase::Ready)
            && self.eng.hdr.is_some()
            && !self.eng_home_active()
    }

    /// Rebuild the scenes if something they show changed. Called at the end of every update; the task fetches what a new view needs (pages and pictures of the library grid).
    pub(super) fn eng_sync(&mut self, msg_dirties: bool) -> Task<Message> {
        if msg_dirties {
            self.eng.dirty = true;
        }
        if !self.eng.enabled || !self.eng.dirty || !matches!(self.phase, Phase::Ready) {
            return Task::none();
        }
        self.eng.dirty = false;
        let t0 = Instant::now();
        let css = sheet_css();
        let css_us = t0.elapsed().as_micros();
        if css != self.eng.css {
            self.eng.engine = Engine::new(&css);
            self.eng.css = css;
            // Scenes built with the old rules are stale (a header that "did not change" must still be restyled).
            self.eng.sheet_gen += 1;
        }
        if !self.eng.warmed {
            // The first measurement starts the font system (about 18 ms in release): do it before the first scene is timed.
            let st = nocturne_style::TextStyle {
                size: 15.0,
                weight: 400,
                italic: false,
                font: nocturne_style::FontChoice::Default,
                line_height: 1.3,
                lines: None,
                letter_spacing: 0.0,
                ellipsis: false,
            };
            let _ = shape("Warm", &st, None);
            self.eng.warmed = true;
        }
        let at_home =
            self.stack.len() == 1 && self.stack.last().is_some_and(|p| p.view == View::Home);
        if at_home && self.eng_overlay_free() {
            self.eng_build_home();
        } else if let Some(h) = self.eng.home.take() {
            // Another page is in view: Home comes back where it was left.
            self.eng.saved = Some(h.scene.scroll);
        }
        if self.eng_overlay_free() && !(at_home && self.eng.home.is_some()) {
            self.eng_build_header();
        } else {
            self.eng.hdr = None;
        }
        let t1 = Instant::now();
        let on_grid = self.stack.last().is_some_and(|p| p.view == View::Grid);
        let task = if on_grid && self.eng_overlay_free() {
            self.eng_build_page()
        } else if self.at_calendar() && self.eng_overlay_free() {
            self.eng_build_calendar();
            Task::none()
        } else {
            self.eng.page = None;
            Task::none()
        };
        if self.search.is_some() {
            self.eng_build_search();
        } else {
            self.eng.search = None;
        }
        if self.eng.stats {
            eprintln!(
                "engine: sync: sheet css {css_us} us, pages and search {} us, all {} us",
                t1.elapsed().as_micros(),
                t0.elapsed().as_micros()
            );
        }
        task
    }

    /// Edit the Home scene in place: `edit` changes nodes of the document and returns which, then the scene restyles from the new state, so a transition on them runs (a rebuild would not).
    pub(super) fn eng_home_edit(
        &mut self,
        edit: impl FnOnce(&mut nocturne_style::Doc, &Tree) -> Vec<nocturne_style::Id>,
    ) {
        let cache = &mut self.eng.cache;
        let Some(h) = self.eng.home.as_mut() else {
            return;
        };
        let ids = edit(&mut h.scene.doc, &h.tree);
        if ids.is_empty() {
            return;
        }
        h.scene.touch(&ids);
        let _ = h.scene.refresh(Instant::now(), &mut |t, st, m| {
            cache.measure(t, st, m, &mut shape)
        });
    }

    fn eng_build_home(&mut self) {
        let Some(tree) = self.home_tree(true) else {
            self.eng.home = None;
            return;
        };
        let (row, col) = self
            .stack
            .last()
            .and_then(|p| p.home.as_deref())
            .map_or((1, 0), |h| (h.row, h.col));
        let hero = self
            .stack
            .last()
            .and_then(|p| p.home.as_deref())
            .and_then(|h| h.hero().map(|m| m.id.clone()));
        let it = Interaction {
            focus: tree.by_cell.get(&(row, col)).copied(),
            // The default sheet draws its own focus styles (`.card:focus`, `.button:focus`).
            focus_visible: false,
            ..Interaction::default()
        };
        let keep = self
            .eng
            .home
            .take()
            .map(|h| h.scene.scroll)
            .or_else(|| self.eng.saved.take());
        let mut s = self.eng_scene(&tree, it, (self.win.width, self.win.height));
        if let Some(scroll) = keep {
            s.scroll = scroll;
            s.clamp_scroll();
        }
        let mut h = Hosted::new(s, tree, it, self.eng.sheet_gen);
        h.hero = hero;
        self.eng.home = Some(h);
        // A slide that is leaving fades out from here on.
        self.hero_settle();
    }

    fn eng_build_header(&mut self) {
        let mut tree = Tree::new();
        self.header_nodes(&mut tree, 0, false);
        let size = (self.win.width, t::HEADER_H);
        // The same header (nothing it shows changed) keeps its scene, hover and animations.
        if self.eng.hdr.as_ref().is_some_and(|h| {
            h.sheet_gen == self.eng.sheet_gen
                && h.scene.viewport == size
                && h.tree.slots == tree.slots
                && h.scene.same_tree(&tree.doc)
        }) {
            return;
        }
        let it = Interaction::default();
        let s = self.eng_scene(&tree, it, size);
        self.eng.hdr = Some(Hosted::new(s, tree, it, self.eng.sheet_gen));
    }

    /// The library page: a new scene when what it shows changed, the same one (with its scroll, hover and animations) when only things happened that the page does not show.
    fn eng_build_page(&mut self) -> Task<Message> {
        let t0 = Instant::now();
        let task = self.eng_build_page_inner();
        if self.eng.stats {
            eprintln!("engine: page sync {} us", t0.elapsed().as_micros());
        }
        task
    }

    fn eng_build_page_inner(&mut self) -> Task<Message> {
        let old_data = self
            .eng
            .page
            .as_ref()
            .and_then(|h| h.tree.grid.as_ref().map(|g| g.data.clone()));
        let Some(tree) = self.browse_tree(old_data.as_ref()) else {
            self.eng.page = None;
            return Task::none();
        };
        let Some(p) = self.stack.last() else {
            return Task::none();
        };
        let br = p.br.as_deref();
        let key = (p.pid, br.map_or(0, |b| b.epoch));
        let (sel, off) = (p.sel, br.map_or(0.0, |b| b.off));
        let size = (self.win.width, self.win.height);
        let same_data = match (&old_data, &tree.grid) {
            (Some(a), Some(b)) => std::rc::Rc::ptr_eq(a, &b.data),
            (None, None) => true,
            _ => false,
        };
        let unchanged = self.eng.page.as_ref().is_some_and(|h| {
            h.sheet_gen == self.eng.sheet_gen
                && h.page == key
                && h.scene.viewport == size
                && same_data
                && h.tree.slots == tree.slots
                && h.scene.same_tree(&tree.doc)
        });
        if self.eng.stats && !unchanged {
            eprintln!(
                "engine: page rebuilt (gen {}, same list {}, size {}, data {same_data}, slots {}, tree {})",
                self.eng
                    .page
                    .as_ref()
                    .is_none_or(|h| h.sheet_gen == self.eng.sheet_gen),
                self.eng.page.as_ref().is_some_and(|h| h.page == key),
                self.eng
                    .page
                    .as_ref()
                    .is_some_and(|h| h.scene.viewport == size),
                self.eng
                    .page
                    .as_ref()
                    .is_some_and(|h| h.tree.slots == tree.slots),
                self.eng
                    .page
                    .as_ref()
                    .is_some_and(|h| h.scene.same_tree(&tree.doc)),
            );
        }
        if !unchanged {
            // The same list keeps its place; a page that was left and comes back starts where the page last reported.
            let y = self
                .eng
                .page
                .as_ref()
                .filter(|h| h.page == key)
                .and_then(|h| {
                    let g = h.tree.grid.as_ref()?;
                    h.scene.scroll.offsets.get(&g.node).map(|o| o[1])
                })
                .unwrap_or(off);
            let mut s = self.eng_scene(&tree, Interaction::default(), size);
            if let Some(g) = &tree.grid
                && y > 0.0
            {
                s.scroll.offsets.insert(g.node, [0.0, y]);
                s.clamp_scroll();
                let cache = &mut self.eng.cache;
                s.set_page_scroll(0.0, &mut |t, st, m| cache.measure(t, st, m, &mut shape));
            }
            // The selection the old scene had applied: if the page moved it since, `eng_page_follow` scrolls the new scene there.
            let applied = self
                .eng
                .page
                .as_ref()
                .filter(|h| h.page == key)
                .map_or(sel, |h| h.sel);
            let mut h = Hosted::new(s, tree, Interaction::default(), self.eng.sheet_gen);
            h.page = key;
            h.sel = applied;
            self.eng.page = Some(h);
        }
        self.eng_page_follow()
    }

    /// Bring the scene in step with the page's selection (a key moved it) and report the grid's scroll to the page so that the rows in view get their pages and pictures.
    fn eng_page_follow(&mut self) -> Task<Message> {
        let Some(sel) = self.stack.last().map(|p| p.sel) else {
            return Task::none();
        };
        let cache = &mut self.eng.cache;
        let Some(h) = self.eng.page.as_mut() else {
            return Task::none();
        };
        let node = h.tree.grid.as_ref().map(|g| g.node);
        if h.sel != sel {
            h.sel = sel;
            if let Some(c) = node {
                h.scene
                    .scroll_to_item(c, sel, &mut |t, st, m| cache.measure(t, st, m, &mut shape));
            }
        }
        h.it = h.scene.interaction;
        let want = h.scene.item_node(sel);
        if h.it.focus != want {
            h.it.focus = want;
            let it = h.it;
            let _ = h.scene.update(it, Instant::now(), &mut |t, st, m| {
                cache.measure(t, st, m, &mut shape)
            });
        }
        self.eng_page_scrolled()
    }

    /// The grid's scroll offset and height go to the page (they decide which rows are fetched); returns the fetch.
    fn eng_page_scrolled(&mut self) -> Task<Message> {
        let Some(h) = self.eng.page.as_ref() else {
            return Task::none();
        };
        let Some(g) = h.tree.grid.as_ref() else {
            return Task::none();
        };
        let off = h.scene.scroll.offsets.get(&g.node).map_or(0.0, |o| o[1]);
        let vh = h.scene.rects[g.node][3];
        if self.eng.stats {
            eprintln!(
                "engine: grid scroll {off} of a {vh} px view at y {}",
                h.scene.rects[g.node][1]
            );
        }
        if let Some(br) = self.stack.last_mut().and_then(|p| p.br.as_deref_mut()) {
            (br.off, br.vh) = (off, vh);
        }
        self.browse_visible()
    }

    /// The pointer is on item `i`: it becomes the selection (as the hand-written cells do), without scrolling.
    fn eng_page_select(&mut self, i: usize) -> Task<Message> {
        if let Some(p) = self.stack.last_mut() {
            if p.sel == i {
                return Task::none();
            }
            p.sel = i;
        }
        if let Some(h) = self.eng.page.as_mut() {
            h.sel = i;
            h.it.focus = h.scene.item_node(i);
        }
        self.eng_restyle(Which::Page);
        Task::none()
    }

    /// The Calendar page: rebuilt on every change (it is small), keeping its scroll while the same range is shown and bringing the selection into view.
    fn eng_build_calendar(&mut self) {
        let Some(tree) = self.calendar_tree() else {
            self.eng.page = None;
            return;
        };
        let view = nocturne_core::calendar::View::ALL
            .iter()
            .position(|v| *v == self.cal.view)
            .unwrap_or(0) as u64;
        let key = (
            self.stack.last().map_or(0, |p| p.pid),
            view << 48 ^ (self.cal.anchor.0 as u64 & 0xffff_ffff_ffff),
        );
        let it = Interaction {
            focus: tree.sel.and_then(|n| (n < tree.doc.len()).then_some(n)),
            ..Interaction::default()
        };
        let old = self.eng.page.take().filter(|h| h.page == key);
        let prev_sel = old.as_ref().map(|h| h.sel);
        let keep = old.and_then(|h| {
            let n = h.tree.list?;
            h.scene.scroll.offsets.get(&n).copied()
        });
        let mut s = self.eng_scene(&tree, it, (self.win.width, self.win.height));
        let cache = &mut self.eng.cache;
        let m = &mut |t: &str, st: &nocturne_style::TextStyle, mx: Option<f32>| {
            cache.measure(t, st, mx, &mut shape)
        };
        if let (Some(list), Some(o)) = (tree.list, keep) {
            s.scroll.offsets.insert(list, o);
            s.clamp_scroll();
            s.set_page_scroll(0.0, m);
        }
        // Only a moved selection scrolls (a wheel turn must not snap back).
        if let Some(n) = tree.sel
            && prev_sel != Some(self.cal.sel)
        {
            s.reveal(n, m);
        }
        let mut h = Hosted::new(s, tree, it, self.eng.sheet_gen);
        h.page = key;
        h.sel = self.cal.sel;
        self.eng.page = Some(h);
    }

    fn eng_build_search(&mut self) {
        let Some(tree) = self.search_tree() else {
            self.eng.search = None;
            return;
        };
        let it = Interaction {
            focus: tree.sel.and_then(|n| (n < tree.doc.len()).then_some(n)),
            ..Interaction::default()
        };
        // The list keeps its scroll across rebuilds (typing, a key moving the selection); the selection is brought into view.
        let keep = self.eng.search.take().and_then(|h| {
            let n = h.tree.list?;
            h.scene.scroll.offsets.get(&n).copied()
        });
        let mut s = self.eng_scene(&tree, it, (self.win.width, self.win.height));
        let cache = &mut self.eng.cache;
        let m = &mut |t: &str, st: &nocturne_style::TextStyle, mx: Option<f32>| {
            cache.measure(t, st, mx, &mut shape)
        };
        if let (Some(list), Some(o)) = (tree.list, keep) {
            s.scroll.offsets.insert(list, o);
            s.clamp_scroll();
            s.set_page_scroll(0.0, m);
        }
        if let Some(n) = tree.sel {
            s.reveal(n, m);
        }
        self.eng.search = Some(Hosted::new(s, tree, it, self.eng.sheet_gen));
    }

    fn eng_scene(&mut self, tree: &Tree, it: Interaction, size: (f32, f32)) -> Scene {
        let e = &mut self.eng;
        let t0 = Instant::now();
        let cache = &mut e.cache;
        let s = e
            .engine
            .build(&tree.doc, size, it, &tree.builders, &mut |text, st, max| {
                cache.measure(text, st, max, &mut shape)
            });
        if e.stats {
            eprintln!(
                "engine: {} nodes: cascade {} us, layout {} us, total {} us",
                s.doc.len(),
                s.timing.cascade.as_micros(),
                s.timing.layout.as_micros(),
                t0.elapsed().as_micros()
            );
            if std::env::var("NOCTURNE_ENGINE_DUMP").is_ok() {
                for i in 0..s.doc.len().min(80) {
                    eprintln!(
                        "engine: #{i} {} rect {:?} bg {} disp {:?} fixed {} vis {} opacity {} color {:?} overflow {:?}",
                        s.doc.describe(i),
                        s.rects[i],
                        s.style(i).bg.len(),
                        s.style(i).layout.display,
                        s.style(i).fixed,
                        s.style(i).visible,
                        s.style(i).opacity,
                        s.style(i).color,
                        s.style(i).layout.overflow
                    );
                }
            }
            for l in s.warnings().lines() {
                eprintln!("engine:   {l}");
            }
        }
        s
    }

    fn eng_restyle(&mut self, w: Which) {
        let stats = self.eng.stats;
        let (h, cache) = self.eng.host(w);
        let Some(h) = h else { return };
        let t0 = Instant::now();
        let r = h.scene.update(h.it, Instant::now(), &mut |text, st, max| {
            cache.measure(text, st, max, &mut shape)
        });
        if stats {
            eprintln!("engine: restyle {r:?} in {} us", t0.elapsed().as_micros());
        }
        if r.is_err() {
            self.eng.dirty = true;
            let _ = self.eng_sync(false);
        }
    }

    /// An event of one of the engine's widgets.
    pub(super) fn eng_event(&mut self, w: Which, e: StyledEvent) -> Task<Message> {
        match e {
            StyledEvent::Resize(s) => {
                let (h, cache) = self.eng.host(w);
                let mut resized = false;
                if let Some(h) = h
                    && h.scene.viewport != (s.width, s.height)
                {
                    h.scene.resize((s.width, s.height), &mut |t, st, m| {
                        cache.measure(t, st, m, &mut shape)
                    });
                    h.it = h.scene.interaction;
                    resized = true;
                }
                if resized && w == Which::Page {
                    return self.eng_page_scrolled();
                }
                Task::none()
            }
            StyledEvent::Hover(n) => {
                let (h, _) = self.eng.host(w);
                let Some(h) = h else {
                    return Task::none();
                };
                if h.it.hover == n {
                    return Task::none();
                }
                h.it.hover = n;
                // The pointer on a card moves the keyboard focus there (as the hand-written cells do).
                let cell = match w {
                    // Row 0 is the header's links: hovering one highlights it (`:hover`) but does not park the keyboard focus there, or it stays lit after the pointer leaves.
                    Which::Home => n
                        .and_then(|n| ancestor_cell(&h.tree, &h.scene, n))
                        .filter(|&(row, _)| row > 0),
                    _ => None,
                };
                let item = match w {
                    Which::Page => n.and_then(|n| h.scene.item_index(n)),
                    _ => None,
                };
                self.eng_restyle(w);
                match (w, cell, item) {
                    (Which::Home, Some((row, col)), _) => self.eng_focus(row, col),
                    (Which::Page, _, Some(i)) => self.eng_page_select(i),
                    _ => Task::none(),
                }
            }
            StyledEvent::Active(n) => {
                if let (Some(h), _) = self.eng.host(w) {
                    h.it.active = n;
                }
                self.eng_restyle(w);
                Task::none()
            }
            StyledEvent::Click(n) => {
                let (h, _) = self.eng.host(w);
                let Some(h) = h else {
                    return Task::none();
                };
                let mut at = Some(n);
                let mut chip: Option<CellAct> = None;
                while let Some(i) = at {
                    if let Some(m) = h.tree.acts.get(&i) {
                        return Task::done(m.clone());
                    }
                    let node = &h.scene.doc.nodes[i];
                    if w == Which::Page {
                        match node
                            .attrs
                            .iter()
                            .find(|(k, _)| k == "data-act")
                            .map(|(_, v)| v.as_str())
                        {
                            Some("fav") => chip = Some(CellAct::Fav),
                            Some("played") => chip = Some(CellAct::Played),
                            Some("list") => chip = Some(CellAct::List),
                            _ => {}
                        }
                        if node.virtual_item
                            && let Some(idx) = h.scene.item_index(i)
                        {
                            return Task::done(Message::Cell(
                                At::Grid(idx),
                                chip.unwrap_or(CellAct::Open),
                            ));
                        }
                    }
                    at = node.parent;
                }
                Task::none()
            }
            StyledEvent::Wheel { target, dx, dy } => {
                let (h, cache) = self.eng.host(w);
                let Some(h) = h else {
                    return Task::none();
                };
                // A plain wheel over a strip scrolls the page; shift (or a sideways gesture) scrolls the strip.
                let moved = h.scene.wheel(target, dx, dy, &mut |t, st, m| {
                    cache.measure(t, st, m, &mut shape)
                });
                h.it.hover = h.scene.interaction.hover;
                h.it.focus = h.scene.interaction.focus;
                match (moved, w) {
                    (true, Which::Home) => self.eng_scrolled(),
                    (true, Which::Page) => self.eng_page_scrolled(),
                    _ => Task::none(),
                }
            }
            StyledEvent::Nav(nav) => match (w, nav) {
                (Which::Home, Nav::Dir(d)) => self.home_key(match d {
                    Dir::Up => "up",
                    Dir::Down => "down",
                    Dir::Left => "left",
                    Dir::Right => "right",
                }),
                (Which::Home, Nav::Activate) => self.home_key("enter"),
                (Which::Home, Nav::Next) => self.eng_tab(true),
                (Which::Home, Nav::Prev) => self.eng_tab(false),
                // Every other scene hands the key to the app's own key routing: the page's selection, the open menus and the search overlay already know what each key does.
                _ => {
                    let name = match nav {
                        Nav::Dir(Dir::Up) => "up",
                        Nav::Dir(Dir::Down) => "down",
                        Nav::Dir(Dir::Left) => "left",
                        Nav::Dir(Dir::Right) => "right",
                        Nav::Activate => "enter",
                        Nav::Next | Nav::Prev => "tab",
                    };
                    // `Message::Eng` does not mark the scenes stale on its own, and a key moves the selection the trees show (the search overlay's highlighted row).
                    self.eng.dirty = true;
                    self.on_key(crate::keys::Key {
                        name: name.into(),
                        shift: nav == Nav::Prev,
                        ..Default::default()
                    })
                }
            },
            StyledEvent::Frame(now) => {
                if let (Some(h), _) = self.eng.host(w) {
                    h.scene.tick(now);
                }
                Task::none()
            }
        }
    }

    /// A picture was decoded (`Some`) or failed (`None`): the nodes that wait for it are filled in place, no scene is rebuilt. A failure changes what a card shows (its initial), which takes a rebuild.
    pub(super) fn eng_image(&mut self, key: &str, big: bool) {
        let h = match if big {
            self.heroes.get(&key.to_string())
        } else {
            self.images.get(&key.to_string())
        } {
            Some(super::Img::Ready(h)) => h.clone(),
            Some(super::Img::Failed(_)) => {
                self.eng.dirty = true;
                return;
            }
            _ => return,
        };
        let e = &mut self.eng;
        for s in [&mut e.home, &mut e.hdr, &mut e.page, &mut e.search]
            .into_iter()
            .flatten()
        {
            s.image_arrived(key, &h);
        }
    }

    /// Let go of the library grid's decoded pictures far from the rows in view: the grid keeps every card's picture otherwise, so scrolling a long library adds up. A card that comes back into range is fetched again (from the disk cache) like one never shown.
    pub(super) fn eng_trim_pics(&mut self, keep: std::ops::Range<usize>) {
        let Some(g) = self.eng.page.as_ref().and_then(|h| h.tree.grid.as_ref()) else {
            return;
        };
        let mut gone: Vec<(u32, String)> = vec![];
        {
            let mut d = g.data.borrow_mut();
            for idx in (0..d.cards.len()).filter(|i| !keep.contains(i)) {
                if let Some(c) = d.cards[idx].as_mut()
                    && let Some((key, _)) = c.key.clone()
                    && matches!(c.pic, Pic::Ready(_))
                {
                    c.pic = Pic::Loading;
                    gone.push((c.pic_id, key.clone()));
                    d.waiting.entry(key).or_default().push(idx);
                }
            }
        }
        if let Some(h) = self.eng.page.as_mut() {
            for (id, _) in &gone {
                h.tree.images.remove(id);
                h.tree.done.remove(id);
            }
        }
        for (_, key) in gone {
            self.images.remove(&key);
        }
    }

    /// The page scrolled: keep the legacy scroll fields (they drive which images load) in step.
    fn eng_scrolled(&mut self) -> Task<Message> {
        let off = self
            .eng
            .home
            .as_ref()
            .map_or(0.0, |h| h.scene.scroll.page_y);
        let vh = self.win.height;
        if let Some(h) = self.stack.first_mut().and_then(|p| p.home.as_deref_mut()) {
            (h.off, h.vh) = (off, vh);
            // Horizontal offsets of the strips.
        }
        let strips: Vec<(usize, f32)> = self
            .eng
            .home
            .as_ref()
            .map(|h| {
                h.tree
                    .strips
                    .iter()
                    .map(|(ri, n)| (*ri, h.scene.scroll.offsets.get(n).map_or(0.0, |o| o[0])))
                    .collect()
            })
            .unwrap_or_default();
        if let Some(h) = self.stack.first_mut().and_then(|p| p.home.as_deref_mut()) {
            for (ri, x) in strips {
                h.strips.insert(ri, x);
            }
        }
        self.home_wants()
    }

    /// Move the Home focus to `(row, col)` (a pointer on a card, or the keyboard).
    pub(super) fn eng_focus(&mut self, row: usize, col: usize) -> Task<Message> {
        let wants = self.hover_home(row, col);
        let hero = self
            .stack
            .last()
            .and_then(|p| p.home.as_deref())
            .and_then(|h| h.hero().map(|m| m.id.clone()));
        let changed = self.eng.home.as_ref().is_some_and(|h| h.hero != hero);
        if changed {
            // The hero follows the focused poster: a new tree.
            self.eng.dirty = true;
            let _ = self.eng_sync(false);
        } else if let Some(h) = self.eng.home.as_mut()
            && let Some(n) = h.tree.by_cell.get(&(row, col)).copied()
            && h.it.focus != Some(n)
        {
            h.it.focus = Some(n);
            self.eng_restyle(Which::Home);
        }
        wants
    }

    fn eng_tab(&mut self, forward: bool) -> Task<Message> {
        let Some(h) = self.eng.home.as_ref() else {
            return Task::none();
        };
        let next = h
            .scene
            .focus_next(h.it.focus, forward)
            .and_then(|n| h.tree.cells.get(&n).copied());
        match next {
            Some((r, c)) => self.eng_move(r, c),
            None => Task::none(),
        }
    }

    /// Keyboard on the engine's Home: arrows move by the laid-out geometry, Enter does what a click does. `None` when Home is not on the engine.
    pub(super) fn eng_key(&mut self, key: &str) -> Option<Task<Message>> {
        if !self.eng_home_active() {
            return None;
        }
        let dir = match key {
            "up" => Some(Dir::Up),
            "down" => Some(Dir::Down),
            "left" => Some(Dir::Left),
            "right" => Some(Dir::Right),
            _ => None,
        };
        let h = self.eng.home.as_ref()?;
        if let Some(d) = dir {
            let next =
                h.it.focus
                    .and_then(|f| h.scene.spatial(f, d))
                    .and_then(|n| h.tree.cells.get(&n).copied());
            return Some(match next {
                Some((r, c)) => self.eng_move(r, c),
                // Past the hero's last button: the carousel's previous or next slide.
                None => self.hero_edge(d),
            });
        }
        if key == "enter" {
            let mut at = h.it.focus;
            while let Some(i) = at {
                if let Some(m) = h.tree.acts.get(&i) {
                    return Some(Task::done(m.clone()));
                }
                at = h.scene.doc.nodes[i].parent;
            }
            // A menu link (a slot): the hand-written activation knows what it opens.
            let (row, col) = h.it.focus.and_then(|f| h.tree.cells.get(&f).copied())?;
            if row == 0 {
                let links = self.nav_links();
                return Some(self.activate_link(links.get(col).copied()));
            }
        }
        Some(Task::none())
    }

    /// Keyboard focus to `(row, col)`: scroll it into view, then follow the focus model.
    fn eng_move(&mut self, row: usize, col: usize) -> Task<Message> {
        let cache = &mut self.eng.cache;
        if let Some(h) = self.eng.home.as_mut()
            && let Some(&n) = h.tree.by_cell.get(&(row, col))
        {
            let m = &mut |t: &str, st: &nocturne_style::TextStyle, mx: Option<f32>| {
                cache.measure(t, st, mx, &mut shape)
            };
            match h.tree.bands.get(&row) {
                // A strip: the whole band into the page view, the card into the strip's view.
                Some(&band) => {
                    h.scene.reveal(band, m);
                    if let Some(&strip) = h.tree.strips.get(&row) {
                        let [x, _, w, _] = h.scene.rects[n];
                        let [sx, _, sw, _] = h.scene.rects[strip];
                        let off = h.scene.scroll.offsets.entry(strip).or_default();
                        let rel = x - sx;
                        if rel < off[0] {
                            off[0] = rel.max(0.0);
                        } else if rel + w > off[0] + sw {
                            off[0] = rel + w - sw;
                        }
                        h.scene.clamp_scroll();
                    }
                }
                None => h.scene.set_page_scroll(0.0, m),
            }
        }
        let scrolled = self.eng_scrolled();
        Task::batch([self.eng_focus(row, col), scrolled])
    }

    /// The engine's Home as the page, or `None`.
    pub(super) fn eng_home_view(&self) -> Option<Element<'_, Message>> {
        if !self.eng_home_active() {
            return None;
        }
        let h = self.eng.home.as_ref()?;
        Some(self.eng_widget(h, Which::Home))
    }

    /// The engine's library page, or `None` (the hand-written page then draws it).
    pub(super) fn eng_page_view(&self) -> Option<Element<'_, Message>> {
        if !self.eng_page_active() {
            return None;
        }
        let h = self.eng.page.as_ref()?;
        Some(self.eng_widget(h, Which::Page))
    }

    /// The engine's search overlay, or `None`.
    pub(super) fn eng_search_view(&self) -> Option<Element<'_, Message>> {
        if !self.eng.enabled || !matches!(self.phase, Phase::Ready) || self.search.is_none() {
            return None;
        }
        let h = self.eng.search.as_ref()?;
        Some(self.eng_widget(h, Which::Search))
    }

    /// The engine's header for a page other than Home, or `None`.
    pub(super) fn eng_header_view(&self) -> Option<Element<'_, Message>> {
        if !self.eng_header_active() {
            return None;
        }
        let h = self.eng.hdr.as_ref()?;
        Some(
            column![
                container(self.eng_widget(h, Which::Header)).height(t::HEADER_H),
                space().height(Length::Fill)
            ]
            .into(),
        )
    }

    fn eng_widget<'a>(&'a self, h: &'a Hosted, w: Which) -> Element<'a, Message> {
        // The header scene of another page must not take the arrows, Tab and Enter from the page below it.
        let mut s = Styled::new(&h.scene, move |e| Message::Eng(w, e))
            .keys(w != Which::Header)
            .images(&h.tree.images);
        for (i, slot) in h.tree.slots.iter().enumerate() {
            s = s.slot(i as u32 + 1, self.eng_slot(*slot));
        }
        s.into()
    }

    fn eng_slot(&self, s: Slot) -> Element<'_, Message> {
        match s {
            Slot::Back => super::header::hist_button(
                "\u{2039}",
                "Back (Alt+Left)",
                self.stack.len() > 1,
                Message::Back,
            ),
            Slot::Forward => super::header::hist_button(
                "\u{203A}",
                "Forward (Alt+Right)",
                !self.fwd.is_empty(),
                Message::Forward,
            ),
            Slot::Libraries { active, focused } => {
                let libs = self.stack.first().map_or(&[][..], |h| h.libs.items());
                self.libraries_menu(libs, active, focused)
            }
            Slot::Smart { active, focused } => self.smart_menu(active, focused),
            Slot::Filter => crate::widget::tip(
                crate::widget::value_chip(
                    &self.filter_label(),
                    true,
                    false,
                    false,
                    Message::CycleFilter,
                ),
                "Show one source or all",
            ),
            Slot::Avatar => self.avatar(),
            Slot::Mark => crate::widget::text::mark(22.0),
            Slot::Sort | Slot::Filters | Slot::View(_) => self.page_slot(s),
            Slot::SearchInput => self.search_input(),
        }
    }

    /// Does this message change what Home or the header show? Frames, ticks, the engine's own pointer events and arriving pictures (filled in place by `eng_image`) do not.
    pub(super) fn eng_message_dirties(m: &Message) -> bool {
        !matches!(
            m,
            Message::Tick(_)
                | Message::WinFocus(_)
                | Message::Pointer(_)
                | Message::Frame(_)
                | Message::Eng(..)
                | Message::Noop
                | Message::NavScrolled(..)
                | Message::Image(..)
                // The header's scan percentage marks the scene itself when it changes.
                | Message::Live(..)
                | Message::LiveExpire
        )
    }
}

/// The `(row, col)` of the focusable node at or above `n`.
fn ancestor_cell(tree: &Tree, scene: &Scene, n: Id) -> Option<(usize, usize)> {
    let mut at = Some(n);
    while let Some(i) = at {
        if let Some(rc) = tree.cells.get(&i) {
            return Some(*rc);
        }
        at = scene.doc.nodes[i].parent;
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use t::{Accent, Glass, Palette};

    /// In light mode the page turns light while a hero and a card's badges keep the dark tokens, and the sheet itself has nothing the renderer cannot read, in every look.
    #[test]
    fn pictures_stay_dark_on_a_light_page() {
        let mut doc = nocturne_style::Doc::new("page");
        let row = doc.add(0, "div.row-title");
        let hero = doc.add(0, "section.hero");
        let title = doc.add(hero, "div.hero-title");
        let card = doc.add(0, "a.card");
        let index = doc.add(card, "div.card-index");
        for glass in [Glass::On, Glass::Off] {
            for accent in Accent::ALL {
                let (light, dark) = (Palette::light(accent, glass), Palette::dark(accent, glass));
                let css = sheet_of(&light, &dark);
                let report = nocturne_style::Sheet::parse(&css).report;
                assert!(report.groups.is_empty(), "{:?}", report.groups);
                let scene = Engine::new(&css).build(
                    &doc,
                    (1280.0, 800.0),
                    Interaction::default(),
                    &nocturne_style::Builders::new(),
                    &mut |_, _, _| (10.0, 10.0),
                );
                let rgb = |n: Id| {
                    let c = scene.style(n).color;
                    [c.r, c.g, c.b]
                };
                let of = |c: iced::Color| {
                    let [r, g, b, _] = c.into_rgba8();
                    [r, g, b]
                };
                assert_eq!(rgb(row), of(light.text));
                assert_eq!(rgb(title), of(dark.text));
                assert_eq!(rgb(index), of(dark.text));
            }
        }
    }
}
