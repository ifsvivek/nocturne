//! The small routes and name pages (docs/dev/PARITY.md rows 22 and 30) on a throwaway gateway over a generated local library and a mock server (no Jellyfin, no keyring).
use axum::Router;
use axum::http::{StatusCode, Uri};
use axum::response::IntoResponse;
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

async fn start(root: &Path, mock: String) -> Gw {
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
    st.set_upstreams(vec![
        Upstream {
            id: SourceId(3),
            label: "Local".into(),
            kind: UpKind::Local {
                roots: vec![root.join("media")],
                index: None,
            },
            state: UpState::Ready,
        },
        Upstream {
            id: SourceId(1),
            label: "Server A".into(),
            kind: UpKind::Server {
                url: mock,
                user_id: "acct".into(),
                source_key: "srvA".into(),
                token: Some(nocturne_gateway::state::Secret::new("UPTOKEN".into())),
            },
            state: UpState::Ready,
        },
    ]);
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

/// What a server answers for the routes under test; anything else is a 404.
async fn mock_any(uri: Uri) -> axum::response::Response {
    let list = |items: serde_json::Value| {
        let n = items.as_array().map_or(0, Vec::len);
        axum::Json(json!({"Items": items, "TotalRecordCount": n, "StartIndex": 0})).into_response()
    };
    match uri.path() {
        "/Genres/Drama" => {
            axum::Json(json!({"Id": "g1", "Name": "Drama", "Type": "Genre"})).into_response()
        }
        "/Items/it1/InstantMix" => list(json!([{"Id": "m2", "Name": "Mix Song", "Type": "Audio"}])),
        "/Items/it1/ThemeSongs" => axum::Json(
            json!({"Items": [{"Id": "t1", "Name": "Theme", "Type": "Audio"}],
            "TotalRecordCount": 1, "StartIndex": 0, "OwnerId": "it1"}),
        )
        .into_response(),
        "/Shows/Upcoming" => list(json!([
            {"Id": "e2", "Name": "Later", "Type": "Episode", "PremiereDate": "2031-01-02T00:00:00.0000000Z"},
            {"Id": "e1", "Name": "Soon", "Type": "Episode", "PremiereDate": "2031-01-01T00:00:00.0000000Z"}])),
        "/Years" => list(json!([{"Id": "y1", "Name": "2020", "Type": "Year"}])),
        _ => StatusCode::NOT_FOUND.into_response(),
    }
}

fn make_library(root: &Path) {
    let d = root.join("media").join("Film A (2020)");
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("Film A (2020).mkv"), vec![0u8; 4096]).unwrap();
    // Smallest valid-enough picture: the scanner only looks at the name.
    std::fs::write(d.join("poster.jpg"), [0xff, 0xd8, 0xff, 0xd9]).unwrap();
    let mut lib = nocturne_local::Library::open(root.join("local").join("3")).unwrap();
    lib.scan(
        std::slice::from_ref(&root.join("media")),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
}

#[tokio::test]
async fn small_routes_names_and_session_fields() {
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, Router::new().fallback(mock_any)).await });
    let tmp = tempfile::tempdir().unwrap();
    make_library(tmp.path());
    let gw = start(tmp.path(), url).await;
    let t = gw.login("alice").await;

    // ---- time, folders, root, fonts, user picture
    let (s, v) = gw
        .call("GET", &t, "/LiveTv/Programs?UserId=x&Limit=50", None)
        .await;
    assert_eq!((s, v["TotalRecordCount"].as_u64()), (200, Some(0)));
    let (s, v) = gw.call("GET", &t, "/GetUtcTime", None).await;
    assert_eq!(s, 200);
    // Milliseconds: a clock in whole seconds would put SyncPlay players up to a second apart.
    for k in ["RequestReceptionTime", "ResponseTransmissionTime"] {
        let t = v[k].as_str().unwrap();
        assert!(
            t.len() == 28 && t.as_bytes()[19] == b'.' && t.ends_with('Z'),
            "{t}"
        );
    }
    let (s, v) = gw.call("GET", &t, "/Library/MediaFolders", None).await;
    assert_eq!(s, 200);
    assert!(v["TotalRecordCount"].as_u64().unwrap() >= 1, "{v}");
    let (s, v) = gw.call("GET", &t, "/Items/Root", None).await;
    assert_eq!((s, v["IsFolder"].clone()), (200, json!(true)));
    let (s, v) = gw.call("GET", &t, "/FallbackFont/Fonts", None).await;
    assert_eq!((s, v), (200, json!([])));
    assert_eq!(gw.call("GET", &t, "/UserImage", None).await.0, 404);

    // ---- a local film: image infos, empty lists
    let (_, v) = gw
        .call(
            "GET",
            &t,
            "/Items?IncludeItemTypes=Movie&Recursive=true",
            None,
        )
        .await;
    let film = v["Items"][0]["Id"].as_str().unwrap().to_string();
    let (s, v) = gw
        .call("GET", &t, &format!("/Items/{film}/Images"), None)
        .await;
    assert_eq!(s, 200);
    assert!(
        v.as_array()
            .unwrap()
            .iter()
            .any(|i| i["ImageType"] == "Primary" && i["ImageTag"].is_string()),
        "{v}"
    );
    let (s, v) = gw
        .call("GET", &t, &format!("/Items/{film}/ThemeSongs"), None)
        .await;
    assert_eq!(
        (s, v["TotalRecordCount"].clone(), v["OwnerId"].clone()),
        (200, json!(0), json!(film))
    );
    for p in [
        format!("/Videos/{film}/AdditionalParts"),
        format!("/Items/{film}/InstantMix"),
    ] {
        let (s, v) = gw.call("GET", &t, &p, None).await;
        assert_eq!((s, v["Items"].clone()), (200, json!([])), "{p}");
    }
    assert_eq!(
        gw.call(
            "GET",
            &t,
            "/Items/00000000000000000000000000000000/Images",
            None
        )
        .await
        .0,
        404
    );

    // ---- a server's item: its own theme songs and instant mix, ids rewritten
    let it = gw.st.ids.register_single("srvA", "it1").to_string();
    let (s, v) = gw
        .call("GET", &t, &format!("/Items/{it}/InstantMix"), None)
        .await;
    assert_eq!(s, 200);
    assert_eq!(v["Items"][0]["Name"], "Mix Song");
    assert_ne!(v["Items"][0]["Id"], "m2", "gateway id");
    let (_, v) = gw
        .call("GET", &t, &format!("/Items/{it}/ThemeSongs"), None)
        .await;
    assert_eq!(
        (v["Items"][0]["Name"].clone(), v["OwnerId"].clone()),
        (json!("Theme"), json!(it))
    );

    // ---- upcoming (soonest first), years, trailers
    let (_, v) = gw.call("GET", &t, "/Shows/Upcoming", None).await;
    let n: Vec<_> = v["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["Name"].as_str().unwrap())
        .collect();
    assert_eq!(n, ["Soon", "Later"]);
    let (_, v) = gw.call("GET", &t, "/Years", None).await;
    assert_eq!(v["Items"][0]["Name"], "2020");
    assert_eq!(
        gw.call("GET", &t, "/Trailers", None).await.1["TotalRecordCount"],
        0
    );

    // ---- name detail: found on a server, 404 when no source knows it; same id as in the list shape
    let (s, v) = gw.call("GET", &t, "/Genres/Drama", None).await;
    assert_eq!((s, v["Name"].clone()), (200, json!("Drama")));
    assert_eq!(v["Id"].as_str().unwrap().len(), 32);
    for p in [
        "/Genres/Nope",
        "/Studios/Nope",
        "/Persons/Nope",
        "/Artists/Nope",
        "/MusicGenres/Nope",
    ] {
        assert_eq!(gw.call("GET", &t, p, None).await.0, 404, "{p}");
    }

    // ---- sessions: no transcoding, a device type key
    let (_, v) = gw.call("GET", &t, "/Sessions", None).await;
    for s in v.as_array().unwrap() {
        assert!(
            s["TranscodingInfo"].is_null() && s.get("DeviceType").is_some(),
            "{s}"
        );
    }
}
