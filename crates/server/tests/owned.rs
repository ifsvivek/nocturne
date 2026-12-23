//! "Mark as already on my device", the wanted-only missing count, the title rescan and the master switch (`[library] auto_search`), through the REST API with the in-memory engines. Media folders are only read.
use nocturne_arr_types::MediaKind;
use nocturne_core::server::{Library, LibraryMode, ServerConfig, Title, Unit};
use nocturne_server::fake::{FakeDownloader, FakeIndexer, FakeMeta};
use nocturne_server::library::Engine;
use nocturne_server::module::Registry;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;

struct T {
    base: String,
    tok: String,
    http: reqwest::Client,
}

impl T {
    async fn call(&self, m: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut rb = self
            .http
            .request(m.parse().unwrap(), format!("{}{path}", self.base))
            .bearer_auth(&self.tok);
        if let Some(b) = body {
            rb = rb.json(&b);
        }
        let r = rb.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
    async fn ok(&self, m: &str, path: &str, body: Option<Value>) -> Value {
        let (c, v) = self.call(m, path, body).await;
        assert_eq!(c, 200, "{m} {path}: {v}");
        v
    }
}

async fn status(t: &T) -> Value {
    t.ok("GET", "/status", None).await
}

fn write(p: &Path, body: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn owned_units_are_not_missing_not_wanted_and_clear_when_a_file_appears() {
    let d = tempfile::tempdir().unwrap();
    let mut cfg = ServerConfig::default();
    cfg.http.port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    cfg.library.enabled = true;
    let meta = Arc::new(FakeMeta::default());
    meta.units.lock().unwrap().insert(
        "Show A".into(),
        (1..=3)
            .map(|n| {
                nocturne_server::fake::unit(&format!("Episode {n}"), Some(1), Some(n), "2020-01-01")
            })
            .collect(),
    );
    let e = Engine::new(Arc::new(FakeIndexer::default()), meta);
    let sh = Shared::new(
        Paths::under(&d.path().join("state")),
        cfg,
        Secrets::memory(),
        Registry::new(with(
            Backend::Fake(Arc::new(FakeDownloader::default())),
            e.clone(),
        )),
    )
    .unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nocturne_server::http::run(sh.clone(), Some(tx)));
    let addr = rx.await.unwrap()[0];
    let http = reqwest::Client::new();
    let base = format!("http://{addr}/api/v1");
    let v: Value = http
        .post(format!("{base}/setup"))
        .json(&json!({"username": "admin", "password": "correct horse", "code": nocturne_server::auth::setup_code(&sh.paths)}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let t = T {
        base,
        tok: v["token"].as_str().unwrap().into(),
        http,
    };

    let root = d.path().join("media/Shows");
    for n in 1..=3 {
        write(
            &root.join(format!("Show A/Season 01/Show A - S01E0{n}.mkv")),
            "x",
        );
    }
    if sh
        .db
        .all::<nocturne_core::server::Profile>()
        .unwrap()
        .is_empty()
    {
        let mut ps =
            [MediaKind::Movie, MediaKind::Series].map(nocturne_core::server::Profile::standard);
        sh.db.put_all(&mut ps).unwrap();
    }
    let lib = Engine::save_library(
        &sh,
        Library {
            id: 0,
            name: "Shows".into(),
            kind: MediaKind::Series,
            mode: LibraryMode::Existing,
            root: root.clone(),
            folder_template: String::new(),
            file_template: String::new(),
            monitor_found: true,
        },
    )
    .unwrap();
    e.scan_library(&sh, lib).await.unwrap();
    let title: Title = sh.db.all::<Title>().unwrap().remove(0);
    let units = |sh: &Shared| Engine::units_of(sh, title.id).unwrap();
    // Episodes that aired: an episode without a date is not "released".
    let mut us = units(&sh);
    for u in &mut us {
        u.air_date = Some("2020-01-01".into());
    }
    sh.db.put_all(&mut us).unwrap();
    let last = root.join("Show A/Season 01/Show A - S01E03.mkv");
    std::fs::remove_file(&last).unwrap();
    e.scan_library(&sh, lib).await.unwrap();
    Engine::count(&sh);
    let st = status(&t).await;
    assert_eq!(
        (st["missing"].as_u64(), st["without_file"].as_u64()),
        (Some(1), Some(1))
    );
    let gone = units(&sh).into_iter().find(|u| u.file.is_none()).unwrap();

    // One unit, through the route.
    let p = format!("/library/titles/{}/units/{}/owned", title.id, gone.id);
    t.ok("PUT", &p, Some(json!({"owned": true}))).await;
    let st = status(&t).await;
    assert_eq!(
        (st["missing"].as_u64(), st["without_file"].as_u64()),
        (Some(0), Some(1))
    );
    assert!(
        units(&sh)
            .iter()
            .any(|u| u.owned_elsewhere && u.file.is_none())
    );
    let rows = t.ok("GET", "/library/titles", None).await;
    assert_eq!(
        (
            rows[0]["units"].as_u64(),
            rows[0]["on_disk"].as_u64(),
            rows[0]["owned"].as_u64()
        ),
        (Some(3), Some(2), Some(1))
    );
    // A unit with a file cannot be flagged, one by one (400) or in bulk (skipped).
    let with_file = units(&sh).into_iter().find(|u| u.file.is_some()).unwrap();
    let (code, _) = t
        .call(
            "PUT",
            &format!("/library/titles/{}/units/{}/owned", title.id, with_file.id),
            Some(json!({"owned": true})),
        )
        .await;
    assert_eq!(code, 400);
    let v = t
        .ok(
            "PUT",
            &format!("/library/titles/{}/owned", title.id),
            Some(json!({"owned": true})),
        )
        .await;
    assert_eq!(v["changed"], 0, "nothing without a file is left to flag");
    // Clear in bulk, flag again by season.
    let v = t
        .ok(
            "PUT",
            &format!("/library/titles/{}/owned", title.id),
            Some(json!({"owned": false})),
        )
        .await;
    assert_eq!(v["changed"], 1);
    assert_eq!(t.ok("GET", "/status", None).await["missing"], 1);
    let v = t
        .ok(
            "PUT",
            &format!("/library/titles/{}/owned", title.id),
            Some(json!({"owned": true, "season": 2})),
        )
        .await;
    assert_eq!(v["changed"], 0, "no unit of season 2");
    let v = t
        .ok(
            "PUT",
            &format!("/library/titles/{}/owned", title.id),
            Some(json!({"owned": true, "season": 1})),
        )
        .await;
    assert_eq!(v["changed"], 1);

    // Search logic: an owned unit is not wanted.
    let p = nocturne_core::server::Profile::standard(MediaKind::Series);
    let u = units(&sh).into_iter().find(|u| u.owned_elsewhere).unwrap();
    assert!(!nocturne_server::decide::wants(&u, &p, "2030-01-01"));
    assert_eq!(e.search(&sh, title.id, vec![]).await.unwrap(), 0);

    // A title that is turned off has no wanted units: still without a file, not missing.
    t.ok(
        "PUT",
        &format!("/library/titles/{}/owned", title.id),
        Some(json!({"owned": false})),
    )
    .await;
    t.ok(
        "PUT",
        &format!("/library/titles/{}/monitor", title.id),
        Some(json!({"monitored": false})),
    )
    .await;
    let st = status(&t).await;
    assert_eq!(
        (st["missing"].as_u64(), st["without_file"].as_u64()),
        (Some(0), Some(1))
    );
    t.ok(
        "PUT",
        &format!("/library/titles/{}/monitor", title.id),
        Some(json!({"monitored": true})),
    )
    .await;
    assert_eq!(status(&t).await["missing"], 1);

    // The file comes back: the flag goes. (Rescan route: forced, returns when queued.)
    t.ok(
        "PUT",
        &format!("/library/titles/{}/owned", title.id),
        Some(json!({"owned": true})),
    )
    .await;
    write(&last, "x");
    t.ok(
        "POST",
        &format!("/library/titles/{}/rescan", title.id),
        None,
    )
    .await;
    for _ in 0..100 {
        if units(&sh).iter().all(|u| u.file.is_some()) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    assert!(
        units(&sh)
            .iter()
            .all(|u| u.file.is_some() && !u.owned_elsewhere),
        "{:?}",
        units(&sh)
    );
    assert!(
        sh.db
            .all::<Unit>()
            .unwrap()
            .iter()
            .all(|u| !u.owned_elsewhere)
    );
    assert_eq!(
        t.call("POST", "/library/titles/999/rescan", None).await.0,
        404
    );

    // Master switch: off, a manual search says so and the jobs do nothing.
    let mut c = sh.cfg();
    c.library.auto_search = false;
    sh.save_cfg(c).unwrap();
    let (code, v) = t
        .call(
            "POST",
            &format!("/library/titles/{}/search", title.id),
            None,
        )
        .await;
    assert_eq!(
        (code, v["error"].as_str().unwrap_or_default()),
        (400, "Downloads are off"),
        "{v}"
    );
    assert!(e.search(&sh, title.id, vec![]).await.is_err());
    e.run_job(&sh, nocturne_core::server::Job::MissingSearch)
        .await
        .unwrap();
    assert_eq!(t.ok("GET", "/status", None).await["auto_search"], false);
}
