//! Chapters, chapter pictures, trickplay sheets and media segments of a local film, through a gateway with no Jellyfin server. The clip (with chapters) is made by ffmpeg in a temp dir and probed by the index; the pictures and sheets the server's jobs would cut are put into the index directory by hand (the cutting itself is tested in `nocturne-server`). Skipped when ffmpeg or ffprobe is missing.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::limits::{Buckets, Limits};
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use nocturne_local::{chapters, trickplay};
use serde_json::{Value, json};
use std::process::Command;
use std::time::Duration;

fn snapshot(p: &std::path::Path) -> Vec<(std::path::PathBuf, Vec<u8>)> {
    let mut out = vec![];
    let mut stack = vec![p.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            if e.path().is_dir() {
                stack.push(e.path());
            } else {
                out.push((e.path(), std::fs::read(e.path()).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn chapters_trickplay_and_segments_of_a_local_film() {
    let have = |t: &str| {
        Command::new(t)
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
    };
    if !have("ffmpeg") || !have("ffprobe") {
        eprintln!("skipped: ffmpeg/ffprobe not installed");
        return;
    }
    let tmp = tempfile::tempdir().unwrap();
    let film = tmp.path().join("media/Film (2020)");
    std::fs::create_dir_all(&film).unwrap();
    let meta = tmp.path().join("chapters.ffmeta");
    std::fs::write(
        &meta,
        ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=8000\ntitle=Intro\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=8000\nEND=20000\ntitle=Part A\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=20000\nEND=25000\ntitle=Credits\n",
    )
    .unwrap();
    let ok = Command::new("ffmpeg")
        .args([
            "-v",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc=d=25:s=320x240:r=10",
            "-i",
        ])
        .arg(&meta)
        .args([
            "-map_metadata",
            "1",
            "-map_chapters",
            "1",
            "-pix_fmt",
            "yuv420p",
            "-c:v",
            "mpeg4",
        ])
        .arg(film.join("Film (2020).mkv"))
        .status()
        .unwrap()
        .success();
    assert!(ok);
    let media = tmp.path().join("media");
    let index = tmp.path().join("local").join("3");
    let mut lib = nocturne_local::Library::open(&index).unwrap();
    lib.scan(
        std::slice::from_ref(&media),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    lib.probe_missing(&std::sync::atomic::AtomicBool::new(false))
        .unwrap();
    let key = lib.media_jobs()[0].key.clone();
    drop(lib);
    // What the jobs of the server cut: a picture for the first chapter only, and one set of sheets.
    let cdir = chapters::dir_of(&index, &key);
    std::fs::create_dir_all(&cdir).unwrap();
    std::fs::write(chapters::image_path(&index, &key, 0), b"\xff\xd8chapter").unwrap();
    let sdir = trickplay::set_dir(&index, &key, 320);
    std::fs::create_dir_all(&sdir).unwrap();
    std::fs::write(sdir.join("0.jpg"), b"\xff\xd8sheet").unwrap();
    let info = trickplay::Info {
        width: 320,
        height: 240,
        tile_width: 10,
        tile_height: 10,
        thumbnail_count: 3,
        interval: 10_000,
        bandwidth: 4000,
    };
    std::fs::write(sdir.join("info.json"), serde_json::to_vec(&info).unwrap()).unwrap();
    let before = snapshot(&media);

    let paths = Paths {
        data: tmp.path().join("gateway"),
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
    st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![media.clone()],
            index: None,
        },
        state: UpState::Ready,
    }]);
    let pw = st.users.take_unseen().unwrap();
    tokio::spawn(server::run(st.clone()));
    let addrs = tokio::time::timeout(Duration::from_secs(5), st.wait_listening())
        .await
        .unwrap();
    let base = format!("http://127.0.0.1:{}", addrs[0].port());
    let http = reqwest::Client::new();
    let login: Value = http
        .post(format!("{base}/Users/AuthenticateByName"))
        .header(
            "Authorization",
            r#"MediaBrowser Client="Test", Device="Rig", DeviceId="rig-1", Version="1""#,
        )
        .json(&json!({"Username": "nocturne", "Pw": pw}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let auth = format!(
        r#"MediaBrowser Client="Test", Device="Rig", DeviceId="rig-1", Version="1", Token="{}""#,
        login["AccessToken"].as_str().unwrap()
    );
    let get = |p: String| {
        let (http, auth, base) = (http.clone(), auth.clone(), base.clone());
        async move {
            let r = http
                .get(format!("{base}{p}"))
                .header("Authorization", auth)
                .send()
                .await
                .unwrap();
            (r.status().as_u16(), r.bytes().await.unwrap().to_vec())
        }
    };
    let json_of = |b: Vec<u8>| -> Value { serde_json::from_slice(&b).unwrap() };

    let (s, b) = get("/Items?Recursive=true&IncludeItemTypes=Movie".into()).await;
    assert_eq!(s, 200);
    let id = json_of(b)["Items"][0]["Id"].as_str().unwrap().to_string();

    let (s, b) = get(format!("/Items/{id}")).await;
    assert_eq!(s, 200);
    let d = json_of(b);
    let ch = d["Chapters"].as_array().unwrap();
    assert_eq!(ch.len(), 3);
    assert_eq!(
        (ch[1]["Name"].as_str(), ch[1]["StartPositionTicks"].as_i64()),
        (Some("Part A"), Some(80_000_000))
    );
    assert!(ch[0]["ImageTag"].is_string() && ch[1]["ImageTag"].is_null());
    assert!(
        ch.iter()
            .all(|c| c["ImageDateModified"].is_string() && c.get("ImagePath").is_none())
    );
    let msid = d["MediaSources"][0]["Id"].as_str().unwrap();
    let t = &d["Trickplay"][msid]["320"];
    assert_eq!(
        (
            t["Width"].as_u64(),
            t["Height"].as_u64(),
            t["TileWidth"].as_u64(),
            t["ThumbnailCount"].as_u64()
        ),
        (Some(320), Some(240), Some(10), Some(3))
    );
    assert_eq!(
        (t["Interval"].as_u64(), t["Bandwidth"].as_u64()),
        (Some(10_000), Some(4000))
    );

    let (s, b) = get(format!("/Items/{id}/Images/Chapter/0")).await;
    assert_eq!((s, &b[..2]), (200, &b"\xff\xd8"[..]));
    assert_eq!(get(format!("/Items/{id}/Images/Chapter/1")).await.0, 404);

    let (s, b) = get(format!("/Videos/{id}/Trickplay/320/0.jpg")).await;
    assert_eq!((s, &b[..2]), (200, &b"\xff\xd8"[..]));
    for bad in [
        "320/1.jpg",
        "640/0.jpg",
        "320/x.jpg",
        "320/..%2f0.jpg",
        "320/0.png",
    ] {
        assert_eq!(
            get(format!("/Videos/{id}/Trickplay/{bad}")).await.0,
            404,
            "{bad}"
        );
    }

    let (s, b) = get(format!("/MediaSegments/{id}")).await;
    assert_eq!(s, 200);
    let seg = json_of(b);
    let it = seg["Items"].as_array().unwrap();
    assert_eq!(seg["TotalRecordCount"], 2);
    assert_eq!(
        (
            it[0]["Type"].as_str(),
            it[0]["StartTicks"].as_i64(),
            it[0]["EndTicks"].as_i64()
        ),
        (Some("Intro"), Some(0), Some(80_000_000))
    );
    assert_eq!(
        (
            it[1]["Type"].as_str(),
            it[1]["StartTicks"].as_i64(),
            it[1]["EndTicks"].as_i64()
        ),
        (Some("Outro"), Some(200_000_000), Some(250_000_000))
    );
    assert_eq!(it[0]["ItemId"], id.as_str());

    assert_eq!(
        snapshot(&media),
        before,
        "the media folder is byte-identical"
    );
}
