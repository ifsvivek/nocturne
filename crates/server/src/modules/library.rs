//! Module `library`: the library manager's routes and lifecycle (engine: `crate::library`). Starting it seeds a standard quality profile per media kind on first use and starts the queue and job loops; stopping it ends them.
use crate::api::{ApiErr, ApiResult, ok, saved};
use crate::library::Engine;
use crate::module::{ApiRouter, BoxFut, Module, Perm};
use crate::prowlarr;
use crate::state::Shared;
use axum::Json;
use axum::extract::{Path, Query, State};
use nocturne_arr_types::{Caps, IndexerDef, MediaKind, Release};
use nocturne_core::server::{
    AfterDownload, BlockEntry, CalendarEntry, Candidate, HistoryEntry, Job, JobInfo,
    Library as Lib, LookupHit, NewTitle, Profile, QueueItem, Title, TitleDetail, Unmatched,
};
use serde::Deserialize;
use serde_json::Value;
use std::sync::{Arc, Mutex, RwLock};

/// The running engine, for other modules (requests): `sh.ext::<LibSlot>()`.
#[derive(Default)]
pub struct LibSlot(pub RwLock<Option<Arc<Engine>>>);

impl LibSlot {
    pub fn get(&self) -> Result<Arc<Engine>, ApiErr> {
        self.0.read().unwrap().clone().ok_or_else(|| {
            ApiErr(
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                "the library module is off".into(),
            )
        })
    }
}

pub struct Library {
    engine: Arc<Engine>,
    stop: Mutex<Option<tokio::sync::watch::Sender<bool>>>,
}

impl Library {
    pub fn new(engine: Arc<Engine>) -> Self {
        Self {
            engine,
            stop: Mutex::default(),
        }
    }
}

impl Module for Library {
    fn name(&self) -> &'static str {
        "library"
    }

    fn routes(&self, r: ApiRouter) -> ApiRouter {
        use Perm::*;
        r.get("/libraries", LibraryManage, libraries)
            .post("/libraries", LibraryManage, add_library)
            .put("/libraries/{id}", LibraryManage, put_library)
            .delete("/libraries/{id}", LibraryManage, delete_library)
            .post("/libraries/{id}/scan", LibraryScan, scan_library)
            .post("/refresh", LibraryScan, refresh_art)
            .get("/unmatched", LibraryManage, unmatched)
            .post("/unmatched/{id}/match", LibraryManage, match_unmatched)
            .get("/profiles", ProfilesManage, profiles)
            .post("/profiles", ProfilesManage, add_profile)
            .put("/profiles/{id}", ProfilesManage, put_profile)
            .delete("/profiles/{id}", ProfilesManage, delete_profile)
            .get("/indexers", IndexersManage, indexers)
            .post("/indexers", IndexersManage, add_indexer)
            .put("/indexers/{id}", IndexersManage, put_indexer)
            .delete("/indexers/{id}", IndexersManage, delete_indexer)
            .post("/indexers/{id}/test", IndexersManage, test_indexer)
            .get("/prowlarr", IndexersManage, prowlarr_status)
            .post("/prowlarr", IndexersManage, prowlarr_connect)
            .delete("/prowlarr", IndexersManage, prowlarr_forget)
            .get("/prowlarr/detect", IndexersManage, prowlarr_detect)
            .get("/prowlarr/indexers", IndexersManage, prowlarr_list)
            .post("/prowlarr/import", IndexersManage, prowlarr_import)
            .get("/titles", LibraryManage, titles)
            .post("/titles", LibraryManage, add_title)
            .get("/titles/{id}", LibraryManage, title)
            .delete("/titles/{id}", LibraryManage, remove_title)
            .get("/titles/{id}/poster", LibraryManage, crate::art::poster)
            .get("/titles/{id}/backdrop", LibraryManage, crate::art::backdrop)
            .get(
                "/titles/{id}/units/{unit}/thumb",
                LibraryManage,
                crate::art::thumb,
            )
            .post("/titles/{id}/refresh", LibraryScan, refresh)
            .post("/titles/{id}/rescan", LibraryScan, rescan_title)
            .put("/titles/{id}/monitor", LibraryManage, monitor)
            .put("/titles/{id}/owned", LibraryManage, owned_bulk)
            .put("/titles/{id}/units/{unit}/owned", LibraryManage, owned_unit)
            .post("/titles/{id}/search", LibraryManage, search)
            .post("/titles/{id}/releases", LibraryManage, releases)
            .post("/titles/{id}/grab", LibraryManage, grab)
            .get("/queue", DownloadsView, queue)
            .delete("/queue/{id}", DownloadsManage, remove_grab)
            .post("/queue/{id}/retry", DownloadsManage, retry)
            .post("/queue/{id}/pause", DownloadsManage, pause)
            .post("/queue/{id}/resume", DownloadsManage, resume)
            .post("/queue/{id}/stop-seeding", DownloadsManage, stop_seeding)
            .post(
                "/queue/{id}/remove-keep-files",
                DownloadsManage,
                remove_keep,
            )
            .post("/queue/apply-after-download", DownloadsManage, apply_after)
            .get("/history", DownloadsView, history)
            .get("/blocklist", DownloadsView, blocklist)
            .delete("/blocklist/{id}", DownloadsManage, unblock)
            .get("/calendar", LibraryManage, calendar)
            // Searching for a title to ask for.
            .get("/lookup", RequestsCreate, lookup)
            // The TMDB key for movie artwork and details (kept in the keyring, never returned).
            .get("/metadata", LibraryManage, metadata)
            .put("/metadata", ServerSettings, put_metadata)
            .post("/metadata/test", ServerSettings, test_metadata)
            // The user's own OpenSubtitles key and login, for subtitle search and the download job (kept in the keyring, never returned).
            .get("/subtitles", LibraryManage, crate::subs::state)
            .put("/subtitles", ServerSettings, crate::subs::put)
            .post("/subtitles/test", ServerSettings, crate::subs::test)
            .get("/jobs", TasksRun, jobs)
            .post("/jobs/{job}/run", TasksRun, run_job)
    }

    fn start<'a>(&'a self, sh: &'a Shared) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            if sh.db.all::<Profile>()?.is_empty() {
                let mut ps: Vec<Profile> = [
                    MediaKind::Movie,
                    MediaKind::Series,
                    MediaKind::Music,
                    MediaKind::Book,
                ]
                .into_iter()
                .map(Profile::standard)
                .collect();
                sh.db.put_all(&mut ps)?;
            }
            let (tx, rx) = tokio::sync::watch::channel(false);
            *self.stop.lock().unwrap() = Some(tx);
            self.engine.meta.set_tmdb_key(sh.secrets.get(TMDB_KEY));
            sh.ext::<crate::subs::Subs>().bind(sh).await;
            *sh.ext::<LibSlot>().0.write().unwrap() = Some(self.engine.clone());
            *sh.ext::<crate::api::JobSlot>().0.lock().unwrap() = self.engine.jobs(sh);
            self.engine.spawn_loops(sh, rx.clone());
            spawn_change_checks(sh, self.engine.clone(), rx.clone());
            crate::watch::spawn(sh, self.engine.clone(), rx);
            Ok(())
        })
    }

    fn stop<'a>(&'a self, sh: &'a Shared) -> BoxFut<'a, ()> {
        Box::pin(async move {
            if let Some(tx) = self.stop.lock().unwrap().take() {
                tx.send_replace(true);
            }
            *sh.ext::<LibSlot>().0.write().unwrap() = None;
        })
    }

    /// Its section has only `enabled`: nothing to reload.
    fn reload<'a>(&'a self, _: &'a Shared) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async { Ok(()) })
    }
}

/// Name of the TMDB key in the server's secrets.
const TMDB_KEY: &str = "tmdb";

#[derive(serde::Serialize)]
struct MetaState {
    tmdb_configured: bool,
    /// Movies and shows with no poster (only counted while no key is set, else 0).
    missing_art: u64,
}

fn count_missing_art(sh: &Shared) -> u64 {
    let Ok(libs) = sh.db.all::<Lib>() else {
        return 0;
    };
    libs.iter()
        .filter_map(|l| nocturne_local::Library::open(crate::scan::index_dir(sh, l.id)).ok())
        .map(|lib| {
            let movies = lib
                .items(nocturne_local::Kind::Movie)
                .iter()
                .filter(|v| v.art.poster.is_none())
                .count();
            let shows = lib
                .series()
                .iter()
                .filter(|s| s.art.poster.is_none())
                .count();
            (movies + shows) as u64
        })
        .sum()
}

async fn metadata(State(sh): State<Shared>) -> ApiResult<MetaState> {
    let e = eng(&sh)?;
    let sh2 = sh.clone();
    let st = tokio::task::spawn_blocking(move || {
        let configured = e.meta.tmdb_key().is_some();
        MetaState {
            tmdb_configured: configured,
            missing_art: if configured {
                0
            } else {
                count_missing_art(&sh2)
            },
        }
    })
    .await
    .map_err(|e| ApiErr::bad(e.to_string()))?;
    Ok(Json(st))
}

#[derive(Deserialize)]
struct MetaPut {
    /// Blank removes the key.
    tmdb_key: String,
}

/// Save (or remove) the key, then scan every library so titles get their details and artwork.
async fn put_metadata(State(sh): State<Shared>, Json(b): Json<MetaPut>) -> ApiResult<Value> {
    let e = eng(&sh)?;
    let key = b.tmdb_key.trim().to_string();
    let k = (!key.is_empty()).then_some(key);
    sh.secrets.set(TMDB_KEY, k.as_deref())?;
    e.meta.set_tmdb_key(k.clone());
    if k.is_some() {
        tokio::spawn(async move {
            let _ = e.run_job(&sh, Job::LibraryScan).await;
            // Misses cached while there was no key (or a wrong one) are asked again now.
            let _ = e.refresh_art_all(&sh, true).await;
        });
    }
    ok()
}

#[derive(Deserialize, Default)]
struct MetaTest {
    /// Test this key instead of the saved one.
    tmdb_key: Option<String>,
}

async fn test_metadata(State(sh): State<Shared>, b: Option<Json<MetaTest>>) -> ApiResult<Value> {
    let e = eng(&sh)?;
    let given = b
        .and_then(|b| b.0.tmdb_key)
        .filter(|k| !k.trim().is_empty());
    let e2 = e.clone();
    let key = match given {
        Some(k) => Some(k.trim().to_string()),
        None => tokio::task::spawn_blocking(move || e2.meta.tmdb_key())
            .await
            .map_err(|e| ApiErr::bad(e.to_string()))?,
    };
    let key = key.ok_or_else(|| ApiErr::bad("no TMDB key to test"))?;
    e.meta.check_tmdb(&key).await.map_err(ApiErr::bad)?;
    ok()
}

fn eng(sh: &Shared) -> Result<Arc<Engine>, ApiErr> {
    sh.ext::<LibSlot>().get()
}

/// How often the folders are looked at (names and times of the directories only); a scan follows only when something changed.
const CHECK_EVERY: std::time::Duration = std::time::Duration::from_secs(600);

/// At start and then every [`CHECK_EVERY`]: each library whose folder changed since its last complete scan is scanned. The full `library_scan` job (every 6 h) still catches what a directory time cannot, such as a file replaced in place.
fn spawn_change_checks(sh: &Shared, e: Arc<Engine>, mut stop: tokio::sync::watch::Receiver<bool>) {
    let sh = sh.clone();
    tokio::spawn(async move {
        loop {
            for l in sh.db.all::<Lib>().unwrap_or_default() {
                if let Err(err) = scan_if_needed(&sh, &e, l.id, false).await {
                    crate::slog!("scan of library {}: {err}", l.id);
                }
            }
            tokio::select! {
                () = tokio::time::sleep(CHECK_EVERY) => {}
                _ = stop.wait_for(|s| *s) => return,
                () = sh.stopped() => return,
            }
        }
    });
}

/// Scan a library as the `library_scan` job unless the cheap check says nothing changed: then nothing runs and the job's last run stays what it was (the full scan stays due every 6 hours). `asked`: the user pressed Scan.
pub(crate) async fn scan_if_needed(
    sh: &Shared,
    e: &Arc<Engine>,
    id: u64,
    asked: bool,
) -> Result<(), String> {
    if e.needs_scan(sh, id, asked).await? {
        e.scan_tracked(sh, id).await?;
    } else {
        // Nothing to scan, but files NOCTURNE imported may have been deleted by hand (the folder's times do not always show it).
        let n = e.drop_stale(sh, id).await?;
        if asked {
            sh.module_event(
                "library",
                "scan",
                serde_json::json!({"phase": "done", "summary": {"library": id, "unchanged": true, "gone": n}}),
            );
        }
    }
    Ok(())
}

/// The libraries, each with `offline`: its folder could not be read at the last scan (unmounted?), so its titles were left alone.
async fn libraries(State(sh): State<Shared>) -> ApiResult<Vec<Value>> {
    let all: Vec<Lib> = sh.db.all()?;
    Ok(Json(
        all.into_iter()
            .map(|l| {
                let off = crate::scan::is_offline(&sh, l.id);
                let mut v = serde_json::to_value(&l).unwrap_or(Value::Null);
                v["offline"] = off.into();
                v
            })
            .collect(),
    ))
}

/// A new library (or a moved one) is scanned for what is already in its folder.
async fn add_library(State(sh): State<Shared>, Json(mut l): Json<Lib>) -> ApiResult<Value> {
    l.id = 0;
    no_overlap(&sh, &l)?;
    let id = Engine::save_library(&sh, l)?;
    start_scan(&sh, id, false)?;
    saved(id)
}

/// Two libraries never share files: a root equal to, inside or above another library's root is refused.
fn no_overlap(sh: &Shared, l: &Lib) -> Result<(), ApiErr> {
    let real = |p: &std::path::Path| std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf());
    let root = real(&l.root);
    for o in sh.db.all::<Lib>()? {
        let other = real(&o.root);
        if o.id != l.id && (root.starts_with(&other) || other.starts_with(&root)) {
            return Err(ApiErr::conflict(format!(
                "{} overlaps the folder of the library \"{}\" ({}): a library's folder may not be the same as, inside or above another library's folder",
                l.root.display(),
                o.name,
                o.root.display()
            )));
        }
    }
    Ok(())
}

async fn put_library(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    Json(mut l): Json<Lib>,
) -> ApiResult<Value> {
    l.id = id;
    no_overlap(&sh, &l)?;
    let old = sh.db.get::<Lib>(id)?.map(|o| o.root);
    let root = l.root.clone();
    let id = Engine::save_library(&sh, l)?;
    if old.as_ref() != Some(&root) {
        start_scan(&sh, id, false)?;
    }
    crate::modules::gateway::libraries_changed(&sh).await;
    saved(id)
}

async fn delete_library(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    Engine::delete_library(&sh, id).map_err(ApiErr::conflict)?;
    let um: Vec<u64> = sh
        .db
        .all::<Unmatched>()?
        .into_iter()
        .filter(|u| u.library == id)
        .map(|u| u.id)
        .collect();
    sh.db.delete::<Unmatched>(&um)?;
    // The server's own index of the folder (never the folder itself).
    let _ = std::fs::remove_dir_all(crate::scan::index_dir(&sh, id));
    crate::modules::gateway::libraries_changed(&sh).await;
    ok()
}

/// Scan in the background; progress and the result come as `library` / `scan` module events. `check`: skip it when the folder looks unchanged and nothing waits to be matched.
fn start_scan(sh: &Shared, id: u64, check: bool) -> Result<(), ApiErr> {
    let e = eng(sh)?;
    sh.db.get::<Lib>(id)?.ok_or_else(ApiErr::not_found)?;
    let sh = sh.clone();
    tokio::spawn(async move {
        let r = if check {
            scan_if_needed(&sh, &e, id, true).await
        } else {
            e.scan_tracked(&sh, id).await.map(|_| ())
        };
        if let Err(err) = r {
            crate::slog!("scan of library {id}: {err}");
        }
    });
    Ok(())
}

async fn scan_library(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    start_scan(&sh, id, true)?;
    ok()
}

#[derive(Deserialize)]
struct LibQ {
    library: Option<u64>,
}

async fn unmatched(State(sh): State<Shared>, Query(q): Query<LibQ>) -> ApiResult<Vec<Unmatched>> {
    let mut all: Vec<Unmatched> = sh.db.all()?;
    all.retain(|u| q.library.is_none_or(|l| u.library == l));
    all.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(Json(all))
}

async fn match_unmatched(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    Json(hit): Json<LookupHit>,
) -> ApiResult<Value> {
    sh.db.get::<Unmatched>(id)?.ok_or_else(ApiErr::not_found)?;
    saved(
        eng(&sh)?
            .match_unmatched(&sh, id, hit)
            .await
            .map_err(ApiErr::bad)?,
    )
}

async fn profiles(State(sh): State<Shared>) -> ApiResult<Vec<Profile>> {
    Ok(Json(sh.db.all()?))
}

async fn add_profile(State(sh): State<Shared>, Json(mut p): Json<Profile>) -> ApiResult<Value> {
    p.id = 0;
    saved(Engine::save_profile(&sh, p)?)
}

async fn put_profile(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    Json(mut p): Json<Profile>,
) -> ApiResult<Value> {
    p.id = id;
    saved(Engine::save_profile(&sh, p)?)
}

async fn delete_profile(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    Engine::delete_profile(&sh, id).map_err(ApiErr::conflict)?;
    ok()
}

#[derive(Deserialize)]
struct IndexerSave {
    def: IndexerDef,
    #[serde(default)]
    api_key: Option<String>,
}

async fn indexers(State(sh): State<Shared>) -> ApiResult<Vec<IndexerDef>> {
    Ok(Json(sh.db.all()?))
}

async fn add_indexer(State(sh): State<Shared>, Json(mut s): Json<IndexerSave>) -> ApiResult<Value> {
    s.def.id = 0;
    saved(Engine::save_indexer(&sh, s.def, s.api_key.as_deref())?)
}

async fn put_indexer(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    Json(mut s): Json<IndexerSave>,
) -> ApiResult<Value> {
    s.def.id = id;
    saved(Engine::save_indexer(&sh, s.def, s.api_key.as_deref())?)
}

async fn delete_indexer(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    Engine::delete_indexer(&sh, id)?;
    ok()
}

async fn test_indexer(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Caps> {
    Ok(Json(eng(&sh)?.test_indexer(&sh, id).await?))
}

async fn prowlarr_status(State(sh): State<Shared>) -> ApiResult<prowlarr::Status> {
    Ok(Json(prowlarr::status(&sh).await))
}

#[derive(Deserialize)]
struct ProwlarrConnect {
    url: String,
    api_key: String,
    /// The user confirmed a host that is not local or private.
    #[serde(default)]
    allow_public: bool,
}

async fn prowlarr_connect(
    State(sh): State<Shared>,
    Json(c): Json<ProwlarrConnect>,
) -> ApiResult<prowlarr::Status> {
    Ok(Json(
        prowlarr::connect(&sh, &c.url, &c.api_key, c.allow_public).await?,
    ))
}

async fn prowlarr_forget(State(sh): State<Shared>) -> ApiResult<Value> {
    prowlarr::forget(&sh)?;
    ok()
}

async fn prowlarr_detect(State(sh): State<Shared>) -> ApiResult<Value> {
    Ok(Json(
        serde_json::json!({ "found": prowlarr::detect(&sh).await }),
    ))
}

async fn prowlarr_list(State(sh): State<Shared>) -> ApiResult<Vec<prowlarr::Entry>> {
    Ok(Json(prowlarr::list(&sh).await?))
}

async fn prowlarr_import(
    State(sh): State<Shared>,
    Json(r): Json<prowlarr::ImportReq>,
) -> ApiResult<prowlarr::Outcome> {
    Ok(Json(prowlarr::import(&sh, &r).await?))
}

/// `GET /library/titles`: every title, or with `limit` one page of them (`offset`, `q`, `kind`, `show`, `sort` apply either way). The number of titles that matched, before the page was cut, is in `x-total-count`.
async fn titles(
    State(sh): State<Shared>,
    Query(q): Query<crate::library::TitleQuery>,
) -> Result<([(&'static str, String); 1], Json<Value>), ApiErr> {
    let compact = q.compact == Some(true);
    let (total, rows) = tokio::task::spawn_blocking(move || Engine::title_rows(&sh, &q))
        .await
        .map_err(|e| ApiErr::bad(e.to_string()))??;
    let body = if compact {
        rows.iter()
            .map(|r| serde_json::json!({"id": r.title.id, "kind": r.title.kind, "name": r.title.name, "year": r.title.year}))
            .collect()
    } else {
        serde_json::to_value(&rows).map_err(|e| ApiErr::bad(e.to_string()))?
    };
    Ok(([("x-total-count", total.to_string())], Json(body)))
}

async fn add_title(State(sh): State<Shared>, Json(n): Json<NewTitle>) -> ApiResult<Value> {
    let id = eng(&sh)?.add_title(&sh, n).await.map_err(|e| {
        if e.starts_with("already monitored") {
            ApiErr::conflict(e)
        } else {
            ApiErr::bad(e)
        }
    })?;
    saved(id)
}

/// A title with its units, and what the library's index says about it.
#[derive(serde::Serialize)]
struct TitlePage {
    #[serde(flatten)]
    detail: TitleDetail,
    about: crate::art::About,
}

async fn title(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<TitlePage> {
    let detail = Engine::detail(&sh, id)?.ok_or_else(ApiErr::not_found)?;
    let about = tokio::task::spawn_blocking(move || crate::art::about(&sh, id))
        .await
        .map_err(|e| ApiErr::bad(e.to_string()))?;
    Ok(Json(TitlePage { detail, about }))
}

async fn remove_title(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    eng(&sh)?.remove_title(&sh, id).await?;
    ok()
}

/// `POST /library/refresh[?library=id]`: details and artwork of every library (or one), asking again whatever failed before (runs in the background).
async fn refresh_art(State(sh): State<Shared>, Query(q): Query<LibQ>) -> ApiResult<Value> {
    let e = eng(&sh)?;
    if let Some(l) = q.library {
        sh.db.get::<Lib>(l)?.ok_or_else(ApiErr::not_found)?;
    }
    tokio::spawn(async move {
        let _ = match q.library {
            Some(l) => e.refresh_art(&sh, l, true).await,
            None => e.refresh_art_all(&sh, true).await,
        };
    });
    ok()
}

async fn refresh(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    eng(&sh)?.refresh_title(&sh, id).await?;
    ok()
}

#[derive(Deserialize)]
struct MonitorBody {
    #[serde(default)]
    units: Vec<u64>,
    monitored: bool,
}

async fn monitor(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    Json(b): Json<MonitorBody>,
) -> ApiResult<Value> {
    Engine::monitor(&sh, id, &b.units, b.monitored)?;
    ok()
}

/// `POST /library/titles/{id}/rescan`: a forced scan of the title's library (not skipped when the folder looks unchanged). Returns once it is queued; the result comes as the `scan` module event.
async fn rescan_title(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    let t = sh.db.get::<Title>(id)?.ok_or_else(ApiErr::not_found)?;
    start_scan(&sh, t.library, false)?;
    ok()
}

#[derive(Deserialize)]
struct OwnedBody {
    owned: bool,
    /// Bulk only: these units; empty = every unit without a file (every flagged one when clearing).
    #[serde(default)]
    units: Vec<u64>,
    /// Bulk only: narrow to one season.
    season: Option<u32>,
}

async fn owned_unit(
    State(sh): State<Shared>,
    Path((id, unit)): Path<(u64, u64)>,
    Json(b): Json<OwnedBody>,
) -> ApiResult<Value> {
    let has_file = Engine::units_of(&sh, id)?
        .into_iter()
        .find(|u| u.id == unit)
        .ok_or_else(ApiErr::not_found)?
        .file
        .is_some();
    if b.owned && has_file {
        return Err(ApiErr::bad("this unit is on disk already"));
    }
    Engine::set_owned(&sh, id, &[unit], None, b.owned)?;
    ok()
}

async fn owned_bulk(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    Json(b): Json<OwnedBody>,
) -> ApiResult<Value> {
    let n = Engine::set_owned(&sh, id, &b.units, b.season, b.owned)?;
    Ok(Json(serde_json::json!({"ok": true, "changed": n})))
}

#[derive(Deserialize, Default)]
struct Units {
    #[serde(default)]
    units: Vec<u64>,
}

fn units(b: Option<Json<Units>>) -> Vec<u64> {
    b.map(|Json(u)| u.units).unwrap_or_default()
}

async fn search(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    b: Option<Json<Units>>,
) -> ApiResult<Value> {
    let e = eng(&sh)?;
    sh.db.get::<Title>(id)?.ok_or_else(ApiErr::not_found)?;
    if !sh.cfg().library.auto_search {
        return Err(ApiErr::bad("Downloads are off"));
    }
    let (sh2, u) = (sh.clone(), units(b));
    tokio::spawn(async move {
        if let Err(err) = e.search(&sh2, id, u).await {
            crate::slog!("search: {err}");
        }
    });
    ok()
}

async fn releases(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    b: Option<Json<Units>>,
) -> ApiResult<Vec<Candidate>> {
    Ok(Json(eng(&sh)?.releases(&sh, id, &units(b)).await?))
}

async fn grab(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    Json(r): Json<Release>,
) -> ApiResult<Value> {
    saved(eng(&sh)?.grab_manual(&sh, id, r).await?)
}

async fn queue(State(sh): State<Shared>) -> ApiResult<Vec<QueueItem>> {
    Ok(Json(Engine::queue_live(&sh).await?))
}

#[derive(Deserialize)]
struct RemoveQ {
    #[serde(default)]
    blocklist: bool,
    #[serde(default)]
    search: bool,
}

async fn remove_grab(
    State(sh): State<Shared>,
    Path(id): Path<u64>,
    Query(q): Query<RemoveQ>,
) -> ApiResult<Value> {
    eng(&sh)?
        .remove_grab(&sh, id, q.blocklist, q.search)
        .await?;
    ok()
}

async fn retry(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    eng(&sh)?.retry_import(&sh, id).await?;
    ok()
}

async fn pause(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    Engine::pause(&sh, id, true).await?;
    ok()
}

async fn resume(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    Engine::pause(&sh, id, false).await?;
    ok()
}

async fn stop_seeding(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    eng(&sh)?
        .stop_seeding(&sh, Some(id), AfterDownload::Stop)
        .await?;
    ok()
}

async fn remove_keep(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    eng(&sh)?
        .stop_seeding(&sh, Some(id), AfterDownload::Remove)
        .await?;
    ok()
}

/// Do `[downloads] after_download` to every imported torrent that is still seeding.
async fn apply_after(State(sh): State<Shared>) -> ApiResult<Value> {
    let mode = sh.cfg().downloads.after_download;
    let n = eng(&sh)?.stop_seeding(&sh, None, mode).await?;
    Ok(Json(serde_json::json!({ "changed": n })))
}

#[derive(Deserialize)]
struct HistoryQ {
    title: Option<u64>,
    limit: Option<usize>,
}

async fn history(
    State(sh): State<Shared>,
    Query(q): Query<HistoryQ>,
) -> ApiResult<Vec<HistoryEntry>> {
    let mut h: Vec<HistoryEntry> = sh.db.all()?;
    h.retain(|e| q.title.is_none_or(|t| e.title == t));
    h.sort_by_key(|e| std::cmp::Reverse(e.id));
    h.truncate(q.limit.unwrap_or(100));
    Ok(Json(h))
}

async fn blocklist(State(sh): State<Shared>) -> ApiResult<Vec<BlockEntry>> {
    Ok(Json(sh.db.all()?))
}

async fn unblock(State(sh): State<Shared>, Path(id): Path<u64>) -> ApiResult<Value> {
    sh.db.delete::<BlockEntry>(&[id])?;
    ok()
}

#[derive(Deserialize)]
struct Range {
    from: Option<String>,
    to: Option<String>,
}

/// Units of monitored titles dated in `[from, to]` (default: today and the next 30 days), by date.
async fn calendar(
    State(sh): State<Shared>,
    Query(r): Query<Range>,
) -> ApiResult<Vec<CalendarEntry>> {
    let today = crate::library::today();
    let from = r.from.unwrap_or_else(|| today.clone());
    let to = r.to.unwrap_or_else(|| {
        nocturne_core::calendar::Day((crate::state::now() / 86_400) as i64 + 30).iso()
    });
    let titles: Vec<Title> = sh.db.all()?;
    let mut out: Vec<CalendarEntry> = sh
        .db
        .all::<nocturne_core::server::Unit>()?
        .into_iter()
        .filter(|u| !u.owned_elsewhere)
        .filter(|u| {
            u.air_date
                .as_deref()
                .is_some_and(|d| d >= from.as_str() && d <= to.as_str())
        })
        .filter_map(|u| {
            let t = titles.iter().find(|t| t.id == u.title && t.monitored)?;
            Some(CalendarEntry {
                title: t.id,
                title_name: t.name.clone(),
                kind: t.kind,
                unit: u,
            })
        })
        .collect();
    out.sort_by(|a, b| {
        a.unit
            .air_date
            .cmp(&b.unit.air_date)
            .then(a.title_name.cmp(&b.title_name))
    });
    Ok(Json(out))
}

#[derive(Deserialize)]
struct LookupQ {
    kind: MediaKind,
    q: String,
}

async fn lookup(State(sh): State<Shared>, Query(l): Query<LookupQ>) -> ApiResult<Vec<LookupHit>> {
    if l.q.trim().is_empty() {
        return Err(ApiErr::bad("type a name to search for"));
    }
    Ok(Json(eng(&sh)?.meta.lookup(l.kind, l.q.trim()).await?))
}

async fn jobs(State(sh): State<Shared>) -> ApiResult<Vec<JobInfo>> {
    Ok(Json(eng(&sh)?.jobs(&sh)))
}

async fn run_job(State(sh): State<Shared>, Path(job): Path<Job>) -> ApiResult<Value> {
    let e = eng(&sh)?;
    tokio::spawn(async move {
        let _ = e.run_job(&sh, job).await;
    });
    ok()
}
