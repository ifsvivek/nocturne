//! Subtitles from OpenSubtitles.com for the server: the provider behind the gateway's subtitle routes (Jellyfin apps search and download from their item menu), the dashboard's key settings, and the `download_missing_subtitles` job.
//!
//! The key (and the optional username and password, which OpenSubtitles needs for downloads) are the user's own and live only in the server's secrets (the keyring): `PUT /library/subtitles` writes them, nothing returns them. Search results are kept for an hour (the provider's quota is small), the engine spaces its requests, downloads are counted per day, and every file lands in the library's data directory (`<index>/subtitles/<item>/<language>.<n>.<ext>`), never in a media folder. Only names, years, ids and season and episode numbers are sent.
use crate::api::{ApiErr, ApiResult, ok};
use crate::scan::{index_dir, is_offline};
use crate::state::{Shared, now};
use axum::Json;
use axum::extract::State;
use nocturne_arr_types::MediaKind;
use nocturne_core::online::http::Err;
use nocturne_core::online::subs::{Hit, Query};
use nocturne_core::online::{Endpoints, Engine};
use nocturne_core::server::Library;
use nocturne_gateway::policy::BoxFut;
use nocturne_gateway::remote_subs::{Provider, file_name, query_for};
use nocturne_gateway::subtitles::{parse_name, sidecars};
use nocturne_local::{Kind, LocalId, View};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, OnceLock, RwLock};
use std::time::{Duration, Instant};

type Res<T> = Result<T, String>;

/// Names in the server's secrets (the same words the app uses in its own keyring entries).
pub const KEY: &str = "opensubtitles";
pub const LOGIN: &str = "opensubtitles-login";

const CACHE_FOR: Duration = Duration::from_secs(3600);
const CACHE_MAX: usize = 200;
/// A title the provider had nothing for is not asked again for this long.
const MISS_FOR: u64 = 30 * 86400;

#[derive(Clone, Default)]
struct Creds {
    key: Option<String>,
    login: Option<(String, String)>,
}

/// The provider: one per server (`sh.ext::<Subs>()`).
pub struct Subs {
    engine: RwLock<Arc<Engine>>,
    sh: OnceLock<Shared>,
    /// `None` until read from the secrets.
    creds: Mutex<Option<Creds>>,
    cache: Mutex<HashMap<String, (Instant, Vec<Hit>)>>,
    /// Between two requests of the job.
    pause: RwLock<Duration>,
}

impl Default for Subs {
    fn default() -> Self {
        Self {
            engine: RwLock::new(Arc::new(Engine::new(
                Endpoints::default(),
                Default::default(),
            ))),
            sh: OnceLock::new(),
            creds: Mutex::new(None),
            cache: Mutex::default(),
            pause: RwLock::new(Duration::from_secs(1)),
        }
    }
}

fn read_creds(sh: &Shared) -> Creds {
    Creds {
        key: sh
            .secrets
            .get(KEY)
            .map(|k| k.trim().to_string())
            .filter(|k| !k.is_empty()),
        login: sh.secrets.get(LOGIN).and_then(|s| {
            s.split_once('\n')
                .map(|(u, p)| (u.to_string(), p.to_string()))
        }),
    }
}

fn why(e: Err) -> String {
    match e {
        Err::Auth => "OpenSubtitles refused the key or the login".into(),
        Err::Quota => "OpenSubtitles download quota is used up for today".into(),
        _ => "OpenSubtitles could not be reached".into(),
    }
}

/// `eng`, `en`, `ENG` become one code (the first of the language table's entry).
fn canon(code: &str) -> String {
    let c = code.trim().to_ascii_lowercase();
    nocturne_core::video::LANGUAGES
        .iter()
        .find(|(_, cs)| cs.contains(&c.as_str()))
        .map_or(c, |(_, cs)| cs[0].to_string())
}

impl Subs {
    /// Read the key and login from the secrets (the keyring may block) and remember the server for the daily count. Called when a module starts and after a change.
    pub async fn bind(&self, sh: &Shared) {
        let _ = self.sh.set(sh.clone());
        let sh2 = sh.clone();
        if let Ok(c) = tokio::task::spawn_blocking(move || read_creds(&sh2)).await {
            *self.creds.lock().unwrap() = Some(c);
        }
    }

    /// Where the provider is (tests point it at a loopback server); `slow` scales the engine's own spacing.
    pub fn set_endpoints(&self, ep: Endpoints, slow: f32, pause: Duration) {
        *self.engine.write().unwrap() = Arc::new(Engine::paced(ep, Default::default(), slow));
        *self.pause.write().unwrap() = pause;
    }

    fn creds(&self) -> Creds {
        self.creds.lock().unwrap().clone().unwrap_or_default()
    }

    fn engine(&self) -> Arc<Engine> {
        self.engine.read().unwrap().clone()
    }

    fn used_today(&self) -> u32 {
        let Some(sh) = self.sh.get() else { return 0 };
        let day = now() / 86400;
        match sh.db.meta("subs:day").ok().flatten() {
            Some(d) if d == day => sh.db.meta("subs:count").ok().flatten().unwrap_or(0) as u32,
            _ => 0,
        }
    }

    fn count_one(&self) {
        let Some(sh) = self.sh.get() else { return };
        let n = self.used_today() + 1;
        let _ = sh.db.set_meta("subs:day", now() / 86400);
        let _ = sh.db.set_meta("subs:count", u64::from(n));
    }

    async fn find(&self, q: &Query) -> Res<Vec<Hit>> {
        let key = self
            .creds()
            .key
            .ok_or("OpenSubtitles needs your API key (Settings, Subtitles)")?;
        let ck = format!("{q:?}");
        if let Some((at, hits)) = self.cache.lock().unwrap().get(&ck)
            && at.elapsed() < CACHE_FOR
        {
            return Ok(hits.clone());
        }
        let hits = self
            .engine()
            .find_subtitles(&key, q)
            .await
            .map_err(why)?;
        let mut c = self.cache.lock().unwrap();
        if c.len() >= CACHE_MAX {
            c.retain(|_, (at, _)| at.elapsed() < CACHE_FOR);
            if c.len() >= CACHE_MAX {
                c.clear();
            }
        }
        c.insert(ck, (Instant::now(), hits.clone()));
        Ok(hits)
    }

    async fn download(&self, h: &Hit) -> Res<Vec<u8>> {
        let c = self.creds();
        let key = c
            .key
            .ok_or("OpenSubtitles needs your API key (Settings, Subtitles)")?;
        if c.login.is_none() {
            return Err("OpenSubtitles hands out files only to a signed-in user: add your username and password (Settings, Subtitles)".into());
        }
        let (_, bytes) = self
            .engine()
            .download_subtitle(&key, c.login.as_ref(), h)
            .await
            .map_err(why)?;
        self.count_one();
        Ok(bytes)
    }
}

impl Provider for Subs {
    fn name(&self) -> &'static str {
        "OpenSubtitles"
    }
    fn can_search(&self) -> bool {
        self.creds().key.is_some()
    }
    fn search<'a>(&'a self, q: &'a Query) -> BoxFut<'a, Res<Vec<Hit>>> {
        Box::pin(self.find(q))
    }
    fn fetch<'a>(&'a self, h: &'a Hit) -> BoxFut<'a, Res<Vec<u8>>> {
        Box::pin(self.download(h))
    }
}

// ---------------------------------------------------------------- the dashboard

#[derive(Serialize)]
pub struct SubsState {
    /// A key is saved (never the key itself).
    configured: bool,
    login_configured: bool,
    auto: bool,
    languages: Vec<String>,
    per_day: u32,
    used_today: u32,
}

pub async fn state(State(sh): State<Shared>) -> ApiResult<SubsState> {
    let s = sh.ext::<Subs>();
    s.bind(&sh).await;
    let (c, cfg) = (s.creds(), sh.cfg().library);
    Ok(Json(SubsState {
        configured: c.key.is_some(),
        login_configured: c.login.is_some(),
        auto: cfg.auto_subtitles,
        languages: cfg.subtitle_languages,
        per_day: cfg.subtitles_per_day,
        used_today: s.used_today(),
    }))
}

#[derive(Deserialize, Default)]
pub struct SubsPut {
    /// Blank removes the key; absent leaves it.
    api_key: Option<String>,
    /// Blank removes the login (and the password); absent leaves it.
    username: Option<String>,
    password: Option<String>,
}

pub async fn put(State(sh): State<Shared>, Json(b): Json<SubsPut>) -> ApiResult<Value> {
    let login = match b.username.as_deref().map(str::trim) {
        None => None,
        Some("") => Some(None),
        Some(u) => {
            let p = b.password.clone().filter(|p| !p.is_empty());
            Some(Some(format!(
                "{u}\n{}",
                p.ok_or_else(|| ApiErr::bad("a password goes with the username"))?
            )))
        }
    };
    let sh2 = sh.clone();
    tokio::task::spawn_blocking(move || -> Res<()> {
        if let Some(k) = b.api_key.as_deref().map(str::trim) {
            sh2.secrets.set(KEY, (!k.is_empty()).then_some(k))?;
        }
        if let Some(l) = login {
            sh2.secrets.set(LOGIN, l.as_deref())?;
        }
        Ok(())
    })
    .await
    .map_err(|e| ApiErr::bad(e.to_string()))??;
    sh.ext::<Subs>().bind(&sh).await;
    ok()
}

/// Ask OpenSubtitles whether the key (and the login) work: the given ones, else the saved ones.
pub async fn test(State(sh): State<Shared>, b: Option<Json<SubsPut>>) -> ApiResult<Value> {
    let s = sh.ext::<Subs>();
    s.bind(&sh).await;
    let b = b.map(|b| b.0).unwrap_or_default();
    let mut c = s.creds();
    if let Some(k) = b.api_key.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        c.key = Some(k.into());
    }
    if let (Some(u), Some(p)) = (b.username.as_deref().map(str::trim), &b.password)
        && !u.is_empty()
        && !p.is_empty()
    {
        c.login = Some((u.into(), p.clone()));
    }
    let key = c
        .key
        .ok_or_else(|| ApiErr::bad("no OpenSubtitles key to test"))?;
    let e = s.engine();
    let q = Query {
        title: "Heat".into(),
        year: Some(1995),
        langs: vec!["en".into()],
        ..Default::default()
    };
    e.find_subtitles(&key, &q)
        .await
        .map_err(|e| ApiErr::bad(why(e)))?;
    if let Some((u, p)) = &c.login {
        e.subs_login(&key, u, p)
            .await
            .map_err(|_| ApiErr::bad("OpenSubtitles refused this username and password"))?;
    }
    ok()
}

// ---------------------------------------------------------------- the job

/// Titles of a library index that lack a subtitle in some of the `wanted` languages (canonical codes): `(id, view, missing languages)`. A subtitle counts from the video's own tracks, files next to it and files the server downloaded; a file whose name says no language counts for every language.
fn missing(index: &Path, wanted: &[String]) -> Res<Vec<(LocalId, View, Vec<String>)>> {
    let lib = nocturne_local::Library::open(index).map_err(|e| e.to_string())?;
    let mut out = vec![];
    for v in lib
        .items(Kind::Movie)
        .into_iter()
        .chain(lib.items(Kind::Episode))
    {
        let mut have: HashSet<String> = lib
            .probe_of(v.id)
            .into_iter()
            .flat_map(|p| &p.streams)
            .filter(|s| s.kind == "subtitle")
            .filter_map(|s| s.language.as_deref().map(canon))
            .collect();
        let mut unknown = false;
        let own = lib.subtitles(v.id);
        let names = sidecars(&v.path)
            .into_iter()
            .map(|(_, n)| n)
            .chain(own.iter().filter_map(|p| {
                parse_name("x", &format!("x.{}", p.file_name()?.to_str()?))
            }));
        for n in names {
            match n.language {
                Some(l) => {
                    have.insert(canon(&l));
                }
                None => unknown = true,
            }
        }
        let miss: Vec<String> = wanted
            .iter()
            .filter(|l| !have.contains(*l))
            .cloned()
            .collect();
        if !unknown && !miss.is_empty() {
            out.push((v.id, v, miss));
        }
    }
    Ok(out)
}

/// The `download_missing_subtitles` job. Does nothing while `[library] auto_subtitles` is off.
pub async fn download_missing(sh: &Shared) -> Res<()> {
    let subs = sh.ext::<Subs>();
    download_with(sh, &subs).await
}

async fn download_with(sh: &Shared, subs: &Subs) -> Res<()> {
    let cfg = sh.cfg().library;
    if !cfg.auto_subtitles {
        return Ok(());
    }
    subs.bind(sh).await;
    let c = subs.creds();
    if c.key.is_none() || c.login.is_none() {
        return Err("OpenSubtitles needs your API key and your username and password (Settings, Subtitles)".into());
    }
    let mut wanted: Vec<String> = vec![];
    for l in cfg.subtitle_languages.iter().map(|l| canon(l)) {
        if !l.is_empty() && !wanted.contains(&l) {
            wanted.push(l);
        }
    }
    let pause = *subs.pause.read().unwrap();
    for lib in sh.db.all::<Library>()? {
        if is_offline(sh, lib.id)
            || !lib.root.is_dir()
            || !matches!(lib.kind, MediaKind::Movie | MediaKind::Series)
        {
            continue;
        }
        let index = index_dir(sh, lib.id);
        let (i2, w2) = (index.clone(), wanted.clone());
        let todo = tokio::task::spawn_blocking(move || missing(&i2, &w2))
            .await
            .map_err(|e| e.to_string())??;
        for (id, view, langs) in todo {
            for lang in langs {
                if subs.used_today() >= cfg.subtitles_per_day {
                    return Ok(());
                }
                let mark = format!("subs:miss:{}:{}:{lang}", lib.id, id.0);
                if sh
                    .db
                    .meta(&mark)
                    .ok()
                    .flatten()
                    .is_some_and(|t| now() < t + MISS_FOR)
                {
                    continue;
                }
                let Some(q) = query_for(&view, &lang) else {
                    continue;
                };
                let cached = subs.cache.lock().unwrap().contains_key(&format!("{q:?}"));
                let hits = subs.find(&q).await?;
                if !cached {
                    tokio::time::sleep(pause).await;
                }
                // Hearing-impaired versions only when nothing else is there.
                let Some(h) = hits
                    .iter()
                    .find(|h| !h.hearing_impaired)
                    .or(hits.first())
                    .cloned()
                else {
                    let _ = sh.db.set_meta(&mark, now());
                    continue;
                };
                let bytes = match subs.download(&h).await {
                    Ok(b) => b,
                    // The quota is the provider's: stop for today.
                    Err(e) if e.contains("quota") => return Err(e),
                    Err(e) => {
                        crate::slog!("subtitles: {e}");
                        continue;
                    }
                };
                let i3 = index.clone();
                let saved = tokio::task::spawn_blocking(move || -> Res<()> {
                    let lib = nocturne_local::Library::open(&i3).map_err(|e| e.to_string())?;
                    let name = file_name(&h, &lib.subtitles(id));
                    lib.save_subtitle(id, &name, &bytes)
                        .map(|_| ())
                        .map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| e.to_string())?;
                if let Err(e) = saved {
                    crate::slog!("subtitles: not saved: {e}");
                }
                tokio::time::sleep(pause).await;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn language_codes_meet_in_one_form() {
        assert_eq!(canon("en"), "eng");
        assert_eq!(canon(" ENG "), "eng");
        assert_eq!(canon("fre"), "fra");
        assert_eq!(canon("xx"), "xx");
    }
}
