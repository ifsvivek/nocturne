//! Subtitles from OpenSubtitles with the user's own key, against a mock on loopback (no network, no real key): the key is write-only, Jellyfin apps search and download through the gateway, files go to the server's data folder and never into a media folder, and the `download_missing_subtitles` job is off by default, polite and capped.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::online::Endpoints;
use nocturne_core::server::ServerConfig;
use nocturne_server::fake::{FakeDownloader, FakeIndexer, FakeMeta};
use nocturne_server::library::Engine;
use nocturne_server::module::Registry;
use nocturne_server::modules::gateway::GatewayCfg;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use nocturne_server::subs::Subs;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SRT: &str = "1\n00:00:01,000 --> 00:00:02,000\nHello\n";

/// A tiny OpenSubtitles: `/os/subtitles`, `/os/login`, `/os/download`, `/dl/<id>.srt`. Every request (head only) is logged.
async fn mock() -> (String, Arc<Mutex<Vec<String>>>) {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    let log: Arc<Mutex<Vec<String>>> = Arc::default();
    let (b2, l2) = (base.clone(), log.clone());
    tokio::spawn(async move {
        loop {
            let Ok((mut s, _)) = l.accept().await else {
                return;
            };
            let (base, log) = (b2.clone(), l2.clone());
            tokio::spawn(async move {
                let mut buf = vec![];
                let mut chunk = [0u8; 4096];
                let head_end = loop {
                    let n = s.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        return;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                    if let Some(p) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break p + 4;
                    }
                };
                let head = String::from_utf8_lossy(&buf[..head_end]).to_string();
                let len = head
                    .lines()
                    .find_map(|l| {
                        l.to_ascii_lowercase()
                            .strip_prefix("content-length:")
                            .map(|v| v.trim().parse::<usize>().unwrap_or(0))
                    })
                    .unwrap_or(0);
                while buf.len() < head_end + len {
                    let n = s.read(&mut chunk).await.unwrap_or(0);
                    if n == 0 {
                        break;
                    }
                    buf.extend_from_slice(&chunk[..n]);
                }
                log.lock().unwrap().push(head.clone());
                let line = head.lines().next().unwrap_or("").to_string();
                let key_ok = head.to_ascii_lowercase().contains("api-key: key123");
                let (code, body) = if line.starts_with("GET /dl/") {
                    (200, SRT.to_string())
                } else if !key_ok {
                    (401, "{}".into())
                } else if line.starts_with("GET /os/subtitles") {
                    // The file id follows the title, so every title has its own file.
                    let id = if line.contains("query=Heat") {
                        100
                    } else if line.contains("query=Alien") {
                        200
                    } else {
                        300
                    };
                    (200, json!({"data": [{"id": "1", "attributes": {"language": "en", "ratings": 7.0, "download_count": 9, "release": "Rel", "files": [{"file_id": id, "file_name": "x.srt"}]}}]}).to_string())
                } else if line.starts_with("POST /os/login") {
                    (200, json!({"token": "JWT"}).to_string())
                } else if line.starts_with("POST /os/download") {
                    let body = String::from_utf8_lossy(&buf[head_end..]).to_string();
                    let id: u64 = serde_json::from_str::<Value>(&body)
                        .ok()
                        .and_then(|v| v["file_id"].as_u64())
                        .unwrap_or(0);
                    (
                        200,
                        json!({"link": format!("{base}/dl/{id}.srt"), "file_name": "x.srt"})
                            .to_string(),
                    )
                } else {
                    (404, "{}".into())
                };
                let r = format!(
                    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = s.write_all(r.as_bytes()).await;
            });
        }
    });
    (base, log)
}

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

fn tree(root: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                todo.push(p.clone());
            }
            out.push(p);
        }
    }
    out.sort();
    out
}

struct Rig {
    _d: tempfile::TempDir,
    base: String,
    tok: String,
    sh: Shared,
    media: PathBuf,
    log: Arc<Mutex<Vec<String>>>,
    jf: String,
    key: String,
}

async fn start(auto: bool, per_day: u32) -> Rig {
    let d = tempfile::tempdir().unwrap();
    let media = d.path().join("media/Movies");
    for m in ["Heat (1995)", "Alien (1979)", "Arrival (2016)"] {
        std::fs::create_dir_all(media.join(m)).unwrap();
        std::fs::write(media.join(m).join(format!("{m}.mkv")), m).unwrap();
    }
    let mut cfg = ServerConfig::default();
    cfg.http.port = std::net::TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    cfg.library.enabled = true;
    cfg.library.auto_subtitles = auto;
    cfg.library.subtitles_per_day = per_day;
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
            Backend::Fake(Arc::new(FakeDownloader::default())),
            Engine::new(
                Arc::new(FakeIndexer::default()),
                Arc::new(FakeMeta::default()),
            ),
        )),
    )
    .unwrap();
    let (log_base, log) = mock().await;
    sh.ext::<Subs>().set_endpoints(
        Endpoints {
            subs: format!("{log_base}/os"),
            ..Default::default()
        },
        0.0,
        Duration::ZERO,
    );
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nocturne_server::http::run(sh.clone(), Some(tx)));
    let base = format!("http://{}/api/v1", rx.await.unwrap()[0]);
    let (_, v) = call("POST", &format!("{base}/setup"), "", Some(json!({"username": "admin", "password": "correct horse", "code": nocturne_server::auth::setup_code(&sh.paths)}))).await;
    let tok = v["token"].as_str().unwrap().to_string();
    let (c, v) = call(
        "POST",
        &format!("{base}/library/libraries"),
        &tok,
        Some(json!({"name": "Movies", "kind": "movie", "mode": "existing", "root": media})),
    )
    .await;
    assert_eq!(c, 200, "{v}");
    for _ in 0..300 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (_, j) = call("GET", &format!("{base}/library/jobs"), &tok, None).await;
        let scan = j
            .as_array()
            .unwrap()
            .iter()
            .find(|j| j["job"] == "library_scan")
            .unwrap();
        if scan["running"] == false && !scan["last_run"].is_null() {
            break;
        }
    }
    let (_, st) = call("GET", &format!("{base}/gateway/status"), &tok, None).await;
    let jf = format!("http://{}", st["listening"][0].as_str().unwrap());
    let (_, k) = call(
        "POST",
        &format!("{base}/gateway/apikeys"),
        &tok,
        Some(json!({"name": "TV"})),
    )
    .await;
    let key = k["key"].as_str().unwrap().to_string();
    Rig {
        _d: d,
        base,
        tok,
        sh,
        media: media.parent().unwrap().to_path_buf(),
        log,
        jf,
        key,
    }
}

impl Rig {
    async fn api(&self, m: &str, p: &str, b: Option<Value>) -> (u16, Value) {
        call(m, &format!("{}{p}", self.base), &self.tok, b).await
    }
    async fn jf(&self, m: &str, p: &str) -> (u16, Value) {
        let r = reqwest::Client::new()
            .request(m.parse().unwrap(), format!("{}{p}", self.jf))
            .header("X-Emby-Token", &self.key)
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
    }
    async fn set_up(&self) {
        let (c, v) = self
            .api(
                "PUT",
                "/library/subtitles",
                Some(json!({"api_key": "KEY123", "username": "me", "password": "secretpw"})),
            )
            .await;
        assert_eq!(c, 200, "{v}");
    }
    async fn run_job(&self) {
        let (c, v) = self
            .api("POST", "/library/jobs/download_missing_subtitles/run", None)
            .await;
        assert!(c < 300, "{c} {v}");
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(100)).await;
            let (_, j) = self.api("GET", "/library/jobs", None).await;
            if !j
                .as_array()
                .unwrap()
                .iter()
                .any(|j| j["job"] == "download_missing_subtitles" && j["running"] == true)
            {
                return;
            }
        }
        panic!("the job did not end");
    }
    fn saved(&self) -> Vec<PathBuf> {
        let idx = self.sh.paths.data.join("library-index");
        tree(&idx)
            .into_iter()
            .filter(|p| p.extension().is_some_and(|e| e == "srt") && p.starts_with(&idx))
            .collect()
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn the_key_is_write_only_and_apps_search_and_download_through_the_gateway() {
    let r = start(false, 20).await;
    let before = tree(&r.media);
    let (_, s) = r.api("GET", "/library/subtitles", None).await;
    assert_eq!(
        (s["configured"].clone(), s["login_configured"].clone()),
        (json!(false), json!(false))
    );
    // Without a key a search answers nothing and no request leaves.
    let (_, items) = r
        .jf(
            "GET",
            "/Items?Recursive=true&IncludeItemTypes=Movie&SortBy=SortName",
        )
        .await;
    let ids: Vec<String> = items["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["Id"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(ids.len(), 3);
    let heat = items["Items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|i| i["Name"] == "Heat")
        .unwrap()["Id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        r.jf("GET", &format!("/Items/{heat}/RemoteSearch/Subtitles/eng"))
            .await,
        (200, json!([]))
    );
    assert!(r.log.lock().unwrap().is_empty());

    // A wrong key is refused by the test button; the right one is saved and never shown again.
    let (c, _) = r
        .api(
            "POST",
            "/library/subtitles/test",
            Some(json!({"api_key": "WRONG"})),
        )
        .await;
    assert_eq!(c, 400);
    r.set_up().await;
    let (c, _) = r.api("POST", "/library/subtitles/test", None).await;
    assert_eq!(c, 200);
    let (_, s) = r.api("GET", "/library/subtitles", None).await;
    assert_eq!(
        (s["configured"].clone(), s["login_configured"].clone()),
        (json!(true), json!(true))
    );
    let shown = s.to_string() + &r.api("GET", "/config", None).await.1.to_string();
    assert!(
        !shown.contains("KEY123") && !shown.contains("secretpw"),
        "{shown}"
    );

    let (c, found) = r
        .jf("GET", &format!("/Items/{heat}/RemoteSearch/Subtitles/eng"))
        .await;
    assert_eq!(c, 200, "{found}");
    assert_eq!(found[0]["Id"], "100");
    // A second look comes from the cache: no new request.
    let n = r.log.lock().unwrap().len();
    r.jf("GET", &format!("/Items/{heat}/RemoteSearch/Subtitles/eng"))
        .await;
    assert_eq!(r.log.lock().unwrap().len(), n);
    let (c, _) = r
        .jf("POST", &format!("/Items/{heat}/RemoteSearch/Subtitles/100"))
        .await;
    assert_eq!(c, 204);
    let saved = r.saved();
    assert_eq!(saved.len(), 1, "{saved:?}");
    assert!(
        saved[0].file_name().unwrap() == "eng.1.srt"
            && std::fs::read_to_string(&saved[0]).unwrap() == SRT
    );
    let (_, d) = r.jf("GET", &format!("/Items/{heat}")).await;
    let subs: Vec<_> = d["MediaStreams"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["Type"] == "Subtitle")
        .collect();
    assert_eq!((subs.len(), subs[0]["Language"].as_str()), (1, Some("eng")));
    // Names, years and numbers only.
    let sent = r.log.lock().unwrap().join("\n").to_lowercase();
    assert!(
        sent.contains("query=heat")
            && !sent.contains(".mkv")
            && !sent.contains("moviehash")
            && !sent.contains("/media"),
        "{sent}"
    );
    assert_eq!(
        tree(&r.media),
        before,
        "nothing in the media folders changed"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn the_job_is_off_by_default_and_slow_and_capped_when_on() {
    // Off: nothing is requested even with a key.
    let off = start(false, 20).await;
    off.set_up().await;
    off.run_job().await;
    assert!(off.log.lock().unwrap().is_empty() && off.saved().is_empty());

    // On, two a day: three titles lack a subtitle; the job fetches until the day's count is used up.
    let r = start(true, 2).await;
    r.set_up().await;
    let before = tree(&r.media);
    r.run_job().await;
    assert_eq!(r.saved().len(), 2, "{:?}", r.saved());
    let asked = r
        .log
        .lock()
        .unwrap()
        .iter()
        .filter(|h| h.starts_with("POST /os/download"))
        .count();
    assert_eq!(asked, 2);
    r.run_job().await;
    assert_eq!(r.saved().len(), 2, "the day's cap holds");
    // Nothing was written into the media folders.
    assert_eq!(tree(&r.media), before);
    let (_, s) = r.api("GET", "/library/subtitles", None).await;
    assert_eq!(s["used_today"], 2);
}
