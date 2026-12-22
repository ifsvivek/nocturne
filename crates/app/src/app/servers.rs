//! NOCTURNE servers in the app (docs/dev/SERVER_PLAN.md): Settings > NOCTURNE Servers lists this computer's server (found by its unix socket) and the servers added by URL, signs in to them, picks the active one and drives the local service through `nocturne-server install|start|stop`. The active server's event stream feeds the module pages (`server_pages.rs`). The wire and the server list are `nocturne_core::server_client`; tokens are only in the keyring. Nothing runs while no server is configured and no local socket exists.
use super::App;
use super::message::Message;
use crate::style;
use crate::task::run;
use crate::theme as t;
use crate::widget::{action_button, chip};
use iced::widget::{Column, Id, column, container, operation, row, text, text_input};
use iced::{Alignment, Element, Length, Subscription, Task};
use nocturne_core::gateway::TokenInfo;
use nocturne_core::profile::ProfileKind;
use nocturne_core::server::types::{MediaKind, Release};
use nocturne_core::server::{
    Candidate, DownloadsConfig, Event, MediaRequest, QueueItem, Status, Title,
};
use nocturne_core::server_client::{
    self as sc, Client, Error, Feed, Found, GatewayStatus, LOCAL, QueueAct, ServerList, Source,
    StorageRoot, Target,
};
use nocturne_core::source::SourceId;
use nocturne_jellyfin_user::{Session, UserClient};
use std::collections::HashMap;
use std::time::Duration;

type El<'a> = Element<'a, Message>;
/// An interactive search's answer.
pub(super) type ReleaseList = Result<Vec<Candidate>, String>;

const BINARY: &str = "nocturne-server";
/// Interactive searches ask every indexer: give them time.
const SLOW: Duration = Duration::from_secs(120);
const QUICK: Duration = Duration::from_secs(15);
/// The add card's address field.
const URL_ID: &str = "ns-url";

/// A module page of the active server.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Downloads,
    Library,
    Requests,
    Storage,
    Sources,
    Gateway,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Downloads,
        Tab::Library,
        Tab::Requests,
        Tab::Storage,
        Tab::Sources,
        Tab::Gateway,
    ];

    /// The module the page needs.
    pub fn module(self) -> &'static str {
        match self {
            Tab::Downloads => "downloads",
            Tab::Library => "library",
            Tab::Requests => "requests",
            Tab::Storage => "storage",
            Tab::Sources => "sources",
            Tab::Gateway => "gateway",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Tab::Downloads => "Downloads",
            Tab::Library => "Library",
            Tab::Requests => "Requests",
            Tab::Storage => "Storage",
            Tab::Sources => "Sources",
            Tab::Gateway => "Gateway",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Msg {
    /// Ask every known server for its status.
    Refresh,
    Probed(String, Result<Box<Status>, String>),
    // The add-a-server card.
    Url(String),
    User(String),
    Pass(String),
    Key(String),
    UseKey(bool),
    Check,
    /// Debug QA: the add card from `NOCTURNE_SERVER_URL` / `_USER` / `_PASS`.
    Fill,
    Checked(String, Result<bool, String>),
    SignIn,
    Signed(String, Result<(String, Option<String>), String>),
    Remove(String),
    Activate(String),
    Dashboard(String),
    /// `nocturne-server <cmd>` for this computer's server.
    Ctl(&'static str),
    CtlDone(&'static str, Result<String, String>),
    Feed(Feed),
    // Module pages.
    Open(Tab),
    Close,
    Queue(Result<Vec<QueueItem>, String>),
    /// `[downloads]` of the server (its peer-source switches are on the Downloads page).
    DlConfig(Result<DownloadsConfig, String>),
    /// Switch `dht`, `lsd` or `upnp`.
    DlSwitch(&'static str, bool),
    Titles(Result<Vec<Title>, String>),
    Requests(Result<Vec<MediaRequest>, String>),
    Storage(Result<Vec<StorageRoot>, String>),
    Act(u64, QueueAct),
    /// First press of a destructive button: it asks once more.
    Arm(u64),
    Done(Result<(), String>),
    Kind(MediaKind),
    Filter(String),
    Monitor(u64, bool),
    Search(u64),
    Releases(u64),
    Found(u64, Result<Vec<Candidate>, String>),
    Grab(u64, Box<Release>),
    HideReleases,
    Approve(u64),
    CancelRequest(u64),
    Sources(Result<Vec<Source>, String>),
    SourceCheck(u64),
    SourceEnable(u64, bool),
    Gateway(Result<Box<(GatewayStatus, Vec<TokenInfo>)>, String>),
    Revoke(String),
    QcInput(String),
    QcApprove(String),
    KeyName(String),
    MakeKey,
    KeyMade(Result<String, String>),
    CopyKey,
    /// Servers found on the network by a server's discovery module.
    Discovered(Result<Vec<Found>, String>),
    /// Put a found server's address in the add card and check it.
    UseFound(String),
    /// The active server's catalog, ready to become a source, or why it cannot.
    Media(Result<Box<Offer>, String>),
    /// Browse through the server (`true`) or keep the direct connections.
    Through(bool),
}

/// The active server's catalog as a Jellyfin-style source: the gateway address, a session made from the app's gateway key, and the servers the gateway merges.
#[derive(Clone, Debug)]
pub struct Offer {
    server: String,
    url: String,
    label: String,
    session: Session,
    upstreams: Vec<sc::Upstream>,
}

#[derive(Default)]
pub struct State {
    list: ServerList,
    /// Tokens of the remote servers, read from the keyring once.
    tokens: HashMap<String, String>,
    /// Last answer per server key ([`LOCAL`] or URL): its status, or why there is none.
    pub(super) status: HashMap<String, Result<Status, String>>,
    pub(super) url: String,
    user: String,
    pass: String,
    key: String,
    use_key: bool,
    /// The address checked in the add card and whether it still needs its first-run setup.
    checked: Option<(String, bool)>,
    form_note: Option<String>,
    busy: bool,
    /// Output of the last `nocturne-server` command.
    ctl_note: Option<String>,
    /// The event stream of the active server is connected.
    pub(super) live: bool,
    pub(super) page: Option<Tab>,
    pub(super) queue: Vec<QueueItem>,
    pub(super) dl_cfg: Option<DownloadsConfig>,
    pub(super) titles: Vec<Title>,
    pub(super) kind: Option<MediaKind>,
    pub(super) filter: String,
    /// The title whose releases are shown, and them (`None` while searching).
    pub(super) releases: Option<(u64, Option<ReleaseList>)>,
    pub(super) requests: Vec<MediaRequest>,
    pub(super) storage: Vec<StorageRoot>,
    pub(super) page_note: Option<String>,
    pub(super) loading: bool,
    pub(super) armed: Option<u64>,
    pub(super) sources: Vec<Source>,
    pub(super) gw: Option<(GatewayStatus, Vec<TokenInfo>)>,
    pub(super) qc: String,
    pub(super) key_name: String,
    /// A gateway API key just made: shown once.
    pub(super) new_key: Option<String>,
    /// Servers found on the network (Jellyfin, and NOCTURNE ones not in the list yet); `None` while nobody looked.
    pub(super) found: Option<Vec<Found>>,
    pub(super) scanning: bool,
    /// The catalog of the active server, held back until the user chooses (it has servers the app also reaches directly).
    offer: Option<Box<Offer>>,
    /// Why the active server's catalog is not shown, if it is not.
    media_note: Option<String>,
    /// The server whose catalog was asked for in this run (once per run; choosing "Browse through the server" asks again).
    media_asked: Option<String>,
}

fn err(e: Error) -> String {
    e.to_string()
}

impl State {
    pub fn load() -> Self {
        let list = ServerList::load();
        // The keyring is asked only when there is something to ask for.
        let tokens = list
            .servers
            .iter()
            .filter_map(|s| {
                let t = nocturne_session::load_secret(&sc::secret_name(&s.url)).ok()??;
                Some((s.url.clone(), t))
            })
            .collect();
        State {
            list,
            tokens,
            kind: Some(MediaKind::Movie),
            ..Default::default()
        }
    }

    fn target(&self, key: &str) -> Option<Target> {
        if key == LOCAL {
            return Target::local();
        }
        self.list
            .servers
            .iter()
            .any(|s| s.url == key)
            .then(|| Target::Remote {
                url: key.into(),
                token: self.tokens.get(key).cloned(),
            })
    }

    /// The server the module pages talk to: the one the user made active, if it can be reached at all.
    pub fn active(&self) -> Option<Target> {
        self.target(self.list.active.as_deref()?)
    }

    fn active_status(&self) -> Option<&Status> {
        self.status.get(self.list.active.as_deref()?)?.as_ref().ok()
    }

    /// Module `m` runs on the active server.
    pub fn module_on(&self, m: &str) -> bool {
        self.active_status().is_some_and(|s| sc::module_on(s, m))
    }

    /// The active server answered and its module `m` is not running.
    pub fn module_off(&self, m: &str) -> bool {
        self.active_status().is_some_and(|s| !sc::module_on(s, m))
    }

    /// The module pages the active server offers.
    pub fn tabs(&self) -> Vec<Tab> {
        Tab::ALL
            .into_iter()
            .filter(|t| self.module_on(t.module()))
            .collect()
    }

    /// The NOCTURNE servers among the found ones (Settings lists only these).
    fn found_nocturne(&self) -> impl Iterator<Item = &Found> {
        self.found.iter().flatten().filter(|f| f.kind == "nocturne")
    }

    /// Who is signed in to the active server (none: this computer's, whose caller is its administrator, or an API key).
    pub fn me_name(&self) -> Option<String> {
        let a = self.list.active.as_deref()?;
        self.list.servers.iter().find(|s| s.url == a)?.user.clone()
    }

    /// The display name of the active server.
    pub fn active_name(&self) -> String {
        match self.list.active.as_deref() {
            Some(LOCAL) => "This computer".into(),
            Some(u) => u
                .trim_start_matches("http://")
                .trim_start_matches("https://")
                .into(),
            None => String::new(),
        }
    }

    /// `url` is the gateway address of the server's catalog source (the gateway loop rule lets it through).
    pub fn is_media_url(&self, url: &str) -> bool {
        self.list.media.as_ref().is_some_and(|m| m.url == url)
            || self.offer.as_ref().is_some_and(|o| o.url == url)
    }

    /// The source profile showing the server's catalog.
    pub fn media_source(&self) -> Option<SourceId> {
        self.list.media.as_ref().map(|m| SourceId(m.source))
    }

    /// What Home says while the server's catalog is not there yet.
    pub fn media_note(&self) -> Option<String> {
        self.media_note.clone()
    }
}

/// `nocturne-server <cmd>` (blocking; never with sudo, the service is a user unit).
fn ctl(cmd: &'static str) -> Result<String, String> {
    let bin = super::gateway::locate(BINARY).ok_or_else(|| {
        "nocturne-server is not installed next to NOCTURNE or on your PATH.".to_string()
    })?;
    let out = std::process::Command::new(bin)
        .arg(cmd)
        .output()
        .map_err(|e| e.to_string())?;
    let say = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    let (o, e) = (say(&out.stdout), say(&out.stderr));
    if out.status.success() {
        Ok(o)
    } else {
        Err(if e.is_empty() { o } else { e })
    }
}

/// Opens `u` in the browser (http and https only).
fn open_url(u: &str) {
    if u.starts_with("http://") || u.starts_with("https://") {
        let _ = std::process::Command::new("xdg-open").arg(u).spawn();
    }
}

fn client(t: &Target, timeout: Duration) -> Result<Client, String> {
    Client::new(t, timeout).map_err(err)
}

/// One call to the active server, its result as a message.
fn call<T, F>(
    t: Option<Target>,
    timeout: Duration,
    f: impl FnOnce(Client) -> F + Send + 'static,
    m: impl FnOnce(Result<T, String>) -> Msg + Send + 'static,
) -> Task<Message>
where
    T: Send + 'static,
    F: std::future::Future<Output = Result<T, Error>> + Send + 'static,
{
    let Some(t) = t else {
        return Task::none();
    };
    run(
        async move {
            match client(&t, timeout) {
                Ok(c) => f(c).await.map_err(err),
                Err(e) => Err(e),
            }
        },
        move |r| Message::Servers(m(r)),
    )
}

/// The event stream of the active server, through the bridge runtime.
fn feed(t: &Target) -> impl iced::futures::Stream<Item = Msg> + use<> {
    let t = t.clone();
    iced::stream::channel(
        64,
        async move |mut out: iced::futures::channel::mpsc::Sender<Msg>| {
            use iced::futures::SinkExt;
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let _job = nocturne_core::bridge::spawn(sc::events(t, tx));
            while let Some(f) = rx.recv().await {
                if out.send(Msg::Feed(f)).await.is_err() {
                    return;
                }
            }
        },
    )
}

impl App {
    /// At start: the active server's status (nothing when none is chosen).
    pub(super) fn ns_boot(&self) -> Task<Message> {
        match self.ns.list.active.clone() {
            Some(k) => self.ns_probe(k),
            None => Task::none(),
        }
    }

    /// A client of the active server (Requests page and request dialog).
    pub(super) fn ns_client(&self) -> Option<Client> {
        client(&self.ns.active()?, QUICK).ok()
    }

    fn ns_probe(&self, key: String) -> Task<Message> {
        let Some(t) = self.ns.target(&key) else {
            return Task::none();
        };
        run(
            async move {
                let c = client(&t, QUICK)?;
                c.status().await.map(Box::new).map_err(err)
            },
            move |r| Message::Servers(Msg::Probed(key, r)),
        )
    }

    /// Settings > NOCTURNE Servers opened: ask everyone.
    pub(super) fn ns_refresh(&mut self) -> Task<Message> {
        let mut keys: Vec<String> = self.ns.list.servers.iter().map(|s| s.url.clone()).collect();
        if Target::local().is_some() {
            keys.push(LOCAL.into());
        } else {
            self.ns.status.remove(LOCAL);
        }
        self.ns.found = None;
        Task::batch(keys.into_iter().map(|k| self.ns_probe(k)))
    }

    /// Live events only while a server is active and answered.
    pub(super) fn ns_subscription(&self) -> Subscription<Message> {
        match self.ns.active() {
            Some(t) if self.ns.active_status().is_some() => {
                Subscription::run_with(t, feed).map(Message::Servers)
            }
            _ => Subscription::none(),
        }
    }

    fn ns_save(&mut self) {
        if let Err(e) = self.ns.list.save() {
            self.toast(format!("The server list could not be saved: {e}"));
        }
    }

    pub(super) fn ns_msg(&mut self, m: Msg) -> Task<Message> {
        let s = &mut self.ns;
        match m {
            Msg::Refresh => return self.ns_refresh(),
            Msg::Probed(k, r) => {
                let active = s.list.active.as_deref() == Some(k.as_str());
                if active && let Err(e) = &r {
                    s.live = false;
                    s.page_note = Some(e.clone());
                }
                let on = |m: &str| matches!(&r, Ok(st) if sc::module_on(st, m));
                let scan = !s.scanning
                    && s.found.is_none()
                    && on("discovery")
                    && (self.settings_open || self.ob.is_some());
                let who = s.target(&k);
                s.status.insert(k.clone(), r.map(|b| *b));
                let media = if active {
                    self.ns_media_want(k)
                } else {
                    Task::none()
                };
                let fetch = if active {
                    self.srv_fetch()
                } else {
                    Task::none()
                };
                let s = &mut self.ns;
                // A page whose module went away closes.
                if let Some(p) = s.page
                    && !s.module_on(p.module())
                    && active
                {
                    s.page = None;
                }
                let mut tasks = vec![media, fetch];
                if scan {
                    s.scanning = true;
                    tasks.push(call(
                        who,
                        QUICK,
                        |c| async move { c.discover().await },
                        Msg::Discovered,
                    ));
                }
                return Task::batch(tasks);
            }
            Msg::Url(v) => {
                s.url = v;
                s.checked = None;
                s.form_note = None;
            }
            Msg::User(v) => s.user = v,
            Msg::Pass(v) => s.pass = v,
            Msg::Key(v) => s.key = v,
            Msg::UseKey(v) => s.use_key = v,
            Msg::Fill => {
                if cfg!(debug_assertions) {
                    let env = |k: &str| std::env::var(k).unwrap_or_default();
                    (s.url, s.user, s.pass) = (
                        env("NOCTURNE_SERVER_URL"),
                        env("NOCTURNE_SERVER_USER"),
                        env("NOCTURNE_SERVER_PASS"),
                    );
                }
            }
            Msg::Check => {
                let url = match sc::normalize_url(&s.url) {
                    Ok(u) => u,
                    Err(e) => {
                        s.form_note = Some(e);
                        return Task::none();
                    }
                };
                s.busy = true;
                s.form_note = None;
                let t = Target::Remote {
                    url: url.clone(),
                    token: None,
                };
                return run(
                    async move {
                        let c = client(&t, QUICK)?;
                        c.check_api().await.map_err(err)?;
                        c.setup_needed().await.map_err(err)
                    },
                    move |r| Message::Servers(Msg::Checked(url, r)),
                );
            }
            Msg::Checked(url, r) => {
                s.busy = false;
                match r {
                    Ok(needed) => {
                        s.url = url.clone();
                        s.checked = Some((url, needed));
                    }
                    Err(e) => s.form_note = Some(e),
                }
            }
            Msg::SignIn => {
                let Some((url, false)) = s.checked.clone() else {
                    return Task::none();
                };
                s.busy = true;
                s.form_note = None;
                let (user, pass, key, use_key) = (
                    s.user.clone(),
                    s.pass.clone(),
                    s.key.trim().to_string(),
                    s.use_key,
                );
                let u2 = url.clone();
                return run(
                    async move {
                        if use_key {
                            let t = Target::Remote {
                                url,
                                token: Some(key.clone()),
                            };
                            client(&t, QUICK)?.me().await.map_err(err)?;
                            Ok((key, None))
                        } else {
                            let t = Target::Remote { url, token: None };
                            let l = client(&t, QUICK)?.login(&user, &pass).await.map_err(err)?;
                            Ok((l.token, Some(l.user.name)))
                        }
                    },
                    move |r| Message::Servers(Msg::Signed(u2, r)),
                );
            }
            Msg::Signed(url, r) => {
                s.busy = false;
                s.pass.clear();
                match r {
                    Ok((token, user)) => {
                        if let Err(e) =
                            nocturne_session::save_secret(&sc::secret_name(&url), &token)
                        {
                            s.form_note =
                                Some(format!("Signed in, but the keyring refused the token: {e}"));
                            return Task::none();
                        }
                        s.key.clear();
                        s.tokens.insert(url.clone(), token);
                        s.list.add(&url, user);
                        s.url.clear();
                        s.checked = None;
                        self.ns_save();
                        self.ns_reset_page();
                        self.ob_back_from_ns();
                        return self.ns_probe(url);
                    }
                    Err(e) => s.form_note = Some(e),
                }
            }
            Msg::Remove(k) => {
                // Revoke a session token on the way out; an API key stays valid (it was made on the server).
                let revoke = s
                    .list
                    .servers
                    .iter()
                    .find(|x| x.url == k && x.user.is_some())
                    .and_then(|_| s.target(&k));
                let _ = nocturne_session::delete_secret(&sc::secret_name(&k));
                s.tokens.remove(&k);
                s.status.remove(&k);
                s.list.remove(&k);
                let media = self.ns_drop_media(Some(&k));
                self.ns_save();
                self.ns_reset_page();
                return Task::batch([
                    media,
                    call(
                        revoke,
                        QUICK,
                        |c| async move { c.logout().await },
                        |_| Msg::Done(Ok(())),
                    ),
                ]);
            }
            Msg::Activate(k) => {
                s.list.active = Some(k.clone());
                // The previous server's catalog leaves with it.
                let media = self.ns_drop_media(None);
                self.ns_save();
                self.ns_reset_page();
                return Task::batch([media, self.ns_probe(k)]);
            }
            Msg::Media(r) => {
                s.media_asked = s.list.active.clone();
                match r {
                    Ok(o) if s.list.active.as_deref() == Some(o.server.as_str()) => {
                        s.media_note = None;
                        let dups = self.ns_duplicates(&o);
                        if dups.is_empty() || self.ns.list.through == Some(true) {
                            return self.ns_use_media(*o, dups);
                        }
                        self.ns.offer = Some(o);
                    }
                    Ok(_) => {} // the user moved on to another server
                    Err(e) => s.media_note = Some(e),
                }
            }
            Msg::Through(on) => {
                s.list.through = Some(on);
                self.ns_save();
                if !on {
                    self.ns.offer = None;
                    return self.ns_drop_media(None);
                }
                if let Some(o) = self.ns.offer.take() {
                    let dups = self.ns_duplicates(&o);
                    return self.ns_use_media(*o, dups);
                }
                self.ns.media_asked = None;
                return match self.ns.list.active.clone() {
                    Some(k) => self.ns_media_want(k),
                    None => Task::none(),
                };
            }
            Msg::Dashboard(k) => {
                if let Some(t) = s.target(&k) {
                    open_url(&t.dashboard());
                }
            }
            Msg::Ctl(cmd) => {
                s.busy = true;
                s.ctl_note = None;
                return run(
                    async move {
                        tokio::task::spawn_blocking(move || ctl(cmd))
                            .await
                            .unwrap_or_else(|e| Err(e.to_string()))
                    },
                    move |r| Message::Servers(Msg::CtlDone(cmd, r)),
                );
            }
            Msg::CtlDone(cmd, r) => {
                s.busy = false;
                s.ctl_note = Some(match r {
                    Ok(o) if o.is_empty() => format!("{cmd}: done."),
                    Ok(o) => o,
                    Err(e) => e,
                });
                // The socket appears or goes away a moment after start / stop.
                return crate::task::after(
                    Duration::from_millis(800),
                    Message::Servers(Msg::Refresh),
                );
            }
            Msg::Feed(f) => return self.ns_feed(f),
            Msg::Open(tab) => {
                self.close_admin();
                self.ns.page = Some(tab);
                self.ns.page_note = None;
                self.ns.armed = None;
                return self.ns_load(tab);
            }
            Msg::Close => s.page = None,
            Msg::Queue(r) => {
                s.loading = false;
                match r {
                    Ok(v) => s.queue = v,
                    Err(e) => s.page_note = Some(e),
                }
            }
            Msg::DlConfig(r) => match r {
                Ok(c) => s.dl_cfg = Some(c),
                Err(e) => s.page_note = Some(e),
            },
            Msg::DlSwitch(key, on) => {
                if let Some(c) = &mut s.dl_cfg {
                    match key {
                        "dht" => c.dht = on,
                        "lsd" => c.lsd = on,
                        _ => c.upnp = on,
                    }
                }
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.set_downloads_switch(key, on).await },
                    Msg::Done,
                )
                .chain(call(
                    s.active(),
                    QUICK,
                    |c| async move { c.downloads_config().await },
                    Msg::DlConfig,
                ));
            }
            Msg::Titles(r) => {
                s.loading = false;
                match r {
                    Ok(v) => s.titles = v,
                    Err(e) => s.page_note = Some(e),
                }
            }
            Msg::Requests(r) => {
                s.loading = false;
                match r {
                    Ok(v) => s.requests = v,
                    Err(e) => s.page_note = Some(e),
                }
            }
            Msg::Storage(r) => {
                s.loading = false;
                match r {
                    Ok(v) => s.storage = v,
                    Err(e) => s.page_note = Some(e),
                }
            }
            Msg::Arm(id) => s.armed = Some(id),
            Msg::Act(id, act) => {
                s.armed = None;
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.queue_act(id, act).await },
                    Msg::Done,
                )
                .chain(self.ns_load(Tab::Downloads));
            }
            Msg::Done(r) => {
                if let Err(e) = r {
                    self.toast(e);
                }
            }
            Msg::Kind(k) => {
                s.kind = Some(k);
                s.releases = None;
                return self.ns_load(Tab::Library);
            }
            Msg::Filter(v) => s.filter = v,
            Msg::Monitor(id, on) => {
                if let Some(x) = s.titles.iter_mut().find(|x| x.id == id) {
                    x.monitored = on;
                }
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.monitor(id, on).await },
                    Msg::Done,
                );
            }
            Msg::Search(id) => {
                self.toast("Searching. Anything found appears in Downloads.");
                let t = self.ns.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.search(id).await },
                    Msg::Done,
                );
            }
            Msg::Releases(id) => {
                s.releases = Some((id, None));
                let t = s.active();
                return call(
                    t,
                    SLOW,
                    move |c| async move { c.releases(id).await },
                    move |r| Msg::Found(id, r),
                );
            }
            Msg::Found(id, r) => {
                if s.releases.as_ref().is_some_and(|(x, _)| *x == id) {
                    s.releases = Some((id, Some(r)));
                }
            }
            Msg::Grab(id, rel) => {
                self.toast("Grabbed. It shows up in Downloads.");
                let t = self.ns.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.grab(id, &rel).await.map(drop) },
                    Msg::Done,
                );
            }
            Msg::HideReleases => s.releases = None,
            Msg::Sources(r) => {
                s.loading = false;
                match r {
                    Ok(v) => s.sources = v,
                    Err(e) => s.page_note = Some(e),
                }
            }
            Msg::SourceCheck(id) => {
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.source_check(id).await },
                    Msg::Done,
                )
                .chain(self.ns_load(Tab::Sources));
            }
            Msg::SourceEnable(id, on) => {
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.source_enable(id, on).await },
                    Msg::Done,
                )
                .chain(self.ns_load(Tab::Sources));
            }
            Msg::Gateway(r) => {
                s.loading = false;
                match r {
                    Ok(b) => s.gw = Some(*b),
                    Err(e) => s.page_note = Some(e),
                }
            }
            Msg::Revoke(id) => {
                s.armed = None;
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.gateway_revoke(&id).await },
                    Msg::Done,
                )
                .chain(self.ns_load(Tab::Gateway));
            }
            Msg::QcInput(v) => s.qc = v.chars().filter(char::is_ascii_digit).take(12).collect(),
            Msg::QcApprove(code) => {
                s.qc.clear();
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.gateway_approve(&code).await },
                    Msg::Done,
                )
                .chain(self.ns_load(Tab::Gateway));
            }
            Msg::KeyName(v) => s.key_name = v,
            Msg::MakeKey => {
                let name = s.key_name.trim().to_string();
                if name.is_empty() {
                    return Task::none();
                }
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.gateway_key(&name).await },
                    Msg::KeyMade,
                );
            }
            Msg::KeyMade(r) => match r {
                Ok(k) => {
                    s.key_name.clear();
                    s.new_key = Some(k);
                    return self.ns_load(Tab::Gateway);
                }
                Err(e) => self.toast(e),
            },
            Msg::CopyKey => {
                if let Some(k) = s.new_key.clone() {
                    self.toast("Key copied.");
                    return iced::clipboard::write(k);
                }
            }
            Msg::Discovered(r) => {
                s.scanning = false;
                let known: Vec<String> = s.list.servers.iter().map(|x| x.url.clone()).collect();
                s.found = Some(
                    r.unwrap_or_default()
                        .into_iter()
                        .filter(|f| {
                            f.kind == "jellyfin"
                                || f.kind == "nocturne"
                                    && sc::normalize_url(&f.address)
                                        .is_ok_and(|u| !known.contains(&u))
                        })
                        .collect(),
                );
            }
            Msg::UseFound(addr) => {
                s.url = addr;
                s.checked = None;
                return self.ns_msg(Msg::Check);
            }
            Msg::Approve(id) => {
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.approve(id).await },
                    Msg::Done,
                )
                .chain(self.ns_load(Tab::Requests));
            }
            Msg::CancelRequest(id) => {
                s.armed = None;
                let t = s.active();
                return call(
                    t,
                    QUICK,
                    move |c| async move { c.cancel_request(id).await },
                    Msg::Done,
                )
                .chain(self.ns_load(Tab::Requests));
            }
        }
        Task::none()
    }

    /// The active server changed: its pages start empty.
    fn ns_reset_page(&mut self) {
        let s = &mut self.ns;
        s.page = None;
        s.live = false;
        s.queue.clear();
        s.dl_cfg = None;
        s.titles.clear();
        s.requests.clear();
        s.storage.clear();
        s.releases = None;
    }

    // ---- the active server's catalog as a source ----

    /// The active server `key` answered: fetch its catalog as a source unless it already is one, the user kept the direct connections, or it was asked for in this run.
    fn ns_media_want(&mut self, key: String) -> Task<Message> {
        let s = &mut self.ns;
        let Some(Ok(st)) = s.status.get(&key) else {
            return Task::none();
        };
        let have = s.list.media.as_ref().is_some_and(|m| m.server == key)
            && s.media_source()
                .is_some_and(|id| self.sources.get(id).is_some());
        if have
            || st.setup_needed
            || s.list.through == Some(false)
            || s.media_asked.as_deref() == Some(key.as_str())
            || s.offer.is_some()
        {
            return Task::none();
        }
        if !sc::module_on(st, "gateway") {
            s.media_note = Some("Switch on the server's gateway (its dashboard or Settings > Gateway) to browse its media here.".into());
            return Task::none();
        }
        let Some(t) = s.target(&key) else {
            return Task::none();
        };
        s.media_asked = Some(key.clone());
        s.media_note = Some(format!(
            "Connecting to the media of {}\u{2026}",
            s.active_name()
        ));
        let fallback = s.active_name();
        run(
            async move {
                let k = client(&t, QUICK)?
                    .client_key(&sc::device_name())
                    .await
                    .map_err(err)?;
                let url = sc::gateway_url(&t, &k).ok_or("The server's address has no host.")?;
                let local = matches!(t, Target::Local(_));
                let info = UserClient::anonymous(&url)
                    .map_err(|e| e.to_string())?
                    .public_info()
                    .await
                    .map_err(|_| sc::unreachable_hint(local, &k, &url))?;
                let blank = Session {
                    access_token: k.key.clone(),
                    user_id: String::new(),
                    server_id: info.id,
                    user_name: String::new(),
                    is_admin: false,
                };
                let mut session = UserClient::from_session(&url, &blank)
                    .map_err(|e| e.to_string())?
                    .me(blank)
                    .await
                    .map_err(|e| format!("The server's gateway refused the app's key ({e})."))?;
                // The gateway user administers nothing the app could show; the admin pages stay with real servers.
                session.is_admin = false;
                let name = if info.server_name.is_empty() {
                    fallback
                } else {
                    info.server_name
                };
                Ok(Box::new(Offer {
                    server: key,
                    url,
                    label: format!("Media from {name}"),
                    session,
                    upstreams: k.upstreams,
                }))
            },
            |r| Message::Servers(Msg::Media(r)),
        )
    }

    /// The enabled direct server sources that the catalog `o` also merges (the loop rule).
    /// Direct connections to servers the held-back catalog also has (0: nothing to choose).
    pub(super) fn ns_offer_dups(&self) -> usize {
        self.ns
            .offer
            .as_deref()
            .map_or(0, |o| self.ns_duplicates(o).len())
    }

    fn ns_duplicates(&self, o: &Offer) -> Vec<SourceId> {
        let mine = self.ns.media_source();
        let direct: Vec<(SourceId, &str, Option<&str>)> = self
            .sources
            .profiles
            .iter()
            .filter(|p| p.enabled && Some(p.id) != mine)
            .filter_map(|p| match &p.kind {
                ProfileKind::Jellyfin { url, .. } if *url != o.url => Some((
                    p.id,
                    url.as_str(),
                    self.sessions.get(&p.id).map(|(_, s)| s.server_id.as_str()),
                )),
                _ => None,
            })
            .collect();
        sc::duplicates(direct, &o.upstreams)
    }

    /// The catalog becomes a source named "Media from <server>" (its key in the keyring like any source token); the direct duplicates are switched off until browsing through the server stops.
    fn ns_use_media(&mut self, o: Offer, dups: Vec<SourceId>) -> Task<Message> {
        // ponytail: keyring writes on the UI thread, as the NOCTURNE server sign-in does.
        if let Err(e) = nocturne_session::remember_login(&o.url, &o.session) {
            self.ns.media_note = Some(format!("The keyring refused the server's key: {e}"));
            return Task::none();
        }
        let mut tasks = vec![];
        for id in dups {
            tasks.push(self.set_source_enabled(id, false));
            if !self.ns.list.hidden.contains(&id.0) {
                self.ns.list.hidden.push(id.0);
            }
        }
        let id = self
            .sources
            .upsert_server(&o.url, &o.session.user_id, &o.session.user_name);
        if let Some(p) = self.sources.profiles.iter_mut().find(|p| p.id == id) {
            p.label = o.label.clone();
        }
        self.ns.list.media = Some(sc::MediaSource {
            server: o.server,
            source: id.0,
            url: o.url.clone(),
        });
        self.ns_save();
        tasks.push(self.activate(o.url, o.session));
        Task::batch(tasks)
    }

    /// Stop showing the server's catalog: its source goes (with its key), the hidden direct sources come back. `server`: only when it belongs to that server.
    fn ns_drop_media(&mut self, server: Option<&str>) -> Task<Message> {
        self.ns.offer = None;
        self.ns.media_note = None;
        self.ns.media_asked = None;
        let Some(m) = self
            .ns
            .list
            .media
            .take_if(|m| server.is_none_or(|k| k == m.server))
        else {
            return Task::none();
        };
        let back = self.ns_unhide();
        Task::batch([back, self.remove_source(SourceId(m.source))])
    }

    /// The direct sources switched off for the server's catalog, on again.
    fn ns_unhide(&mut self) -> Task<Message> {
        let ids = std::mem::take(&mut self.ns.list.hidden);
        self.ns_save();
        Task::batch(
            ids.into_iter()
                .map(|i| self.set_source_enabled(SourceId(i), true)),
        )
    }

    /// Source `id` is being removed (Settings > Sources): if it is the server's catalog, the user does not want it, so the direct sources come back and it is not fetched again.
    pub(super) fn ns_media_removed(&mut self, id: SourceId) -> Task<Message> {
        if self.ns.media_source() != Some(id) {
            return Task::none();
        }
        self.ns.list.media = None;
        self.ns.list.through = Some(false);
        self.ns_unhide()
    }

    /// Fetch what page `tab` shows.
    fn ns_load(&mut self, tab: Tab) -> Task<Message> {
        let t = self.ns.active();
        self.ns.loading = true;
        match tab {
            Tab::Downloads => Task::batch([
                call(
                    t.clone(),
                    QUICK,
                    |c| async move { c.downloads_config().await },
                    Msg::DlConfig,
                ),
                call(t, QUICK, |c| async move { c.queue().await }, Msg::Queue),
            ]),
            Tab::Library => {
                let k = self.ns.kind;
                call(
                    t,
                    QUICK,
                    move |c| async move { c.titles(k).await },
                    Msg::Titles,
                )
            }
            Tab::Requests => call(
                t,
                QUICK,
                |c| async move { c.requests().await },
                Msg::Requests,
            ),
            Tab::Storage => call(t, QUICK, |c| async move { c.storage().await }, Msg::Storage),
            Tab::Sources => call(t, QUICK, |c| async move { c.sources().await }, Msg::Sources),
            Tab::Gateway => call(
                t,
                QUICK,
                |c| async move {
                    let st = c.gateway().await?;
                    Ok(Box::new((st, c.gateway_devices().await?)))
                },
                Msg::Gateway,
            ),
        }
    }

    fn ns_feed(&mut self, f: Feed) -> Task<Message> {
        let s = &mut self.ns;
        match f {
            Feed::Connected => {
                s.live = true;
                // Whatever changed while the socket was down.
                let k = s.list.active.clone();
                let page = s.page;
                return Task::batch([
                    k.map_or_else(Task::none, |k| self.ns_probe(k)),
                    page.map_or_else(Task::none, |p| self.ns_load(p)),
                ]);
            }
            Feed::Disconnected => s.live = false,
            Feed::Auth => {
                s.live = false;
                if let Some(k) = s.list.active.clone() {
                    s.status.insert(
                        k,
                        Err("Sign in again: the server refused the saved credential.".into()),
                    );
                }
            }
            Feed::Event(e) => match *e {
                Event::Queue(items) => s.queue = items,
                Event::Title(_) if s.page == Some(Tab::Library) => {
                    return self.ns_load(Tab::Library);
                }
                Event::Request(_) => {
                    let mine = self.srv_fetch();
                    if self.ns.page == Some(Tab::Requests) {
                        return Task::batch([mine, self.ns_load(Tab::Requests)]);
                    }
                    return mine;
                }
                Event::Module(m) => {
                    let tab = Tab::ALL.into_iter().find(|t| t.module() == m.module);
                    if let Some(t) = tab.filter(|t| s.page == Some(*t)) {
                        return self.ns_load(t);
                    }
                }
                Event::Health(m) => {
                    if let Some(Ok(st)) = s.list.active.clone().and_then(|k| s.status.get_mut(&k)) {
                        match st.modules.iter_mut().find(|x| x.name == m.name) {
                            Some(x) => *x = m,
                            None => st.modules.push(m),
                        }
                    }
                    if let Some(p) = s.page
                        && !s.module_on(p.module())
                    {
                        s.page = None;
                    }
                }
                _ => {}
            },
        }
        Task::none()
    }

    /// Settings > NOCTURNE Servers: this computer, the added servers, and the add card.
    pub(super) fn servers_panel(&self) -> El<'_> {
        let s = &self.ns;
        let mut col = column![].spacing(t::S4).max_width(900);
        col = col.push(self.ns_local_card());
        for sv in &s.list.servers {
            col = col.push(
                self.ns_card(
                    &sv.url,
                    sv.url.clone(),
                    sv.user
                        .as_deref()
                        .map_or("Signed in with an API key".to_string(), |u| {
                            format!("Signed in as {u}")
                        }),
                    vec![action_button(
                        "Remove",
                        false,
                        true,
                        false,
                        false,
                        Message::Servers(Msg::Remove(sv.url.clone())),
                    )],
                ),
            );
        }
        if s.list.active.is_some() {
            col = col.push(self.ns_media_card());
        }
        if s.scanning || s.found_nocturne().next().is_some() {
            col = col.push(self.ns_found_card());
        }
        col.push(self.ns_add_card()).into()
    }

    /// First-run setup's sign-in to a NOCTURNE server by address: the add card alone, with a way back. `addr` is checked at once.
    pub(super) fn ns_sign_in(&mut self, addr: Option<String>) -> Task<Message> {
        let s = &mut self.ns;
        (s.checked, s.form_note) = (None, None);
        let focus = operation::focus(Id::from(URL_ID));
        match addr {
            Some(a) => {
                s.url = a;
                Task::batch([focus, self.ns_msg(Msg::Check)])
            }
            None => focus,
        }
    }

    pub(super) fn ns_sign_in_page(&self) -> El<'_> {
        let col = column![
            text("Sign in to a NOCTURNE server")
                .size(t::TITLE)
                .font(t::bold()),
            self.ns_add_card(),
            row![action_button(
                "Back to setup",
                false,
                false,
                false,
                false,
                Message::ObBack
            )],
            crate::widget::mono("TAB to move      ENTER to check or sign in      ESC to go back"),
        ]
        .spacing(t::S4)
        .max_width(640);
        container(col)
            .center(Length::Fill)
            .padding(t::PAGE_PAD)
            .into()
    }

    fn ns_local_card(&self) -> El<'_> {
        let s = &self.ns;
        let sock = Target::local().is_some();
        let installed = nocturne_core::user_unit::installed(&nocturne_core::user_unit::SERVER);
        let found = super::gateway::locate(BINARY).is_some();
        let sub = match (sock, installed, found) {
            (true, _, _) => "Runs on this computer. You are its administrator here, without a password.".to_string(),
            (false, true, _) => "Installed as a service, not running.".into(),
            (false, false, true) => "Not installed. Install runs it as a service of your user (no administrator rights needed).".into(),
            (false, false, false) => "nocturne-server was not found next to NOCTURNE or on your PATH.".into(),
        };
        let off = s.busy || !found;
        let ctl_btn = |label: &str, cmd: &'static str| {
            action_button(
                label,
                false,
                false,
                false,
                off,
                Message::Servers(Msg::Ctl(cmd)),
            )
        };
        let mut buttons = vec![];
        if !installed {
            buttons.push(ctl_btn("Install", "install"));
        } else if sock {
            buttons.push(ctl_btn("Stop", "stop"));
        } else {
            buttons.push(ctl_btn("Start", "start"));
        }
        // The server is released apart from the app: `nocturne-server update` replaces a per-user install itself, or names the package manager's command.
        if installed {
            buttons.push(ctl_btn("Update", "update"));
        }
        let mut card = self.ns_card(LOCAL, "This computer".into(), sub, buttons);
        if let Some(n) = &s.ctl_note {
            card = column![card, container(note(n.clone())).padding([0.0, t::S4])]
                .spacing(t::S2)
                .into();
        }
        card
    }

    /// A server's card: name, one line, status with version and modules, and its buttons.
    fn ns_card<'a>(
        &'a self,
        key: &str,
        name: String,
        sub: String,
        mut extra: Vec<El<'a>>,
    ) -> El<'a> {
        let s = &self.ns;
        let active = s.list.active.as_deref() == Some(key);
        let st = s.status.get(key);
        let (dot, line) = match st {
            Some(Ok(st)) if let Some(m) = sc::api_mismatch(&st.version, st.api_version) => {
                (t::warn(), m)
            }
            Some(Ok(st)) if st.setup_needed => (
                t::warn(),
                "Online, waiting for its first-run setup".to_string(),
            ),
            Some(Ok(st)) => (
                t::accent(),
                format!(
                    "Online \u{00B7} version {} \u{00B7} up {}",
                    st.version,
                    uptime(st.uptime_secs)
                ),
            ),
            Some(Err(e)) => (t::danger(), e.clone()),
            None if key == LOCAL && Target::local().is_none() => {
                (t::text_tertiary(), "Not running".into())
            }
            None => (t::text_secondary(), "Not checked yet".into()),
        };
        let mut head = row![
            column![
                text(name).size(t::BODY).font(t::semibold()),
                text(sub).size(t::CONTROL_TEXT).color(t::text_secondary()),
            ]
            .spacing(3)
            .width(Length::Fill),
        ]
        .spacing(t::S3)
        .align_y(Alignment::Center);
        if active {
            head = head.push(chip("Active", true));
        }
        let mut body = Column::new().spacing(t::S3).push(head).push(
            row![
                text("\u{25CF}").size(t::CONTROL_TEXT).color(dot),
                text(line)
                    .size(t::CONTROL_TEXT + 1.0)
                    .color(t::text_secondary()),
            ]
            .spacing(t::S2)
            .align_y(Alignment::Center),
        );
        if let Some(Ok(st)) = st
            && !st.modules.is_empty()
        {
            let chips = st
                .modules
                .iter()
                .fold(row![].spacing(t::S2), |r, m| {
                    r.push(chip(&m.name, m.running))
                })
                .wrap()
                .vertical_spacing(t::S2);
            body = body.push(chips);
        }
        let online = matches!(st, Some(Ok(_)));
        let mut buttons = row![].spacing(t::S2);
        if !active {
            buttons = buttons.push(action_button(
                "Use this server",
                true,
                false,
                false,
                !online,
                Message::Servers(Msg::Activate(key.to_string())),
            ));
        }
        buttons = buttons.push(action_button(
            "Open dashboard",
            false,
            false,
            false,
            !online,
            Message::Servers(Msg::Dashboard(key.to_string())),
        ));
        for e in extra.drain(..) {
            buttons = buttons.push(e);
        }
        container(body.push(buttons.wrap().vertical_spacing(t::S2)))
            .padding(t::S4 + 2.0)
            .width(Length::Fill)
            .style(style::card)
            .into()
    }

    /// How the app browses the active server's media: through the server (its catalog is one source) or with the direct connections the app already has.
    fn ns_media_card(&self) -> El<'_> {
        let s = &self.ns;
        let shown = s
            .media_source()
            .and_then(|id| self.sources.get(id))
            .map(|p| p.label.clone());
        let through = shown.is_some();
        let direct = !through && s.list.through == Some(false);
        let mut col = column![
            text("Media from this server").size(t::BODY).font(t::semibold()),
            note("Through the server you see its merged catalog once, and playback, artwork and resume go through it; direct connections reach each Jellyfin server yourself.".into()),
        ]
        .spacing(t::S3);
        if let Some(o) = &s.offer {
            let n = self.ns_duplicates(o).len();
            col = col.push(note(format!(
                "You also connect directly to {n} of the servers it has. Pick one way, so titles do not show twice."
            )));
        }
        // Without direct connections to the same servers there is nothing to choose: the catalog is simply used.
        if s.list.offers_choice(self.ns_offer_dups()) {
            col = col.push(
                row![
                    action_button(
                        "Browse through the server (recommended)",
                        through || s.offer.is_some(),
                        false,
                        false,
                        s.busy,
                        Message::Servers(Msg::Through(true)),
                    ),
                    action_button(
                        "Keep direct connections",
                        direct,
                        false,
                        false,
                        s.busy,
                        Message::Servers(Msg::Through(false)),
                    ),
                ]
                .spacing(t::S2)
                .wrap()
                .vertical_spacing(t::S2),
            );
        }
        if let Some(l) = shown {
            let hidden = s.list.hidden.len();
            col = col.push(note(if hidden == 0 {
                format!("Shown as \u{201C}{l}\u{201D} in your sources.")
            } else {
                format!(
                    "Shown as \u{201C}{l}\u{201D} in your sources; {hidden} direct connection{} to the same servers {} switched off meanwhile.",
                    if hidden == 1 { "" } else { "s" },
                    if hidden == 1 { "is" } else { "are" }
                )
            }));
        } else if let Some(n) = &s.media_note {
            col = col.push(note(n.clone()));
        }
        container(col)
            .padding(t::S4 + 2.0)
            .width(Length::Fill)
            .style(style::card)
            .into()
    }

    /// NOCTURNE servers a server's discovery module saw on the network.
    fn ns_found_card(&self) -> El<'_> {
        let s = &self.ns;
        let mut col = column![
            text("Found on your network")
                .size(t::BODY)
                .font(t::semibold()),
        ]
        .spacing(t::S3);
        match &s.found {
            None => col = col.push(note("Looking for NOCTURNE servers\u{2026}".into())),
            Some(_) => {
                for f in s.found_nocturne() {
                    col = col.push(
                        row![
                            column![
                                text(if f.name.is_empty() {
                                    f.address.clone()
                                } else {
                                    f.name.clone()
                                })
                                .size(t::BODY),
                                note(f.address.clone()),
                            ]
                            .spacing(2)
                            .width(Length::Fill),
                            action_button(
                                "Add",
                                false,
                                false,
                                false,
                                s.busy,
                                Message::Servers(Msg::UseFound(f.address.clone())),
                            ),
                        ]
                        .spacing(t::S3)
                        .align_y(Alignment::Center),
                    );
                }
            }
        }
        container(col)
            .padding(t::S4 + 2.0)
            .width(Length::Fill)
            .style(style::card)
            .into()
    }

    fn ns_add_card(&self) -> El<'_> {
        let s = &self.ns;
        let field = |ph: &str, v: &str, f: fn(String) -> Msg| {
            text_input(ph, v)
                .on_input(move |x| Message::Servers(f(x)))
                .size(t::BODY)
                .padding([t::S2, t::S3])
                .style(style::input)
        };
        let mut col = column![
            text("Add a server").size(t::BODY).font(t::semibold()),
            text("Another computer running nocturne-server, by its address (for example http://nas.local:8100).")
                .size(t::CONTROL_TEXT)
                .color(t::text_secondary()),
            row![
                field("Server address", &s.url, Msg::Url)
                    .id(Id::from(URL_ID))
                    .on_submit(Message::Servers(Msg::Check)),
                action_button("Check", s.checked.is_none(), false, false, s.busy, Message::Servers(Msg::Check)),
            ]
            .spacing(t::S2)
            .align_y(Alignment::Center),
        ]
        .spacing(t::S3);
        match &s.checked {
            Some((url, true)) => {
                col = col.push(note(
                    "This server has no administrator yet. Create one in its dashboard, then come back and sign in.".into(),
                ));
                col = col.push(
                    row![
                        action_button(
                            "Open first-run setup",
                            true,
                            false,
                            false,
                            false,
                            Message::Servers(Msg::Dashboard(url.clone())),
                        ),
                        action_button(
                            "Check again",
                            false,
                            false,
                            false,
                            s.busy,
                            Message::Servers(Msg::Check)
                        )
                    ]
                    .spacing(t::S2),
                );
            }
            Some((_, false)) => {
                let how = row![
                    action_button(
                        "User and password",
                        !s.use_key,
                        false,
                        false,
                        false,
                        Message::Servers(Msg::UseKey(false))
                    ),
                    action_button(
                        "API key",
                        s.use_key,
                        false,
                        false,
                        false,
                        Message::Servers(Msg::UseKey(true))
                    ),
                ]
                .spacing(t::S2);
                col = col.push(how);
                if s.use_key {
                    col = col.push(
                        field("API key (nsk_...)", &s.key, Msg::Key)
                            .secure(true)
                            .on_submit(Message::Servers(Msg::SignIn)),
                    );
                } else {
                    col = col.push(
                        row![
                            field("User name", &s.user, Msg::User),
                            field("Password", &s.pass, Msg::Pass)
                                .secure(true)
                                .on_submit(Message::Servers(Msg::SignIn)),
                        ]
                        .spacing(t::S2),
                    );
                }
                col = col.push(row![action_button(
                    "Sign in",
                    true,
                    false,
                    false,
                    s.busy,
                    Message::Servers(Msg::SignIn)
                )]);
            }
            None => {}
        }
        if let Some(n) = &s.form_note {
            col = col.push(note(n.clone()));
        }
        container(col)
            .padding(t::S4 + 2.0)
            .width(Length::Fill)
            .style(style::card)
            .into()
    }
}

fn note<'a>(s: String) -> El<'a> {
    text(s)
        .size(t::CONTROL_TEXT)
        .color(t::text_secondary())
        .into()
}

fn uptime(secs: u64) -> String {
    match secs {
        0..=3599 => format!("{} min", secs / 60),
        3600..=86_399 => format!("{} h", secs / 3600),
        _ => format!("{} days", secs / 86_400),
    }
}
