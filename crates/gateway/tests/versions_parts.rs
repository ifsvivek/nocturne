//! Versions, parts, extras and artwork of local items (docs/dev/PARITY.md rows 1, 3, 8, 15) through a throwaway gateway over a generated library: a film in two versions, a film in two files, a film with extras and every kind of sidecar picture. The files are not real media: nothing here needs ffmpeg.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use nocturne_local::Library;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn write(p: PathBuf, b: &[u8]) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

/// A JPEG of the given size, so a resize has something to do.
fn jpeg(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| {
        image::Rgb([(x % 251) as u8, (y % 241) as u8, 90])
    });
    let mut b = std::io::Cursor::new(vec![]);
    image::DynamicImage::ImageRgb8(img)
        .write_to(&mut b, image::ImageFormat::Jpeg)
        .unwrap();
    b.into_inner()
}

fn media(d: &Path) -> Vec<u8> {
    write(
        d.join("Twin (2020)/Twin (2020) - 1080p.mkv"),
        b"low-res bytes",
    );
    write(
        d.join("Twin (2020)/Twin (2020) - 4K.mkv"),
        b"high-res bytes",
    );
    write(d.join("Other (2021)/Other (2021).mkv"), b"other film");
    write(d.join("Split (2019)/Split (2019) cd1.mkv"), b"first part");
    write(d.join("Split (2019)/Split (2019) cd2.mkv"), b"second part");
    let heat = d.join("Heat (1995)");
    write(heat.join("Heat (1995).mkv"), b"the film");
    write(heat.join("Heat (1995)-trailer.mkv"), b"the trailer");
    write(heat.join("A-featurette.mkv"), b"the featurette");
    write(heat.join("theme.mp3"), b"the theme song");
    write(heat.join("backdrops/loop.mp4"), b"the theme video");
    for (f, b) in [
        ("poster.jpg", &b"poster pic"[..]),
        ("fanart.jpg", b"backdrop pic"),
        ("thumb.jpg", b"thumb pic"),
        ("clearart.png", b"art pic"),
        ("disc.png", b"disc pic"),
        ("logo.png", b"logo pic"),
    ] {
        write(heat.join(f), b);
    }
    let banner = jpeg(400, 100);
    write(heat.join("banner.jpg"), &banner);
    banner
}

struct Gw {
    base: String,
    token: String,
    http: reqwest::Client,
    _tmp: tempfile::TempDir,
}

impl Gw {
    async fn raw(&self, p: &str) -> (u16, Vec<u8>) {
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
        (r.status().as_u16(), r.bytes().await.unwrap().to_vec())
    }

    async fn get(&self, p: &str) -> Value {
        let (s, b) = self.raw(p).await;
        assert_eq!(s, 200, "{p}");
        serde_json::from_slice(&b).unwrap_or_else(|_| panic!("{p}: not JSON"))
    }

    async fn post(&self, p: &str) -> (u16, Value) {
        let r = self
            .http
            .post(format!("{}{p}", self.base))
            .header(
                "Authorization",
                format!(r#"MediaBrowser Token="{}""#, self.token),
            )
            .json(&json!({}))
            .send()
            .await
            .unwrap();
        (r.status().as_u16(), r.json().await.unwrap_or_default())
    }

    async fn id_of(&self, name: &str) -> String {
        let l = self
            .get("/Items?Recursive=true&IncludeItemTypes=Movie")
            .await;
        let it = l["Items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|i| i["Name"] == name)
            .unwrap_or_else(|| panic!("no {name}"));
        it["Id"].as_str().unwrap().into()
    }

    /// The media sources PlaybackInfo offers for an item, in order.
    async fn sources(&self, id: &str, q: &str) -> Vec<Value> {
        let (s, v) = self.post(&format!("/Items/{id}/PlaybackInfo?{q}")).await;
        assert_eq!(s, 200, "PlaybackInfo {id}");
        v["MediaSources"].as_array().unwrap().clone()
    }

    async fn body(&self, p: &str) -> String {
        let (s, b) = self.raw(p).await;
        assert_eq!(s, 200, "{p}");
        String::from_utf8_lossy(&b).into_owned()
    }
}

async fn start() -> (Gw, Vec<u8>) {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("media");
    let banner = media(&root);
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
    (
        Gw {
            base,
            token: auth["AccessToken"].as_str().unwrap().into(),
            http,
            _tmp: tmp,
        },
        banner,
    )
}

fn name_of(v: &Value) -> &str {
    v["Name"].as_str().unwrap()
}

#[tokio::test]
async fn every_version_is_a_source_and_streams_its_own_file() {
    let (g, _) = start().await;
    let twin = g.id_of("Twin").await;
    let srcs = g.sources(&twin, "").await;
    assert_eq!(srcs.len(), 2, "one source per version");
    // The best first, each with an id of its own and its file's size.
    assert_eq!(name_of(&srcs[0]), "4K");
    assert_eq!(name_of(&srcs[1]), "1080p");
    assert_ne!(srcs[0]["Id"], srcs[1]["Id"]);
    assert_eq!(srcs[0]["Size"], 14);
    assert_eq!(srcs[1]["Size"], 13);
    assert!(srcs.iter().all(|s| s["TranscodingUrl"].is_null()));
    let (best, low) = (
        srcs[0]["Id"].as_str().unwrap(),
        srcs[1]["Id"].as_str().unwrap(),
    );
    // The item's detail lists them too, with the same ids.
    let d = g.get(&format!("/Items/{twin}")).await;
    let ids: Vec<&Value> = d["MediaSources"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| &s["Id"])
        .collect();
    assert_eq!(ids, [&srcs[0]["Id"], &srcs[1]["Id"]]);
    // The stream follows the chosen source; none chosen is the best.
    assert_eq!(
        g.body(&format!("/Videos/{twin}/stream")).await,
        "high-res bytes"
    );
    for (msid, want) in [(best, "high-res bytes"), (low, "low-res bytes")] {
        for p in [
            format!("/Videos/{twin}/stream?MediaSourceId={msid}&Static=true"),
            format!("/Videos/{twin}/stream.mkv?MediaSourceId={msid}"),
        ] {
            assert_eq!(g.body(&p).await, want, "{p}");
        }
    }
    // A client that asks for a version gets it first.
    let asked = g.sources(&twin, &format!("MediaSourceId={low}")).await;
    assert_eq!(asked[0]["Id"], low);
}

#[tokio::test]
async fn a_source_of_another_item_is_not_served() {
    let (g, _) = start().await;
    let (twin, other) = (g.id_of("Twin").await, g.id_of("Other").await);
    let theirs = g.sources(&other, "").await[0]["Id"]
        .as_str()
        .unwrap()
        .to_string();
    for p in [
        format!("/Videos/{twin}/stream?MediaSourceId={theirs}"),
        format!("/Videos/{twin}/stream.mkv?MediaSourceId={theirs}&Static=true"),
        format!("/Audio/{twin}/stream?MediaSourceId={theirs}"),
        format!("/Videos/{twin}/{theirs}/Subtitles/0/Stream.vtt"),
        format!("/Videos/{twin}/{theirs}/Trickplay/320/0.jpg"),
    ] {
        assert_eq!(g.raw(&p).await.0, 404, "{p}");
    }
    // The item itself still plays, and an id nobody knows leaves the choice to the gateway.
    assert_eq!(
        g.body(&format!("/Videos/{other}/stream")).await,
        "other film"
    );
    let own = g.sources(&other, "").await[0]["Id"]
        .as_str()
        .unwrap()
        .to_string();
    assert_eq!(
        g.body(&format!("/Videos/{other}/stream?MediaSourceId={own}"))
            .await,
        "other film"
    );
}

#[tokio::test]
async fn a_film_in_parts_has_its_later_parts_as_items() {
    let (g, _) = start().await;
    let split = g.id_of("Split").await;
    let d = g.get(&format!("/Items/{split}")).await;
    assert_eq!(d["PartCount"], 2);
    // Part one is the main source and the item's stream.
    assert_eq!(g.sources(&split, "").await.len(), 1);
    assert_eq!(
        g.body(&format!("/Videos/{split}/stream")).await,
        "first part"
    );
    let more = g.get(&format!("/Videos/{split}/AdditionalParts")).await;
    let parts = more["Items"].as_array().unwrap();
    assert_eq!(
        (parts.len(), more["TotalRecordCount"].as_u64()),
        (1, Some(1))
    );
    let part = parts[0]["Id"].as_str().unwrap();
    assert_ne!(part, split);
    assert_eq!(
        g.body(&format!("/Videos/{part}/stream")).await,
        "second part"
    );
    assert_eq!(g.get(&format!("/Items/{part}")).await["Id"], part);
    // Never a title of its own in a list.
    let l = g.get("/Items?Recursive=true&IncludeItemTypes=Movie").await;
    let names: Vec<&str> = l["Items"].as_array().unwrap().iter().map(name_of).collect();
    assert_eq!(
        names.iter().filter(|n| n.starts_with("Split")).count(),
        1,
        "{names:?}"
    );
    // A film in one file has none.
    let twin = g.id_of("Other").await;
    assert_eq!(
        g.get(&format!("/Videos/{twin}/AdditionalParts")).await["Items"],
        json!([])
    );
}

#[tokio::test]
async fn extras_are_typed_children_and_never_listed() {
    let (g, _) = start().await;
    let heat = g.id_of("Heat").await;
    let d = g.get(&format!("/Items/{heat}")).await;
    assert_eq!(
        (
            d["LocalTrailerCount"].as_u64(),
            d["SpecialFeatureCount"].as_u64()
        ),
        (Some(1), Some(1))
    );
    let trailers = g.get(&format!("/Items/{heat}/LocalTrailers")).await;
    let t = &trailers.as_array().unwrap()[0];
    assert_eq!(
        (t["Type"].as_str(), t["ExtraType"].as_str()),
        (Some("Trailer"), Some("Trailer"))
    );
    assert_eq!(
        (t["IsFolder"].as_bool(), t["ParentId"].as_str()),
        (Some(false), Some(heat.as_str()))
    );
    let tid = t["Id"].as_str().unwrap();
    assert_eq!(
        g.body(&format!("/Videos/{tid}/stream")).await,
        "the trailer"
    );
    for path in ["SpecialFeatures", "Specials"] {
        let f = g.get(&format!("/Items/{heat}/{path}")).await;
        let f = f.as_array().unwrap();
        assert_eq!(f.len(), 1, "{path}");
        assert_eq!(
            (f[0]["Type"].as_str(), f[0]["ExtraType"].as_str()),
            (Some("Video"), Some("Featurette"))
        );
        let fid = f[0]["Id"].as_str().unwrap();
        assert_eq!(
            g.body(&format!("/Videos/{fid}/stream")).await,
            "the featurette"
        );
        assert_eq!(
            g.get(&format!("/Items/{fid}")).await["ExtraType"],
            "Featurette"
        );
    }
    let songs = g.get(&format!("/Items/{heat}/ThemeSongs")).await;
    assert_eq!(songs["Items"].as_array().unwrap().len(), 1);
    assert_eq!(songs["Items"][0]["ExtraType"], "ThemeSong");
    assert_eq!(songs["OwnerId"], heat.as_str());
    let sid = songs["Items"][0]["Id"].as_str().unwrap();
    assert_eq!(
        g.body(&format!("/Audio/{sid}/stream")).await,
        "the theme song"
    );
    let videos = g.get(&format!("/Items/{heat}/ThemeVideos")).await;
    assert_eq!(videos["Items"][0]["ExtraType"], "ThemeVideo");
    // As children of the film: the videos among them.
    let kids = g
        .get(&format!("/Items?ParentId={heat}&IncludeItemTypes=Video"))
        .await;
    let mut kinds: Vec<&str> = kids["Items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["ExtraType"].as_str().unwrap())
        .collect();
    kinds.sort();
    assert_eq!(kinds, ["Featurette", "ThemeVideo", "Trailer"]);
    let all = g.get(&format!("/Items?ParentId={heat}")).await;
    assert_eq!(all["Items"].as_array().unwrap().len(), 4);
    // None of them is in a library list, searched or counted as a film.
    for q in [
        "IncludeItemTypes=Movie",
        "IncludeItemTypes=Movie,Video,Trailer",
        "",
    ] {
        let l = g.get(&format!("/Items?Recursive=true&{q}")).await;
        let names: Vec<&str> = l["Items"].as_array().unwrap().iter().map(name_of).collect();
        assert!(
            l["Items"]
                .as_array()
                .unwrap()
                .iter()
                .all(|i| i["ExtraType"].is_null()),
            "{q}: {names:?}"
        );
    }
    // A film without extras answers empty lists.
    let other = g.id_of("Other").await;
    assert_eq!(
        g.get(&format!("/Items/{other}/LocalTrailers")).await,
        json!([])
    );
    assert_eq!(
        g.get(&format!("/Items/{other}/ThemeSongs")).await["Items"],
        json!([])
    );
}

#[tokio::test]
async fn every_kind_of_sidecar_picture_is_served() {
    let (g, banner) = start().await;
    let heat = g.id_of("Heat").await;
    let d = g.get(&format!("/Items/{heat}")).await;
    let tags = d["ImageTags"].as_object().unwrap();
    for k in ["Primary", "Thumb", "Banner", "Logo", "Art", "Disc"] {
        assert!(tags.contains_key(k), "{k}: {tags:?}");
    }
    assert_eq!(d["BackdropImageTags"].as_array().unwrap().len(), 1);
    for (kind, want) in [
        ("Primary", "poster pic"),
        ("Thumb", "thumb pic"),
        ("Art", "art pic"),
        ("Disc", "disc pic"),
        ("Logo", "logo pic"),
        ("Backdrop", "backdrop pic"),
    ] {
        assert_eq!(
            g.body(&format!("/Items/{heat}/Images/{kind}")).await,
            want,
            "{kind}"
        );
    }
    let (s, b) = g.raw(&format!("/Items/{heat}/Images/Banner")).await;
    assert_eq!((s, b), (200, banner));
    // The info list names every picture.
    let infos = g.get(&format!("/Items/{heat}/Images")).await;
    let types: Vec<&str> = infos
        .as_array()
        .unwrap()
        .iter()
        .map(|i| i["ImageType"].as_str().unwrap())
        .collect();
    for k in [
        "Primary", "Thumb", "Banner", "Logo", "Art", "Disc", "Backdrop",
    ] {
        assert!(types.contains(&k), "{k}: {types:?}");
    }
    // Resized like any other picture.
    let (s, small) = g
        .raw(&format!("/Items/{heat}/Images/Banner?maxWidth=100"))
        .await;
    assert_eq!(s, 200);
    assert!(image::load_from_memory(&small).unwrap().width() <= 100);
    // A kind the film has no picture of is not made up.
    let other = g.id_of("Other").await;
    for k in ["Banner", "Art", "Disc", "Thumb"] {
        assert_eq!(
            g.raw(&format!("/Items/{other}/Images/{k}")).await.0,
            404,
            "{k}"
        );
    }
}
