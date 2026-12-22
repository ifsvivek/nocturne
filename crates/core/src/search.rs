//! Global search, minus the window: debounce + stale-response guard, grouping of mixed results,
//! recent searches. Pure so it is unit-tested offline.
use crate::source::{Kind, Media, SourceId};
use std::collections::{HashMap, HashSet};
use std::time::Duration;

pub const DEBOUNCE: Duration = Duration::from_millis(250);
pub const RECENT_MAX: usize = 8;

/// Result sections, in display order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Movies,
    Shows,
    Episodes,
    People,
    Collections,
    Playlists,
    Genres,
    Music,
}

impl Group {
    pub fn label(self) -> &'static str {
        match self {
            Self::Movies => "Movies",
            Self::Shows => "Shows",
            Self::Episodes => "Episodes",
            Self::People => "People",
            Self::Collections => "Collections",
            Self::Playlists => "Playlists",
            Self::Genres => "Genres",
            Self::Music => "Music",
        }
    }
}

fn group_of(k: Kind) -> Option<Group> {
    Some(match k {
        Kind::Movie => Group::Movies,
        Kind::Series => Group::Shows,
        Kind::Episode => Group::Episodes,
        Kind::Person => Group::People,
        Kind::BoxSet => Group::Collections,
        Kind::Playlist => Group::Playlists,
        Kind::Genre | Kind::Studio => Group::Genres,
        Kind::MusicAlbum | Kind::MusicArtist | Kind::Audio => Group::Music,
        _ => return None,
    })
}

/// Bucket a ranked mixed list by type, keeping server order inside each group.
/// Unknown types are dropped (nothing to open them with).
pub fn group(items: Vec<Media>) -> Vec<(Group, Vec<Media>)> {
    let mut out: Vec<(Group, Vec<Media>)> = vec![];
    for m in items {
        let Some(g) = group_of(m.kind) else { continue };
        match out.iter_mut().find(|(k, _)| *k == g) {
            Some((_, v)) => v.push(m),
            None => out.push((g, vec![m])),
        }
    }
    out.sort_by_key(|(g, _)| *g);
    out
}

/// A second filter next to the type chips: one genre, or one decade of release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Facet {
    Genre(String),
    /// The first year of the decade (1990, 2020).
    Decade(u32),
}

impl Facet {
    pub fn label(&self) -> String {
        match self {
            Self::Genre(g) => g.clone(),
            Self::Decade(d) => format!("{d}s"),
        }
    }

    fn admits(&self, m: &Media) -> bool {
        match self {
            Self::Genre(g) => m.genres.iter().any(|x| x.eq_ignore_ascii_case(g)),
            Self::Decade(d) => m.year.is_some_and(|y| y / 10 * 10 == *d),
        }
    }
}

/// Genre chips offered at most; the rest are a longer story than a search box.
const GENRE_CHIPS: usize = 6;
const DECADE_CHIPS: usize = 4;

/// Typing state. `edited` starts a debounce window; `due` fires only for the newest edit;
/// `arrived` accepts only the newest request's answer.
#[derive(Default)]
pub struct Search {
    pub query: String,
    /// What the list shows: `all`, or only the group chosen with [`Search::only`].
    pub results: Vec<(Group, Vec<Media>)>,
    /// Every group of the last answer; the type chips come from it.
    all: Vec<(Group, Vec<Media>)>,
    /// The type chip that is on (`None`: every type).
    pub only: Option<Group>,
    /// The genre or decade chip that is on.
    pub facet: Option<Facet>,
    /// Genres of the hits, learned by a second read (a search hit carries none), kept across answers.
    genres: HashMap<(SourceId, String), Vec<String>>,
    asked: HashSet<(SourceId, String)>,
    pub sel: usize,
    pub loading: bool,
    /// The last request failed (not the same as "no results").
    pub failed: bool,
    epoch: u64,
    /// Query the current `results` answer.
    answered: String,
}

impl Search {
    /// The text changed: returns the epoch the debounce timer must hand back to `due`.
    pub fn edited(&mut self) -> u64 {
        self.epoch += 1;
        self.sel = 0;
        if self.query.trim().is_empty() {
            self.genres.clear();
            self.asked.clear();
            self.facet = None;
            self.results.clear();
            self.all.clear();
            self.answered.clear();
            self.loading = false;
        }
        self.epoch
    }

    /// After the quiet period: the term to ask the server about, if this is still the newest edit.
    pub fn due(&mut self, epoch: u64) -> Option<String> {
        let q = self.query.trim().to_string();
        if epoch != self.epoch || q.is_empty() || q == self.answered {
            return None;
        }
        self.loading = true;
        self.failed = false;
        Some(q)
    }

    /// A response: dropped when the user typed again since it was requested.
    pub fn arrived(&mut self, epoch: u64, q: &str, items: Vec<Media>) -> bool {
        if epoch != self.epoch {
            return false;
        }
        self.all = group(items);
        self.patch_genres();
        self.apply_only();
        self.answered = q.to_string();
        self.loading = false;
        self.sel = 0;
        true
    }

    /// The request for the newest edit failed: say so instead of showing an empty list.
    pub fn failed(&mut self, epoch: u64) {
        if epoch == self.epoch {
            self.loading = false;
            self.failed = true;
            self.results.clear();
            self.all.clear();
            self.answered.clear();
        }
    }

    /// The types the last answer has, in display order (the chips); a chip row only helps with two or more.
    pub fn kinds(&self) -> Vec<Group> {
        self.all.iter().map(|(g, _)| *g).collect()
    }

    /// Turn a type chip on (or, with `None`, off); a type the answer does not have shows everything.
    pub fn set_only(&mut self, g: Option<Group>) {
        self.only = g;
        self.apply_only();
        self.sel = 0;
    }

    /// Turn a genre or decade chip on (or off).
    pub fn set_facet(&mut self, f: Option<Facet>) {
        self.facet = f;
        self.apply_only();
        self.sel = 0;
    }

    fn apply_only(&mut self) {
        if self
            .only
            .is_some_and(|g| !self.all.iter().any(|(k, _)| *k == g))
        {
            self.only = None;
        }
        let mut groups: Vec<(Group, Vec<Media>)> = match self.only {
            Some(g) => self.all.iter().filter(|(k, _)| *k == g).cloned().collect(),
            None => self.all.clone(),
        };
        if let Some(f) = &self.facet {
            for (_, v) in &mut groups {
                v.retain(|m| f.admits(m));
            }
            groups.retain(|(_, v)| !v.is_empty());
            // A chip that nothing matches any more (a new answer) is dropped, not left as an empty list.
            if groups.is_empty() && !self.all.is_empty() {
                self.facet = None;
                return self.apply_only();
            }
        }
        self.results = groups;
    }

    fn patch_genres(&mut self) {
        for (_, v) in &mut self.all {
            for m in v.iter_mut().filter(|m| m.genres.is_empty()) {
                if let Some(g) = self.genres.get(&(m.origin, m.id.clone())) {
                    m.genres = g.clone();
                }
            }
        }
    }

    /// The hits whose genres are not known yet and were not asked for, by source: movies and shows only (nothing else has genres). Marks them asked.
    pub fn need_genres(&mut self) -> Vec<(SourceId, Vec<String>)> {
        let mut by: Vec<(SourceId, Vec<String>)> = vec![];
        for m in self.all.iter().flat_map(|(_, v)| v) {
            if !matches!(m.kind, Kind::Movie | Kind::Series)
                || !m.genres.is_empty()
                || !self.asked.insert((m.origin, m.id.clone()))
            {
                continue;
            }
            match by.iter_mut().find(|(o, _)| *o == m.origin) {
                Some((_, ids)) => ids.push(m.id.clone()),
                None => by.push((m.origin, vec![m.id.clone()])),
            }
        }
        by
    }

    /// Genres of some hits of `origin` arrived (dropped when the user typed again since).
    pub fn genres_arrived(
        &mut self,
        epoch: u64,
        origin: SourceId,
        got: HashMap<String, Vec<String>>,
    ) {
        if epoch != self.epoch {
            return;
        }
        for (id, g) in got {
            self.genres.insert((origin, id), g);
        }
        self.patch_genres();
        self.apply_only();
    }

    /// The genre and decade chips for what the type chips show now: only values that split the list (not every hit, not a single hit), commonest first.
    pub fn facets(&self) -> Vec<Facet> {
        let shown: Vec<&Media> = self
            .all
            .iter()
            .filter(|(g, _)| self.only.is_none_or(|o| o == *g))
            .flat_map(|(_, v)| v)
            .collect();
        let total = shown.len();
        let mut genres: HashMap<String, (String, usize)> = HashMap::new();
        let mut decades: HashMap<u32, usize> = HashMap::new();
        for m in &shown {
            for g in &m.genres {
                genres.entry(g.to_lowercase()).or_insert((g.clone(), 0)).1 += 1;
            }
            if let Some(y) = m.year {
                *decades.entry(y / 10 * 10).or_default() += 1;
            }
        }
        let mut g: Vec<(String, usize)> = genres.into_values().collect();
        g.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let mut d: Vec<(u32, usize)> = decades.into_iter().collect();
        d.sort_by_key(|a| std::cmp::Reverse(a.0));
        let split = |n: usize| n >= 2 && n < total;
        g.into_iter()
            .filter(|(_, n)| split(*n))
            .take(GENRE_CHIPS)
            .map(|(g, _)| Facet::Genre(g))
            .chain(
                d.into_iter()
                    .filter(|(_, n)| split(*n))
                    .take(DECADE_CHIPS)
                    .map(|(d, _)| Facet::Decade(d)),
            )
            .collect()
    }

    /// Results in display order, for keyboard selection.
    pub fn flat(&self) -> Vec<&Media> {
        self.results.iter().flat_map(|(_, v)| v).collect()
    }

    pub fn step(&mut self, d: i32) {
        let n = self.flat().len();
        if n > 0 {
            self.sel = (self.sel as i32 + d).rem_euclid(n as i32) as usize;
        }
    }

    /// Nothing found for a finished, non-empty query.
    pub fn empty(&self) -> bool {
        !self.loading && !self.failed && !self.answered.is_empty() && self.results.is_empty()
    }
}

/// Most recent first, case-insensitive de-dup, bounded. Blank queries are ignored.
pub fn push_recent(list: &mut Vec<String>, q: &str) {
    let q = q.trim();
    if q.is_empty() {
        return;
    }
    list.retain(|r| !r.eq_ignore_ascii_case(q));
    list.insert(0, q.to_string());
    list.truncate(RECENT_MAX);
}

#[cfg(test)]
mod tests {
    use super::*;
    use nocturne_jellyfin as jf;

    fn m(kind: &str, name: &str) -> Media {
        Media::from_item(&jf::Item {
            id: name.into(),
            name: name.into(),
            kind: kind.into(),
            ..Default::default()
        })
    }

    fn hit(origin: u32, id: &str, kind: &str, year: u32) -> Media {
        Media::from_item_in(
            SourceId(origin),
            &jf::Item {
                id: id.into(),
                name: id.into(),
                kind: kind.into(),
                production_year: Some(year),
                ..Default::default()
            },
        )
    }

    #[test]
    fn genre_and_decade_chips_filter_the_hits() {
        let mut s = Search {
            query: "q".into(),
            ..Default::default()
        };
        let e = s.edited();
        s.due(e);
        let hits = vec![
            hit(1, "a", "Movie", 1994),
            hit(1, "b", "Movie", 1999),
            hit(1, "c", "Series", 2021),
            hit(2, "d", "Person", 0),
        ];
        s.arrived(e, "q", hits);
        // No genres yet: only the decade chip splits the list (2 of 4 hits are 1990s).
        assert_eq!(s.facets(), [Facet::Decade(1990)]);
        // Movies and series are asked per source, once.
        assert_eq!(
            s.need_genres(),
            [(SourceId(1), vec!["a".into(), "b".into(), "c".into()])]
        );
        assert!(s.need_genres().is_empty());
        let got = |v: &[(&str, &[&str])]| -> HashMap<String, Vec<String>> {
            v.iter()
                .map(|(i, g)| (i.to_string(), g.iter().map(|x| x.to_string()).collect()))
                .collect()
        };
        // A stale answer is dropped; the right one adds the genre chip.
        s.genres_arrived(e + 1, SourceId(1), got(&[("a", &["Drama"])]));
        assert_eq!(s.facets(), [Facet::Decade(1990)]);
        s.genres_arrived(
            e,
            SourceId(1),
            got(&[
                ("a", &["Drama"]),
                ("b", &["Drama", "Crime"]),
                ("c", &["Crime"]),
            ]),
        );
        assert_eq!(
            s.facets(),
            [
                Facet::Genre("Crime".into()),
                Facet::Genre("Drama".into()),
                Facet::Decade(1990)
            ]
        );
        s.set_facet(Some(Facet::Genre("Drama".into())));
        let ids: Vec<&str> = s.flat().iter().map(|m| m.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        s.set_facet(Some(Facet::Decade(2020)));
        assert_eq!(s.flat().len(), 1, "the 2021 series");
        // A later answer keeps the learned genres on the same hits.
        s.set_facet(None);
        s.arrived(
            e,
            "q",
            vec![hit(1, "a", "Movie", 1994), hit(1, "x", "Movie", 1990)],
        );
        assert_eq!(s.flat()[0].genres, ["Drama"]);
    }

    #[test]
    fn groups_in_fixed_order_and_keep_server_order() {
        let g = group(vec![
            m("Person", "p1"),
            m("Movie", "m1"),
            m("Episode", "e1"),
            m("Movie", "m2"),
            m("Series", "s1"),
            m("Playlist", "pl"),
            m("BoxSet", "c1"),
            m("Genre", "g1"),
            m("Trailer", "dropped"),
        ]);
        let order: Vec<_> = g.iter().map(|(k, _)| k.label()).collect();
        assert_eq!(
            order,
            [
                "Movies",
                "Shows",
                "Episodes",
                "People",
                "Collections",
                "Playlists",
                "Genres"
            ]
        );
        let movies: Vec<_> = g[0].1.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(movies, ["m1", "m2"]);
        assert_eq!(g.iter().map(|(_, v)| v.len()).sum::<usize>(), 8);
    }

    #[test]
    fn a_type_chip_narrows_the_list_and_a_missing_type_clears_it() {
        let mut s = Search {
            query: "q".into(),
            ..Default::default()
        };
        let e = s.edited();
        s.due(e);
        s.arrived(
            e,
            "q",
            vec![m("Movie", "a"), m("Series", "b"), m("Movie", "c")],
        );
        assert_eq!(s.kinds(), [Group::Movies, Group::Shows]);
        s.set_only(Some(Group::Shows));
        assert_eq!(s.flat().len(), 1);
        s.set_only(None);
        assert_eq!(s.flat().len(), 3);
        s.set_only(Some(Group::Shows));
        s.query = "r".into();
        let e = s.edited();
        s.due(e);
        s.arrived(e, "r", vec![m("Movie", "x")]);
        assert_eq!(
            (s.only, s.flat().len()),
            (None, 1),
            "no shows in this answer: all types again"
        );
    }

    #[test]
    fn debounce_fires_only_for_newest_edit() {
        let mut s = Search {
            query: "a".into(),
            ..Default::default()
        };
        let e1 = s.edited();
        s.query = "ab".into();
        let e2 = s.edited();
        assert_eq!(s.due(e1), None, "superseded by the second keystroke");
        assert_eq!(s.due(e2).as_deref(), Some("ab"));
        assert!(s.loading);
    }

    #[test]
    fn stale_responses_are_dropped() {
        let mut s = Search {
            query: "ab".into(),
            ..Default::default()
        };
        let e = s.edited();
        assert!(s.due(e).is_some());
        s.query = "abc".into();
        let e2 = s.edited();
        assert!(
            !s.arrived(e, "ab", vec![m("Movie", "old")]),
            "late answer ignored"
        );
        assert!(s.results.is_empty());
        assert!(s.due(e2).is_some());
        assert!(s.arrived(e2, "abc", vec![m("Movie", "new")]));
        assert_eq!(s.flat()[0].title, "new");
        assert!(!s.loading);
        assert_eq!(s.due(e2), None, "same query is not asked twice");
    }

    #[test]
    fn empty_states_and_selection() {
        let mut s = Search::default();
        assert!(!s.empty(), "nothing typed is not 'no results'");
        s.query = "zz".into();
        let e = s.edited();
        s.due(e);
        s.arrived(e, "zz", vec![]);
        assert!(s.empty());
        s.query = "q".into();
        let e = s.edited();
        s.due(e);
        s.arrived(e, "q", vec![m("Movie", "a"), m("Series", "b")]);
        s.step(1);
        assert_eq!(s.sel, 1);
        s.step(1);
        assert_eq!(s.sel, 0, "wraps");
        s.step(-1);
        assert_eq!(s.sel, 1);
        s.query.clear();
        s.edited();
        assert!(s.results.is_empty() && !s.empty());
    }

    #[test]
    fn recent_searches_dedupe_and_bound() {
        let mut r = vec![];
        for q in ["a", "b", "  ", "A", "c"] {
            push_recent(&mut r, q);
        }
        assert_eq!(r, ["c", "A", "b"]);
        for i in 0..20 {
            push_recent(&mut r, &format!("q{i}"));
        }
        assert_eq!(r.len(), RECENT_MAX);
        assert_eq!(r[0], "q19");
    }
}
