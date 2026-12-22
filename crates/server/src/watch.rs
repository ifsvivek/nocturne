//! The folder watcher: a change in a library folder starts one incremental scan once the folder has been quiet. It polls the directory fingerprint the periodic check already uses (`nocturne_local::tree_signature`: directory names and times, no file is opened), every `[library] watch_poll_secs` (default 30), so there is no inotify limit to hit and nothing to degrade from; a change is then followed every [`TICK`] until it settles. It never writes to a media folder.
//!
//! A season import is one scan: the change is held until [`QUIET`] passed without another change and no file in the folder looks unfinished (a partial-download name, or a file modified in the last [`STABLE`]), but never longer than [`MAX_WAIT`]. A folder that cannot be read (not mounted) triggers nothing and is not scanned; when it comes back it counts as a change.
use crate::modules::library::scan_if_needed;
use crate::state::Shared;
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

const QUIET: Duration = Duration::from_secs(5);
const MAX_WAIT: Duration = Duration::from_secs(60);
const STABLE: Duration = Duration::from_secs(10);
/// How often a pending change is looked at again.
const TICK: Duration = Duration::from_secs(2);

/// Names a downloader or NOCTURNE's own import uses while a file is not complete.
pub fn is_partial(name: &str) -> bool {
    let n = name.to_lowercase();
    [
        ".part",
        ".!qb",
        ".crdownload",
        ".tmp",
        ".temp",
        ".partial",
        ".download",
        ".aria2",
        ".nocturne-part",
    ]
    .iter()
    .any(|e| n.ends_with(e))
        || n.starts_with("~")
}

/// Whether anything below `root` still looks unfinished: a partial name, or a file touched within [`STABLE`] (still growing). Stops at the first. Only asked once a change has settled, so the walk is rare.
pub fn busy(root: &Path, now: SystemTime) -> bool {
    let mut todo = vec![root.to_path_buf()];
    while let Some(d) = todo.pop() {
        let Ok(rd) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in rd.flatten() {
            let Ok(m) = e.metadata() else { continue };
            if m.is_dir() {
                todo.push(e.path());
            } else if is_partial(&e.file_name().to_string_lossy())
                || m.modified()
                    .is_ok_and(|t| now.duration_since(t).is_ok_and(|age| age < STABLE))
            {
                return true;
            }
        }
    }
    false
}

/// Debounce of one folder, on a clock the caller passes in.
#[derive(Default, Debug)]
pub struct Debounce {
    first: Option<Instant>,
    last: Option<Instant>,
}

impl Debounce {
    pub fn changed(&mut self, now: Instant) {
        self.first.get_or_insert(now);
        self.last = Some(now);
    }

    pub fn pending(&self) -> bool {
        self.first.is_some()
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Time to scan: [`MAX_WAIT`] since the first change, or [`QUIET`] since the last one and `busy` (asked only then) says nothing is unfinished.
    pub fn ready(&self, now: Instant, busy: impl FnOnce() -> bool) -> bool {
        let (Some(first), Some(last)) = (self.first, self.last) else {
            return false;
        };
        now.duration_since(first) >= MAX_WAIT || (now.duration_since(last) >= QUIET && !busy())
    }
}

/// What the watcher knows of each library folder.
#[derive(Default)]
pub struct Watcher {
    /// Library id -> (last fingerprint seen, its debounce).
    seen: HashMap<u64, (Option<u64>, Debounce)>,
}

impl Watcher {
    pub fn pending(&self) -> bool {
        self.seen.values().any(|(_, d)| d.pending())
    }

    /// Look at every library once. Libraries whose change has settled are scanned (one at a time, only when the cheap check agrees); the ids are returned.
    pub async fn poll(
        &mut self,
        sh: &Shared,
        e: &Arc<crate::library::Engine>,
        now: Instant,
    ) -> Vec<u64> {
        let libs: Vec<nocturne_core::server::Library> = sh.db.all().unwrap_or_default();
        self.seen.retain(|id, _| libs.iter().any(|l| l.id == *id));
        let mut scanned = vec![];
        for l in libs {
            let root = l.root.clone();
            let sig = tokio::task::spawn_blocking(move || nocturne_local::tree_signature(&root))
                .await
                .ok()
                .flatten();
            // First sight is the baseline: what changed before the server started is the start-up check's business.
            let (seen, deb) = self.seen.entry(l.id).or_insert((sig, Debounce::default()));
            if sig != *seen {
                *seen = sig;
                if sig.is_some() {
                    deb.changed(now);
                } else {
                    deb.reset(); // away (unmounted): nothing to scan until it is back
                }
            }
            let root = l.root.clone();
            let settled = deb.ready(now, || busy(&root, SystemTime::now()));
            if settled {
                deb.reset();
                if let Err(err) = scan_if_needed(sh, e, l.id, false).await {
                    crate::slog!("scan of library {}: {err}", l.id);
                }
                scanned.push(l.id);
            }
        }
        scanned
    }
}

/// Run the watcher until the module stops. With `[library] watch = false` it only wakes to read the setting again.
pub fn spawn(
    sh: &Shared,
    e: Arc<crate::library::Engine>,
    mut stop: tokio::sync::watch::Receiver<bool>,
) {
    let sh = sh.clone();
    tokio::spawn(async move {
        let mut w = Watcher::default();
        loop {
            let cfg = sh.cfg().library.clone();
            let wait = if cfg.watch && w.pending() {
                TICK
            } else {
                Duration::from_secs(cfg.watch_poll_secs.clamp(5, 3600))
            };
            tokio::select! {
                () = tokio::time::sleep(wait) => {}
                _ = stop.wait_for(|s| *s) => return,
                () = sh.stopped() => return,
            }
            if cfg.watch {
                w.poll(&sh, &e, Instant::now()).await;
            } else {
                w = Watcher::default();
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_season_import_waits_for_quiet_and_scans_once() {
        let t0 = Instant::now();
        let s = |n| t0 + Duration::from_secs(n);
        let mut d = Debounce::default();
        assert!(!d.pending() && !d.ready(s(100), || false));
        d.changed(s(0));
        d.changed(s(3)); // another episode arrives
        assert!(!d.ready(s(7), || false), "4 s since the last change");
        assert!(d.ready(s(8), || false), "5 s of quiet");
        assert!(!d.ready(s(8), || true), "a file is still growing");
        d.changed(s(8));
        assert!(!d.ready(s(12), || false));
        d.reset();
        assert!(!d.pending());
    }

    #[test]
    fn a_folder_that_never_settles_is_scanned_after_a_minute() {
        let t0 = Instant::now();
        let mut d = Debounce::default();
        d.changed(t0);
        for n in 1..60 {
            let now = t0 + Duration::from_secs(n);
            d.changed(now);
            assert!(!d.ready(now + QUIET, || true) || n + 5 >= 60);
        }
        assert!(d.ready(t0 + MAX_WAIT, || true));
    }

    #[test]
    fn unfinished_files_are_recognised() {
        for n in [
            "a.mkv.part",
            "A.MKV.!qB",
            "b.crdownload",
            "x.tmp",
            ".a.mkv.nocturne-part",
            "~tmp.mkv",
        ] {
            assert!(is_partial(n), "{n}");
        }
        for n in ["a.mkv", "movie.part1.mkv", "Show - S01E01.mp4", "a.mkv.nfo"] {
            assert!(!is_partial(n), "{n}");
        }
    }

    #[test]
    fn busy_sees_partials_and_young_files_only() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("Movie (2000)/Movie.mkv");
        std::fs::create_dir_all(f.parent().unwrap()).unwrap();
        std::fs::write(&f, "x").unwrap();
        let now = SystemTime::now();
        assert!(busy(d.path(), now), "just written");
        assert!(!busy(d.path(), now + Duration::from_secs(20)), "settled");
        std::fs::write(f.with_extension("mkv.part"), "x").unwrap();
        assert!(
            busy(d.path(), now + Duration::from_secs(20)),
            "partial name"
        );
        assert!(
            !busy(&d.path().join("missing"), now),
            "an unreadable folder is not busy"
        );
    }
}
