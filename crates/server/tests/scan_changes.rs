//! Library scans against messy real-world folders, offline: fansub and scene names, one series for folders that differ by a group tag, other spellings at the provider, a manual match that survives rescans, files that are deleted, a folder that is not mounted, and the cheap change check. Media folders are never written (hash and time check).
use nocturne_arr_types::{Ids, MediaKind};
use nocturne_core::server::{
    Library, LibraryMode, LookupHit, Profile, ServerConfig, Title, Unit, Unmatched,
};
use nocturne_server::fake::{FakeDownloader, FakeIndexer, FakeMeta};
use nocturne_server::library::Engine;
use nocturne_server::module::Registry;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Fx {
    _d: tempfile::TempDir,
    sh: Shared,
    e: Arc<Engine>,
    meta: Arc<FakeMeta>,
    media: PathBuf,
}

fn write(p: &Path, body: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn snapshot(root: &Path) -> BTreeMap<PathBuf, (bool, u64, std::time::SystemTime, Vec<u8>)> {
    let mut out = BTreeMap::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let p = e.unwrap().path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            let body = if m.is_file() {
                std::fs::read(&p).unwrap()
            } else {
                todo.push(p.clone());
                vec![]
            };
            out.insert(p, (m.is_dir(), m.len(), m.modified().unwrap(), body));
        }
    }
    out
}

fn fx() -> Fx {
    let d = tempfile::tempdir_in(
        std::env::var_os("NOCTURNE_TEST_TMP").map_or_else(std::env::temp_dir, PathBuf::from),
    )
    .unwrap();
    let meta = Arc::new(FakeMeta::default());
    let e = Engine::new(Arc::new(FakeIndexer::default()), meta.clone());
    let sh = Shared::new(
        Paths::under(&d.path().join("state")),
        ServerConfig::default(),
        Secrets::memory(),
        Registry::new(with(
            Backend::Fake(Arc::new(FakeDownloader::default())),
            e.clone(),
        )),
    )
    .unwrap();
    let mut ps: Vec<Profile> = [MediaKind::Movie, MediaKind::Series]
        .into_iter()
        .map(Profile::standard)
        .collect();
    sh.db.put_all(&mut ps).unwrap();
    let media = d.path().join("media");
    std::fs::create_dir_all(&media).unwrap();
    Fx {
        _d: d,
        sh,
        e,
        meta,
        media,
    }
}

impl Fx {
    fn library(&self, name: &str, kind: MediaKind, monitor_found: bool) -> (u64, PathBuf) {
        let root = self.media.join(name);
        std::fs::create_dir_all(&root).unwrap();
        let id = Engine::save_library(
            &self.sh,
            Library {
                id: 0,
                name: name.into(),
                kind,
                mode: LibraryMode::Existing,
                root: root.clone(),
                folder_template: String::new(),
                file_template: String::new(),
                monitor_found,
            },
        )
        .unwrap();
        (id, root)
    }
    async fn scan(&self, id: u64) -> nocturne_server::scan::ScanSummary {
        self.e.scan_library(&self.sh, id).await.unwrap()
    }
    fn titles(&self) -> Vec<Title> {
        let mut t: Vec<Title> = self.sh.db.all().unwrap();
        t.sort_by(|a, b| a.name.cmp(&b.name));
        t
    }
    fn on_disk(&self, title: u64) -> usize {
        self.units(title)
            .iter()
            .filter(|u| u.file.is_some())
            .count()
    }
    fn units(&self, title: u64) -> Vec<Unit> {
        Engine::units_of(&self.sh, title).unwrap()
    }
    fn unmatched(&self) -> Vec<Unmatched> {
        self.sh.db.all().unwrap()
    }
    fn index_files(&self, lib: u64) -> usize {
        let l =
            nocturne_local::Library::open(nocturne_server::scan::index_dir(&self.sh, lib)).unwrap();
        [
            nocturne_local::Kind::Movie,
            nocturne_local::Kind::Episode,
            nocturne_local::Kind::Unmatched,
        ]
        .into_iter()
        .map(|k| l.items(k).len())
        .sum()
    }
}

/// The provider knows these movies.
fn movies_known(f: &Fx) {
    let mut h = f.meta.hits.lock().unwrap();
    for (n, y) in [("Heat", 1995), ("Alien", 1979), ("Arrival", 2016)] {
        h.insert(n.into(), vec![hit(MediaKind::Movie, n, y)]);
    }
}

fn hit(kind: MediaKind, name: &str, year: u16) -> LookupHit {
    LookupHit {
        kind,
        name: name.into(),
        year: Some(year),
        overview: String::new(),
        ids: Ids::default(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn fansub_folders_become_one_series_and_rescans_change_nothing() {
    let f = fx();
    let (lib, root) = f.library("Anime", MediaKind::Series, true);
    write(
        &root.join("[Breeze] Mushoku Tensei/[Breeze] Mushoku Tensei - S01E03 [1080p].mkv"),
        "a",
    );
    write(&root.join("[Breeze] Mushoku Tensei/[FrixySubs] Mushoku Tensei - S01E01 [BD 1080p HEVC x265 10bit] [ABCD1234].mkv"), "b");
    write(
        &root.join("Mushoku Tensei/Mushoku Tensei - S01E02.mkv"),
        "c",
    );
    // The same episode in both folders: one unit, never flipping between scans.
    write(
        &root.join("Mushoku Tensei/Mushoku Tensei - S01E03.mkv"),
        "dddd",
    );
    write(&root.join("Horimiya/Horimiya - 01 [1080p].mkv"), "e");
    write(
        &root.join("Oshi no Ko/Season 01/[SubsPlease] Oshi no Ko - S01E01 [1080p].mkv"),
        "f",
    );
    let before = snapshot(&f.media);
    let sum = f.scan(lib).await;
    assert_eq!(sum.unmatched, 0, "{:?}", f.unmatched());
    let names: Vec<String> = f.titles().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["Horimiya", "Mushoku Tensei", "Oshi no Ko"]);
    let mt = f
        .titles()
        .into_iter()
        .find(|t| t.name == "Mushoku Tensei")
        .unwrap();
    assert_eq!(f.on_disk(mt.id), 3, "episodes 1, 2 and 3");
    let state = |f: &Fx| {
        f.titles()
            .iter()
            .map(|t| (t.id, f.units(t.id)))
            .collect::<Vec<_>>()
    };
    let first = state(&f);
    f.scan(lib).await;
    f.scan(lib).await;
    assert_eq!(state(&f), first, "a rescan is idempotent");
    assert_eq!(snapshot(&f.media), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn other_spellings_are_tried_and_a_manual_match_is_remembered() {
    let f = fx();
    let (lib, root) = f.library("Anime", MediaKind::Series, true);
    write(&root.join("Overlord IV/Overlord IV - S04E01.mkv"), "a");
    write(
        &root.join("[Breeze] Nothing Here Season 2/[Breeze] Nothing Here - S02E01 [1080p].mkv"),
        "b",
    );
    {
        let mut h = f.meta.hits.lock().unwrap();
        for q in nocturne_local::naming::name_variants("Overlord IV") {
            h.insert(q, vec![]);
        }
        h.insert(
            "Overlord 4".into(),
            vec![hit(MediaKind::Series, "Overlord 4", 2022)],
        );
        for q in nocturne_local::naming::name_variants("Nothing Here") {
            h.insert(q, vec![]);
        }
    }
    f.scan(lib).await;
    let names: Vec<String> = f.titles().into_iter().map(|t| t.name).collect();
    assert_eq!(
        names,
        ["Overlord 4"],
        "found under the spelling with a digit"
    );
    let um = f.unmatched();
    assert_eq!(um.len(), 1);
    assert_eq!(
        um[0].name, "Nothing Here",
        "the cleaned guess, no group tag, no season"
    );

    // By hand; then the files change under the folder and the match stays with it.
    f.e.match_unmatched(
        &f.sh,
        um[0].id,
        hit(MediaKind::Series, "Nothing Here (Hand)", 2020),
    )
    .await
    .unwrap();
    let t = f
        .titles()
        .into_iter()
        .find(|t| t.name == "Nothing Here (Hand)")
        .unwrap();
    assert_eq!(f.on_disk(t.id), 1);
    let dir = root.join("[Breeze] Nothing Here Season 2");
    std::fs::remove_file(dir.join("[Breeze] Nothing Here - S02E01 [1080p].mkv")).unwrap();
    write(&dir.join("Nothing.Here.S02E02.720p.mkv"), "c");
    f.scan(lib).await;
    assert_eq!(f.unmatched().len(), 0);
    assert_eq!(f.titles().len(), 2, "no second title");
    let u = f.units(t.id);
    assert_eq!(u.iter().filter(|u| u.file.is_some()).count(), 1);
    assert!(u.iter().any(|u| u.episode == Some(2) && u.file.is_some()));
}

#[tokio::test(flavor = "multi_thread")]
async fn deleted_files_leave_the_index_and_the_title_counts() {
    let f = fx();
    // Not monitored: a title without files has nothing left to keep it.
    movies_known(&f);
    let (movies, mroot) = f.library("Movies", MediaKind::Movie, false);
    write(&mroot.join("Heat (1995)/Heat (1995).mkv"), "heat");
    write(&mroot.join("Alien (1979)/Alien (1979).mkv"), "alien");
    write(&mroot.join("Arrival (2016)/Arrival (2016).mkv"), "arrival");
    f.scan(movies).await;
    assert_eq!(f.titles().len(), 3);
    assert_eq!(f.index_files(movies), 3);
    std::fs::remove_dir_all(mroot.join("Alien (1979)")).unwrap();
    let sum = f.scan(movies).await;
    assert_eq!((sum.cleared, sum.removed), (1, 1));
    let names: Vec<String> = f.titles().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["Arrival", "Heat"]);
    assert_eq!(f.index_files(movies), 2, "gone from the index");
    assert!(
        f.sh.db
            .all::<Unit>()
            .unwrap()
            .iter()
            .all(|u| names.contains(&f.titles().iter().find(|t| t.id == u.title).unwrap().name))
    );

    // Monitored: the title stays, its episode is missing again.
    let (shows, sroot) = f.library("Shows", MediaKind::Series, true);
    write(&sroot.join("Show A/Season 01/Show A - S01E01.mkv"), "1");
    write(&sroot.join("Show A/Season 01/Show A - S01E02.mkv"), "2");
    write(&sroot.join("Show B/Season 01/Show B - S01E01.mkv"), "3");
    f.scan(shows).await;
    let a = f.titles().into_iter().find(|t| t.name == "Show A").unwrap();
    assert_eq!(f.on_disk(a.id), 2);
    std::fs::remove_file(sroot.join("Show A/Season 01/Show A - S01E02.mkv")).unwrap();
    std::fs::remove_dir_all(sroot.join("Show B")).unwrap();
    let sum = f.scan(shows).await;
    assert_eq!((sum.cleared, sum.removed), (2, 0));
    assert_eq!(f.on_disk(a.id), 1, "one episode left on disk");
    let b = f.titles().into_iter().find(|t| t.name == "Show B").unwrap();
    assert_eq!(f.on_disk(b.id), 0, "monitored: kept, missing");
    assert!(b.monitored);
    // Unmonitoring it and losing the last file of the other: that one goes at the next loss.
    Engine::monitor(&f.sh, a.id, &[], false).unwrap();
    for u in f.units(a.id) {
        Engine::monitor(&f.sh, a.id, &[u.id], false).unwrap();
    }
    std::fs::remove_file(sroot.join("Show A/Season 01/Show A - S01E01.mkv")).unwrap();
    write(&sroot.join("Show C/Season 01/Show C - S01E01.mkv"), "4");
    f.scan(shows).await;
    assert!(
        f.titles().iter().all(|t| t.name != "Show A"),
        "{:?}",
        f.titles()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_is_not_mounted_is_offline_not_pruned() {
    let f = fx();
    movies_known(&f);
    let (lib, root) = f.library("Movies", MediaKind::Movie, false);
    write(&root.join("Heat (1995)/Heat (1995).mkv"), "heat");
    write(&root.join("Alien (1979)/Alien (1979).mkv"), "alien");
    f.scan(lib).await;
    assert_eq!(f.titles().len(), 2);
    assert!(!nocturne_server::scan::is_offline(&f.sh, lib));
    let kept = f.titles();
    let units = f.sh.db.all::<Unit>().unwrap();

    // The mount point is empty (the drive is not mounted).
    std::fs::remove_dir_all(root.join("Heat (1995)")).unwrap();
    std::fs::remove_dir_all(root.join("Alien (1979)")).unwrap();
    assert!(f.e.scan_library(&f.sh, lib).await.is_err());
    assert!(nocturne_server::scan::is_offline(&f.sh, lib));
    assert_eq!(f.titles(), kept);
    assert_eq!(
        f.sh.db.all::<Unit>().unwrap(),
        units,
        "every file record stays"
    );
    assert_eq!(f.index_files(lib), 2);

    // The folder itself is gone.
    std::fs::remove_dir(&root).unwrap();
    assert!(f.e.scan_library(&f.sh, lib).await.is_err());
    assert!(nocturne_server::scan::is_offline(&f.sh, lib));
    assert_eq!(f.titles(), kept);

    // Back: the same files, online again, still the same titles.
    write(&root.join("Heat (1995)/Heat (1995).mkv"), "heat");
    write(&root.join("Alien (1979)/Alien (1979).mkv"), "alien");
    f.scan(lib).await;
    assert!(!nocturne_server::scan::is_offline(&f.sh, lib));
    assert_eq!(f.titles().len(), 2);
    assert_eq!(
        f.titles().iter().map(|t| t.id).collect::<Vec<_>>(),
        kept.iter().map(|t| t.id).collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_change_check_skips_an_unchanged_folder() {
    let f = fx();
    movies_known(&f);
    let (lib, root) = f.library("Movies", MediaKind::Movie, false);
    write(&root.join("Heat (1995)/Heat (1995).mkv"), "heat");
    write(&root.join("Zzyzx Mystery/Zzyzx Mystery.mkv"), "zz");
    f.meta
        .hits
        .lock()
        .unwrap()
        .insert("Zzyzx Mystery".into(), vec![]);
    assert!(
        f.e.needs_scan(&f.sh, lib, false).await.unwrap(),
        "never scanned"
    );
    f.scan(lib).await;
    assert!(!f.e.needs_scan(&f.sh, lib, false).await.unwrap());
    // Asked by the user with a folder unmatched: scanned again (a name or key may have changed).
    assert!(f.e.needs_scan(&f.sh, lib, true).await.unwrap());
    f.sh.db
        .delete::<Unmatched>(&f.unmatched().iter().map(|u| u.id).collect::<Vec<_>>())
        .unwrap();
    assert!(!f.e.needs_scan(&f.sh, lib, true).await.unwrap());
    write(&root.join("Alien (1979)/Alien (1979).mkv"), "alien");
    assert!(f.e.needs_scan(&f.sh, lib, false).await.unwrap());
    f.scan(lib).await;
    assert_eq!(
        f.titles().len(),
        2,
        "Heat and Alien; the mystery folder stays unmatched"
    );

    // An offline library is not scanned every time the timer looks, only when its folder changes (or the user asks).
    std::fs::remove_dir_all(&root).unwrap();
    assert!(f.e.needs_scan(&f.sh, lib, false).await.unwrap());
    assert!(f.e.scan_library(&f.sh, lib).await.is_err());
    assert!(!f.e.needs_scan(&f.sh, lib, false).await.unwrap());
    assert!(f.e.needs_scan(&f.sh, lib, true).await.unwrap());
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_nobody_may_enter_does_not_stop_deleted_files_from_being_pruned() {
    use std::os::unix::fs::PermissionsExt;
    let f = fx();
    movies_known(&f);
    let (lib, root) = f.library("Movies", MediaKind::Movie, false);
    write(&root.join("Heat (1995)/Heat (1995).mkv"), "heat");
    write(&root.join("Alien (1979)/Alien (1979).mkv"), "alien");
    let lost = root.join("lost+found");
    std::fs::create_dir_all(&lost).unwrap();
    std::fs::set_permissions(&lost, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable = std::fs::read_dir(&lost).is_ok();
    f.scan(lib).await;
    std::fs::remove_dir_all(root.join("Alien (1979)")).unwrap();
    let sum = f.scan(lib).await;
    std::fs::set_permissions(&lost, std::fs::Permissions::from_mode(0o755)).unwrap();
    if readable {
        return; // running as root: nothing is unreadable
    }
    assert_eq!(sum.removed, 1);
    let names: Vec<String> = f.titles().into_iter().map(|t| t.name).collect();
    assert_eq!(names, ["Heat"]);
    assert!(
        !f.e.needs_scan(&f.sh, lib, false).await.unwrap(),
        "the fingerprint is stored"
    );
}

fn tvm(name: &str, year: Option<u16>, id: u64) -> LookupHit {
    let mut h = hit(MediaKind::Series, name, 0);
    h.year = year;
    h.ids.tvmaze = Some(id);
    h
}

#[tokio::test(flavor = "multi_thread")]
async fn same_named_shows_bracketed_names_and_numbers_without_a_season() {
    let f = fx();
    let (lib, root) = f.library("Anime", MediaKind::Series, true);
    write(&root.join("Horimiya/Horimiya - E01.mkv"), "a");
    write(&root.join("Horimiya/Horimiya - E02.mkv"), "b");
    write(&root.join("Oshi no Ko/Ep 01.mkv"), "c");
    write(&root.join("Solo Leveling/E01.mkv"), "d");
    {
        let mut h = f.meta.hits.lock().unwrap();
        h.insert(
            "Horimiya".into(),
            vec![
                tvm("Horimiya", Some(2021), 1),
                tvm("Horimiya", Some(2021), 2),
                tvm("Horimiya: The Missing Pieces", Some(2023), 3),
            ],
        );
        h.insert(
            "Oshi no Ko".into(),
            vec![tvm("[Oshi no Ko]", Some(2023), 4)],
        );
        h.insert(
            "Solo Leveling".into(),
            vec![
                tvm("Solo Leveling", None, 5),
                tvm("Solo Leveling", Some(2024), 6),
            ],
        );
    }
    let before = snapshot(&f.media);
    let sum = f.scan(lib).await;
    assert_eq!(sum.unmatched, 0, "{:?}", f.unmatched());
    let by = |n: &str| f.titles().into_iter().find(|t| t.name == n).unwrap();
    let h = by("Horimiya");
    assert_eq!((h.ids.tvmaze, f.on_disk(h.id)), (Some(1), 2));
    assert_eq!(h.candidates.len(), 1);
    assert_eq!(h.candidates[0].ids.tvmaze, Some(2));
    assert_eq!(by("[Oshi no Ko]").ids.tvmaze, Some(4));
    assert_eq!(by("Solo Leveling").ids.tvmaze, Some(6));
    assert_eq!(
        snapshot(&f.media),
        before,
        "media folders are never written"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manual_match_accepts_absolute_numbers_as_season_one() {
    let f = fx();
    let (lib, root) = f.library("Anime", MediaKind::Series, true);
    // The file names differ from the folder's, so the scanner reads no episode from them.
    write(&root.join("Loose Show/Other Name - 01 [1080p].mkv"), "a");
    write(&root.join("Loose Show/Other Name - E02.mkv"), "b");
    f.meta
        .hits
        .lock()
        .unwrap()
        .insert("Loose Show".into(), vec![]);
    f.scan(lib).await;
    let um = f.unmatched();
    assert_eq!(um.len(), 1);
    let before = snapshot(&f.media);
    f.e.match_unmatched(&f.sh, um[0].id, tvm("Loose Show", Some(2020), 7))
        .await
        .unwrap();
    let t = f
        .titles()
        .into_iter()
        .find(|t| t.name == "Loose Show")
        .unwrap();
    assert_eq!(f.on_disk(t.id), 2, "episodes 1 and 2 of season 1");
    assert_eq!(snapshot(&f.media), before);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manual_match_stores_the_picked_hit_for_the_artwork_fetch() {
    let f = fx();
    let (lib, root) = f.library("Anime", MediaKind::Series, true);
    write(&root.join("[Breeze] Mushoku/Mushoku - E01.mkv"), "a");
    f.meta.hits.lock().unwrap().insert("Mushoku".into(), vec![]);
    f.scan(lib).await;
    let um = f.unmatched();
    assert_eq!(um.len(), 1);
    f.e.match_unmatched(&f.sh, um[0].id, tvm("Mushoku Tensei", Some(2021), 42))
        .await
        .unwrap();
    f.e.refresh_art(&f.sh, lib, true).await.unwrap();
    let idx = nocturne_local::Library::open(nocturne_server::scan::index_dir(&f.sh, lib)).unwrap();
    let e = idx
        .online_entry(&nocturne_local::online::show_key("Mushoku Tensei"))
        .expect("an entry under the matched name");
    let c = e.chosen.as_ref().unwrap();
    assert_eq!((c.provider.as_str(), c.id.as_str()), ("tvmaze", "42"));
}

fn imported(paths: Vec<PathBuf>) -> nocturne_core::server::FileRecord {
    nocturne_core::server::FileRecord {
        paths,
        quality: Default::default(),
        revision: 0,
        size: 1,
        release: "imported".into(),
        imported: 1,
        found: false,
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn imported_files_deleted_by_hand_lose_their_record_but_never_while_offline() {
    let f = fx();
    let (lib, root) = f.library("Shows", MediaKind::Series, true);
    write(&root.join("Show A/Season 01/Show A - S01E01.mkv"), "1");
    write(&root.join("Show A/Season 01/Show A - S01E02.mkv"), "2");
    f.scan(lib).await;
    let a = f.titles().into_iter().find(|t| t.name == "Show A").unwrap();
    let keep = root.join("Show A/Season 01/Show A - S01E02.mkv");
    let (gone1, gone2) = (root.join("Show A/gone1.mkv"), root.join("Show A/gone2.mkv"));
    let mut us = f.units(a.id);
    let at = |us: &[Unit], n| {
        us.iter()
            .position(|u| u.season == Some(1) && u.episode == Some(n))
            .unwrap()
    };
    let (i1, i2) = (at(&us, 1), at(&us, 2));
    // Episode 1: an imported file that is gone. Episode 2: an imported unit of two files, one still there.
    us[i1].file = Some(imported(vec![gone1.clone()]));
    us[i2].file = Some(imported(vec![keep.clone(), gone2.clone()]));
    f.sh.db.put_all(&mut us).unwrap();
    // The user deleted episode 1 by hand.
    std::fs::remove_file(root.join("Show A/Season 01/Show A - S01E01.mkv")).unwrap();
    let before = snapshot(&f.media);
    let kept = f.units(a.id);

    // The folder is not mounted (empty): nothing is judged gone, by a scan or by the change check.
    let moved = f.media.join("away");
    std::fs::rename(&root, &moved).unwrap();
    std::fs::create_dir(&root).unwrap();
    assert!(f.e.scan_library(&f.sh, lib).await.is_err());
    assert_eq!(f.e.drop_stale(&f.sh, lib).await.unwrap(), 0);
    assert_eq!(f.units(a.id), kept, "no record changed");
    std::fs::remove_dir(&root).unwrap();
    std::fs::rename(&moved, &root).unwrap();

    let sum = f.scan(lib).await;
    assert_eq!(sum.gone, 1, "{sum:?}");
    let us = f.units(a.id);
    let (e1, e2) = (&us[at(&us, 1)], &us[at(&us, 2)]);
    assert!(e1.file.is_none(), "dropped: the unit is missing again");
    assert_eq!(
        e2.file.as_ref().unwrap().paths,
        [keep],
        "the file that is left stays"
    );
    let log: Vec<String> =
        f.sh.db
            .all::<nocturne_server::activity::ActivityRec>()
            .unwrap()
            .into_iter()
            .map(|a| a.text)
            .collect();
    assert!(
        log.iter()
            .any(|t| t.starts_with("File gone from disk: Show A")),
        "{log:?}"
    );
    assert_eq!(snapshot(&f.media), before, "nothing on disk was touched");
}
