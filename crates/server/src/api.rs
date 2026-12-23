//! The HTTP API (docs/api/openapi.yaml): the router of the core routes and every module, the shared auth middleware, the per-module gate (503 while off), errors as `{"error": ...}`, and the events WebSocket. Every route states what it needs when it is registered ([`crate::perm::Need`]); the users, roles, devices, activity, tasks, backup, notifications and server-info routes are in [`crate::admin`].
use crate::auth::{self, Caller, TokenKind};
use crate::module::{ApiRouter, RouteInfo};
use crate::perm::{Need, Perm};
use crate::state::{Shared, now};
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::{Path, Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::{Next, from_fn_with_state};
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json, Router};
use nocturne_core::server::{Event, JobInfo, ServerConfig, Status};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

/// How a request reached the server (set per connection by `http.rs`).
#[derive(Clone, Copy, Debug)]
pub enum Peer {
    /// The unix socket, peer uid checked: the local admin.
    Unix,
    Tcp(std::net::SocketAddr),
}

/// An error answer: `{"error": msg}` with a status.
#[derive(Debug)]
pub struct ApiErr(pub StatusCode, pub String);

impl ApiErr {
    pub fn bad(m: impl Into<String>) -> Self {
        Self(StatusCode::BAD_REQUEST, m.into())
    }
    pub fn not_found() -> Self {
        Self(StatusCode::NOT_FOUND, "not found".into())
    }
    pub fn conflict(m: impl Into<String>) -> Self {
        Self(StatusCode::CONFLICT, m.into())
    }
    pub fn forbidden(m: impl Into<String>) -> Self {
        Self(StatusCode::FORBIDDEN, m.into())
    }
}

impl From<String> for ApiErr {
    fn from(m: String) -> Self {
        Self::bad(m)
    }
}

impl From<&str> for ApiErr {
    fn from(m: &str) -> Self {
        Self::bad(m)
    }
}

impl IntoResponse for ApiErr {
    fn into_response(self) -> Response {
        (self.0, Json(json!({ "error": self.1 }))).into_response()
    }
}

pub type ApiResult<T> = Result<Json<T>, ApiErr>;

pub fn ok() -> ApiResult<Value> {
    Ok(Json(json!({ "ok": true })))
}

pub fn saved(id: u64) -> ApiResult<Value> {
    Ok(Json(json!({ "id": id })))
}

/// The routes registered as [`Need::Public`]: `(method, path pattern)`.
#[derive(Clone, Default)]
struct Publics(Arc<Vec<(String, Vec<String>)>>);

impl Publics {
    fn of(routes: &[RouteInfo]) -> Self {
        Self(Arc::new(
            routes
                .iter()
                .filter(|r| r.2 == Need::Public)
                .map(|r| {
                    (
                        r.0.to_ascii_uppercase(),
                        r.1.split('/').map(String::from).collect(),
                    )
                })
                .collect(),
        ))
    }

    /// Matches like the router: same segments, `{x}` stands for one non-empty segment.
    fn matches(&self, m: &Method, path: &str) -> bool {
        let segs: Vec<&str> = path.split('/').collect();
        self.0.iter().any(|(pm, pat)| {
            pm == m.as_str()
                && pat.len() == segs.len()
                && pat.iter().zip(&segs).all(|(p, s)| {
                    if p.starts_with('{') {
                        !s.is_empty()
                    } else {
                        p == s
                    }
                })
        })
    }
}

fn presented(req: &Request) -> Option<String> {
    let h = req.headers();
    if let Some(v) = h.get(header::AUTHORIZATION).and_then(|v| v.to_str().ok())
        && let Some(t) = v.strip_prefix("Bearer ")
    {
        return Some(t.trim().to_string());
    }
    if let Some(v) = h.get("x-api-key").and_then(|v| v.to_str().ok()) {
        return Some(v.trim().to_string());
    }
    // Browsers cannot set headers on a WebSocket.
    if req.uri().path() == "/api/v1/events" {
        return req
            .uri()
            .query()?
            .split('&')
            .find_map(|kv| kv.strip_prefix("token=").map(String::from));
    }
    None
}

/// Every `/api/` path needs a credential except the public routes; the caller goes into the request. The permission check is per route ([`crate::module::ApiRouter`]).
async fn auth_mw(
    State((sh, publics)): State<(Shared, Publics)>,
    mut req: Request,
    next: Next,
) -> Response {
    let path = req.uri().path();
    if !path.starts_with("/api/") || publics.matches(req.method(), path) {
        return next.run(req).await;
    }
    let caller = match req.extensions().get::<Peer>() {
        Some(Peer::Unix) => Some(Caller::Local),
        _ => presented(&req).and_then(|t| auth::lookup(&sh, &t)),
    };
    match caller {
        Some(c) => {
            req.extensions_mut().insert(c);
            next.run(req).await
        }
        None => ApiErr(
            StatusCode::UNAUTHORIZED,
            "sign in or send an API key".into(),
        )
        .into_response(),
    }
}

async fn gate(
    State((sh, name)): State<(Shared, &'static str)>,
    req: Request,
    next: Next,
) -> Response {
    if sh.modules().running(name) {
        next.run(req).await
    } else {
        ApiErr(
            StatusCode::SERVICE_UNAVAILABLE,
            format!("the {name} module is off"),
        )
        .into_response()
    }
}

/// The whole app and the list of registered `(method, path, need)`.
pub fn build(sh: &Shared) -> (Router, Vec<RouteInfo>) {
    let core = crate::admin::routes(routes(ApiRouter::new("/api/v1")));
    let mut router = core.router;
    let mut list = core.routes;
    for m in sh.modules().all() {
        let name = m.name();
        let r = m.routes(ApiRouter::new(&format!("/api/v1/{name}")));
        router = router.merge(r.router.layer(from_fn_with_state((sh.clone(), name), gate)));
        list.extend(r.routes);
    }
    let router = router
        .fallback(crate::web::serve)
        .layer(from_fn_with_state(
            (sh.clone(), Publics::of(&list)),
            auth_mw,
        ))
        .with_state(sh.clone());
    (router, list)
}

fn routes(r: ApiRouter) -> ApiRouter {
    use Need::{Public, SignedIn};
    r.get("/health", Public, health)
        .get("/status", SignedIn, status)
        .get("/config", Perm::ServerSettings, get_config)
        .put("/config", Perm::ServerSettings, put_config)
        .get("/setup", Public, setup_needed)
        .post("/setup", Public, setup)
        .post("/auth/login", Public, login)
        .post("/auth/logout", SignedIn, logout)
        .get("/auth/me", SignedIn, me)
        .put("/auth/password", SignedIn, password)
        .get("/auth/sessions", SignedIn, sessions)
        .delete("/auth/sessions/{id}", SignedIn, revoke_session)
        .get("/apikeys", Perm::ApikeysOwn, apikeys)
        .post("/apikeys", Perm::ApikeysOwn, create_apikey)
        .delete("/apikeys/{id}", Perm::ApikeysOwn, revoke_apikey)
        .get("/events", SignedIn, events)
        .get("/logs", Perm::LogsView, logs)
}

/// Liveness, plus what a client needs before signing in: the server version and its API generation.
async fn health() -> Json<Value> {
    Json(json!({ "ok": true, "version": crate::VERSION, "api_version": crate::API_VERSION }))
}

/// Job state is kept by the library module; it fills this slot.
#[derive(Default)]
pub struct JobSlot(pub std::sync::Mutex<Vec<JobInfo>>);

/// Counters a module may fill for `/status` (the library module does).
#[derive(Default)]
pub struct Counters(pub std::sync::Mutex<(usize, usize, usize, u64, u64, usize)>);

/// The overview. Folders (disk) and jobs only for callers who may change settings or run tasks.
async fn status(State(sh): State<Shared>, Extension(c): Extension<Caller>) -> Json<Status> {
    let (titles, missing, downloading, down_rate, up_rate, without_file) =
        *sh.ext::<Counters>().0.lock().unwrap();
    Json(Status {
        version: crate::VERSION.into(),
        api_version: crate::API_VERSION,
        uptime_secs: now().saturating_sub(sh.started),
        setup_needed: auth::setup_needed(&sh),
        modules: sh.modules().status(&sh),
        titles,
        missing,
        without_file,
        auto_search: sh.cfg().library.auto_search,
        downloading,
        down_rate,
        up_rate,
        jobs: if c.has(Perm::TasksRun) {
            sh.ext::<JobSlot>().0.lock().unwrap().clone()
        } else {
            vec![]
        },
        disk: if c.has(Perm::ServerSettings) {
            disks(&disk_paths(&sh))
        } else {
            vec![]
        },
    })
}

#[derive(Deserialize)]
struct LogsQ {
    lines: Option<usize>,
}

/// The newest server log lines (redacted when written), oldest first.
async fn logs(axum::extract::Query(q): axum::extract::Query<LogsQ>) -> ApiResult<Vec<Value>> {
    Ok(Json(
        crate::log::recent(q.lines.unwrap_or(200).min(crate::log::KEEP))
            .into_iter()
            .map(|(at, line)| json!({"at": at, "line": line}))
            .collect(),
    ))
}

/// More folders whose file systems `/status` reports (the storage module adds its mounts here).
#[derive(Default)]
pub struct DiskPaths(pub std::sync::Mutex<Vec<std::path::PathBuf>>);

/// Total and free bytes per file system of `paths` (one entry per file system, the first path naming it).
pub fn disks(paths: &[std::path::PathBuf]) -> Vec<nocturne_core::server::Disk> {
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for p in paths {
        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let Ok(c) = std::ffi::CString::new(p.as_os_str().as_bytes()) else {
                continue;
            };
            // SAFETY: statvfs fills the struct we own from a NUL-terminated path.
            let mut s: libc::statvfs = unsafe { std::mem::zeroed() };
            if unsafe { libc::statvfs(c.as_ptr(), &mut s) } != 0 || !seen.insert(s.f_fsid) {
                continue;
            }
            let unit = s.f_frsize as u64;
            out.push(nocturne_core::server::Disk {
                path: p.clone(),
                total: s.f_blocks as u64 * unit,
                free: s.f_bavail as u64 * unit,
            });
        }
    }
    out
}

pub fn disk_paths(sh: &Shared) -> Vec<std::path::PathBuf> {
    let mut v = vec![sh.paths.data.clone()];
    if let Some(d) = sh.cfg().downloads.dir_or_default() {
        v.push(d);
    }
    v.extend(
        sh.db
            .all::<nocturne_core::server::Library>()
            .unwrap_or_default()
            .into_iter()
            .map(|l| l.root),
    );
    v.extend(sh.ext::<DiskPaths>().0.lock().unwrap().iter().cloned());
    v
}

async fn get_config(State(sh): State<Shared>) -> Json<ServerConfig> {
    Json(sh.cfg())
}

/// The parts of the configuration that decide how the server, the gateway and the tunnel are reached: changing them needs `server.network`.
fn network_part(c: &ServerConfig) -> Value {
    let sec = |s: &str| {
        c.sections
            .get(s)
            .and_then(|v| serde_json::to_value(v).ok())
            .unwrap_or(Value::Null)
    };
    let gw = sec("gateway");
    let pick = |v: &Value, keys: &[&str]| -> Value {
        keys.iter()
            .map(|k| (k.to_string(), v[*k].clone()))
            .collect()
    };
    json!({
        "http": serde_json::to_value(&c.http).unwrap_or(Value::Null),
        "tunnel": sec("tunnel"),
        "gateway": pick(&gw, &["binding", "port", "cert_path", "key_path", "announce", "trusted_proxy", "enabled"]),
    })
}

async fn put_config(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(patch): Json<Value>,
) -> ApiResult<ServerConfig> {
    if !patch.is_object() {
        return Err(ApiErr::bad("the configuration must be a JSON object"));
    }
    // A merge: sections and keys the body leaves out keep their values (`{}` used to reset everything and stop every module); `null` removes a key.
    let mut merged = serde_json::to_value(sh.cfg()).map_err(|e| ApiErr::bad(e.to_string()))?;
    merge_json(&mut merged, patch);
    let new: ServerConfig =
        serde_json::from_value(merged).map_err(|e| ApiErr::bad(e.to_string()))?;
    // Programs the server runs: a session token (stolen through a tunnel, say) must not turn into a shell on this machine.
    let program = |c: &ServerConfig, sec: &str, key: &str| {
        c.sections.get(sec).and_then(|t| t.get(key)).cloned()
    };
    let cur = sh.cfg();
    for (sec, key) in [("tunnel", "cloudflared"), ("storage", "gio")] {
        if c != Caller::Local && program(&cur, sec, key) != program(&new, sec, key) {
            return Err(ApiErr::forbidden(format!(
                "{sec}.{key} names a program the server runs: change it in server.toml or with `nocturne-server config set` on the server"
            )));
        }
    }
    if !c.has(Perm::ServerNetwork) && network_part(&cur) != network_part(&new) {
        return Err(ApiErr::forbidden(
            "changing addresses, ports or the tunnel needs the permission server.network",
        ));
    }
    sh.save_cfg(new)?;
    sh.modules().apply(&sh).await;
    crate::activity::record(&sh, "settings", &c, "changed the server settings");
    Ok(Json(sh.cfg()))
}

fn merge_json(base: &mut Value, patch: Value) {
    match (base, patch) {
        (Value::Object(b), Value::Object(p)) => {
            for (k, v) in p {
                if v.is_null() {
                    b.remove(&k);
                } else {
                    merge_json(b.entry(k).or_insert(Value::Null), v);
                }
            }
        }
        (b, p) => *b = p,
    }
}

async fn setup_needed(State(sh): State<Shared>) -> Json<Value> {
    Json(json!({ "needed": auth::setup_needed(&sh) }))
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
    /// First-run setup over TCP: the code from `<data>/setup-code`.
    #[serde(default)]
    code: Option<String>,
}

/// A user as the API shows it.
#[derive(Serialize)]
pub struct UserDto {
    pub id: u64,
    pub name: String,
    /// Kept for 0.7 clients: may manage users.
    pub admin: bool,
    pub owner: bool,
    pub created: u64,
    pub local: bool,
    pub roles: Vec<String>,
    pub permissions: Vec<String>,
}

pub fn user_dto(sh: &Shared, u: &auth::UserRec) -> UserDto {
    let (p, owner) = auth::perms_of(&auth::roles(sh), u);
    UserDto {
        id: u.id,
        name: u.name.clone(),
        admin: p.has(Perm::UsersManage),
        owner,
        created: u.created,
        local: false,
        roles: u.roles(),
        permissions: p.ids(),
    }
}

pub fn login_result(sh: &Shared, u: &auth::UserRec, client: &str) -> ApiResult<Value> {
    let (token, _) = auth::mint(sh, u.id, TokenKind::Session, client)?;
    if let Ok(Some(mut cur)) = sh.db.get::<auth::UserRec>(u.id) {
        cur.last_login = now();
        let _ = auth::save_user(sh, &mut cur);
    }
    Ok(Json(json!({ "token": token, "user": user_dto(sh, u) })))
}

pub fn client_name(h: &HeaderMap) -> String {
    h.get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("unknown")
        .to_string()
}

/// One setup at a time, so two racing first-run requests cannot both create an admin.
pub static SETUP: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Setup over TCP needs the code of `<data>/setup-code`: whoever reaches the port first (a LAN peer, a visitor of a tunnel address, another local user, a web page through DNS rebinding) must not become the admin. The unix-socket local admin needs none.
async fn setup(
    State(sh): State<Shared>,
    peer: Option<Extension<Peer>>,
    h: HeaderMap,
    Json(c): Json<Credentials>,
) -> ApiResult<Value> {
    let _one = SETUP.lock().await;
    if !auth::setup_needed(&sh) {
        return Err(ApiErr::conflict("setup is already done"));
    }
    setup_allowed(&sh, peer.map(|p| p.0), c.code.as_deref())?;
    auth::migrate(&sh)?;
    let u = auth::create_user(
        &sh,
        &c.username,
        &c.password,
        vec![crate::perm::OWNER.into()],
    )
    .await?;
    let _ = std::fs::remove_file(auth::setup_code_path(&sh.paths));
    crate::activity::log(&sh, "user", &u.name, "set up the server (Owner)", "");
    login_result(&sh, &u, &client_name(&h))
}

/// First-run setup and restore on a fresh server: the unix socket, or the setup code over TCP.
pub fn setup_allowed(sh: &Shared, peer: Option<Peer>, code: Option<&str>) -> Result<(), ApiErr> {
    if matches!(peer, Some(Peer::Unix)) || auth::setup_code_ok(&sh.paths, code) {
        Ok(())
    } else {
        Err(ApiErr::forbidden(
            "the setup code is missing or wrong: open the link `nocturne-server open` prints on the server, or run `nocturne-server user add <name>` there",
        ))
    }
}

/// The client's address: the peer, or the last `X-Forwarded-For` entry when the peer is the configured `trusted_proxy` (cloudflared or a reverse proxy on loopback).
pub fn client_ip(sh: &Shared, peer: Option<Peer>, h: &HeaderMap) -> std::net::IpAddr {
    use nocturne_core::gateway::normalize;
    let peer = match peer {
        Some(Peer::Tcp(a)) => normalize(a.ip()),
        _ => std::net::Ipv4Addr::LOCALHOST.into(),
    };
    if sh.cfg().http.trusted_proxy.map(normalize) == Some(peer)
        && let Some(ip) = h
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .and_then(|s| s.trim().parse().ok())
    {
        return normalize(ip);
    }
    peer
}

/// Failed sign-ins: 5 per 10 minutes per (address, name), then back-off, plus a global ceiling (the gateway's limiter). Each attempt is counted before Argon2 runs, so parallel guesses cannot outrun it.
#[derive(Default)]
pub struct Logins(pub nocturne_gateway::limits::LoginLimiter);

pub fn too_many(wait: std::time::Duration) -> Response {
    let mut r = ApiErr(
        StatusCode::TOO_MANY_REQUESTS,
        "too many failed sign-ins; try again later".into(),
    )
    .into_response();
    if let Ok(v) = wait.as_secs().max(1).to_string().parse() {
        r.headers_mut().insert(header::RETRY_AFTER, v);
    }
    r
}

async fn login(
    State(sh): State<Shared>,
    peer: Option<Extension<Peer>>,
    h: HeaderMap,
    Json(c): Json<Credentials>,
) -> Response {
    let ip = client_ip(&sh, peer.map(|p| p.0), &h);
    let limiter = sh.ext::<Logins>();
    if let Err(wait) = limiter.0.begin(ip, &c.username, std::time::Instant::now()) {
        return too_many(wait);
    }
    match auth::verify(&sh, &c.username, &c.password).await {
        Some(u) => {
            limiter.0.succeeded(ip, &c.username);
            crate::activity::log(
                &sh,
                "signin",
                &u.name,
                "signed in to the dashboard or API",
                &ip.to_string(),
            );
            login_result(&sh, &u, &client_name(&h)).into_response()
        }
        None => {
            crate::activity::log(
                &sh,
                "signin_failed",
                c.username
                    .trim()
                    .chars()
                    .take(64)
                    .collect::<String>()
                    .as_str(),
                "failed sign-in to the dashboard or API",
                &ip.to_string(),
            );
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            ApiErr(
                StatusCode::UNAUTHORIZED,
                "wrong user name or password".into(),
            )
            .into_response()
        }
    }
}

async fn logout(State(sh): State<Shared>, Extension(c): Extension<Caller>) -> ApiResult<Value> {
    if let Caller::User {
        token,
        kind: TokenKind::Session,
        user,
        ..
    } = c
    {
        auth::revoke(&sh, TokenKind::Session, token, Some(user))?;
    }
    ok()
}

async fn me(State(sh): State<Shared>, Extension(c): Extension<Caller>) -> ApiResult<UserDto> {
    Ok(Json(match c {
        Caller::Local => UserDto {
            id: 0,
            name: "local".into(),
            admin: true,
            owner: true,
            created: sh.started,
            local: true,
            roles: vec![crate::perm::OWNER.into()],
            permissions: crate::perm::Perms::all().ids(),
        },
        Caller::User { user, .. } => {
            let u = sh
                .db
                .get::<auth::UserRec>(user)?
                .ok_or_else(ApiErr::not_found)?;
            user_dto(&sh, &u)
        }
    }))
}

#[derive(Deserialize)]
struct PasswordChange {
    #[serde(default)]
    current: String,
    new: String,
    /// The local admin resets a user's password by name (CLI `user password`).
    #[serde(default)]
    user: Option<String>,
}

/// The caller's own password (needs the current one), or any user's by name for the local admin. Signs out that user's other sessions and their Jellyfin apps.
async fn password(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(p): Json<PasswordChange>,
) -> ApiResult<Value> {
    let (id, keep) = match (&c, &p.user) {
        (Caller::Local, Some(name)) => (
            sh.db
                .all::<auth::UserRec>()?
                .into_iter()
                .find(|u| u.name.eq_ignore_ascii_case(name))
                .ok_or_else(ApiErr::not_found)?
                .id,
            0,
        ),
        (
            Caller::User {
                user, name, token, ..
            },
            _,
        ) => {
            if auth::verify(&sh, name, &p.current).await.is_none() {
                return Err(ApiErr::forbidden("the current password is wrong"));
            }
            (*user, *token)
        }
        (Caller::Local, None) => return Err(ApiErr::bad("name the user")),
    };
    auth::set_password(&sh, id, &p.new).await?;
    signed_out_everywhere(&sh, id, keep)?;
    crate::activity::record(&sh, "user", &c, "changed a password");
    ok()
}

/// End a user's sessions (but `keep`) and their gateway devices; API keys stay.
pub fn signed_out_everywhere(sh: &Shared, user: u64, keep: u64) -> Result<(), ApiErr> {
    let ids: Vec<u64> = auth::list(sh, TokenKind::Session, Some(user))?
        .iter()
        .map(|t| t.id)
        .filter(|id| *id != keep)
        .collect();
    sh.db.delete::<auth::TokenRec>(&ids)?;
    if let Ok(Some(u)) = sh.db.get::<auth::UserRec>(user) {
        crate::modules::gateway::revoke_user_devices(sh, &u.gw_id, false);
    }
    Ok(())
}

#[derive(Serialize)]
struct SessionDto {
    id: String,
    created: u64,
    last_used: u64,
    client: String,
    current: bool,
}

/// The caller's own sessions.
async fn sessions(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
) -> ApiResult<Vec<SessionDto>> {
    let Caller::User { user, token, .. } = c else {
        return Ok(Json(vec![]));
    };
    Ok(Json(
        auth::list(&sh, TokenKind::Session, Some(user))?
            .into_iter()
            .map(|t| SessionDto {
                id: t.id.to_string(),
                created: t.created,
                last_used: t.last_used,
                client: t.name,
                current: t.id == token,
            })
            .collect(),
    ))
}

/// Revoke one of the caller's own tokens (the local admin: anyone's).
fn revoke_kind(sh: &Shared, c: &Caller, kind: TokenKind, id: &str) -> ApiResult<Value> {
    let id: u64 = id.parse().map_err(|_| ApiErr::not_found())?;
    if auth::revoke(sh, kind, id, c.user())? {
        crate::activity::record(
            sh,
            "device",
            c,
            if kind == TokenKind::Session {
                "signed out a session"
            } else {
                "revoked an API key"
            },
        );
        ok()
    } else {
        Err(ApiErr::not_found())
    }
}

async fn revoke_session(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    revoke_kind(&sh, &c, TokenKind::Session, &id)
}

async fn revoke_apikey(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    revoke_kind(&sh, &c, TokenKind::ApiKey, &id)
}

/// The caller's own API keys (the local admin: every key).
async fn apikeys(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
) -> ApiResult<Vec<Value>> {
    Ok(Json(
        auth::list(&sh, TokenKind::ApiKey, c.user())?
            .into_iter()
            .map(|t| json!({"id": t.id.to_string(), "name": t.name, "created": t.created, "last_used": t.last_used}))
            .collect(),
    ))
}

#[derive(Deserialize)]
struct KeyName {
    name: String,
}

async fn create_apikey(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    Json(k): Json<KeyName>,
) -> ApiResult<Value> {
    if k.name.trim().is_empty() {
        return Err(ApiErr::bad("give the key a name"));
    }
    // The local admin's keys belong to the first owner.
    let user = match c.user() {
        Some(u) => u,
        None => {
            sh.db
                .all::<auth::UserRec>()?
                .into_iter()
                .find(|u| u.owner())
                .ok_or_else(|| ApiErr::conflict("run the first-run setup first"))?
                .id
        }
    };
    let (key, r) = auth::mint(&sh, user, TokenKind::ApiKey, k.name.trim())?;
    crate::activity::record(&sh, "device", &c, format!("created the API key {}", r.name));
    Ok(Json(
        json!({"id": r.id.to_string(), "name": r.name, "key": key}),
    ))
}

async fn events(
    State(sh): State<Shared>,
    Extension(c): Extension<Caller>,
    ws: WebSocketUpgrade,
) -> Response {
    ws.on_upgrade(move |s| pump(sh, c, s))
}

/// Whether a caller may see an event (the same permissions as the routes that show the same data).
fn may_see(c: &Caller, e: &Event) -> bool {
    match e {
        Event::Queue(_) | Event::History(_) => c.has(Perm::DownloadsView),
        Event::Title(_) => c.has(Perm::LibraryManage),
        Event::Job(_) => c.has(Perm::TasksRun),
        Event::Request(_) => c.has(Perm::RequestsCreate),
        Event::Health(_) => true,
        Event::Module(m) => match m.module.as_str() {
            "gateway" => c.has(Perm::GatewayManage),
            "storage" => c.has(Perm::StorageManage),
            "sources" | "discovery" => c.has(Perm::SourcesManage),
            "tunnel" => c.has(Perm::ServerNetwork),
            "downloads" => c.has(Perm::DownloadsView),
            _ => c.has(Perm::ServerSettings),
        },
    }
}

async fn pump(sh: Shared, c: Caller, mut s: WebSocket) {
    let mut rx = sh.subscribe();
    loop {
        tokio::select! {
            () = sh.stopped() => break,
            e = rx.recv() => match e {
                Ok(e) => {
                    if !may_see(&c, &e) { continue }
                    let Ok(t) = serde_json::to_string(&e) else { continue };
                    if s.send(Message::Text(t.into())).await.is_err() {
                        break;
                    }
                }
                // A slow client skips what it missed; the next queue event carries the full state.
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => {}
                Err(_) => break,
            },
            m = s.recv() => match m {
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                _ => {}
            },
        }
    }
}
