//! Which files are not titles of their own: extras (trailers, featurettes, theme songs, ...) by folder name or file suffix, samples, and the folders a scan never enters. Names only; the scan decides by what lies around them.

use crate::naming::Parsed;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::{path::Path, sync::LazyLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtraKind {
    /// `extras/` and `other/`: nothing says what it is.
    Unknown,
    Trailer,
    Featurette,
    BehindTheScenes,
    DeletedScene,
    Interview,
    Scene,
    Short,
    ThemeSong,
    ThemeVideo,
}

impl ExtraKind {
    /// The `ExtraType` value Jellyfin clients know.
    pub fn as_str(self) -> &'static str {
        match self {
            ExtraKind::Unknown => "Unknown",
            ExtraKind::Trailer => "Trailer",
            ExtraKind::Featurette => "Featurette",
            ExtraKind::BehindTheScenes => "BehindTheScenes",
            ExtraKind::DeletedScene => "DeletedScene",
            ExtraKind::Interview => "Interview",
            ExtraKind::Scene => "Scene",
            ExtraKind::Short => "Short",
            ExtraKind::ThemeSong => "ThemeSong",
            ExtraKind::ThemeVideo => "ThemeVideo",
        }
    }
}

/// An extras folder: its kind, and whether the name can mean nothing else. `Shorts` or `Other` may just as well hold a collection of films, so those count only inside a title's own folder.
pub(crate) fn dir_kind(name: &str) -> Option<(ExtraKind, bool)> {
    use ExtraKind::*;
    let n = name.to_lowercase().replace(['_', '.', '-'], " ");
    Some(match n.as_str() {
        "extras" | "extra" => (Unknown, true),
        "featurettes" | "featurette" => (Featurette, true),
        "behind the scenes" => (BehindTheScenes, true),
        "deleted scenes" => (DeletedScene, true),
        "interviews" => (Interview, true),
        "trailers" | "trailer" => (Trailer, true),
        "backdrops" => (ThemeVideo, true),
        "theme music" => (ThemeSong, true),
        "scenes" => (Scene, false),
        "shorts" => (Short, false),
        "other" => (Unknown, false),
        _ => return None,
    })
}

/// `Heat (1995)-trailer` -> the kind and `Heat (1995)`; a file called just `trailer` has an empty base. The flag: the suffix can mean nothing else (`The Big-Short` is a film when no other video is there).
pub(crate) fn suffix_kind(stem: &str) -> Option<(ExtraKind, &str, bool)> {
    static TIGHT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(.+)-(trailer|featurette|behindthescenes|deleted|deletedscene|interview|scene|short|other)\d{0,2}$").unwrap()
    });
    // `Heat (1995) - Trailer 2`: words with one meaning only, and never after an episode number.
    static LOOSE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(.+[)\]])\s+-\s+(trailer|featurette|behind the scenes)\s*\d{0,2}$")
            .unwrap()
    });
    static ALONE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^(trailer)[ _-]?\d{0,2}$").unwrap());
    if ALONE.is_match(stem) {
        return Some((ExtraKind::Trailer, "", true));
    }
    let c = TIGHT.captures(stem).or_else(|| LOOSE.captures(stem))?;
    let (kind, sure) = match c[2].to_lowercase().as_str() {
        "trailer" => (ExtraKind::Trailer, true),
        "featurette" => (ExtraKind::Featurette, true),
        "behindthescenes" | "behind the scenes" => (ExtraKind::BehindTheScenes, true),
        "deletedscene" => (ExtraKind::DeletedScene, true),
        "deleted" => (ExtraKind::DeletedScene, false),
        "interview" => (ExtraKind::Interview, false),
        "scene" => (ExtraKind::Scene, false),
        "short" => (ExtraKind::Short, false),
        _ => (ExtraKind::Unknown, false),
    };
    Some((kind, c.get(1)?.as_str().trim_end(), sure))
}

/// Preview clips that come with a release: never indexed.
pub(crate) fn is_sample(stem: &str) -> bool {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^sample$|[-.]sample$|^sample-").unwrap());
    RE.is_match(stem)
}

/// Folders of the system, a NAS or a recycle bin, and sample folders: never entered. Hidden ones (`.Trash-1000`) included.
pub(crate) fn ignored_dir(name: &str) -> bool {
    name.starts_with('.')
        || [
            "@eadir",
            "@recycle",
            "#recycle",
            "#snapshot",
            "$recycle.bin",
            "lost+found",
            "system volume information",
            "sample",
            "samples",
        ]
        .contains(&name.to_lowercase().as_str())
}

/// A file that makes the scan leave its folder, and everything below it, alone.
pub(crate) fn is_ignore_marker(name: &str) -> bool {
    matches!(name, ".nomedia" | ".ignore" | ".nocturneignore")
}

/// The record of an extra: `owner` is the folder of the title it belongs to.
pub(crate) fn parsed(extra: ExtraKind, stem: &str, owner: &Path, of: Option<&str>) -> Parsed {
    Parsed::Extra {
        extra,
        title: crate::naming::display(stem),
        owner: owner.to_path_buf(),
        of: of.filter(|b| !b.is_empty()).map(Into::into),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suffixes_folders_and_samples() {
        for (stem, want) in [
            (
                "Heat (1995)-trailer",
                Some((ExtraKind::Trailer, "Heat (1995)")),
            ),
            (
                "Heat (1995)-trailer2",
                Some((ExtraKind::Trailer, "Heat (1995)")),
            ),
            (
                "Heat (1995) - Trailer",
                Some((ExtraKind::Trailer, "Heat (1995)")),
            ),
            ("trailer", Some((ExtraKind::Trailer, ""))),
            (
                "Making of-behindthescenes",
                Some((ExtraKind::BehindTheScenes, "Making of")),
            ),
            ("Heat-deleted", Some((ExtraKind::DeletedScene, "Heat"))),
            ("Heat-short", Some((ExtraKind::Short, "Heat"))),
            ("Show - S01E05 - Trailer", None),
            ("Trailer Park Boys S01E01", None),
            ("The Interview (2014)", None),
            ("The Big Short (2015)", None),
        ] {
            assert_eq!(suffix_kind(stem).map(|(k, b, _)| (k, b)), want, "{stem}");
        }
        for (stem, want) in [
            ("sample", true),
            ("Heat.1995.1080p-sample", true),
            ("sample-heat", true),
            ("The Sample (2010)", false),
            ("Sampled", false),
        ] {
            assert_eq!(is_sample(stem), want, "{stem}");
        }
        assert_eq!(
            dir_kind("Behind The Scenes"),
            Some((ExtraKind::BehindTheScenes, true))
        );
        assert_eq!(dir_kind("Shorts"), Some((ExtraKind::Short, false)));
        assert_eq!(dir_kind("Extra Ordinary"), None);
        for n in ["@eaDir", "lost+found", "#recycle", ".Trash-1000", "Sample"] {
            assert!(ignored_dir(n), "{n}");
        }
    }
}
