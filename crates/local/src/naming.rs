//! File and folder naming rules. Pure: path in, `Parsed` out; nothing touches the disk.

use crate::{ExtraKind, Media, ProviderIds, fold};
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{
    path::{Path, PathBuf},
    sync::LazyLock,
};

macro_rules! re {
    ($s:expr) => {{
        static R: LazyLock<Regex> = LazyLock::new(|| Regex::new($s).unwrap());
        &*R
    }};
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Parsed {
    Movie {
        title: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        year: Option<u16>,
        ids: ProviderIds,
    },
    Episode {
        show: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        show_year: Option<u16>,
        season: u32,
        episode: u32,
        /// Last episode of a multi-episode file (`S01E02-E03`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        episode_end: Option<u32>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        title: Option<String>,
        ids: ProviderIds,
    },
    Track {
        artist: String,
        album: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        track: Option<u32>,
        title: String,
    },
    /// A trailer, featurette, theme song, ... that belongs to a title (decided by the scan, which sees the folder around it).
    Extra {
        extra: ExtraKind,
        title: String,
        /// The folder of the title it belongs to.
        owner: PathBuf,
        /// The file name it hangs on (`Heat (1995)` of `Heat (1995)-trailer`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        of: Option<String>,
    },
    /// Could not be classified; `title` is a cleaned-up guess for display.
    Unmatched { title: String },
}

/// A season folder: `Season 01`, `S2`, `Staffel 3`, `2. Staffel`, `Season 1 (2019)`, `Season 2024`, `Specials` -> season number (specials are 0).
pub fn season_dir(name: &str) -> Option<u32> {
    if re!(r"(?i)^(?:specials?|season[ ._-]*specials|especiales)$").is_match(name) {
        return Some(0);
    }
    let c = re!(
        r"(?i)^(?:season|series|staffel|saison|temporada|stagione|seizoen|sezon|sæson|säsong|sesong)[ ._-]*(\d{1,2}|(?:19|20)\d{2})(?:[ ._-]*[(\[].*|\s+-\s+.*)?$"
    )
    .captures(name)
    .or_else(|| re!(r"(?i)^s[ ._-]*(\d{1,2}|(?:19|20)\d{2})$").captures(name))
    .or_else(|| {
        re!(r"(?i)^(\d{1,2})(?:\.|st|nd|rd|th|ª|e|re|ère)?[ ._-]*(?:season|staffel|saison|temporada|stagione|sezon)$")
            .captures(name)
    })?;
    c[1].parse().ok()
}

/// A bare year as a folder name (`2024`): the season folder of a daily show.
fn year_dir(name: &str) -> bool {
    re!(r"^(?:19|20)\d{2}$").is_match(name)
}

/// The series folder of an episode file: its parent, or the parent's parent inside a season folder (for a file named by its air date also inside a `2024` folder).
pub fn show_dir(file: &Path) -> Option<&Path> {
    let parent = file.parent()?;
    match parent.file_name().and_then(|n| n.to_str()) {
        Some(n) if season_dir(n).is_some() => parent.parent(),
        Some(n)
            if year_dir(n)
                && file
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .is_some_and(|s| air_date(s).is_some()) =>
        {
            parent.parent()
        }
        _ => Some(parent),
    }
}

struct Date {
    start: usize,
    end: usize,
    year: u32,
    month: u32,
    day: u32,
}

/// The first `2024-03-18` / `2024.03.18` / `2024 03 18` in `s` (year first, one kind of separator, a possible month and day).
fn find_date(s: &str) -> Option<Date> {
    re!(r"(?:^|\D)((?:19|20)\d{2})([-._ ])(\d{2})([-._ ])(\d{2})(?:\D|$)")
        .captures_iter(s)
        .filter(|c| c[2] == c[4])
        .find_map(|c| {
            let d = Date {
                start: c.get(1)?.start(),
                end: c.get(5)?.end(),
                year: c[1].parse().ok()?,
                month: c[3].parse().ok()?,
                day: c[5].parse().ok()?,
            };
            ((1..=12).contains(&d.month) && (1..=31).contains(&d.day)).then_some(d)
        })
}

/// The air date in a file name, as `YYYY-MM-DD`.
pub fn air_date(stem: &str) -> Option<String> {
    find_date(&stem.replace('_', " ")).map(|d| format!("{:04}-{:02}-{:02}", d.year, d.month, d.day))
}

const PART: &str = r"(?i)(?:^|[\s._(\[-])(?:(?:cd|disc|disk|part|pt)[\s._-]?(\d{1,2})|dvd[\s._-]?([1-4]))(?:[)\]\s._-]|$)";

/// The part a file is of a film or episode split over several files (`cd1`, `disc 2`, `part3`, `pt4`). A title can hold one too (`Kill Bill Part 1`): it means something only next to other parts of the same title.
pub fn part_number(stem: &str) -> Option<u32> {
    let c = re!(PART).captures_iter(stem).last()?;
    c.get(1).or(c.get(2))?.as_str().parse().ok()
}

/// The name without its last part marker: equal for the parts of one stack.
pub fn without_part(stem: &str) -> String {
    match re!(PART).find_iter(stem).last() {
        Some(m) => format!("{} {}", &stem[..m.start()], &stem[m.end()..]),
        None => stem.to_string(),
    }
}

/// Picture height a file name claims (`1080p`, `4K`).
pub fn height_hint(stem: &str) -> Option<u32> {
    let c = re!(r"(?i)\b(?:(2160|1440|1080|720|576|480)[pi]|(4k|uhd))\b").captures(stem)?;
    match c.get(1) {
        Some(h) => h.as_str().parse().ok(),
        None => Some(2160),
    }
}

const EDITION: &str = r"(?i)\{edition-([^}]*)\}";

/// What follows `title` in `s`, comparing letters and digits only; `None` when `s` does not start with it.
fn after_title<'a>(s: &'a str, title: &str) -> Option<&'a str> {
    let want = alnum(title);
    let mut want = want.chars().peekable();
    want.peek()?;
    for (i, c) in s.char_indices().filter(|(_, c)| c.is_alphanumeric()) {
        for l in c.to_lowercase() {
            if want.next() != Some(l) {
                return None;
            }
        }
        if want.peek().is_none() {
            let rest = &s[i + c.len_utf8()..];
            return (!rest.starts_with(char::is_alphanumeric)).then_some(rest);
        }
    }
    None
}

/// What tells a version of a title from the others: the edition and whatever follows title and year (`4K`, `Director's Cut`, `1080p BluRay`). Without `title` (episodes) the release tags are all there is to go by.
pub fn version_tag(stem: &str, title: Option<&str>) -> Option<String> {
    let edition = re!(EDITION).captures(stem).map(|c| c[1].trim().to_string());
    let s = without_part(&extract_ids(stem).0);
    let ungrouped = re!(r"^\s*[\[(][^\])]*[\])]\s*").replace(&s, "");
    let rest = title
        .and_then(|t| after_title(&s, t).or_else(|| after_title(&ungrouped, t)))
        .map(|r| re!(r"^[\s._-]*[(\[]?(?:19|20)\d{2}\b[)\]]?").replace(r, ""))
        .unwrap_or_else(|| s[cut_junk(&s).len()..].into());
    let rest = clean(&rest.replace(['[', ']', '(', ')', '{', '}'], " "));
    let tag = [edition.unwrap_or_default(), rest].join(" ");
    let tag = tag.trim();
    tag.chars()
        .any(char::is_alphanumeric)
        .then(|| tag.to_string())
}

fn extract_ids(s: &str) -> (String, ProviderIds) {
    let re = re!(r"(?i)[\[{](imdb|tmdb|tvdb)(?:id)?[-=: ]([a-z0-9]+)[\]}]");
    let mut ids = ProviderIds::default();
    for c in re.captures_iter(s) {
        let v = Some(c[2].to_string());
        match c[1].to_lowercase().as_str() {
            "imdb" => ids.imdb = v,
            "tmdb" => ids.tmdb = v,
            _ => ids.tvdb = v,
        }
    }
    let s = re.replace_all(s, "");
    (re!(EDITION).replace_all(&s, "").into_owned(), ids)
}

/// Dots/underscores are separators only when the name has no spaces ("Mr. Robot" keeps its dot).
fn clean(s: &str) -> String {
    let s = if s.contains(' ') {
        s.replace('_', " ")
    } else {
        s.replace(['.', '_'], " ")
    };
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim_matches(|c: char| c == '-' || c == '.' || c.is_whitespace())
        .to_string()
}

/// Bumped when the naming rules change what a path parses to: an older index is parsed again on the next scan.
pub const RULES_REV: u32 = 5;

/// Release-tag words (quality, source, codec, audio, hash): a bracket group holding one is not part of a title.
fn is_junk_group(inner: &str) -> bool {
    let re = re!(
        r"(?i)\b(?:\d{3,4}[pi]|\d{3,4}x\d{3,4}|4k|uhd|bd(?:rip|remux)?|blu-?ray|brrip|web-?(?:dl|rip)?|hdtv|dvd(?:rip)?|hdrip|[xh]\.?26[45]|hevc|avc|av1|(?:8|10)-?bit|hi10p?|aac|flac|opus|e?-?ac-?3|dts(?:-hd)?|ddp?\d*|truehd|atmos|dual[ -]?audio|multi(?:ple)?[ -]?(?:subs?|subtitles?|audio)?|subs?|subtitles?|dubbed|batch|uncensored|uncut|remux|proper|repack|hdr10?|sdr|v\d|amzn|nf|dsnp|hmax)\b"
    );
    let t = inner.trim();
    re.is_match(t) || (t.len() == 8 && t.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Does `s` hold a title (letters), apart from episode numbering and years?
fn has_title_text(s: &str) -> bool {
    let s = re!(
        r"(?i)\bs\d{1,4}[ ._-]?e\d{1,4}\b|\b\d{1,2}x\d{2,3}\b|\b(?:19|20)\d{2}\b|[\s-]+\d{1,3}(?:v\d)?\s*$"
    )
    .replace_all(s, " ");
    // ponytail: a title of digits and symbols (`0 + 2 = 1`) counts from two characters on, so `[REC] 2` keeps its bracket word.
    s.chars().any(char::is_alphabetic) || s.chars().filter(|c| c.is_alphanumeric()).count() >= 2
}

/// Remove release-tag groups (`[1080p]`, `(BD)`, `[HEVC x265 10bit]`, `[ABCD1234]`) and a leading fansub group (`[Breeze]`) as long as a title remains. Bracket groups that belong to the title (`[REC] (2007)`) stay. Also tells whether a fansub group was removed.
fn tidy(s: &str) -> (String, bool) {
    let mut out = re!(r"[\[(]([^\[\]()]*)[\])]")
        .replace_all(s, |c: &regex::Captures| {
            if is_junk_group(&c[1]) {
                " ".to_string()
            } else {
                c[0].to_string()
            }
        })
        .into_owned();
    let mut group = false;
    // ponytail: `[REC] 2` loses its bracket word (a one-word group looks like a fansub tag); a name with no title text after the group keeps it.
    while let Some(c) = re!(r"^\s*[\[(]([^\[\]()]*)[\])]\s*(.*)$").captures(&out) {
        let (inner, rest) = (c[1].to_string(), c[2].to_string());
        if !inner.chars().any(char::is_alphabetic) {
            break;
        }
        if has_title_text(&rest) {
            out = rest;
        } else if group {
            // `[Group][Title] - 01`: the title was the bracketed part.
            out = format!("{inner} {rest}");
            break;
        } else {
            break;
        }
        group = true;
    }
    (out.trim().to_string(), group)
}

/// Drop brackets that have no partner (what cutting at a release tag leaves behind).
fn balance(s: &str) -> String {
    let mut keep = vec![true; s.chars().count()];
    for (open, close) in [('[', ']'), ('(', ')')] {
        let mut stack = vec![];
        for (i, c) in s.chars().enumerate() {
            if c == open {
                stack.push(i);
            } else if c == close && stack.pop().is_none() {
                keep[i] = false;
            }
        }
        for i in stack {
            keep[i] = false;
        }
    }
    s.chars()
        .zip(keep)
        .filter_map(|(c, k)| k.then_some(c))
        .collect()
}

/// A display title for a file that is no title of its own (an extra).
pub(crate) fn display(stem: &str) -> String {
    finish(&tidy(stem).0).unwrap_or_else(|| stem.trim().to_string())
}

/// A display title from raw name text; `None` when nothing readable is left (just `[`, or only a tag).
fn finish(s: &str) -> Option<String> {
    let t = clean(&balance(&clean(s)));
    t.chars().any(char::is_alphanumeric).then_some(t)
}

/// `Show Season 2`, `Show S02`, `Show 2nd Season` -> (`Show`, 2). Only a suffix, and only when a name is left.
fn season_suffix(s: &str) -> (String, Option<u32>) {
    let re = re!(
        r"(?i)^(.+?)[\s._-]+(?:(?:season|series|staffel|saison|temporada|s)[\s._-]*(\d{1,2})|(\d{1,2})(?:st|nd|rd|th)[\s._-]+season)$"
    );
    match re.captures(s) {
        Some(c) => (
            c[1].trim().to_string(),
            c.get(2).or(c.get(3)).and_then(|m| m.as_str().parse().ok()),
        ),
        None => (s.to_string(), None),
    }
}

/// Other spellings of a title to try at a provider, the name itself first: without a `Season N` suffix, with a trailing roman numeral as a digit and back, without a `Part N` / subtitle, and the romaji spellings that differ (`ou`/`o`, `uu`/`u`, `wo`/`o`, macrons).
pub fn name_variants(name: &str) -> Vec<String> {
    let mut out = vec![name.trim().to_string()];
    let mut add = |v: String| {
        let v = clean(&v);
        if !v.is_empty() && !out.iter().any(|o| o.eq_ignore_ascii_case(&v)) {
            out.push(v);
        }
    };
    let base = season_suffix(name).0;
    add(base.clone());
    const ROMAN: [&str; 9] = ["II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"];
    if let Some((head, last)) = base.rsplit_once(' ') {
        if let Some(n) = ROMAN.iter().position(|r| r.eq_ignore_ascii_case(last)) {
            add(format!("{head} {}", n + 2));
            add(head.to_string());
        } else if let Ok(n @ 2..=10) = last.parse::<usize>() {
            add(format!("{head} {}", ROMAN[n - 2]));
            add(head.to_string());
        }
    }
    let no_part = re!(r"(?i)[\s:-]+(?:part|cour)\s*\d+\s*$").replace(&base, "");
    add(no_part.into_owned());
    if let Some(i) = base.find([':', '\u{ff1a}']).or_else(|| base.find(" - ")) {
        add(base[..i].to_string());
    }
    let folded = fold(&base);
    let romaji = re!(r"ou|uu").replace_all(&folded, |c: &regex::Captures| c[0][..1].to_string());
    add(romaji.replace(" wo ", " o "));
    out
}

/// Where a sequel's show joins its first season's show: the shorter show's name and the season the sequel marker implies (`None` for "Final Season": the files must name one).
#[derive(Clone, Debug, PartialEq)]
pub struct SequelOf {
    pub show: String,
    pub season: Option<u32>,
}

/// For each show whose name is another show's name followed by a sequel marker (`II`..`VI`, `Season N`, `3rd Season`, `Final Season`) and optional subtitle words, the show it belongs to. `shows` are the show names of one library; only names in that list can be the target, and the shortest one wins. Keyed by `fold(name)`.
pub fn sequel_aliases<'a>(
    shows: impl IntoIterator<Item = &'a str>,
) -> std::collections::HashMap<String, SequelOf> {
    let mut names: Vec<(String, &str)> = shows.into_iter().map(|s| (fold(s), s)).collect();
    names.sort();
    names.dedup_by(|a, b| a.0 == b.0);
    names.sort_by_key(|(f, _)| f.len());
    let marker = re!(
        r"^(?:(ii|iii|iv|v|vi)|season (\d{1,2})|(\d{1,2})(?:st|nd|rd|th) season|final season)(?: |$)"
    );
    let mut out = std::collections::HashMap::new();
    for (i, (long, _)) in names.iter().enumerate() {
        for (short, raw) in &names[..i] {
            let Some(rest) = long
                .strip_prefix(short.as_str())
                .and_then(|r| r.strip_prefix(' '))
            else {
                continue;
            };
            let Some(c) = marker.captures(rest) else {
                continue;
            };
            let n = match c.get(1).map(|m| m.as_str()) {
                Some("ii") => Some(2),
                Some("iii") => Some(3),
                Some("iv") => Some(4),
                Some("v") => Some(5),
                Some("vi") => Some(6),
                _ => c
                    .get(2)
                    .or(c.get(3))
                    .and_then(|m| m.as_str().parse::<u32>().ok()),
            };
            if n.is_some_and(|n| n < 2) {
                continue;
            }
            out.insert(
                long.clone(),
                SequelOf {
                    show: (*raw).to_string(),
                    season: n,
                },
            );
            break;
        }
    }
    out
}

/// Cut at the first release-tag token (`1080p`, `BluRay`, `x264`, ...).
fn cut_junk(s: &str) -> &str {
    let re = re!(
        r"(?i)\b(2160p|1080[pi]|720p|480p|4k|uhd|blu-?ray|bdrip|brrip|web-?dl|web-?rip|hdtv|dvdrip|hdrip|x26[45]|h\.?26[45]|hevc|remux|proper|repack|multi|hdr10?|10bit|hi10p?|aac|flac|dts|ac3|dual[ ._-]?audio|uncensored)\b"
    );
    re.find(s).map_or(s, |m| &s[..m.start()])
}

/// The year in `s` with a non-empty title before it, (title end, year): the first one in brackets, else the last plausible one.
fn find_year(s: &str) -> Option<(usize, u16)> {
    let bracketed = re!(r"[(\[]((?:19|20)\d{2})[)\]]")
        .captures_iter(s)
        .find_map(|c| {
            let at = c.get(0)?.start();
            (!clean(&s[..at]).is_empty()).then(|| (at, c[1].parse().unwrap()))
        });
    if bracketed.is_some() {
        return bracketed;
    }
    // Searched again from the end of each hit: in `Wonder.Woman.1984.2020` both years share the dot between them.
    let re = re!(r"(?:^|[(\[._\s-])((?:19|20)\d{2})(?:$|[)\].\s_-])");
    let (mut at, mut last) = (0, None);
    while let Some(c) = re.captures_at(s, at) {
        let (all, y) = (c.get(0)?, c.get(1)?);
        if y.start() > 1 && !clean(&s[..all.start()]).is_empty() {
            last = Some((all.start(), y.as_str().parse().ok()?));
        }
        at = y.end();
    }
    last
}

fn merge(a: &mut ProviderIds, b: ProviderIds) {
    a.imdb = a.imdb.take().or(b.imdb);
    a.tmdb = a.tmdb.take().or(b.tmdb);
    a.tvdb = a.tvdb.take().or(b.tvdb);
}

/// `rel` is the path relative to the library root, including the file name.
pub fn parse(rel: &Path, media: Media) -> Parsed {
    let comps: Vec<&str> = rel.iter().filter_map(|c| c.to_str()).collect();
    let Some((file, dirs)) = comps.split_last() else {
        return Parsed::Unmatched {
            title: String::new(),
        };
    };
    let stem = Path::new(file)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(file);
    match media {
        Media::Audio => track(stem, dirs),
        Media::Video => episode(stem, dirs).unwrap_or_else(|| movie(stem, dirs)),
    }
}

fn track(stem: &str, dirs: &[&str]) -> Parsed {
    // Skip a trailing "Disc 1" / "CD2" folder.
    let dirs = match dirs.split_last() {
        Some((d, rest)) if re!(r"(?i)^(?:disc|disk|cd)[ ._-]*\d+$").is_match(d) => rest,
        _ => dirs,
    };
    let (track, title) = match re!(r"^(?:\d{1,2}-)?(\d{1,3})[ ._-]+(.+)$").captures(stem) {
        Some(c) => (c[1].parse().ok(), c[2].trim().to_string()),
        None => (None, stem.trim().to_string()),
    };
    match dirs {
        [.., artist, album] => Parsed::Track {
            artist: artist.to_string(),
            album: album.to_string(),
            track,
            title,
        },
        _ => Parsed::Unmatched { title },
    }
}

pub(crate) fn show_from_dir(name: &str) -> (String, Option<u16>, ProviderIds, Option<u32>) {
    let (n, ids) = extract_ids(name);
    let (n, _) = tidy(&n);
    let (n, year) = strip_year(&n);
    let (n, season) = season_suffix(&n);
    // `Show (2021) Season 2`: the year is behind the suffix.
    let (n, year) = match (season, year) {
        (Some(_), None) => strip_year(&n),
        _ => (n, year),
    };
    (finish(&n).unwrap_or(n), year, ids, season)
}

fn strip_year(s: &str) -> (String, Option<u16>) {
    // Trailing separators too: the prefix of "Show (2008) - S01E01.mkv" ends in " - ".
    match re!(r"\s*[(\[]((?:19|20)\d{2})[)\]][\s._-]*$").captures(s) {
        Some(c) => (clean(&s[..c.get(0).unwrap().start()]), c[1].parse().ok()),
        None => match re!(r"^(.+?)[\s._-]+((?:19|20)\d{2})[\s._-]*$").captures(s) {
            Some(c) => (clean(&c[1]), c[2].parse().ok()),
            None => (clean(s), None),
        },
    }
}

fn alnum(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// The episode number of a file name that gives no season (`Show - 03 [1080p]`, `E03`, `Ep 3`, `03`): absolute numbering, for a manual match to read as season 1.
pub fn absolute_number(stem: &str) -> Option<u32> {
    let (s, _) = tidy(&extract_ids(&stem.replace('_', " ")).0);
    let c =
        re!(r"(?i)(?:^|[\s._-]-[\s._-]*|^)(?:e|ep|episode)?[\s._]*(\d{1,3})(?:v\d)?(?:[\s._-]|$)")
            .captures(&s)?;
    c[1].parse().ok()
}

fn last_number(s: &str) -> Option<u32> {
    re!(r"\d+").find_iter(s).last()?.as_str().parse().ok()
}

fn episode(stem: &str, dirs: &[&str]) -> Option<Parsed> {
    let (s, mut ids) = extract_ids(stem);
    let (s, grouped) = tidy(&s.replace('_', " "));
    let season_from_dir = dirs.last().and_then(|d| season_dir(d));
    // Folder the show name can come from: above the season folder, else the parent.
    let date = find_date(&s);
    let show_folder = match (season_from_dir, dirs) {
        (None, [.., show, year]) if date.is_some() && year_dir(year) => Some(*show),
        (Some(_), [.., show, _]) => Some(*show),
        (Some(_), _) => None,
        (None, [.., show]) => Some(*show),
        _ => None,
    };
    let folder = show_folder.map(show_from_dir);

    let (season, first, end, prefix, rest);
    if let Some(c) =
        re!(r"(?i)\bs(\d{4}|\d{1,2})(?:[ ._-]|\s-\s)?ep?(\d{1,4})((?:[ ._-]?(?:[+&] ?)?e\d{1,4}|-(?:s\d{1,4}e)?\d{1,3}\b)*)").captures(&s)
    {
        let m = c.get(0).unwrap();
        season = c[1].parse().ok()?;
        first = c[2].parse().ok()?;
        end = last_number(&c[3]);
        (prefix, rest) = (&s[..m.start()], &s[m.end()..]);
    } else if let Some(c) =
        re!(r"(?i)\b(\d{1,2})x(\d{2,3})((?:[-+](?:\d{1,2}x)?\d{2,3}\b|x\d{2,3}\b)*)\b").captures(&s)
    {
        let m = c.get(0).unwrap();
        season = c[1].parse().ok()?;
        first = c[2].parse().ok()?;
        end = last_number(&c[3]);
        (prefix, rest) = (&s[..m.start()], &s[m.end()..]);
    } else if let Some(c) =
        re!(r"(?i)\bseason[ ._-]*(\d{1,2})[ ._,-]*episode[ ._-]*(\d{1,4})\b").captures(&s)
    {
        let m = c.get(0).unwrap();
        season = c[1].parse().ok()?;
        first = c[2].parse().ok()?;
        end = None;
        (prefix, rest) = (&s[..m.start()], &s[m.end()..]);
    } else if let Some(d) = date.filter(|d| {
        s[..d.start].contains(char::is_alphabetic)
            || season_from_dir.is_some()
            || dirs.last().is_some_and(|n| year_dir(n))
    }) {
        // Daily shows: the year is the season and month and day the episode number (`318` for 18 March), so the order is the air order and a new file never renumbers the others.
        season = if season_from_dir == Some(0) { 0 } else { d.year };
        first = d.month * 100 + d.day;
        end = None;
        (prefix, rest) = (&s[..d.start], &s[d.end..]);
    } else if let (Some(sn), Some(c)) = (
        season_from_dir,
        re!(r"(?i)^e?(\d{1,3})(?:[ ._-]+-?\s*([\p{L}\p{N}].*))?$").captures(&s),
    ) {
        // "Season 01/02 - Name.mkv"
        season = sn;
        first = c[1].parse().ok()?;
        end = None;
        prefix = "";
        rest = c.get(2).map_or("", |m| m.as_str());
    } else if let Some(c) = re!(
        r"(?i)^(.+?)[\s._-]+-[\s._-]*(?:e|ep|episode)?[\s._]*(\d{1,3})(?:v\d)?(?:[\s._-]+(.*))?$"
    )
    .captures(&s)
        && (grouped
            || folder
                .as_ref()
                .is_some_and(|f| alnum(&f.0) == alnum(&season_suffix(&strip_year(&c[1]).0).0)))
    {
        // Absolute numbering of fansub releases: "[Group] Show - 03 [1080p].mkv" is season 1 unless the name or folder says a season.
        let name = strip_year(&c[1]).0;
        season = season_suffix(&name)
            .1
            .or(folder.as_ref().and_then(|f| f.3))
            .or(season_from_dir)
            .unwrap_or(1);
        first = c[2].parse().ok()?;
        end = None;
        prefix = c.get(1).unwrap().as_str();
        rest = c.get(3).map_or("", |m| m.as_str());
    } else if let (Some(f), Some(c)) = (
        folder.as_ref(),
        re!(r"(?i)^(?:e|ep|episode)[ ._]*(\d{1,3})(?:v\d)?(?:[ ._-]+-?\s*([\p{L}\p{N}].*))?$")
            .captures(&s),
    ) {
        // "Show/E01.mkv", "Show/Ep 01.mkv": absolute numbering, season 1 unless the folder says a season.
        season = f.3.unwrap_or(1);
        first = c[1].parse().ok()?;
        end = None;
        prefix = "";
        rest = c.get(2).map_or("", |m| m.as_str());
    } else {
        return None;
    }

    let (mut show, mut show_year) = strip_year(prefix);
    show = season_suffix(&show).0;
    if let Some((fname, fyear, fids, _)) = folder {
        merge(&mut ids, fids);
        // The folder spells the name the user chose; the file may only differ in brackets or case.
        if show.is_empty() || alnum(&show) == alnum(&fname) {
            show = fname;
            show_year = fyear.or(show_year);
        } else {
            show_year = show_year.or(fyear);
        }
    }
    let show = finish(&show)?;
    // `-GRP`: the scene group after the last tag.
    let title = finish(&re!(r"\s+-[A-Za-z0-9]+$").replace(cut_junk(rest).trim_end(), ""));
    Some(Parsed::Episode {
        show,
        show_year,
        season,
        episode: first,
        // A far-off second number is something else (`S01E02-720`).
        episode_end: end.filter(|e| *e > first && *e - first < 100),
        title,
        ids,
    })
}

fn movie(stem: &str, dirs: &[&str]) -> Parsed {
    let (s, mut ids) = extract_ids(stem);
    let (s, _) = tidy(&s);
    let s = cut_junk(&s);
    let (mut title, mut year) = match find_year(s) {
        Some((end, y)) => (finish(&s[..end]), Some(y)),
        None => (finish(s), None),
    };
    // `Title (Year)/movie.mkv`: fall back to the folder for what the file name lacks.
    if let Some(folder) = dirs.last() {
        let (f, fids) = extract_ids(folder);
        merge(&mut ids, fids);
        let f = tidy(&f).0;
        let f = cut_junk(&f);
        let found = find_year(f);
        let named = found.and_then(|(end, _)| finish(&f[..end]));
        // The folder names the film and the file adds a version or part to that name: `Title (Year)/Title - Director's Cut.mkv`, `Title-cd1.mkv`.
        if let (None, Some(t), Some(name)) = (year, &title, &named)
            && let Some(rest) = after_title(t, name)
            && (rest.starts_with(" - ")
                || rest.starts_with([' ', '-']) && re!(PART).is_match(rest)
                || rest.trim_start().starts_with(['[', '(']))
        {
            title = named;
        }
        if year.is_none() {
            year = found.map(|(_, y)| y);
        }
        if title
            .as_ref()
            .is_none_or(|t| re!(r"(?i)^(?:(?:movie|film|video|main)(?:[\s-]+(?:cd|disc|part|pt)\s*\d+)?|(?:cd|disc|part|pt)\s*\d+)$").is_match(t))
        {
            title = match found {
                Some((end, _)) => finish(&f[..end]),
                None => finish(f),
            }
            .or(title);
        }
    }
    // Never empty and never a lone bracket: the folder, then the file name as it is.
    let title = title
        .or_else(|| dirs.last().and_then(|d| finish(d)))
        .unwrap_or_else(|| stem.trim().to_string());
    if year.is_none() && ids == ProviderIds::default() {
        return Parsed::Unmatched { title };
    }
    Parsed::Movie { title, year, ids }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(p: &str) -> Parsed {
        parse(Path::new(p), Media::Video)
    }
    fn ep(show: &str, season: u32, episode: u32, end: Option<u32>, title: Option<&str>) -> Parsed {
        Parsed::Episode {
            show: show.into(),
            show_year: None,
            season,
            episode,
            episode_end: end,
            title: title.map(Into::into),
            ids: ProviderIds::default(),
        }
    }
    fn mv(title: &str, year: Option<u16>) -> Parsed {
        Parsed::Movie {
            title: title.into(),
            year,
            ids: ProviderIds::default(),
        }
    }

    #[test]
    fn movies() {
        assert_eq!(v("Heat (1995).mkv"), mv("Heat", Some(1995)));
        assert_eq!(v("Heat (1995)/Heat (1995).mkv"), mv("Heat", Some(1995)));
        assert_eq!(
            v("The.Matrix.1999.1080p.BluRay.x264-GRP.mkv"),
            mv("The Matrix", Some(1999))
        );
        assert_eq!(
            v("Blade Runner 2049 (2017) 2160p.mkv"),
            mv("Blade Runner 2049", Some(2017))
        );
        assert_eq!(v("2012 (2009).mp4"), mv("2012", Some(2009)));
        // year only in the folder; generic file name
        assert_eq!(v("Alien (1979)/movie.mkv"), mv("Alien", Some(1979)));
    }

    #[test]
    fn movie_provider_tags() {
        let Parsed::Movie { title, year, ids } = v("Arrival [imdbid-tt2543164] (2016).mkv") else {
            panic!()
        };
        assert_eq!((title.as_str(), year), ("Arrival", Some(2016)));
        assert_eq!(ids.imdb.as_deref(), Some("tt2543164"));
        let Parsed::Movie { title, year, ids } = v("Dune {tmdb-438631}.mkv") else {
            panic!()
        };
        assert_eq!((title.as_str(), year), ("Dune", None));
        assert_eq!(ids.tmdb.as_deref(), Some("438631"));
        // tag in the folder name
        let Parsed::Movie { ids, .. } = v("Dune [tmdbid-438631]/Dune (2021).mkv") else {
            panic!()
        };
        assert_eq!(ids.tmdb.as_deref(), Some("438631"));
    }

    #[test]
    fn tv_forms() {
        assert_eq!(
            v("Show/Season 01/Show - S01E02 - Pilot.mkv"),
            ep("Show", 1, 2, None, Some("Pilot"))
        );
        assert_eq!(
            v("Show.Name.s1e2.720p.mkv"),
            ep("Show Name", 1, 2, None, None)
        );
        assert_eq!(
            v("Show - 1x02 - Name.mkv"),
            ep("Show", 1, 2, None, Some("Name"))
        );
        assert_eq!(v("Show - S01E02-E03.mkv"), ep("Show", 1, 2, Some(3), None));
        assert_eq!(v("Show S01E02E03.mkv"), ep("Show", 1, 2, Some(3), None));
        assert_eq!(
            v("Show S01E02-03 Two Parter.mkv"),
            ep("Show", 1, 2, Some(3), Some("Two Parter"))
        );
        // a resolution after the episode is not a second episode
        assert_eq!(v("Show S01E02-1080p.mkv"), ep("Show", 1, 2, None, None));
        // resolution in a file name is not an episode marker
        assert!(matches!(
            v("Clip 1920x1080 (2020).mkv"),
            Parsed::Movie { .. }
        ));
    }

    #[test]
    fn tv_show_from_folder() {
        assert_eq!(
            v("Breaking Bad (2008) [tvdbid-81189]/Season 02/S02E03.mkv"),
            Parsed::Episode {
                show: "Breaking Bad".into(),
                show_year: Some(2008),
                season: 2,
                episode: 3,
                episode_end: None,
                title: None,
                ids: ProviderIds {
                    tvdb: Some("81189".into()),
                    ..Default::default()
                },
            }
        );
        // "NN - Name" inside a season folder
        assert_eq!(
            v("Show/Season 3/04 - Four.mkv"),
            ep("Show", 3, 4, None, Some("Four"))
        );
        // file directly in the show folder
        assert_eq!(v("Show/S01E01.mkv"), ep("Show", 1, 1, None, None));
        // dotted name keeps its dot when it has spaces
        assert_eq!(v("Mr. Robot S01E01.mkv"), ep("Mr. Robot", 1, 1, None, None));
        // Sonarr's "Show (Year) - S01E01 - Title": the year leaves the name
        let Parsed::Episode {
            show, show_year, ..
        } = v("Lost (2004)/Season 01/Lost (2004) - S01E02 - Pilot.mkv")
        else {
            panic!()
        };
        assert_eq!((show.as_str(), show_year), ("Lost", Some(2004)));
    }

    #[test]
    fn episodes_without_a_season_are_season_one() {
        assert_eq!(v("Show/Show - E01.mkv"), ep("Show", 1, 1, None, None));
        assert_eq!(
            v("Show/Show - Ep 02 - Name.mkv"),
            ep("Show", 1, 2, None, Some("Name"))
        );
        assert_eq!(v("Show/E03.mkv"), ep("Show", 1, 3, None, None));
        assert_eq!(v("Show/Ep 04.mkv"), ep("Show", 1, 4, None, None));
        assert_eq!(
            v("Show/Episode 05 - Name.mkv"),
            ep("Show", 1, 5, None, Some("Name"))
        );
        // a lone `E01` outside any show folder is nothing to go by
        assert!(!matches!(v("E01.mkv"), Parsed::Episode { .. }));
    }

    #[test]
    fn absolute_numbers_for_a_manual_match() {
        for (n, e) in [
            ("Show - 03 [1080p]", 3),
            ("Show - E01", 1),
            ("E12", 12),
            ("Ep 7", 7),
            ("04", 4),
            ("[Grp] Show - 05v2 [x264]", 5),
        ] {
            assert_eq!(absolute_number(n), Some(e), "{n}");
        }
        assert_eq!(absolute_number("Show 1080p"), None);
    }

    #[test]
    fn specials() {
        assert_eq!(
            v("Show/Specials/Show - S00E01 - Behind.mkv"),
            ep("Show", 0, 1, None, Some("Behind"))
        );
        assert_eq!(
            v("Show/Specials/01 - Extra.mkv"),
            ep("Show", 0, 1, None, Some("Extra"))
        );
        assert_eq!(season_dir("Season 00"), Some(0));
        assert_eq!(season_dir("S2"), Some(2));
        assert_eq!(season_dir("Seasonal"), None);
    }

    #[test]
    fn show_dir_resolution() {
        assert_eq!(
            show_dir(Path::new("/r/Show/Season 01/a.mkv")),
            Some(Path::new("/r/Show"))
        );
        assert_eq!(
            show_dir(Path::new("/r/Show/a.mkv")),
            Some(Path::new("/r/Show"))
        );
    }

    #[test]
    fn music() {
        let t = |p: &str| parse(Path::new(p), Media::Audio);
        assert_eq!(
            t("Artist/Album/01 - Song.flac"),
            Parsed::Track {
                artist: "Artist".into(),
                album: "Album".into(),
                track: Some(1),
                title: "Song".into()
            }
        );
        assert_eq!(
            t("Artist/Album/Disc 2/1-07 Song.mp3"),
            Parsed::Track {
                artist: "Artist".into(),
                album: "Album".into(),
                track: Some(7),
                title: "Song".into()
            }
        );
        assert!(matches!(
            t("Artist/Album/Untitled.mp3"),
            Parsed::Track { track: None, .. }
        ));
        assert!(matches!(t("Song.mp3"), Parsed::Unmatched { .. }));
    }

    #[test]
    fn unmatched() {
        assert_eq!(
            v("random clip.mp4"),
            Parsed::Unmatched {
                title: "random clip".into()
            }
        );
        assert!(matches!(v("Concerts/clip.mp4"), Parsed::Unmatched { .. }));
    }

    /// `M Title (Year)`, `E Show (Year) S01E02[-E03] | Title`, `U Title`.
    fn show(p: &Parsed) -> String {
        match p {
            Parsed::Movie { title, year, .. } => {
                format!(
                    "M {title}{}",
                    year.map(|y| format!(" ({y})")).unwrap_or_default()
                )
            }
            Parsed::Episode {
                show,
                show_year,
                season,
                episode,
                episode_end,
                title,
                ..
            } => format!(
                "E {show}{} S{season:02}E{episode:02}{}{}",
                show_year.map(|y| format!(" ({y})")).unwrap_or_default(),
                episode_end.map(|e| format!("-E{e:02}")).unwrap_or_default(),
                title
                    .as_ref()
                    .map(|t| format!(" | {t}"))
                    .unwrap_or_default()
            ),
            Parsed::Unmatched { title } => format!("U {title}"),
            Parsed::Track { .. } => "T".into(),
            Parsed::Extra { .. } => "X".into(),
        }
    }

    /// Fansub, scene and Sonarr / Radarr names as they come off a download.
    const CASES: &[(&str, &str)] = &[
        // fansub groups, SxxExx
        (
            "[Breeze] Mushoku Tensei/[Breeze] Mushoku Tensei - S01E03 [1080p].mkv",
            "E Mushoku Tensei S01E03",
        ),
        (
            "[FrixySubs] Mushoku Tensei - S01E03 [1080p].mkv",
            "E Mushoku Tensei S01E03",
        ),
        (
            "Mushoku Tensei/[FrixySubs] Mushoku Tensei - S01E03 [1080p].mkv",
            "E Mushoku Tensei S01E03",
        ),
        (
            "Mushoku Tensei/Mushoku Tensei - S01E03.mkv",
            "E Mushoku Tensei S01E03",
        ),
        (
            "[Breeze] Mushoku Tensei/Mushoku Tensei - S01E04.mkv",
            "E Mushoku Tensei S01E04",
        ),
        (
            "[Group] Show - S01E02 [BD 1080p HEVC x265 10bit] [Dual-Audio] [ABCD1234].mkv",
            "E Show S01E02",
        ),
        ("[Group] Show S01E02 [720p][AAC].mkv", "E Show S01E02"),
        ("(Group) Show - S02E10 (1080p).mkv", "E Show S02E10"),
        (
            "[SubsPlease] Show - S01E01 (1080p) [A1B2C3D4].mkv",
            "E Show S01E01",
        ),
        (
            "[Erai-raws] Show - S01E05 [1080p][Multiple Subtitle].mkv",
            "E Show S01E05",
        ),
        (
            "[Judas] Show - S01E06 [Dual Audio][BDRip 1080p].mkv",
            "E Show S01E06",
        ),
        (
            "[Group] Show S01E01 - The Beginning [1080p].mkv",
            "E Show S01E01 | The Beginning",
        ),
        (
            "[Group] Show - S01E01 - The Beginning (BD 1080p HEVC).mkv",
            "E Show S01E01 | The Beginning",
        ),
        ("[Group] [1080p] Show - S01E01.mkv", "E Show S01E01"),
        ("[Group][Show] S01E01.mkv", "E Show S01E01"),
        (
            "[SubsPlease] [Oshi no Ko] - S01E01 [1080p].mkv",
            "E Oshi no Ko S01E01",
        ),
        (
            "Oshi no Ko/[Oshi no Ko] - S01E02 [1080p].mkv",
            "E Oshi no Ko S01E02",
        ),
        (
            "Oshi no Ko/Season 01/Oshi no Ko - S01E03.mkv",
            "E Oshi no Ko S01E03",
        ),
        (
            "Horimiya/Horimiya - S01E04 [BD 1080p x265].mkv",
            "E Horimiya S01E04",
        ),
        (
            "Horimiya/Season 1/Horimiya - 05 [1080p].mkv",
            "E Horimiya S01E05",
        ),
        (
            "[Group] 0 + 2 = 1 - S01E01 [1080p].mkv",
            "E 0 + 2 = 1 S01E01",
        ),
        ("0 + 2 = 1/S01E02.mkv", "E 0 + 2 = 1 S01E02"),
        (
            "0 + 2 = 1/Season 01/0 + 2 = 1 - S01E03.mkv",
            "E 0 + 2 = 1 S01E03",
        ),
        ("Show/Season 1/0 + 2 = 1.mkv", "U 0 + 2 = 1"),
        // absolute numbering
        (
            "[Breeze] Mushoku Tensei - 03 [1080p].mkv",
            "E Mushoku Tensei S01E03",
        ),
        (
            "[Breeze] Mushoku Tensei/[Breeze] Mushoku Tensei - 12 [1080p].mkv",
            "E Mushoku Tensei S01E12",
        ),
        ("[Group] Show - 07v2 [1080p].mkv", "E Show S01E07"),
        ("[Group] Show - 101 [1080p].mkv", "E Show S01E101"),
        (
            "[Group] Show - 03 - Episode Name [1080p].mkv",
            "E Show S01E03 | Episode Name",
        ),
        ("[Group] Show Season 2 - 03 [1080p].mkv", "E Show S02E03"),
        (
            "Show Season 2/[Group] Show - 03 [1080p].mkv",
            "E Show S02E03",
        ),
        ("Show/Show - 04.mkv", "E Show S01E04"),
        ("Show/Season 2/Show - 04 [720p].mkv", "E Show S02E04"),
        ("[Group] Show - 2019 [1080p].mkv", "M Show (2019)"),
        // season suffixes in folder names
        (
            "Mushoku Tensei Season 2/Mushoku Tensei Season 2 - S02E01.mkv",
            "E Mushoku Tensei S02E01",
        ),
        (
            "Mushoku Tensei Season 2/S02E02.mkv",
            "E Mushoku Tensei S02E02",
        ),
        ("Mushoku Tensei S02/S02E03.mkv", "E Mushoku Tensei S02E03"),
        (
            "Mushoku Tensei 2nd Season/S02E04.mkv",
            "E Mushoku Tensei S02E04",
        ),
        (
            "Mushoku Tensei (2021) Season 2/S02E05.mkv",
            "E Mushoku Tensei (2021) S02E05",
        ),
        ("Re.Zero.Season.2/Re.Zero.S02E06.mkv", "E Re Zero S02E06"),
        ("Show Series 3/S03E01.mkv", "E Show S03E01"),
        ("Season 2/S02E01.mkv", "U S02E01"),
        // dots and underscores
        (
            "Show.Name.S01E02.1080p.WEB-DL.x264-GRP.mkv",
            "E Show Name S01E02",
        ),
        ("Show_Name_S01E02_720p.mkv", "E Show Name S01E02"),
        (
            "Show.Name.S01E02.The.Title.720p.HDTV.x264-GRP.mkv",
            "E Show Name S01E02 | The Title",
        ),
        (
            "Show_Name - S01E02 - Some_Title.mkv",
            "E Show Name S01E02 | Some Title",
        ),
        ("Mr. Robot S01E01.mkv", "E Mr. Robot S01E01"),
        ("Mr.Robot.S01E01.1080p.mkv", "E Mr Robot S01E01"),
        ("The.Office.US.S02E03.720p.mkv", "E The Office US S02E03"),
        (
            "Dr. Stone - S01E01 - Stone World.mkv",
            "E Dr. Stone S01E01 | Stone World",
        ),
        // scene
        (
            "The.Mandalorian.S02E08.Chapter.16.The.Rescue.1080p.DSNP.WEB-DL.DDP5.1.Atmos.H.264-GRP.mkv",
            "E The Mandalorian S02E08 | Chapter 16 The Rescue",
        ),
        (
            "Game.of.Thrones.S08E06.The.Iron.Throne.2160p.WEB-DL.mkv",
            "E Game of Thrones S08E06 | The Iron Throne",
        ),
        (
            "Show.2019.S01E01.1080p.BluRay.x265.10bit-GRP.mkv",
            "E Show (2019) S01E01",
        ),
        (
            "Show (2019) S01E01 REPACK 1080p.mkv",
            "E Show (2019) S01E01",
        ),
        ("show.name.1x02.hdtv.avi", "E show name S01E02"),
        ("Show Name 2x14 - Title.mkv", "E Show Name S02E14 | Title"),
        ("Show.S01E01E02.720p.mkv", "E Show S01E01-E02"),
        (
            "Show - S01E01-E03 - Triple.mkv",
            "E Show S01E01-E03 | Triple",
        ),
        ("Show S01E07 [1080p HEVC].mkv", "E Show S01E07"),
        ("Show.S00E01.Special.720p.mkv", "E Show S00E01 | Special"),
        // Sonarr
        (
            "Lost (2004)/Season 01/Lost (2004) - S01E02 - Pilot (2).mkv",
            "E Lost (2004) S01E02 | Pilot (2)",
        ),
        (
            "Breaking Bad (2008) [tvdbid-81189]/Season 02/Breaking Bad - S02E03 - Bit by a Dead Bee WEBDL-1080p.mkv",
            "E Breaking Bad (2008) S02E03 | Bit by a Dead Bee",
        ),
        (
            "Show/Season 01/Show - S01E01 - Title [WEBDL-1080p][AAC 2.0][x264]-GRP.mkv",
            "E Show S01E01 | Title",
        ),
        (
            "Show/Season 01/Show - S01E01 - Title Bluray-1080p Proper.mkv",
            "E Show S01E01 | Title",
        ),
        (
            "Show/Specials/Show - S00E02 - Behind.mkv",
            "E Show S00E02 | Behind",
        ),
        ("Show/Season 3/04 - Four.mkv", "E Show S03E04 | Four"),
        ("Show/Season 3/04.mkv", "E Show S03E04"),
        ("Show/Season 3/E05 [1080p].mkv", "E Show S03E05"),
        // junk episode titles fall back (None -> "Episode N" in the view)
        ("Show - S01E03 [1080p].mkv", "E Show S01E03"),
        ("Show - S01E03 - [1080p].mkv", "E Show S01E03"),
        ("Show - S01E03 - [.mkv", "E Show S01E03"),
        ("Show - S01E03 - ] (.mkv", "E Show S01E03"),
        ("Show - S01E03 - 1080p.mkv", "E Show S01E03"),
        ("Show - S01E03 - x265.mkv", "E Show S01E03"),
        (
            "[FrixySubs] Mushoku Tensei - S01E03 [.mkv",
            "E Mushoku Tensei S01E03",
        ),
        // movies
        ("Heat (1995).mkv", "M Heat (1995)"),
        (
            "The.Matrix.1999.1080p.BluRay.x264-GRP.mkv",
            "M The Matrix (1999)",
        ),
        (
            "[Group] Movie Name (2019) [1080p].mkv",
            "M Movie Name (2019)",
        ),
        (
            "[Group] Movie Name [BD 1080p HEVC x265 10bit] [Dual-Audio] [ABCD1234].mkv",
            "U Movie Name",
        ),
        (
            "[Group] Movie Name (2019) [BD 1080p HEVC x265 10bit] [Dual-Audio] [ABCD1234].mkv",
            "M Movie Name (2019)",
        ),
        ("[REC] (2007).mkv", "M [REC] (2007)"),
        ("[REC] (2007) [1080p].mkv", "M [REC] (2007)"),
        ("[REC]/[REC] (2007).mkv", "M [REC] (2007)"),
        (
            "(500) Days of Summer (2009).mkv",
            "M (500) Days of Summer (2009)",
        ),
        (
            "(500) Days of Summer (2009) 1080p BluRay.mkv",
            "M (500) Days of Summer (2009)",
        ),
        ("[Group] Your Name (2016) [BD].mkv", "M Your Name (2016)"),
        (
            "Your.Name.2016.JAPANESE.1080p.BluRay.x264.mkv",
            "M Your Name (2016)",
        ),
        (
            "Spirited Away (2001) [Dual Audio] [1080p].mkv",
            "M Spirited Away (2001)",
        ),
        (
            "Spirited Away (2001) {tmdb-129}.mkv",
            "M Spirited Away (2001)",
        ),
        ("Alien (1979)/movie.mkv", "M Alien (1979)"),
        ("Alien (1979)/[Group] movie [1080p].mkv", "M Alien (1979)"),
        (
            "Blade Runner 2049 (2017) 2160p.mkv",
            "M Blade Runner 2049 (2017)",
        ),
        ("2012 (2009).mp4", "M 2012 (2009)"),
        (
            "Movie Name (2019) [WEBDL-1080p][EAC3 5.1][h264]-GRP.mkv",
            "M Movie Name (2019)",
        ),
        (
            "Movie.Name.2019.REMUX.2160p.HDR10.mkv",
            "M Movie Name (2019)",
        ),
        ("Movie.Name.(2019).1080p.mkv", "M Movie Name (2019)"),
        ("Movie_Name_(2019)_720p.mkv", "M Movie Name (2019)"),
        ("Movie Name [2019].mkv", "M Movie Name (2019)"),
        (
            "Movie Name (2019)/Movie Name (2019) - 1080p.mkv",
            "M Movie Name (2019)",
        ),
        ("Mr. Nobody (2009).mkv", "M Mr. Nobody (2009)"),
        ("Se7en (1995) 1080p.mkv", "M Se7en (1995)"),
        ("WALL-E (2008) 1080p.mkv", "M WALL-E (2008)"),
        (
            "Spider-Man - Into the Spider-Verse (2018).mkv",
            "M Spider-Man - Into the Spider-Verse (2018)",
        ),
        ("Movie Name (2019) Part 2.mkv", "M Movie Name (2019)"),
        // unmatched / odd
        ("random clip.mp4", "U random clip"),
        ("[.mkv", "U ["),
        ("[1080p].mkv", "U [1080p]"),
        ("Folder Name/[1080p].mkv", "U Folder Name"),
        ("Folder Name (2000)/[.mkv", "M Folder Name (2000)"),
        ("[Group] [.mkv", "U [Group]"),
        ("0 + 2 = 1.mkv", "U 0 + 2 = 1"),
        ("[Group] 0 + 2 = 1 [1080p].mkv", "U 0 + 2 = 1"),
        ("0 + 2 = 1 (2020).mkv", "M 0 + 2 = 1 (2020)"),
        ("Re꞉Zero.mkv", "U Re꞉Zero"),
        ("Clip 1920x1080 (2020).mkv", "M Clip 1920x1080 (2020)"),
        ("Concerts/clip.mp4", "U clip"),
        // tags, ids and years
        ("Dune {tmdb-438631}.mkv", "M Dune"),
        ("Arrival [imdbid-tt2543164] (2016).mkv", "M Arrival (2016)"),
        (
            "Show [tvdbid-1234]/Season 01/Show - S01E01.mkv",
            "E Show S01E01",
        ),
        (
            "[Group] Show (2020) - S01E01 [1080p].mkv",
            "E Show (2020) S01E01",
        ),
        ("Show - S01E01 [1080p][HEVC].mkv", "E Show S01E01"),
    ];

    #[test]
    fn name_cleanup_table() {
        assert!(CASES.len() >= 100, "{}", CASES.len());
        let bad: Vec<String> = CASES
            .iter()
            .filter_map(|(p, want)| {
                let got = show(&parse(Path::new(p), Media::Video));
                (got != *want).then(|| format!("{p}\n   want {want}\n   got  {got}"))
            })
            .collect();
        assert!(
            bad.is_empty(),
            "{} of {}:\n{}",
            bad.len(),
            CASES.len(),
            bad.join("\n")
        );
    }

    #[test]
    fn group_prefix_does_not_split_a_series() {
        let a = parse(
            Path::new("[Breeze] Mushoku Tensei/[Breeze] Mushoku Tensei - S01E03 [1080p].mkv"),
            Media::Video,
        );
        let b = parse(
            Path::new("Mushoku Tensei/Mushoku Tensei - S01E04.mkv"),
            Media::Video,
        );
        let (Parsed::Episode { show: x, .. }, Parsed::Episode { show: y, .. }) = (a, b) else {
            panic!()
        };
        assert_eq!(x, y);
    }

    #[test]
    fn titles_are_never_a_lone_bracket() {
        for p in [
            "[.mkv",
            "Show - S01E01 - [.mkv",
            "[Group] [.mkv",
            "[[[.mkv",
            "] [.mkv",
            "( [.mkv",
        ] {
            {
                match parse(Path::new(p), Media::Video) {
                    Parsed::Movie { title, .. } | Parsed::Unmatched { title } => {
                        assert!(!title.is_empty(), "{p}");
                    }
                    Parsed::Episode { title, .. } => {
                        assert!(
                            title.is_none_or(|t| t.chars().any(char::is_alphanumeric)),
                            "{p}"
                        )
                    }
                    Parsed::Track { .. } | Parsed::Extra { .. } => {}
                }
            }
        }
    }

    #[test]
    fn spellings_to_try() {
        let v = name_variants("Mushoku Tensei Season 2");
        assert_eq!(v[0], "Mushoku Tensei Season 2");
        assert!(v.contains(&"Mushoku Tensei".to_string()), "{v:?}");
        let v = name_variants("Overlord IV");
        assert!(
            v.contains(&"Overlord 4".to_string()) && v.contains(&"Overlord".to_string()),
            "{v:?}"
        );
        let v = name_variants("Re:Zero 2");
        assert!(v.contains(&"Re:Zero II".to_string()), "{v:?}");
        assert!(v.contains(&"Re".to_string()), "{v:?}");
        let v = name_variants("Yuusha Ou Wo Koroshita");
        assert!(v.contains(&"yusha o o koroshita".to_string()), "{v:?}");
        let v = name_variants("Shingeki no Kyojin Part 2");
        assert!(v.contains(&"Shingeki no Kyojin".to_string()), "{v:?}");
        let v = name_variants("Oshi no Ko");
        assert_eq!(v, ["Oshi no Ko"]);
        assert_eq!(name_variants("Heat"), ["Heat"]);
    }
}

#[cfg(test)]
mod sequel_tests {
    use super::*;

    fn of(shows: &[&str], long: &str) -> Option<(String, Option<u32>)> {
        sequel_aliases(shows.iter().copied())
            .get(&fold(long))
            .map(|s| (s.show.clone(), s.season))
    }

    #[test]
    fn sequel_markers_join_an_existing_show() {
        let l = "Mushoku Tensei III Isekai Ittara Honki Dasu";
        assert_eq!(
            of(&["Mushoku Tensei", l], l),
            Some(("Mushoku Tensei".into(), Some(3)))
        );
        assert_eq!(
            of(&["Foo", "Foo 3rd Season"], "Foo 3rd Season"),
            Some(("Foo".into(), Some(3)))
        );
        assert_eq!(
            of(&["Foo", "Foo Season 2 Bar"], "Foo Season 2 Bar"),
            Some(("Foo".into(), Some(2)))
        );
        assert_eq!(
            of(&["Foo", "Foo Final Season"], "Foo Final Season"),
            Some(("Foo".into(), None))
        );
    }

    #[test]
    fn unrelated_titles_never_merge() {
        assert_eq!(of(&["Fate", "Fate Zero"], "Fate Zero"), None);
        assert_eq!(
            of(
                &["Kaguya", "Kaguya-sama Love Is War"],
                "Kaguya-sama Love Is War"
            ),
            None
        );
        assert_eq!(of(&["Foo", "Foo Season 1"], "Foo Season 1"), None);
        assert_eq!(of(&["Foo II"], "Foo II"), None, "no shorter show to join");
        assert_eq!(of(&["Foo", "Food III"], "Food III"), None);
    }
}
