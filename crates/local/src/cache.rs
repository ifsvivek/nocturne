//! What a question about the whole library costs a pass over every file to answer, kept until the library changes. [`Library::generation`] says when: it moves whenever the index, the overrides, the grouping, a probe or the online details change (`Library::changed`, called from `derive` and `save_online`, which every writer of those goes through), and everything here is dropped with it. Playback state is not part of a view, so it is not here either (see [`Library::state_generation`]).
//!
//! What is kept is small: the order of the titles as positions in the index, their search text, the series and season tables. No `View` is kept; a question builds the views of the part it returns.

use crate::{Kind, Library, LibraryInfo, LibraryKind, LocalId, SeasonRow, Series, View, fold};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{Arc, OnceLock},
};

/// `(show, [(added, id)])`, see [`Library::show_added`].
pub type ShowAdded = Vec<(String, Vec<(u64, LocalId)>)>;

#[derive(Default)]
pub(crate) struct Cache {
    titles: OnceLock<Titles>,
    series: OnceLock<Arc<Vec<Series>>>,
    rows: OnceLock<Arc<HashMap<(String, u32), SeasonRow>>>,
    infos: OnceLock<Vec<LibraryInfo>>,
    added: OnceLock<Arc<ShowAdded>>,
    cast: OnceLock<Arc<HashMap<String, PathBuf>>>,
}

/// One browsable title.
struct Title {
    /// Its place in `Index::items`.
    pos: u32,
    kind: Kind,
    id: LocalId,
    added: u64,
}

struct Titles {
    /// By folded title, then id: the order of every list.
    order: Vec<Title>,
    /// What [`Library::search`] looks in: for each title of `order` its folded title, show, artist and album, apart by a NUL (a file name cannot hold one), and the titles apart by U+0001; one text, so that one search runs over it, not one per title.
    text: String,
    /// Where each title's part of `text` starts.
    starts: Vec<u32>,
    /// Indices into `order` per [`kind_slot`], in that order.
    by_kind: [Vec<u32>; 4],
    /// Indices into `order`, newest first.
    recent: Vec<u32>,
}

fn kind_slot(k: Kind) -> usize {
    match k {
        Kind::Movie => 0,
        Kind::Episode => 1,
        Kind::Track => 2,
        Kind::Unmatched => 3,
    }
}

impl Library {
    /// Moves every time what a view shows may have changed. Two reads of it that agree saw the same library.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Moves every time a resume point or a watched mark is written. Nothing in a [`View`] depends on it; lists that carry the state do.
    pub fn state_generation(&self) -> u64 {
        self.state_gen
    }

    /// Forget what was derived from the library as it was.
    pub(crate) fn changed(&mut self) {
        self.generation += 1;
        self.cache = Cache::default();
    }

    fn titles(&self) -> &Titles {
        self.cache.titles.get_or_init(|| {
            crate::note_walk();
            let mut all: Vec<(String, String, Title)> = vec![];
            for (pos, it) in self.index.items.iter().enumerate() {
                if it.missing_since.is_some() || !self.in_roots(it) || !self.is_title(it) {
                    continue;
                }
                let v = self.make_view(it);
                let title = fold(&v.title);
                let mut hay = title.clone();
                for s in [&v.show, &v.artist, &v.album] {
                    hay.push('\0');
                    if let Some(s) = s {
                        hay.push_str(&fold(s));
                    }
                }
                all.push((
                    title,
                    hay,
                    Title {
                        pos: pos as u32,
                        kind: v.kind,
                        id: v.id,
                        added: v.added,
                    },
                ));
            }
            all.sort_by(|a, b| (&a.0, a.2.id).cmp(&(&b.0, b.2.id)));
            let (mut text, mut starts) = (String::new(), Vec::with_capacity(all.len()));
            let mut order: Vec<Title> = Vec::with_capacity(all.len());
            for (_, hay, t) in all {
                starts.push(text.len() as u32);
                text.push_str(&hay);
                text.push('\u{1}');
                order.push(t);
            }
            let mut by_kind: [Vec<u32>; 4] = Default::default();
            for (i, t) in order.iter().enumerate() {
                by_kind[kind_slot(t.kind)].push(i as u32);
            }
            let mut recent: Vec<u32> = (0..order.len() as u32).collect();
            recent.sort_by_key(|&i| {
                let t = &order[i as usize];
                std::cmp::Reverse((t.added, t.id))
            });
            Titles {
                order,
                text,
                starts,
                by_kind,
                recent,
            }
        })
    }

    fn title_view(&self, t: &Title) -> View {
        self.make_view(&self.index.items[t.pos as usize])
    }

    /// Items of one kind, sorted by title. `Kind::Unmatched` is the list for manual sorting.
    pub fn items(&self, kind: Kind) -> Vec<View> {
        let t = self.titles();
        t.by_kind[kind_slot(kind)]
            .iter()
            .map(|&i| self.title_view(&t.order[i as usize]))
            .collect()
    }

    /// Does the library list a title of this kind?
    pub fn has_kind(&self, kind: Kind) -> bool {
        !self.titles().by_kind[kind_slot(kind)].is_empty()
    }

    /// The ids of every browsable title of these kinds, in index order.
    pub fn ids_of(&self, kinds: &[Kind]) -> Vec<LocalId> {
        let mut at: Vec<(u32, LocalId)> = self
            .titles()
            .order
            .iter()
            .filter(|t| kinds.contains(&t.kind))
            .map(|t| (t.pos, t.id))
            .collect();
        at.sort_unstable();
        at.into_iter().map(|(_, id)| id).collect()
    }

    /// Case- and diacritic-insensitive substring match on title, show, artist and album.
    pub fn search(&self, query: &str) -> Vec<View> {
        self.search_n(query, usize::MAX)
    }

    /// The first `n` hits of [`Library::search`].
    pub fn search_n(&self, query: &str, n: usize) -> Vec<View> {
        let q = fold(query.trim());
        if q.is_empty() || q.contains(['\0', '\u{1}']) {
            return vec![];
        }
        let t = self.titles();
        let (mut out, mut at) = (vec![], 0);
        while out.len() < n
            && let Some(hit) = t.text[at..].find(&q)
        {
            let hit = at + hit;
            let i = t.starts.partition_point(|&s| s as usize <= hit) - 1;
            out.push(self.title_view(&t.order[i]));
            // The next title: one title is one hit however often it says the word.
            at = t.starts.get(i + 1).map_or(t.text.len(), |&s| s as usize);
        }
        out
    }

    pub fn recently_added(&self, n: usize) -> Vec<View> {
        let t = self.titles();
        t.recent
            .iter()
            .take(n)
            .map(|&i| self.title_view(&t.order[i as usize]))
            .collect()
    }

    /// Partly watched items, most recent first. Reads the state map, not the library.
    pub fn continue_watching(&self, n: usize) -> Vec<View> {
        // A title with no entry of its own takes the state of another version of it (`state`), so the candidates are every version of every title the state map names.
        let mut ids: Vec<LocalId> = vec![];
        for (id, s) in &self.state.items {
            if s.resume_secs > 0 {
                ids.extend(self.version_ids(*id));
                ids.push(*id);
            }
        }
        ids.sort_unstable();
        ids.dedup();
        let mut v: Vec<(u64, View)> = ids
            .into_iter()
            .filter_map(|id| {
                let it = self.item(id)?;
                (it.missing_since.is_none() && self.in_roots(it) && self.is_title(it))
                    .then(|| self.make_view(it))
            })
            .filter_map(|v| {
                let s = self.state(v.id);
                (s.resume_secs > 0 && !s.played).then_some((s.last_played, v))
            })
            .collect();
        v.sort_by_key(|(t, v)| std::cmp::Reverse((*t, v.id)));
        v.into_iter().map(|(_, v)| v).take(n).collect()
    }

    /// One library per configured root, typed by the majority of its items.
    pub fn libraries(&self) -> Vec<LibraryInfo> {
        self.cache
            .infos
            .get_or_init(|| {
                let t = self.titles();
                let mut counts = vec![([0usize; 3], 0usize); self.index.roots.len()];
                for title in &t.order {
                    let root = &self.index.items[title.pos as usize].root;
                    let Some(r) = self.index.roots.iter().position(|r| r.path == *root) else {
                        continue;
                    };
                    let (n, items) = &mut counts[r];
                    *items += 1;
                    match title.kind {
                        Kind::Movie => n[0] += 1,
                        Kind::Episode => n[1] += 1,
                        Kind::Track => n[2] += 1,
                        Kind::Unmatched => {}
                    }
                }
                self.index
                    .roots
                    .iter()
                    .zip(counts)
                    .map(|(r, (n, items))| {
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
            })
            .clone()
    }

    /// [`Library::series`], shared: the same table until the library changes.
    pub fn series_shared(&self) -> Arc<Vec<Series>> {
        self.cache
            .series
            .get_or_init(|| Arc::new(self.series_parts().into_iter().map(|(s, _)| s).collect()))
            .clone()
    }

    pub fn series(&self) -> Vec<Series> {
        (*self.series_shared()).clone()
    }

    /// [`Library::season_rows`], shared.
    pub fn season_rows_shared(&self) -> Arc<HashMap<(String, u32), SeasonRow>> {
        self.cache
            .rows
            .get_or_init(|| Arc::new(self.build_season_rows()))
            .clone()
    }

    pub fn season_rows(&self) -> HashMap<(String, u32), SeasonRow> {
        (*self.season_rows_shared()).clone()
    }

    /// Per show (`View::show`), when each of its episodes was added, newest first.
    pub fn show_added(&self) -> Arc<ShowAdded> {
        self.cache
            .added
            .get_or_init(|| {
                let t = self.titles();
                let mut by: HashMap<String, Vec<(u64, LocalId)>> = HashMap::new();
                for &i in &t.by_kind[kind_slot(Kind::Episode)] {
                    let v = self.title_view(&t.order[i as usize]);
                    if let Some(show) = v.show {
                        by.entry(show).or_default().push((v.added, v.id));
                    }
                }
                let mut out: Vec<_> = by.into_iter().collect();
                for (_, eps) in &mut out {
                    eps.sort_by_key(|e| std::cmp::Reverse(*e));
                }
                out.sort();
                Arc::new(out)
            })
            .clone()
    }

    /// The shows (`View::show`) that have an episode marked watched: all that Next Up can offer.
    pub fn played_shows(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .state
            .items
            .iter()
            .filter(|(_, s)| s.played)
            .filter_map(|(id, _)| self.item(*id))
            .filter(|it| it.missing_since.is_none())
            .map(|it| self.make_view(it))
            .filter(|v| v.kind == Kind::Episode)
            .filter_map(|v| v.show)
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// Every listed episode of one show (`Series::show`), in no particular order.
    pub fn show_episodes(&self, show: &str) -> Vec<View> {
        self.episode_views(show).collect()
    }

    /// The picture of each cast member's name: the one on the first film or episode (in list order), else show, whose first member of that name has one.
    pub fn cast_photos(&self) -> Arc<HashMap<String, PathBuf>> {
        self.cache
            .cast
            .get_or_init(|| {
                let mut out: HashMap<String, PathBuf> = HashMap::new();
                let mut take = |m: Option<&crate::Meta>| {
                    let Some(m) = m else { return };
                    let mut seen = std::collections::HashSet::new();
                    for p in &m.cast {
                        // The first member of a name decides, picture or not.
                        if seen.insert(p.name.as_str())
                            && let Some(img) = &p.image
                        {
                            out.entry(p.name.clone()).or_insert_with(|| img.clone());
                        }
                    }
                };
                let t = self.titles();
                for k in [Kind::Movie, Kind::Episode] {
                    for &i in &t.by_kind[kind_slot(k)] {
                        take(self.nfo(t.order[i as usize].id));
                    }
                }
                for s in self.series_shared().iter() {
                    take(s.meta.as_ref());
                }
                Arc::new(out)
            })
            .clone()
    }
}
