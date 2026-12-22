//! `[downloads] after_download`: stop or remove a torrent once it is imported, keeping the downloaded files; the per-torrent override and "apply to current torrents". In-memory torrent engine, nothing on the network.
use nocturne_arr_types::TorrentState;
use nocturne_core::server::{AfterDownload, ServerConfig};
use nocturne_server::fake::{self, FakeDownloader, FakeIndexer, FakeMeta};
use nocturne_server::library::Engine;
use nocturne_server::module::Registry;
use nocturne_server::modules::{downloads::Backend, with};
use nocturne_server::state::{Paths, Secrets, Shared};
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

struct Rig {
    t: reqwest::Client,
    base: String,
    tok: String,
    dl: Arc<FakeDownloader>,
    sh: Shared,
    lib: std::path::PathBuf,
    movie: u64,
    _d: tempfile::TempDir,
}

impl Rig {
    async fn call(&self, m: &str, p: &str, b: Option<Value>) -> Value {
        let mut rb = self
            .t
            .request(m.parse().unwrap(), format!("{}{p}", self.base))
            .bearer_auth(&self.tok);
        if let Some(b) = b {
            rb = rb.json(&b);
        }
        let r = rb.send().await.unwrap();
        let code = r.status();
        let v: Value = r.json().await.unwrap_or(Value::Null);
        assert!(code.is_success(), "{m} {p}: {code} {v}");
        v
    }
    async fn until<F: Fn(&Value) -> bool>(&self, p: &str, f: F) -> Value {
        for _ in 0..200 {
            let v = self.call("GET", p, None).await;
            if f(&v) {
                return v;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("timed out waiting on {p}");
    }
    async fn set_mode(&self, mode: &str) {
        let mut c = self.call("GET", "/config", None).await;
        c["downloads"]["after_download"] = json!(mode);
        self.call("PUT", "/config", Some(c)).await;
    }
    /// Grab Night Train, finish its download and wait for the import; returns the torrent id.
    async fn grab_and_finish(&self, state: &str) -> String {
        self.call(
            "POST",
            &format!("/library/titles/{}/search", self.movie),
            Some(json!({})),
        )
        .await;
        let q = self
            .until("/library/queue", |q| q.as_array().unwrap().len() == 1)
            .await;
        let id = q[0]["grab"]["torrent"].as_str().unwrap().to_string();
        self.dl.finish(
            &id,
            &[("Night.Train.2020.1080p.BluRay.x264-GRP.mkv", b"movie")],
        );
        let dest = self
            .lib
            .join("Night Train (2020)/Night Train (2020) Bluray-1080p.mkv");
        for _ in 0..200 {
            if dest.exists() && self.grab_state().await == state {
                return id;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the grab never became {state}");
    }
    async fn grab_state(&self) -> String {
        let g: Vec<nocturne_core::server::Grab> = self.sh.db.all().unwrap();
        serde_json::to_value(g[0].state)
            .unwrap()
            .as_str()
            .unwrap()
            .into()
    }
    fn torrent_state(&self, id: &str) -> Option<TorrentState> {
        let ts = self.dl.torrents.lock().unwrap();
        ts.iter().find(|t| t.id == id).map(|t| t.state)
    }
    fn file(&self, id: &str) -> std::path::PathBuf {
        let ts = self.dl.torrents.lock().unwrap();
        let t = ts.iter().find(|t| t.id == id);
        let t = t.expect("torrent");
        t.save_path
            .join(&t.name)
            .join("Night.Train.2020.1080p.BluRay.x264-GRP.mkv")
    }
    async fn events(&self) -> Vec<String> {
        let h = self
            .call(
                "GET",
                &format!("/library/history?title={}", self.movie),
                None,
            )
            .await;
        let mut e: Vec<_> = h
            .as_array()
            .unwrap()
            .iter()
            .map(|e| e["event"].as_str().unwrap().to_string())
            .collect();
        e.reverse();
        e
    }
}

async fn rig(mode: AfterDownload) -> Rig {
    let d = tempfile::tempdir().unwrap();
    let dl = Arc::new(FakeDownloader::default());
    let ix = Arc::new(FakeIndexer::default());
    let mut cfg = ServerConfig::default();
    cfg.http.port = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    cfg.library.enabled = true;
    cfg.downloads.enabled = true;
    cfg.downloads.dir = Some(d.path().join("downloads"));
    cfg.downloads.after_download = mode;
    let sh = Shared::new(
        Paths::under(d.path()),
        cfg,
        Secrets::memory(),
        Registry::new(with(
            Backend::Fake(dl.clone()),
            Engine::new(ix.clone(), Arc::new(FakeMeta::default())),
        )),
    )
    .unwrap();
    let (tx, rx) = tokio::sync::oneshot::channel();
    tokio::spawn(nocturne_server::http::run(sh.clone(), Some(tx)));
    let addr = rx.await.unwrap()[0];
    let t = reqwest::Client::new();
    let base = format!("http://{addr}/api/v1");
    let v: Value = t
        .post(format!("{base}/setup"))
        .json(&json!({"username": "admin", "password": "correct horse", "code": nocturne_server::auth::setup_code(&sh.paths)}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let mut r = Rig {
        t,
        base,
        tok: v["token"].as_str().unwrap().into(),
        dl,
        sh,
        lib: d.path().join("movies"),
        movie: 0,
        _d: d,
    };
    let ixid = r.call("POST", "/library/indexers", Some(json!({"def": {"id": 0, "name": "Fake", "protocol": "torrent", "url": "http://127.0.0.1:9/torznab", "categories": [], "kinds": ["movie"], "enabled": true, "priority": 1}, "api_key": "k"}))).await["id"].as_u64().unwrap();
    ix.set(
        ixid,
        vec![fake::release(
            ixid,
            "Night.Train.2020.1080p.BluRay.x264-GRP",
            1500 << 20,
            10,
        )],
    );
    let lib = r.call("POST", "/library/libraries", Some(json!({"name": "m", "kind": "movie", "mode": "managed", "root": r.lib, "folder_template": "", "file_template": ""}))).await["id"].as_u64().unwrap();
    let profs = r.call("GET", "/library/profiles", None).await;
    let prof = profs
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["kind"] == "movie")
        .unwrap()["id"]
        .as_u64()
        .unwrap();
    r.movie = r.call("POST", "/library/titles", Some(json!({"kind": "movie", "name": "Night Train", "year": 2020, "ids": {}, "profile": prof, "library": lib, "monitor": "all", "search": false}))).await["id"].as_u64().unwrap();
    r
}

#[tokio::test(flavor = "multi_thread")]
async fn stop_keeps_the_torrent_listed_paused_and_the_import_intact() {
    let r = rig(AfterDownload::Stop).await;
    let id = r.grab_and_finish("done").await;
    assert_eq!(r.torrent_state(&id), Some(TorrentState::Paused));
    assert!(r.file(&id).exists());
    assert_eq!(r.events().await, ["grabbed", "imported"]);
}

fn downloaded(r: &Rig) -> bool {
    fn walk(p: &std::path::Path) -> bool {
        std::fs::read_dir(p)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| {
                let p = e.path();
                p.is_dir() && walk(&p) || p.extension().is_some_and(|x| x == "mkv")
            })
    }
    walk(&r._d.path().join("downloads"))
}

#[tokio::test(flavor = "multi_thread")]
async fn remove_drops_the_torrent_and_keeps_every_file() {
    let r = rig(AfterDownload::Remove).await;
    let id = r.grab_and_finish("done").await;
    assert_eq!(r.torrent_state(&id), None);
    assert!(downloaded(&r), "the downloaded file stays on disk");
    assert_eq!(r.events().await, ["grabbed", "imported"]);
    assert!(
        r.call("GET", "/library/queue", None)
            .await
            .as_array()
            .unwrap()
            .is_empty()
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn seed_keeps_seeding_until_applied_or_overridden() {
    let r = rig(AfterDownload::Seed).await;
    let id = r.grab_and_finish("seeding").await;
    let n = r
        .call("POST", "/library/queue/apply-after-download", None)
        .await;
    assert_eq!(n["changed"], 0, "seed: nothing to apply");
    assert_eq!(r.torrent_state(&id), Some(TorrentState::Seeding));
    // Switching to `stop` and applying it stops the finished one.
    r.set_mode("stop").await;
    let n = r
        .call("POST", "/library/queue/apply-after-download", None)
        .await;
    assert_eq!(n["changed"], 1);
    assert_eq!(r.torrent_state(&id), Some(TorrentState::Paused));
    assert_eq!(r.grab_state().await, "done");
}

#[tokio::test(flavor = "multi_thread")]
async fn per_torrent_remove_keeps_the_files() {
    let r = rig(AfterDownload::Seed).await;
    let id = r.grab_and_finish("seeding").await;
    let gid = r.call("GET", "/library/queue", None).await[0]["grab"]["id"]
        .as_u64()
        .unwrap();
    r.call(
        "POST",
        &format!("/library/queue/{gid}/remove-keep-files"),
        None,
    )
    .await;
    assert_eq!(r.torrent_state(&id), None);
    assert!(downloaded(&r));
}

#[tokio::test(flavor = "multi_thread")]
async fn per_torrent_stop_seeding() {
    let r = rig(AfterDownload::Seed).await;
    let id = r.grab_and_finish("seeding").await;
    let gid = r.call("GET", "/library/queue", None).await[0]["grab"]["id"]
        .as_u64()
        .unwrap();
    r.call("POST", &format!("/library/queue/{gid}/stop-seeding"), None)
        .await;
    assert_eq!(r.torrent_state(&id), Some(TorrentState::Paused));
}
