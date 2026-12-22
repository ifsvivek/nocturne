//! List semantics for local items (docs/dev/PARITY.md, track G3): seasons, filters, sorting, paging, name lists and filter lists, over HTTP on a generated library with `.nfo` files, and the cost of a recursive season list on a large index.
use nocturne_core::gateway::GatewaySettings;
use nocturne_core::source::SourceId;
use nocturne_gateway::config::{Config, Paths};
use nocturne_gateway::idmap::{Gid, IdMap};
use nocturne_gateway::local_dto::{Ctx, Filter, query};
use nocturne_gateway::rewrite::Aliases;
use nocturne_gateway::server;
use nocturne_gateway::state::{State, UpKind, UpState, Upstream};
use nocturne_local::{Index, Item, Library, LocalId, Media, Meta, Parsed, Root, ShowInfo};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

fn write(p: PathBuf, b: &str) {
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, b).unwrap();
}

/// Three films, a show of three seasons (one is the specials) and a second show.
fn media(d: &Path) {
    for (dir, nfo) in [
        (
            "Alpha (2020)",
            "<movie><title>Alpha</title><originaltitle>Alfa</originaltitle><plot>Long.</plot><genre>Drama</genre><studio>Pics</studio><tag>noir</tag><mpaa>PG-13</mpaa><rating>7.5</rating><runtime>90</runtime><premiered>2020-02-10</premiered><director>Dee Rector</director><actor><name>Ann Actor</name></actor></movie>",
        ),
        (
            "Beta (2022)",
            "<movie><title>Beta</title><genre>Comedy</genre><genre>Drama</genre><studio>Other</studio><mpaa>R</mpaa><rating>6.0</rating><runtime>100</runtime><premiered>2022-06-01</premiered><actor><name>Bob Bare</name></actor></movie>",
        ),
        (
            "Gamma (2018)",
            "<movie><title>Gamma</title><plot>Scary.</plot><genre>Horror</genre><studio>Pics</studio><mpaa>PG-13</mpaa><rating>8.5</rating><runtime>80</runtime><premiered>2018-10-31</premiered><actor><name>Ann Actor</name></actor></movie>",
        ),
    ] {
        write(d.join(dir).join(format!("{dir}.mkv")), "not a video");
        write(d.join(dir).join(format!("{dir}.nfo")), nfo);
    }
    write(d.join("Beta (2022)/Featurettes/Making of.mkv"), "x");
    write(d.join("Beta (2022)/Beta (2022)-trailer.mkv"), "x");
    let saga = d.join("Saga (2019)");
    write(
        saga.join("tvshow.nfo"),
        "<tvshow><title>Saga</title><year>2019</year><premiered>2019-03-01</premiered><genre>Drama</genre><studio>Net One</studio><actor><name>Cy Cast</name></actor></tvshow>",
    );
    for (f, extra) in [
        ("Specials/Saga - S00E01", "<title>Extra</title>"),
        (
            "Season 01/Saga - S01E01",
            "<title>Start</title><actor><name>Guest Gus</name></actor>",
        ),
        ("Season 01/Saga - S01E02", "<title>Middle</title>"),
        ("Season 02/Saga - S02E01", "<title>Later</title>"),
    ] {
        write(saga.join(format!("{f}.mkv")), "ep");
        write(
            saga.join(format!("{f}.nfo")),
            &format!("<episodedetails>{extra}</episodedetails>"),
        );
    }
    let zed = d.join("Zed (2021)");
    write(
        zed.join("tvshow.nfo"),
        "<tvshow><title>Zed</title><year>2021</year><premiered>2021-01-01</premiered><genre>Comedy</genre></tvshow>",
    );
    write(zed.join("Season 01/Zed - S01E01.mkv"), "ep");
    write(
        zed.join("Season 01/Zed - S01E01.nfo"),
        "<episodedetails><title>Zed One</title></episodedetails>",
    );
}

struct Gw {
    base: String,
    token: String,
    http: reqwest::Client,
    _tmp: tempfile::TempDir,
}

impl Gw {
    fn req(&self, m: reqwest::Method, p: &str) -> reqwest::RequestBuilder {
        self.http.request(m, format!("{}{p}", self.base)).header(
            "Authorization",
            format!(r#"MediaBrowser Token="{}""#, self.token),
        )
    }

    async fn get(&self, p: &str) -> Value {
        let r = self.req(reqwest::Method::GET, p).send().await.unwrap();
        assert_eq!(r.status(), 200, "{p}");
        r.json().await.unwrap()
    }

    async fn post(&self, p: &str) {
        let r = self.req(reqwest::Method::POST, p).send().await.unwrap();
        assert!(r.status().is_success(), "{p}: {}", r.status());
    }

    /// The items of a recursive list.
    async fn list(&self, q: &str) -> Vec<Value> {
        self.get(&format!("/Items?Recursive=true&{q}")).await["Items"]
            .as_array()
            .unwrap()
            .clone()
    }

    /// Their names, in the order the gateway answered.
    async fn names(&self, q: &str) -> Vec<String> {
        names_of(&self.list(q).await)
    }

    async fn id_of(&self, q: &str, name: &str) -> String {
        let l = self.list(q).await;
        let it = l.iter().find(|i| i["Name"] == name).unwrap();
        it["Id"].as_str().unwrap().into()
    }
}

fn names_of(v: &[Value]) -> Vec<String> {
    v.iter()
        .map(|i| i["Name"].as_str().unwrap().into())
        .collect()
}

async fn start() -> Gw {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().join("media");
    media(&root);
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
    Gw {
        base,
        token: auth["AccessToken"].as_str().unwrap().into(),
        http,
        _tmp: tmp,
    }
}

const MOVIES: &str = "IncludeItemTypes=Movie";
const TITLES: &str = "IncludeItemTypes=Movie,Series";

#[tokio::test]
async fn seasons_are_list_results() {
    let g = start().await;
    let all = g.list("IncludeItemTypes=Season").await;
    let mut got: Vec<(String, u64)> = all
        .iter()
        .map(|s| {
            (
                s["SeriesName"].as_str().unwrap().into(),
                s["IndexNumber"].as_u64().unwrap(),
            )
        })
        .collect();
    got.sort();
    let want = [("Saga", 0), ("Saga", 1), ("Saga", 2), ("Zed", 1)];
    assert_eq!(got, want.map(|(a, b)| (a.to_string(), b)));
    let saga = g.id_of("IncludeItemTypes=Series", "Saga").await;
    for s in &all {
        assert!(Gid::parse(s["ParentId"].as_str().unwrap()).is_some(), "{s}");
        assert_eq!(s["ParentId"], s["SeriesId"]);
        assert_eq!(s["Type"], "Season");
        if s["SeriesName"] == "Saga" {
            assert_eq!(s["ParentId"], saga.as_str());
        }
    }
    // Under the show, recursive or not, with or without the type; in number order (the specials first).
    for q in [
        format!("ParentId={saga}&IncludeItemTypes=Season"),
        format!("ParentId={saga}"),
    ] {
        let r = g.get(&format!("/Items?{q}")).await;
        let seasons: Vec<&str> = r["Items"]
            .as_array()
            .unwrap()
            .iter()
            .map(|s| s["Name"].as_str().unwrap())
            .collect();
        assert_eq!(seasons, ["Specials", "Season 1", "Season 2"], "{q}");
        assert_eq!(r["TotalRecordCount"], 3);
    }
    // A season's episodes have it as parent, and the show's recursive list reaches them.
    let seasons = g
        .list(&format!("ParentId={saga}&IncludeItemTypes=Season"))
        .await;
    let one = seasons.iter().find(|s| s["IndexNumber"] == 1).unwrap();
    assert_eq!(one["ChildCount"], 2);
    let eps = g
        .get(&format!("/Items?ParentId={}", one["Id"].as_str().unwrap()))
        .await;
    let eps = eps["Items"].as_array().unwrap();
    assert_eq!(names_of(eps), ["Start", "Middle"]);
    assert!(eps.iter().all(|e| e["ParentId"] == one["Id"]));
    let deep = g
        .names(&format!("ParentId={saga}&IncludeItemTypes=Episode"))
        .await;
    assert_eq!(deep.len(), 4);
}

#[tokio::test]
async fn filters_find_local_items() {
    let g = start().await;
    // Ids as an item shows them, before and after a name list merges them.
    let alpha = g.list(MOVIES).await.remove(0);
    assert_eq!(alpha["Name"], "Alpha");
    let single = alpha["GenreItems"][0]["Id"].as_str().unwrap().to_string();
    let lists = g.get("/Genres").await;
    let drama = lists["Items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["Name"] == "Drama")
        .unwrap()["Id"]
        .as_str()
        .unwrap()
        .to_string();
    let persons = g.get("/Persons").await;
    let ann = persons["Items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["Name"] == "Ann Actor")
        .unwrap()["Id"]
        .as_str()
        .unwrap()
        .to_string();
    let dee = persons["Items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["Name"] == "Dee Rector")
        .unwrap()["Id"]
        .as_str()
        .unwrap()
        .to_string();
    let studios = g.get("/Studios").await;
    let pics = studios["Items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|x| x["Name"] == "Pics")
        .unwrap()["Id"]
        .as_str()
        .unwrap()
        .to_string();
    let unknown = Gid::of("nothing").to_string();
    let alpha_id = alpha["Id"].as_str().unwrap().to_string();
    let beta_id = g.id_of(MOVIES, "Beta").await;
    let ep_types = "IncludeItemTypes=Episode";
    let table: Vec<(String, Vec<&str>)> = vec![
        (
            format!("{TITLES}&Genres=Drama"),
            vec!["Alpha", "Beta", "Saga"],
        ),
        (
            format!("{TITLES}&Genres=drama|horror"),
            vec!["Alpha", "Beta", "Gamma", "Saga"],
        ),
        (
            format!("{TITLES}&GenreIds={drama}"),
            vec!["Alpha", "Beta", "Saga"],
        ),
        (
            format!("{TITLES}&GenreIds={single}"),
            vec!["Alpha", "Beta", "Saga"],
        ),
        (format!("{TITLES}&GenreIds={unknown}"), vec![]),
        (format!("{MOVIES}&StudioIds={pics}"), vec!["Alpha", "Gamma"]),
        (format!("{MOVIES}&Studios=Pics"), vec!["Alpha", "Gamma"]),
        (
            format!("{MOVIES}&Studios=Other|Pics"),
            vec!["Alpha", "Beta", "Gamma"],
        ),
        (format!("{MOVIES}&PersonIds={ann}"), vec!["Alpha", "Gamma"]),
        (format!("{MOVIES}&PersonIds={unknown}"), vec![]),
        (format!("{MOVIES}&Person=Bob%20Bare"), vec!["Beta"]),
        (format!("{MOVIES}&PersonIds={dee}"), vec!["Alpha"]),
        (
            format!("{MOVIES}&Person=Dee%20Rector&PersonTypes=Director"),
            vec!["Alpha"],
        ),
        (
            format!("{MOVIES}&Person=Dee%20Rector&PersonTypes=Actor"),
            vec![],
        ),
        (format!("{ep_types}&Person=Guest%20Gus"), vec!["Start"]),
        (format!("{MOVIES}&Years=2020"), vec!["Alpha"]),
        (format!("{MOVIES}&Years=2018,2022"), vec!["Beta", "Gamma"]),
        (
            format!("{MOVIES}&OfficialRatings=PG-13"),
            vec!["Alpha", "Gamma"],
        ),
        (format!("{MOVIES}&Tags=noir"), vec!["Alpha"]),
        (
            format!("{MOVIES}&ExcludeItemIds={alpha_id}"),
            vec!["Beta", "Gamma"],
        ),
        (
            format!("{TITLES}&ExcludeItemTypes=Series"),
            vec!["Alpha", "Beta", "Gamma"],
        ),
        (format!("{MOVIES}&HasOverview=true"), vec!["Alpha", "Gamma"]),
        (format!("{MOVIES}&HasOverview=false"), vec!["Beta"]),
        (
            format!("{MOVIES}&MinCommunityRating=7"),
            vec!["Alpha", "Gamma"],
        ),
        (
            format!("{MOVIES}&MinPremiereDate=2019-01-01&MaxPremiereDate=2021-01-01"),
            vec!["Alpha"],
        ),
        (
            format!("{MOVIES}&MinPremiereDate=2020-01-01T00:00:00.0000000Z"),
            vec!["Alpha", "Beta"],
        ),
        (format!("{MOVIES}&NameStartsWith=B"), vec!["Beta"]),
        (
            format!("{MOVIES}&NameStartsWithOrGreater=B"),
            vec!["Beta", "Gamma"],
        ),
        (format!("{MOVIES}&NameLessThan=B"), vec!["Alpha"]),
        (format!("{MOVIES}&SearchTerm=alfa"), vec!["Alpha"]),
        (format!("{MOVIES}&SearchTerm=bob"), vec!["Beta"]),
        (format!("{MOVIES}&IsHD=true"), vec![]),
        (
            format!("{MOVIES}&IsHD=false"),
            vec!["Alpha", "Beta", "Gamma"],
        ),
        (format!("{MOVIES}&HasSubtitles=true"), vec![]),
        (
            format!("{MOVIES}&Is3D=false"),
            vec!["Alpha", "Beta", "Gamma"],
        ),
        (format!("{MOVIES}&Is3D=true"), vec![]),
        (
            format!("{MOVIES}&VideoTypes=VideoFile"),
            vec!["Alpha", "Beta", "Gamma"],
        ),
        (format!("{MOVIES}&VideoTypes=Dvd,BluRay"), vec![]),
        (
            format!("{MOVIES}&Genres=Drama&MinCommunityRating=7"),
            vec!["Alpha"],
        ),
        (
            format!("{MOVIES}&GenreIds={drama}&Studios=Other"),
            vec!["Beta"],
        ),
    ];
    for (q, want) in &table {
        assert_eq!(&g.names(q).await, want, "{q}");
    }
    // Watched and favourite marks.
    g.post(&format!("/UserPlayedItems/{beta_id}")).await;
    g.post(&format!("/UserFavoriteItems/{alpha_id}")).await;
    for (q, want) in [
        (format!("{MOVIES}&IsPlayed=true"), vec!["Beta"]),
        (
            format!("{MOVIES}&Filters=IsUnplayed"),
            vec!["Alpha", "Gamma"],
        ),
        (format!("{MOVIES}&Filters=IsPlayed"), vec!["Beta"]),
        (format!("{MOVIES}&IsFavorite=true"), vec!["Alpha"]),
        (format!("{MOVIES}&Filters=IsFavorite"), vec!["Alpha"]),
        (format!("{MOVIES}&Filters=IsFavorite&Genres=Comedy"), vec![]),
        (
            format!("{TITLES}&Filters=IsFavorite&Genres=Drama"),
            vec!["Alpha"],
        ),
        (
            format!("{MOVIES}&Filters=IsFavorite,IsUnplayed"),
            vec!["Alpha"],
        ),
        (format!("{MOVIES}&Filters=IsResumable"), vec![]),
    ] {
        assert_eq!(g.names(&q).await, want, "{q}");
    }
    let fav = g.list(&format!("{MOVIES}&IsFavorite=true")).await;
    assert_eq!(fav[0]["UserData"]["IsFavorite"], true);
    let _ = beta_id;
}

#[tokio::test]
async fn sorting_follows_the_keys() {
    let g = start().await;
    let by = |q: &str| format!("{MOVIES}&{q}");
    for (q, want) in [
        ("SortBy=SortName", ["Alpha", "Beta", "Gamma"]),
        (
            "SortBy=Name&SortOrder=Descending",
            ["Gamma", "Beta", "Alpha"],
        ),
        (
            "SortBy=ProductionYear&SortOrder=Descending",
            ["Beta", "Alpha", "Gamma"],
        ),
        ("SortBy=CommunityRating", ["Beta", "Alpha", "Gamma"]),
        (
            "SortBy=CommunityRating&SortOrder=Descending",
            ["Gamma", "Alpha", "Beta"],
        ),
        ("SortBy=PremiereDate", ["Gamma", "Alpha", "Beta"]),
        ("SortBy=Runtime", ["Gamma", "Alpha", "Beta"]),
        (
            "SortBy=Runtime&SortOrder=Descending",
            ["Beta", "Alpha", "Gamma"],
        ),
        // Two keys, one direction each.
        (
            "SortBy=ProductionYear,SortName&SortOrder=Ascending,Descending",
            ["Gamma", "Alpha", "Beta"],
        ),
    ] {
        assert_eq!(g.names(&by(q)).await, want, "{q}");
    }
    // Created at the same moment, so the second key decides; the order is the same in both directions' tie.
    let created = g.names(&by("SortBy=DateCreated,SortName")).await;
    assert_eq!(created.len(), 3);
    // Play count: the watched film first when descending.
    let beta = g.id_of(MOVIES, "Beta").await;
    g.post(&format!("/UserPlayedItems/{beta}")).await;
    let n = g
        .names(&by(
            "SortBy=PlayCount,SortName&SortOrder=Descending,Ascending",
        ))
        .await;
    assert_eq!(n[0], "Beta");
    // Episodes by show, season and episode.
    let eps = g
        .names("IncludeItemTypes=Episode&SortBy=SeriesSortName,ParentIndexNumber,IndexNumber")
        .await;
    assert_eq!(eps, ["Extra", "Start", "Middle", "Later", "Zed One"]);
    let eps = g
        .names("IncludeItemTypes=Episode&SortBy=SeriesSortName,ParentIndexNumber,IndexNumber&SortOrder=Descending")
        .await;
    assert_eq!(eps[0], "Zed One");
    // The default for a show's episodes is by number, not by title.
    let saga = g.id_of("IncludeItemTypes=Series", "Saga").await;
    let eps = g
        .names(&format!("ParentId={saga}&IncludeItemTypes=Episode"))
        .await;
    assert_eq!(eps, ["Extra", "Start", "Middle", "Later"]);
    // Random answers every item, whatever the order.
    let mut r = g.names(&by("SortBy=Random")).await;
    r.sort();
    assert_eq!(r, ["Alpha", "Beta", "Gamma"]);
}

#[tokio::test]
async fn paging_and_totals() {
    let g = start().await;
    async fn get(g: &Gw, q: &str) -> Value {
        g.get(&format!(
            "/Items?Recursive=true&{MOVIES}&SortBy=SortName&{q}"
        ))
        .await
    }
    let r = get(&g, "StartIndex=1&Limit=1").await;
    assert_eq!(names_of(r["Items"].as_array().unwrap()), ["Beta"]);
    assert_eq!(
        (&r["TotalRecordCount"], &r["StartIndex"]),
        (&json!(3), &json!(1))
    );
    // The total counts what the filters leave, not the page.
    let r = get(&g, "Genres=Drama&Limit=1").await;
    assert_eq!(
        (r["Items"].as_array().unwrap().len(), &r["TotalRecordCount"]),
        (1, &json!(2))
    );
    let r = get(&g, "Genres=Drama&StartIndex=1&Limit=5").await;
    assert_eq!(names_of(r["Items"].as_array().unwrap()), ["Beta"]);
    assert_eq!(r["TotalRecordCount"], 2);
    // Past the end, and no items asked for.
    let r = get(&g, "StartIndex=10").await;
    assert_eq!(
        (r["Items"].as_array().unwrap().len(), &r["TotalRecordCount"]),
        (0, &json!(3))
    );
    let r = get(&g, "Limit=0").await;
    assert_eq!(
        (r["Items"].as_array().unwrap().len(), &r["TotalRecordCount"]),
        (0, &json!(3))
    );
    // Without a total the key stays, with what the page holds.
    let r = get(&g, "Limit=2&EnableTotalRecordCount=false").await;
    assert_eq!(r["Items"].as_array().unwrap().len(), 2);
    assert_eq!(r["TotalRecordCount"], 2);
}

#[tokio::test]
async fn fields_trim_the_cast() {
    let g = start().await;
    let plain = g.list("IncludeItemTypes=Series").await;
    assert!(plain[0].get("People").is_none(), "{}", plain[0]);
    let asked = g
        .list("IncludeItemTypes=Series&Fields=People,Overview")
        .await;
    assert_eq!(asked[0]["People"][0]["Name"], "Cy Cast");
    // A detail answer always has it.
    let id = plain[0]["Id"].as_str().unwrap();
    assert_eq!(
        g.get(&format!("/Items/{id}")).await["People"][0]["Name"],
        "Cy Cast"
    );
}

#[tokio::test]
async fn name_lists_include_local_titles() {
    let g = start().await;
    let items = |v: &Value| -> Vec<Value> { v["Items"].as_array().unwrap().clone() };
    let genres = items(&g.get("/Genres").await);
    assert_eq!(names_of(&genres), ["Comedy", "Drama", "Horror"]);
    let drama = genres.iter().find(|x| x["Name"] == "Drama").unwrap();
    assert_eq!(
        (&drama["MovieCount"], &drama["SeriesCount"]),
        (&json!(2), &json!(1))
    );
    // The id of the list is the id items show, and filters by it.
    let alpha = g.list(MOVIES).await.remove(0);
    assert_eq!(alpha["GenreItems"][0]["Id"], drama["Id"]);
    let by_id = g
        .names(&format!(
            "{TITLES}&GenreIds={}",
            drama["Id"].as_str().unwrap()
        ))
        .await;
    assert_eq!(by_id, ["Alpha", "Beta", "Saga"]);
    // Scoped to the movies, searched, paged.
    let r = items(&g.get(&format!("/Genres?{MOVIES}")).await);
    assert_eq!(names_of(&r), ["Comedy", "Drama", "Horror"]);
    assert!(r.iter().all(|x| x.get("SeriesCount").is_none()));
    let r = items(&g.get("/Genres?SearchTerm=dra").await);
    assert_eq!(names_of(&r), ["Drama"]);
    let r = g.get("/Genres?StartIndex=1&Limit=1").await;
    assert_eq!(names_of(&items(&r)), ["Drama"]);
    assert_eq!(r["TotalRecordCount"], 3);
    let r = items(&g.get("/Genres?NameStartsWith=H").await);
    assert_eq!(names_of(&r), ["Horror"]);
    let studios = items(&g.get("/Studios").await);
    assert_eq!(names_of(&studios), ["Net One", "Other", "Pics"]);
    assert_eq!(studios[2]["MovieCount"], 2);
    let persons = items(&g.get("/Persons").await);
    assert_eq!(
        names_of(&persons),
        ["Ann Actor", "Bob Bare", "Cy Cast", "Dee Rector"]
    );
    assert_eq!(persons[0]["MovieCount"], 2);
    let years = items(&g.get("/Years").await);
    assert_eq!(names_of(&years), ["2018", "2019", "2020", "2021", "2022"]);
    // Items/Filters and Filters2.
    let f = g.get(&format!("/Items/Filters?{TITLES}")).await;
    assert_eq!(f["Genres"], json!(["Comedy", "Drama", "Horror"]));
    assert_eq!(f["Years"], json!([2018, 2019, 2020, 2021, 2022]));
    assert_eq!(f["OfficialRatings"], json!(["PG-13", "R"]));
    assert_eq!(f["Tags"], json!(["noir"]));
    let f2 = g.get(&format!("/Items/Filters2?{TITLES}")).await;
    assert_eq!(
        names_of(&items(&json!({"Items": f2["Genres"]}))),
        ["Comedy", "Drama", "Horror"]
    );
    assert_eq!(f2["Genres"][1]["Id"], drama["Id"]);
    // Only the movies' years.
    let f = g.get(&format!("/Items/Filters?{MOVIES}")).await;
    assert_eq!(f["Years"], json!([2018, 2020, 2022]));
}

/// 10,000 episodes in 200 shows of 5 seasons: every season in one list walks the library a fixed number of times, and a filtered list of episodes is as cheap as an unfiltered one.
#[test]
fn a_season_list_does_not_walk_the_library_per_season() {
    let t = tempfile::tempdir().unwrap();
    let root = PathBuf::from("/nowhere/shows");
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
            let season = n % 5 + 1;
            ix.items.push(Item {
                id,
                path: dir.join(format!("Season {season}/e{n}.mkv")),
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
                    season,
                    episode: n + 1,
                    episode_end: None,
                    title: None,
                    ids: Default::default(),
                },
                nfo: Some(Meta {
                    genres: vec![if s % 2 == 0 { "Even" } else { "Odd" }.into()],
                    ..Default::default()
                }),
                art: Default::default(),
                side_sig: 0,
                probe: None,
            });
        }
        ix.shows.push(ShowInfo {
            dir,
            meta: None,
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
    let f = |kind: &str| Filter {
        types: vec![kind.into()],
        recursive: true,
        ..Default::default()
    };
    let before = nocturne_local::walks();
    let t0 = std::time::Instant::now();
    let v = query(&lib, &f("season"), &c);
    let walks = nocturne_local::walks() - before;
    println!("{} seasons: {:?}, {walks} walks", v.len(), t0.elapsed());
    assert_eq!(v.len(), 1000);
    assert!(v.iter().all(|s| s["ChildCount"] == 10), "{}", v[0]);
    assert!(walks <= 3, "{walks} walks for 1000 seasons");
    let mut filtered = f("episode");
    filtered.facets = vec![(
        nocturne_gateway::local_dto::Facet::Genre,
        vec!["even".into()],
    )];
    let before = nocturne_local::walks();
    let v = query(&lib, &filtered, &c);
    assert_eq!(v.len(), 5000);
    assert!(nocturne_local::walks() - before <= 3);
}

/// E2E finding: Next Up was always empty for a standalone (local only) library.
#[tokio::test]
async fn next_up_lists_local_series() {
    let g = start().await;
    async fn next(g: &Gw) -> Vec<String> {
        names_of(
            g.get("/Shows/NextUp?Limit=24").await["Items"]
                .as_array()
                .unwrap(),
        )
    }
    assert!(next(&g).await.is_empty(), "nothing watched yet");
    let start_ = g.id_of("IncludeItemTypes=Episode", "Start").await;
    g.post(&format!("/UserPlayedItems/{start_}")).await;
    assert_eq!(next(&g).await, ["Middle"]);
    let mid = g.id_of("IncludeItemTypes=Episode", "Middle").await;
    g.post(&format!("/UserPlayedItems/{mid}")).await;
    assert_eq!(
        next(&g).await,
        ["Later"],
        "the next season, not the specials"
    );
}

/// E2E finding: a film's extras folder and `-trailer` file never reached the apps (counts missing, both routes empty).
#[tokio::test]
async fn local_extras_and_trailers_are_served() {
    let g = start().await;
    let id = g.id_of(MOVIES, "Beta").await;
    let d = g.get(&format!("/Items/{id}")).await;
    assert_eq!(
        (
            d["SpecialFeatureCount"].as_u64(),
            d["LocalTrailerCount"].as_u64()
        ),
        (Some(1), Some(1))
    );
    let f = g.get(&format!("/Items/{id}/SpecialFeatures")).await;
    assert_eq!(names_of(f.as_array().unwrap()), ["Making of"]);
    assert_eq!(f[0]["ExtraType"], "Featurette");
    let t = g.get(&format!("/Items/{id}/LocalTrailers")).await;
    assert_eq!(t.as_array().unwrap().len(), 1);
    assert_eq!(t[0]["Type"], "Trailer");
    assert_eq!(g.names(MOVIES).await.len(), 3, "extras are not films");
}
