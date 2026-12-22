//! Live refresh, minus the window: what a server's push messages (`LibraryChanged`,
//! `UserDataChanged`, `RefreshProgress`) turn into. Changes are batched for [`DEBOUNCE`] before the
//! screens are refreshed, and a running library scan becomes a percentage for the header. Pure
//! state: the app owns the sockets and the timers and hands the answers back by epoch.
use crate::source::SourceId;
use nocturne_jellyfin_user::syncplay::Live;
use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

/// Quiet time collected before the screens refresh (a scan sends many messages).
pub const DEBOUNCE: Duration = Duration::from_millis(2000);
/// A scan that said nothing for this long is over (a dropped message or a server that stopped).
pub const SCAN_TTL: Duration = Duration::from_secs(20);

/// What to refresh.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Refresh {
    /// Items came, went or changed: Latest rows, the library page, the detail page.
    pub library: bool,
    /// Watched or resume state moved: Continue watching, Next up, the detail page.
    pub user_data: bool,
}

impl Refresh {
    pub fn any(self) -> bool {
        self.library || self.user_data
    }
    fn merge(&mut self, o: Refresh) {
        self.library |= o.library;
        self.user_data |= o.user_data;
    }
}

#[derive(Debug, Default)]
pub struct LiveState {
    want: Refresh,
    /// A timer is running for `epoch`.
    armed: bool,
    epoch: u64,
    /// Refreshes that came due while they were not wanted (a video was playing).
    held: Refresh,
    scans: HashMap<(SourceId, String), (f32, Instant)>,
    /// Sources whose socket dropped: what they announced meanwhile was missed.
    lost: HashSet<SourceId>,
}

impl LiveState {
    /// A message from `src`. `Some(epoch)`: start a timer of [`DEBOUNCE`] and hand the epoch to [`LiveState::due`].
    pub fn on(&mut self, src: SourceId, ev: Live, now: Instant) -> Option<u64> {
        match ev {
            Live::Scan { item, pct } => {
                if pct >= 100.0 {
                    self.scans.remove(&(src, item));
                    // A finished scan changed the library even if no change message followed.
                    self.want.library = true;
                } else {
                    self.scans.insert((src, item), (pct.max(0.0), now));
                    return None;
                }
            }
            Live::Library => self.want.library = true,
            Live::UserData => self.want.user_data = true,
        }
        (!std::mem::replace(&mut self.armed, true)).then_some(self.epoch)
    }

    /// The timer of `epoch` ran out. `None`: stale, or nothing to do. `blocked`: keep it for [`LiveState::take_held`].
    pub fn due(&mut self, epoch: u64, blocked: bool) -> Option<Refresh> {
        if !self.armed || epoch != self.epoch {
            return None;
        }
        self.armed = false;
        self.epoch += 1;
        let r = std::mem::take(&mut self.want);
        if blocked {
            self.held.merge(r);
            return None;
        }
        r.any().then_some(r)
    }

    /// What came due while blocked, once it no longer is.
    pub fn take_held(&mut self) -> Option<Refresh> {
        let r = std::mem::take(&mut self.held);
        r.any().then_some(r)
    }

    /// Scans that went quiet are over; `true` when the percentage changed.
    pub fn expire(&mut self, now: Instant) -> bool {
        let before = self.scans.len();
        self.scans
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < SCAN_TTL);
        before != self.scans.len()
    }

    /// The socket of `src` dropped: its scans are not known any more.
    pub fn disconnected(&mut self, src: SourceId) {
        self.scans.retain(|(s, _), _| *s != src);
        self.lost.insert(src);
    }

    /// The socket of `src` is up. `true`: it is back after a drop, so everything should be read again.
    pub fn connected(&mut self, src: SourceId) -> bool {
        self.lost.remove(&src)
    }

    /// Progress of the running scans for the header (the slowest one: it ends last); `None` when none runs.
    pub fn scanning(&self) -> Option<u8> {
        self.scans
            .values()
            .map(|(p, _)| *p)
            .reduce(f32::min)
            .map(|p| p.clamp(0.0, 99.0) as u8)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: SourceId = SourceId(1);

    #[test]
    fn changes_are_batched_into_one_refresh() {
        let (mut s, t) = (LiveState::default(), Instant::now());
        let e = s
            .on(A, Live::Library, t)
            .expect("first change arms the timer");
        assert_eq!(
            s.on(A, Live::UserData, t),
            None,
            "later ones join the timer"
        );
        assert_eq!(s.on(A, Live::Library, t), None);
        assert_eq!(
            s.due(e, false),
            Some(Refresh {
                library: true,
                user_data: true
            })
        );
        assert_eq!(s.due(e, false), None, "a timer fires once");
        assert!(
            s.on(A, Live::UserData, t).is_some(),
            "the next change arms a new one"
        );
    }

    #[test]
    fn a_blocked_refresh_waits_for_the_end_of_playback() {
        let (mut s, t) = (LiveState::default(), Instant::now());
        let e = s.on(A, Live::UserData, t).unwrap();
        assert_eq!(s.due(e, true), None);
        let held = s.take_held().expect("kept");
        assert!(held.user_data && !held.library);
        assert_eq!(s.take_held(), None);
    }

    #[test]
    fn scans_show_the_slowest_and_end_at_100_or_by_silence() {
        let (mut s, t) = (LiveState::default(), Instant::now());
        let scan = |item: &str, pct| Live::Scan {
            item: item.into(),
            pct,
        };
        assert_eq!(s.scanning(), None);
        assert_eq!(
            s.on(A, scan("a", 40.0), t),
            None,
            "progress alone arms nothing"
        );
        s.on(SourceId(2), scan("b", 70.0), t);
        assert_eq!(s.scanning(), Some(40));
        // 100 % ends that scan and asks for a refresh of what it found.
        let e = s.on(A, scan("a", 100.0), t).expect("done arms a refresh");
        assert_eq!(s.scanning(), Some(70));
        assert!(s.due(e, false).unwrap().library);
        // Silence ends a scan; a dropped socket ends its server's scans.
        assert!(!s.expire(t + Duration::from_secs(5)));
        assert!(s.expire(t + SCAN_TTL));
        assert_eq!(s.scanning(), None);
        s.on(A, scan("a", 10.0), t);
        assert!(!s.connected(A), "the first connection misses nothing");
        s.disconnected(A);
        assert_eq!(s.scanning(), None);
        assert!(
            s.connected(A) && !s.connected(A),
            "a reconnect refreshes once"
        );
    }
}
