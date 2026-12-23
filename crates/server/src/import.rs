//! Import (docs/dev/ARR_PLAN.md section 5): which files of a finished download belong to which units, where they go under the naming templates, and the placing itself. Placing hardlinks when the download and the library share a file system and copies otherwise, so the original keeps seeding. It writes only below the library root, never over a file NOCTURNE did not import, and removes a replaced file only after its successor is in place.
use crate::naming;
use nocturne_arr_types::{MediaKind, ParsedRelease};
use nocturne_core::server::{Library, Title, Unit};
use regex::Regex;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::LazyLock;

const VIDEO: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "ts", "m2ts", "webm", "wmv", "mov", "mpg",
];
const AUDIO: &[&str] = &[
    "flac", "mp3", "m4a", "ogg", "opus", "wav", "aac", "alac", "ape", "wv",
];
const BOOK: &[&str] = &[
    "epub", "mobi", "azw3", "azw", "pdf", "cbz", "cbr", "m4b", "djvu",
];

#[derive(Debug, PartialEq, Eq)]
pub struct Move {
    pub unit: u64,
    pub src: PathBuf,
    pub dest: PathBuf,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Plan {
    pub moves: Vec<Move>,
    /// Grabbed units no file was found for.
    pub missing: Vec<u64>,
    /// Video files that could not be given an episode (file names).
    pub unmatched: Vec<String>,
    /// How many video files were considered (extras and tiny files excluded).
    pub considered: usize,
    /// Why numbering failed as a whole, when it did.
    pub note: Option<String>,
}

macro_rules! re {
    ($p:expr) => {{
        static R: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).unwrap());
        &*R
    }};
}

/// Smaller than this, a file with only a number in its name is an extra, not an episode.
const MIN_EPISODE: u64 = 5 << 20;

#[derive(PartialEq)]
enum Kind {
    Main,
    Skip,
    /// OVA / Special: season 0, only if the provider lists specials.
    Special(Option<u32>),
}

/// Creditless openings, PVs, trailers, menus and the like are never episodes; OVA / Special files are season 0.
fn classify(p: &Path) -> Kind {
    let parent = p
        .parent()
        .and_then(|d| d.file_name())
        .and_then(|n| n.to_str())
        .unwrap_or("");
    if re!(r"(?i)^(extras?|featurettes?|trailers?|creditless.*|menu|ncops?|nceds?|ops?|eds?|pv|cm|sample|bonus)$")
        .is_match(parent)
    {
        return Kind::Skip;
    }
    let special = |s: &str| {
        re!(r"(?i)^(?:specials?|ovas?|oads?)$")
            .is_match(s)
            .then_some(Kind::Special(None))
    };
    if let Some(k) = special(parent) {
        return k;
    }
    // Group, quality and hash tags are not part of the name.
    let s = stem(p).replace('_', " ");
    let s = re!(r"\[[^\]]*\]|\([^)]*\)").replace_all(&s, " ");
    if re!(r"(?i)(?:^|[^a-z])(?:ncop|nced|op|ed|pv|cm|creditless|trailer|preview|menu|extras?|featurettes?|sample)(?:[^a-z]|$)")
        .is_match(&s)
    {
        return Kind::Skip;
    }
    // ponytail: only a trailing `OVA 02` / `SP1` counts, so a title with the word "Special" in it stays a title.
    match re!(r"(?i)[\s._-](?:ova|oad|ona|specials?|sp)[\s._-]*(\d{0,3})\s*$").captures(&s) {
        Some(c) => Kind::Special(c[1].parse().ok()),
        None => Kind::Main,
    }
}

enum Scope {
    Season(u32),
    /// Several seasons in one batch, numbered straight through.
    Multi,
    Unknown,
}

/// The season a release / folder / file name says: `2nd Season`, `Season 2`, `S02`, `Second Season`, `II`; several seasons (`S01+S02+S03`, `Seasons 1-3`, `Complete`) are `Multi`.
fn scope(names: &[&str]) -> Scope {
    const WORDS: [&str; 10] = [
        "first", "second", "third", "fourth", "fifth", "sixth", "seventh", "eighth", "ninth",
        "tenth",
    ];
    let multi = re!(
        r"(?i)\bs\d{1,2}\s*(?:[+&,]|-\s*s)\s*s?\d{1,2}\b|\bseasons?[\s._]*\d{1,2}\s*(?:[-+&,]|to)\s*\d{1,2}\b"
    );
    if names.iter().any(|n| multi.is_match(n)) {
        return Scope::Multi;
    }
    for n in names {
        let n = n.replace('_', " ");
        if let Some(c) = re!(r"(?i)\b(\d{1,2})(?:st|nd|rd|th)[\s.-]+season\b")
            .captures(&n)
            .or_else(|| re!(r"(?i)\bseason[\s.]*(\d{1,2})\b").captures(&n))
            .or_else(|| re!(r"(?i)(?:^|[\s.\[(-])s(\d{1,2})(?:[\s.\])-]|$)").captures(&n))
            && let Ok(s) = c[1].parse()
        {
            return Scope::Season(s);
        }
        if let Some(c) = re!(r"(?i)\b(first|second|third|fourth|fifth|sixth|seventh|eighth|ninth|tenth)[\s.-]+season\b").captures(&n)
            && let Some(i) = WORDS.iter().position(|w| w.eq_ignore_ascii_case(&c[1]))
        {
            return Scope::Season(i as u32 + 1);
        }
        // ponytail: upper-case II..VI only; `X` or `V` alone would read too many titles as seasons.
        let bare = re!(r"[\[(][^\])]*[\])]").replace_all(&n, " ");
        if let Some(c) = re!(r"\s(II|III|IV|V|VI)(?:\s|$)").captures(&bare) {
            let i = ["II", "III", "IV", "V", "VI"]
                .iter()
                .position(|r| *r == &c[1])
                .unwrap();
            return Scope::Season(i as u32 + 2);
        }
    }
    if names
        .iter()
        .any(|n| re!(r"(?i)\b(?:complete|batch|all seasons)\b").is_match(n))
    {
        return Scope::Multi;
    }
    Scope::Unknown
}

struct Series<'a> {
    pairs: Vec<(&'a Unit, &'a PathBuf)>,
    unmatched: Vec<String>,
    considered: usize,
    note: Option<String>,
}

/// Give every video of a series download its (season, episode): the `SxxEyy` in its name, else its number read in the season the file / folder / release names (`2nd Season - 05`), else (a batch over several seasons) its absolute number counted through the title's episode list in order. Then pick the wanted units.
fn series<'a>(
    units: &'a [Unit],
    all: &[Unit],
    rel: &ParsedRelease,
    vids: &[&'a (PathBuf, u64)],
    parse: &dyn Fn(&str) -> ParsedRelease,
) -> Series<'a> {
    let order: BTreeSet<(u32, u32)> = all
        .iter()
        .filter_map(|u| match (u.season, u.episode) {
            (Some(s @ 1..), Some(e)) => Some((s, e)),
            _ => None,
        })
        .collect();
    let order: Vec<_> = order.into_iter().collect();
    let specials = all.iter().any(|u| u.season == Some(0));
    let wanted: BTreeSet<u32> = units
        .iter()
        .filter_map(|u| u.season)
        .filter(|s| *s > 0)
        .collect();
    let count = |s: u32| order.iter().filter(|(x, _)| *x == s).count() as u32;
    let mut keys: HashMap<(u32, u32), &PathBuf> = HashMap::new();
    let (mut abs, mut unmatched): (Vec<(&PathBuf, u32)>, Vec<&PathBuf>) = (vec![], vec![]);
    let mut considered = 0;
    for (p, size) in vids.iter().map(|v| (&v.0, v.1)) {
        match classify(p) {
            Kind::Skip => continue,
            Kind::Special(n) => {
                if let (true, Some(n)) = (specials, n) {
                    keys.entry((0, n)).or_insert(p);
                }
                continue;
            }
            Kind::Main => {}
        }
        let name = stem(p);
        let pr = parse(&name);
        if let (Some(s), false) = (pr.season, pr.episodes.is_empty()) {
            considered += 1;
            for e in &pr.episodes {
                keys.entry((s, *e)).or_insert(p);
            }
            continue;
        }
        let Some(n) =
            nocturne_local::naming::absolute_number(&name).or(pr.episodes.first().copied())
        else {
            considered += 1;
            unmatched.push(p);
            continue;
        };
        if size < MIN_EPISODE && vids.len() > 1 {
            continue;
        }
        considered += 1;
        let dir = p
            .parent()
            .and_then(|d| d.file_name())
            .and_then(|n| n.to_str());
        let names: Vec<&str> = [Some(name.as_str()), dir].into_iter().flatten().collect();
        let (sc, inferred) = match scope(&names) {
            Scope::Unknown => match rel
                .season
                .or_else(|| (wanted.len() == 1).then(|| *wanted.first().unwrap()))
            {
                Some(s) => (Scope::Season(s), true),
                None => (Scope::Multi, true),
            },
            s => (s, false),
        };
        match sc {
            // A season the names did not state, with numbers past its episode count: absolute ones.
            Scope::Season(s) if inferred && count(s) > 0 && n > count(s) => abs.push((p, n)),
            Scope::Season(s) => {
                keys.entry((s, n)).or_insert(p);
            }
            _ => abs.push((p, n)),
        }
    }
    let mut note = None;
    if !abs.is_empty() {
        let mut seen = HashSet::new();
        if order.is_empty() {
            note = Some("the title lists no episodes to number the files against".to_string());
        } else if abs.len() > order.len() || !abs.iter().all(|(_, n)| seen.insert(*n)) {
            note = Some(format!(
                "{} files are numbered straight through, but the title lists {} episodes and numbers repeat or exceed them",
                abs.len(),
                order.len()
            ));
        }
        for (p, n) in abs {
            match (note.is_none())
                .then(|| order.get(n as usize - 1))
                .flatten()
            {
                Some(k) => {
                    keys.entry(*k).or_insert(p);
                }
                None => unmatched.push(p),
            }
        }
    }
    let name = |p: &PathBuf| {
        p.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string()
    };
    let mut pairs: Vec<_> = units
        .iter()
        .filter_map(|u| Some((u, *keys.get(&(u.season?, u.episode?))?)))
        .collect();
    // A single-episode download whose file name says nothing: its one video file.
    if pairs.is_empty() && units.len() == 1 && vids.len() == 1 {
        pairs.push((&units[0], &vids[0].0));
        unmatched.clear();
    }
    Series {
        pairs,
        unmatched: unmatched.into_iter().map(name).collect(),
        considered,
        note,
    }
}

/// A short summary for the queue (at most ~200 characters) and the full list as details, `None` when the summary says it all.
pub fn report(units: &[Unit], plan: &Plan, problems: &[String]) -> (String, Option<String>) {
    let label = |u: &Unit| match (u.season, u.episode) {
        (Some(s), Some(e)) => format!("S{s:02}E{e:02}"),
        _ => u.name.clone(),
    };
    let missing: Vec<_> = plan
        .missing
        .iter()
        .filter_map(|id| units.iter().find(|u| u.id == *id))
        .collect();
    // (short part, full part) per kind of trouble.
    let mut parts: Vec<(String, String)> = vec![];
    let list = |v: &[String], n: usize| {
        let more = if v.len() > n { ", ..." } else { "" };
        format!("{}{more}", v[..v.len().min(n)].join(", "))
    };
    if let Some(n) = &plan.note {
        parts.push((n.clone(), n.clone()));
    }
    if !plan.unmatched.is_empty() {
        let head = format!(
            "{} of {} files not matched: ",
            plan.unmatched.len(),
            plan.considered
        );
        parts.push((
            format!("{head}{}", list(&plan.unmatched, 3)),
            format!("{head}{}", plan.unmatched.join(", ")),
        ));
    }
    if !missing.is_empty() {
        let names: Vec<_> = missing.iter().map(|u| label(u)).collect();
        let head = format!("{} of {} episodes not found: ", missing.len(), units.len());
        let full: Vec<_> = missing
            .iter()
            .map(|u| format!("{} ({})", label(u), u.name))
            .collect();
        parts.push((
            format!("{head}{}", list(&names, 4)),
            format!("{head}{}", full.join(", ")),
        ));
    }
    if !problems.is_empty() {
        parts.push((
            format!(
                "{} files could not be placed: {}",
                problems.len(),
                problems[0]
            ),
            format!("could not be placed: {}", problems.join("; ")),
        ));
    }
    let short: Vec<_> = parts.iter().map(|p| p.0.as_str()).collect();
    let full: Vec<_> = parts.iter().map(|p| p.1.as_str()).collect();
    let mut short = short.join("; ");
    if short.chars().count() > 200 {
        short = short.chars().take(199).collect::<String>() + "…";
    }
    let full = full.join("\n");
    let details = (full != short).then_some(full);
    (short, details)
}

fn ext(p: &Path) -> String {
    p.extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
}

fn stem(p: &Path) -> String {
    p.file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_string()
}

fn is_sample(p: &Path) -> bool {
    stem(p).to_lowercase().contains("sample")
        || p.components()
            .any(|c| c.as_os_str().eq_ignore_ascii_case("sample"))
}

/// Plan the import of `files` (absolute paths and sizes) for the grabbed `units` of `title`. `parse` is the release-name parser (for `S01E02` in file names).
pub fn plan(
    title: &Title,
    lib: &Library,
    units: &[Unit],
    rel: &ParsedRelease,
    files: &[(PathBuf, u64)],
    parse: &dyn Fn(&str) -> ParsedRelease,
) -> Plan {
    plan_in(title, lib, units, units, rel, files, parse)
}

/// `all`: every unit of the title (the provider's episode list), which absolute numbers count through.
pub fn plan_in(
    title: &Title,
    lib: &Library,
    units: &[Unit],
    all: &[Unit],
    rel: &ParsedRelease,
    files: &[(PathBuf, u64)],
    parse: &dyn Fn(&str) -> ParsedRelease,
) -> Plan {
    let of = |exts: &[&str]| -> Vec<&(PathBuf, u64)> {
        let mut v: Vec<_> = files
            .iter()
            .filter(|(p, _)| exts.contains(&ext(p).as_str()) && !is_sample(p))
            .collect();
        v.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
        v
    };
    let mut pairs: Vec<(&Unit, &PathBuf)> = Vec::new();
    let mut out = Plan::default();
    match title.kind {
        // ponytail: one file per movie / book (the largest); multi-part audiobooks import their largest part only. Import every part when a profile asks for it.
        MediaKind::Movie | MediaKind::Book => {
            let exts = if title.kind == MediaKind::Movie {
                VIDEO
            } else {
                BOOK
            };
            if let (Some(u), Some((p, _))) = (units.first(), of(exts).first()) {
                pairs.push((u, p));
            }
        }
        MediaKind::Series => {
            let found = series(
                units,
                all,
                rel,
                &of(VIDEO).into_iter().collect::<Vec<_>>(),
                parse,
            );
            pairs = found.pairs;
            (out.unmatched, out.considered, out.note) =
                (found.unmatched, found.considered, found.note);
        }
        MediaKind::Music => {
            if let Some(u) = units.first() {
                pairs.extend(of(AUDIO).into_iter().map(|(p, _)| (u, p)));
            }
        }
    }
    let mut used = HashSet::new();
    for (u, src) in &pairs {
        let mut dest = lib.root.join(target(title, lib, u, rel, src));
        if !used.insert(dest.clone()) {
            // Two discs with the same track names: keep the disc folder's name in front.
            let disc = src
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("2");
            let name = dest
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_string();
            dest.set_file_name(format!("{} - {name}", naming::sanitize(disc)));
            used.insert(dest.clone());
        }
        out.moves.push(Move {
            unit: u.id,
            src: (*src).clone(),
            dest,
        });
    }
    out.missing = units
        .iter()
        .filter(|u| !out.moves.iter().any(|m| m.unit == u.id))
        .map(|u| u.id)
        .collect();
    out
}

/// The path of one file below the library root.
fn target(title: &Title, lib: &Library, u: &Unit, rel: &ParsedRelease, src: &Path) -> PathBuf {
    let year = u.year.or(title.year).map(|y| y.to_string());
    let mut full = rel.quality.label().to_string();
    if rel.proper {
        full.push_str(" Proper");
    } else if rel.repack {
        full.push_str(" Repack");
    }
    let value = |k: &str| -> Option<String> {
        Some(match k {
            "Movie Title" | "Series Title" | "Artist Name" | "Author Name" => title.name.clone(),
            "Release Year" => year.clone()?,
            "Series Year" => title.year?.to_string(),
            "Episode Title" | "Album Title" | "Book Title" => u.name.clone(),
            "season" => u.season?.to_string(),
            "episode" => u.episode?.to_string(),
            "Quality Full" => full.clone(),
            "Quality Title" => rel.quality.label().to_string(),
            "Release Group" => rel.group.clone()?,
            "Original Name" => stem(src),
            "ImdbId" => title.ids.imdb.clone()?,
            _ => return None,
        })
    };
    let mut p = naming::render(&lib.folder_template, &value);
    p.push(naming::render(&lib.file_template, &value));
    let name = p
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_string();
    p.set_file_name(format!("{name}.{}", ext(src)));
    p
}

/// `dest` is strictly below `root` through plain names only.
fn inside(root: &Path, dest: &Path) -> bool {
    dest.strip_prefix(root).is_ok_and(|rel| {
        rel.components().count() > 0 && rel.components().all(|c| matches!(c, Component::Normal(_)))
    })
}

/// Hardlink `src` to `dest`, or copy when that fails (another file system). Never replaces `dest` unless it is in `managed` (a file NOCTURNE imported); goes through a temporary name in the target folder and a rename, so a reader never sees half a file.
pub fn place(root: &Path, m: &Move, managed: &HashSet<PathBuf>) -> Result<(), String> {
    if !inside(root, &m.dest) {
        return Err(format!(
            "{} is outside the library folder",
            m.dest.display()
        ));
    }
    if m.dest.symlink_metadata().is_ok() && !managed.contains(&m.dest) {
        return Err(format!(
            "{} already exists and was not imported by NOCTURNE; it was left alone",
            m.dest.display()
        ));
    }
    let dir = m.dest.parent().ok_or("no parent folder")?;
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let name = m
        .dest
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file");
    let tmp = dir.join(format!(".{name}.nocturne-part"));
    let _ = std::fs::remove_file(&tmp); // our own leftover from an interrupted import
    if std::fs::hard_link(&m.src, &tmp).is_err() {
        std::fs::copy(&m.src, &tmp).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("copy {}: {e}", m.src.display())
        })?;
    }
    std::fs::rename(&tmp, &m.dest).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("{}: {e}", m.dest.display())
    })
}

/// After an upgrade: delete the unit's previous files (all imported by NOCTURNE, from its `FileRecord`) that the new import did not overwrite. Errors are ignored (a file the user already removed is fine).
pub fn retire(root: &Path, old: &[PathBuf], new: &[PathBuf]) {
    for p in old {
        if !new.contains(p) && inside(root, p) {
            let _ = std::fs::remove_file(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nocturne_arr_types::{Ids, Quality};
    use nocturne_core::server::LibraryMode;

    fn title(kind: MediaKind, name: &str) -> Title {
        Title {
            id: 1,
            kind,
            name: name.into(),
            year: Some(2020),
            ids: Ids::default(),
            profile: 1,
            library: 1,
            monitored: true,
            added: 0,
            candidates: vec![],
        }
    }

    fn lib(kind: MediaKind, root: &Path) -> Library {
        let (f, n) = Library::default_templates(kind);
        Library {
            id: 1,
            name: "L".into(),
            kind,
            mode: LibraryMode::Existing,
            root: root.into(),
            folder_template: f.into(),
            file_template: n.into(),
            monitor_found: true,
        }
    }

    fn unit(id: u64, name: &str, s: Option<u32>, e: Option<u32>) -> Unit {
        Unit {
            id,
            title: 1,
            name: name.into(),
            season: s,
            episode: e,
            year: None,
            air_date: None,
            ids: Ids::default(),
            monitored: true,
            owned_elsewhere: false,
            file: None,
        }
    }

    /// Enough of a parser for these tests: `SxxEyy` anywhere.
    fn parse(n: &str) -> ParsedRelease {
        let l = n.to_lowercase();
        let mut p = ParsedRelease::default();
        if let Some(i) = l.find("s0")
            && let (Ok(s), Some(e)) = (l[i + 1..i + 3].parse(), l[i + 3..].strip_prefix('e'))
        {
            p.season = Some(s);
            p.episodes = vec![e[..2].parse().unwrap()];
        }
        p
    }

    fn q(qu: Quality) -> ParsedRelease {
        ParsedRelease {
            quality: qu,
            ..Default::default()
        }
    }

    #[test]
    fn movie_takes_the_largest_video_and_skips_samples() {
        let root = Path::new("/lib");
        let files = vec![
            ("/dl/M/m.sample.mkv".into(), 900),
            ("/dl/M/Sample/x.mkv".into(), 800),
            ("/dl/M/movie.mkv".into(), 500),
            ("/dl/M/movie.nfo".into(), 9000),
        ];
        let t = title(MediaKind::Movie, "Night: Train");
        let p = plan(
            &t,
            &lib(MediaKind::Movie, root),
            &[unit(5, "Night: Train", None, None)],
            &q(Quality::Bluray1080),
            &files,
            &parse,
        );
        assert_eq!(
            p.moves,
            [Move {
                unit: 5,
                src: "/dl/M/movie.mkv".into(),
                dest: "/lib/Night - Train (2020)/Night - Train (2020) Bluray-1080p.mkv".into(),
            }]
        );
        assert!(p.missing.is_empty());
    }

    #[test]
    fn season_pack_matches_episodes_by_number_and_reports_missing() {
        let root = Path::new("/lib");
        let files = vec![
            ("/dl/P/Show.S01E02.mkv".into(), 5),
            ("/dl/P/Show.S01E01.mkv".into(), 5),
        ];
        let units = [
            unit(1, "Pilot", Some(1), Some(1)),
            unit(2, "Two", Some(1), Some(2)),
            unit(3, "Three", Some(1), Some(3)),
        ];
        let mut rel = q(Quality::WebDl1080);
        rel.proper = true;
        let p = plan(
            &title(MediaKind::Series, "Show"),
            &lib(MediaKind::Series, root),
            &units,
            &rel,
            &files,
            &parse,
        );
        assert_eq!(p.moves.len(), 2);
        assert_eq!(p.moves[0].src, PathBuf::from("/dl/P/Show.S01E01.mkv"));
        assert_eq!(
            p.moves[0].dest,
            PathBuf::from(
                "/lib/Show (2020)/Season 01/Show - S01E01 - Pilot WEBDL-1080p Proper.mkv"
            )
        );
        assert_eq!(p.missing, [3]);
        // One episode, one unnamed file: that file.
        let one = [("/dl/x/video.mp4".into(), 5)];
        let p = plan(
            &title(MediaKind::Series, "Show"),
            &lib(MediaKind::Series, root),
            &units[1..2],
            &rel,
            &one,
            &parse,
        );
        assert_eq!(p.moves.len(), 1);
    }

    #[test]
    fn album_keeps_track_names_and_separates_discs() {
        let root = Path::new("/m");
        let files = vec![
            ("/dl/A/CD1/01 Intro.flac".into(), 5),
            ("/dl/A/CD2/01 Intro.flac".into(), 4),
            ("/dl/A/cover.jpg".into(), 4),
        ];
        let mut u = unit(9, "Bookends", None, None);
        u.year = Some(1968);
        let p = plan(
            &title(MediaKind::Music, "Simon & Garfunkel"),
            &lib(MediaKind::Music, root),
            &[u],
            &q(Quality::Flac),
            &files,
            &parse,
        );
        let d: Vec<_> = p.moves.iter().map(|m| m.dest.clone()).collect();
        assert_eq!(
            d,
            [
                PathBuf::from("/m/Simon & Garfunkel/Bookends (1968)/01 Intro.flac"),
                PathBuf::from("/m/Simon & Garfunkel/Bookends (1968)/CD2 - 01 Intro.flac"),
            ]
        );
    }

    #[test]
    fn book_picks_the_ebook() {
        let files = vec![
            ("/dl/B/book.epub".into(), 5),
            ("/dl/B/cover.jpg".into(), 50),
        ];
        let p = plan(
            &title(MediaKind::Book, "Ursula K. Le Guin"),
            &lib(MediaKind::Book, Path::new("/b")),
            &[unit(4, "The Dispossessed", None, None)],
            &q(Quality::Epub),
            &files,
            &parse,
        );
        assert_eq!(
            p.moves[0].dest,
            PathBuf::from("/b/Ursula K. Le Guin/The Dispossessed (2020)/The Dispossessed.epub")
        );
    }

    #[test]
    fn placing_links_never_overwrites_foreign_files_and_upgrades_after_the_new_file() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("lib");
        let src = d.path().join("dl/new.mkv");
        std::fs::create_dir_all(src.parent().unwrap()).unwrap();
        std::fs::write(&src, b"new").unwrap();
        let dest = root.join("M (2020)/M.mkv");
        let m = Move {
            unit: 1,
            src: src.clone(),
            dest: dest.clone(),
        };
        place(&root, &m, &HashSet::new()).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        assert!(src.exists(), "the download keeps seeding");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            assert_eq!(
                std::fs::metadata(&src).unwrap().ino(),
                std::fs::metadata(&dest).unwrap().ino(),
                "same file system: a hardlink"
            );
        }
        // Now a foreign file sits there: refused, untouched.
        std::fs::remove_file(&dest).unwrap();
        std::fs::write(&dest, b"user's").unwrap();
        assert!(
            place(&root, &m, &HashSet::new())
                .unwrap_err()
                .contains("left alone")
        );
        assert_eq!(std::fs::read(&dest).unwrap(), b"user's");
        // The same path as a managed file: replaced.
        let managed: HashSet<_> = [dest.clone()].into();
        place(&root, &m, &managed).unwrap();
        assert_eq!(std::fs::read(&dest).unwrap(), b"new");
        // Upgrade to another name: the old managed file goes only after the new one is in.
        let old = root.join("M (2020)/M.avi");
        std::fs::write(&old, b"old").unwrap();
        retire(
            &root,
            &[old.clone(), d.path().join("outside.mkv")],
            std::slice::from_ref(&dest),
        );
        assert!(!old.exists() && dest.exists());
        // Escapes are refused before anything is written.
        let bad = Move {
            unit: 1,
            src,
            dest: root.join("../x.mkv"),
        };
        assert!(
            place(&root, &bad, &HashSet::new())
                .unwrap_err()
                .contains("outside")
        );
        let leftovers = std::fs::read_dir(root.join("M (2020)")).unwrap().count();
        assert_eq!(leftovers, 1, "no temp file left");
    }

    // ------------------------------------------------------------ anime shapes

    /// A parser that reads nothing: the numbers come from the file names.
    fn blind(_: &str) -> ParsedRelease {
        ParsedRelease::default()
    }

    /// Episode list `(season, count)` as the provider gives it; `Ep{n}` names.
    fn episodes(seasons: &[(u32, u32)]) -> Vec<Unit> {
        let mut v = vec![];
        for (s, n) in seasons {
            for e in 1..=*n {
                v.push(unit(
                    u64::from(s * 100 + e),
                    &format!("Ep{e}"),
                    Some(*s),
                    Some(e),
                ));
            }
        }
        v
    }

    /// Sparse video files (no disk used) in a fresh download folder.
    fn download(root: &Path, dir: &str, names: &[String]) -> Vec<(PathBuf, u64)> {
        let d = root.join("dl").join(dir);
        std::fs::create_dir_all(&d).unwrap();
        names
            .iter()
            .map(|n| {
                let p = d.join(n);
                std::fs::File::create(&p)
                    .unwrap()
                    .set_len(50 << 20)
                    .unwrap();
                (p, 50 << 20)
            })
            .collect()
    }

    fn tree(root: &Path) -> Vec<String> {
        fn walk(d: &Path, out: &mut Vec<String>) {
            for e in std::fs::read_dir(d).unwrap().flatten() {
                out.push(e.path().display().to_string());
                if e.path().is_dir() {
                    walk(&e.path(), out);
                }
            }
        }
        let mut v = vec![];
        walk(root, &mut v);
        v.sort();
        v
    }

    fn run(
        tmp: &Path,
        all: &[Unit],
        wanted: impl Fn(&Unit) -> bool,
        dir: &str,
        names: Vec<String>,
    ) -> (Plan, Vec<Unit>, Vec<(PathBuf, u64)>) {
        let files = download(tmp, dir, &names);
        let units: Vec<Unit> = all.iter().filter(|u| wanted(u)).cloned().collect();
        let l = lib(MediaKind::Series, &tmp.join("lib"));
        let p = plan_in(
            &title(MediaKind::Series, "Show"),
            &l,
            &units,
            all,
            &q(Quality::Bluray1080),
            &files,
            &blind,
        );
        (p, units, files)
    }

    fn src_of(p: &Plan, unit: u64) -> String {
        let m = p.moves.iter().find(|m| m.unit == unit).unwrap();
        m.src.file_name().unwrap().to_str().unwrap().to_string()
    }

    #[test]
    fn season_in_the_release_name_applies_to_numbered_files_and_extras_are_ignored() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = "[sam] Fruits Basket (2019) 2nd Season v2 [BD 1080p FLAC]";
        let mut names: Vec<String> = (1..=25)
            .map(|n| {
                format!(
                    "[sam] Fruits Basket (2019) 2nd Season - {n:02} [BD 1080p FLAC] [8E903543].mkv"
                )
            })
            .collect();
        names.push(
            "[sam] Fruits Basket (2019) 2nd Season - NCOP 02 [BD 1080p FLAC] [8E903544].mkv".into(),
        );
        let all = episodes(&[(1, 25), (2, 25), (3, 13)]);
        let before = tree(tmp.path());
        let (p, units, _) = run(tmp.path(), &all, |u| u.season == Some(2), dir, names);
        assert_eq!(p.moves.len(), 25);
        assert!(p.missing.is_empty() && p.unmatched.is_empty(), "{p:?}");
        assert!(src_of(&p, 207).contains("- 07 ["));
        assert!(
            p.moves
                .iter()
                .all(|m| m.dest.starts_with(tmp.path().join("lib")))
        );
        assert!(p.moves[0].dest.to_str().unwrap().contains("Season 02"));
        // Placing writes below the library root only; the download folder stays as it was.
        let dl_before = tree(&tmp.path().join("dl"));
        let root = tmp.path().join("lib");
        for m in &p.moves {
            place(&root, m, &HashSet::new()).unwrap();
        }
        assert_eq!(tree(&tmp.path().join("dl")), dl_before);
        let after = tree(tmp.path());
        assert!(after.iter().all(|f| before.contains(f)
            || f.starts_with(&tmp.path().join("dl").display().to_string())
            || f.starts_with(&root.display().to_string())));
        // A second import does not touch what is there (not managed: refused, nothing overwritten).
        assert!(place(&root, &p.moves[0], &HashSet::new()).is_err());
        assert_eq!(report(&units, &p, &[]), (String::new(), None));
    }

    #[test]
    fn batch_over_several_seasons_is_numbered_through_the_episode_list() {
        let dir = "[Anime Time] Kaguya Sama - Love Is War (S01+S02+S03+OVA+PV) [BD][Dual Audio][1080p][HEVC 10bit x265][AAC][Eng Sub] [Batch]";
        let mut names: Vec<String> = (1..=37)
            .map(|n| format!("[Anime Time] Kaguya Sama - Love Is War - {n:02}.mkv"))
            .collect();
        for x in [
            "OP", "ED", "PV", "NCOP", "NCED", "OVA - 01", "OVA - 02", "OP2", "ED2", "CM", "Menu",
            "PV2", "NCOP2", "NCED2",
        ] {
            names.push(format!("[Anime Time] Kaguya Sama - Love Is War - {x}.mkv"));
        }
        assert_eq!(names.len(), 51);
        let all = episodes(&[(1, 12), (2, 12), (3, 13)]);
        // Every season wanted.
        let tmp = tempfile::tempdir().unwrap();
        let (p, ..) = run(tmp.path(), &all, |_| true, dir, names.clone());
        assert_eq!(p.moves.len(), 37, "{p:?}");
        assert!(p.unmatched.is_empty() && p.note.is_none(), "{p:?}");
        assert!(src_of(&p, 101).ends_with("- 01.mkv"));
        assert!(src_of(&p, 201).ends_with("- 13.mkv"));
        assert!(src_of(&p, 313).ends_with("- 37.mkv"));
        // Only the middle season wanted: just its files, the other ones are not an error.
        let tmp = tempfile::tempdir().unwrap();
        let (p, units, _) = run(
            tmp.path(),
            &all,
            |u| u.season == Some(2),
            dir,
            names.clone(),
        );
        assert_eq!(p.moves.len(), 12);
        assert!(src_of(&p, 212).ends_with("- 24.mkv"));
        assert_eq!(report(&units, &p, &[]).0, "");
        // The provider lists specials: an OVA file is season 0.
        let mut with = all.clone();
        with.push(unit(1, "Special", Some(0), Some(1)));
        let tmp = tempfile::tempdir().unwrap();
        let (p, ..) = run(tmp.path(), &with, |u| u.season == Some(0), dir, names);
        assert_eq!(p.moves.len(), 1);
        assert!(src_of(&p, 1).ends_with("OVA - 01.mkv"));
    }

    #[test]
    fn inconsistent_numbering_stays_unmatched_with_a_short_reason() {
        let dir = "Show (Complete)";
        let names: Vec<String> = (1..=37).map(|n| format!("Show - {n:02}.mkv")).collect();
        // The provider only knows 30 episodes: do not guess.
        let all = episodes(&[(1, 12), (2, 18)]);
        let tmp = tempfile::tempdir().unwrap();
        let (p, units, _) = run(tmp.path(), &all, |_| true, dir, names);
        assert!(p.moves.is_empty());
        assert_eq!(p.unmatched.len(), 37);
        assert!(p.note.is_some());
        let (short, details) = report(&units, &p, &[]);
        assert!(short.chars().count() <= 200, "{short}");
        assert!(
            short.contains("37 of 37 files not matched: Show - 01.mkv"),
            "{short}"
        );
        let details = details.unwrap();
        assert!(details.contains("Show - 37.mkv") && details.contains("S02E18 (Ep18)"));
    }

    #[test]
    fn season_and_extra_name_reading() {
        use Scope::*;
        let sc = |n: &str| scope(&[n]);
        assert!(matches!(sc("Fruits Basket 2nd Season - 01"), Season(2)));
        assert!(matches!(sc("Show Season 3 [BD]"), Season(3)));
        assert!(matches!(sc("Show.S02.1080p"), Season(2)));
        assert!(matches!(sc("Show Second Season"), Season(2)));
        assert!(matches!(sc("Kaguya-sama Love Is War III"), Season(3)));
        assert!(matches!(sc("Show S01+S02+S03"), Multi));
        assert!(matches!(sc("Show Seasons 1-3"), Multi));
        assert!(matches!(sc("Show Complete"), Multi));
        assert!(matches!(sc("Show - 01 [1080p]"), Unknown));
        assert!(matches!(sc("Show - Season - 01"), Unknown));
        let k = |n: &str| classify(Path::new(&format!("/dl/{n}")));
        assert!(k("[G] Show - NCOP 02 [BD].mkv") == Kind::Skip);
        assert!(k("Show - OP.mkv") == Kind::Skip);
        assert!(k("Show - Creditless Ending.mkv") == Kind::Skip);
        assert!(k("Show - 05.mkv") == Kind::Main);
        assert!(k("Special A - 05.mkv") == Kind::Main);
        assert!(k("Show - OVA 02.mkv") == Kind::Special(Some(2)));
        assert!(classify(Path::new("/dl/Show/Extras/a.mkv")) == Kind::Skip);
    }

    #[test]
    fn the_real_release_parser_gives_the_same_result_on_the_fansub_names() {
        let real = |n: &str| crate::real::parse_as(n, MediaKind::Series);
        let tmp = tempfile::tempdir().unwrap();
        let all = episodes(&[(1, 12), (2, 12), (3, 13)]);
        let names: Vec<String> = (1..=37)
            .map(|n| format!("[Anime Time] Kaguya Sama - Love Is War - {n:02}.mkv"))
            .collect();
        let files = download(tmp.path(), "Kaguya (S01+S02+S03+OVA+PV) [Batch]", &names);
        let p = plan_in(
            &title(MediaKind::Series, "Show"),
            &lib(MediaKind::Series, &tmp.path().join("lib")),
            &all,
            &all,
            &q(Quality::Bluray1080),
            &files,
            &real,
        );
        assert_eq!(p.moves.len(), 37, "{p:?}");
        let names: Vec<String> = (1..=25)
            .map(|n| {
                format!(
                    "[sam] Fruits Basket (2019) 2nd Season - {n:02} [BD 1080p FLAC] [8E903543].mkv"
                )
            })
            .collect();
        let files = download(
            tmp.path(),
            "[sam] Fruits Basket (2019) 2nd Season v2 [BD 1080p FLAC]",
            &names,
        );
        let u2 = all
            .iter()
            .filter(|u| u.season == Some(2))
            .cloned()
            .collect::<Vec<_>>();
        let p = plan_in(
            &title(MediaKind::Series, "Show"),
            &lib(MediaKind::Series, &tmp.path().join("lib")),
            &u2,
            &all,
            &q(Quality::Bluray1080),
            &files,
            &real,
        );
        assert_eq!(p.moves.len(), 12, "{p:?}");
        assert!(src_of(&p, 205).contains("- 05 ["));
    }
}
