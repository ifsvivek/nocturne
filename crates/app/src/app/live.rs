//! Live refresh: one WebSocket per signed-in server (a Jellyfin server or a NOCTURNE gateway) while
//! the window is open, as an Iced subscription (no polling, nothing runs without a source). It only
//! listens: `LibraryChanged`, `UserDataChanged` and `RefreshProgress` frames are collected by
//! `nocturne_core::live` and, after a quiet moment, the screens read their data again in place.
//! It writes nothing and needs no setting; the access token travels in the `Authorization`
//! header like every other call and is never logged. The socket is the one of `syncplay::ws`
//! (keep-alive, reconnect with backoff).
use super::message::Message;
use super::{App, Phase, View};
use crate::task::after;
use iced::Task;
use iced::futures::{SinkExt, Stream};
use nocturne_core::bridge;
use nocturne_core::catalog::Status;
use nocturne_core::live::{self, Refresh};
use nocturne_core::source::SourceId;
use nocturne_jellyfin_user::syncplay::ws::{self, SocketEvent};
use nocturne_jellyfin_user::syncplay::{Incoming, Live};
use nocturne_jellyfin_user::{Session, UserClient};
use std::hash::{Hash, Hasher};
use std::time::Instant;

/// What a server's socket reports.
#[derive(Clone, Debug)]
pub enum LiveIn {
    Up,
    Down,
    Ev(Live),
}

/// Identity of one socket: the subscription restarts when the server or the login changes.
struct Key {
    id: SourceId,
    url: String,
    session: Session,
}

impl Hash for Key {
    fn hash<H: Hasher>(&self, h: &mut H) {
        (self.id, &self.url, &self.session.access_token).hash(h);
    }
}

/// Stops the socket task when the subscription ends.
struct Abort(tokio::task::JoinHandle<()>);

impl Drop for Abort {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn feed(k: &Key) -> impl Stream<Item = Message> + use<> {
    let (id, url, session) = (k.id, k.url.clone(), k.session.clone());
    iced::stream::channel(
        32,
        async move |mut out: iced::futures::channel::mpsc::Sender<Message>| {
            let Ok(client) = UserClient::from_session(&url, &session) else {
                return;
            };
            let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
            let _job = Abort(bridge::spawn(ws::run(client, tx)));
            while let Some(e) = rx.recv().await {
                let m = match e {
                    SocketEvent::Connected => LiveIn::Up,
                    SocketEvent::Disconnected => LiveIn::Down,
                    SocketEvent::Message(Incoming::Live(l)) => LiveIn::Ev(l),
                    SocketEvent::Message(_) => continue,
                };
                if out.send(Message::Live(id, m)).await.is_err() {
                    return;
                }
            }
        },
    )
}

impl App {
    /// A socket for every source that is signed in and online (none in developer-token mode: no login there).
    pub(super) fn live_subscription(&self) -> iced::Subscription<Message> {
        if !matches!(self.phase, Phase::Ready) || self.dev {
            return iced::Subscription::none();
        }
        iced::Subscription::batch(
            self.sessions
                .iter()
                .filter(|(id, _)| {
                    self.catalog.slots.iter().any(|s| {
                        s.id == **id && !matches!(s.status, Status::Disabled | Status::SignedOut)
                    })
                })
                .map(|(id, (url, session))| {
                    iced::Subscription::run_with(
                        Key {
                            id: *id,
                            url: url.clone(),
                            session: session.clone(),
                        },
                        feed,
                    )
                }),
        )
    }

    pub(super) fn live_msg(&mut self, id: SourceId, m: LiveIn) -> Task<Message> {
        let before = self.scan;
        let mut events = vec![];
        match m {
            LiveIn::Up => {
                // Back after a drop: what happened meanwhile was missed, so read everything once.
                if self.live.connected(id) {
                    events = vec![Live::Library, Live::UserData];
                }
            }
            LiveIn::Down => self.live.disconnected(id),
            LiveIn::Ev(e) => events.push(e),
        }
        let mut tasks = vec![];
        let now = Instant::now();
        for e in events {
            if let Some(epoch) = self.live.on(id, e, now) {
                tasks.push(after(live::DEBOUNCE, Message::LiveDue(epoch)));
            }
        }
        self.scan = self.live.scanning();
        if before.is_none() && self.scan.is_some() {
            tasks.push(after(live::SCAN_TTL / 2, Message::LiveExpire));
        }
        self.scan_shown(before);
        Task::batch(tasks)
    }

    /// Scans that went quiet end; while one is shown the check repeats.
    pub(super) fn live_expire(&mut self) -> Task<Message> {
        let before = self.scan;
        self.live.expire(Instant::now());
        self.scan = self.live.scanning();
        self.scan_shown(before);
        if self.scan.is_some() {
            return after(live::SCAN_TTL / 2, Message::LiveExpire);
        }
        Task::none()
    }

    /// The header shows the percentage: rebuild its scene when the shown value changed.
    fn scan_shown(&mut self, before: Option<u8>) {
        #[cfg(feature = "theme-engine")]
        if before != self.scan {
            self.eng.dirty = true;
        }
        let _ = before;
    }

    pub(super) fn live_due(&mut self, epoch: u64) -> Task<Message> {
        // A playing video reports its own progress, which the server echoes: refresh after it closes.
        let blocked = self.player.is_some() || !matches!(self.phase, Phase::Ready);
        match self.live.due(epoch, blocked) {
            Some(r) => self.live_refresh(r),
            None => Task::none(),
        }
    }

    /// After playback closed: what came due meanwhile.
    pub(super) fn live_flush(&mut self) -> Task<Message> {
        match self.live.take_held() {
            Some(r) => self.live_refresh(r),
            None => Task::none(),
        }
    }

    /// Read again, in place (no skeletons, no scroll reset, nothing that has the keyboard).
    fn live_refresh(&mut self, r: Refresh) -> Task<Message> {
        if !matches!(self.phase, Phase::Ready) {
            return Task::none();
        }
        let mut tasks = vec![];
        if self.stack.first().is_some_and(|p| p.home.is_some()) {
            tasks.push(self.refresh_resume());
            if r.library {
                tasks.push(self.refresh_latest());
            }
        }
        match self.stack.last() {
            // A library page that is at its top is read again; one scrolled down keeps its place (a reload goes back to the top).
            Some(p)
                if p.view == View::Grid
                    && r.library
                    && p.br
                        .as_deref()
                        .is_some_and(|b| b.off < 8.0 && b.menu == super::browse::Menu::None) =>
            {
                tasks.push(self.reload_browse());
            }
            Some(p) if p.view == View::Detail => {
                let pid = p.pid;
                if let Some(d) = self
                    .stack
                    .last_mut()
                    .and_then(|p| p.det.as_deref_mut())
                    .filter(|d| !d.capturing())
                {
                    tasks.push(d.reload().map(move |m| Message::Detail(pid, m)));
                }
            }
            _ => {}
        }
        Task::batch(tasks)
    }
}
