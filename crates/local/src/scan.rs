//! Walk the roots, reconcile with the index. Read-only on media paths: only `read_dir`, `metadata` and reads.

use crate::{
    Art, Collection, Index, Item, LocalId, Media, Meta, Root, ShowInfo, extras,
    extras::ExtraKind,
    fold,
    naming::{self, Parsed},
    nfo,
};
use regex::Regex;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
};

const VIDEO: [&str; 13] = [
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "flv", "webm", "ts", "m2ts", "mpg", "mpeg", "ogv",
];
const AUDIO: [&str; 10] = [
    "mp3", "flac", "ogg", "opus", "m4a", "aac", "wav", "wma", "aiff", "ape",
];
const IMAGE: [&str; 4] = ["jpg", "jpeg", "png", "webp"];
const HASH_CHUNK: u64 = 64 * 1024;
const NFO_MAX: u64 = 2 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub done: usize,
    /// 0 while the folders are still being walked (`done` is then the files found so far).
    pub total: usize,
}

#[derive(Debug, Default)]
pub struct ScanReport {
    pub added: usize,
    pub updated: usize,
    pub moved: usize,
    pub missing: usize,
    pub unchanged: usize,
    /// Unreadable entries and similar; never fatal.
    pub warnings: Vec<String>,
    pub unavailable_roots: Vec<PathBuf>,
    pub cancelled: bool,
    /// A folder that held indexed files could not be read (a network share that hiccuped): those files were not seen, so they were not marked missing. A folder that never held any (a `lost+found` you may not enter) does not count.
    pub partial: bool,
    /// The index differs from the one on disk (a scan that found nothing new leaves the file alone).
    pub changed: bool,
}

fn classify(path: &Path) -> Option<Media> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    if VIDEO.contains(&ext.as_str()) {
        Some(Media::Video)
    } else if AUDIO.contains(&ext.as_str()) {
        Some(Media::Audio)
    } else {
        None
    }
}

struct Dir {
    /// lower-case name -> real name, for case-insensitive sidecar lookup
    names: HashMap<String, String>,
    path: PathBuf,
    /// Its videos (extras aside) are all one title: one file, or the versions and parts of one film. Sidecars named after the folder are that title's.
    sole: bool,
}

struct Found {
    path: PathBuf,
    root: usize,
    dir: usize,
    media: Media,
    size: u64,
    mtime_ns: i64,
    dev: u64,
    ino: u64,
    /// What it is an extra of, when it is one ([`Parsed::Extra`]).
    extra: Option<Parsed>,
}

/// Identity of a file or directory as `(device, inode)`; mtime as unix nanoseconds. Unix reads the
/// real values. Windows `std` has no stable file index, so there a directory is identified by a
/// hash of its canonical path (still catches junction/symlink loops) and a file's inode is 0 =
/// unknown, which the move detection below treats as "no identity" (content hash only).
#[cfg(unix)]
mod ident {
    use std::{fs::Metadata, os::unix::fs::MetadataExt, path::Path};
    pub fn dir(_: &Path, m: &Metadata) -> (u64, u64) {
        (m.dev(), m.ino())
    }
    pub fn file(m: &Metadata) -> (u64, u64) {
        (m.dev(), m.ino())
    }
    /// Whole seconds and the nanosecond part of the modification time.
    pub fn mtime(m: &Metadata) -> (i64, i64) {
        (m.mtime(), m.mtime_nsec())
    }
}

#[cfg(not(unix))]
mod ident {
    use std::{fs::Metadata, path::Path};
    pub fn dir(p: &Path, _: &Metadata) -> (u64, u64) {
        let c = std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
        let mut h = 0xcbf2_9ce4_8422_2325u64;
        super::fnv(&mut h, c.as_os_str().as_encoded_bytes());
        (0, h)
    }
    pub fn file(_: &Metadata) -> (u64, u64) {
        (0, 0)
    }
    pub fn mtime(m: &Metadata) -> (i64, i64) {
        m.modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or((0, 0), |d| (d.as_secs() as i64, d.subsec_nanos() as i64))
    }
}

fn mtime_ns(m: &std::fs::Metadata) -> i64 {
    let (s, ns) = ident::mtime(m);
    s * 1_000_000_000 + ns
}

fn fnv(h: &mut u64, bytes: &[u8]) {
    for b in bytes {
        *h ^= u64::from(*b);
        *h = h.wrapping_mul(0x100000001b3);
    }
}

/// Size plus the first and last 64 KiB; enough to recognise a moved file without reading it all.
fn content_hash(path: &Path, size: u64) -> std::io::Result<u64> {
    let mut f = fs::File::open(path)?;
    let mut h = 0xcbf29ce484222325u64;
    fnv(&mut h, &size.to_le_bytes());
    let mut buf = Vec::new();
    f.by_ref().take(HASH_CHUNK).read_to_end(&mut buf)?;
    fnv(&mut h, &buf);
    if size > 2 * HASH_CHUNK {
        buf.clear();
        f.seek(SeekFrom::Start(size - HASH_CHUNK))?;
        f.take(HASH_CHUNK).read_to_end(&mut buf)?;
        fnv(&mut h, &buf);
    }
    Ok(h)
}

/// An `.nfo` as text: at most `NFO_MAX` bytes (a larger file is an error, not a truncated read), bad UTF-8 replaced.
fn read_text(path: &Path) -> std::io::Result<String> {
    let mut b = Vec::new();
    fs::File::open(path)?
        .take(NFO_MAX + 1)
        .read_to_end(&mut b)?;
    if b.len() as u64 > NFO_MAX {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "nfo larger than 2 MB, ignored",
        ));
    }
    Ok(String::from_utf8_lossy(&b).into_owned())
}

/// Link each cast member to a photo in `<dir>/.actors/` (`Name.jpg`, Kodi also writes `Name_Surname.jpg`). Read only.
fn attach_actor_images(meta: &mut Meta, dir: &Path) {
    if meta.cast.is_empty() {
        return;
    }
    let Ok(rd) = fs::read_dir(dir.join(".actors")) else {
        return;
    };
    let files: HashMap<String, PathBuf> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let ext = p.extension()?.to_str()?.to_lowercase();
            IMAGE.contains(&ext.as_str()).then_some(())?;
            Some((p.file_stem()?.to_str()?.to_lowercase(), p))
        })
        .collect();
    for c in &mut meta.cast {
        let k = c.name.to_lowercase();
        c.image = files
            .get(&k)
            .or_else(|| files.get(&k.replace(' ', "_")))
            .cloned();
    }
}

fn pick(dir: &Dir, bases: &[String], exts: &[&str]) -> Option<PathBuf> {
    bases.iter().find_map(|b| {
        exts.iter()
            .find_map(|e| dir.names.get(&format!("{b}.{e}")))
            .map(|n| dir.path.join(n))
    })
}

/// Sidecar nfo and art for one media file, found by name in its directory listing (no I/O).
fn sidecars(file: &Path, dir: &Dir, parsed: &Parsed) -> (Option<PathBuf>, Art) {
    let stem = file
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_lowercase();
    let sole = dir.sole;
    let movie = matches!(parsed, Parsed::Movie { .. } | Parsed::Unmatched { .. });
    let folder = dir
        .path
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_lowercase);
    // `<file>-<kind>`, and in a film's own folder `<folder>-<kind>` (versions share it) and the bare `<kind>`.
    let own = sole && matches!(parsed, Parsed::Movie { .. });
    let named = |kinds: &[&str]| -> Vec<String> {
        let mut v: Vec<String> = kinds.iter().map(|k| format!("{stem}-{k}")).collect();
        if own {
            v.extend(
                folder
                    .iter()
                    .flat_map(|f| kinds.iter().map(move |k| format!("{f}-{k}"))),
            );
            v.extend(kinds.iter().map(|k| k.to_string()));
        }
        v
    };
    let (mut nfos, poster) = match parsed {
        Parsed::Track { .. } => (
            vec![],
            ["cover", "folder", "poster", "front"]
                .map(String::from)
                .to_vec(),
        ),
        Parsed::Episode { .. } | Parsed::Extra { .. } => {
            (vec![stem.clone()], named(&["thumb", "poster"]))
        }
        Parsed::Movie { .. } | Parsed::Unmatched { .. } => {
            let mut v = named(&["poster"]);
            if own {
                v.extend(["folder", "cover"].map(String::from));
            }
            (vec![stem.clone()], v)
        }
    };
    // The only title in a folder (also `Folder/feature.mkv` without a year, which parses as unmatched) takes the folder's nfo.
    if sole && movie {
        nfos.push("movie".into());
        nfos.extend(folder.clone());
    }
    let art = if matches!(parsed, Parsed::Track { .. }) {
        Art::default()
    } else {
        dir_art(dir, named)
    };
    (
        pick(dir, &nfos, &["nfo"]),
        Art {
            poster: pick(dir, &poster, &IMAGE),
            backdrop: art.backdrop.filter(|_| movie),
            ..art
        },
    )
}

/// Every picture kind but the poster, by the names `named` gives for a kind.
fn dir_art(dir: &Dir, named: impl Fn(&[&str]) -> Vec<String>) -> Art {
    let get = |kinds: &[&str]| pick(dir, &named(kinds), &IMAGE);
    Art {
        poster: None,
        backdrop: get(&["fanart", "backdrop"]),
        logo: get(&["logo", "clearlogo"]),
        thumb: get(&["thumb"]),
        landscape: get(&["landscape"]),
        banner: get(&["banner"]),
        clearart: get(&["clearart"]),
        disc: get(&["disc", "discart", "cdart"]),
    }
}

/// Signature of the sidecar files in use: changes when one is added, removed or edited.
fn side_sig(nfo: &Option<PathBuf>, art: &Art, set: Option<&Collection>) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    if let Some(c) = set {
        fnv(&mut h, c.name.as_bytes());
        fnv(&mut h, c.overview.as_deref().unwrap_or("").as_bytes());
    }
    for p in [
        nfo,
        &art.poster,
        &art.backdrop,
        &art.logo,
        &art.thumb,
        &art.landscape,
        &art.banner,
        &art.clearart,
        &art.disc,
    ] {
        match p {
            Some(p) => {
                fnv(&mut h, p.as_os_str().as_encoded_bytes());
                if let Ok(m) = fs::metadata(p) {
                    fnv(&mut h, &m.len().to_le_bytes());
                    let (s, ns) = ident::mtime(&m);
                    fnv(&mut h, &s.to_le_bytes());
                    fnv(&mut h, &ns.to_le_bytes());
                }
            }
            None => fnv(&mut h, &[0]),
        }
    }
    h
}

fn stem_of(p: &Path) -> String {
    p.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Files of an ordinary folder that are extras by their name: `<title>-trailer.mkv`, `trailer.mp4`, a lone `theme.mp3`.
fn mark_extras(dir: &Path, files: &mut [Found]) {
    let kinds: Vec<_> = files
        .iter()
        .map(|f| {
            let stem = stem_of(&f.path);
            match f.media {
                Media::Video => {
                    extras::suffix_kind(&stem).map(|(k, b, sure)| (k, b.to_string(), sure))
                }
                Media::Audio => stem
                    .eq_ignore_ascii_case("theme")
                    .then(|| (ExtraKind::ThemeSong, String::new(), true)),
            }
        })
        .collect();
    let has_title = files
        .iter()
        .zip(&kinds)
        .any(|(f, k)| f.media == Media::Video && k.is_none());
    let audio = files.iter().filter(|f| f.media == Media::Audio).count();
    for (f, k) in files.iter_mut().zip(kinds) {
        let Some((kind, of, sure)) = k else { continue };
        // `theme.mp3` among other songs is a track of an album.
        if (sure || has_title) && (f.media == Media::Video || audio == 1) {
            f.extra = Some(extras::parsed(kind, &stem_of(&f.path), dir, Some(&of)));
        }
    }
}

/// Are the folder's own videos all files of one title? Stops at the first that differs, so a flat folder of a thousand films costs two names.
fn one_title(root: &Path, files: &[Found]) -> bool {
    let mut own = files
        .iter()
        .filter(|f| f.media == Media::Video && f.extra.is_none())
        .peekable();
    let Some(first) = own.next() else {
        return false;
    };
    if own.peek().is_none() {
        return true;
    }
    let key =
        |f: &Found| match naming::parse(f.path.strip_prefix(root).unwrap_or(&f.path), Media::Video)
        {
            Parsed::Movie { title, year, .. } => Some((fold(&title), year)),
            Parsed::Unmatched { title } => Some((fold(&title), None)),
            _ => None,
        };
    let k = key(first);
    k.is_some() && own.all(|f| key(f) == k)
}

/// Does the folder hold one title (a film's folder, a show, a season), so that an extras folder in it belongs to that title?
fn is_title_dir(dir: &Path, l: &Dir, subdirs: &[(String, PathBuf)]) -> bool {
    let name = dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
    l.sole
        || naming::season_dir(name).is_some()
        || naming::show_from_dir(name).1.is_some()
        || ["tvshow.nfo", "movie.nfo", "season.nfo"]
            .iter()
            .any(|n| l.names.contains_key(*n))
        || subdirs.iter().any(|(n, _)| naming::season_dir(n).is_some())
}

/// The collection each folder of films stands for: a folder with a `collection.nfo` (or `set.nfo`), or one called `<Name> Collection` that holds two films or more. A folder that is only called `Movie Collection` is a shelf, not a collection.
fn folder_sets(
    roots: &[PathBuf],
    w: &Walk,
    warnings: &mut Vec<String>,
) -> HashMap<PathBuf, Collection> {
    static NAMED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(.*\S)\s+collection$").unwrap());
    const SHELF: [&str; 16] = [
        "my", "the", "our", "movie", "movies", "film", "films", "video", "videos", "dvd", "bluray",
        "blu-ray", "4k", "uhd", "hd", "anime",
    ];
    let mut films: HashMap<&Path, HashSet<&Path>> = HashMap::new();
    for f in &w.found {
        if f.media == Media::Video && f.extra.is_none() {
            let parent = f.path.parent();
            if let Some(p) = parent {
                films.entry(p).or_default().insert(&f.path);
            }
            if let Some((p, d)) = parent.and_then(|p| Some((p.parent()?, p))) {
                films.entry(p).or_default().insert(d);
            }
        }
    }
    let mut out = HashMap::new();
    for d in w.dirs.iter().filter(|d| !roots.contains(&d.path)) {
        let name = d.path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let nfo = pick(d, &["collection".into(), "set".into()], &["nfo"]);
        let by_name = NAMED.captures(name).is_some_and(|c| {
            !c[1]
                .to_lowercase()
                .split_whitespace()
                .all(|w| SHELF.contains(&w))
        }) && films.get(d.path.as_path()).is_some_and(|f| f.len() > 1);
        let meta = nfo.and_then(|p| match read_text(&p) {
            Ok(t) => Some(nfo::parse(&t)),
            Err(e) => {
                warnings.push(format!("{}: {e}", p.display()));
                None
            }
        });
        let set = match meta {
            Some(m) => m.collection.unwrap_or_else(|| Collection {
                name: m.title.unwrap_or_else(|| name.to_string()),
                overview: m.plot,
                number: None,
            }),
            None if by_name => Collection {
                name: name.to_string(),
                ..Default::default()
            },
            None => continue,
        };
        out.insert(d.path.clone(), set);
    }
    out
}

/// The folder collection of a film: of its own folder's parent, or of the folder it lies in.
fn set_of<'a>(sets: &'a HashMap<PathBuf, Collection>, it: &Item) -> Option<&'a Collection> {
    if sets.is_empty() || !matches!(it.parsed, Parsed::Movie { .. }) {
        return None;
    }
    let dir = it.path.parent()?;
    sets.get(dir).or_else(|| sets.get(dir.parent()?))
}

struct Walk {
    found: Vec<Found>,
    dirs: Vec<Dir>,
    /// root index -> readable
    root_ok: Vec<bool>,
    root_dev: Vec<Option<u64>>,
    /// Folders below a root that could not be listed (all or in part).
    unreadable: Vec<PathBuf>,
}

fn walk(
    roots: &[PathBuf],
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
    warnings: &mut Vec<String>,
) -> Walk {
    let mut w = Walk {
        found: vec![],
        dirs: vec![],
        root_ok: vec![false; roots.len()],
        root_dev: vec![None; roots.len()],
        unreadable: vec![],
    };
    let mut visited: HashSet<(u64, u64)> = HashSet::new();
    for (ri, root) in roots.iter().enumerate() {
        let rm = match fs::metadata(root) {
            Ok(m) if m.is_dir() && fs::read_dir(root).is_ok() => m,
            _ => {
                warnings.push(format!("root unavailable: {}", root.display()));
                continue;
            }
        };
        w.root_ok[ri] = true;
        w.root_dev[ri] = Some(ident::file(&rm).0);
        visited.insert(ident::dir(root, &rm));
        // With the extras folder a folder lies in: its kind and the title folder it belongs to.
        let mut stack: Vec<(PathBuf, Option<(ExtraKind, PathBuf)>)> = vec![(root.clone(), None)];
        while let Some((dir, inside)) = stack.pop() {
            if cancel.load(Ordering::Relaxed) {
                return w;
            }
            let rd = match fs::read_dir(&dir) {
                Ok(rd) => rd,
                Err(e) => {
                    warnings.push(format!("{}: {e}", dir.display()));
                    w.unreadable.push(dir.clone());
                    continue;
                }
            };
            let mut entries = Vec::new();
            for e in rd {
                match e {
                    Ok(e) => entries.push(e),
                    Err(e) => {
                        warnings.push(format!("{}: {e}", dir.display()));
                        w.unreadable.push(dir.clone());
                    }
                }
            }
            // Name order, not the order the file system lists a folder in (hash order on ext4, name order on APFS): the index and what is
            // grouped from it come out the same on every platform.
            entries.sort_by_key(|e| e.file_name());
            let name_of = |e: &fs::DirEntry| e.file_name().to_string_lossy().into_owned();
            if dir != *root
                && entries
                    .iter()
                    .any(|e| extras::is_ignore_marker(&name_of(e)))
            {
                continue;
            }
            let di = w.dirs.len();
            let mut listing = Dir {
                names: HashMap::new(),
                path: dir.clone(),
                sole: false,
            };
            let (mut files, mut subdirs) = (Vec::new(), Vec::new());
            for e in &entries {
                let name = name_of(e);
                if name.starts_with('.') {
                    continue;
                }
                let path = e.path();
                // A link is followed (broken links surface as warnings); anything else is stat'ed relative to the open folder, which is cheaper than a path lookup on a network share.
                let m = match e.file_type() {
                    Ok(t) if t.is_dir() || t.is_file() => e.metadata(),
                    _ => fs::metadata(&path),
                };
                let m = match m {
                    Ok(m) => m,
                    Err(err) => {
                        warnings.push(format!("{}: {err}", path.display()));
                        continue;
                    }
                };
                if m.is_dir() {
                    if !extras::ignored_dir(&name) && visited.insert(ident::dir(&path, &m)) {
                        subdirs.push((name, path));
                    }
                    continue;
                }
                listing.names.insert(name.to_lowercase(), name);
                if let Some(media) = classify(&path) {
                    if media == Media::Video && extras::is_sample(&stem_of(&path)) {
                        continue;
                    }
                    let (dev, ino) = ident::file(&m);
                    files.push(Found {
                        path,
                        root: ri,
                        dir: di,
                        media,
                        size: m.len(),
                        mtime_ns: mtime_ns(&m),
                        dev,
                        ino,
                        extra: None,
                    });
                }
            }
            match &inside {
                Some((kind, owner)) => {
                    // Theme songs are audio, every other extra is a video.
                    let media = if *kind == ExtraKind::ThemeSong {
                        Media::Audio
                    } else {
                        Media::Video
                    };
                    files.retain(|f| f.media == media);
                    for f in &mut files {
                        f.extra = Some(extras::parsed(*kind, &stem_of(&f.path), owner, None));
                    }
                }
                None => mark_extras(&dir, &mut files),
            }
            listing.sole = one_title(root, &files);
            let title_dir = dir != *root && is_title_dir(&dir, &listing, &subdirs);
            let has_video = files.iter().any(|f| f.media == Media::Video);
            for (name, path) in subdirs {
                let ctx = match (&inside, extras::dir_kind(&name)) {
                    (Some(_), _) => inside.clone(),
                    (None, Some((kind, sure))) => {
                        if title_dir || (sure && dir != *root && has_video) {
                            Some((kind, dir.clone()))
                        } else if sure {
                            // Extras of nothing we know: never films or episodes.
                            continue;
                        } else {
                            None
                        }
                    }
                    (None, None) => None,
                };
                stack.push((path, ctx));
            }
            w.dirs.push(listing);
            w.found.extend(files);
            if w.found.len() % 64 < 8 {
                progress(Progress {
                    done: w.found.len(),
                    total: 0,
                });
            }
        }
    }
    w
}

fn apply_sidecars(
    item: &mut Item,
    dir: &Dir,
    sets: &HashMap<PathBuf, Collection>,
    warnings: &mut Vec<String>,
) {
    let (nfo_path, art) = sidecars(&item.path, dir, &item.parsed);
    let set = set_of(sets, item);
    item.side_sig = side_sig(&nfo_path, &art, set);
    item.art = art;
    item.nfo = nfo_path.and_then(|p| match read_text(&p) {
        Ok(t) => {
            let mut m = nfo::parse(&t);
            if let Some(d) = p.parent() {
                attach_actor_images(&mut m, d);
            }
            Some(m)
        }
        Err(e) => {
            warnings.push(format!("{}: {e}", p.display()));
            None
        }
    });
    // The film's own `<set>` wins over the folder it lies in.
    if let Some(c) = set {
        let m = item.nfo.get_or_insert_default();
        m.collection.get_or_insert_with(|| c.clone());
    }
}

fn parse_item(item: &mut Item, root: &Path, extra: &Option<Parsed>) {
    if let Some(p) = extra {
        item.parsed = p.clone();
        return;
    }
    let rel = item.path.strip_prefix(root).unwrap_or(&item.path);
    item.parsed = naming::parse(rel, item.media);
}

fn show_infos(items: &[Item], scanned: &[PathBuf], warnings: &mut Vec<String>) -> Vec<ShowInfo> {
    static SEASON_ART: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^season(?:(\d{1,2})|-specials)-poster\.(?:jpe?g|png|webp)$").unwrap()
    });
    let dirs: HashSet<&Path> = items
        .iter()
        .filter(|i| {
            matches!(i.parsed, Parsed::Episode { .. })
                && i.missing_since.is_none()
                && scanned.contains(&i.root)
        })
        .filter_map(|i| naming::show_dir(&i.path))
        .collect();
    let mut season_dirs: HashMap<&Path, HashMap<u32, &Path>> = HashMap::new();
    for i in items {
        if let (Parsed::Episode { season, .. }, Some(sd), Some(p)) =
            (&i.parsed, naming::show_dir(&i.path), i.path.parent())
            && sd != p
            && dirs.contains(sd)
        {
            season_dirs
                .entry(sd)
                .or_default()
                .entry(*season)
                .or_insert(p);
        }
    }
    let mut out = Vec::new();
    for dir in dirs {
        let rd = match fs::read_dir(dir) {
            Ok(rd) => rd,
            Err(e) => {
                warnings.push(format!("{}: {e}", dir.display()));
                continue;
            }
        };
        let mut d = Dir {
            names: HashMap::new(),
            path: dir.to_path_buf(),
            sole: false,
        };
        let mut season_posters = BTreeMap::new();
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().into_owned();
            if let Some(c) = SEASON_ART.captures(&n) {
                let s = c.get(1).map_or(0, |m| m.as_str().parse().unwrap_or(0));
                season_posters.insert(s, e.path());
            }
            d.names.insert(n.to_lowercase(), n);
        }
        let mut read_nfo = |p: &Path| match read_text(p) {
            Ok(t) => {
                let mut m = nfo::parse(&t);
                if let Some(d) = p.parent() {
                    attach_actor_images(&mut m, d);
                }
                Some(m).filter(|m| *m != Meta::default())
            }
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    warnings.push(format!("{}: {e}", p.display()));
                }
                None
            }
        };
        let meta = pick(&d, &["tvshow".into()], &["nfo"]).and_then(|p| read_nfo(&p));
        let season_meta = season_dirs
            .get(dir)
            .into_iter()
            .flatten()
            .filter_map(|(n, p)| Some((*n, read_nfo(&p.join("season.nfo"))?)))
            .collect();
        out.push(ShowInfo {
            dir: dir.to_path_buf(),
            meta,
            season_meta,
            art: Art {
                poster: pick(
                    &d,
                    &["poster".into(), "folder".into(), "cover".into()],
                    &IMAGE,
                ),
                ..dir_art(&d, |kinds| kinds.iter().map(|k| k.to_string()).collect())
            },
            season_posters,
        });
    }
    out.sort_by(|a, b| a.dir.cmp(&b.dir));
    out
}

/// Is a readable root really the library it used to be? `recorded` is the root's st_dev at the last good scan.
/// Unmounted if (a) the device changed and none of the files found were indexed under this root before (a replugged
/// drive often gets a new device number but still holds the same files, so overlap clears the doubt), or
/// (b) nothing was found although the index holds files for it (an empty mountpoint).
pub(crate) fn root_looks_unmounted(
    dev: Option<u64>,
    recorded: Option<u64>,
    found: usize,
    overlap: usize,
    indexed: usize,
) -> bool {
    if indexed == 0 {
        return false;
    }
    let changed = matches!((dev, recorded), (Some(d), Some(r)) if d != r);
    found == 0 || (changed && overlap == 0)
}

/// Incremental scan. Mutates `index` in place; on cancel the changes made so far stay valid but nothing is marked
/// missing (we have not seen everything).
pub(crate) fn scan(
    index: &mut Index,
    roots: &[PathBuf],
    now: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(Progress),
) -> ScanReport {
    let mut rep = ScanReport::default();
    let mut w = walk(roots, cancel, progress, &mut rep.warnings);
    let reparse = index.parse_rev < naming::RULES_REV;
    if cancel.load(Ordering::Relaxed) {
        rep.cancelled = true;
        return rep;
    }
    let by_path: HashMap<PathBuf, usize> = index
        .items
        .iter()
        .enumerate()
        .map(|(i, it)| (it.path.clone(), i))
        .collect();
    // A readable root can still be an unplugged drive's empty mountpoint: judge it before trusting the walk.
    // An index of an older format is written again in the current one.
    let mut dirty = std::mem::replace(&mut index.version, crate::store::INDEX_VERSION)
        != crate::store::INDEX_VERSION;
    let old_roots = std::mem::take(&mut index.roots);
    for (ri, p) in roots.iter().enumerate() {
        let indexed = index.items.iter().filter(|i| i.root == *p).count();
        let (mut found, mut overlap) = (0, 0);
        for f in w.found.iter().filter(|f| f.root == ri) {
            found += 1;
            overlap += by_path
                .get(&f.path)
                .is_some_and(|&i| index.items[i].root == *p) as usize;
        }
        let recorded = old_roots.iter().find(|r| r.path == *p).and_then(|r| r.dev);
        let ok = w.root_ok[ri]
            && !root_looks_unmounted(w.root_dev[ri], recorded, found, overlap, indexed);
        if w.root_ok[ri] && !ok {
            rep.warnings
                .push(format!("root looks unmounted or replaced: {}", p.display()));
        }
        w.root_ok[ri] = ok;
        index.roots.push(Root {
            path: p.clone(),
            available: ok,
            // keep the last known device while the root is away
            dev: if ok { w.root_dev[ri] } else { recorded },
        });
    }
    dirty |= old_roots != index.roots;
    w.found.retain(|f| w.root_ok[f.root]);
    let scanned: Vec<PathBuf> = index
        .roots
        .iter()
        .filter(|r| r.available)
        .map(|r| r.path.clone())
        .collect();
    rep.unavailable_roots = index
        .roots
        .iter()
        .filter(|r| !r.available)
        .map(|r| r.path.clone())
        .collect();

    let sets = folder_sets(roots, &w, &mut rep.warnings);
    let total = w.found.len();
    let mut seen: HashSet<usize> = HashSet::new();
    let mut new: Vec<&Found> = Vec::new();
    for (n, f) in w.found.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            rep.cancelled = true;
            return rep;
        }
        progress(Progress { done: n, total });
        let Some(&i) = by_path.get(&f.path) else {
            new.push(f);
            continue;
        };
        seen.insert(i);
        let it = &mut index.items[i];
        dirty |= it.missing_since.take().is_some() | std::mem::replace(&mut it.unavailable, false);
        let same =
            it.size == f.size && it.mtime_ns == f.mtime_ns && it.ino == f.ino && it.dev == f.dev;
        // Whether a file is an extra can change with its neighbours (a film arrives next to its trailer).
        let was = Some(&it.parsed).filter(|p| matches!(p, Parsed::Extra { .. }));
        let reparse = reparse || was != f.extra.as_ref();
        if same && reparse {
            parse_item(it, &roots[f.root], &f.extra);
            apply_sidecars(it, &w.dirs[f.dir], &sets, &mut rep.warnings);
            rep.updated += 1;
        } else if same {
            rep.unchanged += 1;
        } else {
            (it.size, it.mtime_ns, it.dev, it.ino) = (f.size, f.mtime_ns, f.dev, f.ino);
            it.hash = content_hash(&f.path, f.size).unwrap_or_else(|e| {
                rep.warnings.push(format!("{}: {e}", f.path.display()));
                0
            });
            it.probe = None;
            parse_item(it, &roots[f.root], &f.extra);
            rep.updated += 1;
        }
        let (nfo_path, art) = sidecars(&it.path, &w.dirs[f.dir], &it.parsed);
        if (!same || side_sig(&nfo_path, &art, set_of(&sets, it)) != it.side_sig)
            && !(same && reparse)
        {
            dirty = true;
            apply_sidecars(it, &w.dirs[f.dir], &sets, &mut rep.warnings);
        }
    }

    // Vanished: indexed under a root we could read, but not found this time.
    let mut vanished: Vec<usize> = (0..index.items.len())
        .filter(|i| !seen.contains(i) && scanned.contains(&index.items[*i].root))
        .collect();
    for f in new {
        let hash = content_hash(&f.path, f.size).unwrap_or_else(|e| {
            rep.warnings.push(format!("{}: {e}", f.path.display()));
            0
        });
        // Same (dev, inode) and size, or same size and content hash (a copy that replaced the original).
        let hit = vanished.iter().position(|&i| {
            let v = &index.items[i];
            v.size == f.size
                && ((f.ino != 0 && v.dev == f.dev && v.ino == f.ino)
                    || (hash != 0 && v.hash == hash))
        });
        let idx = match hit {
            Some(p) => {
                rep.moved += 1;
                vanished.swap_remove(p)
            }
            None => {
                rep.added += 1;
                let id = LocalId(index.next_id);
                index.next_id += 1;
                index.items.push(Item::new(id, now));
                index.items.len() - 1
            }
        };
        let item = &mut index.items[idx];
        item.path = f.path.clone();
        item.root = roots[f.root].clone();
        item.media = f.media;
        (item.size, item.mtime_ns, item.dev, item.ino, item.hash) =
            (f.size, f.mtime_ns, f.dev, f.ino, hash);
        item.missing_since = None;
        item.unavailable = false;
        item.probe = None;
        parse_item(item, &roots[f.root], &f.extra);
        apply_sidecars(item, &w.dirs[f.dir], &sets, &mut rep.warnings);
    }
    // Files below a folder that could not be listed were not seen: they are not missing.
    let hidden = |i: usize| {
        w.unreadable
            .iter()
            .any(|d| index.items[i].path.starts_with(d))
    };
    rep.partial = vanished.iter().any(|&i| hidden(i));
    vanished.retain(|&i| !hidden(i));
    for i in vanished {
        let it = &mut index.items[i];
        if it.missing_since.is_none() {
            it.missing_since = Some(now);
            rep.missing += 1;
        }
    }
    // Files whose root is not readable now (or no longer configured) are unavailable, not missing.
    for it in &mut index.items {
        if !scanned.contains(&it.root) {
            dirty |= !std::mem::replace(&mut it.unavailable, true);
        }
    }
    let old_shows = std::mem::take(&mut index.shows);
    index.shows = show_infos(&index.items, &scanned, &mut rep.warnings);
    index.shows.extend(
        old_shows
            .iter()
            .filter(|s| !scanned.iter().any(|r| s.dir.starts_with(r)))
            .cloned(),
    );
    dirty |= index.shows != old_shows;
    if rep.unavailable_roots.is_empty() && !rep.partial {
        dirty |= index.parse_rev != naming::RULES_REV;
        index.parse_rev = naming::RULES_REV;
    }
    rep.changed = dirty || rep.added + rep.updated + rep.moved + rep.missing > 0;
    progress(Progress { done: total, total });
    rep
}

/// A cheap fingerprint of a folder tree: the names and modification times of its directories only (no file is listed beyond what `read_dir` returns, none is opened). A folder gets a new time when an entry is added, removed or renamed in it, so the fingerprint changes when a title is added or removed. `None` when the root cannot be read.
pub fn tree_signature(root: &Path) -> Option<u64> {
    let m = fs::metadata(root).ok().filter(|m| m.is_dir())?;
    let mut h = 0xcbf29ce484222325u64;
    let mut visited: HashSet<(u64, u64)> = HashSet::new();
    visited.insert(ident::dir(root, &m));
    let mut stack = vec![(root.to_path_buf(), m)];
    let mut dirs = vec![];
    while let Some((dir, m)) = stack.pop() {
        let rel = dir.strip_prefix(root).unwrap_or(&dir);
        let (s, ns) = ident::mtime(&m);
        dirs.push((rel.to_path_buf(), s, ns));
        let rd = match fs::read_dir(&dir) {
            Ok(rd) => rd,
            // A folder we may not enter is part of the fingerprint as it is; only an unreadable root has none.
            Err(_) if dir != root => continue,
            Err(_) => return None,
        };
        for e in rd.flatten() {
            // The entry's own type (no stat): only folders and links need one, and files are most of the tree.
            let Ok(t) = e.file_type() else { continue };
            if t.is_file() {
                continue;
            }
            if extras::ignored_dir(&e.file_name().to_string_lossy()) {
                continue;
            }
            let p = e.path();
            // The times a directory listing carries can lag behind the folder's own on NTFS, so Windows asks the folder (one stat per
            // folder, never per file); elsewhere the listing's entry is exact.
            let m = if t.is_dir() && !cfg!(windows) {
                e.metadata()
            } else {
                fs::metadata(&p)
            };
            if let Ok(m) = m
                && m.is_dir()
                && visited.insert(ident::dir(&p, &m))
            {
                stack.push((p, m));
            }
        }
    }
    dirs.sort();
    for (p, s, ns) in dirs {
        fnv(&mut h, p.as_os_str().as_encoded_bytes());
        fnv(&mut h, &s.to_le_bytes());
        fnv(&mut h, &ns.to_le_bytes());
    }
    Some(h)
}

#[cfg(test)]
mod tests {
    use super::root_looks_unmounted as f;

    #[test]
    fn unmounted_decision() {
        // empty root with indexed files: unavailable, whatever the device
        assert!(f(Some(1), Some(1), 0, 0, 5));
        assert!(f(Some(2), None, 0, 0, 5));
        // device changed and nothing we knew: a different disk is mounted there
        assert!(f(Some(2), Some(1), 3, 0, 5));
        // device changed but the same files are there: replugged drive
        assert!(!f(Some(2), Some(1), 5, 5, 5));
        // same device with files; never-indexed roots
        assert!(!f(Some(1), Some(1), 3, 3, 5));
        assert!(!f(Some(1), None, 3, 0, 0));
        assert!(!f(Some(1), Some(1), 0, 0, 0));
    }
}
