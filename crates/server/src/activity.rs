//! The activity log: sign-ins (and failed ones), playback through the gateway, downloads, requests and every change to settings, users, roles and devices, with who and when. Kept in the store, newest [`KEEP`] entries.
use crate::auth::Caller;
use crate::rec;
use crate::state::{Shared, now};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ActivityRec {
    pub id: u64,
    pub at: u64,
    /// `signin`, `signin_failed`, `playback_start`, `playback_stop`, `download`, `request`, `settings`, `user`, `role`, `device`, `invite`, `backup`, `task`, `notification`.
    pub kind: String,
    /// Who did it (a user name, `local`, or empty for the server itself).
    pub actor: String,
    pub text: String,
    /// The client address, where there is one.
    #[serde(default)]
    pub ip: String,
}

rec!(ActivityRec, "activity");

pub const KEEP: u64 = 10_000;

/// Record one entry by name. Never fails the caller's work.
pub fn log(sh: &Shared, kind: &str, actor: &str, text: impl Into<String>, ip: &str) {
    let mut r = ActivityRec {
        id: 0,
        at: now(),
        kind: kind.into(),
        actor: actor.into(),
        text: text.into(),
        ip: ip.into(),
    };
    let Ok(id) = sh.db.put(&mut r) else { return };
    // Every 100th entry drops what fell out of the window.
    if id % 100 == 0 && id > KEEP {
        prune(sh);
    }
}

pub fn record(sh: &Shared, kind: &str, c: &Caller, text: impl Into<String>) {
    log(sh, kind, c.name(), text, "");
}

/// Drop all but the newest [`KEEP`] entries; returns how many went.
pub fn prune(sh: &Shared) -> usize {
    let mut all: Vec<u64> = sh
        .db
        .all::<ActivityRec>()
        .unwrap_or_default()
        .iter()
        .map(|a| a.id)
        .collect();
    if all.len() as u64 <= KEEP {
        return 0;
    }
    all.sort_unstable();
    let old = &all[..all.len() - KEEP as usize];
    let _ = sh.db.delete::<ActivityRec>(old);
    old.len()
}

#[derive(Deserialize, Default)]
pub struct Filter {
    pub kind: Option<String>,
    pub actor: Option<String>,
    pub since: Option<u64>,
    pub q: Option<String>,
    pub limit: Option<usize>,
}

/// Newest first, filtered.
pub fn query(sh: &Shared, f: &Filter) -> Vec<ActivityRec> {
    let q = f.q.as_deref().map(str::to_lowercase);
    let mut v: Vec<ActivityRec> = sh
        .db
        .all::<ActivityRec>()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| {
            f.kind
                .as_deref()
                .is_none_or(|k| k.is_empty() || k.split(',').any(|k| k == a.kind))
                && f.actor
                    .as_deref()
                    .is_none_or(|u| u.is_empty() || u.eq_ignore_ascii_case(&a.actor))
                && f.since.is_none_or(|s| a.at >= s)
                && q.as_deref().is_none_or(|q| {
                    a.text.to_lowercase().contains(q) || a.actor.to_lowercase().contains(q)
                })
        })
        .collect();
    v.sort_by_key(|a| std::cmp::Reverse(a.id));
    v.truncate(f.limit.unwrap_or(200).min(1000));
    v
}
