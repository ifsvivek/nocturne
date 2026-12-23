//! Scale checks of the local library on a generated tree of empty files. `a_library_four_times_the_size_costs_about_four_times` runs in the normal gate: it compares two sizes, so only a step that grows faster than the library (a walk through all shows for every episode, a rewrite per file) fails it, whatever the speed of the machine. `big_library_timings` is the benchmark:
//! `NOCTURNE_SCALE=full cargo test -p nocturne-local --release --test scale big_library -- --ignored --nocapture` (`tenth` for a tenth of it).
#[path = "support/scale.rs"]
mod scale;

use nocturne_local::{Kind, Library};
use scale::{Shape, extra_movie, make, peak_rss_mib, timed};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Duration};

/// Milliseconds of the steps that must stay linear in the size of the library.
#[derive(Debug)]
struct Steps {
    cold: f64,
    rescan: f64,
    items: f64,
    series: f64,
    thumbs: f64,
    episodes: f64,
    /// The first question after opening: what the kept answers are made from.
    build: f64,
    search: f64,
}

fn timed_ms<T>(f: impl FnOnce() -> T) -> f64 {
    let t = std::time::Instant::now();
    std::hint::black_box(f());
    ms(t.elapsed())
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The fastest of three runs: noise only adds time.
fn best<T>(mut f: impl FnMut() -> T) -> f64 {
    (0..3)
        .map(|_| {
            let t = std::time::Instant::now();
            std::hint::black_box(f());
            ms(t.elapsed())
        })
        .fold(f64::MAX, f64::min)
}

fn run(shape: Shape, print: bool) -> Steps {
    let t = tempfile::tempdir().unwrap();
    let media = t.path().join("media");
    let data = t.path().join("data");
    let roots: Vec<PathBuf> = vec![media.clone()];
    let step = |label: &str, f: &mut dyn FnMut()| {
        if print {
            timed(label, f).1
        } else {
            let t = std::time::Instant::now();
            f();
            t.elapsed()
        }
    };
    step(&format!("generate {} files", shape.files()), &mut || {
        make(&media, &shape)
    });
    let scan = |l: &mut Library| l.scan(&roots, &AtomicBool::new(false), |_| {}).unwrap();

    let mut lib = Library::open(&data).unwrap();
    let cold = step("cold scan", &mut || {
        assert_eq!(scan(&mut lib).added, shape.files())
    });
    let size = std::fs::metadata(data.join("index.json")).unwrap().len();
    if print {
        println!("SCALE index.json {:.1} MiB", size as f64 / 1048576.0);
        timed("write index (compact)", || lib.write_index().unwrap());
        timed("tree_signature", || nocturne_local::tree_signature(&media));
    }
    let rescan = step("rescan, nothing changed", &mut || {
        let r = scan(&mut lib);
        assert_eq!((r.added, r.updated, r.missing, r.changed), (0, 0, 0, false));
    });
    for i in 0..50 {
        extra_movie(&media, i, "x");
    }
    step("rescan, 50 files added", &mut || {
        assert_eq!(scan(&mut lib).added, 50)
    });
    drop(lib);
    let mut lib = None;
    step("open index", &mut || {
        lib = Some(Library::open(&data).unwrap())
    });
    let lib = lib.unwrap();
    let build = timed_ms(|| lib.has_kind(Kind::Movie));
    assert_eq!(lib.items(Kind::Movie).len(), shape.movies + 50);
    assert_eq!(lib.series().len(), shape.shows);
    if print {
        timed(
            "episodes(show, season), first call (builds the map)",
            || lib.episodes(&scale::show_name(1), 1),
        );
    }
    let steps = Steps {
        cold: ms(cold),
        rescan: ms(rescan),
        items: best(|| lib.items(Kind::Movie)),
        series: best(|| lib.series()),
        thumbs: best(|| lib.thumb_jobs()),
        episodes: best(|| lib.episodes(&scale::show_name(0), 1)),
        build,
        search: best(|| lib.search_n("the", 20)),
    };
    if print {
        println!("SCALE {steps:#?}");
        timed("season_rows()", || lib.season_rows());
        timed("search(\"the\")", || lib.search("the"));
        timed("recently_added(30)", || lib.recently_added(30));
        timed("libraries()", || lib.libraries());
        println!("SCALE peak RSS {} MiB", peak_rss_mib());
    }
    steps
}

/// Many shows of few episodes: the shape in which a lookup through all shows per episode shows up soonest.
fn shape(shows: usize) -> Shape {
    Shape {
        movies: shows * 2,
        shows,
        seasons: 1,
        episodes: 3,
    }
}

#[test]
fn a_library_eight_times_the_size_costs_about_eight_times() {
    let (a, b) = (run(shape(150), false), run(shape(1200), false));
    // Eight times the files: linear is 8, quadratic 64. 25 leaves room for noise and for the log factor of sorting; the extra 40 ms for the steps that take a millisecond or two.
    let check = |name: &str, a: f64, b: f64| {
        assert!(
            b < 25.0 * a + 40.0,
            "{name}: {a:.1} ms at 750 files but {b:.1} ms at 6,000 (more than the size explains)"
        );
    };
    check("cold scan", a.cold, b.cold);
    check("rescan", a.rescan, b.rescan);
    check("items", a.items, b.items);
    check("series", a.series, b.series);
    check("thumb_jobs", a.thumbs, b.thumbs);
    check("episodes", a.episodes, b.episodes);
    check("first question", a.build, b.build);
    check("search", a.search, b.search);
}

#[test]
#[ignore = "benchmark: NOCTURNE_SCALE=full cargo test -p nocturne-local --release --test scale big_library -- --ignored --nocapture"]
fn big_library_timings() {
    run(Shape::from_env(), true);
}
