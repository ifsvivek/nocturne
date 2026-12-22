//! A synthetic library of empty files with realistic names, for the scale tests and benchmarks (`tests/scale.rs` here, `crates/server/tests/scale.rs`). Empty files are enough: the scanner never opens them beyond a hash and ffprobe is skipped for them. Nothing in here is a real title.
#![allow(dead_code)]

use std::{fs, path::Path};

const ADJ: [&str; 40] = [
    "Silent", "Crimson", "Hidden", "Last", "Broken", "Golden", "Distant", "Burning", "Frozen",
    "Lost", "Midnight", "Savage", "Gentle", "Hollow", "Electric", "Paper", "Iron", "Velvet",
    "Wild", "Pale", "Rising", "Fallen", "Secret", "Endless", "Quiet", "Bitter", "Bright", "Dark",
    "Lonely", "Sacred", "Stolen", "Wicked", "Tender", "Restless", "Scarlet", "Silver", "Winter",
    "Summer", "Autumn", "Neon",
];
const NOUN: [&str; 40] = [
    "River",
    "Garden",
    "Empire",
    "Harbor",
    "Mirror",
    "Kingdom",
    "Letter",
    "Winter",
    "Shadow",
    "Island",
    "Highway",
    "Orchard",
    "Station",
    "Lantern",
    "Horizon",
    "Compass",
    "Cathedral",
    "Voyage",
    "Thunder",
    "Whisper",
    "Frontier",
    "Archive",
    "Carnival",
    "Fortress",
    "Meadow",
    "Promise",
    "Signal",
    "Tide",
    "Vessel",
    "Witness",
    "Anthem",
    "Bridge",
    "Canyon",
    "Dynasty",
    "Echo",
    "Forest",
    "Glacier",
    "Hotel",
    "Jungle",
    "Library",
];
const TAIL: [&str; 5] = ["", " Returns", " Rising", " Origins", " Legacy"];

/// How many titles and files to make.
#[derive(Clone, Copy, Debug)]
pub struct Shape {
    pub movies: usize,
    pub shows: usize,
    pub seasons: usize,
    pub episodes: usize,
}

impl Shape {
    /// The target: 8,000 films and 1,500 shows of 8 seasons of 12 episodes (about 153,000 files).
    pub const FULL: Shape = Shape {
        movies: 8000,
        shows: 1500,
        seasons: 8,
        episodes: 12,
    };
    /// A tenth of it, for runs that must stay short.
    pub const TENTH: Shape = Shape {
        movies: 800,
        shows: 150,
        seasons: 8,
        episodes: 12,
    };
    /// About 3,000 files, small enough for the normal test gate.
    pub const SMALL: Shape = Shape {
        movies: 1000,
        shows: 50,
        seasons: 5,
        episodes: 8,
    };

    pub fn files(&self) -> usize {
        self.movies + self.shows * self.seasons * self.episodes
    }

    /// `NOCTURNE_SCALE=full|tenth|small` (default `small`).
    pub fn from_env() -> Shape {
        match std::env::var("NOCTURNE_SCALE").as_deref() {
            Ok("full") => Shape::FULL,
            Ok("tenth") => Shape::TENTH,
            _ => Shape::SMALL,
        }
    }
}

pub fn movie_name(i: usize) -> String {
    format!(
        "{} {}{}",
        ADJ[i % 40],
        NOUN[(i / 40) % 40],
        TAIL[(i / 1600) % 5]
    )
}

pub fn movie_year(i: usize) -> u16 {
    1950 + (i * 7 % 75) as u16
}

pub fn show_name(i: usize) -> String {
    format!(
        "The {} {}{}",
        NOUN[i % 40],
        ADJ[(i / 40) % 40],
        TAIL[(i / 1600) % 5]
    )
}

fn touch(p: &Path) {
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::File::create(p).unwrap();
}

/// One film in its own folder, the way most libraries keep them.
pub fn movie(root: &Path, i: usize) {
    let (n, y) = (movie_name(i), movie_year(i));
    touch(&root.join(format!("Movies/{n} ({y})/{n} ({y}) 1080p BluRay.mkv")));
}

/// A film that is not in a later `make` of the same shape: `tag` keeps its name apart.
pub fn extra_movie(root: &Path, i: usize, tag: &str) {
    let y = 2000 + (i % 24);
    let n = format!("Added {tag} {i}");
    touch(&root.join(format!("Movies/{n} ({y})/{n} ({y}).mkv")));
}

pub fn make(root: &Path, s: &Shape) {
    for i in 0..s.movies {
        movie(root, i);
    }
    for i in 0..s.shows {
        let n = show_name(i);
        for sn in 1..=s.seasons {
            for ep in 1..=s.episodes {
                touch(&root.join(format!(
                    "Shows/{n}/Season {sn:02}/{n} - S{sn:02}E{ep:02} - Chapter {ep}.mkv"
                )));
            }
        }
    }
}

/// Peak resident memory of this process in MiB (Linux `VmHWM`), 0 elsewhere.
pub fn peak_rss_mib() -> u64 {
    fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines().find_map(|l| {
                l.strip_prefix("VmHWM:")?
                    .trim()
                    .strip_suffix("kB")?
                    .trim()
                    .parse::<u64>()
                    .ok()
            })
        })
        .map_or(0, |kb| kb / 1024)
}

/// Time a step and print it as one line the notes can quote.
pub fn timed<T>(label: &str, f: impl FnOnce() -> T) -> (T, std::time::Duration) {
    let t = std::time::Instant::now();
    let r = f();
    let d = t.elapsed();
    println!("SCALE {label:<34} {:>9.1} ms", d.as_secs_f64() * 1000.0);
    (r, d)
}
