//! The folder watcher against a temp library, offline and on a fake clock: a season import is ONE scan after the quiet window, unfinished files hold it (up to a minute), a removed folder prunes its title and reports the removal, and a folder that is gone (not mounted) triggers nothing.
use nocturne_arr_types::{Ids, MediaKind};
use nocturne_core::server::{Event, Library, LibraryMode, LookupHit, Profile, ServerConfig, Title};
use nocturne_server::fake::{FakeDownloader, FakeIndexer, FakeMeta};
use nocturne_server::library::Engine;
use nocturne_server::module::Registry;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use nocturne_server::watch::Watcher;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

struct Fx {
    _d: tempfile::TempDir,
    sh: Shared,
    e: Arc<Engine>,
    root: PathBuf,
    lib: u64,
    rx: tokio::sync::broadcast::Receiver<Event>,
}

const MOVIES: [(&str, u16); 4] = [
    ("Heat", 1995),
    ("Alien", 1979),
    ("Arrival", 2016),
    ("Dune", 2021),
];

fn fx() -> Fx {
    let d = tempfile::tempdir_in(
        std::env::var_os("NOCTURNE_TEST_TMP").map_or_else(std::env::temp_dir, PathBuf::from),
    )
    .unwrap();
    let meta = Arc::new(FakeMeta::default());
    for (n, y) in MOVIES {
        meta.hits.lock().unwrap().insert(
            n.into(),
            vec![LookupHit {
                kind: MediaKind::Movie,
                name: n.into(),
                year: Some(y),
                overview: String::new(),
                ids: Ids::default(),
            }],
        );
    }
    let e = Engine::new(Arc::new(FakeIndexer::default()), meta);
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
    let mut ps = vec![Profile::standard(MediaKind::Movie)];
    sh.db.put_all(&mut ps).unwrap();
    let root = d.path().join("movies");
    std::fs::create_dir_all(&root).unwrap();
    let lib = Engine::save_library(
        &sh,
        Library {
            id: 0,
            name: "Movies".into(),
            kind: MediaKind::Movie,
            mode: LibraryMode::Existing,
            root: root.clone(),
            folder_template: String::new(),
            file_template: String::new(),
            monitor_found: false,
        },
    )
    .unwrap();
    let rx = sh.subscribe();
    Fx {
        _d: d,
        sh,
        e,
        root,
        lib,
        rx,
    }
}

/// A finished movie: the file is an hour old, so it does not look like it is still growing.
fn movie(root: &Path, name: &str, year: u16, ext: &str) {
    let f = root
        .join(format!("{name} ({year})"))
        .join(format!("{name} ({year}).{ext}"));
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(&f, "x").unwrap();
    std::fs::File::options()
        .write(true)
        .open(&f)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(3600))
        .unwrap();
}

impl Fx {
    /// `(scan.finished count, library.changed payloads)` since the last call.
    fn events(&mut self) -> (usize, Vec<Value>) {
        let (mut finished, mut changed) = (0, vec![]);
        while let Ok(e) = self.rx.try_recv() {
            if let Event::Module(m) = e
                && m.module == "library"
            {
                match m.kind.as_str() {
                    "scan.finished" => finished += 1,
                    "library.changed" => changed.push(m.data),
                    _ => {}
                }
            }
        }
        (finished, changed)
    }
    fn titles(&self) -> usize {
        self.sh.db.all::<Title>().unwrap().len()
    }
}

fn at(t0: Instant, s: u64) -> Instant {
    t0 + Duration::from_secs(s)
}

#[tokio::test(flavor = "multi_thread")]
async fn an_import_is_one_scan_a_removal_prunes_and_a_missing_folder_triggers_nothing() {
    let mut f = fx();
    movie(&f.root, "Heat", 1995, "mkv");
    f.e.scan_library(&f.sh, f.lib).await.unwrap();
    assert_eq!(f.titles(), 1);
    f.events();

    let (mut w, t0) = (Watcher::default(), Instant::now());
    assert!(
        w.poll(&f.sh, &f.e, t0).await.is_empty(),
        "first sight is the baseline"
    );

    // A "season import": three folders arrive over a few seconds.
    movie(&f.root, "Alien", 1979, "mkv");
    assert!(w.poll(&f.sh, &f.e, at(t0, 1)).await.is_empty());
    movie(&f.root, "Arrival", 2016, "mkv");
    movie(&f.root, "Dune", 2021, "mkv");
    assert!(
        w.poll(&f.sh, &f.e, at(t0, 4)).await.is_empty(),
        "still arriving"
    );
    assert!(
        w.poll(&f.sh, &f.e, at(t0, 6)).await.is_empty(),
        "quiet for only 2 s"
    );
    assert_eq!(f.events().0, 0);
    assert_eq!(
        w.poll(&f.sh, &f.e, at(t0, 10)).await,
        [f.lib],
        "one scan once quiet"
    );
    let (finished, changed) = f.events();
    assert_eq!(finished, 1);
    assert_eq!(changed.len(), 1);
    assert_eq!(
        (changed[0]["added"].as_u64(), changed[0]["removed"].as_u64()),
        (Some(3), Some(0))
    );
    assert_eq!(f.titles(), 4);
    for s in [12, 40, 90] {
        assert!(
            w.poll(&f.sh, &f.e, at(t0, s)).await.is_empty(),
            "nothing changed"
        );
    }
    assert_eq!(f.events().0, 0);

    // A movie folder is removed: its title goes and the removal is reported.
    std::fs::remove_dir_all(f.root.join("Alien (1979)")).unwrap();
    assert!(w.poll(&f.sh, &f.e, at(t0, 100)).await.is_empty());
    assert_eq!(w.poll(&f.sh, &f.e, at(t0, 106)).await, [f.lib]);
    let (finished, changed) = f.events();
    assert_eq!(finished, 1);
    assert_eq!(
        (changed[0]["added"].as_u64(), changed[0]["removed"].as_u64()),
        (Some(0), Some(1))
    );
    assert_eq!(f.titles(), 3, "the title that lost its file is pruned");

    // The folder is gone (unmounted): nothing is scanned, nothing is lost, even long after.
    let away = f.root.with_file_name("movies-away");
    std::fs::rename(&f.root, &away).unwrap();
    for s in [110, 120, 200] {
        assert!(w.poll(&f.sh, &f.e, at(t0, s)).await.is_empty());
    }
    assert_eq!(f.events().0, 0);
    assert_eq!(f.titles(), 3);
}

#[tokio::test(flavor = "multi_thread")]
async fn unfinished_downloads_hold_the_scan_for_at_most_a_minute() {
    let mut f = fx();
    let (mut w, t0) = (Watcher::default(), Instant::now());
    w.poll(&f.sh, &f.e, t0).await;
    movie(&f.root, "Heat", 1995, "mkv.part");
    assert!(w.poll(&f.sh, &f.e, at(t0, 1)).await.is_empty());
    assert!(
        w.poll(&f.sh, &f.e, at(t0, 30)).await.is_empty(),
        "quiet but unfinished"
    );
    assert_eq!(f.events().0, 0);
    assert_eq!(
        w.poll(&f.sh, &f.e, at(t0, 61)).await,
        [f.lib],
        "a minute is the longest wait"
    );
    assert_eq!(f.events().0, 1);
    assert_eq!(f.titles(), 0, "the partial file is not a title");
}
