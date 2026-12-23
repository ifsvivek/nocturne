//! Library scan: what is already in a library folder becomes titles with their files, and the gateway serves it.
//!
//! One scan of a library: walk its folder read-only with `nocturne_local` (the app's scanner, naming rules and `.nfo`/sidecar reader) into the server's own index (`<data>/library-index/<library id>/`, never anything in the media folder), add details and artwork from the metadata providers ([`crate::meta::Metadata::enrich`]), ffprobe new files, then match each title folder to a title (ids from `.nfo` or the providers first, then a lookup by name and year) and record its files as found (`FileRecord::found`: never replaced, moved or deleted; an upgrade imports next to them). Folders that match nothing are kept as [`Unmatched`] for a manual match. Music and book libraries are indexed (the gateway serves them) but not matched to titles.
use crate::db::Res;
use crate::library::Engine;
use crate::state::{Shared, now};
use nocturne_arr_types::{Ids, MediaKind, Quality};
use nocturne_core::local::LocalBackend;
use nocturne_core::server::{
    Event, FileRecord, Grab, GrabState, Job, Library, LookupHit, Monitor, NewTitle, Profile,
    ScannedFile, Title, Unit, Unmatched,
};
use nocturne_core::source::SourceId;
use nocturne_local::{Kind, ProviderIds};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

/// Gateway source ids of the server's libraries: above the app's local folders (small numbers) and the gateway's server sources (1 000 000 + id).
pub const SOURCE_BASE: u32 = 2_000_000;

pub fn index_dir(sh: &Shared, library: u64) -> PathBuf {
    sh.paths
        .data
        .join("library-index")
        .join(library.to_string())
}

pub fn source_id(library: u64) -> SourceId {
    SourceId(SOURCE_BASE + library as u32)
}

/// Db meta: 1 while the library's folder cannot be read (unmounted, not there), else 0.
fn offline_key(library: u64) -> String {
    format!("library-offline:{library}")
}

/// Db meta: the folder fingerprint (and naming rules) of the last complete scan.
fn sig_key(library: u64) -> String {
    format!("library-sig:{library}")
}

/// Db meta: the title a folder was matched to by hand, so a rescan puts new files there too.
fn match_key(library: u64, dir: &Path) -> String {
    format!("library-match:{library}:{}", dir.display())
}

/// The library's folder could not be read at its last scan: its titles are kept as they are.
pub fn is_offline(sh: &Shared, library: u64) -> bool {
    sh.db
        .meta(&offline_key(library))
        .ok()
        .flatten()
        .is_some_and(|v| v != 0)
}

/// What one scan did (the `scan` event's `done` data and the route's answer).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ScanSummary {
    pub library: u64,
    /// Media files in the folder.
    pub files: usize,
    pub titles_added: usize,
    /// Units that got (or changed) a found file.
    pub recorded: usize,
    /// Titles that lost a found file (its units are missing again).
    pub cleared: usize,
    /// Units whose file, found or imported, is gone from the folder (their record was dropped; nothing on disk was touched).
    pub gone: usize,
    pub unmatched: usize,
    /// The folder could not be read (not mounted?): nothing was changed.
    pub unavailable: bool,
    /// Titles removed because their files are gone and nothing monitors them.
    pub removed: usize,
    /// Nothing in the folder changed since the last scan, so none was made (only in the `done` event).
    pub unchanged: bool,
}

/// What the store holds, loaded once per scan: which title each recorded file belongs to, and units by title.
pub(crate) struct Have {
    by_path: HashMap<PathBuf, u64>,
    units: HashMap<u64, Vec<Unit>>,
    titles: Titles,
    /// Lazy writes since the scan began (see `Engine::record`).
    lazy: u64,
}

/// Every title, found by id, provider id or name without walking the list: a scan asks for each folder, and walking would cost titles times folders.
#[derive(Default)]
struct Titles {
    all: Vec<Title>,
    at: HashMap<u64, usize>,
    by_name: HashMap<String, Vec<usize>>,
    by_ids: HashMap<(u8, String), Vec<usize>>,
}

impl Titles {
    fn new(all: Vec<Title>) -> Self {
        let mut t = Titles::default();
        for x in all {
            t.push(x);
        }
        t
    }

    fn push(&mut self, t: Title) {
        let n = self.all.len();
        self.at.insert(t.id, n);
        self.by_name.entry(norm(&t.name)).or_default().push(n);
        for k in id_keys(&t.ids) {
            self.by_ids.entry(k).or_default().push(n);
        }
        self.all.push(t);
    }

    fn get(&self, id: u64) -> Option<&Title> {
        self.at.get(&id).map(|&n| &self.all[n])
    }

    /// The first title (lowest id) of this kind that has one of the folder's provider ids, or its name and year: what `known` finds in a list, by lookup.
    fn known(&self, kind: MediaKind, f: &Found) -> Option<&Title> {
        let mut near: Vec<usize> = id_keys(&f.ids)
            .iter()
            .filter_map(|k| self.by_ids.get(k))
            .flatten()
            .chain(self.by_name.get(&norm(&f.name)).into_iter().flatten())
            .copied()
            .collect();
        near.sort_unstable();
        near.dedup();
        near.into_iter()
            .map(|n| &self.all[n])
            .find(|t| matches(t, kind, f))
    }
}

fn id_keys(i: &Ids) -> Vec<(u8, String)> {
    let mut v = vec![];
    if let Some(x) = &i.imdb {
        v.push((0, x.clone()));
    }
    if let Some(x) = i.tmdb {
        v.push((1, x.to_string()));
    }
    if let Some(x) = i.tvdb {
        v.push((2, x.to_string()));
    }
    v
}

impl Have {
    fn load(sh: &Shared) -> Res<Self> {
        let mut h = Have {
            by_path: HashMap::new(),
            units: HashMap::new(),
            titles: Titles::new(sh.db.all()?),
            lazy: 0,
        };
        for u in sh.db.all::<Unit>()? {
            for p in u.file.iter().flat_map(|r| &r.paths) {
                h.by_path.insert(p.clone(), u.title);
            }
            h.units.entry(u.title).or_default().push(u);
        }
        Ok(h)
    }
}

/// A title folder as the names, `.nfo` and the providers describe it.
#[derive(Clone, Debug, PartialEq)]
struct Found {
    path: PathBuf,
    name: String,
    year: Option<u16>,
    ids: Ids,
    files: Vec<ScannedFile>,
    /// Why it cannot be matched at all (no episode numbers in a series library).
    hopeless: Option<String>,
}

fn ids_of(p: &ProviderIds) -> Ids {
    Ids {
        imdb: p.imdb.clone(),
        tmdb: p.tmdb.as_deref().and_then(|s| s.parse().ok()),
        tvdb: p.tvdb.as_deref().and_then(|s| s.parse().ok()),
        ..Ids::default()
    }
}

fn has_ids(i: &Ids) -> bool {
    i.imdb.is_some() || i.tmdb.is_some() || i.tvdb.is_some() || i.tvmaze.is_some()
}

/// The folder a title's files live in: the file's own folder, or the file itself when it lies directly in the library folder.
pub(crate) fn title_dir(root: &Path, file: &Path, series: bool) -> PathBuf {
    let d = if series {
        nocturne_local::naming::show_dir(file)
    } else {
        file.parent()
    };
    match d {
        Some(d) if d != root && d.starts_with(root) => d.to_path_buf(),
        _ => file.to_path_buf(),
    }
}

fn scanned(v: &nocturne_local::View, size: u64, height: Option<u32>) -> ScannedFile {
    ScannedFile {
        path: v.path.clone(),
        size,
        season: v.season,
        episode: v.episode,
        episode_end: v.episode_end,
        height,
    }
}

/// Group the index's files into title folders. Pure apart from reading the index.
fn group(l: &nocturne_local::Library, root: &Path, kind: MediaKind) -> Vec<Found> {
    // The size the scan just recorded: asking the disk for every file again costs a seek each on a spinning disk.
    let size = |v: &nocturne_local::View| l.size_of(v.id).unwrap_or(0);
    let height = |v: &nocturne_local::View| {
        l.probe_of(v.id)
            .and_then(|p| p.streams.iter().find_map(|s| s.height))
    };
    let mut out: BTreeMap<PathBuf, Found> = BTreeMap::new();
    let mut add = |dir: PathBuf, name: &str, year, ids: Ids, f: ScannedFile, hopeless| {
        out.entry(dir.clone())
            .or_insert_with(|| Found {
                path: dir,
                name: name.to_string(),
                year,
                ids,
                files: vec![],
                hopeless,
            })
            .files
            .push(f);
    };
    match kind {
        MediaKind::Movie => {
            for v in l
                .items(Kind::Movie)
                .into_iter()
                .chain(l.items(Kind::Unmatched))
                .filter(|v| v.media == nocturne_local::Media::Video)
            {
                let f = scanned(&v, size(&v), height(&v));
                add(
                    title_dir(root, &v.path, false),
                    &v.title,
                    v.year,
                    ids_of(&v.ids),
                    f,
                    None,
                );
            }
        }
        MediaKind::Series => {
            for (s, episodes) in l.series_episodes() {
                for v in episodes {
                    let f = scanned(&v, size(&v), height(&v));
                    add(
                        title_dir(root, &v.path, true),
                        &s.name,
                        s.year,
                        ids_of(&s.ids),
                        f,
                        None,
                    );
                }
            }
            for v in l
                .items(Kind::Movie)
                .into_iter()
                .chain(l.items(Kind::Unmatched))
                .filter(|v| v.media == nocturne_local::Media::Video)
            {
                let f = scanned(&v, size(&v), height(&v));
                add(
                    title_dir(root, &v.path, true),
                    &v.title,
                    v.year,
                    Ids::default(),
                    f,
                    Some("no season and episode numbers in the file names".into()),
                );
            }
        }
        MediaKind::Music | MediaKind::Book => {}
    }
    merge_same(out.into_values().collect())
}

/// Folders that name the same title (`[Breeze] Show` and `Show`) are one title: their files go together, the first folder stands for it.
fn merge_same(found: Vec<Found>) -> Vec<Found> {
    let mut out: Vec<Found> = vec![];
    // Folders by their normalised name: only those can be the same title.
    let mut by_name: HashMap<String, Vec<usize>> = HashMap::new();
    for f in found {
        let key = norm(&f.name);
        let same = by_name.get(&key).and_then(|v| {
            v.iter().copied().find(|&i| {
                let o = &out[i];
                (o.year == f.year || o.year.is_none() || f.year.is_none())
                    && o.hopeless.is_some() == f.hopeless.is_some()
            })
        });
        match same {
            Some(i) => {
                let o = &mut out[i];
                o.year = o.year.or(f.year);
                if !has_ids(&o.ids) {
                    o.ids = f.ids;
                }
                o.files.extend(f.files);
            }
            None => {
                by_name.entry(key).or_default().push(out.len());
                out.push(f);
            }
        }
    }
    for o in &mut out {
        o.files.sort_by(|a, b| a.path.cmp(&b.path));
    }
    out
}

/// What two spellings of a name share: case, diacritics, punctuation and spacing do not matter (`[Oshi no Ko]` is `Oshi no Ko`).
fn norm(s: &str) -> String {
    crate::decide::norm(&nocturne_local::fold(s))
}

/// The provider hit for a folder's name and year: one hit of that name (and year, when both know it; a year off by one is fine). Several series of one name: the dated one, the earliest, else the provider's first; the others come back as alternates.
pub fn pick(
    name: &str,
    year: Option<u16>,
    hits: &[LookupHit],
) -> Result<(LookupHit, Vec<LookupHit>), String> {
    // `Show: The Subtitle` at the provider for a folder called `Show`: used only when no hit has the name itself.
    let short = |n: &str| norm(n.split([':', '\u{ff1a}']).next().unwrap_or(n));
    let mut named: Vec<&LookupHit> = hits
        .iter()
        .filter(|h| norm(&h.name) == norm(name))
        .collect();
    if named.is_empty() {
        named = hits
            .iter()
            .filter(|h| h.kind == MediaKind::Series)
            .filter(|h| short(&h.name) == norm(name) || norm(&h.name) == short(name))
            .collect();
    }
    let fits = |exact: bool| -> Vec<&LookupHit> {
        named
            .iter()
            .copied()
            .filter(|h| match (year, h.year) {
                (Some(a), Some(b)) => {
                    if exact {
                        a == b
                    } else {
                        a.abs_diff(b) <= 1
                    }
                }
                _ => true,
            })
            .collect()
    };
    let mut c = fits(true);
    if c.is_empty() {
        c = fits(false);
    }
    // ponytail: the provider's order stands for popularity (TVmaze sorts by score); no weight is carried in the hit.
    if c.len() > 1 && c.iter().all(|h| h.kind == MediaKind::Series) {
        c.sort_by_key(|h| (h.year.is_none(), h.year));
    }
    match c.as_slice() {
        [h] => Ok(((*h).clone(), vec![])),
        [] => Err(format!(
            "no title called {name}{} found",
            year.map(|y| format!(" ({y})")).unwrap_or_default()
        )),
        [h, rest @ ..] if h.kind == MediaKind::Series => {
            Ok(((*h).clone(), rest.iter().map(|x| (*x).clone()).collect()))
        }
        _ => Err(format!(
            "several titles are called {name}; match it by hand"
        )),
    }
}

/// A title already known for these ids, or this name and year.
fn matches(t: &Title, kind: MediaKind, f: &Found) -> bool {
    let i = &f.ids;
    t.kind == kind
        && ((i.imdb.is_some() && t.ids.imdb == i.imdb)
            || (i.tmdb.is_some() && t.ids.tmdb == i.tmdb)
            || (i.tvdb.is_some() && t.ids.tvdb == i.tvdb)
            || (norm(&t.name) == norm(&f.name) && (t.year == f.year || f.year.is_none())))
}

/// Quality from the file name, else from the picture height ffprobe saw.
fn quality(e: &Engine, f: &ScannedFile) -> (Quality, u8) {
    let stem = f
        .path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    let p = e.ix.parse(stem);
    let q = match (p.quality, f.height) {
        (Quality::Unknown, Some(h)) if h >= 1800 => Quality::WebDl2160,
        (Quality::Unknown, Some(h)) if h >= 900 => Quality::WebDl1080,
        (Quality::Unknown, Some(h)) if h >= 600 => Quality::WebDl720,
        (Quality::Unknown, Some(h)) if h > 0 => Quality::WebDl480,
        (q, _) => q,
    };
    (q, p.revision())
}

fn record_of(e: &Engine, files: &[&ScannedFile]) -> Option<FileRecord> {
    let best = files.iter().max_by_key(|f| f.size)?;
    let (quality, revision) = quality(e, best);
    let mut paths: Vec<PathBuf> = files.iter().map(|f| f.path.clone()).collect();
    paths.sort();
    Some(FileRecord {
        paths,
        quality,
        revision,
        size: files.iter().map(|f| f.size).sum(),
        release: best
            .path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default(),
        imported: now(),
        found: true,
    })
}

/// The episode that aired on the date in a file's name: a daily show's files name dates, and the provider numbers those episodes its own way.
fn aired_unit<'a>(units: &'a [Unit], file: &Path) -> Option<&'a Unit> {
    let date = nocturne_local::naming::air_date(file.file_stem()?.to_str()?)?;
    units.iter().find(|u| u.air_date.as_ref() == Some(&date))
}

/// Put the found files on the title's units. A unit with a file NOCTURNE imported keeps it. Returns the changed units.
fn assign(e: &Engine, kind: MediaKind, units: &mut [Unit], files: &[ScannedFile]) -> Vec<Unit> {
    let mut want: HashMap<u64, Vec<&ScannedFile>> = HashMap::new();
    for f in files {
        match kind {
            MediaKind::Movie => {
                if let Some(u) = units.first() {
                    want.entry(u.id).or_default().push(f);
                }
            }
            _ => {
                let (Some(s), Some(ep)) = (f.season, f.episode) else {
                    continue;
                };
                if let Some(u) = aired_unit(units, &f.path) {
                    want.entry(u.id).or_default().push(f);
                    continue;
                }
                for n in ep..=f.episode_end.unwrap_or(ep).max(ep) {
                    if let Some(u) = units
                        .iter()
                        .find(|u| u.season == Some(s) && u.episode == Some(n))
                    {
                        want.entry(u.id).or_default().push(f);
                    }
                }
            }
        }
    }
    let mut changed = vec![];
    for u in units.iter_mut() {
        let Some(fs) = want.get(&u.id) else { continue };
        if u.file.as_ref().is_some_and(|f| !f.found) {
            continue;
        }
        let Some(mut r) = record_of(e, fs) else {
            continue;
        };
        if let Some(old) = &u.file
            && old.paths == r.paths
            && old.size == r.size
            && old.quality == r.quality
        {
            continue;
        }
        if let Some(old) = &u.file {
            r.imported = old.imported;
        }
        u.file = Some(r);
        // A file for the unit is here: it is not "on another device" any more.
        u.owned_elsewhere = false;
        changed.push(u.clone());
    }
    changed
}

/// `ffprobe` of one file at the lowest priority; `None` when it cannot read it.
async fn probe_low(path: &Path) -> Option<nocturne_local::Probe> {
    let out = crate::thumbs::tool("ffprobe")
        .args([
            "-v",
            "quiet",
            "-print_format",
            "json",
            "-show_format",
            "-show_streams",
            "-show_chapters",
            "--",
        ])
        .arg(path)
        .output()
        .await
        .ok()?;
    out.status
        .success()
        .then(|| nocturne_local::probe::parse(&String::from_utf8_lossy(&out.stdout)))
        .flatten()
}

/// The folder fingerprint plus the naming rules: either changing means a scan.
fn signature(root: &Path) -> Option<u64> {
    nocturne_local::tree_signature(root)
        .map(|s| s ^ (u64::from(nocturne_local::naming::RULES_REV) << 56))
}

/// The title a folder of `files` was matched to by hand, if any.
fn remembered(sh: &Shared, lib: &Library, files: &[ScannedFile]) -> Res<Option<u64>> {
    let mut seen = HashSet::new();
    for f in files {
        let dir = title_dir(&lib.root, &f.path, lib.kind == MediaKind::Series);
        if !seen.insert(dir.clone()) {
            continue;
        }
        if let Some(t) = sh.db.meta(&match_key(lib.id, &dir))?
            && sh.db.get::<Title>(t)?.is_some_and(|t| t.library == lib.id)
        {
            return Ok(Some(t));
        }
    }
    Ok(None)
}

/// The gateway view (`CollectionType`) a library of this kind shows up in.
fn view_ct(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie => "movies",
        MediaKind::Series => "tvshows",
        MediaKind::Music => "music",
        MediaKind::Book => "books",
    }
}

/// Overall progress of a scan, 0-100, from its phase.
fn percent(phase: &str, done: usize, total: usize) -> u8 {
    let part = |from: usize, to: usize| from + (to - from) * done.min(total.max(1)) / total.max(1);
    match phase {
        "files" => part(0, 40),
        "details" => 45,
        "probe" => 55,
        "match" => part(60, 98),
        "done" => 100,
        _ => 0,
    }
    .min(100) as u8
}

/// Every file of the index as the gateway names it (`<source>:<local id>`).
fn index_members(l: &nocturne_local::Library, src: SourceId) -> HashSet<String> {
    l.ids_of(&[Kind::Movie, Kind::Episode, Kind::Track])
        .into_iter()
        .map(|id| format!("{}:{}", src.0, id.0))
        .collect()
}

impl Engine {
    /// Scan every library (the `library_scan` job).
    pub async fn scan_all(self: &Arc<Self>, sh: &Shared) -> Res<()> {
        let mut errs = vec![];
        for l in sh.db.all::<Library>()? {
            if let Err(e) = self.scan_library(sh, l.id).await {
                errs.push(format!("{}: {e}", l.name));
            }
        }
        self.thumbnails_after_scan(sh);
        if errs.is_empty() {
            Ok(())
        } else {
            Err(errs.join("; "))
        }
    }

    /// New files may lack a picture: start the thumbnail job (a no-op while it runs or when it is off).
    pub fn thumbnails_after_scan(self: &Arc<Self>, sh: &Shared) {
        if sh.cfg().library.generate_thumbnails {
            let (me, sh) = (self.clone(), sh.clone());
            tokio::spawn(async move {
                let _ = me.run_job(&sh, Job::GenerateThumbnails).await;
            });
        }
    }

    /// Details and artwork for one library now (what a scan does after its walk). `force`: misses and shows without a poster are asked again whatever the backoff says. Under the scan lock, so it never races a scan's writes to the index.
    pub async fn refresh_art(self: &Arc<Self>, sh: &Shared, id: u64, force: bool) -> Res<()> {
        let _one = self.scan.lock().await;
        sh.db.get::<Library>(id)?.ok_or("no such library")?;
        let dir = index_dir(sh, id);
        let idx = tokio::task::spawn_blocking(move || {
            let mut idx = nocturne_local::Library::open(&dir).map_err(|e| e.to_string())?;
            if force {
                idx.online_retry_all().map_err(|e| e.to_string())?;
            }
            Ok::<_, String>(idx)
        })
        .await
        .map_err(|e| e.to_string())??;
        self.meta
            .enrich(&LocalBackend::new(source_id(id), idx))
            .await;
        crate::modules::gateway::libraries_changed(sh).await;
        Ok(())
    }

    /// [`Self::refresh_art`] for every library (the "Refresh artwork" button, the `refresh_metadata` job, a new TMDB key).
    pub async fn refresh_art_all(self: &Arc<Self>, sh: &Shared, force: bool) -> Res<()> {
        for l in sh.db.all::<Library>()? {
            if let Err(e) = self.refresh_art(sh, l.id, force).await {
                crate::slog!("artwork of {}: {e}", l.name);
            }
        }
        Ok(())
    }

    /// Scan one library. Scans run one at a time.
    pub async fn scan_library(self: &Arc<Self>, sh: &Shared, id: u64) -> Res<ScanSummary> {
        let _one = self.scan.lock().await;
        let lib = sh.db.get::<Library>(id)?.ok_or("no such library")?;
        let ct = view_ct(lib.kind);
        let event = |phase: &str, done: usize, total: usize| {
            sh.module_event(
                "library",
                "scan",
                serde_json::json!({"library": id, "phase": phase, "done": done, "total": total}),
            );
            let pct = percent(phase, done, total);
            sh.module_event(
                "library",
                "scan.progress",
                serde_json::json!({"library": id, "phase": phase, "percent": pct}),
            );
            if let Some(h) = crate::modules::gateway::hub(sh) {
                h.refresh_progress(ct, pct);
            }
        };
        sh.module_event(
            "library",
            "scan.started",
            serde_json::json!({"library": id}),
        );
        event("files", 0, 0);
        let (dir, root, sh2) = (index_dir(sh, id), lib.root.clone(), sh.clone());
        // Taken before the walk: a change during the scan makes the next check scan again.
        let sig = {
            let root = lib.root.clone();
            tokio::task::spawn_blocking(move || signature(&root))
                .await
                .map_err(|e| e.to_string())?
        };
        let src = source_id(id);
        let (idx, unavailable, partial, before, after) = tokio::task::spawn_blocking(move || {
            let mut idx = nocturne_local::Library::open(&dir).map_err(|e| e.to_string())?;
            let before = index_members(&idx, src);
            let rep = idx
                .scan(&[root], &AtomicBool::new(false), |p| {
                    if p.done % 100 == 0 || p.done == p.total {
                        sh2.module_event(
                            "library",
                            "scan",
                            serde_json::json!({"library": id, "phase": "files", "done": p.done, "total": p.total}),
                        );
                    }
                })
                .map_err(|e| e.to_string())?;
            let unavailable = !rep.unavailable_roots.is_empty();
            // Files that are gone leave the index now (and with them their details and artwork), unless the folder was only partly read or is away.
            if !unavailable && !rep.partial {
                idx.purge_missing().map_err(|e| e.to_string())?;
            }
            let after = index_members(&idx, src);
            Ok::<_, String>((idx, unavailable, rep.partial, before, after))
        })
        .await
        .map_err(|e| e.to_string())??;
        let mut sum = ScanSummary {
            library: id,
            unavailable,
            ..Default::default()
        };
        sh.db.set_meta(&offline_key(id), u64::from(unavailable))?;
        if unavailable {
            sh.db.set_meta(&sig_key(id), sig.unwrap_or(0))?;
            // Mount loss: every title, file record and index entry stays as it was.
            event("offline", 0, 0);
            event("done", 0, 0);
            sh.module_event(
                "library",
                "scan.finished",
                serde_json::json!({"library": id, "offline": true}),
            );
            return Err(format!(
                "{} cannot be read (not mounted?); the library is offline and nothing was changed",
                lib.root.display()
            ));
        }
        let b = LocalBackend::new(source_id(id), idx);
        event("details", 0, 0);
        self.meta.enrich(&b).await;
        // Probing a big library takes hours: it never holds up the scan (it runs after it, see `probe_later`).
        let (root, kind) = (lib.root.clone(), lib.kind);
        // Imported files the user deleted by hand: drop their records first, so a file that was moved or renamed is found again below. Not after a partial read.
        if !partial {
            sum.gone += Self::clear_stale(sh, &lib)?;
        }
        let found = b.with(|l| group(l, &root, kind));
        sum.files = found.iter().map(|f| f.files.len()).sum();
        let present: HashSet<PathBuf> = found
            .iter()
            .flat_map(|f| f.files.iter().map(|x| x.path.clone()))
            .collect();
        if matches!(kind, MediaKind::Movie | MediaKind::Series) {
            let mut unmatched = vec![];
            let mut renames = vec![];
            let mut have = Have::load(sh)?;
            for (i, f) in found.iter().enumerate() {
                event("match", i, found.len());
                match self.match_found(sh, &lib, f, &mut have).await {
                    Ok((added, n, t)) => {
                        sum.titles_added += usize::from(added);
                        sum.recorded += n;
                        // A folder matched by hand keeps that title for its new files too.
                        if remembered(sh, &lib, &f.files)?.is_some() {
                            renames.push((f.files.clone(), t));
                        }
                    }
                    Err(reason) => unmatched.push(Unmatched {
                        id: 0,
                        library: id,
                        path: f.path.clone(),
                        name: f.name.clone(),
                        year: f.year,
                        files: f.files.clone(),
                        reason,
                    }),
                }
            }
            sum.unmatched = unmatched.len();
            let old: Vec<u64> = sh
                .db
                .all::<Unmatched>()?
                .into_iter()
                .filter(|u| u.library == id)
                .map(|u| u.id)
                .collect();
            sh.db.delete::<Unmatched>(&old)?;
            sh.db.put_all_lazy(&mut unmatched)?;
            let (gone, units) = Self::clear_gone(sh, id, &present)?;
            sum.cleared = gone.len();
            sum.gone += units;
            if !partial {
                sum.removed = self.prune(sh, &gone).await?;
            }
            for (files, t) in renames {
                let Some(t) = sh.db.get::<Title>(t)? else {
                    continue;
                };
                let (dir, kind) = (index_dir(sh, id), lib.kind);
                tokio::task::spawn_blocking(move || {
                    name_in_index(&dir, kind, &files, &t.name, t.year, None)
                })
                .await
                .map_err(|e| e.to_string())??;
            }
        }
        Self::count(sh);
        crate::modules::gateway::libraries_changed(sh).await;
        if !partial && let Some(sig) = sig {
            sh.db.set_meta(&sig_key(id), sig)?;
        }
        sh.module_event(
            "library",
            "scan",
            serde_json::json!({"phase": "done", "summary": sum}),
        );
        sh.module_event(
            "library",
            "scan.finished",
            serde_json::json!({"library": id, "summary": sum}),
        );
        let (mut added, mut removed): (Vec<String>, Vec<String>) = (
            after.difference(&before).cloned().collect(),
            before.difference(&after).cloned().collect(),
        );
        added.sort();
        removed.sort();
        if !added.is_empty() || !removed.is_empty() {
            sh.module_event(
                "library",
                "library.changed",
                serde_json::json!({"library": id, "added": added.len(), "removed": removed.len()}),
            );
            if let Some(h) = crate::modules::gateway::hub(sh) {
                h.items_changed(ct, &added, &removed);
            }
        }
        if let Some(h) = crate::modules::gateway::hub(sh) {
            h.refresh_progress(ct, 100);
        }
        self.probe_later(sh, id, b);
        Ok(sum)
    }

    /// Probe the streams of the files that have no probe yet, in the background: one library at a time, one file at a time, at the lowest CPU and disk priority (the same ffprobe the thumbnails use), with no lock held while it runs. What was probed is written into the index under the scan lock, when a minute has passed and at the end. When something was probed, the library's change signature is forgotten, so the next change check scans again and the files get the quality their picture height says. (Thumbnails and trickplay probe a file themselves when they need its length, so they do not wait for this.)
    fn probe_later(self: &Arc<Self>, sh: &Shared, id: u64, b: LocalBackend) {
        if !self.probing.lock().unwrap().insert(id) {
            return;
        }
        let (me, sh) = (self.clone(), sh.clone());
        tokio::spawn(async move {
            let _gate = me.probe_gate.lock().await;
            let todo = if nocturne_local::probe::available() {
                b.with(|l| l.probe_todo())
            } else {
                vec![]
            };
            drop(b);
            let (mut n, mut done) = (0, vec![]);
            let mut saved = std::time::Instant::now();
            for (fid, path) in todo {
                if let Some(p) = probe_low(&path).await {
                    done.push((fid, p));
                }
                if saved.elapsed().as_secs() >= 60 {
                    n += me.store_probes(&sh, id, std::mem::take(&mut done)).await;
                    saved = std::time::Instant::now();
                }
            }
            n += me.store_probes(&sh, id, done).await;
            me.probing.lock().unwrap().remove(&id);
            if n > 0 {
                let _ = sh.db.set_meta(&sig_key(id), 0);
            }
        });
    }

    /// Write probes into the library's index as it is on disk now (a scan may have changed it since the probing began).
    async fn store_probes(
        &self,
        sh: &Shared,
        id: u64,
        done: Vec<(nocturne_local::LocalId, nocturne_local::Probe)>,
    ) -> usize {
        if done.is_empty() {
            return 0;
        }
        let _one = self.scan.lock().await;
        let dir = index_dir(sh, id);
        let n = tokio::task::spawn_blocking(move || {
            nocturne_local::Library::open(dir)
                .and_then(|mut l| l.apply_probes(done))
                .unwrap_or(0)
        })
        .await
        .unwrap_or(0);
        if n > 0 {
            crate::modules::gateway::libraries_changed(sh).await;
        }
        n
    }

    /// The cheap check: does the library need a scan? Not when its folder looks the same as at the last complete scan (directory names and times only). With `asked` (the user pressed Scan) it also does when folders wait in Unmatched, so a new name or provider key is tried again, and when the library was offline.
    pub async fn needs_scan(self: &Arc<Self>, sh: &Shared, id: u64, asked: bool) -> Res<bool> {
        let lib = sh.db.get::<Library>(id)?.ok_or("no such library")?;
        let sig = tokio::task::spawn_blocking(move || signature(&lib.root))
            .await
            .map_err(|e| e.to_string())?;
        // An unreadable folder is stored as 0 by the scan that found it offline, so it is not scanned again until it changes.
        let same = sh.db.meta(&sig_key(id))? == Some(sig.unwrap_or(0));
        Ok(!same
            || (asked
                && (is_offline(sh, id)
                    || sh.db.all::<Unmatched>()?.iter().any(|u| u.library == id))))
    }

    /// Match one folder to a title (matched by hand before, known, by ids, or by lookup), create it if new, record its files. `(created, units recorded, title id)`, or why it stays unmatched.
    async fn match_found(
        self: &Arc<Self>,
        sh: &Shared,
        lib: &Library,
        f: &Found,
        have: &mut Have,
    ) -> Result<(bool, usize, u64), String> {
        // Files already recorded on a title (an earlier scan or a manual match) stay with it, and so does a folder matched by hand.
        let hand = remembered(sh, lib, &f.files)?;
        let mine = hand
            .and_then(|t| have.titles.get(t))
            .or_else(|| {
                f.files
                    .iter()
                    .find_map(|x| have.by_path.get(&x.path).copied())
                    .and_then(|t| have.titles.get(t))
            })
            .or_else(|| {
                have.titles
                    .known(lib.kind, f)
                    .filter(|t| t.library == lib.id)
            })
            .cloned();
        if let Some(t) = mine {
            return Ok((false, self.record(sh, &t, &f.files, have)?, t.id));
        }
        if let Some(why) = &f.hopeless {
            return Err(why.clone());
        }
        let ((name, year, ids), alternates) = if has_ids(&f.ids) {
            ((f.name.clone(), f.year, f.ids.clone()), vec![])
        } else {
            // The name as the folder spells it, then the other spellings (no `Season 2`, roman numerals, romaji) until one finds a title.
            let mut first_err = None;
            let mut found = None;
            let mut alternates = vec![];
            for q in nocturne_local::naming::name_variants(&f.name) {
                match self.meta.lookup(lib.kind, &q).await {
                    Ok(hits) => match pick(&q, f.year, &hits) {
                        Ok((h, alts)) => {
                            found = Some((h.name, h.year.or(f.year), h.ids));
                            alternates = alts;
                            break;
                        }
                        Err(e) => {
                            first_err.get_or_insert(e);
                        }
                    },
                    // Movies need no provider to be searched for: a name with a year is enough (the lookup needs the user's TMDB key).
                    Err(_) if lib.kind == MediaKind::Movie && f.year.is_some() => {
                        found = Some((f.name.clone(), f.year, Ids::default()));
                        break;
                    }
                    Err(e) => return Err(e),
                }
            }
            match found {
                Some(x) => (x, alternates),
                None => return Err(first_err.unwrap_or_else(|| "no title found".into())),
            }
        };
        let (added, n, t) = self
            .adopt(sh, lib, (name, year, ids), &f.files, have)
            .await?;
        if added && !alternates.is_empty() {
            let mut title = sh.db.get::<Title>(t)?.ok_or("the new title is gone")?;
            title.candidates = alternates;
            sh.db.put(&mut title)?;
        }
        Ok((added, n, t))
    }

    /// Create the title (or find it, when the match names a known one) and record `files` on it: `(created, units recorded, title id)`.
    async fn adopt(
        self: &Arc<Self>,
        sh: &Shared,
        lib: &Library,
        (name, year, ids): (String, Option<u16>, Ids),
        files: &[ScannedFile],
        have: &mut Have,
    ) -> Result<(bool, usize, u64), String> {
        let probe = Found {
            path: PathBuf::new(),
            name: name.clone(),
            year,
            ids: ids.clone(),
            files: vec![],
            hopeless: None,
        };
        if let Some(t) = have.titles.known(lib.kind, &probe).cloned() {
            return Ok((false, self.record(sh, &t, files, have)?, t.id));
        }
        let profile = sh
            .db
            .all::<Profile>()?
            .into_iter()
            .find(|p| p.kind == lib.kind)
            .ok_or("no quality profile for this kind of media")?;
        // The title is not known (checked just above), so the check `add_title` makes by reading every title is skipped.
        let (id, units) = self
            .add_title_with(
                sh,
                NewTitle {
                    kind: lib.kind,
                    name,
                    year,
                    ids,
                    profile: profile.id,
                    library: lib.id,
                    monitor: if lib.monitor_found {
                        Monitor::All
                    } else {
                        Monitor::None
                    },
                    search: false,
                },
                false,
            )
            .await?;
        let t = sh.db.get::<Title>(id)?.ok_or("the new title is gone")?;
        have.titles.push(t.clone());
        have.units.insert(id, units);
        Ok((true, self.record(sh, &t, files, have)?, id))
    }

    fn record(&self, sh: &Shared, t: &Title, files: &[ScannedFile], have: &mut Have) -> Res<usize> {
        let units = match have.units.entry(t.id) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => e.insert(Self::units_of(sh, t.id)?),
        };
        let mut changed = assign(self, t.kind, units, files);
        // An import may have finished meanwhile: its record wins over the cached one.
        changed.retain(|u| {
            sh.db
                .get::<Unit>(u.id)
                .ok()
                .flatten()
                .is_some_and(|now| now.file.as_ref().is_none_or(|f| f.found))
        });
        for u in &changed {
            for p in u.file.iter().flat_map(|r| &r.paths) {
                have.by_path.insert(p.clone(), t.id);
            }
        }
        let n = changed.len();
        if n > 0 {
            sh.db.put_all_lazy(&mut changed)?;
            // Now and then an ordinary write flushes what the lazy ones left in memory, so a long scan neither piles it up nor loses a long stretch to a power cut.
            have.lazy += 1;
            if have.lazy.is_multiple_of(128) {
                sh.db.set_meta("scan:flushed", have.lazy)?;
            }
            sh.publish(Event::Title(t.id));
        }
        Ok(n)
    }

    /// Found files that are no longer in the folder: their units are missing again. Returns the titles that lost a file.
    fn clear_gone(
        sh: &Shared,
        library: u64,
        present: &HashSet<PathBuf>,
    ) -> Res<(HashSet<u64>, usize)> {
        let titles: HashSet<u64> = sh
            .db
            .all::<Title>()?
            .into_iter()
            .filter(|t| t.library == library)
            .map(|t| t.id)
            .collect();
        let mut gone: Vec<Unit> = sh
            .db
            .all::<Unit>()?
            .into_iter()
            .filter(|u| titles.contains(&u.title))
            .filter(|u| {
                u.file
                    .as_ref()
                    .is_some_and(|f| f.found && !f.paths.iter().any(|p| present.contains(p)))
            })
            .collect();
        for u in &mut gone {
            u.file = None;
            sh.publish(Event::Title(u.title));
        }
        sh.db.put_all_lazy(&mut gone)?;
        Ok((gone.iter().map(|u| u.title).collect(), gone.len()))
    }

    /// Imported files (not found ones) that are gone from disk although the library's folder is readable: the user deleted them by hand. The unit's file record is dropped (it is "no file" again, the grab history stays) and an activity line says so; nothing on disk is touched. A path outside the library's folder, or one that cannot be checked, is left alone, and so is everything while the folder itself cannot be read (mount loss). A unit with several files that lost only some keeps the rest. Returns how many units lost their record.
    pub(crate) fn clear_stale(sh: &Shared, lib: &Library) -> Res<usize> {
        // An unreadable or empty folder looks like a drive that is not mounted (the scanner decides the same): nothing is judged gone.
        if !std::fs::read_dir(&lib.root).is_ok_and(|mut d| d.next().is_some()) {
            return Ok(0);
        }
        let titles: HashMap<u64, Title> = sh
            .db
            .all::<Title>()?
            .into_iter()
            .filter(|t| t.library == lib.id)
            .map(|t| (t.id, t))
            .collect();
        // Only records that say `found: false` are parsed: the folder scan owns the others.
        let mut stale: Vec<Unit> = vec![];
        sh.db.each_raw::<Unit>(|b| {
            if b.windows(13).any(|w| w == b"\"found\":false")
                && let Ok(u) = serde_json::from_slice::<Unit>(b)
                && titles.contains_key(&u.title)
            {
                stale.push(u);
            }
        })?;
        let (mut cleared, mut changed): (Vec<Unit>, Vec<Unit>) = (vec![], vec![]);
        for mut u in stale {
            let Some(f) = u.file.as_mut().filter(|f| !f.found) else {
                continue;
            };
            let gone =
                |p: &PathBuf| p.starts_with(&lib.root) && matches!(p.try_exists(), Ok(false));
            if !f.paths.iter().any(gone) {
                continue;
            }
            f.paths.retain(|p| !gone(p));
            if f.paths.is_empty() {
                u.file = None;
                cleared.push(u);
            } else {
                changed.push(u);
            }
        }
        for u in &cleared {
            let t = &titles[&u.title];
            let code = match (u.season, u.episode) {
                (Some(s), Some(e)) => format!(" S{s:02}E{e:02}"),
                _ if t.kind == MediaKind::Movie => String::new(),
                _ => format!(" {}", u.name),
            };
            crate::activity::log(
                sh,
                "library",
                "",
                format!("File gone from disk: {}{code}", t.name),
                "",
            );
            sh.publish(Event::Title(u.title));
        }
        sh.db.put_all(&mut cleared)?;
        sh.db.put_all(&mut changed)?;
        if !cleared.is_empty() {
            Self::count(sh);
        }
        Ok(cleared.len())
    }

    /// The cheap check's share (see `scan_if_needed`): drop stale imported records without a scan.
    pub async fn drop_stale(self: &Arc<Self>, sh: &Shared, id: u64) -> Res<usize> {
        let _one = self.scan.lock().await;
        let lib = sh.db.get::<Library>(id)?.ok_or("no such library")?;
        if is_offline(sh, id) {
            return Ok(0);
        }
        Self::clear_stale(sh, &lib)
    }

    /// Titles that just lost their last file and that nothing monitors are removed (the units, and the gateway items with the next library change). A monitored title stays, its units missing. Never a title with a download running or a file NOCTURNE imported.
    async fn prune(self: &Arc<Self>, sh: &Shared, lost: &HashSet<u64>) -> Res<usize> {
        let mut n = 0;
        for &id in lost {
            let Some(t) = sh.db.get::<Title>(id)? else {
                continue;
            };
            let busy = sh.db.all::<Grab>()?.iter().any(|g| {
                g.title == id && matches!(g.state, GrabState::Downloading | GrabState::Seeding)
            });
            if t.monitored
                || busy
                || Self::units_of(sh, id)?
                    .iter()
                    .any(|u| u.monitored || u.file.is_some())
            {
                continue;
            }
            self.remove_title(sh, id).await?;
            n += 1;
        }
        Ok(n)
    }

    /// `POST /library/unmatched/{id}/match`: the user's pick for an unmatched folder. Returns the title id.
    pub async fn match_unmatched(
        self: &Arc<Self>,
        sh: &Shared,
        id: u64,
        hit: LookupHit,
    ) -> Res<u64> {
        let um = sh
            .db
            .get::<Unmatched>(id)?
            .ok_or("no such unmatched folder")?;
        let lib = sh
            .db
            .get::<Library>(um.library)?
            .ok_or("the library is gone")?;
        if hit.kind != lib.kind {
            return Err("the match is not the library's kind of media".into());
        }
        let mut files = um.files.clone();
        if lib.kind == MediaKind::Series {
            // Files that name only an episode number (`Show - E01`) are absolute numbering: season 1.
            for f in files.iter_mut().filter(|f| f.episode.is_none()) {
                let stem = f
                    .path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or_default();
                if let Some(n) = nocturne_local::naming::absolute_number(stem) {
                    (f.season, f.episode) = (Some(1), Some(n));
                }
            }
            if files.iter().all(|f| f.episode.is_none()) {
                return Err("no file of this folder names a season and episode".into());
            }
        }
        let name = hit.name.trim().to_string();
        if name.is_empty() {
            return Err("the match needs a name".into());
        }
        let hit_ids = hit.ids.clone();
        let (_, _, t) = self
            .adopt(
                sh,
                &lib,
                (name.clone(), hit.year, hit_ids.clone()),
                &files,
                &mut Have::load(sh)?,
            )
            .await?;
        sh.db.delete::<Unmatched>(&[id])?;
        // The folder keeps this title across rescans, also for files added later.
        let series = lib.kind == MediaKind::Series;
        for f in &um.files {
            sh.db.set_meta(
                &match_key(lib.id, &title_dir(&lib.root, &f.path, series)),
                t,
            )?;
        }
        let (dir, files, year) = (index_dir(sh, lib.id), um.files.clone(), hit.year);
        let pick = candidate_of(&hit_ids, lib.kind, &name, year);
        tokio::task::spawn_blocking(move || {
            name_in_index(&dir, lib.kind, &files, &name, year, pick)
        })
        .await
        .map_err(|e| e.to_string())??;
        crate::modules::gateway::libraries_changed(sh).await;
        // Its details and artwork now, not at the next scan.
        let (me, sh2) = (self.clone(), sh.clone());
        tokio::spawn(async move {
            let _ = me.refresh_art(&sh2, lib.id, false).await;
        });
        Ok(t)
    }
}

/// The provider id of a hand-picked hit, as the online entry's choice (movies by TMDB, series by TVmaze or else TMDB).
fn candidate_of(
    ids: &Ids,
    kind: MediaKind,
    name: &str,
    year: Option<u16>,
) -> Option<nocturne_local::Candidate> {
    let (provider, id) = match kind {
        MediaKind::Movie => ("tmdb", ids.tmdb?),
        MediaKind::Series => match (ids.tvmaze, ids.tmdb) {
            (Some(i), _) => ("tvmaze", i),
            (_, Some(i)) => ("tmdb", i),
            _ => return None,
        },
        _ => return None,
    };
    Some(nocturne_local::Candidate {
        provider: provider.into(),
        id: id.to_string(),
        title: name.into(),
        year,
        overview: String::new(),
    })
}

/// A manual match also names the files in the server's index (an override there, never a change to the files), so the gateway lists them as that movie or under that series.
fn name_in_index(
    dir: &Path,
    kind: MediaKind,
    files: &[ScannedFile],
    name: &str,
    year: Option<u16>,
    pick: Option<nocturne_local::Candidate>,
) -> Res<()> {
    let mut l = nocturne_local::Library::open(dir).map_err(|e| e.to_string())?;
    let ids: Vec<nocturne_local::LocalId> = [Kind::Movie, Kind::Episode, Kind::Unmatched]
        .into_iter()
        .flat_map(|k| l.items(k))
        .filter(|v| files.iter().any(|f| f.path == v.path))
        .map(|v| v.id)
        .collect();
    // The hit the user picked is what the details and artwork are fetched for, whatever the folder is called.
    if let Some(c) = pick {
        let keys: Vec<String> = match kind {
            MediaKind::Movie => ids
                .iter()
                .map(|id| nocturne_local::online::item_key(*id))
                .collect(),
            _ => vec![nocturne_local::online::show_key(name)],
        };
        for k in keys {
            l.choose_online_hit(&k, name, c.clone())
                .map_err(|e| e.to_string())?;
        }
    }
    for id in ids {
        let same = l.override_of(id).is_some_and(|o| match kind {
            MediaKind::Movie => {
                o.title.as_deref() == Some(name) && o.year == year && o.kind == Some(Kind::Movie)
            }
            _ => o.show.as_deref() == Some(name),
        });
        if same {
            continue;
        }
        let o = match kind {
            MediaKind::Movie => nocturne_local::Override {
                kind: Some(Kind::Movie),
                title: Some(name.to_string()),
                year,
                ..Default::default()
            },
            _ => nocturne_local::Override {
                show: Some(name.to_string()),
                ..Default::default()
            },
        };
        l.set_override(id, o).map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(name: &str, year: Option<u16>) -> LookupHit {
        LookupHit {
            kind: MediaKind::Movie,
            name: name.into(),
            year,
            overview: String::new(),
            ids: Ids::default(),
        }
    }

    #[test]
    fn picks_one_hit_by_name_and_year() {
        let hits = [
            hit("Heat", Some(1995)),
            hit("Heat", Some(1986)),
            hit("Heat Wave", Some(1995)),
        ];
        assert_eq!(pick("Heat", Some(1995), &hits).unwrap().0.year, Some(1995));
        assert_eq!(pick("heat", Some(1996), &hits).unwrap().0.year, Some(1995));
        assert!(pick("Heat", None, &hits).unwrap_err().contains("several"));
        assert!(
            pick("Heat", Some(2010), &hits)
                .unwrap_err()
                .contains("no title")
        );
        assert!(pick("Cold", None, &hits).is_err());
        assert_eq!(pick("Heat Wave", None, &hits).unwrap().0.year, Some(1995));
    }

    #[test]
    fn a_series_is_found_by_its_name_before_the_subtitle() {
        let mut h = hit("Mushoku Tensei: Jobless Reincarnation", Some(2021));
        h.kind = MediaKind::Series;
        let hits = [h.clone()];
        assert_eq!(
            pick("Mushoku Tensei", None, &hits).unwrap().0.year,
            Some(2021)
        );
        // Not for a movie: `Heat: Something` is another film.
        let mut m = h;
        m.kind = MediaKind::Movie;
        assert!(pick("Mushoku Tensei", None, &[m]).is_err());
    }

    fn show(name: &str, year: Option<u16>, tvmaze: u64) -> LookupHit {
        let mut h = hit(name, year);
        h.kind = MediaKind::Series;
        h.ids.tvmaze = Some(tvmaze);
        h
    }

    #[test]
    fn names_compare_without_punctuation_or_diacritics() {
        for (a, b) in [
            ("Oshi no Ko", "[Oshi no Ko]"),
            (
                "Horimiya - The Missing Pieces",
                "Horimiya: The Missing Pieces",
            ),
            (
                "Frieren: Beyond Journey's End",
                "Frieren Beyond Journeys End",
            ),
            ("Pokémon", "POKEMON"),
            ("Re:Zero  ", "re zero"),
        ] {
            assert_eq!(norm(a), norm(b), "{a} / {b}");
        }
        let hits = [show("[Oshi no Ko]", Some(2023), 1)];
        assert_eq!(
            pick("Oshi no Ko", None, &hits).unwrap().0.ids.tvmaze,
            Some(1)
        );
        let hits = [show("Horimiya: The Missing Pieces", Some(2023), 3)];
        let p = pick("Horimiya - The Missing Pieces", None, &hits).unwrap();
        assert_eq!(p.0.ids.tvmaze, Some(3));
    }

    #[test]
    fn same_named_series_prefer_year_then_dated_then_first() {
        let hits = [
            show("Horimiya: The Missing Pieces", Some(2023), 9),
            show("Horimiya", Some(2021), 1),
            show("Horimiya", Some(2021), 2),
        ];
        let (h, alts) = pick("Horimiya", None, &hits).unwrap();
        assert_eq!(h.ids.tvmaze, Some(1));
        assert_eq!(alts.len(), 1);
        assert_eq!(alts[0].ids.tvmaze, Some(2));
        assert_eq!(
            pick("Horimiya", Some(2021), &hits).unwrap().0.ids.tvmaze,
            Some(1)
        );
        let hits = [
            show("Solo Leveling", None, 5),
            show("Solo Leveling", Some(2024), 6),
        ];
        let (h, alts) = pick("Solo Leveling", None, &hits).unwrap();
        assert_eq!((h.ids.tvmaze, alts.len()), (Some(6), 1));
    }

    #[test]
    fn daily_episodes_match_by_air_date() {
        let units = [
            crate::fake::unit("A", Some(2024), Some(50), "2024-03-15"),
            crate::fake::unit("B", Some(2024), Some(51), "2024-03-18"),
        ];
        let of = |f: &str| aired_unit(&units, Path::new(f)).map(|u| u.name.as_str());
        assert_eq!(of("/m/Daily/Daily.2024.03.18.720p.mkv"), Some("B"));
        assert_eq!(of("/m/Daily/Daily - 2024-03-19.mkv"), None);
        assert_eq!(of("/m/Daily/Daily - S2024E50.mkv"), None);
    }

    #[test]
    fn title_folders_are_below_the_root() {
        let r = Path::new("/m");
        assert_eq!(
            title_dir(r, Path::new("/m/Movie (2000)/Movie (2000).mkv"), false),
            Path::new("/m/Movie (2000)")
        );
        assert_eq!(
            title_dir(r, Path::new("/m/Loose.mkv"), false),
            Path::new("/m/Loose.mkv")
        );
        assert_eq!(
            title_dir(r, Path::new("/m/Show/Season 01/Show - S01E01.mkv"), true),
            Path::new("/m/Show")
        );
    }

    #[test]
    fn scan_progress_climbs_to_100() {
        let seq = [
            percent("files", 0, 0),
            percent("files", 50, 100),
            percent("details", 0, 0),
            percent("probe", 0, 0),
            percent("match", 0, 10),
            percent("match", 9, 10),
            percent("done", 0, 0),
        ];
        assert!(seq.windows(2).all(|w| w[0] <= w[1]), "{seq:?}");
        assert_eq!((seq[0], seq[6]), (0, 100));
        assert_eq!(percent("files", 5, 3), 40, "never past the phase");
    }
}
