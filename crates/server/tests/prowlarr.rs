//! Prowlarr detection, connection and import against an in-process fake Prowlarr on a loopback port.
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::{Json, Router};
use nocturne_arr_types::{IndexerDef, MediaKind, Protocol};
use nocturne_core::server::ServerConfig;
use nocturne_server::module::Registry;
use nocturne_server::prowlarr::{self, ImportReq};
use nocturne_server::state::{Paths, Secrets, Shared};
use serde_json::{Value, json};

const KEY: &str = "k-prowlarr-secret-1234";

fn authed(h: &HeaderMap) -> bool {
    h.get("x-api-key").and_then(|v| v.to_str().ok()) == Some(KEY)
}

async fn fake(name: &'static str) -> String {
    let guarded = |v: Value| {
        move |h: HeaderMap| async move {
            if authed(&h) {
                Ok(Json(v))
            } else {
                Err(StatusCode::UNAUTHORIZED)
            }
        }
    };
    let cat = |id: u64| json!({"id": id, "name": "c", "subCategories": []});
    let app = Router::new()
        .route("/ping", get(|| async { Json(json!({"status": "OK"})) }))
        .route(
            "/initialize.json",
            get(move || async move { Json(json!({"apiRoot": "/api/v1", "apiKey": KEY, "version": "1.2.3", "instanceName": name})) }),
        )
        .route("/api/v1/system/status", get(guarded(json!({"version": "1.2.3"}))))
        .route(
            "/api/v1/indexer",
            get(guarded(json!([
                {"id": 1, "name": "Films", "protocol": "torrent", "enable": true, "capabilities": {"categories": [cat(2000), cat(5000)]}},
                {"id": 2, "name": "News", "protocol": "usenet", "enable": false, "capabilities": {"categories": [cat(3000)]}},
                {"id": 3, "name": "Games", "protocol": "torrent", "enable": true, "capabilities": {"categories": [cat(4000)]}},
            ]))),
        );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await });
    url
}

fn shared(d: &std::path::Path) -> Shared {
    Shared::new(
        Paths::under(d),
        ServerConfig::default(),
        Secrets::memory(),
        Registry::new(nocturne_server::modules::all()),
    )
    .unwrap()
}

#[tokio::test]
async fn detect_connect_import_sync() {
    let url = fake("Prowlarr").await;
    let found = prowlarr::probe_all(vec![url.clone(), "http://127.0.0.1:1".into()]).await;
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].version.as_deref(), Some("1.2.3"));
    // Another *arr with the same /ping is not Prowlarr.
    let radarr = fake("Radarr").await;
    assert!(prowlarr::probe_all(vec![radarr]).await.is_empty());

    let d = tempfile::tempdir().unwrap();
    let sh = shared(d.path());
    assert!(prowlarr::connect(&sh, &url, "wrong", false).await.is_err());
    assert!(
        prowlarr::list(&sh).await.is_err(),
        "nothing stored after a failed connect"
    );

    let st = prowlarr::connect(&sh, &url, KEY, false).await.unwrap();
    assert!(st.connected);
    assert!(
        !serde_json::to_string(&st).unwrap().contains(KEY),
        "the key is never returned"
    );

    let l = prowlarr::list(&sh).await.unwrap();
    assert_eq!(l.len(), 3);
    assert!(l.iter().all(|e| !e.imported));
    assert_eq!(l[0].kinds, vec![MediaKind::Movie, MediaKind::Series]);
    assert!(!serde_json::to_string(&l).unwrap().contains(KEY));

    // Only what the user picked; Games has no usable category.
    let o = prowlarr::import(
        &sh,
        &ImportReq {
            ids: vec![1, 3],
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(o.added, ["Films"]);
    assert_eq!(o.skipped, ["Games"]);
    let have: Vec<IndexerDef> = sh.db.all().unwrap();
    assert_eq!(have.len(), 1);
    assert_eq!(have[0].url, format!("{url}/1/api"));
    assert_eq!(have[0].protocol, Protocol::Torrent);
    assert_eq!(
        sh.secrets
            .get(&format!("indexer:{}", have[0].id))
            .as_deref(),
        Some(KEY)
    );

    // Importing again skips the duplicate; `all` adds the rest.
    let o = prowlarr::import(
        &sh,
        &ImportReq {
            all: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(o.added, ["News"]);
    assert_eq!(o.skipped, ["Films", "Games"]);
    let news: IndexerDef = sh
        .db
        .all::<IndexerDef>()
        .unwrap()
        .into_iter()
        .find(|d| d.name == "News")
        .unwrap();
    assert_eq!(
        (news.protocol, news.enabled, news.kinds.clone()),
        (Protocol::Usenet, false, vec![MediaKind::Music])
    );

    // Sync disables an imported indexer Prowlarr no longer has, and adds nothing.
    let mut gone = IndexerDef {
        id: 0,
        name: "Old".into(),
        url: format!("{url}/9/api"),
        ..have[0].clone()
    };
    sh.db.put(&mut gone).unwrap();
    let o = prowlarr::import(
        &sh,
        &ImportReq {
            sync: true,
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(
        (o.added.len(), o.disabled.clone()),
        (0, vec!["Old".to_string()])
    );
    assert!(!sh.db.get::<IndexerDef>(gone.id).unwrap().unwrap().enabled);

    // The stored address is probed by detect, and forgetting clears it.
    prowlarr::forget(&sh).unwrap();
    assert!(!prowlarr::status(&sh).await.connected);
    assert!(sh.secrets.get("prowlarr:key").is_none());
}

#[test]
fn only_local_addresses_without_confirmation() {
    for ok in [
        "http://127.0.0.1:9696",
        "http://localhost:9696/",
        "http://prowlarr:9696",
        "https://192.168.1.5",
        "http://10.0.0.2:1/base/",
        "http://[::1]:9696",
        "http://nas.local:9696",
    ] {
        assert!(prowlarr::check_addr(ok, false).is_ok(), "{ok}");
    }
    for bad in [
        "http://example.com",
        "http://8.8.8.8",
        "http://169.254.169.254.nip.io",
        "ftp://127.0.0.1",
        "file:///etc/passwd",
        "http://u:p@127.0.0.1",
        "nonsense",
    ] {
        assert!(prowlarr::check_addr(bad, false).is_err(), "{bad}");
    }
    assert_eq!(
        prowlarr::check_addr("http://example.com:9696/", true).unwrap(),
        "http://example.com:9696"
    );
}
