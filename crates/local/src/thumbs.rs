//! Generated artwork: a frame cut from a video, kept in `thumbs/` of the library's own data directory (never next to the media). The server's thumbnail job writes the files; the library only looks them up, as the last fallback after sidecar, provider and override art.
//!
//! A file is named after the file's identity (path, size, mtime): `<key>.jpg` is an episode's thumbnail, `<key>-bd.jpg` a wide frame used as a movie's or show's backdrop. A re-encoded file has a new key, so its frame is cut again and the old one is cleaned up. `<key>.skip` / `<key>-bd.skip` mark a file nothing could be cut from, so it is not tried again.
use std::collections::HashSet;
use std::path::{Path, PathBuf};

pub const DIR: &str = "thumbs";

/// FNV-1a over the path, size and mtime: stable across runs and releases (std's hashers are not).
pub fn key(path: &Path, size: u64, mtime_ns: i64) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    let mut eat = |b: &[u8]| {
        for x in b {
            h = (h ^ u64::from(*x)).wrapping_mul(0x0100_0000_01b3);
        }
    };
    eat(path.as_os_str().as_encoded_bytes());
    eat(&size.to_le_bytes());
    eat(&mtime_ns.to_le_bytes());
    format!("{h:016x}")
}

/// `<key>.jpg` or `<key>-bd.jpg`.
pub fn file_name(key: &str, backdrop: bool) -> String {
    format!("{key}{}.jpg", if backdrop { "-bd" } else { "" })
}

/// The marker next to a picture that could not be made.
pub fn skip_name(key: &str, backdrop: bool) -> String {
    format!("{key}{}.skip", if backdrop { "-bd" } else { "" })
}

/// The key a file in `thumbs/` belongs to, whatever its kind (`None` for foreign names).
pub fn key_of(name: &str) -> Option<&str> {
    let stem = name.rsplit_once('.')?.0;
    let k = stem.strip_suffix("-bd").unwrap_or(stem);
    (k.len() == 16 && k.bytes().all(|b| b.is_ascii_hexdigit())).then_some(k)
}

/// The names in `<dir>/thumbs/` (empty when there is none).
pub(crate) fn list(dir: &Path) -> HashSet<String> {
    std::fs::read_dir(dir.join(DIR))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .collect()
}

/// One picture to cut.
#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    pub key: String,
    pub path: PathBuf,
    /// A wide backdrop frame, else an episode thumbnail.
    pub backdrop: bool,
    pub runtime_secs: Option<f64>,
}

impl Job {
    pub fn file_name(&self) -> String {
        file_name(&self.key, self.backdrop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_follows_the_file_identity() {
        let p = Path::new("/m/a.mkv");
        let k = key(p, 10, 5);
        assert_eq!(k, key(p, 10, 5));
        assert_ne!(k, key(p, 11, 5), "re-encoded: size");
        assert_ne!(k, key(p, 10, 6), "re-encoded: mtime");
        assert_ne!(k, key(Path::new("/m/b.mkv"), 10, 5));
        assert_eq!(key_of(&file_name(&k, false)), Some(k.as_str()));
        assert_eq!(key_of(&file_name(&k, true)), Some(k.as_str()));
        assert_eq!(key_of(&skip_name(&k, true)), Some(k.as_str()));
        assert_eq!(key_of("notes.txt"), None);
    }
}
