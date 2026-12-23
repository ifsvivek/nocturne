//! The answers a library keeps about itself (`Library::generation`) never outlive what they were made from: after a rescan that adds, removes or renames files, an override, online details or a resume point, every list is what a freshly opened library says, and what the long way round (every view, filtered by hand) says.

use nocturne_local::online::{OnlineMeta, item_key};
use nocturne_local::{Kind, Library, LocalId, Override, fold, walks};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};

struct Fx {
    _t: tempfile::TempDir,
    media: PathBuf,
    data: PathBuf,
}

fn put(root: &Path, rel: &str) -> PathBuf {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, format!("content of {rel}")).unwrap();
    p
}

fn scan(lib: &mut Library, media: &Path) {
    lib.scan(&[media.to_path_buf()], &AtomicBool::new(false), |_| {})
        .unwrap();
}

fn fx() -> (Fx, Library) {
    let t = tempfile::tempdir().unwrap();
    let media = t.path().join("media");
    for m in ["Heat (1995)", "Alien (1979)", "Brazil (1985)"] {
        put(&media, &format!("Movies/{m}/{m}.mkv"));
    }
    // Two versions of one film.
    put(&media, "Movies/Ronin (1998)/Ronin (1998) 720p.mkv");
    put(&media, "Movies/Ronin (1998)/Ronin (1998) 2160p.mkv");
    for s in ["Fargo", "Dark"] {
        for e in 1..=3 {
            put(&media, &format!("Shows/{s}/Season 01/{s} - S01E0{e}.mkv"));
        }
    }
    put(&media, "Music/Band/Disc/01 - Tune.flac");
    put(&media, "Misc/loose clip.mp4");
    let data = t.path().join("data");
    let mut lib = Library::open(&data).unwrap();
    scan(&mut lib, &media);
    (Fx { _t: t, media, data }, lib)
}

const KINDS: [Kind; 4] = [Kind::Movie, Kind::Episode, Kind::Track, Kind::Unmatched];

/// Every view of the library, by the long way: no list of the cache involved but `items`, which the fresh library has too.
fn all(lib: &Library) -> Vec<nocturne_local::View> {
    KINDS.iter().flat_map(|k| lib.items(*k)).collect()
}

/// Ask everything, so that whatever is kept gets built.
fn warm(lib: &Library) {
    for k in KINDS {
        lib.items(k);
        lib.has_kind(k);
    }
    lib.series();
    lib.season_rows();
    lib.libraries();
    lib.search("a");
    lib.recently_added(5);
    lib.continue_watching(5);
    lib.show_added();
    lib.cast_photos();
}

/// The cached answers equal a library opened from what is on disk, and the long way.
fn agrees(lib: &Library, f: &Fx) {
    let fresh = Library::open(&f.data).unwrap();
    for k in KINDS {
        assert_eq!(lib.items(k), fresh.items(k), "{k:?}");
        assert_eq!(lib.has_kind(k), !fresh.items(k).is_empty());
    }
    assert_eq!(lib.series(), fresh.series());
    assert_eq!(lib.libraries(), fresh.libraries());
    assert_eq!(lib.season_rows().len(), fresh.season_rows().len());
    assert_eq!(
        lib.ids_of(&[Kind::Movie, Kind::Episode]),
        fresh.ids_of(&[Kind::Movie, Kind::Episode])
    );
    let views = all(lib);
    for q in ["a", "e", "heat", "BRAZIL", "zzz", "fargo"] {
        let mut want: Vec<_> = views
            .iter()
            .filter(|v| {
                let hit = |s: &Option<String>| {
                    s.as_deref()
                        .is_some_and(|s| fold(s).contains(q.to_lowercase().as_str()))
                };
                fold(&v.title).contains(q.to_lowercase().as_str())
                    || hit(&v.show)
                    || hit(&v.artist)
                    || hit(&v.album)
            })
            .cloned()
            .collect();
        want.sort_by_cached_key(|v| (fold(&v.title), v.id));
        assert_eq!(lib.search(q), want, "search {q}");
        assert_eq!(
            lib.search_n(q, 2),
            want.iter().take(2).cloned().collect::<Vec<_>>()
        );
    }
    let mut recent = views.clone();
    recent.sort_by_key(|v| std::cmp::Reverse((v.added, v.id)));
    assert_eq!(lib.recently_added(4), recent[..4.min(recent.len())]);
    assert_eq!(lib.recently_added(usize::MAX).len(), recent.len());
    let mut going: Vec<_> = views
        .iter()
        .filter_map(|v| {
            let s = lib.state(v.id);
            (s.resume_secs > 0 && !s.played).then_some((s.last_played, v.clone()))
        })
        .collect();
    going.sort_by_key(|(t, v)| std::cmp::Reverse((*t, v.id)));
    let going: Vec<_> = going.into_iter().map(|(_, v)| v).collect();
    assert_eq!(lib.continue_watching(50), going);
}

fn titles(lib: &Library, k: Kind) -> Vec<String> {
    lib.items(k).into_iter().map(|v| v.title).collect()
}

fn id(lib: &Library, title: &str) -> LocalId {
    all(lib).into_iter().find(|v| v.title == title).unwrap().id
}

#[test]
fn a_rescan_that_adds_removes_or_renames_shows_in_the_next_answer() {
    let (f, mut lib) = fx();
    warm(&lib);
    agrees(&lib, &f);
    assert_eq!(
        titles(&lib, Kind::Movie),
        ["Alien", "Brazil", "Heat", "Ronin"]
    );
    let g0 = lib.generation();

    // Nothing changed: what was built stays (the generation is the proof).
    scan(&mut lib, &f.media);
    assert_eq!(lib.generation(), g0, "an empty rescan changes nothing");

    // A film added.
    put(&f.media, "Movies/Casino (1995)/Casino (1995).mkv");
    scan(&mut lib, &f.media);
    assert!(lib.generation() > g0);
    assert_eq!(
        titles(&lib, Kind::Movie),
        ["Alien", "Brazil", "Casino", "Heat", "Ronin"]
    );
    assert_eq!(lib.search("casino").len(), 1);
    assert_eq!(lib.recently_added(1000).len(), all(&lib).len());
    agrees(&lib, &f);

    // A film renamed (the move keeps its id, the title follows the name).
    let heat = id(&lib, "Heat");
    let old = f.media.join("Movies/Heat (1995)/Heat (1995).mkv");
    fs::create_dir_all(f.media.join("Movies/Collateral (2004)")).unwrap();
    fs::rename(
        &old,
        f.media
            .join("Movies/Collateral (2004)/Collateral (2004).mkv"),
    )
    .unwrap();
    scan(&mut lib, &f.media);
    assert_eq!(id(&lib, "Collateral"), heat);
    assert!(lib.search("heat").is_empty());
    assert_eq!(lib.search("collateral").len(), 1);
    agrees(&lib, &f);

    // A film and a whole show removed: gone from every list at once.
    fs::remove_file(f.media.join("Movies/Alien (1979)/Alien (1979).mkv")).unwrap();
    fs::remove_dir_all(f.media.join("Shows/Dark")).unwrap();
    scan(&mut lib, &f.media);
    assert!(!titles(&lib, Kind::Movie).contains(&"Alien".to_string()));
    assert_eq!(lib.series().len(), 1);
    assert!(lib.search("alien").is_empty() && lib.search("dark").is_empty());
    assert_eq!(
        lib.libraries().iter().map(|l| l.items).sum::<usize>(),
        all(&lib).len()
    );
    agrees(&lib, &f);

    // The last file of a kind removed: the kind is not listed any more.
    fs::remove_dir_all(f.media.join("Music")).unwrap();
    scan(&mut lib, &f.media);
    assert!(!lib.has_kind(Kind::Track));
    agrees(&lib, &f);
}

#[test]
fn overrides_and_online_details_apply_to_the_next_answer() {
    let (f, mut lib) = fx();
    warm(&lib);
    let brazil = id(&lib, "Brazil");
    let g0 = lib.generation();
    lib.set_override(
        brazil,
        Override {
            title: Some("Zorro".into()),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(lib.generation() > g0);
    assert_eq!(
        titles(&lib, Kind::Movie),
        ["Alien", "Heat", "Ronin", "Zorro"]
    );
    assert_eq!(lib.search("brazil").len(), 0);
    assert_eq!(lib.search("zorro")[0].id, brazil);
    agrees(&lib, &f);

    // The override says it is not a film at all.
    lib.set_override(
        brazil,
        Override {
            kind: Some(Kind::Unmatched),
            ..Default::default()
        },
    )
    .unwrap();
    assert!(!titles(&lib, Kind::Movie).contains(&"Brazil".to_string()));
    assert!(titles(&lib, Kind::Unmatched).contains(&"Brazil".to_string()));
    agrees(&lib, &f);
    lib.set_override(brazil, Override::default()).unwrap();
    assert!(titles(&lib, Kind::Movie).contains(&"Brazil".to_string()));
    agrees(&lib, &f);

    // Online details change what a view shows without touching the index.
    let heat = id(&lib, "Heat");
    warm(&lib);
    let g1 = lib.generation();
    lib.put_online(
        &item_key(heat),
        "Heat",
        Some(OnlineMeta {
            provider: "tmdb".into(),
            title: Some("Heat Online".into()),
            genres: vec!["Crime".into()],
            ..Default::default()
        }),
        vec![],
        &[],
    )
    .unwrap();
    assert!(lib.generation() > g1);
    assert!(titles(&lib, Kind::Movie).contains(&"Heat Online".to_string()));
    assert_eq!(lib.search("online").len(), 1);
    agrees(&lib, &f);
    lib.online_clear().unwrap();
    assert!(titles(&lib, Kind::Movie).contains(&"Heat".to_string()));
    agrees(&lib, &f);
}

#[test]
fn a_resume_point_moves_the_state_generation_and_not_the_views() {
    let (f, mut lib) = fx();
    warm(&lib);
    let (g, s) = (lib.generation(), lib.state_generation());
    let ronin = id(&lib, "Ronin");
    // The title is the better version; the resume point is written on the other one.
    let versions = lib.versions(ronin);
    assert_eq!(versions.len(), 2);
    let other = versions[1].id;
    lib.set_progress(other, 90).unwrap();
    assert_eq!(lib.generation(), g, "views do not carry the state");
    assert!(lib.state_generation() > s);
    let going = lib.continue_watching(10);
    assert_eq!(going.len(), 1);
    assert_eq!(
        going[0].id, ronin,
        "the title, not the version that was written"
    );
    agrees(&lib, &f);
    lib.set_played(ronin, true).unwrap();
    assert!(lib.continue_watching(10).is_empty());
    agrees(&lib, &f);

    // A watched episode makes its show a candidate for Next Up.
    let ep = lib.episodes("Fargo", 1)[0].id;
    assert!(lib.played_shows().is_empty() || !lib.played_shows().contains(&"Fargo".to_string()));
    lib.set_played(ep, true).unwrap();
    assert_eq!(lib.played_shows(), ["Fargo"]);
    assert_eq!(lib.show_episodes("Fargo").len(), 3);
}

#[test]
fn the_cached_answers_do_not_walk_the_library_again() {
    let (_f, lib) = fx();
    warm(&lib);
    let before = walks();
    for _ in 0..5 {
        warm(&lib);
        lib.search_n("a", 3);
        lib.show_episodes("Fargo");
        lib.episodes("Fargo", 1);
    }
    // `episodes` builds its own map of shows once; nothing else walks.
    assert!(walks() - before <= 1, "{} walks", walks() - before);
}
