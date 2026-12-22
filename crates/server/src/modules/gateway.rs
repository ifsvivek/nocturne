//! `gateway`: the Jellyfin-compatible gateway (crate `nocturne-gateway`) inside this process, on its own listener (default port 8099), over the servers of the `sources` module and the local folders of its section. Managed through `/api/v1/gateway/...` with the same requests the 0.7 control socket carried ([`nocturne_gateway::control::handle`]); there is no gateway socket in the server build.
//!
//! Its files stay where 0.7 kept them (`$XDG_DATA_HOME/nocturne/gateway/`: user, devices, id map, overlay), so phones stay signed in and ids stay stable across the move; [`migrate`] takes the 0.7 settings into the `[gateway]` section once.
use crate::api::{ApiErr, ApiResult, ok};
use crate::auth::{self, Caller};
use crate::module::{ApiRouter, BoxFut, Module, Perm};
use crate::modules::sources::{self, SourceKind};
use crate::state::Shared;
use axum::extract::{Path, State};
use axum::{Extension, Json};
use nocturne_core::gateway::{GatewaySettings, Request, Response};
use nocturne_core::source::SourceId;
use nocturne_gateway::config::Config;
use nocturne_gateway::embed::{self, Embedded};
use nocturne_gateway::policy::{Account, BoxFut as GwFut, Directory};
use nocturne_gateway::state::State as GwState;
use nocturne_gateway::state::{Secret, UpKind, UpState, Upstream};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::PathBuf;
use tokio::sync::{Mutex, watch};

const NAME: &str = "gateway";
/// Server sources get ids above every local folder id of the app (the local index directory is named by the id).
const SERVER_ID_BASE: u32 = 1_000_000;

/// A local folder source of the gateway: the app's local source id (its index lives in `$XDG_DATA_HOME/nocturne/local/<id>`) and its folders.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalSource {
    pub id: u32,
    pub label: String,
    pub roots: Vec<PathBuf>,
}

/// `[gateway]` in `server.toml`: the 0.7 gateway settings plus the write switches (docs/WRITES.md, all off by default) and the local folders.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GatewayCfg {
    #[serde(flatten)]
    pub gw: GatewaySettings,
    pub allow_server_writes: bool,
    pub sync_progress: bool,
    pub sync_watched: bool,
    pub local: Vec<LocalSource>,
    /// Experimental, unsupported and in no UI: NOCTURNE plays directly only.
    pub transcoding: bool,
    /// `[gateway.transcode]`: how the dormant transcoder works; used only with `transcoding` on.
    pub transcode: nocturne_gateway::transcode::Settings,
    /// A jellyfin-web directory for `/web`; unset: the distribution's package, then the downloaded copy, then pass-through from a Jellyfin source.
    pub web_dir: Option<PathBuf>,
}

impl GatewayCfg {
    fn config(&self, sh: &Shared) -> Config {
        Config {
            gw: self.gw.clone(),
            allow_server_writes: self.allow_server_writes,
            sync_progress: self.sync_progress,
            sync_watched: self.sync_watched,
            transcoding: self.transcoding,
            transcode: self.transcode.clone(),
            web: nocturne_gateway::web::find(self.web_dir.as_deref(), Some(&web_dir(sh))),
        }
    }
}

/// `$XDG_DATA_HOME/nocturne/gateway` in production (the 0.7 directory); `<dir>/gateway` under a test's `Paths::under`.
pub fn data_dir(sh: &Shared) -> PathBuf {
    sh.paths
        .data
        .parent()
        .unwrap_or(&sh.paths.data)
        .join("gateway")
}

/// The jellyfin-web copy `POST /gateway/web/install` downloads (`web/` and `version`).
pub fn web_dir(sh: &Shared) -> PathBuf {
    sh.paths.data.join("jellyfin-web")
}

/// The gateway's sources: the enabled Jellyfin servers of `sources` in id order, then the library manager's libraries (each with the server's own scanned index), then the local folders of the section that no library already covers.
pub fn upstreams(sh: &Shared, cfg: &GatewayCfg) -> Vec<Upstream> {
    let libs: Vec<nocturne_core::server::Library> = sh.db.all().unwrap_or_default();
    let mut out: Vec<Upstream> = sources::list(sh)
        .into_iter()
        .filter(|s| s.rec.enabled && s.rec.kind == SourceKind::Jellyfin)
        .map(|s| {
            let state = if s.token.is_some() {
                UpState::Ready
            } else {
                UpState::SignedOut
            };
            Upstream {
                id: SourceId(SERVER_ID_BASE + s.rec.id as u32),
                label: s.rec.label,
                kind: UpKind::Server {
                    url: s.rec.url,
                    user_id: s.rec.user_id,
                    source_key: s.rec.server_id,
                    token: s.token.map(|t| Secret::new(t.expose().to_string())),
                },
                state,
            }
        })
        .collect();
    out.extend(libs.iter().map(|l| Upstream {
        id: crate::scan::source_id(l.id),
        label: l.name.clone(),
        kind: UpKind::Local {
            roots: vec![l.root.clone()],
            index: Some(crate::scan::index_dir(sh, l.id)),
        },
        state: UpState::Ready,
    }));
    out.extend(cfg.local.iter().filter_map(|l| {
        let roots: Vec<PathBuf> = l
            .roots
            .iter()
            .filter(|r| !libs.iter().any(|x| r.starts_with(&x.root)))
            .cloned()
            .collect();
        (!roots.is_empty()).then(|| Upstream {
            id: SourceId(l.id),
            label: l.label.clone(),
            kind: UpKind::Local { roots, index: None },
            state: UpState::Ready,
        })
    }));
    out
}

/// Libraries were added, removed or rescanned: the running gateway takes the new list (and drops its caches).
pub async fn libraries_changed(sh: &Shared) {
    let st = sh
        .ext::<Run>()
        .0
        .lock()
        .await
        .as_ref()
        .map(|r| r.gw.st.clone());
    if let Some(st) = st {
        let cfg: GatewayCfg = sh.cfg().section(NAME);
        let _ = st.apply(cfg.config(sh), upstreams(sh, &cfg));
    }
}

// ---------------------------------------------------------------- migration from 0.7

const MIGRATED: &str = "import:gateway070";

/// Whether the one-time import of 0.7 has run (the installer removes the old gateway unit after it).
pub fn imported(sh: &Shared) -> bool {
    sh.db.meta(MIGRATED).ok().flatten().is_some()
}

/// Once, at server start: the 0.7 gateway settings (the app's `settings.toml` `[gateway]` table, its write switches, and its local folders from `sources.toml`) become the `[gateway]` section unless the server already has one, and the app's Jellyfin accounts become sources ([`sources::import_app_accounts`]). Reads the app's files and keyring only; changes nothing of them. The gateway's own files need no copy: the module uses the 0.7 directory. Blocking.
pub fn migrate(sh: &Shared) -> Result<(), String> {
    if imported(sh) && crate::cli::gateway_marker(&sh.paths.data).exists() {
        return Ok(());
    }
    let mut cfg = sh.cfg();
    if !cfg.sections.contains_key(NAME) {
        let settings = sh.paths.config.with_file_name("settings.toml");
        if settings.exists() {
            let app = nocturne_core::settings::Settings::load_from(&settings);
            let srcs = nocturne_core::profile::Sources::load_from(
                &sh.paths.config.with_file_name("sources.toml"),
            )
            .ok()
            .flatten()
            .unwrap_or_default();
            let g = GatewayCfg {
                gw: GatewaySettings::load_from(&settings),
                allow_server_writes: app.allow_server_writes,
                sync_progress: app.sync_progress,
                sync_watched: app.sync_watched,
                local: srcs
                    .profiles
                    .iter()
                    .filter(|p| p.enabled)
                    .filter_map(|p| match &p.kind {
                        nocturne_core::profile::ProfileKind::Local { roots } => Some(LocalSource {
                            id: p.id.0,
                            label: p.label.clone(),
                            roots: roots.clone(),
                        }),
                        _ => None,
                    })
                    .collect(),
                ..Default::default()
            };
            cfg.set_section(NAME, &g)?;
            sh.save_cfg(cfg)?;
        }
    }
    sources::import_app_accounts(sh);
    sh.db.set_meta(MIGRATED, 1)?;
    // `nocturne-server install` removes the 0.7 gateway unit only once this marker exists.
    let marker = crate::cli::gateway_marker(&sh.paths.data);
    std::fs::create_dir_all(&sh.paths.data)
        .and_then(|()| std::fs::write(&marker, b""))
        .map_err(|e| format!("{}: {e}", marker.display()))
}

// ---------------------------------------------------------------- module

struct Running {
    gw: Embedded,
    /// Ends the task that follows source changes.
    stop: watch::Sender<bool>,
}

/// The running gateway, in `sh.ext` so the routes reach it.
#[derive(Default)]
struct Run(Mutex<Option<Running>>);

/// The module. Its state is in `sh.ext::<Run>()`; the handle is kept for [`Module::health`], which gets no `Shared`.
#[derive(Default)]
pub struct Gateway {
    sh: std::sync::OnceLock<Shared>,
}

impl Run {
    async fn up(&self, sh: &Shared) -> Result<(), String> {
        let cfg: GatewayCfg = sh.cfg().section(NAME);
        sources::load(sh).await;
        let had_account = data_dir(sh).join("users.toml").exists();
        let gw = embed::start_with(
            data_dir(sh),
            cfg.config(sh),
            upstreams(sh, &cfg),
            Some(std::sync::Arc::new(Dir(sh.clone()))),
        )
        .await?;
        migrate_account(sh, &gw.st, had_account);
        // Jellyfin apps search and download subtitles through the server's own OpenSubtitles key.
        let subs = sh.ext::<crate::subs::Subs>();
        subs.bind(sh).await;
        gw.st
            .ext::<nocturne_gateway::remote_subs::Slot>()
            .set(Some(subs));
        *sh.ext::<StSlot>().0.lock().unwrap() = Some(gw.st.clone());
        let (tx, mut rx) = watch::channel(false);
        let (st, sh2) = (gw.st.clone(), sh.clone());
        let mut changes = sources::subscribe(sh);
        tokio::spawn(async move {
            loop {
                tokio::select! {
                    () = sh2.stopped() => return,
                    _ = rx.changed() => return,
                    r = changes.changed() => {
                        if r.is_err() { return }
                        let cfg: GatewayCfg = sh2.cfg().section(NAME);
                        let _ = st.apply(cfg.config(&sh2), upstreams(&sh2, &cfg));
                    }
                }
            }
        });
        *self.0.lock().await = Some(Running { gw, stop: tx });
        Ok(())
    }

    async fn down(&self, sh: &Shared) {
        *sh.ext::<StSlot>().0.lock().unwrap() = None;
        if let Some(r) = self.0.lock().await.take() {
            let _ = r.stop.send(true);
            r.gw.stop().await;
        }
    }

    async fn state(&self) -> Result<nocturne_gateway::state::State, ApiErr> {
        self.0
            .lock()
            .await
            .as_ref()
            .map(|r| r.gw.st.clone())
            .ok_or_else(|| ApiErr::bad("the gateway is not running"))
    }

    async fn ask(&self, req: Request) -> Result<Response, ApiErr> {
        let st = self.state().await?;
        Ok(nocturne_gateway::control::handle(&st, req).await.0)
    }
}

impl Module for Gateway {
    fn name(&self) -> &'static str {
        NAME
    }

    fn routes(&self, r: ApiRouter) -> ApiRouter {
        use Perm::{GatewayManage, MediaPlay};
        r.get("/status", GatewayManage, status)
            .post("/restart", GatewayManage, restart)
            .get("/devices", GatewayManage, devices_route)
            .delete("/devices/{id}", GatewayManage, revoke)
            // For the caller's own account; naming another user needs gateway.manage.
            .post("/quickconnect/{code}", MediaPlay, approve)
            .post("/password", GatewayManage, regenerate)
            .post("/password/reveal", GatewayManage, reveal)
            .post("/apikeys", MediaPlay, create_key)
            // A key of the caller's own account: the app then sees what that user may see.
            .post("/client-key", MediaPlay, client_key)
            .post("/web/install", GatewayManage, install_web)
    }

    fn start<'a>(&'a self, sh: &'a Shared) -> BoxFut<'a, Result<(), String>> {
        let _ = self.sh.set(sh.clone());
        Box::pin(async move { sh.ext::<Run>().up(sh).await })
    }

    fn stop<'a>(&'a self, sh: &'a Shared) -> BoxFut<'a, ()> {
        Box::pin(async move { sh.ext::<Run>().down(sh).await })
    }

    /// A changed section is applied in place (devices stay connected); the listener rebinds itself when its settings changed.
    fn reload<'a>(&'a self, sh: &'a Shared) -> BoxFut<'a, Result<(), String>> {
        Box::pin(async move {
            let cfg: GatewayCfg = sh.cfg().section(NAME);
            let run = sh.ext::<Run>();
            let st = run.0.lock().await.as_ref().map(|r| r.gw.st.clone());
            match st {
                Some(st) => st.apply(cfg.config(sh), upstreams(sh, &cfg)),
                None => run.up(sh).await,
            }
        })
    }

    fn health(&self) -> Option<String> {
        let run = self.sh.get()?.ext::<Run>();
        let g = run.0.try_lock().ok()?;
        g.as_ref()?.gw.st.status().error
    }
}

// ---------------------------------------------------------------- accounts: the server's users sign in to Jellyfin apps

/// The gateway's account of a server user: none when disabled or without `media.play`.
pub fn account_of(roles: &[auth::RoleRec], u: &auth::UserRec) -> Option<Account> {
    let (p, _) = auth::perms_of(roles, u);
    if u.disabled || !p.has(Perm::MediaPlay) || u.gw_id.is_empty() {
        return None;
    }
    let sources = (!u.access.all).then(|| {
        let mut v: Vec<SourceId> = u
            .access
            .sources
            .iter()
            .map(|s| SourceId(SERVER_ID_BASE + *s as u32))
            .collect();
        v.extend(u.access.folders.iter().map(|f| SourceId(*f)));
        v.extend(
            u.access
                .libraries
                .iter()
                .map(|l| crate::scan::source_id(*l)),
        );
        v
    });
    Some(Account {
        id: u.gw_id.clone(),
        name: u.name.clone(),
        admin: p.has(Perm::GatewayManage),
        history: p.has(Perm::MediaHistory),
        download: p.has(Perm::MediaDownload),
        control_all: p.has(Perm::GatewayRemoteControlAll),
        sources,
        max_age: u.max_age,
        allow_unrated: u.allows_unrated(),
        blocked_tags: u.blocked_tags.clone(),
        allowed_tags: u.allowed_tags.clone(),
        shared: p.has(Perm::MediaSharedHistory),
    })
}

/// The server's users as the gateway's accounts.
struct Dir(Shared);

impl Directory for Dir {
    fn verify<'a>(&'a self, name: &'a str, pw: &'a str) -> GwFut<'a, Option<Account>> {
        Box::pin(async move {
            let u = auth::verify(&self.0, name, pw).await?;
            account_of(&auth::roles(&self.0), &u)
        })
    }

    fn get(&self, id: &str) -> Option<Account> {
        // ponytail: a scan of the users table per gateway request; an index by gw_id when there are many users.
        let u = self
            .0
            .db
            .all::<auth::UserRec>()
            .ok()?
            .into_iter()
            .find(|u| u.gw_id == id)?;
        account_of(&auth::roles(&self.0), &u)
    }

    fn record(&self, kind: &str, who: &str, text: &str, ip: Option<std::net::IpAddr>) {
        crate::activity::log(
            &self.0,
            kind,
            who,
            text,
            &ip.map(|i| i.to_string()).unwrap_or_default(),
        );
    }
}

/// The running gateway's state for synchronous callers (device lists).
#[derive(Default)]
struct StSlot(std::sync::Mutex<Option<GwState>>);

fn st(sh: &Shared) -> Option<GwState> {
    sh.ext::<StSlot>().0.lock().unwrap().clone()
}

/// The running gateway's socket hub (scan progress and library changes for connected clients); `None` while the gateway module is off.
pub fn hub(sh: &Shared) -> Option<std::sync::Arc<nocturne_gateway::sessions::Hub>> {
    st(sh).map(|s| s.ext())
}

/// Store meta key set once the 0.7 account was looked at; a backup carries it so a restore does not migrate the restored `users.toml` again.
pub const LEGACY_DONE: &str = "gateway:account076";
pub const LEGACY_ROLE: &str = "Jellyfin apps (from 0.7)";

/// Once: the 0.7 gateway's one account (`nocturne`, in `users.toml`) becomes a server user with the same user id and password, so its devices stay signed in and keep their watched state. Its role keeps what it could do: play, download, keep and share history, control every session. A fresh gateway (no `users.toml` before this start) has nothing to migrate.
fn migrate_account(sh: &Shared, gw: &GwState, had_account: bool) {
    if sh.db.meta(LEGACY_DONE).ok().flatten().is_some() {
        return;
    }
    let id = gw.users.user_id();
    let users = sh.db.all::<auth::UserRec>().unwrap_or_default();
    if had_account && !users.iter().any(|u| u.gw_id == id) {
        let _ = auth::migrate(sh);
        let roles = auth::roles(sh);
        let role = match roles.iter().find(|r| r.name == LEGACY_ROLE) {
            Some(r) => r.key.clone(),
            None => {
                let mut r = auth::RoleRec {
                    id: 0,
                    key: String::new(),
                    name: LEGACY_ROLE.into(),
                    description: "The 0.7 gateway's account: Jellyfin apps with full playback, shared watched state and remote control of every session.".into(),
                    perms: crate::perm::Perms::of(&[
                        Perm::MediaPlay,
                        Perm::MediaHistory,
                        Perm::MediaSharedHistory,
                        Perm::MediaDownload,
                        Perm::GatewayRemoteControlAll,
                        Perm::ApikeysOwn,
                    ])
                    .ids(),
                    builtin: false,
                };
                if sh.db.put(&mut r).is_err() {
                    return;
                }
                r.key = format!("custom-{}", r.id);
                let _ = sh.db.put(&mut r);
                r.key
            }
        };
        let base = gw.users.name();
        let name = std::iter::once(base.clone())
            .chain((1..20).map(|n| {
                format!(
                    "{base}-gateway{}",
                    if n == 1 { String::new() } else { n.to_string() }
                )
            }))
            .find(|n| !users.iter().any(|u| u.name.eq_ignore_ascii_case(n)))
            .unwrap_or(base);
        let mut u = auth::UserRec {
            id: 0,
            name: name.clone(),
            hash: gw.users.password_hash(),
            legacy_admin: false,
            created: crate::state::now(),
            roles: vec![role],
            disabled: false,
            gw_id: id,
            access: auth::LibAccess::default(),
            max_age: None,
            allow_unrated: None,
            blocked_tags: vec![],
            allowed_tags: vec![],
            request_quota: None,
            last_login: 0,
        };
        if auth::save_user(sh, &mut u).is_err() {
            return;
        }
        crate::slog!("gateway: the 0.7 gateway account is now the server user {name}");
        crate::activity::log(
            sh,
            "user",
            "",
            format!("moved the 0.7 gateway account to the user {name}"),
            "",
        );
    }
    let _ = sh.db.set_meta(LEGACY_DONE, 1);
}

/// Every Jellyfin-app sign-in and gateway API key, with its account (empty while the gateway is off).
pub fn devices(sh: &Shared) -> Vec<nocturne_gateway::auth::TokenRec> {
    let Some(st) = st(sh) else { return vec![] };
    let legacy = st.users.user_id();
    st.tokens
        .all()
        .into_iter()
        .map(|mut t| {
            if t.user.is_empty() {
                t.user = legacy.clone();
            }
            t
        })
        .collect()
}

pub fn revoke_device(sh: &Shared, id: &str) -> bool {
    st(sh).is_some_and(|st| st.tokens.revoke(id))
}

/// Sign an account's Jellyfin apps out (`keys`: its gateway API keys too).
pub fn revoke_user_devices(sh: &Shared, gw_id: &str, keys: bool) {
    if let Some(st) = st(sh)
        && !gw_id.is_empty()
    {
        st.tokens.revoke_user(gw_id, &st.users.user_id(), keys);
    }
}

/// Stop the gateway for a restore; true if it was running.
pub async fn pause(sh: &Shared) -> bool {
    let r = sh.ext::<Run>();
    let was = r.0.lock().await.is_some();
    r.down(sh).await;
    was
}

pub async fn resume(sh: &Shared) {
    let r = sh.ext::<Run>();
    if r.0.lock().await.is_none() && sh.cfg().enabled(NAME) {
        let _ = r.up(sh).await;
    }
}

// ---------------------------------------------------------------- routes

fn module(sh: &Shared) -> std::sync::Arc<Run> {
    sh.ext::<Run>()
}

fn answer(r: Response) -> ApiResult<Value> {
    match r {
        Response::Status(s) => Ok(Json(json!(s))),
        Response::Tokens(t) => Ok(Json(json!(t))),
        Response::Password(p) => Ok(Json(json!({"password": p}))),
        Response::Key(k) => Ok(Json(json!({"key": k}))),
        Response::Ok => ok(),
        Response::Err(e) => Err(ApiErr::bad(e)),
    }
}

async fn status(State(sh): State<Shared>) -> ApiResult<Value> {
    match module(&sh).ask(Request::Status).await? {
        Response::Status(mut s) => {
            s.addresses.extend(super::tunnel::gateway_url(&sh));
            let mut v = json!(s);
            v["web"] = nocturne_gateway::web::report(&module(&sh).state().await?);
            Ok(Json(v))
        }
        r => answer(r),
    }
}

async fn restart(State(sh): State<Shared>, Extension(c): Extension<Caller>) -> ApiResult<Value> {
    let m = module(&sh);
    m.down(&sh).await;
    m.up(&sh).await?;
    crate::activity::record(&sh, "settings", &c, "restarted the gateway");
    ok()
}

async fn devices_route(State(sh): State<Shared>) -> ApiResult<Value> {
    answer(module(&sh).ask(Request::Tokens).await?)
}

async fn revoke(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    let r = answer(module(&sh).ask(Request::Revoke(id)).await?);
    if r.is_ok() {
        crate::activity::record(&sh, "device", &c, "signed out a Jellyfin app");
    }
    r
}

/// The gateway account of the caller (the local admin: the first owner).
fn caller_account(sh: &Shared, c: &Caller) -> Result<auth::UserRec, ApiErr> {
    let users = sh.db.all::<auth::UserRec>()?;
    match c.user() {
        Some(id) => users.into_iter().find(|u| u.id == id),
        None => users.into_iter().find(|u| u.owner() && !u.disabled),
    }
    .ok_or_else(|| ApiErr::conflict("run the first-run setup first"))
}

#[derive(Deserialize)]
struct ForUser {
    /// A server user id: approve for them (needs gateway.manage).
    user: Option<u64>,
}

/// Approve a Quick Connect code: the app signs in as the caller, or (with gateway.manage) as the user named.
async fn approve(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(code): Path<String>,
    axum::extract::Query(q): axum::extract::Query<ForUser>,
) -> ApiResult<Value> {
    let u = match q.user {
        Some(id) if c.has(Perm::GatewayManage) => sh
            .db
            .get::<auth::UserRec>(id)?
            .ok_or_else(ApiErr::not_found)?,
        Some(_) => {
            return Err(ApiErr::forbidden(
                "approving for someone else needs gateway.manage",
            ));
        }
        None => caller_account(&sh, &c)?,
    };
    if account_of(&auth::roles(&sh), &u).is_none() {
        return Err(ApiErr::forbidden(format!(
            "{} may not use Jellyfin apps (needs media.play and an enabled account)",
            u.name
        )));
    }
    let st = st(&sh).ok_or_else(|| ApiErr::bad("the gateway is not running"))?;
    if !st.qc.approve(&code, &u.gw_id, std::time::Instant::now()) {
        return Err(ApiErr::bad("no pending request with that code"));
    }
    crate::activity::record(
        &sh,
        "device",
        &c,
        format!("approved a Quick Connect sign-in for {}", u.name),
    );
    ok()
}

/// A new passphrase for the account moved over from 0.7 (signs its apps out). Other users change their password like any server user.
async fn regenerate(State(sh): State<Shared>, Extension(c): Extension<Caller>) -> ApiResult<Value> {
    let st = st(&sh).ok_or_else(|| ApiErr::bad("the gateway is not running"))?;
    let legacy = st.users.user_id();
    let u = sh
        .db
        .all::<auth::UserRec>()?
        .into_iter()
        .find(|u| u.gw_id == legacy)
        .ok_or_else(|| ApiErr::bad(NO_PASSWORD))?;
    let pw = nocturne_gateway::auth::generate_passphrase();
    auth::set_password(&sh, u.id, &pw).await?;
    st.tokens.revoke_user(&legacy, &legacy, false);
    crate::activity::record(
        &sh,
        "user",
        &c,
        format!("made a new password for {}", u.name),
    );
    Ok(Json(json!({"password": pw})))
}

const NO_PASSWORD: &str =
    "Jellyfin apps sign in with the server's user accounts: set passwords on the Users page";

async fn reveal() -> ApiResult<Value> {
    Err(ApiErr::bad(NO_PASSWORD))
}

/// `POST /gateway/web/install`: download the pinned jellyfin-web into the server's data dir ([`crate::jfweb`]) and serve it at `/web` unless a local copy comes first. Answers the new `web` status.
async fn install_web(State(sh): State<Shared>) -> ApiResult<Value> {
    // gateway.manage is checked by the route table.
    static BUSY: Mutex<()> = Mutex::const_new(());
    let _g = BUSY
        .try_lock()
        .map_err(|_| ApiErr::conflict("a download is already running"))?;
    crate::jfweb::install(&crate::jfweb::client(), &crate::jfweb::PIN, &web_dir(&sh))
        .await
        .map_err(ApiErr::bad)?;
    libraries_changed(&sh).await;
    let st = module(&sh).state().await?;
    Ok(Json(nocturne_gateway::web::report(&st)))
}

#[derive(Deserialize)]
struct KeyBody {
    name: String,
}

/// A gateway API key for the caller's own account (for a Jellyfin app that takes a key).
async fn create_key(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(b): Json<KeyBody>,
) -> ApiResult<Value> {
    let u = caller_account(&sh, &c)?;
    let st = st(&sh).ok_or_else(|| ApiErr::bad("the gateway is not running"))?;
    let (key, _) = st.tokens.create_api_key_for(&b.name, &u.gw_id)?;
    crate::activity::record(
        &sh,
        "device",
        &c,
        format!("created the Jellyfin API key {}", b.name.trim()),
    );
    Ok(Json(json!({"key": key})))
}

#[derive(Deserialize)]
struct ClientKeyBody {
    device: String,
}

/// The key name of an app device: `NOCTURNE app (<device>)`, the device name cut to fit the gateway's 64-character key names.
fn client_key_name(device: &str) -> Result<String, ApiErr> {
    let d = device.trim();
    if d.is_empty() || d.chars().any(char::is_control) {
        return Err(ApiErr::bad("device needs a name"));
    }
    Ok(format!(
        "NOCTURNE app ({})",
        d.chars().take(40).collect::<String>()
    ))
}

/// `POST /gateway/client-key`: a gateway API key for the desktop app on `device`, so the app browses the merged catalog through the gateway without the gateway password. Any signed-in caller (the catalog is what the server shows its users anyway). One key per device: asking again replaces the old key, whose value was never stored. Also says where the gateway listens and which servers it merges (the app's duplicate rule).
async fn client_key(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(b): Json<ClientKeyBody>,
) -> ApiResult<Value> {
    let name = client_key_name(&b.device)?;
    let st = module(&sh).state().await?;
    let u = caller_account(&sh, &c)?;
    let (key, _) = st
        .tokens
        .renew_api_key(&name, &u.gw_id)
        .map_err(ApiErr::bad)?;
    let s = st.status();
    let cfg: GatewayCfg = sh.cfg().section(NAME);
    let port = s
        .listening
        .first()
        .and_then(|a| a.parse::<std::net::SocketAddr>().ok())
        .map_or(cfg.gw.port, |a| a.port());
    let upstreams: Vec<Value> = sources::list(&sh)
        .into_iter()
        .filter(|s| s.rec.enabled && s.rec.kind == SourceKind::Jellyfin)
        .map(|s| json!({"url": s.rec.url, "server_id": s.rec.server_id}))
        .collect();
    Ok(Json(json!({
        "key": key,
        "name": name,
        "server_id": s.server_id,
        "port": port,
        "tls": s.tls,
        "binding": s.binding,
        "upstreams": upstreams,
    })))
}

#[cfg(test)]
mod tests {
    #[test]
    fn client_key_names_are_bounded_and_need_a_device() {
        assert_eq!(
            super::client_key_name(" desk ").unwrap(),
            "NOCTURNE app (desk)"
        );
        assert!(super::client_key_name(" ").is_err() && super::client_key_name("a\nb").is_err());
        assert!(
            super::client_key_name(&"x".repeat(200))
                .unwrap()
                .chars()
                .count()
                <= 64
        );
    }
}
