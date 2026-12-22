//! Who is signed in and what they may see. The standalone gateway has one account (the `nocturne` user of `users.toml`); inside the NOCTURNE server the accounts are the server's users ([`Directory`], set by the server's `gateway` module), each with their own watched state, library access and parental limit.
//!
//! The gate puts the caller's [`Account`] into a task-local for the request ([`scope`]); [`current`] reads it. `State::upstreams` returns only the sources the account may see, so every list, item, image and stream route is limited without each one checking; [`allowed`] drops items above the parental limit from every item DTO (`items::finish`), and [`media_denied`] refuses media of such items and downloads without permission.
use crate::state::State;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use nocturne_core::source::SourceId;
use serde_json::Value;
use std::future::Future;
use std::pin::Pin;

/// A person using the gateway.
#[derive(Clone, Debug, PartialEq)]
pub struct Account {
    /// 32 hex digits: the user id Jellyfin apps see.
    pub id: String,
    pub name: String,
    /// `IsAdministrator` towards apps: may approve Quick Connect for others.
    pub admin: bool,
    /// Watched, resume and favourites are kept (a guest's are not).
    pub history: bool,
    /// May download files (`/Items/{id}/Download`).
    pub download: bool,
    /// May see and control every session, not only their own.
    pub control_all: bool,
    /// The sources they see; `None` = all.
    pub sources: Option<Vec<SourceId>>,
    /// Highest age rating; `None` = no limit.
    pub max_age: Option<u32>,
    /// May see movies and series without a known age rating (on the server: "Allow unrated items", off by default for Restricted / Kids and anyone with a parental limit).
    pub allow_unrated: bool,
    /// Tags (lower case, from the `.nfo` of local items; a show's reach its seasons and episodes) that hide an item from this account.
    pub blocked_tags: Vec<String>,
    /// When not empty: titles (movies, shows, seasons, episodes) with none of these tags are hidden. Views, genres, people and music are not titles.
    pub allowed_tags: Vec<String>,
    /// Owns the shared watched state: the sources' own (one account per source, the same for every gateway user) and the local libraries' `state.json`. Such an account reads it and writes to it (as WRITES.md allows); everyone else has only their own gateway record. The standalone account and the server's owners.
    pub shared: bool,
}

impl Account {
    /// The one account of the standalone gateway: may do everything.
    pub fn full(id: String, name: String) -> Self {
        Self {
            id,
            name,
            admin: false,
            history: true,
            download: true,
            control_all: true,
            sources: None,
            max_age: None,
            allow_unrated: true,
            blocked_tags: vec![],
            allowed_tags: vec![],
            shared: true,
        }
    }
}

pub type BoxFut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The accounts of an embedding server.
pub trait Directory: Send + Sync {
    /// The enabled account with this name and password that may use the gateway.
    fn verify<'a>(&'a self, name: &'a str, password: &'a str) -> BoxFut<'a, Option<Account>>;
    /// The account by its id, if it exists, is enabled and may use the gateway (looked up per request: a change applies at once).
    fn get(&self, id: &str) -> Option<Account>;
    /// Something worth an activity entry happened (`signin`, `signin_failed`, `playback_start`, `playback_stop`).
    fn record(&self, _kind: &str, _who: &str, _text: &str, _ip: Option<std::net::IpAddr>) {}
}

tokio::task_local! {
    static ACCOUNT: Account;
}

/// Run `f` as `a` (the gate does this for every signed-in request).
pub async fn scope<F: Future>(a: Account, f: F) -> F::Output {
    ACCOUNT.scope(a, f).await
}

/// The account of the current request; `None` outside one (public routes, background work).
pub fn current() -> Option<Account> {
    ACCOUNT.try_with(Clone::clone).ok()
}

/// Whether the current request may keep watched state (true outside a request).
pub fn history() -> bool {
    current().is_none_or(|a| a.history)
}

/// Whether the current request reads and writes the shared watched state (true outside a request).
pub fn shared() -> bool {
    current().is_none_or(|a| a.shared && a.history)
}

/// Keep the current account across a spawned task.
pub fn carry<F: Future + Send + 'static>(f: F) -> impl Future<Output = F::Output> + Send + 'static
where
    F::Output: Send + 'static,
{
    let a = current();
    async move {
        match a {
            Some(a) => ACCOUNT.scope(a, f).await,
            None => f.await,
        }
    }
}

/// Minimum age of a rating (`OfficialRating`), US, UK, German, Dutch, French, Australian and plain numeric forms. `None` = unrated or unknown.
pub fn age(rating: &str) -> Option<u32> {
    let r = rating.trim().to_ascii_uppercase();
    // A country prefix as Jellyfin writes it ("de-16", "gb-15").
    let r = match r.split_once('-') {
        Some((c, x)) if c.len() == 2 && !matches!(c, "TV" | "NC" | "PG") => x,
        _ => r.as_str(),
    };
    let r = r.trim_start_matches("FSK").trim_start_matches(['-', ' ']);
    Some(match r {
        "G" | "TV-Y" | "TV-G" | "U" | "E" | "ALL" | "AL" | "0" | "TP" | "APPROVED" => 0,
        "TV-Y7" | "TV-Y7-FV" | "6" | "7" => 7,
        "PG" | "TV-PG" | "M" | "9" | "10" => 10,
        "12" | "12A" => 12,
        "PG-13" | "13" | "14" | "TV-14" => 14,
        "15" | "MA15+" | "MA 15+" => 15,
        "16" => 16,
        "R" | "TV-MA" | "17" => 17,
        "NC-17" | "18" | "R18+" | "X" | "XXX" | "AO" => 18,
        n => return n.parse::<u32>().ok().filter(|n| *n <= 21),
    })
}

/// May the current account see this item DTO? Rated items within the parental limit; unrated movies and series only with `allow_unrated`; items without a blocked tag, and with an allowed one when the account has such a list. Other unrated items (episodes, seasons, music, folders) pass the rating test: an episode or season without a rating of its own inherits nothing here, its series is what is hidden.
pub fn allowed(dto: &Value) -> bool {
    let Some(a) = current() else {
        return true;
    };
    let rated = match dto["OfficialRating"].as_str().and_then(age) {
        Some(age) => a.max_age.is_none_or(|m| age <= m),
        None => {
            a.allow_unrated
                || !matches!(
                    dto["Type"].as_str(),
                    Some("Movie" | "Series" | "Video" | "MusicVideo")
                )
        }
    };
    rated && tags_ok(&a, dto)
}

/// The tags test of [`allowed`]: the item's own `Tags` and, for seasons and episodes, `_SeriesTags` (the local DTO's private copy of the show's, removed again by `items::finish`). Case does not matter.
fn tags_ok(a: &Account, dto: &Value) -> bool {
    if a.blocked_tags.is_empty() && a.allowed_tags.is_empty() {
        return true;
    }
    let tags: Vec<String> = ["Tags", "_SeriesTags"]
        .iter()
        .filter_map(|k| dto[*k].as_array())
        .flatten()
        .filter_map(|t| t.as_str().map(|t| t.trim().to_lowercase()))
        .collect();
    if tags.iter().any(|t| a.blocked_tags.contains(t)) {
        return false;
    }
    let title = matches!(
        dto["Type"].as_str(),
        Some("Movie" | "Series" | "Season" | "Episode" | "Video" | "MusicVideo")
    );
    !title || a.allowed_tags.is_empty() || tags.iter().any(|t| a.allowed_tags.contains(t))
}

/// A media request the current account may not make: a download without permission, or an item above their parental limit. `None` = go ahead.
pub async fn media_denied(st: &State, uri: &Uri) -> Option<Response> {
    let a = current()?;
    let path = uri.path().to_ascii_lowercase();
    if path.ends_with("/download") && !a.download {
        return Some(crate::auth::status_json(
            StatusCode::FORBIDDEN,
            "Downloads are not allowed for this user",
        ));
    }
    if a.max_age.is_none()
        && a.allow_unrated
        && a.blocked_tags.is_empty()
        && a.allowed_tags.is_empty()
    {
        return None;
    }
    let item = uri.path().split('/').nth(2)?;
    let gid = st.ids.resolve_str(item)?.0;
    // ponytail: one item lookup (30 s cache) per media request of a limited user; remember allowed ids if HLS segments make it costly.
    match crate::items::detail(st, gid, None).await {
        Some(_) => None,
        None => Some(StatusCode::NOT_FOUND.into_response()),
    }
}

/// Note playback in the activity log (name of the item looked up off the request path).
pub fn playback_event(st: &State, kind: &'static str, gid: crate::idmap::Gid) {
    let Some(a) = current() else { return };
    let Some(dir) = st.directory() else { return };
    let st = st.clone();
    tokio::spawn(carry(async move {
        let name = crate::items::detail(&st, gid, None)
            .await
            .and_then(|d| {
                let n = d["Name"].as_str()?.to_string();
                Some(match d["SeriesName"].as_str() {
                    Some(s) => format!("{s}: {n}"),
                    None => n,
                })
            })
            .unwrap_or_else(|| gid.to_string());
        let verb = if kind == "playback_start" {
            "started"
        } else {
            "stopped"
        };
        dir.record(kind, &a.name, &format!("{verb} {name}"), None);
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratings_to_ages() {
        for (r, a) in [
            ("G", 0),
            ("PG", 10),
            ("PG-13", 14),
            ("R", 17),
            ("NC-17", 18),
            ("TV-Y7", 7),
            ("TV-MA", 17),
            ("TV-14", 14),
            ("de-16", 16),
            ("FSK-12", 12),
            ("FSK 18", 18),
            ("gb-15", 15),
            ("12A", 12),
            ("18", 18),
        ] {
            assert_eq!(age(r), Some(a), "{r}");
        }
        assert_eq!(age(""), None);
        assert_eq!(age("Not Rated"), None);
    }

    #[tokio::test]
    async fn the_limit_applies_inside_the_scope_only() {
        let r = serde_json::json!({"OfficialRating": "R"});
        let pg = serde_json::json!({"OfficialRating": "PG"});
        let none = serde_json::json!({"Name": "x"});
        assert!(allowed(&r), "no account, no limit");
        let mut kid = Account::full("a".into(), "kid".into());
        kid.max_age = Some(12);
        kid.history = false;
        let movie = serde_json::json!({"Type": "Movie"});
        let unrated_kid = Account {
            allow_unrated: false,
            ..kid.clone()
        };
        scope(unrated_kid, async {
            assert!(!allowed(&movie) && allowed(&pg) && allowed(&none));
        })
        .await;
        scope(kid, async {
            assert!(!allowed(&r) && allowed(&pg) && allowed(&none) && allowed(&movie));
            assert!(!history());
            let inner = tokio::spawn(carry(async { current().map(|a| a.name) }));
            assert_eq!(inner.await.unwrap().as_deref(), Some("kid"));
        })
        .await;
        assert!(current().is_none() && history());
    }
}
