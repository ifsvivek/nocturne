//! Requests sent to a NOCTURNE server instead of the local `wishlist.json`: the mapping from the app's request entry to the server's `NewRequest`, from the server's status to a badge, and which existing local entries may be sent on first connect. Pure; the calls are `server_client::Client::{request, requests, cancel_request}`.
use crate::requests::Badge;
use crate::server::types::{Ids, MediaKind};
use crate::server::{MediaRequest, NewRequest, RequestStatus};
use crate::wishlist::{Entry, Status};

fn kind(tv: bool) -> MediaKind {
    if tv {
        MediaKind::Series
    } else {
        MediaKind::Movie
    }
}

/// The body of `POST /api/v1/requests`. TMDB, TVDB and IMDb ids go along; the server's metadata lookup finds the TVmaze id of a show itself. Empty `seasons` asks for all of them.
pub fn new_request(e: &Entry) -> NewRequest {
    NewRequest {
        kind: kind(e.tv),
        name: e.title.clone(),
        year: e.year.and_then(|y| u16::try_from(y).ok()),
        ids: Ids {
            tmdb: Some(e.tmdb).filter(|t| *t > 0),
            tvdb: e.tvdb,
            imdb: e.imdb.clone(),
            ..Default::default()
        },
        seasons: e.seasons.clone(),
        library: None,
        profile: None,
    }
}

/// The badge of a server request. The server has no separate "searching": an approved title that is not downloading yet is looked for by the library manager, so it stays Approved.
pub fn badge(s: RequestStatus) -> Badge {
    match s {
        RequestStatus::Pending => Badge::Requested,
        RequestStatus::Approved => Badge::Approved,
        RequestStatus::Downloading => Badge::Downloading,
        RequestStatus::Available => Badge::Available,
        RequestStatus::Declined => Badge::Declined,
    }
}

/// Still waiting for something to happen (the page keeps looking while any is open).
pub fn open(r: &MediaRequest) -> bool {
    !matches!(r.status, RequestStatus::Available | RequestStatus::Declined)
}

/// The newest request of the list for this title.
pub fn find(list: &[MediaRequest], tv: bool, tmdb: u64) -> Option<&MediaRequest> {
    list.iter()
        .filter(|r| r.kind == kind(tv) && r.ids.tmdb == Some(tmdb))
        .max_by_key(|r| r.id)
}

/// Asked for by `name` (the list is everyone's for an administrator). The server enforces the same rule when cancelling.
pub fn mine(r: &MediaRequest, name: &str) -> bool {
    r.requested_by.eq_ignore_ascii_case(name)
}

/// `Season 2`, `Seasons 1, 3`, `All seasons`; empty for a movie.
pub fn seasons_text(r: &MediaRequest) -> String {
    Entry {
        tv: r.kind != MediaKind::Movie,
        seasons: r.seasons.clone(),
        ..Default::default()
    }
    .seasons_text()
}

/// The local entries worth sending: not Available (nothing to get), not already added to Radarr / Sonarr (the server would download it a second time) and not on the server yet (it does not dedupe).
pub fn migratable<'a>(local: &'a [Entry], remote: &[MediaRequest]) -> Vec<&'a Entry> {
    local
        .iter()
        .filter(|e| {
            e.status != Status::Available
                && e.via.is_none()
                && e.tmdb > 0
                && find(remote, e.tv, e.tmdb).is_none()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(tv: bool, tmdb: u64) -> Entry {
        Entry {
            tv,
            tmdb,
            title: format!("T{tmdb}"),
            year: Some(2026),
            ..Default::default()
        }
    }

    fn req(id: u64, tv: bool, tmdb: u64, status: RequestStatus) -> MediaRequest {
        MediaRequest {
            id,
            kind: kind(tv),
            name: format!("T{tmdb}"),
            year: None,
            ids: Ids {
                tmdb: Some(tmdb),
                ..Default::default()
            },
            seasons: vec![],
            requested_by: "Alice".into(),
            user: 1,
            created: 0,
            status,
            title: None,
        }
    }

    #[test]
    fn a_request_carries_kind_ids_and_seasons() {
        let mut e = entry(true, 7);
        e.tvdb = Some(81);
        e.imdb = Some("tt1".into());
        e.seasons = vec![1, 3];
        let n = new_request(&e);
        assert_eq!(n.kind, MediaKind::Series);
        assert_eq!((n.name.as_str(), n.year), ("T7", Some(2026)));
        assert_eq!((n.ids.tmdb, n.ids.tvdb), (Some(7), Some(81)));
        assert_eq!(n.ids.imdb.as_deref(), Some("tt1"));
        assert_eq!(n.seasons, [1, 3]);
        let m = new_request(&entry(false, 9));
        assert_eq!(m.kind, MediaKind::Movie);
        assert!(m.seasons.is_empty() && m.ids.tvdb.is_none());
    }

    #[test]
    fn every_server_status_has_a_badge() {
        use RequestStatus::*;
        let want = [
            (Pending, "Requested"),
            (Approved, "Approved"),
            (Downloading, "Downloading"),
            (Available, "Available"),
            (Declined, "Declined"),
        ];
        for (s, l) in want {
            assert_eq!(badge(s).label(), l);
        }
        assert!(open(&req(1, false, 1, Pending)) && open(&req(1, false, 1, Downloading)));
        assert!(!open(&req(1, false, 1, Available)) && !open(&req(1, false, 1, Declined)));
    }

    #[test]
    fn migration_skips_what_the_server_has_or_would_fetch_twice() {
        let mut available = entry(false, 2);
        available.status = Status::Available;
        let mut in_radarr = entry(false, 3);
        in_radarr.via = Some("Radarr".into());
        let local = vec![
            entry(false, 1),
            available,
            in_radarr,
            entry(false, 4),
            entry(true, 4),
        ];
        let remote = vec![req(5, false, 4, RequestStatus::Pending)];
        let got: Vec<_> = migratable(&local, &remote)
            .iter()
            .map(|e| (e.tv, e.tmdb))
            .collect();
        assert_eq!(got, [(false, 1), (true, 4)]);
    }

    #[test]
    fn find_takes_the_newest_and_mine_ignores_case() {
        let list = vec![
            req(1, false, 4, RequestStatus::Declined),
            req(2, false, 4, RequestStatus::Pending),
        ];
        assert_eq!(find(&list, false, 4).map(|r| r.id), Some(2));
        assert!(find(&list, true, 4).is_none());
        assert!(mine(&list[0], "alice") && !mine(&list[0], "bob"));
        assert_eq!(seasons_text(&list[0]), "");
    }
}
