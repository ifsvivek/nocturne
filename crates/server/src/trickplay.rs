//! Chapter pictures and trickplay sheets, cut with ffmpeg like the thumbnails (same priority: nice 19, idle I/O, `-threads 1`; see `thumbs.rs`). Both go to the library's own data directory (`chapters/` and `trickplay/` of `<data>/library-index/<id>/`), never next to the media; ffmpeg only reads the video.
//!
//! Chapter pictures (320 px wide, the frame 2 s after the chapter start) are cut at the end of the `generate_thumbnails` job. The `generate_trickplay` job (off unless `[library] trickplay`) cuts one frame every 10 s into sheets of 10 x 10 frames, one file at a time. It does nothing for an offline library, marks files ffmpeg cannot read so they are not tried again, writes a set under a temporary name and renames it when finished (a stop leaves nothing half done, the next run starts that file again), stops cutting when the disk budget is used up, and removes the pictures of files that left the index.
use crate::library::Engine;
use crate::scan::{index_dir, is_offline};
use crate::state::Shared;
use crate::thumbs::{ffmpeg_available, ffmpeg_for};
use nocturne_arr_types::MediaKind;
use nocturne_core::server::Library;
use nocturne_local::chapters::{self, MediaJob};
use nocturne_local::trickplay as tp;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

type Res<T> = Result<T, String>;

/// One chapter picture.
const CHAPTER_TIMEOUT: Duration = Duration::from_secs(60);
/// All the sheets of one file (the whole file is read, at the lowest priority).
const SHEETS_TIMEOUT: Duration = Duration::from_secs(1800);

/// Done and total of the running trickplay job, for `/status`.
#[derive(Default)]
pub struct Progress(pub std::sync::Mutex<Option<(u64, u64)>>);

/// The files of every online movie and show library, after removing the pictures of files that left the index.
async fn libraries(sh: &Shared) -> Res<Vec<(PathBuf, Vec<MediaJob>)>> {
    let mut out = vec![];
    for l in sh.db.all::<Library>()? {
        if is_offline(sh, l.id)
            || !l.root.is_dir()
            || !matches!(l.kind, MediaKind::Movie | MediaKind::Series)
        {
            continue;
        }
        let index = index_dir(sh, l.id);
        let i2 = index.clone();
        let found = tokio::task::spawn_blocking(move || {
            let lib = nocturne_local::Library::open(&i2).ok()?;
            clean(&i2, &lib.item_keys());
            Some(lib.media_jobs())
        })
        .await
        .map_err(|e| e.to_string())?;
        if let Some(jobs) = found {
            out.push((index, jobs));
        }
    }
    Ok(out)
}

/// Remove what belongs to files that are not in the index and folders a stop left half written.
fn clean(index: &Path, keep: &HashSet<String>) {
    for sub in [chapters::DIR, tp::DIR] {
        for e in std::fs::read_dir(index.join(sub))
            .into_iter()
            .flatten()
            .flatten()
        {
            let name = e.file_name().to_string_lossy().into_owned();
            if !keep.contains(&name) {
                let _ = std::fs::remove_dir_all(e.path());
            } else if sub == tp::DIR {
                for t in std::fs::read_dir(e.path()).into_iter().flatten().flatten() {
                    if t.file_name().to_string_lossy().ends_with(".tmp") {
                        let _ = std::fs::remove_dir_all(t.path());
                    }
                }
            }
        }
    }
}

fn dir_size(p: &Path) -> u64 {
    std::fs::read_dir(p)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => dir_size(&e.path()),
            Ok(m) => m.len(),
            Err(_) => 0,
        })
        .sum()
}

/// Cut the picture of every chapter of `job`; a chapter ffmpeg fails on has no picture. Ends with a `.done` marker.
pub async fn cut_chapters(job: &MediaJob, index: &Path) -> Res<()> {
    let dir = chapters::dir_of(index, &job.key);
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let v = job.path.to_string_lossy();
    for (n, c) in job.chapters.iter().enumerate() {
        let t = format!("{:.2}", chapters::frame_at(c.start_secs, job.runtime_secs));
        let tmp = dir.join(format!(".{n}.tmp"));
        let o = tmp.to_string_lossy();
        let vf = format!("scale=w='min({},iw)':h=-2", chapters::WIDTH);
        let r = ffmpeg_for(
            &[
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
            ],
            CHAPTER_TIMEOUT,
        )
        .await;
        match r {
            Ok(_) if tmp.is_file() => {
                std::fs::rename(&tmp, chapters::image_path(index, &job.key, n))
                    .map_err(|e| e.to_string())?;
            }
            _ => {
                let _ = std::fs::remove_file(&tmp);
            }
        }
    }
    std::fs::write(dir.join(chapters::DONE), b"").map_err(|e| e.to_string())
}

/// Cut the tile sheets of `job` at [`tp::WIDTH`] and publish them with their `info.json`.
pub async fn cut_trickplay(job: &MediaJob, index: &Path) -> Res<()> {
    let (w, h) = job.video.ok_or("no video stream")?;
    let fin = tp::set_dir(index, &job.key, tp::WIDTH);
    let tmp = tp::file_dir(index, &job.key).join(format!("{}.tmp", tp::WIDTH));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| e.to_string())?;
    let r = sheets(job, w, h, &tmp).await;
    let info = match r {
        Ok(i) => i,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            return Err(e);
        }
    };
    let done = std::fs::write(
        tmp.join("info.json"),
        serde_json::to_vec(&info).map_err(|e| e.to_string())?,
    )
    .and_then(|()| std::fs::rename(&tmp, &fin));
    if let Err(e) = done {
        let _ = std::fs::remove_dir_all(&tmp);
        return Err(e.to_string());
    }
    Ok(())
}

async fn sheets(job: &MediaJob, w: u32, h: u32, tmp: &Path) -> Res<tp::Info> {
    let fh = tp::frame_height(w, h, tp::WIDTH);
    let count = tp::thumbnail_count(job.runtime_secs);
    let n = tp::sheet_count(count).to_string();
    let v = job.path.to_string_lossy();
    let out = tmp.join("%d.jpg");
    let o = out.to_string_lossy();
    // Key frames only (fast; `fps` fills the gaps), one frame per interval, tiled.
    let vf = format!(
        "fps=1000/{},scale={}:{fh},tile={t}x{t}",
        tp::INTERVAL_MS,
        tp::WIDTH,
        t = tp::TILES
    );
    ffmpeg_for(
        &[
            "-skip_frame",
            "nokey",
            "-i",
            &v,
            "-map",
            "0:v:0",
            "-an",
            "-sn",
            "-dn",
            "-vf",
            &vf,
            "-frames:v",
            &n,
            "-q:v",
            "5",
            "-f",
            "image2",
            "-start_number",
            "0",
            "-y",
            &o,
        ],
        SHEETS_TIMEOUT,
    )
    .await?;
    let mut produced = 0u32;
    let mut biggest = 0u64;
    while let Ok(m) = std::fs::metadata(tmp.join(format!("{produced}.jpg"))) {
        biggest = biggest.max(m.len());
        produced += 1;
    }
    if produced == 0 {
        return Err("ffmpeg made no sheet".into());
    }
    let count = count.min(produced * tp::TILES * tp::TILES);
    Ok(tp::Info {
        width: tp::WIDTH,
        height: fh,
        tile_width: tp::TILES,
        tile_height: tp::TILES,
        thumbnail_count: count,
        interval: tp::INTERVAL_MS,
        bandwidth: tp::bandwidth(biggest, count),
    })
}

impl Engine {
    /// Chapter pictures of every file that has chapters and none yet (run after the thumbnails; a no-op when thumbnails are off).
    pub async fn generate_chapter_images(self: &Arc<Self>, sh: &Shared) -> Res<()> {
        if !sh.cfg().library.generate_thumbnails || !ffmpeg_available().await {
            return Ok(());
        }
        let run = async {
            for (index, jobs) in libraries(sh).await? {
                for j in jobs.iter().filter(|j| !j.chapters.is_empty()) {
                    if chapters::dir_of(&index, &j.key)
                        .join(chapters::DONE)
                        .exists()
                    {
                        continue;
                    }
                    let _ = cut_chapters(j, &index).await;
                }
            }
            Ok(())
        };
        tokio::select! {
            r = run => r,
            () = sh.stopped() => Ok(()),
        }
    }

    /// The `generate_trickplay` job.
    pub async fn generate_trickplay(self: &Arc<Self>, sh: &Shared) -> Res<()> {
        let cfg = sh.cfg().library;
        let libs = libraries(sh).await?;
        if !cfg.trickplay {
            return Ok(());
        }
        if !ffmpeg_available().await {
            return Err("ffmpeg is not installed".into());
        }
        let mut todo = vec![];
        let mut used = 0u64;
        for (index, jobs) in libs {
            used += dir_size(&index.join(tp::DIR));
            for j in jobs {
                let dir = tp::file_dir(&index, &j.key);
                if j.video.is_some()
                    && j.runtime_secs > 0.0
                    && !dir.join(tp::SKIP).exists()
                    && tp::sets(&index, &j.key)
                        .iter()
                        .all(|(w, _)| *w != tp::WIDTH)
                {
                    todo.push((index.clone(), j));
                }
            }
        }
        if todo.is_empty() {
            return Ok(());
        }
        let total = todo.len() as u64;
        let budget = u64::from(cfg.trickplay_budget_mb) << 20;
        let prog = sh.ext::<Progress>();
        let report = |n: u64| {
            *prog.0.lock().unwrap() = Some((n, total));
            sh.module_event(
                "library",
                "trickplay",
                serde_json::json!({"done": n, "total": total}),
            );
        };
        report(0);
        let run = async {
            for (i, (index, j)) in todo.into_iter().enumerate() {
                if budget > 0 && used >= budget {
                    crate::slog!(
                        "trickplay: the {} MB budget is used up",
                        cfg.trickplay_budget_mb
                    );
                    break;
                }
                if cut_trickplay(&j, &index).await.is_err() {
                    // Unreadable or too slow: not again until the file changes.
                    let _ = std::fs::create_dir_all(tp::file_dir(&index, &j.key));
                    let _ = std::fs::write(tp::file_dir(&index, &j.key).join(tp::SKIP), b"");
                }
                used = dir_size(&index.join(tp::DIR)).max(used);
                report(i as u64 + 1);
            }
        };
        tokio::select! {
            () = run => {}
            () = sh.stopped() => {}
        }
        *prog.0.lock().unwrap() = None;
        sh.module_event(
            "library",
            "trickplay",
            serde_json::json!({"done": total, "total": total}),
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nocturne_local::probe::Chapter;
    use std::sync::atomic::AtomicBool;

    fn ffmpeg_here() -> bool {
        ["ffmpeg", "ffprobe"].iter().all(|t| {
            std::process::Command::new(t)
                .arg("-version")
                .output()
                .is_ok_and(|o| o.status.success())
        })
    }

    /// 25 s test pattern with chapters Intro (0 s), Part A (8 s), Credits (20 s).
    fn video(path: &Path) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let meta = path.with_extension("ffmeta");
        std::fs::write(
            &meta,
            ";FFMETADATA1\n[CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=8000\ntitle=Intro\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=8000\nEND=20000\ntitle=Part A\n\
             [CHAPTER]\nTIMEBASE=1/1000\nSTART=20000\nEND=25000\ntitle=Credits\n",
        )
        .unwrap();
        let ok = std::process::Command::new("ffmpeg")
            .args([
                "-v",
                "error",
                "-y",
                "-f",
                "lavfi",
                "-i",
                "testsrc=d=25:s=320x240:r=10",
            ])
            .arg("-i")
            .arg(&meta)
            .args([
                "-map_metadata",
                "1",
                "-map_chapters",
                "1",
                "-pix_fmt",
                "yuv420p",
                "-c:v",
                "mpeg4",
            ])
            .arg(path)
            .status()
            .unwrap()
            .success();
        assert!(ok);
        std::fs::remove_file(meta).unwrap();
    }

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
    async fn chapters_pictures_and_sheets_go_to_the_data_dir_only() {
        if !ffmpeg_here() {
            eprintln!("skipped: ffmpeg and ffprobe are not installed");
            return;
        }
        let tmp = tempfile::tempdir().unwrap();
        let (media, index) = (tmp.path().join("movies"), tmp.path().join("index"));
        video(&media.join("Film (2020)").join("Film (2020).mkv"));
        let before = snapshot(&media);

        let mut lib = nocturne_local::Library::open(&index).unwrap();
        lib.scan(
            std::slice::from_ref(&media),
            &AtomicBool::new(false),
            |_| {},
        )
        .unwrap();
        lib.probe_missing(&AtomicBool::new(false)).unwrap();
        let jobs = lib.media_jobs();
        assert_eq!(jobs.len(), 1);
        let j = &jobs[0];
        assert_eq!(
            j.chapters
                .iter()
                .map(|c| c.title.as_str())
                .collect::<Vec<_>>(),
            ["Intro", "Part A", "Credits"]
        );
        assert_eq!(j.video, Some((320, 240)));

        cut_chapters(j, &index).await.unwrap();
        for n in 0..3 {
            let jpg = std::fs::read(chapters::image_path(&index, &j.key, n)).unwrap();
            assert_eq!(&jpg[..2], &[0xff, 0xd8], "chapter {n} is a JPEG");
        }
        assert!(
            chapters::dir_of(&index, &j.key)
                .join(chapters::DONE)
                .exists()
        );

        cut_trickplay(j, &index).await.unwrap();
        let sets = tp::sets(&index, &j.key);
        assert_eq!(sets.len(), 1);
        let (w, info) = sets[0];
        assert_eq!((w, info.width, info.height), (320, 320, 240));
        assert_eq!((info.thumbnail_count, info.interval), (3, 10_000));
        assert!(info.bandwidth > 0);
        let sheet = std::fs::read(tp::sheet_path(&index, &j.key, 320, 0)).unwrap();
        assert_eq!(&sheet[..2], &[0xff, 0xd8]);
        assert!(
            !tp::sheet_path(&index, &j.key, 320, 1).exists(),
            "3 frames fit one sheet"
        );
        assert!(!tp::file_dir(&index, &j.key).join("320.tmp").exists());

        assert_eq!(
            snapshot(&media),
            before,
            "the media folder is byte-identical"
        );

        // A file that left the index loses its pictures.
        clean(&index, &HashSet::new());
        assert!(!tp::file_dir(&index, &j.key).exists());
        assert!(!chapters::dir_of(&index, &j.key).exists());
    }

    #[tokio::test]
    async fn a_file_ffmpeg_cannot_read_fails_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let f = tmp.path().join("x.mkv");
        std::fs::write(&f, b"not a video").unwrap();
        let job = MediaJob {
            key: "0".repeat(16),
            path: f,
            runtime_secs: 30.0,
            video: Some((320, 240)),
            chapters: vec![Chapter {
                title: "Intro".into(),
                start_secs: 0.0,
            }],
        };
        assert!(cut_trickplay(&job, tmp.path()).await.is_err());
        assert!(!tp::set_dir(tmp.path(), &job.key, 320).exists());
        assert!(!tp::file_dir(tmp.path(), &job.key).join("320.tmp").exists());
    }
}
