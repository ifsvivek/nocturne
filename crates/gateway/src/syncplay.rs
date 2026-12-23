//! SyncPlay ("watch together") for the clients of this gateway (docs/dev/PARITY.md row 17). The message shapes are the ones `nocturne_jellyfin_user::syncplay` reads (docs/syncplay.md); the behaviour is this project's own design, no code is taken from Jellyfin.
//!
//! [`Group`] is a state machine without I/O: every method takes `now` (UTC milliseconds) and leaves its messages in an outbox. The rest of the file is the shell around it: routes, access checks, delivery to the members' sockets, the wait timer and the clean-up of members whose socket is gone. Everything lives in memory; nothing is sent to a server behind the gateway, whose own groups stay its own.
//!
//! How a group moves: a new item or a seek puts it in `Waiting` until every member reported `Ready` (or ignores waiting, or is offline), at most [`WAIT_MS`]; then it starts with an `Unpause` a little in the future, so all players start together. A member that stalls (`Buffering`) puts it back in `Waiting`. A member that is late (joined while playing, or missed the wait) gets the running command again when it reports `Ready` and catches up.
use crate::auth::{AuthCtx, random_bytes, random_hex, status_json};
use crate::idmap::Gid;
use crate::policy::{self, Account};
use crate::server::{Access, Routes};
use crate::sessions::Hub;
use crate::state::State;
use axum::body::Bytes;
use axum::extract::{Path, State as St};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json};
use nocturne_jellyfin_user::syncplay::{format_utc, now_ms};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

pub const MAX_GROUPS: usize = 50;
pub const MAX_MEMBERS: usize = 20;
pub const MAX_QUEUE: usize = 500;
/// How long a group waits for members that do not report `Ready`.
pub const WAIT_MS: i64 = 10_000;
/// How long a member without a socket stays in its group.
const GRACE_MS: u64 = 30_000;
/// A start is this far ahead at least, and twice the slowest member's latency when that is more.
const MIN_LEAD_MS: i64 = 500;
const MAX_LEAD_MS: i64 = 3_000;
const DEFAULT_PING_MS: i64 = 500;
/// A stalled member may pull the group back this far, so it does not have to skip.
const MAX_PULL_BACK: i64 = 10 * 1000 * TICKS_PER_MS;
const TICKS_PER_MS: i64 = 10_000;
const NAME_MAX: usize = 100;

/// Milliseconds with the seven fraction digits Jellyfin clients are used to (as [`crate::auth::iso`]).
pub(crate) fn utc(ms: i64) -> String {
    format_utc(ms as f64).replace('Z', "0000Z")
}

pub(crate) fn now() -> i64 {
    now_ms() as i64
}

fn nil_id() -> String {
    "0".repeat(32)
}

// ---------------------------------------------------------------- the state machine

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Waiting,
    Paused,
    Playing,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Idle => "Idle",
            Self::Waiting => "Waiting",
            Self::Paused => "Paused",
            Self::Playing => "Playing",
        }
    }
}

/// An item to queue: its gateway id and runtime in ticks, if known.
pub type NewItem = (String, Option<i64>);

/// What a member may ask of its group. Ids are in the 32-digit form.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    NewQueue {
        items: Vec<NewItem>,
        start: usize,
        ticks: i64,
    },
    Add {
        items: Vec<NewItem>,
        next: bool,
    },
    SetItem(String),
    Next(String),
    Previous(String),
    Remove {
        ids: Vec<String>,
        all: bool,
        playing_too: bool,
    },
    Move {
        id: String,
        to: usize,
    },
    Pause,
    Unpause,
    Stop,
    Seek(i64),
    Buffering {
        id: String,
        ticks: i64,
    },
    Ready {
        id: String,
        playing: bool,
    },
    Repeat(&'static str),
    Shuffle(bool),
    Ping(i64),
    IgnoreWait(bool),
}

/// The routes that carry an [`Op`], named by the last part of their path.
const OPS: [&str; 17] = [
    "/SyncPlay/SetNewQueue",
    "/SyncPlay/SetPlaylistItem",
    "/SyncPlay/RemoveFromPlaylist",
    "/SyncPlay/MovePlaylistItem",
    "/SyncPlay/Queue",
    "/SyncPlay/Unpause",
    "/SyncPlay/Pause",
    "/SyncPlay/Stop",
    "/SyncPlay/Seek",
    "/SyncPlay/Buffering",
    "/SyncPlay/Ready",
    "/SyncPlay/NextItem",
    "/SyncPlay/PreviousItem",
    "/SyncPlay/SetRepeatMode",
    "/SyncPlay/SetShuffleMode",
    "/SyncPlay/Ping",
    "/SyncPlay/SetIgnoreWait",
];

impl Op {
    /// From a request body with lower-case keys; `None`: a required field is missing or malformed.
    pub fn parse(name: &str, b: &Value) -> Option<Op> {
        let id = |k: &str| Some(Gid::parse(b[k].as_str()?)?.to_string());
        let ids = |k: &str| -> Option<Vec<String>> {
            b[k].as_array()?
                .iter()
                .map(|v| Some(Gid::parse(v.as_str()?)?.to_string()))
                .collect()
        };
        let items = |k: &str| -> Option<Vec<NewItem>> {
            let v = ids(k)?;
            (!v.is_empty()).then(|| v.into_iter().map(|i| (i, None)).collect())
        };
        let ticks = |k: &str| b[k].as_i64().unwrap_or(0).max(0);
        let flag = |k: &str| b[k].as_bool().unwrap_or(false);
        Some(match name {
            "SetNewQueue" => Op::NewQueue {
                items: items("playingqueue")?,
                start: ticks("playingitemposition") as usize,
                ticks: ticks("startpositionticks"),
            },
            "Queue" => Op::Add {
                items: items("itemids")?,
                next: b["mode"].as_str() == Some("QueueNext"),
            },
            "SetPlaylistItem" => Op::SetItem(id("playlistitemid")?),
            "NextItem" => Op::Next(id("playlistitemid")?),
            "PreviousItem" => Op::Previous(id("playlistitemid")?),
            "RemoveFromPlaylist" => Op::Remove {
                ids: ids("playlistitemids").unwrap_or_default(),
                all: flag("clearplaylist"),
                playing_too: flag("clearplayingitem"),
            },
            "MovePlaylistItem" => Op::Move {
                id: id("playlistitemid")?,
                to: usize::try_from(b["newindex"].as_i64()?).ok()?,
            },
            "Pause" => Op::Pause,
            "Unpause" => Op::Unpause,
            "Stop" => Op::Stop,
            "Seek" => Op::Seek(b["positionticks"].as_i64()?.max(0)),
            "Buffering" => Op::Buffering {
                id: id("playlistitemid")?,
                ticks: ticks("positionticks"),
            },
            "Ready" => Op::Ready {
                id: id("playlistitemid")?,
                playing: flag("isplaying"),
            },
            "SetRepeatMode" => Op::Repeat(match b["mode"].as_str()? {
                "RepeatOne" => "RepeatOne",
                "RepeatAll" => "RepeatAll",
                "RepeatNone" => "RepeatNone",
                _ => return None,
            }),
            "SetShuffleMode" => Op::Shuffle(match b["mode"].as_str()? {
                "Shuffle" => true,
                "Sorted" => false,
                _ => return None,
            }),
            // Some clients send a fraction.
            "Ping" => Op::Ping(b["ping"].as_f64()? as i64),
            "SetIgnoreWait" => Op::IgnoreWait(b["ignorewait"].as_bool()?),
            _ => return None,
        })
    }

    /// The `Reason` of the state updates this causes (`PlaybackRequestType`).
    fn reason(&self) -> &'static str {
        match self {
            Op::NewQueue { .. } => "Play",
            Op::Add { .. } => "Queue",
            Op::SetItem(_) => "SetPlaylistItem",
            Op::Next(_) => "NextItem",
            Op::Previous(_) => "PreviousItem",
            Op::Remove { .. } => "RemoveFromPlaylist",
            Op::Move { .. } => "MovePlaylistItem",
            Op::Pause => "Pause",
            Op::Unpause => "Unpause",
            Op::Stop => "Stop",
            Op::Seek(_) => "Seek",
            Op::Buffering { .. } => "Buffer",
            Op::Ready { .. } => "Ready",
            Op::Repeat(_) => "SetRepeatMode",
            Op::Shuffle(_) => "SetShuffleMode",
            Op::Ping(_) => "Ping",
            Op::IgnoreWait(_) => "IgnoreWait",
        }
    }
}

struct Member {
    /// The gateway token: one signed-in device.
    token: String,
    user: String,
    name: String,
    ping: i64,
    /// Has not reported `Ready` for the current item and position.
    pending: bool,
    ignore_wait: bool,
    /// No socket; never waited for.
    away: bool,
}

impl Member {
    fn holds(&self) -> bool {
        self.pending && !self.ignore_wait && !self.away
    }
}

struct Entry {
    /// `PlaylistItemId`.
    id: String,
    item: String,
    runtime: Option<i64>,
    /// Its place when not shuffled.
    ord: usize,
}

fn entry((item, runtime): NewItem, ord: usize) -> Entry {
    Entry {
        id: random_hex::<16>(),
        item,
        runtime,
        ord,
    }
}

/// A frame for one member's sockets.
#[derive(Clone, Debug, PartialEq)]
pub struct Out {
    pub token: String,
    /// `SyncPlayCommand` or `SyncPlayGroupUpdate`.
    pub kind: &'static str,
    pub data: Value,
}

/// `Data` of a `SyncPlayGroupUpdate` frame.
fn update(group: &str, kind: &str, data: Value) -> Value {
    json!({"GroupId": group, "Type": kind, "Data": data})
}

pub struct Group {
    pub id: String,
    name: String,
    members: Vec<Member>,
    /// In play order.
    queue: Vec<Entry>,
    current: usize,
    phase: Phase,
    /// The group is at `pos` ticks at server time `at` (and moves on from there while playing).
    pos: i64,
    at: i64,
    /// What follows `Waiting`: play or stay paused.
    resume: bool,
    /// When `Waiting` is given up.
    pub deadline: Option<i64>,
    /// The deadline a timer runs for.
    armed: Option<i64>,
    repeat: &'static str,
    shuffle: bool,
    /// `LastUpdate` of the newest queue message; strictly grows, clients drop anything older.
    queue_at: i64,
    changed: i64,
    out: Vec<Out>,
}

impl Group {
    pub fn new(name: String, now: i64) -> Self {
        Self {
            id: random_hex::<16>(),
            name,
            members: vec![],
            queue: vec![],
            current: 0,
            phase: Phase::Idle,
            pos: 0,
            at: now,
            resume: false,
            deadline: None,
            armed: None,
            repeat: "RepeatNone",
            shuffle: false,
            queue_at: 0,
            changed: now,
            out: vec![],
        }
    }

    /// `GroupInfoDto`.
    pub fn info(&self) -> Value {
        json!({
            "GroupId": self.id, "GroupName": self.name, "State": self.phase.name(),
            "Participants": self.members.iter().map(|m| &m.name).collect::<Vec<_>>(),
            "LastUpdatedAt": utc(self.changed),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.members.is_empty()
    }

    pub fn has(&self, token: &str) -> bool {
        self.members.iter().any(|m| m.token == token)
    }

    fn member(&mut self, token: &str) -> Option<&mut Member> {
        self.members.iter_mut().find(|m| m.token == token)
    }

    /// The messages since the last call, in order.
    pub fn take_out(&mut self) -> Vec<Out> {
        std::mem::take(&mut self.out)
    }

    fn current_id(&self) -> String {
        self.queue
            .get(self.current)
            .map_or_else(nil_id, |e| e.id.clone())
    }

    fn clamp(&self, ticks: i64) -> i64 {
        let end = self.queue.get(self.current).and_then(|e| e.runtime);
        ticks.clamp(0, end.unwrap_or(i64::MAX).max(0))
    }

    /// Where the group is at `now`.
    pub fn position(&self, now: i64) -> i64 {
        if self.phase != Phase::Playing {
            return self.pos;
        }
        let gone = (now - self.at).max(0).saturating_mul(TICKS_PER_MS);
        self.clamp(self.pos.saturating_add(gone))
    }

    // ---- messages; `to`: one member, or everyone

    fn send(&mut self, to: Option<&str>, kind: &'static str, data: Value) {
        for m in &self.members {
            if to.is_none_or(|t| t == m.token) {
                self.out.push(Out {
                    token: m.token.clone(),
                    kind,
                    data: data.clone(),
                });
            }
        }
    }

    fn tell(&mut self, to: Option<&str>, kind: &str, data: Value) {
        let d = update(&self.id, kind, data);
        self.send(to, "SyncPlayGroupUpdate", d);
    }

    /// `command` at the group's `at` and `pos`: sent again it is recognisably the same one.
    fn command(&mut self, to: Option<&str>, command: &str, now: i64) {
        let d = json!({
            "GroupId": self.id, "PlaylistItemId": self.current_id(), "Command": command,
            "When": utc(self.at), "PositionTicks": self.pos,
            // Never older than the queue it belongs to.
            "EmittedAt": utc(now.max(self.queue_at)),
        });
        self.send(to, "SyncPlayCommand", d);
    }

    /// The command that describes the state the group is in.
    fn repeat_command(&mut self, to: &str, now: i64) {
        match self.phase {
            Phase::Playing => self.command(Some(to), "Unpause", now),
            Phase::Paused => self.command(Some(to), "Pause", now),
            Phase::Idle | Phase::Waiting => {}
        }
    }

    fn send_queue(&mut self, to: Option<&str>, reason: &str, now: i64) {
        self.queue_at = now.max(self.queue_at + 1);
        let list: Vec<Value> = self
            .queue
            .iter()
            .map(|e| json!({"ItemId": e.item, "PlaylistItemId": e.id}))
            .collect();
        let index = if self.queue.is_empty() {
            -1
        } else {
            self.current as i64
        };
        let d = json!({
            "Reason": reason, "LastUpdate": utc(self.queue_at), "Playlist": list, "PlayingItemIndex": index,
            "StartPositionTicks": self.position(self.queue_at), "IsPlaying": self.phase == Phase::Playing,
            "ShuffleMode": if self.shuffle { "Shuffle" } else { "Sorted" }, "RepeatMode": self.repeat,
        });
        self.tell(to, "PlayQueue", d);
    }

    fn send_state(&mut self, to: Option<&str>, reason: &str) {
        let d = json!({"State": self.phase.name(), "Reason": reason});
        self.tell(to, "StateUpdate", d);
    }

    // ---- transitions

    fn enter(&mut self, phase: Phase, reason: &str, now: i64) {
        self.phase = phase;
        self.changed = now;
        if phase != Phase::Waiting {
            self.deadline = None;
        }
        self.send_state(None, reason);
    }

    fn hold(&mut self, resume: bool, reason: &str, now: i64) {
        self.resume = resume;
        self.deadline = Some(now + WAIT_MS);
        self.enter(Phase::Waiting, reason, now);
    }

    /// `Waiting` is over: start together a moment from now, or stay paused.
    fn go(&mut self, reason: &str, now: i64) {
        if self.resume {
            let slowest = self
                .members
                .iter()
                .filter(|m| !m.away && !m.ignore_wait)
                .map(|m| m.ping)
                .max();
            self.at = now + (2 * slowest.unwrap_or(0)).clamp(MIN_LEAD_MS, MAX_LEAD_MS);
            self.command(None, "Unpause", now);
            self.enter(Phase::Playing, reason, now);
        } else {
            self.at = now;
            self.command(None, "Pause", now);
            self.enter(Phase::Paused, reason, now);
        }
    }

    fn everyone_pending(&mut self) {
        self.members.iter_mut().for_each(|m| m.pending = true);
    }

    /// Put everyone on entry `i` and start once they have loaded it.
    fn load(&mut self, i: usize, ticks: i64, queue_reason: &str, reason: &str, now: i64) {
        self.current = i;
        self.phase = Phase::Waiting;
        self.pos = self.clamp(ticks);
        self.at = now;
        self.everyone_pending();
        self.send_queue(None, queue_reason, now);
        self.hold(true, reason, now);
    }

    fn stop(&mut self, reason: &str, now: i64) {
        self.pos = 0;
        self.at = now;
        self.command(None, "Stop", now);
        self.enter(Phase::Idle, reason, now);
    }

    /// The same item again: clients load an entry only when its id is new to them.
    fn renew(&mut self, i: usize) {
        self.queue[i].id = random_hex::<16>();
    }

    /// Next or previous, once per entry however many members ask.
    fn step(&mut self, from: &str, forward: bool, reason: &str, now: i64) {
        if self.queue.is_empty() || from != self.current_id() {
            return;
        }
        let (i, last) = (self.current, self.queue.len() - 1);
        let to = match (self.repeat, forward) {
            ("RepeatOne", _) => i,
            ("RepeatAll", true) if i == last => 0,
            ("RepeatAll", false) if i == 0 => last,
            (_, true) if i == last => return self.stop(reason, now),
            (_, false) if i == 0 => return,
            (_, true) => i + 1,
            (_, false) => i - 1,
        };
        if to == i {
            self.renew(i);
        }
        let q = if forward { "NextItem" } else { "PreviousItem" };
        self.load(to, 0, q, reason, now);
    }

    /// After an edit that kept the playing entry `id`: point at it again and note the order.
    fn edited(&mut self, id: &str) {
        self.current = self.queue.iter().position(|e| e.id == id).unwrap_or(0);
        if !self.shuffle {
            self.queue
                .iter_mut()
                .enumerate()
                .for_each(|(i, e)| e.ord = i);
        }
    }

    /// Someone comes in (or comes back: then nobody else is told).
    pub fn join(&mut self, token: &str, user: &str, name: &str, now: i64) {
        let back = self.has(token);
        self.members.retain(|m| m.token != token);
        self.changed = now;
        if !back {
            self.tell(None, "UserJoined", json!(name));
        }
        self.members.push(Member {
            token: token.into(),
            user: user.into(),
            name: name.into(),
            ping: DEFAULT_PING_MS,
            pending: self.phase != Phase::Idle,
            ignore_wait: false,
            away: false,
        });
        let info = self.info();
        self.tell(Some(token), "GroupJoined", info);
        if !self.queue.is_empty() && self.phase != Phase::Idle {
            self.send_queue(Some(token), "NewPlaylist", now);
        }
        self.send_state(Some(token), "Play");
    }

    pub fn leave(&mut self, token: &str, now: i64) {
        let Some(name) = self.member(token).map(|m| m.name.clone()) else {
            return;
        };
        let id = json!(self.id);
        self.tell(Some(token), "GroupLeft", id);
        self.members.retain(|m| m.token != token);
        self.changed = now;
        self.tell(None, "UserLeft", json!(name));
        self.settle("Ready", now);
    }

    /// The member's last socket closed: it is not waited for.
    pub fn away(&mut self, token: &str, now: i64) {
        if let Some(m) = self.member(token) {
            m.away = true;
            self.settle("Ready", now);
        }
    }

    /// [`WAIT_MS`] are over: go on without the members that are not ready. They stay pending and catch up when they are.
    pub fn expire(&mut self, now: i64) {
        if self.phase == Phase::Waiting {
            self.go("Ready", now);
        }
    }

    fn settle(&mut self, reason: &str, now: i64) {
        if self.phase == Phase::Waiting
            && !self.members.is_empty()
            && !self.members.iter().any(Member::holds)
        {
            self.go(reason, now);
        }
    }

    /// A request of the member `token`.
    pub fn apply(&mut self, token: &str, op: Op, now: i64) {
        let Some(m) = self.member(token) else { return };
        if std::mem::take(&mut m.away) && !self.queue.is_empty() && self.phase != Phase::Idle {
            // Back after a lost socket: messages were missed.
            self.send_queue(Some(token), "SetCurrentItem", now);
            self.send_state(Some(token), "Play");
            self.repeat_command(token, now);
        }
        let reason = op.reason();
        let idle = self.phase == Phase::Idle;
        match op {
            Op::NewQueue {
                items,
                start,
                ticks,
            } => {
                if items.is_empty() {
                    return;
                }
                self.queue = items
                    .into_iter()
                    .enumerate()
                    .map(|(i, x)| entry(x, i))
                    .collect();
                let mut first = start.min(self.queue.len() - 1);
                if self.shuffle {
                    self.shuffle_around(first);
                    first = 0;
                }
                self.load(first, ticks, "NewPlaylist", reason, now);
            }
            Op::Add { items, .. } if self.queue.is_empty() => {
                return self.apply(
                    token,
                    Op::NewQueue {
                        items,
                        start: 0,
                        ticks: 0,
                    },
                    now,
                );
            }
            Op::Add { items, next } => {
                let cur = self.current_id();
                let ord = self.queue.iter().map(|e| e.ord + 1).max().unwrap_or(0);
                let new = items
                    .into_iter()
                    .enumerate()
                    .map(|(i, x)| entry(x, ord + i));
                let at = if next {
                    self.current + 1
                } else {
                    self.queue.len()
                };
                self.queue.splice(at..at, new);
                self.edited(&cur);
                self.send_queue(None, if next { "QueueNext" } else { "Queue" }, now);
            }
            Op::SetItem(id) => {
                if let Some(i) = self.queue.iter().position(|e| e.id == id) {
                    if i == self.current {
                        self.renew(i);
                    }
                    self.load(i, 0, "SetCurrentItem", reason, now);
                }
            }
            Op::Next(id) => self.step(&id, true, reason, now),
            Op::Previous(id) => self.step(&id, false, reason, now),
            Op::Remove {
                ids,
                all,
                playing_too,
            } => {
                let cur = self.current_id();
                let gone = |e: &Entry| {
                    if e.id == cur && all {
                        playing_too
                    } else {
                        all || ids.contains(&e.id)
                    }
                };
                let before = self.queue[..self.current.min(self.queue.len())]
                    .iter()
                    .filter(|e| !gone(e))
                    .count();
                let len = self.queue.len();
                self.queue.retain(|e| !gone(e));
                if self.queue.len() == len {
                    return;
                }
                if self.queue.iter().any(|e| e.id == cur) {
                    self.edited(&cur);
                    self.send_queue(None, "RemoveItems", now);
                } else if self.queue.is_empty() {
                    self.current = 0;
                    self.stop(reason, now);
                    self.send_queue(None, "RemoveItems", now);
                } else {
                    // The entry after the removed one takes over.
                    let i = before.min(self.queue.len() - 1);
                    let id = self.queue[i].id.clone();
                    self.edited(&id);
                    if idle {
                        self.send_queue(None, "RemoveItems", now);
                    } else {
                        self.load(i, 0, "RemoveItems", reason, now);
                    }
                }
            }
            Op::Move { id, to } => {
                let cur = self.current_id();
                if let Some(i) = self.queue.iter().position(|e| e.id == id) {
                    let e = self.queue.remove(i);
                    self.queue.insert(to.min(self.queue.len()), e);
                    self.edited(&cur);
                    self.send_queue(None, "MoveItem", now);
                }
            }
            Op::Pause => match self.phase {
                Phase::Playing | Phase::Waiting => {
                    self.pos = self.position(now);
                    self.at = now;
                    self.command(None, "Pause", now);
                    self.enter(Phase::Paused, reason, now);
                }
                _ => self.repeat_command(token, now),
            },
            Op::Unpause => match self.phase {
                Phase::Idle if self.queue.is_empty() => {}
                Phase::Idle => self.load(self.current, 0, "NewPlaylist", reason, now),
                Phase::Waiting => self.resume = true,
                Phase::Paused => self.hold(true, reason, now),
                Phase::Playing => self.repeat_command(token, now),
            },
            Op::Stop if idle => {}
            Op::Stop => self.stop(reason, now),
            Op::Seek(_) if idle => {}
            Op::Seek(ticks) => {
                let resume = match self.phase {
                    Phase::Waiting => self.resume,
                    p => p == Phase::Playing,
                };
                self.pos = self.clamp(ticks);
                self.at = now;
                self.everyone_pending();
                self.command(None, "Seek", now);
                self.hold(resume, reason, now);
            }
            Op::Buffering { .. } | Op::Ready { .. } if idle => {}
            Op::Buffering { id, .. } | Op::Ready { id, .. } if id != self.current_id() => {
                // It is on another entry than the group.
                self.send_queue(Some(token), "SetCurrentItem", now);
            }
            Op::Buffering { ticks, .. } => {
                let holds = self.member(token).is_some_and(|m| {
                    m.pending = true;
                    m.holds()
                });
                if self.phase == Phase::Playing && holds {
                    let here = self.position(now);
                    self.pos = if (here - MAX_PULL_BACK..=here).contains(&ticks) {
                        ticks
                    } else {
                        here
                    };
                    self.at = now;
                    // Not to the member that stalls: it already stands still and has to go on loading.
                    let others: Vec<String> = self
                        .members
                        .iter()
                        .filter(|m| m.token != token)
                        .map(|m| m.token.clone())
                        .collect();
                    for t in others {
                        self.command(Some(&t), "Pause", now);
                    }
                    self.hold(true, reason, now);
                }
            }
            Op::Ready { playing, .. } => {
                let late = self
                    .member(token)
                    .is_some_and(|m| std::mem::take(&mut m.pending));
                // Clients also report Ready after every start they carried out; only one that is out of step gets the command again.
                let lost = match self.phase {
                    Phase::Playing => late || (!playing && now > self.at + 1000),
                    Phase::Paused => late || playing,
                    _ => false,
                };
                if lost {
                    self.repeat_command(token, now);
                }
            }
            Op::Repeat(mode) => {
                self.repeat = mode;
                self.send_queue(None, "RepeatMode", now);
            }
            Op::Shuffle(on) => {
                if on != self.shuffle && !self.queue.is_empty() {
                    let cur = self.current_id();
                    if on {
                        self.shuffle_around(self.current);
                    } else {
                        self.queue.sort_by_key(|e| e.ord);
                    }
                    self.current = self.queue.iter().position(|e| e.id == cur).unwrap_or(0);
                }
                self.shuffle = on;
                self.send_queue(None, "ShuffleMode", now);
            }
            Op::Ping(ms) => {
                if let Some(m) = self.member(token) {
                    m.ping = ms.clamp(0, MAX_LEAD_MS);
                }
            }
            Op::IgnoreWait(on) => {
                if let Some(m) = self.member(token) {
                    m.ignore_wait = on;
                }
            }
        }
        self.settle(reason, now);
    }

    /// Entry `i` first, the others in random order behind it.
    fn shuffle_around(&mut self, i: usize) {
        let first = self.queue.remove(i);
        self.queue.sort_by_cached_key(|_| random_bytes::<8>());
        self.queue.insert(0, first);
    }
}

// ---------------------------------------------------------------- the shell

/// All groups of this gateway, by id.
pub struct Groups {
    map: Mutex<HashMap<String, Group>>,
    /// How long a member without a socket stays (tests shorten it).
    pub grace_ms: AtomicU64,
}

impl Default for Groups {
    fn default() -> Self {
        Self {
            map: Mutex::default(),
            grace_ms: AtomicU64::new(GRACE_MS),
        }
    }
}

/// Whether this account may take part. A guest, whose role keeps nothing, may not; the same test as for playlists.
fn may_sync(a: &Account) -> bool {
    a.history
}

/// `UserPolicy.SyncPlayAccess`.
pub fn access(a: &Account) -> &'static str {
    if may_sync(a) {
        "CreateAndJoinGroups"
    } else {
        "None"
    }
}

/// Send what the group has to say and start its wait timer. Called with the group locked, so every member gets the messages in the same order.
fn flush(st: &State, g: &mut Group) {
    let hub = st.ext::<Hub>();
    for o in g.take_out() {
        hub.deliver(&o.token, &crate::ws::frame(o.kind, o.data));
    }
    if let Some(d) = g.deadline
        && g.armed != Some(d)
    {
        g.armed = Some(d);
        let (st, id) = (st.clone(), g.id.clone());
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(WAIT_MS as u64)).await;
            let groups = st.ext::<Groups>();
            let mut map = groups.map.lock().unwrap();
            // Another deadline: that wait ended and this timer is not the one of the present wait.
            if let Some(g) = map.get_mut(&id).filter(|g| g.deadline == Some(d)) {
                g.expire(now());
                flush(&st, g);
            }
        });
    }
}

/// Take the token out of the groups it is in, except `keep`. `false`: it was in none.
fn leave_all(
    st: &State,
    map: &mut HashMap<String, Group>,
    token: &str,
    keep: Option<&str>,
) -> bool {
    let mut found = false;
    map.retain(|id, g| {
        if keep != Some(id.as_str()) && g.has(token) {
            found = true;
            g.leave(token, now());
            flush(st, g);
        }
        !g.is_empty()
    });
    found
}

/// A socket of the token closed. Without another one its group stops waiting for it, and drops it when it does not come back.
pub fn socket_closed(st: &State, token: &str) {
    if st.ext::<Hub>().online(token) {
        return;
    }
    let groups = st.ext::<Groups>();
    {
        let mut map = groups.map.lock().unwrap();
        let Some(g) = map.values_mut().find(|g| g.has(token)) else {
            return;
        };
        g.away(token, now());
        flush(st, g);
    }
    let (st, token) = (st.clone(), token.to_string());
    let grace = Duration::from_millis(groups.grace_ms.load(Ordering::Relaxed));
    tokio::spawn(async move {
        tokio::time::sleep(grace).await;
        if !st.ext::<Hub>().online(&token) {
            leave_all(&st, &mut groups.map.lock().unwrap(), &token, None);
        }
    });
}

/// A group update for the caller alone, outside any group's own messages.
fn notice(st: &State, ctx: &AuthCtx, group: &str, kind: &str) {
    let data = if kind == "NotInGroup" { "" } else { group };
    st.ext::<Hub>().deliver(
        &ctx.token_id,
        &crate::ws::frame("SyncPlayGroupUpdate", update(group, kind, json!(data))),
    );
}

fn no_content() -> Response {
    StatusCode::NO_CONTENT.into_response()
}

fn bad(msg: &str) -> Response {
    status_json(StatusCode::BAD_REQUEST, msg)
}

/// The checks every changing route starts with: the rate limit, then the right to use SyncPlay.
fn refuse(st: &State, ctx: &AuthCtx) -> Option<Response> {
    if !st.limits.command.allow(&ctx.token_id, Instant::now()) {
        return Some(status_json(
            StatusCode::TOO_MANY_REQUESTS,
            "Too many requests",
        ));
    }
    if policy::current().is_none_or(|a| may_sync(&a)) {
        return None;
    }
    notice(st, ctx, &nil_id(), "LibraryAccessDenied");
    Some(status_json(
        StatusCode::FORBIDDEN,
        "Watching together is not allowed for this user",
    ))
}

/// The items' runtimes when the current account can see all of them, else `None`.
async fn visible(st: &State, items: &[String]) -> Option<Vec<Option<i64>>> {
    let mut out = Vec::with_capacity(items.len());
    for part in items.chunks(16) {
        let futs = part
            .iter()
            .map(|i| {
                let (st, gid) = (st.clone(), Gid::parse(i));
                async move { crate::items::detail(&st, gid?, None).await }
            })
            .collect();
        for d in crate::items::fan_out(futs).await {
            out.push(d?["RunTimeTicks"].as_i64());
        }
    }
    // A lookup that did not finish is not a yes.
    (out.len() == items.len()).then_some(out)
}

/// Whether every one of these accounts can see all of `items`.
async fn visible_to(st: &State, users: HashSet<String>, items: &[String]) -> bool {
    for u in users {
        // An account that is gone cannot watch anything: it does not decide for the others.
        let Some(a) = st.account(&u) else { continue };
        let limited = a.sources.is_some()
            || a.max_age.is_some()
            || !a.allow_unrated
            || !a.blocked_tags.is_empty()
            || !a.allowed_tags.is_empty();
        if limited && policy::scope(a, visible(st, items)).await.is_none() {
            return false;
        }
    }
    true
}

/// One route of [`OPS`].
async fn request(st: State, ctx: AuthCtx, name: &'static str, body: Bytes) -> Response {
    if let Some(r) = refuse(&st, &ctx) {
        return r;
    }
    let body = crate::jsonbody::parse_value(&body).unwrap_or(Value::Null);
    let Some(mut op) = Op::parse(name, &body) else {
        return bad("Invalid request");
    };
    let groups = st.ext::<Groups>();
    let mine = {
        let map = groups.map.lock().unwrap();
        map.values().find(|g| g.has(&ctx.token_id)).map(|g| {
            let users = g.members.iter().map(|m| m.user.clone());
            (
                g.id.clone(),
                users.filter(|u| *u != ctx.user).collect::<HashSet<_>>(),
            )
        })
    };
    let Some((id, others)) = mine else {
        notice(&st, &ctx, &nil_id(), "NotInGroup");
        return no_content();
    };
    let mut adding = 0;
    if let Op::NewQueue { items, .. } | Op::Add { items, .. } = &mut op {
        if items.len() > MAX_QUEUE {
            return bad("Too many items");
        }
        let ids: Vec<String> = items.iter().map(|i| i.0.clone()).collect();
        // ponytail: checked for the members of this moment; someone who joins during the check gets the ids of the queue, not the items (every item route checks again).
        let Some(runtimes) = visible(&st, &ids).await else {
            notice(&st, &ctx, &id, "LibraryAccessDenied");
            return no_content();
        };
        if !visible_to(&st, others, &ids).await {
            notice(&st, &ctx, &id, "LibraryAccessDenied");
            return no_content();
        }
        for (i, r) in items.iter_mut().zip(runtimes) {
            i.1 = r;
        }
        if name == "Queue" {
            adding = items.len();
        }
    }
    let mut map = groups.map.lock().unwrap();
    let Some(g) = map.get_mut(&id).filter(|g| g.has(&ctx.token_id)) else {
        notice(&st, &ctx, &nil_id(), "NotInGroup");
        return no_content();
    };
    if adding > 0 && g.queue.len() + adding > MAX_QUEUE {
        return bad("The queue is full");
    }
    g.apply(&ctx.token_id, op, now());
    flush(&st, g);
    no_content()
}

/// The caller becomes a member of `g`, which is about to be (or stays) in the map.
fn enter(st: &State, ctx: &AuthCtx, g: &mut Group) {
    let me = crate::auth::me_account(st);
    g.join(&ctx.token_id, &me.id, &me.name, now());
    flush(st, g);
}

/// `POST /SyncPlay/New`
async fn create(St(st): St<State>, Extension(ctx): Extension<AuthCtx>, body: Bytes) -> Response {
    if let Some(r) = refuse(&st, &ctx) {
        return r;
    }
    let body = crate::jsonbody::parse_value(&body).unwrap_or(Value::Null);
    let name: String = body["groupname"]
        .as_str()
        .unwrap_or("")
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(NAME_MAX)
        .collect();
    if name.is_empty() {
        return bad("A group needs a name");
    }
    let info = {
        let groups = st.ext::<Groups>();
        let mut map = groups.map.lock().unwrap();
        leave_all(&st, &mut map, &ctx.token_id, None);
        if map.len() >= MAX_GROUPS {
            return status_json(StatusCode::CONFLICT, "Too many groups");
        }
        let mut g = Group::new(name, now());
        enter(&st, &ctx, &mut g);
        let info = g.info();
        map.insert(g.id.clone(), g);
        info
    };
    // A client without a socket hears nothing: it is dropped again unless it opens one.
    socket_closed(&st, &ctx.token_id);
    Json(info).into_response()
}

/// `POST /SyncPlay/Join`
async fn join(St(st): St<State>, Extension(ctx): Extension<AuthCtx>, body: Bytes) -> Response {
    if let Some(r) = refuse(&st, &ctx) {
        return r;
    }
    let body = crate::jsonbody::parse_value(&body).unwrap_or(Value::Null);
    let Some(id) = body["groupid"].as_str().and_then(Gid::parse) else {
        return bad("GroupId is missing");
    };
    let id = id.to_string();
    let groups = st.ext::<Groups>();
    let queue = groups
        .map
        .lock()
        .unwrap()
        .get(&id)
        .map(|g| g.queue.iter().map(|e| e.item.clone()).collect::<Vec<_>>());
    let Some(queue) = queue else {
        notice(&st, &ctx, &id, "GroupDoesNotExist");
        return no_content();
    };
    if !visible_to(&st, HashSet::from([ctx.user.clone()]), &queue).await {
        notice(&st, &ctx, &id, "LibraryAccessDenied");
        return no_content();
    }
    {
        let mut map = groups.map.lock().unwrap();
        match map.get(&id) {
            None => {
                notice(&st, &ctx, &id, "GroupDoesNotExist");
                return no_content();
            }
            Some(g) if g.members.len() >= MAX_MEMBERS && !g.has(&ctx.token_id) => {
                return status_json(StatusCode::CONFLICT, "That group is full");
            }
            Some(_) => {}
        }
        leave_all(&st, &mut map, &ctx.token_id, Some(&id));
        if let Some(g) = map.get_mut(&id) {
            enter(&st, &ctx, g);
        }
    }
    socket_closed(&st, &ctx.token_id);
    no_content()
}

/// `POST /SyncPlay/Leave`: always allowed.
async fn leave(St(st): St<State>, Extension(ctx): Extension<AuthCtx>) -> Response {
    let groups = st.ext::<Groups>();
    let found = leave_all(&st, &mut groups.map.lock().unwrap(), &ctx.token_id, None);
    if !found {
        notice(&st, &ctx, &nil_id(), "NotInGroup");
    }
    no_content()
}

/// The groups the caller may see: its own, and those whose current item its account can see.
async fn listed(st: &State, ctx: &AuthCtx, only: Option<&str>) -> Vec<Value> {
    if policy::current().is_some_and(|a| !may_sync(&a)) {
        return vec![];
    }
    let mut all: Vec<(String, Value, Vec<String>)> = {
        let groups = st.ext::<Groups>();
        let map = groups.map.lock().unwrap();
        map.values()
            .filter(|g| only.is_none_or(|o| o == g.id))
            .map(|g| {
                let item = g.queue.get(g.current).filter(|_| !g.has(&ctx.token_id));
                let item = item.map(|e| e.item.clone()).into_iter().collect();
                (g.name.clone(), g.info(), item)
            })
            .collect()
    };
    all.sort_by(|a, b| a.0.cmp(&b.0));
    let mut out = vec![];
    for (_, info, item) in all {
        if visible_to(st, HashSet::from([ctx.user.clone()]), &item).await {
            out.push(info);
        }
    }
    out
}

/// `GET /SyncPlay/List`
async fn list(St(st): St<State>, Extension(ctx): Extension<AuthCtx>) -> Response {
    Json(listed(&st, &ctx, None).await).into_response()
}

/// `GET /SyncPlay/{id}`
async fn group(
    St(st): St<State>,
    Extension(ctx): Extension<AuthCtx>,
    Path(id): Path<String>,
) -> Response {
    let Some(id) = Gid::parse(&id).map(|g| g.to_string()) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    match listed(&st, &ctx, Some(&id)).await.pop() {
        Some(info) => Json(info).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

pub fn routes(r: Routes) -> Routes {
    let r = r
        .add("/SyncPlay/List", Access::Auth, get(list))
        .add("/SyncPlay/{id}", Access::Auth, get(group))
        .add("/SyncPlay/New", Access::Auth, post(create))
        .add("/SyncPlay/Join", Access::Auth, post(join))
        .add("/SyncPlay/Leave", Access::Auth, post(leave));
    OPS.into_iter().fold(r, |r, path| {
        let name = path.trim_start_matches("/SyncPlay/");
        r.add(
            path,
            Access::Auth,
            post(
                move |St(st): St<State>, Extension(ctx): Extension<AuthCtx>, body: Bytes| {
                    request(st, ctx, name, body)
                },
            ),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000_000;

    /// `ab Pause@1500`: who gets what, in order; one line per message, neighbours with the same message joined. Positions in ms.
    fn show(out: Vec<Out>) -> Vec<String> {
        let mut v: Vec<(String, String)> = vec![];
        for o in out {
            let d = &o.data;
            let what = if o.kind == "SyncPlayCommand" {
                let ms = d["PositionTicks"].as_i64().unwrap() / TICKS_PER_MS;
                format!("{}@{ms}", d["Command"].as_str().unwrap())
            } else {
                let x = &d["Data"];
                match d["Type"].as_str().unwrap() {
                    "StateUpdate" => format!("={}", x["State"].as_str().unwrap()),
                    "PlayQueue" => format!(
                        "queue {} {}/{}",
                        x["Reason"].as_str().unwrap(),
                        x["PlayingItemIndex"],
                        x["Playlist"].as_array().unwrap().len()
                    ),
                    k => k.to_string(),
                }
            };
            match v.last_mut() {
                Some((who, w)) if *w == what => who.push_str(&o.token),
                _ => v.push((o.token, what)),
            }
        }
        v.into_iter().map(|(a, b)| format!("{a} {b}")).collect()
    }

    fn items(n: usize) -> Vec<NewItem> {
        (0..n)
            .map(|i| (format!("{i:032x}"), Some(60_000 * TICKS_PER_MS)))
            .collect()
    }

    /// Members a and b on the first of `n` one-minute items, playing since `T`.
    fn playing(n: usize) -> Group {
        let t = T - 5_000;
        let mut g = Group::new("g".into(), t);
        g.join("a", "ua", "alice", t);
        g.join("b", "ub", "bob", t);
        let q = Op::NewQueue {
            items: items(n),
            start: 0,
            ticks: 0,
        };
        g.apply("a", q, t);
        ready(&mut g, "a", t);
        ready(&mut g, "b", T - 2 * DEFAULT_PING_MS);
        assert_eq!((g.phase, g.at), (Phase::Playing, T));
        g.take_out();
        g
    }

    fn ready(g: &mut Group, who: &str, t: i64) {
        let id = g.current_id();
        g.apply(who, Op::Ready { id, playing: false }, t);
    }

    fn stall(g: &mut Group, who: &str, ms: i64, t: i64) {
        let id = g.current_id();
        let ticks = ms * TICKS_PER_MS;
        g.apply(who, Op::Buffering { id, ticks }, t);
    }

    #[test]
    fn create_join_load_and_start_together() {
        let mut g = Group::new("g".into(), T);
        g.join("a", "ua", "alice", T);
        assert_eq!(show(g.take_out()), ["a GroupJoined", "a =Idle"]);
        g.join("b", "ub", "bob", T);
        assert_eq!(
            show(g.take_out()),
            ["a UserJoined", "b GroupJoined", "b =Idle"]
        );
        let q = Op::NewQueue {
            items: items(3),
            start: 1,
            ticks: 5 * 1000 * TICKS_PER_MS,
        };
        g.apply("a", q, T);
        assert_eq!(
            show(g.take_out()),
            ["ab queue NewPlaylist 1/3", "ab =Waiting"]
        );
        ready(&mut g, "a", T + 100);
        assert!(g.take_out().is_empty(), "bob is still loading");
        ready(&mut g, "b", T + 200);
        let out = g.take_out();
        assert_eq!(out[0].data["When"], out[1].data["When"]);
        assert_eq!(out[0].data["When"], utc(T + 200 + 2 * DEFAULT_PING_MS));
        assert_eq!(out[0].data["EmittedAt"], utc(T + 200));
        assert_eq!(show(out), ["ab Unpause@5000", "ab =Playing"]);
        assert_eq!(g.deadline, None);
    }

    /// One request 10 s into playback (alice asks, both were ready): the messages and the phase after it.
    #[test]
    fn requests_while_playing() {
        let first = |g: &Group| g.queue[0].id.clone();
        type Make = fn(&str) -> Op;
        let table: [(&str, Make, &[&str], Phase); 11] = [
            (
                "pause",
                |_| Op::Pause,
                &["ab Pause@10000", "ab =Paused"],
                Phase::Paused,
            ),
            (
                "unpause again",
                |_| Op::Unpause,
                &["a Unpause@0"],
                Phase::Playing,
            ),
            (
                "seek",
                |_| Op::Seek(30_000 * TICKS_PER_MS),
                &["ab Seek@30000", "ab =Waiting"],
                Phase::Waiting,
            ),
            (
                "seek past the end",
                |_| Op::Seek(i64::MAX),
                &["ab Seek@60000", "ab =Waiting"],
                Phase::Waiting,
            ),
            (
                "stop",
                |_| Op::Stop,
                &["ab Stop@0", "ab =Idle"],
                Phase::Idle,
            ),
            (
                "next",
                |id| Op::Next(id.into()),
                &["ab queue NextItem 1/2", "ab =Waiting"],
                Phase::Waiting,
            ),
            (
                "next from another entry",
                |_| Op::Next(nil_id()),
                &[],
                Phase::Playing,
            ),
            (
                "previous at the first",
                |id| Op::Previous(id.into()),
                &[],
                Phase::Playing,
            ),
            (
                "the playing entry removed",
                |id| Op::Remove {
                    ids: vec![id.into()],
                    all: false,
                    playing_too: false,
                },
                &["ab queue RemoveItems 0/1", "ab =Waiting"],
                Phase::Waiting,
            ),
            (
                "all but the playing entry removed",
                |_| Op::Remove {
                    ids: vec![],
                    all: true,
                    playing_too: false,
                },
                &["ab queue RemoveItems 0/1"],
                Phase::Playing,
            ),
            (
                "the playing entry moved",
                |id| Op::Move {
                    id: id.into(),
                    to: 1,
                },
                &["ab queue MoveItem 1/2"],
                Phase::Playing,
            ),
        ];
        for (what, op, want, phase) in table {
            let mut g = playing(2);
            let id = first(&g);
            g.apply("a", op(&id), T + 10_000);
            assert_eq!(show(g.take_out()), want, "{what}");
            assert_eq!(g.phase, phase, "{what}");
        }
    }

    #[test]
    fn a_seek_waits_for_everyone_and_keeps_a_paused_group_paused() {
        let mut g = playing(1);
        g.apply("a", Op::Pause, T + 1_000);
        g.apply("b", Op::Seek(20_000 * TICKS_PER_MS), T + 2_000);
        g.take_out();
        ready(&mut g, "a", T + 2_100);
        assert!(g.take_out().is_empty());
        ready(&mut g, "b", T + 2_200);
        assert_eq!(show(g.take_out()), ["ab Pause@20000", "ab =Paused"]);
        g.apply("a", Op::Unpause, T + 3_000);
        assert_eq!(
            show(g.take_out()),
            ["ab =Waiting", "ab Unpause@20000", "ab =Playing"],
            "nobody is pending: it starts at once"
        );
    }

    #[test]
    fn a_stall_pauses_the_others_and_ready_resumes() {
        let mut g = playing(1);
        stall(&mut g, "b", 9_000, T + 10_000);
        assert_eq!(show(g.take_out()), ["a Pause@9000", "ab =Waiting"]);
        ready(&mut g, "b", T + 12_000);
        assert_eq!(show(g.take_out()), ["ab Unpause@9000", "ab =Playing"]);
        // A position far from the group's is not followed.
        stall(&mut g, "a", 0, T + 33_000);
        assert_eq!(show(g.take_out())[0], "b Pause@29000");
    }

    #[test]
    fn the_wait_ends_without_the_silent_member_who_catches_up() {
        let mut g = playing(1);
        g.apply("a", Op::Seek(0), T);
        g.take_out();
        ready(&mut g, "a", T + 10);
        assert_eq!(g.deadline, Some(T + WAIT_MS));
        g.expire(T + WAIT_MS);
        let out = g.take_out();
        let started = out[0].data["When"].clone();
        assert_eq!(show(out), ["ab Unpause@0", "ab =Playing"]);
        ready(&mut g, "b", T + WAIT_MS + 4_000);
        let out = g.take_out();
        assert_eq!(out[0].data["When"], started, "the same command again");
        assert_eq!(show(out), ["b Unpause@0"]);
        // What clients report after a start they carried out has no answer.
        let id = g.current_id();
        g.apply("b", Op::Ready { id, playing: true }, T + WAIT_MS + 5_000);
        assert!(g.take_out().is_empty());
    }

    #[test]
    fn members_that_ignore_waiting_or_are_offline_hold_nobody() {
        let mut g = playing(1);
        g.apply("a", Op::Seek(0), T);
        ready(&mut g, "a", T);
        g.take_out();
        g.apply("b", Op::IgnoreWait(true), T + 1);
        assert_eq!(show(g.take_out()), ["ab Unpause@0", "ab =Playing"]);
        g.apply("b", Op::IgnoreWait(false), T + 2);
        g.apply("a", Op::Seek(0), T + 3);
        ready(&mut g, "a", T + 3);
        g.take_out();
        g.away("b", T + 4);
        assert_eq!(show(g.take_out()), ["ab Unpause@0", "ab =Playing"]);
        // Its next request shows it is back; it is told what it missed.
        g.apply("b", Op::Ping(20), T + 5_000);
        assert_eq!(
            show(g.take_out()),
            ["b queue SetCurrentItem 0/1", "b =Playing", "b Unpause@0"]
        );
    }

    #[test]
    fn a_late_joiner_gets_the_queue_and_then_the_running_start() {
        let mut g = playing(1);
        g.join("c", "uc", "carol", T + 7_000);
        let out = g.take_out();
        let q = &out[3].data["Data"];
        assert_eq!(q["StartPositionTicks"], 7_000 * TICKS_PER_MS);
        assert_eq!(q["IsPlaying"], true);
        assert_eq!(
            show(out),
            [
                "ab UserJoined",
                "c GroupJoined",
                "c queue NewPlaylist 0/1",
                "c =Playing"
            ]
        );
        ready(&mut g, "c", T + 8_000);
        assert_eq!(show(g.take_out()), ["c Unpause@0"]);
        // Joining again changes nothing for the others.
        g.join("c", "uc", "carol", T + 9_000);
        assert!(g.take_out().iter().all(|o| o.token == "c"));
        assert_eq!(g.members.len(), 3);
    }

    #[test]
    fn leaving_tells_the_others_and_ends_a_wait() {
        let mut g = playing(1);
        g.apply("a", Op::Seek(0), T);
        ready(&mut g, "a", T);
        g.take_out();
        g.leave("b", T + 1);
        assert_eq!(
            show(g.take_out()),
            ["b GroupLeft", "a UserLeft", "a Unpause@0", "a =Playing"]
        );
        g.leave("a", T + 2);
        assert!(g.is_empty());
    }

    #[test]
    fn repeat_modes_decide_what_follows_the_last_item() {
        for (mode, n, want, same_entry) in [
            ("RepeatNone", 1, "ab Stop@0", true),
            ("RepeatOne", 2, "ab queue NextItem 0/2", false),
            ("RepeatAll", 1, "ab queue NextItem 0/1", false),
        ] {
            let mut g = playing(n);
            g.apply("a", Op::Repeat(mode), T);
            g.take_out();
            let id = g.current_id();
            g.apply("a", Op::Next(id.clone()), T + 60_000);
            assert_eq!(show(g.take_out())[0], want, "{mode}");
            // A repeated item has a new entry id, or clients would not load it again.
            assert_eq!(g.current_id() == id, same_entry, "{mode}");
            // The other member reaches the end as well: the group moves once.
            if !same_entry {
                g.apply("b", Op::Next(id), T + 60_010);
                assert!(g.take_out().is_empty(), "{mode}");
            }
        }
    }

    #[test]
    fn choosing_the_playing_entry_again_restarts_it_as_a_new_entry() {
        let mut g = playing(2);
        let id = g.current_id();
        g.apply("a", Op::SetItem(id.clone()), T + 9_000);
        assert_eq!(
            show(g.take_out()),
            ["ab queue SetCurrentItem 0/2", "ab =Waiting"]
        );
        assert_ne!(g.current_id(), id);
        assert_eq!(utc(T), "2027-01-15T08:00:00.0000000Z");
    }

    #[test]
    fn queue_edits_and_shuffle_keep_the_playing_entry() {
        let mut g = playing(5);
        let cur = g.current_id();
        let order = |g: &Group| g.queue.iter().map(|e| e.item.clone()).collect::<Vec<_>>();
        let extra = vec![("e".repeat(32), None)];
        let add = |next| Op::Add {
            items: extra.clone(),
            next,
        };
        g.apply("a", add(true), T);
        g.apply("a", add(false), T);
        assert_eq!(g.queue[1].item, extra[0].0);
        assert_eq!(g.queue[6].item, extra[0].0);
        let sorted = order(&g);
        g.apply("a", Op::Shuffle(true), T);
        assert_eq!((g.current, g.current_id()), (0, cur.clone()));
        g.apply("a", Op::Shuffle(false), T);
        assert_eq!(order(&g), sorted);
        assert_eq!(g.current_id(), cur);
        // Every queue message is newer than the one before, also within a millisecond.
        let at: Vec<String> = g
            .take_out()
            .iter()
            .filter(|o| o.token == "a")
            .map(|o| o.data["Data"]["LastUpdate"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(at.len(), 4);
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
    }

    #[test]
    fn bodies() {
        let id = "a".repeat(32);
        let dashed = Gid::parse(&id).unwrap().dashed().to_uppercase();
        let ok = |n: &str, b: Value| Op::parse(n, &b);
        assert_eq!(
            ok(
                "SetNewQueue",
                json!({"playingqueue": [dashed], "playingitemposition": 2, "startpositionticks": -5})
            ),
            Some(Op::NewQueue {
                items: vec![(id.clone(), None)],
                start: 2,
                ticks: 0
            })
        );
        assert_eq!(
            ok("NextItem", json!({"playlistitemid": id})),
            Some(Op::Next(id.clone()))
        );
        assert_eq!(ok("Ping", json!({"ping": 12.7})), Some(Op::Ping(12)));
        assert_eq!(ok("Pause", Value::Null), Some(Op::Pause));
        for (n, b) in [
            ("SetNewQueue", json!({"playingqueue": []})),
            ("SetNewQueue", json!({"playingqueue": ["x"]})),
            ("Queue", Value::Null),
            ("Ready", json!({"positionticks": 1})),
            ("Seek", json!({})),
            (
                "MovePlaylistItem",
                json!({"playlistitemid": id, "newindex": -1}),
            ),
            ("SetRepeatMode", json!({"mode": "Forever"})),
            ("SetShuffleMode", json!({})),
        ] {
            assert_eq!(ok(n, b.clone()), None, "{n} {b}");
        }
        for path in OPS {
            assert!(path.starts_with("/SyncPlay/"), "{path}");
        }
    }
}
