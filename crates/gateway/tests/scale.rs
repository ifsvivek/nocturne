//! The gateway on a large local library: latency of the calls clients make most, one client and eight at once, and the first call after the library changed.
//! `NOCTURNE_TEST_TMP=~/nocturne-ci/scale-tmp NOCTURNE_SCALE=full cargo test -p nocturne-gateway --release --test scale big_gateway -- --ignored --nocapture` (`tenth` for a tenth of it; `NOCTURNE_SCALE_ROUNDS=n` sets how many passes each client makes, default 5).
//! The ordinary gate runs `a_small_library_is_served_and_changes_show_up`: what the calls answer on a small library and that a rescan, a rename and an override show up in the very next call.
#[path = "../../local/tests/support/scale.rs"]
mod scale;

use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use nocturne_local::{Kind, Library, Override};
use scale::{Shape, movie_name, movie_year, peak_rss_mib, show_name};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const GENRES: [&str; 20] = [
    "Drama",
    "Comedy",
    "Thriller",
    "Action",
    "Horror",
    "Romance",
    "Western",
    "Mystery",
    "Fantasy",
    "Crime",
    "Family",
    "History",
    "War",
    "Music",
    "Sport",
    "Animation",
    "Biography",
    "Adventure",
    "Documentary",
    "Science Fiction",
];

fn write(p: PathBuf, b: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

/// Genres, a studio and cast for every title, so the name lists and filters have something to list.
fn decorate(media: &Path, s: &Shape) {
    for i in 0..s.movies {
        let (n, y) = (movie_name(i), movie_year(i));
        write(
            media.join(format!("Movies/{n} ({y})/movie.nfo")),
            &format!(
                "<movie><title>{n}</title><year>{y}</year><genre>{}</genre><genre>{}</genre><studio>Studio {}</studio><mpaa>PG-13</mpaa>\
                 <actor><name>Actor {}</name></actor><actor><name>Actor {}</name></actor><director>Director {}</director></movie>",
                GENRES[i % 20],
                GENRES[(i / 20) % 20],
                i % 300,
                i % 1500,
                (i * 7 + 1) % 1500,
                i % 200
            ),
        );
    }
    for i in 0..s.shows {
        let n = show_name(i);
        write(
            media.join(format!("Shows/{n}/tvshow.nfo")),
            &format!(
                "<tvshow><title>{n}</title><genre>{}</genre><studio>Network {}</studio><actor><name>Actor {}</name></actor></tvshow>",
                GENRES[i % 20],
                i % 40,
                i % 1500
            ),
        );
    }
}

struct Fx {
    _d: tempfile::TempDir,
    media: PathBuf,
    data: PathBuf,
}

/// The tree, scanned into `local/3` of a fresh data directory, with some progress recorded so that Resume and Next Up have something to list.
fn build(shape: Shape) -> Fx {
    let d = tempfile::tempdir_in(
        std::env::var_os("NOCTURNE_TEST_TMP").map_or_else(std::env::temp_dir, PathBuf::from),
    )
    .unwrap();
    let media = d.path().join("media");
    scale::timed(&format!("generate {} files", shape.files()), || {
        scale::make(&media, &shape);
        decorate(&media, &shape);
    });
    let data = d.path().join("local/3");
    let mut lib = Library::open(&data).unwrap();
    scale::timed("cold scan", || {
        lib.scan(
            std::slice::from_ref(&media),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap()
    });
    for v in lib.items(Kind::Movie).iter().take(60) {
        lib.set_progress(v.id, 600).unwrap();
    }
    for s in lib.series().iter().take(150) {
        for v in lib.episodes(&s.show, 1).iter().take(2) {
            lib.set_played(v.id, true).unwrap();
        }
    }
    Fx { _d: d, media, data }
}

struct Gw {
    base: String,
    token: String,
    http: reqwest::Client,
    st: State,
    _t: tempfile::TempDir,
}

async fn start(fx: &Fx) -> Gw {
    let t = tempfile::tempdir().unwrap();
    let paths = Paths {
        data: t.path().join("gateway"),
        runtime: None,
        settings: None,
        sources: None,
    };
    let cfg = Config {
        gw: GatewaySettings {
            port: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    let st = State::open_with(paths, cfg, Default::default()).unwrap();
    st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![fx.media.clone()],
            index: Some(fx.data.clone()),
        },
        state: UpState::Ready,
    }]);
    let pw = st.users.take_unseen().unwrap();
    tokio::spawn(server::run(st.clone()));
    let a = tokio::time::timeout(Duration::from_secs(5), st.wait_listening())
        .await
        .unwrap();
    let base = format!("http://127.0.0.1:{}", a[0].port());
    let http = reqwest::Client::new();
    let auth: Value = http
        .post(format!("{base}/Users/AuthenticateByName"))
        .header(
            "Authorization",
            r#"MediaBrowser Client="T", Device="T", DeviceId="t1", Version="1""#,
        )
        .json(&json!({"Username": "nocturne", "Pw": pw}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = auth["AccessToken"].as_str().unwrap().into();
    Gw {
        base,
        token,
        http,
        st,
        _t: t,
    }
}

impl Gw {
    async fn raw(&self, p: &str) -> (u16, Vec<u8>) {
        let r = self
            .http
            .get(format!("{}{p}", self.base))
            .header(
                "Authorization",
                format!(r#"MediaBrowser Token="{}""#, self.token),
            )
            .send()
            .await
            .unwrap();
        let s = r.status().as_u16();
        (s, r.bytes().await.unwrap().to_vec())
    }

    async fn get(&self, p: &str) -> Value {
        let (s, b) = self.raw(p).await;
        assert_eq!(s, 200, "{p}");
        serde_json::from_slice(&b).unwrap()
    }

    async fn post(&self, p: &str) -> u16 {
        self.http
            .post(format!("{}{p}", self.base))
            .header(
                "Authorization",
                format!(r#"MediaBrowser Token="{}""#, self.token),
            )
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }

    async fn items(&self, p: &str, key: &str) -> Vec<Value> {
        let v = self.get(p).await;
        v.get(key).unwrap_or(&v).as_array().unwrap().clone()
    }

    async fn names(&self, q: &str) -> Vec<String> {
        self.get(&format!("/Items?Recursive=true&SortBy=SortName&{q}"))
            .await["Items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["Name"].as_str().unwrap().to_string())
            .collect()
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn pct(v: &mut [Duration], p: f64) -> f64 {
    v.sort();
    ms(v[((v.len() as f64 * p) as usize).min(v.len() - 1)])
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore = "benchmark: see the header of this file"]
async fn big_gateway_timings() {
    let shape = Shape::from_env();
    let fx = build(shape);
    {
        // Where a search spends its time: the kept text of the titles, then each part of a hint.
        let lib = Library::open(&fx.data).unwrap();
        scale::timed("first question (builds the titles)", || {
            lib.has_kind(Kind::Movie)
        });
        scale::timed("search_n silent, 80 hits", || lib.search_n("silent", 80));
        scale::timed("search_n zzz, no hit", || lib.search_n("zzz", 80));
    }
    let g = Arc::new(start(&fx).await);
    let sid = g
        .get("/Items?IncludeItemTypes=Series&Recursive=true&Limit=1")
        .await["Items"][0]["Id"]
        .as_str()
        .unwrap()
        .to_string();
    let mid = g
        .get("/Items?IncludeItemTypes=Movie&Recursive=true&Limit=1")
        .await["Items"][0]["Id"]
        .as_str()
        .unwrap()
        .to_string();
    let movies = "/Items?IncludeItemTypes=Movie&Recursive=true&SortBy=SortName&Limit=100";
    let calls: Vec<(String, String)> = vec![
        ("items movies page 1".into(), movies.into()),
        ("items movies page 40".into(), format!("{movies}&StartIndex=4000")),
        (
            "items movies by year desc".into(),
            "/Items?IncludeItemTypes=Movie&Recursive=true&SortBy=ProductionYear&SortOrder=Descending&Limit=100".into(),
        ),
        (
            "items movies genre filter".into(),
            "/Items?IncludeItemTypes=Movie&Recursive=true&Genres=Drama&SortBy=SortName&Limit=100".into(),
        ),
        (
            "items series page 1".into(),
            "/Items?IncludeItemTypes=Series&Recursive=true&SortBy=SortName&Limit=100".into(),
        ),
        ("seasons".into(), format!("/Shows/{sid}/Seasons")),
        ("episodes".into(), format!("/Shows/{sid}/Episodes")),
        ("latest".into(), "/Items/Latest?Limit=20".into()),
        ("genres".into(), "/Genres".into()),
        ("persons".into(), "/Persons?Limit=100".into()),
        ("studios".into(), "/Studios".into()),
        ("years".into(), "/Years".into()),
        ("filters".into(), "/Items/Filters?IncludeItemTypes=Movie".into()),
        ("resume".into(), "/UserItems/Resume?Limit=12".into()),
        ("next up".into(), "/Shows/NextUp?Limit=20".into()),
        ("search hints".into(), "/Search/Hints?SearchTerm=silent&Limit=20".into()),
        ("image movie (placeholder)".into(), format!("/Items/{mid}/Images/Primary")),
        ("image series (placeholder)".into(), format!("/Items/{sid}/Images/Primary")),
    ];
    let rounds: usize = std::env::var("NOCTURNE_SCALE_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5);
    // The first pass makes the ids and fills what the gateway keeps; the ids it knows must not grow with the second.
    for (n, p) in &calls {
        let t = Instant::now();
        let (s, b) = g.raw(p).await;
        println!(
            "SCALE first {n:<30} {:>9.1} ms  {s}  {} bytes",
            ms(t.elapsed()),
            b.len()
        );
    }
    for p in [
        "/Search/Hints?SearchTerm=silent&Limit=1",
        "/Search/Hints?SearchTerm=silent&Limit=5",
        "/Search/Hints?SearchTerm=silent&Limit=20",
        "/Search/Hints?SearchTerm=neon+river&Limit=20",
        "/Search/Hints?SearchTerm=zzz&Limit=20",
    ] {
        for _ in 0..2 {
            let t = Instant::now();
            g.raw(p).await;
            println!("SCALE {p:<48} {:>9.1} ms", ms(t.elapsed()));
        }
    }
    let ids1 = g.st.ids.len();
    let run = |clients: usize| {
        let (g, calls) = (g.clone(), calls.clone());
        async move {
            let got: Arc<Mutex<BTreeMap<String, Vec<Duration>>>> = Default::default();
            let wall = Instant::now();
            let mut tasks = vec![];
            for c in 0..clients {
                let (g, calls, got) = (g.clone(), calls.clone(), got.clone());
                tasks.push(tokio::spawn(async move {
                    for r in 0..rounds {
                        for i in 0..calls.len() {
                            // Every client starts at a different call, so the calls overlap.
                            let (n, p) = &calls[(i + c * 3 + r) % calls.len()];
                            let t = Instant::now();
                            let (s, _) = g.raw(p).await;
                            assert!(s == 200, "{p}: {s}");
                            got.lock()
                                .unwrap()
                                .entry(n.clone())
                                .or_default()
                                .push(t.elapsed());
                            // The gateway answers a client address at most 100 calls a second (`limits.rs`): eight clients stay under it.
                            tokio::time::sleep(Duration::from_millis(110)).await;
                        }
                    }
                }));
            }
            for t in tasks {
                t.await.unwrap();
            }
            (got, wall.elapsed())
        }
    };
    for clients in [1, 8] {
        let (got, wall) = run(clients).await;
        println!(
            "SCALE --- {clients} client(s), {rounds} rounds, {:.1} s wall",
            wall.as_secs_f64()
        );
        for (n, v) in got.lock().unwrap().iter_mut() {
            println!(
                "SCALE {clients}c {n:<30} p50 {:>8.1} ms  p95 {:>8.1} ms  ({} calls)",
                pct(v, 0.5),
                pct(v, 0.95),
                v.len()
            );
        }
    }
    println!(
        "SCALE ids after first pass {ids1}, after the rest {}",
        g.st.ids.len()
    );

    // The first call after a rescan: 50 films added by another process, the index file changes, the gateway reopens it.
    for i in 0..50 {
        scale::extra_movie(&fx.media, i, "y");
    }
    let mut lib = Library::open(&fx.data).unwrap();
    lib.scan(
        std::slice::from_ref(&fx.media),
        &AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    drop(lib);
    for (n, p) in calls.iter().take(5) {
        let t = Instant::now();
        g.raw(p).await;
        println!(
            "SCALE after rescan, first {n:<30} {:>9.1} ms",
            ms(t.elapsed())
        );
        let t = Instant::now();
        g.raw(p).await;
        println!(
            "SCALE after rescan, second {n:<29} {:>9.1} ms",
            ms(t.elapsed())
        );
    }
    println!("SCALE peak RSS {} MiB", peak_rss_mib());
}

/// A small library through the gateway: lists, and that what changes on disk or in the overrides is in the next answer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_small_library_is_served_and_changes_show_up() {
    let s = Shape {
        movies: 40,
        shows: 6,
        seasons: 2,
        episodes: 3,
    };
    let fx = build(s);
    let g = start(&fx).await;
    let q = "IncludeItemTypes=Movie&SortBy=SortName";
    let before = g.names(q).await;
    assert_eq!(before.len(), 40);
    assert_eq!(g.names("IncludeItemTypes=Series").await.len(), 6);
    let again = g.names(q).await;
    assert_eq!(before, again, "the same question, the same answer");

    // Search stops at its limit, with the same first hits as a longer one.
    let name = |v: &Vec<Value>| {
        v.iter()
            .map(|d| d["Name"].as_str().unwrap().to_string())
            .collect::<Vec<_>>()
    };
    let long = name(
        &g.items("/Search/Hints?SearchTerm=e&Limit=100", "SearchHints")
            .await,
    );
    let short = name(
        &g.items("/Search/Hints?SearchTerm=e&Limit=5", "SearchHints")
            .await,
    );
    assert_eq!(short.len(), 5);
    assert_eq!(short, long[..5]);

    // What was started is listed, what was watched moves the shows on, with the next call.
    assert_eq!(
        g.items("/UserItems/Resume?Limit=100", "Items").await.len(),
        40
    );
    let next = g.items("/Shows/NextUp", "Items").await;
    assert_eq!(next.len(), 6);
    assert!(
        next.iter()
            .all(|e| e["ParentIndexNumber"] == 1 && e["IndexNumber"] == 3)
    );
    let show = next[0]["SeriesId"].as_str().unwrap();
    let ep = next[0]["Id"].as_str().unwrap();
    assert_eq!(g.post(&format!("/UserPlayedItems/{ep}")).await, 200);
    let next = g.items("/Shows/NextUp", "Items").await;
    let mine = next.iter().find(|e| e["SeriesId"] == show).unwrap();
    assert_eq!(
        (&mine["ParentIndexNumber"], &mine["IndexNumber"]),
        (&json!(2), &json!(1))
    );
    assert_eq!(next.len(), 6);

    // Files added.
    for i in 0..3 {
        scale::extra_movie(&fx.media, i, "n");
    }
    let rescan = |fx: &Fx| {
        let mut lib = Library::open(&fx.data).unwrap();
        lib.scan(
            std::slice::from_ref(&fx.media),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
    };
    // The gateway notices a changed index by its modification time: leave a tick between the writes.
    tokio::time::sleep(Duration::from_millis(1100)).await;
    rescan(&fx);
    let added = g.names(q).await;
    assert_eq!(added.len(), 43);
    assert!(added.iter().any(|n| n.starts_with("Added n")));

    // A file renamed (its content stays, so the scan sees a move) and one removed.
    let victim = movie_name(0);
    let y = movie_year(0);
    let dir = fx.media.join(format!("Movies/{victim} ({y})"));
    let file = dir.join(format!("{victim} ({y}) 1080p BluRay.mkv"));
    std::fs::write(&file, b"distinct content of the renamed film").unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    rescan(&fx);
    let new_dir = fx.media.join("Movies/Renamed Film (1999)");
    std::fs::create_dir_all(&new_dir).unwrap();
    std::fs::rename(&file, new_dir.join("Renamed Film (1999).mkv")).unwrap();
    // A second film is removed outright.
    let gone = (movie_name(1), movie_year(1));
    std::fs::remove_dir_all(fx.media.join(format!("Movies/{} ({})", gone.0, gone.1))).unwrap();
    tokio::time::sleep(Duration::from_millis(1100)).await;
    rescan(&fx);
    let renamed = g.names(q).await;
    assert!(renamed.iter().any(|n| n == "Renamed Film"), "{renamed:?}");
    assert!(
        !renamed.iter().any(|n| *n == victim || *n == gone.0),
        "{renamed:?}"
    );
    assert_eq!(renamed.len(), 42);

    // An override applies with the next answer.
    let mut lib = Library::open(&fx.data).unwrap();
    let id = lib
        .items(Kind::Movie)
        .into_iter()
        .find(|v| v.title == "Renamed Film")
        .unwrap()
        .id;
    tokio::time::sleep(Duration::from_millis(1100)).await;
    lib.set_override(
        id,
        Override {
            title: Some("Edited By Hand".into()),
            ..Default::default()
        },
    )
    .unwrap();
    drop(lib);
    let edited = g.names(q).await;
    assert!(edited.iter().any(|n| n == "Edited By Hand"), "{edited:?}");
    assert!(!edited.iter().any(|n| n == "Renamed Film"));
}
