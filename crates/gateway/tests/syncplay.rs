//! SyncPlay hosted by the gateway, in process: a generated local library, accounts from a host directory, and members over real HTTP and WebSockets. Two of the tests are raw protocol clients; one is NOCTURNE's own client (`nocturne_jellyfin_user::syncplay`) with its engine. No keyring, no real server.
use futures_util::StreamExt;
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::policy::{Account, BoxFut, Directory};
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use nocturne_gateway::syncplay::{Groups, MAX_MEMBERS};
use nocturne_jellyfin_user::syncplay::ws::{self, SocketEvent};
use nocturne_jellyfin_user::syncplay::*;
use nocturne_jellyfin_user::{Session, UserClient, UserConfirmed};
use nocturne_local::Library;
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio_tungstenite::WebSocketStream;
use tokio_tungstenite::tungstenite::{Message, protocol::Role};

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

struct Gw {
    st: State,
    base: String,
    http: reqwest::Client,
    _tmp: tempfile::TempDir,
}

/// alice and bob see the library, kid does not, guest keeps no history.
async fn start() -> Gw {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("media");
    for t in ["Alpha (2020)", "Beta (2022)"] {
        let d = root.join(t);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join(format!("{t}.mkv")), "not a video").unwrap();
        std::fs::write(
            d.join(format!("{t}.nfo")),
            "<movie><runtime>90</runtime></movie>",
        )
        .unwrap();
    }
    let mut lib = Library::open(tmp.path().join("local/3")).unwrap();
    lib.scan(std::slice::from_ref(&root), &AtomicBool::new(false), |_| {})
        .unwrap();
    let paths = Paths {
        data: tmp.path().join("gateway"),
        runtime: None,
        settings: None,
        sources: None,
    };
    let cfg = Config {
        gw: GatewaySettings {
            port: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    let st = State::open(paths, cfg).unwrap();
    st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![root],
            index: None,
        },
        state: UpState::Ready,
    }]);
    // Ids are made at run time so no token-like literal sits in the tree.
    let account = |c: &str, name: &str| Account::full(c.repeat(32), name.into());
    let mut kid = account("c", "kid");
    kid.sources = Some(vec![]);
    let mut guest = account("d", "guest");
    guest.history = false;
    st.set_directory(Some(Arc::new(Dir(vec![
        account("a", "alice"),
        account("b", "bob"),
        kid,
        guest,
    ]))));
    tokio::spawn(server::run(st.clone()));
    let addrs = tokio::time::timeout(Duration::from_secs(5), st.wait_listening())
        .await
        .unwrap();
    Gw {
        st,
        base: format!("http://127.0.0.1:{}", addrs[0].port()),
        // The gateway closes a connection that is idle for 10 s, just as long as a group waits: do not reuse one at that moment.
        http: reqwest::Client::builder()
            .pool_idle_timeout(Duration::from_secs(5))
            .build()
            .unwrap(),
        _tmp: tmp,
    }
}

impl Gw {
    /// (token, user id)
    async fn login(&self, name: &str, dev: &str) -> (String, String) {
        let v: Value = self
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
            .unwrap()
            .json()
            .await
            .unwrap();
        (
            v["AccessToken"].as_str().unwrap().into(),
            v["User"]["Id"].as_str().unwrap().into(),
        )
    }

    async fn call(&self, tok: &str, m: &str, path: &str, body: Option<Value>) -> (u16, Value) {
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

    async fn member(&self, name: &str, dev: &str) -> Raw<'_> {
        let (tok, _) = self.login(name, dev).await;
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
        let ws =
            WebSocketStream::from_raw_socket(r.upgrade().await.unwrap(), Role::Client, None).await;
        let mut m = Raw { g: self, tok, ws };
        // The first frame shows the socket is registered.
        let first = m.frame(Duration::from_secs(5)).await.unwrap();
        assert_eq!(first["MessageType"], "ForceKeepAlive");
        m
    }

    async fn movies(&self, tok: &str) -> Vec<String> {
        let (_, v) = self
            .call(
                tok,
                "GET",
                "/Items?Recursive=true&IncludeItemTypes=Movie&SortBy=SortName",
                None,
            )
            .await;
        let ids: Vec<String> = v["Items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| i["Id"].as_str().unwrap().into())
            .collect();
        assert_eq!(ids.len(), 2);
        ids
    }
}

/// A protocol client without any rules of its own.
struct Raw<'a> {
    g: &'a Gw,
    tok: String,
    ws: WebSocketStream<reqwest::Upgraded>,
}

impl Raw<'_> {
    async fn frame(&mut self, wait: Duration) -> Option<Value> {
        loop {
            let m = tokio::time::timeout(wait, self.ws.next()).await.ok()??;
            if let Ok(Message::Text(t)) = m {
                return serde_json::from_str(t.as_str()).ok();
            }
        }
    }

    /// `Data` of the next SyncPlay frame and its command or update type.
    async fn next(&mut self) -> (String, Value) {
        loop {
            let f = self
                .frame(Duration::from_secs(14))
                .await
                .expect("a frame in time");
            let d = f["Data"].clone();
            match f["MessageType"].as_str() {
                Some("SyncPlayCommand") => return (d["Command"].as_str().unwrap().into(), d),
                Some("SyncPlayGroupUpdate") => {
                    let kind = match d["Type"].as_str().unwrap() {
                        "StateUpdate" => format!("={}", d["Data"]["State"].as_str().unwrap()),
                        k => k.to_string(),
                    };
                    return (kind, d);
                }
                _ => {}
            }
        }
    }

    /// The next frames are exactly these; returns their `Data`.
    async fn expect(&mut self, kinds: &[&str]) -> Vec<Value> {
        let mut out = vec![];
        for k in kinds {
            let (got, d) = self.next().await;
            assert_eq!(got, *k, "{d}");
            out.push(d);
        }
        out
    }

    async fn post(&self, what: &str, body: Value) -> u16 {
        self.g
            .call(&self.tok, "POST", &format!("/SyncPlay/{what}"), Some(body))
            .await
            .0
    }

    async fn ready(&self, entry: &str) {
        let b = json!({"When": "2026-01-01T00:00:00.000Z", "PositionTicks": 0, "IsPlaying": false, "PlaylistItemId": entry});
        assert_eq!(self.post("Ready", b).await, 204);
    }
}

fn text(v: &Value) -> String {
    v.as_str().unwrap().to_string()
}

#[tokio::test]
async fn two_clients_watch_together() {
    let g = start().await;
    let mut a = g.member("alice", "a1").await;
    let mut b = g.member("bob", "b1").await;
    let ids = g.movies(&a.tok).await;

    // Outside a group.
    assert_eq!(b.post("Pause", Value::Null).await, 204);
    b.expect(&["NotInGroup"]).await;
    assert_eq!(
        b.post("Join", json!({"GroupId": "e".repeat(32)})).await,
        204
    );
    b.expect(&["GroupDoesNotExist"]).await;
    assert_eq!(b.post("Join", json!({})).await, 400);

    // Create and join.
    assert_eq!(a.post("New", json!({"GroupName": "  "})).await, 400);
    let (code, info) = g
        .call(
            &a.tok,
            "POST",
            "/SyncPlay/New",
            Some(json!({"GroupName": "Movie night"})),
        )
        .await;
    assert_eq!(code, 200);
    assert_eq!(info["Participants"], json!(["alice"]));
    assert_eq!(info["State"], "Idle");
    let gid = text(&info["GroupId"]);
    a.expect(&["GroupJoined", "=Idle"]).await;
    let (_, l) = g.call(&b.tok, "GET", "/SyncPlay/List", None).await;
    assert_eq!(l[0]["GroupName"], "Movie night");
    assert_eq!(b.post("Join", json!({"groupId": gid})).await, 204);
    b.expect(&["GroupJoined", "=Idle"]).await;
    let d = a.expect(&["UserJoined"]).await;
    assert_eq!(d[0]["Data"], "bob");
    let (code, one) = g
        .call(&b.tok, "GET", &format!("/SyncPlay/{gid}"), None)
        .await;
    assert_eq!(
        (code, one["Participants"].clone()),
        (200, json!(["alice", "bob"]))
    );

    // Queue, both ready, start at the same moment.
    let q = json!({"PlayingQueue": ids, "PlayingItemPosition": 0, "StartPositionTicks": 0});
    assert_eq!(a.post("SetNewQueue", q).await, 204);
    let qa = a.expect(&["PlayQueue", "=Waiting"]).await.remove(0);
    let qb = b.expect(&["PlayQueue", "=Waiting"]).await.remove(0);
    assert_eq!(qa, qb);
    assert_eq!(qa["Data"]["Playlist"][0]["ItemId"], ids[0]);
    let entry = text(&qa["Data"]["Playlist"][0]["PlaylistItemId"]);
    a.ready(&entry).await;
    b.ready(&entry).await;
    let ca = a.expect(&["Unpause", "=Playing"]).await.remove(0);
    let cb = b.expect(&["Unpause", "=Playing"]).await.remove(0);
    assert_eq!(ca, cb);
    assert_eq!(ca["PlaylistItemId"], entry);
    let ms = |v: &Value| parse_utc_ms(v.as_str().unwrap()).unwrap();
    assert!(ms(&ca["When"]) > ms(&ca["EmittedAt"]));

    // Pause, seek, unpause from either side arrive in the same order for both.
    let hour = 3_600i64 * 10_000_000;
    assert_eq!(b.post("Pause", json!({})).await, 204);
    assert_eq!(a.post("Seek", json!({"PositionTicks": hour})).await, 204);
    a.ready(&entry).await;
    assert_eq!(b.post("Unpause", json!({})).await, 204);
    b.ready(&entry).await;
    let order = [
        "Pause", "=Paused", "Seek", "=Waiting", "Unpause", "=Playing",
    ];
    let (sa, sb) = (a.expect(&order).await, b.expect(&order).await);
    assert_eq!(sa, sb);
    assert_eq!(sa[2]["PositionTicks"], hour);
    assert_eq!(sa[4]["PositionTicks"], hour);
    // Past the end: the runtime of the film (90 min).
    assert_eq!(
        a.post("Seek", json!({"PositionTicks": 10 * hour})).await,
        204
    );
    let s = a.expect(&["Seek", "=Waiting"]).await;
    assert_eq!(s[0]["PositionTicks"], hour * 3 / 2);
    b.expect(&["Seek", "=Waiting"]).await;

    // Bob says nothing: the group goes on after 10 s.
    a.ready(&entry).await;
    let t = std::time::Instant::now();
    a.expect(&["Unpause", "=Playing"]).await;
    assert!(t.elapsed() > Duration::from_secs(8), "{:?}", t.elapsed());
    b.expect(&["Unpause", "=Playing"]).await;

    // Next, asked by both at the end of the item, moves once.
    let next = json!({"PlaylistItemId": entry});
    assert_eq!(a.post("NextItem", next.clone()).await, 204);
    assert_eq!(b.post("NextItem", next).await, 204);
    let n = b.expect(&["PlayQueue", "=Waiting"]).await;
    assert_eq!(n[0]["Data"]["PlayingItemIndex"], 1);
    a.expect(&["PlayQueue", "=Waiting"]).await;

    // Leaving; the empty group is gone.
    assert_eq!(b.post("Leave", json!({})).await, 204);
    b.expect(&["GroupLeft"]).await;
    a.expect(&["UserLeft"]).await;
    assert_eq!(a.post("Leave", json!({})).await, 204);
    a.expect(&["GroupLeft"]).await;
    let (_, l) = g.call(&a.tok, "GET", "/SyncPlay/List", None).await;
    assert_eq!(l, json!([]));
    let (code, _) = g
        .call(&a.tok, "GET", &format!("/SyncPlay/{gid}"), None)
        .await;
    assert_eq!(code, 404);
    g.st.stop();
}

#[tokio::test]
async fn who_may_take_part_and_what_may_be_queued() {
    let g = start().await;
    let mut a = g.member("alice", "a1").await;
    let mut kid = g.member("kid", "k1").await;
    let mut guest = g.member("guest", "g1").await;
    let ids = g.movies(&a.tok).await;
    let policy = |t: String| {
        let g = &g;
        async move { g.call(&t, "GET", "/Users/Me", None).await.1["Policy"]["SyncPlayAccess"].clone() }
    };
    assert_eq!(policy(a.tok.clone()).await, "CreateAndJoinGroups");
    assert_eq!(policy(guest.tok.clone()).await, "None");

    // A guest may do nothing, and sees no groups.
    let (_, info) = g
        .call(
            &a.tok,
            "POST",
            "/SyncPlay/New",
            Some(json!({"GroupName": "A"})),
        )
        .await;
    let gid = text(&info["GroupId"]);
    a.expect(&["GroupJoined", "=Idle"]).await;
    for (what, body) in [
        ("New", json!({"GroupName": "G"})),
        ("Join", json!({"GroupId": gid})),
    ] {
        assert_eq!(guest.post(what, body).await, 403, "{what}");
        guest.expect(&["LibraryAccessDenied"]).await;
    }
    let (_, l) = g.call(&guest.tok, "GET", "/SyncPlay/List", None).await;
    assert_eq!(l, json!([]));

    // kid is in while nothing is queued: a film kid cannot see is refused, whoever asks.
    assert_eq!(kid.post("Join", json!({"GroupId": gid})).await, 204);
    kid.expect(&["GroupJoined", "=Idle"]).await;
    a.expect(&["UserJoined"]).await;
    let q = json!({"PlayingQueue": ids, "PlayingItemPosition": 0, "StartPositionTicks": 0});
    assert_eq!(kid.post("SetNewQueue", q.clone()).await, 204);
    kid.expect(&["LibraryAccessDenied"]).await;
    assert_eq!(a.post("SetNewQueue", q.clone()).await, 204);
    a.expect(&["LibraryAccessDenied"]).await;
    // An id nobody knows.
    let unknown = json!({"ItemIds": ["f".repeat(32)], "Mode": "Queue"});
    assert_eq!(a.post("Queue", unknown).await, 204);
    a.expect(&["LibraryAccessDenied"]).await;

    // Without kid it plays, and then kid can neither see nor join the group.
    kid.post("Leave", json!({})).await;
    kid.expect(&["GroupLeft"]).await;
    a.expect(&["UserLeft"]).await;
    assert_eq!(a.post("SetNewQueue", q).await, 204);
    a.expect(&["PlayQueue", "=Waiting"]).await;
    let (_, l) = g.call(&kid.tok, "GET", "/SyncPlay/List", None).await;
    assert_eq!(l, json!([]));
    assert_eq!(kid.post("Join", json!({"GroupId": gid})).await, 204);
    kid.expect(&["LibraryAccessDenied"]).await;
    g.st.stop();
}

#[tokio::test]
async fn lost_sockets_and_full_groups() {
    let g = start().await;
    g.st.ext::<Groups>().grace_ms.store(300, Ordering::Relaxed);
    let mut a = g.member("alice", "a1").await;
    let mut b = g.member("bob", "b1").await;
    let ids = g.movies(&a.tok).await;
    let (_, info) = g
        .call(
            &a.tok,
            "POST",
            "/SyncPlay/New",
            Some(json!({"GroupName": "A"})),
        )
        .await;
    let gid = text(&info["GroupId"]);
    a.expect(&["GroupJoined", "=Idle"]).await;
    b.post("Join", json!({"GroupId": gid})).await;
    b.expect(&["GroupJoined", "=Idle"]).await;
    a.expect(&["UserJoined"]).await;
    let q = json!({"PlayingQueue": ids, "PlayingItemPosition": 0, "StartPositionTicks": 0});
    a.post("SetNewQueue", q).await;
    let d = a.expect(&["PlayQueue", "=Waiting"]).await;
    a.ready(&text(&d[0]["Data"]["Playlist"][0]["PlaylistItemId"]))
        .await;

    // Bob's socket goes while the group waits for him: it starts at once, and he is dropped when he stays away.
    let t = std::time::Instant::now();
    drop(b);
    a.expect(&["Unpause", "=Playing", "UserLeft"]).await;
    assert!(t.elapsed() < Duration::from_secs(6), "{:?}", t.elapsed());

    // Members without a socket count until the grace is over; one more than the limit is refused.
    g.st.ext::<Groups>()
        .grace_ms
        .store(60_000, Ordering::Relaxed);
    for i in 1..=MAX_MEMBERS {
        let (tok, _) = g.login("bob", &format!("x{i}")).await;
        let join = Some(json!({"GroupId": gid}));
        let (code, _) = g.call(&tok, "POST", "/SyncPlay/Join", join).await;
        assert_eq!(code, if i < MAX_MEMBERS { 204 } else { 409 }, "device {i}");
    }
    g.st.stop();
}

/// NOCTURNE's own client: its REST calls, its socket and its engine.
struct App {
    api: UserClient,
    engine: Engine,
    rx: std::sync::mpsc::Receiver<SocketEvent>,
    task: tokio::task::JoinHandle<()>,
}

impl App {
    async fn new(g: &Gw, name: &str) -> Self {
        let (tok, user_id) = g.login(name, &format!("app-{name}")).await;
        let api = UserClient::from_session(
            &g.base,
            &Session {
                access_token: tok,
                user_id,
                server_id: "s".into(),
                user_name: name.into(),
                is_admin: false,
            },
        )
        .unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let task = tokio::spawn(ws::run(api.clone(), tx));
        let mut engine = Engine::new(Tuning::default());
        for _ in 0..3 {
            engine.time.add(api.syncplay_time_sample().await.unwrap());
        }
        assert!(
            engine.time.offset().abs() < 100.0,
            "one machine, one clock: {}",
            engine.time.offset()
        );
        let app = Self {
            api,
            engine,
            rx,
            task,
        };
        assert_eq!(app.event().await, SocketEvent::Connected);
        app
    }

    async fn event(&self) -> SocketEvent {
        for _ in 0..600 {
            if let Ok(e) = self.rx.try_recv() {
                return e;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("no socket event in time");
    }

    /// Feed the engine until it wants something the test looks for.
    async fn until<T>(&mut self, snap: Option<PlayerSnap>, f: impl Fn(&Out) -> Option<T>) -> T {
        loop {
            let outs = match self.event().await {
                SocketEvent::Message(Incoming::Group(u)) => self.engine.group_update(u, now_ms()),
                SocketEvent::Message(Incoming::Command(c)) => {
                    self.engine.command(c, now_ms(), snap)
                }
                _ => vec![],
            };
            if let Some(t) = outs.iter().find_map(&f) {
                return t;
            }
        }
    }
}

#[tokio::test]
async fn the_apps_own_client_follows_a_group() {
    let g = start().await;
    let yes = UserConfirmed::i_have_asked_the_user();
    let (mut a, mut b) = (App::new(&g, "alice").await, App::new(&g, "bob").await);
    let (tok, _) = g.login("alice", "list").await;
    let ids = g.movies(&tok).await;
    assert!(a.api.syncplay_access().await.unwrap().can_create());

    let joined = |o: &Out| matches!(o, Out::Joined(_)).then_some(());
    let made = a.api.syncplay_new("Night", yes).await.unwrap().unwrap();
    a.until(None, joined).await;
    assert_eq!(b.api.syncplay_list().await.unwrap()[0], made);
    b.api.syncplay_join(&made.group_id, yes).await.unwrap();
    b.until(None, joined).await;
    a.api
        .syncplay_ping(a.engine.time.ping(), yes)
        .await
        .unwrap();

    let q = NewQueue {
        item_ids: ids.clone(),
        start_index: 1,
        start_ticks: 0,
    };
    a.api.syncplay_set_new_queue(&q, yes).await.unwrap();
    let still = PlayerSnap {
        pos_ticks: 0,
        playing: false,
    };
    for m in [&mut a, &mut b] {
        let switched = m
            .until(None, |o| match o {
                Out::Queue {
                    queue,
                    switch: true,
                } => queue.playing().map(|i| i.item_id.clone()),
                _ => None,
            })
            .await;
        assert_eq!(switched, ids[1]);
        assert_eq!(m.engine.start_ticks(now_ms()), 0);
        let r = m.engine.report(now_ms(), still).unwrap();
        m.api.syncplay_report(false, &r, yes).await.unwrap();
    }
    for m in [&mut a, &mut b] {
        let in_ms = m
            .until(Some(still), |o| match o {
                Out::Apply {
                    in_ms,
                    op: Op::Unpause { pos_ticks: 0 },
                    ..
                } => Some(*in_ms),
                _ => None,
            })
            .await;
        assert!(in_ms <= 3_000.0, "{in_ms}");
        assert_eq!(m.engine.group().unwrap().participants.len(), 2);
    }
    let running = PlayerSnap {
        pos_ticks: 0,
        playing: true,
    };
    b.api.syncplay_seek(600_000_000, yes).await.unwrap();
    for m in [&mut a, &mut b] {
        m.until(Some(running), |o| {
            matches!(
                o,
                Out::Apply {
                    op: Op::Seek {
                        pos_ticks: 600_000_000
                    },
                    ..
                }
            )
            .then_some(())
        })
        .await;
    }
    b.api.syncplay_leave(yes).await.unwrap();
    b.until(None, |o| matches!(o, Out::Left).then_some(()))
        .await;
    a.until(None, |o| match o {
        Out::Notice(s) if s.starts_with("bob left") => Some(()),
        _ => None,
    })
    .await;
    a.task.abort();
    b.task.abort();
    g.st.stop();
}
