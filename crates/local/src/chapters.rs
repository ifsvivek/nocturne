//! Chapters of a file: their pictures (cut by the server's job into `<index>/chapters/<file key>/<n>.jpg`, never next to the media) and the intro, recap and credits segments read from their names.
use crate::probe::Chapter;
use std::path::{Path, PathBuf};

pub const DIR: &str = "chapters";
/// Written when every chapter of a file was tried, so a file with a failing chapter is not cut again.
pub const DONE: &str = ".done";
/// Width of a chapter picture.
pub const WIDTH: u32 = 320;

pub fn dir_of(index: &Path, key: &str) -> PathBuf {
    index.join(DIR).join(key)
}

pub fn image_path(index: &Path, key: &str, n: usize) -> PathBuf {
    dir_of(index, key).join(format!("{n}.jpg"))
}

/// One file the pictures and sheets are cut from.
#[derive(Clone, Debug, PartialEq)]
pub struct MediaJob {
    pub key: String,
    pub path: PathBuf,
    pub runtime_secs: f64,
    /// Size of the first video stream.
    pub video: Option<(u32, u32)>,
    pub chapters: Vec<Chapter>,
}

/// The second a chapter picture is cut at: 2 s after the start, inside the file.
pub fn frame_at(start: f64, runtime: f64) -> f64 {
    (start + 2.0).min((runtime - 1.0).max(0.0))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Intro,
    Recap,
    Outro,
}

impl Kind {
    /// The name in the Jellyfin media segments API.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Intro => "Intro",
            Kind::Recap => "Recap",
            Kind::Outro => "Outro",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Segment {
    pub kind: Kind,
    pub start: f64,
    pub end: f64,
}

/// What a chapter name stands for: the first word decides (`Intro`, `OP1`, `Ending 2`), plus any name with "credits" that is not an opening.
pub fn classify(title: &str) -> Option<Kind> {
    let low = title.to_lowercase();
    let words: Vec<&str> = low
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let first = words
        .first()?
        .trim_end_matches(|c: char| c.is_ascii_digit());
    match first {
        "intro" | "introduction" | "opening" | "op" | "vorspann" | "generique" | "génerique"
        | "générique" | "apertura" | "abertura" | "sigla" => {
            // "Générique de fin" is the end credits.
            if words.contains(&"fin") {
                Some(Kind::Outro)
            } else {
                Some(Kind::Intro)
            }
        }
        "recap" | "previously" | "résumé" | "resumen" | "rückblick" | "recapitulatif" => {
            Some(Kind::Recap)
        }
        "credits" | "ending" | "ed" | "outro" | "closing" | "abspann" | "créditos" | "creditos"
        | "epilogue" => Some(Kind::Outro),
        _ if words.contains(&"credits") => Some(Kind::Outro),
        _ => None,
    }
}

/// The segments of a file: each recognised chapter runs to the start of the next one (the last to the end of the file).
pub fn segments(chapters: &[Chapter], runtime: f64) -> Vec<Segment> {
    chapters
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let kind = classify(&c.title)?;
            let end = chapters.get(i + 1).map_or(runtime, |n| n.start_secs);
            (end > c.start_secs).then_some(Segment {
                kind,
                start: c.start_secs,
                end,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ch(t: &str, s: f64) -> Chapter {
        Chapter {
            title: t.into(),
            start_secs: s,
        }
    }

    #[test]
    fn names_are_recognised_in_any_case_and_language() {
        for (n, k) in [
            ("Intro", Kind::Intro),
            ("OPENING", Kind::Intro),
            ("OP1", Kind::Intro),
            ("Opening Theme", Kind::Intro),
            ("Vorspann", Kind::Intro),
            ("Recap", Kind::Recap),
            ("Previously on", Kind::Recap),
            ("Credits", Kind::Outro),
            ("End Credits", Kind::Outro),
            ("Ending 2", Kind::Outro),
            ("ED", Kind::Outro),
            ("Outro", Kind::Outro),
            ("Générique de fin", Kind::Outro),
            ("Abspann", Kind::Outro),
        ] {
            assert_eq!(classify(n), Some(k), "{n}");
        }
        for n in ["Chapter 1", "Part A", "Edward", "Opera", "", "The Intruder"] {
            assert_eq!(classify(n), None, "{n}");
        }
    }

    #[test]
    fn a_segment_runs_to_the_next_chapter() {
        let c = [
            ch("Recap", 0.0),
            ch("Opening", 60.0),
            ch("Part A", 150.0),
            ch("Credits", 1300.0),
        ];
        let s = segments(&c, 1400.0);
        assert_eq!(
            s,
            vec![
                Segment {
                    kind: Kind::Recap,
                    start: 0.0,
                    end: 60.0
                },
                Segment {
                    kind: Kind::Intro,
                    start: 60.0,
                    end: 150.0
                },
                Segment {
                    kind: Kind::Outro,
                    start: 1300.0,
                    end: 1400.0
                },
            ]
        );
        assert!(segments(&[ch("Credits", 10.0)], 10.0).is_empty());
    }

    #[test]
    fn the_picture_is_cut_just_after_the_start_and_inside_the_file() {
        assert_eq!(frame_at(30.0, 100.0), 32.0);
        assert_eq!(frame_at(99.0, 100.0), 99.0);
        assert_eq!(frame_at(0.0, 0.5), 0.0);
    }
}
