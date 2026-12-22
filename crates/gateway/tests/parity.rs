//! Jellyfin API conformance report (docs/dev/PARITY.md, appendix). A throwaway gateway over a generated local library (no Jellyfin, no keyring, port chosen by the OS) is probed with:
//!
//! 1. every operation of the trimmed Jellyfin 12.4.0 OpenAPI route list in `tests/data/jellyfin-routes.tsv` that real clients use: a request with a made-up HTTP verb to the concrete path makes the router answer 405 with an `Allow` header when the path exists and 404 when it does not, so nothing is executed;
//! 2. the field names of the response types clients read (`tests/data/jellyfin-fields.tsv`): which of them our answers carry for a rich local fixture, which appear in our code only, and which never appear.
//!
//! The report is printed; `NOCTURNE_PARITY_REPORT=<file>` also writes it as Markdown (`cargo test -p nocturne-gateway --test parity -- --nocapture`). The asserts are ratchets: lower the ceilings when a gap is closed, never raise them.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::limits::{Buckets, Limits};
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;
use std::process::Command;
use std::time::Duration;

/// Operations real clients use (class `client`) that the gateway still answers 404 or 405 for. Lower when a route is added.
const MAX_MISSING_CLIENT_OPS: usize = 11;
/// BaseItemDto fields the code never mentions. Lower when a field is added.
/// GET operations that are routed but answer 4xx or 5xx for the fixture. Lower when fixed.
const MAX_FAILING_GETS: usize = 15; // name detail routes and /UserImage answer 404 for the fixture (no server, no picture): 5 + 2 more than before; Items/Root fixed (-2); 15 on a build host without ffmpeg (13 with it)
const MAX_NEVER_FIELDS: usize = 64;

const ROUTES: &str = include_str!("data/jellyfin-routes.tsv");
const FIELDS: &str = include_str!("data/jellyfin-fields.tsv");
const SHAPES: &str = include_str!("data/jellyfin-shapes.tsv");

type Props = Vec<(String, String, bool, bool)>;

/// schema -> (property, type, required, nullable), from `tests/data/jellyfin-shapes.tsv`.
fn shapes() -> BTreeMap<String, Props> {
    let mut m: BTreeMap<String, Props> = BTreeMap::new();
    for l in SHAPES
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
    {
        let c: Vec<&str> = l.split('\t').collect();
        m.entry(c[0].into()).or_default().push((
            c[1].into(),
            c[2].into(),
            c[3] == "R",
            c[4] == "N",
        ));
    }
    m
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "boolean",
        Value::Number(n) if n.is_f64() => "number",
        Value::Number(_) => "integer",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

/// Checks `v` against a type from the shapes file; array elements share one path (`[]`) so a violation counts once per route.
fn check_ty(
    sh: &BTreeMap<String, Props>,
    t: &str,
    v: &Value,
    path: &str,
    out: &mut BTreeSet<String>,
) {
    let ok = match t {
        "string" => v.is_string(),
        "integer" => v.is_i64() || v.is_u64(),
        "number" => v.is_number(),
        "boolean" => v.is_boolean(),
        "object" => v.is_object(),
        _ => {
            if let Some(i) = t.strip_prefix("arr:") {
                match v.as_array() {
                    Some(a) => a
                        .iter()
                        .for_each(|x| check_ty(sh, i, x, &format!("{path}[]"), out)),
                    None => {
                        out.insert(format!("{path}: expected array, got {}", kind(v)));
                    }
                }
                return;
            }
            check(sh, t.strip_prefix("obj:").unwrap_or(t), v, path, out);
            return;
        }
    };
    if !ok {
        out.insert(format!("{path}: expected {t}, got {}", kind(v)));
    }
}

fn check(
    sh: &BTreeMap<String, Props>,
    schema: &str,
    v: &Value,
    path: &str,
    out: &mut BTreeSet<String>,
) {
    let Some(o) = v.as_object() else {
        out.insert(format!("{path}: expected {schema} object, got {}", kind(v)));
        return;
    };
    for (k, t, req, nul) in sh.get(schema).into_iter().flatten() {
        match o.get(k) {
            None if *req => {
                out.insert(format!("{path}.{k}: required property missing ({t})"));
            }
            None => {}
            Some(Value::Null) if !nul => {
                out.insert(format!("{path}.{k}: null for non-nullable {t}"));
            }
            Some(Value::Null) => {}
            Some(x) => check_ty(sh, t, x, &format!("{path}.{k}"), out),
        }
    }
}

/// Strict clients (the Kotlin SDK) refuse an object without a property the schema calls non-nullable, although OpenAPI marks none of them required.
fn check_complete(
    sh: &BTreeMap<String, Props>,
    schema: &str,
    v: &Value,
    out: &mut BTreeSet<String>,
) {
    for (k, t, _, nul) in &sh[schema] {
        if !nul && v.get(k).is_none() {
            out.insert(format!("{schema}.{k}: non-nullable property missing ({t})"));
        }
    }
}

fn have(bin: &str) -> bool {
    Command::new(bin)
        .arg("-version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn ffmpeg(args: &[&str]) {
    let ok = Command::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-nostdin", "-y"])
        .args(args)
        .status()
        .unwrap()
        .success();
    assert!(ok, "ffmpeg could not make the fixture");
}

/// A film with an NFO (plot, genres, rating, certification, ids), poster, backdrop, logo, an embedded and a sidecar subtitle, and a two-episode show.
fn make_media(dir: &Path, real: bool) {
    let film = dir.join("Parity Film (2020)");
    let ep = dir.join("Parity Show (2019)/Season 01");
    std::fs::create_dir_all(&film).unwrap();
    std::fs::create_dir_all(&ep).unwrap();
    let srt = film.join("Parity Film (2020).en.srt");
    std::fs::write(&srt, "1\n00:00:00,100 --> 00:00:01,000\nHi\n").unwrap();
    std::fs::write(
        film.join("Parity Film (2020).nfo"),
        "<movie><title>Parity Film</title><year>2020</year><plot>A plot.</plot><genre>Drama</genre><genre>Mystery</genre>\
         <runtime>2</runtime><mpaa>PG-13</mpaa><rating>7.5</rating><uniqueid type=\"imdb\">tt0000001</uniqueid><uniqueid type=\"tmdb\">11</uniqueid>\
         <studio>Parity Pictures</studio><director>Dee Rector</director><actor><name>Ann Actor</name><role>Lead</role></actor><tagline>Tag.</tagline></movie>",
    )
    .unwrap();
    std::fs::write(
        dir.join("Parity Show (2019)/tvshow.nfo"),
        "<tvshow><title>Parity Show</title><year>2019</year><plot>Show plot.</plot><genre>Comedy</genre><uniqueid type=\"tvdb\">22</uniqueid></tvshow>",
    )
    .unwrap();
    let media = [
        film.join("Parity Film (2020).mkv"),
        ep.join("Parity Show - S01E01 - Pilot.mkv"),
        ep.join("Parity Show - S01E02 - Second.mkv"),
    ];
    if !real {
        for m in &media {
            std::fs::write(m, vec![0u8; 4096]).unwrap();
        }
        for n in ["poster.jpg", "fanart.jpg", "clearlogo.png"] {
            std::fs::write(film.join(n), b"x").unwrap();
        }
        return;
    }
    let s = |p: &Path| p.to_str().unwrap().to_string();
    for (i, m) in media.iter().enumerate() {
        let mut a: Vec<String> = [
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=320x180:rate=24:duration=2",
            "-f",
            "lavfi",
            "-i",
            "sine=f=440:d=2",
        ]
        .map(String::from)
        .into();
        if i == 0 {
            a.extend(["-i".into(), s(&srt)]);
            a.extend(["-map", "0", "-map", "1", "-map", "2", "-c:s", "srt"].map(String::from));
        }
        a.extend(
            [
                "-c:v",
                "libx264",
                "-preset",
                "ultrafast",
                "-pix_fmt",
                "yuv420p",
                "-c:a",
                "aac",
            ]
            .map(String::from),
        );
        a.push(s(m));
        ffmpeg(&a.iter().map(String::as_str).collect::<Vec<_>>());
    }
    for (n, args) in [
        ("poster.jpg", ["testsrc2=size=200x300", "-frames:v", "1"]),
        ("fanart.jpg", ["testsrc2=size=640x360", "-frames:v", "1"]),
        ("clearlogo.png", ["testsrc2=size=300x100", "-frames:v", "1"]),
    ] {
        ffmpeg(&[
            "-f",
            "lavfi",
            "-i",
            args[0],
            args[1],
            args[2],
            &s(&film.join(n)),
        ]);
    }
}

struct Gw {
    base: String,
    token: String,
    user_id: String,
    http: reqwest::Client,
    _tmp: tempfile::TempDir,
}

impl Gw {
    async fn get(&self, p: &str) -> Value {
        self.call(reqwest::Method::GET, p, None).await.1
    }
    async fn call(
        &self,
        m: reqwest::Method,
        p: &str,
        body: Option<Value>,
    ) -> (u16, Value, Option<String>) {
        let mut r = self
            .http
            .request(m, format!("{}{p}", self.base))
            .header("Authorization", format!(r#"MediaBrowser Client="Parity", Device="Rig", DeviceId="parity-1", Version="1", Token="{}""#, self.token));
        if let Some(b) = body {
            r = r.json(&b);
        }
        let r = r.send().await.unwrap();
        let s = r.status().as_u16();
        let allow = r
            .headers()
            .get("allow")
            .and_then(|v| v.to_str().ok())
            .map(String::from);
        let b = r.bytes().await.unwrap();
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null), allow)
    }
}

async fn start() -> (Gw, Value) {
    let real = have("ffmpeg");
    let tmp = tempfile::tempdir().unwrap();
    make_media(&tmp.path().join("media"), real);
    let media = tmp.path().join("media");
    let mut lib = nocturne_local::Library::open(tmp.path().join("local").join("3")).unwrap();
    lib.scan(
        std::slice::from_ref(&media),
        &std::sync::atomic::AtomicBool::new(false),
        |_| {},
    )
    .unwrap();
    drop(lib);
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
        // Remote control on, so the session routes answer the probe instead of 403.
        gw: GatewaySettings {
            port: 0,
            remote_control: true,
            ..Default::default()
        },
        ..Default::default()
    };
    let st = State::open_with(paths, cfg, wide).unwrap();
    st.set_upstreams(vec![Upstream {
        id: SourceId(3),
        label: "Local".into(),
        kind: UpKind::Local {
            roots: vec![media],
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
    let r = http
        .post(format!("{base}/Users/AuthenticateByName"))
        .header(
            "Authorization",
            r#"MediaBrowser Client="Parity", Device="Rig", DeviceId="parity-1", Version="1""#,
        )
        .json(&json!({"Username": "nocturne", "Pw": pw}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let auth: Value = r.json().await.unwrap();
    let g = Gw {
        base,
        token: auth["AccessToken"].as_str().unwrap().into(),
        user_id: auth["User"]["Id"].as_str().unwrap().into(),
        http,
        _tmp: tmp,
    };
    (g, auth)
}

/// Placeholder per path parameter so the concrete path reaches the same route as a real call.
fn concrete(path: &str) -> String {
    let mut out = String::new();
    let mut rest = path;
    while let Some(i) = rest.find('{') {
        out.push_str(&rest[..i]);
        let j = rest[i..].find('}').unwrap() + i;
        out.push_str("00000000000000000000000000000000");
        rest = &rest[j + 1..];
    }
    out.push_str(rest);
    out
}

struct Op {
    method: String,
    path: String,
    id: String,
    tag: String,
    class: String,
    who: String,
}

fn ops() -> Vec<Op> {
    ROUTES
        .lines()
        .filter(|l| !l.starts_with('#') && !l.is_empty())
        .map(|l| {
            let c: Vec<&str> = l.split('\t').collect();
            Op {
                method: c[0].into(),
                path: c[1].into(),
                id: c[2].into(),
                tag: c[3].into(),
                class: c[4].into(),
                who: c[5].into(),
            }
        })
        .collect()
}

fn keys(v: &Value, into: &mut BTreeSet<String>) {
    if let Some(o) = v.as_object() {
        into.extend(o.keys().cloned());
    }
}

/// Fields mentioned as string literals anywhere in the gateway sources (a field the code builds, even if the fixture did not trigger it).
fn mentioned_in_code() -> String {
    fn walk(d: &Path, out: &mut String) {
        for e in std::fs::read_dir(d).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|x| x == "rs") {
                out.push_str(&std::fs::read_to_string(&p).unwrap());
            }
        }
    }
    let mut s = String::new();
    walk(&Path::new(env!("CARGO_MANIFEST_DIR")).join("src"), &mut s);
    s
}

#[tokio::test]
async fn parity_report() {
    let (g, auth) = start().await;
    let mut rep = String::new();
    // (schema, route, answer) for the strict-shape check (section 4).
    let mut samples: Vec<(&str, String, Value)> = vec![(
        "AuthenticationResult",
        "POST /Users/AuthenticateByName".into(),
        auth.clone(),
    )];

    // ---- 1. routes
    let mut missing: Vec<(&Op, &str)> = vec![];
    let all = ops();
    let mut answered = 0;
    let mut wanted = 0;
    // One probe per concrete path: the Allow list tells every method at once.
    let mut probes: BTreeMap<String, (u16, String)> = BTreeMap::new();
    for o in &all {
        let p = concrete(&o.path);
        if probes.contains_key(&p) {
            continue;
        }
        let (s, _, allow) = g
            .call(
                reqwest::Method::from_bytes(b"NOCTURNEPROBE").unwrap(),
                &p,
                None,
            )
            .await;
        probes.insert(p, (s, allow.unwrap_or_default().to_ascii_uppercase()));
    }
    for o in all.iter().filter(|o| o.class == "client") {
        wanted += 1;
        let (s, allow) = &probes[&concrete(&o.path)];
        let methods: BTreeSet<&str> = allow.split(',').map(str::trim).collect();
        // HEAD rides on GET in axum; `socket` answers 400/426 to a plain request, and that is "answered".
        let ok = *s != 404
            && (o.method == "ANY"
                || *s != 405
                || methods.contains(o.method.as_str())
                || (o.method == "HEAD" && methods.contains("GET")));
        if ok {
            answered += 1;
        } else {
            missing.push((o, if *s == 404 { "404" } else { "405" }));
        }
    }
    writeln!(
        rep,
        "### Routes real clients use: {answered} of {wanted} registered, {} missing\n",
        missing.len()
    )
    .unwrap();
    writeln!(rep, "Class `client` = used by jellyfin-web's user app and legacy API client (derived from its source) or by the native clients (curated list in `scripts/parity-extract.py`). `404` = no such path, `405` = path exists, verb missing.\n").unwrap();
    let mut by_tag: BTreeMap<&str, Vec<&(&Op, &str)>> = BTreeMap::new();
    for m in &missing {
        by_tag.entry(&m.0.tag).or_default().push(m);
    }
    writeln!(rep, "| Area (tag) | Missing operation | Verb and path | Web | Native | Probe |\n|---|---|---|---|---|---|").unwrap();
    for (tag, l) in &by_tag {
        for (o, why) in l {
            writeln!(
                rep,
                "| {tag} | {} | {} `{}` | {} | {} | {why} |",
                o.id,
                o.method,
                o.path,
                if o.who.contains("web") { "x" } else { "" },
                if o.who.contains("native") { "x" } else { "" }
            )
            .unwrap();
        }
    }
    let admin_missing = all
        .iter()
        .filter(|o| o.class == "admin" || o.class == "livetv")
        .filter(|o| probes[&concrete(&o.path)].0 == 404)
        .count();
    let admin_total = all
        .iter()
        .filter(|o| o.class == "admin" || o.class == "livetv")
        .count();
    writeln!(rep, "\nBy design absent (administration, plugins, tuner setup, Live TV; the gateway has no admin routes): {admin_missing} of {admin_total} operations answer 404.\n").unwrap();

    // ---- 2. fields
    let mut shape: Vec<String> = vec![];
    let mut by_type: BTreeMap<String, String> = BTreeMap::new();
    let mut seen: BTreeMap<&str, BTreeSet<String>> = BTreeMap::new();
    let mut fields: Vec<&str> = vec![];
    let item_fields: Vec<&str> = FIELDS
        .lines()
        .filter_map(|l| l.strip_prefix("ItemFields\t"))
        .collect();
    let q = format!(
        "/Items?Recursive=true&Fields={}&EnableUserData=true&EnableImages=true&IncludeItemTypes=Movie,Series,Season,Episode&ImageTypeLimit=5",
        item_fields.join(",")
    );
    let list = g.get(&q).await;
    samples.push((
        "BaseItemDtoQueryResult",
        "GET /Items?Fields=all".into(),
        list.clone(),
    ));
    let mut ids: Vec<String> = vec![];
    for it in list["Items"].as_array().cloned().unwrap_or_default() {
        keys(&it, seen.entry("BaseItemDto").or_default());
        ids.push(it["Id"].as_str().unwrap().into());
        by_type.insert(
            it["Type"].as_str().unwrap_or("?").to_string(),
            it["Id"].as_str().unwrap().to_string(),
        );
        let keyset = |k: &str| {
            it[k]
                .as_object()
                .map(|o| o.keys().cloned().collect::<Vec<_>>().join("+"))
                .unwrap_or_default()
        };
        shape.push(format!(
            "| {} | {} | {} | {} | {} | {} |",
            it["Type"].as_str().unwrap_or("?"),
            it["Name"].as_str().unwrap_or("?"),
            keyset("ImageTags"),
            it["BackdropImageTags"].as_array().map_or(0, Vec::len),
            it["ParentId"].is_string(),
            it["ChildCount"]
        ));
    }
    let n_items = ids.len();
    for id in &ids {
        for p in [
            format!("/Items/{id}"),
            format!("/Users/{}/Items/{id}", g.user_id),
        ] {
            let it = g.get(&p).await;
            samples.push((
                "BaseItemDto",
                if p.starts_with("/Items") {
                    "GET /Items/{id}"
                } else {
                    "GET /Users/{userId}/Items/{id}"
                }
                .into(),
                it.clone(),
            ));
            keys(&it, seen.entry("BaseItemDto").or_default());
            for (key, schema) in [
                ("MediaSources", "MediaSourceInfo"),
                ("MediaStreams", "MediaStream"),
                ("Chapters", "ChapterInfo"),
                ("People", "BaseItemPerson"),
                ("GenreItems", "NameGuidPair"),
                ("StudioItems", "NameGuidPair"),
                ("TagItems", "NameGuidPair"),
            ] {
                for x in it[key].as_array().cloned().unwrap_or_default() {
                    keys(&x, seen.entry(schema).or_default());
                    if key == "MediaSources" {
                        for st in x["MediaStreams"].as_array().cloned().unwrap_or_default() {
                            keys(&st, seen.entry("MediaStream").or_default());
                        }
                    }
                }
            }
            keys(&it["UserData"], seen.entry("UserItemDataDto").or_default());
            if let Some(t) = it["Trickplay"].as_object() {
                for per in t.values().filter_map(Value::as_object) {
                    for info in per.values() {
                        keys(info, seen.entry("TrickplayInfoDto").or_default());
                    }
                }
            }
        }
        let (st, pb, _) = g
            .call(
                reqwest::Method::POST,
                &format!("/Items/{id}/PlaybackInfo?UserId={}", g.user_id),
                Some(json!({"DeviceProfile": {}})),
            )
            .await;
        if st == 200 {
            samples.push((
                "PlaybackInfoResponse",
                "POST /Items/{id}/PlaybackInfo".into(),
                pb.clone(),
            ));
        }
        keys(&pb, seen.entry("PlaybackInfoResponse").or_default());
        for x in pb["MediaSources"].as_array().cloned().unwrap_or_default() {
            keys(&x, seen.entry("MediaSourceInfo").or_default());
            for st in x["MediaStreams"].as_array().cloned().unwrap_or_default() {
                keys(&st, seen.entry("MediaStream").or_default());
            }
        }
    }
    keys(&auth, seen.entry("AuthenticationResult").or_default());
    keys(&auth["User"], seen.entry("UserDto").or_default());
    let me = g.get("/Users/Me").await;
    samples.push(("UserDto", "GET /Users/Me".into(), me.clone()));
    keys(&me, seen.entry("UserDto").or_default());
    samples.push((
        "UserDto",
        "POST /Users/AuthenticateByName (User)".into(),
        auth["User"].clone(),
    ));
    for (schema, route, p) in [
        ("SystemInfo", "GET /System/Info", "/System/Info".to_string()),
        (
            "PublicSystemInfo",
            "GET /System/Info/Public",
            "/System/Info/Public".into(),
        ),
        (
            "BrandingOptionsDto",
            "GET /Branding/Configuration",
            "/Branding/Configuration".into(),
        ),
        (
            "BaseItemDtoQueryResult",
            "GET /UserViews",
            format!("/UserViews?userId={}", g.user_id),
        ),
        (
            "BaseItemDtoQueryResult",
            "GET /Users/{userId}/Views",
            format!("/Users/{}/Views", g.user_id),
        ),
        (
            "BaseItemDtoQueryResult",
            "GET /UserItems/Resume",
            "/UserItems/Resume".into(),
        ),
        (
            "BaseItemDtoQueryResult",
            "GET /Shows/NextUp",
            "/Shows/NextUp".into(),
        ),
    ] {
        samples.push((schema, route.into(), g.get(&p).await));
    }
    if let Some(id) = ids.first() {
        // ImageInfo answers an array: one sample per element.
        for x in g
            .get(&format!("/Items/{id}/Images"))
            .await
            .as_array()
            .cloned()
            .unwrap_or_default()
        {
            samples.push(("ImageInfo", "GET /Items/{id}/Images".into(), x));
        }
    }
    g.call(
        reqwest::Method::POST,
        "/Sessions/Capabilities/Full",
        Some(json!({"PlayableMediaTypes": ["Video"], "SupportsMediaControl": true})),
    )
    .await;
    for s in g
        .get("/Sessions")
        .await
        .as_array()
        .cloned()
        .unwrap_or_default()
    {
        samples.push(("SessionInfoDto", "GET /Sessions".into(), s.clone()));
        keys(&s, seen.entry("SessionInfoDto").or_default());
    }
    fields.extend([
        "BaseItemDto",
        "MediaSourceInfo",
        "MediaStream",
        "UserItemDataDto",
        "UserDto",
        "SessionInfoDto",
        "AuthenticationResult",
        "ChapterInfo",
        "BaseItemPerson",
        "NameGuidPair",
        "TrickplayInfoDto",
        "PlaybackInfoResponse",
    ]);
    let code = mentioned_in_code();
    writeln!(rep, "### Fields clients read ({n_items} local items probed with every `Fields=` value; ffmpeg fixture: {})\n", have("ffmpeg")).unwrap();
    writeln!(rep, "`seen` = present in at least one answer for the fixture (a film with NFO, art, two subtitle tracks, a show with two episodes). `code only` = the gateway sources mention it but this fixture did not trigger it (proxied items from real servers carry the server's own fields). `never` = no mention anywhere: nothing can emit it.\n").unwrap();
    writeln!(
        rep,
        "| Schema | Fields | Seen | Code only | Never | Code only: names | Never emitted: names |\n|---|---|---|---|---|---|---|"
    )
    .unwrap();
    let mut never_item = 0;
    for schema in &fields {
        let all: Vec<&str> = FIELDS
            .lines()
            .filter_map(|l| l.strip_prefix(&format!("{schema}\t")))
            .collect();
        let have_seen = seen.get(schema).cloned().unwrap_or_default();
        let (mut s, mut c, mut n, mut cl) = (0, 0, vec![], vec![]);
        for f in &all {
            if have_seen.contains(*f) {
                s += 1;
            } else if code.contains(&format!("\"{f}\"")) {
                c += 1;
                cl.push(*f);
            } else {
                n.push(*f);
            }
        }
        if *schema == "BaseItemDto" {
            never_item = n.len();
        }
        writeln!(
            rep,
            "| {schema} | {} | {s} | {c} | {} | {} | {} |",
            all.len(),
            n.len(),
            cl.join(", "),
            n.join(", ")
        )
        .unwrap();
    }
    writeln!(rep, "\n### Items the fixture produced\n\n| Type | Name | ImageTags | Backdrops | ParentId | ChildCount |\n|---|---|---|---|---|---|").unwrap();
    for l in &shape {
        writeln!(rep, "{l}").unwrap();
    }
    // ---- 3. the GET operations, really called with fixture values (a route that is registered can still fail for a local item)
    let movie = by_type.get("Movie").cloned().unwrap_or_default();
    let series = by_type.get("Series").cloned().unwrap_or_default();
    let (msid, sub_idx, tag) = {
        let (_, pb, _) = g
            .call(
                reqwest::Method::POST,
                &format!("/Items/{movie}/PlaybackInfo?UserId={}", g.user_id),
                Some(json!({"DeviceProfile": {}})),
            )
            .await;
        let src = pb["MediaSources"][0].clone();
        let sub = src["MediaStreams"]
            .as_array()
            .and_then(|a| a.iter().find(|x| x["Type"] == "Subtitle"))
            .map_or("0".to_string(), |x| x["Index"].to_string());
        let item = g.get(&format!("/Items/{movie}")).await;
        (
            src["Id"].as_str().unwrap_or("").to_string(),
            sub,
            item["ImageTags"]["Primary"]
                .as_str()
                .unwrap_or("")
                .to_string(),
        )
    };
    let value = |path: &str, name: &str| -> Option<String> {
        Some(match name {
            "seriesId" => series.clone(),
            "itemId" | "videoId" | "routeItemId" if path.starts_with("/Shows/") => series.clone(),
            "itemId" | "videoId" | "routeItemId" => movie.clone(),
            "userId" => g.user_id.clone(),
            "mediaSourceId" | "routeMediaSourceId" => msid.clone(),
            "imageType" => "Primary".into(),
            "imageIndex" | "index" | "routeIndex" if path.contains("Subtitles") => sub_idx.clone(),
            "imageIndex" => "0".into(),
            "routeStartPositionTicks"
            | "percentPlayed"
            | "unplayedCount"
            | "startPositionTicks" => "0".into(),
            "routeFormat" => "srt".into(),
            "format" if path.contains("Images") => "jpg".into(),
            "format" => "srt".into(),
            "container" => "mp4".into(),
            "maxWidth" | "maxHeight" | "width" => "320".into(),
            "tag" => tag.clone(),
            "name" | "genreName" if path.starts_with("/Studios") => "Parity Pictures".into(),
            "name" | "genreName" => "Drama".into(),
            "year" => "2020".into(),
            _ => return None,
        })
    };
    let (mut ok, mut failing, mut skipped) = (0, vec![], 0);
    for o in all
        .iter()
        .filter(|o| o.class == "client" && (o.method == "GET" || o.method == "ANY"))
    {
        let (s, _) = &probes[&concrete(&o.path)];
        if *s == 404
            || o.path.contains("m3u8")
            || o.path.contains("hls")
            || o.path == "/socket"
            || o.path.contains("Trickplay") && o.path.contains("tiles")
        {
            continue; // not routed (already listed above), or a transcode/WebSocket that is not a plain GET
        }
        let mut p = String::new();
        let mut rest = o.path.as_str();
        let mut unmapped = false;
        while let Some(i) = rest.find('{') {
            let j = rest[i..].find('}').unwrap() + i;
            let name = &rest[i + 1..j];
            match value(&o.path, name) {
                Some(v) => {
                    p.push_str(&rest[..i]);
                    p.push_str(&v);
                }
                None => unmapped = true,
            }
            rest = &rest[j + 1..];
        }
        p.push_str(rest);
        if unmapped || o.path.contains("/Users/{userId}/Items/{itemId}/Rating") {
            skipped += 1;
            continue;
        }
        let streaming = matches!(o.tag.as_str(), "Video" | "Audio" | "UniversalAudio");
        if streaming {
            p.push_str("?static=true");
        }
        let mut r = g.http.get(format!("{}{p}", g.base)).header(
            "Authorization",
            format!(r#"MediaBrowser Token="{}""#, g.token),
        );
        if streaming {
            r = r.header("Range", "bytes=0-0");
        }
        let st = r.send().await.unwrap().status().as_u16();
        if st < 400 {
            ok += 1;
        } else {
            failing.push((o, st));
        }
    }
    writeln!(rep, "\n### GET operations called with fixture values: {ok} answer, {} fail, {skipped} not exercised (parameters the fixture cannot fill)\n", failing.len()).unwrap();
    writeln!(rep, "A failure is a route that exists but answers 4xx or 5xx for a local movie, series or episode (some are the fixture lacking the entity, for example a person).\n\n| Operation | Path | Status |\n|---|---|---|").unwrap();
    for (o, st) in &failing {
        writeln!(rep, "| {} | `{}` | {st} |", o.id, o.path).unwrap();
    }
    let count = |v: &Value| v["Items"].as_array().map_or(0, Vec::len);
    let seasons = g.get(&format!("/Shows/{series}/Seasons")).await;
    let by_parent = g.get(&format!("/Items?ParentId={series}")).await;
    let by_type = g.get("/Items?Recursive=true&IncludeItemTypes=Season").await;
    let eps = g.get(&format!("/Shows/{series}/Episodes")).await;
    let season_id = seasons["Items"][0]["Id"].as_str().unwrap_or("").to_string();
    let in_season = g.get(&format!("/Items?ParentId={season_id}")).await;
    writeln!(
        rep,
        "\nShow structure for the fixture: `/Shows/{{id}}/Seasons` {}, `/Items?ParentId=series` {}, `/Items?Recursive&IncludeItemTypes=Season` {}, `/Shows/{{id}}/Episodes` {}, `/Items?ParentId=season` {}.",
        count(&seasons),
        count(&by_parent),
        count(&by_type),
        count(&eps),
        count(&in_season)
    )
    .unwrap();
    let admin_web: Vec<&str> = all
        .iter()
        .filter(|o| {
            o.class == "admin" && o.who.contains("web") && probes[&concrete(&o.path)].0 == 404
        })
        .map(|o| o.id.as_str())
        .collect();
    writeln!(
        rep,
        "\nAdministration operations jellyfin-web calls that answer 404 here ({}): {}\n",
        admin_web.len(),
        admin_web.join(", ")
    )
    .unwrap();
    // ---- 4. strict shapes: the types, required and nullable flags of the OpenAPI schema against every answer fetched above
    let sh = shapes();
    // The checker itself: a wrong type, a null and a missing required property must be seen.
    let mut probe = BTreeSet::new();
    check(
        &sh,
        "UserItemDataDto",
        &json!({"Played": "yes", "PlaybackPositionTicks": null}),
        "X",
        &mut probe,
    );
    assert!(probe.len() >= 2, "shape checker is blind: {probe:?}");
    let mut cover: BTreeMap<&str, usize> = BTreeMap::new();
    for (s, _, _) in &samples {
        *cover.entry(s).or_default() += 1;
    }
    let mut viol: BTreeSet<(String, String, String)> = BTreeSet::new();
    for (schema, route, v) in &samples {
        let mut out = BTreeSet::new();
        check(&sh, schema, v, schema, &mut out);
        viol.extend(
            out.into_iter()
                .map(|m| (schema.to_string(), route.clone(), m)),
        );
    }
    // PlaybackInfo is the one answer without which nothing plays: complete for strict clients, and never a transcode.
    let mut sources = 0;
    for (schema, route, v) in &samples {
        if *schema != "PlaybackInfoResponse" {
            continue;
        }
        let mut out = BTreeSet::new();
        for s in v["MediaSources"].as_array().into_iter().flatten() {
            sources += 1;
            check_complete(&sh, "MediaSourceInfo", s, &mut out);
            for m in s["MediaStreams"].as_array().into_iter().flatten() {
                check_complete(&sh, "MediaStream", m, &mut out);
            }
            assert_eq!(s["SupportsTranscoding"], false);
            for k in ["TranscodingUrl", "TranscodingContainer"] {
                assert!(s.get(k).is_none(), "PlaybackInfo offers {k}");
            }
        }
        viol.extend(
            out.into_iter()
                .map(|m| (schema.to_string(), route.clone(), m)),
        );
    }
    assert!(sources > 0, "no PlaybackInfo was checked");
    let mut per: BTreeMap<&str, usize> = BTreeMap::new();
    for (s, _, _) in &viol {
        *per.entry(s).or_default() += 1;
    }
    writeln!(
        rep,
        "\n### Strict shapes: {} violations over {} answers\n",
        viol.len(),
        samples.len()
    )
    .unwrap();
    writeln!(rep, "Types, required properties and nullability of `tests/data/jellyfin-shapes.tsv` (OpenAPI 12.4.0) against each answer above (answers per schema: {cover:?}), deduplicated per route and JSON path (`[]` = any array element). Per schema: {per:?}\n\n| Schema | Route | Path: problem |\n|---|---|---|").unwrap();
    for (s, r, m) in &viol {
        writeln!(rep, "| {s} | {r} | {m} |").unwrap();
    }
    println!("{rep}");
    if let Ok(p) = std::env::var("NOCTURNE_PARITY_REPORT") {
        std::fs::write(p, &rep).unwrap();
    }

    // Sanity: the probe itself works (the sign-in route answers POST, an invented path does not exist).
    assert_eq!(probes[&concrete("/Users/AuthenticateByName")].0, 405);
    assert!(
        probes[&concrete("/Users/AuthenticateByName")]
            .1
            .contains("POST")
    );
    assert!(
        failing.len() <= MAX_FAILING_GETS,
        "{} GET operations fail on the fixture, ceiling {MAX_FAILING_GETS}",
        failing.len()
    );
    assert!(
        missing.len() <= MAX_MISSING_CLIENT_OPS,
        "{} client operations missing, ceiling {MAX_MISSING_CLIENT_OPS}",
        missing.len()
    );
    assert!(
        viol.is_empty(),
        "{} strict-shape violations (ceiling 0: wrong JSON type, missing required property or null for a non-nullable one; see the report)",
        viol.len()
    );
    assert!(
        never_item <= MAX_NEVER_FIELDS,
        "{never_item} BaseItemDto fields never emitted, ceiling {MAX_NEVER_FIELDS}"
    );
}
