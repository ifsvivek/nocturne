//! What local items say to Jellyfin clients (docs/dev/PARITY.md, track G2): the fields of a generated library with full `.nfo` files, over HTTP, and the cost of a list on a large index.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::idmap::{Gid, IdMap};
use nocturne_gateway::local_dto::{Ctx, Filter, query};
use nocturne_gateway::rewrite::Aliases;
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use nocturne_local::{
    CastMember, Index, Item, Library, LocalId, Media, Meta, Parsed, Root, ShowInfo,
};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn write(p: PathBuf, b: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

/// A real picture with ffmpeg, else any bytes (nothing here decodes it then).
fn picture(p: PathBuf) -> bool {
    write(p.clone(), b"x");
    Command::new("ffmpeg")
        .args(["-loglevel", "error", "-nostdin", "-y", "-f", "lavfi", "-i"])
        .args(["testsrc2=size=64x96", "-frames:v", "1"])
        .arg(&p)
        .status()
        .is_ok_and(|s| s.success())
}

/// Two films of one set and a show with a special. Returns whether pictures are real.
fn media(d: &Path) -> bool {
    let one = d.join("Alpha (2020)");
    write(one.join("Alpha (2020).mkv"), b"not a video");
    write(
        one.join("Alpha (2020).nfo"),
        br#"<movie><title>Alpha</title><originaltitle>Alfa</originaltitle><sorttitle>Alpha 01</sorttitle><plot>Long.</plot><outline>Short.</outline>
<tagline>Tag.</tagline><premiered>2020-02-31</premiered><genre>Drama</genre><studio>Pics</studio><tag>noir</tag><mpaa>PG-13</mpaa><rating>7.5</rating><criticrating>81</criticrating><runtime>90</runtime>
<uniqueid type="imdb">tt0000001</uniqueid><uniqueid type="tmdb">11</uniqueid><director>Dee Rector</director><credits>Wri Ter</credits>
<actor><name>Ann Actor</name><role>Lead</role></actor><actor><name>Bob Bare</name></actor><set><name>The Set</name><overview>Both.</overview></set></movie>"#,
    );
    write(one.join(".actors/Ann_Actor.jpg"), b"x");
    let real = picture(one.join("poster.jpg"));
    picture(one.join("fanart.jpg"));
    let two = d.join("Beta (2022)");
    write(two.join("Beta (2022).mkv"), b"not a video 2");
    write(
        two.join("Beta (2022).nfo"),
        b"<movie><title>Beta</title><set><name>The Set</name></set></movie>",
    );
    let show = d.join("Saga (2019)");
    write(
        show.join("tvshow.nfo"),
        br#"<tvshow><title>Saga</title><premiered>2019-03</premiered><enddate>2021-01-02</enddate><status>Ended</status><studio>Net One</studio><uniqueid type="tvdb">22</uniqueid><uniqueid type="tvmaze">33</uniqueid><actor><name>Cy Cast</name></actor></tvshow>"#,
    );
    picture(show.join("poster.jpg"));
    picture(show.join("fanart.jpg"));
    write(show.join("Season 01/Saga - S01E01-E02.mkv"), b"ep 1");
    write(
        show.join("Season 01/Saga - S01E01-E02.nfo"),
        b"<episodedetails><title>Start</title><aired>2019-03-04</aired></episodedetails>",
    );
    write(show.join("Specials/Saga - S00E01.mkv"), b"sp 1");
    write(
        show.join("Specials/Saga - S00E01.nfo"),
        b"<episodedetails><title>Extra</title><displayseason>1</displayseason><displayepisode>1</displayepisode></episodedetails>",
    );
    real
}

struct Gw {
    base: String,
    token: String,
    http: reqwest::Client,
    tmp: tempfile::TempDir,
    real: bool,
}

impl Gw {
    async fn get(&self, p: &str) -> Value {
        let r = self
            .http
            .get(format!("{}{p}", self.base))
            .header(
                "Authorization",
                format!(r#"MediaBrowser Token="{}""#, self.token),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200, "{p}");
        r.json().await.unwrap()
    }

    async fn list(&self, q: &str) -> Vec<Value> {
        self.get(&format!("/Items?Recursive=true&{q}")).await["Items"]
            .as_array()
            .unwrap()
            .clone()
    }

    async fn image(&self, id: &str, kind: &str) -> u16 {
        let u = format!("{}/Items/{id}/Images/{kind}", self.base);
        self.http.get(u).send().await.unwrap().status().as_u16()
    }
}

async fn start() -> Gw {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("media");
    let real = media(&root);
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
    let st = State::open_with(paths, cfg, Default::default()).unwrap();
    st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![root],
            index: None,
        },
        state: UpState::Ready,
    }]);
    let pw = st.users.take_unseen().unwrap();
    tokio::spawn(server::run(st.clone()));
    let a = tokio::time::timeout(Duration::from_secs(5), st.wait_listening())
        .await
        .unwrap();
    let base = format!("http://127.0.0.1:{}", a[0].port());
    let http = reqwest::Client::new();
    let auth: Value = http
        .post(format!("{base}/Users/AuthenticateByName"))
        .header(
            "Authorization",
            r#"MediaBrowser Client="T", Device="T", DeviceId="t1", Version="1""#,
        )
        .json(&json!({"Username": "nocturne", "Pw": pw}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let token = auth["AccessToken"].as_str().unwrap().into();
    Gw {
        base,
        token,
        http,
        tmp,
        real,
    }
}

/// Every id at any depth is a gateway id, no value is null and no file path is in the text.
fn sound(v: &Value, tmp: &Path) {
    fn walk(k: &str, v: &Value) {
        match v {
            Value::Object(m) => m.iter().for_each(|(k, v)| walk(k, v)),
            Value::Array(a) => a.iter().for_each(|v| walk(k, v)),
            Value::Null => panic!("{k} is null"),
            Value::String(s) if (k == "Id" || k.ends_with("ItemId") || k == "SeriesId") => {
                assert!(Gid::parse(s).is_some(), "{k}: {s}")
            }
            _ => {}
        }
    }
    walk("", v);
    let text = v.to_string();
    assert!(!text.contains(tmp.to_str().unwrap()), "{text}");
    assert!(!text.contains(".actors") && v.get("Path").is_none());
}

#[tokio::test]
async fn local_items_carry_what_clients_read() {
    let g = start().await;
    let movies = g.list("IncludeItemTypes=Movie").await;
    let alpha = movies.iter().find(|m| m["Name"] == "Alpha").unwrap();
    let id = alpha["Id"].as_str().unwrap();
    let m = g.get(&format!("/Items/{id}")).await;
    sound(&m, g.tmp.path());
    for (k, v) in [
        ("OriginalTitle", json!("Alfa")),
        ("ForcedSortName", json!("Alpha 01")),
        ("SortName", json!("alpha 01")),
        ("Overview", json!("Long.")),
        ("ShortOverview", json!("Short.")),
        ("Taglines", json!(["Tag."])),
        ("Tags", json!(["noir"])),
        ("PremiereDate", json!("2020-02-29T00:00:00.0000000Z")),
        ("ProductionYear", json!(2020)),
        ("OfficialRating", json!("PG-13")),
        ("CommunityRating", json!(7.5)),
        ("CriticRating", json!(81.0)),
        ("RunTimeTicks", json!(54_000_000_000i64)),
        ("CanDelete", json!(false)),
        ("CanDownload", json!(true)),
        ("HasSubtitles", json!(false)),
        ("LocationType", json!("FileSystem")),
        ("MediaType", json!("Video")),
        ("Chapters", json!([])),
    ] {
        assert_eq!(m[k], v, "{k}");
    }
    assert_eq!(m["Studios"][0]["Name"], "Pics");
    assert_eq!(m["GenreItems"][0]["Name"], "Drama");
    assert_eq!(m["MediaStreams"], m["MediaSources"][0]["MediaStreams"]);
    assert_eq!(m["ExternalUrls"].as_array().unwrap().len(), 2);
    assert_eq!(m["Etag"], alpha["Etag"], "a list and a detail answer agree");
    let who: Vec<(&str, &str)> = m["People"]
        .as_array()
        .unwrap()
        .iter()
        .map(|p| (p["Name"].as_str().unwrap(), p["Type"].as_str().unwrap()))
        .collect();
    assert_eq!(
        who,
        [
            ("Ann Actor", "Actor"),
            ("Bob Bare", "Actor"),
            ("Dee Rector", "Director"),
            ("Wri Ter", "Writer")
        ]
    );
    // The sidecar photo is served, a person without one has no tag, and both have a page.
    let (ann, bob) = (&m["People"][0], &m["People"][1]);
    assert_eq!(ann["Role"], "Lead");
    assert!(ann["PrimaryImageTag"].is_string() && bob.get("PrimaryImageTag").is_none());
    assert_eq!(g.image(ann["Id"].as_str().unwrap(), "Primary").await, 200);
    assert_eq!(g.image(bob["Id"].as_str().unwrap(), "Primary").await, 404);
    for (x, kind) in [
        (ann, "Person"),
        (&m["GenreItems"][0], "Genre"),
        (&m["Studios"][0], "Studio"),
    ] {
        let p = g
            .get(&format!("/Items/{}", x["Id"].as_str().unwrap()))
            .await;
        assert_eq!((&p["Type"], &p["Name"]), (&json!(kind), &x["Name"]));
        assert_eq!(p["Id"], x["Id"]);
    }

    // Series, season and episodes.
    let s = &g.list("IncludeItemTypes=Series&Fields=People").await[0];
    sound(s, g.tmp.path());
    let sid = s["Id"].as_str().unwrap();
    assert_eq!(s["Status"], "Ended");
    assert_eq!(s["PremiereDate"], "2019-03-01T00:00:00.0000000Z");
    assert_eq!(s["EndDate"], "2021-01-02T00:00:00.0000000Z");
    assert_eq!(s["ProviderIds"]["TvMaze"], "33");
    assert_eq!(s["People"][0]["Name"], "Cy Cast");
    assert_eq!(
        g.get(&format!("/Items/{sid}")).await["Etag"],
        s["Etag"],
        "series list and detail agree"
    );
    let seasons = g.get(&format!("/Shows/{sid}/Seasons")).await;
    for x in seasons["Items"].as_array().unwrap() {
        sound(x, g.tmp.path());
        assert_eq!(x["ParentBackdropItemId"], sid);
        assert!(x["SeriesPrimaryImageTag"].is_string());
    }
    let eps = g.get(&format!("/Shows/{sid}/Episodes")).await;
    let ep = |n: &str| {
        let a = eps["Items"].as_array().unwrap();
        a.iter().find(|e| e["Name"] == n).unwrap().clone()
    };
    let (e1, sp) = (ep("Start"), ep("Extra"));
    sound(&e1, g.tmp.path());
    assert_eq!(e1["PremiereDate"], "2019-03-04T00:00:00.0000000Z");
    assert_eq!(e1["IndexNumberEnd"], 2);
    assert_eq!(e1["SeasonName"], "Season 1");
    assert_eq!(e1["SeriesStudio"], "Net One");
    for k in [
        "ParentThumbItemId",
        "ParentBackdropItemId",
        "ParentPrimaryImageItemId",
    ] {
        assert_eq!(e1[k], sid, "{k}");
    }
    assert_eq!(g.image(sid, "Thumb").await, 200);
    assert_eq!(sp["SeasonName"], "Specials");
    assert_eq!(sp["AirsBeforeSeasonNumber"], 1);
}

#[tokio::test]
async fn movies_of_one_set_make_a_collection() {
    let g = start().await;
    let sets = g.list("IncludeItemTypes=BoxSet").await;
    assert_eq!(sets.len(), 1);
    let b = &sets[0];
    sound(b, g.tmp.path());
    assert_eq!(
        (&b["Name"], &b["Type"]),
        (&json!("The Set"), &json!("BoxSet"))
    );
    assert_eq!(
        (&b["ChildCount"], &b["Overview"]),
        (&json!(2), &json!("Both."))
    );
    assert_eq!(b["OfficialRating"], "PG-13");
    let id = b["Id"].as_str().unwrap();
    let kids = g.get(&format!("/Items?ParentId={id}")).await;
    assert_eq!(kids["TotalRecordCount"], 2);
    assert_eq!(g.get(&format!("/Items/{id}")).await["Id"], id);
    assert_eq!(g.image(id, "Primary").await, 200);
}

#[tokio::test]
async fn blur_hashes_arrive_after_the_first_request() {
    let g = start().await;
    if !g.real {
        return;
    }
    for _ in 0..100 {
        let m = g.list("IncludeItemTypes=Movie&SearchTerm=Alpha").await;
        let h = &m[0]["ImageBlurHashes"];
        assert!(h.is_object());
        if let (Some(p), Some(_)) = (
            h["Primary"]["local"].as_str(),
            h["Backdrop"]["local"].as_str(),
        ) {
            assert!(nocturne_core::blurhash::decode(p, 4, 4).is_some());
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("no blur hash");
}

/// 10,000 episodes of 200 shows: a list walks the library a fixed number of times, not once per item or show.
#[test]
fn a_list_does_not_walk_the_library_per_item() {
    let t = tempfile::tempdir().unwrap();
    let root = PathBuf::from("/nowhere/shows");
    let meta = |title: String| Meta {
        studios: vec!["Net".into()],
        cast: (0..15)
            .map(|n| CastMember {
                name: format!("{title} actor {n}"),
                ..Default::default()
            })
            .collect(),
        title: Some(title),
        ..Default::default()
    };
    let mut ix = Index {
        roots: vec![Root {
            path: root.clone(),
            available: true,
            dev: None,
        }],
        ..Default::default()
    };
    for s in 0..200 {
        let dir = root.join(format!("Show {s}"));
        for n in 0..50u32 {
            let id = LocalId(ix.items.len() as u64 + 1);
            ix.items.push(Item {
                id,
                path: dir.join(format!("Season 1/e{n}.mkv")),
                root: root.clone(),
                media: Media::Video,
                size: 1,
                mtime_ns: 1,
                dev: 0,
                ino: id.0,
                hash: id.0,
                first_seen: 1,
                missing_since: None,
                unavailable: false,
                parsed: Parsed::Episode {
                    show: format!("Show {s}"),
                    show_year: None,
                    season: 1,
                    episode: n + 1,
                    episode_end: None,
                    title: None,
                    ids: Default::default(),
                },
                nfo: Some(meta(format!("Episode of {s}"))),
                art: Default::default(),
                side_sig: 0,
                probe: None,
            });
        }
        ix.shows.push(ShowInfo {
            dir,
            meta: Some(meta(format!("Show {s}"))),
            art: Default::default(),
            season_posters: Default::default(),
            season_meta: Default::default(),
        });
    }
    ix.next_id = 10_001;
    std::fs::write(
        t.path().join("index.json"),
        serde_json::to_vec(&ix).unwrap(),
    )
    .unwrap();
    let lib = Library::open(t.path()).unwrap();
    let (ids, alias) = (IdMap::in_memory(), Aliases::default());
    let c = Ctx {
        ids: &ids,
        alias: &alias,
        server_id: "s",
        src: SourceId(1),
    };
    for (kind, n) in [("episode", 10_000), ("series", 200)] {
        let f = Filter {
            types: vec![kind.into()],
            recursive: true,
            ..Default::default()
        };
        let before = nocturne_local::walks();
        let t0 = std::time::Instant::now();
        let v = query(&lib, &f, &c);
        let walks = nocturne_local::walks() - before;
        println!("{n} {kind}: {:?}, {} ids", t0.elapsed(), ids.len());
        assert_eq!(v.len(), n);
        let studio = |d: &Value| d["Studios"][0]["Name"] == "Net";
        assert!(v.iter().all(studio), "the nfo is in the list");
        assert!(walks <= 3, "{walks} walks for {n} {kind} items");
    }
}
