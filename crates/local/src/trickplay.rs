//! Trickplay: scrub previews, tile sheets of small frames cut every 10 s by the server's job into `<index>/trickplay/<file key>/<width>/<n>.jpg` (never next to the media). A set is finished when its `info.json` is there: the job writes the folder under a temporary name and renames it.
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DIR: &str = "trickplay";
/// Milliseconds between two frames.
pub const INTERVAL_MS: u32 = 10_000;
/// Tiles per row and per column of a sheet.
pub const TILES: u32 = 10;
/// Width of one frame.
pub const WIDTH: u32 = 320;
/// Marker in a file's folder: nothing could be cut from it, do not try again.
pub const SKIP: &str = ".skip";

/// What a client needs to find a frame (the fields of Jellyfin's `TrickplayInfoDto`; `interval` in milliseconds).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Info {
    pub width: u32,
    pub height: u32,
    pub tile_width: u32,
    pub tile_height: u32,
    pub thumbnail_count: u32,
    pub interval: u32,
    pub bandwidth: u32,
}

/// Height of a frame at `width`, even (video encoders need that), for a source of `w` x `h`.
pub fn frame_height(w: u32, h: u32, width: u32) -> u32 {
    if w == 0 {
        return width * 9 / 16 / 2 * 2;
    }
    ((u64::from(h) * u64::from(width) + u64::from(w) / 2) / u64::from(w) / 2 * 2).max(2) as u32
}

/// How many frames a file of `runtime` seconds has.
pub fn thumbnail_count(runtime: f64) -> u32 {
    (runtime * 1000.0 / f64::from(INTERVAL_MS)).ceil().max(1.0) as u32
}

/// How many sheets hold `count` frames.
pub fn sheet_count(count: u32) -> u32 {
    count.div_ceil(TILES * TILES)
}

/// Bits per second a client needs to fetch the sheets while playing: the biggest sheet over the time its frames cover.
pub fn bandwidth(biggest_sheet_bytes: u64, count: u32) -> u32 {
    let per_sheet = count.clamp(1, TILES * TILES);
    let secs = f64::from(per_sheet) * f64::from(INTERVAL_MS) / 1000.0;
    (biggest_sheet_bytes as f64 * 8.0 / secs) as u32
}

pub fn file_dir(index: &Path, key: &str) -> PathBuf {
    index.join(DIR).join(key)
}

pub fn set_dir(index: &Path, key: &str, width: u32) -> PathBuf {
    file_dir(index, key).join(width.to_string())
}

pub fn sheet_path(index: &Path, key: &str, width: u32, n: u32) -> PathBuf {
    set_dir(index, key, width).join(format!("{n}.jpg"))
}

/// The finished sets of a file.
pub fn sets(index: &Path, key: &str) -> Vec<(u32, Info)> {
    let mut out: Vec<(u32, Info)> = std::fs::read_dir(file_dir(index, key))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let w: u32 = e.file_name().to_str()?.parse().ok()?;
            let info =
                serde_json::from_slice(&std::fs::read(e.path().join("info.json")).ok()?).ok()?;
            Some((w, info))
        })
        .collect();
    out.sort_by_key(|(w, _)| *w);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frame_maths() {
        assert_eq!(frame_height(1920, 1080, 320), 180);
        assert_eq!(frame_height(1920, 800, 320), 132);
        assert_eq!(frame_height(0, 0, 320), 180);
        assert_eq!(thumbnail_count(25.0), 3);
        assert_eq!(thumbnail_count(30.0), 3);
        assert_eq!(thumbnail_count(0.0), 1);
        assert_eq!(sheet_count(100), 1);
        assert_eq!(sheet_count(101), 2);
        // 100 KB over 100 frames of 10 s.
        assert_eq!(bandwidth(100_000, 500), 800);
    }

    #[test]
    fn a_set_counts_once_its_info_is_there() {
        let d = tempfile::tempdir().unwrap();
        let info = Info {
            width: 320,
            height: 180,
            tile_width: 10,
            tile_height: 10,
            thumbnail_count: 3,
            interval: INTERVAL_MS,
            bandwidth: 1,
        };
        let dir = set_dir(d.path(), "k", 320);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(set_dir(d.path(), "k", 640)).unwrap();
        assert!(sets(d.path(), "k").is_empty());
        std::fs::write(dir.join("info.json"), serde_json::to_vec(&info).unwrap()).unwrap();
        assert_eq!(sets(d.path(), "k"), vec![(320, info)]);
    }
}
