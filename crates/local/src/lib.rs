//! NOCTURNE local library: scans the user's media folders into an on-disk index, with stable ids, Kodi-style
//! sidecar metadata, user overrides and per-item playback state. No UI and no server code.
//!
//! Everything under a media root is opened read-only; the only files this crate writes are its own JSON files in
//! the data directory passed to [`Library::open`] (enforced by `tests/readonly.rs`). The API is blocking: run
//! [`Library::scan`] on a thread.
//!
//! Metadata precedence per field: user override > `.nfo` > sidecar art (art fields only) > online provider
//! (opt-in, see [`online`]) > file name. `ffprobe`
//! (only when the caller asks via [`Library::probe`]) fills the runtime when nothing else has it.

pub mod chapters;
mod extras;
mod group;
pub mod naming;
pub mod nfo;
pub mod online;
pub mod probe;
mod scan;
mod store;
pub mod thumbs;
pub mod trickplay;

pub use extras::ExtraKind;
pub use group::{Extra, Version};
pub use naming::Parsed;
pub use online::{Candidate, OnlineMeta, Person, Target, TargetKind};
pub use probe::Probe;
pub use scan::{Progress, ScanReport, tree_signature};

use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{SystemTime, UNIX_EPOCH},
};

/// Missing files are forgotten after this long (seconds), unless purged earlier on request.
pub const PURGE_AFTER_SECS: u64 = 30 * 24 * 3600;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}: {1}")]
    Io(PathBuf, std::io::Error),
    #[error("bad JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("index was written by a newer NOCTURNE (schema {0})")]
    NewerSchema(u32),
    #[error("corrupt data: {0}")]
    Corrupt(&'static str),
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum ResolveError {
    #[error("unknown item")]
    Unknown,
    #[error("the file is gone from its folder")]
    Missing,
    #[error("the folder is not available (not mounted or unreadable)")]
    Unavailable,
    #[error("the file cannot be read")]
    Unreadable,
}

/// Stable identity of a local file, assigned at first sight and kept across moves and renames.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct LocalId(pub u64);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Media {
    Video,
    Audio,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Movie,
    Episode,
    Track,
    Unmatched,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderIds {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub imdb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tmdb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvdb: Option<String>,
}

impl ProviderIds {
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
    /// Fill what is still missing from `o` (a lower layer never replaces a value).
    pub(crate) fn fill(&mut self, o: &ProviderIds) {
        self.imdb = self.imdb.take().or(o.imdb.clone());
        self.tmdb = self.tmdb.take().or(o.tmdb.clone());
        self.tvdb = self.tvdb.take().or(o.tvdb.clone());
    }
    fn overlay(&mut self, o: &ProviderIds) {
        self.imdb = o.imdb.clone().or(self.imdb.take());
        self.tmdb = o.tmdb.clone().or(self.tmdb.take());
        self.tvdb = o.tvdb.clone().or(self.tvdb.take());
    }
}

/// What a Kodi `.nfo` told us.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub title: Option<String>,
    pub year: Option<u16>,
    pub plot: Option<String>,
    pub genres: Vec<String>,
    pub runtime_min: Option<u32>,
    pub rating: Option<f32>,
    pub ids: ProviderIds,
    /// Age rating (`<mpaa>` / `<certification>`), e.g. "PG-13".
    #[serde(default)]
    pub official_rating: Option<String>,
    #[serde(default)]
    pub original_title: Option<String>,
    #[serde(default)]
    pub sort_title: Option<String>,
    #[serde(default)]
    pub tagline: Option<String>,
    /// `<outline>` on its own (`plot` falls back to it).
    #[serde(default)]
    pub outline: Option<String>,
    /// ISO `YYYY`, `YYYY-MM` or `YYYY-MM-DD`: `<premiered>` / `<releasedate>`, `<aired>` (episodes), `<enddate>` (series).
    #[serde(default)]
    pub premiered: Option<String>,
    #[serde(default)]
    pub aired: Option<String>,
    #[serde(default)]
    pub end_date: Option<String>,
    /// Series status as written ("Ended", "Continuing").
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub directors: Vec<String>,
    /// `<credits>` / `<writer>`.
    #[serde(default)]
    pub writers: Vec<String>,
    #[serde(default)]
    pub studios: Vec<String>,
    #[serde(default)]
    pub networks: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    /// Billing order.
    #[serde(default)]
    pub cast: Vec<CastMember>,
    #[serde(default)]
    pub collection: Option<Collection>,
    /// Ids beyond [`ProviderIds`] (`tvmaze`, `anidb`, ...), keyed by lower-case `<uniqueid type>`.
    #[serde(default)]
    pub extra_ids: BTreeMap<String, String>,
    /// Every `<rating>` as written; `rating` is the default (or first) non-critic one on a 0-10 scale.
    #[serde(default)]
    pub ratings: Vec<NfoRating>,
    /// Critic score on a 0-100 scale (`<criticrating>` or a Rotten Tomatoes / Metacritic `<rating>`).
    #[serde(default)]
    pub critic_rating: Option<f32>,
    /// Vote count of `rating`.
    #[serde(default)]
    pub votes: Option<u32>,
    /// Episode (and `season.nfo`) numbering as the nfo states it; the file name decides placement.
    #[serde(default)]
    pub season: Option<u32>,
    #[serde(default)]
    pub episode: Option<u32>,
    #[serde(default)]
    pub display_season: Option<u32>,
    #[serde(default)]
    pub display_episode: Option<u32>,
}

/// One `<actor>` of an `.nfo`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CastMember {
    pub name: String,
    pub role: Option<String>,
    pub order: u32,
    /// `<thumb>` as written: a URL or a path relative to the nfo.
    #[serde(default)]
    pub thumb: Option<String>,
    /// Sidecar photo (`.actors/<Name>.jpg` next to the nfo), read only.
    #[serde(default)]
    pub image: Option<PathBuf>,
}

/// `<set>`: the collection a movie belongs to.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Collection {
    pub name: String,
    pub overview: Option<String>,
    pub number: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct NfoRating {
    /// `<rating name>`, lower case ("imdb", "themoviedb"); "default" if unnamed.
    pub source: String,
    pub value: f32,
    pub max: f32,
    pub votes: Option<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Art {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub poster: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<PathBuf>,
    /// Transparent title art (`logo.png` / `clearlogo.png`), read only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub logo: Option<PathBuf>,
    /// `thumb.jpg`, `<file>-thumb.jpg`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub landscape: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub banner: Option<PathBuf>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clearart: Option<PathBuf>,
    /// `disc.png`, `discart.png`, `cdart.png`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub disc: Option<PathBuf>,
}

impl Art {
    fn is_empty(&self) -> bool {
        *self == Art::default()
    }

    /// The wide picture with the title on it, under either of its names.
    pub fn wide(&self) -> Option<&PathBuf> {
        self.thumb.as_ref().or(self.landscape.as_ref())
    }
}

/// One indexed file (the on-disk record).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub id: LocalId,
    pub path: PathBuf,
    pub root: PathBuf,
    pub media: Media,
    pub size: u64,
    pub mtime_ns: i64,
    pub dev: u64,
    pub ino: u64,
    /// Size + first/last 64 KiB; 0 if the file could not be read.
    pub hash: u64,
    pub first_seen: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub missing_since: Option<u64>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unavailable: bool,
    pub parsed: Parsed,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nfo: Option<Meta>,
    #[serde(default, skip_serializing_if = "Art::is_empty")]
    pub art: Art,
    pub side_sig: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<Probe>,
}

impl Item {
    pub(crate) fn new(id: LocalId, now: u64) -> Item {
        Item {
            id,
            path: PathBuf::new(),
            root: PathBuf::new(),
            media: Media::Video,
            size: 0,
            mtime_ns: 0,
            dev: 0,
            ino: 0,
            hash: 0,
            first_seen: now,
            missing_since: None,
            unavailable: false,
            parsed: Parsed::Unmatched {
                title: String::new(),
            },
            nfo: None,
            art: Art::default(),
            side_sig: 0,
            probe: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Root {
    pub path: PathBuf,
    pub available: bool,
    /// st_dev of the root at the last good scan.
    #[serde(default)]
    pub dev: Option<u64>,
}

/// Series-level sidecar data (`tvshow.nfo`, show and season art), keyed by the series folder.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ShowInfo {
    pub dir: PathBuf,
    pub meta: Option<Meta>,
    pub art: Art,
    pub season_posters: BTreeMap<u32, PathBuf>,
    /// `season.nfo` of each season folder, by season number.
    #[serde(default)]
    pub season_meta: BTreeMap<u32, Meta>,
}

/// `index.json`. Rebuilt by scans; never holds user edits.
#[derive(Debug, Serialize, Deserialize)]
pub struct Index {
    pub version: u32,
    pub next_id: u64,
    #[serde(default)]
    pub roots: Vec<Root>,
    #[serde(default)]
    pub items: Vec<Item>,
    #[serde(default)]
    pub shows: Vec<ShowInfo>,
    /// `naming::RULES_REV` the items were parsed with; an older index is parsed again by the next scan.
    #[serde(default)]
    pub parse_rev: u32,
    /// Sequel shows that join their first season's show, per library root and `fold(show)`. Derived from the items (see `Library::derive`), never saved.
    #[serde(skip)]
    pub sequels: HashMap<(PathBuf, String), naming::SequelOf>,
}

impl Default for Index {
    fn default() -> Self {
        Index {
            version: store::INDEX_VERSION,
            next_id: 1,
            roots: vec![],
            items: vec![],
            shows: vec![],
            parse_rev: naming::RULES_REV,
            sequels: HashMap::new(),
        }
    }
}

/// User edits for one item (`overrides.json`). Any `Some` field beats everything else.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Override {
    pub kind: Option<Kind>,
    pub title: Option<String>,
    pub year: Option<u16>,
    pub plot: Option<String>,
    pub show: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub poster: Option<PathBuf>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Overrides {
    version: u32,
    items: BTreeMap<LocalId, Override>,
}

/// Playback state for one item (`state.json`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemState {
    pub resume_secs: u64,
    pub played: bool,
    pub last_played: u64,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct States {
    version: u32,
    items: BTreeMap<LocalId, ItemState>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Available,
    /// The file vanished from a readable folder.
    Missing,
    /// Its folder is not mounted or not readable right now.
    Unavailable,
}

/// An item with all metadata layers applied. Built on demand; cheap to clone.
#[derive(Clone, Debug, PartialEq)]
pub struct View {
    pub id: LocalId,
    pub kind: Kind,
    pub media: Media,
    pub title: String,
    pub year: Option<u16>,
    pub plot: Option<String>,
    pub genres: Vec<String>,
    pub runtime_min: Option<u32>,
    pub rating: Option<f32>,
    pub ids: ProviderIds,
    /// Age rating ("PG-13", "TV-MA", "FSK 12"): `.nfo` over the online provider.
    pub official_rating: Option<String>,
    pub show: Option<String>,
    pub season: Option<u32>,
    pub episode: Option<u32>,
    pub episode_end: Option<u32>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub track: Option<u32>,
    pub art: Art,
    /// Display name of the provider when some field came from online metadata.
    pub details_from: Option<&'static str>,
    pub status: Status,
    pub added: u64,
    pub path: PathBuf,
    /// Cast from the online layer (photos: [`Library::art_file`]).
    pub people: Vec<Person>,
    /// Air date in the file name of a daily show (`YYYY-MM-DD`). Its season is the year, its episode number month and day (`318`).
    pub aired: Option<String>,
    /// An extra (`kind` is then `Unmatched`): listed only by [`Library::extras`] and [`Library::series_extras`].
    pub extra: Option<ExtraKind>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LibraryKind {
    Movies,
    Shows,
    Music,
    Mixed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LibraryInfo {
    pub root: PathBuf,
    pub name: String,
    pub kind: LibraryKind,
    pub items: usize,
    pub available: bool,
}

/// One season as the show folders and the episodes describe it ([`Library::season_rows`]).
#[derive(Clone, Debug, Default)]
pub struct SeasonRow {
    pub episodes: usize,
    /// When the newest episode was added.
    pub added: u64,
    /// `seasonNN-poster` sidecar.
    pub poster: Option<PathBuf>,
    /// `season.nfo`.
    pub meta: Option<Meta>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Series {
    /// Display name (`tvshow.nfo` title if any).
    pub name: String,
    /// The show name its episodes carry (`View::show`); pass this to `seasons` / `episodes`.
    pub show: String,
    pub year: Option<u16>,
    pub plot: Option<String>,
    pub genres: Vec<String>,
    pub rating: Option<f32>,
    pub ids: ProviderIds,
    pub official_rating: Option<String>,
    pub art: Art,
    pub seasons: Vec<u32>,
    pub episodes: usize,
    pub details_from: Option<&'static str>,
    pub people: Vec<Person>,
    /// `tvshow.nfo` as written (what [`Library::series_nfo`] looks up).
    pub meta: Option<Meta>,
}

thread_local! {
    static WALKS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn note_walk() {
    WALKS.set(WALKS.get() + 1);
}

/// How often this thread walked a whole library, for tests that a list does not do so once per item.
#[doc(hidden)]
pub fn walks() -> u64 {
    WALKS.get()
}

pub fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Case- and diacritic-insensitive form for matching.
/// ponytail: covers Latin-1 / Latin Extended-A and combining marks; no full Unicode normalisation (no ICU dependency).
pub fn fold(s: &str) -> String {
    s.chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'à'..='å' | 'ā' | 'ă' | 'ą' => 'a',
            'ç' | 'ć' | 'č' => 'c',
            'ď' => 'd',
            'è'..='ë' | 'ē' | 'ę' | 'ě' => 'e',
            'ğ' => 'g',
            'ì'..='ï' | 'ī' => 'i',
            'ł' => 'l',
            'ñ' | 'ń' | 'ň' => 'n',
            'ò'..='ö' | 'ø' | 'ō' | 'ő' => 'o',
            'ř' => 'r',
            'ś' | 'š' | 'ş' => 's',
            'ť' => 't',
            'ù'..='ü' | 'ū' | 'ů' | 'ű' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' | 'ž' => 'z',
            c => c,
        })
        .collect()
}

/// The library: index + overrides + state, persisted under one directory
/// (`$XDG_DATA_HOME/nocturne/local/` in the app).
pub struct Library {
    dir: PathBuf,
    index: Index,
    overrides: Overrides,
    state: States,
    online: online::OnlineStore,
    /// File names in `thumbs/` (see [`thumbs`]), read when the library is opened.
    thumbs: std::collections::HashSet<String>,
    /// Which files make up one title (see [`group`]), derived from the items.
    groups: group::Groups,
}

impl Library {
    /// Load (and migrate) what is in `dir`; an empty library if nothing is there yet.
    pub fn open(dir: impl Into<PathBuf>) -> Result<Library, Error> {
        let dir = dir.into();
        let index = store::load_index(&dir.join("index.json"))?.unwrap_or_default();
        let mut lib = Library {
            overrides: store::load(&dir.join("overrides.json"))?.unwrap_or_default(),
            state: store::load(&dir.join("state.json"))?.unwrap_or_default(),
            online: Library::load_online(&dir)?,
            thumbs: thumbs::list(&dir),
            dir,
            index,
            groups: Default::default(),
        };
        lib.bump_next_id();
        lib.derive();
        Ok(lib)
    }

    /// Scan `roots` (the complete current list of folders), update the index and save it. Auto-purges entries
    /// missing for more than [`PURGE_AFTER_SECS`]. Blocking: call from a worker thread.
    pub fn scan(
        &mut self,
        roots: &[PathBuf],
        cancel: &AtomicBool,
        mut on_progress: impl FnMut(Progress),
    ) -> Result<ScanReport, Error> {
        let now = now_secs();
        let rep = scan::scan(&mut self.index, roots, now, cancel, &mut on_progress);
        let purged = if rep.cancelled {
            0
        } else {
            self.purge(|m| now.saturating_sub(m) > PURGE_AFTER_SECS)?
        };
        // A scan that found nothing new leaves the index (tens of MiB on a big library) and the grouping alone.
        if rep.changed || rep.cancelled || purged > 0 {
            // Index first: it holds the id counter, which must be on disk before anything refers to new ids.
            self.derive();
            self.save_index()?;
        }
        self.online_reconcile()?;
        Ok(rep)
    }

    /// Forget every missing file now, with its overrides and state. Returns how many.
    pub fn purge_missing(&mut self) -> Result<usize, Error> {
        let n = self.purge(|_| true)?;
        // Nothing missing: nothing to write (a server scan calls this after every scan).
        if n > 0 {
            self.derive();
            self.save_index()?;
            self.online_reconcile()?;
        }
        Ok(n)
    }

    fn purge(&mut self, old: impl Fn(u64) -> bool) -> Result<usize, Error> {
        let gone: Vec<LocalId> = self
            .index
            .items
            .iter()
            .filter(|i| i.missing_since.is_some_and(&old) && !self.root_away(i))
            .map(|i| i.id)
            .collect();
        if gone.is_empty() {
            return Ok(0);
        }
        let set: std::collections::HashSet<LocalId> = gone.iter().copied().collect();
        self.index.items.retain(|i| !set.contains(&i.id));
        for id in &gone {
            self.overrides.items.remove(id);
            self.state.items.remove(id);
        }
        self.save_overrides()?;
        self.save_state()?;
        self.forget_online_items(&gone)?;
        Ok(gone.len())
    }

    /// Items of an unavailable root are never purged.
    fn root_away(&self, it: &Item) -> bool {
        it.unavailable
            || self
                .index
                .roots
                .iter()
                .any(|r| r.path == it.root && !r.available)
    }

    /// Write the index now (the cost of a save at this library's size, for the scale benchmark).
    #[doc(hidden)]
    pub fn write_index(&self) -> Result<(), Error> {
        self.save_index()
    }

    fn save_index(&self) -> Result<(), Error> {
        store::save_compact(&self.dir.join("index.json"), &self.index)
    }
    fn save_overrides(&self) -> Result<(), Error> {
        store::save(&self.dir.join("overrides.json"), &self.overrides)
    }
    fn save_state(&self) -> Result<(), Error> {
        store::save(&self.dir.join("state.json"), &self.state)
    }

    // ---- views -------------------------------------------------------------------------------------------

    fn item(&self, id: LocalId) -> Option<&Item> {
        let v = &self.index.items;
        // Ids are handed out in order and the list keeps it; the walk is for an index file somebody reordered.
        if let Ok(i) = v.binary_search_by_key(&id, |i| i.id) {
            return Some(&v[i]);
        }
        if v.is_sorted_by_key(|i| i.id) {
            return None;
        }
        note_walk();
        v.iter().find(|i| i.id == id)
    }

    /// What the show folder `dir` says about its series (`tvshow.nfo`, art), by the map [`Library::derive`] keeps.
    fn show_at(&self, dir: &Path) -> Option<&ShowInfo> {
        self.index.shows.get(*self.groups.show_idx.get(dir)?)
    }

    fn in_roots(&self, it: &Item) -> bool {
        self.index.roots.iter().any(|r| r.path == it.root)
    }

    fn make_view(&self, it: &Item) -> View {
        let mut v = self.make_view_raw(it);
        self.generated(&mut v, it);
        v
    }

    /// The last fallback: a frame cut from the video ([`thumbs`]) for an episode with no picture and a movie with no backdrop.
    fn generated(&self, v: &mut View, it: &Item) {
        if self.thumbs.is_empty() {
            return;
        }
        match v.kind {
            Kind::Episode if v.art.poster.is_none() => v.art.poster = self.thumb(it, false),
            Kind::Movie if v.art.backdrop.is_none() => v.art.backdrop = self.thumb(it, true),
            _ => {}
        }
    }

    fn thumb(&self, it: &Item, backdrop: bool) -> Option<PathBuf> {
        let n = thumbs::file_name(&thumbs::key(&it.path, it.size, it.mtime_ns), backdrop);
        self.thumbs
            .contains(&n)
            .then(|| self.dir.join(thumbs::DIR).join(n))
    }

    fn is_generated(&self, p: &Option<PathBuf>) -> bool {
        p.as_ref()
            .is_none_or(|p| p.starts_with(self.dir.join(thumbs::DIR)))
    }

    /// The episode of a show that stands for it: the first of the first real season.
    fn show_rep<'a>(eps: &[(View, &'a Item)]) -> Option<&'a Item> {
        eps.iter()
            .min_by_key(|(v, _)| (v.season.unwrap_or(0) == 0, v.season, v.episode, v.id.0))
            .map(|(_, it)| *it)
    }

    /// The pictures worth cutting: an episode with no thumbnail of its own, a movie or show with no backdrop, files that are present. Pictures already cut are listed too (the caller skips them); `thumbs()` tells which.
    pub fn thumb_jobs(&self) -> Vec<thumbs::Job> {
        let job = |it: &Item, backdrop| thumbs::Job {
            key: thumbs::key(&it.path, it.size, it.mtime_ns),
            path: it.path.clone(),
            backdrop,
            runtime_secs: it.probe.as_ref().and_then(|p| p.runtime_secs),
        };
        let mut out = vec![];
        for (v, it) in self.live() {
            if it.media != Media::Video || it.unavailable {
                continue;
            }
            match v.kind {
                Kind::Episode if self.is_generated(&v.art.poster) => out.push(job(it, false)),
                Kind::Movie if self.is_generated(&v.art.backdrop) => out.push(job(it, true)),
                _ => {}
            }
        }
        for (s, eps) in self.series_parts() {
            if !self.is_generated(&s.art.backdrop) {
                continue;
            }
            if let Some(it) =
                Self::show_rep(&eps).filter(|it| it.media == Media::Video && !it.unavailable)
            {
                out.push(job(it, true));
            }
        }
        out
    }

    /// The keys of every indexed file, present or not: a picture whose key is not here belongs to nothing.
    pub fn item_keys(&self) -> std::collections::HashSet<String> {
        self.index
            .items
            .iter()
            .map(|i| thumbs::key(&i.path, i.size, i.mtime_ns))
            .collect()
    }

    /// The folder generated pictures live in (it may not exist yet).
    pub fn thumbs_dir(&self) -> PathBuf {
        self.dir.join(thumbs::DIR)
    }

    /// The cache key of one file (the name of its generated pictures).
    pub fn file_key(&self, id: LocalId) -> Option<String> {
        self.item(id)
            .map(|i| thumbs::key(&i.path, i.size, i.mtime_ns))
    }

    /// The size the last scan recorded for a file.
    pub fn size_of(&self, id: LocalId) -> Option<u64> {
        self.item(id).map(|i| i.size)
    }

    /// Present video files that have been probed, for the chapter picture and trickplay jobs.
    pub fn media_jobs(&self) -> Vec<chapters::MediaJob> {
        self.index
            .items
            .iter()
            .filter(|i| i.media == Media::Video && i.missing_since.is_none() && !i.unavailable)
            .filter_map(|i| {
                let p = i.probe.as_ref()?;
                Some(chapters::MediaJob {
                    key: thumbs::key(&i.path, i.size, i.mtime_ns),
                    path: i.path.clone(),
                    runtime_secs: p.runtime_secs?,
                    video: p
                        .streams
                        .iter()
                        .find(|s| s.kind == "video")
                        .and_then(|s| Some((s.width?, s.height?))),
                    chapters: p.chapters.clone().unwrap_or_default(),
                })
            })
            .collect()
    }

    /// The picture of chapter `n` of a file, if the server's job cut it.
    pub fn chapter_image(&self, id: LocalId, n: usize) -> Option<PathBuf> {
        let p = chapters::image_path(&self.dir, &self.file_key(id)?, n);
        p.is_file().then_some(p)
    }

    /// The finished trickplay sets of a file, by tile width.
    pub fn trickplay_sets(&self, id: LocalId) -> Vec<(u32, trickplay::Info)> {
        self.file_key(id)
            .map(|k| trickplay::sets(&self.dir, &k))
            .unwrap_or_default()
    }

    /// The sheet `n` of the set `width` of a file.
    pub fn trickplay_sheet(&self, id: LocalId, width: u32, n: u32) -> Option<PathBuf> {
        let p = trickplay::sheet_path(&self.dir, &self.file_key(id)?, width, n);
        p.is_file().then_some(p)
    }

    fn make_view_raw(&self, it: &Item) -> View {
        let mut v = View {
            id: it.id,
            kind: Kind::Unmatched,
            media: it.media,
            title: String::new(),
            year: None,
            plot: None,
            genres: vec![],
            runtime_min: None,
            rating: None,
            ids: ProviderIds::default(),
            official_rating: None,
            show: None,
            season: None,
            episode: None,
            episode_end: None,
            artist: None,
            album: None,
            track: None,
            art: it.art.clone(),
            details_from: None,
            status: if it.unavailable {
                Status::Unavailable
            } else if it.missing_since.is_some() {
                Status::Missing
            } else {
                Status::Available
            },
            added: it.first_seen,
            path: it.path.clone(),
            people: vec![],
            aired: None,
            extra: None,
        };
        match &it.parsed {
            Parsed::Movie { title, year, ids } => {
                (v.kind, v.title, v.year, v.ids) = (Kind::Movie, title.clone(), *year, ids.clone());
            }
            Parsed::Episode {
                show,
                show_year,
                season,
                episode,
                episode_end,
                title,
                ids,
            } => {
                v.kind = Kind::Episode;
                // Only a date gives a year as the season or a number above 100 in the specials.
                if *season >= 1900 || (*season == 0 && *episode > 100) {
                    v.aired = it
                        .path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .and_then(naming::air_date);
                }
                v.title = title
                    .clone()
                    .or(v.aired.clone())
                    .unwrap_or_else(|| format!("Episode {episode}"));
                (v.year, v.ids) = (*show_year, ids.clone());
                let (show, season) = self.placed(it.id, &it.root, show, *season);
                (v.show, v.season) = (Some(show.to_string()), Some(season));
                (v.episode, v.episode_end) = (Some(*episode), *episode_end);
            }
            Parsed::Track {
                artist,
                album,
                track,
                title,
            } => {
                v.kind = Kind::Track;
                (v.title, v.artist, v.album, v.track) = (
                    title.clone(),
                    Some(artist.clone()),
                    Some(album.clone()),
                    *track,
                );
            }
            Parsed::Extra { extra, title, .. } => {
                (v.title, v.extra) = (title.clone(), Some(*extra));
            }
            Parsed::Unmatched { title } => v.title = title.clone(),
        }
        // Online provider layer: above the file name, below everything the user or the files say.
        let okey = match v.kind {
            Kind::Movie | Kind::Episode => Some(online::item_key(it.id)),
            Kind::Track => v
                .artist
                .as_deref()
                .zip(v.album.as_deref())
                .map(|(a, b)| online::album_key(a, b)),
            Kind::Unmatched => None,
        };
        if v.kind == Kind::Episode
            && v.art.logo.is_none()
            && let Some(d) = naming::show_dir(&it.path)
        {
            v.art.logo = self.show_at(d).and_then(|s| s.art.logo.clone());
        }
        if let Some(m) = okey.and_then(|k| self.online_meta(&k)) {
            if let (Some(t), Kind::Movie | Kind::Episode) = (&m.title, v.kind) {
                v.title = t.clone();
            }
            v.year = m.year.or(v.year);
            (v.plot, v.runtime_min, v.rating) = (m.plot.clone(), m.runtime_min, m.rating);
            v.genres = m.genres.clone();
            v.ids.fill(&m.ids);
            v.official_rating = m.official_rating.clone();
            v.people = m.people.clone();
            let a = self.online_art(m);
            v.art.poster = v.art.poster.take().or(a.poster);
            v.art.backdrop = v.art.backdrop.take().or(a.backdrop);
            v.art.logo = v.art.logo.take().or(a.logo);
            v.details_from = Some(online::provider_label(&m.provider));
        }
        if let Some(m) = &it.nfo {
            if let Some(t) = &m.title {
                v.title = t.clone();
            }
            v.year = m.year.or(v.year);
            v.plot = m.plot.clone().or(v.plot.take());
            if !m.genres.is_empty() {
                v.genres = m.genres.clone();
            }
            v.runtime_min = m.runtime_min.or(v.runtime_min);
            v.rating = m.rating.or(v.rating);
            v.ids.overlay(&m.ids);
            v.official_rating = m.official_rating.clone().or(v.official_rating.take());
        }
        if v.runtime_min.is_none() {
            v.runtime_min = it
                .probe
                .as_ref()
                .and_then(|p| p.runtime_secs)
                .map(|s| (s / 60.0).round() as u32);
        }
        if let Some(o) = self.overrides.items.get(&it.id) {
            v.kind = o.kind.unwrap_or(v.kind);
            if let Some(t) = &o.title {
                v.title = t.clone();
            }
            v.year = o.year.or(v.year);
            v.plot = o.plot.clone().or(v.plot);
            v.show = o.show.clone().or(v.show);
            v.season = o.season.or(v.season);
            v.episode = o.episode.or(v.episode);
            v.artist = o.artist.clone().or(v.artist);
            v.album = o.album.clone().or(v.album);
            v.art.poster = o.poster.clone().or(v.art.poster);
        }
        v
    }

    fn online_art(&self, m: &OnlineMeta) -> Art {
        Art {
            poster: m.poster.as_deref().map(|n| self.online_art_path(n)),
            backdrop: m.backdrop.as_deref().map(|n| self.online_art_path(n)),
            logo: m.logo.as_deref().map(|n| self.online_art_path(n)),
            ..Default::default()
        }
    }

    /// Browsable items: in a configured root and not missing (unavailable ones stay, flagged by `status`).
    fn views(&self) -> impl Iterator<Item = View> + '_ {
        self.live().into_iter().map(|(v, _)| v)
    }

    /// [`Library::views`] with their records. A title with several files (versions, copies of an episode, parts of a film) is one entry, its best version ([`Library::versions`] has them all); extras are not titles.
    fn live(&self) -> Vec<(View, &Item)> {
        note_walk();
        self.index
            .items
            .iter()
            .filter(|i| i.missing_since.is_none() && self.in_roots(i) && self.is_title(i))
            .map(|i| (self.make_view(i), i))
            .collect()
    }

    // ---- queries -----------------------------------------------------------------------------------------

    /// One library per configured root, typed by the majority of its items.
    pub fn libraries(&self) -> Vec<LibraryInfo> {
        self.index
            .roots
            .iter()
            .map(|r| {
                let mut n = [0usize; 3];
                let mut items = 0;
                for i in
                    self.index.items.iter().filter(|i| {
                        i.root == r.path && i.missing_since.is_none() && self.is_title(i)
                    })
                {
                    items += 1;
                    match self.make_view(i).kind {
                        Kind::Movie => n[0] += 1,
                        Kind::Episode => n[1] += 1,
                        Kind::Track => n[2] += 1,
                        Kind::Unmatched => {}
                    }
                }
                let kind = [LibraryKind::Movies, LibraryKind::Shows, LibraryKind::Music]
                    .into_iter()
                    .zip(n)
                    .find(|(_, c)| *c * 2 > items)
                    .map_or(LibraryKind::Mixed, |(k, _)| k);
                LibraryInfo {
                    name: r.path.file_name().map_or_else(
                        || r.path.display().to_string(),
                        |n| n.to_string_lossy().into(),
                    ),
                    root: r.path.clone(),
                    kind,
                    items,
                    available: r.available,
                }
            })
            .collect()
    }

    /// Any item, including missing ones (so a detail page can say why it cannot play).
    pub fn view(&self, id: LocalId) -> Option<View> {
        self.item(id).map(|i| self.make_view(i))
    }

    /// Items of one kind, sorted by title. `Kind::Unmatched` is the list for manual sorting.
    pub fn items(&self, kind: Kind) -> Vec<View> {
        let mut v: Vec<View> = self.views().filter(|v| v.kind == kind).collect();
        v.sort_by_cached_key(|v| (fold(&v.title), v.id));
        v
    }

    /// The ids of every browsable title of these kinds, in one pass.
    pub fn ids_of(&self, kinds: &[Kind]) -> Vec<LocalId> {
        self.live()
            .into_iter()
            .filter(|(v, _)| kinds.contains(&v.kind))
            .map(|(v, _)| v.id)
            .collect()
    }

    pub fn series(&self) -> Vec<Series> {
        self.series_parts().into_iter().map(|(s, _)| s).collect()
    }

    /// Every series with all its episodes that have a season, in season and episode order: one pass over the library, where asking [`Library::episodes`] per show and season walks it each time.
    pub fn series_episodes(&self) -> Vec<(Series, Vec<View>)> {
        self.series_parts()
            .into_iter()
            .map(|(s, eps)| {
                let mut v: Vec<View> = eps
                    .into_iter()
                    .map(|(v, _)| v)
                    .filter(|v| v.season.is_some())
                    .collect();
                v.sort_by_key(|v| (v.season, v.episode, v.id));
                (s, v)
            })
            .collect()
    }

    fn series_parts(&self) -> Vec<(Series, Vec<(View, &Item)>)> {
        let mut groups: BTreeMap<String, Vec<(View, &Item)>> = BTreeMap::new();
        for (v, it) in self.live() {
            if let (Kind::Episode, Some(show)) = (v.kind, &v.show) {
                groups.entry(fold(show)).or_default().push((v, it));
            }
        }
        let mut out: Vec<(Series, Vec<(View, &Item)>)> = groups
            .into_values()
            .map(|eps| {
                let info = eps
                    .iter()
                    .find_map(|(_, it)| self.show_at(naming::show_dir(&it.path)?));
                let nfo = info.and_then(|s| s.meta.clone());
                let meta = nfo.clone().unwrap_or_default();
                let first = &eps[0].0;
                let om = first
                    .show
                    .as_deref()
                    .and_then(|s| self.online_meta(&online::show_key(s)));
                let mut ids = first.ids.clone();
                ids.overlay(&meta.ids);
                if let Some(m) = om {
                    ids.fill(&m.ids);
                }
                let mut art = info.map(|s| s.art.clone()).unwrap_or_default();
                if let Some(m) = om {
                    let a = self.online_art(m);
                    art.poster = art.poster.take().or(a.poster);
                    art.backdrop = art.backdrop.take().or(a.backdrop);
                    art.logo = art.logo.take().or(a.logo);
                }
                if art.backdrop.is_none()
                    && !self.thumbs.is_empty()
                    && let Some(it) = Self::show_rep(&eps)
                {
                    art.backdrop = self.thumb(it, true);
                }
                let mut seasons: Vec<u32> = eps.iter().filter_map(|(v, _)| v.season).collect();
                seasons.sort_unstable();
                seasons.dedup();
                let series = Series {
                    name: meta
                        .title
                        .clone()
                        .or(first.show.as_ref().map(|s| self.plain_name(s).to_string()))
                        .unwrap_or_default(),
                    show: first.show.clone().unwrap_or_default(),
                    year: meta.year.or(om.and_then(|m| m.year)).or(first.year),
                    plot: meta.plot.or(om.and_then(|m| m.plot.clone())),
                    genres: if meta.genres.is_empty() {
                        om.map(|m| m.genres.clone()).unwrap_or_default()
                    } else {
                        meta.genres
                    },
                    rating: meta.rating.or(om.and_then(|m| m.rating)),
                    official_rating: meta
                        .official_rating
                        .or(om.and_then(|m| m.official_rating.clone())),
                    ids,
                    art,
                    seasons,
                    episodes: eps.len(),
                    details_from: om.map(|m| online::provider_label(&m.provider)),
                    people: om.map(|m| m.people.clone()).unwrap_or_default(),
                    meta: nfo,
                };
                (series, eps)
            })
            .collect();
        out.sort_by_cached_key(|(s, _)| fold(&s.name));
        out
    }

    /// The files of each show by its folded name, found on the first per-show question after a change (`derive` forgets it): `seasons`, `episodes`, `season_poster` and the nfo lookups then read one show's files instead of every file of the library (0.2 s at 150,000 files).
    fn show_files(&self, show: &str) -> &[usize] {
        self.groups
            .by_show
            .get_or_init(|| {
                let mut m: HashMap<String, Vec<usize>> = HashMap::new();
                for (n, it) in self.index.items.iter().enumerate() {
                    let maybe = matches!(it.parsed, Parsed::Episode { .. })
                        || self.overrides.items.contains_key(&it.id);
                    if !maybe {
                        continue;
                    }
                    let v = self.make_view_raw(it);
                    if let (Kind::Episode, Some(s)) = (v.kind, &v.show) {
                        m.entry(fold(s)).or_default().push(n);
                    }
                }
                m
            })
            .get(&fold(show))
            .map_or(&[], Vec::as_slice)
    }

    /// Browsable files of one show, the way [`Library::live`] lists them.
    fn show_items<'a>(&'a self, show: &str) -> impl Iterator<Item = &'a Item> + 'a {
        self.show_files(show)
            .iter()
            .map(|&n| &self.index.items[n])
            .filter(|i| i.missing_since.is_none() && self.in_roots(i) && self.is_title(i))
    }

    fn episode_views<'a>(&'a self, show: &str) -> impl Iterator<Item = View> + 'a {
        self.show_items(show)
            .map(|i| self.make_view(i))
            .filter(|v| v.kind == Kind::Episode)
    }

    pub fn seasons(&self, show: &str) -> Vec<u32> {
        let mut s: Vec<u32> = self.episode_views(show).filter_map(|v| v.season).collect();
        s.sort_unstable();
        s.dedup();
        s
    }

    pub fn episodes(&self, show: &str, season: u32) -> Vec<View> {
        let mut v: Vec<View> = self
            .episode_views(show)
            .filter(|v| v.season == Some(season))
            .collect();
        v.sort_by_key(|v| (v.episode, v.id));
        v
    }

    /// Poster for one season of a series, if a `seasonNN-poster.jpg` sidecar exists.
    pub fn season_poster(&self, show: &str, season: u32) -> Option<PathBuf> {
        self.show_files(show)
            .iter()
            .filter_map(|&n| naming::show_dir(&self.index.items[n].path))
            .find_map(|d| self.show_at(d)?.season_posters.get(&season).cloned())
    }

    /// Every season of every show in one pass: `seasons`, `episodes`, `season_poster` and `season_nfo` each walk the library, so a list of all seasons asks this once. Keyed by the folded show name and the season number.
    pub fn season_rows(&self) -> HashMap<(String, u32), SeasonRow> {
        let mut out: HashMap<(String, u32), SeasonRow> = HashMap::new();
        let mut done: std::collections::HashSet<(String, &Path)> = Default::default();
        for (v, it) in self.live() {
            let (Kind::Episode, Some(show), Some(n)) = (v.kind, &v.show, v.season) else {
                continue;
            };
            let key = fold(show);
            let r = out.entry((key.clone(), n)).or_default();
            r.episodes += 1;
            r.added = r.added.max(v.added);
            let Some(d) = naming::show_dir(&it.path) else {
                continue;
            };
            if !done.insert((key.clone(), d)) {
                continue;
            }
            let Some(info) = self.show_at(d) else {
                continue;
            };
            for (n, p) in &info.season_posters {
                let r = out.entry((key.clone(), *n)).or_default();
                r.poster = r.poster.take().or_else(|| Some(p.clone()));
            }
            for (n, m) in &info.season_meta {
                let r = out.entry((key.clone(), *n)).or_default();
                r.meta = r.meta.take().or_else(|| Some(m.clone()));
            }
        }
        out
    }

    /// Case- and diacritic-insensitive substring match on title, show, artist and album.
    pub fn search(&self, query: &str) -> Vec<View> {
        let q = fold(query.trim());
        if q.is_empty() {
            return vec![];
        }
        let hit = |s: &Option<String>| s.as_deref().is_some_and(|s| fold(s).contains(&q));
        let mut v: Vec<View> = self
            .views()
            .filter(|v| {
                fold(&v.title).contains(&q) || hit(&v.show) || hit(&v.artist) || hit(&v.album)
            })
            .collect();
        v.sort_by_cached_key(|v| (fold(&v.title), v.id));
        v
    }

    pub fn recently_added(&self, n: usize) -> Vec<View> {
        let mut v: Vec<View> = self.views().collect();
        v.sort_by_key(|v| std::cmp::Reverse((v.added, v.id)));
        v.truncate(n);
        v
    }

    /// Partly watched items, most recent first.
    pub fn continue_watching(&self, n: usize) -> Vec<View> {
        let mut v: Vec<(u64, View)> = self
            .views()
            .filter_map(|v| {
                let s = self.state(v.id);
                (s.resume_secs > 0 && !s.played).then_some((s.last_played, v))
            })
            .collect();
        v.sort_by_key(|(t, v)| std::cmp::Reverse((*t, v.id)));
        v.into_iter().map(|(_, v)| v).take(n).collect()
    }

    /// Absolute path of the media file, or why it cannot be played right now.
    pub fn resolve_path(&self, id: LocalId) -> Result<PathBuf, ResolveError> {
        let it = self.item(id).ok_or(ResolveError::Unknown)?;
        if it.unavailable {
            return Err(ResolveError::Unavailable);
        }
        if it.missing_since.is_some() {
            return Err(ResolveError::Missing);
        }
        match std::fs::File::open(&it.path) {
            Ok(_) => Ok(it.path.clone()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Err(ResolveError::Missing),
            Err(_) => Err(ResolveError::Unreadable),
        }
    }

    /// Provider ids (name tags and nfo merged) for duplicate matching against server items.
    pub fn provider_ids(&self, id: LocalId) -> Option<ProviderIds> {
        self.view(id).map(|v| v.ids)
    }

    /// What the item's own `.nfo` said, before any layering (people, studios, dates, ratings, ...).
    pub fn nfo(&self, id: LocalId) -> Option<&Meta> {
        self.item(id)?.nfo.as_ref()
    }

    fn show_info(&self, show: &str) -> Option<&ShowInfo> {
        self.show_items(show)
            .find_map(|it| self.show_at(naming::show_dir(&it.path)?))
    }

    /// `tvshow.nfo` of a series (`Series::show`).
    pub fn series_nfo(&self, show: &str) -> Option<&Meta> {
        self.show_info(show)?.meta.as_ref()
    }

    /// `season.nfo` of one season of a series.
    pub fn season_nfo(&self, show: &str, season: u32) -> Option<&Meta> {
        self.show_info(show)?.season_meta.get(&season)
    }

    pub fn art(&self, id: LocalId) -> Option<Art> {
        self.view(id).map(|v| v.art)
    }

    // ---- edits and state ---------------------------------------------------------------------------------

    pub fn set_override(&mut self, id: LocalId, o: Override) -> Result<(), Error> {
        self.overrides.version = 1;
        if o == Override::default() {
            self.overrides.items.remove(&id);
        } else {
            self.overrides.items.insert(id, o);
        }
        self.derive();
        self.save_overrides()
    }

    pub fn override_of(&self, id: LocalId) -> Option<&Override> {
        self.overrides.items.get(&id)
    }

    /// The versions of one title share it: a better file that arrives later is watched as far as the old one was.
    pub fn state(&self, id: LocalId) -> ItemState {
        self.state.items.get(&id).copied().unwrap_or_else(|| {
            self.version_ids(id)
                .iter()
                .filter_map(|i| self.state.items.get(i))
                .max_by_key(|s| s.last_played)
                .copied()
                .unwrap_or_default()
        })
    }

    fn update_state(&mut self, id: LocalId, f: impl Fn(&mut ItemState)) -> Result<(), Error> {
        let mut s = self.state(id);
        f(&mut s);
        for i in self.version_ids(id) {
            self.state.items.insert(i, s);
        }
        self.state.version = 1;
        self.save_state()
    }

    /// Record a resume point. `played` is sticky only through [`Library::set_played`].
    pub fn set_progress(&mut self, id: LocalId, resume_secs: u64) -> Result<(), Error> {
        self.update_state(id, |s| {
            s.resume_secs = resume_secs;
            s.last_played = now_secs();
        })
    }

    pub fn set_played(&mut self, id: LocalId, played: bool) -> Result<(), Error> {
        self.update_state(id, |s| {
            s.played = played;
            if played {
                s.resume_secs = 0;
                s.last_played = now_secs();
            }
        })
    }

    /// Optional `ffprobe` (runtime, streams) for one item; `Ok(false)` if ffprobe is missing or failed.
    /// The caller decides when to call this; nothing else in the crate needs ffprobe.
    pub fn probe(&mut self, id: LocalId) -> Result<bool, Error> {
        let Some(it) = self.item(id) else {
            return Ok(false);
        };
        let Some(p) = probe::probe(&it.path) else {
            return Ok(false);
        };
        if let Some(it) = self.index.items.iter_mut().find(|i| i.id == id) {
            it.probe = Some(p);
        }
        self.derive();
        self.save_index()?;
        Ok(true)
    }

    /// The present video files that have no (complete) probe yet, with their paths, for a caller that runs ffprobe itself without holding the library (see [`Library::apply_probes`]). Empty files are left out: ffprobe cannot read them, so they would be tried again by every scan.
    pub fn probe_todo(&self) -> Vec<(LocalId, PathBuf)> {
        self.index
            .items
            .iter()
            .filter(|i| {
                i.probe.as_ref().is_none_or(|p| p.chapters.is_none())
                    && i.missing_since.is_none()
                    && !i.unavailable
                    && i.media == Media::Video
                    && i.size > 0
            })
            .map(|i| (i.id, i.path.clone()))
            .collect()
    }

    /// Store probes made with [`Library::probe_todo`], regroup (the picture height decides which version is the best) and save the index once. Returns how many files they belong to.
    pub fn apply_probes(&mut self, done: Vec<(LocalId, Probe)>) -> Result<usize, Error> {
        let mut n = 0;
        for (id, p) in done {
            if let Ok(i) = self.index.items.binary_search_by_key(&id, |i| i.id) {
                self.index.items[i].probe = Some(p);
                n += 1;
            }
        }
        if n > 0 {
            self.derive();
            self.save_index()?;
        }
        Ok(n)
    }

    /// [`Library::probe`] every present video file that has no probe yet, saving the index at most once a minute and at the end (an interrupted run keeps its work). Returns how many were probed; 0 without ffprobe. Blocking; the server probes in small batches instead, without holding the library.
    pub fn probe_missing(&mut self, cancel: &AtomicBool) -> Result<usize, Error> {
        if !probe::available() {
            return Ok(0);
        }
        let (mut n, mut done) = (0, vec![]);
        let mut saved = std::time::Instant::now();
        for (id, path) in self.probe_todo() {
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            let Some(p) = probe::probe(&path) else {
                continue;
            };
            done.push((id, p));
            if saved.elapsed().as_secs() >= 60 {
                n += self.apply_probes(std::mem::take(&mut done))?;
                saved = std::time::Instant::now();
            }
        }
        Ok(n + self.apply_probes(done)?)
    }

    /// The `ffprobe` result of a file, if it was probed.
    pub fn probe_of(&self, id: LocalId) -> Option<&Probe> {
        self.item(id)?.probe.as_ref()
    }

    /// Save a downloaded subtitle for `id` in the library's own data directory (never next to the media).
    pub fn save_subtitle(&self, id: LocalId, name: &str, bytes: &[u8]) -> Result<PathBuf, Error> {
        let name: String = name
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || "-_.".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let name = name.trim_start_matches('.');
        let sub = format!("{}/{name}", id.0);
        let path = self.dir.join("subtitles").join(&sub);
        store::write_atomic(&self.dir.join("subtitles").join(&sub), bytes)?;
        Ok(path)
    }

    /// Subtitles downloaded for `id`, for the player to load as external tracks.
    pub fn subtitles(&self, id: LocalId) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> =
            std::fs::read_dir(self.dir.join("subtitles").join(id.0.to_string()))
                .into_iter()
                .flatten()
                .flatten()
                .map(|e| e.path())
                .collect();
        v.sort();
        v
    }

    pub fn data_dir(&self) -> &Path {
        &self.dir
    }
}
