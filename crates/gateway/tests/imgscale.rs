//! Image resizing (docs/dev/PARITY.md track G8) through a throwaway gateway over a generated local library: size parameters, formats, validators, the cache directory and a playlist's cover. No network.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::limits::{Buckets, Limits};
use nocturne_gateway::policy::{Account, BoxFut, Directory};
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

/// Accounts by name; password = name + "-pw".
struct Dir(Vec<Account>);

impl Directory for Dir {
    fn verify<'a>(&'a self, name: &'a str, pw: &'a str) -> BoxFut<'a, Option<Account>> {
        Box::pin(async move {
            let a = self.0.iter().find(|a| a.name == name)?;
            (pw == format!("{name}-pw")).then(|| a.clone())
        })
    }
    fn get(&self, id: &str) -> Option<Account> {
        self.0.iter().find(|a| a.id == id).cloned()
    }
}

fn account(c: char, name: &str, shared: bool, history: bool) -> Account {
    let mut a = Account::full(c.to_string().repeat(32), name.into());
    a.shared = shared;
    a.history = history;
    a.control_all = false;
    a
}

fn accounts() -> Vec<Account> {
    vec![
        account('a', "alice", true, true),
        account('b', "bob", false, true),
        account('c', "guest", false, false),
    ]
}

struct Gw {
    st: State,
    base: String,
    http: reqwest::Client,
}

async fn start(root: &Path) -> Gw {
    let paths = Paths {
        data: root.join("gateway"),
        runtime: None,
        settings: None,
        sources: None,
    };
    let wide = Limits {
        ip: Buckets::new(1e9, 1e9),
        token: Buckets::new(1e9, 1e9),
        ..Default::default()
    };
    let cfg = Config {
        gw: GatewaySettings {
            port: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    let st = State::open_with(paths, cfg, wide).unwrap();
    st.set_directory(Some(Arc::new(Dir(accounts()))));
    st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![root.join("media")],
            index: None,
        },
        state: UpState::Ready,
    }]);
    tokio::spawn(server::run(st.clone()));
    let addrs = tokio::time::timeout(Duration::from_secs(5), st.wait_listening())
        .await
        .unwrap();
    Gw {
        st,
        base: format!("http://127.0.0.1:{}", addrs[0].port()),
        http: reqwest::Client::new(),
    }
}

impl Gw {
    async fn login(&self, name: &str) -> String {
        let r = self
            .http
            .post(format!("{}/Users/AuthenticateByName", self.base))
            .header(
                "Authorization",
                format!(r#"MediaBrowser Client="T", Device="d", DeviceId="{name}", Version="1""#),
            )
            .json(&json!({"Username": name, "Pw": format!("{name}-pw")}))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "sign in {name}");
        let v: Value = r.json().await.unwrap();
        v["AccessToken"].as_str().unwrap().to_string()
    }

    async fn call(&self, m: &str, tok: &str, path: &str, body: Option<Value>) -> (u16, Value) {
        let mut r = self
            .http
            .request(m.parse().unwrap(), format!("{}{path}", self.base))
            .header("Authorization", format!(r#"MediaBrowser Token="{tok}""#));
        if let Some(b) = body {
            r = r.json(&b);
        }
        let r = r.send().await.unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or_default())
    }
}

/// Two films, the first with a generated 800x1200 `poster.jpg`; returns that file's bytes.
fn make_library(root: &Path) -> Vec<u8> {
    let media = root.join("media");
    for n in ["Film A", "Film B"] {
        let d = media.join(format!("{n} (2020)"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{n} (2020).mkv")), vec![0u8; 4096]).unwrap();
    }
    let img = image::RgbImage::from_fn(800, 1200, |x, y| {
        image::Rgb([(x / 4) as u8, (y / 6) as u8, 120])
    });
    let mut b = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut b, image::ImageFormat::Jpeg)
        .unwrap();
    let poster = b.into_inner();
    std::fs::write(media.join("Film A (2020)").join("poster.jpg"), &poster).unwrap();
    let mut lib = nocturne_local::Library::open(root.join("local").join("3")).unwrap();
    lib.scan(
        std::slice::from_ref(&media),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    poster
}

async fn get(gw: &Gw, path: &str, inm: Option<&str>) -> reqwest::Response {
    let mut r = gw.http.get(format!("{}{path}", gw.base));
    if let Some(t) = inm {
        r = r.header("If-None-Match", t);
    }
    r.send().await.unwrap()
}

fn dims(b: &[u8]) -> (u32, u32) {
    let i = image::load_from_memory(b).unwrap();
    (i.width(), i.height())
}

#[tokio::test]
async fn local_pictures_are_resized_and_cached() {
    let tmp = tempfile::tempdir().unwrap();
    let poster = make_library(tmp.path());
    let gw = start(tmp.path()).await;
    let alice = gw.login("alice").await;
    let (_, v) = gw
        .call(
            "GET",
            &alice,
            "/Items?IncludeItemTypes=Movie&Recursive=true&SortBy=SortName",
            None,
        )
        .await;
    let id = v["Items"][0]["Id"].as_str().unwrap().to_string();
    let base = format!("/Items/{id}/Images/Primary");

    // Untouched without parameters: the file itself, with a validator.
    let r = get(&gw, &base, None).await;
    assert_eq!(r.status(), 200);
    let etag = r.headers()["etag"].to_str().unwrap().to_string();
    assert_eq!(r.bytes().await.unwrap().to_vec(), poster);

    // maxWidth keeps the aspect ratio; never upscales.
    let r = get(&gw, &format!("{base}?maxWidth=200"), None).await;
    assert_eq!(r.status(), 200);
    assert_eq!(r.headers()["content-type"], "image/jpeg");
    let etag2 = r.headers()["etag"].to_str().unwrap().to_string();
    assert_ne!(etag, etag2);
    assert_eq!(dims(&r.bytes().await.unwrap()), (200, 300));
    let r = get(&gw, &format!("{base}?maxWidth=5000&maxHeight=9000"), None).await;
    assert_eq!(r.bytes().await.unwrap().to_vec(), poster);

    // Fill crops the centre to the box; format and quality are honoured.
    let r = get(
        &gw,
        &format!("{base}?fillWidth=100&fillHeight=100&format=png"),
        None,
    )
    .await;
    assert_eq!(r.headers()["content-type"], "image/png");
    assert_eq!(dims(&r.bytes().await.unwrap()), (100, 100));
    let small = get(&gw, &format!("{base}?maxWidth=300&quality=10"), None)
        .await
        .bytes()
        .await
        .unwrap();
    let big = get(&gw, &format!("{base}?maxWidth=300&quality=95"), None)
        .await
        .bytes()
        .await
        .unwrap();
    assert!(small.len() < big.len());
    // The long route carries the sizes in the path.
    let r = get(&gw, &format!("{base}/0/tag/jpg/120/0/0/0"), None).await;
    assert_eq!(dims(&r.bytes().await.unwrap()), (120, 180));

    // Validators: 304 for the same variant; the variants were written under image-cache/, not next to the media.
    let r = get(&gw, &format!("{base}?maxWidth=200"), Some(&etag2)).await;
    assert_eq!(r.status(), 304);
    assert!(
        gw.st
            .paths
            .data
            .join("image-cache")
            .read_dir()
            .unwrap()
            .count()
            >= 3
    );
    assert!(
        !tmp.path()
            .join("media")
            .join("Film A (2020)")
            .read_dir()
            .unwrap()
            .any(|e| { e.unwrap().file_name().to_string_lossy().contains("200") })
    );
    // A cached variant answers the same.
    let r = get(&gw, &format!("{base}?maxWidth=200"), None).await;
    assert_eq!(dims(&r.bytes().await.unwrap()), (200, 300));

    // A playlist shows its first item's picture.
    let (s, p) = gw
        .call(
            "POST",
            &alice,
            "/Playlists",
            Some(json!({"Name": "Mix", "Ids": [id], "MediaType": "Video"})),
        )
        .await;
    assert_eq!(s, 200, "{p}");
    let pid = p["Id"].as_str().unwrap();
    let r = get(
        &gw,
        &format!("/Items/{pid}/Images/Primary?maxWidth=100"),
        None,
    )
    .await;
    assert_eq!(r.status(), 200);
    assert_eq!(dims(&r.bytes().await.unwrap()), (100, 150));
}
