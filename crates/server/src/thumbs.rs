//! Generated artwork: a frame cut with ffmpeg from videos that have no picture of their own (an episode thumbnail, a movie's or show's backdrop). The pictures go to `<data>/library-index/<library id>/thumbs/` (see `nocturne_local::thumbs`), never next to the media: ffmpeg only reads the video. They are the last fallback after sidecar files and the providers' pictures.
//!
//! The `generate_thumbnails` job runs after scans and every 6 hours. It does nothing for an offline library, never cuts a file twice (the file name carries the video's path, size and mtime), writes through a temporary name and a rename (so a stop or a crash leaves no half picture), marks files ffmpeg cannot read so they are not tried again, and removes the pictures of files that left the index.
use crate::library::Engine;
use crate::scan::{index_dir, is_offline};
use crate::state::Shared;
use nocturne_arr_types::MediaKind;
use nocturne_core::server::Library;
use nocturne_local::thumbs::{self, Job};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

type Res<T> = Result<T, String>;

/// Hard limit for one ffmpeg run, and for all the runs on one file.
const RUN_TIMEOUT: Duration = Duration::from_secs(45);
const FILE_TIMEOUT: Duration = Duration::from_secs(150);
/// Width of an episode thumbnail and of a backdrop frame.
const THUMB_W: u32 = 640;
const BACKDROP_W: u32 = 1280;

/// Done and total of the running job, for `/status`.
#[derive(Default)]
pub struct Progress(pub std::sync::Mutex<Option<(u64, u64)>>);

/// Brightness of a small grey copy of a frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub mean: f64,
    pub var: f64,
}

pub fn stats(luma: &[u8]) -> Option<Stats> {
    if luma.is_empty() {
        return None;
    }
    let n = luma.len() as f64;
    let mean = luma.iter().map(|b| f64::from(*b)).sum::<f64>() / n;
    let var = luma
        .iter()
        .map(|b| (f64::from(*b) - mean).powi(2))
        .sum::<f64>()
        / n;
    Some(Stats { mean, var })
}

/// How good a frame looks: its contrast, almost nothing for black and blown-out frames (fades, credits).
fn score(s: Stats) -> f64 {
    if (20.0..=235.0).contains(&s.mean) {
        s.var
    } else {
        s.var * 0.01
    }
}

/// Contrast that needs no further search.
const GOOD: f64 = 600.0;

pub fn good(s: Stats) -> bool {
    score(s) >= GOOD
}

/// The best of the sampled frames (`None` entries could not be decoded).
pub fn pick(s: &[Option<Stats>]) -> Option<usize> {
    s.iter()
        .enumerate()
        .filter_map(|(i, s)| s.map(|s| (i, score(s))))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// Where to look, best guess first: 10 % in, then further in, then the very start. Short clips keep clear of the last second.
pub fn offsets(runtime: f64) -> Vec<f64> {
    let last = (runtime - 1.0).max(0.0);
    [0.10, 0.25, 0.40, 0.55, 0.03]
        .iter()
        .map(|f| (runtime * f).min(last))
        .collect()
}

/// An ffmpeg or ffprobe at the lowest CPU and disk priority, killed when dropped.
pub(crate) fn tool(name: &str) -> tokio::process::Command {
    let mut c = tokio::process::Command::new(name);
    c.stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .kill_on_drop(true);
    #[cfg(target_os = "linux")]
    unsafe {
        // Only async-signal-safe calls between fork and exec: nice 19 and the idle I/O class.
        c.pre_exec(|| {
            libc::setpriority(libc::PRIO_PROCESS, 0, 19);
            libc::syscall(libc::SYS_ioprio_set, 1, 0, 3 << 13);
            Ok(())
        });
    }
    c
}

pub async fn ffmpeg_available() -> bool {
    tool("ffmpeg")
        .arg("-version")
        .output()
        .await
        .is_ok_and(|o| o.status.success())
}

async fn ffmpeg(args: &[&str]) -> Res<Vec<u8>> {
    ffmpeg_for(args, RUN_TIMEOUT).await
}

/// [`ffmpeg`] with its own time limit (a trickplay run reads the whole file).
pub(crate) async fn ffmpeg_for(args: &[&str], limit: Duration) -> Res<Vec<u8>> {
    let mut c = tool("ffmpeg");
    c.args([
        "-nostdin",
        "-hide_banner",
        "-loglevel",
        "error",
        "-threads",
        "1",
    ])
    .args(args);
    match tokio::time::timeout(limit, c.output()).await {
        Ok(Ok(o)) if o.status.success() => Ok(o.stdout),
        Ok(Ok(_)) => Err("ffmpeg could not read the frame".into()),
        Ok(Err(e)) => Err(format!("ffmpeg: {e}")),
        Err(_) => Err("ffmpeg took too long".into()),
    }
}

/// A small grey copy of the frame at `t` seconds.
async fn sample(video: &Path, t: f64) -> Option<Stats> {
    let v = video.to_string_lossy();
    let t = format!("{t:.2}");
    let out = ffmpeg(&[
        "-ss",
        &t,
        "-i",
        &v,
        "-frames:v",
        "1",
        "-vf",
        "scale=64:-2",
        "-pix_fmt",
        "gray",
        "-f",
        "rawvideo",
        "-",
    ])
    .await
    .ok()?;
    stats(&out)
}

/// Cut the picture of `job` into `dir`; the second of the frame it chose.
pub async fn cut(job: &Job, dir: &Path) -> Res<f64> {
    let runtime = match job.runtime_secs {
        Some(r) if r > 0.0 => r,
        _ => {
            let p = job.path.clone();
            tokio::task::spawn_blocking(move || nocturne_local::probe::probe(&p))
                .await
                .ok()
                .flatten()
                .and_then(|p| p.runtime_secs)
                .filter(|r| *r > 0.0)
                .ok_or("ffprobe cannot read the file")?
        }
    };
    let cand = offsets(runtime);
    let mut seen = vec![];
    for t in &cand {
        let s = sample(&job.path, *t).await;
        seen.push(s);
        if s.is_some_and(good) {
            break;
        }
    }
    let at = cand[pick(&seen).ok_or("no frame could be decoded")?];
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let name = job.file_name();
    let tmp = dir.join(format!(".{name}.tmp"));
    let w = if job.backdrop { BACKDROP_W } else { THUMB_W };
    let (v, t, o) = (
        job.path.to_string_lossy(),
        format!("{at:.2}"),
        tmp.to_string_lossy(),
    );
    let vf = format!("scale=w='min({w},iw)':h=-2");
    let r = ffmpeg(&[
        "-ss",
        &t,
        "-i",
        &v,
        "-frames:v",
        "1",
        "-vf",
        &vf,
        "-q:v",
        "4",
        "-f",
        "image2",
        "-update",
        "1",
        "-y",
        &o,
    ])
    .await;
    if let Err(e) = r {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, dir.join(&name)).map_err(|e| e.to_string())?;
    Ok(at)
}

/// Remove the pictures of files that left the index, and temporary files a stop left behind. Returns the bytes that stay.
fn clean(dir: &Path, keep: &std::collections::HashSet<String>) -> u64 {
    let mut used = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let stale =
            name.ends_with(".tmp") || thumbs::key_of(&name).is_some_and(|k| !keep.contains(k));
        if stale {
            let _ = std::fs::remove_file(e.path());
        } else {
            used += e.metadata().map_or(0, |m| m.len());
        }
    }
    used
}

/// Let readers (gateway, dashboard) reopen the index: both watch this file's mtime.
fn touch(index: &Path, n: u64) {
    let _ = std::fs::write(index.join("thumbs.json"), format!("{{\"cut\":{n}}}"));
}

struct Todo {
    index: PathBuf,
    dir: PathBuf,
    job: Job,
}

impl Engine {
    /// The `generate_thumbnails` job.
    pub async fn generate_thumbnails(self: &Arc<Self>, sh: &Shared) -> Res<()> {
        let cfg = sh.cfg().library;
        if !cfg.generate_thumbnails {
            return Ok(());
        }
        if !ffmpeg_available().await {
            return Err("ffmpeg is not installed".into());
        }
        let mut todo = vec![];
        let mut used = 0u64;
        for l in sh.db.all::<Library>()? {
            if is_offline(sh, l.id) || !l.root.is_dir() {
                continue;
            }
            if !matches!(l.kind, MediaKind::Movie | MediaKind::Series) {
                continue;
            }
            let index = index_dir(sh, l.id);
            let i2 = index.clone();
            let found = tokio::task::spawn_blocking(move || {
                let lib = nocturne_local::Library::open(&i2).ok()?;
                let dir = lib.thumbs_dir();
                let keep = lib.item_keys();
                let used = clean(&dir, &keep);
                let jobs = lib.thumb_jobs();
                Some((dir, jobs, used))
            })
            .await
            .map_err(|e| e.to_string())?;
            let Some((dir, jobs, u)) = found else {
                continue;
            };
            used += u;
            for job in jobs {
                let k = &job.key;
                if !dir.join(job.file_name()).exists()
                    && !dir.join(thumbs::skip_name(k, job.backdrop)).exists()
                {
                    todo.push(Todo {
                        index: index.clone(),
                        dir: dir.clone(),
                        job,
                    });
                }
            }
        }
        if todo.is_empty() {
            return Ok(());
        }
        let total = todo.len() as u64;
        let indexes: std::collections::HashSet<PathBuf> =
            todo.iter().map(|t| t.index.clone()).collect();
        let prog = sh.ext::<Progress>();
        let report = |n: u64| {
            *prog.0.lock().unwrap() = Some((n, total));
            sh.module_event(
                "library",
                "thumbnails",
                serde_json::json!({"done": n, "total": total}),
            );
            // Readers reopen the index now and then, so pictures show up while the job runs.
            if n.is_multiple_of(50) {
                indexes.iter().for_each(|i| touch(i, n));
            }
        };
        report(1);
        let done = Arc::new(AtomicU64::new(0));
        let budget = u64::from(cfg.thumbnail_budget_mb) << 20;
        let used = Arc::new(AtomicU64::new(used));
        let sem = Arc::new(tokio::sync::Semaphore::new(
            cfg.thumbnail_jobs.max(1) as usize
        ));
        let run = async {
            let mut set = tokio::task::JoinSet::new();
            for t in todo {
                if budget > 0 && used.load(Ordering::Relaxed) >= budget {
                    crate::slog!(
                        "thumbnails: the {} MB budget is used up",
                        cfg.thumbnail_budget_mb
                    );
                    break;
                }
                let Ok(permit) = sem.clone().acquire_owned().await else {
                    break;
                };
                let (done, used) = (done.clone(), used.clone());
                set.spawn(async move {
                    let _p = permit;
                    let r = tokio::time::timeout(FILE_TIMEOUT, cut(&t.job, &t.dir)).await;
                    if let Ok(Ok(_)) = r {
                        let sz =
                            std::fs::metadata(t.dir.join(t.job.file_name())).map_or(0, |m| m.len());
                        used.fetch_add(sz, Ordering::Relaxed);
                    } else {
                        // Unreadable or too slow: not again until the file changes.
                        let _ = std::fs::create_dir_all(&t.dir);
                        let _ = std::fs::write(
                            t.dir.join(thumbs::skip_name(&t.job.key, t.job.backdrop)),
                            b"",
                        );
                    }
                    done.fetch_add(1, Ordering::Relaxed) + 1
                });
                while let Some(Ok(n)) = set.try_join_next() {
                    report(n);
                }
            }
            while let Some(r) = set.join_next().await {
                if let Ok(n) = r {
                    report(n);
                }
            }
        };
        tokio::select! {
            () = run => {}
            () = sh.stopped() => {}
        }
        indexes.iter().for_each(|i| touch(i, total));
        *prog.0.lock().unwrap() = None;
        sh.module_event(
            "library",
            "thumbnails",
            serde_json::json!({"done": total, "total": total}),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;

    fn st(mean: f64, var: f64) -> Option<Stats> {
        Some(Stats { mean, var })
    }

    #[test]
    fn black_and_blown_out_frames_lose_to_contrast() {
        let black = stats(&[0; 64]).unwrap();
        let white = stats(&[255; 64]).unwrap();
        let busy = stats(
            &(0..64)
                .map(|i| if i % 2 == 0 { 40 } else { 200 })
                .collect::<Vec<u8>>(),
        )
        .unwrap();
        assert!(!good(black) && !good(white) && good(busy));
        assert_eq!(pick(&[Some(black), Some(busy), Some(white)]), Some(1));
        assert_eq!(pick(&[None, st(100.0, 50.0), st(100.0, 90.0)]), Some(2));
        // Nothing but a dark frame: still the best there is.
        assert_eq!(pick(&[None, Some(black)]), Some(1));
        assert_eq!(pick(&[None, None]), None);
        assert_eq!(stats(&[]), None);
    }

    #[test]
    fn offsets_start_at_ten_percent_and_stay_inside_the_video() {
        let o = offsets(1200.0);
        assert_eq!(o[0], 120.0);
        assert!(o.iter().all(|t| *t <= 1199.0));
        assert!(offsets(0.5).iter().all(|t| *t == 0.0));
    }

    fn ffmpeg_here() -> bool {
        std::process::Command::new("ffmpeg")
            .arg("-version")
            .output()
            .is_ok_and(|o| o.status.success())
            && std::process::Command::new("ffprobe")
                .arg("-version")
                .output()
                .is_ok_and(|o| o.status.success())
    }

    /// 4 s of black, then 16 s of a test pattern.
    fn video(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let ok = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "color=c=black:d=4:s=320x240:r=10",
                "-f",
                "lavfi",
                "-i",
                "testsrc=d=16:s=320x240:r=10",
                "-filter_complex",
                "[0:v][1:v]concat=n=2:v=1:a=0,format=yuv420p",
                "-c:v",
                "mpeg4",
            ])
            .arg(path)
            .status()
            .unwrap()
            .success();
        assert!(ok);
    }

    /// Every file below `p` with its bytes, to prove the media folder was not touched.
    fn snapshot(p: &Path) -> Vec<(PathBuf, Vec<u8>)> {
        let mut out = vec![];
        let mut stack = vec![p.to_path_buf()];
        while let Some(d) = stack.pop() {
            for e in std::fs::read_dir(&d).unwrap().flatten() {
                if e.path().is_dir() {
                    stack.push(e.path());
                } else {
                    out.push((e.path(), std::fs::read(e.path()).unwrap()));
                }
            }
        }
        out.sort();
        out
    }

    #[tokio::test]
    async fn cuts_a_good_frame_into_the_data_dir_and_leaves_the_media_alone() {
        if !ffmpeg_here() {
            eprintln!("skipped: ffmpeg and ffprobe are not installed");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let (media, index) = (tmp.path().join("tv"), tmp.path().join("index"));
        let file = media
            .join("Show")
            .join("Season 01")
            .join("Show - S01E01 - Pilot.mkv");
        video(&file);
        let before = snapshot(&media);

        let mut lib = nocturne_local::Library::open(&index).unwrap();
        lib.scan(
            std::slice::from_ref(&media),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        lib.probe_missing(&AtomicBool::new(false)).unwrap();
        let jobs = lib.thumb_jobs();
        assert_eq!(
            jobs.len(),
            2,
            "an episode thumbnail and a show backdrop: {jobs:?}"
        );
        let dir = lib.thumbs_dir();
        for j in &jobs {
            let at = cut(j, &dir).await.unwrap();
            assert!(
                at >= 4.0,
                "the first sample is in the black part, the chosen one must not be: {at}"
            );
            let jpg = std::fs::read(dir.join(j.file_name())).unwrap();
            assert_eq!(&jpg[..2], &[0xff, 0xd8], "a JPEG");
        }
        // Nothing but finished pictures is left in the folder.
        assert!(
            std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .all(|e| e.file_name().to_string_lossy().ends_with(".jpg"))
        );

        let lib = nocturne_local::Library::open(&index).unwrap();
        let ep = &lib.episodes("Show", 1)[0];
        let p = ep
            .art
            .poster
            .clone()
            .expect("the episode has a thumbnail now");
        assert!(p.starts_with(&dir));
        assert!(
            lib.series()[0]
                .art
                .backdrop
                .as_ref()
                .is_some_and(|b| b.starts_with(&dir))
        );
        assert_eq!(
            snapshot(&media),
            before,
            "the media folder is byte-identical"
        );

        // A re-encoded file is a new picture and the old one is cleaned up.
        let old = lib.item_keys();
        let mut bytes = std::fs::read(&file).unwrap();
        bytes.push(0);
        std::fs::write(&file, bytes).unwrap();
        let mut lib = nocturne_local::Library::open(&index).unwrap();
        lib.scan(
            std::slice::from_ref(&media),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        lib.purge_missing().unwrap();
        let fresh = lib.thumb_jobs();
        assert!(fresh.iter().all(|j| !old.contains(&j.key)));
        let used = clean(&dir, &lib.item_keys());
        assert_eq!(used, 0, "the old pictures went");
    }

    #[tokio::test]
    async fn a_file_ffprobe_cannot_read_is_an_error() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("x.mkv");
        std::fs::write(&f, b"not a video").unwrap();
        let job = Job {
            key: "0".repeat(16),
            path: f,
            backdrop: false,
            runtime_secs: None,
        };
        assert!(cut(&job, tmp.path()).await.is_err());
    }
}
