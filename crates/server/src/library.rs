//! The library manager's engine (docs/dev/SERVER_PLAN.md section 4): libraries, profiles, indexers, monitored titles and their units, search and grab, the download queue, import, failed-download handling and the scheduled jobs. The decisions are in [`crate::decide`], placing files in [`crate::import`]; this file does the I/O around them.
use crate::db::Res;
use crate::decide::{self, Verdict};
use crate::dl::{DlSlot, DynDownloader, DynIndexer};
use crate::import;
use crate::meta::Metadata;
use crate::state::{Shared, now};
use nocturne_arr_types::{
    AddOptions, Caps, IndexerDef, Link, MediaKind, Release, TorrentSource, TorrentStatus,
};
use nocturne_core::calendar::Day;
use nocturne_core::server::{
    AfterDownload, BlockEntry, Candidate, Event, FileRecord, Grab, GrabState, HistoryEntry,
    HistoryEvent, Job, JobEvent, JobInfo, Library, Monitor, NewTitle, Profile, QueueItem, Title,
    TitleDetail, Unit,
};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

/// What the media sources already hold (filled by the `sources` module): a unit present on a source counts as available and is never grabbed. Implement it for your module's state and put it in `sh.ext::<CatalogSlot>()` while running.
pub trait Catalog: Send + Sync + 'static {
    /// Whether a source has this unit (the movie, an episode, an album, a book) of the title. Match by ids first, then name, year, season and episode.
    fn has(&self, title: &Title, unit: &Unit) -> bool;
}

#[derive(Default)]
pub struct CatalogSlot(pub std::sync::RwLock<Option<Arc<dyn Catalog>>>);

/// Whether a source already has the unit (false without a sources module).
pub fn on_source(sh: &Shared, t: &Title, u: &Unit) -> bool {
    sh.ext::<CatalogSlot>()
        .0
        .read()
        .unwrap()
        .as_ref()
        .is_some_and(|c| c.has(t, u))
}

/// Whether `hay` holds `needle` (a raw record is searched, not parsed).
fn contains(hay: &[u8], needle: &[u8]) -> bool {
    hay.windows(needle.len()).any(|w| w == needle)
}

pub fn today() -> String {
    Day((now() / 86_400) as i64).iso()
}

fn kind_dir(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Movie => "movies",
        MediaKind::Series => "series",
        MediaKind::Music => "music",
        MediaKind::Book => "books",
    }
}

fn kind_tag(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Movie => "movie",
        MediaKind::Series => "series",
        MediaKind::Music => "music",
        MediaKind::Book => "book",
    }
}

fn indexer_key(id: u64) -> String {
    format!("indexer:{id}")
}

fn job_key(j: Job) -> String {
    format!(
        "job:{}",
        serde_json::to_value(j)
            .ok()
            .and_then(|v| v.as_str().map(String::from))
            .unwrap_or_default()
    )
}

/// What `GET /library/titles` accepts.
#[derive(Clone, Debug, Default, serde::Deserialize)]
pub struct TitleQuery {
    pub kind: Option<MediaKind>,
    /// Part of the name, any case.
    pub q: Option<String>,
    /// `missing`, `complete` or `unmonitored`.
    pub show: Option<String>,
    /// `name`, `added` (newest first) or `year` (newest first); the id order without it.
    pub sort: Option<String>,
    pub offset: Option<usize>,
    pub limit: Option<usize>,
    /// Only `id`, `kind`, `name` and `year` of each title: every name of a big library for a search box, without the rest.
    pub compact: Option<bool>,
}

/// A title in the list, with how many of its units there are and how many have a file.
#[derive(serde::Serialize)]
pub struct TitleRow {
    #[serde(flatten)]
    pub title: Title,
    pub units: usize,
    pub on_disk: usize,
    /// Units without a file that the user marked as owned elsewhere (`Unit::owned_elsewhere`).
    pub owned: usize,
}

pub struct Engine {
    pub ix: Arc<dyn DynIndexer>,
    pub meta: Arc<dyn Metadata>,
    /// One search or RSS grab at a time, so two of them cannot grab the same unit.
    // ponytail: one global search lock; per-title locks if searches queue up noticeably.
    search: tokio::sync::Mutex<()>,
    /// Queue changes (grab, poll, remove) one at a time.
    queue: tokio::sync::Mutex<()>,
    running: Mutex<HashSet<Job>>,
    /// Wakes the poll loop when something was grabbed.
    pub wake: tokio::sync::Notify,
    /// One library scan at a time.
    pub(crate) scan: tokio::sync::Mutex<()>,
    /// Libraries whose files are being probed in the background, and the gate that lets one library probe at a time.
    pub(crate) probing: Mutex<HashSet<u64>>,
    pub(crate) probe_gate: tokio::sync::Mutex<()>,
}

impl Engine {
    pub fn new(ix: Arc<dyn DynIndexer>, meta: Arc<dyn Metadata>) -> Arc<Self> {
        Arc::new(Self {
            ix,
            meta,
            search: tokio::sync::Mutex::new(()),
            queue: tokio::sync::Mutex::new(()),
            running: Mutex::default(),
            wake: tokio::sync::Notify::new(),
            scan: tokio::sync::Mutex::new(()),
            probing: Mutex::default(),
            probe_gate: tokio::sync::Mutex::new(()),
        })
    }

    fn dl(sh: &Shared) -> Res<Arc<dyn DynDownloader>> {
        sh.ext::<DlSlot>().get()
    }

    // ------------------------------------------------------------ settings records

    pub fn save_library(sh: &Shared, mut l: Library) -> Res<u64> {
        if !l.root.is_absolute() {
            return Err("the library folder must be an absolute path".into());
        }
        let (f, n) = Library::default_templates(l.kind);
        if l.folder_template.trim().is_empty() {
            l.folder_template = f.into();
        }
        if l.file_template.trim().is_empty() {
            l.file_template = n.into();
        }
        if l.id != 0 {
            let old = sh.db.get::<Library>(l.id)?.ok_or("no such library")?;
            if old.kind != l.kind && sh.db.all::<Title>()?.iter().any(|t| t.library == l.id) {
                return Err("titles use this library; its kind cannot change".into());
            }
        }
        match l.mode {
            nocturne_core::server::LibraryMode::Managed => std::fs::create_dir_all(&l.root)
                .map_err(|e| format!("{}: {e}", l.root.display()))?,
            nocturne_core::server::LibraryMode::Existing if !l.root.is_dir() => {
                return Err(format!("{} is not an existing folder", l.root.display()));
            }
            _ => {}
        }
        sh.db.put(&mut l)
    }

    pub fn delete_library(sh: &Shared, id: u64) -> Res<()> {
        if sh.db.all::<Title>()?.iter().any(|t| t.library == id) {
            return Err("in use: titles are stored in this library".into());
        }
        sh.db.delete::<Library>(&[id])
    }

    pub fn save_profile(sh: &Shared, mut p: Profile) -> Res<u64> {
        if p.allowed.is_empty() {
            return Err("allow at least one quality".into());
        }
        let fits = nocturne_arr_types::Quality::for_kind(p.kind);
        if let Some(q) = p.allowed.iter().find(|q| !fits.contains(q)) {
            return Err(format!("{} does not fit this kind of media", q.label()));
        }
        if !p.allowed.contains(&p.cutoff) {
            return Err("the cutoff must be one of the allowed qualities".into());
        }
        sh.db.put(&mut p)
    }

    pub fn delete_profile(sh: &Shared, id: u64) -> Res<()> {
        if sh.db.all::<Title>()?.iter().any(|t| t.profile == id) {
            return Err("in use: titles use this profile".into());
        }
        sh.db.delete::<Profile>(&[id])
    }

    /// `key`: `None` keeps the stored one, `Some("")` deletes it.
    pub fn save_indexer(sh: &Shared, mut def: IndexerDef, key: Option<&str>) -> Res<u64> {
        let u = def.url.trim();
        if !(u.starts_with("http://") || u.starts_with("https://")) {
            return Err("the indexer address must start with http:// or https://".into());
        }
        if def.name.trim().is_empty() {
            return Err("give the indexer a name".into());
        }
        let id = sh.db.put(&mut def)?;
        match key {
            Some("") => sh.secrets.set(&indexer_key(id), None)?,
            Some(k) => sh.secrets.set(&indexer_key(id), Some(k))?,
            None => {}
        }
        Ok(id)
    }

    pub fn delete_indexer(sh: &Shared, id: u64) -> Res<()> {
        sh.db.delete::<IndexerDef>(&[id])?;
        let _ = sh.secrets.set(&indexer_key(id), None);
        Ok(())
    }

    pub async fn test_indexer(&self, sh: &Shared, id: u64) -> Res<Caps> {
        let def = sh.db.get::<IndexerDef>(id)?.ok_or("no such indexer")?;
        let key = sh.secrets.get(&indexer_key(id));
        self.ix
            .caps(&def, key.as_deref())
            .await
            .map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------ titles

    pub fn units_of(sh: &Shared, title: u64) -> Res<Vec<Unit>> {
        // ponytail: a pass over the units table that parses only the records of this title (about 10 ms for 150,000 units); a per-title index when that is too slow.
        let mut out = vec![];
        sh.db.each_raw::<Unit>(|b| {
            if crate::db::field_u64(b, "title") == Some(title)
                && let Ok(u) = serde_json::from_slice(b)
            {
                out.push(u);
            }
        })?;
        Ok(out)
    }

    /// Units, units with a file and units owned elsewhere, per title, without parsing the records (`file` is the last field of a unit).
    pub fn unit_counts(sh: &Shared) -> Res<std::collections::HashMap<u64, (usize, usize, usize)>> {
        let mut count: std::collections::HashMap<u64, (usize, usize, usize)> = Default::default();
        sh.db.each_raw::<Unit>(|b| {
            let t = crate::db::field_u64(b, "title")
                .or_else(|| serde_json::from_slice::<Unit>(b).ok().map(|u| u.title));
            if let Some(t) = t {
                let c = count.entry(t).or_default();
                c.0 += 1;
                let bare = b.ends_with(b"\"file\":null}");
                c.1 += usize::from(!bare);
                c.2 += usize::from(bare && contains(b, b"\"owned_elsewhere\":true"));
            }
        })?;
        Ok(count)
    }

    /// The titles list: filtered by kind, name and state, sorted, and cut to a page (all of them without a `limit`). The first number is how many titles matched before the cut.
    pub fn title_rows(sh: &Shared, q: &TitleQuery) -> Res<(usize, Vec<TitleRow>)> {
        let count = Self::unit_counts(sh)?;
        let needle =
            q.q.as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_lowercase);
        let mut rows: Vec<TitleRow> = sh
            .db
            .all::<Title>()?
            .into_iter()
            .filter(|t| q.kind.is_none_or(|k| t.kind == k))
            .filter(|t| {
                needle
                    .as_deref()
                    .is_none_or(|n| t.name.to_lowercase().contains(n))
            })
            .map(|t| {
                let (units, on_disk, owned) = count.get(&t.id).copied().unwrap_or_default();
                TitleRow {
                    title: t,
                    units,
                    on_disk,
                    owned,
                }
            })
            .filter(|r| match q.show.as_deref() {
                Some("missing") => r.title.monitored && r.on_disk + r.owned < r.units.max(1),
                Some("complete") => r.units > 0 && r.on_disk + r.owned == r.units,
                Some("unmonitored") => !r.title.monitored,
                _ => true,
            })
            .collect();
        match q.sort.as_deref() {
            Some("name") => rows.sort_by_cached_key(|r| (r.title.name.to_lowercase(), r.title.id)),
            Some("added") => rows.sort_by_key(|r| std::cmp::Reverse((r.title.added, r.title.id))),
            Some("year") => rows.sort_by_cached_key(|r| {
                (
                    std::cmp::Reverse(r.title.year),
                    r.title.name.to_lowercase(),
                    r.title.id,
                )
            }),
            _ => {}
        }
        let total = rows.len();
        let page = rows
            .into_iter()
            .skip(q.offset.unwrap_or(0))
            .take(q.limit.unwrap_or(usize::MAX))
            .collect();
        Ok((total, page))
    }

    pub fn detail(sh: &Shared, id: u64) -> Res<Option<TitleDetail>> {
        let Some(title) = sh.db.get::<Title>(id)? else {
            return Ok(None);
        };
        Ok(Some(TitleDetail {
            units: Self::units_of(sh, id)?,
            title,
        }))
    }

    async fn fetch_units(&self, t: &Title) -> Res<(nocturne_arr_types::Ids, Vec<Unit>)> {
        if t.kind == MediaKind::Movie {
            return Ok((
                t.ids.clone(),
                vec![Unit {
                    id: 0,
                    title: t.id,
                    name: t.name.clone(),
                    season: None,
                    episode: None,
                    year: t.year,
                    air_date: None,
                    ids: t.ids.clone(),
                    monitored: true,
                    owned_elsewhere: false,
                    file: None,
                }],
            ));
        }
        self.meta.units(t).await
    }

    pub async fn add_title(self: &Arc<Self>, sh: &Shared, n: NewTitle) -> Res<u64> {
        let (id, _) = self.add_title_with(sh, n, true).await?;
        Self::count(sh);
        Ok(id)
    }

    /// [`Self::add_title`] for a caller that adds many titles (a scan) and has asked already whether the title is known: with `scan` it skips that question (it reads every title), writes without an fsync each (see [`crate::db::Db::put_all_lazy`]) and leaves the counters of `/status` to the caller. Returns the id and the units made.
    pub(crate) async fn add_title_with(
        self: &Arc<Self>,
        sh: &Shared,
        n: NewTitle,
        scan: bool,
    ) -> Res<(u64, Vec<Unit>)> {
        let check = !scan;
        let lib = sh.db.get::<Library>(n.library)?.ok_or("no such library")?;
        let prof = sh.db.get::<Profile>(n.profile)?.ok_or("no such profile")?;
        if lib.kind != n.kind || prof.kind != n.kind {
            return Err("the library and the profile must be for the same kind of media".into());
        }
        let dup = if check {
            sh.db.all::<Title>()?.into_iter().find(|t| {
                t.kind == n.kind
                    && ((n.ids.imdb.is_some() && t.ids.imdb == n.ids.imdb)
                        || (n.ids.tmdb.is_some() && t.ids.tmdb == n.ids.tmdb)
                        || (decide::norm(&t.name) == decide::norm(&n.name) && t.year == n.year))
            })
        } else {
            None
        };
        if let Some(d) = dup {
            return Err(format!("already monitored (title {})", d.id));
        }
        let mut t = Title {
            id: 0,
            kind: n.kind,
            name: n.name.trim().into(),
            year: n.year,
            ids: n.ids,
            profile: n.profile,
            library: n.library,
            monitored: n.monitor != Monitor::None,
            added: now(),
            candidates: vec![],
        };
        let (ids, mut units) = self.fetch_units(&t).await?;
        t.ids = ids;
        let id = sh.db.put_all_with(std::slice::from_mut(&mut t), scan)?[0];
        let today = today();
        for u in &mut units {
            u.id = 0;
            u.title = id;
            u.monitored = match &n.monitor {
                Monitor::All => true,
                Monitor::None => false,
                Monitor::Future => u.air_date.as_deref().is_none_or(|d| d > today.as_str()),
                Monitor::Seasons(s) => u.season.is_some_and(|x| s.contains(&x)),
            };
        }
        sh.db.put_all_with(&mut units, scan)?;
        sh.publish(Event::Title(id));
        if n.search {
            let (me, sh) = (self.clone(), sh.clone());
            tokio::spawn(async move {
                let _ = me.search(&sh, id, vec![]).await;
            });
        }
        Ok((id, units))
    }

    /// New units from the provider are added (monitored like the title), known ones updated; none is deleted.
    pub async fn refresh_title(&self, sh: &Shared, id: u64) -> Res<()> {
        let mut t = sh.db.get::<Title>(id)?.ok_or("no such title")?;
        if t.kind == MediaKind::Movie {
            return Ok(());
        }
        let (ids, fresh) = self.meta.units(&t).await?;
        t.ids = ids;
        sh.db.put(&mut t)?;
        let mut have = Self::units_of(sh, id)?;
        let key = |u: &Unit| {
            (
                u.season,
                u.episode,
                if u.episode.is_some() {
                    String::new()
                } else {
                    decide::norm(&u.name)
                },
            )
        };
        let mut add = vec![];
        for f in fresh {
            match have.iter_mut().find(|h| key(h) == key(&f)) {
                Some(h) => {
                    h.name = f.name;
                    h.air_date = f.air_date;
                    h.year = f.year;
                    h.ids = f.ids;
                }
                None => add.push(Unit {
                    title: id,
                    monitored: t.monitored,
                    ..f
                }),
            }
        }
        sh.db.put_all(&mut have)?;
        sh.db.put_all(&mut add)?;
        sh.publish(Event::Title(id));
        Self::count(sh);
        Ok(())
    }

    /// Forget a title and its units; its downloads go too. Imported files stay where they are.
    pub async fn remove_title(&self, sh: &Shared, id: u64) -> Res<()> {
        let _q = self.queue.lock().await;
        for g in sh
            .db
            .all::<Grab>()?
            .into_iter()
            .filter(|g| g.title == id && active(g))
        {
            if let Ok(dl) = Self::dl(sh) {
                let _ = dl.remove(&g.torrent, true).await;
            }
            sh.db.delete::<Grab>(&[g.id])?;
        }
        let units: Vec<u64> = Self::units_of(sh, id)?.iter().map(|u| u.id).collect();
        sh.db.delete::<Unit>(&units)?;
        sh.db.delete::<Title>(&[id])?;
        sh.publish(Event::Title(id));
        Self::count(sh);
        Ok(())
    }

    pub fn monitor(sh: &Shared, title: u64, units: &[u64], on: bool) -> Res<()> {
        if units.is_empty() {
            let mut t = sh.db.get::<Title>(title)?.ok_or("no such title")?;
            t.monitored = on;
            sh.db.put(&mut t)?;
        } else {
            let mut us: Vec<Unit> = Self::units_of(sh, title)?
                .into_iter()
                .filter(|u| units.contains(&u.id))
                .collect();
            for u in &mut us {
                u.monitored = on;
            }
            sh.db.put_all(&mut us)?;
        }
        sh.publish(Event::Title(title));
        Self::count(sh);
        Ok(())
    }

    /// "Mark as already on my device": flag (or clear) units as owned elsewhere. `units` empty = every unit without a file (to set) or every flagged unit (to clear), narrowed to `season` when given. A unit with a file is never flagged. Returns how many units changed.
    pub fn set_owned(
        sh: &Shared,
        title: u64,
        units: &[u64],
        season: Option<u32>,
        owned: bool,
    ) -> Res<usize> {
        sh.db.get::<Title>(title)?.ok_or("no such title")?;
        let mut us: Vec<Unit> = Self::units_of(sh, title)?
            .into_iter()
            .filter(|u| units.is_empty() || units.contains(&u.id))
            .filter(|u| season.is_none_or(|s| u.season == Some(s)))
            .filter(|u| u.owned_elsewhere != owned && (!owned || u.file.is_none()))
            .collect();
        for u in &mut us {
            u.owned_elsewhere = owned;
        }
        sh.db.put_all(&mut us)?;
        sh.publish(Event::Title(title));
        Self::count(sh);
        Ok(us.len())
    }

    // ------------------------------------------------------------ search and grab

    /// Title, profile, all units, and the wanted ones among `units` (all wanted when empty).
    fn targets(
        sh: &Shared,
        title: u64,
        units: &[u64],
    ) -> Res<(Title, Profile, Vec<Unit>, Vec<u64>)> {
        let t = sh.db.get::<Title>(title)?.ok_or("no such title")?;
        let p = sh
            .db
            .get::<Profile>(t.profile)?
            .ok_or("the title's profile is gone")?;
        let all = Self::units_of(sh, title)?;
        let today = today();
        let wanted = all
            .iter()
            .filter(|u| units.is_empty() || units.contains(&u.id))
            .filter(|u| decide::wants(u, &p, &today))
            .filter(|u| u.file.is_some() || !on_source(sh, &t, u))
            .map(|u| u.id)
            .collect();
        Ok((t, p, all, wanted))
    }

    async fn find(&self, sh: &Shared, t: &Title, all: &[Unit], wanted: &[u64]) -> Vec<Release> {
        let targets: Vec<&Unit> = all.iter().filter(|u| wanted.contains(&u.id)).collect();
        let queries = decide::queries(t, &targets);
        let mut defs: Vec<IndexerDef> = sh
            .db
            .all::<IndexerDef>()
            .unwrap_or_default()
            .into_iter()
            .filter(|d| d.enabled && d.kinds.contains(&t.kind))
            .collect();
        defs.sort_by_key(|d| d.priority);
        let mut out: Vec<Release> = vec![];
        for d in &defs {
            let key = sh.secrets.get(&indexer_key(d.id));
            for q in &queries {
                match self.ix.search(d, key.as_deref(), q).await {
                    Ok(rs) => {
                        for r in rs {
                            if !out
                                .iter()
                                .any(|o| o.indexer_id == r.indexer_id && o.guid == r.guid)
                            {
                                out.push(r);
                            }
                        }
                    }
                    Err(e) => crate::slog!("indexer {}: {e}", d.name),
                }
            }
        }
        out
    }

    fn evaluate(
        sh: &Shared,
        t: &Title,
        p: &Profile,
        all: &[Unit],
        wanted: &[u64],
        rels: Vec<Release>,
    ) -> Res<Vec<Candidate>> {
        let block = sh.db.all::<BlockEntry>()?;
        let grabs = sh.db.all::<Grab>()?;
        Ok(decide::evaluate(
            t,
            p,
            all,
            wanted,
            rels,
            &block,
            &grabs,
            &today(),
        ))
    }

    /// Interactive search.
    pub async fn releases(&self, sh: &Shared, title: u64, units: &[u64]) -> Res<Vec<Candidate>> {
        let (t, p, all, wanted) = Self::targets(sh, title, units)?;
        // Interactive search also looks for what is not wanted (the user may want it anyway).
        let asked: Vec<u64> = if units.is_empty() {
            all.iter().map(|u| u.id).collect()
        } else {
            units.to_vec()
        };
        let rels = self
            .find(
                sh,
                &t,
                &all,
                if wanted.is_empty() { &asked } else { &wanted },
            )
            .await;
        let mut c = Self::evaluate(sh, &t, &p, &all, &asked, rels)?;
        c.sort_by_key(|c| {
            (
                !c.rejections.is_empty(),
                std::cmp::Reverse(decide::score(&c.release, &p)),
            )
        });
        Ok(c)
    }

    /// Automatic search: grab the best acceptable releases. Returns how many were grabbed.
    pub async fn search(&self, sh: &Shared, title: u64, units: Vec<u64>) -> Res<usize> {
        if !sh.cfg().library.auto_search {
            return Err("Downloads are off".into());
        }
        let _one = self.search.lock().await;
        let (t, p, all, wanted) = Self::targets(sh, title, &units)?;
        if wanted.is_empty() {
            return Ok(0);
        }
        let rels = self.find(sh, &t, &all, &wanted).await;
        self.grab_best(sh, &t, &p, &all, &wanted, rels).await
    }

    async fn grab_best(
        &self,
        sh: &Shared,
        t: &Title,
        p: &Profile,
        all: &[Unit],
        wanted: &[u64],
        rels: Vec<Release>,
    ) -> Res<usize> {
        let ok: Vec<(Release, Vec<u64>)> = Self::evaluate(sh, t, p, all, wanted, rels)?
            .into_iter()
            .filter(|c| c.rejections.is_empty())
            .map(|c| (c.release, c.units))
            .collect();
        let mut n = 0;
        for (rel, units) in decide::choose(ok, p) {
            match self.grab(sh, t, rel, units).await {
                Ok(_) => n += 1,
                Err(e) => crate::slog!("grab for {}: {e}", t.name),
            }
        }
        Ok(n)
    }

    /// The user's pick from the interactive search: only the protocol and the blocklist still refuse it.
    pub async fn grab_manual(&self, sh: &Shared, title: u64, rel: Release) -> Res<u64> {
        let t = sh.db.get::<Title>(title)?.ok_or("no such title")?;
        let all = Self::units_of(sh, title)?;
        let units =
            decide::units_for(&rel, &t, &all).ok_or("this release does not match the title")?;
        if rel.protocol == nocturne_arr_types::Protocol::Usenet {
            return Err(
                "Usenet releases need a Usenet download client, which NOCTURNE does not have yet"
                    .into(),
            );
        }
        if decide::blocked(&rel, t.id, &sh.db.all::<BlockEntry>()?) {
            return Err("this release is on the blocklist".into());
        }
        self.grab(sh, &t, rel, units).await
    }

    async fn grab(&self, sh: &Shared, t: &Title, rel: Release, units: Vec<u64>) -> Res<u64> {
        let dl = Self::dl(sh)?;
        let src = match &rel.link {
            Link::Magnet(m) => TorrentSource::Magnet(m.clone()),
            Link::Url(u) => {
                let def = sh
                    .db
                    .get::<IndexerDef>(rel.indexer_id)?
                    .ok_or("the indexer is gone")?;
                let key = sh.secrets.get(&indexer_key(def.id));
                self.ix
                    .fetch(&def, key.as_deref(), u)
                    .await
                    .map_err(|e| e.to_string())?
            }
        };
        let dir = sh
            .cfg()
            .downloads
            .dir_or_default()
            .unwrap_or_else(|| sh.paths.data.join("downloads"));
        let _q = self.queue.lock().await;
        let torrent = dl
            .add(
                src,
                AddOptions {
                    save_path: dir.join(kind_dir(t.kind)),
                    category: format!("nocturne-{}", kind_tag(t.kind)),
                    paused: false,
                },
            )
            .await
            .map_err(|e| e.to_string())?;
        let mut g = Grab {
            id: 0,
            title: t.id,
            units,
            release: rel,
            torrent,
            state: GrabState::Downloading,
            added: now(),
            done: 0,
            progress_at: now(),
            seeding_since: None,
            message: None,
            details: None,
        };
        let id = sh.db.put(&mut g)?;
        history(sh, &g, HistoryEvent::Grabbed, "")?;
        self.wake.notify_one();
        Ok(id)
    }

    // ------------------------------------------------------------ queue

    pub async fn queue(sh: &Shared, list: Option<&[TorrentStatus]>) -> Res<Vec<QueueItem>> {
        let titles = sh.db.all::<Title>()?;
        Ok(sh
            .db
            .all::<Grab>()?
            .into_iter()
            .filter(|g| {
                matches!(
                    g.state,
                    GrabState::Downloading | GrabState::Seeding | GrabState::ImportBlocked
                )
            })
            .map(|g| QueueItem {
                title_name: titles
                    .iter()
                    .find(|t| t.id == g.title)
                    .map(|t| t.name.clone())
                    .unwrap_or_default(),
                status: list.and_then(|l| l.iter().find(|s| s.id == g.torrent).cloned()),
                grab: g,
            })
            .collect())
    }

    pub async fn queue_live(sh: &Shared) -> Res<Vec<QueueItem>> {
        let list = match Self::dl(sh) {
            Ok(dl) => dl.list().await.ok(),
            Err(_) => None,
        };
        Self::queue(sh, list.as_deref()).await
    }

    /// One pass over the active grabs. Returns whether any is still active.
    pub async fn poll(self: &Arc<Self>, sh: &Shared) -> Res<bool> {
        let grabs: Vec<Grab> = sh.db.all::<Grab>()?.into_iter().filter(active).collect();
        if grabs.is_empty() {
            return Ok(false);
        }
        let dl = Self::dl(sh)?;
        let list = dl.list().await.map_err(|e| e.to_string())?;
        let cfg = sh.cfg().downloads;
        let mut research = vec![];
        {
            let _q = self.queue.lock().await;
            for mut g in grabs {
                // Re-read: a route may have removed it meanwhile.
                if sh.db.get::<Grab>(g.id)?.is_none() {
                    continue;
                }
                let st = list.iter().find(|s| s.id == g.torrent);
                let t = now();
                if let Some(s) = st
                    && s.done > g.done
                {
                    g.done = s.done;
                    g.progress_at = t;
                }
                match decide::check(&g, st, t, cfg.seed_ratio, cfg.seed_hours) {
                    Verdict::Wait => {}
                    Verdict::Completed => {
                        let st = st.cloned().ok_or("no status")?;
                        let placed = self.import(sh, &mut g, &st)?;
                        Self::settle(sh, &mut g, &st, &placed).await;
                    }
                    Verdict::Failed(why) => {
                        let _ = dl.remove(&g.torrent, true).await;
                        block(sh, &g, &why)?;
                        g.state = GrabState::Failed;
                        g.message = Some(why.clone());
                        history(sh, &g, HistoryEvent::DownloadFailed, &why)?;
                        research.push((g.title, g.units.clone()));
                    }
                    Verdict::SeedingDone => {
                        let _ = dl.remove(&g.torrent, true).await;
                        g.state = GrabState::Done;
                    }
                }
                sh.db.put(&mut g)?;
            }
        }
        for (title, units) in research {
            let (me, sh) = (self.clone(), sh.clone());
            tokio::spawn(async move {
                let _ = me.search(&sh, title, units).await;
            });
        }
        let q = Self::queue(sh, Some(&list)).await?;
        let (down, up) = list
            .iter()
            .fold((0, 0), |(d, u), s| (d + s.down_rate, u + s.up_rate));
        {
            let c = sh.ext::<crate::api::Counters>();
            let mut c = c.0.lock().unwrap();
            c.2 = q
                .iter()
                .filter(|i| i.grab.state == GrabState::Downloading)
                .count();
            (c.3, c.4) = (down, up);
        }
        let still = !q.is_empty();
        sh.publish(Event::Queue(q));
        Ok(still)
    }

    /// Import a finished download: plan, place, record. Partial imports keep what worked; the rest stays wanted.
    /// Returns the `(source, library copy)` pairs it placed.
    fn import(
        &self,
        sh: &Shared,
        g: &mut Grab,
        st: &TorrentStatus,
    ) -> Res<Vec<(PathBuf, PathBuf)>> {
        let t = sh.db.get::<Title>(g.title)?.ok_or("the title is gone")?;
        let lib = sh
            .db
            .get::<Library>(t.library)?
            .ok_or("the library is gone")?;
        let mut units: Vec<Unit> = Self::units_of(sh, t.id)?
            .into_iter()
            .filter(|u| g.units.contains(&u.id))
            .collect();
        let files: Vec<_> = st
            .files
            .iter()
            .map(|f| (st.save_path.join(&f.path), f.size))
            .collect();
        let ix = self.ix.clone();
        // The provider's episode list: absolute numbers of a batch count through it.
        let all = Self::units_of(sh, t.id)?;
        let plan = import::plan_in(&t, &lib, &units, &all, &g.release.parsed, &files, &|n| {
            ix.parse(n)
        });
        let mut problems: Vec<String> = vec![];
        let (mut imported, mut upgraded) = (0, false);
        let mut pairs = vec![];
        for u in &mut units {
            let moves: Vec<_> = plan.moves.iter().filter(|m| m.unit == u.id).collect();
            if moves.is_empty() {
                continue;
            }
            // A file a scan found is the user's: never replaced or retired (rule 3); only NOCTURNE's own imports are.
            let old: Vec<_> = u
                .file
                .as_ref()
                .filter(|f| !f.found)
                .map(|f| f.paths.clone())
                .unwrap_or_default();
            let managed: HashSet<_> = old.iter().cloned().collect();
            let mut placed = vec![];
            let mut size = 0;
            for m in &moves {
                match import::place(&lib.root, m, &managed) {
                    Ok(()) => {
                        placed.push(m.dest.clone());
                        pairs.push((m.src.clone(), m.dest.clone()));
                        size += std::fs::metadata(&m.dest).map_or(0, |x| x.len());
                    }
                    Err(e) => problems.push(e),
                }
            }
            if placed.len() < moves.len() {
                // Keep the old record; the newly placed files are NOCTURNE's too, so remember them for the next try.
                continue;
            }
            import::retire(&lib.root, &old, &placed);
            upgraded |= u.file.is_some();
            u.file = Some(FileRecord {
                paths: placed,
                quality: g.release.parsed.quality,
                revision: g.release.parsed.revision(),
                size,
                release: g.release.title.clone(),
                imported: now(),
                found: false,
            });
            u.owned_elsewhere = false;
            imported += 1;
        }
        sh.db.put_all(&mut units)?;
        let (mut msg, details) = import::report(&units, &plan, &problems);
        g.details = details.clone();
        if imported == 0 {
            g.state = GrabState::ImportBlocked;
            if msg.is_empty() {
                msg = "nothing to import".into();
            }
            g.message = Some(msg.clone());
            history(
                sh,
                g,
                HistoryEvent::ImportFailed,
                details.as_deref().unwrap_or(&msg),
            )?;
        } else {
            g.state = GrabState::Seeding;
            g.seeding_since = Some(now());
            g.message = (!msg.is_empty()).then(|| msg.clone());
            history(
                sh,
                g,
                if upgraded {
                    HistoryEvent::Upgraded
                } else {
                    HistoryEvent::Imported
                },
                "",
            )?;
            if !msg.is_empty() {
                history(
                    sh,
                    g,
                    HistoryEvent::ImportFailed,
                    details.as_deref().unwrap_or(&msg),
                )?;
            }
        }
        sh.publish(Event::Title(t.id));
        Self::count(sh);
        Ok(pairs)
    }

    /// Apply `[downloads] after_download` to a grab whose import just ran. The import is done first, so it never loses its source. A blocked import is only stopped (never removed), so a retry still finds the files. `placed` is empty unless the import was clean.
    async fn settle(sh: &Shared, g: &mut Grab, st: &TorrentStatus, placed: &[(PathBuf, PathBuf)]) {
        let c = sh.cfg().downloads;
        let Ok(dl) = Self::dl(sh) else { return };
        match (c.after_download, g.state) {
            (AfterDownload::Seed, _) => {}
            (AfterDownload::Stop, GrabState::ImportBlocked) => {
                let _ = dl.pause(&g.torrent).await;
            }
            (mode, GrabState::Seeding) => {
                Self::finish(&*dl, g, mode).await;
                let clean = g.state == GrabState::Done && g.message.is_none();
                if clean && mode == AfterDownload::Remove && c.delete_files_after_import {
                    for (src, dest) in placed {
                        delete_copied_source(&st.save_path, src, dest);
                    }
                }
            }
            _ => {}
        }
    }

    /// Stop seeding (`Stop`) or drop the torrent from the engine keeping its files (`Remove`); the grab is then `Done`. A failed call leaves the grab as it was.
    async fn finish(dl: &dyn DynDownloader, g: &mut Grab, mode: AfterDownload) {
        let r = match mode {
            AfterDownload::Seed => return,
            AfterDownload::Stop => dl.pause(&g.torrent).await,
            AfterDownload::Remove => dl.remove(&g.torrent, false).await,
        };
        if r.is_ok() {
            g.state = GrabState::Done;
        }
    }

    /// Per-torrent override and "Apply to current torrents": `mode` for one grab (`only`) or every imported grab still seeding. Returns how many changed.
    pub async fn stop_seeding(
        self: &Arc<Self>,
        sh: &Shared,
        only: Option<u64>,
        mode: AfterDownload,
    ) -> Res<usize> {
        let dl = Self::dl(sh)?;
        let _q = self.queue.lock().await;
        let mut n = 0;
        for mut g in sh.db.all::<Grab>()? {
            if only.is_some_and(|i| i != g.id) {
                continue;
            }
            if g.state == GrabState::Seeding {
                Self::finish(&*dl, &mut g, mode).await;
                if g.state == GrabState::Done {
                    sh.db.put(&mut g)?;
                    n += 1;
                }
            } else if only.is_some() {
                return Err("only an imported torrent that is still seeding can be stopped".into());
            }
        }
        if only.is_some() && n == 0 {
            return Err("the torrent could not be stopped".into());
        }
        Self::count(sh);
        self.wake.notify_one();
        Ok(n)
    }

    pub async fn remove_grab(
        self: &Arc<Self>,
        sh: &Shared,
        id: u64,
        blocklist: bool,
        search: bool,
    ) -> Res<()> {
        let g = {
            let _q = self.queue.lock().await;
            let g = sh.db.get::<Grab>(id)?.ok_or("no such grab")?;
            if let Ok(dl) = Self::dl(sh) {
                let _ = dl.remove(&g.torrent, true).await;
            }
            if blocklist {
                block(sh, &g, "removed by the user")?;
            }
            sh.db.delete::<Grab>(&[id])?;
            history(sh, &g, HistoryEvent::Removed, "")?;
            g
        };
        if search {
            let (me, sh) = (self.clone(), sh.clone());
            tokio::spawn(async move {
                let _ = me.search(&sh, g.title, g.units).await;
            });
        }
        Ok(())
    }

    pub async fn retry_import(&self, sh: &Shared, id: u64) -> Res<()> {
        let _q = self.queue.lock().await;
        let mut g = sh.db.get::<Grab>(id)?.ok_or("no such grab")?;
        if g.state != GrabState::ImportBlocked {
            return Err("only a grab waiting for an import fix can be retried".into());
        }
        let list = Self::dl(sh)?.list().await.map_err(|e| e.to_string())?;
        let st = list
            .into_iter()
            .find(|s| s.id == g.torrent)
            .ok_or("the torrent is gone")?;
        let placed = self.import(sh, &mut g, &st)?;
        Self::settle(sh, &mut g, &st, &placed).await;
        sh.db.put(&mut g)?;
        Ok(())
    }

    pub async fn pause(sh: &Shared, id: u64, on: bool) -> Res<()> {
        let g = sh.db.get::<Grab>(id)?.ok_or("no such grab")?;
        let dl = Self::dl(sh)?;
        if on {
            dl.pause(&g.torrent).await
        } else {
            dl.resume(&g.torrent).await
        }
        .map_err(|e| e.to_string())
    }

    // ------------------------------------------------------------ jobs

    pub fn jobs(&self, sh: &Shared) -> Vec<JobInfo> {
        let running = self.running.lock().unwrap();
        Job::ALL
            .iter()
            .map(|&j| {
                let last = sh.db.meta(&job_key(j)).ok().flatten();
                JobInfo {
                    job: j,
                    last_run: last,
                    next_run: match last {
                        Some(l) => l + j.interval(),
                        None if j.due(None, sh.started, sh.started) => sh.started,
                        None => sh.started + Job::RssSync.interval(),
                    },
                    running: running.contains(&j),
                    progress: match j {
                        Job::GenerateThumbnails => {
                            *sh.ext::<crate::thumbs::Progress>().0.lock().unwrap()
                        }
                        Job::GenerateTrickplay => {
                            *sh.ext::<crate::trickplay::Progress>().0.lock().unwrap()
                        }
                        _ => None,
                    },
                }
            })
            .collect()
    }

    pub async fn run_job(self: &Arc<Self>, sh: &Shared, j: Job) -> Res<()> {
        if self.running.lock().unwrap().contains(&j) {
            return Ok(());
        }
        let me = self.clone();
        let searching = sh.cfg().library.auto_search;
        self.track(sh, j, async move {
            match j {
                // The master switch ("Find and download media") is off: the three search jobs do nothing.
                Job::RssSync | Job::MissingSearch | Job::UpgradeSearch if !searching => Ok(()),
                Job::RssSync => me.rss_sync(sh).await,
                Job::MissingSearch => me.sweep(sh, false).await,
                Job::UpgradeSearch => me.sweep(sh, true).await,
                Job::RefreshMetadata => me.refresh_all(sh).await,
                Job::LibraryScan => me.scan_all(sh).await,
                Job::GenerateThumbnails => {
                    let r = me.generate_thumbnails(sh).await;
                    me.generate_chapter_images(sh).await.and(r)
                }
                Job::GenerateTrickplay => me.generate_trickplay(sh).await,
                Job::DownloadMissingSubtitles => crate::subs::download_missing(sh).await,
            }
        })
        .await
    }

    /// Scan one library, shown as the `library_scan` job while it runs.
    pub async fn scan_tracked(
        self: &Arc<Self>,
        sh: &Shared,
        id: u64,
    ) -> Res<crate::scan::ScanSummary> {
        let me = self.clone();
        let mut out = None;
        self.track(sh, Job::LibraryScan, async {
            out = Some(me.scan_library(sh, id).await?);
            Ok(())
        })
        .await?;
        self.thumbnails_after_scan(sh);
        out.ok_or_else(|| "the scan did not run".into())
    }

    /// Run `f` as job `j`: flagged running in `/status`, with start and end events. A second run of a running job waits for nothing and does not flag twice.
    async fn track(
        &self,
        sh: &Shared,
        j: Job,
        f: impl std::future::Future<Output = Res<()>>,
    ) -> Res<()> {
        let first = self.running.lock().unwrap().insert(j);
        if first {
            sh.publish(Event::Job(JobEvent {
                job: j,
                running: true,
                message: None,
            }));
            *sh.ext::<crate::api::JobSlot>().0.lock().unwrap() = self.jobs(sh);
        }
        let r = f.await;
        if !first {
            return r;
        }
        self.running.lock().unwrap().remove(&j);
        let _ = sh.db.set_meta(&job_key(j), now());
        *sh.ext::<crate::api::JobSlot>().0.lock().unwrap() = self.jobs(sh);
        sh.publish(Event::Job(JobEvent {
            job: j,
            running: false,
            message: r.as_ref().err().cloned(),
        }));
        r
    }

    async fn rss_sync(&self, sh: &Shared) -> Res<()> {
        let _one = self.search.lock().await;
        let defs: Vec<IndexerDef> = sh
            .db
            .all::<IndexerDef>()?
            .into_iter()
            .filter(|d| d.enabled)
            .collect();
        let titles: Vec<Title> = sh
            .db
            .all::<Title>()?
            .into_iter()
            .filter(|t| t.monitored)
            .collect();
        for d in &defs {
            let key = sh.secrets.get(&indexer_key(d.id));
            for &kind in &d.kinds {
                if !titles.iter().any(|t| t.kind == kind) {
                    continue;
                }
                let rels = match self.ix.rss(d, key.as_deref(), kind).await {
                    Ok(r) => r,
                    Err(e) => {
                        crate::slog!("RSS of {}: {e}", d.name);
                        continue;
                    }
                };
                for t in titles.iter().filter(|t| t.kind == kind) {
                    let (t, p, all, wanted) = Self::targets(sh, t.id, &[])?;
                    if wanted.is_empty() {
                        continue;
                    }
                    let mine: Vec<Release> = rels
                        .iter()
                        .filter(|r| decide::units_for(r, &t, &all).is_some())
                        .cloned()
                        .collect();
                    if !mine.is_empty() {
                        self.grab_best(sh, &t, &p, &all, &wanted, mine).await?;
                    }
                }
            }
        }
        Ok(())
    }

    /// Missing search (units without a file) or upgrade search (units with one, below the cutoff).
    async fn sweep(&self, sh: &Shared, upgrades: bool) -> Res<()> {
        for t in sh.db.all::<Title>()?.into_iter().filter(|t| t.monitored) {
            let units: Vec<u64> = Self::units_of(sh, t.id)?
                .into_iter()
                .filter(|u| u.file.is_some() == upgrades)
                .map(|u| u.id)
                .collect();
            if !units.is_empty() {
                self.search(sh, t.id, units).await?;
            }
        }
        Ok(())
    }

    async fn refresh_all(self: &Arc<Self>, sh: &Shared) -> Res<()> {
        // Details and artwork of the library folders too, misses included: this job is an explicit refresh.
        self.refresh_art_all(sh, true).await?;
        for t in sh
            .db
            .all::<Title>()?
            .into_iter()
            .filter(|t| t.kind != MediaKind::Movie)
        {
            if let Err(e) = self.refresh_title(sh, t.id).await {
                crate::slog!("refresh {}: {e}", t.name);
            }
        }
        Ok(())
    }

    /// Title and missing counters for `/status`.
    pub fn count(sh: &Shared) {
        let titles = sh.db.all::<Title>().unwrap_or_default();
        let profiles = sh.db.all::<Profile>().unwrap_or_default();
        let today = today();
        // Profile of each title that is monitored: a title that is off has no wanted units.
        let by_title: std::collections::HashMap<u64, u64> = titles
            .iter()
            .filter(|t| t.monitored)
            .map(|t| (t.id, t.profile))
            .collect();
        let (mut missing, mut without_file) = (0, 0);
        let _ = sh.db.each_raw::<Unit>(|b| {
            // A unit with a file is never missing: skip it without parsing.
            if !b.ends_with(b"\"file\":null}") {
                return;
            }
            without_file += 1;
            if let Ok(u) = serde_json::from_slice::<Unit>(b)
                && u.file.is_none()
                && by_title
                    .get(&u.title)
                    .and_then(|pr| profiles.iter().find(|p| p.id == *pr))
                    .is_some_and(|p| decide::wants(&u, p, &today))
            {
                missing += 1;
            }
        });
        let c = sh.ext::<crate::api::Counters>();
        let mut c = c.0.lock().unwrap();
        (c.0, c.1, c.5) = (titles.len(), missing, without_file);
    }

    /// The background loops: poll the queue every 2 s while something is active (else sleep until a grab wakes it), run each job when due. End when `stop` turns true or the server stops.
    pub fn spawn_loops(self: &Arc<Self>, sh: &Shared, stop: tokio::sync::watch::Receiver<bool>) {
        let (me, sh1, mut stop1) = (self.clone(), sh.clone(), stop.clone());
        tokio::spawn(async move {
            loop {
                let active = me.poll(&sh1).await.unwrap_or(false);
                let pause = async {
                    if active {
                        tokio::time::sleep(std::time::Duration::from_secs(2)).await
                    } else {
                        me.wake.notified().await
                    }
                };
                tokio::select! {
                    () = pause => {}
                    _ = stop1.wait_for(|s| *s) => return,
                    () = sh1.stopped() => return,
                }
            }
        });
        let (me, sh2, mut stop2) = (self.clone(), sh.clone(), stop);
        tokio::spawn(async move {
            loop {
                let t = now();
                for j in Job::ALL {
                    let last = sh2.db.meta(&job_key(j)).ok().flatten();
                    if j.due(last, sh2.started, t) {
                        if matches!(
                            j,
                            Job::LibraryScan
                                | Job::GenerateThumbnails
                                | Job::GenerateTrickplay
                                | Job::DownloadMissingSubtitles
                        ) {
                            // A first scan of a big folder takes long (details, ffprobe): the other jobs do not wait for it.
                            let (me, sh) = (me.clone(), sh2.clone());
                            tokio::spawn(async move {
                                let _ = me.run_job(&sh, j).await;
                            });
                        } else {
                            let _ = me.run_job(&sh2, j).await;
                        }
                    }
                }
                Self::count(&sh2);
                let next = me
                    .jobs(&sh2)
                    .iter()
                    .map(|i| i.next_run)
                    .min()
                    .unwrap_or(t + 900);
                let wait = next.saturating_sub(now()).clamp(5, 900);
                tokio::select! {
                    () = tokio::time::sleep(std::time::Duration::from_secs(wait)) => {}
                    _ = stop2.wait_for(|s| *s) => return,
                    () = sh2.stopped() => return,
                }
            }
        });
    }
}

/// Delete the downloaded `src` after `dest` was copied from it: only when `src` lies in the torrent's own folder, `dest` exists with the same size, and the two are different files (a hardlink shares its data with the library, so there is nothing to delete).
fn delete_copied_source(save_path: &Path, src: &Path, dest: &Path) {
    let (Ok(a), Ok(b)) = (std::fs::metadata(src), std::fs::metadata(dest)) else {
        return;
    };
    #[cfg(unix)]
    let linked = {
        use std::os::unix::fs::MetadataExt;
        (a.dev(), a.ino()) == (b.dev(), b.ino())
    };
    #[cfg(not(unix))]
    let linked = true; // ponytail: can't tell a link from a copy here, never delete
    if src.starts_with(save_path) && !linked && a.len() == b.len() {
        let _ = std::fs::remove_file(src);
    }
}

fn active(g: &Grab) -> bool {
    matches!(g.state, GrabState::Downloading | GrabState::Seeding)
}

fn history(sh: &Shared, g: &Grab, event: HistoryEvent, msg: &str) -> Res<()> {
    let mut h = HistoryEntry {
        id: 0,
        at: now(),
        title: g.title,
        units: g.units.clone(),
        event,
        release: g.release.title.clone(),
        quality: g.release.parsed.quality,
        indexer: g.release.indexer.clone(),
        message: msg.into(),
    };
    sh.db.put(&mut h)?;
    sh.publish(Event::History(h));
    Ok(())
}

fn block(sh: &Shared, g: &Grab, reason: &str) -> Res<()> {
    let mut b = BlockEntry {
        id: 0,
        at: now(),
        title: g.title,
        release: g.release.title.clone(),
        indexer_id: g.release.indexer_id,
        guid: g.release.guid.clone(),
        info_hash: g.release.info_hash.clone(),
        reason: reason.into(),
    };
    sh.db.put(&mut b)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `units_of`, `unit_counts` and `count` read a stored unit's bytes without parsing it: the `title` field near the start, a `file` that is last. A change to `Unit` that moves either must fail here.
    #[test]
    fn a_stored_unit_keeps_its_title_first_and_its_file_last() {
        let mut u = crate::fake::unit("Chapter 1", Some(1), Some(1), "2020-01-01");
        // An old record without the flag still reads (migration).
        let old = br#"{"id":1,"title":2,"name":"x","season":null,"episode":null,"year":null,"air_date":null,"ids":{},"monitored":true,"file":null}"#;
        assert!(
            !serde_json::from_slice::<nocturne_core::server::Unit>(old)
                .unwrap()
                .owned_elsewhere
        );
        (u.id, u.title) = (7, 4242);
        let none = serde_json::to_vec(&u).unwrap();
        assert_eq!(crate::db::field_u64(&none, "title"), Some(4242));
        assert!(none.ends_with(b"\"file\":null}"));
        u.file = Some(nocturne_core::server::FileRecord {
            paths: vec!["/m/a.mkv".into()],
            quality: Default::default(),
            revision: 0,
            size: 1,
            release: "a.mkv".into(),
            imported: 1,
            found: true,
        });
        let some = serde_json::to_vec(&u).unwrap();
        assert_eq!(crate::db::field_u64(&some, "title"), Some(4242));
        assert!(!some.ends_with(b"\"file\":null}"));
    }

    #[test]
    fn only_a_verified_copy_is_deleted_never_a_hardlink() {
        let d = tempfile::tempdir().unwrap();
        let dl = d.path().join("dl");
        std::fs::create_dir_all(&dl).unwrap();
        let src = dl.join("a.mkv");
        std::fs::write(&src, b"data").unwrap();
        let (link, copy, short) = (
            d.path().join("link"),
            d.path().join("copy"),
            d.path().join("s"),
        );
        std::fs::hard_link(&src, &link).unwrap();
        std::fs::copy(&src, &copy).unwrap();
        std::fs::write(&short, b"da").unwrap();
        delete_copied_source(&dl, &src, &link);
        delete_copied_source(&dl, &src, &short);
        delete_copied_source(&dl, &src, &d.path().join("missing"));
        delete_copied_source(&d.path().join("elsewhere"), &src, &copy);
        assert!(
            src.exists(),
            "hardlink, short copy, missing copy, foreign folder"
        );
        delete_copied_source(&dl, &src, &copy);
        assert!(!src.exists(), "a verified copy");
        assert_eq!(std::fs::read(&link).unwrap(), b"data");
    }
}
