//! Playlists and collections served by a throwaway gateway (docs/dev/PARITY.md rows 20 and 21): create, list, add, remove, move, rename, who may do what, the `/Items` listing and a restart. Items come from a generated local library, so no Jellyfin server is involved.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::limits::{Buckets, Limits};
use nocturne_gateway::policy::{Account, BoxFut, Directory};
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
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

/// Three films with empty files in a scanned local library under `root`.
fn make_library(root: &Path) -> PathBuf {
    let media = root.join("media");
    for n in ["Film A", "Film B", "Film C"] {
        let d = media.join(format!("{n} (2020)"));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{n} (2020).mkv")), vec![0u8; 4096]).unwrap();
    }
    let mut lib = nocturne_local::Library::open(root.join("local").join("3")).unwrap();
    lib.scan(
        std::slice::from_ref(&media),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    media
}

fn items(v: &Value) -> Vec<&Value> {
    v["Items"].as_array().unwrap().iter().collect()
}

fn names(v: &Value) -> Vec<String> {
    items(v)
        .iter()
        .map(|i| i["Name"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn playlists_and_collections() {
    let tmp = tempfile::tempdir().unwrap();
    make_library(tmp.path());
    let gw = start(tmp.path()).await;
    let (alice, bob, guest) = (
        gw.login("alice").await,
        gw.login("bob").await,
        gw.login("guest").await,
    );

    let (s, v) = gw
        .call(
            "GET",
            &alice,
            "/Items?IncludeItemTypes=Movie&Recursive=true&SortBy=SortName",
            None,
        )
        .await;
    assert_eq!(s, 200);
    assert_eq!(names(&v), ["Film A", "Film B", "Film C"]);
    let m: Vec<String> = items(&v)
        .iter()
        .map(|i| i["Id"].as_str().unwrap().to_string())
        .collect();

    // ---- create (body in the casing apps use), read back
    let (s, v) = gw
        .call(
            "POST",
            &alice,
            "/Playlists",
            Some(json!({"Name": "Mix", "Ids": [m[0], m[1]], "MediaType": "Video"})),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    let pid = v["Id"].as_str().unwrap().to_string();
    assert_eq!(pid.len(), 32);
    let (s, v) = gw
        .call("GET", &alice, &format!("/Playlists/{pid}/Items"), None)
        .await;
    assert_eq!(s, 200);
    assert_eq!(names(&v), ["Film A", "Film B"]);
    assert_eq!(v["TotalRecordCount"], 2);
    let entry = |v: &Value, n: usize| items(v)[n]["PlaylistItemId"].as_str().unwrap().to_string();
    let (ea, eb) = (entry(&v, 0), entry(&v, 1));
    assert_ne!(ea, eb);

    // ---- add (an unknown id is skipped), move, remove
    let (s, _) = gw
        .call(
            "POST",
            &alice,
            &format!("/Playlists/{pid}/Items?ids={},{}", m[2], "0".repeat(32)),
            None,
        )
        .await;
    assert_eq!(s, 204);
    let (_, v) = gw
        .call("GET", &alice, &format!("/Playlists/{pid}/Items"), None)
        .await;
    assert_eq!(names(&v), ["Film A", "Film B", "Film C"]);
    let ec = entry(&v, 2);
    let (s, _) = gw
        .call(
            "POST",
            &alice,
            &format!("/Playlists/{pid}/Items/{ec}/Move/0"),
            None,
        )
        .await;
    assert_eq!(s, 204);
    let (_, v) = gw
        .call("GET", &alice, &format!("/Playlists/{pid}/Items"), None)
        .await;
    assert_eq!(names(&v), ["Film C", "Film A", "Film B"]);
    assert_eq!(
        (entry(&v, 0), entry(&v, 1), entry(&v, 2)),
        (ec.clone(), ea.clone(), eb.clone()),
        "PlaylistItemId stays with its entry"
    );
    let (s, _) = gw
        .call(
            "DELETE",
            &alice,
            &format!("/Playlists/{pid}/Items?entryIds={ea}"),
            None,
        )
        .await;
    assert_eq!(s, 204);
    let (_, v) = gw
        .call("GET", &alice, &format!("/Playlists/{pid}"), None)
        .await;
    assert_eq!(v["ItemIds"], json!([m[2], m[1]]));
    let (s, _) = gw
        .call(
            "POST",
            &alice,
            &format!("/Playlists/{pid}"),
            Some(json!({"Name": "Renamed"})),
        )
        .await;
    assert_eq!(s, 204);

    // ---- as items: listing, detail, children
    let (_, v) = gw
        .call(
            "GET",
            &alice,
            "/Items?IncludeItemTypes=Playlist&Recursive=true",
            None,
        )
        .await;
    let l = items(&v);
    assert_eq!(l.len(), 1);
    assert_eq!(l[0]["Type"], "Playlist");
    assert_eq!(l[0]["Name"], "Renamed");
    assert_eq!(l[0]["Id"], pid.as_str());
    assert_eq!(l[0]["ChildCount"], 2);
    assert_eq!(l[0]["MediaType"], "Video");
    assert!(l[0]["RunTimeTicks"].is_i64() && l[0]["UserData"].is_object());
    let (s, v) = gw.call("GET", &alice, &format!("/Items/{pid}"), None).await;
    assert_eq!((s, v["Type"].as_str()), (200, Some("Playlist")));
    let (_, v) = gw
        .call("GET", &alice, &format!("/Items?ParentId={pid}"), None)
        .await;
    assert_eq!(names(&v), ["Film C", "Film B"]);

    // ---- playlists are the owner's alone; a guest keeps none
    let (s, _) = gw
        .call("GET", &bob, &format!("/Playlists/{pid}/Items"), None)
        .await;
    assert_eq!(s, 404);
    let (s, _) = gw
        .call("DELETE", &bob, &format!("/Items/{pid}"), None)
        .await;
    assert_eq!(s, 404, "not bob's playlist");
    let (_, v) = gw
        .call(
            "GET",
            &bob,
            "/Items?IncludeItemTypes=Playlist&Recursive=true",
            None,
        )
        .await;
    assert!(items(&v).is_empty());
    let (s, _) = gw
        .call("POST", &guest, "/Playlists", Some(json!({"Name": "No"})))
        .await;
    assert_eq!(s, 403);
    let (s, _) = gw
        .call("POST", &bob, "/Playlists", Some(json!({"Name": ""})))
        .await;
    assert_eq!(s, 400);

    // ---- collections: only an editor changes them, everyone sees them
    let (s, _) = gw.call("POST", &bob, "/Collections?name=Nope", None).await;
    assert_eq!(s, 403);
    let (s, v) = gw
        .call(
            "POST",
            &alice,
            &format!("/Collections?name=Set&ids={},{}", m[0], m[1]),
            None,
        )
        .await;
    assert_eq!(s, 200, "{v}");
    let cid = v["Id"].as_str().unwrap().to_string();
    let (s, _) = gw
        .call(
            "POST",
            &alice,
            &format!("/Collections/{cid}/Items?ids={},{}", m[1], m[2]),
            None,
        )
        .await;
    assert_eq!(s, 204);
    let (_, v) = gw
        .call(
            "GET",
            &bob,
            "/Items?IncludeItemTypes=BoxSet&Recursive=true",
            None,
        )
        .await;
    let l = items(&v);
    assert_eq!(
        (l.len(), l[0]["Type"].as_str(), l[0]["ChildCount"].as_u64()),
        (1, Some("BoxSet"), Some(3)),
        "an item is in a collection once"
    );
    let (_, v) = gw
        .call("GET", &bob, &format!("/Items?ParentId={cid}"), None)
        .await;
    assert_eq!(names(&v), ["Film A", "Film B", "Film C"]);
    let (s, _) = gw
        .call(
            "DELETE",
            &bob,
            &format!("/Collections/{cid}/Items?ids={}", m[0]),
            None,
        )
        .await;
    assert_eq!(s, 403);
    let (s, _) = gw
        .call(
            "DELETE",
            &alice,
            &format!("/Collections/{cid}/Items?ids={}", m[0]),
            None,
        )
        .await;
    assert_eq!(s, 204);
    let (_, v) = gw
        .call("GET", &alice, &format!("/Items?ParentId={cid}"), None)
        .await;
    assert_eq!(names(&v), ["Film B", "Film C"]);

    // ---- a restart keeps both, entry ids included
    gw.st.ids.persist().unwrap();
    let (_, before) = gw
        .call("GET", &alice, &format!("/Playlists/{pid}/Items"), None)
        .await;
    let gw2 = start(tmp.path()).await;
    let alice2 = gw2.login("alice").await;
    let (s, after) = gw2
        .call("GET", &alice2, &format!("/Playlists/{pid}/Items"), None)
        .await;
    assert_eq!(s, 200);
    assert_eq!(after, before);
    let (_, v) = gw2
        .call("GET", &alice2, &format!("/Items?ParentId={cid}"), None)
        .await;
    assert_eq!(names(&v), ["Film B", "Film C"]);

    // ---- delete: the list, never media
    let (s, _) = gw2
        .call("DELETE", &alice2, &format!("/Items/{}", m[0]), None)
        .await;
    assert_eq!(s, 404, "media is never deleted");
    for id in [&pid, &cid] {
        let (s, _) = gw2
            .call("DELETE", &alice2, &format!("/Items/{id}"), None)
            .await;
        assert_eq!(s, 204);
        let (s, _) = gw2
            .call("GET", &alice2, &format!("/Items/{id}"), None)
            .await;
        assert_eq!(s, 404);
    }
    // The store is private to the user.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let p = tmp.path().join("gateway/playlists.json");
        assert_eq!(
            std::fs::metadata(p).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
}

/// E2E finding: a playlist's page in jellyfin-web asks these and an error (404) broke it.
#[tokio::test]
async fn list_pages_get_empty_answers() {
    let tmp = tempfile::tempdir().unwrap();
    make_library(tmp.path());
    let gw = start(tmp.path()).await;
    let alice = gw.login("alice").await;
    let (_, v) = gw
        .call("POST", &alice, "/Playlists", Some(json!({"Name": "Mix"})))
        .await;
    let pid = v["Id"].as_str().unwrap().to_string();
    for tail in ["Ancestors", "Similar", "Collections", "ThemeMedia"] {
        let (s, _) = gw
            .call("GET", &alice, &format!("/Items/{pid}/{tail}"), None)
            .await;
        assert_eq!(s, 200, "{tail}");
    }
    let (s, v) = gw
        .call("GET", &alice, &format!("/Playlists/{pid}/Users"), None)
        .await;
    assert_eq!((s, v), (200, json!([])));
    let (s, v) = gw
        .call("GET", &alice, &format!("/Playlists/{pid}/Users/abc"), None)
        .await;
    assert_eq!((s, v["CanEdit"].as_bool()), (200, Some(true)));
    let (s, _) = gw
        .call(
            "GET",
            &alice,
            &format!("/Items/{}/Similar", "0".repeat(32)),
            None,
        )
        .await;
    assert_eq!(s, 404, "an unknown id stays unknown");
}
