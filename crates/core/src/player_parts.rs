//! A film or episode split over several files (`cd1`/`cd2`, `part1`/`part2`): the player plays the files one after the other, and everything the user sees about progress (resume, watched) counts over the whole title. Pure bookkeeping; the player owns the files' loading.
use nocturne_local::{Library, LocalId};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Parts {
    files: Vec<PathBuf>,
    /// Length of each part in seconds; 0 while unknown (not probed, not played yet).
    secs: Vec<f64>,
    cur: usize,
}

impl Parts {
    pub fn new(files: Vec<PathBuf>, secs: Vec<f64>) -> Self {
        debug_assert_eq!(files.len(), secs.len());
        Self {
            files,
            secs,
            cur: 0,
        }
    }

    /// The parts of the title `id` (decimal local id) starts, or `None` for a title in one file.
    pub fn of_local(lib: &Library, id: &str) -> Option<Self> {
        let first = lib.versions(LocalId(id.parse().ok()?)).into_iter().next()?;
        if first.parts.len() < 2 {
            return None;
        }
        let files = first
            .parts
            .iter()
            .map(|p| lib.resolve_path(*p).ok())
            .collect::<Option<Vec<_>>>()?;
        let secs = first
            .parts
            .iter()
            .map(|p| lib.probe_of(*p).and_then(|x| x.runtime_secs).unwrap_or(0.0))
            .collect();
        Some(Self::new(files, secs))
    }

    pub fn count(&self) -> usize {
        self.files.len()
    }

    pub fn current(&self) -> usize {
        self.cur
    }

    pub fn file(&self, i: usize) -> Option<&Path> {
        self.files.get(i).map(PathBuf::as_path)
    }

    /// The part after the current one.
    pub fn next(&self) -> Option<usize> {
        (self.cur + 1 < self.files.len()).then_some(self.cur + 1)
    }

    pub fn is_last(&self) -> bool {
        self.next().is_none()
    }

    pub fn go(&mut self, i: usize) {
        if i < self.files.len() {
            self.cur = i;
        }
    }

    /// The length the player reports for the current part is the truth: it replaces the probed one.
    pub fn learn(&mut self, secs: f64) {
        if secs > 0.0 {
            self.secs[self.cur] = secs;
        }
    }

    /// Where the current part starts in the whole title.
    pub fn offset(&self) -> f64 {
        self.secs[..self.cur].iter().sum()
    }

    /// A position in the current part as a position in the whole title.
    pub fn cumulative(&self, pos: f64) -> f64 {
        self.offset() + pos
    }

    /// The length of the whole title, once every part's is known.
    pub fn total(&self) -> Option<f64> {
        self.secs
            .iter()
            .all(|s| *s > 0.0)
            .then(|| self.secs.iter().sum())
    }

    /// The part and the position in it for a position in the whole title. A part of unknown length takes all that is left.
    pub fn locate(&self, at: f64) -> (usize, f64) {
        let mut rest = at.max(0.0);
        for (i, len) in self.secs.iter().enumerate() {
            if i + 1 == self.secs.len() || *len <= 0.0 || rest < *len {
                return (i, rest);
            }
            rest -= len;
        }
        (0, rest)
    }

    pub fn label(&self) -> String {
        format!("Part {} of {}", self.cur + 1, self.files.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn three() -> Parts {
        Parts::new(
            ["a", "b", "c"].map(PathBuf::from).to_vec(),
            vec![100.0, 200.0, 50.0],
        )
    }

    #[test]
    fn progress_counts_over_the_whole_title() {
        let mut p = three();
        assert_eq!((p.label().as_str(), p.next()), ("Part 1 of 3", Some(1)));
        assert_eq!(p.cumulative(30.0), 30.0);
        p.go(1);
        assert_eq!(p.cumulative(30.0), 130.0);
        assert_eq!(p.label(), "Part 2 of 3");
        p.go(2);
        assert!(p.is_last() && p.next().is_none());
        assert_eq!(p.cumulative(10.0), 310.0);
        assert_eq!(p.total(), Some(350.0));
        p.go(9);
        assert_eq!(p.current(), 2, "no such part");
    }

    #[test]
    fn a_saved_position_finds_its_part() {
        let p = three();
        assert_eq!(p.locate(30.0), (0, 30.0));
        assert_eq!(p.locate(100.0), (1, 0.0));
        assert_eq!(p.locate(299.0), (1, 199.0));
        assert_eq!(p.locate(310.0), (2, 10.0));
        // Past the end stays in the last part; negative is the start.
        assert_eq!(p.locate(900.0), (2, 600.0));
        assert_eq!(p.locate(-5.0), (0, 0.0));
    }

    #[test]
    fn an_unknown_length_is_learned_when_played() {
        let mut p = Parts::new(vec!["a".into(), "b".into()], vec![0.0, 0.0]);
        assert_eq!(p.total(), None);
        // Unknown first part takes everything.
        assert_eq!(p.locate(500.0), (0, 500.0));
        p.learn(120.0);
        p.learn(0.0);
        assert_eq!(p.locate(500.0), (1, 380.0));
        p.go(1);
        assert_eq!(p.cumulative(5.0), 125.0);
        assert_eq!(p.total(), None);
        p.learn(80.0);
        assert_eq!(p.total(), Some(200.0));
    }
}
