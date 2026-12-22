//! The dashboard's poster and backdrop routes: auth, content type, ETag and 304, a missing picture and title, and a sidecar picture that is a symlink out of the library folder.
use nocturne_arr_types::Ids;
use nocturne_core::server::{LookupHit, ServerConfig};
use nocturne_server::fake::{FakeDownloader, FakeIndexer, FakeMeta};
use nocturne_server::library::Engine;
use nocturne_server::module::Registry;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use serde_json::json;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

fn write(p: &Path, body: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

fn hit(name: &str, year: u16) -> LookupHit {
    LookupHit {
        kind: nocturne_arr_types::MediaKind::Movie,
        name: name.into(),
        year: Some(year),
        overview: String::new(),
        ids: Ids::default(),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn posters_are_served_from_the_library_only() {
    let d = tempfile::tempdir().unwrap();
    let movies = d.path().join("Movies");
    write(&movies.join("Heat (1995)/Heat (1995).mkv"), b"heat");
    write(
        &movies.join("Heat (1995)/Heat (1995).nfo"),
        b"<movie><title>Heat</title><year>1995</year><plot>A crew and a cop.</plot><genre>Crime</genre><runtime>170</runtime></movie>",
    );
    write(&movies.join("Heat (1995)/poster.jpg"), b"\xff\xd8jpeg");
    write(&movies.join("Heat (1995)/fanart.jpg"), b"\xff\xd8back");
    write(&movies.join("Alien (1979)/Alien (1979).mkv"), b"alien");
    // A sidecar that points outside the library folder is never served.
    write(&d.path().join("secret.jpg"), b"\xff\xd8secret");
    std::os::unix::fs::symlink(
        d.path().join("secret.jpg"),
        movies.join("Alien (1979)/poster.jpg"),
    )
    .unwrap();
    write(
        &movies.join("Arrival (2016)/Arrival (2016).mkv"),
        b"arrival",
    );

    let meta = Arc::new(FakeMeta::default());
    {
        let mut h = meta.hits.lock().unwrap();
        h.insert("Heat".into(), vec![hit("Heat", 1995)]);
        h.insert("Alien".into(), vec![hit("Alien", 1979)]);
        h.insert("Arrival".into(), vec![hit("Arrival", 2016)]);
    }
    let mut cfg = ServerConfig::default();
    cfg.http.port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    cfg.library.enabled = true;
    let sh = Shared::new(
        Paths::under(&d.path().join("state")),
        cfg,
        Secrets::memory(),
        Registry::new(with(
            Backend::Fake(Arc::new(FakeDownloader::default())),
            Engine::new(Arc::new(FakeIndexer::default()), meta),
        )),
    )
    .unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nocturne_server::http::run(sh.clone(), Some(tx)));
    let base = format!("http://{}/api/v1", rx.await.unwrap()[0]);
    let c = reqwest::Client::new();
    let setup: serde_json::Value = c
        .post(format!("{base}/setup"))
        .json(&json!({"username": "admin", "password": "correct horse", "code": nocturne_server::auth::setup_code(&sh.paths)}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let tok = setup["token"].as_str().unwrap().to_string();
    let get = |p: String, inm: Option<String>| {
        let (c, tok) = (c.clone(), tok.clone());
        async move {
            let mut r = c.get(p).bearer_auth(tok);
            if let Some(t) = inm {
                r = r.header("If-None-Match", t);
            }
            r.send().await.unwrap()
        }
    };
    let r = c
        .post(format!("{base}/library/libraries"))
        .bearer_auth(&tok)
        .json(&json!({"name": "Movies", "kind": "movie", "mode": "existing", "root": movies}))
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    let id_of = |titles: &serde_json::Value, n: &str| {
        titles
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == n)
            .map(|t| t["id"].as_u64().unwrap())
    };
    let mut titles = json!([]);
    for _ in 0..300 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        titles = get(format!("{base}/library/titles"), None)
            .await
            .json()
            .await
            .unwrap();
        if titles.as_array().unwrap().len() == 3 {
            break;
        }
    }
    let heat = id_of(&titles, "Heat").expect("Heat");
    let alien = id_of(&titles, "Alien").expect("Alien");
    let arrival = id_of(&titles, "Arrival").expect("Arrival");

    // Not signed in.
    let r = c
        .get(format!("{base}/library/titles/{heat}/poster"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    let r = get(format!("{base}/library/titles/{heat}/poster"), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "image/jpeg");
    assert!(
        r.headers()["cache-control"]
            .to_str()
            .unwrap()
            .contains("private")
    );
    let etag = r.headers()["etag"].to_str().unwrap().to_string();
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"\xff\xd8jpeg");

    let r = get(format!("{base}/library/titles/{heat}/poster"), Some(etag)).await;
    assert_eq!(r.status(), 304);

    let r = get(format!("{base}/library/titles/{heat}/backdrop"), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.bytes().await.unwrap().as_ref(), b"\xff\xd8back");

    // The title page answer says what the library's index knows, beside the title itself.
    let t: serde_json::Value = get(format!("{base}/library/titles/{heat}"), None)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(t["title"]["name"], "Heat");
    assert_eq!(t["about"]["plot"], "A crew and a cop.");
    assert_eq!(t["about"]["genres"], json!(["Crime"]));
    assert_eq!(t["about"]["runtime_min"], 170);

    // No picture, a symlink out of the folder, no such title.
    for (id, what) in [(arrival, "none"), (alien, "symlink"), (999_999, "unknown")] {
        let r = get(format!("{base}/library/titles/{id}/poster"), None).await;
        assert_eq!(r.status(), 404, "{what}");
    }
}
