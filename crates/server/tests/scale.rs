//! Scale checks of the library manager on a generated tree of empty files (see `crates/local/tests/support/scale.rs`). `small_server_library_stays_fast` runs in the normal gate with generous bounds; `big_server_library_timings` is the benchmark:
//! `NOCTURNE_TEST_TMP=~/nocturne-ci/scale NOCTURNE_SCALE=full cargo test -p nocturne-server --release --test scale -- --ignored --nocapture` (`tenth` for a tenth of it).
#[path = "../../local/tests/support/scale.rs"]
mod scale;

use nocturne_arr_types::{Ids, MediaKind};
use nocturne_core::server::{Library, LibraryMode, LookupHit, Profile, ServerConfig, Title, Unit};
use nocturne_server::fake::{FakeDownloader, FakeIndexer, FakeMeta, unit};
use nocturne_server::library::{Engine, TitleQuery};
use nocturne_server::module::Registry;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use scale::{Shape, extra_movie, make, peak_rss_mib, timed};
use std::path::PathBuf;
use std::sync::Arc;

struct Fx {
    _d: tempfile::TempDir,
    sh: Shared,
    e: Arc<Engine>,
    meta: Arc<FakeMeta>,
    media: PathBuf,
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

fn library(f: &Fx, name: &str, kind: MediaKind, root: PathBuf) -> u64 {
    Engine::save_library(
        &f.sh,
        Library {
            id: 0,
            name: name.into(),
            kind,
            mode: LibraryMode::Existing,
            root,
            folder_template: String::new(),
            file_template: String::new(),
            monitor_found: true,
        },
    )
    .unwrap()
}

/// What the provider answers: every film by name and year, every show with all its episodes.
fn provider(f: &Fx, s: &Shape) {
    let mut hits = f.meta.hits.lock().unwrap();
    for i in 0..s.movies {
        let n = scale::movie_name(i);
        hits.insert(n.clone(), vec![hit(&n, scale::movie_year(i))]);
    }
    let mut units = f.meta.units.lock().unwrap();
    for i in 0..s.shows {
        let mut v: Vec<Unit> = vec![];
        for sn in 1..=s.seasons as u32 {
            for ep in 1..=s.episodes as u32 {
                v.push(unit(
                    &format!("Chapter {ep}"),
                    Some(sn),
                    Some(ep),
                    "2015-01-01",
                ));
            }
        }
        units.insert(scale::show_name(i), v);
    }
}

fn hit(name: &str, year: u16) -> LookupHit {
    LookupHit {
        kind: MediaKind::Movie,
        name: name.into(),
        year: Some(year),
        overview: String::new(),
        ids: Ids::default(),
    }
}

/// `GET /library/titles` as it was before paging: every title with its unit counts.
fn list_all(f: &Fx) -> usize {
    let mut count: std::collections::HashMap<u64, (usize, usize)> = Default::default();
    for u in f.sh.db.all::<Unit>().unwrap() {
        let c = count.entry(u.title).or_default();
        c.0 += 1;
        c.1 += usize::from(u.file.is_some());
    }
    f.sh.db.all::<Title>().unwrap().len()
}

/// Milliseconds of the steps that must stay linear in the size of the library.
#[derive(Debug)]
struct Steps {
    movies: f64,
    shows: f64,
    rescan: f64,
    list: f64,
    page: f64,
}

fn ms(d: std::time::Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

async fn run(s: Shape, print: bool) -> Steps {
    let f = fx();
    provider(&f, &s);
    let (_, _) = timed(&format!("generate {} files", s.files()), || {
        make(&f.media, &s)
    });
    let movies = library(&f, "Movies", MediaKind::Movie, f.media.join("Movies"));
    let shows = library(&f, "Shows", MediaKind::Series, f.media.join("Shows"));
    let t = std::time::Instant::now();
    let sum = f.e.scan_library(&f.sh, movies).await.unwrap();
    let cold_movies = t.elapsed();
    if print {
        println!(
            "SCALE {:<34} {:>9.1} ms ({} titles added)",
            "cold scan, movies",
            ms(cold_movies),
            sum.titles_added
        );
    }
    assert_eq!((sum.unmatched, sum.titles_added), (0, s.movies));
    let t = std::time::Instant::now();
    let sum = f.e.scan_library(&f.sh, shows).await.unwrap();
    let cold_shows = t.elapsed();
    if print {
        println!(
            "SCALE {:<34} {:>9.1} ms ({} titles added)",
            "cold scan, shows",
            ms(cold_shows),
            sum.titles_added
        );
    }
    assert_eq!(sum.titles_added, s.shows);
    let t = std::time::Instant::now();
    let same = !f.e.needs_scan(&f.sh, movies, false).await.unwrap();
    if print {
        println!(
            "SCALE {:<34} {:>9.1} ms",
            "change check (needs_scan)",
            ms(t.elapsed())
        );
    }
    assert!(same, "nothing changed");
    for i in 0..50 {
        extra_movie(&f.media, i, "x");
    }
    {
        let mut h = f.meta.hits.lock().unwrap();
        for i in 0..50 {
            let n = format!("Added x {i}");
            h.insert(n.clone(), vec![hit(&n, 2000 + (i % 24) as u16)]);
        }
    }
    assert!(f.e.needs_scan(&f.sh, movies, false).await.unwrap());
    let t = std::time::Instant::now();
    let sum = f.e.scan_library(&f.sh, movies).await.unwrap();
    let rescan = t.elapsed();
    if print {
        println!(
            "SCALE {:<34} {:>9.1} ms",
            "rescan, 50 films added",
            ms(rescan)
        );
    }
    assert_eq!(sum.titles_added, 50);
    let (n, _) = timed("titles list (old way: all units)", || list_all(&f));
    assert_eq!(n, s.movies + 50 + s.shows);
    let q = TitleQuery::default();
    let ((total, rows), list) = timed("titles list (all, no paging)", || {
        Engine::title_rows(&f.sh, &q).unwrap()
    });
    assert_eq!((total, rows.len()), (n, n));
    if print {
        let kib = |v: &serde_json::Value| v.to_string().len() / 1024;
        println!(
            "SCALE titles json: all {n} titles {} KiB, a page of 96 {} KiB",
            kib(&serde_json::to_value(&rows).unwrap()),
            kib(&serde_json::to_value(&rows[..96.min(n)]).unwrap())
        );
    }
    let q = TitleQuery {
        sort: Some("name".into()),
        limit: Some(60),
        offset: Some(120.min(n - 60)),
        ..Default::default()
    };
    let ((total, rows), page) = timed("titles page (60, by name)", || {
        Engine::title_rows(&f.sh, &q).unwrap()
    });
    assert_eq!((total, rows.len()), (n, 60));
    let q = TitleQuery {
        q: Some("added x".into()),
        limit: Some(60),
        ..Default::default()
    };
    let ((total, _), _) = timed("titles page (name filter)", || {
        Engine::title_rows(&f.sh, &q).unwrap()
    });
    assert_eq!(total, 50);
    let first =
        f.sh.db
            .all::<Title>()
            .unwrap()
            .into_iter()
            .find(|t| t.kind == MediaKind::Series)
            .unwrap();
    timed("one show's page (detail)", || {
        Engine::detail(&f.sh, first.id).unwrap().unwrap()
    });
    if print {
        println!("SCALE peak RSS {} MiB", peak_rss_mib());
    }
    Steps {
        movies: ms(cold_movies),
        shows: ms(cold_shows),
        rescan: ms(rescan),
        list: ms(list),
        page: ms(page),
    }
}

/// Eight times the titles must cost about eight times, not sixty-four: the library manager's steps are compared at two sizes, so a slow machine does not fail it and a step that reads every title for every folder does.
#[tokio::test(flavor = "multi_thread")]
async fn a_library_eight_times_the_size_costs_about_eight_times() {
    let shape = |n: usize| Shape {
        movies: n * 8,
        shows: n,
        seasons: 3,
        episodes: 4,
    };
    let (a, b) = (run(shape(12), false).await, run(shape(96), false).await);
    let check = |name: &str, a: f64, b: f64| {
        assert!(
            b < 30.0 * a + 150.0,
            "{name}: {a:.1} ms at 96 films and 12 shows but {b:.1} ms at 768 and 96 (more than the size explains)"
        );
    };
    check("cold scan of films", a.movies, b.movies);
    check("cold scan of shows", a.shows, b.shows);
    check("rescan with new films", a.rescan, b.rescan);
    check("titles list", a.list, b.list);
    check("titles page", a.page, b.page);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "benchmark: NOCTURNE_SCALE=full cargo test -p nocturne-server --release --test scale big_server -- --ignored --nocapture"]
async fn big_server_library_timings() {
    run(Shape::from_env(), true).await;
}
