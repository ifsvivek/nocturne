//! Direct play only, over a real loopback listener: PlaybackInfo of a local file and of a mock Jellyfin server that can only transcode, the file itself with Range, subtitle files, HLS routes closed, and progress. Needs no ffmpeg (the clip is not real media).
use axum::extract::{Request, State as AxState};
use axum::response::IntoResponse;
use axum::{Json, Router};
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::limits::{Buckets, Limits};
use nocturne_gateway::server;
use nocturne_gateway::state::{Secret, State, UpKind, UpState, Upstream};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const ITEM: &str = concat!("9e3dc8bc2a5f4b5b", "8b0a3f2d9d5e7c11");
type Seen = Arc<Mutex<Vec<String>>>;

async fn mock(AxState(seen): AxState<Seen>, req: Request) -> axum::response::Response {
    let uri = req.uri().to_string();
    seen.lock().unwrap().push(uri.clone());
    if uri.contains("/PlaybackInfo") {
        return Json(json!({"PlaySessionId": "up1", "MediaSources": [{
            "Id": ITEM, "Protocol": "File", "Container": "mkv", "Path": "/srv/x.mkv",
            "SupportsDirectPlay": false, "SupportsDirectStream": false, "SupportsTranscoding": true,
            "TranscodingUrl": format!("/videos/{ITEM}/master.m3u8?ApiKey=UPTOKEN&TranscodeReasons=VideoCodecNotSupported"),
            "TranscodingSubProtocol": "hls", "TranscodingContainer": "ts",
            "MediaStreams": [
                {"Type": "Video", "Index": 0, "Codec": "hevc"},
                {"Type": "Audio", "Index": 1, "Codec": "dts"},
                {"Type": "Subtitle", "Index": 2, "Codec": "subrip", "IsTextSubtitleStream": true, "DeliveryMethod": "Hls", "DisplayTitle": "English"},
                {"Type": "Subtitle", "Index": 3, "Codec": "PGSSUB", "IsTextSubtitleStream": false, "DeliveryMethod": "Encode", "DisplayTitle": "German"},
            ],
        }]}))
        .into_response();
    }
    if uri.contains("/stream") {
        return "file".into_response();
    }
    axum::http::StatusCode::NO_CONTENT.into_response()
}

struct Rig {
    st: State,
    base: String,
    token: String,
    seen: Seen,
    http: reqwest::Client,
    _tmp: tempfile::TempDir,
}

impl Rig {
    async fn send(&self, m: reqwest::Method, p: &str, body: Option<Value>) -> reqwest::Response {
        let mut r = self.http.request(m, format!("{}{p}", self.base)).header(
            "Authorization",
            format!(r#"MediaBrowser Token="{}""#, self.token),
        );
        if let Some(b) = body {
            r = r.json(&b);
        }
        r.send().await.unwrap()
    }
    async fn get(&self, p: &str) -> (u16, String) {
        let r = self.send(reqwest::Method::GET, p, None).await;
        (r.status().as_u16(), r.text().await.unwrap())
    }
    /// PlaybackInfo the way a browser that already failed once asks: its own profile, everything direct refused.
    async fn info(&self, item: &str) -> Value {
        let profile: Value =
            serde_json::from_str(include_str!("fixtures/profiles/web-chrome.json")).unwrap();
        let r = self
            .send(
                reqwest::Method::POST,
                &format!("/Items/{item}/PlaybackInfo"),
                Some(json!({"DeviceProfile": profile, "MaxStreamingBitrate": 1000, "EnableDirectPlay": false, "EnableDirectStream": false, "EnableTranscoding": true})),
            )
            .await;
        assert_eq!(r.status(), 200);
        let v: Value = r.json().await.unwrap();
        let text = v.to_string();
        for bad in [
            "TranscodingUrl",
            "TranscodingContainer",
            "m3u8",
            "UPTOKEN",
            "/srv/",
            "\"Encode\"",
            "\"Hls\"",
        ] {
            assert!(!text.contains(bad), "{bad} in {text}");
        }
        assert!(v.get("ErrorCode").is_none());
        let s = v["MediaSources"][0].clone();
        assert_eq!(s["SupportsDirectPlay"], true);
        assert_eq!(s["SupportsDirectStream"], true);
        assert_eq!(s["SupportsTranscoding"], false);
        assert_eq!(
            s["TranscodingSubProtocol"], "http",
            "required by strict clients"
        );
        assert_eq!(s["HasSegments"], false);
        s
    }
}

async fn rig() -> Rig {
    let tmp = tempfile::tempdir().unwrap();
    let film = tmp.path().join("media/Film (2020)");
    std::fs::create_dir_all(&film).unwrap();
    std::fs::write(film.join("Film (2020).mkv"), vec![7u8; 4096]).unwrap();
    std::fs::write(
        film.join("Film (2020).en.forced.srt"),
        "1\n00:00:01,000 --> 00:00:05,000\nHello\n",
    )
    .unwrap();
    std::fs::write(film.join("Film (2020).de.sub"), b"\0\0\x01\xba").unwrap();
    let media = tmp.path().join("media");
    let mut lib = nocturne_local::Library::open(tmp.path().join("local").join("3")).unwrap();
    lib.scan(
        std::slice::from_ref(&media),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    drop(lib);

    let seen = Seen::default();
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    let app = Router::new().fallback(mock).with_state(seen.clone());
    tokio::spawn(async move { axum::serve(l, app).await });

    let paths = Paths {
        data: tmp.path().join("gateway"),
        runtime: None,
        settings: None,
        sources: None,
    };
    let limits = Limits {
        ip: Buckets::new(1e9, 1e9),
        token: Buckets::new(1e9, 1e9),
        ..Default::default()
    };
    let mut cfg = Config {
        gw: GatewaySettings {
            port: 0,
            ..Default::default()
        },
        ..Default::default()
    };
    cfg.transcode.cache_dir = Some(tmp.path().join("cache"));
    assert!(!cfg.transcoding && !cfg.can_transcode(), "off by default");
    let st = State::open_with(paths, cfg, limits).unwrap();
    st.set_upstreams(vec![
        Upstream {
            id: SourceId(3),
            label: "Local".into(),
            kind: UpKind::Local {
                roots: vec![media],
                index: None,
            },
            state: UpState::Ready,
        },
        Upstream {
            id: SourceId(1),
            label: "Server A".into(),
            kind: UpKind::Server {
                url,
                user_id: "acct".into(),
                source_key: "srvA".into(),
                token: Some(Secret::new("UPTOKEN".into())),
            },
            state: UpState::Ready,
        },
    ]);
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
    Rig {
        st,
        base,
        token: login["AccessToken"].as_str().unwrap().into(),
        seen,
        http,
        _tmp: tmp,
    }
}

#[tokio::test]
async fn a_local_file_is_played_directly_with_its_subtitle_files() {
    let g = rig().await;
    let (_, list) = g.get("/Items?Recursive=true&IncludeItemTypes=Movie").await;
    let list: Value = serde_json::from_str(&list).unwrap();
    let film = list["Items"][0]["Id"]
        .as_str()
        .expect("the film")
        .to_string();
    let s = g.info(&film).await;

    // The URL we hand out is the file, with Range.
    let url = s["DirectStreamUrl"].as_str().unwrap();
    let r = g
        .http
        .get(format!("{}{url}", g.base))
        .header("Range", "bytes=10-19")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 206);
    assert_eq!(r.headers()["content-range"], "bytes 10-19/4096");
    for p in ["master.m3u8", "main.m3u8", "live.m3u8", "hls1/main/0.ts"] {
        assert_eq!(g.get(&format!("/Videos/{film}/{p}")).await.0, 404, "{p}");
    }

    let subs = s["MediaStreams"].as_array().unwrap();
    assert_eq!(subs.len(), 2, "{subs:?}");
    // VobSub next to the video: listed, and said to be unsupported.
    assert_eq!(subs[0]["DeliveryMethod"], "Embed");
    assert!(
        subs[0]["DisplayTitle"]
            .as_str()
            .unwrap()
            .ends_with("(Not supported on this device)")
    );
    let en = &subs[1];
    assert_eq!(en["Language"], "en");
    assert_eq!(
        (&en["IsForced"], &en["IsExternal"]),
        (&json!(true), &json!(true))
    );
    assert_eq!(en["SupportsExternalStream"], true);
    assert_eq!(en["DeliveryMethod"], "External");
    let url = en["DeliveryUrl"].as_str().unwrap();
    assert!(url.contains("/0/Stream.vtt"), "{url}");
    let want = "WEBVTT\n\n00:00:01.000 --> 00:00:05.000\nHello\n\n";
    assert_eq!(g.get(url).await, (200, want.to_string()));
    // Without the ticks, in its own format, as jellyfin-web's events; the bitmap file and unknown tracks are no text.
    let base = url.split("/0/Stream").next().unwrap();
    assert_eq!(g.get(&format!("{base}/Stream.vtt")).await.1, want);
    assert!(
        g.get(&format!("{base}/Stream.srt"))
            .await
            .1
            .contains("00:00:01,000")
    );
    assert!(
        g.get(&format!("{base}/Stream.js"))
            .await
            .1
            .contains("TrackEvents")
    );
    let other = base.rsplit_once('/').unwrap().0;
    assert_eq!(g.get(&format!("{other}/0/Stream.vtt")).await.0, 404);
    assert_eq!(g.get(&format!("{other}/9/Stream.vtt")).await.0, 404);

    // Progress of a direct play is the resume position.
    let r = g
        .send(
            reqwest::Method::POST,
            "/Sessions/Playing/Progress",
            Some(json!({"ItemId": film, "MediaSourceId": s["Id"], "PositionTicks": 50_000_000, "PlayMethod": "DirectPlay"})),
        )
        .await;
    assert_eq!(r.status(), 204);
    let (_, item) = g.get(&format!("/Items/{film}")).await;
    let item: Value = serde_json::from_str(&item).unwrap();
    assert_eq!(item["UserData"]["PlaybackPositionTicks"], 50_000_000);
    assert_eq!(item["MediaSources"][0]["SupportsTranscoding"], false);
    g.st.stop();
}

#[tokio::test]
async fn a_server_that_would_transcode_is_asked_for_the_file() {
    let g = rig().await;
    let gid = g.st.ids.register_single("srvA", ITEM).to_string();
    let s = g.info(&gid).await;
    let m = s["MediaStreams"].as_array().unwrap();
    assert_eq!(m[2]["DeliveryMethod"], "External");
    assert_eq!(m[2]["DisplayTitle"], "English");
    assert_eq!(m[3]["DeliveryMethod"], "Embed");
    assert_eq!(
        m[3]["DisplayTitle"],
        "German (Not supported on this device)"
    );
    g.seen.lock().unwrap().clear();

    let url = s["DirectStreamUrl"].as_str().unwrap();
    assert_eq!(g.get(url).await, (200, "file".to_string()));
    // A client that builds a transcode URL itself still gets the file, or nothing.
    let own = format!("/Videos/{gid}/stream.mp4?VideoCodec=h264&static=false");
    assert_eq!(g.get(&own).await.0, 200);
    assert_eq!(g.get(&format!("/Audio/{gid}/universal")).await.0, 200);
    assert_eq!(g.get(&format!("/Videos/{gid}/master.m3u8")).await.0, 404);
    let seen = g.seen.lock().unwrap().clone();
    assert_eq!(seen.len(), 3, "{seen:?}");
    for u in &seen {
        assert!(
            u.contains("static=true") && !u.contains("static=false"),
            "{u}"
        );
    }
    assert!(
        seen[2].contains(&format!("/Audio/{ITEM}/stream?")),
        "{seen:?}"
    );
    g.st.stop();
}
