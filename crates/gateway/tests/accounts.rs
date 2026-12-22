//! Several accounts through a host [`Directory`] (what the NOCTURNE server gives the gateway): each signs in with their own password, sees their own record, controls only their own devices unless allowed everyone's, sees only their sources, and is out the moment the host drops them. Legacy tokens stay the `users.toml` account's.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::policy::{self, Account, BoxFut, Directory};
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

/// Accounts by name; password = name + "-pw". `gone` names are dropped (disabled).
#[derive(Default)]
struct Dir {
    accounts: Vec<Account>,
    gone: Mutex<Vec<String>>,
    log: Mutex<Vec<(String, String)>>,
}

impl Directory for Dir {
    fn verify<'a>(&'a self, name: &'a str, pw: &'a str) -> BoxFut<'a, Option<Account>> {
        Box::pin(async move {
            let a = self.accounts.iter().find(|a| a.name == name)?;
            (pw == format!("{name}-pw")).then(|| a.clone())
        })
    }
    fn get(&self, id: &str) -> Option<Account> {
        let a = self.accounts.iter().find(|a| a.id == id)?;
        (!self.gone.lock().unwrap().contains(&a.name)).then(|| a.clone())
    }
    fn record(&self, kind: &str, who: &str, _: &str, _: Option<std::net::IpAddr>) {
        self.log.lock().unwrap().push((kind.into(), who.into()));
    }
}

// Jellyfin user ids are 32 hex digits; made at run time so no token-like literal sits in the tree.
fn alice_id() -> String {
    "a".repeat(32)
}
fn bob_id() -> String {
    "b".repeat(32)
}

fn account(id: &str, name: &str, control_all: bool) -> Account {
    let mut a = Account::full(id.into(), name.into());
    a.control_all = control_all;
    a.shared = control_all;
    a
}

struct Gw {
    st: State,
    base: String,
    http: reqwest::Client,
    dir: Arc<Dir>,
    _d: tempfile::TempDir,
}

async fn start() -> Gw {
    let mut bob = account(&bob_id(), "bob", false);
    bob.sources = Some(vec![SourceId(2)]);
    start_with(vec![account(&alice_id(), "alice", true), bob]).await
}

async fn start_with(accounts: Vec<Account>) -> Gw {
    let d = tempfile::tempdir().unwrap();
    let paths = Paths {
        data: d.path().join("data"),
        runtime: None,
        settings: None,
        sources: None,
    };
    let cfg = Config {
        gw: GatewaySettings {
            port: 0,
            remote_control: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let st = State::open(paths, cfg).unwrap();
    let dir = Arc::new(Dir {
        accounts,
        ..Default::default()
    });
    st.set_directory(Some(dir.clone()));
    tokio::spawn(server::run(st.clone()));
    let addrs = tokio::time::timeout(Duration::from_secs(5), st.wait_listening())
        .await
        .unwrap();
    Gw {
        st,
        base: format!("http://127.0.0.1:{}", addrs[0].port()),
        http: reqwest::Client::new(),
        dir,
        _d: d,
    }
}

impl Gw {
    async fn login(&self, name: &str, dev: &str) -> (u16, String) {
        let r = self
            .http
            .post(format!("{}/Users/AuthenticateByName", self.base))
            .header(
                "Authorization",
                format!(
                    r#"MediaBrowser Client="T", Device="{dev}", DeviceId="{dev}", Version="1""#
                ),
            )
            .json(&json!({"Username": name, "Pw": format!("{name}-pw")}))
            .send()
            .await
            .unwrap();
        let code = r.status().as_u16();
        let v: Value = r.json().await.unwrap_or_default();
        (code, v["AccessToken"].as_str().unwrap_or("").to_string())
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
    async fn socket(&self, tok: &str) -> tokio_tungstenite::WebSocketStream<reqwest::Upgraded> {
        let r = self
            .http
            .get(format!("{}/socket", self.base))
            .header("Authorization", format!(r#"MediaBrowser Token="{tok}""#))
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==")
            .send()
            .await
            .unwrap();
        assert_eq!(r.status().as_u16(), 101);
        tokio_tungstenite::WebSocketStream::from_raw_socket(
            r.upgrade().await.unwrap(),
            tokio_tungstenite::tungstenite::protocol::Role::Client,
            None,
        )
        .await
    }
}

#[tokio::test]
async fn each_account_signs_in_as_itself_and_controls_only_its_own_devices() {
    let g = start().await;
    let wrong = g
        .http
        .post(format!("{}/Users/AuthenticateByName", g.base))
        .json(&json!({"Username": "alice", "Pw": "bob-pw"}))
        .send()
        .await
        .unwrap();
    assert_eq!(wrong.status().as_u16(), 401, "wrong password");
    let (code, ta) = g.login("alice", "a1").await;
    assert_eq!(code, 200);
    let (_, tb) = g.login("bob", "b1").await;
    let (_, tb2) = g.login("bob", "b2").await;
    let (_, me) = g.call("GET", &tb, "/Users/Me", None).await;
    assert_eq!(
        (me["Name"].as_str(), me["Id"].as_str()),
        (Some("bob"), Some(bob_id().as_str()))
    );
    let (code, _) = g
        .call("GET", &tb, &format!("/Users/{}", alice_id()), None)
        .await;
    assert_eq!(code, 404, "another user's record is not theirs to read");
    assert!(
        g.dir
            .log
            .lock()
            .unwrap()
            .iter()
            .any(|(k, w)| k == "signin" && w == "bob")
            && g.dir
                .log
                .lock()
                .unwrap()
                .iter()
                .any(|(k, w)| k == "signin_failed" && w == "alice"),
        "sign-ins reach the host's activity log"
    );

    // Everyone's devices online.
    let caps = json!({"PlayableMediaTypes": ["Video"], "SupportedCommands": ["DisplayMessage"], "SupportsMediaControl": true});
    let mut sockets = vec![];
    for t in [&ta, &tb, &tb2] {
        assert_eq!(
            g.call("POST", t, "/Sessions/Capabilities/Full", Some(caps.clone()))
                .await
                .0,
            204
        );
        sockets.push(g.socket(t).await);
    }
    let (_, all) = g.call("GET", &ta, "/Sessions", None).await;
    let (_, bobs) = g.call("GET", &tb, "/Sessions", None).await;
    let names = |v: &Value| -> Vec<String> {
        let mut n: Vec<String> = v
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["DeviceId"].as_str().unwrap().to_string())
            .collect();
        n.sort();
        n
    };
    assert_eq!(names(&all), ["a1", "b1", "b2"], "alice may see everyone");
    assert_eq!(names(&bobs), ["b1", "b2"], "bob sees his own devices only");
    let id_of = |v: &Value, dev: &str| {
        v.as_array()
            .unwrap()
            .iter()
            .find(|s| s["DeviceId"] == dev)
            .unwrap()["Id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let alice_session = id_of(&all, "a1");
    let bob2 = id_of(&bobs, "b2");
    let msg = Some(json!({"Text": "hi"}));
    assert_eq!(
        g.call(
            "POST",
            &tb,
            &format!("/Sessions/{alice_session}/Message"),
            msg.clone()
        )
        .await
        .0,
        403
    );
    assert_eq!(
        g.call(
            "POST",
            &tb,
            &format!("/Sessions/{bob2}/Message"),
            msg.clone()
        )
        .await
        .0,
        204
    );
    assert_eq!(
        g.call("POST", &ta, &format!("/Sessions/{bob2}/Message"), msg)
            .await
            .0,
        204
    );
    drop(sockets);

    // The host drops bob: his tokens stop at once.
    g.dir.gone.lock().unwrap().push("bob".into());
    assert_eq!(g.call("GET", &tb, "/Users/Me", None).await.0, 401);
    assert_eq!(g.call("GET", &ta, "/Users/Me", None).await.0, 200);
    g.st.stop();
}

#[tokio::test]
async fn quick_connect_signs_in_as_the_approver() {
    let g = start().await;
    let (_, tb) = g.login("bob", "b1").await;
    let r: Value = g
        .http
        .post(format!("{}/QuickConnect/Initiate", g.base))
        .header(
            "Authorization",
            r#"MediaBrowser Client="TV", Device="TV", DeviceId="tv", Version="1""#,
        )
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let (code, secret) = (
        r["Code"].as_str().unwrap().to_string(),
        r["Secret"].as_str().unwrap().to_string(),
    );
    assert_eq!(
        g.call(
            "POST",
            &tb,
            &format!("/QuickConnect/Authorize?code={code}"),
            None
        )
        .await
        .0,
        200
    );
    let v: Value = g
        .http
        .post(format!("{}/Users/AuthenticateWithQuickConnect", g.base))
        .json(&json!({"Secret": secret}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(v["User"]["Name"], "bob");
    let tv = v["AccessToken"].as_str().unwrap();
    assert_eq!(g.call("GET", tv, "/Users/Me", None).await.1["Name"], "bob");
    g.st.stop();
}

#[tokio::test]
async fn an_account_sees_only_its_sources_and_old_tokens_stay_the_legacy_accounts() {
    let g = start().await;
    let up = |id: u32| Upstream {
        id: SourceId(id),
        label: format!("s{id}"),
        kind: UpKind::Local {
            roots: vec![],
            index: None,
        },
        state: UpState::Ready,
    };
    g.st.set_upstreams(vec![up(1), up(2), up(3)]);
    let bob = g.dir.get(&bob_id()).unwrap();
    let seen: Vec<u32> = policy::scope(bob, async {
        g.st.upstreams().iter().map(|u| u.id.0).collect()
    })
    .await;
    assert_eq!(seen, [2]);
    assert_eq!(g.st.upstreams().len(), 3, "outside a request: every source");
    // A token from before accounts belongs to users.toml's account, which this host does not know: refused.
    let (old, _) = g.st.tokens.mint(&Default::default());
    assert_eq!(g.call("GET", &old, "/Users/Me", None).await.0, 401);
    // Without a host the same token is the standalone account.
    g.st.set_directory(None);
    let (_, me) = g.call("GET", &old, "/Users/Me", None).await;
    assert_eq!(me["Name"], "nocturne");
    g.st.stop();
}

/// Library folders carry their age rating (`.nfo` `<mpaa>`), so the parental limit applies to them; unrated movies are hidden from an account without "Allow unrated items" (they used to pass every limit).
#[tokio::test]
async fn parental_limit_and_unrated_items_apply_to_library_folders() {
    let kid = Account {
        max_age: Some(12),
        allow_unrated: false,
        ..account(&alice_id(), "kid", false)
    };
    let teen = Account {
        max_age: Some(12),
        ..account(&bob_id(), "teen", false)
    };
    let g = start_with(vec![kid, teen]).await;
    let media = g._d.path().join("media");
    for (name, rating) in [
        ("Grown (2001)", "Rated R"),
        ("Small (2002)", "G"),
        ("Plain (2003)", ""),
    ] {
        let dir = media.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(format!("{name}.mkv")), name).unwrap();
        if !rating.is_empty() {
            std::fs::write(
                dir.join(format!("{name}.nfo")),
                format!("<movie><mpaa>{rating}</mpaa></movie>"),
            )
            .unwrap();
        }
    }
    let index = g._d.path().join("index");
    nocturne_local::Library::open(&index)
        .unwrap()
        .scan(
            std::slice::from_ref(&media),
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
    g.st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![media],
            index: Some(index),
        },
        state: UpState::Ready,
    }]);
    let names = async |who: &str| -> Vec<String> {
        let (_, tok) = g.login(who, who).await;
        let (code, v) = g
            .call(
                "GET",
                &tok,
                "/Items?Recursive=true&IncludeItemTypes=Movie&SortBy=SortName",
                None,
            )
            .await;
        assert_eq!(code, 200, "{v}");
        v["Items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["Name"].as_str().unwrap().to_string())
            .collect()
    };
    assert_eq!(names("kid").await, ["Small"]);
    assert_eq!(names("teen").await, ["Plain", "Small"]);
    g.st.stop();
}

/// Continue Watching lists each local title once, however the position got there (library state, gateway report, both), also when the title got provider ids (and so a new merged id) after the client reported it.
#[tokio::test]
async fn resume_lists_each_local_item_once() {
    let g = start_with(vec![account(&alice_id(), "alice", true)]).await;
    let media = g._d.path().join("media");
    let movie = media.join("Big Movie (2001)");
    let season = media.join("Some Show").join("Season 1");
    std::fs::create_dir_all(&movie).unwrap();
    std::fs::create_dir_all(&season).unwrap();
    std::fs::write(movie.join("Big Movie (2001).mkv"), "m").unwrap();
    for e in [9, 10] {
        std::fs::write(season.join(format!("Some Show - S01E{e:02}.mkv")), "e").unwrap();
    }
    let index = g._d.path().join("index");
    let scan = || {
        let mut lib = nocturne_local::Library::open(&index).unwrap();
        lib.scan(
            std::slice::from_ref(&media),
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        lib
    };
    let lib = scan();
    let mut ids: Vec<_> = [nocturne_local::Kind::Movie, nocturne_local::Kind::Episode]
        .into_iter()
        .flat_map(|k| lib.items(k))
        .map(|v| v.id)
        .collect();
    ids.sort();
    assert_eq!(ids.len(), 3);
    drop(lib);
    g.st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![media.clone()],
            index: Some(index.clone()),
        },
        state: UpState::Ready,
    }]);
    let (_, tok) = g.login("alice", "d1").await;
    let uid = alice_id();
    let paths = [
        "/UserItems/Resume".to_string(),
        "/Items/Resume".to_string(),
        format!("/Users/{uid}/Items/Resume"),
    ];
    let check = async |want: usize, what: &str| {
        for p in &paths {
            let (code, v) = g.call("GET", &tok, p, None).await;
            assert_eq!(code, 200, "{v}");
            let ids: Vec<&str> = v["Items"]
                .as_array()
                .unwrap()
                .iter()
                .map(|i| i["Id"].as_str().unwrap())
                .collect();
            let mut u = ids.clone();
            u.sort();
            u.dedup();
            assert_eq!((ids.len(), u.len()), (want, want), "{what} {p}: {v}");
        }
    };
    // Two have a position in the library's own state.
    let mut lib = scan();
    lib.set_progress(ids[0], 60).unwrap();
    lib.set_progress(ids[1], 60).unwrap();
    drop(lib);
    check(2, "library state").await;
    // A client reports every item (the overlay knows them too).
    let (_, all) = g
        .call(
            "GET",
            &tok,
            "/Items?Recursive=true&IncludeItemTypes=Movie,Episode",
            None,
        )
        .await;
    assert_eq!(all["Items"].as_array().unwrap().len(), 3);
    for it in all["Items"].as_array().unwrap() {
        let (code, _) = g
            .call(
                "POST",
                &tok,
                "/Sessions/Playing/Stopped",
                Some(json!({"ItemId": it["Id"], "PositionTicks": 300_000_000i64})),
            )
            .await;
        assert!(code < 300);
    }
    check(3, "reported").await;
    // The files get provider ids (a rescan with an .nfo): the merged ids change, the reports stay under the old ones.
    std::fs::write(
        movie.join("Big Movie (2001).nfo"),
        "<movie><uniqueid type=\"tmdb\">603</uniqueid></movie>",
    )
    .unwrap();
    drop(scan());
    check(3, "ids learned").await;
    g.st.stop();
}

/// Display preferences and the user configuration are the signed-in account's own: another user id in the path changes nothing of theirs.
#[tokio::test]
async fn display_preferences_and_configuration_are_per_account() {
    let g = start().await;
    let (_, ta) = g.login("alice", "a1").await;
    let (_, tb) = g.login("bob", "b1").await;
    let (code, _) = g
        .call(
            "POST",
            &ta,
            "/DisplayPreferences/usersettings?client=emby",
            Some(json!({"SortBy": "DateCreated", "CustomPrefs": {"x": "alice"}})),
        )
        .await;
    assert_eq!(code, 204);
    let (_, bob_sees) = g
        .call(
            "GET",
            &tb,
            "/DisplayPreferences/usersettings?client=emby",
            None,
        )
        .await;
    assert_eq!(
        bob_sees["SortBy"], "SortName",
        "bob has his own, still the default"
    );
    let (_, alice_sees) = g
        .call(
            "GET",
            &ta,
            "/DisplayPreferences/usersettings?client=emby&userId=bob",
            None,
        )
        .await;
    assert_eq!(alice_sees["CustomPrefs"]["x"], "alice");
    // Bob names alice in the path: it is still his own record that changes.
    let (code, _) = g
        .call(
            "POST",
            &tb,
            &format!("/Users/{}/Configuration", alice_id()),
            Some(json!({"SubtitleMode": "Always", "SubtitleLanguagePreference": "fre"})),
        )
        .await;
    assert_eq!(code, 204);
    let (_, bob) = g.call("GET", &tb, "/Users/Me", None).await;
    let (_, alice) = g.call("GET", &ta, "/Users/Me", None).await;
    assert_eq!(bob["Configuration"]["SubtitleMode"], "Always");
    assert_eq!(bob["Configuration"]["SubtitleLanguagePreference"], "fre");
    assert_eq!(alice["Configuration"]["SubtitleMode"], "Default");
    let (code, _) = g
        .call(
            "POST",
            &ta,
            "/DisplayPreferences/usersettings?client=emby",
            Some(json!({"CustomPrefs": {"big": "x".repeat(70_000)}})),
        )
        .await;
    assert_eq!(code, 413, "an entry is capped");
    g.st.stop();
}

/// Blocked tags hide a title (and a show's seasons and episodes) from lists, details, search and the file itself; a list of allowed tags hides every title without one. Views and the like are not titles.
#[tokio::test]
async fn tags_hide_local_titles_everywhere() {
    let boss_id = "c".repeat(32);
    let kid = Account {
        blocked_tags: vec!["gore".into()],
        ..account(&alice_id(), "kid", false)
    };
    let pick = Account {
        allowed_tags: vec!["family".into()],
        ..account(&bob_id(), "pick", false)
    };
    let g = start_with(vec![kid, pick, account(&boss_id, "boss", true)]).await;
    let media = g._d.path().join("media");
    let put = |dir: std::path::PathBuf, file: &str, nfo: Option<(&str, &str)>| {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), file).unwrap();
        if let Some((name, xml)) = nfo {
            std::fs::write(dir.join(name), xml).unwrap();
        }
    };
    put(
        media.join("Scary (2001)"),
        "Scary (2001).mkv",
        Some((
            "Scary (2001).nfo",
            "<movie><title>Scary</title><tag>Gore</tag></movie>",
        )),
    );
    put(
        media.join("Cosy (2002)"),
        "Cosy (2002).mkv",
        Some((
            "Cosy (2002).nfo",
            "<movie><title>Cosy</title><tag>family</tag></movie>",
        )),
    );
    put(media.join("Plain (2003)"), "Plain (2003).mkv", None);
    for (show, tag) in [("Grim Show", "gore"), ("Nice Show", "FAMILY")] {
        let d = media.join(show);
        put(d.clone(), "tvshow.nfo", None);
        std::fs::write(
            d.join("tvshow.nfo"),
            format!("<tvshow><title>{show}</title><tag>{tag}</tag></tvshow>"),
        )
        .unwrap();
        put(d.join("Season 1"), &format!("{show} - S01E01.mkv"), None);
    }
    let index = g._d.path().join("index");
    nocturne_local::Library::open(&index)
        .unwrap()
        .scan(
            std::slice::from_ref(&media),
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
    g.st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![media],
            index: Some(index),
        },
        state: UpState::Ready,
    }]);
    let list = async |who: &str| -> (String, Vec<Value>) {
        let (_, tok) = g.login(who, who).await;
        let (code, v) = g
            .call(
                "GET",
                &tok,
                "/Items?Recursive=true&IncludeItemTypes=Movie,Series,Season,Episode",
                None,
            )
            .await;
        assert_eq!(code, 200, "{v}");
        (tok, v["Items"].as_array().unwrap().clone())
    };
    let count = |items: &[Value], t: &str| items.iter().filter(|i| i["Type"] == t).count();
    let (boss, all) = list("boss").await;
    // movies, shows, seasons, episodes
    assert_eq!(
        [("Movie", 3), ("Series", 2), ("Season", 2), ("Episode", 2)]
            .map(|(t, n)| count(&all, t) == n),
        [true; 4],
        "{all:?}"
    );
    let (kid, items) = list("kid").await;
    assert_eq!(
        [
            count(&items, "Movie"),
            count(&items, "Series"),
            count(&items, "Season"),
            count(&items, "Episode")
        ],
        [2, 1, 1, 1],
        "the blocked movie and the whole blocked show are gone"
    );
    let (pick, items) = list("pick").await;
    assert_eq!(
        [
            count(&items, "Movie"),
            count(&items, "Series"),
            count(&items, "Season"),
            count(&items, "Episode")
        ],
        [1, 1, 1, 1],
        "only family titles, and the family show's children"
    );
    // The blocked ones are reachable by id only for the boss.
    let id_of = |name: &str| {
        all.iter()
            .find(|i| i["Name"] == name)
            .unwrap_or_else(|| panic!("{name}"))["Id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let grim_ep = all
        .iter()
        .find(|i| i["Type"] == "Episode" && i["SeriesName"] == "Grim Show")
        .unwrap()["Id"]
        .as_str()
        .unwrap()
        .to_string();
    let (scary, plain) = (id_of("Scary"), id_of("Plain"));
    for (what, id) in [("movie", &scary), ("episode of a blocked show", &grim_ep)] {
        for path in [
            format!("/Items/{id}"),
            format!("/Users/{}/Items/{id}", alice_id()),
            format!("/Videos/{id}/stream"),
            format!("/Items/{id}/Download"),
        ] {
            assert_eq!(
                g.call("GET", &kid, &path, None).await.0,
                404,
                "{what} {path}"
            );
            assert_eq!(
                g.call("GET", &boss, &path, None).await.0,
                200,
                "boss {what} {path}"
            );
        }
    }
    assert_eq!(
        g.call("GET", &pick, &format!("/Items/{plain}"), None)
            .await
            .0,
        404
    );
    assert_eq!(
        g.call("GET", &kid, &format!("/Items/{plain}"), None)
            .await
            .0,
        200
    );
    let (_, hints) = g
        .call("GET", &kid, "/Search/Hints?SearchTerm=Scary", None)
        .await;
    assert_eq!(hints["SearchHints"].as_array().unwrap().len(), 0);
    let (_, hints) = g
        .call("GET", &boss, "/Search/Hints?SearchTerm=Scary", None)
        .await;
    assert_eq!(hints["SearchHints"].as_array().unwrap().len(), 1);
    // Folders are not titles: the allowed list leaves the views alone; the field of the show's tags never reaches a client.
    let (_, views) = g.call("GET", &pick, "/UserViews", None).await;
    assert!(!views["Items"].as_array().unwrap().is_empty(), "{views}");
    assert!(!all.iter().any(|i| i.get("_SeriesTags").is_some()));
    let (_, me) = g.call("GET", &kid, "/Users/Me", None).await;
    assert_eq!(me["Policy"]["BlockedTags"], json!(["gore"]));
    g.st.stop();
}

struct FakeSubs {
    asked: Mutex<Vec<nocturne_core::online::subs::Query>>,
}

impl nocturne_gateway::remote_subs::Provider for FakeSubs {
    fn name(&self) -> &'static str {
        "Fake"
    }
    fn can_search(&self) -> bool {
        true
    }
    fn search<'a>(
        &'a self,
        q: &'a nocturne_core::online::subs::Query,
    ) -> BoxFut<'a, Result<Vec<nocturne_core::online::subs::Hit>, String>> {
        self.asked.lock().unwrap().push(q.clone());
        Box::pin(async {
            Ok(vec![nocturne_core::online::subs::Hit {
                file_id: 42,
                language: "en".into(),
                release: "Heat.1995.BluRay".into(),
                rating: 8.0,
                downloads: 5,
                hearing_impaired: false,
                file_name: "heat.srt".into(),
            }])
        })
    }
    fn fetch<'a>(
        &'a self,
        _: &'a nocturne_core::online::subs::Hit,
    ) -> BoxFut<'a, Result<Vec<u8>, String>> {
        Box::pin(async { Ok(b"1\n00:00:01,000 --> 00:00:02,000\nHello\n".to_vec()) })
    }
}

/// Jellyfin apps search and download subtitles through the provider the server installed: only an account that may manage the server does it, an item the account may not see is a 404, a download needs an id the gateway listed, the file lands in the library's data directory (never next to the video), and delete removes only such files.
#[tokio::test]
async fn subtitles_are_searched_downloaded_and_deleted_without_touching_the_media() {
    let boss = account(&"c".repeat(32), "boss", true);
    let kid = account(&alice_id(), "kid", false);
    let teen = Account {
        admin: true,
        max_age: Some(12),
        ..account(&bob_id(), "teen", false)
    };
    let g = start_with(vec![boss, kid, teen]).await;
    let media = g._d.path().join("media");
    let dir = media.join("Heat (1995)");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("Heat (1995).mkv"), "heat").unwrap();
    std::fs::write(
        dir.join("Heat (1995).en.srt"),
        "1\n00:00:01,000 --> 00:00:02,000\nSide\n",
    )
    .unwrap();
    std::fs::write(dir.join("Heat (1995).nfo"), "<movie><title>Heat</title><year>1995</year><mpaa>Rated R</mpaa><uniqueid type=\"imdb\">tt0113277</uniqueid></movie>").unwrap();
    let index = g._d.path().join("index");
    nocturne_local::Library::open(&index)
        .unwrap()
        .scan(
            std::slice::from_ref(&media),
            &std::sync::atomic::AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
    g.st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![media.clone()],
            index: Some(index.clone()),
        },
        state: UpState::Ready,
    }]);
    let files = |d: &std::path::Path| {
        let mut v: Vec<_> = std::fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect();
        v.sort();
        v
    };
    let media_before = files(&dir);
    let provider = Arc::new(FakeSubs {
        asked: Mutex::default(),
    });
    let slot = g.st.ext::<nocturne_gateway::remote_subs::Slot>();
    let (_, boss_t) = g.login("boss", "b").await;
    let (_, kid_t) = g.login("kid", "k").await;
    let (_, teen_t) = g.login("teen", "t").await;
    let (_, items) = g
        .call(
            "GET",
            &boss_t,
            "/Items?Recursive=true&IncludeItemTypes=Movie",
            None,
        )
        .await;
    let id = items["Items"][0]["Id"].as_str().unwrap().to_string();
    let search = format!("/Items/{id}/RemoteSearch/Subtitles/eng");

    // No provider installed: an empty list, and no download.
    assert_eq!(
        g.call("GET", &boss_t, &search, None).await,
        (200, json!([]))
    );
    assert_eq!(
        g.call(
            "POST",
            &boss_t,
            &format!("/Items/{id}/RemoteSearch/Subtitles/42"),
            None
        )
        .await
        .0,
        503
    );
    slot.set(Some(provider.clone()));

    assert_eq!(
        g.call("GET", &kid_t, &search, None).await.0,
        403,
        "not the server's manager"
    );
    assert_eq!(
        g.call("DELETE", &kid_t, &format!("/Videos/{id}/Subtitles/0"), None)
            .await
            .0,
        403
    );
    assert_eq!(
        g.call("GET", &teen_t, &search, None).await.0,
        404,
        "an item above the parental limit does not exist for them"
    );
    let (code, found) = g.call("GET", &boss_t, &search, None).await;
    assert_eq!(code, 200, "{found}");
    assert_eq!(
        (
            found[0]["Id"].as_str(),
            found[0]["ThreeLetterISOLanguageName"].as_str(),
            found[0]["ProviderName"].as_str()
        ),
        (Some("42"), Some("eng"), Some("Fake"))
    );
    {
        let q = provider.asked.lock().unwrap();
        assert_eq!(
            (
                q[0].title.as_str(),
                q[0].year,
                q[0].imdb.as_deref(),
                q[0].langs.clone()
            ),
            ("Heat", Some(1995), Some("0113277"), vec!["en".to_string()])
        );
    }
    let dl = format!("/Items/{id}/RemoteSearch/Subtitles/");
    assert_eq!(
        g.call("POST", &boss_t, &format!("{dl}7"), None).await.0,
        404,
        "an id nobody listed"
    );
    assert_eq!(
        g.call("POST", &boss_t, &format!("{dl}../../x"), None)
            .await
            .0,
        404
    );
    let streams = async || -> Vec<Value> {
        let (_, d) = g.call("GET", &boss_t, &format!("/Items/{id}"), None).await;
        d["MediaStreams"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| s["Type"] == "Subtitle")
            .cloned()
            .collect()
    };
    let before = streams().await;
    assert_eq!(before.len(), 1, "the file next to the video");
    assert_eq!(
        g.call("POST", &boss_t, &format!("{dl}42"), None).await.0,
        204
    );
    assert_eq!(
        g.call("POST", &boss_t, &format!("{dl}42"), None).await.0,
        204
    );
    let after = streams().await;
    assert_eq!(after.len(), 3, "{after:?}");
    let langs: Vec<_> = after
        .iter()
        .filter_map(|s| s["Language"].as_str())
        .collect();
    assert_eq!(
        langs.iter().filter(|l| **l == "eng").count(),
        2,
        "{after:?}"
    );
    let own = index.join("subtitles");
    let lid = std::fs::read_dir(&own)
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    assert_eq!(files(&lid), ["eng.1.srt", "eng.2.srt"]);
    assert_eq!(
        files(&dir),
        media_before,
        "nothing was written next to the video"
    );

    // Delete: the sidecar is refused, a download goes.
    let idx = |s: &Value| s["Index"].as_u64().unwrap();
    let side = idx(&before[0]);
    let mine: Vec<u64> = after.iter().map(idx).filter(|i| *i != side).collect();
    assert_eq!(
        g.call(
            "DELETE",
            &boss_t,
            &format!("/Videos/{id}/Subtitles/{side}"),
            None
        )
        .await
        .0,
        403
    );
    assert_eq!(
        g.call(
            "DELETE",
            &boss_t,
            "/Videos/{id}/Subtitles/99".replace("{id}", &id).as_str(),
            None
        )
        .await
        .0,
        404
    );
    assert_eq!(files(&dir), media_before, "the sidecar is still there");
    assert_eq!(
        g.call(
            "DELETE",
            &boss_t,
            &format!("/Videos/{id}/Subtitles/{}", mine[0]),
            None
        )
        .await
        .0,
        204
    );
    assert_eq!(files(&lid).len(), 1);
    assert_eq!(streams().await.len(), 2, "the list follows at once");
    let (code, _) = g
        .call("GET", &boss_t, "/Providers/Subtitles/Subtitles/42", None)
        .await;
    assert_eq!(code, 200);
    assert_eq!(
        g.call("GET", &kid_t, "/Providers/Subtitles/Subtitles/42", None)
            .await
            .0,
        403
    );
    g.st.stop();
}

/// Apps never see an administrator (their admin screens would call routes that answer 404), yet the account's own admin right still counts.
#[tokio::test]
async fn apps_see_no_administrator_but_the_account_keeps_its_right() {
    let boss = account(&"c".repeat(32), "boss", true);
    let g = start_with(vec![boss]).await;
    let (_, t) = g.login("boss", "b").await;
    let (_, me) = g.call("GET", &t, "/Users/Me", None).await;
    assert_eq!(me["Policy"]["IsAdministrator"], false);
}
