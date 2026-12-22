//! The desktop app's Request button against a real in-process server: `nocturne_core::server_client::Client` sends the request the app builds from its entry, the server auto-approves it into the library manager , and the app reads its status back and cancels it (a pending request needs a user without auto-approve; the server side of that is in `security.rs`).
use nocturne_core::server::{RequestStatus, ServerConfig};
use nocturne_core::server_client::{Client, Error, Target};
use nocturne_core::server_requests as sr;
use nocturne_core::wishlist::Entry;
use nocturne_server::fake::{FakeDownloader, FakeIndexer, FakeMeta};
use nocturne_server::library::Engine;
use nocturne_server::module::Registry;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

fn entry(tv: bool, tmdb: u64, title: &str, seasons: &[u32]) -> Entry {
    Entry {
        tv,
        tmdb,
        tvdb: tv.then_some(tmdb + 1000),
        title: title.into(),
        year: Some(2026),
        seasons: seasons.to_vec(),
        ..Default::default()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_from_the_app_reaches_the_server_and_its_status_comes_back() {
    let d = tempfile::tempdir().unwrap();
    let mut cfg = ServerConfig::default();
    cfg.http.port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    cfg.library.enabled = true;
    cfg.downloads.enabled = true;
    cfg.requests.enabled = true;
    cfg.downloads.dir = Some(d.path().join("downloads"));
    let sh = Shared::new(
        Paths::under(d.path()),
        cfg,
        Secrets::memory(),
        Registry::new(with(
            Backend::Fake(Arc::new(FakeDownloader::default())),
            Engine::new(
                Arc::new(FakeIndexer::default()),
                Arc::new(FakeMeta::default()),
            ),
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
    let token = v["token"].as_str().unwrap().to_string();
    let c = Client::new(
        &Target::Remote {
            url: format!("http://{addr}"),
            token: Some(token.clone()),
        },
        Duration::from_secs(10),
    )
    .unwrap();

    // Auto-approve with no library folder of that kind: the server's own words come back, nothing is stored.
    let movie = entry(false, 42, "App Movie", &[]);
    let err = c.request(&sr::new_request(&movie)).await.unwrap_err();
    assert!(matches!(err, Error::Status(409, _)), "{err:?}");
    assert!(c.requests().await.unwrap().is_empty());

    for (kind, sub) in [("movie", "movies"), ("series", "shows")] {
        let root = d.path().join("media").join(sub);
        std::fs::create_dir_all(&root).unwrap();
        let r = http
            .post(format!("{base}/library/libraries"))
            .bearer_auth(&token)
            .json(&json!({"name": sub, "kind": kind, "mode": "managed", "root": root, "folder_template": "", "file_template": ""}))
            .send()
            .await
            .unwrap();
        assert!(r.status().is_success());
    }

    // A movie and two seasons of a show, with the ids the app has.
    let id = c.request(&sr::new_request(&movie)).await.unwrap();
    let show = entry(true, 77, "App Show", &[1, 2]);
    let sid = c.request(&sr::new_request(&show)).await.unwrap();
    let list = c.requests().await.unwrap();
    let m = list.iter().find(|r| r.id == id).unwrap();
    assert_eq!(m.status, RequestStatus::Approved);
    assert_eq!(m.ids.tmdb, Some(42));
    assert!(m.title.is_some(), "approved at once: a monitored title");
    let s = list.iter().find(|r| r.id == sid).unwrap();
    assert_eq!(
        (s.seasons.as_slice(), s.ids.tvdb),
        (&[1, 2][..], Some(1077))
    );
    assert_eq!(sr::find(&list, true, 77).map(|r| r.id), Some(sid));
    assert_eq!(sr::badge(m.status).label(), "Approved");
    // What is already there is not offered again.
    assert!(sr::migratable(&[movie.clone(), show.clone()], &list).is_empty());

    // Cancel: gone from the list.
    c.cancel_request(id).await.unwrap();
    assert!(sr::find(&c.requests().await.unwrap(), false, 42).is_none());
}
