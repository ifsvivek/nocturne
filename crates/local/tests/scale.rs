//! Scale checks of the local library on a generated tree of empty files. `small_library_stays_fast` runs in the normal gate with generous bounds; `big_library_timings` is the benchmark:
//! `NOCTURNE_SCALE=full cargo test -p nocturne-local --release --test scale -- --ignored --nocapture` (`tenth` for a tenth of it).
#[path = "support/scale.rs"]
mod scale;

use nocturne_local::{Kind, Library};
use scale::{Shape, extra_movie, make, peak_rss_mib, timed};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Duration};

fn run(shape: Shape, bound: Option<f64>) {
    let t = tempfile::tempdir().unwrap();
    let media = t.path().join("media");
    let data = t.path().join("data");
    let roots: Vec<PathBuf> = vec![media.clone()];
    let (_, d) = timed(&format!("generate {} files", shape.files()), || {
        make(&media, &shape)
    });
    let _ = d;
    let scan = |l: &mut Library| l.scan(&roots, &AtomicBool::new(false), |_| {}).unwrap();

    let mut lib = Library::open(&data).unwrap();
    let (rep, cold) = timed("cold scan", || scan(&mut lib));
    assert_eq!(rep.added, shape.files());
    let size = std::fs::metadata(data.join("index.json")).unwrap().len();
    println!("SCALE index.json {:.1} MiB", size as f64 / 1048576.0);
    let (_, sig) = timed("tree_signature", || nocturne_local::tree_signature(&media));
    let (_, again) = timed("rescan, nothing changed", || {
        let r = scan(&mut lib);
        assert_eq!((r.added, r.updated, r.missing), (0, 0, 0));
    });
    for i in 0..50 {
        extra_movie(&media, i, "x");
    }
    let (_, plus) = timed("rescan, 50 files added", || {
        assert_eq!(scan(&mut lib).added, 50)
    });
    drop(lib);
    let (lib, open) = timed("open index", || Library::open(&data).unwrap());
    let (movies, list) = timed("items(Movie)", || lib.items(Kind::Movie));
    assert_eq!(movies.len(), shape.movies + 50);
    timed("series()", || assert_eq!(lib.series().len(), shape.shows));
    timed("season_rows()", || lib.season_rows());
    timed("search(\"the\")", || lib.search("the"));
    timed("recently_added(30)", || lib.recently_added(30));
    timed("libraries()", || lib.libraries());
    timed("thumb_jobs()", || lib.thumb_jobs());
    timed("episodes(show 0, season 1)", || {
        lib.episodes(&scale::show_name(0), 1)
    });
    println!("SCALE peak RSS {} MiB", peak_rss_mib());
    if let Some(k) = bound {
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        assert!(ms(cold) < 60_000.0 * k, "cold scan {cold:?}");
        assert!(ms(again) < 15_000.0 * k, "rescan without changes {again:?}");
        assert!(ms(plus) < 15_000.0 * k, "rescan with 50 new files {plus:?}");
        assert!(ms(open) < 10_000.0 * k, "open {open:?}");
        assert!(ms(list) < 10_000.0 * k, "list {list:?}");
        assert!(ms(sig) < 5_000.0 * k, "tree signature {sig:?}");
    }
}

/// About 3,000 files with bounds that only a quadratic step or a rewrite per file would break, in a debug build too.
#[test]
fn small_library_stays_fast() {
    run(Shape::SMALL, Some(1.0));
}

#[test]
#[ignore = "benchmark: NOCTURNE_SCALE=full cargo test -p nocturne-local --release --test scale -- --ignored --nocapture"]
fn big_library_timings() {
    run(Shape::from_env(), None);
}
