//! Library scan end to end, offline: existing movie, show and anime folders become titles with their files recorded as found, an `.nfo` identifies one title without a lookup, a folder nothing matches waits in the unmatched list and is matched by hand, a rescan changes nothing, the media folders are never written, and the in-process gateway lists the files from the server's own index.
use nocturne_arr_types::Ids;
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::server::{LookupHit, ServerConfig};
use nocturne_server::fake::{FakeDownloader, FakeIndexer, FakeMeta};
use nocturne_server::library::Engine;
use nocturne_server::module::Registry;
use nocturne_server::modules::gateway::GatewayCfg;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

async fn call(method: &str, url: &str, token: &str, body: Option<Value>) -> (u16, Value) {
    let mut rb = reqwest::Client::new()
        .request(method.parse().unwrap(), url)
        .bearer_auth(token);
    if let Some(b) = body {
        rb = rb.json(&b);
    }
    let r = rb.send().await.unwrap();
    let code = r.status().as_u16();
    (code, r.json().await.unwrap_or(Value::Null))
}

fn write(p: &Path, body: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

/// Every entry below `root`: kind, size, mtime and content.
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
async fn existing_folders_become_titles_and_the_gateway_serves_them() {
    let d = tempfile::tempdir().unwrap();
    let media = d.path().join("media");
    let (movies, shows, anime) = (
        media.join("Movies"),
        media.join("Shows"),
        media.join("Anime"),
    );
    write(&movies.join("Heat (1995)/Heat (1995).mkv"), "heat");
    write(
        &movies.join("Alien (1979)/Alien (1979) 1080p BluRay.mkv"),
        "alien",
    );
    write(&movies.join("Arrival (2016)/Arrival (2016).mkv"), "arrival");
    write(
        &movies.join("Arrival (2016)/Arrival (2016).nfo"),
        "<movie><title>Arrival</title><year>2016</year><uniqueid type=\"imdb\">tt2543164</uniqueid></movie>",
    );
    write(&movies.join("Zzyzx Mystery/Zzyzx Mystery.mkv"), "zz");
    write(&shows.join("Show A/Season 01/Show A - S01E01.mkv"), "a1");
    write(&shows.join("Show A/Season 01/Show A - S01E02.mkv"), "a2");
    write(&anime.join("Anime B/Season 01/Anime B - S01E01.mkv"), "b1");
    write(&anime.join("Anime B/Season 02/Anime B - S02E03.mkv"), "b23");
    let before = snapshot(&media);

    let meta = Arc::new(FakeMeta::default());
    {
        let mut h = meta.hits.lock().unwrap();
        h.insert("Heat".into(), vec![hit("Heat", 1995), hit("Heat", 1986)]);
        h.insert("Alien".into(), vec![hit("Alien", 1979)]);
        h.insert("Zzyzx Mystery".into(), vec![]);
    }
    let (dl, ix) = (
        Arc::new(FakeDownloader::default()),
        Arc::new(FakeIndexer::default()),
    );
    let mut cfg = ServerConfig::default();
    cfg.http.port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    cfg.library.enabled = true;
    cfg.downloads.enabled = true;
    cfg.downloads.dir = Some(d.path().join("downloads"));
    cfg.set_section(
        "gateway",
        &GatewayCfg {
            gw: GatewaySettings {
                enabled: true,
                port: 0,
                ..Default::default()
            },
            ..Default::default()
        },
    )
    .unwrap();
    let sh = Shared::new(
        Paths::under(&d.path().join("state")),
        cfg,
        Secrets::memory(),
        Registry::new(with(
            Backend::Fake(dl.clone()),
            Engine::new(ix.clone(), meta),
        )),
    )
    .unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nocturne_server::http::run(sh.clone(), Some(tx)));
    let base = format!("http://{}/api/v1", rx.await.unwrap()[0]);
    let (_, v) = call(
        "POST",
        &format!("{base}/setup"),
        "",
        Some(json!({"username": "admin", "password": "correct horse", "code": nocturne_server::auth::setup_code(&sh.paths)})),
    )
    .await;
    let tok = v["token"].as_str().unwrap().to_string();
    let api = |m: &'static str, p: &str, b: Option<Value>| {
        let (url, tok) = (format!("{base}{p}"), tok.clone());
        async move {
            let (code, v) = call(m, &url, &tok, b).await;
            assert!((200..300).contains(&code), "{m} {url}: {code} {v}");
            v
        }
    };

    let mut libs = vec![];
    for (name, kind, root) in [
        ("Movies", "movie", &movies),
        ("Shows", "series", &shows),
        ("Anime", "series", &anime),
    ] {
        let v = api(
            "POST",
            "/library/libraries",
            Some(json!({"name": name, "kind": kind, "mode": "existing", "root": root})),
        )
        .await;
        libs.push(v["id"].as_u64().unwrap());
    }
    // A root equal to, inside or above another library's root is refused: the same files would be two libraries' titles.
    for root in [
        movies.clone(),
        movies.join("sub"),
        movies.parent().unwrap().to_path_buf(),
    ] {
        let (code, v) = call(
            "POST",
            &format!("{base}/library/libraries"),
            &tok,
            Some(json!({"name": "Again", "kind": "movie", "mode": "managed", "root": root})),
        )
        .await;
        assert_eq!(code, 409, "{} {v}", root.display());
        assert!(v["error"].as_str().unwrap().contains("Movies"), "{v}");
    }
    assert!(!movies.join("sub").exists());
    // Adding starts a scan of each; wait until all are done.
    let settled = async || {
        for _ in 0..300 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let jobs = api("GET", "/library/jobs", None).await;
            let busy = jobs
                .as_array()
                .unwrap()
                .iter()
                .any(|j| j["job"] == "library_scan" && j["running"] == true);
            let n = api("GET", "/library/titles", None).await;
            if !busy && n.as_array().unwrap().len() >= 5 {
                return;
            }
        }
        panic!("the scans did not finish");
    };
    settled().await;

    let titles = api("GET", "/library/titles", None).await;
    let mut names: Vec<&str> = titles
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, ["Alien", "Anime B", "Arrival", "Heat", "Show A"]);
    assert!(
        titles
            .as_array()
            .unwrap()
            .iter()
            .all(|t| t["monitored"] == true)
    );
    let by_name = |n: &str| {
        titles
            .as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == n)
            .unwrap()
            .clone()
    };
    assert_eq!(by_name("Heat")["year"], 1995, "the year picked the hit");
    assert_eq!(
        by_name("Arrival")["ids"]["imdb"],
        "tt2543164",
        "from the .nfo"
    );
    let units = async |n: &str| {
        let id = by_name(n)["id"].as_u64().unwrap();
        api("GET", &format!("/library/titles/{id}"), None).await["units"].clone()
    };
    let alien = units("Alien").await;
    assert_eq!(alien[0]["file"]["found"], true);
    assert_eq!(alien[0]["file"]["quality"], "bluray1080");
    let with_file = |u: &Value| -> Vec<(u64, u64)> {
        u.as_array()
            .unwrap()
            .iter()
            .filter(|u| !u["file"].is_null())
            .map(|u| {
                (
                    u["season"].as_u64().unwrap(),
                    u["episode"].as_u64().unwrap(),
                )
            })
            .collect()
    };
    assert_eq!(with_file(&units("Show A").await), [(1, 1), (1, 2)]);
    assert_eq!(with_file(&units("Anime B").await), [(1, 1), (2, 3)]);
    let st = api("GET", "/status", None).await;
    assert_eq!(st["titles"], 5);
    assert_eq!(st["missing"], 8, "6 + 6 episodes, 4 on disk");

    // The folder nothing matched waits for a manual match.
    let um = api("GET", "/library/unmatched", None).await;
    assert_eq!(um.as_array().unwrap().len(), 1, "{um}");
    assert_eq!(um[0]["name"], "Zzyzx Mystery");
    let umid = um[0]["id"].as_u64().unwrap();
    let t = api(
        "POST",
        &format!("/library/unmatched/{umid}/match"),
        Some(json!({"kind": "movie", "name": "Zzyzx", "year": 2006, "overview": "", "ids": {"imdb": "tt0451079"}})),
    )
    .await["id"]
        .as_u64()
        .unwrap();
    let z = api("GET", &format!("/library/titles/{t}"), None).await;
    assert_eq!(z["units"][0]["file"]["found"], true);
    assert_eq!(
        api("GET", "/library/unmatched", None).await,
        json!([]),
        "matched"
    );

    // A rescan finds the same and changes nothing (the manual match sticks: its file is on the title).
    let all = async || {
        let mut out = vec![];
        for t in api("GET", "/library/titles", None)
            .await
            .as_array()
            .unwrap()
        {
            out.push(api("GET", &format!("/library/titles/{}", t["id"]), None).await);
        }
        out
    };
    let first = all().await;
    for id in &libs {
        api("POST", &format!("/library/libraries/{id}/scan"), None).await;
    }
    api("POST", "/library/jobs/library_scan/run", None).await;
    settled().await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    settled().await;
    assert_eq!(all().await, first, "a rescan is idempotent");
    assert_eq!(api("GET", "/library/unmatched", None).await, json!([]));

    // Nothing in the media folders was created, changed or touched.
    assert_eq!(snapshot(&media), before);
    assert!(d.path().join("state").exists());

    // The gateway lists the library files from the server's index.
    let (_, st) = call("GET", &format!("{base}/gateway/status"), &tok, None).await;
    let jf = format!("http://{}", st["listening"][0].as_str().unwrap());
    let key = api("POST", "/gateway/apikeys", Some(json!({"name": "TV"}))).await["key"]
        .as_str()
        .unwrap()
        .to_string();
    let get = async |p: &str| -> Value {
        reqwest::Client::new()
            .get(format!("{jf}{p}"))
            .header("X-Emby-Token", &key)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap()
    };
    let items = get("/Items?Recursive=true&IncludeItemTypes=Movie,Episode").await;
    let mut names: Vec<String> = items["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            format!(
                "{} {}",
                i["Type"].as_str().unwrap(),
                i["Name"].as_str().unwrap()
            )
        })
        .collect();
    names.sort();
    for want in ["Movie Heat", "Movie Alien", "Movie Arrival", "Movie Zzyzx"] {
        assert_eq!(
            names.iter().filter(|n| *n == want).count(),
            1,
            "{want} in {names:?}"
        );
    }
    assert_eq!(
        names.iter().filter(|n| n.starts_with("Episode")).count(),
        4,
        "{names:?}"
    );
    let series = get("/Items?Recursive=true&IncludeItemTypes=Series").await;
    let mut s: Vec<&str> = series["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["Name"].as_str().unwrap())
        .collect();
    s.sort();
    assert_eq!(s, ["Anime B", "Show A"]);
    assert_eq!(snapshot(&media), before, "browsing wrote nothing either");

    // An upgrade of a found file imports next to it and leaves the user's file alone.
    let ixid = api("POST", "/library/indexers", Some(json!({"def": {"id": 0, "name": "Fake", "protocol": "torrent", "url": "http://127.0.0.1:9/torznab", "categories": [], "kinds": ["movie"], "enabled": true, "priority": 1}})))
        .await["id"]
        .as_u64()
        .unwrap();
    ix.set(
        ixid,
        vec![nocturne_server::fake::release(
            ixid,
            "Heat.1995.1080p.BluRay.x264-GRP",
            1500 << 20,
            10,
        )],
    );
    let heat = by_name("Heat")["id"].as_u64().unwrap();
    api(
        "POST",
        &format!("/library/titles/{heat}/search"),
        Some(json!({})),
    )
    .await;
    let mut torrent = None;
    for _ in 0..200 {
        if let Some(t) = dl.ids().first() {
            torrent = Some(t.clone());
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    dl.finish(
        &torrent.expect("the upgrade was grabbed"),
        &[("Heat.1995.1080p.BluRay.x264-GRP.mkv", b"better heat")],
    );
    let new = movies.join("Heat (1995)/Heat (1995) Bluray-1080p.mkv");
    for _ in 0..200 {
        if new.exists() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(std::fs::read(&new).unwrap(), b"better heat");
    let u = api("GET", &format!("/library/titles/{heat}"), None).await["units"][0].clone();
    assert_eq!(u["file"]["found"], false, "{u}");
    let after = snapshot(&media);
    for (p, (dir, size, mtime, body)) in &before {
        if !dir {
            assert_eq!(
                after.get(p),
                Some(&(false, *size, *mtime, body.clone())),
                "{p:?}"
            );
        }
    }
}
