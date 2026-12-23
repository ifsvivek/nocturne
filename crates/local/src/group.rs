//! Which files make up one title: shows split by year or joined by `tvshow.nfo`, versions of a film or episode, films in parts, and the extras of a title. Derived from the index whenever it changes, never saved.

use crate::{ExtraKind, Item, Library, LocalId, Media, View, fold, naming, naming::Parsed};
use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Debug, Default)]
pub(crate) struct Groups {
    /// The show of an episode where it is not the one its file name gives.
    shows: HashMap<LocalId, String>,
    /// Shows that carry their year to stay apart from another of the same name: `fold("Show (2019)")` -> `Show`.
    dated: HashMap<String, String>,
    /// For every file of a title that has several: the versions, best first, each as its parts in order.
    files: HashMap<LocalId, Arc<Vec<Vec<LocalId>>>>,
    /// Position of each show folder in `Index::shows`.
    pub(crate) show_idx: HashMap<PathBuf, usize>,
    /// Indices of the files of each show by folded name; built on first use (see `Library::show_files`).
    pub(crate) by_show: std::sync::OnceLock<HashMap<String, Vec<usize>>>,
}

/// One version of a film or episode ([`Library::versions`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// The file to play: the first part of a stack.
    pub id: LocalId,
    /// `4K`, `Director's Cut`, `1080p`; `None` when nothing tells it apart.
    pub name: Option<String>,
    /// Every part in order, `id` first; just `id` for a single file.
    pub parts: Vec<LocalId>,
}

/// A trailer, featurette, theme song, ... of a title. It plays like any other item, by the id of its view.
#[derive(Clone, Debug, PartialEq)]
pub struct Extra {
    pub kind: ExtraKind,
    pub view: View,
}

/// What a show folder says about the episodes in it.
struct ShowDir {
    name: String,
    /// `Show Season 2 (2021)`: the year is that season's, not the show's.
    is_season: bool,
    nfo_year: Option<u16>,
    has_nfo: bool,
}

fn stem(it: &Item) -> &str {
    it.path.file_stem().and_then(|s| s.to_str()).unwrap_or("")
}

fn height(it: &Item) -> Option<u32> {
    let probed = it.probe.as_ref().and_then(|p| {
        p.streams
            .iter()
            .filter(|s| s.kind == "video")
            .filter_map(|s| s.height)
            .max()
    });
    probed.or_else(|| naming::height_hint(stem(it)))
}

impl Library {
    /// Re-derive the grouping. Called whenever the items, their probes or the user's edits change.
    pub(crate) fn derive(&mut self) {
        self.index.sequels.clear();
        self.changed();
        self.groups = Groups::default();
        for (n, s) in self.index.shows.iter().enumerate() {
            self.groups.show_idx.entry(s.dir.clone()).or_insert(n);
        }
        self.derive_shows();
        self.groups.files = self.derive_files();
    }

    fn derive_shows(&mut self) {
        let mut dirs: HashMap<&Path, ShowDir> = HashMap::new();
        for s in &self.index.shows {
            if self.index.roots.iter().any(|r| r.path == s.dir) {
                continue;
            }
            let name = s.dir.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let (name, _, _, season) = naming::show_from_dir(name);
            dirs.insert(
                &s.dir,
                ShowDir {
                    name,
                    is_season: season.is_some(),
                    nfo_year: s.meta.as_ref().and_then(|m| m.year),
                    has_nfo: s.meta.is_some(),
                },
            );
        }
        let eps: Vec<(&Item, &str, Option<u16>, Option<&Path>)> = self
            .index
            .items
            .iter()
            .filter(|i| i.missing_since.is_none())
            .filter_map(|i| match &i.parsed {
                Parsed::Episode {
                    show, show_year, ..
                } => Some((i, show.as_str(), *show_year, naming::show_dir(&i.path))),
                _ => None,
            })
            .collect();

        // `tvshow.nfo` makes a folder one show, however its files spell the name.
        let mut names: HashMap<&Path, HashSet<String>> = HashMap::new();
        for (_, show, _, dir) in &eps {
            if let Some(d) = dir.filter(|d| dirs.get(d).is_some_and(|d| d.has_nfo)) {
                names.entry(d).or_default().insert(fold(show));
            }
        }
        let mut shows: HashMap<LocalId, String> = HashMap::new();
        for (it, show, _, dir) in &eps {
            if let Some(d) = dir.filter(|d| names.get(d).is_some_and(|n| n.len() > 1))
                && fold(&dirs[d].name) != fold(show)
            {
                shows.insert(it.id, dirs[d].name.clone());
            }
        }

        let mut by_root: HashMap<&Path, Vec<&str>> = HashMap::new();
        for (it, show, ..) in &eps {
            by_root
                .entry(&it.root)
                .or_default()
                .push(shows.get(&it.id).map_or(*show, |s| s));
        }
        let sequels: HashMap<_, _> = by_root
            .into_iter()
            .flat_map(|(root, shows)| {
                naming::sequel_aliases(shows)
                    .into_iter()
                    .map(move |(k, v)| ((root.to_path_buf(), k), v))
            })
            .collect();

        // Two years of one name are two shows: the older keeps the name (and with it the files that give no year), the others carry their year.
        let mut years: BTreeMap<String, BTreeSet<u16>> = BTreeMap::new();
        let mut dated: Vec<(LocalId, String, u16)> = vec![];
        for (it, show, year, dir) in &eps {
            let show = shows.get(&it.id).map_or(*show, |s| s);
            let info = dir.and_then(|d| dirs.get(d));
            let Some(y) = year.or(info.and_then(|d| d.nfo_year)) else {
                continue;
            };
            if info.is_some_and(|d| d.is_season)
                || sequels.contains_key(&(it.root.clone(), fold(show)))
            {
                continue;
            }
            years.entry(fold(show)).or_default().insert(y);
            dated.push((it.id, show.to_string(), y));
        }
        let mut plain = HashMap::new();
        for (id, show, y) in dated {
            if years[&fold(&show)].first() != Some(&y) {
                let full = format!("{show} ({y})");
                plain.insert(fold(&full), show);
                shows.insert(id, full);
            }
        }
        self.index.sequels = sequels;
        (self.groups.shows, self.groups.dated) = (shows, plain);
    }

    /// The show and season an episode is listed under, given what its file name says.
    pub(crate) fn placed<'a>(
        &'a self,
        id: LocalId,
        root: &Path,
        show: &'a str,
        season: u32,
    ) -> (&'a str, u32) {
        let show = self.groups.shows.get(&id).map_or(show, |s| s);
        if self.index.sequels.is_empty() {
            return (show, season);
        }
        if let Some(q) = self.index.sequels.get(&(root.to_path_buf(), fold(show))) {
            let n = q.season.map_or(season, |n| n.max(season));
            if n >= 2 {
                return (&q.show, n);
            }
        }
        (show, season)
    }

    /// The name of a show without the year that keeps it apart from its namesake.
    pub(crate) fn plain_name<'a>(&'a self, show: &'a str) -> &'a str {
        self.groups.dated.get(&fold(show)).map_or(show, |s| s)
    }

    /// Files with the same key are one title: an episode by show, season and number (wherever the copies lie), a film by title and year within one folder.
    fn title_key(&self, it: &Item) -> Option<String> {
        let o = self.overrides.items.get(&it.id);
        if it.media != Media::Video || o.is_some_and(|o| o.kind.is_some_and(|k| k != kind_of(it))) {
            return None;
        }
        match &it.parsed {
            Parsed::Episode {
                show,
                season,
                episode,
                episode_end,
                ..
            } => {
                let (show, season) = self.placed(it.id, &it.root, show, *season);
                let show = o.and_then(|o| o.show.as_deref()).unwrap_or(show);
                let season = o.and_then(|o| o.season).unwrap_or(season);
                let episode = o.and_then(|o| o.episode).unwrap_or(*episode);
                Some(format!(
                    "e|{}|{season}|{episode}|{episode_end:?}",
                    fold(show)
                ))
            }
            Parsed::Movie { title, year, ids } => {
                let title = o.and_then(|o| o.title.as_deref()).unwrap_or(title);
                let year = o.and_then(|o| o.year).or(*year);
                // Without a year the ids in the name are all that says it is the same film.
                let ids = year.is_none().then_some(ids);
                let dir = it.path.parent()?.display();
                Some(format!("m|{dir}|{}|{year:?}|{ids:?}", fold(title)))
            }
            _ => None,
        }
    }

    fn derive_files(&self) -> HashMap<LocalId, Arc<Vec<Vec<LocalId>>>> {
        let mut by: HashMap<String, Vec<&Item>> = HashMap::new();
        for it in self
            .index
            .items
            .iter()
            .filter(|i| i.missing_since.is_none() && self.in_roots(i))
        {
            if let Some(k) = self.title_key(it) {
                by.entry(k).or_default().push(it);
            }
        }
        let mut out = HashMap::new();
        for items in by.into_values().filter(|v| v.len() > 1) {
            let mut versions = stacks(items);
            versions.sort_by_cached_key(|v| {
                Reverse((
                    !v[0].unavailable,
                    height(v[0]).unwrap_or(0),
                    v.iter().map(|i| i.size).sum::<u64>(),
                    Reverse(v[0].id),
                ))
            });
            let ids: Arc<Vec<Vec<LocalId>>> = Arc::new(
                versions
                    .iter()
                    .map(|v| v.iter().map(|i| i.id).collect())
                    .collect(),
            );
            for id in ids.iter().flatten() {
                out.insert(*id, ids.clone());
            }
        }
        out
    }

    /// Is the file what its title is listed as? Not an extra, a lesser version or a later part.
    pub(crate) fn is_title(&self, it: &Item) -> bool {
        !matches!(it.parsed, Parsed::Extra { .. })
            && self
                .groups
                .files
                .get(&it.id)
                .is_none_or(|g| g[0][0] == it.id)
    }

    /// The first file of each version of the title `id` stands for; just `id` for a later part or a title with one file.
    pub(crate) fn version_ids(&self, id: LocalId) -> Vec<LocalId> {
        match self.groups.files.get(&id) {
            Some(g) if g.iter().any(|v| v[0] == id) => g.iter().map(|v| v[0]).collect(),
            _ => vec![id],
        }
    }

    /// Every version of a film or episode, the one asked for first, then the best. Empty for a title that is a single file, and for a later part of a stack (it is played through its first part).
    pub fn versions(&self, id: LocalId) -> Vec<Version> {
        let Some(g) = self.groups.files.get(&id) else {
            return vec![];
        };
        if g.iter().all(|v| v[0] != id) {
            return vec![];
        }
        let mut out: Vec<Version> = g
            .iter()
            .filter_map(|parts| {
                let it = self.item(parts[0])?;
                let title = match &it.parsed {
                    Parsed::Movie { title, .. } => Some(title.as_str()),
                    _ => None,
                };
                Some(Version {
                    id: it.id,
                    name: naming::version_tag(stem(it), title)
                        .or_else(|| height(it).map(|h| format!("{h}p"))),
                    parts: parts.clone(),
                })
            })
            .collect();
        out.sort_by_key(|v| v.id != id);
        out
    }

    fn extra_items(&self) -> impl Iterator<Item = (&Item, &Path, Option<&str>)> {
        self.index
            .items
            .iter()
            .filter_map(|i| match &i.parsed {
                Parsed::Extra { owner, of, .. } => Some((i, owner.as_path(), of.as_deref())),
                _ => None,
            })
            .filter(|(i, ..)| i.missing_since.is_none() && self.in_roots(i))
    }

    fn extra_list<'a>(&self, of: impl Iterator<Item = &'a Item>) -> Vec<Extra> {
        let mut v: Vec<Extra> = of
            .map(|i| self.make_view(i))
            .filter_map(|view| {
                Some(Extra {
                    kind: view.extra?,
                    view,
                })
            })
            .collect();
        v.sort_by_cached_key(|e| (e.kind.as_str(), fold(&e.view.title), e.view.id));
        v
    }

    /// The extras of a film, or of one episode (`Show - S01E01-deleted.mkv`), theme songs and videos included.
    pub fn extras(&self, id: LocalId) -> Vec<Extra> {
        let Some((it, dir)) = self.item(id).and_then(|i| Some((i, i.path.parent()?))) else {
            return vec![];
        };
        let Parsed::Movie { title, year, .. } = &it.parsed else {
            let mine = |of: Option<&str>| of.is_some_and(|b| self.hangs_on(b, it));
            return self.extra_list(
                self.extra_items()
                    .filter(|(_, o, of)| *o == dir && mine(*of))
                    .map(|(i, ..)| i),
            );
        };
        let found: Vec<_> = self.extra_items().filter(|(_, o, _)| *o == dir).collect();
        if found.is_empty() {
            return vec![];
        }
        // In a folder of its own everything belongs to the film; among other films only what carries its name.
        let alone = self
            .index
            .items
            .iter()
            .filter(|i| i.missing_since.is_none() && i.path.parent() == Some(dir))
            .all(|i| match &i.parsed {
                Parsed::Movie {
                    title: t, year: y, ..
                } => (fold(t), y) == (fold(title), year),
                Parsed::Extra { .. } => true,
                _ => false,
            });
        self.extra_list(
            found
                .into_iter()
                .filter(|(_, _, of)| alone || of.is_some_and(|b| self.hangs_on(b, it)))
                .map(|(i, ..)| i),
        )
    }

    /// Is `base` the start of the file name, up to a word's end (`Heat (1995)` of `Heat (1995) - 1080p`)?
    fn hangs_on(&self, base: &str, it: &Item) -> bool {
        fold(stem(it))
            .strip_prefix(&fold(base))
            .is_some_and(|r| !r.starts_with(char::is_alphanumeric))
    }

    /// The extras of a show (`Series::show`) and its seasons, without those of single episodes.
    pub fn series_extras(&self, show: &str) -> Vec<Extra> {
        let key = fold(show);
        let mut dirs: HashSet<PathBuf> = HashSet::new();
        let mut eps: Vec<&Item> = vec![];
        for it in self
            .index
            .items
            .iter()
            .filter(|i| i.missing_since.is_none())
        {
            if let Parsed::Episode {
                show: s, season, ..
            } = &it.parsed
                && fold(self.placed(it.id, &it.root, s, *season).0) == key
            {
                eps.push(it);
                if let Some(d) = naming::show_dir(&it.path).filter(|d| *d != it.root) {
                    dirs.insert(d.to_path_buf());
                }
            }
        }
        self.extra_list(
            self.extra_items()
                .filter(|(_, owner, of)| {
                    dirs.iter().any(|d| owner.starts_with(d))
                        && !of.is_some_and(|b| {
                            eps.iter()
                                .any(|e| e.path.parent() == Some(*owner) && self.hangs_on(b, e))
                        })
                })
                .map(|(i, ..)| i),
        )
    }
}

fn kind_of(it: &Item) -> crate::Kind {
    match it.parsed {
        Parsed::Movie { .. } => crate::Kind::Movie,
        Parsed::Episode { .. } => crate::Kind::Episode,
        Parsed::Track { .. } => crate::Kind::Track,
        Parsed::Extra { .. } | Parsed::Unmatched { .. } => crate::Kind::Unmatched,
    }
}

/// The files of one title as versions: files that differ in nothing but a part number are one version in several parts.
fn stacks(items: Vec<&Item>) -> Vec<Vec<&Item>> {
    let mut by: BTreeMap<String, Vec<(Option<u32>, &Item)>> = BTreeMap::new();
    for it in items {
        let part = naming::part_number(stem(it));
        let base: String = naming::without_part(&fold(stem(it)))
            .chars()
            .filter(|c| c.is_alphanumeric())
            .collect();
        let ext = it.path.extension().unwrap_or_default().to_string_lossy();
        let dir = it.path.parent().unwrap_or(Path::new("")).display();
        by.entry(format!("{dir}/{base}.{ext}"))
            .or_default()
            .push((part, it));
    }
    let mut out = vec![];
    for mut v in by.into_values() {
        v.sort_by_key(|(p, i)| (*p, i.id));
        let stack = v.len() > 1
            && v.iter().all(|(p, _)| p.is_some())
            && v.windows(2).all(|w| w[0].0 != w[1].0);
        if stack {
            out.push(v.into_iter().map(|(_, i)| i).collect());
        } else {
            out.extend(v.into_iter().map(|(_, i)| vec![i]));
        }
    }
    out
}
