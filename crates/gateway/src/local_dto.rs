//! Local library items as Jellyfin items (plan sections 1 and 3): files opened read-only and only through the index, never by a client-supplied path.
//! The gateway opens the same `$XDG_DATA_HOME/nocturne/local/<source id>/` the app maintains; it never scans and never writes anywhere but that library's own `state.json` (resume and watched).
//!
//! The index is the app's `$XDG_DATA_HOME/nocturne/local/<source id>/`, or the directory the source names (`UpKind::Local::index`: the server's own index of a library it scanned).
//!
//! Member ids (the id map's `Member::id` for source `"local"`): `<src>:<local id>` for a file, `series:<src>:<show>`, `season:<src>:<show>:<n>`, `view:<src>:<movies|shows|music>`, `person:<src>:<photo file name>` (a cast member's downloaded picture), `cast|genre|studio:<src>:<name>` and `boxset:<src>:<name>` (the `<set>` of `.nfo` files).
use crate::idmap::{Gid, IdMap, Member, key_local};
use crate::lists::Sort;
use crate::local_people as extra;
use crate::rewrite::Aliases;
use crate::state::State;
use nocturne_core::source::SourceId;
use nocturne_local::{Kind, Library, LibraryKind, LocalId, Meta, Series, View, fold};
use serde_json::{Map, Value, json};
use std::any::Any;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::slice::from_ref;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant, SystemTime};

/// The id-map source key of every local source.
pub const SRC: &str = "local";
const TICKS: i64 = 10_000_000;

struct Loaded {
    stamp: Option<SystemTime>,
    lib: Library,
    cache: Arc<Cache>,
}

/// Every series and where each is in the list by folded show name.
type Shows = (Arc<Vec<Series>>, HashMap<String, usize>);

/// What is worth remembering about one opened library: these walk every item of it. Dropped with the library when it is reopened, or when a writer changed it (`with_lib_mut`).
#[derive(Default)]
struct Cache {
    series: OnceLock<Shows>,
    sets: OnceLock<Vec<BoxSet>>,
    /// Every season of every show, from one walk ([`nocturne_local::Library::season_rows`]).
    rows: OnceLock<Arc<HashMap<(String, u32), nocturne_local::SeasonRow>>>,
    photos: Mutex<HashMap<String, Option<PathBuf>>>,
    memo: Mutex<Memo>,
}

/// Answers built from the whole library that a request would build again: the DTOs of a list, the names in them. They hold until the library's playback state or the id aliases change (what a DTO says depends on both), and for [`MEMO_FRESH`] at most, so that the ids they mention are registered again now and then.
#[derive(Default)]
struct Memo {
    stamp: (u64, u64),
    entries: Vec<MemoEntry>,
    cost: usize,
}

struct MemoEntry {
    key: String,
    made: Instant,
    ttl: Duration,
    cost: usize,
    value: Arc<dyn Any + Send + Sync>,
}

const MEMO_FRESH: Duration = Duration::from_secs(120);
/// A list built while pictures still wait for their blur hash is out of date as soon as they have one.
const MEMO_UNFINISHED: Duration = Duration::from_secs(2);
/// DTOs (or their equivalent) kept at once, in all lists. A DTO is a few KiB: this is some 200 MiB at most.
const MEMO_COST: usize = 40_000;
const MEMO_ENTRIES: usize = 24;
/// A list shorter than this is built again each time: it is cheap, and a show's seasons would crowd out the lists that are not.
const MEMO_MIN: usize = 256;

thread_local! {
    /// The cache of the library [`with_lib`] is running on (its callers' closures only see the library).
    static CURRENT: RefCell<Option<Arc<Cache>>> = const { RefCell::new(None) };
}

fn cache() -> Arc<Cache> {
    CURRENT.with_borrow(Clone::clone).unwrap_or_default()
}

/// `build`'s answer for `key` (everything that makes it differ, besides the library and the ids it is built with), kept as described at [`Memo`]. `cost` is how much of the budget it takes; a small one is not kept.
pub(crate) fn memo<T: Any + Send + Sync>(
    lib: &Library,
    c: &Ctx,
    key: &str,
    cost: fn(&T) -> usize,
    build: impl FnOnce() -> T,
) -> Arc<T> {
    let cache = cache();
    let stamp = (lib.state_generation(), c.alias.epoch());
    let key = format!("{}|{}|{key}", c.server_id, c.src.0);
    {
        let mut m = cache.memo.lock().unwrap();
        if m.stamp != stamp {
            *m = Memo {
                stamp,
                ..Default::default()
            };
        }
        let now = Instant::now();
        m.entries.retain(|e| now.duration_since(e.made) < e.ttl);
        m.cost = m.entries.iter().map(|e| e.cost).sum();
        if let Some(v) = m
            .entries
            .iter()
            .find(|e| e.key == key)
            .and_then(|e| e.value.clone().downcast::<T>().ok())
        {
            return v;
        }
    }
    let waiting = crate::local_people::blurs_waiting();
    let v = Arc::new(build());
    let n = cost(&v);
    if !(MEMO_MIN..=MEMO_COST).contains(&n) {
        return v;
    }
    let ttl = if crate::local_people::blurs_waiting() != waiting {
        MEMO_UNFINISHED
    } else {
        MEMO_FRESH
    };
    let mut m = cache.memo.lock().unwrap();
    // The aliases moved while it was built: it may say an old id.
    if m.stamp != stamp {
        return v;
    }
    while !m.entries.is_empty() && (m.cost + n > MEMO_COST || m.entries.len() >= MEMO_ENTRIES) {
        let gone = m.entries.remove(0);
        m.cost -= gone.cost;
    }
    m.entries.push(MemoEntry {
        key,
        made: Instant::now(),
        ttl,
        cost: n,
        value: v.clone(),
    });
    m.cost += n;
    v
}

/// A movie collection: the `<set>` two or more movies name.
struct BoxSet {
    name: String,
    overview: Option<String>,
    movies: Vec<LocalId>,
}

/// A library, its cache and the ids to build with.
struct Env<'a> {
    lib: &'a Library,
    c: &'a Ctx<'a>,
    cache: Arc<Cache>,
}

impl<'a> Env<'a> {
    fn new(lib: &'a Library, c: &'a Ctx<'a>) -> Self {
        let cache = cache();
        Self { lib, c, cache }
    }

    fn show(&self, show: &str) -> Option<&Series> {
        self.cache.show(self.lib, show)
    }

    fn season(&self, show: &str, n: u32) -> Option<&nocturne_local::SeasonRow> {
        self.cache.rows(self.lib).get(&(fold(show), n))
    }
}

impl Cache {
    fn series(&self, lib: &Library) -> &Shows {
        self.series.get_or_init(|| {
            let v = lib.series_shared();
            let by = v
                .iter()
                .enumerate()
                .map(|(i, s)| (fold(&s.show), i))
                .collect();
            (v, by)
        })
    }

    fn show(&self, lib: &Library, show: &str) -> Option<&Series> {
        let (v, by) = self.series(lib);
        by.get(&fold(show)).map(|i| &v[*i])
    }

    fn rows(&self, lib: &Library) -> &HashMap<(String, u32), nocturne_local::SeasonRow> {
        self.rows.get_or_init(|| lib.season_rows_shared())
    }

    fn sets(&self, lib: &Library) -> &[BoxSet] {
        self.sets.get_or_init(|| {
            let mut by: BTreeMap<String, BoxSet> = BTreeMap::new();
            for v in lib.items(Kind::Movie) {
                let Some(col) = lib.nfo(v.id).and_then(|m| m.collection.as_ref()) else {
                    continue;
                };
                let b = by.entry(fold(&col.name)).or_insert_with(|| BoxSet {
                    name: col.name.clone(),
                    overview: None,
                    movies: vec![],
                });
                b.overview = b.overview.take().or(col.overview.clone());
                b.movies.push(v.id);
            }
            by.into_values().filter(|b| b.movies.len() > 1).collect()
        })
    }

    fn set(&self, lib: &Library, name: &str) -> Option<&BoxSet> {
        self.sets(lib).iter().find(|b| b.name == name)
    }
}

/// The opened libraries, one per local source, reopened when the app or the server rescanned (an index file's mtime changed).
#[derive(Default)]
pub struct Libs {
    open: Mutex<HashMap<u32, Arc<RwLock<Loaded>>>>,
    /// Held while a library is read from disk, so that eight requests that find it changed open it once.
    opening: Mutex<()>,
}

pub fn dir(st: &State, id: SourceId) -> PathBuf {
    let ups = st.upstreams();
    if let Some(crate::state::UpKind::Local { index: Some(d), .. }) =
        ups.iter().find(|u| u.id == id).map(|u| &u.kind)
    {
        return d.clone();
    }
    st.paths
        .data
        .parent()
        .unwrap_or(&st.paths.data)
        .join("local")
        .join(id.0.to_string())
}

/// The opened library of `id`, reopened when a file of it changed. `None` when it cannot be opened.
fn slot(st: &State, id: SourceId) -> Option<Arc<RwLock<Loaded>>> {
    let d = dir(st, id);
    // Details and artwork land in online.json after the scan saved the index: either file changing reopens it.
    let stamp = ["index.json", "online.json", "overrides.json", "thumbs.json"]
        .iter()
        .filter_map(|f| std::fs::metadata(d.join(f)).and_then(|m| m.modified()).ok())
        .max();
    let libs = st.ext::<Libs>();
    let current = || {
        let s = libs.open.lock().unwrap().get(&id.0).cloned()?;
        let same = s.read().unwrap().stamp == stamp;
        same.then_some(s)
    };
    if let Some(s) = current() {
        return Some(s);
    }
    let _one_at_a_time = libs.opening.lock().unwrap();
    if let Some(s) = current() {
        return Some(s);
    }
    let lib = Library::open(&d).ok()?;
    let s = Arc::new(RwLock::new(Loaded {
        stamp,
        lib,
        cache: Arc::default(),
    }));
    libs.open.lock().unwrap().insert(id.0, s.clone());
    Some(s)
}

/// Run `f` on the library of `id` (blocking: call from `spawn_blocking` or accept the stall for a small index). Any number of requests read one library at once. `None` when it cannot be opened.
pub fn with_lib<T>(st: &State, id: SourceId, f: impl FnOnce(&Library) -> T) -> Option<T> {
    let slot = slot(st, id)?;
    let l = slot.read().unwrap();
    CURRENT.set(Some(l.cache.clone()));
    let r = f(&l.lib);
    CURRENT.set(None);
    Some(r)
}

/// [`with_lib`] for what writes (resume points and watched marks), one at a time.
pub fn with_lib_mut<T>(st: &State, id: SourceId, f: impl FnOnce(&mut Library) -> T) -> Option<T> {
    let slot = slot(st, id)?;
    let mut l = slot.write().unwrap();
    let before = l.lib.generation();
    CURRENT.set(Some(l.cache.clone()));
    let r = f(&mut l.lib);
    CURRENT.set(None);
    if l.lib.generation() != before {
        l.cache = Arc::default();
    }
    Some(r)
}

pub fn item_id(src: SourceId, lid: LocalId) -> String {
    format!("{}:{}", src.0, lid.0)
}

/// `<src>:<local id>`.
pub fn parse_item(s: &str) -> Option<(SourceId, LocalId)> {
    let (a, b) = s.split_once(':')?;
    Some((SourceId(a.parse().ok()?), LocalId(b.parse().ok()?)))
}

pub enum Target {
    File(SourceId, LocalId),
    Series(SourceId, String),
    Season(SourceId, String, u32),
    View(SourceId, LibraryKind),
    /// A cast member's photo (a file name in the index's `online-art/`).
    Person(SourceId, String),
    /// A cast or crew member, genre or studio: the DTO type and the name.
    Name(SourceId, &'static str, String),
    /// A movie collection by name.
    BoxSet(SourceId, String),
}

pub fn src_of(t: &Target) -> SourceId {
    match t {
        Target::File(s, _)
        | Target::Series(s, _)
        | Target::Season(s, ..)
        | Target::View(s, _)
        | Target::Person(s, _)
        | Target::Name(s, ..)
        | Target::BoxSet(s, _) => *s,
    }
}

pub fn parse_member(s: &str) -> Option<Target> {
    if let Some(r) = s.strip_prefix("series:") {
        let (a, show) = r.split_once(':')?;
        return Some(Target::Series(SourceId(a.parse().ok()?), show.into()));
    }
    if let Some(r) = s.strip_prefix("season:") {
        let (a, r) = r.split_once(':')?;
        let (show, n) = r.rsplit_once(':')?;
        return Some(Target::Season(
            SourceId(a.parse().ok()?),
            show.into(),
            n.parse().ok()?,
        ));
    }
    if let Some(r) = s.strip_prefix("person:") {
        let (a, name) = r.split_once(':')?;
        return Some(Target::Person(SourceId(a.parse().ok()?), name.into()));
    }
    if let Some(r) = s.strip_prefix("boxset:") {
        let (a, name) = r.split_once(':')?;
        return Some(Target::BoxSet(SourceId(a.parse().ok()?), name.into()));
    }
    for (p, kind) in [
        ("cast:", "Person"),
        ("genre:", "Genre"),
        ("studio:", "Studio"),
        ("artist:", "MusicArtist"),
    ] {
        if let Some(r) = s.strip_prefix(p) {
            let (a, name) = r.split_once(':')?;
            return Some(Target::Name(SourceId(a.parse().ok()?), kind, name.into()));
        }
    }
    if let Some(r) = s.strip_prefix("view:") {
        let (a, k) = r.split_once(':')?;
        let k = match k {
            "movies" => LibraryKind::Movies,
            "shows" => LibraryKind::Shows,
            "music" => LibraryKind::Music,
            _ => return None,
        };
        return Some(Target::View(SourceId(a.parse().ok()?), k));
    }
    parse_item(s).map(|(a, b)| Target::File(a, b))
}

pub struct Ctx<'a> {
    pub ids: &'a IdMap,
    pub alias: &'a Aliases,
    pub server_id: &'a str,
    pub src: SourceId,
}

impl Ctx<'_> {
    /// The gateway id of a local thing (aliased to the merged id once a group has been merged).
    pub(crate) fn gid(&self, member: &str) -> Gid {
        let g = self.ids.register(
            &key_local(member),
            &[Member {
                source: SRC.into(),
                id: member.into(),
            }],
        );
        self.alias.get(g)
    }
}

fn iso(unix: u64) -> String {
    crate::auth::iso(unix)
}

fn ids_json(p: &nocturne_local::ProviderIds) -> Value {
    let mut m = Map::new();
    for (k, v) in [("Imdb", &p.imdb), ("Tmdb", &p.tmdb), ("Tvdb", &p.tvdb)] {
        if let Some(v) = v {
            m.insert(k.into(), v.clone().into());
        }
    }
    Value::Object(m)
}

fn base(c: &Ctx, member: &str, name: &str, kind: &str) -> Map<String, Value> {
    let mut m = Map::new();
    m.insert("Name".into(), name.into());
    m.insert("SortName".into(), fold(name).into());
    m.insert("Id".into(), member.into());
    m.insert("ServerId".into(), c.server_id.into());
    m.insert("Type".into(), kind.into());
    m.insert("LocationType".into(), "FileSystem".into());
    m.insert("MediaType".into(), "Unknown".into());
    m.insert("PlayAccess".into(), "Full".into());
    // Media is never deleted through the gateway.
    m.insert("CanDelete".into(), false.into());
    m.insert("CanDownload".into(), false.into());
    m.insert("ImageTags".into(), json!({}));
    m.insert("BackdropImageTags".into(), json!([]));
    m
}

/// The fields that come from the `.nfo` alone (lists are empty, never missing).
fn meta_fields(m: &mut Map<String, Value>, meta: &Meta, c: &Ctx) {
    if let Some(t) = &meta.original_title {
        m.insert("OriginalTitle".into(), t.clone().into());
    }
    if let Some(t) = &meta.sort_title {
        m.insert("SortName".into(), fold(t).into());
        m.insert("ForcedSortName".into(), t.clone().into());
    }
    if let Some(t) = &meta.outline {
        m.insert("ShortOverview".into(), t.clone().into());
    }
    if let Some(r) = meta.critic_rating {
        m.insert("CriticRating".into(), r.into());
    }
    let first = if m["Type"] == "Episode" {
        meta.aired.as_ref().or(meta.premiered.as_ref())
    } else {
        meta.premiered.as_ref().or(meta.aired.as_ref())
    };
    if let Some(d) = first.and_then(|d| extra::date(d)) {
        let year = d[..4].parse::<u16>().ok();
        m.entry("ProductionYear").or_insert(year.into());
        m.insert("PremiereDate".into(), d.into());
    }
    m.insert("Taglines".into(), json!(Vec::from_iter(&meta.tagline)));
    m.insert("Tags".into(), json!(meta.tags));
    let studios = extra::studios(meta);
    m.insert("Studios".into(), extra::pairs(c, "studio", &studios));
}

fn genres(m: &mut Map<String, Value>, c: &Ctx, g: &[String]) {
    m.insert("Genres".into(), json!(g));
    m.insert("GenreItems".into(), extra::pairs(c, "genre", g));
}

/// Changes when anything shown about the item does; the watched state and what only a detail answer has are not part of it.
fn etag(m: &mut Map<String, Value>, more: &dyn std::fmt::Debug) {
    let t = Gid::of(&format!("{}{more:?}", json!(m)));
    m.insert("Etag".into(), t.to_string().into());
}

/// The pictures an episode or season borrows from its show.
fn parent_art(m: &mut Map<String, Value>, s: &Series, series_id: &str) {
    if let Some(p) = &s.art.poster {
        m.insert("SeriesPrimaryImageTag".into(), tag(p).into());
        if m["ImageTags"].get("Primary").is_none() {
            m.insert("ParentPrimaryImageItemId".into(), series_id.into());
            m.insert("ParentPrimaryImageTag".into(), tag(p).into());
        }
    }
    if let Some(p) = &s.art.backdrop {
        // The show's Thumb is its backdrop (`image_path`).
        m.insert("SeriesThumbImageTag".into(), tag(p).into());
        m.insert("ParentThumbItemId".into(), series_id.into());
        m.insert("ParentThumbImageTag".into(), tag(p).into());
        if m["BackdropImageTags"].as_array().is_none_or(Vec::is_empty) {
            m.insert("ParentBackdropItemId".into(), series_id.into());
            m.insert("ParentBackdropImageTags".into(), json!([tag(p)]));
        }
    }
    if let Some(p) = &s.art.logo {
        m.insert("ParentLogoItemId".into(), series_id.into());
        m.insert("ParentLogoImageTag".into(), tag(p).into());
    }
}

/// Blur hashes of the item's own pictures, then of the show's it borrows.
fn blur(m: &mut Map<String, Value>, arts: &[&nocturne_local::Art], check: bool) {
    let mut pics = vec![];
    for a in arts {
        for (kind, p) in [("Primary", &a.poster), ("Backdrop", &a.backdrop)] {
            if let Some(p) = p {
                pics.push((kind, tag(p), p.as_path()));
            }
        }
    }
    extra::blur_fields(m, &pics, check);
}

fn season_name(n: u32) -> String {
    if n == 0 {
        "Specials".into()
    } else {
        format!("Season {n}")
    }
}

/// The `ImageTags` value of a picture: the file's name for one the server cut from the video (it changes when the file is cut again), else a constant.
pub(crate) fn tag(p: &Path) -> String {
    match (p.parent().and_then(|d| d.file_name()), p.file_stem()) {
        (Some(d), Some(f)) if d == nocturne_local::thumbs::DIR => f.to_string_lossy().into_owned(),
        _ => "local".into(),
    }
}

fn art(m: &mut Map<String, Value>, a: &nocturne_local::Art) {
    let mut tags = Map::new();
    if let Some(p) = &a.poster {
        tags.insert("Primary".into(), tag(p).into());
    }
    for (name, p) in [
        ("Thumb", a.wide()),
        ("Banner", a.banner.as_ref()),
        ("Logo", a.logo.as_ref()),
        ("Art", a.clearart.as_ref()),
        ("Disc", a.disc.as_ref()),
    ] {
        if let Some(p) = p {
            tags.insert(name.into(), tag(p).into());
        }
    }
    m.insert("ImageTags".into(), Value::Object(tags));
    if let Some(p) = &a.backdrop {
        m.insert("BackdropImageTags".into(), json!([tag(p)]));
    }
}

/// The `ImageTags.Primary` value of an item the server draws a placeholder poster for ([`crate::images::placeholder_svg`]); the NOCTURNE app draws its own instead of fetching it.
pub const PLACEHOLDER_TAG: &str = "placeholder";

fn placeholder_if_bare(m: &mut Map<String, Value>, has_poster: bool) {
    if !has_poster {
        m["ImageTags"] = json!({"Primary": PLACEHOLDER_TAG});
    }
}

/// The display name behind a member id (for its placeholder poster); only things that have posters.
pub fn poster_title(lib: &Library, member: &str) -> Option<String> {
    match parse_member(member)? {
        Target::File(_, lid) => lib
            .view(lid)
            .filter(|v| v.kind == Kind::Movie)
            .map(|v| v.title),
        Target::Series(_, show) => cache().show(lib, &show).map(|s| s.name.clone()),
        Target::Season(_, show, n) => Some(if n == 0 {
            format!("{show} Specials")
        } else {
            format!("{show} Season {n}")
        }),
        Target::BoxSet(_, name) => Some(name),
        _ => None,
    }
}

/// A file: movie, episode or track. `full` adds the media source (needs a `stat` of the file).
fn file_dto(e: &Env, v: &View, full: bool) -> Value {
    let (lib, c) = (e.lib, e.c);
    let no_nfo = Meta::default();
    let nfo = lib.nfo(v.id).unwrap_or(&no_nfo);
    let member = item_id(c.src, v.id);
    let kind = match (v.extra, v.kind) {
        (Some(nocturne_local::ExtraKind::Trailer), _) => "Trailer",
        (Some(nocturne_local::ExtraKind::ThemeSong), _) => "Audio",
        (Some(_), _) => "Video",
        (None, Kind::Movie) => "Movie",
        (None, Kind::Episode) => "Episode",
        _ => "Audio",
    };
    let mut m = base(c, &member, &v.title, kind);
    if let Some(x) = v.extra {
        m.insert("ExtraType".into(), x.as_str().into());
    }
    m.insert(
        "MediaType".into(),
        if v.media == nocturne_local::Media::Audio {
            "Audio"
        } else {
            "Video"
        }
        .into(),
    );
    m.insert("IsFolder".into(), false.into());
    // Until `extra::apply_download_policy` sees the account.
    m.insert("CanDownload".into(), true.into());
    if let Some(y) = v.year {
        m.insert("ProductionYear".into(), y.into());
    }
    if let Some(p) = &v.plot {
        m.insert("Overview".into(), p.clone().into());
    }
    if let Some(r) = v.rating {
        m.insert("CommunityRating".into(), r.into());
    }
    if let Some(r) = &v.official_rating {
        m.insert("OfficialRating".into(), r.clone().into());
    }
    let probe = lib.probe_of(v.id);
    let exact = probe.and_then(|p| p.runtime_secs).filter(|s| *s > 0.0);
    if let Some(t) = exact
        .map(ticks)
        .or(v.runtime_min.map(|r| i64::from(r) * 60 * TICKS))
    {
        m.insert("RunTimeTicks".into(), t.into());
    }
    genres(&mut m, c, &v.genres);
    m.insert("ProviderIds".into(), ids_json(&v.ids));
    if let Some(i) = nfo.extra_ids.get("tvmaze") {
        m["ProviderIds"]["TvMaze"] = i.clone().into();
    }
    meta_fields(&mut m, nfo, c);
    if let Some(d) = v.aired.as_deref().and_then(extra::date) {
        m.entry("PremiereDate").or_insert(d.into());
    }
    m.insert("DateCreated".into(), iso(v.added).into());
    art(&mut m, &v.art);
    if v.kind == Kind::Movie {
        placeholder_if_bare(&mut m, v.art.poster.is_some());
    }
    let mut show_art = None;
    if let (Kind::Episode, Some(show)) = (v.kind, &v.show) {
        let sm = format!("series:{}:{show}", c.src.0);
        m.insert("SeriesName".into(), show.clone().into());
        let sid = c.gid(&sm).to_string();
        m.insert("SeriesId".into(), sid.clone().into());
        if let Some(s) = e.show(show) {
            inherit_tags(&mut m, s);
            parent_art(&mut m, s, &sid);
            show_art = Some(&s.art);
            if let Some(n) = s
                .meta
                .as_ref()
                .and_then(|m| extra::studios(m).into_iter().next())
            {
                m.insert("SeriesStudio".into(), n.into());
            }
        }
        if let Some(s) = v.season {
            m.insert("SeasonName".into(), season_name(s).into());
            m.insert("ParentIndexNumber".into(), s.into());
            let seasonm = format!("season:{}:{show}:{s}", c.src.0);
            m.insert("SeasonId".into(), c.gid(&seasonm).to_string().into());
            m.insert("ParentId".into(), c.gid(&seasonm).to_string().into());
        }
        if let Some(n) = v.episode {
            m.insert("IndexNumber".into(), n.into());
            // A season's episodes sort by number, not by title.
            if nfo.sort_title.is_none() {
                let sort = format!("{:04} - {n:04} - {}", v.season.unwrap_or(0), fold(&v.title));
                m.insert("SortName".into(), sort.into());
            }
        }
        if let Some(n) = v.episode_end {
            m.insert("IndexNumberEnd".into(), n.into());
        }
        if v.season == Some(0) {
            if let Some(n) = nfo.display_season {
                m.insert("AirsBeforeSeasonNumber".into(), n.into());
            }
            if let Some(n) = nfo.display_episode {
                m.insert("AirsBeforeEpisodeNumber".into(), n.into());
            }
        }
    }
    if v.kind == Kind::Track {
        if let Some(a) = &v.album {
            m.insert("Album".into(), a.clone().into());
        }
        if let Some(a) = &v.artist {
            m.insert("Artists".into(), json!([a]));
            m.insert("ArtistItems".into(), extra::pairs(c, "artist", from_ref(a)));
            m.insert("AlbumArtist".into(), a.clone().into());
            m.insert(
                "AlbumArtists".into(),
                extra::pairs(c, "artist", from_ref(a)),
            );
        }
        if let Some(t) = v.track {
            m.insert("IndexNumber".into(), t.into());
        }
    }
    if v.media == nocturne_local::Media::Video {
        m.insert("VideoType".into(), "VideoFile".into());
    }
    etag(
        &mut m,
        &(&nfo.cast, &nfo.directors, &nfo.writers, &v.people),
    );
    // An episode's cast is in its detail answer only: a list of every episode would carry the same people thousands of times.
    if full || v.kind != Kind::Episode {
        let people = extra::people(c, &v.people, nfo, &e.cache.photos, full);
        m.insert("People".into(), people);
    }
    let mut arts = vec![&v.art];
    arts.extend(show_art);
    blur(&mut m, &arts, full);
    let mut tracks = streams(probe);
    let st = lib.state(v.id);
    let mut ud = json!({
        "PlaybackPositionTicks": st.resume_secs as i64 * TICKS,
        "PlayCount": u8::from(st.played),
        "IsFavorite": false,
        "Played": st.played,
        "Key": member,
    });
    if st.last_played > 0 {
        ud["LastPlayedDate"] = iso(st.last_played).into();
    }
    m.insert("UserData".into(), ud);
    if full {
        let ext = v
            .path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let size = std::fs::metadata(&v.path).map_or(0, |m| m.len());
        let mut s = json!({
            "Id": member, "Protocol": "File", "Container": ext, "Size": size, "Name": v.title,
            "IsRemote": false, "Type": "Default", "ReadAtNativeFramerate": false,
            "SupportsDirectPlay": true, "SupportsDirectStream": true, "SupportsTranscoding": false,
            "MediaAttachments": [], "Formats": [], "RequiredHttpHeaders": {},
        });
        // The tracks, for the audio and subtitle pickers of the detail page (PlaybackInfo decides how it plays).
        if let Some(md) = crate::transcode::local_media(&v.path, lib.subtitles(v.id)) {
            tracks = crate::transcode::streams_json(&md);
            if md.duration > 0.0 {
                m.insert("RunTimeTicks".into(), ticks(md.duration).into());
            }
            // Direct play only (product decision): never offered, whatever tools are installed.
            s["SupportsTranscoding"] = false.into();
            if md.bitrate > 0 {
                s["Bitrate"] = md.bitrate.into();
            }
        }
        if let Some(r) = m.get("RunTimeTicks") {
            s["RunTimeTicks"] = r.clone();
        }
        s["MediaStreams"] = json!(tracks);
        m.insert("MediaStreams".into(), json!(tracks));
        m.insert("MediaSources".into(), json!([s]));
        m.insert("Container".into(), ext.into());
        version_sources(&mut m, lib, v);
        if v.extra.is_none() && matches!(v.kind, Kind::Movie | Kind::Episode) {
            use nocturne_local::ExtraKind as X;
            let ex = lib.extras(v.id);
            let trailers = ex.iter().filter(|x| x.kind == X::Trailer).count();
            let features = ex
                .iter()
                .filter(|x| !matches!(x.kind, X::Trailer | X::ThemeSong | X::ThemeVideo))
                .count();
            m.insert("LocalTrailerCount".into(), trailers.into());
            m.insert("SpecialFeatureCount".into(), features.into());
        }
        // An episode's ids may be the show's (from the folder name), so its links come from its own nfo only.
        let ids = if v.kind == Kind::Episode {
            &nfo.ids
        } else {
            &v.ids
        };
        let maze = nfo.extra_ids.get("tvmaze");
        m.insert("ExternalUrls".into(), extra::external_urls(kind, ids, maze));
        chapters_and_trickplay(&mut m, lib, v, &member);
    }
    if v.media == nocturne_local::Media::Video {
        track_fields(&mut m, &tracks, full);
    }
    Value::Object(m)
}

/// The other versions of a title as media sources next to its own (which stays first), each named by what tells it apart, and the parts of a title in several files. `RunTimeTicks` stays the length of the first part, because that is the file the item's stream is (seeking and "watched" go by it); the length of all parts is `CumulativeRunTimeTicks`.
fn version_sources(m: &mut Map<String, Value>, lib: &Library, v: &View) {
    let versions = lib.versions(v.id);
    let Some(own) = versions.first() else { return };
    if own.parts.len() > 1 {
        m.insert("PartCount".into(), own.parts.len().into());
        let secs: Option<Vec<f64>> = own
            .parts
            .iter()
            .map(|p| lib.probe_of(*p)?.runtime_secs)
            .collect();
        if let Some(s) = secs {
            let all = ticks(s.iter().sum());
            m.insert("CumulativeRunTimeTicks".into(), all.into());
        }
    }
    if versions.len() < 2 {
        return;
    }
    let src = m["Id"].as_str().and_then(parse_item).map(|(s, _)| s);
    let (Some(src), Some(list)) = (src, m["MediaSources"].as_array().cloned()) else {
        return;
    };
    let mut list = list;
    for (i, ver) in versions.iter().enumerate() {
        if i > 0 {
            let Some(f) = lib.view(ver.id) else { continue };
            let ext = f.path.extension().and_then(|e| e.to_str()).unwrap_or("");
            let size = std::fs::metadata(&f.path).map_or(0, |m| m.len());
            let probe = lib.probe_of(ver.id);
            let mut s = json!({
                "Id": item_id(src, ver.id), "Protocol": "File", "Container": ext.to_ascii_lowercase(), "Size": size, "Name": v.title,
                "IsRemote": false, "Type": "Default", "ReadAtNativeFramerate": false,
                "SupportsDirectPlay": true, "SupportsDirectStream": true, "SupportsTranscoding": false,
                "MediaAttachments": [], "Formats": [], "RequiredHttpHeaders": {}, "MediaStreams": streams(probe),
            });
            if let Some(t) = probe.and_then(|p| p.runtime_secs).filter(|t| *t > 0.0) {
                s["RunTimeTicks"] = ticks(t).into();
            }
            if let Some(md) = crate::transcode::local_media(&f.path, lib.subtitles(ver.id)) {
                s["MediaStreams"] = json!(crate::transcode::streams_json(&md));
                if md.duration > 0.0 {
                    s["RunTimeTicks"] = ticks(md.duration).into();
                }
                if md.bitrate > 0 {
                    s["Bitrate"] = md.bitrate.into();
                }
            }
            list.push(s);
        }
        if let (Some(n), Some(s)) = (&ver.name, list.last_mut()) {
            s["Name"] = n.clone().into();
        }
    }
    m.insert("MediaSources".into(), list.into());
}

fn ticks(secs: f64) -> i64 {
    (secs * TICKS as f64) as i64
}

/// `Chapters` (names, starts and, where the server cut one, a picture) and the `Trickplay` manifest of the finished sheet sets.
fn chapters_and_trickplay(m: &mut Map<String, Value>, lib: &Library, v: &View, member: &str) {
    let chapters = lib.probe_of(v.id).and_then(|p| p.chapters.as_ref());
    if let Some(cs) = chapters.filter(|c| !c.is_empty()) {
        let list: Vec<Value> = cs
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let mut o = json!({
                    "Name": c.title,
                    "StartPositionTicks": (c.start_secs * TICKS as f64) as i64,
                    "ImageDateModified": iso(v.added),
                });
                let stamp = lib.chapter_image(v.id, i).and_then(|p| {
                    let t = std::fs::metadata(p).and_then(|m| m.modified()).ok()?;
                    t.duration_since(std::time::UNIX_EPOCH)
                        .ok()
                        .map(|d| d.as_secs())
                });
                if let Some(t) = stamp {
                    o["ImageTag"] = format!("{t:x}").into();
                    o["ImageDateModified"] = iso(t).into();
                }
                o
            })
            .collect();
        m.insert("Chapters".into(), list.into());
    } else {
        // Strict clients decode the key: an item without chapter data has an empty list.
        m.insert("Chapters".into(), json!([]));
    }
    let sets = lib.trickplay_sets(v.id);
    if !sets.is_empty() {
        let by_width: Map<String, Value> = sets
            .iter()
            .map(|(w, i)| {
                (
                    w.to_string(),
                    json!({
                        "Width": i.width, "Height": i.height, "TileWidth": i.tile_width,
                        "TileHeight": i.tile_height, "ThumbnailCount": i.thumbnail_count,
                        "Interval": i.interval, "Bandwidth": i.bandwidth,
                    }),
                )
            })
            .collect();
        m.insert("Trickplay".into(), json!({ member: by_width }));
    }
}

/// Size, shape and subtitles from the tracks. `sure`: the tracks include sidecar files, so "no subtitles" is known.
fn track_fields(m: &mut Map<String, Value>, tracks: &[Value], sure: bool) {
    if let Some(v) = tracks.iter().find(|t| t["Type"] == "Video") {
        for k in ["Width", "Height", "AspectRatio"] {
            if let Some(x) = v.get(k) {
                m.insert(k.into(), x.clone());
            }
        }
        let n = |k: &str| v[k].as_u64().unwrap_or(0);
        m.insert(
            "IsHD".into(),
            (n("Height") >= 720 || n("Width") >= 1280).into(),
        );
    }
    let subs = tracks.iter().any(|t| t["Type"] == "Subtitle");
    if subs || sure {
        m.insert("HasSubtitles".into(), subs.into());
    }
}

/// Jellyfin `MediaStreams` from the index's ffprobe result (empty when the file was never probed).
fn streams(p: Option<&nocturne_local::Probe>) -> Vec<Value> {
    let Some(p) = p else { return vec![] };
    p.streams
        .iter()
        .enumerate()
        .filter_map(|(i, s)| {
            let kind = match s.kind.as_str() {
                "video" => "Video",
                "audio" => "Audio",
                "subtitle" => "Subtitle",
                _ => return None,
            };
            let mut v = json!({"Index": i, "Type": kind, "IsExternal": false, "IsDefault": false});
            for (k, x) in [
                ("Codec", s.codec.clone().map(Value::from)),
                ("Language", s.language.clone().map(Value::from)),
                ("Width", s.width.map(Value::from)),
                ("Height", s.height.map(Value::from)),
                ("Channels", s.channels.map(Value::from)),
            ] {
                if let Some(x) = x {
                    v[k] = x;
                }
            }
            Some(v)
        })
        .collect()
}

/// The show's `.nfo` tags on a season or episode, for `policy::allowed` only (a blocked show hides its episodes too); `items::finish` removes the field before a client sees it.
fn inherit_tags(m: &mut Map<String, Value>, s: &Series) {
    if let Some(meta) = s.meta.as_ref().filter(|m| !m.tags.is_empty()) {
        m.insert("_SeriesTags".into(), json!(meta.tags));
    }
}

/// A show. `full`: the whole cast.
fn series_dto(e: &Env, s: &Series, full: bool) -> Value {
    let c = e.c;
    let no_nfo = Meta::default();
    let nfo = s.meta.as_ref().unwrap_or(&no_nfo);
    let member = format!("series:{}:{}", c.src.0, s.show);
    let mut m = base(c, &member, &s.name, "Series");
    m.insert("IsFolder".into(), true.into());
    if let Some(y) = s.year {
        m.insert("ProductionYear".into(), y.into());
    }
    if let Some(p) = &s.plot {
        m.insert("Overview".into(), p.clone().into());
    }
    if let Some(r) = s.rating {
        m.insert("CommunityRating".into(), r.into());
    }
    if let Some(r) = &s.official_rating {
        m.insert("OfficialRating".into(), r.clone().into());
    }
    genres(&mut m, c, &s.genres);
    m.insert("ProviderIds".into(), ids_json(&s.ids));
    let maze = nfo.extra_ids.get("tvmaze");
    if let Some(i) = maze {
        m["ProviderIds"]["TvMaze"] = i.clone().into();
    }
    meta_fields(&mut m, nfo, c);
    // The newest episode, as for a folder that changes when something is added.
    let newest = s.seasons.iter().filter_map(|n| e.season(&s.show, *n));
    if let Some(a) = newest.map(|r| r.added).max().filter(|a| *a > 0) {
        m.insert("DateCreated".into(), iso(a).into());
    }
    if let Some(d) = nfo.end_date.as_deref().and_then(extra::date) {
        m.insert("EndDate".into(), d.into());
    }
    if let Some(t) = nfo.status.as_deref().and_then(status) {
        m.insert("Status".into(), t.into());
    }
    let urls = extra::external_urls("Series", &s.ids, maze);
    m.insert("ExternalUrls".into(), urls);
    m.insert("ChildCount".into(), s.seasons.len().into());
    m.insert("RecursiveItemCount".into(), s.episodes.into());
    m.insert(
        "UserData".into(),
        json!({"PlaybackPositionTicks": 0, "PlayCount": 0, "IsFavorite": false, "Played": false, "Key": member}),
    );
    art(&mut m, &s.art);
    placeholder_if_bare(&mut m, s.art.poster.is_some());
    etag(
        &mut m,
        &(&nfo.cast, &nfo.directors, &nfo.writers, &s.people),
    );
    let people = extra::people(c, &s.people, nfo, &e.cache.photos, full);
    m.insert("People".into(), people);
    blur(&mut m, &[&s.art], full);
    Value::Object(m)
}

/// Jellyfin `SeriesStatus` from the word in the nfo.
fn status(s: &str) -> Option<&'static str> {
    let s = s.to_ascii_lowercase();
    if s.contains("ended") || s.contains("cancel") {
        Some("Ended")
    } else if s.contains("continuing") || s.contains("returning") {
        Some("Continuing")
    } else {
        None
    }
}

fn boxset_dto(e: &Env, b: &BoxSet) -> Value {
    let member = format!("boxset:{}:{}", e.c.src.0, b.name);
    let mut m = base(e.c, &member, &b.name, "BoxSet");
    m.insert("IsFolder".into(), true.into());
    m.insert("ChildCount".into(), b.movies.len().into());
    m.insert("RecursiveItemCount".into(), b.movies.len().into());
    if let Some(o) = &b.overview {
        m.insert("Overview".into(), o.clone().into());
    }
    let movies: Vec<View> = b.movies.iter().filter_map(|i| e.lib.view(*i)).collect();
    // The strictest rating of its movies, so a parental limit hides the collection with them.
    let rating = movies
        .iter()
        .filter_map(|v| v.official_rating.as_ref())
        .max_by_key(|r| crate::policy::age(r));
    if let Some(r) = rating {
        m.insert("OfficialRating".into(), r.clone().into());
    }
    m.insert(
        "UserData".into(),
        json!({"PlaybackPositionTicks": 0, "PlayCount": 0, "IsFavorite": false, "Played": false, "Key": member}),
    );
    let a = set_art(e.lib, b);
    art(&mut m, &a);
    placeholder_if_bare(&mut m, a.poster.is_some());
    blur(&mut m, &[&a], false);
    Value::Object(m)
}

/// A collection shows the first poster and backdrop among its movies.
fn set_art(lib: &Library, b: &BoxSet) -> nocturne_local::Art {
    let arts: Vec<_> = b.movies.iter().filter_map(|i| lib.art(*i)).collect();
    nocturne_local::Art {
        poster: arts.iter().find_map(|a| a.poster.clone()),
        backdrop: arts.iter().find_map(|a| a.backdrop.clone()),
        ..Default::default()
    }
}

fn season_dto(e: &Env, show: &str, n: u32) -> Value {
    let c = e.c;
    let member = format!("season:{}:{show}:{n}", c.src.0);
    let row = e.season(show, n);
    let nfo = row.and_then(|r| r.meta.clone()).unwrap_or_default();
    let name = nfo.title.clone().unwrap_or_else(|| season_name(n));
    let mut m = base(c, &member, &name, "Season");
    if let Some(y) = nfo.year {
        m.insert("ProductionYear".into(), y.into());
    }
    if let Some(p) = &nfo.plot {
        m.insert("Overview".into(), p.clone().into());
    }
    if let Some(r) = &nfo.official_rating {
        m.insert("OfficialRating".into(), r.clone().into());
    }
    meta_fields(&mut m, &nfo, c);
    if let Some(s) = e.show(show) {
        inherit_tags(&mut m, s);
    }
    // Seasons sort by number, however they are named.
    m.insert("SortName".into(), format!("{n:04}").into());
    if let Some(r) = row.filter(|r| r.added > 0) {
        m.insert("DateCreated".into(), iso(r.added).into());
    }
    m.insert("IsFolder".into(), true.into());
    m.insert("IndexNumber".into(), n.into());
    m.insert("SeriesName".into(), show.into());
    let sg = c.gid(&format!("series:{}:{show}", c.src.0));
    m.insert("SeriesId".into(), sg.to_string().into());
    m.insert("ParentId".into(), sg.to_string().into());
    m.insert("ChildCount".into(), row.map_or(0, |r| r.episodes).into());
    m.insert(
        "UserData".into(),
        json!({"PlaybackPositionTicks": 0, "PlayCount": 0, "IsFavorite": false, "Played": false, "Key": member}),
    );
    let own = nocturne_local::Art {
        poster: row.and_then(|r| r.poster.clone()),
        ..Default::default()
    };
    art(&mut m, &own);
    let mut arts = vec![&own];
    if let Some(s) = e.show(show) {
        parent_art(&mut m, s, &sg.to_string());
        arts.push(&s.art);
    }
    // A season without a poster of its own shows its show's (`SeriesPrimaryImageTag`).
    placeholder_if_bare(&mut m, arts.iter().any(|a| a.poster.is_some()));
    etag(&mut m, &());
    blur(&mut m, &arts, false);
    Value::Object(m)
}

pub fn view_kind_name(k: LibraryKind) -> Option<(&'static str, &'static str)> {
    match k {
        LibraryKind::Movies => Some(("movies", "movies")),
        LibraryKind::Shows => Some(("shows", "tvshows")),
        LibraryKind::Music => Some(("music", "music")),
        LibraryKind::Mixed => None,
    }
}

/// Which view kinds this library has files for.
pub fn view_kinds(lib: &Library) -> Vec<LibraryKind> {
    let mut v = vec![];
    for (kind, k) in [
        (Kind::Movie, LibraryKind::Movies),
        (Kind::Episode, LibraryKind::Shows),
        (Kind::Track, LibraryKind::Music),
    ] {
        if lib.has_kind(kind) {
            v.push(k);
        }
    }
    v
}

/// What a list request asks of the local library (the subset of `GET /Items` that applies to files).
#[derive(Default, Clone, Debug)]
pub struct Filter {
    /// Lowercase `IncludeItemTypes`; empty: by parent.
    pub types: Vec<String>,
    pub search: Option<String>,
    pub genres: Vec<String>,
    pub years: Vec<u16>,
    pub name_starts: Option<String>,
    pub played: Option<bool>,
    /// A `ParentId` that named a local thing: `None` = no parent given (everything), `Some(None)` = a parent that is not local (nothing).
    pub parent: Option<Option<String>>,
    /// Exactly these member ids (`Ids`), when given.
    pub ids: Option<Vec<String>>,
    pub recursive: bool,
    /// `/Items/Latest` grouping: episodes appear as their series, once, at the newest episode.
    pub group_series: bool,
    /// Every local member of the `ParentId` (one per local source it merges), for the source it belongs to.
    pub parent_alts: Vec<String>,
    pub exclude_ids: Vec<String>,
    /// Lowercase `ExcludeItemTypes`.
    pub exclude_types: Vec<String>,
    /// All of these must hold: the item has one of the names in this field. A facet with no names matches nothing (an id that is not a local name).
    pub facets: Vec<(Facet, Vec<String>)>,
    /// Names from `PersonIds` and `Person` (`Some(empty)`: ids that name nobody here, so nothing matches) and the `PersonTypes` (lowercase) they must appear as.
    pub persons: Option<Vec<String>>,
    pub person_types: Vec<String>,
    pub has_overview: Option<bool>,
    pub has_subtitles: Option<bool>,
    pub is_hd: Option<bool>,
    pub is_folder: Option<bool>,
    pub resumable: Option<bool>,
    /// `VideoTypes` and `MediaTypes`, lowercase.
    pub video_types: Vec<String>,
    pub media_types: Vec<String>,
    pub min_rating: Option<f64>,
    /// ISO prefixes: compared with the start of the item's `PremiereDate`.
    pub premiered_min: Option<String>,
    pub premiered_max: Option<String>,
    /// `NameStartsWithOrGreater` and `NameLessThan`.
    pub name_from: Option<String>,
    pub name_below: Option<String>,
}

/// A list field a filter names values of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Facet {
    Genre,
    Studio,
    Tag,
    Artist,
    Rating,
}

impl Facet {
    fn values(self, d: &Value) -> Vec<&str> {
        let strs = |k: &str| {
            d[k].as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
        };
        match self {
            Facet::Genre => strs("Genres"),
            Facet::Tag => strs("Tags"),
            Facet::Studio => d["Studios"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|x| x["Name"].as_str())
                .collect(),
            Facet::Artist => {
                let mut v = strs("Artists");
                v.extend(d["AlbumArtist"].as_str());
                v
            }
            Facet::Rating => d["OfficialRating"].as_str().into_iter().collect(),
        }
    }
}

/// Does the item credit one of `want` (folded names) as one of `types` (any when empty)?
fn credits(f: &Filter, nfo: &Meta, online: &[nocturne_local::Person]) -> bool {
    let Some(want) = &f.persons else { return true };
    let hit = |n: &str, kind: &str| {
        (f.person_types.is_empty() || f.person_types.iter().any(|t| t == kind))
            && want.iter().any(|w| fold(w) == fold(n))
    };
    nfo.cast.iter().any(|p| hit(&p.name, "actor"))
        || online.iter().any(|p| hit(&p.name, "actor"))
        || nfo.directors.iter().any(|n| hit(n, "director"))
        || nfo.writers.iter().any(|n| hit(n, "writer"))
}

/// The items of one local source matching `f`, as DTOs, unsorted.
pub fn query(lib: &Library, f: &Filter, c: &Ctx) -> Vec<Value> {
    (*query_shared(lib, f, c)).clone()
}

/// [`query`] without the copy: the same list while the library, its state and the id aliases stay as they are (see [`Memo`]).
pub fn query_shared(lib: &Library, f: &Filter, c: &Ctx) -> Arc<Vec<Value>> {
    memo(
        lib,
        c,
        &format!("{f:?}"),
        |v: &Vec<Value>| v.len(),
        || build_query(lib, f, c),
    )
}

/// The first `k` of [`query`] in the order of `sort`, and how many it finds in all. The order is kept for the next request of the same list and sort.
pub fn query_top(lib: &Library, f: &Filter, c: &Ctx, sort: &Sort, k: usize) -> (usize, Vec<Value>) {
    let all = query_shared(lib, f, c);
    let n = all.len();
    if k >= n {
        return (n, (*all).clone());
    }
    let by = |all: &[Value]| -> Vec<u32> {
        crate::lists::order_by(all, |v| v, sort)
            .into_iter()
            .map(|i| i as u32)
            .collect()
    };
    let order = match sort.canon() {
        Some(canon) => memo(
            lib,
            c,
            &format!("{f:?}|{canon}"),
            |o: &Vec<u32>| o.len() / 4,
            || by(&all),
        ),
        None => Arc::new(by(&all)),
    };
    (
        n,
        order
            .iter()
            .take(k)
            .map(|&i| all[i as usize].clone())
            .collect(),
    )
}

fn build_query(lib: &Library, f: &Filter, c: &Ctx) -> Vec<Value> {
    let e = &Env::new(lib, c);
    let mut out: Vec<Value> = vec![];
    if let Some(ids) = &f.ids {
        for i in ids {
            if let Some(d) = dto_of(e, i, false) {
                out.push(d);
            }
        }
        return filter_rest(out, f);
    }
    let (mut movies, mut shows, mut eps, mut tracks, mut seasons) =
        (false, false, false, false, false);
    let mut show_scope: Option<(String, Option<u32>)> = None;
    let mut set: Option<&BoxSet> = None;
    // Collections are listed only when asked for by type.
    let sets = matches!(
        f.parent
            .as_ref()
            .map(|p| p.as_deref().and_then(parse_member)),
        None | Some(Some(Target::View(_, LibraryKind::Movies)))
    ) && f.types.iter().any(|t| t == "boxset");
    match &f.parent {
        Some(None) => return vec![],
        Some(Some(p)) => match parse_member(p) {
            Some(Target::View(_, LibraryKind::Movies)) => movies = true,
            Some(Target::View(_, LibraryKind::Shows)) => {
                shows = true;
                eps = f.recursive;
            }
            Some(Target::View(_, LibraryKind::Music)) => tracks = true,
            Some(Target::Series(_, show)) => {
                show_scope = Some((show, None));
                seasons = true;
                eps = f.recursive;
            }
            Some(Target::Season(_, show, n)) => {
                show_scope = Some((show, Some(n)));
                eps = true;
            }
            Some(Target::BoxSet(_, name)) => {
                set = e.cache.set(lib, &name);
                movies = set.is_some();
            }
            // The children of a film or an episode are its extras.
            Some(Target::File(..)) => {
                let mut l = extras_with(e, p);
                if !f.types.is_empty() {
                    l.retain(|d| {
                        let t = d["Type"].as_str().unwrap_or("").to_lowercase();
                        f.types
                            .iter()
                            .any(|x| *x == t || (x == "video" && d["MediaType"] == "Video"))
                    });
                }
                return filter_rest(l, f);
            }
            _ => return vec![],
        },
        None => {
            movies = true;
            shows = true;
            tracks = true;
            eps = f.recursive;
        }
    }
    if !f.types.is_empty() {
        let has = |t: &str| f.types.iter().any(|x| x == t);
        movies &= has("movie");
        shows &= has("series");
        seasons &= has("season");
        tracks &= has("audio");
        eps &= has("episode");
        // An explicit type list with Recursive asks for those types anywhere below the parent.
        if has("episode") && f.recursive {
            eps = true;
        }
    }
    // Seasons of every show: asked for by type and recursively, from no parent or a shows library.
    let all_seasons = f.recursive
        && f.types.iter().any(|t| t == "season")
        && show_scope.is_none()
        && matches!(
            f.parent
                .as_ref()
                .map(|p| p.as_deref().and_then(parse_member)),
            None | Some(Some(Target::View(_, LibraryKind::Shows)))
        );
    let no_nfo = Meta::default();
    let credited = |v: &View| credits(f, lib.nfo(v.id).unwrap_or(&no_nfo), &v.people);
    if movies {
        out.extend(
            lib.items(Kind::Movie)
                .iter()
                .filter(|v| set.is_none_or(|s| s.movies.contains(&v.id)) && credited(v))
                .map(|v| file_dto(e, v, false)),
        );
    }
    if sets {
        out.extend(e.cache.sets(lib).iter().map(|b| boxset_dto(e, b)));
    }
    if shows {
        let all = &e.cache.series(lib).0;
        out.extend(
            all.iter()
                .filter(|s| credits(f, s.meta.as_ref().unwrap_or(&no_nfo), &s.people))
                .map(|s| series_dto(e, s, false)),
        );
    }
    if all_seasons && f.persons.is_none() {
        for s in e.cache.series(lib).0.iter() {
            out.extend(s.seasons.iter().map(|n| season_dto(e, &s.show, *n)));
        }
    }
    if seasons && let Some((show, _)) = &show_scope {
        let of = e.show(show).map(|s| s.seasons.clone()).unwrap_or_default();
        out.extend(of.into_iter().map(|n| season_dto(e, show, n)));
    }
    if eps {
        match &show_scope {
            Some((show, Some(n))) => out.extend(
                lib.episodes(show, *n)
                    .iter()
                    .filter(|v| credited(v))
                    .map(|v| file_dto(e, v, false)),
            ),
            Some((show, None)) => {
                for n in lib.seasons(show) {
                    out.extend(
                        lib.episodes(show, n)
                            .iter()
                            .filter(|v| credited(v))
                            .map(|v| file_dto(e, v, false)),
                    );
                }
            }
            None if f.group_series => out.extend(latest_series(e)),
            None => out.extend(
                lib.items(Kind::Episode)
                    .iter()
                    .filter(|v| credited(v))
                    .map(|v| file_dto(e, v, false)),
            ),
        }
    }
    if tracks && f.persons.is_none() {
        out.extend(lib.items(Kind::Track).iter().map(|v| file_dto(e, v, false)));
    }
    filter_rest(out, f)
}

/// One `(show, newest added, new unplayed episodes)` per show; "new" = added within [`NEW_WINDOW`] of the newest.
fn group_latest(eps: impl Iterator<Item = (String, u64, bool)>) -> Vec<(String, u64, u32)> {
    let mut all: HashMap<String, Vec<(u64, bool)>> = HashMap::new();
    for (show, added, played) in eps {
        all.entry(show).or_default().push((added, played));
    }
    all.into_iter()
        .map(|(show, v)| {
            let newest = v.iter().map(|e| e.0).max().unwrap_or(0);
            let n = v
                .iter()
                .filter(|(a, p)| !p && a + NEW_WINDOW >= newest)
                .count();
            (show, newest, n as u32)
        })
        .collect()
}

const NEW_WINDOW: u64 = 3 * 86_400;

/// The shows with new episodes as Series DTOs (`DateCreated` = newest episode, `UserData.UnplayedItemCount` = how many arrived).
fn latest_series(e: &Env) -> Vec<Value> {
    let lib = e.lib;
    // Only the episodes of the newest few days of each show can count as new: they come first.
    let shows = lib.show_added();
    let recent = shows.iter().flat_map(|(show, eps)| {
        let newest = eps.first().map_or(0, |e| e.0);
        eps.iter()
            .take_while(move |(a, _)| a + NEW_WINDOW >= newest)
            .map(|(a, id)| (show.clone(), *a, lib.state(*id).played))
    });
    let g = group_latest(recent);
    g.into_iter()
        .filter_map(|(show, added, n)| {
            let mut d = series_dto(e, e.show(&show)?, false);
            d["DateCreated"] = iso(added).into();
            d["UserData"]["UnplayedItemCount"] = n.into();
            Some(d)
        })
        .collect()
}

fn filter_rest(v: Vec<Value>, f: &Filter) -> Vec<Value> {
    let q = f.search.as_deref().map(fold);
    let facets: Vec<(Facet, Vec<String>)> = f
        .facets
        .iter()
        .map(|(k, n)| (*k, n.iter().map(|n| fold(n)).collect()))
        .collect();
    let genres: Vec<String> = f.genres.iter().map(|g| fold(g)).collect();
    let low = |l: &[String], d: &Value, k: &str| {
        l.is_empty()
            || d[k]
                .as_str()
                .is_some_and(|x| l.iter().any(|t| t.eq_ignore_ascii_case(x)))
    };
    let flag = |want: Option<bool>, got: bool| want.is_none_or(|w| w == got);
    // `PremiereDate` against a bound that may be shorter (`2020-05`).
    let date = |d: &Value, b: &Option<String>, min: bool| {
        b.as_deref().is_none_or(|b| {
            d["PremiereDate"].as_str().is_some_and(|x| {
                let x = &x[..x.len().min(b.len())];
                if min { x >= b } else { x <= b }
            })
        })
    };
    v.into_iter()
        .filter(|d| {
            let name = d["Name"].as_str().unwrap_or("");
            let folded = fold(name);
            let ud = &d["UserData"];
            q.as_ref().is_none_or(|q| {
                let hit = |k: &str| d[k].as_str().is_some_and(|s| fold(s).contains(q));
                folded.contains(q)
                    || hit("SeriesName")
                    || hit("Album")
                    || hit("OriginalTitle")
                    || d["Artists"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(Value::as_str)
                        .any(|a| fold(a).contains(q))
                    || d["People"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|p| p["Name"].as_str())
                        .any(|p| fold(p).contains(q))
            }) && f
                .name_starts
                .as_deref()
                .is_none_or(|p| folded.starts_with(&fold(p)))
                && f.name_from.as_deref().is_none_or(|p| folded >= fold(p))
                && f.name_below.as_deref().is_none_or(|p| folded < fold(p))
                && (f.years.is_empty()
                    || d["ProductionYear"]
                        .as_u64()
                        .is_some_and(|y| f.years.iter().any(|x| u64::from(*x) == y)))
                && (genres.is_empty()
                    || Facet::Genre
                        .values(d)
                        .iter()
                        .any(|g| genres.contains(&fold(g))))
                && facets
                    .iter()
                    .all(|(k, want)| k.values(d).iter().any(|x| want.contains(&fold(x))))
                && f.played
                    .is_none_or(|p| ud["Played"].as_bool().unwrap_or(false) == p)
                && flag(
                    f.resumable,
                    ud["PlaybackPositionTicks"].as_i64().unwrap_or(0) > 0,
                )
                && !f.exclude_ids.iter().any(|i| d["Id"] == i.as_str())
                && !d["Type"]
                    .as_str()
                    .is_some_and(|t| f.exclude_types.iter().any(|x| x.eq_ignore_ascii_case(t)))
                && flag(
                    f.has_overview,
                    d["Overview"].as_str().is_some_and(|o| !o.is_empty()),
                )
                && flag(f.has_subtitles, d["HasSubtitles"] == true)
                && flag(f.is_hd, d["IsHD"] == true)
                && flag(f.is_folder, d["IsFolder"] == true)
                && low(&f.video_types, d, "VideoType")
                && low(&f.media_types, d, "MediaType")
                && f.min_rating
                    .is_none_or(|m| d["CommunityRating"].as_f64().is_some_and(|r| r >= m))
                && date(d, &f.premiered_min, true)
                && date(d, &f.premiered_max, false)
        })
        .collect()
}

/// The extras of a film, an episode or a show (trailers, featurettes, theme songs, ...), typed by `ExtraType`, with the item as `ParentId`.
pub fn extras_of(lib: &Library, member: &str, c: &Ctx) -> Vec<Value> {
    extras_with(&Env::new(lib, c), member)
}

fn extras_with(e: &Env, member: &str) -> Vec<Value> {
    let list = match parse_member(member) {
        Some(Target::File(_, lid)) => e.lib.extras(lid),
        Some(Target::Series(_, show)) => e.lib.series_extras(&show),
        _ => return vec![],
    };
    let parent = e.c.gid(member).to_string();
    list.iter()
        .map(|x| {
            let mut d = file_dto(e, &x.view, false);
            d["ParentId"] = parent.clone().into();
            d
        })
        .collect()
}

/// The files after the first of a film split over several (`Videos/{id}/AdditionalParts`): items of their own that stream their own file.
pub fn parts_of(lib: &Library, member: &str, c: &Ctx) -> Vec<Value> {
    let Some(Target::File(_, lid)) = parse_member(member) else {
        return vec![];
    };
    let e = &Env::new(lib, c);
    let parts = lib
        .versions(lid)
        .into_iter()
        .next()
        .map(|v| v.parts)
        .unwrap_or_default();
    parts
        .iter()
        .skip(1)
        .filter_map(|p| lib.view(*p))
        .map(|v| file_dto(e, &v, false))
        .collect()
}

/// Probes the files that [`member_dto`] with `full` will ask about (the file and its versions), outside the library's lock: the probe is a process that can take seconds, and the DTO then finds it done.
pub fn probe_ahead(st: &State, src: SourceId, member: &str) {
    let files = with_lib(st, src, |lib| {
        let Some(Target::File(_, lid)) = parse_member(member) else {
            return vec![];
        };
        let mut ids = vec![lid];
        ids.extend(lib.versions(lid).into_iter().map(|v| v.id));
        ids.sort_unstable();
        ids.dedup();
        ids.into_iter()
            .filter_map(|id| Some((lib.view(id)?.path, lib.subtitles(id))))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    for (path, subs) in files {
        let _ = crate::transcode::local_media(&path, subs);
    }
}

/// One member id as a DTO (detail pages, `Ids`). Files carry their media source.
pub fn member_dto(lib: &Library, member: &str, c: &Ctx, full: bool) -> Option<Value> {
    dto_of(&Env::new(lib, c), member, full)
}

fn dto_of(e: &Env, member: &str, full: bool) -> Option<Value> {
    let lib = e.lib;
    match parse_member(member)? {
        Target::File(_, lid) => lib
            .view(lid)
            .filter(|v| v.extra.is_some() || !matches!(v.kind, Kind::Unmatched))
            .map(|v| file_dto(e, &v, full)),
        Target::Series(_, show) => e.show(&show).map(|s| series_dto(e, s, full)),
        Target::Season(_, show, n) => e
            .show(&show)
            .filter(|s| s.seasons.contains(&n))
            .map(|_| season_dto(e, &show, n)),
        Target::BoxSet(_, name) => e.cache.set(lib, &name).map(|b| boxset_dto(e, b)),
        // The page a client opens for an actor, genre or studio.
        Target::Name(_, kind, name) => {
            let mut m = base(e.c, member, &name, kind);
            m.insert("IsFolder".into(), (kind != "Person").into());
            if kind == "Person" && extra::photo(lib, &e.cache.photos, &name).is_some() {
                m["ImageTags"] = json!({"Primary": "local"});
            }
            Some(Value::Object(m))
        }
        Target::View(..) | Target::Person(..) => None,
    }
}

/// Resume list of one library (items partly watched, most recent first).
pub fn resume(lib: &Library, n: usize, c: &Ctx) -> Vec<Value> {
    let e = &Env::new(lib, c);
    lib.continue_watching(n)
        .iter()
        .map(|v| file_dto(e, v, false))
        .collect()
}

/// Next Up of one library: per series with a watched episode, the first unwatched one after the last watched, series watched most recently first. Specials (season 0) are not "next".
pub fn next_up(lib: &Library, n: usize, c: &Ctx) -> Vec<Value> {
    // A client asks again on every visit to Home: the answer holds until something is watched (the memo's state stamp).
    let kept = memo(
        lib,
        c,
        &format!("next|{n}"),
        |_: &Vec<Value>| MEMO_MIN,
        || build_next_up(lib, n, c),
    );
    (*kept).clone()
}

fn build_next_up(lib: &Library, n: usize, c: &Ctx) -> Vec<Value> {
    let e = &Env::new(lib, c);
    // Only a show with a watched episode can have a next one: the state map names them, so no pass over every episode.
    let mut shows: BTreeMap<String, Vec<View>> = BTreeMap::new();
    for show in lib.played_shows() {
        let key = show.to_lowercase();
        if shows.contains_key(&key) {
            continue;
        }
        let eps = lib
            .show_episodes(&show)
            .into_iter()
            .filter(|v| v.season.is_some_and(|s| s > 0))
            .filter(|v| v.show.as_deref().is_some_and(|s| s.to_lowercase() == key))
            .collect();
        shows.insert(key, eps);
    }
    let mut out: Vec<(u64, View)> = vec![];
    for mut eps in shows.into_values() {
        eps.sort_by_key(|v| (v.season, v.episode, v.id));
        let last = eps.iter().rposition(|v| lib.state(v.id).played);
        let seen = eps.iter().map(|v| lib.state(v.id).last_played).max();
        if let (Some(i), Some(t)) = (last, seen)
            && let Some(next) = eps
                .into_iter()
                .skip(i + 1)
                .find(|v| !lib.state(v.id).played)
        {
            out.push((t, next));
        }
    }
    out.sort_by_key(|(t, v)| std::cmp::Reverse((*t, v.id)));
    out.iter()
        .take(n)
        .map(|(_, v)| file_dto(e, v, false))
        .collect()
}

/// The file behind a member id, for streaming: path from the index only, never from a client.
pub fn file_path(lib: &Library, member: &str) -> Option<PathBuf> {
    let Some(Target::File(_, lid)) = parse_member(member) else {
        return None;
    };
    lib.resolve_path(lid).ok()
}

/// A local image (poster, backdrop, logo) for any member kind.
pub fn image_path(lib: &Library, member: &str, kind: &str, index: usize) -> Option<PathBuf> {
    let pick = |a: &nocturne_local::Art| match kind.to_ascii_lowercase().as_str() {
        "primary" => a.poster.clone(),
        "thumb" => a.wide().or(a.poster.as_ref()).cloned(),
        "backdrop" if index == 0 => a.backdrop.clone(),
        "logo" => a.logo.clone(),
        "banner" => a.banner.clone(),
        "art" => a.clearart.clone(),
        "disc" => a.disc.clone(),
        _ => None,
    };
    match parse_member(member)? {
        Target::File(_, lid) if kind.eq_ignore_ascii_case("chapter") => {
            lib.chapter_image(lid, index)
        }
        Target::File(_, lid) => lib.art(lid).and_then(|a| pick(&a)),
        Target::Series(_, show) => {
            let cache = cache();
            let a = &cache.show(lib, &show)?.art;
            // `ParentThumbItemId` names the show for a landscape picture.
            (kind.eq_ignore_ascii_case("thumb"))
                .then(|| a.wide().or(a.backdrop.as_ref()).cloned())
                .flatten()
                .or_else(|| pick(a))
        }
        Target::BoxSet(_, name) => pick(&set_art(lib, cache().set(lib, &name)?)),
        Target::Name(_, "Person", name) => extra::photo(lib, &cache().photos, &name)
            .filter(|_| kind.eq_ignore_ascii_case("primary")),
        Target::Season(_, show, n) => lib
            .season_poster(&show, n)
            .filter(|_| kind.eq_ignore_ascii_case("primary")),
        Target::Person(_, name) => lib
            .art_file(&name)
            .filter(|_| kind.eq_ignore_ascii_case("primary")),
        Target::View(..) | Target::Name(..) => None,
    }
}

/// Record a stop position (seconds) or a watched mark in the library's own `state.json`.
pub fn record(lib: &mut Library, member: &str, resume_secs: Option<u64>, played: Option<bool>) {
    let Some(Target::File(_, lid)) = parse_member(member) else {
        return;
    };
    if let Some(s) = resume_secs {
        let _ = lib.set_progress(lid, s);
    }
    if let Some(p) = played {
        let _ = lib.set_played(lid, p);
    }
}

/// Search hints for the search box: the first `n` hits, and whether that was all of them.
pub fn search_hints(lib: &Library, term: &str, n: usize, c: &Ctx) -> (Vec<Value>, bool) {
    let e = &Env::new(lib, c);
    let hits = lib.search_n(term, n);
    let all = hits.len() < n;
    let hints = hits
        .iter()
        .filter(|v| !matches!(v.kind, Kind::Unmatched))
        .map(|v| {
            let mut d = file_dto(e, v, false);
            d["ItemId"] = d["Id"].clone();
            d
        })
        .collect();
    (hints, all)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_ids_round_trip() {
        assert!(matches!(
            parse_member("3:42"),
            Some(Target::File(SourceId(3), LocalId(42)))
        ));
        match parse_member("series:2:The Show: Part 2") {
            Some(Target::Series(SourceId(2), s)) => assert_eq!(s, "The Show: Part 2"),
            _ => panic!(),
        }
        match parse_member("season:2:The Show: Part 2:3") {
            Some(Target::Season(SourceId(2), s, 3)) => assert_eq!(s, "The Show: Part 2"),
            _ => panic!(),
        }
        assert!(matches!(
            parse_member("view:1:shows"),
            Some(Target::View(SourceId(1), LibraryKind::Shows))
        ));
        for bad in ["", "x", "view:1:other", "a:b", "series:x:y"] {
            assert!(parse_member(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn latest_groups_episodes_by_show() {
        let day = 86_400;
        let g = group_latest(
            [
                ("A", 10 * day, false),
                ("A", 10 * day + 5, false),
                ("A", 2 * day, false), // old: not "new"
                ("A", 10 * day, true), // played
                ("B", 20 * day, false),
            ]
            .into_iter()
            .map(|(s, a, p)| (s.to_string(), a, p)),
        );
        let get = |s: &str| g.iter().find(|x| x.0 == s).cloned().unwrap();
        assert_eq!(g.len(), 2);
        assert_eq!(get("A"), ("A".into(), 10 * day + 5, 2));
        assert_eq!(get("B").2, 1);
    }

    #[test]
    fn filter_applies_search_year_genre_and_played() {
        let mk = |n: &str, y: u64, g: &str, p: bool| json!({"Name": n, "ProductionYear": y, "Genres": [g], "UserData": {"Played": p}});
        let v = vec![
            mk("Heat", 1995, "Crime", false),
            mk("Alien", 1979, "Horror", true),
            mk("Élan", 2001, "Drama", false),
        ];
        let f = |f: Filter| filter_rest(v.clone(), &f).len();
        assert_eq!(
            f(Filter {
                search: Some("hea".into()),
                ..Default::default()
            }),
            1
        );
        assert_eq!(
            f(Filter {
                search: Some("elan".into()),
                ..Default::default()
            }),
            1,
            "diacritics fold"
        );
        assert_eq!(
            f(Filter {
                years: vec![1979],
                ..Default::default()
            }),
            1
        );
        assert_eq!(
            f(Filter {
                genres: vec!["crime".into()],
                ..Default::default()
            }),
            1
        );
        assert_eq!(
            f(Filter {
                played: Some(false),
                ..Default::default()
            }),
            2
        );
        assert_eq!(
            f(Filter {
                name_starts: Some("a".into()),
                ..Default::default()
            }),
            1
        );
    }

    #[test]
    fn a_photo_of_someone_already_shown_does_not_search_the_library() {
        let t = tempfile::tempdir().unwrap();
        let lib = Library::open(t.path()).unwrap();
        let (ids, alias) = (crate::idmap::IdMap::in_memory(), Aliases::default());
        let c = Ctx {
            ids: &ids,
            alias: &alias,
            server_id: "s",
            src: SourceId(1),
        };
        let shared = Arc::<Cache>::default();
        CURRENT.set(Some(shared.clone()));
        let ann = nocturne_local::Person {
            name: "Ann".into(),
            photo: Some("a.jpg".into()),
            ..Default::default()
        };
        extra::people(&c, &[ann], &Meta::default(), &shared.photos, true);
        let before = nocturne_local::walks();
        assert!(image_path(&lib, "cast:1:Ann", "Primary", 0).is_none());
        assert_eq!(nocturne_local::walks(), before);
        assert!(image_path(&lib, "cast:1:Unseen", "Primary", 0).is_none());
        let searched = nocturne_local::walks();
        assert!(searched > before);
        image_path(&lib, "cast:1:Unseen", "Primary", 0);
        assert_eq!(nocturne_local::walks(), searched, "searched once");
        CURRENT.set(None);
    }

    /// 300 films in a library, the cache of an opened one in place of `with_lib`.
    fn films() -> (tempfile::TempDir, Library, Arc<Cache>) {
        let t = tempfile::tempdir().unwrap();
        let media = t.path().join("media");
        for n in 0..300 {
            let p = media.join(format!("Film {n:03} (2001)/Film {n:03} (2001).mkv"));
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, format!("film {n}")).unwrap();
        }
        let mut lib = Library::open(t.path().join("data")).unwrap();
        lib.scan(&[media], &std::sync::atomic::AtomicBool::new(false), |_| {})
            .unwrap();
        let cache = Arc::<Cache>::default();
        CURRENT.set(Some(cache.clone()));
        (t, lib, cache)
    }

    #[test]
    fn a_kept_list_is_built_once_and_follows_the_state() {
        let (_t, mut lib, _cache) = films();
        let (ids, alias) = (crate::idmap::IdMap::in_memory(), Aliases::default());
        let c = Ctx {
            ids: &ids,
            alias: &alias,
            server_id: "s",
            src: SourceId(1),
        };
        let f = Filter {
            types: vec!["movie".into()],
            recursive: true,
            ..Default::default()
        };
        let first = query_shared(&lib, &f, &c);
        assert_eq!(first.len(), 300);
        let walks = nocturne_local::walks();
        assert!(Arc::ptr_eq(&first, &query_shared(&lib, &f, &c)));
        assert_eq!(
            nocturne_local::walks(),
            walks,
            "the second ask builds nothing"
        );
        // A different question is a different list.
        let other = Filter {
            search: Some("film 01".into()),
            ..f.clone()
        };
        assert_eq!(query_shared(&lib, &other, &c).len(), 10);
        assert_eq!(
            nocturne_local::walks(),
            walks,
            "another list is made from what the library kept"
        );

        // The top of it, in any order, is the head of the whole sorted.
        for by in [
            "SortBy=SortName",
            "SortBy=SortName&SortOrder=Descending",
            "SortBy=ProductionYear,DateCreated",
        ] {
            let sort = Sort::of(&crate::lists::Query::parse(Some(by)));
            let mut all = (*first).clone();
            let at = crate::lists::order_by(&all, |v| v, &sort);
            all = at.into_iter().map(|i| first[i].clone()).collect();
            for k in [0, 1, 25, 299] {
                let (n, top) = query_top(&lib, &f, &c, &sort, k);
                assert_eq!((n, top.as_slice()), (300, &all[..k]), "{by} {k}");
            }
            // Asked for all of it, it is not ordered here: the merge does that.
            assert_eq!(query_top(&lib, &f, &c, &sort, 900).1.len(), 300);
        }

        // Watching something makes the next ask build the list again, with the mark in it.
        let id = lib.items(Kind::Movie)[7].id;
        let member = item_id(SourceId(1), id);
        let mark = |l: &[Value]| {
            l.iter().find(|d| d["Id"] == member).unwrap()["UserData"]["Played"].clone()
        };
        assert_eq!(mark(&first), false);
        lib.set_played(id, true).unwrap();
        let again = query_shared(&lib, &f, &c);
        assert!(!Arc::ptr_eq(&first, &again));
        assert_eq!(mark(&again), true);
        // A new alias does the same: what the list says about ids may differ.
        alias.set(Gid::of("a"), Gid::of("b"));
        assert!(!Arc::ptr_eq(&again, &query_shared(&lib, &f, &c)));
        CURRENT.set(None);
    }

    #[test]
    fn copies_of_an_episode_are_counted_once() {
        let t = tempfile::tempdir().unwrap();
        let media = t.path().join("media");
        for f in [
            "Show (2019)/Show (2019) - S01E01.mkv",
            "Show/Show - S01E01 - Name Bluray-1080p.mkv",
            "Show/Show - S01E02.mkv",
        ] {
            let p = media.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(&p, f).unwrap();
        }
        let mut lib = Library::open(t.path().join("data")).unwrap();
        lib.scan(&[media], &std::sync::atomic::AtomicBool::new(false), |_| {})
            .unwrap();
        let (ids, alias) = (crate::idmap::IdMap::in_memory(), Aliases::default());
        let c = Ctx {
            ids: &ids,
            alias: &alias,
            server_id: "s",
            src: SourceId(1),
        };
        let e = Env::new(&lib, &c);
        let s = lib.series().remove(0);
        assert_eq!(series_dto(&e, &s, true)["RecursiveItemCount"], 2);
        assert_eq!(season_dto(&e, &s.show, 1)["ChildCount"], 2);
        let f = Filter {
            recursive: true,
            types: vec!["episode".into()],
            ..Default::default()
        };
        assert_eq!(query(&lib, &f, &c).len(), 2);
    }
}

#[cfg(test)]
mod thumb_tag_tests {
    use super::tag;
    use std::path::Path;

    #[test]
    fn cut_pictures_are_tagged_by_file_name_the_rest_stay_local() {
        assert_eq!(
            tag(Path::new("/d/1/thumbs/00ff00ff00ff00ff.jpg")),
            "00ff00ff00ff00ff"
        );
        assert_eq!(tag(Path::new("/d/1/online-art/x.jpg")), "local");
        assert_eq!(tag(Path::new("/m/Show/poster.jpg")), "local");
    }
}
