//! The desktop app as a client of NOCTURNE servers (docs/dev/SERVER_PLAN.md, API: docs/api/openapi.yaml): the list of servers the user added, the typed REST calls the app needs, and the `/api/v1/events` WebSocket with reconnect. This computer's own server is reached over its unix socket, where a same-uid peer is the local admin and needs no credential; other servers by URL with a session token or API key from the keyring. Nothing here runs unless a server is configured or the local socket exists.
//!
//! Every call goes through `bridge::spawn` (the app wraps it in `task::run`); the event stream is started from an Iced subscription only while a server is active.
use crate::gateway::{GatewaySettings, Request, Response};
use crate::server::types::{MediaKind, Release};
use crate::server::{
    Candidate, Event, MediaRequest, QueueItem, Status, Title, TitleDetail, socket_path,
};
use reqwest::{Method, StatusCode, header};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The key of this computer's server in [`ServerList::active`].
pub const LOCAL: &str = "local";
const VERSION: u32 = 1;

/// Where a server is and how to sign in to it.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    /// The unix socket: the local admin, no credential.
    Local(PathBuf),
    /// `http(s)://host:port` and the session token or API key (none before sign-in).
    Remote { url: String, token: Option<String> },
}

impl Target {
    /// This computer's server, if its socket exists.
    pub fn local() -> Option<Target> {
        socket_path().filter(|p| p.exists()).map(Target::Local)
    }

    /// [`LOCAL`] or the URL: the key in [`ServerList`] and the keyring.
    pub fn key(&self) -> &str {
        match self {
            Target::Local(_) => LOCAL,
            Target::Remote { url, .. } => url,
        }
    }

    /// The address a browser opens for the dashboard. The local server's comes from `server.toml`.
    pub fn dashboard(&self) -> String {
        match self {
            Target::Local(_) => {
                let cfg = crate::server::ServerConfig::default_path()
                    .and_then(|p| crate::server::ServerConfig::load_from(&p).ok())
                    .unwrap_or_default();
                let scheme = if cfg.http.cert_path.is_some() {
                    "https"
                } else {
                    "http"
                };
                format!("{scheme}://127.0.0.1:{}/", cfg.http.port)
            }
            Target::Remote { url, .. } => format!("{url}/"),
        }
    }
}

/// `http://host:port` without a trailing slash; a bare host gets `http://`. Anything else (a path, another scheme) is refused.
pub fn normalize_url(raw: &str) -> Result<String, String> {
    let s = raw.trim().trim_end_matches('/');
    if s.is_empty() {
        return Err("Enter the server's address.".into());
    }
    let s = if s.contains("://") {
        s.to_string()
    } else {
        format!("http://{s}")
    };
    let u = reqwest::Url::parse(&s).map_err(|_| "That is not a valid address.".to_string())?;
    if !matches!(u.scheme(), "http" | "https") || u.host_str().is_none() {
        return Err("Use an http:// or https:// address.".into());
    }
    if u.path() != "/" || u.query().is_some() {
        return Err("Enter only the server's address, without a path.".into());
    }
    Ok(u.as_str().trim_end_matches('/').to_string())
}

/// Keyring entry of a remote server's token (through `nocturne_session`, never a file).
pub fn secret_name(url: &str) -> String {
    format!("nocturne-server|{url}")
}

/// One remote server the user added. Names only: the token is in the keyring.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub url: String,
    /// Who is signed in (shown on its card); `None` for an API key.
    pub user: Option<String>,
}

/// `$XDG_CONFIG_HOME/nocturne/nocturne-servers.toml`: the servers added by URL and which one is active (`LOCAL` for this computer's). Versioned, atomic writes, no secrets.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ServerList {
    pub version: u32,
    pub active: Option<String>,
    #[serde(rename = "server")]
    pub servers: Vec<Saved>,
    /// Browse the active server's catalog through its gateway (`Some(true)`) or keep the direct connections to the servers it also has (`Some(false)`); `None` until the user chose, which is asked only when there are such duplicates.
    pub through: Option<bool>,
    /// The source profile made for the active server's catalog, and the server it belongs to.
    pub media: Option<MediaSource>,
    /// Direct sources switched off because the server's catalog has them too; switched on again when browsing through the server stops.
    pub hidden: Vec<u32>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MediaSource {
    /// [`LOCAL`] or the server's URL.
    pub server: String,
    /// The source profile's id (`sources.toml`).
    pub source: u32,
    /// The gateway address the profile uses.
    pub url: String,
}

impl ServerList {
    pub fn default_path() -> Option<PathBuf> {
        nocturne_session::paths::config_dir().map(|d| d.join("nocturne-servers.toml"))
    }

    pub fn load() -> Self {
        Self::default_path()
            .map(|p| Self::load_from(&p))
            .unwrap_or_default()
    }

    /// Whether Settings offers "Browse through the server / Keep direct connections": only while direct connections duplicate the server's catalog (`held_back`: duplicates of a catalog waiting for the choice; `hidden`: duplicates switched off while browsing through it; or the user kept the direct ones, to switch back).
    pub fn offers_choice(&self, held_back: usize) -> bool {
        held_back > 0
            || !self.hidden.is_empty()
            || (self.through == Some(false) && self.media.is_none())
    }

    pub fn save(&self) -> Result<(), String> {
        let p = Self::default_path().ok_or("no configuration folder")?;
        self.save_to(&p)
    }

    /// A missing or unreadable file is an empty list (nothing here is worth refusing to start for).
    pub fn load_from(path: &Path) -> Self {
        std::fs::read_to_string(path)
            .ok()
            .and_then(|t| toml::from_str(&t).ok())
            .unwrap_or_default()
    }

    pub fn save_to(&self, path: &Path) -> Result<(), String> {
        let mut me = self.clone();
        me.version = VERSION;
        let text = toml::to_string_pretty(&me).map_err(|e| e.to_string())?;
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text).map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    }

    /// Add or update `url` and make it active.
    pub fn add(&mut self, url: &str, user: Option<String>) {
        match self.servers.iter_mut().find(|s| s.url == url) {
            Some(s) => s.user = user,
            None => self.servers.push(Saved {
                url: url.into(),
                user,
            }),
        }
        self.active = Some(url.into());
    }

    /// Forget `key`; it stops being active.
    pub fn remove(&mut self, key: &str) {
        self.servers.retain(|s| s.url != key);
        if self.active.as_deref() == Some(key) {
            self.active = None;
        }
    }
}

/// A failed call, in the terms the pages need.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    /// 401: the token is gone or wrong; sign in again.
    Auth,
    /// 503: the module is switched off on the server.
    Off,
    /// Any other answer, with the server's `error` text.
    Status(u16, String),
    /// Not reachable.
    Net(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Auth => f.write_str("Sign in again: the server did not accept the credential."),
            Error::Off => f.write_str("This part of the server is switched off."),
            Error::Status(_, m) => f.write_str(m),
            Error::Net(m) => write!(f, "The server cannot be reached ({m})."),
        }
    }
}

/// The error of a non-success answer: `{"error": "..."}` when the server gave one.
pub fn error_of(code: u16, body: &str) -> Error {
    match code {
        401 => Error::Auth,
        503 => Error::Off,
        _ => Error::Status(
            code,
            serde_json::from_str::<serde_json::Value>(body)
                .ok()
                .and_then(|v| v["error"].as_str().map(String::from))
                .unwrap_or_else(|| format!("The server answered {code}.")),
        ),
    }
}

/// The server API generations (`api_version` in `/health` and `/status`) this app speaks. The server and the app are released apart, so either can be newer; widen this range when the app learns a new generation, and raise `API_MIN` only when it drops an old one.
pub const API_MIN: u32 = 1;
pub const API_MAX: u32 = 1;

/// Why this app cannot work with a server that speaks `api`, or `None` when it can.
pub fn api_mismatch(server_version: &str, api: u32) -> Option<String> {
    if api < API_MIN {
        Some(format!(
            "This server (version {server_version}) is too old for this app: update nocturne-server."
        ))
    } else if api > API_MAX {
        Some(format!(
            "This server (version {server_version}) is newer than this app understands: update NOCTURNE."
        ))
    } else {
        None
    }
}

/// The mismatch of a `/health` or `/status` answer as an error (no `api_version`: a server before 0.8, generation 1).
fn api_fits(v: &serde_json::Value) -> Result<(), Error> {
    let api = v["api_version"]
        .as_u64()
        .map_or(1, |a| a.min(u32::MAX as u64) as u32);
    match api_mismatch(v["version"].as_str().unwrap_or("?"), api) {
        Some(m) => Err(Error::Status(200, m)),
        None => Ok(()),
    }
}

/// Whether module `name` runs on the server.
pub fn module_on(st: &Status, name: &str) -> bool {
    st.modules.iter().any(|m| m.name == name && m.running)
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct User {
    pub name: String,
    #[serde(default)]
    pub admin: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Login {
    pub token: String,
    pub user: User,
}

/// Storage module (`/api/v1/storage/roots`). Its schema belongs to that module; only what the page shows is read, the rest is ignored.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct StorageRoot {
    pub id: u64,
    pub label: String,
    /// local, smb, nfs or agent.
    pub kind: String,
    /// library, downloads or both.
    pub role: String,
    pub path: String,
    pub url: String,
    pub available: bool,
    pub health: StorageHealth,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct StorageHealth {
    pub reachable: bool,
    pub writable: bool,
    pub mounted: bool,
    pub space: Option<Space>,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub struct Space {
    pub free: u64,
    pub total: u64,
}

/// Something done to a queued grab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QueueAct {
    Pause,
    Resume,
    /// Retry an import that was blocked.
    Retry,
    /// Remove it with its torrent and data; `true` also blocklists the release and searches again.
    Remove(bool),
}

#[derive(Deserialize)]
struct NewId {
    #[serde(default)]
    id: u64,
}

#[derive(Deserialize)]
struct Needed {
    needed: bool,
}

/// One server's REST API.
#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    base: String,
    token: Option<String>,
}

fn builder() -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(5))
        .user_agent(concat!("NOCTURNE/", env!("CARGO_PKG_VERSION")))
}

impl Client {
    /// `timeout` bounds every call; interactive searches pass a long one.
    pub fn new(t: &Target, timeout: Duration) -> Result<Client, Error> {
        let b = builder().timeout(timeout);
        let (b, base, token) = match t {
            #[cfg(unix)]
            Target::Local(sock) => (
                b.unix_socket(sock.as_path()),
                "http://localhost".into(),
                None,
            ),
            #[cfg(not(unix))]
            Target::Local(_) => return Err(Error::Net("no local socket on this platform".into())),
            Target::Remote { url, token } => (b, url.clone(), token.clone()),
        };
        let http = b.build().map_err(|e| Error::Net(e.to_string()))?;
        Ok(Client { http, base, token })
    }

    async fn call<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<T, Error> {
        let mut req = self
            .http
            .request(method, format!("{}/api/v1{path}", self.base));
        if let Some(t) = &self.token {
            req = req.bearer_auth(t);
        }
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| Error::Net(e.without_url().to_string()))?;
        let code = resp.status();
        let text = resp
            .text()
            .await
            .map_err(|e| Error::Net(e.without_url().to_string()))?;
        if !code.is_success() {
            return Err(error_of(code.as_u16(), &text));
        }
        // Routes that answer nothing useful deserialize into `()` from `null`.
        serde_json::from_str(if text.trim().is_empty() {
            "null"
        } else {
            &text
        })
        .map_err(|e| Error::Status(code.as_u16(), format!("Unexpected answer: {e}")))
    }

    async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T, Error> {
        self.call(Method::GET, path, None).await
    }

    async fn post(&self, path: &str, body: Option<serde_json::Value>) -> Result<(), Error> {
        self.call::<serde_json::Value>(Method::POST, path, body)
            .await
            .map(drop)
    }

    /// The API generation is checked before the rest is read, so a newer server's changed status gives the mismatch message instead of a parse error.
    pub async fn status(&self) -> Result<Status, Error> {
        let v: serde_json::Value = self.get("/status").await?;
        api_fits(&v)?;
        serde_json::from_value(v).map_err(|e| Error::Status(200, format!("Unexpected answer: {e}")))
    }

    /// `/health` (no sign-in): whether this app speaks the server's API generation. Before anything else is asked of a server being added.
    pub async fn check_api(&self) -> Result<(), Error> {
        api_fits(&self.get("/health").await?)
    }

    /// The server has no admin yet: the dashboard's first-run setup comes first.
    pub async fn setup_needed(&self) -> Result<bool, Error> {
        self.get::<Needed>("/setup").await.map(|n| n.needed)
    }

    pub async fn login(&self, user: &str, password: &str) -> Result<Login, Error> {
        let body = serde_json::json!({"username": user, "password": password});
        self.call(Method::POST, "/auth/login", Some(body)).await
    }

    /// Who the credential belongs to (checks an API key).
    pub async fn me(&self) -> Result<User, Error> {
        self.get("/auth/me").await
    }

    /// Revoke the session token (an API key stays valid).
    pub async fn logout(&self) -> Result<(), Error> {
        self.post("/auth/logout", None).await
    }

    pub async fn queue(&self) -> Result<Vec<QueueItem>, Error> {
        self.get("/library/queue").await
    }

    pub async fn queue_act(&self, id: u64, act: QueueAct) -> Result<(), Error> {
        match act {
            QueueAct::Pause => self.post(&format!("/library/queue/{id}/pause"), None).await,
            QueueAct::Resume => {
                self.post(&format!("/library/queue/{id}/resume"), None)
                    .await
            }
            QueueAct::Retry => self.post(&format!("/library/queue/{id}/retry"), None).await,
            QueueAct::Remove(again) => self
                .call::<serde_json::Value>(
                    Method::DELETE,
                    &format!("/library/queue/{id}?blocklist={again}&search={again}"),
                    None,
                )
                .await
                .map(drop),
        }
    }

    pub async fn titles(&self, kind: Option<MediaKind>) -> Result<Vec<Title>, Error> {
        match kind {
            Some(k) => {
                self.get(&format!("/library/titles?kind={}", kind_param(k)))
                    .await
            }
            None => self.get("/library/titles").await,
        }
    }

    pub async fn title(&self, id: u64) -> Result<TitleDetail, Error> {
        self.get(&format!("/library/titles/{id}")).await
    }

    pub async fn monitor(&self, id: u64, monitored: bool) -> Result<(), Error> {
        self.call::<serde_json::Value>(
            Method::PUT,
            &format!("/library/titles/{id}/monitor"),
            Some(serde_json::json!({"monitored": monitored})),
        )
        .await
        .map(drop)
    }

    /// Automatic search for every wanted unit; results arrive as events.
    pub async fn search(&self, id: u64) -> Result<(), Error> {
        self.post(&format!("/library/titles/{id}/search"), None)
            .await
    }

    /// Interactive search: every release with the decision on it.
    pub async fn releases(&self, id: u64) -> Result<Vec<Candidate>, Error> {
        self.call(
            Method::POST,
            &format!("/library/titles/{id}/releases"),
            None,
        )
        .await
    }

    pub async fn grab(&self, id: u64, r: &Release) -> Result<u64, Error> {
        let body = serde_json::to_value(r).map_err(|e| Error::Net(e.to_string()))?;
        self.call::<NewId>(
            Method::POST,
            &format!("/library/titles/{id}/grab"),
            Some(body),
        )
        .await
        .map(|s| s.id)
    }

    pub async fn requests(&self) -> Result<Vec<MediaRequest>, Error> {
        self.get("/requests").await
    }

    /// Ask for a title (`requests.create`). The server answers 409 when auto-approve is on and it has no library folder or quality profile of that kind.
    pub async fn request(&self, n: &crate::server::NewRequest) -> Result<u64, Error> {
        let body = serde_json::to_value(n).map_err(|e| Error::Net(e.to_string()))?;
        self.call::<NewId>(Method::POST, "/requests", Some(body))
            .await
            .map(|s| s.id)
    }

    pub async fn approve(&self, id: u64) -> Result<(), Error> {
        self.post(&format!("/requests/{id}/approve"), None).await
    }

    pub async fn cancel_request(&self, id: u64) -> Result<(), Error> {
        self.call::<serde_json::Value>(Method::DELETE, &format!("/requests/{id}"), None)
            .await
            .map(drop)
    }

    pub async fn storage(&self) -> Result<Vec<StorageRoot>, Error> {
        self.get("/storage/roots").await
    }

    /// A two-second scan of the server's network for Jellyfin and NOCTURNE servers.
    pub async fn discover(&self) -> Result<Vec<Found>, Error> {
        self.get("/discovery/servers").await
    }

    pub async fn sources(&self) -> Result<Vec<Source>, Error> {
        self.get("/sources").await
    }

    pub async fn source_check(&self, id: u64) -> Result<(), Error> {
        self.post(&format!("/sources/{id}/check"), None).await
    }

    pub async fn source_enable(&self, id: u64, on: bool) -> Result<(), Error> {
        self.call::<serde_json::Value>(
            Method::PUT,
            &format!("/sources/{id}"),
            Some(serde_json::json!({"enabled": on})),
        )
        .await
        .map(drop)
    }

    /// `[downloads]` of the server's configuration (the torrent engine's settings).
    pub async fn downloads_config(&self) -> Result<crate::server::DownloadsConfig, Error> {
        self.get::<crate::server::ServerConfig>("/config")
            .await
            .map(|c| c.downloads)
    }

    /// Switch one of the torrent engine's peer sources (`dht`, `lsd`, `upnp`); the server restarts the engine. Read, change one key, write back: the rest of the configuration is untouched.
    pub async fn set_downloads_switch(&self, key: &'static str, on: bool) -> Result<(), Error> {
        let mut v: serde_json::Value = self.get("/config").await?;
        v["downloads"][key] = on.into();
        self.call::<serde_json::Value>(Method::PUT, "/config", Some(v))
            .await
            .map(drop)
    }

    pub async fn gateway(&self) -> Result<GatewayStatus, Error> {
        self.get("/gateway/status").await
    }

    pub async fn gateway_devices(&self) -> Result<Vec<crate::gateway::TokenInfo>, Error> {
        self.get("/gateway/devices").await
    }

    /// Sign a device out or revoke an API key.
    pub async fn gateway_revoke(&self, id: &str) -> Result<(), Error> {
        self.call::<serde_json::Value>(Method::DELETE, &format!("/gateway/devices/{id}"), None)
            .await
            .map(drop)
    }

    pub async fn gateway_approve(&self, code: &str) -> Result<(), Error> {
        self.post(&format!("/gateway/quickconnect/{code}"), None)
            .await
    }

    /// A named API key for a Jellyfin client; the key is returned only here.
    pub async fn gateway_key(&self, name: &str) -> Result<String, Error> {
        #[derive(Deserialize)]
        struct K {
            key: String,
        }
        self.call::<K>(
            Method::POST,
            "/gateway/apikeys",
            Some(serde_json::json!({"name": name})),
        )
        .await
        .map(|k| k.key)
    }

    /// A gateway API key for the app on `device` (one per device: the server replaces the older one) and where the gateway listens.
    pub async fn client_key(&self, device: &str) -> Result<ClientKey, Error> {
        self.call(
            Method::POST,
            "/gateway/client-key",
            Some(serde_json::json!({"device": device})),
        )
        .await
    }

    /// The gateway part of the `[gateway]` section (the write switches and local folders of the section are the server's own business).
    pub async fn gateway_settings(&self) -> Result<GatewaySettings, Error> {
        self.get::<crate::server::ServerConfig>("/config")
            .await
            .map(|c| c.section("gateway"))
    }

    /// Write `g` into the `[gateway]` section; the server applies it (starts, stops or rebinds the gateway). Read, change, write back: the rest of the configuration is untouched.
    pub async fn set_gateway_settings(&self, g: &GatewaySettings) -> Result<(), Error> {
        let mut v: serde_json::Value = self.get("/config").await?;
        merge_gateway(&mut v, g);
        self.call::<serde_json::Value>(Method::PUT, "/config", Some(v))
            .await
            .map(drop)
    }

    /// A gateway control request answered by the server's gateway module instead of the 0.7 control socket, so Settings > Gateway drives either the same way.
    pub async fn gateway_request(&self, req: Request) -> Result<Response, Error> {
        #[derive(Deserialize)]
        struct Pw {
            password: String,
        }
        Ok(match req {
            Request::Status => Response::Status(Box::new(self.get("/gateway/status").await?)),
            Request::Tokens => Response::Tokens(self.gateway_devices().await?),
            Request::Revoke(id) => self.gateway_revoke(&id).await.map(|()| Response::Ok)?,
            Request::ApproveQuickConnect(c) => {
                self.gateway_approve(&c).await.map(|()| Response::Ok)?
            }
            Request::RegeneratePassword => Response::Password(
                self.call::<Pw>(Method::POST, "/gateway/password", None)
                    .await?
                    .password,
            ),
            Request::RevealPassword => Response::Password(
                self.call::<Pw>(Method::POST, "/gateway/password/reveal", None)
                    .await?
                    .password,
            ),
            Request::CreateApiKey(n) => Response::Key(self.gateway_key(&n).await?),
            Request::Reload => self
                .post("/gateway/restart", None)
                .await
                .map(|()| Response::Ok)?,
            Request::Stop => Response::Err(
                "The gateway runs inside the NOCTURNE server: switch it off in Settings > Gateway."
                    .into(),
            ),
        })
    }
}

/// `g` into the `gateway` table of a server configuration as JSON: each key set, an unset optional key removed (JSON null has no TOML form), the section's other keys kept.
pub fn merge_gateway(cfg: &mut serde_json::Value, g: &GatewaySettings) {
    let serde_json::Value::Object(new) = serde_json::json!(g) else {
        return;
    };
    if !cfg["gateway"].is_object() {
        cfg["gateway"] = serde_json::json!({});
    }
    if let Some(sec) = cfg["gateway"].as_object_mut() {
        for (k, v) in new {
            if v.is_null() {
                sec.remove(&k);
            } else {
                sec.insert(k, v);
            }
        }
    }
}

// ---------------------------------------------------------------- the server's catalog as a source

/// `POST /gateway/client-key`: the key (shown once; the app keeps it in the keyring like any source token) and where the gateway listens.
#[derive(Clone, Default, Deserialize)]
#[serde(default)]
pub struct ClientKey {
    pub key: String,
    /// The gateway's Jellyfin `ServerId`.
    pub server_id: String,
    pub port: u16,
    pub tls: bool,
    pub binding: crate::gateway::Binding,
    /// The Jellyfin servers the gateway merges.
    pub upstreams: Vec<Upstream>,
}

impl std::fmt::Debug for ClientKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientKey")
            .field("port", &self.port)
            .field("upstreams", &self.upstreams)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Upstream {
    pub url: String,
    pub server_id: String,
}

/// Where this app reaches the gateway of server `t`: loopback for this computer's server, the server's host with the gateway's port for another one.
pub fn gateway_url(t: &Target, k: &ClientKey) -> Option<String> {
    let scheme = if k.tls { "https" } else { "http" };
    let host = match t {
        Target::Local(_) => "127.0.0.1".to_string(),
        Target::Remote { url, .. } => reqwest::Url::parse(url).ok()?.host_str()?.to_string(),
    };
    Some(format!("{scheme}://{host}:{}", k.port))
}

/// What to say when the gateway at `url` does not answer, with what to change on the server.
pub fn unreachable_hint(local: bool, k: &ClientKey, url: &str) -> String {
    use crate::gateway::Binding;
    if !local && k.binding == Binding::Local {
        return format!(
            "The server's gateway accepts only connections from its own computer. On the server, set Settings > Gateway > Allow connections from to Local network (or Remote over HTTPS), and allow port {} in its firewall.",
            k.port
        );
    }
    format!(
        "The server's gateway at {url} cannot be reached from here. Check that the gateway is running and that port {} is open in the server's firewall.",
        k.port
    )
}

/// The same server for the duplicate rule: equal Jellyfin `ServerId`s when both are known, else the same address (scheme, host and port; case and a trailing slash do not matter).
fn same_server(a_url: &str, a_id: Option<&str>, b: &Upstream) -> bool {
    if let Some(id) = a_id.filter(|i| !i.is_empty())
        && !b.server_id.is_empty()
        && !b.server_id.contains("://")
    {
        return id == b.server_id;
    }
    let norm = |u: &str| normalize_url(u).unwrap_or_else(|_| u.trim_end_matches('/').to_string());
    norm(a_url) == norm(&b.url)
}

/// The loop rule: the direct sources (`(id, url, ServerId if known)`) that the server's gateway also merges. Browsing through the gateway next to them would show every title twice, so the gateway is added only without such duplicates or once the user chose it (and then these are hidden).
pub fn duplicates<'a, I>(direct: I, upstreams: &[Upstream]) -> Vec<crate::source::SourceId>
where
    I: IntoIterator<Item = (crate::source::SourceId, &'a str, Option<&'a str>)>,
{
    direct
        .into_iter()
        .filter(|(_, url, sid)| upstreams.iter().any(|u| same_server(url, *sid, u)))
        .map(|(id, _, _)| id)
        .collect()
}

/// The name this computer gives itself (the gateway key is named after it).
pub fn device_name() -> String {
    std::fs::read_to_string("/etc/hostname")
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .or_else(|| std::env::var("HOSTNAME").ok().filter(|s| !s.is_empty()))
        .unwrap_or_else(|| "desktop".into())
}

/// A server found on the network (`FoundServer`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Found {
    /// jellyfin or nocturne.
    pub kind: String,
    pub id: String,
    pub name: String,
    pub address: String,
}

/// A server the server connects to (`Source`): never a token. Only what the page shows is read.
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Source {
    pub id: u64,
    /// jellyfin or nocturne.
    pub kind: String,
    pub label: String,
    pub url: String,
    pub enabled: bool,
    pub user_name: String,
    pub sign_in: String,
    pub signed_in: bool,
    pub health: SourceHealth,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct SourceHealth {
    pub reachable: bool,
    pub signed_in: bool,
    pub checked: u64,
    pub error: Option<String>,
}

/// The gateway module's status, read leniently (its full shape is `gateway::Status`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct GatewayStatus {
    /// The gateway's Jellyfin `ServerId`.
    pub server_id: String,
    pub address: String,
    /// Every address clients can use (LAN addresses, a tunnel's public address); older servers send only `address`.
    pub addresses: Vec<String>,
    pub user_name: String,
    pub devices: usize,
    pub pending_codes: Vec<crate::gateway::PendingCode>,
    pub error: Option<String>,
}

/// `MediaKind` as its query value.
pub fn kind_param(k: MediaKind) -> &'static str {
    match k {
        MediaKind::Movie => "movie",
        MediaKind::Series => "series",
        MediaKind::Music => "music",
        MediaKind::Book => "book",
    }
}

/// What the event stream reports to the app.
#[derive(Clone, Debug, PartialEq)]
pub enum Feed {
    Connected,
    /// The socket dropped; a reconnect follows after the backoff.
    Disconnected,
    /// The credential was refused: the stream stopped.
    Auth,
    Event(Box<Event>),
}

/// Seconds before reconnect attempt `n` (0-based): 1, 2, 4, 8, 16, then every 30.
pub fn backoff_secs(n: u32) -> u64 {
    (1u64 << n.min(5)).min(30)
}

/// One event message; anything else (a newer server's event type) is skipped.
pub fn parse_event(text: &str) -> Option<Event> {
    serde_json::from_str(text).ok()
}

fn ws_key() -> String {
    use base64::Engine;
    let mut b = [0u8; 16];
    let _ = getrandom::fill(&mut b);
    base64::engine::general_purpose::STANDARD.encode(b)
}

type Ws = tokio_tungstenite::WebSocketStream<reqwest::Upgraded>;

/// The WebSocket handshake goes through reqwest (HTTP/1.1 upgrade), so the unix socket, TLS and proxies are those of every other call.
async fn connect(t: &Target) -> Result<Ws, Error> {
    let b = reqwest::Client::builder()
        .http1_only()
        .connect_timeout(Duration::from_secs(5))
        .user_agent(concat!("NOCTURNE/", env!("CARGO_PKG_VERSION")));
    let (b, base, token) = match t {
        #[cfg(unix)]
        Target::Local(sock) => (b.unix_socket(sock.as_path()), "http://localhost", None),
        #[cfg(not(unix))]
        Target::Local(_) => return Err(Error::Net("no local socket on this platform".into())),
        Target::Remote { url, token } => (b, url.as_str(), token.as_deref()),
    };
    let http = b.build().map_err(|e| Error::Net(e.to_string()))?;
    let mut req = http
        .get(format!("{base}/api/v1/events"))
        .header(header::CONNECTION, "Upgrade")
        .header(header::UPGRADE, "websocket")
        .header("Sec-WebSocket-Version", "13")
        .header("Sec-WebSocket-Key", ws_key());
    if let Some(t) = token {
        req = req.bearer_auth(t);
    }
    let resp = tokio::time::timeout(Duration::from_secs(10), req.send())
        .await
        .map_err(|_| Error::Net("timed out".into()))?
        .map_err(|e| Error::Net(e.without_url().to_string()))?;
    match resp.status() {
        StatusCode::SWITCHING_PROTOCOLS => {}
        s => return Err(error_of(s.as_u16(), "")),
    }
    let up = resp
        .upgrade()
        .await
        .map_err(|e| Error::Net(e.without_url().to_string()))?;
    Ok(tokio_tungstenite::WebSocketStream::from_raw_socket(
        up,
        tokio_tungstenite::tungstenite::protocol::Role::Client,
        None,
    )
    .await)
}

/// Read one connection until it drops. `false`: the app stopped listening.
async fn session(mut ws: Ws, tx: &tokio::sync::mpsc::UnboundedSender<Feed>) -> bool {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    // A ping every 30 s; the server's pong (or any message) must arrive within 75 s.
    let mut tick = tokio::time::interval(Duration::from_secs(30));
    let mut seen = tokio::time::Instant::now();
    loop {
        tokio::select! {
            _ = tick.tick() => {
                if tx.is_closed() {
                    return false;
                }
                if seen.elapsed() > Duration::from_secs(75)
                    || ws.send(Message::Ping(Vec::new().into())).await.is_err()
                {
                    return true;
                }
            }
            m = ws.next() => {
                seen = tokio::time::Instant::now();
                match m {
                    Some(Ok(Message::Text(t))) => {
                        if let Some(e) = parse_event(t.as_str())
                            && tx.send(Feed::Event(Box::new(e))).is_err()
                        {
                            return false;
                        }
                    }
                    Some(Ok(Message::Close(_))) | Some(Err(_)) | None => return true,
                    Some(Ok(_)) => {}
                }
            }
        }
    }
}

/// The event stream of `t`, reconnecting with [`backoff_secs`] until `tx`'s receiver is dropped or the credential is refused.
pub async fn events(t: Target, tx: tokio::sync::mpsc::UnboundedSender<Feed>) {
    let mut n = 0;
    loop {
        match connect(&t).await {
            Ok(ws) => {
                n = 0;
                if tx.send(Feed::Connected).is_err() || !session(ws, &tx).await {
                    return;
                }
            }
            Err(Error::Auth) => {
                let _ = tx.send(Feed::Auth);
                return;
            }
            Err(_) => {}
        }
        if tx.send(Feed::Disconnected).is_err() {
            return;
        }
        let wait = Duration::from_secs(backoff_secs(n));
        n += 1;
        tokio::select! {
            _ = tokio::time::sleep(wait) => {}
            _ = tx.closed() => return,
        }
    }
}

/// Seconds as `1 h 5 min`, `4 min`, `12 s` (a download's time left).
pub fn eta(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs} s"),
        60..=3599 => format!("{} min", secs / 60),
        _ => format!("{} h {} min", secs / 3600, secs % 3600 / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::ModuleStatus;
    use crate::source::SourceId;

    #[test]
    fn through_or_direct_is_offered_only_with_duplicates() {
        let mut l = ServerList::default();
        assert!(!l.offers_choice(0));
        l.through = Some(true);
        assert!(!l.offers_choice(0));
        assert!(l.offers_choice(2));
        l.hidden = vec![3];
        assert!(l.offers_choice(0));
        let kept = ServerList {
            through: Some(false),
            ..Default::default()
        };
        assert!(kept.offers_choice(0));
    }

    fn key(port: u16, tls: bool, binding: crate::gateway::Binding) -> ClientKey {
        ClientKey {
            key: "k".into(),
            port,
            tls,
            binding,
            ..Default::default()
        }
    }

    #[test]
    fn the_gateway_is_reached_on_loopback_here_and_on_the_server_host_elsewhere() {
        use crate::gateway::Binding;
        let k = key(8099, false, Binding::Local);
        assert_eq!(
            gateway_url(&Target::Local("/x".into()), &k).unwrap(),
            "http://127.0.0.1:8099"
        );
        let remote = |u: &str| Target::Remote {
            url: u.into(),
            token: None,
        };
        assert_eq!(
            gateway_url(
                &remote("http://nas.local:8100"),
                &key(8099, true, Binding::Remote)
            )
            .unwrap(),
            "https://nas.local:8099"
        );
        assert_eq!(
            gateway_url(&remote("http://[fd00::2]:8100"), &k).unwrap(),
            "http://[fd00::2]:8099"
        );
        assert!(unreachable_hint(false, &k, "x").contains("Local network"));
        assert!(!unreachable_hint(true, &k, "x").contains("Local network"));
        assert!(
            !format!("{k:?}").contains("\"k\""),
            "the key never shows in logs"
        );
    }

    #[test]
    fn duplicates_are_the_direct_servers_the_gateway_also_merges() {
        let ups = vec![
            Upstream {
                url: "http://jf.lan:8096".into(),
                server_id: "aaa".into(),
            },
            // A source the server could not sign in to keeps its URL as id.
            Upstream {
                url: "http://other:8096/".into(),
                server_id: "http://other:8096".into(),
            },
        ];
        let direct = [
            // Same ServerId behind another address (a name instead of an IP).
            (SourceId(1), "http://192.168.1.5:8096", Some("aaa")),
            // Same address, id unknown (not signed in this session).
            (SourceId(2), "HTTP://JF.lan:8096/", None),
            (SourceId(3), "http://other:8096", Some("ccc")),
            // Another server at the same address is not a duplicate once ids differ.
            (SourceId(4), "http://jf.lan:8096", Some("zzz")),
            (SourceId(5), "http://elsewhere:8096", None),
        ];
        assert_eq!(
            duplicates(direct, &ups),
            vec![SourceId(1), SourceId(2), SourceId(3)]
        );
        assert!(duplicates(direct, &[]).is_empty(), "no upstreams, no loop");
    }

    #[test]
    fn the_browse_choice_survives_a_save() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("s.toml");
        let mut l = ServerList::default();
        assert_eq!(l.through, None, "not chosen yet");
        l.through = Some(true);
        l.media = Some(MediaSource {
            server: LOCAL.into(),
            source: 7,
            url: "http://127.0.0.1:8099".into(),
        });
        l.hidden = vec![1, 2];
        l.save_to(&p).unwrap();
        assert_eq!(ServerList::load_from(&p), {
            l.version = VERSION;
            l
        });
    }

    #[test]
    fn gateway_settings_merge_into_the_section_and_keep_its_other_keys() {
        let mut cfg = serde_json::json!({"version": 1, "gateway": {"enabled": false, "port": 8099, "local": [{"id": 3}], "allow_server_writes": true, "trusted_proxy": "127.0.0.1"}});
        let g = GatewaySettings {
            enabled: true,
            port: 8199,
            ..Default::default()
        };
        merge_gateway(&mut cfg, &g);
        let sec = &cfg["gateway"];
        assert_eq!(
            (sec["enabled"].clone(), sec["port"].clone()),
            (true.into(), 8199.into())
        );
        assert_eq!(sec["local"][0]["id"], 3);
        assert_eq!(sec["allow_server_writes"], true);
        assert!(
            sec.get("trusted_proxy").is_none(),
            "unset is removed, never null"
        );
        assert!(
            !sec.as_object()
                .unwrap()
                .values()
                .any(serde_json::Value::is_null)
        );
        // No section yet: one is made.
        let mut bare = serde_json::json!({"version": 1});
        merge_gateway(&mut bare, &g);
        assert_eq!(bare["gateway"]["port"], 8199);
        let back: crate::server::ServerConfig = serde_json::from_value(bare).unwrap();
        assert_eq!(back.section::<GatewaySettings>("gateway"), g);
    }

    #[test]
    fn urls_are_normalized_and_bad_ones_refused() {
        assert_eq!(
            normalize_url(" nas.lan:8100/ ").unwrap(),
            "http://nas.lan:8100"
        );
        assert_eq!(
            normalize_url("https://media.example.org").unwrap(),
            "https://media.example.org"
        );
        assert!(normalize_url("").is_err());
        assert!(normalize_url("ftp://x").is_err());
        assert!(normalize_url("http://x/api").is_err());
    }

    #[test]
    fn server_list_round_trips_and_forgets_the_active_one() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("c/nocturne-servers.toml");
        assert_eq!(ServerList::load_from(&p), ServerList::default());
        let mut l = ServerList::default();
        l.add("http://a:8100", Some("ann".into()));
        l.add("http://b:8100", None);
        l.add("http://a:8100", Some("bob".into()));
        assert_eq!(l.servers.len(), 2);
        assert_eq!(l.servers[0].user.as_deref(), Some("bob"));
        assert_eq!(l.active.as_deref(), Some("http://a:8100"));
        l.save_to(&p).unwrap();
        let back = ServerList::load_from(&p);
        assert_eq!(back.version, 1);
        assert_eq!(back.servers, l.servers);
        assert!(!std::fs::read_to_string(&p).unwrap().contains("token"));
        l.remove("http://a:8100");
        assert_eq!((l.servers.len(), l.active.clone()), (1, None));
        std::fs::write(&p, "not toml [").unwrap();
        assert_eq!(ServerList::load_from(&p), ServerList::default());
    }

    #[test]
    fn errors_map_from_status_and_body() {
        assert_eq!(error_of(401, ""), Error::Auth);
        assert_eq!(error_of(503, "{}"), Error::Off);
        assert_eq!(
            error_of(409, r#"{"error":"already monitored"}"#),
            Error::Status(409, "already monitored".into())
        );
        assert_eq!(
            error_of(500, "oops"),
            Error::Status(500, "The server answered 500.".into())
        );
    }

    #[test]
    fn backoff_grows_then_caps() {
        let v: Vec<u64> = (0..8).map(backoff_secs).collect();
        assert_eq!(v, [1, 2, 4, 8, 16, 30, 30, 30]);
    }

    #[test]
    fn events_parse_and_unknown_ones_are_skipped() {
        let e = parse_event(r#"{"type":"request","data":7}"#).unwrap();
        assert_eq!(e, Event::Request(7));
        let h = parse_event(
            r#"{"type":"health","data":{"name":"downloads","enabled":true,"running":false,"error":null}}"#,
        )
        .unwrap();
        assert!(matches!(h, Event::Health(m) if m.name == "downloads" && !m.running));
        assert!(parse_event(r#"{"type":"from_the_future","data":1}"#).is_none());
        assert!(parse_event(r#"{"type":"queue","data":[]}"#).is_some());
    }

    #[test]
    fn modules_count_only_when_running() {
        let st = Status {
            version: "0.7.5".into(),
            api_version: 1,
            uptime_secs: 1,
            setup_needed: false,
            modules: vec![
                ModuleStatus {
                    name: "library".into(),
                    enabled: true,
                    running: true,
                    error: None,
                },
                ModuleStatus {
                    name: "downloads".into(),
                    enabled: true,
                    running: false,
                    error: Some("port in use".into()),
                },
            ],
            titles: 0,
            missing: 0,
            without_file: 0,
            auto_search: true,
            downloading: 0,
            down_rate: 0,
            up_rate: 0,
            jobs: vec![],
            disk: vec![],
        };
        assert!(module_on(&st, "library"));
        assert!(!module_on(&st, "downloads"));
        assert!(!module_on(&st, "storage"));
    }

    #[test]
    fn api_generations_outside_the_range_are_explained() {
        assert_eq!(api_mismatch("0.8.0", API_MIN), None);
        assert_eq!(api_mismatch("0.8.0", API_MAX), None);
        assert!(
            api_mismatch("0.1.0", API_MIN - 1)
                .unwrap()
                .contains("update nocturne-server")
        );
        assert!(
            api_mismatch("9.0.0", API_MAX + 1)
                .unwrap()
                .contains("update NOCTURNE")
        );
        // A server from before api_version existed speaks generation 1.
        let st: Status = serde_json::from_str(
            r#"{"version":"0.7.5","uptime_secs":1,"setup_needed":false,"modules":[],"titles":0,"missing":0,"downloading":0,"down_rate":0,"up_rate":0,"jobs":[]}"#,
        )
        .unwrap();
        assert_eq!(st.api_version, 1);
    }

    #[test]
    fn storage_roots_read_leniently() {
        let r: Vec<StorageRoot> = serde_json::from_str(
            r#"[{"id":1,"label":"Films","kind":"local","role":"library","path":"/m","url":"","remote":"","mount_point":"/","available":true,
                "health":{"reachable":true,"writable":true,"mounted":true,"space":{"free":5,"total":10},"error":null}}]"#,
        )
        .unwrap();
        assert_eq!(r[0].health.space, Some(Space { free: 5, total: 10 }));
        let bare: StorageRoot = serde_json::from_str(r#"{"id":2}"#).unwrap();
        assert!(bare.health.space.is_none());
    }

    #[test]
    fn sources_discovery_and_gateway_read_leniently() {
        let s: Vec<Source> = serde_json::from_str(
            r#"[{"id":3,"kind":"jellyfin","label":"Den","url":"http://den:8096","enabled":true,"user_id":"u","user_name":"ann","server_id":"x",
                "sign_in":"password","added":1,"signed_in":true,"health":{"reachable":false,"signed_in":true,"checked":9,"error":"timed out"}}]"#,
        )
        .unwrap();
        assert_eq!(s[0].health.error.as_deref(), Some("timed out"));
        let f: Vec<Found> = serde_json::from_str(
            r#"[{"kind":"nocturne","id":"a","name":"Attic","address":"http://10.0.0.5:8100"}]"#,
        )
        .unwrap();
        assert_eq!(f[0].address, "http://10.0.0.5:8100");
        let g: GatewayStatus = serde_json::from_str(
            r#"{"version":"0.7.5","address":"http://127.0.0.1:8099","user_name":"nocturne","devices":2,"pending_codes":[{"code":"123456","device":"TV"}],"error":null,"tls":false}"#,
        )
        .unwrap();
        assert_eq!((g.devices, g.pending_codes[0].code.as_str()), (2, "123456"));
        assert!(g.addresses.is_empty(), "a 0.7.5 server without the list");
        let g: GatewayStatus = serde_json::from_str(
            r#"{"address":"http://192.168.1.5:8099","addresses":["http://192.168.1.5:8099","https://a.trycloudflare.com"]}"#,
        )
        .unwrap();
        assert_eq!(g.addresses.len(), 2);
    }

    #[test]
    fn eta_reads_naturally() {
        assert_eq!(eta(12), "12 s");
        assert_eq!(eta(240), "4 min");
        assert_eq!(eta(3900), "1 h 5 min");
    }

    /// Against a tiny HTTP server on a unix socket: the local target sends no credential, a remote one sends its token, and status codes map to errors.
    #[cfg(unix)]
    #[tokio::test]
    async fn calls_go_over_the_unix_socket_and_map_errors() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let d = tempfile::tempdir().unwrap();
        let sock = d.path().join("server.sock");
        let l = tokio::net::UnixListener::bind(&sock).unwrap();
        tokio::spawn(async move {
            loop {
                let Ok((mut s, _)) = l.accept().await else {
                    return;
                };
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 4096];
                    let n = s.read(&mut buf).await.unwrap_or(0);
                    let req = String::from_utf8_lossy(&buf[..n]).to_lowercase();
                    let (code, body) = if req.contains("authorization") {
                        ("400 Bad Request", r#"{"error":"local needs no token"}"#)
                    } else if req.starts_with("get /api/v1/setup ") {
                        ("200 OK", r#"{"needed":true}"#)
                    } else if req.starts_with("get /api/v1/status ") {
                        // A newer generation whose status no longer fits this app's model.
                        (
                            "200 OK",
                            r#"{"version":"9.0.0","api_version":2,"modules":"changed"}"#,
                        )
                    } else if req.starts_with("get /api/v1/health ") {
                        ("200 OK", r#"{"ok":true,"version":"9.0.0","api_version":2}"#)
                    } else if req.starts_with("get /api/v1/requests ") {
                        ("503 Service Unavailable", r#"{"error":"module off"}"#)
                    } else {
                        ("404 Not Found", r#"{"error":"no such route"}"#)
                    };
                    let resp = format!(
                        "HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = s.write_all(resp.as_bytes()).await;
                });
            }
        });
        let c = Client::new(&Target::Local(sock), Duration::from_secs(5)).unwrap();
        assert_eq!(c.setup_needed().await, Ok(true));
        assert_eq!(c.requests().await, Err(Error::Off));
        // The API generation is checked before anything else is read: never "Unexpected answer: missing field".
        let newer = Err(Error::Status(200, api_mismatch("9.0.0", 2).unwrap()));
        assert_eq!(c.status().await, newer);
        assert_eq!(c.check_api().await, newer.map(drop));
        assert_eq!(
            c.title(9).await,
            Err(Error::Status(404, "no such route".into()))
        );
        let gone = Client::new(
            &Target::Remote {
                url: "http://127.0.0.1:9".into(),
                token: Some("t".into()),
            },
            Duration::from_secs(2),
        )
        .unwrap();
        assert!(matches!(gone.status().await, Err(Error::Net(_))));
    }
}
