//! End-to-end checks on temporary fixture trees (tiny files, no ffprobe needed).

use nocturne_local::{
    Kind, Library, LibraryKind, LocalId, Override, ResolveError, ScanReport, Status,
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use tempfile::TempDir;

struct Fx {
    _t: TempDir,
    media: PathBuf,
    data: PathBuf,
}

fn fx() -> Fx {
    let t = tempfile::tempdir().unwrap();
    let media = t.path().join("media");
    fs::create_dir(&media).unwrap();
    Fx {
        data: t.path().join("data"),
        media,
        _t: t,
    }
}

/// Write a file whose content is unique per path (so content hashes differ).
fn put(root: &Path, rel: &str) -> PathBuf {
    let p = root.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(&p, format!("content of {rel}")).unwrap();
    p
}

fn scan(lib: &mut Library, roots: &[&Path]) -> ScanReport {
    let roots: Vec<PathBuf> = roots.iter().map(|p| p.to_path_buf()).collect();
    lib.scan(&roots, &AtomicBool::new(false), |_| {}).unwrap()
}

fn id_of(lib: &Library, title: &str) -> LocalId {
    lib.search(title)
        .into_iter()
        .find(|v| v.title == title)
        .unwrap_or_else(|| panic!("no item titled {title}"))
        .id
}

#[test]
fn indexes_movies_shows_music() {
    let f = fx();
    put(&f.media, "Movies/Heat (1995)/Heat (1995).mkv");
    put(&f.media, "Movies/The.Matrix.1999.1080p.mkv");
    put(&f.media, "Shows/Show/Season 01/Show - S01E01 - Pilot.mkv");
    put(&f.media, "Shows/Show/Season 01/Show - S01E02-E03.mkv");
    put(&f.media, "Shows/Show/Specials/Show - S00E01.mkv");
    put(&f.media, "Music/Artist/Album/01 - Song.flac");
    put(&f.media, "Misc/random clip.mp4");
    put(&f.media, "Movies/readme.txt");
    let mut lib = Library::open(&f.data).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!(rep.added, 7);
    assert!(rep.warnings.is_empty(), "{:?}", rep.warnings);

    let movies: Vec<_> = lib
        .items(Kind::Movie)
        .into_iter()
        .map(|v| v.title)
        .collect();
    assert_eq!(movies, ["Heat", "The Matrix"]);
    assert_eq!(lib.items(Kind::Track).len(), 1);
    assert_eq!(lib.items(Kind::Unmatched)[0].title, "random clip");

    let series = lib.series();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].seasons, [0, 1]);
    assert_eq!(series[0].episodes, 3);
    assert_eq!(lib.seasons("show"), [0, 1]);
    let eps = lib.episodes("Show", 1);
    assert_eq!(eps.len(), 2);
    assert_eq!((eps[1].episode, eps[1].episode_end), (Some(2), Some(3)));

    let libs = lib.libraries();
    assert_eq!(libs.len(), 1);
    assert_eq!(libs[0].kind, LibraryKind::Mixed);
    assert_eq!(libs[0].items, 7);

    // Persisted and reloadable.
    let again = Library::open(&f.data).unwrap();
    assert_eq!(again.items(Kind::Movie).len(), 2);
}

#[test]
fn library_kind_by_majority_per_root() {
    let f = fx();
    let (a, b) = (f.media.join("films"), f.media.join("songs"));
    put(&a, "A (2000).mkv");
    put(&a, "B (2001).mkv");
    put(&b, "X/Y/01 One.mp3");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&a, &b]);
    let kinds: Vec<_> = lib
        .libraries()
        .into_iter()
        .map(|l| (l.name, l.kind))
        .collect();
    assert_eq!(
        kinds,
        [
            ("films".into(), LibraryKind::Movies),
            ("songs".into(), LibraryKind::Music)
        ]
    );
}

#[test]
fn nfo_beats_filename_and_sidecar_art_found() {
    let f = fx();
    let m = put(&f.media, "Heat (1995)/Heat (1995).mkv");
    fs::write(
        m.with_extension("nfo"),
        "<movie><title>Heat (Director's Cut)</title><year>1996</year><plot>Cops.</plot>\
         <genre>Crime</genre><runtime>170</runtime><rating>8.3</rating>\
         <uniqueid type=\"imdb\">tt0113277</uniqueid></movie>",
    )
    .unwrap();
    put(&f.media, "Heat (1995)/poster.jpg");
    put(&f.media, "Heat (1995)/Fanart.PNG");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let v = &lib.items(Kind::Movie)[0];
    assert_eq!(v.title, "Heat (Director's Cut)");
    assert_eq!(v.year, Some(1996));
    assert_eq!((v.runtime_min, v.rating), (Some(170), Some(8.3)));
    assert_eq!(v.genres, ["Crime"]);
    assert_eq!(
        lib.provider_ids(v.id).unwrap().imdb.as_deref(),
        Some("tt0113277")
    );
    let art = lib.art(v.id).unwrap();
    assert_eq!(art.poster.unwrap().file_name().unwrap(), "poster.jpg");
    assert_eq!(art.backdrop.unwrap().file_name().unwrap(), "Fanart.PNG");
}

/// A single video in a folder takes `movie.nfo` or `<folder>.nfo` also when its own name has no year (it used to need "Title (Year)").
#[test]
fn folder_nfo_for_a_file_name_without_year() {
    let f = fx();
    put(&f.media, "Some Folder Name/feature.mkv");
    fs::write(
        f.media.join("Some Folder Name/movie.nfo"),
        "<movie><title>From Movie Nfo</title><uniqueid type=\"imdb\">tt0000001</uniqueid></movie>",
    )
    .unwrap();
    put(&f.media, "Other/clip.mkv");
    fs::write(
        f.media.join("Other/Other.nfo"),
        "<movie><title>From Folder Nfo</title><year>2001</year></movie>",
    )
    .unwrap();
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let id = id_of(&lib, "From Movie Nfo");
    assert_eq!(
        lib.provider_ids(id).unwrap().imdb.as_deref(),
        Some("tt0000001")
    );
    id_of(&lib, "From Folder Nfo");
}

#[test]
fn series_sidecars_and_episode_nfo() {
    let f = fx();
    let ep = put(&f.media, "Show/Season 01/Show - S01E01.mkv");
    fs::write(
        ep.with_extension("nfo"),
        "<episodedetails><title>Pilot</title></episodedetails>",
    )
    .unwrap();
    fs::write(
        f.media.join("Show/tvshow.nfo"),
        "<tvshow><title>The Show</title><plot>Plot.</plot><year>2008</year></tvshow>",
    )
    .unwrap();
    put(&f.media, "Show/folder.jpg");
    put(&f.media, "Show/season01-poster.jpg");
    put(&f.media, "Show/season-specials-poster.png");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let s = &lib.series()[0];
    assert_eq!((s.name.as_str(), s.show.as_str()), ("The Show", "Show"));
    assert_eq!(s.year, Some(2008));
    assert_eq!(
        s.art.poster.as_ref().unwrap().file_name().unwrap(),
        "folder.jpg"
    );
    assert_eq!(lib.episodes(&s.show, 1)[0].title, "Pilot");
    assert!(lib.season_poster("Show", 1).is_some());
    assert!(lib.season_poster("Show", 0).is_some());
    assert!(lib.season_poster("Show", 2).is_none());
}

#[test]
#[cfg(unix)]
fn symlink_loop_terminates_and_outside_links_are_followed() {
    let f = fx();
    put(&f.media, "a/One (2001).mkv");
    std::os::unix::fs::symlink(&f.media, f.media.join("a/loop")).unwrap();
    let outside = f.media.parent().unwrap().join("outside");
    put(&outside, "Two (2002).mkv");
    std::os::unix::fs::symlink(&outside, f.media.join("link")).unwrap();
    std::os::unix::fs::symlink(f.media.join("nowhere"), f.media.join("broken")).unwrap();
    let mut lib = Library::open(&f.data).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!(lib.items(Kind::Movie).len(), 2);
    assert_eq!(
        rep.warnings.len(),
        1,
        "broken link is a warning: {:?}",
        rep.warnings
    );
}

#[test]
fn hidden_nomedia_ignore_and_extras_are_skipped() {
    let f = fx();
    put(&f.media, "Keep (2000).mkv");
    put(&f.media, ".hidden/A (2001).mkv");
    put(&f.media, ".Dotfile (2002).mkv");
    put(&f.media, "nm/B (2003).mkv");
    put(&f.media, "nm/.nomedia");
    put(&f.media, "ig/sub/C (2004).mkv");
    put(&f.media, "ig/.ignore");
    put(&f.media, "Keep/Extras/D (2005).mkv");
    put(&f.media, "Keep/Trailers/E (2006).mkv");
    put(&f.media, "Keep/Behind The Scenes/F (2007).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let t: Vec<_> = lib
        .items(Kind::Movie)
        .into_iter()
        .map(|v| v.title)
        .collect();
    assert_eq!(t, ["Keep"]);
}

#[test]
#[cfg(unix)]
fn unreadable_dir_is_a_warning_not_fatal() {
    use std::os::unix::fs::PermissionsExt;
    let f = fx();
    put(&f.media, "ok/A (2000).mkv");
    let locked = f.media.join("locked");
    put(&f.media, "locked/B (2001).mkv");
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
    let root_user = fs::read_dir(&locked).is_ok();
    let mut lib = Library::open(&f.data).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
    if root_user {
        return; // permissions do not apply to root
    }
    assert_eq!(lib.items(Kind::Movie).len(), 1);
    assert!(
        rep.warnings.iter().any(|w| w.contains("locked")),
        "{:?}",
        rep.warnings
    );
}

#[test]
fn rename_and_move_keep_id_and_state() {
    let f = fx();
    let p = put(&f.media, "Old/Heat (1995).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let id = id_of(&lib, "Heat");
    lib.set_progress(id, 600).unwrap();

    // same inode, new name and folder
    fs::create_dir_all(f.media.join("New")).unwrap();
    fs::rename(&p, f.media.join("New/Heat Renamed (1996).mkv")).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!((rep.moved, rep.added, rep.missing), (1, 0, 0));
    let v = lib.view(id).unwrap();
    assert_eq!((v.title.as_str(), v.year), ("Heat Renamed", Some(1996)));
    assert_eq!(lib.state(id).resume_secs, 600);
    assert_eq!(lib.items(Kind::Movie).len(), 1);

    // copy then delete: new inode, same size and content
    let from = f.media.join("New/Heat Renamed (1996).mkv");
    let to = f.media.join("Copied/Heat Again (1997).mkv");
    fs::create_dir_all(to.parent().unwrap()).unwrap();
    fs::copy(&from, &to).unwrap();
    fs::remove_file(&from).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!((rep.moved, rep.added), (1, 0));
    assert_eq!(lib.view(id).unwrap().title, "Heat Again");
    assert_eq!(lib.state(id).resume_secs, 600);
}

#[test]
fn unrelated_new_file_gets_new_id() {
    let f = fx();
    let p = put(&f.media, "A (2000).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let a = id_of(&lib, "A");
    fs::remove_file(p).unwrap();
    put(&f.media, "B (2001).mkv");
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!((rep.added, rep.moved, rep.missing), (1, 0, 1));
    assert_ne!(id_of(&lib, "B"), a);
}

#[test]
fn delete_marks_missing_then_purges() {
    let f = fx();
    let p = put(&f.media, "A (2000).mkv");
    put(&f.media, "B (2001).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let a = id_of(&lib, "A");
    lib.set_progress(a, 5).unwrap();
    fs::remove_file(&p).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!(rep.missing, 1);
    assert_eq!(
        lib.items(Kind::Movie).len(),
        1,
        "missing items leave browse lists"
    );
    assert_eq!(lib.view(a).unwrap().status, Status::Missing);
    assert_eq!(lib.resolve_path(a), Err(ResolveError::Missing));
    assert_eq!(lib.state(a).resume_secs, 5, "state kept while missing");

    // comes back (e.g. restored from trash): same id, available again
    put(&f.media, "A (2000).mkv");
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!(rep.missing, 0);
    assert_eq!(lib.view(a).unwrap().status, Status::Available);

    // explicit purge drops the entry, its override and its state
    fs::remove_file(&p).unwrap();
    scan(&mut lib, &[&f.media]);
    assert_eq!(lib.purge_missing().unwrap(), 1);
    assert!(lib.view(a).is_none());
    assert_eq!(lib.state(a), Default::default());
}

#[test]
fn unmounted_root_is_unavailable_not_missing() {
    let f = fx();
    put(&f.media, "A (2000).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let a = id_of(&lib, "A");
    let backup = f.media.with_file_name("media-away");
    fs::rename(&f.media, &backup).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!(rep.missing, 0);
    assert_eq!(rep.unavailable_roots, std::slice::from_ref(&f.media));
    assert_eq!(lib.view(a).unwrap().status, Status::Unavailable);
    assert_eq!(lib.resolve_path(a), Err(ResolveError::Unavailable));
    assert_eq!(lib.items(Kind::Movie).len(), 1, "still listed, flagged");
    assert!(!lib.libraries()[0].available);

    fs::rename(&backup, &f.media).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!((rep.unchanged, rep.missing), (1, 0));
    assert_eq!(lib.view(a).unwrap().status, Status::Available);
    assert!(lib.resolve_path(a).is_ok());
}

#[test]
fn empty_mountpoint_is_unavailable_and_never_purged() {
    let f = fx();
    put(&f.media, "A (2000).mkv");
    let gone = put(&f.media, "B (2001).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let (a, b) = (id_of(&lib, "A"), id_of(&lib, "B"));
    lib.set_progress(a, 42).unwrap();
    fs::remove_file(&gone).unwrap();
    scan(&mut lib, &[&f.media]); // B is genuinely missing now
    assert_eq!(lib.view(b).unwrap().status, Status::Missing);

    // drive unplugged: the mountpoint dir exists but is empty
    fs::remove_file(f.media.join("A (2000).mkv")).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!(rep.missing, 0);
    assert_eq!(rep.unavailable_roots, std::slice::from_ref(&f.media));
    assert_eq!(lib.view(a).unwrap().status, Status::Unavailable);
    assert_eq!(lib.resolve_path(a), Err(ResolveError::Unavailable));
    assert!(!lib.libraries()[0].available);
    assert_eq!(
        lib.purge_missing().unwrap(),
        0,
        "unavailable roots are never purged"
    );
    assert_eq!(lib.state(a).resume_secs, 42);

    // plugged back in
    put(&f.media, "A (2000).mkv");
    let rep = scan(&mut lib, &[&f.media]);
    assert!(rep.unavailable_roots.is_empty());
    assert_eq!(lib.view(a).unwrap().status, Status::Available);
    assert_eq!(lib.state(a).resume_secs, 42);
}

#[test]
fn overrides_survive_rescan_and_apply() {
    let f = fx();
    put(&f.media, "random clip.mp4");
    put(&f.media, "B (2001).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let u = lib.items(Kind::Unmatched)[0].id;
    lib.set_override(
        u,
        Override {
            kind: Some(Kind::Episode),
            title: Some("Fixed".into()),
            show: Some("Manual Show".into()),
            season: Some(2),
            episode: Some(5),
            ..Default::default()
        },
    )
    .unwrap();
    for _ in 0..2 {
        scan(&mut lib, &[&f.media]);
        let eps = lib.episodes("manual show", 2);
        assert_eq!(
            (eps.len(), eps[0].id, eps[0].title.as_str()),
            (1, u, "Fixed")
        );
    }
    // survives a restart too, and a scan never touches overrides.json
    let before = fs::read(f.data.join("overrides.json")).unwrap();
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    assert_eq!(fs::read(f.data.join("overrides.json")).unwrap(), before);
    assert_eq!(lib.items(Kind::Unmatched).len(), 0);
    // clearing the override restores parsed values
    lib.set_override(u, Override::default()).unwrap();
    assert_eq!(lib.items(Kind::Unmatched).len(), 1);
}

#[test]
fn incremental_rescan_skips_unchanged() {
    let f = fx();
    for i in 0..5 {
        put(&f.media, &format!("M{i} (200{i}).mkv"));
    }
    let mut lib = Library::open(&f.data).unwrap();
    let r1 = scan(&mut lib, &[&f.media]);
    assert_eq!((r1.added, r1.unchanged), (5, 0));
    let r2 = scan(&mut lib, &[&f.media]);
    assert_eq!((r2.added, r2.updated, r2.moved, r2.unchanged), (0, 0, 0, 5));

    // editing a file re-parses just that one; a new sidecar is picked up without touching the media file
    let p = f.media.join("M0 (2000).mkv");
    fs::write(&p, "changed content!").unwrap();
    fs::write(
        f.media.join("M1 (2001).nfo"),
        "<movie><title>Renamed By Nfo</title></movie>",
    )
    .unwrap();
    let r3 = scan(&mut lib, &[&f.media]);
    assert_eq!((r3.updated, r3.unchanged), (1, 4));
    assert!(lib.search("renamed by nfo").len() == 1);
}

#[test]
fn search_is_case_and_diacritic_insensitive() {
    let f = fx();
    put(&f.media, "Amélie (2001).mkv");
    put(&f.media, "Léon (1994).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    assert_eq!(lib.search("amelie")[0].title, "Amélie");
    assert_eq!(lib.search("LEON")[0].title, "Léon");
    assert_eq!(lib.search("Élie")[0].title, "Amélie");
    assert!(lib.search("").is_empty());
}

#[test]
fn recent_continue_and_resolve() {
    let f = fx();
    put(&f.media, "A (2000).mkv");
    put(&f.media, "B (2001).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let (a, b) = (id_of(&lib, "A"), id_of(&lib, "B"));
    assert_eq!(lib.recently_added(1).len(), 1);
    assert_eq!(lib.recently_added(10).len(), 2);

    lib.set_progress(a, 100).unwrap();
    lib.set_progress(b, 50).unwrap();
    assert_eq!(lib.continue_watching(10).len(), 2);
    lib.set_played(a, true).unwrap();
    let cw = lib.continue_watching(10);
    assert_eq!(cw.len(), 1);
    assert_eq!(cw[0].id, b);

    let path = lib.resolve_path(a).unwrap();
    assert!(path.is_absolute() && path.exists());
    assert_eq!(lib.resolve_path(LocalId(999)), Err(ResolveError::Unknown));
    // state survives reopen
    assert_eq!(Library::open(&f.data).unwrap().state(b).resume_secs, 50);
}

#[test]
fn cancelled_scan_marks_nothing_missing() {
    let f = fx();
    put(&f.media, "A (2000).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    fs::remove_file(f.media.join("A (2000).mkv")).unwrap();
    let cancel = AtomicBool::new(true);
    let rep = lib
        .scan(std::slice::from_ref(&f.media), &cancel, |_| {})
        .unwrap();
    assert!(rep.cancelled);
    assert_eq!(lib.items(Kind::Movie).len(), 1);
}

#[test]
fn reports_progress() {
    let f = fx();
    put(&f.media, "A (2000).mkv");
    put(&f.media, "B (2001).mkv");
    let mut lib = Library::open(&f.data).unwrap();
    let mut last = None;
    lib.scan(
        std::slice::from_ref(&f.media),
        &AtomicBool::new(false),
        |p| last = Some(p),
    )
    .unwrap();
    let p = last.unwrap();
    assert_eq!((p.done, p.total), (2, 2));
}

#[test]
fn opens_v0_index_from_disk() {
    let f = fx();
    fs::create_dir_all(&f.data).unwrap();
    fs::write(f.data.join("index.json"), r#"{"items": []}"#).unwrap();
    let mut lib = Library::open(&f.data).unwrap();
    put(&f.media, "A (2000).mkv");
    scan(&mut lib, &[&f.media]);
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(f.data.join("index.json")).unwrap()).unwrap();
    assert_eq!(saved["version"], 2);
    assert_eq!(saved["items"].as_array().unwrap().len(), 1);
}

#[test]
fn no_temp_files_left_and_media_tree_untouched() {
    let f = fx();
    put(&f.media, "A (2000).mkv");
    let snapshot = |p: &Path| {
        let mut v: Vec<_> = fs::read_dir(p)
            .unwrap()
            .map(|e| {
                let e = e.unwrap();
                (e.file_name(), e.metadata().unwrap().len())
            })
            .collect();
        v.sort();
        v
    };
    let before = snapshot(&f.media);
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    scan(&mut lib, &[&f.media]);
    assert_eq!(snapshot(&f.media), before);
    let names: Vec<_> = snapshot(&f.data).into_iter().map(|(n, _)| n).collect();
    assert!(
        names.iter().all(|n| !n.to_string_lossy().ends_with(".tmp")),
        "{names:?}"
    );
}

#[test]
fn online_layer_sits_between_filename_and_nfo() {
    use nocturne_local::{OnlineMeta, online};
    let f = fx();
    put(&f.media, "Movies/Heat (1995)/Heat (1995).mkv");
    put(&f.media, "Movies/Alien (1979)/Alien (1979).mkv");
    fs::write(
        f.media.join("Movies/Alien (1979)/Alien (1979).nfo"),
        "<movie><title>Alien</title><plot>From the nfo.</plot></movie>",
    )
    .unwrap();
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let heat = id_of(&lib, "Heat");
    let alien = id_of(&lib, "Alien");
    assert_eq!(lib.online_targets(0).len(), 2, "both want a lookup");

    for (id, name) in [(heat, "h.jpg"), (alien, "a.jpg")] {
        let m = OnlineMeta {
            provider: "tmdb".into(),
            fetched: 10,
            title: Some("Online Title".into()),
            plot: Some("From online.".into()),
            genres: vec!["Crime".into()],
            poster: Some(name.into()),
            ..Default::default()
        };
        lib.put_online(
            &online::item_key(id),
            "x",
            Some(m),
            vec![],
            &[(name.into(), vec![1, 2, 3])],
        )
        .unwrap();
    }
    let h = lib.view(heat).unwrap();
    assert_eq!(
        (h.title.as_str(), h.plot.as_deref()),
        ("Online Title", Some("From online."))
    );
    assert_eq!(h.details_from, Some("TMDB"));
    assert!(
        h.art.poster.unwrap().starts_with(&f.data),
        "art lives in the data dir"
    );
    // .nfo beats online per field; the online genres still fill what the nfo left empty.
    let a = lib.view(alien).unwrap();
    assert_eq!(
        (a.title.as_str(), a.plot.as_deref()),
        ("Alien", Some("From the nfo."))
    );
    assert_eq!(a.genres, vec!["Crime".to_string()]);
    // user override beats both
    lib.set_override(
        heat,
        Override {
            plot: Some("Mine.".into()),
            title: Some("Mine".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let h = lib.view(heat).unwrap();
    assert_eq!(
        (h.title.as_str(), h.plot.as_deref()),
        ("Mine", Some("Mine."))
    );
    // looked up once: nothing left to do, and it survives a reopen
    assert!(lib.online_targets(100).is_empty());
    let lib2 = Library::open(&f.data).unwrap();
    assert_eq!(lib2.view(alien).unwrap().details_from, Some("TMDB"));
    // six months on, TMDB data is dropped with its art
    let mut lib = lib2;
    let day = 24 * 3600;
    assert_eq!(lib.online_prune(10 + 181 * day).unwrap(), 2);
    assert_eq!(lib.view(heat).unwrap().details_from, None);
    assert!(!f.data.join("online-art/h.jpg").exists());
    assert!(!f.media.join("online-art").exists());
}

#[test]
fn stale_online_entries_never_attach_to_new_files() {
    use nocturne_local::{OnlineMeta, online};
    let f = fx();
    let a = put(&f.media, "Movies/Heat (1995)/Heat (1995).mkv");
    let b = put(&f.media, "Movies/Alien (1979)/Alien (1979).mkv");
    put(&f.media, "Movies/Keep (2000)/Keep (2000).mkv"); // a root that is not empty counts as mounted
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let old = [id_of(&lib, "Heat"), id_of(&lib, "Alien")];
    for id in old {
        let m = OnlineMeta {
            provider: "tmdb".into(),
            fetched: 10,
            title: Some("Stale".into()),
            poster: Some(format!("p{}.jpg", id.0)),
            ..Default::default()
        };
        let art = [(format!("p{}.jpg", id.0), vec![1])];
        lib.put_online(&online::item_key(id), "x", Some(m), vec![], &art)
            .unwrap();
    }
    fs::remove_file(a).unwrap();
    fs::remove_file(b).unwrap();
    scan(&mut lib, &[&f.media]);
    lib.purge_missing().unwrap();
    assert!(
        !f.data
            .join(format!("online-art/p{}.jpg", old[0].0))
            .exists(),
        "art of purged items is swept"
    );
    // A scan killed before its index save leaves the old counter on disk while online.json has the ids.
    let mut ix: serde_json::Value =
        serde_json::from_slice(&fs::read(f.data.join("index.json")).unwrap()).unwrap();
    ix["next_id"] = 1.into();
    fs::write(f.data.join("index.json"), serde_json::to_vec(&ix).unwrap()).unwrap();
    // The stale entries come back (as if the purge was lost too).
    let mut lib = Library::open(&f.data).unwrap();
    for id in old {
        lib.put_online(&online::item_key(id), "x", None, vec![], &[])
            .unwrap();
    }
    let mut lib = Library::open(&f.data).unwrap();
    put(&f.media, "Movies/Ronin (1998)/Ronin (1998).mkv");
    put(&f.media, "Movies/Fargo (1996)/Fargo (1996).mkv");
    scan(&mut lib, &[&f.media]);
    for t in ["Ronin", "Fargo"] {
        let id = id_of(&lib, t);
        assert!(!old.contains(&id), "ids are never reused");
        assert!(lib.online_entry(&online::item_key(id)).is_none());
        assert_eq!(lib.view(id).unwrap().details_from, None);
    }
    let keep = id_of(&lib, "Keep");
    for t in ["Ronin", "Fargo"] {
        assert_ne!(
            id_of(&lib, t),
            keep,
            "a new file never takes an existing item's id"
        );
    }
    // Keep was never looked up either, so three items wait for a lookup on every platform.
    assert_eq!(
        lib.online_targets(0).len(),
        3,
        "new files get a real lookup"
    );
}

#[test]
fn fansub_names_become_one_series_and_an_old_index_is_parsed_again() {
    let f = fx();
    put(
        &f.media,
        "[Breeze] Mushoku Tensei/[FrixySubs] Mushoku Tensei - S01E03 [1080p].mkv",
    );
    put(&f.media, "Mushoku Tensei/Mushoku Tensei - S01E04.mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let series = lib.series();
    assert_eq!(
        series.len(),
        1,
        "{:?}",
        series.iter().map(|s| &s.name).collect::<Vec<_>>()
    );
    assert_eq!(series[0].name, "Mushoku Tensei");
    assert_eq!(series[0].episodes, 2);
    assert_eq!(lib.episodes("Mushoku Tensei", 1)[0].title, "Episode 3");
    drop(lib);

    // An index written by the older rules (`[` as the title, no rules revision) is parsed again by the next scan.
    let path = f.data.join("index.json");
    let mut v: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    v.as_object_mut().unwrap().remove("parse_rev");
    for it in v["items"].as_array_mut().unwrap() {
        it["parsed"] = serde_json::json!({"kind": "unmatched", "title": "["});
    }
    fs::write(&path, serde_json::to_vec(&v).unwrap()).unwrap();
    let mut lib = Library::open(&f.data).unwrap();
    assert_eq!(lib.series().len(), 0);
    let rep = scan(&mut lib, &[&f.media]);
    assert_eq!(rep.added, 0);
    assert_eq!(lib.series().len(), 1);
    assert_eq!(lib.series()[0].episodes, 2);
}

#[test]
#[cfg(unix)]
fn an_unreadable_folder_marks_nothing_missing() {
    use std::os::unix::fs::PermissionsExt;
    let f = fx();
    put(&f.media, "Shows/A/Season 01/A - S01E01.mkv");
    put(&f.media, "Shows/B/Season 01/B - S01E01.mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media.join("Shows")]);
    let b = f.media.join("Shows/B");
    fs::set_permissions(&b, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read_dir(&b).is_ok() {
        // running as root: the folder stays readable, nothing to test
        fs::set_permissions(&b, fs::Permissions::from_mode(0o755)).unwrap();
        return;
    }
    let rep = scan(&mut lib, &[&f.media.join("Shows")]);
    fs::set_permissions(&b, fs::Permissions::from_mode(0o755)).unwrap();
    assert!(rep.partial);
    assert_eq!(rep.missing, 0);
    assert_eq!(lib.series().len(), 2);
}

#[test]
fn the_tree_signature_follows_added_and_removed_folders() {
    let f = fx();
    put(&f.media, "Movies/Heat (1995)/Heat (1995).mkv");
    let sig = || nocturne_local::tree_signature(&f.media).unwrap();
    let first = sig();
    assert_eq!(first, sig(), "nothing changed");
    put(&f.media, "Movies/Alien (1979)/Alien (1979).mkv");
    let second = sig();
    assert_ne!(first, second);
    fs::remove_dir_all(f.media.join("Movies/Alien (1979)")).unwrap();
    assert_ne!(second, sig());
    assert!(nocturne_local::tree_signature(&f.media.join("nope")).is_none());
}

#[test]
fn online_misses_back_off_retry_on_force_and_gone_names_are_pruned() {
    use nocturne_local::{Candidate, online};
    let f = fx();
    put(&f.media, "Shows/Gone Show/Season 01/Gone Show - S01E01.mkv");
    put(&f.media, "Shows/Kept Show/Season 01/Kept Show - S01E01.mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    assert!(!f.data.join("online.json").exists());
    let (gone, kept) = (online::show_key("Gone Show"), online::show_key("Kept Show"));
    let now = nocturne_local::now_secs();
    let want = |l: &Library, k: &str| l.online_targets(now).iter().any(|t| t.key == k);
    // A miss is quiet for an hour, then the backoff grows.
    lib.put_online(&kept, "Kept Show", None, vec![], &[])
        .unwrap();
    lib.put_online(&gone, "Gone Show", None, vec![], &[])
        .unwrap();
    assert!(!want(&lib, &kept) && lib.online_entry(&kept).unwrap().fails == 1);
    assert!(lib.online_targets(now + 3601).iter().any(|t| t.key == kept));
    lib.put_online(&kept, "Kept Show", None, vec![], &[])
        .unwrap();
    assert!(
        !lib.online_targets(now + 3601).iter().any(|t| t.key == kept),
        "second miss waits 6 h"
    );
    // An explicit refresh asks again at once.
    lib.online_retry_all().unwrap();
    assert!(want(&lib, &kept));
    // A pick by hand is stored, fetched next, and survives the fetch.
    let c = Candidate {
        provider: "tvmaze".into(),
        id: "7".into(),
        title: "Kept Show".into(),
        ..Default::default()
    };
    lib.choose_online_hit(&kept, "Kept Show", c.clone())
        .unwrap();
    let t = lib
        .online_targets(now)
        .into_iter()
        .find(|t| t.key == kept)
        .unwrap();
    assert_eq!(t.chosen, Some(c.clone()));
    lib.put_online(&kept, "Kept Show", None, vec![], &[])
        .unwrap();
    assert_eq!(lib.online_entry(&kept).unwrap().chosen, Some(c));
    // The show's folder goes away: its entry is pruned with the next prune, the other stays.
    fs::remove_dir_all(f.media.join("Shows/Gone Show")).unwrap();
    scan(&mut lib, &[&f.media]);
    lib.purge_missing().unwrap();
    assert!(lib.online_prune(now).unwrap() >= 1);
    assert!(lib.online_entry(&gone).is_none() && lib.online_entry(&kept).is_some());
}

#[test]
fn copies_of_one_episode_count_once_and_the_largest_plays() {
    let f = fx();
    put(
        &f.media,
        "Fruits Basket (2019)/Fruits Basket (2019) - S01E01.mkv",
    );
    let big = put(
        &f.media,
        "Fruits Basket/Fruits Basket - S01E01 - See You After School Bluray-1080p.mkv",
    );
    fs::write(&big, vec![0u8; 4096]).unwrap();
    put(&f.media, "Fruits Basket/Fruits Basket - S01E02.mkv");
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let series = lib.series();
    assert_eq!(series.len(), 1);
    assert_eq!(series[0].episodes, 2);
    let eps = lib.episodes(&series[0].show, 1);
    assert_eq!(eps.len(), 2);
    assert_eq!(eps[0].path, big, "the largest copy stands for the episode");
    assert_eq!(lib.recently_added(10).len(), 2);
    assert_eq!(lib.items(Kind::Episode).len(), 2);
}

#[test]
fn a_sequel_named_show_joins_its_first_season_but_unrelated_titles_stay() {
    let f = fx();
    put(
        &f.media,
        "Mushoku Tensei/Season 3/Mushoku Tensei - S03E02.mkv",
    );
    put(
        &f.media,
        "Mushoku Tensei/Season 1/Mushoku Tensei - S01E01.mkv",
    );
    put(
        &f.media,
        "Mushoku Tensei III Isekai Ittara Honki Dasu/Mushoku Tensei III Isekai Ittara Honki Dasu - S03E01.mkv",
    );
    put(&f.media, "Fate/Fate - S01E01.mkv");
    put(&f.media, "Fate Zero/Fate Zero - S01E01.mkv");
    put(&f.media, "Kaguya/Kaguya - S01E01.mkv");
    put(
        &f.media,
        "Kaguya-sama Love Is War/Kaguya-sama Love Is War - S01E01.mkv",
    );
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let names: Vec<_> = lib.series().into_iter().map(|s| s.show).collect();
    assert_eq!(names.len(), 5, "{names:?}");
    let mt = lib
        .series()
        .into_iter()
        .find(|s| s.show == "Mushoku Tensei")
        .unwrap();
    assert_eq!(mt.seasons, [1, 3]);
    assert_eq!(mt.episodes, 3);
    assert_eq!(lib.episodes("Mushoku Tensei", 3).len(), 2);
    assert_eq!(
        lib.seasons("Mushoku Tensei III Isekai Ittara Honki Dasu"),
        [] as [u32; 0]
    );
}

/// Every file below `p` with its bytes, hidden folders included.
fn tree_bytes(p: &Path, out: &mut Vec<(PathBuf, Vec<u8>)>) {
    for e in fs::read_dir(p).unwrap().flatten() {
        let path = e.path();
        if path.is_dir() {
            tree_bytes(&path, out);
        } else {
            out.push((path.clone(), fs::read(&path).unwrap()));
        }
    }
    out.sort();
}

#[test]
fn rich_nfo_people_dates_ids_and_sidecar_photos_without_touching_media() {
    let f = fx();
    let m = put(&f.media, "Movies/Heat (1995)/Heat (1995).mkv");
    fs::write(
        m.with_extension("nfo"),
        "\u{feff}<movie><title>Heat</title><premiered>1995-12-15</premiered><tagline>Crime.</tagline>\
         <mpaa>US:R</mpaa><director>Michael Mann</director><studio>Warner</studio><tag>heist</tag>\
         <set><name>Heat Collection</name></set>\
         <actor><name>Al Pacino</name><role>Hanna</role><order>0</order></actor>\
         <actor><name>Val Kilmer</name><order>1</order></actor>\
         <uniqueid type=\"tmdb\">949</uniqueid><uniqueid type=\"tvmaze\">5</uniqueid></movie>",
    )
    .unwrap();
    put(&f.media, "Movies/Heat (1995)/.actors/Al_Pacino.jpg");
    // Bad neighbours never fail the scan: not xml, invalid UTF-8, over the size cap.
    let bad = put(&f.media, "Movies/Bad (2000)/Bad (2000).mkv");
    fs::write(
        bad.with_extension("nfo"),
        b"<movie><title>Bad\xff\xfe</title><actor>",
    )
    .unwrap();
    let big = put(&f.media, "Movies/Big (2001)/Big (2001).mkv");
    fs::write(big.with_extension("nfo"), vec![b' '; 3 << 20]).unwrap();

    let ep = put(&f.media, "Show/Season 01/Show - S01E01.mkv");
    fs::write(
        ep.with_extension("nfo"),
        "<episodedetails><title>Pilot</title><season>1</season><episode>1</episode>\
         <aired>2008-01-20</aired><displayseason>0</displayseason></episodedetails>",
    )
    .unwrap();
    fs::write(
        f.media.join("Show/tvshow.nfo"),
        "<tvshow><title>The Show</title><status>Ended</status><studio>AMC</studio>\
         <actor><name>Some One</name></actor></tvshow>",
    )
    .unwrap();
    fs::write(
        f.media.join("Show/Season 01/season.nfo"),
        "<season><seasonnumber>1</seasonnumber><plot>Season one.</plot></season>",
    )
    .unwrap();
    put(&f.media, "Show/.actors/Some_One.png");

    let (mut before, mut after) = (vec![], vec![]);
    tree_bytes(&f.media, &mut before);
    let mut lib = Library::open(&f.data).unwrap();
    let rep = scan(&mut lib, &[&f.media]);
    scan(&mut lib, &[&f.media]);
    tree_bytes(&f.media, &mut after);
    assert!(before == after, "media tree changed");
    assert!(
        rep.warnings.iter().any(|w| w.contains("2 MB")),
        "{:?}",
        rep.warnings
    );

    let id = id_of(&lib, "Heat");
    let n = lib.nfo(id).unwrap();
    assert_eq!(n.premiered.as_deref(), Some("1995-12-15"));
    assert_eq!(n.tagline.as_deref(), Some("Crime."));
    assert_eq!(n.directors, ["Michael Mann"]);
    assert_eq!(
        (n.studios.as_slice(), n.tags.as_slice()),
        (&["Warner".to_string()][..], &["heist".to_string()][..])
    );
    assert_eq!(n.collection.as_ref().unwrap().name, "Heat Collection");
    assert_eq!(n.extra_ids.get("tvmaze").map(String::as_str), Some("5"));
    assert_eq!(lib.provider_ids(id).unwrap().tmdb.as_deref(), Some("949"));
    assert_eq!(lib.view(id).unwrap().official_rating.as_deref(), Some("R"));
    let cast: Vec<_> = n
        .cast
        .iter()
        .map(|c| (c.name.as_str(), c.image.is_some()))
        .collect();
    assert_eq!(cast, [("Al Pacino", true), ("Val Kilmer", false)]);
    assert!(
        n.cast[0]
            .image
            .as_ref()
            .unwrap()
            .ends_with(".actors/Al_Pacino.jpg")
    );

    let ep = &lib.episodes("Show", 1)[0];
    let e = lib.nfo(ep.id).unwrap();
    assert_eq!(
        (e.season, e.episode, e.display_season),
        (Some(1), Some(1), Some(0))
    );
    assert_eq!(e.aired.as_deref(), Some("2008-01-20"));
    let s = lib.series_nfo("Show").unwrap();
    assert_eq!(s.status.as_deref(), Some("Ended"));
    assert!(s.cast[0].image.as_ref().unwrap().ends_with("Some_One.png"));
    assert_eq!(
        lib.season_nfo("Show", 1).unwrap().plot.as_deref(),
        Some("Season one.")
    );
    assert!(lib.season_nfo("Show", 2).is_none());
}

/// A scan that finds nothing new does not rewrite the index (tens of MiB on a big library), and a change does.
#[cfg(unix)]
#[test]
fn an_unchanged_rescan_leaves_the_index_file_alone() {
    use std::os::unix::fs::MetadataExt;
    let f = fx();
    put(&f.media, "Movies/Heat (1995)/Heat (1995).mkv");
    put(&f.media, "Shows/Show/Season 01/Show - S01E01 - Pilot.mkv");
    let mut lib = Library::open(&f.data).unwrap();
    assert!(scan(&mut lib, &[&f.media]).changed);
    let ino = |p: &Path| fs::metadata(p).unwrap().ino();
    let before = ino(&f.data.join("index.json"));
    let again = scan(&mut lib, &[&f.media]);
    assert!(!again.changed && again.unchanged == 2);
    assert_eq!(
        ino(&f.data.join("index.json")),
        before,
        "no new file was written"
    );
    put(&f.media, "Movies/Alien (1979)/Alien (1979).mkv");
    assert!(scan(&mut lib, &[&f.media]).changed);
    assert_ne!(ino(&f.data.join("index.json")), before);
    // The reopened library has all three.
    let lib = Library::open(&f.data).unwrap();
    assert_eq!(
        lib.items(Kind::Movie).len() + lib.items(Kind::Episode).len(),
        3
    );
}

/// `series_episodes` is `series` plus `episodes` of every season in one pass.
#[test]
fn series_episodes_match_the_per_show_queries() {
    let f = fx();
    for rel in [
        "Shows/Alpha/Season 01/Alpha - S01E02.mkv",
        "Shows/Alpha/Season 01/Alpha - S01E01.mkv",
        "Shows/Alpha/Season 02/Alpha - S02E01.mkv",
        "Shows/Beta/Season 01/Beta - S01E01.mkv",
        "Movies/Heat (1995)/Heat (1995).mkv",
    ] {
        put(&f.media, rel);
    }
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let all = lib.series_episodes();
    assert_eq!(all.len(), 2);
    for (s, eps) in &all {
        let want: Vec<_> = s
            .seasons
            .iter()
            .flat_map(|n| lib.episodes(&s.show, *n))
            .map(|v| v.id)
            .collect();
        assert_eq!(
            eps.iter().map(|v| v.id).collect::<Vec<_>>(),
            want,
            "{}",
            s.name
        );
    }
    assert_eq!(lib.series().len(), 2);
    assert_eq!(lib.ids_of(&[Kind::Episode]).len(), 4);
    assert_eq!(lib.ids_of(&[Kind::Movie, Kind::Episode]).len(), 5);
}

/// An index written by the first format (every field spelled out, pretty or not) opens as it was, and the next scan that changes anything writes the current one.
#[test]
fn opens_a_version_1_index_with_every_field_spelled_out() {
    let f = fx();
    fs::create_dir_all(&f.data).unwrap();
    let old = r#"{"version":1,"next_id":2,"roots":[{"path":"/m","available":true,"dev":null}],
      "items":[{"id":1,"path":"/m/A (2000).mkv","root":"/m","media":"video","size":3,"mtime_ns":1,"dev":1,"ino":1,"hash":1,
      "first_seen":1,"missing_since":null,"unavailable":false,
      "parsed":{"kind":"movie","title":"A","year":2000,"ids":{"imdb":null,"tmdb":null,"tvdb":null}},"nfo":null,
      "art":{"poster":null,"backdrop":null,"logo":null,"thumb":null,"landscape":null,"banner":null,"clearart":null,"disc":null},
      "side_sig":0,"probe":null}],"shows":[],"parse_rev":0}"#;
    fs::write(f.data.join("index.json"), old).unwrap();
    let mut lib = Library::open(&f.data).unwrap();
    let movies = lib.items(Kind::Movie);
    assert_eq!(
        (movies[0].title.as_str(), movies[0].year),
        ("A", Some(2000))
    );
    put(&f.media, "B (2001).mkv");
    scan(&mut lib, &[&f.media]);
    let saved: serde_json::Value =
        serde_json::from_slice(&fs::read(f.data.join("index.json")).unwrap()).unwrap();
    assert_eq!(saved["version"], 2);
}

/// What ffprobe learned is kept for the right file, and only files that can be probed are asked for.
#[test]
fn probes_are_asked_for_nonempty_videos_and_kept() {
    let f = fx();
    put(&f.media, "Movies/Heat (1995)/Heat (1995).mkv");
    put(&f.media, "Music/Artist/Album/01 - Song.flac");
    let empty = f.media.join("Movies/Empty (2000)/Empty (2000).mkv");
    fs::create_dir_all(empty.parent().unwrap()).unwrap();
    fs::File::create(&empty).unwrap();
    let mut lib = Library::open(&f.data).unwrap();
    scan(&mut lib, &[&f.media]);
    let todo = lib.probe_todo();
    assert_eq!(
        todo.len(),
        1,
        "the film with content: not the empty file, not the song"
    );
    let probe = nocturne_local::probe::parse(
        r#"{"streams":[{"codec_type":"video","codec_name":"h264","width":1920,"height":1080}],"format":{"duration":"90"}}"#,
    )
    .unwrap();
    // A probe for a file that is gone from the index is dropped.
    assert_eq!(
        lib.apply_probes(vec![(LocalId(999), probe.clone())])
            .unwrap(),
        0
    );
    assert_eq!(lib.apply_probes(vec![(todo[0].0, probe)]).unwrap(), 1);
    assert!(lib.probe_todo().is_empty());
    let lib = Library::open(&f.data).unwrap();
    assert_eq!(lib.probe_of(todo[0].0).unwrap().runtime_secs, Some(90.0));
}
